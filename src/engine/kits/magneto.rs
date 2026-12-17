//! Port of `server/magneto_actions.py`.
//! kit: 10000097 Magneto

use super::super::arena::{Actor, Arena, Dmg, Kind, Shot};
use super::super::geometry::{dist, rect_contact, P};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec, School};
use super::super::protocol::{props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 372100), (1, 372201), (2, 372301), (10, 372401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Default)]
struct Cast {
    pos: P,
    power: Dec,
    generation: u32,
    hits: HashSet<(u32, u32)>,
    targets: Vec<(u32, u32)>,
    lifted: HashSet<(u32, u32)>,
}

#[derive(Default)]
struct State {
    ready: Option<u64>,
    casts: HashMap<u64, Cast>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

fn finished(ar: &Arena) -> bool {
    ar.pk.as_ref().map_or(false, |p| p.finished)
}

pub struct Magneto;

impl Magneto {
    fn do_interrupt(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).ready.is_none() {
            return vec![];
        }
        stm(ar, id).ready = None;
        let mut p = vec![Packet::new(1583, W::default().u32(id).u32(372401).done())];
        p.extend(ar.sync_speed(id, now));
        p
    }

    fn skill_hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, now: i64, generation: u32, school: School) -> Packets {
        let (mut packets, hit) = ar.damage(id, raw, now, Dmg { target: Some(target), school, source_generation: Some(generation), ..Default::default() });
        if finished(ar) {
            return packets;
        }
        if hit && ar.a(id).alive() && ar.a(id).generation == generation {
            packets.extend(ar.b(id, 372102, now, None));
            packets.extend(ar.b(id, 372103, now, None));
        }
        packets
    }

    fn area_targets(ar: &Arena, id: u32, pos: P, radius: f64, now: i64) -> Vec<u32> {
        let water = ar.water_rects(now);
        ar.enemies(id, true)
            .into_iter()
            .filter(|a| {
                let p = ar.a(*a).position_at(now);
                dist(pos, p) <= radius && rect_contact(pos, p, water.iter(), 0.0).is_none()
            })
            .collect()
    }

    fn object(ar: &mut Arena, id: u32, template: u32, pos: P, now: i64, duration: i64) -> Packets {
        let (ident, packet) = ar.add_object(id, template, pos);
        ar.q(id, now + duration, Kind::ObjectExpire(ident));
        vec![packet]
    }

    fn cast_of<'a>(ar: &'a Arena, id: u32, data: &Value) -> Option<&'a Cast> {
        st(ar, id).casts.get(&data["cast"].as_u64().unwrap_or(0))
    }
}

impl Kit for Magneto {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn name(&self) -> &'static str {
        "MagnetoActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_basic_range(&self, _ar: &Arena, _id: u32, _now: i64) -> Option<f64> {
        Some(480.0)
    }

    fn bot_desired_range(&self, _ar: &Arena, _id: u32, _now: i64) -> Option<f64> {
        Some(400.0)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let mut b = props(slot_id(slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).ready = None;
        ar.b(id, 372101, now, None)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() { Some(0) } else { None }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        Magneto::do_interrupt(ar, id, now)
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 10, now) { Magneto::do_interrupt(ar, id, now) } else { vec![] }
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        let key = data["cast"].as_u64().unwrap_or(0);
        match kind {
            "magneto_visual_remove" => ar.remove_object(data["ident"].as_u64().unwrap_or(0) as u32, true),
            "magneto_e_lift" => {
                let Some(pos) = Magneto::cast_of(ar, id, data).map(|c| c.pos) else { return vec![] };
                let targets = Magneto::area_targets(ar, id, pos, 108.0, now);
                let keys: Vec<(u32, u32)> = targets.iter().map(|t| (*t, ar.a(*t).generation)).collect();
                {
                    let c = stm(ar, id).casts.get_mut(&key).unwrap();
                    c.targets = keys;
                    c.lifted = HashSet::new();
                }
                let mut packets = Vec::new();
                for t in targets {
                    packets.extend(ar.b(id, 372202, now, Some(t)));
                    if finished(ar) {
                        return packets;
                    }
                    if ar.has_buff(t, 372202, now) {
                        let g = ar.a(t).generation;
                        stm(ar, id).casts.get_mut(&key).unwrap().lifted.insert((t, g));
                        packets.extend(ar.buff(id, 372204, now, Some(t), Some(1500), None, false));
                    }
                }
                ar.qc(id, now + 1500, "magneto_e_land", data.clone());
                packets
            }
            "magneto_e_land" => {
                let Some(c) = Magneto::cast_of(ar, id, data) else { return vec![] };
                let (targets, lifted_set, power, generation) = (c.targets.clone(), c.lifted.clone(), c.power, c.generation);
                let lifted: Vec<u32> = targets.iter().filter(|(i, g)| ar.has(*i) && ar.a(*i).alive() && ar.a(*i).generation == *g).map(|(i, _)| *i).collect();
                let direct: HashSet<(u32, u32)> = lifted.iter().map(|a| (*a, ar.a(*a).generation)).collect();
                let mut victims: indexmap::IndexMap<u32, ()> = lifted.iter().map(|a| (*a, ())).collect();
                let mut packets = Vec::new();
                for &t in &lifted {
                    if !lifted_set.contains(&(t, ar.a(t).generation)) {
                        continue;
                    }
                    let pos = ar.a(t).position_at(now);
                    packets.extend(ar.b(id, 372206, now, Some(t)));
                    packets.extend(Magneto::object(ar, id, 372209, pos, now, 400));
                    for o in Magneto::area_targets(ar, id, pos, 108.0, now) {
                        if !ar.a(o).info.npc() {
                            victims.insert(o, ());
                        }
                    }
                }
                for t in victims.keys().copied().collect::<Vec<_>>() {
                    packets.extend(Magneto::skill_hit(ar, id, t, power * dl("1.9"), now, generation, School::Energy));
                    if finished(ar) {
                        return packets;
                    }
                    if !direct.contains(&(t, ar.a(t).generation)) {
                        packets.extend(ar.b(id, 372207, now, Some(t)));
                    }
                }
                packets
            }
            "magneto_r_ready" => {
                if st(ar, id).ready != Some(key) {
                    return vec![];
                }
                if !ar.a(id).alive() || ar.skill_sealed(id, 10, now) {
                    return Magneto::do_interrupt(ar, id, now);
                }
                stm(ar, id).ready = None;
                let pos = st(ar, id).casts[&key].pos;
                let mut packets = ar.sync_speed(id, now);
                let me = ar.a(id).position_at(now);
                packets.push(Scene { skills: vec![ar.skill_ev(id, 372401, me, pos, 0, 0)], ..Default::default() }.packet());
                let (visual, packet) = ar.add_object(id, 372403, pos);
                packets.push(packet);
                ar.qc(id, now + 100, "magneto_visual_remove", json!({"ident": visual}));
                for (template, delay) in [(372401u32, 700i64), (372402, 1300)] {
                    packets.extend(Magneto::object(ar, id, template, pos, now, delay));
                    ar.qc(id, now + delay, "magneto_r_hit", json!({"cast": key, "template": template}));
                }
                packets
            }
            "magneto_r_hit" => {
                let Some(c) = Magneto::cast_of(ar, id, data) else { return vec![] };
                let (pos, power, generation) = (c.pos, c.power, c.generation);
                let template = data["template"].as_u64().unwrap_or(0);
                let mut packets = Vec::new();
                for t in Magneto::area_targets(ar, id, pos, 144.0, now) {
                    let k = (t, ar.a(t).generation);
                    let f = if template == 372401 { dl("1.24") } else { dl("1.83") };
                    packets.extend(Magneto::skill_hit(ar, id, t, power * f, now, generation, School::Energy));
                    if finished(ar) {
                        return packets;
                    }
                    if template == 372401 {
                        stm(ar, id).casts.get_mut(&key).unwrap().hits.insert(k);
                    } else if st(ar, id).casts[&key].hits.contains(&k) {
                        let raw = ar.a(t).max_hp * dl(".1");
                        packets.extend(Magneto::skill_hit(ar, id, t, raw, now, generation, School::True));
                        if finished(ar) {
                            return packets;
                        }
                    }
                }
                packets
            }
            "magneto_storm" => {
                let Some(c) = Magneto::cast_of(ar, id, data) else { return vec![] };
                let (power, generation) = (c.power, c.generation);
                if !ar.a(id).alive() || ar.a(id).generation != generation {
                    return vec![];
                }
                let tick = data["tick"].as_i64().unwrap_or(1);
                let camp = ar.a(id).camp;
                let targets: Vec<u32> = ar
                    .actors
                    .values()
                    .filter(|a| a.alive() && a.camp != camp && !a.info.npc() && !ar.in_stasis(a.id) && (!a.info.flag("untargetable") || ar.buff_types(a.id, now).contains(&26)))
                    .map(|a| a.id)
                    .collect();
                let me = ar.a(id).position_at(now);
                let close: Vec<u32> = targets.iter().copied().filter(|t| dist(me, ar.a(*t).position_at(now)) <= 360.0).collect();
                let enhanced = if close.is_empty() { None } else { Some(ar.rng.choice(&close)) };
                let mut packets = Vec::new();
                for t in targets {
                    let e = Some(t) == enhanced;
                    packets.extend(Magneto::skill_hit(ar, id, t, power * if e { dl("1.5") } else { dl(".25") }, now, generation, School::Energy));
                    if finished(ar) {
                        return packets;
                    }
                    let base = if e { 372316 } else { 372306 };
                    packets.extend(ar.b(id, base + (tick - 1).rem_euclid(3), now, Some(t)));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if finished(ar) {
            return vec![];
        }
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if matches!(slot, 0 | 1 | 10) && (!ar.geometry.inside(dest) || (slot == 0 && start == dest)) {
            return vec![];
        }
        if (slot == 1 || slot == 10) && dist(start, dest) > 600.0 {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let cd = if slot == 0 {
            ar.fire_interval(id, now)
        } else {
            ar.skill_cooldown(id, match slot { 1 => 8000, 2 => 30000, _ => 6000 }, Some(slot))
        };
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 0 {
            packets.extend(ar.shoot(id, 372100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() }));
            return packets;
        }
        let gen = ar.a(id).generation;
        let key = {
            let s = stm(ar, id);
            s.serial += 1;
            s.casts.insert(s.serial, Cast { pos: dest, power, generation: gen, ..Default::default() });
            s.serial
        };
        if slot == 10 {
            let (start, pre) = prepare_displacement(ar, id, now, false, false);
            packets.extend(pre);
            {
                let a = ar.am(id);
                a.position = start;
                a.motion = None;
            }
            stm(ar, id).ready = Some(key);
            ar.qc(id, now + 300, "magneto_r_ready", json!({"cast": key}));
            packets.push(Scene { skills: vec![ar.skill_ev(id, 372401, start, dest, 0, 1)], ..Default::default() }.packet());
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        packets.push(Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 0)], ..Default::default() }.packet());
        if slot == 1 {
            packets.extend(Magneto::object(ar, id, 372201, dest, now, 700));
            ar.qc(id, now + 700, "magneto_e_lift", json!({"cast": key}));
        } else {
            packets.extend(ar.b(id, 372301, now, None));
            packets.extend(ar.b(id, 372302, now, None));
            for tick in 1..9 {
                ar.qc(id, now + 750 * tick, "magneto_storm", json!({"cast": key, "tick": tick}));
            }
        }
        packets
    }
}
