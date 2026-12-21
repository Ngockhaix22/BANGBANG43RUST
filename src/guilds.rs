//! Full Sixcube Guild system (`C68/69/76/77/320..322/651..672/778` + `C250` cards & donation)
//! backed by atomic SQLite WAL transactions on `guilds`, `guild_teams`, `guild_members`,
//! `guild_applications`, `guild_invites`, and `settings(guild_account:{pid})`.
//! Mirrors `d:\BANGBANG\server\guilds.py` and `d:\BANGBANG\server\guild_protocol.py`.

use crate::db::{CurrencyState, DbStore};
use crate::sixcube::{self, BinReader, BinWriter};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

pub const C_GUILD_CREATE_TEAM: u16 = 68;
pub const C_GUILD_CREATE_NATIVE: u16 = 69;
pub const C_GUILD_RENAME_TEAM: u16 = 76;
pub const C_GUILD_RENAME: u16 = 77;
pub const C_GUILD_LEARN: u16 = 320;
pub const C_GUILD_UNLOCK_SLOT: u16 = 321;
pub const C_GUILD_EQUIP_SKILL: u16 = 322;
pub const C_GUILD_JOIN: u16 = 651;
pub const C_GUILD_CREATE: u16 = 651; // legacy alias
pub const C_GUILD_LEAVE: u16 = 652;
pub const C_GUILD_KICK: u16 = 653;
pub const C_GUILD_APPOINT: u16 = 654;
pub const C_GUILD_APPLY: u16 = 654; // legacy alias
pub const C_GUILD_SETTINGS: u16 = 655;
pub const C_GUILD_APPROVE: u16 = 655; // legacy alias
pub const C_GUILD_APPLY_NATIVE: u16 = 656;
pub const C_GUILD_APPLICATIONS: u16 = 657;
pub const C_GUILD_APPROVE_NATIVE: u16 = 658;
pub const C_GUILD_REJECT: u16 = 659;
pub const C_GUILD_UPGRADE: u16 = 660;
pub const C_GUILD_NOTICE: u16 = 660; // legacy alias
pub const C_GUILD_CHANNEL: u16 = 661;
pub const C_GUILD_NOTICE_NATIVE: u16 = 662;
pub const C_GUILD_RECRUIT: u16 = 663;
pub const C_GUILD_TEAM_REFRESH: u16 = 664;
pub const C_GUILD_DISSOLVE_TEAM: u16 = 665;
pub const C_GUILD_DONATE: u16 = 665; // legacy alias
pub const C_GUILD_REFRESH: u16 = 666;
pub const C_GUILD_REFRESH_ALT: u16 = 667;
pub const C_GUILD_MOVE: u16 = 668;
pub const C_GUILD_RESEARCH: u16 = 672;
pub const C_GUILD_INVITE_TEAM: u16 = 669;
pub const C_GUILD_ACCEPT_TEAM: u16 = 670;
pub const C_GUILD_INVITE: u16 = 778;

pub const GUILD_CARD_CREATE: u64 = 2600007;
pub const GUILD_CARD_RENAME: u64 = 2600006;
pub const GUILD_CARD_RENAME_TEAM: u64 = 2600003;
pub const GUILD_DONATION_ITEM: u64 = 8000002;
pub const GUILD_CARD_PRICE: i64 = 10_000;
pub const GUILD_SLOTS: [u32; 5] = [1, 5, 6, 7, 8];
const DONATION_SILVER_DAILY_POINTS: i64 = 50_000_000;
const DONATION_CASH_DAILY_POINTS: i64 = 10_000;
const NATIVE_SIGNED_MAX: i64 = 0x7fff_ffff;

pub const S_GUILD_BUDDIES: u16 = 1508;
pub const S_GUILD_INFO: u16 = 1800;
pub const S_GUILD_LEFT: u16 = 1801;
pub const S_GUILD_KICKED: u16 = 1802;
pub const S_GUILD_APPLICATIONS: u16 = 1816;
pub const S_GUILD_MEMBERS: u16 = 1831;
pub const S_GUILD_RESEARCH: u16 = 1832;

pub fn is_guild_opcode(msg_id: u16) -> bool {
    matches!(
        msg_id,
        68 | 69 | 76 | 77 | 320 | 321 | 322 | 651..=672 | 778
    )
}

pub fn ensure_guild_schema(db: &DbStore) -> Result<(), String> {
    db.with_conn(|conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS guilds (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL UNIQUE,
                data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS guild_teams (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                guild INTEGER NOT NULL,
                name TEXT NOT NULL,
                data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS guild_members (
                profile INTEGER PRIMARY KEY,
                guild INTEGER NOT NULL,
                team INTEGER NOT NULL DEFAULT 0,
                data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS guild_applications (
                guild INTEGER NOT NULL,
                profile INTEGER NOT NULL,
                inviter TEXT NOT NULL DEFAULT '',
                PRIMARY KEY(guild, profile)
            );
            CREATE TABLE IF NOT EXISTS guild_invites (
                profile INTEGER NOT NULL,
                guild INTEGER NOT NULL,
                team INTEGER NOT NULL,
                starter INTEGER NOT NULL DEFAULT 0,
                expires INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY(profile, guild, team)
            );",
        )
        .map_err(|e| format!("ensure_guild_schema failed: {}", e))
    })
}

fn today_iso() -> String {
    let secs = (sixcube::now_unix_ms() / 1000) as i64;
    let days = secs / 86_400;
    format!("d{}", days)
}

fn now_secs() -> i64 {
    (sixcube::now_unix_ms() / 1000) as i64
}

fn load_account(conn: &Connection, profile_id: u64) -> Value {
    let key = format!("guild_account:{}", profile_id);
    let mut v: Value = conn
        .query_row(
            "SELECT value FROM settings WHERE name=?1",
            params![key],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .filter(|val: &Value| val.is_object())
        .unwrap_or_else(|| {
            json!({
                "learned": {},
                "slots": {},
                "flags": 0,
                "joined_day": "",
                "last_seen": 0,
                "day": "",
                "silver_donation": 0,
                "cash_donation": 0
            })
        });
    let today = today_iso();
    if v.get("day").and_then(|x| x.as_str()).unwrap_or("") != today {
        v["day"] = json!(today);
        v["silver_donation"] = json!(0);
        v["cash_donation"] = json!(0);
    }
    if v.get("learned").and_then(|x| x.as_object()).is_none() {
        v["learned"] = json!({});
    }
    if v.get("slots").and_then(|x| x.as_object()).is_none() {
        v["slots"] = json!({});
    }
    v
}

fn save_account(conn: &Connection, profile_id: u64, val: &Value) -> Result<(), String> {
    let key = format!("guild_account:{}", profile_id);
    conn.execute(
        "INSERT INTO settings(name, value) VALUES(?1, ?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![key, val.to_string()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn clear_member_guild_skills(conn: &Connection, profile_id: u64) {
    let mut acc = load_account(conn, profile_id);
    acc["learned"] = json!({});
    acc["slots"] = json!({});
    let _ = save_account(conn, profile_id, &acc);
    if let Some(mut ws) = world_state_for(conn, profile_id) {
        if ws
            .get("guild_build")
            .and_then(|v| v.as_object())
            .map_or(false, |m| !m.is_empty())
        {
            ws["guild_build"] = json!({});
            let _ = conn.execute(
                "UPDATE worlds SET state=?1 WHERE profile_id=?2",
                params![ws.to_string(), profile_id as i64],
            );
        }
    }
}

fn name_checked(raw: &str) -> Result<String, String> {
    let clean = raw.trim();
    if clean.is_empty() || clean.as_bytes().len() > 24 || clean.chars().any(|c| (c as u32) < 32) {
        return Err(
            "Tên không được trống, tối đa 24 byte UTF-8 và không chứa ký tự điều khiển."
                .to_string(),
        );
    }
    Ok(clean.to_string())
}

/// Team ("Đội") names are shown as the player's name tag `[XXXX]`, so they are at most 4 characters.
pub const TEAM_NAME_MAX_CHARS: usize = 4;

fn team_name_checked(raw: &str) -> Result<String, String> {
    let clean = name_checked(raw)?;
    if clean.chars().count() > TEAM_NAME_MAX_CHARS {
        return Err(format!("Tên Đội tối đa {} ký tự.", TEAM_NAME_MAX_CHARS));
    }
    Ok(clean)
}

/// Default team name when none is given: the first 4 characters of the guild name.
fn default_team_name(guild_name: &str) -> String {
    guild_name.trim().chars().take(TEAM_NAME_MAX_CHARS).collect()
}

fn world_state_for(conn: &Connection, profile_id: u64) -> Option<Value> {
    conn.query_row(
        "SELECT state FROM worlds WHERE profile_id=?1",
        params![profile_id as i64],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|s| serde_json::from_str(&s).ok())
}

fn profile_char_uuid(conn: &Connection, profile_id: u64) -> String {
    if profile_id == 0 {
        return String::new();
    }
    world_state_for(conn, profile_id)
        .and_then(|v| {
            v.get("char_uuid")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| format!("char-{}", profile_id))
}

fn find_character(conn: &Connection, text: &str) -> Result<u64, String> {
    let mut stmt = conn
        .prepare("SELECT profile_id, state FROM worlds")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    for row in rows.flatten() {
        if let Ok(st) = serde_json::from_str::<Value>(&row.1) {
            let cu = st.get("char_uuid").and_then(|v| v.as_str()).unwrap_or("");
            let nm = st.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if text == cu || text == nm {
                return Ok(row.0 as u64);
            }
        }
    }
    Err("Không tìm thấy nhân vật.".to_string())
}

pub fn guild_team_member_limit(guild_level: u32) -> i64 {
    if guild_level >= 5 {
        30
    } else if guild_level >= 3 {
        20
    } else {
        10
    }
}

fn guild_level_meta(conn: &Connection, level: u32) -> (u32, i64, bool) {
    // Returns (max_team_count, next_coin_cost, has_next_level)
    let row: Option<(i64, i64)> = conn
        .query_row(
            "SELECT CAST(COALESCE(NULLIF(nTeamCount,''),'1') AS INTEGER), \
                    CAST(COALESCE(NULLIF(iNextCoin,''),'0') AS INTEGER) \
             FROM client_GuildTemplate_table WHERE CAST(nLevel AS INTEGER)=?1 LIMIT 1",
            params![level as i64],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    let has_next: bool = conn
        .query_row(
            "SELECT 1 FROM client_GuildTemplate_table WHERE CAST(nLevel AS INTEGER)=?1 LIMIT 1",
            params![(level + 1) as i64],
            |r| r.get::<_, i64>(0),
        )
        .optional()
        .ok()
        .flatten()
        .is_some();
    match row {
        Some((tc, cost)) => (tc.max(1) as u32, cost.max(0), has_next),
        None => ((level + 1).min(5), (level as i64) * 5000, level < 10),
    }
}

fn guild_skill_row(conn: &Connection, group: u32, level: u32) -> Option<(u32, i64, u32, i64, u32)> {
    // Returns (need_guild_level, research_fee, char_level_min, need_merit, skill_pvp_id)
    conn.query_row(
        "SELECT CAST(COALESCE(NULLIF(nNeedGuildLevel,''),'1') AS INTEGER), \
                CAST(COALESCE(NULLIF(nResearchFee,''),'0') AS INTEGER), \
                CAST(COALESCE(NULLIF(nCharLevelMin,''),'1') AS INTEGER), \
                CAST(COALESCE(NULLIF(nNeedMerit,''),'0') AS INTEGER), \
                CAST(COALESCE(NULLIF(nSkillTpltPvpId,''),'0') AS INTEGER) \
         FROM client_GuildSkillTemplate_table \
         WHERE CAST(nGuildSkillId AS INTEGER)=?1 AND CAST(nLevel AS INTEGER)=?2 LIMIT 1",
        params![group as i64, level as i64],
        |r| {
            Ok((
                r.get::<_, i64>(0)?.max(1) as u32,
                r.get::<_, i64>(1)?.max(0),
                r.get::<_, i64>(2)?.max(1) as u32,
                r.get::<_, i64>(3)?.max(0),
                r.get::<_, i64>(4)?.max(0) as u32,
            ))
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn skill_template_type(conn: &Connection, skill_id: u32) -> i64 {
    conn.query_row(
        "SELECT CAST(COALESCE(NULLIF(nType,''),'0') AS INTEGER) \
         FROM client_SkillTemplate_table WHERE CAST(nId AS INTEGER)=?1 LIMIT 1",
        params![skill_id as i64],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

fn load_member_row(conn: &Connection, profile_id: u64) -> Option<(i64, i64, Value)> {
    conn.query_row(
        "SELECT guild, team, data FROM guild_members WHERE profile=?1",
        params![profile_id as i64],
        |r| {
            let g: i64 = r.get(0)?;
            let t: i64 = r.get(1)?;
            let d: String = r.get(2)?;
            Ok((g, t, serde_json::from_str(&d).unwrap_or_else(|_| json!({}))))
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn load_guild_row(conn: &Connection, gid: i64) -> Option<(String, Value)> {
    conn.query_row(
        "SELECT name, data FROM guilds WHERE id=?1",
        params![gid],
        |r| {
            let n: String = r.get(0)?;
            let d: String = r.get(1)?;
            Ok((n, serde_json::from_str(&d).unwrap_or_else(|_| json!({}))))
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn load_team_row(conn: &Connection, tid: i64) -> Option<(i64, String, Value)> {
    conn.query_row(
        "SELECT guild, name, data FROM guild_teams WHERE id=?1",
        params![tid],
        |r| {
            let g: i64 = r.get(0)?;
            let n: String = r.get(1)?;
            let d: String = r.get(2)?;
            Ok((g, n, serde_json::from_str(&d).unwrap_or_else(|_| json!({}))))
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn is_officer(gdata: &Value, profile_id: u64, leader_only: bool) -> bool {
    let leader = gdata.get("leader").and_then(|v| v.as_u64()).unwrap_or(0);
    let vice = gdata.get("vice").and_then(|v| v.as_u64()).unwrap_or(0);
    if leader_only {
        profile_id == leader
    } else {
        profile_id == leader || profile_id == vice
    }
}

fn join_member_tx(
    conn: &Connection,
    gid: i64,
    gdata: &Value,
    target: u64,
    tid: i64,
    now: i64,
    merit: i64,
) -> Result<(), String> {
    if load_member_row(conn, target).is_some() {
        return Err("Nhân vật đã ở trong một Guild.".to_string());
    }
    let st = world_state_for(conn, target).unwrap_or_else(|| json!({ "level": 1 }));
    let lv = st.get("level").and_then(|v| v.as_u64()).unwrap_or(1);
    let min_lv = gdata.get("min_level").and_then(|v| v.as_u64()).unwrap_or(1);
    let min_ladder = gdata
        .get("min_ladder")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    if lv < min_lv {
        return Err("Nhân vật chưa đủ cấp vào Guild.".to_string());
    }
    if min_ladder > 0 {
        return Err("Nhân vật chưa đạt điều kiện xếp hạng của Guild.".to_string());
    }
    let (tgid, _, _) =
        load_team_row(conn, tid).ok_or_else(|| "Đội không thuộc Guild này.".to_string())?;
    if tgid != gid {
        return Err("Đội không thuộc Guild này.".to_string());
    }
    let guild_lv = gdata.get("level").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
    let max_members = guild_team_member_limit(guild_lv);
    let cnt: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM guild_members WHERE team=?1",
            params![tid],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if cnt >= max_members {
        return Err(format!("Đội đã đủ {} thành viên.", max_members));
    }
    clear_member_guild_skills(conn, target);
    let mut acc = load_account(conn, target);
    let mdata = json!({
        "joined": now,
        "transferred": 0,
        "merit": merit,
        "all_merit": merit
    });
    conn.execute(
        "INSERT INTO guild_members(profile, guild, team, data) VALUES(?1, ?2, ?3, ?4)",
        params![target as i64, gid, tid, mdata.to_string()],
    )
    .map_err(|e| e.to_string())?;
    let _ = conn.execute(
        "DELETE FROM guild_applications WHERE profile=?1",
        params![target as i64],
    );
    let _ = conn.execute(
        "DELETE FROM guild_invites WHERE profile=?1",
        params![target as i64],
    );
    acc["joined_day"] = json!(today_iso());
    save_account(conn, target, &acc)?;
    Ok(())
}

// ---- Legacy / Direct Public Helpers (kept compatible with existing tests) ----

pub fn create_guild(db: &DbStore, profile_id: u64, name: &str) -> Result<i64, String> {
    ensure_guild_schema(db)?;
    let clean = name_checked(name)?;
    let now = now_secs();
    db.with_conn_mut(|conn| {
        if load_member_row(conn, profile_id).is_some() {
            return Err("Bạn đã ở trong một Guild rồi.".to_string());
        }
        let guild_data = json!({
            "leader": profile_id,
            "vice": 0,
            "level": 1,
            "coin": 1000,
            "created": now,
            "min_level": 1,
            "min_ladder": 0,
            "settings": 1,
            "notice": "Chào mừng thành viên mới!",
            "recruit": "Tuyển thành viên hoạt động năng nổ!",
            "channel": "",
            "research": {}
        });
        conn.execute(
            "INSERT INTO guilds(name, data) VALUES(?1, ?2)",
            params![clean, guild_data.to_string()],
        )
        .map_err(|_| "Tên Guild đã có người sử dụng.".to_string())?;
        let gid = conn.last_insert_rowid();
        let team_data = json!({
            "leader": profile_id,
            "created": now,
            "level": 1,
            "glory": 0,
            "coin": 1000,
            "merit": 0
        });
        conn.execute(
            "INSERT INTO guild_teams(guild, name, data) VALUES(?1, ?2, ?3)",
            params![gid, default_team_name(&clean), team_data.to_string()],
        )
        .map_err(|e| e.to_string())?;
        let tid = conn.last_insert_rowid();
        let mdata = json!({
            "joined": now,
            "transferred": 0,
            "merit": 2000,
            "all_merit": 2000
        });
        conn.execute(
            "INSERT INTO guild_members(profile, guild, team, data) VALUES(?1, ?2, ?3, ?4)",
            params![profile_id as i64, gid, tid, mdata.to_string()],
        )
        .map_err(|e| e.to_string())?;
        Ok(gid)
    })
}

pub fn create_guild_with_card(
    db: &DbStore,
    profile_id: u64,
    guild_name: &str,
    team_name: &str,
) -> Result<i64, String> {
    ensure_guild_schema(db)?;
    let gclean = name_checked(guild_name)?;
    let tclean = if team_name.trim().is_empty() {
        default_team_name(&gclean)
    } else {
        team_name_checked(team_name)?
    };
    let now = now_secs();
    db.with_conn_mut(|conn| {
        if load_member_row(conn, profile_id).is_some() {
            return Err("Bạn đã ở trong một Guild rồi.".to_string());
        }
        if !crate::progression::consume_item(conn, profile_id, GUILD_CARD_CREATE, 1)? {
            return Err("Bạn chưa có Thẻ Tạo Guild. Hãy mua thẻ trước.".to_string());
        }
        let guild_data = json!({
            "leader": profile_id,
            "vice": 0,
            "level": 1,
            "coin": 1000,
            "created": now,
            "min_level": 1,
            "min_ladder": 0,
            "settings": 0,
            "notice": "",
            "recruit": "",
            "channel": "",
            "research": {}
        });
        conn.execute(
            "INSERT INTO guilds(name, data) VALUES(?1, ?2)",
            params![gclean, guild_data.to_string()],
        )
        .map_err(|_| "Tên Guild đã có người sử dụng.".to_string())?;
        let gid = conn.last_insert_rowid();
        let team_data = json!({
            "leader": profile_id,
            "created": now,
            "level": 1,
            "glory": 0,
            "coin": 1000,
            "merit": 0
        });
        conn.execute(
            "INSERT INTO guild_teams(guild, name, data) VALUES(?1, ?2, ?3)",
            params![gid, tclean, team_data.to_string()],
        )
        .map_err(|_| "Tên đội đã có người sử dụng.".to_string())?;
        let tid = conn.last_insert_rowid();
        let mdata = json!({
            "joined": now,
            "transferred": 0,
            "merit": 2000,
            "all_merit": 2000
        });
        conn.execute(
            "INSERT INTO guild_members(profile, guild, team, data) VALUES(?1, ?2, ?3, ?4)",
            params![profile_id as i64, gid, tid, mdata.to_string()],
        )
        .map_err(|e| e.to_string())?;
        let mut acc = load_account(conn, profile_id);
        acc["joined_day"] = json!(today_iso());
        save_account(conn, profile_id, &acc)?;
        Ok(gid)
    })
}

pub fn leave_guild(db: &DbStore, profile_id: u64) -> Result<(), String> {
    ensure_guild_schema(db)?;
    db.with_conn_mut(|conn| {
        let Some((gid, _, _)) = load_member_row(conn, profile_id) else {
            return Err("Bạn chưa tham gia Guild.".to_string());
        };
        let (_, mut gdata) =
            load_guild_row(conn, gid).ok_or_else(|| "Guild không tồn tại.".to_string())?;
        let member_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM guild_members WHERE guild=?1",
                params![gid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if gdata.get("leader").and_then(|v| v.as_u64()) == Some(profile_id) && member_count > 1 {
            return Err("Hãy chuyển chức chủ hội trước khi rời Guild.".to_string());
        }
        conn.execute(
            "DELETE FROM guild_members WHERE profile=?1",
            params![profile_id as i64],
        )
        .map_err(|e| e.to_string())?;
        clear_member_guild_skills(conn, profile_id);
        if gdata.get("vice").and_then(|v| v.as_u64()) == Some(profile_id) {
            gdata["vice"] = json!(0);
        }
        if member_count <= 1 {
            let _ = conn.execute(
                "DELETE FROM guild_applications WHERE guild=?1",
                params![gid],
            );
            let _ = conn.execute("DELETE FROM guild_invites WHERE guild=?1", params![gid]);
            let _ = conn.execute("DELETE FROM guild_teams WHERE guild=?1", params![gid]);
            let _ = conn.execute("DELETE FROM guilds WHERE id=?1", params![gid]);
        } else {
            let _ = conn.execute(
                "UPDATE guilds SET data=?1 WHERE id=?2",
                params![gdata.to_string(), gid],
            );
        }
        Ok(())
    })
}

pub fn apply_or_join_guild(db: &DbStore, profile_id: u64, guild_id: i64) -> Result<bool, String> {
    ensure_guild_schema(db)?;
    let now = now_secs();
    db.with_conn_mut(|conn| {
        if load_member_row(conn, profile_id).is_some() {
            return Err("Bạn đã ở trong một Guild rồi.".to_string());
        }
        let (_, gdata) = load_guild_row(conn, guild_id).ok_or_else(|| "Không tìm thấy Guild.".to_string())?;
        let settings = gdata.get("settings").and_then(|v| v.as_i64()).unwrap_or(0);
        if (settings & 2) != 0 {
            return Err("Guild đang đóng tuyển thành viên.".to_string());
        }
        if (settings & 1) != 0 {
            let tid: i64 = conn
                .query_row(
                    "SELECT id FROM guild_teams WHERE guild=?1 ORDER BY id ASC LIMIT 1",
                    params![guild_id],
                    |r| r.get(0),
                )
                .map_err(|_| "Guild chưa có đội nhận thành viên.".to_string())?;
            join_member_tx(conn, guild_id, &gdata, profile_id, tid, now, 0)?;
            Ok(true)
        } else {
            conn.execute(
                "INSERT OR IGNORE INTO guild_applications(guild, profile, inviter) VALUES(?1, ?2, '')",
                params![guild_id, profile_id as i64],
            )
            .map_err(|e| e.to_string())?;
            Ok(false)
        }
    })
}

pub fn donate_to_guild(db: &DbStore, profile_id: u64, amount: i64) -> Result<i64, String> {
    ensure_guild_schema(db)?;
    if amount <= 0 || amount > 100_000_000 {
        return Err("Số tiền cống hiến không hợp lệ.".to_string());
    }
    db.with_conn_mut(|conn| {
        let (gid, tid, mut mdata) = load_member_row(conn, profile_id)
            .ok_or_else(|| "Bạn chưa ở trong Guild.".to_string())?;
        let (_, mut gdata) =
            load_guild_row(conn, gid).ok_or_else(|| "Guild không tồn tại.".to_string())?;
        let new_coin = gdata.get("coin").and_then(|v| v.as_i64()).unwrap_or(0) + amount;
        gdata["coin"] = json!(new_coin);
        let new_merit = mdata.get("merit").and_then(|v| v.as_i64()).unwrap_or(0) + amount / 10;
        let new_all = mdata.get("all_merit").and_then(|v| v.as_i64()).unwrap_or(0) + amount / 10;
        mdata["merit"] = json!(new_merit);
        mdata["all_merit"] = json!(new_all);
        conn.execute(
            "UPDATE guilds SET data=?1 WHERE id=?2",
            params![gdata.to_string(), gid],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE guild_members SET data=?1 WHERE profile=?2 AND team=?3",
            params![mdata.to_string(), profile_id as i64, tid],
        )
        .map_err(|e| e.to_string())?;
        Ok(new_coin)
    })
}

pub fn update_guild_notice(db: &DbStore, profile_id: u64, notice: &str) -> Result<(), String> {
    ensure_guild_schema(db)?;
    db.with_conn_mut(|conn| {
        let (gid, _, _) = load_member_row(conn, profile_id)
            .ok_or_else(|| "Bạn chưa ở trong Guild.".to_string())?;
        let (_, mut gdata) =
            load_guild_row(conn, gid).ok_or_else(|| "Guild không tồn tại.".to_string())?;
        gdata["notice"] = json!(notice.trim());
        conn.execute(
            "UPDATE guilds SET data=?1 WHERE id=?2",
            params![gdata.to_string(), gid],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

// ---- Guild Donation & Card Purchase (`C250`) ----

pub fn handle_guild_purchase_c250(
    db: &DbStore,
    profile_id: u64,
    kind: i32,
    goods_id: u32,
    coin_type: u32,
    price: i32,
    count: i32,
) -> Option<Vec<Vec<u8>>> {
    let item_id = goods_id.checked_sub(400_000_000)? as u64;
    let is_card = kind == 1
        && matches!(
            item_id,
            GUILD_CARD_CREATE | GUILD_CARD_RENAME | GUILD_CARD_RENAME_TEAM
        );
    let is_donation = kind == 8 && item_id == GUILD_DONATION_ITEM && matches!(coin_type, 1 | 2);
    if !is_card && !is_donation {
        return None;
    }
    let _ = ensure_guild_schema(db);
    let mut out = Vec::new();
    let res: Result<(bool, [i64; 6]), String> = (|| {
        if count < 1 || price < 0 {
            return Err("Số lượng hoặc giá mua không hợp lệ.".to_string());
        }
        db.with_conn_mut(|conn| {
            let mut w = crate::py_storage::read_wallet(conn, profile_id).unwrap_or([0; 6]);
            if is_card {
                if coin_type != 2 || count > 9999 {
                    return Err("Thẻ Guild chỉ bán bằng bạc.".to_string());
                }
                let cost = GUILD_CARD_PRICE.saturating_mul(count as i64);
                if w[1] < cost {
                    return Err("Bạn không đủ Bạc để mua Thẻ Guild.".to_string());
                }
                w[1] -= cost;
                crate::py_storage::write_wallet(conn, profile_id, w)?;
                crate::progression::grant_item(conn, profile_id, item_id, count as i64)?;
                return Ok((true, w));
            }
            // Guild/Team donation (`kind == 8`, `item_id == 8000002`)
            let (gid, tid, mut mdata) = load_member_row(conn, profile_id)
                .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
            let (_, mut gdata) =
                load_guild_row(conn, gid).ok_or_else(|| "Guild không tồn tại.".to_string())?;
            let (_, _, mut tdata) =
                load_team_row(conn, tid).ok_or_else(|| "Đội không tồn tại.".to_string())?;
            let mut acc = load_account(conn, profile_id);
            let (expected, key, cap, cur_idx) = if coin_type == 2 {
                (
                    100i64,
                    "silver_donation",
                    DONATION_SILVER_DAILY_POINTS,
                    1usize,
                )
            } else {
                (1i64, "cash_donation", DONATION_CASH_DAILY_POINTS, 0usize)
            };
            let amount = (count as i64).saturating_mul(10);
            let prev_daily = acc.get(key).and_then(|v| v.as_i64()).unwrap_or(0);
            if prev_daily + amount > cap {
                return Err("Vượt giới hạn đóng góp hôm nay.".to_string());
            }
            let cost = expected.saturating_mul(count as i64);
            if w[cur_idx] < cost {
                return Err("Không đủ tiền để cống hiến.".to_string());
            }
            let m_merit = mdata.get("merit").and_then(|v| v.as_i64()).unwrap_or(0);
            let m_all = mdata.get("all_merit").and_then(|v| v.as_i64()).unwrap_or(0);
            let g_coin = gdata.get("coin").and_then(|v| v.as_i64()).unwrap_or(0);
            let t_coin = tdata.get("coin").and_then(|v| v.as_i64()).unwrap_or(0);
            let t_merit = tdata.get("merit").and_then(|v| v.as_i64()).unwrap_or(0);
            let g_add = (count as i64).saturating_mul(3);
            let t_add = (count as i64).saturating_mul(7);
            if m_merit + amount > NATIVE_SIGNED_MAX
                || m_all + amount > NATIVE_SIGNED_MAX
                || g_coin + g_add > NATIVE_SIGNED_MAX
                || t_coin + t_add > NATIVE_SIGNED_MAX
                || t_merit + amount > NATIVE_SIGNED_MAX
            {
                return Err("Vượt giới hạn 2.147.483.647 của giao thức. Chưa trừ tiền.".to_string());
            }
            w[cur_idx] -= cost;
            crate::py_storage::write_wallet(conn, profile_id, w)?;
            acc[key] = json!(prev_daily + amount);
            mdata["merit"] = json!(m_merit + amount);
            mdata["all_merit"] = json!(m_all + amount);
            gdata["coin"] = json!(g_coin + g_add);
            tdata["coin"] = json!(t_coin + t_add);
            tdata["merit"] = json!(t_merit + amount);
            conn.execute(
                "UPDATE guild_members SET data=?1 WHERE profile=?2",
                params![mdata.to_string(), profile_id as i64],
            )
            .map_err(|e| e.to_string())?;
            conn.execute(
                "UPDATE guilds SET data=?1 WHERE id=?2",
                params![gdata.to_string(), gid],
            )
            .map_err(|e| e.to_string())?;
            conn.execute(
                "UPDATE guild_teams SET data=?1 WHERE id=?2",
                params![tdata.to_string(), tid],
            )
            .map_err(|e| e.to_string())?;
            save_account(conn, profile_id, &acc)?;
            Ok((false, w))
        })
    })();
    match res {
        Ok((was_card, w)) => {
            let cur = CurrencyState {
                cash: w[0],
                golden: w[1],
                silver: w[2],
                honor: w[3],
                crystal: w[4],
                present_point: w[5],
            };
            out.push(sixcube::encode_s1039_currency_updated(&cur));
            if was_card {
                let bag2 = db.load_bag_container(profile_id, 2);
                out.push(sixcube::encode_s1100_container_rows(2, &bag2));
            }
            let mut ack = BinWriter::new();
            ack.i32(1).u32(goods_id).u32(0);
            out.push(sixcube::encode_sixcube_frame(1041, &ack.finish()).unwrap());
            out.extend(guild_snapshot_packets(db, profile_id));
        }
        Err(msg) => {
            let tip = crate::account_ops::tip_packet(250, &msg);
            if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                out.push(pkt);
            }
            let mut fail = BinWriter::new();
            fail.i32(1).u32(0).u32(0);
            out.push(sixcube::encode_sixcube_frame(1042, &fail.finish()).unwrap());
        }
    }
    Some(out)
}

// ---- Wire Encoders matching `guild_protocol.py` + `m8_account_protocol.js` ----

fn write_buddy(w: &mut BinWriter, conn: &Connection, profile_id: u64, online: bool) {
    let st = world_state_for(conn, profile_id).unwrap_or_else(|| json!({}));
    let acc = load_account(conn, profile_id);
    let cuuid = st.get("char_uuid").and_then(|v| v.as_str()).unwrap_or("");
    let name = st.get("name").and_then(|v| v.as_str()).unwrap_or("BBer");
    let level = st.get("level").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
    let sex = st.get("sex").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
    let vip = st.get("vip_level").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
    let last_seen = acc.get("last_seen").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let avatar = st.get("avatar").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let decorate = st.get("decorate_id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    w.u32(profile_id as u32)
        .string(cuuid)
        .string(name)
        .string("")
        .u8(level)
        .u8(sex)
        .u8(if online { 1 } else { 0 })
        .u8(0)
        .u8(0)
        .u8(vip)
        .u8(0)
        .u8(0)
        .i16(0) // relation
        .u32(0)
        .u32(last_seen)
        .u32(avatar)
        .u32(decorate)
        .u32(0)
        .u32(0);
}

fn encode_skill_map(opcode: u16, map_val: Option<&serde_json::Map<String, Value>>) -> Vec<u8> {
    let mut pairs: Vec<(u32, u32)> = map_val
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v.as_u64()? as u32)))
                .collect()
        })
        .unwrap_or_default();
    pairs.sort_by_key(|&(k, _)| k);
    let mut w = BinWriter::new();
    w.u16(pairs.len() as u16);
    for (k, v) in pairs {
        w.u32(k).u32(v);
    }
    w.u32(1); // reset = true
    sixcube::encode_sixcube_frame(opcode, &w.finish()).unwrap()
}

fn encode_slots_s1350(acc: &Value) -> Vec<u8> {
    let mut rows: Vec<(u32, u32, u32)> = acc
        .get("slots")
        .and_then(|v| v.as_object())
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| {
                    let slot_id = k.parse::<u32>().ok()?;
                    let arr = v.as_array()?;
                    let gid = arr.first()?.as_u64()? as u32;
                    let lv = arr.get(1)?.as_u64()? as u32;
                    Some((slot_id, gid, lv))
                })
                .collect()
        })
        .unwrap_or_default();
    rows.sort_by_key(|&(s, _, _)| s);
    let flags = acc.get("flags").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let mut w = BinWriter::new();
    w.u16(rows.len() as u16);
    for (s, gid, lv) in rows {
        w.u32(s).u32(gid).u32(lv);
    }
    w.u32(flags);
    sixcube::encode_sixcube_frame(sixcube::S_GUILD_SLOTS, &w.finish()).unwrap()
}

fn encode_limits_s1045(acc: &Value) -> Vec<u8> {
    let joined_today =
        if acc.get("joined_day").and_then(|v| v.as_str()).unwrap_or("") == today_iso() {
            1i32
        } else {
            0i32
        };
    let silver_don = acc
        .get("silver_donation")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let cash_don = acc
        .get("cash_donation")
        .and_then(|v| v.as_i64())
        .unwrap_or(0) as i32;
    let mut w = BinWriter::new();
    w.u16(3)
        .u32(2)
        .i32(joined_today)
        .u32(12)
        .i32(silver_don)
        .u32(220)
        .i32(cash_don);
    sixcube::encode_sixcube_frame(sixcube::S_LIMITS, &w.finish()).unwrap()
}

pub fn guild_snapshot_packets(db: &DbStore, profile_id: u64) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let _ = ensure_guild_schema(db);
    let _ = db.with_conn(|conn| {
        let acc = load_account(conn, profile_id);
        if let Some((gid, tid, _)) = load_member_row(conn, profile_id) {
            if let Some((name, v)) = load_guild_row(conn, gid) {
                let level = v.get("level").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
                let leader_pid = v.get("leader").and_then(|x| x.as_u64()).unwrap_or(0);
                let vice_pid = v.get("vice").and_then(|x| x.as_u64()).unwrap_or(0);
                let leader_uuid = profile_char_uuid(conn, leader_pid);
                let vice_uuid = profile_char_uuid(conn, vice_pid);
                let notice = v.get("notice").and_then(|x| x.as_str()).unwrap_or("");
                let recruit = v.get("recruit").and_then(|x| x.as_str()).unwrap_or("");
                let coin = v.get("coin").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                let created = v.get("created").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let settings = v.get("settings").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                let min_level = v.get("min_level").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
                let min_ladder = v.get("min_ladder").and_then(|x| x.as_u64()).unwrap_or(0) as u32;

                // Load teams & members
                let mut teams: Vec<(i64, String, Value)> = Vec::new();
                if let Ok(mut stmt) = conn.prepare("SELECT id, name, data FROM guild_teams WHERE guild=?1 ORDER BY id ASC") {
                    if let Ok(rows) = stmt.query_map(params![gid], |r| {
                        let ds: String = r.get(2)?;
                        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, serde_json::from_str(&ds).unwrap_or_else(|_| json!({}))))
                    }) {
                        for row in rows.flatten() {
                            teams.push(row);
                        }
                    }
                }
                let mut members: Vec<(i64, i64, Value)> = Vec::new();
                if let Ok(mut stmt) = conn.prepare("SELECT profile, team, data FROM guild_members WHERE guild=?1 ORDER BY profile ASC") {
                    if let Ok(rows) = stmt.query_map(params![gid], |r| {
                        let ds: String = r.get(2)?;
                        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, serde_json::from_str(&ds).unwrap_or_else(|_| json!({}))))
                    }) {
                        for row in rows.flatten() {
                            if world_state_for(conn, row.0 as u64).is_some() {
                                members.push(row);
                            }
                        }
                    }
                }

                // 1. S1508 guildBuddies
                let mut wb = BinWriter::new();
                wb.u16(members.len() as u16);
                for (mpid, _, _) in &members {
                    write_buddy(&mut wb, conn, *mpid as u64, *mpid as u64 == profile_id);
                }
                out.push(sixcube::encode_sixcube_frame(S_GUILD_BUDDIES, &wb.finish()).unwrap());

                // 2. S1800 guildInfo
                let mut w = BinWriter::new();
                w.u32(gid as u32)
                    .string(&name)
                    .u32(level)
                    .string(&leader_uuid)
                    .string(&vice_uuid)
                    .string(notice)
                    .u32(members.len() as u32)
                    .i32(coin)
                    .u32(created)
                    .i32(settings)
                    .u32(min_level)
                    .u32(min_ladder)
                    .string(recruit)
                    .u32(0)
                    .u32(0)
                    .u16(teams.len() as u16);
                for (team_id, tname, tv) in &teams {
                    let tleader_pid = tv.get("leader").and_then(|x| x.as_u64()).unwrap_or(0);
                    let tleader_uuid = profile_char_uuid(conn, tleader_pid);
                    let tcreated = tv.get("created").and_then(|x| x.as_u64()).unwrap_or(created as u64) as u32;
                    let tlevel = tv.get("level").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
                    let tcoin = tv.get("coin").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                    let tglory = tv.get("glory").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                    let tmerit = tv.get("merit").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                    w.u32(*team_id as u32)
                        .u32(gid as u32)
                        .string(tname)
                        .string(&tleader_uuid)
                        .u32(0)
                        .u32(0)
                        .u32(tcreated)
                        .u32(tlevel)
                        .i32(tcoin)
                        .i32(tglory)
                        .i32(tmerit)
                        .u32(0)
                        .i32(0);
                }
                w.u32(tid as u32);
                out.push(sixcube::encode_sixcube_frame(S_GUILD_INFO, &w.finish()).unwrap());

                // 3. One S1831 guildMembers per team
                for (team_id, _, _) in &teams {
                    let team_rows: Vec<_> = members.iter().filter(|(_, mt, _)| *mt == *team_id).collect();
                    let mut wm = BinWriter::new();
                    wm.u32(0)
                        .u32(gid as u32)
                        .u32(*team_id as u32)
                        .u16(team_rows.len() as u16);
                    for (mpid, mteam, mv) in team_rows {
                        let cuuid = profile_char_uuid(conn, *mpid as u64);
                        let joined = mv.get("joined").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let transferred = mv.get("transferred").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let merit = mv.get("merit").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                        let all_merit = mv.get("all_merit").and_then(|x| x.as_i64()).unwrap_or(merit as i64) as i32;
                        wm.u32(*mteam as u32)
                            .string(&cuuid)
                            .u32(*mpid as u32)
                            .u32(joined)
                            .u32(transferred)
                            .i32(merit)
                            .i32(all_merit)
                            .u32(0)
                            .u32(0);
                    }
                    out.push(sixcube::encode_sixcube_frame(S_GUILD_MEMBERS, &wm.finish()).unwrap());
                }

                // 4. S1832 guildResearch
                let research_map = v.get("research").and_then(|x| x.as_object());
                out.push(encode_skill_map(S_GUILD_RESEARCH, research_map));

                // 5. S1816 guildApplications (leader / vice)
                if is_officer(&v, profile_id, false) {
                    let mut apps: Vec<(i64, String)> = Vec::new();
                    if let Ok(mut stmt) = conn.prepare(
                        "SELECT profile, inviter FROM guild_applications WHERE guild=?1 ORDER BY profile ASC",
                    ) {
                        if let Ok(rows) = stmt.query_map(params![gid], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) {
                            for row in rows.flatten() {
                                if world_state_for(conn, row.0 as u64).is_some() {
                                    apps.push(row);
                                }
                            }
                        }
                    }
                    let refs: Vec<_> = apps.iter().filter(|(_, inv)| !inv.is_empty()).collect();
                    let mut wa = BinWriter::new();
                    wa.u16(apps.len() as u16);
                    for (apid, _) in &apps {
                        write_buddy(&mut wa, conn, *apid as u64, false);
                    }
                    wa.u16(refs.len() as u16);
                    for (apid, inv) in refs {
                        wa.u32(*apid as u32).string(inv);
                    }
                    out.push(sixcube::encode_sixcube_frame(S_GUILD_APPLICATIONS, &wa.finish()).unwrap());
                }
                // Filter stale/unresearched slots from previous guilds against current guild research
                let mut filtered_acc = acc.clone();
                if let Some(slots_obj) = filtered_acc.get_mut("slots").and_then(|x| x.as_object_mut()) {
                    let learned_obj = acc.get("learned").and_then(|x| x.as_object());
                    slots_obj.retain(|_, sv| {
                        let Some(arr) = sv.as_array() else { return false; };
                        let Some(sg) = arr.first().and_then(|x| x.as_u64()) else { return false; };
                        let key = sg.to_string();
                        let l_lv = learned_obj.and_then(|m| m.get(&key)).and_then(|x| x.as_u64()).unwrap_or(0);
                        let r_lv = research_map.and_then(|m| m.get(&key)).and_then(|x| x.as_u64()).unwrap_or(0);
                        l_lv > 0 && r_lv > 0
                    });
                }
                out.push(encode_skill_map(sixcube::S_GUILD_SKILLS, acc.get("learned").and_then(|x| x.as_object())));
                out.push(encode_slots_s1350(&filtered_acc));
                out.push(encode_limits_s1045(&acc));
                return Ok(());
            }
        }
        // Not currently in any guild: send empty learned skills and equipped slots (exact 3-packet C_SYNC shape).
        let mut empty_acc = acc.clone();
        empty_acc["learned"] = json!({});
        empty_acc["slots"] = json!({});
        out.push(encode_skill_map(sixcube::S_GUILD_SKILLS, None));
        out.push(encode_slots_s1350(&empty_acc));
        out.push(encode_limits_s1045(&acc));
        Ok(())
    });
    out
}

// ---- Full 25-Opcode Dispatcher (`guilds.py::mutate`) ----

pub fn handle_guild_packet(
    db: &DbStore,
    profile_id: u64,
    msg_id: u16,
    payload: &[u8],
) -> Vec<Vec<u8>> {
    let _ = ensure_guild_schema(db);
    let mut r = BinReader::new(payload);
    let mut pre: Vec<Vec<u8>> = Vec::new();
    let now = now_secs();
    let mut notify_gid: Option<i64> = db
        .with_conn(|c| Ok(load_member_row(c, profile_id).map(|(g, _, _)| g)))
        .ok()
        .flatten();
    let mut extra_notify_pids: Vec<u64> = Vec::new();
    let mut extra_peer_frames: Vec<(u64, Vec<u8>)> = Vec::new();

    let res: Result<(), String> = match msg_id {
        C_GUILD_CREATE_NATIVE => {
            if let (Ok(gname), Ok(tname)) = (r.string(), r.string()) {
                create_guild_with_card(db, profile_id, &gname, &tname).map(|_| {
                    let bag2 = db.load_bag_container(profile_id, 2);
                    pre.push(sixcube::encode_s1100_container_rows(2, &bag2));
                })
            } else {
                Err("Yêu cầu tạo Guild không hợp lệ.".to_string())
            }
        }
        C_GUILD_CREATE_TEAM => {
            if let Ok(tname) = r.string() {
                let clean = match team_name_checked(&tname) {
                    Ok(v) => v,
                    Err(e) => return tip_only(msg_id, &e),
                };
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id).ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, mut gdata) = load_guild_row(conn, gid).ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    if !is_officer(&gdata, profile_id, false) {
                        return Err("Bạn không có quyền thực hiện thao tác này.".to_string());
                    }
                    let lv = gdata.get("level").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                    let (max_teams, _, _) = guild_level_meta(conn, lv);
                    let cur_teams: i64 = conn.query_row("SELECT COUNT(*) FROM guild_teams WHERE guild=?1", params![gid], |r| r.get(0)).unwrap_or(0);
                    if cur_teams as u32 >= max_teams {
                        return Err("Guild đã đủ số đội theo cấp hiện tại.".to_string());
                    }
                    let coin = gdata.get("coin").and_then(|v| v.as_i64()).unwrap_or(0);
                    if coin < 10_000 {
                        return Err("Quỹ Guild cần ít nhất 10.000 để tạo đội.".to_string());
                    }
                    let tdata = json!({ "leader": 0, "created": now, "level": 1, "coin": 1000, "glory": 0, "merit": 0 });
                    conn.execute("INSERT INTO guild_teams(guild, name, data) VALUES(?1, ?2, ?3)", params![gid, clean, tdata.to_string()])
                        .map_err(|_| "Tên đội đã có người sử dụng.".to_string())?;
                    gdata["coin"] = json!(coin - 1000);
                    conn.execute("UPDATE guilds SET data=?1 WHERE id=?2", params![gdata.to_string(), gid]).map_err(|e| e.to_string())?;
                    Ok(())
                })
            } else {
                Err("Yêu cầu tạo đội không hợp lệ.".to_string())
            }
        }
        C_GUILD_RENAME => {
            if let Ok(raw_name) = r.string() {
                let clean = match name_checked(&raw_name) {
                    Ok(v) => v,
                    Err(e) => return tip_only(msg_id, &e),
                };
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    if !is_officer(&gdata, profile_id, true) {
                        return Err("Chỉ chủ hội mới được đổi tên Guild.".to_string());
                    }
                    if !crate::progression::consume_item(conn, profile_id, GUILD_CARD_RENAME, 1)? {
                        return Err("Bạn chưa có thẻ đổi tên Guild (2600006).".to_string());
                    }
                    conn.execute("UPDATE guilds SET name=?1 WHERE id=?2", params![clean, gid])
                        .map_err(|_| "Tên Guild đã có người sử dụng.".to_string())?;
                    Ok(())
                })
                .map(|_| {
                    let bag2 = db.load_bag_container(profile_id, 2);
                    pre.push(sixcube::encode_s1100_container_rows(2, &bag2));
                })
            } else {
                Err("Yêu cầu đổi tên Guild không hợp lệ.".to_string())
            }
        }
        C_GUILD_RENAME_TEAM => {
            if let (Ok(raw_name), Ok(tid)) = (r.string(), r.u32()) {
                let clean = match team_name_checked(&raw_name) {
                    Ok(v) => v,
                    Err(e) => return tip_only(msg_id, &e),
                };
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (tgid, _, tdata) = load_team_row(conn, tid as i64)
                        .ok_or_else(|| "Đội không tồn tại.".to_string())?;
                    if tgid != gid
                        || tdata.get("leader").and_then(|v| v.as_u64()) != Some(profile_id)
                    {
                        return Err("Chỉ đội trưởng được đổi tên đội của mình.".to_string());
                    }
                    if !crate::progression::consume_item(
                        conn,
                        profile_id,
                        GUILD_CARD_RENAME_TEAM,
                        1,
                    )? {
                        return Err("Bạn chưa có thẻ đổi tên đội (2600003).".to_string());
                    }
                    conn.execute(
                        "UPDATE guild_teams SET name=?1 WHERE id=?2",
                        params![clean, tid as i64],
                    )
                    .map_err(|_| "Tên đội đã có người sử dụng.".to_string())?;
                    Ok(())
                })
                .map(|_| {
                    let bag2 = db.load_bag_container(profile_id, 2);
                    pre.push(sixcube::encode_s1100_container_rows(2, &bag2));
                })
            } else {
                Err("Yêu cầu đổi tên đội không hợp lệ.".to_string())
            }
        }
        C_GUILD_JOIN => {
            if let (Ok(gid), Ok(tid)) = (r.u32(), r.u32()) {
                notify_gid = Some(gid as i64);
                db.with_conn_mut(|conn| {
                    let (_, gdata) = load_guild_row(conn, gid as i64)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    let has_invite = conn
                        .query_row(
                            "SELECT 1 FROM guild_invites WHERE profile=?1 AND guild=?2 AND team=?3",
                            params![profile_id as i64, gid as i64, tid as i64],
                            |r| r.get::<_, i64>(0),
                        )
                        .optional()
                        .ok()
                        .flatten()
                        .is_some();
                    let settings = gdata.get("settings").and_then(|v| v.as_i64()).unwrap_or(0);
                    if !has_invite && (settings & 1) == 0 {
                        return Err("Guild cần duyệt đơn hoặc lời mời hợp lệ.".to_string());
                    }
                    if (settings & 2) != 0 && !has_invite {
                        return Err("Guild đang đóng tuyển thành viên.".to_string());
                    }
                    join_member_tx(conn, gid as i64, &gdata, profile_id, tid as i64, now, 0)
                })
            } else {
                Err("Yêu cầu gia nhập Guild không hợp lệ.".to_string())
            }
        }
        C_GUILD_APPLY_NATIVE => {
            if let Ok(gid) = r.u32() {
                notify_gid = Some(gid as i64);
                let inviter = r.string().unwrap_or_default();
                let _fast = r.u8().unwrap_or(0);
                db.with_conn_mut(|conn| {
                    if load_member_row(conn, profile_id).is_some() {
                        return Err("Bạn đã có Guild.".to_string());
                    }
                    let (_, gdata) = load_guild_row(conn, gid as i64).ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    let settings = gdata.get("settings").and_then(|v| v.as_i64()).unwrap_or(0);
                    if (settings & 2) != 0 {
                        return Err("Guild đang đóng tuyển thành viên.".to_string());
                    }
                    if (settings & 1) != 0 {
                        let tid: i64 = conn
                            .query_row(
                                "SELECT t.id FROM guild_teams t LEFT JOIN guild_members m ON m.team=t.id \
                                 WHERE t.guild=?1 GROUP BY t.id ORDER BY COUNT(m.profile) ASC, t.id ASC LIMIT 1",
                                params![gid as i64],
                                |r| r.get(0),
                            )
                            .map_err(|_| "Guild chưa có đội nhận thành viên.".to_string())?;
                        join_member_tx(conn, gid as i64, &gdata, profile_id, tid, now, 0)?;
                    } else {
                        conn.execute(
                            "INSERT OR IGNORE INTO guild_applications(guild, profile, inviter) VALUES(?1, ?2, ?3)",
                            params![gid as i64, profile_id as i64, inviter.chars().take(100).collect::<String>()],
                        )
                        .map_err(|e| e.to_string())?;
                        let tip = crate::account_ops::tip_packet(656, "Đã gửi đơn xin vào Guild.");
                        if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                            pre.push(pkt);
                        }
                    }
                    Ok(())
                })
            } else {
                Err("Yêu cầu xin vào Guild không hợp lệ.".to_string())
            }
        }
        C_GUILD_LEAVE => {
            let cuuid = db
                .with_conn(|c| Ok(profile_char_uuid(c, profile_id)))
                .unwrap_or_default();
            leave_guild(db, profile_id).map(|_| {
                let mut w = BinWriter::new();
                w.string(&cuuid);
                pre.push(sixcube::encode_sixcube_frame(S_GUILD_LEFT, &w.finish()).unwrap());
            })
        }
        C_GUILD_KICK => {
            if let (Ok(target_text), Ok(tid)) = (r.string(), r.u32()) {
                db.with_conn_mut(|conn| {
                    let (gid, my_tid, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, mut gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    let target_pid = find_character(conn, &target_text)?;
                    let (tgid, ttid, _) = load_member_row(conn, target_pid)
                        .ok_or_else(|| "Thành viên không thuộc Guild này.".to_string())?;
                    if tgid != gid || ttid != tid as i64 || target_pid == profile_id {
                        return Err("Không thể đuổi thành viên này.".to_string());
                    }
                    let leader = gdata.get("leader").and_then(|v| v.as_u64()).unwrap_or(0);
                    let vice = gdata.get("vice").and_then(|v| v.as_u64()).unwrap_or(0);
                    let own_team_leader = load_team_row(conn, my_tid)
                        .and_then(|(_, _, td)| td.get("leader").and_then(|v| v.as_u64()))
                        .unwrap_or(0);
                    let allowed = profile_id == leader
                        || (profile_id == vice && target_pid != leader)
                        || (own_team_leader == profile_id
                            && my_tid == ttid
                            && target_pid != leader
                            && target_pid != vice);
                    if !allowed {
                        return Err("Bạn không có quyền đuổi thành viên này.".to_string());
                    }
                    let tcuuid = profile_char_uuid(conn, target_pid);
                    conn.execute(
                        "DELETE FROM guild_members WHERE profile=?1",
                        params![target_pid as i64],
                    )
                    .map_err(|e| e.to_string())?;
                    clear_member_guild_skills(conn, target_pid);
                    if vice == target_pid {
                        gdata["vice"] = json!(0);
                        let _ = conn.execute(
                            "UPDATE guilds SET data=?1 WHERE id=?2",
                            params![gdata.to_string(), gid],
                        );
                    }
                    let mut w = BinWriter::new();
                    w.string(&tcuuid);
                    let kicked_pkt =
                        sixcube::encode_sixcube_frame(S_GUILD_KICKED, &w.finish()).unwrap();
                    pre.push(kicked_pkt.clone());
                    extra_notify_pids.push(target_pid);
                    extra_peer_frames.push((target_pid, kicked_pkt));
                    Ok(())
                })
            } else {
                Err("Yêu cầu đuổi thành viên không hợp lệ.".to_string())
            }
        }
        C_GUILD_APPOINT => {
            if let (Ok(target_text), Ok(post), Ok(tid)) = (r.string(), r.i32(), r.u32()) {
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, mut gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    let target_pid = find_character(conn, &target_text)?;
                    let (tgid, ttid, _) = load_member_row(conn, target_pid)
                        .ok_or_else(|| "Thành viên không thuộc Guild này.".to_string())?;
                    if tgid != gid || ttid != tid as i64 {
                        return Err("Thành viên không thuộc đội này.".to_string());
                    }
                    let (_, _, mut tdata) = load_team_row(conn, tid as i64)
                        .ok_or_else(|| "Đội không tồn tại.".to_string())?;
                    let leader = gdata.get("leader").and_then(|v| v.as_u64()).unwrap_or(0);
                    let vice = gdata.get("vice").and_then(|v| v.as_u64()).unwrap_or(0);
                    let tleader = tdata.get("leader").and_then(|v| v.as_u64()).unwrap_or(0);
                    if post == 9 || post == 10 || target_pid == leader || target_pid == vice {
                        if profile_id != leader {
                            return Err("Chỉ chủ hội mới có quyền này.".to_string());
                        }
                    } else if profile_id != leader && profile_id != vice && profile_id != tleader {
                        return Err("Bạn không có quyền thay chức vụ này.".to_string());
                    }
                    match post {
                        10 => {
                            if target_pid == profile_id {
                                return Err("Nhân vật đã là chủ hội.".to_string());
                            }
                            gdata["leader"] = json!(target_pid);
                            if vice == target_pid {
                                gdata["vice"] = json!(0);
                            }
                        }
                        9 => {
                            if target_pid == leader {
                                return Err("Không thể đặt chủ hội làm phó hội.".to_string());
                            }
                            gdata["vice"] = json!(target_pid);
                        }
                        5 => {
                            tdata["leader"] = json!(target_pid);
                        }
                        0 if target_pid != leader => {
                            if vice == target_pid {
                                gdata["vice"] = json!(0);
                            }
                            if tleader == target_pid {
                                tdata["leader"] = json!(0);
                            }
                        }
                        _ => return Err("Chức vụ không hợp lệ.".to_string()),
                    }
                    conn.execute(
                        "UPDATE guilds SET data=?1 WHERE id=?2",
                        params![gdata.to_string(), gid],
                    )
                    .map_err(|e| e.to_string())?;
                    conn.execute(
                        "UPDATE guild_teams SET data=?1 WHERE id=?2",
                        params![tdata.to_string(), tid as i64],
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(())
                })
            } else {
                Err("Yêu cầu bổ nhiệm không hợp lệ.".to_string())
            }
        }
        C_GUILD_SETTINGS => {
            if let (Ok(kind), Ok(val)) = (r.i32(), r.i32()) {
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, mut gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    if !is_officer(&gdata, profile_id, false) {
                        return Err("Bạn không có quyền thực hiện thao tác này.".to_string());
                    }
                    match kind {
                        1 if (0..=7).contains(&val) => gdata["settings"] = json!(val),
                        2 if (1..=100).contains(&val) => gdata["min_level"] = json!(val),
                        3 if (0..=100_000).contains(&val) => gdata["min_ladder"] = json!(val),
                        _ => return Err("Thiết lập tuyển thành viên không hợp lệ.".to_string()),
                    }
                    conn.execute(
                        "UPDATE guilds SET data=?1 WHERE id=?2",
                        params![gdata.to_string(), gid],
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(())
                })
            } else {
                Err("Thiết lập Guild không hợp lệ.".to_string())
            }
        }
        C_GUILD_APPROVE_NATIVE => {
            if let (Ok(name), Ok(tid)) = (r.string(), r.u32()) {
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    if !is_officer(&gdata, profile_id, false) {
                        return Err("Bạn không có quyền duyệt đơn.".to_string());
                    }
                    let target_pid = find_character(conn, &name)?;
                    let exists = conn
                        .query_row(
                            "SELECT 1 FROM guild_applications WHERE guild=?1 AND profile=?2",
                            params![gid, target_pid as i64],
                            |r| r.get::<_, i64>(0),
                        )
                        .optional()
                        .ok()
                        .flatten()
                        .is_some();
                    if !exists {
                        return Err("Đơn xin vào Guild không còn tồn tại.".to_string());
                    }
                    join_member_tx(conn, gid, &gdata, target_pid, tid as i64, now, 0)?;
                    extra_notify_pids.push(target_pid);
                    let tip = crate::account_ops::tip_packet(
                        S_GUILD_INFO as u32,
                        "Bạn đã được duyệt vào Guild!",
                    );
                    if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                        extra_peer_frames.push((target_pid, pkt));
                    }
                    Ok(())
                })
            } else {
                Err("Yêu cầu duyệt đơn không hợp lệ.".to_string())
            }
        }
        C_GUILD_REJECT => {
            let name = r.string().unwrap_or_default();
            db.with_conn_mut(|conn| {
                let (gid, _, _) = load_member_row(conn, profile_id)
                    .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                let (_, gdata) =
                    load_guild_row(conn, gid).ok_or_else(|| "Guild không tồn tại.".to_string())?;
                if !is_officer(&gdata, profile_id, false) {
                    return Err("Bạn không có quyền từ chối đơn.".to_string());
                }
                if name.is_empty() {
                    conn.execute(
                        "DELETE FROM guild_applications WHERE guild=?1",
                        params![gid],
                    )
                    .map_err(|e| e.to_string())?;
                } else {
                    let target_pid = find_character(conn, &name)?;
                    conn.execute(
                        "DELETE FROM guild_applications WHERE guild=?1 AND profile=?2",
                        params![gid, target_pid as i64],
                    )
                    .map_err(|e| e.to_string())?;
                }
                Ok(())
            })
        }
        C_GUILD_UPGRADE => db.with_conn_mut(|conn| {
            let (gid, _, _) = load_member_row(conn, profile_id)
                .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
            let (_, mut gdata) =
                load_guild_row(conn, gid).ok_or_else(|| "Guild không tồn tại.".to_string())?;
            if !is_officer(&gdata, profile_id, false) {
                return Err("Bạn không có quyền nâng cấp Guild.".to_string());
            }
            let lv = gdata.get("level").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
            let (_, cost, has_next) = guild_level_meta(conn, lv);
            if cost <= 0 || !has_next {
                return Err("Guild đã đạt cấp tối đa.".to_string());
            }
            let coin = gdata.get("coin").and_then(|v| v.as_i64()).unwrap_or(0);
            if coin < cost {
                return Err("Quỹ Guild chưa đủ để nâng cấp.".to_string());
            }
            gdata["coin"] = json!(coin - cost);
            gdata["level"] = json!(lv + 1);
            conn.execute(
                "UPDATE guilds SET data=?1 WHERE id=?2",
                params![gdata.to_string(), gid],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        }),
        C_GUILD_CHANNEL | C_GUILD_NOTICE_NATIVE | C_GUILD_RECRUIT => {
            if let Ok(text) = r.string() {
                if text.as_bytes().len() > 1000 {
                    return tip_only(msg_id, "Nội dung quá dài.");
                }
                let field = match msg_id {
                    C_GUILD_CHANNEL => "channel",
                    C_GUILD_NOTICE_NATIVE => "notice",
                    _ => "recruit",
                };
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, mut gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    if !is_officer(&gdata, profile_id, false) {
                        return Err("Bạn không có quyền chỉnh sửa thông báo Guild.".to_string());
                    }
                    gdata[field] = json!(text);
                    conn.execute(
                        "UPDATE guilds SET data=?1 WHERE id=?2",
                        params![gdata.to_string(), gid],
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(())
                })
            } else {
                Err("Nội dung không hợp lệ.".to_string())
            }
        }
        C_GUILD_DISSOLVE_TEAM => {
            if let Ok(tid) = r.u32() {
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    if !is_officer(&gdata, profile_id, false) {
                        return Err("Bạn không có quyền giải tán đội.".to_string());
                    }
                    let (tgid, _, _) = load_team_row(conn, tid as i64)
                        .ok_or_else(|| "Đội không thuộc Guild.".to_string())?;
                    if tgid != gid {
                        return Err("Đội không thuộc Guild.".to_string());
                    }
                    let mcnt: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM guild_members WHERE team=?1",
                            params![tid as i64],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    if mcnt > 0 {
                        return Err("Hãy chuyển hết thành viên trước khi giải tán đội.".to_string());
                    }
                    let tcnt: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM guild_teams WHERE guild=?1",
                            params![gid],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    if tcnt <= 1 {
                        return Err("Guild phải giữ ít nhất một đội.".to_string());
                    }
                    conn.execute("DELETE FROM guild_teams WHERE id=?1", params![tid as i64])
                        .map_err(|e| e.to_string())?;
                    Ok(())
                })
            } else {
                Err("Yêu cầu giải tán đội không hợp lệ.".to_string())
            }
        }
        C_GUILD_MOVE => {
            if let (Ok(origin), Ok(first_name), Ok(dest_id), Ok(second_name)) =
                (r.u32(), r.string(), r.u32(), r.string())
            {
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    let first_pid = find_character(conn, &first_name)?;
                    let (fgid, ftid, mut fdata) = load_member_row(conn, first_pid)
                        .ok_or_else(|| "Thành viên không thuộc Guild.".to_string())?;
                    if fgid != gid || ftid != origin as i64 {
                        return Err("Thành viên không thuộc đội nguồn.".to_string());
                    }
                    if profile_id != first_pid || !second_name.is_empty() {
                        if !is_officer(&gdata, profile_id, false) {
                            return Err("Bạn không có quyền chuyển đội thành viên này.".to_string());
                        }
                    }
                    let (dgid, _, _) = load_team_row(conn, dest_id as i64)
                        .ok_or_else(|| "Đội đích không tồn tại.".to_string())?;
                    if dgid != gid || dest_id as i64 == ftid {
                        return Err("Đội đích không hợp lệ.".to_string());
                    }
                    if second_name.is_empty() {
                        let guild_lv =
                            gdata.get("level").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                        let max_members = guild_team_member_limit(guild_lv);
                        let dest_cnt: i64 = conn
                            .query_row(
                                "SELECT COUNT(*) FROM guild_members WHERE team=?1",
                                params![dest_id as i64],
                                |r| r.get(0),
                            )
                            .unwrap_or(0);
                        if dest_cnt >= max_members {
                            return Err(format!("Đội đã đủ {} thành viên.", max_members));
                        }
                    }
                    let fmerit = fdata.get("merit").and_then(|v| v.as_i64()).unwrap_or(0);
                    fdata["merit"] = json!(fmerit - fmerit / 2);
                    fdata["transferred"] = json!(now);
                    conn.execute(
                        "UPDATE guild_members SET team=?1, data=?2 WHERE profile=?3",
                        params![dest_id as i64, fdata.to_string(), first_pid as i64],
                    )
                    .map_err(|e| e.to_string())?;
                    if !second_name.is_empty() {
                        let other_pid = find_character(conn, &second_name)?;
                        if let Some((ogid, otid, mut odata)) = load_member_row(conn, other_pid) {
                            if ogid == gid && otid == dest_id as i64 {
                                let omerit =
                                    odata.get("merit").and_then(|v| v.as_i64()).unwrap_or(0);
                                odata["merit"] = json!(omerit - omerit / 2);
                                odata["transferred"] = json!(now);
                                conn.execute(
                                    "UPDATE guild_members SET team=?1, data=?2 WHERE profile=?3",
                                    params![ftid, odata.to_string(), other_pid as i64],
                                )
                                .map_err(|e| e.to_string())?;
                            }
                        }
                    }
                    Ok(())
                })
            } else {
                Err("Yêu cầu chuyển đội không hợp lệ.".to_string())
            }
        }
        C_GUILD_INVITE | C_GUILD_INVITE_TEAM => {
            let parsed = if msg_id == C_GUILD_INVITE_TEAM {
                r.u32().and_then(|tid| r.string().map(|name| (name, tid)))
            } else {
                r.string().and_then(|name| r.u32().map(|tid| (name, tid)))
            };
            if let Ok((name, tid)) = parsed {
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id).ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, gdata) = load_guild_row(conn, gid).ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    let (tgid, _, tdata) = load_team_row(conn, tid as i64).ok_or_else(|| "Đội không thuộc Guild.".to_string())?;
                    if tgid != gid {
                        return Err("Đội không thuộc Guild.".to_string());
                    }
                    let tleader = tdata.get("leader").and_then(|v| v.as_u64()).unwrap_or(0);
                    let settings = gdata.get("settings").and_then(|v| v.as_i64()).unwrap_or(0);
                    if !is_officer(&gdata, profile_id, false) && profile_id != tleader && (settings & 4) == 0 {
                        return Err("Guild chưa cho thành viên thường mời người.".to_string());
                    }
                    let target_pid = find_character(conn, &name)?;
                    if target_pid == profile_id {
                        return Err("Không thể tự mời bản thân.".to_string());
                    }
                    conn.execute(
                        "INSERT INTO guild_invites(profile, guild, team, starter, expires) VALUES(?1, ?2, ?3, ?4, 0) \
                         ON CONFLICT(profile, guild, team) DO UPDATE SET starter=excluded.starter",
                        params![target_pid as i64, gid, tid as i64, profile_id as i64],
                    )
                    .map_err(|e| e.to_string())?;
                    extra_notify_pids.push(target_pid);
                    let tip = crate::account_ops::tip_packet(C_GUILD_INVITE as u32, "Bạn vừa nhận được lời mời vào Guild!");
                    if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                        extra_peer_frames.push((target_pid, pkt));
                    }
                    Ok(())
                })
            } else {
                Err("Yêu cầu mời không hợp lệ.".to_string())
            }
        }
        C_GUILD_ACCEPT_TEAM => {
            if let (Ok(tid), Ok(_cuuid)) = (r.u32(), r.string()) {
                db.with_conn_mut(|conn| {
                    let (gid, _, mut mdata) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let has_inv = conn
                        .query_row(
                            "SELECT 1 FROM guild_invites WHERE profile=?1 AND guild=?2 AND team=?3",
                            params![profile_id as i64, gid, tid as i64],
                            |r| r.get::<_, i64>(0),
                        )
                        .optional()
                        .ok()
                        .flatten()
                        .is_some();
                    if !has_inv {
                        return Err("Không có lời mời chuyển đội này.".to_string());
                    }
                    let (_, gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    let guild_lv =
                        gdata.get("level").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                    let max_members = guild_team_member_limit(guild_lv);
                    let dest_cnt: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM guild_members WHERE team=?1",
                            params![tid as i64],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    if dest_cnt >= max_members {
                        return Err(format!("Đội đã đủ {} thành viên.", max_members));
                    }
                    let merit = mdata.get("merit").and_then(|v| v.as_i64()).unwrap_or(0);
                    mdata["merit"] = json!(merit - merit / 2);
                    mdata["transferred"] = json!(now);
                    conn.execute(
                        "UPDATE guild_members SET team=?1, data=?2 WHERE profile=?3",
                        params![tid as i64, mdata.to_string(), profile_id as i64],
                    )
                    .map_err(|e| e.to_string())?;
                    let _ = conn.execute(
                        "DELETE FROM guild_invites WHERE profile=?1",
                        params![profile_id as i64],
                    );
                    Ok(())
                })
            } else {
                Err("Yêu cầu chấp nhận chuyển đội không hợp lệ.".to_string())
            }
        }
        C_GUILD_RESEARCH => {
            if let Ok(group) = r.u32() {
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, mut gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    if !is_officer(&gdata, profile_id, false) {
                        return Err("Bạn không có quyền nghiên cứu kỹ năng Guild.".to_string());
                    }
                    let g_lv = gdata.get("level").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                    let cur_lv = gdata
                        .get("research")
                        .and_then(|m| m.get(&group.to_string()))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let next_lv = cur_lv + 1;
                    let (need_glv, fee, _, _, _) = guild_skill_row(conn, group, next_lv)
                        .ok_or_else(|| {
                            "Guild chưa đủ cấp hoặc kỹ năng đã đạt cấp tối đa.".to_string()
                        })?;
                    if g_lv < need_glv {
                        return Err("Guild chưa đủ cấp để nghiên cứu kỹ năng này.".to_string());
                    }
                    let coin = gdata.get("coin").and_then(|v| v.as_i64()).unwrap_or(0);
                    if coin < fee {
                        return Err("Quỹ Guild không đủ để nghiên cứu.".to_string());
                    }
                    gdata["coin"] = json!(coin - fee);
                    if gdata.get("research").and_then(|v| v.as_object()).is_none() {
                        gdata["research"] = json!({});
                    }
                    gdata["research"][group.to_string()] = json!(next_lv);
                    conn.execute(
                        "UPDATE guilds SET data=?1 WHERE id=?2",
                        params![gdata.to_string(), gid],
                    )
                    .map_err(|e| e.to_string())?;
                    Ok(())
                })
            } else {
                Err("Yêu cầu nghiên cứu không hợp lệ.".to_string())
            }
        }
        C_GUILD_LEARN => {
            if let Ok(group) = r.u32() {
                db.with_conn_mut(|conn| {
                    let (gid, _, mut mdata) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    let mut acc = load_account(conn, profile_id);
                    let cur_lv = acc
                        .get("learned")
                        .and_then(|m| m.get(&group.to_string()))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let next_lv = cur_lv + 1;
                    let researched = gdata
                        .get("research")
                        .and_then(|m| m.get(&group.to_string()))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let (_, _, _char_lv_min, need_merit, _) = guild_skill_row(conn, group, next_lv)
                        .ok_or_else(|| "Kỹ năng đã đạt cấp tối đa.".to_string())?;
                    if next_lv > researched {
                        return Err("Guild chưa nghiên cứu cấp kỹ năng này.".to_string());
                    }
                    let merit = mdata.get("merit").and_then(|v| v.as_i64()).unwrap_or(0);
                    if merit < need_merit {
                        return Err("Không đủ cống hiến học kỹ năng.".to_string());
                    }
                    mdata["merit"] = json!(merit - need_merit);
                    acc["learned"][group.to_string()] = json!(next_lv);
                    conn.execute(
                        "UPDATE guild_members SET data=?1 WHERE profile=?2",
                        params![mdata.to_string(), profile_id as i64],
                    )
                    .map_err(|e| e.to_string())?;
                    save_account(conn, profile_id, &acc)?;
                    Ok(())
                })
            } else {
                Err("Yêu cầu học kỹ năng không hợp lệ.".to_string())
            }
        }
        C_GUILD_UNLOCK_SLOT => {
            if let Ok(slot_id) = r.u32() {
                db.with_conn_mut(|conn| {
                    let (_, _, mut mdata) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let mut acc = load_account(conn, profile_id);
                    let idx = GUILD_SLOTS
                        .iter()
                        .position(|&s| s == slot_id)
                        .ok_or_else(|| "Ô kỹ năng không hợp lệ.".to_string())?;
                    let flags = acc.get("flags").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    if (flags & (1u32 << slot_id)) != 0 {
                        return Err("Ô kỹ năng đã mở.".to_string());
                    }
                    let cost = 750i64 * (idx as i64) * (idx as i64);
                    let merit = mdata.get("merit").and_then(|v| v.as_i64()).unwrap_or(0);
                    if merit < cost {
                        return Err("Không đủ cống hiến mở ô kỹ năng.".to_string());
                    }
                    mdata["merit"] = json!(merit - cost);
                    acc["flags"] = json!(flags | (1u32 << slot_id));
                    conn.execute(
                        "UPDATE guild_members SET data=?1 WHERE profile=?2",
                        params![mdata.to_string(), profile_id as i64],
                    )
                    .map_err(|e| e.to_string())?;
                    save_account(conn, profile_id, &acc)?;
                    Ok(())
                })
            } else {
                Err("Yêu cầu mở ô kỹ năng không hợp lệ.".to_string())
            }
        }
        C_GUILD_EQUIP_SKILL => {
            if let (Ok(slot_id), Ok(group), Ok(req_level)) = (r.u32(), r.u32(), r.u32()) {
                db.with_conn_mut(|conn| {
                    let (gid, _, _) = load_member_row(conn, profile_id)
                        .ok_or_else(|| "Bạn chưa tham gia Guild.".to_string())?;
                    let (_, gdata) = load_guild_row(conn, gid)
                        .ok_or_else(|| "Guild không tồn tại.".to_string())?;
                    let mut acc = load_account(conn, profile_id);
                    let flags = acc.get("flags").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    if !GUILD_SLOTS.contains(&slot_id) || (flags & (1u32 << slot_id)) == 0 {
                        return Err("Ô kỹ năng chưa mở.".to_string());
                    }
                    if group == 0 && req_level == 0 {
                        if let Some(obj) = acc.get_mut("slots").and_then(|v| v.as_object_mut()) {
                            obj.remove(&slot_id.to_string());
                        }
                    } else {
                        let learned = acc
                            .get("learned")
                            .and_then(|m| m.get(&group.to_string()))
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0) as u32;
                        let researched = gdata
                            .get("research")
                            .and_then(|m| m.get(&group.to_string()))
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0) as u32;
                        let max_lv = learned.min(researched);
                        if req_level == 0 || req_level > learned || max_lv == 0 {
                            return Err("Kỹ năng chưa học hoặc Guild chưa nghiên cứu.".to_string());
                        }
                        let eff_lv = req_level.min(max_lv);
                        let (_, _, _, _, pvp_skill_id) = guild_skill_row(conn, group, eff_lv)
                            .ok_or_else(|| "Kỹ năng không hợp lệ.".to_string())?;
                        let stype = skill_template_type(conn, pvp_skill_id);
                        let is_active_skill = stype == 1 || stype == 2;
                        if (slot_id == 1) != is_active_skill {
                            return Err("Kỹ năng không đúng loại ô chủ động/bị động.".to_string());
                        }
                        if let Some(obj) = acc.get("slots").and_then(|v| v.as_object()) {
                            for (k, v) in obj {
                                if k.parse::<u32>().ok() != Some(slot_id)
                                    && v.as_array().and_then(|a| a.first()?.as_u64())
                                        == Some(group as u64)
                                {
                                    return Err("Kỹ năng này đã được xếp ở ô khác.".to_string());
                                }
                            }
                        }
                        acc["slots"][slot_id.to_string()] = json!([group, eff_lv]);
                    }
                    save_account(conn, profile_id, &acc)?;
                    Ok(())
                })
            } else {
                Err("Yêu cầu trang bị kỹ năng Guild không hợp lệ.".to_string())
            }
        }
        C_GUILD_APPLICATIONS | C_GUILD_TEAM_REFRESH | C_GUILD_REFRESH | C_GUILD_REFRESH_ALT => {
            Ok(())
        }
        _ => Err("Thao tác Guild chưa được hỗ trợ.".to_string()),
    };

    if let Err(msg) = res {
        return tip_only(msg_id, &msg);
    }
    if !matches!(
        msg_id,
        C_GUILD_APPLICATIONS
            | C_GUILD_TEAM_REFRESH
            | C_GUILD_REFRESH
            | C_GUILD_REFRESH_ALT
            | C_GUILD_LEARN
            | C_GUILD_UNLOCK_SLOT
            | C_GUILD_EQUIP_SKILL
    ) {
        let eff_gid = notify_gid.or_else(|| {
            db.with_conn(|c| Ok(load_member_row(c, profile_id).map(|(g, _, _)| g)))
                .ok()
                .flatten()
        });
        notify_guild_peers(
            db,
            profile_id,
            eff_gid,
            &extra_notify_pids,
            &extra_peer_frames,
        );
    }
    pre.extend(guild_snapshot_packets(db, profile_id));
    pre
}

fn notify_guild_peers(
    db: &DbStore,
    actor_pid: u64,
    guild_id: Option<i64>,
    extra_pids: &[u64],
    extra_frames: &[(u64, Vec<u8>)],
) {
    let mut pids: Vec<u64> = extra_pids.to_vec();
    if let Some(gid) = guild_id {
        if let Ok(members) = db.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT profile FROM guild_members WHERE guild=?1")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![gid], |r| r.get::<_, i64>(0))
                .map_err(|e| e.to_string())?;
            Ok(rows.flatten().map(|p| p as u64).collect::<Vec<u64>>())
        }) {
            pids.extend(members);
        }
    }
    pids.sort_unstable();
    pids.dedup();
    let online = crate::gateway::online_profile_ids();
    for pid in pids {
        if pid == 0 || pid == actor_pid || !online.contains(&pid) {
            continue;
        }
        for (target, frame) in extra_frames {
            if *target == pid {
                crate::gateway::send_frame_to_profile(pid, frame.clone());
            }
        }
        for frame in guild_snapshot_packets(db, pid) {
            crate::gateway::send_frame_to_profile(pid, frame);
        }
    }
}

fn tip_only(msg_id: u16, msg: &str) -> Vec<Vec<u8>> {
    let tip = crate::account_ops::tip_packet(msg_id as u32, msg);
    sixcube::encode_sixcube_frame(tip.mid, &tip.body)
        .map(|p| vec![p])
        .unwrap_or_default()
}

// ---- HTTP Public Guild Queries (`guild_protocol.py::http`) ----

pub fn http_guild_detail(db: &DbStore, gid: Option<i64>, gname: Option<&str>) -> Option<Value> {
    let _ = ensure_guild_schema(db);
    db.with_conn(|conn| {
        let row: Option<(i64, String, String)> = if let Some(id) = gid {
            conn.query_row(
                "SELECT id, name, data FROM guilds WHERE id=?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        } else if let Some(name) = gname {
            conn.query_row(
                "SELECT id, name, data FROM guilds WHERE name=?1",
                params![name],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        } else {
            None
        };
        let Some((id, name, dstr)) = row else {
            return Ok(None);
        };
        let gd: Value = serde_json::from_str(&dstr).unwrap_or_else(|_| json!({}));
        let leader_pid = gd.get("leader").and_then(|v| v.as_u64()).unwrap_or(0);
        let leader_name = world_state_for(conn, leader_pid)
            .and_then(|v| {
                v.get("name")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_default();
        let num_members: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM guild_members WHERE guild=?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let lv = gd.get("level").and_then(|v| v.as_u64()).unwrap_or(1);
        let mut all_teams = Vec::new();
        if let Ok(mut stmt) =
            conn.prepare("SELECT id, name, data FROM guild_teams WHERE guild=?1 ORDER BY id ASC")
        {
            if let Ok(rows) = stmt.query_map(params![id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (tid, tname, td_s) in rows.flatten() {
                    let td: Value = serde_json::from_str(&td_s).unwrap_or_else(|_| json!({}));
                    let tl_pid = td.get("leader").and_then(|v| v.as_u64()).unwrap_or(0);
                    let tl_st = world_state_for(conn, tl_pid);
                    let tl_name = tl_st
                        .as_ref()
                        .and_then(|v| v.get("name")?.as_str())
                        .unwrap_or("");
                    let tl_lv = tl_st
                        .as_ref()
                        .and_then(|v| v.get("level")?.as_u64())
                        .unwrap_or(0);
                    let tcnt: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM guild_members WHERE team=?1",
                            params![tid],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    all_teams.push(json!({
                        "nTeamId": tid,
                        "szTeamName": tname,
                        "szTeamLeader": tl_name,
                        "nTeamLeaderLevel": tl_lv,
                        "nTeamPlace": 0,
                        "nTeamNumMember": tcnt,
                        "nTeamLeaderViptime": 0,
                        "nTeamLeaderSuperViptime": 0,
                        "nTeamLeaderVippoint": 0,
                    }));
                }
            }
        }
        Ok(Some(json!({
            "nGuildId": id,
            "szGuildName": name,
            "szGuildLeader": leader_name,
            "nGuildNumMember": num_members,
            "nGuildLv": lv,
            "allTeams": all_teams,
        })))
    })
    .ok()
    .flatten()
}

pub fn http_team_members(db: &DbStore, tid: i64) -> Value {
    let _ = ensure_guild_schema(db);
    db.with_conn(|conn| {
        let Some((_, tname, tdata)) = load_team_row(conn, tid) else {
            return Ok(json!([]));
        };
        let tleader = tdata.get("leader").and_then(|v| v.as_u64()).unwrap_or(0);
        let mut out = Vec::new();
        if let Ok(mut stmt) = conn
            .prepare("SELECT profile, data FROM guild_members WHERE team=?1 ORDER BY profile ASC")
        {
            if let Ok(rows) = stmt.query_map(params![tid], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            }) {
                for (pid, mstr) in rows.flatten() {
                    let md: Value = serde_json::from_str(&mstr).unwrap_or_else(|_| json!({}));
                    let st = world_state_for(conn, pid as u64).unwrap_or_else(|| json!({}));
                    out.push(json!({
                        "char_uuid": st.get("char_uuid").and_then(|v| v.as_str()).unwrap_or(""),
                        "char_name": st.get("name").and_then(|v| v.as_str()).unwrap_or("BBer"),
                        "char_level": st.get("level").and_then(|v| v.as_u64()).unwrap_or(1),
                        "char_oid": pid,
                        "team_post": if tleader == pid as u64 { 5 } else { 0 },
                        "team_name": tname,
                        "char_elo": 0,
                        "team_merit": md.get("merit").and_then(|v| v.as_i64()).unwrap_or(0),
                        "char_viptime": 0,
                        "char_superviptime": 0,
                        "char_vippoints": 0,
                        "elo_section_id": 0,
                    }));
                }
            }
        }
        Ok(json!(out))
    })
    .unwrap_or_else(|_| json!([]))
}

pub fn http_team_info(db: &DbStore, tid: i64) -> Option<Value> {
    let _ = ensure_guild_schema(db);
    db.with_conn(|conn| {
        let Some((gid, tname, td)) = load_team_row(conn, tid) else {
            return Ok(None);
        };
        let gname = load_guild_row(conn, gid)
            .map(|(n, _)| n)
            .unwrap_or_default();
        let tl_pid = td.get("leader").and_then(|v| v.as_u64()).unwrap_or(0);
        let tl_st = world_state_for(conn, tl_pid);
        Ok(Some(json!({
            "rank": 0,
            "team_id": tid,
            "team_name": tname,
            "team_level": td.get("level").and_then(|v| v.as_u64()).unwrap_or(1),
            "team_leader": tl_st.as_ref().and_then(|v| v.get("name")?.as_str()).unwrap_or(""),
            "team_leader_level": tl_st.as_ref().and_then(|v| v.get("level")?.as_u64()).unwrap_or(0),
            "team_leader_mil_level": 0,
            "team_leader_vip": 0,
            "team_leader_super_vip": 0,
            "team_leader_vippoint": 0,
            "team_glory": td.get("glory").and_then(|v| v.as_i64()).unwrap_or(0),
            "team_coin": td.get("coin").and_then(|v| v.as_i64()).unwrap_or(0),
            "team_merit": td.get("merit").and_then(|v| v.as_i64()).unwrap_or(0),
            "guild_name": gname,
            "team_score": 0,
            "team_wins": 0,
            "team_loses": 0,
        })))
    })
    .ok()
    .flatten()
}

pub fn http_team_server_list(db: &DbStore, page: usize, size: usize) -> Value {
    let _ = ensure_guild_schema(db);
    let rows: Vec<Value> = db
        .with_conn(|conn| {
            let mut tids = Vec::new();
            if let Ok(mut stmt) = conn.prepare("SELECT id FROM guild_teams ORDER BY id ASC") {
                if let Ok(rs) = stmt.query_map([], |r| r.get::<_, i64>(0)) {
                    for tid in rs.flatten() {
                        tids.push(tid);
                    }
                }
            }
            Ok(tids)
        })
        .unwrap_or_default()
        .into_iter()
        .filter_map(|tid| http_team_info(db, tid))
        .enumerate()
        .map(|(i, mut v)| {
            v["rank"] = json!(i + 1);
            v
        })
        .collect();
    let start = ((page.max(1) - 1) * size).min(rows.len());
    let end = (start + size).min(rows.len());
    json!({ "amount": rows.len(), "datas": &rows[start..end] })
}

#[cfg(test)]
mod tests {
    #[test]
    fn team_name_is_a_four_char_name_tag() {
        assert_eq!(super::team_name_checked("Z1").unwrap(), "Z1");
        assert_eq!(super::team_name_checked(" Đội1 ").unwrap(), "Đội1");
        assert!(super::team_name_checked("aeccwws").is_err());
        assert!(super::team_name_checked("Đội 1").is_err());
        assert_eq!(super::default_team_name("gdfgdfhdf"), "gdfg");
        assert_eq!(super::default_team_name("Ánh Sáng"), "Ánh ");
    }

    use super::*;

    #[test]
    fn guild_create_join_donate_notice_and_leave_atomic() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_guild_test_{}.sqlite3",
            sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let leader = db.register("guild_leader", "secret123").expect("leader");
        let member = db.register("guild_member", "secret123").expect("member");

        let gid = create_guild(&db, leader.profile_id, "RustWarriors").expect("create guild");
        let joined = apply_or_join_guild(&db, member.profile_id, gid).expect("join guild");
        assert!(joined);

        let coin = donate_to_guild(&db, member.profile_id, 1000).expect("donate");
        assert_eq!(coin, 2000);

        update_guild_notice(&db, leader.profile_id, "Hello Guild").expect("notice");
        let pkts = guild_snapshot_packets(&db, leader.profile_id);
        assert!(pkts.len() >= 6);

        // Native C250 card purchase + donation test
        let _ = db.with_conn_mut(|c| {
            crate::py_storage::write_wallet(c, member.profile_id, [1000, 100_000, 0, 0, 0, 0])
        });
        let don_pkts = handle_guild_purchase_c250(
            &db,
            member.profile_id,
            8,
            400_000_000 + GUILD_DONATION_ITEM as u32,
            2,
            100,
            5,
        )
        .expect("silver donation");
        assert!(don_pkts.len() >= 4);

        // Unlock slot 1 (free: 750 * 0^2 = 0)
        let mut w = BinWriter::new();
        w.u32(1);
        let unlock_pkts =
            handle_guild_packet(&db, member.profile_id, C_GUILD_UNLOCK_SLOT, &w.finish());
        assert!(unlock_pkts.len() >= 4);

        leave_guild(&db, member.profile_id).expect("member leave");
        leave_guild(&db, leader.profile_id).expect("leader leave");
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn guild_active_skill_learn_without_char_level_gate_and_leave_clears_skills() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_guild_skills_test_{}.sqlite3",
            sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let leader = db.register("gskill_leader", "secret123").expect("leader");
        let member = db.register("gskill_member", "secret123").expect("member");

        // Seed minimal client_GuildSkillTemplate_table + client_SkillTemplate_table for Tán Xạ (1900, nCharLevelMin=13, type=2)
        db.with_conn_mut(|conn| {
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS client_GuildSkillTemplate_table (
                    nGuildSkillId TEXT, nLevel TEXT, nNeedGuildLevel TEXT,
                    nResearchFee TEXT, nCharLevelMin TEXT, nNeedMerit TEXT, nSkillTpltPvpId TEXT
                );
                CREATE TABLE IF NOT EXISTS client_SkillTemplate_table (
                    nId TEXT, nType TEXT, szName TEXT
                );
                INSERT INTO client_GuildSkillTemplate_table VALUES ('1900', '1', '1', '4100', '13', '10', '510401');
                INSERT INTO client_SkillTemplate_table VALUES ('510401', '2', 'Tán Xạ (Chủ động)');",
            )
            .map_err(|e| e.to_string())
        })
        .expect("seed skill tables");

        // Set member char level to 1 (well below legacy nCharLevelMin=13) and give guild enough coin
        let gid = create_guild(&db, leader.profile_id, "ActiveSkillGuild").expect("create");
        let _ = apply_or_join_guild(&db, member.profile_id, gid).expect("join");
        db.with_conn_mut(|conn| {
            conn.execute(
                "UPDATE guilds SET data = json_set(data, '$.coin', 50000) WHERE id=?1",
                params![gid],
            )
            .map_err(|e| e.to_string())?;
            conn.execute(
                "UPDATE guild_members SET data = json_set(data, '$.merit', 5000) WHERE profile=?1",
                params![member.profile_id as i64],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
        .expect("fund guild");

        // Leader researches Tán Xạ (1900)
        let mut wr = BinWriter::new();
        wr.u32(1900);
        let _ = handle_guild_packet(&db, leader.profile_id, C_GUILD_RESEARCH, &wr.finish());

        // Lv.1 member learns Tán Xạ (1900), unlocks slot 1, and equips it
        let mut wl = BinWriter::new();
        wl.u32(1900);
        let _ = handle_guild_packet(&db, member.profile_id, C_GUILD_LEARN, &wl.finish());
        let mut wu = BinWriter::new();
        wu.u32(1);
        let _ = handle_guild_packet(&db, member.profile_id, C_GUILD_UNLOCK_SLOT, &wu.finish());
        let mut we = BinWriter::new();
        we.u32(1).u32(1900).u32(1);
        let _ = handle_guild_packet(&db, member.profile_id, C_GUILD_EQUIP_SKILL, &we.finish());

        // Verify learned & equipped in DB
        let acc_before = db
            .with_conn(|c| Ok(load_account(c, member.profile_id)))
            .unwrap();
        assert_eq!(acc_before["learned"]["1900"].as_u64(), Some(1));
        assert_eq!(acc_before["slots"]["1"], json!([1900, 1]));

        // Leave guild -> MUST clear learned, slots, and worlds.state.guild_build
        leave_guild(&db, member.profile_id).expect("member leave");
        let acc_after = db
            .with_conn(|c| Ok(load_account(c, member.profile_id)))
            .unwrap();
        assert_eq!(acc_after["learned"], json!({}));
        assert_eq!(acc_after["slots"], json!({}));

        // Verify load_player_info does NOT carry over stale guild_build after leaving
        db.with_conn_mut(|c| {
            c.execute(
                "UPDATE worlds SET state = json_set(state, '$.guild_build', json('{\"passive\":[500101]}')) WHERE profile_id=?1",
                params![member.profile_id as i64],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .expect("inject stale guild_build");
        let info = crate::player_loadout::load_player_info(
            &db,
            member.profile_id,
            "gskill_member",
            10000001,
            1,
            0,
            0,
        );
        assert!(
            info.guild.is_null(),
            "leaving guild must remove all guild skills from combat loadout"
        );

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn guild_team_member_slots_scale_with_level() {
        assert_eq!(guild_team_member_limit(1), 10);
        assert_eq!(guild_team_member_limit(2), 10);
        assert_eq!(guild_team_member_limit(3), 20);
        assert_eq!(guild_team_member_limit(4), 20);
        assert_eq!(guild_team_member_limit(5), 30);
        assert_eq!(guild_team_member_limit(9), 30);

        let tmp = std::env::temp_dir().join(format!(
            "bb_guild_slots_test_{}.sqlite3",
            sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        ensure_guild_schema(&db).expect("schema");
        let leader = db.register("gcap_leader", "pass1234").expect("leader");
        let gid = create_guild(&db, leader.profile_id, "CapGuild").expect("create");
        let tid: i64 = db
            .with_conn(|c| {
                c.query_row(
                    "SELECT id FROM guild_teams WHERE guild=?1 LIMIT 1",
                    params![gid],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())
            })
            .expect("team id");

        let add_member = |idx: usize| -> Result<(), String> {
            let u = db
                .register(&format!("gcap_m{}", idx), "pass1234")
                .expect("reg");
            db.with_conn_mut(|c| {
                let (_, gdata) = load_guild_row(c, gid).unwrap();
                join_member_tx(c, gid, &gdata, u.profile_id, tid, now_secs(), 0)
            })
        };

        // Level 1: 1 leader + 9 members = 10 allowed; 10th join (11th total) rejected.
        for i in 1..=9 {
            add_member(i).expect("lv1 slot");
        }
        let err10 = add_member(10).unwrap_err();
        assert!(err10.contains("10"), "unexpected lv1 cap error: {err10}");

        // Upgrade guild to level 3 -> cap becomes 20.
        db.with_conn_mut(|c| {
            let (_, mut gdata) = load_guild_row(c, gid).unwrap();
            gdata["level"] = json!(3);
            c.execute(
                "UPDATE guilds SET data=?1 WHERE id=?2",
                params![gdata.to_string(), gid],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .expect("set lv3");
        for i in 11..=20 {
            add_member(i).expect("lv3 slot");
        }
        let err20 = add_member(21).unwrap_err();
        assert!(err20.contains("20"), "unexpected lv3 cap error: {err20}");

        // Upgrade guild to level 5 -> cap becomes 30.
        db.with_conn_mut(|c| {
            let (_, mut gdata) = load_guild_row(c, gid).unwrap();
            gdata["level"] = json!(5);
            c.execute(
                "UPDATE guilds SET data=?1 WHERE id=?2",
                params![gdata.to_string(), gid],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .expect("set lv5");
        for i in 22..=31 {
            add_member(i).expect("lv5 slot");
        }
        let err30 = add_member(32).unwrap_err();
        assert!(err30.contains("30"), "unexpected lv5 cap error: {err30}");

        let _ = std::fs::remove_file(&tmp);
    }
}
