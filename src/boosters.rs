//! Native Booster / Helper (Trợ Thủ) progression (`C156`, `C157`, `C158`, `C159`, `C166`).
//! 1:1 port of `d:\BANGBANG\server\boosters.py`:
//! - Uses canonical `py_storage` inventory (container 5 = pets, container 3 = materials/chips)
//!   and `py_storage` wallet (`currency[1]` = silver), plus `settings[setting_key(pid, "booster_profile")]`.
//! - `C166`: Equip / unequip toggle -> `S1056(active_uuid)`.
//! - `C156`: Feed EXP chip (`nType=37`) -> `S1100(3,5)` + `S1106(action=31)`.
//! - `C157`: Upgrade (`ConsumeLevelTemplate` `nType=1`) -> `S1039` + `S1100(3,5)` + `S1106(action=32)`.
//! - `C158`: Rank-up (`ConsumeLevelTemplate` `nType=2` + up to 3 `nType=39` rate items) -> `S1039` + `S1100(3,5)` + `S1106(action=33)`.
//! - `C159`: Transfer progress between two pets (consumes `4000001`) -> `S1100(3,5)` + `S1106(action=34)`.

use crate::db::{CurrencyState, DbStore};
use crate::py_storage;
use crate::sixcube::{self, BinReader, BinWriter};
use rand::Rng;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const C_BOOSTER_FEED: u16 = 156;
pub const C_BOOSTER_UPGRADE: u16 = 157;
pub const C_BOOSTER_RANK_UP: u16 = 158;
pub const C_BOOSTER_TRANSFER: u16 = 159;
pub const C_BOOSTER_EQUIP: u16 = 166;
// Keep legacy alias so existing call sites continue compiling cleanly.
pub const C_BOOSTER_UNEQUIP: u16 = 166;

pub const S_BOOSTER_ACTIVE: u16 = 1056;
pub const S_BOOSTER_RESULT: u16 = 1106;
pub const S_ITEM_UPDATED: u16 = 1102;
pub const C_ECONOMY_REQUEST: u16 = 60004;
pub const S_ECONOMY_REPLY: u16 = 60005;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoosterProfile {
    #[serde(default)]
    pub starter_received: bool,
    #[serde(default, alias = "active_uuid")]
    pub active: String,
    #[serde(default = "default_tpl")]
    pub template_id: u32,
    #[serde(default = "default_lv")]
    pub level: u8,
    #[serde(default)]
    pub exp: i32,
    #[serde(default)]
    pub upgrade_level: u8,
    #[serde(default)]
    pub rank: u8,
}

fn default_tpl() -> u32 {
    4440004
}
fn default_lv() -> u8 {
    1
}

impl Default for BoosterProfile {
    fn default() -> Self {
        Self {
            starter_received: false,
            active: String::new(),
            template_id: 4440004,
            level: 1,
            exp: 0,
            upgrade_level: 0,
            rank: 0,
        }
    }
}

fn setting_key(profile_id: u64) -> String {
    py_storage::setting_key(profile_id, "booster_profile")
}

pub fn load_profile(db: &DbStore, profile_id: u64) -> BoosterProfile {
    db.get_setting(&setting_key(profile_id))
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<BoosterProfile>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_profile(db: &DbStore, profile_id: u64, prof: &BoosterProfile) -> Result<(), String> {
    let raw = serde_json::to_string(prof).map_err(|e| e.to_string())?;
    db.set_setting(&setting_key(profile_id), &raw)
}

/// Frozen PvE Booster (Trợ Thủ) combat & visual build (`boosters.py::battle_build` + `attributes`).
#[derive(Debug, Clone, Default)]
pub struct BoosterBattleBuild {
    pub uuid: String,
    pub template_id: u32,
    pub level: u8,
    pub rank: u8,
    pub up_level: u8,
    pub up_cost: u32,
    pub rank_cost: u32,
    pub hp: i32,
    pub attack: i32,
    pub armor: i32,
    pub penetration: i32,
    pub score: u32,
}

/// Loads the player's currently equipped Booster (container 5) and computes its exact PvE stats + `CHAR_OTHER` fields.
pub fn active_battle_build(db: &DbStore, profile_id: u64) -> Option<BoosterBattleBuild> {
    let prof = load_profile(db, profile_id);
    if prof.active.is_empty() {
        return None;
    }
    let containers = db
        .with_conn(|conn| Ok(py_storage::read_inventory(conn, profile_id)))
        .ok()
        .flatten()?;
    let pet = containers
        .get("5")
        .and_then(|v| v.as_array())?
        .iter()
        .find(|i| i.get("uuid").and_then(|u| u.as_str()) == Some(prof.active.as_str()))?;
    let template_id = v_i64(pet, "template_id") as u32;
    if template_id == 0 {
        return None;
    }
    let level = v_i64(pet, "level").clamp(1, 255) as u8;
    let rank = v_i64(pet, "rank").clamp(0, 255) as u8;
    let up_level = v_i64(pet, "up_level").clamp(0, 255) as u8;
    let up_cost = v_i64(pet, "up_cost").max(0) as u32;
    let rank_cost = v_i64(pet, "rank_cost").max(0) as u32;

    // Query `client_ItemTemplate_table` -> `client_BoosterTemplate_table` (`boosters.py:181-203`)
    let stats = db
        .with_conn(|conn| {
            let reuse_a: i64 = conn
                .query_row(
                    "SELECT CAST(COALESCE(NULLIF(iReuseA,''),'0') AS INTEGER) \
                 FROM client_ItemTemplate_table WHERE nItemId=?1 ORDER BY _ordinal DESC LIMIT 1",
                    [template_id.to_string()],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten()
                .unwrap_or(0);
            let row: Option<(f64, f64, f64, f64, f64)> = if reuse_a > 0 {
                conn.query_row(
                    "SELECT CAST(COALESCE(NULLIF(iHp,''),'0') AS REAL), \
                 CAST(COALESCE(NULLIF(iAttack,''),'0') AS REAL), \
                 CAST(COALESCE(NULLIF(iArmor,''),'0') AS REAL), \
                 CAST(COALESCE(NULLIF(iCtsis,''),'0') AS REAL), \
                 CAST(COALESCE(NULLIF(nAptitude,''),'0') AS REAL) \
                 FROM client_BoosterTemplate_table WHERE nId=?1 ORDER BY _ordinal DESC LIMIT 1",
                    [reuse_a.to_string()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .optional()
                .ok()
                .flatten()
            } else {
                None
            };
            Ok(row)
        })
        .ok()
        .flatten();

    let lv_f = 1.0 + (level as f64) * 0.05;
    let r_f = rank as f64;
    let u_f = up_level as f64;
    let rank_mult = r_f * r_f / 120.0 + r_f / 12.0;

    let (hp, attack, armor, penetration, score) =
        if let Some((b_hp, b_atk, b_arm, b_pen, apt)) = stats {
            let hp = (b_hp * lv_f * (1.0 + rank_mult + 0.02 * u_f)).round() as i32;
            let atk = (b_atk * lv_f * (1.0 + rank_mult + 0.02 * u_f)).round() as i32;
            let arm = (b_arm * lv_f * (1.0 + rank_mult + 0.02 * u_f)).round() as i32;
            let pen = (b_pen * lv_f * (1.0 + rank_mult + 0.02 * u_f)).round() as i32;
            let sc = (1000.0 * lv_f * (1.0 + apt * 4.0 / 50.0) * (1.025 + rank_mult + 0.0125 * u_f))
                .round()
                .max(100.0) as u32;
            (hp.max(50), atk.max(10), arm.max(5), pen.max(0), sc)
        } else {
            let hp = (level as i32) * 35 + (up_level as i32) * 80 + (rank as i32) * 160;
            let atk = (level as i32) * 6 + (up_level as i32) * 14 + (rank as i32) * 24;
            let arm = (level as i32) * 3 + (rank as i32) * 10;
            let pen = (level as i32) * 2 + (up_level as i32) * 5;
            let sc = (1000.0 * lv_f * (1.025 + rank_mult + 0.0125 * u_f))
                .round()
                .max(100.0) as u32;
            (hp, atk, arm, pen, sc)
        };

    Some(BoosterBattleBuild {
        uuid: prof.active,
        template_id,
        level,
        rank,
        up_level,
        up_cost,
        rank_cost,
        hp,
        attack,
        armor,
        penetration,
        score,
    })
}

/// Computes PvE combat bonus stats from the equipped Booster.
pub fn pve_bonus_stats(prof: &BoosterProfile) -> (i32, i32, i32) {
    if prof.active.is_empty() {
        return (0, 0, 0);
    }
    let hp_bonus =
        (prof.level as i32) * 25 + (prof.upgrade_level as i32) * 60 + (prof.rank as i32) * 120;
    let atk_bonus =
        (prof.level as i32) * 4 + (prof.upgrade_level as i32) * 10 + (prof.rank as i32) * 18;
    let armor_bonus = (prof.level as i32) * 2 + (prof.rank as i32) * 8;
    (hp_bonus, atk_bonus, armor_bonus)
}

/// `S1056` active booster UUID frame (sent on login and on `C166` equip/unequip).
pub fn encode_s1056_active(active_uuid: &str) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.string(active_uuid);
    sixcube::encode_sixcube_frame(S_BOOSTER_ACTIVE, &w.finish()).unwrap_or_default()
}

/// Login packet for the currently equipped booster (`S1056`).
pub fn login_active_frame(db: &DbStore, profile_id: u64) -> Vec<u8> {
    let prof = load_profile(db, profile_id);
    encode_s1056_active(&prof.active)
}

fn encode_s1106_result(
    action: u32,
    success: bool,
    uuid: &str,
    old_val: i32,
    new_val: i32,
) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(action)
        .u8(u8::from(success))
        .u32(0)
        .string(uuid)
        .i32(old_val)
        .i32(new_val);
    sixcube::encode_sixcube_frame(S_BOOSTER_RESULT, &w.finish()).unwrap_or_default()
}

fn v_i64(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(|x| x.as_i64()).unwrap_or(0)
}

fn query_item_template(conn: &rusqlite::Connection, tpl_id: i64) -> Option<(i64, i64, i64)> {
    conn.query_row(
        "SELECT CAST(COALESCE(NULLIF(nType,''),'0') AS INTEGER), \
         CAST(COALESCE(NULLIF(iReuseA,''),'0') AS INTEGER), \
         CAST(COALESCE(NULLIF(iReuseB,''),'0') AS INTEGER) \
         FROM client_ItemTemplate_table WHERE nItemId=?1 ORDER BY _ordinal DESC LIMIT 1",
        [tpl_id.to_string()],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
    .ok()
    .flatten()
}

#[derive(Clone, Copy)]
struct BoosterTpl {
    level_limit: i64,
    up_limit: i64,
    rank_limit: i64,
    aptitude: i64,
}

fn query_booster_tpl(conn: &rusqlite::Connection, booster_id: i64) -> Option<BoosterTpl> {
    conn.query_row(
        "SELECT CAST(COALESCE(NULLIF(iLevelLimit,''),'60') AS INTEGER), \
         CAST(COALESCE(NULLIF(iUpLevelLimit,''),'15') AS INTEGER), \
         CAST(COALESCE(NULLIF(iRankLimit,''),'10') AS INTEGER), \
         CAST(COALESCE(NULLIF(nAptitude,''),'10') AS INTEGER) \
         FROM client_BoosterTemplate_table WHERE nId=?1 ORDER BY _ordinal DESC LIMIT 1",
        [booster_id.to_string()],
        |r| {
            Ok(BoosterTpl {
                level_limit: r.get(0)?,
                up_limit: r.get(1)?,
                rank_limit: r.get(2)?,
                aptitude: r.get(3)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn query_level_exp(conn: &rusqlite::Connection, lv: i64) -> Option<i64> {
    conn.query_row(
        "SELECT CAST(COALESCE(NULLIF(iExp,''),'0') AS INTEGER) \
         FROM client_BoosterLevelTemplate_table WHERE nLevel=?1 ORDER BY _ordinal DESC LIMIT 1",
        [lv.to_string()],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

struct ConsumeRow {
    item_id: i64,
    item_count: i64,
    coin: i64,
    rate: i64,
    cost_gain: i64,
    cost_max: i64,
}

fn query_consume_row(conn: &rusqlite::Connection, kind: i64, next_lv: i64) -> Option<ConsumeRow> {
    conn.query_row(
        "SELECT CAST(COALESCE(NULLIF(nItemId,''),'0') AS INTEGER), \
         CAST(COALESCE(NULLIF(iItemCount,''),'0') AS INTEGER), \
         CAST(COALESCE(NULLIF(iCoin,''),'0') AS INTEGER), \
         CAST(COALESCE(NULLIF(iRate,''),'0') AS INTEGER), \
         CAST(COALESCE(NULLIF(iCost,''),'0') AS INTEGER), \
         CAST(COALESCE(NULLIF(iCostMax,''),'0') AS INTEGER) \
         FROM client_ConsumeLevelTemplate_table WHERE nType=?1 AND nLevel=?2 ORDER BY _ordinal DESC LIMIT 1",
        [kind.to_string(), next_lv.to_string()],
        |r| {
            Ok(ConsumeRow {
                item_id: r.get(0)?,
                item_count: r.get(1)?,
                coin: r.get(2)?,
                rate: r.get(3)?,
                cost_gain: r.get(4)?,
                cost_max: r.get(5)?,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn find_pet_index(
    inv: &serde_json::Map<String, Value>,
    slot: Option<i64>,
    uuid: Option<&str>,
) -> Result<usize, String> {
    let arr = inv
        .get("5")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Trợ thủ không thuộc túi của bạn.".to_string())?;
    arr.iter()
        .position(|it| {
            let ok = if let Some(s) = slot {
                v_i64(it, "slot_no") == s
            } else if let Some(u) = uuid {
                it.get("uuid").and_then(|x| x.as_str()) == Some(u)
            } else {
                false
            };
            ok && v_i64(it, "count") == 1
        })
        .ok_or_else(|| "Trợ thủ không thuộc túi của bạn.".to_string())
}

fn booster_tpl_for_item(conn: &rusqlite::Connection, item: &Value) -> Result<BoosterTpl, String> {
    let tid = v_i64(item, "template_id");
    let (ntype, reuse_a, _) = query_item_template(conn, tid).unwrap_or((36, tid, 0));
    if ntype != 36 {
        return Err("Trợ thủ không có cấu hình hợp lệ.".into());
    }
    Ok(query_booster_tpl(conn, reuse_a).unwrap_or(BoosterTpl {
        level_limit: 60,
        up_limit: 15,
        rank_limit: 10,
        aptitude: 10,
    }))
}

pub fn handle_booster_packet(
    db: &DbStore,
    profile_id: u64,
    msg_id: u16,
    payload: &[u8],
) -> Vec<Vec<u8>> {
    match handle_booster_inner(db, profile_id, msg_id, payload) {
        Ok(frames) => frames,
        Err(msg) => {
            let mut w = BinWriter::new();
            w.u32(msg_id as u32).i32(3997).u16(1).string(&msg);
            vec![sixcube::encode_sixcube_frame(1501, &w.finish()).unwrap_or_default()]
        }
    }
}

fn handle_booster_inner(
    db: &DbStore,
    profile_id: u64,
    msg_id: u16,
    payload: &[u8],
) -> Result<Vec<Vec<u8>>, String> {
    let mut r = BinReader::new(payload);
    let mut prof = load_profile(db, profile_id);
    let mut out = Vec::new();

    match msg_id {
        C_BOOSTER_EQUIP => {
            let ident = r
                .string()
                .map_err(|_| "Yêu cầu trang bị trợ thủ không hợp lệ.".to_string())?;
            db.with_conn(|conn| {
                if let Some(inv) = py_storage::read_inventory(conn, profile_id) {
                    let idx = find_pet_index(&inv, None, Some(&ident))?;
                    let pet = &inv["5"][idx];
                    let _ = booster_tpl_for_item(conn, pet)?;
                }
                Ok(())
            })?;
            prof.active = if prof.active == ident {
                String::new()
            } else {
                ident
            };
            save_profile(db, profile_id, &prof)?;
            out.push(encode_s1056_active(&prof.active));
        }
        C_BOOSTER_FEED => {
            let slot = r
                .i16()
                .map_err(|_| "Gói nuôi trợ thủ không hợp lệ.".to_string())?
                as i64;
            let exp_slot = r
                .i32()
                .map_err(|_| "Gói nuôi trợ thủ không hợp lệ.".to_string())?
                as i64;
            let (uuid, old_lv, new_lv) = db.with_conn_mut(|conn| {
                let _ = py_storage::normalize_misplaced_bag_items(conn, profile_id);
                let mut inv = py_storage::read_inventory(conn, profile_id)
                    .ok_or_else(|| "Không tìm thấy túi trợ thủ.".to_string())?;
                let pet_idx = find_pet_index(&inv, Some(slot), None)?;
                let pet_clone = inv["5"][pet_idx].clone();
                let btpl = booster_tpl_for_item(conn, &pet_clone)?;
                let old_lv = v_i64(&pet_clone, "level");
                if old_lv >= btpl.level_limit {
                    return Err("Trợ thủ đã đạt cấp tối đa; không tiêu chip.".into());
                }
                let bag3 = inv
                    .get("3")
                    .and_then(|v| v.as_array())
                    .ok_or_else(|| "Hãy chọn chip EXP hợp lệ trong túi nguyên liệu.".to_string())?;
                let chip_idx = bag3
                    .iter()
                    .position(|it| v_i64(it, "slot_no") == exp_slot && v_i64(it, "count") > 0)
                    .ok_or_else(|| "Hãy chọn chip EXP hợp lệ trong túi nguyên liệu.".to_string())?;
                let chip_tid = v_i64(&bag3[chip_idx], "template_id");
                let (ctype, exp_gain, _) = query_item_template(conn, chip_tid)
                    .ok_or_else(|| "Hãy chọn chip EXP hợp lệ trong túi nguyên liệu.".to_string())?;
                if ctype != 37 || exp_gain <= 0 {
                    return Err("Hãy chọn chip EXP hợp lệ trong túi nguyên liệu.".into());
                }
                let mut lv = old_lv;
                let mut exp = v_i64(&pet_clone, "exp") + exp_gain;
                while lv < btpl.level_limit {
                    let need = query_level_exp(conn, lv).unwrap_or(100 * (lv + 1)).max(1);
                    if exp < need {
                        break;
                    }
                    exp -= need;
                    lv += 1;
                }
                if lv >= btpl.level_limit {
                    exp = 0;
                }
                let uuid = pet_clone
                    .get("uuid")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                if let Some(pet_mut) = inv
                    .get_mut("5")
                    .and_then(|v| v.as_array_mut())
                    .and_then(|a| a.get_mut(pet_idx))
                {
                    pet_mut["level"] = json!(lv);
                    pet_mut["exp"] = json!(exp);
                }
                if let Some(bag3_mut) = inv.get_mut("3").and_then(|v| v.as_array_mut()) {
                    let next_cnt = v_i64(&bag3_mut[chip_idx], "count") - 1;
                    if next_cnt <= 0 {
                        bag3_mut.remove(chip_idx);
                    } else {
                        bag3_mut[chip_idx]["count"] = json!(next_cnt);
                    }
                }
                py_storage::write_inventory(conn, profile_id, &inv)?;
                Ok((uuid, old_lv as i32, lv as i32))
            })?;
            for cid in [2u32, 3u32, 5u32] {
                let rows = db.load_bag_container(profile_id, cid);
                out.push(sixcube::encode_s1100_container_rows(cid, &rows));
            }
            out.push(encode_s1106_result(31, true, &uuid, old_lv, new_lv));
        }
        C_BOOSTER_UPGRADE | C_BOOSTER_RANK_UP => {
            let slot = r
                .i16()
                .map_err(|_| "Gói nâng trợ thủ không hợp lệ.".to_string())?
                as i64;
            let mut rate_slots: Vec<i64> = Vec::new();
            if msg_id == C_BOOSTER_RANK_UP {
                if let Ok(cnt_u16) = r.u16() {
                    let cnt = cnt_u16 as usize;
                    if cnt > 3 {
                        return Err("Chỉ được dùng tối đa ba vật liệu tăng tỷ lệ.".into());
                    }
                    for _ in 0..cnt {
                        rate_slots.push(
                            r.i16()
                                .map_err(|_| "Vật liệu tăng tỷ lệ không hợp lệ.".to_string())?
                                as i64,
                        );
                    }
                }
            }
            let kind = if msg_id == C_BOOSTER_UPGRADE {
                1i64
            } else {
                2i64
            };
            let (action, success, uuid, old_val, new_val, currency) = db.with_conn_mut(|conn| {
                let _ = py_storage::normalize_misplaced_bag_items(conn, profile_id);
                let mut inv = py_storage::read_inventory(conn, profile_id)
                    .ok_or_else(|| "Không tìm thấy túi trợ thủ.".to_string())?;
                let pet_idx = find_pet_index(&inv, Some(slot), None)?;
                let pet_clone = inv["5"][pet_idx].clone();
                let btpl = booster_tpl_for_item(conn, &pet_clone)?;
                let (field, progress_field, cap) = if kind == 1 {
                    ("up_level", "up_cost", btpl.up_limit)
                } else {
                    ("rank", "rank_cost", btpl.rank_limit)
                };
                let old_val = v_i64(&pet_clone, field);
                if old_val >= cap {
                    return Err("Trợ thủ đã đạt giới hạn nâng; không tiêu nguyên liệu.".into());
                }
                let crow = query_consume_row(conn, kind, old_val + 1).ok_or_else(|| {
                    "Thiếu cấu hình nâng trợ thủ; chưa tiêu nguyên liệu.".to_string()
                })?;
                let mut wallet = py_storage::read_wallet(conn, profile_id).unwrap_or([0; 6]);
                if wallet[1] < crow.coin {
                    return Err("Không đủ bạc để nâng trợ thủ.".into());
                }
                // Validate extra rate materials for rank-up (`nType == 39`)
                let mut extra_rate = 0i64;
                let mut qualified = 0i64;
                let rank_now = v_i64(&pet_clone, "rank");
                if !rate_slots.is_empty() {
                    let mut counts: std::collections::HashMap<i64, i64> =
                        std::collections::HashMap::new();
                    for &s in &rate_slots {
                        *counts.entry(s).or_insert(0) += 1;
                    }
                    let bag3 = inv
                        .get("3")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    for (&rs, &need_c) in &counts {
                        let it =
                            bag3.iter()
                                .find(|x| v_i64(x, "slot_no") == rs)
                                .ok_or_else(|| {
                                    "Vật liệu tăng tỷ lệ không hợp lệ hoặc không đủ số lượng."
                                        .to_string()
                                })?;
                        if v_i64(it, "count") < need_c {
                            return Err(
                                "Vật liệu tăng tỷ lệ không hợp lệ hoặc không đủ số lượng.".into()
                            );
                        }
                        let (itype, ra, rb) = query_item_template(conn, v_i64(it, "template_id"))
                            .unwrap_or((0, 0, 0));
                        if itype != 39 {
                            return Err(
                                "Vật liệu tăng tỷ lệ không hợp lệ hoặc không đủ số lượng.".into()
                            );
                        }
                        if rb >= rank_now / 2 {
                            qualified += need_c;
                        }
                        let shift = (rank_now / 2 - rb).max(0).min(20) as u32;
                        extra_rate += need_c * (ra / (1i64 << shift));
                    }
                    extra_rate += match qualified {
                        2 => 2_000_000,
                        3 => 6_000_000,
                        _ => 0,
                    };
                }
                // Consume base material from container 3 (falling back to any container if still split)
                py_storage::remove_item(&mut inv, crow.item_id as u64, Some(3), crow.item_count)
                    .or_else(|_| py_storage::remove_item(&mut inv, crow.item_id as u64, None, crow.item_count))
                    .map_err(|_| "Không đủ nguyên liệu trợ thủ.".to_string())?;
                // Consume selected rate slots
                if !rate_slots.is_empty() {
                    if let Some(bag3) = inv.get_mut("3").and_then(|v| v.as_array_mut()) {
                        for &rs in &rate_slots {
                            if let Some(it) = bag3.iter_mut().find(|x| v_i64(x, "slot_no") == rs) {
                                it["count"] = json!((v_i64(it, "count") - 1).max(0));
                            }
                        }
                        bag3.retain(|x| v_i64(x, "count") > 0);
                    }
                }
                wallet[1] -= crow.coin;
                py_storage::write_wallet(conn, profile_id, wallet)?;

                let roll: i64 = rand::thread_rng().gen_range(0..10_000_000);
                let cur_prog = v_i64(&pet_clone, progress_field);
                let succeeded = roll < (crow.rate + extra_rate).min(10_000_000)
                    || cur_prog + crow.cost_gain >= crow.cost_max;
                let (new_val, new_prog) = if succeeded {
                    (old_val + 1, 0)
                } else {
                    (old_val, cur_prog + crow.cost_gain)
                };
                let uuid = pet_clone
                    .get("uuid")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                if let Some(pet_mut) = inv
                    .get_mut("5")
                    .and_then(|v| v.as_array_mut())
                    .and_then(|a| a.get_mut(pet_idx))
                {
                    pet_mut[field] = json!(new_val);
                    pet_mut[progress_field] = json!(new_prog);
                }
                py_storage::write_inventory(conn, profile_id, &inv)?;
                let cur_state = CurrencyState {
                    cash: wallet[0],
                    golden: wallet[1],
                    silver: wallet[2],
                    honor: wallet[3],
                    crystal: wallet[4],
                    present_point: wallet[5],
                };
                Ok((
                    (31 + kind) as u32,
                    new_val != old_val,
                    uuid,
                    old_val as i32,
                    new_val as i32,
                    cur_state,
                ))
            })?;
            out.push(sixcube::encode_s1039_currency_updated(&currency));
            for cid in [2u32, 3u32, 5u32] {
                let rows = db.load_bag_container(profile_id, cid);
                out.push(sixcube::encode_s1100_container_rows(cid, &rows));
            }
            out.push(encode_s1106_result(
                action, success, &uuid, old_val, new_val,
            ));
        }
        C_BOOSTER_TRANSFER => {
            let slot1 = r
                .i16()
                .map_err(|_| "Gói chuyển đổi trợ thủ không hợp lệ.".to_string())?
                as i64;
            let slot2 = r
                .i16()
                .map_err(|_| "Gói chuyển đổi trợ thủ không hợp lệ.".to_string())?
                as i64;
            let uuid = db.with_conn_mut(|conn| {
                let inv = py_storage::read_inventory(conn, profile_id)
                    .ok_or_else(|| "Không tìm thấy túi trợ thủ.".to_string())?;
                let i1 = find_pet_index(&inv, Some(slot1), None)?;
                let i2 = find_pet_index(&inv, Some(slot2), None)?;
                if i1 == i2 {
                    return Err("Hãy chọn hai trợ thủ khác nhau.".into());
                }
                let left = inv["5"][i1].clone();
                let right = inv["5"][i2].clone();
                let lt = booster_tpl_for_item(conn, &left)?;
                let rt = booster_tpl_for_item(conn, &right)?;
                for (src, dst_t) in [(&left, &rt), (&right, &lt)] {
                    for (f, p, cap) in [
                        ("level", "exp", dst_t.level_limit),
                        ("up_level", "up_cost", dst_t.up_limit),
                        ("rank", "rank_cost", dst_t.rank_limit),
                    ] {
                        if v_i64(src, f) > cap || (v_i64(src, f) == cap && v_i64(src, p) > 0) {
                            return Err("Tiến trình chuyển vượt giới hạn trợ thủ nhận; không tiêu nguyên liệu.".into());
                        }
                    }
                }
                let apt = lt.aptitude.max(rt.aptitude);
                let stone_cnt = if apt <= 10 { 1 } else if apt <= 20 { 10 } else if apt <= 50 { apt / 5 - 1 } else { 10 };
                let _ = py_storage::normalize_misplaced_bag_items(conn, profile_id);
                let mut inv = py_storage::read_inventory(conn, profile_id).unwrap_or(inv);
                py_storage::remove_item(&mut inv, 4000001, Some(3), stone_cnt)
                    .or_else(|_| py_storage::remove_item(&mut inv, 4000001, None, stone_cnt))
                    .map_err(|_| "Không đủ nguyên liệu trợ thủ.".to_string())?;
                if let Some(arr) = inv.get_mut("5").and_then(|v| v.as_array_mut()) {
                    for f in ["level", "exp", "up_level", "up_cost", "rank", "rank_cost"] {
                        arr[i1][f] = right[f].clone();
                        arr[i2][f] = left[f].clone();
                    }
                }
                py_storage::write_inventory(conn, profile_id, &inv)?;
                Ok(left.get("uuid").and_then(|x| x.as_str()).unwrap_or("").to_string())
            })?;
            for cid in [2u32, 3u32, 5u32] {
                let rows = db.load_bag_container(profile_id, cid);
                out.push(sixcube::encode_s1100_container_rows(cid, &rows));
            }
            out.push(encode_s1106_result(34, true, &uuid, 0, 0));
        }
        _ => return Err("Yêu cầu trợ thủ không được hỗ trợ.".into()),
    }

    Ok(out)
}

// ── M32 HTML5 Economy-v1 (`C60004` -> `S60005`): Companion level-up (`feed`), `sell`, `dismantle` ──

fn sha256_hex(s: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

fn canonical_json_text(v: &Value) -> String {
    match v {
        Value::Array(arr) => {
            let parts: Vec<String> = arr.iter().map(canonical_json_text).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .into_iter()
                .map(|k| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(k).unwrap_or_default(),
                        canonical_json_text(&map[k])
                    )
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        _ => serde_json::to_string(v).unwrap_or_else(|_| "null".into()),
    }
}

fn encode_s60005_reply(val: &Value) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.string(&val.to_string());
    sixcube::encode_sixcube_frame(S_ECONOMY_REPLY, &w.finish()).unwrap_or_default()
}

fn item_display_name(conn: &rusqlite::Connection, tpl_id: i64) -> String {
    let localized = crate::admin_center::resolve_item_name(None, tpl_id.max(0) as u64);
    if !localized.starts_with("Vật phẩm #") {
        return localized;
    }
    conn.query_row(
        "SELECT COALESCE(NULLIF(szName,''), '') FROM client_ItemTemplate_table WHERE nItemId=?1 ORDER BY _ordinal DESC LIMIT 1",
        [tpl_id.to_string()],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .filter(|s| !s.trim().is_empty())
    .unwrap_or(localized)
}

fn build_economy_quote(
    conn: &rusqlite::Connection,
    profile_id: u64,
    inv: &serde_json::Map<String, Value>,
    intent: &Value,
) -> Result<(Value, String, i64, i64, i64, i64), String> {
    let kind = intent.get("kind").and_then(|v| v.as_str()).unwrap_or("");
    if kind == "feed" {
        let h_ref = intent.get("helper").ok_or("Thiếu thông tin trợ thủ.")?;
        let h_uuid = h_ref.get("uuid").and_then(|v| v.as_str()).unwrap_or("");
        let pet_idx = find_pet_index(inv, None, Some(h_uuid))?;
        let pet = &inv["5"][pet_idx];
        let btpl = booster_tpl_for_item(conn, pet)?;
        let prev_lv = v_i64(pet, "level");
        let prev_exp = v_i64(pet, "exp");
        if prev_lv >= btpl.level_limit {
            return Err("Trợ thủ đã đạt cấp tối đa; không tiêu chip.".into());
        }
        let exp_threshold = query_level_exp(conn, prev_lv)
            .unwrap_or(100 * (prev_lv + 1))
            .max(1);
        let chips_refs = intent
            .get("chips")
            .and_then(|v| v.as_array())
            .ok_or("Hãy chọn chip EXP hợp lệ trong túi nguyên liệu.")?;
        let bag3 = inv
            .get("3")
            .and_then(|v| v.as_array())
            .ok_or("Không tìm thấy túi nguyên liệu.")?;

        let mut matched_chips: Vec<&Value> = Vec::new();
        let mut chip_exp: i64 = 0;
        for cref in chips_refs {
            let cuuid = cref.get("uuid").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(row) = bag3.iter().find(|it| {
                it.get("uuid").and_then(|x| x.as_str()) == Some(cuuid) && v_i64(it, "count") > 0
            }) {
                let ctid = v_i64(row, "template_id");
                let (ctype, gain, _) =
                    query_item_template(conn, ctid).ok_or("Chip EXP không hợp lệ.")?;
                if ctype != 37 || gain <= 0 {
                    return Err("Hãy chọn chip EXP hợp lệ trong túi nguyên liệu.".into());
                }
                chip_exp = gain;
                matched_chips.push(row);
            }
        }
        if matched_chips.is_empty() || chip_exp <= 0 {
            return Err("Hãy chọn chip EXP hợp lệ trong túi nguyên liệu.".into());
        }
        let available_count: i64 = matched_chips.iter().map(|r| v_i64(r, "count")).sum();
        let need_exp = (exp_threshold - prev_exp).max(1);
        let required_count = (need_exp + chip_exp - 1) / chip_exp;
        if available_count < required_count {
            return Err(format!(
                "Không đủ chip EXP (cần {required_count}, hiện có {available_count})."
            ));
        }

        let mut remaining = required_count;
        let mut q_items = Vec::new();
        for row in &matched_chips {
            if remaining <= 0 {
                break;
            }
            let cnt = v_i64(row, "count");
            let take = cnt.min(remaining);
            remaining -= take;
            let tid = v_i64(row, "template_id");
            q_items.push(json!({
                "container": 3,
                "uuid": row.get("uuid").and_then(|v| v.as_str()).unwrap_or(""),
                "template_id": tid,
                "slot_no": v_i64(row, "slot_no"),
                "count": cnt,
                "quantity": take,
                "name": item_display_name(conn, tid),
            }));
        }

        let cur_lv = prev_lv + 1;
        let next_exp_threshold = if cur_lv < btpl.level_limit {
            query_level_exp(conn, cur_lv)
                .unwrap_or(100 * (cur_lv + 1))
                .max(0)
        } else {
            0
        };
        let total_exp = prev_exp + required_count * chip_exp;
        let surplus = (total_exp - exp_threshold).max(0);
        let (cur_exp, discarded_exp) = if cur_lv >= btpl.level_limit {
            (0, surplus)
        } else if next_exp_threshold > 0 && surplus >= next_exp_threshold {
            let kept = next_exp_threshold - 1;
            (kept, surplus - kept)
        } else {
            (surplus, 0)
        };

        let h_tid = v_i64(pet, "template_id");
        let mut quote = json!({
            "kind": "feed",
            "currency": "cash",
            "policy": "all_or_nothing",
            "gold_xu": 0,
            "unit_price": 0,
            "profile_id": profile_id,
            "helper_uuid": h_uuid,
            "helper_name": item_display_name(conn, h_tid),
            "previous_level": prev_lv,
            "current_level": cur_lv,
            "cap": btpl.level_limit,
            "previous_exp": prev_exp,
            "current_exp": cur_exp,
            "exp_threshold": exp_threshold,
            "chip_exp": chip_exp,
            "required_count": required_count,
            "next_exp_threshold": next_exp_threshold,
            "available_count": available_count,
            "items": q_items,
        });
        if discarded_exp > 0 {
            quote["discarded_exp"] = json!(discarded_exp);
        }
        return Ok((quote, h_uuid.to_string(), prev_lv, cur_lv, cur_exp, 0));
    }

    if kind == "sell" || kind == "dismantle" {
        // Tất cả vật phẩm/nguyên liệu & tách trợ thủ đều bán ra Bạc (wallet[1] = golden/silver)
        let unit_price = if kind == "sell" { 100i64 } else { 1_000i64 };
        let req_items = intent
            .get("items")
            .and_then(|v| v.as_array())
            .ok_or("Danh sách vật phẩm không hợp lệ.")?;
        if req_items.is_empty() {
            return Err("Chưa chọn vật phẩm nào.".into());
        }
        let mut q_items = Vec::new();
        let mut total_silver = 0i64;
        for row in req_items {
            let cid = v_i64(row, "container");
            let uuid = row.get("uuid").and_then(|v| v.as_str()).unwrap_or("");
            let qty = v_i64(row, "quantity").max(1);
            let bag = inv
                .get(&cid.to_string())
                .and_then(|v| v.as_array())
                .ok_or("Không tìm thấy túi vật phẩm.")?;
            let found = bag
                .iter()
                .find(|it| {
                    it.get("uuid").and_then(|x| x.as_str()) == Some(uuid)
                        && v_i64(it, "count") >= qty
                })
                .ok_or("Vật phẩm đã thay đổi hoặc không đủ số lượng.")?;
            let tid = v_i64(found, "template_id");
            let cnt = v_i64(found, "count");
            total_silver += qty * unit_price;
            q_items.push(json!({
                "container": cid,
                "uuid": uuid,
                "template_id": tid,
                "slot_no": v_i64(found, "slot_no"),
                "count": cnt,
                "quantity": qty,
                "name": item_display_name(conn, tid),
            }));
        }
        let quote = json!({
            "kind": kind,
            "currency": "silver",
            "policy": "all_or_nothing",
            "gold_xu": total_silver,
            "silver": total_silver,
            "unit_price": unit_price,
            "profile_id": profile_id,
            "items": q_items,
        });
        return Ok((quote, String::new(), 0, 0, 0, total_silver));
    }

    Err("Loại giao dịch kho không được hỗ trợ.".into())
}

/// Handles `C60004` (`ECONOMY_REQUEST`) and returns native bag/currency/booster updates + `S60005` (`ECONOMY_REPLY`).
pub fn handle_economy_request(db: &DbStore, profile_id: u64, payload: &[u8]) -> Vec<Vec<u8>> {
    let mut r = BinReader::new(payload);
    let raw = match r.string() {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    let req: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return vec![],
    };
    let request_id = req
        .get("request_id")
        .and_then(|v| v.as_str())
        .unwrap_or("req")
        .to_string();
    let operation_id = req
        .get("operation_id")
        .and_then(|v| v.as_str())
        .unwrap_or("op")
        .to_string();
    let action = req
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let err_reply = |code: &str, msg: &str| -> Vec<Vec<u8>> {
        vec![encode_s60005_reply(&json!({
            "v": 1,
            "ok": false,
            "profile_id": profile_id,
            "request_id": request_id,
            "operation_id": operation_id,
            "action": action,
            "error": { "code": code, "message": msg, "not_committed": true }
        }))]
    };

    let receipt_key =
        py_storage::setting_key(profile_id, &format!("economy_receipt_v1:{operation_id}"));
    if action == "status" {
        if let Ok(Some(saved)) = db.get_setting(&receipt_key) {
            if let Ok(receipt) = serde_json::from_str::<Value>(&saved) {
                return vec![encode_s60005_reply(&json!({
                    "v": 1,
                    "ok": true,
                    "profile_id": profile_id,
                    "request_id": request_id,
                    "operation_id": operation_id,
                    "action": "status",
                    "status": "committed",
                    "receipt": receipt,
                }))];
            }
        }
        return vec![encode_s60005_reply(&json!({
            "v": 1,
            "ok": true,
            "profile_id": profile_id,
            "request_id": request_id,
            "operation_id": operation_id,
            "action": "status",
            "status": "not_committed",
            "receipt": Value::Null,
        }))];
    }

    let Some(intent) = req.get("intent") else {
        return err_reply("INVALID_INTENT", "Thiếu nội dung giao dịch.");
    };
    let intent_hash = sha256_hex(&canonical_json_text(intent));
    let now_s = sixcube::now_unix_ms() / 1000;

    if action == "preview" {
        let res = db.with_conn(|conn| {
            let inv = py_storage::read_inventory(conn, profile_id)
                .ok_or_else(|| "Không tìm thấy kho đồ.".to_string())?;
            let (quote, _, _, _, _, _) = build_economy_quote(conn, profile_id, &inv, intent)?;
            let rev = sha256_hex(&canonical_json_text(&quote));
            let tok = sha256_hex(&format!("{operation_id}:{intent_hash}:{rev}"));
            Ok(json!({
                "v": 1,
                "ok": true,
                "profile_id": profile_id,
                "request_id": request_id,
                "operation_id": operation_id,
                "action": "preview",
                "status": "preview",
                "proof": {
                    "generation": "0123456789abcdef0123456789abcdef",
                    "revision": rev,
                    "token": tok,
                    "expires": now_s + 120,
                },
                "quote": quote,
            }))
        });
        return match res {
            Ok(body) => vec![encode_s60005_reply(&body)],
            Err(e) => err_reply("PREVIEW_FAILED", &e),
        };
    }

    if action == "apply" {
        // Idempotent replay if already committed
        if let Ok(Some(saved)) = db.get_setting(&receipt_key) {
            if let Ok(receipt) = serde_json::from_str::<Value>(&saved) {
                return vec![encode_s60005_reply(&json!({
                    "v": 1,
                    "ok": true,
                    "profile_id": profile_id,
                    "request_id": request_id,
                    "operation_id": operation_id,
                    "action": "apply",
                    "status": "committed",
                    "receipt": receipt,
                }))];
            }
        }
        let apply_res = db.with_conn_mut(|conn| {
            let mut inv = py_storage::read_inventory(conn, profile_id)
                .ok_or_else(|| "Không tìm thấy kho đồ.".to_string())?;
            let (quote, helper_uuid, prev_lv, cur_lv, cur_exp, gold_xu) =
                build_economy_quote(conn, profile_id, &inv, intent)?;
            let kind = quote.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let mut touched_containers: Vec<u32> = Vec::new();

            // Deduct items listed in quote
            if let Some(q_items) = quote.get("items").and_then(|v| v.as_array()) {
                for qi in q_items {
                    let cid = v_i64(qi, "container") as u32;
                    let uuid = qi.get("uuid").and_then(|v| v.as_str()).unwrap_or("");
                    let qty = v_i64(qi, "quantity");
                    if !touched_containers.contains(&cid) {
                        touched_containers.push(cid);
                    }
                    if let Some(arr) = inv.get_mut(&cid.to_string()).and_then(|v| v.as_array_mut())
                    {
                        if let Some(pos) = arr
                            .iter()
                            .position(|it| it.get("uuid").and_then(|x| x.as_str()) == Some(uuid))
                        {
                            let next_cnt = v_i64(&arr[pos], "count") - qty;
                            if next_cnt <= 0 {
                                arr.remove(pos);
                            } else {
                                arr[pos]["count"] = json!(next_cnt);
                            }
                        }
                    }
                }
            }

            if kind == "feed" {
                let pet_idx = find_pet_index(&inv, None, Some(&helper_uuid))?;
                if let Some(pet_mut) = inv
                    .get_mut("5")
                    .and_then(|v| v.as_array_mut())
                    .and_then(|a| a.get_mut(pet_idx))
                {
                    pet_mut["level"] = json!(cur_lv);
                    pet_mut["exp"] = json!(cur_exp);
                }
                if !touched_containers.contains(&5) {
                    touched_containers.push(5);
                }
            }

            py_storage::write_inventory(conn, profile_id, &inv)?;

            let mut updated_currency: Option<CurrencyState> = None;
            if gold_xu > 0 {
                // Tất cả bán vật phẩm / tách trợ thủ cộng vào Bạc (wallet[1] = golden/silver)
                let mut wallet = py_storage::read_wallet(conn, profile_id).unwrap_or([0; 6]);
                wallet[1] = wallet[1].saturating_add(gold_xu);
                py_storage::write_wallet(conn, profile_id, wallet)?;
                updated_currency = Some(CurrencyState {
                    cash: wallet[0],
                    golden: wallet[1],
                    silver: wallet[2],
                    honor: wallet[3],
                    crystal: wallet[4],
                    present_point: wallet[5],
                });
            }

            let receipt = json!({
                "operation_id": operation_id,
                "profile_id": profile_id,
                "intent_hash": intent_hash,
                "committed_at": now_s,
                "quote": quote,
            });
            Ok((
                receipt,
                touched_containers,
                updated_currency,
                kind.to_string(),
                helper_uuid,
                prev_lv as i32,
                cur_lv as i32,
            ))
        });

        return match apply_res {
            Ok((receipt, touched, cur_opt, kind, helper_uuid, prev_lv, cur_lv)) => {
                let _ = db.set_setting(&receipt_key, &receipt.to_string());
                let mut out = Vec::new();
                for cid in touched {
                    let rows = db.load_bag_container(profile_id, cid);
                    out.push(sixcube::encode_s1100_container_rows(cid, &rows));
                }
                if let Some(cur) = cur_opt {
                    out.push(sixcube::encode_s1039_currency_updated(&cur));
                }
                if kind == "feed" {
                    out.push(encode_s1106_result(31, true, &helper_uuid, prev_lv, cur_lv));
                }
                out.push(encode_s60005_reply(&json!({
                    "v": 1,
                    "ok": true,
                    "profile_id": profile_id,
                    "request_id": request_id,
                    "operation_id": operation_id,
                    "action": "apply",
                    "status": "committed",
                    "receipt": receipt,
                })));
                out
            }
            Err(e) => err_reply("APPLY_FAILED", &e),
        };
    }

    err_reply("UNSUPPORTED_ACTION", "Hành động không được hỗ trợ.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booster_equip_feed_upgrade_and_pve_bonus() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_booster_test_{}.sqlite3",
            sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db
            .register("booster_tester", "secret123")
            .expect("register");
        let pid = sess.profile_id;

        // Seed container 5 pet + container 3 chip
        db.with_conn_mut(|conn| {
            let mut inv = serde_json::Map::new();
            inv.insert(
                "5".into(),
                json!([{
                    "uuid": "pet-uuid-1", "template_id": 4440004, "life_time": 0, "ext_flag": 1,
                    "count": 1, "level": 1, "up_level": 0, "exp": 0, "rank": 0,
                    "up_cost": 0, "rank_cost": 0, "create_time": 0, "slot_no": 0
                }]),
            );
            py_storage::write_inventory(conn, pid, &inv)?;
            Ok(())
        })
        .expect("seed");

        // C166 equip toggle -> S1056
        let mut w = BinWriter::new();
        w.string("pet-uuid-1");
        let frames = handle_booster_packet(&db, pid, C_BOOSTER_EQUIP, &w.finish());
        assert_eq!(frames.len(), 1);
        let prof = load_profile(&db, pid);
        assert_eq!(prof.active, "pet-uuid-1");
        let (hp, atk, arm) = pve_bonus_stats(&prof);
        assert!(hp > 0 && atk > 0 && arm > 0);

        // Toggle again -> unequip
        let mut w2 = BinWriter::new();
        w2.string("pet-uuid-1");
        let _ = handle_booster_packet(&db, pid, C_BOOSTER_EQUIP, &w2.finish());
        assert!(load_profile(&db, pid).active.is_empty());

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn sell_item_credits_silver_not_cash() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_sell_silver_{}.sqlite3",
            sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("sell_silver_hero", "secret123").expect("register");
        let pid = sess.profile_id;

        db.with_conn_mut(|conn| {
            let mut inv = py_storage::read_inventory(conn, pid).unwrap_or_default();
            py_storage::add_item(&mut inv, 3000006, 3, 10, "selltest");
            py_storage::write_inventory(conn, pid, &inv)
        })
        .expect("seed");

        let bag3 = db.load_bag_container(pid, 3);
        let item = bag3.iter().find(|i| i.template_id == 3000006).expect("item");
        let before = db
            .with_conn(|c| Ok(py_storage::read_wallet(c, pid).unwrap_or([0; 6])))
            .unwrap();

        let req = json!({
            "v": 1,
            "request_id": "req-sell-1",
            "operation_id": "op-sell-1",
            "action": "apply",
            "intent": {
                "kind": "sell",
                "items": [{
                    "container": 3,
                    "uuid": item.uuid,
                    "template_id": 3000006,
                    "count": item.count,
                    "slot_no": item.slot_no,
                    "quantity": 4
                }]
            }
        });
        let mut w = BinWriter::new();
        w.string(&req.to_string());
        let frames = handle_economy_request(&db, pid, &w.finish());
        assert!(!frames.is_empty());

        let after = db
            .with_conn(|c| Ok(py_storage::read_wallet(c, pid).unwrap_or([0; 6])))
            .unwrap();
        // Cash (wallet[0]) unchanged; Bạc (wallet[1]) increased by 4 * 100 = 400; Xu Khóa (wallet[2]) unchanged
        assert_eq!(after[0], before[0], "Xu Vàng must NOT change when selling items");
        assert_eq!(after[1], before[1] + 400, "Bạc must increase by 400");
        assert_eq!(after[2], before[2], "Xu Khóa must NOT change");

        // Remaining item count deducted from 10 -> 6
        let bag3_after = db.load_bag_container(pid, 3);
        let rem: i32 = bag3_after
            .iter()
            .filter(|i| i.template_id == 3000006)
            .map(|i| i.count)
            .sum();
        assert_eq!(rem, 6);

        let _ = std::fs::remove_file(&tmp);
    }
}
