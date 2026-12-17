//! Port of `server/wukong_actions.py` (one empowered sweep per cast and one reactive shield per E).
//! kit: 10000036 Wukong

use super::super::arena::{Actor, Arena, Dmg, Kind, Shot};
use super::super::data::Row;
use super::super::geometry::{dist, pyround, P};
use super::super::melee::{aimed, in_cone, prepare_displacement};
use super::super::num::{dl, Dec, HitResult};
use super::super::protocol::{move_event, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 310100), (1, 310201), (2, 310301), (10, 310401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    slot: u8,
    skill: u32,
    dest: P,
    power: Dec,
}

struct Vanish {
    serial: u64,
    dest: P,
    power: Dec,
    objects: Vec<u32>,
}

#[derive(Default)]
struct State {
    ready: Option<Ready>,
    vanish: Option<Vanish>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Wukong;

impl Wukong {
    fn empower(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut p = ar.b(id, 310111, now, None);
        p.extend(ar.b(id, 310112, now, None));
        p.push(self.cooldown(ar, id, 0, true));
        p
    }

    fn stop_packets(ar: &Arena, id: u32, packets: Packets, position: P) -> Packets {
        let stop = stop_move(ar.scene_id, id, position);
        let mut attrs = Vec::new();
        let mut rest = Vec::new();
        for p in packets {
            if p.mid == 1560 {
                attrs.push(p);
            } else if !(p.mid == stop.mid && p.body == stop.body) {
                rest.push(p);
            }
        }
        rest.push(stop);
        rest.extend(attrs);
        rest
    }
}

impl Kit for Wukong {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn bot_has_pending_action(&self, ar: &Arena, id: u32) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.vanish.is_some()
    }
    fn name(&self) -> &'static str {
        "WukongActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, r.skill, start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 && ar.has_buff(id, 310111, ar.clock()) { 310121 } else { slot_id(slot) };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        ar.cooldown_packet(id, skill, slot, end, changed)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut p = ar.b(id, 310101, now, None);
        p.push(self.cooldown(ar, id, 0, true));
        p
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, now: i64, _expired: bool, _existed: bool) -> Packets {
        if template == 310111 {
            let mut p = ar.remove_buff(id, 310112, now, false);
            p.push(self.cooldown(ar, id, 0, true));
            p
        } else {
            vec![]
        }
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.vanish.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.vanish.is_some()
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some() && ar.a(source).camp != ar.a(id).camp
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some()
    }

    fn on_skill_damage(&self, ar: &mut Arena, id: u32, _source: u32, hit: &HitResult, now: i64) -> Packets {
        if !ar.a(id).alive() || hit.potential <= Dec::ZERO || !ar.has_buff(id, 310204, now) {
            return vec![];
        }
        let mut packets = ar.remove_buff(id, 310204, now, false);
        for slot in [1u8, 10] {
            let c = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
            ar.am(id).cooldowns.insert(slot, now + pyround((c - now).max(0) as f64 * 0.75));
            packets.push(self.cooldown(ar, id, slot, false));
        }
        let amount = ar.a(id).max_hp * dl(".25");
        packets.extend(ar.add_shield(id, 310223, amount, now, None, None));
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(r) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(r.skill).done()));
        }
        if !ar.a(id).alive() {
            if let Some(v) = stm(ar, id).vanish.take() {
                for ident in v.objects {
                    packets.extend(ar.remove_object(ident, false));
                }
                let extra = &mut ar.am(id).info.extra;
                extra.remove("untargetable");
                extra.remove("damage_immune");
            }
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if let Some(slot) = st(ar, id).ready.as_ref().map(|r| r.slot) {
            if ar.skill_sealed(id, slot, now) {
                return self.interrupt(ar, id, now, false);
            }
        }
        vec![]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "wukong_hit" => {
                let ok = st(ar, id).ready.as_ref().map(|r| r.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let start = ar.a(id).position_at(now);
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, cast.skill, start, cast.dest, 0, 0)], ..Default::default() }.packet()];
                for t in ar.enemies(id, true) {
                    if !ar.has(t) {
                        continue;
                    }
                    let tp = ar.a(t).position_at(now);
                    let inside = if cast.slot == 0 { in_cone(tp, start, cast.dest, 192.0, 180.0) } else { dist(start, tp) <= 216.0 };
                    if inside {
                        let raw = cast.power * if cast.slot == 0 { dl("2") } else { dl("1.77") };
                        let lifesteal = if cast.slot == 0 { dl(".25") } else { Dec::ZERO };
                        packets.extend(ar.damage(id, raw, now, Dmg { target: Some(t), basic: cast.slot == 0, lifesteal, ..Default::default() }).0);
                        packets.extend(ar.b(id, if cast.slot == 0 { 310122 } else { 310402 }, now, Some(t)));
                        if cast.slot == 0 {
                            packets.extend(ar.b(id, 310123, now, Some(t)));
                        }
                    }
                }
                if cast.slot == 10 {
                    packets.extend(self.empower(ar, id, now));
                }
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "wukong_land" => {
                let ok = st(ar, id).vanish.as_ref().map(|v| v.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).vanish.take().unwrap();
                {
                    let extra = &mut ar.am(id).info.extra;
                    extra.remove("untargetable");
                    extra.remove("damage_immune");
                }
                let mut packets = ar.remove_buff(id, 310302, now, false);
                for t in ar.enemies(id, true) {
                    if !ar.has(t) {
                        continue;
                    }
                    if dist(cast.dest, ar.a(t).position_at(now)) <= 192.0 {
                        packets.extend(ar.damage(id, cast.power * dl("4.87"), now, Dmg::to(t)).0);
                        packets.extend(ar.b(id, 310312, now, Some(t)));
                    }
                }
                packets.extend(self.empower(ar, id, now));
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, mut start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if matches!(slot, 0 | 1 | 2) && (start == dest || !ar.geometry.inside(dest)) {
            return vec![];
        }
        let cancelled_e = ar.has_buff(id, 310211, now) && ar.a(id).motion.is_some();
        let mut packets = Vec::new();
        if cancelled_e {
            let m0 = ar.a(id).motion.unwrap().0;
            let cur = ar.a(id).position_at(now);
            start = ar.move_destination(id, m0, cur);
            {
                let a = ar.am(id);
                a.position = start;
                a.motion = None;
                a.forced_until = 0;
            }
            packets.extend(ar.remove_buff(id, 310211, now, false));
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 20000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        packets.push(self.cooldown(ar, id, slot, false));
        if slot == 0 && !ar.has_buff(id, 310111, now) {
            if cancelled_e {
                packets = Self::stop_packets(ar, id, packets, start);
            }
            packets.extend(ar.shoot(id, 310100, start, dest, now, power, Shot::physical_basic()));
            return packets;
        }
        if slot == 0 || slot == 10 {
            let skill = if slot == 0 { 310121 } else { 310401 };
            if slot == 0 {
                packets.extend(ar.remove_buff(id, 310111, now, false));
            }
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if !stopped.is_empty() { body } else { start };
            {
                let a = ar.am(id);
                a.position = body;
                a.motion = None;
            }
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(Ready { serial: s.serial, slot, skill, dest, power });
                s.serial
            };
            ar.qc(id, now + if slot == 0 { 10 } else { 100 }, "wukong_hit", json!({"cast": serial}));
            packets.push(Scene { skills: vec![ar.skill_ev(id, skill, start, dest, 0, 1)], ..Default::default() }.packet());
            packets.extend(ar.sync_speed(id, now));
            return Self::stop_packets(ar, id, packets, body);
        }
        if slot == 1 {
            let intended = aimed(start, dest, 384.0, true);
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if !stopped.is_empty() { body } else { start };
            let duration = ar.set_motion(id, body, intended, 960, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let m1 = ar.a(id).motion.unwrap().1;
            let movement = Scene { skills: vec![ar.skill_ev(id, 310201, start, m1, 0, 0)], moves: vec![move_event(m1, 960, 3, id)], ..Default::default() }.packet();
            let has_stopped = !stopped.is_empty();
            if !has_stopped {
                packets.push(movement.clone());
            }
            for t in [310202, 310203, 310204, 310211] {
                let dur = if t == 310211 { Some(duration) } else { None };
                packets.extend(ar.buff(id, t, now, None, dur, None, false));
            }
            packets.extend(self.empower(ar, id, now));
            if has_stopped {
                packets.extend(stopped);
                packets.push(movement);
            }
            return packets;
        }
        let dest = ar.blink_destination(id, start, aimed(start, dest, 264.0, false));
        {
            let a = ar.am(id);
            a.position = dest;
            a.motion = None;
            a.info.extra.insert("untargetable".into(), json!(true));
            a.info.extra.insert("damage_immune".into(), json!(true));
        }
        let mut objects = Vec::new();
        for (template, pos, life) in [(310302, start, 360), (310304, dest, 700), (310305, dest, 1350)] {
            let (ident, packet) = ar.add_object(id, template, pos);
            packets.push(packet);
            objects.push(ident);
            ar.q(id, now + life, Kind::ObjectExpire(ident));
        }
        let serial = {
            let s = stm(ar, id);
            s.serial += 1;
            s.vanish = Some(Vanish { serial: s.serial, dest, power, objects });
            s.serial
        };
        ar.qc(id, now + 700, "wukong_land", json!({"cast": serial}));
        packets.extend(ar.b(id, 310302, now, None));
        packets.extend(ar.sync_speed(id, now));
        Self::stop_packets(ar, id, packets, dest)
    }
}
