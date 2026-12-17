use bangbang_rust_backend::db::DbStore;
use bangbang_rust_backend::preview_proxy::{start_preview_proxy, PreviewProxyConfig};
use serde_json::{json, Value};
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;

async fn http_call(
    addr: &str,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> (u16, Option<String>, Value) {
    let mut stream = TcpStream::connect(addr).await.expect("connect proxy");
    let body_bytes = body
        .as_ref()
        .map(|v| serde_json::to_vec(v).unwrap())
        .unwrap_or_default();
    let mut req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        method,
        path,
        addr,
        body_bytes.len()
    );
    if let Some(ck) = cookie {
        req.push_str(&format!("Cookie: {}\r\n", ck));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    if !body_bytes.is_empty() {
        stream.write_all(&body_bytes).await.unwrap();
    }
    let mut resp = Vec::new();
    stream.read_to_end(&mut resp).await.unwrap();
    let text = String::from_utf8_lossy(&resp);
    let (hdr, b) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = hdr
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let set_cookie = hdr.lines().find_map(|l| {
        let lower = l.to_ascii_lowercase();
        if lower.starts_with("set-cookie:") {
            let val = l.split_once(':')?.1.trim();
            Some(val.split(';').next()?.trim().to_string())
        } else {
            None
        }
    });
    let val = serde_json::from_str::<Value>(b).unwrap_or_else(|_| json!({ "raw": b }));
    (status, set_cookie, val)
}

#[tokio::test]
async fn test_full_rust_parity_features_end_to_end() {
    let tmp_db = std::env::temp_dir().join(format!(
        "bangbang_rust_parity_{}.sqlite3",
        bangbang_rust_backend::sixcube::now_unix_ms()
    ));
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let proxy = start_preview_proxy(
        PreviewProxyConfig {
            bind_addr: "127.0.0.1:0".to_string(),
            upstream_ws_addr: "127.0.0.1:1".to_string(),
            html5_root: PathBuf::from(r"d:\BANGBANG\www\html5"),
            db_path: Some(tmp_db.clone()),
        },
        shutdown_rx,
    )
    .await
    .expect("start proxy");
    let addr = proxy.local_addr.to_string();

    // 1. Health & Perf
    let (st, _, health) = http_call(&addr, "GET", "/health", None, None).await;
    assert_eq!(st, 200);
    assert_eq!(health["ok"], true);
    assert_eq!(health["db"], true);

    // 2. Register two users: hero_a (will be VIP + guild + mastery) and hero_b (outsider)
    let (st, ck_a_opt, reg_a) = http_call(
        &addr,
        "POST",
        "/api/register",
        None,
        Some(json!({ "username": "hero_a", "password": "password123" , "email":"pilot@example.com","phone":"0912345678"})),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(reg_a["success"], true);
    let ck_a = ck_a_opt.expect("hero_a cookie");
    let pid_a = reg_a["accountId"].as_u64().unwrap();

    let (st, ck_b_opt, _reg_b) = http_call(
        &addr,
        "POST",
        "/api/register",
        None,
        Some(json!({ "username": "hero_b", "password": "password123" , "email":"pilot@example.com","phone":"0912345678"})),
    )
    .await;
    assert_eq!(st, 200);
    let ck_b = ck_b_opt.expect("hero_b cookie");

    // Seed hero_a's authoritative wallet (cosmetic_shop_profile) and one garage tank.
    let db = DbStore::open(&tmp_db).expect("open db");
    db.with_conn(|c| {
        bangbang_rust_backend::py_storage::write_wallet(c, pid_a, [10_000, 500_000, 0, 0, 0, 0])?;
        c.execute(
            "INSERT INTO garage VALUES (?1, 0, 'hero-a-tank', 10000001, '{\"tank_id\":10000001,\"level\":3,\"cont_type\":0}')",
            rusqlite::params![pid_a as i64],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .unwrap();

    // 3. VIP (player_actions): +500 ĐTQ package → VIP3, claim tier 3 once (409 on repeat)
    let (st, _, vip_buy) = http_call(
        &addr,
        "POST",
        "/api/vip/buy",
        Some(&ck_a),
        Some(json!({ "packageId": "vip_pack_500" })),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(vip_buy["success"], true);
    assert_eq!(vip_buy["vipLevel"], 3);

    let (st, _, vip_claim) = http_call(
        &addr,
        "POST",
        "/api/vip/claim",
        Some(&ck_a),
        Some(json!({ "level": 3 })),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(vip_claim["success"], true);
    let (st2, _, vip_dup) = http_call(
        &addr,
        "POST",
        "/api/vip/claim",
        Some(&ck_a),
        Some(json!({ "level": 3 })),
    )
    .await;
    assert_eq!(st2, 409);
    assert_eq!(vip_dup["success"], false);

    // 4. Wheel: buy balls (Xu khóa first, then Xu) & VIP spin (VIP3+)
    let (st, _, w_buy) = http_call(
        &addr,
        "POST",
        "/api/player/wheel/buy",
        Some(&ck_a),
        Some(json!({ "count": 3 })),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(w_buy["success"], true);
    assert_eq!(w_buy["wheel"]["balls"], 3);

    let (st, _, w_spin_vip) = http_call(
        &addr,
        "POST",
        "/api/player/wheel/spin",
        Some(&ck_a),
        Some(json!({ "vip": true })),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(w_spin_vip["success"], true);

    // Non-VIP hero_b is blocked from VIP wheel
    let (st, _, w_spin_b) = http_call(
        &addr,
        "POST",
        "/api/player/wheel/spin",
        Some(&ck_b),
        Some(json!({ "vip": true })),
    )
    .await;
    assert_eq!(st, 400);
    assert_eq!(w_spin_b["success"], false);

    // 5. Progression (239 native achievements, tank medal upgrades removed), Quests
    let (st, _, prog) = http_call(&addr, "GET", "/api/player/progression", Some(&ck_a), None).await;
    assert_eq!(st, 200);
    assert_eq!(prog["sprays"].as_array().unwrap().len(), 23);
    assert!(prog["tank_medals"].as_array().unwrap().is_empty());
    let (st, _, med) = http_call(
        &addr,
        "POST",
        "/api/player/medal/upgrade",
        Some(&ck_a),
        Some(json!({ "tank_id": 10000001 })),
    )
    .await;
    assert_eq!(st, 400);
    assert_eq!(med["success"], false);

    // 6. Christmas Exchange (Trứng Giao Long = 49 candy + 20 snowflake, christmas_event:{pid})
    let (st, _, xmas_fail) = http_call(
        &addr,
        "POST",
        "/api/christmas/exchange",
        Some(&ck_a),
        Some(json!({ "recipeId": "tank_egg_giaolong" })),
    )
    .await;
    assert_eq!(st, 400);
    assert_eq!(xmas_fail["success"], false);

    db.set_setting(
        &format!("christmas_event:{}", pid_a),
        r#"{"candy":49,"snowflake":20}"#,
    )
    .unwrap();
    let (st, _, xmas_ok) = http_call(
        &addr,
        "POST",
        "/api/christmas/exchange",
        Some(&ck_a),
        Some(json!({ "recipeId": "tank_egg_giaolong" })),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(xmas_ok["success"], true);
    assert_eq!(xmas_ok["candy"], 0);
    assert_eq!(xmas_ok["snowflake"], 0);
    assert_eq!(db.count_item(pid_a, 2009308), 1);

    // 7. PvE Sweep Clear-Gate (blocked before clear, succeeds after clear + tickets)
    let tickets_before = db.count_item(pid_a, 8000006);
    db.grant_item(pid_a, 8000006, 2, 5).unwrap();
    let (st, _, sw_block) = http_call(
        &addr,
        "POST",
        "/api/pve/sweep",
        Some(&ck_a),
        Some(json!({ "map_id": 201, "difficulty": "normal", "count": 1 })),
    )
    .await;
    assert_eq!(st, 400);
    assert_eq!(sw_block["success"], false);

    bangbang_rust_backend::pve::mark_stage_cleared(&db, pid_a, 201, 0).unwrap();
    let (st, _, sw_ok) = http_call(
        &addr,
        "POST",
        "/api/pve/sweep",
        Some(&ck_a),
        Some(json!({ "map_id": 201, "difficulty": "normal", "count": 1 })),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(sw_ok["success"], true);
    assert_eq!(sw_ok["tickets_remaining"], tickets_before + 4);

    // 8. Tank Mastery Leaderboard & Top 1 Badge ("Top 1 Giao Long")
    db.with_conn(|conn| {
        conn.execute(
            "INSERT OR REPLACE INTO tank_mastery(user_id, tank_id, mastery_points, wins, matches_played, updated_at) VALUES(?1, 10000118, 250, 10, 12, 1)",
            rusqlite::params![pid_a as i64],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .unwrap();
    let (st, _, lb) = http_call(
        &addr,
        "GET",
        "/api/tank-mastery/leaderboard?tank_id=10000118",
        Some(&ck_a),
        None,
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(lb["tankName"], "Giao Long");
    assert_eq!(lb["rows"][0]["badge"]["label"], "Top 1 Giao Long");

    let (st, _, badges) = http_call(
        &addr,
        "POST",
        "/api/tank-mastery/badges",
        Some(&ck_a),
        Some(json!({ "pairs": [{ "profileId": pid_a, "tankId": 10000118 }] })),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(
        badges["badges"][format!("{}:10000118", pid_a)]["label"],
        "Top 1 Giao Long"
    );

    // 9. Guild Chat Isolation (non-member rejected; member sends & receives)
    let (st, _, gc_fail) = http_call(
        &addr,
        "POST",
        "/api/chat/send",
        Some(&ck_b),
        Some(json!({ "channel": "guild", "text": "No guild" })),
    )
    .await;
    assert_eq!(st, 400);
    assert!(gc_fail["message"].as_str().unwrap().contains("Bang hội"));

    bangbang_rust_backend::guilds::create_guild(&db, pid_a, "RustLegion").unwrap();
    let (st, _, gc_ok) = http_call(
        &addr,
        "POST",
        "/api/chat/send",
        Some(&ck_a),
        Some(json!({ "channel": "guild", "text": "Hello guild!" })),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(gc_ok["success"], true);

    // 10. Admin Maintenance Mode + Music Reorder Persistence
    let (st, adm_ck_opt, adm_login) = http_call(
        &addr,
        "POST",
        "/api/admin-center/auth/login",
        None,
        Some(json!({ "password": "admin123" })),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(adm_login["success"], true);
    let adm_ck = adm_ck_opt.expect("admin cookie");

    // Enable maintenance allowing only hero_a
    let (st, _, m_on) = http_call(
        &addr,
        "POST",
        "/api/admin-center/maintenance",
        Some(&adm_ck),
        Some(json!({ "enabled": true, "message": "Đang bảo trì test!", "allowList": "hero_a" })),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(m_on["config"]["enabled"], true);

    // hero_b blocked (503), hero_a allowed (200)
    let (st_b, _, login_b) = http_call(
        &addr,
        "POST",
        "/api/login",
        None,
        Some(json!({ "username": "hero_b", "password": "password123" })),
    )
    .await;
    // app.py: refused logins answer 200 with success=false (+ maintenance flag).
    assert_eq!(st_b, 200);
    assert_eq!(login_b["success"], false);
    assert_eq!(login_b["maintenance"], true);

    let (st_a, _, login_a) = http_call(
        &addr,
        "POST",
        "/api/login",
        None,
        Some(json!({ "username": "hero_a", "password": "password123" })),
    )
    .await;
    assert_eq!(st_a, 200);
    assert_eq!(login_a["success"], true);

    // Admin music reorder persistence (#1 -> #2)
    let (st, _, _) = http_call(
        &addr,
        "POST",
        "/api/admin-center/music",
        Some(&adm_ck),
        Some(json!({
            "enabled": true,
            "tracks": [
                { "id": "t2", "title": "Track Two", "enabled": true },
                { "id": "t1", "title": "Track One", "enabled": true },
                { "id": "t3", "title": "Disabled", "enabled": false }
            ]
        })),
    )
    .await;
    assert_eq!(st, 200);
    let (st, _, pl) = http_call(&addr, "GET", "/api/music/playlist", None, None).await;
    assert_eq!(st, 200);
    let tracks = pl["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0]["id"], "t2");
    assert_eq!(tracks[1]["id"], "t1");

    // 11. WAL maintenance runs cleanly
    assert!(db.run_wal_maintenance().is_ok());

    let _ = shutdown_tx.send(true);
    let _ = proxy.server_task.await;
    drop(db);
    let _ = std::fs::remove_file(&tmp_db);
}
