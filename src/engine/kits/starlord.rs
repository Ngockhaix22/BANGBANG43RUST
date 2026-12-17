//! Port of `server/starlord_actions.py` (`StarLordActions`).
//! kit: 10000089 StarLord

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, blown, expired, move_event, props, skill_event, stop_move};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;

const SLOTS: [(u8, u32); 4] = [(0, 364100), (1, 364201), (2, 364301), (10, 364401)];
const BURNS: [i64; 4] = [364102, 364105, 364106, 364107];
const SPACE_BUFFS: [i64; 5] = [364301, 364302, 364303, 364304, 364305];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct BurnMark {
    serial: u64,
    template: i64,
    stacks: i64,
    power: Dec,
    end: i64,
    next_stack_at: i64,
    version: i64,
    source_generation: u32,
    target_generation: u32,
}

#[derive(Clone)]
struct JumpCast {
    serial: u64,
    dest: P,
    power: Dec,
    generation: u32,
    was_immune: bool,
    was_untargetable: bool,
}

#[derive(Clone)]
struct SweepCast {
    serial: u64,
    power: Dec,
    generation: u32,
    end: i64,
}

#[derive(Default)]
struct State {
    serial: u64,
    marks: HashMap<u32, BurnMark>,
    ready: Option<JumpCast>,
    jump: Option<JumpCast>,
    sweep: Option<SweepCast>,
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

pub struct StarLord;

impl StarLord {
    fn end_jump(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(cast) = stm(ar, id).jump.take() else {
            return vec![];
        };
        ar.am(id).info.extra.insert("untargetable".into(), json!(cast.was_untargetable));
        ar.am(id).info.extra.insert("damage_immune".into(), json!(cast.was_immune));
        let pos = ar.a(id).position_at(now);
        let a = ar.am(id);
        a.position = pos;
        a.motion = None;
        a.forced_until = now;
        let mut packets = ar.remove_buff(id, 364409, now, false);
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn end_sweep(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).sweep = None;
        let mut packets = Vec::new();
        for t in SPACE_BUFFS {
            if ar.active_buffs.contains_key(&(id, t)) {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
        }
        packets
    }

    fn deal(ar: &mut Arena, id: u32, target: u32, raw: Dec, now: i64, generation: u32, basic: bool, periodic: bool) -> (Packets, bool) {
        let was_alive = ar.a(target).alive();
        let (mut packets, lost) = ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, basic, periodic, ..Default::default() });
        if was_alive
            && !ar.a(target).alive()
            && ar.a(id).alive()
            && generation == ar.a(id).generation
            && st(ar, id).sweep.as_ref().map_or(false, |sw| now <= sw.end)
        {
            let amt = ar.a(id).max_hp * dl(".1");
            packets.extend(ar.restore_hp(id, amt, now));
            packets.extend(ar.buff(id, 364307, now, None, None, None, false));
        }
        (packets, lost)
    }

    fn valid_mark(ar: &Arena, id: u32, target: u32, mark: &BurnMark, now: i64) -> bool {
        ar.has(target)
            && ar.a(target).alive()
            && ar.a(target).generation == mark.target_generation
            && st(ar, id).marks.get(&target).map_or(false, |m| m.serial == mark.serial)
            && now < mark.end
            && ar.has_buff(target, mark.template, now)
            && ar.a(target).buff_versions.get(&mark.template).copied() == Some(mark.version)
    }

    fn burn(ar: &mut Arena, id: u32, target: u32, power: Dec, generation: u32, now: i64) -> Packets {
        let fake = Arc::new(HashMap::from([("nEffectType".to_string(), "201".to_string())]));
        let tk = ar.a(target).kit;
        if !ar.a(target).alive() || tk.reject_buff_mut(ar, target, &fake, id, now) {
            return vec![];
        }
        let old = st(ar, id).marks.get(&target).cloned();
        let valid = old
            .as_ref()
            .map_or(false, |m| m.source_generation == generation && Self::valid_mark(ar, id, target, m, now));
        let mut stacks = if valid { old.as_ref().unwrap().stacks } else { 0 };
        let mut next_stack = if valid { old.as_ref().unwrap().next_stack_at } else { 0 };
        if now >= next_stack {
            stacks = (stacks + 1).min(4);
            next_stack = now + 500;
        }
        let mut packets = Vec::new();
        for t in BURNS {
            if ar.has_buff(target, t, now) && ar.a(target).buff_sources.get(&t) == Some(&id) {
                packets.extend(ar.remove_buff(target, t, now, false));
            }
        }
        let template = BURNS[(stacks - 1) as usize];
        packets.extend(ar.buff(id, template, now, Some(target), None, None, false));
        packets.extend(ar.buff(id, 364103, now, Some(target), None, Some(stacks), false));
        let ver = ar.a(target).buff_versions.get(&template).copied().unwrap_or(0);
        let serial = next_serial(ar, id);
        let mark = BurnMark {
            serial,
            template,
            stacks,
            power,
            end: now + 2000,
            next_stack_at: next_stack,
            version: ver,
            source_generation: generation,
            target_generation: ar.a(target).generation,
        };
        stm(ar, id).marks.insert(target, mark);
        packets.extend(Self::deal(ar, id, target, power * dl(".1") * Dec::from(stacks), now, generation, false, true).0);
        if ar.a(target).alive() {
            ar.qc(id, now + 1000, "star_burn", json!([target, serial]));
            ar.qc(id, now + 2000, "star_burn_end", json!([target, serial]));
        }
        packets
    }

    fn hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, power: Dec, generation: u32, now: i64, basic: bool) -> Packets {
        let (mut packets, lost) = Self::deal(ar, id, target, raw, now, generation, basic, false);
        if lost {
            packets.extend(Self::burn(ar, id, target, power, generation, now));
        }
        packets
    }

    fn enemies_in(ar: &Arena, id: u32, pos: P, radius: f64, now: i64) -> Vec<u32> {
        ar.enemies(id, true)
            .into_iter()
            .filter(|&a| dist(pos, ar.a(a).position_at(now)) <= radius)
            .collect()
    }

    fn push(ar: &mut Arena, id: u32, target: u32, center: P, now: i64) -> Packets {
        let current = ar.a(target).position_at(now);
        let distance = dist(current, center);
        if distance == 0.0 || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let start = ar.stop_position(target, now, None);
        let safe_distance = dist(start, center);
        let mut dest = if safe_distance != 0.0 {
            point_at(center, start, 1.0 + 144.0 / safe_distance)
        } else {
            point_at(center, current, 144.0 / distance)
        };
        if let Some(wall) = ar.geometry.wall_contact(start, dest, 36.0, &[], false) {
            dest = point_at(start, dest, (wall - 0.001).max(0.0));
        }
        if start != current {
            ar.am(target).position = start;
            ar.am(target).motion = None;
        }
        let mut packets = { let k = ar.a(target).kit; k.interrupt(ar, target, now, false) };
        if start != current {
            packets.push(stop_move(ar.scene_id, target, start));
        }
        let dur = ar.set_motion(target, start, dest, 720, now, 1, false);
        ar.am(target).forced_until = now + dur;
        let m_end = ar.a(target).motion.map(|m| m.1).unwrap_or(dest);
        packets.push(Scene { moves: vec![move_event(m_end, 720, 1, target)], ..Default::default() }.packet());
        let _ = id;
        packets
    }

    fn object(ar: &mut Arena, id: u32, template: u32, pos: P, duration: i64, now: i64) -> Packets {
        let (ident, pkt) = ar.add_object(id, template, pos);
        if matches!(template, 364404 | 364402) {
            ar.qc(id, now + duration, "star_visual_remove", json!(ident));
        } else {
            ar.q(id, now + duration, Kind::ObjectExpire(ident));
        }
        vec![pkt]
    }
}

impl Kit for StarLord {
    fn name(&self) -> &'static str { "StarLordActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(slot_id(slot), slot, -1, end, 0);
        Packet::new(1572, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.buff(id, 364101, now, None, None, None, false)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.jump.is_some() || (action == "attack" && s.sweep.is_some())
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.jump.is_some() { Some(0) } else { None }
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).jump.is_some()
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, _now: i64) -> Packets {
        stm(ar, id).marks.remove(&target);
        vec![]
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(364401).done()));
        }
        packets.extend(Self::end_jump(ar, id, now));
        if !ar.a(id).alive() {
            packets.extend(Self::end_sweep(ar, id, now));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let basic = f.template == 364100;
        let radius = if basic { 36.0 } else { 66.0 };
        let camp = ar.a(id).camp;
        let mut best: Option<(f64, u32)> = None;
        for target in ar.ids() {
            if ar.a(target).alive() && ar.a(target).camp != camp && !ar.is_untargetable(target) {
                if let Some(h) = ar.actor_contact(start, end, target, f.previous, now, radius) {
                    if best.map_or(true, |b| (h, target) < b) {
                        best = Some((h, target));
                    }
                }
            }
        }
        let wall = ar.geometry.wall_contact(start, end, 0.0, &[], true);
        if let Some((hit_t, target)) = best {
            if wall.map_or(true, |w| hit_t < w) {
                if ar.projectile_blocked(id, target, now) {
                    return Some(vec![expired(f.id)]);
                }
                let mut packets = vec![blown(f.id)];
                if basic {
                    packets.extend(Self::hit(ar, id, target, f.raw, f.power, f.source_generation, now, true));
                    if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                        packets.extend(ar.buff(id, 364109, now, None, None, None, false));
                    }
                } else {
                    let pt = point_at(start, end, hit_t);
                    let center = (pyround(pt.0) as f64, pyround(pt.1) as f64);
                    let targets = Self::enemies_in(ar, id, center, 144.0, now);
                    let count = targets.len() as i64;
                    for victim in targets {
                        packets.extend(Self::hit(ar, id, victim, f.raw, f.power, f.source_generation, now, false));
                    }
                    if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                        for slot in [1u8, 2, 10] {
                            let cur = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
                            ar.am(id).cooldowns.insert(slot, now.max(cur - 1000 * count));
                            packets.push(self.cooldown(ar, id, slot, false));
                        }
                    }
                }
                return Some(packets);
            }
        }
        if wall.is_some() || now >= f.finish {
            let pkt = if wall.is_some() {
                blown(f.id)
            } else {
                expired(f.id)
            };
            return Some(vec![pkt]);
        }
        f.previous = now;
        let due = (now + 20).min(f.finish);
        ar.q(id, due, Kind::Flight(Box::new(f)));
        Some(vec![])
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "star_visual_remove" => {
                let ident = data.as_u64().unwrap_or(0) as u32;
                ar.remove_object(ident, true)
            }
            "star_burn" | "star_burn_end" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let serial = data[1].as_u64().unwrap_or(0);
                let Some(mark) = st(ar, id).marks.get(&ident).cloned().filter(|m| m.serial == serial) else {
                    return vec![];
                };
                if kind == "star_burn" && Self::valid_mark(ar, id, ident, &mark, now) {
                    return Self::deal(
                        ar,
                        id,
                        ident,
                        mark.power * dl(".1") * Dec::from(mark.stacks),
                        now,
                        mark.source_generation,
                        false,
                        true,
                    )
                    .0;
                }
                if st(ar, id).marks.get(&ident).map_or(false, |m| m.serial == serial) {
                    stm(ar, id).marks.remove(&ident);
                }
                vec![]
            }
            "star_sweep" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).sweep.clone().filter(|sw| sw.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                let center = ar.a(id).position_at(now);
                let mut packets = vec![Scene { skills: vec![skill_event(364501, center, center, id, id, 0)], ..Default::default() }.packet()];
                for target in Self::enemies_in(ar, id, center, 288.0, now) {
                    packets.extend(Self::hit(ar, id, target, cast.power, cast.power, cast.generation, now, false));
                }
                if index == 12 {
                    packets.extend(Self::end_sweep(ar, id, now));
                } else {
                    ar.qc(id, now + 250, "star_sweep", json!([serial, index + 1]));
                }
                packets
            }
            "star_takeoff" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone().filter(|c| c.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                stm(ar, id).ready = None;
                stm(ar, id).jump = Some(cast.clone());
                ar.am(id).info.extra.insert("untargetable".into(), json!(true));
                ar.am(id).info.extra.insert("damage_immune".into(), json!(true));
                let start = ar.a(id).position_at(now);
                let dest = ar.move_destination(id, start, cast.dest);
                let speed_f = (dist(start, dest) * 2.0).max(1.0);
                let speed = pyround(speed_f).max(1);
                let sc = ar.geometry.clamp_tank_position(start);
                let dc = ar.clip_motion(sc, dest, now, false);
                let duration = (pyround(dist(sc, dc) * 1000.0 / speed_f)).max(1);
                {
                    let a = ar.am(id);
                    a.position = dc;
                    a.motion = Some((sc, dc, now, now + duration));
                    a.motion_kind = 4;
                    a.forced_until = now + duration;
                }
                ar.qc(id, now + duration, "star_land", json!(serial));
                let mut packets = ar.buff(id, 364409, now, None, Some(duration), None, false);
                packets.extend(Self::object(ar, id, 364404, start, 100, now));
                packets.extend(Self::object(ar, id, 364402, dest, 400, now));
                packets.push(Scene { moves: vec![move_event(dest, speed, 4, id)], ..Default::default() }.packet());
                for target in Self::enemies_in(ar, id, start, 144.0, now) {
                    packets.extend(Self::hit(ar, id, target, cast.power * dl("1.39"), cast.power, cast.generation, now, false));
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        break;
                    }
                    if ar.a(target).alive() {
                        packets.extend(Self::push(ar, id, target, start, now));
                    }
                }
                packets
            }
            "star_land" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).jump.clone().filter(|c| c.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                let center = ar.a(id).position_at(now);
                let mut packets = Self::end_jump(ar, id, now);
                packets.extend(Self::object(ar, id, 364408, center, 500, now));
                for target in Self::enemies_in(ar, id, center, 144.0, now) {
                    packets.extend(Self::hit(ar, id, target, cast.power * dl("1.68"), cast.power, cast.generation, now, false));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, mut dest: P, _target: u32, now: i64) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10)
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if slot != 2 && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 30000,
            10 => 8000,
            _ => 0,
        };
        let cd = now + ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, cd);
        let mut packets = Vec::new();
        if matches!(slot, 0 | 1) {
            let mult = if slot == 0 { dl("1.5") } else { dl("1.93") };
            packets.extend(ar.shoot(id, (slot_id(slot)) as i64, start, dest, now, power * mult, Shot {
                    school: School::Energy,
                    basic: slot == 0,
                    power: Some(power),
                    speed_multiplier: if slot == 0 { 1.5 } else { 1.0 },
                    ..Default::default()
                }));
        } else if slot == 2 {
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).sweep = Some(SweepCast { serial, power, generation: gen, end: now + 3000 });
            for t in SPACE_BUFFS.iter().copied().chain(std::iter::once(364308)) {
                packets.extend(ar.buff(id, t, now, None, None, None, false));
            }
            ar.qc(id, now + 250, "star_sweep", json!([serial, 1]));
        } else {
            let d0 = dist(start, dest);
            if d0 > 408.0 {
                dest = point_at(start, dest, 408.0 / d0);
            }
            let rdest = (pyround(dest.0) as f64, pyround(dest.1) as f64);
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            let was_immune = ar.a(id).info.flag("damage_immune");
            let was_untargetable = ar.a(id).info.flag("untargetable");
            stm(ar, id).ready = Some(JumpCast { serial, dest: rdest, power, generation: gen, was_immune, was_untargetable });
            ar.am(id).position = start;
            ar.am(id).motion = None;
            ar.qc(id, now + 50, "star_takeoff", json!(serial));
            packets.extend(ar.buff(id, 364403, now, None, None, None, false));
            packets.push(Scene { skills: vec![skill_event(364401, start, dest, 0, id, 1)], ..Default::default() }.packet());
            packets.extend(ar.sync_speed(id, now));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
