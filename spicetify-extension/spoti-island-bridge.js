// NAME: SpotiIsland Bridge
// AUTHOR: SpotiIsland
// DESCRIPTION: Connects Spotify Desktop (via Spicetify) to the SpotiIsland Windows Dynamic Island overlay.

(function () {
    "use strict";

    const DEFAULT_PORT = 29741;
    const POLL_INTERVAL_MS = 300;
    const LYRICS_CACHE_LIMIT = 50;
    const RECONNECT_DELAYS_MS = [500, 1000, 2000, 3000];

    function clamp(value, min, max) {
        return Math.min(max, Math.max(min, value));
    }

    function toImageUrl(rawUri) {
        if (!rawUri || typeof rawUri !== "string") {
            return "";
        }
        if (rawUri.startsWith("spotify:image:")) {
            const id = rawUri.slice("spotify:image:".length);
            return id ? "https://i.scdn.co/image/" + id : "";
        }
        if (rawUri.startsWith("https://") || rawUri.startsWith("http://")) {
            return rawUri;
        }
        return "";
    }

    function extractTrackId(item) {
        const uri = item?.uri;
        if (typeof uri === "string" && uri.startsWith("spotify:track:")) {
            return uri.slice("spotify:track:".length);
        }
        if (typeof uri === "string" && uri.includes(":")) {
            const parts = uri.split(":");
            return parts[parts.length - 1] || uri;
        }
        return item?.uid || "";
    }

    function extractArtists(item) {
        if (Array.isArray(item?.artists) && item.artists.length > 0) {
            const names = item.artists.map((a) => a?.name).filter(Boolean);
            if (names.length > 0) {
                return names.join(", ");
            }
        }

        const meta = item?.metadata || {};
        const list = [];
        if (meta.artist_name) {
            list.push(meta.artist_name);
        }
        for (let i = 1; i <= 10; i++) {
            const extra = meta["artist_name:" + i];
            if (extra) {
                list.push(extra);
            } else if (i > 1) {
                break;
            }
        }
        return list.join(", ");
    }

    function extractRawAndHttpArt(item) {
        const meta = item?.metadata || {};
        const candidates = [
            meta.image_xlarge_url,
            meta.image_large_url,
            meta.image_url,
            item?.images?.[0]?.url,
            item?.album?.images?.[0]?.url,
        ].filter((v) => typeof v === "string" && v.length > 0);

        let rawUri = "";
        let httpUrl = "";
        for (const candidate of candidates) {
            if (!rawUri && candidate.startsWith("spotify:image:")) {
                rawUri = candidate;
            }
            if (!httpUrl) {
                const converted = toImageUrl(candidate);
                if (converted) {
                    httpUrl = converted;
                }
            }
        }

        if (!rawUri && candidates.length > 0) {
            rawUri = candidates[0];
        }

        return { rawUri, httpUrl };
    }

    function intColorToHex(colorInt) {
        if (typeof colorInt !== "number" || !Number.isFinite(colorInt)) {
            return null;
        }
        const rgb = (colorInt >>> 0) & 0x00ffffff;
        if (rgb === 0) {
            return null;
        }
        return "#" + rgb.toString(16).padStart(6, "0").toUpperCase();
    }

    function parseSpotifyLyricsResponse(trackId, data) {
        const lyricsObj = data?.lyrics;
        if (!lyricsObj || !Array.isArray(lyricsObj.lines) || lyricsObj.lines.length === 0) {
            return {
                type: "lyrics",
                trackId,
                syncType: "NONE",
                provider: "Spotify",
                accentHex: null,
                lines: [],
            };
        }

        const rawSync = String(lyricsObj.syncType || "").toUpperCase();
        const isSynced = rawSync === "LINE_SYNCED" || rawSync === "SYLLABLE_SYNCED" || rawSync === "WORD_SYNCED";
        const syncType = isSynced ? rawSync : "UNSYNCED";
        const accentHex = intColorToHex(data?.colors?.background);

        const rawLines = lyricsObj.lines.map((line) => {
            const rawText = typeof line?.words === "string" ? line.words : "";
            const trimmedText = rawText.trim();
            let parsedWords = null;

            if (isSynced && trimmedText && Array.isArray(line?.syllables) && line.syllables.length > 0) {
                const temp = [];
                let cursor = 0;
                for (const syl of line.syllables) {
                    const start = Number(syl?.startTimeMs);
                    const count = Number(syl?.numChars);
                    if (!Number.isFinite(start) || !Number.isFinite(count) || count <= 0 || cursor >= rawText.length) {
                        continue;
                    }
                    const text = rawText.slice(cursor, cursor + count);
                    cursor += count;
                    if (text) {
                        temp.push({
                            startTimeMs: Math.max(0, Math.round(start)),
                            endTimeMs: Number(syl?.endTimeMs) > start ? Math.round(Number(syl.endTimeMs)) : null,
                            text,
                        });
                    }
                }
                if (temp.length > 0) {
                    parsedWords = temp.map((w, idx) => ({
                        startTimeMs: w.startTimeMs,
                        endTimeMs: w.endTimeMs ?? (idx + 1 < temp.length ? Math.max(w.startTimeMs + 40, temp[idx + 1].startTimeMs) : w.startTimeMs + 450),
                        text: w.text,
                    }));
                }
            }

            return {
                startTimeMs: isSynced ? Math.max(0, Number(line?.startTimeMs) || 0) : -1,
                endTimeMs:
                    isSynced && Number(line?.endTimeMs) > 0 ? Number(line.endTimeMs) : null,
                text: trimmedText,
                words: parsedWords,
            };
        });

        if (isSynced) {
            rawLines.sort((a, b) => a.startTimeMs - b.startTimeMs);
        }

        const finalLines = [];
        for (let i = 0; i < rawLines.length; i++) {
            const entry = rawLines[i];
            if (!entry.text) {
                if (
                    isSynced &&
                    finalLines.length > 0 &&
                    finalLines[finalLines.length - 1].endTimeMs == null &&
                    entry.startTimeMs > finalLines[finalLines.length - 1].startTimeMs
                ) {
                    finalLines[finalLines.length - 1].endTimeMs = entry.startTimeMs;
                }
                continue;
            }

            let endTimeMs = entry.endTimeMs;
            if (isSynced && endTimeMs == null) {
                for (let j = i + 1; j < rawLines.length; j++) {
                    if (rawLines[j].startTimeMs > entry.startTimeMs) {
                        endTimeMs = rawLines[j].startTimeMs;
                        break;
                    }
                }
            }

            const lineOut = {
                startTimeMs: entry.startTimeMs,
                text: entry.text,
                endTimeMs,
            };
            if (entry.words && entry.words.length > 0) {
                if (endTimeMs && endTimeMs > entry.words[entry.words.length - 1].startTimeMs) {
                    const last = entry.words[entry.words.length - 1];
                    last.endTimeMs = Math.max(last.startTimeMs + 40, Math.min(endTimeMs, last.startTimeMs + 2500));
                }
                lineOut.words = entry.words;
            }
            finalLines.push(lineOut);
        }

        if (finalLines.length === 0) {
            return {
                type: "lyrics",
                trackId,
                syncType: "NONE",
                provider: "Spotify",
                accentHex: null,
                lines: [],
            };
        }

        return {
            type: "lyrics",
            trackId,
            syncType,
            provider: "Spotify",
            accentHex,
            lines: finalLines,
        };
    }

    function createBridge(deps) {
        const spicetify = deps.spicetify;
        const WebSocketCtor = deps.WebSocket;
        const fetchFn = deps.fetch;
        const storage = deps.localStorage;
        const setTimeoutFn = deps.setTimeout || globalThis.setTimeout;
        const clearTimeoutFn = deps.clearTimeout || globalThis.clearTimeout;
        const setIntervalFn = deps.setInterval || globalThis.setInterval;
        const clearIntervalFn = deps.clearInterval || globalThis.clearInterval;
        const nowFn = deps.now || (() => Date.now());

        const win = deps.window || (typeof window !== "undefined" ? window : null);

        let ws = null;
        let stopped = false;
        let reconnectTimer = null;
        let pollTimer = null;
        let reconnectAttempt = 0;
        let connectStartedAt = 0;
        let lastSnapshot = null;
        let lastSentAt = 0;
        let lastTrackId = "";
        const lyricsCache = new Map();

        function getPort() {
            try {
                const raw = storage?.getItem?.("spoti_island_port");
                const parsed = Number(raw);
                if (Number.isInteger(parsed) && parsed > 0 && parsed <= 65535) {
                    return parsed;
                }
            } catch {
                // Ignore storage restrictions.
            }
            return DEFAULT_PORT;
        }

        function cacheSet(trackId, payload) {
            if (!trackId) return;
            if (lyricsCache.has(trackId)) {
                lyricsCache.delete(trackId);
            } else if (lyricsCache.size >= LYRICS_CACHE_LIMIT) {
                const oldestKey = lyricsCache.keys().next().value;
                if (oldestKey !== undefined) {
                    lyricsCache.delete(oldestKey);
                }
            }
            lyricsCache.set(trackId, payload);
        }

        function readPlayerState() {
            const player = spicetify.Player;
            const data = player.data;
            const item = data?.item;
            const trackId = extractTrackId(item);
            const { rawUri, httpUrl } = extractRawAndHttpArt(item);

            const isPaused =
                typeof player.isPlaying === "function"
                    ? !player.isPlaying()
                    : Boolean(data?.isPaused ?? data?.is_paused ?? true);

            const durationMs =
                Number(player.getDuration?.() ?? item?.duration?.milliseconds ?? data?.duration ?? 0) || 0;
            const positionMs = Math.max(0, Number(player.getProgress?.() ?? 0) || 0);
            const volume = clamp(Number(player.getVolume?.() ?? 1) || 0, 0, 1);

            return {
                rawImageUri: rawUri,
                state: {
                    type: "state",
                    trackId,
                    title: item?.name || item?.metadata?.title || "",
                    artist: extractArtists(item),
                    album: item?.album?.name || item?.metadata?.album_title || "",
                    artUrl: httpUrl,
                    isPlaying: Boolean(item) && !isPaused,
                    positionMs,
                    durationMs,
                    volume,
                    isMuted: Boolean(player.getMute?.()),
                    isLiked: Boolean(player.getHeart?.()),
                    isShuffle: Boolean(player.getShuffle?.()),
                    repeatMode: clamp(Number(player.getRepeat?.() ?? 0) || 0, 0, 2),
                    timestampMs: nowFn(),
                },
            };
        }

        function sendJson(obj) {
            if (!ws || ws.readyState !== 1) {
                return false;
            }
            try {
                ws.send(JSON.stringify(obj));
                return true;
            } catch {
                return false;
            }
        }

        function pushState(force) {
            const { state } = readPlayerState();
            const now = nowFn();

            if (!force && lastSnapshot) {
                const elapsed = Math.max(0, now - lastSnapshot.timestampMs);
                const expectedPos = lastSnapshot.isPlaying
                    ? lastSnapshot.positionMs + elapsed
                    : lastSnapshot.positionMs;
                const posDrift = Math.abs(state.positionMs - expectedPos);

                const sameCore =
                    state.trackId === lastSnapshot.trackId &&
                    state.title === lastSnapshot.title &&
                    state.isPlaying === lastSnapshot.isPlaying &&
                    Math.abs(state.volume - lastSnapshot.volume) < 0.004 &&
                    state.isMuted === lastSnapshot.isMuted &&
                    state.isLiked === lastSnapshot.isLiked &&
                    state.isShuffle === lastSnapshot.isShuffle &&
                    state.repeatMode === lastSnapshot.repeatMode;

                const heartbeatDue = state.isPlaying && now - lastSentAt >= 1000;
                if (sameCore && posDrift <= 400 && !heartbeatDue) {
                    return;
                }
            }

            if (sendJson(state)) {
                lastSnapshot = state;
                lastSentAt = now;
            }
        }

        async function getAccessTokenFallback() {
            const directToken = spicetify.Platform?.Session?.accessToken;
            if (typeof directToken === "string" && directToken.length > 0) {
                return directToken;
            }
            try {
                const authState = await spicetify.Platform?.AuthorizationAPI?.getState?.();
                return authState?.token?.accessToken || authState?.accessToken || null;
            } catch {
                return null;
            }
        }

        async function fetchTrackLyrics(trackId, rawImageUri, forceRefresh) {
            if (!trackId) {
                return;
            }

            if (!forceRefresh && lyricsCache.has(trackId)) {
                sendJson(lyricsCache.get(trackId));
                return;
            }

            const baseEndpoint = `https://spclient.wg.spotify.com/color-lyrics/v2/track/${encodeURIComponent(trackId)}`;
            const query = "?format=json&vocalRemoval=false&market=from_token";
            let rawResponse = null;

            // Strategy 1: CosmosAsync with image URI (matches Spotify desktop client)
            if (rawImageUri) {
                try {
                    const urlWithImage = `${baseEndpoint}/image/${encodeURIComponent(rawImageUri)}${query}`;
                    rawResponse = await spicetify.CosmosAsync.get(urlWithImage);
                } catch {
                    rawResponse = null;
                }
            }

            // Strategy 2: CosmosAsync without image URI
            if (!rawResponse?.lyrics?.lines?.length) {
                try {
                    rawResponse = await spicetify.CosmosAsync.get(baseEndpoint + query);
                } catch {
                    rawResponse = null;
                }
            }

            // Strategy 3: Direct fetch with session Bearer token
            if (!rawResponse?.lyrics?.lines?.length && typeof fetchFn === "function") {
                try {
                    const token = await getAccessTokenFallback();
                    if (token) {
                        const res = await fetchFn(baseEndpoint + query, {
                            headers: {
                                "app-platform": "WebPlayer",
                                authorization: "Bearer " + token,
                            },
                        });
                        if (res && res.ok) {
                            rawResponse = await res.json();
                        }
                    }
                } catch {
                    rawResponse = null;
                }
            }

            const payload = parseSpotifyLyricsResponse(trackId, rawResponse);
            cacheSet(trackId, payload);

            // Only push if track hasn't changed while awaiting network
            const currentTrackId = readPlayerState().state.trackId;
            if (!currentTrackId || currentTrackId === trackId) {
                sendJson(payload);
            }
        }

        function handleSongChange(forceLyrics) {
            const { state, rawImageUri } = readPlayerState();
            lastTrackId = state.trackId;
            pushState(true);
            if (state.trackId) {
                void fetchTrackLyrics(state.trackId, rawImageUri, Boolean(forceLyrics));
            }
        }

        function applySeek(positionMs) {
            // Spicetify.Player.seek(pos) treats 0 < pos <= 1 as percentage!
            const targetMs = Math.max(0, Math.round(Number(positionMs) || 0));
            const safeMs = targetMs <= 1 ? 0 : targetMs;
            try {
                spicetify.Player.seek?.(safeMs);
            } catch {
                // Ignore transient Spicetify player seek errors.
            }
        }

        function applySetVolume(volume) {
            const clamped = clamp(Number(volume) || 0, 0, 1);
            if (clamped > 0 && spicetify.Player.getMute?.()) {
                spicetify.Player.setMute?.(false);
            }
            spicetify.Player.setVolume(clamped);
        }

        function handleCommand(msg) {
            const player = spicetify.Player;
            switch (msg.action) {
                case "toggle_play":
                case "play_pause":
                    player.togglePlay?.();
                    pushState(true);
                    break;
                case "play":
                    player.play?.();
                    pushState(true);
                    break;
                case "pause":
                    player.pause?.();
                    pushState(true);
                    break;
                case "next":
                    player.next?.();
                    setTimeoutFn(() => handleSongChange(false), 120);
                    break;
                case "prev":
                case "previous":
                    player.back?.();
                    setTimeoutFn(() => handleSongChange(false), 120);
                    break;
                case "seek":
                    applySeek(msg.positionMs);
                    pushState(true);
                    setTimeoutFn(() => pushState(true), 120);
                    break;
                case "set_volume":
                    applySetVolume(msg.volume);
                    pushState(true);
                    break;
                case "volume_delta": {
                    const current = clamp(Number(player.getVolume?.() ?? 1) || 0, 0, 1);
                    const delta = Number(msg.delta) || 0;
                    applySetVolume(current + delta);
                    pushState(true);
                    break;
                }
                case "toggle_mute":
                    player.toggleMute?.();
                    pushState(true);
                    break;
                case "toggle_like":
                    player.toggleHeart?.();
                    pushState(true);
                    break;
                case "toggle_shuffle":
                    player.toggleShuffle?.();
                    pushState(true);
                    break;
                case "cycle_repeat":
                    player.toggleRepeat?.();
                    pushState(true);
                    break;
                case "request_lyrics": {
                    const { state, rawImageUri } = readPlayerState();
                    const targetId = msg.trackId || state.trackId;
                    if (targetId) {
                        void fetchTrackLyrics(targetId, rawImageUri, true);
                    }
                    break;
                }
                case "request_state":
                    pushState(true);
                    break;
            }
        }

        function handleServerMessage(rawData) {
            if (typeof rawData !== "string") return;
            let msg;
            try {
                msg = JSON.parse(rawData);
            } catch {
                return;
            }
            if (!msg || typeof msg.type !== "string") return;

            if (msg.type === "ping") {
                sendJson({ type: "pong", timestampMs: msg.timestampMs || nowFn() });
            } else if (msg.type === "command") {
                handleCommand(msg);
            }
        }

        function scheduleReconnect() {
            if (stopped || reconnectTimer != null) {
                return;
            }
            const idx = Math.min(reconnectAttempt, RECONNECT_DELAYS_MS.length - 1);
            const delayMs = RECONNECT_DELAYS_MS[idx];
            reconnectAttempt++;
            reconnectTimer = setTimeoutFn(() => {
                reconnectTimer = null;
                connect();
            }, delayMs);
        }

        function connect() {
            if (stopped) return;
            if (ws && (ws.readyState === 0 || ws.readyState === 1)) {
                return;
            }
            const url = `ws://127.0.0.1:${getPort()}`;
            connectStartedAt = nowFn();
            let socket;
            try {
                socket = new WebSocketCtor(url);
            } catch {
                scheduleReconnect();
                return;
            }
            ws = socket;

            socket.onopen = () => {
                if (stopped || ws !== socket) return;
                reconnectAttempt = 0;
                lastSnapshot = null;
                lastTrackId = "";
                sendJson({ type: "hello", client: "spicetify", version: "1.1.0" });
                const { state } = readPlayerState();
                const cachedLyrics = state.trackId ? lyricsCache.get(state.trackId) : null;
                handleSongChange(cachedLyrics?.syncType === "NONE");
            };

            socket.onmessage = (event) => {
                if (stopped || ws !== socket) return;
                handleServerMessage(event?.data);
            };

            socket.onclose = () => {
                if (ws !== socket) return;
                ws = null;
                scheduleReconnect();
            };

            socket.onerror = () => {
                // onclose handles reconnect
            };
        }

        function reconnectNowIfDisconnected() {
            if (stopped) return false;
            if (!ws || ws.readyState >= 2) {
                ws = null;
                reconnectAttempt = 0;
                if (reconnectTimer != null) {
                    clearTimeoutFn(reconnectTimer);
                    reconnectTimer = null;
                }
                connect();
                return true;
            }
            return false;
        }

        const onSongChange = () => {
            reconnectNowIfDisconnected();
            handleSongChange(false);
        };
        const onPlayPause = () => {
            reconnectNowIfDisconnected();
            pushState(true);
        };
        const onProgress = () => pushState(false);
        const onWindowWake = () => {
            if (stopped) return;
            if (!reconnectNowIfDisconnected() && ws && ws.readyState === 1) {
                pushState(true);
            }
        };
        const onWindowUnload = () => {
            stop();
        };

        function start() {
            stopped = false;
            spicetify.Player.addEventListener("songchange", onSongChange);
            spicetify.Player.addEventListener("onplaypause", onPlayPause);
            spicetify.Player.addEventListener("onprogress", onProgress);
            win?.addEventListener?.("focus", onWindowWake);
            win?.addEventListener?.("online", onWindowWake);
            win?.addEventListener?.("beforeunload", onWindowUnload);
            win?.addEventListener?.("pagehide", onWindowUnload);
            win?.document?.addEventListener?.("visibilitychange", onWindowWake);

            pollTimer = setIntervalFn(() => {
                if (stopped) return;
                if (!ws && reconnectTimer == null) {
                    connect();
                } else if (ws && ws.readyState === 0 && nowFn() - connectStartedAt > 6000) {
                    const stuckSocket = ws;
                    ws = null;
                    try {
                        stuckSocket.onopen = null;
                        stuckSocket.onmessage = null;
                        stuckSocket.onerror = null;
                        stuckSocket.onclose = null;
                        stuckSocket.close();
                    } catch {
                        // ignore
                    }
                    scheduleReconnect();
                } else if (ws && ws.readyState >= 2) {
                    ws = null;
                    scheduleReconnect();
                }

                if (ws && ws.readyState === 1) {
                    const currentId = readPlayerState().state.trackId;
                    if (currentId && currentId !== lastTrackId) {
                        handleSongChange(false);
                    } else {
                        pushState(false);
                    }
                }
            }, POLL_INTERVAL_MS);

            connect();
        }

        function stop() {
            stopped = true;
            spicetify.Player.removeEventListener?.("songchange", onSongChange);
            spicetify.Player.removeEventListener?.("onplaypause", onPlayPause);
            spicetify.Player.removeEventListener?.("onprogress", onProgress);
            win?.removeEventListener?.("focus", onWindowWake);
            win?.removeEventListener?.("online", onWindowWake);
            win?.removeEventListener?.("beforeunload", onWindowUnload);
            win?.removeEventListener?.("pagehide", onWindowUnload);
            win?.document?.removeEventListener?.("visibilitychange", onWindowWake);

            if (reconnectTimer != null) {
                clearTimeoutFn(reconnectTimer);
                reconnectTimer = null;
            }
            if (pollTimer != null) {
                clearIntervalFn(pollTimer);
                pollTimer = null;
            }
            if (ws) {
                const activeSocket = ws;
                ws = null;
                try {
                    activeSocket.onopen = null;
                    activeSocket.onmessage = null;
                    activeSocket.onerror = null;
                    activeSocket.onclose = null;
                    activeSocket.close(1000, "Spotify closing");
                } catch {
                    // ignore
                }
            }
        }

        return {
            start,
            stop,
            pushState,
            fetchTrackLyrics,
            handleServerMessage,
            readPlayerState,
        };
    }

    function waitForSpicetifyAndStart() {
        if (typeof window === "undefined" || globalThis.__SPOTI_ISLAND_NO_AUTO_START__) {
            return;
        }

        function tryInit() {
            if (typeof Spicetify !== "undefined" && Spicetify?.Player) {
                const bridge = createBridge({
                    spicetify: Spicetify,
                    WebSocket: globalThis.WebSocket,
                    fetch: globalThis.fetch?.bind(globalThis),
                    localStorage: globalThis.localStorage,
                });
                bridge.start();
                globalThis.__SpotiIslandBridge = bridge;
                return;
            }
            setTimeout(tryInit, 200);
        }

        tryInit();
    }

    if (typeof module !== "undefined" && module.exports) {
        module.exports = {
            createBridge,
            toImageUrl,
            extractTrackId,
            extractArtists,
            intColorToHex,
            parseSpotifyLyricsResponse,
        };
    }

    waitForSpicetifyAndStart();
})();
