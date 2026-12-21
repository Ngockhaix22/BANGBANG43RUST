//! Port of `server/saitama_actions.py`.
//! kit: 10000102 Saitama

use super::super::arena::{Actor, Arena, Dmg, Motion, Shot};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{accept_water_reclip, aimed, in_cone, prepare_displacement};
use super::super::num::{dl, ds, Dec, HitResult, School};
use super::super::protocol::{move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 377100), (1, 377201), (2, 377301), (10, 377401)];
const CHARGE_BUFFS: [i64; 5] = [377321, 377322, 377323, 377324, 377325];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    slot: u8,
    skill: u32,
    begin: i64,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    end: i64,
    previous: i64,
    power: Dec,
}

#[derive(Clone)]
struct WallPush {
    target: u32,
    target_generation: u32,
    source_generation: u32,
    motion: Option<Motion>,
    water_origin: Option<Motion>,
    end: i64,
    wall: bool,
}

#[derive(Default)]
struct State {
    serial: u64,
    stacks: i64,
    received: Dec,
    proc_basic_end: i64,
    proc_skill_end: i64,
    ready: Option<ReadyCast>,
    dash: Option<DashCast>,
    serious: Option<u64>,
    walls: HashMap<u64, WallPush>,
    suppress_damage_proc: bool,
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

pub struct Saitama;

impl Saitama {
    fn resource_delta(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let max_mp = ar.a(id).stat_i("iMp");
        let old = ar.a(id).mp;
        let new_mp = (old + delta).clamp(0, max_mp);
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

    fn stack(ar: &mut Arena, id: u32, count: i64, now: i64) -> Packets {
        if !ar.a(id).alive() || st(ar, id).serious.is_some() || count <= 0 {
            return vec![];
        }
        let cur = st(ar, id).stacks;
        if cur > 0 && !ar.has_buff(id, 377110 + cur, now) {
            stm(ar, id).stacks = 0;
        }
        let mut packets = Vec::new();
        for t in 377111..377121 {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        let new_stacks = (st(ar, id).stacks + count).min(10);
        stm(ar, id).stacks = new_stacks;
        packets.extend(ar.b(id, 377110 + new_stacks, now, None));
        if new_stacks == 10 {
            let serial = next_serial(ar, id);
            stm(ar, id).serious = Some(serial);
            for t in [377121, 377122, 377123, 377124, 377126, 377127, 377128] {
                packets.extend(ar.b(id, t, now, None));
            }
            ar.qc(id, now + 500, "saitama_heal", json!([serial, 1]));
        }
        packets
    }

    fn clear_charge(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for t in CHARGE_BUFFS {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.push(Saitama.cooldown(ar, id, 2, true));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn push(ar: &mut Arena, id: u32, target: u32, direction: P, now: i64) -> Packets {
        if !ar.a(target).alive() || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let current = ar.a(target).position_at(now);
        let start = ar.stop_position(target, now, None);
        let mut dest = aimed(
            start,
            (start.0 + direction.0, start.1 + direction.1),
            360.0,
            true,
        );
        let wall = ar.geometry.wall_contact(start, dest, 36.0, &[], false);
        if let Some(w) = wall {
            dest = point_at(start, dest, (w - 0.0001).max(0.0));
        }
        let requested = dest;
        if start != current {
            let t = ar.am(target);
            t.position = start;
            t.motion = None;
        }
        let tk = ar.a(target).kit;
        let mut packets = tk.interrupt(ar, target, now, false);
        if start != current {
            packets.push(stop_move(ar.scene_id, target, start));
        }
        let duration = ar.set_motion(target, start, dest, 960, now, 1, false);
        ar.am(target).forced_until = now + duration;
        let tmot = ar.a(target).motion;
        let mdest = tmot.map(|m| m.1).unwrap_or(dest);
        let hit_wall = wall.is_some() || dist(requested, mdest) > 0.1;
        let serial = next_serial(ar, id);
        let tgen = ar.a(target).generation;
        let sgen = ar.a(id).generation;
        stm(ar, id).walls.insert(
            serial,
            WallPush {
                target,
                target_generation: tgen,
                source_generation: sgen,
                motion: tmot,
                water_origin: tmot,
                end: now + duration,
                wall: hit_wall,
            },
        );
        ar.qc(id, now + duration.min(20), "saitama_wall", json!(serial));
        packets.extend(ar.b(id, 377303, now, Some(target)));
        packets.push(
            Scene {
                moves: vec![move_event(mdest, 960, 1, target)],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn release(ar: &mut Arena, id: u32, serial: u64, now: i64) -> Packets {
        let Some(cast) = st(ar, id).ready.clone() else {
            return vec![];
        };
        if cast.serial != serial || !ar.a(id).alive() {
            return vec![];
        }
        stm(ar, id).ready = None;
        let fraction = ((now - cast.begin) as f64 / 3000.0).clamp(0.0, 1.0);
        let radius = 240.0 + 360.0 * fraction;
        let frac_dec = ds(&format!("{fraction}"));
        let power = cast.power * dl("1.58") * (Dec::ONE + frac_dec);
        let start = ar.a(id).position_at(now);
        let dest = cast.dest;
        let mut packets = Self::clear_charge(ar, id, now);
        packets.push(Packet::new(1583, W::default().u32(id).u32(377301).done()));
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, 377301, start, dest, 0, 0)],
                ..Default::default()
            }
            .packet(),
        );
        for target in ar.enemies(id, true) {
            if in_cone(ar.a(target).position_at(now), start, dest, radius, 60.0) {
                let (dp, _) = ar.damage(
                    id,
                    power,
                    now,
                    Dmg {
                        target: Some(target),
                        ..Default::default()
                    },
                );
                packets.extend(dp);
                if ar.pk_finished() {
                    return packets;
                }
                packets.extend(Self::push(
                    ar,
                    id,
                    target,
                    (dest.0 - start.0, dest.1 - start.1),
                    now,
                ));
            }
        }
        packets
    }
}

impl Kit for Saitama {
    fn name(&self) -> &'static str {
        "SaitamaActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_delta(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let is_charge = slot == 2 && st(ar, id).ready.as_ref().map_or(false, |r| r.slot == 2);
        let skill = if is_charge { 377311 } else { slot_id(slot) };
        let end = if skill == 377311 {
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
        let max_mp = ar.a(id).stat_i("iMp");
        ar.am(id).mp = max_mp;
        {
            let s = stm(ar, id);
            s.stacks = 0;
            s.received = Dec::ZERO;
            s.serious = None;
            s.dash = None;
            s.ready = None;
            s.proc_basic_end = 0;
            s.proc_skill_end = 0;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "saitama_energy", json!(gen));
        let mut packets = Vec::new();
        for t in [377101, 377102, 377103] {
            packets.extend(ar.b(id, t, now, None));
        }
        packets.push(self.cooldown(ar, id, 2, true));
        packets.push(
            Scene {
                mp: vec![W::default().u32(id).i32(max_mp as i32).done()],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        let s = st(ar, id);
        s.serious.is_some() || s.ready.as_ref().map_or(false, |r| r.slot == 2)
    }

    fn after_damage_dealt(
        &self,
        ar: &mut Arena,
        id: u32,
        _target: u32,
        lost: bool,
        _killed: bool,
        basic: bool,
        now: i64,
    ) -> Packets {
        if st(ar, id).suppress_damage_proc {
            return vec![];
        }
        let current = ar
            .current_flight
            .as_ref()
            .map_or(true, |f| f.source_generation == ar.a(id).generation);
        if !(lost && current && ar.a(id).alive()) {
            return vec![];
        }
        let mut packets = Vec::new();
        if basic {
            packets.extend(Self::resource_delta(ar, id, 5));
        }
        let end = if basic {
            st(ar, id).proc_basic_end
        } else {
            st(ar, id).proc_skill_end
        };
        if now >= end {
            let next_end = now + if basic { 150 } else { 500 };
            if basic {
                stm(ar, id).proc_basic_end = next_end;
            } else {
                stm(ar, id).proc_skill_end = next_end;
            }
            if st(ar, id).serious.is_some() {
                packets.extend(Self::resource_delta(ar, id, 10));
            } else {
                packets.extend(Self::stack(ar, id, 1, now));
            }
        }
        packets
    }

    fn on_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        hit: &HitResult,
        now: i64,
        _school: School,
        _reflected: bool,
        _attacker_ap: Dec,
    ) -> Packets {
        if !ar.a(id).alive() || hit.hp_loss <= Dec::ZERO {
            return vec![];
        }
        stm(ar, id).received += hit.hp_loss;
        let step = ar.a(id).max_hp * dl(".05");
        let count_dec = (st(ar, id).received / step).floor();
        stm(ar, id).received -= count_dec * step;
        let count = count_dec.to_string().parse::<i64>().unwrap_or(0);
        Self::stack(ar, id, count, now)
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if ar.a(id).alive() && st(ar, id).ready.as_ref().map_or(false, |r| r.slot == 2) {
            return vec![];
        }
        let mut packets = Vec::new();
        if let Some(ready) = stm(ar, id).ready.take() {
            packets.push(Packet::new(
                1583,
                W::default().u32(id).u32(ready.skill).done(),
            ));
            packets.extend(Self::clear_charge(ar, id, now));
        }
        if stm(ar, id).dash.take().is_some() {
            let pos = ar.a(id).position_at(now);
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
                a.forced_until = now;
            }
            packets.extend(ar.remove_buff(id, 377202, now, false));
        }
        if !ar.a(id).alive() {
            let s = stm(ar, id);
            s.serious = None;
            s.stacks = 0;
            s.received = Dec::ZERO;
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if let Some(slot) = st(ar, id).ready.as_ref().map(|r| r.slot) {
            if slot != 2 && ar.skill_sealed(id, slot, now) {
                return self.interrupt(ar, id, now, false);
            }
        }
        vec![]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "saitama_energy" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || gen != ar.a(id).generation {
                    return vec![];
                }
                ar.qc(id, now + 3000, kind, json!(gen));
                Self::resource_delta(ar, id, 10)
            }
            "saitama_heal" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                if st(ar, id).serious != Some(serial) || !ar.a(id).alive() {
                    return vec![];
                }
                let missing = ar.a(id).max_hp - ar.a(id).hp;
                let mut packets = ar.restore_hp(id, missing * dl(".05"), now);
                if index < 6 {
                    ar.qc(id, now + 500, kind, json!([serial, index + 1]));
                } else {
                    {
                        let s = stm(ar, id);
                        s.serious = None;
                        s.stacks = 0;
                    }
                    for t in 377111..377130 {
                        packets.extend(ar.remove_buff(id, t, now, false));
                    }
                    packets.extend(ar.b(id, 377141, now, None));
                }
                packets
            }
            "saitama_wall" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).walls.get(&serial).cloned() else {
                    return vec![];
                };
                if !ar.has(cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                {
                    stm(ar, id).walls.remove(&serial);
                    return vec![];
                }
                if ar.a(cast.target).motion != cast.motion {
                    let ok = ar.a(cast.target).motion.is_some()
                        && ar.a(cast.target).motion_kind == 1
                        && ar.a(cast.target).motion.unwrap().3 <= cast.end
                        && ar.has_buff(cast.target, 377303, now)
                        && accept_water_reclip(ar, cast.target, cast.motion, &mut cast.water_origin);
                    if ok {
                        let m = ar.a(cast.target).motion;
                        cast.motion = m;
                        cast.end = m.unwrap().3;
                        cast.wall = true;
                        stm(ar, id).walls.insert(serial, cast.clone());
                    } else {
                        stm(ar, id).walls.remove(&serial);
                        return ar.remove_buff(cast.target, 377303, now, false);
                    }
                }
                if now < cast.end {
                    ar.qc(id, (now + 20).min(cast.end), kind, json!(serial));
                    return vec![];
                }
                stm(ar, id).walls.remove(&serial);
                let mut packets = ar.remove_buff(cast.target, 377303, now, false);
                if cast.wall {
                    let missing = ar.a(cast.target).max_hp - ar.a(cast.target).hp;
                    let suppress = ar.a(id).generation != cast.source_generation;
                    if suppress {
                        stm(ar, id).suppress_damage_proc = true;
                    }
                    let (dp, _) = ar.damage(
                        id,
                        missing * dl(".5"),
                        now,
                        Dmg {
                            target: Some(cast.target),
                            ..Default::default()
                        },
                    );
                    if suppress {
                        stm(ar, id).suppress_damage_proc = false;
                    }
                    packets.extend(dp);
                    packets.extend(ar.b(id, 377332, now, Some(cast.target)));
                }
                packets
            }
            "saitama_release" => Self::release(ar, id, data.as_u64().unwrap_or(0), now),
            "saitama_ready" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let start = ar.a(id).position_at(now);
                let dest = cast.dest;
                let mut packets = ar.sync_speed(id, now);
                if cast.slot == 1 {
                    let ddest = aimed(start, dest, 480.0, true);
                    let duration = ar.set_motion(id, start, ddest, 960, now, 3, false);
                    ar.am(id).forced_until = now + duration;
                    let dserial = next_serial(ar, id);
                    stm(ar, id).dash = Some(DashCast {
                        serial: dserial,
                        end: now + duration,
                        previous: now,
                        power: cast.power,
                    });
                    ar.qc(id, now + duration.min(20), "saitama_dash", json!(dserial));
                    packets.extend(ar.buff(id, 377202, now, None, Some(duration), None, false));
                    let mdest = ar.a(id).motion.map(|m| m.1).unwrap_or(ddest);
                    packets.push(
                        Scene {
                            moves: vec![move_event(mdest, 960, 3, id)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                    return packets;
                }
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 377401, start, dest, 0, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                let mut count = 0i64;
                for target in ar.enemies(id, true) {
                    if !in_cone(ar.a(target).position_at(now), start, dest, 360.0, 60.0) {
                        continue;
                    }
                    let (more, lost) = ar.damage(
                        id,
                        cast.power * dl("1.75"),
                        now,
                        Dmg {
                            target: Some(target),
                            ..Default::default()
                        },
                    );
                    packets.extend(more);
                    if lost {
                        count += 1;
                    }
                    if ar.pk_finished() {
                        return packets;
                    }
                    packets.extend(ar.b(id, 377403, now, Some(target)));
                    if ar.a(target).alive() && !ar.cc_immune(target, now, false) {
                        let (origin, stopped) = prepare_displacement(ar, target, now, true, false);
                        packets.extend(stopped);
                        let end = aimed(origin, aimed(start, dest, 360.0, false), 120.0, false);
                        let dur = ar.set_motion(target, origin, end, 720, now, 1, false);
                        ar.am(target).forced_until = now + dur;
                        let mdest = ar.a(target).motion.map(|m| m.1).unwrap_or(end);
                        packets.push(
                            Scene {
                                moves: vec![move_event(mdest, 720, 1, target)],
                                ..Default::default()
                            }
                            .packet(),
                        );
                    }
                }
                packets.extend(Self::stack(ar, id, (count - 1).max(0), now));
                packets
            }
            "saitama_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let mut hits: Vec<(f64, u32)> = Vec::new();
                for t in ar.enemies(id, false) {
                    if let Some(h) =
                        ar.actor_contact(start, end, t, cast.previous, now, TANK_CONTACT_RADIUS)
                    {
                        hits.push((h, t));
                    }
                }
                let mut done = ar.a(id).motion.map_or(true, |m| now >= m.3) || now >= cast.end;
                let mut packets = Vec::new();
                if !hits.is_empty() {
                    hits.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                    let h = hits[0].0;
                    let ip = point_at(start, end, h);
                    let impact = (pyround(ip.0) as f64, pyround(ip.1) as f64);
                    let safe = ar.stop_position(id, now, Some(impact));
                    {
                        let a = ar.am(id);
                        a.position = safe;
                        a.motion = None;
                        a.forced_until = now;
                    }
                    done = true;
                    packets.push(stop_move(ar.scene_id, id, safe));
                    packets.push(
                        Scene {
                            moves: vec![move_event(safe, 0, 5, id)],
                            skills: vec![ar.skill_ev(id, 377211, impact, impact, 0, 0)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                    for target in ar.enemies(id, true) {
                        if dist(impact, ar.a(target).position_at(now)) <= 144.0 {
                            let (dp, _) = ar.damage(
                                id,
                                cast.power * dl("2.25"),
                                now,
                                Dmg {
                                    target: Some(target),
                                    ..Default::default()
                                },
                            );
                            packets.extend(dp);
                            packets.extend(ar.b(id, 377212, now, Some(target)));
                        }
                    }
                }
                if done {
                    stm(ar, id).dash = None;
                    packets.extend(ar.remove_buff(id, 377202, now, false));
                } else {
                    if let Some(dc) = stm(ar, id).dash.as_mut() {
                        dc.previous = now;
                    }
                    ar.qc(id, (now + 20).min(cast.end), kind, json!(serial));
                }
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
        if let Some(serial) = st(ar, id)
            .ready
            .as_ref()
            .filter(|r| r.slot == 2 && slot == 2 && ar.a(id).alive())
            .map(|r| r.serial)
        {
            return Self::release(ar, id, serial, now);
        }
        let cost = match slot {
            0 => 0,
            1 => 15,
            2 => 60,
            10 => 25,
            _ => 0,
        };
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
            || ar.a(id).mp < cost
            || start == dest
        {
            return vec![];
        }
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 15000,
            10 => 8000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = Self::resource_delta(ar, id, -cost);
        packets.push(self.cooldown(ar, id, slot, false));
        if slot == 0 {
            let power = ar.combat_stat(id, "iAttack", now);
            packets.extend(ar.shoot(
                id,
                377100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Physical,
                    basic: true,
                    ..Default::default()
                },
            ));
            return packets;
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let (body, handoff) = prepare_displacement(ar, id, now, false, false);
        let body = if handoff.is_empty() { start } else { body };
        {
            let a = ar.am(id);
            a.position = body;
            a.motion = None;
        }
        let serial = next_serial(ar, id);
        let gen = ar.a(id).generation;
        let skill = slot_id(slot);
        stm(ar, id).ready = Some(ReadyCast {
            serial,
            slot,
            skill,
            begin: now,
            dest,
            power,
            generation: gen,
        });
        if slot == 2 {
            for t in CHARGE_BUFFS {
                packets.extend(ar.b(id, t, now, None));
            }
            packets.push(self.cooldown(ar, id, 2, true));
        }
        let delay = match slot {
            1 => 100,
            2 => 3000,
            _ => 300,
        };
        ar.qc(
            id,
            now + delay,
            if slot == 2 { "saitama_release" } else { "saitama_ready" },
            json!(serial),
        );
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, skill, start, dest, 0, 1)],
                ..Default::default()
            }
            .packet(),
        );
        packets.extend(ar.sync_speed(id, now));
        packets.extend(handoff);
        packets
    }
}
