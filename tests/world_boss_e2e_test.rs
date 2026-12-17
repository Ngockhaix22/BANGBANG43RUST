//! End-to-end WebSocket + Sixcube test verifying World Boss lobby sync
//! (`C60002` -> `S1952` + `S60003`, `C556`/`C557`) and live arena entry (`C350` -> `S1705 map=40002 room_type=7` -> `C552` -> `S1550`/`S1586`).

use bangbang_rust_backend::config::ServerConfig;
use bangbang_rust_backend::db::DbStore;
use bangbang_rust_backend::gateway::{start_gateway_with_state, GatewayState};
use bangbang_rust_backend::sixcube::{
    encode_sixcube_frame, BinReader, BinWriter, SixcubeFrame, SixcubeParser, C_BATTLE_ENTER,
    C_BIND, C_ENTER, C_ENTER_WORLD_BOSS, C_LOGIN, C_SYNC, C_WORLD_BOSS_META, C_WORLD_BOSS_OPEN,
    HANDSHAKE_BYTES, S_AUTH_OK, S_BATTLE_START, S_SCENE_ENTERED, S_SCENE_SELF, S_WORLD_BOSS_META,
    S_WORLD_BOSS_RANK, S_WORLD_BOSS_STATE,
};
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

struct WsClient {
    ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    parser: SixcubeParser,
    queued: Vec<SixcubeFrame>,
}

impl WsClient {
    async fn connect(url: &str) -> Self {
        let (mut ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .expect("ws connect");
        let first = tokio::time::timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("handshake timeout")
            .expect("stream ended")
            .expect("ws err");
        match first {
            Message::Binary(b) => {
                assert!(b.len() >= 2 && b[0] == HANDSHAKE_BYTES[0] && b[1] == HANDSHAKE_BYTES[1]);
                let mut parser = SixcubeParser::new();
                let queued = if b.len() > 2 {
                    parser.push(&b[2..]).unwrap()
                } else {
                    Vec::new()
                };
                Self { ws, parser, queued }
            }
            other => panic!("expected binary handshake, got {:?}", other),
        }
    }

    async fn send(&mut self, mid: u16, payload: &[u8]) {
        let frame = encode_sixcube_frame(mid, payload).unwrap();
        self.ws.send(Message::Binary(frame.into())).await.unwrap();
    }

    async fn recv(&mut self) -> SixcubeFrame {
        if !self.queued.is_empty() {
            return self.queued.remove(0);
        }
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(3), self.ws.next())
                .await
                .expect("recv timeout")
                .expect("stream ended")
                .expect("ws err");
            if let Message::Binary(b) = msg {
                let mut frames = self.parser.push(&b).unwrap();
                if !frames.is_empty() {
                    let first = frames.remove(0);
                    self.queued.extend(frames);
                    return first;
                }
            }
        }
    }

    async fn wait_for(&mut self, target_mid: u16) -> SixcubeFrame {
        for _ in 0..80 {
            let f = self.recv().await;
            if f.msg_id == target_mid {
                return f;
            }
        }
        panic!("did not receive msg_id {}", target_mid);
    }
}

#[tokio::test]
async fn world_boss_meta_sync_and_40002_entry_e2e() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "bb_wb_e2e_{}",
        bangbang_rust_backend::world_boss_store::now_ms()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db_copy = tmp_dir.join("wb_test_copy.sqlite3");
    std::fs::copy("data/bangbang_test.sqlite3", &db_copy).expect("copy test db");

    let mut cfg = ServerConfig::default();
    cfg.bind_addr = "127.0.0.1:0".to_string();
    let db = DbStore::open(db_copy.to_str().unwrap()).expect("open db copy");
    let sess = db
        .register("wb_tester", "pw-wb-123")
        .or_else(|_| db.login("wb_tester", "pw-wb-123", "127.0.0.1"))
        .expect("register/login");
    let gw_state = GatewayState::new_with_db(
        cfg,
        std::sync::Arc::new(bangbang_rust_backend::lobby::SystemClock::new()),
        Some(db),
    );

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let running = start_gateway_with_state(gw_state, shutdown_rx)
        .await
        .expect("start gateway");
    let addr = running.local_addr;

    // 1. Login on AUTH WS -> get account_id & session_key
    let mut login = WsClient::connect(&format!("ws://{}/html5/ws?role=AUTH", addr)).await;
    let mut lw = BinWriter::new();
    lw.u8(0).string("wb_tester").string(&sess.login_token);
    for _ in 0..6 {
        lw.string("");
    }
    lw.u32(0);
    login.send(C_LOGIN, &lw.finish()).await;
    let auth = login.wait_for(S_AUTH_OK).await;
    let mut ar = BinReader::new(&auth.payload);
    let session_key = ar.u32().unwrap();
    let _expires = ar.u32().unwrap();
    let _has_char = ar.u32().unwrap();
    let account_id = ar.u32().unwrap();

    // 2. Bind + Enter + Sync on GATE WS
    let mut gate = WsClient::connect(&format!("ws://{}/html5/ws?role=GATE", addr)).await;
    let mut bw = BinWriter::new();
    bw.u32(session_key).u32(account_id);
    gate.send(C_BIND, &bw.finish()).await;
    gate.send(C_ENTER, &[]).await;
    gate.send(C_SYNC, &[]).await;

    // C_SYNC should immediately push initial S1951 + S1952
    let f1951 = gate.wait_for(S_WORLD_BOSS_STATE).await;
    let mut r1951 = BinReader::new(&f1951.payload);
    assert_eq!(r1951.i32().unwrap(), 8); // activity
    assert_eq!(r1951.i32().unwrap(), 2); // RUNNING
    let f1952 = gate.wait_for(S_WORLD_BOSS_RANK).await;
    let mut r1952 = BinReader::new(&f1952.payload);
    assert_eq!(r1952.i32().unwrap(), 8);
    assert_eq!(r1952.i32().unwrap(), 10_000_000);
    assert_eq!(r1952.i32().unwrap(), 10_000_000);

    // 3. Send C60002 (META_REQUEST v1) + C556 (UI OPEN) -> assert S60003 valid JSON
    gate.send(C_WORLD_BOSS_META, &[1u8]).await;
    let f60003 = gate.wait_for(S_WORLD_BOSS_META).await;
    let json_len = u16::from_le_bytes([f60003.payload[0], f60003.payload[1]]) as usize;
    let json_str = std::str::from_utf8(&f60003.payload[2..2 + json_len]).unwrap();
    let meta: serde_json::Value = serde_json::from_str(json_str).unwrap();
    assert_eq!(meta["version"], 1);
    assert_eq!(meta["activity"], 8);
    assert_eq!(meta["state"], 2);
    assert_eq!(meta["hp"], 10_000_000);
    assert_eq!(meta["max_hp"], 10_000_000);

    gate.send(C_WORLD_BOSS_OPEN, &[]).await;
    let _ = gate.wait_for(S_WORLD_BOSS_RANK).await;

    // 4. Send C350 (ENTER WORLD BOSS) -> expect S1705 with map_id=40002 & room_type=7
    gate.send(C_ENTER_WORLD_BOSS, &[]).await;
    let f1705 = gate.wait_for(S_BATTLE_START).await;
    let mut r1705 = BinReader::new(&f1705.payload);
    let scene_id = r1705.u32().unwrap();
    let map_id = r1705.u32().unwrap();
    let room_type = r1705.u8().unwrap();
    assert_eq!(map_id, 40002);
    assert_eq!(room_type, 7);

    // 5. Enter battle scene -> expect S1586 (entered) + S1550 (self)
    let mut ew = BinWriter::new();
    ew.u32(scene_id);
    gate.send(C_BATTLE_ENTER, &ew.finish()).await;
    let _ = gate.wait_for(S_SCENE_ENTERED).await;
    let _ = gate.wait_for(S_SCENE_SELF).await;

    // 6. Drain live combat ticks for 2.2s and assert the match does NOT prematurely draw (S1708 / S1707).
    let deadline = tokio::time::Instant::now() + Duration::from_millis(2200);
    let mut live_frames = 0usize;
    while tokio::time::Instant::now() < deadline {
        if !gate.queued.is_empty() {
            let f = gate.queued.remove(0);
            assert_ne!(f.msg_id, 1708, "World Boss must never emit PvP S1708 Draw");
            assert_ne!(
                f.msg_id, 1707,
                "World Boss must not prematurely finish after 1s round sync"
            );
            live_frames += 1;
            continue;
        }
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(rem, gate.ws.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) => {
                for f in gate.parser.push(&b).unwrap() {
                    assert_ne!(f.msg_id, 1708, "World Boss must never emit PvP S1708 Draw");
                    assert_ne!(
                        f.msg_id, 1707,
                        "World Boss must not prematurely finish after 1s round sync"
                    );
                    live_frames += 1;
                }
            }
            _ => break,
        }
    }
    assert!(
        live_frames > 0,
        "expected ongoing combat/sync frames during 2.2s World Boss run"
    );

    let _ = gate.ws.close(None).await;
    let _ = login.ws.close(None).await;
    let _ = shutdown_tx.send(true);
    running.server_task.abort();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}
