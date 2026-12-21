//! Port of `server/firegod_actions.py`.
//! kit: 10000105 FireGod

use super::super::arena::{Actor, Arena, Dmg, Kind, Shot};
use super::super::data::Row;
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, ds, Dec, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 380100), (1, 380201), (2, 380301), (10, 380401)];
const BURNS: [i64; 5] = [380121, 380122, 380123, 380124, 380125];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct BurnMark {
    serial: u64,
    template: i64,
    stacks: usize,
    version: i64,
    end: i64,
    next_stack_at: i64,
    power: Dec,
    source_generation: u32,
    target_generation: u32,
}

#[derive(Clone)]
struct JumpCast {
    serial: u64,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Clone)]
struct TrailCast {
    serial: u64,
    end: i64,
    previous: P,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    serial: u64,
    marks: HashMap<u32, BurnMark>,
    ready: Option<JumpCast>,
    jump: Option<JumpCast>,
    trail: Option<TrailCast>,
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

pub struct FireGod;

impl FireGod {
    fn melee(ar: &Arena, id: u32, now: i64) -> Option<u32> {
        (0..3u32).find(|&i| ar.has_buff(id, 380402 + i as i64, now))
    }

    fn basic_slot(ar: &Arena, id: u32) -> Packets {
        vec![
            FireGod.cooldown(ar, id, 0, true),
            FireGod.cooldown(ar, id, 0, false),
        ]
    }

    fn valid(ar: &Arena, id: u32, target: u32, mark: &BurnMark, now: i64, final_tick: bool) -> bool {
        if !ar.has(target) {
            return false;
        }
        let cur_serial = st(ar, id).marks.get(&target).map(|m| m.serial);
        cur_serial == Some(mark.serial)
            && ar.a(target).alive()
            && ar.a(target).generation == mark.target_generation
            && ar.a(target).buff_versions.get(&mark.template).copied() == Some(mark.version)
            && if final_tick { now <= mark.end } else { now < mark.end }
            && (final_tick || ar.has_buff(target, mark.template, now))
    }

    fn burning_count(ar: &Arena, id: u32, now: i64) -> i64 {
        if !ar.a(id).alive() {
            return 0;
        }
        let gen = ar.a(id).generation;
        st(ar, id)
            .marks
            .iter()
            .filter(|(&tid, m)| m.source_generation == gen && Self::valid(ar, id, tid, m, now, false))
            .count() as i64
    }

    fn enemies(ar: &Arena, id: u32, pos: P, radius: f64, now: i64) -> Vec<u32> {
        let my_camp = ar.a(id).camp;
        ar.actors
            .values()
            .filter(|a| {
                a.alive()
                    && a.camp != my_camp
                    && ar.is_area_targetable(a.id)
                    && dist(pos, a.position_at(now)) <= radius
            })
            .map(|a| a.id)
            .collect()
    }

    fn burn(ar: &mut Arena, id: u32, target: u32, power: Dec, generation: u32, now: i64) -> Packets {
        if !ar.a(target).alive() || ar.in_stasis(target) || ar.pk_finished() {
            return vec![];
        }
        let mut fake_map = HashMap::new();
        fake_map.insert("nEffectType".to_string(), "201".to_string());
        let fake_row = Row::new(fake_map);
        let tk = ar.a(target).kit;
        if tk.reject_buff_mut(ar, target, &fake_row, id, now) {
            return vec![];
        }
        let old = st(ar, id).marks.get(&target).cloned();
        let is_valid = old.as_ref().map_or(false, |o| {
            o.source_generation == generation && Self::valid(ar, id, target, o, now, false)
        });
        let mut stacks = if is_valid { old.as_ref().unwrap().stacks } else { 0 };
        let mut next_stack = if is_valid {
            old.as_ref().unwrap().next_stack_at
        } else {
            0
        };
        if now >= next_stack {
            stacks = (stacks + 1).min(5);
            next_stack = now + 100;
        }
        let mut packets = Vec::new();
        for template in BURNS {
            if ar.has_buff(target, template, now) {
                packets.extend(ar.remove_buff(target, template, now, false));
            }
        }
        let template = BURNS[stacks - 1];
        let prev_ver = ar.a(target).buff_versions.get(&template).copied();
        packets.extend(ar.b(id, template, now, Some(target)));
        let ver = ar.a(target).buff_versions.get(&template).copied();
        if ver == prev_ver
            || !ar.has_buff(target, template, now)
            || ar.a(target).buff_sources.get(&template).copied() != Some(id)
        {
            return packets;
        }
        let serial = if is_valid {
            old.as_ref().unwrap().serial
        } else {
            next_serial(ar, id)
        };
        let tgen = ar.a(target).generation;
        stm(ar, id).marks.insert(
            target,
            BurnMark {
                serial,
                template,
                stacks,
                version: ver.unwrap_or(0),
                end: now + 3000,
                next_stack_at: next_stack,
                power,
                source_generation: generation,
                target_generation: tgen,
            },
        );
        if !is_valid {
            ar.qc(id, now + 1000, "fire_dot", json!([target, serial]));
        }
        if stacks == 5 && !ar.has_buff(target, 380126, now) && !ar.has_buff(target, 380127, now) {
            packets.extend(ar.b(id, 380126, now, Some(target)));
            if ar.has_buff(target, 380126, now) {
                let end_at = ar
                    .active_buffs
                    .get(&(target, 380126))
                    .map(|b| b.1)
                    .unwrap_or(now);
                let v126 = ar.a(target).buff_versions.get(&380126).copied().unwrap_or(0);
                ar.qc(id, end_at, "fire_confuse_end", json!([target, tgen, v126]));
            }
        }
        if ar.a(id).alive() && generation == ar.a(id).generation {
            packets.extend(ar.b(id, 380146, now, None));
            packets.extend(ar.b(id, 380147, now, None));
        }
        packets
    }

    fn hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, power: Dec, generation: u32, now: i64) -> Packets {
        let (mut packets, lost) = ar.damage(
            id,
            raw,
            now,
            Dmg {
                target: Some(target),
                school: School::Energy,
                ..Default::default()
            },
        );
        if lost {
            packets.extend(Self::burn(ar, id, target, power, generation, now));
        }
        packets
    }

    fn object(ar: &mut Arena, id: u32, template: u32, pos: P, lifetime: i64, now: i64) -> Packets {
        let (ident, pkt) = ar.add_object(id, template, pos);
        ar.q(id, now + lifetime, Kind::ObjectExpire(ident));
        vec![pkt]
    }

    fn begin_trail(ar: &mut Arena, id: u32, now: i64, power: Dec) -> Packets {
        let serial = next_serial(ar, id);
        let pos = ar.a(id).position_at(now);
        let gen = ar.a(id).generation;
        stm(ar, id).trail = Some(TrailCast {
            serial,
            end: now + 2000,
            previous: pos,
            power,
            generation: gen,
        });
        ar.qc(id, now + 300, "fire_trail", json!(serial));
        ar.b(id, 380111, now, None)
    }

    fn radial(
        ar: &mut Arena,
        id: u32,
        pos: P,
        maximum: Dec,
        power: Dec,
        generation: u32,
        now: i64,
        space: bool,
    ) -> Packets {
        let mut packets = Vec::new();
        for target in Self::enemies(ar, id, pos, 192.0, now) {
            let dist_val = dist(pos, ar.a(target).position_at(now));
            let d_dec = ds(&format!("{dist_val}"));
            let raw = power * maximum * (Dec::ONE - d_dec / d(384));
            packets.extend(Self::hit(ar, id, target, raw, power, generation, now));
            if ar.pk_finished() {
                return packets;
            }
            if space {
                if d_dec <= d(96) {
                    packets.extend(ar.b(id, 380312, now, Some(target)));
                }
            } else {
                packets.extend(ar.b(id, 380212, now, Some(target)));
                if ar.has_buff(target, 380212, now) {
                    let end_at = ar
                        .active_buffs
                        .get(&(target, 380212))
                        .map(|b| b.1)
                        .unwrap_or(now);
                    let tgen = ar.a(target).generation;
                    let ver = ar.a(target).buff_versions.get(&380212).copied().unwrap_or(0);
                    ar.qc(id, end_at, "fire_slow", json!([target, tgen, ver]));
                }
            }
        }
        packets
    }
}

impl Kit for FireGod {
    fn name(&self) -> &'static str {
        "FireGodActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 {
            match Self::melee(ar, id, ar.clock()) {
                Some(stage) => 380141 + stage,
                None => slot_id(slot),
            }
        } else {
            slot_id(slot)
        };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.b(id, 380101, now, None);
        packets.extend(ar.b(id, 380102, now, None));
        packets.extend(Self::basic_slot(ar, id));
        packets
    }

    fn after_remove_buff(
        &self,
        ar: &mut Arena,
        id: u32,
        template: i64,
        _now: i64,
        _expired: bool,
        existed: bool,
    ) -> Packets {
        if existed && matches!(template, 380402 | 380403 | 380404) {
            Self::basic_slot(ar, id)
        } else {
            vec![]
        }
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if attrs.contains(&5) && ar.has_buff(id, 380146, now) {
            -dl(".1")
        } else {
            Dec::ZERO
        }
    }

    fn damage_bonus(&self, ar: &Arena, id: u32, _target: u32, now: i64) -> Dec {
        Dec::ONE + dl(".1") * d(Self::burning_count(ar, id, now))
    }

    fn extra_reductions(
        &self,
        ar: &Arena,
        id: u32,
        _attacker: u32,
        _basic: bool,
        now: i64,
    ) -> Vec<Dec> {
        if ar.has_buff(id, 380147, now) {
            vec![(dl(".1") * d(Self::burning_count(ar, id, now))).min(Dec::ONE)]
        } else {
            vec![]
        }
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let Some(mark) = stm(ar, id).marks.remove(&target) else {
            return vec![];
        };
        if ar.a(target).generation != mark.target_generation
            || now > mark.end
            || ar.a(target).buff_versions.get(&mark.template).copied() != Some(mark.version)
        {
            return vec![];
        }
        let pos = ar.a(target).position_at(now);
        let (ident, pkt) = ar.add_object(id, 380160 + mark.stacks as u32, pos);
        ar.qc(
            id,
            now + 300,
            "fire_death_blast",
            json!([pos.0, pos.1, mark.power.to_string(), mark.stacks, ident]),
        );
        vec![pkt]
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.jump.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.jump.is_some()
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 1, now) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(380201).done()));
        }
        if stm(ar, id).jump.take().is_some() {
            let pos = ar.a(id).position_at(now);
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
        }
        if !ar.a(id).alive() {
            stm(ar, id).trail = None;
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "fire_dot" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let serial = data[1].as_u64().unwrap_or(0);
                let Some(mark) = st(ar, id).marks.get(&ident).cloned() else {
                    return vec![];
                };
                if mark.serial != serial || !Self::valid(ar, id, ident, &mark, now, true) {
                    if st(ar, id).marks.get(&ident).map(|m| m.serial) == Some(serial) {
                        stm(ar, id).marks.remove(&ident);
                    }
                    return vec![];
                }
                let (mut packets, _) = ar.damage(
                    id,
                    mark.power * dl(".25") * d(mark.stacks as i64),
                    now,
                    Dmg {
                        target: Some(ident),
                        school: School::True,
                        periodic: true,
                        ..Default::default()
                    },
                );
                if ar.pk_finished() {
                    return packets;
                }
                if ar.a(id).alive() && mark.source_generation == ar.a(id).generation && now < mark.end {
                    packets.extend(ar.b(id, 380146, now, None));
                    packets.extend(ar.b(id, 380147, now, None));
                }
                if st(ar, id).marks.get(&ident).map(|m| m.serial) == Some(serial) {
                    if now < mark.end {
                        ar.qc(id, now + 1000, kind, json!([ident, serial]));
                    } else {
                        stm(ar, id).marks.remove(&ident);
                    }
                }
                packets
            }
            "fire_confuse_end" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let gen = data[1].as_u64().unwrap_or(0) as u32;
                let ver = data[2].as_i64().unwrap_or(0);
                if ar.has(ident)
                    && ar.a(ident).alive()
                    && ar.a(ident).generation == gen
                    && ar.a(ident).buff_versions.get(&380126).copied() == Some(ver)
                {
                    ar.b(id, 380127, now, Some(ident))
                } else {
                    vec![]
                }
            }
            "fire_death_blast" => {
                let pos = (
                    data[0].as_f64().unwrap_or(0.0),
                    data[1].as_f64().unwrap_or(0.0),
                );
                let power = ds(data[2].as_str().unwrap_or("0"));
                let stacks = data[3].as_i64().unwrap_or(1);
                let ident = data[4].as_u64().unwrap_or(0) as u32;
                let mut packets = ar.remove_object(ident, false);
                for target in Self::enemies(ar, id, pos, 168.0, now) {
                    let (dp, _) = ar.damage(
                        id,
                        power * (Dec::ONE + dl(".25") * d(stacks - 1)),
                        now,
                        Dmg {
                            target: Some(target),
                            school: School::True,
                            ..Default::default()
                        },
                    );
                    packets.extend(dp);
                }
                packets
            }
            "fire_trail" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).trail.clone() else {
                    return vec![];
                };
                if cast.serial != serial
                    || !ar.a(id).alive()
                    || ar.a(id).generation != cast.generation
                    || now > cast.end
                {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let mut packets = Vec::new();
                if dist(pos, cast.previous) > 0.0 {
                    let (ident, pkt) = ar.add_object(id, 380144, pos);
                    packets.push(pkt);
                    ar.qc(
                        id,
                        now + 1000,
                        "fire_lava",
                        json!([
                            pos.0,
                            pos.1,
                            cast.power.to_string(),
                            cast.generation,
                            ident,
                            now + 6000
                        ]),
                    );
                    cast.previous = pos;
                    stm(ar, id).trail = Some(cast);
                }
                ar.qc(id, now + 300, kind, json!(serial));
                packets
            }
            "fire_lava" => {
                let pos = (
                    data[0].as_f64().unwrap_or(0.0),
                    data[1].as_f64().unwrap_or(0.0),
                );
                let power = ds(data[2].as_str().unwrap_or("0"));
                let gen = data[3].as_u64().unwrap_or(0) as u32;
                let ident = data[4].as_u64().unwrap_or(0) as u32;
                let end = data[5].as_i64().unwrap_or(0);
                let mut packets = Vec::new();
                for target in Self::enemies(ar, id, pos, 72.0, now) {
                    packets.extend(Self::burn(ar, id, target, power, gen, now));
                }
                if now < end {
                    ar.qc(id, now + 1000, kind, data.clone());
                } else {
                    packets.extend(ar.remove_object(ident, false));
                }
                packets
            }
            "fire_takeoff" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                if ar.skill_sealed(id, 1, now) {
                    return self.interrupt(ar, id, now, false);
                }
                {
                    let s = stm(ar, id);
                    s.ready = None;
                    s.jump = Some(cast.clone());
                }
                let start = ar.a(id).position_at(now);
                let dest = ar.move_destination(id, start, cast.dest);
                let speed_f = (dist(start, dest) * 2.0).max(1.0);
                let speed = pyround(speed_f);
                let duration = ar.set_motion_f64(id, start, dest, speed_f, now, 4, false);
                ar.am(id).forced_until = now + duration;
                ar.qc(id, now + 550, "fire_land", json!(serial));
                let mut packets = Self::object(ar, id, 380202, dest, 200, now);
                packets.extend(ar.b(id, 380203, now, None));
                let mdest = ar.a(id).motion.map(|m| m.1).unwrap_or(dest);
                packets.push(
                    Scene {
                        moves: vec![move_event(mdest, speed, 4, id)],
                        ..Default::default()
                    }
                    .packet(),
                );
                packets
            }
            "fire_land" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).jump.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                stm(ar, id).jump = None;
                {
                    let a = ar.am(id);
                    a.position = pos;
                    a.motion = None;
                    a.forced_until = now;
                }
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 380211, pos, pos, id, 0)],
                    ..Default::default()
                }
                .packet()];
                packets.extend(Self::radial(
                    ar,
                    id,
                    pos,
                    dl("2.29"),
                    cast.power,
                    cast.generation,
                    now,
                    false,
                ));
                if ar.pk_finished() {
                    return packets;
                }
                packets.extend(ar.buff(id, 380214, now, None, Some(2000), None, false));
                packets.extend(ar.buff(id, 380215, now, None, Some(2000), None, false));
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "fire_slow" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let gen = data[1].as_u64().unwrap_or(0) as u32;
                let ver = data[2].as_i64().unwrap_or(0);
                if ar.has(ident)
                    && ar.a(ident).alive()
                    && ar.a(ident).generation == gen
                    && ar.a(ident).buff_versions.get(&380212).copied() == Some(ver)
                {
                    ar.buff(id, 380213, now, Some(ident), Some(1500), None, false)
                } else {
                    vec![]
                }
            }
            "fire_space" => {
                let power = ds(data[0].as_str().unwrap_or("0"));
                let gen = data[1].as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 380311, pos, pos, id, 0)],
                    ..Default::default()
                }
                .packet()];
                packets.extend(Self::radial(ar, id, pos, dl("7.25"), power, gen, now, true));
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
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if matches!(slot, 0 | 1) && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 20000,
            10 => 8000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = if slot != 0 {
            Self::begin_trail(ar, id, now, power)
        } else {
            vec![]
        };
        let mut handoff = Vec::new();
        if slot == 0 {
            let Some(stage) = Self::melee(ar, id, now) else {
                let mut p = ar.shoot(
                    id,
                    380100,
                    start,
                    dest,
                    now,
                    power,
                    Shot {
                        school: School::Energy,
                        basic: true,
                        ..Default::default()
                    },
                );
                p.push(self.cooldown(ar, id, 0, false));
                return p;
            };
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 380141 + stage, start, dest, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            let dir = (dest.0 - start.0, dest.1 - start.1);
            let mut hit = false;
            let rad = if stage == 2 { 216.0 } else { 192.0 };
            for target in Self::enemies(ar, id, start, rad, now) {
                let tpos = ar.a(target).position_at(now);
                let delta = (tpos.0 - start.0, tpos.1 - start.1);
                if stage < 2 && (delta.0 * dir.0 + delta.1 * dir.1) < 0.0 {
                    continue;
                }
                let (more, lost) = ar.damage(
                    id,
                    power * dl("1.5"),
                    now,
                    Dmg {
                        target: Some(target),
                        school: School::Energy,
                        basic: true,
                        lifesteal: dl(".75"),
                        ..Default::default()
                    },
                );
                packets.extend(more);
                hit = hit || lost;
            }
            packets.extend(ar.remove_buff(id, 380402 + stage as i64, now, false));
            if stage < 2 {
                packets.extend(ar.b(id, 380403 + stage as i64, now, None));
            } else {
                packets.extend(ar.remove_buff(id, 380411, now, false));
            }
            if hit {
                let cur_cd = ar.a(id).cooldowns.get(&1).copied().unwrap_or(0);
                let new_cd = now + pyround((cur_cd - now).max(0) as f64 * 0.9);
                ar.am(id).cooldowns.insert(1, new_cd);
                packets.push(self.cooldown(ar, id, 1, false));
            }
            packets.extend(Self::basic_slot(ar, id));
        } else if slot == 1 {
            let dlen = dist(start, dest);
            let jdest = point_at(start, dest, (480.0 / dlen).min(1.0));
            let (body, h) = prepare_displacement(ar, id, now, false, false);
            let pos = if h.is_empty() { start } else { body };
            handoff = h;
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ready = Some(JumpCast {
                serial,
                dest: jdest,
                power,
                generation: gen,
            });
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
            }
            packets.extend(Self::object(ar, id, 380221, start, 300, now));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 380201, start, jdest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            ar.qc(id, now + 300, "fire_takeoff", json!(serial));
            packets.extend(ar.sync_speed(id, now));
        } else if slot == 2 {
            packets.extend(ar.b(id, 380301, now, None));
            packets.extend(ar.b(id, 380302, now, None));
            let gen = ar.a(id).generation;
            ar.qc(
                id,
                now + 2000,
                "fire_space",
                json!([power.to_string(), gen]),
            );
        } else {
            for t in [380402, 380403, 380404] {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
            packets.extend(ar.b(id, 380401, now, None));
            packets.extend(ar.b(id, 380402, now, None));
            packets.extend(ar.b(id, 380411, now, None));
            packets.extend(ar.add_shield(id, 380413, power * dl("1.5"), now, None, None));
            packets.extend(Self::basic_slot(ar, id));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(handoff);
        packets
    }
}
