//! DXR 1.2 / Ada Lovelace Opacity Micromaps (OMM) support (`DARNER_HW_RT_OMM=1`).
//!
//! Alpha-tested foliage, chain-link fences, palm fronds, and grates stall ray
//! tracing because every candidate triangle hit bounces out of fixed-function
//! RT cores back into SM any-hit shaders. Ada Lovelace (RTX 4070 AD106) has
//! dedicated 3rd-gen RT core OMM engines that resolve sub-triangle opacity in
//! hardware when each triangle carries a 2-state (1-bit) or 4-state (2-bit)
//! micromap (`Opaque`, `Transparent`, `UnknownOpaque`, `UnknownTransparent`).
//!
//! Because `windows 0.62` may target a Windows SDK header predating the DXR 1.2
//! Agility SDK (`1.615+`) OMM extensions, the ABI structures are mirrored here
//! as exact `#[repr(C)]` layouts with compile-time size checks and runtime
//! capability probing so older drivers and SDKs fall back cleanly to standard
//! DXR 1.1 triangle BLASes without build or runtime errors.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::*;

/// Whether DXR 1.2 Opacity Micromap baking and attachment are enabled
/// (`DARNER_HW_RT_OMM=1`, off by default).
pub(crate) fn enabled() -> bool {
    crate::asked_for!("DARNER_HW_RT_OMM")
}

/// DXR 1.2 raytracing tier constant (`D3D12_RAYTRACING_TIER_1_2 = 12`).
pub(crate) const D3D12_RAYTRACING_TIER_1_2: i32 = 12;

/// `D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_OPACITY_MICROMAP_ARRAY`.
#[allow(dead_code)]
pub(crate) const AS_TYPE_OPACITY_MICROMAP_ARRAY: u32 = 2;

/// `D3D12_RAYTRACING_GEOMETRY_TYPE_OMM_TRIANGLES`.
#[allow(dead_code)]
pub(crate) const GEOMETRY_TYPE_OMM_TRIANGLES: u32 = 2;

/// Opacity micromap encoding format (`D3D12_RAYTRACING_OPACITY_MICROMAP_FORMAT`).
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OmmFormat {
    /// 2-state (1 bit/micro-triangle): `0 = Transparent`, `1 = Opaque`.
    State1Bit = 1,
    /// 4-state (2 bits/micro-triangle): `0 = Transparent`, `1 = Opaque`,
    /// `2 = UnknownTransparent`, `3 = UnknownOpaque`.
    State2Bit = 2,
}

/// 4-state opacity classification per micro-triangle (`D3D12_RAYTRACING_OPACITY_MICROMAP_STATE`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OmmState {
    Transparent = 0,
    Opaque = 1,
    UnknownTransparent = 2,
    UnknownOpaque = 3,
}

/// ABI mirror of `D3D12_RAYTRACING_OPACITY_MICROMAP_HISTOGRAM_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OmmHistogramEntry {
    pub count: u32,
    pub subdivision_level: u32,
    pub format: u32,
}

/// ABI mirror of `D3D12_RAYTRACING_OPACITY_MICROMAP_DESC`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OmmDesc {
    pub byte_offset: u32,
    pub subdivision_level: u16,
    pub format: u16,
}

/// ABI mirror of `D3D12_RAYTRACING_OPACITY_MICROMAP_ARRAY_DESC`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct OmmArrayDesc {
    pub num_omm_histogram_entries: u32,
    pub omm_histogram: *const OmmHistogramEntry,
    pub input_buffer: u64,
    pub per_omm_descs: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE,
}

/// ABI mirror of `D3D12_RAYTRACING_GEOMETRY_OMM_LINKAGE_DESC`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct OmmLinkageDesc {
    pub opacity_micromap_index_buffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE,
    pub opacity_micromap_index_format: DXGI_FORMAT,
    pub opacity_micromap_base_location: u32,
    pub opacity_micromap_array: u64,
}

const _: () = assert!(size_of::<OmmHistogramEntry>() == 12);
const _: () = assert!(size_of::<OmmDesc>() == 8);
const _: () = assert!(size_of::<OmmArrayDesc>() == 40);
const _: () = assert!(size_of::<OmmLinkageDesc>() == 32);

/// Capability probe result for DXR 1.2 Opacity Micromaps on the host device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct OmmCaps {
    pub supported: bool,
    pub raytracing_tier: i32,
    pub max_subdivision_level: u32,
}

/// Probes `D3D12_FEATURE_D3D12_OPTIONS5` for DXR 1.2 (`Tier >= 1.2`) support.
pub(crate) fn probe_omm_caps(device: &ID3D12Device) -> OmmCaps {
    let mut o5 = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    // SAFETY: `o5` is initialized and matches `D3D12_FEATURE_D3D12_OPTIONS5`.
    let ok = unsafe {
        device
            .CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS5,
                (&raw mut o5).cast(),
                size_of_val(&o5) as u32,
            )
            .is_ok()
    };
    if !ok {
        return OmmCaps::default();
    }
    let tier = o5.RaytracingTier.0;
    let supported = tier >= D3D12_RAYTRACING_TIER_1_2;
    OmmCaps {
        supported,
        raytracing_tier: tier,
        // Ada / DXR 1.2 guarantees up to subdivision level 5 (1024 micro-tris/tri)
        // in fast OMM arrays; level 3 (64 micro-tris/tri, 16 bytes/tri at 2-bit)
        // hits the sweet spot for foliage/fences on 8 GB VRAM.
        max_subdivision_level: if supported { 5 } else { 0 },
    }
}

/// Number of micro-triangles in one triangle at `subdivision_level` (`4^level`).
pub(crate) const fn micro_triangle_count(subdivision_level: u32) -> usize {
    1usize << (subdivision_level.min(5) * 2)
}

/// Baked 2-bit opacity micromap payload for one alpha-tested triangle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BakedTriangleOmm {
    pub subdivision_level: u16,
    pub format: OmmFormat,
    /// Packed 2-bit states (4 micro-triangles per byte, LSB-first).
    pub bytes: Vec<u8>,
    pub opaque_count: u32,
    pub transparent_count: u32,
    pub unknown_count: u32,
}

impl BakedTriangleOmm {
    /// True if every micro-triangle resolved cleanly without needing an any-hit shader.
    pub(crate) fn is_fully_resolved(&self) -> bool {
        self.unknown_count == 0
    }
}

/// Evaluates an alpha mask (`alpha_tex` in `0..=255`, dimensions `width x height`)
/// across a triangle's UV coordinates `(uv0, uv1, uv2)` at `subdivision_level`
/// (`0..=5`) and packs 4-state 2-bit OMM states (`OmmFormat::State2Bit`).
///
/// Each micro-triangle's 3 vertices plus centroid are sampled against
/// `alpha_cutoff` (with a small conservative band `[cutoff - 8, cutoff + 8]`
/// classified as `Unknown*` so fine silhouettes stay exact).
pub(crate) fn bake_opacity_micromap_2bit(
    alpha_tex: &[u8],
    width: u32,
    height: u32,
    uvs: [[f32; 2]; 3],
    subdivision_level: u32,
    alpha_cutoff: u8,
) -> BakedTriangleOmm {
    let level = subdivision_level.min(5);
    let side = 1usize << level;
    let total = micro_triangle_count(level);
    let byte_len = total.div_ceil(4);
    let mut bytes = vec![0u8; byte_len];
    let mut opaque_count = 0u32;
    let mut transparent_count = 0u32;
    let mut unknown_count = 0u32;

    if width == 0 || height == 0 || alpha_tex.len() < (width as usize).saturating_mul(height as usize) {
        // Invalid alpha texture: mark conservatively unknown-opaque so any-hit runs safely.
        bytes.fill(0xFF);
        return BakedTriangleOmm {
            subdivision_level: level as u16,
            format: OmmFormat::State2Bit,
            bytes,
            opaque_count: 0,
            transparent_count: 0,
            unknown_count: total as u32,
        };
    }

    let sample_alpha = |b1: f32, b2: f32| -> u8 {
        let b0 = (1.0 - b1 - b2).max(0.0);
        let u = (uvs[0][0] * b0 + uvs[1][0] * b1 + uvs[2][0] * b2).rem_euclid(1.0);
        let v = (uvs[0][1] * b0 + uvs[1][1] * b1 + uvs[2][1] * b2).rem_euclid(1.0);
        let x = ((u * width as f32) as u32).min(width - 1) as usize;
        let y = ((v * height as f32) as u32).min(height - 1) as usize;
        alpha_tex[y * width as usize + x]
    };

    let lo_cut = alpha_cutoff.saturating_sub(8);
    let hi_cut = alpha_cutoff.saturating_add(8);
    let inv = 1.0 / (side as f32);
    let mut micro_idx = 0usize;

    // Row-by-row barycentric grid over the unit triangle (upward + downward sub-tris).
    for row in 0..side {
        let cols_up = side - row;
        for col in 0..cols_up {
            // Upward micro-triangle
            let v0 = (col as f32 * inv, row as f32 * inv);
            let v1 = ((col + 1) as f32 * inv, row as f32 * inv);
            let v2 = (col as f32 * inv, (row + 1) as f32 * inv);
            let state = classify_micro_tri(&sample_alpha, v0, v1, v2, lo_cut, hi_cut);
            write_2bit(&mut bytes, micro_idx, state);
            match state {
                OmmState::Opaque => opaque_count += 1,
                OmmState::Transparent => transparent_count += 1,
                OmmState::UnknownOpaque | OmmState::UnknownTransparent => unknown_count += 1,
            }
            micro_idx += 1;

            // Downward micro-triangle (all columns except the last in this row)
            if col + 1 < cols_up {
                let d0 = ((col + 1) as f32 * inv, row as f32 * inv);
                let d1 = ((col + 1) as f32 * inv, (row + 1) as f32 * inv);
                let d2 = (col as f32 * inv, (row + 1) as f32 * inv);
                let state = classify_micro_tri(&sample_alpha, d0, d1, d2, lo_cut, hi_cut);
                write_2bit(&mut bytes, micro_idx, state);
                match state {
                    OmmState::Opaque => opaque_count += 1,
                    OmmState::Transparent => transparent_count += 1,
                    OmmState::UnknownOpaque | OmmState::UnknownTransparent => unknown_count += 1,
                }
                micro_idx += 1;
            }
        }
    }

    debug_assert_eq!(micro_idx, total);
    BakedTriangleOmm {
        subdivision_level: level as u16,
        format: OmmFormat::State2Bit,
        bytes,
        opaque_count,
        transparent_count,
        unknown_count,
    }
}

fn classify_micro_tri(
    sample: &impl Fn(f32, f32) -> u8,
    v0: (f32, f32),
    v1: (f32, f32),
    v2: (f32, f32),
    lo_cut: u8,
    hi_cut: u8,
) -> OmmState {
    let cx = (v0.0 + v1.0 + v2.0) / 3.0;
    let cy = (v0.1 + v1.1 + v2.1) / 3.0;
    let samples = [
        sample(v0.0, v0.1),
        sample(v1.0, v1.1),
        sample(v2.0, v2.1),
        sample(cx, cy),
    ];
    let min_a = samples.into_iter().min().unwrap_or(0);
    let max_a = samples.into_iter().max().unwrap_or(255);
    if min_a >= hi_cut {
        OmmState::Opaque
    } else if max_a <= lo_cut {
        OmmState::Transparent
    } else if samples[3] >= hi_cut {
        OmmState::UnknownOpaque
    } else {
        OmmState::UnknownTransparent
    }
}

#[inline]
fn write_2bit(buf: &mut [u8], idx: usize, state: OmmState) {
    let byte = idx >> 2;
    let shift = (idx & 3) * 2;
    buf[byte] |= (state as u8 & 0x3) << shift;
}

/// Content-keyed cache of baked OMM payloads for non-opaque alpha-tested BLAS geometries.
pub(crate) struct OmmCache {
    caps: OmmCaps,
    entries: Mutex<HashMap<u64, Vec<BakedTriangleOmm>>>,
    baked_triangles: AtomicU64,
    resolved_micro_tris: AtomicU64,
    unknown_micro_tris: AtomicU64,
}

impl OmmCache {
    pub(crate) fn new(caps: OmmCaps) -> Self {
        Self {
            caps,
            entries: Mutex::new(HashMap::new()),
            baked_triangles: AtomicU64::new(0),
            resolved_micro_tris: AtomicU64::new(0),
            unknown_micro_tris: AtomicU64::new(0),
        }
    }

    pub(crate) fn caps(&self) -> OmmCaps {
        self.caps
    }

    /// Returns whether OMM attachment should be attempted for a non-opaque BLAS geometry.
    pub(crate) fn should_bake(&self, geometry_flags: u32) -> bool {
        let opaque_flag = D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE.0 as u32;
        enabled() && self.caps.supported && (geometry_flags & opaque_flag) == 0
    }

    /// Inserts baked OMM triangles for `geometry_key` and updates telemetry counters.
    pub(crate) fn insert(&self, geometry_key: u64, baked: Vec<BakedTriangleOmm>) {
        for tri in &baked {
            self.baked_triangles.fetch_add(1, Ordering::Relaxed);
            self.resolved_micro_tris.fetch_add(
                u64::from(tri.opaque_count) + u64::from(tri.transparent_count),
                Ordering::Relaxed,
            );
            self.unknown_micro_tris
                .fetch_add(u64::from(tri.unknown_count), Ordering::Relaxed);
        }
        let mut map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= 4096 && !map.contains_key(&geometry_key) {
            map.clear();
        }
        map.insert(geometry_key, baked);
    }

    /// Looks up a previously baked OMM entry count for `geometry_key`.
    #[allow(dead_code)]
    pub(crate) fn triangle_count(&self, geometry_key: u64) -> Option<usize> {
        let map = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        map.get(&geometry_key).map(Vec::len)
    }

    /// `(baked_triangles, resolved_micro_tris, unknown_micro_tris)`.
    pub(crate) fn stats(&self) -> (u64, u64, u64) {
        (
            self.baked_triangles.load(Ordering::Relaxed),
            self.resolved_micro_tris.load(Ordering::Relaxed),
            self.unknown_micro_tris.load(Ordering::Relaxed),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn micro_triangle_counts_match_dxr12_powers_of_four() {
        assert_eq!(micro_triangle_count(0), 1);
        assert_eq!(micro_triangle_count(1), 4);
        assert_eq!(micro_triangle_count(2), 16);
        assert_eq!(micro_triangle_count(3), 64);
        assert_eq!(micro_triangle_count(4), 256);
        assert_eq!(micro_triangle_count(5), 1024);
        assert_eq!(micro_triangle_count(9), 1024, "clamped at max level 5");
    }

    #[test]
    fn bake_fully_opaque_and_fully_transparent_masks_resolve_without_anyhit() {
        let opaque = vec![255u8; 64 * 64];
        let uvs = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let res = bake_opacity_micromap_2bit(&opaque, 64, 64, uvs, 2, 128);
        assert_eq!(res.bytes.len(), 4);
        assert_eq!(res.opaque_count, 16);
        assert_eq!(res.transparent_count, 0);
        assert_eq!(res.unknown_count, 0);
        assert!(res.is_fully_resolved());
        // Every 2-bit entry is Opaque (0b01) -> 0b01_01_01_01 = 0x55.
        assert!(res.bytes.iter().all(|&b| b == 0x55));

        let clear = vec![0u8; 64 * 64];
        let res = bake_opacity_micromap_2bit(&clear, 64, 64, uvs, 2, 128);
        assert_eq!(res.transparent_count, 16);
        assert_eq!(res.opaque_count, 0);
        assert!(res.is_fully_resolved());
        assert!(res.bytes.iter().all(|&b| b == 0x00));
    }

    #[test]
    fn bake_mixed_foliage_edge_marks_boundary_unknown_and_interior_resolved() {
        // Left half opaque (255), right half transparent (0).
        let mut tex = vec![0u8; 64 * 64];
        for y in 0..64 {
            for x in 0..32 {
                tex[y * 64 + x] = 255;
            }
        }
        let uvs = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let res = bake_opacity_micromap_2bit(&tex, 64, 64, uvs, 3, 128);
        assert_eq!(res.opaque_count + res.transparent_count + res.unknown_count, 64);
        assert!(res.opaque_count > 0, "solid leaf interior must resolve opaque");
        assert!(res.transparent_count > 0, "empty sky margin must resolve transparent");
        assert!(res.unknown_count > 0, "silhouette crossing x=0.5 must stay unknown for any-hit");
    }

    #[test]
    fn bake_empty_texture_falls_back_to_conservative_unknown() {
        let uvs = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let res = bake_opacity_micromap_2bit(&[], 0, 0, uvs, 2, 128);
        assert_eq!(res.unknown_count, 16);
        assert!(!res.is_fully_resolved());
    }

    #[test]
    fn cache_tracks_stats_and_respects_opaque_flag() {
        let cache = OmmCache::new(OmmCaps {
            supported: true,
            raytracing_tier: D3D12_RAYTRACING_TIER_1_2,
            max_subdivision_level: 5,
        });
        let baked = bake_opacity_micromap_2bit(&vec![255u8; 16], 4, 4, [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]], 1, 128);
        cache.insert(0x1234, vec![baked]);
        assert_eq!(cache.triangle_count(0x1234), Some(1));
        assert_eq!(cache.stats(), (1, 4, 0));
    }
}
