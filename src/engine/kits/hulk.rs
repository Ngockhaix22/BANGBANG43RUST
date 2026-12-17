//! Port of `server/hulk_actions.py`.
//! kit: 10000034 Hulk

use super::super::arena::{Actor, Arena, Dmg, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec, HitResult};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 308100), (1, 308501), (2, 308601), (10, 308401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct Cast {
    serial: u64,
    dest: P,
    power: Dec,
    warning: u32,
}

#[derive(Default)]
struct State {
    ready: Option<Cast>,
    jump: Option<Cast>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Hulk;

impl Hulk {
    fn busy(ar: &Arena, id: u32) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.jump.is_some()
    }

    fn do_interrupt(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if !Self::busy(ar, id) {
            return vec![];
        }
        let cast = {
            let s = stm(ar, id);
            let c = s.ready.take().or_else(|| s.jump.take()).unwrap();
            s.jump = None;
            c
        };
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
        }
        let mut packets = vec![Packet::new(1583, W::default().u32(id).u32(308501).done())];
        packets.extend(ar.remove_object(cast.warning, false));
        packets.extend(ar.remove_buff(id, 308502, now, false));
        packets.push(Scene { moves: vec![move_event(pos, 0, 5, id)], ..Default::default() }.packet());
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn matches(c: &Option<Cast>, data: &Value) -> bool {
        c.as_ref().map(|c| c.serial) == data["cast"].as_u64()
    }
}

impl Kit for Hulk {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn name(&self) -> &'static str {
        "HulkActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(1), start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let mut b = props(slot_id(slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "hulk_regen", json!({"generation": gen}));
        let mut p = ar.b(id, 308101, now, None);
        p.extend(ar.b(id, 308102, now, None));
        p
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if attrs.contains(&21) && ar.has_buff(id, 308102, now) {
            let a = ar.a(id);
            dl(".5") * (Dec::ONE - a.hp / a.max_hp)
        } else {
            Dec::ZERO
        }
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if Self::busy(ar, id) { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        Self::busy(ar, id)
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        Self::do_interrupt(ar, id, now)
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 1, now) { Self::do_interrupt(ar, id, now) } else { vec![] }
    }

    fn on_basic_damage(&self, ar: &mut Arena, id: u32, _source: u32, _hit: &HitResult, now: i64) -> Packets {
        if !ar.a(id).alive() || !ar.has_buff(id, 308601, now) {
            return vec![];
        }
        let heal = (ar.a(id).max_hp - ar.a(id).hp) * dl(".03");
        let mut packets = ar.restore_hp(id, heal, now);
        for slot in [1u8, 10] {
            let c = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
            ar.am(id).cooldowns.insert(slot, now + pyround(((c - now).max(0)) as f64 * 0.9));
            packets.push(self.cooldown(ar, id, slot, false));
        }
        packets.extend(ar.b(id, 308631, now, None));
        packets.extend(ar.b(id, 308641, now, None));
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "hulk_regen" => {
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 3000, kind, data.clone());
                let heal = ar.a(id).max_hp * dl(".06");
                ar.restore_hp(id, heal, now)
            }
            "hulk_rage_heal" => {
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) || data["version"].as_i64() != ar.a(id).buff_versions.get(&308601).copied() {
                    return vec![];
                }
                let heal = ar.a(id).max_hp * dl(".03");
                ar.restore_hp(id, heal, now)
            }
            "hulk_jump" => {
                if !Self::matches(&st(ar, id).ready, data) || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                stm(ar, id).jump = Some(cast.clone());
                let start = ar.a(id).position_at(now);
                let dest = ar.move_destination(id, start, cast.dest);
                let speed = pyround(dist(start, dest) * 2.0).max(1);
                let duration = ar.set_motion(id, start, dest, speed, now, 4, false);
                ar.am(id).forced_until = now + duration;
                ar.qc(id, now + duration, "hulk_land", json!({"cast": cast.serial}));
                let end = ar.a(id).motion.unwrap().1;
                let mut packets = vec![Scene { moves: vec![move_event(end, speed, 4, id)], skills: vec![ar.skill_ev(id, 308501, start, end, 0, 0)], ..Default::default() }.packet()];
                packets.extend(ar.buff(id, 308502, now, None, Some(duration), None, false));
                packets
            }
            "hulk_land" => {
                if !Self::matches(&st(ar, id).jump, data) || !ar.a(id).alive() {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let cast = stm(ar, id).jump.take().unwrap();
                {
                    let a = ar.am(id);
                    a.position = pos;
                    a.motion = None;
                    a.forced_until = now;
                }
                let mut packets = ar.remove_object(cast.warning, false);
                let (ident, packet) = ar.add_object(id, 308522, pos);
                packets.push(packet);
                ar.q(id, now + 416, Kind::ObjectExpire(ident));
                let camp = ar.a(id).camp;
                for t in ar.ids() {
                    if !ar.has(t) {
                        continue;
                    }
                    if ar.a(t).alive() && ar.a(t).camp != camp && dist(pos, ar.a(t).position_at(now)) <= 168.0 {
                        packets.extend(ar.damage(id, cast.power * dl("1.55"), now, Dmg::to(t)).0);
                        packets.extend(ar.b(id, 308512, now, Some(t)));
                    }
                }
                packets.extend(ar.remove_buff(id, 308502, now, false));
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if (slot == 0 || slot == 1) && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 10000,
            2 => 25000,
            _ => 6000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut p = ar.shoot(id, 308100, start, dest, now, power, Shot::physical_basic());
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 1 {
            let distance = dist(start, dest);
            let dest = ar.move_destination(id, start, point_at(start, dest, (408.0 / distance).min(1.0)));
            let (ident, packet) = ar.add_object(id, 308521, dest);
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
                s.ready = Some(Cast { serial: s.serial, dest, power, warning: ident });
                s.serial
            };
            ar.qc(id, now + 100, "hulk_jump", json!({"cast": serial}));
            packets.push(packet);
            packets.push(Scene { skills: vec![ar.skill_ev(id, 308501, start, dest, 0, 1)], ..Default::default() }.packet());
            packets.extend(ar.sync_speed(id, now));
            packets.extend(handoff);
            return packets;
        }
        packets.push(Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, start, id, 0)], ..Default::default() }.packet());
        if slot == 2 {
            let version = ar.a(id).buff_versions.get(&308601).copied().unwrap_or(0) + 1;
            let gen = ar.a(id).generation;
            for offset in (1000..=8000).step_by(1000) {
                ar.qc(id, now + offset, "hulk_rage_heal", json!({"generation": gen, "version": version}));
            }
            for t in [308601, 308602, 308603, 308604] {
                packets.extend(ar.b(id, t, now, None));
            }
        } else {
            let camp = ar.a(id).camp;
            for t in ar.ids() {
                if !ar.has(t) {
                    continue;
                }
                if ar.a(t).alive() && ar.a(t).camp != camp && dist(start, ar.a(t).position_at(now)) <= 192.0 {
                    packets.extend(ar.damage(id, power * dl("1.63"), now, Dmg::to(t)).0);
                    packets.extend(ar.b(id, 308402, now, Some(t)));
                    packets.extend(ar.b(id, 308403, now, Some(t)));
                }
            }
        }
        packets
    }
}
