//! Port of `d:\BANGBANG\server\match_rewards.py`: Christmas event tokens & exchange,
//! LV.5 → LV.6 upgrade drops, character EXP / level-up and ranked wallet rewards.
//!
//! Storage is identical to Python: `settings["christmas_event:{pid}"]` for the event record,
//! the personal `inventory` / `cosmetic_shop_profile` settings (see `py_storage`) and
//! `worlds.state.level/exp` for the character.

use crate::py_storage;
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::OnceLock;

const SETTING_PREFIX: &str = "christmas_event:";
const GENERIC_LV6_IDS: [u64; 4] = [3000006, 3000147, 3000148, 3000151];
const LV6_FALLBACK_ICON: &str = "/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2";
const GIFT_ICON: &str = "/html5/assets_fvn/christmas/item_xmas_giftbox.png?v=2";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn vi_name(item_id: u64) -> Option<&'static str> {
    Some(match item_id {
        3000006 => "Volfram (NL LV.6)",
        3000147 => "Thủy Tinh Moonlight",
        3000148 => "Thạch Anh Mặt Trời",
        3000151 => "Phiếu Đổi Skin Tank",
        3000952 => "Phiếu Đổi Skin Cao Cấp (SSS)",
        3000918 => "Lân Ngọc Giao Long",
        2009308 => "Trứng Giao Long",
        3000920 => "Tinh Hoa Madara",
        2009310 => "Trứng Madara",
        2005018 => "Trứng Trợ Thủ-Cao",
        2005022 => "Trứng Thần Bí",
        2005023 => "Trứng Bích Kỳ Lân",
        2005024 => "Trứng Tử Kỳ Lân",
        2005025 => "Trứng Hỏa Kỳ Lân",
        3700005 => "Chip Siêu Dẫn No.5",
        3800003 => "Tinh Thể Siêu Năng Lv3",
        3900003 => "Nano Đông Lạnh No.3",
        2003171 => "Vé Quay 777",
        _ => return None,
    })
}

pub const ADMIN_XMAS_OFFERS_SETTING: &str = "admin_event_exchange_offers_v1";

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DynOffer {
    pub id: String,
    #[serde(default = "default_cat")]
    pub category: String,
    #[serde(default = "default_cat_label")]
    pub category_label: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub candy: i64,
    pub snowflake: i64,
    #[serde(default)]
    pub qty_label: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub icon_item_id: u64,
    #[serde(default)]
    pub dynamic_lv6: bool,
    #[serde(default)]
    pub grant_qty: i64,
    #[serde(default)]
    pub items: Vec<(u64, i64)>,
    #[serde(default)]
    pub random_pool: Vec<u64>,
    #[serde(default)]
    pub qty_min: i64,
    #[serde(default)]
    pub qty_max: i64,
}

fn default_cat() -> String {
    "tank_upgrade".into()
}
fn default_cat_label() -> String {
    "Quà Sự Kiện".into()
}

pub fn default_offers() -> Vec<DynOffer> {
    OFFERS
        .iter()
        .map(|o| DynOffer {
            id: o.id.to_string(),
            category: o.category.to_string(),
            category_label: o.category_label.to_string(),
            name: o.name.to_string(),
            description: o.description.to_string(),
            candy: o.candy,
            snowflake: o.snowflake,
            qty_label: o.qty_label.to_string(),
            icon: o.icon.to_string(),
            icon_item_id: o.icon_item_id,
            dynamic_lv6: o.dynamic_lv6,
            grant_qty: o.grant_qty,
            items: o.items.to_vec(),
            random_pool: o.random_pool.to_vec(),
            qty_min: if o.grant_qty > 0 {
                o.grant_qty
            } else {
                o.items.first().map(|x| x.1).unwrap_or(1)
            },
            qty_max: if o.grant_qty > 0 {
                o.grant_qty
            } else {
                o.items.first().map(|x| x.1).unwrap_or(1)
            },
        })
        .collect()
}

pub fn load_offers(conn: &Connection) -> Vec<DynOffer> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE name=?1",
            params![ADMIN_XMAS_OFFERS_SETTING],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if let Some(s) = raw {
        if let Ok(list) = serde_json::from_str::<Vec<DynOffer>>(&s) {
            if !list.is_empty() {
                return list;
            }
        }
    }
    default_offers()
}

pub fn save_offers(conn: &Connection, offers: &[DynOffer]) -> Result<(), String> {
    let encoded = serde_json::to_string(offers).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![ADMIN_XMAS_OFFERS_SETTING, encoded],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

pub fn reset_offers(conn: &Connection) -> Result<Vec<DynOffer>, String> {
    let _ = conn.execute(
        "DELETE FROM settings WHERE name=?1",
        params![ADMIN_XMAS_OFFERS_SETTING],
    );
    Ok(default_offers())
}

struct Offer {
    id: &'static str,
    category: &'static str,
    category_label: &'static str,
    name: &'static str,
    description: &'static str,
    candy: i64,
    snowflake: i64,
    qty_label: &'static str,
    icon: &'static str,
    icon_item_id: u64,
    dynamic_lv6: bool,
    grant_qty: i64,
    items: &'static [(u64, i64)],
    random_pool: &'static [u64],
}

const OFFERS: &[Offer] = &[
    Offer { id: "tank_lv6_exclusive", category: "tank_upgrade", category_label: "Nâng Cấp Tank", name: "NL Riêng LV.6",
        description: "Nhận x3 vật phẩm riêng nâng cấp lên LV.6 cho Tank đang chọn trong Gara.", candy: 15, snowflake: 8,
        qty_label: "x3", icon: GIFT_ICON, icon_item_id: 0, dynamic_lv6: true, grant_qty: 3, items: &[], random_pool: &[] },
    Offer { id: "tank_egg_giaolong", category: "pet_egg", category_label: "Trứng Tank", name: "Trứng Giao Long",
        description: "Mở trong Túi Đồ: 10% nhận Tank vĩnh viễn Giao Long; 90% nhận Lân Ngọc Giao Long & nguyên liệu nâng cấp.",
        candy: 49, snowflake: 20, qty_label: "x1", icon: "/html5/assets/longvuong/icons/egg_giaolong.png", icon_item_id: 2009308,
        dynamic_lv6: false, grant_qty: 0, items: &[(2009308, 1)], random_pool: &[] },
    Offer { id: "tank_lv6_armor", category: "tank_upgrade", category_label: "Nâng Cấp Tank", name: "Volfram (NL LV.6)",
        description: "Vật liệu giáp Volfram dùng nâng cấp mọi Tank từ LV.5 lên LV.6.", candy: 10, snowflake: 5, qty_label: "x25",
        icon: LV6_FALLBACK_ICON, icon_item_id: 3000006, dynamic_lv6: false, grant_qty: 0, items: &[(3000006, 25)], random_pool: &[] },
    Offer { id: "tank_lv6_crystals", category: "tank_upgrade", category_label: "Nâng Cấp Tank", name: "Thạch Anh & Moonlight",
        description: "Nhận x15 Thạch Anh Mặt Trời + x15 Thủy Tinh Moonlight nâng cấp Tank LV.6.", candy: 12, snowflake: 5,
        qty_label: "x30", icon: "/html5/assets_fvn/items/icon_skillitem_01.webp", icon_item_id: 3000148, dynamic_lv6: false,
        grant_qty: 0, items: &[(3000148, 15), (3000147, 15)], random_pool: &[] },
    Offer { id: "pet_egg_high", category: "pet_egg", category_label: "Trứng Trợ Thủ", name: "Trứng Trợ Thủ-Cao",
        description: "Mở trong Túi Đồ để ấp nhận Trợ Thủ hiếm hoặc nguyên liệu trợ thủ.", candy: 20, snowflake: 10, qty_label: "x1",
        icon: "/html5/assets_fvn/items/eggbox_01.webp", icon_item_id: 2005018, dynamic_lv6: false, grant_qty: 0,
        items: &[(2005018, 1)], random_pool: &[] },
    Offer { id: "pet_egg_mystic", category: "pet_egg", category_label: "Trứng Trợ Thủ", name: "Trứng Thần Bí",
        description: "Trứng Kim Đản thần bí — mở trong Túi Đồ có cơ hội nhận Trợ Thủ VIP.", candy: 25, snowflake: 12, qty_label: "x1",
        icon: "/html5/assets_fvn/items/suijiegg.webp", icon_item_id: 0, dynamic_lv6: false, grant_qty: 0, items: &[(2005022, 1)],
        random_pool: &[] },
    Offer { id: "pet_egg_kirin", category: "pet_egg", category_label: "Trứng Trợ Thủ", name: "Trứng Kỳ Lân",
        description: "Nhận ngẫu nhiên 1 trong 3 Trứng Bích / Tử / Hỏa Kỳ Lân mở trong Túi Đồ.", candy: 30, snowflake: 15,
        qty_label: "x1", icon: "/html5/assets_fvn/items/suijiegg02.webp", icon_item_id: 2005023, dynamic_lv6: false, grant_qty: 1,
        items: &[], random_pool: &[2005023, 2005024, 2005025] },
    Offer { id: "pet_exp_chip", category: "pet_upgrade", category_label: "Nâng Cấp Trợ Thủ", name: "Chip Siêu Dẫn No.5",
        description: "Cung cấp lượng lớn EXP tăng cấp cho Trợ Thủ.", candy: 8, snowflake: 4, qty_label: "x10",
        icon: "/html5/assets_fvn/items/icon_zhushou_jingyan05.webp", icon_item_id: 3700005, dynamic_lv6: false, grant_qty: 0,
        items: &[(3700005, 10)], random_pool: &[] },
    Offer { id: "pet_enhance_crystal", category: "pet_upgrade", category_label: "Nâng Cấp Trợ Thủ", name: "Tinh Thể Siêu Năng Lv3",
        description: "Nguyên liệu cường hóa tăng chỉ số chiến đấu cho Trợ Thủ.", candy: 10, snowflake: 5, qty_label: "x10",
        icon: "/html5/assets_fvn/items/icon_zhushou_qianghua02.webp", icon_item_id: 3800003, dynamic_lv6: false, grant_qty: 0,
        items: &[(3800003, 10)], random_pool: &[] },
    Offer { id: "pet_evo_nano", category: "pet_upgrade", category_label: "Nâng Cấp Trợ Thủ", name: "Nano Đông Lạnh No.3",
        description: "Vật phẩm tiến hóa mở khóa sức mạnh bậc cao cho Trợ Thủ.", candy: 10, snowflake: 5, qty_label: "x10",
        icon: "/html5/assets_fvn/items/icon_zhushou_jinhua3.webp", icon_item_id: 3900003, dynamic_lv6: false, grant_qty: 0,
        items: &[(3900003, 10)], random_pool: &[] },
];

// ---------------------------------------------------------------- catalogs / templates

fn www_root() -> std::path::PathBuf {
    crate::preview_proxy::www_root_from_env()
}

/// `_native_catalog_index`: itemId → (name, icon url) from the HTML5 catalogs.
fn native_catalog() -> &'static HashMap<u64, (String, String)> {
    static CELL: OnceLock<HashMap<u64, (String, String)>> = OnceLock::new();
    CELL.get_or_init(|| {
        let mut out: HashMap<u64, (String, String)> = HashMap::new();
        let www = www_root();
        for f in [
            "m8_garage_catalog.json",
            "m81328_icons_catalog.json",
            "m81335_icons_catalog.json",
        ] {
            let Some(cat) = crate::fixtures::load_json(&format!("www/html5/{}", f)) else {
                continue;
            };
            let assets = cat.get("assets").cloned().unwrap_or(Value::Null);
            let Some(items) = cat.get("items").and_then(|v| v.as_object()) else {
                continue;
            };
            for (k, row) in items {
                let Ok(iid) = k.parse::<u64>() else { continue };
                let mut url = row
                    .get("icon")
                    .and_then(|i| i.as_str())
                    .and_then(|key| assets.get(key))
                    .and_then(|a| a.get("url"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                if !url.is_empty() && !www.join(url.trim_start_matches('/')).is_file() {
                    url.clear();
                }
                let name = row
                    .get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let prev = out.get(&iid).cloned().unwrap_or_default();
                out.insert(
                    iid,
                    (
                        if name.is_empty() { prev.0 } else { name },
                        if url.is_empty() { prev.1 } else { url },
                    ),
                );
            }
        }
        out
    })
}

fn native_icon(item_id: u64, fallback: &str) -> String {
    if item_id == 3000151 {
        return "/login_override/icons/skin_ticket_ss.png".to_string();
    }
    if item_id == 3000952 {
        return "/login_override/icons/skin_ticket_sss.png".to_string();
    }
    native_catalog()
        .get(&item_id)
        .map(|(_, u)| u.clone())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

fn native_name(item_id: u64) -> Option<String> {
    native_catalog()
        .get(&item_id)
        .map(|(n, _)| n.clone())
        .filter(|n| !n.is_empty())
}

/// Rows added by the sidecar tank modules' `merge_rows` (generated from the originals).
fn sidecar_rows(filename: &str) -> Vec<Value> {
    static CELL: OnceLock<Value> = OnceLock::new();
    CELL.get_or_init(|| {
        crate::fixtures::load_json("data/sidecar_template_rows.json").unwrap_or(Value::Null)
    })
    .get(filename)
    .and_then(|v| v.as_array())
    .cloned()
    .unwrap_or_default()
}

fn sidecar_find(filename: &str, key: &str, id: u64) -> Option<Value> {
    sidecar_rows(filename)
        .into_iter()
        .find(|r| r.get(key).and_then(|v| v.as_str()) == Some(id.to_string().as_str()))
}

fn template_table(conn: &Connection, filename: &str) -> Option<String> {
    conn.query_row(
        "SELECT sql_table FROM template_sources WHERE filename=?1",
        params![filename],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

/// `(nContType, szName, szIconPath1)` for an item template.
fn item_template(conn: &Connection, item_id: u64) -> (i64, String, String) {
    if let Some(name) = crate::player_loadout::custom_halo_name(item_id as u32) {
        return (
            9,
            name.to_string(),
            format!("/login_override/icons/halo_{}.png", item_id),
        );
    }
    if let Some(r) = sidecar_find("ItemTemplate_table.xml", "nItemId", item_id) {
        let g = |k: &str| r.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        return (
            g("nContType").parse().unwrap_or(3),
            g("szName"),
            g("szIconPath1"),
        );
    }
    let Some(t) = template_table(conn, "ItemTemplate_table.xml") else {
        return (3, String::new(), String::new());
    };
    conn.query_row(
        &format!(
            "SELECT nContType, szName, szIconPath1 FROM \"{}\" WHERE CAST(nItemId AS INTEGER)=?1",
            t
        ),
        params![item_id as i64],
        |r| {
            Ok((
                r.get::<_, Option<String>>(0)?
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(3),
                r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            ))
        },
    )
    .optional()
    .ok()
    .flatten()
    .unwrap_or((3, String::new(), String::new()))
}

fn container_for(conn: &Connection, item_id: u64) -> u32 {
    if py_storage::must_be_vp_container(item_id) {
        return 2;
    }
    let c = item_template(conn, item_id).0;
    if c == 2 || c == 3 {
        c as u32
    } else {
        3
    }
}

/// Sidecar tanks merged into the templates by `*_data.merge_rows` in Python.
fn sidecar_tank_name(tank_id: u64) -> Option<&'static str> {
    Some(match tank_id {
        10000116 => "Thiên Bồng Nguyên Soái",
        10000117 => "Xích Long Chiến Thần",
        10000118 => "Giao Long",
        10000119 => "Xích Lôi Ma Thần",
        10000120 => "Madara",
        10000121 => "Hắc Bạch Vô Thường",
        _ => return None,
    })
}

fn tank_name(conn: &Connection, tank_id: u64) -> String {
    if let Some(n) = sidecar_tank_name(tank_id) {
        return n.to_string();
    }
    template_table(conn, "TankBaseTemplate_table.xml")
        .and_then(|t| {
            conn.query_row(
                &format!(
                    "SELECT szName FROM \"{}\" WHERE CAST(nTankId AS INTEGER)=?1",
                    t
                ),
                params![tank_id as i64],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| crate::db::DbStore::tank_display_name(tank_id as u32))
}

/// `lv5_upgrade_item_for_tank`.
pub fn lv5_upgrade_item_for_tank(conn: &Connection, tank_id: u64) -> Value {
    let mut chosen: u64 = 3000006;
    let side = sidecar_rows("TankUpTemplate_table.xml")
        .into_iter()
        .find(|r| {
            r.get("nTankId").and_then(|v| v.as_str()) == Some(tank_id.to_string().as_str())
                && r.get("nLevel").and_then(|v| v.as_str()) == Some("5")
        });
    if let Some(r) = side {
        let mut cands = Vec::new();
        for i in 1..=5 {
            let iid: u64 = r
                .get(&format!("nItemId{}", i))
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let cnt: i64 = r
                .get(&format!("iItemCount{}", i))
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            if iid > 0 && cnt > 0 {
                cands.push(iid);
            }
        }
        if let Some(x) = cands
            .iter()
            .find(|i| !GENERIC_LV6_IDS.contains(i))
            .or(cands.first())
        {
            chosen = *x;
        }
    } else if let Some(t) = template_table(conn, "TankUpTemplate_table.xml") {
        let sql = format!(
            "SELECT nItemId1,iItemCount1,nItemId2,iItemCount2,nItemId3,iItemCount3,nItemId4,iItemCount4 \
             FROM \"{}\" WHERE CAST(nTankId AS INTEGER)=?1 AND CAST(nLevel AS INTEGER)=5 LIMIT 1",
            t
        );
        if let Ok(Some(cands)) = conn
            .query_row(&sql, params![tank_id as i64], |r| {
                let mut c = Vec::new();
                for i in 0..4 {
                    let iid: i64 = r
                        .get::<_, Option<String>>(i * 2)?
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    let cnt: i64 = r
                        .get::<_, Option<String>>(i * 2 + 1)?
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    if iid > 0 && cnt > 0 {
                        c.push(iid as u64);
                    }
                }
                Ok(c)
            })
            .optional()
        {
            if let Some(x) = cands.iter().find(|i| !GENERIC_LV6_IDS.contains(i)) {
                chosen = *x;
            } else if let Some(x) = cands.first() {
                chosen = *x;
            }
        }
    }
    let tname = tank_name(conn, tank_id);
    let (cont, tpl_name, icon_file) = item_template(conn, chosen);
    let cont = if cont == 2 || cont == 3 { cont } else { 3 };
    let raw = vi_name(chosen)
        .map(|s| s.to_string())
        .or_else(|| native_name(chosen))
        .or_else(|| (!tpl_name.is_empty()).then(|| tpl_name.clone()))
        .unwrap_or_else(|| format!("NL LV.6 #{}", chosen));
    let display = if GENERIC_LV6_IDS.contains(&chosen) {
        raw.clone()
    } else {
        format!("NL LV.6 · {}", tname)
    };
    let icon = match chosen {
        3000918 => "/html5/assets/longvuong/icons/mat_giaolong.png".to_string(),
        3000920 => "/html5/assets/madara/mat_madara.png".to_string(),
        _ => native_icon(chosen, LV6_FALLBACK_ICON),
    };
    json!({
        "itemId": chosen, "name": display, "nativeName": raw, "tankId": tank_id, "tankName": tname,
        "container": cont, "iconFile": icon_file, "iconUrl": icon,
    })
}

// ---------------------------------------------------------------- event record

fn load_xmas(conn: &Connection, pid: u64) -> Map<String, Value> {
    let mut data: Map<String, Value> = json!({
        "candy": 0, "snowflake": 0, "totalMatches": 0, "totalExchanges": 0, "redeemed": {},
        "claimedMatches": [], "pendingNotices": [], "recentRewards": [], "updatedAt": now_ms(),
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
    for k in ["candy", "snowflake"] {
        let v = data.get(k).and_then(|v| v.as_i64()).unwrap_or(0).max(0);
        data.insert(k.into(), json!(v));
    }
    for k in ["claimedMatches", "pendingNotices", "recentRewards"] {
        if !data.get(k).map_or(false, |v| v.is_array()) {
            data.insert(k.into(), json!([]));
        }
    }
    if !data.get("redeemed").map_or(false, |v| v.is_object()) {
        data.insert("redeemed".into(), json!({}));
    }
    data
}

fn save_xmas(conn: &Connection, pid: u64, data: &mut Map<String, Value>) -> Result<(), String> {
    data.insert("updatedAt".into(), json!(now_ms()));
    for (k, keep) in [
        ("claimedMatches", 120usize),
        ("pendingNotices", 10),
        ("recentRewards", 20),
    ] {
        if let Some(arr) = data.get_mut(k).and_then(|v| v.as_array_mut()) {
            if arr.len() > keep {
                let cut = arr.len() - keep;
                arr.drain(..cut);
            }
        }
    }
    conn.execute(
        "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![format!("{}{}", SETTING_PREFIX, pid), Value::Object(data.clone()).to_string()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn ival(m: &Map<String, Value>, k: &str) -> i64 {
    m.get(k).and_then(|v| v.as_i64()).unwrap_or(0)
}

// ---------------------------------------------------------------- inventory helpers

fn to_client_item(it: &Value) -> Value {
    let i = |k: &str| it.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
    json!({
        "uuid": it.get("uuid").and_then(|v| v.as_str()).unwrap_or(""),
        "templateId": i("template_id"), "lifeTime": i("life_time"), "extFlag": i("ext_flag"), "count": i("count"),
        "level": i("level"), "upgradeLevel": i("up_level"), "exp": i("exp"), "rank": i("rank"),
        "upgradeCost": i("up_cost"), "rankCost": i("rank_cost"), "createTime": i("create_time"), "slotNo": i("slot_no"),
    })
}

fn container_snapshots(conn: &Connection, pid: u64) -> Value {
    let inv = py_storage::read_inventory(conn, pid).unwrap_or_default();
    let mut out = Map::new();
    for cid in ["2", "3"] {
        let rows: Vec<Value> = inv
            .get(cid)
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter(|it| it.get("count").and_then(|c| c.as_i64()).unwrap_or(0) > 0)
                    .map(to_client_item)
                    .collect()
            })
            .unwrap_or_default();
        out.insert(cid.into(), json!(rows));
    }
    Value::Object(out)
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

/// `_add_inventory_items`.
fn add_inventory_items(
    conn: &Connection,
    pid: u64,
    grants: &[(u64, i64)],
) -> Result<Vec<Value>, String> {
    if grants.is_empty() {
        return Ok(Vec::new());
    }
    let mut inv = py_storage::read_inventory(conn, pid).unwrap_or_default();
    let mut added = Vec::new();
    for &(item_id, qty) in grants {
        if qty <= 0 {
            continue;
        }
        let cont = container_for(conn, item_id);
        py_storage::add_item(&mut inv, item_id, cont, qty, "reward");
        if cont == 2 {
            let max_slot = inv
                .get("2")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|it| it.get("slot_no").and_then(|s| s.as_i64()))
                        .max()
                        .unwrap_or(-1)
                })
                .unwrap_or(-1);
            if max_slot + 1 > grocery_capacity(conn, pid) {
                conn.execute(
                    "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
                    params![format!("inventory_slots:{}", pid), (max_slot + 1).to_string()],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        let (_, tpl_name, _) = item_template(conn, item_id);
        let name = native_name(item_id)
            .or_else(|| vi_name(item_id).map(|s| s.to_string()))
            .or_else(|| (!tpl_name.is_empty()).then_some(tpl_name))
            .unwrap_or_else(|| format!("Item #{}", item_id));
        added.push(json!({
            "itemId": item_id, "qty": qty, "container": cont, "name": name,
            "icon": native_icon(item_id, GIFT_ICON),
        }));
    }
    py_storage::write_inventory(conn, pid, &inv)?;
    Ok(added)
}

fn profile_tank_level(conn: &Connection, pid: u64, tank_id: u64, fallback: i64) -> i64 {
    let Ok(mut stmt) = conn.prepare("SELECT data FROM garage WHERE profile_id=?1") else {
        return fallback;
    };
    let Ok(rows) = stmt.query_map(params![pid as i64], |r| r.get::<_, String>(0)) else {
        return fallback;
    };
    for raw in rows.flatten() {
        let Ok(rec) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if rec.get("tank_id").and_then(|v| v.as_u64()) == Some(tank_id)
            && rec.get("cont_type").and_then(|v| v.as_i64()).unwrap_or(0) == 0
        {
            return rec
                .get("level")
                .and_then(|v| v.as_i64())
                .unwrap_or(fallback);
        }
    }
    fallback
}

/// 20% → 2, 30% → 1, 50% → 0.
pub fn roll_lv5_upgrade_drop_qty() -> i64 {
    let r = rand::thread_rng().gen_range(0..100);
    if r < 20 {
        2
    } else if r < 50 {
        1
    } else {
        0
    }
}

// ---------------------------------------------------------------- character EXP

fn char_level_table(conn: &Connection) -> HashMap<i64, i64> {
    let mut out = HashMap::new();
    if let Some(t) = template_table(conn, "CharLevelTemplate_table.xml") {
        if let Ok(mut stmt) = conn.prepare(&format!("SELECT nLevel, iNeedExp FROM \"{}\"", t)) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                ))
            }) {
                for (lv, need) in rows.flatten() {
                    let lv = lv.and_then(|s| s.parse().ok()).unwrap_or(0);
                    let need = need.and_then(|s| s.parse().ok()).unwrap_or(-1);
                    out.insert(lv, need);
                }
            }
        }
    }
    if out.is_empty() {
        let fallback = [
            150, 350, 550, 800, 1000, 1250, 1600, 2000, 2500, 3300, 4500, 5800, 6800, 8300, 10000,
            13000, 15000, 19000, 22000, 27000, 42000, 50000, 60000, 73000, 87000, 156000, 191000,
            227000, 270000, 330000, 363000, 399300, 439200, 483200, 531500, 956700, 1148000,
            1377600, 1653200, 1983800, -1,
        ];
        for (i, v) in fallback.iter().enumerate() {
            out.insert(i as i64, *v);
        }
    }
    out
}

/// So Tài (`pk`) and surrenders grant 0 EXP.
pub fn compute_match_exp(mode: &str, outcome: &str, forfeit: bool) -> i64 {
    let m = mode.to_lowercase();
    if forfeit || m == "pk" {
        return 0;
    }
    match (m.as_str(), outcome.to_lowercase().as_str()) {
        ("ranked", "win") => 650,
        ("ranked", "draw") => 400,
        ("ranked", _) => 300,
        ("pve", "win") => 420,
        ("pve", "draw") => 260,
        ("pve", _) => 180,
        _ => 0,
    }
}

pub fn apply_character_exp(conn: &Connection, pid: u64, gain: i64) -> Result<Value, String> {
    let table = char_level_table(conn);
    let max_level = table.keys().copied().max().unwrap_or(40);
    let gain = gain.max(0);
    let raw: Option<String> = conn
        .query_row(
            "SELECT state FROM worlds WHERE profile_id=?1",
            params![pid as i64],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let mut state: Value = raw
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_else(|| json!({}));
    let old_level = state
        .get("level")
        .and_then(|v| v.as_i64())
        .unwrap_or(1)
        .clamp(0, max_level);
    let old_exp = state
        .get("exp")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .max(0);
    let mut level = old_level;
    let mut exp = old_exp + gain;
    loop {
        let need = *table.get(&level).unwrap_or(&-1);
        if need < 0 || level >= max_level {
            level = level.min(max_level);
            exp = 0;
            break;
        }
        if need > 0 && exp >= need {
            exp -= need;
            level += 1;
        } else {
            break;
        }
    }
    let next = *table.get(&level).unwrap_or(&-1);
    if raw.is_some() && (gain > 0 || level != old_level || exp != old_exp) {
        if let Some(o) = state.as_object_mut() {
            o.insert("level".into(), json!(level));
            o.insert("exp".into(), json!(exp));
        }
        conn.execute(
            "UPDATE worlds SET state=?1, updated_ms=?2 WHERE profile_id=?3",
            params![state.to_string(), now_ms(), pid as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(json!({
        "expGained": gain, "oldLevel": old_level, "newLevel": level, "newExp": exp,
        "nextLevelExp": next, "leveledUp": level > old_level,
    }))
}

/// S85 level/exp field updates (`level_update_packets`).
pub fn level_update_packets(level: i64, exp: i64) -> Vec<Vec<u8>> {
    let mk = |kind: u8, v: u32| {
        let mut b = vec![kind];
        b.extend_from_slice(&v.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        crate::sixcube::encode_sixcube_frame(85, &b).unwrap()
    };
    vec![
        mk(28, level.clamp(0, 255) as u32),
        mk(29, exp.max(0) as u32),
    ]
}

// ---------------------------------------------------------------- awards

/// `award_match_completion` — idempotent per `(mode, match_uuid)`.
#[allow(clippy::too_many_arguments)]
pub const MIN_RANKED_REWARD_SECS: u32 = 120;
/// Skin ticket SSS and its drop rate per ranked match with rewards.
const SSS_TICKET_ITEM_ID: u64 = 3000952;
const RANKED_SSS_TICKET_PERCENT: u32 = 5;

pub fn award_match_completion(
    conn: &Connection,
    pid: u64,
    match_uuid: &str,
    tank_id: u64,
    tank_level: i64,
    outcome: &str,
    mode: &str,
    forfeit: bool,
) -> Result<Option<Value>, String> {
    award_match_completion_with_duration(
        conn, pid, match_uuid, tank_id, tank_level, outcome, mode, forfeit, None,
    )
}

pub fn award_match_completion_with_duration(
    conn: &Connection,
    pid: u64,
    match_uuid: &str,
    tank_id: u64,
    tank_level: i64,
    outcome: &str,
    mode: &str,
    forfeit: bool,
    duration_secs: Option<u32>,
) -> Result<Option<Value>, String> {
    if pid == 0 || match_uuid.is_empty() {
        return Ok(None);
    }
    let mut data = load_xmas(conn, pid);
    let uid_key = format!("{}:{}", mode, match_uuid);
    if data["claimedMatches"]
        .as_array()
        .map_or(false, |a| a.iter().any(|v| v.as_str() == Some(&uid_key)))
    {
        return Ok(None);
    }
    let norm = mode.to_lowercase();
    // Ranked rewards: grant for ALL ranked matches EXCEPT early surrender (< 2 minutes).
    let ranked_early_surrender = norm == "ranked"
        && forfeit
        && duration_secs.map_or(true, |secs| secs < MIN_RANKED_REWARD_SECS);
    let no_rewards = if norm == "ranked" {
        ranked_early_surrender
    } else {
        norm == "pk" || forfeit
    };
    let exp_gain = if no_rewards {
        0
    } else {
        compute_match_exp(&norm, outcome, if norm == "ranked" { false } else { forfeit })
    };
    let exp_info = apply_character_exp(conn, pid, exp_gain)?;
    let mut rng = rand::thread_rng();
    let (candy, snowflake) = if no_rewards || norm == "pve" {
        (0, 0)
    } else if outcome == "win" {
        (4 + rng.gen_range(0..2), 2 + rng.gen_range(0..2))
    } else {
        (2 + rng.gen_range(0..2), 1 + rng.gen_range(0..2))
    };
    data.insert("candy".into(), json!(ival(&data, "candy") + candy));
    data.insert(
        "snowflake".into(),
        json!(ival(&data, "snowflake") + snowflake),
    );
    if !no_rewards && norm != "pve" {
        data.insert(
            "totalMatches".into(),
            json!(ival(&data, "totalMatches") + 1),
        );
    }
    let (mut r_gold, mut r_bound, mut r_silver) = (0i64, 0i64, 0i64);
    if norm == "ranked" && !no_rewards {
        r_gold = rng.gen_range(200..=300);
        r_bound = rng.gen_range(400..=500);
        r_silver = rng.gen_range(50_000..=100_000);
        if let Some(mut cur) = py_storage::read_wallet(conn, pid).or(Some([0; 6])) {
            cur[0] += r_gold;
            cur[1] += r_silver;
            cur[2] += r_bound;
            py_storage::write_wallet(conn, pid, cur)?;
        }
    }
    let actual_level = profile_tank_level(conn, pid, tank_id, tank_level);
    let mut lv6_drop = Value::Null;
    if !no_rewards {
        let qty = if norm == "ranked" {
            // Valid ranked matches (>= 2m, no surrender) always drop 1-2 LV.6 upgrade pieces for the played tank.
            rng.gen_range(1..=2)
        } else if actual_level == 5 {
            roll_lv5_upgrade_drop_qty()
        } else {
            0
        };
        if qty > 0 {
            let meta = lv5_upgrade_item_for_tank(conn, tank_id);
            let iid = meta["itemId"].as_u64().unwrap_or(3000006);
            add_inventory_items(conn, pid, &[(iid, qty)])?;
            lv6_drop = json!({
                "itemId": iid, "name": meta["name"], "nativeName": meta["nativeName"],
                "tankId": meta["tankId"], "tankName": meta["tankName"], "qty": qty,
            });
        }
    }
    let mut chill_ticket_drop: i64 = 0;
    if norm == "ranked" && !no_rewards {
        // Ranked match drop rate for Vé Quay 777 (2003171): flat 10% per valid ranked match -> 1 ticket
        chill_ticket_drop = if rng.gen_range(0..100) < 10 { 1 } else { 0 };
        if chill_ticket_drop > 0 {
            add_inventory_items(
                conn,
                pid,
                &[(crate::chill_event::CHILL_TICKET_ITEM_ID, chill_ticket_drop)],
            )?;
        }
    }
    let sss_ticket_drop = i64::from(
        norm == "ranked" && !no_rewards && rng.gen_range(0..100u32) < RANKED_SSS_TICKET_PERCENT,
    );
    if sss_ticket_drop > 0 {
        add_inventory_items(conn, pid, &[(SSS_TICKET_ITEM_ID, sss_ticket_drop)])?;
    }
    let notice = json!({
        "id": uid_key, "matchUuid": match_uuid, "at": now_ms(), "mode": mode, "outcome": outcome,
        "candy": candy, "snowflake": snowflake, "rankedGold": r_gold, "rankedBoundGold": r_bound,
        "rankedSilver": r_silver, "lv6Drop": lv6_drop, "chillTicketDrop": chill_ticket_drop,
        "sssTicketDrop": sss_ticket_drop, "tankLevel": actual_level,
        "expGained": exp_info["expGained"], "oldLevel": exp_info["oldLevel"], "newLevel": exp_info["newLevel"],
        "newExp": exp_info["newExp"], "nextLevelExp": exp_info["nextLevelExp"], "leveledUp": exp_info["leveledUp"],
    });
    for k in ["claimedMatches", "pendingNotices", "recentRewards"] {
        let v = if k == "claimedMatches" {
            json!(uid_key)
        } else {
            notice.clone()
        };
        data.get_mut(k)
            .and_then(|a| a.as_array_mut())
            .expect("array")
            .push(v);
    }
    save_xmas(conn, pid, &mut data)?;
    Ok(Some(notice))
}

/// `match_reward_payload` (GET /api/christmas/match-reward).
pub fn match_reward_payload(conn: &Connection, pid: u64, match_uuid: &str) -> Value {
    let data = load_xmas(conn, pid);
    let recent = data["recentRewards"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mu = match_uuid.trim();
    let mut found: Option<Value> = None;
    if !mu.is_empty() {
        found = recent
            .iter()
            .rev()
            .find(|e| {
                e.get("matchUuid").and_then(|v| v.as_str()) == Some(mu)
                    || e.get("id")
                        .and_then(|v| v.as_str())
                        .map_or(false, |s| s.ends_with(&format!(":{}", mu)))
            })
            .cloned();
    }
    if found.is_none() {
        if let Some(latest) = recent.last() {
            if now_ms() - latest.get("at").and_then(|v| v.as_i64()).unwrap_or(0) <= 180_000 {
                found = Some(latest.clone());
            }
        }
    }
    let mut items = Vec::new();
    if let Some(f) = found.as_ref() {
        let g = |k: &str| f.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
        if g("candy") > 0 {
            items.push(json!({"kind": "xmas_candy", "name": "Kẹo Giáng Sinh", "count": g("candy"), "icon": "/html5/assets_fvn/christmas/item_xmas_candy.png"}));
        }
        if g("snowflake") > 0 {
            items.push(json!({"kind": "xmas_snowflake", "name": "Bông Tuyết", "count": g("snowflake"), "icon": "/html5/assets_fvn/christmas/item_xmas_snowflake.png"}));
        }
        if g("rankedGold") > 0 {
            items.push(json!({"kind": "ranked_gold", "name": "Xu (Thưởng Xếp Hạng)", "count": g("rankedGold"), "icon": "/html5/assets_fvn/panels/nb_coin1.png", "highlight": true}));
        }
        if g("rankedBoundGold") > 0 {
            items.push(json!({"kind": "ranked_bound_gold", "name": "Xu Khóa (Thưởng Xếp Hạng)", "count": g("rankedBoundGold"), "icon": "/html5/assets_fvn/panels/nb_coin3.png", "highlight": true}));
        }
        // Silver is already shown in the native NHẬN BẠC bar below — omit duplicate silver coin from item grid.
        if g("sssTicketDrop") > 0 {
            items.push(json!({
                "kind": "sss_ticket",
                "templateId": SSS_TICKET_ITEM_ID,
                "name": "Vé Skin SSS",
                "count": g("sssTicketDrop"),
                "icon": native_icon(SSS_TICKET_ITEM_ID, ""),
                "highlight": true,
            }));
        }
        if g("chillTicketDrop") > 0 {
            items.push(json!({
                "kind": "chill_ticket",
                "templateId": crate::chill_event::CHILL_TICKET_ITEM_ID,
                "name": "Vé Quay 777",
                "count": g("chillTicketDrop"),
                "icon": "/login_override/icons/chill_ticket.png",
                "highlight": true,
            }));
        }
        if let Some(d) = f
            .get("lv6Drop")
            .filter(|d| d.get("qty").and_then(|q| q.as_i64()).unwrap_or(0) > 0)
        {
            let iid = d.get("itemId").and_then(|v| v.as_u64()).unwrap_or(0);
            items.push(json!({
                "kind": "lv6_upgrade", "templateId": iid,
                "name": d.get("name").and_then(|v| v.as_str()).unwrap_or("Vật phẩm nâng cấp Tank LV.6"),
                "count": d.get("qty").and_then(|v| v.as_i64()).unwrap_or(1),
                "icon": native_icon(iid, LV6_FALLBACK_ICON), "highlight": true,
            }));
        }
    }
    let exp = found.as_ref().filter(|f| f.get("expGained").map_or(false, |v| !v.is_null())).map(|f| {
        let g = |k: &str| f.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
        json!({
            "expGained": g("expGained"), "oldLevel": g("oldLevel"), "newLevel": g("newLevel"), "newExp": g("newExp"),
            "nextLevelExp": f.get("nextLevelExp").and_then(|v| v.as_i64()).unwrap_or(-1),
            "leveledUp": f.get("leveledUp").and_then(|v| v.as_bool()).unwrap_or(false),
        })
    });
    json!({
        "success": true,
        "noticeId": found.as_ref().and_then(|f| f.get("id").cloned()),
        "candy": data["candy"], "snowflake": data["snowflake"], "items": items, "exp": exp,
        "rankedSilver": found.as_ref().and_then(|f| f.get("rankedSilver").and_then(|v| v.as_i64())).unwrap_or(0),
    })
}

fn selected_tank_info(conn: &Connection, pid: u64) -> (u64, String, i64) {
    let st: Value = conn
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
    let tank_id = st
        .get("tank_id")
        .and_then(|v| v.as_u64())
        .unwrap_or(10000001);
    let lvl = st.get("tank_level").and_then(|v| v.as_i64()).unwrap_or(1);
    let lvl = profile_tank_level(conn, pid, tank_id, lvl);
    (tank_id, tank_name(conn, tank_id), lvl)
}

/// `status_payload` (GET /api/christmas/status).
pub fn status_payload(conn: &Connection, pid: u64) -> Value {
    let data = load_xmas(conn, pid);
    let (tid, tname, tlvl) = selected_tank_info(conn, pid);
    let lv6 = lv5_upgrade_item_for_tank(conn, tid);
    let candy = ival(&data, "candy");
    let snow = ival(&data, "snowflake");
    let live_offers = load_offers(conn);
    let offers: Vec<Value> = live_offers
        .iter()
        .map(|o| {
            let icon_fb = if o.icon.trim().is_empty() { GIFT_ICON } else { o.icon.as_str() };
            let (icon, primary, reward) = if o.dynamic_lv6 {
                (lv6["iconUrl"].as_str().unwrap_or(icon_fb).to_string(), lv6["itemId"].as_u64().unwrap_or(0), o.grant_qty)
            } else {
                let reward = if o.grant_qty > 0 { o.grant_qty } else { o.items.iter().map(|x| x.1).sum() };
                let icon_id = if o.icon_item_id > 0 { o.icon_item_id } else { o.items.first().map(|x| x.0).unwrap_or(0) };
                if icon_id > 0 {
                    let primary = if o.random_pool.is_empty() && o.items.len() == 1 { o.items[0].0 } else { 0 };
                    (native_icon(icon_id, icon_fb), primary, reward)
                } else {
                    (icon_fb.to_string(), 0, reward)
                }
            };
            let qty_lbl = if !o.qty_label.trim().is_empty() {
                o.qty_label.clone()
            } else if o.qty_min > 0 && o.qty_max > o.qty_min {
                format!("x{}-{}", o.qty_min, o.qty_max)
            } else {
                format!("x{}", reward.max(1))
            };
            json!({
                "id": o.id, "recipeId": o.id, "itemId": primary, "rewardCount": reward,
                "qtyMin": o.qty_min, "qtyMax": o.qty_max,
                "category": o.category, "categoryLabel": o.category_label,
                "name": if o.dynamic_lv6 { lv6["nativeName"].as_str().unwrap_or(&o.name).to_string() } else { o.name.clone() },
                "description": if o.dynamic_lv6 {
                    format!("Nhận x{} {} (nâng cấp {} lên LV.6).", o.grant_qty, lv6["nativeName"].as_str().unwrap_or(""), tname)
                } else { o.description.clone() },
                "candy": o.candy, "snowflake": o.snowflake, "qtyLabel": qty_lbl, "icon": icon,
                "redeemed": data["redeemed"].get(&o.id).and_then(|v| v.as_i64()).unwrap_or(0),
                "canAfford": candy >= o.candy && snow >= o.snowflake,
            })
        })
        .collect();
    json!({
        "success": true, "candy": candy, "snowflake": snow,
        "totalMatches": ival(&data, "totalMatches"), "totalExchanges": ival(&data, "totalExchanges"),
        "selectedTank": {"tankId": tid, "name": tname, "level": tlvl, "lv6Item": lv6},
        "offers": offers, "pendingNotices": data["pendingNotices"],
    })
}

fn owned_lv6_item_ids(conn: &Connection, pid: u64) -> Vec<u64> {
    let mut ids = Vec::new();
    let Ok(mut stmt) = conn.prepare("SELECT data FROM garage WHERE profile_id=?1") else {
        return ids;
    };
    let Ok(rows) = stmt.query_map(params![pid as i64], |r| r.get::<_, String>(0)) else {
        return ids;
    };
    let datas: Vec<String> = rows.flatten().collect();
    for raw in datas {
        let Ok(rec) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if rec.get("cont_type").and_then(|v| v.as_i64()).unwrap_or(0) == 0 {
            if let Some(t) = rec
                .get("tank_id")
                .and_then(|v| v.as_u64())
                .filter(|t| *t > 0)
            {
                if let Some(i) = lv5_upgrade_item_for_tank(conn, t)["itemId"].as_u64() {
                    ids.push(i);
                }
            }
        }
    }
    ids
}

/// `exchange_offer` (POST /api/christmas/exchange). `Err` carries the 400 message.
pub fn exchange_offer(
    conn: &Connection,
    pid: u64,
    offer_id: &str,
    expected_item_id: u64,
) -> Result<Value, String> {
    let live_offers = load_offers(conn);
    let offer = live_offers
        .iter()
        .find(|o| o.id == offer_id.trim())
        .ok_or_else(|| "Gói đổi quà không tồn tại.".to_string())?;
    conn.execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| e.to_string())?;
    let res = (|| -> Result<Vec<Value>, String> {
        let mut data = load_xmas(conn, pid);
        if ival(&data, "candy") < offer.candy || ival(&data, "snowflake") < offer.snowflake {
            return Err(format!(
                "Chưa đủ nguyên liệu Giáng Sinh (cần {} Kẹo Giáng Sinh và {} Bông Tuyết).",
                offer.candy, offer.snowflake
            ));
        }
        let mut grants: Vec<(u64, i64)> = Vec::new();
        let rolled_qty = if offer.qty_min > 0 && offer.qty_max > offer.qty_min {
            Some(rand::thread_rng().gen_range(offer.qty_min..=offer.qty_max))
        } else if offer.qty_min > 0 && offer.qty_max == offer.qty_min {
            Some(offer.qty_min)
        } else {
            None
        };
        if offer.dynamic_lv6 {
            let (tid, _, _) = selected_tank_info(conn, pid);
            let mut chosen = lv5_upgrade_item_for_tank(conn, tid)["itemId"]
                .as_u64()
                .unwrap_or(3000006);
            if expected_item_id > 0 && expected_item_id != chosen {
                if owned_lv6_item_ids(conn, pid).contains(&expected_item_id) {
                    chosen = expected_item_id;
                } else {
                    return Err(
                        "Tank đang chọn đã thay đổi. Vui lòng mở lại bảng Sự Kiện Giáng Sinh."
                            .into(),
                    );
                }
            }
            let q = rolled_qty.unwrap_or(offer.grant_qty.max(1));
            grants.push((chosen, q));
        } else if !offer.random_pool.is_empty() {
            let pick = offer.random_pool[rand::thread_rng().gen_range(0..offer.random_pool.len())];
            let q = rolled_qty.unwrap_or(offer.grant_qty.max(1));
            grants.push((pick, q));
        } else {
            if expected_item_id > 0
                && offer.items.len() == 1
                && offer.items[0].0 != expected_item_id
            {
                return Err("Mã vật phẩm không khớp với gói đổi quà.".into());
            }
            if offer.items.len() == 1 {
                let q = rolled_qty.unwrap_or(offer.items[0].1.max(1));
                grants.push((offer.items[0].0, q));
            } else {
                grants.extend_from_slice(&offer.items);
            }
        }
        let added = add_inventory_items(conn, pid, &grants)?;
        data.insert("candy".into(), json!(ival(&data, "candy") - offer.candy));
        data.insert(
            "snowflake".into(),
            json!(ival(&data, "snowflake") - offer.snowflake),
        );
        data.insert(
            "totalExchanges".into(),
            json!(ival(&data, "totalExchanges") + 1),
        );
        let r = data["redeemed"]
            .get(&offer.id)
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            + 1;
        data.get_mut("redeemed")
            .and_then(|v| v.as_object_mut())
            .expect("obj")
            .insert(offer.id.clone(), json!(r));
        save_xmas(conn, pid, &mut data)?;
        Ok(added)
    })();
    match res {
        Ok(added) => {
            conn.execute_batch("COMMIT").map_err(|e| e.to_string())?;
            let mut payload = status_payload(conn, pid);
            let summary: Vec<String> = added
                .iter()
                .map(|it| format!("{} x{}", it["name"].as_str().unwrap_or(""), it["qty"]))
                .collect();
            let o = payload.as_object_mut().expect("obj");
            o.insert("recipeId".into(), json!(offer.id));
            o.insert("granted".into(), json!(added));
            o.insert("containers".into(), container_snapshots(conn, pid));
            o.insert(
                "message".into(),
                json!(format!(
                    "Đổi quà thành công! Đã nhận {} vào Túi Đồ.",
                    summary.join(", ")
                )),
            );
            Ok(payload)
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

/// `ack_notices` (POST /api/christmas/ack).
pub fn ack_notices(conn: &Connection, pid: u64, ids: Option<&[Value]>) -> Result<Value, String> {
    let mut data = load_xmas(conn, pid);
    let kept: Vec<Value> = match ids {
        Some(ids) if !ids.is_empty() => {
            let drop: Vec<String> = ids
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| v.to_string())
                })
                .collect();
            data["pendingNotices"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|n| {
                    let id = n
                        .get("id")
                        .map(|v| {
                            v.as_str()
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| v.to_string())
                        })
                        .unwrap_or_default();
                    !drop.contains(&id)
                })
                .collect()
        }
        _ => Vec::new(),
    };
    let remaining = kept.len();
    data.insert("pendingNotices".into(), json!(kept));
    save_xmas(conn, pid, &mut data)?;
    Ok(json!({"success": true, "remaining": remaining}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> Option<Connection> {
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        if !src.is_file() {
            return None;
        }
        let tmp =
            std::env::temp_dir().join(format!("bb_rewards_{}.sqlite3", rand::random::<u32>()));
        std::fs::copy(&src, &tmp).ok()?;
        Connection::open(&tmp).ok()
    }

    #[test]
    fn exp_rules_match_python() {
        assert_eq!(compute_match_exp("pk", "win", false), 0);
        assert_eq!(compute_match_exp("ranked", "win", false), 650);
        assert_eq!(compute_match_exp("ranked", "loss", false), 300);
        assert_eq!(compute_match_exp("ranked", "win", true), 0);
        assert_eq!(compute_match_exp("pve", "draw", false), 260);
    }

    #[test]
    fn ranked_drops_an_sss_ticket_about_five_times_in_a_hundred() {
        let Some(conn) = temp_db() else { return };
        let pid: i64 = conn
            .query_row("SELECT profile_id FROM worlds LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let play = |id: String, mode: &str, forfeit: bool| {
            award_match_completion_with_duration(
                &conn, pid as u64, &id, 10000001, 1, "loss", mode, forfeit, Some(60),
            )
            .unwrap()
            .unwrap()["sssTicketDrop"]
                .as_i64()
                .unwrap()
        };
        let mut drops = 0;
        for i in 0..400 {
            let got = play(format!("sss-{i}"), "ranked", false);
            drops += got;
            if got > 0 {
                let shown = match_reward_payload(&conn, pid as u64, &format!("sss-{i}"));
                let item = shown["items"].as_array().unwrap().iter().find(|x| x["kind"] == "sss_ticket");
                assert_eq!(item.unwrap()["templateId"], SSS_TICKET_ITEM_ID);
            }
        }
        // Mean 20, standard deviation 4.4.
        assert!((1..=50).contains(&drops), "{drops} tickets in 400 matches");
        assert_eq!((0..60).map(|i| play(format!("ff-{i}"), "ranked", true)).sum::<i64>(), 0);
        assert_eq!((0..60).map(|i| play(format!("pk-{i}"), "pk", false)).sum::<i64>(), 0);
    }

    #[test]
    fn ranked_award_is_idempotent_and_pk_grants_nothing() {
        let Some(conn) = temp_db() else { return };
        let pid: i64 = conn
            .query_row(
                "SELECT profile_id FROM characters LIMIT 1 OFFSET 3",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let pid = pid as u64;
        let before = py_storage::read_wallet(&conn, pid).unwrap_or([0; 6]);
        let pk = award_match_completion(&conn, pid, "m-pk", 10000001, 1, "win", "pk", false)
            .unwrap()
            .unwrap();
        assert_eq!(pk["candy"], 0);
        assert_eq!(pk["expGained"], 0);
        // PvE matches must never drop Christmas event candy/snowflakes, while still granting PvE EXP.
        let pve = award_match_completion(&conn, pid, "m-pve", 10000001, 1, "win", "pve", false)
            .unwrap()
            .unwrap();
        assert_eq!(pve["candy"], 0);
        assert_eq!(pve["snowflake"], 0);
        assert!(pve["expGained"].as_i64().unwrap_or(0) > 0);
        // Ranked rule: ONLY early surrender (<2 min) grants 0 rewards; any normal completion
        // (even <2 min) or surrender >=2 min grants full ranked rewards.
        let rk_early_surr = award_match_completion_with_duration(
            &conn,
            pid,
            "m-rk-early-surr",
            10000001,
            1,
            "loss",
            "ranked",
            true,
            Some(90),
        )
        .unwrap()
        .unwrap();
        assert_eq!(rk_early_surr["rankedGold"], 0);
        assert_eq!(rk_early_surr["rankedBoundGold"], 0);
        assert_eq!(rk_early_surr["rankedSilver"], 0);
        assert_eq!(rk_early_surr["expGained"], 0);
        assert!(rk_early_surr["lv6Drop"].is_null());

        let rk_fast_win = award_match_completion_with_duration(
            &conn,
            pid,
            "m-rk-fast-win",
            10000001,
            1,
            "win",
            "ranked",
            false,
            Some(90),
        )
        .unwrap()
        .unwrap();
        assert!((200..=300).contains(&rk_fast_win["rankedGold"].as_i64().unwrap()));
        assert!((400..=500).contains(&rk_fast_win["rankedBoundGold"].as_i64().unwrap()));
        assert!((50_000..=100_000).contains(&rk_fast_win["rankedSilver"].as_i64().unwrap()));
        assert_eq!(rk_fast_win["expGained"], 650);

        let rk_late_surr = award_match_completion_with_duration(
            &conn,
            pid,
            "m-rk-late-surr",
            10000001,
            1,
            "loss",
            "ranked",
            true,
            Some(180),
        )
        .unwrap()
        .unwrap();
        assert!((200..=300).contains(&rk_late_surr["rankedGold"].as_i64().unwrap()));
        assert!((400..=500).contains(&rk_late_surr["rankedBoundGold"].as_i64().unwrap()));
        assert!((50_000..=100_000).contains(&rk_late_surr["rankedSilver"].as_i64().unwrap()));
        assert_eq!(rk_late_surr["expGained"], 300);

        let before = py_storage::read_wallet(&conn, pid).unwrap();
        let rk = award_match_completion_with_duration(
            &conn,
            pid,
            "m-rk",
            10000001,
            1,
            "win",
            "ranked",
            false,
            Some(150),
        )
        .unwrap()
        .unwrap();
        assert_eq!(rk["expGained"], 650);
        let lv6_qty = rk["lv6Drop"]["qty"].as_i64().unwrap_or(0);
        let lv6_iid = rk["lv6Drop"]["itemId"].as_u64().unwrap_or(0);
        assert!((1..=2).contains(&lv6_qty), "lv6Drop qty={lv6_qty}");
        assert_eq!(lv6_iid, 3000201, "Iron Man LV.6 piece must be 3000201");
        let rg = rk["rankedGold"].as_i64().unwrap();
        let rb = rk["rankedBoundGold"].as_i64().unwrap();
        let rs = rk["rankedSilver"].as_i64().unwrap();
        assert!((200..=300).contains(&rg), "rankedGold={rg}");
        assert!((400..=500).contains(&rb), "rankedBoundGold={rb}");
        assert!((50_000..=100_000).contains(&rs), "rankedSilver={rs}");
        let after = py_storage::read_wallet(&conn, pid).unwrap();
        assert_eq!(after[0], before[0] + rg);
        assert_eq!(after[1], before[1] + rs);
        assert_eq!(after[2], before[2] + rb);
        assert!(
            award_match_completion(&conn, pid, "m-rk", 10000001, 1, "win", "ranked", false)
                .unwrap()
                .is_none()
        );
        let payload = match_reward_payload(&conn, pid, "m-rk");
        assert!(payload["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["kind"] != "ranked_silver"));
        assert!(payload["items"].as_array().unwrap().iter().any(|i| {
            i["kind"] == "lv6_upgrade"
                && i["templateId"].as_u64() == Some(3000201)
                && (1..=2).contains(&i["count"].as_i64().unwrap_or(0))
        }));
        assert_eq!(payload["noticeId"], "ranked:m-rk");
        let st = status_payload(&conn, pid);
        assert_eq!(st["offers"].as_array().unwrap().len(), 10);
        assert!(exchange_offer(&conn, pid, "nope", 0).is_err());
        let ack = ack_notices(&conn, pid, None).unwrap();
        assert_eq!(ack["remaining"], 0);
    }

    #[test]
    fn character_exp_rolls_over_levels_and_auto_heals_overflow() {
        let Some(conn) = temp_db() else { return };
        let pid: i64 = conn
            .query_row("SELECT profile_id FROM worlds LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let pid_u = pid as u64;
        // Simulate an already-overflowed account: Lv.12 with 10170/6800 (149%)
        let raw: String = conn
            .query_row("SELECT state FROM worlds WHERE profile_id=?1", params![pid], |r| r.get(0))
            .unwrap();
        let mut st: Value = serde_json::from_str(&raw).unwrap();
        st["level"] = json!(12);
        st["exp"] = json!(10_170);
        conn.execute(
            "UPDATE worlds SET state=?1 WHERE profile_id=?2",
            params![st.to_string(), pid],
        )
        .unwrap();

        // Login-time auto-heal with gain=0 rolls Lv.12 (need 6800) -> Lv.13 with 3370/8300
        let healed = apply_character_exp(&conn, pid_u, 0).unwrap();
        assert_eq!(healed["oldLevel"], 12);
        assert_eq!(healed["newLevel"], 13);
        assert_eq!(healed["newExp"], 3_370);
        assert_eq!(healed["nextLevelExp"], 8_300);
        assert_eq!(healed["leveledUp"], true);

        // Multi-level gain: 3370 + 20000 = 23370 -> -8300 (Lv.14: 15070) -> -10000 (Lv.15: 5070/13000)
        let leveled = apply_character_exp(&conn, pid_u, 20_000).unwrap();
        assert_eq!(leveled["oldLevel"], 13);
        assert_eq!(leveled["newLevel"], 15);
        assert_eq!(leveled["newExp"], 5_070);
        assert_eq!(leveled["nextLevelExp"], 13_000);
        assert_eq!(leveled["leveledUp"], true);

        // Subsequent gain=0 is a no-op once normalized
        let noop = apply_character_exp(&conn, pid_u, 0).unwrap();
        assert_eq!(noop["newLevel"], 15);
        assert_eq!(noop["newExp"], 5_070);
        assert_eq!(noop["leveledUp"], false);

        // Confirm persisted state matches
        let after_raw: String = conn
            .query_row("SELECT state FROM worlds WHERE profile_id=?1", params![pid], |r| r.get(0))
            .unwrap();
        let after_st: Value = serde_json::from_str(&after_raw).unwrap();
        assert_eq!(after_st["level"], 15);
        assert_eq!(after_st["exp"], 5_070);
    }
}

// ---------------------------------------------------------------- match settlement

/// `ranked_matches._settle` persistence for one human after S1708 (casual rooms: `ranked=false`):
/// match_history row, `award_match_completion`, ranked mastery and quest progress.
/// Idempotent per `(profile, match_uuid)`.
pub fn record_match_completion(
    conn: &Connection,
    pid: u64,
    result: &crate::protocol::BattleResult,
    match_uuid: &str,
    ranked: bool,
) -> Result<(), String> {
    let Some(me) = result
        .actors
        .iter()
        .find(|a| a.account_id == pid && !a.is_bot)
    else {
        return Ok(());
    };
    let exists: bool = conn
        .query_row(
            "SELECT 1 FROM match_history WHERE profile_id=?1 AND match_uuid=?2",
            params![pid as i64, match_uuid],
            |_| Ok(true),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(false);
    if exists {
        return Ok(());
    }
    let outcome = if result.winner == 0 {
        "draw"
    } else if result.winner == me.camp {
        "win"
    } else {
        "loss"
    };
    let mode = if ranked {
        "ranked"
    } else if crate::pve::resolve_pve_map(result.map_id).is_ok() {
        "pve"
    } else {
        "pk"
    };
    let now_s = now_ms() / 1000;
    let season: Option<i64> = conn
        .query_row("SELECT max(id) FROM rank_seasons", [], |r| {
            r.get::<_, Option<i64>>(0)
        })
        .optional()
        .map_err(|e| e.to_string())?
        .flatten();
    if let Some(season) = season {
        let roster: Vec<Value> = result
            .actors
            .iter()
            .map(|a| json!({
                "account_id": a.account_id, "name": "", "tank_id": a.tank_id, "camp": a.camp, "bot": a.is_bot,
                "kills": a.stats[1], "deaths": a.stats[0], "assists": a.stats[3],
            }))
            .collect();
        let summary = json!({
            "match_uuid": match_uuid, "season_id": season, "ranked": ranked, "expired_season": false,
            "map_id": result.map_id, "outcome": outcome, "started_at": now_s - i64::from(result.elapsed_secs),
            "ended_at": now_s, "duration": result.elapsed_secs, "old_rating": 0, "new_rating": 0, "delta": 0,
            "forfeit": result.surrendered, "roster": roster,
            "scores": {"1": result.score_camp1, "2": result.score_camp2}, "rank_results": {},
        });
        conn.execute(
            "INSERT OR IGNORE INTO match_history VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                pid as i64,
                match_uuid,
                season,
                now_ms(),
                i64::from(ranked),
                summary.to_string()
            ],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "DELETE FROM match_history WHERE profile_id=?1 AND match_uuid NOT IN \
             (SELECT match_uuid FROM match_history WHERE profile_id=?1 ORDER BY ended_ms DESC, match_uuid DESC LIMIT 20)",
            params![pid as i64],
        )
        .map_err(|e| e.to_string())?;
    }
    let tank_level = profile_tank_level(conn, pid, u64::from(me.tank_id), 0);
    award_match_completion_with_duration(
        conn,
        pid,
        match_uuid,
        u64::from(me.tank_id),
        tank_level,
        outcome,
        mode,
        result.surrendered,
        Some(result.elapsed_secs),
    )?;
    if ranked {
        let (pts, win) = match outcome {
            "win" => (25, 1),
            "draw" => (15, 0),
            _ => (10, 0),
        };
        conn.execute(
            "INSERT INTO tank_mastery(user_id, tank_id, mastery_points, wins, matches_played, updated_at) \
             VALUES(?1, ?2, ?3, ?4, 1, ?5) ON CONFLICT(user_id, tank_id) DO UPDATE SET \
             mastery_points = tank_mastery.mastery_points + excluded.mastery_points, \
             wins = tank_mastery.wins + excluded.wins, matches_played = tank_mastery.matches_played + 1, \
             updated_at = excluded.updated_at",
            params![pid as i64, i64::from(me.tank_id), pts, win, now_s],
        )
        .map_err(|e| e.to_string())?;
    }
    // Python passes summary.get('kills'/'damage'), which the summary never carries → 0.
    crate::progression::record_match_progress(conn, pid, mode, outcome, 0, 0, 0)?;
    Ok(())
}
