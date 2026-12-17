//! Port of `map_portals.py`, `lightning_map.py`, `maya_map.py`, `cow_objectives.py`, and `totem_objectives.py`.

use super::super::arena::{Actor, Arena, Info, Kind, Shot};
use super::super::data::{table_row, Row, RowExt};
use super::super::entry::npc_snapshot;
use super::super::geometry::{dist, pyround, rect_contact, P};
use super::super::kits::Kit;
use super::super::num::{ceil_i, d, Dec, School};
use super::super::pk;
use super::super::protocol::{
    move_event, removed, skill_event, stop_move, Packet, Packets, Scene, W,
};
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{BTreeMap, HashMap, HashSet};

// ── Map Portals (Map 35 / Map 40) ──

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Portal {
    pub index: i32,
    pub position: P,
    pub radius: f64,
    pub state: i32,
    pub cooldown_ms: i64,
    pub destinations: Vec<i32>,
    pub ready_at: i64,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct PortalState {
    pub portals: BTreeMap<i32, Portal>,
}

impl PortalState {
    pub fn install(ar: &Arena) -> Self {
        let mut portals = BTreeMap::new();
        if let Some(arr) = ar.geometry.data.get("portals").and_then(|v| v.as_array()) {
            for p in arr {
                let idx = p.get("index").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                let pos_a = p.get("position").and_then(|v| v.as_array());
                let pos = (
                    pos_a.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0),
                    pos_a.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0),
                );
                let dests = p
                    .get("destinations")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_i64().map(|n| n as i32))
                            .collect()
                    })
                    .unwrap_or_default();
                portals.insert(
                    idx,
                    Portal {
                        index: idx,
                        position: pos,
                        radius: p.get("radius").and_then(|v| v.as_f64()).unwrap_or(48.0),
                        state: p.get("state").and_then(|v| v.as_i64()).unwrap_or(1) as i32,
                        cooldown_ms: p
                            .get("cooldown_ms")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(10_000),
                        destinations: dests,
                        ready_at: 0,
                    },
                );
            }
        }
        Self { portals }
    }

    pub fn snapshot(&self) -> Packet {
        let mut w = W::default().u16(self.portals.len() as u16);
        for (&idx, p) in &self.portals {
            w = w.i32(idx).i32(p.state);
        }
        Packet::new(1589, w.done())
    }

    pub fn eligible(ar: &Arena, id: u32, now: i64) -> bool {
        let a = ar.a(id);
        a.alive()
            && !a.info.npc()
            && !ar.is_untargetable(id)
            && a.info.int("_portal_exit_id") == 0
            && !ar.blocked(id, "move", now)
            && !a.kit.bot_has_channel_or_ready(ar, id)
            && !a.motion.map_or(false, |m| m.3 > now && a.motion_kind != 0)
    }

    pub fn landing(ar: &Arena, id: u32, center: P, now: i64) -> Option<P> {
        let water = ar.water_rects(now);
        let occupied: Vec<P> = ar
            .actors
            .values()
            .filter(|a| {
                a.id != id && a.alive() && !a.info.flag("map_object") && !ar.is_untargetable(a.id)
            })
            .map(|a| a.position_at(now))
            .collect();
        let mut cands = Vec::new();
        for dx in -3..=3 {
            for dy in -3..=3 {
                if ((dx * dx + dy * dy) as f64).sqrt() <= 3.0 {
                    cands.push((center.0 + 24.0 * dx as f64, center.1 + 24.0 * dy as f64));
                }
            }
        }
        cands.sort_by(|a, b| dist(center, *a).total_cmp(&dist(center, *b)));
        for pos in cands {
            if ar.geometry.clamp_tank_position(pos) == pos
                && ar
                    .geometry
                    .wall_contact(pos, pos, 35.999, &[], false)
                    .is_none()
                && ar
                    .geometry
                    .wall_contact(center, pos, 0.0, &[], false)
                    .is_none()
                && rect_contact(pos, pos, &water, 35.999).is_none()
                && occupied.iter().all(|p| dist(pos, *p) >= 72.0)
            {
                return Some(pos);
            }
        }
        None
    }

    pub fn tick(&mut self, ar: &mut Arena, now: i64) -> Packets {
        let Some(pk_st) = ar.pk.as_ref() else {
            return vec![];
        };
        if pk_st.finished || now < pk_st.intro_until {
            return vec![];
        }
        if ar.geometry.id == 40 {
            let ids: Vec<u32> = ar.actors.keys().copied().collect();
            for id in ids {
                let exit_id = ar.a(id).info.int("_portal_exit_id") as i32;
                if let Some(ep) = self.portals.get(&exit_id) {
                    if dist(ar.a(id).position_at(now), ep.position) > ep.radius {
                        ar.am(id).info.extra.remove("_portal_exit_id");
                    }
                }
            }
        }
        let mut packets = Vec::new();
        let mut changed = false;
        let mut moved = HashSet::new();
        let keys: Vec<i32> = self.portals.keys().copied().collect();
        let water = ar.water_rects(now);
        for key in keys {
            let (dest_idx, center, radius, cd) = {
                let p = self.portals.get_mut(&key).unwrap();
                if p.destinations.is_empty() {
                    continue;
                }
                if p.state == 2 && now >= p.ready_at {
                    p.state = 1;
                    changed = true;
                }
                if p.state != 1 {
                    continue;
                }
                (p.destinations[0], p.position, p.radius, p.cooldown_ms)
            };
            let Some(dest_center) = self.portals.get(&dest_idx).map(|p| p.position) else {
                continue;
            };
            let mut actor_ids: Vec<u32> = ar.actors.keys().copied().collect();
            actor_ids.sort_unstable();
            for id in actor_ids {
                if moved.contains(&id) || !Self::eligible(ar, id, now) {
                    continue;
                }
                let pos = ar.a(id).position_at(now);
                if dist(pos, center) > radius
                    || ar
                        .geometry
                        .wall_contact(pos, center, 0.0, &[], false)
                        .is_some()
                    || rect_contact(pos, center, &water, 0.0).is_some()
                {
                    continue;
                }
                let Some(dest) = Self::landing(ar, id, dest_center, now) else {
                    continue;
                };
                let map_id = ar.geometry.id;
                {
                    let a = ar.am(id);
                    a.position = dest;
                    a.motion = None;
                    a.motion_kind = 0;
                    if map_id == 40 {
                        a.info
                            .extra
                            .insert("_portal_exit_id".into(), json!(dest_idx));
                    }
                }
                if let Some(brain) = ar.bots.brains.get_mut(&id) {
                    brain.path.clear();
                    brain.repath_at = 0;
                }
                packets.push(stop_move(ar.scene_id, id, dest));
                moved.insert(id);
                if let Some(p) = self.portals.get_mut(&key) {
                    p.state = 2;
                    p.ready_at = now + cd;
                }
                changed = true;
                break;
            }
        }
        if changed {
            packets.push(self.snapshot());
        }
        packets
    }

    /// Exact port of `map_portals.route(arena, actor, brain, goal, direct, now)`.
    pub fn route(ar: &mut Arena, id: u32, goal: P, direct: Vec<P>, now: i64) -> Vec<P> {
        if !Self::eligible(ar, id, now) {
            return direct;
        }
        let Some(portals_snap): Option<Vec<(i32, P, P)>> = ar.modes.portals.as_ref().map(|ps| {
            ps.portals
                .values()
                .filter(|p| p.state == 1 && !p.destinations.is_empty())
                .filter_map(|p| {
                    let leave = ps.portals.get(&p.destinations[0])?.position;
                    Some((p.index, p.position, leave))
                })
                .collect()
        }) else {
            return direct;
        };
        if portals_snap.is_empty() {
            return direct;
        }
        let pos = ar.a(id).position_at(now);
        let path_cost = |start: P, path: &[P], end: P| -> f64 {
            let Some(&last) = path.last() else {
                return f64::INFINITY;
            };
            if dist(last, end) > 72.0 {
                return f64::INFINITY;
            }
            let mut total = 0.0;
            let mut prev = start;
            for &q in path {
                total += dist(prev, q);
                prev = q;
            }
            total
        };
        let mut best = path_cost(pos, &direct, goal);
        let mut chosen = direct;
        let obs = ar.bots.brains[&id].observations.clone();
        for (_idx, enter, leave) in portals_snap {
            if dist(pos, enter) + dist(leave, goal) + 96.0 >= best {
                continue;
            }
            let danger: f64 = obs
                .iter()
                .filter(|s| !s.barrier && now - s.observed_at <= 2000)
                .map(|s| (480.0 - dist(leave, s.pos)).max(0.0))
                .sum();
            if dist(pos, enter) + dist(leave, goal) + danger + 96.0 >= best {
                continue;
            }
            let mut n = ar
                .bots
                .navigation
                .take()
                .unwrap_or_else(super::super::bot::Navigation::new);
            let first = n.path(&ar.geometry, pos, enter, &[], &[]);
            let second = n.path(&ar.geometry, leave, goal, &[], &[]);
            ar.bots.navigation = Some(n);
            let total =
                path_cost(pos, &first, enter) + path_cost(leave, &second, goal) + danger + 96.0;
            if total < best {
                chosen = first;
                best = total;
            }
        }
        chosen
    }
}

// ── Maya Map Chieftain Quest ──

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct MayaQuest {
    pub hunter: u8,
    pub kills: u32,
    pub finished: bool,
    pub winner: u8,
    pub quest_due_at: i64,
}

impl MayaQuest {
    pub fn install(ar: &mut Arena) -> Self {
        let intro_until = ar.pk.as_ref().map(|p| p.intro_until).unwrap_or(0);
        let hunter = ar.rng.choice(&[1u8, 2]);
        Self {
            hunter,
            kills: 0,
            finished: false,
            winner: 0,
            quest_due_at: intro_until + 90_000,
        }
    }

    pub fn on_death(&mut self, ar: &mut Arena, victim_camp: u8, now: i64) -> bool {
        if self.finished {
            return false;
        }
        if now > self.quest_due_at {
            return self.award(ar, 3 - self.hunter);
        }
        if victim_camp == self.hunter {
            return false;
        }
        self.kills += 1;
        if self.kills >= 2 {
            return self.award(ar, self.hunter);
        }
        false
    }

    fn award(&mut self, ar: &mut Arena, camp: u8) -> bool {
        if self.finished {
            return false;
        }
        self.finished = true;
        self.winner = camp;
        if let Some(p) = ar.pk.as_mut() {
            p.scores[camp as usize] += 3;
        }
        true
    }
}

// ── Lightning Map Energy & Electric Tower ticks ──

pub fn tick_energy_tower(
    ar: &mut Arena,
    tower_id: u32,
    ready_at: &mut i64,
    next_tick_at: &mut i64,
    now: i64,
) -> Packets {
    if !ar.a(tower_id).alive() || now < *next_tick_at || now < *ready_at {
        return vec![];
    }
    *next_tick_at = now + 200;
    let camp = ar.a(tower_id).camp;
    let spawn = ar.a(tower_id).spawn;
    let water = ar.water_rects(now);
    let targets: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| {
            !a.info.npc()
                && a.alive()
                && ar.is_area_targetable(a.id)
                && a.camp == camp
                && dist(spawn, a.position_at(now)) <= 300.0
                && ar
                    .geometry
                    .wall_contact(spawn, a.position_at(now), 0.0, &[], false)
                    .is_none()
                && rect_contact(spawn, a.position_at(now), &water, 0.0).is_none()
        })
        .map(|a| a.id)
        .collect();
    if targets.is_empty() {
        return vec![];
    }
    *ready_at = now + 30_000;
    let mut packets = ar.b(tower_id, 10001323, now, None);
    packets.push(
        Scene {
            skills: vec![skill_event(1000132, spawn, spawn, tower_id, tower_id, 0)],
            ..Default::default()
        }
        .packet(),
    );
    for tid in targets {
        packets.extend(ar.b(tower_id, 10001321, now, Some(tid)));
        packets.extend(ar.b(tower_id, 10001322, now, Some(tid)));
    }
    packets
}

pub fn tick_electric_tower(
    ar: &mut Arena,
    tower_id: u32,
    ready_at: &mut i64,
    next_tick_at: &mut i64,
    now: i64,
) -> Packets {
    if now < *next_tick_at || now < *ready_at {
        return vec![];
    }
    *next_tick_at = now + 200;
    let camp = ar.a(tower_id).camp;
    let spawn = ar.a(tower_id).spawn;
    let water = ar.water_rects(now);
    let mut best: Option<(f64, u32, P)> = None;
    for a in ar.actors.values() {
        if a.info.npc() || !a.alive() || !ar.is_area_targetable(a.id) || a.camp == camp {
            continue;
        }
        let btypes = ar.buff_types(a.id, now);
        if btypes.contains(&26) && !btypes.contains(&32) {
            continue;
        }
        let pos = a.position_at(now);
        let d_val = dist(spawn, pos);
        if d_val <= 450.0
            && ar
                .geometry
                .wall_contact(spawn, pos, 0.0, &[], false)
                .is_none()
            && rect_contact(spawn, pos, &water, 0.0).is_none()
        {
            if best.map_or(true, |(bd, bid, _)| {
                d_val < bd || (d_val == bd && a.id < bid)
            }) {
                best = Some((d_val, a.id, pos));
            }
        }
    }
    let Some((_, tid, dest)) = best else {
        return vec![];
    };
    *ready_at = now + 5000;
    let mut opt = Shot::physical_basic();
    opt.basic = false;
    opt.school = super::super::num::School::True;
    opt.target = Some(tid);
    ar.shoot(tower_id, 1000114, spawn, dest, now, Dec::ZERO, opt)
}

// ── Map1 / Map19 / Map35 Robos & MayaChieftain (`robo_actions.py`) ──

#[derive(Default)]
struct RoboState {
    shot_skill: i64,
    shot_interval: i64,
    shot_energy: bool,
}

pub struct RoboKit;
pub static ROBO_KIT: RoboKit = RoboKit;

impl Kit for RoboKit {
    fn name(&self) -> &'static str {
        "robo"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(RoboState::default())
    }

    fn slots(&self) -> &'static [u8] {
        &[0]
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn cast(
        &self,
        ar: &mut Arena,
        id: u32,
        slot: u8,
        start: P,
        dest: P,
        _target: u32,
        now: i64,
    ) -> Packets {
        let cd0 = ar.a(id).cooldowns.get(&0).copied().unwrap_or(0);
        if slot != 0
            || !ar.a(id).alive()
            || ar.blocked(id, "attack", now)
            || cd0 > now
            || start == dest
        {
            return vec![];
        }
        let (shot_skill, shot_interval, shot_energy) = {
            let st = ar.a(id).st::<RoboState>();
            (st.shot_skill, st.shot_interval, st.shot_energy)
        };
        let gen = ar.a(id).generation;
        ar.am(id).cooldowns.insert(0, now + shot_interval);
        let mut opt = Shot::physical_basic();
        opt.school = if shot_energy {
            School::Energy
        } else {
            School::Physical
        };
        let packets = ar.shoot(id, shot_skill, start, dest, now, d(100), opt);
        for offset in [300i64, 600] {
            ar.q(
                id,
                now + offset,
                Kind::Custom("robo_shot".into(), json!([gen, dest.0, dest.1])),
            );
        }
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind != "robo_shot" {
            return vec![];
        }
        let gen = data.get(0).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let dx = data.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let dy = data.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0);
        if gen != ar.a(id).generation || !ar.a(id).alive() || ar.blocked(id, "attack", now) {
            return vec![];
        }
        let start = ar.a(id).position_at(now);
        let dest = (dx, dy);
        if start == dest {
            return vec![];
        }
        let (shot_skill, shot_energy) = {
            let st = ar.a(id).st::<RoboState>();
            (st.shot_skill, st.shot_energy)
        };
        let mut opt = Shot::physical_basic();
        opt.school = if shot_energy {
            School::Energy
        } else {
            School::Physical
        };
        ar.shoot(id, shot_skill, start, dest, now, d(100), opt)
    }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, _now: i64) -> Packets {
        if was_alive && !ar.a(id).alive() {
            vec![removed(id)]
        } else {
            vec![]
        }
    }

    fn respawn_override(
        &self,
        ar: &mut Arena,
        id: u32,
        now: i64,
        generation: u32,
    ) -> Option<Packets> {
        if ar.a(id).alive() || ar.a(id).generation != generation {
            return Some(vec![]);
        }
        let a = ar.am(id);
        a.generation += 1;
        a.hp = a.max_hp;
        a.info.extra.insert("hp".into(), json!(ceil_i(a.hp)));
        a.position = a.spawn;
        a.motion = None;
        a.forced_until = 0;
        a.cooldowns.clear();
        a.cooldowns.insert(0, now);
        Some(vec![npc_snapshot(ar, id, now)])
    }
}

pub fn install_robos(ar: &mut Arena) {
    let defs = ar
        .geometry
        .data
        .get("robos")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let is_maya = ar.geometry.id == 1;
    for def in defs {
        let ident = ar.new_id(5);
        let camp = def.get("camp").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
        let pos_a = def.get("position").and_then(|v| v.as_array());
        let spawn = (
            pos_a.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0),
            pos_a.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0),
        );
        let tpl = def
            .get("npc_template")
            .or_else(|| def.get("template"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let mut info = Info {
            acct_id: 0,
            name: if is_maya {
                "Tù Trưởng (1 điểm)".into()
            } else {
                "Robo".into()
            },
            tank_id: 10000019,
            tank_level: 1,
            human: false,
            in_room: true,
            ..Default::default()
        };
        info.extra.insert("npc_template".into(), json!(tpl));
        info.extra.insert("robo".into(), json!(true));
        if is_maya {
            info.extra.insert("chieftain".into(), json!(true));
        }
        for k in ["point", "logic", "paths"] {
            if let Some(v) = def.get(k) {
                info.extra.insert(k.into(), v.clone());
            }
        }
        if let Some(pt) = def.get("point").cloned() {
            info.extra.insert("point".into(), pt);
        }
        ar.spawn_actor_kit(ident, info, camp, spawn, &ROBO_KIT);
        let a = ar.am(ident);
        if is_maya {
            a.hp = d(1494);
            a.max_hp = d(1494);
            a.last_speed = 90;
            for (k, v) in [
                ("iHp", "1494"),
                ("iAttack", "301.6"),
                ("iEgAtk", "301.6"),
                ("iArmor", "225"),
                ("iEgArmor", "225"),
                ("iCentesis", "0"),
                ("iEgCtsis", "0"),
                ("iSpeed", "90"),
                ("iFireInterv", "4000"),
                ("nFireRange", "480"),
                ("iMp", "0"),
            ] {
                a.stats.insert(k.into(), v.into());
            }
            let st = a.st_mut::<RoboState>();
            st.shot_skill = 1000041;
            st.shot_interval = 4000;
            st.shot_energy = false;
        } else {
            a.hp = d(1800);
            a.max_hp = d(1800);
            a.last_speed = 60;
            for (k, v) in [
                ("iHp", "1800"),
                ("iAttack", "187.2"),
                ("iEgAtk", "187.2"),
                ("iArmor", "100"),
                ("iEgArmor", "200"),
                ("iCentesis", "0"),
                ("iEgCtsis", "0"),
                ("iSpeed", "60"),
                ("iFireInterv", "2250"),
                ("nFireRange", "480"),
                ("iMp", "0"),
            ] {
                a.stats.insert(k.into(), v.into());
            }
            let st = a.st_mut::<RoboState>();
            st.shot_skill = 1000006;
            st.shot_interval = 2250;
            st.shot_energy = true;
        }
        a.cooldowns.clear();
        a.cooldowns.insert(0, 0);
    }
}

// ── Map18 Totems & Map21 Energy/Electric Towers (`totem_objectives.py`, `lightning_map.py`) ──

#[derive(Default)]
struct TotemState {
    color_buff: i64,
    energy_tower: bool,
    electric_tower: bool,
}

pub struct TotemKit;
pub static TOTEM_KIT: TotemKit = TotemKit;

impl Kit for TotemKit {
    fn name(&self) -> &'static str {
        "totem"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(TotemState::default())
    }

    fn slots(&self) -> &'static [u8] {
        &[]
    }

    fn pinned(&self) -> bool {
        true
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn cc_immune(&self, _ar: &Arena, _id: u32, _now: i64) -> bool {
        true
    }

    fn damage_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        ar.a(id).st::<TotemState>().electric_tower
    }

    // lightning_map.ElectricTower.commit_hp suppresses even unchanged HP packets.
    fn commit_hp_override(
        &self,
        ar: &mut Arena,
        id: u32,
        _: Dec,
        _: i64,
        _: bool,
    ) -> Option<Packets> {
        ar.a(id).st::<TotemState>().electric_tower.then(Vec::new)
    }

    fn reject_buff(&self, ar: &Arena, id: u32, row: &Row, source: u32, _now: i64) -> bool {
        let st = ar.a(id).st::<TotemState>();
        let bid = row.i("nBuffId");
        if st.electric_tower {
            return !(source == id && bid == st.color_buff);
        }
        if st.energy_tower && source == id && bid == 10001323 {
            return false;
        }
        let scamp = ar.actors.get(&source).map(|a| a.camp).unwrap_or(0);
        scamp == ar.a(id).camp && !(source == id && bid == st.color_buff)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let (color_buff, is_energy) = {
            let st = ar.a(id).st::<TotemState>();
            (st.color_buff, st.energy_tower)
        };
        if is_energy {
            if let Some(lt) = ar.modes.lightning.as_mut() {
                lt.energy_ready.insert(id, now);
                lt.energy_next_tick.insert(id, now);
            }
        }
        let mut out = vec![npc_snapshot(ar, id, now)];
        if color_buff > 0 {
            out.extend(ar.buff(id, color_buff, now, None, Some(-1), None, false));
        }
        out
    }

    fn cast(
        &self,
        _ar: &mut Arena,
        _id: u32,
        _slot: u8,
        _start: P,
        _dest: P,
        _target: u32,
        _now: i64,
    ) -> Packets {
        vec![]
    }

    fn flight(
        &self,
        ar: &mut Arena,
        _id: u32,
        f: super::super::arena::Flight,
        now: i64,
    ) -> Option<Packets> {
        if f.template != 1000114 && f.template != 1001114 {
            return None;
        }
        let target = f.target.and_then(|tid| {
            ar.actors.get(&tid).map(|a| {
                (
                    tid,
                    a.alive(),
                    a.info.npc(),
                    a.generation,
                    a.position_at(now),
                )
            })
        });
        let Some((tid, alive, is_npc, gen, tpos)) = target else {
            return Some(vec![super::super::protocol::expired(f.id)]);
        };
        if !alive || is_npc || !ar.is_area_targetable(tid) || Some(gen) != f.target_generation {
            return Some(vec![super::super::protocol::expired(f.id)]);
        }
        let btypes = ar.buff_types(tid, now);
        if btypes.contains(&26) && !btypes.contains(&32) {
            return Some(vec![super::super::protocol::expired(f.id)]);
        }
        let water = ar.water_rects(now);
        if rect_contact(f.pos, tpos, &water, 0.0).is_some() {
            return Some(vec![super::super::protocol::expired(f.id)]);
        }
        None
    }

    fn on_bullet_hit(
        &self,
        ar: &mut Arena,
        id: u32,
        f: &super::super::arena::Flight,
        target: u32,
        now: i64,
    ) -> Packets {
        if f.template != 1000114 && f.template != 1001114 {
            return vec![];
        }
        let mut packets = ar.b(id, 10001141, now, Some(target));
        if !packets.is_empty() {
            let gen = ar.a(target).generation;
            let ver = ar
                .a(target)
                .buff_versions
                .get(&10001141)
                .copied()
                .unwrap_or(0);
            ar.q(
                id,
                now + 1000,
                super::super::arena::Kind::Custom(
                    "electric_damage".into(),
                    json!([target, gen, ver]),
                ),
            );
        }
        let mut visited: HashSet<u32> = f.hits.iter().map(|h| h.0).collect();
        visited.insert(target);
        if visited.len() < 5 {
            let pos = ar.a(target).position_at(now);
            let camp = ar.a(id).camp;
            let water = ar.water_rects(now);
            let mut best: Option<(f64, u32, P)> = None;
            for a in ar.actors.values() {
                if a.info.npc()
                    || !a.alive()
                    || !ar.is_area_targetable(a.id)
                    || a.camp == camp
                    || visited.contains(&a.id)
                {
                    continue;
                }
                let btypes = ar.buff_types(a.id, now);
                if btypes.contains(&26) && !btypes.contains(&32) {
                    continue;
                }
                let apos = a.position_at(now);
                let d_val = dist(pos, apos);
                if d_val <= 360.0
                    && ar
                        .geometry
                        .wall_contact(pos, apos, 0.0, &[], false)
                        .is_none()
                    && rect_contact(pos, apos, &water, 0.0).is_none()
                {
                    if best.map_or(true, |(bd, bid, _)| {
                        d_val < bd || (d_val == bd && a.id < bid)
                    }) {
                        best = Some((d_val, a.id, apos));
                    }
                }
            }
            if let Some((_, nxt_id, nxt_pos)) = best {
                let mut opt = Shot::physical_basic();
                opt.basic = false;
                opt.school = School::True;
                opt.target = Some(nxt_id);
                opt.hit_ids = visited.into_iter().map(|v| (v, 0)).collect();
                packets.extend(ar.shoot(id, 1001114, pos, nxt_pos, now, Dec::ZERO, opt));
            }
        }
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind != "electric_damage" {
            return vec![];
        }
        let Some(arr) = data.as_array() else {
            return vec![];
        };
        let Some(tid) = arr.first().and_then(|v| v.as_u64()).map(|v| v as u32) else {
            return vec![];
        };
        let Some(gen) = arr.get(1).and_then(|v| v.as_u64()).map(|v| v as u32) else {
            return vec![];
        };
        let Some(ver) = arr.get(2).and_then(|v| v.as_i64()) else {
            return vec![];
        };
        let Some(t) = ar.actors.get(&tid) else {
            return vec![];
        };
        if !t.alive() || t.generation != gen || t.buff_versions.get(&10001141).copied() != Some(ver)
        {
            return vec![];
        }
        let mut opt = super::super::arena::Dmg::to(tid);
        opt.school = School::True;
        opt.periodic = true;
        ar.damage(id, d(150), now, opt).0
    }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, _now: i64) -> Packets {
        if was_alive && !ar.a(id).alive() {
            vec![removed(id)]
        } else {
            vec![]
        }
    }

    fn respawn_override(
        &self,
        ar: &mut Arena,
        id: u32,
        now: i64,
        generation: u32,
    ) -> Option<Packets> {
        if ar.a(id).alive() || ar.a(id).generation != generation {
            return Some(vec![]);
        }
        {
            let a = ar.am(id);
            a.generation += 1;
            a.respawn_at = 0;
            a.hp = a.max_hp;
            a.info.extra.insert("hp".into(), json!(ceil_i(a.hp)));
            a.position = a.spawn;
            a.motion = None;
            a.forced_until = 0;
            a.damage_credit = None;
        }
        Some(self.on_spawn(ar, id, now))
    }
}

fn spawn_totem_like(ar: &mut Arena, def: &Value, is_energy: bool, is_electric: bool) -> u32 {
    let ident = ar.new_id(5);
    let tpl = def.get("template").and_then(|v| v.as_i64()).unwrap_or(0);
    let camp = def.get("camp").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
    let pos_a = def.get("position").and_then(|v| v.as_array());
    let spawn = (
        pos_a.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0),
        pos_a.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0),
    );
    let row = table_row("AINpcTemplate_table.xml", &[("nTemplateId", tpl)]);
    let arms_id = row.as_ref().map(|r| r.i("nArmsId")).unwrap_or(0);
    let level_id = row.as_ref().map(|r| r.i("nLevelId")).unwrap_or(0);
    let arms = table_row("AINpcArmsTemplate_table.xml", &[("nTemplateId", arms_id)]);
    let level = table_row("AINpcLevelTemplate_table.xml", &[("nLevelId", level_id)]);
    let name = row
        .as_ref()
        .map(|r| r.s("szName").to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Totem".into());
    let base_hp = level
        .as_ref()
        .map(|r| r.dec("iHp"))
        .unwrap_or_else(|| d(3000));
    let hp_coef = arms.as_ref().map(|r| r.dec("fHpCoef")).unwrap_or(Dec::ONE);
    let max_hp = if is_electric {
        Dec::ONE
    } else {
        (base_hp * hp_coef).max(Dec::ONE)
    };
    let color_buff = arms.as_ref().map(|r| r.i("iBuffId1")).unwrap_or(0);

    let mut info = Info {
        acct_id: 0,
        name,
        tank_id: 10000019,
        tank_level: 1,
        human: false,
        in_room: true,
        ..Default::default()
    };
    info.extra.insert("npc_template".into(), json!(tpl));
    info.extra.insert("totem".into(), json!(!is_electric));
    if is_energy {
        info.extra.insert("energy_tower".into(), json!(true));
    }
    if is_electric {
        info.extra.insert("electric_tower".into(), json!(true));
        info.extra.insert("untargetable".into(), json!(true));
        info.extra.insert("damage_immune".into(), json!(true));
    }
    ar.spawn_actor_kit(ident, info, camp, spawn, &TOTEM_KIT);
    let a = ar.am(ident);
    a.hp = max_hp;
    a.max_hp = max_hp;
    a.cooldowns.clear();
    if let Some(lv) = level.as_ref() {
        a.stats.insert("iHp".into(), lv.s("iHp").into());
        a.stats.insert("iArmor".into(), lv.s("iBdArmor").into());
        a.stats.insert("iEgArmor".into(), lv.s("iEgArmor").into());
    }
    for (k, v) in [
        ("iAttack", "0"),
        ("iEgAtk", "0"),
        ("iSpeed", "0"),
        ("iMp", "0"),
    ] {
        a.stats.insert(k.into(), v.into());
    }
    let st = a.st_mut::<TotemState>();
    st.color_buff = color_buff;
    st.energy_tower = is_energy;
    st.electric_tower = is_electric;
    ident
}

pub fn install_totems(ar: &mut Arena) {
    let defs = ar
        .geometry
        .data
        .get("totems")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for def in defs {
        spawn_totem_like(ar, &def, false, false);
    }
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct LightningState {
    pub energy_ready: HashMap<u32, i64>,
    pub energy_next_tick: HashMap<u32, i64>,
    pub electric_ready: HashMap<u32, i64>,
    pub electric_next_tick: HashMap<u32, i64>,
}

impl LightningState {
    pub fn install(ar: &mut Arena) -> Self {
        let mut st = Self::default();
        let energy_defs = ar
            .geometry
            .data
            .get("energy_towers")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let electric_defs = ar
            .geometry
            .data
            .get("electric_towers")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for def in &energy_defs {
            let id = spawn_totem_like(ar, def, true, false);
            st.energy_ready.insert(id, 0);
            st.energy_next_tick.insert(id, 0);
        }
        for def in &electric_defs {
            let id = spawn_totem_like(ar, def, false, true);
            st.electric_ready.insert(id, 0);
            st.electric_next_tick.insert(id, 0);
        }
        st
    }

    pub fn tick(&mut self, ar: &mut Arena, now: i64) -> Packets {
        let mut out = Vec::new();
        let mut energy_ids: Vec<u32> = self.energy_ready.keys().copied().collect();
        energy_ids.sort_unstable();
        for id in energy_ids {
            if let (Some(ready), Some(next_tick)) = (
                self.energy_ready.get_mut(&id),
                self.energy_next_tick.get_mut(&id),
            ) {
                out.extend(tick_energy_tower(ar, id, ready, next_tick, now));
            }
        }
        let mut electric_ids: Vec<u32> = self.electric_ready.keys().copied().collect();
        electric_ids.sort_unstable();
        for id in electric_ids {
            if let (Some(ready), Some(next_tick)) = (
                self.electric_ready.get_mut(&id),
                self.electric_next_tick.get_mut(&id),
            ) {
                out.extend(tick_electric_tower(ar, id, ready, next_tick, now));
            }
        }
        out
    }
}

// ── Map20 / Map36 Cows & Barns (`cow_objectives.py`) ──

#[derive(Default)]
pub(crate) struct CowState {
    pub(crate) route: Vec<P>,
    pub(crate) route_index: usize,
    barn_camp: u8,
    herders: Vec<u32>,
    cow_speed: i64,
    respawn_at: i64,
}

pub struct CowKit;
pub static COW_KIT: CowKit = CowKit;

impl Kit for CowKit {
    fn name(&self) -> &'static str {
        "cow"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(CowState::default())
    }

    fn slots(&self) -> &'static [u8] {
        &[]
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn cc_immune(&self, _ar: &Arena, _id: u32, _now: i64) -> bool {
        true
    }

    fn damage_immune(&self, _ar: &Arena, _id: u32, _now: i64) -> bool {
        true
    }

    fn commit_hp_override(
        &self,
        _ar: &mut Arena,
        _id: u32,
        _hp: Dec,
        _now: i64,
        _critical: bool,
    ) -> Option<Packets> {
        Some(vec![])
    }

    fn reject_buff(&self, _ar: &Arena, id: u32, row: &Row, source: u32, _now: i64) -> bool {
        !(source == id && row.i("nBuffId") == 50315)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        vec![npc_snapshot(ar, id, now)]
    }

    fn cast(
        &self,
        _ar: &mut Arena,
        _id: u32,
        _slot: u8,
        _start: P,
        _dest: P,
        _target: u32,
        _now: i64,
    ) -> Packets {
        vec![]
    }
}

pub fn install_cows(ar: &mut Arena) {
    let mut defs = Vec::new();
    for key in ["barns", "cows"] {
        if let Some(arr) = ar.geometry.data.get(key).and_then(|v| v.as_array()) {
            defs.extend(arr.iter().cloned());
        }
    }
    for def in defs {
        let ident = ar.new_id(5);
        let tpl = def.get("template").and_then(|v| v.as_i64()).unwrap_or(0);
        let camp = def.get("camp").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
        let barn_camp = def
            .get("barn_camp")
            .and_then(|v| v.as_u64())
            .unwrap_or(if camp == 1 { 2 } else { 1 }) as u8;
        let pos_a = def.get("position").and_then(|v| v.as_array());
        let spawn = (
            pos_a.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0),
            pos_a.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0),
        );
        let name = def
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Bò Sữa")
            .to_string();
        let raw_pts: Vec<P> = def
            .get("route")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| {
                        let a = p.as_array()?;
                        Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut route = Vec::new();
        if let Some(&first) = raw_pts.first() {
            route.push(first);
            for i in 1..raw_pts.len().saturating_sub(1) {
                let prev = raw_pts[i - 1];
                let cur = raw_pts[i];
                let next = raw_pts[i + 1];
                if (cur.0 - prev.0, cur.1 - prev.1) != (next.0 - cur.0, next.1 - cur.1) {
                    route.push(cur);
                }
            }
            if raw_pts.len() >= 2 {
                route.push(*raw_pts.last().unwrap());
            }
        }
        let mut info = Info {
            acct_id: 0,
            name,
            tank_id: 10000019,
            tank_level: 1,
            human: false,
            in_room: true,
            ..Default::default()
        };
        info.extra.insert("npc_template".into(), json!(tpl));
        info.extra.insert("cow_object".into(), json!(true));
        info.extra.insert("untargetable".into(), json!(true));
        info.extra.insert("damage_immune".into(), json!(true));
        ar.spawn_actor_kit(ident, info, camp, spawn, &COW_KIT);
        let a = ar.am(ident);
        a.hp = Dec::ONE;
        a.max_hp = Dec::ONE;
        a.cooldowns.clear();
        let st = a.st_mut::<CowState>();
        st.route = route;
        st.route_index = 1;
        st.barn_camp = barn_camp;
    }
}

pub fn tick_cows(ar: &mut Arena, now: i64) -> Packets {
    let mut packets = Vec::new();
    let cow_ids: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| a.info.flag("cow_object"))
        .map(|a| a.id)
        .collect();
    for cid in cow_ids {
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            break;
        }
        if ar.a(cid).st::<CowState>().route.is_empty() {
            continue;
        }
        if !ar.a(cid).alive() {
            let due = ar.a(cid).st::<CowState>().respawn_at;
            if now < due {
                continue;
            }
            {
                let a = ar.am(cid);
                a.hp = Dec::ONE;
                a.generation += 1;
                a.position = a.spawn;
                a.motion = None;
                let st = a.st_mut::<CowState>();
                st.respawn_at = 0;
                st.route_index = 1;
                st.cow_speed = 0;
            }
            packets.push(npc_snapshot(ar, cid, now));
            continue;
        }
        if let Some((_, dest, _, end)) = ar.a(cid).motion {
            if now >= end {
                let reached_end = {
                    let a = ar.am(cid);
                    a.position = dest;
                    a.motion = None;
                    let st = a.st_mut::<CowState>();
                    st.route_index += 1;
                    st.route_index >= st.route.len()
                };
                if reached_end {
                    let prev_herders = std::mem::take(&mut ar.am(cid).st_mut::<CowState>().herders);
                    for hid in prev_herders {
                        if ar
                            .actors
                            .get(&hid)
                            .and_then(|a| a.buff_sources.get(&50313).copied())
                            == Some(cid)
                        {
                            packets.extend(ar.remove_buff(hid, 50313, now, false));
                        }
                    }
                    packets.extend(ar.remove_buff(cid, 50315, now, false));
                    let barn_camp = {
                        let a = ar.am(cid);
                        a.hp = Dec::ZERO;
                        let st = a.st_mut::<CowState>();
                        st.cow_speed = 0;
                        st.respawn_at = now + 3000;
                        st.barn_camp
                    };
                    packets.push(removed(cid));
                    if let Some(pk_st) = ar.pk.as_mut() {
                        if (1..=2).contains(&barn_camp) {
                            pk_st.scores[barn_camp as usize] += 1;
                        }
                    }
                    packets.extend(pk::score_packets(ar));
                    if ar
                        .pk
                        .as_ref()
                        .map_or(false, |p| p.scores[1] >= 25 || p.scores[2] >= 25)
                    {
                        packets.extend(pk::finish(ar, now));
                    }
                    continue;
                }
            }
        }
        let pos = ar.a(cid).position_at(now);
        let ccamp = ar.a(cid).camp;
        let mut herders: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                a.alive()
                    && !a.info.npc()
                    && !ar.is_untargetable(a.id)
                    && !ar.buff_types(a.id, now).contains(&26)
                    && a.camp != ccamp
                    && dist(pos, a.position_at(now)) <= 240.0
            })
            .map(|a| a.id)
            .collect();
        herders.sort_unstable();
        let prev_herders = ar.a(cid).st::<CowState>().herders.clone();
        for &old_h in &prev_herders {
            if !herders.contains(&old_h) {
                if ar
                    .actors
                    .get(&old_h)
                    .and_then(|a| a.buff_sources.get(&50313).copied())
                    == Some(cid)
                {
                    packets.extend(ar.remove_buff(old_h, 50313, now, false));
                }
            }
        }
        for &h in &herders {
            if !ar.has_buff(h, 50313, now) {
                packets.extend(ar.buff(cid, 50313, now, Some(h), Some(-1), None, false));
            }
        }
        ar.am(cid).st_mut::<CowState>().herders = herders.clone();
        let speed = if herders.is_empty() {
            0
        } else {
            100 + 12 * (herders.len() as i64 - 1)
        };
        if speed == 0 {
            if ar.a(cid).motion.is_some() {
                let p = ar.a(cid).position_at(now);
                let a = ar.am(cid);
                a.position = p;
                a.motion = None;
                packets.push(stop_move(ar.scene_id, cid, p));
            }
            ar.am(cid).st_mut::<CowState>().cow_speed = 0;
            packets.extend(ar.remove_buff(cid, 50315, now, false));
            continue;
        }
        let cur_speed = ar.a(cid).st::<CowState>().cow_speed;
        if ar.a(cid).motion.is_some() && speed == cur_speed {
            continue;
        }
        if ar.a(cid).motion.is_some() {
            let p = ar.a(cid).position_at(now);
            let a = ar.am(cid);
            a.position = p;
            a.motion = None;
            packets.push(stop_move(ar.scene_id, cid, p));
            ar.am(cid).st_mut::<CowState>().cow_speed = 0;
            packets.extend(ar.remove_buff(cid, 50315, now, false));
        }
        let start = ar.a(cid).position_at(now);
        let dest = {
            let st = ar.a(cid).st::<CowState>();
            st.route[st.route_index.min(st.route.len() - 1)]
        };
        let dur = pyround(dist(start, dest) * 1000.0 / speed as f64).max(1);
        {
            let a = ar.am(cid);
            a.motion = Some((start, dest, now, now + dur));
            a.motion_kind = 3;
            a.st_mut::<CowState>().cow_speed = speed;
        }
        if !ar.has_buff(cid, 50315, now) {
            packets.extend(ar.buff(cid, 50315, now, None, Some(-1), None, false));
        }
        packets.push(
            Scene {
                moves: vec![move_event(dest, speed, 3, cid)],
                ..Default::default()
            }
            .packet(),
        );
    }
    packets
}

// ── Map1 Maya State (`maya_map.py`) ──

#[derive(serde::Serialize, serde::Deserialize)]
pub struct MayaState {
    pub quest: MayaQuest,
    pub announced: bool,
    pub opened_nests: HashSet<i64>,
}

pub struct MineSpiderKit;
pub static MINE_SPIDER_KIT: MineSpiderKit = MineSpiderKit;

impl Kit for MineSpiderKit {
    fn name(&self) -> &'static str {
        "map_spider"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(())
    }

    fn slots(&self) -> &'static [u8] {
        &[0]
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn respawn_override(
        &self,
        _ar: &mut Arena,
        _id: u32,
        _now: i64,
        _generation: u32,
    ) -> Option<Packets> {
        Some(vec![])
    }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, _now: i64) -> Packets {
        if was_alive && !ar.a(id).alive() {
            vec![removed(id)]
        } else {
            vec![]
        }
    }

    fn cast(
        &self,
        ar: &mut Arena,
        id: u32,
        slot: u8,
        start: P,
        _dest: P,
        target: u32,
        now: i64,
    ) -> Packets {
        if slot != 0 || !ar.a(id).alive() || ar.blocked(id, "attack", now) {
            return vec![];
        }
        let Some(tpos) = ar.actors.get(&target).and_then(|t| {
            if t.info.npc() || !t.alive() || ar.is_untargetable(target) {
                return None;
            }
            Some(t.position_at(now))
        }) else {
            return vec![];
        };
        if dist(start, tpos) > 100.0 {
            return vec![];
        }
        let types = ar.buff_types(target, now);
        if types.contains(&26) && !types.contains(&32) {
            return vec![];
        }
        let water = ar.water_rects(now);
        if ar
            .geometry
            .wall_contact(start, tpos, 0.0, &[], false)
            .is_some()
            || rect_contact(start, tpos, &water, 0.0).is_some()
        {
            return vec![];
        }
        let targets: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                !a.info.npc()
                    && a.alive()
                    && ar.is_area_targetable(a.id)
                    && dist(start, a.position_at(now)) <= 144.0
                    && ar
                        .geometry
                        .wall_contact(start, a.position_at(now), 0.0, &[], false)
                        .is_none()
                    && rect_contact(start, a.position_at(now), &water, 0.0).is_none()
            })
            .map(|a| a.id)
            .collect();
        {
            let a = ar.am(id);
            a.position = start;
            a.motion = None;
        }
        let mut packets = vec![stop_move(ar.scene_id, id, start)];
        for tid in targets {
            let mut opt = super::super::arena::Dmg::to(tid);
            opt.school = School::Physical;
            packets.extend(ar.damage(id, d(500), now, opt).0);
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                return packets;
            }
        }
        packets.extend(ar.commit_hp(id, Dec::ZERO, now, false));
        packets
    }
}

/// Exact port of `maya_map.py::open_nest(arena, point, now)`.
pub fn open_nest(ar: &mut Arena, point: i64, now: i64) -> Packets {
    if let Some(m) = ar.modes.maya.as_mut() {
        m.opened_nests.insert(point);
    }
    let mut packets = Vec::new();
    let mut occupied: Vec<P> = ar
        .actors
        .values()
        .filter(|a| a.alive() && !a.info.flag("map_object"))
        .map(|a| a.position_at(now))
        .collect();
    let water = ar.water_rects(now);
    let spider_ids: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| {
            a.info.flag("map_spider") && a.info.int("point") == point && !a.info.flag("activated")
        })
        .map(|a| a.id)
        .collect();
    for sid in spider_ids {
        let pos_a = ar
            .a(sid)
            .info
            .extra
            .get("position")
            .and_then(|v| v.as_array());
        let x = pos_a.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0);
        let y = pos_a.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0);
        let mut best: Option<(f64, P)> = None;
        for dx in -6..=6 {
            for dy in -6..=6 {
                let p = (x + 24.0 * dx as f64, y + 24.0 * dy as f64);
                if ar.geometry.can_walk_to(p)
                    && ar.geometry.wall_contact(p, p, 35.999, &[], false).is_none()
                    && rect_contact(p, p, &water, 36.0).is_none()
                    && occupied.iter().all(|&q| dist(p, q) >= 72.0)
                {
                    let d_o = dist((x, y), p);
                    if best.map_or(true, |(bd, bp)| d_o < bd || (d_o == bd && p < bp)) {
                        best = Some((d_o, p));
                    }
                }
            }
        }
        let Some((_, pos)) = best else { continue };
        {
            let a = ar.am(sid);
            a.info.extra.insert("activated".into(), json!(true));
            a.hp = a.max_hp;
            a.info.extra.insert("hp".into(), json!(ceil_i(a.hp)));
            a.position = pos;
            a.spawn = pos;
        }
        occupied.push(pos);
        packets.push(npc_snapshot(ar, sid, now));
    }
    packets
}

impl MayaState {
    pub fn install(ar: &mut Arena) -> Self {
        let nests: Vec<Value> = ar
            .geometry
            .data
            .get("spider_nests")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        for nest in nests {
            let pos_a = nest.get("position").and_then(|v| v.as_array());
            let spawn = (
                pos_a.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0),
                pos_a.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0),
            );
            let tpl = nest.get("template").and_then(|v| v.as_i64()).unwrap_or(0);
            let point = nest.get("point").and_then(|v| v.as_i64()).unwrap_or(0);
            for index in 0..2 {
                let ident = ar.new_id(5);
                let mut info = Info {
                    acct_id: 0,
                    name: "Nhện mìn".into(),
                    tank_id: 10000019,
                    tank_level: 1,
                    human: false,
                    in_room: true,
                    ..Default::default()
                };
                info.extra.insert("npc_template".into(), json!(tpl));
                info.extra.insert("map_spider".into(), json!(true));
                info.extra.insert("point".into(), json!(point));
                // maya_map.install passes dict(nest, nest_index=index) to MineSpider.
                // decide_robo follows these edges until it sees a tank.
                for key in ["logic", "paths"] {
                    if let Some(value) = nest.get(key) {
                        info.extra.insert(key.into(), value.clone());
                    }
                }
                info.extra.insert("nest_index".into(), json!(index));
                info.extra
                    .insert("position".into(), json!([spawn.0, spawn.1]));
                ar.spawn_actor_kit(ident, info, 0, spawn, &MINE_SPIDER_KIT);
                let a = ar.am(ident);
                a.hp = Dec::ZERO;
                a.max_hp = super::super::num::dl("138.4");
                a.last_speed = 140;
                for (k, v) in [
                    ("iHp", "138.4"),
                    ("iAttack", "306"),
                    ("iEgAtk", "306"),
                    ("iArmor", "226"),
                    ("iEgArmor", "113"),
                    ("iSpeed", "140"),
                    ("nFireRange", "100"),
                    ("iFireInterv", "1000"),
                ] {
                    a.stats.insert(k.into(), v.into());
                }
            }
        }
        Self {
            quest: MayaQuest::install(ar),
            announced: false,
            opened_nests: HashSet::new(),
        }
    }

    pub fn tick(
        &mut self,
        ar: &mut Arena,
        drops: &mut Vec<super::super::map_objects::MapDrop>,
        air_drop_due_at: &mut i64,
        now: i64,
    ) -> Packets {
        let intro_until = ar.pk.as_ref().map(|p| p.intro_until).unwrap_or(0);
        if ar.pk.as_ref().map_or(true, |p| p.finished) || now < intro_until {
            return vec![];
        }
        let mut out = Vec::new();
        for id in ar.ids() {
            out.extend(ar.apply_map_bonuses(id, now));
        }
        let nests: Vec<i64> = self.opened_nests.iter().copied().collect();
        for pt in nests {
            if ar.actors.values().any(|a| {
                a.info.flag("map_spider") && a.info.int("point") == pt && !a.info.flag("activated")
            }) {
                out.extend(open_nest(ar, pt, now));
            }
        }
        if !self.announced {
            self.announced = true;
            let side = if self.quest.hunter == 1 {
                "xanh"
            } else {
                "đỏ"
            };
            out.push(super::quicksand::notice(&format!(
                "Thử thách 90s: phe {} hạ 2 Tù Trưởng địch; phe kia bảo vệ. Bên hoàn thành +3 điểm.",
                side
            )));
        }
        if !self.quest.finished && now >= self.quest.quest_due_at {
            let def_camp = 3 - self.quest.hunter;
            if self.quest.award(ar, def_camp) {
                let side = if def_camp == 1 { "xanh" } else { "đỏ" };
                out.push(super::quicksand::notice(&format!(
                    "Phe {} hoàn thành thử thách Tù Trưởng: +3 điểm!",
                    side
                )));
                out.extend(pk::score_packets(ar));
                if ar
                    .pk
                    .as_ref()
                    .map_or(false, |p| p.scores[1] >= 25 || p.scores[2] >= 25)
                {
                    out.extend(pk::finish(ar, now));
                    return out;
                }
            }
        }
        out.extend(super::super::map_objects::air_drop_tick(
            ar,
            drops,
            air_drop_due_at,
            now,
        ));
        out
    }
}

/// Exact port of `maya_map.py::in_bush(arena, position)`.
pub fn in_bush(ar: &Arena, pos: P) -> i64 {
    let cols = (ar.geometry.width as i64) / 24;
    let cell = (pos.1 as i64 / 24) * cols + (pos.0 as i64 / 24);
    ar.geometry
        .data
        .get("bushes")
        .and_then(|b| b.get(&cell.to_string()))
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
}

/// Exact port of `maya_map.py::visible_from(arena, observer, target, now)`.
pub fn visible_from(ar: &Arena, obs_pos: P, tgt_pos: P) -> bool {
    let bush = in_bush(ar, tgt_pos);
    bush == 0 || in_bush(ar, obs_pos) == bush
}

/// Exact port of `maya_map.py::goal(arena, actor, observations, now)`.
pub fn maya_goal(
    ar: &Arena,
    id: u32,
    observations: &[super::super::bot::Obs],
    now: i64,
) -> Option<(String, P)> {
    let maya = ar.modes.maya.as_ref()?;
    if maya.quest.finished || id % 3 != 0 {
        return None;
    }
    let camp = ar.a(id).camp;
    let hunting = camp == maya.quest.hunter;
    let want_camp = if hunting { 3 - camp } else { camp };
    let chief = ar
        .actors
        .values()
        .find(|a| a.info.flag("chieftain") && a.camp == want_camp)?;
    let pos = if hunting {
        observations
            .iter()
            .find(|s| s.id == chief.id)
            .map(|s| s.pos)
            .unwrap_or(chief.spawn)
    } else if chief.alive() {
        chief.position_at(now)
    } else {
        chief.spawn
    };
    Some(("maya_quest".into(), pos))
}

/// Exact port of `cow_objectives.py::goal(arena, actor, seen, now)`.
pub fn cow_goal(
    ar: &Arena,
    id: u32,
    seen: &[super::super::bot::Obs],
    now: i64,
) -> Option<(String, P)> {
    let camp = ar.a(id).camp;
    let cows: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| a.info.flag("cow_object") && !a.st::<CowState>().route.is_empty())
        .map(|a| a.id)
        .collect();
    let offensive_id = *cows.iter().find(|&&cid| ar.a(cid).camp != camp)?;
    let defensive_id = *cows.iter().find(|&&cid| ar.a(cid).camp == camp)?;
    let offensive = ar.a(offensive_id);
    let target_base = if offensive.alive() {
        offensive.position_at(now)
    } else {
        offensive.spawn
    };
    let mut volunteers: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| {
            // cow_objectives.eligible applies the same visibility rules as advance().
            if a.camp != camp
                || !a.alive()
                || a.info.npc()
                || ar.is_untargetable(a.id)
                || ar.buff_types(a.id, now).contains(&26)
            {
                return false;
            }
            let r = (a.hp / a.max_hp.max(super::super::num::Dec::ONE))
                .to_string()
                .parse::<f64>()
                .unwrap_or(0.0);
            r >= 0.4 && (!a.info.human || dist(a.position_at(now), target_base) <= 240.0)
        })
        .map(|a| a.id)
        .collect();
    volunteers.sort_by(|&a, &b| {
        let key = |aid: u32| -> (f64, u32) {
            let bonus = if ar.has_buff(aid, 50313, now) {
                180.0
            } else {
                0.0
            };
            (dist(ar.a(aid).position_at(now), target_base) - bonus, aid)
        };
        let ka = key(a);
        let kb = key(b);
        ka.0.partial_cmp(&kb.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| ka.1.cmp(&kb.1))
    });
    let escorts: Vec<u32> = volunteers.into_iter().take(2).collect();
    if let Some(idx) = escorts.iter().position(|&x| x == id) {
        let mut target = target_base;
        if offensive.alive() {
            let cst = offensive.st::<CowState>();
            let dest = cst.route[cst.route_index.min(cst.route.len() - 1)];
            let d_val = dist(target, dest).max(1.0);
            let ahead = super::super::geometry::point_at(target, dest, (96.0 / d_val).min(1.0));
            let (dx, dy) = (dest.0 - target.0, dest.1 - target.1);
            let side = if idx == 0 { -1.0 } else { 1.0 };
            target = (
                ahead.0 - dy / d_val * 72.0 * side,
                ahead.1 + dx / d_val * 72.0 * side,
            );
        }
        return Some(("escort".into(), ar.geometry.clamp_tank_position(target)));
    }
    let defensive = ar.a(defensive_id);
    let defend = defensive.position_at(now);
    if defensive.alive()
        && (defensive.motion.is_some() || seen.iter().any(|s| dist(s.pos, defend) < 480.0))
    {
        return Some(("defend".into(), ar.geometry.clamp_tank_position(defend)));
    }
    None
}

/// Exact port of `lightning_map.py::goal(arena, actor, now)`.
pub fn lightning_goal(ar: &Arena, id: u32, now: i64) -> Option<(String, P)> {
    let camp = ar.a(id).camp;
    let own = ar
        .actors
        .values()
        .find(|a| a.info.flag("energy_tower") && a.camp == camp)?;
    let ready_at = ar
        .modes
        .lightning
        .as_ref()
        .and_then(|l| l.energy_ready.get(&own.id).copied())
        .unwrap_or(0);
    if own.alive() && now >= ready_at && !ar.has_buff(id, 10001321, now) {
        return Some(("totem".into(), own.spawn));
    }
    let enemy = ar
        .actors
        .values()
        .find(|a| a.info.flag("energy_tower") && a.camp != camp)?;
    if enemy.alive() {
        Some(("totem".into(), enemy.spawn))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_snapshot_wire_format() {
        let mut ps = PortalState::default();
        ps.portals.insert(
            1,
            Portal {
                index: 1,
                position: (100.0, 200.0),
                radius: 48.0,
                state: 1,
                cooldown_ms: 10_000,
                destinations: vec![2],
                ready_at: 0,
            },
        );
        let pkt = ps.snapshot();
        assert_eq!(pkt.mid, 1589);
        assert_eq!(pkt.body.len(), 2 + 4 + 4);
    }

    #[test]
    fn pvp_map_npcs_emit_s1556_snapshots() {
        if !super::super::super::data::init_for_tests() {
            return;
        }
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        let conn =
            rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        for map_id in [1i64, 17, 18, 19, 20, 21, 50, 70, 170] {
            let bm =
                super::super::super::geometry::BattleMap::load(&conn, map_id).expect("load map");
            let mut ar = Arena::new(1, bm, 1);
            ar.multiplayer = true;
            let mut info = Info::default();
            info.acct_id = 1001;
            info.tank_id = 10000001;
            info.tank_level = 1;
            info.human = true;
            info.in_room = true;
            let sp = ar.geometry.spawn(1, 0, false);
            ar.spawn_actor(1, info, 1, sp);
            install_robos(&mut ar);
            if map_id == 17 {
                super::super::fastfood::install(&mut ar);
            }
            ar.start_pk(0, false);
            if map_id == 18 {
                install_totems(&mut ar);
            }
            if map_id == 70 {
                super::super::escort::install(&mut ar);
            }
            if matches!(map_id, 20 | 36) {
                install_cows(&mut ar);
            }
            super::super::super::map_objects::install(&mut ar);
            if map_id == 21 {
                let _ = LightningState::install(&mut ar);
            }
            if map_id == 170 {
                super::super::quicksand::install(&mut ar);
            }
            let entry = super::super::super::entry::entry_packets(&ar, 1, 0, 0);
            let resume = super::super::super::entry::resume_packets(&ar, 1, 0);
            let s1556_static = entry.iter().filter(|p| p.mid == 1556).count();
            let s1556_npc = resume.iter().filter(|p| p.mid == 1556).count();
            assert!(
                s1556_static > 0,
                "map {} must emit static/map_object S1556 snapshots",
                map_id
            );
            if matches!(map_id, 1 | 17 | 18 | 19 | 20 | 21 | 70) {
                assert!(
                    s1556_npc > 0,
                    "map {} must emit dynamic PvP NPC S1556 snapshots (actors={}, mascots={:?})",
                    map_id,
                    ar.actors.len(),
                    ar.actors
                        .values()
                        .filter(|a| !a.info.flag("map_object"))
                        .map(|a| (
                            a.id,
                            a.info.name.clone(),
                            a.info.npc(),
                            a.alive(),
                            a.info.extra.clone()
                        ))
                        .collect::<Vec<_>>()
                );
            }
        }
    }
}
