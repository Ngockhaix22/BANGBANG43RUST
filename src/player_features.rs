//! Player progression, VIP, Inventory, Quests, Bóng Thần Bí Wheel, Christmas Exchange,
//! and Maintenance Mode — full parity with `D:\BANGBANG` persisted in SQLite `settings` & `worlds`.

use crate::db::DbStore;
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SWEEP_TICKET_ID: u64 = 8000006;
pub const WHEEL_BALL_ID: u64 = 2600004;
pub const CANDY_ITEM_ID: u64 = 3000501;
pub const SNOWFLAKE_ITEM_ID: u64 = 3000502;

fn today_key() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("day-{}", secs / 86_400)
}

// ============================================================================
// 1. MAINTENANCE MODE (Admin Center -> Online & Hàng Chờ)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaintenanceConfig {
    pub enabled: bool,
    pub message: String,
    #[serde(rename = "allowList", default)]
    pub allow_list: Vec<String>,
}

impl Default for MaintenanceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            message: "Máy chủ đang bảo trì nâng cấp, vui lòng quay lại sau ít phút!".to_string(),
            allow_list: Vec::new(),
        }
    }
}

pub fn load_maintenance(db: &DbStore) -> MaintenanceConfig {
    db.get_setting("maintenance_mode")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<MaintenanceConfig>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_maintenance(db: &DbStore, cfg: &MaintenanceConfig) -> Result<(), String> {
    let raw = serde_json::to_string(cfg).map_err(|e| e.to_string())?;
    db.set_setting("maintenance_mode", &raw)
}

pub fn is_blocked_by_maintenance(db: &DbStore, username: &str) -> Option<String> {
    let cfg = load_maintenance(db);
    if !cfg.enabled {
        return None;
    }
    let uname = username.trim().to_ascii_lowercase();
    if cfg
        .allow_list
        .iter()
        .any(|a| a.trim().to_ascii_lowercase() == uname)
    {
        return None;
    }
    Some(if cfg.message.trim().is_empty() {
        "Máy chủ đang bảo trì, vui lòng quay lại sau.".to_string()
    } else {
        cfg.message
    })
}

// ============================================================================
// 2. VIP SYSTEM (/api/vip/status, /api/vip/buy, /api/vip/claim)
// ============================================================================

const VIP_PRICES: [(u8, i64, &str); 6] = [
    (1, 100, "VIP 1 · 100 Xu"),
    (2, 300, "VIP 2 · 300 Xu"),
    (3, 600, "VIP 3 · 600 Xu (Mở Vòng Quay VIP)"),
    (4, 1200, "VIP 4 · 1.200 Xu"),
    (5, 2500, "VIP 5 · 2.500 Xu"),
    (6, 5000, "VIP 6 · 5.000 Xu (+2 Mạng PvE)"),
];

pub fn vip_status(db: &DbStore, profile_id: u64) -> Value {
    let prof = db.load_profile(profile_id).ok().flatten();
    let vip = prof.as_ref().map(|p| p.vip_level).unwrap_or(0);
    let key = format!("vip_claimed:{}:{}", profile_id, today_key());
    let daily_claimed = db
        .get_setting(&key)
        .ok()
        .flatten()
        .map(|v| v == "1")
        .unwrap_or(false);
    let tiers: Vec<Value> = VIP_PRICES
        .iter()
        .map(|(lv, cost, label)| {
            json!({
                "level": lv,
                "cost": cost,
                "label": label,
                "unlocked": vip >= *lv,
            })
        })
        .collect();
    json!({
        "success": true,
        "vip": vip,
        "vipLevel": vip,
        "dailyClaimed": daily_claimed,
        "tiers": tiers,
        "currency": prof.map(|p| p.currency),
    })
}

pub fn vip_buy(db: &DbStore, profile_id: u64, target_level: u8) -> Value {
    let Some((_, cost, _)) = VIP_PRICES.iter().find(|(lv, _, _)| *lv == target_level) else {
        return json!({ "success": false, "message": "Cấp VIP không hợp lệ (1–6)." });
    };
    let current = db
        .load_profile(profile_id)
        .ok()
        .flatten()
        .map(|p| p.vip_level)
        .unwrap_or(0);
    if current >= target_level {
        return json!({ "success": false, "message": format!("Bạn đã đạt VIP {} rồi.", current) });
    }
    match db.adjust_currency(profile_id, -(*cost), 0, 0) {
        Ok(cur) => {
            let _ = db.set_vip_level(profile_id, target_level);
            json!({
                "success": true,
                "vip": target_level,
                "vipLevel": target_level,
                "currency": cur,
                "message": format!("Kích hoạt thành công VIP {}!", target_level),
            })
        }
        Err(_) => json!({
            "success": false,
            "message": format!("Không đủ Xu để nâng cấp VIP {} (cần {} Xu).", target_level, cost),
        }),
    }
}

pub fn vip_claim(db: &DbStore, profile_id: u64) -> Value {
    let vip = db
        .load_profile(profile_id)
        .ok()
        .flatten()
        .map(|p| p.vip_level)
        .unwrap_or(0);
    if vip == 0 {
        return json!({ "success": false, "message": "Bạn chưa kích hoạt VIP." });
    }
    let key = format!("vip_claimed:{}:{}", profile_id, today_key());
    if db.get_setting(&key).ok().flatten().as_deref() == Some("1") {
        return json!({ "success": false, "message": "Hôm nay bạn đã nhận quà VIP rồi!" });
    }
    let silver_bonus = (vip as i64) * 20_000;
    let gift_bonus = (vip as i64) * 200;
    let cur = match db.adjust_currency(profile_id, 0, gift_bonus, silver_bonus) {
        Ok(c) => c,
        Err(e) => return json!({ "success": false, "message": e }),
    };
    let _ = db.set_setting(&key, "1");
    json!({
        "success": true,
        "vip": vip,
        "dailyClaimed": true,
        "rewards": { "silver": silver_bonus, "gift": gift_bonus },
        "currency": cur,
        "message": format!("Nhận quà VIP {} thành công: +{} Bạc, +{} Xu khóa!", vip, silver_bonus, gift_bonus),
    })
}

// ============================================================================
// 3. INVENTORY ACTIONS (move, sort, material-exchange)
// ============================================================================

pub fn material_exchange_recipes() -> Value {
    json!({
        "success": true,
        "recipes": [
            { "id": "armor_1_to_2", "fromId": 3000001, "fromQty": 5, "toId": 3000003, "toQty": 1, "name": "Đổi Giáp No.1 -> No.2" },
            { "id": "armor_2_to_3", "fromId": 3000003, "fromQty": 5, "toId": 3000004, "toQty": 1, "name": "Đổi Giáp No.2 -> No.3" },
            { "id": "armor_3_to_4", "fromId": 3000004, "fromQty": 5, "toId": 3000005, "toQty": 1, "name": "Đổi Giáp No.3 -> No.4" },
            { "id": "armor_4_to_5", "fromId": 3000005, "fromQty": 5, "toId": 3000006, "toQty": 1, "name": "Đổi Giáp No.4 -> Volfram LV.6" },
        ]
    })
}

pub fn material_exchange_execute(
    db: &DbStore,
    profile_id: u64,
    recipe_id: &str,
    count: i32,
) -> Value {
    let count = count.clamp(1, 100);
    let (from_id, from_qty, to_id, to_qty) = match recipe_id {
        "armor_1_to_2" => (3000001u64, 5, 3000003u64, 1),
        "armor_2_to_3" => (3000003, 5, 3000004, 1),
        "armor_3_to_4" => (3000004, 5, 3000005, 1),
        "armor_4_to_5" => (3000005, 5, 3000006, 1),
        _ => {
            return json!({ "success": false, "message": "Công thức đổi nguyên liệu không hợp lệ." })
        }
    };
    let need = from_qty * count;
    if let Err(e) = db.consume_item(profile_id, from_id, need) {
        return json!({ "success": false, "message": e });
    }
    let granted = to_qty * count;
    let new_to = db
        .grant_item(profile_id, to_id, 3, granted)
        .unwrap_or(granted);
    json!({
        "success": true,
        "recipeId": recipe_id,
        "consumed": { "itemId": from_id, "count": need },
        "granted": { "itemId": to_id, "count": granted, "total": new_to },
        "message": format!(
            "Đổi thành công x{} {}!",
            granted,
            crate::admin_center::resolve_item_name(Some(db), u64::from(to_id))
        ),
    })
}

// ============================================================================
// 4. PROGRESSION (Achievements, Sprays, Lv.6 Medals) + QUESTS
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct ProgressionState {
    claimed_achievements: Vec<String>,
    equipped_spray: u32,
    equipped_medal: u32,
    medal_levels: std::collections::HashMap<String, u8>,
    claimed_quests: Vec<String>,
    wheel_bubbles: i32,
    wheel_free_day: String,
    wheel_spins_total: u32,
}

fn load_prog(db: &DbStore, profile_id: u64) -> ProgressionState {
    let key = format!("prog_v1:{}", profile_id);
    db.get_setting(&key)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_prog(db: &DbStore, profile_id: u64, st: &ProgressionState) {
    let key = format!("prog_v1:{}", profile_id);
    if let Ok(raw) = serde_json::to_string(st) {
        let _ = db.set_setting(&key, &raw);
    }
}

pub fn player_progression(db: &DbStore, profile_id: u64) -> Value {
    let st = load_prog(db, profile_id);
    let prof = db.load_profile(profile_id).ok().flatten();
    let tank_count = prof.as_ref().map(|p| p.tanks.len()).unwrap_or(1);
    let achievements = json!([
        { "id": "ach_first_tank", "name": "Chiến Binh Mới", "desc": "Sở hữu ít nhất 1 chiến xa", "progress": tank_count, "target": 1, "rewardSilver": 20000, "claimed": st.claimed_achievements.contains(&"ach_first_tank".to_string()) },
        { "id": "ach_collector_5", "name": "Nhà Sưu Tập", "desc": "Sở hữu 5 chiến xa trong Gara", "progress": tank_count, "target": 5, "rewardSilver": 50000, "claimed": st.claimed_achievements.contains(&"ach_collector_5".to_string()) },
        { "id": "ach_collector_15", "name": "Chỉ Huy Hạm Đội", "desc": "Sở hữu 15 chiến xa trong Gara", "progress": tank_count, "target": 15, "rewardGift": 1000, "claimed": st.claimed_achievements.contains(&"ach_collector_15".to_string()) },
    ]);
    let sprays: Vec<Value> = (1..=23)
        .map(|id| json!({ "id": id, "name": format!("Xịt Sơn #{}", id), "unlocked": true, "equipped": st.equipped_spray == id }))
        .collect();
    let medals: Vec<Value> = (1..=10)
        .map(|id| {
            let lv = *st.medal_levels.get(&id.to_string()).unwrap_or(&1);
            json!({
                "id": id,
                "name": format!("Huân Chương Đặc Biệt #{}", id),
                "level": lv,
                "maxLevel": 6,
                "atkBonus": (lv as i32) * 8,
                "hpBonus": (lv as i32) * 120,
                "equipped": st.equipped_medal == id,
            })
        })
        .collect();
    json!({
        "success": true,
        "achievements": achievements,
        "sprays": sprays,
        "equippedSpray": st.equipped_spray,
        "medals": medals,
        "equippedMedal": st.equipped_medal,
    })
}

pub fn claim_achievement(db: &DbStore, profile_id: u64, ach_id: &str) -> Value {
    let mut st = load_prog(db, profile_id);
    if st.claimed_achievements.iter().any(|x| x == ach_id) {
        return json!({ "success": false, "message": "Thành tích này đã được nhận thưởng." });
    }
    let (silver, gift) = match ach_id {
        "ach_first_tank" => (20_000, 0),
        "ach_collector_5" => (50_000, 0),
        "ach_collector_15" => (0, 1_000),
        _ => return json!({ "success": false, "message": "Không tìm thấy thành tích." }),
    };
    let cur = match db.adjust_currency(profile_id, 0, gift, silver) {
        Ok(c) => c,
        Err(e) => return json!({ "success": false, "message": e }),
    };
    st.claimed_achievements.push(ach_id.to_string());
    save_prog(db, profile_id, &st);
    json!({ "success": true, "achievementId": ach_id, "currency": cur, "message": "Nhận thưởng thành tích thành công!" })
}

pub fn equip_spray(db: &DbStore, profile_id: u64, spray_id: u32) -> Value {
    let mut st = load_prog(db, profile_id);
    st.equipped_spray = spray_id;
    save_prog(db, profile_id, &st);
    json!({ "success": true, "equippedSpray": spray_id, "message": "Đã trang bị Xịt Sơn!" })
}

pub fn upgrade_medal(db: &DbStore, profile_id: u64, medal_id: u32) -> Value {
    let mut st = load_prog(db, profile_id);
    let key = medal_id.to_string();
    let lv = *st.medal_levels.get(&key).unwrap_or(&1);
    if lv >= 6 {
        return json!({ "success": false, "message": "Huân chương đã đạt cấp tối đa (Lv.6)!" });
    }
    let cost = (lv as i64) * 15_000;
    let cur = match db.adjust_currency(profile_id, 0, 0, -cost) {
        Ok(c) => c,
        Err(_) => {
            return json!({ "success": false, "message": format!("Không đủ Bạc để nâng cấp Huân chương (cần {} Bạc).", cost) })
        }
    };
    let next_lv = lv + 1;
    st.medal_levels.insert(key, next_lv);
    save_prog(db, profile_id, &st);
    json!({ "success": true, "medalId": medal_id, "level": next_lv, "currency": cur, "message": format!("Nâng cấp Huân chương lên Lv.{} thành công!", next_lv) })
}

pub fn equip_medal(db: &DbStore, profile_id: u64, medal_id: u32) -> Value {
    let mut st = load_prog(db, profile_id);
    st.equipped_medal = medal_id;
    save_prog(db, profile_id, &st);
    json!({ "success": true, "equippedMedal": medal_id, "message": "Đã trang bị Huân chương!" })
}

pub fn player_quests(db: &DbStore, profile_id: u64) -> Value {
    let st = load_prog(db, profile_id);
    let day = today_key();
    let q_login = format!("daily_login:{}", day);
    let q_pve = format!("daily_pve:{}", day);
    let q_ranked = format!("daily_ranked:{}", day);
    json!({
        "success": true,
        "quests": [
            { "id": q_login, "type": "daily", "name": "Điểm Danh Hàng Ngày", "desc": "Đăng nhập vào Bang Bang 43 hôm nay", "progress": 1, "target": 1, "rewardSilver": 25000, "rewardGift": 200, "claimed": st.claimed_quests.contains(&q_login) },
            { "id": q_pve, "type": "daily", "name": "Chinh Phục Phó Bản", "desc": "Hoàn thành hoặc càn quét 1 trận Phó Bản", "progress": 1, "target": 1, "rewardSilver": 35000, "rewardItem": SWEEP_TICKET_ID, "claimed": st.claimed_quests.contains(&q_pve) },
            { "id": q_ranked, "type": "weekly", "name": "Xạ Thủ Xếp Hạng", "desc": "Hoàn thành 3 trận Đấu Rank", "progress": 0, "target": 3, "rewardGift": 1000, "claimed": st.claimed_quests.contains(&q_ranked) },
        ]
    })
}

pub fn claim_quest(db: &DbStore, profile_id: u64, quest_id: &str) -> Value {
    let mut st = load_prog(db, profile_id);
    if st.claimed_quests.iter().any(|x| x == quest_id) {
        return json!({ "success": false, "message": "Nhiệm vụ này đã nhận thưởng rồi." });
    }
    let (silver, gift, bonus_item) = if quest_id.starts_with("daily_login:") {
        (25_000, 200, None)
    } else if quest_id.starts_with("daily_pve:") {
        (35_000, 0, Some(SWEEP_TICKET_ID))
    } else if quest_id.starts_with("daily_ranked:") {
        (0, 1_000, None)
    } else {
        return json!({ "success": false, "message": "Nhiệm vụ không hợp lệ." });
    };
    let cur = match db.adjust_currency(profile_id, 0, gift, silver) {
        Ok(c) => c,
        Err(e) => return json!({ "success": false, "message": e }),
    };
    if let Some(iid) = bonus_item {
        let _ = db.grant_item(profile_id, iid, 2, 2);
    }
    st.claimed_quests.push(quest_id.to_string());
    save_prog(db, profile_id, &st);
    json!({ "success": true, "questId": quest_id, "currency": cur, "message": "Nhận thưởng nhiệm vụ thành công!" })
}

// ============================================================================
// 5. BÓNG THẦN BÍ WHEEL (/api/player/wheel, /spin, /buy, /bubble)
// ============================================================================

pub const ADMIN_WHEEL_CONFIG_SETTING: &str = "admin_wheel_config_v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WheelSlot {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub cash: i64,
    #[serde(default)]
    pub gift: i64,
    #[serde(default)]
    pub silver: i64,
    #[serde(default)]
    pub item_id: u64,
    #[serde(default)]
    pub item_qty: i32,
    #[serde(default)]
    pub item_qty_max: i32,
    #[serde(default = "default_weight")]
    pub weight: u32,
    #[serde(default)]
    pub rare: bool,
    #[serde(default)]
    pub icon: String,
}

fn default_weight() -> u32 {
    10
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WheelConfig {
    pub ball_price_cash: i64,
    pub ball_price_gift: i64,
    pub normal_spin_balls: i32,
    pub vip_spin_balls: i32,
    pub vip_multiplier: i64,
    pub bubble_threshold: i32,
    pub bubble_gift: i64,
    pub bubble_silver: i64,
    pub slots: Vec<WheelSlot>,
}

pub fn default_wheel_config() -> WheelConfig {
    WheelConfig {
        ball_price_cash: 100,
        ball_price_gift: 200,
        normal_spin_balls: 1,
        vip_spin_balls: 2,
        vip_multiplier: 2,
        bubble_threshold: 5,
        bubble_gift: 1_500,
        bubble_silver: 100_000,
        slots: vec![
            WheelSlot {
                id: "s0".into(),
                label: "+50.000 Bạc".into(),
                cash: 0,
                gift: 0,
                silver: 50_000,
                item_id: 0,
                item_qty: 0,
                item_qty_max: 0,
                weight: 20,
                rare: false,
                icon: "./assets_fvn/items/silver.png".into(),
            },
            WheelSlot {
                id: "s1".into(),
                label: "+500 Xu Khóa".into(),
                cash: 0,
                gift: 500,
                silver: 0,
                item_id: 0,
                item_qty: 0,
                item_qty_max: 0,
                weight: 16,
                rare: false,
                icon: "./assets_fvn/items/gift.png".into(),
            },
            WheelSlot {
                id: "s2".into(),
                label: "Vé Quét Phó Bản x3".into(),
                cash: 0,
                gift: 0,
                silver: 0,
                item_id: SWEEP_TICKET_ID,
                item_qty: 3,
                item_qty_max: 3,
                weight: 14,
                rare: false,
                icon: "./assets_fvn/items/sweep.png".into(),
            },
            WheelSlot {
                id: "s3".into(),
                label: "+100.000 Bạc".into(),
                cash: 0,
                gift: 0,
                silver: 100_000,
                item_id: 0,
                item_qty: 0,
                item_qty_max: 0,
                weight: 15,
                rare: false,
                icon: "./assets_fvn/items/silver.png".into(),
            },
            WheelSlot {
                id: "s4".into(),
                label: "Thạch Anh Mặt Trời x5".into(),
                cash: 0,
                gift: 0,
                silver: 0,
                item_id: 3000148,
                item_qty: 5,
                item_qty_max: 5,
                weight: 12,
                rare: false,
                icon: "/html5/assets_fvn/items/icon_skillitem_01.webp".into(),
            },
            WheelSlot {
                id: "s5".into(),
                label: "+1.000 Xu Khóa".into(),
                cash: 0,
                gift: 1_000,
                silver: 0,
                item_id: 0,
                item_qty: 0,
                item_qty_max: 0,
                weight: 10,
                rare: true,
                icon: "./assets_fvn/items/gift.png".into(),
            },
            WheelSlot {
                id: "s6".into(),
                label: "Volfram LV.6 x5".into(),
                cash: 0,
                gift: 0,
                silver: 0,
                item_id: 3000006,
                item_qty: 5,
                item_qty_max: 5,
                weight: 8,
                rare: true,
                icon: "/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2".into(),
            },
            WheelSlot {
                id: "s7".into(),
                label: "Phiếu Đổi Skin Tank x1-3".into(),
                cash: 0,
                gift: 0,
                silver: 0,
                item_id: 3000151,
                item_qty: 1,
                item_qty_max: 3,
                weight: 5,
                rare: true,
                icon: "/login_override/icons/skin_ticket_ss.png".into(),
            },
        ],
    }
}

pub fn load_wheel_config(db: &DbStore) -> WheelConfig {
    if let Ok(Some(raw)) = db.get_setting(ADMIN_WHEEL_CONFIG_SETTING) {
        if let Ok(cfg) = serde_json::from_str::<WheelConfig>(&raw) {
            if !cfg.slots.is_empty() {
                return cfg;
            }
        }
    }
    default_wheel_config()
}

pub fn save_wheel_config(db: &DbStore, cfg: &WheelConfig) -> Result<WheelConfig, String> {
    if cfg.slots.is_empty() {
        return Err("Vòng quay phải có ít nhất 1 ô phần thưởng.".into());
    }
    let mut clean = cfg.clone();
    clean.ball_price_cash = clean.ball_price_cash.clamp(1, 999_999);
    clean.ball_price_gift = clean.ball_price_gift.clamp(1, 999_999);
    clean.normal_spin_balls = clean.normal_spin_balls.clamp(1, 20);
    clean.vip_spin_balls = clean.vip_spin_balls.clamp(1, 50);
    clean.vip_multiplier = clean.vip_multiplier.clamp(1, 10);
    clean.bubble_threshold = clean.bubble_threshold.clamp(1, 100);
    clean.bubble_gift = clean.bubble_gift.max(0);
    clean.bubble_silver = clean.bubble_silver.max(0);
    for (i, s) in clean.slots.iter_mut().enumerate() {
        if s.id.trim().is_empty() {
            s.id = format!("s{}", i);
        }
        if s.weight == 0 {
            s.weight = 1;
        }
    }
    let raw = serde_json::to_string(&clean).map_err(|e| e.to_string())?;
    db.set_setting(ADMIN_WHEEL_CONFIG_SETTING, &raw)
        .map_err(|e| e.to_string())?;
    Ok(clean)
}

pub fn reset_wheel_config(db: &DbStore) -> WheelConfig {
    let _ = db.set_setting(ADMIN_WHEEL_CONFIG_SETTING, "");
    default_wheel_config()
}

pub fn wheel_status(db: &DbStore, profile_id: u64) -> Value {
    let st = load_prog(db, profile_id);
    let prof = db.load_profile(profile_id).ok().flatten();
    let vip = prof.as_ref().map(|p| p.vip_level).unwrap_or(0);
    let balls = db.count_item(profile_id, WHEEL_BALL_ID);
    let free_available = st.wheel_free_day != today_key();
    let cfg = load_wheel_config(db);
    json!({
        "success": true,
        "balls": balls,
        "freeAvailable": free_available,
        "vipLevel": vip,
        "vipUnlocked": vip >= 3,
        "bubbles": st.wheel_bubbles,
        "totalSpins": st.wheel_spins_total,
        "currency": prof.map(|p| p.currency),
        "config": cfg,
    })
}

pub fn wheel_buy(db: &DbStore, profile_id: u64, count: i32) -> Value {
    let count = count.clamp(1, 50);
    let cfg = load_wheel_config(db);
    let cash_cost = cfg.ball_price_cash * (count as i64);
    let gift_cost = cfg.ball_price_gift * (count as i64);
    let prof = match db.load_profile(profile_id).ok().flatten() {
        Some(p) => p,
        None => return json!({ "success": false, "message": "Không tìm thấy nhân vật." }),
    };
    let cur = if prof.currency.cash >= cash_cost {
        db.adjust_currency(profile_id, -cash_cost, 0, 0)
    } else if prof.currency.silver >= gift_cost {
        db.adjust_currency(profile_id, 0, -gift_cost, 0)
    } else {
        return json!({
            "success": false,
            "message": format!("Không đủ tiền mua {} Bóng Thần Bí (cần {} Xu hoặc {} Xu khóa).", count, cash_cost, gift_cost),
        });
    };
    match cur {
        Ok(c) => {
            let total = db
                .grant_item(profile_id, WHEEL_BALL_ID, 2, count)
                .unwrap_or(count);
            json!({
                "success": true,
                "balls": total,
                "bought": count,
                "currency": c,
                "message": format!("Mua thành công {} Bóng Thần Bí!", count),
            })
        }
        Err(e) => json!({ "success": false, "message": e }),
    }
}

pub fn wheel_spin(db: &DbStore, profile_id: u64, is_vip_wheel: bool) -> Value {
    let mut st = load_prog(db, profile_id);
    let cfg = load_wheel_config(db);
    let vip = db
        .load_profile(profile_id)
        .ok()
        .flatten()
        .map(|p| p.vip_level)
        .unwrap_or(0);
    if is_vip_wheel && vip < 3 {
        return json!({ "success": false, "message": "Vòng Quay VIP mở khóa từ VIP 3 trở lên!" });
    }
    let today = today_key();
    let used_free = !is_vip_wheel && st.wheel_free_day != today;
    if used_free {
        st.wheel_free_day = today;
    } else {
        let need_balls = if is_vip_wheel {
            cfg.vip_spin_balls
        } else {
            cfg.normal_spin_balls
        };
        if let Err(_) = db.consume_item(profile_id, WHEEL_BALL_ID, need_balls) {
            return json!({
                "success": false,
                "message": format!("Không đủ Bóng Thần Bí (cần {}).", need_balls),
            });
        }
    }
    let total_weight: u64 = cfg
        .slots
        .iter()
        .map(|s| s.weight.max(1) as u64)
        .sum::<u64>()
        .max(1);
    let mut roll = rand::thread_rng().gen_range(0..total_weight);
    let mut idx = 0usize;
    for (i, slot) in cfg.slots.iter().enumerate() {
        let w = slot.weight.max(1) as u64;
        if roll < w {
            idx = i;
            break;
        }
        roll -= w;
    }
    let slot = &cfg.slots[idx];
    let mult = if is_vip_wheel {
        cfg.vip_multiplier.max(1)
    } else {
        1
    };
    let cur = db
        .adjust_currency(
            profile_id,
            slot.cash * mult,
            slot.gift * mult,
            slot.silver * mult,
        )
        .ok();
    let mut granted_qty = 0i32;
    if slot.item_id > 0 && slot.item_qty > 0 {
        let base_qty = if slot.item_qty_max > slot.item_qty {
            rand::thread_rng().gen_range(slot.item_qty..=slot.item_qty_max)
        } else {
            slot.item_qty
        };
        granted_qty = base_qty * (mult as i32);
        let cont = if slot.item_id >= 3000000 && slot.item_id != 3000952 {
            3
        } else {
            2
        };
        let _ = db.grant_item(profile_id, slot.item_id, cont, granted_qty);
    }
    st.wheel_spins_total += 1;
    st.wheel_bubbles += 1;
    save_prog(db, profile_id, &st);
    let balls_left = db.count_item(profile_id, WHEEL_BALL_ID);
    let win_text = if granted_qty > 0 && slot.item_qty_max > slot.item_qty {
        format!("{} (nhận ngẫu nhiên x{})", slot.label, granted_qty)
    } else {
        slot.label.clone()
    };
    json!({
        "success": true,
        "sliceIndex": idx,
        "rewardName": win_text,
        "grantedQty": granted_qty,
        "rare": slot.rare,
        "balls": balls_left,
        "bubbles": st.wheel_bubbles,
        "freeAvailable": st.wheel_free_day != today_key(),
        "currency": cur,
        "message": format!("Chúc mừng! Bạn quay trúng: {}!", win_text),
    })
}

pub fn wheel_bubble_claim(db: &DbStore, profile_id: u64) -> Value {
    let mut st = load_prog(db, profile_id);
    let cfg = load_wheel_config(db);
    if st.wheel_bubbles < cfg.bubble_threshold {
        return json!({
            "success": false,
            "message": format!("Cần tích lũy ít nhất {} Bong Bóng Vòng Quay để đổi quà.", cfg.bubble_threshold),
        });
    }
    st.wheel_bubbles -= cfg.bubble_threshold;
    save_prog(db, profile_id, &st);
    let cur = db
        .adjust_currency(profile_id, 0, cfg.bubble_gift, cfg.bubble_silver)
        .ok();
    json!({
        "success": true,
        "bubbles": st.wheel_bubbles,
        "currency": cur,
        "message": format!(
            "Đổi {} Bong Bóng Vòng Quay thành công: +{} Xu khóa & +{} Bạc!",
            cfg.bubble_threshold, cfg.bubble_gift, cfg.bubble_silver
        ),
    })
}

// ============================================================================
// 6. CHRISTMAS EVENT EXCHANGE (/api/christmas/status & /api/christmas/exchange)
// ============================================================================

struct XmasOffer {
    id: &'static str,
    name: &'static str,
    category: &'static str,
    category_label: &'static str,
    desc: &'static str,
    candy: i32,
    snowflake: i32,
    qty_label: &'static str,
    icon: &'static str,
    item_id: u64,
    grant_qty: i32,
    container: u32,
}

const XMAS_OFFERS: &[XmasOffer] = &[
    XmasOffer {
        id: "tank_egg_giaolong",
        name: "Trứng Giao Long",
        category: "pet_egg",
        category_label: "Trứng Tank",
        desc: "Mở trong Túi Đồ: 10% nhận Tank vĩnh viễn Giao Long; 90% nhận Lân Ngọc Giao Long & nguyên liệu nâng cấp.",
        candy: 49,
        snowflake: 20,
        qty_label: "x1",
        icon: "/html5/assets/longvuong/icons/egg_giaolong.png",
        item_id: 2009308,
        grant_qty: 1,
        container: 2,
    },
    XmasOffer {
        id: "tank_lv6_armor",
        name: "Volfram (NL LV.6)",
        category: "tank_upgrade",
        category_label: "Nâng Cấp Tank",
        desc: "Vật liệu giáp Volfram dùng nâng cấp mọi Tank từ LV.5 lên LV.6.",
        candy: 10,
        snowflake: 5,
        qty_label: "x25",
        icon: "/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2",
        item_id: 3000006,
        grant_qty: 25,
        container: 3,
    },
    XmasOffer {
        id: "tank_egg_madara",
        name: "Trứng Madara",
        category: "pet_egg",
        category_label: "Trứng Tank",
        desc: "Mở trong Túi Đồ: 10% nhận Tank vĩnh viễn Madara; 90% nhận Tinh Hoa Madara & nguyên liệu nâng cấp.",
        candy: 49,
        snowflake: 20,
        qty_label: "x1",
        icon: "/html5/assets/madara/egg_madara.png?v=md-33",
        item_id: 2009310,
        grant_qty: 1,
        container: 2,
    },
];

pub fn christmas_status(db: Option<&DbStore>, profile_id: Option<u64>) -> Value {
    let (candy, snowflake) = match (db, profile_id) {
        (Some(store), Some(pid)) => (
            store.count_item(pid, CANDY_ITEM_ID),
            store.count_item(pid, SNOWFLAKE_ITEM_ID),
        ),
        _ => (0, 0),
    };
    let catalog: Vec<Value> = XMAS_OFFERS
        .iter()
        .map(|o| {
            json!({
                "id": o.id,
                "category": o.category,
                "categoryLabel": o.category_label,
                "name": o.name,
                "description": o.desc,
                "candy": o.candy,
                "snowflake": o.snowflake,
                "qtyLabel": o.qty_label,
                "icon": o.icon,
                "iconItemId": o.item_id,
                "canAfford": candy >= o.candy && snowflake >= o.snowflake,
            })
        })
        .collect();
    json!({
        "success": true,
        "candy": candy,
        "snowflake": snowflake,
        "dropRate": "100% mỗi trận thắng (trừ So Tài)",
        "offers": catalog,
        "catalog": catalog,
        "pendingNotices": [],
    })
}

pub fn christmas_exchange(db: &DbStore, profile_id: u64, offer_id: &str) -> Value {
    let Some(offer) = XMAS_OFFERS.iter().find(|o| o.id == offer_id) else {
        return json!({ "success": false, "message": "Gói đổi quà Giáng Sinh không tồn tại." });
    };
    let candy = db.count_item(profile_id, CANDY_ITEM_ID);
    let snow = db.count_item(profile_id, SNOWFLAKE_ITEM_ID);
    if candy < offer.candy || snow < offer.snowflake {
        return json!({
            "success": false,
            "message": format!("Chưa đủ nguyên liệu (cần {} Kẹo + {} Bông Tuyết, hiện có {} + {}).", offer.candy, offer.snowflake, candy, snow),
        });
    }
    if offer.candy > 0 {
        if let Err(e) = db.consume_item(profile_id, CANDY_ITEM_ID, offer.candy) {
            return json!({ "success": false, "message": e });
        }
    }
    if offer.snowflake > 0 {
        if let Err(e) = db.consume_item(profile_id, SNOWFLAKE_ITEM_ID, offer.snowflake) {
            let _ = db.grant_item(profile_id, CANDY_ITEM_ID, 2, offer.candy);
            return json!({ "success": false, "message": e });
        }
    }
    let _ = db.grant_item(profile_id, offer.item_id, offer.container, offer.grant_qty);
    json!({
        "success": true,
        "offerId": offer.id,
        "candy": db.count_item(profile_id, CANDY_ITEM_ID),
        "snowflake": db.count_item(profile_id, SNOWFLAKE_ITEM_ID),
        "message": format!("Đổi thành công {} ({})! Vật phẩm đã được thêm vào Túi Đồ.", offer.name, offer.qty_label),
    })
}
