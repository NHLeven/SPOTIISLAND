using System.Text.Json;
using System.Text.Json.Serialization;

namespace SpotiIsland.Core.Models;

public sealed class FlexibleWordListConverter : JsonConverter<List<LyricWordDto>?>
{
    public override List<LyricWordDto>? Read(ref Utf8JsonReader reader, Type typeToConvert, JsonSerializerOptions options)
    {
        if (reader.TokenType == JsonTokenType.StartArray)
        {
            return JsonSerializer.Deserialize<List<LyricWordDto>>(ref reader, options);
        }

        reader.Skip();
        return null;
    }

    public override void Write(Utf8JsonWriter writer, List<LyricWordDto>? value, JsonSerializerOptions options)
    {
        if (value is null)
        {
            writer.WriteNullValue();
            return;
        }

        JsonSerializer.Serialize(writer, value, options);
    }
}

public static class BridgeActions
{
    public const string TogglePlay = "toggle_play";
    public const string Play = "play";
    public const string Pause = "pause";
    public const string Next = "next";
    public const string Prev = "prev";
    public const string Seek = "seek";
    public const string SetVolume = "set_volume";
    public const string VolumeDelta = "volume_delta";
    public const string ToggleMute = "toggle_mute";
    public const string ToggleLike = "toggle_like";
    public const string ToggleShuffle = "toggle_shuffle";
    public const string CycleRepeat = "cycle_repeat";
    public const string RequestLyrics = "request_lyrics";
    public const string RequestState = "request_state";
}

public sealed record BridgeEnvelope
{
    [JsonPropertyName("type")]
    public string Type { get; init; } = string.Empty;
}

public sealed record HelloMessage
{
    [JsonPropertyName("type")]
    public string Type { get; init; } = "hello";

    [JsonPropertyName("client")]
    public string? Client { get; init; }

    [JsonPropertyName("version")]
    public string? Version { get; init; }
}

public sealed record StateMessage
{
    [JsonPropertyName("type")]
    public string Type { get; init; } = "state";

    [JsonPropertyName("trackId")]
    public string TrackId { get; init; } = string.Empty;

    [JsonPropertyName("title")]
    public string Title { get; init; } = string.Empty;

    [JsonPropertyName("artist")]
    public string Artist { get; init; } = string.Empty;

    [JsonPropertyName("album")]
    public string Album { get; init; } = string.Empty;

    [JsonPropertyName("artUrl")]
    public string ArtUrl { get; init; } = string.Empty;

    [JsonPropertyName("isPlaying")]
    public bool IsPlaying { get; init; }

    [JsonPropertyName("positionMs")]
    public long PositionMs { get; init; }

    [JsonPropertyName("durationMs")]
    public long DurationMs { get; init; }

    [JsonPropertyName("volume")]
    public double Volume { get; init; } = 1.0;

    [JsonPropertyName("isMuted")]
    public bool IsMuted { get; init; }

    [JsonPropertyName("isLiked")]
    public bool IsLiked { get; init; }

    [JsonPropertyName("isShuffle")]
    public bool IsShuffle { get; init; }

    [JsonPropertyName("repeatMode")]
    public int RepeatMode { get; init; }

    [JsonPropertyName("timestampMs")]
    public long TimestampMs { get; init; }

    public PlayerState ToPlayerState(long fallbackTimestampMs) => new()
    {
        Connected = true,
        TrackId = TrackId ?? string.Empty,
        Title = Title ?? string.Empty,
        Artist = Artist ?? string.Empty,
        Album = Album ?? string.Empty,
        ArtUrl = ArtUrl ?? string.Empty,
        IsPlaying = IsPlaying,
        PositionMs = Math.Max(0, PositionMs),
        DurationMs = Math.Max(0, DurationMs),
        Volume = Math.Clamp(Volume, 0.0, 1.0),
        IsMuted = IsMuted,
        IsLiked = IsLiked,
        IsShuffle = IsShuffle,
        RepeatMode = Math.Clamp(RepeatMode, 0, 2),
        TimestampMs = TimestampMs > 0 ? TimestampMs : fallbackTimestampMs
    };
}

public sealed record LyricWordDto
{
    [JsonPropertyName("startTimeMs")]
    public long StartTimeMs { get; init; }

    [JsonPropertyName("endTimeMs")]
    public long EndTimeMs { get; init; }

    [JsonPropertyName("text")]
    public string Text { get; init; } = string.Empty;
}

public sealed record LyricLineDto
{
    [JsonPropertyName("startTimeMs")]
    public long StartTimeMs { get; init; }

    [JsonPropertyName("text")]
    public string Text { get; init; } = string.Empty;

    [JsonPropertyName("endTimeMs")]
    public long? EndTimeMs { get; init; }

    [JsonPropertyName("words")]
    [JsonConverter(typeof(FlexibleWordListConverter))]
    public List<LyricWordDto>? Words { get; init; }
}

public sealed record LyricsMessage
{
    [JsonPropertyName("type")]
    public string Type { get; init; } = "lyrics";

    [JsonPropertyName("trackId")]
    public string TrackId { get; init; } = string.Empty;

    [JsonPropertyName("syncType")]
    public string SyncType { get; init; } = "NONE";

    [JsonPropertyName("provider")]
    public string Provider { get; init; } = "Spotify";

    [JsonPropertyName("accentHex")]
    public string? AccentHex { get; init; }

    [JsonPropertyName("lines")]
    public List<LyricLineDto>? Lines { get; init; }

    public LyricsPayload ToLyricsPayload()
    {
        var lines = Lines is { Count: > 0 }
            ? Lines.Select(l =>
            {
                IReadOnlyList<LyricWord>? words = l.Words is { Count: > 0 }
                    ? l.Words.Select(w => new LyricWord(w.StartTimeMs, w.EndTimeMs, w.Text ?? string.Empty)).ToList()
                    : null;
                return new LyricLine(l.StartTimeMs, l.Text ?? string.Empty, l.EndTimeMs, words);
            }).ToList()
            : new List<LyricLine>();

        return new LyricsPayload(
            TrackId ?? string.Empty,
            string.IsNullOrWhiteSpace(SyncType) ? "NONE" : SyncType,
            string.IsNullOrWhiteSpace(Provider) ? "Spotify" : Provider,
            AccentHex,
            lines);
    }
}

public sealed record CommandMessage
{
    [JsonPropertyName("type")]
    public string Type { get; init; } = "command";

    [JsonPropertyName("action")]
    public string Action { get; init; } = string.Empty;

    [JsonPropertyName("positionMs")]
    public long? PositionMs { get; init; }

    [JsonPropertyName("volume")]
    public double? Volume { get; init; }

    [JsonPropertyName("delta")]
    public double? Delta { get; init; }

    [JsonPropertyName("trackId")]
    public string? TrackId { get; init; }
}

public sealed record PingMessage
{
    [JsonPropertyName("type")]
    public string Type { get; init; } = "ping";

    [JsonPropertyName("timestampMs")]
    public long TimestampMs { get; init; }
}
