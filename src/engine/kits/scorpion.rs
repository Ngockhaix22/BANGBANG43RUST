//! Port of `server/scorpion_actions.py`.
//! kit: 10000069 Scorpion

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::Row;
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{blown, expired, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;

const SLOTS: [(u8, u32); 4] = [(0, 343100), (1, 343201), (2, 343301), (10, 343401)];
const DOT_STRS: [&str; 10] = [
    ".10", ".13", ".16", ".20", ".24", ".31", ".38", ".48", ".60", ".75",
];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct PoisonMark {
    serial: u64,
    stacks: usize,
    template: i64,
    version: i64,
    end: i64,
    power: Dec,
    source_generation: u32,
    target_generation: u32,
}

#[derive(Clone)]
struct SprayCast {
    serial: u64,
    generation: u32,
    power: Dec,
    direction: P,
}

struct State {
    serial: u64,
    marks: HashMap<u32, PoisonMark>,
    spray: Option<SprayCast>,
    space_count: i64,
    space_next_charge: i64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            marks: HashMap::new(),
            spray: None,
            space_count: 2,
            space_next_charge: 0,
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

pub struct Scorpion;

impl Scorpion {
    fn basic_slot(ar: &Arena, id: u32) -> Packets {
        let mut out = Vec::new();
        if id == 1 {
            out.push(Scorpion.cooldown(ar, id, 0, true));
        }
        out.push(Scorpion.cooldown(ar, id, 0, false));
        out
    }

    fn mark_valid(ar: &Arena, id: u32, tid: u32, mark: &PoisonMark, now: i64, final_tick: bool) -> bool {
        let cur = st(ar, id).marks.get(&tid);
        if cur.map_or(true, |m| m.serial != mark.serial) {
            return false;
        }
        if !ar.actors.contains_key(&tid) || !ar.a(tid).alive() {
            return false;
        }
        let t = ar.a(tid);
        t.generation == mark.target_generation
            && t.buff_versions.get(&mark.template).copied() == Some(mark.version)
            && (if final_tick {
                now <= mark.end
            } else {
                now < mark.end
            })
            && (final_tick || ar.has_buff(tid, mark.template, now))
    }

    fn poison(ar: &mut Arena, id: u32, target: u32, power: Dec, generation: u32, now: i64) -> Packets {
        let fake: Row = Arc::new(HashMap::from([("nEffectType".into(), "201".into())]));
        if !ar.a(target).alive() || ar.a(target).kit.reject_buff(ar, target, &fake, id, now) {
            return vec![];
        }
        let old = st(ar, id).marks.get(&target).cloned();
        let valid = old.as_ref().map_or(false, |m| {
            m.source_generation == generation && Self::mark_valid(ar, id, target, m, now, false)
        });
        let count = if valid {
            (old.as_ref().unwrap().stacks + 1).min(10)
        } else {
            1
        };
        let mut packets = Vec::new();
        for template in 343111..343121 {
            if ar.has_buff(target, template, now) {
                packets.extend(ar.remove_buff(target, template, now, false));
            }
        }
        let template = 343110 + count as i64;
        packets.extend(ar.b(id, template, now, Some(target)));
        let ver = ar.a(target).buff_versions.get(&template).copied().unwrap_or(0);
        let tgen = ar.a(target).generation;
        let serial = if valid {
            old.as_ref().unwrap().serial
        } else {
            next_serial(ar, id)
        };
        stm(ar, id).marks.insert(
            target,
            PoisonMark {
                serial,
                stacks: count,
                template,
                version: ver,
                end: now + 5000,
                power,
                source_generation: generation,
                target_generation: tgen,
            },
        );
        if !valid {
            ar.qc(id, now + 1000, "scorpion_dot", json!([target, serial]));
        }
        packets
    }

    fn consume(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let Some(mark) = stm(ar, id).marks.remove(&target) else {
            return vec![];
        };
        if ar.has_buff(target, mark.template, now)
            && ar.a(target).buff_sources.get(&mark.template).copied() == Some(id)
        {
            ar.remove_buff(target, mark.template, now, false)
        } else {
            vec![]
        }
    }

    fn explode(ar: &mut Arena, id: u32, target: u32, center: P, stacks: usize, power: Dec, now: i64) -> Packets {
        let mut packets = Vec::new();
        let raw = power * (Dec::ONE + dl(".5") * d(((stacks - 1) / 3) as i64));
        let my_camp = ar.a(id).camp;
        for vid in ar.ids() {
            if ar.a(vid).alive()
                && ar.a(vid).camp != my_camp
                && dist(center, ar.a(vid).position_at(now)) <= 120.0
            {
                let (dp, _) = ar.damage(
                    id,
                    raw,
                    now,
                    Dmg {
                        target: Some(vid),
                        school: School::Energy,
                        lifesteal: dl(".25"),
                        ..Default::default()
                    },
                );
                packets.extend(dp);
            }
        }
        if stacks == 10 {
            packets.extend(ar.b(id, 343321, now, Some(target)));
            packets.extend(ar.b(id, 343322, now, Some(target)));
        }
        packets
    }
}

impl Kit for Scorpion {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.space_next_charge]
    }

    fn name(&self) -> &'static str {
        "ScorpionActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(2)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 && ar.has_buff(id, 343201, ar.clock()) {
            343211
        } else {
            slot_id(slot)
        };
        let s = st(ar, id);
        let body = props(
            skill,
            slot,
            if slot == 2 { s.space_count as i8 } else { -1 },
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64,
            if slot == 2 {
                s.space_next_charge.max(0) as u64
            } else {
                0
            },
        );
        if changed {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.b(id, 343101, now, None);
        packets.extend(ar.b(id, 343102, now, None));
        packets.extend(Self::basic_slot(ar, id));
        packets
    }

    fn after_remove_buff(
        &self,
        ar: &mut Arena,
        id: u32,
        template: i64,
        _now: i64,
        _expired: bool,
        existed: bool,
    ) -> Packets {
        if template == 343201 && existed {
            Self::basic_slot(ar, id)
        } else {
            vec![]
        }
    }

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).space_next_charge != 0 && now >= st(ar, id).space_next_charge {
            while st(ar, id).space_count < 2 && now >= st(ar, id).space_next_charge {
                let add = ar.skill_cooldown(id, 15000, None);
                let s = stm(ar, id);
                s.space_count += 1;
                s.space_next_charge += add;
            }
            if st(ar, id).space_count == 2 {
                stm(ar, id).space_next_charge = 0;
            }
            packets.push(self.cooldown(ar, id, 2, false));
        }
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, _now: i64, _stun: bool) -> Packets {
        stm(ar, id).spray = None;
        vec![]
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, _now: i64) -> Packets {
        stm(ar, id).marks.remove(&target);
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        let dur = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / dur);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / dur).min(1.0));
        let enhanced = f.template == 343211;
        let radius = if enhanced { 60.0 } else { 36.0 };
        let my_camp = ar.a(id).camp;
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for tid in ar.ids() {
            let t = ar.a(tid);
            if t.alive()
                && t.camp != my_camp
                && !ar.is_untargetable(tid)
                && !f.hits.contains(&(tid, t.generation))
            {
                if let Some(hit) = ar.actor_contact(start, end, tid, f.previous, now, radius) {
                    contacts.push((hit, tid));
                }
            }
        }
        contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let wall = if enhanced {
            None
        } else {
            ar.geometry.wall_contact(start, end, 0.0, &[], true)
        };
        let mut packets = Vec::new();
        for (contact, ident) in contacts {
            if let Some(w) = wall {
                if contact >= w {
                    break;
                }
            }
            let tgen = ar.a(ident).generation;
            f.hits.insert((ident, tgen));
            if ar.projectile_blocked(id, ident, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            let (dp, _) = ar.damage(
                id,
                f.raw,
                now,
                Dmg {
                    target: Some(ident),
                    school: School::Energy,
                    basic: true,
                    ..Default::default()
                },
            );
            packets.extend(dp);
            packets.extend(Self::poison(ar, id, ident, f.power, f.source_generation, now));
            if !enhanced {
                packets.push(blown(f.id));
                return Some(packets);
            }
        }
        if now >= f.finish || wall.is_some() {
            packets.push(if wall.is_some() {
                blown(f.id)
            } else {
                expired(f.id)
            });
            return Some(packets);
        }
        f.previous = now;
        ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "scorpion_dot" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let serial = data[1].as_u64().unwrap_or(0);
                let Some(mark) = st(ar, id).marks.get(&ident).cloned() else {
                    return vec![];
                };
                if mark.serial != serial {
                    return vec![];
                }
                if !Self::mark_valid(ar, id, ident, &mark, now, true) {
                    if st(ar, id).marks.get(&ident).map_or(false, |m| m.serial == serial) {
                        stm(ar, id).marks.remove(&ident);
                    }
                    return vec![];
                }
                let steal = if ar.a(id).generation == mark.source_generation && ar.a(id).alive() {
                    dl(".5")
                } else {
                    Dec::ZERO
                };
                let (packets, _) = ar.damage(
                    id,
                    mark.power * dl(DOT_STRS[mark.stacks - 1]),
                    now,
                    Dmg {
                        target: Some(ident),
                        school: School::Energy,
                        lifesteal: steal,
                        periodic: true,
                        ..Default::default()
                    },
                );
                if let Some(cur) = st(ar, id).marks.get(&ident).cloned() {
                    if cur.serial == serial {
                        if now < cur.end {
                            ar.qc(id, now + 1000, "scorpion_dot", data.clone());
                        } else {
                            stm(ar, id).marks.remove(&ident);
                        }
                    }
                }
                packets
            }
            "scorpion_spray" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).spray.clone() else {
                    return vec![];
                };
                if cast.serial != serial
                    || !ar.a(id).alive()
                    || ar.a(id).generation != cast.generation
                {
                    return vec![];
                }
                let center = ar.a(id).position_at(now);
                let dest = (
                    pyround(center.0 + cast.direction.0 * 480.0) as f64,
                    pyround(center.1 + cast.direction.1 * 480.0) as f64,
                );
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 343401, center, dest, 0, 0)],
                    ..Default::default()
                }
                .packet()];
                let cos15 = 15.0_f64.to_radians().cos();
                let my_camp = ar.a(id).camp;
                for tid in ar.ids() {
                    if !ar.a(tid).alive() || ar.a(tid).camp == my_camp || ar.is_untargetable(tid) {
                        continue;
                    }
                    let pos = ar.a(tid).position_at(now);
                    let distance = dist(center, pos);
                    let dot =
                        (pos.0 - center.0) * cast.direction.0 + (pos.1 - center.1) * cast.direction.1;
                    if distance <= 480.0 && (distance == 0.0 || dot >= distance * cos15) {
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl(".58"),
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Energy,
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        packets.extend(Self::poison(ar, id, tid, cast.power, cast.generation, now));
                    }
                }
                if st(ar, id).spray.as_ref().map_or(false, |s| s.serial == serial) {
                    if index < 4 {
                        ar.qc(id, now + 300, "scorpion_spray", json!([serial, index + 1]));
                    } else {
                        stm(ar, id).spray = None;
                    }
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
        if slot == 2 && st(ar, id).space_count <= 0 {
            return vec![];
        }
        if (slot == 0 || slot == 10) && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 5000,
            10 => 8000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = Vec::new();
        if slot == 0 {
            let template = if ar.has_buff(id, 343201, now) {
                343211
            } else {
                343100
            };
            packets.extend(ar.shoot(
                id,
                template,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Energy,
                    basic: true,
                    power: Some(power),
                    ..Default::default()
                },
            ));
        } else if slot == 1 {
            for template in [343201, 343202, 343203] {
                packets.extend(ar.b(id, template, now, None));
            }
            packets.extend(Self::basic_slot(ar, id));
        } else if slot == 10 {
            let length = dist(start, dest);
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).spray = Some(SprayCast {
                serial,
                generation: gen,
                power,
                direction: ((dest.0 - start.0) / length, (dest.1 - start.1) / length),
            });
            packets.extend(self.event(ar, id, now, "scorpion_spray", &json!([serial, 0])));
        } else {
            if st(ar, id).space_count == 2 {
                let add = ar.skill_cooldown(id, 15000, None);
                stm(ar, id).space_next_charge = now + add;
            }
            stm(ar, id).space_count -= 1;
            let my_camp = ar.a(id).camp;
            let targets: Vec<u32> = ar
                .ids()
                .into_iter()
                .filter(|&tid| {
                    ar.a(tid).alive()
                        && ar.a(tid).camp != my_camp
                        && !ar.is_untargetable(tid)
                        && dist(start, ar.a(tid).position_at(now)) <= 600.0
                })
                .collect();
            let mut explosions: Vec<(u32, P, usize)> = Vec::new();
            for &tid in &targets {
                if let Some(mark) = st(ar, id).marks.get(&tid).cloned() {
                    if Self::mark_valid(ar, id, tid, &mark, now, false) {
                        explosions.push((tid, ar.a(tid).position_at(now), mark.stacks));
                        packets.extend(Self::consume(ar, id, tid, now));
                    }
                }
            }
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 343301, start, start, id, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            let (ident, pkt) = ar.add_object(id, 343303, start);
            packets.push(pkt);
            ar.q(id, now + 300, Kind::ObjectExpire(ident));
            for &tid in &targets {
                let (dp, _) = ar.damage(
                    id,
                    power * dl("2.37"),
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        lifesteal: dl(".5"),
                        ..Default::default()
                    },
                );
                packets.extend(dp);
                for template in [343302, 343304, 343305] {
                    packets.extend(ar.b(id, template, now, Some(tid)));
                }
            }
            for (tid, center, stacks) in explosions {
                packets.extend(Self::explode(ar, id, tid, center, stacks, power, now));
            }
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
