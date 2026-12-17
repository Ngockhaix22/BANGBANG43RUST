//! Port of `server/giong_actions.py` (shot-count replacement, radial bamboo and interceptable homing).
//! kit: 10000043 Giong

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, ds, Dec};
use super::super::protocol::{blown, expired, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 317100), (1, 317201), (2, 317301), (10, 317401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    slot: u8,
    dest: P,
    power: Dec,
    generation: u32,
    target: Option<u32>,
    target_generation: Option<u32>,
}

#[derive(Default)]
struct State {
    shot_count: i64,
    enhanced_count: i64,
    ready: Option<Ready>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Giong;

impl Giong {
    fn bamboo(ar: &mut Arena, id: u32, pos: P, power: Dec, now: i64, primary: Option<u32>) -> Packets {
        let mut packets = Vec::new();
        let camp = ar.a(id).camp;
        for t in ar.ids() {
            if !ar.has(t) || !ar.a(t).alive() || ar.a(t).camp == camp {
                continue;
            }
            let distance = dist(pos, ar.a(t).position_at(now));
            if distance <= 144.0 {
                let ratio = dl("2.5") - dl("1.25") * ds(&distance.to_string()) / d(144);
                packets.extend(ar.damage(id, power * ratio, now, Dmg { target: Some(t), basic: true, ..Default::default() }).0);
            }
        }
        if let Some(p) = primary {
            packets.extend(ar.b(id, 317103, now, Some(p)));
        }
        packets
    }

    fn space_blast(ar: &mut Arena, id: u32, f: &Flight, pos: P, now: i64) -> Packets {
        let camp = ar.a(id).camp;
        let mut targets: Vec<(u32, Dec)> = Vec::new();
        for a in ar.actors.values() {
            if a.alive() && a.camp != camp && dist(pos, a.position_at(now)) <= 168.0 {
                targets.push((a.id, a.max_hp - a.hp));
            }
        }
        let mut packets = Vec::new();
        for (t, missing) in targets {
            let locked = f.target == Some(t) && f.target_generation == Some(ar.a(t).generation);
            let raw = f.power * d(if locked { 3 } else { 2 });
            packets.extend(ar.damage(id, raw, now, Dmg::to(t)).0);
            packets.extend(ar.damage(id, missing * dl(".2"), now, Dmg { target: Some(t), school: super::super::num::School::True, ..Default::default() }).0);
            packets.extend(ar.b(id, 317304, now, Some(t)));
        }
        packets
    }
}

impl Kit for Giong {
    fn bot_basic_range(&self, ar: &Arena, id: u32, now: i64) -> Option<f64> {
        (st(ar, id).enhanced_count > 0 && ar.has_buff(id, 317402, now))
            .then(|| ar.a(id).stat_i("nFireRange") as f64 * 1.25)
    }

    fn bot_structure_choices(&self, ar: &Arena, id: u32, dest: P, now: i64) -> Vec<(u8, P, u32)> {
        if ar.has_buff(id, 317402, now) { vec![] } else { vec![(10, dest, 0)] }
    }
    fn name(&self) -> &'static str {
        "GiongActions"
    }
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(r.slot), start, r.dest, r.target.unwrap_or(0), 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let mut b = props(slot_id(slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.shot_count = 0;
        s.enhanced_count = 0;
        ar.b(id, 317101, now, None)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let Some(cast) = stm(ar, id).ready.take() else { return vec![] };
        let mut packets = vec![Packet::new(1583, W::default().u32(id).u32(slot_id(cast.slot)).done())];
        if cast.slot == 2 {
            let cd = ar.skill_cooldown(id, 6000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
            packets.push(self.cooldown(ar, id, 2, false));
        }
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        if st(ar, id).ready.as_ref().and_then(|r| r.target) == Some(target) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind != "bamboo_ready" {
            return vec![];
        }
        let ok = st(ar, id).ready.as_ref().map(|r| r.serial) == data["cast"].as_u64();
        if !ok || !ar.a(id).alive() || st(ar, id).ready.as_ref().unwrap().generation != ar.a(id).generation {
            return vec![];
        }
        let target_id = st(ar, id).ready.as_ref().unwrap().target;
        let tg = st(ar, id).ready.as_ref().unwrap().target_generation;
        let slot = st(ar, id).ready.as_ref().unwrap().slot;
        if slot == 2 {
            let valid = target_id.map_or(false, |tid| ar.has(tid) && ar.a(tid).alive() && Some(ar.a(tid).generation) == tg);
            if !valid {
                return self.interrupt(ar, id, now, false);
            }
        }
        let cast = stm(ar, id).ready.take().unwrap();
        let start = ar.a(id).position_at(now);
        let dest = cast.target.filter(|t| ar.has(*t)).map(|t| ar.a(t).position_at(now)).unwrap_or(cast.dest);
        ar.shoot(
            id,
            slot_id(cast.slot) as i64,
            start,
            dest,
            now,
            cast.power,
            Shot {
                basic: cast.slot == 10,
                target: cast.target.filter(|t| ar.has(*t)),
                speed_multiplier: if cast.slot == 10 { 1.5 } else { 1.0 },
                power: Some(cast.power),
                through_walls: true,
                ..Default::default()
            },
        )
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        let template = f.template;
        if !matches!(template, 317100 | 317102 | 317201 | 317301 | 317401) {
            return None;
        }
        let previous = f.previous;
        let mut packets = Vec::new();
        let homing = template == 317301;
        let (start, end);
        if homing {
            let tid = f.target.unwrap_or(0);
            if !ar.has(tid) || !ar.a(tid).alive() || Some(ar.a(tid).generation) != f.target_generation {
                return Some(vec![expired(f.id)]);
            }
            start = f.pos;
            let dest = ar.a(tid).position_at(now);
            end = point_at(start, dest, (f.speed as f64 * (now - previous) as f64 / 1000.0 / dist(start, dest).max(1.0)).min(1.0));
            if dest != f.end {
                packets.push(Packet::new(
                    1562,
                    W::default().u32(f.id).i16(pyround(start.0) as i16).i16(pyround(start.1) as i16).i16(pyround(dest.0) as i16).i16(pyround(dest.1) as i16).done(),
                ));
                f.end = dest;
            }
        } else {
            let span = (f.finish - f.begin) as f64;
            start = point_at(f.start, f.end, (previous - f.begin) as f64 / span);
            end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        }
        let camp = ar.a(id).camp;
        let radius = if template == 317201 { 72.0 } else { 36.0 };
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for a in ar.actors.values() {
            let key = (a.id, a.generation);
            if a.alive() && a.camp != camp && !f.hits.contains(&key) {
                if let Some(h) = ar.actor_contact(start, end, a.id, previous, now, radius) {
                    contacts.push((h, a.id));
                }
            }
        }
        contacts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let wall = if !f.through_walls { ar.geometry.wall_contact(start, end, 0.0, &[], false) } else { None };
        for (contact, ident) in contacts {
            if wall.map_or(false, |w| contact >= w) {
                break;
            }
            if ar.projectile_blocked(id, ident, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            let tg = ar.a(ident).generation;
            f.hits.insert((ident, tg));
            if template == 317100 {
                packets.extend(ar.damage(id, f.raw, now, Dmg { target: Some(ident), basic: true, ..Default::default() }).0);
                packets.push(blown(f.id));
                return Some(packets);
            }
            if template == 317201 {
                packets.extend(ar.damage(id, f.power * dl("2.15"), now, Dmg::to(ident)).0);
                packets.extend(ar.b(id, 317211, now, Some(ident)));
            } else {
                let pos = ar.a(ident).position_at(now);
                if homing {
                    packets.extend(Self::space_blast(ar, id, &f, pos, now));
                } else {
                    packets.extend(Self::bamboo(ar, id, pos, f.power, now, Some(ident)));
                }
                packets.push(blown(f.id));
                return Some(packets);
            }
        }
        if wall.is_some() {
            packets.push(blown(f.id));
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

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if !ar.geometry.inside(dest) || start == dest {
            return vec![];
        }
        let target_opt = if slot == 2 {
            let camp = ar.a(id).camp;
            if !ar.has(target) || !ar.a(target).alive() || ar.a(target).camp == camp || ar.is_untargetable(target) || dist(start, ar.a(target).position_at(now)) > 960.0 {
                return vec![];
            }
            Some(target)
        } else {
            None
        };
        let power = ar.combat_stat(id, "iAttack", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 25000,
            _ => 6000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets;
        if slot == 0 {
            let sc = {
                let s = stm(ar, id);
                s.shot_count = (s.shot_count + 1) % 3;
                s.shot_count
            };
            let template = if sc == 0 { 317102 } else { 317100 };
            let enhanced = st(ar, id).enhanced_count > 0 && ar.has_buff(id, 317402, now);
            packets = ar.shoot(
                id,
                template,
                start,
                dest,
                now,
                power * dl("1.5"),
                Shot {
                    basic: true,
                    speed_multiplier: 1.5,
                    power: Some(power),
                    range_multiplier: if enhanced { dl("1.25") } else { Dec::ONE },
                    ..Default::default()
                },
            );
            if enhanced {
                stm(ar, id).enhanced_count -= 1;
                if st(ar, id).enhanced_count == 0 {
                    for b in [317402, 317403] {
                        packets.extend(ar.remove_buff(id, b, now, false));
                    }
                }
            }
        } else if slot == 1 {
            packets = ar.shoot(id, 317201, start, dest, now, power * dl("2.15"), Shot { power: Some(power), through_walls: true, ..Default::default() });
        } else {
            packets = Vec::new();
            let (origin, stopped) = prepare_displacement(ar, id, now, false, true);
            if slot == 10 {
                packets.extend(ar.cleanse(id, now));
                for t in [317401, 317402, 317403] {
                    packets.extend(ar.b(id, t, now, None));
                }
                stm(ar, id).enhanced_count = 3;
            } else {
                packets.extend(ar.b(id, 317311, now, target_opt));
            }
            let gen = ar.a(id).generation;
            let tg = target_opt.map(|t| ar.a(t).generation);
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(Ready { serial: s.serial, slot, dest, power, generation: gen, target: target_opt, target_generation: tg });
                s.serial
            };
            {
                let a = ar.am(id);
                a.position = if !stopped.is_empty() { origin } else { start };
                a.motion = None;
            }
            ar.qc(id, now + if slot == 2 { 1000 } else { 50 }, "bamboo_ready", json!({"cast": serial}));
            let sd = target_opt.map(|t| ar.a(t).position_at(now)).unwrap_or(dest);
            packets.push(Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, sd, target_opt.unwrap_or(0), 1)], ..Default::default() }.packet());
            packets.extend(stopped);
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
