//! Port of `server/nezha_actions.py` (`NezhaActions`).
//! kit: 10000082 Nezha

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::Row;
use super::super::geometry::{circle_contact, dist, point_at, pyround, P};
use super::super::melee::{aimed, piercing_step};
use super::super::num::{ceil_i, dl, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, blown, expired, move_event, props, skill_event};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 356100), (1, 356201), (2, 356301), (10, 356401)];
const FORM_BUFFS: [i64; 10] = [356303, 356305, 356306, 356307, 356308, 356309, 356310, 356311, 356324, 356325];

fn slot_base(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    skill: u32,
    dest: P,
    power: Dec,
    object: Option<u32>,
}

#[derive(Clone)]
struct FormState {
    serial: u64,
    dest: P,
    object: u32,
    power: Dec,
    landed: bool,
    count: i64,
    max_hp: Dec,
    was_immune: bool,
    was_untargetable: bool,
}

#[derive(Clone)]
struct RingCast {
    hits: HashSet<(u32, u32)>,
    caught: bool,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    form: Option<FormState>,
    e_follow: Option<u64>,
    passive_ready_at: i64,
    rings: HashMap<u64, RingCast>,
    chains: HashMap<u64, HashSet<(u32, u32)>>,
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

pub struct Nezha;

impl Nezha {
    fn skill_for(ar: &Arena, id: u32, slot: u8) -> u32 {
        let s = st(ar, id);
        if slot == 1 && s.e_follow.is_some() {
            return 356211;
        }
        if s.form.as_ref().map_or(false, |f| f.landed) {
            return match slot {
                0 => 356601,
                1 => 356221,
                2 => 356301,
                10 => 356411,
                _ => 0,
            };
        }
        slot_base(slot)
    }

    fn protection(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut p = ar.buff(id, 356111, now, None, None, None, false);
        p.extend(ar.buff(id, 356112, now, None, None, None, false));
        p
    }

    fn vanished(ar: &Arena, id: u32) -> bool {
        st(ar, id).form.as_ref().map_or(false, |f| !f.landed)
    }

    fn max_hp_packet(ar: &mut Arena, id: u32) -> Packet {
        let mhp = ceil_i(ar.a(id).max_hp);
        ar.am(id).info.extra.insert("max_hp".into(), json!(mhp));
        let acct = ar.a(id).info.acct_id;
        Packet::new(1560, W::default().u32(acct).u8(3).i32(mhp as i32).done())
    }

    fn end_form(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(form) = stm(ar, id).form.take() else {
            return vec![];
        };
        ar.am(id).info.extra.insert("untargetable".into(), json!(form.was_untargetable));
        ar.am(id).info.extra.insert("damage_immune".into(), json!(form.was_immune));
        ar.am(id).max_hp = form.max_hp;
        let cd = now + ar.skill_cooldown(id, 30000, Some(2));
        ar.am(id).cooldowns.insert(2, cd);
        let mut packets = ar.remove_object(form.object, false);
        packets.push(Self::max_hp_packet(ar, id));
        if ar.a(id).hp > ar.a(id).max_hp {
            let mhp = ar.a(id).max_hp;
            packets.extend(ar.commit_hp(id, mhp, now, false));
        }
        for t in FORM_BUFFS.iter().copied().chain(std::iter::once(356302)) {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        for s in [0u8, 1, 2, 10] {
            packets.push(Nezha.cooldown(ar, id, s, true));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn end_follow(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).e_follow = None;
        let mut packets = ar.remove_buff(id, 356205, now, false);
        packets.push(Nezha.cooldown(ar, id, 1, true));
        packets.push(Nezha.cooldown(ar, id, 1, false));
        packets
    }

    fn directions(start: P, dest: P, angles: &[i64]) -> Vec<P> {
        let angle = (dest.1 - start.1).atan2(dest.0 - start.0);
        angles
            .iter()
            .map(|&a| {
                let rad = angle + (a as f64).to_radians();
                (pyround(start.0 + 480.0 * rad.cos()) as f64, pyround(start.1 + 480.0 * rad.sin()) as f64)
            })
            .collect()
    }

    fn root(ar: &mut Arena, id: u32, target: u32, now: i64, chain_id: u64) -> Packets {
        let key = (target, ar.a(target).generation);
        if st(ar, id).chains.get(&chain_id).map_or(false, |v| v.contains(&key))
            || ar.has_buff(target, 356403, now)
        {
            return vec![];
        }
        let mut packets = ar.buff(id, 356402, now, Some(target), None, None, false);
        if !ar.has_buff(target, 356402, now) || ar.a(target).buff_sources.get(&356402) != Some(&id) {
            return packets;
        }
        stm(ar, id).chains.entry(chain_id).or_default().insert(key);
        packets.extend(ar.buff(id, 356403, now, Some(target), None, None, false));
        let ver = ar.a(target).buff_versions.get(&356402).copied().unwrap_or(0);
        ar.qc(id, now + 1000, "nezha_spread", json!([chain_id, target, key.1, ver]));
        packets
    }

    fn bullet_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.basic {
            let crit = f.template == 356601;
            return ar
                .damage(
                    id,
                    f.raw,
                    now,
                    Dmg { target: Some(target), basic: true, critical_handled: crit, critical_display: crit, ..Default::default() },
                )
                .0;
        }
        if matches!(f.template, 356401 | 356411) {
            let mut pkts = ar.damage(id, f.raw, now, Dmg { target: Some(target), ..Default::default() }).0;
            let chain_id = f.context.as_u64().unwrap_or(0);
            pkts.extend(Self::root(ar, id, target, now, chain_id));
            return pkts;
        }
        let ring_id = f.context.as_u64().unwrap_or(0);
        let key = (target, ar.a(target).generation);
        let already = st(ar, id).rings.get(&ring_id).map_or(false, |r| r.hits.contains(&key));
        let raw = if already { f.raw * dl(".2") } else { f.raw };
        if let Some(r) = stm(ar, id).rings.get_mut(&ring_id) {
            r.hits.insert(key);
        }
        let mut pkts = ar.damage(id, raw, now, Dmg { target: Some(target), ..Default::default() }).0;
        pkts.extend(ar.buff(id, 356202, now, Some(target), None, None, false));
        pkts
    }

    fn return_ring(ar: &mut Arena, id: u32, f: &Flight, pos: P, now: i64) -> Packets {
        if !ar.a(id).alive() || ar.a(id).generation != f.source_generation {
            return vec![];
        }
        let dest = ar.a(id).position_at(now);
        ar.shoot(id, 356501, pos, dest, now, Dec::ZERO, Shot {
                school: School::Physical,
                through_walls: true,
                target: Some(id),
                context: f.context.clone(),
                ..Default::default()
            })
    }
}

impl Kit for Nezha {
    fn name(&self) -> &'static str { "NezhaActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let end = if (slot == 1 && s.e_follow.is_some()) || (slot == 2 && s.form.is_some()) {
            0
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64
        };
        let body = props(Self::skill_for(ar, id, slot), slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.ready = None;
        s.form = None;
        s.e_follow = None;
        s.passive_ready_at = 0;
        let mut packets = Vec::new();
        for t in [356101, 356102, 356103] {
            packets.extend(ar.buff(id, t, now, None, None, None, false));
        }
        for s in [0u8, 1, 10] {
            packets.push(self.cooldown(ar, id, s, true));
        }
        packets
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if attrs.contains(&1) && ar.has_buff(id, 356325, now) {
            let stacks = ar.a(id).buff_stacks.get(&356325).copied().unwrap_or(0);
            -(dl(".1") * Dec::from(stacks))
        } else {
            Dec::ZERO
        }
    }

    fn stat_loan(&self, ar: &Arena, id: u32, key: &str, now: i64) -> Dec {
        if key == "iAttack" && ar.has_buff(id, 356325, now) {
            if let Some(f) = st(ar, id).form.as_ref().filter(|f| f.landed) {
                return f.power * dl(".15") * Dec::from(f.count);
            }
        }
        Dec::ZERO
    }

    fn before_damage_raw(&self, ar: &Arena, id: u32, raw: Dec, _target: u32, _basic: bool, now: i64) -> Dec {
        if ar.has_buff(id, 356121, now) {
            let stacks = ar.a(id).buff_stacks.get(&356121).copied().unwrap_or(0);
            raw * (Dec::ONE + dl(".1") * Dec::from(stacks))
        } else {
            raw
        }
    }

    fn on_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        hit: &super::super::num::HitResult,
        now: i64,
        _school: School,
        _reflected: bool,
        _attacker_ap: Dec,
    ) -> Packets {
        if ar.a(id).alive() && hit.hp_loss > Dec::ZERO {
            ar.buff(id, 356121, now, None, None, None, false)
        } else {
            vec![]
        }
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, _template: i64, now: i64) -> Packets {
        if !ar.a(id).alive() || now < st(ar, id).passive_ready_at {
            return vec![];
        }
        stm(ar, id).passive_ready_at = now + 3000;
        let missing = ar.a(id).max_hp - ar.a(id).hp;
        let mut packets = ar.restore_hp(id, missing * dl(".1"), now);
        for (slot, amt) in [(1u8, 800i64), (10, 800), (2, 3000)] {
            let cur = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
            ar.am(id).cooldowns.insert(slot, now.max(cur - amt));
            packets.push(self.cooldown(ar, id, slot, false));
        }
        packets
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        Self::vanished(ar, id) || st(ar, id).ready.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if Self::vanished(ar, id) { Some(0) } else { None }
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        Self::vanished(ar, id)
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        Self::vanished(ar, id) && ar.a(source).camp != ar.a(id).camp
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if Self::vanished(ar, id) && ar.a(id).alive() {
            return vec![];
        }
        let ready = stm(ar, id).ready.take();
        let mut packets = Vec::new();
        if let Some(r) = ready {
            if let Some(obj) = r.object {
                packets.extend(ar.remove_object(obj, false));
            }
            packets.push(Packet::new(1583, W::default().u32(id).u32(r.skill).done()));
        }
        if !ar.a(id).alive() {
            packets.extend(Self::end_form(ar, id, now));
            packets.extend(Self::end_follow(ar, id, now));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 356501 {
            if !ar.a(id).alive() || ar.a(id).generation != f.source_generation {
                return Some(vec![expired(f.id)]);
            }
            let start = f.pos;
            let dest = ar.a(id).position_at(now);
            let frac = (f.speed as f64 * (now - f.previous) as f64 / 1000.0 / dist(start, dest).max(1.0)).min(1.0);
            let end = point_at(start, dest, frac);
            let mut packets = Vec::new();
            if dest != f.end {
                packets.push(Packet::new(
                    1562,
                    W::default()
                        .u32(f.id)
                        .i16(pyround(start.0) as i16)
                        .i16(pyround(start.1) as i16)
                        .i16(pyround(dest.0) as i16)
                        .i16(pyround(dest.1) as i16)
                        .done(),
                ));
            }
            f.pos = end;
            f.end = dest;
            let prev_self = ar.a(id).position_at(f.previous);
            let caught = circle_contact(start, end, prev_self, dest, 48.0).is_some();
            if caught || now >= f.finish {
                packets.push(expired(f.id));
                let ring_id = f.context.as_u64().unwrap_or(0);
                if caught && st(ar, id).rings.get(&ring_id).map_or(false, |r| !r.caught) {
                    if let Some(r) = stm(ar, id).rings.get_mut(&ring_id) {
                        r.caught = true;
                    }
                    let cd = now + ar.skill_cooldown(id, 1500, Some(1));
                    ar.am(id).cooldowns.insert(1, cd);
                    packets.extend(ar.buff(id, 356501, now, None, None, None, false));
                    packets.push(self.cooldown(ar, id, 1, false));
                }
                return Some(packets);
            }
            f.previous = now;
            let due = (now + 20).min(f.finish);
            ar.q(id, due, Kind::Flight(Box::new(f)));
            return Some(packets);
        }
        if !matches!(f.template, 356201 | 356221) {
            return Some(piercing_step(ar, id, f, now, &Self::bullet_hit, false, 36.0));
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let mut end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for t in ar.enemies(id, false) {
            if let Some(h) = ar.actor_contact(start, end, t, f.previous, now, 36.0) {
                contacts.push((h, t));
            }
        }
        let mut packets = Vec::new();
        if !contacts.is_empty() {
            contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let (hit, target) = contacts[0];
            if ar.projectile_blocked(id, target, now) {
                return Some(vec![expired(f.id)]);
            }
            packets.extend(Self::bullet_hit(ar, id, &f, target, now));
            end = point_at(start, end, hit);
        }
        if !contacts.is_empty() || now >= f.finish {
            packets.push(blown(f.id));
            let rpos = (pyround(end.0) as f64, pyround(end.1) as f64);
            packets.extend(Self::return_ring(ar, id, &f, rpos, now));
            return Some(packets);
        }
        f.previous = now;
        let due = (now + 20).min(f.finish);
        ar.q(id, due, Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "nezha_follow_end" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id).e_follow == Some(serial) {
                    Self::end_follow(ar, id, now)
                } else {
                    vec![]
                }
            }
            "nezha_e" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone().filter(|c| c.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let start = ar.a(id).position_at(now);
                let mut packets = vec![Scene { skills: vec![skill_event(cast.skill, start, cast.dest, 0, id, 0)], ..Default::default() }.packet()];
                let angles: &[i64] = if cast.skill == 356221 { &[0, 120, -120] } else { &[0] };
                for dest in Self::directions(start, cast.dest, angles) {
                    packets.extend(ar.shoot(id, (cast.skill) as i64, start, dest, now, cast.power * dl("2.12"), Shot { school: School::Physical, through_walls: true, context: json!(serial), ..Default::default() }));
                }
                packets
            }
            "nezha_spread" => {
                let chain_id = data[0].as_u64().unwrap_or(0);
                let ident = data[1].as_u64().unwrap_or(0) as u32;
                let gen = data[2].as_u64().unwrap_or(0) as u32;
                let ver = data[3].as_i64().unwrap_or(0);
                if !ar.has(ident)
                    || !ar.a(ident).alive()
                    || ar.a(ident).generation != gen
                    || ar.a(ident).buff_versions.get(&356402).copied() != Some(ver)
                {
                    return vec![];
                }
                let mut packets = Vec::new();
                for other in ar.enemies(id, true) {
                    let tp = ar.a(ident).position_at(now);
                    let op = ar.a(other).position_at(now);
                    if dist(tp, op) <= 144.0 {
                        packets.extend(Self::root(ar, id, other, now, chain_id));
                    }
                }
                packets
            }
            "nezha_form_start" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone().filter(|c| c.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let max_hp = ar.a(id).max_hp;
                let was_immune = ar.a(id).info.flag("damage_immune");
                let was_untargetable = ar.a(id).info.flag("untargetable");
                stm(ar, id).form = Some(FormState {
                    serial,
                    dest: cast.dest,
                    object: cast.object.unwrap_or(0),
                    power: cast.power,
                    landed: false,
                    count: 0,
                    max_hp,
                    was_immune,
                    was_untargetable,
                });
                let mut packets = ar.cleanse(id, now);
                let missing = ar.a(id).max_hp - ar.a(id).hp;
                packets.extend(ar.restore_hp(id, missing * dl(".4"), now));
                ar.am(id).info.extra.insert("untargetable".into(), json!(true));
                ar.am(id).info.extra.insert("damage_immune".into(), json!(true));
                ar.am(id).position = cast.dest;
                ar.am(id).motion = None;
                packets.extend(ar.buff(id, 356302, now, None, None, None, false));
                ar.qc(id, now + 1000, "nezha_land", json!(serial));
                ar.qc(id, now + 13000, "nezha_form_end", json!(serial));
                packets.push(Scene { moves: vec![move_event(cast.dest, 0, 5, id)], ..Default::default() }.packet());
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "nezha_land" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(form) = st(ar, id).form.clone().filter(|f| f.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                ar.am(id).info.extra.insert("untargetable".into(), json!(form.was_untargetable));
                ar.am(id).info.extra.insert("damage_immune".into(), json!(form.was_immune));
                let mut packets = ar.remove_object(form.object, true);
                packets.extend(ar.remove_buff(id, 356302, now, false));
                let targets: Vec<u32> = ar
                    .enemies(id, true)
                    .into_iter()
                    .filter(|&t| dist(form.dest, ar.a(t).position_at(now)) <= 216.0)
                    .collect();
                let count = (targets.iter().filter(|&&t| !ar.a(t).info.npc()).count() as i64).min(3);
                if let Some(f) = stm(ar, id).form.as_mut() {
                    f.count = count;
                }
                for target in targets {
                    packets.extend(ar.damage(id, form.power * dl("2.1"), now, Dmg { target: Some(target), ..Default::default() }).0);
                    packets.extend(ar.buff(id, 356322, now, Some(target), None, None, false));
                }
                if let Some(f) = stm(ar, id).form.as_mut() {
                    f.landed = true;
                }
                let bonus = form.max_hp * dl(".15") * Dec::from(count);
                ar.am(id).max_hp = form.max_hp + bonus;
                packets.push(Self::max_hp_packet(ar, id));
                let new_hp = ar.a(id).max_hp.min(ar.a(id).hp + bonus);
                packets.extend(ar.commit_hp(id, new_hp, now, false));
                for t in FORM_BUFFS {
                    if (t == 356324 || t == 356325) && count == 0 {
                        continue;
                    }
                    let stacks = if t == 356324 || t == 356325 { Some(count) } else { None };
                    packets.extend(ar.buff(id, t, now, None, Some(12000), stacks, false));
                }
                for s in [0u8, 1, 10] {
                    packets.push(self.cooldown(ar, id, s, true));
                }
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "nezha_form_end" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id).form.as_ref().map_or(false, |f| f.serial == serial) {
                    Self::end_form(ar, id, now)
                } else {
                    vec![]
                }
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10) || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) {
            return vec![];
        }
        let follow = slot == 1 && st(ar, id).e_follow.is_some();
        if !follow && ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if start == dest || (slot == 2 && (st(ar, id).form.is_some() || !ar.geometry.inside(dest) || dist(start, dest) > 720.0)) {
            return vec![];
        }
        let skill = Self::skill_for(ar, id, slot);
        let power = ar.combat_stat(id, "iAttack", now);
        let mut packets = Vec::new();
        if slot == 0 {
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            let angles: Vec<i64> = if skill == 356601 { (-160..=160).step_by(40).collect() } else { vec![0] };
            for aim in Self::directions(start, dest, &angles) {
                packets.extend(ar.shoot(id, (skill) as i64, start, aim, now, power, Shot { school: School::Physical, basic: true, ..Default::default() }));
            }
        } else if follow {
            packets.extend(Self::end_follow(ar, id, now));
            packets.extend(Self::protection(ar, id, now));
            let target_dest = aimed(start, dest, 240.0, true);
            let duration = ar.set_motion(id, start, target_dest, 720, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let m_end = ar.a(id).motion.map(|m| m.1).unwrap_or(target_dest);
            packets.push(
                Scene {
                    skills: vec![skill_event(356211, start, m_end, 0, id, 0)],
                    moves: vec![move_event(m_end, 720, 3, id)],
                    ..Default::default()
                }
                .packet(),
            );
        } else if slot == 1 {
            let cd = now + ar.skill_cooldown(id, 8000, Some(1));
            ar.am(id).cooldowns.insert(1, cd);
            let follow_serial = next_serial(ar, id);
            stm(ar, id).e_follow = Some(follow_serial);
            packets.extend(Self::protection(ar, id, now));
            packets.extend(ar.buff(id, 356205, now, None, None, None, false));
            let cast_serial = next_serial(ar, id);
            stm(ar, id).rings.insert(cast_serial, RingCast { hits: HashSet::new(), caught: false });
            stm(ar, id).ready = Some(ReadyCast { serial: cast_serial, skill, dest, power, object: None });
            ar.qc(id, now + 50, "nezha_e", json!(cast_serial));
            packets.push(Scene { skills: vec![skill_event(skill, start, dest, 0, id, 1)], ..Default::default() }.packet());
            ar.qc(id, now + 3000, "nezha_follow_end", json!(follow_serial));
            packets.push(self.cooldown(ar, id, 1, true));
        } else if slot == 10 {
            let cd = now + ar.skill_cooldown(id, 8000, Some(10));
            ar.am(id).cooldowns.insert(10, cd);
            packets.extend(Self::protection(ar, id, now));
            let chain_id = next_serial(ar, id);
            stm(ar, id).chains.insert(chain_id, HashSet::new());
            let angles: &[i64] = if skill == 356411 { &[0, 120, -120] } else { &[0] };
            for aim in Self::directions(start, dest, angles) {
                packets.extend(ar.shoot(id, (skill) as i64, start, aim, now, power * dl("1.69"), Shot { school: School::Physical, through_walls: true, context: json!(chain_id), ..Default::default() }));
            }
        } else {
            let pos = ar.blink_destination(id, start, dest);
            let (ident, pkt) = ar.add_object(id, 356314, pos);
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ReadyCast { serial, skill: 356301, dest: pos, power, object: Some(ident) });
            let cd = now + ar.skill_cooldown(id, 30000, Some(2));
            ar.am(id).cooldowns.insert(2, cd);
            packets.push(pkt);
            packets.push(Scene { skills: vec![skill_event(356301, start, pos, 0, id, 1)], ..Default::default() }.packet());
            packets.extend(Self::protection(ar, id, now));
            ar.qc(id, now + 100, "nezha_form_start", json!(serial));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
