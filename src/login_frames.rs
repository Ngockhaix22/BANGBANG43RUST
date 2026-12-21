//! Native login frames rebuilt the way `sixcube_server._template_batch` does it: the captured
//! frame from `lobby_frames` is the base and only the authoritative fields are patched.
//!
//! S1016 patches (in Python order):
//! * `cosmetic_shop.login_payload`  — avatar/decorate @52, wallet (6 × i32) after name+uuid
//! * `military_rank.login_payload`  — nMilitaryStar @122
//! * `pve_stamina.login_payload`    — thew/thewBuy (i16, i16) @76
//! * `characters.login_payload`     — char_id @0, sex @4, level @5, exp @10,
//!   grocery capacity-45 @118, name + char uuid
//! * `ranked_matches.login_payload` — elo / elo_section in the technology vector
//! * `player_actions.vip_login_payload` — vipTime @6, vipPoints @46 (only raised)

use crate::py_storage::{self, setting_key};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

const THEW_OFFSET: usize = 76;
const TECHNOLOGY_ELO: usize = 8;
const TECHNOLOGY_SECTION: usize = 10;
const VIP_THRESHOLDS: [(i64, i64); 6] =
    [(1, 10), (2, 100), (3, 300), (4, 700), (5, 1500), (6, 3000)];

fn read_pstr_end(body: &[u8], pos: usize) -> Option<usize> {
    let size = u16::from_le_bytes([*body.get(pos)?, *body.get(pos + 1)?]) as usize;
    let end = pos + 2 + size;
    (end <= body.len()).then_some(end)
}

fn pstr(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(2 + b.len());
    out.extend_from_slice(&(b.len() as u16).to_le_bytes());
    out.extend_from_slice(b);
    out
}

fn put_u32(d: &mut [u8], off: usize, v: u32) {
    d[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_i32(d: &mut [u8], off: usize, v: i32) {
    d[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn get_u32(d: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([d[off], d[off + 1], d[off + 2], d[off + 3]])
}

/// `cosmetic_shop.currency_offset`: 126 fixed bytes, then name and uuid strings.
pub fn currency_offset(body: &[u8]) -> Option<usize> {
    let mut pos = 126;
    for _ in 0..2 {
        pos = read_pstr_end(body, pos)?;
    }
    (pos + 24 <= body.len()).then_some(pos)
}

pub fn template_frame(conn: &Connection, msg_id: u16) -> Option<Vec<u8>> {
    let mut stmt = conn
        .prepare("SELECT frame FROM lobby_frames ORDER BY ordinal")
        .ok()?;
    let rows = stmt.query_map([], |r| r.get::<_, Vec<u8>>(0)).ok()?;
    let found = rows
        .flatten()
        .find(|f| f.len() >= 8 && u16::from_le_bytes([f[2], f[3]]) == msg_id);
    found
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

fn military_stars(conn: &Connection, profile_id: u64) -> u32 {
    let Ok(mut stmt) = conn.prepare("SELECT data FROM garage WHERE profile_id=?1") else {
        return 0;
    };
    let Ok(rows) = stmt.query_map(params![profile_id as i64], |r| r.get::<_, String>(0)) else {
        return 0;
    };
    let mut levels: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
    for raw in rows.flatten() {
        let Ok(rec) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if rec.get("cont_type").and_then(|v| v.as_i64()).unwrap_or(0) != 0 {
            continue;
        }
        let tank = rec.get("tank_id").and_then(|v| v.as_i64()).unwrap_or(0);
        let level = rec
            .get("level")
            .and_then(|v| v.as_i64())
            .unwrap_or(1)
            .clamp(1, 6);
        let e = levels.entry(tank).or_insert(1);
        *e = (*e).max(level);
    }
    levels.values().map(|l| (l - 1) as u32).sum()
}

pub fn vip_record(conn: &Connection, profile_id: u64, state: &Value) -> (u32, u32) {
    let rec = setting(conn, &format!("vip_state:{}", profile_id)).unwrap_or(Value::Null);
    let i = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
    let mut pts = i(&rec, "points").max(i(state, "vipPoints"));
    let mut vip_time = i(&rec, "vipTime").max(i(state, "vipTime"));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let lv = if vip_time <= now {
        0
    } else {
        VIP_THRESHOLDS
            .iter()
            .filter(|(_, need)| pts >= *need)
            .map(|(t, _)| *t)
            .max()
            .unwrap_or(0)
    };
    let admin_vip = i(state, "vip")
        .max(i(state, "vipLevel"))
        .max(i(state, "vip_level"));
    let eff_lv = lv.max(admin_vip).clamp(0, 6);
    if eff_lv > 0 && vip_time <= now {
        vip_time = now + 30 * 86400;
    }
    // Map effective VIP tier to `VipTemplate_table.xml` (`nPoint`) so native HTML5
    // `characterProgress()` renders the exact V1..V6 badge instead of V4 for VIP6.
    const XML_VIP_MIN_POINTS: [i64; 6] = [10, 250, 500, 2000, 7000, 15000];
    if eff_lv > 0 {
        pts = pts.max(XML_VIP_MIN_POINTS[(eff_lv - 1) as usize]);
    }
    (
        vip_time.clamp(0, u32::MAX as i64) as u32,
        pts.clamp(0, u32::MAX as i64) as u32,
    )
}

/// Full S1016 frame (header + body) for `profile_id`, or `None` if the captured template or the
/// character is missing.
pub fn build_s1016(conn: &Connection, profile_id: u64) -> Option<Vec<u8>> {
    let frame = template_frame(conn, 1016)?;
    let mut body = frame[8..].to_vec();
    let state: Value = conn
        .query_row(
            "SELECT state FROM worlds WHERE profile_id=?1",
            params![profile_id as i64],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())?;

    // cosmetic_shop.login_payload
    let wallet_prof = setting(conn, &setting_key(profile_id, py_storage::WALLET_SETTING));
    if let Some(wp) = wallet_prof.as_ref() {
        let avatar = wp.get("avatar").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let decorate = wp.get("decorate").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        put_u32(&mut body, 52, avatar);
        put_u32(&mut body, 56, decorate);
        if let (Some(off), Some(cur)) = (
            currency_offset(&body),
            py_storage::read_wallet(conn, profile_id),
        ) {
            for (k, v) in cur.iter().enumerate() {
                put_i32(
                    &mut body,
                    off + 4 * k,
                    (*v).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                );
            }
        }
    }
    // military_rank.login_payload
    put_u32(&mut body, 122, military_stars(conn, profile_id));
    // pve_stamina.login_payload
    if let Some(t) = setting(conn, &setting_key(profile_id, "pve_stamina")) {
        if t.get("version").and_then(|v| v.as_i64()) == Some(1) {
            let thew = t
                .get("thew")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                .clamp(0, 32767) as i16;
            let buy = t
                .get("thew_buy")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                .clamp(0, 32767) as i16;
            body[THEW_OFFSET..THEW_OFFSET + 2].copy_from_slice(&thew.to_le_bytes());
            body[THEW_OFFSET + 2..THEW_OFFSET + 4].copy_from_slice(&buy.to_le_bytes());
        }
    }
    // characters.login_payload
    let name_end = read_pstr_end(&body, 126)?;
    let uuid_end = read_pstr_end(&body, name_end)?;
    let mut head = body[..126].to_vec();
    let char_id = state
        .get("char_id")
        .and_then(|v| v.as_u64())
        .unwrap_or(profile_id) as u32;
    put_u32(&mut head, 0, char_id);
    head[4] = state.get("sex").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
    head[5] = state
        .get("level")
        .and_then(|v| v.as_i64())
        .unwrap_or(1)
        .clamp(0, 255) as u8;
    if let Some(exp) = state.get("exp").and_then(|v| v.as_i64()) {
        put_i32(&mut head, 10, exp.max(0).min(i32::MAX as i64) as i32);
    }
    let grocery: i64 = conn
        .query_row(
            "SELECT value FROM settings WHERE name=?1",
            params![format!("inventory_slots:{}", profile_id)],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(135)
        .max(135);
    head[118..120]
        .copy_from_slice(&((grocery - 45).clamp(0, u16::MAX as i64) as u16).to_le_bytes());
    let name = state.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let uuid = state
        .get("char_uuid")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let mut out = head;
    out.extend(pstr(name));
    out.extend(pstr(uuid));
    out.extend_from_slice(&body[uuid_end..]);
    let mut body = out;
    // ranked_matches.login_payload
    if let (Some(elo), Some(section)) = (
        state.get("elo").and_then(|v| v.as_i64()),
        state.get("elo_section").and_then(|v| v.as_i64()),
    ) {
        if let Some(off) = currency_offset(&body) {
            let mut pos = off + 24;
            if let Some(p) = read_pstr_end(&body, pos) {
                pos = p;
                if pos + 2 <= body.len() {
                    let count = u16::from_le_bytes([body[pos], body[pos + 1]]) as usize;
                    if count > TECHNOLOGY_SECTION
                        && pos + 2 + 4 * (TECHNOLOGY_SECTION + 1) <= body.len()
                    {
                        put_i32(&mut body, pos + 2 + 4 * TECHNOLOGY_ELO, elo as i32);
                        put_i32(&mut body, pos + 2 + 4 * TECHNOLOGY_SECTION, section as i32);
                    }
                }
            }
        }
    }
    // player_actions.vip_login_payload
    let (vip_time, vip_pts) = vip_record(conn, profile_id, &state);
    if body.len() >= 50 && (vip_time > 0 || vip_pts > 0) {
        if vip_time > get_u32(&body, 6) {
            put_u32(&mut body, 6, vip_time);
        }
        if vip_pts > get_u32(&body, 46) {
            put_u32(&mut body, 46, vip_pts);
        }
    }
    crate::sixcube::encode_sixcube_frame(1016, &body).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s1016_from_native_template_carries_exp_wallet_and_identity() {
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        if !src.is_file() {
            return;
        }
        let tmp = std::env::temp_dir().join("bb_login_frames.sqlite3");
        std::fs::copy(&src, &tmp).unwrap();
        let conn = Connection::open(&tmp).unwrap();
        let Some(pid) = conn
            .query_row(
                "SELECT profile_id FROM characters LIMIT 1 OFFSET 3",
                [],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .unwrap()
        else {
            return;
        };
        let pid = pid as u64;
        let frame = build_s1016(&conn, pid).expect("template S1016");
        assert_eq!(u16::from_le_bytes([frame[2], frame[3]]), 1016);
        let body = &frame[8..];
        assert_eq!(get_u32(body, 0) as u64, pid);
        let state: Value = serde_json::from_str(
            &conn
                .query_row(
                    "SELECT state FROM worlds WHERE profile_id=?1",
                    params![pid as i64],
                    |r| r.get::<_, String>(0),
                )
                .unwrap(),
        )
        .unwrap();
        if let Some(exp) = state.get("exp").and_then(|v| v.as_i64()) {
            assert_eq!(
                i32::from_le_bytes(body[10..14].try_into().unwrap()) as i64,
                exp
            );
        }
        if let Some(w) = py_storage::read_wallet(&conn, pid) {
            let off = currency_offset(body).unwrap();
            assert_eq!(
                i32::from_le_bytes(body[off..off + 4].try_into().unwrap()) as i64,
                w[0]
            );
        }
    }
}
