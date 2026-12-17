//! End-to-end integration test covering all 5 Full-Rust phases:
//! Phase 1 (WAL DB & Auth/Session), Phase 2 (Profile/Garage/Friends/Mastery),
//! Phase 3 (Shop `/capi/*` & Atomic Buy/Upgrade), Phase 4 (Events/Theme/Giftcode/Admin Center),
//! Phase 5 (Match Result Persistence & DB Integrity).

use bangbang_rust_backend::db::DbStore;
use bangbang_rust_backend::preview_proxy::{start_preview_proxy, PreviewProxyConfig};
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;

async fn http_call(
    addr: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
    cookie_header: Option<&str>,
) -> (u16, Option<String>, String) {
    let mut stream = TcpStream::connect(addr).await.expect("HTTP connect failed");
    let body_str = body.unwrap_or("");
    let cookie_line = match cookie_header {
        Some(c) => format!("Cookie: {}\r\n", c),
        None => String::new(),
    };
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
        method,
        path,
        addr,
        cookie_line,
        body_str.len(),
        body_str
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (headers_str, body_out) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = headers_str
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let mut set_cookie = None;
    for line in headers_str.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("set-cookie") {
                if let Some(first) = v.trim().split(';').next() {
                    set_cookie = Some(first.to_string());
                }
            }
        }
    }
    (status, set_cookie, body_out.to_string())
}

#[tokio::test]
async fn test_full_rust_phases_1_to_5_end_to_end() {
    let tmp_db = std::env::temp_dir().join(format!(
        "bangbang_full_phases_{}.sqlite3",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&tmp_db);

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let cfg = PreviewProxyConfig {
        bind_addr: "127.0.0.1:0".to_string(),
        upstream_ws_addr: "127.0.0.1:9001".to_string(),
        html5_root: PathBuf::from(r"d:\BANGBANG\www\html5"),
        db_path: Some(tmp_db.clone()),
    };
    let proxy = start_preview_proxy(cfg, shutdown_rx)
        .await
        .expect("start full-rust server");
    let addr = proxy.local_addr.to_string();

    // ---- Phase 1: Register & Auth Cookie ----
    let (st, player_cookie_opt, body) = http_call(
        &addr,
        "POST",
        "/api/register",
        Some(r#"{"username":"full_pilot","password":"secret", "email":"pilot@example.com","phone":"0912345678"}"#),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let reg: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reg["success"], true);
    let player_cookie = player_cookie_opt.expect("bb_session cookie expected");

    // ---- Phase 2: Profile, Starter Tanks, Friends ----
    let (st_prof, _, prof_body) = http_call(
        &addr,
        "GET",
        "/api/player/profile",
        None,
        Some(&player_cookie),
    )
    .await;
    assert_eq!(st_prof, 200);
    let prof_json: serde_json::Value = serde_json::from_str(&prof_body).unwrap();
    assert_eq!(prof_json["success"], true);
    assert_eq!(prof_json["profile"]["username"], "full_pilot");
    assert_eq!(prof_json["profile"]["currency"]["cash"], 1000);
    assert!(prof_json["profile"]["tanks"].as_array().unwrap().len() >= 1);

    let (_, _, _) = http_call(
        &addr,
        "POST",
        "/api/player/friend/add",
        Some(r#"{"friend":"wingman_01"}"#),
        Some(&player_cookie),
    )
    .await;
    let (_, _, fr_body) = http_call(
        &addr,
        "GET",
        "/api/player/friends",
        None,
        Some(&player_cookie),
    )
    .await;
    let fr_json: serde_json::Value = serde_json::from_str(&fr_body).unwrap();
    assert_eq!(fr_json["friends"][0]["username"], "wingman_01");

    // ---- Phase 3: Shop Query (/capi/normalshopquery.php) + Atomic Buy + Idempotency + Upgrade ----
    let (st_shop, _, shop_body) =
        http_call(&addr, "GET", "/capi/normalshopquery.php", None, None).await;
    assert_eq!(st_shop, 200);
    let shop_json: serde_json::Value = serde_json::from_str(&shop_body).unwrap();
    assert_eq!(shop_json["v"], 1);
    assert_eq!(shop_json["revision"].as_str().unwrap().len(), 64);
    assert!(shop_json["tabs"].as_array().unwrap().len() >= 1);
    assert!(shop_json["offers"].as_array().unwrap().len() >= 100);
    assert!(shop_json["boxes"].is_object());

    // Live Lobby Theme (/api/lobby-theme), Christmas Event (/api/christmas/status), Guild & Hero Rank PHP routes
    let (st_theme, _, theme_body) = http_call(&addr, "GET", "/api/lobby-theme", None, None).await;
    assert_eq!(st_theme, 200);
    let theme_json: serde_json::Value = serde_json::from_str(&theme_body).unwrap();
    assert_eq!(theme_json["success"], true);
    assert!(theme_json["theme"]["image"]
        .as_str()
        .unwrap()
        .contains("/themes/"));

    let (st_xmas, _, xmas_body) = http_call(
        &addr,
        "GET",
        "/api/christmas/status",
        None,
        Some(&player_cookie),
    )
    .await;
    assert_eq!(st_xmas, 200);
    let xmas_json: serde_json::Value = serde_json::from_str(&xmas_body).unwrap();
    assert_eq!(xmas_json["success"], true);
    assert!(!xmas_json["offers"].as_array().unwrap().is_empty());

    let (st_guild, _, guild_body) =
        http_call(&addr, "GET", "/cGuildList.php?p=1&li=10", None, None).await;
    assert_eq!(st_guild, 200);
    let guild_json: serde_json::Value = serde_json::from_str(&guild_body).unwrap();
    assert!(guild_json["datas"].is_array());

    let (st_rank, _, rank_body) = http_call(
        &addr,
        "GET",
        "/crankquery.php?rt=11&rd=0&p=0&limit=10",
        None,
        None,
    )
    .await;
    assert_eq!(st_rank, 200);
    let rank_json: serde_json::Value = serde_json::from_str(&rank_body).unwrap();
    assert!(rank_json["rank"].is_array());

    // Buy 2x goodsId 999200001 (20 cash each = 40 cash total)
    let (_, _, buy_body) = http_call(
        &addr,
        "POST",
        "/api/shop/buy",
        Some(r#"{"goodsId":999200001,"coinType":1,"quantity":2,"requestId":"ord-1"}"#),
        Some(&player_cookie),
    )
    .await;
    let buy_json: serde_json::Value = serde_json::from_str(&buy_body).unwrap();
    assert_eq!(buy_json["success"], true);
    assert_eq!(buy_json["receipt"]["total_cost"], 40);
    assert_eq!(buy_json["receipt"]["currency"]["cash"], 960);

    // Retry same requestId -> idempotent, NO double charge!
    let (_, _, buy_dup) = http_call(
        &addr,
        "POST",
        "/api/shop/buy",
        Some(r#"{"goodsId":999200001,"coinType":1,"quantity":2,"requestId":"ord-1"}"#),
        Some(&player_cookie),
    )
    .await;
    let buy_dup_json: serde_json::Value = serde_json::from_str(&buy_dup).unwrap();
    assert_eq!(buy_dup_json["receipt"]["currency"]["cash"], 960);

    // Insufficient funds -> fails cleanly, balance untouched
    let (_, _, buy_fail) = http_call(
        &addr,
        "POST",
        "/api/shop/buy",
        Some(r#"{"goodsId":999200001,"coinType":1,"quantity":500}"#),
        Some(&player_cookie),
    )
    .await;
    let buy_fail_json: serde_json::Value = serde_json::from_str(&buy_fail).unwrap();
    assert_eq!(buy_fail_json["success"], false);

    // Atomic tank upgrade (tank 10000001 level 10 -> 11, costs 5500 Bạc out of 10000).
    // "Bạc" is wallet slot [1] (progression_extras._get_wallet_silver), JSON field `golden`.
    {
        let db = DbStore::open(&tmp_db).unwrap();
        db.with_conn(|c| {
            let pid: i64 = c
                .query_row(
                    "SELECT profile_id FROM characters WHERE username='full_pilot'",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let mut w =
                bangbang_rust_backend::py_storage::read_wallet(c, pid as u64).unwrap_or([0; 6]);
            w[1] = 10000;
            bangbang_rust_backend::py_storage::write_wallet(c, pid as u64, w)
        })
        .unwrap();
    }
    let (_, _, upg_body) = http_call(
        &addr,
        "POST",
        "/api/garage/upgrade",
        Some(r#"{"tankId":10000001}"#),
        Some(&player_cookie),
    )
    .await;
    let upg_json: serde_json::Value = serde_json::from_str(&upg_body).unwrap();
    assert_eq!(upg_json["success"], true);
    assert_eq!(upg_json["tank"]["level"], 11);
    assert_eq!(upg_json["currency"]["golden"], 4500);

    // ---- Phase 4: Giftcode + Admin Auth + Events/Theme Save + IP Ban + Static /admin/ ----
    let (_, _, gc1) = http_call(
        &addr,
        "POST",
        "/api/giftcode",
        Some(r#"{"code":"RUST2026"}"#),
        Some(&player_cookie),
    )
    .await;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&gc1).unwrap()["success"],
        true
    );

    // Duplicate giftcode rejected
    let (_, _, gc2) = http_call(
        &addr,
        "POST",
        "/api/giftcode",
        Some(r#"{"code":"RUST2026"}"#),
        Some(&player_cookie),
    )
    .await;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&gc2).unwrap()["success"],
        false
    );

    // Unauthorized admin call must return 401
    let (st_unauth, _, _) = http_call(&addr, "GET", "/api/admin-center/overview", None, None).await;
    assert_eq!(st_unauth, 401);

    // Admin login
    let (st_adm, admin_cookie_opt, _) = http_call(
        &addr,
        "POST",
        "/api/admin-center/auth/login",
        Some(r#"{"password":"admin123"}"#),
        None,
    )
    .await;
    assert_eq!(st_adm, 200);
    let admin_cookie = admin_cookie_opt.expect("bb_admin_session expected");

    // Admin overview & theme select persisted to SQLite
    let (st_ov, _, ov_body) = http_call(
        &addr,
        "GET",
        "/api/admin-center/overview",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(st_ov, 200);
    let ov_json: serde_json::Value = serde_json::from_str(&ov_body).unwrap();
    assert_eq!(ov_json["dbIntegrity"], "ok");
    assert_eq!(ov_json["journalMode"], "wal");

    let (_, _, _) = http_call(
        &addr,
        "POST",
        "/api/theme-admin/select",
        Some(r#"{"themeId":"tet","particles":"petals"}"#),
        Some(&admin_cookie),
    )
    .await;
    let (_, _, theme_body) = http_call(&addr, "GET", "/api/lobby-theme", None, None).await;
    let theme_val: serde_json::Value = serde_json::from_str(&theme_body).unwrap();
    assert_eq!(theme_val["activeTheme"], "tet");
    assert_eq!(theme_val["particles"], "petals");

    // Admin shop add item & verify it appears in /api/admin-center/shop
    let (st_add, _, add_body) = http_call(
        &addr,
        "POST",
        "/api/admin-center/shop/add",
        Some(r#"{"itemId":8000006,"name":"Test Rust Item","tab":1,"price":50,"coinType":1,"grantKind":"item"}"#),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(st_add, 200);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&add_body).unwrap()["success"],
        true
    );
    let (_, _, shop_after) = http_call(
        &addr,
        "GET",
        "/api/admin-center/shop",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert!(shop_after.contains("Test Rust Item"));

    // Admin IP ban add/list/remove
    let (_, _, _) = http_call(
        &addr,
        "POST",
        "/api/admin-center/ip-bans/add",
        Some(r#"{"ip":"10.0.0.99","reason":"spam"}"#),
        Some(&admin_cookie),
    )
    .await;
    let (_, _, bans_body) = http_call(
        &addr,
        "GET",
        "/api/admin-center/ip-bans",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&bans_body).unwrap()["bans"][0]["ip"],
        "10.0.0.99"
    );
    let (_, _, _) = http_call(
        &addr,
        "POST",
        "/api/admin-center/ip-bans/remove",
        Some(r#"{"ip":"10.0.0.99"}"#),
        Some(&admin_cookie),
    )
    .await;

    // Static read-only /admin/ serves 200 OK
    let (st_admin_ui, _, _) = http_call(&addr, "GET", "/admin/", None, None).await;
    assert_eq!(st_admin_ui, 200);

    // ---- Phase 5: Original-server progression contract ----
    // `/api/match/record` never existed in d:\BANGBANG (results are settled server-side).
    let (st_m, _, _) = http_call(
        &addr,
        "POST",
        "/api/match/record",
        Some(r#"{"matchUuid":"m-001","tankId":10000001,"won":true,"score":250}"#),
        Some(&player_cookie),
    )
    .await;
    assert_ne!(st_m, 200);

    let (st_q, _, q_body) = http_call(
        &addr,
        "GET",
        "/api/player/quests",
        None,
        Some(&player_cookie),
    )
    .await;
    assert_eq!(st_q, 200);
    let q_json: serde_json::Value = serde_json::from_str(&q_body).unwrap();
    assert_eq!(q_json["daily"].as_array().unwrap().len(), 6);
    assert_eq!(q_json["weekly"].as_array().unwrap().len(), 4);

    let (st_x, _, x_body) = http_call(
        &addr,
        "GET",
        "/api/christmas/match-reward?matchUuid=none",
        None,
        Some(&player_cookie),
    )
    .await;
    assert_eq!(st_x, 200);
    let x_json: serde_json::Value = serde_json::from_str(&x_body).unwrap();
    assert_eq!(x_json["success"], true);

    let _ = shutdown_tx.send(true);
    let _ = proxy.server_task.await;

    // Verify DB integrity after all 5 phases
    let check_db = DbStore::open(&tmp_db).unwrap();
    assert_eq!(check_db.quick_check().unwrap().to_lowercase(), "ok");
    drop(check_db);
    let _ = std::fs::remove_file(&tmp_db);
    let _ = std::fs::remove_file(tmp_db.with_extension("sqlite3-wal"));
    let _ = std::fs::remove_file(tmp_db.with_extension("sqlite3-shm"));
}
