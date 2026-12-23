//! Port of `server/noel_actions.py` (`NoelActions` + summoned `NoelBox`).
//! kit: 10000054 Noel

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::{buff, Row, RowExt};
use super::super::geometry::{circle_contact, dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, piercing_step, prepare_displacement};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, Packet, Packets, Scene, W};
use super::hulu::{spawn_summon, summon_info, summon_snapshot, turret};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;
use std::f64::consts::TAU;

const SLOTS: [(u8, u32); 4] = [(0, 329100), (1, 329201), (2, 329301), (10, 329401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct ReadyCast {
    serial: u64,
    slot: u8,
    skill: u32,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Clone)]
struct GiftObj {
    id: u32,
    pos: P,
    template: i64,
    previous: i64,
    end: i64,
    generation: u32,
}

struct BoxPending {
    target: u32,
    target_generation: u32,
    version: i64,
}

struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    e_count: i8,
    r_count: i8,
    e_next_charge: i64,
    r_next_charge: i64,
    gifts: HashMap<u64, GiftObj>,
    boxes: HashMap<u64, BoxPending>,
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

pub struct Noel;

impl Noel {
    fn gift(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let start = ar.a(id).position_at(now);
        let mut candidates: Vec<P> = Vec::new();
        for radius in [72.0_f64, 120.0, 168.0] {
            for i in 0..16 {
                let angle = TAU * i as f64 / 16.0;
                let pos = (
                    pyround(start.0 + radius * angle.cos()) as f64,
                    pyround(start.1 + radius * angle.sin()) as f64,
                );
                if ar.free_position(pos, now, &[], &[]) == Some(pos) {
                    candidates.push(pos);
                }
            }
        }
        if candidates.is_empty() {
            return vec![];
        }
        let template = ar.rng.choice(&[329103_i64, 329104, 329105]);
        let dest = ar.rng.choice(&candidates);
        ar.shoot(
            id,
            template,
            start,
            dest,
            now,
            Dec::ZERO,
            Shot {
                school: School::Energy,
                fixed_destination: true,
                through_walls: true,
                ..Default::default()
            },
        )
    }

    fn gift_reward(
        &self,
        ar: &mut Arena,
        id: u32,
        tid: u32,
        template: i64,
        generation: u32,
        now: i64,
    ) -> Packets {
        let mut packets = Vec::new();
        if template == 329103 {
            packets.extend(ar.b(id, 329113, now, Some(tid)));
        } else if template == 329104 {
            let amt = ar.a(tid).max_hp * dl(".2");
            packets.extend(ar.add_shield(tid, 329114, amt, now, Some(id), None));
        }
        if ar.a(id).alive() && ar.a(id).generation == generation && !ar.effect_blocked(id) {
            for slot in [1_u8, 10, 2] {
                let old = match slot {
                    1 => st(ar, id).e_next_charge,
                    10 => st(ar, id).r_next_charge,
                    _ => ar.a(id).cooldowns.get(&2).copied().unwrap_or(0),
                };
                if old != 0 {
                    let mut remaining = (old - now - 500).max(0);
                    if template == 329105 {
                        remaining = pyround(remaining as f64 * 0.8);
                    }
                    match slot {
                        1 => stm(ar, id).e_next_charge = now + remaining,
                        10 => stm(ar, id).r_next_charge = now + remaining,
                        _ => {
                            ar.am(id).cooldowns.insert(2, now + remaining);
                        }
                    }
                    packets.push(self.cooldown(ar, id, slot, false));
                }
            }
        }
        packets
    }

    fn box_hit(ar: &mut Arena, id: u32, _f: &Flight, tid: u32, now: i64) -> Packets {
        if ar.a(tid).info.npc() || ar.cc_immune(tid, now, false) {
            return vec![];
        }
        let mut packets = ar.b(id, 329301, now, Some(tid));
        packets.extend(ar.b(id, 329302, now, Some(tid)));
        if ar.has_buff(tid, 329302, now) {
            let bserial = next_serial(ar, id);
            let tgen = ar.a(tid).generation;
            let ver = ar.a(tid).buff_versions.get(&329302).copied().unwrap_or(0);
            stm(ar, id).boxes.insert(
                bserial,
                BoxPending {
                    target: tid,
                    target_generation: tgen,
                    version: ver,
                },
            );
            ar.qc(id, now + 830, "noel_box", json!({"cast": bserial}));
        }
        packets
    }
}

impl Kit for Noel {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge, &mut s.r_next_charge]
    }

    fn name(&self) -> &'static str {
        "NoelActions"
    }

    fn notified_of_silence(&self) -> bool {
        true
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State {
            serial: 0,
            ready: None,
            e_count: 3,
            r_count: 3,
            e_next_charge: 0,
            r_next_charge: 0,
            gifts: HashMap::new(),
            boxes: HashMap::new(),
        })
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }

    fn bot_e_next_charge(&self, ar: &Arena, id: u32) -> Option<i64> {
        Some(st(ar, id).e_next_charge)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let (count, next) = match slot {
            1 => (s.e_count, s.e_next_charge.max(0) as u64),
            10 => (s.r_count, s.r_next_charge.max(0) as u64),
            _ => (-1, 0),
        };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let mut body = props(slot_id(slot), slot, count, end, next);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            body.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, body)
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).ready = None;
        ar.b(id, 329101, now, None)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(ready) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(ready.skill).done()));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let Some(slot) = st(ar, id).ready.as_ref().map(|r| r.slot) else {
            return vec![];
        };
        let Some(row) = buff(template) else {
            return vec![];
        };
        let eff = row.s("nEffectType");
        let mask = row.i("fEffectValB");
        let need = if slot == 1 { 2 } else { 8 };
        if (eff == "35" || eff == "66") && (mask == 0 || (mask & need) != 0) {
            return self.interrupt(ar, id, now, false);
        }
        vec![]
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for slot in [1_u8, 10] {
            loop {
                let due = if slot == 1 {
                    st(ar, id).e_next_charge
                } else {
                    st(ar, id).r_next_charge
                };
                if due == 0 || due > now {
                    break;
                }
                let cd = ar.skill_cooldown(id, 6000, None);
                {
                    let s = stm(ar, id);
                    if slot == 1 {
                        s.e_count = (s.e_count + 1).min(3);
                        s.e_next_charge = if s.e_count < 3 { due + cd } else { 0 };
                    } else {
                        s.r_count = (s.r_count + 1).min(3);
                        s.r_next_charge = if s.r_count < 3 { due + cd } else { 0 };
                    }
                }
                packets.push(self.cooldown(ar, id, slot, false));
            }
        }
        if let Some(slot) = st(ar, id).ready.as_ref().map(|r| r.slot) {
            if ar.skill_sealed(id, slot, now) {
                packets.extend(self.interrupt(ar, id, now, false));
            }
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        let template = f.template;
        if template == 329100 {
            return None;
        }
        if template == 329301 {
            return Some(piercing_step(
                ar,
                id,
                f,
                now,
                &Self::box_hit,
                false,
                72.0,
            ));
        }
        let mut packets = Vec::new();
        if template == 329201 {
            let span = (f.finish - f.begin) as f64;
            let a = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
            let b = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
            let mut contacts: Vec<(f64, u32, (u32, u32))> = Vec::new();
            for tid in ar.ids() {
                let key = (tid, ar.a(tid).generation);
                let npc_tpl = ar.a(tid).info.int("npc_template");
                if !ar.a(tid).alive()
                    || ar.is_untargetable(tid)
                    || f.hits.contains(&key)
                    || matches!(npc_tpl, 20017 | 20006 | 329303)
                {
                    continue;
                }
                if let Some(hit) = ar.actor_contact(a, b, tid, f.previous, now, 84.0) {
                    contacts.push((hit, tid, key));
                }
            }
            contacts.sort_by(|x, y| (x.0, x.1).partial_cmp(&(y.0, y.1)).unwrap());
            let camp = ar.a(id).camp;
            for (_, tid, key) in contacts {
                if ar.a(tid).camp != camp && ar.projectile_blocked(id, tid, now) {
                    packets.push(expired(f.id));
                    return Some(packets);
                }
                f.hits.insert(key);
                if ar.a(tid).camp == camp {
                    packets.extend(ar.restore_hp(tid, f.raw, now));
                } else {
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
                }
            }
            if now >= f.finish {
                packets.push(expired(f.id));
                return Some(packets);
            }
        } else {
            if template == 329401 {
                let span = (f.finish - f.begin) as f64;
                let a = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
                let b = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
                let camp = ar.a(id).camp;
                for tid in ar.ids() {
                    if ar.a(tid).alive()
                        && ar.a(tid).camp != camp
                        && !ar.is_untargetable(tid)
                        && ar
                            .actor_contact(a, b, tid, f.previous, now, TANK_CONTACT_RADIUS)
                            .is_some()
                        && ar.projectile_blocked(id, tid, now)
                    {
                        return Some(vec![expired(f.id)]);
                    }
                }
            }
            if now >= f.finish {
                packets.push(blown(f.id));
                if template == 329401 {
                    let camp = ar.a(id).camp;
                    for tid in ar.ids() {
                        if !ar.has(tid)
                            || !ar.a(tid).alive()
                            || !ar.is_area_targetable(tid)
                            || dist(f.end, ar.a(tid).position_at(now)) > 120.0
                        {
                            continue;
                        }
                        if ar.a(tid).camp == camp {
                            if tid != id || f.source_generation == ar.a(id).generation {
                                packets.extend(ar.restore_hp(tid, f.raw, now));
                            }
                        } else {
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
                            packets.extend(ar.b(id, 329402, now, Some(tid)));
                        }
                    }
                } else {
                    let (ident, pkt) = ar.add_object(id, template as u32, f.end);
                    packets.push(pkt);
                    let gserial = next_serial(ar, id);
                    stm(ar, id).gifts.insert(
                        gserial,
                        GiftObj {
                            id: ident,
                            pos: f.end,
                            template,
                            previous: now,
                            end: now + 5000,
                            generation: f.source_generation,
                        },
                    );
                    ar.qc(id, now + 50, "noel_pickup", json!({"gift": gserial}));
                }
                return Some(packets);
            }
        }
        f.previous = now;
        let next = (now + 20).min(f.finish);
        ar.q(id, next, Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "noel_cast" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let ok = st(ar, id).ready.as_ref().map_or(false, |r| {
                r.serial == serial && ar.a(id).alive() && r.generation == ar.a(id).generation
            });
            if !ok {
                return vec![];
            }
            let cast = stm(ar, id).ready.take().unwrap();
            let start = ar.a(id).position_at(now);
            let mut packets = ar.sync_speed(id, now);
            if cast.slot == 1 {
                packets.extend(ar.restore_hp(id, cast.power * dl("2.25"), now));
            }
            let mult = if cast.slot == 1 {
                dl("2.25")
            } else {
                dl("1.65")
            };
            let hit_ids = if cast.slot == 1 {
                vec![(id, ar.a(id).generation)]
            } else {
                vec![]
            };
            packets.extend(ar.shoot(
                id,
                cast.skill as i64,
                start,
                cast.dest,
                now,
                cast.power * mult,
                Shot {
                    school: School::Energy,
                    power: Some(cast.power),
                    through_walls: true,
                    fixed_destination: cast.slot == 10,
                    hit_ids,
                    ..Default::default()
                },
            ));
            return packets;
        }
        if kind == "noel_pickup" {
            let gserial = data["gift"].as_u64().unwrap_or(0);
            let Some(gift) = st(ar, id).gifts.get(&gserial).cloned() else {
                return vec![];
            };
            if !ar.objects.contains_key(&gift.id) {
                stm(ar, id).gifts.remove(&gserial);
                return vec![];
            }
            let camp = ar.a(id).camp;
            let mut best: Option<(f64, u32)> = None;
            for tid in ar.ids() {
                if !ar.a(tid).alive()
                    || ar.a(tid).camp != camp
                    || ar.a(tid).info.npc()
                    || ar.is_untargetable(tid)
                {
                    continue;
                }
                let p0 = ar.a(tid).position_at(gift.previous);
                let p1 = ar.a(tid).position_at(now);
                if let Some(hit) = circle_contact(p0, p1, gift.pos, gift.pos, 72.0) {
                    if best.map_or(true, |b| hit < b.0 || (hit == b.0 && tid < b.1)) {
                        best = Some((hit, tid));
                    }
                }
            }
            if best.is_some() || now >= gift.end {
                stm(ar, id).gifts.remove(&gserial);
                let mut packets = ar.remove_object(gift.id, best.is_some());
                if let Some((_, tid)) = best {
                    packets.extend(self.gift_reward(
                        ar,
                        id,
                        tid,
                        gift.template,
                        gift.generation,
                        now,
                    ));
                }
                return packets;
            }
            if let Some(g) = stm(ar, id).gifts.get_mut(&gserial) {
                g.previous = now;
            }
            ar.qc(
                id,
                (now + 50).min(gift.end),
                "noel_pickup",
                json!({"gift": gserial}),
            );
            return vec![];
        }
        if kind == "noel_box" {
            let bserial = data["cast"].as_u64().unwrap_or(0);
            let Some(cast) = stm(ar, id).boxes.remove(&bserial) else {
                return vec![];
            };
            let tid = cast.target;
            if !ar.has(tid)
                || !ar.a(tid).alive()
                || ar.a(tid).generation != cast.target_generation
                || ar.is_untargetable(tid)
                || ar.cc_immune(tid, now, false)
                || ar.a(tid).buff_versions.get(&329302).copied() != Some(cast.version)
            {
                return vec![];
            }
            let (_, mut packets) = prepare_displacement(ar, tid, now, false, false);
            packets.extend(ar.update(tid, now));
            let tk = ar.a(tid).kit;
            packets.extend(tk.interrupt(ar, tid, now, false));
            let tpos = ar.a(tid).position_at(now);
            {
                let a = ar.am(tid);
                a.position = tpos;
                a.motion = None;
            }
            let saved_slots: Vec<(u8, i64)> = ar
                .a(tid)
                .cooldowns
                .iter()
                .map(|(&k, &v)| (k, (v - now).max(0)))
                .collect();
            let mut stats = ar.a(id).stats.clone();
            stats.insert("iHp".into(), "6000".into());
            stats.insert("iArmor".into(), "0".into());
            stats.insert("iEgArmor".into(), "0".into());
            stats.insert("iSpeed".into(), "0".into());
            let info = summon_info(
                ar,
                id,
                329303,
                ar.a(id).info.tank_id,
                "Hộp Quà Noel",
                &[
                    ("target", json!(tid)),
                    ("target_generation", json!(cast.target_generation)),
                    ("noel_box_actor", json!(true)),
                ],
            );
            let camp = ar.a(id).camp;
            let box_id = ar.new_id(5);
            spawn_summon(ar, box_id, info, camp, tpos, &NOEL_BOX, stats, true);
            ar.am(box_id).st_mut::<NoelBoxState>().saved_slots = saved_slots;
            ar.qc(box_id, now + 8000, "noel_release", Value::Null);
            packets.push(summon_snapshot(ar, box_id, 329303, 0, now));
            packets.extend(ar.b(box_id, 329303, now, None));
            for tpl in [329305, 329306, 329304] {
                packets.extend(ar.buff(id, tpl, now, Some(tid), Some(8000), None, false));
            }
            ar.am(tid).ext.noel_box = Some(box_id);
            packets.push(
                Scene {
                    moves: vec![move_event(tpos, 0, 5, tid)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(ar.sync_speed(tid, now));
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
        let sid = slot_id(slot);
        if sid == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
            || start == dest
        {
            return vec![];
        }
        if (slot == 1 && st(ar, id).e_count <= 0) || (slot == 10 && st(ar, id).r_count <= 0) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 1500,
            10 => 1500,
            _ => 25000,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut pkts = ar.shoot(
                id,
                329100,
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
        let mut packets = Self::gift(ar, id, now);
        if slot == 2 {
            packets.push(self.cooldown(ar, id, 2, false));
            packets.extend(ar.shoot(
                id,
                329301,
                start,
                dest,
                now,
                Dec::ZERO,
                Shot {
                    school: School::Energy,
                    through_walls: true,
                    ..Default::default()
                },
            ));
            return packets;
        }
        let charge_cd = ar.skill_cooldown(id, 6000, None);
        {
            let s = stm(ar, id);
            if slot == 1 {
                s.e_count -= 1;
                if s.e_next_charge == 0 {
                    s.e_next_charge = now + charge_cd;
                }
            } else {
                s.r_count -= 1;
                if s.r_next_charge == 0 {
                    s.r_next_charge = now + charge_cd;
                }
            }
        }
        let cdest = if slot == 10 {
            aimed(start, dest, 720.0, false)
        } else {
            dest
        };
        let serial = next_serial(ar, id);
        let gen = ar.a(id).generation;
        stm(ar, id).ready = Some(ReadyCast {
            serial,
            slot,
            skill: sid,
            dest: cdest,
            power,
            generation: gen,
        });
        let (body, stopped) = prepare_displacement(ar, id, now, false, false);
        {
            let a = ar.am(id);
            a.position = if !stopped.is_empty() { body } else { start };
            a.motion = None;
        }
        ar.qc(id, now + 50, "noel_cast", json!({"cast": serial}));
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, sid, start, cdest, 0, 1)],
                ..Default::default()
            }
            .packet(),
        );
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}

#[derive(Default)]
struct NoelBoxState {
    saved_slots: Vec<(u8, i64)>,
}

struct NoelBox;

static NOEL_BOX: NoelBox = NoelBox;

impl NoelBox {
    fn release(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let tid = ar.a(id).info.int("target") as u32;
        let tgen = ar.a(id).info.int("target_generation") as u32;
        if !ar.has(tid)
            || ar.a(tid).generation != tgen
            || ar.a(tid).ext.noel_box != Some(id)
        {
            return vec![];
        }
        let saved = ar.a(id).st::<NoelBoxState>().saved_slots.clone();
        {
            let a = ar.am(tid);
            a.ext.noel_box = None;
            a.cooldowns.clear();
            for (slot, rem) in saved {
                a.cooldowns.insert(slot, now + rem);
            }
        }
        let mut packets = Vec::new();
        for tpl in [329304, 329305, 329306] {
            packets.extend(ar.remove_buff(tid, tpl, now, false));
        }
        let slots: Vec<u8> = ar.a(tid).cooldowns.keys().copied().collect();
        let tk = ar.a(tid).kit;
        for slot in slots {
            packets.push(tk.cooldown(ar, tid, slot, false));
        }
        packets.extend(ar.sync_speed(tid, now));
        packets
    }
}

impl Kit for NoelBox {
    fn name(&self) -> &'static str {
        "NoelBox"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::<NoelBoxState>::default()
    }

    fn pinned(&self) -> bool {
        true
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

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        ar.a(source).camp != ar.a(id).camp
    }

    fn cc_immune(&self, _ar: &Arena, _id: u32, _now: i64) -> bool {
        true
    }

    fn commit_hp_override(
        &self,
        ar: &mut Arena,
        id: u32,
        hp: Dec,
        now: i64,
        critical: bool,
    ) -> Option<Packets> {
        let was_alive = ar.a(id).alive();
        let mut packets = if hp <= Dec::ZERO {
            Self::release(ar, id, now)
        } else {
            vec![]
        };
        packets.extend(ar.commit_hp_base(id, hp, now, critical));
        packets.extend(turret::after_commit_hp(ar, id, was_alive));
        Some(packets)
    }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, _now: i64) -> Packets {
        turret::after_commit_hp(ar, id, was_alive)
    }

    fn respawn_override(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Option<Packets> {
        Some(turret::respawn(ar, id, now, generation))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, _data: &Value) -> Packets {
        if kind == "noel_release" && ar.a(id).alive() {
            return ar.commit_hp(id, Dec::ZERO, now, false);
        }
        vec![]
    }
}
