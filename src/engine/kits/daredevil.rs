//! Port of `server/daredevil_actions.py`.
//! kit: 10000115 Daredevil

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::{table_row, RowExt};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{in_strip, piercing_step};
use super::super::num::{d, dl, quantize, to_f64, Dec, HitResult, School};
use super::super::protocol::{blown, expired, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 391100), (1, 391201), (2, 391301), (10, 391401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

fn charge_meta(slot: u8) -> Option<(usize, i64, i64, i64)> {
    match slot {
        1 => Some((0, 2, 8000, 4000)),
        2 => Some((1, 3, 8000, 5000)),
        10 => Some((2, 2, 6000, 3000)),
        _ => None,
    }
}

#[derive(Clone)]
struct Ledger {
    serial: u64,
    damage: Dec,
    healing: Dec,
    source: Option<(u32, u32)>,
    generation: u32,
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    power: Dec,
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    bullet: Option<u32>,
}

#[derive(Default)]
struct BasicCtx {
    empowered: bool,
    rewarded: bool,
    shared_hits: HashSet<(u32, u32)>,
}

struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    dash: Option<DashCast>,
    ledger: Option<Ledger>,
    passive_ready_at: i64,
    counts: [i64; 3],
    next_charges: [i64; 3],
    basic_ctxs: HashMap<u64, BasicCtx>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            ready: None,
            dash: None,
            ledger: None,
            passive_ready_at: 0,
            counts: [2, 3, 2],
            next_charges: [0, 0, 0],
            basic_ctxs: HashMap::new(),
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

pub struct Daredevil;

impl Daredevil {
    fn missing_bonus(ar: &Arena, id: u32) -> Dec {
        let a = ar.a(id);
        (Dec::ONE - a.hp / a.max_hp).max(Dec::ZERO)
    }

    fn cast_cost(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let new_hp = quantize(ar.a(id).hp * dl(".85"));
        let mut packets = ar.commit_hp(id, new_hp, now, false);
        packets.extend(ar.b(id, 391111, now, None));
        if st(ar, id).ledger.is_none() {
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ledger = Some(Ledger {
                serial,
                damage: Dec::ZERO,
                healing: Dec::ZERO,
                source: None,
                generation: gen,
            });
            ar.qc(id, now + 1000, "dare_settle", json!(serial));
            packets.extend(ar.b(id, 391113, now, None));
        }
        packets.push(Daredevil.cooldown(ar, id, 0, true));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn settle(ar: &mut Arena, id: u32, serial: u64, now: i64) -> Packets {
        if st(ar, id).ledger.as_ref().map(|l| l.serial) != Some(serial) {
            return vec![];
        }
        let cast = stm(ar, id).ledger.take().unwrap();
        if !ar.a(id).alive() || cast.generation != ar.a(id).generation {
            return vec![];
        }
        let mut packets = ar.remove_buff(id, 391113, now, false);
        if ar.in_stasis(id) {
            return packets;
        }
        let net = cast.healing - cast.damage;
        let floor = ar.a(id).hp.min(
            d(ar.a(id).info.int("death_floor")).max(if ar.has_buff(id, 359301, now) {
                Dec::ONE
            } else {
                Dec::ZERO
            }),
        );
        let hp = (ar.a(id).hp + net).max(floor).min(ar.a(id).max_hp);
        let credit = if hp < ar.a(id).hp { cast.source } else { None };
        ar.am(id).damage_credit = credit;
        packets.extend(ar.commit_hp(id, hp, now, false));
        ar.am(id).damage_credit = None;
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn refund(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for (slot, idx, dur) in [(1u8, 0usize, 8000i64), (2, 1, 8000), (10, 2, 6000)] {
            let end = st(ar, id).next_charges[idx];
            if end != 0 {
                let sub = pyround(dur as f64 * 0.05);
                stm(ar, id).next_charges[idx] = now.max(end - sub);
                packets.push(Daredevil.cooldown(ar, id, slot, false));
            }
        }
        packets
    }

    fn spend(ar: &mut Arena, id: u32, slot: u8, now: i64) -> Packets {
        let Some((idx, _, dur, gap)) = charge_meta(slot) else {
            return vec![];
        };
        let add = ar.skill_cooldown(id, dur, None);
        {
            let s = stm(ar, id);
            s.counts[idx] -= 1;
            if s.next_charges[idx] == 0 {
                s.next_charges[idx] = now + add;
            }
        }
        ar.am(id).cooldowns.insert(slot, now + gap);
        let mut packets = Self::cast_cost(ar, id, now);
        packets.push(Daredevil.cooldown(ar, id, slot, false));
        packets
    }

    fn remove_hook_line(ar: &mut Arena, id: u32) -> Packets {
        let ident = stm(ar, id).dash.as_mut().and_then(|d| d.bullet.take());
        if let Some(bid) = ident {
            vec![expired(bid)]
        } else {
            vec![]
        }
    }

    fn hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let current = ar.a(id).alive() && f.source_generation == ar.a(id).generation;
        let basic = f.basic;
        let vamp = if basic && current {
            Self::missing_bonus(ar, id)
                + if ar.has_buff(id, 391306, now) {
                    dl(".25")
                } else {
                    Dec::ZERO
                }
        } else {
            Dec::ZERO
        };
        let mut raw = f.raw;
        if basic
            && ar.has_buff(target, 391413, now)
            && ar.a(target).buff_sources.get(&391413).copied() == Some(id)
        {
            raw *= dl("1.25");
        }
        let (mut packets, lost) = ar.damage(
            id,
            raw,
            now,
            Dmg {
                target: Some(target),
                basic,
                lifesteal: vamp,
                source_generation: Some(f.source_generation),
                ..Default::default()
            },
        );
        if ar.pk_finished() {
            return packets;
        }
        if basic {
            if let Some(cid) = f.context.get("cid").and_then(|v| v.as_u64()) {
                let (emp, rew) = st(ar, id)
                    .basic_ctxs
                    .get(&cid)
                    .map(|c| (c.empowered, c.rewarded))
                    .unwrap_or((false, true));
                if emp {
                    packets.extend(ar.b(id, 391122, now, Some(target)));
                    if lost && current && !rew {
                        if let Some(c) = stm(ar, id).basic_ctxs.get_mut(&cid) {
                            c.rewarded = true;
                        }
                        let missing = ar.a(id).max_hp - ar.a(id).hp;
                        packets.extend(ar.restore_hp(id, missing * dl(".1"), now));
                    }
                }
            }
        } else if f.template == 391211 {
            packets.extend(ar.b(id, 391212, now, Some(target)));
            if current && !ar.blocked(id, "attack", now) && !ar.skill_sealed(id, 1, now) {
                let start = ar.a(id).position_at(now);
                let dest = ar.a(target).position_at(now);
                ar.set_motion(id, start, dest, 720, now, 3, false);
                let (mdest, mend) = ar
                    .a(id)
                    .motion
                    .map(|m| (m.1, m.3))
                    .unwrap_or((dest, now));
                let serial = next_serial(ar, id);
                stm(ar, id).dash = Some(DashCast {
                    serial,
                    bullet: Some(f.id),
                });
                ar.qc(id, mend, "dare_arrive", json!(serial));
                packets.extend(ar.b(id, 391214, now, None));
                packets.push(
                    Scene {
                        moves: vec![move_event(mdest, 720, 3, id)],
                        ..Default::default()
                    }
                    .packet(),
                );
                packets.extend(ar.sync_speed(id, now));
            }
        } else {
            for t in [391412, 391413, 391414] {
                packets.extend(ar.b(id, t, now, Some(target)));
            }
        }
        packets
    }
}

impl Kit for Daredevil {
    fn name(&self) -> &'static str {
        "DaredevilActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        matches!(slot, Some(1 | 2 | 10))
    }

    fn notified_of_silence(&self) -> bool {
        true
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let mut skill = slot_id(slot);
        let mut count = -1i8;
        let mut charge = 0u64;
        if slot == 0 {
            if ar.has_buff(id, 391111, ar.clock()) {
                skill = 391111;
            } else if ar.has_buff(id, 391307, ar.clock()) {
                skill = 391311;
            }
        } else if let Some((idx, _, _, _)) = charge_meta(slot) {
            let s = st(ar, id);
            count = s.counts[idx] as i8;
            charge = s.next_charges[idx].max(0) as u64;
        }
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(skill, slot, count, end, charge);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.ready = None;
            s.dash = None;
            s.ledger = None;
            s.passive_ready_at = 0;
        }
        let mut packets = vec![self.cooldown(ar, id, 0, true)];
        for t in 391101..391106 {
            packets.extend(ar.b(id, t, now, None));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], _now: i64) -> Dec {
        if attrs.contains(&10) {
            Self::missing_bonus(ar, id)
        } else {
            Dec::ZERO
        }
    }

    fn speed_override(&self, ar: &Arena, id: u32, now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.dash.is_some() || ar.blocked(id, "move", now) {
            return Some(0);
        }
        let base = ar.speed_base(id, now);
        let extra = pyround(to_f64(d(ar.a(id).stat_i("iSpeed")) * Self::missing_bonus(ar, id)));
        Some((base + extra).max(0))
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }

    fn restore_hp_scale(&self, ar: &Arena, id: u32, _now: i64) -> Dec {
        if st(ar, id).ledger.is_some() {
            dl("1.25")
        } else {
            Dec::ONE
        }
    }

    fn defer_heal(&self, ar: &mut Arena, id: u32, potential_heal: Dec, _now: i64) -> Option<Packets> {
        if let Some(ledger) = stm(ar, id).ledger.as_mut() {
            ledger.healing += potential_heal;
            Some(vec![])
        } else {
            None
        }
    }

    fn defer_hit(
        &self,
        ar: &mut Arena,
        id: u32,
        mut hit: HitResult,
        now: i64,
        source: u32,
        _school: School,
        source_generation: Option<u32>,
        transferred: bool,
        credit_override: Option<(u32, u32)>,
    ) -> HitResult {
        if st(ar, id).ledger.is_none() {
            return hit;
        }
        let amount = (hit.potential - hit.absorbed).max(Dec::ZERO);
        if amount > Dec::ZERO {
            let mult = if transferred { Dec::ONE } else { dl(".75") };
            let add_dmg = quantize(amount * mult);
            let src_credit = if let Some(h) = ar
                .a(id)
                .ext
                .caocao_hostage
                .as_ref()
                .filter(|h| h.end > now)
            {
                (h.owner, h.generation)
            } else {
                credit_override.unwrap_or((
                    source,
                    source_generation.unwrap_or(ar.a(source).generation),
                ))
            };
            if let Some(l) = stm(ar, id).ledger.as_mut() {
                l.damage += add_dmg;
                l.source = Some(src_credit);
            }
        }
        hit.hp_loss = Dec::ZERO;
        hit.hp_after = ar.a(id).hp;
        hit.overkill = Dec::ZERO;
        hit.killed = false;
        hit
    }

    fn dodge_projectile(&self, ar: &mut Arena, id: u32, now: i64) -> bool {
        if !ar.a(id).alive()
            || ar.current_flight.is_none()
            || ar.in_stasis(id)
            || now < st(ar, id).passive_ready_at
        {
            return false;
        }
        if ar.rng.random() >= 0.25 {
            return false;
        }
        stm(ar, id).passive_ready_at = now + 250;
        let gen = ar.a(id).generation;
        ar.qc(id, now, "dare_dodge", json!(gen));
        true
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for (slot, idx, max_c, dur) in [(1u8, 0usize, 2i64, 8000i64), (2, 1, 3, 8000), (10, 2, 2, 6000)] {
            let mut count = st(ar, id).counts[idx];
            let mut end = st(ar, id).next_charges[idx];
            let orig = count;
            while end != 0 && end <= now {
                let add = ar.skill_cooldown(id, dur, None);
                count = (count + 1).min(max_c);
                end = if count < max_c { end + add } else { 0 };
            }
            if count != orig {
                let s = stm(ar, id);
                s.counts[idx] = count;
                s.next_charges[idx] = end;
                packets.push(self.cooldown(ar, id, slot, false));
            }
        }
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, stun: bool) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).ready.is_some()
            && (!stun || !ar.a(id).alive() || ar.in_stasis(id) || ar.skill_sealed(id, 2, now))
        {
            stm(ar, id).ready = None;
            packets.push(Packet::new(1583, W::default().u32(id).u32(391301).done()));
        }
        if st(ar, id).dash.is_some() {
            packets.extend(Self::remove_hook_line(ar, id));
            let pos = ar.stop_position(id, now, None);
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
                a.forced_until = 0;
            }
            stm(ar, id).dash = None;
            packets.push(
                Scene {
                    moves: vec![move_event(pos, 0, 5, id)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        if !ar.a(id).alive() {
            stm(ar, id).ledger = None;
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let Some(row) = table_row("BuffTemplate_table.xml", &[("nBuffId", template)]) else {
            return vec![];
        };
        let eff = row.i("nEffectType");
        let mask = row.i("fEffectValB");
        if st(ar, id).dash.is_some()
            && matches!(eff, 30 | 35 | 66)
            && (mask == 0 || (mask & 2) != 0)
        {
            return self.interrupt(ar, id, now, false);
        }
        if st(ar, id).ready.is_some()
            && matches!(eff, 35 | 66)
            && (mask == 0 || (mask & 4) != 0)
        {
            return self.interrupt(ar, id, now, false);
        }
        vec![]
    }

    fn after_remove_buff(
        &self,
        ar: &mut Arena,
        id: u32,
        template: i64,
        _now: i64,
        _expired: bool,
        _existed: bool,
    ) -> Packets {
        if matches!(template, 391111 | 391307) {
            vec![self.cooldown(ar, id, 0, true)]
        } else {
            vec![]
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        let fid = f.id;
        let tpl = f.template;
        if f.basic && f.context.get("spread").and_then(|v| v.as_bool()) == Some(true) {
            let cid = f.context.get("cid").and_then(|v| v.as_u64()).unwrap_or(0);
            let span = (f.finish - f.begin).max(1) as f64;
            let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
            let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
            let wall = ar.geometry.wall_contact(start, end, 0.0, &[], true);
            let mut contacts: Vec<(f64, u32)> = Vec::new();
            for tid in ar.enemies(id, false) {
                let key = (tid, ar.a(tid).generation);
                let seen = f.hits.contains(&key)
                    || st(ar, id)
                        .basic_ctxs
                        .get(&cid)
                        .map_or(false, |c| c.shared_hits.contains(&key));
                if seen {
                    continue;
                }
                if let Some(h) =
                    ar.actor_contact(start, end, tid, f.previous, now, TANK_CONTACT_RADIUS)
                {
                    if wall.map_or(true, |w| h < w) {
                        contacts.push((h, tid));
                    }
                }
            }
            contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let mut packets = Vec::new();
            for (_, tid) in contacts {
                let key = (tid, ar.a(tid).generation);
                if st(ar, id)
                    .basic_ctxs
                    .get(&cid)
                    .map_or(false, |c| c.shared_hits.contains(&key))
                {
                    continue;
                }
                if ar.projectile_blocked(id, tid, now) {
                    packets.push(expired(fid));
                    return Some(packets);
                }
                f.hits.insert(key);
                if let Some(c) = stm(ar, id).basic_ctxs.get_mut(&cid) {
                    c.shared_hits.insert(key);
                }
                packets.extend(Self::hit(ar, id, &f, tid, now));
                packets.push(blown(fid));
                return Some(packets);
            }
            if wall.is_some() || now >= f.finish {
                packets.push(if wall.is_some() { blown(fid) } else { expired(fid) });
                return Some(packets);
            }
            f.previous = now;
            ar.q(id, (now + 20).min(f.finish), super::super::arena::Kind::Flight(Box::new(f)));
            return Some(packets);
        }
        let pierce = tpl == 391411;
        let radius = if tpl == 391411 {
            96.0
        } else if tpl == 391211 {
            48.0
        } else {
            36.0
        };
        let mut packets = piercing_step(ar, id, f, now, &Self::hit, pierce, radius);
        if tpl == 391211 && st(ar, id).dash.as_ref().and_then(|d| d.bullet) != Some(fid) {
            let blown_pkt = blown(fid);
            if packets.iter().any(|p| p.mid == blown_pkt.mid && p.body == blown_pkt.body) {
                packets.push(expired(fid));
            }
        }
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "dare_settle" => Self::settle(ar, id, data.as_u64().unwrap_or(0), now),
            "dare_dodge" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                let mut packets = ar.b(id, 391131, now, None);
                packets.extend(ar.b(id, 391143, now, None));
                packets.extend(Self::refund(ar, id, now));
                let missing = ar.a(id).max_hp - ar.a(id).hp;
                packets.extend(ar.restore_hp(id, missing * dl(".05"), now));
                let pos = ar.a(id).position_at(now);
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 391141, pos, pos, 0, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                packets
            }
            "dare_arrive" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id).dash.as_ref().map(|d| d.serial) != Some(serial) {
                    return vec![];
                }
                let mut packets = Self::remove_hook_line(ar, id);
                let pos = ar.a(id).position_at(now);
                {
                    let a = ar.am(id);
                    a.position = pos;
                    a.motion = None;
                    a.forced_until = 0;
                }
                stm(ar, id).dash = None;
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "dare_space" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial {
                    return vec![];
                }
                stm(ar, id).ready = None;
                if !ar.a(id).alive() {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 391301, pos, pos, 0, 0)],
                    ..Default::default()
                }
                .packet()];
                for target in ar.enemies(id, true) {
                    if dist(pos, ar.a(target).position_at(now)) <= 192.0 {
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl("2.06"),
                            now,
                            Dmg {
                                target: Some(target),
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        packets.extend(ar.b(id, 391302, now, Some(target)));
                    }
                }
                packets.extend(ar.erase_enemy_bullets(id, now, |p| dist(pos, p) <= 240.0));
                for t in [391303, 391305, 391306, 391307, 391308] {
                    packets.extend(ar.b(id, t, now, None));
                }
                packets.push(self.cooldown(ar, id, 0, true));
                packets.extend(ar.sync_speed(id, now));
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
        _target: u32,
        now: i64,
    ) -> Packets {
        if slot_id(slot) == 0
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if slot == 2 {
            let a = ar.a(id);
            let s = st(ar, id);
            if !a.alive()
                || ar.in_stasis(id)
                || s.ready.is_some()
                || s.dash.is_some()
                || a.ext.caocao_hostage.is_some()
                || a.ext.dracula_ritual.is_some()
            {
                return vec![];
            }
        } else if ar.blocked(id, "attack", now) {
            return vec![];
        }
        if let Some((idx, _, _, _)) = charge_meta(slot) {
            if st(ar, id).counts[idx] <= 0 {
                return vec![];
            }
        }
        if slot != 2 && (start == dest || !ar.geometry.inside(dest)) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        if slot == 0 {
            let empowered = ar.has_buff(id, 391111, now);
            let spread = ar.has_buff(id, 391307, now);
            let template = if empowered {
                391111
            } else if spread {
                391311
            } else {
                391100
            };
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            let mut packets = Vec::new();
            let cid = next_serial(ar, id);
            stm(ar, id).basic_ctxs.insert(
                cid,
                BasicCtx {
                    empowered,
                    rewarded: false,
                    shared_hits: HashSet::new(),
                },
            );
            let angle = (dest.1 - start.1).atan2(dest.0 - start.0);
            let deltas: &[f64] = if spread { &[0.0, 15.0, -15.0] } else { &[0.0] };
            let raw = power * if empowered { dl("1.5") } else { Dec::ONE };
            for &delta in deltas {
                let a = angle + delta.to_radians();
                let end = (
                    pyround(start.0 + 480.0 * a.cos()) as f64,
                    pyround(start.1 + 480.0 * a.sin()) as f64,
                );
                packets.extend(ar.shoot(
                    id,
                    template,
                    start,
                    end,
                    now,
                    raw,
                    Shot {
                        school: School::Physical,
                        basic: true,
                        context: json!({ "cid": cid, "spread": spread }),
                        ..Default::default()
                    },
                ));
            }
            if empowered {
                packets.extend(ar.remove_buff(id, 391111, now, false));
            }
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        let mut packets = Self::spend(ar, id, slot, now);
        if slot == 1 {
            packets.extend(ar.b(id, 391201, now, None));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 391201, start, dest, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(ar.shoot(
                id,
                391211,
                start,
                dest,
                now,
                power * dl("1.58"),
                Shot {
                    school: School::Physical,
                    through_walls: true,
                    ..Default::default()
                },
            ));
            return packets;
        }
        if slot == 10 {
            packets.extend(ar.erase_enemy_bullets(id, now, |p| in_strip(p, start, dest, 480.0, 120.0)));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 391401, start, dest, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(ar.shoot(
                id,
                391411,
                start,
                dest,
                now,
                power * dl("1.87"),
                Shot {
                    school: School::Physical,
                    through_walls: true,
                    ..Default::default()
                },
            ));
            return packets;
        }
        let serial = next_serial(ar, id);
        stm(ar, id).ready = Some(ReadyCast { serial, power });
        ar.qc(id, now + 100, "dare_space", json!(serial));
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, 391301, start, start, 0, 1)],
                ..Default::default()
            }
            .packet(),
        );
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}
