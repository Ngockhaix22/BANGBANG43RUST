//! Port of `server/doraemon_actions.py` (`DoraemonActions`).
//! kit: 10000080 Doraemon

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{circle_contact, dist, point_at, P};
use super::super::melee::{aimed, prepare_displacement};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, blown, expired, move_event, props, skill_event};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 354100), (1, 354201), (2, 354301), (10, 354401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct TrapCast {
    token: u32,
    pos: P,
    power: Dec,
    generation: u32,
    warning: u32,
    objects: Vec<u32>,
}

#[derive(Clone)]
struct SpaceCast {
    serial: u64,
    token: u32,
    dest: P,
    power: Dec,
    generation: u32,
    warning: u32,
}

#[derive(Clone)]
struct Portal {
    serial: u64,
    id: u32,
    pos: P,
    power: Dec,
    end: i64,
    previous: i64,
}

#[derive(Clone)]
struct Travel {
    generation: u32,
    target: u32,
    target_generation: u32,
    pos: P,
    power: Dec,
}

#[derive(Clone)]
struct Mark {
    cast: u32,
    end: i64,
    version: i64,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<SpaceCast>,
    traps: HashMap<u64, TrapCast>,
    spaces: HashMap<u64, SpaceCast>,
    portals: HashMap<u32, Portal>,
    travels: HashMap<u64, Travel>,
    marks: HashMap<(u32, u32, &'static str), Mark>,
    reactions: HashSet<(u32, u32, u32, u32)>,
    passive_ready_at: i64,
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

pub struct Doraemon;

impl Doraemon {
    fn end_flight(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if ar.has_buff(id, 354121, now) {
            for t in [354121, 354122, 354124, 354125, 354126] {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
            packets.extend(ar.buff(id, 354131, now, None, None, None, false));
        }
        packets
    }

    fn mark(ar: &mut Arena, id: u32, target: u32, cast_token: u32, kind: &'static str, now: i64) -> Packets {
        let template = if kind == "e" { 354208 } else { 354303 };
        let mut packets = ar.buff(id, template, now, Some(target), None, None, false);
        if !ar.a(target).alive() || !ar.has_buff(target, template, now) {
            return packets;
        }
        let tgen = ar.a(target).generation;
        let ver = ar.a(target).buff_versions.get(&template).copied().unwrap_or(0);
        stm(ar, id).marks.insert((target, tgen, kind), Mark { cast: cast_token, end: now + 3000, version: ver });
        let other_kind = if kind == "e" { "space" } else { "e" };
        let other_template = if kind == "e" { 354303 } else { 354208 };
        let other = st(ar, id).marks.get(&(target, tgen, other_kind)).cloned();
        if let Some(o) = other {
            if o.end > now
                && ar.has_buff(target, other_template, now)
                && ar.a(target).buff_versions.get(&other_template).copied() == Some(o.version)
            {
                let pair = if kind == "e" { (cast_token, o.cast) } else { (o.cast, cast_token) };
                let identity = (pair.0, pair.1, target, tgen);
                if stm(ar, id).reactions.insert(identity) {
                    let raw = ar.a(target).max_hp * dl(".1");
                    packets.extend(ar.damage(id, raw, now, Dmg { target: Some(target), school: School::True, ..Default::default() }).0);
                    packets.extend(ar.buff(id, 354304, now, Some(target), None, None, false));
                }
            }
        }
        packets
    }

    fn trap_tick(ar: &mut Arena, id: u32, key: u64, now: i64, index: i64) -> Packets {
        let Some(cast) = st(ar, id).traps.get(&key).cloned() else {
            return vec![];
        };
        let camp = ar.a(id).camp;
        let my_gen = ar.a(id).generation;
        let mut packets = Vec::new();
        for target in ar.ids() {
            if !ar.a(target).alive()
                || !ar.is_area_targetable(target)
                || dist(ar.a(target).position_at(now), cast.pos) > 84.0
            {
                continue;
            }
            if ar.a(target).camp == camp {
                if target == id && cast.generation != my_gen {
                    continue;
                }
                if ar.has_buff(target, 354209, now) || ar.effect_blocked_mut(target) {
                    continue;
                }
                packets.extend(ar.cleanse(target, now));
                packets.extend(ar.restore_hp(target, cast.power * dl("2.09"), now));
                let tk = ar.a(target).kit;
                if let Some(rp) = tk.resource(ar, target, 30, now) {
                    packets.extend(rp);
                }
                packets.extend(ar.buff(id, 354209, now, Some(target), Some(3500), None, false));
                packets.extend(ar.buff(id, 354210, now, Some(target), Some(3500), None, false));
            } else {
                packets.extend(ar.buff(id, 354203, now, Some(target), None, None, false));
                packets.extend(ar.buff(id, 354204, now, Some(target), None, None, false));
                if index > 0 && index % 2 == 0 && ar.a(target).ext.dora_next_tick <= now {
                    ar.am(target).ext.dora_next_tick = now + 500;
                    let (hit, lost) = ar.damage(id, cast.power * dl(".5"), now, Dmg { target: Some(target), school: School::Energy, periodic: true, ..Default::default() });
                    packets.extend(hit);
                    if lost {
                        packets.extend(Self::mark(ar, id, target, cast.token, "e", now));
                    }
                }
            }
        }
        if index == 12 {
            let objects = stm(ar, id).traps.remove(&key).map(|c| c.objects).unwrap_or_default();
            for ident in objects {
                packets.extend(ar.remove_object(ident, false));
            }
        } else {
            ar.qc(id, now + 250, "dora_trap_tick", json!([key, index + 1]));
        }
        packets
    }

    fn portal_enter(ar: &mut Arena, id: u32, portal: Portal, target: u32, now: i64) -> Packets {
        let mut packets = ar.remove_object(portal.id, true);
        stm(ar, id).portals.remove(&portal.id);
        let (_, stopped) = prepare_displacement(ar, target, now, false, false);
        packets.extend({ let k = ar.a(target).kit; k.interrupt(ar, target, now, false) });
        let pos = ar.a(target).position_at(now);
        ar.am(target).position = pos;
        ar.am(target).motion = None;
        let serial = next_serial(ar, id);
        let travel = Travel {
            generation: ar.a(id).generation,
            target,
            target_generation: ar.a(target).generation,
            pos,
            power: portal.power,
        };
        packets.extend(ar.buff(id, 354404, now, Some(target), None, None, false));
        ar.am(target).ext.dora_travel = Some(serial);
        stm(ar, id).travels.insert(serial, travel);
        ar.qc(id, now + 1000, "dora_exit", json!(serial));
        packets.extend(stopped);
        packets.push(Scene { moves: vec![move_event(pos, 0, 5, target)], ..Default::default() }.packet());
        packets.extend(ar.sync_speed(target, now));
        packets
    }
}

impl Kit for Doraemon {
    fn name(&self) -> &'static str { "DoraemonActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }
    fn notified_of_silence(&self) -> bool { true }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(slot_id(slot), slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).ready = None;
        ar.buff(id, 354101, now, None, None, None, false)
    }

    fn untargetable(&self, ar: &Arena, id: u32) -> bool {
        let now = ar.now();
        ar.has_buff(id, 354121, now)
    }

    fn area_targetable(&self, ar: &Arena, id: u32) -> Option<bool> {
        let a = ar.a(id);
        let base_untargetable = ar.in_stasis(id)
            || a.info.flag("untargetable")
            || (ar.has_buff(id, 358902, ar.now()) && !ar.buff_types(id, ar.now()).contains(&32));
        Some(!base_untargetable)
    }

    fn on_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        hit: &super::super::num::HitResult,
        now: i64,
        _school: School,
        _reflected: bool,
        _attacker_ap: Dec,
    ) -> Packets {
        if !ar.a(id).alive() || hit.hp_loss <= Dec::ZERO {
            return vec![];
        }
        let mut packets = ar.buff(id, 354111, now, None, None, None, false);
        if ar.a(id).hp < ar.a(id).max_hp * dl(".3") && now >= st(ar, id).passive_ready_at {
            stm(ar, id).passive_ready_at = now + 30000;
            for t in 354121..354127 {
                packets.extend(ar.buff(id, t, now, None, None, None, false));
            }
        }
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).ready.is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(354301).done()));
            stm(ar, id).ready = None;
        }
        if !ar.a(id).alive() {
            let pids: Vec<u32> = st(ar, id).portals.keys().copied().collect();
            for ident in pids {
                packets.extend(ar.remove_object(ident, false));
            }
            stm(ar, id).portals.clear();
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        if st(ar, id).ready.is_none() {
            return vec![];
        }
        let Some(row) = buff(template) else {
            return vec![];
        };
        let mask = row.i("fEffectValB");
        let eff = row.i("nEffectType");
        if (eff == 35 || eff == 66) && (mask == 0 || (mask & 4) != 0) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.marks.retain(|_, v| v.end > now);
        let active: HashSet<u32> = s.marks.values().map(|v| v.cast).collect();
        s.reactions.retain(|k| active.contains(&k.0) || active.contains(&k.1));
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 2, now) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 354100 {
            return None;
        }
        if f.template == 354301 {
            let span = (f.finish - f.begin) as f64;
            let a = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
            let b = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
            let camp = ar.a(id).camp;
            for target in ar.ids() {
                if ar.a(target).alive()
                    && ar.a(target).camp != camp
                    && !ar.is_untargetable(target)
                    && ar.actor_contact(a, b, target, f.previous, now, 36.0).is_some()
                    && ar.projectile_blocked(id, target, now)
                {
                    let key = f.context.as_u64().unwrap_or(0);
                    let warning = stm(ar, id).spaces.remove(&key).map(|c| c.warning).unwrap_or(0);
                    let mut pkts = ar.remove_object(warning, false);
                    pkts.push(expired(f.id));
                    return Some(pkts);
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
        if f.template == 354401 {
            if !ar.a(id).alive() || ar.a(id).generation != f.source_generation {
                return Some(packets);
            }
            let (ident, pkt) = ar.add_object(id, 354401, f.end);
            packets.push(pkt);
            let serial = next_serial(ar, id);
            stm(ar, id).portals.insert(
                ident,
                Portal { serial, id: ident, pos: f.end, power: f.power, end: now + 4000, previous: now },
            );
            ar.qc(id, now + 50, "dora_portal", json!([ident, serial]));
            return Some(packets);
        }
        let key = f.context.as_u64().unwrap_or(0);
        let Some(cast) = stm(ar, id).spaces.remove(&key) else {
            return Some(packets);
        };
        packets.extend(ar.remove_object(cast.warning, false));
        for target in ar.enemies(id, true) {
            if dist(f.end, ar.a(target).position_at(now)) > 168.0 {
                continue;
            }
            packets.extend(
                ar.damage(id, cast.power * dl("3.35"), now, Dmg { target: Some(target), school: School::Energy, ..Default::default() }).0,
            );
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                return Some(packets);
            }
            if ar.a(target).alive() && !ar.cc_immune(target, now, false) {
                let (origin, stopped) = prepare_displacement(ar, target, now, false, false);
                packets.extend(stopped);
                let dest = ar.move_destination(target, origin, f.end);
                ar.am(target).position = dest;
                ar.am(target).motion = None;
                packets.push(Scene { moves: vec![move_event(dest, 0, 5, target)], ..Default::default() }.packet());
            }
            packets.extend(Self::mark(ar, id, target, cast.token, "space", now));
        }
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "dora_trap_open" => {
                let key = data.as_u64().unwrap_or(0);
                let Some((warning, pos)) = st(ar, id).traps.get(&key).map(|c| (c.warning, c.pos)) else {
                    return vec![];
                };
                let mut packets = ar.remove_object(warning, false);
                let (ident, pkt) = ar.add_object(id, 354203, pos);
                packets.push(pkt);
                if let Some(c) = stm(ar, id).traps.get_mut(&key) {
                    c.objects.push(ident);
                }
                packets.extend(Self::trap_tick(ar, id, key, now, 0));
                packets
            }
            "dora_trap_tick" => {
                let key = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                Self::trap_tick(ar, id, key, now, index)
            }
            "dora_space" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone().filter(|c| c.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let mut packets = ar.sync_speed(id, now);
                let start = ar.a(id).position_at(now);
                stm(ar, id).spaces.insert(serial, cast.clone());
                packets.extend(ar.shoot(id, 354301, start, cast.dest, now, Dec::ZERO, Shot {
                        school: School::Energy,
                        power: Some(cast.power),
                        fixed_destination: true,
                        through_walls: true,
                        context: json!(serial),
                        ..Default::default()
                    }));
                packets
            }
            "dora_portal" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let serial = data[1].as_u64().unwrap_or(0);
                let Some(portal) = st(ar, id).portals.get(&ident).cloned().filter(|p| p.serial == serial) else {
                    return vec![];
                };
                let camp = ar.a(id).camp;
                let mut best: Option<(f64, u32)> = None;
                for target in ar.ids() {
                    if !ar.a(target).alive()
                        || ar.a(target).camp != camp
                        || ar.a(target).info.npc()
                        || ar.is_untargetable(target)
                    {
                        continue;
                    }
                    let a0 = ar.a(target).position_at(portal.previous);
                    let a1 = ar.a(target).position_at(now);
                    if let Some(hit) = circle_contact(a0, a1, portal.pos, portal.pos, 72.0) {
                        if best.map_or(true, |b| (hit, target) < b) {
                            best = Some((hit, target));
                        }
                    }
                }
                if let Some((_, target)) = best {
                    return Self::portal_enter(ar, id, portal, target, now);
                }
                if now >= portal.end {
                    stm(ar, id).portals.remove(&ident);
                    return ar.remove_object(ident, false);
                }
                if let Some(p) = stm(ar, id).portals.get_mut(&ident) {
                    p.previous = now;
                }
                ar.qc(id, (now + 50).min(portal.end), "dora_portal", json!([ident, serial]));
                vec![]
            }
            "dora_exit" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(travel) = stm(ar, id).travels.remove(&serial) else {
                    return vec![];
                };
                if !ar.has(travel.target)
                    || !ar.a(travel.target).alive()
                    || ar.a(travel.target).generation != travel.target_generation
                    || ar.a(travel.target).ext.dora_travel != Some(serial)
                {
                    return vec![];
                }
                ar.am(travel.target).ext.dora_travel = None;
                let raw_dest = if ar.a(id).alive() && ar.a(id).generation == travel.generation {
                    ar.a(id).position_at(now)
                } else {
                    travel.pos
                };
                let cur = ar.a(travel.target).position_at(now);
                let dest = ar.blink_destination(travel.target, cur, raw_dest);
                ar.am(travel.target).position = dest;
                ar.am(travel.target).motion = None;
                ar.am(travel.target).ext.portal_safe_until = now + 500;
                let mut packets = ar.remove_buff(travel.target, 354404, now, false);
                packets.push(Scene { moves: vec![move_event(dest, 0, 5, travel.target)], ..Default::default() }.packet());
                packets.extend(ar.restore_hp(travel.target, travel.power * dl("2.13"), now));
                packets.extend(ar.sync_speed(travel.target, now));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10)
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if slot == 0 && start == dest {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 25000,
            10 => 8000,
            _ => 0,
        };
        let cd = now + ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, cd);
        let mut packets = if slot == 0 { vec![] } else { Self::end_flight(ar, id, now) };
        if slot == 0 {
            packets.extend(ar.shoot(id, 354100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() }));
            packets.push(self.cooldown(ar, id, slot, false));
            return packets;
        }
        let dest = aimed(start, dest, if slot == 10 { 600.0 } else { 480.0 }, false);
        if slot == 10 {
            let dest = ar.free_position(dest, now, &[], &[]).unwrap_or(start);
            packets.extend(ar.shoot(id, 354401, start, dest, now, Dec::ZERO, Shot {
                    school: School::Energy,
                    power: Some(power),
                    fixed_destination: true,
                    through_walls: true,
                    ..Default::default()
                }));
            packets.push(self.cooldown(ar, id, slot, false));
            return packets;
        }
        let token = ar.new_id(2);
        let gen = ar.a(id).generation;
        let serial = next_serial(ar, id);
        let mut stopped = Vec::new();
        if slot == 1 {
            let (ident, pkt1) = ar.add_object(id, 354201, dest);
            packets.push(pkt1);
            let (warn, pkt2) = ar.add_object(id, 354202, dest);
            packets.push(pkt2);
            stm(ar, id).traps.insert(
                serial,
                TrapCast { token, pos: dest, power, generation: gen, warning: warn, objects: vec![ident] },
            );
            ar.qc(id, now + 500, "dora_trap_open", json!(serial));
        } else {
            let (body, stp) = prepare_displacement(ar, id, now, false, false);
            stopped = stp;
            let pos = if stopped.is_empty() { start } else { body };
            ar.am(id).position = pos;
            ar.am(id).motion = None;
            let (warn, pkt) = ar.add_object(id, 354305, dest);
            packets.push(pkt);
            ar.q(id, now + 700, Kind::ObjectExpire(warn));
            stm(ar, id).ready = Some(SpaceCast { serial, token, dest, power, generation: gen, warning: warn });
            packets.push(Scene { skills: vec![skill_event(354301, start, dest, 0, id, 1)], ..Default::default() }.packet());
            ar.qc(id, now + 50, "dora_space", json!(serial));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}
