//! Pure-Rust Win32 layered window host, 60fps message loop, pointer/keyboard interaction
//! dispatcher, multi-monitor DPI handling, and Tray/Context menu integration.

use crate::app_controller::AppController;
use crate::settings::SettingsService;
use spotiisland_core::models::AppSettings;

/// Runs the native Windows Dynamic Island UI event loop until the window exits
/// (either via auto-close when Spotify closes, or via `"Thoát hoàn toàn"`).
pub fn run_island_window(
    settings_service: SettingsService,
    settings: AppSettings,
    controller: AppController,
) {
    #[cfg(windows)]
    {
        win_impl::run(settings_service, settings, controller);
    }
    #[cfg(not(windows))]
    {
        let _ = (settings_service, settings);
        let mut ctrl = controller;
        ctrl.shutdown();
    }
}

#[cfg(windows)]
mod win_impl {
    use std::cell::RefCell;
    use std::time::{SystemTime, UNIX_EPOCH};

    use spotiisland_core::layout::monitor_math::{
        compute_snap_or_clamp_px, compute_top_center_px, DEFAULT_SNAP_THRESHOLD_DIP,
        DEFAULT_TOP_MARGIN_DIP, DEFAULT_TOP_SNAP_THRESHOLD_DIP,
    };
    use spotiisland_core::lyrics::{
        build_word_timings, estimate_syllable_count, find_active_line_index,
        get_interpolated_position_ms, VocalKaraokeTracker, DEFAULT_FALLBACK_DURATION_MS,
        DEFAULT_LEAD_OFFSET_MS,
    };
    use spotiisland_core::models::{AppSettings, LyricsPayload, PlayerState};
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN,
        VK_ESCAPE, VK_LEFT, VK_RIGHT, VK_SPACE, VK_UP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        GetWindowLongPtrW, KillTimer, LoadCursorW, MessageBoxW, PostQuitMessage, RegisterClassW,
        SetCursor, SetTimer, SetWindowLongPtrW, ShowWindow, TranslateMessage, CS_DBLCLKS,
        GWLP_USERDATA, IDC_ARROW, IDC_HAND, IDYES, MB_ICONINFORMATION, MB_YESNO, MSG,
        SW_SHOWNOACTIVATE, WA_INACTIVE, WM_ACTIVATE, WM_CREATE, WM_DESTROY, WM_DISPLAYCHANGE,
        WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
        WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    use crate::app_controller::{AppCommand, AppController, UiUpdate};
    use crate::native::backdrop::BackdropColorSampler;
    use crate::native::process_watcher::{
        activate_spotify_window, get_cursor_pos_px, get_dpi_for_window, get_monitor_work_rect_px,
        get_window_rect_px, move_window_px, signal_shutdown_all, spawn_detached_self,
        IslandDisplayMode as NativeDisplayMode, NamedMutex, ScreenRectPx, VisibilityMonitor,
        WATCHER_MUTEX_NAME,
    };
    use crate::native::spicetify_supervisor::launch_spicetify_installer_terminal;
    use crate::native::startup::{
        is_startup_enabled, refresh_startup_path_if_enabled, set_startup_enabled,
    };
    use crate::native::tray::{
        show_context_menu, TrayEvent, TrayIcon, TrayMenuCommand, TrayMenuState, WM_TRAYICON,
    };
    use crate::settings::SettingsService;
    use crate::ui::layout::{
        compute_centered_scroll_for_line, compute_expanded_layout, compute_lyric_rows,
        compute_shell_rect, hit_test, x_to_seek_ms, x_to_volume, CANVAS_WIDTH, SHELL_TOP_MARGIN,
    };
    use crate::ui::renderer::IslandRenderer;
    use crate::ui::state::{
        parse_accent_hex, HoverTarget, IslandDisplayMode, UiLyricLine, UiState, DEFAULT_ACCENT_RGB,
    };

    const WM_MOUSELEAVE: u32 = 0x02A3;
    const TIMER_FRAME: usize = 1;
    const TIMER_ENV: usize = 2;
    const TIMER_DISPLAY_SETTLE: usize = 3;
    const TIMER_DPI_VERIFY: usize = 4;

    struct WindowContext {
        hwnd: HWND,
        settings_service: SettingsService,
        settings: AppSettings,
        controller: AppController,
        renderer: IslandRenderer,
        state: UiState,
        tray: Option<TrayIcon>,
        visibility_monitor: VisibilityMonitor,
        backdrop_sampler: BackdropColorSampler,
        vocal_tracker: VocalKaraokeTracker,

        raw_player_state: PlayerState,
        raw_lyrics: LyricsPayload,
        dpi_scale: f32,
        last_backdrop_sample_ms: u64,
        last_tray_tip: String,
        tracking_mouse_leave: bool,
        pending_topology_recenter: bool,
        verify_prefer_primary: bool,
    }

    impl WindowContext {
        fn hwnd_raw(&self) -> isize {
            self.hwnd.0 as isize
        }

        fn menu_state(&self) -> TrayMenuState {
            TrayMenuState {
                auto_follow_spotify: self.settings.auto_follow_spotify,
                translate_lyrics_vi: self.settings.translate_lyrics_vi,
                hide_when_spotify_visible: self.settings.hide_when_spotify_visible,
                hide_in_fullscreen: self.settings.hide_in_fullscreen,
                auto_collapse_on_deactivate: self.settings.auto_collapse_on_deactivate,
                startup_enabled: self.state.startup_enabled,
            }
        }

        fn sync_settings_mirror(&mut self) {
            self.state.auto_follow_spotify = self.settings.auto_follow_spotify;
            self.state.hide_when_spotify_visible = self.settings.hide_when_spotify_visible;
            self.state.hide_in_fullscreen = self.settings.hide_in_fullscreen;
            self.state.auto_collapse_on_deactivate = self.settings.auto_collapse_on_deactivate;
            self.state.has_custom_position = self.settings.has_custom_position();
            self.state.startup_enabled = is_startup_enabled();
        }

        fn save_settings_and_sync(&mut self) {
            self.settings_service.save(&self.settings);
            self.sync_settings_mirror();
            self.controller
                .send(AppCommand::UpdateSettings(self.settings.clone()));
        }

        fn snap_to_top_center(&mut self, save_clear: bool, prefer_primary: bool) {
            let monitor = get_monitor_work_rect_px(self.hwnd_raw(), prefer_primary);
            let placement = compute_top_center_px(
                monitor.as_pixel_rect(),
                CANVAS_WIDTH as f64,
                monitor.scale_x(),
                monitor.scale_y(),
                DEFAULT_TOP_MARGIN_DIP,
            );
            move_window_px(self.hwnd_raw(), placement.left_px, placement.top_px);

            if save_clear {
                self.settings.custom_x_px = None;
                self.settings.custom_y_px = None;
                self.save_settings_and_sync();
            }

            self.verify_prefer_primary = prefer_primary;
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_DPI_VERIFY, 90, None);
            }
        }

        fn clamp_to_work_area(&self) {
            let Some(win_rect) = get_window_rect_px(self.hwnd_raw()) else {
                return;
            };
            let monitor = get_monitor_work_rect_px(self.hwnd_raw(), false);
            let placement = compute_snap_or_clamp_px(
                win_rect.as_pixel_rect(),
                monitor.as_pixel_rect(),
                CANVAS_WIDTH as f64,
                monitor.scale_x(),
                monitor.scale_y(),
                -1.0,
                -1.0,
                DEFAULT_TOP_MARGIN_DIP,
            );
            if placement.left_px != win_rect.left || placement.top_px != win_rect.top {
                move_window_px(self.hwnd_raw(), placement.left_px, placement.top_px);
            }
        }

        fn snap_or_save_after_drag(&mut self) {
            let Some(win_rect) = get_window_rect_px(self.hwnd_raw()) else {
                return;
            };
            let monitor = get_monitor_work_rect_px(self.hwnd_raw(), false);
            let placement = compute_snap_or_clamp_px(
                win_rect.as_pixel_rect(),
                monitor.as_pixel_rect(),
                CANVAS_WIDTH as f64,
                monitor.scale_x(),
                monitor.scale_y(),
                DEFAULT_SNAP_THRESHOLD_DIP,
                DEFAULT_TOP_SNAP_THRESHOLD_DIP,
                DEFAULT_TOP_MARGIN_DIP,
            );
            move_window_px(self.hwnd_raw(), placement.left_px, placement.top_px);

            if placement.is_centered {
                self.settings.custom_x_px = None;
                self.settings.custom_y_px = None;
                self.save_settings_and_sync();
                self.verify_prefer_primary = false;
                unsafe {
                    let _ = SetTimer(self.hwnd, TIMER_DPI_VERIFY, 90, None);
                }
            } else {
                self.settings.custom_x_px = Some(placement.left_px);
                self.settings.custom_y_px = Some(placement.top_px);
                self.save_settings_and_sync();
            }
        }

        fn nominal_island_rect_px(&self) -> ScreenRectPx {
            let shell = compute_shell_rect(&self.state);
            let scale = self.dpi_scale as f64;
            if let Some(wr) = get_window_rect_px(self.hwnd_raw()) {
                let left = wr.left + (shell.x as f64 * scale).round() as i32;
                let top = wr.top + (SHELL_TOP_MARGIN as f64 * scale).round() as i32;
                let w = (shell.w as f64 * scale).round() as i32;
                let h = (shell.h as f64 * scale).round() as i32;
                ScreenRectPx::new(left, top, left + w, top + h)
            } else {
                ScreenRectPx::new(0, 0, 182, 36)
            }
        }

        fn handle_dpi_refresh(&mut self) {
            let (dpi_x, _) = get_dpi_for_window(self.hwnd_raw());
            let new_scale = (dpi_x.max(96) as f32) / 96.0;
            if (new_scale - self.dpi_scale).abs() > 0.01 {
                self.dpi_scale = new_scale;
                let _ = self.renderer.set_dpi_scale(new_scale);
                self.state.dirty = true;
            }
        }

        fn on_frame_tick(&mut self) {
            let now_ms = now_u64_ms();

            // 1. Drain controller updates
            let updates = self.controller.drain_updates();
            for upd in updates {
                match upd {
                    UiUpdate::PlayerStateChanged(ps) => {
                        self.apply_player_state(ps, now_ms);
                    }
                    UiUpdate::LyricsChanged { track_id, payload } => {
                        if track_id == self.state.track_id {
                            self.apply_lyrics_payload(payload);
                        }
                    }
                    UiUpdate::LyricsStatusText(text) => {
                        self.state.lyrics_status_text = text;
                        self.state.dirty = true;
                    }
                    UiUpdate::TranslationsReady { track_id, updates } => {
                        if track_id == self.state.track_id {
                            for (idx, tr) in updates {
                                if let Some(line) = self.state.lyrics_lines.get_mut(idx) {
                                    line.translated_text = Some(tr);
                                }
                            }
                            self.recompute_lyrics_scroll(false);
                            self.state.dirty = true;
                        }
                    }
                    UiUpdate::AlbumArtReady { track_id, image } => {
                        if track_id == self.state.track_id {
                            self.state.set_album_art(image);
                        }
                    }
                    UiUpdate::ManualRepairResult(res) => {
                        if !res.success && res.missing_spicetify_cli {
                            let title = HSTRING::from("SpotiIsland — Thiếu Spicetify CLI");
                            let body = HSTRING::from(
                                "Máy của bạn chưa có Spicetify CLI để Spotify kết nối nâng cao với SpotiIsland.\n\n(SpotiIsland vẫn đang tự động đồng bộ qua Windows SMTC.)\n\nBạn có muốn mở PowerShell để tự động cài Spicetify CLI ngay bây giờ không?",
                            );
                            let answer = unsafe {
                                MessageBoxW(
                                    self.hwnd,
                                    PCWSTR(body.as_ptr()),
                                    PCWSTR(title.as_ptr()),
                                    MB_YESNO | MB_ICONINFORMATION,
                                )
                            };
                            if answer == IDYES {
                                self.state.lyrics_status_text =
                                    if launch_spicetify_installer_terminal() {
                                        "Đang mở PowerShell cài Spicetify CLI. Cài xong hãy bấm Cài / Sửa kết nối Spotify lại."
                                            .to_string()
                                    } else {
                                        "Không thể tự mở PowerShell. Hãy cài Spicetify CLI thủ công."
                                            .to_string()
                                    };
                                self.state.dirty = true;
                            }
                        }
                    }
                    UiUpdate::AutoCloseRequested | UiUpdate::ExternalShutdownRequested => {
                        // Clean UI exit (for AutoClose, --watch remains active to auto-reopen!)
                        unsafe {
                            let _ = DestroyWindow(self.hwnd);
                        }
                        return;
                    }
                }
            }

            // 2. Interpolate track playback position & vocal karaoke progress
            if self.raw_player_state.connected && !self.state.is_seeking {
                let pos = get_interpolated_position_ms(Some(&self.raw_player_state), now_ms as i64);
                if (pos as f64 - self.state.display_position_ms).abs() > 0.5 {
                    self.state.display_position_ms = pos as f64;
                    if self.state.is_expanded {
                        self.state.dirty = true;
                    }
                }
                self.update_active_lyric_line(pos, false);

                if self.state.is_expanded
                    && self.state.is_playing
                    && self.state.active_line_index.is_some()
                {
                    let vocal = self.controller.audio().get_vocal_metrics(true);
                    let prog = self.vocal_tracker.update(pos, true, vocal);
                    if (prog - self.state.active_line_progress).abs() > 0.0008 {
                        self.state.active_line_progress = prog;
                        self.state.dirty = true;
                    }
                }
            }

            // 3. Sample 16-band audio visualizer levels when compact pill is visible
            if self.state.morph_t < 0.45 && self.state.visibility_opacity > 0.05 {
                let raw_levels = self.controller.audio().levels(self.state.is_playing);
                let mut f32_levels = [0.0f32; 16];
                for (dst, &src) in f32_levels.iter_mut().zip(raw_levels.iter()) {
                    *dst = src as f32;
                }
                self.state.update_eq_levels(&f32_levels);
            }

            // 4. Advance UI spring/morph/visibility/volume/scroll animations
            let outcome = self.state.tick_animations(now_ms);
            if outcome.trigger_single_click_toggle {
                self.toggle_expanded(now_ms);
            }
            if let Some((vol, is_final)) = outcome.volume_glide_update {
                self.controller.send(AppCommand::SetVolume {
                    volume: vol,
                    force_immediate: is_final,
                });
            }

            // 5. Render Direct2D frame & present via UpdateLayeredWindow when dirty
            if self.state.dirty {
                let _ = self
                    .renderer
                    .render_and_present(self.hwnd, &self.state, None);
                self.state.dirty = false;
            }
        }

        fn on_env_tick(&mut self) {
            if self.state.is_morphing_to_spotify {
                return;
            }
            let now_ms = now_u64_ms();
            let rect_px = self.nominal_island_rect_px();
            let next_native = self.visibility_monitor.evaluate_display_mode(
                self.hwnd_raw(),
                rect_px,
                self.settings.hide_when_spotify_visible,
                self.settings.hide_in_fullscreen,
                self.state.is_expanded,
                self.state.display_mode == IslandDisplayMode::FullscreenHoverVisible,
            );
            let next_mode = map_display_mode(next_native);

            if next_mode != self.state.display_mode {
                let should_capture = matches!(
                    next_mode,
                    IslandDisplayMode::Normal | IslandDisplayMode::FullscreenHoverVisible
                );
                self.controller.audio().set_active(should_capture);
                self.state.set_display_mode(next_mode, now_ms, false);
            }

            // Sample desktop backdrop behind island for Frosted Adaptive Glass tinting
            if matches!(
                self.state.display_mode,
                IslandDisplayMode::Normal | IslandDisplayMode::FullscreenHoverVisible
            ) && now_ms.saturating_sub(self.last_backdrop_sample_ms) >= 160
            {
                self.last_backdrop_sample_ms = now_ms;
                let rgb = self.backdrop_sampler.sample_around_rect(rect_px);
                self.state.set_backdrop_rgb((rgb.r, rgb.g, rgb.b));
            }
        }

        fn apply_player_state(&mut self, ps: PlayerState, now_ms: u64) {
            let track_changed = ps.track_id != self.state.track_id;
            self.raw_player_state = ps.clone();

            self.state.connected = ps.connected;
            self.state.sync_source_label = if ps.connected {
                ps.source.label().to_string()
            } else {
                String::new()
            };
            self.state.has_track = ps.connected && ps.has_track();
            self.state.track_id = ps.track_id.clone();
            self.state.is_playing = ps.is_playing;
            self.state.duration_ms = ps.duration_ms.max(1);
            self.state.is_muted = ps.is_muted;
            self.state.is_liked = ps.is_liked;
            self.state.is_shuffle = ps.is_shuffle;
            self.state.repeat_mode = ps.repeat_mode as i32;

            if self.state.has_track {
                self.state.title = ps.title.clone();
                self.state.artist = ps.artist.clone();
            } else if ps.connected {
                self.state.title = "Chưa có bài hát đang phát".to_string();
                self.state.artist = "Mở một bài hát trong Spotify".to_string();
            } else {
                self.state.title = "Đang chờ Spotify...".to_string();
                self.state.artist = "Tự động đồng bộ khi Spotify phát".to_string();
            }

            if !self.state.vol_pointer_down && !self.state.vol_gliding {
                self.state.volume = ps.volume.clamp(0.0, 1.0);
                self.state.visual_volume = self.state.volume;
            }

            if track_changed {
                self.vocal_tracker.clear();
                self.state.active_line_index = None;
                self.state.active_line_progress = 0.0;
                self.state.is_manual_scrolling = false;
                self.state.accent_rgb = DEFAULT_ACCENT_RGB;
            }

            if !self.state.is_seeking {
                let pos = get_interpolated_position_ms(Some(&self.raw_player_state), now_ms as i64);
                self.state.display_position_ms = pos as f64;
                self.update_active_lyric_line(pos, track_changed);
            }

            // Update tray tooltip cleanly when changed
            let tip = if self.state.has_track {
                format!("SpotiIsland · {} - {}", self.state.title, self.state.artist)
            } else if self.state.connected {
                "SpotiIsland · Đã kết nối Spotify".to_string()
            } else {
                "SpotiIsland · Đang chờ Spotify".to_string()
            };
            if tip != self.last_tray_tip {
                self.last_tray_tip = tip.clone();
                if let Some(ref tray) = self.tray {
                    tray.update_tooltip(&tip);
                }
            }

            self.state.dirty = true;
        }

        fn apply_lyrics_payload(&mut self, payload: LyricsPayload) {
            self.raw_lyrics = payload.clone();
            self.state.lyrics_provider = if payload.has_lyrics() {
                payload.provider.clone()
            } else {
                String::new()
            };

            if let Some(ref hex) = payload.accent_hex {
                self.state.accent_rgb = parse_accent_hex(hex);
            } else if payload.has_lyrics() {
                self.state.accent_rgb = DEFAULT_ACCENT_RGB;
            }

            self.state.lyrics_lines = payload
                .lines
                .iter()
                .map(|l| UiLyricLine::new(l.start_time_ms, l.text.clone()))
                .collect();
            self.state.active_line_index = None;
            self.state.lyrics_scroll_y = 0.0;
            self.state.lyrics_target_scroll_y = 0.0;

            if payload.has_lyrics() {
                self.state.lyrics_status_text.clear();
            }

            let pos = self.state.display_position_ms.round() as i64;
            self.update_active_lyric_line(pos, true);
            self.recompute_lyrics_scroll(true);
            self.state.dirty = true;
        }

        fn update_active_lyric_line(&mut self, position_ms: i64, force_notify: bool) {
            if !self.raw_lyrics.is_synced() || self.state.lyrics_lines.is_empty() {
                self.vocal_tracker.clear();
                self.state.active_line_progress = 0.0;
                return;
            }

            let next = find_active_line_index(
                &self.raw_lyrics.lines,
                position_ms,
                DEFAULT_LEAD_OFFSET_MS,
            );
            if next == self.state.active_line_index && !force_notify {
                return;
            }

            self.state.active_line_index = next;
            for (i, line) in self.state.lyrics_lines.iter_mut().enumerate() {
                line.is_active = next == Some(i);
                line.is_past = next.map(|n| i < n).unwrap_or(false);
            }

            if let Some(idx) = next {
                self.controller.send(AppCommand::SetActiveLineHint(idx));
                if let Some(raw_line) = self.raw_lyrics.lines.get(idx) {
                    let words = build_word_timings(raw_line, DEFAULT_FALLBACK_DURATION_MS);
                    let syllables = estimate_syllable_count(&raw_line.text);
                    self.vocal_tracker.reset(
                        raw_line.start_time_ms,
                        raw_line.end_time_ms,
                        words.len(),
                        syllables,
                        position_ms,
                    );
                    self.state.active_line_progress = self.vocal_tracker.progress();
                }
                self.recompute_lyrics_scroll(false);
            } else {
                self.vocal_tracker.clear();
                self.state.active_line_progress = 0.0;
            }

            self.state.dirty = true;
        }

        fn recompute_lyrics_scroll(&mut self, immediate: bool) {
            let shell = compute_shell_rect(&self.state);
            let exp = compute_expanded_layout(shell, self.state.lyrics_height);
            let (rows, max_scroll) = compute_lyric_rows(
                &self.state.lyrics_lines,
                exp.lyrics_box.w,
                exp.lyrics_box.h,
                self.state.is_translation_enabled,
            );
            self.state.lyrics_max_scroll_y = max_scroll;
            self.state.lyrics_scroll_y = self.state.lyrics_scroll_y.clamp(0.0, max_scroll);

            if !self.state.is_manual_scrolling {
                if let Some(idx) = self.state.active_line_index {
                    let target =
                        compute_centered_scroll_for_line(&rows, idx, exp.lyrics_box.h, max_scroll);
                    self.state.lyrics_target_scroll_y = target;
                    if immediate {
                        self.state.lyrics_scroll_y = target;
                        self.state.lyrics_auto_scrolling = false;
                    } else {
                        self.state.lyrics_auto_scrolling = true;
                    }
                }
            }
        }

        fn toggle_expanded(&mut self, now_ms: u64) {
            let expanding = !self.state.is_expanded;
            self.state.set_expanded(expanding, now_ms);
            if expanding {
                self.recompute_lyrics_scroll(true);
            }
        }

        fn launch_spotify_with_morph(&mut self, now_ms: u64) {
            if self.state.is_morphing_to_spotify {
                return;
            }
            self.state.start_morph_to_spotify(now_ms);
            activate_spotify_window();
        }

        fn handle_menu_command(&mut self, cmd: TrayMenuCommand) {
            let now_ms = now_u64_ms();
            match cmd {
                TrayMenuCommand::ToggleExpand => self.toggle_expanded(now_ms),
                TrayMenuCommand::OpenSpotify => self.launch_spotify_with_morph(now_ms),
                TrayMenuCommand::SnapTopCenter => self.snap_to_top_center(true, false),
                TrayMenuCommand::RepairBridge => {
                    self.controller.send(AppCommand::ManualRepairSpicetify);
                }
                TrayMenuCommand::ToggleAutoFollowSpotify => {
                    self.settings.auto_follow_spotify = !self.settings.auto_follow_spotify;
                    self.save_settings_and_sync();
                    refresh_startup_path_if_enabled(self.settings.auto_follow_spotify);
                    if self.settings.auto_follow_spotify
                        && !NamedMutex::is_held(WATCHER_MUTEX_NAME)
                    {
                        let _ = spawn_detached_self(&["--watch"]);
                    }
                }
                TrayMenuCommand::ToggleTranslation => {
                    let enabled = !self.settings.translate_lyrics_vi;
                    self.settings.translate_lyrics_vi = enabled;
                    self.state.set_translation_enabled(enabled, now_ms);
                    self.save_settings_and_sync();
                    self.controller
                        .send(AppCommand::SetTranslationEnabled(enabled));
                    self.recompute_lyrics_scroll(false);
                }
                TrayMenuCommand::ToggleHideWhenSpotifyVisible => {
                    self.settings.hide_when_spotify_visible =
                        !self.settings.hide_when_spotify_visible;
                    self.save_settings_and_sync();
                }
                TrayMenuCommand::ToggleHideInFullscreen => {
                    self.settings.hide_in_fullscreen = !self.settings.hide_in_fullscreen;
                    self.save_settings_and_sync();
                }
                TrayMenuCommand::ToggleAutoCollapse => {
                    self.settings.auto_collapse_on_deactivate =
                        !self.settings.auto_collapse_on_deactivate;
                    self.save_settings_and_sync();
                }
                TrayMenuCommand::ToggleStartup => {
                    let next = !is_startup_enabled();
                    set_startup_enabled(next, self.settings.auto_follow_spotify);
                    self.state.startup_enabled = is_startup_enabled();
                }
                TrayMenuCommand::ExitAll => {
                    signal_shutdown_all();
                    unsafe {
                        let _ = DestroyWindow(self.hwnd);
                    }
                }
            }
        }

        fn client_px_to_dip(&self, lparam: LPARAM) -> (f32, f32) {
            let x = (lparam.0 & 0xFFFF) as i16 as f32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
            (x / self.dpi_scale, y / self.dpi_scale)
        }

        fn on_mouse_move(&mut self, lparam: LPARAM) {
            if !self.tracking_mouse_leave {
                self.tracking_mouse_leave = true;
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: self.hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut tme);
                }
            }

            let (dx, dy) = self.client_px_to_dip(lparam);

            // 1. Active window shell drag
            if self.state.shell_pointer_down {
                if let Some((sx, sy)) = get_cursor_pos_px() {
                    let delta_x = sx - self.state.shell_down_screen.0;
                    let delta_y = sy - self.state.shell_down_screen.1;
                    if !self.state.shell_did_drag
                        && (delta_x.abs() > 6 || delta_y.abs() > 6)
                    {
                        self.state.shell_did_drag = true;
                        self.state.pending_single_click_at_ms = None;
                    }
                    if self.state.shell_did_drag {
                        move_window_px(
                            self.hwnd_raw(),
                            self.state.win_down_origin.0 + delta_x,
                            self.state.win_down_origin.1 + delta_y,
                        );
                    }
                }
                return;
            }

            let shell = compute_shell_rect(&self.state);
            let exp = compute_expanded_layout(shell, self.state.lyrics_height);

            // 2. Active seek bar drag
            if self.state.is_seeking {
                let target_ms = x_to_seek_ms(exp.seek_track_visual, dx, self.state.duration_ms);
                self.state.display_position_ms = target_ms;
                self.update_active_lyric_line(target_ms.round() as i64, false);
                self.state.dirty = true;
                return;
            }

            // 3. Active volume track drag
            if self.state.vol_pointer_down {
                if !self.state.vol_did_drag && (dx - self.state.vol_pointer_down_x).abs() > 4.0 {
                    self.state.vol_did_drag = true;
                    self.state.stop_volume_glide();
                }
                if self.state.vol_did_drag {
                    let vol = x_to_volume(exp.vol_track, dx);
                    self.state.visual_volume = vol;
                    self.state.volume = vol;
                    if vol > 0.0 {
                        self.state.is_muted = false;
                    }
                    self.controller.send(AppCommand::SetVolume {
                        volume: vol,
                        force_immediate: false,
                    });
                    self.state.dirty = true;
                }
                return;
            }

            // 4. Active lyrics drag-to-scroll
            if self.state.lyrics_pointer_down {
                let move_y = dy - self.state.lyrics_drag_origin.1;
                let move_x = dx - self.state.lyrics_drag_origin.0;
                if !self.state.lyrics_did_drag && (move_y.abs() > 6.0 || move_x.abs() > 6.0) {
                    self.state.lyrics_did_drag = true;
                    self.state.notify_manual_scroll(now_u64_ms());
                }
                if self.state.lyrics_did_drag {
                    let next_scroll = (self.state.lyrics_start_scroll - move_y)
                        .clamp(0.0, self.state.lyrics_max_scroll_y);
                    self.state.lyrics_scroll_y = next_scroll;
                    self.state.dirty = true;
                }
                return;
            }

            // 5. Passive hover feedback
            let hit = hit_test(&self.state, dx, dy);
            if hit.target != self.state.hover || hit.lyric_index != self.state.hover_lyric_index {
                self.state.hover = hit.target;
                self.state.hover_lyric_index = hit.lyric_index;
                self.state.dirty = true;
            }
        }

        fn on_mouse_leave(&mut self) {
            self.tracking_mouse_leave = false;
            if self.state.hover != HoverTarget::None || self.state.hover_lyric_index.is_some() {
                self.state.hover = HoverTarget::None;
                self.state.hover_lyric_index = None;
                self.state.dirty = true;
            }
        }

        fn on_lbutton_down(&mut self, lparam: LPARAM) {
            let (dx, dy) = self.client_px_to_dip(lparam);
            let now_ms = now_u64_ms();
            let hit = hit_test(&self.state, dx, dy);
            let shell = compute_shell_rect(&self.state);
            let exp = compute_expanded_layout(shell, self.state.lyrics_height);

            match hit.target {
                HoverTarget::None => {}
                HoverTarget::Like => self.controller.send(AppCommand::ToggleLike),
                HoverTarget::Collapse => self.state.set_expanded(false, now_ms),
                HoverTarget::ResumeSync => {
                    self.state.resume_auto_scroll();
                    self.recompute_lyrics_scroll(false);
                }
                HoverTarget::Translate => {
                    self.handle_menu_command(TrayMenuCommand::ToggleTranslation);
                }
                HoverTarget::Shuffle => self.controller.send(AppCommand::ToggleShuffle),
                HoverTarget::Prev => self.controller.send(AppCommand::Previous),
                HoverTarget::PlayPause => self.controller.send(AppCommand::PlayPause),
                HoverTarget::Next => self.controller.send(AppCommand::Next),
                HoverTarget::Repeat => self.controller.send(AppCommand::CycleRepeat),
                HoverTarget::SeekTrack => {
                    self.state.is_seeking = true;
                    let target_ms =
                        x_to_seek_ms(exp.seek_track_visual, dx, self.state.duration_ms);
                    self.state.display_position_ms = target_ms;
                    self.update_active_lyric_line(target_ms.round() as i64, false);
                    self.state.dirty = true;
                    unsafe {
                        let _ = SetCapture(self.hwnd);
                    }
                }
                HoverTarget::VolumeMinus | HoverTarget::VolumePlus => {
                    let dir = if hit.target == HoverTarget::VolumeMinus {
                        -1
                    } else {
                        1
                    };
                    self.state.vol_step_dir = dir;
                    self.state.vol_step_tick_count = 0;
                    self.state.vol_step_next_ms = now_ms + 130;
                    let next = (self.state.visual_volume + (dir as f64) * 0.08).clamp(0.0, 1.0);
                    if let Some((vol, is_final)) = self.state.start_volume_glide(next, now_ms) {
                        self.controller.send(AppCommand::SetVolume {
                            volume: vol,
                            force_immediate: is_final,
                        });
                    }
                    unsafe {
                        let _ = SetCapture(self.hwnd);
                    }
                }
                HoverTarget::VolumeKnob | HoverTarget::VolumeTrack => {
                    self.state.vol_step_dir = 0;
                    self.state.vol_pointer_down = true;
                    self.state.vol_did_drag = false;
                    self.state.vol_pointer_down_x = dx;
                    self.state.vol_started_on_knob = hit.target == HoverTarget::VolumeKnob;
                    if !self.state.vol_started_on_knob {
                        let target_vol = x_to_volume(exp.vol_track, dx);
                        if let Some((vol, is_final)) =
                            self.state.start_volume_glide(target_vol, now_ms)
                        {
                            self.controller.send(AppCommand::SetVolume {
                                volume: vol,
                                force_immediate: is_final,
                            });
                        }
                    }
                    unsafe {
                        let _ = SetCapture(self.hwnd);
                    }
                }
                HoverTarget::LyricsViewport => {
                    self.state.lyrics_pointer_down = true;
                    self.state.lyrics_did_drag = false;
                    self.state.lyrics_drag_origin = (dx, dy);
                    self.state.lyrics_start_scroll = self.state.lyrics_scroll_y;
                    self.state.pressed_lyric_index = hit.lyric_index;
                    unsafe {
                        let _ = SetCapture(self.hwnd);
                    }
                }
                HoverTarget::Shell | HoverTarget::Header => {
                    self.state.double_click_handled = false;
                    self.state.shell_pointer_down = true;
                    self.state.shell_did_drag = false;
                    self.state.shell_down_client = (dx, dy);
                    self.state.shell_down_screen = get_cursor_pos_px().unwrap_or((0, 0));
                    self.state.win_down_origin = get_window_rect_px(self.hwnd_raw())
                        .map(|r| (r.left, r.top))
                        .unwrap_or((0, 0));
                    unsafe {
                        let _ = SetCapture(self.hwnd);
                    }
                }
            }
        }

        fn on_lbutton_dblclk(&mut self, lparam: LPARAM) {
            let (dx, dy) = self.client_px_to_dip(lparam);
            let hit = hit_test(&self.state, dx, dy);
            if matches!(hit.target, HoverTarget::Shell | HoverTarget::Header) {
                self.state.pending_single_click_at_ms = None;
                self.state.double_click_handled = true;
                self.state.shell_pointer_down = false;
                self.state.shell_did_drag = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.launch_spotify_with_morph(now_u64_ms());
            }
        }

        fn on_lbutton_up(&mut self, lparam: LPARAM) {
            let (dx, _dy) = self.client_px_to_dip(lparam);
            let now_ms = now_u64_ms();
            let shell = compute_shell_rect(&self.state);
            let exp = compute_expanded_layout(shell, self.state.lyrics_height);

            unsafe {
                let _ = ReleaseCapture();
            }

            if self.state.is_seeking {
                self.state.is_seeking = false;
                let target_ms = x_to_seek_ms(exp.seek_track_visual, dx, self.state.duration_ms);
                self.state.display_position_ms = target_ms;
                let rounded = target_ms.round() as i64;
                self.update_active_lyric_line(rounded, true);
                self.controller.send(AppCommand::Seek(rounded));
                self.state.dirty = true;
                return;
            }

            if self.state.vol_step_dir != 0 {
                self.state.vol_step_dir = 0;
                self.state.vol_step_tick_count = 0;
                return;
            }

            if self.state.vol_pointer_down {
                let was_knob_click = self.state.vol_started_on_knob && !self.state.vol_did_drag;
                let was_drag = self.state.vol_did_drag;
                self.state.vol_pointer_down = false;
                self.state.vol_did_drag = false;
                self.state.vol_started_on_knob = false;

                if was_knob_click {
                    self.controller.send(AppCommand::ToggleMute);
                } else if was_drag {
                    self.controller.send(AppCommand::SetVolume {
                        volume: self.state.visual_volume,
                        force_immediate: true,
                    });
                }
                return;
            }

            if self.state.lyrics_pointer_down {
                let was_drag = self.state.lyrics_did_drag;
                let pressed_idx = self.state.pressed_lyric_index;
                self.state.lyrics_pointer_down = false;
                self.state.lyrics_did_drag = false;
                self.state.pressed_lyric_index = None;

                if !was_drag {
                    if let Some(idx) = pressed_idx {
                        if let Some(line) = self.state.lyrics_lines.get(idx) {
                            if line.is_synced {
                                let target = line.start_time_ms;
                                self.state.resume_auto_scroll();
                                self.state.display_position_ms = target as f64;
                                self.update_active_lyric_line(target, true);
                                self.controller.send(AppCommand::Seek(target));
                            }
                        }
                    }
                }
                return;
            }

            if self.state.double_click_handled {
                self.state.double_click_handled = false;
                self.state.shell_pointer_down = false;
                return;
            }

            if self.state.shell_pointer_down {
                let was_drag = self.state.shell_did_drag;
                self.state.shell_pointer_down = false;
                self.state.shell_did_drag = false;

                if was_drag {
                    self.snap_or_save_after_drag();
                } else {
                    // Schedule delayed single-click so double-click morph into Spotify wins cleanly
                    self.state.pending_single_click_at_ms = Some(now_ms + 210);
                }
            }
        }

        fn on_mouse_wheel(&mut self, wparam: WPARAM) {
            let delta = ((wparam.0 >> 16) as i16) as i32;
            let now_ms = now_u64_ms();
            match self.state.hover {
                HoverTarget::VolumeMinus
                | HoverTarget::VolumeTrack
                | HoverTarget::VolumeKnob
                | HoverTarget::VolumePlus => {
                    let step = if delta > 0 { 0.05 } else { -0.05 };
                    let next = (self.state.visual_volume + step).clamp(0.0, 1.0);
                    if let Some((vol, is_final)) = self.state.start_volume_glide(next, now_ms) {
                        self.controller.send(AppCommand::SetVolume {
                            volume: vol,
                            force_immediate: is_final,
                        });
                    }
                }
                HoverTarget::LyricsViewport => {
                    self.state.notify_manual_scroll(now_ms);
                    let scroll_step = if delta > 0 { -32.0 } else { 32.0 };
                    self.state.lyrics_scroll_y = (self.state.lyrics_scroll_y + scroll_step)
                        .clamp(0.0, self.state.lyrics_max_scroll_y);
                    self.state.dirty = true;
                }
                _ => {}
            }
        }

        fn on_key_down(&mut self, vk: u16) {
            let now_ms = now_u64_ms();
            if vk == VK_ESCAPE.0 && self.state.is_expanded {
                self.state.set_expanded(false, now_ms);
            } else if vk == VK_SPACE.0 {
                self.controller.send(AppCommand::PlayPause);
            } else if vk == VK_LEFT.0 {
                let target = (self.state.display_position_ms as i64 - 5000).max(0);
                self.controller.send(AppCommand::Seek(target));
            } else if vk == VK_RIGHT.0 {
                let target = (self.state.display_position_ms as i64 + 5000)
                    .min(self.state.duration_ms);
                self.controller.send(AppCommand::Seek(target));
            } else if vk == VK_UP.0 {
                self.controller.send(AppCommand::VolumeDelta(0.05));
            } else if vk == VK_DOWN.0 {
                self.controller.send(AppCommand::VolumeDelta(-0.05));
            }
        }
    }

    fn map_display_mode(m: NativeDisplayMode) -> IslandDisplayMode {
        match m {
            NativeDisplayMode::Normal => IslandDisplayMode::Normal,
            NativeDisplayMode::HiddenBySpotify => IslandDisplayMode::HiddenBySpotify,
            NativeDisplayMode::FullscreenTucked => IslandDisplayMode::FullscreenTucked,
            NativeDisplayMode::FullscreenHoverVisible => IslandDisplayMode::FullscreenHoverVisible,
        }
    }

    pub fn run(
        settings_service: SettingsService,
        settings: AppSettings,
        controller: AppController,
    ) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

            let hinstance = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("SpotiIslandLayeredWindow");

            let wc = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_name,
                w!("SpotiIsland"),
                WS_POPUP,
                0,
                0,
                476,
                480,
                HWND::default(),
                None,
                hinstance,
                None,
            )
            .expect("failed to create layered island window");

            let (dpi_x, _) = get_dpi_for_window(hwnd.0 as isize);
            let dpi_scale = (dpi_x.max(96) as f32) / 96.0;
            let renderer = IslandRenderer::new(dpi_scale).expect("failed to init Direct2D");

            let mut state = UiState::new(settings.translate_lyrics_vi);
            state.auto_follow_spotify = settings.auto_follow_spotify;
            state.hide_when_spotify_visible = settings.hide_when_spotify_visible;
            state.hide_in_fullscreen = settings.hide_in_fullscreen;
            state.auto_collapse_on_deactivate = settings.auto_collapse_on_deactivate;
            state.has_custom_position = settings.has_custom_position();
            state.startup_enabled = is_startup_enabled();

            let tray = TrayIcon::new(hwnd.0 as isize, "SpotiIsland · Đang chờ Spotify");

            let ctx = Box::new(RefCell::new(WindowContext {
                hwnd,
                settings_service,
                settings,
                controller,
                renderer,
                state,
                tray,
                visibility_monitor: VisibilityMonitor::new(),
                backdrop_sampler: BackdropColorSampler::new(),
                vocal_tracker: VocalKaraokeTracker::new(),
                raw_player_state: PlayerState::disconnected(),
                raw_lyrics: LyricsPayload::empty("", ""),
                dpi_scale,
                last_backdrop_sample_ms: 0,
                last_tray_tip: String::new(),
                tracking_mouse_leave: false,
                pending_topology_recenter: false,
                verify_prefer_primary: true,
            }));

            // Position, refresh DPI for target monitor, & present initial frame before showing window
            {
                let mut c = ctx.borrow_mut();
                if let (Some(cx), Some(cy)) = (c.settings.custom_x_px, c.settings.custom_y_px) {
                    move_window_px(hwnd.0 as isize, cx, cy);
                    c.clamp_to_work_area();
                } else {
                    c.snap_to_top_center(false, true);
                }
                c.handle_dpi_refresh();
                let pos = get_window_rect_px(hwnd.0 as isize).map(|r| (r.left, r.top));
                let c_ref = &mut *c;
                let _ = c_ref.renderer.render_and_present(hwnd, &c_ref.state, pos);
                c_ref.state.dirty = false;
            }

            let ctx_ptr = Box::into_raw(ctx);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr as isize);

            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetTimer(hwnd, TIMER_FRAME, 16, None);
            let _ = SetTimer(hwnd, TIMER_ENV, 110, None);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            // Detach userdata (in case loop exited before WM_DESTROY) and reclaim ctx_ptr
            // directly so TrayIcon::drop (NIM_DELETE), controller.shutdown(), and Direct2D
            // COM cleanup always execute before CoUninitialize().
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let boxed = Box::from_raw(ctx_ptr);
            boxed.borrow_mut().controller.shutdown();
            drop(boxed);

            CoUninitialize();
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<WindowContext>;
        if ptr.is_null() {
            if msg == WM_CREATE {
                return LRESULT(0);
            }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }

        let cell = &*ptr;

        match msg {
            WM_TIMER => {
                if let Ok(mut ctx) = cell.try_borrow_mut() {
                    match wparam.0 {
                        TIMER_FRAME => ctx.on_frame_tick(),
                        TIMER_ENV => ctx.on_env_tick(),
                        TIMER_DISPLAY_SETTLE => {
                            let _ = KillTimer(hwnd, TIMER_DISPLAY_SETTLE);
                            ctx.handle_dpi_refresh();
                            let topo = ctx.pending_topology_recenter;
                            ctx.pending_topology_recenter = false;
                            if !ctx.settings.has_custom_position() {
                                ctx.snap_to_top_center(false, topo);
                            } else {
                                ctx.clamp_to_work_area();
                            }
                        }
                        TIMER_DPI_VERIFY => {
                            let _ = KillTimer(hwnd, TIMER_DPI_VERIFY);
                            ctx.handle_dpi_refresh();
                            if !ctx.settings.has_custom_position() {
                                let prefer = ctx.verify_prefer_primary;
                                let monitor = get_monitor_work_rect_px(ctx.hwnd_raw(), prefer);
                                let placement = compute_top_center_px(
                                    monitor.as_pixel_rect(),
                                    CANVAS_WIDTH as f64,
                                    monitor.scale_x(),
                                    monitor.scale_y(),
                                    DEFAULT_TOP_MARGIN_DIP,
                                );
                                move_window_px(ctx.hwnd_raw(), placement.left_px, placement.top_px);
                            }
                        }
                        _ => {}
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                if let Ok(mut ctx) = cell.try_borrow_mut() {
                    ctx.on_mouse_move(lparam);
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                if let Ok(mut ctx) = cell.try_borrow_mut() {
                    ctx.on_mouse_leave();
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if let Ok(ctx) = cell.try_borrow() {
                    let is_hand = !matches!(ctx.state.hover, HoverTarget::None);
                    let cursor_id = if is_hand { IDC_HAND } else { IDC_ARROW };
                    if let Ok(cur) = LoadCursorW(None, cursor_id) {
                        SetCursor(cur);
                        return LRESULT(1);
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_LBUTTONDOWN => {
                if let Ok(mut ctx) = cell.try_borrow_mut() {
                    ctx.on_lbutton_down(lparam);
                }
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                if let Ok(mut ctx) = cell.try_borrow_mut() {
                    ctx.on_lbutton_dblclk(lparam);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if let Ok(mut ctx) = cell.try_borrow_mut() {
                    ctx.on_lbutton_up(lparam);
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                if let Ok(mut ctx) = cell.try_borrow_mut() {
                    ctx.on_mouse_wheel(wparam);
                }
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                let menu_state = cell.try_borrow().ok().map(|c| c.menu_state());
                if let Some(ms) = menu_state {
                    if let Some(cmd) = show_context_menu(hwnd.0 as isize, ms) {
                        if let Ok(mut ctx) = cell.try_borrow_mut() {
                            ctx.handle_menu_command(cmd);
                        }
                    }
                }
                LRESULT(0)
            }
            WM_TRAYICON => {
                let event = cell.try_borrow().ok().and_then(|c| {
                    let ms = c.menu_state();
                    c.tray
                        .as_ref()
                        .and_then(|t| t.handle_tray_message(lparam.0, ms))
                });
                if let Some(ev) = event {
                    if let Ok(mut ctx) = cell.try_borrow_mut() {
                        match ev {
                            TrayEvent::LeftClick => ctx.toggle_expanded(now_u64_ms()),
                            TrayEvent::DoubleClick => ctx.launch_spotify_with_morph(now_u64_ms()),
                            TrayEvent::MenuCommand(cmd) => ctx.handle_menu_command(cmd),
                        }
                    }
                }
                LRESULT(0)
            }
            WM_ACTIVATE => {
                let active_state = (wparam.0 & 0xFFFF) as u32;
                if active_state == WA_INACTIVE {
                    if let Ok(mut ctx) = cell.try_borrow_mut() {
                        if ctx.settings.auto_collapse_on_deactivate && ctx.state.is_expanded {
                            ctx.state.set_expanded(false, now_u64_ms());
                        }
                    }
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if let Ok(mut ctx) = cell.try_borrow_mut() {
                    ctx.on_key_down(wparam.0 as u16);
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                if let Ok(mut ctx) = cell.try_borrow_mut() {
                    ctx.pending_topology_recenter = true;
                    let _ = SetTimer(hwnd, TIMER_DISPLAY_SETTLE, 180, None);
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let suggested = lparam.0 as *const RECT;
                if !suggested.is_null() {
                    let r = *suggested;
                    move_window_px(hwnd.0 as isize, r.left, r.top);
                }
                if let Ok(mut ctx) = cell.try_borrow_mut() {
                    ctx.handle_dpi_refresh();
                    let _ = SetTimer(hwnd, TIMER_DISPLAY_SETTLE, 160, None);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = KillTimer(hwnd, TIMER_FRAME);
                let _ = KillTimer(hwnd, TIMER_ENV);
                let _ = KillTimer(hwnd, TIMER_DISPLAY_SETTLE);
                let _ = KillTimer(hwnd, TIMER_DPI_VERIFY);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    fn now_u64_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}
