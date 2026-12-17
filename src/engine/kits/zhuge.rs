//! Port of `server/zhuge_actions.py` (`ZhugeActions`).
//! kit: 10000084 Zhuge

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::{buff, skill, Row, RowExt};
use super::super::geometry::{dist, P};
use super::super::melee::{piercing_step, prepare_displacement};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, move_event, props, skill_event};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [[(u8, u32); 4]; 3] = [
    [(0, 358100), (1, 358501), (2, 358601), (10, 358401)],
    [(0, 358100), (1, 358201), (2, 358301), (10, 358101)],
    [(0, 358100), (1, 358801), (2, 358901), (10, 358701)],
];

fn slot_id(weather: usize, slot: u8) -> u32 {
    SLOTS[weather].iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct AssistMark {
    end: i64,
    generation: u32,
}

#[derive(Clone)]
struct LandingCast {
    target: u32,
    target_generation: u32,
    power: Dec,
    generation: u32,
    end: i64,
    lifted: bool,
}

#[derive(Clone)]
struct CounterCast {
    target: u32,
    target_generation: u32,
    generation: u32,
    power: Dec,
    version: i64,
}

#[derive(Clone)]
struct AreaCast {
    id: u32,
    pos: P,
    power: Dec,
    generation: u32,
    warning: u32,
    ids: Vec<u32>,
}

#[derive(Default)]
struct State {
    serial: u64,
    weather: usize,
    assists: HashMap<(u32, u32), AssistMark>,
    hitting: Option<(u32, u32)>,
    guard_version: i64,
    blocked_attacks: Vec<(u32, u64)>,
    landings: HashMap<u64, LandingCast>,
    counters: HashMap<u64, CounterCast>,
    areas: HashMap<u64, AreaCast>,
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

pub struct Zhuge;

impl Zhuge {
    fn resource_impl(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let before = ar.a(id).mp;
        let next = (before + delta).clamp(0, 100);
        ar.am(id).mp = next;
        if before != next {
            vec![Scene { mp: vec![W::default().u32(id).i32(next as i32).done()], ..Default::default() }.packet()]
        } else {
            vec![]
        }
    }

    fn deal(
        ar: &mut Arena,
        id: u32,
        target: u32,
        raw: Dec,
        now: i64,
        generation: u32,
        basic: bool,
        periodic: bool,
    ) -> (Packets, bool) {
        let current = ar.a(id).alive() && ar.a(id).generation == generation;
        let tgen = ar.a(target).generation;
        stm(ar, id).hitting = if current { Some((target, tgen)) } else { None };
        let (packets, lost) = ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, basic, periodic, ..Default::default() });
        stm(ar, id).hitting = None;
        if lost && current && ar.a(target).alive() && !ar.a(target).info.npc() {
            stm(ar, id).assists.insert((target, tgen), AssistMark { end: now + 5000, generation });
        }
        (packets, lost)
    }

    fn guard(
        ar: &mut Arena,
        id: u32,
        key: (u32, u64),
        source: Option<u32>,
        now: i64,
        basic: bool,
        periodic: bool,
    ) -> bool {
        if periodic {
            return false;
        }
        if st(ar, id).blocked_attacks.contains(&key) {
            return true;
        }
        let Some(src) = source else {
            return false;
        };
        if basic
            || !ar.has(src)
            || ar.a(src).camp == ar.a(id).camp
            || !ar.has_buff(id, 358921, now)
            || Some(st(ar, id).guard_version) != ar.a(id).buff_versions.get(&358921).copied()
        {
            return false;
        }
        let ver = ar.a(id).buff_versions.get(&358921).copied().unwrap_or(0);
        let s = stm(ar, id);
        s.guard_version = -1;
        s.blocked_attacks.push(key);
        if s.blocked_attacks.len() > 128 {
            let drop_n = s.blocked_attacks.len() - 128;
            s.blocked_attacks.drain(..drop_n);
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let serial = next_serial(ar, id);
        let cast = CounterCast {
            target: src,
            target_generation: ar.a(src).generation,
            generation: ar.a(id).generation,
            power,
            version: ver,
        };
        stm(ar, id).counters.insert(serial, cast);
        ar.qc(id, now, "zhuge_counter", json!(serial));
        true
    }

    fn bullet_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template == 358100 {
            return Self::deal(ar, id, target, f.raw, now, f.source_generation, true, false).0;
        }
        let packets = ar.buff(id, 358501, now, Some(target), None, None, false);
        if ar.effect_blocked_mut(target) {
            return packets;
        }
        let serial = next_serial(ar, id);
        let lifted = ar.has_buff(target, 358501, now);
        let target_gen = ar.a(target).generation;
        stm(ar, id).landings.insert(
            serial,
            LandingCast {
                target,
                target_generation: target_gen,
                power: f.power,
                generation: f.source_generation,
                end: now + 1000,
                lifted,
            },
        );
        ar.qc(id, now + 20, "zhuge_landing", json!(serial));
        packets
    }

    fn spawn_area(
        ar: &mut Arena,
        id: u32,
        template: u32,
        pos: P,
        now: i64,
        power: Dec,
        delay: i64,
        event: &str,
        generation: u32,
    ) -> (u64, Packets) {
        let (ident, pkt) = ar.add_object(id, template, pos);
        let serial = next_serial(ar, id);
        stm(ar, id).areas.insert(
            serial,
            AreaCast { id: ident, pos, power, generation, warning: 0, ids: Vec::new() },
        );
        ar.qc(id, now + delay, event, json!(serial));
        let created = if template != 358301 { vec![pkt] } else { ar.friendly(id, pkt) };
        (serial, created)
    }
}

impl Kit for Zhuge {
    fn name(&self) -> &'static str { "ZhugeActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(slot_id(st(ar, id).weather, slot), slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_impl(ar, id, delta))
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.weather = 0;
        s.assists.clear();
        s.hitting = None;
        s.guard_version = 0;
        s.blocked_attacks.clear();
        ar.am(id).mp = 100;
        let gen = ar.a(id).generation;
        ar.qc(id, now + 1000, "zhuge_energy", json!(gen));
        let mut packets = vec![Scene { mp: vec![W::default().u32(id).i32(100).done()], ..Default::default() }.packet()];
        for (slot, _) in SLOTS[0] {
            packets.push(self.cooldown(ar, id, slot, true));
        }
        for t in [358911, 358912, 358931, 358932] {
            packets.extend(ar.buff(id, t, now, None, None, None, false));
        }
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let key = (target, ar.a(target).generation);
        let mark = stm(ar, id).assists.remove(&key);
        if ar.a(id).alive()
            && ar.a(target).camp != ar.a(id).camp
            && !ar.a(target).info.npc()
            && (st(ar, id).hitting == Some(key)
                || mark.map_or(false, |m| m.end >= now && m.generation == ar.a(id).generation))
        {
            Self::resource_impl(ar, id, 30)
        } else {
            vec![]
        }
    }

    fn effect_blocked_mut(&self, ar: &mut Arena, id: u32) -> bool {
        let Some(key) = ar.damage_context else {
            return false;
        };
        if st(ar, id).blocked_attacks.contains(&key) {
            return true;
        }
        let basic = ar.current_flight.as_ref().map_or(ar.current_slot == Some(0), |f| f.basic);
        let now = ar.now();
        Self::guard(ar, id, key, Some(key.0), now, basic, false)
    }

    fn reject_buff_mut(&self, ar: &mut Arena, id: u32, row: &Row, source: u32, now: i64) -> bool {
        if ar.a(source).camp == ar.a(id).camp {
            return false;
        }
        if let Some(key) = ar.damage_context {
            if st(ar, id).blocked_attacks.contains(&key) {
                return true;
            }
        }
        let bid = row.i("nBuffId");
        if bid != 0 && ar.has_buff(id, bid, now) {
            return false;
        }
        let basic = ar.current_flight.as_ref().map_or(ar.current_slot == Some(0), |f| f.basic);
        if let Some(key) = ar.damage_context {
            Self::guard(ar, id, key, Some(source), now, basic, false)
        } else {
            false
        }
    }

    fn block_hit(
        &self,
        ar: &mut Arena,
        id: u32,
        key: (u32, u64),
        _amount: Dec,
        now: i64,
        basic: bool,
        periodic: bool,
        source: u32,
    ) -> (bool, Packets) {
        (Self::guard(ar, id, key, Some(source), now, basic, periodic), vec![])
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).assists.retain(|_, v| v.end > now);
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        let pierce = f.template == 358501;
        Some(piercing_step(ar, id, f, now, &Self::bullet_hit, pierce, 36.0))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "zhuge_energy" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || gen != ar.a(id).generation {
                    return vec![];
                }
                ar.qc(id, now + 1000, "zhuge_energy", json!(gen));
                Self::resource_impl(ar, id, 5)
            }
            "zhuge_landing" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).landings.get(&serial).cloned() else {
                    return vec![];
                };
                if !ar.has(cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                {
                    stm(ar, id).landings.remove(&serial);
                    return vec![];
                }
                if ar.has_buff(cast.target, 358501, now) || (!cast.lifted && now < cast.end) {
                    ar.qc(id, now + 20, "zhuge_landing", json!(serial));
                    return vec![];
                }
                stm(ar, id).landings.remove(&serial);
                let mut packets = ar.buff(id, 358503, now, Some(cast.target), None, None, false);
                packets.extend(Self::deal(ar, id, cast.target, cast.power * dl("1.73"), now, cast.generation, false, false).0);
                packets.extend(ar.buff(id, 358505, now, Some(cast.target), None, None, false));
                packets
            }
            "zhuge_counter" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = stm(ar, id).counters.remove(&serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                let mut packets = if ar.a(id).buff_versions.get(&358921).copied() == Some(cast.version) {
                    ar.remove_buff(id, 358921, now, false)
                } else {
                    vec![]
                };
                if ar.has(cast.target)
                    && ar.a(cast.target).alive()
                    && ar.a(cast.target).generation == cast.target_generation
                {
                    let pos = ar.a(id).position_at(now);
                    let tpos = ar.a(cast.target).position_at(now);
                    packets.push(Scene { skills: vec![skill_event(358921, pos, tpos, cast.target, id, 0)], ..Default::default() }.packet());
                    let keys: Vec<(u32, i64)> = ar.active_buffs.keys().copied().collect();
                    for (owner, tmpl) in keys {
                        if owner == cast.target && buff(tmpl).map_or(false, |r| r.i("nEffectType") == 54) {
                            packets.extend(ar.remove_buff(cast.target, tmpl, now, false));
                        }
                    }
                    packets.extend(Self::deal(ar, id, cast.target, cast.power * dl("1.17"), now, cast.generation, false, false).0);
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        return packets;
                    }
                    packets.extend(ar.buff(id, 358922, now, Some(cast.target), None, None, false));
                    packets.extend(ar.buff(id, 358923, now, Some(cast.target), Some(1000), None, false));
                }
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return packets;
                }
                let prev_ver = ar.a(id).buff_versions.get(&358925).copied();
                let sh_amt = ar.a(id).max_hp * dl(".3");
                packets.extend(ar.add_shield(id, 358924, sh_amt, now, None, None));
                packets.extend(ar.buff(id, 358925, now, None, None, None, false));
                packets.extend(ar.buff(id, 358926, now, None, None, None, false));
                packets.extend(Self::resource_impl(ar, id, 30));
                let ver = ar.a(id).buff_versions.get(&358925).copied();
                if ver != prev_ver && ar.has_buff(id, 358925, now) && ar.a(id).buff_sources.get(&358925) == Some(&id) {
                    let gen = ar.a(id).generation;
                    ar.qc(id, now + 1000, "zhuge_regen", json!([gen, ver.unwrap_or(0), 1]));
                }
                packets
            }
            "zhuge_regen" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let ver = data[1].as_i64().unwrap_or(0);
                let idx = data[2].as_i64().unwrap_or(0);
                if !ar.a(id).alive()
                    || ar.a(id).generation != gen
                    || ar.a(id).buff_versions.get(&358925).copied() != Some(ver)
                {
                    return vec![];
                }
                if idx < 2 {
                    ar.qc(id, now + 1000, "zhuge_regen", json!([gen, ver, idx + 1]));
                }
                let amt = ar.a(id).max_hp * dl(".05");
                let mut packets = ar.restore_hp(id, amt, now);
                packets.extend(Self::resource_impl(ar, id, 5));
                packets
            }
            "zhuge_thunder_e" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = stm(ar, id).areas.remove(&serial) else {
                    return vec![];
                };
                let mut packets = ar.remove_object(cast.id, true);
                for target in ar.enemies(id, true) {
                    if dist(cast.pos, ar.a(target).position_at(now)) > 120.0 {
                        continue;
                    }
                    let (hit, lost) = Self::deal(ar, id, target, cast.power * dl("1.81"), now, cast.generation, false, false);
                    packets.extend(hit);
                    if !ar.has_buff(target, 358205, now) {
                        packets.extend(ar.buff(id, 358204, now, Some(target), None, None, false));
                        packets.extend(ar.buff(id, 358205, now, Some(target), None, None, false));
                    }
                    if lost && ar.a(id).alive() && ar.a(id).generation == cast.generation {
                        packets.extend(ar.buff(id, 358203, now, None, None, None, false));
                    }
                }
                packets
            }
            "zhuge_wind_start" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).areas.get(&serial).cloned() else {
                    return vec![];
                };
                let mut packets = ar.remove_object(cast.id, true);
                let mut ids = Vec::new();
                for tmpl in [358602u32, 358603] {
                    let (ident, pkt) = ar.add_object(id, tmpl, cast.pos);
                    ids.push(ident);
                    packets.push(pkt);
                }
                if let Some(a) = stm(ar, id).areas.get_mut(&serial) {
                    a.ids = ids;
                }
                ar.qc(id, now + 1000, "zhuge_wind_tick", json!([serial, 1]));
                packets
            }
            "zhuge_wind_tick" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).areas.get(&serial).cloned() else {
                    return vec![];
                };
                let mut packets = Vec::new();
                for target in ar.enemies(id, true) {
                    if dist(cast.pos, ar.a(target).position_at(now)) > 196.0 {
                        continue;
                    }
                    packets.extend(ar.buff(id, 358604, now, Some(target), None, None, false));
                    packets.extend(ar.buff(id, 358607, now, Some(target), None, None, false));
                    packets.extend(Self::deal(ar, id, target, cast.power * dl("2.5"), now, cast.generation, false, true).0);
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        return packets;
                    }
                    if index == 3
                        && ar.a(target).alive()
                        && !ar.cc_immune(target, now, false)
                        && !ar.effect_blocked_mut(target)
                    {
                        let (origin, stopped) = prepare_displacement(ar, target, now, false, false);
                        packets.extend(stopped);
                        let pos = ar.move_destination(target, origin, cast.pos);
                        ar.am(target).position = pos;
                        ar.am(target).motion = None;
                        packets.push(Scene { moves: vec![move_event(pos, 0, 5, target)], ..Default::default() }.packet());
                    }
                }
                if index < 3 {
                    ar.qc(id, now + 1000, "zhuge_wind_tick", json!([serial, index + 1]));
                } else if let Some(a) = stm(ar, id).areas.remove(&serial) {
                    for ident in a.ids {
                        packets.extend(ar.remove_object(ident, true));
                    }
                }
                packets
            }
            "zhuge_thunder_start" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).areas.get(&serial).cloned() else {
                    return vec![];
                };
                let mut packets = ar.remove_object(cast.id, true);
                packets.extend(ar.remove_object(cast.warning, true));
                for target in ar.enemies(id, true) {
                    if dist(cast.pos, ar.a(target).position_at(now)) <= 96.0 {
                        packets.extend(Self::deal(ar, id, target, cast.power * dl("4.62"), now, cast.generation, false, false).0);
                    }
                }
                let (ident, pkt) = ar.add_object(id, 358303, cast.pos);
                packets.push(pkt);
                if let Some(a) = stm(ar, id).areas.get_mut(&serial) {
                    a.id = ident;
                }
                ar.qc(id, now + 1000, "zhuge_thunder_tick", json!([serial, 1]));
                packets
            }
            "zhuge_thunder_tick" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).areas.get(&serial).cloned() else {
                    return vec![];
                };
                let mut packets = Vec::new();
                for target in ar.enemies(id, true) {
                    if dist(cast.pos, ar.a(target).position_at(now)) <= 96.0 {
                        packets.extend(Self::deal(ar, id, target, cast.power * dl(".9"), now, cast.generation, false, true).0);
                    }
                }
                if index < 2 {
                    ar.qc(id, now + 1000, "zhuge_thunder_tick", json!([serial, index + 1]));
                } else if let Some(a) = stm(ar, id).areas.remove(&serial) {
                    packets.extend(ar.remove_object(a.id, true));
                }
                packets
            }
            "zhuge_fog" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = stm(ar, id).areas.remove(&serial) else {
                    return vec![];
                };
                let mut packets = ar.remove_object(cast.id, true);
                let camp = ar.a(id).camp;
                for target in ar.ids() {
                    if ar.a(target).alive()
                        && ar.a(target).camp == camp
                        && dist(cast.pos, ar.a(target).position_at(now)) <= 300.0
                    {
                        packets.extend(ar.buff(id, 358902, now, Some(target), None, None, false));
                        packets.extend(ar.buff(id, 358903, now, Some(target), None, None, false));
                    }
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10)
            || !ar.a(id).alive()
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        let weather = st(ar, id).weather;
        let sk = slot_id(weather, slot);
        let cost = match slot {
            1 => 20,
            2 => 50,
            _ => 0,
        };
        if ar.a(id).mp < cost || (slot == 0 && start == dest) || (slot == 1 && weather == 0 && start == dest) {
            return vec![];
        }
        if matches!(slot, 1 | 2) && weather != 2 && dist(start, dest) > if sk == 358601 { 480.0 } else { 600.0 } {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            10 => 1000,
            _ => skill(sk as i64).map_or(0, |r| r.i("iCoolTime")),
        };
        let cd = now + ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, cd);
        let mut packets = Self::resource_impl(ar, id, -cost);
        if slot == 0 {
            packets.extend(ar.shoot(id, 358100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() }));
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 10 {
            for t in [358911, 358912, 358913, 358915, 358102, 358103, 358104, 358402, 358403, 358404, 358702, 358703, 358704] {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
            let next_w = (weather + 1) % 3;
            stm(ar, id).weather = next_w;
            let templates: &[i64] = match next_w {
                0 => &[358911, 358912, 358702, 358703, 358704],
                1 => &[358913, 358402, 358403, 358404],
                _ => &[358915, 358102, 358103, 358104],
            };
            packets.extend(ar.buff(id, sk as i64, now, None, None, None, false));
            for &t in templates {
                packets.extend(ar.buff(id, t, now, None, None, None, false));
            }
            ar.am(id).cooldowns.insert(1, 0);
            ar.am(id).cooldowns.insert(2, 0);
            for s in [1u8, 2, 10] {
                packets.push(self.cooldown(ar, id, s, true));
            }
            for s in [1u8, 2, 10] {
                packets.push(self.cooldown(ar, id, s, false));
            }
            return packets;
        }
        if sk == 358501 {
            packets.extend(ar.shoot(id, (sk) as i64, start, dest, now, Dec::ZERO, Shot { school: School::Energy, through_walls: true, power: Some(power), ..Default::default() }));
        } else if sk == 358801 {
            let prev = ar.a(id).buff_versions.get(&358921).copied();
            packets.extend(ar.buff(id, 358921, now, None, None, None, false));
            let ver = ar.a(id).buff_versions.get(&358921).copied();
            if ver != prev && ar.has_buff(id, 358921, now) && ar.a(id).buff_sources.get(&358921) == Some(&id) {
                stm(ar, id).guard_version = ver.unwrap_or(0);
            }
        } else if matches!(sk, 358201 | 358601 | 358301 | 358901) {
            let (delay, ev) = match sk {
                358201 => (300, "zhuge_thunder_e"),
                358601 => (500, "zhuge_wind_start"),
                358301 => (1250, "zhuge_thunder_start"),
                _ => (1000, "zhuge_fog"),
            };
            let pos = if sk == 358901 { start } else { dest };
            let gen = ar.a(id).generation;
            let (serial, created) = Self::spawn_area(ar, id, sk, pos, now, power, delay, ev, gen);
            packets.extend(created);
            if sk == 358301 {
                let (warn, pkt) = ar.add_object(id, 358305, dest);
                if let Some(a) = stm(ar, id).areas.get_mut(&serial) {
                    a.warning = warn;
                }
                packets.push(pkt);
            }
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
