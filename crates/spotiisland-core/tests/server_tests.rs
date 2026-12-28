use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use spotiisland_core::protocol::BridgeCommand;
use spotiisland_core::server::{BridgeEvent, SpicetifyBridgeServer};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

#[tokio::test]
async fn loopback_websocket_allows_spotify_origin_exchanges_state_lyrics_and_commands() {
    let server = SpicetifyBridgeServer::new(0);
    let mut events = server.subscribe();
    let port = server.start().await.expect("server should start");
    assert!(port > 0);
    assert_eq!(server.actual_port(), port);

    let mut req = format!("ws://127.0.0.1:{port}")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Origin",
        HeaderValue::from_static("https://xpui.app.spotify.com"),
    );

    let (mut ws_client, _resp) = tokio_tungstenite::connect_async(req)
        .await
        .expect("trusted origin should connect");

    // Wait for ConnectionChanged(true)
    let conn_evt = timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(BridgeEvent::ConnectionChanged(true)) = events.recv().await {
                return true;
            }
        }
    })
    .await
    .expect("timed out waiting for ConnectionChanged(true)");
    assert!(conn_evt);
    assert!(server.is_connected());

    // Send state message
    let state_msg = r#"{
        "type": "state",
        "trackId": "track_ws_1",
        "title": "Test Song",
        "artist": "Test Artist",
        "isPlaying": true,
        "positionMs": 12000,
        "durationMs": 180000,
        "volume": 0.65
    }"#;
    ws_client
        .send(Message::Text(state_msg.into()))
        .await
        .unwrap();

    let received_state = timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(BridgeEvent::StateReceived(s)) = events.recv().await {
                return s;
            }
        }
    })
    .await
    .expect("timed out waiting for StateReceived");
    assert_eq!(received_state.track_id, "track_ws_1");
    assert!((received_state.volume - 0.65).abs() < 1e-2);

    // Send lyrics message (including non-array "words" field to test FlexibleWordList)
    let lyrics_msg = r#"{
        "type": "lyrics",
        "trackId": "track_ws_1",
        "syncType": "LINE_SYNCED",
        "provider": "Spotify",
        "lines": [
            { "startTimeMs": 5000, "words": "Ignored", "text": "Line 1" }
        ]
    }"#;
    ws_client
        .send(Message::Text(lyrics_msg.into()))
        .await
        .unwrap();

    let received_lyrics = timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(BridgeEvent::LyricsReceived(l)) = events.recv().await {
                return l;
            }
        }
    })
    .await
    .expect("timed out waiting for LyricsReceived");
    assert!(received_lyrics.is_synced());
    assert_eq!(received_lyrics.lines[0].text, "Line 1");

    // Send seek command from server -> client
    let sent = server
        .send_command(&BridgeCommand::Seek {
            position_ms: 33_000,
        })
        .await;
    assert!(sent);

    let msg = timeout(Duration::from_secs(3), ws_client.next())
        .await
        .expect("timed out waiting for command")
        .unwrap()
        .unwrap();
    let Message::Text(cmd_json) = msg else {
        panic!("expected text frame");
    };
    assert!(cmd_json.contains("\"action\":\"seek\""));
    assert!(cmd_json.contains("\"positionMs\":33000"));

    let _ = ws_client.close(None).await;
    server.stop().await;
}

#[tokio::test]
async fn loopback_websocket_rejects_untrusted_origin() {
    let server = SpicetifyBridgeServer::new(0);
    let port = server.start().await.unwrap();

    let mut req = format!("ws://127.0.0.1:{port}")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Origin",
        HeaderValue::from_static("https://evil.example.com"),
    );

    let result = tokio_tungstenite::connect_async(req).await;
    assert!(result.is_err(), "untrusted origin should be rejected");

    server.stop().await;
}

#[tokio::test]
async fn loopback_websocket_replaces_stale_connection_cleanly_on_reconnect() {
    let server = SpicetifyBridgeServer::new(0);
    let port = server.start().await.unwrap();
    let url = format!("ws://127.0.0.1:{port}");

    let (mut client1, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(server.is_connected());

    let (mut client2, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(server.is_connected());

    let sent = server
        .send_command(&BridgeCommand::SetVolume { volume: 0.45 })
        .await;
    assert!(sent);

    let msg = timeout(Duration::from_secs(3), client2.next())
        .await
        .expect("client2 should receive command")
        .unwrap()
        .unwrap();
    let Message::Text(json) = msg else {
        panic!("expected text message");
    };
    assert!(json.contains("\"volume\":0.45"));

    let _ = client1.close(None).await;
    let _ = client2.close(None).await;
    server.stop().await;
}

#[test]
fn origin_validation_matches_trusted_hosts_and_schemes() {
    assert!(SpicetifyBridgeServer::is_origin_allowed(None));
    assert!(SpicetifyBridgeServer::is_origin_allowed(Some("")));
    assert!(SpicetifyBridgeServer::is_origin_allowed(Some("null")));
    assert!(SpicetifyBridgeServer::is_origin_allowed(Some("spotify:app:xpui")));
    assert!(SpicetifyBridgeServer::is_origin_allowed(Some("xpui://app")));
    assert!(SpicetifyBridgeServer::is_origin_allowed(Some("https://xpui.app.spotify.com")));
    assert!(SpicetifyBridgeServer::is_origin_allowed(Some("https://open.spotify.com")));
    assert!(SpicetifyBridgeServer::is_origin_allowed(Some("http://localhost:3000")));
    assert!(SpicetifyBridgeServer::is_origin_allowed(Some("http://127.0.0.1:29741")));
    assert!(SpicetifyBridgeServer::is_origin_allowed(Some("http://[::1]:29741")));

    assert!(!SpicetifyBridgeServer::is_origin_allowed(Some("https://evil.example.com")));
    assert!(!SpicetifyBridgeServer::is_origin_allowed(Some("https://xpui.app.spotify.com.evil.com")));
    assert!(!SpicetifyBridgeServer::is_origin_allowed(Some("not-a-valid-uri")));
}
