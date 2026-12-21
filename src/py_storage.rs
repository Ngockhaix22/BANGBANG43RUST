//! Storage layouts of the original Python server (`server/storage.py`, `inventory.py`,
//! `cosmetic_shop.py`).
//!
//! The SQLite database is shared with the original layout, so the authoritative values are:
//! * wallet  → `settings[setting_key("cosmetic_shop_profile")].currency` (6 × i32:
//!   cash, golden, silver, honor, crystal, presentPoint)
//! * bag     → `settings[setting_key("inventory")]` = `{"2": [item...], "3": [...], ...}` with the
//!   12 native item fields (`inventory.FIELDS`) plus `uuid`
//!
//! `setting_key` keeps the bare name for the sandbox profile `30000791` and prefixes
//! `profile:{id}:` for every other profile (PERSONAL_SETTINGS).

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

pub const SANDBOX_PROFILE_ID: u64 = 30000791;
pub const WALLET_SETTING: &str = "cosmetic_shop_profile";
pub const INVENTORY_SETTING: &str = "inventory";
const STACK_MAX: i64 = 999_999;

pub fn setting_key(profile_id: u64, name: &str) -> String {
    if profile_id == SANDBOX_PROFILE_ID {
        name.to_string()
    } else {
        format!("profile:{}:{}", profile_id, name)
    }
}

fn get_json(conn: &Connection, key: &str) -> Option<Value> {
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

fn put_json(conn: &Connection, key: &str, value: &Value) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![key, value.to_string()],
    )
    .map(|_| ())
    .map_err(|e| format!("settings write failed: {}", e))
}

/// Wallet as `[cash, golden, silver, honor, crystal, presentPoint]`.
pub fn read_wallet(conn: &Connection, profile_id: u64) -> Option<[i64; 6]> {
    let v = get_json(conn, &setting_key(profile_id, WALLET_SETTING))?;
    let arr = v.get("currency")?.as_array()?;
    let mut out = [0i64; 6];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = arr.get(i).and_then(|x| x.as_i64()).unwrap_or(0);
    }
    Some(out)
}

/// Writes the wallet preserving `avatar` / `decorate` (cosmetic_shop profile fields).
pub fn write_wallet(conn: &Connection, profile_id: u64, cur: [i64; 6]) -> Result<(), String> {
    let key = setting_key(profile_id, WALLET_SETTING);
    let mut prof = get_json(conn, &key)
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({}));
    let clamped: Vec<i64> = cur.iter().map(|v| (*v).clamp(0, 2_000_000_000)).collect();
    let obj = prof.as_object_mut().expect("object");
    obj.insert("currency".into(), json!(clamped));
    obj.entry("avatar").or_insert(json!(0));
    obj.entry("decorate").or_insert(json!(0));
    put_json(conn, &key, &prof)
}

pub fn read_inventory(conn: &Connection, profile_id: u64) -> Option<Map<String, Value>> {
    get_json(conn, &setting_key(profile_id, INVENTORY_SETTING))?
        .as_object()
        .cloned()
}

pub fn write_inventory(
    conn: &Connection,
    profile_id: u64,
    containers: &Map<String, Value>,
) -> Result<(), String> {
    put_json(
        conn,
        &setting_key(profile_id, INVENTORY_SETTING),
        &Value::Object(containers.clone()),
    )
}

fn int(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(|x| x.as_i64()).unwrap_or(0)
}

/// Total count of `item_id` per container (only stacks with count > 0).
pub fn aggregate(containers: &Map<String, Value>) -> Vec<(u64, u32, i64)> {
    let mut out: Vec<(u64, u32, i64)> = Vec::new();
    let mut keys: Vec<&String> = containers.keys().collect();
    keys.sort_by_key(|k| k.parse::<u32>().unwrap_or(u32::MAX));
    for k in keys {
        let Ok(cont) = k.parse::<u32>() else { continue };
        let Some(items) = containers[k].as_array() else {
            continue;
        };
        for it in items {
            let tid = int(it, "template_id");
            let cnt = int(it, "count");
            if tid <= 0 || cnt <= 0 {
                continue;
            }
            if let Some(e) = out.iter_mut().find(|e| e.0 == tid as u64 && e.1 == cont) {
                e.2 += cnt;
            } else {
                out.push((tid as u64, cont, cnt));
            }
        }
    }
    out
}

/// `match_rewards._add_inventory_items` stacking: fill non-timed stacks, then new slots.
pub fn add_item(
    containers: &mut Map<String, Value>,
    item_id: u64,
    container: u32,
    qty: i64,
    uuid_prefix: &str,
) {
    if qty <= 0 {
        return;
    }
    let key = container.to_string();
    let items = containers.entry(key).or_insert_with(|| json!([]));
    if !items.is_array() {
        *items = json!([]);
    }
    let arr = items.as_array_mut().expect("array");
    let mut left = qty;
    for it in arr.iter_mut() {
        if int(it, "template_id") == item_id as i64
            && int(it, "life_time") == 0
            && int(it, "count") < STACK_MAX
        {
            let cur = int(it, "count");
            let take = left.min(STACK_MAX - cur);
            it["count"] = json!(cur + take);
            left -= take;
            if left <= 0 {
                return;
            }
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    while left > 0 {
        let occupied: std::collections::HashSet<i64> = arr
            .iter()
            .filter_map(|it| it.get("slot_no").and_then(|s| s.as_i64()))
            .collect();
        let mut slot = 0i64;
        while occupied.contains(&slot) {
            slot += 1;
        }
        let take = left.min(STACK_MAX);
        let rnd: u64 = rand::random();
        arr.push(json!({
            "template_id": item_id, "life_time": 0, "ext_flag": 1, "count": take,
            "level": 0, "up_level": 0, "exp": 0, "rank": 0, "up_cost": 0, "rank_cost": 0,
            "create_time": now, "slot_no": slot,
            "uuid": format!("{}-{}-{:012x}", uuid_prefix, item_id, rnd & 0xffff_ffff_ffff),
        }));
        left -= take;
    }
}

/// Convenience wrapper: reads inventory, adds `qty` of `item_id` into `container`, writes back.
pub fn add_item_to_container(
    conn: &Connection,
    profile_id: u64,
    container: u32,
    item_id: u64,
    qty: i64,
) -> Result<(), String> {
    if qty <= 0 {
        return Ok(());
    }
    let mut containers = read_inventory(conn, profile_id).unwrap_or_default();
    add_item(&mut containers, item_id, container, qty, "grant");
    write_inventory(conn, profile_id, &containers)
}

/// Items that must ALWAYS reside in container `2` (`VP` / Vật phẩm) — never in container `3` (`NGUYÊN LIỆU`).
pub fn must_be_vp_container(item_id: u64) -> bool {
    if item_id == crate::gacha::MYSTERY_TANK_EGG_ID as u64
        || item_id == crate::chill_event::CHILL_TICKET_ITEM_ID
    {
        return true;
    }
    crate::shop::ShopCatalog::shared()
        .raw_boxes
        .contains_key(&item_id.to_string())
}

/// Resolves the canonical inventory container (`2`=VP, `3`=NGUYÊN LIỆU, `4`=Avatar, `5`=Trợ thủ,
/// `6`=Skin, `7`=Phông nền, `9`=Hào quang, `10`=Pha lê) from `client_ItemTemplate_table`.
/// `must_be_vp_container` items (Mystery Egg, Spin Ticket, openable boxes) always stay in container `2`.
pub fn canonical_item_container(conn: &Connection, item_id: u64, fallback: u32) -> u32 {
    if item_id == 0 {
        return fallback;
    }
    if crate::player_loadout::CUSTOM_HALOS.contains(&(item_id as u32)) {
        return 9;
    }
    if must_be_vp_container(item_id) {
        return 2;
    }
    if item_id == crate::tank_skins::SKIN_TICKET_SSS_ID as u64 {
        return 3;
    }
    conn.query_row(
        "SELECT CAST(nContType AS INTEGER) FROM client_ItemTemplate_table WHERE nItemId = ?1 ORDER BY _ordinal DESC LIMIT 1",
        rusqlite::params![item_id.to_string()],
        |r| r.get::<_, i64>(0),
    )
    .ok()
    .filter(|&c| matches!(c, 1..=10))
    .map(|c| c as u32)
    .unwrap_or(fallback)
}

/// Moves any openable eggs/boxes or tickets accidentally placed in container `"3"` (`NGUYÊN LIỆU`)
/// into container `"2"` (`VP`) in-place. Returns `true` if anything moved.
pub fn normalize_misplaced_in_map(containers: &mut Map<String, Value>) -> bool {
    let mut moved: Vec<(u64, i64)> = Vec::new();
    if let Some(arr) = containers.get_mut("3").and_then(|v| v.as_array_mut()) {
        arr.retain(|it| {
            let tid = int(it, "template_id").max(0) as u64;
            let cnt = int(it, "count");
            if cnt > 0 && must_be_vp_container(tid) {
                moved.push((tid, cnt));
                false
            } else {
                true
            }
        });
    }
    if moved.is_empty() {
        return false;
    }
    for (tid, cnt) in moved {
        add_item(containers, tid, 2, cnt, "migrate");
    }
    true
}

/// Bidirectional auto-heal using `client_ItemTemplate_table`:
/// - Moves openable eggs/boxes/tickets accidentally placed in `"3"` (`NGUYÊN LIỆU`) -> `"2"` (`VP`).
/// - Moves tank/booster upgrade materials (`nContType = 3`, e.g. armor shards, gems, booster chips/crystals/stones)
///   accidentally placed in `"2"` (`VP`) -> `"3"` (`NGUYÊN LIỆU`) so Tank & Booster upgrades work properly.
/// Zero DB writes when already clean.
pub fn normalize_misplaced_bag_items(conn: &Connection, profile_id: u64) -> Result<bool, String> {
    let Some(mut containers) = read_inventory(conn, profile_id) else {
        return Ok(false);
    };
    let mut changed = normalize_misplaced_in_map(&mut containers);
    let mut moved_to_mat: Vec<(u64, i64)> = Vec::new();
    if let Some(arr) = containers.get_mut("2").and_then(|v| v.as_array_mut()) {
        arr.retain(|it| {
            let tid = int(it, "template_id").max(0) as u64;
            let cnt = int(it, "count");
            if cnt > 0 && !must_be_vp_container(tid) && canonical_item_container(conn, tid, 2) == 3
            {
                moved_to_mat.push((tid, cnt));
                false
            } else {
                true
            }
        });
    }
    if !moved_to_mat.is_empty() {
        for (tid, cnt) in moved_to_mat {
            add_item(&mut containers, tid, 3, cnt, "migrate-mat");
        }
        changed = true;
    }
    if !changed {
        return Ok(false);
    }
    write_inventory(conn, profile_id, &containers)?;
    Ok(true)
}

/// Total quantity of `item_id` across all containers (or a specific container).
pub fn count_item(conn: &Connection, profile_id: u64, item_id: u64, container: Option<u32>) -> i64 {
    let Some(containers) = read_inventory(conn, profile_id) else {
        return 0;
    };
    aggregate(&containers)
        .iter()
        .filter(|e| e.0 == item_id && container.map_or(true, |c| c == e.1))
        .map(|e| e.2)
        .sum()
}

/// Removes `qty` of `item_id` (any container when `container` is None). Empty stacks are dropped.
pub fn remove_item(
    containers: &mut Map<String, Value>,
    item_id: u64,
    container: Option<u32>,
    qty: i64,
) -> Result<(), String> {
    let total: i64 = aggregate(containers)
        .iter()
        .filter(|e| e.0 == item_id && container.map_or(true, |c| c == e.1))
        .map(|e| e.2)
        .sum();
    if total < qty {
        let nm = crate::admin_center::resolve_item_name(None, item_id);
        return Err(format!("Không đủ {} (cần {}, có {}).", nm, qty, total));
    }
    let mut left = qty;
    for (k, items) in containers.iter_mut() {
        if let Some(c) = container {
            if k != &c.to_string() {
                continue;
            }
        }
        let Some(arr) = items.as_array_mut() else {
            continue;
        };
        for it in arr.iter_mut() {
            if left <= 0 {
                break;
            }
            if int(it, "template_id") == item_id as i64 {
                let cur = int(it, "count");
                let take = cur.min(left);
                it["count"] = json!(cur - take);
                left -= take;
            }
        }
        arr.retain(|it| int(it, "count") > 0);
    }
    Ok(())
}

/// Reconciles the bag so each `(item, container)` total equals `targets` (used by callers that
/// still work on aggregated item counts).
pub fn reconcile(containers: &mut Map<String, Value>, targets: &[(u64, u32, i64)]) {
    let current = aggregate(containers);
    for &(item, cont, want) in targets {
        let have = current
            .iter()
            .find(|e| e.0 == item && e.1 == cont)
            .map(|e| e.2)
            .unwrap_or(0);
        if want > have {
            add_item(containers, item, cont, want - have, "grant");
        } else if want < have {
            let _ = remove_item(containers, item, Some(cont), have - want);
        }
    }
    for &(item, cont, have) in &current {
        if !targets.iter().any(|t| t.0 == item && t.1 == cont) {
            let _ = remove_item(containers, item, Some(cont), have);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallet_and_inventory_roundtrip_python_layout() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute(
            "CREATE TABLE settings (name TEXT PRIMARY KEY,value TEXT NOT NULL)",
            [],
        )
        .unwrap();
        assert_eq!(setting_key(SANDBOX_PROFILE_ID, "inventory"), "inventory");
        assert_eq!(setting_key(7, "inventory"), "profile:7:inventory");
        conn.execute(
            "INSERT INTO settings VALUES('profile:7:cosmetic_shop_profile','{\"avatar\":5,\"decorate\":6,\"currency\":[10,20,30,0,0,0]}')",
            [],
        )
        .unwrap();
        assert_eq!(read_wallet(&conn, 7), Some([10, 20, 30, 0, 0, 0]));
        write_wallet(&conn, 7, [11, 20, 30, 0, 0, 0]).unwrap();
        let raw: String = conn
            .query_row(
                "SELECT value FROM settings WHERE name='profile:7:cosmetic_shop_profile'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let v: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v["avatar"], 5);
        assert_eq!(v["currency"][0], 11);

        let mut inv = Map::new();
        add_item(&mut inv, 3000006, 3, 25, "t");
        add_item(&mut inv, 3000006, 3, 5, "t");
        add_item(&mut inv, 2005018, 2, 1, "t");
        assert_eq!(inv["3"].as_array().unwrap().len(), 1);
        assert_eq!(inv["3"][0]["count"], 30);
        remove_item(&mut inv, 3000006, None, 10).unwrap();
        assert!(remove_item(&mut inv, 3000006, None, 100).is_err());
        reconcile(&mut inv, &[(3000006, 3, 20), (2005018, 2, 3)]);
        assert_eq!(aggregate(&inv), vec![(2005018, 2, 3), (3000006, 3, 20)]);
        write_inventory(&conn, 7, &inv).unwrap();
        assert_eq!(read_inventory(&conn, 7).unwrap(), inv);
    }

    #[test]
    fn normalize_misplaced_bag_items_sorts_materials_to_3_and_eggs_to_2() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute(
            "CREATE TABLE settings (name TEXT PRIMARY KEY, value TEXT NOT NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "CREATE TABLE client_ItemTemplate_table (_ordinal INTEGER, nItemId TEXT, nContType TEXT)",
            [],
        )
        .unwrap();
        for (ord, id, ct) in [
            (1, "3000001", "3"), // tank armor shard
            (2, "3000006", "3"), // volfram lv6
            (3, "3700001", "3"), // booster EXP chip
            (4, "3800001", "3"), // booster crystal
            (5, "3900001", "3"), // booster rate fluid
            (6, "4000001", "3"), // booster aptitude stone
            (7, "8000006", "2"), // pve sweep ticket (VP)
            (8, "2003171", "3"), // spin ticket -> forced VP by must_be_vp_container
        ] {
            conn.execute(
                "INSERT INTO client_ItemTemplate_table VALUES(?1, ?2, ?3)",
                rusqlite::params![ord, id, ct],
            )
            .unwrap();
        }
        // Misplace materials into container 2 (VP) and eggs/tickets into container 3 (NGUYÊN LIỆU)
        let mut inv = Map::new();
        add_item(&mut inv, 3000001, 2, 100, "bug");
        add_item(&mut inv, 3000006, 2, 50, "bug");
        add_item(&mut inv, 3700001, 2, 20, "bug");
        add_item(&mut inv, 3800001, 2, 15, "bug");
        add_item(&mut inv, 3900001, 2, 10, "bug");
        add_item(&mut inv, 4000001, 2, 5, "bug");
        add_item(&mut inv, 8000006, 2, 7, "ok");
        add_item(&mut inv, crate::gacha::MYSTERY_TANK_EGG_ID as u64, 3, 2, "bug");
        add_item(&mut inv, crate::chill_event::CHILL_TICKET_ITEM_ID, 3, 4, "bug");
        write_inventory(&conn, 42, &inv).unwrap();

        assert!(normalize_misplaced_bag_items(&conn, 42).unwrap());
        // Must be strictly idempotent on second run (zero ping-pong)
        assert!(!normalize_misplaced_bag_items(&conn, 42).unwrap());

        assert_eq!(count_item(&conn, 42, 3000001, Some(3)), 100);
        assert_eq!(count_item(&conn, 42, 3000001, Some(2)), 0);
        assert_eq!(count_item(&conn, 42, 3000006, Some(3)), 50);
        assert_eq!(count_item(&conn, 42, 3700001, Some(3)), 20);
        assert_eq!(count_item(&conn, 42, 3800001, Some(3)), 15);
        assert_eq!(count_item(&conn, 42, 3900001, Some(3)), 10);
        assert_eq!(count_item(&conn, 42, 4000001, Some(3)), 5);
        assert_eq!(count_item(&conn, 42, 8000006, Some(2)), 7);
        assert_eq!(
            count_item(&conn, 42, crate::gacha::MYSTERY_TANK_EGG_ID as u64, Some(2)),
            2
        );
        assert_eq!(
            count_item(&conn, 42, crate::chill_event::CHILL_TICKET_ITEM_ID, Some(2)),
            4
        );
    }
}
