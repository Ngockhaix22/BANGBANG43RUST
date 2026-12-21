//! Full PvE Campaign (Chapters 1–9: 49 normal + 44 hard stages), Stamina, Sweep,
//! and World Boss Mode (`map 40002`) backed by atomic SQLite WAL persistence.
//! Mirrors `d:\BANGBANG\server\pve_catalog.py`, `pve_stamina.py`, and `world_boss_mode.py`.

use crate::db::{CurrencyState, DbStore};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Canonical 49 solo PvE `(map_id, city_id)` pairs matching `pve_catalog.py::CITIES`.
pub const PVE_CITIES: &[(u32, u32)] = &[
    (201, 10100),
    (204, 10200),
    (205, 10300),
    (203, 10400),
    (206, 10500),
    (211, 20100),
    (212, 20200),
    (213, 20300),
    (401, 20400),
    (402, 20500),
    (403, 20600),
    (404, 30100),
    (405, 30200),
    (406, 30300),
    (301, 30400),
    (302, 30500),
    (303, 30600),
    (701, 40100),
    (702, 40200),
    (703, 40300),
    (304, 40400),
    (305, 40500),
    (306, 40600),
    (501, 50100),
    (502, 50200),
    (503, 50300),
    (504, 50400),
    (505, 50500),
    (506, 50600),
    (601, 60100),
    (602, 60200),
    (603, 60300),
    (30101, 60400),
    (30102, 60500),
    (30103, 60600),
    (31201, 70100),
    (31202, 70200),
    (31203, 70300),
    (31301, 70400),
    (31302, 70500),
    (31303, 70600),
    (31401, 80100),
    (31402, 80200),
    (31403, 80300),
    (31501, 80400),
    (31502, 80500),
    (31503, 80600),
    (31601, 90100),
    (31602, 90200),
];

fn py_map_grade(prog: &serde_json::Value, canonical_id: u32, diff: u8) -> u8 {
    let g = if diff == 1 {
        prog.get("hard_maps")
            .and_then(|m| m.get(&canonical_id.to_string()))
            .and_then(|e| e.get("best_grade"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
    } else if canonical_id == 201 {
        prog.get("best_grade").and_then(|v| v.as_u64()).unwrap_or(0)
    } else {
        prog.get("maps")
            .and_then(|m| m.get(&canonical_id.to_string()))
            .and_then(|e| e.get("best_grade"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
    };
    g.min(255) as u8
}

fn is_stage_unlocked(
    prog: &serde_json::Value,
    legacy_st: &PvePlayerState,
    canonical_id: u32,
    diff: u8,
) -> bool {
    if diff == 1 {
        if CHAPTER1_NORMAL_ONLY.contains(&canonical_id) {
            return false;
        }
        return py_map_clears(prog, canonical_id, 0)
            .max(legacy_st.stars.get(&canonical_id).copied().unwrap_or(0) as i64)
            > 0;
    }
    if canonical_id == 201 {
        return true;
    }
    if let Some(idx) = PVE_CITIES.iter().position(|&(m, _)| m == canonical_id) {
        if idx > 0 {
            let prev_map = PVE_CITIES[idx - 1].0;
            return py_map_clears(prog, prev_map, 0)
                .max(legacy_st.stars.get(&prev_map).copied().unwrap_or(0) as i64)
                > 0;
        }
    }
    false
}

fn encode_pve_cities_frame(opcode: u16, db: &DbStore, profile_id: u64) -> Vec<u8> {
    let legacy_st = load_pve_state(db, profile_id);
    let prog = db
        .with_conn(|c| Ok(load_py_pve_progress(c, profile_id)))
        .unwrap_or_else(|_| serde_json::json!({}));
    let mut w = crate::sixcube::BinWriter::new();
    w.u16(PVE_CITIES.len() as u16);
    for &(map_id, city_id) in PVE_CITIES.iter() {
        let norm_clears = py_map_clears(&prog, map_id, 0)
            .max(legacy_st.stars.get(&map_id).copied().unwrap_or(0) as i64);
        let norm_grade = {
            let g = py_map_grade(&prog, map_id, 0);
            if g > 0 {
                g
            } else if norm_clears > 0 {
                5
            } else {
                0
            }
        };
        let (hard_clears, hard_grade) = if CHAPTER1_NORMAL_ONLY.contains(&map_id) {
            (0i64, 0u8)
        } else {
            let hc = py_map_clears(&prog, map_id, 1).max(
                legacy_st
                    .stars
                    .get(&hard_clear_key(map_id))
                    .copied()
                    .unwrap_or(0) as i64,
            );
            let hg = {
                let g = py_map_grade(&prog, map_id, 1);
                if g > 0 {
                    g
                } else if hc > 0 {
                    5
                } else {
                    0
                }
            };
            (hc, hg)
        };
        let unlocked = is_stage_unlocked(&prog, &legacy_st, map_id, 0);
        let flags: u32 = (if unlocked { 15 } else { 7 })
            | (if norm_clears > 0 { 16 } else { 0 })
            | (if hard_clears > 0 { 32 } else { 0 });
        w.u32(city_id)
            .u32(flags)
            .u8(norm_grade)
            .u8(hard_grade)
            .u32(0)
            .u32(0);
    }
    crate::sixcube::encode_sixcube_frame(opcode, &w.finish()).unwrap_or_default()
}

/// Encodes native `S1303` (`pveCities`) unlock & clear state for all 49 solo PvE stages.
pub fn encode_s1303_pve_cities(db: &DbStore, profile_id: u64) -> Vec<u8> {
    encode_pve_cities_frame(1303, db, profile_id)
}

/// Encodes native `S1304` (`pveCitiesUpdate`) sent after clearing a PvE stage.
pub fn encode_s1304_pve_cities(db: &DbStore, profile_id: u64) -> Vec<u8> {
    encode_pve_cities_frame(1304, db, profile_id)
}

/// Encodes native `S1027` (`pveThew`) stamina packet.
pub fn encode_s1027_pve_thew(db: &DbStore, profile_id: u64) -> Vec<u8> {
    let st = load_pve_state(db, profile_id);
    let (thew, thew_buy, thew_vip) = db
        .with_conn(|c| {
            let stam = load_py_pve_stamina(c, profile_id);
            let t = stam
                .get("thew")
                .and_then(|v| v.as_i64())
                .unwrap_or(st.stamina as i64);
            let tb = stam.get("thew_buy").and_then(|v| v.as_i64()).unwrap_or(0);
            let tv = stam.get("thew_vip").and_then(|v| v.as_i64()).unwrap_or(0);
            Ok((t, tb, tv))
        })
        .unwrap_or((st.stamina as i64, 0, 0));
    let mut w = crate::sixcube::BinWriter::new();
    w.i32((thew as i32).clamp(0, 32767))
        .i32((thew_buy as i32).clamp(0, 32767))
        .i32((thew_vip as i32).clamp(0, 32767));
    crate::sixcube::encode_sixcube_frame(1027, &w.finish()).unwrap_or_default()
}

/// Atomic native `C78` stamina purchase (`pve_stamina.py`): 1 Xu vàng (`currency[0]`) buys +100 thể lực.
/// Returns `[S1039, S1027]` on success, or `[S1501(request_id=78, msg)]` on rejection.
pub fn buy_stamina_c78(db: &DbStore, profile_id: u64, payload: &[u8]) -> Vec<Vec<u8>> {
    const CASH_INDEX: usize = 0; // currency[0] = Xu vàng (COIN_CASH = 1)
    const PRICE: i64 = 1;
    const GAIN: i64 = 100;
    const MAX_THEW: i64 = 32767;

    let tip = |msg: &str| -> Vec<Vec<u8>> {
        let mut tw = crate::sixcube::BinWriter::new();
        tw.u32(C_PVE_STAMINA_BUY as u32)
            .i32(3997)
            .u16(1)
            .string(msg);
        vec![crate::sixcube::encode_sixcube_frame(1501, &tw.finish()).unwrap_or_default()]
    };

    if payload.len() != 10 {
        return tip("Mỗi lần mua 100 thể lực giá 1 xu vàng.");
    }
    let count = u16::from_le_bytes([payload[0], payload[1]]);
    let coin_type = u32::from_le_bytes([payload[2], payload[3], payload[4], payload[5]]);
    let price = i32::from_le_bytes([payload[6], payload[7], payload[8], payload[9]]);
    if count != 1 || coin_type != 1 || price != 1 {
        return tip("Mỗi lần mua 100 thể lực giá 1 xu vàng.");
    }

    let legacy_st = load_pve_state(db, profile_id);
    let fallback_wallet = db
        .load_profile(profile_id)
        .ok()
        .flatten()
        .map(|p| {
            [
                p.currency.cash,
                p.currency.golden,
                p.currency.silver,
                p.currency.honor,
                p.currency.crystal,
                p.currency.present_point,
            ]
        })
        .unwrap_or([0; 6]);

    let res: Result<([i64; 6], i64, i64, i64), String> = db.with_conn_mut(|c| {
        let mut wallet = crate::py_storage::read_wallet(c, profile_id).unwrap_or(fallback_wallet);
        if wallet[CASH_INDEX] < PRICE {
            return Err("Bạn không đủ 1 xu vàng để mua 100 thể lực.".to_string());
        }
        let mut stam = load_py_pve_stamina(c, profile_id);
        let thew = stam
            .get("thew")
            .and_then(|v| v.as_i64())
            .unwrap_or(legacy_st.stamina as i64)
            .clamp(0, MAX_THEW);
        let thew_buy = stam
            .get("thew_buy")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .clamp(0, MAX_THEW);
        let thew_vip = stam
            .get("thew_vip")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            .clamp(0, MAX_THEW);
        if thew > MAX_THEW - GAIN || thew_buy >= MAX_THEW {
            return Err("Thể lực đã gần giới hạn native (32767); chưa trừ xu.".to_string());
        }
        let new_thew = thew + GAIN;
        let new_thew_buy = thew_buy + 1;
        wallet[CASH_INDEX] -= PRICE;
        crate::py_storage::write_wallet(c, profile_id, wallet)?;
        stam["version"] = serde_json::json!(1);
        stam["thew"] = serde_json::json!(new_thew);
        stam["thew_buy"] = serde_json::json!(new_thew_buy);
        stam["thew_vip"] = serde_json::json!(thew_vip);
        save_py_pve_stamina(c, profile_id, &stam)?;
        Ok((wallet, new_thew, new_thew_buy, thew_vip))
    });

    match res {
        Ok((wallet, new_thew, new_thew_buy, thew_vip)) => {
            let mut st = legacy_st;
            st.stamina = new_thew as i32;
            let _ = save_pve_state(db, profile_id, &st);
            let cur = crate::db::CurrencyState {
                cash: wallet[0],
                golden: wallet[1],
                silver: wallet[2],
                honor: wallet[3],
                crystal: wallet[4],
                present_point: wallet[5],
            };
            let s1039 = crate::sixcube::encode_s1039_currency_updated(&cur);
            let mut w = crate::sixcube::BinWriter::new();
            w.i32(new_thew as i32)
                .i32(new_thew_buy as i32)
                .i32(thew_vip as i32);
            let s1027 = crate::sixcube::encode_sixcube_frame(1027, &w.finish()).unwrap_or_default();
            vec![s1039, s1027]
        }
        Err(msg) => tip(&msg),
    }
}

/// Encodes native `S1516` (`pveRecord`) empty record packet.
pub fn encode_s1516_pve_record(map_id: u32) -> Vec<u8> {
    let mut w = crate::sixcube::BinWriter::new();
    w.u32(map_id).u32(0).u32(0).u16(0).u8(0);
    crate::sixcube::encode_sixcube_frame(1516, &w.finish()).unwrap_or_default()
}

pub const C_PVE_STAMINA_BUY: u16 = 78;
pub const MAX_STAMINA: i32 = 200;
pub const STAMINA_REGEN_SECS: i64 = 300; // 1 stamina / 5 min
pub const WORLD_BOSS_MAP_ID: u32 = 40002;
pub const WORLD_BOSS_MAX_HP: i64 = 500_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PveStageDef {
    pub map_id: u32,
    pub city_id: u32,
    pub chapter: u8,
    pub name: &'static str,
    pub stamina_cost: i32,
    pub boss_hp: i32,
    pub silver_reward: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PvePlayerState {
    pub stamina: i32,
    pub updated_at: i64,
    pub stars: HashMap<u32, u8>, // map_id -> 1..3 stars
    pub clears: u32,
}

impl Default for PvePlayerState {
    fn default() -> Self {
        Self {
            stamina: MAX_STAMINA,
            updated_at: now_secs(),
            stars: HashMap::new(),
            clears: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldBossRankRow {
    pub profile_id: u64,
    pub name: String,
    pub damage: i64,
}

#[derive(Debug, Clone)]
pub struct WorldBossState {
    pub boss_name: String,
    pub map_id: u32,
    pub hp: i64,
    pub max_hp: i64,
    pub phase: u8, // 1 = Normal, 2 = Enraged (<70%), 3 = Berserk (<35%)
    pub defeated: bool,
    pub damage_by_player: HashMap<u64, (String, i64)>,
}

impl Default for WorldBossState {
    fn default() -> Self {
        Self {
            boss_name: "Kẻ Hủy Diệt (World Boss)".to_string(),
            map_id: WORLD_BOSS_MAP_ID,
            hp: WORLD_BOSS_MAX_HP,
            max_hp: WORLD_BOSS_MAX_HP,
            phase: 1,
            defeated: false,
            damage_by_player: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct WorldBossManager {
    inner: Arc<Mutex<WorldBossState>>,
}

impl Default for WorldBossManager {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldBossManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(WorldBossState::default())),
        }
    }

    pub fn status_json(&self) -> serde_json::Value {
        let st = self.inner.lock().expect("world boss mutex");
        let mut lb: Vec<WorldBossRankRow> = st
            .damage_by_player
            .iter()
            .map(|(&pid, (name, dmg))| WorldBossRankRow {
                profile_id: pid,
                name: name.clone(),
                damage: *dmg,
            })
            .collect();
        lb.sort_by(|a, b| b.damage.cmp(&a.damage));
        lb.truncate(20);
        serde_json::json!({
            "success": true,
            "bossName": st.boss_name,
            "mapId": st.map_id,
            "hp": st.hp,
            "maxHp": st.max_hp,
            "phase": st.phase,
            "defeated": st.defeated,
            "leaderboard": lb,
        })
    }

    pub fn record_attack(
        &self,
        profile_id: u64,
        player_name: &str,
        damage: i64,
    ) -> serde_json::Value {
        let mut st = self.inner.lock().expect("world boss mutex");
        let applied = damage.clamp(1, 50_000);
        if !st.defeated {
            st.hp = (st.hp - applied).max(0);
            let hp_pct = (st.hp as f64) / (st.max_hp.max(1) as f64);
            st.phase = if hp_pct <= 0.35 {
                3
            } else if hp_pct <= 0.70 {
                2
            } else {
                1
            };
            if st.hp == 0 {
                st.defeated = true;
            }
            let entry = st
                .damage_by_player
                .entry(profile_id)
                .or_insert_with(|| (player_name.to_string(), 0));
            entry.1 = entry.1.saturating_add(applied);
        }
        drop(st);
        self.status_json()
    }
}

pub fn all_stages() -> &'static [PveStageDef] {
    static STAGES: OnceLock<Vec<PveStageDef>> = OnceLock::new();
    STAGES.get_or_init(|| {
        let raw: &[(u32, u32, u8, &'static str)] = &[
            // Chapter 1
            (201, 10100, 1, "Lính đánh thuê gian ác"),
            (204, 10200, 1, "Đột kích sấm sét"),
            (205, 10300, 1, "Trận chiến quyết liệt"),
            (203, 10400, 1, "Mỏ vàng"),
            (206, 10500, 1, "Anh hùng cứu mỹ nhân"),
            // Chapter 2
            (211, 20100, 2, "Thoát khỏi trại giam"),
            (212, 20200, 2, "Nhảy vực cầu sinh"),
            (213, 20300, 2, "Thoát khỏi miệng hổ"),
            (401, 20400, 2, "Tàu ngầm đáng sợ"),
            (402, 20500, 2, "Con đường dũng sĩ"),
            (403, 20600, 2, "Nhện đấu Tank Siêu Cấp"),
            // Chapter 3
            (404, 30100, 3, "Truy kích cường địch"),
            (405, 30200, 3, "Bảo vệ cầu"),
            (406, 30300, 3, "Xe lửa cuồng bạo"),
            (301, 30400, 3, "Cuộc chiến bờ biển"),
            (302, 30500, 3, "Phá hủy đạn đạo"),
            (303, 30600, 3, "Chiến hạm trọng yếu"),
            // Chapter 4
            (701, 40100, 4, "Sân bay gặp nạn"),
            (702, 40200, 4, "Nhà ga phục kích"),
            (703, 40300, 4, "Chiến hạm cuồng phong"),
            (304, 40400, 4, "Rừng dã chiến"),
            (305, 40500, 4, "Công xưởng tank"),
            (306, 40600, 4, "Tank cuồng bạo"),
            // Chapter 5
            (501, 50100, 5, "Người ngoài hành tinh xâm lược"),
            (502, 50200, 5, "Giải cứu sinh tử"),
            (503, 50300, 5, "Thu hồi trạm không gian"),
            (504, 50400, 5, "Phản công tuyệt địa"),
            (505, 50500, 5, "Đại chiến người ngoài hành tinh"),
            (506, 50600, 5, "Trận chiến thủ lĩnh"),
            // Chapter 6
            (601, 60100, 6, "Giải cứu nữ vương"),
            (602, 60200, 6, "Thu hồi động cơ"),
            (603, 60300, 6, "Chiến binh Sith"),
            (30101, 60400, 6, "Người phán quyết"),
            (30102, 60500, 6, "Behemoth Tinh Không"),
            (30103, 60600, 6, "Bá Tước Dooku"),
            // Chapter 7
            (31201, 70100, 7, "Resident Evil"),
            (31202, 70200, 7, "Tìm kiếm bệnh dịch"),
            (31203, 70300, 7, "Lính sinh hóa"),
            (31301, 70400, 7, "Thành phố chết"),
            (31302, 70500, 7, "Red Bee"),
            (31303, 70600, 7, "Sống hay chết"),
            // Chapter 8
            (31401, 80100, 8, "Hoang mạc chết chóc"),
            (31402, 80200, 8, "Căn cứ hoang mạc"),
            (31403, 80300, 8, "Bình minh đẫm máu"),
            (31501, 80400, 8, "Trở lại thành phố"),
            (31502, 80500, 8, "Bóng ma căn cứ"),
            (31503, 80600, 8, "Nguồn gốc tận thế"),
            // Chapter 9
            (31601, 90100, 9, "Mê cung kinh hoàng"),
            (31602, 90200, 9, "Nữ thần báo thù"),
        ];
        raw.iter()
            .map(|&(map_id, city_id, chapter, name)| PveStageDef {
                map_id,
                city_id,
                chapter,
                name,
                stamina_cost: 6 + (chapter as i32) * 2,
                boss_hp: 1500 + (chapter as i32) * 1200,
                silver_reward: 600 + (chapter as i64) * 350,
            })
            .collect()
    })
}

/// Resolves both normal (49 maps) and hard-mode hero aliases (44 maps) -> `(canonical_map_id, difficulty)`.
pub fn resolve_pve_map(requested_map_id: u32) -> Result<(u32, u8), String> {
    if all_stages().iter().any(|s| s.map_id == requested_map_id) {
        return Ok((requested_map_id, 0));
    }
    let hard_to_normal: &[(u32, u32)] = &[
        (5211, 211),
        (5212, 212),
        (5213, 213),
        (5401, 401),
        (5402, 402),
        (5403, 403),
        (5404, 404),
        (5405, 405),
        (5406, 406),
        (5301, 301),
        (5302, 302),
        (5303, 303),
        (5701, 701),
        (5702, 702),
        (5703, 703),
        (5304, 304),
        (5305, 305),
        (5306, 306),
        (5501, 501),
        (5502, 502),
        (5503, 503),
        (5504, 504),
        (5505, 505),
        (5506, 506),
        (5601, 601),
        (5602, 602),
        (5603, 603),
        (31101, 30101),
        (31102, 30102),
        (31103, 30103),
        (32201, 31201),
        (32202, 31202),
        (32203, 31203),
        (32301, 31301),
        (32302, 31302),
        (32303, 31303),
        (32401, 31401),
        (32402, 31402),
        (32403, 31403),
        (32501, 31501),
        (32502, 31502),
        (32503, 31503),
        (32601, 31601),
        (32602, 31602),
    ];
    if let Some(&(_, normal)) = hard_to_normal.iter().find(|&&(h, _)| h == requested_map_id) {
        return Ok((normal, 1));
    }
    Err("Màn PvE chưa được hỗ trợ; chỉ mở 49 màn thường và 44 màn khó đơn.".to_string())
}

fn pve_key(profile_id: u64) -> String {
    format!("pve_state:{}", profile_id)
}

pub fn load_pve_state(db: &DbStore, profile_id: u64) -> PvePlayerState {
    let mut st = db
        .get_setting(&pve_key(profile_id))
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<PvePlayerState>(&raw).ok())
        .unwrap_or_default();
    let now = now_secs();
    if st.stamina < MAX_STAMINA && now > st.updated_at {
        let gained = ((now - st.updated_at) / STAMINA_REGEN_SECS) as i32;
        if gained > 0 {
            st.stamina = (st.stamina + gained).min(MAX_STAMINA);
            st.updated_at = now;
        }
    }
    st
}

pub fn save_pve_state(db: &DbStore, profile_id: u64, st: &PvePlayerState) -> Result<(), String> {
    let raw = serde_json::to_string(st).map_err(|e| e.to_string())?;
    db.set_setting(&pve_key(profile_id), &raw)
}

/// Atomic PvE stage sweep: verifies stamina, deducts stamina, grants silver reward into `worlds.state`.
pub fn sweep_stage(
    db: &DbStore,
    profile_id: u64,
    requested_map_id: u32,
    times: u32,
) -> Result<(PvePlayerState, i64, CurrencyState), String> {
    let (canonical_id, difficulty) = resolve_pve_map(requested_map_id)?;
    let stage = all_stages()
        .iter()
        .find(|s| s.map_id == canonical_id)
        .ok_or_else(|| "Không tìm thấy màn PvE.".to_string())?;
    let count = times.clamp(1, 10) as i32;
    let total_stamina = stage.stamina_cost * count;
    let mut st = load_pve_state(db, profile_id);
    if st.stamina < total_stamina {
        return Err(format!(
            "Không đủ Thể Lực để quét (cần {}, hiện có {}).",
            total_stamina, st.stamina
        ));
    }
    st.stamina -= total_stamina;
    st.updated_at = now_secs();
    st.clears = st.clears.saturating_add(count as u32);
    st.stars.entry(canonical_id).or_insert(3);

    let mult = if difficulty == 1 { 2 } else { 1 };
    let silver_gain = stage.silver_reward * (count as i64) * mult;
    save_pve_state(db, profile_id, &st)?;

    // Grant silver reward atomically into worlds.state
    let cur = db.with_conn_mut(|conn| {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let state_str: String = tx
            .query_row(
                "SELECT state FROM worlds WHERE profile_id = ?1",
                rusqlite::params![profile_id as i64],
                |r| r.get(0),
            )
            .map_err(|_| "Không tìm thấy hồ sơ nhân vật.".to_string())?;
        let mut v: serde_json::Value =
            serde_json::from_str(&state_str).unwrap_or_else(|_| serde_json::json!({}));
        let cur_obj = v
            .as_object_mut()
            .unwrap()
            .entry("currency")
            .or_insert_with(|| serde_json::json!({ "cash": 0, "golden": 0, "silver": 0 }));
        let prev_silver = cur_obj.get("silver").and_then(|x| x.as_i64()).unwrap_or(0);
        cur_obj.as_object_mut().unwrap().insert(
            "silver".to_string(),
            serde_json::json!(prev_silver.saturating_add(silver_gain)),
        );
        let out_cur = CurrencyState {
            cash: cur_obj.get("cash").and_then(|x| x.as_i64()).unwrap_or(0),
            golden: cur_obj.get("golden").and_then(|x| x.as_i64()).unwrap_or(0),
            silver: cur_obj.get("silver").and_then(|x| x.as_i64()).unwrap_or(0),
            honor: cur_obj.get("honor").and_then(|x| x.as_i64()).unwrap_or(0),
            crystal: cur_obj.get("crystal").and_then(|x| x.as_i64()).unwrap_or(0),
            present_point: cur_obj
                .get("present_point")
                .and_then(|x| x.as_i64())
                .unwrap_or(0),
        };
        tx.execute(
            "UPDATE worlds SET state = ?1 WHERE profile_id = ?2",
            rusqlite::params![v.to_string(), profile_id as i64],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(out_cur)
    })?;

    Ok((st, silver_gain, cur))
}

const SWEEP_TICKET_ID: u64 = 8000006;
const DOUBLE_EXP_IDS: [u64; 4] = [2300001, 2300002, 2300003, 2300004];
const CHAPTER1_NORMAL_ONLY: [u32; 5] = [201, 204, 205, 203, 206];
const SWEEP_DROPS: [(u64, &str, i64); 7] = [
    (3700002, "Chip Siêu Dẫn No.2", 2),
    (3800001, "Tinh Thể Siêu Năng lv1", 1),
    (3800002, "Tinh Thể Siêu Năng lv2", 1),
    (4400001, "Hạt Nhân Vạn Năng No.1", 1),
    (4400002, "Hạt Nhân Vạn Năng No.2", 1),
    (3900002, "Nano Đông Lạnh No.2", 1),
    (4000001, "Máy Lưu Trữ Thông Tin", 1),
];

fn hard_clear_key(canonical_id: u32) -> u32 {
    canonical_id.saturating_add(100_000)
}

fn load_py_pve_stamina(conn: &rusqlite::Connection, profile_id: u64) -> serde_json::Value {
    let key = crate::py_storage::setting_key(profile_id, "pve_stamina");
    conn.query_row(
        "SELECT value FROM settings WHERE name=?1",
        rusqlite::params![key],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
    .filter(|v| v.is_object())
    .unwrap_or_else(
        || serde_json::json!({ "version": 1, "thew": MAX_STAMINA, "thew_buy": 0, "thew_vip": 0 }),
    )
}

fn save_py_pve_stamina(
    conn: &rusqlite::Connection,
    profile_id: u64,
    val: &serde_json::Value,
) -> Result<(), String> {
    let key = crate::py_storage::setting_key(profile_id, "pve_stamina");
    conn.execute(
        "INSERT INTO settings(name, value) VALUES(?1, ?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        rusqlite::params![key, val.to_string()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn load_py_pve_progress(conn: &rusqlite::Connection, profile_id: u64) -> serde_json::Value {
    let key = crate::py_storage::setting_key(profile_id, "pve_progress");
    let mut v = conn
        .query_row(
            "SELECT value FROM settings WHERE name=?1",
            rusqlite::params![key],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({ "clears": 0, "last_run": "", "pending": 0 }));
    if let Some(o) = v.as_object_mut() {
        o.entry("clears").or_insert_with(|| serde_json::json!(0));
        o.entry("best_grade")
            .or_insert_with(|| serde_json::json!(0));
        o.entry("maps").or_insert_with(|| serde_json::json!({}));
        o.entry("hard_maps")
            .or_insert_with(|| serde_json::json!({}));
    }
    v
}

fn save_py_pve_progress(
    conn: &rusqlite::Connection,
    profile_id: u64,
    val: &serde_json::Value,
) -> Result<(), String> {
    let key = crate::py_storage::setting_key(profile_id, "pve_progress");
    conn.execute(
        "INSERT INTO settings(name, value) VALUES(?1, ?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        rusqlite::params![key, val.to_string()],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

fn py_map_clears(prog: &serde_json::Value, canonical_id: u32, diff: u8) -> i64 {
    if diff == 1 {
        prog.get("hard_maps")
            .and_then(|m| m.get(&canonical_id.to_string()))
            .and_then(|e| e.get("clears"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
    } else if canonical_id == 201 {
        prog.get("clears").and_then(|v| v.as_i64()).unwrap_or(0)
    } else {
        prog.get("maps")
            .and_then(|m| m.get(&canonical_id.to_string()))
            .and_then(|e| e.get("clears"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Default)]
pub struct PveClearReceipt {
    pub canonical_id: u32,
    pub difficulty: u8,
    pub silver_gained: i64,
    pub items_granted: Vec<(u64, i64)>,
    pub second_pet_granted: bool,
    pub already_granted: bool,
}

/// Atomically persists a won PvE map run (`pve_progress.complete` + `deliver` parity):
/// idempotent per `(profile_id, match_uuid)`, marks the stage cleared (unlocking next stage & sweep),
/// grants `REWARD_V3` materials into container 3 (+ Hard bonus), grants first-clear map 201 second pet
/// `4300000` into container 5, and credits PvE Silver (8,000 Normal / 12,000 Hard) to `py_storage` wallet.
pub fn complete_pve_match_win(
    db: &DbStore,
    profile_id: u64,
    map_id: u32,
    difficulty: u8,
    match_uuid: &str,
) -> Result<PveClearReceipt, String> {
    let (canonical_id, resolved_diff) = resolve_pve_map(map_id)?;
    let diff = if difficulty == 1 || resolved_diff == 1 {
        1u8
    } else {
        0u8
    };
    let silver_gained: i64 = if diff == 1 { 12_000 } else { 8_000 };

    let receipt = db.with_conn_mut(|c| {
        let tx = c.transaction().map_err(|e| e.to_string())?;
        // 1. Idempotency receipt per (profile_id, match_uuid)
        if !match_uuid.is_empty() {
            let rkey = format!("pve_run_receipt:{}:{}", profile_id, match_uuid);
            let inserted = tx
                .execute(
                    "INSERT OR IGNORE INTO settings(name, value) VALUES(?1, '1')",
                    rusqlite::params![&rkey],
                )
                .map_err(|e| e.to_string())?;
            if inserted == 0 {
                return Ok(PveClearReceipt {
                    canonical_id,
                    difficulty: diff,
                    silver_gained: 0,
                    items_granted: Vec::new(),
                    second_pet_granted: false,
                    already_granted: true,
                });
            }
        }

        // 2. Update py_storage pve_progress (clears, best_grade, second_pet_earned)
        let mut prog = load_py_pve_progress(&tx, profile_id);
        let cur_clears = py_map_clears(&prog, canonical_id, diff) + 1;
        if diff == 1 {
            if let Some(hm) = prog.get_mut("hard_maps").and_then(|v| v.as_object_mut()) {
                let entry = hm
                    .entry(canonical_id.to_string())
                    .or_insert_with(|| serde_json::json!({ "clears": 0, "best_grade": 7 }));
                entry["clears"] = serde_json::json!(cur_clears);
                let prev_g = entry
                    .get("best_grade")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                entry["best_grade"] = serde_json::json!(prev_g.max(7));
            }
        } else if canonical_id == 201 {
            prog["clears"] = serde_json::json!(cur_clears);
            let prev_g = prog.get("best_grade").and_then(|v| v.as_i64()).unwrap_or(0);
            prog["best_grade"] = serde_json::json!(prev_g.max(7));
        } else if let Some(mm) = prog.get_mut("maps").and_then(|v| v.as_object_mut()) {
            let entry = mm
                .entry(canonical_id.to_string())
                .or_insert_with(|| serde_json::json!({ "clears": 0, "best_grade": 7 }));
            entry["clears"] = serde_json::json!(cur_clears);
            let prev_g = entry
                .get("best_grade")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            entry["best_grade"] = serde_json::json!(prev_g.max(7));
        }
        if !match_uuid.is_empty() {
            prog["last_run"] = serde_json::json!(match_uuid);
        }

        let grant_second_pet = canonical_id == 201
            && !prog
                .get("second_pet_earned")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
        if grant_second_pet {
            prog["second_pet_earned"] = serde_json::json!(true);
        }
        save_py_pve_progress(&tx, profile_id, &prog)?;

        // 3. Grant REWARD_V3 items into container 3 (+ Hard bonus on 3700002 & 4000001)
        let mut items_granted = Vec::new();
        for &(iid, _name, base_qty) in &SWEEP_DROPS {
            let bonus = if diff == 1 && (iid == 3700002 || iid == 4000001) {
                1
            } else {
                0
            };
            let qty = base_qty + bonus;
            crate::py_storage::add_item_to_container(&tx, profile_id, 3, iid, qty)?;
            items_granted.push((iid, qty));
        }

        // 4. Grant first-clear map 201 second pet (4300000) into container 5
        if grant_second_pet {
            let mut inv = crate::py_storage::read_inventory(&tx, profile_id).unwrap_or_default();
            crate::gacha::add_booster_to_py_inv(&mut inv, 4_300_000, 1);
            crate::py_storage::write_inventory(&tx, profile_id, &inv)?;
            items_granted.push((4_300_000, 1));
        }

        // 5. Credit PvE Silver into py_storage wallet (index 1 = golden/Bạc)
        let mut cur = crate::py_storage::read_wallet(&tx, profile_id).unwrap_or([0; 6]);
        cur[1] = cur[1].saturating_add(silver_gained);
        crate::py_storage::write_wallet(&tx, profile_id, cur)?;

        tx.commit().map_err(|e| e.to_string())?;
        Ok(PveClearReceipt {
            canonical_id,
            difficulty: diff,
            silver_gained,
            items_granted,
            second_pet_granted: grant_second_pet,
            already_granted: false,
        })
    })?;

    if !receipt.already_granted {
        let mut st = load_pve_state(db, profile_id);
        st.clears = st.clears.saturating_add(1);
        let key = if diff == 1 {
            hard_clear_key(canonical_id)
        } else {
            canonical_id
        };
        st.stars.entry(key).or_insert(3);
        st.updated_at = now_secs();
        let _ = save_pve_state(db, profile_id, &st);
    }

    Ok(receipt)
}

pub fn mark_stage_cleared(
    db: &DbStore,
    profile_id: u64,
    map_id: u32,
    difficulty: u8,
) -> Result<(), String> {
    let (canonical_id, resolved_diff) = resolve_pve_map(map_id)?;
    let diff = if difficulty == 1 || resolved_diff == 1 {
        1
    } else {
        0
    };
    let mut st = load_pve_state(db, profile_id);
    st.clears = st.clears.saturating_add(1);
    let key = if diff == 1 {
        hard_clear_key(canonical_id)
    } else {
        canonical_id
    };
    st.stars.entry(key).or_insert(3);
    st.updated_at = now_secs();
    save_pve_state(db, profile_id, &st)?;
    let _ = db.with_conn_mut(|c| {
        let mut prog = load_py_pve_progress(c, profile_id);
        let cur = py_map_clears(&prog, canonical_id, diff) + 1;
        if diff == 1 {
            if let Some(hm) = prog.get_mut("hard_maps").and_then(|v| v.as_object_mut()) {
                let entry = hm
                    .entry(canonical_id.to_string())
                    .or_insert_with(|| serde_json::json!({ "clears": 0, "best_grade": 3 }));
                entry["clears"] = serde_json::json!(cur);
            }
        } else if canonical_id == 201 {
            prog["clears"] = serde_json::json!(cur);
        } else if let Some(mm) = prog.get_mut("maps").and_then(|v| v.as_object_mut()) {
            let entry = mm
                .entry(canonical_id.to_string())
                .or_insert_with(|| serde_json::json!({ "clears": 0, "best_grade": 3 }));
            entry["clears"] = serde_json::json!(cur);
        }
        save_py_pve_progress(c, profile_id, &prog)
    });
    Ok(())
}

/// Port of `progression_extras.pve_sweep_status`.
pub fn sweep_status(db: &DbStore, profile_id: u64) -> serde_json::Value {
    let st = load_pve_state(db, profile_id);
    db.with_conn(|c| {
        let stam = load_py_pve_stamina(c, profile_id);
        let prog = load_py_pve_progress(c, profile_id);
        let thew = stam
            .get("thew")
            .and_then(|v| v.as_i64())
            .unwrap_or(st.stamina as i64);
        let tickets = crate::progression::count_item(c, profile_id, SWEEP_TICKET_ID);
        let x2_cards: i64 = DOUBLE_EXP_IDS
            .iter()
            .map(|&iid| crate::progression::count_item(c, profile_id, iid))
            .sum();
        let mut cleared_maps: Vec<String> = Vec::new();
        for s in all_stages() {
            let norm_clears = py_map_clears(&prog, s.map_id, 0)
                .max(st.stars.get(&s.map_id).copied().unwrap_or(0) as i64);
            if norm_clears > 0 {
                cleared_maps.push(format!("{}:0", s.map_id));
            }
            if !CHAPTER1_NORMAL_ONLY.contains(&s.map_id) {
                let hard_clears = py_map_clears(&prog, s.map_id, 1).max(
                    st.stars
                        .get(&hard_clear_key(s.map_id))
                        .copied()
                        .unwrap_or(0) as i64,
                );
                if hard_clears > 0 {
                    cleared_maps.push(format!("{}:1", s.map_id));
                }
            }
        }
        Ok(serde_json::json!({
            "success": true,
            "tickets": tickets,
            "thew": thew,
            "stamina_normal": 10,
            "stamina_hard": 15,
            "x2_cards": x2_cards,
            "cleared_maps": cleared_maps,
        }))
    })
    .unwrap_or_else(|e| serde_json::json!({ "success": false, "message": e }))
}

/// Port of `progression_extras.pve_sweep` (atomic Vé Quét + Thể lực + REWARD_V3 + Hard bonus + Silver + x2 EXP + quest progress).
pub fn sweep_stage_v2(
    db: &DbStore,
    profile_id: u64,
    requested_map_id: u32,
    difficulty_str: &str,
    times: u32,
) -> serde_json::Value {
    let (canonical_id, resolved_diff) = match resolve_pve_map(requested_map_id) {
        Ok(v) => v,
        Err(e) => return serde_json::json!({ "success": false, "message": e }),
    };
    let diff = if resolved_diff == 1
        || matches!(
            difficulty_str.to_ascii_lowercase().as_str(),
            "1" | "hard" | "true"
        ) {
        1u8
    } else {
        0u8
    };
    let Some(stage) = all_stages().iter().find(|s| s.map_id == canonical_id) else {
        return serde_json::json!({ "success": false, "message": "Mã bản đồ Phó Bản không hợp lệ." });
    };
    if diff == 1 && CHAPTER1_NORMAL_ONLY.contains(&canonical_id) {
        return serde_json::json!({ "success": false, "message": "Màn Phó Bản này chỉ hỗ trợ độ khó Thường." });
    }
    let count = times.clamp(1, 10) as i64;
    let legacy_st = load_pve_state(db, profile_id);

    let res = db.with_conn_mut(|c| {
        let mut prog = load_py_pve_progress(c, profile_id);
        let clear_key = if diff == 1 { hard_clear_key(canonical_id) } else { canonical_id };
        let stage_clears = py_map_clears(&prog, canonical_id, diff)
            .max(legacy_st.stars.get(&clear_key).copied().unwrap_or(0) as i64);
        let tickets = crate::progression::count_item(c, profile_id, SWEEP_TICKET_ID);
        let mut stam = load_py_pve_stamina(c, profile_id);
        let thew = stam.get("thew").and_then(|v| v.as_i64()).unwrap_or(legacy_st.stamina as i64);
        if !is_stage_unlocked(&prog, &legacy_st, canonical_id, diff) {
            return Ok(serde_json::json!({
                "success": false,
                "message": "Màn Phó Bản này chưa được mở khóa!",
                "thew": thew,
                "tickets": tickets,
            }));
        }
        if stage_clears <= 0 {
            let diff_label = if diff == 1 { "Khó" } else { "Thường" };
            return Ok(serde_json::json!({
                "success": false,
                "message": format!("Bạn cần hoàn thành màn Phó Bản này ({}) ít nhất 1 lần trước khi Càn Quét!", diff_label),
                "thew": thew,
                "tickets": tickets,
            }));
        }
        let stamina_per = if diff == 1 { 15 } else { 10 };
        let stamina_cost = stamina_per * count;
        if thew < stamina_cost {
            return Ok(serde_json::json!({
                "success": false,
                "message": format!("Không đủ Thể lực để càn quét {} lần (cần {}, hiện có {}). Hãy mua thêm Thể lực!", count, stamina_cost, thew),
                "thew": thew,
                "tickets": tickets,
            }));
        }
        if tickets < count {
            return Ok(serde_json::json!({
                "success": false,
                "message": format!("Không đủ Vé Quét Phó Bản (cần {}, hiện có {}). Hãy mua thêm trong Cửa Hàng!", count, tickets),
                "thew": thew,
                "tickets": tickets,
            }));
        }
        if !crate::progression::consume_item(c, profile_id, SWEEP_TICKET_ID, count)? {
            return Ok(serde_json::json!({ "success": false, "message": "Không đủ Vé Quét Phó Bản." }));
        }
        let new_thew = thew - stamina_cost;
        stam["thew"] = serde_json::json!(new_thew);
        save_py_pve_stamina(c, profile_id, &stam)?;

        // Grant REWARD_V3 * count (+ bonus 3700002 & 4000001 on Hard)
        let mut items_out = Vec::new();
        for &(iid, name, base_qty) in &SWEEP_DROPS {
            let bonus = if diff == 1 && (iid == 3700002 || iid == 4000001) { count } else { 0 };
            let qty = base_qty * count + bonus;
            let _ = crate::progression::grant_item(c, profile_id, iid, qty);
            items_out.push(serde_json::json!({
                "id": iid,
                "itemId": iid,
                "name": name,
                "qty": qty,
                "count": qty,
                "icon": "./assets_fvn/items/icon_zhushou_jingyan02.webp",
            }));
        }

        let x2_active = DOUBLE_EXP_IDS.iter().any(|&iid| crate::progression::count_item(c, profile_id, iid) > 0);
        let exp_mult: i64 = if x2_active { 2 } else { 1 };
        let exp_gained = count * (if diff == 1 { 800 } else { 500 }) * exp_mult;
        let silver_gained = count * (if diff == 1 { 12000 } else { 8000 });

        // Credit Silver to authoritative py_storage wallet (index 1 = golden/silver)
        let mut cur = crate::py_storage::read_wallet(c, profile_id).unwrap_or([0; 6]);
        cur[1] = cur[1].saturating_add(silver_gained);
        crate::py_storage::write_wallet(c, profile_id, cur)?;

        // Credit Character EXP with proper level-up rollover via CharLevelTemplate_table
        let exp_info = crate::match_rewards::apply_character_exp(c, profile_id, exp_gained)
            .unwrap_or_else(|_| serde_json::json!({}));

        // Update PvE clear counters & daily/weekly PvE quest progress
        let new_clears = stage_clears + count;
        if diff == 1 {
            if let Some(hm) = prog.get_mut("hard_maps").and_then(|v| v.as_object_mut()) {
                let entry = hm.entry(canonical_id.to_string()).or_insert_with(|| serde_json::json!({ "clears": 0, "best_grade": 3 }));
                entry["clears"] = serde_json::json!(new_clears);
            }
        } else if canonical_id == 201 {
            prog["clears"] = serde_json::json!(new_clears);
        } else if let Some(mm) = prog.get_mut("maps").and_then(|v| v.as_object_mut()) {
            let entry = mm.entry(canonical_id.to_string()).or_insert_with(|| serde_json::json!({ "clears": 0, "best_grade": 3 }));
            entry["clears"] = serde_json::json!(new_clears);
        }
        let _ = save_py_pve_progress(c, profile_id, &prog);

        for _ in 0..count {
            let _ = crate::progression::record_match_progress(c, profile_id, "pve", "win", 6, 6000, 0);
        }

        let tickets_after = crate::progression::count_item(c, profile_id, SWEEP_TICKET_ID);
        Ok(serde_json::json!({
            "success": true,
            "map_id": canonical_id,
            "mapId": canonical_id,
            "map_name": stage.name,
            "difficulty": if diff == 1 { "hard" } else { "normal" },
            "count": count,
            "stamina_spent": stamina_cost,
            "thew": new_thew,
            "stamina": new_thew,
            "tickets_remaining": tickets_after,
            "silver_gained": silver_gained,
            "silverGained": silver_gained,
            "exp_gained": exp_gained,
            "expGained": exp_gained,
            "new_level": exp_info["newLevel"],
            "newLevel": exp_info["newLevel"],
            "new_exp": exp_info["newExp"],
            "newExp": exp_info["newExp"],
            "leveled_up": exp_info["leveledUp"],
            "leveledUp": exp_info["leveledUp"],
            "exp_multiplier": exp_mult,
            "x2Active": x2_active,
            "currency": { "cash": cur[0], "silver": cur[1], "gift": cur[2] },
            "items": items_out,
            "message": format!("Càn quét thành công {} lần {}!", count, stage.name),
        }))
    });

    // Keep legacy PvePlayerState in sync
    if let Ok(ref v) = res {
        if v.get("success").and_then(|x| x.as_bool()) == Some(true) {
            let mut st = legacy_st;
            st.stamina = v["thew"].as_i64().unwrap_or(st.stamina as i64) as i32;
            st.clears = st.clears.saturating_add(count as u32);
            st.updated_at = now_secs();
            let _ = save_pve_state(db, profile_id, &st);
        }
    }

    res.unwrap_or_else(|e| serde_json::json!({ "success": false, "message": e }))
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pve_catalog_49_normal_44_hard_sweep_and_world_boss() {
        assert_eq!(all_stages().len(), 49);
        assert_eq!(resolve_pve_map(201).unwrap(), (201, 0));
        assert_eq!(resolve_pve_map(5211).unwrap(), (211, 1));
        assert_eq!(resolve_pve_map(32602).unwrap(), (31602, 1));
        assert!(resolve_pve_map(999999).is_err());

        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_pve_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("pve_hero", "secret123").expect("register");

        let (st, silver_gain, cur) =
            sweep_stage(&db, sess.profile_id, 5211, 2).expect("sweep hard 211");
        assert!(st.stamina < MAX_STAMINA);
        assert_eq!(st.clears, 2);
        assert!(silver_gain > 0);
        assert_eq!(cur.silver, 10000 + silver_gain);

        let wb = WorldBossManager::new();
        let after = wb.record_attack(sess.profile_id, "pve_hero", 40_000);
        assert_eq!(after["hp"].as_i64().unwrap(), WORLD_BOSS_MAX_HP - 40_000);
        assert_eq!(after["leaderboard"][0]["name"], "pve_hero");

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn pve_sweep_v2_matches_python_test_pve_sweep() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_pve_sweep_v2_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("sweep_hero", "secret123").expect("register");
        let pid = sess.profile_id;

        // Seed 2 tickets (8000006), 1 x2 EXP card (2300002), 25 stamina, and 1 clear on map 201
        mark_stage_cleared(&db, pid, 201, 0).expect("mark clear");
        db.with_conn_mut(|c| {
            save_py_pve_stamina(
                c,
                pid,
                &serde_json::json!({ "version": 1, "thew": 25, "thew_buy": 0, "thew_vip": 0 }),
            )?;
            crate::progression::grant_item(c, pid, SWEEP_TICKET_ID, 2)?;
            crate::progression::grant_item(c, pid, 2300002, 1)?;
            Ok(())
        })
        .expect("seed");

        // 1. Sweep map 201 normal x1 -> deducts 1 ticket & 10 stamina, +8000 silver, +1000 exp (x2)
        let res1 = sweep_stage_v2(&db, pid, 201, "normal", 1);
        assert_eq!(res1["success"], true, "sweep 1 failed: {}", res1);
        assert_eq!(res1["thew"], 15);
        assert_eq!(res1["tickets_remaining"], 1);
        assert_eq!(res1["exp_multiplier"], 2);
        assert_eq!(res1["exp_gained"], 1000);
        assert_eq!(res1["silver_gained"], 8000);

        // 2. Sweep x2 with only 15 stamina -> rejected for insufficient stamina
        let res_no_stam = sweep_stage_v2(&db, pid, 201, "normal", 2);
        assert_eq!(res_no_stam["success"], false);
        assert!(res_no_stam["message"]
            .as_str()
            .unwrap_or("")
            .contains("Thể lực"));

        // 3. Chapter 1 hard mode -> rejected
        let res_ch1_hard = sweep_stage_v2(&db, pid, 204, "hard", 1);
        assert_eq!(res_ch1_hard["success"], false);

        // 3b. Uncleared normal stage (204, unlocked after 201 clear, but 0 clears itself) -> rejected
        let res_uncleared = sweep_stage_v2(&db, pid, 204, "normal", 1);
        assert_eq!(res_uncleared["success"], false);
        assert!(res_uncleared["message"]
            .as_str()
            .unwrap_or("")
            .contains("hoàn thành"));

        // 3c. Locked stage (205, prev stage 204 not cleared) -> rejected
        let res_locked = sweep_stage_v2(&db, pid, 205, "normal", 1);
        assert_eq!(res_locked["success"], false);
        assert!(res_locked["message"]
            .as_str()
            .unwrap_or("")
            .contains("mở khóa"));

        // 4. Consume remaining ticket -> rejected for insufficient tickets
        db.with_conn_mut(|c| {
            crate::progression::consume_item(c, pid, SWEEP_TICKET_ID, 1)?;
            Ok(())
        })
        .expect("consume");
        let res_no_tix = sweep_stage_v2(&db, pid, 201, "normal", 1);
        assert_eq!(res_no_tix["success"], false);
        assert!(res_no_tix["message"]
            .as_str()
            .unwrap_or("")
            .contains("Vé Quét"));

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn complete_pve_match_win_grants_items_silver_second_pet_and_is_idempotent() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_pve_win_rewards_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("pve_winner", "secret123").expect("register");
        let pid = sess.profile_id;

        let wallet_before = db
            .with_conn(|c| Ok(crate::py_storage::read_wallet(c, pid).unwrap_or([0; 6])))
            .expect("wallet before");
        let chip_before: i32 = db
            .load_bag_container(pid, 3)
            .iter()
            .filter(|i| i.template_id == 3700002)
            .map(|i| i.count)
            .sum();

        // First clear of map 201 -> grants REWARD_V3 + 8,000 silver + second pet 4300000
        let r1 = complete_pve_match_win(&db, pid, 201, 0, "pve-run-uuid-001").expect("clear 1");
        assert!(!r1.already_granted);
        assert_eq!(r1.silver_gained, 8_000);
        assert!(r1.second_pet_granted);
        assert!(r1
            .items_granted
            .iter()
            .any(|&(id, q)| id == 3700002 && q == 2));
        assert!(r1
            .items_granted
            .iter()
            .any(|&(id, q)| id == 4000001 && q == 1));
        assert!(r1
            .items_granted
            .iter()
            .any(|&(id, q)| id == 4300000 && q == 1));

        let wallet_after1 = db
            .with_conn(|c| Ok(crate::py_storage::read_wallet(c, pid).unwrap_or([0; 6])))
            .expect("wallet after 1");
        assert_eq!(wallet_after1[1], wallet_before[1] + 8_000);
        let chip_after1: i32 = db
            .load_bag_container(pid, 3)
            .iter()
            .filter(|i| i.template_id == 3700002)
            .map(|i| i.count)
            .sum();
        assert_eq!(chip_after1, chip_before + 2);
        let pet_bag: Vec<_> = db
            .load_bag_container(pid, 5)
            .into_iter()
            .filter(|i| i.template_id == 4300000)
            .collect();
        assert!(
            !pet_bag.is_empty(),
            "first clear of 201 must grant pet 4300000 in container 5"
        );

        // Replaying the exact same match_uuid must be idempotent (no duplicate grants)
        let r_dup = complete_pve_match_win(&db, pid, 201, 0, "pve-run-uuid-001").expect("dup");
        assert!(r_dup.already_granted);
        assert_eq!(r_dup.silver_gained, 0);
        let wallet_after_dup = db
            .with_conn(|c| Ok(crate::py_storage::read_wallet(c, pid).unwrap_or([0; 6])))
            .expect("wallet after dup");
        assert_eq!(wallet_after_dup[1], wallet_after1[1]);

        // Second distinct clear (Hard map 5211) -> 12,000 silver + Hard bonus (+3 of 3700002)
        let r2 = complete_pve_match_win(&db, pid, 5211, 1, "pve-run-uuid-002").expect("hard clear");
        assert!(!r2.already_granted);
        assert_eq!(r2.silver_gained, 12_000);
        assert!(!r2.second_pet_granted);
        let chip_after2: i32 = db
            .load_bag_container(pid, 3)
            .iter()
            .filter(|i| i.template_id == 3700002)
            .map(|i| i.count)
            .sum();
        assert_eq!(chip_after2, chip_after1 + 3);

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn buy_stamina_c78_deducts_cash_and_grants_100_thew_atomically() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_pve_buy_stamina_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("pve_stamina_tester", "secret123").expect("register");
        let pid = sess.profile_id;

        db.with_conn_mut(|c| {
            crate::py_storage::write_wallet(c, pid, [5, 0, 1000, 0, 0, 0])?;
            save_py_pve_stamina(
                c,
                pid,
                &serde_json::json!({ "version": 1, "thew": 40, "thew_buy": 0, "thew_vip": 0 }),
            )?;
            Ok(())
        })
        .expect("seed wallet + stamina");

        let mut payload = Vec::new();
        payload.extend_from_slice(&1u16.to_le_bytes());
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&1i32.to_le_bytes());

        let frames = buy_stamina_c78(&db, pid, &payload);
        assert_eq!(frames.len(), 2, "must emit S1039 + S1027");
        let wallet = db
            .with_conn(|c| Ok(crate::py_storage::read_wallet(c, pid).unwrap_or([0; 6])))
            .expect("wallet");
        assert_eq!(wallet[0], 4, "must deduct 1 Xu vàng");
        let stam = db
            .with_conn(|c| Ok(load_py_pve_stamina(c, pid)))
            .expect("stamina");
        assert_eq!(stam["thew"].as_i64(), Some(140));
        assert_eq!(stam["thew_buy"].as_i64(), Some(1));

        // Insufficient cash must reject with S1501 and not modify stamina
        db.with_conn_mut(|c| crate::py_storage::write_wallet(c, pid, [0, 0, 1000, 0, 0, 0]))
            .expect("zero cash");
        let err_frames = buy_stamina_c78(&db, pid, &payload);
        assert_eq!(err_frames.len(), 1, "must emit S1501 error tip");
        let stam2 = db
            .with_conn(|c| Ok(load_py_pve_stamina(c, pid)))
            .expect("stamina after reject");
        assert_eq!(stam2["thew"].as_i64(), Some(140));

        let _ = std::fs::remove_file(&tmp);
    }
}
