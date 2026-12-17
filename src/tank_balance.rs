//! Live Admin Tank Balance (Buff / Nerf) override engine — port of `d:\BANGBANG\server\tank_balance.py`.
//!
//! Persists per-tank stat % modifiers, combat/skill multipliers, and per-skill cooldown/range
//! overrides in SQLite `settings["tank_balance_overrides_v1"]` and hot-reloads an in-memory
//! `RwLock` cache guarded by an `AtomicBool` fast-path so battles with no active overrides
//! incur zero overhead and preserve 100% byte-identical combat determinism.

use crate::db::DbStore;
use crate::engine::num::{d, ds, Dec};
use crate::fixtures::GameCatalog;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const BALANCE_SETTING_KEY: &str = "tank_balance_overrides_v1";

pub const STAT_FIELDS: &[(&str, &str, bool)] = &[
    ("iHp", "Máu (HP)", false),
    ("iAttack", "Vật Công (ATK)", false),
    ("iEgAtk", "Công Năng Lượng", false),
    ("iArmor", "Giáp Vật Lý", false),
    ("iEgArmor", "Giáp Năng Lượng", false),
    ("iCentesis", "Xuyên Giáp VL", false),
    ("iEgCtsis", "Xuyên Giáp NL", false),
    ("iSpeed", "Tốc Độ Di Chuyển", false),
    ("iFireInterv", "Giãn Cách Bắn (ms)", true),
    ("nFireRange", "Tầm Bắn", false),
];

pub const COMBAT_FIELDS: &[(&str, &str, bool)] = &[
    ("basicDamagePct", "ST Đánh Thường (%)", false),
    ("skillDamagePct", "ST Kỹ Năng (%)", false),
    ("skillCooldownPct", "Hồi Chiêu Kỹ Năng (%)", true),
    ("shieldHealPct", "Giáp Ảo & Hồi Máu (%)", false),
    ("damageTakenPct", "ST Gánh Chịu (%)", true),
];

pub const SKILL_OVERRIDE_KEYS: &[&str] = &["iCoolTime", "iRange", "iFlyRange", "iSelectRange"];

const SKILL_SLOTS: &[(&str, &str)] = &[
    ("nBullet", "Đánh Thường"),
    ("nSkill4", "Kỹ Năng R"),
    ("nSkill1", "Kỹ Năng E"),
    ("nSkill2", "Tuyệt Chiêu (Space)"),
    ("nSkill3", "Nội Tại"),
];

#[derive(Default, Clone)]
struct LiveTankOverride {
    stats: HashMap<String, f64>,
    combat: HashMap<String, Dec>,
}

#[derive(Default, Clone)]
struct LiveBalanceCache {
    tanks: HashMap<i64, LiveTankOverride>,
    skills: HashMap<i64, HashMap<String, i64>>,
}

static LIVE_ACTIVE: AtomicBool = AtomicBool::new(false);

fn live_cache() -> &'static RwLock<LiveBalanceCache> {
    static CELL: OnceLock<RwLock<LiveBalanceCache>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(LiveBalanceCache::default()))
}

fn build_live_cache(data: &Value) -> LiveBalanceCache {
    let mut cache = LiveBalanceCache::default();
    let Some(tanks_obj) = data.get("tanks").and_then(|v| v.as_object()) else {
        return cache;
    };
    for (tid_str, entry) in tanks_obj {
        let Ok(tid) = tid_str.parse::<i64>() else {
            continue;
        };
        let mut t_ov = LiveTankOverride::default();
        if let Some(st) = entry.get("stats").and_then(|v| v.as_object()) {
            for (k, v) in st {
                let p = clamp_pct(v.as_f64().unwrap_or(0.0));
                if p.abs() >= 1e-6 {
                    t_ov.stats.insert(k.clone(), p);
                }
            }
        }
        if let Some(cb) = entry.get("combat").and_then(|v| v.as_object()) {
            for (k, v) in cb {
                let p = clamp_pct(v.as_f64().unwrap_or(0.0));
                if p.abs() >= 1e-6 {
                    let mult = (Dec::ONE + ds(&format!("{:.4}", p)) / d(100)).max(ds("0.2"));
                    t_ov.combat.insert(k.clone(), mult);
                }
            }
        }
        if !t_ov.stats.is_empty() || !t_ov.combat.is_empty() {
            cache.tanks.insert(tid, t_ov);
        }
        if let Some(sk_map) = entry.get("skills").and_then(|v| v.as_object()) {
            for (sid_str, ov) in sk_map {
                let Ok(sid) = sid_str.parse::<i64>() else {
                    continue;
                };
                let Some(ov_obj) = ov.as_object() else {
                    continue;
                };
                let mut clean = HashMap::new();
                for k in SKILL_OVERRIDE_KEYS {
                    if let Some(val) = ov_obj
                        .get(*k)
                        .and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f.round() as i64)))
                    {
                        clean.insert(
                            (*k).to_string(),
                            if *k == "iCoolTime" {
                                val.max(0)
                            } else {
                                val.max(1)
                            },
                        );
                    }
                }
                if !clean.is_empty() {
                    cache.skills.insert(sid, clean);
                }
            }
        }
    }
    cache
}

pub fn update_live_from_value(data: &Value) {
    let next = build_live_cache(data);
    let active = !next.tanks.is_empty() || !next.skills.is_empty();
    if let Ok(mut w) = live_cache().write() {
        *w = next;
    }
    LIVE_ACTIVE.store(active, Ordering::Release);
}

pub fn sync_live_from_db(db: &DbStore) {
    let data = load_raw(Some(db));
    update_live_from_value(&data);
}

/// Fast-path live stat override applied inside `Arena::spawn_actor_kit`.
pub fn apply_live_tank_stats(tank_id: i64, stats: &mut HashMap<String, String>) {
    if !LIVE_ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let Ok(r) = live_cache().read() else {
        return;
    };
    let Some(t_ov) = r.tanks.get(&tank_id) else {
        return;
    };
    for (k, &pct) in &t_ov.stats {
        if pct.abs() < 1e-6 {
            continue;
        }
        let Some(base_str) = stats.get(k).cloned() else {
            continue;
        };
        let base = ds(&base_str);
        if base <= Dec::ZERO {
            continue;
        }
        let mult = (Dec::ONE + ds(&format!("{:.4}", pct)) / d(100)).max(ds("0.15"));
        let new_val = (base * mult).round().max(Dec::ONE);
        stats.insert(k.clone(), new_val.normalize().to_string());
    }
}

/// Fast-path live combat multiplier (`basicDamagePct`, `skillDamagePct`, `skillCooldownPct`,
/// `shieldHealPct`, `damageTakenPct`) applied inside `Arena`.
pub fn live_combat_multiplier(tank_id: i64, field: &str) -> Dec {
    if !LIVE_ACTIVE.load(Ordering::Acquire) {
        return Dec::ONE;
    }
    let Ok(r) = live_cache().read() else {
        return Dec::ONE;
    };
    r.tanks
        .get(&tank_id)
        .and_then(|t| t.combat.get(field))
        .copied()
        .unwrap_or(Dec::ONE)
}

/// Fast-path live per-skill override (`iCoolTime`, `iRange`, `iFlyRange`, `iSelectRange`)
/// applied inside `engine::data::skill`.
pub fn live_skill_override(skill_id: i64) -> Option<HashMap<String, i64>> {
    if !LIVE_ACTIVE.load(Ordering::Acquire) {
        return None;
    }
    let Ok(r) = live_cache().read() else {
        return None;
    };
    r.skills.get(&skill_id).cloned()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|dur| dur.as_millis() as i64)
        .unwrap_or(0)
}

pub fn clamp_pct(v: f64) -> f64 {
    let r = (v * 100.0).round() / 100.0;
    let c = r.clamp(-80.0, 300.0);
    if c.abs() < 1e-6 {
        0.0
    } else {
        c
    }
}

pub fn load_raw(db: Option<&DbStore>) -> Value {
    if let Some(raw) = db.and_then(|s| s.get_setting(BALANCE_SETTING_KEY).ok().flatten()) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if v.get("tanks").and_then(|t| t.as_object()).is_some() {
                return v;
            }
        }
    }
    if let Some(v) = crate::fixtures::load_json("data/tank_balance.json") {
        if v.get("tanks").and_then(|t| t.as_object()).is_some() {
            return v;
        }
    }
    json!({ "version": 1, "updatedAt": 0, "tanks": {} })
}

pub fn public_snapshot(db: Option<&DbStore>) -> Value {
    let cur = load_raw(db);
    let mut out = cur;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("success".into(), Value::Bool(true));
        obj.entry("version").or_insert_with(|| json!(1));
        obj.entry("updatedAt").or_insert_with(|| json!(0));
        obj.entry("tanks").or_insert_with(|| json!({}));
    }
    out
}

/// Port of `tank_balance.combat_multiplier(tank_id, field)` → `max(0.2, 1 + pct / 100)`.
pub fn combat_multiplier(db: Option<&DbStore>, tank_id: i64, field: &str) -> Dec {
    let cur = load_raw(db);
    let pct = cur
        .get("tanks")
        .and_then(|t| t.get(&tank_id.to_string()))
        .and_then(|e| e.get("combat"))
        .and_then(|c| c.get(field))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if pct.abs() < 1e-6 {
        return Dec::ONE;
    }
    let mult = Dec::ONE + ds(&format!("{:.4}", pct)) / d(100);
    let floor = ds("0.2");
    if mult < floor {
        floor
    } else {
        mult
    }
}

/// Port of `tank_balance.apply_tank_stats(tank_id, stats)`.
pub fn apply_tank_stats(db: Option<&DbStore>, tank_id: i64, stats: &mut HashMap<String, String>) {
    let cur = load_raw(db);
    let Some(st_ov) = cur
        .get("tanks")
        .and_then(|t| t.get(&tank_id.to_string()))
        .and_then(|e| e.get("stats"))
        .and_then(|s| s.as_object())
    else {
        return;
    };
    for (k, pct_v) in st_ov {
        let pct = pct_v.as_f64().unwrap_or(0.0);
        if pct.abs() < 1e-6 {
            continue;
        }
        let Some(base_str) = stats.get(k).cloned() else {
            continue;
        };
        let base = ds(&base_str);
        if base <= Dec::ZERO {
            continue;
        }
        let mult = (Dec::ONE + ds(&format!("{:.4}", pct)) / d(100)).max(ds("0.15"));
        let new_val = (base * mult).round().max(Dec::ONE);
        stats.insert(k.clone(), new_val.normalize().to_string());
    }
}

/// Port of `tank_balance.skill_override_value(skill_id, field, default)`.
pub fn skill_override_value(db: Option<&DbStore>, skill_id: i64, field: &str, default: i64) -> i64 {
    let cur = load_raw(db);
    let sid = skill_id.to_string();
    let Some(tanks) = cur.get("tanks").and_then(|v| v.as_object()) else {
        return default;
    };
    for entry in tanks.values() {
        if let Some(val) = entry
            .get("skills")
            .and_then(|s| s.get(&sid))
            .and_then(|ov| ov.get(field))
            .and_then(|v| v.as_i64())
        {
            return val;
        }
    }
    default
}

pub fn save_tank_override(db: &DbStore, tank_id: i64, body: &Value) -> Result<Value, String> {
    let mut clean_stats = Map::new();
    if let Some(obj) = body.get("stats").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if STAT_FIELDS.iter().any(|(fk, _, _)| *fk == k.as_str()) {
                let p = clamp_pct(v.as_f64().unwrap_or(0.0));
                if p != 0.0 {
                    clean_stats.insert(k.clone(), json!(p));
                }
            }
        }
    }
    let mut clean_combat = Map::new();
    if let Some(obj) = body.get("combat").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if COMBAT_FIELDS.iter().any(|(fk, _, _)| *fk == k.as_str()) {
                let p = clamp_pct(v.as_f64().unwrap_or(0.0));
                if p != 0.0 {
                    clean_combat.insert(k.clone(), json!(p));
                }
            }
        }
    }
    let mut clean_skills = Map::new();
    if let Some(obj) = body.get("skills").and_then(|v| v.as_object()) {
        for (sid, ov) in obj {
            if let Some(ov_obj) = ov.as_object() {
                let mut s_clean = Map::new();
                for k in SKILL_OVERRIDE_KEYS {
                    if let Some(val) = ov_obj
                        .get(*k)
                        .and_then(|x| x.as_f64().or_else(|| x.as_str()?.parse().ok()))
                    {
                        let iv = val.round() as i64;
                        s_clean.insert(
                            (*k).to_string(),
                            json!(if *k == "iCoolTime" {
                                iv.max(0)
                            } else {
                                iv.max(1)
                            }),
                        );
                    }
                }
                if !s_clean.is_empty() {
                    clean_skills.insert(sid.clone(), Value::Object(s_clean));
                }
            }
        }
    }
    let note: String = body
        .get("note")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .chars()
        .take(240)
        .collect();
    let mut tanks_map = load_raw(Some(db))
        .get("tanks")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    if clean_stats.is_empty() && clean_combat.is_empty() && clean_skills.is_empty() {
        tanks_map.remove(&tank_id.to_string());
    } else {
        tanks_map.insert(
            tank_id.to_string(),
            json!({
                "stats": clean_stats,
                "combat": clean_combat,
                "skills": clean_skills,
                "note": note,
                "updatedAt": now_ms(),
            }),
        );
    }
    let data = json!({ "version": 1, "updatedAt": now_ms(), "tanks": tanks_map });
    db.set_setting(BALANCE_SETTING_KEY, &data.to_string())?;
    update_live_from_value(&data);
    Ok(data)
}

pub fn reset_tank_override(db: &DbStore, tank_id: Option<i64>) -> Result<usize, String> {
    let mut tanks_map = load_raw(Some(db))
        .get("tanks")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();
    let removed = match tank_id {
        None => {
            let n = tanks_map.len();
            tanks_map.clear();
            n
        }
        Some(tid) => usize::from(tanks_map.remove(&tid.to_string()).is_some()),
    };
    let data = json!({ "version": 1, "updatedAt": now_ms(), "tanks": tanks_map });
    db.set_setting(BALANCE_SETTING_KEY, &data.to_string())?;
    update_live_from_value(&data);
    Ok(removed)
}

pub fn classify_entry_with_skills(
    ov: &Value,
    base_skills: &HashMap<String, HashMap<String, i64>>,
) -> &'static str {
    let (mut has_buff, mut has_nerf) = (false, false);
    if let Some(stats) = ov.get("stats").and_then(|v| v.as_object()) {
        for (k, v) in stats {
            let pct = v.as_f64().unwrap_or(0.0);
            if pct.abs() < 1e-6 {
                continue;
            }
            let lower = STAT_FIELDS
                .iter()
                .find(|(fk, _, _)| *fk == k.as_str())
                .map(|(_, _, l)| *l)
                .unwrap_or(false);
            if (pct > 0.0 && !lower) || (pct < 0.0 && lower) {
                has_buff = true;
            } else {
                has_nerf = true;
            }
        }
    }
    if let Some(combat) = ov.get("combat").and_then(|v| v.as_object()) {
        for (k, v) in combat {
            let pct = v.as_f64().unwrap_or(0.0);
            if pct.abs() < 1e-6 {
                continue;
            }
            let lower = COMBAT_FIELDS
                .iter()
                .find(|(fk, _, _)| *fk == k.as_str())
                .map(|(_, _, l)| *l)
                .unwrap_or(false);
            if (pct > 0.0 && !lower) || (pct < 0.0 && lower) {
                has_buff = true;
            } else {
                has_nerf = true;
            }
        }
    }
    if let Some(skills) = ov.get("skills").and_then(|v| v.as_object()) {
        for (sid, s_ov) in skills {
            let Some(s_obj) = s_ov.as_object() else {
                continue;
            };
            let base = base_skills.get(sid);
            for (k, v) in s_obj {
                let Some(nv) = v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)) else {
                    continue;
                };
                if let Some(bv) = base.and_then(|m| m.get(k)).copied() {
                    if nv == bv {
                        continue;
                    }
                    let is_buff = if k == "iCoolTime" { nv < bv } else { nv > bv };
                    if is_buff {
                        has_buff = true;
                    } else {
                        has_nerf = true;
                    }
                } else {
                    has_buff = true;
                    has_nerf = true;
                }
            }
        }
    }
    match (has_buff, has_nerf) {
        (true, true) => "mixed",
        (true, false) => "buff",
        (false, true) => "nerf",
        (false, false) => "none",
    }
}

pub fn classify_entry(ov: &Value) -> &'static str {
    classify_entry_with_skills(ov, &HashMap::new())
}

fn parse_row_i64(row: &HashMap<String, String>, k: &str) -> i64 {
    row.get(k)
        .map(|s| s.trim())
        .and_then(|s| {
            s.parse::<i64>()
                .ok()
                .or_else(|| s.parse::<f64>().ok().map(|f| f.round() as i64))
        })
        .unwrap_or(0)
}

pub fn build_admin_catalog(db: Option<&DbStore>) -> Value {
    let bal = load_raw(db);
    update_live_from_value(&bal);
    let updated_at = bal.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
    let overrides = bal.get("tanks").and_then(|v| v.as_object());
    let catalog = GameCatalog::shared();

    // Ensure real combat templates (`TankBaseTemplate`, `TankUpTemplate`, `SkillTemplate`) are loaded.
    if !crate::engine::data::is_ready() {
        if let Some(store) = db {
            let _ = store.with_conn(|c| {
                crate::engine::data::init(c).map_err(|e| format!("engine::data::init: {e}"))
            });
        }
    }

    // Build real LV.6 (or highest available level) lookup from TankUpTemplate_table.xml,
    // plus TankBaseTemplate_table.xml & SkillTemplate_table.xml.
    let mut up_by_tank: HashMap<i64, HashMap<String, String>> = HashMap::new();
    let mut base_by_tank: HashMap<i64, HashMap<String, String>> = HashMap::new();
    let mut skill_by_id: HashMap<String, HashMap<String, String>> = HashMap::new();
    if crate::engine::data::is_ready() {
        let tmpls = crate::engine::data::templates();
        for r in tmpls.table("TankUpTemplate_table.xml").rows() {
            let tid = parse_row_i64(r, "nTankId");
            let lvl = parse_row_i64(r, "nLevel");
            if tid <= 0 {
                continue;
            }
            let replace = match up_by_tank.get(&tid) {
                None => true,
                Some(prev) => {
                    let prev_lv = parse_row_i64(prev, "nLevel");
                    lvl == 6 || (prev_lv != 6 && lvl > prev_lv)
                }
            };
            if replace {
                up_by_tank.insert(tid, (**r).clone());
            }
        }
        for r in tmpls.table("TankBaseTemplate_table.xml").rows() {
            let tid = parse_row_i64(r, "nTankId");
            if tid > 0 {
                base_by_tank.insert(tid, (**r).clone());
            }
        }
        for r in tmpls.table("SkillTemplate_table.xml").rows() {
            if let Some(sid) = r.get("nId").map(|s| s.trim()).filter(|s| !s.is_empty()) {
                skill_by_id.insert(sid.to_string(), (**r).clone());
            }
        }
    }

    // Collect every playable tank ID (union of GameCatalog and TankBaseTemplate ∩ TankUpTemplate).
    let mut all_tids: HashSet<i64> = catalog.tanks.keys().map(|&k| k as i64).collect();
    for (&tid, _) in &base_by_tank {
        if up_by_tank.contains_key(&tid) {
            all_tids.insert(tid);
        }
    }

    let mut tanks_out = Vec::with_capacity(all_tids.len());
    let (mut buff_cnt, mut nerf_cnt, mut mixed_cnt) = (0usize, 0usize, 0usize);

    for tid in all_tids {
        let tid_str = tid.to_string();
        let cat_tank = catalog.tanks.get(&(tid as u32));
        let tb = base_by_tank.get(&tid);
        let up = up_by_tank.get(&tid);

        let name = cat_tank
            .map(|t| t.name.clone())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                tb.and_then(|r| {
                    r.get("szName")
                        .or_else(|| r.get("szCallInfo"))
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                })
            })
            .unwrap_or_else(|| format!("Tank #{}", tid));
        let role = tb
            .and_then(|r| r.get("szDescription"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let preview_level = up.map(|r| parse_row_i64(r, "nLevel").max(1)).unwrap_or(6);

        let mut base_stats_map = Map::new();
        for &(k, _, _) in STAT_FIELDS {
            let v = if let Some(u) = up {
                parse_row_i64(u, k)
            } else if let Some(ct) = cat_tank {
                match k {
                    "iHp" => ct.max_hp as i64,
                    "iSpeed" => ct.speed.round() as i64,
                    _ => 0,
                }
            } else {
                0
            };
            base_stats_map.insert(k.to_string(), json!(v));
        }

        // Build real skills list from TankBaseTemplate_table.xml + TankUpTemplate_table.xml + SkillTemplate_table.xml
        let mut skills_list = Vec::new();
        let mut base_skills_map: HashMap<String, HashMap<String, i64>> = HashMap::new();
        let mut seen_sids: HashSet<String> = HashSet::new();
        for &(slot_key, slot_label) in SKILL_SLOTS {
            let sid = tb
                .and_then(|r| r.get(slot_key))
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && *s != "0")
                .or_else(|| {
                    up.and_then(|r| r.get(slot_key))
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty() && *s != "0")
                });
            let Some(sid) = sid else {
                continue;
            };
            if !seen_sids.insert(sid.to_string()) {
                continue;
            }
            let Some(sr) = skill_by_id.get(sid) else {
                continue;
            };
            let s_base_map: HashMap<String, i64> = SKILL_OVERRIDE_KEYS
                .iter()
                .map(|&k| (k.to_string(), parse_row_i64(sr, k)))
                .collect();
            let s_name = sr
                .get("szName")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("Skill #{}", sid));
            let sid_num = sid.parse::<i64>().unwrap_or(0);
            skills_list.push(json!({
                "slot": slot_key,
                "slotLabel": slot_label,
                "skillId": sid_num,
                "name": s_name,
                "base": {
                    "iCoolTime": s_base_map.get("iCoolTime").copied().unwrap_or(0),
                    "iRange": s_base_map.get("iRange").copied().unwrap_or(0),
                    "iFlyRange": s_base_map.get("iFlyRange").copied().unwrap_or(0),
                    "iSelectRange": s_base_map.get("iSelectRange").copied().unwrap_or(0),
                },
            }));
            base_skills_map.insert(sid.to_string(), s_base_map);
        }

        let ov = overrides
            .and_then(|m| m.get(&tid_str))
            .cloned()
            .unwrap_or_else(|| json!({}));

        let mut eff = base_stats_map.clone();
        if let Some(st_ov) = ov.get("stats").and_then(|v| v.as_object()) {
            for (k, pct_v) in st_ov {
                let pct = pct_v.as_f64().unwrap_or(0.0);
                if pct.abs() < 1e-6 {
                    continue;
                }
                if let Some(base_v) = eff.get(k).and_then(|x| x.as_f64()) {
                    if base_v > 0.0 {
                        let factor = (1.0 + pct / 100.0).max(0.15);
                        eff.insert(k.clone(), json!((base_v * factor).round().max(1.0) as i64));
                    }
                }
            }
        }

        let status = classify_entry_with_skills(&ov, &base_skills_map);
        match status {
            "buff" => buff_cnt += 1,
            "nerf" => nerf_cnt += 1,
            "mixed" => mixed_cnt += 1,
            _ => {}
        }
        tanks_out.push(json!({
            "tankId": tid,
            "name": name,
            "role": role,
            "previewLevel": preview_level,
            "baseStats": Value::Object(base_stats_map),
            "effectiveStats": Value::Object(eff),
            "skills": skills_list,
            "override": {
                "stats": ov.get("stats").cloned().unwrap_or_else(|| json!({})),
                "combat": ov.get("combat").cloned().unwrap_or_else(|| json!({})),
                "skills": ov.get("skills").cloned().unwrap_or_else(|| json!({})),
                "note": ov.get("note").and_then(|v| v.as_str()).unwrap_or(""),
                "updatedAt": ov.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0),
            },
            "balanceStatus": status,
        }));
    }

    tanks_out.sort_by(|a, b| {
        let sa = if a["balanceStatus"].as_str() == Some("none") {
            1
        } else {
            0
        };
        let sb = if b["balanceStatus"].as_str() == Some("none") {
            1
        } else {
            0
        };
        sa.cmp(&sb).then_with(|| {
            a["name"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
        })
    });
    json!({
        "success": true,
        "updatedAt": updated_at,
        "summary": {
            "total": tanks_out.len(),
            "modified": buff_cnt + nerf_cnt + mixed_cnt,
            "buffed": buff_cnt,
            "nerfed": nerf_cnt,
            "mixed": mixed_cnt,
        },
        "statFields": STAT_FIELDS.iter().map(|(k, l, low)| json!({"key": k, "label": l, "lowerIsBetter": low})).collect::<Vec<_>>(),
        "combatFields": COMBAT_FIELDS.iter().map(|(k, l, low)| json!({"key": k, "label": l, "lowerIsBetter": low})).collect::<Vec<_>>(),
        "tanks": tanks_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tank_balance_save_apply_and_reset() {
        let _ = crate::engine::data::init_for_tests();
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_bal_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open");

        // Verify Admin catalog exposes REAL Lv.6 TankUpTemplate stats & real skills (not placeholder 100/50/[])
        if crate::engine::data::is_ready() {
            let cat = build_admin_catalog(Some(&db));
            let hulk = cat["tanks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["tankId"].as_i64() == Some(10000034))
                .expect("Hulk in balance catalog");
            assert!(
                hulk["baseStats"]["iHp"].as_i64().unwrap() > 1000,
                "Hulk Lv.6 HP must be real TankUpTemplate value, got {:?}",
                hulk["baseStats"]
            );
            assert_ne!(
                hulk["baseStats"]["iAttack"].as_i64().unwrap(),
                100,
                "Hulk Lv.6 ATK must not be hardcoded 100"
            );
            assert!(
                !hulk["skills"].as_array().unwrap().is_empty(),
                "Hulk must expose real skills from SkillTemplate_table"
            );
        }

        save_tank_override(
            &db,
            10000999,
            &json!({
                "stats": { "iHp": 20.0, "iFireInterv": -10.0 },
                "combat": { "skillDamagePct": 15.0 },
                "skills": { "9999101": { "iCoolTime": 4500 } },
                "note": "Test Balance Override"
            }),
        )
        .expect("save");

        assert_eq!(
            combat_multiplier(Some(&db), 10000999, "skillDamagePct"),
            ds("1.15")
        );
        assert_eq!(
            live_combat_multiplier(10000999, "skillDamagePct"),
            ds("1.15")
        );
        assert_eq!(
            combat_multiplier(Some(&db), 10000999, "basicDamagePct"),
            Dec::ONE
        );
        assert_eq!(
            skill_override_value(Some(&db), 9999101, "iCoolTime", 6000),
            4500
        );
        assert_eq!(
            live_skill_override(9999101)
                .and_then(|m| m.get("iCoolTime").copied()),
            Some(4500)
        );

        let mut st = HashMap::from([
            ("iHp".into(), "1000".into()),
            ("iFireInterv".into(), "1000".into()),
        ]);
        apply_live_tank_stats(10000999, &mut st);
        assert_eq!(st["iHp"], "1200");
        assert_eq!(st["iFireInterv"], "900");

        let removed = reset_tank_override(&db, Some(10000999)).expect("reset");
        assert_eq!(removed, 1);
        assert_eq!(
            combat_multiplier(Some(&db), 10000999, "skillDamagePct"),
            Dec::ONE
        );
        assert_eq!(live_combat_multiplier(10000999, "skillDamagePct"), Dec::ONE);
        assert!(live_skill_override(9999101).is_none());
        let _ = std::fs::remove_file(&tmp);
    }
}
