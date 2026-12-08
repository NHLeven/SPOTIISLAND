using System.Text.Json;
using System.Text.Json.Serialization;
using SpotiIsland.Core.Models;

namespace SpotiIsland.Core.Protocol;

public sealed record ParsedIncomingMessage(
    string Type,
    HelloMessage? Hello = null,
    StateMessage? State = null,
    LyricsMessage? Lyrics = null);

public static class BridgeProtocol
{
    public static JsonSerializerOptions JsonOptions { get; } = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        PropertyNameCaseInsensitive = true,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull
    };

    public static ParsedIncomingMessage? ParseIncoming(string json)
    {
        if (string.IsNullOrWhiteSpace(json))
        {
            return null;
        }

        var envelope = JsonSerializer.Deserialize<BridgeEnvelope>(json, JsonOptions);
        if (envelope is null || string.IsNullOrWhiteSpace(envelope.Type))
        {
            return null;
        }

        return envelope.Type.ToLowerInvariant() switch
        {
            "hello" => new ParsedIncomingMessage("hello", Hello: JsonSerializer.Deserialize<HelloMessage>(json, JsonOptions)),
            "state" => new ParsedIncomingMessage("state", State: JsonSerializer.Deserialize<StateMessage>(json, JsonOptions)),
            "lyrics" => new ParsedIncomingMessage("lyrics", Lyrics: JsonSerializer.Deserialize<LyricsMessage>(json, JsonOptions)),
            "pong" => new ParsedIncomingMessage("pong"),
            _ => new ParsedIncomingMessage(envelope.Type)
        };
    }

    public static string SerializeCommand(CommandMessage command)
    {
        ArgumentNullException.ThrowIfNull(command);
        return JsonSerializer.Serialize(command, JsonOptions);
    }

    public static CommandMessage CreateSimpleCommand(string action) =>
        new() { Action = action };

    public static CommandMessage CreateSeekCommand(long positionMs) =>
        new() { Action = BridgeActions.Seek, PositionMs = Math.Max(0, positionMs) };

    public static CommandMessage CreateSetVolumeCommand(double volume) =>
        new() { Action = BridgeActions.SetVolume, Volume = Math.Clamp(volume, 0.0, 1.0) };

    public static CommandMessage CreateVolumeDeltaCommand(double delta) =>
        new() { Action = BridgeActions.VolumeDelta, Delta = delta };

    public static CommandMessage CreateRequestLyricsCommand(string trackId) =>
        new() { Action = BridgeActions.RequestLyrics, TrackId = trackId };

    public static string SerializePing(long timestampMs) =>
        JsonSerializer.Serialize(new PingMessage { TimestampMs = timestampMs }, JsonOptions);
}
