//! Port of `server/captain_actions.py`.
//! kit: 10000031 Captain

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::num::{dl, ds, quantize, to_f64, Dec};
use super::super::protocol::{expired, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 323100), (1, 323201), (2, 323301), (10, 323401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

/// Iteration order of a CPython set built from two small non-negative ints `{a, b}`
/// (8-slot table, hash(n) == n).
pub fn py_pair_set(a: u32, b: u32) -> Vec<u32> {
    if a == b {
        return vec![a];
    }
    let mut table = [None::<u32>; 8];
    for v in [a, b] {
        let mut i = (v & 7) as usize;
        let mut perturb = v as u64;
        while table[i].is_some() {
            perturb >>= 5;
            i = ((i as u64 * 5 + 1 + perturb) & 7) as usize;
        }
        table[i] = Some(v);
    }
    table.iter().flatten().copied().collect()
}

struct Ready {
    dest: P,
    serial: u64,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    e_count: i64,
    e_next_charge: i64,
    ready: Option<Ready>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Captain;

impl Captain {
    fn allies(ar: &Arena, id: u32, now: i64, radius: f64) -> Vec<u32> {
        let me = ar.a(id);
        let pos = me.position_at(now);
        ar.actors
            .values()
            .filter(|a| {
                a.alive()
                    && a.camp == me.camp
                    && !a.info.flag("map_object")
                    && !a.info.flag("cow_object")
                    && !a.info.flag("totem")
                    && dist(pos, a.position_at(now)) <= radius
            })
            .map(|a| a.id)
            .collect()
    }

    fn inspire(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for t in Self::allies(ar, id, now, 480.0) {
            for tpl in [323121, 323122] {
                packets.extend(ar.buff(id, tpl, now, Some(t), None, None, true));
            }
        }
        packets
    }
}

impl Kit for Captain {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn bot_e_next_charge(&self, ar: &Arena, id: u32) -> Option<i64> {
        Some(st(ar, id).e_next_charge)
    }
    fn name(&self) -> &'static str {
        "CaptainActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        // battle_persistence.resume_packets: ready.dest is the original cast position.
        let Some(ready) = &st(ar, id).ready else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(2), start, ready.dest, 0, 1)], ..Default::default() }.packet()]
    }

    // battle_levels.cooldown: e_next_charge scales the refill, not the use interval.
    fn charged_slot(&self, slot: Option<u8>) -> bool { slot == Some(1) }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { e_count: 2, ..Default::default() })
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let mut b = props(slot_id(slot), slot, if slot == 1 { s.e_count as i8 } else { -1 }, end, if slot == 1 { s.e_next_charge.max(0) as u64 } else { 0 });
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let gen = ar.a(id).generation;
        ar.qc(id, now, "command_aura", json!({"generation": gen}));
        ar.b(id, 323101, now, None)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if st(ar, id).ready.is_none() {
            return vec![];
        }
        stm(ar, id).ready = None;
        let cd = ar.skill_cooldown(id, 10000, Some(2));
        ar.am(id).cooldowns.insert(2, now + cd);
        vec![Packet::new(1583, W::default().u32(id).u32(323301).done()), self.cooldown(ar, id, 2, false)]
    }

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let next = st(ar, id).e_next_charge;
        if next == 0 || now < next {
            return vec![];
        }
        while st(ar, id).e_count < 2 && now >= st(ar, id).e_next_charge {
            let add = ar.skill_cooldown(id, 8000, None);
            let s = stm(ar, id);
            s.e_count += 1;
            s.e_next_charge += add;
        }
        if st(ar, id).e_count == 2 {
            stm(ar, id).e_next_charge = 0;
        }
        vec![self.cooldown(ar, id, 1, false)]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "command_aura" => {
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 1000, kind, data.clone());
                let mut packets = Vec::new();
                for t in Self::allies(ar, id, now, 480.0) {
                    for tpl in [323102, 323103, 323104] {
                        packets.extend(ar.buff(id, tpl, now, Some(t), None, None, true));
                    }
                }
                packets
            }
            "courage" => {
                let ok = st(ar, id).ready.as_ref().map(|r| r.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() || st(ar, id).ready.as_ref().unwrap().generation != ar.a(id).generation {
                    return vec![];
                }
                let power = stm(ar, id).ready.take().unwrap().power;
                let start = ar.a(id).position_at(now);
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, 323301, start, start, id, 0)], ..Default::default() }.packet()];
                for t in Self::allies(ar, id, now, 360.0) {
                    let prev = ar.a(t).buff_versions.get(&323301).copied();
                    packets.extend(ar.add_shield(t, 323301, power * dl("7.2"), now, None, None));
                    let version = ar.a(t).buff_versions.get(&323301).copied();
                    if version == prev {
                        continue;
                    }
                    for tpl in [323302, 323303] {
                        packets.extend(ar.b(id, tpl, now, Some(t)));
                    }
                    let gen = ar.a(t).generation;
                    for offset in (500..=5000).step_by(500) {
                        ar.qc(id, now + offset, "shield_decay", json!({"target": t, "generation": gen, "version": version, "amount": (power * dl(".72")).to_string()}));
                    }
                }
                packets
            }
            "shield_decay" => {
                let t = data["target"].as_u64().unwrap_or(0) as u32;
                if !ar.has(t) || !ar.a(t).alive() || data["generation"].as_u64() != Some(ar.a(t).generation as u64) || data["version"].as_i64() != ar.a(t).buff_versions.get(&323301).copied() {
                    return vec![];
                }
                let Some(idx) = ar.a(t).shields.iter().position(|s| s.id == "323301") else { return vec![] };
                let amount = ds(data["amount"].as_str().unwrap_or("0"));
                let remaining = quantize(Dec::ZERO.max(ar.a(t).shields[idx].remaining - amount));
                if remaining == Dec::ZERO {
                    let mut p = ar.remove_buff(t, 323301, now, false);
                    p.push(ar.shield_packet(t, now));
                    return p;
                }
                ar.am(t).shields[idx].remaining = remaining;
                let mut p = vec![ar.shield_packet(t, now)];
                p.extend(ar.sync_speed(t, now));
                p
            }
            _ => vec![],
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 323201 && f.template != 323211 {
            return None;
        }
        let previous = f.previous;
        let returning = f.template == 323211;
        let mut packets = Vec::new();
        let (start, end, reached);
        if returning {
            if !ar.a(id).alive() || ar.a(id).generation != f.source_generation {
                return Some(vec![expired(f.id)]);
            }
            start = f.pos;
            let dest = ar.a(id).position_at(now);
            let distance = dist(start, dest);
            end = point_at(start, dest, (f.speed as f64 * (now - previous) as f64 / 1000.0 / distance.max(1.0)).min(1.0));
            if dest != f.end {
                packets.push(Packet::new(
                    1562,
                    W::default().u32(f.id).i16(pyround(start.0) as i16).i16(pyround(start.1) as i16).i16(pyround(dest.0) as i16).i16(pyround(dest.1) as i16).done(),
                ));
                f.end = dest;
            }
            reached = dist(end, dest) < 1.0;
        } else {
            let span = (f.finish - f.begin) as f64;
            start = point_at(f.start, f.end, (previous - f.begin) as f64 / span);
            end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
            reached = now >= f.finish;
        }
        let camp = ar.a(id).camp;
        for t in ar.ids() {
            if !ar.has(t) {
                continue;
            }
            let key = (t, ar.a(t).generation);
            if !ar.a(t).alive() || ar.a(t).camp == camp || f.hits.contains(&key) {
                continue;
            }
            if ar.actor_contact(start, end, t, previous, now, 72.0).is_none() {
                continue;
            }
            if ar.projectile_blocked(id, t, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            f.hits.insert(key);
            packets.extend(ar.damage(id, f.raw, now, Dmg::to(t)).0);
            packets.extend(ar.b(id, if returning { 323212 } else { 323202 }, now, Some(t)));
            if returning && st(ar, id).e_next_charge != 0 {
                let n = st(ar, id).e_next_charge;
                stm(ar, id).e_next_charge = now.max(n - 1200);
                packets.extend(ar.update(id, now));
                packets.push(self.cooldown(ar, id, 1, false));
            }
        }
        f.pos = end;
        if reached {
            packets.push(expired(f.id));
            if !returning && ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                let position = (pyround(end.0) as f64, pyround(end.1) as f64);
                let speed = pyround(800.0 * to_f64(Dec::ONE + ar.attr_bonus(id, &[37], now)));
                let dest = ar.a(id).position_at(now);
                let duration = ((dist(position, dest) * 1000.0 / speed as f64).ceil() as i64).max(1);
                let mut ret = f.clone();
                ret.id = ar.new_id(2);
                ret.template = 323211;
                ret.start = position;
                ret.end = dest;
                ret.pos = position;
                ret.begin = now;
                ret.previous = now;
                ret.finish = now + duration;
                ret.speed = speed;
                ret.target = Some(id);
                ret.target_generation = Some(ar.a(id).generation);
                ret.raw = f.power * dl("1.59");
                ret.hits.clear();
                packets.push(
                    Scene {
                        fires: vec![W::default()
                            .u32(ret.id)
                            .u32(id)
                            .i16(position.0 as i16)
                            .i16(position.1 as i16)
                            .i16(dest.0 as i16)
                            .i16(dest.1 as i16)
                            .i16(speed as i16)
                            .u32(323211)
                            .done()],
                        ..Default::default()
                    }
                    .packet(),
                );
                ar.q(id, now + duration.min(20), Kind::Flight(Box::new(ret)));
            }
            return Some(packets);
        }
        f.previous = now;
        if returning {
            let me = ar.a(id).position_at(now);
            f.finish = now + ((dist(end, me) * 1000.0 / f.speed as f64).ceil() as i64).max(1);
        }
        let due = (now + 20).min(f.finish);
        ar.q(id, due, Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if ((slot == 0 || slot == 1) && (start == dest || !ar.geometry.inside(dest))) || (slot == 1 && st(ar, id).e_count == 0) {
            return vec![];
        }
        let camp = ar.a(id).camp;
        if slot == 10 && (!ar.has(target) || !ar.a(target).alive() || ar.a(target).camp != camp || dist(start, ar.a(target).position_at(now)) > 600.0) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 4000,
            2 => 30000,
            _ => 6000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = if slot != 0 { Self::inspire(ar, id, now) } else { vec![] };
        if slot == 0 || slot == 1 {
            if slot == 1 {
                stm(ar, id).e_count -= 1;
                if st(ar, id).e_next_charge == 0 {
                    let c = ar.skill_cooldown(id, 8000, None);
                    stm(ar, id).e_next_charge = now + c;
                }
            }
            let raw = power * if slot != 0 { dl(".76") } else { Dec::ONE };
            packets.extend(ar.shoot(id, slot_id(slot) as i64, start, dest, now, raw, Shot { basic: slot == 0, power: Some(power), ..Default::default() }));
        } else if slot == 10 {
            let tp = ar.a(target).position_at(now);
            packets.push(Scene { skills: vec![ar.skill_ev(id, 323401, start, tp, target, 0)], ..Default::default() }.packet());
            for ally in py_pair_set(id, target) {
                for tpl in [323401, 323402] {
                    packets.extend(ar.buff(id, tpl, now, Some(ally), Some(1250), None, false));
                }
            }
        } else {
            let gen = ar.a(id).generation;
            let s = stm(ar, id);
            s.serial += 1;
            let serial = s.serial;
            s.ready = Some(Ready { dest: start, serial, power, generation: gen });
            ar.qc(id, now + 500, "courage", json!({"cast": serial}));
            packets.push(Scene { skills: vec![ar.skill_ev(id, 323301, start, start, id, 1)], ..Default::default() }.packet());
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
