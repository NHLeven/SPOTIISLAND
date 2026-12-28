use std::f64::consts::PI;

use spotiisland_core::audio::{SpectrumAnalyzer, VocalActivityDetector};

#[test]
fn band_count_has_sixteen_expanded_bands() {
    assert_eq!(SpectrumAnalyzer::BAND_COUNT, 16);
}

#[test]
fn feed_samples_isolates_sine_frequencies_into_expected_sixteen_band_ranges() {
    let cases = [
        (140.0, 1usize, 3usize),
        (500.0, 5usize, 7usize),
        (1350.0, 8usize, 10usize),
        (5000.0, 12usize, 14usize),
    ];

    const SAMPLE_RATE: u32 = 48_000;

    for (freq_hz, min_band, max_band) in cases {
        let analyzer = SpectrumAnalyzer::new();
        let samples: Vec<f32> = (0..2048)
            .map(|i| (0.45 * (2.0 * PI * freq_hz * i as f64 / SAMPLE_RATE as f64).sin()) as f32)
            .collect();

        analyzer.feed_samples(&samples, SAMPLE_RATE);

        let mut levels = [0.0f64; SpectrumAnalyzer::BAND_COUNT];
        analyzer.copy_band_levels(&mut levels);

        let mut max_band_idx = 0usize;
        for b in 1..SpectrumAnalyzer::BAND_COUNT {
            if levels[b] > levels[max_band_idx] {
                max_band_idx = b;
            }
        }

        assert!(
            (min_band..=max_band).contains(&max_band_idx),
            "freq {freq_hz}Hz peaked at band {max_band_idx}, expected {min_band}..={max_band}"
        );
        assert!(
            levels[max_band_idx] > 0.25,
            "expected peak band {max_band_idx} > 0.25, got {}",
            levels[max_band_idx]
        );
    }
}

#[test]
fn feed_samples_auto_gain_boosts_low_volume_audio_and_decays_on_silence() {
    let analyzer = SpectrumAnalyzer::new();
    const SAMPLE_RATE: u32 = 48_000;
    let quiet: Vec<f32> = (0..2048)
        .map(|i| (0.02 * (2.0 * PI * 1000.0 * i as f64 / SAMPLE_RATE as f64).sin()) as f32)
        .collect();

    analyzer.feed_samples(&quiet, SAMPLE_RATE);

    let levels = analyzer.band_levels();
    assert!(
        levels[8] > 0.15,
        "expected AGC to boost 1000Hz band 8, got {}",
        levels[8]
    );

    for _ in 0..30 {
        analyzer.decay_toward_silence(0.75);
    }

    let decayed = analyzer.band_levels();
    assert!(decayed.iter().all(|&v| v == 0.0));
}

#[test]
fn vocal_activity_detector_detects_center_formant_and_rejects_wide_stereo_and_bass() {
    const SAMPLE_RATE: u32 = 48_000;
    let detector = VocalActivityDetector::new();

    // 1. Center vocal formant (~1000 Hz, mid > 0, side == 0)
    let mut mid = vec![0.0f32; 2048];
    let mut side = vec![0.0f32; 2048];
    for i in 0..mid.len() {
        mid[i] = (0.35 * (2.0 * PI * 1000.0 * i as f64 / SAMPLE_RATE as f64).sin()) as f32;
        side[i] = 0.0;
    }
    detector.feed_stereo_samples(&mid, &side, SAMPLE_RATE);
    let center = detector.metrics(true);
    assert!(
        center.vocal_activity > 0.35,
        "expected strong vocal activity, got {}",
        center.vocal_activity
    );
    assert!(
        center.vocal_ratio > 0.60,
        "expected high vocal ratio, got {}",
        center.vocal_ratio
    );

    // 2. Wide out-of-phase stereo (mid == 0, side > 0)
    let wide_detector = VocalActivityDetector::new();
    for i in 0..mid.len() {
        mid[i] = 0.0;
        side[i] = (0.35 * (2.0 * PI * 1000.0 * i as f64 / SAMPLE_RATE as f64).sin()) as f32;
    }
    wide_detector.feed_stereo_samples(&mid, &side, SAMPLE_RATE);
    let wide = wide_detector.metrics(true);
    assert!(
        wide.vocal_activity < 0.12,
        "expected wide stereo suppressed, got {}",
        wide.vocal_activity
    );

    // 3. Low bass only (80 Hz)
    let bass_detector = VocalActivityDetector::new();
    for i in 0..mid.len() {
        mid[i] = (0.40 * (2.0 * PI * 80.0 * i as f64 / SAMPLE_RATE as f64).sin()) as f32;
    }
    bass_detector.feed_mono_samples(&mid, SAMPLE_RATE);
    let bass = bass_detector.metrics(true);
    assert!(
        bass.vocal_activity < 0.12,
        "expected bass-only suppressed, got {}",
        bass.vocal_activity
    );
}

#[test]
fn vocal_activity_detector_detects_syllable_onset_and_decays_to_silence() {
    const SAMPLE_RATE: u32 = 48_000;
    let detector = VocalActivityDetector::new();

    let quiet = vec![0.0f32; 1024];
    detector.feed_mono_samples(&quiet, SAMPLE_RATE);
    assert_eq!(detector.metrics(true).vocal_activity, 0.0);

    let onset: Vec<f32> = (0..1024)
        .map(|i| {
            let t = 2.0 * PI * i as f64 / SAMPLE_RATE as f64;
            ((0.18 * (450.0 * t).sin())
                + (0.24 * (1050.0 * t).sin())
                + (0.14 * (2100.0 * t).sin())) as f32
        })
        .collect();
    detector.feed_mono_samples(&onset, SAMPLE_RATE);
    let active = detector.metrics(true);
    assert!(
        active.syllable_onset > 0.15,
        "expected syllable onset spike, got {}",
        active.syllable_onset
    );

    detector.decay_toward_silence(0.0);
    let silenced = detector.metrics(false);
    assert_eq!(silenced.vocal_activity, 0.0);
    assert_eq!(silenced.syllable_onset, 0.0);
    assert_eq!(silenced.vocal_ratio, 0.0);
}
