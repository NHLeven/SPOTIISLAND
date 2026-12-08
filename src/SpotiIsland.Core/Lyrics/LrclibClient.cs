using System.Collections.Concurrent;
using System.Text.Json;
using SpotiIsland.Core.Models;

namespace SpotiIsland.Core.Lyrics;

public sealed class LrclibClient : IDisposable
{
    private readonly HttpClient _httpClient;
    private readonly bool _ownsHttpClient;
    private readonly ConcurrentDictionary<string, LyricsPayload> _cache = new(StringComparer.Ordinal);

    public LrclibClient(HttpClient? httpClient = null)
    {
        if (httpClient is null)
        {
            _httpClient = new HttpClient
            {
                Timeout = TimeSpan.FromSeconds(6)
            };
            _httpClient.DefaultRequestHeaders.UserAgent.ParseAdd("SpotiIsland/1.0 (+https://github.com/spotiisland)");
            _ownsHttpClient = true;
        }
        else
        {
            _httpClient = httpClient;
            _ownsHttpClient = false;
        }
    }

    public async Task<LyricsPayload> GetLyricsAsync(
        string trackId,
        string title,
        string artist,
        string? album,
        long durationMs,
        CancellationToken ct = default)
    {
        if (string.IsNullOrWhiteSpace(title))
        {
            return LyricsPayload.Empty(trackId, "LRCLIB");
        }

        if (!string.IsNullOrWhiteSpace(trackId) && _cache.TryGetValue(trackId, out var cached))
        {
            return cached;
        }

        var primaryArtist = ExtractPrimaryArtist(artist);

        try
        {
            var getUrl = BuildGetUrl(title, primaryArtist, album, durationMs);
            using (var response = await _httpClient.GetAsync(getUrl, ct).ConfigureAwait(false))
            {
                if (response.IsSuccessStatusCode)
                {
                    var json = await response.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
                    var payload = ParseLrclibResponse(trackId, json, durationMs);
                    if (payload.HasLyrics)
                    {
                        CacheResult(trackId, payload);
                        return payload;
                    }
                }
            }

            var searchUrl = BuildSearchUrl(title, primaryArtist);
            using (var searchResponse = await _httpClient.GetAsync(searchUrl, ct).ConfigureAwait(false))
            {
                if (searchResponse.IsSuccessStatusCode)
                {
                    var searchJson = await searchResponse.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
                    var payload = ParseLrclibResponse(trackId, searchJson, durationMs);
                    if (payload.HasLyrics)
                    {
                        CacheResult(trackId, payload);
                        return payload;
                    }
                }
            }
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
            throw;
        }
        catch
        {
            // Network timeout or offline fallback: return empty payload cleanly.
        }

        return LyricsPayload.Empty(trackId, "LRCLIB");
    }

    public static LyricsPayload ParseLrclibResponse(string trackId, string? json, long targetDurationMs = 0)
    {
        if (string.IsNullOrWhiteSpace(json))
        {
            return LyricsPayload.Empty(trackId, "LRCLIB");
        }

        try
        {
            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;

            if (root.ValueKind == JsonValueKind.Object)
            {
                return ParseSingleItem(trackId, root);
            }

            if (root.ValueKind == JsonValueKind.Array)
            {
                LyricsPayload? bestPlain = null;
                LyricsPayload? bestSynced = null;
                var bestSyncedDiff = double.MaxValue;
                var bestPlainDiff = double.MaxValue;
                var targetSec = targetDurationMs > 0 ? targetDurationMs / 1000.0 : -1;

                foreach (var item in root.EnumerateArray())
                {
                    if (item.ValueKind != JsonValueKind.Object)
                    {
                        continue;
                    }

                    var candidate = ParseSingleItem(trackId, item);
                    if (!candidate.HasLyrics)
                    {
                        continue;
                    }

                    var itemDuration = item.TryGetProperty("duration", out var durEl) && durEl.TryGetDouble(out var d) ? d : -1;
                    var diff = (targetSec > 0 && itemDuration > 0) ? Math.Abs(targetSec - itemDuration) : 0;

                    if (candidate.IsSynced)
                    {
                        if (bestSynced is null || diff < bestSyncedDiff)
                        {
                            bestSynced = candidate;
                            bestSyncedDiff = diff;
                        }
                    }
                    else
                    {
                        if (bestPlain is null || diff < bestPlainDiff)
                        {
                            bestPlain = candidate;
                            bestPlainDiff = diff;
                        }
                    }
                }

                return bestSynced ?? bestPlain ?? LyricsPayload.Empty(trackId, "LRCLIB");
            }
        }
        catch (JsonException)
        {
            return LyricsPayload.Empty(trackId, "LRCLIB");
        }

        return LyricsPayload.Empty(trackId, "LRCLIB");
    }

    private static LyricsPayload ParseSingleItem(string trackId, JsonElement item)
    {
        if (item.TryGetProperty("instrumental", out var instEl) &&
            instEl.ValueKind == JsonValueKind.True)
        {
            return LyricsPayload.Empty(trackId, "LRCLIB");
        }

        var syncedRaw = item.TryGetProperty("syncedLyrics", out var syncedEl) && syncedEl.ValueKind == JsonValueKind.String
            ? syncedEl.GetString()
            : null;

        if (!string.IsNullOrWhiteSpace(syncedRaw))
        {
            var syncedLines = LrcParser.ParseLrc(syncedRaw);
            if (syncedLines.Count > 0)
            {
                return new LyricsPayload(trackId, "LINE_SYNCED", "LRCLIB", null, syncedLines);
            }
        }

        var plainRaw = item.TryGetProperty("plainLyrics", out var plainEl) && plainEl.ValueKind == JsonValueKind.String
            ? plainEl.GetString()
            : null;

        if (!string.IsNullOrWhiteSpace(plainRaw))
        {
            var plainLines = LrcParser.ParsePlainLyrics(plainRaw);
            if (plainLines.Count > 0)
            {
                return new LyricsPayload(trackId, "UNSYNCED", "LRCLIB", null, plainLines);
            }
        }

        return LyricsPayload.Empty(trackId, "LRCLIB");
    }

    private void CacheResult(string trackId, LyricsPayload payload)
    {
        if (string.IsNullOrWhiteSpace(trackId))
        {
            return;
        }

        if (_cache.Count > 100)
        {
            _cache.Clear();
        }

        _cache[trackId] = payload;
    }

    private static string ExtractPrimaryArtist(string artist)
    {
        if (string.IsNullOrWhiteSpace(artist))
        {
            return string.Empty;
        }

        var commaIndex = artist.IndexOf(',');
        return commaIndex > 0 ? artist[..commaIndex].Trim() : artist.Trim();
    }

    private static string BuildGetUrl(string title, string artist, string? album, long durationMs)
    {
        var query = new List<string>
        {
            $"track_name={Uri.EscapeDataString(title)}",
            $"artist_name={Uri.EscapeDataString(artist)}"
        };

        if (!string.IsNullOrWhiteSpace(album))
        {
            query.Add($"album_name={Uri.EscapeDataString(album)}");
        }

        if (durationMs > 0)
        {
            var seconds = (long)Math.Round(durationMs / 1000.0);
            query.Add($"duration={seconds}");
        }

        return $"https://lrclib.net/api/get?{string.Join('&', query)}";
    }

    private static string BuildSearchUrl(string title, string artist)
    {
        var query = string.IsNullOrWhiteSpace(artist)
            ? $"q={Uri.EscapeDataString(title)}"
            : $"track_name={Uri.EscapeDataString(title)}&artist_name={Uri.EscapeDataString(artist)}";
        return $"https://lrclib.net/api/search?{query}";
    }

    public void Dispose()
    {
        if (_ownsHttpClient)
        {
            _httpClient.Dispose();
        }
    }
}
