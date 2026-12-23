//! L8 — Battle persistence & crash recovery (`server/battle_persistence.py` + `multiplayer_matches`).
//!
//! Versioned data-only JSON checkpoints with full timestamp rebasing (`delta = now - saved_at`)
//! so server downtime is completely invisible to in-flight bullets, cooldowns, buffs, shields,
//! respawns, PK match clocks, RNG state, and pending event heaps.

use super::arena::{
    Actor, ActorExt, Arena, AthenaGrant, Ev, Flight, Hostage, Info, Kind, Pending, Pk, WaterReclip,
};
use super::geometry::BattleMap;
use super::heapq;
use super::kits;
use super::num::{Dec, School, Shield};
use crate::db::DbStore;
use indexmap::IndexMap;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;

pub const VERSION: u32 = 1;

/// SQLite DDL matching `server/multiplayer_battle.py::DDL` 1:1.
pub const MULTIPLAYER_MATCHES_DDL: &str = "CREATE TABLE IF NOT EXISTS multiplayer_matches (
    room_id INTEGER PRIMARY KEY,
    match_uuid TEXT UNIQUE NOT NULL,
    phase TEXT NOT NULL,
    state TEXT NOT NULL,
    arena TEXT,
    updated_ms INTEGER NOT NULL
)";

#[derive(Clone, Debug)]
pub struct PersistedMatch {
    pub room_id: u64,
    pub match_uuid: String,
    pub phase: String,
    pub state_json: String,
    pub arena_json: Option<String>,
    pub updated_ms: i64,
}

/// Timestamp keys rebased recursively inside JSON `context` / `Custom` payloads.
const TIME_KEYS: &[&str] = &[
    "forced_until",
    "e_second_until",
    "r_next_charge",
    "e_next_charge",
    "combo_until",
    "begin",
    "finish",
    "previous",
    "began",
    "end",
    "passive_ready_at",
    "counter_ready_at",
    "next_tick_at",
    "rage_until",
    "space_next_charge",
    "next_stack_at",
    "phase_end",
    "phase_gap",
    "portal_safe_until",
    "dora_next_tick",
    "used_at",
    "copied_at",
    "pk_safe_until",
    "notice_at",
    "observed_at",
    "repath_at",
    "respawn_at",
    "hit_at",
    "kill_at",
    "repair_ready_at",
    "match_started_at",
    "round_reset_at",
    "collapse_at",
    "collapse_tick_at",
    "vent_due_at",
    "vent_burst_at",
    "vent_end_at",
    "vent_tick_at",
    "beam_aim_at",
    "weather_hold_until",
    "repair_check_at",
    "crystal_heal_at",
    "guild_ready_at",
    "turret_next_shot_at",
    "capture_started_at",
    "score_due_at",
    "intro_until",
    "flag_order_until",
    "avoid_allies_until",
    "avoid_repath_at",
    "spawn_due_at",
    "wave_due_at",
    "air_drop_due_at",
    "quest_due_at",
    "energy_ready_at",
    "electric_ready_at",
    "portal_ready_at",
    "time_combat_until",
    "e_gap_until",
    "energy_end_at",
    "wb_cycle_at",
    "wb_cast_until",
    "wb_weak_until",
    "wb_life_end_at",
    "elite_plan_at",
    "elite_order_until",
    "elite_target_until",
    "elite_retreat_until",
    "due_at",
    "ready_at",
    "pve_last_walk_at",
];

#[inline]
pub fn shift_ms(v: i64, delta: i64) -> i64 {
    if v != 0 && v != i64::MAX {
        v.saturating_add(delta)
    } else {
        v
    }
}

pub fn rebase_json_times(v: &Value, delta: i64) -> Value {
    if delta == 0 {
        return v.clone();
    }
    match v {
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, val) in map {
                if TIME_KEYS.contains(&k.as_str()) {
                    if let Some(n) = val.as_i64() {
                        out.insert(k.clone(), json!(shift_ms(n, delta)));
                        continue;
                    }
                }
                out.insert(k.clone(), rebase_json_times(val, delta));
            }
            Value::Object(out)
        }
        Value::Array(arr) => {
            Value::Array(arr.iter().map(|x| rebase_json_times(x, delta)).collect())
        }
        other => other.clone(),
    }
}

pub mod dec_serde {
    use super::Dec;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::str::FromStr;

    pub fn serialize<S: Serializer>(d: &Dec, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&d.to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Dec, D::Error> {
        let s = String::deserialize(d)?;
        Dec::from_str(&s).map_err(serde::de::Error::custom)
    }
}

pub mod opt_dec_serde {
    use super::Dec;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::str::FromStr;

    pub fn serialize<S: Serializer>(d: &Option<Dec>, s: S) -> Result<S::Ok, S::Error> {
        match d {
            Some(v) => s.serialize_some(&v.to_string()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Dec>, D::Error> {
        let opt = Option::<String>::deserialize(d)?;
        match opt {
            Some(s) => Dec::from_str(&s)
                .map(Some)
                .map_err(serde::de::Error::custom),
            None => Ok(None),
        }
    }
}

fn dec_to_json(d: Dec) -> Value {
    Value::String(d.to_string())
}

fn dec_from_json(v: &Value) -> Dec {
    match v {
        Value::String(s) => Dec::from_str(s).unwrap_or(Dec::ZERO),
        Value::Number(n) => n
            .as_i64()
            .map(Dec::from)
            .or_else(|| n.as_f64().and_then(|f| Dec::from_str(&f.to_string()).ok()))
            .unwrap_or(Dec::ZERO),
        _ => Dec::ZERO,
    }
}

fn school_to_str(s: School) -> &'static str {
    match s {
        School::Physical => "physical",
        School::Energy => "energy",
        School::True => "true",
    }
}

fn dump_info(info: &Info) -> Value {
    json!({
        "acct_id": info.acct_id,
        "name": info.name,
        "tank_id": info.tank_id,
        "tank_level": info.tank_level,
        "tank_strength": info.tank_strength,
        "tank_ext": info.tank_ext,
        "human": info.human,
        "in_room": info.in_room,
        "spawn_index": info.spawn_index,
        "crystals": info.crystals.iter().map(|(a, k, v)| json!([a, k, dec_to_json(*v)])).collect::<Vec<_>>(),
        "guild": info.guild,
        "battle_level": info.battle_level,
        "battle_exp": info.battle_exp,
        "extra": Value::Object(info.extra.clone()),
    })
}

fn restore_info(v: &Value) -> Info {
    let crystals = v
        .get("crystals")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|row| {
                    let a = row.as_array()?;
                    Some((
                        a.first()?.as_i64()?,
                        a.get(1)?.as_i64()?,
                        dec_from_json(a.get(2)?),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    Info {
        acct_id: v.get("acct_id").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        name: v
            .get("name")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        tank_id: v
            .get("tank_id")
            .and_then(|x| x.as_i64())
            .unwrap_or(10000001),
        tank_level: v.get("tank_level").and_then(|x| x.as_i64()).unwrap_or(1),
        tank_strength: v.get("tank_strength").and_then(|x| x.as_i64()).unwrap_or(0),
        tank_ext: v.get("tank_ext").and_then(|x| x.as_i64()).unwrap_or(0),
        human: v.get("human").and_then(|x| x.as_bool()).unwrap_or(false),
        in_room: v.get("in_room").and_then(|x| x.as_bool()).unwrap_or(true),
        spawn_index: v.get("spawn_index").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
        crystals,
        guild: v.get("guild").cloned().unwrap_or(Value::Null),
        battle_level: v.get("battle_level").and_then(|x| x.as_i64()).unwrap_or(1),
        battle_exp: v.get("battle_exp").and_then(|x| x.as_i64()).unwrap_or(0),
        extra: v
            .get("extra")
            .and_then(|x| x.as_object())
            .cloned()
            .unwrap_or_default(),
    }
}

fn dump_flight(f: &Flight) -> Value {
    let mut hits: Vec<(u32, u32)> = f.hits.iter().copied().collect();
    hits.sort();
    json!({
        "kind": f.kind,
        "id": f.id,
        "start": [f.start.0, f.start.1],
        "end": [f.end.0, f.end.1],
        "begin": f.begin,
        "finish": f.finish,
        "previous": f.previous,
        "raw": dec_to_json(f.raw),
        "school": school_to_str(f.school),
        "basic": f.basic,
        "template": f.template,
        "proc_": f.proc_,
        "source_generation": f.source_generation,
        "target": f.target,
        "target_generation": f.target_generation,
        "pos": [f.pos.0, f.pos.1],
        "speed": f.speed,
        "attacker_ap": f.attacker_ap.map(dec_to_json),
        "lifesteal": dec_to_json(f.lifesteal),
        "reflected": f.reflected,
        "power": dec_to_json(f.power),
        "hits": hits,
        "through_walls": f.through_walls,
        "attack_key": [f.attack_key.0, f.attack_key.1, f.attack_key.2, f.attack_key.3],
        "hp_fraction": f.hp_fraction.map(dec_to_json),
        "critical_display": f.critical_display,
        "context": f.context,
    })
}

fn restore_flight(v: &Value, delta: i64) -> Flight {
    let pt = |k: &str| {
        let a = v.get(k).and_then(|x| x.as_array());
        (
            a.and_then(|arr| arr.first()?.as_f64()).unwrap_or(0.0),
            a.and_then(|arr| arr.get(1)?.as_f64()).unwrap_or(0.0),
        )
    };
    let hits: HashSet<(u32, u32)> = v
        .get("hits")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((a.first()?.as_u64()? as u32, a.get(1)?.as_u64()? as u32))
                })
                .collect()
        })
        .unwrap_or_default();
    let ak = v
        .get("attack_key")
        .and_then(|x| x.as_array())
        .map(|a| {
            (
                a.first().and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                a.get(1).and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                a.get(2).and_then(|x| x.as_i64()).unwrap_or(0),
                a.get(3).and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            )
        })
        .unwrap_or((0, 0, 0, 0));
    Flight {
        kind: v
            .get("kind")
            .and_then(|x| x.as_str())
            .unwrap_or("bullet")
            .to_string(),
        id: v.get("id").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        start: pt("start"),
        end: pt("end"),
        begin: shift_ms(v.get("begin").and_then(|x| x.as_i64()).unwrap_or(0), delta),
        finish: shift_ms(v.get("finish").and_then(|x| x.as_i64()).unwrap_or(0), delta),
        previous: shift_ms(
            v.get("previous").and_then(|x| x.as_i64()).unwrap_or(0),
            delta,
        ),
        raw: v.get("raw").map(dec_from_json).unwrap_or(Dec::ZERO),
        school: School::parse(
            v.get("school")
                .and_then(|x| x.as_str())
                .unwrap_or("physical"),
        ),
        basic: v.get("basic").and_then(|x| x.as_bool()).unwrap_or(false),
        template: v.get("template").and_then(|x| x.as_i64()).unwrap_or(0),
        proc_: v.get("proc_").and_then(|x| x.as_bool()).unwrap_or(false),
        source_generation: v
            .get("source_generation")
            .and_then(|x| x.as_u64())
            .unwrap_or(0) as u32,
        target: v.get("target").and_then(|x| x.as_u64()).map(|n| n as u32),
        target_generation: v
            .get("target_generation")
            .and_then(|x| x.as_u64())
            .map(|n| n as u32),
        pos: pt("pos"),
        speed: v.get("speed").and_then(|x| x.as_i64()).unwrap_or(0),
        attacker_ap: v
            .get("attacker_ap")
            .filter(|x| !x.is_null())
            .map(dec_from_json),
        lifesteal: v.get("lifesteal").map(dec_from_json).unwrap_or(Dec::ZERO),
        reflected: v
            .get("reflected")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
        power: v.get("power").map(dec_from_json).unwrap_or(Dec::ZERO),
        hits,
        through_walls: v
            .get("through_walls")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
        attack_key: ak,
        hp_fraction: v
            .get("hp_fraction")
            .filter(|x| !x.is_null())
            .map(dec_from_json),
        critical_display: v
            .get("critical_display")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
        borrow_serial: v.get("borrow_serial").and_then(|x| x.as_u64()),
        context: v
            .get("context")
            .map(|c| rebase_json_times(c, delta))
            .unwrap_or(Value::Null),
    }
}

fn dump_kind(k: &Kind) -> Value {
    match k {
        Kind::Flight(f) => json!({"t": "flight", "f": dump_flight(f)}),
        Kind::Damage {
            generation,
            raw,
            buff_id,
            version,
            target,
            source_generation,
        } => json!({
            "t": "damage",
            "generation": generation,
            "raw": dec_to_json(*raw),
            "buff_id": buff_id,
            "version": version,
            "target": target,
            "source_generation": source_generation,
        }),
        Kind::Respawn(gen) => json!({"t": "respawn", "gen": gen}),
        Kind::Unbuff((aid, bid), inst) => {
            json!({"t": "unbuff", "aid": aid, "bid": bid, "inst": inst})
        }
        Kind::ObjectExpire(oid) => json!({"t": "object_expire", "oid": oid}),
        Kind::MapAmmoShot(f) => json!({"t": "map_ammo_shot", "f": dump_flight(f)}),
        Kind::Custom(name, data) => json!({"t": "custom", "name": name, "data": data}),
    }
}

fn restore_kind(v: &Value, delta: i64) -> Result<Kind, String> {
    let tag = v
        .get("t")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "missing event kind tag".to_string())?;
    match tag {
        "flight" => Ok(Kind::Flight(Box::new(restore_flight(
            v.get("f").ok_or("missing flight")?,
            delta,
        )))),
        "damage" => Ok(Kind::Damage {
            generation: v.get("generation").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            raw: v.get("raw").map(dec_from_json).unwrap_or(Dec::ZERO),
            buff_id: v.get("buff_id").and_then(|x| x.as_i64()).unwrap_or(0),
            version: v.get("version").and_then(|x| x.as_i64()).unwrap_or(0),
            target: v.get("target").and_then(|x| x.as_u64()).map(|n| n as u32),
            source_generation: v
                .get("source_generation")
                .and_then(|x| x.as_u64())
                .map(|n| n as u32),
        }),
        "respawn" => Ok(Kind::Respawn(
            v.get("gen").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        )),
        "unbuff" => Ok(Kind::Unbuff(
            (
                v.get("aid").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                v.get("bid").and_then(|x| x.as_i64()).unwrap_or(0),
            ),
            v.get("inst").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        )),
        "object_expire" => Ok(Kind::ObjectExpire(
            v.get("oid").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        )),
        "map_ammo_shot" => Ok(Kind::MapAmmoShot(Box::new(restore_flight(
            v.get("f").ok_or("missing ammo flight")?,
            delta,
        )))),
        "custom" => Ok(Kind::Custom(
            v.get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            v.get("data")
                .map(|d| rebase_json_times(d, delta))
                .unwrap_or(Value::Null),
        )),
        other => Err(format!("unknown checkpoint event kind: {other}")),
    }
}

fn dump_actor(a: &Actor) -> Value {
    let shields: Vec<Value> = a
        .shields
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "remaining": dec_to_json(s.remaining),
                "school": s.school.map(school_to_str),
                "expires_ms": s.expires_ms,
            })
        })
        .collect();
    let motion = a
        .motion
        .map(|(s, d, b, e)| json!([[s.0, s.1], [d.0, d.1], b, e]));
    let ext = json!({
        "noel_box": a.ext.noel_box,
        "dora_travel": a.ext.dora_travel,
        "dracula_ritual": a.ext.dracula_ritual,
        "caocao_hostage": a.ext.caocao_hostage.as_ref().map(|h| json!({
            "serial": h.serial, "owner": h.owner, "generation": h.generation, "end": h.end
        })),
        "athena_shield": a.ext.athena_shield.as_ref().map(|g| json!({
            "owner": g.owner, "generation": g.generation, "absorbed": dec_to_json(g.absorbed), "step": dec_to_json(g.step)
        })),
        "water_motion_reclip": a.ext.water_motion_reclip.as_ref().map(|w| json!({
            "generation": w.generation,
            "motion": [[w.motion.0.0, w.motion.0.1], [w.motion.1.0, w.motion.1.1], w.motion.2, w.motion.3],
            "origin_motion": w.origin_motion.map(|m| json!([[m.0.0, m.0.1], [m.1.0, m.1.1], m.2, m.3])),
        })),
        "map_ammo": a.ext.map_ammo.map(|(t, c)| json!([t, c])),
        "map_ammo_shot": a.ext.map_ammo_shot.map(|(x, y, z, w)| json!([x, y, z, w])),
    });
    json!({
        "id": a.id,
        "info": dump_info(&a.info),
        "camp": a.camp,
        "stats": a.stats,
        "position": [a.position.0, a.position.1],
        "spawn": [a.spawn.0, a.spawn.1],
        "motion": motion,
        "motion_kind": a.motion_kind,
        "hp": dec_to_json(a.hp),
        "max_hp": dec_to_json(a.max_hp),
        "mp": a.mp,
        "generation": a.generation,
        "forced_until": a.forced_until,
        "cooldowns": a.cooldowns.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "last_speed": a.last_speed,
        "speed_lock": a.speed_lock,
        "buff_started": a.buff_started.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "buff_stacks": a.buff_stacks.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "buff_versions": a.buff_versions.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "buff_sources": a.buff_sources.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "shields": shields,
        "last_interval": a.last_interval,
        "last_attack": a.last_attack.map(|(t, s, g)| json!([t, s, g])),
        "respawn_at": a.respawn_at,
        "pk_safe_until": a.pk_safe_until,
        "crystal_crits": a.crystal_crits.iter().map(|((aid, seq), b)| json!([aid, seq, b])).collect::<Vec<_>>(),
        "crystal_heal_at": a.crystal_heal_at,
        "damage_credit": a.damage_credit.map(|(aid, g)| json!([aid, g])),
        "dash_id": a.dash_id,
        "map_rect": a.map_rect.map(|r| json!([r.0, r.1, r.2, r.3])),
        "map_shield_hits": a.map_shield_hits,
        "ext": ext,
        "kit_name": a.kit.name(),
        "kit_state": a.kit.dump_state(a.state.as_ref()),
    })
}

fn parse_motion(v: &Value, delta: i64) -> Option<((f64, f64), (f64, f64), i64, i64)> {
    let arr = v.as_array()?;
    let s = arr.first()?.as_array()?;
    let d = arr.get(1)?.as_array()?;
    Some((
        (s.first()?.as_f64()?, s.get(1)?.as_f64()?),
        (d.first()?.as_f64()?, d.get(1)?.as_f64()?),
        shift_ms(arr.get(2)?.as_i64()?, delta),
        shift_ms(arr.get(3)?.as_i64()?, delta),
    ))
}

fn restore_actor(v: &Value, delta: i64) -> Actor {
    let info = restore_info(v.get("info").unwrap_or(&Value::Null));
    let kit: &'static dyn kits::Kit = match v.get("kit_name").and_then(|x| x.as_str()) {
        Some("map_object") => &super::map_objects::MAP_OBJECT_KIT,
        Some("base_robot") => &super::modes::base::BASE_ROBOT_KIT,
        Some("tornado") => &super::modes::quicksand::TORNADO_KIT,
        Some("cow") => &super::modes::map_mechanics::COW_KIT,
        Some("totem") => &super::modes::map_mechanics::TOTEM_KIT,
        Some("map_spider") => &super::modes::map_mechanics::MINE_SPIDER_KIT,
        Some("bomb_cart") => &super::modes::escort::BOMB_CART_KIT,
        Some("world_boss_npc") => &super::modes::world_boss::WORLD_BOSS_NPC_KIT,
        _ => kits::kit_for(info.tank_id),
    };
    let stats: HashMap<String, String> = v
        .get("stats")
        .and_then(|x| x.as_object())
        .map(|m| {
            m.iter()
                .filter_map(|(k, val)| Some((k.clone(), val.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    let pt = |k: &str| {
        let a = v.get(k).and_then(|x| x.as_array());
        (
            a.and_then(|arr| arr.first()?.as_f64()).unwrap_or(0.0),
            a.and_then(|arr| arr.get(1)?.as_f64()).unwrap_or(0.0),
        )
    };
    let mut cooldowns = IndexMap::new();
    if let Some(arr) = v.get("cooldowns").and_then(|x| x.as_array()) {
        for pair in arr {
            if let Some(p) = pair.as_array() {
                if let (Some(k), Some(val)) = (
                    p.first().and_then(|x| x.as_u64()),
                    p.get(1).and_then(|x| x.as_i64()),
                ) {
                    cooldowns.insert(k as u8, shift_ms(val, delta));
                }
            }
        }
    }
    let mut buff_started = IndexMap::new();
    if let Some(arr) = v.get("buff_started").and_then(|x| x.as_array()) {
        for pair in arr {
            if let Some(p) = pair.as_array() {
                if let (Some(k), Some(val)) = (
                    p.first().and_then(|x| x.as_i64()),
                    p.get(1).and_then(|x| x.as_i64()),
                ) {
                    buff_started.insert(k, shift_ms(val, delta));
                }
            }
        }
    }
    let parse_i64_map = |k: &str| -> HashMap<i64, i64> {
        v.get(k)
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| {
                        let a = p.as_array()?;
                        Some((a.first()?.as_i64()?, a.get(1)?.as_i64()?))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let buff_sources: HashMap<i64, u32> = v
        .get("buff_sources")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((a.first()?.as_i64()?, a.get(1)?.as_u64()? as u32))
                })
                .collect()
        })
        .unwrap_or_default();
    let shields: Vec<Shield> = v
        .get("shields")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .map(|s| Shield {
                    id: s
                        .get("id")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string(),
                    remaining: s.get("remaining").map(dec_from_json).unwrap_or(Dec::ZERO),
                    school: s.get("school").and_then(|x| x.as_str()).map(School::parse),
                    expires_ms: shift_ms(
                        s.get("expires_ms").and_then(|x| x.as_i64()).unwrap_or(0),
                        delta,
                    ),
                })
                .collect()
        })
        .unwrap_or_default();
    let crystal_crits: HashMap<(u32, u64), bool> = v
        .get("crystal_crits")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((
                        (a.first()?.as_u64()? as u32, a.get(1)?.as_u64()?),
                        a.get(2)?.as_bool()?,
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let ext_v = v.get("ext").unwrap_or(&Value::Null);
    let ext = ActorExt {
        noel_box: ext_v
            .get("noel_box")
            .and_then(|x| x.as_u64())
            .map(|n| n as u32),
        dora_travel: ext_v.get("dora_travel").and_then(|x| x.as_u64()),
        dracula_ritual: ext_v.get("dracula_ritual").and_then(|x| x.as_u64()),
        caocao_hostage: ext_v
            .get("caocao_hostage")
            .and_then(|x| x.as_object())
            .map(|m| Hostage {
                serial: m.get("serial").and_then(|x| x.as_u64()).unwrap_or(0),
                owner: m.get("owner").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                generation: m.get("generation").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                end: shift_ms(m.get("end").and_then(|x| x.as_i64()).unwrap_or(0), delta),
            }),
        athena_shield: ext_v
            .get("athena_shield")
            .and_then(|x| x.as_object())
            .map(|m| AthenaGrant {
                owner: m.get("owner").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                generation: m.get("generation").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                absorbed: m.get("absorbed").map(dec_from_json).unwrap_or(Dec::ZERO),
                step: m.get("step").map(dec_from_json).unwrap_or(Dec::ZERO),
            }),
        water_motion_reclip: ext_v
            .get("water_motion_reclip")
            .and_then(|x| x.as_object())
            .and_then(|m| {
                Some(WaterReclip {
                    generation: m.get("generation")?.as_u64()? as u32,
                    motion: parse_motion(m.get("motion")?, delta)?,
                    origin_motion: m.get("origin_motion").and_then(|o| parse_motion(o, delta)),
                })
            }),
        map_ammo: ext_v
            .get("map_ammo")
            .and_then(|x| x.as_array())
            .and_then(|a| Some((a.first()?.as_i64()?, a.get(1)?.as_i64()? as i32))),
        map_ammo_shot: ext_v
            .get("map_ammo_shot")
            .and_then(|x| x.as_array())
            .and_then(|a| {
                Some((
                    a.first()?.as_u64()? as u32,
                    a.get(1)?.as_u64()? as u32,
                    a.get(2)?.as_i64()?,
                    a.get(3)?.as_u64()? as u32,
                ))
            }),
        stat_loans: HashMap::new(),
        dora_next_tick: shift_ms(
            ext_v
                .get("dora_next_tick")
                .and_then(|x| x.as_i64())
                .unwrap_or(0),
            delta,
        ),
        portal_safe_until: shift_ms(
            ext_v
                .get("portal_safe_until")
                .and_then(|x| x.as_i64())
                .unwrap_or(0),
            delta,
        ),
    };

    let mut actor = Actor {
        id: v.get("id").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        info,
        camp: v.get("camp").and_then(|x| x.as_u64()).unwrap_or(1) as u8,
        stats,
        position: pt("position"),
        spawn: pt("spawn"),
        motion: v.get("motion").and_then(|m| parse_motion(m, delta)),
        motion_kind: v.get("motion_kind").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
        hp: v.get("hp").map(dec_from_json).unwrap_or(Dec::ZERO),
        max_hp: v.get("max_hp").map(dec_from_json).unwrap_or(Dec::ZERO),
        mp: v.get("mp").and_then(|x| x.as_i64()).unwrap_or(0),
        generation: v.get("generation").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        forced_until: shift_ms(
            v.get("forced_until").and_then(|x| x.as_i64()).unwrap_or(0),
            delta,
        ),
        cooldowns,
        last_speed: v.get("last_speed").and_then(|x| x.as_i64()).unwrap_or(0),
        speed_lock: v
            .get("speed_lock")
            .and_then(|x| x.as_u64())
            .map(|n| n as u32),
        buff_started,
        buff_stacks: parse_i64_map("buff_stacks"),
        buff_versions: parse_i64_map("buff_versions"),
        buff_sources,
        shields,
        last_interval: v.get("last_interval").and_then(|x| x.as_i64()).unwrap_or(0),
        last_attack: v
            .get("last_attack")
            .and_then(|x| x.as_array())
            .and_then(|a| {
                Some((
                    shift_ms(a.first()?.as_i64()?, delta),
                    a.get(1)?.as_i64()?,
                    a.get(2)?.as_u64()? as u32,
                ))
            }),
        respawn_at: shift_ms(
            v.get("respawn_at").and_then(|x| x.as_i64()).unwrap_or(0),
            delta,
        ),
        pk_safe_until: shift_ms(
            v.get("pk_safe_until").and_then(|x| x.as_i64()).unwrap_or(0),
            delta,
        ),
        crystal_crits,
        crystal_heal_at: shift_ms(
            v.get("crystal_heal_at")
                .and_then(|x| x.as_i64())
                .unwrap_or(0),
            delta,
        ),
        damage_credit: v
            .get("damage_credit")
            .and_then(|x| x.as_array())
            .and_then(|a| Some((a.first()?.as_u64()? as u32, a.get(1)?.as_u64()? as u32))),
        dash_id: v.get("dash_id").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        map_rect: v.get("map_rect").and_then(|x| x.as_array()).and_then(|a| {
            Some((
                a.first()?.as_f64()?,
                a.get(1)?.as_f64()?,
                a.get(2)?.as_f64()?,
                a.get(3)?.as_f64()?,
            ))
        }),
        map_shield_hits: v
            .get("map_shield_hits")
            .and_then(|x| x.as_i64())
            .unwrap_or(0),
        ext,
        kit,
        state: Box::new(()),
    };
    let ks = v.get("kit_state").unwrap_or(&Value::Null);
    actor.state = actor.kit.restore_state(&actor, ks, delta);
    actor
}

fn dump_pk(pk: &Pk) -> Value {
    json!({
        "match_started_at": pk.match_started_at,
        "begin": pk.begin,
        "end": pk.end,
        "finished": pk.finished,
        "winner": pk.winner,
        "scores": pk.scores,
        "stats": pk.stats.iter().map(|(id, row)| json!([id, row.to_vec()])).collect::<Vec<_>>(),
        "contributors": pk.contributors.iter().map(|(v, m)| {
            json!([v, m.iter().map(|(a, (g, ag, t))| json!([a, g, ag, t])).collect::<Vec<_>>()])
        }).collect::<Vec<_>>(),
        "streaks": pk.streaks.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "multi": pk.multi.iter().map(|(k, (c, t))| json!([k, c, t])).collect::<Vec<_>>(),
        "first_blood": pk.first_blood,
        "structure_damage": pk.structure_damage.iter().map(|(k, v)| json!([k, dec_to_json(*v)])).collect::<Vec<_>>(),
        "intro_until": pk.intro_until,
        "elapsed": pk.elapsed,
        "match_uuid": pk.match_uuid,
        "intro_buffs": pk.intro_buffs,
    })
}

fn restore_pk(v: &Value, delta: i64) -> Pk {
    let mut stats = IndexMap::new();
    if let Some(arr) = v.get("stats").and_then(|x| x.as_array()) {
        for pair in arr {
            if let Some(p) = pair.as_array() {
                if let (Some(id), Some(row)) = (
                    p.first().and_then(|x| x.as_u64()),
                    p.get(1).and_then(|x| x.as_array()),
                ) {
                    let mut a = [0i64; 21];
                    for (i, val) in row.iter().take(21).enumerate() {
                        a[i] = val.as_i64().unwrap_or(0);
                    }
                    stats.insert(id as u32, a);
                }
            }
        }
    }
    let mut contributors: HashMap<u32, HashMap<u32, (u32, u32, i64)>> = HashMap::new();
    if let Some(arr) = v.get("contributors").and_then(|x| x.as_array()) {
        for pair in arr {
            if let Some(p) = pair.as_array() {
                if let (Some(vid), Some(entries)) = (
                    p.first().and_then(|x| x.as_u64()),
                    p.get(1).and_then(|x| x.as_array()),
                ) {
                    let mut m = HashMap::new();
                    for e in entries {
                        if let Some(ea) = e.as_array() {
                            if let (Some(aid), Some(g), Some(ag), Some(t)) = (
                                ea.first().and_then(|x| x.as_u64()),
                                ea.get(1).and_then(|x| x.as_u64()),
                                ea.get(2).and_then(|x| x.as_u64()),
                                ea.get(3).and_then(|x| x.as_i64()),
                            ) {
                                m.insert(aid as u32, (g as u32, ag as u32, shift_ms(t, delta)));
                            }
                        }
                    }
                    contributors.insert(vid as u32, m);
                }
            }
        }
    }
    let streaks = v
        .get("streaks")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((a.first()?.as_u64()? as u32, a.get(1)?.as_i64()?))
                })
                .collect()
        })
        .unwrap_or_default();
    let multi = v
        .get("multi")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((
                        a.first()?.as_u64()? as u32,
                        (a.get(1)?.as_i64()?, shift_ms(a.get(2)?.as_i64()?, delta)),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let structure_damage = v
        .get("structure_damage")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((a.first()?.as_u64()? as u32, dec_from_json(a.get(1)?)))
                })
                .collect()
        })
        .unwrap_or_default();
    let scores_arr = v.get("scores").and_then(|x| x.as_array());
    let scores = [
        scores_arr.and_then(|a| a.first()?.as_i64()).unwrap_or(0),
        scores_arr.and_then(|a| a.get(1)?.as_i64()).unwrap_or(0),
        scores_arr.and_then(|a| a.get(2)?.as_i64()).unwrap_or(0),
    ];
    let intro_buffs = v
        .get("intro_buffs")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((
                        a.first()?.as_u64()? as u32,
                        a.get(1)?.as_u64()? as u32,
                        a.get(2)?.as_u64()? as u32,
                        a.get(3)?.as_u64()? as u32,
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    Pk {
        match_started_at: shift_ms(
            v.get("match_started_at")
                .and_then(|x| x.as_i64())
                .unwrap_or(0),
            delta,
        ),
        begin: shift_ms(v.get("begin").and_then(|x| x.as_i64()).unwrap_or(0), delta),
        end: shift_ms(v.get("end").and_then(|x| x.as_i64()).unwrap_or(0), delta),
        finished: v.get("finished").and_then(|x| x.as_bool()).unwrap_or(false),
        winner: v.get("winner").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
        scores,
        stats,
        contributors,
        streaks,
        multi,
        first_blood: v
            .get("first_blood")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
        structure_damage,
        intro_until: shift_ms(
            v.get("intro_until").and_then(|x| x.as_i64()).unwrap_or(0),
            delta,
        ),
        elapsed: v.get("elapsed").and_then(|x| x.as_i64()).unwrap_or(0),
        match_uuid: v
            .get("match_uuid")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        intro_buffs,
    }
}

/// Serialize the complete `Arena` state to a versioned JSON checkpoint (`battle_persistence.dump_arena`).
pub fn dump_arena(ar: &Arena) -> Result<String, String> {
    let (mt, idx, gauss) = ar.rng.get_state();
    let events: Vec<Value> = ar
        .pending
        .iter()
        .map(|p| {
            let ev = match &p.ev {
                Ev::Actor(id, k) => json!({"e": "actor", "id": id, "k": dump_kind(k)}),
                Ev::Spawn(id) => json!({"e": "spawn", "id": id}),
                Ev::MapTick => json!({"e": "map_tick"}),
                Ev::PkTick => json!({"e": "pk_tick"}),
            };
            json!({"due": p.due, "serial": p.serial, "ev": ev})
        })
        .collect();
    let actors: Vec<Value> = ar.actors.values().map(dump_actor).collect();
    let active_buffs: Vec<Value> = ar
        .active_buffs
        .iter()
        .map(|((aid, bid), (inst, end))| json!([aid, bid, inst, end]))
        .collect();
    let objects: Vec<Value> = ar.objects.iter().map(|(k, v)| json!([k, v])).collect();

    let bots_json = json!({
        "brains": ar.bots.brains.iter().map(|(id, b)| json!([id, b])).collect::<Vec<_>>(),
        "tick_seq": ar.bots.tick_seq,
        "repaths_tick_now": ar.bots.repaths_tick_now,
        "repaths_this_tick": ar.bots.repaths_this_tick,
        "occupy_flags": ar.bots.occupy_flags,
        "bot_ai": ar.bots.bot_ai,
        "bot_ai_camps": ar.bots.bot_ai_camps,
        "room_type": ar.bots.room_type,
        "elite_teams": ar.bots.elite_teams,
    });
    let modes_json = serde_json::to_value(&ar.modes).unwrap_or(Value::Null);

    let doc = json!({
        "version": VERSION,
        "at": ar.clock_ms,
        "scene_id": ar.scene_id,
        "map_id": ar.geometry.id,
        "serial": ar.serial,
        "event_serial": ar.event_serial(),
        "multiplayer": ar.multiplayer,
        "tank_test": ar.tank_test,
        "shared_input_dispatch": ar.shared_input_dispatch,
        "pve_lives": ar.pve_lives,
        "pve_damage": dec_to_json(ar.pve_damage),
        "rng": {"mt": mt, "index": idx, "gauss_next": gauss},
        "actors": actors,
        "active_buffs": active_buffs,
        "objects": objects,
        "pk": ar.pk.as_ref().map(dump_pk),
        "modes": modes_json,
        "bots": bots_json,
        "events": events,
    });
    serde_json::to_string(&doc).map_err(|e| e.to_string())
}

/// Restore an `Arena` from a versioned JSON checkpoint, rebasing all timestamps to `now_ms`.
pub fn restore_arena(text: &str, geometry: BattleMap, now_ms: i64) -> Result<Arena, String> {
    let doc: Value = serde_json::from_str(text).map_err(|e| format!("bad checkpoint json: {e}"))?;
    let ver = doc.get("version").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    if ver != VERSION {
        return Err(format!("unsupported battle checkpoint version: {ver}"));
    }
    let saved_at = doc.get("at").and_then(|x| x.as_i64()).unwrap_or(now_ms);
    let delta = now_ms - saved_at;
    let scene_id = doc.get("scene_id").and_then(|x| x.as_u64()).unwrap_or(1) as u32;

    let mut ar = Arena::new(scene_id, geometry, 0);
    ar.clock_ms = now_ms;
    ar.serial = doc.get("serial").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    ar.set_event_serial(
        doc.get("event_serial")
            .and_then(|x| x.as_u64())
            .unwrap_or(0),
    );
    ar.multiplayer = doc
        .get("multiplayer")
        .and_then(|x| x.as_bool())
        .unwrap_or(true);
    ar.tank_test = doc
        .get("tank_test")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    ar.shared_input_dispatch = doc
        .get("shared_input_dispatch")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    ar.pve_lives = doc.get("pve_lives").and_then(|x| x.as_i64()).unwrap_or(3) as i32;
    ar.pve_damage = doc
        .get("pve_damage")
        .map(dec_from_json)
        .unwrap_or(Dec::ZERO);

    if let Some(rng) = doc.get("rng") {
        let mt: Vec<u32> = rng
            .get("mt")
            .and_then(|x| x.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_u64().map(|n| n as u32))
                    .collect()
            })
            .unwrap_or_default();
        let idx = rng.get("index").and_then(|x| x.as_u64()).unwrap_or(624) as usize;
        let gauss = rng.get("gauss_next").and_then(|x| x.as_f64());
        ar.rng.set_state(&mt, idx, gauss)?;
    }

    if let Some(actors) = doc.get("actors").and_then(|x| x.as_array()) {
        for av in actors {
            let a = restore_actor(av, delta);
            ar.actors.insert(a.id, a);
        }
    }
    if let Some(buffs) = doc.get("active_buffs").and_then(|x| x.as_array()) {
        for b in buffs {
            if let Some(arr) = b.as_array() {
                if let (Some(aid), Some(bid), Some(inst), Some(end)) = (
                    arr.first().and_then(|x| x.as_u64()),
                    arr.get(1).and_then(|x| x.as_i64()),
                    arr.get(2).and_then(|x| x.as_u64()),
                    arr.get(3).and_then(|x| x.as_i64()),
                ) {
                    ar.active_buffs
                        .insert((aid as u32, bid), (inst as u32, shift_ms(end, delta)));
                }
            }
        }
    }
    if let Some(objs) = doc.get("objects").and_then(|x| x.as_array()) {
        for o in objs {
            if let Some(arr) = o.as_array() {
                if let (Some(k), Some(v)) = (
                    arr.first().and_then(|x| x.as_u64()),
                    arr.get(1).and_then(|x| x.as_str()),
                ) {
                    ar.objects.insert(k as u32, v.to_string());
                }
            }
        }
    }
    ar.pk = doc
        .get("pk")
        .filter(|x| !x.is_null())
        .map(|p| restore_pk(p, delta));

    if let Some(modes_v) = doc.get("modes").filter(|x| !x.is_null()) {
        let rebased_modes = rebase_json_times(modes_v, delta);
        if let Ok(mut modes) = serde_json::from_value::<super::modes::ModeRuntime>(rebased_modes) {
            if let Some(occ) = modes.occupy.as_mut() {
                for entry in occ.flag_orders.values_mut() {
                    entry.2 = shift_ms(entry.2, delta);
                }
            }
            if let Some(lt) = modes.lightning.as_mut() {
                for v in lt.energy_ready.values_mut() {
                    *v = shift_ms(*v, delta);
                }
                for v in lt.energy_next_tick.values_mut() {
                    *v = shift_ms(*v, delta);
                }
                for v in lt.electric_ready.values_mut() {
                    *v = shift_ms(*v, delta);
                }
                for v in lt.electric_next_tick.values_mut() {
                    *v = shift_ms(*v, delta);
                }
            }
            ar.modes = modes;
        }
    }

    if let Some(bots_v) = doc.get("bots").filter(|x| x.is_object()) {
        if let Some(brains_arr) = bots_v.get("brains").and_then(|x| x.as_array()) {
            for pair in brains_arr {
                if let Some(arr) = pair.as_array() {
                    if let (Some(id), Some(bv)) = (arr.first().and_then(|x| x.as_u64()), arr.get(1))
                    {
                        let rebased_b = rebase_json_times(bv, delta);
                        if let Ok(brain) = serde_json::from_value::<super::bot::Brain>(rebased_b) {
                            ar.bots.brains.insert(id as u32, brain);
                        }
                    }
                }
            }
        }
        ar.bots.tick_seq = bots_v.get("tick_seq").and_then(|x| x.as_i64()).unwrap_or(0);
        ar.bots.repaths_tick_now = bots_v
            .get("repaths_tick_now")
            .and_then(|x| x.as_i64())
            .map(|t| shift_ms(t, delta));
        ar.bots.repaths_this_tick = bots_v
            .get("repaths_this_tick")
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
        if let Some(flags_v) = bots_v.get("occupy_flags") {
            if let Ok(flags) =
                serde_json::from_value::<Vec<(i32, (f64, f64), u8, bool)>>(flags_v.clone())
            {
                ar.bots.occupy_flags = flags;
            }
        }
        ar.bots.bot_ai = bots_v
            .get("bot_ai")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(camps_v) = bots_v.get("bot_ai_camps") {
            if let Ok(camps) = serde_json::from_value::<HashMap<u8, String>>(camps_v.clone()) {
                ar.bots.bot_ai_camps = camps;
            }
        }
        ar.bots.room_type = bots_v
            .get("room_type")
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
        if let Some(teams_v) = bots_v.get("elite_teams") {
            let rebased_teams = rebase_json_times(teams_v, delta);
            if let Ok(teams) = serde_json::from_value::<
                HashMap<u8, super::bot::teamwork::EliteTeamPlan>,
            >(rebased_teams)
            {
                ar.bots.elite_teams = teams;
            }
        }
    }

    if let Some(events) = doc.get("events").and_then(|x| x.as_array()) {
        for evv in events {
            let due = shift_ms(
                evv.get("due").and_then(|x| x.as_i64()).unwrap_or(now_ms),
                delta,
            );
            let serial = evv.get("serial").and_then(|x| x.as_u64()).unwrap_or(0);
            let e = evv.get("ev").ok_or("missing ev")?;
            let ev = match e.get("e").and_then(|x| x.as_str()).unwrap_or("") {
                "actor" => {
                    let id = e.get("id").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                    let k = restore_kind(e.get("k").ok_or("missing actor kind")?, delta)?;
                    Ev::Actor(id, k)
                }
                "spawn" => Ev::Spawn(e.get("id").and_then(|x| x.as_u64()).unwrap_or(0) as u32),
                "map_tick" => Ev::MapTick,
                "pk_tick" => Ev::PkTick,
                other => return Err(format!("unknown checkpoint event: {other}")),
            };
            ar.pending.push(Pending { due, serial, ev });
        }
        heapq::heapify(&mut ar.pending);
    }

    // Re-attach runtime hooks & rebuild obstacle geometry (`battle_persistence.py:281-290`).
    let has_bots = !ar.tank_test
        && ar
            .actors
            .values()
            .any(|a| !a.human() && !a.info.npc() && a.info.in_room);
    if has_bots {
        ar.bot_tick = Some(super::bot::tick);
    }
    if let Some(pk) = ar.pk.clone() {
        let has_dead_map_obj = ar
            .actors
            .values()
            .any(|a| a.info.flag("map_object") && !a.alive() && a.map_rect.is_some());
        if has_dead_map_obj {
            super::map_objects::rebuild_geometry(&mut ar);
        }
        if !pk.finished {
            let has_map_tick = ar.pending.iter().any(|p| matches!(p.ev, Ev::MapTick));
            if !has_map_tick {
                ar.queue(now_ms + 50, Ev::MapTick);
            }
            if ar.bot_tick.is_some() {
                let has_pk_tick = ar.pending.iter().any(|p| matches!(p.ev, Ev::PkTick));
                if !has_pk_tick {
                    ar.queue(now_ms.max(pk.intro_until) + 50, Ev::PkTick);
                }
            }
        }
    }

    Ok(ar)
}

// ------------------------------------------------------------------ SQLite `multiplayer_matches`

pub fn ensure_table(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(MULTIPLAYER_MATCHES_DDL)
        .map_err(|e| e.to_string())
}

/// Saving running matches costs up to a tick or two every 8 s on big maps, so it is off:
/// a server restart ends the battles in progress. `BANGBANG_SAVE_MATCHES=1` turns it back on.
/// Rejoining a match while the server runs never uses this, the room lives in memory.
pub fn saving_matches() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("BANGBANG_SAVE_MATCHES").is_ok_and(|v| v == "1"))
}

pub fn save_match_checkpoint(
    db: &DbStore,
    room_id: u64,
    match_uuid: &str,
    phase: &str,
    state_json: &str,
    arena_json: Option<&str>,
    updated_ms: i64,
) -> Result<(), String> {
    db.with_conn_mut(|conn| {
        ensure_table(conn)?;
        conn.execute(
            "INSERT INTO multiplayer_matches(room_id, match_uuid, phase, state, arena, updated_ms)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(room_id) DO UPDATE SET
               match_uuid=excluded.match_uuid,
               phase=excluded.phase,
               state=excluded.state,
               arena=excluded.arena,
               updated_ms=excluded.updated_ms",
            rusqlite::params![
                room_id as i64,
                match_uuid,
                phase,
                state_json,
                arena_json,
                updated_ms,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn retire_match_checkpoint(
    db: &DbStore,
    room_id: u64,
    phase: &str,
    updated_ms: i64,
) -> Result<(), String> {
    db.with_conn_mut(|conn| {
        ensure_table(conn)?;
        conn.execute(
            "UPDATE multiplayer_matches SET phase=?1, state='{}', arena=NULL, updated_ms=?2 WHERE room_id=?3",
            rusqlite::params![phase, updated_ms, room_id as i64],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
}

pub fn load_recoverable_matches(db: &DbStore) -> Result<Vec<PersistedMatch>, String> {
    db.with_conn(|conn| {
        ensure_table(conn)?;
        let mut stmt = conn
            .prepare(
                "SELECT room_id, match_uuid, phase, state, arena, updated_ms
                 FROM multiplayer_matches
                 WHERE phase IN ('battle', 'loading') AND arena IS NOT NULL
                 ORDER BY room_id ASC",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(PersistedMatch {
                    room_id: r.get::<_, i64>(0)? as u64,
                    match_uuid: r.get(1)?,
                    phase: r.get(2)?,
                    state_json: r.get(3)?,
                    arena_json: r.get(4)?,
                    updated_ms: r.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::data::init_for_tests;
    use crate::engine::geometry::BattleMap;

    fn load_map(id: i64) -> Option<BattleMap> {
        if !init_for_tests() {
            return None;
        }
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        let conn =
            rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .ok()?;
        BattleMap::load(&conn, id)
    }

    fn c503(scene: u32, slot: u8, x: i16, y: i16) -> Vec<u8> {
        let mut v = scene.to_le_bytes().to_vec();
        v.extend(0u32.to_le_bytes());
        v.push(slot);
        v.extend(x.to_le_bytes());
        v.extend(y.to_le_bytes());
        v
    }

    fn make_test_arena(seed: u64) -> Option<Arena> {
        let map = load_map(19)?;
        let s1 = map.spawn(1, 0, false);
        let mut ar = Arena::new(1001, map, seed);
        let p1 = Info {
            acct_id: 1001,
            name: "Alpha".into(),
            tank_id: 10000001,
            tank_level: 5,
            human: true,
            in_room: true,
            spawn_index: 0,
            ..Default::default()
        };
        let p2 = Info {
            acct_id: 1002,
            name: "Beta".into(),
            tank_id: 10000001,
            tank_level: 5,
            human: true,
            in_room: true,
            spawn_index: 0,
            ..Default::default()
        };
        ar.spawn_actor(1, p1, 1, s1);
        ar.spawn_actor(2, p2, 2, (s1.0 + 200.0, s1.1));
        let _ = ar.dispatch_spawn_all(0);
        Some(ar)
    }

    #[test]
    fn dump_restore_mid_battle_produces_identical_packets_after_downtime() {
        let Some(mut ctrl) = make_test_arena(42) else {
            return;
        };
        let p1_pos = ctrl.a(1).position;
        let p2_pos = ctrl.a(2).position;
        let shot1 = c503(1001, 0, p2_pos.0 as i16, p2_pos.1 as i16);
        let shot2 = c503(1001, 0, p1_pos.0 as i16, p1_pos.1 as i16);

        // Control run: 0..3000 ms uninterrupted with mid-flight basic attacks
        let mut ctrl_after_split = Vec::new();
        for step in 0..60 {
            let now = step * 50;
            if now == 500 {
                let _ = ctrl.handle(1, 503, &shot1, now);
            }
            if now == 700 {
                let _ = ctrl.handle(2, 503, &shot2, now);
            }
            let pkts = ctrl.tick(now);
            if now >= 800 {
                for p in pkts {
                    ctrl_after_split.push((now - 800, p.mid, p.body));
                }
            }
        }

        // Recovery run: 0..750 ms -> dump_arena -> 60_000 ms simulated server restart -> restore_arena -> 60_800..63_000 ms
        let mut rec = make_test_arena(42).unwrap();
        for step in 0..16 {
            let now = step * 50;
            if now == 500 {
                let _ = rec.handle(1, 503, &shot1, now);
            }
            if now == 700 {
                let _ = rec.handle(2, 503, &shot2, now);
            }
            let _ = rec.tick(now);
        }
        let ckpt = dump_arena(&rec).expect("dump_arena");
        let downtime = 60_000;
        let map = load_map(19).unwrap();
        let mut restored =
            restore_arena(&ckpt, map, rec.clock_ms + downtime).expect("restore_arena");

        let mut rec_after_split = Vec::new();
        for step in 16..60 {
            let now = step * 50 + downtime;
            let pkts = restored.tick(now);
            for p in pkts {
                rec_after_split.push((now - (800 + downtime), p.mid, p.body));
            }
        }

        assert_eq!(
            ctrl_after_split, rec_after_split,
            "Restored arena after 60s simulated downtime must emit byte-identical packets"
        );
        assert_eq!(ctrl.a(1).hp, restored.a(1).hp);
        assert_eq!(ctrl.a(2).hp, restored.a(2).hp);
        assert_eq!(ctrl.rng.get_state(), restored.rng.get_state());
    }

    #[test]
    fn sqlite_multiplayer_matches_checkpoint_and_retire_roundtrip() {
        let Some(ar) = make_test_arena(7) else {
            return;
        };
        let tmp = std::env::temp_dir().join(format!(
            "bb_l8_ckpt_{}.sqlite3",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let db = DbStore::open(&tmp).expect("open temp db");
        let ckpt = dump_arena(&ar).expect("dump");
        save_match_checkpoint(
            &db,
            77,
            "uuid-77",
            "battle",
            r#"{"room":77}"#,
            Some(&ckpt),
            123456,
        )
        .expect("save");
        let loaded = load_recoverable_matches(&db).expect("load");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].room_id, 77);
        assert_eq!(loaded[0].match_uuid, "uuid-77");
        let map = load_map(19).unwrap();
        let restored =
            restore_arena(loaded[0].arena_json.as_deref().unwrap(), map, 50_000).expect("restore");
        assert_eq!(restored.scene_id, ar.scene_id);
        assert_eq!(restored.actors.len(), ar.actors.len());

        retire_match_checkpoint(&db, 77, "finished", 200_000).expect("retire");
        let after = load_recoverable_matches(&db).expect("load after retire");
        assert!(after.is_empty());
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn dump_restore_four_seeds_3_5_11_13_identical_with_combat_and_skills() {
        for seed in [3u64, 5, 11, 13] {
            let Some(mut ctrl) = make_test_arena(seed) else {
                return;
            };
            let p1_pos = ctrl.a(1).position;
            let p2_pos = ctrl.a(2).position;
            let shot1 = c503(1001, 0, p2_pos.0 as i16, p2_pos.1 as i16);
            let skill1 = c503(1001, 2, p2_pos.0 as i16, p2_pos.1 as i16);
            let shot2 = c503(1001, 0, p1_pos.0 as i16, p1_pos.1 as i16);

            let mut ctrl_tail = Vec::new();
            for step in 0..80 {
                let now = step * 50;
                if now == 400 {
                    let _ = ctrl.handle(1, 503, &shot1, now);
                }
                if now == 800 {
                    let _ = ctrl.handle(1, 503, &skill1, now);
                }
                if now == 1000 {
                    let _ = ctrl.handle(2, 503, &shot2, now);
                }
                let pkts = ctrl.tick(now);
                if now >= 1200 {
                    for p in pkts {
                        ctrl_tail.push((now - 1200, p.mid, p.body));
                    }
                }
            }

            let mut rec = make_test_arena(seed).unwrap();
            for step in 0..24 {
                let now = step * 50;
                if now == 400 {
                    let _ = rec.handle(1, 503, &shot1, now);
                }
                if now == 800 {
                    let _ = rec.handle(1, 503, &skill1, now);
                }
                if now == 1000 {
                    let _ = rec.handle(2, 503, &shot2, now);
                }
                let _ = rec.tick(now);
            }
            let ckpt = dump_arena(&rec).expect("dump_arena");
            let downtime = 45_000 + (seed as i64) * 1000;
            let map = load_map(19).unwrap();
            let mut restored =
                restore_arena(&ckpt, map, rec.clock_ms + downtime).expect("restore_arena");
            let mut rec_tail = Vec::new();
            for step in 24..80 {
                let now = step * 50 + downtime;
                for p in restored.tick(now) {
                    rec_tail.push((now - (1200 + downtime), p.mid, p.body));
                }
            }
            assert_eq!(
                ctrl_tail, rec_tail,
                "seed {seed}: restored packets after downtime diverged"
            );
            assert_eq!(ctrl.a(1).hp, restored.a(1).hp);
            assert_eq!(ctrl.a(2).hp, restored.a(2).hp);
            assert_eq!(ctrl.rng.get_state(), restored.rng.get_state());
        }
    }

    #[tokio::test]
    async fn gateway_startup_recovers_persisted_match_and_allows_player_bind() {
        let Some(ar) = make_test_arena(11) else {
            return;
        };
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        let tmp = std::env::temp_dir().join(format!(
            "bb_l8_gw_rec_{}.sqlite3",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::copy(&src, &tmp).expect("copy test db");
        let db = DbStore::open(&tmp).expect("open db");
        let ckpt = dump_arena(&ar).expect("dump");
        let state_json = json!({
            "room_id": 88,
            "scene_id": 1001,
            "map_id": 19,
            "match_uuid": "uuid-recover-88",
            "members": [
                {"profile": 1001, "object_id": 1, "camp": 1, "human": true, "name": "Alpha", "tank_id": 10000001},
                {"profile": 1002, "object_id": 2, "camp": 2, "human": true, "name": "Beta", "tank_id": 10000001}
            ]
        })
        .to_string();
        save_match_checkpoint(
            &db,
            88,
            "uuid-recover-88",
            "battle",
            &state_json,
            Some(&ckpt),
            1000,
        )
        .expect("save ckpt");

        let cfg = crate::config::ServerConfig::default();
        let gw = crate::gateway::GatewayState::new_with_db(
            cfg,
            std::sync::Arc::new(crate::lobby::SystemClock::new()),
            Some(db),
        );
        let count = gw.recover_persisted_matches();
        assert_eq!(count, 1, "gateway startup should recover 1 active match");
        if !saving_matches() {
            let left = load_recoverable_matches(gw.db.as_ref().unwrap()).unwrap();
            assert!(left.is_empty(), "an unsaved match must not come back twice");
        }
        assert_eq!(gw.lobby.room_of_player(1001), Some(88));
        let handle = gw.get_battle(88).expect("recovered BattleHandle");
        let tx = handle.engine_tx.as_ref().expect("engine_tx");
        let mut rx = handle.subscribe();
        tx.send(crate::engine::service::EngineCmd::Bind { profile: 1001 })
            .await
            .unwrap();
        tx.send(crate::engine::service::EngineCmd::Entry { profile: 1001 })
            .await
            .unwrap();
        let msg = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
            .await
            .expect("entry frame timeout")
            .expect("broadcast ok");
        assert!(
            matches!(msg, crate::protocol::ServerMessage::EngineFrames { room_id: 88, profile: 1001, ref frames } if !frames.is_empty()),
            "reconnecting human must receive live EngineFrames snapshot"
        );
        handle.stop();
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn dump_restore_map12_occupy_with_bots_four_seeds_identical() {
        for seed in [3u64, 5, 11, 13] {
            let Some(map1) = load_map(12) else {
                return;
            };
            let Some(map2) = load_map(12) else {
                return;
            };
            let Some(map3) = load_map(12) else {
                return;
            };
            let make = |m: BattleMap| {
                let s1 = m.spawn(1, 0, false);
                let s2 = m.spawn(2, 0, false);
                let mut ar = Arena::new(1012, m, seed);
                let p1 = Info {
                    acct_id: 1001,
                    name: "Alpha".into(),
                    tank_id: 10000001,
                    tank_level: 5,
                    human: false,
                    in_room: true,
                    spawn_index: 0,
                    ..Default::default()
                };
                let p2 = Info {
                    acct_id: 1002,
                    name: "Beta".into(),
                    tank_id: 10000001,
                    tank_level: 5,
                    human: false,
                    in_room: true,
                    spawn_index: 0,
                    ..Default::default()
                };
                ar.spawn_actor(1, p1, 1, s1);
                ar.spawn_actor(2, p2, 2, s2);
                let _ = ar.dispatch_spawn_all(0);
                ar.bot_tick = Some(crate::engine::bot::tick);
                ar.start_pk(0, true);
                ar
            };
            let mut ctrl = make(map1);
            let mut rec = make(map2);

            let normalize_pkt = |mid: u16, mut body: Vec<u8>, dt: i64| -> (u16, Vec<u8>) {
                // Cooldown packets 1572 / 1579 carry an absolute server `end_ms` (u64 LE at offset 6..14).
                if matches!(mid, 1572 | 1579) && body.len() >= 14 {
                    let end = u64::from_le_bytes(body[6..14].try_into().unwrap());
                    if end >= dt as u64 {
                        body[6..14].copy_from_slice(&(end - dt as u64).to_le_bytes());
                    }
                }
                (mid, body)
            };
            let mut ctrl_tail = Vec::new();
            for step in 0..160 {
                let now = step * 50;
                let pkts = ctrl.tick(now);
                if now >= 4000 {
                    for p in pkts {
                        let (mid, body) = normalize_pkt(p.mid, p.body, 0);
                        ctrl_tail.push((now - 4000, mid, body));
                    }
                }
            }

            for step in 0..80 {
                let _ = rec.tick(step * 50);
            }
            let ckpt = dump_arena(&rec).expect("dump map12");
            let downtime = 75_000 + (seed as i64) * 500;
            let mut restored =
                restore_arena(&ckpt, map3, rec.clock_ms + downtime).expect("restore map12");
            let mut rec_tail = Vec::new();
            for step in 80..160 {
                let now = step * 50 + downtime;
                for p in restored.tick(now) {
                    let (mid, body) = normalize_pkt(p.mid, p.body, downtime);
                    rec_tail.push((now - (4000 + downtime), mid, body));
                }
            }
            assert!(!ctrl_tail.is_empty(), "map 12 should emit packets");
            assert_eq!(
                ctrl_tail, rec_tail,
                "map 12 occupy+bots seed {seed}: restored packets diverged"
            );
            assert_eq!(ctrl.rng.get_state(), restored.rng.get_state());
        }
    }
}
