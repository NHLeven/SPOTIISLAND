//! Pure-Rust DIP geometry, hit-testing, lyric row layout, and slider math
//! shared between the Direct2D renderer and Win32 pointer event handlers.

#![cfg_attr(not(windows), allow(dead_code))]

use crate::ui::state::{HoverTarget, UiLyricLine, UiState, EXPANDED_WIDTH};

/// Layered window canvas dimensions in DIPs.
/// Wide/tall enough to accommodate the 410×415 expanded card + soft drop shadow without resizing.
pub const CANVAS_WIDTH: f32 = 476.0;
pub const CANVAS_HEIGHT: f32 = 480.0;
pub const SHELL_TOP_MARGIN: f32 = 10.0;

pub const VOLUME_KNOB_DIAMETER: f32 = 26.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn center_x(self) -> f32 {
        self.x + self.w * 0.5
    }

    pub fn center_y(self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }

    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - dx * 2.0).max(0.0),
            h: (self.h - dy * 2.0).max(0.0),
        }
    }
}

/// Computes the shell bounding box in canvas DIP coordinates.
pub fn compute_shell_rect(state: &UiState) -> RectF {
    let w = state.shell_width;
    let h = state.shell_height;
    let x = (CANVAS_WIDTH - w) * 0.5;
    let y = SHELL_TOP_MARGIN;
    RectF::new(x, y, w, h)
}

/// Layout rects for the compact textless pill (`182×36` DIPs).
#[derive(Debug, Clone, Copy)]
pub struct CompactLayout {
    pub album_art: RectF,
    pub eq_area: RectF,
}

pub fn compute_compact_layout(shell: RectF) -> CompactLayout {
    let art_size = 23.0;
    let art_x = shell.x + 8.0;
    let art_y = shell.y + (shell.h - art_size) * 0.5;
    let album_art = RectF::new(art_x, art_y, art_size, art_size);

    let eq_left = album_art.right() + 8.0;
    let eq_right = shell.right() - 10.0;
    let eq_area = RectF::new(eq_left, shell.y + 4.0, (eq_right - eq_left).max(10.0), shell.h - 8.0);

    CompactLayout {
        album_art,
        eq_area,
    }
}

/// Complete layout geometry for the expanded Dynamic Island card (`410px` wide).
#[derive(Debug, Clone, Copy)]
pub struct ExpandedLayout {
    pub header: RectF,
    pub album_art: RectF,
    pub title_area: RectF,
    pub artist_area: RectF,
    pub like_btn: RectF,
    pub collapse_btn: RectF,

    pub lyrics_box: RectF,
    pub resume_sync_btn: RectF,

    pub seek_track_hit: RectF,
    pub seek_track_visual: RectF,
    pub time_elapsed: RectF,
    pub time_duration: RectF,

    pub translate_btn: RectF,
    pub shuffle_btn: RectF,
    pub prev_btn: RectF,
    pub play_btn: RectF,
    pub next_btn: RectF,
    pub repeat_btn: RectF,

    pub vol_bar: RectF,
    pub vol_minus_btn: RectF,
    pub vol_track: RectF,
    pub vol_plus_btn: RectF,
}

pub fn compute_expanded_layout(shell: RectF, lyrics_height: f32) -> ExpandedLayout {
    // Anchor inner content width to EXPANDED_WIDTH centered inside shell so crossfade looks seamless
    let pad_x = 16.0;
    let pad_top = 14.0;
    let content_w = (EXPANDED_WIDTH - pad_x * 2.0).max(200.0);
    let content_x = shell.center_x() - content_w * 0.5;
    let mut y = shell.y + pad_top;

    // Row 0: Header (42 DIPs tall)
    let header_h = 42.0;
    let header = RectF::new(content_x, y, content_w, header_h);
    let album_art = RectF::new(content_x, y, 42.0, 42.0);

    let btn_size = 30.0;
    let btn_y = y + (header_h - btn_size) * 0.5;
    let collapse_btn = RectF::new(header.right() - btn_size, btn_y, btn_size, btn_size);
    let like_btn = RectF::new(collapse_btn.x - 4.0 - btn_size, btn_y, btn_size, btn_size);

    let text_x = album_art.right() + 11.0;
    let text_w = (like_btn.x - 8.0 - text_x).max(60.0);
    let title_area = RectF::new(text_x, y + 3.0, text_w, 19.0);
    let artist_area = RectF::new(text_x, y + 23.0, text_w, 17.0);
    y += header_h + 10.0;

    // Row 1: Lyrics viewport (132 normal / 202 translated)
    let lyrics_box = RectF::new(content_x, y, content_w, lyrics_height);
    let resume_w = 132.0;
    let resume_h = 24.0;
    let resume_sync_btn = RectF::new(
        lyrics_box.center_x() - resume_w * 0.5,
        lyrics_box.bottom() - resume_h - 7.0,
        resume_w,
        resume_h,
    );
    y += lyrics_height + 10.0;

    // Row 2: Seek bar + timestamps (32 DIPs)
    let seek_x = content_x + 2.0;
    let seek_w = content_w - 4.0;
    let seek_track_hit = RectF::new(seek_x, y, seek_w, 18.0);
    let seek_track_visual = RectF::new(seek_x, y + 7.0, seek_w, 4.0);
    let time_y = y + 18.0;
    let time_elapsed = RectF::new(seek_x, time_y, 60.0, 14.0);
    let time_duration = RectF::new(seek_x + seek_w - 60.0, time_y, 60.0, 14.0);
    y += 32.0 + 6.0;

    // Row 3: Controls row (40 DIPs)
    let controls_h = 40.0;
    let controls_cy = y + controls_h * 0.5;
    let icon_sz = 30.0;
    let play_sz = 36.0;
    let gap = 10.0;

    let translate_btn = RectF::new(content_x, controls_cy - icon_sz * 0.5, icon_sz, icon_sz);

    // Centered playback cluster: [shuffle] [prev] [PLAY] [next] [repeat]
    let cluster_w = icon_sz * 4.0 + play_sz + gap * 4.0;
    let cx_start = content_x + (content_w - cluster_w) * 0.5;
    let shuffle_btn = RectF::new(cx_start, controls_cy - icon_sz * 0.5, icon_sz, icon_sz);
    let prev_btn = RectF::new(
        shuffle_btn.right() + gap,
        controls_cy - icon_sz * 0.5,
        icon_sz,
        icon_sz,
    );
    let play_btn = RectF::new(
        prev_btn.right() + gap,
        controls_cy - play_sz * 0.5,
        play_sz,
        play_sz,
    );
    let next_btn = RectF::new(
        play_btn.right() + gap,
        controls_cy - icon_sz * 0.5,
        icon_sz,
        icon_sz,
    );
    let repeat_btn = RectF::new(
        next_btn.right() + gap,
        controls_cy - icon_sz * 0.5,
        icon_sz,
        icon_sz,
    );
    y += controls_h + 10.0;

    // Row 4: Always-visible inline directional volume bar (34 DIPs)
    let vol_h = 34.0;
    let vol_bar = RectF::new(content_x, y, content_w, vol_h);
    let step_w = 34.0;
    let vol_minus_btn = RectF::new(vol_bar.x + 3.0, vol_bar.y + 3.0, step_w - 6.0, vol_h - 6.0);
    let vol_plus_btn = RectF::new(
        vol_bar.right() - step_w + 3.0,
        vol_bar.y + 3.0,
        step_w - 6.0,
        vol_h - 6.0,
    );
    let vol_track = RectF::new(
        vol_bar.x + step_w + 4.0,
        vol_bar.y,
        (vol_bar.w - step_w * 2.0 - 8.0).max(40.0),
        vol_h,
    );

    ExpandedLayout {
        header,
        album_art,
        title_area,
        artist_area,
        like_btn,
        collapse_btn,
        lyrics_box,
        resume_sync_btn,
        seek_track_hit,
        seek_track_visual,
        time_elapsed,
        time_duration,
        translate_btn,
        shuffle_btn,
        prev_btn,
        play_btn,
        next_btn,
        repeat_btn,
        vol_bar,
        vol_minus_btn,
        vol_track,
        vol_plus_btn,
    }
}

/// Computes the volume knob center X inside `vol_track` for `volume` in `0.0..=1.0`.
pub fn volume_knob_center_x(vol_track: RectF, volume: f64) -> f32 {
    let travel = (vol_track.w - VOLUME_KNOB_DIAMETER).max(1.0);
    vol_track.x + (volume.clamp(0.0, 1.0) as f32) * travel + VOLUME_KNOB_DIAMETER * 0.5
}

/// Converts a canvas X coordinate inside `vol_track` to a normalized volume `0.0..=1.0`.
pub fn x_to_volume(vol_track: RectF, px: f32) -> f64 {
    let travel = (vol_track.w - VOLUME_KNOB_DIAMETER).max(1.0);
    let clamped = (px - vol_track.x - VOLUME_KNOB_DIAMETER * 0.5).clamp(0.0, travel);
    (clamped / travel).clamp(0.0, 1.0) as f64
}

/// Converts a canvas X coordinate on `seek_track` to track milliseconds.
pub fn x_to_seek_ms(seek_track: RectF, px: f32, duration_ms: i64) -> f64 {
    let frac = ((px - seek_track.x) / seek_track.w.max(1.0)).clamp(0.0, 1.0) as f64;
    frac * (duration_ms.max(1) as f64)
}

/// Vertical geometry of a single lyric line in content coordinates (relative to `lyrics_box.y`).
#[derive(Debug, Clone, Copy)]
pub struct LyricRowMetrics {
    pub index: usize,
    pub y: f32,
    pub height: f32,
    pub main_height: f32,
    pub trans_height: f32,
}

/// Deterministic vertical layout of lyric lines inside the lyrics scroll viewport.
/// Estimates line wrap count cleanly so rendering and click-to-seek hit-testing always agree.
pub fn compute_lyric_rows(
    lines: &[UiLyricLine],
    viewport_width: f32,
    viewport_height: f32,
    translation_enabled: bool,
) -> (Vec<LyricRowMetrics>, f32) {
    let top_pad = if translation_enabled { 58.0 } else { 44.0 };
    let bottom_pad = top_pad;
    let inner_text_w = (viewport_width - 36.0).max(120.0);
    let mut y = top_pad;
    let mut rows = Vec::with_capacity(lines.len());

    for (idx, line) in lines.iter().enumerate() {
        let chars_per_line = if line.is_active {
            (inner_text_w / 7.8).floor().max(14.0) as usize
        } else {
            (inner_text_w / 7.0).floor().max(16.0) as usize
        };
        let main_wraps = estimate_wrap_lines(&line.text, chars_per_line);
        let main_line_h = if line.is_active { 20.0 } else { 18.0 };
        let main_height = (main_wraps as f32) * main_line_h;

        let trans_height = if translation_enabled {
            if let Some(ref tr) = line.translated_text {
                if !tr.trim().is_empty() {
                    let tr_chars = (inner_text_w / 6.5).floor().max(18.0) as usize;
                    let tr_wraps = estimate_wrap_lines(tr, tr_chars);
                    let tr_line_h = if line.is_active { 16.5 } else { 15.0 };
                    2.5 + (tr_wraps as f32) * tr_line_h
                } else {
                    0.0
                }
            } else {
                0.0
            }
        } else {
            0.0
        };

        let row_h = 10.0 + main_height + trans_height;
        rows.push(LyricRowMetrics {
            index: idx,
            y,
            height: row_h,
            main_height,
            trans_height,
        });
        y += row_h + 3.0;
    }

    let total_height = y + bottom_pad;
    let max_scroll = (total_height - viewport_height).max(0.0);
    (rows, max_scroll)
}

/// Returns the scroll offset that vertically centers `line_index` inside `lyrics_box`.
pub fn compute_centered_scroll_for_line(
    rows: &[LyricRowMetrics],
    line_index: usize,
    viewport_height: f32,
    max_scroll: f32,
) -> f32 {
    if let Some(row) = rows.get(line_index) {
        let target = row.y + row.height * 0.5 - viewport_height * 0.5;
        target.clamp(0.0, max_scroll)
    } else {
        0.0
    }
}

fn estimate_wrap_lines(text: &str, max_chars: usize) -> usize {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 1;
    }
    let mut lines = 1usize;
    let mut col = 0usize;
    for word in trimmed.split_whitespace() {
        let wlen = word.chars().count();
        if col == 0 {
            if wlen > max_chars {
                lines += (wlen - 1) / max_chars;
                col = wlen % max_chars;
            } else {
                col = wlen;
            }
        } else if col + 1 + wlen <= max_chars {
            col += 1 + wlen;
        } else {
            lines += 1;
            col = wlen.min(max_chars);
        }
    }
    lines.clamp(1, 3)
}

/// Result of hit-testing a point `(px, py)` in canvas DIPs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HitResult {
    pub target: HoverTarget,
    pub lyric_index: Option<usize>,
}

/// Hit-tests `(px, py)` against the current Dynamic Island layout.
/// Points outside the visible shell return `HoverTarget::None`.
pub fn hit_test(state: &UiState, px: f32, py: f32) -> HitResult {
    if !state.is_visible_interactive() {
        return HitResult {
            target: HoverTarget::None,
            lyric_index: None,
        };
    }

    let shell = compute_shell_rect(state);
    if !shell.contains(px, py) {
        return HitResult {
            target: HoverTarget::None,
            lyric_index: None,
        };
    }

    if !state.is_expanded || state.morph_t < 0.65 {
        return HitResult {
            target: HoverTarget::Shell,
            lyric_index: None,
        };
    }

    let exp = compute_expanded_layout(shell, state.lyrics_height);

    if exp.like_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::Like,
            lyric_index: None,
        };
    }
    if exp.collapse_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::Collapse,
            lyric_index: None,
        };
    }
    if exp.header.contains(px, py) {
        return HitResult {
            target: HoverTarget::Header,
            lyric_index: None,
        };
    }

    if state.is_manual_scrolling && exp.resume_sync_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::ResumeSync,
            lyric_index: None,
        };
    }

    if exp.lyrics_box.contains(px, py) {
        let lyric_idx = if !state.lyrics_lines.is_empty() {
            let (rows, _) = compute_lyric_rows(
                &state.lyrics_lines,
                exp.lyrics_box.w,
                exp.lyrics_box.h,
                state.is_translation_enabled,
            );
            let content_y = (py - exp.lyrics_box.y) + state.lyrics_scroll_y;
            rows.iter()
                .find(|r| content_y >= r.y && content_y <= r.y + r.height)
                .map(|r| r.index)
        } else {
            None
        };
        return HitResult {
            target: HoverTarget::LyricsViewport,
            lyric_index: lyric_idx,
        };
    }

    if exp.seek_track_hit.contains(px, py) {
        return HitResult {
            target: HoverTarget::SeekTrack,
            lyric_index: None,
        };
    }

    if exp.translate_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::Translate,
            lyric_index: None,
        };
    }
    if exp.shuffle_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::Shuffle,
            lyric_index: None,
        };
    }
    if exp.prev_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::Prev,
            lyric_index: None,
        };
    }
    if exp.play_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::PlayPause,
            lyric_index: None,
        };
    }
    if exp.next_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::Next,
            lyric_index: None,
        };
    }
    if exp.repeat_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::Repeat,
            lyric_index: None,
        };
    }

    if exp.vol_minus_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::VolumeMinus,
            lyric_index: None,
        };
    }
    if exp.vol_plus_btn.contains(px, py) {
        return HitResult {
            target: HoverTarget::VolumePlus,
            lyric_index: None,
        };
    }
    if exp.vol_track.contains(px, py) {
        let knob_cx = volume_knob_center_x(exp.vol_track, state.visual_volume);
        let target = if (px - knob_cx).abs() <= 15.0 {
            HoverTarget::VolumeKnob
        } else {
            HoverTarget::VolumeTrack
        };
        return HitResult {
            target,
            lyric_index: None,
        };
    }

    HitResult {
        target: HoverTarget::Shell,
        lyric_index: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::state::{LYRICS_HEIGHT_NORMAL, LYRICS_HEIGHT_TRANSLATED};

    #[test]
    fn expanded_layout_fits_within_canvas_and_snug_height() {
        let mut s = UiState::new(false);
        s.set_expanded(true, 0);
        s.tick_animations(500);

        let shell = compute_shell_rect(&s);
        assert!((shell.w - EXPANDED_WIDTH).abs() < 0.5);
        assert!((shell.h - 345.0).abs() < 1.0);
        assert!(shell.right() < CANVAS_WIDTH);
        assert!(shell.bottom() < CANVAS_HEIGHT);

        let exp = compute_expanded_layout(shell, LYRICS_HEIGHT_NORMAL);
        assert!(exp.vol_bar.bottom() <= shell.bottom() - 10.0);

        // With translation enabled (~415px tall)
        s.set_translation_enabled(true, 600);
        s.tick_animations(1000);
        let shell_tr = compute_shell_rect(&s);
        assert!((shell_tr.h - 415.0).abs() < 1.0);
        assert!(shell_tr.bottom() < CANVAS_HEIGHT);
        let exp_tr = compute_expanded_layout(shell_tr, LYRICS_HEIGHT_TRANSLATED);
        assert!(exp_tr.vol_bar.bottom() <= shell_tr.bottom() - 10.0);
    }

    #[test]
    fn hit_testing_buttons_and_click_through_outside() {
        let mut s = UiState::new(false);
        // Outside compact pill returns None (click-through)
        assert_eq!(hit_test(&s, 5.0, 5.0).target, HoverTarget::None);
        assert_eq!(
            hit_test(&s, CANVAS_WIDTH * 0.5, SHELL_TOP_MARGIN + 18.0).target,
            HoverTarget::Shell
        );

        // Expand and verify controls hit-test cleanly
        s.set_expanded(true, 0);
        s.tick_animations(500);
        let shell = compute_shell_rect(&s);
        let exp = compute_expanded_layout(shell, s.lyrics_height);

        assert_eq!(
            hit_test(&s, exp.play_btn.center_x(), exp.play_btn.center_y()).target,
            HoverTarget::PlayPause
        );
        assert_eq!(
            hit_test(&s, exp.shuffle_btn.center_x(), exp.shuffle_btn.center_y()).target,
            HoverTarget::Shuffle
        );
        assert_eq!(
            hit_test(&s, exp.vol_minus_btn.center_x(), exp.vol_minus_btn.center_y()).target,
            HoverTarget::VolumeMinus
        );
        assert_eq!(
            hit_test(&s, exp.vol_plus_btn.center_x(), exp.vol_plus_btn.center_y()).target,
            HoverTarget::VolumePlus
        );
    }

    #[test]
    fn volume_math_roundtrips() {
        let track = RectF::new(50.0, 100.0, 300.0, 34.0);
        let cx = volume_knob_center_x(track, 0.5);
        let back = x_to_volume(track, cx);
        assert!((back - 0.5).abs() < 0.001);
    }
}
