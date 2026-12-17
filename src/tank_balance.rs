//! Live Admin Tank Balance (Buff / Nerf) override engine — port of `d:\BANGBANG\server\tank_balance.py`.
//!
//! Persists per-tank stat % modifiers, combat/skill multipliers, and per-skill cooldown/range
//! overrides in SQLite `settings["tank_balance_overrides_v1"]` (falling back to fixture `data/tank_balance.json`).

use crate::db::DbStore;
use crate::engine::num::{d, ds, Dec};
use crate::fixtures::GameCatalog;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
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
        let mult = (Dec::ONE + ds(&format!("{:.4}", pct)) / d(100)).max(ds("0.2"));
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
    Ok(removed)
}

pub fn classify_entry(ov: &Value) -> &'static str {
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
    if ov
        .get("skills")
        .and_then(|v| v.as_object())
        .map_or(false, |m| !m.is_empty())
        && !has_buff
        && !has_nerf
    {
        return "mixed";
    }
    match (has_buff, has_nerf) {
        (true, true) => "mixed",
        (true, false) => "buff",
        (false, true) => "nerf",
        (false, false) => "none",
    }
}

pub fn build_admin_catalog(db: Option<&DbStore>) -> Value {
    let bal = load_raw(db);
    let updated_at = bal.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
    let overrides = bal.get("tanks").and_then(|v| v.as_object());
    let catalog = GameCatalog::shared();
    let mut tanks_out = Vec::new();
    let (mut buff_cnt, mut nerf_cnt, mut mixed_cnt) = (0usize, 0usize, 0usize);

    for t in catalog.tanks.values() {
        let tid_str = t.tank_id.to_string();
        let ov = overrides
            .and_then(|m| m.get(&tid_str))
            .cloned()
            .unwrap_or_else(|| json!({}));
        let base_stats = json!({
            "iHp": t.max_hp, "iAttack": 100, "iEgAtk": 100, "iArmor": 50, "iEgArmor": 50,
            "iCentesis": 0, "iEgCtsis": 0, "iSpeed": t.speed.round() as i64, "iFireInterv": 1000, "nFireRange": 500,
        });
        let mut eff = base_stats.as_object().cloned().unwrap_or_default();
        if let Some(st_ov) = ov.get("stats").and_then(|v| v.as_object()) {
            for (k, pct_v) in st_ov {
                if let (Some(base_v), Some(pct)) =
                    (eff.get(k).and_then(|x| x.as_f64()), pct_v.as_f64())
                {
                    eff.insert(
                        k.clone(),
                        json!((base_v * (1.0 + pct / 100.0)).round().max(1.0) as i64),
                    );
                }
            }
        }
        let status = classify_entry(&ov);
        match status {
            "buff" => buff_cnt += 1,
            "nerf" => nerf_cnt += 1,
            "mixed" => mixed_cnt += 1,
            _ => {}
        }
        tanks_out.push(json!({
            "tankId": t.tank_id, "name": t.name, "role": "", "previewLevel": 6,
            "baseStats": base_stats, "effectiveStats": eff, "skills": [],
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
        "summary": { "total": tanks_out.len(), "modified": buff_cnt + nerf_cnt + mixed_cnt, "buffed": buff_cnt, "nerfed": nerf_cnt, "mixed": mixed_cnt },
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
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_bal_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open");
        save_tank_override(
            &db,
            10000001,
            &json!({
                "stats": { "iHp": 20.0, "iFireInterv": -10.0 },
                "combat": { "skillDamagePct": 15.0 },
                "skills": { "1000101": { "iCoolTime": 4500 } },
                "note": "Buff Iron Man"
            }),
        )
        .expect("save");

        assert_eq!(
            combat_multiplier(Some(&db), 10000001, "skillDamagePct"),
            ds("1.15")
        );
        assert_eq!(
            combat_multiplier(Some(&db), 10000001, "basicDamagePct"),
            Dec::ONE
        );
        assert_eq!(
            skill_override_value(Some(&db), 1000101, "iCoolTime", 6000),
            4500
        );

        let mut st = HashMap::from([
            ("iHp".into(), "1000".into()),
            ("iFireInterv".into(), "1000".into()),
        ]);
        apply_tank_stats(Some(&db), 10000001, &mut st);
        assert_eq!(st["iHp"], "1200");
        assert_eq!(st["iFireInterv"], "900");

        let removed = reset_tank_override(&db, Some(10000001)).expect("reset");
        assert_eq!(removed, 1);
        assert_eq!(
            combat_multiplier(Some(&db), 10000001, "skillDamagePct"),
            Dec::ONE
        );
        let _ = std::fs::remove_file(&tmp);
    }
}
