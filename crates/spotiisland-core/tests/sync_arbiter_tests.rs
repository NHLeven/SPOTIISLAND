use spotiisland_core::models::{PlayerState, SyncSource};
use spotiisland_core::sync_arbiter::{ArbiterAction, ArbiterPolicy, SyncArbiter};

fn make_smtc_state(title: &str, artist: &str, art_bytes: Option<Vec<u8>>) -> PlayerState {
    PlayerState {
        connected: true,
        source: SyncSource::Smtc,
        track_id: String::new(),
        title: title.to_string(),
        artist: artist.to_string(),
        album: "Album".to_string(),
        art_url: String::new(),
        art_bytes,
        is_playing: true,
        position_ms: 15_000,
        duration_ms: 200_000,
        volume: 1.0,
        is_muted: false,
        is_liked: false,
        is_shuffle: false,
        repeat_mode: 0,
        timestamp_ms: 1_000,
    }
}

fn make_spicetify_state(track_id: &str, title: &str, art_url: &str, is_liked: bool) -> PlayerState {
    PlayerState {
        connected: true,
        source: SyncSource::Spicetify,
        track_id: track_id.to_string(),
        title: title.to_string(),
        artist: "Sơn Tùng M-TP".to_string(),
        album: "Single".to_string(),
        art_url: art_url.to_string(),
        art_bytes: None,
        is_playing: true,
        position_ms: 15_500,
        duration_ms: 200_000,
        volume: 0.65,
        is_muted: false,
        is_liked,
        is_shuffle: true,
        repeat_mode: 1,
        timestamp_ms: 2_000,
    }
}

#[test]
fn dual_source_merge_uses_smtc_instantly_then_upgrades_to_spicetify() {
    let mut arbiter = SyncArbiter::new(ArbiterPolicy::default());
    arbiter.on_spotify_process(true, Some(1001), 1_000);

    // SMTC arrives immediately on Spotify launch before Spicetify WebSocket connects.
    arbiter.on_smtc_state(Some(make_smtc_state("Nơi Này Có Anh", "Sơn Tùng M-TP", Some(vec![1, 2, 3]))), 1_200);
    arbiter.on_wasapi_volume(0.42, false);

    let out1 = arbiter.tick(1_500);
    assert_eq!(out1.source, SyncSource::Smtc);
    assert!(out1.state.connected);
    assert_eq!(out1.state.title, "Nơi Này Có Anh");
    assert!((out1.state.volume - 0.42).abs() < 1e-6);
    assert_eq!(out1.state.art_bytes.as_deref(), Some(&[1, 2, 3][..]));

    // Spicetify connects: until its first state arrives, SMTC keeps UI smoothly populated.
    arbiter.on_spicetify_connection(true, 1_800);
    assert_eq!(arbiter.current_state().title, "Nơi Này Có Anh");

    // Spicetify pushes rich state: becomes primary authoritative source.
    arbiter.on_spicetify_state(
        make_spicetify_state("trk_1", "Nơi Này Có Anh", "https://i.scdn.co/image/abc", true),
        2_000,
    );
    let out2 = arbiter.tick(2_100);
    assert_eq!(out2.source, SyncSource::Spicetify);
    assert_eq!(out2.state.track_id, "trk_1");
    assert!(out2.state.is_liked);
    assert!((out2.state.volume - 0.65).abs() < 1e-6);
    assert!(out2.actions.is_empty());
}

#[test]
fn spicetify_borrows_smtc_art_bytes_when_art_url_missing() {
    let mut arbiter = SyncArbiter::new(ArbiterPolicy::default());
    arbiter.on_spotify_process(true, Some(2000), 1_000);
    arbiter.on_smtc_state(Some(make_smtc_state("Local Track", "Artist", Some(vec![9, 8, 7]))), 1_100);
    arbiter.on_spicetify_state(make_spicetify_state("local_1", "Local Track", "", false), 1_200);

    let merged = arbiter.current_state();
    assert_eq!(merged.source, SyncSource::Spicetify);
    assert_eq!(merged.art_bytes.as_deref(), Some(&[9, 8, 7][..]));
}

#[test]
fn spotify_restart_reconnect_falls_back_to_smtc_then_recovers_spicetify() {
    let mut arbiter = SyncArbiter::new(ArbiterPolicy::default());
    arbiter.on_spotify_process(true, Some(3001), 0);
    arbiter.on_spicetify_state(make_spicetify_state("t1", "Song 1", "https://img/1", false), 500);
    assert_eq!(arbiter.active_source(), SyncSource::Spicetify);

    // Spotify restarts: WebSocket drops, process momentarily disappears for 2s (< 5s grace).
    arbiter.on_spicetify_connection(false, 5_000);
    arbiter.on_spotify_process(false, None, 5_100);
    let during_restart = arbiter.tick(7_000);
    assert!(!during_restart.state.connected);
    assert!(during_restart.actions.is_empty(), "must survive brief restart inside grace period");

    // Spotify comes back with a new PID; SMTC syncs immediately, then Spicetify reconnects.
    arbiter.on_spotify_process(true, Some(4002), 7_500);
    arbiter.on_smtc_state(Some(make_smtc_state("Song 2", "Artist", None)), 7_800);
    let smtc_out = arbiter.tick(8_000);
    assert_eq!(smtc_out.source, SyncSource::Smtc);
    assert_eq!(smtc_out.state.title, "Song 2");

    arbiter.on_spicetify_state(make_spicetify_state("t2", "Song 2", "https://img/2", true), 9_000);
    let sp_out = arbiter.tick(9_100);
    assert_eq!(sp_out.source, SyncSource::Spicetify);
    assert_eq!(sp_out.state.track_id, "t2");
}

#[test]
fn auto_repair_triggers_after_delay_once_per_pid_and_respects_cooldown() {
    let mut arbiter = SyncArbiter::new(ArbiterPolicy {
        auto_repair_spicetify: true,
        repair_delay_ms: 7_000,
        repair_cooldown_ms: 60_000,
        ..ArbiterPolicy::default()
    });

    arbiter.on_spotify_process(true, Some(5001), 10_000);
    // At 16_999ms (6.999s): not yet
    assert!(arbiter.tick(16_999).actions.is_empty());

    // At 17_000ms (7.0s): triggers once for PID 5001
    let trigger1 = arbiter.tick(17_000);
    assert_eq!(
        trigger1.actions,
        vec![ArbiterAction::TriggerSpicetifyRepair { spotify_pid: 5001 }]
    );

    // Same PID never re-triggers even way past cooldown
    assert!(arbiter.tick(200_000).actions.is_empty());

    // New PID 5002 within cooldown (say at 30_000ms on a fresh arbiter) is blocked until cooldown elapses
    let mut arbiter2 = SyncArbiter::new(ArbiterPolicy {
        auto_repair_spicetify: true,
        repair_delay_ms: 7_000,
        repair_cooldown_ms: 60_000,
        ..ArbiterPolicy::default()
    });
    arbiter2.on_spotify_process(true, Some(6001), 0);
    assert_eq!(
        arbiter2.tick(7_000).actions,
        vec![ArbiterAction::TriggerSpicetifyRepair { spotify_pid: 6001 }]
    );

    // Spotify restarted with new PID 6002 at 10_000ms; 7s later (17_000ms) cooldown hasn't passed yet
    arbiter2.on_spotify_process(true, Some(6002), 10_000);
    assert!(arbiter2.tick(17_500).actions.is_empty());

    // Once cooldown (7_000 + 60_000 = 67_000ms) passes, repair triggers for PID 6002
    assert_eq!(
        arbiter2.tick(67_000).actions,
        vec![ArbiterAction::TriggerSpicetifyRepair { spotify_pid: 6002 }]
    );
}

#[test]
fn auto_repair_does_not_trigger_when_disabled_or_connected() {
    let mut disabled = SyncArbiter::new(ArbiterPolicy {
        auto_repair_spicetify: false,
        ..ArbiterPolicy::default()
    });
    disabled.on_spotify_process(true, Some(7001), 0);
    assert!(disabled.tick(30_000).actions.is_empty());

    let mut connected = SyncArbiter::new(ArbiterPolicy::default());
    connected.on_spotify_process(true, Some(7002), 0);
    connected.on_spicetify_connection(true, 3_000);
    assert!(connected.tick(30_000).actions.is_empty());
    assert_eq!(connected.disconnected_duration_ms(30_000), 0);
}

#[test]
fn auto_close_triggers_after_grace_period_when_spotify_closes() {
    let mut arbiter = SyncArbiter::new(ArbiterPolicy {
        auto_follow_spotify: true,
        auto_close_grace_ms: 5_000,
        ..ArbiterPolicy::default()
    });

    // Spotify runs, then exits at t = 10_000
    arbiter.on_spotify_process(true, Some(8001), 0);
    arbiter.on_spotify_process(false, None, 10_000);

    // Inside grace period: stays open
    assert!(arbiter.tick(14_999).actions.is_empty());

    // At 5_000ms absent: emits AutoCloseUi exactly once
    assert_eq!(arbiter.tick(15_000).actions, vec![ArbiterAction::AutoCloseUi]);
    assert!(arbiter.tick(20_000).actions.is_empty());
}

#[test]
fn auto_close_respects_manual_launch_vs_auto_launched_and_setting_toggle() {
    // Manual launch while Spotify has never run yet: do NOT vanish on the user!
    let mut manual = SyncArbiter::new(ArbiterPolicy {
        auto_follow_spotify: true,
        auto_launched: false,
        auto_close_grace_ms: 5_000,
        ..ArbiterPolicy::default()
    });
    manual.on_spotify_process(false, None, 0);
    assert!(manual.tick(60_000).actions.is_empty());

    // Auto-launched by --watch when Spotify exits before UI sees it: DO auto-close after 5s!
    let mut auto = SyncArbiter::new(ArbiterPolicy {
        auto_follow_spotify: true,
        auto_launched: true,
        auto_close_grace_ms: 5_000,
        ..ArbiterPolicy::default()
    });
    auto.on_spotify_process(false, None, 0);
    assert!(auto.tick(4_999).actions.is_empty());
    assert_eq!(auto.tick(5_000).actions, vec![ArbiterAction::AutoCloseUi]);

    // When auto_follow_spotify is disabled, never auto-close even after Spotify closes
    let mut unfollow = SyncArbiter::new(ArbiterPolicy {
        auto_follow_spotify: false,
        auto_launched: true,
        auto_close_grace_ms: 5_000,
        ..ArbiterPolicy::default()
    });
    unfollow.on_spotify_process(true, Some(9001), 0);
    unfollow.on_spotify_process(false, None, 1_000);
    assert!(unfollow.tick(60_000).actions.is_empty());
}
