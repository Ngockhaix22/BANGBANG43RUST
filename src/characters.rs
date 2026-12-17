//! Port of character creation in `d:\BANGBANG\server\characters.py::for_username` and
//! `player_ops.apply_starter_config` (new-account starter config `fvn_new_account_starter`).
//!
//! A new character is a deep copy of the frozen `character_seed_v1` (world state, garage tanks,
//! skins, wallet), with fresh identifiers, the starter avatar item, and the admin starter
//! config applied on top.

use crate::py_storage::setting_key;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

pub const ASH: u64 = 2801001;
pub const STARTER_KEY: &str = "fvn_new_account_starter";
const FIELDS: [&str; 12] = [
    "template_id",
    "life_time",
    "ext_flag",
    "count",
    "level",
    "up_level",
    "exp",
    "rank",
    "up_cost",
    "rank_cost",
    "create_time",
    "slot_no",
];

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn hex32() -> String {
    format!("{:032x}", rand::random::<u128>())
}

fn blank_item() -> Map<String, Value> {
    FIELDS.iter().map(|f| (f.to_string(), json!(0))).collect()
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

fn clamp(v: Option<&Value>, lo: i64, hi: i64, fallback: i64) -> i64 {
    v.and_then(|x| {
        x.as_i64()
            .or_else(|| x.as_f64().map(|f| f as i64))
            .or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))
    })
    .map(|n| n.clamp(lo, hi))
    .unwrap_or(fallback)
}

pub fn default_starter_config() -> Value {
    json!({
        "enabled": false, "characterLevel": 36, "vipLevel": 6, "cash": -1, "golden": -1, "gift": -1,
        "tankMode": "seed", "defaultTankLevel": 0, "tanks": [], "skinMode": "custom", "skins": [], "items": [],
        "updatedAt": 0,
    })
}

/// `_normalize_starter_config`.
pub fn normalize_starter_config(raw: &Value) -> Value {
    if !raw.is_object() {
        return default_starter_config();
    }
    let s = |k: &str, d: &str| {
        raw.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or(d)
            .trim()
            .to_lowercase()
    };
    let mut tank_mode = s("tankMode", "seed");
    if tank_mode.is_empty() || !["seed", "custom"].contains(&tank_mode.as_str()) {
        tank_mode = "seed".into();
    }
    let mut skin_mode = s("skinMode", "custom");
    if skin_mode.is_empty() || !["seed", "custom", "none"].contains(&skin_mode.as_str()) {
        skin_mode = "custom".into();
    }
    let mut skins: Vec<i64> = Vec::new();
    for v in raw
        .get("skins")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .take(500)
    {
        let sid = clamp(v.get("itemId").or(Some(v)), 1, 999_999_999, 0);
        if sid > 0 && !skins.contains(&sid) {
            skins.push(sid);
        }
    }
    let mut tanks: Vec<Value> = Vec::new();
    let mut seen = Vec::new();
    for row in raw
        .get("tanks")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .take(120)
    {
        if !row.is_object() {
            continue;
        }
        let tid = clamp(row.get("tankId"), 1, 999_999_999, 0);
        if tid <= 0 || seen.contains(&tid) {
            continue;
        }
        seen.push(tid);
        tanks.push(
            json!({"tankId": tid, "level": clamp(row.get("level"), 1, 6, 1),
            "strengthenLevel": clamp(row.get("strengthenLevel"), 0, 9, 0)}),
        );
    }
    let mut items: Vec<(i64, i64)> = Vec::new();
    for row in raw
        .get("items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .take(120)
    {
        if !row.is_object() {
            continue;
        }
        let iid = clamp(row.get("itemId"), 1, 999_999_999, 0);
        let cnt = clamp(row.get("count"), 1, 999_999, 1);
        if iid <= 0 {
            continue;
        }
        if let Some(e) = items.iter_mut().find(|e| e.0 == iid) {
            e.1 = (e.1 + cnt).min(999_999);
        } else {
            items.push((iid, cnt));
        }
    }
    json!({
        "enabled": raw.get("enabled").map(|v| v.as_bool().unwrap_or(v.as_i64().unwrap_or(0) != 0)).unwrap_or(false),
        "characterLevel": clamp(raw.get("characterLevel"), 1, 100, 36),
        "vipLevel": clamp(raw.get("vipLevel"), 0, 15, 6),
        "cash": clamp(raw.get("cash"), -1, 999_999_999, -1),
        "golden": clamp(raw.get("golden"), -1, 999_999_999, -1),
        "gift": clamp(raw.get("gift"), -1, 999_999_999, -1),
        "tankMode": tank_mode, "defaultTankLevel": clamp(raw.get("defaultTankLevel"), 0, 6, 0),
        "tanks": tanks, "skinMode": skin_mode, "skins": skins,
        "items": items.iter().map(|(i, c)| json!({"itemId": i, "count": c})).collect::<Vec<_>>(),
        "updatedAt": raw.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0),
    })
}

pub fn load_starter_config(conn: &Connection) -> Value {
    setting(conn, STARTER_KEY)
        .map(|v| normalize_starter_config(&v))
        .unwrap_or_else(default_starter_config)
}

fn build_tank_record(
    ident: u64,
    tank_id: i64,
    level: i64,
    strengthen: i64,
    template: &Value,
) -> Value {
    let mut base = template.as_object().cloned().unwrap_or_default();
    for (k, v) in [
        ("uuid", json!(format!("char-{}-tank-{}", ident, tank_id))),
        ("tank_id", json!(tank_id)),
        ("level", json!(level)),
        ("n_exp", json!(0)),
        ("ext_flag", json!(0)),
        ("stth_level", json!(strengthen)),
        ("stth_count", json!(0)),
        ("strengthen_level", json!(strengthen)),
        ("strengthen_count", json!(0)),
        ("exp", json!(0)),
        ("external_id", json!(0)),
        ("cont_type", json!(0)),
        ("halo_id", json!(0)),
        ("skin_frame_type", json!(0)),
        ("crystal_scheme_id", json!(0)),
        ("com_skill_id", json!(0)),
        ("war_count", json!(0)),
        ("week_war_count", json!(0)),
        ("battle_gains", json!(0)),
        ("own_time", json!(now())),
    ] {
        base.insert(k.into(), v);
    }
    Value::Object(base)
}

fn make_skin(item_id: i64, slot: i64) -> Value {
    let mut r = blank_item();
    r.insert("uuid".into(), json!(format!("skin-{}", hex32())));
    r.insert("template_id".into(), json!(item_id));
    r.insert("count".into(), json!(1));
    r.insert("create_time".into(), json!(now()));
    r.insert("slot_no".into(), json!(slot));
    Value::Object(r)
}

fn ported_starter_tanks(raw: &Value) -> Vec<Value> {
    raw["tanks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| {
            let id = t["tankId"].as_i64().unwrap_or(0);
            id > 0 && crate::engine::kits::is_ported(id)
        })
        .cloned()
        .collect()
}

fn grant_into_containers(
    conn: &Connection,
    containers: &mut Map<String, Value>,
    item_id: i64,
    count: i64,
) {
    let hit: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT nContType, iStackMax FROM client_ItemTemplate_table WHERE nItemId=?1",
            params![item_id.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    let (cont, stack) = if let Some((cont, stack)) = hit {
        let Some(cont) = cont.and_then(|c| c.parse::<i64>().ok()) else {
            return;
        };
        let stack = stack
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(1)
            .max(1);
        (cont, stack)
    } else if crate::player_loadout::CUSTOM_HALOS.contains(&(item_id as u32)) {
        (9i64, 1i64)
    } else {
        return;
    };
    let bag = containers
        .entry(cont.to_string())
        .or_insert_with(|| json!([]));
    let arr = bag.as_array_mut().expect("array");
    let mut left = count.max(1);
    let mut idx: Vec<usize> = (0..arr.len()).collect();
    idx.sort_by_key(|&i| arr[i].get("slot_no").and_then(|v| v.as_i64()).unwrap_or(0));
    for i in idx {
        let it = &mut arr[i];
        let c = it.get("count").and_then(|v| v.as_i64()).unwrap_or(0);
        if it.get("template_id").and_then(|v| v.as_i64()) == Some(item_id)
            && it.get("life_time").and_then(|v| v.as_i64()).unwrap_or(0) == 0
            && c > 0
            && c < stack
        {
            let take = left.min(stack - c);
            it["count"] = json!(c + take);
            left -= take;
            if left <= 0 {
                return;
            }
        }
    }
    let mut occupied: std::collections::HashSet<i64> = arr
        .iter()
        .map(|v| v.get("slot_no").and_then(|s| s.as_i64()).unwrap_or(0))
        .collect();
    while left > 0 {
        let slot = (0..32768).find(|i| !occupied.contains(i)).unwrap_or(0);
        let take = left.min(stack);
        let mut r = blank_item();
        r.insert("uuid".into(), json!(format!("starter-{}", hex32())));
        r.insert("template_id".into(), json!(item_id));
        r.insert("count".into(), json!(take));
        r.insert("create_time".into(), json!(now()));
        r.insert("slot_no".into(), json!(slot));
        arr.push(Value::Object(r));
        occupied.insert(slot);
        left -= take;
    }
}

/// `player_ops.apply_starter_config`.
pub fn apply_starter_config(
    conn: &Connection,
    ident: u64,
    state: &mut Map<String, Value>,
    records: &mut Vec<Value>,
    containers: &mut Map<String, Value>,
    currency: &mut [i64; 6],
    override_cfg: Option<&Value>,
) {
    let cfg = match override_cfg {
        Some(v) => normalize_starter_config(v),
        None => load_starter_config(conn),
    };
    if override_cfg.is_none() && !cfg["enabled"].as_bool().unwrap_or(false) {
        return;
    }
    let i = |k: &str| cfg[k].as_i64().unwrap_or(0);
    state.insert("level".into(), json!(i("characterLevel")));
    state.insert("vip_level".into(), json!(i("vipLevel")));
    if state.contains_key("exp") {
        state.insert("exp".into(), json!(0));
    }
    for (slot, k) in [(0usize, "cash"), (1, "golden"), (2, "gift")] {
        if i(k) >= 0 {
            currency[slot] = i(k);
        }
    }
    let sample = records.first().cloned().unwrap_or_else(|| json!({}));
    let tanks = ported_starter_tanks(&cfg);
    let ti = |t: &Value, k: &str| t[k].as_i64().unwrap_or(0);
    if cfg["tankMode"] == "custom" && !tanks.is_empty() {
        *records = tanks
            .iter()
            .map(|t| {
                build_tank_record(
                    ident,
                    ti(t, "tankId"),
                    ti(t, "level"),
                    ti(t, "strengthenLevel"),
                    &sample,
                )
            })
            .collect();
    } else {
        if i("defaultTankLevel") > 0 {
            for t in records.iter_mut() {
                t["level"] = json!(i("defaultTankLevel"));
                t["external_id"] = json!(0);
                t["skin_frame_type"] = json!(0);
            }
        }
        for t in &tanks {
            let tid = ti(t, "tankId");
            if let Some(rec) = records
                .iter_mut()
                .find(|r| r["tank_id"].as_i64() == Some(tid))
            {
                rec["level"] = json!(ti(t, "level"));
                rec["stth_level"] = json!(ti(t, "strengthenLevel"));
                rec["strengthen_level"] = json!(ti(t, "strengthenLevel"));
                rec["external_id"] = json!(0);
                rec["skin_frame_type"] = json!(0);
            } else {
                records.push(build_tank_record(
                    ident,
                    tid,
                    ti(t, "level"),
                    ti(t, "strengthenLevel"),
                    &sample,
                ));
            }
        }
    }
    if !records.is_empty() {
        let cur_tid = state.get("tank_id").and_then(|v| v.as_i64()).unwrap_or(0);
        let sel = records
            .iter()
            .find(|t| t["tank_id"].as_i64() == Some(cur_tid))
            .unwrap_or(&records[0])
            .clone();
        state.insert(
            "tank_id".into(),
            json!(sel["tank_id"].as_i64().unwrap_or(0)),
        );
        state.insert(
            "tank_level".into(),
            json!(sel["level"].as_i64().unwrap_or(1)),
        );
        state.insert(
            "tank_strength".into(),
            json!(sel
                .get("stth_level")
                .or_else(|| sel.get("strengthen_level"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0)),
        );
        state.insert(
            "tank_ext".into(),
            json!(sel.get("external_id").and_then(|v| v.as_i64()).unwrap_or(0)),
        );
        state.insert("selected_tank_uuid".into(), sel["uuid"].clone());
    }
    let skins: Vec<i64> = cfg["skins"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_i64()).collect())
        .unwrap_or_default();
    match cfg["skinMode"].as_str().unwrap_or("seed") {
        "none" => {
            containers.insert("6".into(), json!([]));
        }
        "custom" => {
            containers.insert(
                "6".into(),
                json!(skins
                    .iter()
                    .enumerate()
                    .map(|(i, s)| make_skin(*s, i as i64))
                    .collect::<Vec<_>>()),
            );
        }
        _ => {
            let bag = containers.entry("6").or_insert_with(|| json!([]));
            let arr = bag.as_array_mut().expect("array");
            let mut have: Vec<i64> = arr
                .iter()
                .filter_map(|it| it.get("template_id").and_then(|v| v.as_i64()))
                .collect();
            let mut occ: std::collections::HashSet<i64> = arr
                .iter()
                .filter_map(|it| it.get("slot_no").and_then(|v| v.as_i64()))
                .collect();
            for sid in skins {
                if have.contains(&sid) {
                    continue;
                }
                let slot = (0..32768).find(|i| !occ.contains(i)).unwrap_or(0);
                arr.push(make_skin(sid, slot));
                have.push(sid);
                occ.insert(slot);
            }
        }
    }
    for it in cfg["items"].as_array().cloned().unwrap_or_default() {
        grant_into_containers(conn, containers, ti(&it, "itemId"), ti(&it, "count"));
    }
}

fn next_profile_id(conn: &Connection) -> Result<u64, String> {
    let mut greatest: i64 = conn
        .query_row("SELECT COALESCE(MAX(profile_id),0) FROM worlds", [], |r| {
            r.get(0)
        })
        .map_err(|e| e.to_string())?;
    let has_deleted: bool = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='admin_account_deleted_v1'",
            [],
            |_| Ok(true),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(false);
    if has_deleted {
        let d: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(profile_id),0) FROM admin_account_deleted_v1",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        greatest = greatest.max(d);
    }
    if greatest >= 0xffff_ffff {
        return Err("Đã đạt giới hạn mã nhân vật; chưa tạo nhân vật mới.".into());
    }
    Ok(greatest as u64 + 1)
}

/// `account_lifecycle.blocked`: a soft-deleted username cannot get a character.
pub fn blocked(conn: &Connection, username: &str) -> bool {
    conn.query_row(
        "SELECT deleted FROM admin_account_deleted_v1 WHERE username=?1",
        params![username],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .ok()
    .flatten()
    .map_or(false, |d| d == 1)
}

pub(crate) fn mark_first_name_pending(conn: &Connection, pid: u64) -> Result<(), String> {
    conn.execute(
        "INSERT OR REPLACE INTO settings(name,value) VALUES(?1,'true')",
        [format!("first_name_pending:{pid}")],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// `characters.for_username`: returns the profile id, creating the character on first use.
pub fn for_username(conn: &Connection, username: &str) -> Result<u64, String> {
    if blocked(conn, username) {
        return Err("Tài khoản đã bị xóa. Liên hệ quản trị local.".into());
    }
    if let Some(pid) = conn
        .query_row(
            "SELECT profile_id FROM characters WHERE username=?1",
            params![username],
            |r| r.get::<_, i64>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    {
        return Ok(pid as u64);
    }
    let seed = setting(conn, "character_seed_v1")
        .ok_or_else(|| "Character migration has not been installed".to_string())?;
    let ident = next_profile_id(conn)?;
    let mut state = seed["state"].as_object().cloned().unwrap_or_default();
    for (k, v) in [
        ("char_id", json!(ident)),
        ("char_uuid", json!(format!("multiplayer-char-{}", ident))),
        ("name", json!(username)),
        ("room", Value::Null),
        ("battle", Value::Null),
        ("avatar", json!(ASH)),
        ("decorate_id", json!(0)),
        ("crystal_build", json!({})),
        ("military_build", json!({})),
        ("military_star", json!(0)),
        ("guild_build", json!({})),
        ("booster_build", json!({})),
        ("booster_attack", json!(0)),
    ] {
        state.insert(k.into(), v);
    }
    let mut records: Vec<Value> = seed["tanks"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|mut t| {
            let tid = t["tank_id"].as_i64().unwrap_or(0);
            for (k, v) in [
                ("uuid", json!(format!("char-{}-tank-{}", ident, tid))),
                ("crystal_scheme_id", json!(0)),
                ("com_skill_id", json!(0)),
                ("war_count", json!(0)),
                ("week_war_count", json!(0)),
                ("battle_gains", json!(0)),
            ] {
                t[k] = v;
            }
            t
        })
        .collect();
    let skins: Vec<Value> = seed["skins"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|mut it| {
            it["uuid"] = json!(format!("skin-{}", hex32()));
            it
        })
        .collect();
    let mut ash = blank_item();
    ash.insert("uuid".into(), json!(format!("starter-ash-{}", ident)));
    ash.insert("template_id".into(), json!(ASH));
    ash.insert("count".into(), json!(1));
    ash.insert("ext_flag".into(), json!(32));
    ash.insert("create_time".into(), json!(now()));
    let mut containers: Map<String, Value> =
        json!({"6": skins, "10": [], "2": [], "3": [], "4": [Value::Object(ash)], "7": []})
            .as_object()
            .cloned()
            .unwrap();
    let mut currency = [0i64; 6];
    if let Some(arr) = seed["currency"].as_array() {
        for (k, slot) in currency.iter_mut().enumerate() {
            *slot = arr.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
        }
    }
    apply_starter_config(
        conn,
        ident,
        &mut state,
        &mut records,
        &mut containers,
        &mut currency,
        None,
    );
    if records.is_empty() {
        return Err("Seed nhân vật không có tank.".into());
    }
    let cur_tid = state.get("tank_id").and_then(|v| v.as_i64()).unwrap_or(0);
    let sel = records
        .iter()
        .find(|t| t["tank_id"].as_i64() == Some(cur_tid))
        .unwrap_or(&records[0])
        .clone();
    state.insert("tank_id".into(), sel["tank_id"].clone());
    state.insert("selected_tank_uuid".into(), sel["uuid"].clone());
    conn.execute(
        "INSERT INTO worlds(profile_id,state) VALUES (?1,?2)",
        params![ident as i64, Value::Object(state).to_string()],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO characters VALUES (?1,?2)",
        params![ident as i64, username],
    )
    .map_err(|e| e.to_string())?;
    for (i, t) in records.iter().enumerate() {
        conn.execute(
            "INSERT INTO garage VALUES (?1,?2,?3,?4,?5)",
            params![
                ident as i64,
                i as i64,
                t["uuid"].as_str().unwrap_or(""),
                t["tank_id"].as_i64().unwrap_or(0),
                t.to_string()
            ],
        )
        .map_err(|e| e.to_string())?;
    }
    // military_rank.record_stars
    let stars: i64 = {
        let mut levels: std::collections::HashMap<i64, i64> = std::collections::HashMap::new();
        for t in &records {
            if t.get("cont_type").and_then(|v| v.as_i64()).unwrap_or(0) != 0 {
                continue;
            }
            let lv = t["level"].as_i64().unwrap_or(1).clamp(1, 6);
            let e = levels
                .entry(t["tank_id"].as_i64().unwrap_or(0))
                .or_insert(1);
            *e = (*e).max(lv);
        }
        levels.values().map(|l| l - 1).sum()
    };
    let _ = conn.execute(
        "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO NOTHING",
        params![
            format!("military_rank_achieved:{}", ident),
            json!({"stars": stars, "at_ns": now() as i128 * 1_000_000_000}).to_string()
        ],
    );
    let crystal = json!({"boards": {"1": {"name": "", "items": vec![0; 30]}, "2": {"name": "", "items": vec![0; 30]}}, "rolls": [0, 0]});
    let settings: [(String, Value); 4] = [
        (setting_key(ident, "inventory"), Value::Object(containers)),
        (
            setting_key(ident, "cosmetic_shop_profile"),
            json!({"avatar": ASH, "decorate": 0, "currency": currency}),
        ),
        (
            format!("starter_ash_v1:{}", ident),
            json!({"version": 1, "profile_id": ident, "item_id": ASH, "equipped": true, "added": true, "applied_at": now()}),
        ),
        (setting_key(ident, "crystal_profile"), crystal),
    ];
    for (k, v) in settings {
        conn.execute(
            "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
            params![k, v.to_string()],
        )
        .map_err(|e| e.to_string())?;
    }
    mark_first_name_pending(conn, ident)?;
    Ok(ident)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_config_only_seeds_ported_tanks() {
        let unported = [10000000i64, 99999999]
            .into_iter()
            .find(|id| !crate::engine::kits::is_ported(*id))
            .expect("fixture must include an unported id");
        let cfg = json!({
            "tanks": [
                {"tankId":10000001,"level":1},
                {"tankId":unported,"level":1}
            ]
        });
        let tanks = ported_starter_tanks(&cfg);
        assert_eq!(tanks.len(), 1);
        assert_eq!(tanks[0]["tankId"], 10000001);
    }

    #[test]
    fn new_character_copies_seed_and_applies_starter_config() {
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        if !src.is_file() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("bb_chars_{}.sqlite3", rand::random::<u32>()));
        std::fs::copy(&src, &tmp).unwrap();
        let conn = Connection::open(&tmp).unwrap();
        if setting(&conn, "character_seed_v1").is_none() {
            return;
        }
        let uname = format!("newbie_{}", rand::random::<u16>());
        conn.execute("INSERT INTO users VALUES (?1,'s','p',0)", params![uname])
            .unwrap();
        let pid = for_username(&conn, &uname).unwrap();
        assert_eq!(for_username(&conn, &uname).unwrap(), pid, "idempotent");
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM garage WHERE profile_id=?1",
                params![pid as i64],
                |r| r.get(0),
            )
            .unwrap();
        assert!(n >= 1);
        let w = crate::py_storage::read_wallet(&conn, pid).expect("wallet");
        let cfg = load_starter_config(&conn);
        if cfg["enabled"].as_bool() == Some(true) && cfg["cash"].as_i64().unwrap_or(-1) >= 0 {
            assert_eq!(w[0], cfg["cash"].as_i64().unwrap());
        }
        let inv = crate::py_storage::read_inventory(&conn, pid).expect("inventory");
        assert_eq!(inv["4"][0]["template_id"], ASH);
        assert!(crate::login_frames::build_s1016(&conn, pid).is_some());
    }
}
