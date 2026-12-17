//! Port of `server/angel_actions.py` (native form slots, shared cooldowns and one bounded holy bounce).
//! kit: 10000061 Angel

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::{buff, RowExt};
use super::super::geometry::{circle_contact, dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, in_cone, prepare_displacement};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{blown, expired, move_event, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 336100), (1, 336201), (2, 336301), (10, 336101)];
const FALLEN: [(u8, u32); 4] = [(0, 336500), (1, 336601), (2, 336701), (10, 336501)];

fn skill_for(fallen: bool, slot: u8) -> u32 {
    let tbl = if fallen { &FALLEN } else { &SLOTS };
    tbl.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    dest: P,
    power: Dec,
}

struct Sanctuary {
    serial: u64,
    power: Dec,
}

struct Bounce {
    power: Dec,
    index: u32,
    visited: HashSet<u32>,
}

#[derive(Default)]
struct State {
    fallen: bool,
    ready: Option<Ready>,
    sanctuary: Option<Sanctuary>,
    serial: u64,
    bounces: HashMap<u64, Bounce>,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

fn pk_finished(ar: &Arena) -> bool {
    ar.pk.as_ref().map_or(false, |p| p.finished)
}

fn pow_dec(base: Dec, exp: u32) -> Dec {
    let mut r = Dec::ONE;
    for _ in 0..exp {
        r *= base;
    }
    r
}

pub struct Angel;

impl Angel {
    fn do_switch(&self, ar: &mut Arena, id: u32, start: P, dest: P, now: i64) -> Packets {
        let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
        let origin = if !stopped.is_empty() { origin } else { start };
        let old = st(ar, id).fallen;
        stm(ar, id).fallen = !old;
        let mut packets = Vec::new();
        if old {
            for t in 336101..336107 {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
            for t in [336501, 336502, 336503, 336507] {
                packets.extend(ar.b(id, t, now, None));
            }
        } else {
            for t in [336401, 336501, 336503] {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
            for t in 336101..336109 {
                packets.extend(ar.b(id, t, now, None));
            }
        }
        packets.extend(ar.b(id, 336109, now, None));
        packets.extend(stopped);
        let end = aimed(start, dest, 360.0, true);
        let duration = ar.set_motion(id, origin, end, 720, now, 4, false);
        ar.am(id).forced_until = now + duration;
        ar.am(id).cooldowns.insert(1, 0);
        let m1 = ar.a(id).motion.unwrap().1;
        packets.push(Scene { moves: vec![move_event(m1, 720, 4, id)], ..Default::default() }.packet());
        for (s, _) in SLOTS {
            packets.push(self.cooldown(ar, id, s, true));
        }
        packets
    }

    fn next_bounce(ar: &mut Arena, id: u32, serial: u64, pos: P, now: i64) -> Packets {
        let idx = st(ar, id).bounces.get(&serial).map(|b| b.index).unwrap_or(4);
        if idx >= 4 {
            return vec![];
        }
        let camp = ar.a(id).camp;
        let choices: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                a.alive()
                    && !ar.is_untargetable(a.id)
                    && (a.camp == camp || team_visible(ar, id, a.id, now))
                    && !st(ar, id).bounces[&serial].visited.contains(&a.id)
                    && dist(pos, a.position_at(now)) <= 336.0
            })
            .map(|a| a.id)
            .collect();
        if choices.is_empty() {
            return vec![];
        }
        let target = ar.rng.choice(&choices);
        let raw = {
            let b = stm(ar, id).bounces.get_mut(&serial).unwrap();
            b.visited.insert(target);
            let raw = b.power * dl("1.78") * pow_dec(dl(".8"), b.index);
            b.index += 1;
            raw
        };
        let tp = ar.a(target).position_at(now);
        ar.shoot(
            id,
            336211,
            pos,
            tp,
            now,
            raw,
            Shot { school: School::Energy, target: Some(target), through_walls: true, context: json!({"cast": serial}), ..Default::default() },
        )
    }
}

impl Kit for Angel {
    fn bot_fallen_form(&self, ar: &Arena, id: u32) -> bool { st(ar, id).fallen }

    fn bot_desired_range(&self, ar: &Arena, id: u32, _now: i64) -> Option<f64> {
        Some(if st(ar, id).fallen { 190.0 } else { 300.0 })
    }
    fn name(&self) -> &'static str {
        "AngelActions"
    }
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let s = st(ar, id);
        let Some(r) = s.ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, skill_for(s.fallen, 1), start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_is_busy(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.sanctuary.is_some()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = skill_for(st(ar, id).fallen, slot);
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        ar.cooldown_packet(id, skill, slot, end, changed)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.fallen = false;
            s.ready = None;
            s.sanctuary = None;
        }
        let mut p = ar.b(id, 336401, now, None);
        for (s, _) in SLOTS {
            p.push(self.cooldown(ar, id, s, true));
        }
        p
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || (action == "attack" && s.sanctuary.is_some())
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(336601).done()));
        }
        if !ar.a(id).alive() {
            stm(ar, id).sanctuary = None;
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 1, now) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let eff = buff(template).map(|r| r.i("nEffectType")).unwrap_or(0);
        if st(ar, id).ready.is_some() && matches!(eff, 30 | 35 | 66) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 336211 {
            return None;
        }
        let tid = f.target.unwrap_or(0);
        if !ar.has(tid) || !ar.a(tid).alive() || Some(ar.a(tid).generation) != f.target_generation || ar.is_untargetable(tid) {
            return Some(vec![expired(f.id)]);
        }
        let start = f.pos;
        let dest = ar.a(tid).position_at(now);
        let end = point_at(start, dest, (f.speed as f64 * (now - f.previous) as f64 / 1000.0 / dist(start, dest).max(1.0)).min(1.0));
        let mut packets = Vec::new();
        if dest != f.end {
            packets.push(Packet::new(
                1562,
                W::default().u32(f.id).i16(pyround(start.0) as i16).i16(pyround(start.1) as i16).i16(pyround(dest.0) as i16).i16(pyround(dest.1) as i16).done(),
            ));
            f.end = dest;
        }
        let prev_t = ar.a(tid).position_at(f.previous);
        if circle_contact(start, end, prev_t, dest, TANK_CONTACT_RADIUS).is_some() {
            let same_camp = ar.a(tid).camp == ar.a(id).camp;
            if !same_camp && ar.projectile_blocked(id, tid, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            packets.push(blown(f.id));
            if same_camp {
                packets.extend(ar.restore_hp(tid, f.raw, now));
            } else {
                packets.extend(ar.damage(id, f.raw, now, Dmg { target: Some(tid), school: School::Energy, ..Default::default() }).0);
            }
            let serial = f.context["cast"].as_u64().unwrap_or(0);
            packets.extend(Self::next_bounce(ar, id, serial, dest, now));
            return Some(packets);
        }
        if now >= f.finish {
            packets.push(expired(f.id));
            return Some(packets);
        }
        f.pos = end;
        f.previous = now;
        let due = (now + 20).min(f.finish);
        ar.q(id, due, Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "angel_pull" => {
                let ok = st(ar, id).ready.as_ref().map(|r| r.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let start = ar.a(id).position_at(now);
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, 336601, start, cast.dest, 0, 0)], ..Default::default() }.packet()];
                packets.extend(ar.sync_speed(id, now));
                for t in ar.enemies(id, true) {
                    if !ar.has(t) || !in_cone(ar.a(t).position_at(now), start, cast.dest, 408.0, 20.0) {
                        continue;
                    }
                    packets.extend(ar.damage(id, cast.power * dl("1.95"), now, Dmg::to(t)).0);
                    if pk_finished(ar) {
                        break;
                    }
                    if !ar.a(t).alive() || ar.cc_immune(t, now, false) {
                        continue;
                    }
                    let pos = ar.a(t).position_at(now);
                    let distance = dist(start, pos);
                    if distance <= 72.0 {
                        continue;
                    }
                    let desired = point_at(start, pos, 72.0 / distance);
                    let (pos, stopped) = prepare_displacement(ar, t, now, true, false);
                    packets.extend(stopped);
                    let dest = ar.move_destination(t, pos, desired);
                    {
                        let a = ar.am(t);
                        a.position = dest;
                        a.motion = None;
                        a.forced_until = now;
                    }
                    packets.push(Scene { moves: vec![move_event(dest, 0, 5, t)], ..Default::default() }.packet());
                }
                packets
            }
            "angel_sanctuary" => {
                let ok = st(ar, id).sanctuary.as_ref().map(|s| s.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).sanctuary.take().unwrap();
                let pos = ar.a(id).position_at(now);
                let camp = ar.a(id).camp;
                let mut packets = Vec::new();
                for t in ar.ids() {
                    if !ar.has(t) || !ar.a(t).alive() || dist(pos, ar.a(t).position_at(now)) > 240.0 {
                        continue;
                    }
                    if ar.a(t).camp == camp {
                        packets.extend(ar.b(id, 336311, now, Some(t)));
                        packets.extend(ar.restore_hp(t, cast.power * dl("2.96"), now));
                        packets.extend(ar.cleanse(t, now));
                    } else if !ar.is_untargetable(t) && !ar.cc_immune(t, now, false) {
                        let (start, stopped) = prepare_displacement(ar, t, now, true, false);
                        packets.extend(stopped);
                        let dest = aimed(pos, start, dist(pos, start) + 240.0, true);
                        let duration = ar.set_motion(t, start, dest, 480, now, 1, false);
                        ar.am(t).forced_until = now + duration;
                        let m1 = ar.a(t).motion.unwrap().1;
                        packets.push(Scene { moves: vec![move_event(m1, 480, 1, t)], ..Default::default() }.packet());
                    }
                }
                packets.extend(ar.b(id, 336314, now, None));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if skill_for(false, slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        let fallen = st(ar, id).fallen;
        if ((slot == 0 || slot == 10) && start == dest) || (slot == 1 && fallen && start == dest) {
            return vec![];
        }
        let skill = skill_for(fallen, slot);
        let power = if fallen { ar.combat_stat(id, "iAttack", now) * dl("1.25") } else { ar.combat_stat(id, "iEgAtk", now) };
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 25000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = Vec::new();
        if slot == 0 {
            packets.extend(ar.shoot(id, skill as i64, start, dest, now, power, Shot { school: if fallen { School::Physical } else { School::Energy }, basic: true, ..Default::default() }));
        } else if slot == 10 {
            packets.push(Scene { skills: vec![ar.skill_ev(id, skill, start, dest, 0, 0)], ..Default::default() }.packet());
            packets.extend(self.do_switch(ar, id, start, dest, now));
        } else if slot == 1 && !fallen {
            packets.extend(ar.restore_hp(id, power * dl("2.23"), now));
            let ident = ar.new_id(2);
            let fire = W::default().u32(ident).u32(id).i16(pyround(start.0) as i16).i16(pyround(start.1) as i16).i16(pyround(start.0) as i16).i16(pyround(start.1) as i16).i16(408).u32(336201).done();
            packets.push(Scene { fires: vec![fire], ..Default::default() }.packet());
            packets.push(blown(ident));
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                let mut visited = HashSet::new();
                visited.insert(id);
                s.bounces.insert(s.serial, Bounce { power, index: 0, visited });
                s.serial
            };
            packets.extend(Self::next_bounce(ar, id, serial, start, now));
        } else if slot == 1 {
            {
                let a = ar.am(id);
                a.position = start;
                a.motion = None;
            }
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(Ready { serial: s.serial, dest, power });
                s.serial
            };
            ar.qc(id, now + 500, "angel_pull", json!({"cast": serial}));
            packets.push(Scene { skills: vec![ar.skill_ev(id, skill, start, dest, 0, 1)], ..Default::default() }.packet());
        } else if !fallen {
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.sanctuary = Some(Sanctuary { serial: s.serial, power });
                s.serial
            };
            ar.qc(id, now + 1000, "angel_sanctuary", json!({"cast": serial}));
            packets.extend(ar.b(id, 336301, now, None));
            packets.extend(ar.b(id, 336302, now, None));
            packets.push(Scene { skills: vec![ar.skill_ev(id, skill, start, dest, 0, 0)], ..Default::default() }.packet());
        } else {
            packets.push(Scene { skills: vec![ar.skill_ev(id, skill, start, dest, 0, 0)], ..Default::default() }.packet());
            for t in ar.enemies(id, true) {
                if !ar.has(t) {
                    continue;
                }
                if dist(start, ar.a(t).position_at(now)) <= 216.0 {
                    packets.extend(ar.damage(id, power * dl("4.55"), now, Dmg::to(t)).0);
                    packets.extend(ar.b(id, 336702, now, Some(t)));
                }
            }
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}
