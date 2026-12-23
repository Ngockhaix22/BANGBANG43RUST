//! Port of `server/ox_actions.py`.
//! kit: 10000103 Ox

use super::super::arena::{Actor, Arena, Dmg, Motion, Shot};
use super::super::geometry::{dist, point_at, P, TANK_CONTACT_RADIUS};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, ds, Dec, HitResult, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashSet;

const SLOTS: [(u8, u32); 4] = [(0, 378100), (1, 378201), (2, 378301), (10, 378401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    slot: u8,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Clone)]
struct HeldTarget {
    generation: u32,
    motion: Option<Motion>,
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    power: Dec,
    previous: i64,
    hits: HashSet<(u32, u32)>,
    held: IndexMap<u32, HeldTarget>,
}

struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    dash: Option<DashCast>,
    r_count: i64,
    r_next_charge: i64,
    received: Dec,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            ready: None,
            dash: None,
            r_count: 2,
            r_next_charge: 0,
            received: Dec::ZERO,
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

pub struct Ox;

impl Ox {
    fn enemies(ar: &Arena, id: u32, center: P, radius: f64, now: i64) -> Vec<u32> {
        let my_camp = ar.a(id).camp;
        ar.actors
            .values()
            .filter(|a| {
                a.alive()
                    && a.camp != my_camp
                    && ar.is_area_targetable(a.id)
                    && dist(center, a.position_at(now)) <= radius
            })
            .map(|a| a.id)
            .collect()
    }

    fn cry(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if !ar.a(id).alive() || ar.pk_finished() {
            return vec![];
        }
        let center = ar.a(id).position_at(now);
        let power = ar.combat_stat(id, "iAttack", now);
        let mut packets = vec![Scene {
            skills: vec![ar.skill_ev(id, 378501, center, center, id, 0)],
            ..Default::default()
        }
        .packet()];
        packets.extend(ar.b(id, 378131, now, None));
        packets.extend(ar.b(id, 378502, now, None));
        for target in Self::enemies(ar, id, center, 240.0, now) {
            let stacks = if ar.has_buff(target, 378503, now)
                && ar.a(target).buff_sources.get(&378503).copied() == Some(id)
            {
                ar.a(target).buff_stacks.get(&378503).copied().unwrap_or(0) as i64
            } else {
                0
            };
            let (dp, _) = ar.damage(
                id,
                power * dl(".5") * (Dec::ONE + dl(".15") * d(stacks)),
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
            packets.extend(ar.b(id, 378503, now, Some(target)));
            packets.extend(ar.b(id, 378505, now, Some(target)));
        }
        packets
    }

    fn finish_dash(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(cast) = stm(ar, id).dash.take() else {
            return vec![];
        };
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
        }
        let mut packets = vec![Scene {
            moves: vec![move_event(pos, 0, 5, id)],
            ..Default::default()
        }
        .packet()];
        let finished = ar.pk_finished();
        for (ident, held) in cast.held {
            if !ar.has(ident) {
                continue;
            }
            let t = ar.a(ident);
            if t.generation == held.generation
                && (t.motion == held.motion || (finished && t.motion.is_none()))
            {
                let tpos = t.position_at(now);
                let tm = ar.am(ident);
                tm.position = tpos;
                tm.motion = None;
                tm.forced_until = now;
                packets.push(
                    Scene {
                        moves: vec![move_event(tpos, 0, 5, ident)],
                        ..Default::default()
                    }
                    .packet(),
                );
            }
        }
        if !finished {
            packets.extend(ar.sync_speed(id, now));
        }
        packets
    }

    fn shield(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let gen = ar.a(id).generation;
        let max_hp = ar.a(id).max_hp;
        let amount = (max_hp * dl(".05")).to_string();
        let mut packets = ar.add_shield(id, 378202, max_hp * dl(".25"), now, None, None);
        packets.extend(ar.b(id, 378203, now, None));
        let version = ar.a(id).buff_versions.get(&378202).copied().unwrap_or(0);
        // Note: in Python, _queue is called BEFORE add_shield, and mutates cast['version'] after.
        // Event ordering: add_shield queues shield_expire at now+4000, while ox_convert index 5 is
        // at now+4000 too — so ox_convert MUST have smaller heap serial than shield_expire!
        // Wait: in Python _shield queues ox_convert BEFORE add_shield! Let's match that exact order:
        // We can read expected next version, or queue before and pass version via state!
        let _ = (gen, amount, version);
        packets
    }

    fn shield_exact(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let gen = ar.a(id).generation;
        let max_hp = ar.a(id).max_hp;
        let amount = (max_hp * dl(".05")).to_string();
        // Predict the buff version that add_shield(378202) will assign:
        // Arena::buff increments buff_versions[378202] by 1 (when not reused).
        let expected_ver = ar.a(id).buff_versions.get(&378202).copied().unwrap_or(0) + 1;
        for index in 1..=5 {
            ar.qc(
                id,
                now + 800 * index,
                "ox_convert",
                json!([gen, expected_ver, amount]),
            );
        }
        let mut packets = ar.add_shield(id, 378202, max_hp * dl(".25"), now, None, None);
        packets.extend(ar.b(id, 378203, now, None));
        packets
    }

    fn dash_tick(ar: &mut Arena, id: u32, serial: u64, now: i64) -> Packets {
        let Some(cast) = st(ar, id).dash.clone() else {
            return vec![];
        };
        if cast.serial != serial || !ar.a(id).alive() {
            return vec![];
        }
        if ar.a(id).motion.is_none() {
            return Self::finish_dash(ar, id, now);
        }
        let start = ar.a(id).position_at(cast.previous);
        let end = ar.a(id).position_at(now);
        let my_camp = ar.a(id).camp;
        let mut packets = Vec::new();
        for tid in ar.ids() {
            if !ar.has(tid) {
                continue;
            }
            let tgen = ar.a(tid).generation;
            let key = (tid, tgen);
            if !ar.a(tid).alive()
                || ar.a(tid).camp == my_camp
                || ar.is_untargetable(tid)
                || st(ar, id)
                    .dash
                    .as_ref()
                    .map_or(true, |d| d.hits.contains(&key))
            {
                continue;
            }
            if ar
                .actor_contact(start, end, tid, cast.previous, now, TANK_CONTACT_RADIUS)
                .is_none()
            {
                continue;
            }
            if let Some(d) = stm(ar, id).dash.as_mut() {
                d.hits.insert(key);
            }
            if !ar.cc_immune(tid, now, false) {
                let tk = ar.a(tid).kit;
                packets.extend(tk.interrupt(ar, tid, now, false));
                if st(ar, id).dash.as_ref().map(|d| d.serial) != Some(serial) {
                    return packets;
                }
                let Some(my_motion) = ar.a(id).motion else {
                    packets.extend(Self::finish_dash(ar, id, now));
                    return packets;
                };
                let tpos = ar.a(tid).position_at(now);
                ar.set_motion(tid, tpos, my_motion.1, 360, now, 1, false);
                let tmot = ar.a(tid).motion;
                ar.am(tid).forced_until = tmot.map(|m| m.3).unwrap_or(now);
                if let Some(d) = stm(ar, id).dash.as_mut() {
                    d.held.insert(
                        tid,
                        HeldTarget {
                            generation: tgen,
                            motion: tmot,
                        },
                    );
                }
                let tdest = tmot.map(|m| m.1).unwrap_or(my_motion.1);
                packets.push(
                    Scene {
                        moves: vec![move_event(tdest, 360, 1, tid)],
                        ..Default::default()
                    }
                    .packet(),
                );
            }
            let (dp, _) = ar.damage(
                id,
                cast.power * dl("1.62"),
                now,
                Dmg {
                    target: Some(tid),
                    ..Default::default()
                },
            );
            packets.extend(dp);
            if ar.pk_finished() {
                packets.extend(Self::finish_dash(ar, id, now));
                return packets;
            }
            packets.extend(ar.b(id, 378213, now, Some(tid)));
            if st(ar, id).dash.as_ref().map(|d| d.serial) != Some(serial) {
                return packets;
            }
            if ar.a(id).motion.is_none() {
                packets.extend(Self::finish_dash(ar, id, now));
                return packets;
            }
        }
        let m_end = ar.a(id).motion.map(|m| m.3).unwrap_or(now);
        if now >= m_end {
            packets.extend(Self::finish_dash(ar, id, now));
            return packets;
        }
        if let Some(d) = stm(ar, id).dash.as_mut() {
            d.previous = now;
        }
        ar.qc(id, (now + 20).min(m_end), "ox_dash", json!(serial));
        packets
    }
}

impl Kit for Ox {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn name(&self) -> &'static str {
        "OxActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(10)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(
            slot_id(slot),
            slot,
            if slot == 10 { s.r_count as i8 } else { -1 },
            end,
            if slot == 10 {
                s.r_next_charge.max(0) as u64
            } else {
                0
            },
        );
        Packet::new(1572, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).received = Dec::ZERO;
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "ox_periodic", json!(gen));
        let mut packets = ar.b(id, 378111, now, None);
        packets.extend(ar.b(id, 378112, now, None));
        packets.extend(ar.b(id, 378113, now, None));
        packets
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if !ar.has_buff(id, 378131, now) {
            return Dec::ZERO;
        }
        let stacks = d(ar.a(id).buff_stacks.get(&378131).copied().unwrap_or(0) as i64);
        let mut val = Dec::ZERO;
        if attrs.contains(&6) {
            val -= dl(".05") * stacks;
        }
        if attrs.contains(&7) {
            val += dl(".1") * stacks;
        }
        val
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
        if !ar.a(id).alive() {
            return vec![];
        }
        stm(ar, id).received += hit.hp_loss;
        let mut packets = Vec::new();
        let threshold = ar.a(id).max_hp * dl(".1");
        while st(ar, id).received >= threshold && ar.a(id).alive() {
            stm(ar, id).received -= threshold;
            packets.extend(Self::cry(ar, id, now));
        }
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
        if let Some(ready) = stm(ar, id).ready.take() {
            if ready.slot == 2 {
                let cd = ar.skill_cooldown(id, 5000, Some(2));
                ar.am(id).cooldowns.insert(2, now + cd);
                packets.push(self.cooldown(ar, id, 2, false));
            }
            packets.push(Packet::new(
                1583,
                W::default().u32(id).u32(slot_id(ready.slot)).done(),
            ));
        }
        packets.extend(Self::finish_dash(ar, id, now));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if let Some(slot) = st(ar, id).ready.as_ref().map(|r| r.slot) {
            if ar.skill_sealed(id, slot, now) {
                packets.extend(self.interrupt(ar, id, now, false));
            }
        }
        while st(ar, id).r_next_charge != 0 && st(ar, id).r_next_charge <= now {
            let add = ar.skill_cooldown(id, 6000, None);
            let s = stm(ar, id);
            s.r_count = (s.r_count + 1).min(2);
            s.r_next_charge = if s.r_count < 2 {
                s.r_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "ox_periodic" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || gen != ar.a(id).generation {
                    return vec![];
                }
                ar.qc(id, now + 3000, kind, json!(gen));
                Self::cry(ar, id, now)
            }
            "ox_convert" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let ver = data[1].as_i64().unwrap_or(0);
                let amt = ds(data[2].as_str().unwrap_or("0"));
                if !ar.a(id).alive()
                    || gen != ar.a(id).generation
                    || ar.a(id).buff_versions.get(&378202).copied() != Some(ver)
                {
                    return vec![];
                }
                let Some(idx) = ar
                    .a(id)
                    .shields
                    .iter()
                    .position(|s| s.id == "378202" && s.expires_ms >= now)
                else {
                    return vec![];
                };
                let cur_rem = ar.a(id).shields[idx].remaining;
                let take = cur_rem.min(amt);
                let remaining = cur_rem - take;
                ar.am(id).shields[idx].remaining = remaining;
                let mut packets = vec![ar.shield_packet(id, now)];
                packets.extend(ar.restore_hp(id, take, now));
                if remaining == Dec::ZERO {
                    packets.extend(ar.remove_buff(id, 378202, now, false));
                    packets.extend(ar.remove_buff(id, 378203, now, false));
                }
                packets
            }
            "ox_dash" => Self::dash_tick(ar, id, data.as_u64().unwrap_or(0), now),
            "ox_after_cc" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let gen = data[1].as_u64().unwrap_or(0) as u32;
                let buff = data[2].as_i64().unwrap_or(0);
                let ver = data[3].as_i64().unwrap_or(0);
                let slot = data[4].as_u64().unwrap_or(0) as u8;
                if !ar.has(ident)
                    || !ar.a(ident).alive()
                    || ar.a(ident).generation != gen
                    || ar.a(ident).buff_versions.get(&buff).copied() != Some(ver)
                {
                    return vec![];
                }
                let mut packets = Vec::new();
                let list: &[i64] = if slot == 2 {
                    &[378302, 378303]
                } else {
                    &[378411, 378412, 378413]
                };
                let dur = if slot == 2 { 2500 } else { 2000 };
                for &t in list {
                    packets.extend(ar.buff(id, t, now, Some(ident), Some(dur), None, false));
                }
                packets
            }
            "ox_ready" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() || cast.generation != ar.a(id).generation {
                    return vec![];
                }
                if ar.skill_sealed(id, cast.slot, now) {
                    return self.interrupt(ar, id, now, false);
                }
                stm(ar, id).ready = None;
                let slot = cast.slot;
                let start = ar.a(id).position_at(now);
                let mut packets = ar.sync_speed(id, now);
                if slot == 1 {
                    let dlen = dist(start, cast.dest).max(1.0);
                    let dest = point_at(start, cast.dest, (408.0 / dlen).min(1.0));
                    let duration = ar.set_motion(id, start, dest, 360, now, 3, false);
                    ar.am(id).forced_until = now + duration;
                    let dash_serial = next_serial(ar, id);
                    stm(ar, id).dash = Some(DashCast {
                        serial: dash_serial,
                        power: cast.power,
                        previous: now,
                        hits: HashSet::new(),
                        held: IndexMap::new(),
                    });
                    packets.extend(Self::shield_exact(ar, id, now));
                    let mdest = ar.a(id).motion.map(|m| m.1).unwrap_or(dest);
                    let m_end = ar.a(id).motion.map(|m| m.3).unwrap_or(now + duration);
                    packets.push(
                        Scene {
                            moves: vec![move_event(mdest, 360, 3, id)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                    packets.extend(ar.sync_speed(id, now));
                    ar.qc(id, (now + 20).min(m_end), "ox_dash", json!(dash_serial));
                    return packets;
                }
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, slot_id(slot), start, cast.dest, 0, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                let dlen = dist(start, cast.dest).max(1.0);
                let dir = ((cast.dest.0 - start.0) / dlen, (cast.dest.1 - start.1) / dlen);
                let radius = if slot == 2 {
                    720.0_f64.hypot(132.0)
                } else {
                    240.0
                };
                for target in Self::enemies(ar, id, start, radius, now) {
                    let pos = ar.a(target).position_at(now);
                    let delta = (pos.0 - start.0, pos.1 - start.1);
                    if slot == 2 {
                        let proj = delta.0 * dir.0 + delta.1 * dir.1;
                        let perp = (delta.0 * dir.1 - delta.1 * dir.0).abs();
                        if !(0.0..=720.0).contains(&proj) || perp > 96.0 + 36.0 {
                            continue;
                        }
                    }
                    let mult = if slot == 2 { dl("3.57") } else { Dec::ONE };
                    let (dp, _) = ar.damage(
                        id,
                        cast.power * mult,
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
                    let buff = if slot == 2 { 378304 } else { 378402 };
                    packets.extend(ar.b(id, buff, now, Some(target)));
                    if ar.has_buff(target, buff, now) {
                        let end_at = ar
                            .active_buffs
                            .get(&(target, buff))
                            .map(|b| b.1)
                            .unwrap_or(now);
                        let duration = end_at - now;
                        let tgen = ar.a(target).generation;
                        let ver = ar.a(target).buff_versions.get(&buff).copied().unwrap_or(0);
                        ar.qc(
                            id,
                            now + duration,
                            "ox_after_cc",
                            json!([target, tgen, buff, ver, slot]),
                        );
                        let sp = dist(start, pos);
                        if slot == 10 && sp > 0.0 {
                            let push_dest = point_at(start, pos, 1.0 + 72.0 / sp);
                            let (body, stopped) = prepare_displacement(ar, target, now, false, false);
                            packets.extend(stopped);
                            let travel = ar.set_motion(target, body, push_dest, 360, now, 1, false);
                            ar.am(target).forced_until = now + travel;
                            let mdest = ar.a(target).motion.map(|m| m.1).unwrap_or(push_dest);
                            packets.push(
                                Scene {
                                    moves: vec![move_event(mdest, 360, 1, target)],
                                    ..Default::default()
                                }
                                .packet(),
                            );
                        }
                    }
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
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
            || (slot == 10 && st(ar, id).r_count <= 0)
        {
            return vec![];
        }
        if slot != 10 && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 25000,
            10 => 3000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut packets = ar.shoot(
                id,
                378100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Physical,
                    basic: true,
                    ..Default::default()
                },
            );
            packets.push(self.cooldown(ar, id, slot, false));
            return packets;
        }
        if slot == 10 {
            let add = ar.skill_cooldown(id, 6000, None);
            let s = stm(ar, id);
            s.r_count -= 1;
            if s.r_next_charge == 0 {
                s.r_next_charge = now + add;
            }
        }
        let mut packets = Self::cry(ar, id, now);
        if !ar.a(id).alive() || ar.pk_finished() {
            packets.push(self.cooldown(ar, id, slot, false));
            return packets;
        }
        let (body, handoff) = prepare_displacement(ar, id, now, false, false);
        let body = if handoff.is_empty() { start } else { body };
        let serial = next_serial(ar, id);
        let gen = ar.a(id).generation;
        stm(ar, id).ready = Some(ReadyCast {
            serial,
            slot,
            dest,
            power,
            generation: gen,
        });
        {
            let a = ar.am(id);
            a.position = body;
            a.motion = None;
        }
        let delay = if slot == 2 { 1000 } else { 300 };
        ar.qc(id, now + delay, "ox_ready", json!(serial));
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 1)],
                ..Default::default()
            }
            .packet(),
        );
        packets.extend(ar.sync_speed(id, now));
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(handoff);
        packets
    }
}
