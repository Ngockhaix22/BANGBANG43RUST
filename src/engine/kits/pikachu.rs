//! Port of `server/pikachu_actions.py` (marks, mobile contact aura and the approved five-second Space).
//! kit: 10000047 Pikachu

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, P};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{expired, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 321100), (1, 321201), (2, 321301), (10, 321401)];
const MARKS: [i64; 4] = [321121, 321122, 321123, 321124];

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

struct Contact {
    serial: u64,
    power: Dec,
    previous: i64,
    end: i64,
    hits: Vec<(u32, u32)>,
}

struct Discharge {
    serial: u64,
    power: Dec,
    end: i64,
}

struct State {
    r_count: i64,
    r_next_charge: i64,
    ready: Option<Ready>,
    contact: Option<Contact>,
    discharge: Option<Discharge>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Pikachu;

impl Pikachu {
    fn mark(ar: &mut Arena, id: u32, target: u32, count: usize, now: i64, periodic: bool) -> Packets {
        let mut packets = Vec::new();
        for _ in 0..count {
            if !ar.a(target).alive() {
                break;
            }
            let stage = MARKS.iter().enumerate().filter(|(_, &t)| ar.has_buff(target, t, now)).map(|(i, _)| i + 1).max().unwrap_or(0);
            for t in MARKS {
                if ar.has_buff(target, t, now) {
                    packets.extend(ar.remove_buff(target, t, now, false));
                }
            }
            if stage < 4 {
                packets.extend(ar.b(id, MARKS[stage], now, Some(target)));
            } else {
                packets.extend(ar.b(id, 321111, now, Some(target)));
                let raw = ar.a(target).max_hp * dl(".1");
                packets.extend(ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, periodic, ..Default::default() }).0);
                for t in [321113, 321114, 321115] {
                    packets.extend(ar.b(id, t, now, Some(target)));
                }
            }
            packets.extend(ar.b(id, 321102, now, Some(target)));
        }
        packets
    }
}

impl Kit for Pikachu {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn bot_desired_range(&self, ar: &Arena, id: u32, _now: i64) -> Option<f64> {
        Some(if st(ar, id).discharge.is_some() || st(ar, id).contact.is_some() { 175.0 } else { 410.0_f64.min(ar.a(id).stat_i("nFireRange") as f64 - 36.0) })
    }
    fn bot_pikachu_contact(&self, ar: &Arena, id: u32) -> bool { st(ar,id).contact.is_some() }
    fn bot_pikachu_discharge(&self, ar: &Arena, id: u32) -> bool { st(ar,id).discharge.is_some() }
    fn bot_pikachu_r_count(&self, ar: &Arena, id: u32) -> i64 { st(ar,id).r_count }
    fn name(&self) -> &'static str {
        "PikachuActions"
    }
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(r.slot), start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { r_count: 2, r_next_charge: 0, ready: None, contact: None, discharge: None, serial: 0 })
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

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let next = st(ar, id).r_next_charge;
        if next != 0 && now >= next {
            while st(ar, id).r_count < 2 && now >= st(ar, id).r_next_charge {
                let cd = ar.skill_cooldown(id, 6000, None);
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

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, _now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(r) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(slot_id(r.slot)).done()));
        }
        if !ar.a(id).alive() {
            let s = stm(ar, id);
            s.contact = None;
            s.discharge = None;
        }
        packets
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.source_generation != ar.a(id).generation || !ar.a(id).alive() {
            return vec![];
        }
        if f.template == 321100 { Self::mark(ar, id, target, 1, now, false) } else { vec![] }
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "electric_ready" => {
                let ok = st(ar, id).ready.as_ref().map(|r| r.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() || st(ar, id).ready.as_ref().unwrap().generation != ar.a(id).generation {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let start = ar.a(id).position_at(now);
                if cast.slot == 10 {
                    return ar.shoot(id, 321401, start, cast.dest, now, cast.power * dl("1.55"), Shot { school: School::Energy, power: Some(cast.power), ..Default::default() });
                }
                let distance = dist(start, cast.dest);
                if distance == 0.0 {
                    return vec![];
                }
                let end = point_at(start, cast.dest, 360.0 / distance);
                let duration = ar.set_motion(id, start, end, 720, now, 3, false);
                let m1 = ar.a(id).motion.unwrap().1;
                ar.am(id).forced_until = now + duration;
                let serial = {
                    let s = stm(ar, id);
                    s.serial += 1;
                    s.contact = Some(Contact { serial: s.serial, power: cast.power, previous: now, end: now + 4000, hits: Vec::new() });
                    s.serial
                };
                ar.qc(id, now + 20, "electric_contact", json!({"contact": serial}));
                let mut packets = vec![Scene { moves: vec![move_event(m1, 720, 3, id)], skills: vec![ar.skill_ev(id, 321201, start, m1, 0, 0)], ..Default::default() }.packet()];
                for t in [321202, 321203, 321204, 321205, 321221] {
                    packets.extend(ar.b(id, t, now, None));
                }
                packets
            }
            "electric_contact" => {
                let ok = st(ar, id).contact.as_ref().map(|c| c.serial) == data["contact"].as_u64();
                if !ok || !ar.a(id).alive() {
                    return vec![];
                }
                let (previous, end_t) = {
                    let c = st(ar, id).contact.as_ref().unwrap();
                    (c.previous, c.end)
                };
                if now > end_t {
                    stm(ar, id).contact = None;
                    return vec![];
                }
                let (start, end) = (ar.a(id).position_at(previous), ar.a(id).position_at(now));
                let camp = ar.a(id).camp;
                let mut packets = Vec::new();
                for t in ar.ids() {
                    if !ar.has(t) {
                        continue;
                    }
                    let key = (t, ar.a(t).generation);
                    if !ar.a(t).alive() || ar.a(t).camp == camp || st(ar, id).contact.as_ref().map_or(false, |c| c.hits.contains(&key)) {
                        continue;
                    }
                    if ar.actor_contact(start, end, t, previous, now, 73.0).is_none() {
                        continue;
                    }
                    let power = {
                        let c = stm(ar, id).contact.as_mut().unwrap();
                        c.hits.push(key);
                        c.power
                    };
                    packets.extend(ar.damage(id, power * dl("1.85"), now, Dmg { target: Some(t), school: School::Energy, ..Default::default() }).0);
                    packets.extend(Self::mark(ar, id, t, 2, now, false));
                    packets.extend(ar.b(id, 321213, now, Some(t)));
                }
                if let Some(c) = stm(ar, id).contact.as_mut() {
                    c.previous = now;
                }
                if now < end_t {
                    ar.qc(id, (now + 20).min(end_t), kind, data.clone());
                } else {
                    stm(ar, id).contact = None;
                }
                packets
            }
            "electric_discharge" => {
                let ok = st(ar, id).discharge.as_ref().map(|d| d.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() {
                    return vec![];
                }
                let (power, end_t) = {
                    let d = st(ar, id).discharge.as_ref().unwrap();
                    (d.power, d.end)
                };
                let camp = ar.a(id).camp;
                let mut packets = Vec::new();
                for t in ar.ids() {
                    if !ar.has(t) {
                        continue;
                    }
                    if ar.a(t).alive() && ar.a(t).camp != camp && dist(ar.a(id).position_at(now), ar.a(t).position_at(now)) <= 240.0 {
                        packets.extend(ar.damage(id, power * dl(".75"), now, Dmg { target: Some(t), school: School::Energy, lifesteal: dl(".3"), periodic: true, ..Default::default() }).0);
                        packets.extend(Self::mark(ar, id, t, 1, now, true));
                    }
                }
                if now < end_t {
                    ar.qc(id, now + 500, kind, data.clone());
                } else {
                    stm(ar, id).discharge = None;
                }
                packets
            }
            _ => vec![],
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 321401 {
            return None;
        }
        let (previous, begin, finish) = (f.previous, f.begin, f.finish);
        let span = (finish - begin) as f64;
        let start = point_at(f.start, f.end, (previous - begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - begin) as f64 / span).min(1.0));
        let camp = ar.a(id).camp;
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for a in ar.actors.values() {
            let key = (a.id, a.generation);
            if a.alive() && a.camp != camp && !f.hits.contains(&key) {
                if let Some(h) = ar.actor_contact(start, end, a.id, previous, now, 36.0 + 48.0) {
                    contacts.push((h, a.id));
                }
            }
        }
        contacts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut packets = Vec::new();
        for (_, ident) in contacts {
            if ar.projectile_blocked(id, ident, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            let tg = ar.a(ident).generation;
            f.hits.insert((ident, tg));
            packets.extend(ar.damage(id, f.raw, now, Dmg { target: Some(ident), school: School::Energy, ..Default::default() }).0);
            packets.extend(ar.b(id, 321402, now, Some(ident)));
            if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                let next = st(ar, id).r_next_charge;
                if next != 0 {
                    stm(ar, id).r_next_charge = now.max(next - 1000);
                    packets.extend(ar.update(id, now));
                    packets.push(self.cooldown(ar, id, 10, false));
                }
                packets.extend(Self::mark(ar, id, ident, 1, now, false));
            }
        }
        if now >= finish {
            packets.push(expired(f.id));
            return Some(packets);
        }
        f.previous = now;
        ar.q(id, (now + 20).min(finish), Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if (slot != 2 && (!ar.geometry.inside(dest) || start == dest)) || (slot == 10 && st(ar, id).r_count == 0) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 25000,
            _ => 1000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets;
        if slot == 0 {
            packets = ar.shoot(id, 321100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() });
        } else if slot == 1 || slot == 10 {
            if slot == 10 {
                stm(ar, id).r_count -= 1;
                if st(ar, id).r_next_charge == 0 {
                    let c = ar.skill_cooldown(id, 6000, None);
                    stm(ar, id).r_next_charge = now + c;
                }
            }
            let gen = ar.a(id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(Ready { serial: s.serial, slot, dest, power, generation: gen });
                s.serial
            };
            ar.qc(id, now + 150, "electric_ready", json!({"cast": serial}));
            packets = vec![Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 1)], ..Default::default() }.packet()];
        } else {
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.discharge = Some(Discharge { serial: s.serial, power, end: now + 5000 });
                s.serial
            };
            ar.qc(id, now + 500, "electric_discharge", json!({"cast": serial}));
            packets = vec![Scene { skills: vec![ar.skill_ev(id, 321301, start, start, id, 0)], ..Default::default() }.packet()];
            for t in [321301, 321302, 321303, 321304] {
                packets.extend(ar.buff(id, t, now, None, Some(5000), None, false));
            }
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
