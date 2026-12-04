//! Automated benchmark parsing (PresentMon CSV + Darner logs) and image
//! quality comparison (luma SSIM + FLIP-inspired YIQ edge/chroma difference).
//!
//! Runs with zero external crates beyond `xtask`'s existing dependencies.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Args;

/// CLI arguments for `cargo xtask bench`.
#[derive(Args, Debug, Clone)]
pub struct BenchArgs {
    /// Path to a PresentMon CSV capture (`MsBetweenPresents`, `MsGPUActive`, etc.).
    #[arg(long)]
    pub presentmon: Option<PathBuf>,
    /// Path to a Darner runtime log file for VRAM and stutter summaries.
    #[arg(long)]
    pub log: Option<PathBuf>,
    /// Optional reference + test image pair (`PPM P6/P3`, uncompressed `TGA`, or 24/32-bit `BMP`).
    #[arg(long, num_args = 2, value_names = ["REF", "TEST"])]
    pub compare: Option<Vec<PathBuf>>,
    /// Fail if 1% low FPS drops below this floor.
    #[arg(long)]
    pub min_1pct_fps: Option<f64>,
    /// Fail if Dedicated VRAM peak exceeds this ceiling in MiB.
    #[arg(long)]
    pub max_vram_mb: Option<f64>,
    /// Fail if image SSIM falls below this floor (0.0..=1.0).
    #[arg(long)]
    pub min_ssim: Option<f64>,
}

/// Frame-time & GPU-busy summary derived from a PresentMon CSV.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresentMonStats {
    pub frames: usize,
    pub avg_ms: f64,
    pub avg_fps: f64,
    pub p50_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub low_1pct_fps: f64,
    pub low_0_1pct_fps: f64,
    pub gpu_busy_pct: Option<f64>,
}

/// Memory & warning summary parsed from a Darner log.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DarnerLogStats {
    pub peak_dedicated_vram_mb: Option<f64>,
    pub peak_shared_vram_mb: Option<f64>,
    pub peak_system_ram_mb: Option<f64>,
    pub sample_fps: Option<f64>,
    pub sync_warnings: usize,
    pub dred_events: usize,
}

/// Image comparison metrics between a reference capture and a test capture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageDiffStats {
    pub width: u32,
    pub height: u32,
    pub luma_ssim: f64,
    pub flip_mean: f64,
    pub flip_p99: f64,
    pub psnr_db: f64,
}

pub fn run(args: BenchArgs) -> Result<()> {
    if args.presentmon.is_none() && args.log.is_none() && args.compare.is_none() {
        bail!("pass at least one of --presentmon, --log, or --compare <REF> <TEST>");
    }

    if let Some(csv_path) = &args.presentmon {
        let text = fs::read_to_string(csv_path)
            .with_context(|| format!("reading {}", csv_path.display()))?;
        let stats = parse_presentmon_csv(&text)?;
        println!(
            "PresentMon ({} frames): Avg {:.2} FPS ({:.2} ms) | 1% Low {:.2} FPS | 0.1% Low {:.2} FPS | P50 {:.2} ms | P99 {:.2} ms | Max {:.2} ms{}",
            stats.frames,
            stats.avg_fps,
            stats.avg_ms,
            stats.low_1pct_fps,
            stats.low_0_1pct_fps,
            stats.p50_ms,
            stats.p99_ms,
            stats.max_ms,
            stats
                .gpu_busy_pct
                .map_or_else(String::new, |g| format!(" | GPU Busy {g:.1}%")),
        );
        if let Some(floor) = args.min_1pct_fps
            && stats.low_1pct_fps < floor
        {
            bail!(
                "1% low FPS {:.2} is below required floor {:.2}",
                stats.low_1pct_fps,
                floor
            );
        }
    }

    if let Some(log_path) = &args.log {
        let text = fs::read_to_string(log_path)
            .with_context(|| format!("reading {}", log_path.display()))?;
        let stats = parse_darner_log(&text);
        println!(
            "Darner log: Dedicated Peak {} | Shared Peak {} | Sys RAM Peak {} | Sample FPS {} | Sync Warns {} | DRED {}",
            fmt_opt_mb(stats.peak_dedicated_vram_mb),
            fmt_opt_mb(stats.peak_shared_vram_mb),
            fmt_opt_mb(stats.peak_system_ram_mb),
            stats
                .sample_fps
                .map_or_else(|| "n/a".into(), |v| format!("{v:.2}")),
            stats.sync_warnings,
            stats.dred_events,
        );
        if let Some(max_mb) = args.max_vram_mb
            && let Some(peak) = stats.peak_dedicated_vram_mb
            && peak > max_mb
        {
            bail!(
                "Dedicated VRAM peak {peak:.1} MiB exceeds budget {max_mb:.1} MiB"
            );
        }
        if stats.dred_events > 0 {
            bail!("DRED/device-removal events detected ({})", stats.dred_events);
        }
    }

    if let Some(pair) = &args.compare {
        let ref_img = load_image(&pair[0])?;
        let test_img = load_image(&pair[1])?;
        let diff = compare_images(&ref_img, &test_img)?;
        println!(
            "Image compare ({}x{}): SSIM {:.5} | FLIP-mean {:.5} | FLIP-p99 {:.5} | PSNR {:.2} dB",
            diff.width, diff.height, diff.luma_ssim, diff.flip_mean, diff.flip_p99, diff.psnr_db,
        );
        if let Some(min_ssim) = args.min_ssim
            && diff.luma_ssim < min_ssim
        {
            bail!(
                "image SSIM {:.5} is below floor {:.5}",
                diff.luma_ssim,
                min_ssim
            );
        }
    }

    Ok(())
}

fn fmt_opt_mb(v: Option<f64>) -> String {
    v.map_or_else(|| "n/a".into(), |m| format!("{m:.1} MiB"))
}

/// Parses a PresentMon CSV (supports PresentMon 1.x and 2.x column layouts).
pub fn parse_presentmon_csv(csv: &str) -> Result<PresentMonStats> {
    let mut lines = csv.lines().map(str::trim).filter(|l| !l.is_empty());
    let header_line = lines.next().context("empty PresentMon CSV")?;
    let headers: Vec<&str> = header_line.split(',').map(str::trim).collect();

    let ft_idx = find_col(
        &headers,
        &["MsBetweenPresents", "FrameTime", "MsBetweenDisplayChange"],
    )
    .context("missing frame-time column (MsBetweenPresents / FrameTime)")?;
    let gpu_busy_idx = find_col(&headers, &["MsGPUActive", "GPU0Time", "GPUTime"]);

    let mut frame_ms = Vec::new();
    let mut gpu_ms_total = 0.0f64;
    let mut ft_total_for_gpu = 0.0f64;

    for line in lines {
        if line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split(',').map(str::trim).collect();
        let Some(raw_ft) = cols.get(ft_idx) else {
            continue;
        };
        let Ok(ms) = raw_ft.parse::<f64>() else {
            continue;
        };
        if !ms.is_finite() || ms <= 0.0 {
            continue;
        }
        frame_ms.push(ms);
        if let Some(g_idx) = gpu_busy_idx
            && let Some(raw_g) = cols.get(g_idx)
            && let Ok(g) = raw_g.parse::<f64>()
            && g.is_finite()
            && g >= 0.0
        {
            gpu_ms_total += g;
            ft_total_for_gpu += ms;
        }
    }

    if frame_ms.is_empty() {
        bail!("no valid frame samples in PresentMon CSV");
    }

    let frames = frame_ms.len();
    let total_ms: f64 = frame_ms.iter().sum();
    let avg_ms = total_ms / frames as f64;
    let avg_fps = 1000.0 / avg_ms;

    let mut sorted = frame_ms;
    sorted.sort_by(|a, b| a.total_cmp(b));

    let p50_ms = percentile(&sorted, 0.50);
    let p99_ms = percentile(&sorted, 0.99);
    let max_ms = *sorted.last().unwrap_or(&avg_ms);

    // Worst 1% and 0.1% frames by duration (top tail of sorted frame times).
    let low_1pct_ms = worst_tail_mean(&sorted, 0.01);
    let low_0_1pct_ms = worst_tail_mean(&sorted, 0.001);
    let gpu_busy_pct = if ft_total_for_gpu > 0.0 {
        Some(((gpu_ms_total / ft_total_for_gpu) * 100.0).clamp(0.0, 100.0))
    } else {
        None
    };

    Ok(PresentMonStats {
        frames,
        avg_ms,
        avg_fps,
        p50_ms,
        p99_ms,
        max_ms,
        low_1pct_fps: 1000.0 / low_1pct_ms,
        low_0_1pct_fps: 1000.0 / low_0_1pct_ms,
        gpu_busy_pct,
    })
}

fn find_col(headers: &[&str], candidates: &[&str]) -> Option<usize> {
    for &c in candidates {
        if let Some(idx) = headers.iter().position(|h| h.eq_ignore_ascii_case(c)) {
            return Some(idx);
        }
    }
    None
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let idx = ((sorted.len() as f64 - 1.0) * p.clamp(0.0, 1.0)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn worst_tail_mean(sorted: &[f64], fraction: f64) -> f64 {
    let count = ((sorted.len() as f64 * fraction).ceil() as usize).max(1);
    let tail = &sorted[sorted.len().saturating_sub(count)..];
    tail.iter().sum::<f64>() / tail.len() as f64
}

/// Scans a Darner log for VRAM usage peaks, sync warnings, and DRED faults.
pub fn parse_darner_log(log: &str) -> DarnerLogStats {
    let mut stats = DarnerLogStats::default();
    for line in log.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("dedicated") && (lower.contains("vram") || lower.contains("mb") || lower.contains("mib")) {
            if let Some(mb) = extract_mb_value(&lower, "dedicated") {
                stats.peak_dedicated_vram_mb =
                    Some(stats.peak_dedicated_vram_mb.map_or(mb, |p| p.max(mb)));
            }
        }
        if lower.contains("shared") && (lower.contains("mb") || lower.contains("mib")) {
            if let Some(mb) = extract_mb_value(&lower, "shared") {
                stats.peak_shared_vram_mb =
                    Some(stats.peak_shared_vram_mb.map_or(mb, |p| p.max(mb)));
            }
        }
        if (lower.contains("system ram") || lower.contains("commit"))
            && (lower.contains("mb") || lower.contains("mib") || lower.contains("gb"))
            && let Some(mb) = extract_mb_value(&lower, if lower.contains("ram") { "ram" } else { "commit" })
        {
            stats.peak_system_ram_mb = Some(stats.peak_system_ram_mb.map_or(mb, |p| p.max(mb)));
        }
        if lower.contains("fps")
            && let Some(fps) = extract_number_before(&lower, "fps")
        {
            stats.sample_fps = Some(stats.sample_fps.map_or(fps, |p| p.max(fps)));
        }
        if lower.contains("waitforsingleobject") || lower.contains("spin") || lower.contains("sync stall") {
            stats.sync_warnings += 1;
        }
        if lower.contains("device_removed") || lower.contains("dred page fault") || lower.contains("dxgi_error_device") {
            stats.dred_events += 1;
        }
    }
    stats
}

fn extract_mb_value(lower: &str, keyword: &str) -> Option<f64> {
    let pos = lower.find(keyword)?;
    let tail = &lower[pos + keyword.len()..];
    for token in tail.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.')) {
        if let Ok(v) = token.parse::<f64>()
            && v.is_finite()
        {
            // Heuristic: values under 64 accompanied by "gb" are normalized to MiB.
            let after = tail.split(token).nth(1).unwrap_or("");
            if after.trim_start().starts_with("gb") {
                return Some(v * 1024.0);
            }
            return Some(v);
        }
    }
    None
}

fn extract_number_before(lower: &str, unit: &str) -> Option<f64> {
    let pos = lower.find(unit)?;
    let prefix = lower[..pos].trim_end();
    let token = prefix
        .rsplit(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|s| !s.is_empty())?;
    token.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)
}

/// Decoded RGBA8 raster image for headless regression comparisons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbImage {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// Loads uncompressed `PPM` (`P6`/`P3`), `TGA`, or 24/32-bit `BMP` files.
pub fn load_image(path: &Path) -> Result<RgbImage> {
    let bytes = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "ppm" => decode_ppm(&bytes),
        "tga" => decode_tga(&bytes),
        "bmp" => decode_bmp(&bytes),
        _ => bail!(
            "unsupported image extension '{}' (supported: .ppm, .tga, .bmp)",
            ext
        ),
    }
}

pub fn decode_ppm(bytes: &[u8]) -> Result<RgbImage> {
    if bytes.starts_with(b"P6") {
        let mut idx = 2usize;
        let w: u32 = next_ppm_token(bytes, &mut idx)?.parse().context("ppm width")?;
        let h: u32 = next_ppm_token(bytes, &mut idx)?.parse().context("ppm height")?;
        let maxv: u32 = next_ppm_token(bytes, &mut idx)?.parse().context("ppm maxv")?;
        if maxv != 255 {
            bail!("only maxv=255 PPM is supported (got {maxv})");
        }
        // Exactly one whitespace byte separates header from binary pixels.
        idx += 1;
        let expected = (w as usize) * (h as usize) * 3;
        anyhow::ensure!(
            bytes.len() >= idx + expected,
            "truncated P6 PPM payload (need {}, have {})",
            expected,
            bytes.len().saturating_sub(idx)
        );
        return Ok(RgbImage {
            width: w,
            height: h,
            rgb: bytes[idx..idx + expected].to_vec(),
        });
    }
    if bytes.starts_with(b"P3") {
        let text = std::str::from_utf8(bytes).context("utf-8 P3 PPM")?;
        let mut tokens = text
            .lines()
            .map(|l| l.split('#').next().unwrap_or(""))
            .flat_map(str::split_whitespace);
        let _magic = tokens.next();
        let w: u32 = tokens.next().context("ppm width")?.parse()?;
        let h: u32 = tokens.next().context("ppm height")?.parse()?;
        let maxv: u32 = tokens.next().context("ppm maxv")?.parse()?;
        anyhow::ensure!(maxv == 255, "only maxv=255 P3 PPM supported");
        let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
        for t in tokens.take((w as usize) * (h as usize) * 3) {
            rgb.push(t.parse::<u8>()?);
        }
        anyhow::ensure!(rgb.len() == (w as usize) * (h as usize) * 3, "truncated P3 PPM");
        return Ok(RgbImage { width: w, height: h, rgb });
    }
    bail!("not a valid P3 or P6 PPM header")
}

fn next_ppm_token<'a>(bytes: &'a [u8], idx: &mut usize) -> Result<&'a str> {
    while *idx < bytes.len() {
        while *idx < bytes.len() && bytes[*idx].is_ascii_whitespace() {
            *idx += 1;
        }
        if *idx < bytes.len() && bytes[*idx] == b'#' {
            while *idx < bytes.len() && bytes[*idx] != b'\n' {
                *idx += 1;
            }
            continue;
        }
        break;
    }
    let start = *idx;
    while *idx < bytes.len() && !bytes[*idx].is_ascii_whitespace() {
        *idx += 1;
    }
    anyhow::ensure!(start < *idx, "unexpected EOF in PPM header");
    Ok(std::str::from_utf8(&bytes[start..*idx])?)
}

pub fn decode_tga(bytes: &[u8]) -> Result<RgbImage> {
    anyhow::ensure!(bytes.len() >= 18, "TGA too short");
    let id_len = bytes[0] as usize;
    let image_type = bytes[2];
    anyhow::ensure!(image_type == 2, "only uncompressed true-color TGA (type 2) is supported");
    let w = u16::from_le_bytes([bytes[12], bytes[13]]) as u32;
    let h = u16::from_le_bytes([bytes[14], bytes[15]]) as u32;
    let bpp = bytes[16];
    let top_origin = (bytes[17] & 0x20) != 0;
    anyhow::ensure!(bpp == 24 || bpp == 32, "only 24/32-bit TGA supported");
    let stride = (bpp / 8) as usize;
    let offset = 18 + id_len;
    let need = offset + (w as usize) * (h as usize) * stride;
    anyhow::ensure!(bytes.len() >= need, "truncated TGA pixel buffer");
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    for row in 0..h as usize {
        let src_row = if top_origin { row } else { h as usize - 1 - row };
        let row_off = offset + src_row * (w as usize) * stride;
        for col in 0..w as usize {
            let p = row_off + col * stride;
            rgb.push(bytes[p + 2]);
            rgb.push(bytes[p + 1]);
            rgb.push(bytes[p]);
        }
    }
    Ok(RgbImage { width: w, height: h, rgb })
}

pub fn decode_bmp(bytes: &[u8]) -> Result<RgbImage> {
    anyhow::ensure!(bytes.len() >= 54 && &bytes[0..2] == b"BM", "invalid BMP header");
    let data_offset = u32::from_le_bytes(bytes[10..14].try_into()?) as usize;
    let w = i32::from_le_bytes(bytes[18..22].try_into()?);
    let h_raw = i32::from_le_bytes(bytes[22..26].try_into()?);
    let bpp = u16::from_le_bytes(bytes[28..30].try_into()?);
    let compression = u32::from_le_bytes(bytes[30..34].try_into()?);
    anyhow::ensure!(w > 0 && h_raw != 0 && compression == 0 && (bpp == 24 || bpp == 32), "unsupported BMP layout");
    let top_down = h_raw < 0;
    let h = h_raw.unsigned_abs();
    let w = w as u32;
    let px_bytes = (bpp / 8) as usize;
    let row_pitch = ((w as usize * px_bytes) + 3) & !3;
    anyhow::ensure!(bytes.len() >= data_offset + row_pitch * h as usize, "truncated BMP pixel data");
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    for row in 0..h as usize {
        let src_row = if top_down { row } else { h as usize - 1 - row };
        let row_off = data_offset + src_row * row_pitch;
        for col in 0..w as usize {
            let p = row_off + col * px_bytes;
            rgb.push(bytes[p + 2]);
            rgb.push(bytes[p + 1]);
            rgb.push(bytes[p]);
        }
    }
    Ok(RgbImage { width: w, height: h, rgb })
}

/// Computes block-wise luma SSIM, PSNR, and a FLIP-inspired YIQ edge + chroma error map.
pub fn compare_images(a: &RgbImage, b: &RgbImage) -> Result<ImageDiffStats> {
    anyhow::ensure!(
        a.width == b.width && a.height == b.height,
        "image dimension mismatch: {}x{} vs {}x{}",
        a.width,
        a.height,
        b.width,
        b.height
    );
    let w = a.width as usize;
    let h = a.height as usize;
    anyhow::ensure!(w > 0 && h > 0, "empty image");
    let n = w * h;

    let to_luma = |rgb: &[u8]| -> Vec<f64> {
        rgb.chunks_exact(3)
            .map(|c| 0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64)
            .collect()
    };
    let la = to_luma(&a.rgb);
    let lb = to_luma(&b.rgb);

    // MSE & PSNR
    let mut mse = 0.0f64;
    for i in 0..a.rgb.len() {
        let d = a.rgb[i] as f64 - b.rgb[i] as f64;
        mse += d * d;
    }
    mse /= a.rgb.len() as f64;
    let psnr_db = if mse <= 1e-12 {
        99.0
    } else {
        10.0 * ((255.0 * 255.0) / mse).log10()
    };

    // 8x8 windowed luma SSIM (Wang et al. 2004).
    const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
    const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);
    let mut ssim_sum = 0.0f64;
    let mut blocks = 0usize;
    let step = if w >= 8 && h >= 8 { 8 } else { 1 };
    let bw = step.min(w);
    let bh = step.min(h);
    let mut y = 0;
    while y + bh <= h {
        let mut x = 0;
        while x + bw <= w {
            let count = (bw * bh) as f64;
            let (mut ma, mut mb) = (0.0, 0.0);
            for dy in 0..bh {
                let row = (y + dy) * w + x;
                for dx in 0..bw {
                    ma += la[row + dx];
                    mb += lb[row + dx];
                }
            }
            ma /= count;
            mb /= count;
            let (mut va, mut vb, mut cov) = (0.0, 0.0, 0.0);
            for dy in 0..bh {
                let row = (y + dy) * w + x;
                for dx in 0..bw {
                    let da = la[row + dx] - ma;
                    let db = lb[row + dx] - mb;
                    va += da * da;
                    vb += db * db;
                    cov += da * db;
                }
            }
            va /= count;
            vb /= count;
            cov /= count;
            let num = (2.0 * ma * mb + C1) * (2.0 * cov + C2);
            let den = (ma * ma + mb * mb + C1) * (va + vb + C2);
            ssim_sum += num / den;
            blocks += 1;
            x += bw;
        }
        y += bh;
    }
    let luma_ssim = if blocks > 0 { ssim_sum / blocks as f64 } else { 1.0 };

    // FLIP-inspired perceptual difference combining opponent-color distance and Sobel edge delta.
    let mut flips = Vec::with_capacity(n);
    for py in 0..h {
        for px in 0..w {
            let idx = py * w + px;
            let ca = &a.rgb[idx * 3..idx * 3 + 3];
            let cb = &b.rgb[idx * 3..idx * 3 + 3];
            let (ya, ia, qa) = rgb_to_yiq(ca);
            let (yb, ib, qb) = rgb_to_yiq(cb);
            let color_err = ((ya - yb).powi(2) * 0.6 + (ia - ib).powi(2) * 0.25 + (qa - qb).powi(2) * 0.15).sqrt();

            let ga = sobel_mag(&la, w, h, px, py) / 255.0;
            let gb = sobel_mag(&lb, w, h, px, py) / 255.0;
            let edge_err = (ga - gb).abs().min(1.0);

            flips.push((0.7 * color_err + 0.3 * edge_err).clamp(0.0, 1.0));
        }
    }
    let flip_mean = flips.iter().sum::<f64>() / n as f64;
    flips.sort_by(|x, y| x.total_cmp(y));
    let flip_p99 = percentile(&flips, 0.99);

    Ok(ImageDiffStats {
        width: a.width,
        height: a.height,
        luma_ssim,
        flip_mean,
        flip_p99,
        psnr_db,
    })
}

fn rgb_to_yiq(c: &[u8]) -> (f64, f64, f64) {
    let r = c[0] as f64 / 255.0;
    let g = c[1] as f64 / 255.0;
    let b = c[2] as f64 / 255.0;
    (
        0.299 * r + 0.587 * g + 0.114 * b,
        0.596 * r - 0.274 * g - 0.322 * b,
        0.211 * r - 0.523 * g + 0.312 * b,
    )
}

fn sobel_mag(luma: &[f64], w: usize, h: usize, x: usize, y: usize) -> f64 {
    let sample = |sx: isize, sy: isize| -> f64 {
        let cx = sx.clamp(0, w as isize - 1) as usize;
        let cy = sy.clamp(0, h as isize - 1) as usize;
        luma[cy * w + cx]
    };
    let (ix, iy) = (x as isize, y as isize);
    let gx = -sample(ix - 1, iy - 1) + sample(ix + 1, iy - 1)
        - 2.0 * sample(ix - 1, iy)
        + 2.0 * sample(ix + 1, iy)
        - sample(ix - 1, iy + 1)
        + sample(ix + 1, iy + 1);
    let gy = -sample(ix - 1, iy - 1) - 2.0 * sample(ix, iy - 1) - sample(ix + 1, iy - 1)
        + sample(ix - 1, iy + 1)
        + 2.0 * sample(ix, iy + 1)
        + sample(ix + 1, iy + 1);
    (gx * gx + gy * gy).sqrt().min(255.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_presentmon_csv_and_computes_percentiles() {
        let mut csv = String::from("Application,MsBetweenPresents,MsGPUActive\n");
        for i in 0..99 {
            let ft = if i % 10 == 0 { 16.0 } else { 15.0 };
            csv.push_str(&format!("darner.exe,{ft:.2},14.00\n"));
        }
        csv.push_str("darner.exe,50.00,45.00\n");

        let stats = parse_presentmon_csv(&csv).expect("parse csv");
        assert_eq!(stats.frames, 100);
        assert!((stats.max_ms - 50.0).abs() < 1e-6);
        assert!((stats.low_1pct_fps - 20.0).abs() < 1e-3);
        assert!(stats.avg_fps > 60.0);
        let busy = stats.gpu_busy_pct.expect("gpu busy");
        assert!(busy > 80.0 && busy < 96.0);
    }

    #[test]
    fn parses_darner_log_vram_and_dred() {
        let log = "\
[info] DXGI Dedicated VRAM 5120 MB, Shared 240 MB
[info] steady 61.4 fps
[warn] Dedicated VRAM 5890 MB, Shared 310 MB, System RAM 9.5 GB
";
        let stats = parse_darner_log(log);
        assert_eq!(stats.peak_dedicated_vram_mb, Some(5890.0));
        assert_eq!(stats.peak_shared_vram_mb, Some(310.0));
        assert_eq!(stats.peak_system_ram_mb, Some(9.5 * 1024.0));
        assert_eq!(stats.sample_fps, Some(61.4));
        assert_eq!(stats.dred_events, 0);
    }

    #[test]
    fn image_compare_distinguishes_identical_and_degraded_ppm() {
        let w = 16u32;
        let h = 16u32;
        let mut header = format!("P6\n{w} {h}\n255\n").into_bytes();
        let mut pixels = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                pixels.push(((x * 15) & 0xff) as u8);
                pixels.push(((y * 15) & 0xff) as u8);
                pixels.push((((x + y) * 7) & 0xff) as u8);
            }
        }
        let mut ppm_a = header.clone();
        ppm_a.extend_from_slice(&pixels);
        let img_a = decode_ppm(&ppm_a).expect("decode P6");

        let identical = compare_images(&img_a, &img_a).expect("identical");
        assert!((identical.luma_ssim - 1.0).abs() < 1e-6);
        assert!(identical.flip_mean < 1e-9);

        for px in pixels.chunks_exact_mut(3) {
            px[0] = px[0].saturating_add(48);
        }
        header.extend_from_slice(&pixels);
        let img_b = decode_ppm(&header).expect("decode P6 B");
        let diff = compare_images(&img_a, &img_b).expect("diff");
        assert!(diff.luma_ssim < 0.99);
        assert!(diff.flip_mean > 0.01);
    }
}
