//! Port of `server/pumpkin_actions.py` (`PumpkinActions` + summoned `PumpkinGhost`).
//! kit: 10000052 Pumpkin

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Motion, Shot};
use super::super::bot::{observable, team_visible};
use super::super::data::{buff, RowExt};
use super::super::geometry::{circle_contact, dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{accept_water_reclip, aimed, prepare_displacement};
use super::super::num::{ceil_i, d, dl, ds, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, removed, Packet, Packets, Scene, W};
use super::hulu::{spawn_summon, summon_info, summon_snapshot, summon_stats, turret};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 327100), (1, 327201), (2, 327301), (10, 327401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    dest: P,
    power: Dec,
    stats: HashMap<String, String>,
}

struct VolleyCast {
    serial: u64,
    power: Dec,
}

#[derive(Clone)]
struct SpawnJob {
    pos: P,
    stats: HashMap<String, String>,
    generation: u32,
}

#[derive(Clone)]
struct PortalCast {
    id: u32,
    pos: P,
    stats: HashMap<String, String>,
    generation: u32,
}

#[derive(Clone)]
struct TrapCast {
    id: u32,
    pos: P,
    power: Dec,
    end: i64,
    target: u32,
    target_generation: u32,
    previous: i64,
    motion: Option<Motion>,
    water_motion_origin: Option<Motion>,
    wall: bool,
}

struct State {
    serial: u64,
    e_count: i8,
    e_next_charge: i64,
    ready: Option<ReadyCast>,
    volley: Option<VolleyCast>,
    spawns: HashMap<u64, SpawnJob>,
    portals: HashMap<u64, PortalCast>,
    traps: HashMap<u64, TrapCast>,
    ready_stats: HashMap<u64, HashMap<String, String>>,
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

pub struct Pumpkin;

impl Pumpkin {
    fn ghost_stats(ar: &Arena, id: u32, now: i64) -> HashMap<String, String> {
        let hp = (ar.a(id).max_hp * dl(".5")).to_string();
        summon_stats(
            ar,
            id,
            now,
            &[
                ("iHp", hp),
                ("iSpeed", "150".into()),
                ("iFireInterv", "1500".into()),
                ("nFireRange", "96".into()),
            ],
        )
    }

    fn spawn_ghost(
        ar: &mut Arena,
        id: u32,
        pos: P,
        stats: HashMap<String, String>,
        generation: u32,
        now: i64,
    ) -> Packets {
        let cur = ar.a(id).position_at(now);
        let bpos = ar.blink_destination(id, cur, pos);
        let info = summon_info(
            ar,
            id,
            20001,
            10000052,
            "Hồn Bí Ngô",
            &[
                ("source_generation", json!(generation)),
                ("taunt_mobile", json!(true)),
            ],
        );
        let camp = ar.a(id).camp;
        let gid = ar.new_id(5);
        spawn_summon(ar, gid, info, camp, bpos, &PUMPKIN_GHOST, stats, false);
        let shield = ceil_i(ar.shield_amount(gid, now));
        let mut packets = vec![summon_snapshot(ar, gid, 20001, shield, now)];
        packets.extend(PUMPKIN_GHOST.on_spawn(ar, gid, now));
        packets
    }

    fn explosion(ar: &mut Arena, id: u32, f: &Flight, pos: P, now: i64) -> Packets {
        let distance = dist(f.start, pos).min(960.0);
        let raw = f.power * (dl("1.11") + dl("6.66") * ds(&format!("{distance}")) / d(960));
        let mut packets = Vec::new();
        for tid in ar.enemies(id, true) {
            if ar.has(tid) && dist(pos, ar.a(tid).position_at(now)) <= 192.0 {
                packets.extend(
                    ar.damage(
                        id,
                        raw,
                        now,
                        Dmg {
                            target: Some(tid),
                            school: School::Energy,
                            ..Default::default()
                        },
                    )
                    .0,
                );
                packets.extend(ar.b(id, 327302, now, Some(tid)));
            }
        }
        let (ident, pkt) = ar.add_object(id, 327303, pos);
        packets.push(pkt);
        let rserial = f.context["ready"].as_u64().unwrap_or(0);
        let stats = stm(ar, id)
            .ready_stats
            .remove(&rserial)
            .unwrap_or_else(|| Self::ghost_stats(ar, id, now));
        let pserial = next_serial(ar, id);
        stm(ar, id).portals.insert(
            pserial,
            PortalCast {
                id: ident,
                pos,
                stats,
                generation: f.source_generation,
            },
        );
        ar.qc(
            id,
            now + 1000,
            "pumpkin_portal",
            json!({"cast": pserial, "index": 1}),
        );
        packets
    }
}

impl Kit for Pumpkin {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn name(&self) -> &'static str {
        "PumpkinActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State {
            serial: 0,
            e_count: 2,
            e_next_charge: 0,
            ready: None,
            volley: None,
            spawns: HashMap::new(),
            portals: HashMap::new(),
            traps: HashMap::new(),
            ready_stats: HashMap::new(),
        })
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }

    fn bot_e_next_charge(&self, ar: &Arena, id: u32) -> Option<i64> {
        Some(st(ar, id).e_next_charge)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let count = if slot == 1 { s.e_count } else { -1 };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let next = if slot == 1 {
            s.e_next_charge.max(0) as u64
        } else {
            0
        };
        let mut body = props(slot_id(slot), slot, count, end, next);
        body.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, body)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.ready = None;
            s.volley = None;
        }
        ar.b(id, 327102, now, None)
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).ready.is_some() {
            stm(ar, id).ready = None;
            packets.push(Packet::new(1583, W::default().u32(id).u32(327301).done()));
        }
        if !ar.a(id).alive() && st(ar, id).volley.is_some() {
            stm(ar, id).volley = None;
            let cd = ar.skill_cooldown(id, 10000, Some(10));
            ar.am(id).cooldowns.insert(10, now + cd);
            packets.push(self.cooldown(ar, id, 10, false));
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
        let mut packets = Vec::new();
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let cd = ar.skill_cooldown(id, 8000, None);
            {
                let s = stm(ar, id);
                s.e_count = (s.e_count + 1).min(2);
                s.e_next_charge = if s.e_count < 2 {
                    s.e_next_charge + cd
                } else {
                    0
                };
            }
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        if !ar.a(id).alive()
            || ar.a(target).camp == ar.a(id).camp
            || ar.a(target).info.npc()
        {
            return vec![];
        }
        let camp = ar.a(id).camp;
        let min_owner = ar
            .actors
            .values()
            .filter(|a| {
                a.alive() && a.camp == camp && a.info.tank_id == 10000052 && !a.info.npc()
            })
            .map(|a| a.id)
            .min();
        if min_owner == Some(id) {
            let pos = ar.a(target).position_at(now);
            let stats = Self::ghost_stats(ar, id, now);
            let gen = ar.a(id).generation;
            let serial = next_serial(ar, id);
            stm(ar, id).spawns.insert(
                serial,
                SpawnJob {
                    pos,
                    stats,
                    generation: gen,
                },
            );
            ar.qc(id, now, "pumpkin_spawn", json!({"job": serial}));
        }
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 327100 {
            return None;
        }
        if f.template == 327201 {
            if now < f.finish {
                f.previous = now;
                let next = (now + 20).min(f.finish);
                ar.q(id, next, Kind::Flight(Box::new(f)));
                return Some(vec![]);
            }
            let (obj, pkt) = ar.add_object(id, 327201, f.end);
            let tserial = next_serial(ar, id);
            stm(ar, id).traps.insert(
                tserial,
                TrapCast {
                    id: obj,
                    pos: f.end,
                    power: f.power,
                    end: now + 45000,
                    target: 0,
                    target_generation: 0,
                    previous: now,
                    motion: None,
                    water_motion_origin: None,
                    wall: false,
                },
            );
            ar.qc(id, now, "pumpkin_trap", json!({"cast": tserial}));
            return Some(vec![blown(f.id), pkt]);
        }
        if f.template == 327411 {
            let tid = f.target.unwrap_or(0);
            if !ar.has(tid)
                || !ar.a(tid).alive()
                || Some(ar.a(tid).generation) != f.target_generation
            {
                return Some(vec![expired(f.id)]);
            }
            let start = f.pos;
            let dest = ar.a(tid).position_at(now);
            let step = (f.speed as f64 * (now - f.previous) as f64 / 1000.0
                / dist(start, dest).max(1.0))
            .min(1.0);
            let end = point_at(start, dest, step);
            let mut packets = Vec::new();
            if dest != f.end {
                packets.push(Packet::new(
                    1562,
                    W::default()
                        .u32(f.id)
                        .i16(pyround(start.0) as i16)
                        .i16(pyround(start.1) as i16)
                        .i16(pyround(dest.0) as i16)
                        .i16(pyround(dest.1) as i16)
                        .done(),
                ));
                f.end = dest;
            }
            let tprev = ar.a(tid).position_at(f.previous);
            if circle_contact(start, end, tprev, dest, TANK_CONTACT_RADIUS).is_some() {
                if ar.projectile_blocked(id, tid, now) {
                    packets.push(expired(f.id));
                    return Some(packets);
                }
                packets.extend(
                    ar.damage(
                        id,
                        f.raw,
                        now,
                        Dmg {
                            target: Some(tid),
                            school: School::Energy,
                            ..Default::default()
                        },
                    )
                    .0,
                );
                if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                    let heal = (ar.a(id).max_hp - ar.a(id).hp) * dl(".05");
                    packets.extend(ar.restore_hp(id, heal, now));
                }
                packets.push(blown(f.id));
                return Some(packets);
            }
            if now >= f.finish {
                packets.push(expired(f.id));
                return Some(packets);
            }
            f.pos = end;
            f.previous = now;
            let next = (now + 20).min(f.finish);
            ar.q(id, next, Kind::Flight(Box::new(f)));
            return Some(packets);
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let mut best: Option<(f64, u32)> = None;
        for tid in ar.enemies(id, false) {
            if let Some(h) = ar.actor_contact(start, end, tid, f.previous, now, TANK_CONTACT_RADIUS)
            {
                if best.map_or(true, |b| h < b.0 || (h == b.0 && tid < b.1)) {
                    best = Some((h, tid));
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
            packets.extend(Self::explosion(ar, id, &f, pos, now));
            return Some(packets);
        }
        f.previous = now;
        let next = (now + 20).min(f.finish);
        ar.q(id, next, Kind::Flight(Box::new(f)));
        Some(vec![])
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "pumpkin_spawn" {
            let serial = data["job"].as_u64().unwrap_or(0);
            let Some(job) = stm(ar, id).spawns.remove(&serial) else {
                return vec![];
            };
            return Self::spawn_ghost(ar, id, job.pos, job.stats, job.generation, now);
        }
        if kind == "pumpkin_portal" {
            let pserial = data["cast"].as_u64().unwrap_or(0);
            let index = data["index"].as_i64().unwrap_or(1);
            let Some(cast) = st(ar, id).portals.get(&pserial).cloned() else {
                return vec![];
            };
            let mut packets =
                Self::spawn_ghost(ar, id, cast.pos, cast.stats.clone(), cast.generation, now);
            if index < 6 {
                ar.qc(
                    id,
                    now + 1000,
                    "pumpkin_portal",
                    json!({"cast": pserial, "index": index + 1}),
                );
            } else {
                stm(ar, id).portals.remove(&pserial);
                packets.extend(ar.remove_object(cast.id, false));
            }
            return packets;
        }
        if kind == "pumpkin_trap" {
            let tserial = data["cast"].as_u64().unwrap_or(0);
            let Some(cast) = st(ar, id).traps.get(&tserial).cloned() else {
                return vec![];
            };
            if now >= cast.end {
                stm(ar, id).traps.remove(&tserial);
                return ar.remove_object(cast.id, false);
            }
            let mut best: Option<(f64, u32)> = None;
            for aid in ar.ids() {
                if ar.a(aid).alive() && !ar.is_untargetable(aid) {
                    let dd = dist(cast.pos, ar.a(aid).position_at(now));
                    if dd <= 96.0
                        && best.map_or(true, |b| dd < b.0 || (dd == b.0 && aid < b.1))
                    {
                        best = Some((dd, aid));
                    }
                }
            }
            let Some((_, tid)) = best else {
                ar.qc(
                    id,
                    (now + 50).min(cast.end),
                    "pumpkin_trap",
                    json!({"cast": tserial}),
                );
                return vec![];
            };
            let mut packets = ar.remove_object(cast.id, true);
            if ar.a(tid).camp == ar.a(id).camp {
                stm(ar, id).traps.remove(&tserial);
                packets.extend(ar.restore_hp(tid, cast.power * dl("1.27"), now));
                packets.extend(ar.b(id, 327222, now, Some(tid)));
                return packets;
            }
            packets.extend(
                ar.damage(
                    id,
                    cast.power * dl("2.15"),
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        ..Default::default()
                    },
                )
                .0,
            );
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                stm(ar, id).traps.remove(&tserial);
                return packets;
            }
            if !ar.has(tid) || !ar.a(tid).alive() || ar.cc_immune(tid, now, false) {
                stm(ar, id).traps.remove(&tserial);
                return packets;
            }
            let mut pos = ar.a(tid).position_at(now);
            let direction = if pos != cast.pos {
                pos
            } else {
                (pos.0 + 1.0, pos.1)
            };
            let mut dest = aimed(cast.pos, direction, dist(cast.pos, pos) + 240.0, true);
            let (body, stopped) = prepare_displacement(ar, tid, now, false, false);
            if !stopped.is_empty() {
                pos = body;
            }
            packets.extend(stopped);
            dest = ar.move_destination(tid, pos, dest);
            if let Some(wall) = ar.geometry.wall_contact(pos, dest, 36.0, &[], false) {
                let p = point_at(pos, dest, (wall - 0.001).max(0.0));
                dest = (pyround(p.0) as f64, pyround(p.1) as f64);
            }
            ar.set_motion(tid, pos, dest, 480, now, 1, false);
            let m = ar.a(tid).motion;
            if let Some(m) = m {
                ar.am(tid).forced_until = m.3;
            }
            let tgen = ar.a(tid).generation;
            let wall_flag = dist(pos, dest) < 239.5;
            if let Some(c) = stm(ar, id).traps.get_mut(&tserial) {
                c.target = tid;
                c.target_generation = tgen;
                c.previous = now;
                c.motion = m;
                c.wall = wall_flag;
            }
            ar.qc(id, now + 20, "pumpkin_push", json!({"cast": tserial}));
            packets.extend(ar.b(id, 327214, now, Some(tid)));
            if let Some(m) = m {
                packets.push(
                    Scene {
                        moves: vec![move_event(m.1, 480, 1, tid)],
                        ..Default::default()
                    }
                    .packet(),
                );
            }
            return packets;
        }
        if kind == "pumpkin_push" {
            let tserial = data["cast"].as_u64().unwrap_or(0);
            let Some(mut cast) = st(ar, id).traps.get(&tserial).cloned() else {
                return vec![];
            };
            let tid = cast.target;
            if !ar.has(tid)
                || !ar.a(tid).alive()
                || ar.a(tid).generation != cast.target_generation
            {
                stm(ar, id).traps.remove(&tserial);
                return vec![];
            }
            if ar.a(tid).motion != cast.motion {
                if !accept_water_reclip(ar, tid, cast.motion, &mut cast.water_motion_origin) {
                    stm(ar, id).traps.remove(&tserial);
                    return vec![];
                }
                let tm = ar.a(tid).motion;
                cast.motion = tm;
                if let Some(m) = tm {
                    cast.previous = cast.previous.max(m.2);
                }
                cast.wall = true;
                stm(ar, id).traps.insert(tserial, cast.clone());
            }
            let start = ar.a(tid).position_at(cast.previous);
            let end = ar.a(tid).position_at(now);
            let mut best: Option<(f64, u32)> = None;
            for aid in ar.ids() {
                if aid != tid && ar.a(aid).alive() && !ar.is_untargetable(aid) {
                    if let Some(h) = ar.actor_contact(
                        start,
                        end,
                        aid,
                        cast.previous,
                        now,
                        TANK_CONTACT_RADIUS,
                    ) {
                        if best.map_or(true, |b| h < b.0 || (h == b.0 && aid < b.1)) {
                            best = Some((h, aid));
                        }
                    }
                }
            }
            if let Some((h, other)) = best {
                stm(ar, id).traps.remove(&tserial);
                let stop_pos = ar.move_destination(tid, start, point_at(start, end, h));
                {
                    let a = ar.am(tid);
                    a.position = stop_pos;
                    a.motion = None;
                    a.forced_until = now;
                }
                let mut packets = vec![Scene {
                    moves: vec![move_event(stop_pos, 0, 5, tid)],
                    ..Default::default()
                }
                .packet()];
                packets.extend(ar.b(id, 327231, now, Some(tid)));
                packets.extend(ar.b(id, 327232, now, Some(other)));
                return packets;
            }
            let m = ar.a(tid).motion;
            if m.is_none() || now >= m.unwrap().3 {
                stm(ar, id).traps.remove(&tserial);
                if cast.wall || (m.is_some() && m != cast.motion) {
                    return ar.b(id, 327231, now, Some(tid));
                }
                return vec![];
            }
            if let Some(c) = stm(ar, id).traps.get_mut(&tserial) {
                c.previous = now;
            }
            ar.qc(
                id,
                (now + 20).min(m.unwrap().3),
                "pumpkin_push",
                json!({"cast": tserial}),
            );
            return vec![];
        }
        if kind == "pumpkin_volley" {
            let vserial = data["cast"].as_u64().unwrap_or(0);
            let index = data["index"].as_i64().unwrap_or(1);
            let power = match st(ar, id).volley.as_ref() {
                Some(v) if v.serial == vserial && ar.a(id).alive() => v.power,
                _ => return vec![],
            };
            let mut packets = Vec::new();
            let pos = ar.a(id).position_at(now);
            let mut best: Option<(f64, u32)> = None;
            for tid in ar.enemies(id, false) {
                let dd = dist(pos, ar.a(tid).position_at(now));
                if dd <= 600.0
                    && team_visible(ar, id, tid, now)
                    && best.map_or(true, |b| dd < b.0 || (dd == b.0 && tid < b.1))
                {
                    best = Some((dd, tid));
                }
            }
            if let Some((_, tid)) = best {
                let tpos = ar.a(tid).position_at(now);
                packets.extend(ar.shoot(
                    id,
                    327411,
                    pos,
                    tpos,
                    now,
                    power * dl(".65"),
                    Shot {
                        school: School::Energy,
                        target: Some(tid),
                        through_walls: true,
                        ..Default::default()
                    },
                ));
            }
            if index < 10 {
                ar.qc(
                    id,
                    now + 500,
                    "pumpkin_volley",
                    json!({"cast": vserial, "index": index + 1}),
                );
            } else {
                stm(ar, id).volley = None;
                let cd = ar.skill_cooldown(id, 10000, Some(10));
                ar.am(id).cooldowns.insert(10, now + cd);
                packets.extend(ar.remove_buff(id, 327401, now, false));
                packets.extend(ar.remove_buff(id, 327402, now, false));
                packets.push(self.cooldown(ar, id, 10, false));
            }
            return packets;
        }
        if kind == "pumpkin_ready" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let ok = st(ar, id)
                .ready
                .as_ref()
                .map_or(false, |r| r.serial == serial && ar.a(id).alive());
            if !ok {
                return vec![];
            }
            let cast = stm(ar, id).ready.take().unwrap();
            stm(ar, id).ready_stats.insert(cast.serial, cast.stats);
            let pos = ar.a(id).position_at(now);
            let mut packets = ar.shoot(
                id,
                327301,
                pos,
                cast.dest,
                now,
                Dec::ZERO,
                Shot {
                    school: School::Energy,
                    power: Some(cast.power),
                    through_walls: true,
                    context: json!({"ready": cast.serial}),
                    ..Default::default()
                },
            );
            packets.extend(ar.sync_speed(id, now));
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
        if slot_id(slot) == 0
            || !ar.a(id).alive()
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if ((slot == 0 || slot == 2) && start == dest)
            || (slot == 1 && (st(ar, id).e_count <= 0 || dist(start, dest) > 480.0))
            || (slot == 10 && st(ar, id).volley.is_some())
        {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 4000,
            2 => ar.skill_cooldown(id, 30000, Some(2)),
            _ => 5000 + ar.skill_cooldown(id, 10000, Some(10)),
        };
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut pkts = ar.shoot(
                id,
                327100,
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
        if slot == 1 {
            let need = st(ar, id).e_next_charge == 0;
            let ccd = if need {
                ar.skill_cooldown(id, 8000, None)
            } else {
                0
            };
            {
                let s = stm(ar, id);
                s.e_count -= 1;
                if need {
                    s.e_next_charge = now + ccd;
                }
            }
            let mut pkts = ar.shoot(
                id,
                327201,
                start,
                dest,
                now,
                Dec::ZERO,
                Shot {
                    school: School::Energy,
                    power: Some(power),
                    through_walls: true,
                    fixed_destination: true,
                    ..Default::default()
                },
            );
            pkts.push(self.cooldown(ar, id, 1, false));
            return pkts;
        }
        if slot == 2 {
            let stats = Self::ghost_stats(ar, id, now);
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                dest,
                power,
                stats,
            });
            let (_, stopped) = prepare_displacement(ar, id, now, false, false);
            let pos = ar.a(id).position_at(now);
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
            }
            ar.qc(id, now + 500, "pumpkin_ready", json!({"cast": serial}));
            let mut packets = vec![
                Scene {
                    skills: vec![ar.skill_ev(id, 327301, start, dest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
                self.cooldown(ar, id, 2, false),
            ];
            packets.extend(ar.sync_speed(id, now));
            packets.extend(stopped);
            return packets;
        }
        let vserial = next_serial(ar, id);
        stm(ar, id).volley = Some(VolleyCast {
            serial: vserial,
            power,
        });
        ar.qc(
            id,
            now + 500,
            "pumpkin_volley",
            json!({"cast": vserial, "index": 1}),
        );
        let mut packets = ar.b(id, 327401, now, None);
        packets.extend(ar.b(id, 327402, now, None));
        packets.push(self.cooldown(ar, id, 10, false));
        packets
    }
}

#[derive(Default)]
struct GhostState {
    passive_ready_at: i64,
}

struct PumpkinGhost;

static PUMPKIN_GHOST: PumpkinGhost = PumpkinGhost;

impl PumpkinGhost {
    fn taunt_attack(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let pos = ar.a(id).position_at(now);
        let dest = ar.a(target).position_at(now);
        if !ar.a(id).alive()
            || !ar.a(target).alive()
            || ar.is_untargetable(target)
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, 0, now)
            || now < ar.a(id).st::<GhostState>().passive_ready_at
            || dist(pos, dest) > 96.0
        {
            return vec![];
        }
        let fi = ar.fire_interval(id, now);
        ar.am(id).st_mut::<GhostState>().passive_ready_at = now + fi;
        let power = ar.combat_stat(id, "iEgAtk", now);
        ar.shoot(
            id,
            327112,
            pos,
            dest,
            now,
            power * dl(".5"),
            Shot {
                school: School::Energy,
                target: Some(target),
                through_walls: true,
                ..Default::default()
            },
        )
    }
}

impl Kit for PumpkinGhost {
    fn name(&self) -> &'static str {
        "PumpkinGhost"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::<GhostState>::default()
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn slots(&self) -> &'static [u8] {
        &[]
    }

    fn cast(&self, _ar: &mut Arena, _id: u32, _slot: u8, _s: P, _d: P, _t: u32, _n: i64) -> Packets {
        vec![]
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.qc(id, now + 1000, "pumpkin_decay", json!({"index": 1}));
        ar.qc(id, now + 100, "pumpkin_ai", Value::Null);
        ar.b(id, 327122, now, None)
    }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, now: i64) -> Packets {
        if was_alive && !ar.a(id).alive() {
            let pos = ar.a(id).position_at(now);
            let power = ar.combat_stat(id, "iEgAtk", now);
            ar.qc(
                id,
                now,
                "pumpkin_death",
                json!({"pos": [pos.0, pos.1], "power": power.to_string()}),
            );
            return vec![removed(id)];
        }
        vec![]
    }

    fn respawn_override(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Option<Packets> {
        Some(turret::respawn(ar, id, now, generation))
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if now < f.finish {
            f.previous = now;
            let finish = f.finish;
            ar.q(id, finish, Kind::Flight(Box::new(f)));
            return Some(vec![]);
        }
        let mut packets = vec![blown(f.id)];
        if let Some(tid) = f.target {
            if ar.has(tid)
                && ar.a(tid).alive()
                && Some(ar.a(tid).generation) == f.target_generation
                && !ar.projectile_blocked(id, tid, now)
            {
                packets.extend(
                    ar.damage(
                        id,
                        f.raw,
                        now,
                        Dmg {
                            target: Some(tid),
                            school: School::Energy,
                            ..Default::default()
                        },
                    )
                    .0,
                );
                packets.extend(ar.b(id, 327113, now, Some(tid)));
            }
        }
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "pumpkin_death" {
            let pos = (
                data["pos"][0].as_f64().unwrap_or(0.0),
                data["pos"][1].as_f64().unwrap_or(0.0),
            );
            let power = ds(data["power"].as_str().unwrap_or("0"));
            let mut packets = vec![Scene {
                skills: vec![ar.skill_ev(id, 327121, pos, pos, 0, 0)],
                ..Default::default()
            }
            .packet()];
            for tid in ar.enemies(id, true) {
                if ar.has(tid) && dist(pos, ar.a(tid).position_at(now)) <= 168.0 {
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
                }
            }
            return packets;
        }
        if kind == "pumpkin_decay" {
            if !ar.a(id).alive() {
                return vec![];
            }
            let index = data["index"].as_i64().unwrap_or(1);
            let next_hp = if index < 120 {
                (ar.a(id).hp - ar.a(id).max_hp * dl(".125")).max(Dec::ZERO)
            } else {
                Dec::ZERO
            };
            let packets = ar.commit_hp(id, next_hp, now, false);
            if ar.a(id).alive() {
                ar.qc(id, now + 1000, "pumpkin_decay", json!({"index": index + 1}));
            }
            return packets;
        }
        if kind == "pumpkin_ai" {
            if !ar.a(id).alive() {
                return vec![];
            }
            ar.qc(id, now + 100, "pumpkin_ai", Value::Null);
            if ar.blocked(id, "attack", now) {
                return vec![];
            }
            let pos = ar.a(id).position_at(now);
            let mut best: Option<(f64, u32)> = None;
            for tid in ar.enemies(id, false) {
                if observable(ar, id, tid, now) || team_visible(ar, id, tid, now) {
                    let dd = dist(pos, ar.a(tid).position_at(now));
                    if best.map_or(true, |b| dd < b.0 || (dd == b.0 && tid < b.1)) {
                        best = Some((dd, tid));
                    }
                }
            }
            let Some((_, tid)) = best else {
                return vec![];
            };
            let dest = ar.a(tid).position_at(now);
            let mut packets = Vec::new();
            let dd = dist(pos, dest);
            if dd > 96.0 {
                let spd = ar.speed(id, now);
                if !ar.blocked(id, "move", now) && spd > 0 {
                    let goal = aimed(pos, dest, (dd - 90.0).max(0.0), false);
                    ar.set_motion(id, pos, goal, spd, now, 3, false);
                    if let Some(m) = ar.a(id).motion {
                        packets.push(
                            Scene {
                                moves: vec![move_event(m.1, spd, 3, id)],
                                ..Default::default()
                            }
                            .packet(),
                        );
                    }
                }
            } else {
                if ar.a(id).motion.is_some() && now >= ar.a(id).forced_until {
                    {
                        let a = ar.am(id);
                        a.position = pos;
                        a.motion = None;
                    }
                    packets.push(
                        Scene {
                            moves: vec![move_event(pos, 0, 5, id)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                }
                packets.extend(Self::taunt_attack(ar, id, tid, now));
            }
            return packets;
        }
        vec![]
    }
}
