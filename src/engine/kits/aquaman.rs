//! Port of `server/aquaman_actions.py`.
//! kit: 10000110 Aquaman

use super::super::arena::{Actor, Arena, Dmg, Flight};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, pyround, P};
use super::super::melee::{aimed, in_cone, piercing_step, prepare_displacement};
use super::super::num::{dl, ds, py_float_str, quantize, Dec};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 385100), (1, 385201), (2, 385301), (10, 385401)];
const CHARGE: [i64; 5] = [385311, 385312, 385313, 385314, 385316];

#[derive(Clone)]
struct Ready {
    serial: u64,
    begin: i64,
    power: Dec,
}

#[derive(Clone)]
struct Dash {
    serial: u64,
    generation: u32,
    power: Dec,
}

#[derive(Clone)]
struct Window {
    serial: u64,
    phase: i64,
}

#[derive(Default)]
struct State {
    shots: i64,
    ready: Option<Ready>,
    dash: Option<Dash>,
    r_window: Option<Window>,
    serial: u64,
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

pub struct Aquaman;

impl Aquaman {
    fn skill(ar: &Arena, id: u32, slot: u8) -> u32 {
        let s = st(ar, id);
        if slot == 0 && s.shots == 2 {
            return 385111;
        }
        if slot == 2 && s.ready.is_some() {
            return 385321;
        }
        if slot == 10 {
            if let Some(w) = &s.r_window {
                return 385401 + 10 * w.phase as u32;
            }
        }
        SLOTS.iter().find(|x| x.0 == slot).map(|x| x.1).unwrap_or(0)
    }

    fn res(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let old = ar.a(id).mp;
        let mp = (old + delta).clamp(0, 100);
        ar.am(id).mp = mp;
        if old != mp { vec![Scene { mp: vec![W::default().u32(id).i32(mp as i32).done()], ..Default::default() }.packet()] } else { vec![] }
    }

    fn basic_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let mut packets = ar.damage(id, f.raw, now, Dmg { target: Some(target), basic: true, ..Default::default() }).0;
        let current = ar.a(id).alive() && ar.a(id).generation == f.source_generation;
        if f.template == 385111 {
            packets.extend(ar.b(id, 385112, now, Some(target)));
            if current {
                let heal = ar.a(id).max_hp * dl(".03");
                packets.extend(ar.restore_hp(id, heal, now));
            }
        }
        if current {
            packets.extend(Self::res(ar, id, 5));
        }
        packets
    }

    fn end_r(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).r_window = None;
        let cd = ar.skill_cooldown(id, 8000, Some(10));
        ar.am(id).cooldowns.insert(10, now + cd);
        let mut p = ar.remove_buff(id, 385402, now, false);
        p.extend(ar.remove_buff(id, 385412, now, false));
        p.push(Aquaman.cooldown(ar, id, 10, true));
        p.push(Aquaman.cooldown(ar, id, 10, false));
        p
    }

    fn release(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(cast) = stm(ar, id).ready.take() else { return vec![] };
        let mut packets = Vec::new();
        for t in CHARGE {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        let ratio = Dec::ONE.min(Dec::from(now - cast.begin) / Dec::from(3000));
        let radius = Dec::from(120) + Dec::from(240) * ratio;
        let pos = ar.a(id).position_at(now);
        packets.push(Scene { skills: vec![ar.skill_ev(id, 385301, pos, pos, 0, 0)], ..Default::default() }.packet());
        for t in ar.enemies(id, true) {
            if matches!(ar.a(t).info.int("npc_template"), 20006 | 20017 | 353201) {
                continue;
            }
            if ds(&py_float_str(dist(pos, ar.a(t).position_at(now)))) > radius {
                continue;
            }
            packets.extend(ar.damage(id, cast.power * dl("1.145") * (Dec::ONE + ratio), now, Dmg::to(t)).0);
            packets.extend(ar.b(id, 385302, now, Some(t)));
            packets.extend(ar.b(id, 385303, now, Some(t)));
        }
        packets.push(Aquaman.cooldown(ar, id, 2, true));
        packets.push(Aquaman.cooldown(ar, id, 2, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn do_interrupt(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).ready.is_some() && !ar.a(id).alive() {
            stm(ar, id).ready = None;
            for t in CHARGE {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
            packets.push(Aquaman.cooldown(ar, id, 2, true));
        }
        if stm(ar, id).dash.take().is_some() {
            let pos = ar.stop_position(id, now, None);
            {
                let a = ar.am(id);
                a.forced_until = now;
                a.position = pos;
                a.motion = None;
            }
            packets.extend(ar.remove_buff(id, 385202, now, false));
            packets.push(Scene { moves: vec![move_event(pos, 0, 5, id)], ..Default::default() }.packet());
        }
        if !ar.a(id).alive() && st(ar, id).r_window.is_some() {
            packets.extend(Self::end_r(ar, id, now));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}

impl Kit for Aquaman {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn bot_has_pending_action(&self, ar: &Arena, id: u32) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }
    fn bot_charge_started_at(&self, ar: &Arena, id: u32) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|r| r.begin)
    }
    fn bot_is_dashing(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).dash.is_some()
    }
    fn bot_r_window_phase(&self, ar: &Arena, id: u32) -> Option<i64> {
        st(ar, id).r_window.as_ref().map(|w| w.phase)
    }
    fn name(&self) -> &'static str {
        "AquamanActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        if st(ar, id).ready.is_none() {
            return vec![];
        }
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, 385301, start, start, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let body = props(Aquaman::skill(ar, id, slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            let mut b = body;
            b.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, b)
        }
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Aquaman::res(ar, id, delta))
    }

    fn absorbs_bullets(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).dash.is_some()
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.am(id).mp = 100;
        {
            let s = stm(ar, id);
            s.shots = 0;
            s.ready = None;
            s.dash = None;
            s.r_window = None;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "aqua_energy", json!({"generation": gen}));
        let mut p = vec![Scene { mp: vec![W::default().u32(id).i32(100).done()], ..Default::default() }.packet()];
        for (s, _) in SLOTS {
            p.push(self.cooldown(ar, id, s, true));
        }
        p
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        let pierce = f.template == 385111;
        Some(piercing_step(ar, id, f, now, &Aquaman::basic_hit, pierce, 36.0))
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        Aquaman::do_interrupt(ar, id, now)
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let effect = buff(template).map(|r| r.i("nEffectType")).unwrap_or(0);
        if matches!(effect, 30 | 35 | 66) { Aquaman::do_interrupt(ar, id, now) } else { vec![] }
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        let key = data["cast"].as_u64();
        match kind {
            "aqua_energy" => {
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 3000, kind, data.clone());
                Aquaman::res(ar, id, 5)
            }
            "aqua_land" => {
                let cast = match &st(ar, id).dash {
                    Some(d) if Some(d.serial) == key => d.clone(),
                    _ => return vec![],
                };
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let (body, stopped) = prepare_displacement(ar, id, now, false, false);
                {
                    let a = ar.am(id);
                    a.position = body;
                    a.motion = None;
                    a.forced_until = now;
                }
                stm(ar, id).dash = None;
                let mut packets = ar.remove_buff(id, 385202, now, false);
                packets.extend(stopped);
                packets.push(Scene { skills: vec![ar.skill_ev(id, 385211, pos, pos, 0, 0)], ..Default::default() }.packet());
                for t in ar.enemies(id, true) {
                    if dist(pos, ar.a(t).position_at(now)) <= 168.0 {
                        packets.extend(ar.damage(id, cast.power * dl("1.35"), now, Dmg::to(t)).0);
                    }
                }
                let (ident, packet) = ar.add_object(id, 385212, pos);
                packets.push(packet);
                packets.extend(ar.b(id, 385213, now, None));
                ar.qc(id, now + 1000, "aqua_whirl", json!({"pos": [pos.0, pos.1], "id": ident, "power": cast.power.to_string()}));
                packets
            }
            "aqua_whirl" => {
                let pos = (data["pos"][0].as_f64().unwrap_or(0.0), data["pos"][1].as_f64().unwrap_or(0.0));
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let mut packets = ar.remove_object(data["id"].as_u64().unwrap_or(0) as u32, true);
                for t in ar.enemies(id, true) {
                    if dist(pos, ar.a(t).position_at(now)) > 168.0 {
                        continue;
                    }
                    packets.extend(ar.damage(id, power * dl("1.87"), now, Dmg::to(t)).0);
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        return packets;
                    }
                    if ar.a(t).alive() && !ar.cc_immune(t, now, false) && !ar.effect_blocked(t) {
                        let origin = ar.a(t).position_at(now);
                        let (body, stopped) = prepare_displacement(ar, t, now, false, false);
                        let from = if stopped.is_empty() { origin } else { body };
                        packets.extend(stopped);
                        let p = ar.move_destination(t, from, pos);
                        {
                            let a = ar.am(t);
                            a.position = p;
                            a.motion = None;
                        }
                        packets.push(Scene { moves: vec![move_event(p, 0, 5, t)], ..Default::default() }.packet());
                    }
                    packets.extend(ar.b(id, 385223, now, Some(t)));
                }
                packets
            }
            "aqua_r_end" => {
                if st(ar, id).r_window.as_ref().map(|w| w.serial) == key { Aquaman::end_r(ar, id, now) } else { vec![] }
            }
            "aqua_release" => {
                if st(ar, id).ready.as_ref().map(|r| r.serial) == key && ar.a(id).alive() { Aquaman::release(ar, id, now) } else { vec![] }
            }
            "aqua_decay" => {
                if data["generation"].as_u64() != Some(ar.a(id).generation as u64) || !ar.a(id).alive() || data["version"].as_i64() != ar.a(id).buff_versions.get(&385315).copied() {
                    return vec![];
                }
                let Some(idx) = ar.a(id).shields.iter().position(|s| s.id == "385315") else { return vec![] };
                let amount = ds(data["amount"].as_str().unwrap_or("0"));
                let value = quantize(Dec::ZERO.max(ar.a(id).shields[idx].remaining - amount));
                if value == Dec::ZERO {
                    let mut p = ar.remove_buff(id, 385315, now, false);
                    p.push(ar.shield_packet(id, now));
                    return p;
                }
                ar.am(id).shields[idx].remaining = value;
                vec![ar.shield_packet(id, now)]
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot == 2 && ar.a(id).alive() {
            if let Some(r) = &st(ar, id).ready {
                if now - r.begin >= 750 {
                    return Aquaman::release(ar, id, now);
                }
            }
        }
        if !matches!(slot, 0 | 1 | 2 | 10) || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || now < ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) {
            return vec![];
        }
        if matches!(slot, 0 | 1 | 10) && start == dest {
            return vec![];
        }
        let follow = if slot == 10 { st(ar, id).r_window.clone() } else { None };
        let cost = match slot {
            0 => 0,
            1 => 20,
            2 => 60,
            _ => {
                if follow.is_some() {
                    0
                } else {
                    30
                }
            }
        };
        if ar.a(id).mp < cost {
            return vec![];
        }
        let mut packets = Aquaman::res(ar, id, -cost);
        let power = ar.combat_stat(id, "iAttack", now);
        let mut correction = Vec::new();
        if slot == 0 {
            let template = Aquaman::skill(ar, id, 0);
            {
                let s = stm(ar, id);
                s.shots = (s.shots + 1) % 3;
            }
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            if template == 385111 {
                packets.extend(ar.remove_buff(id, 385121, now, false));
                packets.extend(ar.remove_buff(id, 385122, now, false));
            }
            let raw = power * if template == 385111 { dl("1.5") } else { Dec::ONE };
            packets.extend(ar.shoot(id, template as i64, start, dest, now, raw, super::super::arena::Shot { basic: true, through_walls: template == 385111, ..Default::default() }));
            if st(ar, id).shots == 2 {
                packets.extend(ar.buff(id, 385121, now, None, Some(-1), None, false));
            }
            packets.push(self.cooldown(ar, id, 0, true));
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 1 {
            let cd = ar.skill_cooldown(id, 8000, Some(1));
            ar.am(id).cooldowns.insert(1, now + cd);
            let intended = aimed(start, dest, 480.0, true);
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if stopped.is_empty() { start } else { body };
            let duration = ar.set_motion(id, body, intended, 960, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let gen = ar.a(id).generation;
            let serial = next_serial(ar, id);
            stm(ar, id).dash = Some(Dash { serial, generation: gen, power });
            packets.extend(ar.buff(id, 385202, now, None, Some(duration), None, false));
            packets.extend(stopped);
            let end = ar.a(id).motion.unwrap().1;
            packets.push(Scene { moves: vec![move_event(end, 960, 3, id)], skills: vec![ar.skill_ev(id, 385201, start, end, 0, 0)], ..Default::default() }.packet());
            ar.qc(id, now + duration, "aqua_land", json!({"cast": serial}));
        } else if slot == 10 {
            let phase = follow.as_ref().map_or(0, |w| w.phase);
            if follow.is_some() {
                for t in [385402, 385412] {
                    packets.extend(ar.remove_buff(id, t, now, false));
                }
            }
            packets.push(Scene { skills: vec![ar.skill_ev(id, 385401 + phase as u32 * 10, start, dest, 0, 0)], ..Default::default() }.packet());
            let mut hit = false;
            for t in ar.enemies(id, true) {
                let pos = ar.a(t).position_at(now);
                if !in_cone(pos, start, dest, if phase == 2 { 192.0 } else { 168.0 }, 180.0) {
                    continue;
                }
                let mut mult = Dec::ONE;
                for _ in 0..phase {
                    mult *= dl("1.25");
                }
                let (result, lost) = ar.damage(id, power * dl("1.01") * mult, now, Dmg::to(t));
                packets.extend(result);
                if ar.pk.as_ref().map_or(false, |p| p.finished) {
                    return packets;
                }
                if lost {
                    hit = true;
                    let heal = (ar.a(id).max_hp - ar.a(id).hp) * if phase == 2 { dl(".1") } else { dl(".05") };
                    packets.extend(ar.restore_hp(id, heal, now));
                    packets.extend(Aquaman::res(ar, id, if phase == 2 { 20 } else { 10 }));
                    for s in [1u8, 2] {
                        let c = ar.a(id).cooldowns.get(&s).copied().unwrap_or(0);
                        ar.am(id).cooldowns.insert(s, now + pyround(((c - now).max(0)) as f64 * 0.9));
                        packets.push(self.cooldown(ar, id, s, false));
                    }
                }
                if phase == 2 {
                    packets.extend(ar.b(id, 385423, now, Some(t)));
                } else if ar.a(t).alive() && !ar.cc_immune(t, now, false) {
                    let (pos, stopped) = prepare_displacement(ar, t, now, false, false);
                    packets.extend(stopped);
                    let end = (pos.0 + dest.0 - start.0, pos.1 + dest.1 - start.1);
                    let duration = ar.set_motion(t, pos, aimed(pos, end, 36.0, true), 240, now, 1, false);
                    ar.am(t).forced_until = now + duration;
                    let m = ar.a(t).motion.unwrap().1;
                    packets.push(Scene { moves: vec![move_event(m, 240, 1, t)], ..Default::default() }.packet());
                }
            }
            let intended = aimed(start, dest, 36.0, true);
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if stopped.is_empty() { start } else { body };
            let duration = ar.set_motion(id, body, intended, 240, now, 3, false);
            packets.extend(stopped);
            ar.am(id).forced_until = now + duration;
            let m = ar.a(id).motion.unwrap().1;
            packets.push(Scene { moves: vec![move_event(m, 240, 3, id)], ..Default::default() }.packet());
            if hit && phase < 2 {
                let serial = next_serial(ar, id);
                stm(ar, id).r_window = Some(Window { serial, phase: phase + 1 });
                ar.am(id).cooldowns.insert(10, now + 500);
                packets.extend(ar.b(id, if phase == 0 { 385402 } else { 385412 }, now, None));
                packets.extend(ar.b(id, 385408, now, None));
                ar.qc(id, now + 3000, "aqua_r_end", json!({"cast": serial}));
                packets.push(self.cooldown(ar, id, 10, true));
            } else {
                packets.extend(Aquaman::end_r(ar, id, now));
            }
        } else {
            let cd = ar.skill_cooldown(id, 15000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
            let (body, corr) = prepare_displacement(ar, id, now, false, false);
            {
                let p = if corr.is_empty() { start } else { body };
                let a = ar.am(id);
                a.position = p;
                a.motion = None;
            }
            correction = corr;
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(Ready { serial, begin: now, power });
            for t in CHARGE {
                packets.extend(ar.b(id, t, now, None));
            }
            let previous = ar.a(id).buff_versions.get(&385315).copied();
            let mh = ar.a(id).max_hp;
            packets.extend(ar.add_shield(id, 385315, mh, now, None, None));
            let version = ar.a(id).buff_versions.get(&385315).copied();
            if ar.has_buff(id, 385315, now) && version != previous {
                let gen = ar.a(id).generation;
                for delay in (250..=5000).step_by(250) {
                    ar.qc(id, now + delay, "aqua_decay", json!({"generation": gen, "version": version, "amount": (mh * dl(".05")).to_string()}));
                }
            }
            ar.qc(id, now + 3000, "aqua_release", json!({"cast": serial}));
            packets.push(Scene { skills: vec![ar.skill_ev(id, 385301, start, start, 0, 1)], ..Default::default() }.packet());
            packets.push(self.cooldown(ar, id, 2, true));
            packets.extend(ar.sync_speed(id, now));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(correction);
        packets
    }
}
