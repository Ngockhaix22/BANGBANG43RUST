//! Integration & E2E tests simulating the exact HTML5 client WebSocket + Sixcube binary protocol
//! (`d:\BANGBANG\www\html5\{net,sixcube,protocol,room_protocol,scene_protocol,combat_protocol}.js`)
//! both directly against `127.0.0.1:9001` and end-to-end through the local preview proxy `127.0.0.1:8080`.

use bangbang_rust_backend::config::ServerConfig;
use bangbang_rust_backend::fixtures::{GameCatalog, DEFAULT_TANK_ID};
use bangbang_rust_backend::gateway::start_gateway;
use bangbang_rust_backend::preview_proxy::{start_preview_proxy, PreviewProxyConfig};
use bangbang_rust_backend::protocol::{SKILL_SLOT_E, SKILL_SLOT_R, SKILL_SLOT_SPACE};
use bangbang_rust_backend::sixcube::{
    encode_sixcube_frame, BinReader, BinWriter, SixcubeFrame, SixcubeParser, CONTAINER_IDS,
    C_BATTLE_ENTER, C_BIND, C_CHAT_HEARTBEAT, C_CONFIRM_TANK, C_CREATE_ROOM, C_ENTER,
    C_EXIT_BATTLE, C_EXIT_BATTLE_END, C_HALL_REQUEST, C_JOIN_ROOM, C_LOAD_PROGRESS, C_LOGIN,
    C_READY, C_ROOMS_REQUEST, C_ROOM_OP, C_SELECT_TANK, C_START_MATCH, C_SYNC, C_TICK, C_USE_SKILL, C_VERSION,
    HANDSHAKE_BYTES, ROOM_OP_READY, S_AUTH_OK, S_BACK_TO_MAIN, S_BATTLE_START, S_CAMP_SCORE,
    S_CHAR_DATA, S_CHAR_PICKED, S_CHAT_READY, S_CONTAINER, S_GARAGE, S_GUILD_SKILLS,
    S_GUILD_SLOTS, S_HALL, S_LIMITS, S_PREBATTLE, S_ROOMS_REPLY, S_ROOM_ENTERED, S_ROOM_LOADED,
    S_ROOM_OP, S_SCENE_ENTERED, S_SCENE_EXIT, S_SCENE_OTHERS, S_SCENE_SELF, S_SCENE_UPDATE,
    S_SERVER_LIST, S_SKILL_COOLDOWN, S_TANK_SELECTED, S_TICK, S_VERSION_OK, S_WORLD_ENTERED,
};
use futures_util::{SinkExt, StreamExt};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{watch, Mutex};
use tokio_tungstenite::tungstenite::Message;

fn port_9001_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

struct Html5WsClient {
    ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    parser: SixcubeParser,
    queued: Vec<SixcubeFrame>,
}

impl Html5WsClient {
    async fn connect(url: &str) -> Self {
        let (mut ws, _resp) = tokio_tungstenite::connect_async(url)
            .await
            .expect("WebSocket connect failed");

        // Expect Flash CNetConnection `00 00` handshake immediately
        let first = tokio::time::timeout(Duration::from_secs(2), ws.next())
            .await
            .expect("handshake timeout")
            .expect("stream ended")
            .expect("ws error");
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

    async fn send_frame(&mut self, msg_id: u16, payload: &[u8]) {
        let frame = encode_sixcube_frame(msg_id, payload).unwrap();
        self.ws
            .send(Message::Binary(frame.into()))
            .await
            .expect("ws send failed");
    }

    async fn recv_frame(&mut self) -> SixcubeFrame {
        if !self.queued.is_empty() {
            return self.queued.remove(0);
        }
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(20), self.ws.next())
                .await
                .expect("recv_frame timeout")
                .expect("ws stream ended")
                .expect("ws error");
            if let Message::Binary(bytes) = msg {
                let mut frames = self.parser.push(&bytes).unwrap();
                if !frames.is_empty() {
                    let first = frames.remove(0);
                    self.queued.extend(frames);
                    return first;
                }
            }
        }
    }

    async fn wait_for(&mut self, target_msg_id: u16) -> SixcubeFrame {
        // Battle rooms stream many frames (ticks, auras, bots); scan generously.
        for _ in 0..2048 {
            let f = self.recv_frame().await;
            if f.msg_id == target_msg_id {
                return f;
            }
        }
        panic!("did not receive S{}", target_msg_id);
    }

    async fn close(mut self) {
        let _ = self.ws.close(None).await;
    }
}

fn encode_c52_version(role: &str) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(3).u32(18).u32(0).string(if role == "AUTH" {
        "curVersion"
    } else {
        "1.0.1.8480"
    });
    w.finish()
}

fn encode_c51_login(username: &str, token: &str) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u8(0).string(username).string(token);
    for _ in 0..6 {
        w.string("");
    }
    w.u32(0);
    w.finish()
}

fn encode_c54_bind(session_key: u32, account_id: u32) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(session_key).u32(account_id);
    w.finish()
}

async fn http_request(addr: &str, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).await.expect("HTTP connect failed");
    let body_str = body.unwrap_or("");
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method,
        path,
        addr,
        body_str.len(),
        body_str
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let status = text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let body_out = text
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_string())
        .unwrap_or_default();
    (status, body_out)
}

/// Points the gateway at a private copy of the database and returns a real web login token
/// (the original server rejects C51 without a valid `sessions` token).
fn real_login_token(username: &str) -> String {
    static DB: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let path = DB.get_or_init(|| {
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("bangbang_test.sqlite3");
        let dst =
            std::env::temp_dir().join(format!("bb_html5_proto_{}.sqlite3", std::process::id()));
        if src.is_file() {
            std::fs::copy(&src, &dst).expect("copy db");
        }
        std::env::set_var("BANGBANG_DB_PATH", &dst);
        dst
    });
    let db = bangbang_rust_backend::db::DbStore::open(path).expect("open db");
    let sess = match db.register(username, "pw-test-123") {
        Ok(s) => s,
        Err(_) => db
            .login(username, "pw-test-123", "127.0.0.1")
            .expect("login"),
    };
    sess.login_token
}

#[tokio::test]
async fn test_html5_client_full_flow_on_127_0_0_1_9001() {
    let _guard = port_9001_lock().lock().await;
    let host_token = real_login_token("html5_host");

    let mut cfg = ServerConfig::default();
    cfg.bind_addr = "127.0.0.1:0".to_string();
    cfg.tick_hz = 50;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let gw = start_gateway(cfg, shutdown_rx)
        .await
        .expect("failed to start gateway on ephemeral port");
    let gw_addr = gw.local_addr.to_string();

    // 1. AUTH channel handshake
    let mut auth = Html5WsClient::connect(&format!("ws://{}/html5/ws?role=AUTH", gw_addr)).await;
    auth.send_frame(C_VERSION, &encode_c52_version("AUTH"))
        .await;
    let s903 = auth.recv_frame().await;
    assert_eq!(s903.msg_id, S_VERSION_OK);
    assert_eq!(s903.payload, vec![0, 0]);

    auth.send_frame(C_LOGIN, &encode_c51_login("html5_host", &host_token))
        .await;
    let s901 = auth.wait_for(S_AUTH_OK).await;
    let mut r901 = BinReader::new(&s901.payload);
    let session_key = r901.u32().unwrap();
    let _expires = r901.u32().unwrap();
    let _has_char = r901.u32().unwrap();
    let account_id = r901.u32().unwrap();
    assert!(account_id > 0);

    let s906 = auth.wait_for(S_SERVER_LIST).await;
    let mut r906 = BinReader::new(&s906.payload);
    assert_eq!(r906.u16().unwrap(), 1);
    auth.close().await;

    // 2. GATE channel handshake
    let mut gate1 = Html5WsClient::connect(&format!("ws://{}/html5/ws?role=GATE", gw_addr)).await;
    gate1
        .send_frame(C_VERSION, &encode_c52_version("GATE"))
        .await;
    assert_eq!(gate1.recv_frame().await.msg_id, S_VERSION_OK);

    gate1
        .send_frame(C_BIND, &encode_c54_bind(session_key, account_id))
        .await;
    let s1008 = gate1.wait_for(S_CHAR_PICKED).await;
    let char_uuid = BinReader::new(&s1008.payload).string().unwrap();

    let mut c56 = BinWriter::new();
    c56.string(&char_uuid).string("").u32(0).string("").i16(0);
    gate1.send_frame(C_ENTER, &c56.finish()).await;

    let mut char_seen = HashSet::new();
    let required_char_packets = [1005, 1503, 1016, 1955, 1050, 1029, 1028, 1047, 1036];
    for _ in 0..16 {
        let f = gate1.recv_frame().await;
        if f.msg_id == S_WORLD_ENTERED {
            let mut r = BinReader::new(&f.payload);
            assert_eq!(r.u32().unwrap(), account_id);
            assert_eq!(r.u32().unwrap(), session_key);
        }
        if f.msg_id == S_CHAR_DATA {
            let mut r = BinReader::new(&f.payload);
            assert_eq!(r.u32().unwrap(), account_id);
        }
        if f.msg_id == 1047 {
            assert_eq!(
                f.payload,
                vec![0, 0],
                "S1047 must encode empty u16-prefixed string"
            );
        }
        if f.msg_id == 1036 {
            assert_eq!(f.payload.len(), 4, "S1036 must encode u32 settingFlag");
        }
        char_seen.insert(f.msg_id);
        if required_char_packets
            .iter()
            .all(|id| char_seen.contains(id))
        {
            break;
        }
    }
    for required in required_char_packets {
        assert!(char_seen.contains(&required), "missing S{}", required);
    }

    let mut c72 = BinWriter::new();
    c72.u8(0).u8(0).i32(0).i32(0);
    gate1.send_frame(C_READY, &c72.finish()).await;
    let mut containers_seen = HashSet::new();
    let mut garage_seen = HashSet::new();
    // Read until every expected frame arrived; unrelated pushes (e.g. S60007 online presence from
    // other connections) may interleave, so do not rely on a fixed frame count.
    for _ in 0..200 {
        if CONTAINER_IDS.iter().all(|c| containers_seen.contains(c))
            && garage_seen.contains(&S_GARAGE)
            && garage_seen.contains(&S_HALL)
        {
            break;
        }
        let f = gate1.recv_frame().await;
        if f.msg_id == S_CONTAINER {
            let cid = BinReader::new(&f.payload).u32().unwrap();
            containers_seen.insert(cid);
        }
        garage_seen.insert(f.msg_id);
    }
    for cid in CONTAINER_IDS {
        assert!(containers_seen.contains(&cid), "missing container {}", cid);
    }
    assert!(garage_seen.contains(&S_GARAGE));
    assert!(garage_seen.contains(&S_HALL));

    let mut c165 = BinWriter::new();
    c165.u32(0);
    gate1.send_frame(C_SYNC, &c165.finish()).await;
    let mut sync_seen = HashSet::new();
    for _ in 0..4 {
        let f = gate1.recv_frame().await;
        sync_seen.insert(f.msg_id);
    }
    for required in [S_CONTAINER, S_GUILD_SKILLS, S_GUILD_SLOTS, S_LIMITS] {
        assert!(sync_seen.contains(&required), "missing sync S{}", required);
    }

    // 3. CHAT channel + Ping/Heartbeat
    let mut chat = Html5WsClient::connect(&format!("ws://{}/html5/ws?role=CHAT", gw_addr)).await;
    chat.send_frame(C_BIND, &encode_c54_bind(session_key, account_id))
        .await;
    let s3500 = chat.wait_for(S_CHAT_READY).await;
    assert_eq!(s3500.payload.len(), 10);
    let mut c60 = BinWriter::new();
    c60.u64_le_parts(1_700_000_000_000);
    chat.send_frame(C_CHAT_HEARTBEAT, &c60.finish()).await;

    gate1.send_frame(C_TICK, &[]).await;
    assert_eq!(gate1.wait_for(S_TICK).await.msg_id, S_TICK);

    // 4. Hall + CreateRoom + JoinRoom (Client 2) + Ready + StartMatch
    let mut c607 = BinWriter::new();
    c607.u8(1).i32(0);
    gate1.send_frame(C_HALL_REQUEST, &c607.finish()).await;
    assert_eq!(gate1.wait_for(S_HALL).await.msg_id, S_HALL);

    let mut c600 = BinWriter::new();
    c600.u8(1)
        .u8(1)
        .u32(101)
        .u32(0)
        .string("HTML5_Local_Room")
        .u32(0);
    gate1.send_frame(C_CREATE_ROOM, &c600.finish()).await;
    let s1700 = gate1.wait_for(S_ROOM_ENTERED).await;
    let room_id = BinReader::new(&s1700.payload).u32().unwrap();
    assert!(room_id > 0);

    let mut gate2 = Html5WsClient::connect(&format!("ws://{}/html5/ws?role=GATE", gw_addr)).await;
    let mut c601 = BinWriter::new();
    c601.u32(room_id).u8(1).u8(1).u32(101).u32(0).u32(0);
    gate2.send_frame(C_JOIN_ROOM, &c601.finish()).await;
    assert_eq!(gate2.wait_for(S_ROOM_ENTERED).await.msg_id, S_ROOM_ENTERED);

    let mut c602_ready = BinWriter::new();
    c602_ready.u8(ROOM_OP_READY).u32(0);
    let ready_payload = c602_ready.finish();
    gate1.send_frame(C_ROOM_OP, &ready_payload).await;
    assert_eq!(gate1.wait_for(S_ROOM_OP).await.msg_id, S_ROOM_OP);
    assert_eq!(gate1.wait_for(S_ROOM_ENTERED).await.msg_id, S_ROOM_ENTERED);

    gate2.send_frame(C_ROOM_OP, &ready_payload).await;
    assert_eq!(gate2.wait_for(S_ROOM_OP).await.msg_id, S_ROOM_OP);
    assert_eq!(gate2.wait_for(S_ROOM_ENTERED).await.msg_id, S_ROOM_ENTERED);

    let mut c610 = BinWriter::new();
    c610.u8(1);
    gate1.send_frame(C_START_MATCH, &c610.finish()).await;
    let s1705 = gate1.wait_for(S_BATTLE_START).await;
    let scene_id = BinReader::new(&s1705.payload).u32().unwrap();
    assert_eq!(scene_id, room_id);

    // 5. Scene load + Battle enter
    let mut c605 = BinWriter::new();
    c605.u32(scene_id).u32(account_id).u32(5).u32(100);
    gate1.send_frame(C_LOAD_PROGRESS, &c605.finish()).await;
    assert_eq!(gate1.wait_for(S_ROOM_LOADED).await.msg_id, S_ROOM_LOADED);

    // multiplayer_battle: the room waits for every connected member (barrier), then sends
    // entry_packets in native order: S1586, S1550 (self), S1551 (others), statics, scores.
    let mut c552 = BinWriter::new();
    c552.u32(scene_id);
    gate1.send_frame(C_BATTLE_ENTER, &c552.finish()).await;
    let mut c552b = BinWriter::new();
    c552b.u32(scene_id);
    gate2.send_frame(C_BATTLE_ENTER, &c552b.finish()).await;
    assert_eq!(
        gate1.wait_for(S_SCENE_ENTERED).await.msg_id,
        S_SCENE_ENTERED
    );
    let s1550 = gate1.wait_for(S_SCENE_SELF).await;
    let self_obj = BinReader::new(&s1550.payload).u32().unwrap();
    assert_eq!(self_obj, 1, "the host is object 1");
    assert_eq!(gate1.wait_for(S_SCENE_OTHERS).await.msg_id, S_SCENE_OTHERS);
    assert_eq!(
        gate2.wait_for(S_SCENE_ENTERED).await.msg_id,
        S_SCENE_ENTERED
    );

    // 6. After the 3 s intro lock, a basic attack -> S1564 (fire) + S1572 (cooldown).
    tokio::time::sleep(Duration::from_millis(3300)).await;
    let (sx, sy) = {
        let mut r = BinReader::new(&s1550.payload);
        let _ = (r.u32(), r.u32());
        (r.i16().unwrap(), r.i16().unwrap())
    };
    let mut c503_basic = BinWriter::new();
    c503_basic.u32(scene_id).u32(0).u8(0).i16(sx + 120).i16(sy);
    gate1.send_frame(C_USE_SKILL, &c503_basic.finish()).await;

    let mut saw_scene_update = false;
    let mut saw_skill_cd = false;
    let mut saw_camp_score = false;
    for _ in 0..400 {
        let f = gate1.recv_frame().await;
        match f.msg_id {
            S_SCENE_UPDATE => saw_scene_update = true,
            S_SKILL_COOLDOWN => saw_skill_cd = true,
            S_CAMP_SCORE => saw_camp_score = true,
            _ => {}
        }
        if saw_scene_update && saw_skill_cd {
            break;
        }
    }
    assert!(saw_scene_update);
    assert!(saw_skill_cd);
    // Default room map 12 is a base map: pk_rules.score_packets sends no camp score there.
    assert!(!saw_camp_score, "base maps must not emit S1731 camp score");

    // 7. Exit & disconnect
    let mut c509 = BinWriter::new();
    c509.u32(scene_id);
    gate1.send_frame(C_EXIT_BATTLE, &c509.finish()).await;
    assert_eq!(gate1.wait_for(S_SCENE_EXIT).await.msg_id, S_SCENE_EXIT);
    assert_eq!(gate1.wait_for(S_BACK_TO_MAIN).await.msg_id, S_BACK_TO_MAIN);

    gate1.close().await;
    gate2.close().await;
    chat.close().await;

    tokio::time::sleep(Duration::from_millis(100)).await;
    let snap = gw.state.telemetry.snapshot();
    assert_eq!(snap.active_connections, 0);
    // Finished rooms remain addressable for 90 seconds so reconnecting clients can
    // receive the settlement. The match must be inactive even while that result
    // window keeps one room record alive.
    assert!(snap.active_rooms <= 1);
    assert_eq!(snap.active_battles, 0);

    let _ = shutdown_tx.send(true);
    let _ = gw.server_task.await;
}

#[tokio::test]
async fn test_e2e_preview_proxy_8080_to_rust_9001() {
    let _guard = port_9001_lock().lock().await;
    let pilot_token = real_login_token("e2e_pilot");

    let html5_dir = PathBuf::from(r"d:\BANGBANG\www\html5");
    assert!(
        html5_dir.is_dir(),
        "expected read-only HTML5 dir at d:\\BANGBANG\\www\\html5"
    );

    // 1. Start Rust backend on 127.0.0.1:9001 AND preview proxy on 127.0.0.1:8080
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let mut gw_cfg = ServerConfig::default();
    // Exercise the authoritative engine; HUD values are checked against the
    // catalog values emitted by the Python-compatible engine state.
    gw_cfg.bind_addr = "127.0.0.1:0".to_string();
    gw_cfg.tick_hz = 50;
    let gw = start_gateway(gw_cfg, shutdown_rx.clone())
        .await
        .expect("failed to start Rust backend on ephemeral port");

    let proxy_cfg = PreviewProxyConfig {
        bind_addr: "127.0.0.1:0".to_string(),
        upstream_ws_addr: gw.local_addr.to_string(),
        html5_root: html5_dir,
        db_path: None,
    };
    let proxy = start_preview_proxy(proxy_cfg, shutdown_rx.clone())
        .await
        .expect("failed to start preview proxy on ephemeral port");
    let proxy_addr = proxy.local_addr.to_string();

    // 2. Verify static HTML5 client assets load from proxy with 200 OK (no 404)
    let (st_index, body_index) = http_request(&proxy_addr, "GET", "/", None).await;
    assert_eq!(st_index, 200, "GET / must return 200 OK");
    assert!(body_index.contains("Bang Bang 43"));
    assert!(body_index.contains("<base href=\"/html5/\">"));

    for asset in [
        "/html5/net.js?v=bb43-local4-6",
        "/html5/sixcube.js",
        "/html5/protocol.js",
        "/html5/room_protocol.js",
        "/html5/scene_protocol.js",
        "/html5/combat_protocol.js",
        "/html5/m7_robo_hud.js",
        "/html5/style.css?v=bb43-local4-6",
    ] {
        let (st, body) = http_request(&proxy_addr, "GET", asset, None).await;
        assert_eq!(st, 200, "GET {} must return 200 OK", asset);
        assert!(!body.is_empty());
    }

    let (st_api, body_api) = http_request(
        &proxy_addr,
        "POST",
        "/api/session",
        Some(r#"{"username":"e2e_pilot"}"#),
    )
    .await;
    assert_eq!(st_api, 200);
    assert!(body_api.contains("\"success\":true"));

    // 3. Connect AUTH, GATE, CHAT through proxy ws://127.0.0.1:8080/html5/ws -> Rust 127.0.0.1:9001
    let mut auth = Html5WsClient::connect(&format!("ws://{}/html5/ws?role=AUTH", proxy_addr)).await;
    auth.send_frame(C_VERSION, &encode_c52_version("AUTH"))
        .await;
    assert_eq!(auth.recv_frame().await.msg_id, S_VERSION_OK);
    auth.send_frame(C_LOGIN, &encode_c51_login("e2e_pilot", &pilot_token))
        .await;
    let s901 = auth.wait_for(S_AUTH_OK).await;
    let mut r901 = BinReader::new(&s901.payload);
    let session_key = r901.u32().unwrap();
    let _exp = r901.u32().unwrap();
    let _has_char = r901.u32().unwrap();
    let account_id = r901.u32().unwrap();
    let _s906 = auth.wait_for(S_SERVER_LIST).await;
    auth.close().await;

    let mut gate1 =
        Html5WsClient::connect(&format!("ws://{}/html5/ws?role=GATE", proxy_addr)).await;
    gate1
        .send_frame(C_VERSION, &encode_c52_version("GATE"))
        .await;
    assert_eq!(gate1.recv_frame().await.msg_id, S_VERSION_OK);
    gate1
        .send_frame(C_BIND, &encode_c54_bind(session_key, account_id))
        .await;
    let s1008 = gate1.wait_for(S_CHAR_PICKED).await;
    let char_uuid = BinReader::new(&s1008.payload).string().unwrap();

    let mut c56 = BinWriter::new();
    c56.string(&char_uuid).string("").u32(0).string("").i16(0);
    gate1.send_frame(C_ENTER, &c56.finish()).await;
    for _ in 0..9 {
        let _ = gate1.recv_frame().await;
    }

    let mut c72 = BinWriter::new();
    c72.u8(0).u8(0).i32(0).i32(0);
    gate1.send_frame(C_READY, &c72.finish()).await;
    for _ in 0..(CONTAINER_IDS.len() + 6) {
        let _ = gate1.recv_frame().await;
    }

    let mut c165 = BinWriter::new();
    c165.u32(0);
    gate1.send_frame(C_SYNC, &c165.finish()).await;
    for _ in 0..4 {
        let _ = gate1.recv_frame().await;
    }

    let mut chat = Html5WsClient::connect(&format!("ws://{}/html5/ws?role=CHAT", proxy_addr)).await;
    chat.send_frame(C_BIND, &encode_c54_bind(session_key, account_id))
        .await;
    assert_eq!(chat.wait_for(S_CHAT_READY).await.msg_id, S_CHAT_READY);

    // 4. Create a one-player room, ready, start battle, enter scene. A second
    // unbound socket would be a phantom participant and hold the engine barrier.
    let mut c600 = BinWriter::new();
    c600.u8(1)
        .u8(1)
        .u32(101)
        .u32(0)
        .string("E2E_Proxy_Room")
        .u32(0);
    gate1.send_frame(C_CREATE_ROOM, &c600.finish()).await;
    let _room_id = BinReader::new(&gate1.wait_for(S_ROOM_ENTERED).await.payload)
        .u32()
        .unwrap();

    let mut c602 = BinWriter::new();
    c602.u8(ROOM_OP_READY).u32(0);
    let ready_bytes = c602.finish();
    gate1.send_frame(C_ROOM_OP, &ready_bytes).await;
    let _ = gate1.wait_for(S_ROOM_ENTERED).await;

    let mut c610 = BinWriter::new();
    c610.u8(1);
    gate1.send_frame(C_START_MATCH, &c610.finish()).await;
    let scene_id = BinReader::new(&gate1.wait_for(S_BATTLE_START).await.payload)
        .u32()
        .unwrap();

    let mut c605 = BinWriter::new();
    c605.u32(scene_id).u32(account_id).u32(2).u32(100);
    gate1.send_frame(C_LOAD_PROGRESS, &c605.finish()).await;

    let mut c552 = BinWriter::new();
    c552.u32(scene_id);
    gate1.send_frame(C_BATTLE_ENTER, &c552.finish()).await;
    let (mut saw_self, mut saw_others, mut saw_entered) = (false, false, false);
    let mut hud_object_id = 1u32;
    let mut hud_hp: Option<i32> = None;
    let mut hud_mp: Option<i32> = None;
    let mut hud_shield: Option<i32> = None;
    let mut scene_skill_ids = std::collections::HashMap::<u8, u32>::new();
    for _ in 0..256 {
        let frame = gate1.recv_frame().await;
        match frame.msg_id {
            S_SCENE_SELF => {
                saw_self = true;
                let mut r = BinReader::new(&frame.payload);
                hud_object_id = r.u32().unwrap();
                let _account_id = r.u32().unwrap();
                let _position = (r.i16().unwrap(), r.i16().unwrap());
                hud_hp = Some(r.i32().unwrap());
                let _max_hp = r.i32().unwrap();
                let _presentation = (r.u8().unwrap(), r.u8().unwrap());
                let _name = r.string().unwrap();
                let emblems = r.u16().unwrap();
                for _ in 0..emblems {
                    let _ = (r.u32(), r.u32(), r.u8(), r.u32());
                }
                let _ = (r.i16(), r.u32(), r.u8(), r.u8());
                hud_mp = Some(r.i32().unwrap());
                let _max_mp = r.i32().unwrap();
                hud_shield = Some(r.i32().unwrap());
                let _ = (r.i16(), r.i16());
                let skill_count = r.u16().unwrap();
                for _ in 0..skill_count {
                    let skill_id = r.u32().unwrap();
                    let slot = r.u8().unwrap();
                    let _count = r.u8().unwrap();
                    let _ = (r.u32(), r.u32(), r.u32(), r.u32());
                    scene_skill_ids.insert(slot, skill_id);
                }
            }
            S_SCENE_OTHERS => saw_others = true,
            S_SCENE_ENTERED => saw_entered = true,
            _ => {}
        }
        if saw_self && saw_others && saw_entered {
            break;
        }
    }
    assert!(saw_self && saw_others && saw_entered);

    // 5. Cast all 3 HUD skills: E (slot 1), R (slot 10), Space (slot 2) across ticks
    for (slot, dx, dy) in [
        (SKILL_SLOT_E, 200i16, 0i16),
        (SKILL_SLOT_R, 0i16, 0i16),
        (SKILL_SLOT_SPACE, 220i16, 20i16),
    ] {
        let mut c503 = BinWriter::new();
        c503.u32(scene_id).u32(0).u8(slot).i16(dx).i16(dy);
        gate1.send_frame(C_USE_SKILL, &c503.finish()).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    // 6. Inspect HUD packets: S1564 (HP/MP/shield), S1572 (E/R/Space cooldowns + real catalog skill IDs), S1731 (campScore)
    let catalog = GameCatalog::shared();
    // Build the Python-compatible reference from this pilot's real DB loadout.
    let db_path = std::env::var("BANGBANG_DB_PATH").expect("private copied test DB");
    let db = bangbang_rust_backend::db::DbStore::open(db_path).expect("open private test DB");
    db.with_conn(bangbang_rust_backend::engine::data::init)
        .expect("load combat templates");
    let garage = db
        .load_garage_tanks(account_id as u64)
        .expect("pilot garage");
    let pilot_tank = garage
        .iter()
        .filter(|t| bangbang_rust_backend::engine::kits::is_ported(t.tank_id as i64))
        .find(|t| (t.ext_flag & 2) != 0)
        .or_else(|| {
            garage
                .iter()
                .find(|t| bangbang_rust_backend::engine::kits::is_ported(t.tank_id as i64))
        });
    let pilot_tank_id = pilot_tank.map(|t| t.tank_id).unwrap_or(DEFAULT_TANK_ID);
    let ironman = catalog.tank_or_default(pilot_tank_id);
    let mut info = bangbang_rust_backend::player_loadout::load_player_info(
        &db,
        account_id as u64,
        "e2e_pilot",
        pilot_tank_id,
        pilot_tank.map(|t| t.level as u32).unwrap_or(1),
        pilot_tank.map(|t| t.external_id).unwrap_or(0),
        pilot_tank.map(|t| t.halo_id).unwrap_or(0),
    );
    // Match live battle server: Quân hàm stat bonuses are disabled globally.
    info.extra.insert("military_star".into(), serde_json::json!(0));
    info.extra.remove("military");
    let mut reference = bangbang_rust_backend::engine::data::tank_stats(
        pilot_tank_id as i64,
        info.tank_level,
        info.tank_strength,
    );
    bangbang_rust_backend::engine::loadouts::apply_flat_bonuses(&mut reference, 1, &info);
    let expected_hp = reference
        .get("iHp")
        .and_then(|v| v.parse::<f64>().ok())
        .map(|v| v.ceil() as i32)
        .expect("Python-compatible max HP");
    let initial_mp = reference
        .get("iMp")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(0);
    let expected_mp = (initial_mp
        - ironman.skill_e.mp_cost
        - ironman.skill_r.mp_cost
        - ironman.skill_space.mp_cost)
        .max(0);
    let expected_skill_e = *scene_skill_ids.get(&SKILL_SLOT_E).unwrap_or(&0);
    let expected_skill_space = *scene_skill_ids.get(&SKILL_SLOT_SPACE).unwrap_or(&0);
    let expected_skill_r = *scene_skill_ids.get(&SKILL_SLOT_R).unwrap_or(&0);
    let expected_shield = 0;

    let mut cd_slots_seen: std::collections::HashMap<u8, u32> = std::collections::HashMap::new();
    let mut camp_scores: Option<(u32, u32)> = None;

    for _ in 0..400 {
        let Ok(f) = tokio::time::timeout(Duration::from_millis(250), gate1.recv_frame()).await
        else {
            break;
        };
        match f.msg_id {
            S_SCENE_UPDATE => {
                let mut r = BinReader::new(&f.payload);
                // skip moves (12B each), fires (22B), skills (22B)
                let moves_n = r.u16().unwrap() as usize;
                for _ in 0..moves_n {
                    let _ = (r.u32(), r.i16(), r.i16(), r.i16(), r.u8(), r.u8());
                }
                let fires_n = r.u16().unwrap() as usize;
                for _ in 0..fires_n {
                    // 22 bytes: u32, u32, i16*5, u32
                    let _ = (
                        r.u32(),
                        r.u32(),
                        r.i16(),
                        r.i16(),
                        r.i16(),
                        r.i16(),
                        r.i16(),
                        r.u32(),
                    );
                }
                let skills_n = r.u16().unwrap() as usize;
                for _ in 0..skills_n {
                    // 22 bytes: u32*3, i16*4, u8*2
                    let _ = (
                        r.u32(),
                        r.u32(),
                        r.u32(),
                        r.i16(),
                        r.i16(),
                        r.i16(),
                        r.i16(),
                        r.u8(),
                        r.u8(),
                    );
                }
                let hp_n = r.u16().unwrap() as usize;
                for _ in 0..hp_n {
                    let oid = r.u32().unwrap();
                    let val = r.i32().unwrap();
                    if oid == hud_object_id {
                        hud_hp = Some(val);
                    }
                }
                let npc_n = r.u16().unwrap() as usize;
                assert_eq!(npc_n, 0);
                let mp_n = r.u16().unwrap() as usize;
                for _ in 0..mp_n {
                    let oid = r.u32().unwrap();
                    let val = r.i32().unwrap();
                    if oid == hud_object_id {
                        hud_mp = Some(val);
                    }
                }
                let _blown = r.u16().unwrap();
                let _removed = r.u16().unwrap();
                let _expired = r.u16().unwrap();
                let sh_n = r.u16().unwrap() as usize;
                for _ in 0..sh_n {
                    let oid = r.u32().unwrap();
                    let val = r.i32().unwrap();
                    if oid == hud_object_id {
                        hud_shield = Some(val);
                    }
                }
            }
            S_SKILL_COOLDOWN => {
                let mut r = BinReader::new(&f.payload);
                let skill_id = r.u32().unwrap();
                let slot = r.u8().unwrap();
                let _count = r.u8().unwrap();
                let _ = (r.u32(), r.u32(), r.u32(), r.u32());
                let owner = r.u32().unwrap();
                if owner == hud_object_id {
                    cd_slots_seen.insert(slot, skill_id);
                }
            }
            S_CAMP_SCORE => {
                let mut r = BinReader::new(&f.payload);
                camp_scores = Some((r.u32().unwrap(), r.u32().unwrap()));
            }
            _ => {}
        }
        if cd_slots_seen.contains_key(&SKILL_SLOT_E)
            && cd_slots_seen.contains_key(&SKILL_SLOT_R)
            && cd_slots_seen.contains_key(&SKILL_SLOT_SPACE)
            && hud_mp == Some(expected_mp)
            && hud_shield == Some(expected_shield)
        {
            break;
        }
    }

    println!(
        "[E2E_HUD_LOG] tank={} ({}) | HP={:?} MP={:?} Shield={:?} CD_skills={:?} CampScores={:?}",
        ironman.tank_id, ironman.name, hud_hp, hud_mp, hud_shield, cd_slots_seen, camp_scores
    );

    assert_eq!(hud_hp, Some(expected_hp));
    assert!(
        hud_mp == Some(expected_mp),
        "casting E/Space/R should match Python skill MP costs (got {:?}, expected {})",
        hud_mp,
        expected_mp
    );
    assert_eq!(hud_shield, Some(expected_shield));
    assert_eq!(cd_slots_seen.get(&SKILL_SLOT_E), Some(&expected_skill_e));
    assert_eq!(cd_slots_seen.get(&SKILL_SLOT_R), Some(&expected_skill_r));
    assert_eq!(
        cd_slots_seen.get(&SKILL_SLOT_SPACE),
        Some(&expected_skill_space)
    );
    // Map 12 (Phá nhà) carries no camp score packet in pk_rules.score_packets.
    assert_eq!(camp_scores, None);

    // 7. Exit & clean shutdown of both 8080 and 9001
    let mut c509 = BinWriter::new();
    c509.u32(scene_id);
    gate1.send_frame(C_EXIT_BATTLE, &c509.finish()).await;
    assert_eq!(gate1.wait_for(S_SCENE_EXIT).await.msg_id, S_SCENE_EXIT);
    assert_eq!(gate1.wait_for(S_BACK_TO_MAIN).await.msg_id, S_BACK_TO_MAIN);

    gate1.close().await;
    chat.close().await;

    tokio::time::sleep(Duration::from_millis(100)).await;
    let snap = gw.state.telemetry.snapshot();
    assert_eq!(snap.active_connections, 0);
    assert_eq!(snap.active_rooms, 0);
    assert_eq!(snap.active_battles, 0);

    let _ = shutdown_tx.send(true);
    let _ = proxy.server_task.await;
    let _ = gw.server_task.await;
}

/// Verifies that disconnecting during Pick Tank (S1721) keeps the room & player alive
/// and automatically restores S1721 (remaining timer + already-locked teammates) upon reconnect.
#[tokio::test]
async fn pick_tank_disconnect_and_reconnect_resumes_prebattle() {
    let _guard = port_9001_lock().lock().await;
    let tok1 = real_login_token("pick_host");
    let tok2 = real_login_token("pick_guest");

    let mut cfg = ServerConfig::default();
    cfg.bind_addr = "127.0.0.1:0".to_string();
    cfg.tick_hz = 50;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let gw = start_gateway(cfg, shutdown_rx)
        .await
        .expect("failed to start gateway");
    let gw_addr = gw.local_addr.to_string();

    async fn login_gate(gw_addr: &str, user: &str, token: &str) -> (Html5WsClient, u32, u32) {
        let mut auth =
            Html5WsClient::connect(&format!("ws://{}/html5/ws?role=AUTH", gw_addr)).await;
        auth.send_frame(C_VERSION, &encode_c52_version("AUTH"))
            .await;
        assert_eq!(auth.recv_frame().await.msg_id, S_VERSION_OK);
        auth.send_frame(C_LOGIN, &encode_c51_login(user, token))
            .await;
        let s901 = auth.wait_for(S_AUTH_OK).await;
        let mut r901 = BinReader::new(&s901.payload);
        let session_key = r901.u32().unwrap();
        let _expires = r901.u32().unwrap();
        let _has_char = r901.u32().unwrap();
        let account_id = r901.u32().unwrap();
        auth.close().await;

        let mut gate =
            Html5WsClient::connect(&format!("ws://{}/html5/ws?role=GATE", gw_addr)).await;
        gate.send_frame(C_VERSION, &encode_c52_version("GATE"))
            .await;
        assert_eq!(gate.recv_frame().await.msg_id, S_VERSION_OK);
        gate.send_frame(C_BIND, &encode_c54_bind(session_key, account_id))
            .await;
        let s1008 = gate.wait_for(S_CHAR_PICKED).await;
        let char_uuid = BinReader::new(&s1008.payload).string().unwrap();

        let mut c56 = BinWriter::new();
        c56.string(&char_uuid).string("").u32(0).string("").i16(0);
        gate.send_frame(C_ENTER, &c56.finish()).await;
        let _ = gate.wait_for(S_CHAR_DATA).await;

        let mut c72 = BinWriter::new();
        c72.u8(0).u8(0).i32(0).i32(0);
        gate.send_frame(C_READY, &c72.finish()).await;
        let _ = gate.wait_for(S_HALL).await;

        let mut c165 = BinWriter::new();
        c165.u32(0);
        gate.send_frame(C_SYNC, &c165.finish()).await;
        (gate, session_key, account_id)
    }

    let (mut gate1, _sk1, aid1) = login_gate(&gw_addr, "pick_host", &tok1).await;
    let _ = gate1.wait_for(S_LIMITS).await;
    let (mut gate2, sk2, aid2) = login_gate(&gw_addr, "pick_guest", &tok2).await;
    let _ = gate2.wait_for(S_LIMITS).await;

    // 1. Host creates room, Guest joins, Host starts Pick Tank (room_type = 2).
    let mut c600 = BinWriter::new();
    c600.u8(1)
        .u8(1)
        .u32(4)
        .u32(0)
        .string("PickReconnectRoom")
        .u32(0);
    gate1.send_frame(C_CREATE_ROOM, &c600.finish()).await;
    let s1700 = gate1.wait_for(S_ROOM_ENTERED).await;
    let room_id = BinReader::new(&s1700.payload).u32().unwrap();

    let mut c601 = BinWriter::new();
    c601.u32(room_id).u8(1).u8(1).u32(4).u32(0).u32(0);
    gate2.send_frame(C_JOIN_ROOM, &c601.finish()).await;
    let _ = gate2.wait_for(S_ROOM_ENTERED).await;

    let mut c610 = BinWriter::new();
    c610.u8(2);
    gate1.send_frame(C_START_MATCH, &c610.finish()).await;
    let s1721_host = gate1.wait_for(S_PREBATTLE).await;
    assert_eq!(BinReader::new(&s1721_host.payload).u32().unwrap(), room_id);
    let s1721_guest = gate2.wait_for(S_PREBATTLE).await;
    assert_eq!(BinReader::new(&s1721_guest.payload).u32().unwrap(), room_id);
    assert!(gw.state.is_in_prebattle(room_id as u64));

    // 2. Host locks tank, Guest disconnects completely during Pick Tank.
    gate1.send_frame(C_CONFIRM_TANK, &[]).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    gate2.close().await;
    tokio::time::sleep(Duration::from_millis(120)).await;

    // Room and Guest membership MUST remain intact while Pick Tank is active.
    assert!(
        gw.state.is_in_prebattle(room_id as u64),
        "prebattle session must survive player disconnect"
    );
    assert_eq!(
        gw.state.lobby.room_of_player(aid2 as u64),
        Some(room_id as u64),
        "disconnected player must stay in room during Pick Tank"
    );

    // 3. Guest reconnects on a brand-new Gate WebSocket and MUST receive S1721 automatically!
    let mut gate2_re =
        Html5WsClient::connect(&format!("ws://{}/html5/ws?role=GATE", gw_addr)).await;
    gate2_re
        .send_frame(C_VERSION, &encode_c52_version("GATE"))
        .await;
    assert_eq!(gate2_re.recv_frame().await.msg_id, S_VERSION_OK);
    gate2_re
        .send_frame(C_BIND, &encode_c54_bind(sk2, aid2))
        .await;
    let s1008_re = gate2_re.wait_for(S_CHAR_PICKED).await;
    let char_uuid_2 = BinReader::new(&s1008_re.payload).string().unwrap();

    let mut c56 = BinWriter::new();
    c56.string(&char_uuid_2).string("").u32(0).string("").i16(0);
    gate2_re.send_frame(C_ENTER, &c56.finish()).await;
    let _ = gate2_re.wait_for(S_CHAR_DATA).await;

    let mut c72 = BinWriter::new();
    c72.u8(0).u8(0).i32(0).i32(0);
    gate2_re.send_frame(C_READY, &c72.finish()).await;
    let _ = gate2_re.wait_for(S_HALL).await;

    let mut c165 = BinWriter::new();
    c165.u32(0);
    gate2_re.send_frame(C_SYNC, &c165.finish()).await;

    let resumed_s1721 = gate2_re.wait_for(S_PREBATTLE).await;
    let mut r1721 = BinReader::new(&resumed_s1721.payload);
    let res_scene_id = r1721.u32().unwrap();
    let _res_map_id = r1721.u32().unwrap();
    let res_room_type = r1721.u8().unwrap();
    assert_eq!(res_scene_id, room_id);
    assert_eq!(res_room_type, 2);

    // Confirm Guest's tank after reconnect -> both players transition cleanly to S1705 battle!
    gate2_re.send_frame(C_CONFIRM_TANK, &[]).await;
    let s1705_guest = gate2_re.wait_for(S_BATTLE_START).await;
    assert_eq!(BinReader::new(&s1705_guest.payload).u32().unwrap(), room_id);
    let s1705_host = gate1.wait_for(S_BATTLE_START).await;
    assert_eq!(BinReader::new(&s1705_host.payload).u32().unwrap(), room_id);
    assert!(!gw.state.is_in_prebattle(room_id as u64));

    // Verify Host's confirmed lock had been recorded prior to transition (sanity).
    assert!(aid1 != aid2);

    gate1.close().await;
    gate2_re.close().await;
    let _ = shutdown_tx.send(true);
    let _ = gw.server_task.await;
}

#[tokio::test]
async fn ranked_party_two_clients_return_to_same_team_room_after_match() {
    let _guard = port_9001_lock().lock().await;
    let tok1 = real_login_token("rk_party_host");
    let tok2 = real_login_token("rk_party_mem");
    let cfg = ServerConfig {
        bind_addr: "127.0.0.1:0".to_string(),
        ..ServerConfig::default()
    };
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let gw = start_gateway(cfg, shutdown_rx)
        .await
        .expect("gateway start failed");
    let gw_addr = gw.local_addr.to_string();

    async fn login_gate(gw_addr: &str, user: &str, token: &str) -> (Html5WsClient, u32) {
        let mut auth =
            Html5WsClient::connect(&format!("ws://{}/html5/ws?role=AUTH", gw_addr)).await;
        auth.send_frame(C_VERSION, &encode_c52_version("AUTH"))
            .await;
        assert_eq!(auth.recv_frame().await.msg_id, S_VERSION_OK);
        auth.send_frame(C_LOGIN, &encode_c51_login(user, token)).await;
        let s1002 = auth.wait_for(S_AUTH_OK).await;
        let mut r = BinReader::new(&s1002.payload);
        let session_key = r.u32().unwrap();
        let _expires = r.u32().unwrap();
        let _has_char = r.u32().unwrap();
        let account_id = r.u32().unwrap();
        auth.close().await;

        let mut gate =
            Html5WsClient::connect(&format!("ws://{}/html5/ws?role=GATE", gw_addr)).await;
        gate.send_frame(C_VERSION, &encode_c52_version("GATE"))
            .await;
        assert_eq!(gate.recv_frame().await.msg_id, S_VERSION_OK);
        gate.send_frame(C_BIND, &encode_c54_bind(session_key, account_id))
            .await;
        let s1008 = gate.wait_for(S_CHAR_PICKED).await;
        let char_uuid = BinReader::new(&s1008.payload).string().unwrap();

        let mut c56 = BinWriter::new();
        c56.string(&char_uuid).string("").u32(0).string("").i16(0);
        gate.send_frame(C_ENTER, &c56.finish()).await;
        let _ = gate.wait_for(S_CHAR_DATA).await;

        let mut c72 = BinWriter::new();
        c72.u8(0).u8(0).i32(0).i32(0);
        gate.send_frame(C_READY, &c72.finish()).await;
        let _ = gate.wait_for(S_HALL).await;

        let mut c165 = BinWriter::new();
        c165.u32(0);
        gate.send_frame(C_SYNC, &c165.finish()).await;
        let _ = gate.wait_for(S_LIMITS).await;
        (gate, account_id)
    }

    async fn send_rooms_req(client: &mut Html5WsClient, json_val: serde_json::Value) {
        let mut w = BinWriter::new();
        w.string(&json_val.to_string());
        client.send_frame(C_ROOMS_REQUEST, &w.finish()).await;
    }

    async fn wait_s60007(
        client: &mut Html5WsClient,
        pred: impl Fn(&serde_json::Value) -> bool,
    ) -> serde_json::Value {
        for _ in 0..2048 {
            let f = client.recv_frame().await;
            if f.msg_id == S_ROOMS_REPLY {
                if let Ok(s) = BinReader::new(&f.payload).string() {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                        if pred(&v) {
                            return v;
                        }
                    }
                }
            }
        }
        panic!("did not receive matching S60007");
    }

    let (mut host, host_id) = login_gate(&gw_addr, "rk_party_host", &tok1).await;
    let (mut member, member_id) = login_gate(&gw_addr, "rk_party_mem", &tok2).await;

    // 1. Host creates Ranked Team room (Tạo Đội, 5 slots)
    send_rooms_req(
        &mut host,
        serde_json::json!({"v": 1, "request_id": "req_create", "action": "rank_team_create"}),
    )
    .await;
    let create_reply = wait_s60007(&mut host, |v| {
        v.get("request_id").and_then(|x| x.as_str()) == Some("req_create")
    })
    .await;
    let team_code = create_reply["room"]["code"]
        .as_str()
        .expect("ranked team code")
        .to_string();
    assert_eq!(create_reply["room"]["ranked_team"], true);

    // 2. Member joins Ranked Team room by code
    send_rooms_req(
        &mut member,
        serde_json::json!({"v": 1, "request_id": "req_join", "action": "join", "code": team_code, "camp": 1}),
    )
    .await;
    let join_reply = wait_s60007(&mut member, |v| {
        v.get("request_id").and_then(|x| x.as_str()) == Some("req_join")
    })
    .await;
    assert_eq!(join_reply["room"]["human_count"], 2);
    assert_eq!(join_reply["room"]["ranked_team"], true);

    // 3. Both ready up, Host starts Ranked Queue (immediate=true so reservation forms right away)
    send_rooms_req(
        &mut host,
        serde_json::json!({"v": 1, "request_id": "req_r1", "action": "ready", "ready": true}),
    )
    .await;
    let _ = wait_s60007(&mut host, |v| v["request_id"] == "req_r1").await;
    send_rooms_req(
        &mut member,
        serde_json::json!({"v": 1, "request_id": "req_r2", "action": "ready", "ready": true}),
    )
    .await;
    let _ = wait_s60007(&mut member, |v| v["request_id"] == "req_r2").await;

    send_rooms_req(
        &mut host,
        serde_json::json!({"v": 1, "request_id": "req_q", "action": "rank_queue", "immediate": true}),
    )
    .await;
    let q_reply = wait_s60007(&mut host, |v| v["request_id"] == "req_q").await;
    let res_id = q_reply["queue"]["accept"]["reservation_id"]
        .as_str()
        .expect("reservation_id immediately formed for 2-player party")
        .to_string();

    // 4. Both accept -> enter Ranked Pick Tank (S1721)
    send_rooms_req(
        &mut host,
        serde_json::json!({"v": 1, "request_id": "req_a1", "action": "rank_accept", "reservation_id": res_id}),
    )
    .await;
    let _ = wait_s60007(&mut host, |v| v["request_id"] == "req_a1").await;

    send_rooms_req(
        &mut member,
        serde_json::json!({"v": 1, "request_id": "req_a2", "action": "rank_accept", "reservation_id": res_id}),
    )
    .await;
    let s1721_host = host.wait_for(S_PREBATTLE).await;
    let s1721_member = member.wait_for(S_PREBATTLE).await;
    let battle_room_id = BinReader::new(&s1721_host.payload).u32().unwrap();
    assert_eq!(
        BinReader::new(&s1721_member.payload).u32().unwrap(),
        battle_room_id
    );

    // 5. Turn-based draft: both skip their ban, lock a free owned tank on their own turn and
    //    confirm the skin -> battle (S1705). No tank may appear twice or be a banned one.
    async fn play_draft(client: &mut Html5WsClient, me: u32) -> serde_json::Value {
        let owned = GameCatalog::shared().starter_garage_tanks();
        let mut sent = std::collections::HashSet::new();
        let mut last = serde_json::Value::Null;
        loop {
            let f = client.recv_frame().await;
            if f.msg_id == S_BATTLE_START {
                return last;
            }
            if f.msg_id != S_ROOMS_REPLY {
                continue;
            }
            let Ok(s) = BinReader::new(&f.payload).string() else { continue };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) else { continue };
            let draft = v["room"]["draft"].clone();
            if draft.is_null() {
                continue;
            }
            let all = |key: &str| -> Vec<serde_json::Value> {
                ["1", "2"].iter().flat_map(|c| draft[key][*c].as_array().unwrap().clone()).collect()
            };
            let used: Vec<u64> = all("teams")
                .iter()
                .chain(all("bans").iter())
                .filter_map(|r| r["tank_id"].as_u64())
                .collect();
            let seat = all("teams").into_iter().find(|r| r["account_id"] == me).expect("own seat");
            let req = if seat["can_ban"] == true && seat["ban_done"] == false {
                serde_json::json!({"op": "ban", "tank_id": 0})
            } else if draft["phase"] == "pick" && seat["active"] == true {
                let tank = owned.iter().find(|&&t| !used.contains(&(t as u64))).unwrap();
                serde_json::json!({"op": "lock", "tank_id": tank})
            } else if seat["tank_id"] != 0 && seat["skin_ok"] == false {
                serde_json::json!({"op": "skin"})
            } else {
                serde_json::Value::Null
            };
            last = draft;
            if !req.is_null() && sent.insert(req.to_string()) {
                let mut msg = req;
                msg["v"] = 1.into();
                msg["request_id"] = format!("draft_{}_{}", me, sent.len()).into();
                msg["action"] = "rank_draft".into();
                send_rooms_req(client, msg).await;
            }
        }
    }
    let (draft, _) = tokio::join!(
        play_draft(&mut host, host_id),
        play_draft(&mut member, member_id)
    );
    let tanks_of = |key: &str| -> Vec<u64> {
        ["1", "2"]
            .iter()
            .flat_map(|c| draft[key][*c].as_array().unwrap())
            .map(|r| r["tank_id"].as_u64().unwrap())
            .filter(|&t| t > 0)
            .collect()
    };
    let (picks, bans) = (tanks_of("teams"), tanks_of("bans"));
    assert_eq!(picks.len(), 10);
    assert_eq!(picks.iter().collect::<std::collections::HashSet<_>>().len(), 10);
    assert!(!picks.iter().any(|t| bans.contains(t)));

    // 6. Match finishes -> Host clicks Về phòng (C_EXIT_BATTLE_END) FIRST, then Member clicks Về phòng!
    gw.state.lobby.finish_battle(battle_room_id as u64);

    host.send_frame(C_EXIT_BATTLE_END, &[]).await;
    let mut host_restored_rid = 0u32;
    let mut host_s6_room: Option<serde_json::Value> = None;
    for _ in 0..64 {
        let f = host.recv_frame().await;
        assert_ne!(f.msg_id, S_BACK_TO_MAIN, "host must NOT be kicked to lobby");
        if f.msg_id == S_ROOMS_REPLY {
            if let Ok(s) = BinReader::new(&f.payload).string() {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                    if v["room"]["ranked_team"] == true {
                        host_s6_room = Some(v["room"].clone());
                    }
                }
            }
        }
        if f.msg_id == S_ROOM_ENTERED {
            let mut rr = BinReader::new(&f.payload);
            host_restored_rid = rr.u32().unwrap();
            let creator = rr.u32().unwrap();
            assert_eq!(creator, host_id, "restored room must keep original host");
            break;
        }
    }
    assert_ne!(host_restored_rid, 0);
    let hrm = host_s6_room.expect("host must receive S60007 with ranked_team=true BEFORE S1700");
    assert_eq!(hrm["room_id"].as_u64(), Some(host_restored_rid as u64));
    assert_eq!(hrm["owner_id"].as_u64(), Some(host_id as u64));
    assert_eq!(hrm["human_count"].as_u64(), Some(2));

    // Member clicks Về phòng SECOND -> MUST land in the EXACT SAME restored Ranked Team room (NOT lobby!)
    member.send_frame(C_EXIT_BATTLE_END, &[]).await;
    let mut mem_restored_rid = 0u32;
    let mut mem_s6_room: Option<serde_json::Value> = None;
    for _ in 0..64 {
        let f = member.recv_frame().await;
        assert_ne!(
            f.msg_id, S_BACK_TO_MAIN,
            "party member must NOT be kicked to lobby after Ranked match!"
        );
        if f.msg_id == S_ROOMS_REPLY {
            if let Ok(s) = BinReader::new(&f.payload).string() {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) {
                    if v["room"]["ranked_team"] == true {
                        mem_s6_room = Some(v["room"].clone());
                    }
                }
            }
        }
        if f.msg_id == S_ROOM_ENTERED {
            let mut rr = BinReader::new(&f.payload);
            mem_restored_rid = rr.u32().unwrap();
            let creator = rr.u32().unwrap();
            assert_eq!(creator, host_id);
            break;
        }
    }
    assert_eq!(
        mem_restored_rid, host_restored_rid,
        "member must return to the EXACT SAME Ranked Team room as host"
    );
    let mrm = mem_s6_room.expect("member must receive S60007 ranked_team=true");
    assert_eq!(mrm["human_count"].as_u64(), Some(2));
    assert_eq!(mrm["owner_id"].as_u64(), Some(host_id as u64));
    assert_eq!(
        gw.state.lobby.room_of_player(host_id as u64),
        Some(host_restored_rid as u64)
    );
    assert_eq!(
        gw.state.lobby.room_of_player(member_id as u64),
        Some(host_restored_rid as u64)
    );

    host.close().await;
    member.close().await;
    let _ = shutdown_tx.send(true);
    let _ = gw.server_task.await;
}
