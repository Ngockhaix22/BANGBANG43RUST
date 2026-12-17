//! Port of `server/luffy_actions.py` (no native R: one collision per push and five Space punches).
//! kit: 10000046 Luffy

use super::super::arena::{Actor, Arena, Dmg, Motion, Shot};
use super::super::geometry::{dist, point_at, P};
use super::super::melee::{accept_water_reclip, aimed, in_cone, in_strip, prepare_displacement};
use super::super::num::{dl, Dec};
use super::super::protocol::{move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 3] = [(0, 320100), (1, 320301), (2, 320201)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Channel {
    serial: u64,
    start: P,
    dest: P,
    power: Dec,
}

type PairKey = ((u32, u32), (u32, u32));

struct Push {
    target: u32,
    target_generation: u32,
    end: i64,
    previous: i64,
    motion: Option<Motion>,
    origin_motion: Option<Motion>,
    pairs_id: u64,
    wall: bool,
}

#[derive(Default)]
struct State {
    channel: Option<Channel>,
    passive_ready_at: i64,
    serial: u64,
    pushes: HashMap<u64, Push>,
    pair_sets: HashMap<u64, HashSet<PairKey>>,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

fn pk_finished(ar: &Arena) -> bool {
    ar.pk.as_ref().map_or(false, |p| p.finished)
}

pub struct Luffy;

impl Luffy {
    fn push(ar: &mut Arena, id: u32, target: u32, dest: P, now: i64, pairs_id: u64) -> Packets {
        if !ar.a(target).alive() || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let current = ar.a(target).position_at(now);
        let start = ar.stop_position(target, now, None);
        let mut finish = aimed(start, (start.0 + dest.0, start.1 + dest.1), 240.0, true);
        let wall = ar.geometry.wall_contact(start, finish, 36.0, &[], false);
        if let Some(w) = wall {
            finish = point_at(start, finish, (w - 0.00001).max(0.0));
        }
        let requested = finish;
        if start != current {
            let t = ar.am(target);
            t.position = start;
            t.motion = None;
        }
        let tk = ar.a(target).kit;
        let mut packets = tk.interrupt(ar, target, now, false);
        if start != current {
            packets.push(stop_move(ar.scene_id, target, start));
        }
        let duration = ar.set_motion(target, start, finish, 480, now, 1, false);
        let m = ar.a(target).motion.unwrap();
        let finish = m.1;
        ar.am(target).forced_until = now + duration;
        let tg = ar.a(target).generation;
        let hit_wall = wall.is_some() || dist(finish, requested) > 0.1;
        let push_id = {
            let s = stm(ar, id);
            s.serial += 1;
            s.pushes.insert(
                s.serial,
                Push { target, target_generation: tg, end: now + duration, previous: now, motion: Some(m), origin_motion: None, pairs_id, wall: hit_wall },
            );
            s.serial
        };
        ar.qc(id, now + duration.min(20), "luffy_push", json!({"push": push_id}));
        packets.extend(ar.buff(id, 320311, now, Some(target), Some(duration), None, false));
        packets.extend(ar.buff(id, 320321, now, Some(target), Some(duration), None, false));
        packets.push(Scene { moves: vec![move_event(finish, 480, 1, target)], ..Default::default() }.packet());
        packets
    }
}

impl Kit for Luffy {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).channel.is_some()
    }
    fn name(&self) -> &'static str {
        "LuffyActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn slots(&self) -> &'static [u8] {
        &[0, 1, 2]
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let mut b = props(slot_id(slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.b(id, 320102, now, None)
    }

    fn commit_hp_override(&self, ar: &mut Arena, id: u32, hp: Dec, now: i64, critical: bool) -> Option<Packets> {
        let a = ar.a(id);
        let trigger = a.hp > Dec::ZERO && hp < a.hp && hp < a.max_hp * dl(".4") && now >= st(ar, id).passive_ready_at;
        if trigger {
            stm(ar, id).passive_ready_at = now + 30000;
            let mut p = ar.commit_hp_base(id, Dec::ONE.max(hp), now, critical);
            p.extend(ar.b(id, 320101, now, None));
            Some(p)
        } else {
            None
        }
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).channel.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).channel.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if stm(ar, id).channel.take().is_none() {
            return vec![];
        }
        let mut p = vec![Packet::new(1583, W::default().u32(id).u32(320201).done())];
        p.extend(ar.sync_speed(id, now));
        p
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).channel.is_some() && ar.skill_sealed(id, 2, now) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "luffy_punch" => {
                let serial = data["cast"].as_u64().unwrap_or(0);
                let index = data["index"].as_i64().unwrap_or(0);
                if st(ar, id).channel.as_ref().map(|c| c.serial) != Some(serial) || !ar.a(id).alive() {
                    return vec![];
                }
                let (start, dest, power) = {
                    let c = st(ar, id).channel.as_ref().unwrap();
                    (c.start, c.dest, c.power)
                };
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, 320201, start, dest, 0, 0)], ..Default::default() }.packet()];
                for t in ar.enemies(id, true) {
                    if !ar.has(t) {
                        continue;
                    }
                    if in_cone(ar.a(t).position_at(now), start, dest, 360.0, 60.0) {
                        packets.extend(ar.damage(id, power * dl(".91"), now, Dmg::to(t)).0);
                        if index < 5 {
                            packets.extend(ar.buff(id, 320211, now, Some(t), Some(200), None, false));
                        }
                    }
                }
                if index == 5 {
                    stm(ar, id).channel = None;
                    packets.extend(ar.sync_speed(id, now));
                }
                packets
            }
            "luffy_push" => {
                let push_id = data["push"].as_u64().unwrap_or(0);
                let Some((target, tg, mut end_t, mut previous, mut motion, mut origin_motion, pairs_id, mut wall)) =
                    st(ar, id).pushes.get(&push_id).map(|p| (p.target, p.target_generation, p.end, p.previous, p.motion, p.origin_motion, p.pairs_id, p.wall))
                else {
                    return vec![];
                };
                if !ar.has(target) || !ar.a(target).alive() || ar.a(target).generation != tg {
                    return vec![];
                }
                if ar.a(target).motion != motion {
                    let reclip = ar.a(target).motion.map_or(false, |tm| ar.a(target).motion_kind == 1 && tm.3 <= end_t)
                        && ar.has_buff(target, 320311, now)
                        && accept_water_reclip(ar, target, motion, &mut origin_motion);
                    if reclip {
                        let tm = ar.a(target).motion.unwrap();
                        motion = Some(tm);
                        previous = previous.max(tm.2);
                        end_t = tm.3;
                        wall = true;
                        if let Some(p) = stm(ar, id).pushes.get_mut(&push_id) {
                            p.motion = motion;
                            p.origin_motion = origin_motion;
                            p.previous = previous;
                            p.end = end_t;
                            p.wall = true;
                        }
                    } else {
                        let mut p = ar.remove_buff(target, 320311, now, false);
                        p.extend(ar.remove_buff(target, 320321, now, false));
                        return p;
                    }
                }
                let (start, end) = (ar.a(target).position_at(previous), ar.a(target).position_at(now));
                let mut contacts: Vec<(f64, u32, PairKey)> = Vec::new();
                for other in ar.actors.values() {
                    if other.id == target || !other.alive() || ar.is_untargetable(other.id) {
                        continue;
                    }
                    let a = (target, tg);
                    let b = (other.id, other.generation);
                    let pair = if a <= b { (a, b) } else { (b, a) };
                    if st(ar, id).pair_sets.get(&pairs_id).map_or(false, |s| s.contains(&pair)) {
                        continue;
                    }
                    if let Some(h) = ar.actor_contact(start, end, other.id, previous, now, 72.0) {
                        contacts.push((h, other.id, pair));
                    }
                }
                if !contacts.is_empty() || now >= end_t {
                    let mut packets = Vec::new();
                    let mut hit_other: Option<u32> = None;
                    let pos = if let Some((h, oid, pair)) = contacts.into_iter().min_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap()) {
                        hit_other = Some(oid);
                        stm(ar, id).pair_sets.entry(pairs_id).or_default().insert(pair);
                        ar.move_destination(target, start, point_at(start, end, h))
                    } else {
                        end
                    };
                    {
                        let t = ar.am(target);
                        t.position = pos;
                        t.motion = None;
                        t.forced_until = now;
                    }
                    packets.extend(ar.remove_buff(target, 320311, now, false));
                    packets.extend(ar.remove_buff(target, 320321, now, false));
                    packets.push(Scene { moves: vec![move_event(pos, 0, 5, target)], ..Default::default() }.packet());
                    if hit_other.is_some() || wall {
                        let amount = ar.a(target).max_hp * dl(".05");
                        let camp = ar.a(id).camp;
                        let mut victims = vec![target];
                        if let Some(oid) = hit_other {
                            if ar.a(oid).camp != camp {
                                victims.push(oid);
                            }
                        }
                        for v in victims {
                            packets.extend(ar.b(id, 320411, now, Some(v)));
                            packets.extend(ar.damage(id, amount, now, Dmg::to(v)).0);
                        }
                    }
                    return packets;
                }
                if let Some(p) = stm(ar, id).pushes.get_mut(&push_id) {
                    p.previous = now;
                }
                ar.qc(id, (now + 20).min(end_t), kind, data.clone());
                vec![]
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if start == dest || !ar.geometry.inside(dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            _ => 25000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 0 {
            packets.extend(ar.shoot(id, 320100, start, dest, now, power, Shot::physical_basic()));
            return packets;
        }
        if slot == 1 {
            packets.push(Scene { skills: vec![ar.skill_ev(id, 320301, start, dest, 0, 0)], ..Default::default() }.packet());
            let pairs_id = {
                let s = stm(ar, id);
                s.serial += 1;
                s.serial
            };
            for t in ar.enemies(id, true) {
                if !ar.has(t) {
                    continue;
                }
                if in_strip(ar.a(t).position_at(now), start, dest, 360.0, 72.0) {
                    packets.extend(ar.damage(id, power * dl("1.24"), now, Dmg::to(t)).0);
                    if pk_finished(ar) {
                        return packets;
                    }
                    packets.extend(Self::push(ar, id, t, (dest.0 - start.0, dest.1 - start.1), now, pairs_id));
                }
            }
            return packets;
        }
        let (body, handoff) = prepare_displacement(ar, id, now, false, false);
        let body = if handoff.is_empty() { start } else { body };
        {
            let a = ar.am(id);
            a.position = body;
            a.motion = None;
        }
        let serial = {
            let s = stm(ar, id);
            s.serial += 1;
            s.channel = Some(Channel { serial: s.serial, start, dest, power });
            s.serial
        };
        for t in ar.enemies(id, true) {
            if !ar.has(t) {
                continue;
            }
            if in_cone(ar.a(t).position_at(now), start, dest, 360.0, 60.0) {
                packets.extend(ar.buff(id, 320211, now, Some(t), Some(1000), None, false));
            }
        }
        for index in 1..6 {
            ar.qc(id, now + index * 200, "luffy_punch", json!({"cast": serial, "index": index}));
        }
        packets.extend(ar.sync_speed(id, now));
        packets.extend(handoff);
        packets
    }
}
