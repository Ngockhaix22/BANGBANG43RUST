//! ĐỔI > TANK ITEM: 100 shards of a tank (item nType 26, `iReuseB` = tank, container 3) are
//! exchanged for that tank Lv.1, as every shard's description says ("Thu thập 100 Mảnh … để đổi
//! Tank … tại mục ĐỔI > TANK ITEM"). Only tanks with a ported kit are offered.

use crate::db::DbStore;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

pub const SHARDS_PER_TANK: i64 = 100;

struct ShardTank {
    tank_id: u32,
    shard_id: u32,
    shard_name: String,
}

fn shard_tanks(conn: &Connection) -> Vec<ShardTank> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT nItemId, COALESCE(szName,''), COALESCE(iReuseB,'') FROM client_ItemTemplate_table
         WHERE nType = '26' ORDER BY CAST(nItemId AS INTEGER)",
    ) else {
        return Vec::new();
    };
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
    });
    let mut out: Vec<ShardTank> = Vec::new();
    for (id, name, tank) in rows.into_iter().flatten().flatten() {
        let (Ok(shard_id), Ok(tank_id)) = (id.trim().parse::<u32>(), tank.trim().parse::<u32>()) else {
            continue;
        };
        if !crate::engine::kits::is_ported(tank_id as i64) || out.iter().any(|s| s.tank_id == tank_id) {
            continue;
        }
        out.push(ShardTank { tank_id, shard_id, shard_name: name });
    }
    out.sort_by_key(|s| s.tank_id);
    out
}

fn int(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(|x| x.as_i64()).unwrap_or(0)
}

fn shard_count(inv: &Map<String, Value>, shard_id: u32) -> i64 {
    inv.get("3")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|it| {
                    int(it, "template_id") as u32 == shard_id && int(it, "count") > 0 && int(it, "life_time") == 0
                })
                .map(|it| int(it, "count"))
                .sum()
        })
        .unwrap_or(0)
}

fn owned_tanks(conn: &Connection, pid: u64) -> std::collections::HashSet<u32> {
    let mut out = std::collections::HashSet::new();
    if let Ok(mut stmt) = conn.prepare("SELECT tank_id FROM garage WHERE profile_id = ?1") {
        if let Ok(rows) = stmt.query_map(params![pid as i64], |r| r.get::<_, i64>(0)) {
            out.extend(rows.flatten().map(|t| t as u32));
        }
    }
    out
}

/// `GET /api/exchange/tank-items`
pub fn list(db: &DbStore, pid: u64) -> Value {
    db.with_conn(|c| {
        let inv = crate::py_storage::read_inventory(c, pid).unwrap_or_default();
        let owned = owned_tanks(c, pid);
        let items: Vec<Value> = shard_tanks(c)
            .into_iter()
            .map(|s| {
                let have = shard_count(&inv, s.shard_id);
                json!({
                    "tankId": s.tank_id,
                    "tankName": DbStore::tank_display_name(s.tank_id),
                    "shardId": s.shard_id,
                    "shardName": s.shard_name,
                    "have": have,
                    "need": SHARDS_PER_TANK,
                    "owned": owned.contains(&s.tank_id),
                    "canExchange": have >= SHARDS_PER_TANK && !owned.contains(&s.tank_id),
                })
            })
            .collect();
        Ok(json!({ "success": true, "need": SHARDS_PER_TANK, "items": items }))
    })
    .unwrap_or_else(|e| json!({ "success": false, "message": e }))
}

/// `POST /api/exchange/tank-item {tankId}`: all-or-nothing. Returns the new list on success.
pub fn exchange(db: &DbStore, pid: u64, tank_id: u32) -> Result<Value, String> {
    db.with_conn_mut(|conn| {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let spec = shard_tanks(&tx)
            .into_iter()
            .find(|s| s.tank_id == tank_id)
            .ok_or_else(|| "Tank này chưa mở đổi bằng mảnh.".to_string())?;
        if owned_tanks(&tx, pid).contains(&tank_id) {
            return Err(format!("Bạn đã sở hữu {}.", DbStore::tank_display_name(tank_id)));
        }
        let mut inv = crate::py_storage::read_inventory(&tx, pid)
            .ok_or_else(|| "Túi đồ chưa được khởi tạo.".to_string())?;
        let have = shard_count(&inv, spec.shard_id);
        if have < SHARDS_PER_TANK {
            return Err(format!(
                "Chưa đủ {} (cần {}, hiện có {}).",
                spec.shard_name, SHARDS_PER_TANK, have
            ));
        }
        let mut remain = SHARDS_PER_TANK;
        if let Some(arr) = inv.get_mut("3").and_then(|v| v.as_array_mut()) {
            for it in arr.iter_mut() {
                if remain <= 0 {
                    break;
                }
                if int(it, "template_id") as u32 == spec.shard_id && int(it, "count") > 0 && int(it, "life_time") == 0 {
                    let take = remain.min(int(it, "count"));
                    it["count"] = json!(int(it, "count") - take);
                    remain -= take;
                }
            }
            arr.retain(|it| int(it, "count") > 0);
        }
        crate::py_storage::write_inventory(&tx, pid, &inv)?;

        let max_ord: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(ordinal), -1) FROM garage WHERE profile_id = ?1",
                params![pid as i64],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or(-1);
        let now_s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let uuid = format!("shard-tank-{}-{}-{}", pid, tank_id, now_s);
        let data = json!({
            "uuid": uuid,
            "tank_id": tank_id,
            "level": 1,
            "exp": 0,
            "ext_flag": 0,
            "stth_level": 0,
            "stth_count": 0,
            "external_id": crate::tank_skins::tier_for_level(tank_id as i64, 1),
            "halo_id": 0,
            "skin_frame_type": 0,
            "cont_type": 0,
            "own_time": now_s,
        })
        .to_string();
        tx.execute(
            "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![pid as i64, max_ord + 1, uuid, tank_id as i64, data],
        )
        .map_err(|e| format!("Không thể thêm tank vào gara: {}", e))?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    })?;
    let mut out = list(db, pid);
    out["message"] = json!(format!(
        "Đổi thành công {}! Tank đã vào Gara.",
        DbStore::tank_display_name(tank_id)
    ));
    out["granted"] = json!([{ "kind": "tank", "id": tank_id, "name": DbStore::tank_display_name(tank_id) }]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hundred_shards_become_the_tank_once() {
        let tmp = std::env::temp_dir().join(format!(
            "bb_tank_exchange_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3"),
            &tmp,
        )
        .expect("copy test db");
        let db = DbStore::open(&tmp).expect("open");
        let sess = db.register("shard_user", "secret123").expect("register");
        let pid = sess.profile_id;
        let (tank, shard) = db
            .with_conn(|c| Ok(shard_tanks(c).first().map(|s| (s.tank_id, s.shard_id))))
            .unwrap()
            .expect("a ported tank with shards");
        // Test accounts start with many tanks: make sure this one is not owned.
        db.with_conn(|c| {
            c.execute("DELETE FROM garage WHERE profile_id=?1 AND tank_id=?2", params![pid as i64, tank as i64])
                .map_err(|e| e.to_string())?;
            Ok(())
        })
        .unwrap();
        // Initialize inventory if needed, then give 99 shards: not enough.
        db.with_conn(|c| {
            let mut inv = crate::py_storage::read_inventory(c, pid).unwrap_or_default();
            let bag = inv.entry("3").or_insert_with(|| json!([]));
            bag.as_array_mut().unwrap().push(json!({
                "template_id": shard, "count": 99, "life_time": 0, "slot_no": 0,
                "uuid": "t-shard", "level": 0, "exp": 0, "ext_flag": 0,
            }));
            crate::py_storage::write_inventory(c, pid, &inv)
        })
        .unwrap();
        assert!(exchange(&db, pid, tank).is_err());
        db.with_conn(|c| {
            let mut inv = crate::py_storage::read_inventory(c, pid).unwrap();
            for it in inv.get_mut("3").unwrap().as_array_mut().unwrap() {
                if int(it, "template_id") as u32 == shard {
                    it["count"] = json!(130);
                }
            }
            crate::py_storage::write_inventory(c, pid, &inv)
        })
        .unwrap();
        let out = exchange(&db, pid, tank).expect("exchange");
        assert_eq!(out["success"], true);
        assert!(db.load_garage_tanks(pid).unwrap().iter().any(|t| t.tank_id == tank));
        let left = db
            .with_conn(|c| Ok(shard_count(&crate::py_storage::read_inventory(c, pid).unwrap(), shard)))
            .unwrap();
        assert_eq!(left, 30);
        // Already owned now: refused, shards untouched.
        assert!(exchange(&db, pid, tank).is_err());
        let _ = std::fs::remove_file(&tmp);
    }
}
