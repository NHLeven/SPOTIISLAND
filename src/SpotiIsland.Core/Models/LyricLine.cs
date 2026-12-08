namespace SpotiIsland.Core.Models;

public sealed record LyricWord(long StartTimeMs, long EndTimeMs, string Text);

public sealed record LyricLine(
    long StartTimeMs,
    string Text,
    long? EndTimeMs = null,
    IReadOnlyList<LyricWord>? Words = null);
