use std::sync::OnceLock;

use regex::{Captures, Regex};
use serde_json::Value;

use crate::models::{LyricLine, LyricWord, LyricsPayload};

fn timestamp_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]").unwrap())
}

fn inline_word_timestamp_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?>").unwrap())
}

/// Parses standard LRC and enhanced LRC (`<mm:ss.xx>` inline word timestamps).
pub fn parse_lrc(lrc_text: &str) -> Vec<LyricLine> {
    if lrc_text.trim().is_empty() {
        return Vec::new();
    }

    let ts_re = timestamp_regex();
    let inline_re = inline_word_timestamp_regex();

    let mut raw_entries: Vec<(i64, String, Option<Vec<LyricWord>>)> = Vec::new();
    let normalized = lrc_text.replace("\r\n", "\n");

    for raw_line in normalized.split('\n') {
        if raw_line.trim().is_empty() {
            continue;
        }

        let captures: Vec<Captures<'_>> = ts_re.captures_iter(raw_line).collect();
        if captures.is_empty() {
            continue;
        }

        let after_line_tags = ts_re.replace_all(raw_line, "");
        let after_line_tags = after_line_tags.trim();
        let inline_words = parse_inline_word_tags(after_line_tags);
        let clean_text = inline_re
            .replace_all(after_line_tags, "")
            .trim()
            .to_string();

        let single_tag = captures.len() == 1;
        for cap in captures {
            let start_ms = parse_timestamp_capture_ms(&cap);
            let words_for_entry = if single_tag {
                inline_words.clone()
            } else {
                None
            };
            raw_entries.push((start_ms, clean_text.clone(), words_for_entry));
        }
    }

    if raw_entries.is_empty() {
        return Vec::new();
    }

    raw_entries.sort_by_key(|entry| entry.0);

    let mut result: Vec<LyricLine> = Vec::with_capacity(raw_entries.len());
    for i in 0..raw_entries.len() {
        let (start_ms, ref text, ref words) = raw_entries[i];
        if text.trim().is_empty() {
            if let Some(last) = result.last_mut() {
                if last.end_time_ms.is_none() && start_ms > last.start_time_ms {
                    last.end_time_ms = Some(start_ms);
                }
            }
            continue;
        }

        let mut end_ms = None;
        for next in &raw_entries[(i + 1)..] {
            if next.0 > start_ms {
                end_ms = Some(next.0);
                break;
            }
        }

        let finalized_words = finalize_word_end_times(words.as_deref(), end_ms);
        result.push(LyricLine::new(
            start_ms,
            text.clone(),
            end_ms,
            finalized_words,
        ));
    }

    result
}

/// Parses plain unsynced lyrics into [`LyricLine`] entries with `start_time_ms = -1`.
pub fn parse_plain_lyrics(plain_text: &str) -> Vec<LyricLine> {
    if plain_text.trim().is_empty() {
        return Vec::new();
    }

    plain_text
        .replace("\r\n", "\n")
        .split('\n')
        .filter_map(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(LyricLine::new(-1, trimmed, None, None))
            }
        })
        .collect()
}

/// Parses Spotify's `color-lyrics` JSON response payload.
pub fn parse_spotify_color_lyrics_json(track_id: &str, json: &str) -> LyricsPayload {
    if json.trim().is_empty() {
        return LyricsPayload::empty(track_id, "Spotify");
    }

    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return LyricsPayload::empty(track_id, "Spotify");
    };

    let accent_hex = root
        .get("colors")
        .and_then(|c| c.get("background"))
        .and_then(try_read_i64)
        .and_then(|bg_value| {
            let rgb = (bg_value as i32 as u32) & 0x00FF_FFFF;
            if rgb != 0 {
                Some(format!("#{rgb:06X}"))
            } else {
                None
            }
        });

    let Some(lyrics_obj) = root.get("lyrics").and_then(Value::as_object) else {
        return LyricsPayload::empty(track_id, "Spotify");
    };

    let sync_type = lyrics_obj
        .get("syncType")
        .and_then(Value::as_str)
        .unwrap_or("UNSYNCED");

    let Some(lines_arr) = lyrics_obj.get("lines").and_then(Value::as_array) else {
        return LyricsPayload::empty(track_id, "Spotify");
    };

    let is_synced = sync_type.eq_ignore_ascii_case("LINE_SYNCED")
        || sync_type.eq_ignore_ascii_case("SYLLABLE_SYNCED")
        || sync_type.eq_ignore_ascii_case("WORD_SYNCED");

    let mut parsed_raw: Vec<(i64, String, Option<i64>, Option<Vec<LyricWord>>)> =
        Vec::with_capacity(lines_arr.len());

    for item in lines_arr {
        let raw_words_text = item
            .get("words")
            .and_then(Value::as_str)
            .unwrap_or("");
        let words_text = raw_words_text.trim().to_string();

        let start_ms = if is_synced {
            item.get("startTimeMs")
                .and_then(try_read_i64)
                .map(|v| v.max(0))
                .unwrap_or(-1)
        } else {
            -1
        };

        let end_ms = if is_synced {
            item.get("endTimeMs")
                .and_then(try_read_i64)
                .filter(|&v| v > 0)
        } else {
            None
        };

        let line_words = if is_synced && !words_text.is_empty() {
            item.get("syllables")
                .and_then(Value::as_array)
                .and_then(|syls| parse_spotify_syllables(raw_words_text, syls))
        } else {
            None
        };

        parsed_raw.push((start_ms, words_text, end_ms, line_words));
    }

    if is_synced {
        parsed_raw.sort_by_key(|entry| entry.0);
    }

    let mut final_lines: Vec<LyricLine> = Vec::with_capacity(parsed_raw.len());
    for i in 0..parsed_raw.len() {
        let (start_ms, ref text, entry_end_ms, ref words) = parsed_raw[i];
        if text.trim().is_empty() {
            if is_synced {
                if let Some(last) = final_lines.last_mut() {
                    if last.end_time_ms.is_none() && start_ms > last.start_time_ms {
                        last.end_time_ms = Some(start_ms);
                    }
                }
            }
            continue;
        }

        let mut end_ms = entry_end_ms;
        if is_synced && end_ms.is_none() {
            for next in &parsed_raw[(i + 1)..] {
                if next.0 > start_ms {
                    end_ms = Some(next.0);
                    break;
                }
            }
        }

        let finalized_words = finalize_word_end_times(words.as_deref(), end_ms);
        final_lines.push(LyricLine::new(
            if is_synced { start_ms } else { -1 },
            text.clone(),
            end_ms,
            finalized_words,
        ));
    }

    if final_lines.is_empty() {
        return LyricsPayload::empty(track_id, "Spotify");
    }

    let normalized_sync_type = if is_synced {
        if sync_type.eq_ignore_ascii_case("SYLLABLE_SYNCED") {
            "SYLLABLE_SYNCED"
        } else if sync_type.eq_ignore_ascii_case("WORD_SYNCED") {
            "WORD_SYNCED"
        } else {
            "LINE_SYNCED"
        }
    } else {
        "UNSYNCED"
    };

    LyricsPayload {
        track_id: track_id.to_string(),
        sync_type: normalized_sync_type.to_string(),
        provider: "Spotify".to_string(),
        accent_hex,
        lines: final_lines,
    }
}

fn parse_inline_word_tags(line_body: &str) -> Option<Vec<LyricWord>> {
    let re = inline_word_timestamp_regex();
    let captures: Vec<Captures<'_>> = re.captures_iter(line_body).collect();
    if captures.is_empty() {
        return None;
    }

    let mut words = Vec::with_capacity(captures.len());
    for i in 0..captures.len() {
        let cap = &captures[i];
        let full = cap.get(0).unwrap();
        let start_ms = parse_timestamp_capture_ms(cap);
        let text_start = full.end();
        let text_end = if i + 1 < captures.len() {
            captures[i + 1].get(0).unwrap().start()
        } else {
            line_body.len()
        };

        let seg = &line_body[text_start..text_end];
        if seg.trim().is_empty() {
            continue;
        }

        let end_ms = if i + 1 < captures.len() {
            parse_timestamp_capture_ms(&captures[i + 1])
        } else {
            start_ms + 450
        };
        words.push(LyricWord::new(start_ms, end_ms.max(start_ms + 40), seg));
    }

    if words.is_empty() {
        None
    } else {
        Some(words)
    }
}

fn parse_spotify_syllables(line_text: &str, syllables: &[Value]) -> Option<Vec<LyricWord>> {
    let chars: Vec<char> = line_text.chars().collect();
    let mut raw: Vec<(i64, Option<i64>, String)> = Vec::new();
    let mut cursor = 0usize;

    for syl in syllables {
        let Some(start_ms) = syl.get("startTimeMs").and_then(try_read_i64) else {
            continue;
        };

        let num_chars = syl
            .get("numChars")
            .and_then(try_read_i64)
            .map(|c| c.max(0) as usize)
            .unwrap_or(0);

        if num_chars == 0 || cursor >= chars.len() {
            continue;
        }

        let take = num_chars.min(chars.len() - cursor);
        let text: String = chars[cursor..cursor + take].iter().collect();
        cursor += take;

        let end_ms = syl
            .get("endTimeMs")
            .and_then(try_read_i64)
            .filter(|&e| e > start_ms);

        if !text.is_empty() {
            raw.push((start_ms.max(0), end_ms, text));
        }
    }

    if raw.is_empty() {
        return None;
    }

    let mut result = Vec::with_capacity(raw.len());
    for i in 0..raw.len() {
        let (start_ms, cur_end, ref text) = raw[i];
        let end_ms = cur_end.unwrap_or_else(|| {
            if i + 1 < raw.len() {
                raw[i + 1].0
            } else {
                start_ms + 450
            }
        });
        result.push(LyricWord::new(
            start_ms,
            end_ms.max(start_ms + 40),
            text.clone(),
        ));
    }

    Some(result)
}

fn finalize_word_end_times(
    words: Option<&[LyricWord]>,
    line_end_ms: Option<i64>,
) -> Option<Vec<LyricWord>> {
    let slice = words?;
    if slice.is_empty() {
        return None;
    }

    let mut list = slice.to_vec();
    if let Some(end_ms) = line_end_ms {
        if let Some(last) = list.last_mut() {
            if end_ms > last.start_time_ms {
                last.end_time_ms = (last.start_time_ms + 40)
                    .max(end_ms.min(last.start_time_ms + 2500));
            }
        }
    }

    Some(list)
}

fn parse_timestamp_capture_ms(cap: &Captures<'_>) -> i64 {
    let minutes: i64 = cap
        .get(1)
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0);
    let seconds: i64 = cap
        .get(2)
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(0);
    let millis: i64 = match cap.get(3) {
        Some(frac_match) => {
            let frac = frac_match.as_str();
            match frac.len() {
                1 => frac.parse::<i64>().unwrap_or(0) * 100,
                2 => frac.parse::<i64>().unwrap_or(0) * 10,
                _ => frac[..3].parse::<i64>().unwrap_or(0),
            }
        }
        None => 0,
    };

    (minutes * 60_000) + (seconds * 1_000) + millis
}

fn try_read_i64(val: &Value) -> Option<i64> {
    match val {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}
