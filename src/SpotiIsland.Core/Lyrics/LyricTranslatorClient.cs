using System.Collections.Concurrent;
using System.Text;
using System.Text.Json;

namespace SpotiIsland.Core.Lyrics;

public sealed class LyricTranslatorClient : IDisposable
{
    private readonly HttpClient _httpClient;
    private readonly bool _ownsHttpClient;
    private readonly ConcurrentDictionary<string, string?> _lineCache = new(StringComparer.Ordinal);

    public LyricTranslatorClient(HttpClient? httpClient = null)
    {
        if (httpClient is null)
        {
            _httpClient = new HttpClient
            {
                Timeout = TimeSpan.FromSeconds(6)
            };
            _httpClient.DefaultRequestHeaders.UserAgent.ParseAdd("Mozilla/5.0 (Windows NT 10.0; Win64; x64) SpotiIsland/1.0");
            _ownsHttpClient = true;
        }
        else
        {
            _httpClient = httpClient;
            _ownsHttpClient = false;
        }
    }

    public async Task<IReadOnlyList<string?>> TranslateBatchAsync(
        IReadOnlyList<string> lines,
        string targetLang = "vi",
        CancellationToken ct = default)
    {
        if (lines.Count == 0)
        {
            return Array.Empty<string?>();
        }

        var results = new string?[lines.Count];
        var uncachedIndices = new List<int>();

        for (var i = 0; i < lines.Count; i++)
        {
            var src = lines[i]?.Trim() ?? string.Empty;
            if (string.IsNullOrWhiteSpace(src))
            {
                results[i] = null;
                continue;
            }

            var cacheKey = BuildCacheKey(targetLang, src);
            if (_lineCache.TryGetValue(cacheKey, out var cached))
            {
                results[i] = cached;
            }
            else
            {
                uncachedIndices.Add(i);
            }
        }

        if (uncachedIndices.Count == 0)
        {
            return results;
        }

        const int chunkSize = 20;
        for (var offset = 0; offset < uncachedIndices.Count; offset += chunkSize)
        {
            ct.ThrowIfCancellationRequested();

            var count = Math.Min(chunkSize, uncachedIndices.Count - offset);
            var batchIndices = uncachedIndices.GetRange(offset, count);
            var batchTexts = batchIndices.Select(idx => lines[idx].Trim()).ToList();

            var translatedChunk = await TranslateRawBatchOrFallbackAsync(batchTexts, targetLang, ct).ConfigureAwait(false);
            for (var k = 0; k < batchIndices.Count; k++)
            {
                var origIdx = batchIndices[k];
                var orig = lines[origIdx].Trim();
                var rawTrans = k < translatedChunk.Count ? translatedChunk[k] : null;
                var normalized = NormalizeTranslation(orig, rawTrans);

                results[origIdx] = normalized;
                if (rawTrans is not null)
                {
                    CacheLine(BuildCacheKey(targetLang, orig), normalized);
                }
            }
        }

        return results;
    }

    public static string? ParseTranslateResponse(string? json)
    {
        if (string.IsNullOrWhiteSpace(json))
        {
            return null;
        }

        try
        {
            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;

            if (root.ValueKind == JsonValueKind.Object &&
                root.TryGetProperty("sentences", out var sentencesEl) &&
                sentencesEl.ValueKind == JsonValueKind.Array)
            {
                var sb = new StringBuilder();
                foreach (var s in sentencesEl.EnumerateArray())
                {
                    if (s.ValueKind == JsonValueKind.Object &&
                        s.TryGetProperty("trans", out var transEl) &&
                        transEl.ValueKind == JsonValueKind.String)
                    {
                        sb.Append(transEl.GetString());
                    }
                }
                return sb.Length > 0 ? sb.ToString() : null;
            }

            if (root.ValueKind == JsonValueKind.Array && root.GetArrayLength() > 0)
            {
                var topSegments = root[0];
                if (topSegments.ValueKind == JsonValueKind.Array)
                {
                    var sb = new StringBuilder();
                    foreach (var seg in topSegments.EnumerateArray())
                    {
                        if (seg.ValueKind == JsonValueKind.Array &&
                            seg.GetArrayLength() > 0 &&
                            seg[0].ValueKind == JsonValueKind.String)
                        {
                            sb.Append(seg[0].GetString());
                        }
                    }
                    return sb.Length > 0 ? sb.ToString() : null;
                }
            }
        }
        catch (JsonException)
        {
            return null;
        }

        return null;
    }

    public static string? NormalizeTranslation(string original, string? translated)
    {
        if (string.IsNullOrWhiteSpace(translated))
        {
            return null;
        }

        var cleanOrig = original.Trim();
        var cleanTrans = translated.Trim();
        if (string.IsNullOrWhiteSpace(cleanTrans) ||
            string.Equals(cleanOrig, cleanTrans, StringComparison.OrdinalIgnoreCase))
        {
            return null;
        }

        return cleanTrans;
    }

    private async Task<IReadOnlyList<string?>> TranslateRawBatchOrFallbackAsync(
        IReadOnlyList<string> batchTexts,
        string targetLang,
        CancellationToken ct)
    {
        if (batchTexts.Count == 1)
        {
            var single = await RequestTranslateAsync(batchTexts[0], targetLang, ct).ConfigureAwait(false);
            return [single];
        }

        var joined = string.Join("\n", batchTexts.Select(t => t.Replace('\n', ' ').Replace('\r', ' ')));
        var rawTranslated = await RequestTranslateAsync(joined, targetLang, ct).ConfigureAwait(false);

        if (!string.IsNullOrWhiteSpace(rawTranslated))
        {
            var split = rawTranslated.Replace("\r\n", "\n", StringComparison.Ordinal).Split('\n');
            if (split.Length == batchTexts.Count)
            {
                return split;
            }
        }

        // Line count mismatch or transient batch error: fallback per line so alignment is guaranteed 1-to-1
        var perLine = new string?[batchTexts.Count];
        for (var i = 0; i < batchTexts.Count; i++)
        {
            ct.ThrowIfCancellationRequested();
            perLine[i] = await RequestTranslateAsync(batchTexts[i], targetLang, ct).ConfigureAwait(false);
        }
        return perLine;
    }

    private async Task<string?> RequestTranslateAsync(string text, string targetLang, CancellationToken ct)
    {
        if (string.IsNullOrWhiteSpace(text))
        {
            return null;
        }

        try
        {
            var url = $"https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={Uri.EscapeDataString(targetLang)}&dt=t&dj=1";
            using var content = new FormUrlEncodedContent([new KeyValuePair<string, string>("q", text)]);
            using var response = await _httpClient.PostAsync(url, content, ct).ConfigureAwait(false);
            if (!response.IsSuccessStatusCode)
            {
                return null;
            }

            var json = await response.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
            return ParseTranslateResponse(json);
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
            throw;
        }
        catch
        {
            return null;
        }
    }

    private void CacheLine(string key, string? value)
    {
        if (_lineCache.Count > 2500)
        {
            _lineCache.Clear();
        }
        _lineCache[key] = value;
    }

    private static string BuildCacheKey(string targetLang, string sourceText) =>
        $"{targetLang}:{sourceText}";

    public void Dispose()
    {
        if (_ownsHttpClient)
        {
            _httpClient.Dispose();
        }
    }
}
