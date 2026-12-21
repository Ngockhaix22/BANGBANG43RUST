//! Port of `server/sniper_actions.py` (`SniperActions`).
//! kit: 10000101 Sniper

use super::super::arena::{Actor, Arena, Dmg, Flight, Motion, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, pyround, rect_contact, P};
use super::super::melee::{accept_water_reclip, aimed, in_strip, piercing_step};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, move_event, props, skill_event, stop_move};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 376100), (1, 376201), (2, 376301), (10, 376401)];
const SHOTS: [u32; 3] = [376310, 376320, 376330];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    slot: u8,
    skill: u32,
    start: P,
    dest: P,
    power: Dec,
}

#[derive(Clone)]
struct SpecialState {
    serial: u64,
    index: usize,
}

#[derive(Clone)]
struct TrapState {
    serial: u64,
    id: u32,
    pos: P,
    power: Dec,
    previous: i64,
    end: i64,
    triggered: bool,
}

#[derive(Clone)]
struct WallPush {
    target: u32,
    target_generation: u32,
    end: i64,
    motion: Option<Motion>,
    water_origin: Option<Motion>,
    wall: bool,
}

#[derive(Clone)]
struct AimState {
    begin: i64,
    next_stack_at: i64,
    pos: P,
    count: i64,
}

struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    special: Option<SpecialState>,
    traps: HashMap<u32, TrapState>,
    aim_state: AimState,
    combat_end: i64,
    pushes: HashMap<u64, WallPush>,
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

pub struct Sniper;

impl Sniper {
    fn visibility(ar: &mut Arena, id: u32, now: i64) {
        let unt = ar.has_buff(id, 376111, now) && !ar.buff_types(id, now).contains(&32);
        ar.am(id).info.extra.insert("untargetable".into(), json!(unt));
    }

    fn conceal(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if !ar.has_buff(id, 376111, now) {
            packets.extend(ar.buff(id, 376111, now, None, None, None, false));
            packets.extend(ar.buff(id, 376112, now, None, None, None, false));
        }
        Self::visibility(ar, id, now);
        packets
    }

    fn activity(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).combat_end = now + 2000;
        let mut packets = ar.remove_buff(id, 376111, now, false);
        packets.extend(ar.remove_buff(id, 376112, now, false));
        packets.extend(ar.buff(id, 376121, now, None, None, None, false));
        Self::visibility(ar, id, now);
        packets
    }

    fn reset_aim(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let changed = ar.has_buff(id, 376142, now);
        let pos = ar.a(id).position_at(now);
        stm(ar, id).aim_state = AimState { begin: now, next_stack_at: now + 2000, pos, count: 0 };
        let mut packets = ar.remove_buff(id, 376142, now, false);
        packets.extend(ar.remove_buff(id, 376141, now, false));
        if changed {
            packets.push(Sniper.cooldown(ar, id, 0, true));
        }
        packets
    }

    fn end_special(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if stm(ar, id).special.take().is_none() {
            return vec![];
        }
        let cd = now + ar.skill_cooldown(id, 15000, Some(2));
        ar.am(id).cooldowns.insert(2, cd);
        let mut packets = Vec::new();
        for t in [376301, 376302, 376303, 376304, 376305, 376306] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.push(Sniper.cooldown(ar, id, 0, true));
        packets.push(Sniper.cooldown(ar, id, 2, false));
        packets
    }

    fn mark_hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, power: Dec, now: i64) -> (Packets, bool) {
        let marked = ar.has_buff(target, 376410, now) && ar.a(target).buff_sources.get(&376410) == Some(&id);
        let (mut packets, mut lost) = ar.damage(id, raw, now, Dmg { target: Some(target), ..Default::default() });
        if marked {
            packets.extend(ar.remove_buff(target, 376410, now, false));
            let (extra, hit) = ar.damage(id, power, now, Dmg { target: Some(target), school: School::True, ..Default::default() });
            packets.extend(extra);
            lost = lost || hit;
            packets.extend(ar.buff(id, 376412, now, Some(target), None, None, false));
        }
        packets.extend(ar.buff(id, 376410, now, Some(target), None, None, false));
        (packets, lost)
    }

    fn push(ar: &mut Arena, id: u32, target: u32, f: &Flight, now: i64) -> Packets {
        if !ar.a(target).alive() || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let current = ar.a(target).position_at(now);
        let start = ar.stop_position(target, now, None);
        let dx = f.end.0 - f.start.0;
        let dy = f.end.1 - f.start.1;
        let mut dest = aimed(start, (start.0 + dx, start.1 + dy), 240.0, true);
        let wall = ar.geometry.wall_contact(start, dest, 36.0, &[], false);
        if let Some(w) = wall {
            dest = point_at(start, dest, (w - 0.0001).max(0.0));
        }
        let requested = dest;
        if start != current {
            ar.am(target).position = start;
            ar.am(target).motion = None;
        }
        let mut packets = { let k = ar.a(target).kit; k.interrupt(ar, target, now, false) };
        if start != current {
            packets.push(stop_move(ar.scene_id, target, start));
        }
        let duration = ar.set_motion(target, start, dest, 720, now, 1, false);
        ar.am(target).forced_until = now + duration;
        let motion = ar.a(target).motion;
        let m_end = motion.map(|m| m.1).unwrap_or(dest);
        let hit_wall = wall.is_some() || dist(requested, m_end) > 0.1;
        let serial = next_serial(ar, id);
        let target_gen = ar.a(target).generation;
        stm(ar, id).pushes.insert(
            serial,
            WallPush {
                target,
                target_generation: target_gen,
                end: now + duration,
                motion,
                water_origin: None,
                wall: hit_wall,
            },
        );
        ar.qc(id, now + 20.min(duration), "sniper_wall", json!(serial));
        packets.extend(ar.buff(id, 376202, now, Some(target), None, None, false));
        packets.push(Scene { moves: vec![move_event(m_end, 720, 1, target)], ..Default::default() }.packet());
        packets
    }

    fn bullet_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let template = f.template;
        let current = ar.a(id).alive() && ar.a(id).generation == f.source_generation;
        if f.basic {
            let (mut packets, lost) = ar.damage(id, f.raw, now, Dmg { target: Some(target), basic: true, ..Default::default() });
            if template == 376151 {
                packets.extend(ar.buff(id, 376321, now, Some(target), None, None, false));
                if lost && current {
                    let rem = (ar.a(id).cooldowns.get(&2).copied().unwrap_or(0) - now).max(0);
                    ar.am(id).cooldowns.insert(2, now + pyround(rem as f64 * 0.85));
                    packets.push(Sniper.cooldown(ar, id, 2, false));
                }
            }
            return packets;
        }
        if template == 376201 {
            let mut packets = Self::push(ar, id, target, f, now);
            let (more, lost) = Self::mark_hit(ar, id, target, f.raw, f.power, now);
            packets.extend(more);
            if lost && current && !f.context.as_bool().unwrap_or(false) {
                packets.extend(ar.buff(id, 376203, now, None, None, None, false));
            }
            return packets;
        }
        let targets = if template == 376310 {
            vec![target]
        } else {
            let tp = ar.a(target).position_at(now);
            ar.enemies(id, true)
                .into_iter()
                .filter(|&t| dist(ar.a(t).position_at(now), tp) <= 120.0)
                .collect()
        };
        let mut packets = Vec::new();
        let buffs: &[i64] = if template == 376310 { &[376311, 376312, 376421] } else { &[376321, 376421] };
        for victim in targets {
            packets.extend(Self::mark_hit(ar, id, victim, f.raw, f.power, now).0);
            for &b in buffs {
                packets.extend(ar.buff(id, b, now, Some(victim), None, None, false));
            }
        }
        packets
    }
}

impl Kit for Sniper {
    fn name(&self) -> &'static str { "SniperActions" }

    fn new_state(&self, actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State {
            serial: 0,
            ready: None,
            special: None,
            traps: HashMap::new(),
            aim_state: AimState { begin: 0, next_stack_at: 2000, pos: actor.position, count: 0 },
            combat_end: 0,
            pushes: HashMap::new(),
        })
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let mut skill = slot_id(slot);
        if slot == 0 {
            skill = if let Some(sp) = &st(ar, id).special {
                SHOTS[sp.index]
            } else if ar.has_buff(id, 376142, ar.clock()) {
                376151
            } else {
                376100
            };
        }
        let end = if slot == 2 && st(ar, id).special.is_some() {
            0
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64
        };
        let body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let pos = ar.a(id).position;
        let s = stm(ar, id);
        s.ready = None;
        s.special = None;
        s.aim_state = AimState { begin: now, next_stack_at: now + 2000, pos, count: 0 };
        s.combat_end = 0;
        let mut packets = Vec::new();
        for t in 376101..376108 {
            packets.extend(ar.buff(id, t, now, None, None, None, false));
        }
        packets.extend(Self::conceal(ar, id, now));
        packets.push(self.cooldown(ar, id, 0, true));
        packets
    }

    fn on_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        hit: &super::super::num::HitResult,
        now: i64,
        _school: School,
        _reflected: bool,
        _attacker_ap: Dec,
    ) -> Packets {
        if ar.a(id).alive() && hit.hp_loss > Dec::ZERO {
            Self::activity(ar, id, now)
        } else {
            vec![]
        }
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if !ar.a(id).alive() {
            return vec![];
        }
        let mut packets = Vec::new();
        let pos = ar.a(id).position_at(now);
        let moving = ar.a(id).motion.map_or(false, |m| now < m.3);
        if pos != st(ar, id).aim_state.pos || moving {
            packets.extend(Self::reset_aim(ar, id, now));
        } else {
            let begin = st(ar, id).aim_state.begin;
            if now >= begin + 1500 && st(ar, id).special.is_none() && !ar.has_buff(id, 376142, now) {
                packets.extend(ar.buff(id, 376142, now, None, None, None, false));
                packets.push(self.cooldown(ar, id, 0, true));
            }
            let next_stack_at = st(ar, id).aim_state.next_stack_at;
            if now >= next_stack_at {
                let count = 1 + (now - next_stack_at) / 500;
                let s = &mut stm(ar, id).aim_state;
                s.next_stack_at += 500 * count;
                s.count = (s.count + count).min(10);
                let stacks = s.count;
                packets.extend(ar.buff(id, 376141, now, None, None, Some(stacks), false));
            }
        }
        if st(ar, id).special.is_some() || now < st(ar, id).combat_end {
            if ar.has_buff(id, 376111, now) {
                packets.extend(ar.remove_buff(id, 376111, now, false));
                packets.extend(ar.remove_buff(id, 376112, now, false));
            }
        } else {
            packets.extend(Self::conceal(ar, id, now));
        }
        Self::visibility(ar, id, now);
        if let Some(slot) = st(ar, id).ready.as_ref().map(|r| r.slot) {
            let mask = if slot == 0 { 1 } else { 8 };
            let active: Vec<(u32, i64, i64)> = ar
                .active_buffs
                .iter()
                .map(|(&(o, t), &(_, e))| (o, t, e))
                .collect();
            for (owner, tmpl, end) in active {
                if owner != id || end <= now || matches!(tmpl, 376305 | 376313) {
                    continue;
                }
                if let Some(row) = buff(tmpl) {
                    let eff = row.i("nEffectType");
                    let bits = row.i("fEffectValB");
                    if (eff == 66 || (eff == 35 && slot != 0)) && (bits == 0 || (bits & mask) != 0) {
                        packets.extend(self.interrupt(ar, id, now, false));
                        break;
                    }
                }
            }
        }
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(r) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(r.skill).done()));
        }
        if !ar.a(id).alive() {
            packets.extend(Self::end_special(ar, id, now));
            ar.am(id).info.extra.insert("untargetable".into(), json!(false));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        Some(piercing_step(ar, id, f, now, &Self::bullet_hit, false, 36.0))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "sniper_wall" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).pushes.get(&serial).cloned() else {
                    return vec![];
                };
                if !ar.has(cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                {
                    stm(ar, id).pushes.remove(&serial);
                    return vec![];
                }
                if ar.a(cast.target).motion != cast.motion {
                    let tm = ar.a(cast.target).motion;
                    if tm.is_some()
                        && ar.a(cast.target).motion_kind == 1
                        && tm.unwrap().3 <= cast.end
                        && ar.has_buff(cast.target, 376202, now)
                        && accept_water_reclip(ar, cast.target, cast.motion, &mut cast.water_origin)
                    {
                        cast.motion = tm;
                        cast.end = tm.unwrap().3;
                        cast.wall = true;
                        stm(ar, id).pushes.insert(serial, cast.clone());
                    } else {
                        stm(ar, id).pushes.remove(&serial);
                        return ar.remove_buff(cast.target, 376202, now, false);
                    }
                }
                if now < cast.end {
                    ar.qc(id, (now + 20).min(cast.end), "sniper_wall", json!(serial));
                    return vec![];
                }
                stm(ar, id).pushes.remove(&serial);
                let mut packets = ar.remove_buff(cast.target, 376202, now, false);
                if cast.wall {
                    packets.extend(ar.buff(id, 376210, now, Some(cast.target), None, None, false));
                }
                packets
            }
            "sniper_special_end" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id).special.as_ref().map_or(false, |sp| sp.serial == serial) {
                    Self::end_special(ar, id, now)
                } else {
                    vec![]
                }
            }
            "sniper_ready" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone().filter(|r| r.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let mut packets = ar.sync_speed(id, now);
                if cast.slot == 10 {
                    let (ident, pkt) = ar.add_object(id, 376401, cast.start);
                    let t_serial = next_serial(ar, id);
                    stm(ar, id).traps.insert(
                        ident,
                        TrapState {
                            serial: t_serial,
                            id: ident,
                            pos: cast.start,
                            power: cast.power,
                            previous: now,
                            end: now + 15000,
                            triggered: false,
                        },
                    );
                    ar.qc(id, now + 20, "sniper_trap", json!([ident, t_serial]));
                    packets.extend(ar.friendly(id, pkt));
                    return packets;
                }
                let start = ar.a(id).position_at(now);
                let dest = cast.dest;
                if cast.skill == 376330 {
                    let mut end = aimed(start, dest, 960.0, true);
                    let water = ar.water_rects(now);
                    if let Some(wall) = rect_contact(start, end, &water, 0.0) {
                        end = point_at(start, end, (wall - 0.0001).max(0.0));
                    }
                    packets.push(Scene { skills: vec![skill_event(cast.skill, start, end, 0, id, 0)], ..Default::default() }.packet());
                    let beam_len = dist(start, end);
                    for target in ar.enemies(id, true) {
                        if in_strip(ar.a(target).position_at(now), start, end, beam_len, 48.0) {
                            packets.extend(Self::mark_hit(ar, id, target, cast.power * dl("3.5"), cast.power, now).0);
                            packets.extend(ar.buff(id, 376312, now, Some(target), None, None, false));
                            packets.extend(ar.buff(id, 376421, now, Some(target), None, None, false));
                        }
                    }
                } else {
                    let mult = if cast.skill == 376310 { dl("2.5") } else { Dec::from(3) };
                    packets.extend(ar.shoot(id, (cast.skill) as i64, start, dest, now, cast.power * mult, Shot { school: School::Physical, power: Some(cast.power), through_walls: true, ..Default::default() }));
                }
                packets
            }
            "sniper_trap" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let serial = data[1].as_u64().unwrap_or(0);
                let Some(mut trap) = st(ar, id).traps.get(&ident).cloned().filter(|t| t.serial == serial) else {
                    return vec![];
                };
                if now >= trap.end {
                    stm(ar, id).traps.remove(&ident);
                    return ar.remove_object(ident, false);
                }
                let hit = ar
                    .enemies(id, false)
                    .into_iter()
                    .any(|t| ar.actor_contact(trap.pos, trap.pos, t, trap.previous, now, 96.0).is_some());
                if hit {
                    stm(ar, id).traps.remove(&ident);
                    let mut packets = ar.remove_object(ident, false);
                    let (new_id, pkt) = ar.add_object(id, 376402, trap.pos);
                    trap.id = new_id;
                    trap.end = now + 1000;
                    trap.triggered = true;
                    stm(ar, id).traps.insert(new_id, trap.clone());
                    ar.qc(id, now + 1000, "sniper_blast", json!([new_id, serial]));
                    for target in ar.enemies(id, true) {
                        if dist(ar.a(target).position_at(now), trap.pos) <= 120.0 {
                            packets.extend(ar.buff(id, 376404, now, Some(target), None, None, false));
                        }
                    }
                    packets.push(pkt);
                    return packets;
                }
                if let Some(t) = stm(ar, id).traps.get_mut(&ident) {
                    t.previous = now;
                }
                ar.qc(id, (now + 20).min(trap.end), "sniper_trap", json!([ident, serial]));
                vec![]
            }
            "sniper_blast" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let serial = data[1].as_u64().unwrap_or(0);
                let Some(trap) = st(ar, id).traps.get(&ident).cloned().filter(|t| t.serial == serial) else {
                    return vec![];
                };
                stm(ar, id).traps.remove(&ident);
                let mut packets = ar.remove_object(ident, true);
                for target in ar.enemies(id, true) {
                    if dist(trap.pos, ar.a(target).position_at(now)) <= 120.0 {
                        packets.extend(Self::mark_hit(ar, id, target, trap.power * dl("2.05"), trap.power, now).0);
                    }
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10)
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if matches!(slot, 0 | 1) && start == dest {
            return vec![];
        }
        let mut packets = Self::activity(ar, id, now);
        let power = ar.combat_stat(id, "iAttack", now);
        if slot == 0 && st(ar, id).special.is_some() {
            let sp = st(ar, id).special.clone().unwrap();
            let index = sp.index;
            let skill = SHOTS[index];
            ar.am(id).cooldowns.insert(0, now + 1250);
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ReadyCast { serial, slot: 0, skill, start, dest, power });
            ar.qc(id, now + if index == 2 { 100 } else { 50 }, "sniper_ready", json!(serial));
            packets.push(Scene { skills: vec![skill_event(skill, start, dest, 0, id, 1)], ..Default::default() }.packet());
            packets.extend(ar.buff(id, 376313, now, None, None, None, false));
            packets.extend(ar.remove_buff(id, 376301 + index as i64, now, false));
            if index == 2 {
                packets.extend(Self::end_special(ar, id, now));
            } else {
                if let Some(s) = stm(ar, id).special.as_mut() {
                    s.index += 1;
                }
                packets.extend(ar.buff(id, 376302 + index as i64, now, None, None, None, false));
                if index == 1 {
                    ar.qc(id, now + 3000, "sniper_special_end", json!(sp.serial));
                }
                packets.push(self.cooldown(ar, id, 0, true));
            }
        } else if slot == 0 {
            let is_aimed = ar.has_buff(id, 376142, now);
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            packets.extend(ar.shoot(id, (if is_aimed { 376151 } else { 376100 }) as i64, start, dest, now, if is_aimed { power * Dec::from(2) } else { power }, Shot { school: School::Physical, basic: true, ..Default::default() }));
            if is_aimed {
                packets.extend(ar.remove_buff(id, 376142, now, false));
                packets.extend(ar.buff(id, 376143, now, None, None, None, false));
                stm(ar, id).aim_state.begin = now;
                packets.push(self.cooldown(ar, id, 0, true));
            }
        } else if slot == 1 {
            let cd = now + ar.skill_cooldown(id, 6000, Some(1));
            ar.am(id).cooldowns.insert(1, cd);
            let aimed_flag = ar.has_buff(id, 376142, now) || st(ar, id).special.is_some();
            packets.extend(ar.shoot(id, 376201, start, dest, now, power * dl("1.75"), Shot {
                    school: School::Physical,
                    power: Some(power),
                    through_walls: true,
                    context: json!(aimed_flag),
                    ..Default::default()
                }));
        } else if slot == 2 {
            if st(ar, id).special.is_some() {
                return vec![];
            }
            let serial = next_serial(ar, id);
            stm(ar, id).special = Some(SpecialState { serial, index: 0 });
            packets.extend(ar.remove_buff(id, 376142, now, false));
            for t in [376301, 376304, 376305, 376306] {
                packets.extend(ar.buff(id, t, now, None, None, None, false));
            }
            packets.push(self.cooldown(ar, id, 0, true));
        } else {
            let cd = now + ar.skill_cooldown(id, 8000, Some(10));
            ar.am(id).cooldowns.insert(10, cd);
            ar.am(id).position = start;
            ar.am(id).motion = None;
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ReadyCast { serial, slot: 10, skill: 376401, start, dest: start, power });
            ar.qc(id, now + 100, "sniper_ready", json!(serial));
            packets.push(Scene { skills: vec![skill_event(376401, start, start, 0, id, 1)], ..Default::default() }.packet());
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn clear_hidden_traps(&self, ar: &mut Arena, id: u32, center: P, radius: f64, _now: i64) -> Packets {
        let mut packets = Vec::new();
        let keys: Vec<u32> = st(ar, id)
            .traps
            .iter()
            .filter(|(_, t)| !t.triggered && dist(center, t.pos) <= radius)
            .map(|(&ident, _)| ident)
            .collect();
        for ident in keys {
            stm(ar, id).traps.remove(&ident);
            packets.extend(ar.remove_object(ident, false));
        }
        packets
    }
}
