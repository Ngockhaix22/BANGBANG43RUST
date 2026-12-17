//! Port of `server/hades_actions.py` (independent E banks, native melee slots and a fixed fear domain).
//! kit: 10000092 Hades

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::Row;
use super::super::geometry::{dist, pyround, P};
use super::super::melee::{aimed, in_cone, prepare_displacement};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{move_event, Packet, Packets, Scene};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 367100), (1, 367201), (2, 367301), (10, 367401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct SpaceCast {
    serial: u64,
    start: P,
    power: Dec,
    generation: u32,
    target: u32,
    target_generation: u32,
}

struct Domain {
    id: u32,
    pos: P,
    generation: u32,
    target: u32,
    target_generation: u32,
    end: i64,
    escaped: bool,
}

#[derive(Default)]
struct State {
    melee: bool,
    e_banks: [i64; 2],
    ready: Option<SpaceCast>,
    vanish: Option<SpaceCast>,
    domains: HashMap<u32, Domain>,
    serial: u64,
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

pub struct Hades;

impl Hades {
    fn skill(ar: &Arena, id: u32, slot: u8, now: i64) -> u32 {
        if !st(ar, id).melee {
            return slot_id(slot);
        }
        if slot == 0 {
            let enhanced = ar.has_buff(id, 367602, now);
            let alternate = ar.has_buff(id, if enhanced { 367124 } else { 367113 }, now);
            return if enhanced {
                if alternate { 367140 } else { 367120 }
            } else if alternate {
                367130
            } else {
                367110
            };
        }
        match slot {
            1 => 367601,
            2 => 367301,
            _ => 367501,
        }
    }

    fn do_switch(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let old_idx = usize::from(st(ar, id).melee);
        let c1 = ar.a(id).cooldowns.get(&1).copied().unwrap_or(0);
        let new_melee = !st(ar, id).melee;
        let next_c1 = {
            let s = stm(ar, id);
            s.e_banks[old_idx] = c1;
            s.melee = new_melee;
            s.e_banks[usize::from(new_melee)]
        };
        ar.am(id).cooldowns.insert(1, next_c1);
        let mut packets = Vec::new();
        for t in [367401, 367402, 367403, 367404, 367504, 367113, 367124] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        let form_buffs: &[i64] = if new_melee { &[367401, 367402, 367403, 367404] } else { &[367501, 367504] };
        for &t in form_buffs {
            packets.extend(ar.b(id, t, now, None));
        }
        for t in [367405, 367406, 367407] {
            packets.extend(ar.b(id, t, now, None));
        }
        for s in [0u8, 1, 10] {
            packets.push(self.cooldown(ar, id, s, true));
        }
        packets
    }

    fn do_return(ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.ready = None;
            s.vanish = None;
        }
        {
            let extra = &mut ar.am(id).info.extra;
            extra.remove("untargetable");
            extra.remove("damage_immune");
        }
        let mut p = ar.remove_buff(id, 367303, now, false);
        p.extend(ar.sync_speed(id, now));
        p
    }

    fn domain(ar: &mut Arena, id: u32, dom_id: u32, now: i64) -> Packets {
        let Some((pos, gen, locked_t, locked_tg, end)) = st(ar, id).domains.get(&dom_id).map(|d| (d.pos, d.generation, d.target, d.target_generation, d.end)) else {
            return vec![];
        };
        let remaining = end - now;
        if remaining <= 0 {
            stm(ar, id).domains.remove(&dom_id);
            return ar.remove_object(dom_id, false);
        }
        let duration = remaining.min(300);
        let mut packets = Vec::new();
        for t in ar.enemies(id, true) {
            if !ar.has(t) {
                continue;
            }
            let tp = ar.a(t).position_at(now);
            let distance = dist(tp, pos);
            let locked = t == locked_t && ar.a(t).generation == locked_tg;
            if locked {
                if distance > 264.0 {
                    if let Some(d) = stm(ar, id).domains.get_mut(&dom_id) {
                        d.escaped = true;
                    }
                }
                if st(ar, id).domains.get(&dom_id).map_or(false, |d| d.escaped) {
                    packets.extend(ar.buff(id, 367321, now, Some(t), Some(duration), None, false));
                }
            } else if distance <= 264.0 && !ar.cc_immune(t, now, false) {
                for b in [367308, 367309, 367313] {
                    packets.extend(ar.buff(id, b, now, Some(t), Some(duration), None, false));
                }
                let (tp, stopped) = prepare_displacement(ar, t, now, true, false);
                packets.extend(stopped);
                let distance = dist(tp, pos);
                let speed = pyround(ar.a(t).stat_i("iSpeed") as f64 * 1.5);
                let direction = if distance != 0.0 { tp } else { (tp.0 + 1.0, tp.1) };
                let end_pos = aimed(pos, direction, distance + speed as f64 * remaining.min(250) as f64 / 1000.0, true);
                let elapsed = ar.set_motion(t, tp, end_pos, speed, now, 1, false);
                ar.am(t).forced_until = now + elapsed;
                let m1 = ar.a(t).motion.unwrap().1;
                packets.push(Scene { moves: vec![move_event(m1, speed, 1, t)], ..Default::default() }.packet());
            }
        }
        if ar.a(id).alive() && ar.a(id).generation == gen && dist(ar.a(id).position_at(now), pos) <= 264.0 {
            packets.extend(ar.buff(id, 367310, now, None, Some(duration), None, false));
        }
        ar.qc(id, (now + 250).min(end), "hades_domain", json!([dom_id]));
        packets
    }
}

impl Kit for Hades {
    fn bot_in_melee_form(&self, ar: &Arena, id: u32) -> bool { st(ar, id).melee }

    fn bot_basic_range(&self, ar: &Arena, id: u32, _now: i64) -> Option<f64> {
        st(ar, id).melee.then_some(168.0)
    }
    fn name(&self) -> &'static str {
        "HadesActions"
    }
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn bot_has_pending_action(&self, ar: &Arena, id: u32) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.vanish.is_some()
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_desired_range(&self, ar: &Arena, id: u32, _now: i64) -> Option<f64> {
        Some(if st(ar, id).melee { 120.0 } else { 330.0 })
    }

    fn bot_is_busy(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.vanish.is_some()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = Self::skill(ar, id, slot, ar.clock());
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        ar.cooldown_packet(id, skill, slot, end, changed)
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if !st(ar, id).melee && attrs.contains(&10) && ar.has_buff(id, 367603, now) {
            -dl("1.5")
        } else {
            Dec::ZERO
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, _now: i64) -> Packets {
        let c1 = {
            let s = stm(ar, id);
            s.melee = false;
            s.ready = None;
            s.vanish = None;
            s.e_banks[0]
        };
        {
            let a = ar.am(id);
            a.info.extra.remove("untargetable");
            a.info.extra.remove("damage_immune");
            a.cooldowns.insert(1, c1);
        }
        SLOTS.iter().map(|&(s, _)| self.cooldown(ar, id, s, true)).collect()
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.vanish.is_some()
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some()
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some() && ar.a(source).camp != ar.a(id).camp
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.vanish.is_some() { Some(0) } else { None }
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, _now: i64, _expired: bool, _existed: bool) -> Packets {
        if matches!(template, 367113 | 367124 | 367602) && ar.a(id).alive() {
            vec![self.cooldown(ar, id, 0, true)]
        } else {
            vec![]
        }
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template != 367100 {
            return vec![];
        }
        let mut packets = ar.b(id, 367102, now, Some(target));
        if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
            let c10 = ar.a(id).cooldowns.get(&10).copied().unwrap_or(0);
            ar.am(id).cooldowns.insert(10, now + pyround((c10 - now).max(0) as f64 * 0.85));
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if !ar.a(id).alive() { Self::do_return(ar, id, now) } else { vec![] }
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "hades_vanish" => {
                if st(ar, id).ready.as_ref().map(|r| r.serial) != data["cast"].as_u64() || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let start = cast.start;
                let serial = cast.serial;
                stm(ar, id).vanish = Some(cast);
                {
                    let extra = &mut ar.am(id).info.extra;
                    extra.insert("untargetable".into(), json!(true));
                    extra.insert("damage_immune".into(), json!(true));
                }
                let (ident, packet) = ar.add_object(id, 367302, start);
                ar.q(id, now + 1000, Kind::ObjectExpire(ident));
                ar.qc(id, now + 1000, "hades_arrive", json!({"cast": serial}));
                let mut packets = vec![packet];
                packets.extend(ar.b(id, 367303, now, None));
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "hades_arrive" => {
                if st(ar, id).vanish.as_ref().map(|v| v.serial) != data["cast"].as_u64() || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = st(ar, id).vanish.clone().unwrap();
                let mut packets = Self::do_return(ar, id, now);
                let tid = cast.target;
                if !ar.has(tid) || !ar.a(tid).alive() || ar.a(tid).generation != cast.target_generation {
                    return packets;
                }
                let tp = ar.a(tid).position_at(now);
                let pos = ar.blink_destination(id, cast.start, tp);
                {
                    let a = ar.am(id);
                    a.position = pos;
                    a.motion = None;
                    a.forced_until = now;
                }
                packets.push(Scene { moves: vec![move_event(pos, 0, 5, id)], ..Default::default() }.packet());
                packets.extend(ar.b(id, 367311, now, Some(tid)));
                for enemy in ar.enemies(id, true) {
                    if !ar.has(enemy) {
                        continue;
                    }
                    if dist(pos, ar.a(enemy).position_at(now)) <= 264.0 {
                        packets.extend(ar.damage(id, cast.power * dl("2.23"), now, Dmg { target: Some(enemy), school: School::Energy, ..Default::default() }).0);
                        if pk_finished(ar) {
                            return packets;
                        }
                    }
                }
                let (ident, packet) = ar.add_object(id, 367312, pos);
                packets.push(packet);
                stm(ar, id).domains.insert(
                    ident,
                    Domain { id: ident, pos, generation: cast.generation, target: cast.target, target_generation: cast.target_generation, end: now + 4000, escaped: false },
                );
                packets.extend(Self::domain(ar, id, ident, now));
                packets
            }
            "hades_domain" => Self::domain(ar, id, data[0].as_u64().unwrap_or(0) as u32, now),
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target_id: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if (slot == 0 || slot == 1) && start == dest {
            return vec![];
        }
        if slot == 2 {
            let enemies = ar.enemies(id, false);
            if !ar.has(target_id) || !enemies.contains(&target_id) || dist(start, ar.a(target_id).position_at(now)) > 480.0 || !team_visible(ar, id, target_id, now) {
                return vec![];
            }
        }
        let skill = Self::skill(ar, id, slot, now);
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 25000,
            _ => 6000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let melee = st(ar, id).melee;
        if slot == 0 && !melee {
            let mut p = ar.shoot(id, skill as i64, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() });
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, skill, start, dest, 0, 0)], ..Default::default() }.packet()];
        if slot == 10 {
            packets.extend(self.do_switch(ar, id, now));
            packets.push(self.cooldown(ar, id, 10, false));
            return packets;
        }
        if slot == 2 {
            {
                let a = ar.am(id);
                a.position = start;
                a.motion = None;
            }
            let gen = ar.a(id).generation;
            let tg = ar.a(target_id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(SpaceCast { serial: s.serial, start, power, generation: gen, target: target_id, target_generation: tg });
                s.serial
            };
            for t in [367301, 367306, 367307] {
                packets.extend(ar.b(id, t, now, Some(target_id)));
            }
            ar.qc(id, now + 10, "hades_vanish", json!({"cast": serial}));
            packets.extend(ar.sync_speed(id, now));
            packets.push(self.cooldown(ar, id, 2, false));
            return packets;
        }
        let enhanced = melee && ar.has_buff(id, 367602, now);
        let mut lost_any = false;
        for enemy in ar.enemies(id, true) {
            if !ar.has(enemy) {
                continue;
            }
            let pos = ar.a(enemy).position_at(now);
            if slot == 0 {
                if !in_cone(pos, start, dest, 168.0, 180.0) {
                    continue;
                }
                let marked = (367203..367207).any(|t| ar.has_buff(enemy, t, now) && ar.a(enemy).buff_sources.get(&t) == Some(&id));
                let raw = if marked { power * dl("1.5") } else { power };
                let ls = if enhanced { dl("1.8") } else { dl(".3") };
                let (hit, _) = ar.damage(id, raw, now, Dmg { target: Some(enemy), school: School::Energy, basic: true, lifesteal: ls, ..Default::default() });
                packets.extend(hit);
                packets.extend(ar.b(id, 367120, now, Some(enemy)));
            } else {
                if melee {
                    if dist(pos, start) > 192.0 {
                        continue;
                    }
                } else if !in_cone(pos, start, dest, 480.0, 45.0) {
                    continue;
                }
                let raw = power * dl(if melee { "1.67" } else { "1.32" });
                let (hit, lost) = ar.damage(id, raw, now, Dmg { target: Some(enemy), school: School::Energy, ..Default::default() });
                packets.extend(hit);
                lost_any = lost_any || lost;
                if !melee {
                    packets.extend(ar.buff(id, 367202, now, Some(enemy), Some(2000), None, false));
                    for t in 367203..367207 {
                        packets.extend(ar.b(id, t, now, Some(enemy)));
                    }
                }
            }
        }
        if slot == 0 {
            let template = if enhanced { 367124 } else { 367113 };
            if ar.has_buff(id, template, now) {
                packets.extend(ar.remove_buff(id, template, now, false));
            } else {
                packets.extend(ar.b(id, template, now, None));
            }
            packets.push(self.cooldown(ar, id, 0, true));
        } else {
            let c1 = ar.a(id).cooldowns.get(&1).copied().unwrap_or(0);
            stm(ar, id).e_banks[usize::from(melee)] = c1;
            if melee && lost_any {
                packets.extend(ar.b(id, 367602, now, None));
                packets.extend(ar.b(id, 367603, now, None));
                packets.push(self.cooldown(ar, id, 0, true));
            }
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
