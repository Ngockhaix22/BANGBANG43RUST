//! Port of `server/mulan_actions.py` (`MulanActions`).
//! kit: 10000099 Mulan

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::bot::observable;
use super::super::geometry::{dist, P};
use super::super::melee::{aimed, in_strip, piercing_step, prepare_displacement};
use super::super::num::{dl, ds, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, move_event, props, skill_event};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const SLOTS: [(u8, u32); 4] = [(0, 374100), (1, 374201), (2, 374301), (10, 374401)];
const MARKS: [i64; 4] = [374111, 374112, 374113, 374114];
const E_BUFFS: [i64; 5] = [374204, 374205, 374206, 374207, 374211];
const CHARGE_BUFFS: [i64; 5] = [374311, 374312, 374313, 374314, 374315];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ChargeCast {
    serial: u64,
    begin: i64,
    dest: P,
    power: Dec,
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    slot: u8,
    end: i64,
    previous: i64,
    hits: HashSet<(u32, u32)>,
    swing_hits: [HashSet<(u32, u32)>; 3],
    power: Dec,
    generation: u32,
    direction: P,
    target: u32,
    second: bool,
}

#[derive(Clone)]
struct FieldState {
    serial: u64,
    id: u32,
    pos: P,
    power: Dec,
    generation: u32,
    end: i64,
    next_stack_at: i64,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ChargeCast>,
    dash: Option<DashCast>,
    fields: HashMap<u32, FieldState>,
    r_window_end: i64,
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

pub struct Mulan;

impl Mulan {
    fn mark(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let fake = Arc::new(HashMap::from([("nEffectType".to_string(), "49".to_string())]));
        let tk = ar.a(target).kit;
        if !ar.a(target).alive() || tk.reject_buff_mut(ar, target, &fake, id, now) {
            return vec![];
        }
        let mut count = 0usize;
        for (i, &t) in MARKS.iter().enumerate() {
            if ar.has_buff(target, t, now) && ar.a(target).buff_sources.get(&t) == Some(&id) {
                count = count.max(i + 1);
            }
        }
        let mut packets = Vec::new();
        for t in MARKS {
            packets.extend(ar.remove_buff(target, t, now, false));
        }
        if count < 4 {
            packets.extend(ar.buff(id, MARKS[count], now, Some(target), None, None, false));
            return packets;
        }
        let raw = ar.a(target).max_hp * dl(".08");
        packets.extend(ar.damage(id, raw, now, Dmg { target: Some(target), ..Default::default() }).0);
        packets.extend(ar.buff(id, 374122, now, Some(target), None, None, false));
        for t in [374123, 374124] {
            packets.extend(ar.buff(id, t, now, Some(target), Some(2000), None, false));
        }
        packets.extend(ar.buff(id, 374125, now, None, None, None, false));
        packets.extend(ar.buff(id, 374126, now, None, None, None, false));
        packets
    }

    fn hit(
        ar: &mut Arena,
        id: u32,
        target: u32,
        raw: Dec,
        generation: u32,
        now: i64,
        basic: bool,
        school: School,
        periodic: bool,
    ) -> Packets {
        let (mut packets, lost) = ar.damage(id, raw, now, Dmg { target: Some(target), basic, school, periodic, ..Default::default() });
        if lost && ar.a(id).alive() && ar.a(id).generation == generation {
            packets.extend(Self::mark(ar, id, target, now));
        }
        packets
    }

    fn basic_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        Self::hit(ar, id, target, f.raw, f.source_generation, now, true, School::Physical, false)
    }

    fn end_dash(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).dash = None;
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
        }
        let mut packets = Vec::new();
        for t in E_BUFFS.iter().copied().chain(std::iter::once(374431)) {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets
    }

    fn clear_charge(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for t in CHARGE_BUFFS {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.push(Mulan.cooldown(ar, id, 2, true));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn move_target(ar: &mut Arena, target: u32, dest: P, speed: i64, now: i64) -> Packets {
        if !ar.a(target).alive() || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let (start, mut packets) = prepare_displacement(ar, target, now, true, false);
        let duration = ar.set_motion(target, start, dest, speed, now, 1, false);
        ar.am(target).forced_until = now + duration;
        let m_end = ar.a(target).motion.map(|m| m.1).unwrap_or(dest);
        packets.push(Scene { moves: vec![move_event(m_end, speed, 1, target)], ..Default::default() }.packet());
        packets
    }

    fn swing(ar: &mut Arena, id: u32, target: u32, index: usize, now: i64) -> Packets {
        let key = (target, ar.a(target).generation);
        let Some((power, gen, already)) = st(ar, id).dash.as_ref().map(|d| (d.power, d.generation, d.swing_hits[index].contains(&key))) else {
            return vec![];
        };
        if already {
            return vec![];
        }
        if let Some(d) = stm(ar, id).dash.as_mut() {
            d.swing_hits[index].insert(key);
        }
        let mult = [dl("1.27"), dl("1.59"), dl("1.98")][index];
        let mut packets = Self::hit(ar, id, target, power * mult, gen, now, false, School::Physical, false);
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return packets;
        }
        packets.extend(ar.buff(id, 374213, now, Some(target), None, None, false));
        if index == 2 {
            let raw = ar.a(target).max_hp * dl(".03");
            packets.extend(ar.damage(id, raw, now, Dmg { target: Some(target), school: School::True, ..Default::default() }).0);
            packets.extend(ar.buff(id, 374233, now, Some(target), None, None, false));
        }
        packets
    }

    fn release(ar: &mut Arena, id: u32, serial: u64, now: i64) -> Packets {
        let Some(cast) = st(ar, id).ready.clone().filter(|r| r.serial == serial) else {
            return vec![];
        };
        if !ar.a(id).alive() {
            return vec![];
        }
        stm(ar, id).ready = None;
        let fraction = (((now - cast.begin) as f64) / 3000.0).clamp(0.0, 1.0);
        let length = 120.0 + 360.0 * fraction;
        let start = ar.a(id).position_at(now);
        let dest = cast.dest;
        let frac_dec = ds(&format!("{fraction}"));
        let power = cast.power * dl("2.23") * (Dec::ONE + frac_dec);
        let mut packets = Self::clear_charge(ar, id, now);
        packets.push(Packet::new(1583, W::default().u32(id).u32(374301).done()));
        packets.push(Scene { skills: vec![skill_event(374301, start, dest, 0, id, 0)], ..Default::default() }.packet());
        let gen = ar.a(id).generation;
        for target in ar.enemies(id, true) {
            if in_strip(ar.a(target).position_at(now), start, dest, length, 300.0) {
                packets.extend(Self::hit(ar, id, target, power, gen, now, false, School::Physical, false));
                if ar.pk.as_ref().map_or(false, |p| p.finished) {
                    return packets;
                }
                packets.extend(ar.buff(id, 374213, now, Some(target), None, None, false));
                let origin = ar.a(target).position_at(now);
                let dx = dest.0 - start.0;
                let dy = dest.1 - start.1;
                let push_dest = aimed(origin, (origin.0 + dx, origin.1 + dy), 120.0, true);
                packets.extend(Self::move_target(ar, target, push_dest, 360, now));
            }
        }
        packets
    }
}

impl Kit for Mulan {
    fn name(&self) -> &'static str { "MulanActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let mut skill = slot_id(slot);
        if slot == 2 && st(ar, id).ready.is_some() {
            skill = 374321;
        }
        if slot == 10 && st(ar, id).r_window_end > ar.clock() {
            skill = 374411;
        }
        let end = if matches!(skill, 374321 | 374411) {
            0
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64
        };
        let body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.ready = None;
        s.dash = None;
        s.r_window_end = 0;
        let mut packets = ar.buff(id, 374101, now, None, None, None, false);
        packets.extend(ar.buff(id, 374102, now, None, None, None, false));
        packets.push(self.cooldown(ar, id, 2, true));
        packets.push(self.cooldown(ar, id, 10, true));
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some() || st(ar, id).dash.is_some()
    }

    fn cc_immune(&self, ar: &Arena, id: u32, now: i64) -> bool {
        st(ar, id).ready.is_some()
            || st(ar, id).dash.is_some()
            || ar.has_buff(id, 374125, now)
            || ar.has_buff(id, 374414, now)
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        Some(piercing_step(ar, id, f, now, &Self::basic_hit, false, 36.0))
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if ar.a(id).alive() {
            return vec![];
        }
        let s = stm(ar, id);
        s.ready = None;
        s.r_window_end = 0;
        let mut packets = Self::end_dash(ar, id, now);
        packets.extend(Self::clear_charge(ar, id, now));
        packets.push(self.cooldown(ar, id, 10, true));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let end = st(ar, id).r_window_end;
        if end != 0 && now >= end {
            stm(ar, id).r_window_end = 0;
            vec![self.cooldown(ar, id, 10, true)]
        } else {
            vec![]
        }
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "mulan_release" => {
                let serial = data.as_u64().unwrap_or(0);
                Self::release(ar, id, serial, now)
            }
            "mulan_swing" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_u64().unwrap_or(0) as usize;
                if st(ar, id).dash.as_ref().map_or(true, |d| d.serial != serial) || !ar.a(id).alive() {
                    return vec![];
                }
                let mut packets = ar.buff(id, if index == 1 { 374222 } else { 374232 }, now, None, None, None, false);
                for target in ar.enemies(id, true) {
                    if dist(ar.a(id).position_at(now), ar.a(target).position_at(now)) <= 144.0 {
                        packets.extend(Self::swing(ar, id, target, index, now));
                        if ar.pk.as_ref().map_or(false, |p| p.finished) {
                            packets.extend(Self::end_dash(ar, id, now));
                            return packets;
                        }
                        let dest = ar.a(id).motion.map(|m| m.1).unwrap_or_else(|| ar.a(id).position_at(now));
                        packets.extend(Self::move_target(ar, target, dest, 240, now));
                    }
                }
                packets
            }
            "mulan_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone().filter(|d| d.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let mut packets = Vec::new();
                for target in ar.enemies(id, false) {
                    let key = (target, ar.a(target).generation);
                    if st(ar, id).dash.as_ref().map_or(true, |d| d.hits.contains(&key))
                        || ar.actor_contact(start, end, target, cast.previous, now, 36.0).is_none()
                    {
                        continue;
                    }
                    if let Some(d) = stm(ar, id).dash.as_mut() {
                        d.hits.insert(key);
                    }
                    if cast.slot == 1 {
                        packets.extend(Self::swing(ar, id, target, 0, now));
                        if ar.pk.as_ref().map_or(false, |p| p.finished) {
                            packets.extend(Self::end_dash(ar, id, now));
                            return packets;
                        }
                        let dest = ar.a(id).motion.map(|m| m.1).unwrap_or(end);
                        packets.extend(Self::move_target(ar, target, dest, 240, now));
                    } else {
                        packets.extend(Self::hit(ar, id, target, cast.power * dl("1.62"), cast.generation, now, false, School::Physical, false));
                        if ar.pk.as_ref().map_or(false, |p| p.finished) {
                            packets.extend(Self::end_dash(ar, id, now));
                            return packets;
                        }
                        let origin = ar.a(target).position_at(now);
                        let (dx, dy) = cast.direction;
                        let push_len = if target == cast.target { 360.0 } else { 180.0 };
                        let dest = aimed(origin, (origin.0 + dx, origin.1 + dy), push_len, true);
                        packets.extend(Self::move_target(ar, target, dest, 600, now));
                        packets.extend(ar.buff(id, 374434, now, Some(target), None, None, false));
                        packets.extend(ar.buff(id, 374435, now, Some(target), None, None, false));
                    }
                }
                let m_end = ar.a(id).motion.map(|m| m.3);
                let mut done = if cast.slot == 1 {
                    now >= cast.end
                } else {
                    m_end.map_or(true, |me| now >= me) || now >= cast.end
                };
                let mut new_end = cast.end;
                if done && cast.slot == 10 && !cast.second {
                    let (dx, dy) = cast.direction;
                    let extra_dest = aimed(end, (end.0 + dx, end.1 + dy), 168.0, true);
                    let duration = ar.set_motion(id, end, extra_dest, 720, now, 3, false);
                    new_end = now + duration;
                    ar.am(id).forced_until = new_end;
                    if let Some(d) = stm(ar, id).dash.as_mut() {
                        d.second = true;
                        d.end = new_end;
                    }
                    done = false;
                    let m1 = ar.a(id).motion.map(|m| m.1).unwrap_or(extra_dest);
                    packets.push(Scene { moves: vec![move_event(m1, 720, 3, id)], ..Default::default() }.packet());
                }
                if done {
                    packets.extend(Self::end_dash(ar, id, now));
                } else {
                    if let Some(d) = stm(ar, id).dash.as_mut() {
                        d.previous = now;
                    }
                    ar.qc(id, (now + 20).min(new_end), "mulan_dash", json!(serial));
                }
                packets
            }
            "mulan_sword_land" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let serial = data[1].as_u64().unwrap_or(0);
                let Some(mut field) = st(ar, id).fields.get(&ident).cloned().filter(|f| f.serial == serial) else {
                    return vec![];
                };
                stm(ar, id).fields.remove(&ident);
                let mut packets = ar.remove_object(ident, true);
                let (new_id, pkt) = ar.add_object(id, 374402, field.pos);
                field.id = new_id;
                field.end = now + 4000;
                field.next_stack_at = now + 1000;
                stm(ar, id).fields.insert(new_id, field.clone());
                packets.push(pkt);
                let mut hit = false;
                for target in ar.enemies(id, true) {
                    if dist(field.pos, ar.a(target).position_at(now)) <= 144.0 {
                        hit = true;
                        packets.extend(Self::hit(ar, id, target, field.power * dl("1.34"), field.generation, now, false, School::Physical, false));
                        packets.extend(ar.buff(id, 374404, now, Some(target), Some(2000), None, false));
                        packets.extend(ar.buff(id, 374405, now, Some(target), None, None, false));
                    }
                }
                if hit && ar.a(id).alive() && ar.a(id).generation == field.generation {
                    stm(ar, id).r_window_end = now + 2000;
                    packets.extend(ar.buff(id, 374406, now, None, None, None, false));
                    packets.push(self.cooldown(ar, id, 10, true));
                }
                ar.qc(id, now + 250, "mulan_field", json!([new_id, serial]));
                packets
            }
            "mulan_field" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let serial = data[1].as_u64().unwrap_or(0);
                let Some(field) = st(ar, id).fields.get(&ident).cloned().filter(|f| f.serial == serial) else {
                    return vec![];
                };
                let damage_tick = now >= field.next_stack_at;
                if damage_tick {
                    if let Some(f) = stm(ar, id).fields.get_mut(&ident) {
                        f.next_stack_at += 1000;
                    }
                }
                let mut packets = Vec::new();
                for target in ar.enemies(id, true) {
                    if dist(field.pos, ar.a(target).position_at(now)) <= 144.0 {
                        if damage_tick {
                            packets.extend(Self::hit(ar, id, target, field.power * dl(".67"), field.generation, now, false, School::Physical, true));
                        }
                        if now < field.end {
                            let count = if ar.has_buff(target, 374422, now)
                                && ar.a(target).buff_sources.get(&374422) == Some(&id)
                            {
                                ar.a(target).buff_stacks.get(&374422).copied().unwrap_or(0)
                            } else {
                                0
                            };
                            let stacks = (count + if damage_tick { 1 } else { 0 }).max(1).min(5);
                            let dur = 550.min(field.end - now);
                            packets.extend(ar.buff(id, 374422, now, Some(target), Some(dur), Some(stacks), false));
                        }
                    }
                }
                if now >= field.end {
                    stm(ar, id).fields.remove(&ident);
                    packets.extend(ar.remove_object(ident, true));
                } else {
                    ar.qc(id, (now + 250).min(field.end), "mulan_field", json!([ident, serial]));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, mut dest: P, _target_id: u32, now: i64) -> Packets {
        if let Some(serial) = st(ar, id).ready.as_ref().map(|r| r.serial) {
            if slot == 2 && ar.a(id).alive() {
                return Self::release(ar, id, serial, now);
            }
        }
        let second = slot == 10 && st(ar, id).r_window_end > now;
        if !matches!(slot, 0 | 1 | 2 | 10)
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || (!second && ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now)
        {
            return vec![];
        }
        if matches!(slot, 0 | 1 | 2) && start == dest {
            return vec![];
        }
        if slot == 10 && !second && (!ar.geometry.inside(dest) || dist(start, dest) > 480.0) {
            return vec![];
        }
        let mut target_id = 0u32;
        if second {
            let camp = ar.a(id).camp;
            let scouts: Vec<u32> = ar
                .ids()
                .into_iter()
                .filter(|&a| ar.a(a).alive() && ar.a(a).camp == camp && !ar.a(a).info.npc())
                .collect();
            let mut targets: Vec<(Dec, u32)> = ar
                .enemies(id, false)
                .into_iter()
                .filter_map(|t| {
                    if dist(start, ar.a(t).position_at(now)) <= 600.0
                        && ar.has_buff(t, 374405, now)
                        && ar.a(t).buff_sources.get(&374405) == Some(&id)
                        && scouts.iter().any(|&a| observable(ar, a, t, now))
                    {
                        Some((ar.a(t).hp, t))
                    } else {
                        None
                    }
                })
                .collect();
            if targets.is_empty() {
                return vec![];
            }
            targets.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            target_id = targets[0].1;
            dest = ar.a(target_id).position_at(now);
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let mut packets = Vec::new();
        if !second {
            let base = match slot {
                0 => ar.fire_interval(id, now),
                1 => 8000,
                2 => 20000,
                10 => 6000,
                _ => 0,
            };
            let cd = now + ar.skill_cooldown(id, base, Some(slot));
            ar.am(id).cooldowns.insert(slot, cd);
        }
        if slot == 0 {
            packets.extend(ar.shoot(id, 374100, start, dest, now, power, Shot { school: School::Physical, basic: true, ..Default::default() }));
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 2 {
            let (body_p, handoff) = prepare_displacement(ar, id, now, false, false);
            let body = if handoff.is_empty() { start } else { body_p };
            ar.am(id).position = body;
            ar.am(id).motion = None;
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ChargeCast { serial, begin: now, dest, power });
            for t in CHARGE_BUFFS {
                packets.extend(ar.buff(id, t, now, None, None, None, false));
            }
            ar.qc(id, now + 3000, "mulan_release", json!(serial));
            packets.push(self.cooldown(ar, id, 2, true));
            packets.push(Scene { skills: vec![skill_event(374301, start, dest, 0, id, 1)], ..Default::default() }.packet());
            packets.extend(ar.sync_speed(id, now));
            packets.extend(handoff);
            return packets;
        }
        if slot == 10 && !second {
            let (ident, pkt) = ar.add_object(id, 374401, dest);
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).fields.insert(
                ident,
                FieldState { serial, id: ident, pos: dest, power, generation: gen, end: 0, next_stack_at: 0 },
            );
            ar.qc(id, now + 500, "mulan_sword_land", json!([ident, serial]));
            return vec![pkt, self.cooldown(ar, id, 10, false)];
        }
        let direction = (dest.0 - start.0, dest.1 - start.1);
        let speed = if slot == 1 { 240 } else { 720 };
        let end = if slot == 1 { aimed(start, dest, 360.0, true) } else { dest };
        let duration = ar.set_motion(id, start, end, speed, now, 3, false);
        ar.am(id).forced_until = now + duration;
        let serial = next_serial(ar, id);
        let gen = ar.a(id).generation;
        stm(ar, id).dash = Some(DashCast {
            serial,
            slot,
            end: if slot == 1 { now + 1500 } else { now + duration },
            previous: now,
            hits: HashSet::new(),
            swing_hits: [HashSet::new(), HashSet::new(), HashSet::new()],
            power,
            generation: gen,
            direction,
            target: target_id,
            second: false,
        });
        if slot == 1 {
            packets.extend(ar.buff(id, 374203, now, None, None, None, false));
            for t in E_BUFFS {
                packets.extend(ar.buff(id, t, now, None, Some(1500), None, false));
            }
            for index in [1i64, 2] {
                ar.qc(id, now + 650 * index, "mulan_swing", json!([serial, index]));
            }
        } else {
            stm(ar, id).r_window_end = 0;
            packets.extend(ar.remove_buff(id, 374406, now, false));
            packets.push(self.cooldown(ar, id, 10, true));
            for t in [374412, 374413, 374414, 374431] {
                packets.extend(ar.buff(id, t, now, None, Some(2000), None, false));
            }
        }
        ar.qc(id, now + 20.min(duration), "mulan_dash", json!(serial));
        let m_end = ar.a(id).motion.map(|m| m.1).unwrap_or(end);
        packets.push(Scene { moves: vec![move_event(m_end, speed, 3, id)], ..Default::default() }.packet());
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
