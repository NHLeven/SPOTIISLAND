using System.Globalization;
using System.Text.Json;
using System.Text.RegularExpressions;
using SpotiIsland.Core.Models;

namespace SpotiIsland.Core.Lyrics;

public static partial class LrcParser
{
    [GeneratedRegex(@"\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]", RegexOptions.Compiled)]
    private static partial Regex TimestampRegex();

    [GeneratedRegex(@"<(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?>", RegexOptions.Compiled)]
    private static partial Regex InlineWordTimestampRegex();

    public static IReadOnlyList<LyricLine> ParseLrc(string? lrcText)
    {
        if (string.IsNullOrWhiteSpace(lrcText))
        {
            return Array.Empty<LyricLine>();
        }

        var rawEntries = new List<(long StartMs, string Text, IReadOnlyList<LyricWord>? Words)>();
        var lines = lrcText.Replace("\r\n", "\n", StringComparison.Ordinal).Split('\n');

        foreach (var rawLine in lines)
        {
            if (string.IsNullOrWhiteSpace(rawLine))
            {
                continue;
            }

            var matches = TimestampRegex().Matches(rawLine);
            if (matches.Count == 0)
            {
                continue;
            }

            var afterLineTags = TimestampRegex().Replace(rawLine, string.Empty).Trim();
            var inlineWords = ParseInlineWordTags(afterLineTags);
            var cleanText = InlineWordTimestampRegex().Replace(afterLineTags, string.Empty).Trim();

            foreach (Match match in matches)
            {
                var startMs = ParseTimestampMatchMs(match);
                var wordsForEntry = matches.Count == 1 ? inlineWords : null;
                rawEntries.Add((startMs, cleanText, wordsForEntry));
            }
        }

        if (rawEntries.Count == 0)
        {
            return Array.Empty<LyricLine>();
        }

        rawEntries.Sort((a, b) => a.StartMs.CompareTo(b.StartMs));

        var result = new List<LyricLine>(rawEntries.Count);
        for (var i = 0; i < rawEntries.Count; i++)
        {
            var entry = rawEntries[i];
            if (string.IsNullOrWhiteSpace(entry.Text))
            {
                if (result.Count > 0 && result[^1].EndTimeMs is null && entry.StartMs > result[^1].StartTimeMs)
                {
                    result[^1] = result[^1] with { EndTimeMs = entry.StartMs };
                }

                continue;
            }

            long? endMs = null;
            for (var j = i + 1; j < rawEntries.Count; j++)
            {
                if (rawEntries[j].StartMs > entry.StartMs)
                {
                    endMs = rawEntries[j].StartMs;
                    break;
                }
            }

            var finalizedWords = FinalizeWordEndTimes(entry.Words, endMs);
            result.Add(new LyricLine(entry.StartMs, entry.Text, endMs, finalizedWords));
        }

        return result;
    }

    public static IReadOnlyList<LyricLine> ParsePlainLyrics(string? plainText)
    {
        if (string.IsNullOrWhiteSpace(plainText))
        {
            return Array.Empty<LyricLine>();
        }

        var result = new List<LyricLine>();
        var lines = plainText.Replace("\r\n", "\n", StringComparison.Ordinal).Split('\n');
        foreach (var rawLine in lines)
        {
            var trimmed = rawLine.Trim();
            if (!string.IsNullOrEmpty(trimmed))
            {
                result.Add(new LyricLine(-1, trimmed));
            }
        }

        return result;
    }

    public static LyricsPayload ParseSpotifyColorLyricsJson(string trackId, string? json)
    {
        if (string.IsNullOrWhiteSpace(json))
        {
            return LyricsPayload.Empty(trackId, "Spotify");
        }

        try
        {
            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;

            string? accentHex = null;
            if (root.TryGetProperty("colors", out var colorsEl) &&
                colorsEl.ValueKind == JsonValueKind.Object &&
                colorsEl.TryGetProperty("background", out var bgEl) &&
                TryReadLong(bgEl, out var bgValue))
            {
                var rgb = unchecked((uint)(int)bgValue) & 0x00FFFFFFu;
                if (rgb != 0)
                {
                    accentHex = $"#{rgb:X6}";
                }
            }

            if (!root.TryGetProperty("lyrics", out var lyricsEl) ||
                lyricsEl.ValueKind != JsonValueKind.Object)
            {
                return LyricsPayload.Empty(trackId, "Spotify");
            }

            var syncType = lyricsEl.TryGetProperty("syncType", out var syncTypeEl) &&
                           syncTypeEl.ValueKind == JsonValueKind.String
                ? syncTypeEl.GetString() ?? "UNSYNCED"
                : "UNSYNCED";

            if (!lyricsEl.TryGetProperty("lines", out var linesEl) ||
                linesEl.ValueKind != JsonValueKind.Array)
            {
                return LyricsPayload.Empty(trackId, "Spotify");
            }

            var isSynced =
                string.Equals(syncType, "LINE_SYNCED", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(syncType, "SYLLABLE_SYNCED", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(syncType, "WORD_SYNCED", StringComparison.OrdinalIgnoreCase);
            var parsedRaw = new List<(long StartMs, string Text, long? EndMs, IReadOnlyList<LyricWord>? Words)>();

            foreach (var item in linesEl.EnumerateArray())
            {
                var rawWordsText = item.TryGetProperty("words", out var wordsEl) && wordsEl.ValueKind == JsonValueKind.String
                    ? wordsEl.GetString() ?? string.Empty
                    : string.Empty;
                var wordsText = rawWordsText.Trim();

                long startMs = -1;
                if (isSynced && item.TryGetProperty("startTimeMs", out var startEl) && TryReadLong(startEl, out var parsedStart))
                {
                    startMs = Math.Max(0, parsedStart);
                }

                long? endMs = null;
                if (isSynced && item.TryGetProperty("endTimeMs", out var endEl) && TryReadLong(endEl, out var parsedEnd) && parsedEnd > 0)
                {
                    endMs = parsedEnd;
                }

                IReadOnlyList<LyricWord>? lineWords = null;
                if (isSynced && !string.IsNullOrEmpty(wordsText) &&
                    item.TryGetProperty("syllables", out var syllablesEl) &&
                    syllablesEl.ValueKind == JsonValueKind.Array)
                {
                    lineWords = ParseSpotifySyllables(rawWordsText, syllablesEl);
                }

                parsedRaw.Add((startMs, wordsText, endMs, lineWords));
            }

            if (isSynced)
            {
                parsedRaw.Sort((a, b) => a.StartMs.CompareTo(b.StartMs));
            }

            var finalLines = new List<LyricLine>(parsedRaw.Count);
            for (var i = 0; i < parsedRaw.Count; i++)
            {
                var entry = parsedRaw[i];
                if (string.IsNullOrWhiteSpace(entry.Text))
                {
                    if (isSynced && finalLines.Count > 0 && finalLines[^1].EndTimeMs is null && entry.StartMs > finalLines[^1].StartTimeMs)
                    {
                        finalLines[^1] = finalLines[^1] with { EndTimeMs = entry.StartMs };
                    }

                    continue;
                }

                var endMs = entry.EndMs;
                if (isSynced && endMs is null)
                {
                    for (var j = i + 1; j < parsedRaw.Count; j++)
                    {
                        if (parsedRaw[j].StartMs > entry.StartMs)
                        {
                            endMs = parsedRaw[j].StartMs;
                            break;
                        }
                    }
                }

                var finalizedWords = FinalizeWordEndTimes(entry.Words, endMs);
                finalLines.Add(new LyricLine(isSynced ? entry.StartMs : -1, entry.Text, endMs, finalizedWords));
            }

            if (finalLines.Count == 0)
            {
                return LyricsPayload.Empty(trackId, "Spotify");
            }

            var normalizedSyncType = isSynced
                ? (string.Equals(syncType, "SYLLABLE_SYNCED", StringComparison.OrdinalIgnoreCase) ? "SYLLABLE_SYNCED" : "LINE_SYNCED")
                : "UNSYNCED";

            return new LyricsPayload(
                trackId,
                normalizedSyncType,
                "Spotify",
                accentHex,
                finalLines);
        }
        catch (JsonException)
        {
            return LyricsPayload.Empty(trackId, "Spotify");
        }
    }

    private static IReadOnlyList<LyricWord>? ParseInlineWordTags(string lineBody)
    {
        var matches = InlineWordTimestampRegex().Matches(lineBody);
        if (matches.Count == 0)
        {
            return null;
        }

        var words = new List<LyricWord>(matches.Count);
        for (var i = 0; i < matches.Count; i++)
        {
            var m = matches[i];
            var startMs = ParseTimestampMatchMs(m);
            var textStart = m.Index + m.Length;
            var textEnd = i + 1 < matches.Count ? matches[i + 1].Index : lineBody.Length;
            var seg = lineBody[textStart..textEnd];
            if (string.IsNullOrWhiteSpace(seg))
            {
                continue;
            }

            var endMs = i + 1 < matches.Count ? ParseTimestampMatchMs(matches[i + 1]) : startMs + 450;
            words.Add(new LyricWord(startMs, Math.Max(startMs + 40, endMs), seg));
        }

        return words.Count > 0 ? words : null;
    }

    private static IReadOnlyList<LyricWord>? ParseSpotifySyllables(string lineText, JsonElement syllablesEl)
    {
        var raw = new List<(long StartMs, long? EndMs, string Text)>();
        var cursor = 0;

        foreach (var syl in syllablesEl.EnumerateArray())
        {
            if (!syl.TryGetProperty("startTimeMs", out var startEl) || !TryReadLong(startEl, out var startMs))
            {
                continue;
            }

            var numChars = syl.TryGetProperty("numChars", out var numEl) && TryReadLong(numEl, out var count)
                ? (int)Math.Max(0, count)
                : 0;

            if (numChars <= 0 || cursor >= lineText.Length)
            {
                continue;
            }

            var take = Math.Min(numChars, lineText.Length - cursor);
            var text = lineText.Substring(cursor, take);
            cursor += take;

            long? endMs = syl.TryGetProperty("endTimeMs", out var endEl) && TryReadLong(endEl, out var e) && e > startMs
                ? e
                : null;

            if (!string.IsNullOrEmpty(text))
            {
                raw.Add((Math.Max(0, startMs), endMs, text));
            }
        }

        if (raw.Count == 0)
        {
            return null;
        }

        var result = new List<LyricWord>(raw.Count);
        for (var i = 0; i < raw.Count; i++)
        {
            var cur = raw[i];
            var endMs = cur.EndMs ?? (i + 1 < raw.Count ? raw[i + 1].StartMs : cur.StartMs + 450);
            result.Add(new LyricWord(cur.StartMs, Math.Max(cur.StartMs + 40, endMs), cur.Text));
        }

        return result;
    }

    private static IReadOnlyList<LyricWord>? FinalizeWordEndTimes(IReadOnlyList<LyricWord>? words, long? lineEndMs)
    {
        if (words is null || words.Count == 0)
        {
            return null;
        }

        if (!lineEndMs.HasValue || lineEndMs.Value <= words[^1].StartTimeMs)
        {
            return words;
        }

        var list = words.ToList();
        var last = list[^1];
        list[^1] = last with { EndTimeMs = Math.Max(last.StartTimeMs + 40, Math.Min(lineEndMs.Value, last.StartTimeMs + 2500)) };
        return list;
    }

    private static long ParseTimestampMatchMs(Match match)
    {
        var minutes = long.Parse(match.Groups[1].Value, CultureInfo.InvariantCulture);
        var seconds = long.Parse(match.Groups[2].Value, CultureInfo.InvariantCulture);
        long millis = 0;

        if (match.Groups[3].Success)
        {
            var frac = match.Groups[3].Value;
            millis = frac.Length switch
            {
                1 => long.Parse(frac, CultureInfo.InvariantCulture) * 100,
                2 => long.Parse(frac, CultureInfo.InvariantCulture) * 10,
                _ => long.Parse(frac[..3], CultureInfo.InvariantCulture)
            };
        }

        return (minutes * 60_000) + (seconds * 1_000) + millis;
    }

    private static bool TryReadLong(JsonElement element, out long value)
    {
        switch (element.ValueKind)
        {
            case JsonValueKind.Number:
                return element.TryGetInt64(out value);
            case JsonValueKind.String:
                return long.TryParse(element.GetString(), NumberStyles.Integer, CultureInfo.InvariantCulture, out value);
            default:
                value = 0;
                return false;
        }
    }
}
