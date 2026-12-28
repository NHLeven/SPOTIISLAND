import test from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
globalThis.__SPOTI_ISLAND_NO_AUTO_START__ = true;

const {
    createBridge,
    toImageUrl,
    extractTrackId,
    extractArtists,
    intColorToHex,
    parseSpotifyLyricsResponse,
} = require("../../spicetify-extension/spoti-island-bridge.js");

test("toImageUrl converts spotify:image URIs to i.scdn.co URLs", () => {
    assert.equal(
        toImageUrl("spotify:image:ab67616d0000b273123456"),
        "https://i.scdn.co/image/ab67616d0000b273123456"
    );
    assert.equal(toImageUrl("https://i.scdn.co/image/abc"), "https://i.scdn.co/image/abc");
    assert.equal(toImageUrl(""), "");
});

test("extractTrackId and extractArtists handle Spotify 1.2 and 1.3+ shapes", () => {
    assert.equal(extractTrackId({ uri: "spotify:track:7abcXYZ" }), "7abcXYZ");
    assert.equal(
        extractArtists({ artists: [{ name: "A" }, { name: "B" }] }),
        "A, B"
    );
    assert.equal(
        extractArtists({
            metadata: { artist_name: "Primary", "artist_name:1": "Featured" },
        }),
        "Primary, Featured"
    );
});

test("parseSpotifyLyricsResponse parses signed ARGB color and synced lines", () => {
    const parsed = parseSpotifyLyricsResponse("track_1", {
        colors: { background: -14803426 },
        lyrics: {
            syncType: "LINE_SYNCED",
            lines: [
                {
                    startTimeMs: "10000",
                    words: "Line 1",
                    syllables: [
                        { startTimeMs: "10000", numChars: 5 },
                        { startTimeMs: "10400", numChars: 1 },
                    ],
                },
                { startTimeMs: "15000", words: "" },
                { startTimeMs: "20000", words: "Line 2" },
            ],
        },
    });

    assert.equal(parsed.syncType, "LINE_SYNCED");
    assert.equal(parsed.accentHex, "#1E1E1E");
    assert.equal(parsed.lines.length, 2);
    assert.equal(parsed.lines[0].startTimeMs, 10000);
    assert.equal(parsed.lines[0].endTimeMs, 15000);
    assert.equal(parsed.lines[0].words.length, 2);
    assert.equal(parsed.lines[0].words[0].text, "Line ");
    assert.equal(parsed.lines[0].words[1].text, "1");
    assert.equal(parsed.lines[1].text, "Line 2");
    assert.equal(intColorToHex(-1), "#FFFFFF");

    const syllableParsed = parseSpotifyLyricsResponse("track_2", {
        lyrics: {
            syncType: "SYLLABLE_SYNCED",
            lines: [{ startTimeMs: "5000", words: "La la" }],
        },
    });
    assert.equal(syllableParsed.syncType, "SYLLABLE_SYNCED");
    assert.equal(syllableParsed.lines[0].startTimeMs, 5000);
});

test("bridge handles seek <= 1 quirk, volume unmute, playback commands, and NONE lyrics fallback", async () => {
    const calls = {
        seek: [],
        volume: [],
        mute: [],
        next: 0,
        prev: 0,
        togglePlay: 0,
    };

    let currentVolume = 0.5;
    let isMuted = true;
    const listeners = {};
    const sentMessages = [];
    let socketInstance = null;

    class MockWebSocket {
        constructor(url) {
            this.url = url;
            this.readyState = 1;
            socketInstance = this;
        }
        send(data) {
            sentMessages.push(JSON.parse(data));
        }
        close() {
            this.readyState = 3;
        }
    }

    const mockSpicetify = {
        Player: {
            data: {
                item: {
                    uri: "spotify:track:t999",
                    name: "Song X",
                    artists: [{ name: "Artist X" }],
                    album: { name: "Album X" },
                    metadata: { image_large_url: "spotify:image:img999" },
                    duration: { milliseconds: 200000 },
                },
            },
            isPlaying: () => true,
            getDuration: () => 200000,
            getProgress: () => 12000,
            getVolume: () => currentVolume,
            setVolume: (v) => {
                currentVolume = v;
                calls.volume.push(v);
            },
            getMute: () => isMuted,
            setMute: (m) => {
                isMuted = m;
                calls.mute.push(m);
            },
            getHeart: () => false,
            getShuffle: () => false,
            getRepeat: () => 0,
            seek: (ms) => calls.seek.push(ms),
            next: () => calls.next++,
            back: () => calls.prev++,
            togglePlay: () => calls.togglePlay++,
            addEventListener: (ev, cb) => {
                listeners[ev] = cb;
            },
            removeEventListener: () => {},
        },
        CosmosAsync: {
            get: async () => {
                throw new Error("No lyrics on Spotify");
            },
        },
        Platform: {},
    };

    const bridge = createBridge({
        spicetify: mockSpicetify,
        WebSocket: MockWebSocket,
        fetch: async () => ({ ok: false }),
        localStorage: { getItem: () => null },
        setInterval: () => 1,
        clearInterval: () => {},
        setTimeout: (fn) => {
            fn();
            return 1;
        },
        clearTimeout: () => {},
    });

    bridge.start();
    socketInstance.onopen();

    // Wait a tick for async fetchTrackLyrics fallback to finish
    await new Promise((r) => setTimeout(r, 20));

    // Seek <= 1 must clamp to 0 so Spicetify doesn't treat 1 as 100%!
    bridge.handleServerMessage(JSON.stringify({ type: "command", action: "seek", positionMs: 1 }));
    bridge.handleServerMessage(JSON.stringify({ type: "command", action: "seek", positionMs: 42500 }));
    assert.deepEqual(calls.seek, [0, 42500]);

    // Volume delta unmutes and clamps
    bridge.handleServerMessage(JSON.stringify({ type: "command", action: "volume_delta", delta: 0.25 }));
    assert.equal(isMuted, false);
    assert.equal(calls.volume[0], 0.75);

    bridge.handleServerMessage(JSON.stringify({ type: "command", action: "set_volume", volume: 1.4 }));
    assert.equal(calls.volume[1], 1);

    bridge.handleServerMessage(JSON.stringify({ type: "command", action: "toggle_play" }));
    bridge.handleServerMessage(JSON.stringify({ type: "command", action: "next" }));
    bridge.handleServerMessage(JSON.stringify({ type: "command", action: "prev" }));
    assert.equal(calls.togglePlay, 1);
    assert.equal(calls.next, 1);
    assert.equal(calls.prev, 1);

    const lyricsMsg = sentMessages.find((m) => m.type === "lyrics");
    assert.ok(lyricsMsg);
    assert.equal(lyricsMsg.trackId, "t999");
    assert.equal(lyricsMsg.syncType, "NONE");

    const stateMsg = sentMessages.find((m) => m.type === "state");
    assert.ok(stateMsg);
    assert.equal(stateMsg.artUrl, "https://i.scdn.co/image/img999");

    bridge.stop();
});

test("bridge watchdog recovers from stuck CONNECTING socket and sends fresh hello and state", () => {
    const sockets = [];
    const intervals = [];
    const timeouts = [];
    let nowMs = 1000;

    class FlakyWebSocket {
        constructor(url) {
            this.url = url;
            this.readyState = 0; // CONNECTING
            this.sent = [];
            this.closed = false;
            sockets.push(this);
        }
        send(data) {
            this.sent.push(JSON.parse(data));
        }
        close() {
            this.closed = true;
            this.readyState = 3;
        }
    }

    const mockSpicetify = {
        Player: {
            data: { item: { uri: "spotify:track:t1", name: "Song", artists: [{ name: "Art" }] } },
            isPlaying: () => true,
            getDuration: () => 180000,
            getProgress: () => 5000,
            getVolume: () => 0.8,
            addEventListener: () => {},
            removeEventListener: () => {},
        },
        CosmosAsync: { get: async () => null },
        Platform: {},
    };

    const bridge = createBridge({
        spicetify: mockSpicetify,
        WebSocket: FlakyWebSocket,
        fetch: async () => ({ ok: false }),
        localStorage: { getItem: () => null },
        now: () => nowMs,
        setInterval: (fn) => {
            intervals.push(fn);
            return intervals.length;
        },
        clearInterval: () => {},
        setTimeout: (fn) => {
            timeouts.push(fn);
            return timeouts.length;
        },
        clearTimeout: () => {},
    });

    bridge.start();
    assert.equal(sockets.length, 1);

    // Simulate WebSocket stuck in CONNECTING for > 6000ms
    nowMs += 6500;
    intervals[0]();
    assert.equal(sockets[0].closed, true);
    assert.equal(timeouts.length, 1);

    // Trigger reconnect timeout -> new socket opens cleanly
    timeouts[0]();
    assert.equal(sockets.length, 2);
    sockets[1].readyState = 1;
    sockets[1].onopen();

    assert.ok(sockets[1].sent.some((m) => m.type === "hello"));
    assert.ok(sockets[1].sent.some((m) => m.type === "state" && m.trackId === "t1"));

    bridge.stop();
});

test("bridge uses fast reconnect cadence (500ms -> 1s -> 2s -> max 3s) and immediately pushes hello, state, and lyrics on open", async () => {
    const sockets = [];
    const scheduled = [];

    class ReconnectWebSocket {
        constructor(url) {
            this.url = url;
            this.readyState = 0;
            this.sent = [];
            this.closed = false;
            sockets.push(this);
        }
        send(data) {
            this.sent.push(JSON.parse(data));
        }
        close() {
            this.closed = true;
            this.readyState = 3;
        }
    }

    const mockSpicetify = {
        Player: {
            data: {
                item: {
                    uri: "spotify:track:fast1",
                    name: "Fast Reconnect Song",
                    artists: [{ name: "Artist Fast" }],
                },
            },
            isPlaying: () => true,
            getDuration: () => 180000,
            getProgress: () => 15000,
            getVolume: () => 0.7,
            addEventListener: () => {},
            removeEventListener: () => {},
        },
        CosmosAsync: {
            get: async () => ({
                lyrics: {
                    syncType: "LINE_SYNCED",
                    lines: [{ startTimeMs: "10000", words: "Instant sync line" }],
                },
            }),
        },
        Platform: {},
    };

    const bridge = createBridge({
        spicetify: mockSpicetify,
        WebSocket: ReconnectWebSocket,
        fetch: async () => ({ ok: false }),
        localStorage: { getItem: () => null },
        setInterval: () => 1,
        clearInterval: () => {},
        setTimeout: (fn, delay) => {
            scheduled.push({ fn, delay });
            return scheduled.length;
        },
        clearTimeout: () => {},
    });

    bridge.start();
    assert.equal(sockets.length, 1);

    // Simulate consecutive failed connection attempts -> 500, 1000, 2000, 3000, 3000
    for (let i = 0; i < 5; i++) {
        sockets[sockets.length - 1].readyState = 3;
        sockets[sockets.length - 1].onclose();
        const next = scheduled[scheduled.length - 1];
        next.fn();
    }

    assert.deepEqual(
        scheduled.map((s) => s.delay),
        [500, 1000, 2000, 3000, 3000]
    );

    // Now SpotiIsland opens: fresh socket connects and immediately pushes hello, state, and lyrics
    const liveSocket = sockets[sockets.length - 1];
    liveSocket.readyState = 1;
    liveSocket.onopen();
    await new Promise((r) => setTimeout(r, 20));

    assert.equal(liveSocket.sent[0].type, "hello");
    assert.equal(liveSocket.sent[1].type, "state");
    assert.equal(liveSocket.sent[1].trackId, "fast1");
    assert.ok(liveSocket.sent.some((m) => m.type === "lyrics" && m.trackId === "fast1" && m.syncType === "LINE_SYNCED"));

    // After a successful connection, a subsequent disconnect resets cadence back to 500ms
    liveSocket.readyState = 3;
    liveSocket.onclose();
    assert.equal(scheduled[scheduled.length - 1].delay, 500);

    // Reconnecting immediately sends cached lyrics synchronously on open
    scheduled[scheduled.length - 1].fn();
    const reconnectedSocket = sockets[sockets.length - 1];
    reconnectedSocket.readyState = 1;
    reconnectedSocket.onopen();
    assert.equal(reconnectedSocket.sent[0].type, "hello");
    assert.equal(reconnectedSocket.sent[1].type, "state");
    assert.equal(reconnectedSocket.sent[2].type, "lyrics");
    assert.equal(reconnectedSocket.sent[2].lines[0].text, "Instant sync line");

    bridge.stop();
});

test("bridge cleanly closes WebSocket on beforeunload and pagehide without scheduling reconnect", () => {
    for (const unloadEvent of ["beforeunload", "pagehide"]) {
        const winListeners = {};
        let reconnectCount = 0;
        let closeCode = null;
        let socketInstance = null;

        class MockWebSocket {
            constructor(url) {
                this.url = url;
                this.readyState = 1;
                this.closed = false;
                socketInstance = this;
            }
            send() {}
            close(code) {
                this.closed = true;
                this.readyState = 3;
                closeCode = code;
            }
        }

        const mockWindow = {
            addEventListener: (ev, cb) => {
                winListeners[ev] = cb;
            },
            removeEventListener: (ev, cb) => {
                if (winListeners[ev] === cb) {
                    delete winListeners[ev];
                }
            },
            document: {
                addEventListener: () => {},
                removeEventListener: () => {},
            },
        };

        const mockSpicetify = {
            Player: {
                data: { item: { uri: "spotify:track:u1", name: "Song", artists: [{ name: "Art" }] } },
                isPlaying: () => true,
                getDuration: () => 180000,
                getProgress: () => 5000,
                getVolume: () => 0.8,
                addEventListener: () => {},
                removeEventListener: () => {},
            },
            CosmosAsync: { get: async () => null },
            Platform: {},
        };

        const bridge = createBridge({
            spicetify: mockSpicetify,
            WebSocket: MockWebSocket,
            window: mockWindow,
            fetch: async () => ({ ok: false }),
            localStorage: { getItem: () => null },
            setInterval: () => 1,
            clearInterval: () => {},
            setTimeout: () => {
                reconnectCount++;
                return reconnectCount;
            },
            clearTimeout: () => {},
        });

        bridge.start();
        assert.equal(typeof winListeners[unloadEvent], "function");

        // Trigger Spotify window unload
        winListeners[unloadEvent]();
        assert.equal(socketInstance.closed, true);
        assert.equal(closeCode, 1000);
        assert.equal(reconnectCount, 0);
        assert.equal(winListeners.beforeunload, undefined);
        assert.equal(winListeners.pagehide, undefined);
    }
});

