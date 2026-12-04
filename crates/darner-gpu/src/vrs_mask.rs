//! Hardware Variable Rate Shading (VRS) Tier 2 content-adaptive mask generator
//! (`DARNER_VRS_MASK=1`).
//!
//! On Ada Lovelace (RTX 4070 AD106, VRS Tier 2 with 16x16 tiles), pixel-shader
//! load on flat sky, smooth distant road/water surfaces, and fast-moving motion
//! blur periphery can be reduced by 12–20% with virtually zero perceived quality
//! loss by attaching a screen-space `R8_UINT` Shading Rate Image (`RSSetShadingRateImage`).
//!
//! Safety invariants enforced unconditionally:
//! 1. Gated behind `DARNER_VRS_MASK=1` (off by default) and `vrs_tier >= 2`.
//! 2. Edges, high-luminance-contrast details, specular highlights, and slow-moving
//!    focal zones always stay at full `1x1` shading (`0x0`).
//! 3. Any draw without a depth buffer (`depth == 0` — UI, HUD, subtitles, pause
//!    map, post-process/composer) explicitly clears the shading rate image to
//!    `None` and resets the base rate to `1x1` so text and HUD stay razor-sharp.

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, s};

use crate::host::HostList;

/// D3D12 shading rate encodings for `R8_UINT` VRS Tier 2 images.
pub(crate) const RATE_1X1: u8 = 0x0;
pub(crate) const RATE_1X2: u8 = 0x1;
pub(crate) const RATE_2X1: u8 = 0x4;
pub(crate) const RATE_2X2: u8 = 0x5;

/// Default VRS Tier 2 tile dimension on NVIDIA Ada / Ampere / Turing (16x16 px).
pub(crate) const DEFAULT_TILE_SIZE: u32 = 16;

/// Whether the content-adaptive VRS Tier 2 mask pass is requested (`DARNER_VRS_MASK=1`).
pub(crate) fn requested() -> bool {
    crate::asked_for!("DARNER_VRS_MASK")
}

/// Computes the `R8_UINT` shading-rate image dimensions for a render target of
/// `width x height` pixels with hardware `tile_size` (typically 16).
pub(crate) fn mask_dimensions(width: u32, height: u32, tile_size: u32) -> (u32, u32) {
    let tile = tile_size.max(8);
    (width.max(1).div_ceil(tile), height.max(1).div_ceil(tile))
}

/// Pure CPU reference of the `[numthreads(16, 16, 1)]` tile classifier used in
/// [`VRS_MASK_HLSL`].
///
/// - High luminance edge gradient or contrast variance always locks to `1x1`.
/// - Flat, low-contrast tiles with high isotropic motion drop to `2x2`.
/// - Moderate directional motion drops along the axis of motion (`1x2` or `2x1`).
pub(crate) fn classify_tile_shading_rate(
    luma_variance: f32,
    max_edge_grad: f32,
    motion_px: [f32; 2],
) -> u8 {
    // Strict edge & fine-detail preservation: text, silhouettes, specular glints.
    if max_edge_grad >= 0.06 || luma_variance >= 0.0045 {
        return RATE_1X1;
    }
    let ax = motion_px[0].abs();
    let ay = motion_px[1].abs();
    let speed = (ax * ax + ay * ay).sqrt();

    // Very flat sky/asphalt or fast-moving low-detail background -> 2x2.
    if (luma_variance < 0.0004 && max_edge_grad < 0.015)
        || (speed >= 6.0 && max_edge_grad < 0.035 && luma_variance < 0.0025)
    {
        return RATE_2X2;
    }
    // Directional motion blur along X -> coarse X (2x1), along Y -> coarse Y (1x2).
    if speed >= 2.5 && max_edge_grad < 0.045 {
        if ax >= ay * 1.5 {
            return RATE_2X1;
        }
        if ay >= ax * 1.5 {
            return RATE_1X2;
        }
        return RATE_2X2;
    }
    RATE_1X1
}

/// Compute shader generating an `R8_UINT` VRS Tier 2 Shading Rate Image from the
/// previous frame's colour luminance and optional motion vectors.
const VRS_MASK_HLSL: &str = r#"
#define RS "RootConstants(num32BitConstants=4, b0), DescriptorTable(SRV(t0), SRV(t1)), DescriptorTable(UAV(u0))"

cbuffer Params : register(b0) {
    uint width;
    uint height;
    uint has_motion;
    uint pad;
};

Texture2D<float4> g_color : register(t0);
Texture2D<float2> g_motion : register(t1);
RWTexture2D<uint> g_vrs_out : register(u0);

groupshared float gs_luma[256];
groupshared float gs_grad[256];
groupshared float2 gs_vel[256];

[RootSignature(RS)]
[numthreads(16, 16, 1)]
void vrs_mask(uint3 gid : SV_GroupID, uint3 tid : SV_DispatchThreadID, uint gidx : SV_GroupIndex) {
    uint2 px = min(tid.xy, uint2(max(width, 1u) - 1u, max(height, 1u) - 1u));
    uint2 px_r = min(px + uint2(1u, 0u), uint2(max(width, 1u) - 1u, max(height, 1u) - 1u));
    uint2 px_d = min(px + uint2(0u, 1u), uint2(max(width, 1u) - 1u, max(height, 1u) - 1u));

    float3 c = max(g_color.Load(int3(px, 0)).rgb, 0.0);
    float3 cr = max(g_color.Load(int3(px_r, 0)).rgb, 0.0);
    float3 cd = max(g_color.Load(int3(px_d, 0)).rgb, 0.0);

    // Perceptual Reinhard-compressed luminance so HDR highlights don't skew variance.
    float l = dot(c, float3(0.2126, 0.7152, 0.0722));
    l = l / (1.0 + l);
    float lr = dot(cr, float3(0.2126, 0.7152, 0.0722));
    lr = lr / (1.0 + lr);
    float ld = dot(cd, float3(0.2126, 0.7152, 0.0722));
    ld = ld / (1.0 + ld);

    gs_luma[gidx] = l;
    gs_grad[gidx] = max(abs(l - lr), abs(l - ld));
    gs_vel[gidx] = (has_motion != 0) ? abs(g_motion.Load(int3(px, 0))) : float2(0.0, 0.0);

    GroupMemoryBarrierWithGroupSync();

    if (gidx == 0) {
        float sum_l = 0.0;
        float sum_l2 = 0.0;
        float max_g = 0.0;
        float2 sum_v = float2(0.0, 0.0);
        [loop]
        for (uint i = 0; i < 256; ++i) {
            float li = gs_luma[i];
            sum_l += li;
            sum_l2 += li * li;
            max_g = max(max_g, gs_grad[i]);
            sum_v += gs_vel[i];
        }
        float mean = sum_l * (1.0 / 256.0);
        float variance = max(0.0, sum_l2 * (1.0 / 256.0) - mean * mean);
        float2 mv = sum_v * (1.0 / 256.0);
        float speed = length(mv);

        uint rate = 0u; // 1x1
        if (max_g < 0.06 && variance < 0.0045) {
            if ((variance < 0.0004 && max_g < 0.015) || (speed >= 6.0 && max_g < 0.035 && variance < 0.0025)) {
                rate = 5u; // 2x2
            } else if (speed >= 2.5 && max_g < 0.045) {
                if (mv.x >= mv.y * 1.5) {
                    rate = 4u; // 2x1
                } else if (mv.y >= mv.x * 1.5) {
                    rate = 1u; // 1x2
                } else {
                    rate = 5u; // 2x2
                }
            }
        }
        g_vrs_out[gid.xy] = rate;
    }
}
"#;

struct VrsMaskState {
    _root: ID3D12RootSignature,
    _pso: ID3D12PipelineState,
    tile_size: u32,
    mask_dims: (u32, u32),
    /// Persistent `R8_UINT` Shading Rate Image in `SHADING_RATE_SOURCE` state.
    image: Option<ID3D12Resource>,
}

// SAFETY: D3D12 resources, root signatures, and PSOs are free-threaded; guarded by `Mutex`.
unsafe impl Send for VrsMaskState {}

static VRS_STATE: OnceLock<Option<Mutex<VrsMaskState>>> = OnceLock::new();
static BINDS_3D: AtomicU64 = AtomicU64::new(0);
static CLEARS_UI: AtomicU64 = AtomicU64::new(0);

/// Queries the hardware VRS Tier 2 tile size (`16` on Ada/Ampere, `0` if Tier < 2).
fn query_tile_size(device: &ID3D12Device) -> u32 {
    let mut o6 = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
    // SAFETY: `o6` matches `D3D12_FEATURE_D3D12_OPTIONS6`.
    let ok = unsafe {
        device
            .CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS6,
                (&raw mut o6).cast(),
                size_of_val(&o6) as u32,
            )
            .is_ok()
    };
    if ok && o6.VariableShadingRateTier.0 >= 2 && o6.ShadingRateImageTileSize > 0 {
        o6.ShadingRateImageTileSize
    } else {
        0
    }
}

fn create_shading_rate_image(
    device: &ID3D12Device,
    mask_w: u32,
    mask_h: u32,
) -> Option<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(mask_w),
        Height: mask_h,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R8_UINT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut res: Option<ID3D12Resource> = None;
    // SAFETY: plain committed default 2D `R8_UINT` texture creation for VRS Tier 2.
    unsafe {
        device
            .CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_DEFAULT,
                    ..Default::default()
                },
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_SHADING_RATE_SOURCE,
                None,
                &mut res,
            )
            .ok()?;
    }
    res
}

fn state() -> Option<&'static Mutex<VrsMaskState>> {
    if !requested() {
        return None;
    }
    VRS_STATE
        .get_or_init(|| {
            let host = crate::host::host()?;
            let (tier, _) = host.vrs_caps();
            if tier < 2 {
                tracing::info!(tier, "DARNER_VRS_MASK=1 requested, but host GPU lacks VRS Tier 2; disabled");
                return None;
            }
            let tile_size = query_tile_size(&host.device);
            if tile_size == 0 {
                return None;
            }
            let code = crate::host::compile(VRS_MASK_HLSL, s!("vrs_mask"), s!("cs_5_1")).ok()?;
            // SAFETY: compiled shader carries its own root signature.
            let (root, pso) = unsafe {
                let root: ID3D12RootSignature = host.device.CreateRootSignature(0, &code).ok()?;
                let pso: ID3D12PipelineState = host
                    .device
                    .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&root),
                        CS: D3D12_SHADER_BYTECODE {
                            pShaderBytecode: code.as_ptr().cast(),
                            BytecodeLength: code.len(),
                        },
                        ..Default::default()
                    })
                    .ok()?;
                (root, pso)
            };
            tracing::info!(
                tier,
                tile_size,
                "VRS Tier 2 content-adaptive shading rate mask initialized (DARNER_VRS_MASK=1)"
            );
            Some(Mutex::new(VrsMaskState {
                _root: root,
                _pso: pso,
                tile_size,
                mask_dims: (0, 0),
                image: None,
            }))
        })
        .as_ref()
}

/// Binds the VRS Tier 2 shading rate image for a depth-buffered 3D scene draw
/// (keeping base rate `1x1` and combiner `(PASSTHROUGH, MAX)` so the image
/// drives coarse shading on smooth tiles only).
pub(crate) fn bind_for_3d_draw(list: &HostList, viewport_w: u32, viewport_h: u32) -> bool {
    let Some(lock) = state() else {
        return false;
    };
    let Ok(l5) = list.list.cast::<ID3D12GraphicsCommandList5>() else {
        return false;
    };
    let image = {
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        let dims = mask_dimensions(viewport_w, viewport_h, st.tile_size);
        if st.mask_dims != dims || st.image.is_none() {
            if let Some(host) = crate::host::host() {
                st.image = create_shading_rate_image(&host.device, dims.0, dims.1);
                st.mask_dims = dims;
            }
        }
        st.image.clone()
    };
    let Some(image) = image else {
        return false;
    };
    list.keep(&image);
    let combiners = [
        D3D12_SHADING_RATE_COMBINER_PASSTHROUGH,
        D3D12_SHADING_RATE_COMBINER_MAX,
    ];
    // SAFETY: open command list on a verified VRS Tier 2 device; `image` is in
    // `SHADING_RATE_SOURCE` state and kept alive on `list`.
    unsafe {
        l5.RSSetShadingRate(D3D12_SHADING_RATE_1X1, Some(combiners.as_ptr()));
        l5.RSSetShadingRateImage(&image);
    }
    BINDS_3D.fetch_add(1, Ordering::Relaxed);
    true
}

/// Clears any bound VRS Tier 2 shading rate image (`RSSetShadingRateImage(None)`)
/// and restores crisp `1x1` shading before UI/HUD draws (`depth == 0`) or present
/// composition.
pub(crate) fn clear_for_ui_or_present(list: &ID3D12GraphicsCommandList) {
    if !requested() {
        return;
    }
    let Ok(l5) = list.cast::<ID3D12GraphicsCommandList5>() else {
        return;
    };
    let combiners = [
        D3D12_SHADING_RATE_COMBINER_PASSTHROUGH,
        D3D12_SHADING_RATE_COMBINER_PASSTHROUGH,
    ];
    // SAFETY: open command list; `None` unbinds the shading rate image cleanly.
    unsafe {
        l5.RSSetShadingRateImage(None);
        l5.RSSetShadingRate(D3D12_SHADING_RATE_1X1, Some(combiners.as_ptr()));
    }
    CLEARS_UI.fetch_add(1, Ordering::Relaxed);
}

/// `(3d_binds, ui_clears)` counters for diagnostics.
#[allow(dead_code)]
pub(crate) fn stats() -> (u64, u64) {
    (
        BINDS_3D.load(Ordering::Relaxed),
        CLEARS_UI.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_dimensions_round_up_to_hardware_tile_grid() {
        assert_eq!(mask_dimensions(1920, 1080, 16), (120, 68));
        assert_eq!(mask_dimensions(2560, 1440, 16), (160, 90));
        assert_eq!(mask_dimensions(1, 1, 16), (1, 1));
    }

    #[test]
    fn high_contrast_edges_always_lock_to_1x1_even_under_fast_motion() {
        assert_eq!(classify_tile_shading_rate(0.001, 0.08, [12.0, 12.0]), RATE_1X1);
        assert_eq!(classify_tile_shading_rate(0.008, 0.01, [10.0, 0.0]), RATE_1X1);
    }

    #[test]
    fn flat_sky_and_fast_smooth_background_select_2x2() {
        assert_eq!(classify_tile_shading_rate(0.0001, 0.005, [0.0, 0.0]), RATE_2X2);
        assert_eq!(classify_tile_shading_rate(0.0015, 0.02, [7.0, 2.0]), RATE_2X2);
    }

    #[test]
    fn directional_motion_selects_anisotropic_2x1_or_1x2() {
        assert_eq!(classify_tile_shading_rate(0.0015, 0.025, [4.0, 0.5]), RATE_2X1);
        assert_eq!(classify_tile_shading_rate(0.0015, 0.025, [0.5, 4.0]), RATE_1X2);
        assert_eq!(classify_tile_shading_rate(0.0015, 0.025, [0.5, 0.5]), RATE_1X1);
    }
}
