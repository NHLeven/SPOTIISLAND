use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::lyrics::lrc_parser::{parse_lrc, parse_plain_lyrics};
use crate::models::LyricsPayload;

const DEFAULT_BASE_URL: &str = "https://lrclib.net";

/// Async client for LRCLIB fallback synced/plain lyrics with in-memory caching.
#[derive(Clone)]
pub struct LrclibClient {
    http: reqwest::Client,
    base_url: String,
    cache: Arc<Mutex<HashMap<String, LyricsPayload>>>,
}

impl Default for LrclibClient {
    fn default() -> Self {
        Self::new()
    }
}

impl LrclibClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .user_agent("SpotiIsland/1.0 (+https://github.com/spotiisland)")
            .build()
            .expect("failed to build reqwest client for LrclibClient");

        Self {
            http,
            base_url: DEFAULT_BASE_URL.to_string(),
            cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        let mut client = Self::new();
        client.base_url = base_url.into().trim_end_matches('/').to_string();
        client
    }

    pub async fn get_lyrics(
        &self,
        track_id: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        duration_ms: i64,
    ) -> LyricsPayload {
        if title.trim().is_empty() {
            return LyricsPayload::empty(track_id, "LRCLIB");
        }

        if !track_id.trim().is_empty() {
            if let Some(cached) = self.cache.lock().unwrap().get(track_id).cloned() {
                return cached;
            }
        }

        let primary_artist = extract_primary_artist(artist);

        let get_url = self.build_get_url(title, primary_artist, album, duration_ms);
        if let Ok(resp) = self.http.get(&get_url).send().await {
            if resp.status().is_success() {
                if let Ok(json) = resp.text().await {
                    let payload = Self::parse_lrclib_response(track_id, &json, duration_ms);
                    if payload.has_lyrics() {
                        self.cache_result(track_id, payload.clone());
                        return payload;
                    }
                }
            }
        }

        let search_url = self.build_search_url(title, primary_artist);
        if let Ok(resp) = self.http.get(&search_url).send().await {
            if resp.status().is_success() {
                if let Ok(json) = resp.text().await {
                    let payload = Self::parse_lrclib_response(track_id, &json, duration_ms);
                    if payload.has_lyrics() {
                        self.cache_result(track_id, payload.clone());
                        return payload;
                    }
                }
            }
        }

        LyricsPayload::empty(track_id, "LRCLIB")
    }

    pub fn parse_lrclib_response(
        track_id: &str,
        json: &str,
        target_duration_ms: i64,
    ) -> LyricsPayload {
        if json.trim().is_empty() {
            return LyricsPayload::empty(track_id, "LRCLIB");
        }

        let Ok(root) = serde_json::from_str::<Value>(json) else {
            return LyricsPayload::empty(track_id, "LRCLIB");
        };

        if root.is_object() {
            return parse_single_item(track_id, &root);
        }

        if let Some(items) = root.as_array() {
            let mut best_plain: Option<LyricsPayload> = None;
            let mut best_synced: Option<LyricsPayload> = None;
            let mut best_synced_diff = f64::MAX;
            let mut best_plain_diff = f64::MAX;
            let target_sec = if target_duration_ms > 0 {
                target_duration_ms as f64 / 1000.0
            } else {
                -1.0
            };

            for item in items {
                if !item.is_object() {
                    continue;
                }

                let candidate = parse_single_item(track_id, item);
                if !candidate.has_lyrics() {
                    continue;
                }

                let item_duration = item
                    .get("duration")
                    .and_then(Value::as_f64)
                    .unwrap_or(-1.0);
                let diff = if target_sec > 0.0 && item_duration > 0.0 {
                    (target_sec - item_duration).abs()
                } else {
                    0.0
                };

                if candidate.is_synced() {
                    if best_synced.is_none() || diff < best_synced_diff {
                        best_synced = Some(candidate);
                        best_synced_diff = diff;
                    }
                } else if best_plain.is_none() || diff < best_plain_diff {
                    best_plain = Some(candidate);
                    best_plain_diff = diff;
                }
            }

            return best_synced
                .or(best_plain)
                .unwrap_or_else(|| LyricsPayload::empty(track_id, "LRCLIB"));
        }

        LyricsPayload::empty(track_id, "LRCLIB")
    }

    fn cache_result(&self, track_id: &str, payload: LyricsPayload) {
        if track_id.trim().is_empty() {
            return;
        }
        let mut cache = self.cache.lock().unwrap();
        if cache.len() > 100 {
            cache.clear();
        }
        cache.insert(track_id.to_string(), payload);
    }

    fn build_get_url(
        &self,
        title: &str,
        artist: &str,
        album: Option<&str>,
        duration_ms: i64,
    ) -> String {
        let mut query = vec![
            format!("track_name={}", percent_encode(title)),
            format!("artist_name={}", percent_encode(artist)),
        ];

        if let Some(alb) = album {
            if !alb.trim().is_empty() {
                query.push(format!("album_name={}", percent_encode(alb)));
            }
        }

        if duration_ms > 0 {
            let seconds = (duration_ms as f64 / 1000.0).round() as i64;
            query.push(format!("duration={seconds}"));
        }

        format!("{}/api/get?{}", self.base_url, query.join("&"))
    }

    fn build_search_url(&self, title: &str, artist: &str) -> String {
        let query = if artist.trim().is_empty() {
            format!("q={}", percent_encode(title))
        } else {
            format!(
                "track_name={}&artist_name={}",
                percent_encode(title),
                percent_encode(artist)
            )
        };
        format!("{}/api/search?{}", self.base_url, query)
    }
}

fn parse_single_item(track_id: &str, item: &Value) -> LyricsPayload {
    if item
        .get("instrumental")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return LyricsPayload::empty(track_id, "LRCLIB");
    }

    if let Some(synced_raw) = item.get("syncedLyrics").and_then(Value::as_str) {
        if !synced_raw.trim().is_empty() {
            let synced_lines = parse_lrc(synced_raw);
            if !synced_lines.is_empty() {
                return LyricsPayload {
                    track_id: track_id.to_string(),
                    sync_type: "LINE_SYNCED".to_string(),
                    provider: "LRCLIB".to_string(),
                    accent_hex: None,
                    lines: synced_lines,
                };
            }
        }
    }

    if let Some(plain_raw) = item.get("plainLyrics").and_then(Value::as_str) {
        if !plain_raw.trim().is_empty() {
            let plain_lines = parse_plain_lyrics(plain_raw);
            if !plain_lines.is_empty() {
                return LyricsPayload {
                    track_id: track_id.to_string(),
                    sync_type: "UNSYNCED".to_string(),
                    provider: "LRCLIB".to_string(),
                    accent_hex: None,
                    lines: plain_lines,
                };
            }
        }
    }

    LyricsPayload::empty(track_id, "LRCLIB")
}

fn extract_primary_artist(artist: &str) -> &str {
    let trimmed = artist.trim();
    if trimmed.is_empty() {
        return "";
    }
    match trimmed.find(',') {
        Some(idx) if idx > 0 => trimmed[..idx].trim(),
        _ => trimmed,
    }
}

pub(crate) fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{b:02X}");
            }
        }
    }
    out
}
