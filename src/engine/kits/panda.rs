//! Port of `server/panda_actions.py`.
//! kit: 10000003 Panda

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec, HitResult, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::{skill_row, Kit};
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashSet;

const SLOTS: [(u8, u32); 4] = [(0, 301100), (1, 301201), (2, 301301), (10, 301401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct ReadyCast {
    serial: u64,
    slot: u8,
    power: Dec,
    generation: u32,
    target: u32,
    target_generation: u32,
}

struct AuraCast {
    serial: u64,
    power: Dec,
    end: i64,
}

struct RollState {
    serial: u64,
    start: P,
    dest: P,
    began: i64,
    previous: i64,
    duration: i64,
    hit: HashSet<u32>,
    power: Dec,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    aura: Option<AuraCast>,
    roll: Option<RollState>,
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

pub struct Panda;

impl Panda {
    fn cleanse_panda(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for (template, _) in ar.owner_buffs(id) {
            if let Some(row) = buff(template) {
                let eff = row.i("nEffectType");
                if row.s("iAspect") == "-1" || eff == 30 || eff == 36 {
                    packets.extend(ar.remove_buff(id, template, now, false));
                }
            }
        }
        packets
    }

    fn targets(ar: &Arena, id: u32, now: i64, radius: Option<f64>) -> Vec<u32> {
        let start = ar.a(id).position_at(now);
        let camp = ar.a(id).camp;
        ar.ids()
            .into_iter()
            .filter(|&tid| {
                let a = ar.a(tid);
                a.camp != camp
                    && a.alive()
                    && ar.is_area_targetable(tid)
                    && radius.map_or(true, |r| dist(start, a.position_at(now)) <= r)
            })
            .collect()
    }

    fn space_target(ar: &Arena, id: u32, ident: u32, now: i64) -> Option<u32> {
        if !ar.has(ident) {
            return None;
        }
        let target = ar.a(ident);
        if target.camp == ar.a(id).camp || !target.alive() || ar.is_untargetable(ident) {
            return None;
        }
        let types = ar.buff_types(ident, now);
        if types.contains(&26) && !types.contains(&32) {
            return None;
        }
        let range = skill_row(301301).map(|r| r.i("iRange") as f64).unwrap_or(0.0);
        if dist(ar.a(id).position_at(now), target.position_at(now)) > range {
            return None;
        }
        Some(ident)
    }

    fn pull(ar: &mut Arena, id: u32, tid: u32, now: i64) -> Packets {
        let start = ar.a(id).position_at(now);
        let current = ar.a(tid).position_at(now);
        if !ar.a(tid).alive() || ar.cc_immune(tid, now, false) || dist(start, current) <= 72.0 {
            return vec![];
        }
        let origin = ar.stop_position(tid, now, None);
        let distance = dist(start, origin);
        let mut dest = if distance > 72.0 {
            point_at(start, origin, 72.0 / distance)
        } else {
            origin
        };
        if let Some(wall) = ar
            .geometry
            .wall_contact(origin, dest, TANK_CONTACT_RADIUS, &[], false)
        {
            dest = point_at(origin, dest, (wall - 0.001).max(0.0));
        }
        let final_dest = ar.move_destination(tid, origin, dest);
        {
            let a = ar.am(tid);
            a.position = final_dest;
            a.motion = None;
        }
        let tk = ar.a(tid).kit;
        let mut packets = tk.interrupt(ar, tid, now, false);
        packets.push(
            Scene {
                moves: vec![move_event(final_dest, 0, 5, tid)],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }
}

impl Kit for Panda {
    fn name(&self) -> &'static str {
        "PandaActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_has_aura(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).aura.is_some()
    }

    fn bot_is_rolling(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).roll.is_some()
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let mut b = props(slot_id(slot), slot, -1, end, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        let alive = ar.a(id).alive();
        let cancel_slot = st(ar, id)
            .ready
            .as_ref()
            .filter(|r| r.slot != 1 || !alive)
            .map(|r| r.slot);
        if let Some(slot) = cancel_slot {
            stm(ar, id).ready = None;
            packets.push(Packet::new(1583, W::default().u32(id).u32(slot_id(slot)).done()));
            if slot == 2 {
                let cd = ar.skill_cooldown(id, 20000, Some(2));
                ar.am(id).cooldowns.insert(2, now + cd);
                packets.push(self.cooldown(ar, id, 2, false));
            }
        }
        if st(ar, id).roll.is_some() {
            stm(ar, id).roll = None;
            ar.am(id).forced_until = now;
            packets.extend(ar.remove_buff(id, 301403, now, false));
        }
        if !ar.a(id).alive() && st(ar, id).aura.is_some() {
            stm(ar, id).aura = None;
            let cd = ar.skill_cooldown(id, 20000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
            packets.push(self.cooldown(ar, id, 2, false));
        }
        packets
    }

    fn on_death(&self, ar: &mut Arena, id: u32) {
        let s = stm(ar, id);
        s.ready = None;
        s.aura = None;
        s.roll = None;
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, _target: u32, now: i64) -> Packets {
        if f.template == 301100
            && ar.a(id).alive()
            && f.source_generation == ar.a(id).generation
        {
            let amt = ar.a(id).max_hp * dl(".01");
            return ar.restore_hp(id, amt, now);
        }
        vec![]
    }

    fn on_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        source: u32,
        hit: &HitResult,
        now: i64,
        school: School,
        reflected: bool,
        attacker_ap: Dec,
    ) -> Packets {
        let aura_active = st(ar, id).aura.as_ref().map_or(false, |a| now < a.end);
        if !ar.a(id).alive()
            || !aura_active
            || school != School::Energy
            || reflected
            || hit.potential <= Dec::ZERO
            || !ar.has(source)
            || !ar.a(source).alive()
        {
            return vec![];
        }
        let start = ar.a(id).position_at(now);
        let dest = ar.a(source).position_at(now);
        ar.shoot(
            id,
            301331,
            start,
            dest,
            now,
            attacker_ap * dl(".5"),
            Shot {
                school: School::Physical,
                target: Some(source),
                reflected: true,
                lifesteal: Dec::ONE,
                ..Default::default()
            },
        )
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "prepared" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let matches = st(ar, id).ready.as_ref().map_or(false, |r| {
                r.serial == serial && ar.a(id).alive() && r.generation == ar.a(id).generation
            });
            if !matches {
                return vec![];
            }
            let cast = stm(ar, id).ready.take().unwrap();
            let start = ar.a(id).position_at(now);
            if cast.slot == 1 {
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 301201, start, start, id, 0)],
                    ..Default::default()
                }
                .packet()];
                packets.extend(Self::cleanse_panda(ar, id, now));
                let shield_amt = ar.a(id).max_hp * dl(".15");
                packets.extend(ar.add_shield(id, 301201, shield_amt, now, None, None));
                for tid in Self::targets(ar, id, now, Some(192.0)) {
                    packets.extend(Self::pull(ar, id, tid, now));
                    packets.extend(ar.b(id, 301204, now, Some(tid)));
                    packets.extend(ar.damage(id, cast.power * dl("1.57"), now, Dmg::to(tid)).0);
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        break;
                    }
                }
                return packets;
            }
            let target = Self::space_target(ar, id, cast.target, now);
            if target.is_none() || ar.a(cast.target).generation != cast.target_generation {
                let cd = ar.skill_cooldown(id, 20000, Some(2));
                ar.am(id).cooldowns.insert(2, now + cd);
                return vec![
                    Packet::new(1583, W::default().u32(id).u32(301301).done()),
                    self.cooldown(ar, id, 2, false),
                ];
            }
            let tid = target.unwrap();
            let dest = ar.move_destination(id, start, ar.a(tid).position_at(now));
            {
                let a = ar.am(id);
                a.position = dest;
                a.motion = None;
            }
            stm(ar, id).aura = Some(AuraCast {
                serial: cast.serial,
                power: cast.power,
                end: now + 5000,
            });
            let mut packets = vec![Scene {
                moves: vec![move_event(dest, 0, 5, id)],
                skills: vec![ar.skill_ev(id, 301301, start, dest, tid, 0)],
                ..Default::default()
            }
            .packet()];
            for tpl in [301303, 301305, 301306] {
                packets.extend(ar.b(id, tpl, now, None));
            }
            packets.extend(
                ar.damage(
                    id,
                    cast.power * dl("2.33"),
                    now,
                    Dmg {
                        target: Some(tid),
                        lifesteal: Dec::ONE,
                        ..Default::default()
                    },
                )
                .0,
            );
            packets.extend(ar.b(id, 301302, now, Some(tid)));
            for offset in (250..=5000).step_by(250) {
                ar.qc(id, now + offset, "aura_tick", json!({"cast": cast.serial}));
            }
            ar.qc(id, now + 5000, "aura_end", json!({"cast": cast.serial}));
            return packets;
        }
        if kind == "aura_tick" || kind == "aura_end" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let power = match st(ar, id).aura.as_ref() {
                Some(a) if a.serial == serial && ar.a(id).alive() => a.power,
                _ => return vec![],
            };
            if kind == "aura_end" {
                stm(ar, id).aura = None;
                let cd = ar.skill_cooldown(id, 20000, Some(2));
                ar.am(id).cooldowns.insert(2, now + cd);
                return vec![self.cooldown(ar, id, 2, false)];
            }
            let mut packets = Vec::new();
            for tid in Self::targets(ar, id, now, Some(192.0)) {
                packets.extend(
                    ar.damage(
                        id,
                        power * dl(".25"),
                        now,
                        Dmg {
                            target: Some(tid),
                            lifesteal: Dec::ONE,
                            ..Default::default()
                        },
                    )
                    .0,
                );
                packets.extend(ar.b(id, 301312, now, Some(tid)));
            }
            return packets;
        }
        if kind == "roll_tick" {
            let serial = data["roll"].as_u64().unwrap_or(0);
            let (r_start, r_dest, began, prev, duration, power) = match st(ar, id).roll.as_ref() {
                Some(r) if r.serial == serial && ar.a(id).alive() => {
                    (r.start, r.dest, r.began, r.previous, r.duration, r.power)
                }
                _ => return vec![],
            };
            let start = point_at(r_start, r_dest, (prev - began) as f64 / duration as f64);
            let end = ar.a(id).position_at(now);
            let mut packets = Vec::new();
            for tid in Self::targets(ar, id, now, None) {
                if st(ar, id).roll.as_ref().map_or(true, |r| r.hit.contains(&tid)) {
                    continue;
                }
                if ar
                    .actor_contact(start, end, tid, prev, now, TANK_CONTACT_RADIUS)
                    .is_some()
                {
                    if let Some(r) = stm(ar, id).roll.as_mut() {
                        r.hit.insert(tid);
                    }
                    packets.extend(ar.b(id, 301411, now, Some(tid)));
                    packets.extend(ar.b(id, 301412, now, Some(tid)));
                    packets.extend(ar.damage(id, power * dl("1.71"), now, Dmg::to(tid)).0);
                }
            }
            if now >= began + duration {
                stm(ar, id).roll = None;
                packets.extend(ar.remove_buff(id, 301403, now, false));
            } else {
                if let Some(r) = stm(ar, id).roll.as_mut() {
                    r.previous = now;
                }
                ar.qc(
                    id,
                    (now + 20).min(began + duration),
                    "roll_tick",
                    json!({"roll": serial}),
                );
            }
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
        mut dest: P,
        target_id: u32,
        now: i64,
    ) -> Packets {
        let sid = slot_id(slot);
        if sid == 0
            || !ar.a(id).alive()
            || st(ar, id).ready.is_some()
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if slot != 1 && ar.blocked_base(id, "attack", now) {
            return vec![];
        }
        let Some(row) = skill_row(sid) else {
            return vec![];
        };
        let power = ar.combat_stat(id, "iAttack", now);
        let mut space_target = None;
        if slot == 2 {
            let t = Self::space_target(ar, id, target_id, now);
            if st(ar, id).aura.is_some() || t.is_none() {
                return vec![];
            }
            let tid = t.unwrap();
            dest = ar.a(tid).position_at(now);
            space_target = Some((tid, ar.a(tid).generation));
        } else if (slot == 0 || slot == 10) && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        let base_cd = if slot == 0 {
            ar.fire_interval(id, now)
        } else {
            row.i("iCoolTime")
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut pkts = ar.shoot(
                id,
                301100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Physical,
                    basic: true,
                    ..Default::default()
                },
            );
            pkts.push(self.cooldown(ar, id, 0, false));
            return pkts;
        }
        if slot == 10 {
            dest = point_at(start, dest, 336.0 / dist(start, dest));
            dest = ar.geometry.clamp_tank_position(dest);
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if !stopped.is_empty() { body } else { start };
            if let Some(wall) = ar
                .geometry
                .wall_contact(body, dest, TANK_CONTACT_RADIUS, &[], false)
            {
                dest = point_at(body, dest, (wall - 0.001).max(0.0));
            }
            dest = (pyround(dest.0) as f64, pyround(dest.1) as f64);
            let duration = ar.set_motion(id, body, dest, 720, now, 4, false);
            let final_dest = ar.a(id).motion.map(|m| m.1).unwrap_or(dest);
            ar.am(id).forced_until = now + duration;
            let serial = next_serial(ar, id);
            stm(ar, id).roll = Some(RollState {
                serial,
                start: body,
                dest: final_dest,
                began: now,
                previous: now,
                duration,
                hit: HashSet::new(),
                power,
            });
            ar.qc(
                id,
                now + 20_i64.min(duration),
                "roll_tick",
                json!({"roll": serial}),
            );
            let movement = Scene {
                moves: vec![move_event(final_dest, 720, 4, id)],
                skills: vec![ar.skill_ev(id, 301401, start, final_dest, 0, 0)],
                ..Default::default()
            }
            .packet();
            let mut packets = vec![self.cooldown(ar, id, 10, false)];
            packets.extend(ar.b(id, 301403, now, None));
            if !stopped.is_empty() {
                packets.extend(stopped);
                packets.push(movement);
                return packets;
            }
            let mut out = vec![movement];
            out.extend(packets);
            return out;
        }
        let (body, stopped) = prepare_displacement(ar, id, now, false, false);
        {
            let a = ar.am(id);
            a.position = if !stopped.is_empty() { body } else { start };
            a.motion = None;
        }
        let stopped_roll = if st(ar, id).roll.is_some() {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        };
        let serial = next_serial(ar, id);
        let ready_time = row.i("iReadyTime");
        let (t_id, t_gen) = space_target.unwrap_or((0, 0));
        stm(ar, id).ready = Some(ReadyCast {
            serial,
            slot,
            power,
            generation: ar.a(id).generation,
            target: t_id,
            target_generation: t_gen,
        });
        if slot == 2 {
            let cd2 = ar.skill_cooldown(id, row.i("iCoolTime"), Some(2));
            ar.am(id).cooldowns.insert(2, now + ready_time + 5000 + cd2);
        }
        ar.qc(id, now + ready_time, "prepared", json!({"cast": serial}));
        let mut out = stopped_roll;
        out.push(
            Scene {
                moves: vec![move_event(start, 0, 5, id)],
                skills: vec![ar.skill_ev(id, sid, start, dest, target_id, 1)],
                ..Default::default()
            }
            .packet(),
        );
        out.push(self.cooldown(ar, id, slot, false));
        out.extend(stopped);
        out
    }
}
