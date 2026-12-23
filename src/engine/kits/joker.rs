//! Port of `server/joker_actions.py` (`JokerActions` + summoned `JokerClone`).
//! kit: 10000071 Joker

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::RowExt;
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::num::{dl, ds, Dec, HitResult, School};
use super::super::protocol::{move_event, props, removed, Packet, Packets, Scene};
use super::hulu::{spawn_summon, summon_info, summon_snapshot, summon_stats, turret};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 451100), (1, 451201), (2, 451301), (10, 451401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Mark {
    serial: u64,
    target_generation: u32,
    generation: u32,
    power: Dec,
    version: Option<i64>,
    distance: f64,
    pos: P,
    end: i64,
}

#[derive(Default)]
struct State {
    e_count: i64,
    e_next_charge: i64,
    passive_ready_at: i64,
    marks: IndexMap<u32, Mark>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Joker;

impl Joker {
    fn visibility(ar: &mut Arena, id: u32, now: i64) {
        let v = ar.has_buff(id, 451403, now) && !ar.buff_types(id, now).contains(&32);
        ar.am(id).info.extra.insert("untargetable".into(), json!(v));
    }

    fn proc_(ar: &mut Arena, id: u32, now: i64, generation: u32) -> Packets {
        if !ar.a(id).alive() || generation != ar.a(id).generation || now < st(ar, id).passive_ready_at {
            return vec![];
        }
        stm(ar, id).passive_ready_at = now + 250;
        let heal = ar.a(id).max_hp * dl(".08");
        let mut packets = ar.restore_hp(id, heal, now);
        let next = st(ar, id).e_next_charge;
        if next != 0 {
            stm(ar, id).e_next_charge = now + pyround(((next - now).max(0)) as f64 * 0.92);
        }
        for slot in [2u8, 10] {
            let c = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
            ar.am(id).cooldowns.insert(slot, now + pyround(((c - now).max(0)) as f64 * 0.92));
        }
        for slot in [1u8, 2, 10] {
            packets.push(Joker.cooldown(ar, id, slot, false));
        }
        packets
    }

    fn area(ar: &mut Arena, id: u32, pos: P, power: Dec, ratio: Dec, generation: u32, now: i64, slow: bool) -> Packets {
        let mut packets = Vec::new();
        let camp = ar.a(id).camp;
        for t in ar.ids() {
            if !ar.has(t) {
                continue;
            }
            if ar.a(t).alive() && ar.a(t).camp != camp && dist(pos, ar.a(t).position_at(now)) <= 144.0 {
                packets.extend(ar.damage(id, power * ratio, now, Dmg::to(t)).0);
                if slow {
                    packets.extend(ar.b(id, 451204, now, Some(t)));
                }
                packets.extend(Self::proc_(ar, id, now, generation));
            }
        }
        packets
    }
}

impl Kit for Joker {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn bot_e_next_charge(&self, ar: &Arena, id: u32) -> Option<i64> {
        Some(st(ar, id).e_next_charge)
    }
    fn name(&self) -> &'static str {
        "JokerActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { e_count: 3, ..Default::default() })
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let mut b = props(slot_id(slot), slot, if slot == 1 { s.e_count as i8 } else { -1 }, end, if slot == 1 { s.e_next_charge.max(0) as u64 } else { 0 });
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.am(id).info.extra.insert("untargetable".into(), json!(false));
        let mut p = ar.b(id, 451101, now, None);
        p.extend(ar.b(id, 451102, now, None));
        p
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, now: i64, _expired: bool, _existed: bool) -> Packets {
        if template == 451403 {
            Joker::visibility(ar, id, now);
        }
        vec![]
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        Joker::visibility(ar, id, now);
        let mut packets = Vec::new();
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let add = ar.skill_cooldown(id, 8000, None);
            let s = stm(ar, id);
            s.e_count = (s.e_count + 1).min(3);
            s.e_next_charge = if s.e_count < 3 { s.e_next_charge + add } else { 0 };
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template != 451301 {
            return vec![];
        }
        let mut packets = Joker::proc_(ar, id, now, f.source_generation);
        packets.extend(ar.b(id, 451302, now, Some(target)));
        if !ar.has_buff(target, 451302, now) || ar.a(target).buff_sources.get(&451302) != Some(&id) {
            return packets;
        }
        let tg = ar.a(target).generation;
        let version = ar.a(target).buff_versions.get(&451302).copied();
        let pos = ar.a(target).position_at(now);
        let serial = {
            let s = stm(ar, id);
            s.serial += 1;
            let serial = s.serial;
            s.marks.insert(target, Mark { serial, target_generation: tg, generation: f.source_generation, power: f.power, version, distance: 0.0, pos, end: 0 });
            serial
        };
        ar.qc(id, now + 500, "joker_tear_start", json!({"target": target, "mark": serial}));
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, _now: i64) -> Packets {
        stm(ar, id).marks.shift_remove(&target);
        vec![]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "joker_box" => {
                let pos = (data["pos"][0].as_f64().unwrap_or(0.0), data["pos"][1].as_f64().unwrap_or(0.0));
                let mut p = ar.remove_object(data["id"].as_u64().unwrap_or(0) as u32, true);
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let gen = data["generation"].as_u64().unwrap_or(0) as u32;
                p.extend(Joker::area(ar, id, pos, power, dl("3.54"), gen, now, true));
                p
            }
            "joker_tear_start" | "joker_tear" => {
                let t = data["target"].as_u64().unwrap_or(0) as u32;
                let serial = data["mark"].as_u64().unwrap_or(0);
                if !ar.has(t) || !ar.a(t).alive() {
                    return vec![];
                }
                match st(ar, id).marks.get(&t) {
                    Some(m) if m.serial == serial && m.target_generation == ar.a(t).generation => {}
                    _ => return vec![],
                }
                let mut packets;
                if kind == "joker_tear_start" {
                    if ar.a(t).buff_versions.get(&451302).copied() != st(ar, id).marks[&t].version {
                        return vec![];
                    }
                    packets = ar.b(id, 345303, now, Some(t));
                    if !ar.has_buff(t, 345303, now) {
                        return packets;
                    }
                    let (v, pos) = (ar.a(t).buff_versions.get(&345303).copied(), ar.a(t).position_at(now));
                    let m = stm(ar, id).marks.get_mut(&t).unwrap();
                    m.version = v;
                    m.pos = pos;
                    m.end = now + 3000;
                } else {
                    let (version, end) = (st(ar, id).marks[&t].version, st(ar, id).marks[&t].end);
                    if ar.a(t).buff_versions.get(&345303).copied() != version || now > end {
                        return vec![];
                    }
                    packets = Vec::new();
                    let pos = ar.a(t).position_at(now);
                    let (count, power, generation) = {
                        let m = stm(ar, id).marks.get_mut(&t).unwrap();
                        m.distance += dist(m.pos, pos);
                        m.pos = pos;
                        let count = (m.distance / 24.0).floor();
                        m.distance -= count * 24.0;
                        (count as i64, m.power, m.generation)
                    };
                    for _ in 0..count {
                        if !ar.a(t).alive() {
                            break;
                        }
                        packets.extend(ar.damage(id, power * dl(".36"), now, Dmg { target: Some(t), school: School::True, periodic: true, ..Default::default() }).0);
                        packets.extend(Joker::proc_(ar, id, now, generation));
                    }
                }
                let end = st(ar, id).marks.get(&t).map(|m| m.end).unwrap_or(0);
                if now < end {
                    ar.qc(id, (now + 20).min(end), "joker_tear", json!({"target": t, "mark": serial}));
                } else {
                    stm(ar, id).marks.shift_remove(&t);
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if !ar.geometry.inside(dest) || (matches!(slot, 0 | 2 | 10) && start == dest) || (slot == 1 && (st(ar, id).e_count == 0 || dist(start, dest) > 600.0)) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 1000,
            2 => 25000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = ar.remove_buff(id, 451403, now, false);
        if slot == 0 || slot == 2 {
            let raw = power * if slot != 0 { dl("4.12") } else { Dec::ONE };
            packets.extend(ar.shoot(id, slot_id(slot) as i64, start, dest, now, raw, Shot { basic: slot == 0, through_walls: slot == 2, power: Some(power), ..Default::default() }));
            packets.push(self.cooldown(ar, id, slot, false));
            return packets;
        }
        packets.push(Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 0)], ..Default::default() }.packet());
        if slot == 1 {
            stm(ar, id).e_count -= 1;
            if st(ar, id).e_next_charge == 0 {
                let c = ar.skill_cooldown(id, 8000, None);
                stm(ar, id).e_next_charge = now + c;
            }
            let (ident, packet) = ar.add_object(id, 451201, dest);
            packets.push(packet);
            let gen = ar.a(id).generation;
            ar.qc(id, now + 1000, "joker_box", json!({"id": ident, "pos": [dest.0, dest.1], "power": power.to_string(), "generation": gen}));
        } else {
            let stats = summon_stats(ar, id, now, &[("iHp", ar.a(id).max_hp.to_string())]);
            let gen = ar.a(id).generation;
            let (tank, name) = (ar.a(id).info.tank_id, ar.a(id).info.name.clone());
            let info = summon_info(ar, id, 451401, tank, &name, &[("source_generation", json!(gen))]);
            let ident = ar.new_id(5);
            let camp = ar.a(id).camp;
            spawn_summon(ar, ident, info, camp, start, &JokerClone, stats, false);
            let shield = super::super::num::ceil_i(ar.a(ident).shields.iter().filter(|s| s.expires_ms > now).map(|s| s.remaining).sum::<Dec>());
            packets.push(summon_snapshot(ar, ident, 451401, shield, now));
            packets.extend(JokerClone.on_spawn(ar, ident, now));
            let d = ar.blink_destination(id, start, point_at(start, dest, (336.0 / dist(start, dest)).min(1.0)));
            {
                let a = ar.am(id);
                a.position = d;
                a.motion = None;
            }
            packets.push(Scene { moves: vec![move_event(d, 0, 5, id)], ..Default::default() }.packet());
            packets.extend(ar.b(id, 451403, now, None));
            Joker::visibility(ar, id, now);
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}

#[derive(Default)]
struct CloneState {
    received: Dec,
    exploded: bool,
}

pub struct JokerClone;

impl Kit for JokerClone {
    fn name(&self) -> &'static str {
        "JokerClone"
    }
    fn slots(&self) -> &'static [u8] {
        &[]
    }
    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<CloneState>::default()
    }
    fn no_speed_sync(&self) -> bool {
        true
    }
    fn respawn_override(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Option<Packets> {
        Some(turret::respawn(ar, id, now, generation))
    }
    fn cast(&self, _ar: &mut Arena, _id: u32, _slot: u8, _start: P, _dest: P, _target: u32, _now: i64) -> Packets {
        vec![]
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.qc(id, now + 2000, "joker_clone_end", json!({}));
        vec![]
    }

    fn on_damage(&self, ar: &mut Arena, id: u32, _source: u32, hit: &HitResult, now: i64, _school: School, _reflected: bool, _ap: Dec) -> Packets {
        ar.am(id).st_mut::<CloneState>().received += hit.hp_loss;
        let owner = ar.a(id).info.int("owner") as u32;
        let sg = ar.a(id).info.int("source_generation") as u32;
        let step = ar.a(id).max_hp * dl(".08");
        if ar.has(owner)
            && ar.a(owner).alive()
            && ar.a(owner).generation == sg
            && now >= ar.a(owner).st::<State>().passive_ready_at
            && ar.a(id).st::<CloneState>().received >= step
        {
            ar.am(id).st_mut::<CloneState>().received -= step;
            return Joker::proc_(ar, owner, now, sg);
        }
        vec![]
    }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, now: i64) -> Packets {
        if !(was_alive && !ar.a(id).alive() && !ar.a(id).st::<CloneState>().exploded) {
            return vec![];
        }
        ar.am(id).st_mut::<CloneState>().exploded = true;
        let owner = ar.a(id).info.int("owner") as u32;
        let sg = ar.a(id).info.int("source_generation") as u32;
        let pos = ar.a(id).position_at(now);
        let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, 451411, pos, pos, 0, 0)], ..Default::default() }.packet()];
        let power = ar.a(id).stats.dec("iAttack");
        packets.extend(Joker::area(ar, owner, pos, power, dl("2.7"), sg, now, false));
        packets.push(removed(id));
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, _data: &Value) -> Packets {
        if kind == "joker_clone_end" && ar.a(id).alive() {
            return ar.commit_hp(id, Dec::ZERO, now, false);
        }
        vec![]
    }
}
