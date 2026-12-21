//! Phase 1 SQLite WAL database layer for `d:\BANGBANG_RUST\`.
//! Matches the exact schema of `bangbang.sqlite3` (`users`, `sessions`, `worlds`, `characters`,
//! `player_presence_log`, `settings`) and uses atomic transactions (`BEGIN ... COMMIT`) for all writes.

use crate::fixtures::{GameCatalog, DEFAULT_AVATAR_ID, DEFAULT_TANK_ID};
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SESSION_TTL_SECS: f64 = 3600.0 * 24.0;
const NATIVE_TOKEN_TTL_SECS: f64 = 300.0;
const HERO_RANK_CACHE_TTL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthSession {
    pub username: String,
    pub profile_id: u64,
    pub login_token: String,
    pub cookie: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CurrencyState {
    pub cash: i64,
    pub golden: i64,
    pub silver: i64,
    pub honor: i64,
    pub crystal: i64,
    pub present_point: i64,
}

impl Default for CurrencyState {
    fn default() -> Self {
        Self {
            cash: 1000,
            golden: 5000,
            silver: 10000,
            honor: 100,
            crystal: 50,
            present_point: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GarageTankRow {
    pub uuid: String,
    pub tank_id: u32,
    pub level: u8,
    pub exp: u32,
    pub ext_flag: u32,
    pub strengthen_level: u8,
    pub external_id: u32,
    pub war_count: u32,
    pub week_war_count: u32,
    pub container_type: u8,
    pub cash_hire: u8,
    pub coin_hire: u8,
    pub exist_time: u32,
    pub halo_id: u32,
    pub skin_frame_type: u8,
    pub own_time: u32,
    pub strengthen_count: u8,
    pub common_skill_id: u32,
    pub crystal_scheme_id: u8,
    pub talent_page_uuid: String,
    pub proficiency: u32,
    pub battle_gains: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OwnedTank {
    pub uuid: String,
    pub tank_id: u32,
    pub level: u8,
    pub strengthen_level: u8,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OwnedItem {
    pub item_id: u64,
    pub container_type: u32,
    pub count: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlayerProfile {
    pub profile_id: u64,
    pub username: String,
    pub name: String,
    pub char_uuid: String,
    pub level: u8,
    pub sex: u8,
    pub avatar_id: u32,
    pub vip_level: u8,
    pub elo: i32,
    pub currency: CurrencyState,
    pub tanks: Vec<OwnedTank>,
    pub items: Vec<OwnedItem>,
}

fn default_container_2() -> u32 {
    2
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PurchaseReceipt {
    pub goods_id: u64,
    pub item_id: u64,
    pub grant_kind: String,
    pub quantity: i32,
    pub coin_type: u8,
    pub total_cost: i64,
    pub currency: CurrencyState,
    #[serde(default = "default_container_2")]
    pub container: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TankMasteryRow {
    pub user_id: u64,
    pub tank_id: u32,
    pub mastery_points: i64,
    pub wins: i64,
    pub matches_played: i64,
}

#[derive(Debug, Clone)]
pub struct MapNpcSpawn {
    pub object_id: u32,
    pub template_id: u32,
    pub x: f32,
    pub y: f32,
    pub camp: u8,
    pub is_base: bool,
    pub max_hp: i32,
}

#[derive(Debug, Clone)]
pub struct MapGeometry {
    pub width: f32,
    pub height: f32,
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub spawns_camp1: Vec<(f32, f32)>,
    pub spawns_camp2: Vec<(f32, f32)>,
    /// Axis-aligned wall rectangles `[left, top, right, bottom]` for tank movement collision.
    pub movement_walls: Vec<(f32, f32, f32, f32)>,
    /// Axis-aligned wall rectangles `[left, top, right, bottom]` for projectile blocking.
    pub bullet_walls: Vec<(f32, f32, f32, f32)>,
    /// Map Base & Turret NPC spawns parsed from `battle_map_<id>.npcs`.
    pub npcs: Vec<MapNpcSpawn>,
}

impl Default for MapGeometry {
    fn default() -> Self {
        Self {
            width: 1440.0,
            height: 936.0,
            min_x: 72.0,
            min_y: 72.0,
            max_x: 1368.0,
            max_y: 864.0,
            spawns_camp1: vec![(444.0, 612.0)],
            spawns_camp2: vec![(780.0, 804.0)],
            movement_walls: Vec::new(),
            bullet_walls: Vec::new(),
            npcs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BagItemRow {
    pub uuid: String,
    pub template_id: u32,
    pub life_time: u32,
    pub ext_flag: u32,
    pub count: i32,
    pub level: u8,
    pub upgrade_level: u8,
    pub exp: i32,
    pub rank: u8,
    pub upgrade_cost: i32,
    pub rank_cost: i32,
    pub create_time: u32,
    pub slot_no: i16,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlockedIpRow {
    pub ip: String,
    pub reason: String,
    pub created_at: i64,
    pub expires_at: i64,
}

#[derive(Debug)]
struct HeroRankCache {
    built_at: Instant,
    ranks: Arc<Vec<serde_json::Value>>,
    by_pid: Arc<std::collections::HashMap<u64, serde_json::Value>>,
}

#[derive(Debug)]
struct RankedBoardCache {
    built_at: Instant,
    season_id: i64,
    rows: Arc<Vec<serde_json::Value>>,
}

#[derive(Debug, Clone)]
pub struct DbStore {
    conn: Arc<Mutex<Connection>>,
    path: PathBuf,
    hero_rank_cache: Arc<RwLock<Option<HeroRankCache>>>,
    hero_rank_refresh_lock: Arc<Mutex<()>>,
    hero_rank_refreshing: Arc<std::sync::atomic::AtomicBool>,
    ranked_board_cache: Arc<RwLock<std::collections::HashMap<String, RankedBoardCache>>>,
    ranked_board_refresh_lock: Arc<Mutex<()>>,
}

fn now_secs_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

fn now_secs_i64() -> i64 {
    now_secs_f64() as i64
}

fn now_ms_i64() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn random_hex(num_bytes: usize) -> String {
    let mut bytes = vec![0u8; num_bytes];
    rand::thread_rng().fill_bytes(&mut bytes);
    let mut out = String::with_capacity(num_bytes * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

/// Exact password hash matching `server/auth_store.py`: `sha256((salt + password).encode('utf-8')).hexdigest()`.
pub fn hash_password(password: &str, salt: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(password.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{:02x}", b);
    }
    out
}

fn registration_contacts(email: &str, phone: &str) -> Result<(String, String), String> {
    let email = email.trim();
    if email.is_empty() {
        return Err("Vui lòng nhập email.".into());
    }
    let (local, domain) = email.split_once('@').unwrap_or_default();
    let valid_domain = domain.contains('.')
        && domain.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        });
    if email.len() > 254
        || !(1..=64).contains(&local.len())
        || !valid_domain
        || local.starts_with('.')
        || local.ends_with('.')
        || local.contains("..")
        || !local
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&c))
    {
        return Err("Địa chỉ email không hợp lệ.".into());
    }
    if phone.trim().is_empty() {
        return Err("Vui lòng nhập số điện thoại.".into());
    }
    let compact: String = phone
        .trim()
        .chars()
        .filter(|c| !matches!(c, ' ' | '.' | '-'))
        .collect();
    let number = compact
        .strip_prefix("+84")
        .or_else(|| compact.strip_prefix('0'))
        .unwrap_or("");
    if number.len() != 9
        || !number.starts_with(['3', '5', '7', '8', '9'])
        || !number.bytes().all(|c| c.is_ascii_digit())
    {
        return Err("Số di động Việt Nam không hợp lệ. Ví dụ 0912345678 hoặc +84912345678.".into());
    }
    Ok((email.to_owned(), format!("+84{number}")))
}

impl DbStore {
    /// Opens (or creates) an isolated SQLite database at `path`, enables WAL mode + foreign keys,
    /// and ensures Phase 1 tables exist without altering any existing table columns.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let path_buf = path.as_ref().to_path_buf();
        if let Some(parent) = path_buf.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create DB parent dir: {}", e))?;
            }
        }

        let conn = Connection::open(&path_buf)
            .map_err(|e| format!("failed to open SQLite DB '{}': {}", path_buf.display(), e))?;

        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| format!("failed to configure SQLite PRAGMAs: {}", e))?;

        Self::ensure_schema(&conn)?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: path_buf,
            hero_rank_cache: Arc::new(RwLock::new(None)),
            hero_rank_refresh_lock: Arc::new(Mutex::new(())),
            hero_rank_refreshing: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            ranked_board_cache: Arc::new(RwLock::new(std::collections::HashMap::new())),
            ranked_board_refresh_lock: Arc::new(Mutex::new(())),
        })
    }

    /// Opens a separate read-only SQLite connection for heavy SELECT queries (WAL lets readers
    /// run completely concurrently without contending on `self.conn`). Returns `None` for
    /// `:memory:` / non-file DBs so callers can fall back to `self.conn`.
    fn open_read_conn(&self) -> Option<Connection> {
        let p = self.path.as_os_str();
        if p.is_empty() || p == ":memory:" || !self.path.is_file() {
            return None;
        }
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(&self.path, flags).ok()?;
        let _ = conn.execute_batch("PRAGMA busy_timeout = 2000; PRAGMA query_only = ON;");
        Some(conn)
    }

    /// Runs a read-only closure on a dedicated read-only SQLite connection when backed by a file,
    /// falling back to `self.conn` for `:memory:` databases.
    pub fn with_read_conn<T, F>(&self, f: F) -> Result<T, String>
    where
        F: FnOnce(&Connection) -> Result<T, String>,
    {
        if let Some(conn) = self.open_read_conn() {
            f(&conn)
        } else {
            let conn = self.conn.lock().expect("db mutex poisoned");
            f(&conn)
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn ensure_schema(conn: &Connection) -> Result<(), String> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS users (
                username TEXT PRIMARY KEY,
                salt TEXT NOT NULL,
                pw TEXT NOT NULL,
                created INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS registration_contacts (
                username TEXT PRIMARY KEY REFERENCES users(username) ON DELETE CASCADE,
                email TEXT NOT NULL,
                phone TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS sessions (
                token TEXT PRIMARY KEY,
                username TEXT NOT NULL REFERENCES users(username),
                cookie TEXT NOT NULL,
                exp REAL NOT NULL
            );
            CREATE TABLE IF NOT EXISTS worlds (
                profile_id INTEGER PRIMARY KEY,
                state TEXT NOT NULL,
                arena TEXT,
                updated_ms INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS characters (
                profile_id INTEGER PRIMARY KEY REFERENCES worlds(profile_id),
                username TEXT UNIQUE NOT NULL REFERENCES users(username)
            );
            CREATE TABLE IF NOT EXISTS garage (
                profile_id INTEGER NOT NULL REFERENCES worlds(profile_id),
                ordinal INTEGER NOT NULL,
                uuid TEXT NOT NULL,
                tank_id INTEGER NOT NULL,
                data TEXT NOT NULL,
                PRIMARY KEY(profile_id, uuid)
            );
            CREATE TABLE IF NOT EXISTS inventory (
                profile_id INTEGER NOT NULL REFERENCES worlds(profile_id),
                container INTEGER NOT NULL,
                slot_no INTEGER NOT NULL,
                uuid TEXT NOT NULL,
                data TEXT NOT NULL,
                PRIMARY KEY(profile_id, container, slot_no, uuid)
            );
            CREATE TABLE IF NOT EXISTS rank_entries (
                season_id INTEGER NOT NULL,
                entry_key TEXT NOT NULL,
                profile_id INTEGER NOT NULL,
                owner_id INTEGER NOT NULL,
                is_bot INTEGER NOT NULL DEFAULT 0,
                object_id INTEGER NOT NULL DEFAULT 0,
                rating INTEGER NOT NULL DEFAULT 1000,
                played INTEGER NOT NULL DEFAULT 0,
                wins INTEGER NOT NULL DEFAULT 0,
                losses INTEGER NOT NULL DEFAULT 0,
                draws INTEGER NOT NULL DEFAULT 0,
                updated_ms INTEGER NOT NULL DEFAULT 0,
                data TEXT NOT NULL DEFAULT '{}',
                PRIMARY KEY(season_id, entry_key)
            );
            CREATE TABLE IF NOT EXISTS player_presence_log (
                username TEXT PRIMARY KEY,
                last_ip TEXT NOT NULL DEFAULT '',
                last_login_at INTEGER NOT NULL DEFAULT 0,
                last_logout_at INTEGER NOT NULL DEFAULT 0,
                total_online_sec INTEGER NOT NULL DEFAULT 0,
                login_count INTEGER NOT NULL DEFAULT 0,
                ip_history TEXT NOT NULL DEFAULT '[]'
            );
            CREATE TABLE IF NOT EXISTS settings (
                name TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS player_friends (
                owner_user TEXT NOT NULL,
                friend_user TEXT NOT NULL,
                created_ms INTEGER NOT NULL,
                PRIMARY KEY (owner_user, friend_user)
            );
            CREATE TABLE IF NOT EXISTS tank_mastery (
                user_id INTEGER NOT NULL,
                tank_id INTEGER NOT NULL,
                mastery_points INTEGER NOT NULL DEFAULT 0,
                wins INTEGER NOT NULL DEFAULT 0,
                matches_played INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (user_id, tank_id)
            );
            CREATE TABLE IF NOT EXISTS blocked_ips (
                ip TEXT PRIMARY KEY,
                reason TEXT NOT NULL DEFAULT '',
                created_at INTEGER NOT NULL DEFAULT 0,
                expires_at INTEGER NOT NULL DEFAULT 0,
                created_by TEXT NOT NULL DEFAULT 'admin'
            );
            CREATE TABLE IF NOT EXISTS rank_seasons (
                id INTEGER PRIMARY KEY,
                starts_at INTEGER NOT NULL,
                ends_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS match_history (
                profile_id INTEGER NOT NULL,
                match_uuid TEXT NOT NULL,
                season_id INTEGER NOT NULL REFERENCES rank_seasons(id) ON DELETE CASCADE,
                ended_ms INTEGER NOT NULL,
                ranked INTEGER NOT NULL,
                summary TEXT NOT NULL,
                PRIMARY KEY(profile_id, match_uuid)
            );",
        )
        .map_err(|e| format!("failed to ensure Phase 1 SQLite schema: {}", e))
    }

    /// Runs `PRAGMA quick_check;` and returns `"ok"` if the DB is healthy.
    pub fn quick_check(&self) -> Result<String, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row("PRAGMA quick_check;", [], |row| row.get::<_, String>(0))
            .map_err(|e| format!("quick_check failed: {}", e))
    }

    /// Returns the active journal mode (expected `"wal"`).
    pub fn journal_mode(&self) -> Result<String, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row("PRAGMA journal_mode;", [], |row| row.get::<_, String>(0))
            .map_err(|e| format!("journal_mode query failed: {}", e))
    }

    /// Registers a new account, initializes its `worlds` + `characters` rows, and creates a session
    /// inside a single atomic SQLite transaction (`BEGIN ... COMMIT`).
    pub fn register(&self, username: &str, password: &str) -> Result<AuthSession, String> {
        self.create_account(username, password, None)
    }

    /// Public web registration requires both contacts. Existing internal fixtures
    /// and legacy accounts have no contact row.
    pub fn register_with_contacts(
        &self,
        username: &str,
        password: &str,
        email: &str,
        phone: &str,
    ) -> Result<AuthSession, String> {
        self.create_account(
            username,
            password,
            Some(registration_contacts(email, phone)?),
        )
    }

    fn create_account(
        &self,
        username: &str,
        password: &str,
        contacts: Option<(String, String)>,
    ) -> Result<AuthSession, String> {
        let uname = username.trim();
        if uname.len() < 3 || uname.len() > 32 {
            return Err("Tên tài khoản phải từ 3 đến 32 ký tự.".to_string());
        }
        if password.len() < 3 {
            return Err("Mật khẩu phải có ít nhất 3 ký tự.".to_string());
        }

        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn
            .transaction()
            .map_err(|e| format!("failed to begin register tx: {}", e))?;

        let exists: Option<String> = tx
            .query_row(
                "SELECT username FROM users WHERE username = ?1",
                params![uname],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("user lookup failed: {}", e))?;
        if exists.is_some() {
            return Err(format!("Tài khoản '{}' đã tồn tại.", uname));
        }

        let salt = random_hex(8);
        let pw_hash = hash_password(password, &salt);
        let now_s = now_secs_i64();
        let now_ms = now_ms_i64();

        tx.execute(
            "INSERT INTO users(username, salt, pw, created) VALUES(?1, ?2, ?3, ?4)",
            params![uname, salt, pw_hash, now_s],
        )
        .map_err(|e| format!("failed to insert user: {}", e))?;

        if let Some((email, phone)) = contacts {
            tx.execute(
                "INSERT INTO registration_contacts(username,email,phone) VALUES(?1,?2,?3)",
                params![uname, email, phone],
            )
            .map_err(|_| "Không lưu được thông tin liên hệ.".to_string())?;
        }

        let profile_id = Self::ensure_character_tx(&tx, uname, now_ms)?;
        let token = random_hex(16);
        let cookie = random_hex(16);
        let exp = now_secs_f64() + SESSION_TTL_SECS;

        tx.execute(
            "INSERT INTO sessions(token, username, cookie, exp) VALUES(?1, ?2, ?3, ?4)",
            params![token, uname, cookie, exp],
        )
        .map_err(|e| format!("failed to insert session: {}", e))?;

        tx.commit()
            .map_err(|e| format!("failed to commit register tx: {}", e))?;

        Ok(AuthSession {
            username: uname.to_string(),
            profile_id,
            login_token: token,
            cookie,
        })
    }

    /// Authenticates an existing user, updates presence log, and issues a session inside one transaction.
    pub fn login(
        &self,
        username: &str,
        password: &str,
        client_ip: &str,
    ) -> Result<AuthSession, String> {
        let uname = username.trim();
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn
            .transaction()
            .map_err(|e| format!("failed to begin login tx: {}", e))?;

        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT salt, pw FROM users WHERE username = ?1",
                params![uname],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("login lookup failed: {}", e))?;

        let (salt, expected_pw) =
            row.ok_or_else(|| "Tài khoản hoặc mật khẩu không đúng.".to_string())?;
        if hash_password(password, &salt) != expected_pw {
            return Err("Tài khoản hoặc mật khẩu không đúng.".to_string());
        }

        let now_s = now_secs_i64();
        let now_ms = now_ms_i64();
        let profile_id = Self::ensure_character_tx(&tx, uname, now_ms)?;

        let token = random_hex(16);
        let cookie = random_hex(16);
        let exp = now_secs_f64() + SESSION_TTL_SECS;

        tx.execute(
            "INSERT INTO sessions(token, username, cookie, exp) VALUES(?1, ?2, ?3, ?4)",
            params![token, uname, cookie, exp],
        )
        .map_err(|e| format!("failed to create session: {}", e))?;

        tx.execute(
            "INSERT INTO player_presence_log(username, last_ip, last_login_at, login_count)
             VALUES(?1, ?2, ?3, 1)
             ON CONFLICT(username) DO UPDATE SET
               last_ip = excluded.last_ip,
               last_login_at = excluded.last_login_at,
               login_count = player_presence_log.login_count + 1",
            params![uname, client_ip, now_s],
        )
        .map_err(|e| format!("failed to update presence log: {}", e))?;

        tx.commit()
            .map_err(|e| format!("failed to commit login tx: {}", e))?;

        Ok(AuthSession {
            username: uname.to_string(),
            profile_id,
            login_token: token,
            cookie,
        })
    }

    /// Validates an HTTP cookie from `sessions` and mints a fresh 5-minute native `loginToken` for C51.
    pub fn restore_session_by_cookie(&self, cookie: &str) -> Result<Option<AuthSession>, String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn
            .transaction()
            .map_err(|e| format!("failed to begin restore tx: {}", e))?;

        let now = now_secs_f64();
        let username: Option<String> = tx
            .query_row(
                "SELECT username FROM sessions WHERE cookie = ?1 AND exp > ?2 ORDER BY exp DESC LIMIT 1",
                params![cookie, now],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("cookie query failed: {}", e))?;

        let Some(uname) = username else {
            return Ok(None);
        };

        let profile_id = Self::ensure_character_tx(&tx, &uname, now_ms_i64())?;
        let native_token = random_hex(16);
        let native_exp = now + NATIVE_TOKEN_TTL_SECS;

        tx.execute(
            "INSERT INTO sessions(token, username, cookie, exp) VALUES(?1, ?2, ?3, ?4)",
            params![
                native_token,
                uname,
                format!("native:{}", cookie),
                native_exp
            ],
        )
        .map_err(|e| format!("failed to mint native token: {}", e))?;

        tx.commit()
            .map_err(|e| format!("failed to commit restore tx: {}", e))?;

        Ok(Some(AuthSession {
            username: uname,
            profile_id,
            login_token: native_token,
            cookie: cookie.to_string(),
        }))
    }

    /// Validates a native `loginToken` sent in WebSocket `AUTH` (`C51`).
    pub fn verify_native_token(&self, username: &str, token: &str) -> Result<Option<u64>, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let now = now_secs_f64();
        let matched: Option<String> = conn
            .query_row(
                "SELECT username FROM sessions WHERE token = ?1 AND username = ?2 AND exp > ?3",
                params![token, username, now],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("token verification query failed: {}", e))?;

        if matched.is_none() {
            return Ok(None);
        }

        let pid: Option<i64> = conn
            .query_row(
                "SELECT profile_id FROM characters WHERE username = ?1",
                params![username],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("character lookup failed: {}", e))?;

        Ok(pid.map(|id| id as u64))
    }

    /// Deletes all session rows belonging to `cookie` inside a transaction.
    pub fn logout_cookie(&self, cookie: &str) -> Result<usize, String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn
            .transaction()
            .map_err(|e| format!("failed to begin logout tx: {}", e))?;
        let removed = tx
            .execute(
                "DELETE FROM sessions WHERE cookie = ?1 OR cookie = ?2",
                params![cookie, format!("native:{}", cookie)],
            )
            .map_err(|e| format!("failed to delete session: {}", e))?;
        tx.commit()
            .map_err(|e| format!("failed to commit logout tx: {}", e))?;
        Ok(removed)
    }

    pub fn user_count(&self) -> Result<i64, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .map_err(|e| format!("count users failed: {}", e))
    }

    // ==================== PHASE 2: Profile, Garage, Inventory, Friends, Mastery ====================

    /// `parse_world_state` + the authoritative Python wallet/bag (`py_storage`).
    fn parse_world_state_db(
        conn: &Connection,
        profile_id: u64,
        username: &str,
        state_str: &str,
    ) -> PlayerProfile {
        let mut p = Self::parse_world_state(profile_id, username, state_str);
        if let Some(w) = crate::py_storage::read_wallet(conn, profile_id) {
            p.currency = CurrencyState {
                cash: w[0],
                golden: w[1],
                silver: w[2],
                honor: w[3],
                crystal: w[4],
                present_point: w[5],
            };
        }
        if let Some(inv) = crate::py_storage::read_inventory(conn, profile_id) {
            p.items = crate::py_storage::aggregate(&inv)
                .into_iter()
                .map(|(item_id, container_type, count)| OwnedItem {
                    item_id,
                    container_type,
                    count: count.min(i32::MAX as i64) as i32,
                })
                .collect();
        }
        p
    }

    fn persist_wallet(conn: &Connection, profile_id: u64, c: &CurrencyState) -> Result<(), String> {
        crate::py_storage::write_wallet(
            conn,
            profile_id,
            [
                c.cash,
                c.golden,
                c.silver,
                c.honor,
                c.crystal,
                c.present_point,
            ],
        )
    }

    fn persist_items(
        conn: &Connection,
        profile_id: u64,
        items: &[OwnedItem],
    ) -> Result<(), String> {
        let mut inv = crate::py_storage::read_inventory(conn, profile_id).unwrap_or_default();
        let targets: Vec<(u64, u32, i64)> = items
            .iter()
            .map(|i| (i.item_id, i.container_type, i64::from(i.count.max(0))))
            .collect();
        crate::py_storage::reconcile(&mut inv, &targets);
        crate::py_storage::write_inventory(conn, profile_id, &inv)
    }

    fn parse_world_state(profile_id: u64, username: &str, state_str: &str) -> PlayerProfile {
        let v: serde_json::Value =
            serde_json::from_str(state_str).unwrap_or_else(|_| serde_json::json!({}));
        let name = v
            .get("name")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(username)
            .to_string();
        let char_uuid = v
            .get("char_uuid")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("char-{}", profile_id));
        let level = v.get("level").and_then(|x| x.as_u64()).unwrap_or(30) as u8;
        let sex = v.get("sex").and_then(|x| x.as_u64()).unwrap_or(1) as u8;
        let avatar_id = v
            .get("avatar")
            .and_then(|x| x.as_u64())
            .map(|n| n as u32)
            .filter(|&n| n > 0)
            .unwrap_or(DEFAULT_AVATAR_ID);
        let vip_level =
            v.get("vip_level")
                .and_then(|x| x.as_u64())
                .unwrap_or(0)
                .max(v.get("vip").and_then(|x| x.as_u64()).unwrap_or(0))
                .max(v.get("vipLevel").and_then(|x| x.as_u64()).unwrap_or(0)) as u8;
        let elo = v.get("elo").and_then(|x| x.as_i64()).unwrap_or(1200) as i32;

        let cur = v.get("currency");
        let currency = CurrencyState {
            cash: cur
                .and_then(|c| c.get("cash"))
                .and_then(|x| x.as_i64())
                .unwrap_or(1000),
            golden: cur
                .and_then(|c| c.get("golden"))
                .and_then(|x| x.as_i64())
                .unwrap_or(5000),
            silver: cur
                .and_then(|c| c.get("silver"))
                .and_then(|x| x.as_i64())
                .unwrap_or(10000),
            honor: cur
                .and_then(|c| c.get("honor"))
                .and_then(|x| x.as_i64())
                .unwrap_or(100),
            crystal: cur
                .and_then(|c| c.get("crystal"))
                .and_then(|x| x.as_i64())
                .unwrap_or(50),
            present_point: cur
                .and_then(|c| c.get("present_point"))
                .and_then(|x| x.as_i64())
                .unwrap_or(0),
        };

        let mut tanks: Vec<OwnedTank> = v
            .get("tanks")
            .and_then(|x| serde_json::from_value(x.clone()).ok())
            .unwrap_or_default();

        if tanks.is_empty() {
            let primary_id = v
                .get("tank_id")
                .and_then(|x| x.as_u64())
                .map(|n| n as u32)
                .filter(|&n| n > 0)
                .unwrap_or(DEFAULT_TANK_ID);
            let primary_lv = v.get("tank_level").and_then(|x| x.as_u64()).unwrap_or(10) as u8;
            let primary_str = v.get("tank_strength").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
            let catalog = GameCatalog::shared();
            let mut starter = catalog.starter_garage_tanks();
            if !starter.contains(&primary_id) {
                starter.insert(0, primary_id);
            }
            for (idx, tid) in starter.into_iter().enumerate() {
                let is_sel = tid == primary_id || (idx == 0 && primary_id == DEFAULT_TANK_ID);
                tanks.push(OwnedTank {
                    uuid: format!("tank-{}", tid),
                    tank_id: tid,
                    level: if is_sel { primary_lv } else { 10 },
                    strengthen_level: if is_sel { primary_str } else { 0 },
                    selected: is_sel,
                });
            }
        }

        let items: Vec<OwnedItem> = v
            .get("items")
            .and_then(|x| serde_json::from_value(x.clone()).ok())
            .unwrap_or_default();

        PlayerProfile {
            profile_id,
            username: username.to_string(),
            name,
            char_uuid,
            level,
            sex,
            avatar_id,
            vip_level,
            elo,
            currency,
            tanks,
            items,
        }
    }

    fn parse_garage_row(uuid: String, tank_id: u32, data_str: &str) -> GarageTankRow {
        let v: serde_json::Value =
            serde_json::from_str(data_str).unwrap_or_else(|_| serde_json::json!({}));
        let u = |k: &str, def: u64| v.get(k).and_then(|x| x.as_u64()).unwrap_or(def);
        GarageTankRow {
            uuid,
            tank_id,
            level: u("level", 1) as u8,
            exp: u("n_exp", 0) as u32,
            ext_flag: u("ext_flag", 0) as u32,
            strengthen_level: u("stth_level", 0) as u8,
            external_id: crate::tank_skins::sanitize_external_id(
                tank_id as i64,
                u("external_id", 0) as u32,
            ),
            war_count: u("war_count", 0) as u32,
            week_war_count: u("week_war_count", 0) as u32,
            container_type: u("cont_type", 0) as u8,
            cash_hire: u("cash_hire", 0) as u8,
            coin_hire: u("coin_hire", 0) as u8,
            exist_time: u("exist_time", 0) as u32,
            halo_id: u("halo_id", 0) as u32,
            skin_frame_type: u("skin_frame_type", 0) as u8,
            own_time: u("own_time", 0) as u32,
            strengthen_count: u("stth_count", 0) as u8,
            common_skill_id: u("com_skill_id", 0) as u32,
            crystal_scheme_id: u("crystal_scheme_id", 0) as u8,
            talent_page_uuid: v
                .get("tal_page_uuid")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            proficiency: u("prof_val", 0) as u32,
            battle_gains: v.get("battle_gains").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
        }
    }

    /// Loads real tank instances (including `external_id` skins, `level`, `ext_flag`, `skin_frame_type`)
    /// from the `garage` table in `bangbang_test.sqlite3`.
    pub fn load_garage_tanks(&self, profile_id: u64) -> Result<Vec<GarageTankRow>, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn
            .prepare(
                "SELECT uuid, tank_id, data FROM garage WHERE profile_id = ?1 ORDER BY ordinal ASC",
            )
            .map_err(|e| format!("prepare load_garage_tanks failed: {}", e))?;
        let rows = stmt
            .query_map(params![profile_id as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)? as u32,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| format!("query load_garage_tanks failed: {}", e))?;

        let mut out = Vec::new();
        for row in rows {
            let (uuid, tank_id, data_str) = row.map_err(|e| e.to_string())?;
            out.push(Self::parse_garage_row(uuid, tank_id, &data_str));
        }
        Ok(out)
    }

    /// Atomically sets a tank as primary (`ext_flag |= 2`, clearing bit 2 on previous primary)
    /// inside `garage` and updates `worlds.state.tank_id`. Returns the modified rows (old primary first, new primary last)
    /// so WebSocket `C200` can emit `S1151` (`op = 8`) packets.
    pub fn set_primary_tank(
        &self,
        profile_id: u64,
        target_uuid: &str,
    ) -> Result<Vec<GarageTankRow>, String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn
            .transaction()
            .map_err(|e| format!("begin set_primary_tank tx failed: {}", e))?;

        let rows: Vec<(String, u32, String)> = {
            let mut stmt = tx
                .prepare("SELECT uuid, tank_id, data FROM garage WHERE profile_id = ?1 ORDER BY ordinal ASC")
                .map_err(|e| format!("prepare set_primary_tank failed: {}", e))?;
            let mapped = stmt
                .query_map(params![profile_id as i64], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)? as u32,
                        r.get::<_, String>(2)?,
                    ))
                })
                .map_err(|e| format!("query set_primary_tank failed: {}", e))?;
            let mut acc = Vec::new();
            for r in mapped {
                acc.push(r.map_err(|e| e.to_string())?);
            }
            acc
        };

        let Some((_, target_tank_id, _)) = rows.iter().find(|(u, _, _)| u == target_uuid) else {
            return Err(format!("Không tìm thấy tank '{}' trong gara.", target_uuid));
        };
        let target_tank_id = *target_tank_id;

        let mut updated_old = Vec::new();
        let mut updated_target: Option<GarageTankRow> = None;

        for (uuid, tank_id, data_str) in rows {
            let mut v: serde_json::Value =
                serde_json::from_str(&data_str).unwrap_or_else(|_| serde_json::json!({}));
            let cur_flag = v.get("ext_flag").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
            if uuid == target_uuid {
                let new_flag = cur_flag | 2;
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("ext_flag".to_string(), serde_json::json!(new_flag));
                }
                let new_str = serde_json::to_string(&v).map_err(|e| e.to_string())?;
                tx.execute(
                    "UPDATE garage SET data = ?1 WHERE profile_id = ?2 AND uuid = ?3",
                    params![new_str, profile_id as i64, uuid],
                )
                .map_err(|e| format!("update target primary tank failed: {}", e))?;
                updated_target = Some(Self::parse_garage_row(uuid, tank_id, &new_str));
            } else if (cur_flag & 2) != 0 {
                let new_flag = cur_flag & !2;
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("ext_flag".to_string(), serde_json::json!(new_flag));
                }
                let new_str = serde_json::to_string(&v).map_err(|e| e.to_string())?;
                tx.execute(
                    "UPDATE garage SET data = ?1 WHERE profile_id = ?2 AND uuid = ?3",
                    params![new_str, profile_id as i64, uuid],
                )
                .map_err(|e| format!("clear old primary tank failed: {}", e))?;
                updated_old.push(Self::parse_garage_row(uuid, tank_id, &new_str));
            }
        }

        // Keep worlds.state.tank_id synchronized for profile/Christmas/battle lookups
        if let Ok(Some(state_str)) = tx
            .query_row(
                "SELECT state FROM worlds WHERE profile_id = ?1",
                params![profile_id as i64],
                |r| r.get::<_, String>(0),
            )
            .optional()
        {
            if let Ok(mut st) = serde_json::from_str::<serde_json::Value>(&state_str) {
                if let Some(obj) = st.as_object_mut() {
                    obj.insert("tank_id".to_string(), serde_json::json!(target_tank_id));
                    obj.insert(
                        "selected_tank_uuid".to_string(),
                        serde_json::json!(target_uuid),
                    );
                }
                if let Ok(st_str) = serde_json::to_string(&st) {
                    let _ = tx.execute(
                        "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
                        params![st_str, now_ms_i64(), profile_id as i64],
                    );
                }
            }
        }

        tx.commit()
            .map_err(|e| format!("commit set_primary_tank tx failed: {}", e))?;

        if let Some(target_row) = updated_target {
            updated_old.push(target_row);
        }
        Ok(updated_old)
    }

    /// Loads real bag items for `container_type` from the `inventory` table in `bangbang_test.sqlite3`.
    pub fn load_bag_container(&self, profile_id: u64, container_type: u32) -> Vec<BagItemRow> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        if let Some(inv) = crate::py_storage::read_inventory(&conn, profile_id) {
            let items = inv
                .get(&container_type.to_string())
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut out = Vec::new();
            for v in items {
                let u = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
                let i = |k: &str| v.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
                if u("template_id") == 0 || i("count") <= 0 {
                    continue;
                }
                out.push(BagItemRow {
                    uuid: v
                        .get("uuid")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    template_id: u("template_id") as u32,
                    life_time: u("life_time") as u32,
                    ext_flag: u("ext_flag") as u32,
                    count: i("count") as i32,
                    level: u("level") as u8,
                    upgrade_level: u("up_level") as u8,
                    exp: i("exp") as i32,
                    rank: u("rank") as u8,
                    upgrade_cost: i("up_cost") as i32,
                    rank_cost: i("rank_cost") as i32,
                    create_time: u("create_time") as u32,
                    slot_no: i("slot_no") as i16,
                });
            }
            out.sort_by_key(|r| r.slot_no);
            return out;
        }
        let Ok(mut stmt) = conn.prepare(
            "SELECT slot_no, uuid, data FROM inventory WHERE profile_id = ?1 AND container = ?2 ORDER BY slot_no ASC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![profile_id as i64, container_type as i64], |r| {
            Ok((
                r.get::<_, i64>(0)? as i16,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (slot_no, uuid, data_str) in rows.flatten() {
            let v: serde_json::Value =
                serde_json::from_str(&data_str).unwrap_or_else(|_| serde_json::json!({}));
            let u = |k: &str, def: u64| v.get(k).and_then(|x| x.as_u64()).unwrap_or(def);
            let i = |k: &str, def: i64| v.get(k).and_then(|x| x.as_i64()).unwrap_or(def);
            let template_id = u("template_id", u("item_id", 0)) as u32;
            if template_id == 0 {
                continue;
            }
            out.push(BagItemRow {
                uuid,
                template_id,
                life_time: u("life_time", 0) as u32,
                ext_flag: u("ext_flag", 0) as u32,
                count: i("count", 1) as i32,
                level: u("level", 1) as u8,
                upgrade_level: u("upgrade_level", 0) as u8,
                exp: i("exp", 0) as i32,
                rank: u("rank", 0) as u8,
                upgrade_cost: i("upgrade_cost", 0) as i32,
                rank_cost: i("rank_cost", 0) as i32,
                create_time: u("create_time", 0) as u32,
                slot_no,
            });
        }
        out
    }

    /// Atomic `C204` StrengthenTank: increments `stth_level` (up to 5) & `stth_count`, deducts silver.
    /// Atomic `C204` StrengthenTank: validates & deducts exact strengthening materials from
    /// `py_storage` inventory (matching `m8_garage_catalog.json`), then increases `stth_level` by 1.
    pub fn strengthen_tank_by_uuid(
        &self,
        profile_id: u64,
        tank_uuid: &str,
    ) -> Result<(GarageTankRow, CurrencyState), String> {
        let recipes = garage_recipe_catalog();
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let (tank_id, data_str): (u32, String) = tx
            .query_row(
                "SELECT tank_id, data FROM garage WHERE profile_id = ?1 AND uuid = ?2",
                params![profile_id as i64, tank_uuid],
                |r| Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?)),
            )
            .map_err(|_| "Không tìm thấy tank trong gara.".to_string())?;

        let mut v: serde_json::Value =
            serde_json::from_str(&data_str).unwrap_or_else(|_| serde_json::json!({}));
        let cur_lv = v.get("level").and_then(|x| x.as_u64()).unwrap_or(1) as u8;
        let cur_stth = v.get("stth_level").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
        let cur_cnt = v.get("stth_count").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
        let fallback_max: u8 = match cur_lv {
            1 => 6,
            2 => 8,
            _ => 10,
        };
        let max_stth: u8 = recipes
            .max_stth
            .get(&(tank_id, cur_lv))
            .copied()
            .filter(|&m| m > 0)
            .or_else(|| {
                tx.query_row(
                    "SELECT MAX(CAST(nLevel AS INTEGER)) FROM client_TankStrengthenTemplate_table WHERE CAST(nTankId AS INTEGER) = ?1 AND CAST(nTankLevel AS INTEGER) = ?2",
                    params![tank_id as i64, cur_lv as i64],
                    |r| r.get::<_, Option<i64>>(0),
                )
                .ok()
                .flatten()
                .filter(|&m| m > 0)
                .map(|m| m as u8)
            })
            .unwrap_or(fallback_max);
        if cur_stth >= max_stth {
            return Err(format!(
                "Tank đã đạt tối đa cường hóa của cấp này (CH{}). Hãy nâng cấp tank!",
                max_stth
            ));
        }

        let next_stth = cur_stth + 1;
        let costs = recipes
            .strengthen_costs
            .get(&(tank_id, cur_lv, next_stth))
            .ok_or_else(|| "Công thức cường hóa chưa được cấu hình cho cấp này.".to_string())?;
        if costs.is_empty() {
            return Err("Công thức cường hóa không hợp lệ.".to_string());
        }

        let mut inv = crate::py_storage::read_inventory(&tx, profile_id).unwrap_or_default();
        // Validate every material requirement first before mutating inventory
        for &(item_id, need_qty) in costs {
            if need_qty <= 0 {
                continue;
            }
            let have: i64 = crate::py_storage::aggregate(&inv)
                .iter()
                .filter(|e| e.0 == item_id)
                .map(|e| e.2)
                .sum();
            if have < need_qty {
                let nm = crate::admin_center::resolve_item_name(None, item_id);
                return Err(format!(
                    "Không đủ {} để cường hóa (cần {}, có {}).",
                    nm, need_qty, have
                ));
            }
        }
        for &(item_id, need_qty) in costs {
            if need_qty > 0 {
                crate::py_storage::remove_item(&mut inv, item_id, None, need_qty)?;
            }
        }
        crate::py_storage::write_inventory(&tx, profile_id, &inv)?;

        if let Some(obj) = v.as_object_mut() {
            obj.insert("stth_level".to_string(), serde_json::json!(next_stth));
            obj.insert(
                "stth_count".to_string(),
                serde_json::json!(cur_cnt.saturating_add(1)),
            );
        }
        let new_data = serde_json::to_string(&v).map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE garage SET data = ?1 WHERE profile_id = ?2 AND uuid = ?3",
            params![new_data, profile_id as i64, tank_uuid],
        )
        .map_err(|e| e.to_string())?;

        let cur = crate::py_storage::read_wallet(&tx, profile_id)
            .map(|w| CurrencyState {
                cash: w[0],
                golden: w[1],
                silver: w[2],
                honor: w[3],
                crystal: w[4],
                present_point: w[5],
            })
            .unwrap_or_default();
        tx.commit().map_err(|e| e.to_string())?;

        Ok((
            Self::parse_garage_row(tank_uuid.to_string(), tank_id, &new_data),
            cur,
        ))
    }

    /// Atomic `C203` AdvanceTank: verifies max strengthen level, deducts exact advance materials
    /// from `py_storage` (with Lv.5 → Lv.6 Phiếu đổi Skin Tank `3000151` reduced to 10), increases
    /// `level` by 1, and resets `stth_level = 0`.
    pub fn advance_tank_by_uuid(
        &self,
        profile_id: u64,
        tank_uuid: &str,
    ) -> Result<(GarageTankRow, CurrencyState), String> {
        let recipes = garage_recipe_catalog();
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let (tank_id, data_str): (u32, String) = tx
            .query_row(
                "SELECT tank_id, data FROM garage WHERE profile_id = ?1 AND uuid = ?2",
                params![profile_id as i64, tank_uuid],
                |r| Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?)),
            )
            .map_err(|_| "Không tìm thấy tank trong gara.".to_string())?;

        let mut v: serde_json::Value =
            serde_json::from_str(&data_str).unwrap_or_else(|_| serde_json::json!({}));
        let cur_lv = v.get("level").and_then(|x| x.as_u64()).unwrap_or(1) as u8;
        let cur_stth = v.get("stth_level").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
        if cur_lv >= 6 {
            return Err("Tank đã đạt cấp tối đa (LV.6).".to_string());
        }
        let fallback_max: u8 = match cur_lv {
            1 => 6,
            2 => 8,
            _ => 10,
        };
        let max_stth: u8 = recipes
            .max_stth
            .get(&(tank_id, cur_lv))
            .copied()
            .filter(|&m| m > 0)
            .unwrap_or(fallback_max);
        if cur_stth < max_stth {
            return Err(format!(
                "Cần cường hóa đạt tối đa CH{} trước khi nâng lên LV.{}.",
                max_stth,
                cur_lv + 1
            ));
        }

        let costs = recipes
            .advance_costs
            .get(&(tank_id, cur_lv))
            .ok_or_else(|| "Công thức nâng cấp tank chưa được cấu hình.".to_string())?;
        if costs.is_empty() {
            return Err("Công thức nâng cấp tank không hợp lệ.".to_string());
        }

        let mut inv = crate::py_storage::read_inventory(&tx, profile_id).unwrap_or_default();
        for &(item_id, need_qty) in costs {
            if need_qty <= 0 {
                continue;
            }
            let have: i64 = crate::py_storage::aggregate(&inv)
                .iter()
                .filter(|e| e.0 == item_id)
                .map(|e| e.2)
                .sum();
            if have < need_qty {
                let nm = crate::admin_center::resolve_item_name(None, item_id);
                return Err(format!(
                    "Không đủ {} để nâng lên LV.{} (cần {}, có {}).",
                    nm,
                    cur_lv + 1,
                    need_qty,
                    have
                ));
            }
        }
        for &(item_id, need_qty) in costs {
            if need_qty > 0 {
                crate::py_storage::remove_item(&mut inv, item_id, None, need_qty)?;
            }
        }
        crate::py_storage::write_inventory(&tx, profile_id, &inv)?;

        if let Some(obj) = v.as_object_mut() {
            obj.insert("level".to_string(), serde_json::json!(cur_lv + 1));
            obj.insert("stth_level".to_string(), serde_json::json!(0));
            obj.insert("stth_count".to_string(), serde_json::json!(0));
        }
        let new_data = serde_json::to_string(&v).map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE garage SET data = ?1 WHERE profile_id = ?2 AND uuid = ?3",
            params![new_data, profile_id as i64, tank_uuid],
        )
        .map_err(|e| e.to_string())?;

        let cur = crate::py_storage::read_wallet(&tx, profile_id)
            .map(|w| CurrencyState {
                cash: w[0],
                golden: w[1],
                silver: w[2],
                honor: w[3],
                crystal: w[4],
                present_point: w[5],
            })
            .unwrap_or_default();
        tx.commit().map_err(|e| e.to_string())?;

        Ok((
            Self::parse_garage_row(tank_uuid.to_string(), tank_id, &new_data),
            cur,
        ))
    }

    /// Atomic `C207` EquipSkin: updates `external_id` (0 to unequip).
    pub fn equip_tank_skin(
        &self,
        profile_id: u64,
        tank_uuid: &str,
        external_id: u32,
    ) -> Result<GarageTankRow, String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let (tank_id, data_str): (u32, String) = tx
            .query_row(
                "SELECT tank_id, data FROM garage WHERE profile_id = ?1 AND uuid = ?2",
                params![profile_id as i64, tank_uuid],
                |r| Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?)),
            )
            .map_err(|_| "Không tìm thấy tank trong gara.".to_string())?;
        let mut v: serde_json::Value =
            serde_json::from_str(&data_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(obj) = v.as_object_mut() {
            obj.insert("external_id".to_string(), serde_json::json!(external_id));
            obj.insert("external".to_string(), serde_json::json!(external_id));
            obj.insert("skin_id".to_string(), serde_json::json!(external_id));
        }
        let new_data = serde_json::to_string(&v).map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE garage SET data = ?1 WHERE profile_id = ?2 AND uuid = ?3",
            params![new_data, profile_id as i64, tank_uuid],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Self::parse_garage_row(
            tank_uuid.to_string(),
            tank_id,
            &new_data,
        ))
    }

    /// Atomic `C210` EquipHalo: updates `halo_id` (0 to unequip).
    pub fn equip_tank_halo(
        &self,
        profile_id: u64,
        tank_uuid: &str,
        halo_id: u32,
    ) -> Result<GarageTankRow, String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let (tank_id, data_str): (u32, String) = tx
            .query_row(
                "SELECT tank_id, data FROM garage WHERE profile_id = ?1 AND uuid = ?2",
                params![profile_id as i64, tank_uuid],
                |r| Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?)),
            )
            .map_err(|_| "Không tìm thấy tank trong gara.".to_string())?;
        let mut v: serde_json::Value =
            serde_json::from_str(&data_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(obj) = v.as_object_mut() {
            obj.insert("halo_id".to_string(), serde_json::json!(halo_id));
        }
        let new_data = serde_json::to_string(&v).map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE garage SET data = ?1 WHERE profile_id = ?2 AND uuid = ?3",
            params![new_data, profile_id as i64, tank_uuid],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Self::parse_garage_row(
            tank_uuid.to_string(),
            tank_id,
            &new_data,
        ))
    }

    /// Atomic `C75` RenameCharacter: updates display name in `worlds.state.name`.
    pub fn rename_character(&self, profile_id: u64, new_name: &str) -> Result<String, String> {
        let clean = new_name.trim();
        if clean.is_empty() || clean.chars().count() > 12 {
            return Err("Tên nhân vật cần từ 1–12 ký tự hợp lệ.".to_string());
        }
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let state_str: String = tx
            .query_row(
                "SELECT state FROM worlds WHERE profile_id = ?1",
                params![profile_id as i64],
                |r| r.get(0),
            )
            .map_err(|_| "Không tìm thấy hồ sơ nhân vật.".to_string())?;
        let mut v: serde_json::Value =
            serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(obj) = v.as_object_mut() {
            obj.insert("name".to_string(), serde_json::json!(clean));
        }
        tx.execute(
            "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
            params![v.to_string(), now_ms_i64(), profile_id as i64],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(clean.to_string())
    }

    /// Loads real battle map pixel bounds & spawn points from `settings` (`battle_map_<map_id>`).
    pub fn load_battle_map_geometry(&self, map_id: u32) -> MapGeometry {
        let key = format!("battle_map_{}", map_id);
        let Some(raw) = self.get_setting(&key).ok().flatten() else {
            return MapGeometry::default();
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return MapGeometry::default();
        };
        let width = v.get("width").and_then(|x| x.as_f64()).unwrap_or(1440.0) as f32;
        let height = v.get("height").and_then(|x| x.as_f64()).unwrap_or(936.0) as f32;
        let bounds = v.get("bounds").and_then(|x| x.as_array());
        let (min_x, min_y, max_x, max_y) = if let Some(b) = bounds {
            if b.len() >= 4 {
                (
                    b[0].as_f64().unwrap_or(72.0) as f32,
                    b[1].as_f64().unwrap_or(72.0) as f32,
                    b[2].as_f64().unwrap_or((width - 72.0) as f64) as f32,
                    b[3].as_f64().unwrap_or((height - 72.0) as f64) as f32,
                )
            } else {
                (72.0, 72.0, width - 72.0, height - 72.0)
            }
        } else {
            (72.0, 72.0, width - 72.0, height - 72.0)
        };

        let parse_pts = |camp_key: &str, fallback: (f32, f32)| -> Vec<(f32, f32)> {
            let pts: Vec<(f32, f32)> = v
                .get("spawns")
                .and_then(|s| s.get(camp_key))
                .and_then(|a| a.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|p| {
                            let pa = p.as_array()?;
                            if pa.len() >= 2 {
                                Some((pa[0].as_f64()? as f32, pa[1].as_f64()? as f32))
                            } else {
                                None
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            if pts.is_empty() {
                vec![fallback]
            } else {
                pts
            }
        };

        let parse_rects = |field: &str| -> Vec<(f32, f32, f32, f32)> {
            v.get(field)
                .and_then(|a| a.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|r| {
                            let ra = r.as_array()?;
                            if ra.len() >= 4 {
                                Some((
                                    ra[0].as_f64()? as f32,
                                    ra[1].as_f64()? as f32,
                                    ra[2].as_f64()? as f32,
                                    ra[3].as_f64()? as f32,
                                ))
                            } else {
                                None
                            }
                        })
                        .collect()
                })
                .unwrap_or_default()
        };

        let spawns_camp1 = parse_pts("1", (min_x + 180.0, height * 0.5));
        let spawns_camp2 = parse_pts("2", (max_x - 180.0, height * 0.5));
        let movement_walls = parse_rects("movement_walls");
        let bullet_walls = parse_rects("walls");
        let mut npcs: Vec<MapNpcSpawn> = v
            .get("npcs")
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .enumerate()
                    .filter_map(|(i, n)| {
                        let template_id = n.get("template").and_then(|x| x.as_u64())? as u32;
                        let x = n.get("x").and_then(|x| x.as_f64())? as f32;
                        let y = n.get("y").and_then(|x| x.as_f64())? as f32;
                        let camp = n.get("camp").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
                        if camp != 1 && camp != 2 {
                            return None;
                        }
                        let is_base = n
                            .get("is_base")
                            .and_then(|x| x.as_bool())
                            .unwrap_or(template_id % 10 == 1);
                        let max_hp = if is_base { 5000 } else { 2000 };
                        Some(MapNpcSpawn {
                            object_id: 500_000 + (i as u32) + 1,
                            template_id,
                            x,
                            y,
                            camp,
                            is_base,
                            max_hp,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Ensure both camps have a targetable Main Base objective if map data omits camp bases
        if !npcs.iter().any(|n| n.camp == 1 && n.is_base) {
            npcs.push(MapNpcSpawn {
                object_id: 500_901,
                template_id: 1001,
                x: spawns_camp1[0].0,
                y: spawns_camp1[0].1,
                camp: 1,
                is_base: true,
                max_hp: 5000,
            });
        }
        if !npcs.iter().any(|n| n.camp == 2 && n.is_base) {
            npcs.push(MapNpcSpawn {
                object_id: 500_902,
                template_id: 1002,
                x: spawns_camp2[0].0,
                y: spawns_camp2[0].1,
                camp: 2,
                is_base: true,
                max_hp: 5000,
            });
        }
        MapGeometry {
            width,
            height,
            min_x,
            min_y,
            max_x,
            max_y,
            spawns_camp1,
            spawns_camp2,
            movement_walls,
            bullet_walls,
            npcs,
        }
    }

    /// Runs a read-only closure with locked access to the underlying SQLite connection.
    pub fn with_conn<T, F>(&self, f: F) -> Result<T, String>
    where
        F: FnOnce(&Connection) -> Result<T, String>,
    {
        let conn = self.conn.lock().expect("db mutex poisoned");
        f(&conn)
    }

    /// Runs a mutable closure (for atomic transactions) with locked access to the SQLite connection.
    pub fn with_conn_mut<T, F>(&self, f: F) -> Result<T, String>
    where
        F: FnOnce(&mut Connection) -> Result<T, String>,
    {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        f(&mut conn)
    }

    /// Atomic `C427`: binds a crystal board ID (`crystal_scheme_id`) to a tank in `garage`.
    pub fn set_tank_crystal_scheme(
        &self,
        profile_id: u64,
        tank_uuid: &str,
        scheme_id: u8,
    ) -> Result<GarageTankRow, String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let (tank_id, data_str): (u32, String) = tx
            .query_row(
                "SELECT tank_id, data FROM garage WHERE profile_id = ?1 AND uuid = ?2",
                params![profile_id as i64, tank_uuid],
                |r| Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?)),
            )
            .map_err(|_| "Không tìm thấy tank trong gara.".to_string())?;
        let mut v: serde_json::Value =
            serde_json::from_str(&data_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(obj) = v.as_object_mut() {
            obj.insert(
                "crystal_scheme_id".to_string(),
                serde_json::json!(scheme_id),
            );
        }
        let new_data = serde_json::to_string(&v).map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE garage SET data = ?1 WHERE profile_id = ?2 AND uuid = ?3",
            params![new_data, profile_id as i64, tank_uuid],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Self::parse_garage_row(
            tank_uuid.to_string(),
            tank_id,
            &new_data,
        ))
    }

    /// Atomic `C79` / `C88` player settings & keyboard/skill options persistence.
    pub fn save_player_setting_flags(&self, profile_id: u64, flags: u32) -> Result<(), String> {
        self.set_setting(&format!("player_flags:{}", profile_id), &flags.to_string())
    }

    pub fn load_player_setting_flags(&self, profile_id: u64) -> u32 {
        self.get_setting(&format!("player_flags:{}", profile_id))
            .ok()
            .flatten()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0)
    }

    pub fn save_player_options(&self, profile_id: u64, options_json: &str) -> Result<(), String> {
        self.set_setting(&format!("player_options:{}", profile_id), options_json)
    }

    pub fn load_player_options(&self, profile_id: u64) -> String {
        self.get_setting(&format!("player_options:{}", profile_id))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub fn load_profile(&self, profile_id: u64) -> Result<Option<PlayerProfile>, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let row: Option<(String, String)> = conn
            .query_row(
                "SELECT c.username, w.state FROM characters c JOIN worlds w ON w.profile_id = c.profile_id WHERE c.profile_id = ?1",
                params![profile_id as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("load_profile failed: {}", e))?;
        Ok(row.map(|(uname, st)| Self::parse_world_state_db(&conn, profile_id, &uname, &st)))
    }

    pub fn load_profile_by_username(
        &self,
        username: &str,
    ) -> Result<Option<PlayerProfile>, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let row: Option<(i64, String)> = conn
            .query_row(
                "SELECT c.profile_id, w.state FROM characters c JOIN worlds w ON w.profile_id = c.profile_id WHERE c.username = ?1",
                params![username],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("load_profile_by_username failed: {}", e))?;
        Ok(row.map(|(pid, st)| Self::parse_world_state_db(&conn, pid as u64, username, &st)))
    }

    pub fn list_friends(&self, owner_user: &str) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn
            .prepare("SELECT friend_user FROM player_friends WHERE owner_user = ?1 ORDER BY created_ms DESC")
            .map_err(|e| format!("prepare list_friends failed: {}", e))?;
        let rows = stmt
            .query_map(params![owner_user], |r| r.get::<_, String>(0))
            .map_err(|e| format!("query list_friends failed: {}", e))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn add_friend(&self, owner_user: &str, friend_user: &str) -> Result<(), String> {
        if owner_user == friend_user || friend_user.trim().is_empty() {
            return Err("Tên bạn bè không hợp lệ.".to_string());
        }
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR IGNORE INTO player_friends(owner_user, friend_user, created_ms) VALUES(?1, ?2, ?3)",
            params![owner_user, friend_user.trim(), now_ms_i64()],
        )
        .map_err(|e| format!("add_friend failed: {}", e))?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn remove_friend(&self, owner_user: &str, friend_user: &str) -> Result<usize, String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let n = tx
            .execute(
                "DELETE FROM player_friends WHERE owner_user = ?1 AND friend_user = ?2",
                params![owner_user, friend_user.trim()],
            )
            .map_err(|e| format!("remove_friend failed: {}", e))?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(n)
    }

    pub fn list_tank_mastery(&self, user_id: u64) -> Result<Vec<TankMasteryRow>, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn
            .prepare("SELECT user_id, tank_id, mastery_points, wins, matches_played FROM tank_mastery WHERE user_id = ?1 ORDER BY mastery_points DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![user_id as i64], |r| {
                Ok(TankMasteryRow {
                    user_id: r.get::<_, i64>(0)? as u64,
                    tank_id: r.get::<_, i64>(1)? as u32,
                    mastery_points: r.get(2)?,
                    wins: r.get(3)?,
                    matches_played: r.get(4)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    // ==================== PHASE 3: Atomic Shop Purchase & Tank Upgrade ====================

    /// Executes a shop purchase inside one atomic SQLite transaction (`BEGIN ... COMMIT`):
    /// verifies offer + balance, deducts currency, grants item/tank, and stores an idempotent receipt.
    pub fn purchase_shop_offer(
        &self,
        profile_id: u64,
        goods_id: u64,
        coin_type: u8,
        quantity: i32,
        request_id: Option<&str>,
    ) -> Result<PurchaseReceipt, String> {
        if quantity <= 0 || quantity > 999 {
            return Err("Số lượng mua không hợp lệ.".to_string());
        }
        let offer = crate::admin_center::find_live_shop_offer(self, goods_id)
            .filter(|o| o.available)
            .ok_or_else(|| format!("Vật phẩm {} không tồn tại hoặc đã ngừng bán.", goods_id))?;
        let payment = offer
            .payments
            .iter()
            .find(|p| p.coin_type == coin_type)
            .or_else(|| offer.payments.first())
            .ok_or_else(|| "Vật phẩm chưa có cấu hình giá.".to_string())?;
        let total_cost = payment
            .price
            .checked_mul(quantity as i64)
            .ok_or_else(|| "Tổng giá trị vượt quá giới hạn.".to_string())?;
        let grant_qty = payment.quantity.saturating_mul(quantity);

        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        // Check idempotency receipt if request_id provided
        if let Some(rid) = request_id {
            let key = format!("shop_v1:{}:{}", profile_id, rid);
            let existing: Option<String> = tx
                .query_row(
                    "SELECT value FROM settings WHERE name = ?1",
                    params![key],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            if let Some(raw) = existing {
                if let Ok(rec) = serde_json::from_str::<PurchaseReceipt>(&raw) {
                    return Ok(rec);
                }
            }
        }

        let (username, state_str): (String, String) = tx
            .query_row(
                "SELECT c.username, w.state FROM characters c JOIN worlds w ON w.profile_id = c.profile_id WHERE c.profile_id = ?1",
                params![profile_id as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| "Không tìm thấy hồ sơ nhân vật.".to_string())?;

        let mut profile = Self::parse_world_state_db(&tx, profile_id, &username, &state_str);

        // Determine canonical target container for non-tank items from ItemTemplate_table.xml
        // (prevents materials/booster chips from landing in VP container 2 when a shop offer defaults to 2).
        let target_container: u32 = if offer.grant_kind == "tank" {
            0
        } else if offer.grant_kind == "skin" {
            6
        } else {
            let fallback = if offer.container_type > 0 {
                offer.container_type
            } else {
                2
            };
            crate::py_storage::canonical_item_container(&tx, offer.item_id, fallback)
        };

        // Pre-check permanent ownership before deducting currency (matches normal_shop.py)
        if offer.grant_kind == "tank" {
            let tid = offer.item_id as u32;
            if !crate::engine::kits::is_ported(tid as i64) {
                return Err("Tank này chưa được mở trong phiên bản hiện tại.".to_string());
            }
            let already_in_garage: bool = tx
                .query_row(
                    "SELECT 1 FROM garage WHERE profile_id = ?1 AND tank_id = ?2 LIMIT 1",
                    params![profile_id as i64, tid as i64],
                    |_| Ok(true),
                )
                .optional()
                .unwrap_or(None)
                .unwrap_or(false);
            if already_in_garage {
                return Err("Bạn đã sở hữu tank vĩnh viễn này; chưa trừ tiền.".to_string());
            }
        } else if offer.grant_kind == "skin" || target_container == 6 {
            let already_owned_skin = crate::py_storage::read_inventory(&tx, profile_id)
                .map(|inv| {
                    crate::py_storage::aggregate(&inv)
                        .iter()
                        .any(|&(iid, cont, cnt)| iid == offer.item_id && cont == 6 && cnt > 0)
                })
                .unwrap_or(false);
            if already_owned_skin {
                return Err("Bạn đã sở hữu ngoại trang vĩnh viễn này; chưa trừ tiền.".to_string());
            }
        }

        // Sixcube wallet layout: [0]=cash (Xu, coin_type=1), [1]=golden (Bạc/COIN_GOLDEN, coin_type=2),
        // [2]=silver (Xu Khóa/Phiếu quà/COIN_GIFT, coin_type=3).
        // Mirrors normal_shop.py:321-335: coin_type=3 spends Xu Khóa first, then covers shortfall from regular Xu.
        if payment.coin_type == 3 {
            let locked = profile.currency.silver;
            let regular = profile.currency.cash;
            if locked + regular < total_cost {
                return Err(format!(
                    "Không đủ Xu Khóa / Xu (cần {}, hiện có {} Xu Khóa + {} Xu).",
                    total_cost, locked, regular
                ));
            }
            let use_locked = locked.min(total_cost);
            profile.currency.silver -= use_locked;
            profile.currency.cash -= total_cost - use_locked;
        } else {
            let balance_slot = match payment.coin_type {
                1 => &mut profile.currency.cash,
                2 => &mut profile.currency.golden,
                4 => &mut profile.currency.honor,
                5 => &mut profile.currency.crystal,
                _ => &mut profile.currency.cash,
            };
            if *balance_slot < total_cost {
                return Err(format!(
                    "Không đủ tiền tệ (cần {}, hiện có {}).",
                    total_cost, *balance_slot
                ));
            }
            *balance_slot -= total_cost;
        }

        if offer.grant_kind == "tank" {
            let tid = offer.item_id as u32;
            let max_ord: i64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(ordinal), -1) FROM garage WHERE profile_id = ?1",
                    params![profile_id as i64],
                    |r| r.get(0),
                )
                .unwrap_or(-1);
            let base_ext: u32 = crate::tank_skins::tier_for_level(tid as i64, 1);
            let now_s = (now_ms_i64() / 1000).max(0) as u32;
            let tuuid = format!("shop-tank-{}-{}-{}", profile_id, tid, now_s);
            let tdata = serde_json::json!({
                "uuid": tuuid,
                "tank_id": tid,
                "level": 1,
                "exp": 0,
                "ext_flag": 0,
                "stth_level": 0,
                "stth_count": 0,
                "external_id": base_ext,
                "halo_id": 0,
                "skin_frame_type": 0,
                "cont_type": 0,
                "own_time": now_s,
            })
            .to_string();
            tx.execute(
                "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, ?2, ?3, ?4, ?5)",
                params![profile_id as i64, max_ord + 1, tuuid, tid as i64, tdata],
            )
            .map_err(|e| e.to_string())?;
            if !profile.tanks.iter().any(|t| t.tank_id == tid) {
                profile.tanks.push(OwnedTank {
                    uuid: tuuid,
                    tank_id: tid,
                    level: 1,
                    strengthen_level: 0,
                    selected: false,
                });
            }
        } else if let Some(mut inv) = crate::py_storage::read_inventory(&tx, profile_id) {
            if target_container == 5 {
                crate::gacha::add_booster_to_py_inv(&mut inv, offer.item_id as u32, grant_qty);
            } else {
                crate::py_storage::add_item(
                    &mut inv,
                    offer.item_id,
                    target_container,
                    grant_qty as i64,
                    "shop",
                );
            }
            crate::py_storage::write_inventory(&tx, profile_id, &inv)?;
        } else {
            if let Some(existing) = profile
                .items
                .iter_mut()
                .find(|i| i.item_id == offer.item_id && i.container_type == target_container)
            {
                existing.count = (existing.count + grant_qty).min(offer.max_count);
            } else {
                profile.items.push(OwnedItem {
                    item_id: offer.item_id,
                    container_type: target_container,
                    count: grant_qty.min(offer.max_count),
                });
            }
            Self::persist_items(&tx, profile_id, &profile.items)?;
        }

        // Persist updated wallet & world state
        let mut world_val: serde_json::Value =
            serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(obj) = world_val.as_object_mut() {
            Self::persist_wallet(&tx, profile_id, &profile.currency)?;
            obj.insert(
                "tanks".to_string(),
                serde_json::to_value(&profile.tanks).unwrap(),
            );
        }
        tx.execute(
            "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
            params![world_val.to_string(), now_ms_i64(), profile_id as i64],
        )
        .map_err(|e| format!("failed to update world state: {}", e))?;

        let receipt = PurchaseReceipt {
            goods_id,
            item_id: offer.item_id,
            grant_kind: offer.grant_kind.clone(),
            quantity: grant_qty,
            coin_type: payment.coin_type,
            total_cost,
            currency: profile.currency,
            container: target_container,
        };

        if let Some(rid) = request_id {
            let key = format!("shop_v1:{}:{}", profile_id, rid);
            tx.execute(
                "INSERT OR REPLACE INTO settings(name, value) VALUES(?1, ?2)",
                params![key, serde_json::to_string(&receipt).unwrap()],
            )
            .map_err(|e| e.to_string())?;
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok(receipt)
    }

    /// Atomically upgrades a tank's level & deducts silver cost inside one SQLite transaction.
    pub fn upgrade_tank(
        &self,
        profile_id: u64,
        tank_id: u32,
    ) -> Result<(OwnedTank, CurrencyState), String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        let (username, state_str): (String, String) = tx
            .query_row(
                "SELECT c.username, w.state FROM characters c JOIN worlds w ON w.profile_id = c.profile_id WHERE c.profile_id = ?1",
                params![profile_id as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| "Không tìm thấy hồ sơ nhân vật.".to_string())?;

        let mut profile = Self::parse_world_state_db(&tx, profile_id, &username, &state_str);
        let tank = profile
            .tanks
            .iter_mut()
            .find(|t| t.tank_id == tank_id)
            .ok_or_else(|| format!("Chưa sở hữu tank {}.", Self::tank_display_name(tank_id)))?;

        let silver_cost: i64 = (tank.level as i64 + 1) * 500;
        if profile.currency.golden < silver_cost {
            return Err(format!(
                "Không đủ Bạc để nâng cấp (cần {}, hiện có {}).",
                silver_cost, profile.currency.golden
            ));
        }

        profile.currency.golden -= silver_cost;
        tank.level = tank.level.saturating_add(1);
        tank.strengthen_level = tank.strengthen_level.saturating_add(1);
        let updated_tank = tank.clone();

        let mut world_val: serde_json::Value =
            serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(obj) = world_val.as_object_mut() {
            Self::persist_wallet(&tx, profile_id, &profile.currency)?;
            obj.insert(
                "tanks".to_string(),
                serde_json::to_value(&profile.tanks).unwrap(),
            );
        }
        tx.execute(
            "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
            params![world_val.to_string(), now_ms_i64(), profile_id as i64],
        )
        .map_err(|e| e.to_string())?;

        tx.commit().map_err(|e| e.to_string())?;
        Ok((updated_tank, profile.currency))
    }

    // ==================== PHASE 4: Settings, Giftcodes & Admin Center ====================

    pub fn get_setting(&self, name: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT value FROM settings WHERE name = ?1",
            params![name],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())
    }

    pub fn set_setting(&self, name: &str, value: &str) -> Result<(), String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR REPLACE INTO settings(name, value) VALUES(?1, ?2)",
            params![name, value],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn list_users_summary(&self, limit: usize) -> Result<Vec<serde_json::Value>, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn
            .prepare(
                "SELECT u.username, u.created, COALESCE(c.profile_id, 0), COALESCE(p.login_count, 0), COALESCE(p.last_ip, '')
                 FROM users u
                 LEFT JOIN characters c ON c.username = u.username
                 LEFT JOIN player_presence_log p ON p.username = u.username
                 ORDER BY u.created DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(serde_json::json!({
                    "username": r.get::<_, String>(0)?,
                    "created": r.get::<_, i64>(1)?,
                    "profileId": r.get::<_, i64>(2)?,
                    "loginCount": r.get::<_, i64>(3)?,
                    "lastIp": r.get::<_, String>(4)?,
                }))
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn list_blocked_ips(&self) -> Result<Vec<BlockedIpRow>, String> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn
            .prepare("SELECT ip, reason, created_at, expires_at FROM blocked_ips ORDER BY created_at DESC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(BlockedIpRow {
                    ip: r.get(0)?,
                    reason: r.get(1)?,
                    created_at: r.get(2)?,
                    expires_at: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn add_blocked_ip(&self, ip: &str, reason: &str, expires_at: i64) -> Result<(), String> {
        let clean_ip = ip.trim();
        if clean_ip.is_empty() {
            return Err("IP không hợp lệ.".to_string());
        }
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR REPLACE INTO blocked_ips(ip, reason, created_at, expires_at, created_by) VALUES(?1, ?2, ?3, ?4, 'admin')",
            params![clean_ip, reason, now_secs_i64(), expires_at],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }

    pub fn remove_blocked_ip(&self, ip: &str) -> Result<usize, String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let n = tx
            .execute("DELETE FROM blocked_ips WHERE ip = ?1", params![ip.trim()])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(n)
    }

    /// Redeems a giftcode once per account inside an atomic SQLite transaction.
    pub fn redeem_giftcode(&self, profile_id: u64, code: &str) -> Result<CurrencyState, String> {
        let norm = code.trim().to_uppercase();
        if norm.is_empty() || norm.len() > 32 {
            return Err("Mã giftcode không hợp lệ.".to_string());
        }
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        let claim_key = format!("giftcode_claim:{}:{}", profile_id, norm);
        let already: Option<String> = tx
            .query_row(
                "SELECT value FROM settings WHERE name = ?1",
                params![claim_key],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if already.is_some() {
            return Err("Bạn đã nhận mã giftcode này rồi.".to_string());
        }

        let (username, state_str): (String, String) = tx
            .query_row(
                "SELECT c.username, w.state FROM characters c JOIN worlds w ON w.profile_id = c.profile_id WHERE c.profile_id = ?1",
                params![profile_id as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| "Không tìm thấy hồ sơ nhân vật.".to_string())?;

        let mut profile = Self::parse_world_state_db(&tx, profile_id, &username, &state_str);
        profile.currency.cash += 500;
        profile.currency.silver += 5000;

        let mut world_val: serde_json::Value =
            serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(_obj) = world_val.as_object_mut() {
            Self::persist_wallet(&tx, profile_id, &profile.currency)?;
        }
        tx.execute(
            "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
            params![world_val.to_string(), now_ms_i64(), profile_id as i64],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO settings(name, value) VALUES(?1, ?2)",
            params![claim_key, now_secs_i64().to_string()],
        )
        .map_err(|e| e.to_string())?;

        tx.commit().map_err(|e| e.to_string())?;
        Ok(profile.currency)
    }

    // ==================== PHASE 5: Atomic Match Result & Tank Mastery Persistence ====================

    /// Persists a completed match into `match_history`, updates `tank_mastery`, and grants match silver
    /// inside a single atomic SQLite transaction (`BEGIN ... COMMIT`).
    pub fn record_match_result(
        &self,
        profile_id: u64,
        match_uuid: &str,
        tank_id: u32,
        won: bool,
        score: u32,
    ) -> Result<TankMasteryRow, String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        let now_s = now_secs_i64();
        let now_ms = now_ms_i64();

        // Ensure season 1 exists for foreign key on match_history
        tx.execute(
            "INSERT OR IGNORE INTO rank_seasons(id, starts_at, ends_at) VALUES(1, ?1, ?2)",
            params![now_s - 86400, now_s + 86400 * 90],
        )
        .map_err(|e| e.to_string())?;

        let summary = serde_json::json!({
            "tankId": tank_id,
            "won": won,
            "score": score,
        })
        .to_string();

        tx.execute(
            "INSERT OR REPLACE INTO match_history(profile_id, match_uuid, season_id, ended_ms, ranked, summary)
             VALUES(?1, ?2, 1, ?3, 0, ?4)",
            params![profile_id as i64, match_uuid, now_ms, summary],
        )
        .map_err(|e| format!("insert match_history failed: {}", e))?;

        let pts_add: i64 = if won { 30 } else { 10 };
        let win_add: i64 = if won { 1 } else { 0 };

        tx.execute(
            "INSERT INTO tank_mastery(user_id, tank_id, mastery_points, wins, matches_played, updated_at)
             VALUES(?1, ?2, ?3, ?4, 1, ?5)
             ON CONFLICT(user_id, tank_id) DO UPDATE SET
               mastery_points = tank_mastery.mastery_points + excluded.mastery_points,
               wins = tank_mastery.wins + excluded.wins,
               matches_played = tank_mastery.matches_played + 1,
               updated_at = excluded.updated_at",
            params![profile_id as i64, tank_id as i64, pts_add, win_add, now_s],
        )
        .map_err(|e| format!("upsert tank_mastery failed: {}", e))?;

        // Grant match silver reward in worlds.state if character exists
        if let Some((username, state_str)) = tx
            .query_row(
                "SELECT c.username, w.state FROM characters c JOIN worlds w ON w.profile_id = c.profile_id WHERE c.profile_id = ?1",
                params![profile_id as i64],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        {
            let mut profile = Self::parse_world_state_db(&tx, profile_id, &username, &state_str);
            profile.currency.silver += if won { 1500 } else { 500 };
            let mut world_val: serde_json::Value =
                serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(_obj) = world_val.as_object_mut() {
                Self::persist_wallet(&tx, profile_id, &profile.currency)?;
            }
            tx.execute(
                "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
                params![world_val.to_string(), now_ms, profile_id as i64],
            )
            .map_err(|e| e.to_string())?;
        }

        let mastery = tx
            .query_row(
                "SELECT user_id, tank_id, mastery_points, wins, matches_played FROM tank_mastery WHERE user_id = ?1 AND tank_id = ?2",
                params![profile_id as i64, tank_id as i64],
                |r| {
                    Ok(TankMasteryRow {
                        user_id: r.get::<_, i64>(0)? as u64,
                        tank_id: r.get::<_, i64>(1)? as u32,
                        mastery_points: r.get(2)?,
                        wins: r.get(3)?,
                        matches_played: r.get(4)?,
                    })
                },
            )
            .map_err(|e| e.to_string())?;

        tx.commit().map_err(|e| e.to_string())?;
        Ok(mastery)
    }

    /// Public Guild list for `/cGuildList.php` and `/cGuildJoinList.php`.
    pub fn list_public_guilds(&self) -> Vec<serde_json::Value> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut out = Vec::new();
        let Ok(mut stmt) = conn.prepare("SELECT id, name, data FROM guilds ORDER BY id ASC") else {
            return out;
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }) else {
            return out;
        };
        let mut records: Vec<(i64, String, serde_json::Value)> = Vec::new();
        for r in rows.flatten() {
            let v: serde_json::Value =
                serde_json::from_str(&r.2).unwrap_or_else(|_| serde_json::json!({}));
            records.push((r.0, r.1, v));
        }
        records.sort_by(|a, b| {
            let lv_a = a.2.get("level").and_then(|x| x.as_i64()).unwrap_or(1);
            let lv_b = b.2.get("level").and_then(|x| x.as_i64()).unwrap_or(1);
            lv_b.cmp(&lv_a).then_with(|| a.0.cmp(&b.0))
        });
        for (idx, (gid, name, v)) in records.into_iter().enumerate() {
            let leader_id = v.get("leader").and_then(|x| x.as_i64()).unwrap_or(0);
            let (leader_name, leader_level) = conn
                .query_row(
                    "SELECT c.username, w.state FROM characters c JOIN worlds w ON w.profile_id = c.profile_id WHERE c.profile_id = ?1",
                    params![leader_id],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .ok()
                .map(|(u, st)| {
                    let sv: serde_json::Value =
                        serde_json::from_str(&st).unwrap_or_else(|_| serde_json::json!({}));
                    let n = sv
                        .get("name")
                        .and_then(|x| x.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&u)
                        .to_string();
                    let lv = sv.get("level").and_then(|x| x.as_i64()).unwrap_or(1);
                    (n, lv)
                })
                .unwrap_or_else(|| (format!("Player#{}", leader_id), 1));
            let member_count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM guild_members WHERE guild = ?1",
                    params![gid],
                    |r| r.get(0),
                )
                .unwrap_or(1);
            let level = v.get("level").and_then(|x| x.as_i64()).unwrap_or(1);
            let coin = v.get("coin").and_then(|x| x.as_i64()).unwrap_or(0);
            let min_level = v.get("min_level").and_then(|x| x.as_i64()).unwrap_or(0);
            let min_ladder = v.get("min_ladder").and_then(|x| x.as_i64()).unwrap_or(0);
            let settings = v.get("settings").and_then(|x| x.as_i64()).unwrap_or(0);
            let recruit = v
                .get("recruit")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            out.push(serde_json::json!({
                "rank": idx + 1,
                "guild_id": gid,
                "guild_name": name,
                "guild_leader": leader_name,
                "guild_leader_level": leader_level,
                "guild_leader_mil_level": 0,
                "guild_leader_vippoint": 0,
                "guild_leader_vip": 0,
                "guild_leader_super_vip": 0,
                "guild_number": member_count,
                "guild_maxnum": (level.max(1) * 10).min(100),
                "guild_level": level,
                "guild_coin": coin,
                "guild_active": 0,
                "guild_level_limit": min_level,
                "guild_ladder_limit": min_ladder,
                "guild_notice": recruit,
                "auto_join": (settings & 1) != 0,
                "guild_teamlevel": level,
                "guild_month_liveness": 0,
                "guild_leader_yl": 0,
                "guild_leader_iyy": 0,
                "guild_leader_ihy": 0,
                "guild_leader_bl": 0,
                "guild_leader_iyb": 0,
                "guild_leader_ihb": 0,
            }));
        }
        out
    }

    pub fn list_public_hero_ranks(&self) -> Vec<serde_json::Value> {
        self.hero_rank_snapshot().0.as_ref().clone()
    }

    pub fn list_public_hero_ranks_arc(&self) -> Arc<Vec<serde_json::Value>> {
        self.hero_rank_snapshot().0
    }

    /// Stale-while-revalidate snapshot for HTTP handlers: returns the cached snapshot immediately
    /// even if expired, and sets the returned bool to `true` (at most once per refresh cycle) so
    /// the caller can trigger `refresh_hero_rank_cache()` on a background blocking thread.
    /// On a completely cold cache, computes once synchronously on the caller's thread (prefer
    /// calling inside `tokio::task::spawn_blocking`).
    pub fn list_public_hero_ranks_swr(&self) -> (Arc<Vec<serde_json::Value>>, bool) {
        if let Ok(guard) = self.hero_rank_cache.read() {
            if let Some(cache) = guard.as_ref() {
                let stale = cache.built_at.elapsed() >= HERO_RANK_CACHE_TTL;
                let trigger = stale
                    && self
                        .hero_rank_refreshing
                        .compare_exchange(
                            false,
                            true,
                            std::sync::atomic::Ordering::AcqRel,
                            std::sync::atomic::Ordering::Acquire,
                        )
                        .is_ok();
                return (Arc::clone(&cache.ranks), trigger);
            }
        }
        (self.hero_rank_snapshot().0, false)
    }

    pub fn list_all_public_hero_map(&self) -> std::collections::HashMap<u64, serde_json::Value> {
        self.hero_rank_snapshot().1.as_ref().clone()
    }

    pub fn list_all_public_hero_map_arc(
        &self,
    ) -> Arc<std::collections::HashMap<u64, serde_json::Value>> {
        self.hero_rank_snapshot().1
    }

    /// Returns cached hero map immediately even if expired, plus a single-flight flag indicating
    /// whether the caller should refresh in the background via `refresh_hero_rank_cache()`.
    pub fn list_all_public_hero_map_swr(
        &self,
    ) -> (Arc<std::collections::HashMap<u64, serde_json::Value>>, bool) {
        if let Ok(guard) = self.hero_rank_cache.read() {
            if let Some(cache) = guard.as_ref() {
                let stale = cache.built_at.elapsed() >= HERO_RANK_CACHE_TTL;
                let trigger = stale
                    && self
                        .hero_rank_refreshing
                        .compare_exchange(
                            false,
                            true,
                            std::sync::atomic::Ordering::AcqRel,
                            std::sync::atomic::Ordering::Acquire,
                        )
                        .is_ok();
                return (Arc::clone(&cache.by_pid), trigger);
            }
        }
        (self.hero_rank_snapshot().1, false)
    }

    pub(crate) fn cached_ranked_board(
        &self,
        season_arg: &str,
    ) -> Option<(i64, Arc<Vec<serde_json::Value>>)> {
        let guard = self.ranked_board_cache.read().ok()?;
        let entry = guard.get(season_arg)?;
        if entry.built_at.elapsed() < HERO_RANK_CACHE_TTL {
            Some((entry.season_id, Arc::clone(&entry.rows)))
        } else {
            None
        }
    }

    pub(crate) fn store_ranked_board(
        &self,
        season_arg: &str,
        season_id: i64,
        rows: Arc<Vec<serde_json::Value>>,
    ) {
        if let Ok(mut guard) = self.ranked_board_cache.write() {
            guard.insert(
                season_arg.to_string(),
                RankedBoardCache {
                    built_at: Instant::now(),
                    season_id,
                    rows,
                },
            );
        }
    }

    pub(crate) fn ranked_board_refresh_lock(&self) -> &Arc<Mutex<()>> {
        &self.ranked_board_refresh_lock
    }

    /// Rebuilds the hero leaderboard cache off the shared `self.conn` mutex (for file-backed DBs).
    pub fn refresh_hero_rank_cache(&self) {
        let _guard = self.hero_rank_refresh_lock.lock().unwrap_or_else(|e| e.into_inner());
        let rows = self.compute_public_hero_rows();
        let built = Self::build_hero_rank_cache(rows);
        if let Ok(mut cache) = self.hero_rank_cache.write() {
            *cache = Some(built);
        }
        self.hero_rank_refreshing
            .store(false, std::sync::atomic::Ordering::Release);
    }

    fn hero_rank_snapshot(
        &self,
    ) -> (
        Arc<Vec<serde_json::Value>>,
        Arc<std::collections::HashMap<u64, serde_json::Value>>,
    ) {
        if let Ok(guard) = self.hero_rank_cache.read() {
            if let Some(cache) = guard.as_ref() {
                if cache.built_at.elapsed() < HERO_RANK_CACHE_TTL {
                    return (Arc::clone(&cache.ranks), Arc::clone(&cache.by_pid));
                }
            }
        }
        let _refresh_guard = self
            .hero_rank_refresh_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // Double-check after acquiring the single-flight lock.
        if let Ok(guard) = self.hero_rank_cache.read() {
            if let Some(cache) = guard.as_ref() {
                if cache.built_at.elapsed() < HERO_RANK_CACHE_TTL {
                    return (Arc::clone(&cache.ranks), Arc::clone(&cache.by_pid));
                }
            }
        }
        let rows = self.compute_public_hero_rows();
        let built = Self::build_hero_rank_cache(rows);
        let res = (Arc::clone(&built.ranks), Arc::clone(&built.by_pid));
        if let Ok(mut guard) = self.hero_rank_cache.write() {
            *guard = Some(built);
        }
        self.hero_rank_refreshing
            .store(false, std::sync::atomic::Ordering::Release);
        res
    }

    fn build_hero_rank_cache(mut rows: Vec<(u64, i64, serde_json::Value)>) -> HeroRankCache {
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut ranks = Vec::with_capacity(rows.len());
        let mut by_pid = std::collections::HashMap::with_capacity(rows.len());
        for (idx, (pid, _, mut v)) in rows.into_iter().enumerate() {
            let mut map_val = v.clone();
            if let Some(obj) = map_val.as_object_mut() {
                obj.insert("char_rank".into(), serde_json::json!(0));
            }
            if let Some(obj) = v.as_object_mut() {
                obj.insert("char_rank".into(), serde_json::json!(idx + 1));
            }
            ranks.push(v);
            by_pid.insert(pid, map_val);
        }
        HeroRankCache {
            built_at: Instant::now(),
            ranks: Arc::new(ranks),
            by_pid: Arc::new(by_pid),
        }
    }

    fn compute_public_hero_rows(&self) -> Vec<(u64, i64, serde_json::Value)> {
        if let Some(conn) = self.open_read_conn() {
            Self::list_all_public_hero_rows_with_tank_cnt_conn(&conn)
        } else {
            let conn = self.conn.lock().expect("db mutex poisoned");
            Self::list_all_public_hero_rows_with_tank_cnt_conn(&conn)
        }
    }

    fn list_all_public_hero_rows_with_tank_cnt_conn(
        conn: &Connection,
    ) -> Vec<(u64, i64, serde_json::Value)> {
        #[derive(Deserialize, Default)]
        struct GaragePick {
            #[serde(default)]
            level: Option<u64>,
            #[serde(default)]
            external_id: Option<u64>,
            #[serde(default)]
            halo_id: Option<u64>,
            #[serde(default)]
            ext_flag: Option<u64>,
        }
        #[derive(Deserialize, Default)]
        struct CosmeticAvatar {
            #[serde(default)]
            avatar: Option<u64>,
        }
        #[derive(Deserialize, Default)]
        struct HeroWorldState {
            #[serde(default)]
            name: Option<String>,
            #[serde(default)]
            char_uuid: Option<String>,
            #[serde(default)]
            level: Option<u64>,
            #[serde(default)]
            sex: Option<u64>,
            #[serde(default)]
            avatar: Option<u64>,
            #[serde(default)]
            vip_level: Option<u64>,
            #[serde(default)]
            vip: Option<u64>,
            #[serde(default, rename = "vipLevel")]
            vip_level_camel: Option<u64>,
            #[serde(default)]
            elo: Option<i64>,
            #[serde(default)]
            selected_tank_uuid: Option<String>,
            #[serde(default)]
            tank_id: Option<u64>,
        }

        // 1. Load characters + worlds ONCE with typed deserialization (no read_wallet/read_inventory).
        let mut chars: Vec<(i64, String, HeroWorldState)> = Vec::new();
        let mut sel_hints: std::collections::HashMap<i64, (String, u32)> =
            std::collections::HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT c.profile_id, c.username, COALESCE(w.state, '{}')
             FROM characters c
             LEFT JOIN worlds w ON w.profile_id = c.profile_id
             ORDER BY c.profile_id ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (pid, uname, st) in rows.flatten() {
                    let st_val: HeroWorldState =
                        serde_json::from_str(&st).unwrap_or_default();
                    let sel_uuid = st_val.selected_tank_uuid.clone().unwrap_or_default();
                    let sel_tid = st_val.tank_id.unwrap_or(0) as u32;
                    if !sel_uuid.is_empty() || sel_tid > 0 {
                        sel_hints.insert(pid, (sel_uuid, sel_tid));
                    }
                    chars.push((pid, uname, st_val));
                }
            }
        }
        if chars.is_empty() {
            return Vec::new();
        }

        // 2. Single-pass garage scan keeping only tank_count + highest-priority primary tank per pid.
        // Priority: 0 = (ext_flag & 2) != 0, 1 = sel_uuid match, 2 = sel_tid match, 3 = first row.
        let mut tank_counts: std::collections::HashMap<i64, i64> =
            std::collections::HashMap::with_capacity(chars.len());
        let mut best_tank: std::collections::HashMap<i64, (u8, (u32, u32, u32, u32))> =
            std::collections::HashMap::with_capacity(chars.len());
        if let Ok(mut gstmt) = conn.prepare(
            "SELECT profile_id, uuid, tank_id, data FROM garage ORDER BY profile_id ASC, ordinal ASC",
        ) {
            if let Ok(grows) = gstmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as u32,
                    r.get::<_, String>(3)?,
                ))
            }) {
                for (pid, uuid, tid, d) in grows.flatten() {
                    *tank_counts.entry(pid).or_insert(0) += 1;
                    let dv: GaragePick = serde_json::from_str(&d).unwrap_or_default();
                    let ext_flag = dv.ext_flag.unwrap_or(0) as u32;
                    let rank = if (ext_flag & 2) != 0 {
                        0
                    } else if let Some((sel_uuid, sel_tid)) = sel_hints.get(&pid) {
                        if !sel_uuid.is_empty() && uuid == *sel_uuid {
                            1
                        } else if *sel_tid > 0 && tid == *sel_tid {
                            2
                        } else {
                            3
                        }
                    } else {
                        3
                    };
                    let should_replace = match best_tank.get(&pid) {
                        None => true,
                        Some((cur_rank, _)) => rank < *cur_rank,
                    };
                    if should_replace {
                        best_tank.insert(
                            pid,
                            (
                                rank,
                                (
                                    tid,
                                    dv.level.unwrap_or(1) as u32,
                                    dv.external_id.unwrap_or(0) as u32,
                                    dv.halo_id.unwrap_or(0) as u32,
                                ),
                            ),
                        );
                    }
                }
            }
        }

        // 3. Batch-load cosmetic_shop_profile avatars so leaderboard avatar matches Profile/Gara.
        let mut cosmetic_avatars: std::collections::HashMap<i64, u32> =
            std::collections::HashMap::with_capacity(chars.len());
        if let Ok(mut cstmt) = conn.prepare(
            "SELECT name, value FROM settings WHERE name LIKE 'profile:%:cosmetic_shop_profile'",
        ) {
            if let Ok(crows) = cstmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for (name, val) in crows.flatten() {
                    let mut parts = name.split(':');
                    let _ = parts.next();
                    if let Some(pid_s) = parts.next() {
                        if parts.next().is_some() {
                            if let Ok(pid) = pid_s.parse::<i64>() {
                                if let Ok(v) = serde_json::from_str::<CosmeticAvatar>(&val) {
                                    if let Some(av) = v.avatar.filter(|&a| a > 0) {
                                        cosmetic_avatars.insert(pid, av as u32);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut out = Vec::with_capacity(chars.len());
        for (pid, uname, st_val) in chars {
            let name = st_val
                .name
                .filter(|s| !s.is_empty())
                .unwrap_or(uname);
            let char_uuid = st_val
                .char_uuid
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("char-{}", pid));
            let level = st_val.level.unwrap_or(30) as u8;
            let sex = st_val.sex.unwrap_or(1) as u8;
            let prof_avatar = st_val
                .avatar
                .map(|n| n as u32)
                .filter(|&n| n > 0)
                .unwrap_or(DEFAULT_AVATAR_ID);
            let vip_level = st_val
                .vip_level
                .unwrap_or(0)
                .max(st_val.vip.unwrap_or(0))
                .max(st_val.vip_level_camel.unwrap_or(0)) as u8;
            let elo = st_val.elo.unwrap_or(1200) as i32;
            let tank_cnt = tank_counts.get(&pid).copied().unwrap_or(0);
            let (main_tank, main_lv, main_ext, halo_id) = best_tank
                .get(&pid)
                .map(|(_, row)| *row)
                .unwrap_or((DEFAULT_TANK_ID, 1, 0, 0));
            let avatar_id = cosmetic_avatars
                .get(&pid)
                .copied()
                .unwrap_or(prof_avatar);
            let stars = (tank_cnt.max(1) * 3) as u64;
            out.push((
                pid as u64,
                tank_cnt,
                serde_json::json!({
                    "char_rank": 0,
                    "char_oid": pid,
                    "char_uuid": char_uuid,
                    "char_name": name,
                    "char_level": level,
                    "char_sex": sex,
                    "char_avatar": avatar_id,
                    "char_vip": vip_level,
                    "char_elo": elo,
                    "char_point": stars,
                    "all_point": stars,
                    "military_name": if stars >= 30 { "Đại Tướng" } else if stars >= 15 { "Trung Tá" } else { "Thiếu Úy" },
                    "guild_name": "",
                    "team_name": "",
                    "char_teamname": "",
                    "char_maintank": main_tank,
                    "char_maintank_l": main_lv,
                    "char_maintank_e": main_ext,
                    "halo_id": halo_id,
                }),
            ));
        }
        out
    }

    // ==================== ATOMIC WALLET, INVENTORY, MASTERY, GUILD & MAINTENANCE HELPERS ====================

    pub fn tank_display_name(tank_id: u32) -> String {
        match tank_id {
            10000116 => return "Thiên Bồng Nguyên Soái".to_string(),
            10000118 => return "Giao Long".to_string(),
            10000119 => return "Xích Lôi Ma Thần".to_string(),
            10000120 => return "Madara".to_string(),
            10000117 => return "Xích Long Chiến Thần".to_string(),
            10000121 => return "Hắc Bạch Vô Thường".to_string(),
            _ => {}
        }
        let catalog = crate::fixtures::GameCatalog::shared();
        if let Some(t) = catalog.tanks.get(&tank_id) {
            if !t.name.trim().is_empty() {
                return t.name.clone();
            }
        }
        format!("Tank {}", tank_id)
    }

    pub fn count_item(&self, profile_id: u64, item_id: u64) -> i32 {
        self.load_profile(profile_id)
            .ok()
            .flatten()
            .map(|p| {
                p.items
                    .iter()
                    .filter(|i| i.item_id == item_id)
                    .map(|i| i.count.max(0))
                    .sum()
            })
            .unwrap_or(0)
    }

    pub fn grant_item(
        &self,
        profile_id: u64,
        item_id: u64,
        container_type: u32,
        delta: i32,
    ) -> Result<i32, String> {
        if delta <= 0 {
            return Ok(self.count_item(profile_id, item_id));
        }
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let state_str: String = tx
            .query_row(
                "SELECT state FROM worlds WHERE profile_id = ?1",
                params![profile_id as i64],
                |r| r.get(0),
            )
            .map_err(|_| "Không tìm thấy dữ liệu nhân vật.".to_string())?;
        let mut prof = Self::parse_world_state_db(&tx, profile_id, "", &state_str);
        let new_count = if let Some(existing) = prof
            .items
            .iter_mut()
            .find(|i| i.item_id == item_id && i.container_type == container_type)
        {
            existing.count = existing.count.saturating_add(delta).min(99999);
            existing.count
        } else {
            let c = delta.min(99999);
            prof.items.push(OwnedItem {
                item_id,
                container_type,
                count: c,
            });
            c
        };
        let mut world_val: serde_json::Value =
            serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(_obj) = world_val.as_object_mut() {
            Self::persist_items(&tx, profile_id, &prof.items)?;
        }
        tx.execute(
            "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
            params![world_val.to_string(), now_ms_i64(), profile_id as i64],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(new_count)
    }

    pub fn consume_item(&self, profile_id: u64, item_id: u64, amount: i32) -> Result<i32, String> {
        if amount <= 0 {
            return Ok(self.count_item(profile_id, item_id));
        }
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let state_str: String = tx
            .query_row(
                "SELECT state FROM worlds WHERE profile_id = ?1",
                params![profile_id as i64],
                |r| r.get(0),
            )
            .map_err(|_| "Không tìm thấy dữ liệu nhân vật.".to_string())?;
        let mut prof = Self::parse_world_state_db(&tx, profile_id, "", &state_str);
        let total: i32 = prof
            .items
            .iter()
            .filter(|i| i.item_id == item_id)
            .map(|i| i.count.max(0))
            .sum();
        if total < amount {
            let nm = crate::admin_center::resolve_item_name(None, u64::from(item_id));
            return Err(format!("Không đủ {} (cần {}, có {}).", nm, amount, total));
        }
        let mut rem = amount;
        for it in &mut prof.items {
            if it.item_id == item_id && rem > 0 {
                let take = it.count.min(rem);
                it.count -= take;
                rem -= take;
            }
        }
        prof.items.retain(|i| i.count > 0);
        let remaining: i32 = prof
            .items
            .iter()
            .filter(|i| i.item_id == item_id)
            .map(|i| i.count)
            .sum();
        let mut world_val: serde_json::Value =
            serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(_obj) = world_val.as_object_mut() {
            Self::persist_items(&tx, profile_id, &prof.items)?;
        }
        tx.execute(
            "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
            params![world_val.to_string(), now_ms_i64(), profile_id as i64],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(remaining)
    }

    pub fn adjust_currency(
        &self,
        profile_id: u64,
        cash_delta: i64,
        gift_delta: i64,
        silver_delta: i64,
    ) -> Result<CurrencyState, String> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let state_str: String = tx
            .query_row(
                "SELECT state FROM worlds WHERE profile_id = ?1",
                params![profile_id as i64],
                |r| r.get(0),
            )
            .map_err(|_| "Không tìm thấy dữ liệu nhân vật.".to_string())?;
        let mut prof = Self::parse_world_state_db(&tx, profile_id, "", &state_str);
        let new_cash = prof.currency.cash.saturating_add(cash_delta);
        // Sixcube slot 1 (golden) = Bạc (silver_delta), slot 2 (silver) = Xu Khóa (gift_delta).
        let new_golden = prof.currency.golden.saturating_add(silver_delta);
        let new_silver = prof.currency.silver.saturating_add(gift_delta);
        if new_cash < 0 || new_golden < 0 || new_silver < 0 {
            return Err("Không đủ tiền tệ.".to_string());
        }
        prof.currency.cash = new_cash;
        prof.currency.golden = new_golden;
        prof.currency.silver = new_silver;
        let mut world_val: serde_json::Value =
            serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(_obj) = world_val.as_object_mut() {
            Self::persist_wallet(&tx, profile_id, &prof.currency)?;
        }
        tx.execute(
            "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
            params![world_val.to_string(), now_ms_i64(), profile_id as i64],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(prof.currency)
    }

    pub fn set_vip_level(&self, profile_id: u64, vip_level: u8) -> Result<u8, String> {
        let clamped = vip_level.min(10);
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let state_str: String = tx
            .query_row(
                "SELECT state FROM worlds WHERE profile_id = ?1",
                params![profile_id as i64],
                |r| r.get(0),
            )
            .map_err(|_| "Không tìm thấy dữ liệu nhân vật.".to_string())?;
        let mut world_val: serde_json::Value =
            serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
        if let Some(obj) = world_val.as_object_mut() {
            obj.insert("vip".to_string(), serde_json::json!(clamped));
            obj.insert("vipLevel".to_string(), serde_json::json!(clamped));
            obj.insert("vip_level".to_string(), serde_json::json!(clamped));
        }
        tx.execute(
            "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
            params![world_val.to_string(), now_ms_i64(), profile_id as i64],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(clamped)
    }

    pub fn list_mastery_tanks_catalog(
        &self,
        self_profile_id: Option<u64>,
    ) -> Vec<serde_json::Value> {
        let catalog = crate::fixtures::GameCatalog::shared();
        let mut tank_ids: Vec<u32> = catalog.tanks.keys().copied().collect();
        for extra in [10000116u32, 10000118, 10000119, 10000120] {
            if !tank_ids.contains(&extra) {
                tank_ids.push(extra);
            }
        }
        tank_ids.sort_unstable();
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut own_map: std::collections::HashMap<u32, (i64, i64, i64)> =
            std::collections::HashMap::new();
        if let Some(pid) = self_profile_id {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT tank_id, mastery_points, wins, matches_played FROM tank_mastery WHERE user_id = ?1",
            ) {
                if let Ok(rows) = stmt.query_map(params![pid as i64], |r| {
                    Ok((
                        r.get::<_, i64>(0)? as u32,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                }) {
                    for (tid, pts, wins, played) in rows.flatten() {
                        own_map.insert(tid, (pts, wins, played));
                    }
                }
            }
        }
        // Tuple: (uid, pname, pts, top1_level, top1_external_id, top1_halo_id)
        let mut top1_map: std::collections::HashMap<u32, (u64, String, i64, u32, u32, u32)> =
            std::collections::HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT m.tank_id, m.user_id, m.mastery_points, w.state,
                    (SELECT g.data FROM garage g WHERE g.profile_id = m.user_id AND g.tank_id = m.tank_id ORDER BY g.ordinal ASC LIMIT 1)
             FROM tank_mastery m
             LEFT JOIN worlds w ON w.profile_id = m.user_id
             WHERE m.mastery_points > 0
             ORDER BY m.tank_id ASC, m.mastery_points DESC, m.wins DESC, m.user_id ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)? as u32,
                    r.get::<_, i64>(1)? as u64,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            }) {
                for (tid, uid, pts, st_opt, gdata_opt) in rows.flatten() {
                    if top1_map.contains_key(&tid) {
                        continue;
                    }
                    let pname = st_opt
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                        .and_then(|v| v.get("name")?.as_str().map(|s| s.to_string()))
                        .unwrap_or_else(|| format!("Player {}", uid));
                    let gval = gdata_opt
                        .as_deref()
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
                    let top1_lv = gval
                        .as_ref()
                        .and_then(|v| v.get("level")?.as_u64())
                        .unwrap_or(5)
                        .max(1) as u32;
                    let top1_ext = gval
                        .as_ref()
                        .and_then(|v| v.get("external_id")?.as_u64())
                        .unwrap_or(0) as u32;
                    let top1_halo = gval
                        .as_ref()
                        .and_then(|v| v.get("halo_id")?.as_u64())
                        .unwrap_or(0) as u32;
                    top1_map.insert(tid, (uid, pname, pts, top1_lv, top1_ext, top1_halo));
                }
            }
        }
        tank_ids.sort_by(|a, b| {
            let pa = own_map.get(a).map(|x| x.0).unwrap_or(0);
            let pb = own_map.get(b).map(|x| x.0).unwrap_or(0);
            pb.cmp(&pa).then_with(|| a.cmp(b))
        });
        tank_ids
            .into_iter()
            .map(|tid| {
                let name = Self::tank_display_name(tid);
                let top1_entry = top1_map.get(&tid);
                let top1 = top1_entry.map(|(uid, pname, pts, lv, ext, halo)| {
                    serde_json::json!({
                        "profileId": uid,
                        "name": pname,
                        "points": pts,
                        "level": lv,
                        "externalId": ext,
                        "haloId": halo,
                    })
                });
                let top1_name = top1_entry.map(|(_, pname, _, _, _, _)| pname.as_str()).unwrap_or("");
                let top1_pts = top1_entry.map(|(_, _, pts, _, _, _)| *pts).unwrap_or(0);
                let top1_lv = top1_entry.map(|(_, _, _, lv, _, _)| *lv).unwrap_or(0);
                let top1_ext = top1_entry.map(|(_, _, _, _, ext, _)| *ext).unwrap_or(0);
                let top1_halo = top1_entry.map(|(_, _, _, _, _, halo)| *halo).unwrap_or(0);
                let (pts, wins, played) = own_map.get(&tid).copied().unwrap_or((0, 0, 0));
                serde_json::json!({
                    "tankId": tid,
                    "tank_id": tid,
                    "name": name,
                    "mastery_points": pts,
                    "wins": wins,
                    "matches_played": played,
                    "top1Name": top1_name,
                    "top1Points": top1_pts,
                    "top1Level": top1_lv,
                    "top1ExternalId": top1_ext,
                    "top1HaloId": top1_halo,
                    "top1": top1,
                })
            })
            .collect()
    }

    pub fn tank_mastery_leaderboard(
        &self,
        tank_id: u32,
        page: usize,
        limit: usize,
        self_profile_id: Option<u64>,
    ) -> Result<serde_json::Value, String> {
        let page = page.max(1);
        let limit = limit.clamp(1, 50);
        let offset = (page - 1) * limit;
        self.with_read_conn(|conn| {
            let total: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM tank_mastery WHERE tank_id = ?1 AND mastery_points > 0",
                    params![tank_id as i64],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let mut stmt = conn
                .prepare(
                    "SELECT m.user_id, m.mastery_points, m.wins, m.matches_played, w.state
                     FROM tank_mastery m
                     LEFT JOIN worlds w ON w.profile_id = m.user_id
                     WHERE m.tank_id = ?1 AND m.mastery_points > 0
                     ORDER BY m.mastery_points DESC, m.wins DESC, m.user_id ASC
                     LIMIT ?2 OFFSET ?3",
                )
                .map_err(|e| e.to_string())?;
            let page_rows: Vec<(u64, i64, i64, i64, Option<String>)> = stmt
                .query_map(params![tank_id as i64, limit as i64, offset as i64], |r| {
                    Ok((
                        r.get::<_, i64>(0)? as u64,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, Option<String>>(4)?,
                    ))
                })
                .map_err(|e| e.to_string())?
                .flatten()
                .collect();
            let mut garage_by_uid: std::collections::HashMap<u64, serde_json::Value> =
                std::collections::HashMap::with_capacity(page_rows.len());
            if !page_rows.is_empty() {
                let placeholders = (0..page_rows.len())
                    .map(|i| format!("?{}", i + 2))
                    .collect::<Vec<_>>()
                    .join(",");
                let sql = format!(
                    "SELECT profile_id, data FROM garage
                     WHERE tank_id = ?1 AND profile_id IN ({})
                     ORDER BY profile_id ASC, ordinal ASC",
                    placeholders
                );
                let mut gparams: Vec<rusqlite::types::Value> = Vec::with_capacity(page_rows.len() + 1);
                gparams.push(rusqlite::types::Value::Integer(tank_id as i64));
                for (uid, _, _, _, _) in &page_rows {
                    gparams.push(rusqlite::types::Value::Integer(*uid as i64));
                }
                if let Ok(mut gstmt) = conn.prepare(&sql) {
                    if let Ok(grows) = gstmt.query_map(rusqlite::params_from_iter(gparams), |r| {
                        Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?))
                    }) {
                        for (uid, raw) in grows.flatten() {
                            if !garage_by_uid.contains_key(&uid) {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                                    garage_by_uid.insert(uid, v);
                                }
                            }
                        }
                    }
                }
            }
            let tank_name = Self::tank_display_name(tank_id);
            let mut rows_out = Vec::with_capacity(page_rows.len());
            for (i, (uid, pts, wins, played, st_opt)) in page_rows.into_iter().enumerate() {
                let rank = offset + i + 1;
                let st_val = st_opt
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
                let pname = st_val
                    .as_ref()
                    .and_then(|v| v.get("name")?.as_str().map(|s| s.to_string()))
                    .unwrap_or_else(|| format!("Player {}", uid));
                let vip_lv = st_val
                    .as_ref()
                    .map(|v| {
                        v.get("vip_level")
                            .and_then(|x| x.as_u64())
                            .unwrap_or(0)
                            .max(v.get("vip").and_then(|x| x.as_u64()).unwrap_or(0))
                            .max(v.get("vipLevel").and_then(|x| x.as_u64()).unwrap_or(0))
                    })
                    .unwrap_or(0);
                let gval = garage_by_uid.get(&uid);
                let tank_lv: i64 = gval
                    .and_then(|v| v.get("level").and_then(|x| x.as_i64()))
                    .unwrap_or(5);
                let tank_ext: u32 = gval
                    .and_then(|v| v.get("external_id").and_then(|x| x.as_u64()))
                    .unwrap_or(0) as u32;
                let tank_halo: u32 = gval
                    .and_then(|v| v.get("halo_id").and_then(|x| x.as_u64()))
                    .unwrap_or(0) as u32;
                let win_rate = if played > 0 {
                    ((wins as f64) * 100.0 / (played as f64)).round() as i64
                } else {
                    0
                };
                let badge = if rank <= 3 {
                    Some(serde_json::json!({
                        "rank": rank,
                        "tankId": tank_id,
                        "tankName": tank_name,
                        "label": format!("Top {} {}", rank, tank_name),
                        "points": pts,
                    }))
                } else {
                    None
                };
                rows_out.push(serde_json::json!({
                    "rank": rank,
                    "userId": uid,
                    "profileId": uid,
                    "name": pname,
                    "vipLevel": vip_lv,
                    "tankLevel": tank_lv,
                    "externalId": tank_ext,
                    "haloId": tank_halo,
                    "points": pts,
                    "masteryPoints": pts,
                    "wins": wins,
                    "matches": played,
                    "winRate": win_rate,
                    "badge": badge,
                }));
            }
            let own = self_profile_id.and_then(|pid| {
                let (pts, wins, played): (i64, i64, i64) = conn
                    .query_row(
                        "SELECT mastery_points, wins, matches_played FROM tank_mastery WHERE user_id = ?1 AND tank_id = ?2",
                        params![pid as i64, tank_id as i64],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .ok()?;
                if pts <= 0 {
                    return None;
                }
                let ahead: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM tank_mastery WHERE tank_id = ?1 AND (mastery_points > ?2 OR (mastery_points = ?2 AND wins > ?3) OR (mastery_points = ?2 AND wins = ?3 AND user_id < ?4))",
                        params![tank_id as i64, pts, wins, pid as i64],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                Some(serde_json::json!({
                    "rank": ahead + 1,
                    "points": pts,
                    "wins": wins,
                    "matches": played,
                }))
            });
            let total_pages =
                ((total as usize).saturating_add(limit.saturating_sub(1)) / limit.max(1)).max(1);
            let own_rank = own
                .as_ref()
                .and_then(|o| o.get("rank").and_then(|r| r.as_i64()))
                .unwrap_or(0);
            Ok(serde_json::json!({
                "success": true,
                "tankId": tank_id,
                "tankName": tank_name,
                "total": total,
                "page": page,
                "limit": limit,
                "totalPages": total_pages,
                "ownRank": own_rank,
                "entries": rows_out,
                "rows": rows_out,
                "own": own,
            }))
        })
    }

    pub fn tank_mastery_top_badge(
        &self,
        profile_id: u64,
        tank_id: u32,
    ) -> Option<serde_json::Value> {
        if profile_id == 0 || tank_id == 0 {
            return None;
        }
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn
            .prepare(
                "SELECT user_id, mastery_points FROM tank_mastery
                 WHERE tank_id = ?1 AND mastery_points > 0
                 ORDER BY mastery_points DESC, wins DESC, user_id ASC
                 LIMIT 3",
            )
            .ok()?;
        let rows = stmt
            .query_map(params![tank_id as i64], |r| {
                Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)?))
            })
            .ok()?;
        for (idx, item) in rows.flatten().enumerate() {
            if item.0 == profile_id {
                let rank = idx + 1;
                let tank_name = Self::tank_display_name(tank_id);
                return Some(serde_json::json!({
                    "rank": rank,
                    "tankId": tank_id,
                    "tankName": tank_name,
                    "label": format!("Top {} {}", rank, tank_name),
                    "points": item.1,
                }));
            }
        }
        None
    }

    pub fn tank_mastery_badges_batch(
        &self,
        pairs: &[(u64, u32)],
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut out = serde_json::Map::new();
        for &(pid, tid) in pairs {
            if pid == 0 || tid == 0 {
                continue;
            }
            let key = format!("{}:{}", pid, tid);
            if let Some(badge) = self.tank_mastery_top_badge(pid, tid) {
                out.insert(key, badge);
            }
        }
        out
    }

    pub fn guild_id_for_profile(&self, profile_id: u64) -> u64 {
        if profile_id == 0 {
            return 0;
        }
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.query_row(
            "SELECT guild FROM guild_members WHERE profile = ?1",
            params![profile_id as i64],
            |r| r.get::<_, i64>(0),
        )
        .ok()
        .map(|g| g.max(0) as u64)
        .unwrap_or(0)
    }

    pub fn list_guild_members(&self, profile_id: u64) -> (bool, Vec<serde_json::Value>) {
        let gid = self.guild_id_for_profile(profile_id);
        if gid == 0 {
            return (false, Vec::new());
        }
        let online_ids = crate::gateway::online_profile_ids();
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT gm.profile, gm.data, w.state, c.username, c.name
             FROM guild_members gm
             LEFT JOIN worlds w ON w.profile_id = gm.profile
             LEFT JOIN characters c ON c.profile_id = gm.profile
             WHERE gm.guild = ?1
             ORDER BY gm.profile ASC",
        ) {
            if let Ok(rows) = stmt.query_map(params![gid as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)? as u64,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            }) {
                for (pid, mdata_opt, st_opt, uname_opt, cname_opt) in rows.flatten() {
                    let md = mdata_opt
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                        .unwrap_or_else(|| serde_json::json!({}));
                    let st_val = st_opt
                        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                        .unwrap_or_else(|| serde_json::json!({}));
                    let name = cname_opt
                        .filter(|s| !s.trim().is_empty())
                        .or_else(|| {
                            st_val
                                .get("name")
                                .and_then(|x| x.as_str())
                                .map(str::to_string)
                        })
                        .unwrap_or_else(|| "Xạ thủ".to_string());
                    let username = uname_opt.unwrap_or_default();
                    let level = st_val.get("level").and_then(|x| x.as_u64()).unwrap_or(1);
                    let vip = st_val
                        .get("vip")
                        .or_else(|| st_val.get("vip_level"))
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);
                    let avatar_id = st_val
                        .get("avatar_id")
                        .or_else(|| st_val.get("avatar"))
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0);
                    let role = md
                        .get("job")
                        .or_else(|| md.get("role"))
                        .and_then(|x| x.as_i64())
                        .unwrap_or(0);
                    let contrib = md.get("contribution").and_then(|x| x.as_i64()).unwrap_or(0);
                    let is_self = pid == profile_id;
                    let is_online = is_self || online_ids.contains(&pid);
                    out.push(serde_json::json!({
                        "profileId": pid,
                        "username": username,
                        "name": name,
                        "level": level,
                        "vip": vip,
                        "avatarId": avatar_id,
                        "role": role,
                        "contribution": contrib,
                        "guildId": gid,
                        "isSelf": is_self,
                        "online": is_online,
                    }));
                }
            }
        }
        (true, out)
    }

    /// Non-blocking batched SQLite maintenance: deletes up to 200 expired sessions & runs PASSIVE WAL checkpoint.
    /// Periodic DB & WAL maintenance: prunes expired/duplicate sessions (`exp` column),
    /// expired claimed mail, retired `multiplayer_matches`, caps `match_history` and closed
    /// `world_boss_rounds`, and checkpoints WAL so SQLite stays fast & compact.
    pub fn run_wal_maintenance(&self) -> Result<(usize, i64), String> {
        self.run_db_cleanup(false)
    }

    pub fn run_db_cleanup(&self, full_vacuum: bool) -> Result<(usize, i64), String> {
        let now_ms = now_ms_i64();
        let now_sec = now_ms as f64 / 1000.0;
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut deleted = 0usize;

        // 1. Delete expired sessions (real Python schema uses `exp` REAL in unix seconds).
        deleted += conn
            .execute(
                "DELETE FROM sessions WHERE exp > 0 AND exp < ?1",
                params![now_sec],
            )
            .unwrap_or(0);
        // Also prune excess duplicate sessions per username beyond the 5 most recent tokens.
        deleted += conn
            .execute(
                "DELETE FROM sessions WHERE token NOT IN (
                    SELECT token FROM (
                        SELECT token, ROW_NUMBER() OVER (PARTITION BY username ORDER BY exp DESC) AS rn
                        FROM sessions
                    ) WHERE rn <= 5
                )",
                [],
            )
            .unwrap_or(0);

        // 2. Delete retired multiplayer match checkpoints older than 24 hours.
        let cutoff_24h_ms = now_ms - 86_400_000;
        deleted += conn
            .execute(
                "DELETE FROM multiplayer_matches WHERE phase != 'battle' AND updated_ms < ?1",
                params![cutoff_24h_ms],
            )
            .unwrap_or(0);

        // 3. Delete claimed offline mail past its 12h retention window.
        let mail_cutoff_sec = (now_ms / 1000) - crate::mail::CLAIM_RETENTION_SECS;
        deleted += conn
            .execute(
                "DELETE FROM offline_mail_v1 WHERE claimed_at IS NOT NULL AND claimed_at < ?1",
                params![mail_cutoff_sec],
            )
            .unwrap_or(0);

        // 4. Cap match_history to the 500 newest rows to prevent unbounded growth.
        deleted += conn
            .execute(
                "DELETE FROM match_history WHERE rowid NOT IN (
                    SELECT rowid FROM match_history ORDER BY ended_ms DESC LIMIT 500
                )",
                [],
            )
            .unwrap_or(0);

        // 5. Prune old closed world_boss_rounds & their runs beyond the latest 20 rounds.
        deleted += conn
            .execute(
                "DELETE FROM world_boss_runs WHERE round_id IN (
                    SELECT id FROM world_boss_rounds WHERE closed_ms IS NOT NULL
                    ORDER BY id DESC LIMIT -1 OFFSET 20
                )",
                [],
            )
            .unwrap_or(0);
        deleted += conn
            .execute(
                "DELETE FROM world_boss_rounds WHERE closed_ms IS NOT NULL AND id NOT IN (
                    SELECT id FROM world_boss_rounds ORDER BY id DESC LIMIT 20
                )",
                [],
            )
            .unwrap_or(0);

        // 6. Checkpoint WAL & optimize query planner statistics; optionally VACUUM on manual/heavy cleanup.
        let ckpt_pages: i64 = conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                r.get::<_, i64>(1)
            })
            .unwrap_or(0);
        let _ = conn.execute_batch("PRAGMA optimize;");
        if full_vacuum || deleted >= 200 {
            let _ = conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);");
        }
        Ok((deleted, ckpt_pages))
    }

    // New profiles start with a temporary name. Existing worlds, including
    // players who chose their login as their name, never get this marker.
    pub fn first_name_pending(&self, pid: u64) -> Result<bool, String> {
        self.with_conn(|c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE name=?1)",
                [format!("first_name_pending:{pid}")],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())
        })
    }

    pub fn choose_first_name(&self, pid: u64, input: &str) -> Result<(), String> {
        let name = input.trim();
        if !(2..=12).contains(&name.chars().count()) || !name.chars().all(char::is_alphanumeric) {
            return Err("Tên cần từ 2 đến 12 ký tự, chỉ gồm chữ và số.".into());
        }
        self.with_conn_mut(|conn| {
            let tx = conn.transaction().map_err(|e| e.to_string())?;
            // Claim the one-time choice in the same write transaction as the
            // duplicate check. A failed choice rolls back the claim.
            let claimed = tx.execute(
                "DELETE FROM settings WHERE name=?1",
                [format!("first_name_pending:{pid}")],
            ).map_err(|e| e.to_string())?;
            if claimed != 1 {
                return Err("Nhân vật đã được đặt tên. Hãy tải lại trang.".into());
            }
            {
                let mut stmt = tx.prepare(
                    "SELECT json_extract(state, '$.name') FROM worlds WHERE profile_id<>?1 AND json_valid(state)"
                ).map_err(|e| e.to_string())?;
                let mut rows = stmt.query([pid]).map_err(|e| e.to_string())?;
                let folded = name.to_lowercase();
                while let Some(row) = rows.next().map_err(|e| e.to_string())? {
                    if let Ok(other) = row.get::<_, String>(0) {
                        if other.trim().to_lowercase() == folded {
                            return Err("Tên này đã có người dùng. Hãy chọn tên khác.".into());
                        }
                    }
                }
            }
            let changed = tx.execute(
                "UPDATE worlds SET state=json_set(state,'$.name',?1), updated_ms=?2 WHERE profile_id=?3",
                params![name, now_ms_i64(), pid],
            ).map_err(|e| e.to_string())?;
            if changed != 1 {
                return Err("Không tìm thấy nhân vật.".into());
            }
            tx.commit().map_err(|e| e.to_string())
        })
    }

    fn ensure_character_tx(
        tx: &rusqlite::Transaction<'_>,
        username: &str,
        now_ms: i64,
    ) -> Result<u64, String> {
        if crate::characters::blocked(tx, username) {
            return Err("Tài khoản đã bị xóa. Liên hệ quản trị local.".to_string());
        }
        let existing: Option<i64> = tx
            .query_row(
                "SELECT profile_id FROM characters WHERE username = ?1",
                params![username],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("character lookup failed: {}", e))?;

        if let Some(pid) = existing {
            return Ok(pid as u64);
        }

        // Original server: characters.for_username copies `character_seed_v1` + starter config.
        let has_seed: bool = tx
            .query_row(
                "SELECT 1 FROM settings WHERE name='character_seed_v1'",
                [],
                |_| Ok(true),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or(false);
        if has_seed {
            return crate::characters::for_username(tx, username);
        }

        // Fresh database without the migrated seed: minimal isolated character.
        let max_pid: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(profile_id), 100000) FROM worlds",
                [],
                |r| r.get(0),
            )
            .map_err(|e| format!("max profile_id query failed: {}", e))?;
        let new_pid = max_pid + 1;

        let initial_state = serde_json::json!({
            "name": username,
            "level": 30,
            "currency": { "cash": 1000, "golden": 5000, "silver": 10000 }
        })
        .to_string();

        tx.execute(
            "INSERT INTO worlds(profile_id, state, arena, updated_ms) VALUES(?1, ?2, NULL, ?3)",
            params![new_pid, initial_state, now_ms],
        )
        .map_err(|e| format!("failed to insert world: {}", e))?;

        tx.execute(
            "INSERT INTO characters(profile_id, username) VALUES(?1, ?2)",
            params![new_pid, username],
        )
        .map_err(|e| format!("failed to insert character: {}", e))?;

        crate::characters::mark_first_name_pending(tx, new_pid as u64)?;
        Ok(new_pid as u64)
    }
}

#[derive(Default)]
struct GarageRecipeCatalog {
    strengthen_costs: std::collections::HashMap<(u32, u8, u8), Vec<(u64, i64)>>,
    advance_costs: std::collections::HashMap<(u32, u8), Vec<(u64, i64)>>,
    max_stth: std::collections::HashMap<(u32, u8), u8>,
}

fn garage_recipe_catalog() -> &'static GarageRecipeCatalog {
    static CACHE: std::sync::OnceLock<GarageRecipeCatalog> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        let mut cat = GarageRecipeCatalog::default();
        let www = crate::preview_proxy::www_root_from_env();
        let ov = crate::preview_proxy::web_override_root();
        let mut val: Option<serde_json::Value> = None;
        for p in [
            ov.join("html5").join("m8_garage_catalog.json"),
            www.join("html5").join("m8_garage_catalog.json"),
        ] {
            if let Ok(raw) = std::fs::read_to_string(&p) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                    val = Some(v);
                    break;
                }
            }
        }
        if val.is_none() {
            val = crate::fixtures::load_json("m8_garage_catalog.json");
        }
        let Some(v) = val else {
            return cat;
        };
        if let Some(stth_obj) = v.get("strengthening").and_then(|x| x.as_object()) {
            for (_k, row) in stth_obj {
                let tid = row.get("tankId").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let tlv = row.get("tankLevel").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
                let slv = row
                    .get("strengthenLevel")
                    .and_then(|x| x.as_u64())
                    .unwrap_or(0) as u8;
                if tid == 0 || tlv == 0 || slv == 0 {
                    continue;
                }
                let mut costs = Vec::new();
                if let Some(arr) = row.get("costs").and_then(|x| x.as_array()) {
                    for c in arr {
                        let iid = c.get("itemId").and_then(|x| x.as_u64()).unwrap_or(0);
                        let cnt = c.get("count").and_then(|x| x.as_i64()).unwrap_or(0);
                        if iid > 0 && cnt > 0 {
                            costs.push((iid, cnt));
                        }
                    }
                }
                if !costs.is_empty() {
                    cat.strengthen_costs.insert((tid, tlv, slv), costs);
                    let e = cat.max_stth.entry((tid, tlv)).or_insert(0);
                    if slv > *e {
                        *e = slv;
                    }
                }
            }
        }
        if let Some(lv_obj) = v.get("levels").and_then(|x| x.as_object()) {
            for (k, row) in lv_obj {
                let mut parts = k.split(':');
                let tid: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let lv: u8 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                if tid == 0 || lv == 0 {
                    continue;
                }
                let mut costs = Vec::new();
                if let Some(arr) = row.get("advanceCosts").and_then(|x| x.as_array()) {
                    for c in arr {
                        let iid = c.get("itemId").and_then(|x| x.as_u64()).unwrap_or(0);
                        let mut cnt = c.get("count").and_then(|x| x.as_i64()).unwrap_or(0);
                        // Balance override: Lv.5 -> Lv.6 Phiếu đổi Skin Tank (3000151) reduced from 100 to 10.
                        if lv == 5 && iid == 3000151 {
                            cnt = 10;
                        }
                        if iid > 0 && cnt > 0 {
                            costs.push((iid, cnt));
                        }
                    }
                }
                if !costs.is_empty() {
                    cat.advance_costs.insert((tid, lv), costs);
                }
            }
        }
        cat
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_vietnam_registration_contacts() {
        let email = "pilot+43@example.com";
        for invalid in [
            "",
            "abc",
            "abc@@example.com",
            "a @test.vn",
            "a@.vn",
            "a..b@test.vn",
        ] {
            assert!(registration_contacts(invalid, "0912345678").is_err());
        }
        for invalid in [
            "",
            "0123456789",
            "+840912345678",
            "091234567",
            "09012345678",
            "+19012345678",
            "09abcd5678",
        ] {
            assert!(registration_contacts(email, invalid).is_err());
        }
        for number in ["0912345678", "+84 912 345 678", "0912.345.678"] {
            assert_eq!(
                registration_contacts(email, number).unwrap().1,
                "+84912345678"
            );
        }
    }

    #[test]
    fn shop_rejects_unported_tank_before_spending_currency() {
        let tmp_path = std::env::temp_dir().join(format!(
            "bangbang_rust_unported_shop_test_{}.sqlite3",
            random_hex(6)
        ));
        let db = DbStore::open(&tmp_path).expect("open temp db");
        let session = db.register("unported_shop_tester", "secret123").unwrap();
        let tank = [10000000u64, 99999999]
            .into_iter()
            .find(|id| !crate::engine::kits::is_ported(*id as i64))
            .unwrap();
        let offer = serde_json::json!([{
            "goodsId": 991001,
            "itemId": tank,
            "tab": 2,
            "grantKind": "tank",
            "name": "unported test tank",
            "containerType": 0,
            "maxCount": 1,
            "available": true,
            "payments": [{"key":"primary", "coinType":1, "price":1, "quantity":1}]
        }]);
        db.set_setting("admin_shop_catalog_override", &offer.to_string())
            .unwrap();
        let before = db
            .load_profile(session.profile_id)
            .unwrap()
            .unwrap()
            .currency;
        let err = db
            .purchase_shop_offer(session.profile_id, 991001, 1, 1, Some("unported"))
            .expect_err("unported tank must not be sold");
        assert!(err.contains("chưa được mở"));
        let after = db
            .load_profile(session.profile_id)
            .unwrap()
            .unwrap()
            .currency;
        assert_eq!(after, before, "rejected purchase must not debit currency");
        assert!(db.load_garage_tanks(session.profile_id).unwrap().is_empty());
        drop(db);
        let _ = std::fs::remove_file(&tmp_path);
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn phase1_db_wal_register_login_session_and_logout() {
        let tmp_path = std::env::temp_dir().join(format!(
            "bangbang_rust_phase1_test_{}.sqlite3",
            random_hex(6)
        ));
        let db = DbStore::open(&tmp_path).expect("open temp sqlite db");
        assert_eq!(db.journal_mode().unwrap().to_lowercase(), "wal");
        assert_eq!(db.quick_check().unwrap().to_lowercase(), "ok");

        // Register creates user + character + session atomically
        let reg = db.register("rust_pilot", "secret123").expect("register");
        assert_eq!(reg.username, "rust_pilot");
        assert!(reg.profile_id > 100000);

        // Duplicate register rejected cleanly
        assert!(db.register("rust_pilot", "secret123").is_err());

        // Wrong password rejected
        assert!(db.login("rust_pilot", "wrong_pw", "127.0.0.1").is_err());

        // Valid login succeeds and mints session
        let logged = db
            .login("rust_pilot", "secret123", "127.0.0.1")
            .expect("login");
        assert_eq!(logged.profile_id, reg.profile_id);

        // Cookie restore mints a separate native token for WS C51
        let restored = db
            .restore_session_by_cookie(&logged.cookie)
            .unwrap()
            .expect("valid cookie");
        assert_ne!(restored.login_token, logged.login_token);

        // WS C51 native token verification passes
        let verified_pid = db
            .verify_native_token("rust_pilot", &restored.login_token)
            .unwrap();
        assert_eq!(verified_pid, Some(reg.profile_id));

        // Logout invalidates cookie & native token
        let removed = db.logout_cookie(&logged.cookie).unwrap();
        assert!(removed >= 1);
        assert!(db
            .restore_session_by_cookie(&logged.cookie)
            .unwrap()
            .is_none());

        assert_eq!(db.quick_check().unwrap().to_lowercase(), "ok");
        drop(db);
        let _ = std::fs::remove_file(&tmp_path);
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn first_name_is_unique_and_can_only_be_chosen_once() {
        let path = std::env::temp_dir().join(format!("bb_first_name_{}.sqlite3", random_hex(6)));
        let db = DbStore::open(&path).unwrap();
        let a = db.register("firstpilot", "secret123").unwrap().profile_id;
        let b = db.register("otherpilot", "secret123").unwrap().profile_id;
        assert!(db.first_name_pending(a).unwrap());
        for invalid in ["a", "abcdefghijklm", "a b", "A<", "X!"] {
            assert!(db.choose_first_name(a, invalid).is_err());
        }
        db.choose_first_name(a, "BắnGà43").unwrap();
        assert!(!db.first_name_pending(a).unwrap());
        assert!(db.choose_first_name(a, "SecondName").is_err());
        assert!(db.choose_first_name(b, "BẮNGÀ43").is_err());
        assert!(db.first_name_pending(b).unwrap());
        db.choose_first_name(b, "otherpilot").unwrap();
        assert!(!db.first_name_pending(b).unwrap());
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn phase1_reads_isolated_copy_of_bangbang_sqlite3() {
        let src_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("bangbang_test.sqlite3");
        if !src_path.is_file() {
            return;
        }
        let copy_path = std::env::temp_dir().join(format!(
            "bangbang_rust_isolated_copy_{}.sqlite3",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&copy_path);
        std::fs::copy(&src_path, &copy_path).expect("copy bangbang_test.sqlite3");
        let db = DbStore::open(&copy_path).expect("open isolated bangbang_test.sqlite3");
        assert_eq!(db.journal_mode().unwrap().to_lowercase(), "wal");
        assert_eq!(db.quick_check().unwrap().to_lowercase(), "ok");
        let count = db.user_count().expect("count users");
        assert!(count >= 0);
        drop(db);
        let _ = std::fs::remove_file(&copy_path);
        let _ = std::fs::remove_file(format!("{}-wal", copy_path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", copy_path.display()));
    }

    #[test]
    fn db_cleanup_prunes_expired_and_excess_sessions() {
        let tmp_path = std::env::temp_dir().join(format!(
            "bangbang_rust_cleanup_test_{}.sqlite3",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp_path);
        let db = DbStore::open(&tmp_path).expect("open db");
        let _ = db.register("user1", "pass123").expect("register user1");
        let now_s = (now_ms_i64() as f64) / 1000.0;
        db.with_conn(|c| {
            // 3 expired sessions
            for i in 0..3 {
                c.execute(
                    "INSERT INTO sessions(token, username, cookie, exp) VALUES(?1, 'user1', ?2, ?3)",
                    params![
                        format!("exp_{i}"),
                        format!("cexp_{i}"),
                        now_s - 60.0 - i as f64
                    ],
                )
                .map_err(|e| e.to_string())?;
            }
            // 8 active sessions for same user (should trim down to newest 5)
            for i in 0..8 {
                c.execute(
                    "INSERT INTO sessions(token, username, cookie, exp) VALUES(?1, 'user1', ?2, ?3)",
                    params![
                        format!("act_{i}"),
                        format!("cact_{i}"),
                        now_s + 3600.0 + i as f64
                    ],
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .unwrap();

        let (sessions_removed, _other_removed) = db.run_db_cleanup(false).expect("cleanup ok");
        assert!(sessions_removed >= 6);
        let remaining: i64 = db
            .with_conn(|c| {
                c.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
                    .map_err(|e| e.to_string())
            })
            .unwrap();
        assert_eq!(remaining, 5);
        drop(db);
        let _ = std::fs::remove_file(&tmp_path);
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn strengthen_and_advance_deduct_real_materials_and_lv6_skin_ticket_is_10() {
        let tmp_path = std::env::temp_dir().join(format!(
            "bangbang_tank_upgrade_mat_test_{}.sqlite3",
            now_ms_i64()
        ));
        let _ = std::fs::remove_file(&tmp_path);
        let db = DbStore::open(&tmp_path).expect("open db");
        let sess = db.register("upgrader_u", "pass1234").expect("register");
        let pid = sess.profile_id;

        // Seed Iron Man (10000001) at LV.1 CH0
        let uuid = "tank-up-ironman";
        db.with_conn_mut(|c| {
            c.execute(
                "INSERT OR REPLACE INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, 0, ?2, 10000001, ?3)",
                params![pid as i64, uuid, serde_json::json!({
                    "tank_id": 10000001,
                    "level": 1,
                    "stth_level": 0,
                    "stth_count": 0,
                    "ext_flag": 2,
                    "external_id": 0
                }).to_string()],
            ).map_err(|e| e.to_string())?;
            Ok(())
        })
        .unwrap();

        // Strengthening without materials must fail
        assert!(db.strengthen_tank_by_uuid(pid, uuid).is_err());

        // Grant exact CH1 materials for Iron Man (3000001 x5, 3000051 x10) in container 3
        let stth1_costs = garage_recipe_catalog()
            .strengthen_costs
            .get(&(10000001, 1, 1))
            .expect("ironman lv1 ch1 recipe")
            .clone();
        db.with_conn_mut(|c| {
            let mut inv = crate::py_storage::read_inventory(c, pid).unwrap_or_default();
            for &(iid, cnt) in &stth1_costs {
                crate::py_storage::add_item(&mut inv, iid, 3, cnt + 2, "mat");
            }
            crate::py_storage::write_inventory(c, pid, &inv)
        })
        .unwrap();

        let (row, _cur) = db
            .strengthen_tank_by_uuid(pid, uuid)
            .expect("strengthen succeeds with exact materials");
        assert_eq!(row.strengthen_level, 1);
        let bag3 = db.load_bag_container(pid, 3);
        for &(iid, _) in &stth1_costs {
            let rem: i32 = bag3
                .iter()
                .filter(|it| u64::from(it.template_id) == iid)
                .map(|it| it.count)
                .sum();
            assert_eq!(rem, 2, "expected exact deduction for item {iid}");
        }

        // Advance LV.5 CH10 -> LV.6 must require ONLY 10 Phiếu đổi Skin Tank (3000151), not 100
        let lv5_costs = garage_recipe_catalog()
            .advance_costs
            .get(&(10000001, 5))
            .expect("ironman lv5 advance recipe")
            .clone();
        assert_eq!(
            lv5_costs
                .iter()
                .find(|&&(id, _)| id == 3000151)
                .map(|&(_, c)| c),
            Some(10),
            "3000151 cost for Lv5->Lv6 must be 10"
        );
        db.with_conn_mut(|c| {
            c.execute(
                "UPDATE garage SET data = ?1 WHERE profile_id = ?2 AND uuid = ?3",
                params![
                    serde_json::json!({
                        "tank_id": 10000001,
                        "level": 5,
                        "stth_level": 10,
                        "stth_count": 10,
                        "ext_flag": 2,
                        "external_id": 0
                    })
                    .to_string(),
                    pid as i64,
                    uuid
                ],
            )
            .map_err(|e| e.to_string())?;
            let mut inv = crate::py_storage::read_inventory(c, pid).unwrap_or_default();
            for &(iid, cnt) in &lv5_costs {
                let cont = if iid == 3000201 { 2 } else { 3 };
                crate::py_storage::add_item(&mut inv, iid, cont, cnt, "lv6mat");
            }
            crate::py_storage::write_inventory(c, pid, &inv)
        })
        .unwrap();

        let (row6, _) = db
            .advance_tank_by_uuid(pid, uuid)
            .expect("advance Lv5->Lv6 succeeds with 10 skin tickets");
        assert_eq!(row6.level, 6);
        assert_eq!(row6.strengthen_level, 0);
        // Verify 3000151 was fully deducted (0 left)
        let rem_tickets: i32 = db
            .load_bag_container(pid, 3)
            .iter()
            .filter(|it| it.template_id == 3000151)
            .map(|it| it.count)
            .sum();
        assert_eq!(rem_tickets, 0);

        drop(db);
        let _ = std::fs::remove_file(&tmp_path);
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn leaderboard_uses_primary_tank_and_mastery_top1_skin_and_halo() {
        let tmp_path = std::env::temp_dir().join(format!(
            "bangbang_rust_lb_skin_halo_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp_path).expect("open db");
        let sess = db.register("top1_hero", "secret123").expect("register");
        let pid = sess.profile_id;

        // Add a second tank (Spider-Man 10000002) at ordinal=99 with level=5, skin=3000180, halo=5500014
        let test_tid: u32 = 10000002;
        let test_uuid = format!("tank2-test-{}", pid);
        db.with_conn_mut(|c| {
            c.execute(
                "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, 99, ?2, ?3, ?4)",
                params![
                    pid as i64,
                    test_uuid,
                    test_tid as i64,
                    serde_json::json!({
                        "tank_id": test_tid,
                        "level": 5,
                        "ext_flag": 0,
                        "external_id": 3000180,
                        "halo_id": 5500014
                    })
                    .to_string()
                ],
            )
            .map_err(|e| e.to_string())?;
            c.execute(
                "INSERT INTO tank_mastery(user_id, tank_id, mastery_points, wins, matches_played, updated_at)
                 VALUES(?1, ?2, 500, 12, 15, 1)",
                params![pid as i64, test_tid as i64],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
        .expect("seed tank2 + mastery");

        // Set tank2 as Chủ Chiến
        db.set_primary_tank(pid, &test_uuid).expect("set primary");

        // 1. Bảng XH thường must expose tank2 + skin + halo (NOT starter tank ordinal=0)
        let hero_map = db.list_all_public_hero_map();
        let row = hero_map.get(&pid).expect("hero row present");
        assert_eq!(row["char_maintank"], test_tid);
        assert_eq!(row["char_maintank_l"], 5);
        assert_eq!(row["char_maintank_e"], 3000180);
        assert_eq!(row["halo_id"], 5500014);

        // 2. Bảng XH Tank catalog must expose Top 1's skin, level & halo for tank2
        let catalog = db.list_mastery_tanks_catalog(Some(pid));
        let card = catalog
            .iter()
            .find(|v| v["tankId"] == test_tid)
            .expect("tank2 card");
        assert_eq!(card["top1Level"], 5);
        assert_eq!(card["top1ExternalId"], 3000180);
        assert_eq!(card["top1HaloId"], 5500014);

        // 3. Bảng XH Tank leaderboard rows also carry externalId & haloId
        let lb = db
            .tank_mastery_leaderboard(test_tid, 1, 10, Some(pid))
            .expect("mastery lb");
        let top1_row = &lb["entries"][0];
        assert_eq!(top1_row["tankLevel"], 5);
        assert_eq!(top1_row["externalId"], 3000180);
        assert_eq!(top1_row["haloId"], 5500014);

        drop(db);
        let _ = std::fs::remove_file(&tmp_path);
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-shm"));
    }

    #[test]
    fn hero_rank_cache_serves_600_players_7000_tanks_under_5ms() {
        let tmp_path = std::env::temp_dir().join(format!(
            "bb_rust_hero_cache_{}_{}.sqlite3",
            std::process::id(),
            now_ms_i64()
        ));
        let db = DbStore::open(&tmp_path).expect("open tmp db");
        db.with_conn(|c| {
            let tx = c.unchecked_transaction().map_err(|e| e.to_string())?;
            for i in 1..=600_i64 {
                let uname = format!("u{}", i);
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

        // Hold the main writer mutex while refreshing: proves read-only connection bypasses self.conn!
        let cold_start = Instant::now();
        {
            let _writer_locked = db.conn.lock().expect("lock writer");
            db.refresh_hero_rank_cache();
        }
        let cold_ms = cold_start.elapsed().as_secs_f64() * 1000.0;

        // Cached read must finish well under 5ms (both ranks & map share the same snapshot).
        let warm_start = Instant::now();
        let ranks = db.list_public_hero_ranks_arc();
        let map = db.list_all_public_hero_map_arc();
        let warm_ms = warm_start.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "hero_rank_cache benchmark: cold={:.2}ms warm(ranks+map)={:.4}ms",
            cold_ms, warm_ms
        );

        assert_eq!(ranks.len(), 600);
        assert_eq!(map.len(), 600);
        assert_eq!(ranks[0]["char_rank"], 1);
        assert_eq!(ranks[0]["char_maintank"], 10000003);
        assert_eq!(ranks[0]["char_maintank_e"], 3000180);
        assert_eq!(ranks[0]["halo_id"], 5500014);
        assert_eq!(map[&1]["char_avatar"], 3000011);
        assert!(
            warm_ms < 5.0,
            "expected cached hero rank lookup < 5ms, got {:.3}ms",
            warm_ms
        );

        drop(db);
        let _ = std::fs::remove_file(&tmp_path);
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-wal"));
        let _ = std::fs::remove_file(tmp_path.with_extension("sqlite3-shm"));
    }
}
