#![cfg_attr(not(windows), allow(dead_code))]
//! Windows SMTC (`GlobalSystemMediaTransportControlsSessionManager`) + WASAPI per-app volume
//! bridge for zero-config automatic Spotify synchronization.
//!
//! Automatically binds and re-binds whenever `Spotify.exe` starts, stops, or restarts,
//! reading track metadata, album art thumbnails, playback/timeline/shuffle/repeat state,
//! and controlling Spotify's per-process WASAPI audio volume & mute without requiring Spicetify.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;

use spotiisland_core::models::{PlayerState, SyncSource};
use tokio::sync::watch;

/// Latest snapshot sampled from Windows SMTC + WASAPI for Spotify.
#[derive(Debug, Clone, PartialEq)]
pub struct SmtcSnapshot {
    pub connected: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub is_playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub shuffle: bool,
    pub repeat_mode: String,
    pub volume: f64,
    pub is_muted: bool,
    pub thumbnail_bytes: Option<Vec<u8>>,
    pub thumbnail_key: String,
    pub timestamp_ms: i64,
}

impl Default for SmtcSnapshot {
    fn default() -> Self {
        Self {
            connected: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            is_playing: false,
            position_ms: 0,
            duration_ms: 0,
            shuffle: false,
            repeat_mode: "off".to_string(),
            volume: 1.0,
            is_muted: false,
            thumbnail_bytes: None,
            thumbnail_key: String::new(),
            timestamp_ms: 0,
        }
    }
}

impl SmtcSnapshot {
    /// Converts this SMTC + WASAPI snapshot into a [`PlayerState`] suitable for [`SyncArbiter`].
    /// Returns `None` when no Spotify SMTC session is connected.
    pub fn to_player_state(&self) -> Option<PlayerState> {
        if !self.connected {
            return None;
        }

        let repeat_num = match self.repeat_mode.as_str() {
            "context" => 1,
            "track" => 2,
            _ => 0,
        };

        let synthetic_track_id = if !self.title.is_empty() || !self.artist.is_empty() {
            format!("smtc:{}|{}", self.title, self.artist)
        } else {
            String::new()
        };

        Some(PlayerState {
            connected: true,
            source: SyncSource::Smtc,
            track_id: synthetic_track_id,
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            art_url: String::new(),
            art_bytes: self.thumbnail_bytes.clone(),
            is_playing: self.is_playing,
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            volume: self.volume,
            is_muted: self.is_muted,
            is_liked: false,
            is_shuffle: self.shuffle,
            repeat_mode: repeat_num,
            timestamp_ms: self.timestamp_ms,
        })
    }
}

/// Playback & volume commands routed to Windows SMTC / WASAPI when Spicetify WebSocket is offline.
#[derive(Debug, Clone)]
pub enum SmtcCommand {
    PlayPause,
    Next,
    Previous,
    SeekMs(i64),
    ToggleShuffle(bool),
    CycleRepeat,
    #[allow(dead_code)]
    SetRepeat(String),
    SetVolume(f32),
    #[allow(dead_code)]
    VolumeDelta(f32),
    ToggleMute,
    RefreshNow,
    Shutdown,
}

/// Background Windows SMTC + WASAPI bridge with automatic session re-binding.
pub struct SmtcBridge {
    cmd_tx: mpsc::Sender<SmtcCommand>,
    state_rx: watch::Receiver<SmtcSnapshot>,
    running: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl SmtcBridge {
    pub fn start() -> Self {
        let (state_tx, state_rx) = watch::channel(SmtcSnapshot::default());
        let (cmd_tx, cmd_rx) = mpsc::channel::<SmtcCommand>();
        let running = Arc::new(AtomicBool::new(true));

        let worker = {
            let running = Arc::clone(&running);
            let wake_tx = cmd_tx.clone();
            std::thread::Builder::new()
                .name("spotiisland-smtc".to_string())
                .spawn(move || {
                    #[cfg(windows)]
                    {
                        win_impl::run_smtc_loop(running, state_tx, cmd_rx, wake_tx);
                    }
                    #[cfg(not(windows))]
                    {
                        let _ = (state_tx, wake_tx);
                        while running.load(Ordering::Acquire) {
                            match cmd_rx.recv_timeout(std::time::Duration::from_millis(500)) {
                                Ok(SmtcCommand::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                                    break;
                                }
                                _ => {}
                            }
                        }
                    }
                })
                .ok()
        };

        Self {
            cmd_tx,
            state_rx,
            running,
            worker,
        }
    }

    /// Returns a cloned watch receiver for observing SMTC snapshots asynchronously or synchronously.
    pub fn subscribe(&self) -> watch::Receiver<SmtcSnapshot> {
        self.state_rx.clone()
    }

    /// Returns a cloned snapshot of the current SMTC + WASAPI state.
    pub fn current_snapshot(&self) -> SmtcSnapshot {
        self.state_rx.borrow().clone()
    }

    /// Queues a playback or volume command to execute on the SMTC/WASAPI worker thread.
    pub fn send_command(&self, cmd: SmtcCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    /// Convenience helpers matching the Island UI control actions.
    pub fn play_pause(&self) {
        self.send_command(SmtcCommand::PlayPause);
    }

    pub fn next(&self) {
        self.send_command(SmtcCommand::Next);
    }

    pub fn previous(&self) {
        self.send_command(SmtcCommand::Previous);
    }

    pub fn seek(&self, position_ms: i64) {
        self.send_command(SmtcCommand::SeekMs(position_ms));
    }

    pub fn toggle_shuffle(&self, current_shuffle: bool) {
        self.send_command(SmtcCommand::ToggleShuffle(!current_shuffle));
    }

    pub fn cycle_repeat(&self) {
        self.send_command(SmtcCommand::CycleRepeat);
    }

    pub fn set_volume(&self, volume: f32) {
        self.send_command(SmtcCommand::SetVolume(volume));
    }

    #[allow(dead_code)]
    pub fn volume_delta(&self, delta: f32) {
        self.send_command(SmtcCommand::VolumeDelta(delta));
    }

    pub fn toggle_mute(&self) {
        self.send_command(SmtcCommand::ToggleMute);
    }

    #[allow(dead_code)]
    pub fn refresh_now(&self) {
        self.send_command(SmtcCommand::RefreshNow);
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::Release);
        let _ = self.cmd_tx.send(SmtcCommand::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for SmtcBridge {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Reads Spotify's current per-process WASAPI volume and mute state directly.
pub fn read_spotify_wasapi_volume() -> Option<(f64, bool)> {
    #[cfg(windows)]
    {
        win_impl::read_spotify_volume()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Sets Spotify's per-process WASAPI volume (`0.0..=1.0`).
#[allow(dead_code)]
pub fn set_spotify_wasapi_volume(level: f32) -> bool {
    #[cfg(windows)]
    {
        win_impl::set_spotify_volume(level)
    }
    #[cfg(not(windows))]
    {
        let _ = level;
        false
    }
}

/// Sets Spotify's per-process WASAPI mute state.
#[allow(dead_code)]
pub fn set_spotify_wasapi_mute(muted: bool) -> bool {
    #[cfg(windows)]
    {
        win_impl::set_spotify_mute(muted)
    }
    #[cfg(not(windows))]
    {
        let _ = muted;
        false
    }
}

#[cfg(windows)]
mod win_impl {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    use tokio::sync::watch;
    use windows::core::Interface;
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession,
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
        MediaPropertiesChangedEventArgs, PlaybackInfoChangedEventArgs,
        SessionsChangedEventArgs, TimelinePropertiesChangedEventArgs,
    };
    use windows::Media::MediaPlaybackAutoRepeatMode;
    use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
        ISimpleAudioVolume, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    use super::{SmtcCommand, SmtcSnapshot};
    use crate::native::process_watcher::{find_spotify_pids, utc_now_ms};

    /// Windows FILETIME epoch (1601-01-01) to Unix epoch (1970-01-01) in 100ns ticks.
    const WINDOWS_TO_UNIX_EPOCH_TICKS: i64 = 116_444_736_000_000_000;
    const MAX_THUMBNAIL_BYTES: u32 = 8 * 1024 * 1024;

    struct BoundSession {
        session: GlobalSystemMediaTransportControlsSession,
        source_id: String,
        media_token: Option<windows::Foundation::EventRegistrationToken>,
        playback_token: Option<windows::Foundation::EventRegistrationToken>,
        timeline_token: Option<windows::Foundation::EventRegistrationToken>,
    }

    impl BoundSession {
        fn unbind(self) {
            if let Some(tok) = self.media_token {
                let _ = self.session.RemoveMediaPropertiesChanged(tok);
            }
            if let Some(tok) = self.playback_token {
                let _ = self.session.RemovePlaybackInfoChanged(tok);
            }
            if let Some(tok) = self.timeline_token {
                let _ = self.session.RemoveTimelinePropertiesChanged(tok);
            }
        }
    }

    pub fn run_smtc_loop(
        running: Arc<AtomicBool>,
        state_tx: watch::Sender<SmtcSnapshot>,
        cmd_rx: mpsc::Receiver<SmtcCommand>,
        wake_tx: mpsc::Sender<SmtcCommand>,
    ) {
        let com_inited = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };

        let mut manager: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
        let mut sessions_changed_token: Option<windows::Foundation::EventRegistrationToken> = None;
        let mut bound: Option<BoundSession> = None;
        let mut cached_thumb_key = String::new();
        let mut cached_thumb_bytes: Option<Vec<u8>> = None;
        let mut last_snapshot = SmtcSnapshot::default();

        while running.load(Ordering::Acquire) {
            // Lazily acquire (or re-acquire) SMTC session manager.
            if manager.is_none() {
                if let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
                    if let Ok(mgr) = op.get() {
                        let tx = wake_tx.clone();
                        let handler = TypedEventHandler::<
                            GlobalSystemMediaTransportControlsSessionManager,
                            SessionsChangedEventArgs,
                        >::new(move |_, _| {
                            let _ = tx.send(SmtcCommand::RefreshNow);
                            Ok(())
                        });
                        sessions_changed_token = mgr.SessionsChanged(&handler).ok();
                        manager = Some(mgr);
                    }
                }
            }

            // Re-bind to active Spotify session whenever Spotify starts/restarts.
            if let Some(ref mgr) = manager {
                let fresh_session = find_spotify_session(mgr);
                match (&bound, fresh_session) {
                    (Some(existing), Some((candidate, cand_id))) => {
                        // Check if the underlying COM session object changed (e.g. Spotify restarted).
                        let same_object = existing.session == candidate && existing.source_id == cand_id;
                        if !same_object {
                            if let Some(old) = bound.take() {
                                old.unbind();
                            }
                            bound = Some(bind_session(candidate, cand_id, &wake_tx));
                        }
                    }
                    (None, Some((candidate, cand_id))) => {
                        bound = Some(bind_session(candidate, cand_id, &wake_tx));
                    }
                    (Some(_), None) => {
                        if let Some(old) = bound.take() {
                            old.unbind();
                        }
                    }
                    (None, None) => {}
                }
            }

            // Poll current state snapshot.
            let next_snapshot = if let Some(ref b) = bound {
                match poll_session(
                    &b.session,
                    &mut cached_thumb_key,
                    &mut cached_thumb_bytes,
                    &last_snapshot,
                ) {
                    Some(snap) => snap,
                    None => {
                        // Session went stale (Spotify closed/restarting) -> drop binding so next tick rebinds cleanly.
                        if let Some(old) = bound.take() {
                            old.unbind();
                        }
                        SmtcSnapshot {
                            timestamp_ms: utc_now_ms(),
                            ..SmtcSnapshot::default()
                        }
                    }
                }
            } else {
                let mut snap = SmtcSnapshot {
                    timestamp_ms: utc_now_ms(),
                    ..SmtcSnapshot::default()
                };
                if let Some((vol, muted)) = read_spotify_volume() {
                    snap.volume = vol;
                    snap.is_muted = muted;
                }
                snap
            };

            if snapshot_meaningfully_changed(&last_snapshot, &next_snapshot) {
                last_snapshot = next_snapshot.clone();
                let _ = state_tx.send(next_snapshot);
            }

            // Wait for commands or wake notifications (350ms poll interval keeps timeline & restarts fresh).
            match cmd_rx.recv_timeout(Duration::from_millis(350)) {
                Ok(cmd) => {
                    if !handle_command(cmd, bound.as_ref().map(|b| &b.session), &last_snapshot) {
                        break;
                    }
                    // Drain any queued burst commands before re-polling.
                    while let Ok(extra) = cmd_rx.try_recv() {
                        if !handle_command(extra, bound.as_ref().map(|b| &b.session), &last_snapshot) {
                            running.store(false, Ordering::Release);
                            break;
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        if let Some(old) = bound.take() {
            old.unbind();
        }
        if let (Some(mgr), Some(tok)) = (manager.take(), sessions_changed_token.take()) {
            let _ = mgr.RemoveSessionsChanged(tok);
        }
        if com_inited {
            unsafe {
                CoUninitialize();
            }
        }
    }

    fn bind_session(
        session: GlobalSystemMediaTransportControlsSession,
        source_id: String,
        wake_tx: &mpsc::Sender<SmtcCommand>,
    ) -> BoundSession {
        let tx1 = wake_tx.clone();
        let media_handler = TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            MediaPropertiesChangedEventArgs,
        >::new(move |_, _| {
            let _ = tx1.send(SmtcCommand::RefreshNow);
            Ok(())
        });
        let media_token = session.MediaPropertiesChanged(&media_handler).ok();

        let tx2 = wake_tx.clone();
        let playback_handler = TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            PlaybackInfoChangedEventArgs,
        >::new(move |_, _| {
            let _ = tx2.send(SmtcCommand::RefreshNow);
            Ok(())
        });
        let playback_token = session.PlaybackInfoChanged(&playback_handler).ok();

        let tx3 = wake_tx.clone();
        let timeline_handler = TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            TimelinePropertiesChangedEventArgs,
        >::new(move |_, _| {
            let _ = tx3.send(SmtcCommand::RefreshNow);
            Ok(())
        });
        let timeline_token = session.TimelinePropertiesChanged(&timeline_handler).ok();

        BoundSession {
            session,
            source_id,
            media_token,
            playback_token,
            timeline_token,
        }
    }

    fn find_spotify_session(
        manager: &GlobalSystemMediaTransportControlsSessionManager,
    ) -> Option<(GlobalSystemMediaTransportControlsSession, String)> {
        let sessions = manager.GetSessions().ok()?;
        let count = sessions.Size().ok()?;
        for idx in 0..count {
            let Ok(session) = sessions.GetAt(idx) else {
                continue;
            };
            let Ok(aumid) = session.SourceAppUserModelId() else {
                continue;
            };
            let id_str = aumid.to_string_lossy();
            if id_str.to_ascii_lowercase().contains("spotify") {
                return Some((session, id_str));
            }
        }
        None
    }

    fn poll_session(
        session: &GlobalSystemMediaTransportControlsSession,
        cached_thumb_key: &mut String,
        cached_thumb_bytes: &mut Option<Vec<u8>>,
        prev: &SmtcSnapshot,
    ) -> Option<SmtcSnapshot> {
        let playback = session.GetPlaybackInfo().ok()?;
        let status = playback.PlaybackStatus().ok()?;
        let is_playing = status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;

        let shuffle = playback
            .IsShuffleActive()
            .ok()
            .and_then(|r| r.Value().ok())
            .unwrap_or(prev.shuffle);

        let repeat_mode = playback
            .AutoRepeatMode()
            .ok()
            .and_then(|r| r.Value().ok())
            .map(|mode| match mode {
                MediaPlaybackAutoRepeatMode::Track => "track",
                MediaPlaybackAutoRepeatMode::List => "context",
                _ => "off",
            })
            .unwrap_or("off")
            .to_string();

        let media = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
        let title = media
            .Title()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        let artist = media
            .Artist()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        let album = media
            .AlbumTitle()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();

        let thumb_key = format!("{title}|{artist}|{album}");
        if thumb_key != *cached_thumb_key {
            *cached_thumb_key = thumb_key.clone();
            *cached_thumb_bytes = media
                .Thumbnail()
                .ok()
                .and_then(|thumb_ref| read_thumbnail_bytes(&thumb_ref));
        }

        let now_ms = utc_now_ms();
        let (position_ms, duration_ms) = match session.GetTimelineProperties() {
            Ok(tl) => {
                let start_ms = tl.StartTime().map(|t| t.Duration / 10_000).unwrap_or(0);
                let end_ms = tl.EndTime().map(|t| t.Duration / 10_000).unwrap_or(0);
                let raw_pos_ms = tl.Position().map(|t| t.Duration / 10_000).unwrap_or(0);
                let dur = (end_ms - start_ms).max(0);
                let mut pos = (raw_pos_ms - start_ms).max(0);

                if is_playing {
                    if let Ok(last_upd) = tl.LastUpdatedTime() {
                        if last_upd.UniversalTime > WINDOWS_TO_UNIX_EPOCH_TICKS {
                            let last_upd_unix_ms =
                                (last_upd.UniversalTime - WINDOWS_TO_UNIX_EPOCH_TICKS) / 10_000;
                            let elapsed = (now_ms - last_upd_unix_ms).clamp(0, 600_000);
                            pos = pos.saturating_add(elapsed);
                        }
                    }
                }

                if dur > 0 {
                    pos = pos.clamp(0, dur);
                }
                (pos, dur)
            }
            Err(_) => (prev.position_ms, prev.duration_ms),
        };

        let (volume, is_muted) = read_spotify_volume().unwrap_or((prev.volume, prev.is_muted));

        Some(SmtcSnapshot {
            connected: true,
            title,
            artist,
            album,
            is_playing,
            position_ms,
            duration_ms,
            shuffle,
            repeat_mode,
            volume,
            is_muted,
            thumbnail_bytes: cached_thumb_bytes.clone(),
            thumbnail_key: thumb_key,
            timestamp_ms: now_ms,
        })
    }

    fn read_thumbnail_bytes(thumb_ref: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
        let stream = thumb_ref.OpenReadAsync().ok()?.get().ok()?;
        let size = stream.Size().ok()?;
        if size == 0 || size > MAX_THUMBNAIL_BYTES as u64 {
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream).ok()?;
        let loaded = reader.LoadAsync(size as u32).ok()?.get().ok()?;
        if loaded == 0 {
            return None;
        }
        let mut bytes = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut bytes).ok()?;
        Some(bytes)
    }

    fn handle_command(
        cmd: SmtcCommand,
        session: Option<&GlobalSystemMediaTransportControlsSession>,
        last_snapshot: &SmtcSnapshot,
    ) -> bool {
        match cmd {
            SmtcCommand::Shutdown => return false,
            SmtcCommand::RefreshNow => {}
            SmtcCommand::PlayPause => {
                if let Some(s) = session {
                    if let Ok(op) = s.TryTogglePlayPauseAsync() {
                        let _ = op.get();
                    }
                }
            }
            SmtcCommand::Next => {
                if let Some(s) = session {
                    if let Ok(op) = s.TrySkipNextAsync() {
                        let _ = op.get();
                    }
                }
            }
            SmtcCommand::Previous => {
                if let Some(s) = session {
                    if let Ok(op) = s.TrySkipPreviousAsync() {
                        let _ = op.get();
                    }
                }
            }
            SmtcCommand::SeekMs(ms) => {
                if let Some(s) = session {
                    let ticks = ms.max(0).saturating_mul(10_000);
                    if let Ok(op) = s.TryChangePlaybackPositionAsync(ticks) {
                        let _ = op.get();
                    }
                }
            }
            SmtcCommand::ToggleShuffle(active) => {
                if let Some(s) = session {
                    if let Ok(op) = s.TryChangeShuffleActiveAsync(active) {
                        let _ = op.get();
                    }
                }
            }
            SmtcCommand::CycleRepeat => {
                let next_mode = match last_snapshot.repeat_mode.as_str() {
                    "off" => MediaPlaybackAutoRepeatMode::List,
                    "context" => MediaPlaybackAutoRepeatMode::Track,
                    _ => MediaPlaybackAutoRepeatMode::None,
                };
                if let Some(s) = session {
                    if let Ok(op) = s.TryChangeAutoRepeatModeAsync(next_mode) {
                        let _ = op.get();
                    }
                }
            }
            SmtcCommand::SetRepeat(mode) => {
                let target = match mode.as_str() {
                    "track" => MediaPlaybackAutoRepeatMode::Track,
                    "context" => MediaPlaybackAutoRepeatMode::List,
                    _ => MediaPlaybackAutoRepeatMode::None,
                };
                if let Some(s) = session {
                    if let Ok(op) = s.TryChangeAutoRepeatModeAsync(target) {
                        let _ = op.get();
                    }
                }
            }
            SmtcCommand::SetVolume(level) => {
                let _ = set_spotify_volume(level);
            }
            SmtcCommand::VolumeDelta(delta) => {
                let current = read_spotify_volume()
                    .map(|(v, _)| v as f32)
                    .unwrap_or(last_snapshot.volume as f32);
                let _ = set_spotify_volume((current + delta).clamp(0.0, 1.0));
            }
            SmtcCommand::ToggleMute => {
                let current_muted = read_spotify_volume()
                    .map(|(_, m)| m)
                    .unwrap_or(last_snapshot.is_muted);
                let _ = set_spotify_mute(!current_muted);
            }
        }
        true
    }

    fn snapshot_meaningfully_changed(a: &SmtcSnapshot, b: &SmtcSnapshot) -> bool {
        a.connected != b.connected
            || a.title != b.title
            || a.artist != b.artist
            || a.album != b.album
            || a.is_playing != b.is_playing
            || a.shuffle != b.shuffle
            || a.repeat_mode != b.repeat_mode
            || a.is_muted != b.is_muted
            || (a.volume - b.volume).abs() > 0.005
            || a.duration_ms != b.duration_ms
            || (a.position_ms - b.position_ms).abs() >= 250
            || a.thumbnail_key != b.thumbnail_key
    }

    struct ComScope(bool);

    impl ComScope {
        fn enter() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            Self(hr.is_ok())
        }
    }

    impl Drop for ComScope {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    fn with_spotify_audio_volumes<F>(mut f: F) -> bool
    where
        F: FnMut(&ISimpleAudioVolume),
    {
        let pids: HashSet<u32> = find_spotify_pids().into_iter().collect();
        if pids.is_empty() {
            return false;
        }

        let _com = ComScope::enter();
        unsafe {
            let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return false;
            };
            let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
                return false;
            };
            let Ok(manager): windows::core::Result<IAudioSessionManager2> =
                device.Activate(CLSCTX_ALL, None)
            else {
                return false;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else {
                return false;
            };
            let Ok(count) = sessions.GetCount() else {
                return false;
            };

            let mut matched_any = false;
            for idx in 0..count {
                let Ok(ctrl) = sessions.GetSession(idx) else {
                    continue;
                };
                let Ok(ctrl2): windows::core::Result<IAudioSessionControl2> = ctrl.cast() else {
                    continue;
                };
                let Ok(pid) = ctrl2.GetProcessId() else {
                    continue;
                };
                if pids.contains(&pid) {
                    if let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>() {
                        f(&vol);
                        matched_any = true;
                    }
                }
            }
            matched_any
        }
    }

    pub fn read_spotify_volume() -> Option<(f64, bool)> {
        let mut result = None;
        with_spotify_audio_volumes(|vol| {
            if result.is_none() {
                unsafe {
                    if let (Ok(level), Ok(muted)) = (vol.GetMasterVolume(), vol.GetMute()) {
                        result = Some(((level as f64).clamp(0.0, 1.0), muted.as_bool()));
                    }
                }
            }
        });
        result
    }

    pub fn set_spotify_volume(level: f32) -> bool {
        let clamped = level.clamp(0.0, 1.0);
        with_spotify_audio_volumes(|vol| unsafe {
            let _ = vol.SetMasterVolume(clamped, std::ptr::null());
            if clamped > 0.001 {
                let _ = vol.SetMute(false, std::ptr::null());
            }
        })
    }

    pub fn set_spotify_mute(muted: bool) -> bool {
        with_spotify_audio_volumes(|vol| unsafe {
            let _ = vol.SetMute(muted, std::ptr::null());
        })
    }
}
