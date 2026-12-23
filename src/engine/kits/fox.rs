//! Port of `server/fox_actions.py` (independent per-wave/per-target decay and finite foxfire).
//! kit: 10000086 Fox

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{expired, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 360100), (1, 360401), (2, 360701), (10, 360201)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

fn pow_dec(base: Dec, exp: u32) -> Dec {
    let mut r = Dec::ONE;
    for _ in 0..exp {
        r *= base;
    }
    r
}

struct Ready {
    serial: u64,
    dest: P,
    power: Dec,
    generation: u32,
}

struct Foxfire {
    serial: u64,
    left: i64,
    end: i64,
    generation: u32,
}

struct State {
    e_count: i64,
    space_count: i64,
    e_next_charge: i64,
    space_next_charge: i64,
    ready: Option<Ready>,
    foxfire: Option<Foxfire>,
    fire_count: i64,
    serial: u64,
    counts: HashMap<u64, HashMap<(u32, u32), u32>>,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Fox;

impl Fox {
    fn fire_visual(ar: &mut Arena, id: u32, now: i64, template: i64) -> Packets {
        let mut packets = Vec::new();
        for t in 360102..360113 {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        if template != 0 {
            packets.extend(ar.b(id, template, now, None));
        }
        packets
    }

    fn stack_fire(ar: &mut Arena, id: u32, now: i64, generation: u32) -> Packets {
        if !ar.a(id).alive() || generation != ar.a(id).generation || st(ar, id).foxfire.is_some() {
            return vec![];
        }
        let fc = st(ar, id).fire_count;
        if fc != 0 && !ar.has_buff(id, 360101 + fc, now) {
            stm(ar, id).fire_count = 0;
        }
        let next = {
            let s = stm(ar, id);
            s.fire_count += 1;
            s.fire_count
        };
        let packets = Self::fire_visual(ar, id, now, 360101 + next);
        if next == 5 {
            let gen = ar.a(id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.foxfire = Some(Foxfire { serial: s.serial, left: 5, end: now + 10000, generation: gen });
                s.fire_count = 0;
                s.serial
            };
            ar.qc(id, now + 400, "fox_fire", json!({"cast": serial}));
        }
        packets
    }

    fn blink_hit(ar: &mut Arena, id: u32, pos: P, power: Dec, generation: u32, now: i64) -> Packets {
        let camp = ar.a(id).camp;
        let mut packets = Vec::new();
        for t in ar.ids() {
            if !ar.has(t) || !ar.a(t).alive() || ar.a(t).camp == camp || dist(pos, ar.a(t).position_at(now)) > 168.0 {
                continue;
            }
            let repeat = ar.has_buff(t, 360302, now) && ar.a(t).buff_sources.get(&360302) == Some(&id);
            packets.extend(ar.damage(id, power, now, Dmg { target: Some(t), school: School::Energy, ..Default::default() }).0);
            packets.extend(ar.b(id, 360302, now, Some(t)));
            if repeat {
                packets.extend(ar.b(id, 360311, now, Some(t)));
            }
            packets.extend(Self::stack_fire(ar, id, now, generation));
        }
        packets
    }
}

impl Kit for Fox {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge, &mut s.space_next_charge]
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn bot_e_next_charge(&self, ar: &Arena, id: u32) -> Option<i64> {
        Some(st(ar, id).e_next_charge)
    }
    fn name(&self) -> &'static str {
        "FoxActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(2), start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State {
            e_count: 3,
            space_count: 3,
            e_next_charge: 0,
            space_next_charge: 0,
            ready: None,
            foxfire: None,
            fire_count: 0,
            serial: 0,
            counts: HashMap::new(),
        })
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1) || slot == Some(2)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let (count, charge) = match slot {
            1 => (s.e_count as i8, s.e_next_charge.max(0) as u64),
            2 => (s.space_count as i8, s.space_next_charge.max(0) as u64),
            _ => (-1, 0),
        };
        let mut b = props(slot_id(slot), slot, count, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, charge);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.foxfire = None;
        s.fire_count = 0;
        ar.b(id, 360101, now, None)
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(360701).done()));
        }
        if !ar.a(id).alive() {
            let s = stm(ar, id);
            s.foxfire = None;
            s.fire_count = 0;
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = if st(ar, id).ready.is_some() && ar.skill_sealed(id, 2, now) { self.interrupt(ar, id, now, false) } else { vec![] };
        loop {
            let next = st(ar, id).e_next_charge;
            if next == 0 || next > now {
                break;
            }
            let count = (st(ar, id).e_count + 1).min(3);
            stm(ar, id).e_count = count;
            let n = if count < 3 { next + ar.skill_cooldown(id, 6000, None) } else { 0 };
            stm(ar, id).e_next_charge = n;
            packets.push(self.cooldown(ar, id, 1, false));
        }
        loop {
            let next = st(ar, id).space_next_charge;
            if next == 0 || next > now {
                break;
            }
            let count = (st(ar, id).space_count + 1).min(3);
            stm(ar, id).space_count = count;
            let n = if count < 3 { next + ar.skill_cooldown(id, 6000, None) } else { 0 };
            stm(ar, id).space_next_charge = n;
            packets.push(self.cooldown(ar, id, 2, false));
        }
        packets
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template == 360201 {
            let mut p = ar.b(id, 360202, now, Some(target));
            p.extend(ar.b(id, 360203, now, Some(target)));
            p.extend(Self::stack_fire(ar, id, now, f.source_generation));
            return p;
        }
        if f.template == 360601 {
            let serial = f.context["cast"].as_u64().unwrap_or(0);
            let key = (target, ar.a(target).generation);
            let count = {
                let map = stm(ar, id).counts.entry(serial).or_default();
                let c = map.get(&key).copied().unwrap_or(0);
                map.insert(key, c + 1);
                c
            };
            let mut packets = ar.damage(id, f.power * pow_dec(dl(".8"), count), now, Dmg { target: Some(target), school: School::Energy, ..Default::default() }).0;
            if ar.a(id).alive() && f.source_generation == ar.a(id).generation && !ar.a(target).info.npc() {
                packets.extend(ar.restore_hp(id, f.power * dl(".5"), now));
            }
            return packets;
        }
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 360401 {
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
        let serial = f.context["cast"].as_u64().unwrap_or(0);
        let mut packets = Vec::new();
        for (_, t, key) in contacts {
            if ar.projectile_blocked(id, t, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            let count = {
                let map = stm(ar, id).counts.entry(serial).or_default();
                let c = map.get(&key).copied().unwrap_or(0);
                map.insert(key, c + 1);
                c
            };
            let raw = f.raw * pow_dec(dl(".75"), f.hits.len() as u32 + count);
            f.hits.insert(key);
            packets.extend(ar.damage(id, raw, now, Dmg { target: Some(t), school: School::Energy, ..Default::default() }).0);
            if ar.a(id).alive() && f.source_generation == ar.a(id).generation {
                let next = st(ar, id).e_next_charge;
                if next != 0 {
                    stm(ar, id).e_next_charge = now.max(next - 300);
                    packets.push(self.cooldown(ar, id, 1, false));
                }
                packets.extend(Self::stack_fire(ar, id, now, f.source_generation));
            }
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
            "fox_fire" => {
                let serial = data["cast"].as_u64().unwrap_or(0);
                let ok = st(ar, id).foxfire.as_ref().map(|f| f.serial) == Some(serial);
                if !ok || !ar.a(id).alive() || st(ar, id).foxfire.as_ref().unwrap().generation != ar.a(id).generation {
                    return vec![];
                }
                let end = st(ar, id).foxfire.as_ref().unwrap().end;
                if now >= end {
                    stm(ar, id).foxfire = None;
                    return Self::fire_visual(ar, id, now, 0);
                }
                let start = ar.a(id).position_at(now);
                let camp = ar.a(id).camp;
                let best = ar
                    .actors
                    .values()
                    .filter(|a| a.alive() && a.camp != camp && !ar.is_untargetable(a.id) && !a.info.npc() && dist(start, a.position_at(now)) <= 480.0 && team_visible(ar, id, a.id, now))
                    .min_by(|x, y| (dist(start, x.position_at(now)), x.id).partial_cmp(&(dist(start, y.position_at(now)), y.id)).unwrap())
                    .map(|a| a.id);
                let mut packets = Vec::new();
                if let Some(target) = best {
                    let power = ar.combat_stat(id, "iEgAtk", now);
                    let tp = ar.a(target).position_at(now);
                    packets.extend(ar.shoot(
                        id,
                        360601,
                        start,
                        tp,
                        now,
                        Dec::ZERO,
                        Shot { school: School::Energy, target: Some(target), proc_: true, through_walls: true, power: Some(power), context: json!({"cast": serial}), ..Default::default() },
                    ));
                    let left = {
                        let ff = stm(ar, id).foxfire.as_mut().unwrap();
                        ff.left -= 1;
                        ff.left
                    };
                    packets.extend(Self::fire_visual(ar, id, now, if left != 0 { 360113 - left } else { 0 }));
                }
                if st(ar, id).foxfire.as_ref().map_or(false, |ff| ff.left > 0) {
                    ar.qc(id, (now + 400).min(end), kind, data.clone());
                } else {
                    stm(ar, id).foxfire = None;
                }
                packets
            }
            "fox_blink" => {
                if st(ar, id).ready.as_ref().map(|r| r.serial) != data["cast"].as_u64() || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let start = ar.a(id).position_at(now);
                let dest = ar.blink_destination(id, start, cast.dest);
                {
                    let a = ar.am(id);
                    a.position = dest;
                    a.motion = None;
                }
                let mut packets = vec![Scene { moves: vec![move_event(dest, 0, 5, id)], skills: vec![ar.skill_ev(id, 360701, start, dest, 0, 0)], ..Default::default() }.packet()];
                packets.extend(Self::blink_hit(ar, id, dest, cast.power, cast.generation, now));
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target_id: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if matches!(slot, 0 | 1 | 2) && (start == dest || !ar.geometry.inside(dest)) {
            return vec![];
        }
        if (slot == 1 && st(ar, id).e_count == 0) || (slot == 2 && st(ar, id).space_count == 0) {
            return vec![];
        }
        if slot == 10 {
            let camp = ar.a(id).camp;
            if !ar.has(target_id)
                || !ar.a(target_id).alive()
                || ar.a(target_id).camp == camp
                || ar.is_untargetable(target_id)
                || dist(start, ar.a(target_id).position_at(now)) > 480.0
                || !team_visible(ar, id, target_id, now)
            {
                return vec![];
            }
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 1500,
            2 => 1500,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut p = ar.shoot(id, 360100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() });
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        if slot == 10 {
            let tp = ar.a(target_id).position_at(now);
            let mut p = ar.shoot(id, 360201, start, tp, now, power * dl("1.56"), Shot { school: School::Energy, target: Some(target_id), through_walls: true, ..Default::default() });
            p.push(self.cooldown(ar, id, 10, false));
            return p;
        }
        if slot == 1 {
            stm(ar, id).e_count -= 1;
            if st(ar, id).e_next_charge == 0 {
                let c = ar.skill_cooldown(id, 6000, None);
                stm(ar, id).e_next_charge = now + c;
            }
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.serial
            };
            let theta = (dest.1 - start.1).atan2(dest.0 - start.0);
            let mut packets = vec![self.cooldown(ar, id, 1, false)];
            let ctx = json!({"cast": serial});
            for angle in [-15.0f64, 0.0, 15.0] {
                let rad = theta + angle.to_radians();
                let endpoint = (start.0 + pyround(600.0 * rad.cos()) as f64, start.1 + pyround(600.0 * rad.sin()) as f64);
                packets.extend(ar.shoot(id, 360401, start, endpoint, now, power * dl("1.65"), Shot { school: School::Energy, through_walls: true, context: ctx.clone(), ..Default::default() }));
            }
            return packets;
        }
        stm(ar, id).space_count -= 1;
        if st(ar, id).space_next_charge == 0 {
            let c = ar.skill_cooldown(id, 6000, None);
            stm(ar, id).space_next_charge = now + c;
        }
        let dest = point_at(start, dest, (336.0 / dist(start, dest)).min(1.0));
        {
            let a = ar.am(id);
            a.position = start;
            a.motion = None;
        }
        let gen = ar.a(id).generation;
        let serial = {
            let s = stm(ar, id);
            s.serial += 1;
            s.ready = Some(Ready { serial: s.serial, dest, power, generation: gen });
            s.serial
        };
        let (ident, packet) = ar.add_object(id, 360303, start);
        ar.q(id, now + 800, Kind::ObjectExpire(ident));
        ar.qc(id, now + 50, "fox_blink", json!({"cast": serial}));
        let mut packets = vec![self.cooldown(ar, id, 2, false), packet, Scene { skills: vec![ar.skill_ev(id, 360701, start, dest, 0, 1)], ..Default::default() }.packet()];
        packets.extend(Self::blink_hit(ar, id, start, power, gen, now));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}
