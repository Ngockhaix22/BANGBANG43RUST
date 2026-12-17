//! Phase 1 integration tests: SQLite WAL DB + HTTP `/api/register`, `/api/login`, `/api/session`, `/api/logout`.

use bangbang_rust_backend::db::DbStore;
use bangbang_rust_backend::preview_proxy::{start_preview_proxy, PreviewProxyConfig};
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;

async fn http_post(
    addr: &str,
    path: &str,
    body: &str,
    cookie: Option<&str>,
) -> (u16, Option<String>, serde_json::Value) {
    let mut stream = TcpStream::connect(addr).await.expect("HTTP connect failed");
    let cookie_line = match cookie {
        Some(c) => format!("Cookie: bb_session={}\r\n", c),
        None => String::new(),
    };
    let req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
        path,
        addr,
        cookie_line,
        body.len(),
        body
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (headers_str, body_str) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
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
                    if let Some((_, val)) = first.split_once('=') {
                        if !val.is_empty() {
                            set_cookie = Some(val.to_string());
                        }
                    }
                }
            }
        }
    }
    let json = serde_json::from_str(body_str).unwrap_or(serde_json::Value::Null);
    (status, set_cookie, json)
}

#[tokio::test]
async fn test_phase1_http_register_login_session_logout_with_wal_db() {
    let tmp_db = std::env::temp_dir().join(format!(
        "bangbang_phase1_http_{}.sqlite3",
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
        .expect("start phase1 http server");
    let addr = proxy.local_addr.to_string();

    // Missing contacts must not create a partial account or issue a cookie.
    for body in [
        r#"{"username":"phase1_user","password":"pass123","email":"pilot@example.com"}"#,
        r#"{"username":"phase1_user","password":"pass123","phone":"0912345678"}"#,
    ] {
        let (_, cookie, response) = http_post(&addr, "/api/register", body, None).await;
        assert_eq!(response["success"], false);
        assert!(cookie.is_none());
    }
    // 1. Register new account
    let (st, cookie_opt, reg_json) = http_post(
        &addr,
        "/api/register",
        r#"{"username":"phase1_user","password":"pass123", "email":"pilot@example.com","phone":"0912345678"}"#,
        None,
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(reg_json["success"], true);
    assert_eq!(reg_json["username"], "phase1_user");
    let reg_cookie = cookie_opt.expect("Set-Cookie header expected on register");

    // 2. Wrong password rejected
    let (st_bad, _, bad_json) = http_post(
        &addr,
        "/api/login",
        r#"{"username":"phase1_user","password":"wrong"}"#,
        None,
    )
    .await;
    assert_eq!(st_bad, 200);
    assert_eq!(bad_json["success"], false);

    // 3. Correct login issues session cookie
    let (st_ok, login_cookie_opt, login_json) = http_post(
        &addr,
        "/api/login",
        r#"{"username":"phase1_user","password":"pass123"}"#,
        None,
    )
    .await;
    assert_eq!(st_ok, 200);
    assert_eq!(login_json["success"], true);
    let login_cookie = login_cookie_opt.expect("Set-Cookie header expected on login");
    assert_ne!(login_cookie, reg_cookie);

    // 4. Restore session with cookie mints fresh native loginToken
    let (st_sess, _, sess_json) = http_post(&addr, "/api/session", "{}", Some(&login_cookie)).await;
    assert_eq!(st_sess, 200);
    assert_eq!(sess_json["success"], true);
    assert_eq!(sess_json["username"], "phase1_user");
    assert_ne!(sess_json["loginToken"], login_json["loginToken"]);

    // 5. Logout invalidates cookie
    let (st_out, _, out_json) = http_post(&addr, "/api/logout", "{}", Some(&login_cookie)).await;
    assert_eq!(st_out, 200);
    assert_eq!(out_json["success"], true);

    let (_, _, after_out) = http_post(&addr, "/api/session", "{}", Some(&login_cookie)).await;
    assert_eq!(after_out["success"], false);

    let _ = shutdown_tx.send(true);
    let _ = proxy.server_task.await;

    // 6. Verify SQLite DB integrity & WAL mode
    let check_db = DbStore::open(&tmp_db).unwrap();
    assert_eq!(check_db.journal_mode().unwrap().to_lowercase(), "wal");
    assert_eq!(check_db.quick_check().unwrap().to_lowercase(), "ok");
    drop(check_db);

    let _ = std::fs::remove_file(&tmp_db);
    let _ = std::fs::remove_file(tmp_db.with_extension("sqlite3-wal"));
    let _ = std::fs::remove_file(tmp_db.with_extension("sqlite3-shm"));
}
