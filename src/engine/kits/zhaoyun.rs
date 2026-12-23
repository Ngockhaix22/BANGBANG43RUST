//! Port of `server/zhaoyun_actions.py`.
//! kit: 10000067 ZhaoYun

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::geometry::{point_at, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, in_cone, in_strip, prepare_displacement};
use super::super::num::{d, dl, Dec, HitResult, School};
use super::super::protocol::{move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashSet;

const SLOTS: [(u8, u32); 4] = [(0, 342100), (1, 342201), (2, 342301), (10, 342401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    start: P,
    previous: i64,
    end: i64,
    power: Dec,
    hits: HashSet<(u32, u32)>,
}

#[derive(Clone)]
struct ChannelCast {
    serial: u64,
    dest: P,
    power: Dec,
    aim_pending: bool,
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    start: P,
    dest: P,
    generation: u32,
    targets: Vec<(u32, u32)>,
}

struct State {
    serial: u64,
    e_count: i64,
    r_count: i64,
    e_next_charge: i64,
    r_next_charge: i64,
    rage_damage: Dec,
    ready: Option<ReadyCast>,
    channel: Option<ChannelCast>,
    dash: Option<DashCast>,
    r_visual: Option<u64>,
    pending_pulls: std::collections::HashMap<u64, ReadyCast>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            e_count: 2,
            r_count: 2,
            e_next_charge: 0,
            r_next_charge: 0,
            rage_damage: Dec::ZERO,
            ready: None,
            channel: None,
            dash: None,
            r_visual: None,
            pending_pulls: Default::default(),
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

pub struct ZhaoYun;

impl ZhaoYun {
    /// Passive lifesteal. Skills pass the victim's id through `skill_lifesteal`; basic shots do not
    /// know it yet, so the arena applies `lifesteal_on_npc` on contact.
    fn lifesteal(ar: &Arena, id: u32, basic: bool, now: i64) -> Dec {
        if !ar.a(id).alive() {
            return Dec::ZERO;
        }
        if basic && ar.zhaoyun_live_rules {
            return dl(".25");
        }
        let count = if ar.has_buff(id, 342103, now) {
            ar.a(id).buff_stacks.get(&342103).copied().unwrap_or(0)
        } else {
            0
        };
        (if basic { dl(".25") } else { dl(".5") }) + dl(".15") * d(count)
    }

    /// E / R: heal only off tanks (player or bot), never off NPCs, turrets or map objects.
    fn skill_lifesteal(ar: &Arena, id: u32, target: u32, now: i64) -> Dec {
        if ar.a(target).info.npc() {
            return Dec::ZERO;
        }
        Self::lifesteal(ar, id, false, now)
    }

    /// Live rule: follow the enemies Space just pulled. Hard control (stun, charm, stasis, held)
    /// cancels it; an E dash in progress is ended first, an R channel keeps going from the new spot.
    fn blink_to_pull(&self, ar: &mut Arena, id: u32, center: P, now: i64) -> Packets {
        if ar.blocked_base(id, "attack", now) {
            return vec![];
        }
        let mut packets = if st(ar, id).dash.is_some() {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        };
        let start = ar.a(id).position_at(now);
        let dest = ar.blink_destination(id, start, center);
        let a = ar.am(id);
        a.position = dest;
        a.motion = None;
        a.forced_until = now;
        packets.push(
            Scene {
                moves: vec![move_event(dest, 0, 5, id)],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn stop_packets(ar: &Arena, id: u32, packets: Packets, position: P, movement: Packets) -> Packets {
        let stop = stop_move(ar.scene_id, id, position);
        let mut attrs = Vec::new();
        let mut head = Vec::new();
        for p in packets {
            if p.mid == 1560 {
                attrs.push(p);
            } else if p != stop && !movement.contains(&p) {
                head.push(p);
            }
        }
        head.push(stop);
        head.extend(movement);
        head.extend(attrs);
        head
    }
}

impl Kit for ZhaoYun {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge, &mut s.r_next_charge]
    }

    fn name(&self) -> &'static str {
        "ZhaoYunActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn lifesteal_on_npc(&self) -> bool {
        false
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1) || slot == Some(10)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let count = match slot {
            1 => s.e_count as i8,
            10 => s.r_count as i8,
            _ => -1,
        };
        let next_charge = match slot {
            1 => s.e_next_charge.max(0) as u64,
            10 => s.r_next_charge.max(0) as u64,
            _ => 0,
        };
        let body = props(
            slot_id(slot),
            slot,
            count,
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64,
            next_charge,
        );
        Packet::new(1572, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).rage_damage = Dec::ZERO;
        ar.b(id, 342101, now, None)
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if attrs.contains(&2) && ar.has_buff(id, 342102, now) {
            let stacks = ar.a(id).buff_stacks.get(&342102).copied().unwrap_or(0);
            dl(".05") * d(stacks)
        } else {
            Dec::ZERO
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if ar.a(id).alive() && f.source_generation == ar.a(id).generation {
            f.lifesteal = Self::lifesteal(ar, id, f.basic, now);
        }
        Some(ar.base_flight(id, f, now))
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
        let prev = if ar.has_buff(id, 342102, now) {
            ar.a(id).buff_stacks.get(&342102).copied().unwrap_or(0)
        } else {
            0
        };
        let count = (prev + 1).min(10);
        let mut packets = ar.buff(id, 342102, now, None, None, Some(count), false);
        packets.extend(ar.buff(id, 342103, now, None, None, Some(count), false));
        let step = ar.a(id).max_hp * dl(".05");
        let ticks = {
            let s = stm(ar, id);
            s.rage_damage += hit.hp_loss;
            let mut n = 0i64;
            if step > Dec::ZERO {
                while s.rage_damage >= step {
                    s.rage_damage -= step;
                    n += 1;
                }
            }
            n
        };
        if ticks > 0 {
            if st(ar, id).e_next_charge != 0 {
                let s = stm(ar, id);
                s.e_next_charge = now.max(s.e_next_charge - 500 * ticks);
                packets.push(self.cooldown(ar, id, 1, false));
            }
            if st(ar, id).r_next_charge != 0 {
                let s = stm(ar, id);
                s.r_next_charge = now.max(s.r_next_charge - 500 * ticks);
                packets.push(self.cooldown(ar, id, 10, false));
            }
        }
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.channel.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.channel.is_some() || s.dash.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        let has_ready = st(ar, id).ready.is_some();
        let has_channel = st(ar, id).channel.is_some();
        let has_dash = st(ar, id).dash.is_some();
        let has_r_vis = st(ar, id).r_visual.is_some();
        if has_ready || has_channel || has_dash {
            let mut pos = ar.a(id).position_at(now);
            if has_dash {
                let origin = ar
                    .a(id)
                    .motion
                    .map(|m| m.0)
                    .or_else(|| st(ar, id).dash.as_ref().map(|d| d.start))
                    .unwrap_or(pos);
                pos = ar.move_destination(id, origin, pos);
            }
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
            }
            packets.push(stop_move(ar.scene_id, id, pos));
        }
        if has_ready {
            packets.push(Packet::new(1583, W::default().u32(id).u32(342301).done()));
        }
        if has_channel || has_r_vis {
            packets.push(Packet::new(1583, W::default().u32(id).u32(342401).done()));
        }
        let controlled = has_channel || has_dash;
        {
            let s = stm(ar, id);
            s.r_visual = None;
            s.ready = None;
            s.channel = None;
            s.dash = None;
        }
        ar.am(id).forced_until = now;
        if controlled {
            for template in [342211, 342402, 342403, 50353] {
                packets.extend(ar.remove_buff(id, template, now, false));
            }
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let add = ar.skill_cooldown(id, 8000, None);
            let s = stm(ar, id);
            s.e_count = (s.e_count + 1).min(2);
            s.e_next_charge = if s.e_count < 2 {
                s.e_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 1, false));
        }
        while st(ar, id).r_next_charge != 0 && st(ar, id).r_next_charge <= now {
            let add = ar.skill_cooldown(id, 8000, None);
            let s = stm(ar, id);
            s.r_count = (s.r_count + 1).min(2);
            s.r_next_charge = if s.r_count < 2 {
                s.r_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 10, false));
        }
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 2, now) {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "zhao_visual_end" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id).r_visual != Some(serial) {
                    return vec![];
                }
                stm(ar, id).r_visual = None;
                vec![Packet::new(1583, W::default().u32(id).u32(342401).done())]
            }
            "zhao_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let mut packets = Vec::new();
                for target in ar.enemies(id, false) {
                    let key = (target, ar.a(target).generation);
                    let already = st(ar, id)
                        .dash
                        .as_ref()
                        .map_or(true, |d| d.hits.contains(&key));
                    if already
                        || ar
                            .actor_contact(start, end, target, cast.previous, now, TANK_CONTACT_RADIUS)
                            .is_none()
                    {
                        continue;
                    }
                    if let Some(d) = stm(ar, id).dash.as_mut() {
                        d.hits.insert(key);
                    }
                    let ls = Self::skill_lifesteal(ar, id, target, now);
                    let (dp, _) = ar.damage(
                        id,
                        cast.power * dl("2.06"),
                        now,
                        Dmg {
                            target: Some(target),
                            lifesteal: ls,
                            ..Default::default()
                        },
                    );
                    packets.extend(dp);
                    for t in [342205, 342206, 342208] {
                        packets.extend(ar.b(id, t, now, Some(target)));
                    }
                    packets.extend(ar.buff(id, 342207, now, None, Some(3000), None, false));
                    if let Some(my_motion) = ar.a(id).motion {
                        if ar.a(target).alive() && !ar.cc_immune(target, now, false) {
                            let tk = ar.a(target).kit;
                            packets.extend(tk.interrupt(ar, target, now, false));
                            let tpos = ar.a(target).position_at(now);
                            let dur = ar.set_motion(target, tpos, my_motion.1, 600, now, 1, false);
                            ar.am(target).forced_until = now + dur;
                            let tend = ar.a(target).motion.map_or(tpos, |m| m.1);
                            packets.push(
                                Scene {
                                    moves: vec![move_event(tend, 600, 1, target)],
                                    ..Default::default()
                                }
                                .packet(),
                            );
                        }
                    }
                }
                let m_end_ts = ar.a(id).motion.map(|m| m.3);
                if m_end_ts.map_or(true, |me| now >= cast.end.min(me)) {
                    {
                        let a = ar.am(id);
                        a.position = end;
                        a.motion = None;
                        a.forced_until = now;
                    }
                    packets.push(stop_move(ar.scene_id, id, end));
                    stm(ar, id).dash = None;
                    packets.extend(ar.remove_buff(id, 342211, now, false));
                    packets.extend(ar.remove_buff(id, 50353, now, false));
                    return packets;
                }
                if let Some(d) = stm(ar, id).dash.as_mut() {
                    d.previous = now;
                }
                ar.qc(id, (now + 20).min(m_end_ts.unwrap()), "zhao_dash", json!(serial));
                packets
            }
            "zhao_stab" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).channel.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                let start = ar.a(id).position_at(now);
                let mut packets = if st(ar, id).r_visual.is_some() {
                    vec![Packet::new(1583, W::default().u32(id).u32(342401).done())]
                } else {
                    vec![]
                };
                stm(ar, id).r_visual = Some(serial);
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 342401, start, cast.dest, 0, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                for target in ar.enemies(id, true) {
                    if in_cone(ar.a(target).position_at(now), start, cast.dest, 240.0, 90.0) {
                        let mut raw = cast.power * dl(".5");
                        if ar.has_buff(target, 342208, now)
                            && ar.a(target).buff_sources.get(&342208).copied() == Some(id)
                        {
                            raw *= dl("1.25");
                        }
                        let ls = Self::skill_lifesteal(ar, id, target, now);
                        let (dp, _) = ar.damage(
                            id,
                            raw,
                            now,
                            Dmg {
                                target: Some(target),
                                lifesteal: ls,
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                    }
                }
                if index == 5 {
                    stm(ar, id).channel = None;
                    ar.qc(id, now + 200, "zhao_visual_end", json!(serial));
                    packets.push(stop_move(ar.scene_id, id, start));
                    packets.extend(ar.remove_buff(id, 342402, now, false));
                    packets.extend(ar.remove_buff(id, 342403, now, false));
                    packets.extend(ar.remove_buff(id, 50353, now, false));
                    packets.extend(ar.sync_speed(id, now));
                } else if ar.a(id).human() && !cast.aim_pending {
                    if let Some(c) = stm(ar, id).channel.as_mut() {
                        c.aim_pending = true;
                    }
                    packets.push(Packet::new(1590, vec![]).private(id));
                }
                packets
            }
            "zhao_field" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let mut packets = Vec::new();
                cast.targets.clear();
                for target in ar.enemies(id, true) {
                    if in_strip(
                        ar.a(target).position_at(now),
                        cast.start,
                        cast.dest,
                        480.0,
                        192.0,
                    ) {
                        let ver = ar.a(target).buff_versions.get(&342304).copied().unwrap_or(0);
                        packets.extend(ar.b(id, 342304, now, Some(target)));
                        if ar.a(target).buff_versions.get(&342304).copied().unwrap_or(0) != ver {
                            cast.targets.push((target, ar.a(target).generation));
                        }
                    }
                }
                stm(ar, id).pending_pulls.insert(serial, cast);
                ar.qc(id, now + 1000, "zhao_pull", json!(serial));
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "zhao_pull" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = stm(ar, id).pending_pulls.remove(&serial) else {
                    return vec![];
                };
                let center = point_at(cast.start, cast.dest, 0.5);
                let mut packets = Vec::new();
                let mut pulled = false;
                for (ident, generation) in cast.targets {
                    if !ar.actors.contains_key(&ident)
                        || !ar.a(ident).alive()
                        || ar.a(ident).generation != generation
                        || !ar.is_area_targetable(ident)
                        || ar.cc_immune(ident, now, false)
                    {
                        continue;
                    }
                    let ver = ar.a(ident).buff_versions.get(&342304).copied().unwrap_or(0);
                    packets.extend(ar.b(id, 342304, now, Some(ident)));
                    if ar.a(ident).buff_versions.get(&342304).copied().unwrap_or(0) == ver
                        || !ar.a(ident).alive()
                        || !ar.is_area_targetable(ident)
                        || ar.cc_immune(ident, now, false)
                    {
                        continue;
                    }
                    let tk = ar.a(ident).kit;
                    packets.extend(tk.interrupt(ar, ident, now, false));
                    let pos = ar.stop_position(ident, now, None);
                    let moved = ar.move_destination(ident, pos, center);
                    {
                        let a = ar.am(ident);
                        a.position = moved;
                        a.motion = None;
                    }
                    packets.push(stop_move(ar.scene_id, ident, moved));
                    pulled = true;
                }
                if pulled && ar.zhaoyun_live_rules && ar.a(id).generation == cast.generation {
                    packets.extend(self.blink_to_pull(ar, id, center, now));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn handle(
        &self,
        ar: &mut Arena,
        id: u32,
        message: u16,
        payload: &[u8],
        _now: i64,
    ) -> Option<Packets> {
        if message == 510 {
            if let Some(c) = st(ar, id).channel.as_ref() {
                if c.aim_pending && payload.len() >= 12 {
                    let sid = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                    let x = i16::from_le_bytes([payload[8], payload[9]]) as f64;
                    let y = i16::from_le_bytes([payload[10], payload[11]]) as f64;
                    if sid == ar.scene_id {
                        let ch = stm(ar, id).channel.as_mut().unwrap();
                        ch.dest = (x, y);
                        ch.aim_pending = false;
                    }
                }
            }
            return Some(vec![]);
        }
        if message == 514 {
            if st(ar, id).channel.is_some() && payload.len() == 8 {
                let sid = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                let x = i16::from_le_bytes([payload[4], payload[5]]) as f64;
                let y = i16::from_le_bytes([payload[6], payload[7]]) as f64;
                if sid == ar.scene_id {
                    stm(ar, id).channel.as_mut().unwrap().dest = (x, y);
                }
            }
            return Some(vec![]);
        }
        None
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
        if start == dest
            || !ar.geometry.inside(dest)
            || (slot == 1 && st(ar, id).e_count <= 0)
            || (slot == 10 && st(ar, id).r_count <= 0)
        {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 1500,
            2 => 25000,
            10 => 1500,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 1 || slot == 10 {
            let add = ar.skill_cooldown(id, 8000, None);
            let s = stm(ar, id);
            if slot == 1 {
                s.e_count -= 1;
                if s.e_next_charge == 0 {
                    s.e_next_charge = now + add;
                }
            } else {
                s.r_count -= 1;
                if s.r_next_charge == 0 {
                    s.r_next_charge = now + add;
                }
            }
        }
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 0 {
            packets.extend(ar.shoot(
                id,
                342100,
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
        if slot == 1 {
            let intended = aimed(start, dest, 360.0, true);
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if !stopped.is_empty() { body } else { start };
            let duration = ar.set_motion(id, body, intended, 600, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let serial = next_serial(ar, id);
            stm(ar, id).dash = Some(DashCast {
                serial,
                start,
                previous: now,
                end: now + duration,
                power,
                hits: HashSet::new(),
            });
            ar.qc(id, now + duration.min(20), "zhao_dash", json!(serial));
            packets.extend(ar.b(id, 50353, now, None));
            packets.extend(ar.buff(id, 342211, now, None, Some(duration), None, false));
            let m_end = ar.a(id).motion.map_or(body, |m| m.1);
            let mv = vec![Scene {
                moves: vec![move_event(m_end, 600, 3, id)],
                ..Default::default()
            }
            .packet()];
            return Self::stop_packets(ar, id, packets, body, mv);
        }
        let (body, stopped) = prepare_displacement(ar, id, now, false, false);
        let body = if !stopped.is_empty() { body } else { start };
        {
            let a = ar.am(id);
            a.position = body;
            a.motion = None;
        }
        let serial = next_serial(ar, id);
        if slot == 10 {
            let is_human = ar.a(id).human();
            stm(ar, id).channel = Some(ChannelCast {
                serial,
                dest,
                power,
                aim_pending: is_human,
            });
            for index in 1..=5 {
                ar.qc(id, now + index * 200, "zhao_stab", json!([serial, index]));
            }
            packets.extend(ar.b(id, 50353, now, None));
            packets.extend(ar.buff(id, 342402, now, None, Some(1000), None, false));
            packets.extend(ar.buff(id, 342403, now, None, Some(1000), None, false));
            if is_human {
                packets.push(Packet::new(1590, vec![]).private(id));
            }
            packets.extend(ar.sync_speed(id, now));
            return Self::stop_packets(ar, id, packets, body, vec![]);
        }
        let fdest = aimed(start, dest, 480.0, true);
        stm(ar, id).ready = Some(ReadyCast {
            serial,
            start,
            dest: fdest,
            generation: ar.a(id).generation,
            targets: Vec::new(),
        });
        ar.qc(id, now + 100, "zhao_field", json!(serial));
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, 342301, start, fdest, 0, 1)],
                ..Default::default()
            }
            .packet(),
        );
        packets.extend(ar.sync_speed(id, now));
        Self::stop_packets(ar, id, packets, body, vec![])
    }
}
