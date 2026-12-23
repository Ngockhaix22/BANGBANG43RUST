//! Port of `server/elsa_actions.py`.
//! kit: 10000106 Elsa

use super::super::arena::{Actor, Arena, Dmg, Ev, Kind, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, P};
use super::super::melee::{aimed, in_cone, prepare_displacement};
use super::super::num::{dl, quantize, Dec, HitResult, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 381100), (1, 381201), (2, 381301), (10, 381401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Cast {
    pos: P,
    dest: P,
    power: Dec,
    begin: i64,
    generation: u32,
    id: u32,
}

#[derive(Default)]
struct State {
    ready: Option<u64>,
    channel: Option<u64>,
    casts: HashMap<u64, Cast>,
    serial: u64,
    r_count: i64,
    r_next_charge: i64,
    hit_caps: HashMap<(u32, u64), Dec>,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

fn effect_mask(template: i64) -> (i64, i64) {
    buff(template).map(|r| (r.i("nEffectType"), r.s("fEffectValB").parse::<i64>().unwrap_or(0))).unwrap_or((0, 0))
}

fn silences_space(template: i64) -> bool {
    let (effect, mask) = effect_mask(template);
    (effect == 35 || effect == 66) && (mask == 0 || mask & 4 != 0)
}

pub struct Elsa;

impl Elsa {
    fn mark(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let mut p = Vec::new();
        for t in 381111..381117 {
            p.extend(ar.buff(id, t, now, Some(target), Some(2000), None, false));
        }
        p
    }

    fn hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, now: i64) -> Packets {
        let marked = ar.has_buff(target, 381114, now) && ar.a(target).buff_sources.get(&381114) == Some(&id);
        let raw = raw * if marked { dl("1.5") } else { Dec::ONE };
        let (mut packets, lost) = ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, ..Default::default() });
        if lost {
            packets.extend(Self::mark(ar, id, target, now));
            if marked && ar.rng.random() < 0.25 {
                packets.extend(ar.b(id, 381131, now, Some(target)));
                if ar.has_buff(target, 381131, now) {
                    packets.extend(ar.buff(id, 381132, now, Some(target), Some(500), None, false));
                }
            }
        }
        packets
    }

    fn do_interrupt(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(381201).done()));
        }
        if let Some(key) = st(ar, id).channel {
            let obj = st(ar, id).casts[&key].id;
            packets.extend(ar.remove_object(obj, false));
            stm(ar, id).channel = None;
            packets.push(Packet::new(1583, W::default().u32(id).u32(381301).done()));
            for t in [381303, 381305, 381306, 381307, 381308] {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
            packets.push(Elsa.cooldown(ar, id, 2, true));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn busy(ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some() || st(ar, id).channel.is_some()
    }
}

impl Kit for Elsa {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn bot_is_channel(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).channel.is_some()
    }
    fn name(&self) -> &'static str {
        "ElsaActions"
    }
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        let s = st(ar, id);
        s.channel.is_some() || s.ready.is_some()
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { r_count: 2, ..Default::default() })
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let chan = if slot == 2 { s.channel.map(|k| &s.casts[&k]) } else { None };
        let skill = if chan.is_some() { 381501 } else { slot_id(slot) };
        let end = match chan {
            Some(c) => c.begin + 1000,
            None => ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0),
        };
        let body = props(skill, slot, if slot == 10 { s.r_count as i8 } else { -1 }, end.max(0) as u64, if slot == 10 { s.r_next_charge.max(0) as u64 } else { 0 });
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            let mut b = body;
            b.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, b)
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.ready = None;
            s.channel = None;
            s.hit_caps.clear();
        }
        let mut packets = vec![self.cooldown(ar, id, 2, true)];
        for t in 381101..381106 {
            packets.extend(ar.b(id, t, now, None));
        }
        packets
    }

    fn limit_hit(&self, ar: &mut Arena, id: u32, key: (u32, u64), amount: Dec, _now: i64) -> Dec {
        let cap = quantize(ar.a(id).max_hp * dl(".15"));
        let s = stm(ar, id);
        let remaining = *s.hit_caps.get(&key).unwrap_or(&cap);
        let allowed = amount.min(remaining);
        s.hit_caps.insert(key, remaining - allowed);
        allowed
    }

    fn on_skill_damage(&self, ar: &mut Arena, id: u32, source: u32, hit: &HitResult, now: i64) -> Packets {
        if !ar.a(id).alive() || hit.hp_loss <= Dec::ZERO {
            return vec![];
        }
        let mut p = Elsa::mark(ar, id, source, now);
        p.extend(ar.b(id, 381121, now, None));
        p.extend(ar.b(id, 381122, now, None));
        p
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if Elsa::busy(ar, id) { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        Elsa::busy(ar, id)
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        Elsa::do_interrupt(ar, id, now)
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let (effect, mask) = effect_mask(template);
        let blocked = (st(ar, id).ready.is_some() && (mask == 0 || mask & 2 != 0)) || (st(ar, id).channel.is_some() && (mask == 0 || mask & 4 != 0));
        if (effect == 35 || effect == 66) && blocked { Elsa::do_interrupt(ar, id, now) } else { vec![] }
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        while st(ar, id).r_next_charge != 0 && st(ar, id).r_next_charge <= now {
            let add = ar.skill_cooldown(id, 8000, None);
            let s = stm(ar, id);
            s.r_count = (s.r_count + 1).min(2);
            s.r_next_charge = if s.r_count < 2 { s.r_next_charge + add } else { 0 };
            packets.push(self.cooldown(ar, id, 10, false));
        }
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 1, now) {
            packets.extend(Elsa::do_interrupt(ar, id, now));
        }
        if st(ar, id).channel.is_some()
            && ar.active_buffs.iter().any(|((owner, template), (_, end))| *owner == id && *end > now && *template != 381305 && *template != 381308 && silences_space(*template))
        {
            packets.extend(Elsa::do_interrupt(ar, id, now));
        }
        let live: HashSet<Option<(u32, u64)>> = ar
            .pending
            .iter()
            .filter_map(|e| match &e.ev {
                Ev::Actor(_, Kind::Flight(f)) => Some(f.context_key()),
                _ => None,
            })
            .collect();
        stm(ar, id).hit_caps.retain(|k, _| live.contains(&Some(*k)));
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        let key = data["cast"].as_u64().unwrap_or(0);
        match kind {
            "elsa_e" => {
                if st(ar, id).ready != Some(key) || !ar.a(id).alive() || st(ar, id).casts[&key].generation != ar.a(id).generation {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let (cdest, power) = (st(ar, id).casts[&key].dest, st(ar, id).casts[&key].power);
                let start = ar.a(id).position_at(now);
                let mut packets = ar.sync_speed(id, now);
                packets.push(Scene { skills: vec![ar.skill_ev(id, 381201, start, cdest, 0, 0)], ..Default::default() }.packet());
                for t in ar.enemies(id, true) {
                    if !in_cone(ar.a(t).position_at(now), start, cdest, 360.0, 60.0) {
                        continue;
                    }
                    packets.extend(Elsa::hit(ar, id, t, power * dl("1.88"), now));
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        return packets;
                    }
                    if ar.a(t).alive() {
                        let pos = ar.a(t).position_at(now);
                        let dest = aimed(start, pos, dist(start, pos) + 216.0, true);
                        if !ar.cc_immune(t, now, false) {
                            ar.set_motion(t, pos, dest, 480, now, 1, false);
                            let m = ar.a(t).motion.unwrap();
                            ar.am(t).forced_until = m.3;
                            packets.push(Scene { moves: vec![move_event(m.1, 480, 1, t)], ..Default::default() }.packet());
                        }
                        packets.extend(ar.b(id, 381203, now, Some(t)));
                        packets.extend(ar.b(id, 381204, now, Some(t)));
                    }
                }
                packets
            }
            "elsa_ring" => {
                // Kit state (`casts`) is not part of a match checkpoint while the queued event is,
                // so after a server restart the cast can be gone: skip instead of panicking the room.
                let Some((obj, pos, power)) = st(ar, id).casts.get(&key).map(|c| (c.id, c.pos, c.power)) else {
                    return vec![];
                };
                let mut packets = ar.remove_object(obj, false);
                let (ident, packet) = ar.add_object(id, 381403, pos);
                packets.push(packet);
                ar.q(id, now + 1000, Kind::ObjectExpire(ident));
                for t in ar.enemies(id, true) {
                    let distance = dist(pos, ar.a(t).position_at(now));
                    if distance > 168.0 {
                        continue;
                    }
                    if distance > 72.0 {
                        packets.extend(ar.b(id, 381412, now, Some(t)));
                    }
                    packets.extend(Elsa::hit(ar, id, t, power * dl("2.37"), now));
                    if distance > 72.0 && ar.has_buff(t, 381412, now) {
                        packets.extend(ar.b(id, 381415, now, Some(t)));
                    }
                }
                packets
            }
            "elsa_wave" => {
                if st(ar, id).channel != Some(key) || !ar.a(id).alive() || st(ar, id).casts[&key].generation != ar.a(id).generation {
                    return vec![];
                }
                let index = data["index"].as_i64().unwrap_or(1);
                let mut packets = Vec::new();
                let (pos, power) = (st(ar, id).casts[&key].pos, st(ar, id).casts[&key].power);
                if index == 1 {
                    let obj = st(ar, id).casts[&key].id;
                    packets.extend(ar.remove_object(obj, false));
                    let (ident, packet) = ar.add_object(id, 381302, pos);
                    stm(ar, id).casts.get_mut(&key).unwrap().id = ident;
                    packets.push(packet);
                }
                for t in ar.enemies(id, true) {
                    if dist(pos, ar.a(t).position_at(now)) > 216.0 {
                        continue;
                    }
                    let building = matches!(ar.a(t).info.int("npc_template"), 20017 | 20006);
                    let raw = power * dl("1.77") * if building { dl(".25") } else { Dec::ONE };
                    packets.extend(Elsa::hit(ar, id, t, raw, now));
                }
                if index == 5 {
                    packets.extend(Elsa::do_interrupt(ar, id, now));
                } else {
                    ar.qc(id, now + 750, kind, json!({"cast": key, "index": index + 1}));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot == 2 {
            if let Some(k) = st(ar, id).channel {
                return if now >= st(ar, id).casts[&k].begin + 1000 { Elsa::do_interrupt(ar, id, now) } else { vec![] };
            }
        }
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || now < ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) {
            return vec![];
        }
        if (slot == 10 && st(ar, id).r_count == 0) || ((slot == 0 || slot == 1) && start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 25000,
            _ => 4000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut p = ar.shoot(id, 381100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() });
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        let gen = ar.a(id).generation;
        let pos = aimed(start, dest, 600.0, false);
        let key = {
            let s = stm(ar, id);
            s.serial += 1;
            s.casts.insert(s.serial, Cast { pos, dest, power, begin: now, generation: gen, id: 0 });
            s.serial
        };
        if slot == 10 {
            stm(ar, id).r_count -= 1;
            if st(ar, id).r_next_charge == 0 {
                let c = ar.skill_cooldown(id, 8000, None);
                stm(ar, id).r_next_charge = now + c;
            }
            let (ident, packet) = ar.add_object(id, 381401, pos);
            stm(ar, id).casts.get_mut(&key).unwrap().id = ident;
            ar.qc(id, now + 650, "elsa_ring", json!({"cast": key}));
            return vec![packet, self.cooldown(ar, id, 10, false)];
        }
        let (body, handoff) = prepare_displacement(ar, id, now, false, false);
        let body = if handoff.is_empty() { start } else { body };
        {
            let a = ar.am(id);
            a.position = body;
            a.motion = None;
        }
        let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 1)], ..Default::default() }.packet()];
        if slot == 1 {
            stm(ar, id).ready = Some(key);
            ar.qc(id, now + 200, "elsa_e", json!({"cast": key}));
        } else {
            stm(ar, id).channel = Some(key);
            let (ident, packet) = ar.add_object(id, 381301, pos);
            stm(ar, id).casts.get_mut(&key).unwrap().id = ident;
            packets.push(packet);
            for t in [381303, 381305, 381306, 381307, 381308] {
                packets.extend(ar.b(id, t, now, None));
            }
            ar.qc(id, now + 750, "elsa_wave", json!({"cast": key, "index": 1}));
        }
        packets.push(self.cooldown(ar, id, slot, slot == 2));
        packets.extend(ar.sync_speed(id, now));
        packets.extend(handoff);
        packets
    }
}
