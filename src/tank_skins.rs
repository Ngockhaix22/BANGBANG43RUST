//! Port of `tank_skins.py`, `tank_level_evolution.py`, `skin_effects.py`, and
//! `skin_catalog_{overrides,m34,m35}.py`:
//! - Native C207 tank skin equip/unequip (container-6 inventory items `nType=29`, `level-look:<ext>`, base reset)
//! - Level visual evolution rules (`EVOLUTION_RULES`)
//! - Presentation-only wire ID translation (`skin_effects::translate_packet`) for S1564/1558/1556/1572/1579/1583/1550/1551/1552.

use crate::db::{DbStore, GarageTankRow};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

pub const LEVEL_LOOK_PREFIX: &str = "level-look:";
pub const CATALOG_SETTING: &str = "skin_support_phase1";
pub const EFFECT_SETTING: &str = "skin_effect_maps";

/// Canonical Skin Exchange Ticket item template IDs:
/// - `3000151`: Phiếu Đổi Skin Tank (hạng A / S / SS — `iQuality <= 4`)
/// - `3000952`: Phiếu Đổi Skin Cao Cấp (hạng SSS — `iQuality >= 5`)
pub const SKIN_TICKET_NORMAL_ID: u64 = 3000151;
pub const SKIN_TICKET_SSS_ID: u64 = 3000952;
/// Custom SSS skin: Naruto · Cửu Vĩ Lục Đạo (requires 10 SSS tickets to own permanently).
pub const KURAMA_SKIN_ITEM_ID: u64 = 3004416;
pub const KURAMA_TANK_ID: i64 = 10000044;
/// Custom SSS skin: Deku Full Cowl on Quan Vũ (requires 10 SSS tickets). [deku-skin-patch]
pub const DEKU_SKIN_ITEM_ID: u64 = 3005616;
pub const DEKU_TANK_ID: i64 = 10000056;
/// Custom SSS skin: Sasuke · Chidori Sharingan (10 SSS tickets). [sasuke-skin-patch]
pub const SASUKE_SSS_ITEM_ID: u64 = 3009316;
pub const TRIEUVAN_SSS_ITEM_ID: u64 = 3006716;
const TRIEUVAN_TANK_ID: i64 = 10000067;
const SASUKE_TANK_ID: i64 = 10000093;

/// Custom skins have no ItemTemplate row; each one fits a single tank.
fn custom_skin_tank(item: i64) -> Option<i64> {
    match item as u64 {
        KURAMA_SKIN_ITEM_ID => Some(KURAMA_TANK_ID),
        DEKU_SKIN_ITEM_ID => Some(DEKU_TANK_ID),
        SASUKE_SSS_ITEM_ID => Some(SASUKE_TANK_ID),
        TRIEUVAN_SSS_ITEM_ID => Some(TRIEUVAN_TANK_ID),
        _ => None,
    }
}

pub fn ticket_cost_for_quality(quality: i64) -> (u64, i64) {
    match quality {
        ..=2 => (SKIN_TICKET_NORMAL_ID, 5),
        3 => (SKIN_TICKET_NORMAL_ID, 10),
        4 => (SKIN_TICKET_NORMAL_ID, 15),
        _ => (SKIN_TICKET_SSS_ID, 10),
    }
}

pub fn ticket_balances_json(db: &DbStore, profile_id: u64) -> Value {
    let (normal, premium) = db
        .with_conn(|c| {
            let n = crate::py_storage::count_item(c, profile_id, SKIN_TICKET_NORMAL_ID, None);
            let p = crate::py_storage::count_item(c, profile_id, SKIN_TICKET_SSS_ID, None);
            Ok((n, p))
        })
        .unwrap_or((0, 0));
    json!({
        "success": true,
        "normalId": SKIN_TICKET_NORMAL_ID,
        "premiumId": SKIN_TICKET_SSS_ID,
        "normalCount": normal,
        "premiumCount": premium,
        "costs": { "2": 5, "3": 10, "4": 15, "5": 10 },
    })
}

/// Exchange normal (`3000151`, quality <= SS) or premium (`3000952`, quality == SSS) skin tickets
/// for a permanent skin item in container 6.
pub fn exchange_skin_with_ticket(
    db: &DbStore,
    profile_id: u64,
    skin_item_id: u64,
) -> Result<Value, String> {
    if skin_item_id == 0 {
        return Err("Mã skin không hợp lệ.".into());
    }
    db.with_conn(|conn| {
        let (n_type, quality, tank_id, ext_id, skin_name): (i64, i64, i64, i64, String) =
            if skin_item_id == TRIEUVAN_SSS_ITEM_ID {
                (29, 5, TRIEUVAN_TANK_ID, TRIEUVAN_SSS_ITEM_ID as i64, "Siêu phẩm Triệu Vân".to_string())
            } else if skin_item_id == SASUKE_SSS_ITEM_ID {
                (29, 5, SASUKE_TANK_ID, SASUKE_SSS_ITEM_ID as i64, "Chidori Sharingan".to_string())
            } else if skin_item_id == DEKU_SKIN_ITEM_ID {
                (29, 5, DEKU_TANK_ID, DEKU_SKIN_ITEM_ID as i64, "Deku Full Cowl".to_string())
            } else if skin_item_id == KURAMA_SKIN_ITEM_ID {
                (
                    29,
                    5,
                    KURAMA_TANK_ID,
                    KURAMA_SKIN_ITEM_ID as i64,
                    "Naruto · Cửu Vĩ Lục Đạo".to_string(),
                )
            } else {
                conn.query_row(
                    "SELECT CAST(COALESCE(NULLIF(nType,''),'0') AS INTEGER), \
                     CAST(COALESCE(NULLIF(iQuality,''),'0') AS INTEGER), \
                     CAST(COALESCE(NULLIF(iReuseA,''),'0') AS INTEGER), \
                     CAST(COALESCE(NULLIF(iReuseB,''),'0') AS INTEGER), \
                     COALESCE(szName,'') \
                     FROM client_ItemTemplate_table WHERE nItemId=?1 ORDER BY _ordinal DESC LIMIT 1",
                    [skin_item_id.to_string()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .map_err(|_| "Không tìm thấy trang phục này trong dữ liệu game.".to_string())?
            };
        if n_type != 29 {
            return Err("Vật phẩm này không phải trang phục tank.".into());
        }
        let mut inv = crate::py_storage::read_inventory(conn, profile_id).unwrap_or_default();
        let already_owned = inv
            .get("6")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter().any(|it| {
                    it.get("template_id").and_then(|x| x.as_u64()) == Some(skin_item_id)
                        && it.get("count").and_then(|x| x.as_i64()).unwrap_or(0) > 0
                        && it.get("life_time").and_then(|x| x.as_i64()).unwrap_or(0) == 0
                })
            })
            .unwrap_or(false);
        if already_owned {
            return Err("Bạn đã sở hữu vĩnh viễn trang phục này rồi.".into());
        }
        let (ticket_id, cost) = ticket_cost_for_quality(quality);
        let tier_label = match quality {
            ..=2 => "A",
            3 => "S",
            4 => "SS",
            _ => "SSS",
        };
        let ticket_name = if ticket_id == SKIN_TICKET_SSS_ID {
            "Phiếu Đổi Skin Cao Cấp (SSS)"
        } else {
            "Phiếu Đổi Skin Tank"
        };
        let have: i64 = crate::py_storage::aggregate(&inv)
            .iter()
            .filter(|e| e.0 == ticket_id)
            .map(|e| e.2)
            .sum();
        if have < cost {
            return Err(format!(
                "Chưa đủ {} (cần {}, hiện có {}) để đổi skin hạng {}.",
                ticket_name, cost, have, tier_label
            ));
        }
        crate::py_storage::remove_item(&mut inv, ticket_id, None, cost)?;
        crate::py_storage::add_item(&mut inv, skin_item_id, 6, 1, "skin-exch");
        crate::py_storage::write_inventory(conn, profile_id, &inv)?;
        let normal_left: i64 = crate::py_storage::aggregate(&inv)
            .iter()
            .filter(|e| e.0 == SKIN_TICKET_NORMAL_ID)
            .map(|e| e.2)
            .sum();
        let premium_left: i64 = crate::py_storage::aggregate(&inv)
            .iter()
            .filter(|e| e.0 == SKIN_TICKET_SSS_ID)
            .map(|e| e.2)
            .sum();
        let display_name = if skin_name.trim().is_empty() {
            format!("Skin #{}", skin_item_id)
        } else {
            skin_name
        };
        Ok(json!({
            "success": true,
            "skinItemId": skin_item_id,
            "skinName": display_name,
            "tankId": tank_id,
            "externalId": ext_id,
            "quality": quality,
            "tier": tier_label,
            "ticketId": ticket_id,
            "ticketCost": cost,
            "normalCount": normal_left,
            "premiumCount": premium_left,
            "message": format!("Đổi thành công trang phục {} (hạng {}) bằng {} {}!", display_name, tier_label, cost, ticket_name),
        }))
    })
}

// ── Level Visual Evolution (`tank_level_evolution.py`) ──

/// `(tank_id, base_ext, lv4_ext_or_0, lv5_ext_or_0)`
/// Every external ID is verified present in both `hud.portraits` (Garage) and `m6.appearances` (Battle).
pub const EVOLUTION_RULES: &[(i64, u32, u32, u32)] = &[
    (10000001, 123, 124, 125),
    (10000002, 833, 834, 835),
    (10000003, 113, 114, 115),
    (10000008, 143, 144, 145),
    (10000019, 103, 104, 105),
    (10000029, 133, 134, 135),
    (10000030, 153, 154, 155),
    (10000031, 173, 174, 0),
    (10000033, 183, 184, 185),
    (10000034, 193, 194, 195),
    (10000035, 203, 204, 205),
    (10000036, 213, 0, 215),
    (10000037, 223, 224, 225),
    (10000038, 233, 234, 0),
    (10000039, 253, 254, 255),
    (10000040, 243, 244, 245),
    (10000041, 263, 264, 265),
    (10000042, 273, 274, 275),
    (10000043, 283, 284, 285),
    (10000044, 293, 294, 295),
    (10000046, 313, 314, 0),
    (10000047, 323, 324, 325),
    (10000048, 333, 334, 335),
    (10000049, 343, 344, 345),
    (10000050, 353, 354, 355),
    (10000051, 363, 364, 365),
    (10000052, 10501, 0, 10702),
    (10000054, 10502, 10511, 10512),
    (10000055, 383, 384, 385),
    (10000056, 393, 394, 395),
    (10000057, 403, 404, 405),
    (10000059, 423, 424, 425),
    (10000060, 10711, 0, 10712),
    (10000061, 431, 435, 436),
    (10000062, 441, 442, 443),
    (10000063, 453, 454, 455),
    (10000064, 463, 464, 465),
    (10000065, 473, 474, 475),
    (10000066, 493, 494, 495),
    (10000067, 503, 504, 505),
    (10000069, 513, 514, 515),
    (10000070, 523, 524, 525),
    (10000071, 533, 534, 535),
    (10000072, 543, 544, 545),
    (10000074, 563, 564, 565),
    (10000075, 573, 574, 575),
    (10000076, 583, 584, 585),
    (10000077, 593, 594, 595),
    (10000078, 603, 604, 605),
    (10000079, 613, 614, 615),
    (10000080, 623, 624, 625),
    (10000081, 633, 634, 635),
    (10000082, 642, 0, 643),
    (10000083, 651, 652, 653),
    (10000084, 662, 0, 663),
    (10000086, 681, 682, 683),
    (10000087, 691, 692, 693),
    (10000090, 722, 0, 723),
    (10000091, 731, 732, 733),
    (10000092, 741, 742, 743),
    (10000093, 751, 752, 0),
    (10000094, 761, 762, 763),
    (10000095, 771, 772, 773),
    (10000096, 782, 0, 783),
    (10000097, 791, 792, 793),
    (10000098, 868, 0, 869),
    (10000099, 811, 812, 813),
    (10000100, 814, 815, 816),
    (10000101, 817, 818, 819),
    (10000102, 820, 821, 822),
    (10000103, 824, 0, 825),
    (10000104, 826, 827, 828),
    (10000105, 871, 0, 872),
    (10000106, 861, 862, 863),
    (10000107, 865, 0, 866),
    (10000108, 877, 878, 879),
    (10000109, 881, 0, 882),
    (10000110, 883, 884, 885),
    (10000111, 887, 0, 888),
    (10000112, 889, 890, 891),
    (10000113, 892, 893, 894),
    (10000114, 895, 896, 897),
    (10000115, 898, 899, 900),
    (10000116, 920, 0, 0),
    (10000118, 924, 0, 0),
    (10000119, 925, 0, 0),
    (10000120, 926, 0, 0),
    (10000121, 927, 0, 0),
];

/// Remaps legacy/broken external IDs missing from HUD/battle catalogs to verified visible sprites.
pub fn sanitize_external_id(tank_id: i64, external_id: u32) -> u32 {
    match (tank_id, external_id) {
        (_, 0) => 0,
        (10000074, 10701) => 3007415,
        (10000052, 10701) => 10501,
        (_, 452) => 453,
        (_, 483) => 833,
        (_, 641) => 642,
        (_, 661) => 662,
        (_, 721) => 722,
        (_, 781) => 782,
        (_, 823) => 824,
        (_, 864) => 865,
        (_, 867) => 868,
        (_, 870) => 871,
        (_, 880) => 881,
        (_, 886) => 887,
        (_, 10504) => 10711,
        (_, 10648) => 603,
        (_, ext) => ext,
    }
}

pub fn tier_for_level(tank_id: i64, level: u8) -> u32 {
    let Some(&(_, base, lv4, lv5)) = EVOLUTION_RULES.iter().find(|r| r.0 == tank_id) else {
        return 0;
    };
    if level >= 5 && lv5 != 0 {
        lv5
    } else if level >= 4 && lv4 != 0 {
        lv4
    } else {
        base
    }
}

/// Auto-advance tank visual on C203 level-up while preserving purchased custom skins.
pub fn evolve_on_level_up(
    tank_id: i64,
    old_level: u8,
    new_level: u8,
    current_external: u32,
) -> u32 {
    let current_external = sanitize_external_id(tank_id, current_external);
    let Some(&(_, base, lv4, lv5)) = EVOLUTION_RULES.iter().find(|r| r.0 == tank_id) else {
        return current_external;
    };
    let is_evo = current_external == 0
        || current_external == base
        || (lv4 != 0 && current_external == lv4)
        || (lv5 != 0 && current_external == lv5);
    if !is_evo {
        return current_external;
    }
    let old_tier = tier_for_level(tank_id, old_level);
    let new_tier = tier_for_level(tank_id, new_level);
    if new_tier != 0 && new_tier != old_tier {
        new_tier
    } else {
        current_external
    }
}

/// Return `(external_id, required_level)` pairs for a tank's level evolution looks.
pub fn level_look_entries(tank_id: i64) -> Vec<(u32, u8)> {
    let Some(&(_, base, lv4, lv5)) = EVOLUTION_RULES.iter().find(|r| r.0 == tank_id) else {
        return vec![];
    };
    let mut out = vec![(base, 1u8)];
    if lv4 != 0 && lv4 != base {
        out.push((lv4, 4));
    }
    if lv5 != 0 && lv5 != base && lv5 != lv4 {
        out.push((lv5, 5));
    }
    out
}

pub fn level_look_external(tank_id: i64, tank_level: u8, token: &str) -> Result<u32, String> {
    for (ext, req_lv) in level_look_entries(tank_id) {
        if token == format!("{LEVEL_LOOK_PREFIX}{ext}") {
            if tank_level < req_lv {
                return Err(format!("Ngoại hình này cần tank cấp {req_lv}."));
            }
            return Ok(ext);
        }
    }
    Err("Ngoại hình theo cấp không thuộc tank này.".into())
}

// ── Native C207 Skin Equip (`tank_skins.py`) ──

/// Equip or unequip a tank skin from container 6 (`nType=29`), `level-look:<ext>`, or `skin-<ext>`.
/// Updates both `garage` and `worlds.state["tank_ext"]` atomically in SQLite.
pub fn equip_skin_c207(
    db: &DbStore,
    profile_id: u64,
    tank_uuid: &str,
    skin_uuid: &str,
    container: u8,
    in_battle: bool,
) -> Result<GarageTankRow, String> {
    if in_battle {
        return Err("Hãy về sảnh hoặc phòng chờ để đổi skin.".into());
    }
    if container != 0 {
        return Err("Tank này hiện chưa dùng được skin.".into());
    }
    let skin_token = skin_uuid.trim();

    // 1. Read the owned garage tank record
    let (tank_id, tank_level, cont_type) = db.with_conn(|conn| {
        let (col_tid, raw): (i64, String) = conn
            .query_row(
                "SELECT tank_id, data FROM garage WHERE profile_id=?1 AND uuid=?2",
                rusqlite::params![profile_id as i64, tank_uuid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| "Bạn chưa sở hữu tank này.".to_string())?;
        let v: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let tid = v
            .get("tank_id")
            .and_then(|x| x.as_i64())
            .filter(|&x| x > 0)
            .unwrap_or(col_tid);
        let lv = v.get("level").and_then(|x| x.as_u64()).unwrap_or(1) as u8;
        let ct = v.get("cont_type").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
        Ok((tid, lv, ct))
    })?;
    if cont_type != 0 {
        return Err("Tank này hiện chưa dùng được skin.".into());
    }

    // 2. Resolve target `external_id`
    let external: u32 = if skin_token.is_empty() {
        0
    } else if skin_token.starts_with(LEVEL_LOOK_PREFIX) {
        level_look_external(tank_id, tank_level, skin_token)?
    } else if let Some(ext) = skin_token
        .strip_prefix("skin-")
        .and_then(|rest| rest.parse::<u32>().ok())
    {
        // Verify the player actually owns this skin in container 6 or unlocked it via level-look.
        let level_ok =
            level_look_external(tank_id, tank_level, &format!("{LEVEL_LOOK_PREFIX}{ext}")).is_ok();
        if level_ok {
            ext
        } else {
            db.with_conn(|conn| {
                let items: Vec<Value> =
                    if let Some(inv) = crate::py_storage::read_inventory(conn, profile_id) {
                        inv.get("6")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .unwrap_or_default()
                    } else {
                        let bag_json: Option<String> = conn
                            .query_row(
                                "SELECT data FROM inventory WHERE profile_id=?1 AND container=6",
                                [profile_id as i64],
                                |r| r.get(0),
                            )
                            .ok();
                        bag_json
                            .and_then(|s| serde_json::from_str(&s).ok())
                            .unwrap_or_default()
                    };
                let now_s = (crate::sixcube::now_unix_ms() / 1000) as i64;
                for it in &items {
                    if it.get("count").and_then(|v| v.as_i64()).unwrap_or(0) <= 0 {
                        continue;
                    }
                    let life_time = it.get("life_time").and_then(|v| v.as_i64()).unwrap_or(0);
                    if life_time > 0 && life_time < now_s {
                        continue;
                    }
                    let tpl_id = it.get("template_id").and_then(|v| v.as_i64()).unwrap_or(0);
                    if custom_skin_tank(tpl_id) == Some(tank_id) && ext == tpl_id as u32 {
                        return Ok(ext);
                    }
                    if let Ok((n_type, reuse_a, reuse_b)) = conn.query_row(
                        "SELECT CAST(nType AS INTEGER), CAST(COALESCE(NULLIF(iReuseA,''),'0') AS INTEGER), \
                         CAST(COALESCE(NULLIF(iReuseB,''),'0') AS INTEGER) \
                         FROM client_ItemTemplate_table WHERE nItemId=?1 ORDER BY _ordinal DESC LIMIT 1",
                        [tpl_id.to_string()],
                        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
                    ) {
                        let resolved = if tpl_id == 2907415 && tank_id == 10000074 {
                            3007415u32
                        } else {
                            reuse_b as u32
                        };
                        if n_type == 29 && reuse_a == tank_id && resolved == ext {
                            return Ok(ext);
                        }
                    }
                }
                Err("Bạn chưa sở hữu skin này.".to_string())
            })?
        }
    } else {
        // Real container-6 inventory item lookup (GUID `skin_uuid` -> `ItemTemplate` nType=29)
        db.with_conn(|conn| {
            let items: Vec<Value> = if let Some(inv) = crate::py_storage::read_inventory(conn, profile_id) {
                inv.get("6").and_then(|v| v.as_array()).cloned().unwrap_or_default()
            } else {
                let bag_json: Option<String> = conn
                    .query_row(
                        "SELECT data FROM inventory WHERE profile_id=?1 AND container=6",
                        [profile_id as i64],
                        |r| r.get(0),
                    )
                    .ok();
                bag_json
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default()
            };
            let item = items
                .iter()
                .find(|it| {
                    it.get("uuid").and_then(|v| v.as_str()) == Some(skin_token)
                        && it.get("count").and_then(|v| v.as_i64()).unwrap_or(0) > 0
                })
                .ok_or_else(|| "Bạn chưa sở hữu skin này.".to_string())?;
            let now_s = (crate::sixcube::now_unix_ms() / 1000) as i64;
            let life_time = item.get("life_time").and_then(|v| v.as_i64()).unwrap_or(0);
            if life_time > 0 && life_time < now_s {
                return Err("Skin này đã hết hạn sử dụng.".into());
            }
            let tpl_id = item.get("template_id").and_then(|v| v.as_i64()).unwrap_or(0);
            if let Some(owner) = custom_skin_tank(tpl_id) {
                if tank_id != owner {
                    return Err("Skin không thuộc tank này.".into());
                }
                return Ok(tpl_id as u32);
            }
            let row: (i64, i64, i64) = conn
                .query_row(
                    "SELECT CAST(nType AS INTEGER), CAST(COALESCE(NULLIF(iReuseA,''),'0') AS INTEGER), \
                     CAST(COALESCE(NULLIF(iReuseB,''),'0') AS INTEGER) \
                     FROM client_ItemTemplate_table WHERE nItemId=?1 ORDER BY _ordinal DESC LIMIT 1",
                    [tpl_id.to_string()],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .map_err(|_| "Skin không thuộc tank này.".to_string())?;
            if row.0 != 29 || row.1 != tank_id {
                return Err("Skin không thuộc tank này.".into());
            }
            let ext = row.2 as u32;
            // M35 special Fire Dance 2907415 split
            let ext = if tpl_id == 2907415 && tank_id == 10000074 { 3007415 } else { ext };
            Ok(ext)
        })?
    };

    // 3. Persist to `garage` via existing DbStore helper + sync `worlds.state["tank_ext"]`
    let updated_row = db.equip_tank_skin(profile_id, tank_uuid, external)?;
    let _ = db.with_conn(|conn| {
        if let Ok(raw_state) = conn.query_row(
            "SELECT state FROM worlds WHERE profile_id=?1",
            [profile_id as i64],
            |r| r.get::<_, String>(0),
        ) {
            if let Ok(mut st) = serde_json::from_str::<Value>(&raw_state) {
                let sel_uuid = st
                    .get("selected_tank_uuid")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let sel_tid = st.get("tank_id").and_then(|v| v.as_i64()).unwrap_or(0);
                if sel_uuid == tank_uuid || (sel_uuid.is_empty() && sel_tid == tank_id) {
                    st["selected_tank_uuid"] = json!(tank_uuid);
                    st["tank_ext"] = json!(external);
                    if let Ok(encoded) = serde_json::to_string(&st) {
                        let _ = conn.execute(
                            "UPDATE worlds SET state=?1 WHERE profile_id=?2",
                            rusqlite::params![encoded, profile_id as i64],
                        );
                    }
                }
            }
        }
        Ok(())
    });
    Ok(updated_row)
}

// ── Presentation-Only Wire Skin Effects (`skin_effects.py`) ──

#[derive(Clone, Debug, Default)]
pub struct SkinEffectSpec {
    pub tank_id: i64,
    pub skill: HashMap<u32, u32>,
    pub buff: HashMap<u32, u32>,
    pub scene: HashMap<u32, u32>,
    pub npc: HashMap<u32, u32>,
}

#[derive(Clone, Debug, Default)]
pub struct SkinEffectCatalog {
    pub by_ext: HashMap<u32, SkinEffectSpec>,
}

fn parse_u32_map(val: Option<&Value>) -> HashMap<u32, u32> {
    let mut out = HashMap::new();
    if let Some(obj) = val.and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let (Ok(ku), Some(vu)) = (k.parse::<u32>(), v.as_u64()) {
                out.insert(ku, vu as u32);
            }
        }
    }
    out
}

impl SkinEffectCatalog {
    /// Load `settings["skin_effect_maps"]` from SQLite and merge M33/M34/M35 verified overrides.
    pub fn load_from_db(db: &DbStore) -> Self {
        let mut by_ext: HashMap<u32, SkinEffectSpec> = HashMap::new();
        if let Ok(Some(raw)) = db.get_setting(EFFECT_SETTING) {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
                for (ext_s, spec_v) in map {
                    if let Ok(ext) = ext_s.parse::<u32>() {
                        by_ext.insert(
                            ext,
                            SkinEffectSpec {
                                tank_id: spec_v.get("tank").and_then(|v| v.as_i64()).unwrap_or(0),
                                skill: parse_u32_map(spec_v.get("skill")),
                                buff: parse_u32_map(spec_v.get("buff")),
                                scene: parse_u32_map(spec_v.get("scene")),
                                npc: parse_u32_map(spec_v.get("npc")),
                            },
                        );
                    }
                }
            }
        }
        // M33 Spider 10142
        by_ext.entry(10142).or_insert_with(|| SkinEffectSpec {
            tank_id: 10000008,
            skill: [(303100, 403100)].into_iter().collect(),
            ..Default::default()
        });
        // M34 Hai Linh 10651
        by_ext.entry(10651).or_insert_with(|| SkinEffectSpec {
            tank_id: 10000079,
            skill: [
                (353100, 477100),
                (353101, 477101),
                (353111, 477111),
                (353201, 477201),
                (353301, 477301),
                (353501, 477501),
                (353701, 477701),
            ]
            .into_iter()
            .collect(),
            buff: [
                (353300, 477300),
                (353304, 477304),
                (353401, 477401),
                (353403, 477403),
                (353501, 477501),
                (353601, 477601),
            ]
            .into_iter()
            .collect(),
            scene: [(353205, 477205), (353301, 477301), (353801, 477801)]
                .into_iter()
                .collect(),
            npc: [(353201, 477201)].into_iter().collect(),
        });
        Self { by_ext }
    }

    pub fn get_for_fighter(&self, tank_id: i64, tank_ext: u32) -> Option<&SkinEffectSpec> {
        let spec = self.by_ext.get(&tank_ext)?;
        if spec.tank_id == tank_id {
            Some(spec)
        } else {
            None
        }
    }
}

fn global_catalog_cell() -> &'static RwLock<Option<Arc<SkinEffectCatalog>>> {
    static CELL: OnceLock<RwLock<Option<Arc<SkinEffectCatalog>>>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(None))
}

pub fn preload_effects(db: &DbStore) -> Arc<SkinEffectCatalog> {
    if let Some(existing) = global_catalog_cell().read().unwrap().as_ref() {
        return Arc::clone(existing);
    }
    let loaded = Arc::new(SkinEffectCatalog::load_from_db(db));
    *global_catalog_cell().write().unwrap() = Some(Arc::clone(&loaded));
    loaded
}

/// The catalog if it was already loaded (by `preload_effects`).
pub fn loaded_catalog() -> Option<Arc<SkinEffectCatalog>> {
    global_catalog_cell().read().ok()?.as_ref().map(Arc::clone)
}

/// Port of `skin_effects.translate_packets` (multiplayer branch): every fighter in the arena whose
/// `tank_ext` is a verified skin of its `tank_id` gets its cosmetic IDs, keyed by actor id; reviewed
/// NPCs (spawned objects listed in the skin's `npc` map) inherit their owner's skin, including a
/// spawn (`S1556`) that arrives in this very batch. `viewer` is the receiving player's actor id.
pub fn translate_frames_for_arena(
    catalog: &SkinEffectCatalog,
    ar: &crate::engine::arena::Arena,
    viewer: u32,
    frames: Vec<(u16, Vec<u8>)>,
) -> Vec<(u16, Vec<u8>)> {
    if catalog.by_ext.is_empty() || frames.is_empty() {
        return frames;
    }
    let mut selected: HashMap<u32, &SkinEffectSpec> = HashMap::new();
    for (id, a) in ar.actors.iter() {
        let ext = a.info.tank_ext;
        if ext > 0 {
            if let Some(spec) = catalog.get_for_fighter(a.info.tank_id, ext as u32) {
                selected.insert(*id, spec);
            }
        }
    }
    if selected.is_empty() {
        return frames;
    }
    let owned = |selected: &mut HashMap<u32, &SkinEffectSpec>, ident: u32, template: u32, owner: u32| {
        if let Some(spec) = selected.get(&owner).copied() {
            if spec.npc.contains_key(&template) {
                selected.insert(ident, spec);
            }
        }
    };
    for (id, a) in ar.actors.iter() {
        let template = a.info.int("npc_template");
        let owner = a.info.int("owner");
        if template > 0 && owner > 0 {
            owned(&mut selected, *id, template as u32, owner as u32);
        }
    }
    for (mid, body) in &frames {
        if *mid == 1556 {
            if let (Some(ident), Some(template), Some(owner)) =
                (read_u32(body, 4), read_u32(body, 8), read_u32(body, 25))
            {
                owned(&mut selected, ident, template, owner);
            }
        }
    }
    frames
        .into_iter()
        .map(|(mid, body)| {
            let out = translate_packet(mid, &body, &selected, viewer);
            (mid, out)
        })
        .collect()
}

fn read_u32(b: &[u8], pos: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(pos..pos + 4)?.try_into().ok()?))
}

fn read_u16(b: &[u8], pos: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(pos..pos + 2)?.try_into().ok()?))
}

fn write_u32(b: &mut [u8], pos: usize, val: u32) {
    if pos + 4 <= b.len() {
        b[pos..pos + 4].copy_from_slice(&val.to_le_bytes());
    }
}

/// Port of `skin_effects.translate_packets`: translates presentation IDs in wire packets
/// without ever mutating combat logic or state.
pub fn translate_packet(
    mid: u16,
    original: &[u8],
    selected: &HashMap<u32, &SkinEffectSpec>,
    viewer_id: u32,
) -> Vec<u8> {
    if selected.is_empty() {
        return original.to_vec();
    }
    let mut body = original.to_vec();
    let replace = |buf: &mut [u8], pos: usize, owner: u32, kind: u8| {
        let Some(spec) = selected.get(&owner) else {
            return;
        };
        let Some(val) = read_u32(buf, pos) else {
            return;
        };
        let map = match kind {
            0 => &spec.skill,
            1 => &spec.buff,
            2 => &spec.scene,
            _ => &spec.npc,
        };
        if let Some(&mapped) = map.get(&val) {
            write_u32(buf, pos, mapped);
        }
    };
    let translate_tank = |buf: &mut [u8], mut pos: usize| -> Option<usize> {
        let name_len = read_u16(buf, pos + 22)? as usize;
        pos += 24 + name_len;
        let count = read_u16(buf, pos)? as usize;
        pos += 2;
        for _ in 0..count {
            if let Some(caster) = read_u32(buf, pos + 9) {
                replace(buf, pos, caster, 1);
            }
            pos += 13;
        }
        Some(pos + 20)
    };

    match mid {
        1564 => {
            let mut pos = 0usize;
            let sizes = [12usize, 22, 22, 8, 8, 8, 4, 4, 4, 8];
            for (index, &sz) in sizes.iter().enumerate() {
                let Some(count) = read_u16(&body, pos) else {
                    return original.to_vec();
                };
                pos += 2;
                for _ in 0..count {
                    if index == 1 {
                        if let Some(owner) = read_u32(&body, pos + 4) {
                            replace(&mut body, pos + 18, owner, 0);
                        }
                    } else if index == 2 {
                        if let Some(owner) = read_u32(&body, pos) {
                            replace(&mut body, pos + 8, owner, 0);
                        }
                    }
                    pos += sz;
                }
            }
        }
        1558 => {
            if let Some(caster) = read_u32(&body, 13) {
                replace(&mut body, 4, caster, 1);
            }
        }
        1556 => {
            if let (Some(owner), Some(template), Some(count)) =
                (read_u32(&body, 25), read_u32(&body, 8), read_u16(&body, 33))
            {
                let is_npc = selected
                    .get(&owner)
                    .map_or(false, |s| s.npc.contains_key(&template));
                replace(&mut body, 8, owner, if is_npc { 3 } else { 2 });
                let mut pos = 35;
                for _ in 0..count {
                    if let (Some(b_id), Some(mut caster)) =
                        (read_u32(&body, pos), read_u32(&body, pos + 9))
                    {
                        if template == 20007 && b_id == 335321 && caster == 3000 {
                            caster = owner;
                        }
                        replace(&mut body, pos, caster, 1);
                    }
                    pos += 13;
                }
            }
        }
        1572 => {
            if let Some(owner) = read_u32(&body, 22) {
                replace(&mut body, 0, owner, 0);
            }
        }
        1579 => {
            replace(&mut body, 0, viewer_id, 0);
        }
        1583 => {
            if let Some(owner) = read_u32(&body, 0) {
                replace(&mut body, 4, owner, 0);
            }
        }
        1550 => {
            if let Some(owner) = read_u32(&body, 0) {
                if let Some(mut pos) = translate_tank(&mut body, 0) {
                    pos += 4;
                    if let Some(count) = read_u16(&body, pos) {
                        pos += 2;
                        for _ in 0..count {
                            replace(&mut body, pos, owner, 0);
                            pos += 22;
                        }
                    }
                }
            }
        }
        1551 => {
            if let Some(count) = read_u16(&body, 0) {
                let mut pos = 2;
                for _ in 0..count {
                    let Some(next) = translate_tank(&mut body, pos) else {
                        break;
                    };
                    pos = next;
                }
            }
        }
        1552 => {
            let _ = translate_tank(&mut body, 0);
        }
        _ => {}
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deku_is_quan_vu_only_and_requires_sss_ticket_exchange() {
        // [deku-skin-patch]
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_deku_sss_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("deku_tester", "secret123").expect("register");
        for (uuid, tid) in [("tank-quanvu-deku-test", 10000056i64), ("tank-naruto-deku-test", 10000044i64)] {
            db.with_conn_mut(|conn| {
                conn.execute(
                    "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, 98, ?2, ?3, ?4)",
                    rusqlite::params![
                        sess.profile_id as i64,
                        uuid,
                        tid,
                        json!({"uuid": uuid, "tank_id": tid, "level": 5, "cont_type": 0, "external_id": 0}).to_string()
                    ],
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
            })
            .expect("seed tank");
        }
        let tanks = db.load_garage_tanks(sess.profile_id).unwrap();
        let quanvu = tanks.iter().find(|t| t.tank_id == 10000056).expect("quan vu").uuid.clone();
        let naruto = tanks.iter().find(|t| t.tank_id == 10000044).expect("naruto").uuid.clone();

        assert!(exchange_skin_with_ticket(&db, sess.profile_id, DEKU_SKIN_ITEM_ID).is_err());
        db.with_conn_mut(|conn| {
            crate::py_storage::add_item_to_container(conn, sess.profile_id, 2, SKIN_TICKET_SSS_ID, 10)
        })
        .expect("grant sss tickets");
        let ex = exchange_skin_with_ticket(&db, sess.profile_id, DEKU_SKIN_ITEM_ID).expect("exchange");
        assert_eq!(ex["success"], json!(true));
        assert_eq!(ex["skinName"], json!("Deku Full Cowl"));

        let skin_uuid = db
            .load_bag_container(sess.profile_id, 6)
            .into_iter()
            .find(|it| it.template_id == DEKU_SKIN_ITEM_ID as u32)
            .expect("deku item in container 6")
            .uuid;
        assert!(equip_skin_c207(&db, sess.profile_id, &naruto, &skin_uuid, 0, false).is_err());
        let eq = equip_skin_c207(&db, sess.profile_id, &quanvu, &skin_uuid, 0, false).expect("equip");
        assert_eq!(eq.external_id, DEKU_SKIN_ITEM_ID as u32);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn sasuke_skin_is_sasuke_only_and_requires_sss_ticket_exchange() {
        // [sasuke-skin-patch]
        assert_eq!(custom_skin_tank(SASUKE_SSS_ITEM_ID as i64), Some(SASUKE_TANK_ID));
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_sasuke_sss_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("sasuke_tester", "secret123").expect("register");
        for (uuid, tid) in [("tank-sasuke-skin-test", 10000093i64), ("tank-naruto-sasuke-test", 10000044i64)] {
            db.with_conn_mut(|conn| {
                conn.execute(
                    "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, 97, ?2, ?3, ?4)",
                    rusqlite::params![
                        sess.profile_id as i64,
                        uuid,
                        tid,
                        json!({"uuid": uuid, "tank_id": tid, "level": 5, "cont_type": 0, "external_id": 0}).to_string()
                    ],
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
            })
            .expect("seed tank");
        }
        let tanks = db.load_garage_tanks(sess.profile_id).unwrap();
        let sasuke = tanks.iter().find(|t| t.tank_id == 10000093).expect("sasuke").uuid.clone();
        let naruto = tanks.iter().find(|t| t.tank_id == 10000044).expect("naruto").uuid.clone();

        assert!(exchange_skin_with_ticket(&db, sess.profile_id, SASUKE_SSS_ITEM_ID).is_err());
        db.with_conn_mut(|conn| {
            crate::py_storage::add_item_to_container(conn, sess.profile_id, 2, SKIN_TICKET_SSS_ID, 10)
        })
        .expect("grant sss tickets");
        let ex = exchange_skin_with_ticket(&db, sess.profile_id, SASUKE_SSS_ITEM_ID).expect("exchange");
        assert_eq!(ex["success"], json!(true));
        assert_eq!(ex["skinName"], json!("Chidori Sharingan"));

        let skin_uuid = db
            .load_bag_container(sess.profile_id, 6)
            .into_iter()
            .find(|it| it.template_id == SASUKE_SSS_ITEM_ID as u32)
            .expect("sasuke item in container 6")
            .uuid;
        assert!(equip_skin_c207(&db, sess.profile_id, &naruto, &skin_uuid, 0, false).is_err());
        let eq = equip_skin_c207(&db, sess.profile_id, &sasuke, &skin_uuid, 0, false).expect("equip");
        assert_eq!(eq.external_id, SASUKE_SSS_ITEM_ID as u32);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn kurama_is_naruto_only_and_requires_sss_ticket_exchange() {
        // Not a free level-look anymore
        assert!(level_look_external(10000044, 6, "level-look:3004416").is_err());
        assert!(level_look_external(10000043, 6, "level-look:3004416").is_err());

        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_kurama_sss_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("kurama_tester", "secret123").expect("register");
        // Grant Naruto (10000044) in garage
        let naruto_uuid = "tank-naruto-kurama-test";
        db.with_conn_mut(|conn| {
            conn.execute(
                "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, 99, ?2, 10000044, ?3)",
                rusqlite::params![
                    sess.profile_id as i64,
                    naruto_uuid,
                    json!({"uuid": naruto_uuid, "tank_id": 10000044, "level": 5, "cont_type": 0, "external_id": 0}).to_string()
                ],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .expect("seed naruto");
        let naruto = db
            .load_garage_tanks(sess.profile_id)
            .unwrap()
            .into_iter()
            .find(|t| t.tank_id == 10000044)
            .expect("naruto in garage");

        // Equipping before owning fails
        assert!(equip_skin_c207(&db, sess.profile_id, &naruto.uuid, "skin-3004416", 0, false).is_err());
        // Exchanging without 10 SSS tickets fails
        assert!(exchange_skin_with_ticket(&db, sess.profile_id, KURAMA_SKIN_ITEM_ID).is_err());

        // Grant 10 SSS tickets (3000952) and exchange
        db.with_conn_mut(|conn| {
            crate::py_storage::add_item_to_container(conn, sess.profile_id, 2, SKIN_TICKET_SSS_ID, 10)
        })
        .expect("grant sss tickets");
        let ex = exchange_skin_with_ticket(&db, sess.profile_id, KURAMA_SKIN_ITEM_ID).expect("exchange");
        assert_eq!(ex["success"], json!(true));
        assert_eq!(ex["ticketCost"], json!(10));
        assert_eq!(ex["premiumCount"], json!(0));

        // Now equipping succeeds via container 6 item UUID
        let skin_uuid = db
            .load_bag_container(sess.profile_id, 6)
            .into_iter()
            .find(|it| it.template_id == KURAMA_SKIN_ITEM_ID as u32)
            .expect("kurama item in container 6")
            .uuid;
        let eq = equip_skin_c207(&db, sess.profile_id, &naruto.uuid, &skin_uuid, 0, false).expect("equip");
        assert_eq!(eq.external_id, KURAMA_SKIN_ITEM_ID as u32);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn level_look_rules_enforce_required_level() {
        assert_eq!(
            level_look_external(10000001, 1, "level-look:123").unwrap(),
            123
        );
        assert!(level_look_external(10000001, 3, "level-look:124").is_err());
        assert_eq!(
            level_look_external(10000001, 4, "level-look:124").unwrap(),
            124
        );
        assert_eq!(
            level_look_external(10000001, 5, "level-look:125").unwrap(),
            125
        );
        assert!(level_look_external(10000001, 6, "level-look:999").is_err());

        // Auto-evolution on C203 level-up preserves purchased custom skins (e.g. 10142)
        assert_eq!(evolve_on_level_up(10000001, 3, 4, 0), 124);
        assert_eq!(evolve_on_level_up(10000001, 4, 5, 124), 125);
        assert_eq!(evolve_on_level_up(10000008, 3, 4, 10142), 10142);
    }

    #[test]
    fn translate_packet_remaps_skill_and_buff_ids() {
        let spec = SkinEffectSpec {
            tank_id: 10000079,
            skill: [(353100, 477100)].into_iter().collect(),
            buff: [(353300, 477300)].into_iter().collect(),
            scene: HashMap::new(),
            npc: HashMap::new(),
        };
        let mut selected = HashMap::new();
        selected.insert(1u32, &spec);

        // S1583: [owner:u32, skill:u32]
        let mut s1583 = Vec::new();
        s1583.extend_from_slice(&1u32.to_le_bytes());
        s1583.extend_from_slice(&353100u32.to_le_bytes());
        let out = translate_packet(1583, &s1583, &selected, 1);
        assert_eq!(u32::from_le_bytes(out[4..8].try_into().unwrap()), 477100);

        // S1558: [target:u32, buff:u32, ..., caster:u32 at offset 13]
        let mut s1558 = vec![0u8; 17];
        s1558[4..8].copy_from_slice(&353300u32.to_le_bytes());
        s1558[13..17].copy_from_slice(&1u32.to_le_bytes());
        let out2 = translate_packet(1558, &s1558, &selected, 1);
        assert_eq!(u32::from_le_bytes(out2[4..8].try_into().unwrap()), 477300);
    }

    #[test]
    fn evolution_rules_have_no_duplicate_or_known_broken_externals() {
        let broken = [
            452u32, 483, 641, 661, 721, 781, 823, 864, 867, 870, 880, 886, 10504, 10648, 10701,
        ];
        for &(tid, base, lv4, lv5) in EVOLUTION_RULES {
            assert!(base > 0, "tank {tid} missing base external");
            assert!(
                !broken.contains(&base) && !broken.contains(&lv4) && !broken.contains(&lv5),
                "tank {tid} still references broken external ({base}, {lv4}, {lv5})"
            );
            if lv4 != 0 {
                assert_ne!(lv4, base, "tank {tid} duplicates base in lv4");
            }
            if lv5 != 0 {
                assert_ne!(lv5, base, "tank {tid} duplicates base in lv5");
                assert_ne!(lv5, lv4, "tank {tid} duplicates lv4 in lv5");
            }
        }
        assert_eq!(sanitize_external_id(10000063, 452), 453);
        assert_eq!(sanitize_external_id(10000002, 483), 833);
        assert_eq!(sanitize_external_id(10000060, 10504), 10711);
        assert_eq!(sanitize_external_id(10000074, 10701), 3007415);
        assert_eq!(sanitize_external_id(10000052, 10701), 10501);
        assert_eq!(level_look_entries(10000063), vec![(453, 1), (454, 4), (455, 5)]);
    }
}
