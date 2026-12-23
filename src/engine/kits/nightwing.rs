//! Port of `server/nightwing_actions.py`.
//! kit: 10000114 NightWing

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::{table_row, RowExt};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{piercing_step, prepare_displacement};
use super::super::num::{d, dl, ds, to_f64, Dec, HitResult, School};
use super::super::protocol::{blown, expired, props, Packet, Packets, Scene, W};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 390100), (1, 390201), (2, 390301), (10, 390401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct MarkEntry {
    count: i64,
    end: i64,
    generation: u32,
    version: i64,
}

#[derive(Clone)]
struct WoundEntry {
    serial: u64,
    target: u32,
    target_generation: u32,
    generation: u32,
    power: Dec,
    end: i64,
    previous: i64,
    next_tick_at: i64,
    distance: f64,
    version: i64,
    dot_version: i64,
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    slot: u8,
    skill: u32,
    dest: P,
    power: Dec,
    origin: P,
    generation: u32,
    target: u32,
    target_generation: u32,
}

#[derive(Clone)]
struct ChannelCast {
    serial: u64,
    power: Dec,
    origin: P,
    generation: u32,
    target: u32,
    target_generation: u32,
    version: i64,
    end: i64,
}

struct State {
    serial: u64,
    r_count: i64,
    r_next_charge: i64,
    ready: Option<ReadyCast>,
    channel: Option<ChannelCast>,
    marks: HashMap<(u32, u32), MarkEntry>,
    wounds: HashMap<(u32, u32), WoundEntry>,
    dodge_rolls: IndexMap<(u32, u64), bool>,
    passive_ready_at: i64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            r_count: 2,
            r_next_charge: 0,
            ready: None,
            channel: None,
            marks: HashMap::new(),
            wounds: HashMap::new(),
            dodge_rolls: IndexMap::new(),
            passive_ready_at: 0,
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

pub struct NightWing;

impl NightWing {
    fn resource_delta(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let old = ar.a(id).mp;
        let new_mp = (old + delta).clamp(0, 100);
        ar.am(id).mp = new_mp;
        if old != new_mp {
            vec![Scene {
                mp: vec![W::default().u32(id).i32(new_mp as i32).done()],
                ..Default::default()
            }
            .packet()]
        } else {
            vec![]
        }
    }

    fn break_stealth(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for t in [390201, 390304] {
            if ar.has_buff(id, t, now) {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
        }
        packets
    }

    fn mark(ar: &mut Arena, id: u32, target: u32, now: i64, power: Dec, generation: u32) -> Packets {
        if !ar.a(target).alive() {
            return vec![];
        }
        let tgen = ar.a(target).generation;
        let key = (target, tgen);
        let old = st(ar, id).marks.get(&key).cloned();
        let valid = old.as_ref().map_or(false, |o| {
            o.generation == generation
                && o.end > now
                && ar.a(target).buff_versions.get(&(390110 + o.count)).copied() == Some(o.version)
        });
        let count = if valid {
            old.as_ref().unwrap().count + 1
        } else {
            1
        };
        let mut packets = Vec::new();
        for t in 390111..390115 {
            if ar.a(target).buff_sources.get(&t).copied() == Some(id) {
                packets.extend(ar.remove_buff(target, t, now, false));
            }
        }
        if count < 5 {
            packets.extend(ar.b(id, 390110 + count, now, Some(target)));
            if ar.has_buff(target, 390110 + count, now) {
                let ver = ar
                    .a(target)
                    .buff_versions
                    .get(&(390110 + count))
                    .copied()
                    .unwrap_or(0);
                stm(ar, id).marks.insert(
                    key,
                    MarkEntry {
                        count,
                        end: now + 3000,
                        generation,
                        version: ver,
                    },
                );
            }
            return packets;
        }
        stm(ar, id).marks.remove(&key);
        packets.extend(ar.b(id, 390115, now, Some(target)));
        packets.extend(ar.buff(id, 390117, now, Some(target), Some(3000), None, false));
        if !ar.has_buff(target, 390115, now) {
            return packets;
        }
        let v115 = ar.a(target).buff_versions.get(&390115).copied().unwrap_or(0);
        let v117 = ar.a(target).buff_versions.get(&390117).copied().unwrap_or(0);
        let wound_valid = st(ar, id).wounds.get(&key).map_or(false, |w| {
            w.generation == generation && now < w.end && v115 == w.version + 1
        });
        if wound_valid {
            if let Some(w) = stm(ar, id).wounds.get_mut(&key) {
                w.end = now + 3000;
                w.power = power;
                w.version = v115;
                w.dot_version = v117;
            }
        } else {
            let serial = next_serial(ar, id);
            stm(ar, id).wounds.insert(
                key,
                WoundEntry {
                    serial,
                    target,
                    target_generation: tgen,
                    generation,
                    power,
                    end: now + 3000,
                    previous: now,
                    next_tick_at: now + 1000,
                    distance: 0.0,
                    version: v115,
                    dot_version: v117,
                },
            );
            ar.qc(id, now + 20, "night_wound", json!([target, tgen, serial]));
        }
        packets
    }

    fn hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let current = ar.a(id).alive() && ar.a(id).generation == f.source_generation;
        let ctx_origin = (
            f.context["ox"].as_f64().unwrap_or(0.0),
            f.context["oy"].as_f64().unwrap_or(0.0),
        );
        let ctx_power = ds(f.context["power"].as_str().unwrap_or("0"));
        let origin = if ar.a(id).generation == f.source_generation {
            ar.a(id).position_at(now)
        } else {
            ctx_origin
        };
        let d_str = format!("{}", dist(origin, ar.a(target).position_at(now)));
        let factor = Dec::ONE + (Dec::ONE - ds(&d_str) / d(408)).max(Dec::ZERO);
        let mut raw = f.raw * factor;
        let template = f.template;
        if template == 390311 && f.target != Some(target) {
            raw *= dl(".5");
        }
        let (mut packets, lost) = ar.damage(
            id,
            raw,
            now,
            Dmg {
                target: Some(target),
                basic: f.basic,
                ..Default::default()
            },
        );
        if f.basic || lost {
            packets.extend(Self::mark(ar, id, target, now, ctx_power, f.source_generation));
            if current {
                packets.extend(Self::resource_delta(ar, id, 5));
            }
        }
        if template == 390221 {
            packets.extend(ar.b(id, 390222, now, Some(target)));
            packets.extend(ar.b(id, 390223, now, Some(target)));
            if current {
                packets.extend(Self::resource_delta(ar, id, 25));
            }
        }
        if matches!(template, 390401 | 390411) {
            packets.extend(ar.b(id, 390413, now, Some(target)));
            if lost && current {
                let cur_cd = ar.a(id).cooldowns.get(&1).copied().unwrap_or(0);
                let new_cd = now + pyround(to_f64(d((cur_cd - now).max(0)) * dl(".9")));
                ar.am(id).cooldowns.insert(1, new_cd);
                packets.push(NightWing.cooldown(ar, id, 1, false));
            }
        }
        if template == 390311 && current {
            packets.extend(ar.restore_hp(id, ctx_power * dl(".25"), now));
        }
        packets
    }
}

impl Kit for NightWing {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn name(&self) -> &'static str {
        "NightWingActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(10)
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_delta(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 && ar.has_buff(id, 390204, ar.clock()) {
            390221
        } else {
            slot_id(slot)
        };
        let s = st(ar, id);
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(
            skill,
            slot,
            if slot == 10 { s.r_count as i8 } else { -1 },
            end,
            if slot == 10 {
                s.r_next_charge.max(0) as u64
            } else {
                0
            },
        );
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.am(id).mp = 100;
        {
            let s = stm(ar, id);
            s.ready = None;
            s.channel = None;
            s.marks.clear();
            s.dodge_rolls.clear();
            s.passive_ready_at = 0;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "night_energy", json!(gen));
        let mut packets = vec![
            Scene {
                mp: vec![W::default().u32(id).i32(100).done()],
                ..Default::default()
            }
            .packet(),
            self.cooldown(ar, id, 0, true),
        ];
        for t in [390101, 390102, 390103, 390104] {
            packets.extend(ar.b(id, t, now, None));
        }
        packets
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn untargetable(&self, ar: &Arena, id: u32) -> bool {
        let now = ar.clock();
        (ar.has_buff(id, 390201, now) || ar.has_buff(id, 390304, now))
            && !ar.buff_types(id, now).contains(&32)
    }

    fn after_remove_buff(
        &self,
        ar: &mut Arena,
        id: u32,
        template: i64,
        now: i64,
        _expired: bool,
        _existed: bool,
    ) -> Packets {
        let mut packets = Vec::new();
        if template == 390201 {
            for t in [390202, 390203] {
                packets.extend(ar.remove_buff_base(id, t, now, false));
            }
        }
        if template == 390204 {
            packets.push(self.cooldown(ar, id, 0, true));
        }
        packets
    }

    fn on_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        hit: &HitResult,
        now: i64,
        _school: School,
        _reflected: bool,
        _attacker_ap: Dec,
    ) -> Packets {
        if hit.hp_loss > Dec::ZERO {
            Self::break_stealth(ar, id, now)
        } else {
            vec![]
        }
    }

    fn block_hit(
        &self,
        ar: &mut Arena,
        id: u32,
        key: (u32, u64),
        amount: Dec,
        now: i64,
        _basic: bool,
        periodic: bool,
        _source: u32,
    ) -> (bool, Packets) {
        if amount <= Dec::ZERO || periodic {
            return (false, vec![]);
        }
        if let Some(&d) = st(ar, id).dodge_rolls.get(&key) {
            return (d, vec![]);
        }
        let dodged = now >= st(ar, id).passive_ready_at && ar.rng.random() < 0.25;
        {
            let s = stm(ar, id);
            s.dodge_rolls.insert(key, dodged);
            if s.dodge_rolls.len() > 256 {
                s.dodge_rolls.shift_remove_index(0);
            }
        }
        if !dodged {
            return (false, vec![]);
        }
        stm(ar, id).passive_ready_at = now + 500;
        (true, ar.b(id, 390131, now, None))
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        while st(ar, id).r_next_charge != 0 && now >= st(ar, id).r_next_charge {
            let add = ar.skill_cooldown(id, 8000, None);
            let s = stm(ar, id);
            s.r_count = (s.r_count + 1).min(2);
            s.r_next_charge = if s.r_count < 2 {
                s.r_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(ready) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(ready.skill).done()));
        }
        if !ar.a(id).alive() {
            stm(ar, id).channel = None;
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let Some(row) = table_row("BuffTemplate_table.xml", &[("nBuffId", template)]) else {
            return vec![];
        };
        if matches!(row.i("nEffectType"), 30 | 35 | 66) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        let template = f.template;
        if matches!(template, 390100 | 390221) {
            return Some(piercing_step(
                ar,
                id,
                f,
                now,
                &Self::hit,
                false,
                TANK_CONTACT_RADIUS,
            ));
        }
        let returning = template == 390411;
        let homing = returning || template == 390311;
        let mut packets = Vec::new();
        let (start, end, reached) = if homing {
            let Some(tid) = f.target else {
                return Some(vec![expired(f.id)]);
            };
            if !ar.has(tid)
                || !ar.a(tid).alive()
                || Some(ar.a(tid).generation) != f.target_generation
            {
                return Some(vec![expired(f.id)]);
            }
            let s = f.pos;
            let dest = ar.a(tid).position_at(now);
            let step = (f.speed as f64 * (now - f.previous) as f64 / 1000.0
                / dist(s, dest).max(1.0))
            .min(1.0);
            let e = point_at(s, dest, step);
            if dest != f.end {
                let body = W::default()
                    .u32(f.id)
                    .i16(pyround(s.0) as i16)
                    .i16(pyround(s.1) as i16)
                    .i16(pyround(dest.0) as i16)
                    .i16(pyround(dest.1) as i16)
                    .done();
                packets.push(Packet::new(1562, body));
            }
            f.end = dest;
            f.pos = e;
            (s, e, returning && dist(e, dest) <= 1.0)
        } else {
            let span = (f.finish - f.begin).max(1) as f64;
            let s = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
            let e = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
            (s, e, now >= f.finish)
        };
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for enemy in ar.enemies(id, false) {
            let key = (enemy, ar.a(enemy).generation);
            if f.hits.contains(&key) {
                continue;
            }
            if let Some(h) = ar.actor_contact(start, end, enemy, f.previous, now, TANK_CONTACT_RADIUS) {
                contacts.push((h, enemy));
            }
        }
        contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (_, enemy) in contacts {
            if ar.projectile_blocked(id, enemy, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            f.hits.insert((enemy, ar.a(enemy).generation));
            packets.extend(Self::hit(ar, id, &f, enemy, now));
            if template == 390311 {
                packets.push(blown(f.id));
                return Some(packets);
            }
        }
        if reached || now >= f.finish {
            packets.push(expired(f.id));
            if template == 390401
                && ar.a(id).alive()
                && ar.a(id).generation == f.source_generation
            {
                let ctx_power = ds(f.context["power"].as_str().unwrap_or("0"));
                let r_start = (pyround(end.0) as f64, pyround(end.1) as f64);
                let my_pos = ar.a(id).position_at(now);
                packets.extend(ar.shoot(
                    id,
                    390411,
                    r_start,
                    my_pos,
                    now,
                    ctx_power * dl(".3"),
                    Shot {
                        school: School::Physical,
                        target: Some(id),
                        through_walls: true,
                        context: f.context.clone(),
                        attack_key: Some(f.attack_key),
                        ..Default::default()
                    },
                ));
            }
            return Some(packets);
        }
        f.previous = now;
        ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "night_energy" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                ar.qc(id, now + 3000, kind, json!(gen));
                Self::resource_delta(ar, id, 10)
            }
            "night_wound" => {
                let target = data[0].as_u64().unwrap_or(0) as u32;
                let tgen = data[1].as_u64().unwrap_or(0) as u32;
                let serial = data[2].as_u64().unwrap_or(0);
                let key = (target, tgen);
                let Some(mut wound) = st(ar, id).wounds.get(&key).cloned() else {
                    return vec![];
                };
                if wound.serial != serial
                    || !ar.has(target)
                    || !ar.a(target).alive()
                    || ar.a(target).generation != wound.target_generation
                    || ar.a(target).buff_versions.get(&390115).copied() != Some(wound.version)
                    || ar.a(target).buff_versions.get(&390117).copied() != Some(wound.dot_version)
                {
                    if st(ar, id).wounds.get(&key).map(|w| w.serial) == Some(serial) {
                        stm(ar, id).wounds.remove(&key);
                    }
                    return vec![];
                }
                let mut packets = Vec::new();
                if let Some(m) = ar.a(target).motion {
                    let begin = wound.previous.max(m.2);
                    let end = now.min(m.3);
                    if end > begin {
                        wound.distance +=
                            dist(ar.a(target).position_at(begin), ar.a(target).position_at(end));
                    }
                }
                wound.previous = now;
                let count = (wound.distance / 100.0).floor() as i64;
                wound.distance -= 100.0 * count as f64;
                for _ in 0..count {
                    let (dp, _) = ar.damage(
                        id,
                        wound.power * dl(".5"),
                        now,
                        Dmg {
                            target: Some(target),
                            school: School::True,
                            periodic: true,
                            ..Default::default()
                        },
                    );
                    packets.extend(dp);
                }
                if now >= wound.next_tick_at {
                    wound.next_tick_at += 1000;
                    let (dp, _) = ar.damage(
                        id,
                        wound.power * dl(".5"),
                        now,
                        Dmg {
                            target: Some(target),
                            periodic: true,
                            ..Default::default()
                        },
                    );
                    packets.extend(dp);
                }
                if now >= wound.end {
                    stm(ar, id).wounds.remove(&key);
                } else {
                    let next_due = (now + 20).min(wound.end);
                    stm(ar, id).wounds.insert(key, wound);
                    ar.qc(id, next_due, kind, data.clone());
                }
                packets
            }
            "night_trace" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let ver = data[1].as_i64().unwrap_or(0);
                let pos = (
                    data[2].as_f64().unwrap_or(0.0),
                    data[3].as_f64().unwrap_or(0.0),
                );
                if !ar.a(id).alive()
                    || ar.a(id).generation != gen
                    || !ar.has_buff(id, 390203, now)
                    || ar.a(id).buff_versions.get(&390203).copied() != Some(ver)
                {
                    return vec![];
                }
                let current = ar.a(id).position_at(now);
                let mut packets = Vec::new();
                if current != pos {
                    let (ident, pkt) = ar.add_object(id, 390211, current);
                    packets.push(pkt);
                    ar.qc(
                        id,
                        now + 500,
                        "night_trace_show",
                        json!([ident, current.0, current.1]),
                    );
                }
                ar.qc(
                    id,
                    now + 750,
                    kind,
                    json!([gen, ver, current.0, current.1]),
                );
                packets
            }
            "night_trace_show" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let pos = (
                    data[1].as_f64().unwrap_or(0.0),
                    data[2].as_f64().unwrap_or(0.0),
                );
                let mut packets = ar.remove_object(ident, false);
                let (new_id, pkt) = ar.add_object(id, 390212, pos);
                ar.q(id, now + 750, Kind::ObjectExpire(new_id));
                packets.push(pkt);
                packets
            }
            "night_cast" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let mut packets = ar.sync_speed(id, now);
                let start = ar.a(id).position_at(now);
                if cast.slot == 10 {
                    let angle = (cast.dest.1 - start.1).atan2(cast.dest.0 - start.0);
                    let ctx = json!({ "power": cast.power.to_string(), "ox": cast.origin.0, "oy": cast.origin.1 });
                    for deg in [0.0f64, -30.0, 30.0] {
                        let a = angle + deg.to_radians();
                        let dest = (
                            pyround(start.0 + 408.0 * a.cos()) as f64,
                            pyround(start.1 + 408.0 * a.sin()) as f64,
                        );
                        packets.extend(ar.shoot(
                            id,
                            390401,
                            start,
                            dest,
                            now,
                            cast.power * dl(".15"),
                            Shot {
                                school: School::Physical,
                                through_walls: true,
                                context: ctx.clone(),
                                ..Default::default()
                            },
                        ));
                    }
                } else {
                    let tid = cast.target;
                    if !ar.has(tid)
                        || !ar.a(tid).alive()
                        || ar.a(tid).generation != cast.target_generation
                    {
                        return packets;
                    }
                    packets.extend(ar.b(id, 390305, now, Some(tid)));
                    if !ar.has_buff(tid, 390305, now) {
                        return packets;
                    }
                    let ver = ar.a(tid).buff_versions.get(&390305).copied().unwrap_or(0);
                    let ch_serial = next_serial(ar, id);
                    stm(ar, id).channel = Some(ChannelCast {
                        serial: ch_serial,
                        power: cast.power,
                        origin: cast.origin,
                        generation: cast.generation,
                        target: tid,
                        target_generation: cast.target_generation,
                        version: ver,
                        end: now + 3000,
                    });
                    for t in [390301, 390302, 390303, 390304] {
                        packets.extend(ar.b(id, t, now, None));
                    }
                    for step in 1..=12 {
                        ar.qc(id, now + 250 * step, "night_ghost", json!(ch_serial));
                    }
                }
                packets
            }
            "night_ghost" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).channel.clone() else {
                    return vec![];
                };
                if cast.serial != serial
                    || !ar.a(id).alive()
                    || ar.a(id).generation != cast.generation
                    || !ar.has(cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                    || ar.a(cast.target).buff_versions.get(&390305).copied() != Some(cast.version)
                {
                    return vec![];
                }
                let my_pos = ar.a(id).position_at(now);
                let tpos = ar.a(cast.target).position_at(now);
                let ctx = json!({ "power": cast.power.to_string(), "ox": cast.origin.0, "oy": cast.origin.1 });
                let packets = ar.shoot(
                    id,
                    390311,
                    my_pos,
                    tpos,
                    now,
                    cast.power * dl(".5"),
                    Shot {
                        school: School::Physical,
                        target: Some(cast.target),
                        through_walls: true,
                        context: ctx,
                        ..Default::default()
                    },
                );
                if now >= cast.end {
                    stm(ar, id).channel = None;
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
        target_id: u32,
        now: i64,
    ) -> Packets {
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || now < ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0)
        {
            return vec![];
        }
        if matches!(slot, 0 | 10) && start == dest {
            return vec![];
        }
        let cost = match slot {
            0 => 0,
            1 => 15,
            2 => 60,
            10 => 25,
            _ => 0,
        };
        if ar.a(id).mp < cost || (slot == 10 && st(ar, id).r_count == 0) {
            return vec![];
        }
        if slot == 2 {
            let valid_enemy = ar.has(target_id)
                && ar.enemies(id, false).contains(&target_id)
                && dist(start, ar.a(target_id).position_at(now)) <= 480.0
                && team_visible(ar, id, target_id, now);
            if !valid_enemy {
                return vec![];
            }
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let mut packets = Self::resource_delta(ar, id, -cost);
        packets.extend(Self::break_stealth(ar, id, now));
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 25000,
            10 => 4000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let enhanced = ar.has_buff(id, 390204, now);
            if enhanced {
                packets.extend(ar.remove_buff(id, 390204, now, false));
            }
            let raw = power * if enhanced { dl(".75") } else { dl(".5") };
            packets.extend(ar.shoot(
                id,
                if enhanced { 390221 } else { 390100 },
                start,
                dest,
                now,
                raw,
                Shot {
                    school: School::Physical,
                    basic: true,
                    context: json!({ "power": power.to_string(), "ox": start.0, "oy": start.1 }),
                    ..Default::default()
                },
            ));
        } else if slot == 1 {
            for t in [390201, 390202, 390203, 390204] {
                packets.extend(ar.b(id, t, now, None));
            }
            let gen = ar.a(id).generation;
            let ver = ar.a(id).buff_versions.get(&390203).copied().unwrap_or(0);
            ar.qc(
                id,
                now + 500,
                "night_trace",
                json!([gen, ver, start.0, start.1]),
            );
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 390201, start, start, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.push(self.cooldown(ar, id, 0, true));
        } else {
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            if slot == 10 {
                let add = ar.skill_cooldown(id, 8000, None);
                {
                    let s = stm(ar, id);
                    s.r_count -= 1;
                    if s.r_next_charge == 0 {
                        s.r_next_charge = now + add;
                    }
                }
                packets.extend(ar.b(id, 390421, now, None));
            }
            let pos = if !stopped.is_empty() { body } else { start };
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
            }
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            let tgen = if slot == 2 {
                ar.a(target_id).generation
            } else {
                0
            };
            let skill = slot_id(slot);
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                slot,
                skill,
                dest,
                power,
                origin: start,
                generation: gen,
                target: if slot == 2 { target_id } else { 0 },
                target_generation: tgen,
            });
            ar.qc(id, now + 100, "night_cast", json!(serial));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(
                        id,
                        skill,
                        start,
                        dest,
                        if slot == 2 { target_id } else { 0 },
                        1,
                    )],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(ar.sync_speed(id, now));
            packets.extend(stopped);
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
