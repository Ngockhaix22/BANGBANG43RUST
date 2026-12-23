//! Port of `server/legolas_actions.py`.
//! kit: 10000041 Legolas

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 315100), (1, 315201), (2, 315301), (10, 315401)];
const MARKS: [i64; 3] = [315101, 315102, 315103];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct ReadyCast {
    serial: u64,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Clone)]
struct FieldObj {
    id: u32,
    pos: P,
    power: Dec,
    end: i64,
    generation: u32,
}

struct State {
    serial: u64,
    e_count: i8,
    e_next_charge: i64,
    ready: Option<ReadyCast>,
    fields: IndexMap<u32, FieldObj>,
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

pub struct Legolas;

impl Legolas {
    fn stage(ar: &Arena, id: u32, tid: u32, now: i64) -> usize {
        let mut s = 0;
        for (i, &t) in MARKS.iter().enumerate() {
            if ar.has_buff(tid, t, now) && ar.a(tid).buff_sources.get(&t) == Some(&id) {
                s = i + 1;
            }
        }
        s
    }

    fn field(
        ar: &mut Arena,
        id: u32,
        template: u32,
        pos: P,
        power: Dec,
        now: i64,
        duration: i64,
        kind: &str,
        generation: u32,
    ) -> Packets {
        let (ident, pkt) = ar.add_object(id, template, pos);
        stm(ar, id).fields.insert(
            ident,
            FieldObj {
                id: ident,
                pos,
                power,
                end: now + duration,
                generation,
            },
        );
        ar.qc(id, now + duration, kind, json!({"id": ident}));
        vec![pkt]
    }

    fn detonate(ar: &mut Arena, id: u32, tid: u32, power: Dec, generation: u32, now: i64) -> Packets {
        let stg = Self::stage(ar, id, tid, now);
        if stg == 0 || !ar.a(tid).alive() {
            return vec![];
        }
        let mut packets = Vec::new();
        for tpl in MARKS {
            if ar.has_buff(tid, tpl, now) {
                packets.extend(ar.remove_buff(tid, tpl, now, false));
            }
        }
        packets.extend(ar.b(id, 315112, now, Some(tid)));
        if stg == 3 {
            let pos = ar.a(tid).position_at(now);
            packets.extend(Self::field(
                ar,
                id,
                315104,
                pos,
                power,
                now,
                400,
                "mark_blast",
                generation,
            ));
            return packets;
        }
        let vamp = if ar.a(id).alive() && ar.a(id).generation == generation {
            dl(".5")
        } else {
            Dec::ZERO
        };
        let mult = if stg == 1 { dl(".5") } else { Dec::ONE };
        packets.extend(
            ar.damage(
                id,
                power * mult,
                now,
                Dmg {
                    target: Some(tid),
                    lifesteal: vamp,
                    school: School::Physical,
                    ..Default::default()
                },
            )
            .0,
        );
        packets
    }

    fn push(ar: &mut Arena, _id: u32, tid: u32, start: P, now: i64) -> Packets {
        if ar.cc_immune(tid, now, false) {
            return vec![];
        }
        let current = ar.a(tid).position_at(now);
        let distance = dist(start, current);
        if distance == 0.0 {
            return vec![];
        }
        let origin = ar.stop_position(tid, now, None);
        let safe_distance = dist(start, origin);
        let mut dest = if safe_distance != 0.0 {
            point_at(start, origin, 1.0 + 72.0 / safe_distance)
        } else {
            point_at(start, current, 72.0 / distance)
        };
        dest = ar.geometry.clamp_tank_position(dest);
        if let Some(wall) = ar
            .geometry
            .wall_contact(origin, dest, TANK_CONTACT_RADIUS, &[], false)
        {
            dest = point_at(origin, dest, (wall - 0.001).max(0.0));
        }
        dest = (pyround(dest.0) as f64, pyround(dest.1) as f64);
        if origin != current {
            let a = ar.am(tid);
            a.position = origin;
            a.motion = None;
        }
        let tk = ar.a(tid).kit;
        let mut packets = tk.interrupt(ar, tid, now, false);
        if origin != current {
            packets.push(stop_move(ar.scene_id, tid, origin));
        }
        let dur = ar.set_motion(tid, origin, dest, 720, now, 3, false);
        ar.am(tid).forced_until = now + dur;
        let final_dest = ar.a(tid).motion.map(|m| m.1).unwrap_or(dest);
        packets.push(
            Scene {
                moves: vec![move_event(final_dest, 720, 3, tid)],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }
}

impl Kit for Legolas {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn name(&self) -> &'static str {
        "LegolasActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State {
            serial: 0,
            e_count: 3,
            e_next_charge: 0,
            ready: None,
            fields: IndexMap::new(),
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

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let next = st(ar, id).e_next_charge;
        if next != 0 && now >= next {
            while st(ar, id).e_count < 3 && now >= st(ar, id).e_next_charge {
                let cd = ar.skill_cooldown(id, 6000, None);
                let s = stm(ar, id);
                s.e_count += 1;
                s.e_next_charge += cd;
            }
            if st(ar, id).e_count == 3 {
                stm(ar, id).e_next_charge = 0;
            }
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, _now: i64, _stun: bool) -> Packets {
        if st(ar, id).ready.is_none() {
            return vec![];
        }
        stm(ar, id).ready = None;
        vec![Packet::new(1583, W::default().u32(id).u32(315401).done())]
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, tid: u32, now: i64) -> Packets {
        if f.template != 315100
            || f.source_generation != ar.a(id).generation
            || !ar.a(id).alive()
            || !ar.a(tid).alive()
        {
            return vec![];
        }
        let stg = (Self::stage(ar, id, tid, now) + 1).min(3);
        let mut packets = Vec::new();
        for tpl in MARKS {
            if ar.has_buff(tid, tpl, now) {
                packets.extend(ar.remove_buff(tid, tpl, now, false));
            }
        }
        packets.extend(ar.b(id, MARKS[stg - 1], now, Some(tid)));
        packets.extend(ar.b(id, 315121, now, None));
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "rain_cast" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let ok = st(ar, id).ready.as_ref().map_or(false, |r| {
                r.serial == serial && ar.a(id).alive() && ar.a(id).generation == r.generation
            });
            if !ok {
                return vec![];
            }
            let cast = stm(ar, id).ready.take().unwrap();
            let camp = ar.a(id).camp;
            let mut packets = Vec::new();
            for tid in ar.ids() {
                if ar.has(tid)
                    && ar.a(tid).alive()
                    && ar.a(tid).camp != camp
                    && dist(cast.dest, ar.a(tid).position_at(now)) <= 144.0
                {
                    packets.extend(Self::detonate(ar, id, tid, cast.power, cast.generation, now));
                }
            }
            packets.extend(Self::field(
                ar,
                id,
                315402,
                cast.dest,
                cast.power,
                now,
                500,
                "rain_start",
                cast.generation,
            ));
            return packets;
        }
        if matches!(
            kind,
            "mark_blast" | "root_start" | "rain_start" | "root_tick" | "rain_tick"
        ) {
            let fid = data["id"].as_u64().unwrap_or(0) as u32;
            let Some(mut field) = st(ar, id).fields.get(&fid).cloned() else {
                return vec![];
            };
            let mut packets = Vec::new();
            if kind == "root_start" || kind == "rain_start" {
                stm(ar, id).fields.shift_remove(&field.id);
                packets.extend(ar.remove_object(field.id, true));
                let root = kind == "root_start";
                let (ident, pkt) =
                    ar.add_object(id, if root { 315304 } else { 315403 }, field.pos);
                field.id = ident;
                field.end = now + if root { 2000 } else { 3000 };
                let next_kind = if root { "root_tick" } else { "rain_tick" };
                stm(ar, id).fields.insert(ident, field);
                ar.qc(
                    id,
                    if root { now } else { now + 750 },
                    next_kind,
                    json!({"id": ident}),
                );
                packets.push(pkt);
                return packets;
            }
            let camp = ar.a(id).camp;
            for tid in ar.ids() {
                if !ar.has(tid)
                    || !ar.a(tid).alive()
                    || ar.a(tid).camp == camp
                    || dist(field.pos, ar.a(tid).position_at(now)) > 144.0
                {
                    continue;
                }
                if kind == "root_tick" {
                    if now < field.end {
                        let dur = 750_i64.min(field.end - now);
                        packets.extend(ar.buff(id, 315305, now, Some(tid), Some(dur), None, false));
                    }
                } else {
                    let vamp = if kind == "mark_blast"
                        && ar.a(id).alive()
                        && ar.a(id).generation == field.generation
                    {
                        dl(".5")
                    } else {
                        Dec::ZERO
                    };
                    let mult = if kind == "mark_blast" { d(2) } else { dl(".75") };
                    packets.extend(
                        ar.damage(
                            id,
                            field.power * mult,
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Physical,
                                lifesteal: vamp,
                                periodic: kind == "rain_tick",
                                ..Default::default()
                            },
                        )
                        .0,
                    );
                    if kind == "rain_tick" {
                        packets.extend(ar.b(id, 315405, now, Some(tid)));
                        packets.extend(Self::detonate(
                            ar,
                            id,
                            tid,
                            field.power,
                            field.generation,
                            now,
                        ));
                    }
                }
            }
            if kind == "mark_blast" || now >= field.end {
                stm(ar, id).fields.shift_remove(&field.id);
                packets.extend(ar.remove_object(field.id, true));
            } else {
                ar.qc(
                    id,
                    (now + 750).min(field.end),
                    kind,
                    json!({"id": field.id}),
                );
            }
            return packets;
        }
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if !matches!(f.template, 315100 | 315201 | 315301) {
            return None;
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let camp = ar.a(id).camp;
        let radius = if f.basic { 36.0 } else { 84.0 };
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for tid in ar.ids() {
            let key = (tid, ar.a(tid).generation);
            if ar.a(tid).alive() && ar.a(tid).camp != camp && !f.hits.contains(&key) {
                if let Some(hit) = ar.actor_contact(start, end, tid, f.previous, now, radius) {
                    contacts.push((hit, tid));
                }
            }
        }
        contacts.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
        let mut packets = Vec::new();
        for (_, tid) in contacts {
            if ar.projectile_blocked(id, tid, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            f.hits.insert((tid, ar.a(tid).generation));
            let pos = ar.a(tid).position_at(now);
            packets.extend(
                ar.damage(
                    id,
                    f.raw,
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Physical,
                        basic: f.basic,
                        ..Default::default()
                    },
                )
                .0,
            );
            if f.basic {
                packets.extend(self.on_bullet_hit(ar, id, &f, tid, now));
                packets.push(blown(f.id));
                return Some(packets);
            }
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                break;
            }
            packets.extend(Self::detonate(
                ar,
                id,
                tid,
                f.power,
                f.source_generation,
                now,
            ));
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                break;
            }
            if f.template == 315301 {
                packets.extend(Self::field(
                    ar,
                    id,
                    315303,
                    pos,
                    f.power,
                    now,
                    200,
                    "root_start",
                    f.source_generation,
                ));
                packets.push(blown(f.id));
                return Some(packets);
            }
            if ar.has(tid) && ar.a(tid).alive() {
                if ar.has_buff(tid, 315203, now)
                    && ar.a(tid).buff_sources.get(&315203) == Some(&id)
                {
                    packets.extend(ar.remove_buff(tid, 315203, now, false));
                    packets.extend(Self::push(ar, id, tid, f.start, now));
                } else {
                    packets.extend(ar.b(id, 315203, now, Some(tid)));
                }
            }
        }
        if now >= f.finish {
            packets.push(expired(f.id));
            return Some(packets);
        }
        f.previous = now;
        let next = (now + 20).min(f.finish);
        ar.q(id, next, Kind::Flight(Box::new(f)));
        Some(packets)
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
        {
            return vec![];
        }
        if !ar.geometry.inside(dest)
            || (slot != 10 && dest == start)
            || (slot == 1 && st(ar, id).e_count <= 0)
        {
            return vec![];
        }
        if slot == 10 && dist(start, dest) > 600.0 {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 1000,
            2 => 25000,
            _ => 10000,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = if slot == 10 {
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                dest,
                power,
                generation: gen,
            });
            let (body, stopped) = prepare_displacement(ar, id, now, false, true);
            {
                let a = ar.am(id);
                a.position = if !stopped.is_empty() { body } else { start };
                a.motion = None;
            }
            ar.qc(id, now + 200, "rain_cast", json!({"cast": serial}));
            let mut pkts = vec![Scene {
                skills: vec![ar.skill_ev(id, 315401, start, dest, 0, 1)],
                ..Default::default()
            }
            .packet()];
            pkts.extend(ar.b(id, 315411, now, None));
            pkts.extend(stopped);
            pkts
        } else {
            if slot == 1 {
                let need = st(ar, id).e_next_charge == 0;
                let ccd = if need {
                    ar.skill_cooldown(id, 6000, None)
                } else {
                    0
                };
                let s = stm(ar, id);
                s.e_count -= 1;
                if need {
                    s.e_next_charge = now + ccd;
                }
            }
            let ratio = match slot {
                0 => dl("1.5"),
                1 => dl("2.01"),
                _ => dl("4.37"),
            };
            ar.shoot(
                id,
                sid as i64,
                start,
                dest,
                now,
                power * ratio,
                Shot {
                    school: School::Physical,
                    basic: slot == 0,
                    speed_multiplier: if slot == 0 { 1.5 } else { 1.0 },
                    power: Some(power),
                    through_walls: true,
                    ..Default::default()
                },
            )
        };
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
