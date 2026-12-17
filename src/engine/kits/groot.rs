//! Port of `server/groot_actions.py`.
//! kit: 10000002 Groot

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot, StatLoan};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::num::{d, dl, Dec, HitResult, School};
use super::super::protocol::{blown, expired, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 416100), (1, 416201), (2, 416301), (10, 416401)];
const BORROW_KEYS: [&str; 4] = ["iAttack", "iEgAtk", "iArmor", "iEgArmor"];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct DrainCast {
    serial: u64,
    power: Dec,
    end: i64,
    generation: u32,
}

#[derive(Clone)]
struct BorrowMeta {
    base: HashMap<String, Dec>,
    stacks: i64,
}

#[derive(Clone)]
struct MoveStep {
    end: i64,
    distance: f64,
}

#[derive(Clone)]
struct MovementMark {
    serial: u64,
    pos: P,
    end: i64,
    steps: Vec<MoveStep>,
    stage: i64,
    done: bool,
}

#[derive(Clone)]
struct FieldCast {
    id: u32,
    pos: P,
    power: Dec,
    end: i64,
    marks: HashMap<(u32, u32), MovementMark>,
}

#[derive(Default)]
struct State {
    serial: u64,
    passive_ready_at: i64,
    drain: Option<DrainCast>,
    fields: HashMap<u32, FieldCast>,
    borrows: HashMap<String, BorrowMeta>,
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

pub struct Groot;

impl Groot {
    fn borrow(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let gen = ar.a(id).generation;
        let tgen = ar.a(target).generation;
        let key = format!("groot:{}:{}:{}:{}", id, gen, target, tgen);
        let continuing = ar
            .a(id)
            .ext
            .stat_loans
            .get(&key)
            .map_or(false, |l| l.end > now && ar.has_buff(id, 416413, now))
            && st(ar, id).borrows.contains_key(&key);
        let (base, stacks) = if continuing {
            let old = st(ar, id).borrows.get(&key).unwrap();
            (old.base.clone(), (old.stacks + 1).min(10))
        } else {
            let mut b = HashMap::new();
            for &k in &BORROW_KEYS {
                b.insert(k.to_string(), ar.combat_stat(target, k, now));
            }
            (b, 1)
        };
        let mut values = HashMap::new();
        let mut neg_values = HashMap::new();
        for (k, &v) in &base {
            let amt = v * dl(".05") * d(stacks);
            values.insert(k.clone(), amt);
            neg_values.insert(k.clone(), -amt);
        }
        let mut packets = Vec::new();
        for (owner, templates) in [(id, [416412, 416413]), (target, [416415, 416416])] {
            for template in templates {
                packets.extend(ar.b(id, template, now, Some(owner)));
            }
        }
        stm(ar, id)
            .borrows
            .insert(key.clone(), BorrowMeta { base, stacks });
        ar.am(id).ext.stat_loans.insert(
            key.clone(),
            StatLoan {
                values,
                end: now + 2000,
                armor_buff: 416412,
                attack_buff: 416413,
            },
        );
        ar.am(target).ext.stat_loans.insert(
            key,
            StatLoan {
                values: neg_values,
                end: now + 2000,
                armor_buff: 416415,
                attack_buff: 416416,
            },
        );
        packets
    }

    fn field_tick(ar: &mut Arena, id: u32, token: u32, now: i64) -> Packets {
        let Some(pos) = st(ar, id).fields.get(&token).map(|f| f.pos) else {
            return vec![];
        };
        let my_camp = ar.a(id).camp;
        let mut packets = Vec::new();
        for tid in ar.ids() {
            if !ar.a(tid).alive() || dist(pos, ar.a(tid).position_at(now)) > 264.0 {
                continue;
            }
            if ar.a(tid).camp == my_camp {
                for template in [416321, 416322, 416325] {
                    packets.extend(ar.b(id, template, now, Some(tid)));
                }
            } else {
                packets.extend(ar.strip_defenses(tid, now));
                packets.extend(ar.b(id, 416323, now, Some(tid)));
                packets.extend(ar.b(id, 416324, now, Some(tid)));
                let tgen = ar.a(tid).generation;
                let key = (tid, tgen);
                let need_new = st(ar, id)
                    .fields
                    .get(&token)
                    .and_then(|f| f.marks.get(&key))
                    .map_or(true, |m| m.end <= now);
                if need_new {
                    let tpos = ar.a(tid).position_at(now);
                    let mserial = next_serial(ar, id);
                    if let Some(f) = stm(ar, id).fields.get_mut(&token) {
                        f.marks.insert(
                            key,
                            MovementMark {
                                serial: mserial,
                                pos: tpos,
                                end: now + 2000,
                                steps: Vec::new(),
                                stage: 0,
                                done: false,
                            },
                        );
                    }
                    ar.qc(
                        id,
                        now + 20,
                        "movement_mark",
                        json!([token, tid, tgen, mserial]),
                    );
                } else if let Some(m) = stm(ar, id)
                    .fields
                    .get_mut(&token)
                    .and_then(|f| f.marks.get_mut(&key))
                {
                    m.end = now + 2000;
                }
            }
        }
        packets
    }
}

impl Kit for Groot {
    fn name(&self) -> &'static str {
        "GrootActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let body = props(
            slot_id(slot),
            slot,
            -1,
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64,
            0,
        );
        Packet::new(1572, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.b(id, 416101, now, None)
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
        if !ar.a(id).alive()
            || hit.hp_loss <= Dec::ZERO
            || ar.a(id).hp >= ar.a(id).max_hp * dl(".8")
            || st(ar, id).passive_ready_at > now
        {
            return vec![];
        }
        stm(ar, id).passive_ready_at = now + 10000;
        let start = ar.a(id).position_at(now);
        let mut packets = vec![Scene {
            skills: vec![ar.skill_ev(id, 416111, start, start, id, 0)],
            ..Default::default()
        }
        .packet()];
        let heal = ar.a(id).max_hp * dl(".05");
        packets.extend(ar.restore_hp(id, heal, now));
        packets.extend(ar.buff(id, 416102, now, None, Some(3000), None, false));
        packets.extend(ar.cleanse(id, now));
        packets.extend(ar.b(id, 416104, now, None));
        packets.extend(ar.buff(id, 416105, now, None, Some(3000), None, false));
        let gen = ar.a(id).generation;
        let ver = ar.a(id).buff_versions.get(&416102).copied().unwrap_or(0);
        for offset in [1000, 2000, 3000] {
            ar.qc(id, now + offset, "regrowth", json!([gen, ver]));
        }
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if ar.a(id).alive() {
            return vec![];
        }
        let mut packets = Vec::new();
        if stm(ar, id).drain.take().is_some() {
            let cd = ar.skill_cooldown(id, 8000, Some(10));
            ar.am(id).cooldowns.insert(10, now + cd);
            packets.push(self.cooldown(ar, id, 10, false));
        }
        let field_ids: Vec<u32> = st(ar, id).fields.values().map(|f| f.id).collect();
        stm(ar, id).fields.clear();
        for fid in field_ids {
            packets.extend(ar.remove_object(fid, false));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 416201 {
            return None;
        }
        let dur = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / dur);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / dur).min(1.0));
        let wall = ar.geometry.wall_contact(start, end, 0.0, &[], true);
        let my_camp = ar.a(id).camp;
        for tid in ar.ids() {
            if ar.a(tid).alive() && ar.a(tid).camp != my_camp && ar.projectile_blocked(id, tid, now)
            {
                if let Some(hit) =
                    ar.actor_contact(start, end, tid, f.previous, now, TANK_CONTACT_RADIUS)
                {
                    if wall.map_or(true, |w| hit < w) {
                        return Some(vec![expired(f.id)]);
                    }
                }
            }
        }
        if wall.is_none() && now < f.finish {
            f.previous = now;
            ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
            return Some(vec![]);
        }
        let pos = match wall {
            Some(w) => point_at(start, end, w),
            None => end,
        };
        let mut packets = vec![blown(f.id)];
        for tid in ar.ids() {
            if ar.a(tid).alive()
                && ar.a(tid).camp != my_camp
                && dist(pos, ar.a(tid).position_at(now)) <= 168.0
            {
                let (dp, _) = ar.damage(
                    id,
                    f.raw,
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        ..Default::default()
                    },
                );
                packets.extend(dp);
                for template in [416202, 416203] {
                    packets.extend(ar.b(id, template, now, Some(tid)));
                }
            }
        }
        let (ident, pkt) = ar.add_object(id, 416204, pos);
        ar.q(id, now + 800, Kind::ObjectExpire(ident));
        packets.push(pkt);
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "regrowth" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let ver = data[1].as_i64().unwrap_or(0);
                if ar.a(id).alive()
                    && gen == ar.a(id).generation
                    && ar.a(id).buff_versions.get(&416102).copied() == Some(ver)
                {
                    let heal = ar.a(id).max_hp * dl(".02");
                    return ar.restore_hp(id, heal, now);
                }
                vec![]
            }
            "drain_tick" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).drain.clone() else {
                    return vec![];
                };
                if cast.serial != serial
                    || !ar.a(id).alive()
                    || cast.generation != ar.a(id).generation
                {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 416411, pos, pos, id, 0)],
                    ..Default::default()
                }
                .packet()];
                let my_camp = ar.a(id).camp;
                for tid in ar.ids() {
                    if ar.a(tid).alive()
                        && ar.a(tid).camp != my_camp
                        && dist(pos, ar.a(tid).position_at(now)) <= 192.0
                    {
                        let (hit, lost) = ar.damage(
                            id,
                            cast.power * dl(".42"),
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Energy,
                                ..Default::default()
                            },
                        );
                        packets.extend(hit);
                        if lost {
                            packets.extend(Self::borrow(ar, id, tid, now));
                            packets.extend(ar.restore_hp(id, cast.power * dl(".26"), now));
                        }
                    }
                }
                if now == cast.end {
                    stm(ar, id).drain = None;
                    packets.extend(ar.remove_buff(id, 416403, now, false));
                    packets.extend(ar.b(id, 416421, now, None));
                    let cd = ar.skill_cooldown(id, 8000, Some(10));
                    ar.am(id).cooldowns.insert(10, now + cd);
                    packets.push(self.cooldown(ar, id, 10, false));
                }
                packets
            }
            "field_open" => {
                let token = data.as_u64().unwrap_or(0) as u32;
                let Some(field) = st(ar, id).fields.get(&token).cloned() else {
                    return vec![];
                };
                let mut packets = ar.remove_object(field.id, true);
                let (new_id, pkt) = ar.add_object(id, 416311, field.pos);
                if let Some(f) = stm(ar, id).fields.get_mut(&token) {
                    f.id = new_id;
                }
                packets.push(pkt);
                let my_camp = ar.a(id).camp;
                for tid in ar.ids() {
                    if !ar.a(tid).alive() || dist(field.pos, ar.a(tid).position_at(now)) > 264.0 {
                        continue;
                    }
                    if ar.a(tid).camp == my_camp {
                        packets.extend(ar.restore_hp(tid, field.power * dl("1.95"), now));
                        packets.extend(ar.b(id, 416313, now, Some(tid)));
                    } else {
                        let (dp, _) = ar.damage(
                            id,
                            field.power * dl("2.47"),
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Energy,
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        packets.extend(ar.strip_defenses(tid, now));
                        packets.extend(ar.b(id, 416315, now, Some(tid)));
                    }
                }
                ar.qc(id, now, "field_tick", json!(token));
                packets
            }
            "field_tick" => {
                let token = data.as_u64().unwrap_or(0) as u32;
                let Some(field) = st(ar, id).fields.get(&token).cloned() else {
                    return vec![];
                };
                if now >= field.end {
                    stm(ar, id).fields.remove(&token);
                    return ar.remove_object(field.id, true);
                }
                ar.qc(id, (now + 500).min(field.end), "field_tick", json!(token));
                Self::field_tick(ar, id, token, now)
            }
            "movement_mark" => {
                let token = data[0].as_u64().unwrap_or(0) as u32;
                let tid = data[1].as_u64().unwrap_or(0) as u32;
                let tgen = data[2].as_u64().unwrap_or(0) as u32;
                let mserial = data[3].as_u64().unwrap_or(0);
                let key = (tid, tgen);
                let Some(mark) = st(ar, id)
                    .fields
                    .get(&token)
                    .and_then(|f| f.marks.get(&key))
                    .cloned()
                else {
                    return vec![];
                };
                if mark.serial != mserial
                    || !ar.actors.contains_key(&tid)
                    || !ar.a(tid).alive()
                    || ar.a(tid).generation != tgen
                    || now >= mark.end
                    || !ar.has_buff(tid, 416324, now)
                    || mark.done
                {
                    return vec![];
                }
                let pos = ar.a(tid).position_at(now);
                let (distance, prev_stage, end_ts) = {
                    let m = stm(ar, id)
                        .fields
                        .get_mut(&token)
                        .unwrap()
                        .marks
                        .get_mut(&key)
                        .unwrap();
                    m.steps.push(MoveStep {
                        end: now,
                        distance: dist(m.pos, pos),
                    });
                    m.steps.retain(|s| s.end > now - 2000);
                    m.pos = pos;
                    let total: f64 = m.steps.iter().map(|s| s.distance).sum();
                    (total, m.stage, m.end)
                };
                let stage = ((distance / 90.0).floor() as i64).min(3);
                let mut packets = Vec::new();
                if stage != prev_stage {
                    for template in [416341, 416342, 416343] {
                        packets.extend(ar.remove_buff(tid, template, now, false));
                    }
                    if stage > 0 {
                        packets.extend(ar.b(id, 416340 + stage, now, Some(tid)));
                    }
                    if let Some(m) = stm(ar, id)
                        .fields
                        .get_mut(&token)
                        .and_then(|f| f.marks.get_mut(&key))
                    {
                        m.stage = stage;
                    }
                }
                if distance >= 360.0 {
                    if let Some(m) = stm(ar, id)
                        .fields
                        .get_mut(&token)
                        .and_then(|f| f.marks.get_mut(&key))
                    {
                        m.done = true;
                    }
                    for template in [416351, 416352] {
                        packets.extend(ar.b(id, template, now, Some(tid)));
                    }
                    let raw = ar.a(tid).hp * dl(".25");
                    let (dp, _) = ar.damage(
                        id,
                        raw,
                        now,
                        Dmg {
                            target: Some(tid),
                            school: School::True,
                            ..Default::default()
                        },
                    );
                    packets.extend(dp);
                } else {
                    ar.qc(id, (now + 20).min(end_ts), "movement_mark", data.clone());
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
        if slot == 10 && st(ar, id).drain.is_some() {
            return vec![];
        }
        if (slot == 0 || slot == 1 || slot == 2)
            && (!ar.geometry.inside(dest) || (slot != 2 && start == dest))
        {
            return vec![];
        }
        if (slot == 1 || slot == 2)
            && dist(start, dest) > if slot == 1 { 480.0 } else { 360.0 }
        {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => ar.skill_cooldown(id, 6000, Some(1)),
            2 => ar.skill_cooldown(id, 30000, Some(2)),
            10 => 5000,
            _ => 0,
        };
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = if slot == 0 {
            ar.shoot(
                id,
                416100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Energy,
                    basic: true,
                    ..Default::default()
                },
            )
        } else if slot == 1 {
            let ident = ar.new_id(2);
            let bonus = ar.attr_bonus(id, &[37], now);
            let speed = pyround(600.0 * (1.0 + bonus.to_string().parse::<f64>().unwrap_or(0.0)));
            let duration = 1i64.max(pyround(dist(start, dest) * 1000.0 / speed as f64));
            let gen = ar.a(id).generation;
            let f = Flight {
                kind: "bullet".into(),
                id: ident,
                start,
                end: dest,
                begin: now,
                finish: now + duration,
                previous: now,
                raw: power * dl("1.89"),
                school: School::Energy,
                basic: false,
                template: 416201,
                proc_: false,
                source_generation: gen,
                target: None,
                target_generation: None,
                speed,
                pos: start,
                lifesteal: Dec::ZERO,
                attacker_ap: None,
                reflected: false,
                power: Dec::ZERO,
                hits: Default::default(),
                through_walls: false,
                attack_key: (0, 0, 0, 0),
                hp_fraction: None,
                critical_display: false,
                borrow_serial: None,
                context: Value::Null,
            };
            ar.q(id, now + duration.min(20), Kind::Flight(Box::new(f)));
            vec![Scene {
                fires: vec![W::default()
                    .u32(ident)
                    .u32(id)
                    .i16(pyround(start.0) as i16)
                    .i16(pyround(start.1) as i16)
                    .i16(pyround(dest.0) as i16)
                    .i16(pyround(dest.1) as i16)
                    .i16(speed as i16)
                    .u32(416201)
                    .done()],
                ..Default::default()
            }
            .packet()]
        } else if slot == 2 {
            let (ident, pkt) = ar.add_object(id, 416301, dest);
            stm(ar, id).fields.insert(
                ident,
                FieldCast {
                    id: ident,
                    pos: dest,
                    power,
                    end: now + 5000,
                    marks: HashMap::new(),
                },
            );
            ar.qc(id, now + 1000, "field_open", json!(ident));
            vec![
                Scene {
                    skills: vec![ar.skill_ev(id, 416301, start, dest, 0, 0)],
                    ..Default::default()
                }
                .packet(),
                pkt,
            ]
        } else {
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).drain = Some(DrainCast {
                serial,
                power,
                end: now + 5000,
                generation: gen,
            });
            let mut pkts = vec![Scene {
                skills: vec![ar.skill_ev(id, 416401, start, start, id, 0)],
                ..Default::default()
            }
            .packet()];
            for template in [416401, 416402, 416403] {
                pkts.extend(ar.b(id, template, now, None));
            }
            for offset in (500..=5000).step_by(500) {
                ar.qc(id, now + offset, "drain_tick", json!(serial));
            }
            pkts
        };
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
