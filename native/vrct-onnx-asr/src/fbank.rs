//! Kaldi filterbank features as kaldi-native-fbank computes them (knf 1.23.0 under Kanaria's
//! recognize.py, the copy in sherpa-onnx 2.0.4 under SenseVoice): one OnlineFbank, accept_waveform
//! with the whole utterance, then input_finished. That gives the offline computation's frames (with
//! snip_edges false, the end frames reflect at the true end of the waveform). knf's defaults hold
//! where the options say nothing: no dither, remove_dc_offset, round_to_power_of_two, power
//! spectrum, log with a hard floor at FLT_EPSILON, Kaldi (HTK-formula) mel banks, no energy.
//! The arithmetic is float32 in knf's order except the FFT: knf's kissfft is built with
//! -ffast-math, so its rounding is the compiler's; rustfft in double is used instead, and the
//! features differ from knf's in the last bits (at most 2e-4 on the 28 test clips).
use anyhow::{bail, Context, Result};
use rustfft::{num_complex::Complex64, Fft, FftPlanner};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Window {
    Povey,
    Hamming,
}

/// The knf FbankOptions the models set
#[derive(Clone, Debug)]
pub struct FbankOptions {
    pub sample_rate: f32,
    pub num_bins: usize,
    pub frame_length_ms: f32,
    pub frame_shift_ms: f32,
    pub window: Window,
    pub snip_edges: bool,
    pub preemph: f32,
    pub low_freq: f32,
    /// <= 0: relative to the Nyquist frequency
    pub high_freq: f32,
}

pub struct Fbank {
    pub num_bins: usize,
    /// samples (FrameExtractionOptions::WindowSize / WindowShift / PaddedWindowSize)
    frame_length: usize,
    frame_shift: usize,
    padded: usize,
    snip_edges: bool,
    preemph: f32,
    window: Vec<f32>,
    /// per mel bin: the first FFT bin and the weights from there
    bins: Vec<(usize, Vec<f32>)>,
    fft: Arc<dyn Fft<f64>>,
}

/// MelBanks::MelScale
fn mel_scale(freq: f32) -> f32 {
    1127.0 * (1.0 + freq / 700.0).ln()
}

impl Fbank {
    pub fn new(o: &FbankOptions) -> Result<Self> {
        // FrameExtractionOptions: samp_freq * 0.001f * ms, truncated
        let frame_length = (o.sample_rate * 0.001 * o.frame_length_ms) as usize;
        let frame_shift = (o.sample_rate * 0.001 * o.frame_shift_ms) as usize;
        if o.num_bins < 3 || frame_length < 2 || frame_shift == 0 {
            bail!("bad fbank options: {o:?}");
        }
        let padded = frame_length.next_power_of_two();
        // GetWindow, in double, stored as float
        let a = 2.0 * std::f64::consts::PI / (frame_length - 1) as f64;
        let window = (0..frame_length)
            .map(|i| match o.window {
                Window::Povey => (0.5 - 0.5 * (a * i as f64).cos()).powf(0.85) as f32,
                Window::Hamming => (0.54 - 0.46 * (a * i as f64).cos()) as f32,
            })
            .collect();
        // MelBanks::InitKaldiMelBanks, vtln_warp 1
        let nyquist = 0.5 * o.sample_rate;
        let low_freq = o.low_freq;
        let high_freq = if o.high_freq > 0.0 { o.high_freq } else { nyquist + o.high_freq };
        if low_freq < 0.0 || low_freq >= nyquist || high_freq <= 0.0 || high_freq > nyquist || high_freq <= low_freq {
            bail!("bad mel frequencies {low_freq}..{high_freq} for nyquist {nyquist}");
        }
        let fft_bin_width = o.sample_rate / padded as f32;
        let (mel_low, mel_high) = (mel_scale(low_freq), mel_scale(high_freq));
        let delta = (mel_high - mel_low) / (o.num_bins + 1) as f32;
        let mut bins = Vec::with_capacity(o.num_bins);
        for bin in 0..o.num_bins {
            let left = mel_low + bin as f32 * delta;
            let center = mel_low + (bin + 1) as f32 * delta;
            let right = mel_low + (bin + 2) as f32 * delta;
            let mut first = None;
            let mut weights = vec![];
            for i in 0..padded / 2 {
                let mel = mel_scale(fft_bin_width * i as f32);
                if mel > left && mel < right {
                    let weight = if mel <= center { (mel - left) / (center - left) } else { (right - mel) / (right - center) };
                    let start = *first.get_or_insert(i);
                    weights.resize(i - start, 0.0);
                    weights.push(weight);
                }
            }
            bins.push((first.context("num_mel_bins too large")?, weights));
        }
        let fft = FftPlanner::new().plan_fft_forward(padded);
        Ok(Self { num_bins: o.num_bins, frame_length, frame_shift, padded, snip_edges: o.snip_edges, preemph: o.preemph, window, bins, fft })
    }

    /// NumFrames(n, flush=true)
    pub fn num_frames(&self, num_samples: usize) -> usize {
        match self.snip_edges {
            true if num_samples < self.frame_length => 0,
            true => 1 + (num_samples - self.frame_length) / self.frame_shift,
            false => (num_samples + self.frame_shift / 2) / self.frame_shift,
        }
    }

    /// The fewest samples that make `frames` frames (num_frames' inverse)
    pub fn samples_for(&self, frames: usize) -> usize {
        match self.snip_edges {
            _ if frames == 0 => 0,
            true => self.frame_length + (frames - 1) * self.frame_shift,
            false => frames * self.frame_shift - self.frame_shift / 2,
        }
    }

    /// Features of `samples` (mono, at the options' rate, in the model's scale), row-major
    /// [num_frames][num_bins]. Empty input gives no frames.
    pub fn compute(&self, samples: &[f32]) -> Vec<f32> {
        let n = samples.len() as i64;
        let frames = self.num_frames(samples.len());
        let mut scratch = vec![Complex64::new(0.0, 0.0); self.fft.get_inplace_scratch_len()];
        let mut power = Vec::with_capacity(self.padded / 2 + 1);
        let mut buf = vec![Complex64::new(0.0, 0.0); self.padded];
        let mut out = Vec::with_capacity(frames * self.num_bins);
        // the frame, then zeros up to the padded size
        let mut padded = vec![0f32; self.padded];
        for f in 0..frames {
            let window = &mut padded[..self.frame_length];
            // FirstSampleOfFrame, then ExtractWindow's reflection at both ends
            let start = match self.snip_edges {
                true => (self.frame_shift * f) as i64,
                false => (self.frame_shift * f + self.frame_shift / 2) as i64 - (self.frame_length / 2) as i64,
            };
            for (s, w) in window.iter_mut().enumerate() {
                let mut i = start + s as i64;
                while i < 0 || i >= n {
                    i = if i < 0 { -i - 1 } else { 2 * n - 1 - i };
                }
                *w = samples[i as usize];
            }
            // ProcessWindow: RemoveDcOffset, Preemphasize, window
            let mean = window.iter().sum::<f32>() / self.frame_length as f32;
            window.iter_mut().for_each(|w| *w -= mean);
            for i in (1..self.frame_length).rev() {
                window[i] -= self.preemph * window[i - 1];
            }
            window[0] -= self.preemph * window[0];
            window.iter_mut().zip(&self.window).for_each(|(w, c)| *w *= c);
            for (b, &x) in buf.iter_mut().zip(padded.iter()) {
                *b = Complex64::new(x as f64, 0.0);
            }
            self.fft.process_with_scratch(&mut buf, &mut scratch);
            // ComputePowerSpectrum, in float32 from the float32 spectrum
            power.clear();
            power.extend(buf[..=self.padded / 2].iter().map(|c| (c.re as f32, c.im as f32)).map(|(r, i)| r * r + i * i));
            for (first, weights) in &self.bins {
                let energy = weights.iter().zip(&power[*first..]).fold(0f32, |e, (w, p)| e + w * p);
                out.push(energy.max(f32::EPSILON).ln());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_for_is_the_inverse_of_num_frames() {
        for snip_edges in [false, true] {
            let fbank = Fbank::new(&FbankOptions { sample_rate: 16000.0, num_bins: 80, frame_length_ms: 25.0, frame_shift_ms: 10.0,
                                                   window: Window::Povey, snip_edges, preemph: 0.97, low_freq: 20.0, high_freq: 0.0 }).unwrap();
            assert_eq!(fbank.samples_for(0), 0);
            for frames in [1, 2, 9, 6000, 6001] {
                let n = fbank.samples_for(frames);
                assert_eq!((fbank.num_frames(n), fbank.num_frames(n - 1)), (frames, frames - 1), "{frames} frames, snip_edges {snip_edges}");
            }
        }
    }
}
