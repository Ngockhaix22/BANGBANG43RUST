//! Port of `server/erlang_actions.py`.
//! kit: 10000087 Erlang

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::{in_cone, piercing_step};
use super::super::num::{dl, Dec};
use super::super::protocol::{expired, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 361100), (1, 361201), (2, 361301), (10, 361401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone, Copy)]
struct Dog {
    id: u32,
    start: P,
    end: P,
    begin: i64,
    finish: i64,
}

#[derive(Clone)]
struct Ready {
    serial: u64,
    slot: u8,
    skill: u32,
    dest: P,
    power: Dec,
    dog: Option<u32>,
    phase: i64,
    generation: u32,
}

#[derive(Default)]
struct State {
    dog: Option<Dog>,
    ready: Option<Ready>,
    phase: i64,
    phase_end: i64,
    phase_gap: i64,
    serial: u64,
    /// `flight['context']['counts']` shared by the three Space-3 shots, by context id.
    counts: HashMap<u64, HashMap<(u32, u32), i32>>,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Erlang;

impl Erlang {
    fn drop_dog(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).dog = None;
        let mut p = ar.remove_buff(id, 361201, now, false);
        p.push(Erlang.cooldown(ar, id, 1, true));
        p.push(Erlang.cooldown(ar, id, 1, false));
        p
    }

    #[allow(clippy::too_many_arguments)]
    fn hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, power: Dec, generation: u32, now: i64, basic: bool, heal: bool) -> Packets {
        let marked = ar.has_buff(target, 361403, now) && ar.a(target).buff_sources.get(&361403) == Some(&id);
        let mut packets = ar.damage(id, raw, now, Dmg { target: Some(target), basic, ..Default::default() }).0;
        let current = ar.a(id).alive() && ar.a(id).generation == generation;
        if marked {
            packets.extend(ar.damage(id, power * dl(".45"), now, Dmg::to(target)).0);
            packets.extend(ar.b(id, 361901, now, Some(target)));
            if current {
                let heal = ar.a(id).max_hp * dl(".015");
                packets.extend(ar.restore_hp(id, heal, now));
                let c = ar.a(id).cooldowns.get(&1).copied().unwrap_or(0);
                ar.am(id).cooldowns.insert(1, now + pyround((c - now) as f64 * 0.9).max(0));
                packets.push(Erlang.cooldown(ar, id, 1, false));
            }
        }
        for t in [361111, 361112] {
            packets.extend(ar.b(id, t, now, Some(target)));
        }
        if current {
            packets.extend(ar.b(id, 361113, now, None));
            packets.extend(ar.b(id, 361114, now, None));
            if heal {
                let f = if ar.a(target).info.npc() { dl(".075") } else { dl(".15") };
                let amount = (ar.a(id).max_hp - ar.a(id).hp) * f;
                packets.extend(ar.restore_hp(id, amount, now));
            }
        }
        packets
    }

    fn bullet_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let mut raw = f.raw;
        let mut heal = false;
        if f.template == 361701 {
            let ctx = f.context["ctx"].as_u64().unwrap_or(0);
            let key = (target, ar.a(target).generation);
            let counts = stm(ar, id).counts.entry(ctx).or_default();
            let index = *counts.get(&key).unwrap_or(&0);
            counts.insert(key, index + 1);
            for _ in 0..index {
                raw *= dl(".75");
            }
            heal = index == 0;
        }
        Self::hit(ar, id, target, raw, f.power, f.source_generation, now, f.template == 361100, heal)
    }

    fn reset_phase(ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.phase = 1;
            s.phase_end = 0;
        }
        let mut p = ar.remove_buff(id, 361303, now, false);
        p.extend(ar.remove_buff(id, 361603, now, false));
        p
    }
}

impl Kit for Erlang {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn name(&self) -> &'static str {
        "ErlangActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, r.skill, start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { phase: 1, ..Default::default() })
    }

    fn bot_is_busy(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn bot_recast(&self, ar: &Arena, id: u32, slot: u8, now: i64) -> bool {
        let s = st(ar, id);
        (slot == 1 && s.dog.is_some() && ar.has_buff(id, 361201, now))
            || (slot == 2 && s.phase > 1 && now < s.phase_end)
    }

    fn bot_erlang_dog(&self, ar: &Arena, id: u32) -> Option<(P, P, i64, i64)> {
        st(ar, id).dog.map(|d| (d.start, d.end, d.begin, d.finish))
    }

    fn bot_erlang_phase3(&self, ar: &Arena, id: u32, now: i64) -> bool {
        let s = st(ar, id);
        s.phase == 3 && now < s.phase_end
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let mut skill = slot_id(slot);
        let mut end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        if slot == 1 && s.dog.is_some() && ar.has_buff(id, 361201, ar.clock()) {
            skill = 361801;
            end = 0;
        }
        if slot == 2 && s.phase > 1 {
            skill = if s.phase == 2 { 361601 } else { 361701 };
            end = s.phase_gap;
        }
        let body = props(skill, slot, -1, end.max(0) as u64, 0);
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
            s.dog = None;
            s.ready = None;
            s.phase = 1;
            s.phase_end = 0;
            s.phase_gap = 0;
        }
        let mut p = ar.b(id, 361101, now, None);
        p.extend(ar.b(id, 361102, now, None));
        p.push(self.cooldown(ar, id, 1, true));
        p.push(self.cooldown(ar, id, 2, true));
        p
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let cast = stm(ar, id).ready.take();
        match cast {
            Some(c) if c.slot == 2 => {
                {
                    let s = stm(ar, id);
                    s.phase = 1;
                    s.phase_end = 0;
                }
                ar.am(id).cooldowns.insert(2, now + 500);
                let mut p = ar.remove_buff(id, 361303, now, false);
                p.extend(ar.remove_buff(id, 361603, now, false));
                p.push(Packet::new(1583, W::default().u32(id).u32(c.skill).done()));
                p.push(self.cooldown(ar, id, 2, true));
                p.push(self.cooldown(ar, id, 2, false));
                p
            }
            Some(_) => vec![Packet::new(1583, W::default().u32(id).u32(361801).done())],
            None => vec![],
        }
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let effect = buff(template).map(|r| r.i("nEffectType")).unwrap_or(0);
        if st(ar, id).ready.is_some() && matches!(effect, 30 | 35 | 66) {
            return self.interrupt(ar, id, now, false);
        }
        vec![]
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if let Some(dog) = st(ar, id).dog {
            if !ar.a(id).alive() || now >= dog.finish || !ar.flight_pending(id, dog.id) {
                packets.extend(Erlang::drop_dog(ar, id, now));
            }
        }
        if st(ar, id).phase > 1 && (!ar.a(id).alive() || now >= st(ar, id).phase_end) {
            packets.extend(Erlang::reset_phase(ar, id, now));
            packets.push(self.cooldown(ar, id, 2, true));
            packets.push(self.cooldown(ar, id, 2, false));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        if f.template == 361501 && (!ar.a(id).alive() || f.source_generation != ar.a(id).generation) {
            return Some(vec![expired(f.id)]);
        }
        let (template, fid, finish) = (f.template, f.id, f.finish);
        let mut packets = piercing_step(ar, id, f, now, &Erlang::bullet_hit, template != 361100, 36.0);
        if template == 361501 && (now >= finish || !ar.flight_pending(id, fid)) {
            packets.extend(Erlang::drop_dog(ar, id, now));
        }
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "erlang_landing" => {
                let t = data["target"].as_u64().unwrap_or(0) as u32;
                if !ar.has(t) || !ar.a(t).alive() || data["generation"].as_u64() != Some(ar.a(t).generation as u64) {
                    return vec![];
                }
                if ar.has_buff(t, 361402, now) {
                    ar.qc(id, now + 20, kind, data.clone());
                    return vec![];
                }
                if data["version"].as_i64() == ar.a(t).buff_versions.get(&361402).copied() {
                    ar.b(id, 361406, now, Some(t))
                } else {
                    vec![]
                }
            }
            "erlang_ready" => {
                let cast = match &st(ar, id).ready {
                    Some(r) if Some(r.serial) == data["cast"].as_u64() => r.clone(),
                    _ => return vec![],
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let mut start = ar.a(id).position_at(now);
                let (dest, power) = (cast.dest, cast.power);
                if cast.slot == 1 {
                    let dog = match st(ar, id).dog {
                        Some(d) if Some(d.id) == cast.dog && now < d.finish => d,
                        _ => return vec![],
                    };
                    let pos = point_at(dog.start, dog.end, (now - dog.begin) as f64 / (dog.finish - dog.begin) as f64);
                    let p = ar.blink_destination(id, start, pos);
                    {
                        let a = ar.am(id);
                        a.position = p;
                        a.motion = None;
                    }
                    start = p;
                    let mut packets = vec![Scene { moves: vec![move_event(start, 0, 5, id)], skills: vec![ar.skill_ev(id, 361801, start, start, 0, 0)], ..Default::default() }.packet()];
                    for t in ar.enemies(id, true) {
                        if dist(start, ar.a(t).position_at(now)) <= 192.0 {
                            packets.extend(Erlang::hit(ar, id, t, power * dl("2.29"), power, cast.generation, now, false, false));
                        }
                    }
                    packets.extend(ar.b(id, 361803, now, None));
                    return packets;
                }
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, cast.skill, start, dest, 0, 0)], ..Default::default() }.packet()];
                for t in ar.enemies(id, true) {
                    if in_cone(ar.a(t).position_at(now), start, dest, 192.0, 180.0) {
                        packets.extend(Erlang::hit(ar, id, t, power * Dec::TWO, power, cast.generation, now, false, true));
                        packets.extend(ar.buff(id, 361305, now, Some(t), Some(1500), None, false));
                    }
                }
                {
                    let s = stm(ar, id);
                    s.phase = cast.phase + 1;
                    s.phase_end = now + 5000;
                    s.phase_gap = now + 500;
                }
                let tpl = if st(ar, id).phase == 2 { 361303 } else { 361603 };
                packets.extend(ar.b(id, tpl, now, None));
                packets.extend(ar.b(id, 361304, now, None));
                packets.push(self.cooldown(ar, id, 2, true));
                packets.push(self.cooldown(ar, id, 2, false));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || !ar.a(id).alive() || st(ar, id).ready.is_some() || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) {
            return vec![];
        }
        let second = slot == 1 && st(ar, id).dog.is_some() && ar.has_buff(id, 361201, now);
        let phase = if slot == 2 && now < st(ar, id).phase_end { st(ar, id).phase } else { 1 };
        let gate = if slot == 2 && phase > 1 { st(ar, id).phase_gap } else { ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) };
        if !second && gate > now {
            return vec![];
        }
        if matches!(slot, 0 | 1 | 2) && !second && start == dest {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let gen = ar.a(id).generation;
        if slot == 0 {
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            let mut p = ar.shoot(id, 361100, start, dest, now, power, Shot { basic: true, power: Some(power), ..Default::default() });
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        if slot == 1 {
            if second {
                let dog = st(ar, id).dog.map(|d| d.id);
                let serial = {
                    let s = stm(ar, id);
                    s.serial += 1;
                    s.ready = Some(Ready { serial: s.serial, slot: 1, skill: 361801, dest, power, dog, phase: 0, generation: gen });
                    s.serial
                };
                ar.qc(id, now + 50, "erlang_ready", json!({"cast": serial}));
                let mut p = ar.remove_buff(id, 361201, now, false);
                p.push(Scene { skills: vec![ar.skill_ev(id, 361801, start, start, 0, 1)], ..Default::default() }.packet());
                p.push(self.cooldown(ar, id, 1, true));
                p.push(self.cooldown(ar, id, 1, false));
                return p;
            }
            let cd = ar.skill_cooldown(id, 8000, Some(1));
            ar.am(id).cooldowns.insert(1, now + cd);
            let mut packets = ar.shoot(id, 361501, start, dest, now, power * dl("1.12"), Shot { power: Some(power), through_walls: true, ..Default::default() });
            let dog = ar.last_pending_flight(id).map(|f| Dog { id: f.id, start: f.start, end: f.end, begin: f.begin, finish: f.finish });
            stm(ar, id).dog = dog;
            packets.extend(ar.b(id, 361201, now, None));
            packets.push(self.cooldown(ar, id, 1, true));
            packets.push(self.cooldown(ar, id, 1, false));
            return packets;
        }
        if slot == 10 {
            let cd = ar.skill_cooldown(id, 6000, Some(10));
            ar.am(id).cooldowns.insert(10, now + cd);
            let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, 361401, start, start, 0, 0)], ..Default::default() }.packet(), self.cooldown(ar, id, 10, false)];
            for t in ar.enemies(id, true) {
                if dist(start, ar.a(t).position_at(now)) > 192.0 {
                    continue;
                }
                packets.extend(Erlang::hit(ar, id, t, power * dl("1.36"), power, gen, now, false, false));
                packets.extend(ar.b(id, 361402, now, Some(t)));
                packets.extend(ar.buff(id, 361403, now, Some(t), Some(5000), None, false));
                if ar.has_buff(t, 361402, now) {
                    let tg = ar.a(t).generation;
                    let v = ar.a(t).buff_versions.get(&361402).copied();
                    ar.qc(id, now + 20, "erlang_landing", json!({"target": t, "generation": tg, "version": v}));
                }
            }
            packets.extend(ar.buff(id, 361404, now, None, Some(5000), None, false));
            packets.extend(ar.buff(id, 361405, now, None, Some(5000), None, false));
            return packets;
        }
        if phase == 1 {
            let cd = ar.skill_cooldown(id, 15000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
        }
        let mut packets = ar.remove_buff(id, 361303, now, false);
        packets.extend(ar.remove_buff(id, 361603, now, false));
        if phase < 3 {
            let skill = if phase == 1 { 361301 } else { 361601 };
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(Ready { serial: s.serial, slot: 2, skill, dest, power, dog: None, phase, generation: gen });
                s.serial
            };
            ar.qc(id, now + 100, "erlang_ready", json!({"cast": serial}));
            packets.push(Scene { skills: vec![ar.skill_ev(id, skill, start, dest, 0, 1)], ..Default::default() }.packet());
            packets.push(self.cooldown(ar, id, 2, false));
            return packets;
        }
        let ctx = {
            let s = stm(ar, id);
            s.phase = 1;
            s.phase_end = 0;
            s.serial += 1;
            s.serial
        };
        let angle = (dest.1 - start.1).atan2(dest.0 - start.0);
        for offset in [-15.0f64, 0.0, 15.0] {
            let a = angle + offset.to_radians();
            let end = (start.0 + pyround(600.0 * a.cos()) as f64, start.1 + pyround(600.0 * a.sin()) as f64);
            packets.extend(ar.shoot(id, 361701, start, end, now, power * Dec::TWO, Shot { power: Some(power), through_walls: true, context: json!({"ctx": ctx}), ..Default::default() }));
        }
        packets.push(self.cooldown(ar, id, 2, true));
        packets.push(self.cooldown(ar, id, 2, false));
        packets
    }
}
