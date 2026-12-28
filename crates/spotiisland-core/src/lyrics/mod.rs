pub mod lrc_parser;
pub mod lrclib;
pub mod sync_engine;
pub mod translator;
pub mod vocal_tracker;
pub mod word_timing;

pub use lrc_parser::{parse_lrc, parse_plain_lyrics, parse_spotify_color_lyrics_json};
pub use lrclib::LrclibClient;
pub use sync_engine::{
    find_active_line_index, get_interpolated_position_ms, DEFAULT_LEAD_OFFSET_MS,
};
pub use translator::LyricTranslatorClient;
pub use vocal_tracker::VocalKaraokeTracker;
pub use word_timing::{
    build_word_timings, compute_word_progress, estimate_syllable_count,
    DEFAULT_FALLBACK_DURATION_MS,
};
