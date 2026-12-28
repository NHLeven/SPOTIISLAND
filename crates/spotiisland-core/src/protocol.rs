use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::models::{LyricLine, LyricWord, LyricsPayload, PlayerState, SyncSource};

/// Exact action strings understood by `spicetify-extension/spoti-island-bridge.js`.
pub mod actions {
    pub const TOGGLE_PLAY: &str = "toggle_play";
    pub const PLAY: &str = "play";
    pub const PAUSE: &str = "pause";
    pub const NEXT: &str = "next";
    pub const PREV: &str = "prev";
    pub const SEEK: &str = "seek";
    pub const SET_VOLUME: &str = "set_volume";
    pub const VOLUME_DELTA: &str = "volume_delta";
    pub const TOGGLE_MUTE: &str = "toggle_mute";
    pub const TOGGLE_LIKE: &str = "toggle_like";
    pub const TOGGLE_SHUFFLE: &str = "toggle_shuffle";
    pub const CYCLE_REPEAT: &str = "cycle_repeat";
    pub const REQUEST_LYRICS: &str = "request_lyrics";
    pub const REQUEST_STATE: &str = "request_state";
}

/// High-level typed commands that serialize to the exact wire format expected by
/// `spicetify-extension/spoti-island-bridge.js`.
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeCommand {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    Seek { position_ms: i64 },
    SetVolume { volume: f64 },
    VolumeDelta { delta: f64 },
    ToggleMute,
    ToggleLike,
    ToggleShuffle,
    CycleRepeat,
    RequestLyrics { track_id: String },
    RequestState,
}

impl BridgeCommand {
    pub fn to_command_message(&self) -> CommandMessage {
        match self {
            Self::PlayPause => CommandMessage::simple(actions::TOGGLE_PLAY),
            Self::Play => CommandMessage::simple(actions::PLAY),
            Self::Pause => CommandMessage::simple(actions::PAUSE),
            Self::Next => CommandMessage::simple(actions::NEXT),
            Self::Previous => CommandMessage::simple(actions::PREV),
            Self::Seek { position_ms } => CommandMessage::seek(*position_ms),
            Self::SetVolume { volume } => CommandMessage::set_volume(*volume),
            Self::VolumeDelta { delta } => CommandMessage::volume_delta(*delta),
            Self::ToggleMute => CommandMessage::simple(actions::TOGGLE_MUTE),
            Self::ToggleLike => CommandMessage::simple(actions::TOGGLE_LIKE),
            Self::ToggleShuffle => CommandMessage::simple(actions::TOGGLE_SHUFFLE),
            Self::CycleRepeat => CommandMessage::simple(actions::CYCLE_REPEAT),
            Self::RequestLyrics { track_id } => CommandMessage::request_lyrics(track_id.clone()),
            Self::RequestState => CommandMessage::simple(actions::REQUEST_STATE),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandMessage {
    #[serde(rename = "type", default = "default_command_type")]
    pub msg_type: String,
    #[serde(default)]
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_id: Option<String>,
}

fn default_command_type() -> String {
    "command".to_string()
}

impl CommandMessage {
    pub fn simple(action: impl Into<String>) -> Self {
        Self {
            msg_type: default_command_type(),
            action: action.into(),
            position_ms: None,
            volume: None,
            delta: None,
            track_id: None,
        }
    }

    pub fn seek(position_ms: i64) -> Self {
        Self {
            msg_type: default_command_type(),
            action: actions::SEEK.to_string(),
            position_ms: Some(position_ms.max(0)),
            volume: None,
            delta: None,
            track_id: None,
        }
    }

    pub fn set_volume(volume: f64) -> Self {
        Self {
            msg_type: default_command_type(),
            action: actions::SET_VOLUME.to_string(),
            position_ms: None,
            volume: Some(volume.clamp(0.0, 1.0)),
            delta: None,
            track_id: None,
        }
    }

    pub fn volume_delta(delta: f64) -> Self {
        Self {
            msg_type: default_command_type(),
            action: actions::VOLUME_DELTA.to_string(),
            position_ms: None,
            volume: None,
            delta: Some(delta),
            track_id: None,
        }
    }

    pub fn request_lyrics(track_id: impl Into<String>) -> Self {
        Self {
            msg_type: default_command_type(),
            action: actions::REQUEST_LYRICS.to_string(),
            position_ms: None,
            volume: None,
            delta: None,
            track_id: Some(track_id.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloMessage {
    #[serde(rename = "type", default = "default_hello_type")]
    pub msg_type: String,
    #[serde(default)]
    pub client: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
}

fn default_hello_type() -> String {
    "hello".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StateMessage {
    #[serde(rename = "type", default = "default_state_type")]
    pub msg_type: String,
    #[serde(default)]
    pub track_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub art_url: String,
    #[serde(default)]
    pub is_playing: bool,
    #[serde(default)]
    pub position_ms: i64,
    #[serde(default)]
    pub duration_ms: i64,
    #[serde(default = "default_volume")]
    pub volume: f64,
    #[serde(default)]
    pub is_muted: bool,
    #[serde(default)]
    pub is_liked: bool,
    #[serde(default)]
    pub is_shuffle: bool,
    #[serde(default)]
    pub repeat_mode: i32,
    #[serde(default)]
    pub timestamp_ms: i64,
}

fn default_state_type() -> String {
    "state".to_string()
}

fn default_volume() -> f64 {
    1.0
}

impl StateMessage {
    pub fn to_player_state(&self, fallback_timestamp_ms: i64) -> PlayerState {
        PlayerState {
            connected: true,
            source: SyncSource::Spicetify,
            track_id: self.track_id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            art_url: self.art_url.clone(),
            art_bytes: None,
            is_playing: self.is_playing,
            position_ms: self.position_ms.max(0),
            duration_ms: self.duration_ms.max(0),
            volume: if self.volume.is_finite() {
                self.volume.clamp(0.0, 1.0)
            } else {
                1.0
            },
            is_muted: self.is_muted,
            is_liked: self.is_liked,
            is_shuffle: self.is_shuffle,
            repeat_mode: self.repeat_mode.clamp(0, 2) as u8,
            timestamp_ms: if self.timestamp_ms > 0 {
                self.timestamp_ms
            } else {
                fallback_timestamp_ms
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWordDto {
    #[serde(default)]
    pub start_time_ms: i64,
    #[serde(default)]
    pub end_time_ms: i64,
    #[serde(default)]
    pub text: String,
}

/// Accepts either an array of [`LyricWordDto`] or any non-array value (such as Spotify's
/// string `"words"` field) without failing deserialization.
fn deserialize_flexible_word_list<'de, D>(
    deserializer: D,
) -> Result<Option<Vec<LyricWordDto>>, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    match val {
        Some(Value::Array(items)) => {
            let mut words = Vec::with_capacity(items.len());
            for item in items {
                if let Ok(dto) = serde_json::from_value::<LyricWordDto>(item) {
                    words.push(dto);
                }
            }
            if words.is_empty() {
                Ok(None)
            } else {
                Ok(Some(words))
            }
        }
        _ => Ok(None),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLineDto {
    #[serde(default)]
    pub start_time_ms: i64,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub end_time_ms: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_flexible_word_list")]
    pub words: Option<Vec<LyricWordDto>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsMessage {
    #[serde(rename = "type", default = "default_lyrics_type")]
    pub msg_type: String,
    #[serde(default)]
    pub track_id: String,
    #[serde(default = "default_sync_type")]
    pub sync_type: String,
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default)]
    pub accent_hex: Option<String>,
    #[serde(default)]
    pub lines: Option<Vec<LyricLineDto>>,
}

fn default_lyrics_type() -> String {
    "lyrics".to_string()
}

fn default_sync_type() -> String {
    "NONE".to_string()
}

fn default_provider() -> String {
    "Spotify".to_string()
}

impl LyricsMessage {
    pub fn to_lyrics_payload(&self) -> LyricsPayload {
        let lines = match &self.lines {
            Some(list) if !list.is_empty() => list
                .iter()
                .map(|l| {
                    let words = l.words.as_ref().filter(|w| !w.is_empty()).map(|ws| {
                        ws.iter()
                            .map(|w| LyricWord::new(w.start_time_ms, w.end_time_ms, w.text.clone()))
                            .collect()
                    });
                    LyricLine::new(l.start_time_ms, l.text.clone(), l.end_time_ms, words)
                })
                .collect(),
            _ => Vec::new(),
        };

        let sync_type = if self.sync_type.trim().is_empty() {
            "NONE".to_string()
        } else {
            self.sync_type.clone()
        };

        let provider = if self.provider.trim().is_empty() {
            "Spotify".to_string()
        } else {
            self.provider.clone()
        };

        LyricsPayload {
            track_id: self.track_id.clone(),
            sync_type,
            provider,
            accent_hex: self.accent_hex.clone(),
            lines,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PingMessage {
    #[serde(rename = "type", default = "default_ping_type")]
    pub msg_type: String,
    #[serde(default)]
    pub timestamp_ms: i64,
}

fn default_ping_type() -> String {
    "ping".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PongMessage {
    #[serde(rename = "type", default = "default_pong_type")]
    pub msg_type: String,
    #[serde(default)]
    pub timestamp_ms: i64,
}

fn default_pong_type() -> String {
    "pong".to_string()
}

#[derive(Debug, Clone, PartialEq)]
pub enum IncomingMessage {
    Hello(HelloMessage),
    State(StateMessage),
    Lyrics(LyricsMessage),
    Ping(PingMessage),
    Pong(PongMessage),
    Unknown(String),
}

#[derive(Deserialize)]
struct BridgeEnvelope {
    #[serde(rename = "type", default)]
    msg_type: String,
}

/// Parses an incoming JSON text frame from the Spicetify WebSocket bridge.
pub fn parse_incoming(json: &str) -> Option<IncomingMessage> {
    if json.trim().is_empty() {
        return None;
    }

    let envelope: BridgeEnvelope = serde_json::from_str(json).ok()?;
    let kind = envelope.msg_type.trim();
    if kind.is_empty() {
        return None;
    }

    match kind.to_ascii_lowercase().as_str() {
        "hello" => serde_json::from_str::<HelloMessage>(json)
            .ok()
            .map(IncomingMessage::Hello),
        "state" => serde_json::from_str::<StateMessage>(json)
            .ok()
            .map(IncomingMessage::State),
        "lyrics" => serde_json::from_str::<LyricsMessage>(json)
            .ok()
            .map(IncomingMessage::Lyrics),
        "ping" => serde_json::from_str::<PingMessage>(json)
            .ok()
            .map(IncomingMessage::Ping),
        "pong" => serde_json::from_str::<PongMessage>(json)
            .ok()
            .map(IncomingMessage::Pong),
        _ => Some(IncomingMessage::Unknown(kind.to_string())),
    }
}

pub fn serialize_command(command: &BridgeCommand) -> String {
    serialize_command_message(&command.to_command_message())
}

pub fn serialize_command_message(command: &CommandMessage) -> String {
    serde_json::to_string(command).unwrap_or_else(|_| "{}".to_string())
}

pub fn serialize_ping(timestamp_ms: i64) -> String {
    serde_json::to_string(&PingMessage {
        msg_type: "ping".to_string(),
        timestamp_ms,
    })
    .unwrap_or_else(|_| "{}".to_string())
}

pub fn serialize_pong(timestamp_ms: i64) -> String {
    serde_json::to_string(&PongMessage {
        msg_type: "pong".to_string(),
        timestamp_ms,
    })
    .unwrap_or_else(|_| "{}".to_string())
}
