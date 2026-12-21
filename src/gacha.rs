//! Real Egg / Box Gacha opening engine (`shop_boxes.py` + `normal_shop.py` `open_box`).
//! Loads authentic `boxes` definitions from `fixtures/bangbang_ref/server/normal_shop_catalog.json`,
//! deducts boxes atomically from SQLite `inventory`, rolls 10% main / 90% material (or fixed) pools,
//! and grants won tanks into `garage`, items into `inventory`, and currency into `worlds.state`.

use crate::db::{CurrencyState, DbStore};
use crate::shop::ShopCatalog;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxGrant {
    pub kind: String, // "tank", "item", "currency"
    pub id: serde_json::Value,
    pub quantity: i64,
    pub rare: bool,
    pub duplicate_to_item: bool,
    #[serde(default)]
    pub container: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenBoxReceipt {
    pub box_item_id: u32,
    pub opened_qty: u32,
    pub remaining_boxes: i32,
    pub grants: Vec<BoxGrant>,
    pub unlocked_tanks: Vec<u32>,
    pub currency: CurrencyState,
    #[serde(default)]
    pub touched_containers: Vec<u32>,
}

fn validate_tank_rewards<'a>(
    pools: impl IntoIterator<Item = &'a [serde_json::Value]>,
) -> Result<(), String> {
    for pool in pools {
        for reward in pool {
            if reward.get("kind").and_then(|v| v.as_str()) == Some("tank") {
                let tank_id = reward.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                if tank_id > 0 && !crate::engine::kits::is_ported(tank_id as i64) {
                    let tname = reward
                        .get("name")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| crate::db::DbStore::tank_display_name(tank_id as u32));
                    return Err(format!(
                        "Hộp này có phần thưởng tank {} chưa được mở; chưa trừ hộp.",
                        tname
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Appends `qty` individual, non-stacked booster pets (`level=1, rank=1, count=1`) into `py_storage` container `"5"`.
pub fn add_booster_to_py_inv(
    containers: &mut serde_json::Map<String, serde_json::Value>,
    template_id: u32,
    qty: i32,
) {
    let key = "5".to_string();
    let arr = containers
        .entry(key)
        .or_insert_with(|| serde_json::Value::Array(Vec::new()));
    if !arr.is_array() {
        *arr = serde_json::Value::Array(Vec::new());
    }
    let list = arr.as_array_mut().unwrap();
    let mut used: std::collections::HashSet<i64> = list
        .iter()
        .filter_map(|v| v.get("slot_no").and_then(|s| s.as_i64()))
        .collect();
    let now_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as u32;
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    for i in 0..qty.max(1) {
        let mut slot = 0i64;
        while used.contains(&slot) {
            slot += 1;
        }
        used.insert(slot);
        let uuid = format!("booster-{}-{}-{}-{}", template_id, now_s, now_ns, i);
        list.push(serde_json::json!({
            "uuid": uuid,
            "template_id": template_id,
            "life_time": 0,
            "ext_flag": 1,
            "count": 1,
            "level": 1,
            "up_level": 0,
            "exp": 0,
            "rank": 1,
            "up_cost": 0,
            "rank_cost": 0,
            "create_time": now_s,
            "slot_no": slot,
        }));
    }
}

/// Atomically adds `qty` of an item (e.g., a Tank Egg / Box) into `inventory` (container 2).
pub fn grant_inventory_item(
    db: &DbStore,
    profile_id: u64,
    container: u32,
    template_id: u32,
    qty: i32,
) -> Result<i32, String> {
    if qty <= 0 {
        return Err("Số lượng vật phẩm phải > 0.".to_string());
    }
    db.with_conn_mut(|conn| {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let new_count = grant_inventory_item_tx(&tx, profile_id, container, template_id, qty)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(new_count)
    })
}

fn grant_inventory_item_tx(
    tx: &rusqlite::Transaction<'_>,
    profile_id: u64,
    container: u32,
    template_id: u32,
    qty: i32,
) -> Result<i32, String> {
    if let Some(mut inv) = crate::py_storage::read_inventory(tx, profile_id) {
        crate::py_storage::add_item(&mut inv, template_id as u64, container, qty as i64, "gacha");
        crate::py_storage::write_inventory(tx, profile_id, &inv)?;
        let total: i64 = crate::py_storage::aggregate(&inv)
            .iter()
            .filter(|e| e.0 == template_id as u64 && e.1 == container)
            .map(|e| e.2)
            .sum();
        return Ok(total as i32);
    }

    let existing: Option<(i64, String, String)> = {
        let mut stmt = tx
            .prepare("SELECT slot_no, uuid, data FROM inventory WHERE profile_id = ?1 AND container = ?2 ORDER BY slot_no ASC")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![profile_id as i64, container as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut found = None;
        for row in rows.flatten() {
            let v: serde_json::Value =
                serde_json::from_str(&row.2).unwrap_or_else(|_| serde_json::json!({}));
            let tid = v
                .get("template_id")
                .or_else(|| v.get("item_id"))
                .and_then(|x| x.as_u64())
                .unwrap_or(0) as u32;
            if tid == template_id {
                found = Some(row);
                break;
            }
        }
        found
    };

    if let Some((slot_no, uuid, data_str)) = existing {
        let mut v: serde_json::Value =
            serde_json::from_str(&data_str).unwrap_or_else(|_| serde_json::json!({}));
        let prev = v.get("count").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
        let next = prev.saturating_add(qty);
        if let Some(obj) = v.as_object_mut() {
            obj.insert("count".to_string(), serde_json::json!(next));
            obj.insert("template_id".to_string(), serde_json::json!(template_id));
        }
        tx.execute(
            "UPDATE inventory SET data = ?1 WHERE profile_id = ?2 AND container = ?3 AND slot_no = ?4 AND uuid = ?5",
            params![v.to_string(), profile_id as i64, container as i64, slot_no, uuid],
        )
        .map_err(|e| e.to_string())?;
        Ok(next)
    } else {
        let max_slot: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(slot_no), -1) FROM inventory WHERE profile_id = ?1 AND container = ?2",
                params![profile_id as i64, container as i64],
                |r| r.get(0),
            )
            .unwrap_or(-1);
        let slot_no = max_slot + 1;
        let uuid = format!("item-{}-{}-{}", profile_id, template_id, slot_no);
        let now_s = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as u32;
        let data = serde_json::json!({
            "uuid": uuid,
            "template_id": template_id,
            "count": qty,
            "level": 1,
            "create_time": now_s,
            "slot_no": slot_no,
        })
        .to_string();
        tx.execute(
            "INSERT INTO inventory(profile_id, container, slot_no, uuid, data) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![profile_id as i64, container as i64, slot_no, uuid, data],
        )
        .map_err(|e| e.to_string())?;
        Ok(qty)
    }
}

pub const MYSTERY_TANK_EGG_ID: u32 = 2_019_999;
pub const MYSTERY_TANK_EGG_SETTING_KEY: &str = "admin_mystery_tank_egg_pool";
pub const MYSTERY_TANK_EGG_ICON_URL: &str = "/html5/assets_fvn/icons/mystery_tank_egg.png";
pub const MYSTERY_TANK_EGG_ICON_SHA256: &str =
    "b2f8f00ab3afe9bea22157f7b175861967bc5d1a68a343d64073f4967637074b";

#[derive(Debug, Clone)]
pub struct TankEggEntry {
    pub egg_id: u32,
    pub name: String,
    pub tank_id: u32,
    pub ported: bool,
}

/// Lists every Tank Egg defined in `ShopCatalog::raw_boxes` (boxes whose reward pool contains a tank).
pub fn all_tank_egg_entries() -> Vec<TankEggEntry> {
    let shop = ShopCatalog::shared();
    let mut out = Vec::new();
    for (k, bval) in &shop.raw_boxes {
        let Ok(egg_id) = k.parse::<u32>() else {
            continue;
        };
        if egg_id == MYSTERY_TANK_EGG_ID {
            continue;
        }
        let tank_id = bval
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
                if rw.get("kind").and_then(|x| x.as_str()) == Some("tank") {
                    rw.get("id").and_then(|x| x.as_u64()).map(|id| id as u32)
                } else {
                    None
                }
            })
            .unwrap_or(0);
        if tank_id == 0 {
            continue;
        }
        let name = bval
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| format!("Trứng Tank #{}", egg_id));
        out.push(TankEggEntry {
            egg_id,
            name,
            tank_id,
            ported: crate::engine::kits::is_ported(tank_id as i64),
        });
    }
    out.sort_by_key(|e| e.egg_id);
    out
}

/// Default pool for `Trứng Tank Ngẫu Nhiên`: all Tank Eggs whose reward tank is ported.
pub fn default_mystery_egg_pool() -> Vec<u32> {
    let entries = all_tank_egg_entries();
    let ported: Vec<u32> = entries
        .iter()
        .filter(|e| e.ported)
        .map(|e| e.egg_id)
        .collect();
    if !ported.is_empty() {
        ported
    } else {
        entries.into_iter().map(|e| e.egg_id).collect()
    }
}

/// Reads the Admin-configured list of Tank Egg IDs inside `Trứng Tank Ngẫu Nhiên` (`2019999`).
pub fn load_mystery_egg_pool(db: &DbStore) -> Vec<u32> {
    let shop = ShopCatalog::shared();
    if let Ok(Some(raw)) = db.get_setting(MYSTERY_TANK_EGG_SETTING_KEY) {
        if let Ok(ids) = serde_json::from_str::<Vec<u32>>(&raw) {
            let mut clean: Vec<u32> = Vec::new();
            for id in ids {
                if id != MYSTERY_TANK_EGG_ID
                    && shop.raw_boxes.contains_key(&id.to_string())
                    && !clean.contains(&id)
                {
                    clean.push(id);
                }
            }
            if !clean.is_empty() {
                return clean;
            }
        }
    }
    default_mystery_egg_pool()
}

/// Saves the Admin-configured list of Tank Egg IDs inside `Trứng Tank Ngẫu Nhiên` (`2019999`).
pub fn save_mystery_egg_pool(db: &DbStore, egg_ids: &[u32]) -> Result<Vec<u32>, String> {
    let shop = ShopCatalog::shared();
    let mut clean: Vec<u32> = Vec::new();
    for &id in egg_ids {
        if id != MYSTERY_TANK_EGG_ID
            && shop.raw_boxes.contains_key(&id.to_string())
            && !clean.contains(&id)
        {
            clean.push(id);
        }
    }
    if clean.is_empty() {
        return Err(
            "Cần chọn ít nhất 1 quả Trứng Tank hợp lệ cho danh sách ngẫu nhiên.".to_string(),
        );
    }
    let json_str = serde_json::to_string(&clean).map_err(|e| e.to_string())?;
    db.set_setting(MYSTERY_TANK_EGG_SETTING_KEY, &json_str)?;
    Ok(clean)
}

/// Builds the live box definition for `Trứng Tank Ngẫu Nhiên` (`2019999`) matching `validateNormalShopCatalog`.
pub fn build_mystery_egg_box_def(db: Option<&DbStore>) -> serde_json::Value {
    let shop = ShopCatalog::shared();
    let pool = db
        .map(load_mystery_egg_pool)
        .unwrap_or_else(default_mystery_egg_pool);
    let mut rewards: Vec<serde_json::Value> = pool
        .iter()
        .map(|&eid| {
            let ename = shop
                .raw_boxes
                .get(&eid.to_string())
                .and_then(|b| b.get("name").and_then(|v| v.as_str()))
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| format!("Trứng Tank #{}", eid));
            serde_json::json!({
                "kind": "item",
                "id": eid,
                "name": ename,
                "quantity": 1,
                "container": 2,
            })
        })
        .collect();
    if rewards.is_empty() {
        rewards.push(serde_json::json!({
            "kind": "item",
            "id": 2009308u32,
            "name": "Trứng Giao Long",
            "quantity": 1,
            "container": 2,
        }));
    }
    serde_json::json!({
        "itemId": MYSTERY_TANK_EGG_ID,
        "name": "Trứng Tank Ngẫu Nhiên",
        "description": format!(
            "Mở nhận ngẫu nhiên 1 quả Trứng Tank trong {} loại đang mở (cấu hình trong Admin).",
            rewards.len()
        ),
        "mode": "fixed",
        "duplicate_policy": "Nhận ngẫu nhiên 1 quả Trứng Tank trong danh sách sự kiện đang mở.",
        "fixed_rewards": rewards,
    })
}

/// Atomically opens `qty` (1..=50) of `box_item_id` from container 2 (`inventory`),
/// rolls the authentic `normal_shop_catalog.json` `boxes` pool (`10% main / 90% material` or `fixed`),
/// and grants won tanks into `garage`, items into `inventory`, and currency into `worlds.state`.

/// Rewards of the "5%" bonus slice of a tank egg, as written in every egg's description:
/// 10.000 Xu Bạc, 50 Topaz, 50 Mảnh Sắt, 5 Thủy Tinh Moonlight or 5 Thạch Anh Mặt Trời.
fn tank_egg_bonus_rewards() -> Vec<serde_json::Value> {
    vec![
        serde_json::json!({"kind": "currency", "id": "golden", "quantity": 10000, "name": "Xu Bạc"}),
        serde_json::json!({"kind": "item", "id": 3000051, "quantity": 50, "name": "Topaz"}),
        serde_json::json!({"kind": "item", "id": 3000001, "quantity": 50, "name": "Mảnh Sắt"}),
        serde_json::json!({"kind": "item", "id": 3000147, "quantity": 5, "name": "Thủy Tinh Moonlight"}),
        serde_json::json!({"kind": "item", "id": 3000148, "quantity": 5, "name": "Thạch Anh Mặt Trời"}),
    ]
}

/// A per-tank egg ("Trứng của Tank …" item, nType 27/69, `iReuseD` = tank) whose tank has a ported
/// kit, with that tank's shard item (nType 26, `iReuseB` = tank). Its rule comes from the egg's
/// own description: 90% 1–5 shards, 5% the tank Lv.1, 5% one bonus reward.
pub fn tank_egg_box_def(db: &DbStore, item_id: u32) -> Option<serde_json::Value> {
    db.with_conn(|c| {
        let row: Option<(String, String)> = c
            .query_row(
                "SELECT COALESCE(szName,''), COALESCE(iReuseD,'') FROM client_ItemTemplate_table
                 WHERE nItemId = ?1 AND nType IN ('27','69') AND szDesc LIKE 'Trứng của Tank%' LIMIT 1",
                [item_id.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        let Some((name, tank_raw)) = row else { return Ok(None) };
        let Ok(tank_id) = tank_raw.trim().parse::<u32>() else { return Ok(None) };
        if !crate::engine::kits::is_ported(tank_id as i64) {
            return Ok(None);
        }
        let shard: Option<(String, String)> = c
            .query_row(
                "SELECT nItemId, COALESCE(szName,'') FROM client_ItemTemplate_table
                 WHERE nType = '26' AND iReuseB = ?1 ORDER BY CAST(nItemId AS INTEGER) LIMIT 1",
                [tank_id.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        let Some((shard_raw, shard_name)) = shard else { return Ok(None) };
        let Ok(shard_id) = shard_raw.trim().parse::<u32>() else { return Ok(None) };
        let mut materials = vec![serde_json::json!({
            "kind": "item", "id": shard_id, "quantity": 1, "max_quantity": 5,
            "name": format!("{} (1–5)", shard_name), "container": 3,
        })];
        materials.extend(tank_egg_bonus_rewards());
        Ok(Some(serde_json::json!({
            "itemId": item_id,
            "name": name,
            "mode": "tank_egg",
            "main_percent": 5,
            "material_percent": 95,
            "main_rewards": [{"kind": "tank", "id": tank_id, "quantity": 1}],
            "material_rewards": materials,
            "shard_id": shard_id,
            "duplicate_policy": "Trùng tank quy đổi thành thẻ tank trong túi.",
        })))
    })
    .ok()
    .flatten()
}

/// Client-facing `boxes` entries for every ported tank egg, in the only random shape the native
/// shop UI accepts (`mode: random`, 10/90, numeric-id rewards) so the bag shows "Mở hộp".
/// The server still rolls the real tank-egg rule (`tank_egg_box_def`).
pub fn tank_egg_client_boxes(db: &DbStore) -> Vec<(String, serde_json::Value)> {
    let ids: Vec<u32> = db
        .with_conn(|c| {
            let mut st = c
                .prepare("SELECT nItemId FROM client_ItemTemplate_table WHERE nType IN ('27','69') AND szDesc LIKE 'Trứng của Tank%'")
                .map_err(|e| e.to_string())?;
            let v = st
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?
                .flatten()
                .filter_map(|s| s.trim().parse::<u32>().ok())
                .collect();
            Ok(v)
        })
        .unwrap_or_default();
    ids.into_iter()
        .filter_map(|id| {
            let def = tank_egg_box_def(db, id)?;
            let materials: Vec<serde_json::Value> = def["material_rewards"]
                .as_array()
                .map(|a| a.iter().filter(|r| r["id"].as_u64().is_some()).cloned().collect())
                .unwrap_or_default();
            Some((
                id.to_string(),
                serde_json::json!({
                    "itemId": id,
                    "name": def["name"],
                    "mode": "random",
                    "main_percent": 10,
                    "material_percent": 90,
                    "main_rewards": def["main_rewards"],
                    "material_rewards": materials,
                    "duplicate_policy": def["duplicate_policy"],
                }),
            ))
        })
        .collect()
}

pub fn open_box_atomic(
    db: &DbStore,
    profile_id: u64,
    box_item_id: u32,
    qty: u32,
    deterministic_seed: Option<u64>,
) -> Result<OpenBoxReceipt, String> {
    if !(1..=50).contains(&qty) {
        return Err("Số lượng mở hộp cần từ 1 đến 50.".to_string());
    }
    let is_mystery_egg = box_item_id == MYSTERY_TANK_EGG_ID;
    let mystery_pool: Vec<u32> = if is_mystery_egg {
        let p = load_mystery_egg_pool(db);
        if p.is_empty() {
            return Err(
                "Trứng Tank Ngẫu Nhiên chưa có trứng nào trong danh sách Admin.".to_string(),
            );
        }
        p
    } else {
        Vec::new()
    };
    let shop = ShopCatalog::shared();
    let mystery_def_owned = if is_mystery_egg {
        Some(build_mystery_egg_box_def(Some(db)))
    } else {
        None
    };
    let tank_egg_owned = if is_mystery_egg {
        None
    } else {
        tank_egg_box_def(db, box_item_id)
    };
    let box_def = if let Some(ref mdef) = mystery_def_owned {
        mdef
    } else if let Some(ref tdef) = tank_egg_owned {
        tdef
    } else {
        shop.raw_boxes
            .get(&box_item_id.to_string())
            .ok_or_else(|| {
                let bname = db
                    .with_conn(|c| {
                        Ok(c.query_row(
                            "SELECT szName FROM client_ItemTemplate_table WHERE nItemId = ?1 LIMIT 1",
                            [box_item_id.to_string()],
                            |r| r.get::<_, String>(0),
                        )
                        .ok())
                    })
                    .ok()
                    .flatten()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "Vật phẩm này".to_string());
                format!("{} chưa có cấu hình phần thưởng.", bname)
            })?
    };

    let box_mode_ov = db
        .get_setting("admin_box_mode_overrides")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| {
            v.get(&box_item_id.to_string())
                .and_then(|m| m.as_str())
                .map(|s| s.to_string())
        });
    let mode = box_mode_ov.as_deref().unwrap_or_else(|| {
        box_def
            .get("mode")
            .and_then(|x| x.as_str())
            .unwrap_or("random")
    });
    let main_pct = box_def
        .get("main_percent")
        .and_then(|x| x.as_u64())
        .unwrap_or(10);
    let main_pool = box_def
        .get("main_rewards")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mat_pool = box_def
        .get("material_rewards")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let fixed_pool = box_def
        .get("fixed_rewards")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();

    // Do not consume a box whose configured outcome could unlock an
    // unported tank. This keeps the purchase atomic and leaves the box intact
    // until its reward pool is corrected.
    validate_tank_rewards([
        main_pool.as_slice(),
        mat_pool.as_slice(),
        fixed_pool.as_slice(),
    ])?;

    let mut rng_state = deterministic_seed.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
            ^ (profile_id.wrapping_mul(0x9e37_79b9_7f4a_7c15))
    });
    let mut next_u64 = || -> u64 {
        // xorshift64*
        rng_state ^= rng_state >> 12;
        rng_state ^= rng_state << 25;
        rng_state ^= rng_state >> 27;
        rng_state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    };

    db.with_conn_mut(|conn| {
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        // 1. Verify and deduct `qty` boxes from inventory container 2.
        // Prefer canonical Python `py_storage` (`settings[profile:{id}:inventory]`), falling back
        // to the legacy `inventory` SQL table only when `py_storage` has no entry yet.
        let remaining_boxes: i32 = if let Some(mut inv) = crate::py_storage::read_inventory(&tx, profile_id) {
            // Auto-heal any eggs/boxes previously placed in container 3 (Nguyên liệu) into container 2 (VP)
            let _ = crate::py_storage::normalize_misplaced_in_map(&mut inv);
            let total_boxes: i64 = crate::py_storage::aggregate(&inv)
                .iter()
                .filter(|e| e.0 == box_item_id as u64 && e.1 == 2)
                .map(|e| e.2)
                .sum();
            if total_boxes < qty as i64 {
                return Err("Không đủ số lượng Trứng/Hộp trong Túi để mở.".to_string());
            }
            crate::py_storage::remove_item(&mut inv, box_item_id as u64, Some(2), qty as i64)
                .map_err(|_| "Không đủ số lượng Trứng/Hộp trong Túi để mở.".to_string())?;
            crate::py_storage::write_inventory(&tx, profile_id, &inv)?;
            (total_boxes - qty as i64) as i32
        } else {
            let box_slot: Option<(i64, String, String, i32)> = {
                let mut stmt = tx
                    .prepare("SELECT slot_no, uuid, data FROM inventory WHERE profile_id = ?1 AND container = 2 ORDER BY slot_no ASC")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![profile_id as i64], |r| {
                        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
                    })
                    .map_err(|e| e.to_string())?;
                let mut found = None;
                for (slot_no, uuid, data_str) in rows.flatten() {
                    let v: serde_json::Value =
                        serde_json::from_str(&data_str).unwrap_or_else(|_| serde_json::json!({}));
                    let tid = v
                        .get("template_id")
                        .or_else(|| v.get("item_id"))
                        .and_then(|x| x.as_u64())
                        .unwrap_or(0) as u32;
                    let cnt = v.get("count").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                    if tid == box_item_id && cnt >= qty as i32 {
                        found = Some((slot_no, uuid, data_str, cnt));
                        break;
                    }
                }
                found
            };

            let Some((slot_no, box_uuid, box_data_str, cur_cnt)) = box_slot else {
                return Err("Không đủ số lượng Trứng/Hộp trong Túi để mở.".to_string());
            };
            let rem = cur_cnt - qty as i32;
            if rem == 0 {
                tx.execute(
                    "DELETE FROM inventory WHERE profile_id = ?1 AND container = 2 AND slot_no = ?2 AND uuid = ?3",
                    params![profile_id as i64, slot_no, box_uuid],
                )
                .map_err(|e| e.to_string())?;
            } else {
                let mut bv: serde_json::Value =
                    serde_json::from_str(&box_data_str).unwrap_or_else(|_| serde_json::json!({}));
                if let Some(obj) = bv.as_object_mut() {
                    obj.insert("count".to_string(), serde_json::json!(rem));
                }
                tx.execute(
                    "UPDATE inventory SET data = ?1 WHERE profile_id = ?2 AND container = 2 AND slot_no = ?3 AND uuid = ?4",
                    params![bv.to_string(), profile_id as i64, slot_no, box_uuid],
                )
                .map_err(|e| e.to_string())?;
            }
            rem
        };

        // 2. Load currently owned tanks in `garage`
        let mut owned_tanks: std::collections::HashSet<u32> = {
            let mut stmt = tx
                .prepare("SELECT tank_id FROM garage WHERE profile_id = ?1")
                .map_err(|e| e.to_string())?;
            let iter = stmt
                .query_map(params![profile_id as i64], |r| Ok(r.get::<_, i64>(0)? as u32))
                .map_err(|e| e.to_string())?;
            iter.flatten().collect()
        };

        // 3. Roll `qty` draws
        let mut grants = Vec::new();
        let mut unlocked_tanks = Vec::new();
        let mut touched_containers: Vec<u32> = vec![2]; // container 2 always mutated by deducting box
        let mut currency_delta = (0i64, 0i64, 0i64); // (cash, golden/Bạc, silver/Xu Khóa)

        let now_s = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as u32;

        for _ in 0..qty {
            let (chosen_list, is_rare): (Vec<serde_json::Value>, bool) = if is_mystery_egg {
                let idx = (next_u64() as usize) % mystery_pool.len();
                let picked_egg_id = mystery_pool[idx];
                (
                    vec![serde_json::json!({
                        "kind": "item",
                        "id": picked_egg_id,
                        "quantity": 1,
                        "container": 2,
                    })],
                    true,
                )
            } else if mode == "tank_egg" {
                // 90%: 1–5 shards of this tank, 5%: the tank, 5%: one bonus reward.
                let roll = next_u64() % 100;
                if roll < 90 {
                    let shard_id = box_def.get("shard_id").and_then(|x| x.as_u64()).unwrap_or(0);
                    let n = 1 + next_u64() % 5;
                    (
                        vec![serde_json::json!({"kind": "item", "id": shard_id, "quantity": n, "container": 3})],
                        false,
                    )
                } else if roll < 95 && !main_pool.is_empty() {
                    (vec![main_pool[0].clone()], true)
                } else {
                    let bonus = tank_egg_bonus_rewards();
                    let idx = (next_u64() as usize) % bonus.len();
                    (vec![bonus[idx].clone()], false)
                }
            } else if mode == "fixed" {
                if !fixed_pool.is_empty() {
                    (fixed_pool.clone(), false)
                } else if !main_pool.is_empty() {
                    (vec![main_pool[0].clone()], true)
                } else {
                    (Vec::new(), false)
                }
            } else {
                let roll = next_u64() % 100;
                if roll < main_pct && !main_pool.is_empty() {
                    let idx = (next_u64() as usize) % main_pool.len();
                    (vec![main_pool[idx].clone()], true)
                } else if !mat_pool.is_empty() {
                    let idx = (next_u64() as usize) % mat_pool.len();
                    (vec![mat_pool[idx].clone()], false)
                } else {
                    (Vec::new(), false)
                }
            };

            for rw in chosen_list {
                let kind = rw.get("kind").and_then(|x| x.as_str()).unwrap_or("item").to_string();
                let id_val = rw.get("id").cloned().unwrap_or(serde_json::json!(0));
                let amount = rw.get("quantity").and_then(|x| x.as_i64()).unwrap_or(1).max(1);

                match kind.as_str() {
                    "tank" => {
                        let tid = id_val.as_u64().unwrap_or(0) as u32;
                        if tid > 0 && !owned_tanks.contains(&tid) {
                            let max_ord: i64 = tx
                                .query_row(
                                    "SELECT COALESCE(MAX(ordinal), -1) FROM garage WHERE profile_id = ?1",
                                    params![profile_id as i64],
                                    |r| r.get(0),
                                )
                                .unwrap_or(-1);
                            let base_ext = crate::tank_skins::tier_for_level(tid as i64, 1);
                            let tuuid = format!("tank-{}-{}-{}", profile_id, tid, now_s);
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
                            owned_tanks.insert(tid);
                            unlocked_tanks.push(tid);
                            grants.push(BoxGrant {
                                kind,
                                id: id_val,
                                quantity: amount,
                                rare: is_rare,
                                duplicate_to_item: false,
                                container: 0,
                            });
                        } else if tid > 0 {
                            // Duplicate permanent tank -> grant native Lv.1 inventory tank item (nType=46, container=2)
                            let dup_item_id: u32 = tx
                                .query_row(
                                    // `mail_rewards.tank_item_map`: nType 46 / container 2, tank in iReuseA;
                                    // prefer auto-use, then the Lv.1 card, then the lowest id.
                                    "SELECT CAST(nItemId AS INTEGER) FROM client_ItemTemplate_table
                                     WHERE CAST(nType AS INTEGER) = 46 AND CAST(nContType AS INTEGER) = 2
                                       AND CAST(iReuseA AS INTEGER) = ?1
                                     ORDER BY (CASE WHEN COALESCE(nAutoUse,'') IN ('','0') THEN 1 ELSE 0 END),
                                              (CASE WHEN COALESCE(iReuseB,'') IN ('','0','1') THEN 0 ELSE 1 END),
                                              CAST(nItemId AS INTEGER)
                                     LIMIT 1",
                                    params![tid as i64],
                                    |r| r.get::<_, i64>(0),
                                )
                                .ok()
                                .filter(|&id| id > 0)
                                .map(|id| id as u32)
                                .unwrap_or(0);
                            // No tank card for this tank: 10 of its shards instead (never an item
                            // whose id is the tank id, which is not an item at all).
                            let (dup_item_id, dup_qty, dup_cont) = if dup_item_id > 0 {
                                (dup_item_id, amount as i32, 2u32)
                            } else {
                                let shard: u32 = tx
                                    .query_row(
                                        "SELECT CAST(nItemId AS INTEGER) FROM client_ItemTemplate_table
                                         WHERE nType = '26' AND iReuseB = ?1 ORDER BY CAST(nItemId AS INTEGER) LIMIT 1",
                                        [tid.to_string()],
                                        |r| r.get::<_, i64>(0),
                                    )
                                    .ok()
                                    .filter(|&id| id > 0)
                                    .map(|id| id as u32)
                                    .unwrap_or(0);
                                (shard, 10 * amount as i32, 3u32)
                            };
                            if dup_item_id > 0 {
                                let cont = crate::py_storage::canonical_item_container(&tx, dup_item_id as u64, dup_cont);
                                let _ = grant_inventory_item_tx(&tx, profile_id, cont, dup_item_id, dup_qty)?;
                                if !touched_containers.contains(&cont) {
                                    touched_containers.push(cont);
                                }
                                grants.push(BoxGrant {
                                    kind: "item".to_string(),
                                    id: serde_json::json!(dup_item_id),
                                    quantity: dup_qty as i64,
                                    rare: is_rare,
                                    duplicate_to_item: true,
                                    container: cont,
                                });
                            }
                        }
                    }
                    "currency" => {
                        match id_val.as_str().unwrap_or("") {
                            "cash" => currency_delta.0 += amount,
                            "golden" | "silver" => currency_delta.1 += amount,
                            "gift" => currency_delta.2 += amount,
                            _ => {}
                        }
                        grants.push(BoxGrant {
                            kind,
                            id: id_val,
                            quantity: amount,
                            rare: is_rare,
                            duplicate_to_item: false,
                            container: 0,
                        });
                    }
                    _ => {
                        let iid = id_val.as_u64().unwrap_or(0) as u32;
                        let explicit_cont = rw
                            .get("container")
                            .and_then(|x| x.as_u64())
                            .filter(|&c| c > 0)
                            .map(|c| c as u32);
                        let target_cont = crate::py_storage::canonical_item_container(
                            &tx,
                            iid as u64,
                            explicit_cont.unwrap_or(3),
                        );
                        if iid > 0 {
                            if target_cont == 5 {
                                if let Some(mut inv) = crate::py_storage::read_inventory(&tx, profile_id) {
                                    add_booster_to_py_inv(&mut inv, iid, amount as i32);
                                    crate::py_storage::write_inventory(&tx, profile_id, &inv)?;
                                } else {
                                    let _ = grant_inventory_item_tx(&tx, profile_id, 5, iid, amount as i32)?;
                                }
                            } else {
                                let _ = grant_inventory_item_tx(&tx, profile_id, target_cont, iid, amount as i32)?;
                            }
                            if !touched_containers.contains(&target_cont) {
                                touched_containers.push(target_cont);
                            }
                        }
                        grants.push(BoxGrant {
                            kind,
                            id: id_val,
                            quantity: amount,
                            rare: is_rare,
                            duplicate_to_item: false,
                            container: target_cont,
                        });
                    }
                }
            }
        }

        // 4. Apply any currency rewards into canonical `py_storage` wallet (or `worlds.state` fallback)
        let currency = if let Some(mut cur) = crate::py_storage::read_wallet(&tx, profile_id) {
            cur[0] = cur[0].saturating_add(currency_delta.0);
            cur[1] = cur[1].saturating_add(currency_delta.1);
            cur[2] = cur[2].saturating_add(currency_delta.2);
            if currency_delta != (0, 0, 0) {
                crate::py_storage::write_wallet(&tx, profile_id, cur)?;
            }
            CurrencyState {
                cash: cur[0],
                golden: cur[1],
                silver: cur[2],
                honor: cur[3],
                crystal: cur[4],
                present_point: cur[5],
            }
        } else {
            let state_str: String = tx
                .query_row(
                    "SELECT state FROM worlds WHERE profile_id = ?1",
                    params![profile_id as i64],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
                .unwrap_or_else(|| "{}".to_string());
            let mut st: serde_json::Value =
                serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
            let cur_obj = st
                .as_object_mut()
                .unwrap()
                .entry("currency")
                .or_insert_with(|| serde_json::json!({ "cash": 0, "golden": 0, "silver": 0 }));
            let cash = cur_obj.get("cash").and_then(|x| x.as_i64()).unwrap_or(0) + currency_delta.0;
            let golden = cur_obj.get("golden").and_then(|x| x.as_i64()).unwrap_or(0) + currency_delta.1;
            let silver = cur_obj.get("silver").and_then(|x| x.as_i64()).unwrap_or(0) + currency_delta.2;
            if let Some(co) = cur_obj.as_object_mut() {
                co.insert("cash".to_string(), serde_json::json!(cash));
                co.insert("golden".to_string(), serde_json::json!(golden));
                co.insert("silver".to_string(), serde_json::json!(silver));
            }
            let c = CurrencyState {
                cash,
                golden,
                silver,
                honor: cur_obj.get("honor").and_then(|x| x.as_i64()).unwrap_or(0),
                crystal: cur_obj.get("crystal").and_then(|x| x.as_i64()).unwrap_or(0),
                present_point: cur_obj.get("present_point").and_then(|x| x.as_i64()).unwrap_or(0),
            };
            if currency_delta != (0, 0, 0) {
                tx.execute(
                    "UPDATE worlds SET state = ?1 WHERE profile_id = ?2",
                    params![st.to_string(), profile_id as i64],
                )
                .map_err(|e| e.to_string())?;
            }
            c
        };

        tx.commit().map_err(|e| e.to_string())?;

        Ok(OpenBoxReceipt {
            box_item_id,
            opened_qty: qty,
            remaining_boxes,
            grants,
            unlocked_tanks,
            currency,
            touched_containers,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gacha_rejects_unported_tank_rewards_before_consuming_box() {
        let unported = [10000000u32, 99999999]
            .into_iter()
            .find(|id| !crate::engine::kits::is_ported(*id as i64))
            .expect("fixture must include an unported id");
        let rewards = vec![serde_json::json!({"kind":"tank", "id":unported})];
        assert!(validate_tank_rewards([rewards.as_slice()]).is_err());
        let allowed = vec![serde_json::json!({"kind":"tank", "id":10000001})];
        assert!(validate_tank_rewards([allowed.as_slice()]).is_ok());
    }

    #[test]
    fn open_box_deducts_eggs_and_grants_real_rewards_into_db() {
        let shop = ShopCatalog::shared();
        let (box_id_str, _) = shop
            .raw_boxes
            .iter()
            .next()
            .expect("normal_shop_catalog.json must contain boxes");
        let box_id: u32 = box_id_str.parse().expect("numeric box id");

        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_gacha_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("gacha_player", "secret123").expect("register");

        // Opening without owning boxes must fail cleanly
        assert!(open_box_atomic(&db, sess.profile_id, box_id, 1, Some(42)).is_err());

        // Grant 5 boxes into container 2, then open 3 atomically
        let cnt = grant_inventory_item(&db, sess.profile_id, 2, box_id, 5).expect("grant 5 boxes");
        assert_eq!(cnt, 5);

        let rec =
            open_box_atomic(&db, sess.profile_id, box_id, 3, Some(1337)).expect("open 3 boxes");
        assert_eq!(rec.opened_qty, 3);
        assert_eq!(rec.remaining_boxes, 2);
        assert!(!rec.grants.is_empty());

        // Verify container 2 actually has 2 boxes left in SQLite
        let bag2 = db.load_bag_container(sess.profile_id, 2);
        let box_row = bag2
            .iter()
            .find(|i| i.template_id == box_id)
            .expect("remaining boxes in bag");
        assert_eq!(box_row.count, 2);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn open_box_works_on_py_storage_inventory_and_preserves_wallet() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_gacha_pystorage_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("khaidz_like", "secret123").expect("register");
        let pid = sess.profile_id;
        // Seed canonical Python py_storage inventory (107 of 2009308 Trứng Giao Long) + wallet
        db.with_conn_mut(|conn| {
            let mut inv = serde_json::Map::new();
            crate::py_storage::add_item(&mut inv, 2009308, 2, 107, "seed");
            crate::py_storage::write_inventory(conn, pid, &inv)?;
            crate::py_storage::write_wallet(conn, pid, [22_856_727, 11_597_100, 117_561, 0, 0, 0])?;
            Ok(())
        })
        .expect("seed py_storage");

        let inventory_before = db
            .with_conn(|conn| Ok(crate::py_storage::read_inventory(conn, pid).unwrap_or_default()))
            .expect("read py_storage before opening");
        let wallet_before = db
            .with_conn(|conn| Ok(crate::py_storage::read_wallet(conn, pid).unwrap_or([0; 6])))
            .expect("read wallet before opening");
        let rec = open_box_atomic(&db, pid, 2009308, 10, Some(999))
            .expect("ported Giao Long egg 2009308 must open cleanly on py_storage inventory");
        assert_eq!(rec.opened_qty, 10);
        assert_eq!(rec.remaining_boxes, 97);
        assert!(rec.unlocked_tanks.contains(&10000118));
        let wallet_after = db
            .with_conn(|conn| Ok(crate::py_storage::read_wallet(conn, pid).unwrap_or([0; 6])))
            .expect("read wallet after opening");
        assert_eq!(
            wallet_after, wallet_before,
            "opening eggs must not change the wallet"
        );
        let _ = inventory_before;

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn mystery_tank_egg_uses_admin_configured_pool() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_mystery_egg_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db
            .register("mystery_tester", "secret123")
            .expect("register");
        let pid = sess.profile_id;

        let all_eggs = all_tank_egg_entries();
        assert!(
            all_eggs.len() >= 2,
            "must have at least 2 tank eggs in catalog"
        );
        let egg_a = all_eggs[0].egg_id;
        let egg_b = all_eggs[1].egg_id;
        let saved = save_mystery_egg_pool(&db, &[egg_a, egg_b]).expect("save pool");
        assert_eq!(saved, vec![egg_a, egg_b]);

        // Seed 5 Mystery Tank Eggs in container 2
        grant_inventory_item(&db, pid, 2, MYSTERY_TANK_EGG_ID, 5).expect("seed mystery eggs");

        // Open 3 Mystery Tank Eggs
        let rec = open_box_atomic(&db, pid, MYSTERY_TANK_EGG_ID, 3, Some(2026)).expect("open 3");
        assert_eq!(rec.remaining_boxes, 2);
        assert_eq!(rec.grants.len(), 3);
        for g in &rec.grants {
            assert_eq!(g.kind, "item");
            assert!(g.rare);
            let gid = g.id.as_u64().unwrap_or(0) as u32;
            assert!(
                gid == egg_a || gid == egg_b,
                "won egg {} must belong to configured pool [{}, {}]",
                gid,
                egg_a,
                egg_b
            );
        }
        // Verify bag container 2 has 2 mystery eggs left and 3 won eggs total
        let bag2 = db.load_bag_container(pid, 2);
        let rem_mystery: i32 = bag2
            .iter()
            .filter(|i| i.template_id == MYSTERY_TANK_EGG_ID)
            .map(|i| i.count)
            .sum();
        let won_count: i32 = bag2
            .iter()
            .filter(|i| i.template_id == egg_a || i.template_id == egg_b)
            .map(|i| i.count)
            .sum();
        assert_eq!(rem_mystery, 2);
        assert_eq!(won_count, 3);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn mystery_egg_in_material_bag_auto_migrates_to_vp_and_opens() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_mystery_egg_migrate_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("egg_mig_hero", "secret123").expect("register");
        let pid = sess.profile_id;

        // Simulate misplaced Mystery Egg (2019999) and Spin Ticket (2003171) sitting in container 3 (Nguyên liệu)
        db.with_conn_mut(|c| {
            let mut inv = crate::py_storage::read_inventory(c, pid).unwrap_or_default();
            crate::py_storage::add_item(&mut inv, MYSTERY_TANK_EGG_ID as u64, 3, 2, "bug");
            crate::py_storage::add_item(&mut inv, crate::chill_event::CHILL_TICKET_ITEM_ID, 3, 8, "bug");
            crate::py_storage::add_item(&mut inv, 3000006, 3, 10, "mat");
            crate::py_storage::write_inventory(c, pid, &inv)
        })
        .expect("seed misplaced items");

        // Opening 1 Mystery Egg must auto-migrate container 3 -> 2 and succeed without error
        let rec = open_box_atomic(&db, pid, MYSTERY_TANK_EGG_ID, 1, Some(77)).expect("open migrated egg");
        assert_eq!(rec.remaining_boxes, 1);
        assert_eq!(rec.grants.len(), 1);

        // Container 3 must no longer have Mystery Egg or Spin Ticket, while real material (3000006) remains
        let bag3 = db.load_bag_container(pid, 3);
        assert_eq!(bag3.iter().filter(|i| i.template_id == MYSTERY_TANK_EGG_ID).count(), 0);
        assert_eq!(bag3.iter().filter(|i| u64::from(i.template_id) == crate::chill_event::CHILL_TICKET_ITEM_ID).count(), 0);
        assert_eq!(bag3.iter().filter(|i| i.template_id == 3000006).map(|i| i.count).sum::<i32>(), 10);

        // Container 2 (VP) now holds 1 remaining Mystery Egg + 8 Spin Tickets + 1 won Tank Egg
        let bag2 = db.load_bag_container(pid, 2);
        assert_eq!(bag2.iter().filter(|i| i.template_id == MYSTERY_TANK_EGG_ID).map(|i| i.count).sum::<i32>(), 1);
        assert_eq!(bag2.iter().filter(|i| u64::from(i.template_id) == crate::chill_event::CHILL_TICKET_ITEM_ID).map(|i| i.count).sum::<i32>(), 8);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn every_ported_tank_egg_opens_with_described_odds() {
        let tmp = std::env::temp_dir().join(format!("bb_tank_eggs_{}.sqlite3", crate::sixcube::now_unix_ms()));
        std::fs::copy(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3"), &tmp)
            .expect("copy test db");
        let db = DbStore::open(&tmp).expect("open");
        let pid = db.register("egg_user", "secret123").expect("register").profile_id;
        let eggs: Vec<(u32, u32)> = db
            .with_conn(|c| {
                let mut st = c
                    .prepare("SELECT nItemId, iReuseD FROM client_ItemTemplate_table WHERE nType IN ('27','69') AND szDesc LIKE 'Trứng của Tank%'")
                    .unwrap();
                let v = st
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                    .unwrap()
                    .flatten()
                    .filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
                    .filter(|(_, t): &(u32, u32)| crate::engine::kits::is_ported(*t as i64))
                    .collect();
                Ok(v)
            })
            .unwrap();
        assert!(eggs.len() >= 70, "ported tank eggs: {}", eggs.len());
        for (egg, tank) in &eggs {
            let def = tank_egg_box_def(&db, *egg).unwrap_or_else(|| panic!("egg {egg} (tank {tank}) has a rule"));
            assert_eq!(def["main_rewards"][0]["id"], serde_json::json!(tank));
            grant_inventory_item(&db, pid, 2, *egg, 3).expect("grant eggs");
            open_box_atomic(&db, pid, *egg, 3, Some(*egg as u64)).unwrap_or_else(|e| panic!("egg {egg}: {e}"));
        }
        // Odds on one egg over 1000 opens.
        let (egg, tank) = eggs[0];
        let shard = tank_egg_box_def(&db, egg).unwrap()["shard_id"].as_u64().unwrap();
        db.with_conn(|c| {
            c.execute("DELETE FROM garage WHERE profile_id=?1 AND tank_id=?2", params![pid as i64, tank as i64]).unwrap();
            Ok(())
        })
        .unwrap();
        grant_inventory_item(&db, pid, 2, egg, 1000).expect("grant");
        let (mut shards, mut tankish, mut bonus, mut tanks_unlocked) = (0, 0, 0, 0);
        for k in 0..20u64 {
            let rec = open_box_atomic(&db, pid, egg, 50, Some(1000 + k)).expect("open 50");
            tanks_unlocked += rec.unlocked_tanks.len();
            for g in &rec.grants {
                if g.kind == "tank" || g.duplicate_to_item {
                    tankish += 1;
                    if g.duplicate_to_item {
                        // A real tank card (nType 46 for this tank), never the tank id itself.
                        let id = g.id.as_u64().unwrap();
                        assert_ne!(id, tank as u64);
                    }
                } else if g.kind == "item" && g.id.as_u64() == Some(shard) {
                    assert!((1..=5).contains(&g.quantity));
                    shards += 1;
                } else {
                    bonus += 1;
                }
            }
        }
        assert_eq!(shards + tankish + bonus, 1000);
        assert!((850..=950).contains(&shards), "shards {shards}");
        assert!((20..=85).contains(&tankish), "tank {tankish}");
        assert!((20..=85).contains(&bonus), "bonus {bonus}");
        assert_eq!(tanks_unlocked, 1, "only the first tank hit unlocks it");
        assert!(db.load_garage_tanks(pid).unwrap().iter().any(|t| t.tank_id == tank));
        let _ = std::fs::remove_file(&tmp);
    }

}
