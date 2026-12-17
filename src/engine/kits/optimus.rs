//! Port of `server/optimus_actions.py` (live rage, independent sword area and timed melee form).
//! kit: 10000062 Optimus

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::geometry::{dist, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{in_cone, in_strip, piercing_step};
use super::super::num::{d, dl, ds, to_f64, Dec, School};
use super::super::protocol::{move_event, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 819010), (1, 819021), (2, 819031), (10, 819041)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Sword {
    serial: u64,
    obj_id: u32,
    pos: P,
    power: Dec,
    generation: u32,
    end: i64,
}

struct Dash {
    serial: u64,
    previous: i64,
    hits: Vec<(u32, u32)>,
    power: Dec,
}

struct State {
    form: Option<u64>,
    swing: u32,
    swords: Vec<Sword>,
    proc_locks: HashMap<(u32, u32), i64>,
    dash: Option<Dash>,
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

pub struct Optimus;

impl Optimus {
    fn res(ar: &mut Arena, id: u32, delta: i64, now: i64) -> Packets {
        if ar.in_stasis(id) {
            return vec![];
        }
        let old = ar.a(id).mp;
        let new_mp = (old + delta).clamp(0, 200);
        ar.am(id).mp = new_mp;
        if old != new_mp {
            let mut p = vec![Scene { mp: vec![W::default().u32(id).i32(new_mp as i32).done()], ..Default::default() }.packet()];
            p.extend(ar.sync_speed(id, now));
            p
        } else {
            vec![]
        }
    }

    fn hit(ar: &mut Arena, id: u32, target: u32, power: Dec, now: i64, basic: bool, school: School, current: bool) -> Packets {
        let before = ar.a(target).hp;
        let key = (target, ar.a(target).generation);
        let proc_ = basic && st(ar, id).proc_locks.get(&key).copied().unwrap_or(0) <= now;
        let (mut packets, lost) = ar.damage(id, power, now, Dmg { target: Some(target), basic, school, ..Default::default() });
        if lost && current && ar.a(id).alive() {
            packets.extend(Self::res(ar, id, if basic { 5 } else { 25 }, now));
        }
        if proc_ && lost {
            stm(ar, id).proc_locks.insert(key, now + 6000);
            packets.extend(ar.damage(id, before * dl(".1"), now, Dmg { target: Some(target), school: School::True, basic: true, ..Default::default() }).0);
            packets.extend(ar.b(id, 8190113, now, Some(target)));
        }
        packets
    }

    fn end_form(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if stm(ar, id).form.take().is_none() {
            return vec![];
        }
        let cd = ar.skill_cooldown(id, 25000, Some(2));
        ar.am(id).cooldowns.insert(2, now + cd);
        let mut packets = Vec::new();
        for t in [8190311, 8190312, 8190315, 8190316, 8190114, 8190115] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.extend(ar.b(id, 8190321, now, None));
        packets.push(self.cooldown(ar, id, 0, true));
        packets.push(self.cooldown(ar, id, 2, false));
        packets
    }

    fn sword_area(ar: &mut Arena, id: u32, pos: P, gen: u32, end: i64, now: i64) -> Packets {
        let mut packets = Vec::new();
        let camp = ar.a(id).camp;
        let dur = 550.min(end - now);
        for t in ar.ids() {
            if !ar.has(t) || !ar.a(t).alive() || dist(pos, ar.a(t).position_at(now)) > 192.0 {
                continue;
            }
            let template = if t == id && ar.a(id).generation == gen {
                8190421
            } else if ar.a(t).camp == camp {
                8190422
            } else {
                8190423
            };
            packets.extend(ar.buff(id, template, now, Some(t), Some(dur), None, false));
        }
        packets
    }
}

impl Kit for Optimus {
    fn bot_in_melee_form(&self, ar: &Arena, id: u32) -> bool { st(ar, id).form.is_some() }

    fn bot_basic_range(&self, ar: &Arena, id: u32, _now: i64) -> Option<f64> {
        st(ar, id).form.is_some().then_some(216.0)
    }

    fn bot_desired_range(&self, ar: &Arena, id: u32, _now: i64) -> Option<f64> {
        Some(if st(ar, id).form.is_some() { 150.0 } else { 330.0 })
    }

    fn bot_structure_choices(&self, ar: &Arena, id: u32, _dest: P, _now: i64) -> Vec<(u8, P, u32)> {
        if st(ar, id).form.is_none() && ar.a(id).mp >= 100 { vec![(2, ar.a(id).position, id)] } else { vec![] }
    }
    fn name(&self) -> &'static str {
        "OptimusActions"
    }
    fn bot_has_pending_action(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).dash.is_some()
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { form: None, swing: 819012, swords: Vec::new(), proc_locks: HashMap::new(), dash: None, serial: 0 })
    }

    fn bot_is_busy(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).dash.is_some()
    }

    fn bot_has_swords(&self, ar: &Arena, id: u32) -> bool {
        !st(ar, id).swords.is_empty()
    }

    fn bot_sword_endpoint(&self, ar: &Arena, id: u32, dest: P, now: i64) -> Option<P> {
        let pos = ar.a(id).position_at(now);
        let gen = ar.a(id).generation;
        let chosen = st(ar, id)
            .swords
            .iter()
            .filter(|s| s.end > now && s.generation == gen && in_strip(s.pos, pos, dest, 480.0, 72.0))
            .min_by(|a, b| dist(pos, a.pos).total_cmp(&dist(pos, b.pos)))?;
        Some(ar.move_destination(id, pos, chosen.pos))
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, now: i64) -> Option<Packets> {
        Some(Self::res(ar, id, delta, now))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let skill = if slot == 0 && s.form.is_some() { s.swing } else { slot_id(slot) };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        ar.cooldown_packet(id, skill, slot, end, changed)
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if attrs.contains(&10) && ar.has_buff(id, 8190101, now) {
            dl(".5") * d(ar.a(id).mp) / d(200)
        } else {
            Dec::ZERO
        }
    }

    fn speed_override(&self, ar: &Arena, id: u32, now: i64) -> Option<i64> {
        let mut base = ar.speed_base(id, now);
        if !ar.buff_types(id, now).contains(&36) && ar.has_buff(id, 8190102, now) {
            let bonus = d(ar.a(id).stat_i("iSpeed")) * dl(".5") * d(ar.a(id).mp) / d(200);
            base += pyround(to_f64(bonus));
        }
        Some(base)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.am(id).mp = 0;
        {
            let s = stm(ar, id);
            s.form = None;
            s.dash = None;
            s.swing = 819012;
            s.proc_locks.clear();
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 600, "optimus_rage", json!([gen]));
        let mut packets = vec![Scene { mp: vec![W::default().u32(id).i32(0).done()], ..Default::default() }.packet(), self.cooldown(ar, id, 0, true)];
        for t in 8190101..8190108 {
            packets.extend(ar.b(id, t, now, None));
        }
        packets
    }

    fn on_damage(&self, ar: &mut Arena, id: u32, _source: u32, hit: &super::super::num::HitResult, now: i64, _school: School, _reflected: bool, _attacker_ap: Dec) -> Packets {
        if ar.a(id).alive() && hit.hp_loss > Dec::ZERO { Self::res(ar, id, 5, now) } else { vec![] }
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        Some(piercing_step(
            ar,
            id,
            f,
            now,
            &|ar, id, f, t, n| {
                let current = ar.a(id).alive() && ar.a(id).generation == f.source_generation;
                Self::hit(ar, id, t, f.raw, n, true, School::Physical, current)
            },
            false,
            TANK_CONTACT_RADIUS,
        ))
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        stm(ar, id).dash = None;
        if !ar.a(id).alive() { self.end_form(ar, id, now) } else { vec![] }
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "optimus_rage" => {
                if !ar.a(id).alive() || data[0].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 600, kind, data.clone());
                Self::res(ar, id, -5, now)
            }
            "optimus_sword_land" => {
                let serial = data["cast"].as_u64().unwrap_or(0);
                let Some((old_id, pos, power, gen)) = st(ar, id).swords.iter().find(|s| s.serial == serial).map(|s| (s.obj_id, s.pos, s.power, s.generation)) else {
                    return vec![];
                };
                let mut packets = ar.remove_object(old_id, false);
                let (new_id, packet) = ar.add_object(id, 8190412, pos);
                let end = now + 2000;
                if let Some(sw) = stm(ar, id).swords.iter_mut().find(|s| s.serial == serial) {
                    sw.obj_id = new_id;
                    sw.end = end;
                }
                packets.push(packet);
                for t in ar.enemies(id, true) {
                    if !ar.has(t) {
                        continue;
                    }
                    if dist(pos, ar.a(t).position_at(now)) <= 192.0 {
                        let current = ar.a(id).alive() && ar.a(id).generation == gen;
                        packets.extend(Self::hit(ar, id, t, power * dl("1.88"), now, false, School::Physical, current));
                    }
                }
                packets.extend(Self::sword_area(ar, id, pos, gen, end, now));
                ar.qc(id, now + 500, "optimus_area", json!({"cast": serial}));
                packets
            }
            "optimus_area" => {
                let serial = data["cast"].as_u64().unwrap_or(0);
                let Some((obj_id, pos, gen, end)) = st(ar, id).swords.iter().find(|s| s.serial == serial).map(|s| (s.obj_id, s.pos, s.generation, s.end)) else {
                    return vec![];
                };
                if now >= end {
                    stm(ar, id).swords.retain(|s| s.serial != serial);
                    return ar.remove_object(obj_id, false);
                }
                ar.qc(id, now + 500, kind, data.clone());
                Self::sword_area(ar, id, pos, gen, end, now)
            }
            "optimus_form_end" => {
                if st(ar, id).form == data["form"].as_u64() { self.end_form(ar, id, now) } else { vec![] }
            }
            "optimus_dash" => {
                if st(ar, id).dash.as_ref().map(|d| d.serial) != data["cast"].as_u64() || !ar.a(id).alive() {
                    return vec![];
                }
                let previous = st(ar, id).dash.as_ref().unwrap().previous;
                let (start, end) = (ar.a(id).position_at(previous), ar.a(id).position_at(now));
                let mut packets = Vec::new();
                for t in ar.enemies(id, false) {
                    if !ar.has(t) {
                        continue;
                    }
                    let key = (t, ar.a(t).generation);
                    if st(ar, id).dash.as_ref().map_or(false, |d| d.hits.contains(&key)) {
                        continue;
                    }
                    if ar.actor_contact(start, end, t, previous, now, TANK_CONTACT_RADIUS).is_none() {
                        continue;
                    }
                    let power = {
                        let d = stm(ar, id).dash.as_mut().unwrap();
                        d.hits.push(key);
                        d.power
                    };
                    packets.extend(ar.b(id, 8190222, now, Some(t)));
                    packets.extend(Self::hit(ar, id, t, power * dl("1.96"), now, false, School::Physical, true));
                }
                match ar.a(id).motion {
                    Some(m) if now < m.3 => {
                        if let Some(d) = stm(ar, id).dash.as_mut() {
                            d.previous = now;
                        }
                        ar.qc(id, (now + 20).min(m.3), kind, data.clone());
                    }
                    _ => stm(ar, id).dash = None,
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
        if ((slot == 0 || slot == 1) && start == dest) || (slot == 2 && (st(ar, id).form.is_some() || ar.a(id).mp < 100)) {
            return vec![];
        }
        if slot == 10 && (!ar.geometry.inside(dest) || dist(start, dest) > 480.0) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 0,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = Vec::new();
        if slot == 0 {
            if st(ar, id).form.is_none() {
                let mut p = ar.shoot(id, 819010, start, dest, now, power, Shot::physical_basic());
                p.push(self.cooldown(ar, id, 0, false));
                return p;
            }
            let skill = st(ar, id).swing;
            packets.push(Scene { skills: vec![ar.skill_ev(id, skill, start, dest, 0, 0)], ..Default::default() }.packet());
            for t in ar.enemies(id, true) {
                if !ar.has(t) {
                    continue;
                }
                if in_cone(ar.a(t).position_at(now), start, dest, 216.0, 180.0) {
                    packets.extend(Self::hit(ar, id, t, power, now, true, School::True, true));
                    packets.extend(ar.b(id, 8190116, now, Some(t)));
                }
            }
            stm(ar, id).swing = if skill == 819012 { 819013 } else { 819012 };
            packets.push(self.cooldown(ar, id, 0, true));
        } else if slot == 1 {
            packets.push(Scene { skills: vec![ar.skill_ev(id, 819021, start, dest, 0, 0)], ..Default::default() }.packet());
            for t in ar.enemies(id, true) {
                if !ar.has(t) {
                    continue;
                }
                if in_strip(ar.a(t).position_at(now), start, dest, 480.0, 72.0) {
                    packets.extend(Self::hit(ar, id, t, power * dl("1.46"), now, false, School::Physical, true));
                    packets.extend(ar.b(id, 8190214, now, Some(t)));
                }
            }
            packets.extend(ar.b(id, 8190215, now, None));
            let gen = ar.a(id).generation;
            let chosen = st(ar, id)
                .swords
                .iter()
                .filter(|s| s.end > now && s.generation == gen && in_strip(s.pos, start, dest, 480.0, 72.0))
                .min_by(|a, b| dist(start, a.pos).partial_cmp(&dist(start, b.pos)).unwrap())
                .map(|s| s.pos);
            if let Some(pos) = chosen {
                if !pk_finished(ar) {
                    let duration = ar.set_motion(id, start, pos, 960, now, 3, false);
                    ar.am(id).forced_until = now + duration;
                    let serial = {
                        let s = stm(ar, id);
                        s.serial += 1;
                        s.dash = Some(Dash { serial: s.serial, previous: now, hits: Vec::new(), power });
                        s.serial
                    };
                    packets.extend(ar.buff(id, 8190221, now, None, Some(duration), None, false));
                    let m1 = ar.a(id).motion.unwrap().1;
                    packets.push(Scene { moves: vec![move_event(m1, 960, 3, id)], ..Default::default() }.packet());
                    ar.qc(id, now + duration.min(20), "optimus_dash", json!({"cast": serial}));
                }
            }
        } else if slot == 10 {
            let (ident, packet) = ar.add_object(id, 8190411, dest);
            let gen = ar.a(id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.swords.push(Sword { serial: s.serial, obj_id: ident, pos: dest, power, generation: gen, end: now + 2500 });
                s.serial
            };
            packets.push(packet);
            ar.qc(id, now + 500, "optimus_sword_land", json!({"cast": serial}));
        } else {
            packets.extend(Self::res(ar, id, -100, now));
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.form = Some(s.serial);
                s.swing = 819012;
                s.serial
            };
            packets.push(Scene { skills: vec![ar.skill_ev(id, 819031, start, start, id, 0)], ..Default::default() }.packet());
            for t in ar.enemies(id, true) {
                if !ar.has(t) {
                    continue;
                }
                let distance = dist(start, ar.a(t).position_at(now));
                if distance <= 216.0 {
                    let raw = power * (dl("3.37") - dl("1.685") * ds(&distance.to_string()) / d(216));
                    packets.extend(Self::hit(ar, id, t, raw, now, false, School::Physical, true));
                    for b in [8190313, 8190317] {
                        packets.extend(ar.b(id, b, now, Some(t)));
                    }
                }
            }
            for b in [8190311, 8190312, 8190315, 8190316] {
                packets.extend(ar.b(id, b, now, None));
            }
            packets.push(self.cooldown(ar, id, 0, true));
            ar.qc(id, now + 8000, "optimus_form_end", json!({"form": serial}));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
