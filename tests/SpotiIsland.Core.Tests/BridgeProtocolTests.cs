using SpotiIsland.Core.Lyrics;
using SpotiIsland.Core.Models;
using SpotiIsland.Core.Protocol;

namespace SpotiIsland.Core.Tests;

public class BridgeProtocolTests
{
    [Fact]
    public void ParseIncoming_ParsesStateMessageCorrectly()
    {
        const string json = """
            {
              "type": "state",
              "trackId": "abc123",
              "title": "Nơi Này Có Anh",
              "artist": "Sơn Tùng M-TP",
              "album": "Single",
              "artUrl": "https://i.scdn.co/image/xyz",
              "isPlaying": true,
              "positionMs": 42000,
              "durationMs": 260000,
              "volume": 0.72,
              "isMuted": false,
              "isLiked": true,
              "isShuffle": false,
              "repeatMode": 1,
              "timestampMs": 1700000000000
            }
            """;

        var parsed = BridgeProtocol.ParseIncoming(json);
        Assert.NotNull(parsed);
        Assert.Equal("state", parsed!.Type);
        Assert.NotNull(parsed.State);

        var playerState = parsed.State!.ToPlayerState(0);
        Assert.True(playerState.Connected);
        Assert.Equal("abc123", playerState.TrackId);
        Assert.Equal("Nơi Này Có Anh", playerState.Title);
        Assert.Equal(0.72, playerState.Volume, 3);
        Assert.True(playerState.IsLiked);
        Assert.Equal(1, playerState.RepeatMode);
    }

    [Fact]
    public void SerializeCommand_EmitsExpectedCamelCaseActions()
    {
        var seekJson = BridgeProtocol.SerializeCommand(BridgeProtocol.CreateSeekCommand(45000));
        Assert.Contains("\"type\":\"command\"", seekJson);
        Assert.Contains("\"action\":\"seek\"", seekJson);
        Assert.Contains("\"positionMs\":45000", seekJson);

        var volJson = BridgeProtocol.SerializeCommand(BridgeProtocol.CreateSetVolumeCommand(1.5));
        Assert.Contains("\"action\":\"set_volume\"", volJson);
        Assert.Contains("\"volume\":1", volJson);

        var deltaJson = BridgeProtocol.SerializeCommand(BridgeProtocol.CreateVolumeDeltaCommand(-0.05));
        Assert.Contains("\"action\":\"volume_delta\"", deltaJson);
        Assert.Contains("\"delta\":-0.05", deltaJson);
    }

    [Fact]
    public void LrclibParser_HandlesSyncedObjectAndSearchArrayFallback()
    {
        const string syncedObj = """
            {
              "id": 1,
              "instrumental": false,
              "syncedLyrics": "[00:10.00]Hello\n[00:15.50]World",
              "plainLyrics": "Hello\nWorld"
            }
            """;

        var payload = LrclibClient.ParseLrclibResponse("t1", syncedObj);
        Assert.True(payload.IsSynced);
        Assert.Equal("LRCLIB", payload.Provider);
        Assert.Equal(2, payload.Lines.Count);
        Assert.Equal(10000, payload.Lines[0].StartTimeMs);

        const string searchArray = """
            [
              {
                "duration": 180,
                "plainLyrics": "Plain only line"
              },
              {
                "duration": 212,
                "syncedLyrics": "[00:08.00]Closest match"
              }
            ]
            """;

        var searchPayload = LrclibClient.ParseLrclibResponse("t2", searchArray, targetDurationMs: 210_000);
        Assert.True(searchPayload.IsSynced);
        Assert.Equal("Closest match", searchPayload.Lines[0].Text);
    }
}
