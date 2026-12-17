//! Native Crystal Board, Crafting, Selling, and Fragment Exchange (`C155`, `C423`, `C424`, `C425`, `C426`, `C427`, `C430`, `C560`).
//! Mirrors the binary wire format and atomic SQLite persistence of `d:\BANGBANG\server\crystals.py`.

use crate::db::{CurrencyState, DbStore};
use crate::sixcube::{self, BinReader, BinWriter};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

pub const C_CRYSTAL_EXCHANGE: u16 = 155;
pub const C_CRYSTAL_LIST: u16 = 423;
pub const C_CRYSTAL_SAVE_BOARD: u16 = 424;
pub const C_CRYSTAL_RENAME_BOARD: u16 = 425;
pub const C_CRYSTAL_SELL: u16 = 426;
pub const C_CRYSTAL_BIND_TANK: u16 = 427;
pub const C_CRYSTAL_ROLL: u16 = 430;
pub const C_CRYSTAL_SYNC_SCHEME: u16 = 560;

pub const S_SETTLE_AWARD: u16 = 1104;
pub const S_CRYSTAL_BOARDS: u16 = 1454;
pub const S_CRYSTAL_NAMES: u16 = 1455;
pub const S_CRYSTAL_SAVE_ACK: u16 = 1456;
pub const S_CRYSTAL_RENAME_ACK: u16 = 1457;
pub const S_CRYSTAL_SELL_ACK: u16 = 1459;
pub const S_CRYSTAL_SYNC_ACK: u16 = 1524;

pub const CRYSTAL_PIECES_ID: u64 = 8_000_024;

#[derive(Debug, Clone)]
pub struct CrystalItemMeta {
    pub item_id: u32,
    pub name: String,
    pub level: u32,
    pub crystal_type: u32,
    pub sell_pieces: i64,
}

#[derive(Debug, Clone)]
pub struct CrystalRecipe {
    pub recipe_id: u32,
    pub item_id: u32,
    pub piece_cost: i64,
    pub output_count: i64,
}

#[derive(Debug, Clone, Default)]
pub struct CrystalCatalog {
    pub items: HashMap<u32, CrystalItemMeta>,
    pub slots: HashMap<usize, u32>,
    pub drop_groups: HashMap<u32, Vec<(u32, u64)>>,
    pub recipes: HashMap<u32, CrystalRecipe>,
}

impl CrystalCatalog {
    pub fn shared() -> &'static Self {
        static CACHE: OnceLock<CrystalCatalog> = OnceLock::new();
        CACHE.get_or_init(Self::load)
    }

    fn load() -> Self {
        let mut out = Self::default();
        let www = crate::preview_proxy::www_root_from_env();
        let candidates = [
            crate::preview_proxy::web_override_root()
                .join("html5")
                .join("m8_crystal_catalog.json"),
            www.join("html5").join("m8_crystal_catalog.json"),
        ];
        let mut raw_val: Option<Value> = None;
        for p in candidates {
            if let Ok(s) = std::fs::read_to_string(&p) {
                if let Ok(v) = serde_json::from_str::<Value>(&s) {
                    raw_val = Some(v);
                    break;
                }
            }
        }
        if raw_val.is_none() {
            raw_val = crate::fixtures::load_json("m8_crystal_catalog.json");
        }
        let Some(v) = raw_val else {
            return out;
        };
        if let Some(items_obj) = v.get("items").and_then(|x| x.as_object()) {
            for (k, iv) in items_obj {
                let Some(id) = k
                    .parse::<u32>()
                    .ok()
                    .or_else(|| iv.get("itemId").and_then(|x| x.as_u64()).map(|x| x as u32))
                else {
                    continue;
                };
                let level = iv.get("level").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
                let sell_pieces = iv
                    .get("sellPieces")
                    .and_then(|x| x.as_i64())
                    .unwrap_or((level as i64) * 10);
                out.items.insert(
                    id,
                    CrystalItemMeta {
                        item_id: id,
                        name: iv
                            .get("name")
                            .and_then(|x| x.as_str())
                            .unwrap_or("Tinh thể")
                            .to_string(),
                        level,
                        crystal_type: iv.get("type").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                        sell_pieces,
                    },
                );
            }
        }
        if let Some(slots_arr) = v.get("slots").and_then(|x| x.as_array()) {
            for s in slots_arr {
                if let (Some(pos), Some(ty)) = (
                    s.get("position").and_then(|x| x.as_u64()),
                    s.get("type").and_then(|x| x.as_u64()),
                ) {
                    out.slots.insert(pos as usize, ty as u32);
                }
            }
        }
        if let Some(dg_obj) = v.get("dropGroups").and_then(|x| x.as_object()) {
            for (gk, gv) in dg_obj {
                let Ok(gid) = gk.parse::<u32>() else {
                    continue;
                };
                let mut rows = Vec::new();
                if let Some(arr) = gv.as_array() {
                    for row in arr {
                        let iid = row.get("itemId").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let w = row.get("weight").and_then(|x| x.as_u64()).unwrap_or(0);
                        if iid > 0 && w > 0 {
                            rows.push((iid, w));
                        }
                    }
                }
                if !rows.is_empty() {
                    out.drop_groups.insert(gid, rows);
                }
            }
        }
        if let Some(rec_arr) = v.get("recipes").and_then(|x| x.as_array()) {
            for r in rec_arr {
                let rid = r.get("recipeId").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let iid = r.get("itemId").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                let cost = r.get("pieceCost").and_then(|x| x.as_i64()).unwrap_or(0);
                let out_cnt = r
                    .get("outputCount")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(1)
                    .max(1);
                if rid > 0 && iid > 0 && cost > 0 {
                    out.recipes.insert(
                        rid,
                        CrystalRecipe {
                            recipe_id: rid,
                            item_id: iid,
                            piece_cost: cost,
                            output_count: out_cnt,
                        },
                    );
                }
            }
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrystalBoard {
    pub name: String,
    pub items: Vec<u32>, // 30 slots
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrystalProfile {
    pub boards: BTreeMap<u32, CrystalBoard>,
    pub rolls: [u32; 2],
}

impl Default for CrystalProfile {
    fn default() -> Self {
        let mut boards = BTreeMap::new();
        boards.insert(
            1,
            CrystalBoard {
                name: "Bảng 1".to_string(),
                items: vec![0u32; 30],
            },
        );
        boards.insert(
            2,
            CrystalBoard {
                name: "Bảng 2".to_string(),
                items: vec![0u32; 30],
            },
        );
        Self {
            boards,
            rolls: [0, 0],
        }
    }
}

fn setting_key(profile_id: u64) -> String {
    format!("crystal_profile:{}", profile_id)
}

pub fn load_profile(db: &DbStore, profile_id: u64) -> CrystalProfile {
    db.get_setting(&setting_key(profile_id))
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<CrystalProfile>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_profile(db: &DbStore, profile_id: u64, profile: &CrystalProfile) -> Result<(), String> {
    let raw = serde_json::to_string(profile).map_err(|e| e.to_string())?;
    db.set_setting(&setting_key(profile_id), &raw)
}

/// Encodes `S1455` (board names) and `S1454` (board 30-slot details) matching `crystals.py::board_packets`.
pub fn encode_board_packets(profile: &CrystalProfile) -> Vec<Vec<u8>> {
    let mut names_w = BinWriter::new();
    let mut details_w = BinWriter::new();
    names_w.u16(profile.boards.len() as u16);
    details_w.u16(profile.boards.len() as u16);
    for (&id, b) in &profile.boards {
        names_w.u32(id).string(&b.name);
        details_w.u32(id);
        for i in 0..30 {
            details_w.u32(b.items.get(i).copied().unwrap_or(0));
        }
    }
    vec![
        sixcube::encode_sixcube_frame(S_CRYSTAL_NAMES, &names_w.finish()).unwrap(),
        sixcube::encode_sixcube_frame(S_CRYSTAL_BOARDS, &details_w.finish()).unwrap(),
    ]
}

/// Encodes `S1045` pity counters (`284 -> rolls[0] % 5`, `285 -> rolls[1] % 5`).
pub fn encode_limit_packet(profile: &CrystalProfile) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(2)
        .u32(284)
        .i32((profile.rolls[0] % 5) as i32)
        .u32(285)
        .i32((profile.rolls[1] % 5) as i32);
    sixcube::encode_sixcube_frame(sixcube::S_LIMITS, &w.finish()).unwrap()
}

/// Encodes `S1104` (`NotifySettleAward`) matching `crystals.py::award_packet(ids, kind)`.
/// `kind = 19` preserves each individual roll (for 1x / 5x craft animation cards);
/// `kind = 8` stacks duplicate IDs (for fragment exchange).
pub fn encode_settle_award(ids: &[u32], kind: u32) -> Vec<u8> {
    let entries: Vec<(u32, i32)> = if kind == 19 {
        ids.iter().map(|&id| (id, 1)).collect()
    } else {
        let mut counts: BTreeMap<u32, i32> = BTreeMap::new();
        for &id in ids {
            *counts.entry(id).or_insert(0) += 1;
        }
        counts.into_iter().collect()
    };
    let mut w = BinWriter::new();
    w.u32(kind)
        .i32(0)
        .i32(0)
        .i32(0)
        .i32(0)
        .u16(1)
        .u32(0)
        .u16(entries.len() as u16);
    for (ident, count) in entries {
        w.u32(ident).i32(count);
    }
    w.u16(0).i32(0).u16(0).u8(1).u32(0);
    sixcube::encode_sixcube_frame(S_SETTLE_AWARD, &w.finish()).unwrap()
}

fn tip_frame(mid: u16, msg: &str) -> Vec<u8> {
    let pkt = crate::account_ops::tip_packet(u32::from(mid), msg);
    sixcube::encode_sixcube_frame(pkt.mid, &pkt.body).unwrap_or_default()
}

fn roll_from_group(group: &[(u32, u64)], rng: &mut impl Rng) -> Option<u32> {
    let total: u64 = group.iter().map(|&(_, w)| w).sum();
    if total == 0 {
        return None;
    }
    let mut draw = rng.gen_range(0..total);
    for &(iid, weight) in group {
        if draw < weight {
            return Some(iid);
        }
        draw -= weight;
    }
    group.last().map(|&(iid, _)| iid)
}

fn owned_crystals_map(db: &DbStore, profile_id: u64) -> HashMap<u32, i64> {
    let mut map = HashMap::new();
    for row in db.load_bag_container(profile_id, 10) {
        *map.entry(row.template_id).or_insert(0) += i64::from(row.count.max(0));
    }
    map
}

/// Handles `C155`, `C423`, `C424`, `C425`, `C426`, `C427`, `C430`, `C560`.
pub fn handle_crystal_packet(
    db: &DbStore,
    profile_id: u64,
    msg_id: u16,
    payload: &[u8],
) -> Vec<Vec<u8>> {
    let mut r = BinReader::new(payload);
    let mut prof = load_profile(db, profile_id);
    let mut out = Vec::new();
    let catalog = CrystalCatalog::shared();

    match msg_id {
        C_CRYSTAL_LIST => {
            out.extend(encode_board_packets(&prof));
        }
        C_CRYSTAL_SYNC_SCHEME => {
            if let Ok(kind) = r.u32() {
                if kind == 20 {
                    let mut w = BinWriter::new();
                    w.u32(20).u16(0);
                    out.push(
                        sixcube::encode_sixcube_frame(S_CRYSTAL_SYNC_ACK, &w.finish()).unwrap(),
                    );
                }
            }
        }
        C_CRYSTAL_SAVE_BOARD => {
            let mut ok = false;
            let mut err_msg: Option<&str> = None;
            if let Ok(board_id) = r.u32() {
                let mut slots = Vec::with_capacity(30);
                for _ in 0..30 {
                    if let Ok(v) = r.u32() {
                        slots.push(v);
                    }
                }
                if slots.len() == 30 && prof.boards.contains_key(&board_id) {
                    // Validate ownership & slot types if catalog is loaded
                    let owned = owned_crystals_map(db, profile_id);
                    let mut need: HashMap<u32, i64> = HashMap::new();
                    let mut valid = true;
                    for (idx, &cid) in slots.iter().enumerate() {
                        if cid == 0 {
                            continue;
                        }
                        if !catalog.items.is_empty() {
                            let Some(meta) = catalog.items.get(&cid) else {
                                err_msg = Some("Tinh thể không hợp lệ.");
                                valid = false;
                                break;
                            };
                            if let Some(&slot_ty) = catalog.slots.get(&(idx + 1)) {
                                if meta.crystal_type != 0 && meta.crystal_type != slot_ty {
                                    err_msg = Some("Tinh thể không đúng loại ô.");
                                    valid = false;
                                    break;
                                }
                            }
                        }
                        *need.entry(cid).or_insert(0) += 1;
                    }
                    if valid {
                        for (cid, req_cnt) in need {
                            if owned.get(&cid).copied().unwrap_or(0) < req_cnt {
                                err_msg = Some("Không đủ tinh thể sở hữu để lưu bảng.");
                                valid = false;
                                break;
                            }
                        }
                    }
                    if valid {
                        if let Some(board) = prof.boards.get_mut(&board_id) {
                            board.items = slots;
                            if save_profile(db, profile_id, &prof).is_ok() {
                                ok = true;
                            }
                        }
                    }
                }
            }
            if let Some(msg) = err_msg {
                out.push(tip_frame(msg_id, msg));
            }
            out.extend(encode_board_packets(&prof));
            let code: u32 = if ok { 0 } else { 1 };
            out.push(
                sixcube::encode_sixcube_frame(S_CRYSTAL_SAVE_ACK, &code.to_le_bytes()).unwrap(),
            );
        }
        C_CRYSTAL_RENAME_BOARD => {
            let mut ok = false;
            if let (Ok(board_id), Ok(name)) = (r.u32(), r.string()) {
                let clean = name.trim().to_string();
                if clean.chars().count() <= 32 {
                    if let Some(board) = prof.boards.get_mut(&board_id) {
                        board.name = clean;
                        ok = save_profile(db, profile_id, &prof).is_ok();
                    } else if board_id == (prof.boards.len() as u32 + 1) && board_id <= 16 {
                        prof.boards.insert(
                            board_id,
                            CrystalBoard {
                                name: clean,
                                items: vec![0u32; 30],
                            },
                        );
                        ok = save_profile(db, profile_id, &prof).is_ok();
                    }
                }
            }
            out.extend(encode_board_packets(&prof));
            let code: u32 = if ok { 0 } else { 1 };
            out.push(
                sixcube::encode_sixcube_frame(S_CRYSTAL_RENAME_ACK, &code.to_le_bytes()).unwrap(),
            );
        }
        C_CRYSTAL_BIND_TANK => {
            if let (Ok(board_id), Ok(tank_uuid)) = (r.u32(), r.string()) {
                if prof.boards.contains_key(&board_id) {
                    if let Ok(row) =
                        db.set_tank_crystal_scheme(profile_id, &tank_uuid, board_id as u8)
                    {
                        out.push(sixcube::encode_s1151_tank_updated(&row, 0x13));
                    }
                }
            }
        }
        C_CRYSTAL_SELL => {
            let parsed = (|| -> Result<Vec<u32>, String> {
                let kind = r.u32().map_err(|_| "Yêu cầu bán tinh thể không hợp lệ.")?;
                let count = r.u16().map_err(|_| "Yêu cầu bán tinh thể không hợp lệ.")?;
                if kind != 1 || count == 0 || count > 1000 {
                    return Err("Yêu cầu bán tinh thể không hợp lệ.".to_string());
                }
                let mut ids = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    ids.push(r.u32().map_err(|_| "Yêu cầu bán tinh thể không hợp lệ.")?);
                }
                Ok(ids)
            })();
            match parsed {
                Ok(ids) => {
                    let mut selling: HashMap<u32, i64> = HashMap::new();
                    for id in ids {
                        *selling.entry(id).or_insert(0) += 1;
                    }
                    let mut reserved: HashMap<u32, i64> = HashMap::new();
                    for b in prof.boards.values() {
                        let mut bcnt: HashMap<u32, i64> = HashMap::new();
                        for &cid in &b.items {
                            if cid > 0 {
                                *bcnt.entry(cid).or_insert(0) += 1;
                            }
                        }
                        for (cid, n) in bcnt {
                            let e = reserved.entry(cid).or_insert(0);
                            if n > *e {
                                *e = n;
                            }
                        }
                    }
                    let owned = owned_crystals_map(db, profile_id);
                    let mut total_pieces: i64 = 0;
                    let mut err_msg: Option<&str> = None;
                    for (&cid, &amt) in &selling {
                        let avail = owned.get(&cid).copied().unwrap_or(0)
                            - reserved.get(&cid).copied().unwrap_or(0);
                        if avail < amt {
                            err_msg = Some("Tinh thể đang dùng trong bảng hoặc không đủ để bán.");
                            break;
                        }
                        let sell_unit =
                            catalog.items.get(&cid).map(|m| m.sell_pieces).unwrap_or(10);
                        total_pieces += sell_unit * amt;
                    }
                    if let Some(msg) = err_msg {
                        out.push(tip_frame(msg_id, msg));
                    } else {
                        let tx_res = db.with_conn_mut(|c| {
                            let mut inv = crate::py_storage::read_inventory(c, profile_id)
                                .unwrap_or_default();
                            for (&cid, &amt) in &selling {
                                crate::py_storage::remove_item(
                                    &mut inv,
                                    u64::from(cid),
                                    Some(10),
                                    amt,
                                )?;
                            }
                            if total_pieces > 0 {
                                crate::py_storage::add_item(
                                    &mut inv,
                                    CRYSTAL_PIECES_ID,
                                    3,
                                    total_pieces,
                                    "crystal-piece",
                                );
                            }
                            crate::py_storage::write_inventory(c, profile_id, &inv)?;
                            Ok(())
                        });
                        match tx_res {
                            Ok(()) => {
                                let bag3 = db.load_bag_container(profile_id, 3);
                                let bag10 = db.load_bag_container(profile_id, 10);
                                out.push(sixcube::encode_s1100_container_rows(3, &bag3));
                                out.push(sixcube::encode_s1100_container_rows(10, &bag10));
                                out.push(
                                    sixcube::encode_sixcube_frame(
                                        S_CRYSTAL_SELL_ACK,
                                        &0u32.to_le_bytes(),
                                    )
                                    .unwrap(),
                                );
                            }
                            Err(msg) => {
                                out.push(tip_frame(msg_id, &msg));
                            }
                        }
                    }
                }
                Err(msg) => {
                    out.push(tip_frame(msg_id, &msg));
                }
            }
        }
        C_CRYSTAL_ROLL => {
            let kind = r.u32().unwrap_or(0);
            let pkg = match kind {
                5 => Some((0usize, 1usize, 10i64)),
                6 => Some((0usize, 5usize, 40i64)),
                3 => Some((1usize, 1usize, 20i64)),
                4 => Some((1usize, 5usize, 90i64)),
                _ => None,
            };
            let Some((tier_idx, count, price)) = pkg else {
                out.push(tip_frame(
                    msg_id,
                    "Chỉ hỗ trợ hai gói chế tạo bằng xu khóa đã mở.",
                ));
                return out;
            };
            if catalog.drop_groups.is_empty() {
                out.push(tip_frame(
                    msg_id,
                    "Chưa tải được dữ liệu rơi tinh thể trên máy chủ.",
                ));
                return out;
            }
            let craft_res = db.with_conn_mut(|c| {
                let mut wallet = crate::py_storage::read_wallet(c, profile_id).unwrap_or([0; 6]);
                if wallet[2] < price {
                    return Err("Không đủ xu khóa để chế tạo gói này.".to_string());
                }
                let mut inv = crate::py_storage::read_inventory(c, profile_id).unwrap_or_default();
                let mut rng = rand::thread_rng();
                let mut rolled_ids = Vec::with_capacity(count);
                for _ in 0..count {
                    prof.rolls[tier_idx] = prof.rolls[tier_idx].saturating_add(1);
                    let base_gid = if tier_idx == 0 { 301u32 } else { 321u32 };
                    let gid = if prof.rolls[tier_idx] % 5 == 0 {
                        base_gid + 10
                    } else {
                        base_gid
                    };
                    let Some(group) = catalog.drop_groups.get(&gid) else {
                        return Err("Thiếu bảng tỷ lệ chế tạo tinh thể.".to_string());
                    };
                    let Some(cid) = roll_from_group(group, &mut rng) else {
                        return Err("Không thể quay tinh thể.".to_string());
                    };
                    crate::py_storage::add_item(&mut inv, u64::from(cid), 10, 1, "crystal");
                    rolled_ids.push(cid);
                }
                wallet[2] -= price;
                crate::py_storage::write_wallet(c, profile_id, wallet)?;
                crate::py_storage::write_inventory(c, profile_id, &inv)?;
                Ok((rolled_ids, wallet))
            });
            match craft_res {
                Ok((rolled_ids, w)) => {
                    let _ = save_profile(db, profile_id, &prof);
                    let bag10 = db.load_bag_container(profile_id, 10);
                    out.push(sixcube::encode_s1100_container_rows(10, &bag10));
                    let cur = CurrencyState {
                        cash: w[0],
                        golden: w[1],
                        silver: w[2],
                        honor: w[3],
                        crystal: w[4],
                        present_point: w[5],
                    };
                    out.push(sixcube::encode_s1039_currency_updated(&cur));
                    out.push(encode_limit_packet(&prof));
                    out.push(encode_settle_award(&rolled_ids, 19));
                }
                Err(msg) => {
                    out.push(tip_frame(msg_id, &msg));
                }
            }
        }
        C_CRYSTAL_EXCHANGE => {
            let parsed = (|| -> Result<Vec<(u32, i64)>, String> {
                let count = r.u16().map_err(|_| "Yêu cầu đổi tinh thể không hợp lệ.")?;
                if count == 0 || count > 100 {
                    return Err("Yêu cầu đổi tinh thể không hợp lệ.".to_string());
                }
                let mut reqs = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    let rid = r.u32().map_err(|_| "Yêu cầu đổi tinh thể không hợp lệ.")?;
                    let amt = r.u32().map_err(|_| "Yêu cầu đổi tinh thể không hợp lệ.")? as i64;
                    if !(1..=999).contains(&amt) {
                        return Err("Số lượng đổi không hợp lệ.".to_string());
                    }
                    reqs.push((rid, amt));
                }
                let coins = r.u16().unwrap_or(0);
                if coins != 0 {
                    return Err("Đổi tinh thể chỉ dùng mảnh tinh thể.".to_string());
                }
                Ok(reqs)
            })();
            match parsed {
                Ok(reqs) => {
                    let ex_res = db.with_conn_mut(|c| {
                        let mut inv =
                            crate::py_storage::read_inventory(c, profile_id).unwrap_or_default();
                        let mut granted_ids = Vec::new();
                        for (rid, amt) in reqs {
                            let Some(rec) = catalog.recipes.get(&rid) else {
                                return Err("Công thức đổi tinh thể chưa được mở.".to_string());
                            };
                            let total_cost = rec.piece_cost.saturating_mul(amt);
                            let total_out = rec.output_count.saturating_mul(amt);
                            crate::py_storage::remove_item(
                                &mut inv,
                                CRYSTAL_PIECES_ID,
                                Some(3),
                                total_cost,
                            )
                            .map_err(|_| "Không đủ Mảnh Tinh Thể để đổi.".to_string())?;
                            crate::py_storage::add_item(
                                &mut inv,
                                u64::from(rec.item_id),
                                10,
                                total_out,
                                "crystal",
                            );
                            for _ in 0..total_out {
                                granted_ids.push(rec.item_id);
                            }
                        }
                        crate::py_storage::write_inventory(c, profile_id, &inv)?;
                        Ok(granted_ids)
                    });
                    match ex_res {
                        Ok(granted_ids) => {
                            let bag3 = db.load_bag_container(profile_id, 3);
                            let bag10 = db.load_bag_container(profile_id, 10);
                            out.push(sixcube::encode_s1100_container_rows(3, &bag3));
                            out.push(sixcube::encode_s1100_container_rows(10, &bag10));
                            out.push(encode_settle_award(&granted_ids, 8));
                        }
                        Err(msg) => {
                            out.push(tip_frame(msg_id, &msg));
                        }
                    }
                }
                Err(msg) => {
                    out.push(tip_frame(msg_id, &msg));
                }
            }
        }
        _ => {}
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crystal_board_save_rename_and_wire_encoding() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_crystal_test_{}.sqlite3",
            sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("crys_user", "secret123").expect("register");

        let mut w = BinWriter::new();
        w.u32(1).string("Full Công");
        let frames =
            handle_crystal_packet(&db, sess.profile_id, C_CRYSTAL_RENAME_BOARD, &w.finish());
        assert_eq!(frames.len(), 3); // S1455, S1454, S1457

        let loaded = load_profile(&db, sess.profile_id);
        assert_eq!(loaded.boards[&1].name, "Full Công");

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn crystal_craft_sell_and_exchange_end_to_end() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_crystal_craft_test_{}.sqlite3",
            sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("crys_crafter", "secret123").expect("register");
        let pid = sess.profile_id;

        // Give 100 Xu Khóa (wallet[2])
        db.with_conn_mut(|c| {
            let mut w = crate::py_storage::read_wallet(c, pid).unwrap_or([0; 6]);
            w[2] = 100;
            crate::py_storage::write_wallet(c, pid, w)
        })
        .unwrap();

        // Craft 5x Tier 0 (kind = 6, costs 40 Xu Khóa)
        let mut w = BinWriter::new();
        w.u32(6);
        let frames = handle_crystal_packet(&db, pid, C_CRYSTAL_ROLL, &w.finish());
        assert_eq!(frames.len(), 4, "expected S1100 + S1039 + S1045 + S1104");
        let mids: Vec<u16> = frames
            .iter()
            .map(|f| u16::from_le_bytes([f[2], f[3]]))
            .collect();
        assert_eq!(
            mids,
            vec![
                1100u16,
                sixcube::S_CURRENCY_UPDATED,
                sixcube::S_LIMITS,
                S_SETTLE_AWARD
            ]
        );
        // Wallet deducted 40 Xu Khóa -> 60 left
        let after_w = db
            .with_conn(|c| Ok(crate::py_storage::read_wallet(c, pid).unwrap()))
            .unwrap();
        assert_eq!(after_w[2], 60);
        // Bag container 10 now holds 5 crystals
        let bag10 = db.load_bag_container(pid, 10);
        let total_crystals: i32 = bag10.iter().map(|i| i.count).sum();
        assert_eq!(total_crystals, 5);

        // Sell 1 rolled crystal -> grants Mảnh Tinh Thể (8000024) in container 3
        let first_cid = bag10[0].template_id;
        let mut sw = BinWriter::new();
        sw.u32(1).u16(1).u32(first_cid);
        let sell_frames = handle_crystal_packet(&db, pid, C_CRYSTAL_SELL, &sw.finish());
        let sell_mids: Vec<u16> = sell_frames
            .iter()
            .map(|f| u16::from_le_bytes([f[2], f[3]]))
            .collect();
        assert_eq!(sell_mids, vec![1100u16, 1100u16, S_CRYSTAL_SELL_ACK]);
        let bag3 = db.load_bag_container(pid, 3);
        let pieces: i32 = bag3
            .iter()
            .filter(|i| u64::from(i.template_id) == CRYSTAL_PIECES_ID)
            .map(|i| i.count)
            .sum();
        assert!(pieces >= 10, "expected >=10 crystal pieces, got {pieces}");

        // Grant extra pieces and exchange recipe 15640101 (costs 100 pieces -> crystal 5640101)
        db.with_conn_mut(|c| {
            let mut inv = crate::py_storage::read_inventory(c, pid).unwrap_or_default();
            crate::py_storage::add_item(&mut inv, CRYSTAL_PIECES_ID, 3, 200, "crystal-piece");
            crate::py_storage::write_inventory(c, pid, &inv)
        })
        .unwrap();
        let mut ew = BinWriter::new();
        ew.u16(1).u32(15640101).u32(1).u16(0);
        let ex_frames = handle_crystal_packet(&db, pid, C_CRYSTAL_EXCHANGE, &ew.finish());
        let ex_mids: Vec<u16> = ex_frames
            .iter()
            .map(|f| u16::from_le_bytes([f[2], f[3]]))
            .collect();
        assert_eq!(ex_mids, vec![1100u16, 1100u16, S_SETTLE_AWARD]);
        let bag10_after = db.load_bag_container(pid, 10);
        assert!(bag10_after.iter().any(|i| i.template_id == 5640101));

        let _ = std::fs::remove_file(&tmp);
    }
}
