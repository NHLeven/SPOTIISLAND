//! Background application controller driving the Tokio runtime, dual-source sync
//! (`SpicetifyBridgeServer` + Windows `SmtcBridge`/WASAPI via `SyncArbiter`),
//! silent `spicetify_supervisor` healing, LRCLIB fallback lyrics, Vietnamese live
//! translation, album artwork decoding, and WASAPI loopback audio capture.

#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc as std_mpsc, Arc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use spotiisland_core::lyrics::{LrclibClient, LyricTranslatorClient};
use spotiisland_core::models::{AppSettings, LyricsPayload, PlayerState, SyncSource};
use spotiisland_core::protocol::BridgeCommand;
use spotiisland_core::server::{BridgeEvent, SpicetifyBridgeServer};
use spotiisland_core::sync_arbiter::{ArbiterAction, ArbiterPolicy, SyncArbiter};
use tokio::sync::mpsc as tokio_mpsc;
use tokio::task::JoinHandle;

use crate::native::audio_capture::AudioCapture;
use crate::native::process_watcher::{
    find_spotify_pids, ShutdownEvent, SHUTDOWN_EVENT_NAME,
};
use crate::native::smtc_bridge::{read_spotify_wasapi_volume, SmtcBridge};
use crate::native::spicetify_supervisor::{
    ensure_bridge_installed_async, is_spicetify_installed, repair_bridge_async,
    SpicetifyRepairResult,
};
use crate::ui::state::AlbumArtImage;

/// Commands sent from the Win32 UI thread to the background controller.
#[derive(Debug)]
pub enum AppCommand {
    PlayPause,
    Next,
    Previous,
    Seek(i64),
    SetVolume { volume: f64, force_immediate: bool },
    VolumeDelta(f64),
    ToggleMute,
    ToggleLike,
    ToggleShuffle,
    CycleRepeat,
    SetTranslationEnabled(bool),
    UpdateSettings(AppSettings),
    ManualRepairSpicetify,
    SetActiveLineHint(usize),
    Shutdown,
}

/// Updates pushed from the background controller to the Win32 UI thread.
#[derive(Debug)]
pub enum UiUpdate {
    PlayerStateChanged(PlayerState),
    LyricsChanged {
        track_id: String,
        payload: LyricsPayload,
    },
    LyricsStatusText(String),
    TranslationsReady {
        track_id: String,
        updates: Vec<(usize, String)>,
    },
    AlbumArtReady {
        track_id: String,
        image: Option<AlbumArtImage>,
    },
    ManualRepairResult(SpicetifyRepairResult),
    AutoCloseRequested,
    ExternalShutdownRequested,
}

enum InternalMsg {
    LrclibDone {
        track_id: String,
        payload: LyricsPayload,
    },
    ArtDecoded {
        track_id: String,
        cache_key: String,
        image: Option<AlbumArtImage>,
    },
    ManualRepairDone(SpicetifyRepairResult),
    AutoRepairDone(SpicetifyRepairResult),
}

/// Owns the Tokio runtime, audio loopback capture, and bidirectional UI channels.
pub struct AppController {
    runtime: Option<tokio::runtime::Runtime>,
    cmd_tx: tokio_mpsc::UnboundedSender<AppCommand>,
    ui_rx: std_mpsc::Receiver<UiUpdate>,
    audio: Arc<AudioCapture>,
    active_line_hint: Arc<AtomicUsize>,
    main_task: Option<JoinHandle<()>>,
}

impl AppController {
    pub fn start(settings: AppSettings, auto_launched: bool) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("spotiisland-rt")
            .enable_all()
            .build()
            .expect("failed to build tokio runtime");

        let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel();
        let (ui_tx, ui_rx) = std_mpsc::channel();
        let audio = Arc::new(AudioCapture::new());
        audio.set_active(true);
        let active_line_hint = Arc::new(AtomicUsize::new(0));
        let hint_clone = Arc::clone(&active_line_hint);

        let main_task = runtime.spawn(async move {
            run_controller_loop(settings, auto_launched, cmd_rx, ui_tx, hint_clone).await;
        });

        Self {
            runtime: Some(runtime),
            cmd_tx,
            ui_rx,
            audio,
            active_line_hint,
            main_task: Some(main_task),
        }
    }

    pub fn send(&self, cmd: AppCommand) {
        if let AppCommand::SetActiveLineHint(idx) = cmd {
            self.active_line_hint.store(idx, Ordering::Relaxed);
            return;
        }
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn drain_updates(&self) -> Vec<UiUpdate> {
        let mut out = Vec::new();
        while let Ok(msg) = self.ui_rx.try_recv() {
            out.push(msg);
        }
        out
    }

    pub fn audio(&self) -> &Arc<AudioCapture> {
        &self.audio
    }

    pub fn shutdown(&mut self) {
        self.audio.set_active(false);
        let _ = self.cmd_tx.send(AppCommand::Shutdown);
        if let (Some(rt), Some(handle)) = (self.runtime.as_ref(), self.main_task.take()) {
            let _ = rt.block_on(async {
                let _ = tokio::time::timeout(Duration::from_millis(800), handle).await;
            });
        }
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_timeout(Duration::from_millis(400));
        }
    }
}

impl Drop for AppController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct LoopState {
    current_state: PlayerState,
    current_lyrics: LyricsPayload,
    last_published_track_id: String,
    last_published_art_key: String,
    art_cache: HashMap<String, AlbumArtImage>,

    optimistic_seek_target_ms: i64,
    optimistic_seek_set_at_ms: i64,
    optimistic_seek_until_ms: i64,
    optimistic_vol_value: f64,
    optimistic_vol_until_ms: i64,
    last_vol_sent_ms: i64,

    lrclib_task: Option<JoinHandle<()>>,
    translate_task: Option<JoinHandle<()>>,
    art_task: Option<JoinHandle<()>>,
    auto_repair_task: Option<JoinHandle<()>>,

    lrclib: LrclibClient,
    art_http: reqwest::Client,
    ui_tx: std_mpsc::Sender<UiUpdate>,
    internal_tx: tokio_mpsc::UnboundedSender<InternalMsg>,
}

impl LoopState {
    fn publish_state(&mut self, new_state: PlayerState, now: i64) {
        let mut effective = new_state;

        // Apply optimistic seek smoothing
        if now < self.optimistic_seek_until_ms
            && effective.track_id == self.last_published_track_id
        {
            let expected = self.optimistic_seek_target_ms
                + if effective.is_playing {
                    (now - self.optimistic_seek_set_at_ms).max(0)
                } else {
                    0
                };
            if (effective.position_ms - expected).abs() <= 1500 {
                self.optimistic_seek_until_ms = 0;
            } else {
                effective.position_ms = expected;
                effective.timestamp_ms = now;
            }
        }

        // Apply optimistic volume smoothing
        if now < self.optimistic_vol_until_ms {
            effective.volume = self.optimistic_vol_value;
        }

        let track_changed = effective.track_id != self.last_published_track_id;
        let art_key = if !effective.art_url.is_empty() {
            effective.art_url.clone()
        } else if let Some(ref bytes) = effective.art_bytes {
            format!("bytes:{}:{}", effective.track_id, bytes.len())
        } else {
            String::new()
        };
        let art_changed = art_key != self.last_published_art_key;

        if track_changed {
            self.last_published_track_id = effective.track_id.clone();
            if let Some(t) = self.lrclib_task.take() {
                t.abort();
            }
            if let Some(t) = self.translate_task.take() {
                t.abort();
            }
            self.current_lyrics = LyricsPayload::empty(effective.track_id.clone(), "");
            let _ = self.ui_tx.send(UiUpdate::LyricsChanged {
                track_id: effective.track_id.clone(),
                payload: self.current_lyrics.clone(),
            });

            if effective.has_track() {
                let _ = self.ui_tx.send(UiUpdate::LyricsStatusText(
                    "Đang tải lời bài hát...".to_string(),
                ));

                // Immediate fallback (150ms) on SMTC; 1600ms grace window on Spicetify
                let delay_ms = if effective.source == SyncSource::Smtc {
                    150
                } else {
                    1600
                };
                let lrclib_c = self.lrclib.clone();
                let itx = self.internal_tx.clone();
                let tid = effective.track_id.clone();
                let title = effective.title.clone();
                let artist = effective.artist.clone();
                let album = if effective.album.is_empty() {
                    None
                } else {
                    Some(effective.album.clone())
                };
                let dur = effective.duration_ms;

                self.lrclib_task = Some(tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    let payload = lrclib_c
                        .get_lyrics(&tid, &title, &artist, album.as_deref(), dur)
                        .await;
                    let _ = itx.send(InternalMsg::LrclibDone {
                        track_id: tid,
                        payload,
                    });
                }));
            } else {
                let msg = if effective.connected {
                    "Chọn bài hát trong Spotify để phát"
                } else {
                    "Đang chờ Spotify..."
                };
                let _ = self.ui_tx.send(UiUpdate::LyricsStatusText(msg.to_string()));
            }
        }

        if track_changed || art_changed {
            self.last_published_art_key = art_key.clone();
            if let Some(t) = self.art_task.take() {
                t.abort();
            }
            if art_key.is_empty() {
                let _ = self.ui_tx.send(UiUpdate::AlbumArtReady {
                    track_id: effective.track_id.clone(),
                    image: None,
                });
            } else if let Some(cached) = self.art_cache.get(&art_key) {
                let _ = self.ui_tx.send(UiUpdate::AlbumArtReady {
                    track_id: effective.track_id.clone(),
                    image: Some(cached.clone()),
                });
            } else {
                let http = self.art_http.clone();
                let itx = self.internal_tx.clone();
                let tid = effective.track_id.clone();
                let url = effective.art_url.clone();
                let raw_bytes = effective.art_bytes.clone();
                let key = art_key;

                self.art_task = Some(tokio::spawn(async move {
                    let bytes = if let Some(b) = raw_bytes {
                        Some(b)
                    } else if !url.is_empty() {
                        match http.get(&url).send().await {
                            Ok(resp) if resp.status().is_success() => {
                                resp.bytes().await.ok().map(|b| b.to_vec())
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };

                    let decoded = match bytes {
                        Some(data) => tokio::task::spawn_blocking(move || decode_album_art(&data))
                            .await
                            .ok()
                            .flatten(),
                        None => None,
                    };

                    let _ = itx.send(InternalMsg::ArtDecoded {
                        track_id: tid,
                        cache_key: key,
                        image: decoded,
                    });
                }));
            }
        }

        self.current_state = effective.clone();
        let _ = self.ui_tx.send(UiUpdate::PlayerStateChanged(effective));
    }

    fn abort_all(&mut self) {
        if let Some(t) = self.lrclib_task.take() {
            t.abort();
        }
        if let Some(t) = self.translate_task.take() {
            t.abort();
        }
        if let Some(t) = self.art_task.take() {
            t.abort();
        }
        if let Some(t) = self.auto_repair_task.take() {
            t.abort();
        }
    }
}

async fn run_controller_loop(
    mut settings: AppSettings,
    auto_launched: bool,
    mut cmd_rx: tokio_mpsc::UnboundedReceiver<AppCommand>,
    ui_tx: std_mpsc::Sender<UiUpdate>,
    active_line_hint: Arc<AtomicUsize>,
) {
    let port = if settings.port > 0 {
        settings.port
    } else {
        spotiisland_core::models::DEFAULT_BRIDGE_PORT
    };

    let server = SpicetifyBridgeServer::new(port);
    let _ = server.start().await;
    let mut bridge_rx = server.subscribe();

    let mut smtc = SmtcBridge::start();
    let mut smtc_rx = smtc.subscribe();

    let lrclib = LrclibClient::new();
    let translator = LyricTranslatorClient::new();
    let art_http = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .build()
        .unwrap_or_default();

    let shutdown_event = ShutdownEvent::create_or_open(SHUTDOWN_EVENT_NAME);

    let mut arbiter = SyncArbiter::new(ArbiterPolicy {
        auto_follow_spotify: settings.auto_follow_spotify,
        auto_repair_spicetify: settings.auto_repair_spicetify,
        auto_launched,
        ..ArbiterPolicy::default()
    });

    // Seed initial process + SMTC + WASAPI state immediately
    {
        let now = utc_now_ms();
        let pids = find_spotify_pids();
        arbiter.on_spotify_process(!pids.is_empty(), pids.first().copied(), now);
        if let Some(smtc_state) = smtc.current_snapshot().to_player_state() {
            arbiter.on_smtc_state(Some(smtc_state), now);
        }
        if let Some((vol, muted)) = read_spotify_wasapi_volume() {
            arbiter.on_wasapi_volume(vol, muted);
        }
    }

    let (internal_tx, mut internal_rx) = tokio_mpsc::unbounded_channel::<InternalMsg>();

    let initial_state = arbiter.current_state();
    let mut st = LoopState {
        current_state: initial_state.clone(),
        current_lyrics: LyricsPayload::empty("", ""),
        last_published_track_id: String::new(),
        last_published_art_key: String::new(),
        art_cache: HashMap::new(),
        optimistic_seek_target_ms: 0,
        optimistic_seek_set_at_ms: 0,
        optimistic_seek_until_ms: 0,
        optimistic_vol_value: 1.0,
        optimistic_vol_until_ms: 0,
        last_vol_sent_ms: 0,
        lrclib_task: None,
        translate_task: None,
        art_task: None,
        auto_repair_task: None,
        lrclib,
        art_http,
        ui_tx: ui_tx.clone(),
        internal_tx: internal_tx.clone(),
    };

    // Publish initial state immediately (triggers SMTC lyrics/art if Spotify is already playing)
    st.publish_state(initial_state, utc_now_ms());

    let mut process_tick = tokio::time::interval(Duration::from_millis(1000));
    process_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            // 1. Spicetify WebSocket Bridge events
            bridge_res = bridge_rx.recv() => {
                match bridge_res {
                    Ok(BridgeEvent::ConnectionChanged(connected)) => {
                        let now = utc_now_ms();
                        arbiter.on_spicetify_connection(connected, now);
                        st.publish_state(arbiter.current_state(), now);
                        if connected {
                            let srv = server.clone();
                            tokio::spawn(async move {
                                tokio::time::sleep(Duration::from_millis(900)).await;
                                if srv.is_connected() {
                                    let _ = srv.send_command(&BridgeCommand::RequestState).await;
                                }
                            });
                        }
                    }
                    Ok(BridgeEvent::StateReceived(incoming)) => {
                        let now = utc_now_ms();
                        arbiter.on_spicetify_state(incoming, now);
                        st.publish_state(arbiter.current_state(), now);
                    }
                    Ok(BridgeEvent::LyricsReceived(payload)) => {
                        if payload.track_id == st.current_state.track_id {
                            if payload.has_lyrics() {
                                if let Some(t) = st.lrclib_task.take() {
                                    t.abort();
                                }
                                st.current_lyrics = payload.clone();
                                let _ = st.ui_tx.send(UiUpdate::LyricsChanged {
                                    track_id: payload.track_id.clone(),
                                    payload: payload.clone(),
                                });
                                if settings.translate_lyrics_vi {
                                    spawn_translation_task(
                                        &mut st.translate_task,
                                        &translator,
                                        &payload,
                                        &settings.translation_language,
                                        active_line_hint.load(Ordering::Relaxed),
                                        st.ui_tx.clone(),
                                    );
                                }
                            } else if !st.current_lyrics.has_lyrics() {
                                if let Some(t) = st.lrclib_task.take() {
                                    t.abort();
                                }
                                let lrclib_c = st.lrclib.clone();
                                let itx = st.internal_tx.clone();
                                let snap = st.current_state.clone();
                                st.lrclib_task = Some(tokio::spawn(async move {
                                    let album = if snap.album.is_empty() {
                                        None
                                    } else {
                                        Some(snap.album.as_str())
                                    };
                                    let payload = lrclib_c
                                        .get_lyrics(
                                            &snap.track_id,
                                            &snap.title,
                                            &snap.artist,
                                            album,
                                            snap.duration_ms,
                                        )
                                        .await;
                                    let _ = itx.send(InternalMsg::LrclibDone {
                                        track_id: snap.track_id,
                                        payload,
                                    });
                                }));
                            }
                        }
                    }
                    Ok(BridgeEvent::HelloReceived { .. }) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }

            // 2. Windows SMTC + WASAPI snapshot changes
            Ok(()) = smtc_rx.changed() => {
                let snap = smtc_rx.borrow_and_update().clone();
                let now = utc_now_ms();
                if snap.connected {
                    arbiter.on_wasapi_volume(snap.volume, snap.is_muted);
                }
                arbiter.on_smtc_state(snap.to_player_state(), now);
                st.publish_state(arbiter.current_state(), now);
            }

            // 3. Periodic 1s process watcher + SyncArbiter policy evaluation + ShutdownAll check
            _ = process_tick.tick() => {
                if let Some(ref ev) = shutdown_event {
                    if ev.is_signaled() {
                        let _ = st.ui_tx.send(UiUpdate::ExternalShutdownRequested);
                        break;
                    }
                }

                let now = utc_now_ms();
                let pids = find_spotify_pids();
                let running = !pids.is_empty();
                arbiter.on_spotify_process(running, pids.first().copied(), now);

                if running && arbiter.active_source() == SyncSource::Smtc {
                    if let Some((vol, muted)) = read_spotify_wasapi_volume() {
                        arbiter.on_wasapi_volume(vol, muted);
                    }
                }

                let tick = arbiter.tick(now);

                if tick.state != st.current_state {
                    st.publish_state(tick.state, now);
                }

                for action in tick.actions {
                    match action {
                        ArbiterAction::TriggerSpicetifyRepair { spotify_pid: _ } => {
                            let busy = st
                                .auto_repair_task
                                .as_ref()
                                .map(|h| !h.is_finished())
                                .unwrap_or(false);
                            if !busy && is_spicetify_installed() {
                                let itx = st.internal_tx.clone();
                                st.auto_repair_task = Some(tokio::spawn(async move {
                                    let res = ensure_bridge_installed_async().await;
                                    let _ = itx.send(InternalMsg::AutoRepairDone(res));
                                }));
                            }
                        }
                        ArbiterAction::AutoCloseUi => {
                            let _ = st.ui_tx.send(UiUpdate::AutoCloseRequested);
                        }
                    }
                }
            }

            // 4. Internal helper completions (LRCLIB, decoded album art, Spicetify repair)
            Some(msg) = internal_rx.recv() => {
                match msg {
                    InternalMsg::LrclibDone { track_id, payload } => {
                        if track_id == st.current_state.track_id && !st.current_lyrics.has_lyrics() {
                            if payload.has_lyrics() {
                                st.current_lyrics = payload.clone();
                                let _ = st.ui_tx.send(UiUpdate::LyricsChanged {
                                    track_id: track_id.clone(),
                                    payload: payload.clone(),
                                });
                                if settings.translate_lyrics_vi {
                                    spawn_translation_task(
                                        &mut st.translate_task,
                                        &translator,
                                        &payload,
                                        &settings.translation_language,
                                        active_line_hint.load(Ordering::Relaxed),
                                        st.ui_tx.clone(),
                                    );
                                }
                            } else {
                                let _ = st.ui_tx.send(UiUpdate::LyricsStatusText(
                                    "Bài hát này chưa có lời".to_string(),
                                ));
                            }
                        }
                    }
                    InternalMsg::ArtDecoded { track_id, cache_key, image } => {
                        if let Some(ref img) = image {
                            if st.art_cache.len() >= 24 {
                                st.art_cache.clear();
                            }
                            st.art_cache.insert(cache_key, img.clone());
                        }
                        if track_id == st.current_state.track_id {
                            let _ = st.ui_tx.send(UiUpdate::AlbumArtReady { track_id, image });
                        }
                    }
                    InternalMsg::ManualRepairDone(res) => {
                        let _ = st.ui_tx.send(UiUpdate::LyricsStatusText(res.message.clone()));
                        let _ = st.ui_tx.send(UiUpdate::ManualRepairResult(res));
                    }
                    InternalMsg::AutoRepairDone(res) => {
                        if !st.current_lyrics.has_lyrics() && !st.current_state.connected {
                            let _ = st.ui_tx.send(UiUpdate::LyricsStatusText(res.message));
                        }
                    }
                }
            }

            // 5. Commands from Win32 UI thread
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    AppCommand::Shutdown => break,
                    AppCommand::PlayPause => {
                        if server.is_connected() {
                            let _ = server.send_command(&BridgeCommand::PlayPause).await;
                        } else {
                            smtc.play_pause();
                        }
                    }
                    AppCommand::Next => {
                        if server.is_connected() {
                            let _ = server.send_command(&BridgeCommand::Next).await;
                        } else {
                            smtc.next();
                        }
                    }
                    AppCommand::Previous => {
                        if server.is_connected() {
                            let _ = server.send_command(&BridgeCommand::Previous).await;
                        } else {
                            smtc.previous();
                        }
                    }
                    AppCommand::Seek(pos_ms) => {
                        let clamped = pos_ms.clamp(0, st.current_state.duration_ms.max(1));
                        let now = utc_now_ms();
                        st.optimistic_seek_target_ms = clamped;
                        st.optimistic_seek_set_at_ms = now;
                        st.optimistic_seek_until_ms = now + 700;
                        st.current_state.position_ms = clamped;
                        st.current_state.timestamp_ms = now;
                        let _ = st.ui_tx.send(UiUpdate::PlayerStateChanged(st.current_state.clone()));

                        if server.is_connected() {
                            let _ = server
                                .send_command(&BridgeCommand::Seek {
                                    position_ms: clamped,
                                })
                                .await;
                        } else {
                            smtc.seek(clamped);
                        }
                    }
                    AppCommand::SetVolume { volume, force_immediate } => {
                        let clamped = volume.clamp(0.0, 1.0);
                        let now = utc_now_ms();
                        st.optimistic_vol_value = clamped;
                        st.optimistic_vol_until_ms = now + 550;
                        st.current_state.volume = clamped;
                        if clamped > 0.0 {
                            st.current_state.is_muted = false;
                        }

                        if force_immediate || (now - st.last_vol_sent_ms) >= 45 {
                            st.last_vol_sent_ms = now;
                            if server.is_connected() {
                                let _ = server
                                    .send_command(&BridgeCommand::SetVolume { volume: clamped })
                                    .await;
                            } else {
                                smtc.set_volume(clamped as f32);
                            }
                        }
                    }
                    AppCommand::VolumeDelta(delta) => {
                        let next = (st.current_state.volume + delta).clamp(0.0, 1.0);
                        let now = utc_now_ms();
                        st.optimistic_vol_value = next;
                        st.optimistic_vol_until_ms = now + 550;
                        st.current_state.volume = next;
                        if next > 0.0 {
                            st.current_state.is_muted = false;
                        }
                        let _ = st.ui_tx.send(UiUpdate::PlayerStateChanged(st.current_state.clone()));
                        if server.is_connected() {
                            let _ = server
                                .send_command(&BridgeCommand::SetVolume { volume: next })
                                .await;
                        } else {
                            smtc.set_volume(next as f32);
                        }
                    }
                    AppCommand::ToggleMute => {
                        if server.is_connected() {
                            let _ = server.send_command(&BridgeCommand::ToggleMute).await;
                        } else {
                            smtc.toggle_mute();
                        }
                    }
                    AppCommand::ToggleLike => {
                        if server.is_connected() {
                            let _ = server.send_command(&BridgeCommand::ToggleLike).await;
                        }
                    }
                    AppCommand::ToggleShuffle => {
                        if server.is_connected() {
                            let _ = server.send_command(&BridgeCommand::ToggleShuffle).await;
                        } else {
                            smtc.toggle_shuffle(st.current_state.is_shuffle);
                        }
                    }
                    AppCommand::CycleRepeat => {
                        if server.is_connected() {
                            let _ = server.send_command(&BridgeCommand::CycleRepeat).await;
                        } else {
                            smtc.cycle_repeat();
                        }
                    }
                    AppCommand::SetTranslationEnabled(enabled) => {
                        settings.translate_lyrics_vi = enabled;
                        if enabled && st.current_lyrics.has_lyrics() {
                            spawn_translation_task(
                                &mut st.translate_task,
                                &translator,
                                &st.current_lyrics,
                                &settings.translation_language,
                                active_line_hint.load(Ordering::Relaxed),
                                st.ui_tx.clone(),
                            );
                        } else if let Some(t) = st.translate_task.take() {
                            t.abort();
                        }
                    }
                    AppCommand::UpdateSettings(new_settings) => {
                        settings = new_settings;
                        let mut policy = arbiter.policy().clone();
                        policy.auto_follow_spotify = settings.auto_follow_spotify;
                        policy.auto_repair_spicetify = settings.auto_repair_spicetify;
                        arbiter.update_policy(policy);
                    }
                    AppCommand::ManualRepairSpicetify => {
                        let _ = st.ui_tx.send(UiUpdate::LyricsStatusText(
                            "Đang cài / kích hoạt Spicetify Bridge...".to_string(),
                        ));
                        let itx = st.internal_tx.clone();
                        tokio::spawn(async move {
                            let res = repair_bridge_async().await;
                            let _ = itx.send(InternalMsg::ManualRepairDone(res));
                        });
                    }
                    AppCommand::SetActiveLineHint(_) => {}
                }
            }
        }
    }

    st.abort_all();
    smtc.stop();
    server.stop().await;
}

fn spawn_translation_task(
    slot: &mut Option<JoinHandle<()>>,
    translator: &LyricTranslatorClient,
    payload: &LyricsPayload,
    lang: &str,
    active_line_hint: usize,
    ui_tx: std_mpsc::Sender<UiUpdate>,
) {
    if let Some(prev) = slot.take() {
        prev.abort();
    }
    if payload.lines.is_empty() {
        return;
    }

    let client = translator.clone();
    let track_id = payload.track_id.clone();
    let target_lang = if lang.trim().is_empty() {
        "vi".to_string()
    } else {
        lang.to_string()
    };
    let all_texts: Vec<String> = payload.lines.iter().map(|l| l.text.clone()).collect();
    let total = all_texts.len();

    *slot = Some(tokio::spawn(async move {
        let pivot = active_line_hint.saturating_sub(1).min(total);
        let prio_end = (pivot + 7).min(total);
        let priority_indices: Vec<usize> = (pivot..prio_end).collect();

        if !priority_indices.is_empty() {
            let texts: Vec<String> = priority_indices
                .iter()
                .map(|&i| all_texts[i].clone())
                .collect();
            let translated = client.translate_batch(&texts, &target_lang).await;
            let updates: Vec<(usize, String)> = priority_indices
                .iter()
                .zip(translated.into_iter())
                .filter_map(|(&idx, opt)| opt.map(|s| (idx, s)))
                .collect();
            if !updates.is_empty() {
                let _ = ui_tx.send(UiUpdate::TranslationsReady {
                    track_id: track_id.clone(),
                    updates,
                });
            }
        }

        let remaining_indices: Vec<usize> = (0..total)
            .filter(|i| *i < pivot || *i >= prio_end)
            .collect();
        if !remaining_indices.is_empty() {
            let texts: Vec<String> = remaining_indices
                .iter()
                .map(|&i| all_texts[i].clone())
                .collect();
            let translated = client.translate_batch(&texts, &target_lang).await;
            let updates: Vec<(usize, String)> = remaining_indices
                .iter()
                .zip(translated.into_iter())
                .filter_map(|(&idx, opt)| opt.map(|s| (idx, s)))
                .collect();
            if !updates.is_empty() {
                let _ = ui_tx.send(UiUpdate::TranslationsReady { track_id, updates });
            }
        }
    }));
}

fn decode_album_art(bytes: &[u8]) -> Option<AlbumArtImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let resized = img.resize_to_fill(128, 128, image::imageops::FilterType::Triangle);
    let rgba = resized.to_rgba8();
    Some(AlbumArtImage::from_rgba(
        rgba.width(),
        rgba.height(),
        rgba.as_raw(),
    ))
}

fn utc_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
