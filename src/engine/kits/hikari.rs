//! Port of `server/hikari_actions.py`.
//! kit: 10000107 Hikari

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 382100), (1, 382201), (2, 382301), (10, 382401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct TempleCast {
    serial: u64,
    generation: u32,
    max_hp: Dec,
}

struct State {
    serial: u64,
    e_count: i64,
    e_next_charge: i64,
    ready: Option<TempleCast>,
    temple: Option<TempleCast>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            e_count: 2,
            e_next_charge: 0,
            ready: None,
            temple: None,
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

pub struct Hikari;

impl Hikari {
    fn near(ar: &Arena, id: u32, center: P, radius: f64, now: i64, allied: bool) -> Vec<u32> {
        let my_camp = ar.a(id).camp;
        ar.actors
            .values()
            .filter(|a| {
                a.alive()
                    && ((a.camp == my_camp) == allied)
                    && (allied || ar.is_area_targetable(a.id))
                    && dist(center, a.position_at(now)) <= radius
            })
            .map(|a| a.id)
            .collect()
    }

    fn inspire(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.b(id, 382122, now, None);
        packets.extend(ar.b(id, 382123, now, None));
        let pos = ar.a(id).position_at(now);
        for tid in Self::near(ar, id, pos, 432.0, now, true) {
            packets.extend(ar.b(id, 382121, now, Some(tid)));
        }
        packets
    }

    fn mark(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for t in [382111, 382112, 382113] {
            packets.extend(ar.b(id, t, now, Some(target)));
        }
        packets
    }

    fn impact(ar: &mut Arena, id: u32, target: u32, power: Dec, ratio: Dec, now: i64) -> Packets {
        let missing = ar.a(target).max_hp - ar.a(target).hp;
        let (mut packets, mut lost) = ar.damage(
            id,
            power,
            now,
            Dmg {
                target: Some(target),
                school: School::Energy,
                ..Default::default()
            },
        );
        if ar.a(target).alive() && ratio != Dec::ZERO {
            let (more, extra) = ar.damage(
                id,
                missing * ratio,
                now,
                Dmg {
                    target: Some(target),
                    school: School::True,
                    ..Default::default()
                },
            );
            packets.extend(more);
            lost = lost || extra;
        }
        if lost {
            packets.extend(Self::mark(ar, id, target, now));
        }
        packets
    }

    fn object(ar: &mut Arena, id: u32, template: u32, pos: P, lifetime: i64, now: i64) -> Packets {
        let (ident, pkt) = ar.add_object(id, template, pos);
        ar.q(id, now + lifetime, Kind::ObjectExpire(ident));
        vec![pkt]
    }

    fn end_temple(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if stm(ar, id).temple.take().is_none() {
            return vec![];
        }
        let cd = ar.skill_cooldown(id, 30000, Some(2));
        ar.am(id).cooldowns.insert(2, now + cd);
        let mut packets = Vec::new();
        for t in [382301, 382302, 382303, 382304] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.extend(ar.b(id, 382331, now, None));
        packets.push(Hikari.cooldown(ar, id, 2, false));
        packets
    }

    fn pull(ar: &mut Arena, id: u32, target: u32, center: P, now: i64) -> Packets {
        let current = ar.a(target).position_at(now);
        if current == center || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let start = ar.stop_position(target, now, None);
        let distance = dist(start, center);
        let dest = if distance > 0.0 {
            point_at(start, center, (120.0 / distance).min(1.0))
        } else {
            start
        };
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
        let duration = ar.set_motion(target, start, dest, 360, now, 1, false);
        ar.am(target).forced_until = now + duration;
        let mdest = ar.a(target).motion.map(|m| m.1).unwrap_or(dest);
        packets.push(
            Scene {
                moves: vec![move_event(mdest, 360, 1, target)],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn pulse(ar: &mut Arena, id: u32, cast: &TempleCast, index: i64, now: i64) -> Packets {
        let center = ar.a(id).position_at(now);
        let mut packets = Vec::new();
        let ratio = if index == 1 { dl(".1") } else { dl(".05") };
        for tid in Self::near(ar, id, center, 432.0, now, true) {
            packets.extend(ar.cleanse(tid, now));
            packets.extend(ar.b(id, 382121, now, Some(tid)));
            packets.extend(ar.restore_hp(tid, cast.max_hp * ratio, now));
        }
        for tid in Self::near(ar, id, center, 432.0, now, false) {
            let missing = ar.a(tid).max_hp - ar.a(tid).hp;
            let (more, lost) = ar.damage(
                id,
                missing * ratio,
                now,
                Dmg {
                    target: Some(tid),
                    school: School::True,
                    ..Default::default()
                },
            );
            packets.extend(more);
            if ar.pk_finished() {
                return packets;
            }
            if lost {
                packets.extend(Self::mark(ar, id, tid, now));
            }
            for t in [382605, 382606, 382607, 382608] {
                packets.extend(ar.b(id, t, now, Some(tid)));
            }
            if ar.a(tid).alive() {
                packets.extend(Self::pull(ar, id, tid, center, now));
            }
        }
        packets
    }
}

impl Kit for Hikari {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn name(&self) -> &'static str {
        "HikariActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let end = if slot == 2 && s.temple.is_some() {
            0
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64
        };
        let body = props(
            slot_id(slot),
            slot,
            if slot == 1 { s.e_count as i8 } else { -1 },
            end,
            if slot == 1 { s.e_next_charge.max(0) as u64 } else { 0 },
        );
        Packet::new(1572, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.b(id, 382101, now, None);
        packets.extend(ar.b(id, 382102, now, None));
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
        if stm(ar, id).ready.take().is_some() {
            let cd = ar.skill_cooldown(id, 8000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
            packets.push(Packet::new(1583, W::default().u32(id).u32(382301).done()));
            packets.push(self.cooldown(ar, id, 2, false));
            packets.extend(ar.remove_buff(id, 382322, now, false));
        }
        if !ar.a(id).alive() && st(ar, id).temple.is_some() {
            packets.extend(Self::end_temple(ar, id, now));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 2, now) {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let add = ar.skill_cooldown(id, 6000, None);
            let s = stm(ar, id);
            s.e_count = (s.e_count + 1).min(2);
            s.e_next_charge = if s.e_count < 2 {
                s.e_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 382100 {
            return None;
        }
        let span = (f.finish - f.begin).max(1) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let my_camp = ar.a(id).camp;
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for tid in ar.ids() {
            let a = ar.a(tid);
            if a.alive() && a.camp != my_camp && !ar.is_untargetable(tid) {
                if let Some(hit) = ar.actor_contact(start, end, tid, f.previous, now, 72.0) {
                    contacts.push((hit, tid));
                }
            }
        }
        if !contacts.is_empty() {
            contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let (hit, ident) = contacts[0];
            if ar.projectile_blocked(id, ident, now) {
                return Some(vec![expired(f.id)]);
            }
            let p = point_at(start, end, hit);
            let center = (pyround(p.0) as f64, pyround(p.1) as f64);
            let mut packets = Self::object(ar, id, 382201, center, 380, now);
            for tid in Self::near(ar, id, center, 168.0, now, false) {
                packets.extend(Self::impact(ar, id, tid, f.power, dl(".05"), now));
                packets.extend(ar.b(id, 382213, now, Some(tid)));
                packets.extend(ar.b(id, 382214, now, Some(tid)));
            }
            packets.push(blown(f.id));
            return Some(packets);
        }
        if now >= f.finish {
            return Some(vec![expired(f.id)]);
        }
        f.previous = now;
        ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
        Some(vec![])
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "hikari_eye" => {
                let pos = (
                    data[0].as_f64().unwrap_or(0.0),
                    data[1].as_f64().unwrap_or(0.0),
                );
                let power = super::super::num::ds(data[2].as_str().unwrap_or("0"));
                let mut packets = Self::object(ar, id, 382402, pos, 550, now);
                for tid in Self::near(ar, id, pos, 168.0, now, false) {
                    packets.extend(Self::impact(ar, id, tid, power, Dec::ZERO, now));
                    packets.extend(ar.b(id, 382412, now, Some(tid)));
                    if ar.a(tid).alive() && ar.has_buff(tid, 382412, now) {
                        let tgen = ar.a(tid).generation;
                        let ver = ar.a(tid).buff_versions.get(&382412).copied().unwrap_or(0);
                        for index in 1..=3 {
                            ar.qc(
                                id,
                                now + 1500 * index,
                                "hikari_eye_tick",
                                json!([tid, tgen, ver]),
                            );
                        }
                    }
                }
                packets
            }
            "hikari_eye_tick" => {
                let tid = data[0].as_u64().unwrap_or(0) as u32;
                let tgen = data[1].as_u64().unwrap_or(0) as u32;
                let ver = data[2].as_i64().unwrap_or(0);
                if !ar.has(tid)
                    || !ar.a(tid).alive()
                    || ar.a(tid).generation != tgen
                    || !ar.has_buff(tid, 382412, now)
                    || ar.a(tid).buff_versions.get(&382412).copied() != Some(ver)
                {
                    return vec![];
                }
                let missing = ar.a(tid).max_hp - ar.a(tid).hp;
                let (mut packets, lost) = ar.damage(
                    id,
                    missing * dl(".05"),
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::True,
                        periodic: true,
                        ..Default::default()
                    },
                );
                if lost {
                    packets.extend(Self::mark(ar, id, tid, now));
                }
                packets.extend(ar.b(id, 382422, now, Some(tid)));
                packets
            }
            "hikari_ready" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                if ar.skill_sealed(id, 2, now) {
                    return self.interrupt(ar, id, now, false);
                }
                {
                    let s = stm(ar, id);
                    s.ready = None;
                    s.temple = Some(cast.clone());
                }
                let mut packets = ar.sync_speed(id, now);
                let pos = ar.a(id).position_at(now);
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 382301, pos, pos, id, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                for t in [382301, 382302, 382303, 382304] {
                    packets.extend(ar.b(id, t, now, None));
                }
                packets.extend(Self::pulse(ar, id, &cast, 1, now));
                if ar.pk_finished() {
                    return packets;
                }
                ar.qc(id, now + 1500, "hikari_pulse", json!([cast.serial, 2]));
                packets
            }
            "hikari_pulse" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).temple.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                let mut packets = Self::pulse(ar, id, &cast, index, now);
                if ar.pk_finished() {
                    return packets;
                }
                if index == 3 {
                    packets.extend(Self::end_temple(ar, id, now));
                } else {
                    ar.qc(id, now + 1500, "hikari_pulse", json!([cast.serial, index + 1]));
                }
                packets
            }
            _ => vec![],
        }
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
            || (slot == 1 && st(ar, id).e_count <= 0)
            || (slot == 2 && st(ar, id).temple.is_some())
        {
            return vec![];
        }
        if slot != 2 && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 3000,
            2 => 30000,
            10 => 8000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = if slot != 0 {
            Self::inspire(ar, id, now)
        } else {
            vec![]
        };
        let mut handoff = Vec::new();
        if slot == 0 || slot == 1 {
            if slot == 1 {
                let add = ar.skill_cooldown(id, 6000, None);
                let s = stm(ar, id);
                s.e_count -= 1;
                if s.e_next_charge == 0 {
                    s.e_next_charge = now + add;
                }
            }
            packets.extend(ar.shoot(
                id,
                slot_id(slot) as i64,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Energy,
                    basic: slot == 0,
                    power: Some(power),
                    through_walls: slot == 1,
                    ..Default::default()
                },
            ));
        } else if slot == 10 {
            let mut dpos = dest;
            let dlen = dist(start, dpos);
            if dlen > 600.0 {
                let p = point_at(start, dpos, 600.0 / dlen);
                dpos = (pyround(p.0) as f64, pyround(p.1) as f64);
            }
            packets.extend(Self::object(ar, id, 382401, dpos, 750, now));
            ar.qc(
                id,
                now + 750,
                "hikari_eye",
                json!([dpos.0, dpos.1, power.to_string()]),
            );
        } else {
            let (body, h) = prepare_displacement(ar, id, now, false, false);
            let body = if h.is_empty() { start } else { body };
            handoff = h;
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            let max_hp = ar.a(id).max_hp;
            stm(ar, id).ready = Some(TempleCast {
                serial,
                generation: gen,
                max_hp,
            });
            {
                let a = ar.am(id);
                a.position = body;
                a.motion = None;
            }
            for tid in Self::near(ar, id, start, 432.0, now, false) {
                packets.extend(ar.b(id, 382321, now, Some(tid)));
            }
            packets.extend(ar.b(id, 382322, now, None));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 382301, start, start, id, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(ar.sync_speed(id, now));
            ar.qc(id, now + 1000, "hikari_ready", json!(serial));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(handoff);
        packets
    }
}
