//! Port of `server/chopper_actions.py` (Q01 shield, heal aura, charged wave R).
//! kit: 10000029 Chopper

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec, School};
use super::super::protocol::{expired, move_event, props, Packet, Packets, Scene};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 304100), (1, 304201), (2, 304301), (10, 304401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Aura {
    serial: u64,
    generation: u32,
    end: i64,
    power: Dec,
}

struct State {
    r_count: i64,
    r_next_charge: i64,
    shield_epoch: i64,
    aura: Option<Aura>,
    serial: u64,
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

pub struct Chopper;

impl Kit for Chopper {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn bot_has_aura(&self, ar: &Arena, id: u32) -> bool { st(ar, id).aura.is_some() }
    fn name(&self) -> &'static str {
        "ChopperActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { r_count: 2, r_next_charge: 0, shield_epoch: 0, aura: None, serial: 0 })
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(10)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let (count, next) = if slot == 10 { (s.r_count as i8, s.r_next_charge.max(0) as u64) } else { (-1, 0) };
        let mut b = props(slot_id(slot), slot, count, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, next);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).shield_epoch += 1;
        let amount = ar.a(id).max_hp * dl(".25");
        ar.add_shield(id, 304111, amount, now, None, None)
    }

    fn on_shield_break(&self, ar: &mut Arena, id: u32, template: i64, now: i64) -> Packets {
        if template != 304111 || !ar.a(id).alive() {
            return vec![];
        }
        let epoch = {
            let s = stm(ar, id);
            s.shield_epoch += 1;
            s.shield_epoch
        };
        let gen = ar.a(id).generation;
        ar.qc(id, now + 15000, "shield_return", json!([gen, epoch]));
        ar.b(id, 304121, now, None)
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if !ar.a(id).alive() && st(ar, id).aura.is_some() {
            stm(ar, id).aura = None;
            let cd = ar.skill_cooldown(id, 25000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
            return vec![self.cooldown(ar, id, 2, false)];
        }
        vec![]
    }

    fn on_death(&self, ar: &mut Arena, id: u32) {
        let s = stm(ar, id);
        s.aura = None;
        s.shield_epoch += 1;
    }

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let next = st(ar, id).r_next_charge;
        if next != 0 && now >= next {
            while st(ar, id).r_count < 2 && now >= st(ar, id).r_next_charge {
                let cd = ar.skill_cooldown(id, 8000, None);
                let s = stm(ar, id);
                s.r_count += 1;
                s.r_next_charge += cd;
            }
            if st(ar, id).r_count == 2 {
                stm(ar, id).r_next_charge = 0;
            }
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "shield_return" => {
                let ok = ar.a(id).alive() && data[0].as_u64() == Some(ar.a(id).generation as u64) && data[1].as_i64() == Some(st(ar, id).shield_epoch);
                if ok { self.on_spawn(ar, id, now) } else { vec![] }
            }
            "heal_aura" => {
                let ok = st(ar, id).aura.as_ref().map(|a| a.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() || st(ar, id).aura.as_ref().unwrap().generation != ar.a(id).generation {
                    return vec![];
                }
                let (power, end) = {
                    let a = st(ar, id).aura.as_ref().unwrap();
                    (a.power, a.end)
                };
                let mut packets = Vec::new();
                let camp = ar.a(id).camp;
                for t in ar.ids() {
                    if !ar.has(t) {
                        continue;
                    }
                    if ar.a(t).alive() && ar.a(t).camp == camp && dist(ar.a(id).position_at(now), ar.a(t).position_at(now)) <= 300.0 {
                        packets.extend(ar.restore_hp(t, power * dl(".7"), now));
                        packets.extend(ar.b(id, 304312, now, Some(t)));
                    }
                }
                if now == end {
                    stm(ar, id).aura = None;
                    let cd = ar.skill_cooldown(id, 25000, Some(2));
                    ar.am(id).cooldowns.insert(2, now + cd);
                    packets.push(self.cooldown(ar, id, 2, false));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 304401 {
            return None;
        }
        let (previous, begin, finish) = (f.previous, f.begin, f.finish);
        let span = (finish - begin) as f64;
        let start = point_at(f.start, f.end, (previous - begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - begin) as f64 / span).min(1.0));
        let wall = ar.geometry.wall_contact(start, end, 0.0, &[], false);
        let mut packets = Vec::new();
        let camp = ar.a(id).camp;
        for t in ar.ids() {
            if !ar.has(t) {
                continue;
            }
            if !ar.a(t).alive() || ar.a(t).camp == camp || f.hits.contains(&(t, 0)) {
                continue;
            }
            let hit = ar.actor_contact(start, end, t, previous, now, 98.0 + TANK_CONTACT_RADIUS);
            let Some(hit) = hit else { continue };
            if wall.map_or(false, |w| hit >= w) {
                continue;
            }
            if ar.projectile_blocked(id, t, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            f.hits.insert((t, 0));
            packets.extend(ar.b(id, 304401, now, Some(t)));
            if !ar.cc_immune(t, now, false) {
                let generation = ar.a(t).generation;
                let (origin, stopped) = prepare_displacement(ar, t, now, true, false);
                packets.extend(stopped);
                if pk_finished(ar) {
                    break;
                }
                if !ar.a(t).alive() || ar.a(t).generation != generation {
                    continue;
                }
                let (dx, dy) = (f.end.0 - f.start.0, f.end.1 - f.start.1);
                let distance = dx.hypot(dy);
                let mut dest = ar.geometry.clamp_tank_position((origin.0 + dx / distance * 240.0, origin.1 + dy / distance * 240.0));
                if let Some(contact) = ar.geometry.wall_contact(origin, dest, TANK_CONTACT_RADIUS, &[], false) {
                    dest = point_at(origin, dest, (contact - 0.001).max(0.0));
                }
                let dest = (pyround(dest.0) as f64, pyround(dest.1) as f64);
                let duration = ar.set_motion(t, origin, dest, 480, now, 3, false);
                ar.am(t).forced_until = now + duration;
                let dest = ar.a(t).motion.unwrap().1;
                packets.push(Scene { moves: vec![move_event(dest, 480, 3, t)], ..Default::default() }.packet());
            }
            packets.extend(ar.damage(id, f.raw, now, Dmg { target: Some(t), school: School::Energy, ..Default::default() }).0);
            if pk_finished(ar) {
                break;
            }
        }
        if wall.is_some() || now >= finish {
            packets.push(expired(f.id));
        } else {
            f.previous = now;
            ar.q(id, (now + 20).min(finish), Kind::Flight(Box::new(f)));
        }
        Some(packets)
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if (slot == 2 && st(ar, id).aura.is_some()) || (slot == 10 && st(ar, id).r_count == 0) {
            return vec![];
        }
        if (slot == 0 || slot == 10) && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        if slot == 1 {
            let camp = ar.a(id).camp;
            if !ar.has(target) || !ar.a(target).alive() || ar.a(target).camp != camp || dist(start, ar.a(target).position_at(now)) > 480.0 {
                return vec![];
            }
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => ar.skill_cooldown(id, 6000, Some(1)),
            2 => 6000,
            _ => ar.skill_cooldown(id, 4000, Some(10)),
        };
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 || slot == 10 {
            if slot == 10 {
                stm(ar, id).r_count -= 1;
                if st(ar, id).r_next_charge == 0 {
                    let c = ar.skill_cooldown(id, 8000, None);
                    stm(ar, id).r_next_charge = now + c;
                }
            }
            let raw = if slot == 10 { power * dl("2.26") } else { power };
            let mut p = ar.shoot(id, slot_id(slot) as i64, start, dest, now, raw, Shot { school: School::Energy, basic: slot == 0, ..Default::default() });
            p.push(self.cooldown(ar, id, slot, false));
            return p;
        }
        let mut packets;
        if slot == 1 {
            let tp = ar.a(target).position_at(now);
            packets = vec![Scene { skills: vec![ar.skill_ev(id, 304201, start, tp, target, 0)], ..Default::default() }.packet()];
            packets.extend(ar.restore_hp(target, power * dl("2.6"), now));
            packets.extend(ar.b(id, 304202, now, Some(target)));
        } else {
            let gen = ar.a(id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.aura = Some(Aura { serial: s.serial, generation: gen, end: now + 6000, power });
                s.serial
            };
            packets = vec![Scene { skills: vec![ar.skill_ev(id, 304301, start, start, id, 0)], ..Default::default() }.packet()];
            for t in [304301, 304302, 304303, 304304] {
                packets.extend(ar.b(id, t, now, None));
            }
            for offset in (500..=6000).step_by(500) {
                ar.qc(id, now + offset, "heal_aura", json!({"cast": serial}));
            }
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
