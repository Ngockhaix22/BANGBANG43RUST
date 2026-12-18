//! Frozen player battle loadout loader (`crystals.battle_build`, `military_rank.build`,
//! `guilds.battle_build`, `garage` tank strength/skin/halo, and `worlds.state` visuals).
//!
//! Snapshots once at match entry (`ws_adapter::start_engine_match`) so combat ticks never
//! touch SQLite — matching `multiplayer_gate.py:167-174` and `battle_runtime.py:410-417`.

use crate::db::DbStore;
use crate::engine::arena::Info;
use crate::engine::num::{ds, Dec};
use crate::py_storage;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock, RwLock};

const GUILD_SLOTS: [i64; 5] = [1, 5, 6, 7, 8];
const BOT_GUILD_SLOTS: [&str; 5] = ["1", "5", "6", "7", "8"];

#[derive(Clone, Debug)]
struct CrystalGem {
    color: i64, // iReuseA
    group: i64, // iReuseC
    level: i64, // iReuseD
}

#[derive(Clone, Debug)]
struct BotBuild {
    role: &'static str,
    guild: Value,
    crystals: Vec<(i64, i64, Dec)>,
}

#[derive(Default)]
struct LoadoutCatalog {
    /// `nItemId -> CrystalGem` for the 53 modern crystals (`nType == 56 && id % 10000 >= 100`).
    crystal_gems: HashMap<i64, CrystalGem>,
    /// `nPosId (1..=30) -> nCrystalType (color)`.
    scheme_colors: HashMap<i64, i64>,
    /// `nTankId -> Vec<item_id>` from `CrystalTankRmdTemplate_table.xml` (`nCrystalLevel == 5`).
    crystal_rmd: HashMap<i64, Vec<i64>>,
    /// `nTankId -> (nClassification, szDescription)`.
    tank_meta: HashMap<i64, (i64, String)>,
    /// `nTankId -> (iAttack, iEgAtk)` at level 6 from `TankUpTemplate_table.xml`.
    tank_lv6_atk: HashMap<i64, (Dec, Dec)>,
    /// `nAttrGroupId -> Vec<(nAttrType, nValueType, Dec)>`.
    attr_groups: HashMap<i64, Vec<(i64, i64, Dec)>>,
    /// Sorted by `nTankStar`: `(threshold, rank_id, rank_name, attrs)`.
    military_ranks: Vec<(i64, i64, String, Vec<(i64, i64, Dec)>)>,
    /// `(nGuildSkillId, nLevel) -> nSkillTpltPvpId`.
    guild_skills: HashMap<(i64, i64), i64>,
    /// `nGuildSkillId -> (max_level, nSkillTpltPvpId)`.
    max_guild_skills: HashMap<i64, (i64, i64)>,
}

fn catalog_cell() -> &'static RwLock<Option<Arc<LoadoutCatalog>>> {
    static CELL: OnceLock<RwLock<Option<Arc<LoadoutCatalog>>>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(None))
}

fn table_name(conn: &Connection, filename: &str) -> Option<String> {
    conn.query_row(
        "SELECT sql_table FROM template_sources WHERE filename=?1",
        params![filename],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

fn load_catalog(conn: &Connection) -> Arc<LoadoutCatalog> {
    if let Some(c) = catalog_cell().read().expect("loadout catalog").as_ref() {
        return Arc::clone(c);
    }
    let mut cat = LoadoutCatalog::default();

    // 1. CrystalAttrTemplate_table.xml
    if let Some(tbl) = table_name(conn, "CrystalAttrTemplate_table.xml") {
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT nAttrGroupId, nAttrType, nValueType, fAttrValue FROM \"{}\" ORDER BY _ordinal",
            tbl
        )) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                ))
            }) {
                for (gid_s, at_s, vt_s, fv_s) in rows.flatten() {
                    if let (Ok(gid), Ok(at), Ok(vt)) = (
                        gid_s.parse::<i64>(),
                        at_s.parse::<i64>(),
                        vt_s.parse::<i64>(),
                    ) {
                        cat.attr_groups
                            .entry(gid)
                            .or_default()
                            .push((at, vt, ds(&fv_s)));
                    }
                }
            }
        }
    }

    // 2. ItemTemplate_table.xml (crystals: nType == 56 && nItemId % 10000 >= 100)
    if let Some(tbl) = table_name(conn, "ItemTemplate_table.xml") {
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT nItemId, nType, iReuseA, iReuseC, iReuseD FROM \"{}\" ORDER BY _ordinal",
            tbl
        )) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                ))
            }) {
                for (id_s, ty_s, a_s, c_s, d_s) in rows.flatten() {
                    if let (Ok(id), Ok(ty), Ok(grp)) =
                        (id_s.parse::<i64>(), ty_s.parse::<i64>(), c_s.parse::<i64>())
                    {
                        if ty == 56 && id % 10000 >= 100 && grp > 0 {
                            cat.crystal_gems.insert(
                                id,
                                CrystalGem {
                                    color: a_s.parse::<i64>().unwrap_or(0),
                                    group: grp,
                                    level: d_s.parse::<i64>().unwrap_or(0),
                                },
                            );
                        }
                    }
                }
            }
        }
    }

    // 2b. CrystalSchemeTemplate_table.xml (nPosId -> nCrystalType)
    if let Some(tbl) = table_name(conn, "CrystalSchemeTemplate_table.xml") {
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT nPosId, nCrystalType FROM \"{}\" ORDER BY _ordinal",
            tbl
        )) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                ))
            }) {
                for (p_s, c_s) in rows.flatten() {
                    if let (Ok(p), Ok(c)) = (p_s.parse::<i64>(), c_s.parse::<i64>()) {
                        cat.scheme_colors.insert(p, c);
                    }
                }
            }
        }
    }

    // 2c. CrystalTankRmdTemplate_table.xml (nCrystalLevel == 5)
    if let Some(tbl) = table_name(conn, "CrystalTankRmdTemplate_table.xml") {
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT nTankId, nCrystalLevel, szRmdCrystal FROM \"{}\" ORDER BY _ordinal",
            tbl
        )) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                ))
            }) {
                for (tid_s, lvl_s, rmd) in rows.flatten() {
                    if lvl_s.parse::<i64>().unwrap_or(0) == 5 {
                        if let Ok(tid) = tid_s.parse::<i64>() {
                            let ids: Vec<i64> = rmd
                                .split('|')
                                .filter_map(|s| s.trim().parse::<i64>().ok())
                                .collect();
                            if !ids.is_empty() {
                                cat.crystal_rmd.insert(tid, ids);
                            }
                        }
                    }
                }
            }
        }
    }

    // 2d. TankBaseTemplate_table.xml & TankUpTemplate_table.xml (level 6 attack vs energy attack)
    if let Some(tbl) = table_name(conn, "TankBaseTemplate_table.xml") {
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT nTankId, nClassification, szDescription FROM \"{}\" ORDER BY _ordinal",
            tbl
        )) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                ))
            }) {
                for (tid_s, cls_s, desc) in rows.flatten() {
                    if let Ok(tid) = tid_s.parse::<i64>() {
                        cat.tank_meta
                            .insert(tid, (cls_s.parse::<i64>().unwrap_or(0), desc));
                    }
                }
            }
        }
    }
    if let Some(tbl) = table_name(conn, "TankUpTemplate_table.xml") {
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT nTankId, nLevel, iAttack, iEgAtk FROM \"{}\" ORDER BY _ordinal",
            tbl
        )) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                ))
            }) {
                for (tid_s, lvl_s, atk_s, eg_s) in rows.flatten() {
                    if lvl_s.parse::<i64>().unwrap_or(0) == 6 {
                        if let Ok(tid) = tid_s.parse::<i64>() {
                            cat.tank_lv6_atk.insert(tid, (ds(&atk_s), ds(&eg_s)));
                        }
                    }
                }
            }
        }
    }

    // 3. MilitaryRankTemplate_table.xml
    if let Some(tbl) = table_name(conn, "MilitaryRankTemplate_table.xml") {
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT nTankStar, nRankId, szRankName, nAttrGroupId, nSpecAttrGroupId FROM \"{}\" ORDER BY _ordinal",
            tbl
        )) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3).unwrap_or_default(),
                    r.get::<_, String>(4).unwrap_or_default(),
                ))
            }) {
                for (star_s, rid_s, name, g1_s, g2_s) in rows.flatten() {
                    let threshold = star_s.parse::<i64>().unwrap_or(0);
                    let rank_id = rid_s.parse::<i64>().unwrap_or(1);
                    let mut attrs = Vec::new();
                    for gs in [g1_s, g2_s] {
                        if let Ok(g) = gs.parse::<i64>() {
                            if g > 0 {
                                if let Some(list) = cat.attr_groups.get(&g) {
                                    attrs.extend(list.iter().cloned());
                                }
                            }
                        }
                    }
                    cat.military_ranks.push((threshold, rank_id, name, attrs));
                }
            }
        }
    }
    cat.military_ranks.sort_by_key(|r| r.0);

    // 4. GuildSkillTemplate_table.xml
    if let Some(tbl) = table_name(conn, "GuildSkillTemplate_table.xml") {
        if let Ok(mut stmt) = conn.prepare(&format!(
            "SELECT nGuildSkillId, nLevel, nSkillTpltPvpId FROM \"{}\" ORDER BY _ordinal",
            tbl
        )) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0).unwrap_or_default(),
                    r.get::<_, String>(1).unwrap_or_default(),
                    r.get::<_, String>(2).unwrap_or_default(),
                ))
            }) {
                for (gid_s, lvl_s, pvp_s) in rows.flatten() {
                    if let (Ok(gid), Ok(lvl), Ok(pvp)) = (
                        gid_s.parse::<i64>(),
                        lvl_s.parse::<i64>(),
                        pvp_s.parse::<i64>(),
                    ) {
                        cat.guild_skills.insert((gid, lvl), pvp);
                        let e = cat.max_guild_skills.entry(gid).or_insert((0, 0));
                        if lvl > e.0 {
                            *e = (lvl, pvp);
                        }
                    }
                }
            }
        }
    }

    let arc = Arc::new(cat);
    if !arc.attr_groups.is_empty() || !arc.military_ranks.is_empty() {
        *catalog_cell().write().expect("loadout catalog") = Some(Arc::clone(&arc));
    }
    arc
}

/// Port of `military_rank.count_stars` on `garage` rows for `profile_id`.
pub fn military_stars(conn: &Connection, profile_id: u64) -> i64 {
    let mut best_by_tank: HashMap<i64, i64> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare("SELECT tank_id, data FROM garage WHERE profile_id=?1") {
        if let Ok(rows) = stmt.query_map(params![profile_id as i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1).unwrap_or_default(),
            ))
        }) {
            for (tid, raw) in rows.flatten() {
                let d: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
                let cont = d.get("cont_type").and_then(|v| v.as_i64()).unwrap_or(0);
                if cont != 0 {
                    continue;
                }
                let lvl = d
                    .get("level")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1)
                    .clamp(1, 6);
                let e = best_by_tank.entry(tid).or_insert(1);
                if lvl > *e {
                    *e = lvl;
                }
            }
        }
    }
    best_by_tank.values().map(|&l| (l - 1).max(0)).sum()
}

/// Port of `military_rank.build(stars)`.
pub fn military_battle_build(conn: &Connection, stars: i64) -> Value {
    let cat = load_catalog(conn);
    let mut totals: BTreeMap<(i64, i64), Dec> = BTreeMap::new();
    let mut rank = 1i64;
    let mut name = String::new();
    for (threshold, rid, label, attrs) in &cat.military_ranks {
        if *threshold > stars {
            break;
        }
        rank = *rid;
        name = label.clone();
        // Native UI deliberately starts summing at 1, despite a template at 0.
        if *threshold > 0 {
            for (attr, kind, val) in attrs {
                let e = totals.entry((*attr, *kind)).or_insert(Dec::ZERO);
                *e += *val;
            }
        }
    }
    let attributes: Vec<Value> = totals
        .into_iter()
        // Python's Decimal string retains the scale contributed by template
        // values (e.g. "80.0" and "-0.050"); preserve it in the frozen Info.
        .map(|((a, k), v)| json!([a, k, v.to_string()]))
        .collect();
    json!({
        "stars": stars,
        "rank": rank,
        "name": name,
        "attributes": attributes,
    })
}

/// Port of `crystals.battle_build(db, tank_uuid)` (supports both Python `py_storage` and Rust `crystal_profile:<pid>`).
pub fn crystal_battle_build(
    conn: &Connection,
    profile_id: u64,
    scheme_id: i64,
) -> Vec<(i64, i64, Dec)> {
    let scheme_key = scheme_id.max(1).to_string();
    let py_key = py_storage::setting_key(profile_id, "crystal_profile");
    let rust_key = format!("crystal_profile:{}", profile_id);
    let raw = conn
        .query_row(
            "SELECT value FROM settings WHERE name=?1",
            params![&py_key],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
        .or_else(|| {
            conn.query_row(
                "SELECT value FROM settings WHERE name=?1",
                params![&rust_key],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
        });
    let Some(raw_str) = raw else {
        return Vec::new();
    };
    let Ok(prof) = serde_json::from_str::<Value>(&raw_str) else {
        return Vec::new();
    };
    let Some(items) = prof
        .get("boards")
        .and_then(|b| b.get(&scheme_key))
        .and_then(|b| b.get("items"))
        .and_then(|i| i.as_array())
    else {
        return Vec::new();
    };

    let cat = load_catalog(conn);
    let mut out = Vec::new();
    for item_v in items {
        let iid = item_v.as_i64().unwrap_or(0);
        if iid <= 0 {
            continue;
        }
        if let Some(gem) = cat.crystal_gems.get(&iid) {
            if let Some(attrs) = cat.attr_groups.get(&gem.group) {
                out.extend(attrs.iter().cloned());
            }
        }
    }
    out
}

/// Port of `guilds.battle_build(db, profile)`.
pub fn guild_battle_build(conn: &Connection, profile_id: u64) -> Value {
    let gid: Option<i64> = conn
        .query_row(
            "SELECT guild FROM guild_members WHERE profile=?1",
            params![profile_id as i64],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let Some(guild_id) = gid else {
        return Value::Null;
    };
    let guild_data_raw: Option<String> = conn
        .query_row(
            "SELECT data FROM guilds WHERE id=?1",
            params![guild_id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let researched = guild_data_raw
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v.get("research").cloned())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let acc_key = format!("guild_account:{}", profile_id);
    let acc_raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE name=?1",
            params![&acc_key],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    let Some(acc) = acc_raw
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
    else {
        return Value::Null;
    };
    let flags = acc.get("flags").and_then(|v| v.as_i64()).unwrap_or(0);
    let learned = acc.get("learned").and_then(|v| v.as_object());
    let Some(slots) = acc.get("slots").and_then(|v| v.as_object()) else {
        return Value::Null;
    };

    let cat = load_catalog(conn);
    let mut equipped = Map::new();
    for (slot_str, pair) in slots {
        let Ok(slot_i) = slot_str.parse::<i64>() else {
            continue;
        };
        if !GUILD_SLOTS.contains(&slot_i) || (flags & (1i64 << slot_i)) == 0 {
            continue;
        }
        let Some(arr) = pair.as_array() else { continue };
        let group = arr.first().and_then(|v| v.as_i64()).unwrap_or(0);
        let selected = arr.get(1).and_then(|v| v.as_i64()).unwrap_or(0);
        let gkey = group.to_string();
        let learned_lvl = learned
            .and_then(|m| m.get(&gkey))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let res_lvl = researched.get(&gkey).and_then(|v| v.as_i64()).unwrap_or(0);
        let level = selected.min(learned_lvl).min(res_lvl);
        if level <= 0 {
            continue;
        }
        if let Some(&skill) = cat.guild_skills.get(&(group, level)) {
            equipped.insert(
                slot_str.clone(),
                json!({ "group": group, "level": level, "skill": skill }),
            );
        }
    }
    if equipped.is_empty() {
        Value::Null
    } else {
        Value::Object(equipped)
    }
}

/// Loads a human player's full frozen battle `Info` (tank level/strength/skin/halo, crystals,
/// military rank build, guild build, and world visuals) from SQLite.
pub fn load_player_info(
    db: &DbStore,
    profile_id: u64,
    player_name: &str,
    tank_id: u32,
    fallback_level: u32,
    fallback_ext: u32,
    fallback_halo: u32,
) -> Info {
    let mut info = Info {
        acct_id: profile_id as u32,
        name: player_name.to_string(),
        tank_id: tank_id as i64,
        tank_level: fallback_level.max(1) as i64,
        tank_ext: fallback_ext as i64,
        human: true,
        in_room: true,
        ..Default::default()
    };
    if fallback_halo > 0 {
        info.extra.insert("halo_id".into(), json!(fallback_halo));
    }

    let _ = db.with_conn(|conn| {
        // 1. Equipped tank row in `garage` (exact level, strength, skin, halo, crystal_scheme_id)
        let garage_raw: Option<String> = conn
            .query_row(
                "SELECT data FROM garage WHERE profile_id=?1 AND tank_id=?2 ORDER BY ordinal LIMIT 1",
                params![profile_id as i64, tank_id as i64],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();

        let mut scheme_id = 1i64;
        if let Some(raw) = garage_raw {
            if let Ok(gd) = serde_json::from_str::<Value>(&raw) {
                if let Some(lvl) = gd.get("level").and_then(|v| v.as_i64()).filter(|&n| n >= 1) {
                    info.tank_level = lvl;
                }
                let strength = gd
                    .get("stth_level")
                    .or_else(|| gd.get("strength"))
                    .or_else(|| gd.get("strengthen"))
                    .or_else(|| gd.get("tank_strength"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                info.tank_strength = strength.max(0);
                let ext = gd
                    .get("skin_id")
                    .or_else(|| gd.get("external_id"))
                    .or_else(|| gd.get("tank_ext"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(fallback_ext as i64);
                info.tank_ext = ext.max(0);
                let halo = gd.get("halo_id").and_then(|v| v.as_i64()).unwrap_or(fallback_halo as i64);
                if halo > 0 {
                    info.extra.insert("halo_id".into(), json!(halo));
                }
                scheme_id = gd.get("crystal_scheme_id").and_then(|v| v.as_i64()).unwrap_or(1).max(1);
            }
        }

        // 2. Crystals build
        info.crystals = crystal_battle_build(conn, profile_id, scheme_id);

        // 3. Military rank build
        let stars = military_stars(conn, profile_id);
        let mil = military_battle_build(conn, stars);
        info.extra.insert("military_star".into(), json!(stars));
        info.extra.insert("military".into(), mil);

        // 4. Guild build (live from guild_account + guilds.research, fallback worlds.state.guild_build)
        let mut guild = guild_battle_build(conn, profile_id);

        // 5. Worlds state visual/profile metadata (+ fallback guild_build / booster_build)
        if let Ok(Some(w_raw)) = conn
            .query_row("SELECT state FROM worlds WHERE profile_id=?1", params![profile_id as i64], |r| r.get::<_, String>(0))
            .optional()
        {
            if let Ok(ws) = serde_json::from_str::<Value>(&w_raw) {
                for k in ["avatar", "decorate_id", "level", "vip_level", "elo"] {
                    if let Some(v) = ws.get(k) {
                        info.extra.insert(k.into(), v.clone());
                    }
                }
                if let Some(b) = ws.get("booster_build").filter(|v| v.is_object() && !v.as_object().unwrap().is_empty()) {
                    info.extra.insert("booster".into(), b.clone());
                }
                if guild.is_null() {
                    let has_guild_table = conn
                        .query_row(
                            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='guild_members'",
                            [],
                            |r| r.get::<_, i64>(0),
                        )
                        .optional()
                        .ok()
                        .flatten()
                        .is_some();
                    if !has_guild_table {
                        if let Some(gb) = ws
                            .get("guild_build")
                            .filter(|v| v.is_object() && !v.as_object().unwrap().is_empty())
                        {
                            guild = gb.clone();
                        }
                    }
                }
            }
        }
        info.guild = guild;

        Ok(())
    });

    info
}

/// Port of `military_rank.maximum_build()`: highest real template star threshold.
pub fn maximum_military_build(conn: &Connection) -> Value {
    let cat = load_catalog(conn);
    let max_stars = cat.military_ranks.last().map(|r| r.0).unwrap_or(0);
    military_battle_build(conn, max_stars)
}

fn level_five_crystal(cat: &LoadoutCatalog, ident: i64) -> i64 {
    let Some(gem) = cat.crystal_gems.get(&ident) else {
        return ident;
    };
    if gem.level == 5 {
        return ident;
    }
    let sig: Vec<(i64, i64)> = cat
        .attr_groups
        .get(&gem.group)
        .map(|v| v.iter().map(|(a, k, _)| (*a, *k)).collect())
        .unwrap_or_default();
    let matches: Vec<i64> = cat
        .crystal_gems
        .iter()
        .filter(|(_, g)| {
            g.level == 5
                && g.color == gem.color
                && cat
                    .attr_groups
                    .get(&g.group)
                    .map(|v| v.iter().map(|(a, k, _)| (*a, *k)).collect::<Vec<_>>() == sig)
                    .unwrap_or(false)
        })
        .map(|(&id, _)| id)
        .collect();
    if matches.is_empty() && sig == vec![(2, 1)] {
        return 5650205;
    }
    matches.first().copied().unwrap_or(ident)
}

fn build_bot_template(cat: &LoadoutCatalog, tank_id: i64) -> Option<BotBuild> {
    let source = match tank_id {
        10000002 => 10000032,
        10000098 => 10000086,
        _ => tank_id,
    };
    let rmd = cat.crystal_rmd.get(&source)?;
    let selected: Vec<i64> = rmd.iter().map(|&id| level_five_crystal(cat, id)).collect();
    let mut by_color: HashMap<i64, i64> = HashMap::new();
    for &id in &selected {
        if let Some(g) = cat.crystal_gems.get(&id) {
            by_color.insert(g.color, id);
        }
    }
    for (color, fallback_id) in [(2i64, 5650101i64), (3, 5650310), (4, 5650207)] {
        by_color.entry(color).or_insert(fallback_id);
    }
    let mut crystals = Vec::new();
    for pos in 1..=30i64 {
        if let Some(&color) = cat.scheme_colors.get(&pos) {
            if let Some(&cid) = by_color.get(&color) {
                if let Some(gem) = cat.crystal_gems.get(&cid) {
                    if let Some(attrs) = cat.attr_groups.get(&gem.group) {
                        crystals.extend(attrs.iter().cloned());
                    }
                }
            }
        }
    }
    let (atk, eg_atk) = cat
        .tank_lv6_atk
        .get(&tank_id)
        .copied()
        .unwrap_or((Dec::ZERO, Dec::ZERO));
    let energy = if eg_atk != atk {
        eg_atk > atk
    } else {
        selected.iter().any(|id| {
            cat.crystal_gems
                .get(id)
                .and_then(|g| cat.attr_groups.get(&g.group))
                .map_or(false, |v| v.iter().any(|(a, _, _)| *a == 5))
        })
    };
    let (attack, penetration) = if energy {
        (1700i64, 2200i64)
    } else {
        (1600, 2100)
    };
    let (kind, desc) = cat
        .tank_meta
        .get(&tank_id)
        .cloned()
        .unwrap_or((0, String::new()));
    let (role, groups): (&'static str, [i64; 5]) = if kind == 2 {
        ("tank", [1500, 1200, 1300, 1400, 2800])
    } else if kind == 3 {
        ("support", [1100, 1200, 1300, 1400, attack])
    } else if desc.contains("射手") || desc.contains("Xạ thủ") || tank_id == 10000101 {
        ("marksman", [1800, attack, penetration, 2500, 2800])
    } else if desc.contains("刺客") || desc.contains("Sát thủ") {
        ("assassin", [3100, attack, penetration, 1200, 2800])
    } else if desc.contains("法师") || desc.contains("Pháp sư") {
        ("caster", [3300, attack, penetration, 1200, 2800])
    } else {
        ("fighter", [2600, attack, penetration, 1200, 2800])
    };
    let mut guild_obj = Map::new();
    for (&slot, &grp) in BOT_GUILD_SLOTS.iter().zip(groups.iter()) {
        if let Some(&(lvl, skill)) = cat.max_guild_skills.get(&grp) {
            guild_obj.insert(
                slot.to_string(),
                json!({ "group": grp, "level": lvl, "skill": skill }),
            );
        }
    }
    Some(BotBuild {
        role,
        guild: if guild_obj.is_empty() {
            Value::Null
        } else {
            Value::Object(guild_obj)
        },
        crystals,
    })
}

/// Port of `bot_loadouts.apply(bot, setup)`: freezes optional virtual bot gear onto `Info`.
pub fn apply_bot_loadout(db: &DbStore, object_id: u32, info: &mut Info, setup: &Value) {
    let guild_on = setup
        .get("bot_guild")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let crystals_on = setup
        .get("bot_crystals")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let military_on = setup
        .get("bot_military")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !(guild_on || crystals_on || military_on) {
        return;
    }
    let _ = db.with_conn(|conn| {
        let cat = load_catalog(conn);
        let Some(build) =
            build_bot_template(&cat, info.tank_id).or_else(|| build_bot_template(&cat, 10000032))
        else {
            return Ok(());
        };
        info.extra.insert("object_id".into(), json!(object_id));
        info.extra.insert("bot_loadout_version".into(), json!(1));
        info.extra
            .insert("bot_loadout_tank".into(), json!(info.tank_id));
        info.extra
            .insert("bot_loadout_role".into(), json!(build.role));
        if military_on {
            let mil = maximum_military_build(conn);
            let stars = mil.get("stars").and_then(|v| v.as_i64()).unwrap_or(0);
            info.extra.insert("military_star".into(), json!(stars));
            info.extra.insert("military".into(), mil);
        }
        if guild_on {
            info.guild = build.guild;
        }
        if crystals_on {
            info.crystals = build.crystals;
        }
        Ok(())
    });
}

/// Python `bot_loadouts.apply`: a ranked bot's own Gold-or-higher rating
/// enables its guild, crystal and military builds together.
pub fn apply_ranked_bot_loadout(
    db: &DbStore,
    object_id: u32,
    info: &mut Info,
    setup: &Value,
    elo: i32,
) {
    let mut effective = setup.clone();
    let full = effective
        .get("ranked")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        && crate::ranked::section_for_rating(elo).section_type >= 3;
    info.extra.insert("rank_rating".into(), json!(elo));
    if full {
        info.extra.insert("bot_rank_full".into(), json!(true));
        if let Some(obj) = effective.as_object_mut() {
            for key in ["bot_guild", "bot_crystals", "bot_military"] {
                obj.insert(key.into(), Value::Bool(true));
            }
        }
    }
    apply_bot_loadout(db, object_id, info, &effective);
}

/// Supported native cosmetic halos (`tank_halos.SUPPORTED`).
/// Kept at the original 6 items so bot cosmetic RNG parity stays byte-identical.
pub const SUPPORTED_HALOS: [u32; 6] = [5500002, 5500004, 5500005, 5500006, 5500007, 5500008];

/// Custom halos registered locally via `web_override/halos/custom_halos.json`.
pub const CUSTOM_HALOS: [u32; 3] = [5500012, 5500013, 5500014];

/// Returns true if `halo` is equippable by players (native or custom local halo).
pub fn is_supported_halo(halo: u32) -> bool {
    SUPPORTED_HALOS.contains(&halo) || CUSTOM_HALOS.contains(&halo)
}

/// Vietnamese display name for custom local halos.
pub fn custom_halo_name(item_id: u32) -> Option<&'static str> {
    match item_id {
        5500012 => Some("Vòng Sáng Pha Lê"),
        5500013 => Some("Vòng Sáng Thiên Dực"),
        5500014 => Some("Vòng Sáng Ngân Hà"),
        _ => None,
    }
}

/// Roll cosmetic appearance (`tank_ext`, `avatar`, `decorate_id`, `halo_id`) for a virtual bot
/// from `bot_cosmetic_catalog.json` (port of `bot_cosmetics.py`).
pub fn roll_bot_cosmetics(info: &mut Info, seed: u64, skin_only: bool) {
    let mut state = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let mut next_u64 = || -> u64 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        state
    };
    let catalog = crate::fixtures::load_json("data/bot_cosmetic_catalog.json");
    if let Some(ref cat) = catalog {
        if let Some(skins) = cat
            .get("skins")
            .and_then(|s| s.get(&info.tank_id.to_string()))
            .and_then(|v| v.as_array())
        {
            if !skins.is_empty() {
                let idx = (next_u64() as usize) % skins.len();
                if let Some(ext) = skins[idx].as_i64() {
                    info.tank_ext = ext;
                }
            }
        }
        if !skin_only {
            if let Some(avatars) = cat.get("avatars").and_then(|v| v.as_array()) {
                if !avatars.is_empty() {
                    let idx = (next_u64() as usize) % avatars.len();
                    if let Some(av) = avatars[idx].as_i64() {
                        info.extra.insert("avatar".into(), json!(av));
                    }
                }
            }
            if let Some(bgs) = cat.get("backgrounds").and_then(|v| v.as_array()) {
                if !bgs.is_empty() {
                    let idx = (next_u64() as usize) % bgs.len();
                    if let Some(bg) = bgs[idx].as_i64() {
                        info.extra.insert("decorate_id".into(), json!(bg));
                    }
                }
            }
        }
    }
    if !skin_only {
        let mut halo_pool = vec![0u32];
        halo_pool.extend_from_slice(&SUPPORTED_HALOS);
        let idx = (next_u64() as usize) % halo_pool.len();
        info.extra.insert("halo_id".into(), json!(halo_pool[idx]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{data, loadouts};

    /// JSON dump for tools/diff/cmp_bot_loadouts.py; the Python peer runs the
    /// original bot_loadouts.apply against the same copied template database.
    #[test]
    #[ignore]
    fn diff_ranked_bot_loadouts() {
        let (Ok(db_path), Ok(out_path), Ok(tank_raw)) = (
            std::env::var("BB_LOADOUT_DB"),
            std::env::var("BB_DIFF_OUT"),
            std::env::var("BB_BOT_TANKS"),
        ) else {
            return;
        };
        let db = DbStore::open(db_path).expect("open copied loadout database");
        db.with_conn(|conn| data::init(conn))
            .expect("load templates");
        let tanks: Vec<i64> = tank_raw.split(',').filter_map(|s| s.parse().ok()).collect();
        let mut out = serde_json::Map::new();
        for tank in tanks {
            for rating in [1000, 1300, 1600] {
                let setup = json!({"ranked": true});
                let mut info = Info {
                    tank_id: tank,
                    tank_level: 5,
                    human: false,
                    in_room: true,
                    ..Default::default()
                };
                apply_ranked_bot_loadout(&db, 2, &mut info, &setup, rating);
                let key = format!("{tank}:{rating}");
                out.insert(key, json!({
                    "tank": tank,
                    "rating": rating,
                    "role": info.extra.get("bot_loadout_role").cloned().unwrap_or(Value::Null),
                    "guild": info.guild,
                    "crystals": info.crystals,
                    "military": info.extra.get("military").cloned().unwrap_or(Value::Null),
                    "military_star": info.extra.get("military_star").cloned().unwrap_or(Value::Null),
                    "full": info.extra.get("bot_rank_full").cloned().unwrap_or(json!(false)),
                }));
            }
        }
        std::fs::write(out_path, Value::Object(out).to_string()).expect("write loadout dump");
    }

    #[test]
    fn loads_crystals_military_guild_and_strength_from_db() {
        let src = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("bangbang_test.sqlite3");
        if !src.is_file() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_loadout_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        std::fs::copy(&src, &tmp).expect("copy db");
        let db = DbStore::open(&tmp).expect("open db");
        db.with_conn(|c| data::init(c))
            .expect("init engine templates");

        // Find an existing profile or register one
        let sess = db
            .register("loadout_tester", "secret123")
            .expect("register");
        let pid = sess.profile_id;

        // Seed: strengthen=5 on Iron Man (10000001), level=6 (5 military stars), crystal board 1 with a real crystal item
        let sample_crystal_id: i64 = db
            .with_conn(|c| {
                let cat = load_catalog(c);
                Ok(cat.crystal_gems.keys().copied().next().unwrap_or(0))
            })
            .unwrap();
        assert!(
            sample_crystal_id > 0,
            "expected crystals in ItemTemplate_table.xml"
        );

        db.with_conn_mut(|c| {
            // Ensure garage row exists for tank 10000001 with level 6, strength 5, crystal_scheme_id 1
            let _ = c.execute("DELETE FROM garage WHERE profile_id=?1", params![pid as i64]);
            let gdata = json!({
                "tank_id": 10000001,
                "level": 6,
                "strength": 5,
                "skin_id": 1000000101,
                "halo_id": 2900001,
                "crystal_scheme_id": 1,
                "cont_type": 0,
            });
            c.execute(
                "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, 0, 'test-u1', 10000001, ?2)",
                params![pid as i64, gdata.to_string()],
            ).map_err(|e| e.to_string())?;

            // Save crystal board 1 with 2 copies of sample_crystal_id
            let mut items = vec![0i64; 30];
            items[0] = sample_crystal_id;
            items[1] = sample_crystal_id;
            let cprof = json!({ "boards": { "1": { "name": "B1", "items": items } }, "rolls": [0, 0] });
            let ckey = py_storage::setting_key(pid, "crystal_profile");
            c.execute(
                "INSERT INTO settings(name, value) VALUES(?1, ?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
                params![ckey, cprof.to_string()],
            ).map_err(|e| e.to_string())?;
            Ok(())
        }).expect("seed loadout");

        let info = load_player_info(&db, pid, "loadout_tester", 10000001, 1, 0, 0);
        assert_eq!(info.tank_level, 6);
        assert_eq!(info.tank_strength, 5);
        assert_eq!(info.tank_ext, 1000000101);
        assert_eq!(info.int("halo_id"), 2900001);
        assert_eq!(info.int("military_star"), 5);
        assert!(!info.crystals.is_empty(), "crystals should be populated");

        let mil = info.extra.get("military").unwrap();
        assert_eq!(mil["rank"], 2);
        assert_eq!(
            mil["attributes"],
            json!([
                [1, 1, "1.6"],
                [3, 1, "1.6"],
                [6, 1, "1.6"],
                [7, 1, "1.6"],
                [12, 1, "24"]
            ])
        );
        let mil25 = db.with_conn(|c| Ok(military_battle_build(c, 25))).unwrap();
        assert_eq!(mil25["rank"], 6);
        assert_eq!(
            mil25["attributes"],
            json!([
                [1, 1, "8.4"],
                [3, 1, "8.4"],
                [6, 1, "8.8"],
                [7, 1, "8.4"],
                [12, 1, "120"]
            ])
        );

        // Verify engine::loadouts::apply_flat_bonuses actually increases stats over base
        let base_stats = data::tank_stats(10000001, 6, 5);
        let mut boosted = base_stats.clone();
        loadouts::apply_flat_bonuses(&mut boosted, 1, &info);
        let base_hp = ds(base_stats.get("iHp").map(|s| s.as_str()).unwrap_or("0"));
        let boosted_hp = ds(boosted.get("iHp").map(|s| s.as_str()).unwrap_or("0"));
        let base_atk = ds(base_stats.get("iAttack").map(|s| s.as_str()).unwrap_or("0"));
        let boosted_atk = ds(boosted.get("iAttack").map(|s| s.as_str()).unwrap_or("0"));
        assert!(
            boosted_hp > base_hp || boosted_atk > base_atk,
            "loadout flat bonuses must boost tank stats"
        );

        // Verify bot_loadouts: opted-in bot gets crystals, max military, guild passives and becomes eligible
        let mut bot_info = Info {
            acct_id: 90001,
            name: "Bot Iron".into(),
            tank_id: 10000001,
            tank_level: 6,
            human: false,
            in_room: true,
            ..Default::default()
        };
        apply_bot_loadout(
            &db,
            2,
            &mut bot_info,
            &json!({
                "bot_guild": true,
                "bot_crystals": true,
                "bot_military": true,
            }),
        );
        assert!(loadouts::eligible_info(2, &bot_info));
        assert!(
            !bot_info.crystals.is_empty(),
            "bot should get 30-slot level-5 crystals"
        );
        assert!(
            !bot_info.guild.is_null(),
            "bot should get 5 max-level guild skills"
        );
        assert!(
            bot_info.int("military_star") > 0,
            "bot should get maximum military rank stars"
        );

        let mut silver_bot = Info {
            acct_id: 90002,
            name: "Bot Silver".into(),
            tank_id: 10000001,
            tank_level: 5,
            human: false,
            in_room: true,
            ..Default::default()
        };
        apply_ranked_bot_loadout(&db, 4, &mut silver_bot, &json!({"ranked": true}), 1150);
        assert!(silver_bot.guild.is_null());
        assert!(silver_bot.crystals.is_empty());
        assert_eq!(silver_bot.int("military_star"), 0);

        let mut gold_bot = Info {
            acct_id: 90003,
            name: "Bot Gold".into(),
            tank_id: 10000001,
            tank_level: 5,
            human: false,
            in_room: true,
            ..Default::default()
        };
        apply_ranked_bot_loadout(&db, 5, &mut gold_bot, &json!({"ranked": true}), 1300);
        assert_eq!(gold_bot.extra.get("bot_rank_full"), Some(&json!(true)));
        assert!(!gold_bot.guild.is_null());
        assert!(!gold_bot.crystals.is_empty());
        assert!(gold_bot.int("military_star") > 0);

        // Verify Groot (10000002) fallback to Teddy (10000032) recommendation
        let mut groot_info = Info {
            tank_id: 10000002,
            tank_level: 6,
            human: false,
            in_room: true,
            ..Default::default()
        };
        apply_bot_loadout(&db, 3, &mut groot_info, &json!({ "bot_crystals": true }));
        assert!(
            !groot_info.crystals.is_empty(),
            "Groot fallback recommendation should populate crystals"
        );

        // Verify bot cosmetics roll picks a valid halo
        roll_bot_cosmetics(&mut groot_info, 12345, false);
        let rolled_halo = groot_info.int("halo_id") as u32;
        assert!(rolled_halo == 0 || SUPPORTED_HALOS.contains(&rolled_halo));

        let _ = std::fs::remove_file(&tmp);
    }
}
