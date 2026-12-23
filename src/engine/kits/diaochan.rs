//! Port of `server/diaochan_actions.py`.
//! kit: 10000074 DiaoChan

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::Row;
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const SLOTS: [(u8, u32); 4] = [(0, 348100), (1, 348201), (2, 348301), (10, 348401)];
const MARKS: [i64; 4] = [348111, 348112, 348113, 348114];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct PendingCast {
    serial: u64,
    slot: u8,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Clone)]
struct CharmCast {
    target: u32,
    target_generation: u32,
    version: i64,
    end: i64,
}

struct State {
    serial: u64,
    ready: Option<PendingCast>,
    dash: Option<PendingCast>,
    space_count: i64,
    space_next_charge: i64,
    flowers: HashMap<u64, PendingCast>,
    charms: HashMap<u64, CharmCast>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            ready: None,
            dash: None,
            space_count: 3,
            space_next_charge: 0,
            flowers: HashMap::new(),
            charms: HashMap::new(),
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

pub struct DiaoChan;

impl DiaoChan {
    fn mark(ar: &mut Arena, id: u32, target: u32, power: Dec, generation: u32, now: i64) -> Packets {
        let fake: Row = Arc::new(HashMap::from([("nEffectType".into(), "49".into())]));
        if !ar.a(target).alive() || ar.a(target).kit.reject_buff(ar, target, &fake, id, now) {
            return vec![];
        }
        let mut count = 0usize;
        for (i, &t) in MARKS.iter().enumerate() {
            if ar.has_buff(target, t, now) {
                count = count.max(i + 1);
            }
        }
        let mut packets = Vec::new();
        for &t in &MARKS {
            if ar.has_buff(target, t, now) {
                packets.extend(ar.remove_buff(target, t, now, false));
            }
        }
        if count < 4 {
            packets.extend(ar.b(id, MARKS[count], now, Some(target)));
            return packets;
        }
        let pos = ar.a(target).position_at(now);
        packets.extend(ar.b(id, 348122, now, Some(target)));
        let my_camp = ar.a(id).camp;
        for vid in ar.ids() {
            if ar.a(vid).alive()
                && ar.a(vid).camp != my_camp
                && dist(pos, ar.a(vid).position_at(now)) <= 192.0
            {
                let ls = if ar.a(id).alive() && generation == ar.a(id).generation {
                    dl(".25")
                } else {
                    Dec::ZERO
                };
                let (dp, _) = ar.damage(
                    id,
                    power,
                    now,
                    Dmg {
                        target: Some(vid),
                        school: School::True,
                        lifesteal: ls,
                        ..Default::default()
                    },
                );
                packets.extend(dp);
                packets.extend(ar.b(id, 348123, now, Some(vid)));
            }
        }
        packets
    }

    fn charm(ar: &mut Arena, id: u32, cserial: u64, now: i64) -> Packets {
        let Some(cast) = st(ar, id).charms.get(&cserial).cloned() else {
            return vec![];
        };
        if !ar.actors.contains_key(&cast.target)
            || !ar.a(cast.target).alive()
            || ar.a(cast.target).generation != cast.target_generation
            || !ar.has_buff(cast.target, 348402, now)
            || ar.a(cast.target).buff_versions.get(&348402).copied() != Some(cast.version)
        {
            return vec![];
        }
        let start = ar.a(cast.target).position_at(now);
        let center = ar.a(id).position_at(now);
        let distance = dist(start, center);
        let speed = 1i64.max(pyround(ar.a(cast.target).stat_i("iSpeed") as f64 * 0.5));
        let step = 100i64.min(cast.end - now);
        let mut packets = Vec::new();
        if distance > 72.0 {
            let (origin, stopped) = prepare_displacement(ar, cast.target, now, false, false);
            packets.extend(stopped);
            let remaining = dist(origin, center);
            let frac = (speed as f64 * step as f64 / 1000.0).min((remaining - 72.0).max(0.0))
                / remaining.max(1.0);
            let dest = point_at(origin, center, frac);
            let duration = ar.set_motion(cast.target, origin, dest, speed, now, 1, false);
            ar.am(cast.target).forced_until = now + duration;
            let tend = ar.a(cast.target).motion.map_or(origin, |m| m.1);
            packets.push(
                Scene {
                    moves: vec![move_event(tend, speed, 1, cast.target)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        if now + step < cast.end {
            ar.qc(id, now + step, "diao_charm", json!(cserial));
        }
        packets
    }

    fn impact(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let ls = if ar.a(id).alive() && f.source_generation == ar.a(id).generation {
            dl(".25")
        } else {
            Dec::ZERO
        };
        let (mut packets, _) = ar.damage(
            id,
            f.raw,
            now,
            Dmg {
                target: Some(target),
                school: School::Energy,
                lifesteal: ls,
                ..Default::default()
            },
        );
        packets.extend(Self::mark(ar, id, target, f.power, f.source_generation, now));
        if matches!(f.template, 348211 | 348301 | 348311) {
            packets.extend(ar.b(id, 348313, now, Some(target)));
        }
        if matches!(f.template, 348301 | 348311)
            && ar.a(id).alive()
            && f.source_generation == ar.a(id).generation
        {
            for slot in [1u8, 10u8] {
                let rem = (ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) - now).max(0);
                ar.am(id)
                    .cooldowns
                    .insert(slot, now + pyround(rem as f64 * 0.7));
                packets.push(DiaoChan.cooldown(ar, id, slot, false));
            }
        }
        if f.template == 348401 && ar.a(target).alive() {
            if ar.pk.as_ref().map_or(false, |pk| pk.finished) {
                return packets;
            }
            for t in [348402, 348403, 348404] {
                packets.extend(ar.b(id, t, now, Some(target)));
            }
            if ar.has_buff(target, 348402, now)
                && ar.a(target).buff_sources.get(&348402).copied() == Some(id)
            {
                let cserial = next_serial(ar, id);
                let tgen = ar.a(target).generation;
                let ver = ar.a(target).buff_versions.get(&348402).copied().unwrap_or(0);
                stm(ar, id).charms.insert(
                    cserial,
                    CharmCast {
                        target,
                        target_generation: tgen,
                        version: ver,
                        end: now + 1000,
                    },
                );
                let (_, stopped) = prepare_displacement(ar, target, now, true, false);
                packets.extend(stopped);
                packets.extend(Self::charm(ar, id, cserial, now));
            }
        }
        packets
    }
}

impl Kit for DiaoChan {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.space_next_charge]
    }

    fn name(&self) -> &'static str {
        "DiaoChanActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(2)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let body = props(
            slot_id(slot),
            slot,
            if slot == 2 { s.space_count as i8 } else { -1 },
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64,
            if slot == 2 {
                s.space_next_charge.max(0) as u64
            } else {
                0
            },
        );
        Packet::new(1572, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.b(id, 348101, now, None);
        packets.extend(ar.b(id, 348102, now, None));
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.dash.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(r) = stm(ar, id).ready.take() {
            packets.push(Packet::new(
                1583,
                W::default().u32(id).u32(slot_id(r.slot)).done(),
            ));
        }
        stm(ar, id).dash = None;
        if ar.a(id).motion.is_some() {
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
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = if let Some(slot) = st(ar, id).ready.as_ref().map(|r| r.slot) {
            if ar.skill_sealed(id, slot, now) {
                self.interrupt(ar, id, now, false)
            } else {
                vec![]
            }
        } else {
            vec![]
        };
        while st(ar, id).space_next_charge != 0 && st(ar, id).space_next_charge <= now {
            let add = ar.skill_cooldown(id, 8000, None);
            let s = stm(ar, id);
            s.space_count = (s.space_count + 1).min(3);
            s.space_next_charge = if s.space_count < 3 {
                s.space_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 2, false));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 348100 {
            return None;
        }
        let returning = f.template == 348311;
        let fan = f.template == 348301 || f.template == 348311;
        if fan && (!ar.a(id).alive() || ar.a(id).generation != f.source_generation) {
            return Some(vec![expired(f.id)]);
        }
        let previous = f.previous;
        let homing = if returning { Some(id) } else { f.target };
        let mut packets = Vec::new();
        let (start, end, reached) = if let Some(hid) = homing {
            if !ar.actors.contains_key(&hid)
                || !ar.a(hid).alive()
                || Some(ar.a(hid).generation) != f.target_generation
                || (!returning && ar.is_untargetable(hid))
            {
                return Some(vec![expired(f.id)]);
            }
            let st_p = f.pos;
            let dst = ar.a(hid).position_at(now);
            let frac = (f.speed as f64 * (now - previous) as f64 / 1000.0
                / dist(st_p, dst).max(1.0))
            .min(1.0);
            let en = point_at(st_p, dst, frac);
            if dst != f.end {
                packets.push(Packet::new(
                    1562,
                    W::default()
                        .u32(f.id)
                        .i16(pyround(st_p.0) as i16)
                        .i16(pyround(st_p.1) as i16)
                        .i16(pyround(dst.0) as i16)
                        .i16(pyround(dst.1) as i16)
                        .done(),
                ));
                f.end = dst;
            }
            (st_p, en, dist(en, dst) < 1.0)
        } else {
            let dur = (f.finish - f.begin) as f64;
            let st_p = point_at(f.start, f.end, (previous - f.begin) as f64 / dur);
            let en = point_at(f.start, f.end, ((now - f.begin) as f64 / dur).min(1.0));
            (st_p, en, now >= f.finish)
        };
        let candidates: Vec<u32> = if let Some(hid) = homing {
            if !returning {
                vec![hid]
            } else {
                ar.ids()
            }
        } else {
            ar.ids()
        };
        let radius = if fan {
            84.0
        } else if f.template == 348401 {
            72.0
        } else {
            36.0
        };
        let my_camp = ar.a(id).camp;
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for tid in candidates {
            let t = ar.a(tid);
            if t.alive()
                && t.camp != my_camp
                && !ar.is_untargetable(tid)
                && !f.hits.contains(&(tid, t.generation))
            {
                if let Some(hit) = ar.actor_contact(start, end, tid, previous, now, radius) {
                    contacts.push((hit, tid));
                }
            }
        }
        contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (_, ident) in contacts {
            if ar.projectile_blocked(id, ident, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            let tgen = ar.a(ident).generation;
            f.hits.insert((ident, tgen));
            packets.extend(Self::impact(ar, id, &f, ident, now));
            if !fan {
                packets.push(blown(f.id));
                return Some(packets);
            }
        }
        f.pos = end;
        if reached || now >= f.begin + 5000 {
            packets.push(expired(f.id));
            if fan && !returning {
                let pos = (pyround(end.0) as f64, pyround(end.1) as f64);
                let dest = ar.a(id).position_at(now);
                let bonus = ar.attr_bonus(id, &[37], now);
                let speed = 1i64.max(pyround(
                    240.0 * (1.0 + bonus.to_string().parse::<f64>().unwrap_or(0.0)),
                ));
                let duration = 1i64.max((dist(pos, dest) * 1000.0 / speed as f64).ceil() as i64);
                let ret_id = ar.new_id(2);
                let mut ret = f.clone();
                ret.id = ret_id;
                ret.template = 348311;
                ret.start = pos;
                ret.end = dest;
                ret.pos = pos;
                ret.begin = now;
                ret.previous = now;
                ret.finish = now + duration;
                ret.speed = speed;
                ret.target = Some(id);
                ret.target_generation = Some(ar.a(id).generation);
                ret.raw = f.power * dl("1.8");
                ret.hits = HashSet::new();
                packets.push(
                    Scene {
                        fires: vec![W::default()
                            .u32(ret_id)
                            .u32(id)
                            .i16(pyround(pos.0) as i16)
                            .i16(pyround(pos.1) as i16)
                            .i16(pyround(dest.0) as i16)
                            .i16(pyround(dest.1) as i16)
                            .i16(speed as i16)
                            .u32(348311)
                            .done()],
                        ..Default::default()
                    }
                    .packet(),
                );
                ar.q(id, now + duration.min(20), Kind::Flight(Box::new(ret)));
            }
            return Some(packets);
        }
        f.previous = now;
        if let Some(hid) = homing {
            let hpos = ar.a(hid).position_at(now);
            let eta = 1i64.max((dist(end, hpos) * 1000.0 / f.speed as f64).ceil() as i64);
            f.finish = (f.begin + 5000).min(now + eta);
        }
        let next_due = (now + 20).min(f.finish);
        ar.q(id, next_due, Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "diao_flowers" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).flowers.get(&serial).cloned() else {
                    return vec![];
                };
                if !ar.a(id).alive() || cast.generation != ar.a(id).generation {
                    return vec![];
                }
                let start = ar.a(id).position_at(now);
                let max_r = if index == 0 { 336.0 } else { 480.0 };
                let my_camp = ar.a(id).camp;
                let mut candidates: Vec<u32> = ar
                    .ids()
                    .into_iter()
                    .filter(|&aid| {
                        let a = ar.a(aid);
                        a.alive()
                            && a.camp != my_camp
                            && !ar.is_untargetable(aid)
                            && dist(start, a.position_at(now)) <= max_r
                            && team_visible(ar, id, aid, now)
                    })
                    .collect();
                if index == 0 && candidates.is_empty() {
                    return vec![];
                }
                let mut packets = Vec::new();
                if !candidates.is_empty() {
                    candidates.sort_by(|&a, &b| {
                        ar.a(a)
                            .info
                            .npc()
                            .cmp(&ar.a(b).info.npc())
                            .then_with(|| {
                                dist(start, ar.a(a).position_at(now))
                                    .total_cmp(&dist(start, ar.a(b).position_at(now)))
                            })
                            .then_with(|| a.cmp(&b))
                    });
                    let target = candidates[0];
                    let tpos = ar.a(target).position_at(now);
                    packets.extend(ar.shoot(
                        id,
                        348211,
                        start,
                        tpos,
                        now,
                        cast.power * dl(".5"),
                        Shot {
                            school: School::Energy,
                            target: Some(target),
                            power: Some(cast.power),
                            through_walls: true,
                            ..Default::default()
                        },
                    ));
                }
                if index < 3 {
                    ar.qc(
                        id,
                        now + 150,
                        "diao_flowers",
                        json!([serial, index + 1]),
                    );
                }
                packets
            }
            "diao_charm" => {
                let cserial = data.as_u64().unwrap_or(0);
                Self::charm(ar, id, cserial, now)
            }
            "diao_dash_end" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id).dash.as_ref().map_or(true, |d| d.serial != serial) {
                    return vec![];
                }
                let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
                stm(ar, id).dash = None;
                {
                    let a = ar.am(id);
                    a.position = origin;
                    a.motion = None;
                    a.forced_until = now;
                }
                let mut packets = stopped;
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "diao_cast" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial {
                    return vec![];
                }
                if !ar.a(id).alive() || ar.skill_sealed(id, cast.slot, now) {
                    return self.interrupt(ar, id, now, false);
                }
                stm(ar, id).ready = None;
                let start = ar.a(id).position_at(now);
                let slot = cast.slot;
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, slot_id(slot), start, cast.dest, 0, 0)],
                    ..Default::default()
                }
                .packet()];
                if slot == 1 {
                    let duration = ar.set_motion(id, start, cast.dest, 960, now, 3, false);
                    ar.am(id).forced_until = now + duration;
                    stm(ar, id).dash = Some(cast.clone());
                    stm(ar, id).flowers.insert(serial, cast.clone());
                    ar.qc(id, now + duration, "diao_dash_end", json!(serial));
                    ar.qc(id, now + 200, "diao_flowers", json!([serial, 0]));
                    for t in [348202, 348203, 348204, 348205, 348211] {
                        let dur = if t == 348202 { Some(1000) } else { None };
                        packets.extend(ar.buff(id, t, now, None, dur, None, false));
                    }
                    let m_end = ar.a(id).motion.map_or(start, |m| m.1);
                    packets.push(
                        Scene {
                            moves: vec![move_event(m_end, 960, 3, id)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                } else if slot == 10 {
                    packets.extend(ar.shoot(
                        id,
                        348401,
                        start,
                        cast.dest,
                        now,
                        cast.power * dl("1.52"),
                        Shot {
                            school: School::Energy,
                            power: Some(cast.power),
                            through_walls: true,
                            ..Default::default()
                        },
                    ));
                } else {
                    let theta = (cast.dest.1 - start.1).atan2(cast.dest.0 - start.0);
                    for offset in [-15.0_f64, 0.0, 15.0] {
                        let angle = theta + offset.to_radians();
                        let dpos = (
                            start.0 + pyround(480.0 * angle.cos()) as f64,
                            start.1 + pyround(480.0 * angle.sin()) as f64,
                        );
                        packets.extend(ar.shoot(
                            id,
                            348301,
                            start,
                            dpos,
                            now,
                            cast.power * dl(".6"),
                            Shot {
                                school: School::Energy,
                                power: Some(cast.power),
                                through_walls: true,
                                ..Default::default()
                            },
                        ));
                    }
                }
                packets.extend(ar.sync_speed(id, now));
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
        mut dest: P,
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
        if !ar.geometry.inside(dest) || start == dest || (slot == 2 && st(ar, id).space_count <= 0)
        {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 3000,
            10 => 8000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut packets = ar.shoot(
                id,
                348100,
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
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 1 {
            let far = point_at(start, dest, 360.0 / dist(start, dest));
            dest = ar.move_destination(id, start, far);
        }
        let serial = next_serial(ar, id);
        let gen = ar.a(id).generation;
        stm(ar, id).ready = Some(PendingCast {
            serial,
            slot,
            dest,
            power,
            generation: gen,
        });
        let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
        let pos = if !stopped.is_empty() { origin } else { start };
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
        }
        ar.qc(id, now + 100, "diao_cast", json!(serial));
        let mut packets = Vec::new();
        if slot == 2 {
            let add = ar.skill_cooldown(id, 8000, None);
            {
                let s = stm(ar, id);
                s.space_count -= 1;
                if s.space_next_charge == 0 {
                    s.space_next_charge = now + add;
                }
            }
            packets.extend(ar.b(id, 348321, now, None));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 1)],
                ..Default::default()
            }
            .packet(),
        );
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}
