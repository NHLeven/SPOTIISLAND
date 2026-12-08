using System.Text.RegularExpressions;
using SpotiIsland.Core.Models;

namespace SpotiIsland.Core.Lyrics;

public static partial class LyricWordTimingEngine
{
    [GeneratedRegex(@"\S+\s*", RegexOptions.Compiled)]
    private static partial Regex WordTokenRegex();

    public static IReadOnlyList<LyricWord> BuildWordTimings(
        LyricLine line,
        long fallbackDurationMs = 3200)
    {
        ArgumentNullException.ThrowIfNull(line);

        if (line.Words is { Count: > 0 })
        {
            return line.Words;
        }

        if (line.StartTimeMs < 0 || string.IsNullOrWhiteSpace(line.Text))
        {
            return Array.Empty<LyricWord>();
        }

        var matches = WordTokenRegex().Matches(line.Text);
        if (matches.Count == 0)
        {
            return Array.Empty<LyricWord>();
        }

        var rawGap = line.EndTimeMs.HasValue && line.EndTimeMs.Value > line.StartTimeMs
            ? line.EndTimeMs.Value - line.StartTimeMs
            : fallbackDurationMs;

        var maxSensibleMs = Math.Max(2200L, line.Text.Length * 145L);
        var effectiveMs = Math.Clamp(rawGap, 550L, maxSensibleMs);

        var weights = new double[matches.Count];
        var totalWeight = 0.0;

        for (var i = 0; i < matches.Count; i++)
        {
            var token = matches[i].Value;
            var trimmed = token.Trim();
            var w = trimmed.Length + 1.4;
            if (trimmed.Length > 0 && IsPunctuationPause(trimmed[^1]))
            {
                w += 1.2;
            }

            weights[i] = w;
            totalWeight += w;
        }

        var result = new List<LyricWord>(matches.Count);
        var cursorMs = (double)line.StartTimeMs;
        var lineEndMs = line.StartTimeMs + effectiveMs;

        for (var i = 0; i < matches.Count; i++)
        {
            var wordStart = (long)Math.Round(cursorMs);
            cursorMs += effectiveMs * (weights[i] / totalWeight);
            var wordEnd = i == matches.Count - 1
                ? lineEndMs
                : Math.Max(wordStart + 40, (long)Math.Round(cursorMs));

            result.Add(new LyricWord(wordStart, wordEnd, matches[i].Value));
        }

        return result;
    }

    public static double ComputeWordProgress(LyricWord word, long positionMs)
    {
        ArgumentNullException.ThrowIfNull(word);

        if (positionMs <= word.StartTimeMs)
        {
            return 0.0;
        }

        if (positionMs >= word.EndTimeMs)
        {
            return 1.0;
        }

        var span = word.EndTimeMs - word.StartTimeMs;
        if (span <= 0)
        {
            return 1.0;
        }

        return Math.Clamp((double)(positionMs - word.StartTimeMs) / span, 0.0, 1.0);
    }

    public static int EstimateSyllableCount(string? text)
    {
        if (string.IsNullOrWhiteSpace(text))
        {
            return 0;
        }

        var matches = WordTokenRegex().Matches(text);
        if (matches.Count == 0)
        {
            return 0;
        }

        var total = 0;
        for (var i = 0; i < matches.Count; i++)
        {
            var token = matches[i].Value.Trim();
            if (token.Length == 0)
            {
                continue;
            }

            var syllablesInWord = 0;
            var inVowelCluster = false;

            foreach (var ch in token)
            {
                if (IsCjkOrSyllabicChar(ch))
                {
                    syllablesInWord++;
                    inVowelCluster = false;
                }
                else if (IsLatinVowel(ch))
                {
                    if (!inVowelCluster)
                    {
                        syllablesInWord++;
                        inVowelCluster = true;
                    }
                }
                else
                {
                    inVowelCluster = false;
                }
            }

            total += Math.Max(1, syllablesInWord);
        }

        return total;
    }

    private static bool IsLatinVowel(char ch)
    {
        var lower = char.ToLowerInvariant(ch);
        if (lower is 'a' or 'e' or 'i' or 'o' or 'u' or 'y')
        {
            return true;
        }

        // Handle Vietnamese and accented Latin vowels across Unicode blocks
        return lower is (>= '\u00C0' and <= '\u00FF' and not '\u00D7' and not '\u00F7' and not '\u00DF')
            or (>= '\u0102' and <= '\u0103')
            or (>= '\u0128' and <= '\u0129')
            or (>= '\u0168' and <= '\u0169')
            or (>= '\u01A0' and <= '\u01B0')
            or (>= '\u1EA0' and <= '\u1EF9');
    }

    private static bool IsCjkOrSyllabicChar(char ch) =>
        ch is (>= '\u3040' and <= '\u30FF')
           or (>= '\u4E00' and <= '\u9FFF')
           or (>= '\uAC00' and <= '\uD7AF');

    private static bool IsPunctuationPause(char ch) =>
        ch is ',' or '.' or '!' or '?' or ';' or ':';
}
