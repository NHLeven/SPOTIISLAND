//! Pure-Rust UI state, animation interpolation, color math, and pointer state
//! for the SpotiIsland Dynamic Island overlay.

#![cfg_attr(not(windows), allow(dead_code))]

pub const COMPACT_WIDTH: f32 = 182.0;
pub const COMPACT_HEIGHT: f32 = 36.0;
pub const COMPACT_RADIUS: f32 = 18.0;

pub const EXPANDED_WIDTH: f32 = 410.0;
pub const EXPANDED_RADIUS: f32 = 26.0;

pub const LYRICS_HEIGHT_NORMAL: f32 = 132.0;
pub const LYRICS_HEIGHT_TRANSLATED: f32 = 202.0;

pub const EXPANDED_BASE_NON_LYRICS_HEIGHT: f32 = 213.0; // Total: 345 normal, 415 translated

pub const DEFAULT_ACCENT_RGB: (u8, u8, u8) = (0x1D, 0xB9, 0x54);
pub const DEFAULT_BACKDROP_RGB: (u8, u8, u8) = (16, 18, 26);

/// Display visibility mode computed by the environment visibility monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IslandDisplayMode {
    #[default]
    Normal,
    HiddenBySpotify,
    FullscreenTucked,
    FullscreenHoverVisible,
}

/// Decoded album artwork stored as premultiplied BGRA8 for zero-copy Direct2D upload.
#[derive(Debug, Clone)]
pub struct AlbumArtImage {
    pub width: u32,
    pub height: u32,
    pub bgra_premultiplied: Vec<u8>,
}

impl AlbumArtImage {
    /// Converts straight RGBA8 pixels into premultiplied BGRA8 for Direct2D (`DXGI_FORMAT_B8G8R8A8_UNORM`).
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Self {
        let mut bgra = Vec::with_capacity(rgba.len());
        for px in rgba.chunks_exact(4) {
            let a = px[3] as u16;
            let r = ((px[0] as u16 * a + 127) / 255) as u8;
            let g = ((px[1] as u16 * a + 127) / 255) as u8;
            let b = ((px[2] as u16 * a + 127) / 255) as u8;
            bgra.push(b);
            bgra.push(g);
            bgra.push(r);
            bgra.push(px[3]);
        }
        Self {
            width,
            height,
            bgra_premultiplied: bgra,
        }
    }
}

/// Render-ready lyric line with optional Vietnamese translation.
#[derive(Debug, Clone)]
pub struct UiLyricLine {
    pub start_time_ms: i64,
    pub text: String,
    pub translated_text: Option<String>,
    pub is_synced: bool,
    pub formatted_time: String,
    pub is_active: bool,
    pub is_past: bool,
}

impl UiLyricLine {
    pub fn new(start_time_ms: i64, text: String) -> Self {
        let is_synced = start_time_ms >= 0;
        let formatted_time = if is_synced {
            format_time_ms(start_time_ms)
        } else {
            String::new()
        };
        Self {
            start_time_ms,
            text,
            translated_text: None,
            is_synced,
            formatted_time,
            is_active: false,
            is_past: false,
        }
    }
}

/// Interactive control currently hovered by the mouse pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HoverTarget {
    #[default]
    None,
    Shell,
    Header,
    Like,
    Collapse,
    LyricsViewport,
    ResumeSync,
    SeekTrack,
    Translate,
    Shuffle,
    Prev,
    PlayPause,
    Next,
    Repeat,
    VolumeMinus,
    VolumeTrack,
    VolumeKnob,
    VolumePlus,
}

/// Outcome flags returned from `UiState::tick_animations` so the window loop
/// can dispatch side-effects (like sending throttled volume updates or finishing
/// a delayed single-click expand/collapse).
#[derive(Debug, Default)]
pub struct TickOutcome {
    pub volume_glide_update: Option<(f64, bool)>,
    pub trigger_single_click_toggle: bool,
    pub morph_to_spotify_finished: bool,
    pub needs_redraw: bool,
}

/// Complete UI & animation state owned by the Win32 UI thread.
pub struct UiState {
    // --- Shell morph & sizing ---
    pub is_expanded: bool,
    pub morph_t: f32,
    morph_from: f32,
    morph_to: f32,
    morph_start_ms: u64,
    morph_duration_ms: u64,
    morph_active: bool,

    pub lyrics_height: f32,
    lyrics_height_from: f32,
    lyrics_height_to: f32,
    lyrics_height_start_ms: u64,
    lyrics_height_animating: bool,

    pub shell_width: f32,
    pub shell_height: f32,
    pub shell_radius: f32,

    // --- Display visibility & Spotify morph ---
    pub display_mode: IslandDisplayMode,
    pub visibility_scale: f32,
    pub visibility_offset_y: f32,
    pub visibility_opacity: f32,
    vis_scale_from: f32,
    vis_scale_to: f32,
    vis_y_from: f32,
    vis_y_to: f32,
    vis_alpha_from: f32,
    vis_alpha_to: f32,
    vis_start_ms: u64,
    vis_duration_ms: u64,
    vis_use_back_ease: bool,
    vis_use_ease_in: bool,
    vis_animating: bool,

    pub is_morphing_to_spotify: bool,
    morph_spotify_start_ms: u64,

    // --- Player / lyrics / sync state ---
    pub connected: bool,
    pub sync_source_label: String,
    pub has_track: bool,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub is_playing: bool,
    pub duration_ms: i64,
    pub display_position_ms: f64,
    pub active_line_index: Option<usize>,
    pub active_line_progress: f64,

    pub volume: f64,
    pub visual_volume: f64,
    vol_glide_from: f64,
    vol_glide_to: f64,
    vol_glide_start_ms: u64,
    pub vol_gliding: bool,

    pub is_muted: bool,
    pub is_liked: bool,
    pub is_shuffle: bool,
    pub repeat_mode: i32,

    pub is_translation_enabled: bool,
    pub lyrics_provider: String,
    pub lyrics_status_text: String,
    pub lyrics_lines: Vec<UiLyricLine>,

    pub is_manual_scrolling: bool,
    pub manual_scroll_until_ms: u64,
    pub lyrics_scroll_y: f32,
    pub lyrics_target_scroll_y: f32,
    pub lyrics_auto_scrolling: bool,
    pub lyrics_max_scroll_y: f32,

    pub eq_levels: [f32; 16],

    // --- Adaptive glass & artwork ---
    pub accent_rgb: (u8, u8, u8),
    pub backdrop_rgb: (u8, u8, u8),
    pub album_art: Option<AlbumArtImage>,
    pub album_art_generation: u64,

    // --- Pointer & interaction state ---
    pub hover: HoverTarget,
    pub hover_lyric_index: Option<usize>,

    pub is_seeking: bool,

    pub vol_pointer_down: bool,
    pub vol_started_on_knob: bool,
    pub vol_did_drag: bool,
    pub vol_pointer_down_x: f32,
    pub vol_step_dir: i32,
    pub vol_step_tick_count: u32,
    pub vol_step_next_ms: u64,

    pub lyrics_pointer_down: bool,
    pub lyrics_did_drag: bool,
    pub lyrics_drag_origin: (f32, f32),
    pub lyrics_start_scroll: f32,
    pub pressed_lyric_index: Option<usize>,

    pub shell_pointer_down: bool,
    pub shell_did_drag: bool,
    pub shell_down_client: (f32, f32),
    pub shell_down_screen: (i32, i32),
    pub win_down_origin: (i32, i32),
    pub double_click_handled: bool,
    pub pending_single_click_at_ms: Option<u64>,

    // --- Settings mirror for menus & visibility ---
    pub auto_follow_spotify: bool,
    pub hide_when_spotify_visible: bool,
    pub hide_in_fullscreen: bool,
    pub auto_collapse_on_deactivate: bool,
    pub startup_enabled: bool,
    pub has_custom_position: bool,

    pub dirty: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self::new(false)
    }
}

impl UiState {
    pub fn new(translation_enabled: bool) -> Self {
        let lyrics_h = if translation_enabled {
            LYRICS_HEIGHT_TRANSLATED
        } else {
            LYRICS_HEIGHT_NORMAL
        };
        let mut resting_eq = [0.0f32; 16];
        for (i, slot) in resting_eq.iter_mut().enumerate() {
            let dist = ((i as f32) - 7.5).abs() / 8.0;
            *slot = 0.08 * (1.0 - dist);
        }

        Self {
            is_expanded: false,
            morph_t: 0.0,
            morph_from: 0.0,
            morph_to: 0.0,
            morph_start_ms: 0,
            morph_duration_ms: 280,
            morph_active: false,

            lyrics_height: lyrics_h,
            lyrics_height_from: lyrics_h,
            lyrics_height_to: lyrics_h,
            lyrics_height_start_ms: 0,
            lyrics_height_animating: false,

            shell_width: COMPACT_WIDTH,
            shell_height: COMPACT_HEIGHT,
            shell_radius: COMPACT_RADIUS,

            display_mode: IslandDisplayMode::Normal,
            visibility_scale: 1.0,
            visibility_offset_y: 0.0,
            visibility_opacity: 1.0,
            vis_scale_from: 1.0,
            vis_scale_to: 1.0,
            vis_y_from: 0.0,
            vis_y_to: 0.0,
            vis_alpha_from: 1.0,
            vis_alpha_to: 1.0,
            vis_start_ms: 0,
            vis_duration_ms: 220,
            vis_use_back_ease: false,
            vis_use_ease_in: false,
            vis_animating: false,

            is_morphing_to_spotify: false,
            morph_spotify_start_ms: 0,

            connected: false,
            sync_source_label: String::new(),
            has_track: false,
            track_id: String::new(),
            title: "Đang chờ Spotify...".to_string(),
            artist: "Tự động đồng bộ khi Spotify phát".to_string(),
            is_playing: false,
            duration_ms: 1,
            display_position_ms: 0.0,
            active_line_index: None,
            active_line_progress: 0.0,

            volume: 1.0,
            visual_volume: 1.0,
            vol_glide_from: 1.0,
            vol_glide_to: 1.0,
            vol_glide_start_ms: 0,
            vol_gliding: false,

            is_muted: false,
            is_liked: false,
            is_shuffle: false,
            repeat_mode: 0,

            is_translation_enabled: translation_enabled,
            lyrics_provider: String::new(),
            lyrics_status_text: "Đang chờ Spotify phát nhạc...".to_string(),
            lyrics_lines: Vec::new(),

            is_manual_scrolling: false,
            manual_scroll_until_ms: 0,
            lyrics_scroll_y: 0.0,
            lyrics_target_scroll_y: 0.0,
            lyrics_auto_scrolling: false,
            lyrics_max_scroll_y: 0.0,

            eq_levels: resting_eq,

            accent_rgb: DEFAULT_ACCENT_RGB,
            backdrop_rgb: DEFAULT_BACKDROP_RGB,
            album_art: None,
            album_art_generation: 0,

            hover: HoverTarget::None,
            hover_lyric_index: None,

            is_seeking: false,

            vol_pointer_down: false,
            vol_started_on_knob: false,
            vol_did_drag: false,
            vol_pointer_down_x: 0.0,
            vol_step_dir: 0,
            vol_step_tick_count: 0,
            vol_step_next_ms: 0,

            lyrics_pointer_down: false,
            lyrics_did_drag: false,
            lyrics_drag_origin: (0.0, 0.0),
            lyrics_start_scroll: 0.0,
            pressed_lyric_index: None,

            shell_pointer_down: false,
            shell_did_drag: false,
            shell_down_client: (0.0, 0.0),
            shell_down_screen: (0, 0),
            win_down_origin: (0, 0),
            double_click_handled: false,
            pending_single_click_at_ms: None,

            auto_follow_spotify: true,
            hide_when_spotify_visible: true,
            hide_in_fullscreen: true,
            auto_collapse_on_deactivate: false,
            startup_enabled: false,
            has_custom_position: false,

            dirty: true,
        }
    }

    pub fn target_expanded_height(&self) -> f32 {
        EXPANDED_BASE_NON_LYRICS_HEIGHT + self.lyrics_height
    }

    pub fn is_visible_interactive(&self) -> bool {
        !self.is_morphing_to_spotify
            && self.visibility_opacity > 0.05
            && matches!(
                self.display_mode,
                IslandDisplayMode::Normal | IslandDisplayMode::FullscreenHoverVisible
            )
    }

    pub fn set_expanded(&mut self, expand: bool, now_ms: u64) {
        if self.is_expanded == expand {
            return;
        }
        self.is_expanded = expand;
        self.morph_from = self.morph_t;
        self.morph_to = if expand { 1.0 } else { 0.0 };
        self.morph_start_ms = now_ms;
        self.morph_duration_ms = if expand { 310 } else { 240 };
        self.morph_active = true;
        self.dirty = true;
    }

    pub fn set_translation_enabled(&mut self, enabled: bool, now_ms: u64) {
        if self.is_translation_enabled == enabled {
            return;
        }
        self.is_translation_enabled = enabled;
        self.lyrics_height_from = self.lyrics_height;
        self.lyrics_height_to = if enabled {
            LYRICS_HEIGHT_TRANSLATED
        } else {
            LYRICS_HEIGHT_NORMAL
        };
        self.lyrics_height_start_ms = now_ms;
        self.lyrics_height_animating = true;
        self.dirty = true;
    }

    pub fn set_display_mode(&mut self, mode: IslandDisplayMode, now_ms: u64, force: bool) {
        if !force && self.display_mode == mode {
            return;
        }
        self.display_mode = mode;
        self.vis_scale_from = self.visibility_scale;
        self.vis_y_from = self.visibility_offset_y;
        self.vis_alpha_from = self.visibility_opacity;
        self.vis_start_ms = now_ms;
        self.vis_animating = true;

        match mode {
            IslandDisplayMode::HiddenBySpotify => {
                if self.is_expanded {
                    self.set_expanded(false, now_ms);
                }
                self.vis_scale_to = 0.86;
                self.vis_y_to = -10.0;
                self.vis_alpha_to = 0.0;
                self.vis_duration_ms = 180;
                self.vis_use_back_ease = false;
                self.vis_use_ease_in = true;
            }
            IslandDisplayMode::FullscreenTucked => {
                self.vis_scale_to = 0.95;
                self.vis_y_to = -58.0;
                self.vis_alpha_to = 0.0;
                self.vis_duration_ms = 200;
                self.vis_use_back_ease = false;
                self.vis_use_ease_in = true;
            }
            IslandDisplayMode::Normal => {
                self.vis_scale_to = 1.0;
                self.vis_y_to = 0.0;
                self.vis_alpha_to = 1.0;
                self.vis_duration_ms = 240;
                self.vis_use_back_ease = false;
                self.vis_use_ease_in = false;
            }
            IslandDisplayMode::FullscreenHoverVisible => {
                self.vis_scale_to = 1.0;
                self.vis_y_to = 0.0;
                self.vis_alpha_to = 1.0;
                self.vis_duration_ms = 260;
                self.vis_use_back_ease = true;
                self.vis_use_ease_in = false;
            }
        }
        self.dirty = true;
    }

    pub fn start_morph_to_spotify(&mut self, now_ms: u64) {
        if self.is_morphing_to_spotify {
            return;
        }
        self.is_morphing_to_spotify = true;
        self.morph_spotify_start_ms = now_ms;
        self.pending_single_click_at_ms = None;

        self.vis_scale_from = self.visibility_scale;
        self.vis_y_from = self.visibility_offset_y;
        self.vis_alpha_from = self.visibility_opacity;
        self.vis_scale_to = 1.28;
        self.vis_y_to = 26.0;
        self.vis_alpha_to = 0.0;
        self.vis_start_ms = now_ms;
        self.vis_duration_ms = 210;
        self.vis_use_back_ease = false;
        self.vis_use_ease_in = false;
        self.vis_animating = true;
        self.dirty = true;
    }

    pub fn start_volume_glide(&mut self, target_vol: f64, now_ms: u64) -> Option<(f64, bool)> {
        let clamped = target_vol.clamp(0.0, 1.0);
        self.vol_glide_from = self.visual_volume;
        self.vol_glide_to = clamped;
        self.vol_glide_start_ms = now_ms;
        self.dirty = true;

        if (self.vol_glide_to - self.vol_glide_from).abs() < 0.004 {
            self.visual_volume = clamped;
            self.volume = clamped;
            self.vol_gliding = false;
            return Some((clamped, true));
        }

        self.vol_gliding = true;
        None
    }

    pub fn stop_volume_glide(&mut self) {
        self.vol_gliding = false;
    }

    pub fn notify_manual_scroll(&mut self, now_ms: u64) {
        self.is_manual_scrolling = true;
        self.lyrics_auto_scrolling = false;
        self.manual_scroll_until_ms = now_ms + 8_000;
        self.dirty = true;
    }

    pub fn resume_auto_scroll(&mut self) {
        self.is_manual_scrolling = false;
        self.manual_scroll_until_ms = 0;
        self.lyrics_auto_scrolling = true;
        self.dirty = true;
    }

    pub fn set_album_art(&mut self, art: Option<AlbumArtImage>) {
        self.album_art = art;
        self.album_art_generation = self.album_art_generation.wrapping_add(1);
        self.dirty = true;
    }

    pub fn set_backdrop_rgb(&mut self, rgb: (u8, u8, u8)) {
        let diff = (rgb.0 as i32 - self.backdrop_rgb.0 as i32).abs()
            + (rgb.1 as i32 - self.backdrop_rgb.1 as i32).abs()
            + (rgb.2 as i32 - self.backdrop_rgb.2 as i32).abs();
        if diff >= 3 {
            self.backdrop_rgb = rgb;
            self.dirty = true;
        }
    }

    pub fn update_eq_levels(&mut self, raw: &[f32; 16]) {
        if !self.is_playing {
            let mut changed = false;
            for (i, slot) in self.eq_levels.iter_mut().enumerate() {
                let dist = ((i as f32) - 7.5).abs() / 8.0;
                let rest = 0.08 * (1.0 - dist);
                let next = *slot + (rest - *slot) * 0.18;
                if (next - *slot).abs() > 0.001 {
                    *slot = next;
                    changed = true;
                }
            }
            if changed {
                self.dirty = true;
            }
            return;
        }

        for (slot, &val) in self.eq_levels.iter_mut().zip(raw.iter()) {
            let clamped = val.clamp(0.0, 1.0);
            // Smooth fast rise, gentle fall
            let factor = if clamped > *slot { 0.55 } else { 0.28 };
            *slot += (clamped - *slot) * factor;
        }
        self.dirty = true;
    }

    /// Advances all active animations by one frame at `now_ms`.
    pub fn tick_animations(&mut self, now_ms: u64) -> TickOutcome {
        let mut out = TickOutcome::default();

        // 1. Delayed single-click disambiguation timer (220ms)
        if let Some(fire_at) = self.pending_single_click_at_ms {
            if now_ms >= fire_at {
                self.pending_single_click_at_ms = None;
                out.trigger_single_click_toggle = true;
            }
        }

        // 2. Shell expand / collapse morph
        if self.morph_active {
            let elapsed = now_ms.saturating_sub(self.morph_start_ms) as f32;
            let raw_t = (elapsed / (self.morph_duration_ms.max(1) as f32)).clamp(0.0, 1.0);
            let eased = if self.morph_to > self.morph_from {
                ease_out_back(raw_t, 0.22)
            } else {
                ease_in_out_cubic(raw_t)
            };
            self.morph_t = self.morph_from + (self.morph_to - self.morph_from) * eased;
            if raw_t >= 1.0 {
                self.morph_t = self.morph_to;
                self.morph_active = false;
            }
            self.dirty = true;
        }

        // 3. Lyrics viewport height animation (when Vietnamese translation toggled)
        if self.lyrics_height_animating {
            let elapsed = now_ms.saturating_sub(self.lyrics_height_start_ms) as f32;
            let raw_t = (elapsed / 210.0).clamp(0.0, 1.0);
            let eased = ease_out_cubic(raw_t);
            self.lyrics_height =
                self.lyrics_height_from + (self.lyrics_height_to - self.lyrics_height_from) * eased;
            if raw_t >= 1.0 {
                self.lyrics_height = self.lyrics_height_to;
                self.lyrics_height_animating = false;
            }
            self.dirty = true;
        }

        // Recompute shell dimensions from morph_t & current lyrics_height
        let exp_h = self.target_expanded_height();
        let clamped_morph = self.morph_t.clamp(0.0, 1.08);
        self.shell_width =
            (COMPACT_WIDTH + (EXPANDED_WIDTH - COMPACT_WIDTH) * clamped_morph).max(COMPACT_WIDTH);
        self.shell_height =
            (COMPACT_HEIGHT + (exp_h - COMPACT_HEIGHT) * clamped_morph).max(COMPACT_HEIGHT);
        let radius_t = self.morph_t.clamp(0.0, 1.0);
        self.shell_radius = COMPACT_RADIUS + (EXPANDED_RADIUS - COMPACT_RADIUS) * radius_t;

        // 4. Visibility mode & Spotify morph animation
        if self.vis_animating {
            let elapsed = now_ms.saturating_sub(self.vis_start_ms) as f32;
            let raw_t = (elapsed / (self.vis_duration_ms.max(1) as f32)).clamp(0.0, 1.0);
            let eased = if self.vis_use_back_ease {
                ease_out_back(raw_t, 0.28)
            } else if self.vis_use_ease_in {
                ease_in_cubic(raw_t)
            } else {
                ease_out_cubic(raw_t)
            };
            let alpha_eased = if self.vis_use_ease_in {
                ease_in_cubic(raw_t)
            } else {
                ease_out_cubic(raw_t)
            };

            self.visibility_scale =
                self.vis_scale_from + (self.vis_scale_to - self.vis_scale_from) * eased;
            self.visibility_offset_y =
                self.vis_y_from + (self.vis_y_to - self.vis_y_from) * eased;
            self.visibility_opacity =
                (self.vis_alpha_from + (self.vis_alpha_to - self.vis_alpha_from) * alpha_eased)
                    .clamp(0.0, 1.0);

            if raw_t >= 1.0 {
                self.visibility_scale = self.vis_scale_to;
                self.visibility_offset_y = self.vis_y_to;
                self.visibility_opacity = self.vis_alpha_to;
                self.vis_animating = false;
            }
            self.dirty = true;
        }

        // Complete Spotify launch morph settle after 260ms
        if self.is_morphing_to_spotify
            && now_ms.saturating_sub(self.morph_spotify_start_ms) >= 260
        {
            self.is_morphing_to_spotify = false;
            if self.is_expanded {
                self.set_expanded(false, now_ms);
            }
            if !self.hide_when_spotify_visible {
                self.set_display_mode(IslandDisplayMode::Normal, now_ms, true);
            }
            out.morph_to_spotify_finished = true;
            self.dirty = true;
        }

        // 5. Volume step-hold repeat (`-` / `+` buttons held down)
        if self.vol_step_dir != 0 && now_ms >= self.vol_step_next_ms {
            self.vol_step_next_ms = now_ms + 130;
            self.vol_step_tick_count += 1;
            if self.vol_step_tick_count >= 2 {
                let base = if self.vol_gliding {
                    self.vol_glide_to
                } else {
                    self.visual_volume
                };
                let next = (base + (self.vol_step_dir as f64) * 0.05).clamp(0.0, 1.0);
                if let Some(immediate) = self.start_volume_glide(next, now_ms) {
                    out.volume_glide_update = Some(immediate);
                }
            }
        }

        // 6. Smooth volume glide animation (170ms cubic ease-out)
        if self.vol_gliding {
            let elapsed = now_ms.saturating_sub(self.vol_glide_start_ms) as f64;
            let raw_t = (elapsed / 170.0).clamp(0.0, 1.0);
            let eased = 1.0 - (1.0 - raw_t).powi(3);
            self.visual_volume =
                self.vol_glide_from + (self.vol_glide_to - self.vol_glide_from) * eased;
            self.volume = self.visual_volume;
            let finished = raw_t >= 1.0;
            if finished {
                self.visual_volume = self.vol_glide_to;
                self.volume = self.vol_glide_to;
                self.vol_gliding = false;
            }
            out.volume_glide_update = Some((self.visual_volume, finished));
            self.dirty = true;
        }

        // 7. Manual scroll auto-resume timeout (8s)
        if self.is_manual_scrolling
            && self.manual_scroll_until_ms > 0
            && now_ms >= self.manual_scroll_until_ms
        {
            self.resume_auto_scroll();
        }

        // 8. Smooth lyrics auto-scroll interpolation
        if self.lyrics_auto_scrolling && !self.is_manual_scrolling && self.is_expanded {
            let target = self.lyrics_target_scroll_y.clamp(0.0, self.lyrics_max_scroll_y);
            let diff = target - self.lyrics_scroll_y;
            if diff.abs() < 0.6 {
                self.lyrics_scroll_y = target;
                self.lyrics_auto_scrolling = false;
            } else {
                self.lyrics_scroll_y += diff * 0.16;
            }
            self.dirty = true;
        }

        out.needs_redraw = self.dirty;
        out
    }
}

/// Computes Frosted Adaptive Glass top & bottom RGBA stops (0..=1 floats)
/// matching `IslandViewModel.CreateGlassBackgroundBrush`.
pub fn compute_glass_background_rgba(
    backdrop: (u8, u8, u8),
    accent: (u8, u8, u8),
) -> ([f32; 4], [f32; 4]) {
    let top_r = ((12.0 * 0.54) + (backdrop.0 as f32 * 0.34) + (accent.0 as f32 * 0.12))
        .round()
        .clamp(8.0, 92.0)
        / 255.0;
    let top_g = ((13.0 * 0.54) + (backdrop.1 as f32 * 0.34) + (accent.1 as f32 * 0.12))
        .round()
        .clamp(8.0, 92.0)
        / 255.0;
    let top_b = ((18.0 * 0.54) + (backdrop.2 as f32 * 0.34) + (accent.2 as f32 * 0.12))
        .round()
        .clamp(10.0, 96.0)
        / 255.0;

    let bot_r = ((10.0 * 0.62) + (backdrop.0 as f32 * 0.38))
        .round()
        .clamp(6.0, 82.0)
        / 255.0;
    let bot_g = ((11.0 * 0.62) + (backdrop.1 as f32 * 0.38))
        .round()
        .clamp(6.0, 82.0)
        / 255.0;
    let bot_b = ((16.0 * 0.62) + (backdrop.2 as f32 * 0.38))
        .round()
        .clamp(8.0, 86.0)
        / 255.0;

    (
        [top_r, top_g, top_b, 0xC8 as f32 / 255.0],
        [bot_r, bot_g, bot_b, 0xB4 as f32 / 255.0],
    )
}

/// Computes Frosted Adaptive Glass border top & bottom RGBA stops.
pub fn compute_glass_border_rgba(backdrop: (u8, u8, u8)) -> ([f32; 4], [f32; 4]) {
    let top_r = (210.0 + backdrop.0 as f32 * 0.16).clamp(180.0, 255.0) / 255.0;
    let top_g = (215.0 + backdrop.1 as f32 * 0.16).clamp(180.0, 255.0) / 255.0;
    let top_b = (225.0 + backdrop.2 as f32 * 0.16).clamp(180.0, 255.0) / 255.0;
    (
        [top_r, top_g, top_b, 0x52 as f32 / 255.0],
        [1.0, 1.0, 1.0, 0x1E as f32 / 255.0],
    )
}

/// Parses `#RRGGBB` or `#AARRGGBB` hex accent strings, boosting overly dark colors
/// so equalizer bars and highlights remain crisp against dark glass.
pub fn parse_accent_hex(hex: &str) -> (u8, u8, u8) {
    let clean = hex.trim().trim_start_matches('#');
    let (r, g, b) = if clean.len() == 6 {
        let r = u8::from_str_radix(&clean[0..2], 16).ok();
        let g = u8::from_str_radix(&clean[2..4], 16).ok();
        let b = u8::from_str_radix(&clean[4..6], 16).ok();
        match (r, g, b) {
            (Some(r), Some(g), Some(b)) => (r, g, b),
            _ => return DEFAULT_ACCENT_RGB,
        }
    } else if clean.len() == 8 {
        let r = u8::from_str_radix(&clean[2..4], 16).ok();
        let g = u8::from_str_radix(&clean[4..6], 16).ok();
        let b = u8::from_str_radix(&clean[6..8], 16).ok();
        match (r, g, b) {
            (Some(r), Some(g), Some(b)) => (r, g, b),
            _ => return DEFAULT_ACCENT_RGB,
        }
    } else {
        return DEFAULT_ACCENT_RGB;
    };

    let max_ch = r.max(g).max(b);
    if max_ch < 140 {
        let scale = if max_ch > 20 {
            185.0 / (max_ch as f32)
        } else {
            1.0
        };
        let nr = ((r as f32 * scale) as i32 + 35).clamp(70, 245) as u8;
        let ng = ((g as f32 * scale) as i32 + 35).clamp(70, 245) as u8;
        let nb = ((b as f32 * scale) as i32 + 35).clamp(70, 245) as u8;
        (nr, ng, nb)
    } else {
        (r, g, b)
    }
}

/// Formats milliseconds as `m:ss` (non-negative).
pub fn format_time_ms(ms: i64) -> String {
    let total_secs = ms.max(0) / 1000;
    format!("{}:{:02}", total_secs / 60, total_secs % 60)
}

pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

pub fn ease_in_cubic(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * c
}

pub fn ease_in_out_cubic(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    if c < 0.5 {
        4.0 * c * c * c
    } else {
        1.0 - (-2.0 * c + 2.0).powi(3) / 2.0
    }
}

/// WPF-compatible BackEase EaseOut curve with spring overshoot.
pub fn ease_out_back(t: f32, amplitude: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    let back_in = inv * inv * inv - inv * amplitude * (inv * std::f32::consts::PI).sin();
    1.0 - back_in
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_time_ms_formats_minutes_and_seconds() {
        assert_eq!(format_time_ms(0), "0:00");
        assert_eq!(format_time_ms(-500), "0:00");
        assert_eq!(format_time_ms(65_000), "1:05");
        assert_eq!(format_time_ms(214_999), "3:34");
    }

    #[test]
    fn parse_accent_hex_boosts_dark_colors() {
        assert_eq!(parse_accent_hex("#1DB954"), (0x1D, 0xB9, 0x54));
        let (r, g, b) = parse_accent_hex("#102030");
        assert!(r.max(g).max(b) >= 180);
        assert_eq!(parse_accent_hex("invalid"), DEFAULT_ACCENT_RGB);
    }

    #[test]
    fn morph_animation_expands_and_collapses() {
        let mut s = UiState::new(false);
        s.set_expanded(true, 1000);
        s.tick_animations(1155);
        assert!(s.shell_width > COMPACT_WIDTH);
        assert!(s.shell_height > COMPACT_HEIGHT);
        s.tick_animations(1400);
        assert!((s.shell_width - EXPANDED_WIDTH).abs() < 0.5);
        assert!((s.shell_height - 345.0).abs() < 1.0);

        s.set_translation_enabled(true, 1500);
        s.tick_animations(1800);
        assert!((s.shell_height - 415.0).abs() < 1.0);
    }

    #[test]
    fn premultiplied_bgra_conversion() {
        let img = AlbumArtImage::from_rgba(1, 1, &[200, 100, 50, 128]);
        assert_eq!(img.bgra_premultiplied.len(), 4);
        assert_eq!(img.bgra_premultiplied[3], 128);
        assert_eq!(img.bgra_premultiplied[0], 25); // B premultiplied
        assert_eq!(img.bgra_premultiplied[1], 50); // G premultiplied
        assert_eq!(img.bgra_premultiplied[2], 100); // R premultiplied
    }
}
