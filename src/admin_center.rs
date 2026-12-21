//! Port of `d:\BANGBANG\server\admin_center.py` (+ `tank_balance.py`, `music_playlist.py`, `lobby_themes.py` admin routes).
//!
//! Provides session-authenticated Admin Center API (`/api/admin-center/*` & `/api/theme-admin/*`)
//! using PBKDF2-HMAC-SHA256 (`admin_center_auth` in SQLite `settings`), sliding 24h sessions,
//! login rate-limiting, and full parity with the Python Admin Control Center.

use crate::characters;
use crate::chat::ChatStore;
use crate::db::{self, DbStore};
use crate::fixtures::GameCatalog;
use crate::mail;
use crate::player_ops;
use crate::py_storage;
use crate::shop::ShopCatalog;
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const ADMIN_COOKIE_NAME: &str = "bb_admin_session";
const ADMIN_AUTH_SETTING: &str = "admin_center_auth";
const ADMIN_EVENTS_SETTING: &str = "admin_events_config";
const ADMIN_GIFTCODES_SETTING: &str = "admin_giftcodes_v1";
const ADMIN_SHOP_OVERRIDE_SETTING: &str = "admin_shop_catalog_override";
const ADMIN_MUSIC_SETTING: &str = "music_playlist_json";
const ADMIN_THEME_SETTING: &str = "lobby_theme_config";

const ADMIN_SESSION_TTL_SEC: i64 = 24 * 3600;
const ADMIN_PBKDF2_ITERS: u32 = 200_000;
const LOGIN_WINDOW_SEC: i64 = 300;
const LOGIN_MAX_FAILS: usize = 8;

pub const ALL_EVENT_IDS: &[(&str, &str, &str)] = &[
    ("christmas", "Sự Kiện Giáng Sinh · Đổi Quà", "top"),
    ("growth", "Quà Trưởng Thành", "top"),
    (
        "daily",
        "Quà Mỗi Ngày (Giáng Sinh / Tri Ân / Điểm Danh)",
        "top",
    ),
    ("newbie", "Quà Tân Thủ", "top"),
    ("destroyer", "Kẻ Hủy Diệt (Boss Thế Giới)", "top"),
    ("accum", "Nạp Tích Lũy", "top"),
    ("card", "Phúc Lợi Thẻ Tháng", "top"),
    ("first", "Quà Nạp Lần Đầu", "top"),
    ("quest", "Nhiệm Vụ (Cột trái)", "left"),
    ("vip", "VIP (Cột trái)", "left"),
    ("daily_act", "H.Đ Ngày (Cột trái)", "left"),
    ("wheel", "Vòng Quay Bí Ẩn (Cột trái)", "left"),
    ("exchange", "Đổi / Gift Code (Cột phải)", "right"),
    ("prize", "Vui Đổi Thưởng (Cột phải)", "right"),
    ("training", "Sổ Tay Huấn Luyện (Cột phải)", "right"),
];

#[derive(Debug, Clone)]
pub struct AdminResponse {
    pub status_line: &'static str,
    pub body: Value,
    pub set_cookie: Option<String>,
}

impl AdminResponse {
    fn ok(body: Value) -> Self {
        Self {
            status_line: "200 OK",
            body,
            set_cookie: None,
        }
    }
    fn status(status_line: &'static str, body: Value) -> Self {
        Self {
            status_line,
            body,
            set_cookie: None,
        }
    }
    fn with_cookie(mut self, cookie: String) -> Self {
        self.set_cookie = Some(cookie);
        self
    }
}

#[derive(Debug, Clone)]
struct AdminSession {
    username: String,
    expires: i64,
}

#[derive(Default)]
struct AdminRuntimeState {
    sessions: HashMap<String, AdminSession>,
    login_fails: HashMap<String, Vec<i64>>,
    current_announcement: Option<Value>,
    announcement_history: Vec<Value>,
    mail_seq: u64,
}

fn state() -> &'static Mutex<AdminRuntimeState> {
    static S: OnceLock<Mutex<AdminRuntimeState>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(AdminRuntimeState::default()))
}

fn start_instant() -> &'static Instant {
    static T: OnceLock<Instant> = OnceLock::new();
    T.get_or_init(Instant::now)
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{:02x}", b);
    }
    s
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let hi = (bytes[i] as char).to_digit(16)?;
        let lo = (bytes[i + 1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

fn random_hex(n_bytes: usize) -> String {
    let mut buf = vec![0u8; n_bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    hex_encode(&buf)
}

fn eq_ct(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// ── PBKDF2-HMAC-SHA256 (exact parity with Python hashlib.pbkdf2_hmac("sha256", ...)) ──

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let digest = Sha256::digest(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let out = outer.finalize();
    let mut res = [0u8; 32];
    res.copy_from_slice(&out);
    res
}

/// Exact PBKDF2-HMAC-SHA256 with dkLen = 32 (matching `hashlib.pbkdf2_hmac("sha256", pw, salt, iters).hex()`).
pub fn pbkdf2_hmac_sha256_hex(password: &str, salt_hex: &str, iterations: u32) -> Option<String> {
    let salt = hex_decode(salt_hex)?;
    let pw = password.as_bytes();
    let mut salt_block = Vec::with_capacity(salt.len() + 4);
    salt_block.extend_from_slice(&salt);
    salt_block.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(pw, &salt_block);
    let mut out = u;
    for _ in 1..iterations.max(1) {
        u = hmac_sha256(pw, &u);
        for i in 0..32 {
            out[i] ^= u[i];
        }
    }
    Some(hex_encode(&out))
}

fn verify_admin_password(password: &str, record: &Value) -> bool {
    let salt = record.get("salt").and_then(|v| v.as_str()).unwrap_or("");
    let expected = record.get("hash").and_then(|v| v.as_str()).unwrap_or("");
    let iters = record
        .get("iterations")
        .and_then(|v| v.as_u64())
        .unwrap_or(ADMIN_PBKDF2_ITERS as u64) as u32;
    if salt.is_empty() || expected.is_empty() {
        return false;
    }
    match pbkdf2_hmac_sha256_hex(password, salt, iters) {
        Some(actual) => eq_ct(actual.as_bytes(), expected.as_bytes()),
        None => false,
    }
}

fn load_admin_auth(db: Option<&DbStore>) -> Value {
    if let Some(store) = db {
        if let Ok(Some(raw)) = store.get_setting(ADMIN_AUTH_SETTING) {
            if let Ok(rec) = serde_json::from_str::<Value>(&raw) {
                if rec
                    .get("username")
                    .and_then(|v| v.as_str())
                    .map_or(false, |s| !s.is_empty())
                    && rec
                        .get("salt")
                        .and_then(|v| v.as_str())
                        .map_or(false, |s| !s.is_empty())
                    && rec
                        .get("hash")
                        .and_then(|v| v.as_str())
                        .map_or(false, |s| !s.is_empty())
                {
                    return rec;
                }
            }
        }
    }
    let env_user = std::env::var("BB_ADMIN_USER").unwrap_or_default();
    let env_pass = std::env::var("BB_ADMIN_PASS")
        .or_else(|_| std::env::var("BANGBANG_ADMIN_PASS"))
        .unwrap_or_default();
    let username = if env_user.trim().is_empty() {
        "admin".to_string()
    } else {
        env_user.trim().to_string()
    };
    let is_default = env_pass.is_empty();
    let password = if env_pass.is_empty() {
        "admin123".to_string()
    } else {
        env_pass
    };
    let salt = random_hex(16);
    let hash = pbkdf2_hmac_sha256_hex(&password, &salt, ADMIN_PBKDF2_ITERS).unwrap_or_default();
    let rec = json!({
        "username": username,
        "salt": salt,
        "hash": hash,
        "iterations": ADMIN_PBKDF2_ITERS,
        "isDefault": is_default,
        "updatedAt": now_secs(),
    });
    if let Some(store) = db {
        let _ = store.set_setting(ADMIN_AUTH_SETTING, &rec.to_string());
    }
    rec
}

fn current_admin_session(cookie_tok: Option<&str>) -> Option<AdminSession> {
    let tok = cookie_tok?.trim();
    if tok.is_empty() {
        return None;
    }
    let now = now_secs();
    let mut st = state().lock().expect("admin state lock");
    let sess = st.sessions.get_mut(tok)?;
    if sess.expires <= now {
        st.sessions.remove(tok);
        return None;
    }
    sess.expires = now + ADMIN_SESSION_TTL_SEC;
    Some(sess.clone())
}

fn create_admin_session(username: &str) -> (String, AdminSession) {
    let now = now_secs();
    let tok = random_hex(32);
    let sess = AdminSession {
        username: username.to_string(),
        expires: now + ADMIN_SESSION_TTL_SEC,
    };
    let mut st = state().lock().expect("admin state lock");
    st.sessions.retain(|_, v| v.expires > now);
    st.sessions.insert(tok.clone(), sess.clone());
    (tok, sess)
}

fn local_only_enabled() -> bool {
    matches!(
        std::env::var("BB_ADMIN_LOCAL_ONLY")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn is_loopback_ip(ip: &str) -> bool {
    ip.trim()
        .parse::<std::net::IpAddr>()
        .map(|a| a.is_loopback())
        .unwrap_or(false)
}

fn check_login_rate_limit(ip: &str) -> i64 {
    let now = now_secs();
    let cutoff = now - LOGIN_WINDOW_SEC;
    let mut st = state().lock().expect("admin state lock");
    let entry = st.login_fails.entry(ip.to_string()).or_default();
    entry.retain(|&t| t > cutoff);
    if entry.len() >= LOGIN_MAX_FAILS {
        let oldest = entry[0];
        return (oldest + LOGIN_WINDOW_SEC - now).max(1);
    }
    0
}

fn record_login_failure(ip: &str) {
    let now = now_secs();
    let cutoff = now - LOGIN_WINDOW_SEC;
    let mut st = state().lock().expect("admin state lock");
    let entry = st.login_fails.entry(ip.to_string()).or_default();
    entry.retain(|&t| t > cutoff);
    entry.push(now);
}

fn clear_login_failures(ip: &str) {
    let mut st = state().lock().expect("admin state lock");
    st.login_fails.remove(ip);
}

pub fn is_valid_admin_cookie(cookie_tok: Option<&str>) -> bool {
    current_admin_session(cookie_tok).is_some()
}

// ── Events & Giftcodes helpers ──

pub fn default_events_config() -> Value {
    let mut enabled = Map::new();
    for (eid, _, _) in ALL_EVENT_IDS {
        enabled.insert((*eid).to_string(), Value::Bool(true));
    }
    json!({
        "enabledEvents": enabled,
        "chatWelcome": "[Hệ thống] Chào mừng đến với sảnh đảo Bang Bang 43!",
        "chatWarning": "CẢNH BÁO : LINK WEB NHẬN TANK, XU VÀ CODE TRONG KÊNH CHAT LÀ LỪA ĐẢO, VÀO LÀ MẤT TÀI KHOẢN",
        "bannerEnabled": false,
        "bannerText": "",
        "allowRegister": true,
        "updatedAt": now_ms(),
    })
}

pub fn load_events_config(db: Option<&DbStore>) -> Value {
    let mut cfg = default_events_config();
    let raw = db.and_then(|s| {
        s.get_setting(ADMIN_EVENTS_SETTING)
            .ok()
            .flatten()
            .or_else(|| s.get_setting("lobby_events_config").ok().flatten())
    });
    if let Some(txt) = raw {
        if let Ok(parsed) = serde_json::from_str::<Value>(&txt) {
            if let Some(ev) = parsed.get("enabledEvents").and_then(|v| v.as_object()) {
                if let Some(dst) = cfg.get_mut("enabledEvents").and_then(|v| v.as_object_mut()) {
                    for (eid, _, _) in ALL_EVENT_IDS {
                        if let Some(b) = ev.get(*eid).and_then(|v| v.as_bool()) {
                            dst.insert((*eid).to_string(), Value::Bool(b));
                        }
                    }
                }
            }
            for k in ["chatWelcome", "chatWarning", "bannerText"] {
                if let Some(s) = parsed.get(k).and_then(|v| v.as_str()) {
                    cfg[k] = Value::String(s.chars().take(300).collect());
                }
            }
            if let Some(b) = parsed.get("bannerEnabled").and_then(|v| v.as_bool()) {
                cfg["bannerEnabled"] = Value::Bool(b);
            }
            if let Some(b) = parsed.get("allowRegister").and_then(|v| v.as_bool()) {
                cfg["allowRegister"] = Value::Bool(b);
            }
            if let Some(ts) = parsed.get("updatedAt").and_then(|v| v.as_i64()) {
                cfg["updatedAt"] = json!(ts);
            }
        }
    }
    cfg
}

fn save_events_config(db: &DbStore, mut cfg: Value) -> Result<Value, String> {
    cfg["updatedAt"] = json!(now_ms());
    let s = cfg.to_string();
    db.set_setting(ADMIN_EVENTS_SETTING, &s)?;
    let _ = db.set_setting("lobby_events_config", &s);
    Ok(cfg)
}

fn default_giftcodes() -> Value {
    json!({
        "codes": {
            "BANGBANG43": {
                "code": "BANGBANG43",
                "description": "Quà tân thủ chào mừng Bang Bang 43",
                "enabled": true,
                "maxUses": 0,
                "expiresAt": "",
                "rewards": [
                    {"kind": "currency", "id": "cash", "quantity": 5000},
                    {"kind": "currency", "id": "gift", "quantity": 2000},
                    {"kind": "currency", "id": "golden", "quantity": 100000},
                ],
                "redeemedBy": {},
                "createdAt": now_secs(),
            },
            "RUST2026": {
                "code": "RUST2026",
                "description": "Quà chào mừng Bang Bang Rust",
                "enabled": true,
                "maxUses": 0,
                "expiresAt": "",
                "rewards": [
                    {"kind": "currency", "id": "cash", "quantity": 1000},
                    {"kind": "currency", "id": "golden", "quantity": 5000},
                ],
                "redeemedBy": {},
                "createdAt": now_secs(),
            }
        }
    })
}

fn load_giftcodes(db: &DbStore) -> Value {
    if let Ok(Some(raw)) = db.get_setting(ADMIN_GIFTCODES_SETTING) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if v.get("codes").and_then(|c| c.as_object()).is_some() {
                return v;
            }
        }
    }
    let def = default_giftcodes();
    let _ = db.set_setting(ADMIN_GIFTCODES_SETTING, &def.to_string());
    def
}

fn save_giftcodes(db: &DbStore, data: &Value) -> Result<(), String> {
    db.set_setting(ADMIN_GIFTCODES_SETTING, &data.to_string())
}

fn valid_giftcode_format(code: &str) -> bool {
    (3..=32).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Parses `YYYY-MM-DD` to UTC midnight Unix timestamp (seconds).
pub fn parse_ymd_utc(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.trim().split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let y: i64 = parts[0].parse().ok()?;
    let m: i64 = parts[1].parse().ok()?;
    let d: i64 = parts[2].parse().ok()?;
    if !(1970..=2100).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Howard Hinnant's civil_from_days / days_from_civil algorithm
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = if y_adj >= 0 { y_adj } else { y_adj - 399 } / 400;
    let yoe = y_adj - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400)
}

/// Public `/api/giftcode` redemption delivering rewards into `offline_mail_v1` (parity with `handle_public_giftcode`).
pub fn redeem_public_giftcode(db: &DbStore, username: &str, raw_code: &str) -> AdminResponse {
    let code = raw_code.trim().to_ascii_uppercase();
    if !valid_giftcode_format(&code) {
        return AdminResponse::status(
            "400 Bad Request",
            json!({ "success": false, "message": "Mã Gift Code không hợp lệ." }),
        );
    }
    let mut data = load_giftcodes(db);
    let Some(entry) = data.get("codes").and_then(|c| c.get(&code)).cloned() else {
        return AdminResponse::status(
            "404 Not Found",
            json!({ "success": false, "message": format!("Mã '{}' không tồn tại hoặc đã bị tắt.", code) }),
        );
    };
    if !entry
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
    {
        return AdminResponse::status(
            "404 Not Found",
            json!({ "success": false, "message": format!("Mã '{}' không tồn tại hoặc đã bị tắt.", code) }),
        );
    }
    let exp = entry
        .get("expiresAt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if !exp.is_empty() {
        if let Some(exp_ts) = parse_ymd_utc(exp) {
            if now_secs() > exp_ts + 86399 {
                return AdminResponse::status(
                    "400 Bad Request",
                    json!({ "success": false, "message": format!("Mã '{}' đã hết hạn ({}).", code, exp) }),
                );
            }
        }
    }
    let redeemed_map = entry.get("redeemedBy").and_then(|v| v.as_object());
    if redeemed_map.map_or(false, |m| m.contains_key(username)) {
        return AdminResponse::status(
            "409 Conflict",
            json!({ "success": false, "message": format!("Tài khoản của bạn đã sử dụng mã '{}' rồi.", code) }),
        );
    }
    let max_uses = entry.get("maxUses").and_then(|v| v.as_i64()).unwrap_or(0);
    if max_uses > 0 && redeemed_map.map_or(0, |m| m.len() as i64) >= max_uses {
        return AdminResponse::status(
            "409 Conflict",
            json!({ "success": false, "message": format!("Mã '{}' đã hết lượt sử dụng.", code) }),
        );
    }
    let batch_id = entry
        .get("batchId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let one_per_acct = entry
        .get("onePerAccountInBatch")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if one_per_acct && !batch_id.is_empty() {
        let already_in_batch = data
            .get("codes")
            .and_then(|v| v.as_object())
            .map_or(false, |all| {
                all.values().any(|other| {
                    other.get("batchId").and_then(|v| v.as_str()) == Some(batch_id)
                        && other
                            .get("redeemedBy")
                            .and_then(|v| v.as_object())
                            .map_or(false, |m| m.contains_key(username))
                })
            });
        if already_in_batch {
            return AdminResponse::status(
                "409 Conflict",
                json!({
                    "success": false,
                    "message": "Tài khoản của bạn đã nhận thưởng đợt sự kiện này rồi (mỗi tài khoản chỉ nhập được 1 mã).",
                }),
            );
        }
    }
    let rewards_val = entry.get("rewards").cloned().unwrap_or_else(|| json!([]));
    let rewards: Vec<mail::MailReward> = serde_json::from_value(rewards_val).unwrap_or_default();
    if rewards.is_empty() {
        return AdminResponse::status(
            "400 Bad Request",
            json!({ "success": false, "message": "Mã này chưa được cấu hình phần thưởng." }),
        );
    }
    if let Err(message) = mail::validate_tank_rewards(&rewards) {
        return AdminResponse::status(
            "400 Bad Request",
            json!({ "success": false, "message": message }),
        );
    }

    let char_info = db.with_conn(|c| {
        c.query_row(
            "SELECT c.profile_id, w.state FROM characters c JOIN worlds w ON w.profile_id=c.profile_id WHERE c.username=?1",
            params![username],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())
    });
    let Ok(Some((pid, state_raw))) = char_info else {
        return AdminResponse::status(
            "400 Bad Request",
            json!({ "success": false, "message": "Nhân vật chưa được khởi tạo trong game." }),
        );
    };
    let cname = serde_json::from_str::<Value>(&state_raw)
        .ok()
        .and_then(|v| v.get("name")?.as_str().map(|s| s.to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| username.to_string());
    let subject = format!("Quà Gift Code: {}", code);
    let body = entry
        .get("description")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("Bạn đã đổi thành công mã Gift Code {}!", code));

    let mail_id = format!("gc-{}-{}-{}", code, pid, now_secs());
    if let Err(e) = insert_offline_mail(db, &mail_id, pid as u64, &cname, &subject, &body, &rewards)
    {
        return AdminResponse::status(
            "400 Bad Request",
            json!({ "success": false, "message": format!("Không gửi được quà vào Hòm thư: {}", e) }),
        );
    }

    if let Some(obj) = data
        .get_mut("codes")
        .and_then(|c| c.get_mut(&code))
        .and_then(|e| e.as_object_mut())
    {
        let rb = obj.entry("redeemedBy").or_insert_with(|| json!({}));
        if let Some(rb_obj) = rb.as_object_mut() {
            rb_obj.insert(username.to_string(), json!(now_secs()));
        }
    }
    let _ = save_giftcodes(db, &data);
    AdminResponse::ok(json!({
        "success": true,
        "message": format!("Đổi mã '{}' thành công! Quà đã gửi vào Hòm thư (Cộng đồng → Hòm thư).", code)
    }))
}

fn insert_offline_mail(
    db: &DbStore,
    mail_id: &str,
    profile_id: u64,
    recipient: &str,
    subject: &str,
    body: &str,
    rewards: &[mail::MailReward],
) -> Result<(), String> {
    mail::validate_tank_rewards(rewards)?;
    mail::ensure_mail_schema(db)?;
    let canon_id = mail::canonicalize_mail_id(mail_id);
    let rewards_json = serde_json::to_string(rewards).map_err(|e| e.to_string())?;
    let now = now_secs();
    db.with_conn_mut(|c| {
        c.execute(
            "INSERT INTO offline_mail_v1(id, profile_id, recipient, subject, body, rewards, created_at, read_at, claimed_at, claim_receipt)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, NULL, NULL)",
            params![canon_id, profile_id as i64, recipient, subject, body, rewards_json, now],
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    })
}

fn next_mail_seq() -> u64 {
    let mut st = state().lock().expect("admin state lock");
    st.mail_seq = st.mail_seq.wrapping_add(1);
    st.mail_seq
}

// ── Shop catalog override helpers ──

pub fn load_shop_offers(db: Option<&DbStore>) -> (Vec<Value>, bool) {
    if let Some(raw) = db.and_then(|s| s.get_setting(ADMIN_SHOP_OVERRIDE_SETTING).ok().flatten()) {
        if let Ok(offers) = serde_json::from_str::<Vec<Value>>(&raw) {
            return (offers, true);
        }
    }
    let shop = ShopCatalog::shared();
    let offers = shop
        .offers
        .iter()
        .filter_map(|o| serde_json::to_value(o).ok())
        .collect();
    (offers, false)
}

fn save_shop_offers(db: &DbStore, offers: &[Value]) -> Result<(), String> {
    let raw = serde_json::to_string(offers).map_err(|e| e.to_string())?;
    let res = db.set_setting(ADMIN_SHOP_OVERRIDE_SETTING, &raw);
    if res.is_ok() {
        invalidate_shop_cache();
    }
    res
}

/// Cached Vietnamese display names for all game items (4,222+ garage items, 115 boxes/tank eggs,
/// 53 crystals, 65 cosmetics, shop offers, and curated Vietnamese overrides).
fn localized_item_names() -> &'static HashMap<u64, String> {
    static CELL: OnceLock<HashMap<u64, String>> = OnceLock::new();
    CELL.get_or_init(|| {
        let mut map: HashMap<u64, String> = HashMap::new();
        let www_root = crate::preview_proxy::www_root_from_env();
        let ov_root = crate::preview_proxy::web_override_root();

        // 1. m8_garage_catalog.json -> items (4,222 localized Vietnamese item & skin names)
        for p in [
            ov_root.join("html5").join("m8_garage_catalog.json"),
            www_root.join("html5").join("m8_garage_catalog.json"),
        ] {
            if let Ok(raw) = std::fs::read_to_string(&p) {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    if let Some(items) = v.get("items").and_then(|x| x.as_object()) {
                        for (k, iv) in items {
                            if let (Ok(id), Some(name)) = (
                                k.parse::<u64>(),
                                iv.get("name")
                                    .and_then(|n| n.as_str())
                                    .map(|s| s.trim())
                                    .filter(|s| !s.is_empty()),
                            ) {
                                map.insert(id, name.to_string());
                            }
                        }
                        break;
                    }
                }
            }
        }

        // 2. m8_crystal_catalog.json -> 53 localized crystal names
        for (id, meta) in &crate::crystals::CrystalCatalog::shared().items {
            if !meta.name.trim().is_empty() {
                map.insert(u64::from(*id), meta.name.clone());
            }
        }

        // 3. base_cosmetic_catalog -> 65 Thời trang & Trang trí names
        for c in base_cosmetic_catalog() {
            if let (Some(id), Some(name)) = (
                c.get("itemId").and_then(|v| v.as_u64()),
                c.get("name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty()),
            ) {
                map.insert(id, name.to_string());
            }
        }

        // 4. ShopCatalog -> offers & 115 boxes (93 Trứng Tank + 22 rương)
        let shop = ShopCatalog::shared();
        for o in &shop.offers {
            if o.grant_kind != "tank" && o.item_id > 0 && !o.name.trim().is_empty() {
                map.insert(o.item_id, o.name.trim().to_string());
            }
        }
        for (k, bval) in &shop.raw_boxes {
            if let (Ok(id), Some(name)) = (
                k.parse::<u64>(),
                bval.get("name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty()),
            ) {
                map.insert(id, name.to_string());
            }
        }

        // 5. Curated Vietnamese names for special tickets, pieces & materials
        for (id, name) in [
            (3000001u64, "Mảnh Sắt (NL LV.1)"),
            (3000002, "Mảnh Đồng (NL LV.2)"),
            (3000003, "Mảnh Thép (NL LV.3)"),
            (3000004, "Carbon (NL LV.4)"),
            (3000005, "Alumin (NL LV.5)"),
            (3000006, "Volfram (NL LV.6)"),
            (3000147, "Thủy Tinh Moonlight"),
            (3000148, "Thạch Anh Mặt Trời"),
            (3000151, "Phiếu Đổi Skin Tank"),
            (3000952, "Phiếu Đổi Skin Cao Cấp"),
            (8000006, "Vé Quét Phó Bản"),
            (8000024, "Mảnh Tinh Thể"),
            (2005018, "Trứng Trợ Thủ - Cao"),
            (2005022, "Trứng Thần Bí"),
            (2005023, "Trứng Bích Kỳ Lân"),
            (2005024, "Trứng Tử Kỳ Lân"),
            (2005025, "Trứng Hỏa Kỳ Lân"),
            (2009308, "Trứng Giao Long"),
            (2009310, "Trứng Madara"),
            (
                crate::gacha::MYSTERY_TANK_EGG_ID as u64,
                "Trứng Tank Ngẫu Nhiên",
            ),
            (2003171, "Vé Quay 777"),
            (5500012, "Vòng Sáng Pha Lê"),
            (5500013, "Vòng Sáng Thiên Dực"),
            (5500014, "Vòng Sáng Ngân Hà"),
        ] {
            map.insert(id, name.to_string());
        }
        map
    })
}

/// Resolves a human-readable Vietnamese display name for any item/tank/box/crystal/cosmetic ID.
pub fn resolve_item_name(db: Option<&DbStore>, item_id: u64) -> String {
    if item_id == 0 {
        return "Vật phẩm".to_string();
    }
    if let Some(store) = db {
        let (offers, _) = load_shop_offers(Some(store));
        if let Some(name) = offers
            .iter()
            .find(|o| {
                o.get("grantKind").and_then(|v| v.as_str()) != Some("tank")
                    && o.get("itemId").and_then(|v| v.as_u64()) == Some(item_id)
            })
            .and_then(|o| o.get("name").and_then(|v| v.as_str()))
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            return name.to_string();
        }
    }
    if let Some(name) = localized_item_names().get(&item_id) {
        return name.clone();
    }
    if let Some(t) = GameCatalog::shared().tanks.get(&(item_id as u32)) {
        if !t.name.trim().is_empty() {
            return t.name.clone();
        }
    }
    if let Some(store) = db {
        if let Ok(Some(n)) = store.with_conn(|c| {
            Ok(c.query_row(
                "SELECT COALESCE(NULLIF(szName,''), '') FROM client_ItemTemplate_table WHERE nItemId=?1 ORDER BY _ordinal DESC LIMIT 1",
                [item_id.to_string()],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .filter(|s| !s.trim().is_empty()))
        }) {
            return n;
        }
    }
    format!("Vật phẩm #{}", item_id)
}

pub const ADMIN_COSMETIC_SHOP_SETTING: &str = "admin_cosmetic_shop_v1";

fn base_cosmetic_catalog() -> &'static Vec<Value> {
    static CELL: OnceLock<Vec<Value>> = OnceLock::new();
    CELL.get_or_init(|| {
        let www_root = crate::preview_proxy::www_root_from_env();
        let candidates = [
            crate::preview_proxy::web_override_root()
                .join("html5")
                .join("m8_account_catalog.json"),
            www_root.join("html5").join("m8_account_catalog.json"),
        ];
        for p in candidates {
            if let Ok(raw) = std::fs::read_to_string(&p) {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    if let Some(arr) = v.get("cosmetics").and_then(|c| c.as_array()) {
                        if !arr.is_empty() {
                            return arr.clone();
                        }
                    }
                }
            }
        }
        crate::fixtures::load_json("m8_account_catalog.json")
            .and_then(|v| v.get("cosmetics").and_then(|c| c.as_array()).cloned())
            .unwrap_or_default()
    })
}

fn load_cosmetic_overrides(db: Option<&DbStore>) -> serde_json::Map<String, Value> {
    db.and_then(|store| {
        store
            .get_setting(ADMIN_COSMETIC_SHOP_SETTING)
            .ok()
            .flatten()
    })
    .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
    .and_then(|v| v.as_object().cloned())
    .unwrap_or_default()
}

fn save_cosmetic_overrides(
    store: &DbStore,
    overrides: &serde_json::Map<String, Value>,
) -> Result<(), String> {
    store
        .set_setting(
            ADMIN_COSMETIC_SHOP_SETTING,
            &Value::Object(overrides.clone()).to_string(),
        )
        .map_err(|e| e.to_string())
}

/// Returns `(all_non_deleted_cosmetics, has_overrides)` for Admin Center (Thời trang=4, Trang trí=7).
pub fn load_cosmetic_shop_items(db: Option<&DbStore>) -> (Vec<Value>, bool) {
    let overrides = load_cosmetic_overrides(db);
    let has_ov = !overrides.is_empty();
    let mut out = Vec::new();
    for base in base_cosmetic_catalog() {
        let item_id = base.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0);
        if item_id == 0 {
            continue;
        }
        let key = item_id.to_string();
        let ov = overrides.get(&key).and_then(|v| v.as_object());
        if ov.and_then(|m| m.get("deleted")).and_then(|v| v.as_bool()) == Some(true) {
            continue;
        }
        let mut row = base.clone();
        if let Some(obj) = row.as_object_mut() {
            obj.entry("available".to_string()).or_insert(json!(true));
            if let Some(m) = ov {
                if let Some(n) = m
                    .get("name")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                {
                    obj.insert("name".into(), json!(n.trim()));
                }
                if let Some(p) = m.get("price").and_then(|v| v.as_i64()) {
                    obj.insert("price".into(), json!(p.clamp(0, 999_999_999)));
                }
                if let Some(ct) = m
                    .get("coinType")
                    .and_then(|v| v.as_u64())
                    .filter(|c| matches!(c, 1 | 2 | 3))
                {
                    obj.insert("coinType".into(), json!(ct));
                }
                if let Some(av) = m.get("available").and_then(|v| v.as_bool()) {
                    obj.insert("available".into(), json!(av));
                }
            }
        }
        out.push(row);
    }
    (out, has_ov)
}

/// Public live cosmetic shop payload for game client (`m84_shop.js`).
pub fn public_cosmetic_shop_json(db: Option<&DbStore>) -> Value {
    let (items, _) = load_cosmetic_shop_items(db);
    let visible: Vec<Value> = items
        .into_iter()
        .filter(|it| {
            it.get("available")
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        })
        .collect();
    json!({ "success": true, "cosmetics": visible })
}

/// Authoritative price/currency/availability lookup for `C_BUY_GOODS` cosmetic purchases (`70_000_000 + itemId`).
pub fn cosmetic_shop_price_lookup(db: &DbStore, item_id: u64) -> Option<(i64, u8, bool)> {
    let overrides = load_cosmetic_overrides(Some(db));
    let key = item_id.to_string();
    let ov = overrides.get(&key).and_then(|v| v.as_object());
    if ov.and_then(|m| m.get("deleted")).and_then(|v| v.as_bool()) == Some(true) {
        return Some((0, 2, false));
    }
    let base = base_cosmetic_catalog()
        .iter()
        .find(|b| b.get("itemId").and_then(|v| v.as_u64()) == Some(item_id))?;
    let price = ov
        .and_then(|m| m.get("price"))
        .and_then(|v| v.as_i64())
        .unwrap_or_else(|| base.get("price").and_then(|v| v.as_i64()).unwrap_or(100))
        .clamp(0, 999_999_999);
    let coin_type = ov
        .and_then(|m| m.get("coinType"))
        .and_then(|v| v.as_u64())
        .filter(|c| matches!(c, 1 | 2 | 3))
        .unwrap_or_else(|| base.get("coinType").and_then(|v| v.as_u64()).unwrap_or(2))
        as u8;
    let available = ov
        .and_then(|m| m.get("available"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    Some((price, coin_type, available))
}

// ── Image data-URL decoder (PNG / JPEG / WebP) for /api/theme-admin/upload & replace ──

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(input.len() * 3 / 4);
    let mut val = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        let d = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\r' | b'\n' | b'\t' => continue,
            _ => return None,
        };
        val = (val << 6) | (d as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            buf.push((val >> bits) as u8);
        }
    }
    Some(buf)
}

fn decode_image_data_url(data_url: &str) -> Option<(Vec<u8>, &'static str)> {
    let (_, b64) = data_url.split_once(";base64,")?;
    let bytes = decode_base64(b64)?;
    if bytes.len() < 12 || bytes.len() > 20 * 1024 * 1024 {
        return None;
    }
    let ext = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ".png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        ".jpg"
    } else if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        ".webp"
    } else {
        return None;
    };
    Some((bytes, ext))
}

// ── Admin Center real icon resolver (reads m8_garage_catalog.json + m8_account_catalog.json + m81319_tanks_catalog.json) ──

struct AdminIconIndex {
    tanks: HashMap<u64, String>,
    items: HashMap<u64, String>,
}

fn load_filelist_map() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let www = crate::preview_proxy::www_root_from_env();
    let fl_path = std::env::var("BANGBANG_DATA_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|d| PathBuf::from(d).join("fileList_unpacked.xml"))
        .filter(|p| p.is_file())
        .or_else(|| {
            www.parent()
                .map(|p| p.join("data").join("fileList_unpacked.xml"))
                .filter(|p| p.is_file())
        })
        .unwrap_or_else(|| PathBuf::from(r"d:\BANGBANG\data\fileList_unpacked.xml"));
    let Ok(raw) = std::fs::read_to_string(&fl_path) else {
        return map;
    };
    let mut rest = raw.as_str();
    while let Some(ks) = rest.find("<key>") {
        let after_k = &rest[ks + 5..];
        let Some(ke) = after_k.find("</key>") else {
            break;
        };
        let key = after_k[..ke].trim();
        let after_ke = &after_k[ke + 6..];
        let Some(vs) = after_ke.find("<value>") else {
            break;
        };
        let after_v = &after_ke[vs + 7..];
        let Some(ve) = after_v.find("</value>") else {
            break;
        };
        let val = after_v[..ve].trim();
        if (key.starts_with("zh_CN/icon/") || key.starts_with("zh_CN/avatar/")) && !val.is_empty() {
            map.insert(key.to_ascii_lowercase(), val.replace('\\', "/"));
        }
        rest = &after_v[ve + 8..];
    }
    map
}

/// Returns true if `path` is a single-portrait PNG (not a multi-frame spritesheet like 900x1200).
fn is_single_portrait_png(path: &std::path::Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut hdr = [0u8; 24];
    use std::io::Read;
    if f.read_exact(&mut hdr).is_err() {
        return true;
    }
    if &hdr[0..8] != b"\x89PNG\r\n\x1a\n" {
        return true;
    }
    let w = u32::from_be_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]);
    let h = u32::from_be_bytes([hdr[20], hdr[21], hdr[22], hdr[23]]);
    w <= 450 && h <= 450
}

fn resolve_theme_state(store: &DbStore) -> (Value, String, i64, String, Vec<Value>) {
    let cfg = store
        .get_setting(ADMIN_THEME_SETTING)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| {
            json!({ "activeTheme": "noel", "particles": "auto", "customThemes": [], "imageOverrides": {} })
        });
    let active_id = cfg
        .get("activeTheme")
        .and_then(|v| v.as_str())
        .unwrap_or("noel");
    let particles = cfg
        .get("particles")
        .and_then(|v| v.as_str())
        .unwrap_or("auto")
        .to_string();
    let updated_at = cfg
        .get("updatedAt")
        .and_then(|v| v.as_i64())
        .unwrap_or_else(now_ms);
    let overrides = cfg.get("imageOverrides").and_then(|v| v.as_object());
    let mut themes: Vec<Value> = vec![
        json!({
            "id": "default",
            "name": "Đảo Cổ Điển (Mặc định)",
            "tag": "Mặc định",
            "description": "Hòn đảo mùa hè nắng xanh gốc Bang Bang 43 với 6 công trình hoạt ảnh.",
            "image": "/html5/assets_fvn/themes/theme_default.jpg",
            "defaultParticles": "none",
            "accent": "#3cc8ff",
            "builtin": true,
        }),
        json!({
            "id": "halloween",
            "name": "Đêm Halloween",
            "tag": "Halloween",
            "description": "Đảo trăng tròn bí ẩn với tàu ma, Đấu Trường bí ngô, Shop phù thủy, Cổng tím & bộ nút Halloween.",
            "image": "/html5/assets_fvn/themes/theme_halloween.jpg",
            "defaultParticles": "spooky",
            "accent": "#b56cff",
            "builtin": true,
        }),
        json!({
            "id": "noel",
            "name": "Giáng Sinh · Noel",
            "tag": "Noel",
            "description": "Hòn đảo tuyết trắng với Đấu Trường phủ tuyết, Shop quà Noel, Cổng băng giá & bộ nút Giáng Sinh.",
            "image": "/html5/assets_fvn/themes/theme_noel.jpg",
            "defaultParticles": "snow",
            "accent": "#5ee0ff",
            "builtin": true,
        }),
        json!({
            "id": "tet",
            "name": "Tết Nguyên Đán",
            "tag": "Tết",
            "description": "Đảo lễ hội rực rỡ với Đấu Trường cờ hoa, Shop bánh chưng dưa hấu, Cổng mặt trời & bộ nút Tết.",
            "image": "/html5/assets_fvn/themes/theme_tet.jpg",
            "defaultParticles": "petals",
            "accent": "#ffae34",
            "builtin": true,
        }),
    ];
    for t in &mut themes {
        if let (Some(id), Some(ov)) = (
            t.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()),
            overrides,
        ) {
            if let Some(img) = ov.get(&id).and_then(|v| v.as_str()) {
                t["image"] = json!(img);
                t["hasOverride"] = json!(true);
            } else {
                t["hasOverride"] = json!(false);
            }
        }
    }
    if let Some(custom) = cfg.get("customThemes").and_then(|v| v.as_array()) {
        for ct in custom {
            themes.push(ct.clone());
        }
    }
    let active_theme = themes
        .iter()
        .find(|t| t.get("id").and_then(|v| v.as_str()) == Some(active_id))
        .cloned()
        .unwrap_or_else(|| themes[0].clone());
    let effective_particles = if particles == "auto" {
        active_theme
            .get("defaultParticles")
            .and_then(|v| v.as_str())
            .unwrap_or("none")
            .to_string()
    } else {
        particles.clone()
    };
    (
        active_theme,
        effective_particles,
        updated_at,
        particles,
        themes,
    )
}

fn admin_icon_index(store: &DbStore) -> &'static AdminIconIndex {
    static IDX: OnceLock<AdminIconIndex> = OnceLock::new();
    IDX.get_or_init(|| {
        let mut tanks = HashMap::new();
        let mut items = HashMap::new();
        let www_root = crate::preview_proxy::www_root_from_env();
        let html5_dir = www_root.join("html5");
        let rez_dir = www_root.join("rez");
        let fl = load_filelist_map();

        // 0. Tank HD icons (`zh_cn/avatar/300/*.png`) from SQLite `client_TankBaseTemplate_table(nTankId, szMicroHead)` via `fileList_unpacked.xml`
        let mut av300_keys: Vec<(&String, &String)> = fl
            .iter()
            .filter(|(k, _)| k.starts_with("zh_cn/avatar/300/") && k.ends_with(".png"))
            .collect();
        av300_keys.sort_by(|a, b| a.0.cmp(b.0));

        let _ = store.with_conn(|c| {
            if let Ok(mut stmt) = c.prepare("SELECT CAST(nTankId AS INTEGER), szMicroHead FROM client_TankBaseTemplate_table") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1).unwrap_or_default()))) {
                    for (tid, mh) in rows.flatten() {
                        let mh = mh.trim();
                        if tid <= 0 || mh.is_empty() {
                            continue;
                        }
                        let mh_low = mh.to_ascii_lowercase();
                        let stem = mh_low
                            .trim_end_matches(".png")
                            .trim_end_matches("_small")
                            .trim_end_matches("_micro");
                        let stem_eff = if tid == 10000114 { "yemo" } else { stem };
                        let mut picked: Option<String> = None;

                        // Tier 1: HD 300x300 exact suffixes (`01..06`, `_pf01..02`, bare) — skip multi-frame spritesheets (>450px)
                        'hd_exact: for pref in ["zh_cn/avatar/300/", "zh_cn/avatar/", "zh_cn/avatar/head/"] {
                            for suf in ["01.png", "02.png", "03.png", "04.png", "05.png", "06.png", ".png", "_pf01.png", "_pf02.png"] {
                                let cand = format!("{}{}{}", pref, stem_eff, suf);
                                if let Some(rel) = fl.get(&cand) {
                                    if is_single_portrait_png(&rez_dir.join(rel)) {
                                        picked = Some(format!("/rez/{}", rel));
                                        break 'hd_exact;
                                    }
                                }
                            }
                        }
                        // Tier 2: HD 300x300 prefix match (e.g. `qifei` -> `qifeizhixin01.png`)
                        if picked.is_none() && stem_eff.len() >= 3 {
                            let pfx = format!("zh_cn/avatar/300/{}", stem_eff);
                            for (k, rel) in &av300_keys {
                                if k.starts_with(&pfx) && is_single_portrait_png(&rez_dir.join(rel)) {
                                    picked = Some(format!("/rez/{}", rel));
                                    break;
                                }
                            }
                        }
                        // Tier 3: Fallback to micro icon if no HD exists
                        if picked.is_none() {
                            for cand in [
                                format!("zh_cn/avatar/micro/{}", mh_low),
                                format!("zh_cn/avatar/micro/{}.png", mh_low),
                                mh_low.clone(),
                            ] {
                                if let Some(rel) = fl.get(&cand) {
                                    if rez_dir.join(rel).is_file() {
                                        picked = Some(format!("/rez/{}", rel));
                                        break;
                                    }
                                }
                            }
                        }
                        if picked.is_none() {
                            let direct = format!("zh_CN/avatar/micro/{}", mh);
                            if rez_dir.join(&direct).is_file() {
                                picked = Some(format!("/rez/{}", direct));
                            }
                        }
                        if let Some(url) = picked {
                            tanks.entry(tid as u64).or_insert(url);
                        }
                    }
                }
            }
            if let Some(rel) = fl.get("zh_cn/avatar/300/shiguangnvshen01.png") {
                if rez_dir.join(rel).is_file() {
                    tanks.entry(10000113).or_insert_with(|| format!("/rez/{}", rel));
                }
            } else if rez_dir.join("zh_CN/avatar/300/shiguangnvshen01.png").is_file() {
                tanks.entry(10000113).or_insert_with(|| "/rez/zh_CN/avatar/300/shiguangnvshen01.png".to_string());
            }
            // Item icons from SQLite `client_ItemTemplate_table(nItemId, szIconPath1, iReuseA)` via `fileList_unpacked.xml`
            if let Ok(mut stmt) = c.prepare("SELECT CAST(nItemId AS INTEGER), szIconPath1, CAST(COALESCE(NULLIF(iReuseA,''),'0') AS INTEGER) FROM client_ItemTemplate_table") {
                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1).unwrap_or_default(), r.get::<_, i64>(2).unwrap_or(0)))) {
                    for (iid, ip, parent_tid) in rows.flatten() {
                        let ip = ip.trim();
                        if iid <= 0 {
                            continue;
                        }
                        if !ip.is_empty() {
                            for prefix in ["zh_cn/icon/item/", "zh_cn/icon/skin/", "zh_cn/icon/booster/", "zh_cn/icon/crystal/", "zh_cn/icon/"] {
                                let k = format!("{}{}", prefix, ip).to_ascii_lowercase();
                                if let Some(rel) = fl.get(&k) {
                                    if rez_dir.join(rel).is_file() {
                                        items.entry(iid as u64).or_insert_with(|| format!("/rez/{}", rel));
                                        break;
                                    }
                                }
                            }
                        }
                        if !items.contains_key(&(iid as u64)) && parent_tid > 0 {
                            if let Some(tu) = tanks.get(&(parent_tid as u64)).cloned() {
                                items.insert(iid as u64, tu);
                            }
                        }
                    }
                }
            }
            Ok(())
        });

        // 1. Lv5 crystal PNGs + JSON catalogs
        if let Ok(entries) = std::fs::read_dir(html5_dir.join("assets_m81318").join("crystals")) {
            for ent in entries.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                if name.ends_with(".png") {
                    if let Some(head) = name.split('_').next().and_then(|s| s.parse::<u64>().ok()) {
                        items.insert(head, format!("/html5/assets_m81318/crystals/{}", name));
                    }
                }
            }
        }
        for fname in ["m81335_icons_catalog.json", "m8_garage_catalog.json"] {
            if let Ok(raw) = std::fs::read_to_string(html5_dir.join(fname)) {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    let assets = v.get("assets").and_then(|a| a.as_object());
                    if let Some(imap) = v.get("items").and_then(|m| m.as_object()) {
                        for (k, row) in imap {
                            if let Ok(iid) = k.parse::<u64>() {
                                if let Some(u) = row
                                    .get("icon")
                                    .and_then(|x| x.as_str())
                                    .and_then(|key| assets.and_then(|a| a.get(key)?.get("url")?.as_str()))
                                {
                                    if !u.ends_with("offline_empty_crystal.png") {
                                        let norm = if u.starts_with('/') { u.to_string() } else { format!("/html5/{}", u.trim_start_matches("./")) };
                                        if www_root.join(norm.trim_start_matches('/')).is_file() {
                                            items.entry(iid).or_insert(norm);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Ok(raw) = std::fs::read_to_string(html5_dir.join("m8_account_catalog.json")) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if let Some(arr) = v.get("cosmetics").and_then(|a| a.as_array()) {
                    for c in arr {
                        let iid = c.get("itemId").or_else(|| c.get("templateId")).and_then(|x| x.as_u64()).unwrap_or(0);
                        if let Some(u) = c.get("icon").and_then(|ic| ic.get("url")?.as_str()) {
                            let norm = if u.starts_with('/') { u.to_string() } else { format!("/html5/{}", u.trim_start_matches("./")) };
                            if iid > 0 && www_root.join(norm.trim_start_matches('/')).is_file() {
                                items.entry(iid).or_insert(norm);
                            }
                        }
                    }
                }
                if let Some(gmap) = v.get("guildItems").and_then(|m| m.as_object()) {
                    for (k, gi) in gmap {
                        if let Ok(iid) = k.parse::<u64>() {
                            if let Some(u) = gi.get("icon").and_then(|ic| ic.get("url")?.as_str()) {
                                let norm = if u.starts_with('/') { u.to_string() } else { format!("/html5/{}", u.trim_start_matches("./")) };
                                if www_root.join(norm.trim_start_matches('/')).is_file() {
                                    items.entry(iid).or_insert(norm);
                                }
                            }
                        }
                    }
                }
            }
        }
        AdminIconIndex { tanks, items }
    })
}

fn tank_icon_url(store: &DbStore, tank_id: u64) -> String {
    admin_icon_index(store)
        .tanks
        .get(&tank_id)
        .cloned()
        .unwrap_or_else(|| "/html5/assets_fvn/dang_nhap/bangbang43-logo.png".to_string())
}

fn item_icon_url(store: &DbStore, item_id: u64) -> String {
    if item_id == crate::gacha::MYSTERY_TANK_EGG_ID as u64 {
        return crate::gacha::MYSTERY_TANK_EGG_ICON_URL.to_string();
    }
    let idx = admin_icon_index(store);
    idx.items
        .get(&item_id)
        .or_else(|| idx.tanks.get(&item_id))
        .cloned()
        .unwrap_or_else(|| "/html5/assets_fvn/items/icon_zhushou_jingyan02.webp".to_string())
}

static ICON_OBJECT_CACHE: OnceLock<std::sync::RwLock<HashMap<String, Value>>> = OnceLock::new();
static SHOP_LIVE_CACHE: OnceLock<std::sync::RwLock<Option<(Value, Vec<Value>)>>> = OnceLock::new();

pub fn invalidate_shop_cache() {
    if let Some(lock) = SHOP_LIVE_CACHE.get() {
        if let Ok(mut g) = lock.write() {
            *g = None;
        }
    }
}

fn icon_object_for_url(url: &str) -> Value {
    let cache = ICON_OBJECT_CACHE.get_or_init(|| std::sync::RwLock::new(HashMap::new()));
    if let Ok(g) = cache.read() {
        if let Some(v) = g.get(url) {
            return v.clone();
        }
    }
    let www_root = crate::preview_proxy::www_root_from_env();
    let full = www_root.join(url.trim_start_matches('/'));
    let val = if url == crate::gacha::MYSTERY_TANK_EGG_ICON_URL {
        json!({
            "url": crate::gacha::MYSTERY_TANK_EGG_ICON_URL,
            "width": 128,
            "height": 128,
            "sha256": crate::gacha::MYSTERY_TANK_EGG_ICON_SHA256,
        })
    } else if let Ok(raw) = std::fs::read(&full) {
        let mut h = Sha256::new();
        h.update(&raw);
        let sha_hex: String = h.finalize().iter().map(|b| format!("{:02x}", b)).collect();
        let (w, h_px) = if raw.len() >= 24 && raw.starts_with(b"\x89PNG\r\n\x1a\n") {
            let pw = u32::from_be_bytes([raw[16], raw[17], raw[18], raw[19]]).clamp(1, 16384);
            let ph = u32::from_be_bytes([raw[20], raw[21], raw[22], raw[23]]).clamp(1, 16384);
            (pw, ph)
        } else {
            (100, 100)
        };
        json!({ "url": url, "width": w, "height": h_px, "sha256": sha_hex })
    } else {
        // Fallback to guaranteed existing logo file so validateNormalShopCatalog never fails
        let fb_url = "/html5/assets_fvn/dang_nhap/bangbang43-logo.png";
        let fb_raw =
            std::fs::read(www_root.join(fb_url.trim_start_matches('/'))).unwrap_or_default();
        let mut h = Sha256::new();
        h.update(&fb_raw);
        let sha_hex: String = h.finalize().iter().map(|b| format!("{:02x}", b)).collect();
        json!({ "url": fb_url, "width": 100, "height": 100, "sha256": sha_hex })
    };
    if let Ok(mut g) = cache.write() {
        g.insert(url.to_string(), val.clone());
    }
    val
}

fn ensure_offer_icon(store: Option<&DbStore>, offer: &mut Value) {
    let gk = offer
        .get("grantKind")
        .and_then(|v| v.as_str())
        .unwrap_or("item");
    let valid = offer
        .get("icon")
        .and_then(|ic| {
            let u = ic.get("url")?.as_str()?;
            let s = ic.get("sha256")?.as_str()?;
            let w = ic.get("width")?.as_u64()?;
            let h = ic.get("height")?.as_u64()?;
            // Auto-upgrade legacy blurry 24x24 micro tank icons to HD 300x300 avatars
            let blurry_tank = gk == "tank" && (u.contains("/avatar/micro/") || w <= 48 || h <= 48);
            Some(
                !blurry_tank
                    && (u.starts_with("/html5/") || u.starts_with("/rez/"))
                    && s.len() == 64
                    && w >= 1
                    && h >= 1,
            )
        })
        .unwrap_or(false);
    if !valid {
        let iid = offer.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0);
        let u = match store {
            Some(st) if gk == "tank" => tank_icon_url(st, iid),
            Some(st) => item_icon_url(st, iid),
            None => "/html5/assets_fvn/items/icon_zhushou_jingyan02.webp".to_string(),
        };
        offer["icon"] = icon_object_for_url(&u);
    }
}

fn cached_shop_catalog_and_visible(db: Option<&DbStore>) -> (Value, Vec<Value>) {
    let cache = SHOP_LIVE_CACHE.get_or_init(|| std::sync::RwLock::new(None));
    if let Ok(g) = cache.read() {
        if let Some(pair) = g.as_ref() {
            return pair.clone();
        }
    }
    let shop = ShopCatalog::shared();
    let (mut offers, _) = load_shop_offers(db);
    let mut visible = Vec::with_capacity(offers.len());
    for o in &mut offers {
        let unported_tank = o.get("grantKind").and_then(|v| v.as_str()) == Some("tank")
            && !crate::engine::kits::is_ported(
                o.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0) as i64,
            );
        if o.get("available").and_then(|v| v.as_bool()) == Some(true) && !unported_tank {
            ensure_offer_icon(db, o);
            visible.push(o.clone());
        }
    }
    let mut hasher = Sha256::new();
    hasher.update(
        serde_json::to_string(&visible)
            .unwrap_or_default()
            .as_bytes(),
    );
    let rev: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect();
    let mut boxes = shop.raw_boxes.clone();
    for (k, v) in db.map(crate::gacha::tank_egg_client_boxes).unwrap_or_default() {
        boxes.insert(k, v);
    }
    boxes.insert(
        crate::gacha::MYSTERY_TANK_EGG_ID.to_string(),
        crate::gacha::build_mystery_egg_box_def(db),
    );
    let catalog = json!({
        "v": 1,
        "revision": rev,
        "tabs": shop.raw_tabs,
        "offers": visible,
        "boxes": boxes,
    });
    if let Ok(mut g) = cache.write() {
        *g = Some((catalog.clone(), visible.clone()));
    }
    (catalog, visible)
}

/// Authoritative live `/capi/normalshopquery.php` catalog merging Admin Center overrides (RAM-cached).
pub fn public_shop_catalog_json(db: Option<&DbStore>) -> Value {
    cached_shop_catalog_and_visible(db).0
}

/// Authoritative live `/goodsshopquery.php` query merging Admin Center overrides (RAM-cached).
pub fn query_shop_json(db: Option<&DbStore>, tab: Option<u32>, page: usize, limit: usize) -> Value {
    let shop = ShopCatalog::shared();
    let (_, visible) = cached_shop_catalog_and_visible(db);
    let filtered: Vec<Value> = visible
        .iter()
        .filter(|o| {
            tab.map(|t| t == 0 || o.get("tab").and_then(|v| v.as_u64()).unwrap_or(0) as u32 == t)
                .unwrap_or(true)
        })
        .map(|o| {
            let first_pay = o
                .get("payments")
                .and_then(|p| p.as_array())
                .and_then(|a| a.first());
            json!({
                "goodsId": o.get("goodsId").and_then(|v| v.as_u64()).unwrap_or(0),
                "itemId": o.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0),
                "tab": o.get("tab").and_then(|v| v.as_u64()).unwrap_or(4),
                "grantKind": o.get("grantKind").and_then(|v| v.as_str()).unwrap_or("item"),
                "name": o.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                "description": o.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                "containerType": o.get("containerType").and_then(|v| v.as_u64()).unwrap_or(2),
                "maxCount": o.get("maxCount").and_then(|v| v.as_i64()).unwrap_or(99),
                "coinType": first_pay.and_then(|p| p.get("coinType")?.as_u64()).unwrap_or(1),
                "price": first_pay.and_then(|p| p.get("price")?.as_i64()).unwrap_or(0),
                "payments": o.get("payments").cloned().unwrap_or_else(|| json!([])),
                "icon": o.get("icon").cloned().unwrap_or(Value::Null),
                "available": true,
            })
        })
        .collect();
    let total = filtered.len();
    let per_page = limit.clamp(1, 100);
    let page_idx = page.saturating_sub(1);
    let start = (page_idx * per_page).min(total);
    let end = (start + per_page).min(total);
    json!({
        "success": true,
        "amount": total,
        "page": page.max(1),
        "limit": per_page,
        "tabs": shop.raw_tabs,
        "rows": &filtered[start..end],
    })
}

/// Authoritative live offer lookup for `DbStore::purchase_shop_offer` (sees Admin-added/repriced items immediately!).
pub fn find_live_shop_offer(db: &DbStore, goods_id: u64) -> Option<crate::shop::ShopOffer> {
    let (offers, has_override) = load_shop_offers(Some(db));
    if has_override {
        if let Some(o) = offers
            .iter()
            .find(|v| v.get("goodsId").and_then(|x| x.as_u64()) == Some(goods_id))
        {
            let payments: Vec<crate::shop::ShopPayment> = o
                .get("payments")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .map(|p| crate::shop::ShopPayment {
                            key: p
                                .get("key")
                                .and_then(|x| x.as_str())
                                .unwrap_or("primary")
                                .to_string(),
                            coin_type: p.get("coinType").and_then(|x| x.as_u64()).unwrap_or(1)
                                as u8,
                            price: p.get("price").and_then(|x| x.as_i64()).unwrap_or(0),
                            quantity: p.get("quantity").and_then(|x| x.as_i64()).unwrap_or(1)
                                as i32,
                        })
                        .collect()
                })
                .unwrap_or_default();
            return Some(crate::shop::ShopOffer {
                goods_id,
                item_id: o.get("itemId").and_then(|x| x.as_u64()).unwrap_or(0),
                tab: o.get("tab").and_then(|x| x.as_u64()).unwrap_or(4) as u32,
                grant_kind: o
                    .get("grantKind")
                    .and_then(|x| x.as_str())
                    .unwrap_or("item")
                    .to_string(),
                name: o
                    .get("name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                description: o
                    .get("description")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                container_type: o.get("containerType").and_then(|x| x.as_u64()).unwrap_or(2) as u32,
                max_count: o.get("maxCount").and_then(|x| x.as_i64()).unwrap_or(99) as i32,
                payments,
                available: o.get("available").and_then(|x| x.as_bool()).unwrap_or(true),
            });
        }
    }
    ShopCatalog::shared().get_offer(goods_id).cloned()
}

// ── Music playlist helpers ──

fn extract_youtube_video_id(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Some(s.to_string());
    }
    for marker in ["v=", "youtu.be/", "/embed/", "/shorts/", "/live/"] {
        if let Some(idx) = s.find(marker) {
            let rest = &s[idx + marker.len()..];
            let cand: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if cand.len() == 11 {
                return Some(cand);
            }
        }
    }
    None
}

// ── Hard delete & inactive account helpers ──

fn hard_delete_accounts(db: &DbStore, targets: &[String]) -> Vec<String> {
    let mut deleted = Vec::new();
    for raw_u in targets {
        let uname = raw_u.trim();
        if uname.is_empty() {
            continue;
        }
        let _ = db.with_conn(|c| {
            player_ops::kick_user(c, uname);
            Ok(())
        });
        let res = db.with_conn_mut(|c| {
            let row: Option<(String, Option<i64>)> = c
                .query_row(
                    "SELECT u.username, c.profile_id FROM users u LEFT JOIN characters c ON c.username=u.username WHERE u.username=?1",
                    params![uname],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some((_, pid_opt)) = row else {
                return Ok(false);
            };
            let _ = c.execute("DELETE FROM sessions WHERE username=?1", params![uname]);
            let _ = c.execute("DELETE FROM admin_account_deleted_v1 WHERE username=?1", params![uname]);
            let _ = c.execute("DELETE FROM player_presence_log WHERE username=?1", params![uname]);
            if let Some(pid) = pid_opt {
                for sql in [
                    "DELETE FROM guild_invites WHERE profile=?1",
                    "DELETE FROM guild_applications WHERE profile=?1",
                    "DELETE FROM guild_members WHERE profile=?1",
                    "UPDATE guilds SET vice=0 WHERE vice=?1",
                    "UPDATE guild_teams SET leader=0 WHERE leader=?1",
                    "UPDATE guilds SET leader=COALESCE((SELECT gm.profile FROM guild_members gm WHERE gm.guild=guilds.id LIMIT 1), 0) WHERE leader=?1",
                    "DELETE FROM offline_mail_v1 WHERE profile_id=?1",
                    "DELETE FROM match_history WHERE profile_id=?1",
                    "DELETE FROM rank_entries WHERE profile_id=?1",
                    "DELETE FROM world_boss_scores WHERE profile_id=?1",
                    "DELETE FROM tank_mastery WHERE user_id=?1",
                    "DELETE FROM garage WHERE profile_id=?1",
                    "DELETE FROM characters WHERE profile_id=?1",
                    "DELETE FROM worlds WHERE profile_id=?1",
                ] {
                    let _ = c.execute(sql, params![pid]);
                }
                for prefix in [
                    format!("profile:{}:%", pid),
                    format!("shop_v1:{}:%", pid),
                    format!("economy_v1:{}:%", pid),
                    format!("christmas_event:{}:%", pid),
                    format!("pve_run_receipt:{}:%", pid),
                    format!("guild_account:{}:%", pid),
                ] {
                    let _ = c.execute("DELETE FROM settings WHERE name LIKE ?1", params![prefix]);
                }
            }
            let _ = c.execute("DELETE FROM users WHERE username=?1", params![uname]);
            Ok(true)
        });
        if matches!(res, Ok(true)) {
            deleted.push(uname.to_string());
        }
    }
    deleted
}

fn find_inactive_accounts(db: &DbStore, cutoff_ts: i64, include_never: bool) -> Vec<Value> {
    db.with_conn(|c| {
        let pres = player_ops::presence_snapshot(c);
        let stats_by_user = pres.get("statsByUser").and_then(|v| v.as_object());
        let mut stmt = c
            .prepare(
                "SELECT u.username, u.created, c.profile_id, w.state, w.updated_ms
                 FROM users u
                 LEFT JOIN characters c ON c.username=u.username
                 LEFT JOIN worlds w ON w.profile_id=c.profile_id
                 ORDER BY u.created ASC",
            )
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                ))
            })
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            let (uname, created, pid, state_raw, updated_ms) = row;
            let pstat = stats_by_user.and_then(|m| m.get(&uname));
            if pstat
                .and_then(|v| v.get("online"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                continue;
            }
            let last_login = pstat
                .and_then(|v| v.get("lastLoginAt"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let last_logout = pstat
                .and_then(|v| v.get("lastLogoutAt"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let world_upd = updated_ms / 1000;
            let last_online = last_login.max(last_logout).max(world_upd);
            if last_online > 0 {
                if last_online >= cutoff_ts {
                    continue;
                }
            } else if !include_never || (created > 0 && created >= cutoff_ts) {
                continue;
            }
            let st: Value = state_raw
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_else(|| json!({}));
            let cname = st.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let level = st.get("level").and_then(|v| v.as_i64()).unwrap_or(0);
            out.push(json!({
                "username": uname,
                "profileId": pid,
                "name": if cname.is_empty() { "(Chưa tạo nhân vật)" } else { cname },
                "level": level,
                "created": created,
                "lastOnlineAt": last_online,
            }));
        }
        Ok(out)
    })
    .unwrap_or_default()
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(url_decode(v));
            }
        }
    }
    None
}

fn url_decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(hi), Some(lo)) = (
                (b[i + 1] as char).to_digit(16),
                (b[i + 2] as char).to_digit(16),
            ) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        } else if b[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn valid_username(u: &str) -> bool {
    let len = u.chars().count();
    (3..=32).contains(&len)
        && !u
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '&'))
}

fn merge_json(mut base: Value, extra: Value) -> Value {
    if let (Some(o), Some(e)) = (base.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            o.insert(k.clone(), v.clone());
        }
    }
    base
}

fn table_count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0)
}

fn list_bans_store(store: &DbStore) -> Vec<Value> {
    store
        .list_blocked_ips()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|b| serde_json::to_value(b).ok())
        .collect()
}

// ── Main router for `/api/admin-center/*` and `/api/theme-admin/*` ──

pub fn handle(
    method: &str,
    path: &str,
    query: &str,
    parsed: Option<&Value>,
    admin_cookie: Option<&str>,
    client_ip: &str,
    db: Option<&DbStore>,
    chat: &ChatStore,
) -> AdminResponse {
    let _ = start_instant();
    let method = method.to_ascii_uppercase();
    let body = parsed.cloned().unwrap_or_else(|| json!({}));

    if local_only_enabled() && !is_loopback_ip(client_ip) {
        return AdminResponse::status(
            "403 Forbidden",
            json!({ "success": false, "message": "Chỉ cho phép gọi Admin API từ localhost / 127.0.0.1." }),
        );
    }

    // ── AUTH ROUTES (no session required for status/login/logout) ──
    if path == "/api/admin-center/auth/status" {
        return match current_admin_session(admin_cookie) {
            None => AdminResponse::ok(json!({
                "success": true,
                "authenticated": false,
                "username": Value::Null,
                "isDefaultPassword": false,
            })),
            Some(sess) => {
                let auth = load_admin_auth(db);
                AdminResponse::ok(json!({
                    "success": true,
                    "authenticated": true,
                    "username": sess.username,
                    "isDefaultPassword": auth.get("isDefault").and_then(|v| v.as_bool()).unwrap_or(false),
                    "expiresAt": sess.expires,
                }))
            }
        };
    }

    if path == "/api/admin-center/auth/login" {
        let retry = check_login_rate_limit(client_ip);
        if retry > 0 {
            return AdminResponse::status(
                "429 Too Many Requests",
                json!({
                    "success": false,
                    "retryAfter": retry,
                    "message": format!("Quá nhiều lần đăng nhập sai. Vui lòng thử lại sau {} giây.", retry),
                }),
            );
        }
        let auth = load_admin_auth(db);
        let stored_user = auth
            .get("username")
            .and_then(|v| v.as_str())
            .unwrap_or("admin")
            .trim()
            .to_string();
        let username = body
            .get("username")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(&stored_user);
        let password = body.get("password").and_then(|v| v.as_str()).unwrap_or("");
        if password.is_empty() {
            return AdminResponse::status(
                "400 Bad Request",
                json!({ "success": false, "message": "Vui lòng nhập đầy đủ tên đăng nhập và mật khẩu." }),
            );
        }
        let user_ok = eq_ct(
            username.to_lowercase().as_bytes(),
            stored_user.to_lowercase().as_bytes(),
        );
        let pw_ok = verify_admin_password(password, &auth);
        if !(user_ok && pw_ok) {
            record_login_failure(client_ip);
            return AdminResponse::status(
                "401 Unauthorized",
                json!({ "success": false, "message": "Sai tên đăng nhập hoặc mật khẩu quản trị." }),
            );
        }
        clear_login_failures(client_ip);
        let (tok, sess) = create_admin_session(&stored_user);
        return AdminResponse::ok(json!({
            "success": true,
            "authenticated": true,
            "username": stored_user,
            "isDefaultPassword": auth.get("isDefault").and_then(|v| v.as_bool()).unwrap_or(false),
            "expiresAt": sess.expires,
            "message": format!("Đăng nhập quản trị thành công ({})!", stored_user),
        }))
        .with_cookie(format!(
            "{}={}; Path=/; Max-Age={}; HttpOnly; SameSite=Lax",
            ADMIN_COOKIE_NAME, tok, ADMIN_SESSION_TTL_SEC
        ));
    }

    if path == "/api/admin-center/auth/logout" {
        if let Some(tok) = admin_cookie {
            state()
                .lock()
                .expect("admin state lock")
                .sessions
                .remove(tok.trim());
        }
        return AdminResponse::ok(json!({
            "success": true,
            "authenticated": false,
            "message": "Đã đăng xuất khỏi trang quản trị.",
        }))
        .with_cookie(format!(
            "{}=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax",
            ADMIN_COOKIE_NAME
        ));
    }

    // ── AUTH GUARD FOR ALL REMAINING ROUTES ──
    if current_admin_session(admin_cookie).is_none() {
        return AdminResponse::status(
            "401 Unauthorized",
            json!({
                "success": false,
                "authRequired": true,
                "message": "Vui lòng đăng nhập tài khoản quản trị.",
            }),
        );
    }

    if path == "/api/admin-center/auth/password" && method == "POST" {
        let current_pw = body
            .get("currentPassword")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let new_pw = body
            .get("newPassword")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let auth = load_admin_auth(db);
        if !verify_admin_password(current_pw, &auth) {
            return AdminResponse::status(
                "400 Bad Request",
                json!({ "success": false, "message": "Mật khẩu hiện tại không đúng." }),
            );
        }
        if !(6..=128).contains(&new_pw.len()) {
            return AdminResponse::status(
                "400 Bad Request",
                json!({ "success": false, "message": "Mật khẩu mới cần dài từ 6 đến 128 ký tự." }),
            );
        }
        let mut new_username = auth
            .get("username")
            .and_then(|v| v.as_str())
            .unwrap_or("admin")
            .trim()
            .to_string();
        if let Some(cand) = body
            .get("newUsername")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            if !valid_username(cand) {
                return AdminResponse::status(
                    "400 Bad Request",
                    json!({ "success": false, "message": "Tên đăng nhập quản trị cần 3–32 ký tự, không có dấu cách." }),
                );
            }
            new_username = cand.to_string();
        }
        let salt = random_hex(16);
        let hash = pbkdf2_hmac_sha256_hex(new_pw, &salt, ADMIN_PBKDF2_ITERS).unwrap_or_default();
        let updated = json!({
            "username": new_username,
            "salt": salt,
            "hash": hash,
            "iterations": ADMIN_PBKDF2_ITERS,
            "isDefault": false,
            "updatedAt": now_secs(),
        });
        if let Some(store) = db {
            let _ = store.set_setting(ADMIN_AUTH_SETTING, &updated.to_string());
        }
        state().lock().expect("admin state lock").sessions.clear();
        let (tok, sess) = create_admin_session(&new_username);
        return AdminResponse::ok(json!({
            "success": true,
            "authenticated": true,
            "username": new_username,
            "isDefaultPassword": false,
            "expiresAt": sess.expires,
            "message": format!("Đã cập nhật tài khoản quản trị ({}) & mật khẩu mới!", new_username),
        }))
        .with_cookie(format!(
            "{}={}; Path=/; Max-Age={}; HttpOnly; SameSite=Lax",
            ADMIN_COOKIE_NAME, tok, ADMIN_SESSION_TTL_SEC
        ));
    }

    let Some(store) = db else {
        return AdminResponse::status(
            "500 Internal Server Error",
            json!({ "success": false, "message": "DB chưa sẵn sàng." }),
        );
    };

    match (method.as_str(), path) {
        // ── OVERVIEW ──
        ("GET", "/api/admin-center/overview") => {
            let db_bytes = std::fs::metadata(store.path()).map(|m| m.len()).unwrap_or(0);
            let db_ok = store.quick_check().unwrap_or_else(|_| "error".to_string());
            let wal = store.journal_mode().unwrap_or_else(|_| "none".to_string());
            let (offers, _) = load_shop_offers(Some(store));
            let ev_cfg = load_events_config(Some(store));
            let gc = load_giftcodes(store);
            let enabled_ev = ev_cfg
                .get("enabledEvents")
                .and_then(|v| v.as_object())
                .map(|m| m.values().filter(|v| v.as_bool().unwrap_or(false)).count())
                .unwrap_or(ALL_EVENT_IDS.len());
            let gc_cnt = gc.get("codes").and_then(|v| v.as_object()).map(|m| m.len()).unwrap_or(0);
            let snap = store.with_conn(|c| {
                let pres = player_ops::presence_snapshot(c);
                let mut recent = Vec::new();
                if let Ok(mut stmt) = c.prepare(
                    "SELECT m.profile_id, m.match_uuid, m.ended_ms, m.ranked, m.summary, c.username
                     FROM match_history m LEFT JOIN characters c ON c.profile_id=m.profile_id
                     ORDER BY m.ended_ms DESC LIMIT 8",
                ) {
                    if let Ok(rows) = stmt.query_map([], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, i64>(2).unwrap_or(0),
                            r.get::<_, i64>(3).unwrap_or(0),
                            r.get::<_, String>(4).unwrap_or_default(),
                            r.get::<_, Option<String>>(5).unwrap_or(None),
                        ))
                    }) {
                        for (pid, ended, ranked, sum_raw, uname) in rows.flatten() {
                            let sm: Value = serde_json::from_str(&sum_raw).unwrap_or_else(|_| json!({}));
                            recent.push(json!({
                                "username": uname.unwrap_or_else(|| pid.to_string()),
                                "ranked": ranked != 0,
                                "endedMs": ended,
                                "mode": sm.get("mode").or_else(|| sm.get("map_name")).and_then(|v| v.as_str()).unwrap_or("Trận đấu"),
                                "result": sm.get("result").or_else(|| sm.get("outcome")).and_then(|v| v.as_str()).unwrap_or(""),
                            }));
                        }
                    }
                }
                Ok(json!({
                    "users": table_count(c, "SELECT COUNT(*) FROM users"),
                    "characters": table_count(c, "SELECT COUNT(*) FROM characters"),
                    "tanks": table_count(c, "SELECT COUNT(*) FROM garage"),
                    "guilds": table_count(c, "SELECT COUNT(*) FROM guilds"),
                    "matches": table_count(c, "SELECT COUNT(*) FROM match_history"),
                    "mailPending": table_count(c, "SELECT COUNT(*) FROM offline_mail_v1 WHERE claimed_at IS NULL"),
                    "sessions": table_count(c, "SELECT COUNT(*) FROM sessions"),
                    "onlineCount": pres["onlineCount"],
                    "maxOnline": pres["maxOnline"],
                    "queueLength": pres["queueLength"],
                    "worldBossRounds": table_count(c, "SELECT COUNT(*) FROM world_boss_rounds"),
                    "shopOffers": offers.len(),
                    "giftCodes": gc_cnt,
                    "enabledEvents": enabled_ev,
                    "totalEvents": ALL_EVENT_IDS.len(),
                    "_recent": recent,
                }))
            }).unwrap_or_else(|_| json!({}));
            let recent = snap.get("_recent").cloned().unwrap_or_else(|| json!([]));
            let mut stats = snap;
            if let Some(o) = stats.as_object_mut() {
                o.remove("_recent");
            }
            let (active_theme, effective_particles, theme_updated_at, _, _) =
                resolve_theme_state(store);
            AdminResponse::ok(json!({
                "success": true,
                "users": stats["users"],
                "dbIntegrity": db_ok,
                "journalMode": wal,
                "uptimeSec": start_instant().elapsed().as_secs(),
                "dbBytes": db_bytes,
                "dbEngine": "sqlite",
                "dbTarget": store.path().file_name().and_then(|s| s.to_str()).unwrap_or("bangbang.sqlite3"),
                "schemaVersion": 1,
                "cpp": { "available": true, "active": true, "label": "Rust Native 50Hz" },
                "stats": stats,
                "activeTheme": active_theme,
                "themeUpdatedAt": theme_updated_at,
                "effectiveParticles": effective_particles,
                "allowRegister": ev_cfg.get("allowRegister").and_then(|v| v.as_bool()).unwrap_or(true),
                "recentMatches": recent,
            }))
        }

        // ── USERS ──
        ("GET", "/api/admin-center/users") => {
            let q = query_param(query, "q").unwrap_or_default().trim().to_lowercase();
            let filter_raw = query_param(query, "filter").unwrap_or_else(|| "all".to_string()).to_lowercase();
            let user_filter = match filter_raw.as_str() {
                "online" => "online",
                "locked" => "locked",
                _ => "all",
            };
            let lite = matches!(query_param(query, "lite").as_deref(), Some("1") | Some("true"));
            let has_page = query_param(query, "page").is_some() || query_param(query, "pageSize").is_some();
            let mut page = query_param(query, "page").and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).max(1);
            let mut page_size = query_param(query, "pageSize").and_then(|s| s.parse::<usize>().ok()).unwrap_or(25).clamp(10, 200);
            let allow_reg = load_events_config(Some(store)).get("allowRegister").and_then(|v| v.as_bool()).unwrap_or(true);

            let bans: HashSet<String> = list_bans_store(store)
                .into_iter()
                .filter_map(|v| v.get("ip")?.as_str().map(|s| s.to_string()))
                .collect();

            let res = store.with_conn(|c| {
                let pres = player_ops::presence_snapshot(c);
                let stats_by_user = pres.get("statsByUser").and_then(|v| v.as_object());

                let mut stmt = c.prepare(
                    "SELECT u.username, u.created, c.profile_id, w.state,
                            (SELECT gd.name FROM guild_members gm JOIN guilds gd ON gd.id=gm.guild WHERE gm.profile=c.profile_id LIMIT 1) AS guild_name
                     FROM users u
                     LEFT JOIN characters c ON c.username=u.username
                     LEFT JOIN worlds w ON w.profile_id=c.profile_id
                     ORDER BY u.created DESC",
                ).map_err(|e| e.to_string())?;
                let all_rows: Vec<(String, i64, Option<i64>, Option<String>, Option<String>)> = stmt
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                            r.get::<_, Option<i64>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, Option<String>>(4)?,
                        ))
                    })
                    .map_err(|e| e.to_string())?
                    .flatten()
                    .collect();

                if lite {
                    let out: Vec<Value> = all_rows.iter().map(|(uname, _, pid, state_raw, _)| {
                        let st: Value = state_raw.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| json!({}));
                        let cname = st.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        json!({
                            "username": uname,
                            "profileId": pid,
                            "name": if cname.is_empty() { "(Chưa tạo nhân vật)" } else { cname },
                            "deleted": characters::blocked(c, uname),
                        })
                    }).collect();
                    return Ok(json!({
                        "success": true,
                        "total": out.len(),
                        "users": out,
                        "onlineCount": pres["onlineCount"],
                        "maxOnline": pres["maxOnline"],
                        "queueLength": pres["queueLength"],
                        "allowRegister": allow_reg,
                    }));
                }

                let total_all = all_rows.len();
                let mut matched = Vec::new();
                for row in all_rows {
                    let (uname, created, pid, state_raw, gname) = row;
                    let pstat = stats_by_user.and_then(|m| m.get(&uname));
                    let is_online = pstat.and_then(|v| v.get("online")).and_then(|v| v.as_bool()).unwrap_or(false);
                    if user_filter == "online" && !is_online {
                        continue;
                    }
                    let is_deleted = characters::blocked(c, &uname);
                    if user_filter == "locked" && !is_deleted {
                        continue;
                    }
                    let st: Value = state_raw.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| json!({}));
                    let cname = st.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let last_ip = pstat.and_then(|v| v.get("lastIp")).and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let gname_s = gname.unwrap_or_default();
                    if !q.is_empty() {
                        let pid_s = pid.map(|p| p.to_string()).unwrap_or_default();
                        if ![&uname, &cname, &pid_s, &gname_s, &last_ip]
                            .iter()
                            .any(|v| v.to_lowercase().contains(&q))
                        {
                            continue;
                        }
                    }
                    matched.push((uname, created, pid, st, cname, gname_s, is_deleted, is_online, last_ip));
                }

                let total = matched.len();
                let total_pages = if has_page {
                    ((total + page_size - 1) / page_size).max(1)
                } else {
                    page = 1;
                    page_size = total.max(1);
                    1
                };
                if page > total_pages {
                    page = total_pages;
                }
                let start = ((page - 1) * page_size).min(total);
                let end = (start + page_size).min(total);

                let mut out = Vec::new();
                for (uname, created, pid, st, cname, gname_s, is_deleted, is_online, last_ip) in &matched[start..end] {
                    let pstat = stats_by_user.and_then(|m| m.get(uname));
                    let cur = pid.and_then(|p| py_storage::read_wallet(c, p as u64)).unwrap_or([0; 6]);
                    let tank_cnt = pid
                        .map(|p| c.query_row("SELECT COUNT(*) FROM garage WHERE profile_id=?1", params![p], |r| r.get::<_, i64>(0)).unwrap_or(0))
                        .unwrap_or(0);
                    out.push(json!({
                        "username": uname,
                        "profileId": pid,
                        "name": if cname.is_empty() { "(Chưa tạo nhân vật)" } else { cname.as_str() },
                        "level": st.get("level").and_then(|v| v.as_i64()).unwrap_or(0),
                        "vipLevel": st.get("vip_level").and_then(|v| v.as_i64()).unwrap_or(0),
                        "elo": st.get("elo").and_then(|v| v.as_i64()).unwrap_or(0),
                        "militaryStar": st.get("military_star").and_then(|v| v.as_i64()).unwrap_or(0),
                        "cash": cur[0],
                        "golden": cur[1],
                        "gift": cur[2],
                        "tankCount": tank_cnt,
                        "guildName": gname_s,
                        "deleted": is_deleted,
                        "created": created,
                        "online": is_online,
                        "lastIp": last_ip,
                        "ipBlocked": !last_ip.is_empty() && bans.contains(last_ip),
                        "lastLoginAt": pstat.and_then(|v| v.get("lastLoginAt")).and_then(|v| v.as_i64()).unwrap_or(0),
                        "currentSessionSec": pstat.and_then(|v| v.get("currentSessionSec")).and_then(|v| v.as_i64()).unwrap_or(0),
                        "totalOnlineSec": pstat.and_then(|v| v.get("totalOnlineSec")).and_then(|v| v.as_i64()).unwrap_or(0),
                        "loginCount": pstat.and_then(|v| v.get("loginCount")).and_then(|v| v.as_i64()).unwrap_or(0),
                    }));
                }

                Ok(json!({
                    "success": true,
                    "users": out,
                    "total": total,
                    "totalAll": total_all,
                    "page": page,
                    "pageSize": page_size,
                    "totalPages": total_pages,
                    "filter": user_filter,
                    "onlineCount": pres["onlineCount"],
                    "maxOnline": pres["maxOnline"],
                    "queueLength": pres["queueLength"],
                    "blockedIpCount": bans.len(),
                    "allowRegister": allow_reg,
                }))
            });
            match res {
                Ok(v) => AdminResponse::ok(v),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("GET", "/api/admin-center/user") => {
            let uname = query_param(query, "username").unwrap_or_default().trim().to_string();
            let res = store.with_conn(|c| {
                let pres = player_ops::presence_snapshot(c);
                let pstat = pres.get("statsByUser").and_then(|m| m.get(&uname));
                let row: Option<(String, i64, Option<i64>, Option<String>)> = c
                    .query_row(
                        "SELECT u.username, u.created, c.profile_id, w.state
                         FROM users u LEFT JOIN characters c ON c.username=u.username
                         LEFT JOIN worlds w ON w.profile_id=c.profile_id WHERE u.username=?1",
                        params![&uname],
                        |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0), r.get(2)?, r.get(3)?)),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                let Some((_, created, pid, state_raw)) = row else {
                    return Ok(None);
                };
                let st: Value = state_raw.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| json!({}));
                let cur = pid.and_then(|p| py_storage::read_wallet(c, p as u64)).unwrap_or([0; 6]);
                let mut tanks = Vec::new();
                let mut mail_cnt = 0i64;
                if let Some(p) = pid {
                    if let Ok(mut stmt) = c.prepare("SELECT uuid, tank_id, data FROM garage WHERE profile_id=?1 ORDER BY ordinal") {
                        if let Ok(rows) = stmt.query_map(params![p], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2).unwrap_or_default()))
                        }) {
                            for (uuid, tid, data_raw) in rows.flatten() {
                                let gd: Value = serde_json::from_str(&data_raw).unwrap_or_else(|_| json!({}));
                                let name = DbStore::tank_display_name(tid as u32);
                                tanks.push(json!({
                                    "uuid": uuid,
                                    "tankId": tid,
                                    "name": name,
                                    "level": gd.get("level").and_then(|v| v.as_i64()).unwrap_or(1),
                                    "skinId": gd.get("skin_id").or_else(|| gd.get("tank_ext")).and_then(|v| v.as_i64()).unwrap_or(0),
                                }));
                            }
                        }
                    }
                    mail_cnt = c.query_row("SELECT COUNT(*) FROM offline_mail_v1 WHERE profile_id=?1 AND claimed_at IS NULL", params![p], |r| r.get(0)).unwrap_or(0);
                }
                Ok(Some(json!({
                    "success": true,
                    "user": {
                        "username": uname,
                        "profileId": pid,
                        "name": st.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                        "level": st.get("level").and_then(|v| v.as_i64()).unwrap_or(1),
                        "vipLevel": st.get("vip_level").and_then(|v| v.as_i64()).unwrap_or(0),
                        "elo": st.get("elo").and_then(|v| v.as_i64()).unwrap_or(1000),
                        "militaryStar": st.get("military_star").and_then(|v| v.as_i64()).unwrap_or(0),
                        "cash": cur[0],
                        "golden": cur[1],
                        "gift": cur[2],
                        "deleted": characters::blocked(c, &uname),
                        "created": created,
                        "tanks": tanks,
                        "unclaimedMail": mail_cnt,
                        "online": pstat.and_then(|v| v.get("online")).and_then(|v| v.as_bool()).unwrap_or(false),
                        "lastIp": pstat.and_then(|v| v.get("lastIp")).and_then(|v| v.as_str()).unwrap_or(""),
                        "lastLoginAt": pstat.and_then(|v| v.get("lastLoginAt")).and_then(|v| v.as_i64()).unwrap_or(0),
                        "lastLogoutAt": pstat.and_then(|v| v.get("lastLogoutAt")).and_then(|v| v.as_i64()).unwrap_or(0),
                        "currentSessionSec": pstat.and_then(|v| v.get("currentSessionSec")).and_then(|v| v.as_i64()).unwrap_or(0),
                        "totalOnlineSec": pstat.and_then(|v| v.get("totalOnlineSec")).and_then(|v| v.as_i64()).unwrap_or(0),
                        "loginCount": pstat.and_then(|v| v.get("loginCount")).and_then(|v| v.as_i64()).unwrap_or(0),
                        "ipHistory": pstat.and_then(|v| v.get("ipHistory")).cloned().unwrap_or_else(|| json!([])),
                    }
                })))
            });
            match res {
                Ok(Some(v)) => AdminResponse::ok(v),
                Ok(None) => AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy tài khoản." })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/user/create") => {
            let username = body.get("username").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let password = body.get("password").and_then(|v| v.as_str()).unwrap_or("");
            if !valid_username(&username) {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Tên đăng nhập 3–32 ký tự, không có dấu cách." }));
            }
            if !(4..=128).contains(&password.len()) {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Mật khẩu cần 4–128 ký tự." }));
            }
            let r = store.with_conn_mut(|c| {
                let exists: Option<i64> = c.query_row("SELECT 1 FROM users WHERE username=?1", params![&username], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
                if exists.is_some() {
                    return Ok(false);
                }
                let salt = random_hex(16);
                let pw = db::hash_password(password, &salt);
                c.execute("INSERT INTO users(username, salt, pw, created) VALUES(?1, ?2, ?3, ?4)", params![&username, &salt, &pw, now_secs()])
                    .map_err(|e| e.to_string())?;
                Ok(true)
            });
            match r {
                Ok(true) => AdminResponse::ok(json!({ "success": true, "message": format!("Đã tạo tài khoản '{}'!", username) })),
                Ok(false) => AdminResponse::status("409 Conflict", json!({ "success": false, "message": format!("Tài khoản '{}' đã tồn tại.", username) })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/user/password") => {
            let username = body.get("username").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let password = body.get("password").and_then(|v| v.as_str()).unwrap_or("");
            if !(4..=128).contains(&password.len()) {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Mật khẩu mới cần 4–128 ký tự." }));
            }
            let r = store.with_conn_mut(|c| {
                let exists: Option<i64> = c.query_row("SELECT 1 FROM users WHERE username=?1", params![&username], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
                if exists.is_none() {
                    return Ok(false);
                }
                let salt = random_hex(16);
                let pw = db::hash_password(password, &salt);
                c.execute("UPDATE users SET salt=?1, pw=?2 WHERE username=?3", params![&salt, &pw, &username]).map_err(|e| e.to_string())?;
                let _ = c.execute("DELETE FROM sessions WHERE username=?1", params![&username]);
                Ok(true)
            });
            match r {
                Ok(true) => AdminResponse::ok(json!({ "success": true, "message": format!("Đã đổi mật khẩu cho '{}'.", username) })),
                Ok(false) => AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy tài khoản." })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/user/toggle-delete") => {
            let username = body.get("username").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let del = if body.get("deleted").and_then(|v| v.as_bool()).unwrap_or(false) { 1i64 } else { 0i64 };
            let r = store.with_conn_mut(|c| {
                let _ = c.execute(
                    "CREATE TABLE IF NOT EXISTS admin_account_deleted_v1 (username TEXT PRIMARY KEY, profile_id INTEGER, deleted INTEGER NOT NULL, changed_at INTEGER NOT NULL, request_id TEXT)",
                    [],
                );
                let row: Option<(String, Option<i64>)> = c
                    .query_row("SELECT u.username, c.profile_id FROM users u LEFT JOIN characters c ON c.username=u.username WHERE u.username=?1", params![&username], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()
                    .map_err(|e| e.to_string())?;
                let Some((_, pid)) = row else {
                    return Ok(false);
                };
                let now = now_secs();
                let req_id = format!("ac-{}", now);
                c.execute(
                    "INSERT INTO admin_account_deleted_v1(username, profile_id, deleted, changed_at, request_id)
                     VALUES(?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(username) DO UPDATE SET deleted=excluded.deleted, changed_at=excluded.changed_at, request_id=excluded.request_id",
                    params![&username, pid, del, now, req_id],
                ).map_err(|e| e.to_string())?;
                if del != 0 {
                    let _ = c.execute("DELETE FROM sessions WHERE username=?1", params![&username]);
                }
                Ok(true)
            });
            match r {
                Ok(true) => AdminResponse::ok(json!({
                    "success": true,
                    "message": format!("Đã {} tài khoản '{}'.", if del != 0 { "khóa (xóa mềm)" } else { "khôi phục" }, username)
                })),
                Ok(false) => AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy tài khoản." })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/user/edit-profile") => {
            let username = body.get("username").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let r = store.with_conn_mut(|c| {
                let row: Option<(i64, String)> = c
                    .query_row(
                        "SELECT c.profile_id, w.state FROM characters c JOIN worlds w ON w.profile_id=c.profile_id WHERE c.username=?1",
                        params![&username],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?;
                let Some((pid, state_raw)) = row else {
                    return Ok(None);
                };
                let mut st: Value = serde_json::from_str(&state_raw).unwrap_or_else(|_| json!({}));
                if let Some(name) = body.get("name").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                    st["name"] = Value::String(name.chars().take(32).collect());
                }
                if let Some(lvl) = body.get("level").and_then(|v| v.as_i64()) {
                    st["level"] = json!(lvl.clamp(1, 100));
                }
                if let Some(vip) = body.get("vipLevel").and_then(|v| v.as_i64()) {
                    st["vip_level"] = json!(vip.clamp(0, 12));
                }
                if let Some(elo) = body.get("elo").and_then(|v| v.as_i64()) {
                    st["elo"] = json!(elo.clamp(1000, 32767));
                }
                if let Some(ms) = body.get("militaryStar").and_then(|v| v.as_i64()) {
                    st["military_star"] = json!(ms.clamp(0, 999_999));
                }
                c.execute(
                    "UPDATE worlds SET state=?1, updated_ms=?2 WHERE profile_id=?3",
                    params![st.to_string(), now_ms(), pid],
                ).map_err(|e| e.to_string())?;
                let mut cur = py_storage::read_wallet(c, pid as u64).unwrap_or([0; 6]);
                if let Some(v) = body.get("cash").and_then(|v| v.as_i64()) { cur[0] = v.clamp(0, 2_000_000_000); }
                if let Some(v) = body.get("golden").and_then(|v| v.as_i64()) { cur[1] = v.clamp(0, 2_000_000_000); }
                if let Some(v) = body.get("gift").and_then(|v| v.as_i64()) { cur[2] = v.clamp(0, 2_000_000_000); }
                py_storage::write_wallet(c, pid as u64, cur)?;
                let display = st.get("name").and_then(|v| v.as_str()).unwrap_or(&username).to_string();
                Ok(Some((pid as u64, display)))
            });
            match r {
                Ok(Some((pid, display))) => {
                    crate::runtime::push_wallet_sync(store, pid, false);
                    AdminResponse::ok(json!({
                        "success": true,
                        "message": format!("Đã cập nhật & đồng bộ trực tiếp dữ liệu nhân vật '{}'!", display)
                    }))
                }
                Ok(None) => AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Tài khoản này chưa vào game tạo nhân vật." })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/user/delete") | ("POST", "/api/admin-center/users/bulk-delete") => {
            let targets: Vec<String> = if path.ends_with("/bulk-delete") {
                body.get("usernames")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
                    .unwrap_or_default()
            } else {
                body.get("username")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .into_iter()
                    .collect()
            };
            if targets.is_empty() {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Vui lòng chọn ít nhất 1 tài khoản cần xóa." }));
            }
            let deleted = hard_delete_accounts(store, &targets);
            if deleted.is_empty() {
                return AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy tài khoản nào để xóa." }));
            }
            let msg = if deleted.len() == 1 {
                format!("Đã xóa vĩnh viễn tài khoản '{}' và toàn bộ dữ liệu!", deleted[0])
            } else {
                format!("Đã xóa vĩnh viễn {} tài khoản và toàn bộ dữ liệu liên quan!", deleted.len())
            };
            AdminResponse::ok(json!({ "success": true, "deleted": deleted, "count": deleted.len(), "message": msg }))
        }

        ("POST", "/api/admin-center/users/bulk-delete-by-date") => {
            let dry_run = body.get("dryRun").and_then(|v| v.as_bool()).unwrap_or(true);
            let include_never = body.get("includeNeverOnline").and_then(|v| v.as_bool()).unwrap_or(true);
            let before_date = body.get("beforeDate").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let cutoff_ts = if !before_date.is_empty() {
                match parse_ymd_utc(&before_date) {
                    Some(ts) => ts,
                    None => return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Định dạng ngày không hợp lệ (cần YYYY-MM-DD)." })),
                }
            } else if let Some(days) = body.get("inactiveDays").and_then(|v| v.as_i64()) {
                now_secs() - days.max(1) * 86400
            } else {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Vui lòng chọn ngày hoặc số ngày không hoạt động." }));
            };

            let matched = find_inactive_accounts(store, cutoff_ts, include_never);
            if dry_run {
                return AdminResponse::ok(json!({
                    "success": true,
                    "dryRun": true,
                    "cutoffTs": cutoff_ts,
                    "beforeDate": before_date,
                    "includeNeverOnline": include_never,
                    "count": matched.len(),
                    "sample": &matched[..matched.len().min(100)],
                }));
            }
            if matched.is_empty() {
                return AdminResponse::ok(json!({
                    "success": true,
                    "dryRun": false,
                    "count": 0,
                    "deleted": [],
                    "message": "Không có tài khoản nào khớp điều kiện để xóa.",
                }));
            }
            let targets: Vec<String> = matched.iter().filter_map(|m| m.get("username")?.as_str().map(|s| s.to_string())).collect();
            let deleted = hard_delete_accounts(store, &targets);
            AdminResponse::ok(json!({
                "success": true,
                "dryRun": false,
                "count": deleted.len(),
                "deleted": deleted,
                "message": format!("Đã xóa vĩnh viễn {} tài khoản không hoạt động!", deleted.len()),
            }))
        }

        // ── STARTER ──
        ("GET", "/api/admin-center/starter") => {
            let cfg = store.with_conn(|c| Ok(characters::load_starter_config(c))).unwrap_or_else(|_| characters::default_starter_config());
            let catalog = GameCatalog::shared();
            let mut tanks_list: Vec<Value> = catalog
                .tanks
                .values()
                .filter(|t| crate::engine::kits::is_ported(t.tank_id as i64))
                .map(|t| {
                    json!({ "id": t.tank_id, "name": t.name, "icon": tank_icon_url(store, t.tank_id as u64) })
                })
                .collect();
            tanks_list.sort_by_key(|v| v["id"].as_u64().unwrap_or(0));
            AdminResponse::ok(json!({
                "success": true,
                "config": cfg,
                "tanks": tanks_list,
                "skins": [],
                "items": [],
            }))
        }

        ("POST", "/api/admin-center/starter/save") => {
            let norm = characters::normalize_starter_config(&body);
            match store.set_setting(characters::STARTER_KEY, &norm.to_string()) {
                Ok(()) => AdminResponse::ok(json!({
                    "success": true,
                    "config": norm,
                    "message": "Đã lưu cấu hình Tài Khoản Mới mặc định (Tank, Cấp độ, VIP, Vật phẩm)!",
                })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/starter/create-account") => {
            let username = body.get("username").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let password = body.get("password").and_then(|v| v.as_str()).unwrap_or("");
            if !valid_username(&username) {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Tên đăng nhập 3–32 ký tự, không có dấu cách." }));
            }
            if !(4..=128).contains(&password.len()) {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Mật khẩu cần 4–128 ký tự." }));
            }
            let override_cfg = body.get("starter").and_then(|v| v.as_object()).map(|o| {
                let mut m = o.clone();
                m.insert("enabled".to_string(), Value::Bool(true));
                characters::normalize_starter_config(&Value::Object(m))
            });
            let r = store.with_conn_mut(|c| {
                let exists: Option<i64> = c.query_row("SELECT 1 FROM users WHERE username=?1", params![&username], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
                if exists.is_some() {
                    return Ok(None);
                }
                let salt = random_hex(16);
                let pw = db::hash_password(password, &salt);
                c.execute("INSERT INTO users(username, salt, pw, created) VALUES(?1, ?2, ?3, ?4)", params![&username, &salt, &pw, now_secs()])
                    .map_err(|e| e.to_string())?;
                let pid = characters::for_username(c, &username)?;
                if let Some(ov) = &override_cfg {
                    // Apply level/vip/currency overrides from starter payload
                    if let Ok(Some(state_raw)) = c.query_row("SELECT state FROM worlds WHERE profile_id=?1", params![pid as i64], |r| r.get::<_, String>(0)).optional() {
                        if let Ok(mut st) = serde_json::from_str::<Value>(&state_raw) {
                            if let Some(lvl) = ov.get("level").and_then(|v| v.as_i64()) { st["level"] = json!(lvl.clamp(1, 100)); }
                            if let Some(vip) = ov.get("vipLevel").and_then(|v| v.as_i64()) { st["vip_level"] = json!(vip.clamp(0, 12)); }
                            let _ = c.execute("UPDATE worlds SET state=?1, updated_ms=?2 WHERE profile_id=?3", params![st.to_string(), now_ms(), pid as i64]);
                        }
                    }
                    let mut cur = py_storage::read_wallet(c, pid).unwrap_or([0; 6]);
                    if let Some(v) = ov.get("cash").and_then(|v| v.as_i64()) { cur[0] = v.max(0); }
                    if let Some(v) = ov.get("golden").and_then(|v| v.as_i64()) { cur[1] = v.max(0); }
                    if let Some(v) = ov.get("gift").and_then(|v| v.as_i64()) { cur[2] = v.max(0); }
                    let _ = py_storage::write_wallet(c, pid, cur);
                }
                let t_cnt: i64 = c.query_row("SELECT COUNT(*) FROM garage WHERE profile_id=?1", params![pid as i64], |r| r.get(0)).unwrap_or(0);
                Ok(Some((pid, t_cnt)))
            });
            match r {
                Ok(Some((pid, t_cnt))) => AdminResponse::ok(json!({
                    "success": true,
                    "profileId": pid,
                    "tankCount": t_cnt,
                    "message": format!("Đã tạo tài khoản '{}' (ID #{}, {} Tank) kèm đầy đủ cấu hình khởi đầu!", username, pid, t_cnt),
                })),
                Ok(None) => AdminResponse::status("409 Conflict", json!({ "success": false, "message": format!("Tài khoản '{}' đã tồn tại.", username) })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        // ── SHOP MANAGER ──
        ("GET", "/api/admin-center/shop") => {
            let shop = ShopCatalog::shared();
            let (offers, has_backup) = load_shop_offers(Some(store));
            let (cosmetics, cosmetic_has_backup) = load_cosmetic_shop_items(Some(store));
            let sample_price = cosmetics
                .first()
                .and_then(|c| c.get("price").and_then(|v| v.as_i64()))
                .unwrap_or(100);
            AdminResponse::ok(json!({
                "success": true,
                "tabs": shop.raw_tabs,
                "offers": offers,
                "cosmetics": cosmetics,
                "boxesCount": 0,
                "hasBackup": has_backup,
                "cosmeticHasBackup": cosmetic_has_backup,
                "cosmeticCount": cosmetics.len(),
                "cosmeticPrice": sample_price,
            }))
        }

        ("POST", "/api/admin-center/shop/cosmetic/update") => {
            let item_id = body.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0);
            if item_id == 0 {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Thiếu mã vật phẩm thời trang/trang trí." }));
            }
            let Some(base) = base_cosmetic_catalog().iter().find(|b| b.get("itemId").and_then(|v| v.as_u64()) == Some(item_id)) else {
                return AdminResponse::status("404 Not Found", json!({ "success": false, "message": format!("Không tìm thấy vật phẩm #{}.", item_id) }));
            };
            let mut overrides = load_cosmetic_overrides(Some(store));
            let key = item_id.to_string();
            let entry = overrides
                .entry(key)
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .expect("object");
            entry.remove("deleted");
            if let Some(n) = body.get("name").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                entry.insert("name".into(), json!(n.chars().take(80).collect::<String>()));
            }
            if let Some(pr) = body.get("price").and_then(|v| v.as_i64()) {
                entry.insert("price".into(), json!(pr.clamp(0, 999_999_999)));
            }
            if let Some(ct) = body.get("coinType").and_then(|v| v.as_u64()).filter(|c| matches!(c, 1 | 2 | 3)) {
                entry.insert("coinType".into(), json!(ct));
            }
            if let Some(av) = body.get("available").and_then(|v| v.as_bool()) {
                entry.insert("available".into(), json!(av));
            }
            let name = entry
                .get("name")
                .and_then(|v| v.as_str())
                .or_else(|| base.get("name").and_then(|v| v.as_str()))
                .unwrap_or("Vật phẩm")
                .to_string();
            let _ = save_cosmetic_overrides(store, &overrides);
            AdminResponse::ok(json!({
                "success": true,
                "message": format!("Đã cập nhật '{}'!", name),
            }))
        }

        ("POST", "/api/admin-center/shop/cosmetic/bulk") => {
            let id_set: Option<HashSet<u64>> = body
                .get("itemIds")
                .and_then(|v| v.as_array())
                .filter(|a| !a.is_empty())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_u64().or_else(|| x.as_str()?.parse().ok()))
                        .collect()
                });
            let ctype_filter = body.get("containerType").and_then(|v| v.as_u64());
            let new_coin = body
                .get("coinType")
                .and_then(|v| v.as_u64())
                .filter(|c| matches!(c, 1 | 2 | 3));
            let new_price = body
                .get("price")
                .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
                .map(|p| p.clamp(0, 999_999_999));
            let new_avail = body.get("available").and_then(|v| v.as_bool());
            let discount_pct = body
                .get("discountPercent")
                .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
                .map(|p| p.clamp(0, 95));
            let do_delete = body.get("delete").and_then(|v| v.as_bool()) == Some(true);

            let mut overrides = load_cosmetic_overrides(Some(store));
            let mut changed = 0usize;
            for base in base_cosmetic_catalog() {
                let iid = base.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0);
                let ct = base.get("containerType").and_then(|v| v.as_u64()).unwrap_or(0);
                if iid == 0 {
                    continue;
                }
                if let Some(ref set) = id_set {
                    if !set.contains(&iid) {
                        continue;
                    }
                } else if let Some(tf) = ctype_filter {
                    if ct != tf {
                        continue;
                    }
                }
                let key = iid.to_string();
                let already_deleted = overrides
                    .get(&key)
                    .and_then(|v| v.get("deleted"))
                    .and_then(|v| v.as_bool())
                    == Some(true);
                if already_deleted {
                    continue;
                }
                let entry = overrides
                    .entry(key)
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .expect("object");
                if do_delete {
                    entry.insert("deleted".into(), json!(true));
                    entry.insert("available".into(), json!(false));
                } else {
                    if let Some(c) = new_coin {
                        entry.insert("coinType".into(), json!(c));
                    }
                    if let Some(p) = new_price {
                        entry.insert("price".into(), json!(p));
                    } else if let Some(pct) = discount_pct {
                        let base_p = base.get("price").and_then(|v| v.as_i64()).unwrap_or(100);
                        let disc_p = if pct <= 0 {
                            base_p
                        } else {
                            ((base_p * (100 - pct)) / 100).max(1)
                        };
                        entry.insert("price".into(), json!(disc_p));
                    }
                    if let Some(av) = new_avail {
                        entry.insert("available".into(), json!(av));
                    }
                }
                changed += 1;
            }
            if changed == 0 {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Không có vật phẩm nào phù hợp." }));
            }
            let _ = save_cosmetic_overrides(store, &overrides);
            let msg = if do_delete {
                format!("Đã xóa nhanh {} món Thời trang / Trang trí khỏi Shop!", changed)
            } else if let Some(pct) = discount_pct {
                format!("Đã áp dụng giảm giá -{}% cho {} món Thời trang / Trang trí!", pct, changed)
            } else {
                format!("Đã cập nhật {} món Thời trang / Trang trí!", changed)
            };
            AdminResponse::ok(json!({ "success": true, "changed": changed, "message": msg }))
        }

        ("POST", "/api/admin-center/shop/cosmetic/restore") => {
            let _ = store.set_setting(ADMIN_COSMETIC_SHOP_SETTING, "{}");
            AdminResponse::ok(json!({
                "success": true,
                "message": "Đã khôi phục toàn bộ 65 món Thời trang & Trang trí về giá gốc!",
            }))
        }

        ("GET", "/api/admin-center/shop/grantable") => {
            let catalog = GameCatalog::shared();
            let shop_cat = ShopCatalog::shared();
            let (offers, _) = load_shop_offers(Some(store));
            let in_shop: HashSet<String> = offers
                .iter()
                .map(|o| {
                    let p = if o.get("grantKind").and_then(|v| v.as_str()) == Some("tank") { "tank" } else { "item" };
                    format!("{}:{}", p, o.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0))
                })
                .collect();
            let cosmetic_ov = load_cosmetic_overrides(Some(store));
            let box_mode_ov: serde_json::Map<String, Value> = store
                .get_setting("admin_box_mode_overrides")
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();

            let mut items_out = Vec::new();
            let mut counts: HashMap<&str, usize> = HashMap::new();
            let mut seen_items: HashSet<u64> = HashSet::new();

            // 0. Trứng Tank Ngẫu Nhiên (2019999 - cấu hình danh sách trong Admin)
            {
                let mid = crate::gacha::MYSTERY_TANK_EGG_ID as u64;
                seen_items.insert(mid);
                let pool_len = crate::gacha::load_mystery_egg_pool(store).len();
                *counts.entry("tank_egg").or_insert(0) += 1;
                items_out.push(json!({
                    "key": format!("egg:{}", mid),
                    "grantKind": "item",
                    "itemId": mid,
                    "category": "tank_egg",
                    "categoryLabel": "🥚 Trứng Tank",
                    "name": "Trứng Tank Ngẫu Nhiên",
                    "description": format!("Mở nhận ngẫu nhiên 1 quả Trứng Tank từ {} loại đã chọn trong mục Trứng Ngẫu Nhiên.", pool_len),
                    "defaultTab": 1,
                    "unique": false,
                    "maxQuantity": 999,
                    "container": 2,
                    "rewardTankId": 0,
                    "rewardTankName": "Ngẫu nhiên (Admin)",
                    "boxMode": "random",
                    "iconUrl": "/login_override/icons/mystery_tank_egg.png",
                    "inShop": in_shop.contains(&format!("item:{}", mid)),
                }));
            }

            // 0a. Vé Quay 777 & Phiếu Đổi Skin
            for (sid, sname, sdesc, scont, sicon) in [
                (
                    crate::chill_event::CHILL_TICKET_ITEM_ID,
                    "Vé Quay 777",
                    "Vé dùng để quay Sự Kiện Vòng Quay Ô Vuông 777 (100% trúng quà).",
                    2u64,
                    "/login_override/icons/chill_ticket.png",
                ),
                (
                    3000151u64,
                    "Phiếu Đổi Skin Tank",
                    "Dùng để đổi Skin Tank hạng A / S / SS trong Gara.",
                    3u64,
                    "/login_override/icons/skin_ticket_ss.png",
                ),
                (
                    3000952u64,
                    "Phiếu Đổi Skin Cao Cấp (SSS)",
                    "Dùng để đổi Skin Tank hạng SSS trong Gara.",
                    3u64,
                    "/login_override/icons/skin_ticket_sss.png",
                ),
            ] {
                seen_items.insert(sid);
                *counts.entry("material").or_insert(0) += 1;
                items_out.push(json!({
                    "key": format!("item:{}", sid),
                    "grantKind": "item",
                    "itemId": sid,
                    "category": "material",
                    "categoryLabel": "🎟️ Vé / Sự kiện",
                    "name": sname,
                    "description": sdesc,
                    "defaultTab": 2,
                    "unique": false,
                    "maxQuantity": 9999,
                    "container": scont,
                    "iconUrl": sicon,
                    "inShop": in_shop.contains(&format!("item:{}", sid)),
                }));
            }

            // 0b. Custom halos
            for (hid, hname, hdesc) in [
                (
                    5500012u64,
                    "Vòng Sáng Pha Lê",
                    "Tinh thể xanh lam, bọt nước và ánh sao lấp lánh trên vành sáng pha lê.",
                ),
                (
                    5500013u64,
                    "Vòng Sáng Thiên Dực",
                    "Đôi cánh vàng ôm lấy tinh thạch, mây trắng và quỹ đạo ánh sáng.",
                ),
                (
                    5500014u64,
                    "Vòng Sáng Ngân Hà",
                    "Hành tinh tím hồng và những dải sao xanh chuyển động giữa ngân hà.",
                ),
            ] {
                seen_items.insert(hid);
                *counts.entry("decoration").or_insert(0) += 1;
                items_out.push(json!({
                    "key": format!("item:{}", hid),
                    "grantKind": "item",
                    "itemId": hid,
                    "category": "decoration",
                    "categoryLabel": "🖼️ Trang trí",
                    "name": hname,
                    "description": hdesc,
                    "defaultTab": 4,
                    "unique": true,
                    "maxQuantity": 1,
                    "container": 9,
                    "iconUrl": format!("/login_override/icons/halo_{}.png", hid),
                    "inShop": in_shop.contains(&format!("item:{}", hid)),
                }));
            }

            // 1. Trứng Tank & Rương / Trứng khác from ShopCatalog::raw_boxes
            let mut box_entries: Vec<(u64, &Value)> = shop_cat
                .raw_boxes
                .iter()
                .filter_map(|(k, v)| k.parse::<u64>().ok().map(|id| (id, v)))
                .collect();
            box_entries.sort_by_key(|(id, _)| *id);
            for (bid, bval) in box_entries {
                seen_items.insert(bid);
                let reward_tank_id = bval
                    .get("main_rewards")
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .chain(
                        bval.get("fixed_rewards")
                            .and_then(|v| v.as_array())
                            .into_iter()
                            .flatten(),
                    )
                    .find_map(|rw| {
                        if rw.get("kind").and_then(|k| k.as_str()) == Some("tank") {
                            rw.get("id").and_then(|id| id.as_u64())
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);
                let bname = bval
                    .get("name")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("Rương #{}", bid));
                let cur_mode = box_mode_ov
                    .get(&bid.to_string())
                    .and_then(|v| v.as_str())
                    .or_else(|| bval.get("mode").and_then(|v| v.as_str()))
                    .unwrap_or("random");
                let mut icon_u = item_icon_url(store, bid);
                if icon_u.is_empty() && reward_tank_id > 0 {
                    icon_u = tank_icon_url(store, reward_tank_id);
                }
                let in_s = in_shop.contains(&format!("item:{}", bid));
                if reward_tank_id > 0 {
                    let tname = catalog
                        .tanks
                        .get(&(reward_tank_id as u32))
                        .map(|t| t.name.clone())
                        .unwrap_or_else(|| DbStore::tank_display_name(reward_tank_id as u32));
                    let desc = if cur_mode == "fixed" {
                        format!("Mở 1 trứng: 100% nhận ngay Tank vĩnh viễn {}.", tname)
                    } else {
                        format!("Mở 1 trứng: 10% nhận Tank vĩnh viễn {}; 90% nhận nguyên liệu nâng cấp tank.", tname)
                    };
                    *counts.entry("tank_egg").or_insert(0) += 1;
                    items_out.push(json!({
                        "key": format!("egg:{}", bid),
                        "grantKind": "egg",
                        "itemId": bid,
                        "category": "tank_egg",
                        "categoryLabel": "🥚 Trứng Tank",
                        "name": bname,
                        "description": desc,
                        "defaultTab": 1,
                        "unique": false,
                        "maxQuantity": 999,
                        "container": 2,
                        "rewardTankId": reward_tank_id,
                        "rewardTankName": tname,
                        "boxMode": cur_mode,
                        "iconUrl": icon_u,
                        "inShop": in_s,
                    }));
                } else {
                    *counts.entry("box").or_insert(0) += 1;
                    items_out.push(json!({
                        "key": format!("box:{}", bid),
                        "grantKind": "item",
                        "itemId": bid,
                        "category": "box",
                        "categoryLabel": "🎁 Rương / Trứng khác",
                        "name": bname,
                        "description": bval.get("description").and_then(|v| v.as_str()).unwrap_or("Mở trong Túi Đồ để nhận quà."),
                        "defaultTab": 4,
                        "unique": false,
                        "maxQuantity": 999,
                        "container": 2,
                        "iconUrl": icon_u,
                        "inShop": in_s,
                    }));
                }
            }

            // 2. Thời trang (containerType=4) & Trang trí (containerType=7) from base_cosmetic_catalog
            for c in base_cosmetic_catalog() {
                let iid = c.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0);
                if iid == 0 {
                    continue;
                }
                seen_items.insert(iid);
                let ct = c.get("containerType").and_then(|v| v.as_u64()).unwrap_or(4);
                let (cat, lbl) = if ct == 7 {
                    ("decoration", "🖼️ Trang trí")
                } else {
                    ("avatar", "👗 Thời trang")
                };
                let ov = cosmetic_ov.get(&iid.to_string()).and_then(|v| v.as_object());
                let is_deleted = ov
                    .and_then(|m| m.get("deleted"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let cname = ov
                    .and_then(|m| m.get("name"))
                    .and_then(|v| v.as_str())
                    .or_else(|| c.get("name").and_then(|v| v.as_str()))
                    .unwrap_or("Trang phục");
                let cprice = ov
                    .and_then(|m| m.get("price"))
                    .and_then(|v| v.as_i64())
                    .or_else(|| c.get("price").and_then(|v| v.as_i64()))
                    .unwrap_or(100);
                let ccoin = ov
                    .and_then(|m| m.get("coinType"))
                    .and_then(|v| v.as_u64())
                    .or_else(|| c.get("coinType").and_then(|v| v.as_u64()))
                    .unwrap_or(2);
                let icon_u = c
                    .get("icon")
                    .and_then(|ic| ic.get("url"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("");
                *counts.entry(cat).or_insert(0) += 1;
                items_out.push(json!({
                    "key": format!("cosmetic:{}", iid),
                    "grantKind": "cosmetic",
                    "itemId": iid,
                    "category": cat,
                    "categoryLabel": lbl,
                    "name": cname,
                    "description": c.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                    "defaultTab": 4,
                    "defaultPrice": cprice,
                    "defaultCoinType": ccoin,
                    "unique": true,
                    "maxQuantity": 1,
                    "container": ct,
                    "iconUrl": icon_u,
                    "inShop": !is_deleted,
                }));
            }

            // 3. Tanks
            let mut tanks: Vec<_> = catalog.tanks.values().collect();
            tanks.sort_by_key(|t| t.tank_id);
            for t in tanks {
                let key = format!("tank:{}", t.tank_id);
                *counts.entry("tank").or_insert(0) += 1;
                items_out.push(json!({
                    "key": key,
                    "grantKind": "tank",
                    "itemId": t.tank_id,
                    "category": "tank",
                    "categoryLabel": "Tank",
                    "name": t.name,
                    "description": format!("Tank {}", t.name),
                    "defaultTab": 2,
                    "unique": true,
                    "maxQuantity": 1,
                    "container": 0,
                    "iconUrl": tank_icon_url(store, t.tank_id as u64),
                    "inShop": in_shop.contains(&key),
                }));
            }

            // 4. Skin Tank / Nguyên liệu / Vật phẩm / Trợ thủ from ShopCatalog::offers
            for o in &shop_cat.offers {
                if o.grant_kind == "tank" || !seen_items.insert(o.item_id) {
                    continue;
                }
                let (cat, lbl, dtab) = match o.tab {
                    7 => ("skin", "Skin Tank", 7),
                    5 => ("material", "Nguyên liệu", 5),
                    6 => ("helper", "Trợ thủ", 6),
                    _ => ("item", "Vật phẩm", 4),
                };
                let key = format!("item:{}", o.item_id);
                *counts.entry(cat).or_insert(0) += 1;
                items_out.push(json!({
                    "key": key,
                    "grantKind": if cat == "skin" { "skin" } else { "item" },
                    "itemId": o.item_id,
                    "category": cat,
                    "categoryLabel": lbl,
                    "name": o.name,
                    "description": o.description,
                    "defaultTab": dtab,
                    "unique": false,
                    "maxQuantity": o.max_count.max(1),
                    "container": o.container_type,
                    "iconUrl": item_icon_url(store, o.item_id as u64),
                    "inShop": in_shop.contains(&key),
                }));
            }
            AdminResponse::ok(json!({
                "success": true,
                "items": items_out,
                "categories": [
                    {"id": "tank_egg", "label": "🥚 Trứng Tank", "count": counts.get("tank_egg").copied().unwrap_or(0)},
                    {"id": "tank", "label": "Tank", "count": counts.get("tank").copied().unwrap_or(0)},
                    {"id": "skin", "label": "Skin Tank", "count": counts.get("skin").copied().unwrap_or(0)},
                    {"id": "avatar", "label": "👗 Thời trang", "count": counts.get("avatar").copied().unwrap_or(0)},
                    {"id": "decoration", "label": "🖼️ Trang trí", "count": counts.get("decoration").copied().unwrap_or(0)},
                    {"id": "box", "label": "🎁 Rương / Trứng khác", "count": counts.get("box").copied().unwrap_or(0)},
                    {"id": "material", "label": "Nguyên liệu", "count": counts.get("material").copied().unwrap_or(0)},
                    {"id": "item", "label": "Vật phẩm", "count": counts.get("item").copied().unwrap_or(0)},
                    {"id": "helper", "label": "Trợ thủ", "count": counts.get("helper").copied().unwrap_or(0)},
                ],
            }))
        }

        ("POST", "/api/admin-center/shop/add") => {
            let item_id = body.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0);
            let tab = body.get("tab").and_then(|v| v.as_u64()).unwrap_or(4);
            let price = body.get("price").and_then(|v| v.as_i64()).unwrap_or(0);
            let coin_type = body.get("coinType").and_then(|v| v.as_u64()).unwrap_or(1);
            let qty = body.get("quantity").and_then(|v| v.as_i64()).unwrap_or(1).clamp(1, 999);
            let raw_grant_kind = body.get("grantKind").and_then(|v| v.as_str()).unwrap_or("item");
            if item_id == 0 {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Vui lòng chọn vật phẩm hoặc Tank hợp lệ." }));
            }
            if price <= 0 {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Giá bán phải lớn hơn 0." }));
            }
            if !matches!(coin_type, 1 | 2 | 3) {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Loại tiền tệ không hợp lệ." }));
            }
            // Cosmetic items (Thời trang / Trang trí) live in the dedicated cosmetic shop (gt=3/8)
            if raw_grant_kind == "cosmetic"
                || base_cosmetic_catalog().iter().any(|c| c.get("itemId").and_then(|v| v.as_u64()) == Some(item_id))
            {
                let Some(base) = base_cosmetic_catalog().iter().find(|c| c.get("itemId").and_then(|v| v.as_u64()) == Some(item_id)) else {
                    return AdminResponse::status("404 Not Found", json!({ "success": false, "message": format!("Không tìm thấy Thời trang / Trang trí #{}.", item_id) }));
                };
                let mut overrides = load_cosmetic_overrides(Some(store));
                let entry = overrides
                    .entry(item_id.to_string())
                    .or_insert_with(|| json!({}));
                let name = body
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .or_else(|| base.get("name").and_then(|v| v.as_str()))
                    .unwrap_or("Thời trang")
                    .to_string();
                if let Some(m) = entry.as_object_mut() {
                    m.insert("deleted".to_string(), json!(false));
                    m.insert("available".to_string(), json!(true));
                    m.insert("price".to_string(), json!(price));
                    m.insert("coinType".to_string(), json!(coin_type));
                    m.insert("name".to_string(), json!(name));
                }
                return match save_cosmetic_overrides(store, &overrides) {
                    Ok(()) => AdminResponse::ok(json!({
                        "success": true,
                        "message": format!("Đã mở bán '{}' (#{}) trong mục Thời trang / Trang trí!", name, item_id),
                    })),
                    Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
                };
            }
            if !matches!(tab, 1 | 2 | 4 | 5 | 6 | 7) {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Tab cửa hàng không hợp lệ." }));
            }
            if raw_grant_kind == "egg" {
                if let Some(bm) = body.get("boxMode").and_then(|v| v.as_str()).filter(|m| *m == "fixed" || *m == "random") {
                    let mut bm_map: serde_json::Map<String, Value> = store
                        .get_setting("admin_box_mode_overrides")
                        .ok()
                        .flatten()
                        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                        .and_then(|v| v.as_object().cloned())
                        .unwrap_or_default();
                    bm_map.insert(item_id.to_string(), json!(bm));
                    let _ = store.set_setting("admin_box_mode_overrides", &Value::Object(bm_map).to_string());
                }
            }
            let (mut offers, _) = load_shop_offers(Some(store));
            let next_gid = offers.iter().filter_map(|o| o.get("goodsId")?.as_u64()).max().unwrap_or(999_000_000).max(999_000_000) + 1;
            let grant_kind = if raw_grant_kind == "egg" { "item".to_string() } else { raw_grant_kind.to_string() };
            let name = body.get("name").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or("Vật phẩm mới").to_string();
            let mut payments = vec![json!({"key": "primary", "coinType": coin_type, "price": price, "quantity": qty})];
            let alt_price = body.get("altPrice").and_then(|v| v.as_i64()).unwrap_or(0);
            let alt_coin = body.get("altCoinType").and_then(|v| v.as_u64()).unwrap_or(0);
            if alt_price > 0 && matches!(alt_coin, 1 | 2 | 3) && alt_coin != coin_type {
                payments.push(json!({"key": "alternate", "coinType": alt_coin, "price": alt_price, "quantity": qty}));
            }
            let can_gift = coin_type == 3 || alt_coin == 3;
            let mut icon_u = if grant_kind == "tank" {
                tank_icon_url(store, item_id)
            } else {
                item_icon_url(store, item_id)
            };
            if icon_u.is_empty() {
                if let Some(rtid) = body.get("rewardTankId").and_then(|v| v.as_u64()).filter(|&x| x > 0) {
                    icon_u = tank_icon_url(store, rtid);
                }
            }
            let resolved_ct = if grant_kind == "tank" {
                0u64
            } else if grant_kind == "skin" {
                6u64
            } else {
                let fb = body.get("containerType").and_then(|v| v.as_u64()).filter(|&c| c > 0).unwrap_or(2) as u32;
                store.with_conn(|c| Ok(crate::py_storage::canonical_item_container(c, item_id, fb))).unwrap_or(fb) as u64
            };
            let offer = json!({
                "goodsId": next_gid,
                "itemId": item_id,
                "tab": tab,
                "grantKind": grant_kind,
                "name": name,
                "description": body.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                "containerType": resolved_ct,
                "maxCount": if grant_kind == "tank" { 1 } else { body.get("maxCount").and_then(|v| v.as_i64()).unwrap_or(999).max(1) },
                "payments": payments,
                "icon": icon_object_for_url(&icon_u),
                "canUseGift": can_gift,
                "autoUse": false,
                "available": true,
            });
            offers.insert(0, offer.clone());
            match save_shop_offers(store, &offers) {
                Ok(()) => AdminResponse::ok(json!({
                    "success": true,
                    "offer": offer,
                    "message": format!("Đã thêm '{}' (Goods #{}) vào Cửa Hàng!", name, next_gid),
                })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/shop/bulk-add") => {
            let Some(raw_items) = body.get("items").and_then(|v| v.as_array()).filter(|a| !a.is_empty()) else {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Vui lòng chọn ít nhất 1 vật phẩm để thêm." }));
            };
            let tab = body.get("tab").and_then(|v| v.as_u64()).unwrap_or(4);
            let price = body.get("price").and_then(|v| v.as_i64()).unwrap_or(0);
            let coin_type = body.get("coinType").and_then(|v| v.as_u64()).unwrap_or(1);
            let qty = body.get("quantity").and_then(|v| v.as_i64()).unwrap_or(1).clamp(1, 999);
            if !matches!(tab, 1 | 2 | 4 | 5 | 6 | 7) || price <= 0 || !matches!(coin_type, 1 | 2 | 3) {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Thông số giá / tab / tiền tệ không hợp lệ." }));
            }
            let skip_existing = body.get("skipExisting").and_then(|v| v.as_bool()).unwrap_or(true);
            let use_default_tab = body.get("useDefaultTab").and_then(|v| v.as_bool()).unwrap_or(false);
            let box_mode_req = body.get("boxMode").and_then(|v| v.as_str()).filter(|m| *m == "fixed" || *m == "random");
            let (mut offers, _) = load_shop_offers(Some(store));
            let mut in_shop: HashSet<String> = offers.iter().map(|o| {
                let p = if o.get("grantKind").and_then(|v| v.as_str()) == Some("tank") { "tank" } else { "item" };
                format!("{}:{}", p, o.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0))
            }).collect();
            let mut cosmetic_ov = load_cosmetic_overrides(Some(store));
            let mut cosmetic_touched = false;
            let mut bm_map: serde_json::Map<String, Value> = store
                .get_setting("admin_box_mode_overrides")
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            let mut bm_touched = false;
            let mut next_gid = offers.iter().filter_map(|o| o.get("goodsId")?.as_u64()).max().unwrap_or(999_000_000).max(999_000_000) + 1;
            let (mut added, mut skipped, mut failed) = (0usize, 0usize, 0usize);
            for entry in raw_items.iter().take(500) {
                let item_id = entry.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0);
                if item_id == 0 { failed += 1; continue; }
                let raw_gk = entry.get("grantKind").and_then(|v| v.as_str()).unwrap_or("item");
                if raw_gk == "cosmetic" {
                    let cur_deleted = cosmetic_ov
                        .get(&item_id.to_string())
                        .and_then(|v| v.get("deleted"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if skip_existing && !cur_deleted {
                        skipped += 1;
                        continue;
                    }
                    let obj = cosmetic_ov
                        .entry(item_id.to_string())
                        .or_insert_with(|| json!({}));
                    if let Some(m) = obj.as_object_mut() {
                        m.insert("deleted".to_string(), json!(false));
                        m.insert("available".to_string(), json!(true));
                        m.insert("price".to_string(), json!(price));
                        m.insert("coinType".to_string(), json!(coin_type));
                    }
                    cosmetic_touched = true;
                    added += 1;
                    continue;
                }
                let gk = if raw_gk == "egg" { "item" } else { raw_gk };
                let key = format!("{}:{}", if gk == "tank" { "tank" } else { "item" }, item_id);
                if skip_existing && in_shop.contains(&key) { skipped += 1; continue; }
                if raw_gk == "egg" {
                    if let Some(bm) = box_mode_req {
                        bm_map.insert(item_id.to_string(), json!(bm));
                        bm_touched = true;
                    }
                }
                let item_tab = if use_default_tab {
                    let dt = entry.get("defaultTab").and_then(|v| v.as_u64()).unwrap_or(tab);
                    if matches!(dt, 1 | 2 | 4 | 5 | 6 | 7) { dt } else { tab }
                } else { tab };
                let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("Vật phẩm").to_string();
                let mut icon_u = if gk == "tank" {
                    tank_icon_url(store, item_id)
                } else {
                    item_icon_url(store, item_id)
                };
                if icon_u.is_empty() {
                    if let Some(rtid) = entry.get("rewardTankId").and_then(|v| v.as_u64()).filter(|&x| x > 0) {
                        icon_u = tank_icon_url(store, rtid);
                    }
                }
                let resolved_ct = if gk == "tank" {
                    0u64
                } else if gk == "skin" {
                    6u64
                } else {
                    let fb = entry.get("container").and_then(|v| v.as_u64()).filter(|&c| c > 0).unwrap_or(2) as u32;
                    store.with_conn(|c| Ok(crate::py_storage::canonical_item_container(c, item_id, fb))).unwrap_or(fb) as u64
                };
                let offer = json!({
                    "goodsId": next_gid,
                    "itemId": item_id,
                    "tab": item_tab,
                    "grantKind": gk,
                    "name": name,
                    "description": entry.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                    "containerType": resolved_ct,
                    "maxCount": if gk == "tank" { 1 } else { 999 },
                    "payments": [{"key": "primary", "coinType": coin_type, "price": price, "quantity": if gk == "tank" { 1 } else { qty }}],
                    "icon": icon_object_for_url(&icon_u),
                    "canUseGift": coin_type == 3,
                    "autoUse": false,
                    "available": true,
                });
                next_gid += 1;
                offers.insert(0, offer);
                in_shop.insert(key);
                added += 1;
            }
            if added > 0 {
                let _ = save_shop_offers(store, &offers);
            }
            if cosmetic_touched {
                let _ = save_cosmetic_overrides(store, &cosmetic_ov);
            }
            if bm_touched {
                let _ = store.set_setting("admin_box_mode_overrides", &Value::Object(bm_map).to_string());
            }
            AdminResponse::ok(json!({
                "success": true,
                "addedCount": added,
                "skippedCount": skipped,
                "failedCount": failed,
                "message": format!("Đã thêm nhanh {} vật phẩm vào Shop!", added),
            }))
        }

        ("POST", "/api/admin-center/shop/update") => {
            let goods_id = body.get("goodsId").and_then(|v| v.as_u64()).unwrap_or(0);
            let (mut offers, _) = load_shop_offers(Some(store));
            let Some(target) = offers.iter_mut().find(|o| o.get("goodsId").and_then(|v| v.as_u64()) == Some(goods_id)) else {
                return AdminResponse::status("404 Not Found", json!({ "success": false, "message": format!("Không tìm thấy sản phẩm #{}.", goods_id) }));
            };
            if let Some(n) = body.get("name").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                target["name"] = Value::String(n.chars().take(80).collect());
            }
            if let Some(d) = body.get("description").and_then(|v| v.as_str()) {
                target["description"] = Value::String(d.trim().chars().take(240).collect());
            }
            if let Some(t) = body.get("tab").and_then(|v| v.as_u64()) {
                target["tab"] = json!(t);
            }
            if let Some(av) = body.get("available").and_then(|v| v.as_bool()) {
                target["available"] = json!(av);
            }
            if body.get("price").is_some() || body.get("coinType").is_some() || body.get("quantity").is_some() {
                if target.get("payments").and_then(|v| v.as_array()).map_or(true, |a| a.is_empty()) {
                    target["payments"] = json!([{"key": "primary", "coinType": 1, "price": 100, "quantity": 1}]);
                }
                if let Some(p0) = target.get_mut("payments").and_then(|v| v.as_array_mut()).and_then(|a| a.get_mut(0)) {
                    if let Some(pr) = body.get("price").and_then(|v| v.as_i64()) {
                        p0["price"] = json!(pr.clamp(1, 999_999_999));
                    }
                    if let Some(ct) = body.get("coinType").and_then(|v| v.as_u64()).filter(|c| matches!(c, 1 | 2 | 3)) {
                        p0["coinType"] = json!(ct);
                    }
                    if let Some(q) = body.get("quantity").and_then(|v| v.as_i64()) {
                        p0["quantity"] = json!(q.clamp(1, 999));
                    }
                }
                let can_gift = target.get("payments").and_then(|v| v.as_array()).map_or(false, |a| {
                    a.iter().any(|p| p.get("coinType").and_then(|v| v.as_u64()) == Some(3))
                });
                target["canUseGift"] = json!(can_gift);
            }
            let updated = target.clone();
            let name = updated.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let _ = save_shop_offers(store, &offers);
            AdminResponse::ok(json!({ "success": true, "message": format!("Đã cập nhật sản phẩm '{}'!", name), "offer": updated }))
        }

        ("POST", "/api/admin-center/shop/remove") => {
            let goods_id = body.get("goodsId").and_then(|v| v.as_u64()).unwrap_or(0);
            let (mut offers, _) = load_shop_offers(Some(store));
            let Some(pos) = offers.iter().position(|o| o.get("goodsId").and_then(|v| v.as_u64()) == Some(goods_id)) else {
                return AdminResponse::status("404 Not Found", json!({ "success": false, "message": format!("Không tìm thấy sản phẩm #{}.", goods_id) }));
            };
            let removed = offers.remove(pos);
            let _ = save_shop_offers(store, &offers);
            let name = removed.get("name").and_then(|v| v.as_str()).unwrap_or("");
            AdminResponse::ok(json!({
                "success": true,
                "removedGoodsId": goods_id,
                "message": format!("Đã xóa '{}' khỏi Cửa Hàng!", name),
            }))
        }

        ("POST", "/api/admin-center/shop/bulk-remove") => {
            let id_set: HashSet<u64> = body
                .get("goodsIds")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_u64().or_else(|| x.as_str()?.parse().ok()))
                        .collect()
                })
                .unwrap_or_default();
            if id_set.is_empty() {
                return AdminResponse::status(
                    "400 Bad Request",
                    json!({ "success": false, "message": "Chưa chọn vật phẩm nào để xóa." }),
                );
            }
            let (mut offers, _) = load_shop_offers(Some(store));
            let before = offers.len();
            offers.retain(|o| {
                let gid = o.get("goodsId").and_then(|v| v.as_u64()).unwrap_or(0);
                !id_set.contains(&gid)
            });
            let removed_count = before.saturating_sub(offers.len());
            if removed_count == 0 {
                return AdminResponse::status(
                    "404 Not Found",
                    json!({ "success": false, "message": "Không tìm thấy sản phẩm nào khớp để xóa." }),
                );
            }
            let _ = save_shop_offers(store, &offers);
            AdminResponse::ok(json!({
                "success": true,
                "removedCount": removed_count,
                "message": format!("Đã xóa nhanh {} vật phẩm khỏi Cửa Hàng!", removed_count),
            }))
        }

        ("POST", "/api/admin-center/shop/bulk-currency") => {
            let coin_type = body.get("coinType").and_then(|v| v.as_u64()).unwrap_or(0);
            if !matches!(coin_type, 1 | 2 | 3) {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Loại tiền tệ không hợp lệ (1=Xu, 2=Bạc, 3=Xu Khóa)." }));
            }
            let id_set: Option<HashSet<u64>> = body.get("goodsIds").and_then(|v| v.as_array()).filter(|a| !a.is_empty()).map(|a| {
                a.iter().filter_map(|x| x.as_u64().or_else(|| x.as_str()?.parse().ok())).collect()
            });
            let tab_filter = body.get("tab").and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()));
            let new_price = body.get("price").and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok())).map(|p| p.clamp(1, 999_999_999));
            let (mut offers, _) = load_shop_offers(Some(store));
            let mut changed = 0usize;
            for o in &mut offers {
                let gid = o.get("goodsId").and_then(|v| v.as_u64()).unwrap_or(0);
                if let Some(ref set) = id_set {
                    if !set.contains(&gid) { continue; }
                } else if let Some(tf) = tab_filter {
                    if o.get("tab").and_then(|v| v.as_u64()).unwrap_or(0) != tf { continue; }
                }
                if o.get("payments").and_then(|v| v.as_array()).map_or(true, |a| a.is_empty()) {
                    o["payments"] = json!([{"key": "primary", "coinType": coin_type, "price": new_price.unwrap_or(100), "quantity": 1}]);
                } else if let Some(p0) = o.get_mut("payments").and_then(|v| v.as_array_mut()).and_then(|a| a.get_mut(0)) {
                    p0["coinType"] = json!(coin_type);
                    if let Some(np) = new_price { p0["price"] = json!(np); }
                }
                o["canUseGift"] = json!(coin_type == 3);
                changed += 1;
            }
            if changed == 0 {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Không có vật phẩm nào phù hợp để cập nhật." }));
            }
            let _ = save_shop_offers(store, &offers);
            let cname = match coin_type { 1 => "Xu", 2 => "Bạc", _ => "Xu Khóa" };
            AdminResponse::ok(json!({ "success": true, "changed": changed, "message": format!("Đã đổi tiền tệ thành {} cho {} vật phẩm Shop!", cname, changed) }))
        }

        ("POST", "/api/admin-center/shop/discount") => {
            let percent = body.get("percent").and_then(|v| v.as_i64()).unwrap_or(0).clamp(0, 95);
            let tab_filter = body.get("tab").and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()));
            let base_prices: HashMap<u64, i64> = ShopCatalog::shared()
                .offers
                .iter()
                .map(|o| (o.goods_id, o.payments.first().map(|p| p.price).unwrap_or(100)))
                .collect();
            let (mut offers, _) = load_shop_offers(Some(store));
            let mut changed = 0usize;
            for o in &mut offers {
                if let Some(tf) = tab_filter {
                    if o.get("tab").and_then(|v| v.as_u64()).unwrap_or(0) != tf { continue; }
                }
                let gid = o.get("goodsId").and_then(|v| v.as_u64()).unwrap_or(0);
                if let Some(p0) = o.get_mut("payments").and_then(|v| v.as_array_mut()).and_then(|a| a.get_mut(0)) {
                    let orig = base_prices.get(&gid).copied().unwrap_or_else(|| p0.get("price").and_then(|v| v.as_i64()).unwrap_or(100));
                    let discounted = ((orig as f64) * ((100 - percent) as f64) / 100.0).round().max(1.0) as i64;
                    p0["price"] = json!(discounted);
                    changed += 1;
                }
            }
            let _ = save_shop_offers(store, &offers);
            AdminResponse::ok(json!({ "success": true, "message": format!("Đã áp dụng giảm giá -{}% cho {} vật phẩm Shop!", percent, changed) }))
        }

        ("POST", "/api/admin-center/shop/restore") => {
            let _ = store.with_conn_mut(|c| {
                c.execute("DELETE FROM settings WHERE name=?1", params![ADMIN_SHOP_OVERRIDE_SETTING]).map(|_| ()).map_err(|e| e.to_string())
            });
            AdminResponse::ok(json!({ "success": true, "message": "Đã khôi phục toàn bộ giá & danh sách Shop về nguyên gốc!" }))
        }

        // ── EVENTS ──
        ("GET", "/api/admin-center/events") => {
            AdminResponse::ok(json!({
                "success": true,
                "config": load_events_config(Some(store)),
                "eventDefs": ALL_EVENT_IDS.iter().map(|(id, lbl, grp)| json!({"id": id, "label": lbl, "group": grp})).collect::<Vec<_>>(),
            }))
        }

        ("POST", "/api/admin-center/events/save") => {
            let mut cfg = load_events_config(Some(store));
            if let Some(ev) = body.get("enabledEvents").and_then(|v| v.as_object()) {
                if let Some(dst) = cfg.get_mut("enabledEvents").and_then(|v| v.as_object_mut()) {
                    for (eid, _, _) in ALL_EVENT_IDS {
                        if let Some(b) = ev.get(*eid).and_then(|v| v.as_bool()) {
                            dst.insert((*eid).to_string(), Value::Bool(b));
                        }
                    }
                }
            }
            for k in ["chatWelcome", "chatWarning", "bannerText"] {
                if let Some(s) = body.get(k).and_then(|v| v.as_str()) {
                    cfg[k] = Value::String(s.trim().chars().take(300).collect());
                }
            }
            if let Some(b) = body.get("bannerEnabled").and_then(|v| v.as_bool()) { cfg["bannerEnabled"] = Value::Bool(b); }
            if let Some(b) = body.get("allowRegister").and_then(|v| v.as_bool()) { cfg["allowRegister"] = Value::Bool(b); }
            match save_events_config(store, cfg) {
                Ok(saved) => AdminResponse::ok(json!({ "success": true, "message": "Đã lưu cấu hình Sự kiện & Thông báo sảnh!", "config": saved })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        // ── GIFTCODES ──
        ("GET", "/api/admin-center/giftcodes") => {
            let data = load_giftcodes(store);
            let mut codes: Vec<Value> = data.get("codes").and_then(|v| v.as_object()).map(|m| m.values().cloned().collect()).unwrap_or_default();
            codes.sort_by(|a, b| b.get("createdAt").and_then(|v| v.as_i64()).unwrap_or(0).cmp(&a.get("createdAt").and_then(|v| v.as_i64()).unwrap_or(0)));
            AdminResponse::ok(json!({ "success": true, "codes": codes }))
        }

        ("POST", "/api/admin-center/giftcodes/save") => {
            let code = body.get("code").and_then(|v| v.as_str()).unwrap_or("").trim().to_ascii_uppercase();
            if !valid_giftcode_format(&code) {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Mã Gift Code cần 3–32 ký tự A–Z, 0–9, gạch ngang hoặc gạch dưới." }));
            }
            let mut rewards = Vec::new();
            for key in ["cash", "gift", "golden"] {
                let amt = body.get(key).and_then(|v| v.as_i64()).unwrap_or(0);
                if amt > 0 {
                    rewards.push(json!({"kind": "currency", "id": key, "quantity": amt.min(999_999_999)}));
                }
            }
            let item_id = body.get("itemId").and_then(|v| v.as_i64()).unwrap_or(0);
            let item_qty = body.get("itemQty").and_then(|v| v.as_i64()).unwrap_or(1).clamp(1, 9999);
            if item_id > 0 {
                rewards.push(json!({"kind": "item", "id": item_id, "quantity": item_qty}));
            }
            let tank_id = body.get("tankId").and_then(|v| v.as_i64()).unwrap_or(0);
            if tank_id > 0 {
                if !crate::engine::kits::is_ported(tank_id) {
                    return AdminResponse::status("400 Bad Request", json!({
                        "success": false,
                        "message": format!("Tank {} chưa được mở; không thể dùng làm quà Gift Code.", DbStore::tank_display_name(tank_id as u32)),
                    }));
                }
                rewards.push(json!({"kind": "tank", "id": tank_id, "quantity": 1}));
            }
            if rewards.is_empty() {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Cần ít nhất 1 phần thưởng (Xu, Xu Khóa, Bạc, Item hoặc Tank)." }));
            }
            let mut data = load_giftcodes(store);
            let prev = data.get("codes").and_then(|c| c.get(&code)).cloned().unwrap_or_else(|| json!({}));
            let desc = body.get("description").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty())
                .map(|s| s.chars().take(180).collect::<String>())
                .unwrap_or_else(|| format!("Quà Gift Code {}", code));
            let entry = json!({
                "code": code,
                "description": desc,
                "enabled": body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true),
                "maxUses": body.get("maxUses").and_then(|v| v.as_i64()).unwrap_or(0).max(0),
                "expiresAt": body.get("expiresAt").and_then(|v| v.as_str()).unwrap_or("").trim().chars().take(16).collect::<String>(),
                "rewards": rewards,
                "redeemedBy": prev.get("redeemedBy").cloned().unwrap_or_else(|| json!({})),
                "createdAt": prev.get("createdAt").and_then(|v| v.as_i64()).unwrap_or_else(now_secs),
            });
            if let Some(m) = data.get_mut("codes").and_then(|v| v.as_object_mut()) {
                m.insert(code.clone(), entry);
            }
            let _ = save_giftcodes(store, &data);
            AdminResponse::ok(json!({ "success": true, "message": format!("Đã lưu Gift Code '{}'!", code) }))
        }

        ("POST", "/api/admin-center/giftcodes/toggle") => {
            let code = body.get("code").and_then(|v| v.as_str()).unwrap_or("").trim().to_ascii_uppercase();
            let enabled = body.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
            let mut data = load_giftcodes(store);
            let Some(entry) = data.get_mut("codes").and_then(|v| v.get_mut(&code)) else {
                return AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy mã Gift Code." }));
            };
            entry["enabled"] = Value::Bool(enabled);
            let _ = save_giftcodes(store, &data);
            AdminResponse::ok(json!({ "success": true, "message": format!("Đã {} mã '{}'.", if enabled { "bật" } else { "tắt" }, code) }))
        }

        ("POST", "/api/admin-center/giftcodes/delete") => {
            let code = body.get("code").and_then(|v| v.as_str()).unwrap_or("").trim().to_ascii_uppercase();
            let mut data = load_giftcodes(store);
            let removed = data.get_mut("codes").and_then(|v| v.as_object_mut()).and_then(|m| m.remove(&code)).is_some();
            if !removed {
                return AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy mã Gift Code." }));
            }
            let _ = save_giftcodes(store, &data);
            AdminResponse::ok(json!({ "success": true, "message": format!("Đã xóa Gift Code '{}'.", code) }))
        }

        ("POST", "/api/admin-center/giftcodes/generate-batch") => {
            let count = body.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            if !(1..=200).contains(&count) {
                return AdminResponse::status(
                    "400 Bad Request",
                    json!({ "success": false, "message": "Số lượng mã cá nhân cần từ 1 đến 200." }),
                );
            }
            let code_len = body.get("codeLen").and_then(|v| v.as_u64()).unwrap_or(8).clamp(6, 12) as usize;
            let raw_prefix = body.get("prefix").and_then(|v| v.as_str()).unwrap_or("EVENT").trim().to_ascii_uppercase();
            let clean_prefix: String = raw_prefix
                .chars()
                .filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_' || *c == '-')
                .take(12)
                .collect();
            let prefix = if clean_prefix.is_empty() { "EVENT".to_string() } else { clean_prefix.trim_end_matches(['-', '_']).to_string() };
            let prefix = if prefix.is_empty() { "EVENT".to_string() } else { prefix };

            let mut rewards = Vec::new();
            for key in ["cash", "gift", "golden"] {
                let amt = body.get(key).and_then(|v| v.as_i64()).unwrap_or(0);
                if amt > 0 {
                    rewards.push(json!({"kind": "currency", "id": key, "quantity": amt.min(999_999_999)}));
                }
            }
            let item_id = body.get("itemId").and_then(|v| v.as_i64()).unwrap_or(0);
            let item_qty = body.get("itemQty").and_then(|v| v.as_i64()).unwrap_or(1).clamp(1, 9999);
            if item_id > 0 {
                rewards.push(json!({"kind": "item", "id": item_id, "quantity": item_qty}));
            }
            let tank_id = body.get("tankId").and_then(|v| v.as_i64()).unwrap_or(0);
            if tank_id > 0 {
                if !crate::engine::kits::is_ported(tank_id) {
                    return AdminResponse::status("400 Bad Request", json!({
                        "success": false,
                        "message": format!("Tank {} chưa được mở; không thể dùng làm quà Gift Code.", DbStore::tank_display_name(tank_id as u32)),
                    }));
                }
                rewards.push(json!({"kind": "tank", "id": tank_id, "quantity": 1}));
            }
            if rewards.is_empty() {
                return AdminResponse::status(
                    "400 Bad Request",
                    json!({ "success": false, "message": "Cần ít nhất 1 phần thưởng (Xu, Xu Khóa, Bạc, Item hoặc Tank)." }),
                );
            }

            let one_per_acct = body
                .get("onePerAccountInBatch")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let desc = body
                .get("description")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(180).collect::<String>())
                .unwrap_or_else(|| format!("Quà sự kiện {}", prefix));
            let expires_at: String = body
                .get("expiresAt")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .chars()
                .take(16)
                .collect();

            const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
            let mut rng = rand::thread_rng();
            let now = now_secs();
            let rand_tag: String = (0..4)
                .map(|_| ALPHABET[rand::Rng::gen_range(&mut rng, 0..ALPHABET.len())] as char)
                .collect();
            let batch_id = format!("batch-{}-{}", now, rand_tag);

            let mut data = load_giftcodes(store);
            let mut generated = Vec::with_capacity(count);
            if let Some(m) = data.get_mut("codes").and_then(|v| v.as_object_mut()) {
                for _ in 0..count {
                    let mut candidate = String::new();
                    for _attempt in 0..64 {
                        let suffix: String = (0..code_len)
                            .map(|_| ALPHABET[rand::Rng::gen_range(&mut rng, 0..ALPHABET.len())] as char)
                            .collect();
                        let c = format!("{}-{}", prefix, suffix);
                        if c.len() <= 32 && valid_giftcode_format(&c) && !m.contains_key(&c) {
                            candidate = c;
                            break;
                        }
                    }
                    if candidate.is_empty() {
                        continue;
                    }
                    let entry = json!({
                        "code": candidate,
                        "description": desc,
                        "enabled": true,
                        "maxUses": 1,
                        "personal": true,
                        "batchId": batch_id,
                        "batchLabel": desc,
                        "onePerAccountInBatch": one_per_acct,
                        "expiresAt": expires_at,
                        "rewards": rewards,
                        "redeemedBy": {},
                        "createdAt": now,
                    });
                    m.insert(candidate.clone(), entry);
                    generated.push(candidate);
                }
            }
            let _ = save_giftcodes(store, &data);
            AdminResponse::ok(json!({
                "success": true,
                "batchId": batch_id,
                "count": generated.len(),
                "onePerAccountInBatch": one_per_acct,
                "codes": generated,
                "message": format!("Đã tạo thành công {} mã Gift Code cá nhân (mỗi mã 1 lượt)!", generated.len()),
            }))
        }

        ("POST", "/api/admin-center/giftcodes/delete-batch") => {
            let batch_id = body.get("batchId").and_then(|v| v.as_str()).unwrap_or("").trim();
            if batch_id.is_empty() {
                return AdminResponse::status(
                    "400 Bad Request",
                    json!({ "success": false, "message": "Thiếu batchId cần xóa." }),
                );
            }
            let mut data = load_giftcodes(store);
            let mut removed = 0usize;
            if let Some(m) = data.get_mut("codes").and_then(|v| v.as_object_mut()) {
                let to_remove: Vec<String> = m
                    .iter()
                    .filter(|(_, v)| v.get("batchId").and_then(|b| b.as_str()) == Some(batch_id))
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in to_remove {
                    if m.remove(&k).is_some() {
                        removed += 1;
                    }
                }
            }
            if removed == 0 {
                return AdminResponse::status(
                    "404 Not Found",
                    json!({ "success": false, "message": "Không tìm thấy mã nào thuộc đợt sự kiện này." }),
                );
            }
            let _ = save_giftcodes(store, &data);
            AdminResponse::ok(json!({
                "success": true,
                "removed": removed,
                "message": format!("Đã xóa toàn bộ {} mã Gift Code trong đợt sự kiện!", removed),
            }))
        }

        // ── CATALOG & MAIL ──
        ("GET", "/api/admin-center/mystery-egg/config") => {
            let selected = crate::gacha::load_mystery_egg_pool(store);
            let catalog = GameCatalog::shared();
            let box_mode_ov = store
                .get_setting("admin_box_mode_overrides")
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            let shop_cat = ShopCatalog::shared();
            let available: Vec<Value> = crate::gacha::all_tank_egg_entries()
                .into_iter()
                .map(|e| {
                    let tname = catalog
                        .tanks
                        .get(&e.tank_id)
                        .map(|t| t.name.clone())
                        .unwrap_or_else(|| DbStore::tank_display_name(e.tank_id));
                    let mut icon_u = item_icon_url(store, e.egg_id as u64);
                    if icon_u.is_empty() || icon_u.contains("icon_zhushou_jingyan02") {
                        icon_u = tank_icon_url(store, e.tank_id as u64);
                    }
                    let mode = box_mode_ov
                        .get(&e.egg_id.to_string())
                        .and_then(|v| v.as_str())
                        .or_else(|| {
                            shop_cat
                                .raw_boxes
                                .get(&e.egg_id.to_string())
                                .and_then(|b| b.get("mode").and_then(|v| v.as_str()))
                        })
                        .unwrap_or("random");
                    json!({
                        "itemId": e.egg_id,
                        "name": e.name,
                        "tankId": e.tank_id,
                        "tankName": tname,
                        "ported": e.ported,
                        "boxMode": mode,
                        "iconUrl": icon_u,
                    })
                })
                .collect();
            AdminResponse::ok(json!({
                "success": true,
                "itemId": crate::gacha::MYSTERY_TANK_EGG_ID,
                "name": "Trứng Tank Ngẫu Nhiên",
                "iconUrl": "/login_override/icons/mystery_tank_egg.png",
                "selectedEggIds": selected,
                "availableEggs": available,
            }))
        }

        ("POST", "/api/admin-center/mystery-egg/config") => {
            let egg_ids: Vec<u32> = body
                .get("eggIds")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_u64().map(|n| n as u32))
                        .collect()
                })
                .unwrap_or_default();
            match crate::gacha::save_mystery_egg_pool(store, &egg_ids) {
                Ok(saved) => {
                    invalidate_shop_cache();
                    AdminResponse::ok(json!({
                        "success": true,
                        "count": saved.len(),
                        "selectedEggIds": saved,
                        "message": format!("Đã lưu {} loại Trứng Tank vào Trứng Tank Ngẫu Nhiên!", saved.len()),
                    }))
                }
                Err(msg) => AdminResponse::status(
                    "400 Bad Request",
                    json!({ "success": false, "message": msg }),
                ),
            }
        }

        ("GET", "/api/admin-center/catalog") => {
            let catalog = GameCatalog::shared();
            let mut tanks_list: Vec<Value> = catalog.tanks.values().map(|t| json!({"id": t.tank_id, "name": t.name, "category": "tank"})).collect();
            tanks_list.sort_by(|a, b| a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase()));
            let mut seen = HashSet::new();
            let mut items_list: Vec<Value> = Vec::new();
            if seen.insert(crate::gacha::MYSTERY_TANK_EGG_ID as u64) {
                items_list.push(json!({"id": crate::gacha::MYSTERY_TANK_EGG_ID, "name": "Trứng Tank Ngẫu Nhiên", "category": "egg"}));
            }
            for (cid, cname, ccat) in [
                (crate::chill_event::CHILL_TICKET_ITEM_ID, "Vé Quay 777", "material"),
                (3000151u64, "Phiếu Đổi Skin Tank", "material"),
                (3000952u64, "Phiếu Đổi Skin Cao Cấp (SSS)", "material"),
                (5500012u64, "Vòng Sáng Pha Lê", "decoration"),
                (5500013u64, "Vòng Sáng Thiên Dực", "decoration"),
                (5500014u64, "Vòng Sáng Ngân Hà", "decoration"),
                (2000377u64, "Kẹo Giáng Sinh", "material"),
                (2000378u64, "Bông Tuyết", "material"),
                (2600004u64, "Bóng Thần Bí", "material"),
                (8000006u64, "Vé Quét Phó Bản", "material"),
                (3000006u64, "Volfram (NL LV.6)", "material"),
                (3000147u64, "Thủy Tinh Moonlight", "material"),
                (3000148u64, "Thạch Anh Mặt Trời", "material"),
            ] {
                if seen.insert(cid) {
                    items_list.push(json!({"id": cid, "name": cname, "category": ccat}));
                }
            }
            for o in &ShopCatalog::shared().offers {
                if o.grant_kind != "tank" && seen.insert(o.item_id) {
                    items_list.push(json!({"id": o.item_id, "name": o.name, "category": if o.tab == 7 { "skin" } else { "material" }}));
                }
            }
            for e in crate::gacha::all_tank_egg_entries() {
                if seen.insert(e.egg_id as u64) {
                    items_list.push(json!({"id": e.egg_id, "name": e.name, "category": "egg"}));
                }
            }
            items_list.sort_by(|a, b| a["name"].as_str().unwrap_or("").to_lowercase().cmp(&b["name"].as_str().unwrap_or("").to_lowercase()));
            AdminResponse::ok(json!({ "success": true, "tanks": tanks_list, "items": items_list }))
        }

        ("GET", "/api/admin-center/mail") => {
            let _ = mail::ensure_mail_schema(store);
            let mails = store.with_conn(|c| {
                let mut stmt = c.prepare(
                    "SELECT m.id, m.profile_id, m.recipient, m.subject, m.body, m.rewards, m.created_at, m.claimed_at, c.username
                     FROM offline_mail_v1 m LEFT JOIN characters c ON c.profile_id=m.profile_id
                     ORDER BY m.created_at DESC LIMIT 80",
                ).map_err(|e| e.to_string())?;
                let rows = stmt.query_map([], |r| {
                    let rew_raw: String = r.get(5).unwrap_or_default();
                    let rew: Value = serde_json::from_str(&rew_raw).unwrap_or_else(|_| json!([]));
                    Ok(json!({
                        "id": r.get::<_, String>(0)?,
                        "profileId": r.get::<_, i64>(1)?,
                        "username": r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                        "recipient": r.get::<_, String>(2)?,
                        "subject": r.get::<_, String>(3)?,
                        "body": r.get::<_, String>(4)?,
                        "rewards": rew,
                        "createdAt": r.get::<_, i64>(6)?,
                        "claimedAt": r.get::<_, Option<i64>>(7)?,
                    }))
                }).map_err(|e| e.to_string())?;
                Ok(rows.flatten().collect::<Vec<_>>())
            }).unwrap_or_default();
            AdminResponse::ok(json!({ "success": true, "mails": mails }))
        }

        ("POST", "/api/admin-center/mail/send") => {
            let subject: String = body.get("subject").and_then(|v| v.as_str()).unwrap_or("").trim().chars().take(80).collect();
            let content: String = body.get("body").and_then(|v| v.as_str()).unwrap_or("").trim().chars().take(1500).collect();
            if subject.is_empty() {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Vui lòng nhập tiêu đề thư." }));
            }
            let mut rewards: Vec<mail::MailReward> = Vec::new();
            for key in ["cash", "gift", "golden"] {
                let amt = body.get(key).and_then(|v| v.as_i64()).unwrap_or(0);
                if amt > 0 {
                    rewards.push(mail::MailReward { kind: "currency".into(), id: json!(key), quantity: amt.min(999_999_999) });
                }
            }
            if let Some(arr) = body.get("attachments").and_then(|v| v.as_array()) {
                for entry in arr {
                    let akind = entry.get("kind").and_then(|v| v.as_str()).unwrap_or("item").trim().to_lowercase();
                    if akind != "item" && akind != "tank" { continue; }
                    let aid = entry.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                    if aid <= 0 { continue; }
                    let aqty = if akind == "tank" { 1 } else { entry.get("quantity").and_then(|v| v.as_i64()).unwrap_or(1).clamp(1, 999_999) };
                    rewards.push(mail::MailReward { kind: akind, id: json!(aid), quantity: aqty });
                }
            }
            let item_id = body.get("itemId").and_then(|v| v.as_i64()).unwrap_or(0);
            if item_id > 0 {
                let qty = body.get("itemQty").and_then(|v| v.as_i64()).unwrap_or(1).clamp(1, 9999);
                rewards.push(mail::MailReward { kind: "item".into(), id: json!(item_id), quantity: qty });
            }
            let tank_id = body.get("tankId").and_then(|v| v.as_i64()).unwrap_or(0);
            if tank_id > 0 {
                rewards.push(mail::MailReward { kind: "tank".into(), id: json!(tank_id), quantity: 1 });
            }
            if rewards.is_empty() {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Cần ít nhất 1 món quà đính kèm trong thư." }));
            }
            if rewards.len() > 16 {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": format!("Mỗi thư chỉ hỗ trợ tối đa 16 dòng quà (hiện có {} dòng).", rewards.len()) }));
            }
            let target_mode = body.get("target").and_then(|v| v.as_str()).unwrap_or("single");
            let recs: Vec<(i64, String, String)> = store.with_conn(|c| {
                let mut out = Vec::new();
                if target_mode == "all" {
                    let mut stmt = c.prepare("SELECT c.profile_id, c.username, w.state FROM characters c JOIN worlds w ON w.profile_id=c.profile_id").map_err(|e| e.to_string())?;
                    for r in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map_err(|e| e.to_string())?.flatten() {
                        if !characters::blocked(c, &r.1) { out.push(r); }
                    }
                } else {
                    let pid = body.get("profileId").and_then(|v| v.as_i64()).unwrap_or(0);
                    if let Some(r) = c.query_row("SELECT c.profile_id, c.username, w.state FROM characters c JOIN worlds w ON w.profile_id=c.profile_id WHERE c.profile_id=?1", params![pid], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).optional().map_err(|e| e.to_string())? {
                        if !characters::blocked(c, &r.1) { out.push(r); }
                    }
                }
                Ok(out)
            }).unwrap_or_default();
            if recs.is_empty() {
                return AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy nhân vật nhận thư." }));
            }
            let stamp = now_ms();
            let mut sent = 0usize;
            for (pid, uname, state_raw) in recs {
                let cname = serde_json::from_str::<Value>(&state_raw).ok()
                    .and_then(|v| v.get("name")?.as_str().map(|s| s.to_string()))
                    .filter(|s| !s.is_empty())
                    .unwrap_or(uname);
                let mid = format!("adm-{}-{}-{}", stamp, pid, next_mail_seq());
                if insert_offline_mail(store, &mid, pid as u64, &cname, &subject, &content, &rewards).is_ok() {
                    sent += 1;
                    let unread = crate::mail::unread_count(store, pid as u64);
                    crate::gateway::send_frame_to_profile(pid as u64, crate::mail::encode_s1230_unread(unread));
                }
            }
            AdminResponse::ok(json!({
                "success": true,
                "sent": sent,
                "message": format!("Đã gửi thư quà thành công tới {} nhân vật!", sent),
            }))
        }

        ("POST", "/api/admin-center/mail/delete") => {
            let mid = body.get("mailId").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let deleted = store.with_conn_mut(|c| {
                c.execute("DELETE FROM offline_mail_v1 WHERE id=?1", params![&mid]).map_err(|e| e.to_string())
            }).unwrap_or(0);
            if deleted == 0 {
                return AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy thư." }));
            }
            AdminResponse::ok(json!({ "success": true, "message": "Đã xóa thư khỏi hòm thư." }))
        }

        // ── COMMUNITY (GUILDS, RANKS, WORLD BOSS) ──
        ("GET", "/api/admin-center/community") => {
            let res = store.with_conn(|c| {
                let mut guilds = Vec::new();
                if let Ok(mut stmt) = c.prepare("SELECT g.id, g.name, g.data, (SELECT COUNT(*) FROM guild_members m WHERE m.guild=g.id) FROM guilds g ORDER BY g.id") {
                    if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2).unwrap_or_default(), r.get::<_, i64>(3).unwrap_or(0)))) {
                        for (id, name, data_raw, members) in rows.flatten() {
                            let gd: Value = serde_json::from_str(&data_raw).unwrap_or_else(|_| json!({}));
                            guilds.push(json!({
                                "id": id,
                                "name": name,
                                "members": members,
                                "level": gd.get("level").and_then(|v| v.as_i64()).unwrap_or(1),
                                "glory": gd.get("glory").or_else(|| gd.get("fund")).and_then(|v| v.as_i64()).unwrap_or(0),
                                "notice": gd.get("notice").or_else(|| gd.get("announce")).and_then(|v| v.as_str()).unwrap_or(""),
                            }));
                        }
                    }
                }
                let mut ranks = Vec::new();
                if let Ok(mut stmt) = c.prepare(
                    "SELECT re.season_id, re.entry_key, re.profile_id, re.is_bot, re.rating, re.played, re.wins, re.losses, re.data, c.username
                     FROM rank_entries re LEFT JOIN characters c ON c.profile_id=re.profile_id
                     WHERE re.season_id=(SELECT MAX(id) FROM rank_seasons)
                     ORDER BY re.rating DESC LIMIT 30",
                ) {
                    if let Ok(rows) = stmt.query_map([], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, i64>(2)?,
                            r.get::<_, i64>(3)?,
                            r.get::<_, i64>(4)?,
                            r.get::<_, i64>(5)?,
                            r.get::<_, i64>(6)?,
                            r.get::<_, i64>(7)?,
                            r.get::<_, String>(8).unwrap_or_default(),
                            r.get::<_, Option<String>>(9)?,
                        ))
                    }) {
                        for (sid, key, pid, is_bot, rating, played, wins, losses, data_raw, uname) in rows.flatten() {
                            let rd: Value = serde_json::from_str(&data_raw).unwrap_or_else(|_| json!({}));
                            let name = rd.get("name").and_then(|v| v.as_str()).map(|s| s.to_string())
                                .or(uname)
                                .unwrap_or_else(|| format!("Bot #{}", pid));
                            ranks.push(json!({
                                "seasonId": sid, "entryKey": key, "name": name, "isBot": is_bot != 0,
                                "rating": rating, "played": played, "wins": wins, "losses": losses,
                            }));
                        }
                    }
                }
                let mut wb_rounds = Vec::new();
                if let Ok(mut stmt) = c.prepare("SELECT id, start_ms, end_ms, hp, closed_ms FROM world_boss_rounds ORDER BY id DESC LIMIT 10") {
                    if let Ok(rows) = stmt.query_map([], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "start_ms": r.get::<_, i64>(1)?, "end_ms": r.get::<_, i64>(2)?, "hp": r.get::<_, i64>(3)?, "closed_ms": r.get::<_, Option<i64>>(4)?}))) {
                        for r in rows.flatten() { wb_rounds.push(r); }
                    }
                }
                let mut wb_scores = Vec::new();
                if let Ok(mut stmt) = c.prepare("SELECT round_id, profile_id, name, damage, attained FROM world_boss_scores ORDER BY round_id DESC, damage DESC LIMIT 20") {
                    if let Ok(rows) = stmt.query_map([], |r| Ok(json!({"round_id": r.get::<_, i64>(0)?, "profile_id": r.get::<_, i64>(1)?, "name": r.get::<_, String>(2)?, "damage": r.get::<_, i64>(3)?, "attained": r.get::<_, i64>(4)?}))) {
                        for r in rows.flatten() { wb_scores.push(r); }
                    }
                }
                Ok(json!({
                    "success": true,
                    "guilds": guilds,
                    "ranks": ranks,
                    "worldBossRounds": wb_rounds,
                    "worldBossScores": wb_scores,
                }))
            });
            match res {
                Ok(v) => AdminResponse::ok(v),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/guild/update") => {
            let gid = body.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            let r = store.with_conn_mut(|c| {
                let row: Option<(String, String)> = c.query_row("SELECT name, data FROM guilds WHERE id=?1", params![gid], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(|e| e.to_string())?;
                let Some((old_name, data_raw)) = row else { return Ok(None); };
                let mut gd: Value = serde_json::from_str(&data_raw).unwrap_or_else(|_| json!({}));
                let new_name: String = body.get("name").and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or(&old_name).chars().take(32).collect();
                if let Some(n) = body.get("notice").and_then(|v| v.as_str()) {
                    gd["notice"] = Value::String(n.trim().chars().take(200).collect());
                }
                if let Some(lvl) = body.get("level").and_then(|v| v.as_i64()) {
                    gd["level"] = json!(lvl.clamp(1, 20));
                }
                c.execute("UPDATE guilds SET name=?1, data=?2 WHERE id=?3", params![&new_name, gd.to_string(), gid]).map_err(|e| e.to_string())?;
                Ok(Some(new_name))
            });
            match r {
                Ok(Some(name)) => AdminResponse::ok(json!({ "success": true, "message": format!("Đã cập nhật Guild '{}'.", name) })),
                Ok(None) => AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy Guild." })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/guild/delete") => {
            let gid = body.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            let r = store.with_conn_mut(|c| {
                let name: Option<String> = c.query_row("SELECT name FROM guilds WHERE id=?1", params![gid], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
                let Some(gname) = name else { return Ok(None); };
                for sql in [
                    "DELETE FROM guild_invites WHERE guild=?1",
                    "DELETE FROM guild_applications WHERE guild=?1",
                    "DELETE FROM guild_members WHERE guild=?1",
                    "DELETE FROM guild_teams WHERE guild=?1",
                    "DELETE FROM guilds WHERE id=?1",
                ] {
                    let _ = c.execute(sql, params![gid]);
                }
                Ok(Some(gname))
            });
            match r {
                Ok(Some(gname)) => AdminResponse::ok(json!({ "success": true, "message": format!("Đã xóa Guild '{}' (#{})!", gname, gid) })),
                Ok(None) => AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy Guild." })),
                Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/guilds/clear") => {
            let cleared = store.with_conn_mut(|c| {
                let cnt = table_count(c, "SELECT COUNT(*) FROM guilds");
                for sql in ["DELETE FROM guild_invites", "DELETE FROM guild_applications", "DELETE FROM guild_members", "DELETE FROM guild_teams", "DELETE FROM guilds"] {
                    let _ = c.execute(sql, []);
                }
                let mut worlds_to_fix = Vec::new();
                if let Ok(mut stmt) = c.prepare("SELECT profile_id, state FROM worlds") {
                    if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                        for (pid, raw) in rows.flatten() {
                            if let Ok(mut st) = serde_json::from_str::<Value>(&raw) {
                                if st.get("guild_build").and_then(|v| v.as_object()).map_or(false, |m| !m.is_empty()) {
                                    st["guild_build"] = json!({});
                                    worlds_to_fix.push((pid, st.to_string()));
                                }
                            }
                        }
                    }
                }
                for (pid, s) in worlds_to_fix {
                    let _ = c.execute("UPDATE worlds SET state=?1 WHERE profile_id=?2", params![s, pid]);
                }
                Ok(cnt)
            }).unwrap_or(0);
            AdminResponse::ok(json!({
                "success": true,
                "cleared": cleared,
                "message": format!("Đã xóa sạch toàn bộ dữ liệu Guild ({} Guild, thành viên, đơn xin vào & lời mời)!", cleared),
            }))
        }

        ("POST", "/api/admin-center/rank/update") => {
            let season_id = body.get("seasonId").and_then(|v| v.as_i64()).unwrap_or(0);
            let entry_key = body.get("entryKey").and_then(|v| v.as_str()).unwrap_or("");
            let rating = body.get("rating").and_then(|v| v.as_i64()).unwrap_or(1000).clamp(1000, 32767);
            let changed = store.with_conn_mut(|c| {
                c.execute(
                    "UPDATE rank_entries SET rating=?1, updated_ms=?2 WHERE season_id=?3 AND entry_key=?4",
                    params![rating, now_ms(), season_id, entry_key],
                ).map_err(|e| e.to_string())
            }).unwrap_or(0);
            if changed == 0 {
                return AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy hạng mục xếp hạng." }));
            }
            AdminResponse::ok(json!({ "success": true, "message": format!("Đã cập nhật điểm xếp hạng thành {}!", rating) }))
        }

        // ── SYSTEM ──
        ("GET", "/api/admin-center/system") => {
            let adv_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data").join("advertise_host.txt");
            let adv = std::fs::read_to_string(&adv_path).unwrap_or_default().trim().to_string();
            let allow_reg = load_events_config(Some(store)).get("allowRegister").and_then(|v| v.as_bool()).unwrap_or(true);
            let (sessions, matches) = store.with_conn(|c| {
                let s = table_count(c, "SELECT COUNT(*) FROM sessions");
                let mut mlist = Vec::new();
                if let Ok(mut stmt) = c.prepare(
                    "SELECT m.match_uuid, m.ended_ms, m.ranked, m.summary, c.username
                     FROM match_history m LEFT JOIN characters c ON c.profile_id=m.profile_id
                     ORDER BY m.ended_ms DESC LIMIT 25",
                ) {
                    if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3).unwrap_or_default(), r.get::<_, Option<String>>(4)?))) {
                        for (uuid, ended, ranked, sum_raw, uname) in rows.flatten() {
                            let sm: Value = serde_json::from_str(&sum_raw).unwrap_or_else(|_| json!({}));
                            mlist.push(json!({
                                "uuid": uuid,
                                "username": uname.unwrap_or_default(),
                                "endedMs": ended,
                                "ranked": ranked != 0,
                                "mode": sm.get("mode").or_else(|| sm.get("map_name")).and_then(|v| v.as_str()).unwrap_or(""),
                                "result": sm.get("result").or_else(|| sm.get("outcome")).and_then(|v| v.as_str()).unwrap_or(""),
                            }));
                        }
                    }
                }
                Ok((s, mlist))
            }).unwrap_or((0, Vec::new()));
            AdminResponse::ok(json!({
                "success": true,
                "advertiseHost": adv,
                "sessionsCount": sessions,
                "allowRegister": allow_reg,
                "matches": matches,
            }))
        }

        ("POST", "/api/admin-center/system/save") => {
            if let Some(host) = body.get("advertiseHost").and_then(|v| v.as_str()) {
                let clean: String = host.trim().chars().take(128).collect();
                let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data");
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(dir.join("advertise_host.txt"), format!("{}\n", clean));
            }
            if let Some(allow) = body.get("allowRegister").and_then(|v| v.as_bool()) {
                let mut cfg = load_events_config(Some(store));
                cfg["allowRegister"] = Value::Bool(allow);
                let _ = save_events_config(store, cfg);
            }
            if body.get("clearSessions").and_then(|v| v.as_bool()).unwrap_or(false) {
                let _ = store.with_conn_mut(|c| c.execute("DELETE FROM sessions", []).map(|_| ()).map_err(|e| e.to_string()));
                let _ = store.run_db_cleanup(true);
            }
            AdminResponse::ok(json!({ "success": true, "message": "Đã cập nhật cấu hình hệ thống!" }))
        }

        // ── TANK BALANCE ──
        ("GET", "/api/admin-center/balance/tanks") => AdminResponse::ok(crate::tank_balance::build_admin_catalog(Some(store))),

        ("POST", "/api/admin-center/balance/save") => {
            let tid = body.get("tankId").and_then(|v| v.as_i64()).unwrap_or(0);
            if tid <= 0 {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Thiếu Tank ID hợp lệ." }));
            }
            if let Err(e) = crate::tank_balance::save_tank_override(store, tid, &body) {
                return AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e }));
            }
            let mut cat = crate::tank_balance::build_admin_catalog(Some(store));
            cat["message"] = json!(format!("Đã lưu & áp dụng cân bằng cho Tank #{} ngay lập tức!", tid));
            AdminResponse::ok(cat)
        }

        ("POST", "/api/admin-center/balance/reset") => {
            let msg = if body.get("all").and_then(|v| v.as_bool()).unwrap_or(false) {
                let n = crate::tank_balance::reset_tank_override(store, None).unwrap_or(0);
                format!("Đã khôi phục mặc định toàn bộ {} tank!", n)
            } else {
                let tid = body.get("tankId").and_then(|v| v.as_i64()).unwrap_or(0);
                if tid <= 0 {
                    return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Thiếu Tank ID hợp lệ." }));
                }
                let _ = crate::tank_balance::reset_tank_override(store, Some(tid));
                format!("Đã khôi phục chỉ số & kỹ năng mặc định cho Tank #{}!", tid)
            };
            let mut cat = crate::tank_balance::build_admin_catalog(Some(store));
            cat["message"] = json!(msg);
            AdminResponse::ok(cat)
        }

        // ── BROADCAST ──
        ("GET", "/api/admin-center/broadcast") => {
            let st = state().lock().expect("admin state lock");
            let ann = st.current_announcement.clone().or_else(|| {
                let cur = chat.get_announcement();
                if cur.is_empty() { None } else { Some(json!({"text": cur})) }
            });
            AdminResponse::ok(json!({
                "success": true,
                "announcement": ann,
                "history": st.announcement_history,
            }))
        }

        ("POST", "/api/admin-center/broadcast") | ("POST", "/api/admin-center/broadcast/send") => {
            let text = body.get("text").or_else(|| body.get("message")).and_then(|v| v.as_str()).unwrap_or("").trim();
            if text.is_empty() {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Vui lòng nhập nội dung thông báo." }));
            }
            let duration_sec = body.get("durationSec").and_then(|v| v.as_i64()).unwrap_or(15).clamp(3, 300);
            let sound = body.get("sound").and_then(|v| v.as_bool()).unwrap_or(true);
            let live = chat.set_announcement_full(text, duration_sec as u64, sound);
            let created = live.as_ref().map(|a| a.created_ms as i64).unwrap_or_else(now_ms);
            let expires = live.as_ref().map(|a| a.expires_ms as i64).unwrap_or_else(|| created + duration_sec * 1000);
            let ann = json!({
                "id": live.as_ref().map(|a| a.id as i64).unwrap_or(created),
                "text": text,
                "sender": "Admin",
                "durationSec": duration_sec,
                "sound": sound,
                "createdAt": created,
                "expiresAt": expires,
                "expiresMs": expires,
            });
            let mut st = state().lock().expect("admin state lock");
            st.current_announcement = Some(ann.clone());
            st.announcement_history.insert(0, ann.clone());
            st.announcement_history.truncate(20);
            AdminResponse::ok(json!({
                "success": true,
                "announcement": ann,
                "history": st.announcement_history,
                "message": "Đã phát thông báo toàn server!",
            }))
        }

        ("POST", "/api/admin-center/broadcast/clear") => {
            let _ = chat.set_announcement_full("", 0, false);
            let mut st = state().lock().expect("admin state lock");
            st.current_announcement = None;
            AdminResponse::ok(json!({
                "success": true,
                "announcement": Value::Null,
                "history": st.announcement_history,
                "message": "Đã tắt thông báo server hiện tại.",
            }))
        }

        // ── MUSIC ──
        ("GET", "/api/admin-center/music") => {
            let v = store.get_setting(ADMIN_MUSIC_SETTING).ok().flatten()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .unwrap_or_else(|| json!({ "success": true, "enabled": true, "autoplay": false, "defaultVolume": 0.35, "pauseInBattle": true, "tracks": [] }));
            AdminResponse::ok(merge_json(json!({ "success": true }), v))
        }

        ("POST", "/api/admin-center/music") | ("POST", "/api/admin-center/music/save") => {
            let mut cfg = body.clone();
            if let Some(obj) = cfg.as_object_mut() {
                obj.insert("success".to_string(), Value::Bool(true));
                obj.insert("updatedAt".to_string(), json!(now_ms()));
            }
            let track_cnt = cfg.get("tracks").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
            let _ = store.set_setting(ADMIN_MUSIC_SETTING, &cfg.to_string());
            AdminResponse::ok(merge_json(cfg, json!({
                "success": true,
                "message": format!("Đã lưu danh sách phát YouTube ({} bài hát)!", track_cnt),
            })))
        }

        ("POST", "/api/admin-center/music/resolve") => {
            let raw = body.get("url").or_else(|| body.get("videoId")).and_then(|v| v.as_str()).unwrap_or("");
            match extract_youtube_video_id(raw) {
                Some(vid) => AdminResponse::ok(json!({
                    "success": true,
                    "videoId": vid,
                    "url": format!("https://www.youtube.com/watch?v={}", vid),
                    "title": format!("YouTube ({})", vid),
                    "author": "",
                    "thumbnail": format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", vid),
                    "embeddable": true,
                    "warning": "",
                })),
                None => AdminResponse::status("400 Bad Request", json!({
                    "success": false,
                    "message": "Link YouTube hoặc Video ID không hợp lệ. Hãy dán link youtube.com/watch?v=... hoặc youtu.be/...",
                })),
            }
        }

        // ── ONLINE / MAINTENANCE / IP BANS (delegated to player_ops) ──
        ("GET", "/api/admin-center/online") => {
            let bans = list_bans_store(store);
            let n = bans.len();
            let v = store.with_conn(|c| {
                Ok(merge_json(
                    merge_json(json!({ "success": true }), player_ops::presence_snapshot(c)),
                    json!({ "blockedIps": bans, "blockedIpCount": n, "adminIp": client_ip }),
                ))
            }).unwrap_or_else(|e| json!({ "success": false, "message": e }));
            AdminResponse::ok(v)
        }

        ("POST", "/api/admin-center/online/limit") => {
            match store.with_conn(|c| {
                let cfg = player_ops::save_online_limit(c, &body)?;
                let max = cfg["maxOnline"].as_i64().unwrap_or(0);
                let limit_str = if max <= 0 { "Không giới hạn".to_string() } else { format!("{} người", max) };
                let q = if cfg["queueEnabled"].as_bool().unwrap_or(true) { "Bật" } else { "Tắt" };
                Ok(merge_json(
                    merge_json(json!({ "success": true, "config": cfg }), player_ops::presence_snapshot(c)),
                    json!({ "message": format!("Đã cập nhật giới hạn trực tuyến: {} (Hàng chờ: {})!", limit_str, q) }),
                ))
            }) {
                Ok(v) => AdminResponse::ok(v),
                Err(e) => AdminResponse::status("400 Bad Request", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/online/kick") => {
            let u = body.get("username").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if u.is_empty() {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Thiếu tên tài khoản cần kick." }));
            }
            let v = store.with_conn(|c| {
                let r = player_ops::kick_user(c, &u);
                let n = r["kickedConnections"].as_i64().unwrap_or(0);
                Ok(merge_json(
                    merge_json(json!({ "success": true }), r),
                    json!({ "message": format!("Đã ngắt kết nối '{}' ({} phiên) và giải phóng slot!", u, n) }),
                ))
            }).unwrap_or_else(|e| json!({ "success": false, "message": e }));
            AdminResponse::ok(v)
        }

        ("GET", "/api/admin-center/maintenance") => {
            let cfg = store.with_conn(|c| Ok(player_ops::load_maintenance(c))).unwrap_or_else(|_| json!({}));
            AdminResponse::ok(json!({ "success": true, "config": cfg }))
        }

        ("POST", "/api/admin-center/maintenance") => {
            match store.with_conn(|c| {
                let cfg = player_ops::save_maintenance(c, &body)?;
                let on = cfg["enabled"].as_bool().unwrap_or(false);
                let kicked = if on && body.get("kickOnline").and_then(|v| v.as_bool()).unwrap_or(false) {
                    player_ops::kick_non_allowed(c)
                } else {
                    Vec::new()
                };
                let n = cfg["allowlist"].as_array().map(|a| a.len()).unwrap_or(0);
                let msg = if on {
                    format!("Đã BẬT bảo trì. {} tài khoản được phép đăng nhập{}", n, if kicked.is_empty() { ".".to_string() } else { format!("; đã ngắt {} người chơi đang online.", kicked.len()) })
                } else {
                    "Đã TẮT bảo trì. Mọi người chơi có thể đăng nhập.".to_string()
                };
                Ok(json!({ "success": true, "config": cfg, "kicked": kicked, "message": msg }))
            }) {
                Ok(v) => AdminResponse::ok(v),
                Err(e) => AdminResponse::status("400 Bad Request", json!({ "success": false, "message": e })),
            }
        }

        ("GET", "/api/admin-center/ip-bans") => {
            let bans = list_bans_store(store);
            AdminResponse::ok(json!({ "success": true, "total": bans.len(), "bans": bans, "adminIp": client_ip }))
        }

        ("POST", "/api/admin-center/ip-bans/add") => {
            let ip = body.get("ip").and_then(|v| v.as_str()).unwrap_or("").trim();
            if ip.is_empty() {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Thiếu địa chỉ IP." }));
            }
            if !body.get("forceSelf").and_then(|v| v.as_bool()).unwrap_or(false) && ip == client_ip {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": format!("Không thể tự chặn IP hiện tại của bạn ({}).", client_ip) }));
            }
            let reason = body.get("reason").and_then(|v| v.as_str()).unwrap_or("admin").trim();
            let dur = body.get("durationSec").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
            let exp = if dur > 0 { now_secs() + dur } else { 0 };
            match store.add_blocked_ip(ip, reason, exp) {
                Ok(()) => {
                    let bans = list_bans_store(store);
                    AdminResponse::ok(json!({ "success": true, "bans": bans, "message": format!("Đã chặn IP {}!", ip) }))
                }
                Err(e) => AdminResponse::status("400 Bad Request", json!({ "success": false, "message": e })),
            }
        }

        ("POST", "/api/admin-center/ip-bans/remove") => {
            let ip = body.get("ip").and_then(|v| v.as_str()).unwrap_or("").trim();
            if ip.is_empty() {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Thiếu địa chỉ IP cần bỏ chặn." }));
            }
            let removed = store.remove_blocked_ip(ip).unwrap_or(0);
            let bans = list_bans_store(store);
            AdminResponse::ok(json!({
                "success": true,
                "removed": removed > 0,
                "bans": bans,
                "message": if removed > 0 { format!("Đã bỏ chặn IP {}!", ip) } else { format!("IP {} không còn trong danh sách chặn.", ip) },
            }))
        }

        // ── EVENT EXCHANGE / RANKED REWARDS / MYSTERY BALL WHEEL ──
        ("GET", "/api/admin-center/event-exchange") => {
            let offers = store
                .with_conn(|c| Ok(crate::match_rewards::load_offers(c)))
                .unwrap_or_else(|_| crate::match_rewards::default_offers());
            AdminResponse::ok(json!({ "success": true, "offers": offers }))
        }
        ("POST", "/api/admin-center/event-exchange/save") => {
            if body.get("reset").and_then(|v| v.as_bool()) == Some(true) {
                let offers = store
                    .with_conn(|c| crate::match_rewards::reset_offers(c))
                    .unwrap_or_else(|_| crate::match_rewards::default_offers());
                return AdminResponse::ok(json!({
                    "success": true,
                    "offers": offers,
                    "message": "Đã khôi phục danh sách đổi quà sự kiện mặc định!",
                }));
            }
            let parsed: Result<Vec<crate::match_rewards::DynOffer>, _> =
                serde_json::from_value(body.get("offers").cloned().unwrap_or(Value::Null));
            match parsed {
                Ok(list) if !list.is_empty() => {
                    match store.with_conn(|c| crate::match_rewards::save_offers(c, &list)) {
                        Ok(()) => AdminResponse::ok(json!({
                            "success": true,
                            "offers": list,
                            "message": format!("Đã lưu {} gói đổi thưởng sự kiện!", list.len()),
                        })),
                        Err(e) => AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e })),
                    }
                }
                _ => AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Danh sách gói đổi quà không hợp lệ hoặc đang trống." })),
            }
        }
        ("GET", "/api/admin-center/ranked-rewards") => {
            let rewards = crate::ranked::load_season_rewards(store);
            AdminResponse::ok(json!({ "success": true, "rewards": rewards }))
        }
        ("POST", "/api/admin-center/ranked-rewards/save") => {
            if body.get("reset").and_then(|v| v.as_bool()) == Some(true) {
                let rewards = crate::ranked::reset_season_rewards(store);
                return AdminResponse::ok(json!({
                    "success": true,
                    "rewards": rewards,
                    "message": "Đã khôi phục phần thưởng xếp hạng mặc định!",
                }));
            }
            let raw = body.get("rewards").cloned().unwrap_or(Value::Null);
            match crate::ranked::save_season_rewards(store, &raw) {
                Ok(saved) => AdminResponse::ok(json!({
                    "success": true,
                    "rewards": saved,
                    "message": "Đã lưu cấu hình phần thưởng Xếp Hạng!",
                })),
                Err(e) => AdminResponse::status("400 Bad Request", json!({ "success": false, "message": e })),
            }
        }
        ("GET", "/api/admin-center/wheel") => {
            let cfg = crate::player_features::load_wheel_config(store);
            AdminResponse::ok(json!({ "success": true, "config": cfg }))
        }
        ("POST", "/api/admin-center/wheel/save") => {
            if body.get("reset").and_then(|v| v.as_bool()) == Some(true) {
                let cfg = crate::player_features::reset_wheel_config(store);
                return AdminResponse::ok(json!({
                    "success": true,
                    "config": cfg,
                    "message": "Đã khôi phục cấu hình Vòng Quay Bóng Thần Bí mặc định!",
                }));
            }
            let parsed: Result<crate::player_features::WheelConfig, _> =
                serde_json::from_value(body.get("config").cloned().unwrap_or_else(|| body.clone()));
            match parsed {
                Ok(cfg) => match crate::player_features::save_wheel_config(store, &cfg) {
                    Ok(saved) => AdminResponse::ok(json!({
                        "success": true,
                        "config": saved,
                        "message": "Đã lưu cấu hình Vòng Quay Bóng Thần Bí!",
                    })),
                    Err(e) => AdminResponse::status("400 Bad Request", json!({ "success": false, "message": e })),
                },
                Err(e) => AdminResponse::status("400 Bad Request", json!({ "success": false, "message": format!("Dữ liệu vòng quay không hợp lệ: {}", e) })),
            }
        }

        // ── THEME ADMIN ──
        ("GET", "/api/theme-admin/state") => {
            let (active_theme, effective_particles, updated_at, particles, themes) =
                resolve_theme_state(store);
            AdminResponse::ok(json!({
                "success": true,
                "activeTheme": active_theme.get("id").and_then(|v| v.as_str()).unwrap_or("default"),
                "theme": active_theme,
                "particles": particles,
                "effectiveParticles": effective_particles,
                "updatedAt": updated_at,
                "themes": themes,
            }))
        }

        ("POST", "/api/theme-admin/select") => {
            let mut base = store.get_setting(ADMIN_THEME_SETTING).ok().flatten()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .unwrap_or_else(|| json!({ "activeTheme": "noel", "particles": "auto", "customThemes": [] }));
            let next_theme = body.get("themeId").or_else(|| body.get("activeTheme")).and_then(|v| v.as_str()).unwrap_or("noel").to_string();
            let next_particles = body.get("particles").and_then(|v| v.as_str()).unwrap_or("auto").to_string();
            let ts = now_ms();
            if let Some(o) = base.as_object_mut() {
                o.insert("activeTheme".into(), json!(next_theme));
                o.insert("particles".into(), json!(next_particles));
                o.insert("updatedAt".into(), json!(ts));
            }
            let _ = store.set_setting(ADMIN_THEME_SETTING, &base.to_string());
            AdminResponse::ok(json!({
                "success": true,
                "activeTheme": next_theme,
                "particles": next_particles,
                "updatedAt": ts,
                "message": "Đã cập nhật theme sảnh!",
            }))
        }

        ("POST", "/api/theme-admin/upload") => {
            let name: String = body.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().chars().take(60).collect();
            if name.is_empty() {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Vui lòng nhập tên theme." }));
            }
            let data_url = body.get("dataUrl").and_then(|v| v.as_str()).unwrap_or("");
            let Some((img_bytes, ext)) = decode_image_data_url(data_url) else {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Chỉ hỗ trợ định dạng PNG, JPG hoặc WebP." }));
            };
            let tid = format!("custom_{}", now_secs());
            let fname = format!("{}{}", tid, ext);
            let themes_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data").join("themes");
            let _ = std::fs::create_dir_all(&themes_dir);
            if let Err(e) = std::fs::write(themes_dir.join(&fname), &img_bytes) {
                return AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e.to_string() }));
            }
            let mut base = store.get_setting(ADMIN_THEME_SETTING).ok().flatten()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .unwrap_or_else(|| json!({ "activeTheme": "noel", "particles": "auto", "customThemes": [] }));
            let desc: String = body.get("description").and_then(|v| v.as_str()).unwrap_or("Giao diện sảnh tùy chỉnh.").trim().chars().take(180).collect();
            let def_p = body.get("defaultParticles").and_then(|v| v.as_str()).unwrap_or("none");
            let entry = json!({
                "id": tid,
                "name": name,
                "tag": "Tùy chỉnh",
                "description": desc,
                "image": format!("/html5/assets_fvn/themes/{}", fname),
                "defaultParticles": def_p,
                "accent": "#5ce1ff",
                "builtin": false,
            });
            if let Some(arr) = base.get_mut("customThemes").and_then(|v| v.as_array_mut()) {
                arr.push(entry);
            } else {
                base["customThemes"] = json!([entry]);
            }
            if body.get("activate").and_then(|v| v.as_bool()).unwrap_or(true) {
                base["activeTheme"] = json!(tid);
            }
            base["updatedAt"] = json!(now_ms());
            let _ = store.set_setting(ADMIN_THEME_SETTING, &base.to_string());
            AdminResponse::ok(json!({
                "success": true,
                "activeTheme": base["activeTheme"],
                "message": format!("Đã thêm theme '{}' nguyên gốc không nén thành công!", name),
            }))
        }

        ("POST", "/api/theme-admin/replace") => {
            let tid = body.get("themeId").and_then(|v| v.as_str()).unwrap_or("").trim();
            if tid.is_empty() || tid == "default" || !tid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Chỉ hỗ trợ thay ảnh cho theme Halloween, Noel, Tết hoặc theme tùy chỉnh." }));
            }
            let data_url = body.get("dataUrl").and_then(|v| v.as_str()).unwrap_or("");
            let Some((img_bytes, ext)) = decode_image_data_url(data_url) else {
                return AdminResponse::status("400 Bad Request", json!({ "success": false, "message": "Chỉ hỗ trợ định dạng PNG, JPG hoặc WebP." }));
            };
            let fname = format!("theme_{}_hd_{}{}", tid, now_secs(), ext);
            let themes_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data").join("themes");
            let _ = std::fs::create_dir_all(&themes_dir);
            if let Err(e) = std::fs::write(themes_dir.join(&fname), &img_bytes) {
                return AdminResponse::status("500 Internal Server Error", json!({ "success": false, "message": e.to_string() }));
            }
            let img_url = format!("/html5/assets_fvn/themes/{}", fname);
            let mut base = store.get_setting(ADMIN_THEME_SETTING).ok().flatten()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .unwrap_or_else(|| json!({ "activeTheme": "noel", "particles": "auto", "customThemes": [], "imageOverrides": {} }));
            if matches!(tid, "halloween" | "noel" | "tet") {
                if base.get("imageOverrides").and_then(|v| v.as_object()).is_none() {
                    base["imageOverrides"] = json!({});
                }
                base["imageOverrides"][tid] = json!(img_url);
            } else if let Some(arr) = base.get_mut("customThemes").and_then(|v| v.as_array_mut()) {
                if let Some(t) = arr.iter_mut().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(tid)) {
                    t["image"] = json!(img_url);
                } else {
                    return AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy theme cần thay ảnh." }));
                }
            }
            base["updatedAt"] = json!(now_ms());
            let _ = store.set_setting(ADMIN_THEME_SETTING, &base.to_string());
            AdminResponse::ok(json!({
                "success": true,
                "image": img_url,
                "message": format!("Đã thay ảnh gốc không nén cho theme '{}'!", tid),
            }))
        }

        ("POST", "/api/theme-admin/delete") => {
            let tid = body.get("themeId").and_then(|v| v.as_str()).unwrap_or("").trim();
            let mut base = store.get_setting(ADMIN_THEME_SETTING).ok().flatten()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .unwrap_or_else(|| json!({ "activeTheme": "noel", "particles": "auto", "customThemes": [] }));
            let mut removed = false;
            if let Some(arr) = base.get_mut("customThemes").and_then(|v| v.as_array_mut()) {
                let before = arr.len();
                arr.retain(|x| x.get("id").and_then(|v| v.as_str()) != Some(tid));
                removed = arr.len() < before;
            }
            if !removed {
                return AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy theme tùy chỉnh cần xóa." }));
            }
            let _ = store.set_setting(ADMIN_THEME_SETTING, &base.to_string());
            AdminResponse::ok(json!({ "success": true, "message": format!("Đã xóa theme '{}'.", tid) }))
        }

        _ => AdminResponse::status("404 Not Found", json!({ "success": false, "message": "Không tìm thấy Admin Center API." })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_mail_and_giftcode_reject_unported_tank_reward() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_admin_mail_tank_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open test db");
        mail::ensure_mail_schema(&db).expect("create mail schema");
        let unported = [10000000u64, 99999999]
            .into_iter()
            .find(|id| !crate::engine::kits::is_ported(*id as i64))
            .expect("fixture must include an unported id");
        let rewards = [mail::MailReward {
            kind: "tank".into(),
            id: json!(unported),
            quantity: 1,
        }];
        assert!(insert_offline_mail(
            &db,
            "giftcode-unported",
            1,
            "test",
            "test",
            "test",
            &rewards,
        )
        .is_err());
        let count: i64 = db
            .with_conn(|c| {
                c.query_row("SELECT COUNT(*) FROM offline_mail_v1", [], |r| r.get(0))
                    .map_err(|e| e.to_string())
            })
            .expect("read mail count");
        assert_eq!(count, 0);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn admin_giftcode_save_rejects_unported_tank_before_persisting() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_admin_giftcode_save_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open test db");
        let unported = [10000000i64, 99999999]
            .into_iter()
            .find(|id| !crate::engine::kits::is_ported(*id))
            .expect("fixture must include an unported id");
        let (token, _) = create_admin_session("giftcode-test");
        let chat = ChatStore::new();
        let response = handle(
            "POST",
            "/api/admin-center/giftcodes/save",
            "",
            Some(&json!({"code":"UNPORTED-TANK","tankId":unported})),
            Some(&token),
            "127.0.0.1",
            Some(&db),
            &chat,
        );
        assert_eq!(response.status_line, "400 Bad Request");
        assert!(load_giftcodes(&db)["codes"].get("UNPORTED-TANK").is_none());
        state()
            .lock()
            .expect("admin state lock")
            .sessions
            .remove(&token);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn public_shop_catalog_hides_unported_tank_offers() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_public_shop_unported_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open test db");
        let unported = [10000000u64, 99999999]
            .into_iter()
            .find(|id| !crate::engine::kits::is_ported(*id as i64))
            .expect("fixture must include an unported id");
        save_shop_offers(
            &db,
            &[json!({
                "goodsId": 991004,
                "itemId": unported,
                "grantKind": "tank",
                "available": true,
                "payments": [{"coinType": 1, "price": 100, "quantity": 1}]
            })],
        )
        .expect("save custom offer");
        let catalog = public_shop_catalog_json(Some(&db));
        let visible = catalog["offers"].as_array().expect("catalog offers");
        assert!(visible.iter().all(|o| o["goodsId"] != 991004));
        invalidate_shop_cache();
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn pbkdf2_matches_python_hashlib_vector() {
        // Exact vector from: python -I -c "import hashlib; print(hashlib.pbkdf2_hmac('sha256', b'admin123', bytes.fromhex('00112233445566778899aabbccddeeff'), 1000).hex())"
        let got =
            pbkdf2_hmac_sha256_hex("admin123", "00112233445566778899aabbccddeeff", 1000).unwrap();
        assert_eq!(
            got,
            "f7ee5af46bc8d0ecfab1ec64ad031cacdfde80b4cbfa8713e43f4477fc185d81"
        );
        let rec =
            json!({ "salt": "00112233445566778899aabbccddeeff", "hash": got, "iterations": 1000 });
        assert!(verify_admin_password("admin123", &rec));
        assert!(!verify_admin_password("wrong", &rec));
    }

    #[test]
    fn parse_ymd_utc_correct() {
        assert_eq!(parse_ymd_utc("1970-01-01"), Some(0));
        assert_eq!(parse_ymd_utc("2026-12-14"), Some(1797206400));
        assert_eq!(parse_ymd_utc("invalid"), None);
    }

    #[test]
    fn youtube_id_extraction() {
        assert_eq!(
            extract_youtube_video_id("dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=10").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_youtube_video_id("https://youtu.be/dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(extract_youtube_video_id("bad"), None);
    }

    #[test]
    fn cosmetic_catalog_loads_avatars_and_decorations() {
        let items = base_cosmetic_catalog();
        assert!(
            items.len() >= 65,
            "expected >=65 cosmetics, got {}",
            items.len()
        );
        let c4 = items
            .iter()
            .filter(|x| x.get("containerType").and_then(|v| v.as_u64()) == Some(4))
            .count();
        let c7 = items
            .iter()
            .filter(|x| x.get("containerType").and_then(|v| v.as_u64()) == Some(7))
            .count();
        assert!(c4 >= 50 && c7 >= 8, "c4={} c7={}", c4, c7);
    }

    #[test]
    fn personal_giftcode_batch_enforces_single_use_and_one_per_account() {
        let p = std::env::temp_dir().join(format!(
            "bangbang_admin_gc_batch_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let _ = std::fs::remove_file(&p);
        let db = DbStore::open(&p).expect("open temp db");
        let _ua = db.register("ev_user_a", "pass1234").unwrap();
        let _ub = db.register("ev_user_b", "pass1234").unwrap();

        let (token, _) = create_admin_session("gc-batch-admin");
        let chat = ChatStore::new();
        let resp = handle(
            "POST",
            "/api/admin-center/giftcodes/generate-batch",
            "",
            Some(&json!({
                "prefix": "EVTEST",
                "count": 3,
                "codeLen": 8,
                "onePerAccountInBatch": true,
                "cash": 500,
                "description": "Event Test Batch"
            })),
            Some(&token),
            "127.0.0.1",
            Some(&db),
            &chat,
        );
        assert_eq!(resp.status_line, "200 OK");
        let codes: Vec<String> = resp.body["codes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        let batch_id = resp.body["batchId"].as_str().unwrap().to_string();
        assert_eq!(codes.len(), 3);
        assert!(codes.iter().all(|c| c.starts_with("EVTEST-")));

        // User A redeems code 0 -> succeeds
        let r1 = redeem_public_giftcode(&db, "ev_user_a", &codes[0]);
        assert_eq!(r1.status_line, "200 OK");
        // User B tries code 0 -> rejected (maxUses = 1 already exhausted)
        let r2 = redeem_public_giftcode(&db, "ev_user_b", &codes[0]);
        assert_eq!(r2.status_line, "409 Conflict");
        // User A tries code 1 from the SAME batch -> rejected (onePerAccountInBatch)
        let r3 = redeem_public_giftcode(&db, "ev_user_a", &codes[1]);
        assert_eq!(r3.status_line, "409 Conflict");
        // User B redeems code 1 -> succeeds
        let r4 = redeem_public_giftcode(&db, "ev_user_b", &codes[1]);
        assert_eq!(r4.status_line, "200 OK");

        // Delete batch cleans all 3 codes
        let del = handle(
            "POST",
            "/api/admin-center/giftcodes/delete-batch",
            "",
            Some(&json!({ "batchId": batch_id })),
            Some(&token),
            "127.0.0.1",
            Some(&db),
            &chat,
        );
        assert_eq!(del.status_line, "200 OK");
        let after = load_giftcodes(&db);
        assert!(codes.iter().all(|c| after["codes"].get(c).is_none()));
        state()
            .lock()
            .expect("admin state lock")
            .sessions
            .remove(&token);
        let _ = std::fs::remove_file(&p);
    }
}
