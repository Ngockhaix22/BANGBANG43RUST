//! Port of `d:\BANGBANG\server\player_ops.py` sections 2–3: maintenance mode
//! (`fvn_maintenance`), concurrent online limit + FIFO login queue (`fvn_online_limit`),
//! login IP / online-duration tracking (`player_presence_log`) and kick.
//!
//! Live connections come from `runtime` (the in-process gateway), like `_ACTIVE_CONNS`.

use crate::runtime;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub const LIMIT_KEY: &str = "fvn_online_limit";
pub const MAINTENANCE_KEY: &str = "fvn_maintenance";
pub const DEFAULT_MAINTENANCE_MESSAGE: &str = "Máy chủ đang bảo trì. Vui lòng quay lại sau.";
const MAX_MAINTENANCE_ALLOW: usize = 500;
const QUEUE_STALE_SEC: f64 = 20.0;
const DEFAULT_ADMIT_GRACE_SEC: i64 = 30;
const MAX_IP_HISTORY: usize = 12;

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn setting(conn: &Connection, key: &str) -> Option<Value> {
    conn.query_row(
        "SELECT value FROM settings WHERE name=?1",
        params![key],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|s| serde_json::from_str(&s).ok())
}

fn put(conn: &Connection, key: &str, v: &Value) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![key, v.to_string()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

// ------------------------------------------------------------------ maintenance

fn normalize_allowlist(raw: Option<&Value>) -> Vec<String> {
    let items: Vec<String> = match raw {
        Some(Value::String(s)) => s
            .replace(',', "\n")
            .lines()
            .map(|l| l.to_string())
            .collect(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| v.to_string())
            })
            .collect(),
        _ => Vec::new(),
    };
    let mut out: Vec<String> = Vec::new();
    for it in items {
        let name = it.trim().to_string();
        if name.is_empty()
            || name.chars().count() > 32
            || out.iter().any(|o| o.to_lowercase() == name.to_lowercase())
        {
            continue;
        }
        out.push(name);
        if out.len() >= MAX_MAINTENANCE_ALLOW {
            break;
        }
    }
    out
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub fn load_maintenance(conn: &Connection) -> Value {
    let base = json!({"enabled": false, "message": DEFAULT_MAINTENANCE_MESSAGE, "allowlist": [], "updatedAt": 0});
    let Some(raw) = setting(conn, MAINTENANCE_KEY) else {
        return base;
    };
    let msg = raw
        .get("message")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_MAINTENANCE_MESSAGE);
    json!({
        "enabled": raw.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false),
        "message": truncate(msg, 300),
        "allowlist": normalize_allowlist(raw.get("allowlist")),
        "updatedAt": raw.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0),
    })
}

/// `save_maintenance` (accepts `allowlist` or the admin panel's `allowList`).
pub fn save_maintenance(conn: &Connection, payload: &Value) -> Result<Value, String> {
    let msg = payload
        .get("message")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_MAINTENANCE_MESSAGE);
    let cfg = json!({
        "enabled": payload.get("enabled").map(|v| v.as_bool().unwrap_or(v.as_i64().unwrap_or(0) != 0)).unwrap_or(false),
        "message": truncate(msg, 300),
        "allowlist": normalize_allowlist(payload.get("allowlist").or_else(|| payload.get("allowList"))),
        "updatedAt": now_s() * 1000,
    });
    put(conn, MAINTENANCE_KEY, &cfg)?;
    Ok(cfg)
}

pub fn maintenance_allows(cfg: &Value, username: &str) -> bool {
    if !cfg["enabled"].as_bool().unwrap_or(false) {
        return true;
    }
    let key = username.trim().to_lowercase();
    !key.is_empty()
        && cfg["allowlist"].as_array().map_or(false, |a| {
            a.iter()
                .any(|v| v.as_str().map(|s| s.to_lowercase()) == Some(key.clone()))
        })
}

/// `maintenance_block`: `None` when the user may log in.
pub fn maintenance_block(conn: &Connection, username: &str) -> Option<Value> {
    let cfg = load_maintenance(conn);
    if maintenance_allows(&cfg, username) {
        return None;
    }
    Some(
        json!({"admitted": false, "queued": false, "maintenance": true, "message": cfg["message"]}),
    )
}

/// `kick_non_allowed`.
pub fn kick_non_allowed(conn: &Connection) -> Vec<String> {
    let cfg = load_maintenance(conn);
    let mut kicked = Vec::new();
    for e in runtime::online_list() {
        if !maintenance_allows(&cfg, &e.username) {
            runtime::kick_user(
                &e.username,
                cfg["message"]
                    .as_str()
                    .unwrap_or(DEFAULT_MAINTENANCE_MESSAGE),
            );
            kicked.push(e.username);
        }
    }
    let mut q = queue().lock().expect("queue");
    q.retain(|e| maintenance_allows(&cfg, &e.username));
    kicked
}

// ------------------------------------------------------------------ online limit

pub fn load_online_limit(conn: &Connection) -> Value {
    let base = json!({"maxOnline": 0, "queueEnabled": true, "admitGraceSec": DEFAULT_ADMIT_GRACE_SEC, "updatedAt": 0});
    let Some(raw) = setting(conn, LIMIT_KEY) else {
        return base;
    };
    json!({
        "maxOnline": raw.get("maxOnline").and_then(|v| v.as_i64()).unwrap_or(0).clamp(0, 100000),
        "queueEnabled": raw.get("queueEnabled").and_then(|v| v.as_bool()).unwrap_or(true),
        "admitGraceSec": raw.get("admitGraceSec").and_then(|v| v.as_i64()).unwrap_or(DEFAULT_ADMIT_GRACE_SEC).clamp(10, 120),
        "updatedAt": raw.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0),
    })
}

pub fn save_online_limit(conn: &Connection, payload: &Value) -> Result<Value, String> {
    let cfg = json!({
        "maxOnline": payload.get("maxOnline").and_then(|v| v.as_i64()).unwrap_or(0).clamp(0, 100000),
        "queueEnabled": payload.get("queueEnabled").and_then(|v| v.as_bool()).unwrap_or(true),
        "admitGraceSec": payload.get("admitGraceSec").and_then(|v| v.as_i64()).unwrap_or(DEFAULT_ADMIT_GRACE_SEC).clamp(10, 120),
        "updatedAt": now_s() * 1000,
    });
    put(conn, LIMIT_KEY, &cfg)?;
    let mut q = queue().lock().expect("queue");
    promote(&mut q, &cfg);
    Ok(cfg)
}

// ------------------------------------------------------------------ FIFO queue

#[derive(Clone, Debug)]
struct QueueEntry {
    username: String,
    token: String,
    ip: String,
    enqueued_at: Instant,
    enqueued_wall: i64,
    last_poll_at: Instant,
    admitted_at: Option<Instant>,
}

fn queue() -> &'static Mutex<Vec<QueueEntry>> {
    static CELL: OnceLock<Mutex<Vec<QueueEntry>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(Vec::new()))
}

fn active_usernames() -> Vec<String> {
    let mut v: Vec<String> = runtime::online_list()
        .into_iter()
        .map(|e| e.username)
        .collect();
    v.sort();
    v.dedup();
    v
}

fn promote(q: &mut [QueueEntry], cfg: &Value) {
    let max_online = cfg["maxOnline"].as_i64().unwrap_or(0);
    let now = Instant::now();
    if max_online <= 0 {
        for e in q.iter_mut() {
            e.admitted_at.get_or_insert(now);
        }
        return;
    }
    let admitted = q.iter().filter(|e| e.admitted_at.is_some()).count() as i64;
    let mut available = max_online - active_usernames().len() as i64 - admitted;
    for e in q.iter_mut() {
        if available <= 0 {
            break;
        }
        if e.admitted_at.is_none() {
            e.admitted_at = Some(now);
            available -= 1;
        }
    }
}

fn prune_and_promote(q: &mut Vec<QueueEntry>, cfg: &Value) {
    let active = active_usernames();
    let grace = cfg["admitGraceSec"]
        .as_i64()
        .unwrap_or(DEFAULT_ADMIT_GRACE_SEC) as f64;
    q.retain(|e| {
        if active.contains(&e.username) {
            return false;
        }
        match e.admitted_at {
            Some(t) => t.elapsed().as_secs_f64() <= grace,
            None => e.last_poll_at.elapsed().as_secs_f64() <= QUEUE_STALE_SEC,
        }
    });
    promote(q, cfg);
}

fn position(q: &[QueueEntry], username: &str) -> (usize, usize) {
    let waiting: Vec<&QueueEntry> = q.iter().filter(|e| e.admitted_at.is_none()).collect();
    let pos = waiting
        .iter()
        .position(|e| e.username == username)
        .map(|p| p + 1)
        .unwrap_or(0);
    (pos, waiting.len())
}

fn admitted(online: usize, max_online: i64) -> Value {
    json!({"admitted": true, "queued": false, "onlineCount": online, "maxOnline": max_online})
}

/// `check_admission`.
pub fn check_admission(
    conn: &Connection,
    username: &str,
    ip: &str,
    enqueue_if_full: bool,
) -> Value {
    if let Some(b) = maintenance_block(conn, username) {
        queue()
            .lock()
            .expect("queue")
            .retain(|e| e.username != username);
        return b;
    }
    let cfg = load_online_limit(conn);
    let max_online = cfg["maxOnline"].as_i64().unwrap_or(0);
    let mut q = queue().lock().expect("queue");
    prune_and_promote(&mut q, &cfg);
    let active = active_usernames();
    let online = active.len();
    if max_online <= 0 || active.iter().any(|u| u == username) {
        q.retain(|e| e.username != username);
        return admitted(online, max_online);
    }
    if let Some(e) = q.iter_mut().find(|e| e.username == username) {
        if e.admitted_at.is_some() {
            e.last_poll_at = Instant::now();
            return admitted(online, max_online);
        }
    }
    let admitted_cnt = q.iter().filter(|e| e.admitted_at.is_some()).count();
    let waiting_cnt = q.len() - admitted_cnt;
    if (online + admitted_cnt) < max_online as usize && waiting_cnt == 0 {
        return admitted(online, max_online);
    }
    if !cfg["queueEnabled"].as_bool().unwrap_or(true) || !enqueue_if_full {
        return json!({
            "admitted": false, "queued": false, "onlineCount": online, "maxOnline": max_online,
            "message": format!("Máy chủ đã đạt giới hạn trực tuyến ({}/{}). Vui lòng thử lại sau!", online, max_online),
        });
    }
    let now = Instant::now();
    let token = match q.iter_mut().find(|e| e.username == username) {
        Some(e) => {
            e.last_poll_at = now;
            if !ip.is_empty() {
                e.ip = ip.to_string();
            }
            e.token.clone()
        }
        None => {
            let token = format!("{:032x}", rand::random::<u128>());
            q.push(QueueEntry {
                username: username.to_string(),
                token: token.clone(),
                ip: ip.to_string(),
                enqueued_at: now,
                enqueued_wall: now_s(),
                last_poll_at: now,
                admitted_at: None,
            });
            token
        }
    };
    promote(&mut q, &cfg);
    if q.iter()
        .any(|e| e.username == username && e.admitted_at.is_some())
    {
        return admitted(online, max_online);
    }
    let (pos, total) = position(&q, username);
    json!({
        "admitted": false, "queued": true, "queueToken": token, "position": pos, "queueLength": total,
        "onlineCount": online, "maxOnline": max_online, "estimatedWaitSec": (pos as i64 * 15).max(5),
        "message": format!("Máy chủ đang đầy ({}/{}). Bạn đang xếp hàng vị trí #{}/{}…", online, max_online, pos, total),
    })
}

/// `poll_queue` (`/api/login-queue/status`).
pub fn poll_queue(conn: &Connection, username: &str, token: &str, ip: &str) -> Value {
    if let Some(b) = maintenance_block(conn, username) {
        queue()
            .lock()
            .expect("queue")
            .retain(|e| e.username != username);
        let mut o = json!({"success": true});
        o.as_object_mut()
            .unwrap()
            .extend(b.as_object().cloned().unwrap_or_default());
        return o;
    }
    let cfg = load_online_limit(conn);
    let max_online = cfg["maxOnline"].as_i64().unwrap_or(0);
    let recheck = {
        let mut q = queue().lock().expect("queue");
        prune_and_promote(&mut q, &cfg);
        let active = active_usernames();
        let online = active.len();
        if max_online <= 0 || active.iter().any(|u| u == username) {
            q.retain(|e| e.username != username);
            return json!({"success": true, "admitted": true, "onlineCount": online, "maxOnline": max_online});
        }
        match q.iter_mut().find(|e| e.username == username) {
            Some(e) if token.is_empty() || e.token == token => {
                e.last_poll_at = Instant::now();
                let t = e.token.clone();
                promote(&mut q, &cfg);
                if q.iter()
                    .any(|e| e.username == username && e.admitted_at.is_some())
                {
                    return json!({"success": true, "admitted": true, "onlineCount": online, "maxOnline": max_online});
                }
                let (pos, total) = position(&q, username);
                return json!({
                    "success": true, "admitted": false, "queued": true, "queueToken": t, "position": pos,
                    "queueLength": total, "onlineCount": online, "maxOnline": max_online,
                    "estimatedWaitSec": (pos as i64 * 15).max(5),
                    "message": format!("Máy chủ đang đầy ({}/{}). Vị trí hàng chờ: #{}/{}…", online, max_online, pos, total),
                });
            }
            _ => true,
        }
    };
    if recheck {
        let res = check_admission(conn, username, ip, true);
        let mut o = json!({"success": true});
        o.as_object_mut()
            .unwrap()
            .extend(res.as_object().cloned().unwrap_or_default());
        return o;
    }
    json!({"success": true})
}

pub fn leave_queue(conn: &Connection, username: &str, token: &str) -> bool {
    let cfg = load_online_limit(conn);
    let mut q = queue().lock().expect("queue");
    let Some(i) = q.iter().position(|e| e.username == username) else {
        return false;
    };
    if !token.is_empty() && q[i].token != token {
        return false;
    }
    q.remove(i);
    promote(&mut q, &cfg);
    true
}

/// `kick_user`: close live gate connections and delete web sessions.
pub fn kick_user(conn: &Connection, username: &str) -> Value {
    let n = runtime::online_list()
        .iter()
        .filter(|e| e.username.eq_ignore_ascii_case(username))
        .count();
    runtime::kick_user(username, "Bạn đã bị quản trị viên ngắt kết nối.");
    queue()
        .lock()
        .expect("queue")
        .retain(|e| e.username != username);
    let _ = conn.execute("DELETE FROM sessions WHERE username=?1", params![username]);
    json!({"kickedConnections": n})
}

// ------------------------------------------------------------------ presence log

fn ensure_presence(conn: &Connection) {
    let _ = conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS player_presence_log (username TEXT PRIMARY KEY,last_ip TEXT NOT NULL DEFAULT '',\
         last_login_at INTEGER NOT NULL DEFAULT 0,last_logout_at INTEGER NOT NULL DEFAULT 0,\
         total_online_sec INTEGER NOT NULL DEFAULT 0,login_count INTEGER NOT NULL DEFAULT 0,ip_history TEXT NOT NULL DEFAULT '[]')",
    );
}

/// `record_login`.
pub fn record_login(conn: &Connection, username: &str, ip: &str) {
    if username.is_empty() {
        return;
    }
    ensure_presence(conn);
    let now = now_s();
    let ip: String = if ip.trim().is_empty() {
        "unknown".into()
    } else {
        truncate(ip.trim(), 64)
    };
    let row: Option<String> = conn
        .query_row(
            "SELECT ip_history FROM player_presence_log WHERE username=?1",
            params![username],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    match row {
        Some(h) => {
            let mut hist: Vec<Value> = serde_json::from_str(&h).unwrap_or_default();
            let first_ip = hist
                .first()
                .and_then(|e| e.get("ip"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let first_at = hist
                .first()
                .and_then(|e| e.get("at"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            if hist.is_empty() || first_ip.as_deref() != Some(ip.as_str()) || now - first_at >= 60 {
                hist.insert(0, json!({"ip": ip, "at": now}));
                hist.truncate(MAX_IP_HISTORY);
            }
            let _ = conn.execute(
                "UPDATE player_presence_log SET last_ip=?1, last_login_at=?2, login_count=login_count+1, ip_history=?3 WHERE username=?4",
                params![ip, now, Value::from(hist).to_string(), username],
            );
        }
        None => {
            let _ = conn.execute(
                "INSERT INTO player_presence_log(username,last_ip,last_login_at,last_logout_at,total_online_sec,login_count,ip_history) VALUES (?1,?2,?3,0,0,1,?4)",
                params![username, ip, now, json!([{"ip": ip, "at": now}]).to_string()],
            );
        }
    }
}

fn since_map() -> &'static Mutex<HashMap<String, Instant>> {
    static CELL: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `online_connect` bookkeeping (the connection itself lives in `runtime`).
pub fn online_connect(conn: &Connection, username: &str, ip: &str) {
    queue()
        .lock()
        .expect("queue")
        .retain(|e| e.username != username);
    since_map()
        .lock()
        .expect("since")
        .entry(username.to_string())
        .or_insert_with(Instant::now);
    if !ip.is_empty() && ip != "unknown" {
        ensure_presence(conn);
        let ip = truncate(ip, 64);
        let n = conn
            .execute(
                "UPDATE player_presence_log SET last_ip=?1 WHERE username=?2",
                params![ip, username],
            )
            .unwrap_or(0);
        if n == 0 {
            let now = now_s();
            let _ = conn.execute(
                "INSERT INTO player_presence_log(username,last_ip,last_login_at,last_logout_at,total_online_sec,login_count,ip_history) VALUES (?1,?2,?3,0,0,1,?4)",
                params![username, ip, now, json!([{"ip": ip, "at": now}]).to_string()],
            );
        }
    }
}

/// `online_disconnect`: accumulate online duration when the user's last connection closes.
pub fn online_disconnect(conn: &Connection, username: &str) {
    if runtime::is_online(username) {
        return;
    }
    let Some(started) = since_map().lock().expect("since").remove(username) else {
        return;
    };
    let elapsed = started.elapsed().as_secs() as i64;
    let now = now_s();
    ensure_presence(conn);
    let n = conn
        .execute(
            "UPDATE player_presence_log SET last_logout_at=?1, total_online_sec=total_online_sec+?2 WHERE username=?3",
            params![now, elapsed, username],
        )
        .unwrap_or(0);
    if n == 0 {
        let _ = conn.execute(
            "INSERT INTO player_presence_log(username,last_ip,last_login_at,last_logout_at,total_online_sec,login_count,ip_history) VALUES (?1,'',?2,?3,?4,1,'[]')",
            params![username, now - elapsed, now, elapsed],
        );
    }
    let cfg = load_online_limit(conn);
    let mut q = queue().lock().expect("queue");
    promote(&mut q, &cfg);
}

/// `presence_snapshot` (admin "Online & Hàng Chờ").
pub fn presence_snapshot(conn: &Connection) -> Value {
    ensure_presence(conn);
    let cfg = load_online_limit(conn);
    let mut active = serde_json::Map::new();
    {
        let since = since_map().lock().expect("since");
        for e in runtime::online_list() {
            let secs = since
                .get(&e.username)
                .map(|t| t.elapsed().as_secs())
                .unwrap_or(0);
            let entry = active.entry(e.username.clone()).or_insert_with(|| json!({"online": true, "ip": e.ip, "connectedAt": e.since_ms / 1000, "currentSessionSec": secs, "connections": 0}));
            entry["connections"] = json!(entry["connections"].as_i64().unwrap_or(0) + 1);
        }
    }
    let mut queue_list = Vec::new();
    {
        let mut q = queue().lock().expect("queue");
        prune_and_promote(&mut q, &cfg);
        let mut pos = 0;
        for e in q.iter() {
            let adm = e.admitted_at.is_some();
            if !adm {
                pos += 1;
            }
            queue_list.push(json!({"username": e.username, "ip": e.ip, "position": if adm { 0 } else { pos }, "admitted": adm,
                "waitSec": e.enqueued_at.elapsed().as_secs(), "enqueuedAt": e.enqueued_wall}));
        }
    }
    let mut stats = serde_json::Map::new();
    if let Ok(mut stmt) = conn.prepare("SELECT username,last_ip,last_login_at,last_logout_at,total_online_sec,login_count,ip_history FROM player_presence_log") {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<i64>>(4)?, r.get::<_, Option<i64>>(5)?, r.get::<_, Option<String>>(6)?))
        }) {
            for (u, ip, li, lo, tot, cnt, hist) in rows.flatten() {
                let live = active.get(&u);
                let live_sec = live.and_then(|l| l["currentSessionSec"].as_i64()).unwrap_or(0);
                let hist: Value = hist.and_then(|h| serde_json::from_str(&h).ok()).filter(|v: &Value| v.is_array()).unwrap_or(json!([]));
                stats.insert(u.clone(), json!({
                    "online": live.is_some(),
                    "lastIp": live.and_then(|l| l["ip"].as_str()).filter(|s| !s.is_empty()).map(|s| s.to_string()).unwrap_or_else(|| ip.unwrap_or_default()),
                    "lastLoginAt": li.unwrap_or(0), "lastLogoutAt": lo.unwrap_or(0), "currentSessionSec": live_sec,
                    "totalOnlineSec": tot.unwrap_or(0) + live_sec, "loginCount": cnt.unwrap_or(0), "ipHistory": hist,
                }));
            }
        }
    }
    for (u, live) in active.iter() {
        if !stats.contains_key(u) {
            stats.insert(u.clone(), json!({
                "online": true, "lastIp": live["ip"], "lastLoginAt": live["connectedAt"], "lastLogoutAt": 0,
                "currentSessionSec": live["currentSessionSec"], "totalOnlineSec": live["currentSessionSec"], "loginCount": 1,
                "ipHistory": [{"ip": live["ip"], "at": live["connectedAt"]}],
            }));
        }
    }
    json!({
        "onlineCount": active.len(), "maxOnline": cfg["maxOnline"], "queueEnabled": cfg["queueEnabled"],
        "admitGraceSec": cfg["admitGraceSec"], "queueLength": queue_list.iter().filter(|q| !q["admitted"].as_bool().unwrap_or(false)).count(),
        "queue": queue_list, "activeUsers": active, "statsByUser": stats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maintenance_uses_python_key_and_allowlist() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute(
            "CREATE TABLE settings (name TEXT PRIMARY KEY,value TEXT NOT NULL)",
            [],
        )
        .unwrap();
        assert!(maintenance_block(&conn, "x").is_none());
        save_maintenance(
            &conn,
            &json!({"enabled": true, "message": "", "allowList": "Admin, tester\nadmin"}),
        )
        .unwrap();
        let cfg = load_maintenance(&conn);
        assert_eq!(cfg["allowlist"], json!(["Admin", "tester"]));
        assert_eq!(cfg["message"], DEFAULT_MAINTENANCE_MESSAGE);
        assert!(maintenance_block(&conn, "admin").is_none());
        assert_eq!(
            maintenance_block(&conn, "other").unwrap()["maintenance"],
            true
        );
        let raw: String = conn
            .query_row(
                "SELECT value FROM settings WHERE name='fvn_maintenance'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(raw.contains("allowlist"));
    }

    #[test]
    fn queue_admits_when_unlimited_and_queues_when_full() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute(
            "CREATE TABLE settings (name TEXT PRIMARY KEY,value TEXT NOT NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "CREATE TABLE sessions (token TEXT, username TEXT, cookie TEXT, exp REAL)",
            [],
        )
        .unwrap();
        assert_eq!(
            check_admission(&conn, "q_a", "1.1.1.1", true)["admitted"],
            true
        );
        let rx = runtime::register_online(990001, "q_online", "1.1.1.1");
        save_online_limit(&conn, &json!({"maxOnline": 1})).unwrap();
        let r = check_admission(&conn, "q_b", "1.1.1.2", true);
        assert_eq!(r["queued"], true);
        assert_eq!(r["position"], 1);
        assert!(leave_queue(&conn, "q_b", r["queueToken"].as_str().unwrap()));
        runtime::unregister_online(990001, &rx);
        save_online_limit(&conn, &json!({"maxOnline": 0})).unwrap();
    }
}
