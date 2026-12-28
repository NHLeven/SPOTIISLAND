use std::f64::consts::PI;
use std::sync::{Arc, Mutex};

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

pub const FFT_SIZE: usize = 1024;
pub const BAND_COUNT: usize = 16;

const BAND_RANGES: [(f64, f64); BAND_COUNT] = [
    (45.0, 75.0),
    (75.0, 115.0),
    (115.0, 165.0),
    (165.0, 230.0),
    (230.0, 320.0),
    (320.0, 440.0),
    (440.0, 600.0),
    (600.0, 820.0),
    (820.0, 1120.0),
    (1120.0, 1550.0),
    (1550.0, 2150.0),
    (2150.0, 3000.0),
    (3000.0, 4200.0),
    (4200.0, 5800.0),
    (5800.0, 8200.0),
    (8200.0, 12000.0),
];

struct SpectrumState {
    ring_buffer: [f32; FFT_SIZE],
    hann_window: [f32; FFT_SIZE],
    fft_buffer: Vec<Complex<f64>>,
    band_levels: [f64; BAND_COUNT],
    ring_write_pos: usize,
    filled_count: usize,
    samples_since_fft: usize,
    sample_rate: u32,
    running_peak: f64,
    fft: Arc<dyn Fft<f64>>,
}

/// Thread-safe 16-band FFT audio spectrum analyzer with auto-gain control and spatial/temporal
/// smoothing (exact port of `SpotiIsland.Core.Audio.SpectrumAnalyzer`).
pub struct SpectrumAnalyzer {
    state: Mutex<SpectrumState>,
}

impl Default for SpectrumAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectrumAnalyzer {
    pub const FFT_SIZE: usize = FFT_SIZE;
    pub const BAND_COUNT: usize = BAND_COUNT;

    pub fn new() -> Self {
        let mut hann_window = [0.0f32; FFT_SIZE];
        for (i, slot) in hann_window.iter_mut().enumerate() {
            *slot = (0.5 * (1.0 - ((2.0 * PI * i as f64) / (FFT_SIZE - 1) as f64).cos())) as f32;
        }

        let mut planner = FftPlanner::<f64>::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);

        Self {
            state: Mutex::new(SpectrumState {
                ring_buffer: [0.0; FFT_SIZE],
                hann_window,
                fft_buffer: vec![Complex::new(0.0, 0.0); FFT_SIZE],
                band_levels: [0.0; BAND_COUNT],
                ring_write_pos: 0,
                filled_count: 0,
                samples_since_fft: 0,
                sample_rate: 48_000,
                running_peak: 0.04,
                fft,
            }),
        }
    }

    pub fn feed_samples(&self, mono_samples: &[f32], sample_rate: u32) {
        if mono_samples.is_empty() || sample_rate == 0 {
            return;
        }

        let mut st = self.state.lock().unwrap();
        st.sample_rate = sample_rate;
        for &sample in mono_samples {
            let write_pos = st.ring_write_pos;
            st.ring_buffer[write_pos] = sample;
            st.ring_write_pos = (write_pos + 1) % FFT_SIZE;
            if st.filled_count < FFT_SIZE {
                st.filled_count += 1;
            }

            st.samples_since_fft += 1;
            if st.filled_count >= FFT_SIZE && st.samples_since_fft >= 256 {
                st.samples_since_fft = 0;
                st.process_current_window();
            }
        }

        if st.filled_count >= FFT_SIZE && st.samples_since_fft > 0 && mono_samples.len() >= FFT_SIZE
        {
            st.samples_since_fft = 0;
            st.process_current_window();
        }
    }

    pub fn copy_band_levels(&self, destination: &mut [f64]) {
        assert!(
            destination.len() >= BAND_COUNT,
            "Destination must have length >= {BAND_COUNT}"
        );
        let st = self.state.lock().unwrap();
        destination[..BAND_COUNT].copy_from_slice(&st.band_levels);
    }

    pub fn band_levels(&self) -> [f64; BAND_COUNT] {
        self.state.lock().unwrap().band_levels
    }

    pub fn decay_toward_silence(&self, factor: f64) {
        let clamped = factor.clamp(0.0, 0.99);
        let mut st = self.state.lock().unwrap();
        for level in &mut st.band_levels {
            *level *= clamped;
            if *level < 0.005 {
                *level = 0.0;
            }
        }
    }
}

impl SpectrumState {
    fn process_current_window(&mut self) {
        let mut sum_squares = 0.0f64;
        for i in 0..FFT_SIZE {
            let idx = (self.ring_write_pos + i) % FFT_SIZE;
            let sample = self.ring_buffer[idx] as f64;
            sum_squares += sample * sample;
            self.fft_buffer[i] = Complex::new(sample * self.hann_window[i] as f64, 0.0);
        }

        let rms = (sum_squares / FFT_SIZE as f64).sqrt();
        if rms < 0.0012 {
            for level in &mut self.band_levels {
                *level *= 0.78;
                if *level < 0.005 {
                    *level = 0.0;
                }
            }
            return;
        }

        self.fft.process(&mut self.fft_buffer);

        let hz_per_bin = self.sample_rate as f64 / FFT_SIZE as f64;
        let half_bins = FFT_SIZE / 2;
        let mut raw_bands = [0.0f64; BAND_COUNT];
        let mut smoothed_spatial = [0.0f64; BAND_COUNT];
        let mut frame_peak = 0.0f64;

        for b in 0..BAND_COUNT {
            let (low_hz, high_hz) = BAND_RANGES[b];
            let start_bin = ((low_hz / hz_per_bin).floor() as isize).max(1) as usize;
            let mut end_bin =
                ((high_hz / hz_per_bin).ceil() as isize).min((half_bins - 1) as isize) as usize;
            if end_bin < start_bin {
                end_bin = start_bin;
            }

            let mut sum_mag = 0.0f64;
            let mut max_mag = 0.0f64;
            let mut count = 0usize;

            for bin in start_bin..=end_bin {
                let mag = self.fft_buffer[bin].norm() / FFT_SIZE as f64;
                sum_mag += mag;
                if mag > max_mag {
                    max_mag = mag;
                }
                count += 1;
            }

            let avg_mag = if count > 0 {
                sum_mag / count as f64
            } else {
                0.0
            };
            // Slight treble lift balances natural 1/f music spectrum across 16 bars.
            let tilt = 1.0 + (b as f64 * 0.035);
            let energy = ((max_mag * 0.65) + (avg_mag * 0.35)) * tilt;
            raw_bands[b] = energy;
            if energy > frame_peak {
                frame_peak = energy;
            }
        }

        self.running_peak = frame_peak.max((self.running_peak * 0.992).max(0.025));

        for b in 0..BAND_COUNT {
            let prev = if b > 0 { raw_bands[b - 1] } else { raw_bands[b] };
            let next = if b + 1 < BAND_COUNT {
                raw_bands[b + 1]
            } else {
                raw_bands[b]
            };
            let blended = (prev * 0.18) + (raw_bands[b] * 0.64) + (next * 0.18);
            let normalized = (blended / self.running_peak).clamp(0.0, 1.0);
            smoothed_spatial[b] = normalized.powf(0.68);
        }

        for b in 0..BAND_COUNT {
            let target = smoothed_spatial[b];
            let alpha = if target > self.band_levels[b] {
                0.64
            } else {
                0.22
            };
            self.band_levels[b] += (target - self.band_levels[b]) * alpha;
        }
    }
}
