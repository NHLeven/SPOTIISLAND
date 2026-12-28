use std::sync::OnceLock;

use regex::Regex;

use crate::models::{LyricLine, LyricWord};

pub const DEFAULT_FALLBACK_DURATION_MS: i64 = 3200;

fn word_token_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\S+\s*").unwrap())
}

/// Returns explicit word timings if present on `line`, or synthesizes natural word timings
/// weighted by character length and punctuation pauses while capping long instrumental gaps.
pub fn build_word_timings(line: &LyricLine, fallback_duration_ms: i64) -> Vec<LyricWord> {
    if let Some(words) = &line.words {
        if !words.is_empty() {
            return words.clone();
        }
    }

    if line.start_time_ms < 0 || line.text.trim().is_empty() {
        return Vec::new();
    }

    let matches: Vec<&str> = word_token_regex()
        .find_iter(&line.text)
        .map(|m| m.as_str())
        .collect();
    if matches.is_empty() {
        return Vec::new();
    }

    let raw_gap = match line.end_time_ms {
        Some(end) if end > line.start_time_ms => end - line.start_time_ms,
        _ => fallback_duration_ms,
    };

    let char_len = line.text.chars().count() as i64;
    let max_sensible_ms = 2200_i64.max(char_len * 145);
    let effective_ms = raw_gap.clamp(550, max_sensible_ms);

    let mut weights = Vec::with_capacity(matches.len());
    let mut total_weight = 0.0f64;

    for token in &matches {
        let trimmed = token.trim();
        let mut w = trimmed.chars().count() as f64 + 1.4;
        if let Some(last_ch) = trimmed.chars().last() {
            if is_punctuation_pause(last_ch) {
                w += 1.2;
            }
        }
        weights.push(w);
        total_weight += w;
    }

    let mut result = Vec::with_capacity(matches.len());
    let mut cursor_ms = line.start_time_ms as f64;
    let line_end_ms = line.start_time_ms + effective_ms;

    for (i, token) in matches.iter().enumerate() {
        let word_start = cursor_ms.round() as i64;
        cursor_ms += effective_ms as f64 * (weights[i] / total_weight);
        let word_end = if i + 1 == matches.len() {
            line_end_ms
        } else {
            (word_start + 40).max(cursor_ms.round() as i64)
        };
        result.push(LyricWord::new(word_start, word_end, *token));
    }

    result
}

/// Computes smooth clamped progress `[0.0, 1.0]` for a single [`LyricWord`] at `position_ms`.
pub fn compute_word_progress(word: &LyricWord, position_ms: i64) -> f64 {
    if position_ms <= word.start_time_ms {
        return 0.0;
    }
    if position_ms >= word.end_time_ms {
        return 1.0;
    }

    let span = word.end_time_ms - word.start_time_ms;
    if span <= 0 {
        return 1.0;
    }

    ((position_ms - word.start_time_ms) as f64 / span as f64).clamp(0.0, 1.0)
}

/// Estimates syllable count across English, Vietnamese/accented Latin, Japanese Kana, CJK, and Hangul.
pub fn estimate_syllable_count(text: &str) -> usize {
    if text.trim().is_empty() {
        return 0;
    }

    let mut total = 0usize;
    for m in word_token_regex().find_iter(text) {
        let token = m.as_str().trim();
        if token.is_empty() {
            continue;
        }

        let mut syllables_in_word = 0usize;
        let mut in_vowel_cluster = false;

        for ch in token.chars() {
            if is_cjk_or_syllabic_char(ch) {
                syllables_in_word += 1;
                in_vowel_cluster = false;
            } else if is_latin_vowel(ch) {
                if !in_vowel_cluster {
                    syllables_in_word += 1;
                    in_vowel_cluster = true;
                }
            } else {
                in_vowel_cluster = false;
            }
        }

        total += syllables_in_word.max(1);
    }

    total
}

fn is_latin_vowel(ch: char) -> bool {
    let lower = ch.to_lowercase().next().unwrap_or(ch);
    if matches!(lower, 'a' | 'e' | 'i' | 'o' | 'u' | 'y') {
        return true;
    }

    matches!(
        lower,
        '\u{00C0}'..='\u{00D6}'
            | '\u{00D8}'..='\u{00DE}'
            | '\u{00E0}'..='\u{00F6}'
            | '\u{00F8}'..='\u{00FF}'
            | '\u{0102}'..='\u{0103}'
            | '\u{0128}'..='\u{0129}'
            | '\u{0168}'..='\u{0169}'
            | '\u{01A0}'..='\u{01B0}'
            | '\u{1EA0}'..='\u{1EF9}'
    )
}

fn is_cjk_or_syllabic_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}'
    )
}

fn is_punctuation_pause(ch: char) -> bool {
    matches!(ch, ',' | '.' | '!' | '?' | ';' | ':')
}
