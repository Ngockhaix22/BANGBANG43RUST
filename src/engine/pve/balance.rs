//! Port of `d:\BANGBANG\server\pve_balance.py`: versioned PvE map-quality stats and armor curve.

use super::super::data::{table_row, RowExt};
use super::super::num::{d, dl, Dec};
use rusqlite::Connection;
use std::collections::HashMap;

pub const LEVEL_FIELDS: [&str; 8] = [
    "iHp", "iBdAtk", "iEgAtk", "iBdArmor", "iEgArmor", "iBdCtsis", "iEgCtsis", "iK",
];

pub const STAT_FIELDS: [(&str, &str, &str, &str); 7] = [
    ("iHp", "iHp", "fHpCoef", "hp_multiplier"),
    ("iAttack", "iBdAtk", "fBdAtkCoef", "attack_multiplier"),
    ("iEgAtk", "iEgAtk", "fEgAtkCoef", "attack_multiplier"),
    ("iArmor", "iBdArmor", "fBdArmorCoef", "armor_multiplier"),
    ("iEgArmor", "iEgArmor", "fEgArmorCoef", "armor_multiplier"),
    (
        "iCentesis",
        "iBdCtsis",
        "fBdCtsisCoef",
        "penetration_multiplier",
    ),
    (
        "iEgCtsis",
        "iEgCtsis",
        "fEgCtsisCoef",
        "penetration_multiplier",
    ),
];

#[derive(Clone, Debug)]
pub struct PveBalanceProfile {
    pub map_id: i64,
    pub requested_map_id: i64,
    pub difficulty: i64,
    pub quality: i64,
    pub recommended_power: i64,
    pub minimum_power: i64,
    pub hp_multiplier: Dec,
    pub attack_multiplier: Dec,
    pub armor_multiplier: Dec,
    pub penetration_multiplier: Dec,
    pub enemy_hp_multiplier: Dec,
    pub enemy_damage_multiplier: Dec,
    pub levels: HashMap<i64, HashMap<String, String>>,
}

impl Default for PveBalanceProfile {
    fn default() -> Self {
        Self {
            map_id: 201,
            requested_map_id: 201,
            difficulty: 0,
            quality: 0,
            recommended_power: 489,
            minimum_power: 489,
            hp_multiplier: Dec::ONE,
            attack_multiplier: Dec::ONE,
            armor_multiplier: Dec::ONE,
            penetration_multiplier: Dec::ONE,
            enemy_hp_multiplier: Dec::ONE,
            enemy_damage_multiplier: Dec::ONE,
            levels: HashMap::new(),
        }
    }
}

impl PveBalanceProfile {
    /// Source-table NPC stats used by legacy/in-progress runs without a frozen
    /// PvE balance profile (`pve_balance.npc_level` falls back to this role row).
    pub fn source_npc_stats(template: i64) -> Result<HashMap<String, String>, String> {
        let row = table_row("AINpcTemplate_table.xml", &[("nTemplateId", template)])
            .ok_or_else(|| format!("AINpcTemplate not found: {template}"))?;
        let arms_id = row.i("nArmsId");
        let arms = table_row("AINpcArmsTemplate_table.xml", &[("nTemplateId", arms_id)])
            .ok_or_else(|| format!("AINpcArmsTemplate not found: {arms_id}"))?;
        let role = row.i("nLevelId");
        let level = table_row("AINpcLevelTemplate_table.xml", &[("nLevelId", role)])
            .ok_or_else(|| format!("AINpcLevelTemplate not found for role {role}"))?;
        let mut out = HashMap::new();
        for (stat, field, coef_key, _) in STAT_FIELDS {
            let base = level.get(field).map(|v| dl(v)).unwrap_or(Dec::ZERO);
            let coef = arms.get(coef_key).map(|v| dl(v)).unwrap_or(Dec::ONE);
            out.insert(stat.into(), (base * coef).to_string());
        }
        Ok(out)
    }

    /// Build a frozen PvE balance profile directly from SQLite `client_templates` (`MapTemplate_table.xml`, `AINpcLevelTemplate_table.xml`).
    pub fn for_room_from_db(
        conn: &Connection,
        map_id: i64,
        requested_map_id: i64,
        difficulty: i64,
    ) -> Result<Self, String> {
        let load_rows = |file: &str| -> Result<Vec<HashMap<String, String>>, String> {
            let sql_table: String = conn
                .query_row(
                    "SELECT sql_table FROM template_sources WHERE filename = ?1",
                    [file],
                    |r| r.get(0),
                )
                .map_err(|e| format!("template {file} missing: {e}"))?;
            let mut stmt = conn
                .prepare(&format!("SELECT * FROM \"{sql_table}\" ORDER BY _ordinal"))
                .map_err(|e| e.to_string())?;
            let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
            let mut q = stmt.query([]).map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            while let Some(r) = q.next().map_err(|e| e.to_string())? {
                let mut m = HashMap::with_capacity(names.len());
                for (i, n) in names.iter().enumerate() {
                    if n == "_ordinal" {
                        continue;
                    }
                    if let Ok(Some(v)) = r.get::<_, Option<String>>(i) {
                        m.insert(n.clone(), v);
                    }
                }
                out.push(m);
            }
            Ok(out)
        };
        let maps = load_rows("MapTemplate_table.xml")?;
        let map_row = maps
            .into_iter()
            .find(|r| r.get("nMapId").and_then(|s| s.parse::<i64>().ok()) == Some(requested_map_id))
            .ok_or_else(|| format!("MapTemplate not found for {requested_map_id}"))?;
        let quality = map_row
            .get("nQuality")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        if !(0..=100).contains(&quality) {
            return Err("PvE map quality is outside the source table".into());
        }
        let lvl_rows = load_rows("AINpcLevelTemplate_table.xml")?;
        let mut levels = HashMap::new();
        for role in 1..=5 {
            let key = role * 100_000 + quality;
            let source = lvl_rows
                .iter()
                .find(|r| r.get("nLevelId").and_then(|s| s.parse::<i64>().ok()) == Some(key))
                .ok_or_else(|| format!("AINpcLevelTemplate not found for {key}"))?;
            let mut row = HashMap::new();
            for field in LEVEL_FIELDS {
                let raw = source.get(field).map(|s| s.as_str()).unwrap_or("0");
                let val = dl(raw);
                if val < Dec::ZERO || (field == "iK" && val == Dec::ZERO) {
                    return Err(format!("Invalid PvE source stat: {field}"));
                }
                row.insert(field.to_string(), val.to_string());
            }
            row.insert("nLevelId".into(), key.to_string());
            levels.insert(role, row);
        }
        let rec_power = map_row
            .get("nBoosterAttack")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let min_power = map_row
            .get("nBoosterAttackMin")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        Ok(Self {
            map_id,
            requested_map_id,
            difficulty,
            quality,
            recommended_power: if rec_power > 0 { rec_power } else { 489 },
            minimum_power: if min_power > 0 { min_power } else { 489 },
            hp_multiplier: Dec::ONE,
            attack_multiplier: Dec::ONE,
            armor_multiplier: Dec::ONE,
            penetration_multiplier: Dec::ONE,
            enemy_hp_multiplier: Dec::ONE,
            enemy_damage_multiplier: Dec::ONE,
            levels,
        })
    }

    /// Build a frozen PvE balance profile for `map_id` / `requested_map_id` from preloaded engine tables.
    pub fn for_room(map_id: i64, requested_map_id: i64, difficulty: i64) -> Result<Self, String> {
        let map_row = table_row("MapTemplate_table.xml", &[("nMapId", requested_map_id)])
            .ok_or_else(|| format!("MapTemplate not found for {requested_map_id}"))?;
        let quality = map_row.i("nQuality");
        if !(0..=100).contains(&quality) {
            return Err("PvE map quality is outside the source table".into());
        }
        let mut levels = HashMap::new();
        for role in 1..=5 {
            let key = role * 100_000 + quality;
            let source = table_row("AINpcLevelTemplate_table.xml", &[("nLevelId", key)])
                .ok_or_else(|| format!("AINpcLevelTemplate not found for {key}"))?;
            let mut row = HashMap::new();
            for field in LEVEL_FIELDS {
                let raw = source.get(field).map(|s| s.as_str()).unwrap_or("0");
                let val = dl(raw);
                if val < Dec::ZERO || (field == "iK" && val == Dec::ZERO) {
                    return Err(format!("Invalid PvE source stat: {field}"));
                }
                row.insert(field.to_string(), val.to_string());
            }
            row.insert("nLevelId".into(), key.to_string());
            levels.insert(role, row);
        }
        let rec_power = map_row.i("nBoosterAttack");
        let min_power = map_row.i("nBoosterAttackMin");
        Ok(Self {
            map_id,
            requested_map_id,
            difficulty,
            quality,
            recommended_power: if rec_power > 0 { rec_power } else { 489 },
            minimum_power: if min_power > 0 { min_power } else { 489 },
            hp_multiplier: Dec::ONE,
            attack_multiplier: Dec::ONE,
            armor_multiplier: Dec::ONE,
            penetration_multiplier: Dec::ONE,
            enemy_hp_multiplier: Dec::ONE,
            enemy_damage_multiplier: Dec::ONE,
            levels,
        })
    }

    fn multiplier_for(&self, key: &str) -> Dec {
        match key {
            "hp_multiplier" => self.hp_multiplier,
            "attack_multiplier" => self.attack_multiplier,
            "armor_multiplier" => self.armor_multiplier,
            "penetration_multiplier" => self.penetration_multiplier,
            _ => Dec::ONE,
        }
    }

    pub fn enemy_multiplier(&self, template: i64, key: &str, camp: u8) -> Dec {
        if camp == 1 {
            return Dec::ONE;
        }
        let Some(row) = table_row("AINpcTemplate_table.xml", &[("nTemplateId", template)]) else {
            return Dec::ONE;
        };
        let arms_id = row.i("nArmsId");
        let hp_coef = table_row("AINpcArmsTemplate_table.xml", &[("nTemplateId", arms_id)])
            .and_then(|a| a.get("fHpCoef").cloned())
            .map(|s| dl(&s))
            .unwrap_or(Dec::ONE);
        if hp_coef <= Dec::ZERO {
            return Dec::ONE;
        }
        match key {
            "enemy_hp_multiplier" => self.enemy_hp_multiplier,
            "enemy_damage_multiplier" => self.enemy_damage_multiplier,
            _ => Dec::ONE,
        }
    }

    pub fn npc_stats(&self, template: i64, camp: u8) -> Result<HashMap<String, String>, String> {
        let row = table_row("AINpcTemplate_table.xml", &[("nTemplateId", template)])
            .ok_or_else(|| format!("AINpcTemplate not found: {template}"))?;
        let arms_id = row.i("nArmsId");
        let arms = table_row("AINpcArmsTemplate_table.xml", &[("nTemplateId", arms_id)])
            .ok_or_else(|| format!("AINpcArmsTemplate not found: {arms_id}"))?;
        let role = row.i("nLevelId");
        let level = self
            .levels
            .get(&role)
            .ok_or_else(|| format!("Unsupported PvE NPC stat role: {role}"))?;
        let mut out = HashMap::new();
        for (stat, field, coef_key, mult_key) in STAT_FIELDS {
            let base = level.get(field).map(|s| dl(s)).unwrap_or(Dec::ZERO);
            let coef = arms.get(coef_key).map(|s| dl(s)).unwrap_or(Dec::ONE);
            let mut val = base * coef;
            if stat != "iHp" || val > Dec::ZERO {
                val *= self.multiplier_for(mult_key);
            }
            if stat == "iHp" && val > Dec::ZERO {
                val *= self.enemy_multiplier(template, "enemy_hp_multiplier", camp);
            }
            out.insert(stat.to_string(), val.to_string());
        }
        Ok(out)
    }

    pub fn hp_for(&self, template: i64, camp: u8) -> Dec {
        self.npc_stats(template, camp)
            .ok()
            .and_then(|m| m.get("iHp").map(|s| dl(s)))
            .unwrap_or(Dec::ZERO)
            .max(Dec::ZERO)
    }

    pub fn armor_constant(&self, template: i64) -> Dec {
        let Some(row) = table_row("AINpcTemplate_table.xml", &[("nTemplateId", template)]) else {
            return d(300);
        };
        let role = row.i("nLevelId");
        self.levels
            .get(&role)
            .and_then(|lvl| lvl.get("iK"))
            .map(|s| dl(s))
            .filter(|&v| v > Dec::ZERO)
            .unwrap_or_else(|| d(300))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_for_map_201_loads_from_xml() {
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        if !src.is_file() {
            return;
        }
        let conn = Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("db");
        let prof =
            PveBalanceProfile::for_room_from_db(&conn, 201, 201, 0).expect("map 201 profile");
        assert_eq!(prof.levels.len(), 5);
        assert!(prof.recommended_power > 0);
        assert!(
            prof.levels
                .get(&1)
                .and_then(|r| r.get("iK"))
                .map(|s| dl(s))
                .unwrap_or(Dec::ZERO)
                > Dec::ZERO
        );
    }
}
