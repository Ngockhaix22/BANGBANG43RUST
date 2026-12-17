//! Port of `server/kirito_actions.py` (`KiritoActions`).
//! kit: 10000096 Kirito

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Motion, Shot};
use super::super::data::Row;
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::{accept_water_reclip, aimed, in_strip, piercing_step, prepare_displacement};
use super::super::num::{ceil_i, dl, Dec, HitResult, School};
use super::super::protocol::{Packet, Packets, Scene, W, hp_packet, move_event, props, skill_event, stop_move};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 371100), (1, 371201), (2, 371301), (10, 371401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    slot: u8,
    skill: u32,
    dest: P,
    power: Dec,
    visual_object: u32,
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    previous: i64,
    end: i64,
    dest: P,
    hits: HashSet<(u32, u32)>,
    power: Dec,
    wall: bool,
}

#[derive(Clone)]
struct VanishCast {
    serial: u64,
    slot: u8,
    start: P,
    dest: P,
    power: Dec,
    objects: Vec<u32>,
    was_untargetable: bool,
    was_immune: bool,
}

#[derive(Clone)]
struct CarriedState {
    target: u32,
    target_generation: u32,
    source_generation: u32,
    power: Dec,
    end: i64,
    motion: Option<Motion>,
    water_origin: Option<Motion>,
    wall: bool,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    dash: Option<DashCast>,
    vanish: Option<VanishCast>,
    passive_ready_at: i64,
    carried: HashMap<u64, CarriedState>,
    arrival_visuals: HashMap<u64, u32>,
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

pub struct Kirito;

impl Kirito {
    fn rescue(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).passive_ready_at = now + 30000;
        ar.am(id).cooldowns.insert(1, 0);
        ar.am(id).cooldowns.insert(10, 0);
        let mut packets = ar.buff(id, 371111, now, None, None, None, false);
        packets.extend(ar.buff(id, 371113, now, None, None, None, false));
        packets.push(Kirito.cooldown(ar, id, 1, false));
        packets.push(Kirito.cooldown(ar, id, 10, false));
        let hp = ar.a(id).hp;
        packets.push(hp_packet(id, ceil_i(hp)));
        packets
    }

    fn empower(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for t in [371121, 371122, 371123, 371124] {
            packets.extend(ar.buff(id, t, now, None, None, None, false));
        }
        packets.push(Kirito.cooldown(ar, id, 0, true));
        packets
    }

    fn hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, now: i64, school: School) -> Packets {
        let (mut packets, lost) = ar.damage(id, raw, now, Dmg { target: Some(target), school, ..Default::default() });
        if lost && ar.a(id).alive() {
            packets.extend(Self::empower(ar, id, now));
        }
        packets
    }

    fn end_vanish(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(cast) = stm(ar, id).vanish.take() else {
            return vec![];
        };
        ar.am(id).info.extra.insert("untargetable".into(), json!(cast.was_untargetable));
        ar.am(id).info.extra.insert("damage_immune".into(), json!(cast.was_immune));
        let mut packets = Vec::new();
        for t in [371306, 371401, 371302] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        for ident in cast.objects {
            packets.extend(ar.remove_object(ident, true));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn blade(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let current = ar.a(id).alive() && f.source_generation == ar.a(id).generation;
        let ls = if f.template == 371131 && current { dl(".25") } else { Dec::ZERO };
        let (mut packets, lost) = ar.damage(id, f.raw, now, Dmg { target: Some(target), basic: true, lifesteal: ls, ..Default::default() });
        if lost && current && f.template == 371131 {
            packets.extend(ar.buff(id, 371132, now, None, None, None, false));
        }
        packets
    }

    fn carry(ar: &mut Arena, id: u32, target: u32, cast: &DashCast, now: i64) -> Packets {
        if !ar.a(target).alive() || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let current = ar.a(target).position_at(now);
        let start = ar.stop_position(target, now, None);
        let mut dest = cast.dest;
        let wall = ar.geometry.wall_contact(start, dest, 36.0, &[], false);
        if let Some(w) = wall {
            dest = point_at(start, dest, (w - 0.0001).max(0.0));
        }
        if start != current {
            ar.am(target).position = start;
            ar.am(target).motion = None;
        }
        let mut packets = { let k = ar.a(target).kit; k.interrupt(ar, target, now, false) };
        if start != current {
            packets.push(stop_move(ar.scene_id, target, start));
        }
        let duration = ar.set_motion(target, start, dest, 1200, now, 1, false);
        ar.am(target).forced_until = now + duration;
        let motion = ar.a(target).motion;
        let m_end = motion.map(|m| m.1).unwrap_or(dest);
        let serial = next_serial(ar, id);
        let sgen = ar.a(id).generation;
        let target_gen = ar.a(target).generation;
        stm(ar, id).carried.insert(
            serial,
            CarriedState {
                target,
                target_generation: target_gen,
                source_generation: sgen,
                power: cast.power,
                end: now + duration,
                motion,
                water_origin: None,
                wall: cast.wall || wall.is_some(),
            },
        );
        ar.qc(id, now + 20.min(duration), "kirito_wall", json!(serial));
        packets.extend(ar.buff(id, 371221, now, Some(target), None, None, false));
        packets.push(Scene { moves: vec![move_event(m_end, 1200, 1, target)], ..Default::default() }.packet());
        packets
    }
}

impl Kit for Kirito {
    fn name(&self) -> &'static str { "KiritoActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 && ar.has_buff(id, 371121, ar.clock()) { 371131 } else { slot_id(slot) };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.buff(id, 371101, now, None, None, None, false);
        packets.extend(ar.buff(id, 371102, now, None, None, None, false));
        packets.push(self.cooldown(ar, id, 0, true));
        packets
    }

    fn prevent_lethal_hit(&self, ar: &mut Arena, id: u32, hit: &HitResult, now: i64) -> Option<Packets> {
        if ar.a(id).alive() && hit.hp_after == Dec::ZERO && now >= st(ar, id).passive_ready_at {
            Some(Self::rescue(ar, id, now))
        } else {
            None
        }
    }

    fn commit_hp_override(&self, ar: &mut Arena, id: u32, hp: Dec, now: i64, _critical: bool) -> Option<Packets> {
        if ar.a(id).alive() && hp == Dec::ZERO && now >= st(ar, id).passive_ready_at {
            Some(Self::rescue(ar, id, now))
        } else {
            None
        }
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, now: i64, expired: bool, _existed: bool) -> Packets {
        let mut packets = Vec::new();
        if template == 371121 {
            packets.extend(ar.remove_buff_base(id, 371122, now, false));
            packets.push(self.cooldown(ar, id, 0, true));
        }
        if template == 371111 && expired && ar.a(id).alive() {
            packets.extend(ar.buff(id, 371114, now, None, None, None, false));
        }
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.vanish.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.vanish.is_some() || s.dash.is_some()
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some() && ar.a(source).camp != ar.a(id).camp
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if st(ar, id).vanish.is_some() && ar.a(id).alive() {
            return vec![];
        }
        let mut packets = Vec::new();
        if let Some(r) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(r.skill).done()));
        }
        if stm(ar, id).dash.take().is_some() {
            let pos = ar.a(id).position_at(now);
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
            packets.extend(ar.remove_buff(id, 371201, now, false));
        }
        if !ar.a(id).alive() {
            packets.extend(Self::end_vanish(ar, id, now));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if let Some(slot) = st(ar, id).ready.as_ref().map(|r| r.slot) {
            if ar.skill_sealed(id, slot, now) {
                return self.interrupt(ar, id, now, false);
            }
        }
        vec![]
    }

    fn handle(&self, ar: &mut Arena, id: u32, message: u16, payload: &[u8], now: i64) -> Option<Packets> {
        if message == 514 && payload.len() >= 8 && st(ar, id).vanish.as_ref().map_or(false, |v| v.slot == 2) {
            let pk_ended = ar.pk.as_ref().map_or(false, |pk| !ar.tank_test && now >= pk.end);
            if !ar.input_open(now, Some(id)) || pk_ended {
                return Some(ar.tick(now));
            }
            let scene_id = u32::from_le_bytes(payload[0..4].try_into().unwrap());
            let x = i16::from_le_bytes(payload[4..6].try_into().unwrap()) as f64;
            let y = i16::from_le_bytes(payload[6..8].try_into().unwrap()) as f64;
            if scene_id == ar.scene_id {
                if let Some(v) = stm(ar, id).vanish.as_mut() {
                    v.dest = (x, y);
                }
            }
            let t = ar.clock();
            return Some(ar.tick(t));
        }
        None
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        Some(piercing_step(ar, id, f, now, &Self::blade, false, 36.0))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "kirito_arrival_visual" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(vobj) = stm(ar, id).arrival_visuals.remove(&serial) else {
                    return vec![];
                };
                let destroyed = st(ar, id).vanish.as_ref().map_or(false, |v| v.serial == serial) && ar.a(id).alive();
                ar.remove_object(vobj, destroyed)
            }
            "kirito_wall" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).carried.get(&serial).cloned() else {
                    return vec![];
                };
                if !ar.has(cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                {
                    stm(ar, id).carried.remove(&serial);
                    return vec![];
                }
                if ar.a(cast.target).motion != cast.motion {
                    let tm = ar.a(cast.target).motion;
                    if tm.is_some()
                        && ar.a(cast.target).motion_kind == 1
                        && tm.unwrap().3 <= cast.end
                        && ar.has_buff(cast.target, 371221, now)
                        && accept_water_reclip(ar, cast.target, cast.motion, &mut cast.water_origin)
                    {
                        cast.motion = tm;
                        cast.end = tm.unwrap().3;
                        cast.wall = true;
                        stm(ar, id).carried.insert(serial, cast.clone());
                    } else {
                        stm(ar, id).carried.remove(&serial);
                        return ar.remove_buff(cast.target, 371221, now, false);
                    }
                }
                if now < cast.end {
                    ar.qc(id, (now + 20).min(cast.end), "kirito_wall", json!(serial));
                    return vec![];
                }
                stm(ar, id).carried.remove(&serial);
                let mut packets = ar.remove_buff(cast.target, 371221, now, false);
                if cast.wall {
                    packets.extend(ar.damage(id, cast.power * dl("1.45"), now, Dmg { target: Some(cast.target), ..Default::default() }).0);
                    packets.extend(ar.buff(id, 371232, now, Some(cast.target), None, None, false));
                    if ar.a(id).alive() && ar.a(id).generation == cast.source_generation {
                        packets.extend(ar.restore_hp(id, cast.power, now));
                        packets.extend(Self::empower(ar, id, now));
                    }
                }
                packets
            }
            "kirito_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).dash.clone().filter(|d| d.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let mut packets = Vec::new();
                if let Some(m) = ar.a(id).motion {
                    if m.1 != cast.dest {
                        cast.dest = m.1;
                        cast.wall = true;
                        if let Some(d) = stm(ar, id).dash.as_mut() {
                            d.dest = m.1;
                            d.wall = true;
                        }
                    }
                }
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
                    packets.extend(Self::hit(ar, id, target, cast.power, now, School::Physical));
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        break;
                    }
                    let cur_cast = st(ar, id).dash.clone().unwrap_or(cast.clone());
                    packets.extend(Self::carry(ar, id, target, &cur_cast, now));
                }
                let m_end = ar.a(id).motion.map(|m| m.3);
                if m_end.map_or(true, |me| now >= me) || now >= cast.end {
                    stm(ar, id).dash = None;
                    packets.extend(ar.remove_buff(id, 371201, now, false));
                } else {
                    if let Some(d) = stm(ar, id).dash.as_mut() {
                        d.previous = now;
                    }
                    ar.qc(id, (now + 20).min(cast.end), "kirito_dash", json!(serial));
                }
                packets
            }
            "kirito_blink" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone().filter(|r| r.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let start = ar.a(id).position_at(now);
                let dest = ar.blink_destination(id, start, cast.dest);
                {
                    let a = ar.am(id);
                    a.position = dest;
                    a.motion = None;
                    a.forced_until = now;
                }
                let was_untargetable = ar.a(id).info.flag("untargetable");
                let was_immune = ar.a(id).info.flag("damage_immune");
                stm(ar, id).vanish = Some(VanishCast {
                    serial,
                    slot: 10,
                    start,
                    dest,
                    power: cast.power,
                    objects: Vec::new(),
                    was_untargetable,
                    was_immune,
                });
                ar.am(id).info.extra.insert("untargetable".into(), json!(true));
                ar.am(id).info.extra.insert("damage_immune".into(), json!(true));
                let mut packets = ar.buff(id, 371401, now, None, None, None, false);
                packets.push(Scene { moves: vec![move_event(dest, 0, 5, id)], ..Default::default() }.packet());
                let (id1, pkt1) = ar.add_object(id, 371402, start);
                packets.push(pkt1);
                ar.q(id, now + 700, Kind::ObjectExpire(id1));
                let (id2, pkt2) = ar.add_object(id, 371404, dest);
                packets.push(pkt2);
                if let Some(v) = stm(ar, id).vanish.as_mut() {
                    v.objects.push(id2);
                }
                ar.qc(id, now + 500, "kirito_land", json!(serial));
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "kirito_land" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).vanish.clone().filter(|v| v.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                let mut packets = Self::end_vanish(ar, id, now);
                for target in ar.enemies(id, true) {
                    if dist(cast.dest, ar.a(target).position_at(now)) <= 144.0 {
                        packets.extend(ar.buff(id, 371405, now, Some(target), None, None, false));
                        packets.extend(Self::hit(ar, id, target, cast.power * dl("1.27"), now, School::Physical));
                    }
                }
                packets
            }
            "kirito_cut" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).vanish.clone().filter(|v| v.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                let targets: Vec<u32> = ar
                    .enemies(id, true)
                    .into_iter()
                    .filter(|&t| dist(cast.start, ar.a(t).position_at(now)) <= 216.0)
                    .collect();
                let mut packets = Vec::new();
                let n = Dec::from(targets.len().max(1) as i64);
                for target in targets {
                    packets.extend(Self::hit(ar, id, target, cast.power * dl(".4") / n, now, School::Physical));
                    for t in [371312, 371313, 371314] {
                        packets.extend(ar.buff(id, t, now, Some(target), None, None, false));
                    }
                }
                if index < 14 {
                    ar.qc(id, now + 100, "kirito_cut", json!([serial, index + 1]));
                }
                if index == 14 {
                    let cur_dest = st(ar, id).vanish.as_ref().map(|v| v.dest).unwrap_or(cast.dest);
                    packets.push(Scene { skills: vec![skill_event(371321, cast.start, cur_dest, 0, id, 1)], ..Default::default() }.packet());
                }
                packets
            }
            "kirito_final" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).vanish.clone().filter(|v| v.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                let mut packets = Self::end_vanish(ar, id, now);
                let start = cast.start;
                let dest = cast.dest;
                let targets: Vec<u32> = ar
                    .enemies(id, true)
                    .into_iter()
                    .filter(|&t| in_strip(ar.a(t).position_at(now), start, dest, 224.0, 300.0))
                    .collect();
                packets.push(Scene { skills: vec![skill_event(371321, start, dest, 0, id, 0)], ..Default::default() }.packet());
                let n = Dec::from(targets.len().max(1) as i64);
                for target in targets {
                    let missing = ar.a(target).max_hp - ar.a(target).hp;
                    packets.extend(Self::hit(ar, id, target, cast.power * dl("1.75") / n, now, School::Physical));
                    packets.extend(Self::hit(ar, id, target, missing * dl(".2") / n, now, School::True));
                    packets.extend(ar.buff(id, 371305, now, Some(target), None, None, false));
                    packets.extend(ar.buff(id, 371307, now, Some(target), None, None, false));
                }
                let (ident, pkt) = ar.add_object(id, 371308, start);
                ar.q(id, now + 100, Kind::ObjectExpire(ident));
                packets.push(pkt);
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
        if (matches!(slot, 0 | 1) && start == dest)
            || (slot == 10 && (!ar.geometry.inside(dest) || dist(start, dest) > 360.0))
        {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let mut packets = Vec::new();
        let mut correction = Vec::new();
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 25000,
            10 => 8000,
            _ => 0,
        };
        let cd = now + ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, cd);
        if slot == 0 {
            let enhanced = ar.has_buff(id, 371121, now);
            let key = (id, ar.a(id).generation, 371100i64, ar.new_id(2));
            packets.extend(ar.shoot(id, 371100, start, dest, now, power, Shot { school: School::Physical, basic: true, attack_key: Some(key), ..Default::default() }));
            if enhanced {
                let angle = (dest.1 - start.1).atan2(dest.0 - start.0);
                for deg in [-144.0f64, -72.0, 72.0, 144.0] {
                    let a = angle + deg.to_radians();
                    let end = (pyround(start.0 + 480.0 * a.cos()) as f64, pyround(start.1 + 480.0 * a.sin()) as f64);
                    packets.extend(ar.shoot(id, 371131, start, end, now, power * dl(".75"), Shot { school: School::Physical, basic: true, attack_key: Some(key), ..Default::default() }));
                }
                packets.extend(ar.remove_buff(id, 371121, now, false));
            }
        } else if slot == 1 {
            let mut end = aimed(start, dest, 336.0, true);
            let (body_p, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if stopped.is_empty() { start } else { body_p };
            let wall = ar.geometry.wall_contact(body, end, 36.0, &[], false);
            if let Some(w) = wall {
                end = point_at(body, end, (w - 0.0001).max(0.0));
            }
            let requested = end;
            let duration = ar.set_motion(id, body, end, 1200, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let m_end = ar.a(id).motion.map(|m| m.1).unwrap_or(end);
            let serial = next_serial(ar, id);
            stm(ar, id).dash = Some(DashCast {
                serial,
                previous: now,
                end: now + duration,
                dest: m_end,
                hits: HashSet::new(),
                power,
                wall: wall.is_some() || dist(requested, m_end) > 0.1,
            });
            ar.qc(id, now + 20.min(duration), "kirito_dash", json!(serial));
            packets.extend(ar.buff(id, 371201, now, None, Some(duration), None, false));
            packets.extend(stopped);
            packets.push(Scene { moves: vec![move_event(m_end, 1200, 3, id)], ..Default::default() }.packet());
        } else if slot == 2 {
            let (body, corr) = prepare_displacement(ar, id, now, false, false);
            correction = corr;
            let pos = if correction.is_empty() { start } else { body };
            ar.am(id).position = pos;
            ar.am(id).motion = None;
            let was_untargetable = ar.a(id).info.flag("untargetable");
            let was_immune = ar.a(id).info.flag("damage_immune");
            let vdest = if dest != start && dest != (0.0, 0.0) { dest } else { (start.0 + 224.0, start.1) };
            let serial = next_serial(ar, id);
            stm(ar, id).vanish = Some(VanishCast {
                serial,
                slot: 2,
                start,
                dest: vdest,
                power,
                objects: Vec::new(),
                was_untargetable,
                was_immune,
            });
            ar.am(id).info.extra.insert("untargetable".into(), json!(true));
            ar.am(id).info.extra.insert("damage_immune".into(), json!(true));
            packets.extend(ar.buff(id, 371306, now, None, None, None, false));
            packets.extend(ar.buff(id, 371302, now, None, Some(1500), None, false));
            let (ident, pkt) = ar.add_object(id, 371301, start);
            packets.push(pkt);
            if let Some(v) = stm(ar, id).vanish.as_mut() {
                v.objects.push(ident);
            }
            ar.qc(id, now, "kirito_cut", json!([serial, 0]));
            ar.qc(id, now + 1500, "kirito_final", json!(serial));
            packets.extend(ar.sync_speed(id, now));
        } else {
            let (body, corr) = prepare_displacement(ar, id, now, false, false);
            correction = corr;
            let pos = if correction.is_empty() { start } else { body };
            ar.am(id).position = pos;
            ar.am(id).motion = None;
            let (ident, pkt) = ar.add_object(id, 371411, dest);
            packets.push(pkt);
            let serial = next_serial(ar, id);
            stm(ar, id).arrival_visuals.insert(serial, ident);
            stm(ar, id).ready = Some(ReadyCast { serial, slot: 10, skill: 371401, dest, power, visual_object: ident });
            ar.qc(id, now + 450, "kirito_arrival_visual", json!(serial));
            ar.qc(id, now + 50, "kirito_blink", json!(serial));
            packets.push(Scene { skills: vec![skill_event(371401, start, dest, 0, id, 1)], ..Default::default() }.packet());
            packets.extend(ar.sync_speed(id, now));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(correction);
        packets
    }
}
