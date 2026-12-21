//! Bag actions from `d:\BANGBANG\server\player_actions.py` (`/api/inventory/move|sort`) and
//! `material_exchange.py` (`/api/inventory/material-exchange`), on the Python `inventory`
//! setting layout (see `py_storage`).

use crate::py_storage;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::OnceLock;

fn int(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(|x| x.as_i64()).unwrap_or(0)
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

fn grocery_capacity(conn: &Connection, pid: u64) -> i64 {
    conn.query_row(
        "SELECT value FROM settings WHERE name=?1",
        params![format!("inventory_slots:{}", pid)],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|s| s.trim().parse::<i64>().ok())
    .unwrap_or(135)
    .max(135)
}

/// (HTTP status, body)
pub fn move_item(
    conn: &Connection,
    pid: u64,
    container: i64,
    from: i64,
    to: i64,
) -> Result<(u16, Value), String> {
    if from < 0 || to < 0 || from == to {
        return Ok((
            400,
            json!({"success": false, "message": "Vị trí ô túi đồ không hợp lệ."}),
        ));
    }
    let c = container.to_string();
    let cap = match c.as_str() {
        "2" => grocery_capacity(conn, pid).max(135),
        "3" | "5" => 135,
        "4" | "10" => 100,
        "6" => 512,
        "7" | "9" => 80,
        _ => 135,
    };
    if to >= cap {
        return Ok((
            400,
            json!({"success": false, "message": "Ô đích vượt quá sức chứa túi đồ."}),
        ));
    }
    let Some(mut inv) = py_storage::read_inventory(conn, pid) else {
        return Err("Inventory has not been initialized".into());
    };
    let items = inv.entry(c.clone()).or_insert_with(|| json!([]));
    let arr = items.as_array_mut().ok_or("bad container")?;
    let src = arr.iter().position(|it| {
        int(it, "slot_no") == from && int(it, "count") > 0 && it.get("slot_no").is_some()
    });
    let Some(src) = src else {
        return Ok((
            404,
            json!({"success": false, "message": "Không tìm thấy vật phẩm ở ô nguồn."}),
        ));
    };
    let dst = arr.iter().position(|it| {
        int(it, "slot_no") == to && int(it, "count") > 0 && it.get("slot_no").is_some()
    });
    arr[src]["slot_no"] = json!(to);
    if let Some(d) = dst {
        arr[d]["slot_no"] = json!(from);
    }
    py_storage::write_inventory(conn, pid, &inv)?;
    Ok((
        200,
        json!({"success": true, "container": container, "fromSlot": from, "toSlot": to}),
    ))
}

pub fn sort(conn: &Connection, pid: u64, container: i64) -> Result<(u16, Value), String> {
    let c = container.to_string();
    let Some(mut inv) = py_storage::read_inventory(conn, pid) else {
        return Err("Inventory has not been initialized".into());
    };
    let mut items: Vec<Value> = inv
        .get(&c)
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|it| int(it, "count") > 0)
        .collect();
    items.sort_by(|a, b| {
        (
            int(a, "template_id"),
            -int(a, "count"),
            a.get("uuid").and_then(|u| u.as_str()).unwrap_or(""),
        )
            .cmp(&(
                int(b, "template_id"),
                -int(b, "count"),
                b.get("uuid").and_then(|u| u.as_str()).unwrap_or(""),
            ))
    });
    let mut mapping = Vec::new();
    for (idx, it) in items.iter_mut().enumerate() {
        it["slot_no"] = json!(idx);
        mapping.push(json!({"uuid": it.get("uuid").cloned().unwrap_or(json!("")), "slotNo": idx}));
    }
    inv.insert(c, json!(items));
    py_storage::write_inventory(conn, pid, &inv)?;
    Ok((
        200,
        json!({"success": true, "container": container, "slots": mapping, "message": "Đã sắp xếp túi đồ gọn gàng!"}),
    ))
}

// ------------------------------------------------------------------ material exchange

struct Recipe {
    id: String,
    category: &'static str,
    from_id: u64,
    from_name: String,
    to_id: u64,
    to_name: String,
    from_qty: i64,
    to_qty: i64,
}

fn recipes() -> &'static Vec<Recipe> {
    static CELL: OnceLock<Vec<Recipe>> = OnceLock::new();
    CELL.get_or_init(|| {
        let mut out = Vec::new();
        let fixed: [(&str, &str, u64, &str, u64, &str); 11] = [
            (
                "stone_1_2",
                "stones",
                3000051,
                "Topaz (Lv.1)",
                3000052,
                "Hồng bảo (Lv.2)",
            ),
            (
                "stone_2_3",
                "stones",
                3000052,
                "Hồng bảo (Lv.2)",
                3000053,
                "Lục bảo (Lv.3)",
            ),
            (
                "stone_3_4",
                "stones",
                3000053,
                "Lục bảo (Lv.3)",
                3000054,
                "Tử bảo (Lv.4)",
            ),
            (
                "stone_4_5",
                "stones",
                3000054,
                "Tử bảo (Lv.4)",
                3000055,
                "Saphire (Lv.5)",
            ),
            (
                "metal_1_2",
                "metals",
                3000001,
                "Mảnh Sắt (Lv.1)",
                3000003,
                "Mảnh Thép (Lv.2)",
            ),
            (
                "metal_2_3",
                "metals",
                3000003,
                "Mảnh Thép (Lv.2)",
                3000004,
                "Carbon (Lv.3)",
            ),
            (
                "metal_3_4",
                "metals",
                3000004,
                "Carbon (Lv.3)",
                3000005,
                "Alumin (Lv.4)",
            ),
            (
                "metal_4_5",
                "metals",
                3000005,
                "Alumin (Lv.4)",
                3000006,
                "Volfram (Lv.5)",
            ),
            (
                "alloy_moon_sun",
                "alloys",
                3000147,
                "Thủy Tinh Moonlight",
                3000148,
                "Thạch anh mặt trời",
            ),
            (
                "alloy_core_nano",
                "alloys",
                4050011,
                "Hạt Nhân Nguyên Năng",
                4050013,
                "Hợp Kim Nano",
            ),
            (
                "alloy_nano_meteor",
                "alloys",
                4050013,
                "Hợp Kim Nano",
                4050014,
                "Hợp Kim Vẫn Thạch",
            ),
        ];
        for (id, cat, f, fname, t, tname) in fixed {
            out.push(Recipe {
                id: id.into(),
                category: cat,
                from_id: f,
                from_name: fname.into(),
                to_id: t,
                to_name: tname.into(),
                from_qty: 3,
                to_qty: 1,
            });
        }
        let tiers: [(&str, u64, &str, u64); 4] = [
            ("hatnhan", 4400000, "Hạt Nhân Vạn Năng No.", 9),
            ("nano", 3900000, "Nano Đông Lạnh No.", 9),
            ("tinhthe", 3800000, "Tinh Thể Siêu Năng Lv.", 9),
            ("chip", 3700000, "Chip Siêu Dẫn No.", 7),
        ];
        for (prefix, base, label, max) in tiers {
            for lv in 1..=max {
                out.push(Recipe {
                    id: format!("{}_{}_{}", prefix, lv, lv + 1),
                    category: "support",
                    from_id: base + lv,
                    from_name: format!("{}{}", label, lv),
                    to_id: base + lv + 1,
                    to_name: format!("{}{}", label, lv + 1),
                    from_qty: 2,
                    to_qty: 1,
                });
            }
        }
        out
    })
}

fn icons() -> &'static HashMap<u64, String> {
    static CELL: OnceLock<HashMap<u64, String>> = OnceLock::new();
    CELL.get_or_init(|| {
        let mut m = HashMap::new();
        if let Some(sc) = crate::fixtures::load_json("server/normal_shop_catalog.json") {
            for o in sc
                .get("offers")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default()
            {
                let iid = o.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0);
                let u = o
                    .get("icon")
                    .and_then(|i| i.get("url"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("");
                if iid > 0 && !u.is_empty() {
                    m.entry(iid).or_insert_with(|| u.to_string());
                }
            }
        }
        if let Some(gc) = crate::fixtures::load_json("www/html5/m8_garage_catalog.json") {
            let assets = gc.get("assets").cloned().unwrap_or(Value::Null);
            if let Some(items) = gc.get("items").and_then(|v| v.as_object()) {
                for (k, row) in items {
                    let Ok(iid) = k.parse::<u64>() else { continue };
                    if m.contains_key(&iid) {
                        continue;
                    }
                    if let Some(u) = row
                        .get("icon")
                        .and_then(|i| i.as_str())
                        .and_then(|key| assets.get(key))
                        .and_then(|a| a.get("url"))
                        .and_then(|u| u.as_str())
                    {
                        m.insert(iid, u.to_string());
                    }
                }
            }
        }
        m
    })
}

fn to_client_item(it: &Value) -> Value {
    let i = |k: &str| int(it, k);
    json!({
        "uuid": it.get("uuid").and_then(|v| v.as_str()).unwrap_or(""), "templateId": i("template_id"),
        "lifeTime": i("life_time"), "extFlag": i("ext_flag"), "count": i("count"), "level": i("level"),
        "upgradeLevel": i("up_level"), "exp": i("exp"), "rank": i("rank"), "upgradeCost": i("up_cost"),
        "rankCost": i("rank_cost"), "createTime": i("create_time"), "slotNo": i("slot_no"),
    })
}

fn count_materials(inv: &Map<String, Value>) -> HashMap<u64, i64> {
    let mut m = HashMap::new();
    for it in inv
        .get("3")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
    {
        if int(&it, "life_time") != 0 || int(&it, "count") <= 0 || int(&it, "template_id") <= 0 {
            continue;
        }
        *m.entry(int(&it, "template_id") as u64).or_insert(0) += int(&it, "count");
    }
    m
}

pub fn material_status(conn: &Connection, pid: u64) -> Value {
    let inv = py_storage::read_inventory(conn, pid).unwrap_or_default();
    let counts = count_materials(&inv);
    let ic = icons();
    let rows: Vec<Value> = recipes()
        .iter()
        .map(|r| {
            let owned = *counts.get(&r.from_id).unwrap_or(&0);
            json!({
                "id": r.id, "category": r.category, "fromId": r.from_id, "fromName": r.from_name, "toId": r.to_id,
                "toName": r.to_name, "fromQty": r.from_qty, "toQty": r.to_qty,
                "fromIcon": ic.get(&r.from_id).cloned().unwrap_or_default(), "toIcon": ic.get(&r.to_id).cloned().unwrap_or_default(),
                "fromOwned": owned, "toOwned": *counts.get(&r.to_id).unwrap_or(&0), "maxCraft": owned / r.from_qty,
            })
        })
        .collect();
    let c3: Vec<Value> = inv
        .get("3")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter(|it| int(it, "count") > 0)
                .map(to_client_item)
                .collect()
        })
        .unwrap_or_default();
    json!({
        "success": true,
        "categories": [
            {"id": "stones", "label": "Đá Cường Hóa Tank"}, {"id": "metals", "label": "Kim Loại Tank"},
            {"id": "alloys", "label": "Tinh Thể & Hợp Kim"}, {"id": "support", "label": "Nguyên Liệu Trợ Thủ"},
        ],
        "recipes": rows, "container3Items": c3,
    })
}

/// `Err` = 400 message (ValueError in Python).
pub fn material_execute(
    conn: &Connection,
    pid: u64,
    recipe_id: &str,
    raw_count: &Value,
) -> Result<Value, String> {
    let r = recipes()
        .iter()
        .find(|r| r.id == recipe_id.trim())
        .ok_or_else(|| "Công thức đổi nguyên liệu không tồn tại.".to_string())?;
    let mut inv = py_storage::read_inventory(conn, pid)
        .ok_or_else(|| "Inventory has not been initialized".to_string())?;
    let bag = inv.entry("3").or_insert_with(|| json!([]));
    let arr = bag.as_array_mut().ok_or("bad container")?;
    let available: i64 = arr
        .iter()
        .filter(|it| {
            int(it, "template_id") as u64 == r.from_id
                && int(it, "count") > 0
                && int(it, "life_time") == 0
        })
        .map(|it| int(it, "count"))
        .sum();
    let max_craft = available / r.from_qty;
    let count = match raw_count {
        Value::String(s) if s.trim().eq_ignore_ascii_case("max") => max_craft.min(999),
        Value::String(s) => s
            .trim()
            .parse::<i64>()
            .map_err(|_| "Số lần đổi không hợp lệ.".to_string())?,
        Value::Number(n) => n
            .as_i64()
            .ok_or_else(|| "Số lần đổi không hợp lệ.".to_string())?,
        Value::Null => 1,
        _ => return Err("Số lần đổi không hợp lệ.".into()),
    };
    if !(1..=999).contains(&count) {
        return Err("Số lần đổi cần từ 1 đến 999.".into());
    }
    let need = r.from_qty * count;
    if available < need {
        return Err(format!(
            "Chưa đủ {} (cần {}, hiện có {}).",
            r.from_name,
            fmt(need),
            fmt(available)
        ));
    }
    let mut remain = need;
    for it in arr.iter_mut() {
        if remain <= 0 {
            break;
        }
        if int(it, "template_id") as u64 == r.from_id
            && int(it, "count") > 0
            && int(it, "life_time") == 0
        {
            let take = remain.min(int(it, "count"));
            it["count"] = json!(int(it, "count") - take);
            remain -= take;
        }
    }
    arr.retain(|it| int(it, "count") > 0);
    // inventory.repair_container_slots(bag3, 135)
    let mut occupied = std::collections::HashSet::new();
    let mut needs = Vec::new();
    for (i, it) in arr.iter().enumerate() {
        match it.get("slot_no").and_then(|v| v.as_i64()) {
            Some(s) if (0..135).contains(&s) && !occupied.contains(&s) => {
                occupied.insert(s);
            }
            _ => needs.push(i),
        }
    }
    if arr.len() <= 135 {
        for i in needs {
            let s = (0..135).find(|s| !occupied.contains(s)).unwrap_or(0);
            arr[i]["slot_no"] = json!(s);
            occupied.insert(s);
        }
    }
    let grant = r.to_qty * count;
    let mut left = grant;
    for it in arr.iter_mut() {
        if int(it, "template_id") as u64 == r.to_id
            && int(it, "life_time") == 0
            && int(it, "count") < 9999
        {
            let take = left.min(9999 - int(it, "count"));
            it["count"] = json!(int(it, "count") + take);
            left -= take;
            if left <= 0 {
                break;
            }
        }
    }
    let mut occupied: std::collections::HashSet<i64> = arr
        .iter()
        .filter_map(|it| it.get("slot_no").and_then(|v| v.as_i64()))
        .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    while left > 0 {
        let slot = (0..135).find(|s| !occupied.contains(s)).ok_or_else(|| {
            "Ngăn Nguyên liệu đã đầy ô trống. Hãy dọn túi rồi đổi lại.".to_string()
        })?;
        let take = left.min(9999);
        arr.push(json!({
            "template_id": r.to_id, "life_time": 0, "ext_flag": 1, "count": take, "level": 0, "up_level": 0, "exp": 0,
            "rank": 0, "up_cost": 0, "rank_cost": 0, "create_time": now, "slot_no": slot,
            "uuid": format!("exch-{}-{:012x}", r.to_id, rand::random::<u64>() & 0xffff_ffff_ffff),
        }));
        occupied.insert(slot);
        left -= take;
    }
    py_storage::write_inventory(conn, pid, &inv)?;
    let mut payload = material_status(conn, pid);
    payload["granted"] = json!({"itemId": r.to_id, "name": r.to_name, "quantity": grant, "iconUrl": icons().get(&r.to_id).cloned().unwrap_or_default()});
    payload["spent"] = json!({"itemId": r.from_id, "name": r.from_name, "quantity": need});
    payload["message"] = json!(format!(
        "Đổi thành công {} {} → {} {}!",
        fmt(need),
        r.from_name,
        fmt(grant),
        r.to_name
    ));
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipes_match_python_table() {
        let rs = recipes();
        assert_eq!(rs.len(), 11 + 9 + 9 + 9 + 7);
        assert!(rs.iter().any(|r| r.id == "chip_7_8" && r.to_id == 3700008));
        assert!(rs
            .iter()
            .any(|r| r.id == "metal_4_5" && r.to_id == 3000006 && r.from_qty == 3));
    }
}
