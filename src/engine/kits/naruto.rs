//! Port of `server/naruto_actions.py`.
//! kit: 10000044 Naruto

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, piercing_step, prepare_displacement};
use super::super::num::{d, dl, ds, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 318100), (1, 318201), (2, 318301), (10, 318401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct ReadyCast {
    serial: u64,
    start: P,
    dest: P,
    power: Dec,
}

struct DashCast {
    serial: u64,
    dest: P,
    power: Dec,
    previous: i64,
    direction: P,
}

struct AssistMark {
    end: i64,
    generation: u32,
}

#[derive(Clone)]
struct VortexField {
    pos: P,
    power: Dec,
    generation: u32,
}

struct EHitMark {
    count: i64,
    end: i64,
}

#[derive(Default)]
struct State {
    serial: u64,
    shots: i32,
    ready: Option<ReadyCast>,
    dash: Option<DashCast>,
    hitting: Option<(u32, u32)>,
    assists: HashMap<(u32, u32), AssistMark>,
    fields: IndexMap<u32, VortexField>,
    e_hits: HashMap<(u32, u32, u32), EHitMark>,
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

pub struct Naruto;

impl Naruto {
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

    fn deal(
        ar: &mut Arena,
        id: u32,
        tid: u32,
        raw: Dec,
        now: i64,
        generation: Option<u32>,
        opt: Dmg,
    ) -> Packets {
        let gen = generation.unwrap_or(ar.a(id).generation);
        let current = ar.a(id).alive() && ar.a(id).generation == gen;
        let tgen = ar.a(tid).generation;
        stm(ar, id).hitting = if current { Some((tid, tgen)) } else { None };
        let (packets, lost) = ar.damage(
            id,
            raw,
            now,
            Dmg {
                target: Some(tid),
                ..opt
            },
        );
        stm(ar, id).hitting = None;
        if lost && current && ar.has(tid) && ar.a(tid).alive() && !ar.a(tid).info.npc() {
            stm(ar, id).assists.insert(
                (tid, tgen),
                AssistMark {
                    end: now + 5000,
                    generation: gen,
                },
            );
        }
        packets
    }

    fn basic_hit(&self, ar: &mut Arena, id: u32, f: &Flight, tid: u32, now: i64) -> Packets {
        let current = ar.a(id).alive() && ar.a(id).generation == f.source_generation;
        let enhanced = f.template == 318211;
        let mut raw = f.raw;
        if enhanced {
            let distance = dist(ar.a(id).position_at(now), ar.a(tid).position_at(now));
            raw *= dl(".75") + (ds(&format!("{distance}")) / d(480)).min(Dec::ONE);
        }
        if ar.has_buff(tid, 318313, now) && ar.a(tid).buff_sources.get(&318313) == Some(&id) {
            raw *= dl("1.5");
        }
        let mut packets = Self::deal(
            ar,
            id,
            tid,
            raw,
            now,
            Some(f.source_generation),
            Dmg {
                basic: true,
                lifesteal: if current { f.lifesteal } else { Dec::ZERO },
                ..Default::default()
            },
        );
        if current {
            let tk = ar.a(tid).kit;
            if let Some(drain) = tk.resource(ar, tid, -5, now) {
                packets.extend(drain);
            }
            packets.extend(Self::resource_impl(ar, id, 5));
            for (slot, base) in [(1_u8, 5000_i64), (2, 25000), (10, 8000)] {
                let cur = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
                ar.am(id).cooldowns.insert(slot, now.max(cur - base / 20));
                packets.push(self.cooldown(ar, id, slot, false));
            }
        }
        if enhanced && ar.has(tid) && ar.a(tid).alive() {
            let key = (f.source_generation, tid, ar.a(tid).generation);
            let count = st(ar, id)
                .e_hits
                .get(&key)
                .filter(|m| m.end > now)
                .map_or(0, |m| m.count);
            for t in [318212, 318213, 318214] {
                if ar.a(tid).buff_sources.get(&t) == Some(&id) {
                    packets.extend(ar.remove_buff(tid, t, now, false));
                }
            }
            if count == 3 {
                stm(ar, id).e_hits.remove(&key);
                let amt = ar.a(tid).max_hp * dl(".1");
                packets.extend(Self::deal(
                    ar,
                    id,
                    tid,
                    amt,
                    now,
                    Some(f.source_generation),
                    Dmg {
                        school: School::True,
                        ..Default::default()
                    },
                ));
                packets.extend(ar.b(id, 318216, now, Some(tid)));
            } else {
                stm(ar, id).e_hits.insert(
                    key,
                    EHitMark {
                        count: count + 1,
                        end: now + 1500,
                    },
                );
                packets.extend(ar.b(id, 318212 + count, now, Some(tid)));
            }
        }
        packets
    }

    fn vortex(ar: &mut Arena, id: u32, f: &Flight, pos: P, now: i64) -> Packets {
        let mut packets = Vec::new();
        for tid in ar.enemies(id, true) {
            if ar.has(tid) && dist(pos, ar.a(tid).position_at(now)) <= 144.0 {
                packets.extend(Self::deal(
                    ar,
                    id,
                    tid,
                    f.power * dl("3.5"),
                    now,
                    Some(f.source_generation),
                    Dmg::default(),
                ));
                packets.extend(ar.b(id, 318302, now, Some(tid)));
                packets.extend(ar.b(id, 318303, now, Some(tid)));
            }
        }
        let (ident, pkt) = ar.add_object(id, 318304, pos);
        packets.push(pkt);
        stm(ar, id).fields.insert(
            ident,
            VortexField {
                pos,
                power: f.power,
                generation: f.source_generation,
            },
        );
        ar.qc(
            id,
            now + 500,
            "naruto_vortex",
            json!({"id": ident, "index": 1}),
        );
        packets
    }
}

impl Kit for Naruto {
    fn name(&self) -> &'static str {
        "NarutoActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }

    fn bot_is_dashing(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).dash.is_some()
    }

    fn bot_has_active_field(&self, ar: &Arena, id: u32) -> bool {
        !st(ar, id).fields.is_empty()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 && st(ar, id).shots > 0 && ar.has_buff(id, 318201, ar.clock()) {
            318211
        } else {
            slot_id(slot)
        };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let mut body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            body.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, body)
        }
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_impl(ar, id, delta))
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let max_mp = ar.a(id).stat_i("iMp");
        ar.am(id).mp = max_mp;
        {
            let s = stm(ar, id);
            s.shots = 0;
            s.ready = None;
            s.dash = None;
            s.hitting = None;
            s.assists.clear();
            s.e_hits.clear();
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "naruto_energy", json!({"gen": gen}));
        let mut packets = vec![
            Scene {
                mp: vec![W::default().u32(id).i32(max_mp as i32).done()],
                ..Default::default()
            }
            .packet(),
            self.cooldown(ar, id, 0, true),
        ];
        for t in [318101, 318102, 318103] {
            packets.extend(ar.b(id, t, now, None));
        }
        packets
    }

    fn after_remove_buff(
        &self,
        ar: &mut Arena,
        id: u32,
        template: i64,
        _now: i64,
        _expired: bool,
        _existed: bool,
    ) -> Packets {
        if template == 318201 {
            stm(ar, id).shots = 0;
            return vec![self.cooldown(ar, id, 0, true)];
        }
        vec![]
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let key = (target, ar.a(target).generation);
        let mark = stm(ar, id).assists.remove(&key);
        let hit_match = st(ar, id).hitting == Some(key);
        let mark_match = mark.map_or(false, |m| m.end >= now && m.generation == ar.a(id).generation);
        if !ar.a(id).alive()
            || ar.a(target).camp == ar.a(id).camp
            || ar.a(target).info.npc()
            || !(hit_match || mark_match)
        {
            return vec![];
        }
        let mut packets = Self::resource_impl(ar, id, 50);
        for tpl in [318111, 318112, 318113, 318115, 318116, 318117] {
            packets.extend(ar.b(id, tpl, now, None));
        }
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() {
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
        if st(ar, id).ready.is_some() {
            stm(ar, id).ready = None;
            let cd = ar.skill_cooldown(id, 5000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
            packets.push(Packet::new(1583, W::default().u32(id).u32(318301).done()));
            packets.push(self.cooldown(ar, id, 2, false));
        }
        if st(ar, id).dash.is_some() {
            stm(ar, id).dash = None;
            packets.extend(ar.remove_buff(id, 318416, now, false));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        if st(ar, id).ready.is_some() {
            let eff = buff(template).map(|r| r.i("nEffectType")).unwrap_or(0);
            if eff == 30 || eff == 35 || eff == 66 {
                return self.interrupt(ar, id, now, false);
            }
        }
        vec![]
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.assists.retain(|_, v| v.end > now);
            s.e_hits.retain(|_, v| v.end > now);
        }
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 2, now) {
            return self.interrupt(ar, id, now, false);
        }
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 318301 {
            let pierce = f.template == 318211;
            return Some(piercing_step(
                ar,
                id,
                f,
                now,
                &|ar, id, fl, tid, now| self.basic_hit(ar, id, fl, tid, now),
                pierce,
                TANK_CONTACT_RADIUS,
            ));
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let mut best: Option<(f64, u32)> = None;
        for tid in ar.enemies(id, false) {
            if let Some(hit) = ar.actor_contact(start, end, tid, f.previous, now, TANK_CONTACT_RADIUS)
            {
                if best.map_or(true, |b| hit < b.0 || (hit == b.0 && tid < b.1)) {
                    best = Some((hit, tid));
                }
            }
        }
        if let Some((_, tid)) = best {
            if ar.projectile_blocked(id, tid, now) {
                return Some(vec![expired(f.id)]);
            }
        }
        if best.is_some() || now >= f.finish {
            let t = best.map_or(1.0, |b| b.0);
            let p = point_at(start, end, t);
            let pos = (pyround(p.0) as f64, pyround(p.1) as f64);
            let mut packets = vec![blown(f.id)];
            packets.extend(Self::vortex(ar, id, &f, pos, now));
            return Some(packets);
        }
        f.previous = now;
        let next = (now + 20).min(f.finish);
        ar.q(id, next, Kind::Flight(Box::new(f)));
        Some(vec![])
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "naruto_energy" {
            let gen = data["gen"].as_u64().unwrap_or(0) as u32;
            if gen != ar.a(id).generation || !ar.a(id).alive() {
                return vec![];
            }
            ar.qc(id, now + 3000, "naruto_energy", json!({"gen": gen}));
            return Self::resource_impl(ar, id, 10);
        }
        if kind == "naruto_space" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let ok = st(ar, id)
                .ready
                .as_ref()
                .map_or(false, |r| r.serial == serial && ar.a(id).alive());
            if !ok {
                return vec![];
            }
            let cast = stm(ar, id).ready.take().unwrap();
            let mut packets = ar.shoot(
                id,
                318301,
                cast.start,
                cast.dest,
                now,
                Dec::ZERO,
                Shot {
                    school: School::Physical,
                    power: Some(cast.power),
                    through_walls: true,
                    ..Default::default()
                },
            );
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        if kind == "naruto_vortex" {
            let ident = data["id"].as_u64().unwrap_or(0) as u32;
            let index = data["index"].as_i64().unwrap_or(1);
            let Some(cast) = st(ar, id).fields.get(&ident).cloned() else {
                return vec![];
            };
            let mut packets = Vec::new();
            for tid in ar.enemies(id, true) {
                if ar.has(tid) && dist(cast.pos, ar.a(tid).position_at(now)) <= 144.0 {
                    packets.extend(ar.b(id, 318311, now, Some(tid)));
                    packets.extend(ar.b(id, 318313, now, Some(tid)));
                    packets.extend(Self::deal(
                        ar,
                        id,
                        tid,
                        cast.power * dl(".5"),
                        now,
                        Some(cast.generation),
                        Dmg {
                            periodic: true,
                            ..Default::default()
                        },
                    ));
                }
            }
            if index < 8 {
                ar.qc(
                    id,
                    now + 500,
                    "naruto_vortex",
                    json!({"id": ident, "index": index + 1}),
                );
            } else {
                stm(ar, id).fields.shift_remove(&ident);
                packets.extend(ar.remove_object(ident, true));
            }
            return packets;
        }
        if kind == "naruto_dash" {
            let serial = data["dash"].as_u64().unwrap_or(0);
            let (dest, power, prev, direction) = match st(ar, id).dash.as_ref() {
                Some(d) if d.serial == serial && ar.a(id).alive() => {
                    (d.dest, d.power, d.previous, d.direction)
                }
                _ => return vec![],
            };
            let start = ar.a(id).position_at(prev);
            let end = ar.a(id).position_at(now);
            let mut best: Option<(f64, u32)> = None;
            for tid in ar.enemies(id, false) {
                if let Some(hit) = ar.actor_contact(start, end, tid, prev, now, TANK_CONTACT_RADIUS)
                {
                    if best.map_or(true, |b| hit < b.0 || (hit == b.0 && tid < b.1)) {
                        best = Some((hit, tid));
                    }
                }
            }
            if let Some((hit, _)) = best {
                let raw_imp = point_at(start, end, hit);
                let impact = (pyround(raw_imp.0) as f64, pyround(raw_imp.1) as f64);
                let pos = ar.stop_position(id, now, Some(impact));
                stm(ar, id).dash = None;
                {
                    let a = ar.am(id);
                    a.position = pos;
                    a.motion = None;
                }
                let mut packets = ar.remove_buff(id, 318416, now, false);
                packets.push(stop_move(ar.scene_id, id, pos));
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 318411, impact, dest, 0, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                for tid in ar.enemies(id, true) {
                    if !ar.has(tid) {
                        continue;
                    }
                    let tpos = ar.a(tid).position_at(now);
                    let distance = dist(impact, tpos);
                    if distance > 144.0 {
                        continue;
                    }
                    packets.extend(Self::deal(
                        ar,
                        id,
                        tid,
                        power * dl("1.96"),
                        now,
                        None,
                        Dmg::default(),
                    ));
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        return packets;
                    }
                    if ar.has(tid)
                        && ar.a(tid).alive()
                        && !ar.cc_immune(tid, now, false)
                        && distance > 72.0
                    {
                        let (body, stopped) = prepare_displacement(ar, tid, now, false, false);
                        let p_dest = ar.move_destination(
                            tid,
                            body,
                            point_at(impact, tpos, 72.0 / distance),
                        );
                        let tk = ar.a(tid).kit;
                        packets.extend(tk.interrupt(ar, tid, now, false));
                        packets.extend(stopped);
                        {
                            let a = ar.am(tid);
                            a.position = p_dest;
                            a.motion = None;
                            a.forced_until = now;
                        }
                        packets.push(
                            Scene {
                                moves: vec![move_event(p_dest, 0, 5, tid)],
                                ..Default::default()
                            }
                            .packet(),
                        );
                    }
                    packets.extend(ar.b(id, 318413, now, Some(tid)));
                }
                let retreat = (pos.0 - direction.0 * 240.0, pos.1 - direction.1 * 240.0);
                let duration = ar.set_motion(id, pos, retreat, 960, now, 4, false);
                ar.am(id).forced_until = now + duration;
                let final_retreat = ar.a(id).motion.map(|m| m.1).unwrap_or(retreat);
                packets.extend(Self::resource_impl(ar, id, 25));
                packets.extend(ar.b(id, 318414, now, None));
                packets.extend(ar.b(id, 318415, now, None));
                packets.push(
                    Scene {
                        moves: vec![move_event(final_retreat, 960, 4, id)],
                        ..Default::default()
                    }
                    .packet(),
                );
                return packets;
            }
            let end_t = match ar.a(id).motion {
                Some(m) if now < m.3 => m.3,
                _ => {
                    stm(ar, id).dash = None;
                    return ar.remove_buff(id, 318416, now, false);
                }
            };
            if let Some(d) = stm(ar, id).dash.as_mut() {
                d.previous = now;
            }
            ar.qc(
                id,
                (now + 20).min(end_t),
                "naruto_dash",
                json!({"dash": serial}),
            );
            return vec![];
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
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if (slot == 0 || slot == 2 || slot == 10) && start == dest {
            return vec![];
        }
        let cost = match slot {
            0 => 0,
            1 => 25,
            2 => 50,
            _ => 25,
        };
        if ar.a(id).mp < cost {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let mut packets = Self::resource_impl(ar, id, -cost);
        let mut handoff = Vec::new();
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 5000,
            2 => 25000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let enhanced = st(ar, id).shots > 0 && ar.has_buff(id, 318201, now);
            let nine = ar.has_buff(id, 318111, now);
            packets.extend(ar.shoot(
                id,
                if enhanced { 318211 } else { 318100 },
                start,
                dest,
                now,
                if nine { power * dl("1.5") } else { power },
                Shot {
                    school: School::Physical,
                    basic: true,
                    lifesteal: if nine { dl(".5") } else { Dec::ZERO },
                    through_walls: enhanced,
                    ..Default::default()
                },
            ));
            if enhanced {
                let left = {
                    let s = stm(ar, id);
                    s.shots -= 1;
                    s.shots
                };
                if left <= 0 {
                    packets.extend(ar.remove_buff(id, 318201, now, false));
                }
            }
        } else if slot == 1 {
            stm(ar, id).shots = 4;
            packets.extend(ar.b(id, 318201, now, None));
            packets.extend(ar.b(id, 318202, now, None));
            packets.push(self.cooldown(ar, id, 0, true));
        } else if slot == 2 {
            let (body, h) = prepare_displacement(ar, id, now, false, false);
            let body = if h.is_empty() { start } else { body };
            handoff = h;
            {
                let a = ar.am(id);
                a.position = body;
                a.motion = None;
            }
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                start,
                dest,
                power,
            });
            ar.qc(id, now + 500, "naruto_space", json!({"cast": serial}));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 318301, start, dest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
            );
        } else {
            let distance = dist(start, dest);
            let direction = ((dest.0 - start.0) / distance, (dest.1 - start.1) / distance);
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if stopped.is_empty() { start } else { body };
            let target_end = aimed(start, dest, 480.0, false);
            let duration = ar.set_motion(id, body, target_end, 960, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let final_dest = ar.a(id).motion.map(|m| m.1).unwrap_or(target_end);
            let serial = next_serial(ar, id);
            stm(ar, id).dash = Some(DashCast {
                serial,
                dest: final_dest,
                power,
                previous: now,
                direction,
            });
            ar.qc(
                id,
                now + 20_i64.min(duration),
                "naruto_dash",
                json!({"dash": serial}),
            );
            packets.extend(ar.b(id, 318402, now, None));
            packets.extend(ar.b(id, 318416, now, None));
            packets.extend(stopped);
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 318401, start, final_dest, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.push(
                Scene {
                    moves: vec![move_event(final_dest, 960, 3, id)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(ar.sync_speed(id, now));
        packets.extend(handoff);
        packets
    }
}
