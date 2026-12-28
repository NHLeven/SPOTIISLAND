use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::header::CONTENT_TYPE;
use serde_json::Value;

use crate::lyrics::lrclib::percent_encode;

const DEFAULT_ENDPOINT_BASE: &str = "https://translate.googleapis.com/translate_a/single";

/// Async batch lyric translator (Vietnamese live translation + cache + per-line fallback).
#[derive(Clone)]
pub struct LyricTranslatorClient {
    http: reqwest::Client,
    endpoint_base: String,
    line_cache: Arc<Mutex<HashMap<String, Option<String>>>>,
}

impl Default for LyricTranslatorClient {
    fn default() -> Self {
        Self::new()
    }
}

impl LyricTranslatorClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) SpotiIsland/1.0")
            .build()
            .expect("failed to build reqwest client for LyricTranslatorClient");

        Self {
            http,
            endpoint_base: DEFAULT_ENDPOINT_BASE.to_string(),
            line_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn with_endpoint_base(endpoint_base: impl Into<String>) -> Self {
        let mut client = Self::new();
        client.endpoint_base = endpoint_base.into();
        client
    }

    pub async fn translate_batch(
        &self,
        lines: &[String],
        target_lang: &str,
    ) -> Vec<Option<String>> {
        if lines.is_empty() {
            return Vec::new();
        }

        let mut results: Vec<Option<String>> = vec![None; lines.len()];
        let mut uncached_indices: Vec<usize> = Vec::new();

        {
            let cache = self.line_cache.lock().unwrap();
            for (i, line) in lines.iter().enumerate() {
                let src = line.trim();
                if src.is_empty() {
                    results[i] = None;
                    continue;
                }

                let key = build_cache_key(target_lang, src);
                if let Some(cached) = cache.get(&key) {
                    results[i] = cached.clone();
                } else {
                    uncached_indices.push(i);
                }
            }
        }

        if uncached_indices.is_empty() {
            return results;
        }

        const CHUNK_SIZE: usize = 20;
        for chunk in uncached_indices.chunks(CHUNK_SIZE) {
            let batch_texts: Vec<String> = chunk
                .iter()
                .map(|&idx| lines[idx].trim().to_string())
                .collect();

            let translated_chunk = self
                .translate_raw_batch_or_fallback(&batch_texts, target_lang)
                .await;

            for (k, &orig_idx) in chunk.iter().enumerate() {
                let orig = lines[orig_idx].trim();
                let raw_trans = translated_chunk.get(k).and_then(|s| s.as_deref());
                let normalized = Self::normalize_translation(orig, raw_trans);
                results[orig_idx] = normalized.clone();

                if raw_trans.is_some() {
                    self.cache_line(build_cache_key(target_lang, orig), normalized);
                }
            }
        }

        results
    }

    pub fn parse_translate_response(json: &str) -> Option<String> {
        if json.trim().is_empty() {
            return None;
        }

        let root: Value = serde_json::from_str(json).ok()?;

        // Modern `dj=1` JSON object format: { "sentences": [ { "trans": "..." }, ... ] }
        if let Some(sentences) = root.get("sentences").and_then(Value::as_array) {
            let mut sb = String::new();
            for sentence in sentences {
                if let Some(trans) = sentence.get("trans").and_then(Value::as_str) {
                    sb.push_str(trans);
                }
            }
            return if sb.is_empty() { None } else { Some(sb) };
        }

        // Legacy nested array format: [ [ ["trans", "orig", ...], ... ], ... ]
        if let Some(top) = root.as_array() {
            if let Some(segments) = top.first().and_then(Value::as_array) {
                let mut sb = String::new();
                for seg in segments {
                    if let Some(text) = seg.as_array().and_then(|a| a.first()).and_then(Value::as_str)
                    {
                        sb.push_str(text);
                    }
                }
                return if sb.is_empty() { None } else { Some(sb) };
            }
        }

        None
    }

    pub fn normalize_translation(original: &str, translated: Option<&str>) -> Option<String> {
        let clean_trans = translated?.trim();
        if clean_trans.is_empty() {
            return None;
        }

        let clean_orig = original.trim();
        if clean_orig.to_lowercase() == clean_trans.to_lowercase() {
            return None;
        }

        Some(clean_trans.to_string())
    }

    async fn translate_raw_batch_or_fallback(
        &self,
        batch_texts: &[String],
        target_lang: &str,
    ) -> Vec<Option<String>> {
        if batch_texts.len() == 1 {
            let single = self.request_translate(&batch_texts[0], target_lang).await;
            return vec![single];
        }

        let joined = batch_texts
            .iter()
            .map(|t| t.replace(['\n', '\r'], " "))
            .collect::<Vec<_>>()
            .join("\n");

        if let Some(raw_translated) = self.request_translate(&joined, target_lang).await {
            if !raw_translated.trim().is_empty() {
                let normalized = raw_translated.replace("\r\n", "\n");
                let split: Vec<Option<String>> =
                    normalized.split('\n').map(|s| Some(s.to_string())).collect();
                if split.len() == batch_texts.len() {
                    return split;
                }
            }
        }

        // Line count mismatch or transient batch error: fallback per line so alignment is 1-to-1.
        let mut per_line = Vec::with_capacity(batch_texts.len());
        for text in batch_texts {
            per_line.push(self.request_translate(text, target_lang).await);
        }
        per_line
    }

    async fn request_translate(&self, text: &str, target_lang: &str) -> Option<String> {
        if text.trim().is_empty() {
            return None;
        }

        let url = format!(
            "{}?client=gtx&sl=auto&tl={}&dt=t&dj=1",
            self.endpoint_base,
            percent_encode(target_lang)
        );
        let form_body = format!("q={}", percent_encode(text));

        let resp = self
            .http
            .post(&url)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form_body)
            .send()
            .await
            .ok()?;

        if !resp.status().is_success() {
            return None;
        }

        let json = resp.text().await.ok()?;
        Self::parse_translate_response(&json)
    }

    fn cache_line(&self, key: String, value: Option<String>) {
        let mut cache = self.line_cache.lock().unwrap();
        if cache.len() > 2500 {
            cache.clear();
        }
        cache.insert(key, value);
    }
}

fn build_cache_key(target_lang: &str, source_text: &str) -> String {
    format!("{target_lang}:{source_text}")
}
