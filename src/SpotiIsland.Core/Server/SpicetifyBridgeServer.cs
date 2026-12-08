using System.Net;
using System.Net.Sockets;
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Text;
using SpotiIsland.Core.Models;
using SpotiIsland.Core.Protocol;

namespace SpotiIsland.Core.Server;

public sealed class SpicetifyBridgeServer : IAsyncDisposable
{
    private const string WebSocketMagicGuid = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    private const int MaxHandshakeBytes = 16 * 1024;
    private const int MaxMessageBytes = 2 * 1024 * 1024;

    private readonly int _requestedPort;
    private readonly SemaphoreSlim _sendLock = new(1, 1);
    private readonly object _stateLock = new();

    private TcpListener? _listener;
    private CancellationTokenSource? _cts;
    private Task? _acceptLoopTask;
    private WebSocket? _activeSocket;
    private long _activeConnectionId;
    private long _lastStateConnectionId;

    public SpicetifyBridgeServer(int port = 29741)
    {
        if (port < 0 || port > 65535)
        {
            throw new ArgumentOutOfRangeException(nameof(port));
        }

        _requestedPort = port;
    }

    public int ActualPort
    {
        get
        {
            if (_listener?.LocalEndpoint is IPEndPoint ep)
            {
                return ep.Port;
            }

            return _requestedPort;
        }
    }

    public bool IsConnected
    {
        get
        {
            lock (_stateLock)
            {
                return _activeSocket is { State: WebSocketState.Open };
            }
        }
    }

    public event Action<bool>? ConnectionChanged;
    public event Action<PlayerState>? StateReceived;
    public event Action<LyricsPayload>? LyricsReceived;

    public void Start()
    {
        if (_listener is not null || _acceptLoopTask is not null)
        {
            return;
        }

        _cts = new CancellationTokenSource();
        try
        {
            var listener = new TcpListener(IPAddress.Loopback, _requestedPort);
            listener.Start();
            _listener = listener;
            _acceptLoopTask = Task.Run(() => AcceptLoopAsync(_cts.Token));
        }
        catch (SocketException) when (_requestedPort > 0)
        {
            _acceptLoopTask = Task.Run(() => RetryBindAndAcceptLoopAsync(_cts.Token));
        }
    }

    public async Task<bool> SendCommandAsync(CommandMessage command, CancellationToken ct = default)
    {
        ArgumentNullException.ThrowIfNull(command);
        var json = BridgeProtocol.SerializeCommand(command);
        return await SendTextAsync(json, ct).ConfigureAwait(false);
    }

    public async Task<bool> SendTextAsync(string text, CancellationToken ct = default)
    {
        WebSocket? socket;
        lock (_stateLock)
        {
            socket = _activeSocket;
        }

        if (socket is null || socket.State != WebSocketState.Open)
        {
            return false;
        }

        var bytes = Encoding.UTF8.GetBytes(text);
        await _sendLock.WaitAsync(ct).ConfigureAwait(false);
        try
        {
            lock (_stateLock)
            {
                socket = _activeSocket;
            }

            if (socket is null || socket.State != WebSocketState.Open)
            {
                return false;
            }

            await socket.SendAsync(bytes, WebSocketMessageType.Text, endOfMessage: true, ct).ConfigureAwait(false);
            return true;
        }
        catch
        {
            return false;
        }
        finally
        {
            _sendLock.Release();
        }
    }

    public static bool IsOriginAllowed(string? origin)
    {
        if (string.IsNullOrWhiteSpace(origin))
        {
            return true;
        }

        var trimmed = origin.Trim();
        if (string.Equals(trimmed, "null", StringComparison.OrdinalIgnoreCase))
        {
            return true;
        }

        if (trimmed.StartsWith("spotify:", StringComparison.OrdinalIgnoreCase) ||
            trimmed.StartsWith("xpui:", StringComparison.OrdinalIgnoreCase))
        {
            return true;
        }

        if (!Uri.TryCreate(trimmed, UriKind.Absolute, out var uri))
        {
            return false;
        }

        var host = uri.Host;
        return string.Equals(host, "xpui.app.spotify.com", StringComparison.OrdinalIgnoreCase) ||
               string.Equals(host, "open.spotify.com", StringComparison.OrdinalIgnoreCase) ||
               string.Equals(host, "localhost", StringComparison.OrdinalIgnoreCase) ||
               string.Equals(host, "127.0.0.1", StringComparison.OrdinalIgnoreCase) ||
               string.Equals(host, "::1", StringComparison.OrdinalIgnoreCase);
    }

    private async Task RetryBindAndAcceptLoopAsync(CancellationToken ct)
    {
        while (!ct.IsCancellationRequested)
        {
            try
            {
                var listener = new TcpListener(IPAddress.Loopback, _requestedPort);
                listener.Start();
                _listener = listener;
                break;
            }
            catch (SocketException)
            {
                try
                {
                    await Task.Delay(1500, ct).ConfigureAwait(false);
                }
                catch (OperationCanceledException)
                {
                    return;
                }
            }
            catch
            {
                return;
            }
        }

        if (!ct.IsCancellationRequested && _listener is not null)
        {
            await AcceptLoopAsync(ct).ConfigureAwait(false);
        }
    }

    private async Task AcceptLoopAsync(CancellationToken ct)
    {
        while (!ct.IsCancellationRequested)
        {
            TcpClient client;
            try
            {
                client = await _listener!.AcceptTcpClientAsync(ct).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                break;
            }
            catch (ObjectDisposedException)
            {
                break;
            }
            catch
            {
                continue;
            }

            _ = Task.Run(() => HandleClientAsync(client, ct), CancellationToken.None);
        }
    }

    private async Task HandleClientAsync(TcpClient client, CancellationToken serverCt)
    {
        long connectionId = 0;
        WebSocket? socket = null;
        var registered = false;

        try
        {
            client.NoDelay = true;
            using var stream = client.GetStream();

            var requestText = await ReadHttpHeaderAsync(stream, serverCt).ConfigureAwait(false);
            if (requestText is null)
            {
                client.Dispose();
                return;
            }

            if (!TryParseUpgradeRequest(requestText, out var origin, out var wsKey))
            {
                await WriteHttpErrorAsync(stream, "400 Bad Request").ConfigureAwait(false);
                client.Dispose();
                return;
            }

            if (!IsOriginAllowed(origin))
            {
                await WriteHttpErrorAsync(stream, "403 Forbidden").ConfigureAwait(false);
                client.Dispose();
                return;
            }

            var acceptKey = ComputeWebSocketAcceptKey(wsKey);
            var response =
                "HTTP/1.1 101 Switching Protocols\r\n" +
                "Upgrade: websocket\r\n" +
                "Connection: Upgrade\r\n" +
                $"Sec-WebSocket-Accept: {acceptKey}\r\n\r\n";

            var responseBytes = Encoding.ASCII.GetBytes(response);
            await stream.WriteAsync(responseBytes, serverCt).ConfigureAwait(false);
            await stream.FlushAsync(serverCt).ConfigureAwait(false);

            socket = WebSocket.CreateFromStream(
                stream,
                isServer: true,
                subProtocol: null,
                keepAliveInterval: TimeSpan.FromSeconds(20));

            WebSocket? previousSocket;
            lock (_stateLock)
            {
                previousSocket = _activeSocket;
                connectionId = Interlocked.Increment(ref _activeConnectionId);
                _activeSocket = socket;
                registered = true;
            }

            if (previousSocket is not null)
            {
                _ = SafeCloseSocketAsync(previousSocket);
            }

            ConnectionChanged?.Invoke(true);

            var connIdSnapshot = connectionId;
            _ = Task.Run(async () =>
            {
                try
                {
                    await Task.Delay(500, serverCt).ConfigureAwait(false);
                    if (Volatile.Read(ref _activeConnectionId) == connIdSnapshot &&
                        Volatile.Read(ref _lastStateConnectionId) != connIdSnapshot)
                    {
                        await SendCommandAsync(
                            BridgeProtocol.CreateSimpleCommand(BridgeActions.RequestState),
                            serverCt).ConfigureAwait(false);
                    }
                }
                catch
                {
                    // Ignore transient nudge failures.
                }
            }, CancellationToken.None);

            await ReceiveLoopAsync(socket, connectionId, serverCt).ConfigureAwait(false);
        }
        catch
        {
            // Connection terminated or handshake failed.
        }
        finally
        {
            if (registered)
            {
                var wasActive = false;
                lock (_stateLock)
                {
                    if (_activeConnectionId == connectionId && ReferenceEquals(_activeSocket, socket))
                    {
                        _activeSocket = null;
                        wasActive = true;
                    }
                }

                if (wasActive)
                {
                    ConnectionChanged?.Invoke(false);
                }
            }

            socket?.Dispose();
            client.Dispose();
        }
    }

    private async Task ReceiveLoopAsync(WebSocket socket, long connectionId, CancellationToken ct)
    {
        var buffer = new byte[16 * 1024];
        using var messageStream = new MemoryStream();

        while (socket.State == WebSocketState.Open && !ct.IsCancellationRequested)
        {
            ValueWebSocketReceiveResult result;
            try
            {
                result = await socket.ReceiveAsync(buffer.AsMemory(), ct).ConfigureAwait(false);
            }
            catch
            {
                break;
            }

            if (result.MessageType == WebSocketMessageType.Close)
            {
                if (socket.State == WebSocketState.CloseReceived)
                {
                    try
                    {
                        await socket.CloseOutputAsync(WebSocketCloseStatus.NormalClosure, "Bye", CancellationToken.None)
                            .ConfigureAwait(false);
                    }
                    catch
                    {
                        // Ignore close handshake errors.
                    }
                }

                break;
            }

            if (result.MessageType != WebSocketMessageType.Text)
            {
                continue;
            }

            if (messageStream.Length + result.Count > MaxMessageBytes)
            {
                break;
            }

            messageStream.Write(buffer, 0, result.Count);

            if (result.EndOfMessage)
            {
                var json = Encoding.UTF8.GetString(messageStream.GetBuffer(), 0, (int)messageStream.Length);
                messageStream.SetLength(0);
                ProcessIncomingJson(json, connectionId);
            }
        }
    }

    private void ProcessIncomingJson(string json, long connectionId)
    {
        ParsedIncomingMessage? parsed;
        try
        {
            parsed = BridgeProtocol.ParseIncoming(json);
        }
        catch
        {
            return;
        }

        if (parsed is null)
        {
            return;
        }

        switch (parsed.Type)
        {
            case "state" when parsed.State is not null:
            {
                Volatile.Write(ref _lastStateConnectionId, connectionId);
                var nowMs = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
                StateReceived?.Invoke(parsed.State.ToPlayerState(nowMs));
                break;
            }
            case "lyrics" when parsed.Lyrics is not null:
            {
                LyricsReceived?.Invoke(parsed.Lyrics.ToLyricsPayload());
                break;
            }
        }
    }

    private static async Task<string?> ReadHttpHeaderAsync(NetworkStream stream, CancellationToken ct)
    {
        var buffer = new byte[4096];
        using var headerMs = new MemoryStream();
        using var timeoutCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
        timeoutCts.CancelAfter(TimeSpan.FromSeconds(5));

        while (headerMs.Length < MaxHandshakeBytes)
        {
            var read = await stream.ReadAsync(buffer.AsMemory(0, buffer.Length), timeoutCts.Token).ConfigureAwait(false);
            if (read == 0)
            {
                return null;
            }

            headerMs.Write(buffer, 0, read);
            var text = Encoding.ASCII.GetString(headerMs.GetBuffer(), 0, (int)headerMs.Length);
            var endIdx = text.IndexOf("\r\n\r\n", StringComparison.Ordinal);
            if (endIdx >= 0)
            {
                return text[..(endIdx + 4)];
            }
        }

        return null;
    }

    private static bool TryParseUpgradeRequest(string requestText, out string? origin, out string wsKey)
    {
        origin = null;
        wsKey = string.Empty;

        var lines = requestText.Split("\r\n", StringSplitOptions.RemoveEmptyEntries);
        if (lines.Length == 0 || !lines[0].StartsWith("GET ", StringComparison.OrdinalIgnoreCase))
        {
            return false;
        }

        var hasUpgradeWebSocket = false;
        var hasConnectionUpgrade = false;

        for (var i = 1; i < lines.Length; i++)
        {
            var colon = lines[i].IndexOf(':');
            if (colon <= 0)
            {
                continue;
            }

            var name = lines[i][..colon].Trim();
            var value = lines[i][(colon + 1)..].Trim();

            if (name.Equals("Upgrade", StringComparison.OrdinalIgnoreCase))
            {
                hasUpgradeWebSocket = value.Contains("websocket", StringComparison.OrdinalIgnoreCase);
            }
            else if (name.Equals("Connection", StringComparison.OrdinalIgnoreCase))
            {
                hasConnectionUpgrade = value.Contains("upgrade", StringComparison.OrdinalIgnoreCase);
            }
            else if (name.Equals("Sec-WebSocket-Key", StringComparison.OrdinalIgnoreCase))
            {
                wsKey = value;
            }
            else if (name.Equals("Origin", StringComparison.OrdinalIgnoreCase))
            {
                origin = value;
            }
        }

        return hasUpgradeWebSocket && hasConnectionUpgrade && !string.IsNullOrWhiteSpace(wsKey);
    }

    private static string ComputeWebSocketAcceptKey(string wsKey)
    {
        var concat = Encoding.ASCII.GetBytes(wsKey.Trim() + WebSocketMagicGuid);
        var hash = SHA1.HashData(concat);
        return Convert.ToBase64String(hash);
    }

    private static async Task WriteHttpErrorAsync(NetworkStream stream, string statusLine)
    {
        try
        {
            var bytes = Encoding.ASCII.GetBytes($"HTTP/1.1 {statusLine}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
            await stream.WriteAsync(bytes).ConfigureAwait(false);
            await stream.FlushAsync().ConfigureAwait(false);
        }
        catch
        {
            // Ignore errors writing error response.
        }
    }

    private static async Task SafeCloseSocketAsync(WebSocket socket)
    {
        try
        {
            if (socket.State == WebSocketState.Open)
            {
                using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(1));
                await socket.CloseAsync(WebSocketCloseStatus.NormalClosure, "Replaced", cts.Token).ConfigureAwait(false);
            }
        }
        catch
        {
            // Ignore close failure.
        }
        finally
        {
            socket.Dispose();
        }
    }

    public async Task StopAsync()
    {
        if (_cts is null)
        {
            return;
        }

        _cts.Cancel();

        try
        {
            _listener?.Stop();
        }
        catch
        {
            // Ignore listener stop errors.
        }

        WebSocket? socket;
        lock (_stateLock)
        {
            socket = _activeSocket;
            _activeSocket = null;
        }

        if (socket is not null)
        {
            await SafeCloseSocketAsync(socket).ConfigureAwait(false);
        }

        if (_acceptLoopTask is not null)
        {
            try
            {
                await _acceptLoopTask.ConfigureAwait(false);
            }
            catch
            {
                // Ignore accept loop shutdown exception.
            }
        }

        _listener = null;
        _acceptLoopTask = null;
        _cts.Dispose();
        _cts = null;
    }

    public async ValueTask DisposeAsync()
    {
        await StopAsync().ConfigureAwait(false);
        _sendLock.Dispose();
    }
}
