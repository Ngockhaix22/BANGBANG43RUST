//! Port of `server/zoro_actions.py`.
//! kit: 10000077,10000118,10000119 Zoro

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, in_strip, piercing_step, prepare_displacement};
use super::super::num::{dl, ds, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 351100), (1, 351201), (2, 351301), (10, 351401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    start: P,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Clone)]
struct OniMark {
    generation: u32,
    target_generation: u32,
    end: i64,
    version: i64,
}

#[derive(Clone)]
struct ReflectReq {
    generation: u32,
    power: Dec,
    end: i64,
}

struct LvStack {
    count: i64,
    end: i64,
    target_generation: u32,
}

#[derive(Clone)]
struct LvSpaceCast {
    start: P,
    pos: P,
    power: Dec,
    generation: u32,
    end_at: i64,
    rooted: HashSet<u32>,
}

struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    space_max: i64,
    space_count: i64,
    space_next_charge: i64,
    scatter_count: i32,
    marks: HashMap<u32, OniMark>,
    reflections: Vec<ReflectReq>,
    shared_hits: HashMap<u64, HashSet<(u32, u32)>>,
    lv_r_until: i64,
    lv_stacks: HashMap<u32, LvStack>,
    lv_touched: HashMap<u32, (i64, u32)>,
    lv_spaces: HashMap<u64, LvSpaceCast>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            ready: None,
            space_max: 3,
            space_count: 3,
            space_next_charge: 0,
            scatter_count: 0,
            marks: HashMap::new(),
            reflections: Vec::new(),
            shared_hits: HashMap::new(),
            lv_r_until: 0,
            lv_stacks: HashMap::new(),
            lv_touched: HashMap::new(),
            lv_spaces: HashMap::new(),
        }
    }
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}

fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

fn next_serial(ar: &mut Arena, id: u32) -> u64 {
    let s = stm(ar, id);
    s.serial += 1;
    s.serial
}

pub struct Zoro;

impl Zoro {
    fn mark(ar: &mut Arena, id: u32, target: u32, now: i64, generation: u32) -> Packets {
        let mut packets = Vec::new();
        for template in [351111, 351112, 351113] {
            packets.extend(ar.b(id, template, now, Some(target)));
        }
        if ar.has_buff(target, 351112, now)
            && ar.a(target).buff_sources.get(&351112).copied() == Some(id)
        {
            let tgen = ar.a(target).generation;
            let ver = ar.a(target).buff_versions.get(&351112).copied().unwrap_or(0);
            stm(ar, id).marks.insert(
                target,
                OniMark {
                    generation,
                    target_generation: tgen,
                    end: now + 3000,
                    version: ver,
                },
            );
        }
        packets
    }

    fn lv_add_mark(ar: &mut Arena, id: u32, target: u32, now: i64, power: Dec, stacks_add: i64) -> Packets {
        if ar.a(id).info.tank_id != 10000118
            || !ar.has(target)
            || !ar.a(target).alive()
            || ar.a(target).camp == ar.a(id).camp
        {
            return vec![];
        }
        let tgen = ar.a(target).generation;
        stm(ar, id).lv_touched.insert(target, (now + 6000, tgen));
        let count = match st(ar, id).lv_stacks.get(&target) {
            Some(e) if e.end > now && e.target_generation == tgen => e.count + stacks_add,
            _ => stacks_add,
        };
        if count < 5 {
            stm(ar, id).lv_stacks.insert(
                target,
                LvStack {
                    count,
                    end: now + 5000,
                    target_generation: tgen,
                },
            );
            return ar.buff(id, 351112, now, Some(target), Some(5000), Some(count), true);
        }
        stm(ar, id).lv_stacks.remove(&target);
        let tpos = ar.a(target).position_at(now);
        let mut packets = ar.remove_buff(target, 351112, now, false);
        let (dp, _) = ar.damage(
            id,
            power * dl("2.20"),
            now,
            Dmg {
                target: Some(target),
                school: School::Physical,
                ..Default::default()
            },
        );
        packets.extend(dp);
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, 351121, tpos, tpos, target, 0)],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn basic_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if ar.a(id).info.tank_id == 10000118 {
            let mult = if now < st(ar, id).lv_r_until { dl("1.20") } else { Dec::ONE };
            let power = ar.combat_stat(id, "iAttack", now) * mult;
            let mut packets = Self::lv_add_mark(ar, id, target, now, power, 1);
            let (dp, _) = ar.damage(
                id,
                f.raw,
                now,
                Dmg {
                    target: Some(target),
                    basic: true,
                    ..Default::default()
                },
            );
            packets.extend(dp);
            return packets;
        }
        let mark = st(ar, id).marks.get(&target).cloned();
        let marked = mark.as_ref().map_or(false, |m| {
            m.end > now
                && m.target_generation == ar.a(target).generation
                && ar.has_buff(target, 351112, now)
                && ar.a(target).buff_sources.get(&351112).copied() == Some(id)
        });
        let (mut packets, _) = ar.damage(
            id,
            f.raw,
            now,
            Dmg {
                target: Some(target),
                basic: true,
                ..Default::default()
            },
        );
        if marked
            && ar.a(id).alive()
            && ar.a(id).generation == f.source_generation
            && mark.as_ref().map_or(false, |m| m.generation == f.source_generation)
        {
            let mgen = mark.unwrap().generation;
            packets.extend(Self::mark(ar, id, target, now, mgen));
            packets.extend(ar.restore_hp(
                id,
                f.attacker_ap.unwrap_or(Dec::ZERO) * dl(".25"),
                now,
            ));
            for slot in [1u8, 10u8] {
                let cur = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
                ar.am(id).cooldowns.insert(slot, now.max(cur - 500));
                packets.push(Zoro.cooldown(ar, id, slot, false));
            }
            if st(ar, id).space_next_charge != 0 {
                let s = stm(ar, id);
                s.space_next_charge = now.max(s.space_next_charge - 500);
                packets.push(Zoro.cooldown(ar, id, 2, false));
            }
        }
        packets
    }

    fn skill_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let missing = ar.a(target).max_hp - ar.a(target).hp;
        if ar.a(id).info.tank_id == 10000118 {
            let mult = if now < st(ar, id).lv_r_until { dl("1.20") } else { Dec::ONE };
            let power = ar.combat_stat(id, "iAttack", now) * mult;
            let mut packets = Self::lv_add_mark(ar, id, target, now, power, 1);
            let (dp, _) = ar.damage(
                id,
                f.raw,
                now,
                Dmg {
                    target: Some(target),
                    reflected: f.reflected,
                    ..Default::default()
                },
            );
            packets.extend(dp);
            if f.template == 351301 {
                let (tp, _) = ar.damage(
                    id,
                    missing * dl(".05"),
                    now,
                    Dmg {
                        target: Some(target),
                        school: School::True,
                        ..Default::default()
                    },
                );
                packets.extend(tp);
                packets.extend(ar.b(id, 351303, now, Some(target)));
            }
            return packets;
        }
        let mut packets = Self::mark(ar, id, target, now, f.source_generation);
        let (dp, _) = ar.damage(
            id,
            f.raw,
            now,
            Dmg {
                target: Some(target),
                reflected: f.reflected,
                ..Default::default()
            },
        );
        packets.extend(dp);
        if f.template == 351301 {
            let (tp, _) = ar.damage(
                id,
                missing * dl(".05"),
                now,
                Dmg {
                    target: Some(target),
                    school: School::True,
                    ..Default::default()
                },
            );
            packets.extend(tp);
            packets.extend(ar.b(id, 351303, now, Some(target)));
        }
        packets
    }

    fn reflect_reply(ar: &mut Arena, id: u32, dest: P, now: i64) -> Packets {
        if st(ar, id).reflections.is_empty() {
            return vec![];
        }
        let req = stm(ar, id).reflections.remove(0);
        let start = ar.a(id).position_at(now);
        if !ar.a(id).alive()
            || ar.a(id).generation != req.generation
            || req.end < now
            || start == dest
        {
            return vec![];
        }
        let dmg_mult = if ar.a(id).info.tank_id == 10000118 && now < st(ar, id).lv_r_until {
            dl("1.20")
        } else {
            Dec::ONE
        };
        ar.shoot(
            id,
            351411,
            start,
            dest,
            now,
            req.power * dl("1.5") * dmg_mult,
            Shot {
                school: School::Physical,
                reflected: true,
                through_walls: true,
                ..Default::default()
            },
        )
    }
}

impl Kit for Zoro {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.space_next_charge]
    }

    fn name(&self) -> &'static str {
        "ZoroActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(2)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let use_charge = slot == 2 && ar.a(id).info.tank_id != 10000118;
        let body = props(
            slot_id(slot),
            slot,
            if use_charge { s.space_count as i8 } else { -1 },
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64,
            if use_charge {
                s.space_next_charge.max(0) as u64
            } else {
                0
            },
        );
        Packet::new(1572, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).reflections.clear();
        ar.b(id, 351101, now, None)
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        if ar.a(id).info.tank_id == 10000118 {
            let touch = stm(ar, id).lv_touched.remove(&target);
            stm(ar, id).lv_stacks.remove(&target);
            let tgen = ar.a(target).generation;
            let assisted = touch.map_or(false, |(end, g)| end > now && g == tgen);
            let marked = ar.has_buff(target, 351112, now)
                && ar.a(target).buff_sources.get(&351112).copied() == Some(id);
            if ar.a(id).alive() && ar.a(target).camp != ar.a(id).camp && (assisted || marked) {
                ar.am(id).cooldowns.insert(1, now);
                return vec![self.cooldown(ar, id, 1, false)];
            }
            return vec![];
        }
        let Some(mark) = stm(ar, id).marks.remove(&target) else {
            return vec![];
        };
        if !(mark.end > now
            && mark.generation == ar.a(id).generation
            && ar.a(id).alive()
            && mark.target_generation == ar.a(target).generation
            && ar.a(target).buff_versions.get(&351112).copied() == Some(mark.version)
            && ar.a(target).buff_sources.get(&351112).copied() == Some(id))
        {
            return vec![];
        }
        ar.am(id).cooldowns.insert(1, now);
        let pos = ar.a(id).position_at(now);
        vec![
            self.cooldown(ar, id, 1, false),
            Scene {
                skills: vec![ar.skill_ev(id, 351121, pos, pos, 0, 0)],
                ..Default::default()
            }
            .packet(),
        ]
    }

    fn reflect_projectile(&self, ar: &mut Arena, id: u32, f: &Flight, now: i64) {
        if ar.a(id).info.tank_id == 10000118 || f.reflected {
            return;
        }
        let gen = ar.a(id).generation;
        let power = ar.combat_stat(id, "iAttack", now).to_string();
        ar.qc(
            id,
            now,
            "zoro_reflect",
            json!([gen, power, now + 2000]),
        );
    }

    fn on_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        source: u32,
        hit: &super::super::num::HitResult,
        now: i64,
        _school: School,
        reflected: bool,
        _attacker_ap: Dec,
    ) -> Packets {
        if ar.a(id).info.tank_id == 10000118
            && !reflected
            && ar.a(id).alive()
            && now < st(ar, id).lv_r_until
            && source != id
            && ar.has(source)
            && ar.a(source).alive()
            && ar.a(source).camp != ar.a(id).camp
            && hit.potential > Dec::ZERO
        {
            let sgen = ar.a(source).generation;
            stm(ar, id).lv_touched.insert(source, (now + 6000, sgen));
            let mut packets = ar.buff(id, 351202, now, Some(source), Some(1500), None, false);
            let (dp, _) = ar.damage(
                id,
                hit.potential * dl("0.30"),
                now,
                Dmg {
                    target: Some(source),
                    school: School::True,
                    reflected: true,
                    ..Default::default()
                },
            );
            packets.extend(dp);
            return packets;
        }
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 351100 {
            if let Some(shared_id) = f.context.get("shared").and_then(|v| v.as_u64()) {
                // Piercing-step non-piercing basic with shared_hits across 3-shot scatter
                let span = (f.finish - f.begin).max(1) as f64;
                let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
                let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
                let wall = if f.through_walls {
                    None
                } else {
                    ar.geometry.wall_contact(start, end, 0.0, &[], true)
                };
                let mut contacts: Vec<(f64, u32)> = Vec::new();
                for tid in ar.enemies(id, false) {
                    let key = (tid, ar.a(tid).generation);
                    let seen = f.hits.contains(&key)
                        || st(ar, id)
                            .shared_hits
                            .get(&shared_id)
                            .map_or(false, |h| h.contains(&key));
                    if seen {
                        continue;
                    }
                    if let Some(hit) =
                        ar.actor_contact(start, end, tid, f.previous, now, TANK_CONTACT_RADIUS)
                    {
                        if wall.map_or(true, |w| hit < w) {
                            contacts.push((hit, tid));
                        }
                    }
                }
                contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                let mut packets = Vec::new();
                for (_, tid) in contacts {
                    let key = (tid, ar.a(tid).generation);
                    if st(ar, id)
                        .shared_hits
                        .get(&shared_id)
                        .map_or(false, |h| h.contains(&key))
                    {
                        continue;
                    }
                    if ar.projectile_blocked(id, tid, now) {
                        packets.push(expired(f.id));
                        return Some(packets);
                    }
                    f.hits.insert(key);
                    stm(ar, id)
                        .shared_hits
                        .entry(shared_id)
                        .or_default()
                        .insert(key);
                    packets.extend(Self::basic_hit(ar, id, &f, tid, now));
                    packets.push(blown(f.id));
                    return Some(packets);
                }
                if wall.is_some() || now >= f.finish {
                    packets.push(if wall.is_some() {
                        blown(f.id)
                    } else {
                        expired(f.id)
                    });
                    return Some(packets);
                }
                f.previous = now;
                ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
                return Some(packets);
            }
            return Some(piercing_step(
                ar,
                id,
                f,
                now,
                &Self::basic_hit,
                false,
                TANK_CONTACT_RADIUS,
            ));
        }
        Some(piercing_step(
            ar,
            id,
            f,
            now,
            &Self::skill_hit,
            true,
            TANK_CONTACT_RADIUS,
        ))
    }

    fn speed_override(&self, ar: &Arena, id: u32, now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() {
            return Some(0);
        }
        if ar.a(id).info.tank_id == 10000118 && now < st(ar, id).lv_r_until {
            let base = ar.speed_base(id, now);
            return Some(pyround(base as f64 * 1.2));
        }
        None
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(351201).done()));
        }
        stm(ar, id).lv_r_until = 0;
        for template in [351401, 351402] {
            packets.extend(ar.remove_buff(id, template, now, false));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).lv_r_until != 0 && now >= st(ar, id).lv_r_until {
            stm(ar, id).lv_r_until = 0;
            packets.extend(ar.sync_speed(id, now));
        }
        let charge_cd = if ar.a(id).info.tank_id == 10000118 { 3000 } else { 10000 };
        while st(ar, id).space_next_charge != 0 && st(ar, id).space_next_charge <= now {
            let add = ar.skill_cooldown(id, charge_cd, None);
            let s = stm(ar, id);
            s.space_count = (s.space_count + 1).min(s.space_max);
            s.space_next_charge = if s.space_count < s.space_max {
                s.space_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 2, false));
        }
        if (st(ar, id).ready.is_some() && ar.skill_sealed(id, 1, now))
            || (ar.has_buff(id, 351401, now) && ar.skill_sealed(id, 10, now))
        {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        stm(ar, id).marks.retain(|_, v| v.end > now);
        stm(ar, id).lv_stacks.retain(|_, v| v.end > now);
        stm(ar, id).lv_touched.retain(|_, v| v.0 > now);
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "zoro_reflect" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let power = ds(data[1].as_str().unwrap_or("0"));
                let end = data[2].as_i64().unwrap_or(0);
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                stm(ar, id).reflections.push(ReflectReq {
                    generation: gen,
                    power,
                    end,
                });
                if ar.a(id).human() {
                    return vec![Packet::new(1590, vec![]).private(id)];
                }
                let dest = ar
                    .bots
                    .brains
                    .get(&id)
                    .and_then(|b| b.aim)
                    .unwrap_or_else(|| ar.a(id).position_at(now));
                Self::reflect_reply(ar, id, dest, now)
            }
            "lv_space_root_tick" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).lv_spaces.get(&serial).cloned() else {
                    return vec![];
                };
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation || now >= cast.end_at {
                    return vec![];
                }
                let mut packets = Vec::new();
                let rem = (cast.end_at - now).max(150);
                let mut newly_rooted = Vec::new();
                for target in ar.enemies(id, true) {
                    if !cast.rooted.contains(&target)
                        && dist(ar.a(target).position_at(now), cast.pos) <= 105.0
                    {
                        newly_rooted.push(target);
                        packets.extend(ar.buff(id, 319404, now, Some(target), Some(rem), None, false));
                    }
                }
                if let Some(c) = stm(ar, id).lv_spaces.get_mut(&serial) {
                    for t in newly_rooted {
                        c.rooted.insert(t);
                    }
                }
                if now + 150 < cast.end_at {
                    ar.qc(id, now + 150, "lv_space_root_tick", json!(serial));
                }
                packets
            }
            "lv_space_slam" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = stm(ar, id).lv_spaces.remove(&serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                let pos = cast.pos;
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 351301, cast.start, pos, 0, 0)],
                    ..Default::default()
                }
                .packet()];
                let enemies_list = ar.enemies(id, true);
                let drain_count = enemies_list
                    .iter()
                    .filter(|&&t| dist(ar.a(t).position_at(now), pos) <= 260.0)
                    .count() as i64;
                let drain_mult = Dec::ONE + dl("0.25") * Dec::from((drain_count - 1).max(0));
                for target in enemies_list {
                    if dist(ar.a(target).position_at(now), pos) <= 185.0 {
                        let missing = ar.a(target).max_hp - ar.a(target).hp;
                        packets.extend(Self::lv_add_mark(ar, id, target, now, cast.power, 3));
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl("3.50") * drain_mult,
                            now,
                            Dmg {
                                target: Some(target),
                                school: School::Physical,
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        let (tp, _) = ar.damage(
                            id,
                            missing * dl(".08"),
                            now,
                            Dmg {
                                target: Some(target),
                                school: School::True,
                                ..Default::default()
                            },
                        );
                        packets.extend(tp);
                        packets.extend(ar.b(id, 351303, now, Some(target)));
                    }
                }
                packets
            }
            "zoro_blink" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let pos = ar.blink_destination(id, cast.start, cast.dest);
                {
                    let a = ar.am(id);
                    a.position = pos;
                    a.motion = None;
                }
                let mut packets = vec![Scene {
                    moves: vec![move_event(pos, 0, 5, id)],
                    skills: vec![ar.skill_ev(id, 351201, cast.start, pos, 0, 0)],
                    ..Default::default()
                }
                .packet()];
                let is_lv = ar.a(id).info.tank_id == 10000118;
                let strip_len = dist(cast.start, pos).min(456.0);
                for target in ar.enemies(id, true) {
                    let tpos = ar.a(target).position_at(now);
                    let hit_strip = in_strip(tpos, cast.start, pos, strip_len, 96.0);
                    let hit_slam = is_lv && dist(tpos, pos) <= 120.0;
                    if hit_strip || hit_slam {
                        packets.extend(ar.b(id, 351202, now, Some(target)));
                        if is_lv {
                            packets.extend(Self::lv_add_mark(ar, id, target, now, cast.power, 1));
                        } else {
                            packets.extend(Self::mark(ar, id, target, now, cast.generation));
                        }
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl("2.07"),
                            now,
                            Dmg {
                                target: Some(target),
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                    }
                }
                stm(ar, id).scatter_count = 3;
                for template in [351204, 351205, 351206] {
                    packets.extend(ar.b(id, template, now, None));
                }
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            _ => vec![],
        }
    }

    fn handle(
        &self,
        ar: &mut Arena,
        id: u32,
        message: u16,
        payload: &[u8],
        now: i64,
    ) -> Option<Packets> {
        if message != 510 {
            return None;
        }
        let mut packets = Vec::new();
        if payload.len() >= 12 {
            let sid = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
            if sid == ar.scene_id {
                let x = i16::from_le_bytes([payload[8], payload[9]]) as f64;
                let y = i16::from_le_bytes([payload[10], payload[11]]) as f64;
                packets.extend(Self::reflect_reply(ar, id, (x, y), now));
            }
        }
        Some(packets)
    }

    fn cast(
        &self,
        ar: &mut Arena,
        id: u32,
        slot: u8,
        start: P,
        dest: P,
        _target_id: u32,
        now: i64,
    ) -> Packets {
        let is_lv = ar.a(id).info.tank_id == 10000118;
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if (slot != 10 && (start == dest || !ar.geometry.inside(dest)))
            || (slot == 2 && !is_lv && st(ar, id).space_count <= 0)
        {
            return vec![];
        }
        let mut power = ar.combat_stat(id, "iAttack", now);
        if is_lv && now < st(ar, id).lv_r_until {
            power *= dl("1.20");
        }
        let base_cd = if is_lv {
            match slot {
                0 => ar.fire_interval(id, now),
                1 => 9000,
                2 => 14000,
                10 => 12000,
                _ => 0,
            }
        } else {
            match slot {
                0 => ar.fire_interval(id, now),
                1 => 10000,
                2 => 1500,
                10 => 10000,
                _ => 0,
            }
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 2 && !is_lv {
            let add = ar.skill_cooldown(id, 10000, None);
            let s = stm(ar, id);
            s.space_count -= 1;
            if s.space_next_charge == 0 {
                s.space_next_charge = now + add;
            }
        }
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 0 {
            let scatter = ar.has_buff(id, 351204, now) && st(ar, id).scatter_count > 0;
            let shared_id = if scatter {
                stm(ar, id).scatter_count -= 1;
                if st(ar, id).scatter_count == 0 {
                    packets.extend(ar.remove_buff(id, 351204, now, false));
                }
                let sid = next_serial(ar, id);
                stm(ar, id).shared_hits.insert(sid, HashSet::new());
                Some(sid)
            } else {
                None
            };
            let angle = (dest.1 - start.1).atan2(dest.0 - start.0);
            let offsets: &[f64] = if scatter { &[-15.0, 0.0, 15.0] } else { &[0.0] };
            for &offset in offsets {
                let direction = angle + offset.to_radians();
                let aim = (
                    pyround(start.0 + 336.0 * direction.cos()) as f64,
                    pyround(start.1 + 336.0 * direction.sin()) as f64,
                );
                let ctx = match shared_id {
                    Some(sid) => json!({ "shared": sid }),
                    None => Value::Null,
                };
                packets.extend(ar.shoot(
                    id,
                    351100,
                    start,
                    aim,
                    now,
                    power,
                    Shot {
                        school: School::Physical,
                        basic: true,
                        context: ctx,
                        ..Default::default()
                    },
                ));
            }
            return packets;
        }
        if slot == 10 {
            if is_lv {
                stm(ar, id).lv_r_until = now + 4000;
                packets.extend(ar.buff(id, 351401, now, None, Some(4000), None, false));
                packets.extend(ar.sync_speed(id, now));
                return packets;
            }
            packets.extend(ar.b(id, 351401, now, None));
            packets.extend(ar.b(id, 351402, now, None));
            return packets;
        }
        if slot == 2 {
            if is_lv {
                let target_pos = aimed(start, dest, 520.0, false);
                let serial = next_serial(ar, id);
                let gen = ar.a(id).generation;
                let mut rooted = HashSet::new();
                for target in ar.enemies(id, true) {
                    if dist(ar.a(target).position_at(now), target_pos) <= 105.0 {
                        rooted.insert(target);
                        packets.extend(ar.buff(id, 319404, now, Some(target), Some(2000), None, false));
                    }
                }
                stm(ar, id).lv_spaces.insert(
                    serial,
                    LvSpaceCast {
                        start,
                        pos: target_pos,
                        power,
                        generation: gen,
                        end_at: now + 2000,
                        rooted,
                    },
                );
                ar.qc(id, now + 150, "lv_space_root_tick", json!(serial));
                ar.qc(id, now + 2000, "lv_space_slam", json!(serial));
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 351301, start, target_pos, 0, 1)],
                        ..Default::default()
                    }
                    .packet(),
                );
                return packets;
            }
            packets.extend(ar.shoot(
                id,
                351301,
                start,
                dest,
                now,
                power * dl("3.22"),
                Shot {
                    school: School::Physical,
                    through_walls: true,
                    ..Default::default()
                },
            ));
            return packets;
        }
        let (body, stopped) = prepare_displacement(ar, id, now, false, false);
        let pos = if !stopped.is_empty() { body } else { start };
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
        }
        let serial = next_serial(ar, id);
        let gen = ar.a(id).generation;
        let bdest = aimed(start, dest, 456.0, !is_lv);
        stm(ar, id).ready = Some(ReadyCast {
            serial,
            start,
            dest: bdest,
            power,
            generation: gen,
        });
        ar.qc(id, now + 50, "zoro_blink", json!(serial));
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, 351201, start, bdest, 0, 1)],
                ..Default::default()
            }
            .packet(),
        );
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}
