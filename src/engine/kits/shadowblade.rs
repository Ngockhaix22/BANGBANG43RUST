//! Port of `server/shadowblade_actions.py`.
//! kit: 10000108 Shadowblade

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::{table_row, Row, RowExt};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, piercing_step, prepare_displacement};
use super::super::num::{d, dl, to_f64, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 383100), (1, 383201), (2, 383301), (10, 383401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct FormCast {
    serial: u64,
    slot: u8,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Clone)]
struct FieldCast {
    serial: u64,
    obj_id: u32,
    pos: P,
    power: Dec,
    generation: u32,
    end: i64,
    hits: HashSet<(u32, u32)>,
    index: i64,
}

#[derive(Clone)]
struct LinkCast {
    serial: u64,
    target: u32,
    target_generation: u32,
    generation: u32,
    power: Dec,
    end: i64,
    next_tick_at: i64,
    version: i64,
    debuff_version: i64,
}

struct BounceCtx {
    power: Dec,
    generation: u32,
    hits: HashSet<(u32, u32)>,
    index: u32,
}

struct State {
    serial: u64,
    e_count: i64,
    e_next_charge: i64,
    ready: Option<FormCast>,
    dash: Option<FormCast>,
    hitting: Option<(u32, u32)>,
    links: IndexMap<u32, LinkCast>,
    assists: HashMap<(u32, u32), (i64, u32)>,
    bounces: HashMap<u64, BounceCtx>,
    fields: HashMap<u64, FieldCast>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            e_count: 2,
            e_next_charge: 0,
            ready: None,
            dash: None,
            hitting: None,
            links: IndexMap::new(),
            assists: HashMap::new(),
            bounces: HashMap::new(),
            fields: HashMap::new(),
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

pub struct Shadowblade;

impl Shadowblade {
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

    fn factor(ar: &Arena, id: u32) -> Dec {
        Dec::ONE + dl(".05") * d(ar.a(id).mp / 10)
    }

    fn deal(
        ar: &mut Arena,
        id: u32,
        target: u32,
        raw: Dec,
        now: i64,
        generation: u32,
        opt: Dmg,
    ) -> (Packets, bool) {
        let current = ar.a(id).alive() && ar.a(id).generation == generation;
        let tgen = ar.a(target).generation;
        stm(ar, id).hitting = if current { Some((target, tgen)) } else { None };
        let mut opt = opt;
        opt.target = Some(target);
        let (packets, lost) = ar.damage(id, raw, now, opt);
        stm(ar, id).hitting = None;
        if current
            && lost
            && ar.has(target)
            && ar.a(target).alive()
            && ar.a(target).info.int("npc_template") == 0
        {
            stm(ar, id)
                .assists
                .insert((target, tgen), (now + 5000, generation));
        }
        (packets, lost)
    }

    fn basic_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let (mut packets, _) = Self::deal(
            ar,
            id,
            target,
            f.raw,
            now,
            f.source_generation,
            Dmg {
                school: School::Energy,
                basic: true,
                ..Default::default()
            },
        );
        if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
            packets.extend(Self::resource_delta(ar, id, 5));
        }
        packets
    }

    fn bounce_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let bid = f.context["bid"].as_u64().unwrap_or(0);
        let Some((power, generation, idx)) = st(ar, id)
            .bounces
            .get(&bid)
            .map(|b| (b.power, b.generation, b.index))
        else {
            return vec![];
        };
        let pos = ar.a(target).position_at(now);
        let tgen = ar.a(target).generation;
        if let Some(b) = stm(ar, id).bounces.get_mut(&bid) {
            b.hits.insert((target, tgen));
        }
        let current = ar.a(id).alive() && ar.a(id).generation == generation;
        let mut decay = Dec::ONE;
        for _ in 0..idx {
            decay *= dl(".75");
        }
        let mut packets = Vec::new();
        for enemy in ar.enemies(id, true) {
            if dist(pos, ar.a(enemy).position_at(now)) > 96.0 {
                continue;
            }
            let (hit, _) = Self::deal(
                ar,
                id,
                enemy,
                power * dl("1.97") * decay,
                now,
                generation,
                Dmg {
                    school: School::Energy,
                    basic: true,
                    lifesteal: if current { dl(".25") } else { Dec::ZERO },
                    ..Default::default()
                },
            );
            packets.extend(hit);
            for t in [383212, 383213] {
                packets.extend(ar.b(id, t, now, Some(enemy)));
            }
        }
        if current {
            packets.extend(Self::resource_delta(ar, id, 10));
        }
        let new_idx = idx + 1;
        if let Some(b) = stm(ar, id).bounces.get_mut(&bid) {
            b.index = new_idx;
        }
        if new_idx < 4 {
            let hits = st(ar, id)
                .bounces
                .get(&bid)
                .map(|b| b.hits.clone())
                .unwrap_or_default();
            let mut choices: Vec<(f64, u32)> = ar
                .enemies(id, false)
                .into_iter()
                .filter(|&a| {
                    !hits.contains(&(a, ar.a(a).generation))
                        && dist(pos, ar.a(a).position_at(now)) <= 300.0
                        && team_visible(ar, id, a, now)
                })
                .map(|a| (dist(pos, ar.a(a).position_at(now)), a))
                .collect();
            choices.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            if let Some(&(_, following)) = choices.first() {
                let fpos = ar.a(following).position_at(now);
                packets.extend(ar.shoot(
                    id,
                    383221,
                    pos,
                    fpos,
                    now,
                    Dec::ZERO,
                    Shot {
                        school: School::Energy,
                        basic: true,
                        target: Some(following),
                        through_walls: true,
                        context: json!({ "bid": bid }),
                        attack_key: Some(f.attack_key),
                        ..Default::default()
                    },
                ));
            }
        }
        packets
    }

    fn end_link(ar: &mut Arena, id: u32, target: u32, cast: &LinkCast, now: i64, pull: bool) -> Packets {
        stm(ar, id).links.shift_remove(&target);
        if !ar.has(target)
            || ar.a(target).generation != cast.target_generation
            || ar.a(target).buff_sources.get(&383403).copied() != Some(id)
        {
            return vec![];
        }
        if ar.has_buff(target, 383403, now)
            && ar.a(target).buff_versions.get(&383403).copied() != Some(cast.version)
        {
            return vec![];
        }
        let mut packets = Vec::new();
        for t in [383403, 383404, 383405, 383421, 383431] {
            packets.extend(ar.remove_buff(target, t, now, false));
        }
        if pull && ar.a(target).alive() && !ar.cc_immune(target, now, false) {
            let (pos, stopped) = prepare_displacement(ar, target, now, true, false);
            packets.extend(stopped);
            let dest = ar.a(id).position_at(now);
            let step = (dist(pos, dest) - 72.0).max(0.0).min(72.0);
            let end = aimed(pos, dest, step, false);
            let elapsed = ar.set_motion(target, pos, end, 720, now, 1, false);
            ar.am(target).forced_until = now + elapsed;
            let mdest = ar.a(target).motion.map(|m| m.1).unwrap_or(end);
            packets.push(
                Scene {
                    moves: vec![move_event(mdest, 720, 1, target)],
                    ..Default::default()
                }
                .packet(),
            );
            let tgen = ar.a(target).generation;
            ar.qc(id, now + elapsed, "shadow_link_slow", json!([target, tgen]));
        }
        packets
    }

    fn link_step(ar: &mut Arena, id: u32, target: u32, serial: u64, now: i64) -> Packets {
        let Some(mut cast) = st(ar, id).links.get(&target).cloned() else {
            return vec![];
        };
        if cast.serial != serial || !ar.has(target) {
            return vec![];
        }
        if !ar.a(id).alive()
            || ar.a(id).generation != cast.generation
            || !ar.a(target).alive()
            || ar.a(target).generation != cast.target_generation
            || now > cast.end
            || ar.a(target).buff_versions.get(&383403).copied() != Some(cast.version)
            || ar.a(target).buff_versions.get(&383404).copied() != Some(cast.debuff_version)
        {
            return Self::end_link(ar, id, target, &cast, now, false);
        }
        if dist(ar.a(id).position_at(now), ar.a(target).position_at(now)) > 300.0 {
            return Self::end_link(ar, id, target, &cast, now, true);
        }
        let mut packets = Vec::new();
        if now >= cast.next_tick_at {
            let (dp, _) = Self::deal(
                ar,
                id,
                target,
                cast.power * dl(".5"),
                now,
                cast.generation,
                Dmg {
                    school: School::Energy,
                    periodic: true,
                    ..Default::default()
                },
            );
            packets.extend(dp);
            cast.next_tick_at += 1000;
        }
        if now >= cast.end {
            packets.extend(Self::end_link(ar, id, target, &cast, now, false));
            return packets;
        }
        let next_due = (now + 100).min(cast.end);
        if let Some(l) = stm(ar, id).links.get_mut(&target) {
            if l.serial == serial {
                l.next_tick_at = cast.next_tick_at;
            }
        }
        ar.qc(id, next_due, "shadow_link", json!([target, serial]));
        packets
    }

    fn clear_form(ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.ready = None;
            s.dash = None;
        }
        {
            let a = ar.am(id);
            a.info.extra.remove("untargetable");
            a.info.extra.remove("damage_immune");
        }
        let mut packets = Vec::new();
        for t in [383302, 383303, 383304, 383305, 383312, 383313, 383314] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn field_hit(
        ar: &mut Arena,
        id: u32,
        target: u32,
        fserial: u64,
        now: i64,
        raw: Dec,
    ) -> Packets {
        let (generation, periodic) = st(ar, id)
            .fields
            .get(&fserial)
            .map(|f| (f.generation, f.index > 0))
            .unwrap_or((0, false));
        let (mut packets, lost) = Self::deal(
            ar,
            id,
            target,
            raw,
            now,
            generation,
            Dmg {
                school: School::Energy,
                periodic,
                ..Default::default()
            },
        );
        let key = (target, ar.a(target).generation);
        let inserted = if let Some(f) = stm(ar, id).fields.get_mut(&fserial) {
            f.hits.insert(key)
        } else {
            false
        };
        if lost && inserted && ar.a(id).alive() && ar.a(id).generation == generation {
            packets.extend(ar.b(id, 383323, now, None));
        }
        packets
    }

    fn field_step(ar: &mut Arena, id: u32, fserial: u64, now: i64) -> Packets {
        let Some((pos, power, generation, end, obj_id)) = stm(ar, id).fields.get_mut(&fserial).map(|f| {
            f.index += 1;
            (f.pos, f.power, f.generation, f.end, f.obj_id)
        }) else {
            return vec![];
        };
        let mut packets = Vec::new();
        for target in ar.enemies(id, true) {
            if dist(pos, ar.a(target).position_at(now)) <= 216.0 {
                packets.extend(Self::field_hit(ar, id, target, fserial, now, power * dl(".18")));
                if now < end {
                    let dur = (end - now).min(300);
                    for t in [383342, 383343] {
                        packets.extend(ar.buff(id, t, now, Some(target), Some(dur), None, false));
                    }
                }
            }
        }
        if ar.a(id).alive()
            && ar.a(id).generation == generation
            && dist(pos, ar.a(id).position_at(now)) <= 216.0
        {
            packets.extend(Self::resource_delta(ar, id, 5));
            if now < end {
                let dur = (end - now).min(300);
                packets.extend(ar.buff(id, 383345, now, None, Some(dur), None, false));
            }
        }
        if now < end {
            ar.qc(id, now + 250, "shadow_field", json!(fserial));
        } else {
            stm(ar, id).fields.remove(&fserial);
            packets.extend(ar.remove_object(obj_id, true));
        }
        packets
    }

    fn arrive(ar: &mut Arena, id: u32, cast: FormCast, now: i64) -> Packets {
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
        }
        let mut packets = vec![Scene {
            moves: vec![move_event(pos, 0, 5, id)],
            ..Default::default()
        }
        .packet()];
        packets.extend(Self::clear_form(ar, id, now));
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, 383311, pos, pos, 0, 0)],
                ..Default::default()
            }
            .packet(),
        );
        packets.extend(ar.b(id, 383315, now, None));
        let (ident1, pkt1) = ar.add_object(id, 383321, pos);
        packets.push(pkt1);
        ar.q(id, now + 250, Kind::ObjectExpire(ident1));
        let (ident2, pkt2) = ar.add_object(id, 383331, pos);
        packets.push(pkt2);
        let fserial = next_serial(ar, id);
        stm(ar, id).fields.insert(
            fserial,
            FieldCast {
                serial: fserial,
                obj_id: ident2,
                pos,
                power: cast.power,
                generation: cast.generation,
                end: now + 3000,
                hits: HashSet::new(),
                index: 0,
            },
        );
        for target in ar.enemies(id, true) {
            if dist(pos, ar.a(target).position_at(now)) <= 216.0 {
                packets.extend(Self::field_hit(
                    ar,
                    id,
                    target,
                    fserial,
                    now,
                    cast.power * dl("3.19"),
                ));
                for t in [383342, 383343] {
                    packets.extend(ar.b(id, t, now, Some(target)));
                }
            }
        }
        if ar.a(id).alive() {
            packets.extend(ar.b(id, 383345, now, None));
        }
        ar.qc(id, now + 250, "shadow_field", json!(fserial));
        packets
    }
}

impl Kit for Shadowblade {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn name(&self) -> &'static str {
        "ShadowbladeActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1)
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_delta(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 && ar.has_buff(id, 383203, ar.clock()) {
            383211
        } else {
            slot_id(slot)
        };
        let s = st(ar, id);
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(
            skill,
            slot,
            if slot == 1 { s.e_count as i8 } else { -1 },
            end,
            if slot == 1 { s.e_next_charge.max(0) as u64 } else { 0 },
        );
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn speed_override(&self, ar: &Arena, id: u32, now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.dash.is_some() || ar.buff_types(id, now).contains(&36) {
            return Some(0);
        }
        let base = ar.speed_base(id, now);
        let extra = pyround(to_f64(
            d(ar.a(id).stat_i("iSpeed")) * dl(".05") * d(ar.a(id).mp / 10),
        ));
        Some((base + extra).max(0))
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        let s = st(ar, id);
        s.dash.is_some() || s.ready.as_ref().map_or(false, |r| r.slot == 2)
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        let s = st(ar, id);
        ar.a(source).camp != ar.a(id).camp
            && (s.dash.is_some() || s.ready.as_ref().map_or(false, |r| r.slot == 2))
    }

    fn block_hit(
        &self,
        ar: &mut Arena,
        id: u32,
        _key: (u32, u64),
        amount: Dec,
        now: i64,
        basic: bool,
        _periodic: bool,
        _source: u32,
    ) -> (bool, Packets) {
        if basic && (ar.has_buff(id, 383402, now) || ar.has_buff(id, 383345, now)) {
            (true, ar.restore_hp(id, amount, now))
        } else {
            (false, vec![])
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.am(id).mp = 100;
        {
            let s = stm(ar, id);
            s.ready = None;
            s.dash = None;
            s.hitting = None;
            s.links.clear();
            s.assists.clear();
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 1000, "shadow_energy", json!(gen));
        let mut packets = vec![
            Scene {
                mp: vec![W::default().u32(id).i32(100).done()],
                ..Default::default()
            }
            .packet(),
            self.cooldown(ar, id, 0, true),
        ];
        for t in 383101..383108 {
            packets.extend(ar.b(id, t, now, None));
        }
        packets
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
        if template == 383203 && ar.a(id).alive() {
            vec![self.cooldown(ar, id, 0, true)]
        } else {
            vec![]
        }
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let add = ar.skill_cooldown(id, 8000, None);
            let s = stm(ar, id);
            s.e_count = (s.e_count + 1).min(2);
            s.e_next_charge = if s.e_count < 2 {
                s.e_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 1, false));
        }
        stm(ar, id).assists.retain(|_, v| v.0 > now);
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let key = (target, ar.a(target).generation);
        let mark = stm(ar, id).assists.remove(&key);
        let hitting = st(ar, id).hitting;
        if !ar.a(id).alive()
            || ar.a(target).camp == ar.a(id).camp
            || ar.a(target).info.int("npc_template") != 0
            || !(hitting == Some(key)
                || mark.map_or(false, |(end, gen)| end >= now && gen == ar.a(id).generation))
        {
            return vec![];
        }
        let ratio = if hitting == Some(key) {
            dl(".15")
        } else {
            dl(".05")
        };
        let max_hp = ar.a(id).max_hp;
        let mut packets = ar.restore_hp(id, max_hp * ratio, now);
        let mp_add = if hitting == Some(key) { 15 } else { 5 };
        packets.extend(Self::resource_delta(ar, id, mp_add));
        for slot in [2u8, 10u8] {
            let cur = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
            let new_cd = now + pyround(to_f64(d((cur - now).max(0)) * (Dec::ONE - ratio)));
            ar.am(id).cooldowns.insert(slot, new_cd);
            packets.push(self.cooldown(ar, id, slot, false));
        }
        if st(ar, id).e_next_charge != 0 {
            let cur = st(ar, id).e_next_charge;
            stm(ar, id).e_next_charge =
                now + pyround(to_f64(d((cur - now).max(0)) * (Dec::ONE - ratio)));
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 383100 {
            return Some(piercing_step(
                ar,
                id,
                f,
                now,
                &Self::basic_hit,
                false,
                TANK_CONTACT_RADIUS,
            ));
        }
        if !matches!(f.template, 383211 | 383221) {
            return None;
        }
        let bid = f.context["bid"].as_u64().unwrap_or(0);
        if let Some(gen) = st(ar, id).bounces.get(&bid).map(|b| b.generation) {
            f.source_generation = gen;
        }
        let mut packets = Vec::new();
        let (start, end, choices) = if let Some(tid) = f.target {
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
                f.end = dest;
            }
            f.pos = e;
            (s, e, vec![tid])
        } else {
            let span = (f.finish - f.begin).max(1) as f64;
            let s = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
            let e = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
            (s, e, ar.enemies(id, false))
        };
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for tid in choices {
            if ar.a(tid).alive() && !ar.is_untargetable(tid) {
                if let Some(h) =
                    ar.actor_contact(start, end, tid, f.previous, now, TANK_CONTACT_RADIUS)
                {
                    contacts.push((h, tid));
                }
            }
        }
        if !contacts.is_empty() {
            contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let target = contacts[0].1;
            let blocked = ar.projectile_blocked(id, target, now);
            if !blocked {
                packets.extend(Self::bounce_hit(ar, id, &f, target, now));
            }
            packets.push(if blocked { expired(f.id) } else { blown(f.id) });
            return Some(packets);
        }
        if now >= f.finish {
            packets.push(expired(f.id));
            return Some(packets);
        }
        f.previous = now;
        ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let s = st(ar, id);
        if ar.a(id).alive() && (s.dash.is_some() || s.ready.as_ref().map_or(false, |r| r.slot == 2)) {
            return vec![];
        }
        let mut packets = Vec::new();
        if let Some(slot) = st(ar, id).ready.as_ref().map(|r| r.slot) {
            packets.push(Packet::new(
                1583,
                W::default().u32(id).u32(slot_id(slot)).done(),
            ));
        }
        packets.extend(Self::clear_form(ar, id, now));
        if !ar.a(id).alive() {
            let links: Vec<(u32, LinkCast)> =
                st(ar, id).links.iter().map(|(&k, v)| (k, v.clone())).collect();
            for (ident, cast) in links {
                if ar.has(ident) {
                    packets.extend(Self::end_link(ar, id, ident, &cast, now, false));
                }
            }
        }
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let Some(row) = table_row("BuffTemplate_table.xml", &[("nBuffId", template)]) else {
            return vec![];
        };
        if st(ar, id).ready.as_ref().map_or(false, |r| r.slot == 1)
            && matches!(row.i("nEffectType"), 30 | 35 | 66)
        {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "shadow_energy" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                ar.qc(id, now + 1000, kind, json!(gen));
                Self::resource_delta(ar, id, -5)
            }
            "shadow_link" => {
                let target = data[0].as_u64().unwrap_or(0) as u32;
                let serial = data[1].as_u64().unwrap_or(0);
                Self::link_step(ar, id, target, serial, now)
            }
            "shadow_link_slow" => {
                let tid = data[0].as_u64().unwrap_or(0) as u32;
                let tgen = data[1].as_u64().unwrap_or(0) as u32;
                if ar.has(tid) && ar.a(tid).alive() && ar.a(tid).generation == tgen {
                    ar.b(id, 383461, now, Some(tid))
                } else {
                    vec![]
                }
            }
            "shadow_field" => Self::field_step(ar, id, data.as_u64().unwrap_or(0), now),
            "shadow_ready" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let pos = ar.a(id).position_at(now);
                if cast.slot == 1 {
                    let bdest = ar.blink_destination(id, pos, cast.dest);
                    {
                        let a = ar.am(id);
                        a.position = bdest;
                        a.motion = None;
                        a.forced_until = now;
                    }
                    let mut packets = vec![
                        Scene {
                            moves: vec![move_event(bdest, 0, 5, id)],
                            ..Default::default()
                        }
                        .packet(),
                        Scene {
                            skills: vec![ar.skill_ev(id, 383201, pos, bdest, 0, 0)],
                            ..Default::default()
                        }
                        .packet(),
                    ];
                    for t in [383201, 383203, 383204, 383205] {
                        packets.extend(ar.b(id, t, now, None));
                    }
                    packets.push(self.cooldown(ar, id, 0, true));
                    packets.extend(ar.sync_speed(id, now));
                    return packets;
                }
                let mut packets = Vec::new();
                for t in [383312, 383313, 383314] {
                    packets.extend(ar.remove_buff(id, t, now, false));
                }
                for t in [383302, 383303, 383304, 383305] {
                    packets.extend(ar.b(id, t, now, None));
                }
                let elapsed = ar.set_motion(id, pos, cast.dest, 960, now, 3, false);
                ar.am(id).forced_until = now + elapsed;
                stm(ar, id).dash = Some(cast);
                let mdest = ar.a(id).motion.map(|m| m.1).unwrap_or(pos);
                packets.push(
                    Scene {
                        moves: vec![move_event(mdest, 960, 3, id)],
                        ..Default::default()
                    }
                    .packet(),
                );
                ar.qc(id, now + elapsed.min(20), "shadow_dash", json!(serial));
                packets
            }
            "shadow_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                let m_end = ar.a(id).motion.map(|m| m.3);
                if m_end.map_or(true, |end| now >= end) {
                    return Self::arrive(ar, id, cast, now);
                }
                ar.qc(id, (now + 20).min(m_end.unwrap()), kind, json!(serial));
                vec![]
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
        {
            return vec![];
        }
        if (slot == 1 && st(ar, id).e_count <= 0) || (slot == 0 && start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now) * Self::factor(ar, id);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 3000,
            2 => 25000,
            10 => 10000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            if !ar.has_buff(id, 383203, now) {
                let mut p = ar.shoot(
                    id,
                    383100,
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
                p.push(self.cooldown(ar, id, 0, false));
                return p;
            }
            let bid = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).bounces.insert(
                bid,
                BounceCtx {
                    power,
                    generation: gen,
                    hits: HashSet::new(),
                    index: 0,
                },
            );
            let mut packets = ar.shoot(
                id,
                383211,
                start,
                dest,
                now,
                Dec::ZERO,
                Shot {
                    school: School::Energy,
                    basic: true,
                    through_walls: true,
                    context: json!({ "bid": bid }),
                    ..Default::default()
                },
            );
            for t in [383203, 383204] {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 1 || slot == 2 {
            let pos = aimed(start, dest, if slot == 1 { 240.0 } else { 720.0 }, false);
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let cur = if !stopped.is_empty() { body } else { start };
            {
                let a = ar.am(id);
                a.position = cur;
                a.motion = None;
            }
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ready = Some(FormCast {
                serial,
                slot,
                dest: pos,
                power,
                generation: gen,
            });
            let mut packets = vec![Scene {
                skills: vec![ar.skill_ev(id, slot_id(slot), start, pos, 0, 1)],
                ..Default::default()
            }
            .packet()];
            if slot == 1 {
                let add = ar.skill_cooldown(id, 8000, None);
                let s = stm(ar, id);
                s.e_count -= 1;
                if s.e_next_charge == 0 {
                    s.e_next_charge = now + add;
                }
            } else {
                {
                    let a = ar.am(id);
                    a.info.extra.insert("untargetable".into(), json!(true));
                    a.info.extra.insert("damage_immune".into(), json!(true));
                }
                let (ident, pkt) = ar.add_object(id, 383311, pos);
                packets.push(pkt);
                ar.q(id, now + 1000, Kind::ObjectExpire(ident));
                for t in [383312, 383313, 383314] {
                    packets.extend(ar.b(id, t, now, None));
                }
            }
            ar.qc(
                id,
                now + if slot == 1 { 100 } else { 500 },
                "shadow_ready",
                json!(serial),
            );
            packets.push(self.cooldown(ar, id, slot, false));
            packets.extend(ar.sync_speed(id, now));
            packets.extend(stopped);
            return packets;
        }
        let mut packets = vec![Scene {
            skills: vec![ar.skill_ev(id, 383401, start, start, 0, 0)],
            ..Default::default()
        }
        .packet()];
        let mut lost_any = false;
        let gen = ar.a(id).generation;
        for target in ar.enemies(id, true) {
            if dist(start, ar.a(target).position_at(now)) > 216.0 {
                continue;
            }
            let (hit, lost) = Self::deal(
                ar,
                id,
                target,
                power * dl("1.5"),
                now,
                gen,
                Dmg {
                    school: School::Energy,
                    ..Default::default()
                },
            );
            packets.extend(hit);
            lost_any = lost_any || lost;
            if !ar.a(target).alive() {
                continue;
            }
            for t in [383403, 383404, 383405] {
                packets.extend(ar.b(id, t, now, Some(target)));
            }
            if !ar.has_buff(target, 383403, now) {
                continue;
            }
            let lserial = next_serial(ar, id);
            let tgen = ar.a(target).generation;
            let v403 = ar.a(target).buff_versions.get(&383403).copied().unwrap_or(0);
            let v404 = ar.a(target).buff_versions.get(&383404).copied().unwrap_or(0);
            stm(ar, id).links.insert(
                target,
                LinkCast {
                    serial: lserial,
                    target,
                    target_generation: tgen,
                    generation: gen,
                    power,
                    end: now + 3000,
                    next_tick_at: now + 1000,
                    version: v403,
                    debuff_version: v404,
                },
            );
            ar.qc(id, now + 100, "shadow_link", json!([target, lserial]));
        }
        if !st(ar, id).links.is_empty() {
            packets.extend(ar.b(id, 383406, now, None));
        }
        if lost_any {
            packets.extend(ar.b(id, 383402, now, None));
        }
        packets.push(self.cooldown(ar, id, 10, false));
        packets
    }
}
