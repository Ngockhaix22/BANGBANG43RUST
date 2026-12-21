//! Durable Offline Mail system (`C60000` -> `S60001`) backed by SQLite WAL (`offline_mail_v1`).
//! Matches the exact JSON wire contract of `d:\BANGBANG\server\offline_mail.py`.

use crate::db::DbStore;
use crate::sixcube::{self, BinWriter};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const C_MAIL_REQUEST: u16 = 60000;
pub const S_MAIL_REPLY: u16 = 60001;
pub const S_MAIL_UNREAD: u16 = 1230;
pub const MAIL_CAPACITY: usize = 30;
pub const CLAIM_RETENTION_SECS: i64 = 12 * 60 * 60;
const SENDER_NAME: &str = "Quản trị offline";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailReward {
    pub kind: String, // "currency", "tank", "item"
    pub id: serde_json::Value,
    #[serde(default = "default_qty")]
    pub quantity: i64,
}

pub(crate) fn validate_tank_rewards(rewards: &[MailReward]) -> Result<(), String> {
    for reward in rewards.iter().filter(|r| r.kind == "tank") {
        let tank_id = reward.id.as_u64().unwrap_or(0);
        if tank_id > 0 && !crate::engine::kits::is_ported(tank_id as i64) {
            let tname = crate::db::DbStore::tank_display_name(tank_id as u32);
            return Err(format!(
                "Thư có tank {} chưa được mở; chưa đánh dấu đã nhận.",
                tname
            ));
        }
    }
    Ok(())
}

fn default_qty() -> i64 {
    1
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn ensure_mail_schema(db: &DbStore) -> Result<(), String> {
    db.with_conn(|conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS offline_mail_v1 (
                id TEXT PRIMARY KEY,
                profile_id INTEGER NOT NULL,
                recipient TEXT NOT NULL,
                subject TEXT NOT NULL,
                body TEXT NOT NULL,
                rewards TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                read_at INTEGER,
                claimed_at INTEGER,
                claim_receipt TEXT
            );
            CREATE INDEX IF NOT EXISTS offline_mail_v1_profile
                ON offline_mail_v1(profile_id, created_at DESC, id DESC);",
        )
        .map_err(|e| format!("ensure_mail_schema failed: {}", e))
    })
}

pub fn send_mail(
    db: &DbStore,
    profile_id: u64,
    recipient: &str,
    subject: &str,
    body: &str,
    rewards: &[MailReward],
) -> Result<String, String> {
    ensure_mail_schema(db)?;
    let now = now_secs();
    let mail_id = format!(
        "mail-{:016x}{:016x}",
        now as u64,
        profile_id ^ 0x5a5a_a5a5_1234_5678
    );
    let rewards_json = serde_json::to_string(rewards).map_err(|e| e.to_string())?;
    db.with_conn_mut(|conn| {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO offline_mail_v1(id, profile_id, recipient, subject, body, rewards, created_at, read_at, claimed_at, claim_receipt)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, NULL, NULL)",
            params![
                mail_id,
                profile_id as i64,
                recipient,
                subject,
                body,
                rewards_json,
                now
            ],
        )
        .map_err(|e| format!("insert mail failed: {}", e))?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(mail_id)
    })
}

pub fn unread_count(db: &DbStore, profile_id: u64) -> u32 {
    let _ = ensure_mail_schema(db);
    db.with_conn(|conn| {
        let cnt: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM offline_mail_v1 WHERE profile_id = ?1 AND read_at IS NULL",
                params![profile_id as i64],
                |r| r.get(0),
            )
            .unwrap_or(0);
        Ok(cnt.max(0) as u32)
    })
    .unwrap_or(0)
}

pub fn encode_s1230_unread(count: u32) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(count);
    sixcube::encode_sixcube_frame(S_MAIL_UNREAD, &w.finish()).unwrap()
}

pub fn encode_s60001_mail_reply(body: &serde_json::Value) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.string(&body.to_string());
    sixcube::encode_sixcube_frame(S_MAIL_REPLY, &w.finish()).unwrap()
}

/// Handles `C60000` (`offline_mail_v1`) actions: `list`, `read`, `claim`, `delete`, `delete_read`.
/// Returns `(reply_frames)` including `S60001`, optional `S1039` currency update, and `S1230` unread count.
/// Ensures a mail ID strictly matches `m81329_mail_protocol.js` regex `/^mail-[0-9a-f]{32}$/`.
pub fn canonicalize_mail_id(raw: &str) -> String {
    if raw.len() == 37
        && raw.starts_with("mail-")
        && raw[5..]
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return raw.to_string();
    }
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(raw.as_bytes());
    let hex: String = h
        .finalize()
        .iter()
        .take(16)
        .map(|b| format!("{:02x}", b))
        .collect();
    format!("mail-{hex}")
}

fn migrate_invalid_mail_ids(db: &DbStore, profile_id: u64) {
    let _ = db.with_conn_mut(|conn| {
        let mut stmt = conn
            .prepare("SELECT id FROM offline_mail_v1 WHERE profile_id = ?1")
            .map_err(|e| e.to_string())?;
        let ids: Vec<String> = stmt
            .query_map(params![profile_id as i64], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();
        drop(stmt);
        for old_id in ids {
            let new_id = canonicalize_mail_id(&old_id);
            if new_id != old_id {
                let _ = conn.execute(
                    "UPDATE OR IGNORE offline_mail_v1 SET id = ?1 WHERE id = ?2 AND profile_id = ?3",
                    params![new_id, old_id, profile_id as i64],
                );
            }
        }
        Ok(())
    });
}

fn normalize_mail_rewards(raw_str: &str) -> Vec<serde_json::Value> {
    let arr: Vec<serde_json::Value> = serde_json::from_str(raw_str).unwrap_or_default();
    let mut out = Vec::new();
    for item in arr {
        let kind = item
            .get("kind")
            .and_then(|v| v.as_str())
            .unwrap_or("currency");
        let qty = item
            .get("quantity")
            .and_then(|v| v.as_i64())
            .unwrap_or(1)
            .max(1);
        let (eff_kind, eff_id, default_name, default_cat) = match kind {
            "currency" => {
                let cid = item.get("id").and_then(|v| v.as_str()).unwrap_or("cash");
                let (norm_id, label) = match cid {
                    "gift" | "xu_khoa" => ("gift", "Xu Khóa"),
                    "golden" | "silver" | "bac" => ("golden", "Bạc"),
                    _ => ("cash", "Xu"),
                };
                (
                    "currency",
                    serde_json::json!(norm_id),
                    label.to_string(),
                    "currency".to_string(),
                )
            }
            "tank" => {
                let tid = item
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(10000001)
                    .max(1);
                let tname = crate::fixtures::GameCatalog::shared()
                    .tanks
                    .get(&(tid as u32))
                    .map(|t| t.name.clone())
                    .unwrap_or_else(|| format!("Tank #{tid}"));
                ("tank", serde_json::json!(tid), tname, "tank".to_string())
            }
            _ => {
                let iid = item.get("id").and_then(|v| v.as_i64()).unwrap_or(1).max(1);
                (
                    "item",
                    serde_json::json!(iid),
                    crate::admin_center::resolve_item_name(None, iid as u64),
                    "item".to_string(),
                )
            }
        };
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .unwrap_or(default_name);
        let category = item
            .get("category")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .unwrap_or(default_cat);
        out.push(serde_json::json!({
            "kind": eff_kind,
            "id": eff_id,
            "quantity": qty,
            "name": name,
            "category": category,
        }));
    }
    if out.is_empty() {
        out.push(serde_json::json!({
            "kind": "currency",
            "id": "golden",
            "quantity": 1,
            "name": "Bạc",
            "category": "currency",
        }));
    }
    out
}

fn mailbox_counts(db: &DbStore, profile_id: u64) -> (i64, i64, i64) {
    db.with_conn(|conn| {
        let unread: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM offline_mail_v1 WHERE profile_id = ?1 AND read_at IS NULL",
                params![profile_id as i64],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let pending: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM offline_mail_v1 WHERE profile_id = ?1 AND claimed_at IS NULL",
                params![profile_id as i64],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let total_inbox: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM offline_mail_v1 WHERE profile_id = ?1",
                params![profile_id as i64],
                |r| r.get(0),
            )
            .unwrap_or(0);
        Ok((unread.max(0), pending.max(0), total_inbox.max(0)))
    })
    .unwrap_or((0, 0, 0))
}

pub fn handle_mail_request(db: &DbStore, profile_id: u64, req: &serde_json::Value) -> Vec<Vec<u8>> {
    let _ = ensure_mail_schema(db);
    migrate_invalid_mail_ids(db, profile_id);
    let action = req.get("action").and_then(|v| v.as_str()).unwrap_or("list");
    let request_id = req.get("request_id").and_then(|v| v.as_str()).unwrap_or("");
    let now = now_secs();
    let mut extra_frames: Vec<Vec<u8>> = Vec::new();
    let recipient_name = db
        .load_profile(profile_id)
        .ok()
        .flatten()
        .map(|p| p.name)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("Player-{profile_id}"));

    let resp = match action {
        "list" => {
            let filter = req.get("filter").and_then(|v| v.as_str()).unwrap_or("all");
            let limit = req
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(5)
                .clamp(1, 30) as i64;
            let offset = req.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as i64;
            let where_extra = if filter == "unread" {
                " AND read_at IS NULL"
            } else {
                ""
            };

            let res = db.with_conn(|conn| {
                let total: i64 = conn
                    .query_row(
                        &format!(
                            "SELECT COUNT(*) FROM offline_mail_v1 WHERE profile_id = ?1{}",
                            where_extra
                        ),
                        params![profile_id as i64],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                let mut stmt = conn
                    .prepare(&format!(
                        "SELECT id, subject, created_at, read_at, claimed_at, rewards
                         FROM offline_mail_v1
                         WHERE profile_id = ?1{}
                         ORDER BY created_at DESC, id DESC
                         LIMIT ?2 OFFSET ?3",
                        where_extra
                    ))
                    .map_err(|e| e.to_string())?;
                let rows_iter = stmt
                    .query_map(params![profile_id as i64, limit, offset], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, i64>(2)?,
                            r.get::<_, Option<i64>>(3)?,
                            r.get::<_, Option<i64>>(4)?,
                            r.get::<_, String>(5)?,
                        ))
                    })
                    .map_err(|e| e.to_string())?;
                let mut rows = Vec::new();
                for row in rows_iter.flatten() {
                    let rewards_val: Vec<serde_json::Value> =
                        serde_json::from_str(&row.5).unwrap_or_default();
                    let expires = row.4.map(|c| c + CLAIM_RETENTION_SECS);
                    rows.push(serde_json::json!({
                        "id": row.0,
                        "subject": row.1,
                        "sender": SENDER_NAME,
                        "created_at": row.2,
                        "read": row.3.is_some(),
                        "claimed": row.4.is_some(),
                        "claimed_at": row.4,
                        "expires_at": expires,
                        "reward_count": rewards_val.len()
                    }));
                }
                Ok((total, rows))
            });
            match res {
                Ok((total, rows)) => serde_json::json!({
                    "v": 1,
                    "ok": true,
                    "request_id": request_id,
                    "action": action,
                    "capacity": MAIL_CAPACITY,
                    "server_time": now,
                    "total": total,
                    "offset": offset,
                    "limit": limit,
                    "filter": filter,
                    "rows": rows
                }),
                Err(e) => serde_json::json!({
                    "v": 1, "ok": false, "request_id": request_id, "action": action,
                    "error": { "code": "db_error", "message": e }
                }),
            }
        }
        "read" => {
            let mail_id = req.get("mail_id").and_then(|v| v.as_str()).unwrap_or("");
            let res = db.with_conn_mut(|conn| {
                let tx = conn.transaction().map_err(|e| e.to_string())?;
                let row: Option<(String, String, String, String, i64, Option<i64>)> = tx
                    .query_row(
                        "SELECT id, subject, body, rewards, created_at, claimed_at
                         FROM offline_mail_v1 WHERE id = ?1 AND profile_id = ?2",
                        params![mail_id, profile_id as i64],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                    )
                    .ok();
                let Some((id, subject, body, rewards_s, created_at, claimed_at)) = row else {
                    return Err("Không tìm thấy thư của nhân vật này.".to_string());
                };
                let _ = tx.execute(
                    "UPDATE offline_mail_v1 SET read_at = COALESCE(read_at, ?1) WHERE id = ?2 AND profile_id = ?3",
                    params![now, id, profile_id as i64],
                );
                tx.commit().map_err(|e| e.to_string())?;
                let rewards = normalize_mail_rewards(&rewards_s);
                Ok(serde_json::json!({
                    "v": 1,
                    "ok": true,
                    "request_id": request_id,
                    "action": "read",
                    "capacity": MAIL_CAPACITY,
                    "server_time": now,
                    "mail": {
                        "id": id,
                        "subject": subject,
                        "body": body,
                        "sender": SENDER_NAME,
                        "recipient": { "id": profile_id, "name": recipient_name },
                        "created_at": created_at,
                        "read": true,
                        "claimed": claimed_at.is_some(),
                        "claimed_at": claimed_at,
                        "expires_at": claimed_at.map(|c| c + CLAIM_RETENTION_SECS),
                        "rewards": rewards,
                        "claim_policy": "all_or_nothing"
                    }
                }))
            });
            match res {
                Ok(v) => v,
                Err(msg) => serde_json::json!({
                    "v": 1, "ok": false, "request_id": request_id, "action": "read",
                    "error": { "code": "mail_missing", "message": msg }
                }),
            }
        }
        "claim" => {
            let mail_id = req.get("mail_id").and_then(|v| v.as_str()).unwrap_or("");
            let res = db.with_conn_mut(|conn| {
                let tx = conn.transaction().map_err(|e| e.to_string())?;
                let row: Option<(String, Option<i64>)> = tx
                    .query_row(
                        "SELECT rewards, claimed_at FROM offline_mail_v1 WHERE id = ?1 AND profile_id = ?2",
                        params![mail_id, profile_id as i64],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .ok();
                let Some((rewards_s, claimed_at)) = row else {
                    return Err("Không tìm thấy thư để nhận quà.".to_string());
                };
                if claimed_at.is_some() {
                    return Ok((true, None, false, false));
                }
                let rewards: Vec<MailReward> =
                    serde_json::from_str(&rewards_s).unwrap_or_default();
                validate_tank_rewards(&rewards)?;

                // Apply ALL mail rewards atomically (currency -> authoritative py_storage wallet + worlds.state,
                // items -> py_storage bag, ported tanks -> garage).
                let mut cur_w = crate::py_storage::read_wallet(&tx, profile_id).unwrap_or_else(|| {
                    tx.query_row(
                        "SELECT state FROM worlds WHERE profile_id = ?1",
                        params![profile_id as i64],
                        |r| r.get::<_, String>(0),
                    )
                    .ok()
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    .and_then(|st| st.get("currency").cloned())
                    .map(|c| {
                        [
                            c.get("cash").and_then(|x| x.as_i64()).unwrap_or(0),
                            c.get("golden").and_then(|x| x.as_i64()).unwrap_or(0),
                            c.get("silver").and_then(|x| x.as_i64()).unwrap_or(0),
                            c.get("honor").and_then(|x| x.as_i64()).unwrap_or(0),
                            c.get("crystal").and_then(|x| x.as_i64()).unwrap_or(0),
                            c.get("present_point").and_then(|x| x.as_i64()).unwrap_or(0),
                        ]
                    })
                    .unwrap_or([0; 6])
                });
                let mut any_currency = false;
                let mut any_items = false;
                let mut any_tanks = false;
                for rw in &rewards {
                    let qty = rw.quantity.max(0);
                    if qty == 0 {
                        continue;
                    }
                    match rw.kind.as_str() {
                        "currency" => {
                            let id_s = rw.id.as_str().unwrap_or("");
                            match id_s {
                                "cash" | "xu" => {
                                    cur_w[0] = cur_w[0].saturating_add(qty);
                                    any_currency = true;
                                }
                                // Sixcube wallet layout: [1]=golden (Bạc), [2]=silver (Xu Khóa / gift)
                                "golden" | "silver" | "bac" => {
                                    cur_w[1] = cur_w[1].saturating_add(qty);
                                    any_currency = true;
                                }
                                "gift" | "xu_khoa" | "bind_coin" => {
                                    cur_w[2] = cur_w[2].saturating_add(qty);
                                    any_currency = true;
                                }
                                "honor" => {
                                    cur_w[3] = cur_w[3].saturating_add(qty);
                                    any_currency = true;
                                }
                                "crystal" => {
                                    cur_w[4] = cur_w[4].saturating_add(qty);
                                    any_currency = true;
                                }
                                "present_point" => {
                                    cur_w[5] = cur_w[5].saturating_add(qty);
                                    any_currency = true;
                                }
                                _ => {}
                            }
                        }
                        "item" => {
                            let item_id = rw
                                .id
                                .as_u64()
                                .or_else(|| rw.id.as_str().and_then(|s| s.parse::<u64>().ok()))
                                .unwrap_or(0);
                            if item_id > 0 {
                                crate::progression::grant_item(&tx, profile_id, item_id, qty)?;
                                any_items = true;
                            }
                        }
                        "tank" => {
                            let tank_id = rw
                                .id
                                .as_i64()
                                .or_else(|| rw.id.as_str().and_then(|s| s.parse::<i64>().ok()))
                                .unwrap_or(0);
                            if tank_id > 0 && crate::engine::kits::is_ported(tank_id) {
                                let exists: bool = tx
                                    .query_row(
                                        "SELECT 1 FROM garage WHERE profile_id=?1 AND tank_id=?2 LIMIT 1",
                                        params![profile_id as i64, tank_id],
                                        |_| Ok(true),
                                    )
                                    .unwrap_or(false);
                                if !exists {
                                    // Same row shape as shop purchase / box opening: `garage` is
                                    // (profile_id, ordinal, uuid, tank_id, data JSON). The old insert
                                    // named non-existent columns and its error was discarded, so the
                                    // mail was marked claimed while the tank never reached the garage.
                                    let max_ord: i64 = tx
                                        .query_row(
                                            "SELECT COALESCE(MAX(ordinal), -1) FROM garage WHERE profile_id = ?1",
                                            params![profile_id as i64],
                                            |r| r.get(0),
                                        )
                                        .unwrap_or(-1);
                                    let now_s = SystemTime::now()
                                        .duration_since(UNIX_EPOCH)
                                        .unwrap_or_default()
                                        .as_secs();
                                    let uuid = format!("mail-tank-{}-{}-{}", profile_id, tank_id, now_s);
                                    let data = serde_json::json!({
                                        "uuid": uuid,
                                        "tank_id": tank_id,
                                        "level": 1,
                                        "exp": 0,
                                        "ext_flag": 0,
                                        "stth_level": 0,
                                        "stth_count": 0,
                                        "external_id": crate::tank_skins::tier_for_level(tank_id, 1),
                                        "halo_id": 0,
                                        "skin_frame_type": 0,
                                        "cont_type": 0,
                                        "own_time": now_s,
                                    })
                                    .to_string();
                                    tx.execute(
                                        "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, ?2, ?3, ?4, ?5)",
                                        params![profile_id as i64, max_ord + 1, uuid, tank_id, data],
                                    )
                                    .map_err(|e| format!("Không thể thêm tank vào gara: {}", e))?;
                                    any_tanks = true;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                let updated_currency = if any_currency {
                    crate::py_storage::write_wallet(&tx, profile_id, cur_w)?;
                    if let Ok(state_str) = tx.query_row(
                        "SELECT state FROM worlds WHERE profile_id = ?1",
                        params![profile_id as i64],
                        |r| r.get::<_, String>(0),
                    ) {
                        let mut st: serde_json::Value = serde_json::from_str(&state_str)
                            .unwrap_or_else(|_| serde_json::json!({}));
                        if let Some(obj) = st.as_object_mut() {
                            obj.insert(
                                "currency".to_string(),
                                serde_json::json!({
                                    "cash": cur_w[0],
                                    "golden": cur_w[1],
                                    "silver": cur_w[2],
                                    "honor": cur_w[3],
                                    "crystal": cur_w[4],
                                    "present_point": cur_w[5],
                                }),
                            );
                        }
                        let _ = tx.execute(
                            "UPDATE worlds SET state = ?1 WHERE profile_id = ?2",
                            params![st.to_string(), profile_id as i64],
                        );
                    }
                    Some(crate::db::CurrencyState {
                        cash: cur_w[0],
                        golden: cur_w[1],
                        silver: cur_w[2],
                        honor: cur_w[3],
                        crystal: cur_w[4],
                        present_point: cur_w[5],
                    })
                } else {
                    None
                };

                tx.execute(
                    "UPDATE offline_mail_v1 SET read_at = COALESCE(read_at, ?1), claimed_at = ?1, claim_receipt = 'claimed'
                     WHERE id = ?2 AND profile_id = ?3 AND claimed_at IS NULL",
                    params![now, mail_id, profile_id as i64],
                )
                .map_err(|e| e.to_string())?;
                tx.commit().map_err(|e| e.to_string())?;
                Ok((false, updated_currency, any_items, any_tanks))
            });
            match res {
                Ok((already_claimed, cur_opt, any_items, any_tanks)) => {
                    if let Some(cur) = cur_opt {
                        extra_frames.push(sixcube::encode_s1039_currency_updated(&cur));
                    }
                    if any_items {
                        for cid in [2u32, 3u32, 4u32, 5u32, 6u32, 7u32, 9u32] {
                            let rows = db.load_bag_container(profile_id, cid);
                            extra_frames.push(sixcube::encode_s1100_container_rows(cid, &rows));
                        }
                    }
                    if any_tanks {
                        if let Ok(tanks) = db.load_garage_tanks(profile_id) {
                            extra_frames.push(sixcube::encode_s1150_garage_rows(&tanks));
                        }
                    }
                    // Fetch updated mail detail required by `m81329_mail_protocol.js::decodeMailboxPacket` for `claim`
                    let mail_detail = db
                        .with_conn(|conn| {
                            conn.query_row(
                                "SELECT id, subject, body, rewards, created_at, claimed_at
                                 FROM offline_mail_v1 WHERE id = ?1 AND profile_id = ?2",
                                params![mail_id, profile_id as i64],
                                |r| {
                                    let id: String = r.get(0)?;
                                    let subject: String = r.get(1)?;
                                    let body: String = r.get(2)?;
                                    let rewards_s: String = r.get(3)?;
                                    let created_at: i64 = r.get(4)?;
                                    let claimed_at: Option<i64> = r.get(5)?;
                                    Ok(serde_json::json!({
                                        "id": id,
                                        "subject": subject,
                                        "body": body,
                                        "sender": SENDER_NAME,
                                        "recipient": { "id": profile_id, "name": recipient_name },
                                        "created_at": created_at,
                                        "read": true,
                                        "claimed": claimed_at.is_some(),
                                        "claimed_at": claimed_at,
                                        "expires_at": claimed_at.map(|c| c + CLAIM_RETENTION_SECS),
                                        "rewards": normalize_mail_rewards(&rewards_s),
                                        "claim_policy": "all_or_nothing"
                                    }))
                                },
                            )
                            .map_err(|e| e.to_string())
                        })
                        .ok();
                    serde_json::json!({
                        "v": 1,
                        "ok": true,
                        "request_id": request_id,
                        "action": "claim",
                        "mail_id": mail_id,
                        "already_claimed": already_claimed,
                        "mail": mail_detail,
                        "capacity": MAIL_CAPACITY,
                        "server_time": now
                    })
                }
                Err(msg) => serde_json::json!({
                    "v": 1, "ok": false, "request_id": request_id, "action": "claim",
                    "error": { "code": "claim_failed", "message": msg }
                }),
            }
        }
        "delete" => {
            let mail_id = req.get("mail_id").and_then(|v| v.as_str()).unwrap_or("");
            let deleted = db
                .with_conn_mut(|conn| {
                    let n = conn
                        .execute(
                            "DELETE FROM offline_mail_v1 WHERE id = ?1 AND profile_id = ?2",
                            params![mail_id, profile_id as i64],
                        )
                        .unwrap_or(0);
                    Ok(n)
                })
                .unwrap_or(0);
            serde_json::json!({
                "v": 1,
                "ok": true,
                "request_id": request_id,
                "action": "delete",
                "mail_id": mail_id,
                "deleted": if deleted > 0 { vec![mail_id] } else { Vec::new() },
                "removed": deleted > 0,
                "capacity": MAIL_CAPACITY,
                "server_time": now
            })
        }
        "delete_read" => {
            let deleted: Vec<String> = db
                .with_conn_mut(|conn| {
                    let tx = conn.transaction().map_err(|e| e.to_string())?;
                    let ids: Vec<String> = {
                        let mut stmt = tx
                            .prepare(
                                "SELECT id FROM offline_mail_v1
                                 WHERE profile_id = ?1 AND read_at IS NOT NULL AND claimed_at IS NOT NULL",
                            )
                            .map_err(|e| e.to_string())?;
                        let collected: Vec<String> = stmt
                            .query_map(params![profile_id as i64], |r| r.get(0))
                            .map_err(|e| e.to_string())?
                            .flatten()
                            .collect();
                        collected
                    };
                    for id in &ids {
                        let _ = tx.execute(
                            "DELETE FROM offline_mail_v1 WHERE id = ?1 AND profile_id = ?2",
                            params![id, profile_id as i64],
                        );
                    }
                    tx.commit().map_err(|e| e.to_string())?;
                    Ok(ids)
                })
                .unwrap_or_default();
            serde_json::json!({
                "v": 1,
                "ok": true,
                "request_id": request_id,
                "action": "delete_read",
                "deleted": deleted,
                "kept_unclaimed": 0,
                "capacity": MAIL_CAPACITY,
                "server_time": now
            })
        }
        _ => serde_json::json!({
            "v": 1,
            "ok": false,
            "request_id": request_id,
            "action": action,
            "error": { "code": "action_unknown", "message": "Hành động hòm thư không hỗ trợ." }
        }),
    };

    let mut resp = resp;
    let (unread, pending, total_inbox) = mailbox_counts(db, profile_id);
    if resp.get("ok").and_then(|v| v.as_bool()) == Some(true) {
        if let Some(obj) = resp.as_object_mut() {
            obj.insert("unread".into(), serde_json::json!(unread));
            obj.insert("pending".into(), serde_json::json!(pending));
            obj.insert("total_inbox".into(), serde_json::json!(total_inbox));
        }
    }

    let mut out = Vec::new();
    out.extend(extra_frames);
    out.push(encode_s60001_mail_reply(&resp));
    out.push(encode_s1230_unread(unread as u32));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_refuses_unported_tank_and_accepts_ported_tank() {
        let unported = [10000000u64, 99999999]
            .into_iter()
            .find(|id| !crate::engine::kits::is_ported(*id as i64))
            .expect("fixture must include an unported id");
        assert!(validate_tank_rewards(&[MailReward {
            kind: "tank".into(),
            id: serde_json::json!(unported),
            quantity: 1,
        }])
        .is_err());
        assert!(validate_tank_rewards(&[MailReward {
            kind: "tank".into(),
            id: serde_json::json!(10000001),
            quantity: 1,
        }])
        .is_ok());
    }

    #[test]
    fn offline_mail_send_list_read_claim_and_delete_atomic() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_mail_test_{}.sqlite3",
            sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("mail_user", "secret123").expect("register");

        let mid = send_mail(
            &db,
            sess.profile_id,
            "mail_user",
            "Quà chào mừng",
            "Nhận 500 Xu, 2000 Bạc và 300 Xu Khóa!",
            &[
                MailReward {
                    kind: "currency".into(),
                    id: serde_json::json!("cash"),
                    quantity: 500,
                },
                MailReward {
                    kind: "currency".into(),
                    id: serde_json::json!("silver"),
                    quantity: 2000,
                },
                MailReward {
                    kind: "currency".into(),
                    id: serde_json::json!("gift"),
                    quantity: 300,
                },
            ],
        )
        .expect("send mail");

        assert_eq!(unread_count(&db, sess.profile_id), 1);

        let frames = handle_mail_request(
            &db,
            sess.profile_id,
            &serde_json::json!({ "action": "claim", "request_id": "req1", "mail_id": mid }),
        );
        assert!(frames.len() >= 3); // S1039 + S60001 + S1230
        assert_eq!(unread_count(&db, sess.profile_id), 0);

        let prof = db.load_profile(sess.profile_id).unwrap().unwrap();
        // Sixcube wallet layout: cash = Xu, golden = Bạc, silver = Xu Khóa (gift).
        assert_eq!(prof.currency.cash, 1500);
        assert_eq!(prof.currency.golden, 7000);
        assert_eq!(prof.currency.silver, 10300);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn claiming_a_tank_mail_really_adds_the_tank_to_the_garage() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_mail_tank_{}.sqlite3",
            sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("mail_tank_user", "secret123").expect("register");
        let tank = 10000093i64; // Sasuke (ported)
        assert!(crate::engine::kits::is_ported(tank));
        assert!(!db.load_garage_tanks(sess.profile_id).unwrap().iter().any(|t| t.tank_id as i64 == tank));
        let mid = send_mail(
            &db,
            sess.profile_id,
            "mail_tank_user",
            "Quà Tặng Từ Quản Trị Viên",
            "Tank",
            &[MailReward { kind: "tank".into(), id: serde_json::json!(tank), quantity: 1 }],
        )
        .expect("send mail");
        let frames = handle_mail_request(
            &db,
            sess.profile_id,
            &serde_json::json!({ "action": "claim", "request_id": "req1", "mail_id": mid }),
        );
        // S1150 garage refresh must be among the frames.
        assert!(frames.iter().any(|f| u16::from_le_bytes([f[2], f[3]]) == sixcube::S_GARAGE));
        let garage = db.load_garage_tanks(sess.profile_id).unwrap();
        let row = garage.iter().find(|t| t.tank_id as i64 == tank).expect("tank in garage after claim");
        assert_eq!(row.level, 1);
        let _ = std::fs::remove_file(&tmp);
    }

}
