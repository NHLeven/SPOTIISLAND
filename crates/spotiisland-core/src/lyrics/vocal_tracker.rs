use crate::audio::VocalFrameMetrics;

/// Real-time vocal-aware karaoke sweep tracker that holds during silent lead-ins,
/// accelerates smoothly on active vocals and syllable onsets, and snaps cleanly on seeks.
#[derive(Debug, Clone, Default)]
pub struct VocalKaraokeTracker {
    line_start_ms: i64,
    line_span_ms: f64,
    est_singing_ms: f64,
    word_count: usize,
    last_position_ms: i64,
    progress: f64,
    is_initialized: bool,
}

impl VocalKaraokeTracker {
    pub fn new() -> Self {
        Self {
            word_count: 1,
            ..Self::default()
        }
    }

    pub fn progress(&self) -> f64 {
        self.progress
    }

    pub fn reset(
        &mut self,
        line_start_ms: i64,
        line_end_ms: Option<i64>,
        word_count: usize,
        syllable_count: usize,
        current_position_ms: i64,
    ) {
        let safe_syllables = syllable_count.max(1) as i64;
        let raw_gap = match line_end_ms {
            Some(end) if end > line_start_ms => end - line_start_ms,
            _ => 2200_i64.max(safe_syllables * 340),
        };

        self.line_start_ms = line_start_ms;
        self.line_span_ms = (raw_gap as f64).clamp(500.0, 14_000.0);

        let syllable_target_ms = (safe_syllables as f64 * 320.0).max(1400.0);
        self.est_singing_ms =
            (raw_gap as f64 * 0.90).clamp(500.0, syllable_target_ms.max(2200.0));
        if (raw_gap as f64) < self.est_singing_ms {
            self.est_singing_ms = (raw_gap as f64 * 0.94).max(450.0);
        }

        self.word_count = word_count.max(1);
        self.progress =
            ((current_position_ms - line_start_ms) as f64 / self.est_singing_ms).clamp(0.0, 1.0);
        self.last_position_ms = current_position_ms;
        self.is_initialized = true;
    }

    pub fn clear(&mut self) {
        self.is_initialized = false;
        self.progress = 0.0;
        self.last_position_ms = 0;
    }

    pub fn update(
        &mut self,
        position_ms: i64,
        is_playing: bool,
        vocal: VocalFrameMetrics,
    ) -> f64 {
        if !self.is_initialized {
            return 0.0;
        }

        // Detect seek jumps cleanly and snap progress immediately.
        if position_ms < self.last_position_ms - 160 || position_ms > self.last_position_ms + 900 {
            self.progress =
                ((position_ms - self.line_start_ms) as f64 / self.est_singing_ms).clamp(0.0, 1.0);
            self.last_position_ms = position_ms;
            return self.progress;
        }

        let dt_ms = (position_ms - self.last_position_ms).clamp(0, 250);
        self.last_position_ms = position_ms;

        if !is_playing || dt_ms <= 0 {
            return self.progress;
        }

        let t_sing =
            ((position_ms - self.line_start_ms) as f64 / self.est_singing_ms).clamp(0.0, 1.0);
        let t_line =
            ((position_ms - self.line_start_ms) as f64 / self.line_span_ms).clamp(0.0, 1.0);

        if !vocal.has_recent_audio {
            self.progress = self.progress.max(t_sing).clamp(0.0, 1.0);
            return self.progress;
        }

        let base_rate = 1.0 / (self.est_singing_ms / 1000.0);
        let dt_sec = dt_ms as f64 / 1000.0;

        let rate_scale = if vocal.vocal_activity < 0.14 {
            if self.progress < 0.04 && t_line < 0.28 {
                0.05
            } else {
                0.14
            }
        } else {
            0.72 + (1.25 * vocal.vocal_activity)
        };

        let word_count_f = self.word_count as f64;
        let onset_nudge = if vocal.vocal_activity >= 0.14 && vocal.syllable_onset > 0.20 {
            (0.18 / word_count_f).min((vocal.syllable_onset - 0.20) * (0.28 / word_count_f))
        } else {
            0.0
        };

        let next = self.progress + (base_rate * rate_scale * dt_sec) + onset_nudge;

        let max_lead = ((t_sing * 1.42) + 0.14).min(1.0);
        let min_floor = if t_line >= 0.84 {
            ((t_line - 0.84) / 0.14).clamp(0.0, 1.0)
        } else if t_sing > 0.24 {
            (t_sing - 0.26).max(0.0)
        } else {
            0.0
        };

        self.progress = self.progress.max(next.min(max_lead)).clamp(min_floor, 1.0);
        self.progress
    }
}
