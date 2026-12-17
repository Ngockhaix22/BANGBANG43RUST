//! "Sự Kiện: Vòng Quay Ô Vuông" (777 Arcade 20-Slot Square Perimeter Wheel)
//!
//! Uses real Bag item `2003171` (Vé Vòng Quay May Mắn, Container 2) so Admin Center /
//! Mail / Giftcodes / Bag / Event Modal stay 100% synchronized.
//! - Spin x1 = 1 Vé · Spin x10 = 10 Vé · 100% trúng quà!
//! - 20 clockwise square slots around a 6×6 arcade cabinet frame (Jackpot pity at 30 spins).
//! - Daily Free Ticket claim (+35 Vé/day) + Ranked Match Ticket tasks (+5 Vé/match, max 5/day).
//! - Built-in Tiệm Đổi Quà (4 chill offers) + Lịch Sử Trúng persisted in SQLite `settings["chill_event:{pid}"]`.

use crate::py_storage;
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

pub const CHILL_TICKET_ITEM_ID: u64 = 2003171;
pub const SPIN_COST_1: i64 = 1;
pub const SPIN_COST_10: i64 = 10;
pub const DAILY_FREE_TICKETS: i64 = 1;
pub const DAILY_MATCH_BONUS_PER_MATCH: i64 = 5;
pub const DAILY_MATCH_BONUS_MAX_MATCHES: i64 = 5;
pub const PITY_THRESHOLD: i64 = 30;
const SETTING_PREFIX: &str = "chill_event:";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Calendar day string in UTC+7 (`YYYY-MM-DD`).
fn today_vn() -> String {
    let secs = (now_ms() / 1000) + 7 * 3600;
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}", y, m, d)
}

#[derive(Clone, Copy)]
pub struct SpinSlot {
    pub index: usize,
    pub id: &'static str,
    pub label: &'static str,  // compact label on square tile
    pub name: &'static str,   // full Vietnamese reward name
    pub rarity: &'static str, // "legendary" | "epic" | "rare" | "common"
    pub weight: u32,
    pub item_id: u64,
    pub container: u32,
    pub qty: i64,
    pub gold: i64,
    pub bound_gold: i64,
    pub silver: i64,
    pub dup_fallback_sss: i64,
    pub icon: &'static str,
}

/// 20 clockwise square slots around the 6×6 arcade frame:
///   Top row    (left→right): 0, 1, 2, 3, 4, 5
///   Right col  (top→bottom): 6, 7, 8, 9
///   Bottom row (right→left): 10, 11, 12, 13, 14, 15
///   Left col   (bottom→top): 16, 17, 18, 19
pub const SPIN_SLOTS: [SpinSlot; 20] = [
    // 0 (top-left corner)
    SpinSlot {
        index: 0,
        id: "ticket_bonus_2",
        label: "VÉ QUAY x2",
        name: "Vé Vòng Quay May Mắn ×2",
        rarity: "rare",
        weight: 55,
        item_id: CHILL_TICKET_ITEM_ID,
        container: 2,
        qty: 2,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/login_override/icons/chill_ticket.png",
    },
    // 1
    SpinSlot {
        index: 1,
        id: "volfram_10",
        label: "VOLFRAM x10",
        name: "Volfram (NL LV.6) ×10",
        rarity: "common",
        weight: 63,
        item_id: 3000006,
        container: 3,
        qty: 10,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2",
    },
    // 2
    SpinSlot {
        index: 2,
        id: "bound_gold_500",
        label: "XU KHÓA x500",
        name: "500 Xu Khóa",
        rarity: "common",
        weight: 65,
        item_id: 0,
        container: 0,
        qty: 0,
        gold: 0,
        bound_gold: 500,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/login_override/icons/icon_bound_gold_hd.png",
    },
    // 3
    SpinSlot {
        index: 3,
        id: "gold_250",
        label: "XU VÀNG x250",
        name: "250 Xu Vàng",
        rarity: "rare",
        weight: 50,
        item_id: 0,
        container: 0,
        qty: 0,
        gold: 250,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/login_override/icons/icon_gold_hd.png",
    },
    // 4 (Jackpot 1!)
    SpinSlot {
        index: 4,
        id: "halo_seraph",
        label: "THIÊN DỰC",
        name: "Vòng Sáng Thiên Dực",
        rarity: "legendary",
        weight: 18,
        item_id: 5500013,
        container: 9,
        qty: 1,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 5,
        icon: "/login_override/icons/halo_5500013.png",
    },
    // 5 (top-right corner)
    SpinSlot {
        index: 5,
        id: "skin_ticket_2",
        label: "VÉ SKIN x2",
        name: "Phiếu Đổi Skin Tank ×2",
        rarity: "rare",
        weight: 55,
        item_id: 3000151,
        container: 3,
        qty: 2,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/login_override/icons/skin_ticket_ss.png",
    },
    // 6 (right col)
    SpinSlot {
        index: 6,
        id: "sun_quartz_12",
        label: "THẠCH ANH x12",
        name: "Thạch Anh Mặt Trời ×12",
        rarity: "common",
        weight: 62,
        item_id: 3000148,
        container: 3,
        qty: 12,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/html5/assets_fvn/items/icon_skillitem_01.webp",
    },
    // 7
    SpinSlot {
        index: 7,
        id: "mystery_egg",
        label: "TRỨNG TANK",
        name: "Trứng Tank Ngẫu Nhiên ×1",
        rarity: "epic",
        weight: 50,
        item_id: 2019999,
        container: 2,
        qty: 1,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/login_override/icons/mystery_tank_egg.png",
    },
    // 8
    SpinSlot {
        index: 8,
        id: "pet_chip_5",
        label: "CHIP LV5 x5",
        name: "Chip Siêu Dẫn No.5 ×5",
        rarity: "common",
        weight: 62,
        item_id: 3700005,
        container: 3,
        qty: 5,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/html5/assets_fvn/items/icon_zhushou_jingyan05.webp",
    },
    // 9
    SpinSlot {
        index: 9,
        id: "sss_ticket_2",
        label: "SKIN SSS x2",
        name: "Phiếu Đổi Skin Cao Cấp SSS ×2",
        rarity: "epic",
        weight: 48,
        item_id: 3000952,
        container: 3,
        qty: 2,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/login_override/icons/skin_ticket_sss.png",
    },
    // 10 (bottom-right corner — Jackpot 2!)
    SpinSlot {
        index: 10,
        id: "halo_galaxy",
        label: "NGÂN HÀ",
        name: "Vòng Sáng Ngân Hà",
        rarity: "legendary",
        weight: 18,
        item_id: 5500014,
        container: 9,
        qty: 1,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 4,
        icon: "/login_override/icons/halo_5500014.png",
    },
    // 11 (bottom row right->left)
    SpinSlot {
        index: 11,
        id: "ticket_bonus_3",
        label: "VÉ VÀNG x3",
        name: "Vé Vòng Quay May Mắn ×3",
        rarity: "rare",
        weight: 40,
        item_id: CHILL_TICKET_ITEM_ID,
        container: 2,
        qty: 3,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/login_override/icons/chill_ticket.png",
    },
    // 12
    SpinSlot {
        index: 12,
        id: "silver_100k",
        label: "BẠC 100K",
        name: "100.000 Bạc",
        rarity: "common",
        weight: 65,
        item_id: 0,
        container: 0,
        qty: 0,
        gold: 0,
        bound_gold: 0,
        silver: 100_000,
        dup_fallback_sss: 0,
        icon: "/login_override/icons/icon_silver_hd.png",
    },
    // 13
    SpinSlot {
        index: 13,
        id: "mystic_ball_3",
        label: "BÓNG TB x3",
        name: "Bóng Thần Bí ×3",
        rarity: "rare",
        weight: 50,
        item_id: 2600004,
        container: 2,
        qty: 3,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/html5/assets_fvn/items/shenmiqiu.webp",
    },
    // 14
    SpinSlot {
        index: 14,
        id: "moonlight_12",
        label: "MOONLIGHT x12",
        name: "Thủy Tinh Moonlight ×12",
        rarity: "common",
        weight: 62,
        item_id: 3000147,
        container: 3,
        qty: 12,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/html5/assets_fvn/items/icon_jiaxingcailiao02.webp",
    },
    // 15 (bottom-left corner — Jackpot 3!)
    SpinSlot {
        index: 15,
        id: "halo_crystal",
        label: "PHA LÊ",
        name: "Vòng Sáng Pha Lê",
        rarity: "legendary",
        weight: 19,
        item_id: 5500012,
        container: 9,
        qty: 1,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 4,
        icon: "/login_override/icons/halo_5500012.png",
    },
    // 16 (left col bottom->top)
    SpinSlot {
        index: 16,
        id: "pet_crystal_5",
        label: "TINH THỂ x5",
        name: "Tinh Thể Siêu Năng Lv3 ×5",
        rarity: "common",
        weight: 63,
        item_id: 3800003,
        container: 3,
        qty: 5,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/html5/assets_fvn/items/icon_zhushou_qianghua02.webp",
    },
    // 17
    SpinSlot {
        index: 17,
        id: "bound_gold_1200",
        label: "XU KHÓA 1.2K",
        name: "1.200 Xu Khóa",
        rarity: "rare",
        weight: 45,
        item_id: 0,
        container: 0,
        qty: 0,
        gold: 0,
        bound_gold: 1_200,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/login_override/icons/icon_bound_gold_hd.png",
    },
    // 18
    SpinSlot {
        index: 18,
        id: "pet_nano_5",
        label: "NANO LV3 x5",
        name: "Nano Đông Lạnh No.3 ×5",
        rarity: "common",
        weight: 63,
        item_id: 3900003,
        container: 3,
        qty: 5,
        gold: 0,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/html5/assets_fvn/items/icon_zhushou_jinhua3.webp",
    },
    // 19
    SpinSlot {
        index: 19,
        id: "gold_600",
        label: "XU VÀNG x600",
        name: "600 Xu Vàng",
        rarity: "epic",
        weight: 47,
        item_id: 0,
        container: 0,
        qty: 0,
        gold: 600,
        bound_gold: 0,
        silver: 0,
        dup_fallback_sss: 0,
        icon: "/login_override/icons/icon_gold_hd.png",
    },
];

#[derive(Clone, Copy)]
pub struct ChillOffer {
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub cost: i64,
    pub icon: &'static str,
    pub badge: &'static str,
}

pub const CHILL_OFFERS: [ChillOffer; 4] = [
    ChillOffer {
        id: "chill_box",
        name: "Rương Quà Chill",
        subtitle: "1.000 Xu Khóa + 100K Bạc + x10 Volfram LV.6",
        cost: 10,
        icon: "/html5/assets_fvn/items/gift_day.webp",
        badge: "10 Vé",
    },
    ChillOffer {
        id: "lucky_skin_pack",
        name: "Gói Phiếu Skin SSS",
        subtitle: "x3 Phiếu Skin Cao Cấp SSS + x3 Phiếu Skin Tank",
        cost: 20,
        icon: "/login_override/icons/skin_ticket_sss.png",
        badge: "20 Vé",
    },
    ChillOffer {
        id: "mystery_egg_pack",
        name: "Trứng Tank Hiếm",
        subtitle: "x2 Trứng Tank Ngẫu Nhiên + x10 Bóng Thần Bí",
        cost: 50,
        icon: "/login_override/icons/mystery_tank_egg.png",
        badge: "50 Vé",
    },
    ChillOffer {
        id: "chill_halo_trio",
        name: "Bộ 3 Vòng Sáng Chill",
        subtitle: "Pha Lê + Thiên Dực + Ngân Hà (trùng đổi 10 Vé SSS)",
        cost: 100,
        icon: "/login_override/icons/halo_5500013.png",
        badge: "100 Vé",
    },
];

fn load_state(conn: &Connection, pid: u64) -> Map<String, Value> {
    let mut data: Map<String, Value> = json!({
        "dailyFreeDate": "",
        "dailyMatchDate": "",
        "dailyMatchClaimed": 0,
        "pity": 0,
        "totalSpins": 0,
        "totalExchanges": 0,
        "history": [],
        "updatedAt": now_ms(),
    })
    .as_object()
    .cloned()
    .unwrap();
    if let Some(Value::Object(parsed)) = conn
        .query_row(
            "SELECT value FROM settings WHERE name=?1",
            params![format!("{}{}", SETTING_PREFIX, pid)],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    {
        for (k, v) in parsed {
            data.insert(k, v);
        }
    }
    if !data.get("history").map_or(false, |v| v.is_array()) {
        data.insert("history".into(), json!([]));
    }
    data
}

fn save_state(conn: &Connection, pid: u64, data: &mut Map<String, Value>) -> Result<(), String> {
    data.insert("updatedAt".into(), json!(now_ms()));
    if let Some(arr) = data.get_mut("history").and_then(|v| v.as_array_mut()) {
        if arr.len() > 30 {
            let drop_n = arr.len() - 30;
            arr.drain(..drop_n);
        }
    }
    conn.execute(
        "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![
            format!("{}{}", SETTING_PREFIX, pid),
            Value::Object(data.clone()).to_string()
        ],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn ticket_count(inv: &Map<String, Value>) -> i64 {
    ["2", "3"]
        .iter()
        .filter_map(|cid| inv.get(*cid).and_then(|v| v.as_array()))
        .flat_map(|arr| arr.iter())
        .filter(|it| {
            it.get("template_id").and_then(|v| v.as_u64()) == Some(CHILL_TICKET_ITEM_ID)
        })
        .map(|it| it.get("count").and_then(|v| v.as_i64()).unwrap_or(0).max(0))
        .sum()
}

fn has_permanent_item(inv: &Map<String, Value>, cont: u32, item_id: u64) -> bool {
    inv.get(&cont.to_string())
        .and_then(|v| v.as_array())
        .map_or(false, |arr| {
            arr.iter().any(|it| {
                it.get("template_id").and_then(|v| v.as_u64()) == Some(item_id)
                    && it.get("count").and_then(|v| v.as_i64()).unwrap_or(0) > 0
                    && it.get("life_time").and_then(|v| v.as_i64()).unwrap_or(0) == 0
            })
        })
}

fn add_item_to_inv(
    inv: &mut Map<String, Value>,
    cont: u32,
    item_id: u64,
    qty: i64,
    stack_max: i64,
) {
    if qty <= 0 || item_id == 0 {
        return;
    }
    let arr = inv
        .entry(cont.to_string())
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .expect("array");
    let mut left = qty;
    if stack_max > 1 {
        for it in arr.iter_mut() {
            if left <= 0 {
                break;
            }
            if it.get("template_id").and_then(|v| v.as_u64()) == Some(item_id)
                && it.get("life_time").and_then(|v| v.as_i64()).unwrap_or(0) == 0
            {
                let cur = it.get("count").and_then(|v| v.as_i64()).unwrap_or(0);
                let add = left.min((stack_max - cur).max(0));
                if add > 0 {
                    it["count"] = json!(cur + add);
                    left -= add;
                }
            }
        }
    }
    let mut used_slots: std::collections::HashSet<i64> = arr
        .iter()
        .filter_map(|it| it.get("slot_no").and_then(|v| v.as_i64()))
        .collect();
    let mut next_slot = 0i64;
    let now_s = now_ms() / 1000;
    while left > 0 {
        while used_slots.contains(&next_slot) {
            next_slot += 1;
        }
        used_slots.insert(next_slot);
        let put = left.min(stack_max.max(1));
        left -= put;
        let uid = format!(
            "chill-{}-{}-{}-{}",
            item_id,
            now_ms(),
            next_slot,
            rand::thread_rng().gen_range(1000..9999)
        );
        arr.push(json!({
            "uuid": uid,
            "template_id": item_id,
            "life_time": 0,
            "ext_flag": 0,
            "count": put,
            "level": 1,
            "up_level": 0,
            "exp": 0,
            "rank": 0,
            "up_cost": 0,
            "rank_cost": 0,
            "create_time": now_s,
            "slot_no": next_slot,
        }));
    }
}

fn deduct_tickets(inv: &mut Map<String, Value>, cost: i64) -> Result<(), String> {
    if cost <= 0 {
        return Ok(());
    }
    let have = ticket_count(inv);
    if have < cost {
        return Err(format!(
            "Không đủ Vé Quay (cần {} Vé, hiện có {} Vé).",
            cost, have
        ));
    }
    let mut left = cost;
    for cid in ["2", "3"] {
        if left <= 0 {
            break;
        }
        if let Some(arr) = inv.get_mut(cid).and_then(|v| v.as_array_mut()) {
            for it in arr.iter_mut() {
                if left <= 0 {
                    break;
                }
                if it.get("template_id").and_then(|v| v.as_u64()) == Some(CHILL_TICKET_ITEM_ID) {
                    let cur = it.get("count").and_then(|v| v.as_i64()).unwrap_or(0);
                    let take = cur.min(left);
                    it["count"] = json!(cur - take);
                    left -= take;
                }
            }
            arr.retain(|it| it.get("count").and_then(|v| v.as_i64()).unwrap_or(0) > 0);
        }
    }
    Ok(())
}

fn today_ranked_matches_count(conn: &Connection, pid: u64) -> i64 {
    let now_s = now_ms() / 1000;
    let vn_day_start_s = ((now_s + 7 * 3600).div_euclid(86_400) * 86_400) - 7 * 3600;
    let start_ms = vn_day_start_s * 1000;
    conn.query_row(
        "SELECT COUNT(*) FROM match_history WHERE profile_id=?1 AND ranked=1 AND ended_ms>=?2",
        params![pid as i64, start_ms],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
    .max(0)
}

fn slots_json() -> Value {
    Value::Array(
        SPIN_SLOTS
            .iter()
            .map(|s| {
                json!({
                    "index": s.index,
                    "id": s.id,
                    "label": s.label,
                    "name": s.name,
                    "rarity": s.rarity,
                    "weight": s.weight,
                    "itemId": s.item_id,
                    "qty": s.qty,
                    "gold": s.gold,
                    "boundGold": s.bound_gold,
                    "silver": s.silver,
                    "icon": s.icon,
                })
            })
            .collect(),
    )
}

fn offers_json() -> Value {
    Value::Array(
        CHILL_OFFERS
            .iter()
            .map(|o| {
                json!({
                    "id": o.id,
                    "name": o.name,
                    "subtitle": o.subtitle,
                    "cost": o.cost,
                    "icon": o.icon,
                    "badge": o.badge,
                })
            })
            .collect(),
    )
}

pub fn status_payload(conn: &Connection, pid: u64) -> Value {
    let data = load_state(conn, pid);
    let inv = py_storage::read_inventory(conn, pid).unwrap_or_default();
    let tickets = ticket_count(&inv);
    let today = today_vn();
    let daily_free_claimed = data
        .get("dailyFreeDate")
        .and_then(|v| v.as_str())
        .map_or(false, |d| d == today);
    let match_date_ok = data
        .get("dailyMatchDate")
        .and_then(|v| v.as_str())
        .map_or(false, |d| d == today);
    let match_claimed = if match_date_ok {
        data.get("dailyMatchClaimed")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .clamp(0, DAILY_MATCH_BONUS_MAX_MATCHES)
    } else {
        0
    };
    let matches_today = today_ranked_matches_count(conn, pid).min(DAILY_MATCH_BONUS_MAX_MATCHES);
    let match_claimable = (matches_today - match_claimed).max(0);

    json!({
        "success": true,
        "ticketItemId": CHILL_TICKET_ITEM_ID,
        "tickets": tickets,
        "spinCost1": SPIN_COST_1,
        "spinCost10": SPIN_COST_10,
        "pity": data.get("pity").and_then(|v| v.as_i64()).unwrap_or(0),
        "pityMax": PITY_THRESHOLD,
        "totalSpins": data.get("totalSpins").and_then(|v| v.as_i64()).unwrap_or(0),
        "totalExchanges": data.get("totalExchanges").and_then(|v| v.as_i64()).unwrap_or(0),
        "dailyFreeAmount": DAILY_FREE_TICKETS,
        "dailyFreeClaimed": daily_free_claimed,
        "matchesToday": matches_today,
        "matchClaimed": match_claimed,
        "matchMax": DAILY_MATCH_BONUS_MAX_MATCHES,
        "matchTicketPerGame": DAILY_MATCH_BONUS_PER_MATCH,
        "matchClaimableTickets": match_claimable * DAILY_MATCH_BONUS_PER_MATCH,
        "slots": slots_json(),
        "offers": offers_json(),
        "history": data.get("history").cloned().unwrap_or_else(|| json!([])),
    })
}

pub fn claim_tickets(conn: &Connection, pid: u64, kind: &str) -> Result<Value, String> {
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| e.to_string())?;
    let res = (|| -> Result<(i64, String), String> {
        let mut data = load_state(conn, pid);
        let mut inv = py_storage::read_inventory(conn, pid).unwrap_or_default();
        let today = today_vn();
        let (granted, msg) = match kind {
            "daily" => {
                if data.get("dailyFreeDate").and_then(|v| v.as_str()) == Some(today.as_str()) {
                    return Err(format!(
                        "Hôm nay bạn đã điểm danh nhận {} Vé Quay 777 rồi!",
                        DAILY_FREE_TICKETS
                    ));
                }
                data.insert("dailyFreeDate".into(), json!(today));
                add_item_to_inv(&mut inv, 2, CHILL_TICKET_ITEM_ID, DAILY_FREE_TICKETS, 9999);
                (
                    DAILY_FREE_TICKETS,
                    format!(
                        "Điểm danh thành công! Nhận +{} Vé Quay 777!",
                        DAILY_FREE_TICKETS
                    ),
                )
            }
            "matches" => {
                let same_day =
                    data.get("dailyMatchDate").and_then(|v| v.as_str()) == Some(today.as_str());
                let prev = if same_day {
                    data.get("dailyMatchClaimed")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0)
                } else {
                    0
                };
                let done = today_ranked_matches_count(conn, pid).min(DAILY_MATCH_BONUS_MAX_MATCHES);
                let claimable = (done - prev).max(0);
                if claimable <= 0 {
                    return Err("Chưa có thêm trận Xếp hạng nào hôm nay để nhận vé.".into());
                }
                let qty = claimable * DAILY_MATCH_BONUS_PER_MATCH;
                data.insert("dailyMatchDate".into(), json!(today));
                data.insert("dailyMatchClaimed".into(), json!(done));
                add_item_to_inv(&mut inv, 2, CHILL_TICKET_ITEM_ID, qty, 9999);
                (
                    qty,
                    format!(
                        "Đã nhận +{} Vé Quay từ {} trận Xếp hạng hôm nay!",
                        qty, claimable
                    ),
                )
            }
            _ => return Err("Loại nhận vé không hợp lệ.".into()),
        };
        py_storage::write_inventory(conn, pid, &inv)?;
        if let Some(arr) = data.get_mut("history").and_then(|v| v.as_array_mut()) {
            arr.push(json!({
                "at": now_ms(),
                "type": "claim",
                "cost": 0,
                "title": format!("Nhận +{} Vé Quay", granted),
                "rarity": "rare",
            }));
        }
        save_state(conn, pid, &mut data)?;
        Ok((granted, msg))
    })();
    match res {
        Ok((granted, msg)) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            let mut out = status_payload(conn, pid);
            if let Some(o) = out.as_object_mut() {
                o.insert("grantedTickets".into(), json!(granted));
                o.insert("message".into(), json!(msg));
            }
            Ok(out)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

fn roll_slot(rng: &mut impl Rng, force_legendary: bool) -> &'static SpinSlot {
    if force_legendary {
        let legs: Vec<&SpinSlot> = SPIN_SLOTS
            .iter()
            .filter(|s| s.rarity == "legendary")
            .collect();
        return legs[rng.gen_range(0..legs.len())];
    }
    let total: u32 = SPIN_SLOTS.iter().map(|s| s.weight).sum();
    let mut pick = rng.gen_range(0..total);
    for s in &SPIN_SLOTS {
        if pick < s.weight {
            return s;
        }
        pick -= s.weight;
    }
    &SPIN_SLOTS[SPIN_SLOTS.len() - 1]
}

pub fn spin(conn: &Connection, pid: u64, count: i64) -> Result<Value, String> {
    let (spins, cost) = match count {
        1 => (1usize, SPIN_COST_1),
        10 => (10usize, SPIN_COST_10),
        _ => return Err("Chỉ hỗ trợ Quay 1 Lần (1 Vé) hoặc Quay 10 Lần (10 Vé).".into()),
    };
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| e.to_string())?;
    let res = (|| -> Result<Vec<Value>, String> {
        let mut data = load_state(conn, pid);
        let mut inv = py_storage::read_inventory(conn, pid).unwrap_or_default();
        deduct_tickets(&mut inv, cost)?;

        let mut wallet = py_storage::read_wallet(conn, pid).unwrap_or([0; 6]);
        let mut wallet_dirty = false;
        let mut pity = data.get("pity").and_then(|v| v.as_i64()).unwrap_or(0);
        let mut total_spins = data.get("totalSpins").and_then(|v| v.as_i64()).unwrap_or(0);
        let mut rng = rand::thread_rng();
        let mut results = Vec::with_capacity(spins);

        for _ in 0..spins {
            pity += 1;
            total_spins += 1;
            let force_leg = pity >= PITY_THRESHOLD;
            let slot = roll_slot(&mut rng, force_leg);
            if slot.rarity == "legendary" {
                pity = 0;
            }
            let mut display_name = slot.name.to_string();
            let mut display_icon = slot.icon.to_string();
            let mut converted_dup = false;

            if slot.item_id > 0 {
                if slot.container == 9 && has_permanent_item(&inv, 9, slot.item_id) {
                    let bonus = slot.dup_fallback_sss.max(3);
                    add_item_to_inv(&mut inv, 3, 3000952, bonus, 999);
                    display_name = format!("{} (Đã có → +{} Phiếu Skin SSS)", slot.name, bonus);
                    display_icon = "/login_override/icons/skin_ticket_sss.png".to_string();
                    converted_dup = true;
                } else {
                    let stack = if slot.container == 9 { 1 } else { 9999 };
                    add_item_to_inv(&mut inv, slot.container, slot.item_id, slot.qty, stack);
                }
            }
            if slot.gold > 0 {
                wallet[0] += slot.gold;
                wallet_dirty = true;
            }
            if slot.bound_gold > 0 {
                wallet[2] += slot.bound_gold;
                wallet_dirty = true;
            }
            if slot.silver > 0 {
                wallet[1] += slot.silver;
                wallet_dirty = true;
            }
            results.push(json!({
                "slotIndex": slot.index,
                "id": slot.id,
                "name": display_name,
                "rarity": slot.rarity,
                "icon": display_icon,
                "convertedDup": converted_dup,
            }));
        }

        py_storage::write_inventory(conn, pid, &inv)?;
        if wallet_dirty {
            py_storage::write_wallet(conn, pid, wallet)?;
        }
        data.insert("pity".into(), json!(pity));
        data.insert("totalSpins".into(), json!(total_spins));
        if let Some(arr) = data.get_mut("history").and_then(|v| v.as_array_mut()) {
            let summary = if results.len() == 1 {
                results[0]["name"].as_str().unwrap_or("Quà").to_string()
            } else {
                let best = results
                    .iter()
                    .find(|r| r["rarity"] == "legendary")
                    .or_else(|| results.iter().find(|r| r["rarity"] == "epic"))
                    .unwrap_or(&results[0]);
                format!(
                    "Quay x10 · Nổi bật: {}",
                    best["name"].as_str().unwrap_or("Quà")
                )
            };
            let best_rar = if results.iter().any(|r| r["rarity"] == "legendary") {
                "legendary"
            } else if results.iter().any(|r| r["rarity"] == "epic") {
                "epic"
            } else {
                "rare"
            };
            arr.push(json!({
                "at": now_ms(),
                "type": "spin",
                "cost": cost,
                "title": summary,
                "rarity": best_rar,
            }));
        }
        save_state(conn, pid, &mut data)?;
        Ok(results)
    })();

    match res {
        Ok(results) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            let mut out = status_payload(conn, pid);
            if let Some(o) = out.as_object_mut() {
                o.insert("cost".into(), json!(cost));
                o.insert("results".into(), Value::Array(results));
                o.insert("message".into(), json!("Quay thưởng thành công!"));
            }
            Ok(out)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

pub fn exchange(conn: &Connection, pid: u64, offer_id: &str) -> Result<Value, String> {
    let offer = CHILL_OFFERS
        .iter()
        .find(|o| o.id == offer_id.trim())
        .ok_or_else(|| "Gói đổi quà không tồn tại.".to_string())?;
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| e.to_string())?;
    let res = (|| -> Result<String, String> {
        let mut data = load_state(conn, pid);
        let mut inv = py_storage::read_inventory(conn, pid).unwrap_or_default();
        deduct_tickets(&mut inv, offer.cost)?;

        let mut wallet = py_storage::read_wallet(conn, pid).unwrap_or([0; 6]);
        let mut wallet_dirty = false;
        let reward_text: String;

        match offer.id {
            "chill_box" => {
                wallet[2] += 1_000;
                wallet[1] += 100_000;
                wallet_dirty = true;
                add_item_to_inv(&mut inv, 3, 3000006, 10, 999);
                reward_text = "1.000 Xu Khóa + 100.000 Bạc + x10 Volfram LV.6".into();
            }
            "lucky_skin_pack" => {
                add_item_to_inv(&mut inv, 3, 3000952, 3, 999);
                add_item_to_inv(&mut inv, 3, 3000151, 3, 999);
                reward_text = "x3 Phiếu Đổi Skin SSS + x3 Phiếu Đổi Skin Tank".into();
            }
            "mystery_egg_pack" => {
                add_item_to_inv(&mut inv, 2, 2019999, 2, 999);
                add_item_to_inv(&mut inv, 2, 2600004, 10, 999);
                reward_text = "x2 Trứng Tank Ngẫu Nhiên + x10 Bóng Thần Bí".into();
            }
            "chill_halo_trio" => {
                let mut granted_halos = 0;
                for hid in [5500012u64, 5500013, 5500014] {
                    if !has_permanent_item(&inv, 9, hid) {
                        add_item_to_inv(&mut inv, 9, hid, 1, 1);
                        granted_halos += 1;
                    }
                }
                if granted_halos == 0 {
                    add_item_to_inv(&mut inv, 3, 3000952, 10, 999);
                    reward_text = "Đã đủ 3 vòng → Quy đổi x10 Phiếu Đổi Skin SSS".into();
                } else {
                    reward_text = format!(
                        "Đã nhận {} Vòng Sáng Chill (Pha Lê / Thiên Dực / Ngân Hà)",
                        granted_halos
                    );
                }
            }
            _ => return Err("Gói đổi quà không hợp lệ.".into()),
        }

        py_storage::write_inventory(conn, pid, &inv)?;
        if wallet_dirty {
            py_storage::write_wallet(conn, pid, wallet)?;
        }
        let ex = data
            .get("totalExchanges")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            + 1;
        data.insert("totalExchanges".into(), json!(ex));
        if let Some(arr) = data.get_mut("history").and_then(|v| v.as_array_mut()) {
            arr.push(json!({
                "at": now_ms(),
                "type": "exchange",
                "cost": offer.cost,
                "title": format!("Đổi {} → {}", offer.name, reward_text),
                "rarity": "epic",
            }));
        }
        save_state(conn, pid, &mut data)?;
        Ok(reward_text)
    })();

    match res {
        Ok(reward_text) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            let mut out = status_payload(conn, pid);
            if let Some(o) = out.as_object_mut() {
                o.insert("offerId".into(), json!(offer.id));
                o.insert("rewardText".into(), json!(reward_text.clone()));
                o.insert(
                    "message".into(),
                    json!(format!("Đổi thành công {}: {}", offer.name, reward_text)),
                );
            }
            Ok(out)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chill_event_claim_spin_and_exchange_end_to_end() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings(name TEXT PRIMARY KEY, value TEXT);
             CREATE TABLE worlds(profile_id INTEGER PRIMARY KEY, state TEXT, updated_ms INTEGER);
             CREATE TABLE match_history(profile_id INTEGER, match_uuid TEXT, season_id INTEGER, ended_ms INTEGER, ranked INTEGER, data TEXT);",
        )
        .unwrap();
        let pid = 999u64;
        py_storage::write_wallet(&conn, pid, [0; 6]).unwrap();

        assert_eq!(SPIN_SLOTS.len(), 20);
        // 1. Daily claim gives DAILY_FREE_TICKETS (10) tickets, second claim same day rejected
        let c1 = claim_tickets(&conn, pid, "daily").unwrap();
        assert_eq!(c1["tickets"].as_i64(), Some(DAILY_FREE_TICKETS));
        assert!(claim_tickets(&conn, pid, "daily").is_err());

        // Add extra tickets to test x10 + exchange cleanly
        let mut inv = py_storage::read_inventory(&conn, pid).unwrap_or_default();
        add_item_to_inv(&mut inv, 2, CHILL_TICKET_ITEM_ID, 25, 9999);
        py_storage::write_inventory(&conn, pid, &inv).unwrap();

        // 2. Spin x1 deducts 1 ticket (or grants bonus tickets if landed on ticket_bonus_2/3)
        let s1 = spin(&conn, pid, 1).unwrap();
        assert_eq!(s1["results"].as_array().unwrap().len(), 1);
        assert_eq!(s1["totalSpins"].as_i64(), Some(1));

        // 3. Spin x10 succeeds and returns 10 results
        let s10 = spin(&conn, pid, 10).unwrap();
        assert_eq!(s10["results"].as_array().unwrap().len(), 10);
        assert_eq!(s10["totalSpins"].as_i64(), Some(11));

        // 4. Exchange chill_box deducts 10 tickets and credits wallet + Volfram
        let before_ex = s10["tickets"].as_i64().unwrap();
        let ex = exchange(&conn, pid, "chill_box").unwrap();
        assert_eq!(ex["tickets"].as_i64(), Some(before_ex - 10));
        let w = py_storage::read_wallet(&conn, pid).unwrap();
        assert!(w[2] >= 1_000 && w[1] >= 100_000);
    }
}
