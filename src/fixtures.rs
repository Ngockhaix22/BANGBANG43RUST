//! Read-only reference fixture & catalog loader pointing inside `d:\BANGBANG_RUST\fixtures\bangbang_ref\`.
//! Loads real tank definitions, balance overrides, skill cooldowns/names, map choices, and bot cosmetics
//! with safe fallbacks if any fixture file is absent.

use serde_json::Value;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

pub const DEFAULT_TANK_ID: u32 = 10000001; // Iron Man in tank_catalog.json
pub const DEFAULT_MAP_ID: u32 = 12; // Tinh Khoáng in m810_modes_catalog.json
pub const DEFAULT_AVATAR_ID: u32 = 2801001; // Fallback in bot_cosmetic_catalog.json

/// Returns the local fixture root (`BANGBANG_FIXTURES_DIR` override or `<crate>/fixtures/bangbang_ref`).
pub fn fixture_root() -> PathBuf {
    if let Ok(custom) = env::var("BANGBANG_FIXTURES_DIR") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("bangbang_ref")
}

/// Safely reads and parses a JSON fixture relative to `root`. Returns `None` if missing or invalid.
pub fn load_json_from(root: &Path, rel_path: &str) -> Option<Value> {
    let path = root.join(rel_path);
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Convenience wrapper using the default `fixture_root()`.
pub fn load_json(rel_path: &str) -> Option<Value> {
    load_json_from(&fixture_root(), rel_path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDef {
    pub skill_id: u32,
    pub name: String,
    pub cooldown_ms: u32,
    pub mp_cost: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TankDef {
    pub tank_id: u32,
    pub name: String,
    pub max_hp: i32,
    pub max_mp: i32,
    pub speed: f32,
    pub default_shield: i32,
    pub skill_basic_id: u32,
    pub skill_passive_id: u32,
    pub skill_e: SkillDef,
    pub skill_space: SkillDef,
    pub skill_r: SkillDef,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapAiProfile {
    pub map_id: u32,
    pub name: String,
    pub arena_half_size: f32,
    pub engage_range: f32,
    pub preferred_distance: f32,
    pub objective_waypoints: Vec<(f32, f32)>,
}

impl MapAiProfile {
    /// Returns tactical AI profile for supported maps, including heavy maps 12, 17, 19, 21, 50.
    pub fn for_map(map_id: u32) -> Self {
        match map_id {
            17 => Self {
                map_id: 17,
                name: "Heavy Map 17".to_string(),
                arena_half_size: 620.0,
                engage_range: 380.0,
                preferred_distance: 210.0,
                objective_waypoints: vec![(0.0, 0.0), (-200.0, 140.0), (200.0, -140.0)],
            },
            19 => Self {
                map_id: 19,
                name: "Heavy Map 19".to_string(),
                arena_half_size: 640.0,
                engage_range: 400.0,
                preferred_distance: 220.0,
                objective_waypoints: vec![(0.0, -160.0), (0.0, 160.0), (0.0, 0.0)],
            },
            21 => Self {
                map_id: 21,
                name: "Heavy Map 21".to_string(),
                arena_half_size: 600.0,
                engage_range: 360.0,
                preferred_distance: 190.0,
                objective_waypoints: vec![(-180.0, 0.0), (180.0, 0.0), (0.0, 0.0)],
            },
            50 => Self {
                map_id: 50,
                name: "Thị Trấn Ánh Dương".to_string(),
                arena_half_size: 650.0,
                engage_range: 410.0,
                preferred_distance: 230.0,
                objective_waypoints: vec![(0.0, 0.0), (-240.0, -120.0), (240.0, 120.0)],
            },
            _ => Self {
                map_id,
                name: "Tinh Khoáng".to_string(),
                arena_half_size: 500.0,
                engage_range: 350.0,
                preferred_distance: 180.0,
                objective_waypoints: vec![(0.0, 0.0), (-160.0, 0.0), (160.0, 0.0)],
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapChoice {
    pub map_id: u32,
    pub mode: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct GameCatalog {
    pub tanks: HashMap<u32, TankDef>,
    pub skills: HashMap<u32, SkillDef>,
    pub maps: Vec<MapChoice>,
    pub bot_skins: HashMap<u32, Vec<u32>>,
    pub bot_avatars: Vec<u32>,
}

impl GameCatalog {
    /// Returns a process-wide cached `GameCatalog` loaded from `fixture_root()`.
    pub fn shared() -> Arc<Self> {
        static CACHE: OnceLock<Arc<GameCatalog>> = OnceLock::new();
        Arc::clone(CACHE.get_or_init(|| Arc::new(Self::load_from(&fixture_root()))))
    }

    /// Loads real catalogs (`tank_catalog.json`, `tank_balance.json`, `m810_modes_catalog.json`,
    /// `bot_cosmetic_catalog.json`) with safe fallbacks if files are missing.
    pub fn load_from(root: &Path) -> Self {
        let mut skills: HashMap<u32, SkillDef> = HashMap::new();
        let mut maps: Vec<MapChoice> = Vec::new();

        // 1. Load skills & maps from `www/html5/m810_modes_catalog.json`
        if let Some(modes_json) = load_json_from(root, "www/html5/m810_modes_catalog.json") {
            if let Some(st) = modes_json.get("skillText").and_then(|v| v.as_object()) {
                for (k, v) in st {
                    if let Ok(skill_id) = k.parse::<u32>() {
                        let name = v
                            .get("name")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        let cooldown_ms =
                            v.get("cooldownMs").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let mp_cost = v.get("mpCost").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                        skills.insert(
                            skill_id,
                            SkillDef {
                                skill_id,
                                name,
                                cooldown_ms,
                                mp_cost,
                            },
                        );
                    }
                }
            }
            if let Some(mc) = modes_json.get("mapChoices").and_then(|v| v.as_array()) {
                for item in mc {
                    if let Some(map_id) = item.get("mapId").and_then(|x| x.as_u64()) {
                        maps.push(MapChoice {
                            map_id: map_id as u32,
                            mode: item
                                .get("mode")
                                .and_then(|x| x.as_str())
                                .unwrap_or("base_mineral")
                                .to_string(),
                            name: item
                                .get("name")
                                .and_then(|x| x.as_str())
                                .unwrap_or("Arena")
                                .to_string(),
                        });
                    }
                }
            }
        }
        if maps.is_empty() {
            maps.push(MapChoice {
                map_id: DEFAULT_MAP_ID,
                mode: "base_mineral".to_string(),
                name: "Tinh Khoáng".to_string(),
            });
        }

        // 1b. Load real per-tank skill map & SkillTemplate cooldowns from `data/tank_skills_map.json`
        let mut tank_skill_slots: HashMap<u32, (u32, u32, u32, u32, u32)> = HashMap::new();
        if let Some(tsm) = load_json_from(root, "data/tank_skills_map.json") {
            if let Some(sk_obj) = tsm.get("skills").and_then(|v| v.as_object()) {
                for (k, v) in sk_obj {
                    if let Ok(skill_id) = k.parse::<u32>() {
                        let cd = v.get("cooldownMs").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let mp = v.get("mpCost").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                        let nm = v
                            .get("name")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        skills
                            .entry(skill_id)
                            .and_modify(|e| {
                                if e.cooldown_ms == 0 && cd > 0 {
                                    e.cooldown_ms = cd;
                                }
                                if e.mp_cost == 0 && mp > 0 {
                                    e.mp_cost = mp;
                                }
                                if e.name.is_empty() && !nm.is_empty() {
                                    e.name = nm.clone();
                                }
                            })
                            .or_insert(SkillDef {
                                skill_id,
                                name: nm,
                                cooldown_ms: cd,
                                mp_cost: mp,
                            });
                    }
                }
            }
            if let Some(t_obj) = tsm.get("tanks").and_then(|v| v.as_object()) {
                for (k, v) in t_obj {
                    if let Ok(tid) = k.parse::<u32>() {
                        let basic = v.get("basic").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let e_id = v.get("e").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let sp_id = v.get("space").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let p_id = v.get("passive").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        let r_id = v.get("r").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                        tank_skill_slots.insert(tid, (basic, e_id, sp_id, p_id, r_id));
                    }
                }
            }
        }

        // Helper to resolve a skill from catalog or fallback
        let resolve_skill =
            |id: u32, fallback_name: &str, fallback_cd_ms: u32, fallback_mp: i32| {
                let mut def = skills.get(&id).cloned().unwrap_or(SkillDef {
                    skill_id: id,
                    name: fallback_name.to_string(),
                    cooldown_ms: fallback_cd_ms,
                    mp_cost: fallback_mp,
                });
                if def.cooldown_ms == 0 {
                    def.cooldown_ms = fallback_cd_ms;
                }
                def
            };

        // 2. Load tank names from `www/html5/tank_catalog.json`
        let mut tanks: HashMap<u32, TankDef> = HashMap::new();
        if let Some(tank_json) = load_json_from(root, "www/html5/tank_catalog.json") {
            if let Some(obj) = tank_json.as_object() {
                for (k, v) in obj {
                    if let Ok(tank_id) = k.parse::<u32>() {
                        let name = v
                            .get("name")
                            .and_then(|x| x.as_str())
                            .unwrap_or("Tank")
                            .to_string();
                        let (basic_id, e_id, sp_id, passive_id, r_id) =
                            if let Some(&(b, e, sp, p, r)) = tank_skill_slots.get(&tank_id) {
                                (
                                    if b > 0 { b } else { 363100 },
                                    if e > 0 { e } else { 363201 },
                                    if sp > 0 { sp } else { 363301 },
                                    p,
                                    if r > 0 { r } else { 363401 },
                                )
                            } else if tank_id == DEFAULT_TANK_ID {
                                (363100, 363201, 363301, 363101, 363401)
                            } else {
                                (301100, 301201, 301301, 301101, 301401)
                            };
                        tanks.insert(
                            tank_id,
                            TankDef {
                                tank_id,
                                name,
                                max_hp: 1000,
                                max_mp: 200,
                                speed: 180.0,
                                default_shield: 100,
                                skill_basic_id: basic_id,
                                skill_passive_id: passive_id,
                                skill_e: resolve_skill(e_id, "Skill E", 8000, 0),
                                skill_space: resolve_skill(sp_id, "Skill Space", 20000, 0),
                                skill_r: resolve_skill(r_id, "Skill R", 6000, 0),
                            },
                        );
                    }
                }
            }
        }

        // Also register any extra tanks present in `tank_skills_map.json` (e.g. custom tanks 10000118..10000121)
        for (&tank_id, &(b, e, sp, p, r)) in &tank_skill_slots {
            tanks.entry(tank_id).or_insert_with(|| TankDef {
                tank_id,
                name: format!("Tank_{tank_id}"),
                max_hp: 1000,
                max_mp: 200,
                speed: 180.0,
                default_shield: 100,
                skill_basic_id: if b > 0 { b } else { 363100 },
                skill_passive_id: p,
                skill_e: resolve_skill(if e > 0 { e } else { 363201 }, "Skill E", 8000, 0),
                skill_space: resolve_skill(
                    if sp > 0 { sp } else { 363301 },
                    "Skill Space",
                    20000,
                    0,
                ),
                skill_r: resolve_skill(if r > 0 { r } else { 363401 }, "Skill R", 6000, 0),
            });
        }

        // Ensure default tank always exists even without fixtures
        tanks.entry(DEFAULT_TANK_ID).or_insert_with(|| TankDef {
            tank_id: DEFAULT_TANK_ID,
            name: "Iron Man".to_string(),
            max_hp: 1000,
            max_mp: 200,
            speed: 180.0,
            default_shield: 100,
            skill_basic_id: 363100,
            skill_passive_id: 363101,
            skill_e: resolve_skill(363201, "Đạn Không Kích", 8000, 0),
            skill_space: resolve_skill(363301, "Tia Tan Rã", 20000, 0),
            skill_r: resolve_skill(363401, "Hạt Năng Lượng", 6000, 0),
        });

        // 3. Apply per-tank balance overrides from `data/tank_balance.json`
        if let Some(bal_json) = load_json_from(root, "data/tank_balance.json") {
            if let Some(bal_tanks) = bal_json.get("tanks").and_then(|v| v.as_object()) {
                for (k, v) in bal_tanks {
                    if let Ok(tank_id) = k.parse::<u32>() {
                        if let Some(tank) = tanks.get_mut(&tank_id) {
                            if let Some(hp) = v
                                .get("max_hp")
                                .or_else(|| v.get("maxHp"))
                                .and_then(|x| x.as_i64())
                            {
                                tank.max_hp = hp.max(1) as i32;
                            }
                            if let Some(mp) = v
                                .get("max_mp")
                                .or_else(|| v.get("maxMp"))
                                .and_then(|x| x.as_i64())
                            {
                                tank.max_mp = mp.max(0) as i32;
                            }
                            if let Some(spd) = v.get("speed").and_then(|x| x.as_f64()) {
                                tank.speed = spd.max(10.0) as f32;
                            }
                            if let Some(sh) = v.get("shield").and_then(|x| x.as_i64()) {
                                tank.default_shield = sh.max(0) as i32;
                            }
                        }
                    }
                }
            }
        }

        // 4. Load bot cosmetics (skins + avatars) from `server/bot_cosmetic_catalog.json`
        let mut bot_skins: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut bot_avatars: Vec<u32> = Vec::new();
        if let Some(bot_json) = load_json_from(root, "server/bot_cosmetic_catalog.json") {
            if let Some(skins) = bot_json.get("skins").and_then(|v| v.as_object()) {
                for (k, v) in skins {
                    if let (Ok(tid), Some(arr)) = (k.parse::<u32>(), v.as_array()) {
                        let list: Vec<u32> = arr
                            .iter()
                            .filter_map(|x| x.as_u64().map(|n| n as u32))
                            .collect();
                        bot_skins.insert(tid, list);
                    }
                }
            }
            if let Some(av) = bot_json.get("avatars").and_then(|v| v.as_array()) {
                bot_avatars = av
                    .iter()
                    .filter_map(|x| x.as_u64().map(|n| n as u32))
                    .collect();
            }
        }
        if bot_avatars.is_empty() {
            bot_avatars.push(DEFAULT_AVATAR_ID);
        }

        Self {
            tanks,
            skills,
            maps,
            bot_skins,
            bot_avatars,
        }
    }

    pub fn tank_or_default(&self, tank_id: u32) -> &TankDef {
        self.tanks
            .get(&tank_id)
            .or_else(|| self.tanks.get(&DEFAULT_TANK_ID))
            .expect("default tank always present")
    }

    pub fn default_map_id(&self) -> u32 {
        self.maps
            .first()
            .map(|m| m.map_id)
            .unwrap_or(DEFAULT_MAP_ID)
    }

    pub fn default_avatar_id(&self) -> u32 {
        self.bot_avatars
            .first()
            .copied()
            .unwrap_or(DEFAULT_AVATAR_ID)
    }

    pub fn starter_garage_tanks(&self) -> Vec<u32> {
        let preferred = [10000001u32, 10000002, 10000003, 10000019, 10000031];
        let mut out: Vec<u32> = preferred
            .into_iter()
            .filter(|id| self.tanks.contains_key(id) && crate::engine::kits::is_ported(*id as i64))
            .collect();
        if out.is_empty() {
            out.push(DEFAULT_TANK_ID);
        }
        out
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FixtureSummary {
    pub fixture_root_exists: bool,
    pub has_tank_catalog: bool,
    pub has_skill_names: bool,
    pub has_modes_catalog: bool,
    pub has_world_boss_map: bool,
    pub has_protocol_refs: bool,
}

/// Inspects the local reference fixture directory with safe fallback when files are absent.
pub fn inspect_fixtures(root: &Path) -> FixtureSummary {
    if !root.is_dir() {
        return FixtureSummary::default();
    }
    let has_tank_catalog = load_json_from(root, "www/html5/tank_catalog.json").is_some();
    let has_skill_names = load_json_from(root, "www/html5/m71_skill_name_catalog.json").is_some();
    let has_modes_catalog = load_json_from(root, "www/html5/m810_modes_catalog.json").is_some();
    let has_world_boss_map = load_json_from(root, "server/world_boss_map_40002.json").is_some();
    let has_protocol_refs = [
        "www/html5/sixcube.js",
        "www/html5/protocol.js",
        "www/html5/room_protocol.js",
        "www/html5/scene_protocol.js",
        "www/html5/combat_protocol.js",
        "www/html5/m81337_rooms_protocol.js",
    ]
    .iter()
    .all(|p| root.join(p).is_file());

    FixtureSummary {
        fixture_root_exists: true,
        has_tank_catalog,
        has_skill_names,
        has_modes_catalog,
        has_world_boss_map,
        has_protocol_refs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_copied_reference_fixtures_inside_rust_repo() {
        let root = fixture_root();
        let summary = inspect_fixtures(&root);
        assert!(
            summary.fixture_root_exists,
            "fixtures/bangbang_ref should exist"
        );
        assert!(summary.has_tank_catalog);
        assert!(summary.has_skill_names);
        assert!(summary.has_modes_catalog);
        assert!(summary.has_world_boss_map);
        assert!(summary.has_protocol_refs);

        let catalog = GameCatalog::load_from(&root);
        assert!(
            catalog.tanks.len() >= 50,
            "expected real tank_catalog entries"
        );
        let ironman = catalog.tank_or_default(10000001);
        assert_eq!(ironman.name, "Iron Man");
        assert_eq!(ironman.skill_e.skill_id, 363201);
        assert_eq!(ironman.skill_e.cooldown_ms, 8000);
        assert_eq!(ironman.skill_space.skill_id, 363301);
        assert_eq!(ironman.skill_space.cooldown_ms, 20000);
        assert_eq!(ironman.skill_r.skill_id, 363401);
        assert_eq!(ironman.skill_r.cooldown_ms, 6000);
        assert_eq!(catalog.default_map_id(), 12);
        assert_eq!(catalog.default_avatar_id(), 2801001);
    }

    #[test]
    fn fallback_safely_when_fixture_missing() {
        let missing = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/__nonexistent__");
        let summary = inspect_fixtures(&missing);
        assert_eq!(summary, FixtureSummary::default());
        assert!(load_json_from(&missing, "www/html5/tank_catalog.json").is_none());

        let fallback_cat = GameCatalog::load_from(&missing);
        assert_eq!(fallback_cat.tank_or_default(10000001).name, "Iron Man");
        assert_eq!(fallback_cat.default_map_id(), DEFAULT_MAP_ID);
    }
}
