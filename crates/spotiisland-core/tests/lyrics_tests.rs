use std::sync::{Arc, Mutex};

use spotiisland_core::audio::VocalFrameMetrics;
use spotiisland_core::lyrics::{
    build_word_timings, compute_word_progress, estimate_syllable_count, find_active_line_index,
    get_interpolated_position_ms, parse_lrc, parse_plain_lyrics, parse_spotify_color_lyrics_json,
    LyricTranslatorClient, VocalKaraokeTracker, DEFAULT_FALLBACK_DURATION_MS,
    DEFAULT_LEAD_OFFSET_MS,
};
use spotiisland_core::models::{LyricLine, LyricWord, LyricsPayload, PlayerState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[test]
fn parse_lrc_handles_multi_timestamps_fractions_metadata_and_end_times() {
    let lrc = "\
[ti:Sample Song]
[ar:Artist Name]
[al:Album Name]
[00:05.50]First line
[00:12.125][01:05.5]Chorus line
[00:20.00]
[00:25.00]Second verse";

    let lines = parse_lrc(lrc);
    assert_eq!(lines.len(), 4);

    assert_eq!(lines[0].start_time_ms, 5500);
    assert_eq!(lines[0].text, "First line");
    assert_eq!(lines[0].end_time_ms, Some(12125));

    assert_eq!(lines[1].start_time_ms, 12125);
    assert_eq!(lines[1].text, "Chorus line");
    assert_eq!(lines[1].end_time_ms, Some(20000));

    assert_eq!(lines[2].start_time_ms, 25000);
    assert_eq!(lines[2].text, "Second verse");
    assert_eq!(lines[2].end_time_ms, Some(65500));

    assert_eq!(lines[3].start_time_ms, 65500);
    assert_eq!(lines[3].text, "Chorus line");
    assert_eq!(lines[3].end_time_ms, None);
}

#[test]
fn parse_spotify_color_lyrics_json_parses_synced_lines_and_color_hex() {
    let json = r#"{
        "colors": {
            "background": -14803426,
            "text": -1
        },
        "lyrics": {
            "syncType": "LINE_SYNCED",
            "lines": [
                { "startTimeMs": "12000", "words": "Line one" },
                { "startTimeMs": "18500", "words": "" },
                { "startTimeMs": "25000", "words": "Line two" }
            ]
        }
    }"#;

    let payload = parse_spotify_color_lyrics_json("track123", json);
    assert_eq!(payload.track_id, "track123");
    assert_eq!(payload.sync_type, "LINE_SYNCED");
    assert_eq!(payload.provider, "Spotify");
    assert_eq!(payload.accent_hex.as_deref(), Some("#1E1E1E"));
    assert!(payload.is_synced());
    assert_eq!(payload.lines.len(), 2);
    assert_eq!(payload.lines[0].start_time_ms, 12000);
    assert_eq!(payload.lines[0].end_time_ms, Some(18500));
    assert_eq!(payload.lines[0].text, "Line one");
    assert_eq!(payload.lines[1].start_time_ms, 25000);
    assert_eq!(payload.lines[1].text, "Line two");
}

#[test]
fn parse_plain_lyrics_produces_unsynced_lines() {
    let plain = "Line A\r\n\r\n  Line B  \n";
    let lines = parse_plain_lyrics(plain);

    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].start_time_ms, -1);
    assert_eq!(lines[0].text, "Line A");
    assert_eq!(lines[1].start_time_ms, -1);
    assert_eq!(lines[1].text, "Line B");
}

#[test]
fn parse_lrc_parses_enhanced_inline_word_timestamps() {
    let enhanced = "[00:10.00]<00:10.00>Nơi <00:10.50>này <00:11.00>có anh\n[00:13.00]Next";
    let lines = parse_lrc(enhanced);

    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].text, "Nơi này có anh");
    let words = lines[0].words.as_ref().expect("words should be present");
    assert_eq!(words.len(), 3);
    assert_eq!(words[0].start_time_ms, 10_000);
    assert_eq!(words[1].start_time_ms, 10_500);
    assert_eq!(words[2].start_time_ms, 11_000);
    assert_eq!(words[2].end_time_ms, 13_000);
}

#[test]
fn parse_spotify_color_lyrics_json_parses_syllables_into_words() {
    let json = r#"{
        "lyrics": {
            "syncType": "LINE_SYNCED",
            "lines": [
                {
                    "startTimeMs": "5000",
                    "words": "Hello world",
                    "syllables": [
                        { "startTimeMs": "5000", "numChars": 6 },
                        { "startTimeMs": "5400", "numChars": 5 }
                    ]
                },
                { "startTimeMs": "6200", "words": "Next line" }
            ]
        }
    }"#;

    let payload = parse_spotify_color_lyrics_json("t_syl", json);
    let words = payload.lines[0].words.as_ref().unwrap();
    assert_eq!(words.len(), 2);
    assert_eq!(words[0].text, "Hello ");
    assert_eq!(words[0].start_time_ms, 5000);
    assert_eq!(words[0].end_time_ms, 5400);
    assert_eq!(words[1].text, "world");
}

#[test]
fn get_interpolated_position_ms_interpolates_when_playing_and_clamps_to_duration() {
    let state = PlayerState {
        connected: true,
        is_playing: true,
        position_ms: 10_000,
        duration_ms: 20_000,
        timestamp_ms: 1_000_000,
        ..PlayerState::disconnected()
    };

    assert_eq!(get_interpolated_position_ms(Some(&state), 1_002_500), 12_500);
    assert_eq!(get_interpolated_position_ms(Some(&state), 1_015_000), 20_000);
}

#[test]
fn get_interpolated_position_ms_does_not_advance_when_paused() {
    let state = PlayerState {
        connected: true,
        is_playing: false,
        position_ms: 10_000,
        duration_ms: 20_000,
        timestamp_ms: 1_000_000,
        ..PlayerState::disconnected()
    };

    assert_eq!(get_interpolated_position_ms(Some(&state), 1_005_000), 10_000);
}

#[test]
fn find_active_line_index_binary_search_handles_boundaries_and_lead_offset() {
    let lines = vec![
        LyricLine::new(5_000, "First", None, None),
        LyricLine::new(10_000, "Second", None, None),
        LyricLine::new(20_000, "Third", None, None),
    ];

    assert_eq!(find_active_line_index(&lines, 4_000, 120), None);
    assert_eq!(find_active_line_index(&lines, 4_880, 120), Some(0));
    assert_eq!(find_active_line_index(&lines, 9_500, 120), Some(0));
    assert_eq!(find_active_line_index(&lines, 10_000, 120), Some(1));
    assert_eq!(find_active_line_index(&lines, 25_000, 120), Some(2));
}

#[test]
fn find_active_line_index_returns_none_for_unsynced_lyrics() {
    let lines = vec![
        LyricLine::new(-1, "Unsynced A", None, None),
        LyricLine::new(-1, "Unsynced B", None, None),
    ];

    assert_eq!(
        find_active_line_index(&lines, 15_000, DEFAULT_LEAD_OFFSET_MS),
        None
    );
}

#[test]
fn build_word_timings_uses_explicit_words_when_present() {
    let explicit = vec![LyricWord::new(1000, 1400, "Em "), LyricWord::new(1400, 2000, "ơi")];
    let line = LyricLine::new(1000, "Em ơi", Some(2000), Some(explicit.clone()));

    let result = build_word_timings(&line, DEFAULT_FALLBACK_DURATION_MS);
    assert_eq!(result, explicit);
}

#[test]
fn build_word_timings_distributes_and_caps_long_instrumental_gap() {
    let line = LyricLine::new(10_000, "Hello, world today", Some(60_000), None);
    let words = build_word_timings(&line, DEFAULT_FALLBACK_DURATION_MS);

    assert_eq!(words.len(), 3);
    assert_eq!(words[0].text, "Hello, ");
    assert_eq!(words[1].text, "world ");
    assert_eq!(words[2].text, "today");

    assert_eq!(words[0].start_time_ms, 10_000);
    assert!(
        words.last().unwrap().end_time_ms <= 14_000,
        "expected capped end time, got {}",
        words.last().unwrap().end_time_ms
    );
    assert!(words[0].end_time_ms <= words[1].start_time_ms + 1);
    assert!(words[1].end_time_ms <= words[2].start_time_ms + 1);
}

#[test]
fn compute_word_progress_returns_smooth_clamped_progress() {
    let word = LyricWord::new(1000, 2000, "Hello");

    assert_eq!(compute_word_progress(&word, 500), 0.0);
    assert_eq!(compute_word_progress(&word, 1000), 0.0);
    assert!((compute_word_progress(&word, 1500) - 0.5).abs() < 1e-3);
    assert_eq!(compute_word_progress(&word, 2000), 1.0);
    assert_eq!(compute_word_progress(&word, 2500), 1.0);
}

#[test]
fn vocal_karaoke_tracker_holds_before_voice_advances_on_vocal_and_snaps_on_seek() {
    let mut tracker = VocalKaraokeTracker::new();
    tracker.reset(10_000, Some(14_000), 6, 8, 10_000);

    let silent = VocalFrameMetrics::new(0.02, 0.0, 0.1, true);
    let mut after_silence = 0.0;
    for t in (10_050..=10_400).step_by(50) {
        after_silence = tracker.update(t, true, silent);
    }
    assert!(
        after_silence < 0.08,
        "expected silence hold near start, got {after_silence}"
    );

    let singing = VocalFrameMetrics::new(0.75, 0.55, 0.85, true);
    let mut after_singing = after_silence;
    for t in (10_450..=11_400).step_by(50) {
        after_singing = tracker.update(t, true, singing);
    }
    assert!(
        after_singing > after_silence + 0.30,
        "expected fast progress while singing, got {after_singing}"
    );

    let mid_pause = tracker.update(11_450, true, silent);
    assert!(mid_pause >= after_singing);
    assert!(mid_pause - after_singing < 0.03);

    let mut end_progress = after_singing;
    for t in (11_500..=13_980).step_by(100) {
        end_progress = tracker.update(t, true, singing);
    }
    assert!((end_progress - 1.0).abs() < 1e-3);

    let snapped_back = tracker.update(10_200, true, silent);
    assert!(
        snapped_back < 0.25,
        "expected snap back on backward seek, got {snapped_back}"
    );

    let mut fallback = VocalKaraokeTracker::new();
    fallback.reset(0, Some(4000), 4, 6, 0);
    let offline_mid = fallback.update(2000, true, VocalFrameMetrics::new(0.0, 0.0, 0.0, false));
    assert!(offline_mid > 0.5 && offline_mid < 1.0);
}

#[test]
fn estimate_syllable_count_and_lyrics_payload_sync_types_work_across_scripts() {
    assert_eq!(estimate_syllable_count("Xin chào các bạn"), 4);
    assert_eq!(estimate_syllable_count("Beautiful melody"), 6);
    assert_eq!(estimate_syllable_count("사랑해요"), 4);

    let line = vec![LyricLine::new(100, "a", None, None)];
    assert!(LyricsPayload {
        track_id: "t".into(),
        sync_type: "LINE_SYNCED".into(),
        provider: "Spotify".into(),
        accent_hex: None,
        lines: line.clone(),
    }
    .is_synced());
    assert!(LyricsPayload {
        track_id: "t".into(),
        sync_type: "SYLLABLE_SYNCED".into(),
        provider: "Spotify".into(),
        accent_hex: None,
        lines: line.clone(),
    }
    .is_synced());
    assert!(LyricsPayload {
        track_id: "t".into(),
        sync_type: "WORD_SYNCED".into(),
        provider: "Spotify".into(),
        accent_hex: None,
        lines: line,
    }
    .is_synced());
    assert!(!LyricsPayload {
        track_id: "t".into(),
        sync_type: "UNSYNCED".into(),
        provider: "Spotify".into(),
        accent_hex: None,
        lines: vec![LyricLine::new(-1, "a", None, None)],
    }
    .is_synced());
}

#[test]
fn parse_translate_response_supports_dj_object_and_legacy_array() {
    let dj_json = r#"{
        "sentences": [
            { "trans": "Xin chào thế giới\n", "orig": "Hello world\n" },
            { "trans": "Hát cùng nhau", "orig": "Sing together" }
        ]
    }"#;
    assert_eq!(
        LyricTranslatorClient::parse_translate_response(dj_json).as_deref(),
        Some("Xin chào thế giới\nHát cùng nhau")
    );

    let legacy_json = r#"[
        [
            ["Xin chào ", "Hello ", null, null, 1],
            ["thế giới", "world", null, null, 1]
        ],
        null,
        "en"
    ]"#;
    assert_eq!(
        LyricTranslatorClient::parse_translate_response(legacy_json).as_deref(),
        Some("Xin chào thế giới")
    );
}

#[test]
fn normalize_translation_drops_empty_and_identical_translations() {
    assert_eq!(LyricTranslatorClient::normalize_translation("Hello", None), None);
    assert_eq!(
        LyricTranslatorClient::normalize_translation("Hello", Some("   ")),
        None
    );
    assert_eq!(
        LyricTranslatorClient::normalize_translation("Hello World", Some("hello world")),
        None
    );
    assert_eq!(
        LyricTranslatorClient::normalize_translation("Hello world", Some("  Xin chào thế giới  "))
            .as_deref(),
        Some("Xin chào thế giới")
    );
}

/// Minimal local HTTP server helper to test `LyricTranslatorClient::translate_batch` without network.
async fn spawn_stub_translate_server<F>(handler: F) -> String
where
    F: Fn(String) -> String + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler = Arc::new(handler);

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let h = Arc::clone(&handler);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16384];
                let mut total = 0usize;
                loop {
                    let Ok(n) = stream.read(&mut buf[total..]).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    total += n;
                    let text = String::from_utf8_lossy(&buf[..total]);
                    if let Some(header_end) = text.find("\r\n\r\n") {
                        let headers = &text[..header_end];
                        let content_len = headers
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                if k.eq_ignore_ascii_case("content-length") {
                                    v.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        if total >= header_end + 4 + content_len {
                            break;
                        }
                    }
                }

                let req_str = String::from_utf8_lossy(&buf[..total]);
                let body = req_str
                    .split_once("\r\n\r\n")
                    .map(|(_, b)| b)
                    .unwrap_or("");
                let q_encoded = body.strip_prefix("q=").unwrap_or(body);
                let q_decoded = percent_decode(q_encoded);
                let translated = h(q_decoded);
                let json = format!(
                    r#"{{"sentences":[{{"trans":{}}}]}}"#,
                    serde_json::to_string(&translated).unwrap()
                );

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    json.len(),
                    json
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            });
        }
    });

    format!("http://127.0.0.1:{port}/translate")
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[tokio::test]
async fn translate_batch_splits_batches_and_uses_cache() {
    let request_count = Arc::new(Mutex::new(0usize));
    let counter_clone = Arc::clone(&request_count);

    let endpoint = spawn_stub_translate_server(move |q| {
        *counter_clone.lock().unwrap() += 1;
        q.split('\n')
            .map(|l| format!("VI:{l}"))
            .collect::<Vec<_>>()
            .join("\n")
    })
    .await;

    let client = LyricTranslatorClient::with_endpoint_base(endpoint);
    let input = vec!["Line one".to_string(), "Line two".to_string()];

    let first = client.translate_batch(&input, "vi").await;
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].as_deref(), Some("VI:Line one"));
    assert_eq!(first[1].as_deref(), Some("VI:Line two"));
    assert_eq!(*request_count.lock().unwrap(), 1);

    let second = client.translate_batch(&input, "vi").await;
    assert_eq!(first, second);
    assert_eq!(*request_count.lock().unwrap(), 1);
}

#[tokio::test]
async fn translate_batch_falls_back_per_line_when_batch_split_count_mismatches() {
    let requests = Arc::new(Mutex::new(Vec::<String>::new()));
    let req_clone = Arc::clone(&requests);

    let endpoint = spawn_stub_translate_server(move |q| {
        req_clone.lock().unwrap().push(q.clone());
        if q.contains('\n') {
            "Merged onto single line without newline".to_string()
        } else {
            format!("Dịch({q})")
        }
    })
    .await;

    let client = LyricTranslatorClient::with_endpoint_base(endpoint);
    let input = vec!["Hello".to_string(), "Goodbye".to_string()];
    let result = client.translate_batch(&input, "vi").await;

    assert_eq!(requests.lock().unwrap().len(), 3);
    assert_eq!(result[0].as_deref(), Some("Dịch(Hello)"));
    assert_eq!(result[1].as_deref(), Some("Dịch(Goodbye)"));
}
