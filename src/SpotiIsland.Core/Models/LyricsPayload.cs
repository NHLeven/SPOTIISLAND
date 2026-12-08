namespace SpotiIsland.Core.Models;

public sealed record LyricsPayload(
    string TrackId,
    string SyncType,
    string Provider,
    string? AccentHex,
    IReadOnlyList<LyricLine> Lines)
{
    public bool IsSynced =>
        Lines.Count > 0 &&
        (string.Equals(SyncType, "LINE_SYNCED", StringComparison.OrdinalIgnoreCase) ||
         string.Equals(SyncType, "SYLLABLE_SYNCED", StringComparison.OrdinalIgnoreCase) ||
         string.Equals(SyncType, "WORD_SYNCED", StringComparison.OrdinalIgnoreCase));

    public bool HasLyrics =>
        !string.Equals(SyncType, "NONE", StringComparison.OrdinalIgnoreCase) &&
        Lines.Count > 0;

    public static LyricsPayload Empty(string trackId, string provider = "None") =>
        new(trackId, "NONE", provider, null, Array.Empty<LyricLine>());
}
