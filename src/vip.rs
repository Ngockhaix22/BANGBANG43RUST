//! Port of the VIP part of `d:\BANGBANG\server\player_actions.py` (`/api/vip/status|buy|claim`).
//! Storage: `settings["vip_state:{pid}"]` = {points, vipTime, claimed} mirrored into
//! `worlds.state.vip/vipLevel/vipPoints/vipTime`; wallet in `cosmetic_shop_profile`.

use crate::progression::level_for_points;
use crate::py_storage;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

const THRESHOLDS: [(i64, i64); 6] = [(1, 10), (2, 100), (3, 300), (4, 700), (5, 1500), (6, 3000)];

/// (id, name, costCash, points, days)
const PACKAGES: [(&str, &str, i64, i64, i64); 3] = [
    ("vip_month", "Gói VIP 30 Ngày (+10 ĐTQ)", 200, 10, 30),
    (
        "vip_pack_100",
        "Gói VIP Bạc (+100 ĐTQ · 30 Ngày)",
        1500,
        100,
        30,
    ),
    (
        "vip_pack_500",
        "Gói Siêu VIP (+500 ĐTQ · 90 Ngày)",
        5000,
        500,
        90,
    ),
];

/// tier → (gift, golden)
fn tier_gift(tier: i64) -> Option<(i64, i64)> {
    Some(match tier {
        1 => (1000, 50000),
        2 => (2500, 120000),
        3 => (5000, 250000),
        4 => (10000, 500000),
        5 => (20000, 1000000),
        6 => (40000, 2000000),
        _ => return None,
    })
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn fmt(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub struct VipRecord {
    pub points: i64,
    pub vip_time: i64,
    pub claimed: Vec<i64>,
    pub level: i64,
}

fn world_state(conn: &Connection, pid: u64) -> Option<Value> {
    conn.query_row(
        "SELECT state FROM worlds WHERE profile_id=?1",
        params![pid as i64],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|s| serde_json::from_str(&s).ok())
}

/// `_load_vip_record`.
pub fn load_record(conn: &Connection, pid: u64, ws: &Value) -> VipRecord {
    let rec: Value = conn
        .query_row(
            "SELECT value FROM settings WHERE name=?1",
            params![format!("vip_state:{}", pid)],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let i = |v: &Value, k: &str| v.get(k).and_then(|x| x.as_i64()).unwrap_or(0);
    let mut pts = i(&rec, "points").max(i(ws, "vipPoints"));
    let mut vip_time = i(&rec, "vipTime").max(i(ws, "vipTime"));
    let mut claimed: Vec<i64> = rec
        .get("claimed")
        .and_then(|c| c.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_i64())
                .filter(|t| (1..=6).contains(t))
                .collect()
        })
        .unwrap_or_default();
    claimed.sort();
    claimed.dedup();
    let mut lv = level_for_points(pts, vip_time);
    let admin = i(ws, "vip")
        .max(i(ws, "vipLevel"))
        .max(i(ws, "vip_level"))
        .clamp(0, 6);
    if admin > lv {
        lv = admin;
        if lv > 0 {
            if vip_time <= now() {
                vip_time = now() + 30 * 86400;
            }
            if let Some((_, need)) = THRESHOLDS.iter().find(|(t, _)| *t == lv) {
                pts = pts.max(*need);
            }
        }
    }
    VipRecord {
        points: pts,
        vip_time,
        claimed,
        level: lv,
    }
}

fn save_record(
    conn: &Connection,
    pid: u64,
    ws: &mut Value,
    rec: &mut VipRecord,
) -> Result<(), String> {
    rec.level = level_for_points(rec.points, rec.vip_time);
    conn.execute(
        "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![
            format!("vip_state:{}", pid),
            json!({"points": rec.points, "vipTime": rec.vip_time, "claimed": rec.claimed}).to_string()
        ],
    )
    .map_err(|e| e.to_string())?;
    if let Some(o) = ws.as_object_mut() {
        o.insert("vip".into(), json!(rec.level));
        o.insert("vipLevel".into(), json!(rec.level));
        o.insert("vip_level".into(), json!(rec.level));
        o.insert("vipPoints".into(), json!(rec.points));
        o.insert("vipTime".into(), json!(rec.vip_time));
    }
    conn.execute(
        "UPDATE worlds SET state=?1 WHERE profile_id=?2",
        params![ws.to_string(), pid as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn payload(conn: &Connection, pid: u64, ws: &Value) -> Value {
    let rec = load_record(conn, pid, ws);
    let cur = py_storage::read_wallet(conn, pid).unwrap_or([0; 6]);
    let (next_lv, next_pts) = THRESHOLDS
        .iter()
        .find(|(t, _)| *t > rec.level)
        .copied()
        .unwrap_or((6, 3000));
    let t = now();
    let days_left = if rec.vip_time > t {
        ((rec.vip_time - t + 86399) / 86400).max(0)
    } else {
        0
    };
    json!({
        "success": true, "vipLevel": rec.level, "vipPoints": rec.points, "vipTime": rec.vip_time,
        "daysLeft": days_left, "nextLevel": next_lv, "nextTarget": next_pts, "claimed": rec.claimed,
        "cash": cur[0], "currency": {"cash": cur[0], "golden": cur[1], "silver": cur[2]},
        "packages": PACKAGES.iter().map(|p| json!({"id": p.0, "name": p.1, "costCash": p.2, "points": p.3, "days": p.4})).collect::<Vec<_>>(),
    })
}

/// Returns (HTTP status, body).
pub fn status(conn: &Connection, pid: u64) -> (u16, Value) {
    match world_state(conn, pid) {
        Some(ws) => (200, payload(conn, pid, &ws)),
        None => (
            404,
            json!({"success": false, "message": "Chưa tìm thấy nhân vật."}),
        ),
    }
}

pub fn buy(conn: &Connection, pid: u64, package_id: &str) -> Result<(u16, Value), String> {
    let pid_s = if package_id.trim().is_empty() {
        "vip_month"
    } else {
        package_id.trim()
    };
    let Some(pkg) = PACKAGES.iter().find(|p| p.0 == pid_s) else {
        return Ok((
            400,
            json!({"success": false, "message": "Gói VIP không hợp lệ."}),
        ));
    };
    let Some(mut ws) = world_state(conn, pid) else {
        return Ok((
            404,
            json!({"success": false, "message": "Chưa tìm thấy nhân vật."}),
        ));
    };
    let mut cur = py_storage::read_wallet(conn, pid).unwrap_or([0; 6]);
    if cur[0] < pkg.2 {
        return Ok((
            400,
            json!({"success": false, "message": format!("Không đủ Xu! Cần {} Xu (hiện có {} Xu).", fmt(pkg.2), fmt(cur[0]))}),
        ));
    }
    cur[0] -= pkg.2;
    py_storage::write_wallet(conn, pid, cur)?;
    let mut rec = load_record(conn, pid, &ws);
    rec.points += pkg.3;
    rec.vip_time = rec.vip_time.max(now()) + pkg.4 * 86400;
    save_record(conn, pid, &mut ws, &mut rec)?;
    let mut out = payload(conn, pid, &ws);
    let msg = format!(
        "Kích hoạt {} thành công! Hiện tại: VIP{} ({} ĐTQ).",
        pkg.1, out["vipLevel"], out["vipPoints"]
    );
    out["message"] = json!(msg);
    Ok((200, out))
}

pub fn claim(conn: &Connection, pid: u64, tier: i64) -> Result<(u16, Value), String> {
    let Some((gift, golden)) = tier_gift(tier) else {
        return Ok((
            400,
            json!({"success": false, "message": "Mốc quà VIP không hợp lệ."}),
        ));
    };
    let Some(mut ws) = world_state(conn, pid) else {
        return Ok((
            404,
            json!({"success": false, "message": "Chưa tìm thấy nhân vật."}),
        ));
    };
    let mut rec = load_record(conn, pid, &ws);
    if rec.level < tier {
        return Ok((
            400,
            json!({"success": false, "message": format!("Bạn cần đạt VIP{} để nhận quà mốc này.", tier)}),
        ));
    }
    if rec.claimed.contains(&tier) {
        return Ok((
            409,
            json!({"success": false, "message": format!("Bạn đã nhận quà VIP{} rồi.", tier)}),
        ));
    }
    let mut cur = py_storage::read_wallet(conn, pid).unwrap_or([0; 6]);
    cur[2] = (cur[2] + gift).min(2_000_000_000);
    cur[1] = (cur[1] + golden).min(2_000_000_000);
    py_storage::write_wallet(conn, pid, cur)?;
    rec.claimed.push(tier);
    rec.claimed.sort();
    save_record(conn, pid, &mut ws, &mut rec)?;
    let mut out = payload(conn, pid, &ws);
    out["granted"] = json!([
        {"name": "Xu Khóa", "quantity": gift, "icon": "/html5/assets_fvn/panels/nb_coin3.png"},
        {"name": "Bạc", "quantity": golden, "icon": "/html5/assets_fvn/panels/nb_coin2.png"},
    ]);
    out["message"] = json!(format!(
        "Đã nhận quà VIP{}: +{} Xu Khóa + {} Bạc!",
        tier,
        fmt(gift),
        fmt(golden)
    ));
    Ok((200, out))
}
