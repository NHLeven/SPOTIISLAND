use spotiisland_core::lyrics::LrclibClient;
use spotiisland_core::models::{AppSettings, SyncSource, DEFAULT_BRIDGE_PORT};
use spotiisland_core::protocol::{
    parse_incoming, serialize_command, serialize_ping, BridgeCommand, IncomingMessage,
};

#[test]
fn parse_incoming_parses_state_message_correctly() {
    let json = r#"
        {
          "type": "state",
          "trackId": "abc123",
          "title": "Nơi Này Có Anh",
          "artist": "Sơn Tùng M-TP",
          "album": "Single",
          "artUrl": "https://i.scdn.co/image/xyz",
          "isPlaying": true,
          "positionMs": 42000,
          "durationMs": 260000,
          "volume": 0.72,
          "isMuted": false,
          "isLiked": true,
          "isShuffle": false,
          "repeatMode": 1,
          "timestampMs": 1700000000000
        }
    "#;

    let parsed = parse_incoming(json).expect("should parse state message");
    let IncomingMessage::State(state_msg) = parsed else {
        panic!("expected State message");
    };

    let player_state = state_msg.to_player_state(0);
    assert!(player_state.connected);
    assert_eq!(player_state.source, SyncSource::Spicetify);
    assert_eq!(player_state.track_id, "abc123");
    assert_eq!(player_state.title, "Nơi Này Có Anh");
    assert!((player_state.volume - 0.72).abs() < 1e-3);
    assert!(player_state.is_liked);
    assert_eq!(player_state.repeat_mode, 1);
}

#[test]
fn parse_incoming_handles_hello_lyrics_flexible_words_and_ping() {
    let hello = parse_incoming(r#"{"type":"hello","client":"spicetify","version":"1.0.0"}"#);
    assert!(matches!(hello, Some(IncomingMessage::Hello(h)) if h.client.as_deref() == Some("spicetify")));

    let ping = parse_incoming(r#"{"type":"ping","timestampMs":12345}"#);
    assert!(matches!(ping, Some(IncomingMessage::Ping(p)) if p.timestamp_ms == 12345));

    let lyrics = parse_incoming(
        r#"{
          "type": "lyrics",
          "trackId": "t1",
          "syncType": "LINE_SYNCED",
          "provider": "Spotify",
          "lines": [
            { "startTimeMs": 5000, "words": "IgnoredString", "text": "Line 1" },
            { "startTimeMs": 8000, "words": [{ "startTimeMs": 8000, "endTimeMs": 8400, "text": "Hi" }], "text": "Hi" }
          ]
        }"#,
    )
    .expect("should parse lyrics");
    let IncomingMessage::Lyrics(l) = lyrics else {
        panic!("expected Lyrics");
    };
    let payload = l.to_lyrics_payload();
    assert!(payload.is_synced());
    assert_eq!(payload.lines.len(), 2);
    assert!(payload.lines[0].words.is_none());
    assert_eq!(payload.lines[1].words.as_ref().unwrap().len(), 1);

    let ping_json = serialize_ping(999);
    assert!(ping_json.contains("\"type\":\"ping\""));
    assert!(ping_json.contains("\"timestampMs\":999"));
}

#[test]
fn serialize_command_emits_expected_camel_case_actions() {
    let seek_json = serialize_command(&BridgeCommand::Seek { position_ms: 45_000 });
    assert!(seek_json.contains("\"type\":\"command\""));
    assert!(seek_json.contains("\"action\":\"seek\""));
    assert!(seek_json.contains("\"positionMs\":45000"));

    let vol_json = serialize_command(&BridgeCommand::SetVolume { volume: 1.5 });
    assert!(vol_json.contains("\"action\":\"set_volume\""));
    assert!(vol_json.contains("\"volume\":1.0"));

    let delta_json = serialize_command(&BridgeCommand::VolumeDelta { delta: -0.05 });
    assert!(delta_json.contains("\"action\":\"volume_delta\""));
    assert!(delta_json.contains("\"delta\":-0.05"));

    // Wire-compatibility checks against spicetify-extension/spoti-island-bridge.js
    assert!(serialize_command(&BridgeCommand::PlayPause).contains("\"action\":\"toggle_play\""));
    assert!(serialize_command(&BridgeCommand::Next).contains("\"action\":\"next\""));
    assert!(serialize_command(&BridgeCommand::Previous).contains("\"action\":\"prev\""));
    assert!(serialize_command(&BridgeCommand::ToggleMute).contains("\"action\":\"toggle_mute\""));
    assert!(serialize_command(&BridgeCommand::ToggleLike).contains("\"action\":\"toggle_like\""));
    assert!(
        serialize_command(&BridgeCommand::ToggleShuffle).contains("\"action\":\"toggle_shuffle\"")
    );
    assert!(serialize_command(&BridgeCommand::CycleRepeat).contains("\"action\":\"cycle_repeat\""));
    assert!(
        serialize_command(&BridgeCommand::RequestState).contains("\"action\":\"request_state\"")
    );
    let req_lyrics = serialize_command(&BridgeCommand::RequestLyrics {
        track_id: "trk9".to_string(),
    });
    assert!(req_lyrics.contains("\"action\":\"request_lyrics\""));
    assert!(req_lyrics.contains("\"trackId\":\"trk9\""));
}

#[test]
fn lrclib_parser_handles_synced_object_and_search_array_fallback() {
    let synced_obj = r#"
        {
          "id": 1,
          "instrumental": false,
          "syncedLyrics": "[00:10.00]Hello\n[00:15.50]World",
          "plainLyrics": "Hello\nWorld"
        }
    "#;

    let payload = LrclibClient::parse_lrclib_response("t1", synced_obj, 0);
    assert!(payload.is_synced());
    assert_eq!(payload.provider, "LRCLIB");
    assert_eq!(payload.lines.len(), 2);
    assert_eq!(payload.lines[0].start_time_ms, 10_000);

    let search_array = r#"
        [
          {
            "duration": 180,
            "plainLyrics": "Plain only line"
          },
          {
            "duration": 212,
            "syncedLyrics": "[00:08.00]Closest match"
          }
        ]
    "#;

    let search_payload = LrclibClient::parse_lrclib_response("t2", search_array, 210_000);
    assert!(search_payload.is_synced());
    assert_eq!(search_payload.lines[0].text, "Closest match");
}

#[test]
fn app_settings_defaults_and_partial_json_deserialization() {
    let defaults = AppSettings::default();
    assert!(defaults.auto_follow_spotify);
    assert!(defaults.auto_repair_spicetify);
    assert!(defaults.hide_when_spotify_visible);
    assert!(defaults.hide_in_fullscreen);
    assert!(!defaults.auto_collapse_on_deactivate);
    assert!(!defaults.translate_lyrics_vi);
    assert_eq!(defaults.translation_language, "vi");
    assert_eq!(defaults.port, DEFAULT_BRIDGE_PORT);
    assert!(!defaults.has_custom_position());

    let partial: AppSettings = serde_json::from_str(r#"{"translate_lyrics_vi":true,"custom_x_px":100,"custom_y_px":12}"#).unwrap();
    assert!(partial.translate_lyrics_vi);
    assert!(partial.auto_follow_spotify);
    assert_eq!(partial.port, 29741);
    assert!(partial.has_custom_position());
}
