using System.Net.WebSockets;
using System.Text;
using SpotiIsland.Core.Models;
using SpotiIsland.Core.Protocol;
using SpotiIsland.Core.Server;

namespace SpotiIsland.Core.Tests;

public class SpicetifyBridgeServerTests
{
    [Fact]
    public async Task LoopbackWebSocket_AllowsSpotifyOrigin_ExchangesStateLyricsAndCommands()
    {
        await using var server = new SpicetifyBridgeServer(port: 0);

        var connectedTcs = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        var stateTcs = new TaskCompletionSource<PlayerState>(TaskCreationOptions.RunContinuationsAsynchronously);
        var lyricsTcs = new TaskCompletionSource<LyricsPayload>(TaskCreationOptions.RunContinuationsAsynchronously);

        server.ConnectionChanged += c =>
        {
            if (c) connectedTcs.TrySetResult(true);
        };
        server.StateReceived += s => stateTcs.TrySetResult(s);
        server.LyricsReceived += l => lyricsTcs.TrySetResult(l);

        server.Start();
        Assert.True(server.ActualPort > 0);

        using var client = new ClientWebSocket();
        client.Options.SetRequestHeader("Origin", "https://xpui.app.spotify.com");
        await client.ConnectAsync(new Uri($"ws://127.0.0.1:{server.ActualPort}"), CancellationToken.None);

        Assert.True(await connectedTcs.Task.WaitAsync(TimeSpan.FromSeconds(3)));
        Assert.True(server.IsConnected);

        const string stateMsg = """
            {
              "type": "state",
              "trackId": "track_ws_1",
              "title": "Test Song",
              "artist": "Test Artist",
              "isPlaying": true,
              "positionMs": 12000,
              "durationMs": 180000,
              "volume": 0.65
            }
            """;
        await client.SendAsync(Encoding.UTF8.GetBytes(stateMsg), WebSocketMessageType.Text, true, CancellationToken.None);
        var receivedState = await stateTcs.Task.WaitAsync(TimeSpan.FromSeconds(3));
        Assert.Equal("track_ws_1", receivedState.TrackId);
        Assert.Equal(0.65, receivedState.Volume, 2);

        const string lyricsMsg = """
            {
              "type": "lyrics",
              "trackId": "track_ws_1",
              "syncType": "LINE_SYNCED",
              "provider": "Spotify",
              "lines": [
                { "startTimeMs": 5000, "words": "Ignored", "text": "Line 1" }
              ]
            }
            """;
        await client.SendAsync(Encoding.UTF8.GetBytes(lyricsMsg), WebSocketMessageType.Text, true, CancellationToken.None);
        var receivedLyrics = await lyricsTcs.Task.WaitAsync(TimeSpan.FromSeconds(3));
        Assert.True(receivedLyrics.IsSynced);
        Assert.Equal("Line 1", receivedLyrics.Lines[0].Text);

        var sentOk = await server.SendCommandAsync(BridgeProtocol.CreateSeekCommand(33000));
        Assert.True(sentOk);

        var recvBuffer = new byte[4096];
        var recv = await client.ReceiveAsync(recvBuffer, CancellationToken.None).WaitAsync(TimeSpan.FromSeconds(3));
        var commandJson = Encoding.UTF8.GetString(recvBuffer, 0, recv.Count);
        Assert.Contains("\"action\":\"seek\"", commandJson);
        Assert.Contains("\"positionMs\":33000", commandJson);

        await client.CloseAsync(WebSocketCloseStatus.NormalClosure, "Done", CancellationToken.None);
    }

    [Fact]
    public async Task LoopbackWebSocket_RejectsUntrustedOrigin()
    {
        await using var server = new SpicetifyBridgeServer(port: 0);
        server.Start();

        using var client = new ClientWebSocket();
        client.Options.SetRequestHeader("Origin", "https://evil.example.com");

        await Assert.ThrowsAsync<WebSocketException>(async () =>
        {
            await client.ConnectAsync(new Uri($"ws://127.0.0.1:{server.ActualPort}"), CancellationToken.None);
        });
    }

    [Fact]
    public async Task LoopbackWebSocket_ReplacesStaleConnectionCleanlyOnReconnect()
    {
        await using var server = new SpicetifyBridgeServer(port: 0);
        server.Start();

        using var client1 = new ClientWebSocket();
        await client1.ConnectAsync(new Uri($"ws://127.0.0.1:{server.ActualPort}"), CancellationToken.None);
        Assert.True(server.IsConnected);

        using var client2 = new ClientWebSocket();
        await client2.ConnectAsync(new Uri($"ws://127.0.0.1:{server.ActualPort}"), CancellationToken.None);

        // Give server a brief moment to close client1 and register client2
        await Task.Delay(100);
        Assert.True(server.IsConnected);

        var sent = await server.SendCommandAsync(BridgeProtocol.CreateSetVolumeCommand(0.45));
        Assert.True(sent);

        var buffer = new byte[4096];
        var recv = await client2.ReceiveAsync(buffer, CancellationToken.None).WaitAsync(TimeSpan.FromSeconds(3));
        var json = Encoding.UTF8.GetString(buffer, 0, recv.Count);
        Assert.Contains("\"volume\":0.45", json);
    }
}
