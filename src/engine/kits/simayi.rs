//! Port of `server/simayi_actions.py` (`SimayiActions` + `SimaOrb`).
//! kit: 10000098 Simayi

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::{aimed, in_cone, piercing_step, prepare_displacement};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, blown, expired, move_event, props, removed, skill_event};
use super::hulu::{summon_info, summon_snapshot, turret};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 373100), (1, 373201), (2, 373301), (10, 373401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct CreateCast {
    id: u32,
    pos: P,
    power: Dec,
    generation: u32,
}

#[derive(Clone)]
struct VolleyHitMark {
    count: i64,
    end: i64,
    version: i64,
}

#[derive(Clone)]
struct VolleyCast {
    target: u32,
    target_generation: u32,
    power: Dec,
    generation: u32,
    hits: HashMap<(u32, u32), VolleyHitMark>,
}

struct State {
    serial: u64,
    e_count: i64,
    e_next_charge: i64,
    r_count: i64,
    r_next_charge: i64,
    orb_count: i64,
    creates: HashMap<u64, CreateCast>,
    volleys: HashMap<u64, VolleyCast>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            e_count: 3,
            e_next_charge: 0,
            r_count: 2,
            r_next_charge: 0,
            orb_count: 0,
            creates: HashMap::new(),
            volleys: HashMap::new(),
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

#[derive(Clone)]
struct OrbPush {
    serial: u64,
    previous: i64,
    finish: i64,
    hits: std::collections::HashSet<(u32, u32)>,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct OrbState {
    serial: u64,
    power: Dec,
    push: Option<OrbPush>,
}

fn ost(ar: &Arena, id: u32) -> &OrbState {
    ar.a(id).st::<OrbState>()
}

fn ostm(ar: &mut Arena, id: u32) -> &mut OrbState {
    ar.am(id).st_mut::<OrbState>()
}

pub struct Simayi;

impl Simayi {
    fn orbs(ar: &mut Arena, id: u32, count: i64, now: i64) -> Packets {
        let clamped = count.min(3);
        stm(ar, id).orb_count = clamped;
        let mut packets = Vec::new();
        for t in [373102, 373103, 373104] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        if clamped > 0 {
            packets.extend(ar.buff(id, 373101 + clamped, now, None, None, None, false));
        }
        packets.push(Simayi.cooldown(ar, id, 2, true));
        packets
    }

    fn hit(ar: &mut Arena, id: u32, raw: Dec, target: u32, now: i64, generation: u32) -> Packets {
        let was_alive = ar.a(target).alive();
        let mut packets = ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, ..Default::default() }).0;
        if was_alive
            && !ar.a(target).alive()
            && !ar.a(target).info.npc()
            && ar.a(id).alive()
            && ar.a(id).generation == generation
        {
            packets.extend(Self::orbs(ar, id, 3, now));
            ar.am(id).cooldowns.insert(2, now);
            packets.push(Simayi.cooldown(ar, id, 2, false));
        }
        packets
    }

    fn basic_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let was_alive = ar.a(target).alive();
        let mut packets = ar
            .damage(id, f.raw, now, Dmg { target: Some(target), school: School::Energy, basic: true, ..Default::default() })
            .0;
        if was_alive
            && !ar.a(target).alive()
            && !ar.a(target).info.npc()
            && ar.a(id).alive()
            && ar.a(id).generation == f.source_generation
        {
            packets.extend(Self::orbs(ar, id, 3, now));
            ar.am(id).cooldowns.insert(2, now);
            packets.push(Simayi.cooldown(ar, id, 2, false));
        }
        packets
    }

    fn new_orb(ar: &mut Arena, id: u32, pos: P, power: Dec, generation: u32, now: i64) -> Packets {
        let Some(pos) = ar.free_position(pos, now, &[], &[]) else { return vec![]; };
        let tank_id = ar.a(id).info.tank_id;
        let info = summon_info(
            ar,
            id,
            373201,
            tank_id,
            "Orb",
            &[
                ("source_generation", json!(generation)),
                ("untargetable", json!(true)),
                ("damage_immune", json!(true)),
            ],
        );
        let orb_id = ar.new_id(5);
        let camp = ar.a(id).camp;
        ar.spawn_actor_kit(orb_id, info, camp, pos, &SimaOrb);
        ar.am(orb_id).cooldowns.clear();
        ostm(ar, orb_id).power = power;
        ar.qc(orb_id, now + 8000, "sima_orb_expire", json!(null));
        let mut packets = vec![summon_snapshot(ar, orb_id, 373201, 0, now)];
        for t in [373202, 373203, 373204, 373440] {
            packets.extend(ar.buff(orb_id, t, now, None, Some(8000), None, false));
        }
        packets
    }

    fn reduce(ar: &mut Arena, id: u32, now: i64, generation: u32) -> Packets {
        if !ar.a(id).alive() || ar.a(id).generation != generation {
            return vec![];
        }
        let e_nc = st(ar, id).e_next_charge;
        if e_nc > now {
            let scaled = Dec::from(e_nc - now) * dl(".9");
            stm(ar, id).e_next_charge = now + pyround(scaled.to_string().parse::<f64>().unwrap_or(0.0));
        }
        let r_nc = st(ar, id).r_next_charge;
        if r_nc > now {
            let scaled = Dec::from(r_nc - now) * dl(".9");
            stm(ar, id).r_next_charge = now + pyround(scaled.to_string().parse::<f64>().unwrap_or(0.0));
        }
        let rem2 = (ar.a(id).cooldowns.get(&2).copied().unwrap_or(0) - now).max(0);
        let scaled2 = Dec::from(rem2) * dl(".9");
        ar.am(id).cooldowns.insert(2, now + pyround(scaled2.to_string().parse::<f64>().unwrap_or(0.0)));
        vec![
            Simayi.cooldown(ar, id, 1, false),
            Simayi.cooldown(ar, id, 2, false),
            Simayi.cooldown(ar, id, 10, false),
        ]
    }
}

impl Kit for Simayi {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge, &mut s.r_next_charge]
    }

    fn name(&self) -> &'static str { "SimayiActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }
    fn bot_e_next_charge(&self, ar: &Arena, id: u32) -> Option<i64> { Some(st(ar, id).e_next_charge) }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let skill = if slot == 2 && s.orb_count > 0 { 373310 + (s.orb_count as u32) * 10 } else { slot_id(slot) };
        let count = if slot == 1 { s.e_count as i8 } else if slot == 10 { s.r_count as i8 } else { -1 };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let next = if slot == 1 { s.e_next_charge } else if slot == 10 { s.r_next_charge } else { 0 }.max(0) as u64;
        let body = props(skill, slot, count, end, next);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).orb_count = 0;
        let gen = ar.a(id).generation;
        ar.qc(id, now + 5000, "sima_passive", json!(gen));
        let mut packets = ar.buff(id, 373101, now, None, None, None, false);
        packets.extend(ar.buff(id, 373111, now, None, None, None, false));
        packets.push(self.cooldown(ar, id, 2, true));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for (is_e, max_c, period, slot) in [(true, 3i64, 6000i64, 1u8), (false, 2, 8000, 10)] {
            let mut end = if is_e { st(ar, id).e_next_charge } else { st(ar, id).r_next_charge };
            while end != 0 && end <= now {
                let count = (if is_e { st(ar, id).e_count } else { st(ar, id).r_count } + 1).min(max_c);
                if is_e { stm(ar, id).e_count = count; } else { stm(ar, id).r_count = count; }
                end = if count < max_c { end + ar.skill_cooldown(id, period, None) } else { 0 };
                if is_e { stm(ar, id).e_next_charge = end; } else { stm(ar, id).r_next_charge = end; }
                packets.push(self.cooldown(ar, id, slot, false));
            }
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 373100 {
            return Some(piercing_step(ar, id, f, now, &Self::basic_hit, false, 36.0));
        }
        let target = f.target.unwrap_or(0);
        if !ar.has(target)
            || !ar.a(target).alive()
            || Some(ar.a(target).generation) != f.target_generation
        {
            return Some(vec![expired(f.id)]);
        }
        let start = f.pos;
        let dest = ar.a(target).position_at(now);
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
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for t in ar.enemies(id, false) {
            if let Some(h) = ar.actor_contact(start, end, t, f.previous, now, 36.0) {
                contacts.push((h, t));
            }
        }
        if !contacts.is_empty() {
            contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let other = contacts[0].1;
            let blocked = ar.projectile_blocked(id, other, now);
            if !blocked {
                let vid = f.context.as_u64().unwrap_or(0);
                if let Some((power, gen, count)) = st(ar, id).volleys.get(&vid).map(|v| {
                    let key = (other, ar.a(other).generation);
                    let cnt = v.hits.get(&key).map_or(0, |m| {
                        if m.end > now && ar.a(other).buff_versions.get(&373311).copied() == Some(m.version) {
                            m.count
                        } else {
                            0
                        }
                    });
                    (v.power, v.generation, cnt)
                }) {
                    let raw = power * (Dec::ONE + dl(".5") * Dec::from(count));
                    packets.extend(Self::hit(ar, id, raw, other, now, gen));
                    let new_stacks = (count + 1).min(10);
                    for t in 373311..373315 {
                        packets.extend(ar.buff(id, t, now, Some(other), None, Some(new_stacks), false));
                    }
                    if ar.has_buff(other, 373311, now) {
                        let ver = ar.a(other).buff_versions.get(&373311).copied().unwrap_or(0);
                        let key = (other, ar.a(other).generation);
                        if let Some(v) = stm(ar, id).volleys.get_mut(&vid) {
                            v.hits.insert(key, VolleyHitMark { count: new_stacks, end: now + 1000, version: ver });
                        }
                    }
                    if ar.a(id).alive() && ar.a(id).generation == gen {
                        packets.extend(ar.restore_hp(id, power * dl(".5"), now));
                    }
                }
            }
            if blocked {
                packets.push(expired(f.id));
            } else {
                packets.push(blown(f.id));
            }
            return Some(packets);
        }
        if now >= f.finish {
            packets.push(expired(f.id));
            return Some(packets);
        }
        f.previous = now;
        let due = (now + 20).min(f.finish);
        ar.q(id, due, Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "sima_remaining" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if ar.a(id).alive() && ar.a(id).generation == gen {
                    ar.buff(id, 373106, now, None, None, None, false)
                } else {
                    vec![]
                }
            }
            "sima_passive" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                ar.qc(id, now + 5000, "sima_passive", json!(gen));
                let cur = st(ar, id).orb_count;
                if cur < 3 { Self::orbs(ar, id, cur + 1, now) } else { vec![] }
            }
            "sima_create" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = stm(ar, id).creates.remove(&serial) else {
                    return vec![];
                };
                let mut packets = ar.remove_object(cast.id, false);
                for target in ar.enemies(id, true) {
                    if dist(cast.pos, ar.a(target).position_at(now)) <= 108.0 {
                        packets.extend(Self::hit(ar, id, cast.power * dl("1.83"), target, now, cast.generation));
                    }
                }
                packets.extend(Self::new_orb(ar, id, cast.pos, cast.power, cast.generation, now));
                packets
            }
            "sima_volley" => {
                let vid = data[0].as_u64().unwrap_or(0);
                let origin = if data[1].is_null() {
                    None
                } else {
                    Some((data[1][0].as_f64().unwrap_or(0.0), data[1][1].as_f64().unwrap_or(0.0)))
                };
                let template = data[2].as_u64().unwrap_or(0) as u32;
                let Some((target, tgen, gen)) = st(ar, id).volleys.get(&vid).map(|v| (v.target, v.target_generation, v.generation)) else {
                    return vec![];
                };
                if !ar.a(id).alive()
                    || ar.a(id).generation != gen
                    || !ar.has(target)
                    || !ar.a(target).alive()
                    || ar.a(target).generation != tgen
                {
                    return vec![];
                }
                let pos = origin.unwrap_or_else(|| ar.a(id).position_at(now));
                let tpos = ar.a(target).position_at(now);
                ar.shoot(id, (template) as i64, pos, tpos, now, Dec::ZERO, Shot {
                        school: School::Energy,
                        target: Some(target),
                        through_walls: true,
                        context: json!(vid),
                        ..Default::default()
                    })
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target_id: u32, now: i64) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10)
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || now < ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0)
        {
            return vec![];
        }
        if (matches!(slot, 0 | 10) && start == dest)
            || (slot == 1 && st(ar, id).e_count <= 0)
            || (slot == 10 && st(ar, id).r_count <= 0)
        {
            return vec![];
        }
        if slot == 2 {
            if !ar.has(target_id)
                || !ar.enemies(id, false).contains(&target_id)
                || dist(start, ar.a(target_id).position_at(now)) > 720.0
                || !team_visible(ar, id, target_id, now)
            {
                return vec![];
            }
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 2000,
            2 => 20000,
            10 => 2000,
            _ => 0,
        };
        let cd = now + ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, cd);
        if slot == 0 {
            let mut packets = ar.shoot(id, 373100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() });
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 1 {
            stm(ar, id).e_count -= 1;
            if st(ar, id).e_next_charge == 0 {
                stm(ar, id).e_next_charge = now + ar.skill_cooldown(id, 6000, None);
            }
            let pos = aimed(start, dest, 600.0, false);
            let (ident, p) = ar.add_object(id, 373201, pos);
            ar.q(id, now + 950, Kind::ObjectExpire(ident));
            let (second, q) = ar.add_object(id, 373202, pos);
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).creates.insert(serial, CreateCast { id: second, pos, power, generation: gen });
            ar.qc(id, now + 300, "sima_create", json!(serial));
            return vec![p, q, self.cooldown(ar, id, 1, false)];
        }
        if slot == 10 {
            stm(ar, id).r_count -= 1;
            if st(ar, id).r_next_charge == 0 {
                stm(ar, id).r_next_charge = now + ar.skill_cooldown(id, 8000, None);
            }
            let mut packets = vec![
                Scene { skills: vec![skill_event(373401, start, dest, 0, id, 0)], ..Default::default() }.packet(),
                self.cooldown(ar, id, 10, false),
            ];
            let orbs: Vec<u32> = ar
                .ids()
                .into_iter()
                .filter(|&a| {
                    let act = ar.a(a);
                    act.alive()
                        && act.info.int("npc_template") == 373201
                        && act.info.int("owner") as u32 == id
                        && in_cone(act.position_at(now), start, dest, 384.0, 45.0)
                })
                .collect();
            let gen = ar.a(id).generation;
            for other in ar.enemies(id, true) {
                let pos = ar.a(other).position_at(now);
                if !in_cone(pos, start, dest, 384.0, 45.0) {
                    continue;
                }
                packets.extend(Self::hit(ar, id, power * dl("1.83"), other, now, gen));
                if ar.pk.as_ref().map_or(false, |p| p.finished) {
                    return packets;
                }
                if ar.a(other).alive() && !ar.cc_immune(other, now, false) {
                    let (p0, stopped) = prepare_displacement(ar, other, now, false, false);
                    packets.extend(stopped);
                    let push_dest = aimed(start, p0, dist(start, p0) + 168.0, true);
                    ar.set_motion(other, p0, push_dest, 504, now, 1, false);
                    let m = ar.a(other).motion.unwrap();
                    ar.am(other).forced_until = m.3;
                    packets.push(Scene { moves: vec![move_event(m.1, 504, 1, other)], ..Default::default() }.packet());
                }
                packets.extend(ar.buff(id, 373404, now, Some(other), None, None, false));
            }
            for orb in orbs {
                let pos = ar.a(orb).position_at(now);
                let endpoint = aimed(start, pos, dist(start, pos) + 480.0, true);
                let duration = ar.set_motion(orb, pos, endpoint, 960, now, 1, false);
                let m_end = ar.a(orb).motion.map(|m| m.1).unwrap_or(endpoint);
                let oserial = {
                    let os = ostm(ar, orb);
                    os.serial += 1;
                    os.serial
                };
                ostm(ar, orb).push = Some(OrbPush {
                    serial: oserial,
                    previous: now,
                    finish: now + duration,
                    hits: std::collections::HashSet::new(),
                    power,
                    generation: gen,
                });
                ar.qc(orb, now + 20.min(duration), "sima_orb_push", json!(oserial));
                packets.extend(ar.buff(orb, 373403, now, None, None, None, false));
                packets.push(Scene { moves: vec![move_event(m_end, 960, 1, orb)], ..Default::default() }.packet());
            }
            return packets;
        }
        let orbs: Vec<u32> = ar
            .ids()
            .into_iter()
            .filter(|&a| {
                let act = ar.a(a);
                act.alive() && act.info.int("npc_template") == 373201 && act.info.int("owner") as u32 == id
            })
            .collect();
        let vid = next_serial(ar, id);
        let gen = ar.a(id).generation;
        let tgen = ar.a(target_id).generation;
        stm(ar, id).volleys.insert(
            vid,
            VolleyCast {
                target: target_id,
                target_generation: tgen,
                power,
                generation: gen,
                hits: HashMap::new(),
            },
        );
        let count = st(ar, id).orb_count;
        let template = if count > 0 { 373310 + (count as u32) * 10 } else { 373301 };
        let tpos = ar.a(target_id).position_at(now);
        let mut packets = vec![Scene { skills: vec![skill_event(template, start, tpos, target_id, id, 0)], ..Default::default() }.packet()];
        packets.extend(ar.buff(id, 373301, now, Some(target_id), None, None, false));
        packets.extend(ar.buff(id, 373350, now, Some(target_id), None, None, false));
        packets.extend(ar.buff(id, 373330, now, None, None, None, false));
        for index in 0..count {
            ar.qc(id, now + index * 500, "sima_volley", json!([vid, null, template]));
        }
        if count >= 2 {
            packets.extend(ar.buff(id, if count == 3 { 373105 } else { 373106 }, now, None, None, None, false));
        }
        if count == 3 {
            ar.qc(id, now + 500, "sima_remaining", json!(gen));
        }
        packets.extend(Self::orbs(ar, id, 0, now));
        for orb in orbs {
            let pos = ar.a(orb).position_at(now);
            ar.qc(id, now, "sima_volley", json!([vid, [pos.0, pos.1], 373310]));
            packets.extend(SimaOrb::despawn(ar, orb, now));
        }
        packets.push(self.cooldown(ar, id, 2, false));
        packets
    }
}

struct SimaOrb;

impl SimaOrb {
    fn despawn(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if !ar.a(id).alive() {
            return vec![];
        }
        let pos = ar.a(id).position_at(now);
        let gen = ar.a(id).generation;
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.hp = Dec::ZERO;
            a.info.extra.insert("hp".into(), json!(0));
        }
        ostm(ar, id).push = None;
        ar.q(id, now + 2000, Kind::Respawn(gen));
        let mut packets = Vec::new();
        let keys: Vec<(u32, i64)> = ar.active_buffs.keys().copied().collect();
        for (owner, tmpl) in keys {
            if owner == id {
                packets.extend(ar.remove_buff(id, tmpl, now, false));
            }
        }
        packets.push(removed(id));
        packets
    }
}

impl Kit for SimaOrb {
    fn name(&self) -> &'static str { "SimaOrb" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(OrbState::default()) }
    fn no_speed_sync(&self) -> bool { true }
    fn slots(&self) -> &'static [u8] { &[] }
    fn cast(&self, _: &mut Arena, _: u32, _: u8, _: P, _: P, _: u32, _: i64) -> Packets { vec![] }

    fn respawn_override(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Option<Packets> {
        Some(turret::respawn(ar, id, now, generation))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        let owner = ar.a(id).info.int("owner") as u32;
        if !ar.has(owner) {
            return vec![];
        }
        match kind {
            "sima_orb_expire" => {
                if !ar.a(id).alive() {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let power = ost(ar, id).power;
                let sgen = ar.a(id).info.int("source_generation") as u32;
                let mut packets = vec![Scene { skills: vec![skill_event(373430, pos, pos, 0, id, 0)], ..Default::default() }.packet()];
                for target in ar.enemies(owner, true) {
                    if dist(pos, ar.a(target).position_at(now)) <= 96.0 {
                        packets.extend(Simayi::hit(ar, owner, power * dl("1.83"), target, now, sgen));
                    }
                }
                packets.extend(Self::despawn(ar, id, now));
                packets
            }
            "sima_orb_push" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = ost(ar, id).push.clone().filter(|p| p.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let mut packets = Vec::new();
                for target in ar.enemies(owner, false) {
                    let key = (target, ar.a(target).generation);
                    if ost(ar, id).push.as_ref().map_or(true, |p| p.hits.contains(&key))
                        || ar.actor_contact(start, end, target, cast.previous, now, 36.0).is_none()
                    {
                        continue;
                    }
                    if let Some(p) = ostm(ar, id).push.as_mut() {
                        p.hits.insert(key);
                    }
                    let tpos = ar.a(target).position_at(now);
                    packets.extend(Simayi::hit(ar, owner, cast.power * dl("2.04"), target, now, cast.generation));
                    packets.extend(Simayi::reduce(ar, owner, now, cast.generation));
                    packets.extend(ar.buff(owner, 373421, now, Some(target), None, None, false));
                    packets.extend(Simayi::new_orb(ar, owner, tpos, cast.power, cast.generation, now));
                }
                let m_end = ar.a(id).motion.map(|m| m.3);
                if m_end.map_or(true, |me| now >= me) || now >= cast.finish {
                    ar.am(id).position = end;
                    ar.am(id).motion = None;
                    ostm(ar, id).push = None;
                    packets.extend(ar.remove_buff(id, 373403, now, false));
                    return packets;
                }
                let due = (now + 20).min(m_end.unwrap()).min(cast.finish);
                if let Some(p) = ostm(ar, id).push.as_mut() {
                    p.previous = now;
                }
                ar.qc(id, due, "sima_orb_push", json!(serial));
                packets
            }
            _ => vec![],
        }
    }
}
