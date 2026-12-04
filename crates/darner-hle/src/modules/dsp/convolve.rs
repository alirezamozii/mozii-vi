//! The DSP's convolution, computed on the CPU.
//!
//! The title hands over each impulse response already in the coprocessor's
//! layout. Read from the responses the retail title passes to `XDspActivate`
//! (every block below checked against its neighbours): blocks of 2048 floats, each
//! the unscaled 2048-point FFT of a 2048-sample window of the response that
//! starts one block (1024 samples) before that block's own 1024 samples
//! (window k covers samples (k-1)*1024 .. (k+1)*1024, zeros before 0). The
//! bins are interleaved re/im, 0 to 1023 in natural order; bin 0's imaginary
//! slot is 0 (the Nyquist bin is not kept). A last block that starts with
//! the word 0xFFFFACE1 holds the hardware's schedule and is not response data.
//!
//! With windows like that, an input block zero-padded to 2048 samples and
//! multiplied with window k gives, in the second half of the inverse FFT,
//! that block's part of the output k blocks later: each output block is the
//! second half of IFFT(sum over k of X[t-k] * H[k]) / 2048. How the hardware
//! scales its result is not known; `dsp::GAIN` makes up for it.
//!
//! The per-bin multiply-accumulate, the FFT stages with eight or more
//! butterflies to a group and the output's scaling run on
//! `darner-simd`'s float kernels (`DARNER_SIMD_AUDIO=0`: the scalar
//! loops). They do the same arithmetic in the same order per bin, so the
//! output is the same to the bit unless `DARNER_SIMD_FMA=1`.

const N: usize = 2048;
const B: usize = 1024;
const N_512: usize = 1024;
const B_512: usize = 512;
const TRAILER: u32 = 0xFFFF_ACE1;

use darner_simd::float::FloatKernels;

/// The fewest butterflies in a group that go to the vector kernel: one vector's.
const WIDE_STAGE: usize = 8;

/// `DARNER_AUDIO_AVX2=1` (opt-in; set by Ada 8 GB launchers): use runtime-dispatched
/// AVX2+FMA complex-MAC kernels on x86-64 CPUs that advertise both features.
/// Opt-in keeps default non-FMA bit-exactness with the scalar kernel (`DARNER_SIMD_FMA=0`).
fn avx2_fma_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        if std::env::var("DARNER_AUDIO_AVX2").as_deref().map(str::trim) != Some("1") {
            return false;
        }
        #[cfg(target_arch = "x86_64")]
        {
            std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            false
        }
    })
}

/// Runtime-dispatched AVX2+FMA complex multiply-accumulate (`yr += xr*hr - xi*hi`,
/// `yi += xr*hi + xi*hr`) processing 8 bins per iteration with scalar tail.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2", enable = "fma")]
unsafe fn complex_mac_avx2_fma(yr: &mut [f32], yi: &mut [f32], xr: &[f32], xi: &[f32], hr: &[f32], hi: &[f32]) {
    use std::arch::x86_64::*;
    let len = yr.len().min(yi.len()).min(xr.len()).min(xi.len()).min(hr.len()).min(hi.len());
    let mut i = 0usize;
    while i + 8 <= len {
        // SAFETY: `i + 8 <= len` guarantees all six slices have 8 readable/writable f32 lanes.
        unsafe {
            let v_xr = _mm256_loadu_ps(xr.as_ptr().add(i));
            let v_xi = _mm256_loadu_ps(xi.as_ptr().add(i));
            let v_hr = _mm256_loadu_ps(hr.as_ptr().add(i));
            let v_hi = _mm256_loadu_ps(hi.as_ptr().add(i));
            let v_yr = _mm256_loadu_ps(yr.as_ptr().add(i));
            let v_yi = _mm256_loadu_ps(yi.as_ptr().add(i));
            let real_acc = _mm256_fnmadd_ps(v_xi, v_hi, _mm256_fmadd_ps(v_xr, v_hr, v_yr));
            let imag_acc = _mm256_fmadd_ps(v_xi, v_hr, _mm256_fmadd_ps(v_xr, v_hi, v_yi));
            _mm256_storeu_ps(yr.as_mut_ptr().add(i), real_acc);
            _mm256_storeu_ps(yi.as_mut_ptr().add(i), imag_acc);
        }
        i += 8;
    }
    while i < len {
        yr[i] += xr[i] * hr[i] - xi[i] * hi[i];
        yi[i] += xr[i] * hi[i] + xi[i] * hr[i];
        i += 1;
    }
}

/// A complex radix-2 FFT of `size` points (`1024` or `2048`).
struct Fft {
    size: usize,
    cos: Vec<f32>,
    sin: Vec<f32>,
    rev: Vec<u16>,
    /// Each stage's twiddles in a row (`cos[k * step]` for k below the
    /// stage's half, the stage of half `h` from `h - 1` on), and the sines
    /// times the forward and the inverse sign: what the vector kernel loads.
    stage_cos: Vec<f32>,
    stage_sin: [Vec<f32>; 2],
}

impl Fft {
    fn build(size: usize) -> Self {
        let bits = size.trailing_zeros();
        let rev = (0..size).map(|i| (i.reverse_bits() >> (usize::BITS - bits)) as u16).collect();
        let (cos, sin): (Vec<f32>, Vec<f32>) = (0..size / 2)
            .map(|k| {
                let a = -2.0 * std::f64::consts::PI * k as f64 / size as f64;
                (a.cos() as f32, a.sin() as f32)
            })
            .unzip();
        let mut stage_cos = vec![0f32; size - 1];
        let mut stage_sin = [vec![0f32; size - 1], vec![0f32; size - 1]];
        let mut half = 1;
        while half < size {
            let step = size / (2 * half);
            for k in 0..half {
                stage_cos[half - 1 + k] = cos[k * step];
                stage_sin[0][half - 1 + k] = sin[k * step];
                stage_sin[1][half - 1 + k] = -sin[k * step];
            }
            half *= 2;
        }
        Fft { size, cos, sin, rev, stage_cos, stage_sin }
    }
}

fn fft() -> &'static Fft {
    static FFT: std::sync::OnceLock<Fft> = std::sync::OnceLock::new();
    FFT.get_or_init(|| Fft::build(N))
}

fn fft_512() -> &'static Fft {
    static FFT512: std::sync::OnceLock<Fft> = std::sync::OnceLock::new();
    FFT512.get_or_init(|| Fft::build(N_512))
}

fn fft_for_block(block: usize) -> &'static Fft {
    if block == B_512 { fft_512() } else { fft() }
}

impl Fft {
    /// In place; `inverse` flips the sign of the exponent and does not scale.
    #[cfg(test)]
    fn run(&self, re: &mut [f32], im: &mut [f32], inverse: bool) {
        self.run_with(re, im, inverse, darner_simd::float::float_kernels());
    }

    fn run_with(&self, re: &mut [f32], im: &mut [f32], inverse: bool, kernels: FloatKernels) {
        let n = self.size;
        for i in 0..n {
            let j = self.rev[i] as usize;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let sign = if inverse { -1.0 } else { 1.0 };
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            if kernels.vector && half >= WIDE_STAGE {
                let (wr, wi) = (&self.stage_cos[half - 1..len - 1], &self.stage_sin[usize::from(inverse)][half - 1..len - 1]);
                for start in (0..n).step_by(len) {
                    let (ar, br) = re[start..start + len].split_at_mut(half);
                    let (ai, bi) = im[start..start + len].split_at_mut(half);
                    (kernels.butterflies)(ar, ai, br, bi, wr, wi);
                }
                len *= 2;
                continue;
            }
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let (wr, wi) = (self.cos[k * step], sign * self.sin[k * step]);
                    let (a, b) = (start + k, start + k + half);
                    let (br, bi) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                    re[b] = re[a] - br;
                    im[b] = im[a] - bi;
                    re[a] += br;
                    im[a] += bi;
                }
            }
            len *= 2;
        }
    }
}

/// One convolution stream's state (mono or dual-channel stereo, 512- or 1024-frame blocks).
pub(super) struct Convolver {
    block: usize,
    channels: usize,
    /// The response's windows: `parts` blocks of `block` bins per channel, split re/im.
    h_re: Vec<f32>,
    h_im: Vec<f32>,
    parts: usize,
    /// Per-channel input spectrum rings; `head` is the newest slot.
    x_re: [Vec<f32>; 2],
    x_im: [Vec<f32>; 2],
    head: [usize; 2],
    /// Input blocks in a row that were silent per channel.
    quiet: [usize; 2],
}

impl Convolver {
    /// Default 1024-frame mono convolver; `None` when the response layout is invalid.
    #[cfg(test)]
    pub(super) fn new(ir: &[f32]) -> Option<Self> {
        Self::new_for_stream(ir, B, 1)
    }

    /// Creates a mono or stereo convolver for `block` in `{512, 1024}` and
    /// `channels` in `{1, 2}`.
    pub(super) fn new_for_stream(ir: &[f32], block: usize, channels: usize) -> Option<Self> {
        if !matches!(block, B_512 | B) || !matches!(channels, 1 | 2) {
            return None;
        }
        let n = block * 2;
        if ir.is_empty() || !ir.len().is_multiple_of(n) {
            return None;
        }
        let mut blocks = ir.len() / n;
        if ir[(blocks - 1) * n].to_bits() == TRAILER {
            blocks -= 1;
        }
        // trailing windows of zeros add nothing
        while blocks > 0 && ir[(blocks - 1) * n..blocks * n].iter().all(|&v| v == 0.0) {
            blocks -= 1;
        }
        let parts = blocks.max(1);
        let mut h_re = vec![0f32; parts * block];
        let mut h_im = vec![0f32; parts * block];
        for k in 0..blocks {
            let blk = &ir[k * n..(k + 1) * n];
            for bin in 0..block {
                let (r, i) = (blk[2 * bin], blk[2 * bin + 1]);
                // a non-finite value is not response data; leave it out
                h_re[k * block + bin] = if r.is_finite() { r } else { 0.0 };
                h_im[k * block + bin] = if i.is_finite() { i } else { 0.0 };
            }
        }
        let ring = parts * block;
        Some(Self {
            block,
            channels,
            h_re,
            h_im,
            parts,
            x_re: [vec![0f32; ring], if channels == 2 { vec![0f32; ring] } else { Vec::new() }],
            x_im: [vec![0f32; ring], if channels == 2 { vec![0f32; ring] } else { Vec::new() }],
            head: [0, 0],
            quiet: [usize::MAX, usize::MAX],
        })
    }

    /// One block: `block * channels` input samples in, `block * channels` output samples out.
    pub(super) fn process(&mut self, input: &[f32], output: &mut [f32], gain: f32) {
        self.process_with(input, output, gain, darner_simd::float::float_kernels());
    }

    fn process_with(&mut self, input: &[f32], output: &mut [f32], gain: f32, kernels: FloatKernels) {
        if self.channels == 1 {
            self.process_channel(0, input, output, gain, kernels);
            return;
        }
        let b = self.block;
        let mut ch_in = [0f32; B];
        let mut ch_out = [0f32; B];
        for ch in 0..2 {
            for i in 0..b {
                ch_in[i] = input.get(i * 2 + ch).copied().unwrap_or(0.0);
            }
            self.process_channel(ch, &ch_in[..b], &mut ch_out[..b], gain, kernels);
            for i in 0..b {
                if let Some(slot) = output.get_mut(i * 2 + ch) {
                    *slot = ch_out[i];
                }
            }
        }
    }

    fn process_channel(&mut self, ch: usize, input: &[f32], output: &mut [f32], gain: f32, kernels: FloatKernels) {
        let b = self.block;
        let n = b * 2;
        let fft = fft_for_block(b);
        let silent = input.iter().all(|&v| v == 0.0 || !v.is_finite());
        self.quiet[ch] = if silent { self.quiet[ch].saturating_add(1) } else { 0 };
        self.head[ch] = (self.head[ch] + 1) % self.parts;
        let slot = self.head[ch] * b;
        if silent {
            self.x_re[ch][slot..slot + b].fill(0.0);
            self.x_im[ch][slot..slot + b].fill(0.0);
            if self.quiet[ch] >= self.parts {
                output.fill(0.0);
                return;
            }
        } else {
            let mut re = [0f32; N];
            let mut im = [0f32; N];
            for (r, &v) in re[..n].iter_mut().zip(input) {
                *r = if v.is_finite() { v } else { 0.0 };
            }
            fft.run_with(&mut re[..n], &mut im[..n], false, kernels);
            self.x_re[ch][slot..slot + b].copy_from_slice(&re[..b]);
            self.x_im[ch][slot..slot + b].copy_from_slice(&im[..b]);
        }
        // sum over k of X[t-k] * H[k]
        let mut yr = [0f32; N];
        let mut yi = [0f32; N];
        let use_avx2 = kernels.vector && avx2_fma_enabled();
        for k in 0..self.parts {
            let x = ((self.head[ch] + self.parts - k) % self.parts) * b;
            let h = k * b;
            let (xr, xi) = (&self.x_re[ch][x..x + b], &self.x_im[ch][x..x + b]);
            let (hr, hi) = (&self.h_re[h..h + b], &self.h_im[h..h + b]);
            #[cfg(target_arch = "x86_64")]
            if use_avx2 {
                // SAFETY: `avx2_fma_enabled()` verified CPUID AVX2 + FMA support.
                unsafe { complex_mac_avx2_fma(&mut yr[..b], &mut yi[..b], xr, xi, hr, hi) };
                continue;
            }
            let _ = use_avx2;
            (kernels.complex_mac)(&mut yr[..b], &mut yi[..b], xr, xi, hr, hi);
        }
        // the spectrum of a real signal: the upper half mirrors the lower (Nyquist bin stays 0)
        for bin in 1..b {
            yr[n - bin] = yr[bin];
            yi[n - bin] = -yi[bin];
        }
        yi[0] = 0.0;
        fft.run_with(&mut yr[..n], &mut yi[..n], true, kernels);
        let scale = gain / n as f32;
        let out_n = output.len().min(b);
        (kernels.scale)(&mut output[..out_n], &yr[b..b + out_n], scale);
    }
}

/// Builds a response in the hardware layout from time-domain samples, as
/// the title's responses were found to be laid out.
#[cfg(test)]
pub(super) fn layout(ir: &[f32]) -> Vec<f32> {
    layout_block(ir, B)
}

#[cfg(test)]
pub(super) fn layout_block(ir: &[f32], block: usize) -> Vec<f32> {
    let n = block * 2;
    let fft = fft_for_block(block);
    // one window more than the response has blocks: its first half holds the last block
    let blocks = ir.len().div_ceil(block) + 1;
    let mut out = vec![0f32; (blocks + 1) * n];
    for k in 0..blocks {
        let mut re = vec![0f32; n];
        let mut im = vec![0f32; n];
        for (i, r) in re.iter_mut().enumerate() {
            let t = (k * block + i) as isize - block as isize;
            if t >= 0 && (t as usize) < ir.len() {
                *r = ir[t as usize];
            }
        }
        fft.run(&mut re, &mut im, false);
        for bin in 0..block {
            out[k * n + 2 * bin] = re[bin];
            out[k * n + 2 * bin + 1] = if bin == 0 { 0.0 } else { im[bin] };
        }
    }
    out[blocks * n] = f32::from_bits(TRAILER);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_a_direct_convolution_across_blocks() {
        let ir: Vec<f32> = (0..2500).map(|i| ((i * 37 % 101) as f32 - 50.0) / 400.0 * (-(i as f32) / 900.0).exp()).collect();
        let mut c = Convolver::new(&layout(&ir)).unwrap();
        let input: Vec<f32> = (0..B * 5).map(|i| ((i * 13 % 29) as f32 - 14.0) / 20.0).collect();
        let mut got = vec![0f32; B * 5];
        for (i, o) in input.chunks(B).zip(got.chunks_mut(B)) {
            c.process(i, o, 1.0);
        }
        for n in 0..B * 5 {
            let want: f32 = (0..=n).filter(|&m| n - m < ir.len()).map(|m| input[m] * ir[n - m]).sum();
            assert!((got[n] - want).abs() < 2e-3, "sample {n}: {} vs {want}", got[n]);
        }
    }

    #[test]
    fn the_vector_kernels_give_the_scalar_output_to_the_bit() {
        let Some(vector) = darner_simd::float::vector_kernels(false) else { return };
        let scalar = darner_simd::float::SCALAR;
        // Both FFT directions on their own, with values the arithmetic must carry exactly.
        for inverse in [false, true] {
            let mut re: [f32; N] = std::array::from_fn(|i| ((i * 7919 % 257) as f32 - 128.0) / 37.0);
            let mut im: [f32; N] = std::array::from_fn(|i| if i % 97 == 3 { f32::MIN_POSITIVE / 8.0 } else { (i % 13) as f32 * 0.25 });
            let (mut re2, mut im2) = (re, im);
            fft().run_with(&mut re, &mut im, inverse, scalar);
            fft().run_with(&mut re2, &mut im2, inverse, vector);
            assert!(re.iter().zip(&re2).chain(im.iter().zip(&im2)).all(|(a, b)| a.to_bits() == b.to_bits()), "inverse {inverse}");
        }
        // The convolution over several blocks, silence and non-finite input included.
        let ir: Vec<f32> = (0..3100).map(|i| ((i * 53 % 89) as f32 - 44.0) / 300.0).collect();
        let (mut a, mut b) = (Convolver::new(&layout(&ir)).unwrap(), Convolver::new(&layout(&ir)).unwrap());
        for block in 0..8 {
            let input: Vec<f32> = (0..B)
                .map(|i| match block {
                    2 => 0.0,
                    5 if i == 17 => f32::NAN,
                    _ => ((i * 31 + block * 7) % 61) as f32 / 30.0 - 1.0,
                })
                .collect();
            let (mut out_a, mut out_b) = (vec![0f32; B], vec![0f32; B]);
            a.process_with(&input, &mut out_a, 0.75, scalar);
            b.process_with(&input, &mut out_b, 0.75, vector);
            assert!(out_a.iter().zip(&out_b).all(|(x, y)| x.to_bits() == y.to_bits()), "block {block}");
        }
    }

    #[test]
    fn a_silent_ring_gives_silence() {
        let mut c = Convolver::new(&layout(&[1.0, 0.5])).unwrap();
        let mut out = vec![1f32; B];
        for _ in 0..4 {
            c.process(&[0.0; B], &mut out, 1.0);
        }
        assert!(out.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn supports_512_frame_blocks_and_stereo_channels() {
        // 512-frame mono convolution matches direct convolution.
        let ir = [0.0, 0.5, 0.25];
        let mut c512 = Convolver::new_for_stream(&layout_block(&ir, B_512), B_512, 1).unwrap();
        let input: Vec<f32> = (0..B_512).map(|i| ((i * 7 % 19) as f32 - 9.0) / 10.0).collect();
        let mut got = vec![0f32; B_512];
        c512.process(&input, &mut got, 1.0);
        for n in 2..B_512 {
            let want = input[n - 1] * 0.5 + input[n - 2] * 0.25;
            assert!((got[n] - want).abs() < 1e-3, "512-frame sample {n}: {} vs {want}", got[n]);
        }
        // Stereo interleaved 1024-frame convolution isolates L and R cleanly.
        let mut stereo = Convolver::new_for_stream(&layout(&[0.0, 1.0]), B, 2).unwrap();
        let mut st_in = vec![0f32; B * 2];
        for i in 0..B {
            st_in[i * 2] = 0.5;
            st_in[i * 2 + 1] = -0.25;
        }
        let mut st_out = vec![0f32; B * 2];
        stereo.process(&st_in, &mut st_out, 1.0);
        for i in 2..B {
            assert!((st_out[i * 2] - 0.5).abs() < 1e-3);
            assert!((st_out[i * 2 + 1] + 0.25).abs() < 1e-3);
        }
    }

    #[test]
    fn avx2_fma_complex_mac_matches_scalar_within_tolerance() {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
            let n = 35usize; // exercises 4 full 8-wide SIMD chunks + 3-lane scalar tail
            let xr: Vec<f32> = (0..n).map(|i| (i as f32 * 0.13).sin()).collect();
            let xi: Vec<f32> = (0..n).map(|i| (i as f32 * 0.29).cos()).collect();
            let hr: Vec<f32> = (0..n).map(|i| (i as f32 * 0.17 - 1.0) * 0.25).collect();
            let hi: Vec<f32> = (0..n).map(|i| (i as f32 * 0.11 + 0.5) * 0.25).collect();
            let mut yr_s = vec![0.1f32; n];
            let mut yi_s = vec![-0.2f32; n];
            let mut yr_v = yr_s.clone();
            let mut yi_v = yi_s.clone();
            for i in 0..n {
                yr_s[i] += xr[i] * hr[i] - xi[i] * hi[i];
                yi_s[i] += xr[i] * hi[i] + xi[i] * hr[i];
            }
            // SAFETY: CPUID AVX2 + FMA support checked directly above.
            unsafe { complex_mac_avx2_fma(&mut yr_v, &mut yi_v, &xr, &xi, &hr, &hi) };
            for i in 0..n {
                assert!((yr_s[i] - yr_v[i]).abs() < 1e-5, "yr[{i}] mismatch");
                assert!((yi_s[i] - yi_v[i]).abs() < 1e-5, "yi[{i}] mismatch");
            }
        }
    }

    /// One block's time, scalar kernels against vector ones, for responses
    /// of the sizes the title's were seen at. The median of 15 rounds of
    /// 400 blocks each; noise input, so the silent-ring shortcut never fires.
    /// Run with `cargo test --release -p darner-hle --lib block_time -- --ignored --nocapture`.
    #[test]
    #[ignore = "benchmark"]
    fn block_time_scalar_against_vector() {
        let Some(vector) = darner_simd::float::vector_kernels(false) else { return };
        let scalar = darner_simd::float::SCALAR;
        let mut seed = 0x2545_f491u32;
        let mut noise = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 - 0.5
        };
        let input: Vec<f32> = (0..B * 16).map(|_| noise()).collect();
        for samples in [B / 2, 45 * B, 186 * B] {
            let ir: Vec<f32> = (0..samples).map(|_| noise() * 0.01).collect();
            let time = |kernels: FloatKernels| {
                let mut c = Convolver::new(&layout(&ir)).unwrap();
                let mut out = vec![0f32; B];
                let mut rounds: Vec<f64> = (0..15)
                    .map(|_| {
                        let start = std::time::Instant::now();
                        for i in 0..400 {
                            let at = (i % 16) * B;
                            c.process_with(std::hint::black_box(&input[at..at + B]), &mut out, 0.75, kernels);
                        }
                        std::hint::black_box(&out);
                        start.elapsed().as_secs_f64() * 1e6 / 400.0
                    })
                    .collect();
                rounds.sort_by(f64::total_cmp);
                (c.parts, rounds[rounds.len() / 2])
            };
            let (parts, before) = time(scalar);
            let (_, after) = time(vector);
            println!("{parts:>3} response blocks: scalar {before:6.1} us, vector {after:6.1} us a block ({:.2}x)", before / after);
        }
    }
}
