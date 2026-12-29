//! Lightweight real-time speech noise suppression for 16 kHz mono PCM16 LE audio.
//!
//! Pipeline:
//! 1. 2nd-order Butterworth high-pass filter (~95 Hz cutoff) to remove DC drift, mic bump, and
//!    50/60 Hz mains hum.
//! 2. 256-sample Hann-windowed radix-2 FFT, 50% overlap-add, Ephraim-Malah decision-directed
//!    Wiener spectral gain estimator with a conservative noise-floor tracker (zero external deps,
//!    deterministic, bounded state).

use std::f32::consts::PI;

const FFT_SIZE: usize = 256;
const HOP_SIZE: usize = FFT_SIZE / 2;
const BINS: usize = FFT_SIZE / 2 + 1;
const SAMPLE_RATE: f32 = 16_000.0;
const HPF_CUTOFF_HZ: f32 = 95.0;

/// Decision-directed smoothing weight (`alpha`) and minimum spectral gain floor.
const DD_ALPHA: f32 = 0.94;
const GAIN_FLOOR: f32 = 0.14;
const NOISE_OVER_SUBTRACT: f32 = 1.4;
/// Maximum input samples held inside internal ring/overlap buffers.
const MAX_PENDING: usize = FFT_SIZE * 2;

/// Second-order Butterworth high-pass biquad (Direct Form II Transposed).
#[derive(Clone, Debug)]
struct HighPassBiquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl HighPassBiquad {
    fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let w0 = 2.0 * PI * cutoff_hz / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / std::f32::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos_w0) * 0.5) / a0,
            b1: (-(1.0 + cos_w0)) / a0,
            b2: ((1.0 + cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Real-time noise suppressor operating on 16 kHz mono PCM16 LE chunks.
pub struct NoiseSuppressor {
    hpf: HighPassBiquad,
    window: [f32; FFT_SIZE],
    input_fifo: Vec<f32>,
    output_overlap: [f32; HOP_SIZE],
    output_fifo: Vec<f32>,
    noise_psd: [f32; BINS],
    prev_clean_pow: [f32; BINS],
    frames_seen: u32,
}

impl Default for NoiseSuppressor {
    fn default() -> Self {
        Self::new()
    }
}

impl NoiseSuppressor {
    pub fn new() -> Self {
        let mut window = [0.0f32; FFT_SIZE];
        for (n, w) in window.iter_mut().enumerate() {
            // Periodic Hann window satisfies COLA at 50% overlap when squared/summed cleanly.
            let s = (PI * n as f32 / FFT_SIZE as f32).sin();
            *w = s;
        }
        Self {
            hpf: HighPassBiquad::new(HPF_CUTOFF_HZ, SAMPLE_RATE),
            window,
            input_fifo: Vec::with_capacity(MAX_PENDING),
            output_overlap: [0.0; HOP_SIZE],
            output_fifo: Vec::with_capacity(MAX_PENDING),
            noise_psd: [1e-6; BINS],
            prev_clean_pow: [0.0; BINS],
            frames_seen: 0,
        }
    }

    /// Processes a chunk of mono 16 kHz signed 16-bit LE PCM in place.
    /// Keeps output byte length equal to input byte length (one hop latency).
    pub fn process_pcm16_in_place(&mut self, pcm16: &mut [u8]) {
        let samples = pcm16.len() / 2;
        if samples == 0 {
            return;
        }
        for pair in pcm16.as_chunks_mut::<2>().0 {
            let s = f32::from(i16::from_le_bytes(*pair)) / 32768.0;
            self.input_fifo.push(self.hpf.process(s));
            while self.input_fifo.len() >= FFT_SIZE {
                self.process_frame();
                self.input_fifo.drain(..HOP_SIZE);
            }
        }
        let mut out_idx = 0usize;
        for pair in pcm16.as_chunks_mut::<2>().0 {
            let val = if out_idx < self.output_fifo.len() {
                self.output_fifo[out_idx]
            } else {
                0.0
            };
            out_idx += 1;
            let quantized = (val.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            *pair = quantized.to_le_bytes();
        }
        let drained = out_idx.min(self.output_fifo.len());
        if drained > 0 {
            self.output_fifo.drain(..drained);
        }
        if self.output_fifo.len() > MAX_PENDING {
            let drop_n = self.output_fifo.len() - MAX_PENDING;
            self.output_fifo.drain(..drop_n);
        }
    }

    fn process_frame(&mut self) {
        let mut re = [0.0f32; FFT_SIZE];
        let mut im = [0.0f32; FFT_SIZE];
        for i in 0..FFT_SIZE {
            re[i] = self.input_fifo[i] * self.window[i];
        }
        fft(&mut re, &mut im, false);

        self.frames_seen = self.frames_seen.saturating_add(1);
        let init_frames = self.frames_seen <= 6;

        let mut frame_energy = 0.0f32;
        for k in 0..BINS {
            frame_energy += re[k] * re[k] + im[k] * im[k];
        }
        let avg_noise: f32 = self.noise_psd.iter().sum::<f32>() / BINS as f32;
        let is_likely_noise = init_frames || frame_energy / BINS as f32 <= avg_noise * 2.4;

        for k in 0..BINS {
            let pow = (re[k] * re[k] + im[k] * im[k]).max(1e-12);
            if init_frames {
                let alpha = 1.0 / self.frames_seen as f32;
                self.noise_psd[k] = (1.0 - alpha) * self.noise_psd[k] + alpha * pow;
            } else if is_likely_noise {
                self.noise_psd[k] = 0.90 * self.noise_psd[k] + 0.10 * pow;
            } else if pow < self.noise_psd[k] {
                // Fast downward tracking when instantaneous bin dips below estimate.
                self.noise_psd[k] = 0.75 * self.noise_psd[k] + 0.25 * pow;
            } else {
                // Very slow upward drift prevents speech from poisoning the noise floor.
                self.noise_psd[k] = 0.998 * self.noise_psd[k] + 0.002 * pow;
            }

            let noise = (self.noise_psd[k] * NOISE_OVER_SUBTRACT).max(1e-12);
            let post_snr = (pow / noise).min(100.0);
            let prev_snr = (self.prev_clean_pow[k] / noise).clamp(0.0, 100.0);
            let prior_snr =
                (DD_ALPHA * prev_snr + (1.0 - DD_ALPHA) * (post_snr - 1.0).max(0.0)).max(0.0);
            let gain = (prior_snr / (1.0 + prior_snr)).clamp(GAIN_FLOOR, 1.0);
            let gain = if init_frames { GAIN_FLOOR } else { gain };

            re[k] *= gain;
            im[k] *= gain;
            self.prev_clean_pow[k] = (gain * gain) * pow;

            if k > 0 && k < FFT_SIZE / 2 {
                let sym = FFT_SIZE - k;
                re[sym] = re[k];
                im[sym] = -im[k];
            }
        }

        fft(&mut re, &mut im, true);

        for i in 0..HOP_SIZE {
            let sample = re[i] * self.window[i] + self.output_overlap[i];
            self.output_fifo.push(sample);
        }
        for i in 0..HOP_SIZE {
            self.output_overlap[i] = re[i + HOP_SIZE] * self.window[i + HOP_SIZE];
        }
    }
}

/// In-place iterative radix-2 Cooley-Tukey FFT (`inverse = true` scales by `1/N`).
fn fft(re: &mut [f32; FFT_SIZE], im: &mut [f32; FFT_SIZE], inverse: bool) {
    // Bit-reversal permutation.
    let mut j = 0usize;
    for i in 1..FFT_SIZE {
        let mut bit = FFT_SIZE >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2usize;
    while len <= FFT_SIZE {
        let half = len / 2;
        let angle = sign * 2.0 * PI / len as f32;
        let w_step_re = angle.cos();
        let w_step_im = angle.sin();
        let mut start = 0usize;
        while start < FFT_SIZE {
            let mut w_re = 1.0f32;
            let mut w_im = 0.0f32;
            for k in 0..half {
                let i1 = start + k;
                let i2 = i1 + half;
                let t_re = w_re * re[i2] - w_im * im[i2];
                let t_im = w_re * im[i2] + w_im * re[i2];
                re[i2] = re[i1] - t_re;
                im[i2] = im[i1] - t_im;
                re[i1] += t_re;
                im[i1] += t_im;
                let next_w_re = w_re * w_step_re - w_im * w_step_im;
                let next_w_im = w_re * w_step_im + w_im * w_step_re;
                w_re = next_w_re;
                w_im = next_w_im;
            }
            start += len;
        }
        len <<= 1;
    }

    if inverse {
        let inv_n = 1.0 / FFT_SIZE as f32;
        for x in re.iter_mut() {
            *x *= inv_n;
        }
        for x in im.iter_mut() {
            *x *= inv_n;
        }
    }
}

#[cfg(test)]
#[path = "dsp_tests.rs"]
mod dsp_tests;
