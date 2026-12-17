//! Port of `server/timehunter_actions.py`.
//! kit: 10000050 TimeHunter

use super::super::arena::{Actor, Arena, Dmg, Motion, Shot};
use super::super::data::{buff, Row, RowExt};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, ds, Dec, HitResult, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 325100), (1, 325201), (2, 325601), (10, 325501)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct RewindState {
    serial: u64,
    id: u32,
    pos: P,
    hp: Dec,
    begin: i64,
}

#[derive(Clone)]
struct WormState {
    serial: u64,
    id: u32,
    warning: u32,
    npc: Option<u32>,
    pos: P,
    power: Dec,
    begin: i64,
    used: bool,
}

#[derive(Clone)]
struct PullTrack {
    motion: Option<Motion>,
    generation: u32,
}

struct ChannelCast {
    serial: u64,
    id: u32,
    skill: u32,
    dest: P,
    power: Dec,
    pulls: HashMap<u32, PullTrack>,
}

#[derive(Default)]
struct State {
    serial: u64,
    rewind: Option<RewindState>,
    worm: Option<WormState>,
    worms: HashMap<u64, WormState>,
    ready: Option<ChannelCast>,
    channel: Option<ChannelCast>,
    passive_ready_at: i64,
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

pub struct TimeHunter;

impl TimeHunter {
    fn silenced(ar: &Arena, id: u32, now: i64) -> bool {
        for (template, end) in ar.owner_buffs(id) {
            if end <= now || ar.a(id).buff_sources.get(&template) == Some(&id) {
                continue;
            }
            if let Some(row) = buff(template) {
                let eff = row.s("nEffectType");
                if eff == "35" || eff == "66" {
                    let val_b = row.i("fEffectValB");
                    if val_b == 0 || (val_b & 30) != 0 {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn end_rewind(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(cast) = stm(ar, id).rewind.take() else {
            return vec![];
        };
        let mut packets = ar.remove_object(cast.id, false);
        for t in [325201, 325202, 325211, 325212, 325213] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets
    }

    fn pulse(ar: &mut Arena, id: u32, power: Dec, index: i64, now: i64) -> Packets {
        let pos = ar.a(id).position_at(now);
        let camp = ar.a(id).camp;
        let mut packets = ar.b(id, 325605, now, None);
        packets.extend(ar.b(id, 325613, now, None));
        for tid in ar.ids() {
            if !ar.has(tid) {
                continue;
            }
            let distance = dist(pos, ar.a(tid).position_at(now));
            if !ar.a(tid).alive() || ar.a(tid).camp == camp || distance > 264.0 {
                continue;
            }
            if index != 0 {
                let raw = power * (dl("1.26") - dl(".63") * ds(&format!("{distance}")) / d(264));
                packets.extend(
                    ar.damage(
                        id,
                        raw,
                        now,
                        Dmg {
                            target: Some(tid),
                            school: School::Energy,
                            periodic: true,
                            ..Default::default()
                        },
                    )
                    .0,
                );
                if ar.pk.as_ref().map_or(false, |p| p.finished) {
                    return packets;
                }
            }
            if !ar.has(tid)
                || !ar.a(tid).alive()
                || ar.cc_immune(tid, now, false)
                || index == 10
            {
                continue;
            }
            for t in [325601, 325603, 325604, 325607] {
                packets.extend(ar.buff(id, t, now, Some(tid), Some(300), None, false));
            }
            if distance > 72.0 {
                let (start, stopped) = prepare_displacement(ar, tid, now, true, false);
                packets.extend(stopped);
                let remaining = dist(start, pos);
                let frac = (27.0_f64.min((remaining - 72.0).max(0.0))) / remaining.max(1.0);
                let dest = point_at(start, pos, frac);
                let duration = ar.set_motion(tid, start, dest, 90, now, 1, false);
                ar.am(tid).forced_until = now + duration;
                let m = ar.a(tid).motion;
                let tgen = ar.a(tid).generation;
                if let Some(ch) = stm(ar, id).channel.as_mut() {
                    ch.pulls.insert(
                        tid,
                        PullTrack {
                            motion: m,
                            generation: tgen,
                        },
                    );
                }
                if let Some(m) = m {
                    packets.push(
                        Scene {
                            moves: vec![move_event(m.1, 90, 1, tid)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                }
            }
        }
        packets
    }
}

impl Kit for TimeHunter {
    fn name(&self) -> &'static str {
        "TimeHunterActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_is_channel(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).channel.is_some()
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.channel.is_some()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let warp = slot == 10
            && s.worm.as_ref().map_or(false, |w| !w.used)
            && ar.has_buff(id, 325502, ar.clock());
        let skill = if warp { 325701 } else { slot_id(slot) };
        let end = if warp {
            (s.worm.as_ref().unwrap().begin + 300).max(0) as u64
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64
        };
        let mut body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            body.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, body)
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.b(id, 325401, now, None);
        packets.push(self.cooldown(ar, id, 10, true));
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
        s.ready.is_some() || s.channel.is_some()
    }

    fn reject_buff(&self, ar: &Arena, id: u32, row: &Row, source: u32, now: i64) -> bool {
        let Some(rw) = st(ar, id).rewind.as_ref() else {
            return false;
        };
        if now >= rw.begin + 2000 || ar.a(source).camp == ar.a(id).camp {
            return false;
        }
        let eff = row.s("nEffectType");
        if eff == "35" {
            return true;
        }
        if eff == "66" {
            let vb = row
                .get("fEffectValB")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(31);
            return (vb & 30) != 0;
        }
        false
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let cast = {
            let s = stm(ar, id);
            let c = s.channel.take().or_else(|| s.ready.take());
            s.ready = None;
            c
        };
        let mut packets = Vec::new();
        if let Some(cast) = cast {
            packets.push(Packet::new(1583, W::default().u32(id).u32(cast.skill).done()));
            if cast.skill == 325601 {
                packets.extend(ar.remove_object(cast.id, false));
                for t in [325611, 325612, 325613, 325605] {
                    packets.extend(ar.remove_buff(id, t, now, false));
                }
                packets.extend(ar.b(id, 325621, now, None));
                for tid in ar.ids() {
                    if !ar.has(tid) || ar.a(tid).buff_sources.get(&325607) != Some(&id) {
                        continue;
                    }
                    if let Some(pull) = cast.pulls.get(&tid) {
                        if ar.has_buff(tid, 325607, now)
                            && ar.a(tid).motion_kind == 1
                            && ar.a(tid).generation == pull.generation
                            && ar.a(tid).motion == pull.motion
                        {
                            let pos = ar.a(tid).position_at(now);
                            {
                                let a = ar.am(tid);
                                a.position = pos;
                                a.motion = None;
                                a.forced_until = now;
                            }
                            packets.push(
                                Scene {
                                    moves: vec![move_event(pos, 0, 5, tid)],
                                    ..Default::default()
                                }
                                .packet(),
                            );
                        }
                    }
                    for t in [325601, 325603, 325604, 325607] {
                        if ar.a(tid).buff_sources.get(&t) == Some(&id) {
                            packets.extend(ar.remove_buff(tid, t, now, false));
                        }
                    }
                }
            }
        }
        if !ar.a(id).alive() {
            packets.extend(Self::end_rewind(ar, id, now));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).rewind.as_ref().map_or(false, |r| now >= r.begin + 2000)
            && Self::silenced(ar, id, now)
        {
            packets.extend(Self::end_rewind(ar, id, now));
        }
        if (st(ar, id).ready.is_some() || st(ar, id).channel.is_some())
            && Self::silenced(ar, id, now)
        {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        packets
    }

    fn on_basic_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        _hit: &HitResult,
        now: i64,
    ) -> Packets {
        if !ar.a(id).alive() || now < st(ar, id).passive_ready_at {
            return vec![];
        }
        stm(ar, id).passive_ready_at = now + 1000;
        let mut packets = ar.b(id, 325412, now, None);
        let pos = ar.a(id).position_at(now);
        let power = ar.combat_stat(id, "iEgAtk", now);
        let camp = ar.a(id).camp;
        for tid in ar.ids() {
            if ar.has(tid)
                && ar.a(tid).alive()
                && ar.a(tid).camp != camp
                && dist(pos, ar.a(tid).position_at(now)) <= 192.0
            {
                packets.extend(
                    ar.damage(
                        id,
                        power * dl("1.5"),
                        now,
                        Dmg {
                            target: Some(tid),
                            school: School::Energy,
                            ..Default::default()
                        },
                    )
                    .0,
                );
                packets.extend(ar.b(id, 325413, now, Some(tid)));
            }
        }
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        let serial = data["cast"].as_u64().unwrap_or(0);
        if kind == "time_rewind_phase" || kind == "time_rewind" {
            let matches = st(ar, id)
                .rewind
                .as_ref()
                .map_or(false, |r| r.serial == serial && ar.a(id).alive());
            if !matches {
                return vec![];
            }
            if Self::silenced(ar, id, now) {
                return Self::end_rewind(ar, id, now);
            }
            if kind == "time_rewind_phase" {
                return ar.b(id, 325213, now, None);
            }
            let (rpos, rhp) = {
                let r = st(ar, id).rewind.as_ref().unwrap();
                (r.pos, r.hp)
            };
            let cur = ar.a(id).position_at(now);
            let dest = ar.blink_destination(id, cur, rpos);
            {
                let a = ar.am(id);
                a.position = dest;
                a.motion = None;
                a.forced_until = now;
            }
            let target_hp = ar.a(id).max_hp.min(rhp);
            let mut packets = ar.commit_hp_base(id, target_hp, now, false);
            packets.push(
                Scene {
                    moves: vec![move_event(dest, 0, 5, id)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(Self::end_rewind(ar, id, now));
            return packets;
        }
        if kind == "time_worm_form" {
            let Some((wpos, warning)) = st(ar, id)
                .worms
                .get(&serial)
                .map(|w| (w.pos, w.warning))
            else {
                return vec![];
            };
            let ident = ar.new_id(5);
            let b1 = ar.new_id(6);
            let b2 = ar.new_id(6);
            let camp = ar.a(id).camp;
            let body = W::default()
                .u32(ident)
                .u32(325511)
                .i16(pyround(wpos.0) as i16)
                .i16(pyround(wpos.1) as i16)
                .i32(1)
                .u8(camp)
                .i32(1)
                .u32(id)
                .i32(0)
                .u16(2)
                .u32(325511)
                .u32(b1)
                .u8(1)
                .u32(id)
                .u32(325512)
                .u32(b2)
                .u8(1)
                .u32(id)
                .done();
            let hex: String = body.iter().map(|b| format!("{b:02x}")).collect();
            ar.objects.insert(ident, hex);
            if let Some(w) = stm(ar, id).worms.get_mut(&serial) {
                w.npc = Some(ident);
            }
            if let Some(w) = stm(ar, id).worm.as_mut().filter(|w| w.serial == serial) {
                w.npc = Some(ident);
            }
            let mut packets = ar.remove_object(warning, false);
            packets.push(Packet::new(
                1556,
                W::default().u32(ar.scene_id).bytes(&body).done(),
            ));
            return packets;
        }
        if kind == "time_worm_slot" {
            if st(ar, id).worm.as_ref().map_or(true, |w| w.serial != serial) {
                return vec![];
            }
            if let Some(w) = stm(ar, id).worm.as_mut() {
                w.used = true;
            }
            if let Some(w) = stm(ar, id).worms.get_mut(&serial) {
                w.used = true;
            }
            let mut packets = ar.remove_buff(id, 325502, now, false);
            packets.push(self.cooldown(ar, id, 10, true));
            packets.push(self.cooldown(ar, id, 10, false));
            return packets;
        }
        if kind == "time_worm_end" {
            let Some(cast) = stm(ar, id).worms.remove(&serial) else {
                return vec![];
            };
            let mut packets = ar.remove_object(cast.id, false);
            if let Some(npc) = cast.npc {
                packets.extend(ar.remove_object(npc, true));
            }
            if st(ar, id).worm.as_ref().map_or(false, |w| w.serial == serial) {
                stm(ar, id).worm = None;
            }
            let camp = ar.a(id).camp;
            for tid in ar.ids() {
                if ar.has(tid)
                    && ar.a(tid).alive()
                    && ar.a(tid).camp != camp
                    && dist(cast.pos, ar.a(tid).position_at(now)) <= 192.0
                {
                    packets.extend(
                        ar.damage(
                            id,
                            cast.power * dl("3.24"),
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Energy,
                                ..Default::default()
                            },
                        )
                        .0,
                    );
                    packets.extend(ar.b(id, 325522, now, Some(tid)));
                }
            }
            return packets;
        }
        if kind == "time_warp" {
            let is_cur = st(ar, id).ready.as_ref().map_or(false, |r| r.serial == serial);
            if !is_cur {
                return vec![];
            }
            if !ar.a(id).alive() || Self::silenced(ar, id, now) {
                return self.interrupt(ar, id, now, false);
            }
            let cast = stm(ar, id).ready.take().unwrap();
            let start = ar.a(id).position_at(now);
            let dest = ar.blink_destination(id, start, cast.dest);
            {
                let a = ar.am(id);
                a.position = dest;
                a.motion = None;
                a.forced_until = now;
            }
            let mut packets = vec![Scene {
                skills: vec![ar.skill_ev(id, 325701, start, dest, 0, 0)],
                moves: vec![move_event(dest, 0, 5, id)],
                ..Default::default()
            }
            .packet()];
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        if kind == "time_channel" {
            let index = data["index"].as_i64().unwrap_or(0);
            let cur_serial = st(ar, id)
                .ready
                .as_ref()
                .or(st(ar, id).channel.as_ref())
                .map(|c| c.serial);
            if cur_serial != Some(serial) || !ar.a(id).alive() {
                return vec![];
            }
            if Self::silenced(ar, id, now) || ar.buff_types(id, now).contains(&30) {
                return self.interrupt(ar, id, now, false);
            }
            if let Some(r) = stm(ar, id).ready.take() {
                stm(ar, id).channel = Some(r);
            }
            let power = st(ar, id).channel.as_ref().map(|c| c.power).unwrap_or(Dec::ZERO);
            let mut packets = if index == 0 {
                let p = ar.a(id).position_at(now);
                vec![Scene {
                    skills: vec![ar.skill_ev(id, 325601, p, p, id, 0)],
                    ..Default::default()
                }
                .packet()]
            } else {
                vec![]
            };
            packets.extend(Self::pulse(ar, id, power, index, now));
            if index == 10 {
                packets.extend(self.interrupt(ar, id, now, false));
                return packets;
            }
            ar.qc(
                id,
                now + 300,
                "time_channel",
                json!({"cast": serial, "index": index + 1}),
            );
            return packets;
        }
        vec![]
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
        let sid = slot_id(slot);
        if sid == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) {
            return vec![];
        }
        let warp = slot == 10
            && st(ar, id).worm.as_ref().map_or(false, |w| !w.used)
            && ar.has_buff(id, 325502, now);
        if !warp && ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if slot == 0 && (!ar.geometry.inside(dest) || dest == start) {
            return vec![];
        }
        if slot == 10 {
            if warp {
                let wpos = st(ar, id).worm.as_ref().unwrap().pos;
                if dist(start, wpos) > 600.0 {
                    return vec![];
                }
            } else if !ar.geometry.inside(dest) || dist(start, dest) > 480.0 {
                return vec![];
            }
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        if warp {
            let wpos = st(ar, id).worm.as_ref().unwrap().pos;
            let wserial = st(ar, id).worm.as_ref().unwrap().serial;
            let serial = next_serial(ar, id);
            {
                let s = stm(ar, id);
                if let Some(w) = s.worm.as_mut() {
                    w.used = true;
                }
                if let Some(w) = s.worms.get_mut(&wserial) {
                    w.used = true;
                }
                s.ready = Some(ChannelCast {
                    serial,
                    id: 0,
                    skill: 325701,
                    dest: wpos,
                    power,
                    pulls: HashMap::new(),
                });
            }
            ar.qc(id, now + 50, "time_warp", json!({"cast": serial}));
            let mut packets = ar.remove_buff(id, 325502, now, false);
            packets.push(self.cooldown(ar, id, 10, true));
            packets.push(self.cooldown(ar, id, 10, false));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 325701, start, wpos, 0, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 30000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut pkts = ar.shoot(
                id,
                325100,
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
            pkts.push(self.cooldown(ar, id, 0, false));
            return pkts;
        }
        let mut packets = vec![Scene {
            skills: vec![ar.skill_ev(id, sid, start, dest, 0, u8::from(slot == 2))],
            ..Default::default()
        }
        .packet()];
        if slot == 1 {
            let (ident, pkt) = ar.add_object(id, 325221, start);
            let serial = next_serial(ar, id);
            let cur_hp = ar.a(id).hp;
            stm(ar, id).rewind = Some(RewindState {
                serial,
                id: ident,
                pos: start,
                hp: cur_hp,
                begin: now,
            });
            ar.qc(id, now + 2000, "time_rewind_phase", json!({"cast": serial}));
            ar.qc(id, now + 3500, "time_rewind", json!({"cast": serial}));
            for t in [325201, 325202, 325211, 325212] {
                packets.extend(ar.b(id, t, now, None));
            }
            packets.push(pkt);
        } else if slot == 10 {
            let (warning, pkt) = ar.add_object(id, 325501, dest);
            let (ident, timer) = ar.add_object(id, 325504, dest);
            let serial = next_serial(ar, id);
            let w = WormState {
                serial,
                id: ident,
                warning,
                npc: None,
                pos: dest,
                power,
                begin: now,
                used: false,
            };
            {
                let s = stm(ar, id);
                s.worm = Some(w.clone());
                s.worms.insert(serial, w);
            }
            ar.qc(id, now + 300, "time_worm_form", json!({"cast": serial}));
            ar.qc(id, now + 3500, "time_worm_slot", json!({"cast": serial}));
            ar.qc(id, now + 3800, "time_worm_end", json!({"cast": serial}));
            packets.push(pkt);
            packets.push(timer);
            packets.extend(ar.b(id, 325502, now, None));
            packets.extend(ar.b(id, 325503, now, None));
            packets.push(self.cooldown(ar, id, 10, true));
        } else {
            let (ident, pkt) = ar.add_object(id, 325614, start);
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ChannelCast {
                serial,
                id: ident,
                skill: 325601,
                dest: start,
                power,
                pulls: HashMap::new(),
            });
            ar.qc(
                id,
                now + 200,
                "time_channel",
                json!({"cast": serial, "index": 0}),
            );
            {
                let a = ar.am(id);
                a.position = start;
                a.motion = None;
            }
            for t in [325611, 325612, 325613] {
                packets.extend(ar.buff(id, t, now, None, Some(3200), None, false));
            }
            packets.push(pkt);
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}
