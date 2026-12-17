//! Port of `d:\BANGBANG\server\world_boss_mode.py`:
//! World Boss (map 40002): private arena, shared 10M HP ledger, 5-phase boss specials
//! (quake / laser / bear summon / black hole / weak), energy drops & 8-stack energy beam.

use super::super::arena::{Actor, Arena, Dmg, Ev, Flight, Info, Kind, Pk, Shot};
use super::super::bot::{observable_range, stop, walk, Brain};
use super::super::data::{table_row, RowExt};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::kits::Kit;
use super::super::map_objects::{item_packet, MapDrop};
use super::super::melee::in_strip;
use super::super::num::{ceil_i, d, dl, Dec, School};
use super::super::protocol::{
    expired, hp_packet, props, removed, skill_event, stop_move, Packet, Packets, Scene, W,
};
use super::super::pve::balance::PveBalanceProfile;
use super::super::pve::npc::PveNpcKit;
use super::super::pve::shots::targets;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

pub const MAP: i64 = 40002;
pub const MAX_HP: i64 = 10_000_000;
pub const ENERGY_FLAT: [i64; 8] = [0, 400, 600, 800, 1000, 1500, 2000, 2500];
pub const MAIN_ARMOR: i64 = 100;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WbBeam {
    pub serial: u64,
    pub start: P,
    pub dest: P,
    pub end: i64,
    pub generation: u32,
    pub visual: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WbSpawn {
    pub point: i64,
    pub spawn_due_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WbDrop {
    pub id: u32,
    pub template: i64,
    pub pos: P,
    pub end: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WorldBossState {
    pub round_id: i64,
    pub boss_id: Option<u32>,
    #[serde(with = "super::super::persistence::dec_serde")]
    pub damage: Dec,
    pub energy: usize,
    pub energy_end_at: i64,
    pub beam: Option<WbBeam>,
    pub beam_serial: u64,
    pub spawns: Vec<WbSpawn>,
    pub drops: Vec<WbDrop>,
    pub initial_hp_milli: i64,
    pub remaining_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WbHole {
    pub pos: P,
    pub visual: u32,
    pub generation: u32,
    pub end: i64,
    pub hit: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WorldBossNpcState {
    pub wb_cycle_at: i64,
    pub wb_phase: usize,
    pub wb_cast_until: i64,
    pub wb_weak_until: i64,
    pub wb_life_end_at: i64,
    pub pve_fire_range: i64,
    pub route_point: i64,
    pub route_previous: Option<i64>,
    pub route_queue: Vec<P>,
    pub holes: HashMap<u64, WbHole>,
    pub hole_serial: u64,
}

pub struct WorldBossNpcKit;
pub static WORLD_BOSS_NPC_KIT: WorldBossNpcKit = WorldBossNpcKit;

fn wb_st(ar: &Arena, id: u32) -> &WorldBossNpcState {
    ar.a(id).st::<WorldBossNpcState>()
}

fn wb_stm(ar: &mut Arena, id: u32) -> &mut WorldBossNpcState {
    ar.am(id).st_mut::<WorldBossNpcState>()
}

impl Kit for WorldBossNpcKit {
    fn name(&self) -> &'static str {
        "world_boss_npc"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(WorldBossNpcState::default())
    }

    fn dump_state(&self, state: &dyn Any) -> Value {
        state
            .downcast_ref::<WorldBossNpcState>()
            .and_then(|s| serde_json::to_value(s).ok())
            .unwrap_or(Value::Null)
    }

    fn restore_state(&self, _actor: &Actor, data: &Value, delta_ms: i64) -> Box<dyn Any + Send> {
        let rebased = super::super::persistence::rebase_json_times(data, delta_ms);
        Box::new(serde_json::from_value::<WorldBossNpcState>(rebased).unwrap_or_default())
    }

    fn slots(&self) -> &'static [u8] {
        &[0]
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        ar.a(id).info.flag("world_boss_main")
    }

    fn cast(
        &self,
        ar: &mut Arena,
        id: u32,
        slot: u8,
        start: P,
        dest: P,
        target: u32,
        now: i64,
    ) -> Packets {
        let (alive, main, cd0, cast_until, weak_until) = {
            let a = ar.a(id);
            let st = wb_st(ar, id);
            (
                a.alive(),
                a.info.flag("world_boss_main"),
                a.cooldowns.get(&0).copied().unwrap_or(0),
                st.wb_cast_until,
                st.wb_weak_until,
            )
        };
        if slot != 0
            || !alive
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, 0, now)
            || cd0 > now
            || now < cast_until
            || now < weak_until
        {
            return vec![];
        }
        let Some((t_pos, t_max_hp)) = ar
            .actors
            .get(&target)
            .filter(|t| t.alive())
            .map(|t| (t.position_at(now), t.max_hp))
        else {
            return vec![];
        };
        ar.am(id)
            .cooldowns
            .insert(0, now + if main { 2000 } else { 1500 });
        if main {
            let mut shot = Shot::default();
            shot.school = School::True;
            shot.basic = true;
            let pkts = ar.shoot(id, 1020092, start, dest, now, t_max_hp * dl(".05"), shot);
            // Tag the just-created flight with `hp_fraction = 0.05` (`world_boss_mode.py:342-344`).
            for p in ar.pending.iter_mut().rev() {
                if let Ev::Actor(aid, Kind::Flight(f)) = &mut p.ev {
                    if *aid == id && f.begin == now {
                        f.hp_fraction = Some(dl(".05"));
                        break;
                    }
                }
            }
            return pkts;
        }
        if dist(start, t_pos) > 100.0 || !targets(ar, id, start, 100.0, now, &[]).contains(&target)
        {
            return vec![];
        }
        let mut pkts = vec![Scene {
            skills: vec![skill_event(1020098, start, dest, target, id, 0)],
            ..Default::default()
        }
        .packet()];
        let mut dmg = Dmg::to(target);
        dmg.school = School::True;
        dmg.basic = true;
        pkts.extend(ar.damage(id, t_max_hp * dl(".1"), now, dmg).0);
        pkts
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template != 1020092 || !ar.has(target) || !ar.a(target).alive() {
            return vec![];
        }
        let pkts = ar.buff(id, 10200921, now, Some(target), Some(5000), None, false);
        if ar.has_buff(target, 10200921, now) {
            let tgen = ar.a(target).generation;
            let ver = ar
                .a(target)
                .buff_versions
                .get(&10200921)
                .copied()
                .unwrap_or(0);
            let sgen = ar.a(id).generation;
            ar.q(
                id,
                now + 1000,
                Kind::Custom(
                    "world_boss_burn".into(),
                    json!([target, tgen, ver, 5, sgen]),
                ),
            );
        }
        pkts
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "pve_laser_end" {
            let visual = data
                .as_array()
                .and_then(|a| a.first()?.as_u64())
                .or_else(|| data.as_u64())
                .unwrap_or(0) as u32;
            return vec![expired(visual)];
        }
        if !kind.starts_with("world_boss_") {
            return vec![];
        }
        if ar.pk.as_ref().map_or(true, |p| p.finished) {
            return vec![];
        }
        match kind {
            "world_boss_burn" => {
                let Some(arr) = data.as_array() else {
                    return vec![];
                };
                let tid = arr.first().and_then(Value::as_u64).unwrap_or(0) as u32;
                let tgen = arr.get(1).and_then(Value::as_u64).unwrap_or(0) as u32;
                let ver = arr.get(2).and_then(Value::as_i64).unwrap_or(0);
                let left = arr.get(3).and_then(Value::as_i64).unwrap_or(0);
                let sgen = arr.get(4).and_then(Value::as_u64).unwrap_or(0) as u32;
                let Some(t_max) = ar
                    .actors
                    .get(&tid)
                    .filter(|t| {
                        t.alive()
                            && t.generation == tgen
                            && t.buff_versions.get(&10200921).copied() == Some(ver)
                    })
                    .map(|t| t.max_hp)
                else {
                    return vec![];
                };
                let mut dmg = Dmg::to(tid);
                dmg.school = School::True;
                dmg.periodic = true;
                dmg.source_generation = Some(sgen);
                let pkts = ar.damage(id, t_max * dl(".03"), now, dmg).0;
                if left > 1 {
                    ar.q(
                        id,
                        now + 1000,
                        Kind::Custom(
                            "world_boss_burn".into(),
                            json!([tid, tgen, ver, left - 1, sgen]),
                        ),
                    );
                }
                pkts
            }
            "world_boss_hole" => {
                let serial = data
                    .as_array()
                    .and_then(|a| a.first()?.as_u64())
                    .or_else(|| data.as_u64())
                    .unwrap_or(0);
                let Some(hole) = wb_st(ar, id).holes.get(&serial).cloned() else {
                    return vec![];
                };
                if !ar.a(id).alive() || ar.a(id).generation != hole.generation || now > hole.end {
                    wb_stm(ar, id).holes.remove(&serial);
                    return ar.remove_object(hole.visual, true);
                }
                let mut pkts = Vec::new();
                let mut hit_set: HashSet<(u32, u32)> = hole.hit.iter().copied().collect();
                for tid in targets(ar, id, hole.pos, 600.0, now, &[]) {
                    let t_max = ar.a(tid).max_hp;
                    let mut dmg = Dmg::to(tid);
                    dmg.school = School::True;
                    dmg.periodic = true;
                    pkts.extend(ar.damage(id, t_max * dl(".175"), now, dmg).0);
                    if ar.has(tid) && ar.a(tid).alive() {
                        let key = (tid, ar.a(tid).generation);
                        if hit_set.insert(key) {
                            pkts.extend(ar.buff(
                                id,
                                10200973,
                                now,
                                Some(tid),
                                Some(2000),
                                None,
                                false,
                            ));
                        }
                    }
                }
                if let Some(h) = wb_stm(ar, id).holes.get_mut(&serial) {
                    h.hit = hit_set.into_iter().collect();
                }
                if now < hole.end {
                    ar.q(
                        id,
                        now + 500,
                        Kind::Custom("world_boss_hole".into(), json!([serial])),
                    );
                } else {
                    wb_stm(ar, id).holes.remove(&serial);
                    pkts.extend(ar.remove_object(hole.visual, true));
                }
                pkts
            }
            "world_boss_summon" => {
                let gen = data
                    .as_array()
                    .and_then(|a| a.last()?.as_u64())
                    .or_else(|| data.as_u64())
                    .unwrap_or(u64::MAX) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                let mut wb = ar.modes.world_boss.take().unwrap_or_default();
                let mut pkts = spawn(ar, &mut wb, 33, now, true);
                pkts.extend(spawn(ar, &mut wb, 37, now, true));
                ar.modes.world_boss = Some(wb);
                pkts
            }
            "world_boss_quake" => {
                let Some(arr) = data.as_array() else {
                    return vec![];
                };
                let gen = arr.last().and_then(Value::as_u64).unwrap_or(u64::MAX) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                let pos = (
                    arr.first().and_then(Value::as_f64).unwrap_or(0.0),
                    arr.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                );
                let visual = arr.get(2).and_then(Value::as_u64).unwrap_or(0) as u32;
                let mut pkts = ar.remove_object(visual, true);
                let (ident, pkt) = ar.add_object(id, 10200932, pos);
                pkts.push(pkt);
                ar.q(id, now + 500, Kind::ObjectExpire(ident));
                for tid in targets(ar, id, pos, 144.0, now, &[]) {
                    let t_max = ar.a(tid).max_hp;
                    let mut dmg = Dmg::to(tid);
                    dmg.school = School::True;
                    pkts.extend(ar.damage(id, t_max * dl(".1"), now, dmg).0);
                    if ar.has(tid) && ar.a(tid).alive() {
                        pkts.extend(ar.buff(id, 10200936, now, Some(tid), Some(5000), None, false));
                    }
                }
                pkts
            }
            "world_boss_laser" => {
                let Some(arr) = data.as_array() else {
                    return vec![];
                };
                let gen = arr.last().and_then(Value::as_u64).unwrap_or(u64::MAX) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                let start = (
                    arr.first().and_then(Value::as_f64).unwrap_or(0.0),
                    arr.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                );
                let dest = (
                    arr.get(2).and_then(Value::as_f64).unwrap_or(0.0),
                    arr.get(3).and_then(Value::as_f64).unwrap_or(0.0),
                );
                if start == dest {
                    return vec![];
                }
                let raw_end = point_at(start, dest, 524.0 / dist(start, dest));
                let end = (pyround(raw_end.0) as f64, pyround(raw_end.1) as f64);
                let ident = ar.new_id(2);
                let fire = W::default()
                    .u32(ident)
                    .u32(id)
                    .i16(start.0 as i16)
                    .i16(start.1 as i16)
                    .i16(end.0 as i16)
                    .i16(end.1 as i16)
                    .i16(32767)
                    .u32(1020095)
                    .done();
                let mut pkts = vec![Scene {
                    fires: vec![fire],
                    ..Default::default()
                }
                .packet()];
                ar.q(
                    id,
                    now + 200,
                    Kind::Custom("pve_laser_end".into(), json!([ident])),
                );
                for tid in targets(ar, id, start, 560.0, now, &[]) {
                    if in_strip(ar.a(tid).position_at(now), start, end, 524.0, 96.0) {
                        let t_max = ar.a(tid).max_hp;
                        let mut dmg = Dmg::to(tid);
                        dmg.school = School::True;
                        pkts.extend(ar.damage(id, t_max * dl(".4"), now, dmg).0);
                    }
                }
                pkts
            }
            "world_boss_hole_start" => {
                let Some(arr) = data.as_array() else {
                    return vec![];
                };
                let gen = arr.last().and_then(Value::as_u64).unwrap_or(u64::MAX) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                let pos = (
                    arr.first().and_then(Value::as_f64).unwrap_or(0.0),
                    arr.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                );
                let visual = arr.get(2).and_then(Value::as_u64).unwrap_or(0) as u32;
                let mut pkts = ar.remove_object(visual, true);
                let (ident, pkt) = ar.add_object(id, 10200971, pos);
                pkts.push(pkt);
                let serial = {
                    let st = wb_stm(ar, id);
                    st.hole_serial += 1;
                    let s = st.hole_serial;
                    st.holes.insert(
                        s,
                        WbHole {
                            pos,
                            visual: ident,
                            generation: gen,
                            end: now + 5000,
                            hit: Vec::new(),
                        },
                    );
                    s
                };
                ar.q(
                    id,
                    now + 500,
                    Kind::Custom("world_boss_hole".into(), json!([serial])),
                );
                pkts
            }
            _ => vec![],
        }
    }
}

pub fn install(ar: &mut Arena, now: i64, initial_hp_milli: i64, remaining_ms: i64) {
    let ready = now + 3000;
    let (a, b, c) = (ar.new_id(6), ar.new_id(6), ar.new_id(6));
    let mut stats = indexmap::IndexMap::new();
    stats.insert(1, [0i64; 21]);
    ar.pk = Some(Pk {
        match_started_at: now,
        begin: ready,
        end: now + remaining_ms,
        intro_until: ready,
        intro_buffs: vec![(1, a, b, c)],
        finished: false,
        winner: 0,
        scores: [0, 0, 0],
        stats,
        ..Default::default()
    });
    ar.modes.world_boss = Some(WorldBossState {
        round_id: 1,
        boss_id: None,
        damage: Dec::ZERO,
        energy: 0,
        energy_end_at: 0,
        beam: None,
        beam_serial: 0,
        spawns: vec![
            WbSpawn {
                point: 1,
                spawn_due_at: ready + 1000,
            },
            WbSpawn {
                point: 33,
                spawn_due_at: ready + 10_000,
            },
            WbSpawn {
                point: 37,
                spawn_due_at: ready + 10_000,
            },
        ],
        drops: Vec::new(),
        initial_hp_milli,
        remaining_ms,
    });
    ar.queue(ready, Ev::Spawn(1));
    ar.queue(ready, Ev::MapTick);
}

pub fn spawn(
    ar: &mut Arena,
    wb: &mut WorldBossState,
    point: i64,
    now: i64,
    summoned: bool,
) -> Packets {
    let pos = ar
        .geometry
        .data
        .get("world_boss_spawns")
        .and_then(Value::as_array)
        .and_then(|rows| {
            rows.iter()
                .find(|r| r.get("point").and_then(Value::as_i64) == Some(point))
        })
        .and_then(|r| r.get("position").and_then(Value::as_array))
        .map(|a| {
            (
                a.first().and_then(Value::as_f64).unwrap_or(0.0),
                a.get(1).and_then(Value::as_f64).unwrap_or(0.0),
            )
        })
        .unwrap_or((0.0, 0.0));

    let reusable = ar
        .actors
        .values()
        .find(|a| {
            a.info.flag("world_boss_npc")
                && !a.alive()
                && a.info.int("point") == point
                && a.info.flag("summoned") == summoned
        })
        .map(|a| (a.id, a.generation + 1));

    let (ident, generation) = match reusable {
        Some((old_id, next_gen)) => {
            ar.active_buffs.retain(|k, _| k.0 != old_id);
            ar.bots.brains.shift_remove(&old_id);
            (old_id, next_gen)
        }
        None => (ar.new_id(5), 0),
    };

    let tpl: i64 = if point == 1 { 10001 } else { 20004 };
    let main = tpl == 10001;
    let mut info = Info::default();
    info.acct_id = ident;
    info.in_room = true;
    info.extra.insert("point".into(), json!(point));
    info.extra.insert("npc_template".into(), json!(tpl));
    info.extra.insert("pve_npc".into(), json!(true));
    info.extra.insert("world_boss_npc".into(), json!(true));
    info.extra.insert("world_boss_main".into(), json!(main));
    info.extra.insert("summoned".into(), json!(summoned));

    let mut stats = PveBalanceProfile::source_npc_stats(tpl).unwrap_or_default();
    let arms_row = table_row("AINpcTemplate_table.xml", &[("nTemplateId", tpl)]).and_then(|r| {
        table_row(
            "AINpcArmsTemplate_table.xml",
            &[("nTemplateId", r.i("nArmsId"))],
        )
    });
    let speed = arms_row.as_ref().map(|r| r.i("iSpeed")).unwrap_or(0);
    let fire_interv = arms_row
        .as_ref()
        .map(|r| r.i("iFireInterv"))
        .filter(|&v| v > 0)
        .unwrap_or(1000);
    let fire_range = arms_row.as_ref().map(|r| r.i("iFireRange")).unwrap_or(0);
    stats.insert("iSpeed".into(), speed.to_string());
    stats.insert("iFireInterv".into(), fire_interv.to_string());
    stats.insert("nFireRange".into(), fire_range.to_string());
    stats.insert("iMp".into(), "0".into());

    let (hp, max_hp) = if main {
        stats.insert("iHp".into(), MAX_HP.to_string());
        stats.insert("iArmor".into(), MAIN_ARMOR.to_string());
        stats.insert("iEgArmor".into(), MAIN_ARMOR.to_string());
        let init_hp = d(wb.initial_hp_milli) / d(1000);
        info.extra.insert("hp".into(), json!(ceil_i(init_hp)));
        info.extra.insert("max_hp".into(), json!(MAX_HP));
        (init_hp, d(MAX_HP))
    } else {
        let base_hp = stats.get("iHp").map(|s| dl(s)).unwrap_or(d(1));
        info.extra.insert("hp".into(), json!(ceil_i(base_hp)));
        info.extra.insert("max_hp".into(), json!(ceil_i(base_hp)));
        (base_hp, base_hp)
    };

    let mut actor = Actor {
        id: ident,
        info,
        camp: 2,
        stats,
        position: pos,
        spawn: pos,
        motion: None,
        motion_kind: 0,
        hp,
        max_hp,
        mp: 0,
        generation,
        forced_until: 0,
        cooldowns: indexmap::IndexMap::from([(0u8, 0i64)]),
        last_speed: speed,
        speed_lock: None,
        buff_started: indexmap::IndexMap::new(),
        buff_stacks: HashMap::new(),
        buff_versions: HashMap::new(),
        buff_sources: HashMap::new(),
        shields: Vec::new(),
        last_interval: fire_interv,
        last_attack: None,
        respawn_at: 0,
        pk_safe_until: 0,
        crystal_crits: HashMap::new(),
        crystal_heal_at: 0,
        damage_credit: None,
        dash_id: 0,
        map_rect: None,
        map_shield_hits: 0,
        ext: Default::default(),
        kit: &WORLD_BOSS_NPC_KIT,
        state: Box::new(WorldBossNpcState {
            wb_cycle_at: now + 8000,
            wb_phase: 0,
            wb_cast_until: 0,
            wb_weak_until: 0,
            wb_life_end_at: if summoned { now + 30_000 } else { 0 },
            pve_fire_range: if main { 2000 } else { 100 },
            route_point: point,
            route_previous: None,
            route_queue: Vec::new(),
            holes: HashMap::new(),
            hole_serial: 0,
        }),
    };
    if main {
        wb.boss_id = Some(ident);
    }
    actor.cooldowns.insert(0, 0);
    ar.actors.insert(ident, actor);
    vec![PveNpcKit::snapshot(ar, ident, now)]
}

fn patrol(ar: &mut Arena, id: u32, now: i64) -> P {
    let pos = ar.a(id).position_at(now);
    let point = ar.a(id).info.int("point");
    if wb_st(ar, id).route_queue.is_empty() {
        let logic_id = ar
            .geometry
            .data
            .get("world_boss_spawns")
            .and_then(Value::as_array)
            .and_then(|rows| {
                rows.iter()
                    .find(|r| r.get("point").and_then(Value::as_i64) == Some(point))
            })
            .and_then(|r| r.get("logic").and_then(Value::as_i64));
        let (route_point, route_prev) = {
            let st = wb_st(ar, id);
            (st.route_point, st.route_previous)
        };
        let nexts: Vec<i64> = logic_id
            .and_then(|lid| {
                ar.geometry
                    .data
                    .get("world_boss_logic")
                    .and_then(Value::as_array)
                    .and_then(|gs| {
                        gs.iter()
                            .find(|g| g.get("id").and_then(Value::as_i64) == Some(lid))
                    })
                    .and_then(|g| g.get("points").and_then(Value::as_array))
                    .and_then(|pts| {
                        pts.iter()
                            .find(|p| p.get("id").and_then(Value::as_i64) == Some(route_point))
                    })
                    .and_then(|n| n.get("next").and_then(Value::as_array))
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
            })
            .unwrap_or_default();
        if nexts.is_empty() {
            return pos;
        }
        let filtered: Vec<i64> = nexts
            .iter()
            .copied()
            .filter(|&i| Some(i) != route_prev)
            .collect();
        let choices = if filtered.is_empty() { nexts } else { filtered };
        let end = ar.rng.choice(&choices);
        let edge_pts: Vec<P> = ar
            .geometry
            .data
            .get("pve_paths")
            .and_then(Value::as_array)
            .and_then(|paths| {
                paths.iter().find(|p| {
                    let ends = p.get("ends").and_then(Value::as_array);
                    if let Some(ea) = ends {
                        let e0 = ea.first().and_then(Value::as_i64);
                        let e1 = ea.get(1).and_then(Value::as_i64);
                        (e0 == Some(route_point) && e1 == Some(end))
                            || (e0 == Some(end) && e1 == Some(route_point))
                    } else {
                        false
                    }
                })
            })
            .map(|edge| {
                let first_end = edge
                    .get("ends")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first()?.as_i64());
                let mut pts: Vec<P> = edge
                    .get("points")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|p| {
                                let pa = p.as_array()?;
                                Some((pa.first()?.as_f64()?, pa.get(1)?.as_f64()?))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if first_end != Some(route_point) {
                    pts.reverse();
                }
                pts.into_iter()
                    .filter(|&p| ar.geometry.can_walk_to(p))
                    .collect()
            })
            .unwrap_or_default();
        let st = wb_stm(ar, id);
        if !edge_pts.is_empty() {
            st.route_queue = edge_pts;
        }
        st.route_previous = Some(route_point);
        st.route_point = end;
    }
    let st = wb_stm(ar, id);
    while !st.route_queue.is_empty() && dist(pos, st.route_queue[0]) < 24.0 {
        st.route_queue.remove(0);
    }
    st.route_queue.first().copied().unwrap_or(pos)
}

fn special(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let phase = {
        let st = wb_stm(ar, id);
        let p = st.wb_phase;
        st.wb_phase = (p + 1) % 5;
        st.wb_cycle_at += 8000;
        p
    };
    if phase == 4 {
        wb_stm(ar, id).wb_weak_until = now + 5000;
        let mut pkts = stop(ar, id, now);
        pkts.extend(ar.buff(id, 10200961, now, None, Some(5000), None, false));
        pkts.extend(ar.buff(id, 10200962, now, None, Some(5000), None, false));
        pkts.extend(ar.buff(id, 10200963, now, None, Some(5000), None, false));
        return pkts;
    }
    let start = ar.a(id).position_at(now);
    let target = ar
        .actors
        .values()
        .filter(|t| observable_range(ar, id, t.id, now, 2000.0))
        .min_by(|a, b| {
            dist(start, a.position_at(now))
                .partial_cmp(&dist(start, b.position_at(now)))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        })
        .map(|t| (t.id, t.position_at(now)));
    let Some((_tid, dest)) = target else {
        return vec![];
    };
    let delay = if phase == 0 { 500 } else { 1000 };
    let gen = ar.a(id).generation;
    wb_stm(ar, id).wb_cast_until = now + delay;
    let mut pkts = stop(ar, id, now);
    match phase {
        0 => {
            let mut positions = vec![dest];
            let w = ar.geometry.width as i64;
            let h = ar.geometry.height as i64;
            for _ in 0..4 {
                let mut candidates = Vec::new();
                let mut x = 108;
                while x < w - 108 {
                    let mut y = 108;
                    while y < h - 108 {
                        let p = (x as f64, y as f64);
                        if ar.geometry.can_walk_to(p) && !positions.contains(&p) {
                            candidates.push(p);
                        }
                        y += 72;
                    }
                    x += 72;
                }
                if !candidates.is_empty() {
                    positions.push(ar.rng.choice(&candidates));
                }
            }
            for pos in positions {
                let (ident, pkt) = ar.add_object(id, 10200931, pos);
                pkts.push(pkt);
                ar.q(
                    id,
                    now + 500,
                    Kind::Custom("world_boss_quake".into(), json!([pos.0, pos.1, ident, gen])),
                );
            }
        }
        1 => {
            pkts.push(
                Scene {
                    skills: vec![skill_event(1020095, start, dest, 0, id, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            ar.q(
                id,
                now + 1000,
                Kind::Custom(
                    "world_boss_laser".into(),
                    json!([start.0, start.1, dest.0, dest.1, gen]),
                ),
            );
        }
        2 => {
            pkts.push(
                Scene {
                    skills: vec![skill_event(1020094, start, start, 0, id, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            ar.q(
                id,
                now + 1000,
                Kind::Custom("world_boss_summon".into(), json!([gen])),
            );
        }
        _ => {
            let (ident, pkt) = ar.add_object(id, 10200931, dest);
            pkts.push(pkt);
            ar.q(
                id,
                now + 1000,
                Kind::Custom(
                    "world_boss_hole_start".into(),
                    json!([dest.0, dest.1, ident, gen]),
                ),
            );
        }
    }
    pkts
}

pub fn tick(ar: &mut Arena, wb: &mut WorldBossState, now: i64) -> Packets {
    let mut packets = Vec::new();
    if wb.energy > 0 && wb.energy_end_at <= now && wb.beam.is_none() {
        packets.extend(clear_energy(ar, wb, now));
    }
    let drops = std::mem::take(&mut wb.drops);
    for item in drops {
        if item.template != 483 {
            wb.drops.push(item);
            continue;
        }
        let collect = wb.energy < 8
            && ar.has(1)
            && ar.a(1).alive()
            && !ar.in_stasis(1)
            && dist(ar.a(1).position_at(now), item.pos) <= 60.0;
        if now >= item.end || collect {
            if collect && now < item.end {
                packets.extend(collect_energy(ar, wb, now));
            }
            packets.push(removed(item.id));
        } else {
            wb.drops.push(item);
        }
    }
    let queued = std::mem::take(&mut wb.spawns);
    for rec in queued {
        if rec.spawn_due_at <= now {
            packets.extend(spawn(ar, wb, rec.point, now, false));
        } else {
            wb.spawns.push(rec);
        }
    }
    let actor_ids: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| a.info.flag("world_boss_npc") && a.alive())
        .map(|a| a.id)
        .collect();
    for id in actor_ids {
        if !ar.has(id) || !ar.a(id).alive() {
            continue;
        }
        let (life_end, main, cycle_at) = {
            let st = wb_st(ar, id);
            (
                st.wb_life_end_at,
                ar.a(id).info.flag("world_boss_main"),
                st.wb_cycle_at,
            )
        };
        if life_end > 0 && life_end <= now {
            let a = ar.am(id);
            a.hp = Dec::ZERO;
            a.info.extra.insert("hp".into(), json!(0));
            a.motion = None;
            packets.push(removed(id));
            continue;
        }
        if main && now >= cycle_at {
            packets.extend(special(ar, id, now));
        }
        let (cast_until, weak_until) = {
            let st = wb_st(ar, id);
            (st.wb_cast_until, st.wb_weak_until)
        };
        if now < cast_until || now < weak_until {
            packets.extend(stop(ar, id, now));
            continue;
        }
        let notice_at = ar
            .bots
            .brains
            .entry(id)
            .or_insert_with(Brain::default)
            .notice_at;
        if now >= notice_at {
            if let Some(b) = ar.bots.brains.get_mut(&id) {
                b.notice_at = now + 200;
            }
            let pos = ar.a(id).position_at(now);
            let sight = if main { 2000.0 } else { 600.0 };
            let target = ar
                .actors
                .values()
                .filter(|t| observable_range(ar, id, t.id, now, sight))
                .min_by(|a, b| {
                    dist(pos, a.position_at(now))
                        .partial_cmp(&dist(pos, b.position_at(now)))
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.id.cmp(&b.id))
                })
                .map(|t| (t.id, t.position_at(now)));
            if let Some((tid, dest)) = target {
                let in_range = dist(pos, dest) <= if main { 2000.0 } else { 100.0 };
                let goal = if main {
                    patrol(ar, id, now)
                } else if in_range {
                    pos
                } else {
                    dest
                };
                if let Some(b) = ar.bots.brains.get_mut(&id) {
                    b.goal = Some(goal);
                }
                if in_range {
                    packets.extend(WORLD_BOSS_NPC_KIT.cast(ar, id, 0, pos, dest, tid, now));
                }
            } else {
                let goal = patrol(ar, id, now);
                if let Some(b) = ar.bots.brains.get_mut(&id) {
                    b.goal = Some(goal);
                }
            }
        }
        if let Some(goal) = ar.bots.brains.get(&id).and_then(|b| b.goal) {
            packets.extend(walk(ar, id, goal, now));
        }
    }
    if wb.energy > 0 && ar.has(1) && !ar.a(1).alive() {
        packets.extend(clear_energy(ar, wb, now));
    }
    packets
}

pub fn death(ar: &mut Arena, victim_id: u32, now: i64) -> Packets {
    if victim_id == 1 {
        if let Some(stats) = ar.pk.as_mut().and_then(|p| p.stats.get_mut(&1)) {
            stats[0] += 1;
        }
        if let Some(mut wb) = ar.modes.world_boss.take() {
            let pkts = clear_energy(ar, &mut wb, now);
            ar.modes.world_boss = Some(wb);
            return pkts;
        }
        let mut pkts = Vec::new();
        for tpl in (483..491).chain(std::iter::once(10200994)) {
            pkts.extend(ar.remove_buff(1, tpl, now, false));
        }
        return pkts;
    }
    let Some(mut wb) = ar.modes.world_boss.take() else {
        return vec![];
    };
    let pkts = if ar.a(victim_id).info.flag("world_boss_main") {
        vec![]
    } else if !ar.a(victim_id).info.flag("world_boss_npc") {
        vec![]
    } else {
        let drop_id = ar.new_id(4);
        let pos = ar.a(victim_id).position_at(now);
        let drop = WbDrop {
            id: drop_id,
            template: 483,
            pos,
            end: now + 12_000,
        };
        let pkt = item_packet(
            ar.scene_id,
            &MapDrop {
                id: drop.id,
                template: drop.template,
                pos: drop.pos,
            },
        );
        wb.drops.push(drop);
        if !ar.a(victim_id).info.flag("summoned") {
            wb.spawns.push(WbSpawn {
                point: ar.a(victim_id).info.int("point"),
                spawn_due_at: now + 10_000,
            });
        }
        vec![pkt]
    };
    ar.modes.world_boss = Some(wb);
    pkts
}

pub fn record_hp(ar: &mut Arena, target_id: u32, before: Dec) {
    if ar.pk.as_ref().map_or(true, |p| p.finished) {
        return;
    }
    if !ar.a(target_id).info.flag("world_boss_main") {
        return;
    }
    let loss = (before - ar.a(target_id).hp).max(Dec::ZERO);
    if loss <= Dec::ZERO {
        return;
    }
    let Some((src_id, src_gen)) = ar.a(target_id).damage_credit else {
        return;
    };
    let Some(src) = ar.actors.get(&src_id) else {
        return;
    };
    if src.generation != src_gen || src.camp == ar.a(target_id).camp {
        return;
    }
    let owner_id = if src_id == 1 {
        1
    } else {
        src.info.int("owner") as u32
    };
    if owner_id == 1 && src.camp == ar.a(1).camp {
        if let Some(wb) = ar.modes.world_boss.as_mut() {
            wb.damage += loss;
        }
    }
}

pub fn energy_level(ar: &Arena, id: u32, now: i64) -> usize {
    if ar.geometry.id != MAP || id != 1 || ar.pk.is_none() {
        return 0;
    }
    let Some(wb) = ar.modes.world_boss.as_ref() else {
        return 0;
    };
    if ar.a(1).alive() && wb.energy_end_at > now {
        wb.energy.min(7)
    } else {
        0
    }
}

pub fn beam_active(ar: &Arena, id: u32, now: i64) -> bool {
    if ar.geometry.id != MAP || id != 1 || ar.pk.is_none() {
        return false;
    }
    let Some(beam) = ar.modes.world_boss.as_ref().and_then(|wb| wb.beam.as_ref()) else {
        return false;
    };
    beam.end > now && ar.a(1).alive() && beam.generation == ar.a(1).generation
}

pub fn replacement(ar: &Arena, wb: &WorldBossState) -> Packet {
    if wb.energy >= 8 {
        Packet::new(1579, props(1020099, 1, 1, 0, 0))
    } else {
        let mut p = ar.a(1).kit.cooldown(ar, 1, 1, false);
        p.mid = 1579;
        p.body.truncate(22);
        p
    }
}

pub fn clear_energy(ar: &mut Arena, wb: &mut WorldBossState, now: i64) -> Packets {
    let replaced = wb.energy >= 8;
    let beam = wb.beam.take();
    wb.energy = 0;
    wb.energy_end_at = 0;
    let mut pkts = Vec::new();
    if let Some(b) = beam {
        pkts.push(expired(b.visual));
    }
    for tpl in (483..491).chain(std::iter::once(10200994)) {
        pkts.extend(ar.remove_buff(1, tpl, now, false));
    }
    if replaced {
        pkts.push(replacement(ar, wb));
        pkts.push(ar.a(1).kit.cooldown(ar, 1, 1, false));
    }
    pkts
}

pub fn collect_energy(ar: &mut Arena, wb: &mut WorldBossState, now: i64) -> Packets {
    if wb.energy >= 8 {
        return vec![];
    }
    let mut pkts = Vec::new();
    for tpl in 483..490 {
        pkts.extend(ar.remove_buff(1, tpl, now, false));
    }
    wb.energy += 1;
    wb.energy_end_at = now + 120_000;
    pkts.extend(ar.buff(
        1,
        482 + wb.energy as i64,
        now,
        None,
        Some(120_000),
        None,
        false,
    ));
    if wb.energy == 8 {
        pkts.push(replacement(ar, wb));
    }
    pkts
}

pub fn cast_energy(ar: &mut Arena, id: u32, dest: P, now: i64) -> Packets {
    let Some(wb) = ar.modes.world_boss.as_ref() else {
        return vec![];
    };
    let a = ar.a(id);
    if wb.energy != 8
        || wb.energy_end_at <= now
        || !a.alive()
        || ar.blocked(id, "attack", now)
        || ar.skill_sealed(id, 1, now)
        || wb.beam.is_some()
        || a.forced_until > now
        || a.motion.map_or(false, |m| a.motion_kind != 0 && m.3 > now)
    {
        return vec![];
    }
    let start = a.position_at(now);
    if start == dest || !ar.geometry.inside(dest) {
        return vec![];
    }
    let k = ar.a(id).kit;
    let mut pkts = k.interrupt(ar, id, now, false);
    {
        let a = ar.am(id);
        a.position = start;
        a.motion = None;
    }
    let raw_end = point_at(start, dest, 1000.0 / dist(start, dest));
    let end = (pyround(raw_end.0) as f64, pyround(raw_end.1) as f64);
    let visual = ar.new_id(2);
    let gen = ar.a(id).generation;
    let serial = {
        let wb = ar.modes.world_boss.as_mut().unwrap();
        wb.beam_serial += 1;
        let s = wb.beam_serial;
        wb.beam = Some(WbBeam {
            serial: s,
            start,
            dest: end,
            end: now + 3530,
            generation: gen,
            visual,
        });
        s
    };
    pkts.push(stop_move(ar.scene_id, id, start));
    pkts.push(
        Scene {
            skills: vec![skill_event(1020099, start, end, 0, id, 1)],
            ..Default::default()
        }
        .packet(),
    );
    pkts.extend(ar.buff(id, 10200994, now, None, Some(3530), None, false));
    ar.q(
        id,
        now + 200,
        Kind::Custom("world_boss_beam".into(), json!([serial, 0])),
    );
    ar.q(
        id,
        now + 3530,
        Kind::Custom("world_boss_beam_end".into(), json!([serial])),
    );
    pkts
}

pub fn player_event(ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
    let Some(arr) = data.as_array() else {
        return vec![];
    };
    let serial = arr.first().and_then(Value::as_u64).unwrap_or(0);
    let Some(beam) = ar
        .modes
        .world_boss
        .as_ref()
        .and_then(|wb| wb.beam.clone())
        .filter(|b| b.serial == serial)
    else {
        return vec![];
    };
    if ar.pk.as_ref().map_or(true, |p| p.finished)
        || !ar.a(id).alive()
        || ar.a(id).generation != beam.generation
    {
        return vec![];
    }
    if kind == "world_boss_beam_end" {
        let Some(mut wb) = ar.modes.world_boss.take() else {
            return vec![];
        };
        let pkts = clear_energy(ar, &mut wb, now);
        ar.modes.world_boss = Some(wb);
        return pkts;
    }
    let index = arr.get(1).and_then(Value::as_u64).unwrap_or(0);
    let mut pkts = vec![Scene {
        skills: vec![skill_event(1020099, beam.start, beam.dest, 0, id, 0)],
        ..Default::default()
    }
    .packet()];
    if index == 0 {
        let fire = W::default()
            .u32(beam.visual)
            .u32(id)
            .i16(beam.start.0 as i16)
            .i16(beam.start.1 as i16)
            .i16(beam.dest.0 as i16)
            .i16(beam.dest.1 as i16)
            .i16(32767)
            .u32(1020099)
            .done();
        pkts.push(
            Scene {
                fires: vec![fire],
                ..Default::default()
            }
            .packet(),
        );
    }
    for tid in targets(ar, id, beam.start, 1036.0, now, &[]) {
        if in_strip(
            ar.a(tid).position_at(now),
            beam.start,
            beam.dest,
            1000.0,
            144.0,
        ) {
            let mut dmg = Dmg::to(tid);
            dmg.school = School::True;
            pkts.extend(ar.damage(id, d(10_000), now, dmg).0);
        }
    }
    if index < 29 {
        ar.q(
            id,
            now + 111,
            Kind::Custom("world_boss_beam".into(), json!([serial, index + 1])),
        );
    }
    pkts
}

pub fn resume(ar: &Arena, now: i64) -> Packets {
    let Some(wb) = ar.modes.world_boss.as_ref() else {
        return vec![];
    };
    let mut pkts = Vec::new();
    if wb.energy >= 8 {
        pkts.push(replacement(ar, wb));
    }
    if let Some(beam) = wb.beam.as_ref() {
        if beam.end > now && ar.has(1) && ar.a(1).alive() && ar.a(1).generation == beam.generation {
            let fire = W::default()
                .u32(beam.visual)
                .u32(1)
                .i16(beam.start.0 as i16)
                .i16(beam.start.1 as i16)
                .i16(beam.dest.0 as i16)
                .i16(beam.dest.1 as i16)
                .i16(32767)
                .u32(1020099)
                .done();
            pkts.push(
                Scene {
                    fires: vec![fire],
                    ..Default::default()
                }
                .packet(),
            );
        }
    }
    for p in &ar.pending {
        if let Ev::Actor(src_id, Kind::Custom(kind, data)) = &p.ev {
            if kind == "world_boss_laser" {
                if let Some(arr) = data.as_array() {
                    let start = (
                        arr.first().and_then(Value::as_f64).unwrap_or(0.0),
                        arr.get(1).and_then(Value::as_f64).unwrap_or(0.0),
                    );
                    let dest = (
                        arr.get(2).and_then(Value::as_f64).unwrap_or(0.0),
                        arr.get(3).and_then(Value::as_f64).unwrap_or(0.0),
                    );
                    let gen = arr.get(4).and_then(Value::as_u64).unwrap_or(u64::MAX) as u32;
                    if ar.has(*src_id) && ar.a(*src_id).alive() && ar.a(*src_id).generation == gen {
                        pkts.push(
                            Scene {
                                skills: vec![skill_event(1020095, start, dest, 0, *src_id, 1)],
                                ..Default::default()
                            }
                            .packet(),
                        );
                    }
                }
            }
        }
    }
    pkts
}

impl WorldBossState {
    pub fn energy_bonus(&self) -> i64 {
        ENERGY_FLAT[self.energy.min(ENERGY_FLAT.len() - 1)]
    }

    pub fn synchronize(
        &mut self,
        ar: &mut Arena,
        round_id: i64,
        hp_milli: i64,
        closed: bool,
        now: i64,
    ) -> Packets {
        if ar.pk.as_ref().map_or(true, |p| p.finished) {
            return vec![];
        }
        if round_id != self.round_id || closed {
            return self.finish(ar, now);
        }
        if let Some(bid) = self.boss_id {
            let new_hp = d(hp_milli) / d(1000);
            if ar
                .actors
                .get(&bid)
                .map_or(false, |b| b.alive() && b.hp != new_hp)
            {
                ar.am(bid).hp = new_hp;
                ar.am(bid)
                    .info
                    .extra
                    .insert("hp".into(), json!(ceil_i(new_hp)));
                return vec![hp_packet(bid, ceil_i(new_hp))];
            }
        }
        vec![]
    }

    pub fn finish(&mut self, ar: &mut Arena, now: i64) -> Packets {
        if ar.pk.as_ref().map_or(true, |p| p.finished) {
            return vec![];
        }
        let mut pkts = clear_energy(ar, self, now);
        if let Some(p) = ar.pk.as_mut() {
            p.finished = true;
            p.elapsed = ((now - p.begin) / 1000).max(0);
        }
        let acct_id = ar.actors.get(&1).map(|a| a.info.acct_id).unwrap_or(0);
        for a in ar.actors.values_mut() {
            a.position = a.position_at(now);
            a.motion = None;
        }
        ar.pending.clear();
        pkts.push(Packet::new(
            1707,
            W::default()
                .u32(0)
                .u32(ar.scene_id)
                .u32(acct_id)
                .u32(1)
                .u32(0)
                .done(),
        ));
        pkts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_boss_energy_bonus_matches_table() {
        let mut st = WorldBossState::default();
        assert_eq!(st.energy_bonus(), 0);
        st.energy = 1;
        assert_eq!(st.energy_bonus(), 400);
        st.energy = 7;
        assert_eq!(st.energy_bonus(), 2500);
        st.energy = 99;
        assert_eq!(st.energy_bonus(), 2500);
    }
}
