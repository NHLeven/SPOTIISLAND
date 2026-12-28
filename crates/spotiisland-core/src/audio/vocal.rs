use std::f64::consts::PI;
use std::sync::{Arc, Mutex};

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

pub const FFT_SIZE: usize = 1024;
const HOP_SIZE: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VocalFrameMetrics {
    pub vocal_activity: f64,
    pub syllable_onset: f64,
    pub vocal_ratio: f64,
    pub has_recent_audio: bool,
}

impl VocalFrameMetrics {
    pub fn new(
        vocal_activity: f64,
        syllable_onset: f64,
        vocal_ratio: f64,
        has_recent_audio: bool,
    ) -> Self {
        Self {
            vocal_activity,
            syllable_onset,
            vocal_ratio,
            has_recent_audio,
        }
    }
}

struct VocalState {
    mid_ring: [f32; FFT_SIZE],
    side_ring: [f32; FFT_SIZE],
    hann_window: [f32; FFT_SIZE],
    mid_fft: Vec<Complex<f64>>,
    side_fft: Vec<Complex<f64>>,
    prev_log_vocal: [f64; FFT_SIZE / 2],
    ring_write_pos: usize,
    filled_count: usize,
    samples_since_fft: usize,
    sample_rate: u32,
    vocal_peak: f64,
    vocal_floor: f64,
    flux_avg: f64,
    flux_peak: f64,
    vocal_activity: f64,
    syllable_onset: f64,
    vocal_ratio: f64,
    fft: Arc<dyn Fft<f64>>,
}

/// Thread-safe center-channel formant vocal activity + syllable onset detector
/// (exact port of `SpotiIsland.Core.Audio.VocalActivityDetector`).
pub struct VocalActivityDetector {
    state: Mutex<VocalState>,
}

impl Default for VocalActivityDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl VocalActivityDetector {
    pub const FFT_SIZE: usize = FFT_SIZE;

    pub fn new() -> Self {
        let mut hann_window = [0.0f32; FFT_SIZE];
        for (i, slot) in hann_window.iter_mut().enumerate() {
            *slot = (0.5 * (1.0 - ((2.0 * PI * i as f64) / (FFT_SIZE - 1) as f64).cos())) as f32;
        }

        let mut planner = FftPlanner::<f64>::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);

        Self {
            state: Mutex::new(VocalState {
                mid_ring: [0.0; FFT_SIZE],
                side_ring: [0.0; FFT_SIZE],
                hann_window,
                mid_fft: vec![Complex::new(0.0, 0.0); FFT_SIZE],
                side_fft: vec![Complex::new(0.0, 0.0); FFT_SIZE],
                prev_log_vocal: [0.0; FFT_SIZE / 2],
                ring_write_pos: 0,
                filled_count: 0,
                samples_since_fft: 0,
                sample_rate: 48_000,
                vocal_peak: 0.008,
                vocal_floor: 0.001,
                flux_avg: 0.015,
                flux_peak: 0.04,
                vocal_activity: 0.0,
                syllable_onset: 0.0,
                vocal_ratio: 0.0,
                fft,
            }),
        }
    }

    pub fn feed_mono_samples(&self, mono_samples: &[f32], sample_rate: u32) {
        self.feed_stereo_samples(mono_samples, &[], sample_rate);
    }

    pub fn feed_stereo_samples(&self, mid_samples: &[f32], side_samples: &[f32], sample_rate: u32) {
        if mid_samples.is_empty() || sample_rate == 0 {
            return;
        }

        let mut st = self.state.lock().unwrap();
        st.sample_rate = sample_rate;
        let has_side_input = !side_samples.is_empty();

        for (i, &mid) in mid_samples.iter().enumerate() {
            let pos = st.ring_write_pos;
            st.mid_ring[pos] = mid;
            st.side_ring[pos] = if has_side_input && i < side_samples.len() {
                side_samples[i]
            } else {
                0.0
            };
            st.ring_write_pos = (pos + 1) % FFT_SIZE;

            if st.filled_count < FFT_SIZE {
                st.filled_count += 1;
            }

            st.samples_since_fft += 1;
            if st.filled_count >= FFT_SIZE && st.samples_since_fft >= HOP_SIZE {
                st.samples_since_fft = 0;
                st.process_current_window();
            }
        }

        if st.filled_count >= FFT_SIZE && st.samples_since_fft > 0 && mid_samples.len() >= FFT_SIZE {
            st.samples_since_fft = 0;
            st.process_current_window();
        }
    }

    pub fn metrics(&self, has_recent_audio: bool) -> VocalFrameMetrics {
        let st = self.state.lock().unwrap();
        VocalFrameMetrics {
            vocal_activity: st.vocal_activity,
            syllable_onset: st.syllable_onset,
            vocal_ratio: st.vocal_ratio,
            has_recent_audio,
        }
    }

    pub fn decay_toward_silence(&self, factor: f64) {
        let clamped = factor.clamp(0.0, 0.99);
        let mut st = self.state.lock().unwrap();
        if clamped == 0.0 {
            st.vocal_activity = 0.0;
            st.syllable_onset = 0.0;
            st.vocal_ratio = 0.0;
            return;
        }

        st.vocal_activity *= clamped;
        st.syllable_onset *= clamped * 0.78;
        st.vocal_ratio *= clamped.max(0.80);

        if st.vocal_activity < 0.004 {
            st.vocal_activity = 0.0;
        }
        if st.syllable_onset < 0.004 {
            st.syllable_onset = 0.0;
        }
        if st.vocal_ratio < 0.004 {
            st.vocal_ratio = 0.0;
        }
    }
}

impl VocalState {
    fn process_current_window(&mut self) {
        let mut mid_sum_sq = 0.0f64;
        let mut side_sum_sq = 0.0f64;

        for i in 0..FFT_SIZE {
            let idx = (self.ring_write_pos + i) % FFT_SIZE;
            let m = self.mid_ring[idx] as f64;
            let s = self.side_ring[idx] as f64;
            mid_sum_sq += m * m;
            side_sum_sq += s * s;

            let win = self.hann_window[i] as f64;
            self.mid_fft[i] = Complex::new(m * win, 0.0);
            self.side_fft[i] = Complex::new(s * win, 0.0);
        }

        let mid_rms = (mid_sum_sq / FFT_SIZE as f64).sqrt();
        if mid_rms < 0.0012 {
            self.prev_log_vocal.fill(0.0);
            self.vocal_activity *= 0.72;
            self.syllable_onset *= 0.65;
            self.vocal_ratio *= 0.75;
            if self.vocal_activity < 0.004 {
                self.vocal_activity = 0.0;
            }
            if self.syllable_onset < 0.004 {
                self.syllable_onset = 0.0;
            }
            if self.vocal_ratio < 0.004 {
                self.vocal_ratio = 0.0;
            }
            return;
        }

        self.fft.process(&mut self.mid_fft);
        let side_rms = (side_sum_sq / FFT_SIZE as f64).sqrt();
        let use_side = side_rms >= 0.0005;
        if use_side {
            self.fft.process(&mut self.side_fft);
        }

        let hz_per_bin = self.sample_rate as f64 / FFT_SIZE as f64;
        let half_bins = FFT_SIZE / 2;

        let mut bass_sq = 0.0f64;
        let mut chest_sq = 0.0f64;
        let mut formant_sq = 0.0f64;
        let mut presence_sq = 0.0f64;
        let mut side_vocal_sq = 0.0f64;

        let mut flux_sum = 0.0f64;
        let mut flux_max = 0.0f64;
        let mut flux_bins = 0usize;

        for bin in 1..half_bins {
            let freq = bin as f64 * hz_per_bin;
            if !(45.0..=4600.0).contains(&freq) {
                continue;
            }

            let mid_mag = self.mid_fft[bin].norm() / FFT_SIZE as f64;
            let side_mag = if use_side {
                self.side_fft[bin].norm() / FFT_SIZE as f64
            } else {
                0.0
            };

            if freq <= 190.0 {
                bass_sq += mid_mag * mid_mag;
                continue;
            }

            if (200.0..650.0).contains(&freq) {
                let center_mag = (mid_mag - (0.78 * side_mag)).max(0.0);
                chest_sq += center_mag * center_mag;
            } else if (650.0..2600.0).contains(&freq) {
                let center_mag = (mid_mag - (0.85 * side_mag)).max(0.0);
                formant_sq += center_mag * center_mag;
            } else if (2600.0..=4600.0).contains(&freq) {
                let center_mag = (mid_mag - (0.75 * side_mag)).max(0.0);
                presence_sq += center_mag * center_mag;
            }

            if (250.0..=3400.0).contains(&freq) {
                side_vocal_sq += side_mag * side_mag;
            }

            if (250.0..=4200.0).contains(&freq) {
                let flux_center = (mid_mag - (0.82 * side_mag)).max(0.0);
                let curr_log = (1.0 + (24.0 * flux_center)).ln();
                let diff = curr_log - self.prev_log_vocal[bin];
                if diff > 0.0 {
                    flux_sum += diff;
                    if diff > flux_max {
                        flux_max = diff;
                    }
                }
                self.prev_log_vocal[bin] = curr_log;
                flux_bins += 1;
            }
        }

        let bass_energy = bass_sq.sqrt();
        let chest_energy = chest_sq.sqrt();
        let formant_energy = formant_sq.sqrt();
        let presence_energy = presence_sq.sqrt();
        let side_vocal_energy = side_vocal_sq.sqrt();
        let flux = if flux_bins > 0 {
            (flux_sum / flux_bins as f64) + (flux_max * 0.04)
        } else {
            0.0
        };

        let vocal_energy =
            (chest_energy * 0.24) + (formant_energy * 0.56) + (presence_energy * 0.20);
        let accompaniment = (bass_energy * 0.55) + (side_vocal_energy * 0.75) + 0.0004;
        let ratio = (vocal_energy / (vocal_energy + accompaniment)).clamp(0.0, 1.0);
        self.vocal_ratio = ratio;

        let dominance_gate = ((ratio - 0.14) / 0.42).clamp(0.0, 1.0);

        self.vocal_peak = vocal_energy.max((self.vocal_peak * 0.996).max(0.006));
        if vocal_energy < self.vocal_floor {
            self.vocal_floor = (self.vocal_floor * 0.85) + (vocal_energy * 0.15);
        } else {
            self.vocal_floor =
                (self.vocal_peak * 0.35).min((self.vocal_floor * 0.997) + (vocal_energy * 0.003));
        }

        let norm_energy = ((vocal_energy - self.vocal_floor)
            / (self.vocal_peak - self.vocal_floor).max(0.004))
        .clamp(0.0, 1.0);
        let target_activity = norm_energy.powf(0.72) * dominance_gate;
        let alpha = if target_activity > self.vocal_activity {
            0.45
        } else {
            0.20
        };
        self.vocal_activity =
            (self.vocal_activity + ((target_activity - self.vocal_activity) * alpha))
                .clamp(0.0, 1.0);

        self.flux_avg = (self.flux_avg * 0.88) + (flux * 0.12);
        self.flux_peak = flux.max((self.flux_peak * 0.994).max(0.02));
        let raw_onset = if flux > ((self.flux_avg * 1.35) + 0.012) {
            ((flux - self.flux_avg) / self.flux_peak.max(0.025)).clamp(0.0, 1.0) * dominance_gate
        } else {
            0.0
        };
        self.syllable_onset = if raw_onset > self.syllable_onset {
            raw_onset
        } else {
            self.syllable_onset * 0.84
        };

        if self.vocal_activity < 0.004 {
            self.vocal_activity = 0.0;
        }
        if self.syllable_onset < 0.004 {
            self.syllable_onset = 0.0;
        }
    }
}
