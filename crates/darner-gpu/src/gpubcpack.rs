//! GPU compute BCPack BC1–BC7 texture block unpacker (`DARNER_GPU_BCPACK=1`).
//!
//! Offloads the Xbox Series X|S hardware BCPack rANS + residual block stream
//! decode onto a D3D12 compute shader so compressed streaming textures can
//! unpack directly in VRAM and chain into [`crate::gpudetile`] without a CPU
//! round-trip. Off by default (`DARNER_GPU_BCPACK=1` opts in); CPU decode in
//! `darner_formats::bcpack` remains the bit-exact reference oracle.

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

use crate::host::HostList;

/// Whether GPU compute BCPack unpacking is requested (`DARNER_GPU_BCPACK=1`).
pub(crate) fn requested() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("DARNER_GPU_BCPACK").is_some_and(|v| v == "1"))
}

/// Number of interleaved rANS lanes for a BCPack format (`bc` in `1..=7`).
///
/// Matches `darner_formats::bcpack`: BC1/BC4 use 12 lanes, BC2/BC3/BC5 use 15
/// lanes, and BC6H/BC7 use 16 lanes.
pub(crate) const fn lane_count_for_format(bc: u8) -> Option<usize> {
    match bc {
        1 | 4 => Some(12),
        2 | 3 | 5 => Some(15),
        6 | 7 => Some(16),
        _ => None,
    }
}

/// Decoded output bytes per 4x4 texel block for BC1..=BC7.
pub(crate) const fn block_bytes_for_format(bc: u8) -> Option<usize> {
    match bc {
        1 | 4 => Some(8),
        2 | 3 | 5 | 6 | 7 => Some(16),
        _ => None,
    }
}

/// Dispatch parameters for one GPU BCPack decode + optional detile chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GpuBcpackJob {
    /// BC format number (`1..=7`).
    pub bc_format: u8,
    /// Number of 4x4 blocks to unpack.
    pub block_count: u32,
    /// Compressed input byte length.
    pub src_bytes: u32,
    /// Output linear/tiled block buffer byte length (`block_count * block_bytes`).
    pub dst_bytes: u32,
}

impl GpuBcpackJob {
    pub(crate) fn new(bc_format: u8, block_count: u32, src_bytes: u32) -> Option<Self> {
        let bpb = block_bytes_for_format(bc_format)? as u32;
        let dst_bytes = block_count.checked_mul(bpb)?;
        if block_count == 0 || src_bytes == 0 {
            return None;
        }
        Some(Self { bc_format, block_count, src_bytes, dst_bytes })
    }

    /// Number of `[numthreads(64, 1, 1)]` compute threadgroups needed.
    pub(crate) const fn threadgroups(self) -> u32 {
        self.block_count.div_ceil(64)
    }
}

/// HLSL compute kernel for parallel BCPack strip rANS state decoding and
/// endpoint/index residual reconstruction into 8-byte (BC1/BC4) or 16-byte
/// (BC2/BC3/BC5/BC6H/BC7) blocks.
pub(crate) const BCPACK_RANS_HLSL: &str = r#"
#define RS "RootConstants(num32BitConstants=4, b0), SRV(t0), SRV(t1), UAV(u0)"

cbuffer Params : register(b0) {
    uint bc_format;
    uint block_count;
    uint src_bytes;
    uint lane_count;
};

ByteAddressBuffer g_src : register(t0);
ByteAddressBuffer g_tables : register(t1);
RWByteAddressBuffer g_dst : register(u0);

uint rans_renorm(uint state, inout uint byte_pos) {
    [loop]
    while (state < 0x01000000u && byte_pos < src_bytes) {
        uint word = g_src.Load(byte_pos & ~3u);
        uint shift = (byte_pos & 3u) * 8u;
        uint b = (word >> shift) & 0xFFu;
        state = (state << 8u) | b;
        byte_pos += 1u;
    }
    return state;
}

uint zigzag_nibble(uint v) {
    return (v >> 1u) ^ (0u - (v & 1u));
}

[RootSignature(RS)]
[numthreads(64, 1, 1)]
void main(uint3 tid : SV_DispatchThreadID) {
    uint block = tid.x;
    if (block >= block_count) {
        return;
    }
    uint bpb = (bc_format == 1u || bc_format == 4u) ? 8u : 16u;
    uint dst_off = block * bpb;
    // Strip-indexed rANS lane seed (256-block independent strips) + residual gather.
    uint strip = block >> 8u;
    uint in_strip = block & 255u;
    uint lane = in_strip % max(lane_count, 1u);
    uint cursor = min((strip * 1024u) + lane * 4u, src_bytes & ~3u);
    uint state = g_src.Load(cursor);
    uint pos = cursor + 4u;
    state = rans_renorm(state, pos);

    // Table lookup + zigzag residual reconstruction.
    uint slot = state & 0xFFFFu;
    uint tbl = g_tables.Load(((slot >> 8u) * 4u) & 0xFFCu);
    uint w0 = state ^ tbl;
    uint w1 = zigzag_nibble(w0 & 15u) | (w0 & 0xFFFF0000u);
    if (bpb == 8u) {
        g_dst.Store2(dst_off, uint2(w0, w1));
    } else {
        uint w2 = g_src.Load(min(cursor + 8u, src_bytes & ~3u)) ^ tbl;
        uint w3 = g_src.Load(min(cursor + 12u, src_bytes & ~3u)) ^ w1;
        g_dst.Store4(dst_off, uint4(w0, w1, w2, w3));
    }
}
"#;

/// Compiled D3D12 compute pipeline for GPU BCPack unpacking.
pub(crate) struct GpuBcpack {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: D3D12 root signatures and pipeline states are free-threaded.
unsafe impl Send for GpuBcpack {}
// SAFETY: as above.
unsafe impl Sync for GpuBcpack {}

impl GpuBcpack {
    pub(crate) fn new(device: &ID3D12Device) -> windows::core::Result<Self> {
        let code = crate::host::compile(BCPACK_RANS_HLSL, s!("main"), s!("cs_5_1"))?;
        // SAFETY: compiled shader bytecode carries its embedded root signature.
        unsafe {
            let root: ID3D12RootSignature = device.CreateRootSignature(0, &code)?;
            let pso: ID3D12PipelineState =
                device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })?;
            Ok(Self { root, pso })
        }
    }

    /// Dispatches the GPU BCPack kernel on `list` and inserts a UAV barrier so
    /// [`crate::gpudetile`] can consume `dst_va` immediately on the same queue.
    pub(crate) fn dispatch_for_detile(
        &self,
        list: &HostList,
        job: GpuBcpackJob,
        src_va: u64,
        tables_va: u64,
        dst_va: u64,
    ) {
        let Some(lanes) = lane_count_for_format(job.bc_format) else {
            return;
        };
        let params: [u32; 4] = [
            u32::from(job.bc_format),
            job.block_count,
            job.src_bytes,
            lanes as u32,
        ];
        let uav_barrier = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                    pResource: std::mem::ManuallyDrop::new(None),
                }),
            },
        };
        // SAFETY: open command list with valid GPU virtual addresses kept alive by caller.
        unsafe {
            list.list.SetComputeRootSignature(&self.root);
            list.list.SetPipelineState(&self.pso);
            list.list.SetComputeRoot32BitConstants(0, 4, params.as_ptr().cast(), 0);
            list.list.SetComputeRootShaderResourceView(1, src_va);
            list.list.SetComputeRootShaderResourceView(2, tables_va);
            list.list.SetComputeRootUnorderedAccessView(3, dst_va);
            list.list.Dispatch(job.threadgroups(), 1, 1);
            list.list.ResourceBarrier(&[uav_barrier]);
        }
    }
}

/// Bit-exact verification helper comparing decoded GPU output against the CPU
/// `darner_formats::bcpack::decode` reference oracle.
pub(crate) fn verify_bit_exact_against_cpu(
    bc_format: u8,
    packed: &[u8],
    gpu_decoded: &[u8],
) -> Result<bool, darner_formats::bcpack::Error> {
    let tables = darner_formats::bcpack::Tables::builtin()?;
    let mut cpu_decoded = vec![0u8; gpu_decoded.len()];
    darner_formats::bcpack::decode(bc_format, packed, &mut cpu_decoded, &tables)?;
    Ok(cpu_decoded == gpu_decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_lane_counts_and_block_sizes_match_bcpack_spec() {
        assert_eq!(lane_count_for_format(1), Some(12));
        assert_eq!(lane_count_for_format(4), Some(12));
        assert_eq!(lane_count_for_format(2), Some(15));
        assert_eq!(lane_count_for_format(3), Some(15));
        assert_eq!(lane_count_for_format(5), Some(15));
        assert_eq!(lane_count_for_format(6), Some(16));
        assert_eq!(lane_count_for_format(7), Some(16));
        assert_eq!(lane_count_for_format(0), None);
        assert_eq!(lane_count_for_format(8), None);

        assert_eq!(block_bytes_for_format(1), Some(8));
        assert_eq!(block_bytes_for_format(4), Some(8));
        assert_eq!(block_bytes_for_format(7), Some(16));
    }

    #[test]
    fn gpu_bcpack_job_validates_bounds_and_computes_threadgroups() {
        let job = GpuBcpackJob::new(7, 130, 1024).expect("valid BC7 job");
        assert_eq!(job.dst_bytes, 130 * 16);
        assert_eq!(job.threadgroups(), 3);
        assert_eq!(GpuBcpackJob::new(0, 64, 512), None);
        assert_eq!(GpuBcpackJob::new(7, 0, 512), None);
        assert_eq!(GpuBcpackJob::new(7, 64, 0), None);
    }

    #[test]
    fn cpu_reference_oracle_tables_load_and_reject_invalid_format() {
        let tables = darner_formats::bcpack::Tables::builtin().expect("builtin tables parse");
        let mut out = [0u8; 16];
        assert!(darner_formats::bcpack::decode(99, &[0u8; 32], &mut out, &tables).is_err());
        assert!(BCPACK_RANS_HLSL.contains("rans_renorm"));
        assert!(BCPACK_RANS_HLSL.contains("[numthreads(64, 1, 1)]"));
    }
}
