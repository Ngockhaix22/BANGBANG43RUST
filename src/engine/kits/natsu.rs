//! Port of `server/natsu_actions.py` (three stored casts, native enhanced slots and a moving 500 ms aura).
//! kit: 10000090 Natsu

use super::super::arena::{Actor, Arena, Dmg, Shot};
use super::super::geometry::{dist, point_at, P};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec, School};
use super::super::protocol::{move_event, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 365100), (1, 365201), (2, 365401), (10, 365301)];
const STAGES: [[i64; 2]; 3] = [[365102, 365103], [365104, 365105], [365106, 365107]];
const AURA_BUFFS: [i64; 6] = [365402, 365403, 365404, 365405, 365406, 365407];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    skill: u32,
    dest: P,
    power: Dec,
    generation: u32,
    enhanced: bool,
}

struct Dash {
    serial: u64,
    power: Dec,
    generation: u32,
    enhanced: bool,
    buff_id: i64,
}

struct Aura {
    serial: u64,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    power_stacks: usize,
    ready: Option<Ready>,
    dash: Option<Dash>,
    aura: Option<Aura>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Natsu;

impl Natsu {
    fn slot_skill(ar: &Arena, id: u32, slot: u8) -> u32 {
        if (slot == 1 || slot == 10) && ar.has_buff(id, if slot == 1 { 365405 } else { 365406 }, ar.clock()) {
            if slot == 1 { 365501 } else { 365601 }
        } else {
            slot_id(slot)
        }
    }

    fn slot_packets(&self, ar: &Arena, id: u32) -> Packets {
        let mut p = Vec::new();
        for slot in [1u8, 10] {
            p.push(self.cooldown(ar, id, slot, true));
            p.push(self.cooldown(ar, id, slot, false));
        }
        p
    }

    fn passive(ar: &mut Arena, id: u32, slot: u8, now: i64) -> Packets {
        let mut packets = Vec::new();
        for pair in STAGES {
            for t in pair {
                if ar.active_buffs.contains_key(&(id, t)) {
                    packets.extend(ar.remove_buff(id, t, now, false));
                }
            }
        }
        if st(ar, id).power_stacks == 3 {
            stm(ar, id).power_stacks = 0;
            packets.extend(ar.remove_buff(id, 365108, now, false));
            let c = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
            ar.am(id).cooldowns.insert(slot, now.max(c - 6000));
            for t in [365109, 365110] {
                packets.extend(ar.b(id, t, now, None));
            }
        } else {
            let next = {
                let s = stm(ar, id);
                s.power_stacks += 1;
                s.power_stacks
            };
            for t in STAGES[next - 1] {
                packets.extend(ar.b(id, t, now, None));
            }
            if next == 3 {
                packets.extend(ar.b(id, 365108, now, None));
            }
        }
        packets
    }

    fn near_enemies(ar: &Arena, id: u32, center: P, radius: f64, now: i64) -> Vec<u32> {
        let camp = ar.a(id).camp;
        ar.actors
            .values()
            .filter(|a| a.alive() && a.camp != camp && ar.is_area_targetable(a.id) && dist(center, a.position_at(now)) <= radius)
            .map(|a| a.id)
            .collect()
    }
}

impl Kit for Natsu {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn bot_has_pending_action(&self, ar: &Arena, id: u32) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }
    fn name(&self) -> &'static str {
        "NatsuActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, r.skill, start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_is_busy(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }

    fn bot_has_aura(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).aura.is_some()
    }

    fn bot_desired_range(&self, ar: &Arena, id: u32, _now: i64) -> Option<f64> {
        Some(if st(ar, id).aura.is_some() { 160.0 } else { 300.0 })
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = Self::slot_skill(ar, id, slot);
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        ar.cooldown_packet(id, skill, slot, end, changed)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut p = ar.b(id, 365101, now, None);
        p.extend(self.slot_packets(ar, id));
        p
    }

    fn on_death(&self, ar: &mut Arena, id: u32) {
        let s = stm(ar, id);
        s.power_stacks = 0;
        s.aura = None;
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.dash.is_some() { Some(0) } else { None }
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, _now: i64, _expired: bool, existed: bool) -> Packets {
        if existed && (template == 365405 || template == 365406) {
            let slot = if template == 365405 { 1 } else { 10 };
            vec![self.cooldown(ar, id, slot, true), self.cooldown(ar, id, slot, false)]
        } else {
            vec![]
        }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(r) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(r.skill).done()));
        }
        if let Some(d) = stm(ar, id).dash.take() {
            let pos = ar.a(id).position_at(now);
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
                a.forced_until = now;
            }
            packets.extend(ar.remove_buff(id, d.buff_id, now, false));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "natsu_flame" => {
                let ok = st(ar, id).ready.as_ref().map(|r| r.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() || st(ar, id).ready.as_ref().unwrap().generation != ar.a(id).generation {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let center = ar.a(id).position_at(now);
                let mut packets = ar.sync_speed(id, now);
                packets.push(Scene { skills: vec![ar.skill_ev(id, cast.skill, center, cast.dest, 0, 0)], ..Default::default() }.packet());
                let radius = if cast.enhanced { 528.0 } else { 480.0 };
                let length = dist(center, cast.dest);
                if length == 0.0 {
                    return packets;
                }
                let dir = ((cast.dest.0 - center.0) / length, (cast.dest.1 - center.1) / length);
                let cos225 = 22.5f64.to_radians().cos();
                for t in Self::near_enemies(ar, id, center, radius + 36.0, now) {
                    if !ar.has(t) {
                        continue;
                    }
                    let pos = ar.a(t).position_at(now);
                    let delta = (pos.0 - center.0, pos.1 - center.1);
                    let along = delta.0 * dir.0 + delta.1 * dir.1;
                    let across = (delta.0 * dir.1 - delta.1 * dir.0).abs();
                    let contact = if cast.enhanced {
                        let d_cp = dist(center, pos);
                        d_cp <= 528.0 && along >= d_cp * cos225
                    } else {
                        (0.0..=480.0).contains(&along) && across <= 48.0 + 36.0
                    };
                    if !contact {
                        continue;
                    }
                    let raw = cast.power * dl(if cast.enhanced { "1.66" } else { "1.28" });
                    let ls = if cast.enhanced { dl(".3") } else { Dec::ZERO };
                    packets.extend(ar.damage(id, raw, now, Dmg { target: Some(t), school: School::Energy, lifesteal: ls, ..Default::default() }).0);
                    packets.extend(ar.b(id, 365202, now, Some(t)));
                    if cast.enhanced {
                        packets.extend(ar.b(id, 365503, now, Some(t)));
                    }
                }
                packets
            }
            "natsu_arrive" => {
                let ok = st(ar, id).dash.as_ref().map(|d| d.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() || st(ar, id).dash.as_ref().unwrap().generation != ar.a(id).generation {
                    return vec![];
                }
                let cast = stm(ar, id).dash.take().unwrap();
                let center = ar.a(id).position_at(now);
                {
                    let a = ar.am(id);
                    a.position = center;
                    a.motion = None;
                    a.forced_until = now;
                }
                let mut packets = ar.remove_buff(id, cast.buff_id, now, false);
                packets.extend(ar.sync_speed(id, now));
                let radius = if cast.enhanced { 240.0 } else { 192.0 };
                let targets: Vec<(u32, Dec)> = Self::near_enemies(ar, id, center, radius, now).into_iter().map(|t| (t, ar.a(t).max_hp - ar.a(t).hp)).collect();
                let mul = dl(if cast.enhanced { "2.29" } else { "1.76" });
                let ls = if cast.enhanced { dl(".3") } else { Dec::ZERO };
                for (t, missing) in targets {
                    packets.extend(ar.damage(id, cast.power * mul, now, Dmg { target: Some(t), school: School::Energy, lifesteal: ls, ..Default::default() }).0);
                    if cast.enhanced && ar.a(t).alive() {
                        packets.extend(ar.damage(id, missing * dl(".06"), now, Dmg { target: Some(t), school: School::True, ..Default::default() }).0);
                    }
                }
                let buffs: &[i64] = if cast.enhanced { &[365604, 365303] } else { &[365303, 365304, 365305] };
                for &b in buffs {
                    packets.extend(ar.b(id, b, now, None));
                }
                packets
            }
            "natsu_aura" => {
                let serial = data["cast"].as_u64().unwrap_or(0);
                let index = data["index"].as_i64().unwrap_or(0);
                let ok = st(ar, id).aura.as_ref().map(|a| a.serial) == Some(serial);
                if !ok || !ar.a(id).alive() || st(ar, id).aura.as_ref().unwrap().generation != ar.a(id).generation {
                    return vec![];
                }
                let power = st(ar, id).aura.as_ref().unwrap().power;
                let center = ar.a(id).position_at(now);
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, 365801, center, center, id, 0)], ..Default::default() }.packet()];
                for t in Self::near_enemies(ar, id, center, 240.0, now) {
                    if !ar.has(t) {
                        continue;
                    }
                    let mul = if dist(center, ar.a(t).position_at(now)) <= 120.0 { dl(".75") } else { dl(".5") };
                    packets.extend(ar.damage(id, power * mul, now, Dmg { target: Some(t), school: School::Energy, periodic: true, ..Default::default() }).0);
                }
                let heal = (ar.a(id).max_hp - ar.a(id).hp) * dl(".03");
                packets.extend(ar.restore_hp(id, heal, now));
                if index == 16 {
                    stm(ar, id).aura = None;
                } else {
                    ar.qc(id, now + 500, kind, json!({"cast": serial, "index": index + 1}));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, mut dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if slot != 2 && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let skill = Self::slot_skill(ar, id, slot);
        let enhanced = skill == 365501 || skill == 365601;
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 25000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = if slot != 0 { Self::passive(ar, id, slot, now) } else { vec![] };
        if slot == 0 {
            packets.extend(ar.shoot(id, skill as i64, start, dest, now, power, Shot { school: School::Energy, basic: true, power: Some(power), ..Default::default() }));
        } else if slot == 1 {
            let gen = ar.a(id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(Ready { serial: s.serial, skill, dest, power, generation: gen, enhanced });
                s.serial
            };
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            {
                let a = ar.am(id);
                a.position = if !stopped.is_empty() { body } else { start };
                a.motion = None;
            }
            ar.qc(id, now + 100, "natsu_flame", json!({"cast": serial}));
            packets.push(Scene { skills: vec![ar.skill_ev(id, skill, start, dest, 0, 1)], ..Default::default() }.packet());
            packets.extend(ar.sync_speed(id, now));
            packets.extend(stopped);
        } else if slot == 10 {
            let d_sd = dist(start, dest);
            if d_sd > 336.0 {
                dest = point_at(start, dest, 336.0 / d_sd);
            }
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if !stopped.is_empty() { body } else { start };
            let duration = ar.set_motion(id, body, dest, 600, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let gen = ar.a(id).generation;
            let buff_id = if enhanced { 365601 } else { 365301 };
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.dash = Some(Dash { serial: s.serial, power, generation: gen, enhanced, buff_id });
                s.serial
            };
            ar.qc(id, now + duration, "natsu_arrive", json!({"cast": serial}));
            packets.extend(ar.buff(id, buff_id, now, None, Some(duration), None, false));
            packets.extend(stopped);
            let m1 = ar.a(id).motion.unwrap().1;
            packets.push(Scene { moves: vec![move_event(m1, 600, 3, id)], ..Default::default() }.packet());
            packets.extend(ar.sync_speed(id, now));
        } else {
            let gen = ar.a(id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.aura = Some(Aura { serial: s.serial, power, generation: gen });
                s.serial
            };
            for t in AURA_BUFFS {
                packets.extend(ar.b(id, t, now, None));
            }
            packets.extend(self.slot_packets(ar, id));
            ar.qc(id, now + 500, "natsu_aura", json!({"cast": serial, "index": 1}));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
