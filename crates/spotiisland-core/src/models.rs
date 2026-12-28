use serde::{Deserialize, Serialize};

pub const DEFAULT_BRIDGE_PORT: u16 = 29741;

/// Identifies which telemetry source is currently driving [`PlayerState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncSource {
    #[default]
    None,
    Smtc,
    Spicetify,
}

impl SyncSource {
    pub fn is_connected(self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Offline",
            Self::Smtc => "SMTC",
            Self::Spicetify => "Spicetify",
        }
    }
}

/// Unified playback state merged from Spicetify WebSocket (primary) and Windows SMTC (fallback).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayerState {
    pub connected: bool,
    pub source: SyncSource,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art_url: String,
    /// Optional raw encoded image bytes (PNG/JPEG) supplied by Windows SMTC thumbnails.
    #[serde(default, skip_serializing)]
    pub art_bytes: Option<Vec<u8>>,
    pub is_playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub volume: f64,
    pub is_muted: bool,
    pub is_liked: bool,
    pub is_shuffle: bool,
    /// 0 = off, 1 = repeat context, 2 = repeat track
    pub repeat_mode: u8,
    pub timestamp_ms: i64,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self::disconnected()
    }
}

impl PlayerState {
    pub fn disconnected() -> Self {
        Self {
            connected: false,
            source: SyncSource::None,
            track_id: String::new(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            art_url: String::new(),
            art_bytes: None,
            is_playing: false,
            position_ms: 0,
            duration_ms: 0,
            volume: 1.0,
            is_muted: false,
            is_liked: false,
            is_shuffle: false,
            repeat_mode: 0,
            timestamp_ms: 0,
        }
    }

    pub fn has_track(&self) -> bool {
        !self.title.trim().is_empty() || !self.track_id.trim().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    pub start_time_ms: i64,
    pub end_time_ms: i64,
    pub text: String,
}

impl LyricWord {
    pub fn new(start_time_ms: i64, end_time_ms: i64, text: impl Into<String>) -> Self {
        Self {
            start_time_ms,
            end_time_ms,
            text: text.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub start_time_ms: i64,
    pub text: String,
    pub end_time_ms: Option<i64>,
    pub words: Option<Vec<LyricWord>>,
}

impl LyricLine {
    pub fn new(
        start_time_ms: i64,
        text: impl Into<String>,
        end_time_ms: Option<i64>,
        words: Option<Vec<LyricWord>>,
    ) -> Self {
        Self {
            start_time_ms,
            text: text.into(),
            end_time_ms,
            words,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsPayload {
    pub track_id: String,
    pub sync_type: String,
    pub provider: String,
    pub accent_hex: Option<String>,
    pub lines: Vec<LyricLine>,
}

impl LyricsPayload {
    pub fn is_synced(&self) -> bool {
        !self.lines.is_empty()
            && (self.sync_type.eq_ignore_ascii_case("LINE_SYNCED")
                || self.sync_type.eq_ignore_ascii_case("SYLLABLE_SYNCED")
                || self.sync_type.eq_ignore_ascii_case("WORD_SYNCED"))
    }

    pub fn has_lyrics(&self) -> bool {
        !self.sync_type.eq_ignore_ascii_case("NONE") && !self.lines.is_empty()
    }

    pub fn empty(track_id: impl Into<String>, provider: impl Into<String>) -> Self {
        Self {
            track_id: track_id.into(),
            sync_type: "NONE".to_string(),
            provider: provider.into(),
            accent_hex: None,
            lines: Vec::new(),
        }
    }
}

/// Persistent user configuration shared between `spotiisland-core` and `spotiisland-app`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub auto_follow_spotify: bool,
    pub auto_repair_spicetify: bool,
    pub hide_when_spotify_visible: bool,
    pub hide_in_fullscreen: bool,
    pub auto_collapse_on_deactivate: bool,
    pub translate_lyrics_vi: bool,
    pub translation_language: String,
    pub port: u16,
    pub custom_x_px: Option<i32>,
    pub custom_y_px: Option<i32>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_follow_spotify: true,
            auto_repair_spicetify: true,
            hide_when_spotify_visible: true,
            hide_in_fullscreen: true,
            auto_collapse_on_deactivate: false,
            translate_lyrics_vi: false,
            translation_language: "vi".to_string(),
            port: DEFAULT_BRIDGE_PORT,
            custom_x_px: None,
            custom_y_px: None,
        }
    }
}

impl AppSettings {
    pub fn has_custom_position(&self) -> bool {
        self.custom_x_px.is_some() && self.custom_y_px.is_some()
    }
}
