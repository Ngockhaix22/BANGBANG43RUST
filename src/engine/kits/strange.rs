//! Port of `server/strange_actions.py` (`StrangeActions` + `StrangeShadow`).
//! kit: 10000083 Strange

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::{Row, RowExt};
use super::super::geometry::{dist, P};
use super::super::melee::{aimed, piercing_step, prepare_displacement};
use super::super::num::{ceil_i, dl, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, move_event, props, removed, skill_event};
use super::hulu::{spawn_summon, summon_info, summon_snapshot, summon_stats, turret};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 357100), (1, 357201), (2, 357301), (10, 357401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    skill: u32,
    begin: i64,
    dest: P,
    power: Dec,
    generation: u32,
    target: u32,
}

#[derive(Clone)]
struct ShadowRef {
    serial: u64,
    id: u32,
    begin: i64,
}

#[derive(Clone)]
struct RevealState {
    serial: u64,
    end: i64,
    generation: u32,
}

#[derive(Clone)]
struct FieldState {
    id: u32,
    pos: P,
    power: Dec,
    generation: u32,
    end: i64,
    inside: bool,
}

#[derive(Clone)]
struct RMark {
    target: u32,
    target_generation: u32,
    generation: u32,
    end: i64,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    shadow: Option<ShadowRef>,
    reveal: Option<RevealState>,
    shield_power: Dec,
    r_marks: HashMap<(u32, u32), RMark>,
    pulses: HashMap<u64, (u32, Dec)>,
    fields: HashMap<u64, FieldState>,
    exiles: HashMap<u64, RMark>,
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

pub struct Strange;

impl Strange {
    fn area(ar: &mut Arena, id: u32, pos: P, radius: f64, raw: Dec, now: i64, generation: u32, power: Dec) -> Packets {
        let mut packets = Vec::new();
        for target in ar.enemies(id, true) {
            if dist(pos, ar.a(target).position_at(now)) <= radius {
                packets.extend(Self::skill_hit(ar, id, raw, target, now, generation, power));
                if ar.pk.as_ref().map_or(false, |p| p.finished) {
                    break;
                }
            }
        }
        packets
    }

    fn reveal(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if !ar.a(id).alive() || ar.pk.as_ref().map_or(false, |p| p.finished) {
            return vec![];
        }
        let packets = ar.buff(id, 357121, now, None, None, None, false);
        let active = st(ar, id).reveal.as_ref().map_or(false, |r| r.end > now);
        if active {
            if let Some(r) = stm(ar, id).reveal.as_mut() {
                r.end = now + 2000;
            }
        } else {
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).reveal = Some(RevealState { serial, end: now + 2000, generation: gen });
            ar.qc(id, now, "strange_reveal", json!(serial));
        }
        packets
    }

    fn grant_shield(ar: &mut Arena, id: u32, now: i64, generation: u32, power: Dec) -> Packets {
        if !ar.a(id).alive() || ar.a(id).generation != generation || ar.pk.as_ref().map_or(false, |p| p.finished) {
            return vec![];
        }
        let mut packets = ar.remove_buff(id, 357111, now, false);
        stm(ar, id).shield_power = power;
        let amt = ar.a(id).max_hp * dl(".1");
        packets.extend(ar.add_shield(id, 357111, amt, now, None, None));
        packets
    }

    fn skill_hit(ar: &mut Arena, id: u32, raw: Dec, target: u32, now: i64, generation: u32, power: Dec) -> Packets {
        if !ar.a(target).alive() || ar.has_buff(target, 357402, now) {
            return vec![];
        }
        let mut packets = ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, ..Default::default() }).0;
        packets.extend(Self::grant_shield(ar, id, now, generation, power));
        packets
    }

    fn r_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let gen = f.source_generation;
        let power = f.power;
        let mut packets = Self::skill_hit(ar, id, f.raw, target, now, gen, power);
        if !ar.a(target).alive() {
            return packets;
        }
        packets.extend(ar.buff(id, 357402, now, Some(target), None, None, false));
        let end = if ar.has_buff(target, 357402, now) {
            let e = ar.active_buffs.get(&(target, 357402)).map(|x| x.1).unwrap_or(now);
            let tpos = ar.a(target).position_at(now);
            let (ident, pkt) = ar.add_object(id, 357405, tpos);
            packets.push(pkt);
            ar.q(id, e, Kind::ObjectExpire(ident));
            e
        } else {
            now
        };
        if ar.a(id).alive() && ar.a(id).generation == gen {
            packets.extend(ar.buff(id, 357406, now, None, None, None, false));
            packets.push(Strange.cooldown(ar, id, 0, true));
        }
        let tgen = ar.a(target).generation;
        let mark = RMark { target, target_generation: tgen, generation: gen, end: now + 3000 };
        stm(ar, id).r_marks.insert((target, tgen), mark.clone());
        let serial = next_serial(ar, id);
        stm(ar, id).exiles.insert(serial, mark);
        ar.qc(id, end, "strange_exile_end", json!(serial));
        packets
    }

    fn empowered_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let key = (target, ar.a(target).generation);
        let enhanced = st(ar, id)
            .r_marks
            .get(&key)
            .map_or(false, |m| m.end > now && m.generation == f.source_generation)
            && ar.has_buff(target, 357404, now);
        let mult = if enhanced { Dec::from(2) } else { Dec::ONE };
        let mut packets = ar
            .damage(
                id,
                f.raw * mult,
                now,
                Dmg { target: Some(target), school: School::Energy, basic: true, ..Default::default() },
            )
            .0;
        if enhanced {
            stm(ar, id).r_marks.remove(&key);
            packets.extend(ar.remove_buff(target, 357404, now, false));
            if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                packets.extend(ar.restore_hp(id, f.power * dl("1.5"), now));
            }
        }
        packets
    }
}

impl Kit for Strange {
    fn name(&self) -> &'static str { "StrangeActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let now = ar.clock();
        let mut skill = if slot == 0 && ar.has_buff(id, 357406, now) { 357411 } else { slot_id(slot) };
        let mut end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        if slot == 1 {
            if let Some(sh) = &st(ar, id).shadow {
                skill = 357211;
                end = sh.begin + 1000;
            }
        }
        let body = props(skill, slot, -1, end.max(0) as u64, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.ready = None;
        s.shadow = None;
        s.reveal = None;
        s.shield_power = Dec::ZERO;
        s.r_marks.clear();
        let mut packets = vec![self.cooldown(ar, id, 0, true), self.cooldown(ar, id, 1, true)];
        for t in [357101, 357102, 357103] {
            packets.extend(ar.buff(id, t, now, None, None, None, false));
        }
        packets
    }

    fn reject_buff(&self, ar: &Arena, id: u32, row: &Row, source: u32, _now: i64) -> bool {
        ar.a(source).camp != ar.a(id).camp && matches!(row.i("nEffectType"), 35 | 66)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(r) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(r.skill).done()));
        }
        if !ar.a(id).alive() {
            if let Some(sh) = stm(ar, id).shadow.take() {
                if ar.has(sh.id) && ar.a(sh.id).alive() {
                    packets.extend(ar.commit_hp(sh.id, Dec::ZERO, now, false));
                }
            }
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let tgen = ar.a(target).generation;
        stm(ar, id).r_marks.remove(&(target, tgen));
        if st(ar, id).shadow.as_ref().map_or(false, |sh| sh.id == target) {
            stm(ar, id).shadow = None;
            let mut pkts = ar.remove_buff(id, 357205, now, false);
            pkts.push(self.cooldown(ar, id, 1, true));
            return pkts;
        }
        vec![]
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, now: i64, _expired: bool, existed: bool) -> Packets {
        let mut packets = Vec::new();
        if existed && template == 357111 && ar.a(id).alive() && !ar.pk.as_ref().map_or(false, |p| p.finished) {
            let power = st(ar, id).shield_power;
            stm(ar, id).shield_power = Dec::ZERO;
            let pos = ar.a(id).position_at(now);
            for target in ar.enemies(id, true) {
                if dist(pos, ar.a(target).position_at(now)) > 144.0 {
                    continue;
                }
                packets.extend(
                    ar.damage(id, power * dl(".25"), now, Dmg { target: Some(target), school: School::True, ..Default::default() }).0,
                );
                if ar.pk.as_ref().map_or(false, |p| p.finished) {
                    return packets;
                }
                let count = if ar.has_buff(target, 357132, now) {
                    (ar.a(target).buff_stacks.get(&357132).copied().unwrap_or(0) + 1).min(3)
                } else {
                    1
                };
                packets.extend(ar.buff(id, 357132, now, Some(target), None, Some(count), false));
            }
            packets.extend(ar.buff(id, 357133, now, None, None, None, false));
        }
        if existed && template == 357406 {
            packets.push(self.cooldown(ar, id, 0, true));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        if f.template == 357401 {
            return Some(piercing_step(ar, id, f, now, &Self::r_hit, false, 36.0));
        }
        if f.template == 357411 {
            return Some(piercing_step(ar, id, f, now, &Self::empowered_hit, false, 36.0));
        }
        None
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "strange_cast" => {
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
                if cast.skill == 357211 {
                    let clone_id = cast.target;
                    if !ar.has(clone_id)
                        || !ar.a(clone_id).alive()
                        || st(ar, id).shadow.as_ref().map_or(true, |sh| sh.id != clone_id)
                    {
                        return packets;
                    }
                    let cpos = ar.a(clone_id).position_at(now);
                    let dest = ar.blink_destination(id, start, cpos);
                    packets.push(Scene { skills: vec![skill_event(357211, start, dest, clone_id, id, 0)], ..Default::default() }.packet());
                    ar.am(id).position = dest;
                    ar.am(id).motion = None;
                    packets.push(Scene { moves: vec![move_event(dest, 0, 5, id)], ..Default::default() }.packet());
                    packets.extend(ar.commit_hp(clone_id, Dec::ZERO, now, false));
                    packets.extend(ar.remove_buff(id, 357205, now, false));
                    packets.extend(Self::reveal(ar, id, now));
                    return packets;
                }
                let dest = ar.blink_destination(id, start, aimed(start, cast.dest, 600.0, false));
                let cur_hp = ar.a(id).hp;
                let max_hp = ar.a(id).max_hp;
                let stats = summon_stats(ar, id, now, &[("iHp", max_hp.to_string())]);
                let name = ar.a(id).info.name.clone();
                let tank_id = ar.a(id).info.tank_id;
                let info = summon_info(
                    ar,
                    id,
                    357201,
                    tank_id,
                    &name,
                    &[("source_generation", json!(ar.a(id).generation)), ("summon_hp", json!(cur_hp.to_string()))],
                );
                let clone_id = ar.new_id(5);
                let camp = ar.a(id).camp;
                spawn_summon(ar, clone_id, info, camp, start, &StrangeShadow, stats, false);
                let hp_clamped = ar.a(clone_id).max_hp.min(cur_hp);
                ar.am(clone_id).hp = hp_clamped;
                ar.am(clone_id).info.extra.insert("hp".into(), json!(ceil_i(hp_clamped)));
                let sh_serial = next_serial(ar, id);
                let sh_end = cast.begin + 5000;
                stm(ar, id).shadow = Some(ShadowRef { serial: sh_serial, id: clone_id, begin: cast.begin });
                ar.qc(clone_id, sh_end, "strange_shadow_end", json!(null));
                packets.push(summon_snapshot(ar, clone_id, 357201, 0, now));
                packets.extend(ar.buff(clone_id, 357221, now, None, Some(sh_end - now), None, false));
                ar.am(id).position = dest;
                ar.am(id).motion = None;
                packets.push(Scene { moves: vec![move_event(dest, 0, 5, id)], ..Default::default() }.packet());
                packets.push(Scene { skills: vec![skill_event(357201, start, dest, 0, id, 0)], ..Default::default() }.packet());
                packets.extend(Self::area(ar, id, dest, 144.0, cast.power * dl("1.63"), now, cast.generation, cast.power));
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation || ar.pk.as_ref().map_or(false, |p| p.finished) {
                    return packets;
                }
                for target in ar.enemies(id, true) {
                    if dist(dest, ar.a(target).position_at(now)) <= 96.0 {
                        packets.extend(ar.buff(id, 357204, now, Some(target), None, None, false));
                    }
                }
                let still_shadow = st(ar, id).shadow.as_ref().map_or(false, |s| s.serial == sh_serial);
                for t in [357205, 357206, 357207, 357208] {
                    if t == 357205 && !still_shadow {
                        continue;
                    }
                    let dur = if t == 357205 { Some(sh_end - now) } else { None };
                    packets.extend(ar.buff(id, t, now, None, dur, None, false));
                }
                let pulse_key = next_serial(ar, id);
                stm(ar, id).pulses.insert(pulse_key, (cast.generation, cast.power));
                for tick in 1..=4 {
                    ar.qc(id, now + 750 * tick, "strange_pulse", json!(pulse_key));
                }
                packets.extend(Self::reveal(ar, id, now));
                packets.push(self.cooldown(ar, id, 1, true));
                packets
            }
            "strange_pulse" => {
                let key = data.as_u64().unwrap_or(0);
                let Some(&(gen, power)) = st(ar, id).pulses.get(&key) else {
                    return vec![];
                };
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let mut packets = vec![Scene { skills: vec![skill_event(357221, pos, pos, 0, id, 0)], ..Default::default() }.packet()];
                for target in ar.enemies(id, true) {
                    if dist(pos, ar.a(target).position_at(now)) > 144.0 {
                        continue;
                    }
                    let amplified = ar.has_buff(target, 357312, now)
                        && ar.a(target).buff_sources.get(&357312) == Some(&id);
                    let raw = power * dl(".5") * if amplified { Dec::from(2) } else { Dec::ONE };
                    packets.extend(Self::skill_hit(ar, id, raw, target, now, gen, power));
                }
                packets
            }
            "strange_field_open" => {
                let key = data.as_u64().unwrap_or(0);
                let Some(f) = st(ar, id).fields.get(&key).cloned() else {
                    return vec![];
                };
                let mut packets = ar.remove_object(f.id, false);
                packets.extend(Self::area(ar, id, f.pos, 144.0, f.power * dl("2.03"), now, f.generation, f.power));
                for target in ar.enemies(id, true) {
                    if dist(f.pos, ar.a(target).position_at(now)) <= 144.0 {
                        packets.extend(ar.buff(id, 357303, now, Some(target), None, None, false));
                        packets.extend(ar.buff(id, 357304, now, Some(target), None, None, false));
                    }
                }
                let (ident, pkt) = ar.add_object(id, 357305, f.pos);
                packets.push(pkt);
                if let Some(mf) = stm(ar, id).fields.get_mut(&key) {
                    mf.id = ident;
                    mf.end = now + 4000;
                    mf.inside = false;
                }
                if ar.a(id).alive() && ar.a(id).generation == f.generation {
                    packets.extend(ar.buff(id, 357306, now, None, None, None, false));
                }
                ar.qc(id, now, "strange_field", json!(key));
                packets
            }
            "strange_field" => {
                let key = data.as_u64().unwrap_or(0);
                let Some(f) = st(ar, id).fields.get(&key).cloned() else {
                    return vec![];
                };
                if now >= f.end {
                    stm(ar, id).fields.remove(&key);
                    return ar.remove_object(f.id, false);
                }
                let mut packets = Vec::new();
                for target in ar.enemies(id, true) {
                    if dist(f.pos, ar.a(target).position_at(now)) <= 144.0 {
                        packets.extend(ar.buff(id, 357312, now, Some(target), None, None, false));
                    }
                }
                let current = ar.a(id).alive() && ar.a(id).generation == f.generation;
                let inside = current
                    && !ar.has_buff(id, 357402, now)
                    && dist(f.pos, ar.a(id).position_at(now)) <= 144.0;
                if inside && !f.inside {
                    let pos = ar.a(id).position_at(now);
                    packets.extend(ar.buff(id, 357311, now, None, None, None, false));
                    for target in ar.enemies(id, true) {
                        if dist(pos, ar.a(target).position_at(now)) <= 144.0 {
                            packets.extend(Self::skill_hit(ar, id, f.power * dl("1.67"), target, now, f.generation, f.power));
                            packets.extend(ar.buff(id, 357322, now, Some(target), None, None, false));
                        }
                    }
                    packets.extend(ar.buff(id, 357323, now, None, None, None, false));
                }
                if let Some(mf) = stm(ar, id).fields.get_mut(&key) {
                    mf.inside = inside;
                }
                ar.qc(id, (now + 100).min(f.end), "strange_field", json!(key));
                packets
            }
            "strange_reveal" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(r) = st(ar, id).reveal.clone().filter(|r| r.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() || ar.a(id).generation != r.generation {
                    return vec![];
                }
                if now >= r.end {
                    stm(ar, id).reveal = None;
                    return vec![];
                }
                let mut packets = Vec::new();
                let camp = ar.a(id).camp;
                for target in ar.ids() {
                    if ar.a(target).alive()
                        && ar.a(target).camp != camp
                        && dist(ar.a(id).position_at(now), ar.a(target).position_at(now)) <= 360.0
                    {
                        packets.extend(ar.buff(id, 357141, now, Some(target), Some(300.min(r.end - now)), None, false));
                    }
                }
                ar.qc(id, (now + 250).min(r.end), "strange_reveal", json!(serial));
                packets
            }
            "strange_exile_end" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mark) = stm(ar, id).exiles.remove(&serial) else {
                    return vec![];
                };
                if !ar.has(mark.target)
                    || !ar.a(mark.target).alive()
                    || ar.a(mark.target).generation != mark.target_generation
                {
                    return vec![];
                }
                let mut pkts = ar.buff(id, 357403, now, Some(mark.target), Some(2000), None, false);
                pkts.extend(ar.buff(id, 357404, now, Some(mark.target), Some((mark.end - now).max(1)), None, false));
                pkts
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        let second = slot == 1 && st(ar, id).shadow.is_some();
        if !matches!(slot, 0 | 1 | 2 | 10) || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) {
            return vec![];
        }
        let cd_gate = if second {
            st(ar, id).shadow.as_ref().map(|s| s.begin + 1000).unwrap_or(0)
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0)
        };
        if now < cd_gate {
            return vec![];
        }
        if matches!(slot, 0 | 10) && start == dest {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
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
            let enhanced = ar.has_buff(id, 357406, now);
            let mut packets = if enhanced { ar.remove_buff(id, 357406, now, false) } else { vec![] };
            packets.extend(ar.shoot(id, (if enhanced { 357411 } else { 357100 }) as i64, start, dest, now, power, Shot { school: School::Energy, basic: true, power: Some(power), ..Default::default() }));
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 10 {
            let mut packets = Self::reveal(ar, id, now);
            packets.extend(ar.shoot(id, 357401, start, dest, now, power * dl("1.44"), Shot { school: School::Energy, power: Some(power), through_walls: true, ..Default::default() }));
            packets.push(self.cooldown(ar, id, 10, false));
            return packets;
        }
        if slot == 2 {
            let pos = aimed(start, dest, 600.0, false);
            let (ident, pkt) = ar.add_object(id, 357301, pos);
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).fields.insert(
                serial,
                FieldState { id: ident, pos, power, generation: gen, end: 0, inside: false },
            );
            ar.qc(id, now + 1000, "strange_field_open", json!(serial));
            let mut packets = vec![pkt, self.cooldown(ar, id, 2, false)];
            packets.extend(Self::reveal(ar, id, now));
            return packets;
        }
        let (body, stopped) = prepare_displacement(ar, id, now, false, false);
        let pos = if stopped.is_empty() { start } else { body };
        ar.am(id).position = pos;
        ar.am(id).motion = None;
        let serial = next_serial(ar, id);
        let skill = if second { 357211 } else { 357201 };
        let target_id = if second { st(ar, id).shadow.as_ref().map(|s| s.id).unwrap_or(0) } else { 0 };
        stm(ar, id).ready = Some(ReadyCast {
            serial,
            skill,
            begin: now,
            dest,
            power,
            generation: ar.a(id).generation,
            target: target_id,
        });
        ar.qc(id, now + 50, "strange_cast", json!(serial));
        let mut packets = vec![
            Scene { skills: vec![skill_event(skill, start, dest, target_id, id, 1)], ..Default::default() }.packet(),
            self.cooldown(ar, id, 1, false),
        ];
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}

struct StrangeShadow;

impl Kit for StrangeShadow {
    fn name(&self) -> &'static str { "StrangeShadow" }
    fn no_speed_sync(&self) -> bool { true }
    fn slots(&self) -> &'static [u8] { &[] }
    fn cast(&self, _: &mut Arena, _: u32, _: u8, _: P, _: P, _: u32, _: i64) -> Packets { vec![] }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, _now: i64) -> Packets {
        if was_alive && !ar.a(id).alive() {
            vec![removed(id)]
        } else {
            vec![]
        }
    }

    fn respawn_override(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Option<Packets> { Some(turret::respawn(ar, id, now, generation)) }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, _data: &Value) -> Packets {
        if kind == "strange_shadow_end" && ar.a(id).alive() {
            ar.commit_hp(id, Dec::ZERO, now, false)
        } else {
            vec![]
        }
    }
}
