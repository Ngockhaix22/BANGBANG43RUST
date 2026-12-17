//! Port of `server/sponge_actions.py`.
//! kit: 10000045 Sponge

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{circle_contact, dist, point_at, pyround, P};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{blown, expired, props, Packet, Packets, Scene};
use super::teddy::lob;
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 3] = [(0, 319100), (1, 319201), (2, 319301)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Soap {
    serial: u64,
    pos: P,
    previous: i64,
    end: i64,
}

#[derive(Default)]
struct State {
    soaps: IndexMap<u32, Soap>,
    serial: u64,
}

fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Sponge;

impl Sponge {
    fn bot_soap_goal(ar: &Arena, id: u32, seen: &[(P, bool)], now: i64) -> Option<P> {
        let actor = ar.a(id);
        if actor.hp / actor.max_hp.max(Dec::ONE) >= dl(".8") {
            return None;
        }
        let pos = actor.position_at(now);
        let actor_danger = seen
            .iter()
            .filter(|(_, barrier)| !*barrier)
            .filter(|(point, _)| dist(pos, *point) <= 216.0)
            .count();
        ar.a(id)
            .st::<State>()
            .soaps
            .values()
            .filter(|soap| {
                soap.end > now
                    && dist(pos, soap.pos) <= 240.0
                    && ar.geometry.wall_contact(pos, soap.pos, 36.0, &[], false).is_none()
            })
            .filter(|soap| {
                seen.iter()
                    .filter(|(_, barrier)| !*barrier)
                    .filter(|(point, _)| dist(soap.pos, *point) <= 216.0)
                    .count()
                    <= actor_danger
            })
            .min_by(|a, b| {
                dist(pos, a.pos)
                    .partial_cmp(&dist(pos, b.pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|soap| soap.pos)
    }

    fn passive(ar: &mut Arena, id: u32, now: i64, generation: u32) -> Packets {
        if !ar.a(id).alive() || ar.a(id).generation != generation {
            return vec![];
        }
        let start = ar.a(id).position_at(now);
        let mut candidates = Vec::new();
        for radius in [72.0, 120.0, 168.0] {
            for index in 0..16 {
                let angle = std::f64::consts::TAU * index as f64 / 16.0;
                let pos = (pyround(start.0 + radius * angle.cos()) as f64, pyround(start.1 + radius * angle.sin()) as f64);
                if pos == ar.geometry.clamp_tank_position(pos) && ar.geometry.wall_contact(pos, pos, 0.0, &[], false).is_none() {
                    candidates.push(pos);
                }
            }
        }
        assert!(!candidates.is_empty(), "No legal soap landing point on the supported map");
        let heal = ar.a(id).max_hp * dl(".1");
        let mut packets = ar.restore_hp(id, heal, now);
        let dest = ar.rng.choice(&candidates);
        packets.extend(lob(ar, id, 319102, start, dest, now, 1.0, Dec::ZERO, Dec::ZERO));
        packets
    }

    fn area(ar: &mut Arena, id: u32, center: P, radius: f64, raw: Dec, buff: i64, now: i64, generation: u32) -> Packets {
        let mut packets = Vec::new();
        let mut lost = false;
        let camp = ar.a(id).camp;
        for t in ar.ids() {
            if !ar.has(t) {
                continue;
            }
            if ar.a(t).alive() && ar.a(t).camp != camp && dist(center, ar.a(t).position_at(now)) <= radius {
                let (hit, damage) = ar.damage(id, raw, now, Dmg { target: Some(t), school: School::Energy, ..Default::default() });
                packets.extend(hit);
                packets.extend(ar.b(id, buff, now, Some(t)));
                lost |= damage;
            }
        }
        if lost {
            packets.extend(Self::passive(ar, id, now, generation));
        }
        packets
    }
}

impl Kit for Sponge {
    fn bot_adjust_goal(
        &self,
        ar: &Arena,
        id: u32,
        seen: &[(P, bool)],
        now: i64,
    ) -> Option<P> {
        Self::bot_soap_goal(ar, id, seen, now)
    }

    fn name(&self) -> &'static str {
        "SpongeActions"
    }

    fn slots(&self) -> &'static [u8] {
        &[0, 1, 2]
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
        ar.b(id, 319101, now, None)
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 319100 {
            return None;
        }
        if f.template == 319201 {
            let duration = (f.finish - f.begin) as f64;
            let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / duration);
            let end = point_at(f.start, f.end, ((now - f.begin) as f64 / duration).min(1.0));
            let camp = ar.a(id).camp;
            for t in ar.ids() {
                if ar.a(t).alive()
                    && ar.a(t).camp != camp
                    && ar.actor_contact(start, end, t, f.previous, now, 36.0).is_some()
                    && ar.projectile_blocked(id, t, now)
                {
                    return Some(vec![expired(f.id)]);
                }
            }
        }
        if now < f.finish {
            f.previous = now;
            let due = (now + 20).min(f.finish);
            ar.q(id, due, Kind::Flight(Box::new(f)));
            return Some(vec![]);
        }
        let mut packets = vec![blown(f.id)];
        if f.template == 319201 {
            packets.extend(Self::area(ar, id, f.end, 96.0, f.power * dl("1.7"), 319211, now, f.source_generation));
            return Some(packets);
        }
        let (ident, packet) = ar.add_object(id, 319102, f.end);
        let serial = {
            let s = stm(ar, id);
            s.serial += 1;
            let serial = s.serial;
            s.soaps.insert(ident, Soap { serial, pos: f.end, previous: now, end: now + 8000 });
            serial
        };
        ar.qc(id, now + 50, "sponge_pickup", json!({"id": ident, "serial": serial}));
        packets.push(packet);
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind != "sponge_pickup" {
            return vec![];
        }
        let ident = data["id"].as_u64().unwrap_or(0) as u32;
        let (pos, previous, end) = match ar.a(id).st::<State>().soaps.get(&ident) {
            Some(s) if Some(s.serial) == data["serial"].as_u64() => (s.pos, s.previous, s.end),
            _ => return vec![],
        };
        let mut candidates: Vec<(f64, u32)> = Vec::new();
        for a in ar.actors.values() {
            if a.alive() && !ar.is_untargetable(a.id) {
                if let Some(hit) = circle_contact(a.position_at(previous), a.position_at(now), pos, pos, 36.0) {
                    candidates.push((hit, a.id));
                }
            }
        }
        if !candidates.is_empty() || now >= end {
            stm(ar, id).soaps.shift_remove(&ident);
            let mut packets = ar.remove_object(ident, !candidates.is_empty());
            if let Some(&(_, t)) = candidates.iter().min_by(|a, b| a.partial_cmp(b).unwrap()) {
                if ar.a(t).camp == ar.a(id).camp {
                    let amount = ar.a(t).max_hp * dl(".1");
                    packets.extend(ar.restore_hp(t, amount, now));
                } else {
                    packets.extend(ar.b(id, 319104, now, Some(t)));
                }
            }
            return packets;
        }
        stm(ar, id).soaps.get_mut(&ident).unwrap().previous = now;
        ar.qc(id, (now + 50).min(end), kind, data.clone());
        vec![]
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, mut dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if slot != 2 && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        if slot == 1 && dist(start, dest) > 360.0 {
            let p = point_at(start, dest, 360.0 / dist(start, dest));
            dest = (pyround(p.0) as f64, pyround(p.1) as f64);
        }
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            _ => 20000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let power = ar.combat_stat(id, "iEgAtk", now);
        let mut packets;
        if slot == 0 {
            packets = ar.shoot(id, 319100, start, dest, now, power, Shot { school: School::Energy, basic: true, power: Some(power), ..Default::default() });
        } else if slot == 1 {
            let factor = if ar.has_buff(id, 10400233, now) { 1.15 } else { 1.0 };
            let dest = (pyround(dest.0) as f64, pyround(dest.1) as f64);
            packets = lob(ar, id, 319201, start, dest, now, factor, Dec::ZERO, power);
        } else {
            packets = vec![Scene { skills: vec![ar.skill_ev(id, 319301, start, start, id, 0)], ..Default::default() }.packet()];
            let gen = ar.a(id).generation;
            packets.extend(Self::area(ar, id, start, 288.0, power * dl("3.8"), 319311, now, gen));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
