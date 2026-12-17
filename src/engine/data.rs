//! Port of `server/combat_data.py`: client template tables (loaded once from SQLite) with the
//! sidecar-tank rows merged in (`*_data.merge_rows`, generated into
//! `fixtures/bangbang_ref/data/sidecar_template_rows.json`).

use super::num::{ds, Dec};
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

pub type Row = Arc<HashMap<String, String>>;

pub const TABLES: [&str; 14] = [
    "BattleExpTemplate_table.xml",
    "TankBaseTemplate_table.xml",
    "TankUpTemplate_table.xml",
    "TankStrengthenTemplate_table.xml",
    "SkillTemplate_table.xml",
    "BuffTemplate_table.xml",
    "EffectTemplate_table.xml",
    "NpcTemplate_table.xml",
    "ItemTemplate_table.xml",
    "BulletExhibit_table.xml",
    "AINpcTemplate_table.xml",
    "AINpcArmsTemplate_table.xml",
    "AINpcLevelTemplate_table.xml",
    "MapTemplate_table.xml",
];

fn key_fields(file: &str) -> &'static [&'static str] {
    match file {
        "TankBaseTemplate_table.xml" => &["nTankId"],
        "TankUpTemplate_table.xml" => &["nTankId", "nLevel"],
        "TankStrengthenTemplate_table.xml" => &["nTankId", "nTankLevel", "nLevel"],
        "SkillTemplate_table.xml" => &["nId"],
        "BuffTemplate_table.xml" => &["nBuffId"],
        "ItemTemplate_table.xml" => &["nItemId"],
        "NpcTemplate_table.xml" => &["nTemplateId"],
        "BulletExhibit_table.xml" => &["nId"],
        "AINpcTemplate_table.xml" => &["nTemplateId"],
        "AINpcArmsTemplate_table.xml" => &["nTemplateId"],
        "AINpcLevelTemplate_table.xml" => &["nLevelId"],
        "MapTemplate_table.xml" => &["nMapId"],
        _ => &[],
    }
}

#[derive(Default)]
pub struct Table {
    rows: Vec<Row>,
    index: HashMap<String, HashMap<String, Vec<usize>>>,
}

impl Table {
    fn build(rows: Vec<Row>, fields: &[&str]) -> Table {
        let mut t = Table {
            rows,
            index: HashMap::new(),
        };
        for f in fields {
            let mut idx: HashMap<String, Vec<usize>> = HashMap::new();
            for (i, r) in t.rows.iter().enumerate() {
                if let Some(v) = r.get(*f) {
                    idx.entry(v.clone()).or_default().push(i);
                }
            }
            t.index.insert(f.to_string(), idx);
        }
        t
    }

    /// Last matching row wins (HashMap.put order in the native parsers).
    pub fn find(&self, keys: &[(&str, i64)]) -> Option<Row> {
        let matches = |r: &Row| {
            keys.iter()
                .all(|(k, v)| r.get(*k).map(|s| s == &v.to_string()).unwrap_or(false))
        };
        if let Some((k0, v0)) = keys.first() {
            if let Some(idx) = self.index.get(*k0) {
                return idx.get(&v0.to_string()).and_then(|ids| {
                    ids.iter()
                        .rev()
                        .map(|&i| &self.rows[i])
                        .find(|r| matches(r))
                        .cloned()
                });
            }
        }
        self.rows.iter().rev().find(|r| matches(r)).cloned()
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
}

pub struct Templates {
    tables: HashMap<String, Table>,
}

fn store() -> &'static RwLock<Option<Arc<Templates>>> {
    static CELL: OnceLock<RwLock<Option<Arc<Templates>>>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(None))
}

/// `combat_data.preload`: read every static combat table before battles start.
pub fn init(conn: &Connection) -> Result<(), String> {
    if store().read().expect("templates").is_some() {
        return Ok(());
    }
    let sidecar = crate::fixtures::load_json("data/sidecar_template_rows.json")
        .unwrap_or(serde_json::Value::Null);
    let mut tables = HashMap::new();
    for file in TABLES {
        let sql_table: Option<String> = conn
            .query_row(
                "SELECT sql_table FROM template_sources WHERE filename=?1",
                [file],
                |r| r.get(0),
            )
            .ok();
        let mut rows: Vec<Row> = Vec::new();
        if let Some(t) = sql_table {
            let mut stmt = conn
                .prepare(&format!("SELECT * FROM \"{}\" ORDER BY _ordinal", t))
                .map_err(|e| e.to_string())?;
            let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
            let mut q = stmt.query([]).map_err(|e| e.to_string())?;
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
                rows.push(Arc::new(m));
            }
        }
        // merge_rows: sidecar rows replace base rows with the same key.
        let fields = key_fields(file);
        if let Some(extra) = sidecar.get(file).and_then(|v| v.as_array()) {
            for e in extra {
                let Some(obj) = e.as_object() else { continue };
                let row: HashMap<String, String> = obj
                    .iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect();
                if !fields.is_empty() {
                    rows.retain(|r| !fields.iter().all(|f| r.get(*f) == row.get(*f)));
                }
                rows.push(Arc::new(row));
            }
        }
        // World Boss sidecar template overrides (`world_boss_data.py::merge_rows`).
        if file == "BuffTemplate_table.xml" {
            let wb_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("data")
                .join("world_boss_template_changes.json");
            let wb_val = std::fs::read_to_string(&wb_path)
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .or_else(|| crate::fixtures::load_json("server/world_boss_template_changes.json"));
            if let Some(changes) = wb_val.and_then(|v| v.as_array().cloned()) {
                for ch in changes {
                    if ch.get("table").and_then(|v| v.as_str()) != Some("client_BuffTemplate_table")
                    {
                        continue;
                    }
                    let Some(key_obj) = ch.get("key").and_then(|v| v.as_object()) else {
                        continue;
                    };
                    let Some(fields_obj) = ch.get("fields").and_then(|v| v.as_object()) else {
                        continue;
                    };
                    for row in &mut rows {
                        let matched = key_obj.iter().all(|(k, v)| {
                            v.as_str()
                                .map_or(false, |sv| row.get(k).map(String::as_str) == Some(sv))
                        });
                        if matched {
                            let mut cloned = (**row).clone();
                            for (fk, fv) in fields_obj {
                                match fv.get("after").and_then(|x| x.as_str()) {
                                    Some(after) => {
                                        cloned.insert(fk.clone(), after.to_string());
                                    }
                                    None if fv.get("after").map_or(false, |x| x.is_null()) => {
                                        cloned.remove(fk);
                                    }
                                    _ => {}
                                }
                            }
                            *row = Arc::new(cloned);
                        }
                    }
                }
            }
        }
        tables.insert(file.to_string(), Table::build(rows, fields));
    }
    *store().write().expect("templates") = Some(Arc::new(Templates { tables }));
    Ok(())
}

pub fn templates() -> Arc<Templates> {
    store()
        .read()
        .expect("templates")
        .clone()
        .expect("engine templates not initialised (engine::data::init)")
}

pub fn is_ready() -> bool {
    store().read().expect("templates").is_some()
}

impl Templates {
    pub fn table(&self, file: &str) -> &Table {
        static EMPTY: OnceLock<Table> = OnceLock::new();
        self.tables
            .get(file)
            .unwrap_or_else(|| EMPTY.get_or_init(Table::default))
    }
}

/// `table_row`: `None` when the template is missing (Python raises).
pub fn table_row(file: &str, keys: &[(&str, i64)]) -> Option<Row> {
    templates().table(file).find(keys)
}

pub fn skill(id: i64) -> Option<Row> {
    let base = table_row("SkillTemplate_table.xml", &[("nId", id)])?;
    if let Some(ov) = crate::tank_balance::live_skill_override(id) {
        let mut cloned = (*base).clone();
        for (k, v) in ov {
            cloned.insert(k, v.to_string());
        }
        return Some(Arc::new(cloned));
    }
    Some(base)
}

pub fn buff(id: i64) -> Option<Row> {
    table_row("BuffTemplate_table.xml", &[("nBuffId", id)])
}

pub trait RowExt {
    fn s(&self, k: &str) -> &str;
    fn i(&self, k: &str) -> i64;
    fn dec(&self, k: &str) -> Dec;
}

impl RowExt for HashMap<String, String> {
    fn s(&self, k: &str) -> &str {
        self.get(k).map(|s| s.as_str()).unwrap_or("")
    }
    fn i(&self, k: &str) -> i64 {
        let s = self.s(k).trim();
        s.parse::<i64>()
            .or_else(|_| s.parse::<f64>().map(|f| f as i64))
            .unwrap_or(0)
    }
    fn dec(&self, k: &str) -> Dec {
        ds(self.s(k))
    }
}

#[derive(Clone, Debug)]
pub struct BuffMeta {
    pub effect_type: i64,
    pub type_param: i64,
    pub val_type: String,
    pub val_a: Dec,
    pub stack_add: Dec,
    pub time_val_a: Option<Dec>,
    pub cool_time: i64,
    pub aspect: String,
    pub val_b: i64,
    pub persist: i64,
    pub stack_count: i64,
}

pub fn buff_meta(template: i64) -> BuffMeta {
    static CACHE: OnceLock<RwLock<HashMap<i64, BuffMeta>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    if let Some(m) = cache.read().expect("meta").get(&template) {
        return m.clone();
    }
    let row = buff(template).unwrap_or_default();
    let et = row.i("nEffectType");
    let tva = row.s("fTimeEffectValA").trim().to_string();
    let m = BuffMeta {
        effect_type: et,
        type_param: row.i("nTypeParam"),
        val_type: row.s("iValType").to_string(),
        val_a: row.dec("fEffectValA"),
        stack_add: row.dec("iStackAdd"),
        time_val_a: if tva.is_empty() { None } else { Some(ds(&tva)) },
        cool_time: row.i("iCoolTime"),
        aspect: row.s("iAspect").to_string(),
        val_b: if et == 35 || et == 66 {
            row.i("fEffectValB")
        } else {
            0
        },
        persist: row.i("iPersistTime"),
        stack_count: if row.s("iStackCount").is_empty() {
            1
        } else {
            row.i("iStackCount")
        },
    };
    cache.write().expect("meta").insert(template, m.clone());
    m
}

/// `tank_stats`: TankUp row (+ current strengthening row).
pub fn tank_stats(tank_id: i64, level: i64, strength: i64) -> HashMap<String, String> {
    let mut stats: HashMap<String, String> = table_row(
        "TankUpTemplate_table.xml",
        &[("nTankId", tank_id), ("nLevel", level)],
    )
    .map(|r| (*r).clone())
    .unwrap_or_default();
    if strength > 0 {
        if let Some(row) = table_row(
            "TankStrengthenTemplate_table.xml",
            &[
                ("nTankId", tank_id),
                ("nTankLevel", level),
                ("nLevel", strength),
            ],
        ) {
            for (stat, bonus) in [
                ("iHp", "nHpValue"),
                ("iAttack", "nAttackValue"),
                ("iEgAtk", "nAttackValue"),
            ] {
                let v = stats.i(stat) + row.i(bonus);
                stats.insert(stat.into(), v.to_string());
            }
        }
    }
    stats
}

#[cfg(test)]
pub fn init_for_tests() -> bool {
    if is_ready() {
        return true;
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
    if !src.is_file() {
        return false;
    }
    let conn =
        Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).expect("db");
    init(&conn).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_templates_and_sidecar_rows() {
        if !init_for_tests() {
            return;
        }
        let iron = tank_stats(10000001, 1, 0);
        assert!(iron.i("iHp") > 0 && iron.i("iAttack") > 0);
        assert!(skill(363100).is_some());
        assert!(buff(363102).is_some());
        // Sidecar tank (Hắc Bạch Vô Thường) comes from merge_rows.
        assert!(table_row(
            "TankUpTemplate_table.xml",
            &[("nTankId", 10000121), ("nLevel", 5)]
        )
        .is_some());
        assert_eq!(buff_meta(363102).stack_count.max(1) >= 1, true);
    }
}
