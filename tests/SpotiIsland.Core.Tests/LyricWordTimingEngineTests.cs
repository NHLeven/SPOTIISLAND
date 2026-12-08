using SpotiIsland.Core.Lyrics;
using SpotiIsland.Core.Models;

namespace SpotiIsland.Core.Tests;

public class LyricWordTimingEngineTests
{
    [Fact]
    public void BuildWordTimings_UsesExplicitWordsWhenPresent()
    {
        var explicitWords = new List<LyricWord>
        {
            new(1000, 1400, "Em "),
            new(1400, 2000, "ơi")
        };
        var line = new LyricLine(1000, "Em ơi", 2000, explicitWords);

        var result = LyricWordTimingEngine.BuildWordTimings(line);
        Assert.Same(explicitWords, result);
    }

    [Fact]
    public void BuildWordTimings_DistributesAndCapsLongInstrumentalGap()
    {
        var line = new LyricLine(10_000, "Hello, world today", 60_000);
        var words = LyricWordTimingEngine.BuildWordTimings(line);

        Assert.Equal(3, words.Count);
        Assert.Equal("Hello, ", words[0].Text);
        Assert.Equal("world ", words[1].Text);
        Assert.Equal("today", words[2].Text);

        Assert.Equal(10_000, words[0].StartTimeMs);
        // Gap should be capped well below 50 seconds (max ~18*145 = 2610ms)
        Assert.True(words[^1].EndTimeMs <= 14_000, $"Expected capped end time, got {words[^1].EndTimeMs}");
        Assert.True(words[0].EndTimeMs <= words[1].StartTimeMs + 1);
        Assert.True(words[1].EndTimeMs <= words[2].StartTimeMs + 1);
    }

    [Fact]
    public void ComputeWordProgress_ReturnsSmoothClampedProgress()
    {
        var word = new LyricWord(1000, 2000, "Hello");

        Assert.Equal(0.0, LyricWordTimingEngine.ComputeWordProgress(word, 500));
        Assert.Equal(0.0, LyricWordTimingEngine.ComputeWordProgress(word, 1000));
        Assert.Equal(0.5, LyricWordTimingEngine.ComputeWordProgress(word, 1500), 3);
        Assert.Equal(1.0, LyricWordTimingEngine.ComputeWordProgress(word, 2000));
        Assert.Equal(1.0, LyricWordTimingEngine.ComputeWordProgress(word, 2500));
    }
}
