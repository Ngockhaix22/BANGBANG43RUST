//! Port of `server/tsubasa_actions.py`.
//! kit: 10000111 Tsubasa

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::{table_row, RowExt};
use super::super::geometry::{circle_contact, dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, piercing_step, prepare_displacement};
use super::super::num::{d, dl, ds, to_f64, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 386100), (1, 386201), (2, 386301), (10, 386401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    generation: u32,
    dest: P,
    power: Dec,
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    generation: u32,
    dest: P,
    finish: i64,
    previous: i64,
    bounced: bool,
}

#[derive(Clone)]
struct ReflectReq {
    generation: u32,
    power: Dec,
    end: i64,
}

#[derive(Default)]
struct BounceCtx {
    count: i32,
    visited: HashSet<(u32, u32)>,
    generation: u32,
}

struct State {
    serial: u64,
    e_count: i64,
    e_next_charge: i64,
    ready: Option<ReadyCast>,
    dash: Option<DashCast>,
    reflections: Vec<ReflectReq>,
    reflect_used: i64,
    bounces: HashMap<u64, BounceCtx>,
    caught: HashSet<u32>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            e_count: 2,
            e_next_charge: 0,
            ready: None,
            dash: None,
            reflections: Vec::new(),
            reflect_used: 0,
            bounces: HashMap::new(),
            caught: HashSet::new(),
        }
    }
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

pub struct Tsubasa;

impl Tsubasa {
    fn resource_delta(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let old = ar.a(id).mp;
        let new_mp = (old + delta).clamp(0, 150);
        ar.am(id).mp = new_mp;
        if old != new_mp {
            vec![Scene {
                mp: vec![W::default().u32(id).i32(new_mp as i32).done()],
                ..Default::default()
            }
            .packet()]
        } else {
            vec![]
        }
    }

    fn reflect_reply(ar: &mut Arena, id: u32, dest: P, now: i64) -> Packets {
        if st(ar, id).reflections.is_empty() {
            return vec![];
        }
        let req = stm(ar, id).reflections.remove(0);
        let start = ar.a(id).position_at(now);
        if !ar.a(id).alive()
            || ar.a(id).generation != req.generation
            || req.end < now
            || start == dest
        {
            return vec![];
        }
        ar.shoot(
            id,
            386121,
            start,
            dest,
            now,
            req.power,
            Shot {
                school: School::Physical,
                reflected: true,
                through_walls: true,
                ..Default::default()
            },
        )
    }

    fn push(ar: &mut Arena, id: u32, target: u32, origin: P, distance: f64, speed: i64, now: i64) -> Packets {
        if ar.pk_finished() || !ar.a(target).alive() || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let current = ar.a(target).position_at(now);
        let pos = ar.stop_position(target, now, None);
        let end = aimed(origin, pos, dist(origin, pos) + distance, true);
        let mut packets = Vec::new();
        if pos != current {
            {
                let t = ar.am(target);
                t.position = pos;
                t.motion = None;
            }
            let tk = ar.a(target).kit;
            packets.extend(tk.interrupt(ar, target, now, false));
            packets.push(stop_move(ar.scene_id, target, pos));
        }
        ar.set_motion(target, pos, end, speed, now, 1, false);
        let finish = ar.a(target).motion.map(|m| m.3).unwrap_or(now);
        ar.am(target).forced_until = finish;
        let mdest = ar.a(target).motion.map(|m| m.1).unwrap_or(end);
        packets.push(
            Scene {
                moves: vec![move_event(mdest, speed, 1, target)],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let bounce_id = f.context.get("bounce").and_then(|v| v.as_u64());
        let ctx_gen = bounce_id
            .and_then(|bid| st(ar, id).bounces.get(&bid).map(|b| b.generation))
            .unwrap_or(f.source_generation);
        let current = ar.a(id).alive() && ar.a(id).generation == ctx_gen;
        let (mut packets, lost) = ar.damage(
            id,
            f.raw,
            now,
            Dmg {
                target: Some(target),
                basic: f.basic,
                reflected: f.reflected,
                ..Default::default()
            },
        );
        if f.basic {
            if current {
                packets.extend(Self::resource_delta(ar, id, 5));
            }
            if let Some(bid) = bounce_id {
                let tgen = ar.a(target).generation;
                if let Some(b) = stm(ar, id).bounces.get_mut(&bid) {
                    b.visited.insert((target, tgen));
                }
                let count = st(ar, id).bounces.get(&bid).map(|b| b.count).unwrap_or(3);
                if count < 3 {
                    let pos = ar.a(target).position_at(now);
                    let visited = st(ar, id)
                        .bounces
                        .get(&bid)
                        .map(|b| b.visited.clone())
                        .unwrap_or_default();
                    let mut choices: Vec<(f64, u32)> = ar
                        .enemies(id, false)
                        .into_iter()
                        .filter(|&t| {
                            !visited.contains(&(t, ar.a(t).generation))
                                && dist(pos, ar.a(t).position_at(now)) <= 300.0
                                && team_visible(ar, id, t, now)
                        })
                        .map(|t| (dist(pos, ar.a(t).position_at(now)), t))
                        .collect();
                    choices.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                    if let Some(&(_, other)) = choices.first() {
                        if let Some(b) = stm(ar, id).bounces.get_mut(&bid) {
                            b.count += 1;
                        }
                        let opos = ar.a(other).position_at(now);
                        packets.extend(ar.shoot(
                            id,
                            386110,
                            pos,
                            opos,
                            now,
                            f.raw * dl(".5"),
                            Shot {
                                school: School::Physical,
                                basic: true,
                                speed_multiplier: 1.5,
                                target: Some(other),
                                context: json!({ "bounce": bid }),
                                attack_key: Some(f.attack_key),
                                ..Default::default()
                            },
                        ));
                    }
                }
            }
            return packets;
        }
        if f.template == 386121 {
            packets.extend(Self::push(ar, id, target, f.start, 72.0, 240, now));
            return packets;
        }
        if f.template == 386301 {
            if current {
                packets.extend(Self::resource_delta(ar, id, 25));
            }
            packets.extend(Self::push(ar, id, target, f.start, 240.0, 720, now));
            return packets;
        }
        if f.template == 386401 {
            packets.extend(ar.b(id, 386402, now, Some(target)));
            packets.extend(Self::push(ar, id, target, f.start, 120.0, 480, now));
            if current {
                if lost {
                    packets.extend(ar.b(id, 386403, now, None));
                }
                let pos = ar.a(target).position_at(now);
                let my_pos = ar.a(id).position_at(now);
                packets.extend(ar.shoot(
                    id,
                    386411,
                    pos,
                    my_pos,
                    now,
                    Dec::ZERO,
                    Shot {
                        school: School::Physical,
                        target: Some(id),
                        power: Some(f.attacker_ap.unwrap_or(Dec::ZERO)),
                        through_walls: true,
                        ..Default::default()
                    },
                ));
            }
        }
        packets
    }
}

impl Kit for Tsubasa {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn name(&self) -> &'static str {
        "TsubasaActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1)
    }

    fn notified_of_silence(&self) -> bool {
        true
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_delta(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(
            slot_id(slot),
            slot,
            if slot == 1 { s.e_count as i8 } else { -1 },
            end,
            if slot == 1 { s.e_next_charge.max(0) as u64 } else { 0 },
        );
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.ready = None;
            s.dash = None;
            s.reflections.clear();
            s.reflect_used = 0;
        }
        ar.am(id).mp = 150;
        let mut packets = vec![Scene {
            mp: vec![W::default().u32(id).i32(150).done()],
            ..Default::default()
        }
        .packet()];
        packets.extend(ar.b(id, 386101, now, None));
        packets
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.dash.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(386301).done()));
            packets.extend(ar.remove_buff(id, 386311, now, false));
            packets.extend(ar.remove_buff(id, 386312, now, false));
        }
        if stm(ar, id).dash.take().is_some() {
            let pos = ar.stop_position(id, now, None);
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
                a.forced_until = now;
            }
            packets.push(
                Scene {
                    moves: vec![move_event(pos, 0, 5, id)],
                    ..Default::default()
                }
                .packet(),
            );
            for t in [386202, 386221, 386231] {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let Some(row) = table_row("BuffTemplate_table.xml", &[("nBuffId", template)]) else {
            return vec![];
        };
        let eff = row.i("nEffectType");
        let mask = row.i("fEffectValB");
        let s = st(ar, id);
        let sealed = (s.ready.is_some() && (mask == 0 || (mask & 4) != 0))
            || (s.dash.is_some() && (mask == 0 || (mask & 2) != 0));
        if eff == 30 || (matches!(eff, 35 | 66) && sealed) {
            self.interrupt(ar, id, now, eff == 30)
        } else {
            vec![]
        }
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let add = ar.skill_cooldown(id, 6000, None);
            let s = stm(ar, id);
            s.e_count = (s.e_count + 1).min(2);
            s.e_next_charge = if s.e_count < 2 {
                s.e_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 1, false));
        }
        let gen = ar.a(id).generation;
        stm(ar, id)
            .reflections
            .retain(|r| r.end > now && r.generation == gen);
        packets
    }

    fn try_reflect_projectile(&self, ar: &mut Arena, id: u32, f: &Flight, now: i64) -> bool {
        let version = ar.a(id).buff_versions.get(&386111).copied().unwrap_or(0);
        if !ar.has_buff(id, 386111, now) || st(ar, id).reflect_used == version {
            return false;
        }
        stm(ar, id).reflect_used = version;
        let gen = ar.a(id).generation;
        let power = f.attacker_ap.unwrap_or(Dec::ZERO).to_string();
        ar.qc(
            id,
            now,
            "tsubasa_reflect",
            json!([gen, power, now + 2000, f.reflected, version]),
        );
        true
    }

    fn handle(
        &self,
        ar: &mut Arena,
        id: u32,
        message: u16,
        payload: &[u8],
        now: i64,
    ) -> Option<Packets> {
        if message == 510 {
            let mut packets = Vec::new();
            if payload.len() >= 12 {
                let sid = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                if sid == ar.scene_id {
                    let x = i16::from_le_bytes([payload[8], payload[9]]) as f64;
                    let y = i16::from_le_bytes([payload[10], payload[11]]) as f64;
                    packets.extend(Self::reflect_reply(ar, id, (x, y), now));
                }
            }
            return Some(packets);
        }
        if message == 514 && payload.len() >= 8 && st(ar, id).dash.is_some() {
            let sid = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
            let x = i16::from_le_bytes([payload[4], payload[5]]) as f64;
            let y = i16::from_le_bytes([payload[6], payload[7]]) as f64;
            if sid == ar.scene_id {
                if let Some(dash) = stm(ar, id).dash.as_mut() {
                    dash.dest = (x, y);
                }
            }
            return Some(vec![]);
        }
        None
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 386411 {
            if !ar.a(id).alive() || ar.a(id).generation != f.source_generation {
                return Some(vec![expired(f.id)]);
            }
            let start = f.pos;
            let dest = ar.a(id).position_at(now);
            let step = (f.speed as f64 * (now - f.previous) as f64 / 1000.0
                / dist(start, dest).max(1.0))
            .min(1.0);
            let end = point_at(start, dest, step);
            let mut packets = Vec::new();
            if dest != f.end {
                let body = W::default()
                    .u32(f.id)
                    .i16(pyround(start.0) as i16)
                    .i16(pyround(start.1) as i16)
                    .i16(pyround(dest.0) as i16)
                    .i16(pyround(dest.1) as i16)
                    .done();
                packets.push(Packet::new(1562, body));
            }
            f.pos = end;
            f.end = dest;
            let prev_pos = ar.a(id).position_at(f.previous);
            let caught = circle_contact(start, end, prev_pos, dest, 48.0).is_some();
            if caught || now >= f.finish {
                packets.push(expired(f.id));
                if caught && !st(ar, id).caught.contains(&f.id) {
                    stm(ar, id).caught.insert(f.id);
                    let cur_cd = ar.a(id).cooldowns.get(&10).copied().unwrap_or(0);
                    let rem = (cur_cd - now).max(0);
                    let new_cd = now + pyround(to_f64(d(rem) * dl(".75")));
                    ar.am(id).cooldowns.insert(10, new_cd);
                    packets.extend(ar.add_shield(id, 386413, f.power * dl("1.5"), now, None, None));
                    packets.extend(Self::resource_delta(ar, id, 50));
                    packets.extend(ar.b(id, 386111, now, None));
                    packets.push(self.cooldown(ar, id, 10, false));
                }
                return Some(packets);
            }
            f.previous = now;
            ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
            return Some(packets);
        }
        if f.template == 386110 {
            let Some(tid) = f.target else {
                return Some(vec![expired(f.id)]);
            };
            if !ar.has(tid)
                || !ar.a(tid).alive()
                || Some(ar.a(tid).generation) != f.target_generation
            {
                return Some(vec![expired(f.id)]);
            }
            let start = f.pos;
            let dest = ar.a(tid).position_at(now);
            let step = (f.speed as f64 * (now - f.previous) as f64 / 1000.0
                / dist(start, dest).max(1.0))
            .min(1.0);
            let end = point_at(start, dest, step);
            let mut packets = Vec::new();
            if dest != f.end {
                let body = W::default()
                    .u32(f.id)
                    .i16(pyround(start.0) as i16)
                    .i16(pyround(start.1) as i16)
                    .i16(pyround(dest.0) as i16)
                    .i16(pyround(dest.1) as i16)
                    .done();
                packets.push(Packet::new(1562, body));
            }
            f.pos = end;
            f.end = dest;
            let wall = ar.geometry.wall_contact(start, end, 0.0, &[], true);
            let bid = f.context.get("bounce").and_then(|v| v.as_u64());
            let visited = bid
                .and_then(|b| st(ar, id).bounces.get(&b).map(|x| x.visited.clone()))
                .unwrap_or_default();
            let mut contacts: Vec<(f64, u32)> = Vec::new();
            for other in ar.enemies(id, false) {
                if visited.contains(&(other, ar.a(other).generation)) {
                    continue;
                }
                if let Some(h) =
                    ar.actor_contact(start, end, other, f.previous, now, TANK_CONTACT_RADIUS)
                {
                    if wall.map_or(true, |w| h < w) {
                        contacts.push((h, other));
                    }
                }
            }
            if !contacts.is_empty() {
                contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                let other = contacts[0].1;
                let blocked = ar.projectile_blocked(id, other, now);
                if !blocked {
                    packets.extend(Self::hit(ar, id, &f, other, now));
                }
                packets.push(if blocked { expired(f.id) } else { blown(f.id) });
                return Some(packets);
            }
            if wall.is_some() || now >= f.finish {
                packets.push(expired(f.id));
                return Some(packets);
            }
            f.previous = now;
            ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
            return Some(packets);
        }
        let pierce = f.template == 386301;
        let radius = if pierce { 132.0 } else { 36.0 };
        Some(piercing_step(ar, id, f, now, &Self::hit, pierce, radius))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "tsubasa_reflect" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let power = ds(data[1].as_str().unwrap_or("0"));
                let end = data[2].as_i64().unwrap_or(0);
                let reflected = data[3].as_bool().unwrap_or(false);
                let version = data[4].as_i64().unwrap_or(0);
                let mut packets = Vec::new();
                if ar.a(id).buff_versions.get(&386111).copied() == Some(version) {
                    packets.extend(ar.remove_buff(id, 386111, now, false));
                }
                if reflected || !ar.a(id).alive() || ar.a(id).generation != gen {
                    return packets;
                }
                stm(ar, id).reflections.push(ReflectReq {
                    generation: gen,
                    power,
                    end,
                });
                if ar.a(id).human() {
                    packets.push(Packet::new(1590, vec![]).private(id));
                    return packets;
                }
                let dest = ar
                    .bots
                    .brains
                    .get(&id)
                    .and_then(|b| b.aim)
                    .unwrap_or_else(|| ar.a(id).position_at(now));
                packets.extend(Self::reflect_reply(ar, id, dest, now));
                packets
            }
            "tsubasa_space" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let mut packets = ar.remove_buff(id, 386311, now, false);
                packets.extend(ar.remove_buff(id, 386312, now, false));
                packets.extend(ar.sync_speed(id, now));
                let pos = ar.a(id).position_at(now);
                packets.extend(ar.shoot(
                    id,
                    386301,
                    pos,
                    cast.dest,
                    now,
                    cast.power * dl("2.94"),
                    Shot {
                        school: School::Physical,
                        through_walls: true,
                        ..Default::default()
                    },
                ));
                packets
            }
            "tsubasa_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).dash.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let mut packets = Vec::new();
                if !cast.bounced {
                    let mut contacts: Vec<(f64, u32)> = Vec::new();
                    for tid in ar.ids() {
                        if tid == id
                            || !ar.a(tid).alive()
                            || ar.a(tid).info.int("npc_template") != 0
                            || ar.is_untargetable(tid)
                        {
                            continue;
                        }
                        if let Some(h) =
                            ar.actor_contact(start, end, tid, cast.previous, now, TANK_CONTACT_RADIUS)
                        {
                            contacts.push((h, tid));
                        }
                    }
                    if !contacts.is_empty() {
                        contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                        let target = contacts[0].1;
                        cast.bounced = true;
                        if ar.a(target).camp != ar.a(id).camp {
                            packets.extend(ar.b(id, 386211, now, Some(target)));
                        }
                        packets.extend(ar.remove_buff(id, 386202, now, false));
                        packets.extend(ar.b(id, 386231, now, None));
                        let bounce = ar.stop_position(id, now, Some(end));
                        if bounce != end {
                            packets.push(stop_move(ar.scene_id, id, bounce));
                        }
                        let bdest = aimed(bounce, cast.dest, 300.0, true);
                        let duration = ar.set_motion(id, bounce, bdest, 720, now, 3, false);
                        cast.finish = now + duration;
                        let mdest = ar.a(id).motion.map(|m| m.1).unwrap_or(bdest);
                        packets.push(
                            Scene {
                                moves: vec![move_event(mdest, 720, 3, id)],
                                ..Default::default()
                            }
                            .packet(),
                        );
                    }
                }
                if now >= cast.finish {
                    let (body, stopped) = prepare_displacement(ar, id, now, false, false);
                    let pos = if !stopped.is_empty() { body } else { end };
                    {
                        let a = ar.am(id);
                        a.position = pos;
                        a.motion = None;
                        a.forced_until = now;
                    }
                    stm(ar, id).dash = None;
                    packets.extend(stopped);
                    for t in [386202, 386221, 386231] {
                        packets.extend(ar.remove_buff(id, t, now, false));
                    }
                    packets.extend(ar.sync_speed(id, now));
                    return packets;
                }
                cast.previous = now;
                let next_due = (now + 20).min(cast.finish);
                stm(ar, id).dash = Some(cast);
                ar.qc(id, next_due, kind, json!(serial));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(
        &self,
        ar: &mut Arena,
        id: u32,
        slot: u8,
        start: P,
        dest: P,
        _target_id: u32,
        now: i64,
    ) -> Packets {
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || now < ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0)
            || start == dest
        {
            return vec![];
        }
        let cost = match slot {
            0 => 0,
            1 => 50,
            2 => 50,
            10 => 25,
            _ => 0,
        };
        if ar.a(id).mp < cost || (slot == 1 && st(ar, id).e_count <= 0) {
            return vec![];
        }
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 3000,
            2 => 30000,
            10 => 8000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let power = ar.combat_stat(id, "iAttack", now);
        let mut packets = Self::resource_delta(ar, id, -cost);
        packets.push(self.cooldown(ar, id, slot, false));
        if slot == 0 {
            let bid = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).bounces.insert(
                bid,
                BounceCtx {
                    count: 0,
                    visited: HashSet::new(),
                    generation: gen,
                },
            );
            packets.extend(ar.shoot(
                id,
                386100,
                start,
                dest,
                now,
                power * dl("1.5"),
                Shot {
                    school: School::Physical,
                    basic: true,
                    speed_multiplier: 1.5,
                    context: json!({ "bounce": bid }),
                    ..Default::default()
                },
            ));
            return packets;
        }
        if slot == 10 {
            packets.extend(ar.shoot(
                id,
                386401,
                start,
                dest,
                now,
                power * dl("1.58"),
                Shot {
                    school: School::Physical,
                    through_walls: true,
                    ..Default::default()
                },
            ));
            return packets;
        }
        let serial = next_serial(ar, id);
        let gen = ar.a(id).generation;
        let mut stopped = Vec::new();
        if slot == 2 {
            let (body, stp) = prepare_displacement(ar, id, now, false, false);
            let pos = if !stp.is_empty() { body } else { start };
            stopped = stp;
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
            }
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                generation: gen,
                dest,
                power,
            });
            packets.extend(ar.buff(id, 386311, now, None, Some(500), None, false));
            packets.extend(ar.buff(id, 386312, now, None, Some(500), None, false));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 386301, start, dest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            ar.qc(id, now + 500, "tsubasa_space", json!(serial));
        } else {
            let add = ar.skill_cooldown(id, 6000, None);
            {
                let s = stm(ar, id);
                s.e_count -= 1;
                if s.e_next_charge == 0 {
                    s.e_next_charge = now + add;
                }
            }
            let intended = aimed(start, dest, 300.0, true);
            let (body, correction) = prepare_displacement(ar, id, now, false, false);
            let body = if correction.is_empty() { start } else { body };
            let duration = ar.set_motion(id, body, intended, 720, now, 3, false);
            let finish = now + duration;
            ar.am(id).forced_until = finish;
            stm(ar, id).dash = Some(DashCast {
                serial,
                generation: gen,
                dest,
                finish,
                previous: now,
                bounced: false,
            });
            packets.extend(ar.b(id, 386111, now, None));
            packets.extend(ar.b(id, 386232, now, None));
            packets.extend(ar.b(id, 386202, now, None));
            packets.extend(ar.buff(id, 386221, now, None, Some(duration + 500), None, false));
            packets.extend(correction);
            let mdest = ar.a(id).motion.map(|m| m.1).unwrap_or(intended);
            packets.push(
                Scene {
                    moves: vec![move_event(mdest, 720, 3, id)],
                    skills: vec![ar.skill_ev(id, 386201, start, dest, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.push(self.cooldown(ar, id, 1, false));
            ar.qc(id, now + duration.min(20), "tsubasa_dash", json!(serial));
        }
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}
