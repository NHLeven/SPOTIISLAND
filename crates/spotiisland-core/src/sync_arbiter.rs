use crate::models::{PlayerState, SyncSource};

/// Configuration knobs for [`SyncArbiter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArbiterPolicy {
    /// When `true`, automatically close the UI after Spotify exits for [`auto_close_grace_ms`].
    pub auto_follow_spotify: bool,
    /// When `true`, silently trigger Spicetify bridge repair if Spotify runs without a WebSocket
    /// connection for [`repair_delay_ms`].
    pub auto_repair_spicetify: bool,
    /// `true` when this UI process was spawned automatically by `--watch` (rather than launched
    /// manually by the user).
    pub auto_launched: bool,
    /// Delay after Spotify runs without a Spicetify WebSocket connection before triggering repair.
    pub repair_delay_ms: i64,
    /// Minimum cooldown between any two Spicetify auto-repair attempts.
    pub repair_cooldown_ms: i64,
    /// Grace period after Spotify disappears before emitting [`ArbiterAction::AutoCloseUi`].
    pub auto_close_grace_ms: i64,
}

impl Default for ArbiterPolicy {
    fn default() -> Self {
        Self {
            auto_follow_spotify: true,
            auto_repair_spicetify: true,
            auto_launched: false,
            repair_delay_ms: 7_000,
            repair_cooldown_ms: 60_000,
            auto_close_grace_ms: 5_000,
        }
    }
}

/// Side-effect actions recommended by [`SyncArbiter::tick`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArbiterAction {
    /// Spotify has been running without a Spicetify WebSocket bridge for long enough; run silent
    /// background bridge verification/repair once for `spotify_pid`.
    TriggerSpicetifyRepair { spotify_pid: u32 },
    /// Spotify has been closed past the grace period under `auto_follow_spotify`; exit the UI
    /// cleanly (leaving `--watch` alive to reopen when Spotify starts again).
    AutoCloseUi,
}

/// Result of a single [`SyncArbiter::tick`] evaluation.
#[derive(Debug, Clone, PartialEq)]
pub struct ArbiterTickOutput {
    pub state: PlayerState,
    pub source: SyncSource,
    pub actions: Vec<ArbiterAction>,
}

/// Pure, deterministic state machine that:
/// 1. Merges Spicetify WebSocket telemetry (primary, rich) with Windows SMTC + WASAPI fallback
///    (instant zero-config sync on Spotify start/restart) into a unified [`PlayerState`].
/// 2. Tracks Spotify process lifecycle to decide when to trigger silent Spicetify bridge repair
///    (max once per PID + cooldown) and when the UI should auto-exit after Spotify closes.
#[derive(Debug, Clone)]
pub struct SyncArbiter {
    policy: ArbiterPolicy,

    spicetify_connected: bool,
    spicetify_connected_at_ms: Option<i64>,
    spicetify_state: Option<PlayerState>,

    smtc_state: Option<PlayerState>,
    wasapi_volume: Option<(f64, bool)>,

    spotify_running: bool,
    spotify_pid: Option<u32>,
    ever_saw_spotify: bool,
    disconnected_since_ms: Option<i64>,
    spotify_absent_since_ms: Option<i64>,

    last_repaired_pid: Option<u32>,
    last_repair_attempt_ms: Option<i64>,
    auto_close_emitted: bool,
}

impl SyncArbiter {
    pub fn new(policy: ArbiterPolicy) -> Self {
        Self {
            policy,
            spicetify_connected: false,
            spicetify_connected_at_ms: None,
            spicetify_state: None,
            smtc_state: None,
            wasapi_volume: None,
            spotify_running: false,
            spotify_pid: None,
            ever_saw_spotify: false,
            disconnected_since_ms: None,
            spotify_absent_since_ms: None,
            last_repaired_pid: None,
            last_repair_attempt_ms: None,
            auto_close_emitted: false,
        }
    }

    pub fn policy(&self) -> &ArbiterPolicy {
        &self.policy
    }

    pub fn update_policy(&mut self, policy: ArbiterPolicy) {
        if !policy.auto_follow_spotify {
            self.auto_close_emitted = false;
        }
        self.policy = policy;
    }

    pub fn is_spotify_running(&self) -> bool {
        self.spotify_running
    }

    pub fn spotify_pid(&self) -> Option<u32> {
        self.spotify_pid
    }

    pub fn is_spicetify_connected(&self) -> bool {
        self.spicetify_connected
    }

    /// Updates Spicetify WebSocket connection status.
    pub fn on_spicetify_connection(&mut self, connected: bool, now_ms: i64) {
        self.spicetify_connected = connected;
        if connected {
            self.spicetify_connected_at_ms = Some(now_ms);
            self.disconnected_since_ms = None;
            // Spicetify talking to us implies Spotify is alive right now.
            self.ever_saw_spotify = true;
            self.spotify_absent_since_ms = None;
            self.auto_close_emitted = false;
        } else {
            self.spicetify_connected_at_ms = None;
            self.spicetify_state = None;
            if self.spotify_running && self.disconnected_since_ms.is_none() {
                self.disconnected_since_ms = Some(now_ms);
            }
        }
    }

    /// Records a fresh state frame received from the Spicetify WebSocket bridge.
    pub fn on_spicetify_state(&mut self, mut state: PlayerState, now_ms: i64) {
        state.connected = true;
        state.source = SyncSource::Spicetify;
        if state.timestamp_ms <= 0 {
            state.timestamp_ms = now_ms;
        }
        self.spicetify_connected = true;
        self.spicetify_connected_at_ms.get_or_insert(now_ms);
        self.disconnected_since_ms = None;
        self.ever_saw_spotify = true;
        self.spotify_absent_since_ms = None;
        self.auto_close_emitted = false;
        self.spicetify_state = Some(state);
    }

    /// Records a Windows SMTC snapshot for Spotify (`None` when no Spotify SMTC session exists).
    pub fn on_smtc_state(&mut self, state: Option<PlayerState>, now_ms: i64) {
        match state {
            Some(mut s) => {
                s.connected = true;
                s.source = SyncSource::Smtc;
                if s.timestamp_ms <= 0 {
                    s.timestamp_ms = now_ms;
                }
                self.smtc_state = Some(s);
            }
            None => {
                self.smtc_state = None;
            }
        }
    }

    /// Updates the Spotify per-process volume/mute state read via WASAPI (used when SMTC is active).
    pub fn on_wasapi_volume(&mut self, volume: f64, is_muted: bool) {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.wasapi_volume = Some((clamped, is_muted));
    }

    /// Updates Spotify OS process status from the process watcher.
    pub fn on_spotify_process(&mut self, running: bool, primary_pid: Option<u32>, now_ms: i64) {
        let prev_pid = self.spotify_pid;
        self.spotify_running = running;
        self.spotify_pid = if running { primary_pid } else { None };

        if running {
            self.ever_saw_spotify = true;
            self.spotify_absent_since_ms = None;
            self.auto_close_emitted = false;

            if !self.spicetify_connected {
                // Reset disconnected timer if Spotify restarted with a brand-new PID so the new
                // process gets a fair startup window before triggering bridge repair.
                if prev_pid != self.spotify_pid {
                    self.disconnected_since_ms = Some(now_ms);
                } else {
                    self.disconnected_since_ms.get_or_insert(now_ms);
                }
            } else {
                self.disconnected_since_ms = None;
            }
        } else {
            self.disconnected_since_ms = None;
            self.spotify_absent_since_ms.get_or_insert(now_ms);
            if !self.spicetify_connected {
                self.spicetify_state = None;
                self.smtc_state = None;
                self.wasapi_volume = None;
            }
        }
    }

    /// Returns the currently active telemetry source.
    pub fn active_source(&self) -> SyncSource {
        if self.spicetify_connected && self.spicetify_state.is_some() {
            return SyncSource::Spicetify;
        }
        if self.smtc_state.is_some() {
            return SyncSource::Smtc;
        }
        if self.spicetify_connected {
            return SyncSource::Spicetify;
        }
        SyncSource::None
    }

    /// Computes the merged [`PlayerState`] from active sources.
    pub fn current_state(&self) -> PlayerState {
        // 1. Primary: Spicetify WebSocket once it has delivered state.
        if self.spicetify_connected {
            if let Some(sp) = &self.spicetify_state {
                let mut merged = sp.clone();
                merged.connected = true;
                merged.source = SyncSource::Spicetify;
                // If Spicetify has no HTTP art URL yet, borrow SMTC thumbnail bytes for same track.
                if merged.art_url.is_empty() && merged.art_bytes.is_none() {
                    if let Some(smtc) = &self.smtc_state {
                        if !smtc.title.is_empty()
                            && smtc.title.eq_ignore_ascii_case(&merged.title)
                            && smtc.art_bytes.is_some()
                        {
                            merged.art_bytes = smtc.art_bytes.clone();
                        }
                    }
                }
                return merged;
            }
        }

        // 2. Instant zero-config fallback: Windows SMTC (+ WASAPI Spotify volume).
        if let Some(smtc) = &self.smtc_state {
            let mut merged = smtc.clone();
            merged.connected = true;
            merged.source = SyncSource::Smtc;
            if let Some((vol, muted)) = self.wasapi_volume {
                merged.volume = vol;
                merged.is_muted = muted;
            }
            return merged;
        }

        // 3. Spicetify connected, awaiting its first state packet.
        if self.spicetify_connected {
            let mut connected_empty = PlayerState::disconnected();
            connected_empty.connected = true;
            connected_empty.source = SyncSource::Spicetify;
            return connected_empty;
        }

        PlayerState::disconnected()
    }

    /// Evaluates time-based policies (Spicetify auto-repair & UI auto-close) at `now_ms`.
    pub fn tick(&mut self, now_ms: i64) -> ArbiterTickOutput {
        let mut actions = Vec::new();

        // A. Silent Spicetify auto-repair when Spotify is running without a WebSocket bridge.
        if self.policy.auto_repair_spicetify && self.spotify_running && !self.spicetify_connected {
            if let Some(pid) = self.spotify_pid {
                let since = *self.disconnected_since_ms.get_or_insert(now_ms);
                let disconnected_ms = (now_ms - since).max(0);
                let already_repaired_this_pid = self.last_repaired_pid == Some(pid);
                let cooldown_ok = self
                    .last_repair_attempt_ms
                    .map(|last| (now_ms - last) >= self.policy.repair_cooldown_ms)
                    .unwrap_or(true);

                if disconnected_ms >= self.policy.repair_delay_ms
                    && !already_repaired_this_pid
                    && cooldown_ok
                {
                    self.last_repaired_pid = Some(pid);
                    self.last_repair_attempt_ms = Some(now_ms);
                    actions.push(ArbiterAction::TriggerSpicetifyRepair { spotify_pid: pid });
                }
            }
        }

        // B. Auto-close UI after Spotify exits past the grace period.
        if self.policy.auto_follow_spotify
            && !self.spotify_running
            && !self.spicetify_connected
            && !self.auto_close_emitted
            && (self.ever_saw_spotify || self.policy.auto_launched)
        {
            let absent_since = *self.spotify_absent_since_ms.get_or_insert(now_ms);
            let absent_ms = (now_ms - absent_since).max(0);
            if absent_ms >= self.policy.auto_close_grace_ms {
                self.auto_close_emitted = true;
                actions.push(ArbiterAction::AutoCloseUi);
            }
        }

        let state = self.current_state();
        let source = state.source;
        ArbiterTickOutput {
            state,
            source,
            actions,
        }
    }

    /// Returns milliseconds elapsed while Spotify has been running without Spicetify WebSocket.
    pub fn disconnected_duration_ms(&self, now_ms: i64) -> i64 {
        match self.disconnected_since_ms {
            Some(since) if self.spotify_running && !self.spicetify_connected => {
                (now_ms - since).max(0)
            }
            _ => 0,
        }
    }
}
