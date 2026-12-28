use crate::models::{LyricLine, PlayerState};

pub const DEFAULT_LEAD_OFFSET_MS: i64 = 60;

/// Interpolates the current playback position using `state.timestamp_ms` and `now_utc_ms`,
/// clamping cleanly to `state.duration_ms` when known.
pub fn get_interpolated_position_ms(state: Option<&PlayerState>, now_utc_ms: i64) -> i64 {
    let Some(state) = state else {
        return 0;
    };

    let max_duration = if state.duration_ms > 0 {
        state.duration_ms
    } else {
        i64::MAX
    };
    let base_position = state.position_ms.max(0);

    if !state.is_playing || state.timestamp_ms <= 0 {
        return base_position.min(max_duration);
    }

    let elapsed = (now_utc_ms - state.timestamp_ms).max(0);
    let estimated = base_position.saturating_add(elapsed);
    estimated.min(max_duration)
}

/// Binary-searches sorted synced lyrics to find the active line index at `position_ms + lead_offset_ms`.
///
/// Returns `None` if lyrics are empty, unsynced (`start_time_ms < 0`), or playback is before the first line.
pub fn find_active_line_index(
    lines: &[LyricLine],
    position_ms: i64,
    lead_offset_ms: i64,
) -> Option<usize> {
    if lines.is_empty() || lines[0].start_time_ms < 0 {
        return None;
    }

    let target = position_ms.saturating_add(lead_offset_ms);
    if target < lines[0].start_time_ms {
        return None;
    }

    let mut low: usize = 0;
    let mut high: usize = lines.len() - 1;
    let mut best: Option<usize> = None;

    while low <= high {
        let mid = low + ((high - low) / 2);
        let line_start = lines[mid].start_time_ms;

        if line_start < 0 {
            if mid == 0 {
                break;
            }
            high = mid - 1;
            continue;
        }

        if line_start <= target {
            best = Some(mid);
            low = mid + 1;
        } else {
            if mid == 0 {
                break;
            }
            high = mid - 1;
        }
    }

    best
}
