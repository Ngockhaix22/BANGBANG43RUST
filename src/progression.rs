//! Port of `d:\BANGBANG\server\progression_extras.py`: achievements, spray paints, Lv.6 tank
//! medals, special medals, daily/weekly quests and the mystic-ball wheel.
//!
//! Same storage keys as Python: `progression_extras:{pid}`, `quests_v2:{pid}`, the personal
//! `cosmetic_shop_profile` wallet and `inventory` bag.

use crate::py_storage;
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

pub const MAX_TANK_MEDAL_LEVEL: i64 = 6;
pub const BALL_ITEM_ID: u64 = 2600004;

/// (level, name, min_tank_level, silver_cost, hp, attack, armor, crit_pct, pen_pct)
const TANK_MEDAL_TIERS: [(i64, &str, i64, i64, i64, i64, i64, i64, i64); 6] = [
    (1, "Huân Chương Đồng (Lv.1)", 1, 10000, 20, 3, 2, 0, 0),
    (2, "Huân Chương Bạc (Lv.2)", 2, 25000, 45, 6, 4, 1, 0),
    (3, "Huân Chương Vàng (Lv.3)", 3, 50000, 80, 10, 7, 2, 1),
    (
        4,
        "Huân Chương Bạch Kim (Lv.4)",
        4,
        100000,
        130,
        15,
        11,
        4,
        2,
    ),
    (
        5,
        "Huân Chương Kim Cương (Lv.5)",
        5,
        180000,
        200,
        22,
        16,
        6,
        3,
    ),
    (
        6,
        "Huân Chương Tối Thượng (Lv.6)",
        6,
        300000,
        300,
        32,
        24,
        10,
        5,
    ),
];

fn tier(lv: i64) -> Option<&'static (i64, &'static str, i64, i64, i64, i64, i64, i64, i64)> {
    TANK_MEDAL_TIERS.iter().find(|t| t.0 == lv)
}

fn tier_stats(t: &(i64, &str, i64, i64, i64, i64, i64, i64, i64)) -> Value {
    json!({"hp": t.4, "attack": t.5, "armor": t.6, "crit_pct": t.7, "pen_pct": t.8})
}

const SPRAYS: [(i64, &str, &str, &str); 23] = [
    (
        1,
        "Sơn Chiến Thắng",
        "Biểu tượng chiến thắng rực rỡ trên chiến trường.",
        "./assets_fvn/items/spray02.webp",
    ),
    (
        2,
        "Sơn Ngôi Sao Vàng",
        "Dấu ấn ngôi sao chiến công.",
        "./assets_fvn/items/spray05_t.webp",
    ),
    (
        3,
        "Sơn Bão Tố",
        "Xịt sơn tia sét siêu tốc.",
        "./assets_fvn/items/spray07_t.webp",
    ),
    (
        4,
        "Sơn Rồng Lửa",
        "Hỏa long rực cháy trên mặt đất.",
        "./assets_fvn/items/spray34.webp",
    ),
    (
        5,
        "Sơn Siêu Anh Hùng",
        "Biểu tượng anh hùng BangBang.",
        "./assets_fvn/items/spray35.webp",
    ),
    (
        6,
        "Sơn Tia Chớp",
        "Khẳng định tốc độ vượt trội.",
        "./assets_fvn/items/spray36.webp",
    ),
    (
        7,
        "Sơn Vương Miện",
        "Dành cho bậc vương giả đấu trường.",
        "./assets_fvn/items/spray37.webp",
    ),
    (
        8,
        "Sơn Khiên Thép",
        "Phòng thủ bất khả xâm phạm.",
        "./assets_fvn/items/spray38.webp",
    ),
    (
        9,
        "Sơn Bông Tuyết",
        "Sơn mùa đông băng giá.",
        "./assets_fvn/items/spray39.webp",
    ),
    (
        10,
        "Sơn Pháo Hoa",
        "Bừng sáng chiến trường ngày hội.",
        "./assets_fvn/items/spray40.webp",
    ),
    (
        11,
        "Sơn Hổ Vàng",
        "Mãnh hổ xuất sơn uy dũng.",
        "./assets_fvn/items/spray41.webp",
    ),
    (
        12,
        "Sơn Lôi Thần",
        "Sức mạnh sấm sét giáng trần.",
        "./assets_fvn/items/spray42.webp",
    ),
    (
        13,
        "Sơn Bóng Đêm",
        "Sát thủ ẩn mình trong màn đêm.",
        "./assets_fvn/items/spray43.webp",
    ),
    (
        14,
        "Sơn Mặt Trời",
        "Ánh dương chói lọi.",
        "./assets_fvn/items/spray44.webp",
    ),
    (
        15,
        "Sơn Cánh Thiên Thần",
        "Đôi cánh vinh quang.",
        "./assets_fvn/items/spray45.webp",
    ),
    (
        16,
        "Sơn Ma Thuật",
        "Vòng tròn pháp trận huyền bí.",
        "./assets_fvn/items/spray46.webp",
    ),
    (
        17,
        "Sơn Chiến Thần",
        "Biểu tượng bất bại trên đấu trường.",
        "./assets_fvn/items/spray47.webp",
    ),
    (
        18,
        "Sơn Phượng Hoàng",
        "Tái sinh từ tro tàn rực lửa.",
        "./assets_fvn/items/spray48.webp",
    ),
    (
        19,
        "Sơn Đại Dương",
        "Làn sóng xanh cuốn phăng kẻ địch.",
        "./assets_fvn/items/spray49.webp",
    ),
    (
        20,
        "Sơn Huyền Thoại",
        "Dấu ấn dành cho cao thủ Thách Đấu.",
        "./assets_fvn/items/spray52.webp",
    ),
    (
        21,
        "Sơn Bất Bại",
        "Chuỗi thắng liên tiếp không thể cản.",
        "./assets_fvn/items/spray53.webp",
    ),
    (
        22,
        "Sơn Tinh Vân",
        "Ánh sáng ngân hà huyền ảo.",
        "./assets_fvn/items/spray54.webp",
    ),
    (
        23,
        "Bình Xịt Cổ Điển",
        "Bình sơn nguyên bản BangBang.",
        "./assets_fvn/items/spraycan.webp",
    ),
];

/// (id, honor_id, name, desc, icon, req_metric, req_val, hp, attack, armor)
const SPECIAL_MEDALS: [(&str, i64, &str, &str, &str, &str, i64, i64, i64, i64); 10] = [
    (
        "sp_starter",
        10004,
        "Huân Chương Tân Binh",
        "Khởi đầu hành trình chiến đấu BangBang.",
        "./assets_fvn/hn/PVP04.webp",
        "always",
        1,
        30,
        4,
        3,
    ),
    (
        "sp_warrior",
        10003,
        "Huân Chương Dũng Sĩ",
        "Hoàn thành ít nhất 5 trận đấu bất kỳ.",
        "./assets_fvn/hn/PVP03.webp",
        "total_matches",
        5,
        60,
        8,
        6,
    ),
    (
        "sp_hero",
        10002,
        "Huân Chương Anh Hùng",
        "Giành chiến thắng ít nhất 10 trận đấu.",
        "./assets_fvn/hn/PVP02.webp",
        "total_wins",
        10,
        100,
        14,
        10,
    ),
    (
        "sp_legend",
        10001,
        "Huân Chương Huyền Thoại",
        "Đạt 25 trận thắng Xếp Hạng hoặc tổng 30 trận thắng.",
        "./assets_fvn/hn/PVP01.webp",
        "total_wins",
        25,
        160,
        22,
        16,
    ),
    (
        "sp_collector",
        10108,
        "Huân Chương Nhà Sưu Tập",
        "Sở hữu từ 10 chiến xa trở lên trong Gara.",
        "./assets_fvn/hn/TANK05.webp",
        "tank_count",
        10,
        120,
        15,
        12,
    ),
    (
        "sp_lv6_master",
        10109,
        "Huân Chương Đệ Nhất Lv.6",
        "Nâng ít nhất 1 Tank lên cấp 6 hoặc Huân chương Lv.6.",
        "./assets_fvn/hn/TANK06.webp",
        "lv6_tanks",
        1,
        220,
        28,
        20,
    ),
    (
        "sp_mastery_top",
        10110,
        "Huân Chương Chiến Thần",
        "Đạt từ 100 điểm Thông Thạo Tank trong Xếp Hạng.",
        "./assets_fvn/hn/PVP01_s2.webp",
        "max_mastery",
        100,
        180,
        25,
        18,
    ),
    (
        "sp_pve_conq",
        10111,
        "Huân Chương Chinh Phục PvE",
        "Hoàn thành ít nhất 3 trận Phó Bản PvE.",
        "./assets_fvn/hn/SY01.webp",
        "pve_clears",
        3,
        90,
        12,
        9,
    ),
    (
        "sp_wheel_bubble",
        15011,
        "Huân Chương Bong Bóng Vòng Quay",
        "Sở hữu từ Vòng Quay Bóng Thần Bí.",
        "./assets_fvn/hn/SY02.webp",
        "wheel_bubble",
        1,
        150,
        18,
        14,
    ),
    (
        "sp_champion",
        1,
        "Huân Chương Quán Quân",
        "Đạt cấp nhân vật Lv.15 trở lên.",
        "./assets_fvn/hn/PVP02_s2.webp",
        "char_level",
        15,
        140,
        18,
        14,
    ),
];

fn special_json(s: &(&str, i64, &str, &str, &str, &str, i64, i64, i64, i64)) -> Map<String, Value> {
    json!({
        "id": s.0, "honor_id": s.1, "name": s.2, "desc": s.3, "icon": s.4, "req_metric": s.5, "req_val": s.6,
        "stats": {"hp": s.7, "attack": s.8, "armor": s.9},
    })
    .as_object()
    .cloned()
    .unwrap()
}

/// (id, name, desc, metric, target, reward_silver, reward_gift, icon)
const ACHIEVEMENTS: [(&str, &str, &str, &str, i64, i64, i64, &str); 12] = [
    (
        "ach_first_login",
        "Chào Mừng Chiến Binh",
        "Đăng nhập và bắt đầu sự nghiệp BangBang.",
        "always",
        1,
        10000,
        50,
        "./assets_fvn/hn/PVP04.webp",
    ),
    (
        "ach_tanks_3",
        "Đội Hình Cơ Bản",
        "Sở hữu 3 Tank trong Gara.",
        "tank_count",
        3,
        20000,
        100,
        "./assets_fvn/hn/TANK02.webp",
    ),
    (
        "ach_tanks_10",
        "Kho Vũ Khí Đồ Sộ",
        "Sở hữu 10 Tank trong Gara.",
        "tank_count",
        10,
        80000,
        300,
        "./assets_fvn/hn/TANK05.webp",
    ),
    (
        "ach_tanks_25",
        "Bậc Thầy Sưu Tập",
        "Sở hữu 25 Tank trong Gara.",
        "tank_count",
        25,
        200000,
        800,
        "./assets_fvn/hn/TANK06.webp",
    ),
    (
        "ach_tank_lv6",
        "Đột Phá Cấp 6",
        "Sở hữu ít nhất 1 Tank cấp 6.",
        "lv6_tanks",
        1,
        150000,
        500,
        "./assets_fvn/hn/TANK08.webp",
    ),
    (
        "ach_medal_lv6",
        "Huân Chương Tối Thượng",
        "Nâng cấp bất kỳ Huân Chương Tank nào lên Lv.6.",
        "lv6_medals",
        1,
        250000,
        1000,
        "./assets_fvn/hn/PVP01.webp",
    ),
    (
        "ach_match_1",
        "Trận Đấu Đầu Tiên",
        "Hoàn thành 1 trận đấu bất kỳ.",
        "total_matches",
        1,
        15000,
        80,
        "./assets_fvn/hn/PVP03.webp",
    ),
    (
        "ach_match_10",
        "Chiến Binh Kinh Nghiệm",
        "Hoàn thành 10 trận đấu bất kỳ.",
        "total_matches",
        10,
        60000,
        250,
        "./assets_fvn/hn/PVP02.webp",
    ),
    (
        "ach_win_5",
        "Khúc Khải Hoàn",
        "Giành chiến thắng 5 trận.",
        "total_wins",
        5,
        50000,
        200,
        "./assets_fvn/hn/PVP02_s2.webp",
    ),
    (
        "ach_ranked_5",
        "Chinh Phục Xếp Hạng",
        "Hoàn thành 5 trận Xếp Hạng.",
        "ranked_matches",
        5,
        100000,
        400,
        "./assets_fvn/hn/PVP01_s2.webp",
    ),
    (
        "ach_pve_3",
        "Thợ Săn Phó Bản",
        "Vượt 3 ải Phó Bản PvE.",
        "pve_clears",
        3,
        50000,
        200,
        "./assets_fvn/hn/SY01.webp",
    ),
    (
        "ach_wheel_1",
        "Vận May Gõ Cửa",
        "Quay Vòng Quay Bóng Thần Bí ít nhất 1 lần.",
        "wheel_spins",
        1,
        30000,
        150,
        "./assets_fvn/hn/SY02.webp",
    ),
];

/// (id, period, title, desc, metric, target, reward_silver, reward_gift, reward_items)
type Quest = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    i64,
    i64,
    i64,
    &'static [(u64, &'static str, i64)],
);
const QUESTS: [Quest; 10] = [
    (
        "dq_login",
        "daily",
        "Đăng Nhập Mỗi Ngày",
        "Đăng nhập vào trò chơi hôm nay.",
        "login",
        1,
        20000,
        100,
        &[],
    ),
    (
        "dq_ranked_1",
        "daily",
        "Chiến Đấu Xếp Hạng I",
        "Hoàn thành 1 trận Xếp Hạng trong ngày.",
        "ranked_matches",
        1,
        50000,
        200,
        &[(8000006, "Vé quét phó bản", 2)],
    ),
    (
        "dq_ranked_3",
        "daily",
        "Chiến Đấu Xếp Hạng II",
        "Hoàn thành 3 trận Xếp Hạng trong ngày.",
        "ranked_matches",
        3,
        120000,
        500,
        &[(2600004, "Bóng Thần Bí", 1)],
    ),
    (
        "dq_pve_1",
        "daily",
        "Chinh Phục Phó Bản",
        "Hoàn thành 1 trận Phó Bản PvE trong ngày.",
        "pve_clears",
        1,
        40000,
        150,
        &[(8000006, "Vé quét phó bản", 2)],
    ),
    (
        "dq_wins_2",
        "daily",
        "Chiến Thắng Rực Rỡ",
        "Thắng 2 trận bất kỳ trong ngày.",
        "wins",
        2,
        80000,
        300,
        &[],
    ),
    (
        "dq_kills_10",
        "daily",
        "Thiện Xạ Chiến Trường",
        "Tiêu diệt 10 Tank địch hoặc dùng 20 kỹ năng.",
        "kills_or_skills",
        10,
        60000,
        250,
        &[(2300001, "Thẻ x2 EXP (2 Giờ)", 1)],
    ),
    (
        "wq_ranked_10",
        "weekly",
        "Cao Thủ Xếp Hạng Tuần",
        "Hoàn thành 10 trận Xếp Hạng trong tuần.",
        "ranked_matches",
        10,
        300000,
        1500,
        &[(2600004, "Bóng Thần Bí", 3)],
    ),
    (
        "wq_pve_5",
        "weekly",
        "Càn Quét Phó Bản Tuần",
        "Hoàn thành 5 trận Phó Bản PvE trong tuần.",
        "pve_clears",
        5,
        200000,
        1000,
        &[(8000006, "Vé quét phó bản", 5)],
    ),
    (
        "wq_kills_50",
        "weekly",
        "Sát Thủ Hàng Tuần",
        "Tiêu diệt 50 mục tiêu hoặc thắng 8 trận tuần.",
        "kills_or_wins",
        50,
        250000,
        1200,
        &[(2300002, "Thẻ x2 EXP (1 Ngày)", 1)],
    ),
    (
        "wq_damage",
        "weekly",
        "Hỏa Lực Toàn Phần",
        "Gây 50.000 sát thương trong tuần.",
        "damage",
        50000,
        200000,
        1000,
        &[(2600004, "Bóng Thần Bí", 2)],
    ),
];

fn quest_json(q: &Quest) -> Map<String, Value> {
    let items: Vec<Value> =
        q.8.iter()
            .map(|(id, n, qty)| json!({"id": id, "name": n, "qty": qty}))
            .collect();
    json!({
        "id": q.0, "period": q.1, "title": q.2, "desc": q.3, "metric": q.4, "target": q.5,
        "reward_silver": q.6, "reward_gift": q.7, "reward_items": items,
    })
    .as_object()
    .cloned()
    .unwrap()
}

/// (idx, name, qty, kind, item_id, icon, weight, rare)
const WHEEL_POOL: [(i64, &str, i64, &str, u64, &str, i64, bool); 10] = [
    (
        0,
        "Bong Bóng Vòng Quay",
        1,
        "wheel_bubble",
        2600004,
        "./assets_fvn/items/shenmiqiu.webp",
        8,
        true,
    ),
    (
        1,
        "1.000 Xu Khóa",
        1000,
        "gift",
        0,
        "./assets_fvn/items/icon_liquan.webp",
        10,
        true,
    ),
    (
        2,
        "Vé Quét Phó Bản x5",
        5,
        "item",
        8000006,
        "./assets_fvn/items/saodangquan.webp",
        14,
        false,
    ),
    (
        3,
        "Thẻ x2 EXP (1 Ngày)",
        1,
        "item",
        2300002,
        "./assets_fvn/items/shuangbei02_t.webp",
        12,
        false,
    ),
    (
        4,
        "100.000 Bạc",
        100000,
        "silver",
        0,
        "./assets_fvn/items/chuxuguan.webp",
        14,
        false,
    ),
    (
        5,
        "Thạch Anh Mặt Trời x3",
        3,
        "item",
        3000148,
        "./assets_fvn/items/icon_skillitem_01.webp",
        10,
        false,
    ),
    (
        6,
        "Mảnh Sắt x50",
        50,
        "item",
        3000001,
        "./assets_fvn/items/icon_upitem_a_01.webp",
        12,
        false,
    ),
    (
        7,
        "Hồng Bảo x30",
        30,
        "item",
        3000011,
        "./assets_fvn/items/icon_upitem_f_02.webp",
        10,
        false,
    ),
    (
        8,
        "Bóng Thần Bí x2",
        2,
        "item",
        2600004,
        "./assets_fvn/items/shenmiqiu.webp",
        6,
        true,
    ),
    (
        9,
        "300 Xu Khóa",
        300,
        "gift",
        0,
        "./assets_fvn/items/icon_liquan.webp",
        14,
        false,
    ),
];

fn wheel_json(w: &(i64, &str, i64, &str, u64, &str, i64, bool)) -> Value {
    json!({"idx": w.0, "name": w.1, "qty": w.2, "kind": w.3, "item_id": w.4, "icon": w.5, "weight": w.6, "rare": w.7})
}

// ------------------------------------------------------------------ time keys (UTC+7)

fn vn_date() -> (i32, u32, u32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + 7 * 3600;
    civil_from_days(secs.div_euclid(86400))
}

fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((y + i64::from(m <= 2)) as i32, m, d)
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn day_key() -> String {
    let (y, m, d) = vn_date();
    format!("{:04}-{:02}-{:02}", y, m, d)
}

/// ISO-8601 week key `YYYY-Www` like Python `isocalendar()`.
pub fn week_key() -> String {
    let (y, m, d) = vn_date();
    iso_week_key(y, m, d)
}

fn iso_week_key(y: i32, m: u32, d: u32) -> String {
    let days = days_from_civil(y, m, d);
    let wd = (days + 3).rem_euclid(7) + 1; // 1970-01-01 is Thursday (4) → Monday=1
    let thursday = days - (wd - 1) + 3;
    let (ty, _, _) = civil_from_days(thursday);
    let jan1 = days_from_civil(ty, 1, 1);
    let week = (thursday - jan1) / 7 + 1;
    format!("{}-W{:02}", ty, week)
}

// ------------------------------------------------------------------ settings helpers

fn get_obj(conn: &Connection, key: &str) -> Map<String, Value> {
    conn.query_row(
        "SELECT value FROM settings WHERE name=?1",
        params![key],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    .and_then(|v| v.as_object().cloned())
    .unwrap_or_default()
}

fn set_obj(conn: &Connection, key: &str, v: &Map<String, Value>) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![key, Value::Object(v.clone()).to_string()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn load_extras(conn: &Connection, pid: u64) -> Map<String, Value> {
    let mut r = get_obj(conn, &format!("progression_extras:{}", pid));
    for (k, v) in [
        ("claimed_achievements", json!([])),
        ("equipped_spray", json!(1)),
        ("tank_medals", json!({})),
        ("equipped_medal", json!("sp_starter")),
        ("wheel_bubble_owned", json!(false)),
        ("wheel_bubble_equipped", json!(false)),
        ("wheel_spins", json!(0)),
        ("wheel_free_day", json!("")),
        ("wheel_points", json!(0)),
    ] {
        r.entry(k).or_insert(v);
    }
    r
}

fn save_extras(conn: &Connection, pid: u64, r: &Map<String, Value>) -> Result<(), String> {
    set_obj(conn, &format!("progression_extras:{}", pid), r)
}

fn load_quest_state(conn: &Connection, pid: u64) -> Map<String, Value> {
    let (dk, wk) = (day_key(), week_key());
    let mut r = get_obj(conn, &format!("quests_v2:{}", pid));
    if r.get("day_key").and_then(|v| v.as_str()) != Some(dk.as_str()) {
        r.insert("day_key".into(), json!(dk));
        r.insert("daily".into(), json!({"login": 1, "ranked_matches": 0, "pve_clears": 0, "wins": 0, "kills": 0, "skills": 0, "damage": 0}));
        r.insert("daily_claimed".into(), json!([]));
    }
    if r.get("week_key").and_then(|v| v.as_str()) != Some(wk.as_str()) {
        r.insert("week_key".into(), json!(wk));
        r.insert("weekly".into(), json!({"ranked_matches": 0, "pve_clears": 0, "wins": 0, "kills": 0, "skills": 0, "damage": 0}));
        r.insert("weekly_claimed".into(), json!([]));
    }
    let login = r["daily"]
        .get("login")
        .and_then(|v| v.as_i64())
        .unwrap_or(1)
        .max(1);
    r.get_mut("daily")
        .and_then(|v| v.as_object_mut())
        .map(|o| o.insert("login".into(), json!(login)));
    r
}

fn save_quest_state(conn: &Connection, pid: u64, r: &Map<String, Value>) -> Result<(), String> {
    set_obj(conn, &format!("quests_v2:{}", pid), r)
}

fn wallet(conn: &Connection, pid: u64) -> [i64; 6] {
    py_storage::read_wallet(conn, pid).unwrap_or([0; 6])
}

fn credit(
    conn: &Connection,
    pid: u64,
    cash: i64,
    silver: i64,
    gift: i64,
) -> Result<[i64; 6], String> {
    let mut cur = wallet(conn, pid);
    if cash == 0 && silver == 0 && gift == 0 {
        return Ok(cur);
    }
    cur[0] = (cur[0] + cash).max(0);
    cur[1] = (cur[1] + silver).max(0);
    cur[2] = (cur[2] + gift).max(0);
    py_storage::write_wallet(conn, pid, cur)?;
    Ok(cur)
}

/// `_effective_vip_level`.
pub fn effective_vip_level(conn: &Connection, pid: u64) -> i64 {
    let state: Value = conn
        .query_row(
            "SELECT state FROM worlds WHERE profile_id=?1",
            params![pid as i64],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    let (t, p) = crate::login_frames::vip_record(conn, pid, &state);
    let lv = level_for_points(i64::from(p), i64::from(t));
    if lv > 0 {
        return lv;
    }
    let i = |k: &str| state.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
    level_for_points(i("char_vippoint"), i("char_vip_time"))
}

pub fn level_for_points(pts: i64, vip_time: i64) -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if vip_time <= now {
        return 0;
    }
    [(1, 10), (2, 100), (3, 300), (4, 700), (5, 1500), (6, 3000)]
        .iter()
        .filter(|(_, need)| pts >= *need)
        .map(|(t, _)| *t)
        .max()
        .unwrap_or(0)
}

/// `_grant_item` (progression flavour: `nContType` default 2, `iStackMax` default 999).
pub fn grant_item(conn: &Connection, pid: u64, item_id: u64, qty: i64) -> Result<(), String> {
    if qty <= 0 || item_id == 0 {
        return Ok(());
    }
    let mut inv = py_storage::read_inventory(conn, pid).unwrap_or_default();
    let (cont, stack): (String, i64) =
        if crate::player_loadout::CUSTOM_HALOS.contains(&(item_id as u32)) {
            ("9".into(), 1)
        } else if item_id == crate::chill_event::CHILL_TICKET_ITEM_ID {
            ("2".into(), 9999)
        } else {
            conn.query_row(
                "SELECT nContType, iStackMax FROM client_ItemTemplate_table WHERE nItemId=?1",
                params![item_id.to_string()],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                    ))
                },
            )
            .optional()
            .ok()
            .flatten()
            .map(|(c, s)| {
                (
                    c.and_then(|c| c.parse::<i64>().ok())
                        .filter(|c| *c != 0)
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "2".into()),
                    s.and_then(|s| s.parse::<i64>().ok())
                        .filter(|s| *s != 0)
                        .map(|s| s.max(1))
                        .unwrap_or(999),
                )
            })
            .unwrap_or_else(|| ("2".into(), 999))
        };
    let bag = inv.entry(cont).or_insert_with(|| json!([]));
    if !bag.is_array() {
        *bag = json!([]);
    }
    let arr = bag.as_array_mut().expect("array");
    let mut left = qty;
    for it in arr.iter_mut() {
        let c = it.get("count").and_then(|v| v.as_i64()).unwrap_or(0);
        if it.get("template_id").and_then(|v| v.as_u64()) == Some(item_id) && c < stack {
            let add = left.min(stack - c);
            it["count"] = json!(c + add);
            left -= add;
            if left <= 0 {
                break;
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
            .map(|i| i.get("slot_no").and_then(|s| s.as_i64()).unwrap_or(-1))
            .collect();
        let slot = (0..135)
            .find(|s| !occupied.contains(s))
            .unwrap_or(arr.len() as i64);
        let take = left.min(stack);
        arr.push(json!({
            "template_id": item_id, "life_time": 0, "ext_flag": 1, "count": take, "level": 0, "up_level": 0,
            "exp": 0, "rank": 0, "up_cost": 0, "rank_cost": 0, "create_time": now, "slot_no": slot,
            "uuid": format!("prog-{:032x}", rand::random::<u128>()),
        }));
        left -= take;
    }
    py_storage::write_inventory(conn, pid, &inv)
}

pub fn count_item(conn: &Connection, pid: u64, item_id: u64) -> i64 {
    py_storage::read_inventory(conn, pid)
        .map(|inv| {
            py_storage::aggregate(&inv)
                .iter()
                .filter(|e| e.0 == item_id)
                .map(|e| e.2)
                .sum()
        })
        .unwrap_or(0)
}

pub fn consume_item(conn: &Connection, pid: u64, item_id: u64, qty: i64) -> Result<bool, String> {
    if qty <= 0 {
        return Ok(true);
    }
    let mut inv = py_storage::read_inventory(conn, pid).unwrap_or_default();
    if py_storage::remove_item(&mut inv, item_id, None, qty).is_err() {
        return Ok(false);
    }
    py_storage::write_inventory(conn, pid, &inv)?;
    Ok(true)
}

fn garage_rows(conn: &Connection, pid: u64) -> Vec<Value> {
    let Ok(mut stmt) = conn.prepare("SELECT data FROM garage WHERE profile_id=?1 ORDER BY ordinal")
    else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(params![pid as i64], |r| r.get::<_, String>(0)) else {
        return Vec::new();
    };
    rows.flatten()
        .filter_map(|s| serde_json::from_str(&s).ok())
        .collect()
}

fn metrics(conn: &Connection, pid: u64, extras: &Map<String, Value>) -> Map<String, Value> {
    let tanks = garage_rows(conn, pid);
    let lv = |t: &Value| t.get("level").and_then(|v| v.as_i64()).unwrap_or(1);
    let lv6_tanks = tanks.iter().filter(|t| lv(t) >= 6).count() as i64;
    let lv6_medals = extras
        .get("tank_medals")
        .and_then(|v| v.as_object())
        .map(|m| m.values().filter(|v| v.as_i64().unwrap_or(0) >= 6).count() as i64)
        .unwrap_or(0);
    let (mut total, mut wins, mut losses, mut ranked, mut pve) = (0i64, 0i64, 0i64, 0i64, 0i64);
    let (mut total_kills, mut max_kills_in_match, mut mvp_count) = (0i64, 0i64, 0i64);
    let (mut cur_streak, mut best_streak) = (0i64, 0i64);
    if let Ok(mut stmt) = conn.prepare(
        "SELECT ranked, summary FROM match_history WHERE profile_id=?1 ORDER BY ended_ms ASC",
    ) {
        if let Ok(rows) = stmt.query_map(params![pid as i64], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
        }) {
            for (is_ranked, raw) in rows.flatten() {
                total += 1;
                if is_ranked != 0 {
                    ranked += 1;
                }
                let s: Value = raw
                    .and_then(|r| serde_json::from_str(&r).ok())
                    .unwrap_or(Value::Null);
                let outcome = s.get("outcome").and_then(|v| v.as_str()).unwrap_or("");
                let win = outcome == "win";
                if win {
                    wins += 1;
                    cur_streak += 1;
                    best_streak = best_streak.max(cur_streak);
                } else {
                    if outcome == "loss" {
                        losses += 1;
                    }
                    cur_streak = 0;
                }
                let is_pve = s.get("mode").and_then(|v| v.as_str()) == Some("pve")
                    || s.get("map_id").and_then(|v| v.as_i64()).unwrap_or(0) >= 200;
                if win && is_pve {
                    pve += 1;
                }
                if let Some(roster) = s.get("roster").and_then(|v| v.as_array()) {
                    let mut my_kills = 0i64;
                    let mut my_camp = 1i64;
                    let mut found_me = false;
                    for entry in roster {
                        if entry.get("account_id").and_then(|v| v.as_u64()) == Some(pid) {
                            my_kills = entry.get("kills").and_then(|v| v.as_i64()).unwrap_or(0);
                            my_camp = entry.get("camp").and_then(|v| v.as_i64()).unwrap_or(1);
                            found_me = true;
                            break;
                        }
                    }
                    if found_me {
                        total_kills += my_kills;
                        max_kills_in_match = max_kills_in_match.max(my_kills);
                        if win && my_kills > 0 {
                            let max_team_kills = roster
                                .iter()
                                .filter(|e| e.get("camp").and_then(|v| v.as_i64()) == Some(my_camp))
                                .map(|e| e.get("kills").and_then(|v| v.as_i64()).unwrap_or(0))
                                .max()
                                .unwrap_or(0);
                            if my_kills >= max_team_kills {
                                mvp_count += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    let pdata = get_obj(conn, &py_storage::setting_key(pid, "pve_progress"));
    let n = pdata
        .get("cleared")
        .filter(|v| {
            v.as_array().map_or(false, |a| !a.is_empty())
                || v.as_object().map_or(false, |o| !o.is_empty())
        })
        .or_else(|| pdata.get("stages"))
        .map(|v| {
            v.as_array()
                .map(|a| a.len())
                .or_else(|| v.as_object().map(|o| o.len()))
                .unwrap_or(0)
        })
        .unwrap_or(0) as i64;
    pve = pve.max(n);
    let max_mastery: i64 = conn
        .query_row(
            "SELECT MAX(mastery_points) FROM tank_mastery WHERE user_id=?1",
            params![pid as i64],
            |r| r.get::<_, Option<i64>>(0),
        )
        .ok()
        .flatten()
        .unwrap_or(0);
    let world_state: Value = conn
        .query_row(
            "SELECT state FROM worlds WHERE profile_id=?1",
            params![pid as i64],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null);
    let char_level: i64 = world_state
        .get("level")
        .and_then(|l| l.as_i64())
        .unwrap_or(1);
    let (_, vip_pts) = crate::login_frames::vip_record(conn, pid, &world_state);
    let vip_points = i64::from(vip_pts).max(
        world_state
            .get("char_vippoint")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
    );
    let friends_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM player_friends pf JOIN characters c ON LOWER(pf.owner_user)=LOWER(c.username) WHERE c.profile_id=?1",
            params![pid as i64],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0);
    json!({
        "always": 1, "tank_count": tanks.len(), "lv6_tanks": lv6_tanks.max(lv6_medals), "lv6_medals": lv6_medals,
        "total_matches": total, "total_wins": wins, "total_losses": losses, "ranked_matches": ranked, "pve_clears": pve,
        "total_kills": total_kills, "max_kills_in_match": max_kills_in_match, "best_win_streak": best_streak,
        "mvp_count": mvp_count, "friends_count": friends_count, "vip_points": vip_points,
        "max_mastery": max_mastery, "char_level": char_level,
        "wheel_spins": extras.get("wheel_spins").and_then(|v| v.as_i64()).unwrap_or(0),
        "wheel_bubble": i64::from(extras.get("wheel_bubble_owned").and_then(|v| v.as_bool()).unwrap_or(false)),
    })
    .as_object()
    .cloned()
    .unwrap()
}

fn localized_native_achievement(
    ach_id: i64,
    check_type: i64,
    check_id: i64,
    target: i64,
    fallback_name: &str,
    fallback_desc: &str,
) -> (String, String) {
    let static_vn: Option<(&str, &str)> = match ach_id {
        1001 => Some(("Lính Mới", "Đấu 1 trận")),
        1002 => Some(("Sơ nhập chiến trường", "Đấu 10 trận")),
        1003 => Some(("Kinh Nghiệm Sa Trường", "Đấu 100 trận")),
        1004 => Some(("Lần Đầu Thắng Lợi", "Thắng 1 trận")),
        1005 => Some(("Tiểu Thành Công", "Thắng 10 trận")),
        1006 => Some(("Bách Chiến Bách Thắng", "Thắng 100 trận")),
        1007 => Some(("Liên Chiến Liên Thắng", "Đạt chuỗi thắng 20 trận liên tiếp")),
        1008 => Some(("Thiên Hạ Vô Địch", "Đạt chuỗi thắng 50 trận liên tiếp")),
        1010 => Some(("Không Thiếu Tiền", "Tích lũy 10 điểm VIP")),
        1011 => Some(("Cơm No Áo Ấm", "Tích lũy 1.000 điểm VIP")),
        1019 => Some(("Khá Giả", "Tích lũy 5.000 điểm VIP")),
        1012 => Some(("Gia Tài Bạc Tỷ", "Tích lũy 10.000 điểm VIP")),
        1020 => Some(("Vung Tiền Như Nước", "Tích lũy 50.000 điểm VIP")),
        1013 => Some(("Phú Khả Địch Quốc", "Tích lũy 100.000 điểm VIP")),
        1021 => Some(("Phú Giáp Thiên Hạ", "Tích lũy 200.000 điểm VIP")),
        1022 => Some(("Thần Tài Giáng Thế", "Tích lũy 500.000 điểm VIP")),
        1014 => Some(("Nhà Sưu Tập Tank", "Sở hữu ít nhất 12 tank.")),
        1015 => Some(("Thua Keo Này Bày Keo Khác", "Thua đủ 100 trận chiến đấu")),
        1016 => Some(("Bá Khí Lộ Rõ", "Đạt danh hiệu MVP trận đấu 1 lần")),
        1017 => Some(("Thắng Làm Vua", "Đạt danh hiệu MVP trận đấu 10 lần")),
        1018 => Some(("Vua Của Các Vị Vua", "Đạt danh hiệu MVP trận đấu 100 lần")),
        1029 => Some(("Bảo Tàng Tank", "Sở hữu ít nhất 18 tank.")),
        1100 => Some(("Không Thể Dừng Lại", "Sử dụng Bóng Thần Bí đạt 10.000 lần")),
        1500 => Some(("Chinh Phục Vực Thẳm", "Vượt Phó Bản Tinh Tế độ khó Khó")),
        1501 => Some((
            "Khai Phá Vực Thẳm",
            "Người đầu tiên vượt Phó Bản Tinh Tế độ khó Khó",
        )),
        1502 => Some((
            "Cơn Thịnh Nộ Chư Thần",
            "Vượt Phó Bản Chúng Thần độ khó Khó",
        )),
        1503 => Some((
            "Vua Của Các Vị Thần",
            "Người đầu tiên vượt Phó Bản Chúng Thần độ khó Khó",
        )),
        2001 => Some(("Chiến Công Đầu", "Giành mạng hạ gục đầu tiên trong trận")),
        2002 => Some((
            "Double Kill",
            "Hạ gục 2 tank liên tiếp trong thời gian ngắn",
        )),
        2003 => Some((
            "Triple Kill",
            "Hạ gục 3 tank liên tiếp trong thời gian ngắn",
        )),
        2004 => Some(("Đại Sát Tứ Phương", "Hạ gục liên tiếp 3 tank trong trận")),
        2005 => Some(("Chủ Tể Chiến Trường", "Hạ gục liên tiếp 4 tank trong trận")),
        2006 => Some(("Sát Nhân Cuồng Nộ", "Hạ gục liên tiếp 5 tank trong trận")),
        2007 => Some(("Vô Nhân Năng Địch", "Hạ gục liên tiếp 6 tank trong trận")),
        2008 => Some(("Tàn Sát Khủng Khiếp", "Hạ gục liên tiếp 7 tank trong trận")),
        2009 => Some(("Sát Lục Yêu Quái", "Hạ gục liên tiếp 8 tank trong trận")),
        2010 => Some(("Sát Lục Thần Thánh", "Hạ gục liên tiếp 9 tank trong trận")),
        2011 => Some((
            "Siêu Việt Thần Thánh",
            "Hạ gục liên tiếp 10 tank trong trận",
        )),
        2012 => Some((
            "Chuyên Gia Phá Dỡ",
            "Phá hủy 5 trụ hoặc hộp tiếp tế trong 1 trận",
        )),
        2013 => Some(("Kẻ Hủy Diệt Tank", "Hạ gục 20 tank trong 1 trận đấu")),
        2016 => Some((
            "Tường Đồng Vách Sắt",
            "Nhặt khiên bảo vệ 5 lần trong 1 trận",
        )),
        2017 => Some(("Sao Đỏ Rực Rỡ", "Nhặt sao tăng sức mạnh 5 lần trong 1 trận")),
        2018 => Some(("Đứa Con Của Gió", "Nhặt tăng tốc 5 lần trong 1 trận")),
        2019 => Some(("Sát Thủ Vô Hình", "Nhặt tàng hình 5 lần trong 1 trận")),
        2020 => Some(("Khống Chế Kẻ Địch", "Khống chế kẻ địch 1 lần trong 1 trận")),
        2021 => Some((
            "Chuyên Gia Khống Chế",
            "Khống chế kẻ địch 5 lần trong 1 trận",
        )),
        2022 => Some(("Có Thù Tất Báo", "Trả thù thành công 1 lần trong 1 trận")),
        2023 => Some(("Linh Hồn Báo Thù", "Trả thù thành công 5 lần trong 1 trận")),
        3001 => Some(("Kết Giao Đầu Tiên", "Có ít nhất 1 bạn bè")),
        3002 => Some(("Đội Bóng Chiến Hữu", "Có ít nhất 10 bạn bè")),
        3003 => Some(("Bạn Bè Khắp Chốn", "Có ít nhất 100 bạn bè")),
        4001 => Some(("Siêu Vòng Quay", "Sử dụng Bóng Thần Bí đạt 1.000 lần")),
        4002 => Some(("Vòng Quay Vui Vẻ", "Sử dụng Bóng Thần Bí đạt 100 lần")),
        _ => None,
    };
    if let Some((n, d)) = static_vn {
        return (n.to_string(), d.to_string());
    }
    if check_type == 36 && check_id > 0 {
        let tname = tank_name(check_id as u64);
        return (
            format!("Bậc Thầy {} Lv.{}", tname, target),
            format!("Sở hữu Tank {} đạt cấp {}.", tname, target),
        );
    }
    (fallback_name.to_string(), fallback_desc.to_string())
}

fn native_achievement_progress(
    check_type: i64,
    check_id: i64,
    mt: &Map<String, Value>,
    tank_levels: &std::collections::HashMap<u64, i64>,
) -> i64 {
    match check_type {
        5 => m(mt, "total_matches"),
        1 => m(mt, "total_wins"),
        6 => m(mt, "total_losses"),
        92 => m(mt, "best_win_streak"),
        17 => m(mt, "vip_points"),
        19 => m(mt, "tank_count"),
        72 => m(mt, "mvp_count"),
        105 => m(mt, "wheel_spins"),
        46 => m(mt, "pve_clears"),
        10 => i64::from(m(mt, "total_kills") > 0),
        2 => i64::from(m(mt, "max_kills_in_match") >= check_id.max(1)),
        7 | 3 => m(mt, "max_kills_in_match"),
        18 => m(mt, "friends_count"),
        36 => tank_levels
            .get(&(check_id.max(0) as u64))
            .copied()
            .unwrap_or(0),
        _ => 0,
    }
}

fn load_native_achievements(
    conn: &Connection,
    mt: &Map<String, Value>,
    claimed: &[String],
    tanks: &[Value],
) -> (Vec<Value>, i64, i64, i64) {
    let mut tank_levels: std::collections::HashMap<u64, i64> = std::collections::HashMap::new();
    for t in tanks {
        let tid = t.get("tank_id").and_then(|v| v.as_u64()).unwrap_or(0);
        let lv = t.get("level").and_then(|v| v.as_i64()).unwrap_or(1);
        if tid > 0 {
            let e = tank_levels.entry(tid).or_insert(0);
            if lv > *e {
                *e = lv;
            }
        }
    }
    let mut out = Vec::new();
    let mut total_score = 0i64;
    let mut done_count = 0i64;
    if let Ok(mut stmt) = conn.prepare(
        "SELECT nAchievementId, nCheckType, nCheckId, nCheckCount, nScore, nHonorId, szIcoin, szName, szCheckDesc FROM client_AchievementTemplate_table ORDER BY _ordinal ASC",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
            ))
        }) {
            for (aid_s, ct_s, cid_s, cnt_s, sc_s, hid_s, ico_s, nm_s, ds_s) in rows.flatten() {
                let aid = aid_s.as_deref().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                if aid <= 0 {
                    continue;
                }
                let check_type = ct_s.as_deref().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                let check_id = cid_s.as_deref().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                let target = cnt_s.as_deref().and_then(|s| s.parse::<i64>().ok()).unwrap_or(1).max(1);
                let score = sc_s.as_deref().and_then(|s| s.parse::<i64>().ok()).unwrap_or(10).max(1);
                let honor_id = hid_s.as_deref().and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                let icon_file = ico_s.unwrap_or_else(|| "icon_record001.png".into());
                let icon_url = format!("/rez/zh_CN/icon/achievement/{}", icon_file.trim());
                let (name, desc) = localized_native_achievement(
                    aid,
                    check_type,
                    check_id,
                    target,
                    nm_s.as_deref().unwrap_or("Thành tích"),
                    ds_s.as_deref().unwrap_or(""),
                );
                let cur = native_achievement_progress(check_type, check_id, mt, &tank_levels);
                let done = cur >= target;
                if done {
                    done_count += 1;
                    total_score += score;
                }
                let id_str = format!("ach_{}", aid);
                let reward_silver = score * 200;
                let reward_gift = score;
                out.push(json!({
                    "id": id_str,
                    "template_id": aid,
                    "name": name,
                    "desc": desc,
                    "score": score,
                    "honor_id": honor_id,
                    "target": target,
                    "progress": cur.min(target),
                    "done": done,
                    "claimed": claimed.iter().any(|c| c == &id_str),
                    "reward_silver": reward_silver,
                    "reward_gift": reward_gift,
                    "icon": icon_url,
                }));
            }
        }
    }
    if out.is_empty() {
        for a in ACHIEVEMENTS.iter() {
            let cur = m(mt, a.3);
            let done = cur >= a.4;
            let score = 20i64;
            if done {
                done_count += 1;
                total_score += score;
            }
            out.push(json!({
                "id": a.0, "name": a.1, "desc": a.2, "metric": a.3, "score": score, "honor_id": 0,
                "target": a.4, "reward_silver": a.5, "reward_gift": a.6, "icon": a.7,
                "progress": cur.min(a.4), "done": done, "claimed": claimed.iter().any(|c| c == a.0),
            }));
        }
    }
    let total_count = out.len() as i64;
    (out, total_score, done_count, total_count)
}

fn m(metrics: &Map<String, Value>, k: &str) -> i64 {
    metrics.get(k).and_then(|v| v.as_i64()).unwrap_or(0)
}

fn tank_name(tid: u64) -> String {
    crate::db::DbStore::tank_display_name(tid as u32)
}

/// `public_honors` → (honors, active honor id).
pub fn public_honors(conn: &Connection, pid: u64) -> (Vec<Value>, i64) {
    let ex = load_extras(conn, pid);
    let mt = metrics(conn, pid, &ex);
    let eq = ex
        .get("equipped_medal")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mut honors = Vec::new();
    for sp in SPECIAL_MEDALS.iter() {
        if m(&mt, sp.5) >= sp.6 {
            honors.push(
                json!({"id": sp.0, "honor_id": sp.1, "name": sp.2, "desc": sp.3, "icon": sp.4,
                "stats": {"hp": sp.7, "attack": sp.8, "armor": sp.9}, "equipped": eq == sp.0}),
            );
        }
    }
    if let Some(medals) = ex.get("tank_medals").and_then(|v| v.as_object()) {
        for (tid_s, lv) in medals {
            let lv = lv.as_i64().unwrap_or(0);
            let Ok(tid) = tid_s.parse::<u64>() else {
                continue;
            };
            if lv <= 0 {
                continue;
            }
            let t = tier(lv.min(MAX_TANK_MEDAL_LEVEL)).unwrap_or(&TANK_MEDAL_TIERS[0]);
            let mid = format!("tank_{}", tid);
            let tname = tank_name(tid);
            honors.push(json!({
                "id": mid, "honor_id": 20000 + (tid % 10000), "name": format!("Huân Chương {} Lv.{}", tname, lv),
                "desc": format!("{} của chiến xa {}.", t.1, tname),
                "icon": if lv >= 6 { "./assets_fvn/hn/TANK06.webp" } else { "./assets_fvn/hn/TANK05.webp" },
                "stats": tier_stats(t), "level": lv, "tank_id": tid, "equipped": eq == mid,
            }));
        }
    }
    let active = honors
        .iter()
        .find(|h| h["equipped"].as_bool() == Some(true))
        .or_else(|| honors.first())
        .and_then(|h| h["honor_id"].as_i64())
        .unwrap_or(0);
    (honors, active)
}

pub fn progression_snapshot(conn: &Connection, pid: u64) -> Value {
    let ex = load_extras(conn, pid);
    let mt = metrics(conn, pid, &ex);
    let silver = wallet(conn, pid)[1];
    let claimed: Vec<String> = ex["claimed_achievements"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let eq_spray = ex
        .get("equipped_spray")
        .and_then(|v| v.as_i64())
        .filter(|v| *v != 0)
        .unwrap_or(1);
    let eq_medal = ex
        .get("equipped_medal")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("sp_starter")
        .to_string();
    let tanks = garage_rows(conn, pid);
    let (achievements, ach_score, ach_done, ach_total) =
        load_native_achievements(conn, &mt, &claimed, &tanks);
    let sprays: Vec<Value> = SPRAYS
        .iter()
        .map(|s| json!({"id": s.0, "name": s.1, "desc": s.2, "icon": s.3, "unlocked": true, "equipped": eq_spray == s.0}))
        .collect();
    let special: Vec<Value> = SPECIAL_MEDALS
        .iter()
        .map(|s| {
            let cur = m(&mt, s.5);
            let mut o = special_json(s);
            o.insert("progress".into(), json!(cur.min(s.6)));
            o.insert("unlocked".into(), json!(cur >= s.6));
            o.insert("equipped".into(), json!(eq_medal == s.0));
            Value::Object(o)
        })
        .collect();
    json!({
        "success": true, "silver": silver, "equipped_spray": eq_spray, "equipped_medal": eq_medal,
        "wheel_bubble_owned": ex.get("wheel_bubble_owned").and_then(|v| v.as_bool()).unwrap_or(false),
        "wheel_bubble_equipped": ex.get("wheel_bubble_equipped").and_then(|v| v.as_bool()).unwrap_or(false),
        "achievements": achievements, "achievement_score": ach_score,
        "achievement_done_count": ach_done, "achievement_total_count": ach_total,
        "sprays": sprays, "tank_medals": [], "special_medals": special,
        "max_tank_medal_level": MAX_TANK_MEDAL_LEVEL,
    })
}

fn fmt_thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{}", out)
    } else {
        out
    }
}

fn fail(msg: impl Into<String>) -> Value {
    json!({"success": false, "message": msg.into()})
}

pub fn claim_achievement(conn: &Connection, pid: u64, ach_id: &str) -> Result<Value, String> {
    let mut ex = load_extras(conn, pid);
    if ex["claimed_achievements"]
        .as_array()
        .map_or(false, |c| c.iter().any(|v| v.as_str() == Some(ach_id)))
    {
        return Ok(fail("Bạn đã nhận thưởng thành tích này rồi."));
    }
    let mt = metrics(conn, pid, &ex);
    let claimed: Vec<String> = ex["claimed_achievements"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let tanks = garage_rows(conn, pid);
    let (native_list, _, _, _) = load_native_achievements(conn, &mt, &claimed, &tanks);
    let (name, reward_silver, reward_gift, done) = if let Some(entry) = native_list
        .iter()
        .find(|row| row.get("id").and_then(|v| v.as_str()) == Some(ach_id))
    {
        (
            entry
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Thành tích")
                .to_string(),
            entry
                .get("reward_silver")
                .and_then(|v| v.as_i64())
                .unwrap_or(0),
            entry
                .get("reward_gift")
                .and_then(|v| v.as_i64())
                .unwrap_or(0),
            entry.get("done").and_then(|v| v.as_bool()).unwrap_or(false),
        )
    } else if let Some(a) = ACHIEVEMENTS.iter().find(|a| a.0 == ach_id) {
        (a.1.to_string(), a.5, a.6, m(&mt, a.3) >= a.4)
    } else {
        return Ok(fail("Thành tích không tồn tại."));
    };
    if !done {
        return Ok(fail("Chưa đạt điều kiện hoàn thành thành tích."));
    }
    ex.get_mut("claimed_achievements")
        .and_then(|v| v.as_array_mut())
        .expect("arr")
        .push(json!(ach_id));
    credit(conn, pid, 0, reward_silver, reward_gift)?;
    save_extras(conn, pid, &ex)?;
    Ok(json!({
        "success": true,
        "message": format!("Đã nhận thưởng {}: +{} Bạc, +{} Xu Khóa!", name, fmt_thousands(reward_silver), reward_gift),
        "progression": progression_snapshot(conn, pid),
    }))
}

pub fn equip_spray(conn: &Connection, pid: u64, spray_id: i64) -> Result<Value, String> {
    let Some(sp) = SPRAYS.iter().find(|s| s.0 == spray_id) else {
        return Ok(fail("Mẫu xịt sơn không hợp lệ."));
    };
    let mut ex = load_extras(conn, pid);
    ex.insert("equipped_spray".into(), json!(sp.0));
    save_extras(conn, pid, &ex)?;
    if let Some(raw) = conn
        .query_row(
            "SELECT state FROM worlds WHERE profile_id=?1",
            params![pid as i64],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    {
        if let Ok(Value::Object(mut ws)) = serde_json::from_str::<Value>(&raw) {
            ws.insert("spray_id".into(), json!(sp.0));
            conn.execute(
                "UPDATE worlds SET state=?1 WHERE profile_id=?2",
                params![Value::Object(ws).to_string(), pid as i64],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(
        json!({"success": true, "message": format!("Đã trang bị {}!", sp.1), "equipped_spray": sp.0,
        "progression": progression_snapshot(conn, pid)}),
    )
}

pub fn upgrade_tank_medal(conn: &Connection, pid: u64, tank_id: u64) -> Result<Value, String> {
    let mut ex = load_extras(conn, pid);
    if !garage_rows(conn, pid)
        .iter()
        .any(|t| t.get("tank_id").and_then(|v| v.as_u64()) == Some(tank_id))
    {
        return Ok(fail("Bạn chưa sở hữu chiến xa này."));
    }
    let key = tank_id.to_string();
    let cur = ex["tank_medals"]
        .get(&key)
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .clamp(0, MAX_TANK_MEDAL_LEVEL);
    if cur >= MAX_TANK_MEDAL_LEVEL {
        return Ok(fail("Huân chương Tank đã đạt cấp tối đa (Lv.6)!"));
    }
    let nxt = tier(cur + 1).expect("tier");
    let silver = wallet(conn, pid)[1];
    if silver < nxt.3 {
        return Ok(fail(format!(
            "Cần {} Bạc để nâng lên Lv.{} (hiện có {} Bạc).",
            fmt_thousands(nxt.3),
            nxt.0,
            fmt_thousands(silver)
        )));
    }
    credit(conn, pid, 0, -nxt.3, 0)?;
    if !ex.get("tank_medals").map_or(false, |v| v.is_object()) {
        ex.insert("tank_medals".into(), json!({}));
    }
    ex.get_mut("tank_medals")
        .and_then(|v| v.as_object_mut())
        .expect("obj")
        .insert(key, json!(nxt.0));
    save_extras(conn, pid, &ex)?;
    Ok(json!({
        "success": true,
        "message": format!("Nâng cấp Huân chương {} lên Lv.{} thành công!", tank_name(tank_id), nxt.0),
        "medal_level": nxt.0, "progression": progression_snapshot(conn, pid),
    }))
}

pub fn equip_medal(conn: &Connection, pid: u64, medal_id: &str) -> Result<Value, String> {
    let mut ex = load_extras(conn, pid);
    if let Some(tid) = medal_id.strip_prefix("tank_") {
        if ex["tank_medals"]
            .get(tid)
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            <= 0
        {
            return Ok(fail(
                "Hãy nâng Huân chương Tank lên ít nhất Lv.1 trước khi trang bị.",
            ));
        }
    } else {
        let Some(sp) = SPECIAL_MEDALS.iter().find(|s| s.0 == medal_id) else {
            return Ok(fail("Huân chương không tồn tại."));
        };
        if m(&metrics(conn, pid, &ex), sp.5) < sp.6 {
            return Ok(fail("Bạn chưa mở khóa huân chương này."));
        }
    }
    ex.insert("equipped_medal".into(), json!(medal_id));
    save_extras(conn, pid, &ex)?;
    Ok(
        json!({"success": true, "message": "Đã trang bị Huân chương!", "equipped_medal": medal_id,
        "progression": progression_snapshot(conn, pid)}),
    )
}

/// `record_match_progress`.
pub fn record_match_progress(
    conn: &Connection,
    pid: u64,
    mode: &str,
    outcome: &str,
    kills: i64,
    damage: i64,
    skills: i64,
) -> Result<(), String> {
    let mut q = load_quest_state(conn, pid);
    for b in ["daily", "weekly"] {
        let bucket = q
            .get_mut(b)
            .and_then(|v| v.as_object_mut())
            .expect("bucket");
        let mut inc = |k: &str, by: i64| {
            let v = bucket.get(k).and_then(|v| v.as_i64()).unwrap_or(0) + by;
            bucket.insert(k.into(), json!(v));
        };
        if mode == "ranked" {
            inc("ranked_matches", 1);
        } else if mode == "pve" && outcome == "win" {
            inc("pve_clears", 1);
        }
        if outcome == "win" {
            inc("wins", 1);
        }
        inc("kills", kills.max(0));
        inc("skills", skills.max(0));
        inc("damage", damage.max(0));
    }
    save_quest_state(conn, pid, &q)
}

fn quest_progress(bucket: &Value, metric: &str) -> i64 {
    let g = |k: &str| bucket.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
    match metric {
        "kills_or_skills" => g("kills").max(g("skills") / 2),
        "kills_or_wins" => g("kills").max(g("wins") * 7),
        _ => g(metric),
    }
}

pub fn quests_snapshot(conn: &Connection, pid: u64) -> Result<Value, String> {
    let q = load_quest_state(conn, pid);
    save_quest_state(conn, pid, &q)?;
    let mk = |period: &str| -> Vec<Value> {
        let bucket = &q[if period == "daily" { "daily" } else { "weekly" }];
        let claimed = &q[if period == "daily" {
            "daily_claimed"
        } else {
            "weekly_claimed"
        }];
        QUESTS
            .iter()
            .filter(|x| x.1 == period)
            .map(|x| {
                let prog = quest_progress(bucket, x.4);
                let mut o = quest_json(x);
                o.insert("progress".into(), json!(prog.min(x.5)));
                o.insert("done".into(), json!(prog >= x.5));
                o.insert(
                    "claimed".into(),
                    json!(claimed
                        .as_array()
                        .map_or(false, |a| a.iter().any(|v| v.as_str() == Some(x.0)))),
                );
                Value::Object(o)
            })
            .collect()
    };
    Ok(
        json!({"success": true, "day_key": q["day_key"], "week_key": q["week_key"], "daily": mk("daily"), "weekly": mk("weekly")}),
    )
}

pub fn claim_quest(conn: &Connection, pid: u64, quest_id: &str) -> Result<Value, String> {
    let mut q = load_quest_state(conn, pid);
    let Some(spec) = QUESTS.iter().find(|x| x.0 == quest_id) else {
        return Ok(fail("Nhiệm vụ không tồn tại."));
    };
    let daily = spec.1 == "daily";
    let (bk, ck) = if daily {
        ("daily", "daily_claimed")
    } else {
        ("weekly", "weekly_claimed")
    };
    if q[ck]
        .as_array()
        .map_or(false, |a| a.iter().any(|v| v.as_str() == Some(quest_id)))
    {
        return Ok(fail("Bạn đã nhận thưởng nhiệm vụ này rồi."));
    }
    let prog = quest_progress(&q[bk], spec.4);
    if prog < spec.5 {
        return Ok(fail(format!(
            "Chưa hoàn thành nhiệm vụ ({}/{}).",
            prog, spec.5
        )));
    }
    q.get_mut(ck)
        .and_then(|v| v.as_array_mut())
        .expect("arr")
        .push(json!(quest_id));
    credit(conn, pid, 0, spec.6, spec.7)?;
    for (iid, _, qty) in spec.8 {
        grant_item(conn, pid, *iid, *qty)?;
    }
    save_quest_state(conn, pid, &q)?;
    Ok(
        json!({"success": true, "message": format!("Đã nhận thưởng nhiệm vụ '{}'!", spec.2), "quests": quests_snapshot(conn, pid)?}),
    )
}

pub fn wheel_status(conn: &Connection, pid: u64) -> Value {
    let ex = load_extras(conn, pid);
    let vip = effective_vip_level(conn, pid);
    let cur = wallet(conn, pid);
    json!({
        "success": true, "balls": count_item(conn, pid, BALL_ITEM_ID),
        "free_available": ex.get("wheel_free_day").and_then(|v| v.as_str()) != Some(day_key().as_str()),
        "spins": ex.get("wheel_spins").and_then(|v| v.as_i64()).unwrap_or(0),
        "points": ex.get("wheel_points").and_then(|v| v.as_i64()).unwrap_or(0),
        "vip_level": vip, "vip_unlocked": vip >= 3,
        "currency": {"cash": cur[0], "silver": cur[1], "gift": cur[2]},
        "wheel_bubble_owned": ex.get("wheel_bubble_owned").and_then(|v| v.as_bool()).unwrap_or(false),
        "wheel_bubble_equipped": ex.get("wheel_bubble_equipped").and_then(|v| v.as_bool()).unwrap_or(false),
        "pool": WHEEL_POOL.iter().map(wheel_json).collect::<Vec<_>>(),
    })
}

pub fn wheel_spin(conn: &Connection, pid: u64, count: i64, vip: bool) -> Result<Value, String> {
    let count = count.clamp(1, 10);
    if vip && effective_vip_level(conn, pid) < 3 {
        return Ok(fail("Vòng Quay VIP mở khóa từ VIP 3 trở lên!"));
    }
    let mut ex = load_extras(conn, pid);
    let today = day_key();
    let mut free = 0;
    if !vip
        && count == 1
        && ex.get("wheel_free_day").and_then(|v| v.as_str()) != Some(today.as_str())
    {
        ex.insert("wheel_free_day".into(), json!(today));
        free = 1;
    }
    let paid = count - free;
    if paid > 0 && !consume_item(conn, pid, BALL_ITEM_ID, paid)? {
        return Ok(fail(format!(
            "Cần {} Bóng Thần Bí để quay (hiện có {}). Hãy bấm MUA hoặc làm Nhiệm Vụ!",
            paid,
            count_item(conn, pid, BALL_ITEM_ID)
        )));
    }
    let weights: Vec<i64> = WHEEL_POOL
        .iter()
        .map(|p| if vip && p.7 { p.6 * 2 } else { p.6 })
        .collect();
    let total: i64 = weights.iter().sum();
    let mult = if vip { 2 } else { 1 };
    let mut rng = rand::thread_rng();
    let mut results = Vec::new();
    for _ in 0..count {
        let roll = rng.gen_range(0..total);
        let mut acc = 0;
        let mut picked = &WHEEL_POOL[0];
        for (p, w) in WHEEL_POOL.iter().zip(&weights) {
            acc += w;
            if roll < acc {
                picked = p;
                break;
            }
        }
        let qty = picked.2
            * if matches!(picked.3, "gift" | "silver") {
                mult
            } else {
                1
            };
        match picked.3 {
            "wheel_bubble" => {
                ex.insert("wheel_bubble_owned".into(), json!(true));
                grant_item(conn, pid, BALL_ITEM_ID, 1)?;
            }
            "gift" => {
                credit(conn, pid, 0, 0, qty)?;
            }
            "silver" => {
                credit(conn, pid, 0, qty, 0)?;
            }
            _ => grant_item(conn, pid, picked.4, qty)?,
        }
        let mut r = wheel_json(picked);
        r["qty"] = json!(qty);
        r["weight"] = json!(if vip && picked.7 {
            picked.6 * 2
        } else {
            picked.6
        });
        results.push(r);
    }
    let spins = ex.get("wheel_spins").and_then(|v| v.as_i64()).unwrap_or(0) + count;
    let pts = ex.get("wheel_points").and_then(|v| v.as_i64()).unwrap_or(0)
        + count * if vip { 20 } else { 10 };
    ex.insert("wheel_spins".into(), json!(spins));
    ex.insert("wheel_points".into(), json!(pts));
    save_extras(conn, pid, &ex)?;
    let last = results.last().cloned().unwrap_or(Value::Null);
    Ok(json!({
        "success": true, "vip": vip, "wedge": last["idx"], "results": results,
        "message": format!("{}: {}!", if vip { "[VIP] Quay trúng" } else { "Quay trúng" }, last["name"].as_str().unwrap_or("")),
        "wheel": wheel_status(conn, pid),
    }))
}

pub fn wheel_exchange_bubble(conn: &Connection, pid: u64, action: &str) -> Result<Value, String> {
    let mut ex = load_extras(conn, pid);
    let owned = ex
        .get("wheel_bubble_owned")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if action == "exchange" {
        let pts = ex.get("wheel_points").and_then(|v| v.as_i64()).unwrap_or(0);
        if owned {
            return Ok(fail("Bạn đã sở hữu Bong Bóng Vòng Quay rồi!"));
        }
        if pts < 50 {
            return Ok(fail(format!(
                "Cần 50 điểm Vòng Quay để đổi Bong Bóng Vòng Quay (hiện có {} điểm).",
                pts
            )));
        }
        ex.insert("wheel_points".into(), json!(pts - 50));
        ex.insert("wheel_bubble_owned".into(), json!(true));
        ex.insert("wheel_bubble_equipped".into(), json!(true));
        save_extras(conn, pid, &ex)?;
        return Ok(
            json!({"success": true, "message": "Đã đổi và trang bị Bong Bóng Vòng Quay!", "wheel": wheel_status(conn, pid)}),
        );
    }
    if !owned {
        return Ok(fail(
            "Bạn chưa sở hữu Bong Bóng Vòng Quay. Hãy quay Vòng Quay hoặc đổi bằng 50 điểm!",
        ));
    }
    let eq = !ex
        .get("wheel_bubble_equipped")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    ex.insert("wheel_bubble_equipped".into(), json!(eq));
    save_extras(conn, pid, &ex)?;
    Ok(
        json!({"success": true, "message": format!("{} Bong Bóng Vòng Quay!", if eq { "Đã trang bị" } else { "Đã tháo" }),
        "wheel": wheel_status(conn, pid)}),
    )
}

pub fn wheel_buy_balls(conn: &Connection, pid: u64, count: i64) -> Result<Value, String> {
    let count = count.clamp(1, 99);
    let mut cur = wallet(conn, pid);
    let (cash, gift) = (100 * count, 200 * count);
    let paid = if cur[2] >= gift {
        cur[2] -= gift;
        format!("{} Xu khóa", fmt_thousands(gift))
    } else if cur[0] >= cash {
        cur[0] -= cash;
        format!("{} Xu", fmt_thousands(cash))
    } else {
        return Ok(fail(format!(
            "Không đủ tiền mua {} Bóng Thần Bí (cần {} Xu hoặc {} Xu khóa).",
            count,
            fmt_thousands(cash),
            fmt_thousands(gift)
        )));
    };
    py_storage::write_wallet(conn, pid, cur)?;
    grant_item(conn, pid, BALL_ITEM_ID, count)?;
    Ok(json!({
        "success": true, "message": format!("Đã mua {} Bóng Thần Bí (-{})!", count, paid),
        "currency": {"cash": cur[0], "silver": cur[1], "gift": cur[2]}, "wheel": wheel_status(conn, pid),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_week_and_day_keys() {
        assert_eq!(iso_week_key(2026, 12, 13), "2026-W50");
        assert_eq!(iso_week_key(2021, 1, 3), "2020-W53");
        assert_eq!(iso_week_key(2024, 12, 30), "2025-W01");
        assert_eq!(day_key().len(), 10);
        assert_eq!(fmt_thousands(1234567), "1,234,567");
    }

    #[test]
    fn quests_and_wheel_on_db_copy() {
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        if !src.is_file() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("bb_prog_{}.sqlite3", rand::random::<u32>()));
        std::fs::copy(&src, &tmp).unwrap();
        let conn = Connection::open(&tmp).unwrap();
        let pid: i64 = conn
            .query_row(
                "SELECT profile_id FROM characters LIMIT 1 OFFSET 3",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let pid = pid as u64;
        let qs = quests_snapshot(&conn, pid).unwrap();
        assert_eq!(qs["daily"].as_array().unwrap().len(), 6);
        assert_eq!(qs["weekly"].as_array().unwrap().len(), 4);
        record_match_progress(&conn, pid, "ranked", "win", 3, 1000, 0).unwrap();
        let qs = quests_snapshot(&conn, pid).unwrap();
        assert!(qs["daily"][1]["progress"].as_i64().unwrap() >= 1);
        let before = count_item(&conn, pid, BALL_ITEM_ID);
        grant_item(&conn, pid, BALL_ITEM_ID, 2).unwrap();
        assert_eq!(count_item(&conn, pid, BALL_ITEM_ID), before + 2);
        let snap = progression_snapshot(&conn, pid);
        assert_eq!(snap["sprays"].as_array().unwrap().len(), 23);
        assert_eq!(snap["achievements"].as_array().unwrap().len(), 239);
        assert_eq!(snap["achievement_total_count"].as_i64(), Some(239));
        assert_eq!(snap["achievements"][0]["name"].as_str(), Some("Lính Mới"));
        assert_eq!(
            wheel_status(&conn, pid)["pool"].as_array().unwrap().len(),
            10
        );
    }
}
