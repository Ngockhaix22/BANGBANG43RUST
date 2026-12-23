//! Port of `server/transformer_actions.py` (scoped E/R reactions and charged piercing shots).
//! kit: 10000049 Transformer

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, P};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, ds, Dec, School};
use super::super::protocol::{expired, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 324100), (1, 324201), (2, 324301), (10, 324401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    slot: u8,
    dest: P,
    power: Dec,
    generation: u32,
}

struct State {
    ready: Option<Ready>,
    r_count: i64,
    r_next_charge: i64,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

fn energy(t: u32) -> Dmg {
    Dmg { target: Some(t), school: School::Energy, ..Default::default() }
}

pub struct Transformer;

impl Transformer {
    fn do_interrupt(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(r) = stm(ar, id).ready.take() else { return vec![] };
        let mut p = vec![Packet::new(1583, W::default().u32(id).u32(slot_id(r.slot)).done())];
        p.extend(ar.sync_speed(id, now));
        p
    }

    fn passive(ar: &mut Arena, id: u32, now: i64, generation: u32) -> Packets {
        if !ar.a(id).alive() || generation != ar.a(id).generation {
            return vec![];
        }
        let mut p = ar.b(id, 324111, now, None);
        p.extend(ar.b(id, 324112, now, None));
        p
    }

    fn reaction(ar: &mut Arena, id: u32, t: u32, now: i64, slot: u8) -> Packets {
        let other = if slot == 1 { 324402 } else { 324203 };
        if !ar.has_buff(t, other, now) || ar.a(t).buff_sources.get(&other) != Some(&id) {
            return vec![];
        }
        let mut packets = ar.remove_buff(t, other, now, false);
        packets.extend(ar.b(id, 324411, now, Some(t)));
        let raw = ar.a(t).max_hp * dl(".15");
        packets.extend(ar.damage(id, raw, now, energy(t)).0);
        packets.extend(ar.b(id, 324413, now, Some(t)));
        packets
    }

    fn hit(&self, ar: &mut Arena, id: u32, t: u32, slot: u8, power: Dec, generation: u32, now: i64) -> Packets {
        let mut packets = ar.damage(id, power * dl(if slot == 1 { "2.12" } else { "1.92" }), now, energy(t)).0;
        packets.extend(Self::reaction(ar, id, t, now, slot));
        let buffs: &[i64] = if slot == 1 { &[324202, 324203] } else { &[324402, 324403, 324404] };
        for &b in buffs {
            packets.extend(ar.b(id, b, now, Some(t)));
        }
        if slot == 10 && ar.a(id).alive() && generation == ar.a(id).generation {
            let c1 = ar.a(id).cooldowns.get(&1).copied().unwrap_or(0);
            ar.am(id).cooldowns.insert(1, now.max(c1 - 1200));
            let next = st(ar, id).r_next_charge;
            if next != 0 {
                stm(ar, id).r_next_charge = now.max(next - 900);
            }
            packets.push(self.cooldown(ar, id, 1, false));
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets.extend(Self::passive(ar, id, now, generation));
        packets
    }
}

impl Kit for Transformer {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn name(&self) -> &'static str {
        "TransformerActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(r.slot), start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { ready: None, r_count: 2, r_next_charge: 0, serial: 0 })
    }

    fn bot_is_busy(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).ready.is_some()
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
        ar.b(id, 324101, now, None)
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        self.do_interrupt(ar, id, now)
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let sealed = st(ar, id).ready.as_ref().map(|r| r.slot).map_or(false, |s| ar.skill_sealed(id, s, now));
        let mut packets = if sealed { self.do_interrupt(ar, id, now) } else { vec![] };
        loop {
            let next = st(ar, id).r_next_charge;
            if next == 0 || next > now {
                break;
            }
            let count = (st(ar, id).r_count + 1).min(2);
            stm(ar, id).r_count = count;
            let n = if count < 2 { next + ar.skill_cooldown(id, 6000, None) } else { 0 };
            stm(ar, id).r_next_charge = n;
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template != 324201 {
            return vec![];
        }
        let mut packets = Vec::new();
        let pos = ar.a(target).position_at(now);
        let camp = ar.a(id).camp;
        for e in ar.ids() {
            if !ar.has(e) {
                continue;
            }
            if ar.a(e).alive() && ar.a(e).camp != camp && dist(pos, ar.a(e).position_at(now)) <= 144.0 {
                packets.extend(self.hit(ar, id, e, 1, f.power, f.source_generation, now));
            }
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 324401 {
            return None;
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let camp = ar.a(id).camp;
        let mut contacts: Vec<(f64, u32, (u32, u32))> = Vec::new();
        for t in ar.ids() {
            if !ar.has(t) {
                continue;
            }
            let key = (t, ar.a(t).generation);
            if !ar.a(t).alive() || ar.a(t).camp == camp || f.hits.contains(&key) || ar.is_untargetable(t) {
                continue;
            }
            if let Some(h) = ar.actor_contact(start, end, t, f.previous, now, 84.0) {
                contacts.push((h, t, key));
            }
        }
        contacts.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
        let mut packets = Vec::new();
        for (_, t, key) in contacts {
            if ar.projectile_blocked(id, t, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            f.hits.insert(key);
            packets.extend(self.hit(ar, id, t, 10, f.power, f.source_generation, now));
        }
        if now >= f.finish {
            packets.push(expired(f.id));
            return Some(packets);
        }
        f.previous = now;
        let due = (now + 20).min(f.finish);
        ar.q(id, due, Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "transformer_ready" => {
                let ok = st(ar, id).ready.as_ref().map(|r| r.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let start = ar.a(id).position_at(now);
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, slot_id(cast.slot), start, cast.dest, 0, 0)], ..Default::default() }.packet()];
                if cast.slot == 2 {
                    let (ident, packet) = ar.add_object(id, 324301, cast.dest);
                    packets.push(packet);
                    ar.qc(id, now + 1000, "transformer_beam", json!({"id": ident, "dest": [cast.dest.0, cast.dest.1], "power": cast.power.to_string(), "generation": cast.generation}));
                } else {
                    packets.extend(ar.shoot(
                        id,
                        slot_id(cast.slot) as i64,
                        start,
                        cast.dest,
                        now,
                        Dec::ZERO,
                        Shot { school: School::Energy, through_walls: true, power: Some(cast.power), ..Default::default() },
                    ));
                }
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "transformer_beam" => {
                let ident = data["id"].as_u64().unwrap_or(0) as u32;
                let dest = (data["dest"][0].as_f64().unwrap_or(0.0), data["dest"][1].as_f64().unwrap_or(0.0));
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let generation = data["generation"].as_u64().unwrap_or(0) as u32;
                let mut packets = ar.remove_object(ident, true);
                let camp = ar.a(id).camp;
                for t in ar.ids() {
                    if !ar.has(t) {
                        continue;
                    }
                    if !ar.a(t).alive() || ar.a(t).camp == camp || dist(dest, ar.a(t).position_at(now)) > 192.0 {
                        continue;
                    }
                    let mut raw = power * dl("2.5") + ar.a(t).max_hp * dl(".15");
                    if ar.has_buff(t, 324413, now) && ar.a(t).buff_sources.get(&324413) == Some(&id) {
                        raw *= dl("1.5");
                    }
                    packets.extend(ar.damage(id, raw, now, energy(t)).0);
                    packets.extend(ar.b(id, 324313, now, Some(t)));
                    packets.extend(Self::passive(ar, id, now, generation));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if !ar.geometry.inside(dest) || (slot != 2 && start == dest) || (slot == 10 && st(ar, id).r_count == 0) {
            return vec![];
        }
        if slot == 2 && dist(start, dest) > 960.0 {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 20000,
            _ => 3000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut p = ar.shoot(id, 324100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() });
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        if slot == 10 {
            stm(ar, id).r_count -= 1;
            if st(ar, id).r_next_charge == 0 {
                let c = ar.skill_cooldown(id, 6000, None);
                stm(ar, id).r_next_charge = now + c;
            }
        }
        let (body, stopped) = prepare_displacement(ar, id, now, false, false);
        {
            let a = ar.am(id);
            a.position = if !stopped.is_empty() { body } else { start };
            a.motion = None;
        }
        let gen = ar.a(id).generation;
        let serial = {
            let s = stm(ar, id);
            s.serial += 1;
            s.ready = Some(Ready { serial: s.serial, slot, dest, power, generation: gen });
            s.serial
        };
        ar.qc(id, now + 100, "transformer_ready", json!({"cast": serial}));
        let mut packets = vec![self.cooldown(ar, id, slot, false), Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 1)], ..Default::default() }.packet()];
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}
