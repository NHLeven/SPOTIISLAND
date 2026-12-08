using SpotiIsland.Core.Models;

namespace SpotiIsland.Core.Lyrics;

public static class LyricsSyncEngine
{
    public static long GetInterpolatedPositionMs(PlayerState? state, long nowUtcMs)
    {
        if (state is null)
        {
            return 0;
        }

        var maxDuration = state.DurationMs > 0 ? state.DurationMs : long.MaxValue;
        var basePosition = Math.Max(0, state.PositionMs);

        if (!state.IsPlaying || state.TimestampMs <= 0)
        {
            return Math.Min(basePosition, maxDuration);
        }

        var elapsed = Math.Max(0, nowUtcMs - state.TimestampMs);
        var estimated = basePosition + elapsed;
        return Math.Min(estimated, maxDuration);
    }

    public static int FindActiveLineIndex(
        IReadOnlyList<LyricLine>? lines,
        long positionMs,
        long leadOffsetMs = 60)
    {
        if (lines is null || lines.Count == 0)
        {
            return -1;
        }

        if (lines[0].StartTimeMs < 0)
        {
            // Unsynced lyrics have StartTimeMs = -1.
            return -1;
        }

        var target = positionMs + leadOffsetMs;
        if (target < lines[0].StartTimeMs)
        {
            return -1;
        }

        var low = 0;
        var high = lines.Count - 1;
        var best = -1;

        while (low <= high)
        {
            var mid = low + ((high - low) / 2);
            var lineStart = lines[mid].StartTimeMs;

            if (lineStart < 0)
            {
                high = mid - 1;
                continue;
            }

            if (lineStart <= target)
            {
                best = mid;
                low = mid + 1;
            }
            else
            {
                high = mid - 1;
            }
        }

        return best;
    }
}
