using SpotiIsland.Core.Lyrics;
using SpotiIsland.Core.Models;

namespace SpotiIsland.Core.Tests;

public class LyricsSyncEngineTests
{
    [Fact]
    public void GetInterpolatedPositionMs_InterpolatesWhenPlayingAndClampsToDuration()
    {
        var state = new PlayerState
        {
            Connected = true,
            IsPlaying = true,
            PositionMs = 10_000,
            DurationMs = 20_000,
            TimestampMs = 1_000_000
        };

        Assert.Equal(12_500, LyricsSyncEngine.GetInterpolatedPositionMs(state, 1_002_500));
        Assert.Equal(20_000, LyricsSyncEngine.GetInterpolatedPositionMs(state, 1_015_000));
    }

    [Fact]
    public void GetInterpolatedPositionMs_DoesNotAdvanceWhenPaused()
    {
        var state = new PlayerState
        {
            Connected = true,
            IsPlaying = false,
            PositionMs = 10_000,
            DurationMs = 20_000,
            TimestampMs = 1_000_000
        };

        Assert.Equal(10_000, LyricsSyncEngine.GetInterpolatedPositionMs(state, 1_005_000));
    }

    [Fact]
    public void FindActiveLineIndex_BinarySearchHandlesBoundariesAndLeadOffset()
    {
        var lines = new List<LyricLine>
        {
            new(5_000, "First"),
            new(10_000, "Second"),
            new(20_000, "Third")
        };

        Assert.Equal(-1, LyricsSyncEngine.FindActiveLineIndex(lines, 4_000, leadOffsetMs: 120));
        Assert.Equal(0, LyricsSyncEngine.FindActiveLineIndex(lines, 4_880, leadOffsetMs: 120));
        Assert.Equal(0, LyricsSyncEngine.FindActiveLineIndex(lines, 9_500, leadOffsetMs: 120));
        Assert.Equal(1, LyricsSyncEngine.FindActiveLineIndex(lines, 10_000, leadOffsetMs: 120));
        Assert.Equal(2, LyricsSyncEngine.FindActiveLineIndex(lines, 25_000, leadOffsetMs: 120));
    }

    [Fact]
    public void FindActiveLineIndex_ReturnsMinusOneForUnsyncedLyrics()
    {
        var lines = new List<LyricLine>
        {
            new(-1, "Unsynced A"),
            new(-1, "Unsynced B")
        };

        Assert.Equal(-1, LyricsSyncEngine.FindActiveLineIndex(lines, 15_000));
    }
}
