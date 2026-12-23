//! Port of `server/baymax_actions.py`.
//! kit: 10000073 Baymax

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{blown, move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashSet;

const SLOTS: [(u8, u32); 4] = [(0, 347100), (1, 347201), (2, 347301), (10, 347401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct GuardCast {
    serial: u64,
    target: u32,
    target_generation: u32,
    power: Dec,
    max_hp: Dec,
    guard_version: Option<i64>,
    previous: i64,
    hits: HashSet<(u32, u32)>,
}

#[derive(Clone)]
struct LinkCast {
    serial: u64,
    target: u32,
    target_generation: u32,
    power: Dec,
    version: i64,
}

#[derive(Clone)]
struct FormCast {
    serial: u64,
    generation: u32,
    power: Dec,
    end: i64,
}

struct State {
    serial: u64,
    e_count: i64,
    e_next_charge: i64,
    passive_ready_at: i64,
    ready: Option<GuardCast>,
    dash: Option<GuardCast>,
    link: Option<LinkCast>,
    form: Option<FormCast>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            e_count: 3,
            e_next_charge: 0,
            passive_ready_at: 0,
            ready: None,
            dash: None,
            link: None,
            form: None,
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

pub struct Baymax;

impl Baymax {
    fn resource_impl(ar: &mut Arena, id: u32, delta: i64) -> Packets {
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

    fn link_slot(ar: &Arena, id: u32) -> Packets {
        let mut out = Vec::new();
        if id == 1 {
            out.push(Baymax.cooldown(ar, id, 10, true));
        }
        out.push(Baymax.cooldown(ar, id, 10, false));
        out
    }

    fn emergency(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if !ar.a(id).alive() || st(ar, id).passive_ready_at > now {
            return vec![];
        }
        let my_camp = ar.a(id).camp;
        let my_pos = ar.a(id).position_at(now);
        let mut allies: Vec<u32> = ar
            .ids()
            .into_iter()
            .filter(|&aid| {
                let a = ar.a(aid);
                a.alive()
                    && a.camp == my_camp
                    && !a.info.flag("map_object")
                    && a.hp <= a.max_hp * dl(".3")
                    && dist(my_pos, a.position_at(now)) <= 360.0
            })
            .collect();
        if allies.is_empty() {
            return vec![];
        }
        allies.sort_by(|&a, &b| {
            let ra = ar.a(a).hp / ar.a(a).max_hp;
            let rb = ar.a(b).hp / ar.a(b).max_hp;
            ra.cmp(&rb).then_with(|| a.cmp(&b))
        });
        let target = allies[0];
        stm(ar, id).passive_ready_at = now + 30000;
        let mut packets = ar.b(id, 347103, now, None);
        packets.extend(ar.b(id, 347102, now, Some(target)));
        packets.extend(ar.b(id, 347104, now, Some(target)));
        let heal = ar.combat_stat(id, "iAttack", now) * dl("4.5");
        packets.extend(ar.restore_hp(target, heal, now));
        packets
    }

    fn valid_link(ar: &Arena, id: u32, now: i64) -> bool {
        let Some(cast) = st(ar, id).link.as_ref() else {
            return false;
        };
        if !ar.a(id).alive() || ar.a(id).mp <= 0 || !ar.actors.contains_key(&cast.target) {
            return false;
        }
        let t = ar.a(cast.target);
        t.alive()
            && t.generation == cast.target_generation
            && ar.has_buff(cast.target, 347401, now)
            && t.buff_versions.get(&347401).copied() == Some(cast.version)
            && dist(ar.a(id).position_at(now), t.position_at(now)) <= 360.0
    }

    fn end_link(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(cast) = stm(ar, id).link.take() else {
            return vec![];
        };
        let mut packets = ar.remove_buff(id, 347402, now, false);
        if ar.actors.contains_key(&cast.target)
            && ar.a(cast.target).buff_versions.get(&347401).copied() == Some(cast.version)
        {
            packets.extend(ar.remove_buff(cast.target, 347401, now, false));
        }
        packets.extend(Self::link_slot(ar, id));
        packets
    }

    fn clear_guard(ar: &mut Arena, cast: &GuardCast, now: i64) -> Packets {
        if ar.actors.contains_key(&cast.target)
            && ar.a(cast.target).buff_versions.get(&347303).copied() == cast.guard_version
        {
            ar.remove_buff(cast.target, 347303, now, false)
        } else {
            vec![]
        }
    }

    fn push(
        ar: &mut Arena,
        target: u32,
        origin: P,
        distance: f64,
        speed: i64,
        now: i64,
    ) -> Packets {
        if !ar.a(target).alive() || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let current = ar.a(target).position_at(now);
        let start = ar.stop_position(target, now, None);
        let length = dist(origin, start);
        let dest = if length > 0.0 {
            point_at(origin, start, 1.0 + distance / length)
        } else {
            (start.0 + distance, start.1)
        };
        if start != current {
            let a = ar.am(target);
            a.position = start;
            a.motion = None;
        }
        let tk = ar.a(target).kit;
        let mut packets = tk.interrupt(ar, target, now, false);
        if start != current {
            packets.push(stop_move(ar.scene_id, target, start));
        }
        let dur = ar.set_motion(target, start, dest, speed, now, 1, false);
        ar.am(target).forced_until = now + dur;
        let tend = ar.a(target).motion.map_or(start, |m| m.1);
        packets.push(
            Scene {
                moves: vec![move_event(tend, speed, 1, target)],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn arrive(ar: &mut Arena, id: u32, cast: GuardCast, target: u32, now: i64) -> Packets {
        stm(ar, id).dash = None;
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = 0;
        }
        let mut packets = Self::clear_guard(ar, &cast, now);
        packets.extend(ar.remove_buff(id, 347302, now, false));
        let sh = cast.max_hp * dl(".5");
        packets.extend(ar.add_shield(id, 347321, sh, now, None, None));
        packets.extend(ar.add_shield(target, 347331, sh, now, Some(id), None));
        packets.extend(ar.b(id, 347322, now, Some(target)));
        let my_camp = ar.a(id).camp;
        for eid in ar.ids() {
            if ar.a(eid).alive()
                && ar.a(eid).camp != my_camp
                && dist(pos, ar.a(eid).position_at(now)) <= 216.0
            {
                packets.extend(Self::push(ar, eid, pos, 240.0, 480, now));
            }
        }
        let fserial = next_serial(ar, id);
        let gen = ar.a(id).generation;
        stm(ar, id).form = Some(FormCast {
            serial: fserial,
            generation: gen,
            power: cast.power,
            end: now + 10000,
        });
        for b in [347324, 347325, 347326, 347327] {
            packets.extend(ar.b(id, b, now, None));
        }
        ar.qc(id, now + 500, "bay_form", json!(fserial));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}

impl Kit for Baymax {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn name(&self) -> &'static str {
        "BaymaxActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1)
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_impl(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let skill = if slot == 10 && s.link.is_some() {
            347421
        } else {
            slot_id(slot)
        };
        let body = props(
            skill,
            slot,
            if slot == 1 { s.e_count as i8 } else { -1 },
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64,
            if slot == 1 {
                s.e_next_charge.max(0) as u64
            } else {
                0
            },
        );
        if changed {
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
            s.ready = None;
            s.dash = None;
            s.link = None;
            s.form = None;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 1000, "bay_mp", json!(gen));
        let mut packets = ar.b(id, 347101, now, None);
        packets.push(
            Scene {
                mp: vec![W::default().u32(id).i32(max_mp as i32).done()],
                ..Default::default()
            }
            .packet(),
        );
        let ready_at = st(ar, id).passive_ready_at;
        if ready_at > now {
            packets.extend(ar.buff(id, 347103, now, None, Some(ready_at - now), None, false));
        }
        packets.extend(Self::link_slot(ar, id));
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        let was_dash = st(ar, id).dash.is_some();
        let cast = stm(ar, id)
            .ready
            .take()
            .or_else(|| stm(ar, id).dash.take());
        stm(ar, id).dash = None;
        if let Some(c) = cast {
            if was_dash {
                let pos = ar.stop_position(id, now, None);
                {
                    let a = ar.am(id);
                    a.position = pos;
                    a.motion = None;
                    a.forced_until = 0;
                }
                packets.push(
                    Scene {
                        moves: vec![move_event(pos, 0, 5, id)],
                        ..Default::default()
                    }
                    .packet(),
                );
            }
            packets.extend(Self::clear_guard(ar, &c, now));
            packets.extend(ar.remove_buff(id, 347302, now, false));
            packets.push(Packet::new(1583, W::default().u32(id).u32(347301).done()));
        }
        if !ar.a(id).alive() {
            packets.extend(Self::end_link(ar, id, now));
            stm(ar, id).form = None;
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let mut packets = if st(ar, id).link.as_ref().map_or(false, |l| l.target == target) {
            Self::end_link(ar, id, now)
        } else {
            vec![]
        };
        let cast_match = st(ar, id)
            .ready
            .as_ref()
            .or_else(|| st(ar, id).dash.as_ref())
            .map_or(false, |c| c.target == target);
        if cast_match {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }

    fn after_any_damage(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        Self::emergency(ar, id, now)
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let has_ready_or_dash = st(ar, id).ready.is_some() || st(ar, id).dash.is_some();
        let dash_no_motion = st(ar, id).dash.is_some() && ar.a(id).motion.is_none();
        if has_ready_or_dash && (ar.skill_sealed(id, 2, now) || dash_no_motion) {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        if st(ar, id).link.is_some() && !Self::valid_link(ar, id, now) {
            packets.extend(Self::end_link(ar, id, now));
        }
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let add = ar.skill_cooldown(id, 6000, None);
            let s = stm(ar, id);
            s.e_count = (s.e_count + 1).min(3);
            s.e_next_charge = if s.e_count < 3 {
                s.e_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets.extend(Self::emergency(ar, id, now));
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        if f.template != 347201 {
            return None;
        }
        if now < f.finish {
            let fin = f.finish;
            ar.q(id, fin, Kind::Flight(Box::new(f)));
            return Some(vec![]);
        }
        let pos = f.end;
        let (ident, pkt) = ar.add_object(id, 347201, pos);
        ar.q(id, now + 100, Kind::ObjectExpire(ident));
        let mut packets = vec![blown(f.id), pkt];
        let mut hit = false;
        let my_camp = ar.a(id).camp;
        for tid in ar.ids() {
            if ar.a(tid).alive()
                && ar.a(tid).camp != my_camp
                && dist(pos, ar.a(tid).position_at(now)) <= 120.0
            {
                hit = true;
                let (dp, _) = ar.damage(
                    id,
                    f.raw,
                    now,
                    Dmg {
                        target: Some(tid),
                        ..Default::default()
                    },
                );
                packets.extend(dp);
                if ar.pk.as_ref().map_or(false, |pk| pk.finished) {
                    return Some(packets);
                }
                packets.extend(Self::push(ar, tid, pos, 120.0, 360, now));
                packets.extend(ar.b(id, 347213, now, Some(tid)));
            }
        }
        if hit && ar.a(id).alive() && ar.a(id).generation == f.source_generation {
            let prev_ver = ar.a(id).buff_versions.get(&347214).copied();
            packets.extend(ar.b(id, 347214, now, None));
            let ver = ar.a(id).buff_versions.get(&347214).copied();
            if ver != prev_ver
                && ar.has_buff(id, 347214, now)
                && ar.a(id).buff_sources.get(&347214).copied() == Some(id)
            {
                let gen = ar.a(id).generation;
                let v = ver.unwrap_or(0);
                for i in 1..=5 {
                    ar.qc(id, now + 200 * i, "bay_refund", json!([gen, v]));
                }
            }
        }
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "bay_mp" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || gen != ar.a(id).generation {
                    return vec![];
                }
                ar.qc(id, now + 1000, "bay_mp", json!(gen));
                Self::resource_impl(ar, id, 5)
            }
            "bay_refund" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let ver = data[1].as_i64().unwrap_or(0);
                if ar.a(id).alive()
                    && ar.a(id).generation == gen
                    && ar.a(id).buff_versions.get(&347214).copied() == Some(ver)
                {
                    Self::resource_impl(ar, id, 5)
                } else {
                    vec![]
                }
            }
            "bay_link" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).link.clone() else {
                    return vec![];
                };
                if cast.serial != serial {
                    return vec![];
                }
                if !Self::valid_link(ar, id, now) || ar.a(id).mp < 10 {
                    return Self::end_link(ar, id, now);
                }
                let mut packets = Self::resource_impl(ar, id, -10);
                packets.extend(ar.restore_hp(id, cast.power, now));
                packets.extend(ar.restore_hp(cast.target, cast.power, now));
                if ar.a(id).mp == 0 {
                    packets.extend(Self::end_link(ar, id, now));
                    return packets;
                }
                ar.qc(id, now + 1000, "bay_link", json!(serial));
                packets
            }
            "bay_ready" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial {
                    return vec![];
                }
                if !ar.a(id).alive()
                    || !ar.actors.contains_key(&cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                    || ar.skill_sealed(id, 2, now)
                    || ar.blocked_base(id, "attack", now)
                {
                    return self.interrupt(ar, id, now, false);
                }
                stm(ar, id).ready = None;
                let start = ar.a(id).position_at(now);
                let dest = ar.a(cast.target).position_at(now);
                let dur = ar.set_motion(id, start, dest, 720, now, 3, false);
                ar.am(id).forced_until = now + dur;
                cast.previous = now;
                stm(ar, id).dash = Some(cast.clone());
                let next_due = (now + 20).min(ar.a(id).forced_until);
                ar.qc(id, next_due, "bay_dash", json!(serial));
                let mut packets = ar.b(id, 347302, now, None);
                let m_end = ar.a(id).motion.map_or(start, |m| m.1);
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 347301, start, dest, cast.target, 0)],
                        moves: vec![move_event(m_end, 720, 3, id)],
                        ..Default::default()
                    }
                    .packet(),
                );
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "bay_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone() else {
                    return vec![];
                };
                if cast.serial != serial {
                    return vec![];
                }
                if ar.a(id).motion.is_none() {
                    return self.interrupt(ar, id, now, false);
                }
                if !ar.a(id).alive()
                    || !ar.actors.contains_key(&cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                    || ar.skill_sealed(id, 2, now)
                    || ar.blocked_base(id, "attack", now)
                {
                    return self.interrupt(ar, id, now, false);
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let my_camp = ar.a(id).camp;
                let mut packets = Vec::new();
                for eid in ar.ids() {
                    let key = (eid, ar.a(eid).generation);
                    let already = st(ar, id)
                        .dash
                        .as_ref()
                        .map_or(true, |d| d.hits.contains(&key));
                    if ar.a(eid).alive()
                        && ar.a(eid).camp != my_camp
                        && !already
                        && ar
                            .actor_contact(start, end, eid, cast.previous, now, TANK_CONTACT_RADIUS)
                            .is_some()
                    {
                        if let Some(d) = stm(ar, id).dash.as_mut() {
                            d.hits.insert(key);
                        }
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl("2.66"),
                            now,
                            Dmg {
                                target: Some(eid),
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        packets.extend(ar.b(id, 347312, now, Some(eid)));
                        if st(ar, id).dash.as_ref().map_or(true, |d| d.serial != serial)
                            || !ar.a(id).alive()
                        {
                            return packets;
                        }
                        if ar.a(id).motion.is_none() {
                            packets.extend(self.interrupt(ar, id, now, false));
                            return packets;
                        }
                    }
                }
                let dest = ar.a(cast.target).position_at(now);
                if dist(end, dest) <= 1.0 {
                    let latest = st(ar, id).dash.clone().unwrap();
                    packets.extend(Self::arrive(ar, id, latest, cast.target, now));
                    return packets;
                }
                if ar.a(id).motion.map(|m| m.1) != Some(dest) {
                    let dur = ar.set_motion(id, end, dest, 720, now, 3, false);
                    ar.am(id).forced_until = now + dur;
                    let m_end = ar.a(id).motion.map_or(end, |m| m.1);
                    packets.push(
                        Scene {
                            moves: vec![move_event(m_end, 720, 3, id)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                }
                if let Some(d) = stm(ar, id).dash.as_mut() {
                    d.previous = now;
                }
                let next_due = (now + 20).min((now + 1).max(ar.a(id).forced_until));
                ar.qc(id, next_due, "bay_dash", json!(serial));
                packets
            }
            "bay_form" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).form.clone() else {
                    return vec![];
                };
                if cast.serial != serial
                    || !ar.a(id).alive()
                    || ar.a(id).generation != cast.generation
                {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 347321, pos, pos, id, 0)],
                    ..Default::default()
                }
                .packet()];
                let my_camp = ar.a(id).camp;
                for tid in ar.ids() {
                    if ar.a(tid).alive()
                        && ar.a(tid).camp != my_camp
                        && dist(pos, ar.a(tid).position_at(now)) <= 144.0
                    {
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl(".5"),
                            now,
                            Dmg {
                                target: Some(tid),
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        if ar.pk.as_ref().map_or(false, |pk| pk.finished) {
                            break;
                        }
                        packets.extend(Self::push(ar, tid, pos, 72.0, 480, now));
                    }
                }
                if now < cast.end {
                    ar.qc(id, now + 500, "bay_form", json!(serial));
                } else {
                    stm(ar, id).form = None;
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
        target_id: u32,
        now: i64,
    ) -> Packets {
        if slot == 10
            && st(ar, id).link.is_some()
            && ar.a(id).alive()
            && ar.a(id).cooldowns.get(&10).copied().unwrap_or(0) <= now
        {
            return Self::end_link(ar, id, now);
        }
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        let my_camp = ar.a(id).camp;
        if slot == 2 || slot == 10 {
            if !ar.actors.contains_key(&target_id) || target_id == id {
                return vec![];
            }
            let t = ar.a(target_id);
            let max_r = if slot == 2 { 1200.0 } else { 336.0 };
            if !t.alive()
                || t.camp != my_camp
                || (slot == 2 && (target_id >> 26) != 0)
                || dist(start, t.position_at(now)) > max_r
            {
                return vec![];
            }
        } else if !ar.geometry.inside(dest) || (slot == 0 && start == dest) {
            return vec![];
        }
        if (slot == 1 && (st(ar, id).e_count <= 0 || dist(start, dest) > 600.0))
            || (slot == 10 && ar.a(id).mp < 20)
        {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => ar.skill_cooldown(id, 1250, Some(1)),
            2 => ar.skill_cooldown(id, 25000, Some(2)),
            10 => 1000,
            _ => 0,
        };
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut packets = ar.shoot(
                id,
                347100,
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
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 1 {
            let charge_cd = ar.skill_cooldown(id, 6000, None);
            {
                let s = stm(ar, id);
                s.e_count -= 1;
                if s.e_next_charge == 0 {
                    s.e_next_charge = now + charge_cd;
                }
            }
            let ident = ar.new_id(2);
            let factor = if ar.has_buff(id, 10400233, now) {
                1.15
            } else {
                1.0
            };
            let finish = now + pyround(500.0 / factor);
            let speed = 1i64.max(pyround(dist(start, dest) * 2.0 * factor));
            let gen = ar.a(id).generation;
            let f = Flight {
                kind: "bullet".into(),
                id: ident,
                start,
                end: dest,
                begin: now,
                finish,
                previous: now,
                raw: power * Dec::from(2),
                school: School::Physical,
                basic: false,
                template: 347201,
                proc_: false,
                source_generation: gen,
                target: None,
                target_generation: None,
                speed,
                pos: start,
                lifesteal: Dec::ZERO,
                attacker_ap: None,
                reflected: false,
                power: Dec::ZERO,
                hits: Default::default(),
                through_walls: false,
                attack_key: (0, 0, 0, 0),
                hp_fraction: None,
                critical_display: false,
                borrow_serial: None,
                context: Value::Null,
            };
            ar.q(id, finish, Kind::Flight(Box::new(f)));
            return vec![
                Scene {
                    fires: vec![W::default()
                        .u32(ident)
                        .u32(id)
                        .i16(pyround(start.0) as i16)
                        .i16(pyround(start.1) as i16)
                        .i16(pyround(dest.0) as i16)
                        .i16(pyround(dest.1) as i16)
                        .i16(speed as i16)
                        .u32(347201)
                        .done()],
                    ..Default::default()
                }
                .packet(),
                self.cooldown(ar, id, 1, false),
            ];
        }
        let serial = next_serial(ar, id);
        let tgen = ar.a(target_id).generation;
        let tpos = ar.a(target_id).position_at(now);
        let max_hp = ar.a(id).max_hp;
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 2 {
            {
                let a = ar.am(id);
                a.position = start;
                a.motion = None;
            }
            packets.extend(ar.b(id, 347303, now, Some(target_id)));
            let guard_version = ar.a(target_id).buff_versions.get(&347303).copied();
            stm(ar, id).ready = Some(GuardCast {
                serial,
                target: target_id,
                target_generation: tgen,
                power,
                max_hp,
                guard_version,
                previous: now,
                hits: HashSet::new(),
            });
            ar.qc(id, now + 500, "bay_ready", json!(serial));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 347301, start, tpos, target_id, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        packets.extend(Self::resource_impl(ar, id, -20));
        packets.extend(ar.b(id, 347401, now, Some(target_id)));
        packets.extend(ar.b(id, 347402, now, None));
        let version = ar.a(target_id).buff_versions.get(&347401).copied().unwrap_or(0);
        stm(ar, id).link = Some(LinkCast {
            serial,
            target: target_id,
            target_generation: tgen,
            power,
            version,
        });
        ar.qc(id, now + 1000, "bay_link", json!(serial));
        packets.extend(Self::link_slot(ar, id));
        packets
    }
}
