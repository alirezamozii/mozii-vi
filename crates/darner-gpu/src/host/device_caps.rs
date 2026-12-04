//! Host D3D12 device capability probing (`Options1`–`Options21`, SM 6.6–6.10,
//! VRS Tier 1/2, Work Graphs, DXR 1.1/1.2, Enhanced Barriers, ReBAR upload
//! heaps) and startup heap/root requirements.

use super::*;

/// Aggregated host D3D12 capability summary queried once per device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeviceCaps {
    pub(crate) shader_model: (u32, u32),
    pub(crate) wave_lane_min: u32,
    pub(crate) wave_lane_max: u32,
    pub(crate) depth_bounds: bool,
    pub(crate) raytracing_tier: u32,
    pub(crate) vrs_tier: u32,
    pub(crate) additional_shading_rates: bool,
    pub(crate) mesh_shaders: bool,
    pub(crate) enhanced_barriers: bool,
    pub(crate) relaxed_format_casting: bool,
    pub(crate) gpu_upload_heap: bool,
    pub(crate) work_graphs_tier: u32,
}

/// Raw ABI mirror for `D3D12_FEATURE_DATA_D3D12_OPTIONS21` (`WorkGraphsTier`,
/// Agility SDK 1.611+) queried safely via `D3D12_FEATURE(49)`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Options21Probe {
    work_graphs_tier: u32,
    execute_indirect_tier: u32,
    sample_cmp_gradient_or_bias_supported: i32,
    extended_command_info_supported: i32,
}

const D3D12_FEATURE_OPTIONS21_ID: i32 = 49;

/// Probes comprehensive D3D12 capabilities on `device` without failing on
/// older runtimes; unsupported feature queries default cleanly to `0` / `false`.
pub(crate) fn probe_device_caps(device: &ID3D12Device) -> DeviceCaps {
    let mut caps = DeviceCaps::default();
    let mut o1 = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
    // SAFETY: writes `o1` of the given size.
    if unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS1, (&raw mut o1).cast(), size_of_val(&o1) as u32)
            .is_ok()
    } {
        caps.wave_lane_min = o1.WaveLaneCountMin;
        caps.wave_lane_max = o1.WaveLaneCountMax;
    }

    let mut o2 = D3D12_FEATURE_DATA_D3D12_OPTIONS2::default();
    // SAFETY: writes `o2` of the given size.
    if unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS2, (&raw mut o2).cast(), size_of_val(&o2) as u32)
            .is_ok()
    } {
        caps.depth_bounds = o2.DepthBoundsTestSupported.as_bool();
    }

    let mut o5 = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    // SAFETY: writes `o5` of the given size.
    if unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS5, (&raw mut o5).cast(), size_of_val(&o5) as u32)
            .is_ok()
    } {
        caps.raytracing_tier = o5.RaytracingTier.0.max(0) as u32;
    }

    let mut o6 = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
    // SAFETY: writes `o6` of the given size.
    if unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS6, (&raw mut o6).cast(), size_of_val(&o6) as u32)
            .is_ok()
    } {
        caps.vrs_tier = o6.VariableShadingRateTier.0.max(0) as u32;
        caps.additional_shading_rates = o6.AdditionalShadingRatesSupported.as_bool();
    }

    let mut o7 = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
    // SAFETY: writes `o7` of the given size.
    if unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS7, (&raw mut o7).cast(), size_of_val(&o7) as u32)
            .is_ok()
    } {
        caps.mesh_shaders = o7.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED;
    }

    let mut o12 = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
    // SAFETY: writes `o12` of the given size.
    if unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS12, (&raw mut o12).cast(), size_of_val(&o12) as u32)
            .is_ok()
    } {
        caps.enhanced_barriers = o12.EnhancedBarriersSupported.as_bool();
        caps.relaxed_format_casting = o12.RelaxedFormatCastingSupported.as_bool();
    }

    let mut o16 = D3D12_FEATURE_DATA_D3D12_OPTIONS16::default();
    // SAFETY: writes `o16` of the given size.
    if unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS16, (&raw mut o16).cast(), size_of_val(&o16) as u32)
            .is_ok()
    } {
        caps.gpu_upload_heap = o16.GPUUploadHeapSupported.as_bool();
    }

    let mut o21 = Options21Probe::default();
    // SAFETY: `Options21Probe` matches Agility SDK `D3D12_FEATURE_DATA_D3D12_OPTIONS21`; if older runtimes reject the ID, `is_ok()` is false.
    if unsafe {
        device
            .CheckFeatureSupport(
                D3D12_FEATURE(D3D12_FEATURE_OPTIONS21_ID),
                (&raw mut o21).cast(),
                size_of_val(&o21) as u32,
            )
            .is_ok()
    } {
        caps.work_graphs_tier = o21.work_graphs_tier;
    }

    if let Some(sm) = crate::streamline::device_shader_model(device) {
        caps.shader_model = sm;
    }
    caps
}

/// Whether the card called `name` cannot use Resizable BAR at all, so turning it on in the BIOS
/// does nothing (#82): NVIDIA before the RTX 30 series (GTX, RTX 20, TITAN, older Quadro) and
/// AMD before the RX 6000 series. Unknown names count as able.
pub(super) fn no_resizable_bar(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    let nvidia_old = n.contains("GTX")
        || n.contains("RTX 20")
        || n.contains("TITAN")
        || n.contains("QUADRO");
    let amd_old = n.contains("RX 5") || n.contains("RX 4") || n.contains("VEGA") || n.contains("RADEON VII");
    nvidia_old || amd_old
}

/// Every translated shader indexes the descriptor heaps directly (Shader
/// Model 6.6). Windows 10's own Direct3D 12 refuses those root signature
/// flags ("Unsupported bit-flag set (root signature flags c00)"): no pipeline
/// could be made, and the title failed a few seconds later with nothing said
/// of why (RTX 2080 Ti and RTX 2070 reports, Windows 10, 2026-11-27). Said
/// plainly here, and the process ends.
pub(super) fn require_direct_heaps(device: &ID3D12Device) {
    let mut model = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_6 };
    // SAFETY: the feature query writes the structure of the given size.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut model).cast(), size_of_val(&model) as u32)
    };
    let model_ok = asked.is_ok() && model.HighestShaderModel.0 >= D3D_SHADER_MODEL_6_6.0;
    let root_ok = root_with_direct_heaps(device);
    if model_ok && root_ok {
        return;
    }
    let text = format!(
        "Error: this PC's Direct3D 12 cannot run the translated shaders: they need Shader Model 6.6 with directly indexed descriptor heaps (highest shader model here {:#x}; such a root signature was {}). Windows 10's built-in Direct3D 12 does not have it, Windows 11 does; a current graphics driver is needed too.",
        model.HighestShaderModel.0,
        if root_ok { "made" } else { "refused" }
    );
    tracing::error!("{text}");
    println!("{text}");
    std::process::exit(3);
}

fn root_with_direct_heaps(device: &ID3D12Device) -> bool {
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED
                    | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED,
                ..Default::default()
            },
        },
    };
    // SAFETY: the description lives through the calls; the blob is read in
    // full before it is released.
    unsafe {
        let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
        if D3D12SerializeVersionedRootSignature(&desc, &mut blob, None).is_err() {
            return false;
        }
        let Some(blob) = blob else { return false };
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature::<ID3D12RootSignature>(0, bytes).is_ok()
    }
}

impl Host {
    /// Cached comprehensive hardware feature capabilities for this device.
    pub(crate) fn device_caps(&self) -> DeviceCaps {
        static CAPS: OnceLock<DeviceCaps> = OnceLock::new();
        *CAPS.get_or_init(|| {
            let caps = probe_device_caps(&self.device);
            tracing::info!(
                sm = %format!("{}.{}", caps.shader_model.0, caps.shader_model.1),
                wave_min = caps.wave_lane_min,
                wave_max = caps.wave_lane_max,
                dxr_tier = caps.raytracing_tier,
                vrs_tier = caps.vrs_tier,
                enhanced_barriers = caps.enhanced_barriers,
                rebar_upload_heap = caps.gpu_upload_heap,
                work_graphs_tier = caps.work_graphs_tier,
                mesh_shaders = caps.mesh_shaders,
                "host D3D12 device capability summary"
            );
            caps
        })
    }

    /// Whether buffers can lie in the card's memory and be mapped by the CPU
    /// (`D3D12_HEAP_TYPE_GPU_UPLOAD`: a resizable BAR, and a system and driver
    /// that offer it); logged once.
    pub(crate) fn mapped_card_memory(&self) -> bool {
        static THERE: OnceLock<bool> = OnceLock::new();
        *THERE.get_or_init(|| {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS16::default();
            // SAFETY: writes `options` of the given size.
            let ok = unsafe {
                self.device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS16,
                        (&raw mut options).cast(),
                        size_of_val(&options) as u32,
                    )
                    .is_ok()
            };
            let supported = ok && options.GPUUploadHeapSupported.as_bool();
            tracing::info!(supported, "card memory the CPU maps");
            if !supported {
                let build = crate::resource::windows_build();
                if !crate::resource::on_wine() && build.is_some_and(|b| b < crate::resource::SHARE_FROM_BUILD) {
                    tracing::warn!(
                        build = build.unwrap_or(0),
                        "the CPU cannot map the card's memory: this Windows is older than Windows 11 24H2 (build 26100), which GPU upload heaps need besides Resizable BAR; slower, and less tested"
                    );
                    crate::start_notice::add(&["The card's memory is not mapped: this needs Windows 11 24H2", "or newer (and Resizable BAR on) for speed, and the card", "is lost (device removed) far less often", ""]);
                } else if let Some(name) = self.adapter_name().map(|(n, _)| n).filter(|n| no_resizable_bar(n)) {
                    tracing::warn!(
                        card = %name,
                        "the CPU cannot map the card's memory: this card has no Resizable BAR; slower, less tested"
                    );
                    crate::start_notice::add(&["This card has no Resizable BAR, so its memory", "is not mapped: slower, and nothing to change", ""]);
                } else {
                    tracing::warn!(
                        "the CPU cannot map the card's memory: Resizable BAR is off in the BIOS (or the driver is too old for GPU upload heaps); slower, less tested, and in players' logs about three times as many device losses an hour"
                    );
                    crate::start_notice::add(&["Resizable BAR is off: turn it on in the BIOS", "(Above 4G Decoding and Re-Size BAR) for speed,", "and the card is lost (device removed) far less often", ""]);
                }
            }
            supported
        })
    }

    /// Whether the host runs mesh shaders at shader model 6.6 (translated
    /// mesh shaders need both); logged once.
    pub(crate) fn mesh_shaders(&self) -> bool {
        static MESH: OnceLock<bool> = OnceLock::new();
        *MESH.get_or_init(|| {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
            let mut model = D3D12_FEATURE_DATA_SHADER_MODEL {
                HighestShaderModel: D3D_SHADER_MODEL_6_6,
            };
            // SAFETY: each query writes its own structure of the given size.
            let ok = unsafe {
                self.device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS7,
                        (&raw mut options).cast(),
                        size_of_val(&options) as u32,
                    )
                    .is_ok()
                    && self
                        .device
                        .CheckFeatureSupport(
                            D3D12_FEATURE_SHADER_MODEL,
                            (&raw mut model).cast(),
                            size_of_val(&model) as u32,
                        )
                        .is_ok()
            };
            let mesh = ok
                && options.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED
                && model.HighestShaderModel.0 >= D3D_SHADER_MODEL_6_6.0;
            tracing::info!(mesh, "host mesh shader support");
            mesh
        })
    }

    /// Whether the host GPU supports the depth bounds test; logged once.
    pub(crate) fn depth_bounds(&self) -> bool {
        static BOUNDS: OnceLock<bool> = OnceLock::new();
        *BOUNDS.get_or_init(|| {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS2::default();
            // SAFETY: writes `options` of the given size.
            let ok = unsafe {
                self.device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS2,
                        (&raw mut options).cast(),
                        size_of_val(&options) as u32,
                    )
                    .is_ok()
            };
            let supported = ok && options.DepthBoundsTestSupported.as_bool();
            tracing::info!(supported, "host depth bounds support");
            supported
        })
    }

    /// Variable-rate shading tier (0 = unsupported, 1 = per-draw, 2 = tier 2)
    /// and whether additional coarse rates (`2x4`, `4x2`, `4x4`) are supported;
    /// queried and logged once.
    pub(crate) fn vrs_caps(&self) -> (u32, bool) {
        static CAPS: OnceLock<(u32, bool)> = OnceLock::new();
        *CAPS.get_or_init(|| {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
            // SAFETY: writes `options` of the given size.
            let ok = unsafe {
                self.device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS6,
                        (&raw mut options).cast(),
                        size_of_val(&options) as u32,
                    )
                    .is_ok()
            };
            let caps = if ok {
                (
                    options.VariableShadingRateTier.0.max(0) as u32,
                    options.AdditionalShadingRatesSupported.as_bool(),
                )
            } else {
                (0, false)
            };
            tracing::info!(
                tier = caps.0,
                additional_rates = caps.1,
                "host variable-rate shading support"
            );
            caps
        })
    }
}

#[cfg(test)]
mod tests {
    use super::no_resizable_bar;

    #[test]
    fn resizable_bar_by_card_name() {
        for old in [
            "NVIDIA GeForce RTX 2070 SUPER",
            "NVIDIA GeForce GTX 1660 Ti",
            "NVIDIA TITAN RTX",
            "AMD Radeon RX 5700 XT",
            "Radeon RX 580",
            "AMD Radeon RX Vega 64",
        ] {
            assert!(no_resizable_bar(old), "{old}");
        }
        for able in [
            "NVIDIA GeForce RTX 3060",
            "NVIDIA GeForce RTX 5070",
            "NVIDIA GeForce RTX 4070 Laptop GPU",
            "NVIDIA GeForce RTX 4090",
            "AMD Radeon RX 6700 XT",
            "AMD Radeon RX 7900 XTX",
            "AMD Radeon RX 9070 XT",
            "Intel(R) Arc(TM) A770 Graphics",
            "NVIDIA RTX A4000",
        ] {
            assert!(!no_resizable_bar(able), "{able}");
        }
    }
}
