//! Concurrency probe matching `port/REQUESTS.md` ("KHẨN – PING VỌT"):
//! Runs gateway + preview_proxy on a 2-worker Tokio runtime (same as the 2-vCPU VPS),
//! seeds 600 players & 7,000 garage rows, connects WS `?role=GATE` sending `C_TICK` (msg 61)
//! every 250ms to measure `S1003` RTT while firing 16 parallel leaderboard HTTP requests.
//! Asserts every HTTP call returns 200 OK and max WS RTT stays < 150ms.

use bangbang_rust_backend::config::ServerConfig;
use bangbang_rust_backend::db::DbStore;
use bangbang_rust_backend::gateway::{start_gateway_with_state, GatewayState};
use bangbang_rust_backend::preview_proxy::{start_preview_proxy, PreviewProxyConfig};
use bangbang_rust_backend::sixcube::{
    encode_sixcube_frame, SixcubeParser, C_TICK, HANDSHAKE_BYTES, S_TICK,
};
use futures_util::{SinkExt, StreamExt};
use rusqlite::params;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

fn seed_600_players_7000_tanks(path: &PathBuf) -> DbStore {
    let db = DbStore::open(path).expect("open tmp db");
    db.with_conn(|c| {
        let tx = c.unchecked_transaction().map_err(|e| e.to_string())?;
        for i in 1..=600_i64 {
            let uname = format!("p{}", i);
            tx.execute(
                "INSERT INTO users(username, salt, pw, created) VALUES(?1, 's', 'p', 1)",
                params![uname],
            )
            .map_err(|e| e.to_string())?;
            let st = serde_json::json!({
                "name": format!("Pilot{}", i),
                "char_uuid": format!("char-{}", i),
                "level": 30,
                "sex": 1,
                "avatar": 3000001,
                "vip_level": (i % 5),
                "elo": 1000 + i,
                "tank_id": 10000001
            })
            .to_string();
            tx.execute(
                "INSERT INTO worlds(profile_id, state) VALUES(?1, ?2)",
                params![i, st],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO characters(profile_id, username) VALUES(?1, ?2)",
                params![i, uname],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO settings(name, value) VALUES(?1, ?2)",
                params![
                    format!("profile:{}:cosmetic_shop_profile", i),
                    serde_json::json!({ "avatar": 3000010 + (i % 5) }).to_string()
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        for t in 0..7000_i64 {
            let pid = (t % 600) + 1;
            let ord = t / 600;
            let is_primary = ord == 2;
            let data = serde_json::json!({
                "tank_id": 10000001 + ord,
                "level": 5,
                "ext_flag": if is_primary { 2 } else { 0 },
                "external_id": if is_primary { 3000180 } else { 0 },
                "halo_id": if is_primary { 5500014 } else { 0 }
            })
            .to_string();
            tx.execute(
                "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, ?2, ?3, ?4, ?5)",
                params![pid, ord, format!("g-{}-{}", pid, ord), 10000001 + ord, data],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    })
    .expect("seed 600x7000");
    db
}

async fn http_get(addr: &str, path: &str) -> (u16, f64) {
    let t0 = Instant::now();
    let mut stream = TcpStream::connect(addr).await.expect("http connect");
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        path, addr
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let status = String::from_utf8_lossy(&raw)
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    (status, ms)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_tick_rtt_stays_under_150ms_during_16_parallel_leaderboard_queries() {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let tmp_db = std::env::temp_dir().join(format!(
        "bb_rust_ping_probe_{}_{}.sqlite3",
        std::process::id(),
        now_ms
    ));
    let db = seed_600_players_7000_tanks(&tmp_db);
    drop(db);

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let mut gw_cfg = ServerConfig::default();
    gw_cfg.bind_addr = "127.0.0.1:0".to_string();
    let gw_state = GatewayState::with_system_clock(gw_cfg.clone());
    let gw = start_gateway_with_state(Arc::clone(&gw_state), shutdown_rx.clone())
        .await
        .expect("start gateway");

    let proxy_cfg = PreviewProxyConfig {
        bind_addr: "127.0.0.1:0".to_string(),
        upstream_ws_addr: gw.local_addr.to_string(),
        html5_root: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("web_override"),
        db_path: Some(tmp_db.clone()),
    };
    let proxy = start_preview_proxy(proxy_cfg, shutdown_rx)
        .await
        .expect("start preview proxy");
    let http_addr = proxy.local_addr.to_string();

    let ws_url = format!("ws://{}/?role=GATE", gw.local_addr);
    let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("ws connect");
    let first = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .expect("handshake timeout")
        .expect("ws stream ended")
        .expect("ws handshake err");
    if let Message::Binary(b) = first {
        assert!(b.len() >= 2 && b[0] == HANDSHAKE_BYTES[0] && b[1] == HANDSHAKE_BYTES[1]);
    } else {
        panic!("expected binary handshake");
    }

    let c_tick = encode_sixcube_frame(C_TICK, &[]).unwrap();
    let http_addr_bg = http_addr.clone();
    let blast_handle = tokio::spawn(async move {
        let paths = [
            "/crankquery.php?rt=11&p=0&limit=10",
            "/crankquery.php?rt=4&season=current&p=0&limit=10",
            "/ccharrankquery.php?rt=11&char=Pilot1",
            "/ccharrankquery.php?rt=4&season=current&char=Pilot1",
        ];
        let mut results = Vec::new();
        for wave in 0..2 {
            let mut futs = Vec::new();
            for i in 0..16 {
                let a = http_addr_bg.clone();
                let p = paths[i % paths.len()].to_string();
                futs.push(tokio::spawn(async move {
                    let (st, ms) = http_get(&a, &p).await;
                    (wave, st, ms, p)
                }));
            }
            for f in futs {
                results.push(f.await.unwrap());
            }
        }
        results
    });

    let mut parser = SixcubeParser::new();
    let mut rtts = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    while !blast_handle.is_finished() || rtts.len() < 4 {
        tick.tick().await;
        let t0 = Instant::now();
        ws.send(Message::Binary(c_tick.clone().into())).await.unwrap();
        let got_s1003 = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let msg = ws.next().await.expect("ws closed").expect("ws err");
                if let Message::Binary(bytes) = msg {
                    if let Ok(frames) = parser.push(&bytes) {
                        if frames.iter().any(|f| f.msg_id == S_TICK) {
                            return true;
                        }
                    }
                }
            }
        })
        .await
        .unwrap_or(false);
        assert!(got_s1003, "expected S1003 response to C_TICK");
        rtts.push(t0.elapsed().as_secs_f64() * 1000.0);
        if rtts.len() >= 20 {
            break;
        }
    }

    let http_results = blast_handle.await.unwrap();
    let max_rtt = rtts.iter().copied().fold(0.0_f64, f64::max);
    let max_http_wave0 = http_results
        .iter()
        .filter(|(w, _, _, _)| *w == 0)
        .map(|(_, _, ms, _)| *ms)
        .fold(0.0_f64, f64::max);
    let max_http_wave1 = http_results
        .iter()
        .filter(|(w, _, _, _)| *w == 1)
        .map(|(_, _, ms, _)| *ms)
        .fold(0.0_f64, f64::max);
    for (w, st, ms, p) in &http_results {
        assert_eq!(*st, 200, "wave {} {} returned {}", w, p, st);
        assert!(*ms < 2000.0, "wave {} {} took {:.1}ms", w, p, ms);
    }
    eprintln!(
        "ping_under_rank_load: rtts={:?} max_rtt={:.2}ms wave0_max_http={:.2}ms wave1_max_http={:.2}ms",
        rtts.iter().map(|x| (*x * 10.0).round() / 10.0).collect::<Vec<_>>(),
        max_rtt,
        max_http_wave0,
        max_http_wave1
    );
    assert!(
        max_rtt < 150.0,
        "WS S1003 RTT spiked to {:.2}ms (must be < 150ms)",
        max_rtt
    );

    let _ = shutdown_tx.send(true);
    let _ = std::fs::remove_file(&tmp_db);
    let _ = std::fs::remove_file(tmp_db.with_extension("sqlite3-wal"));
    let _ = std::fs::remove_file(tmp_db.with_extension("sqlite3-shm"));
}
