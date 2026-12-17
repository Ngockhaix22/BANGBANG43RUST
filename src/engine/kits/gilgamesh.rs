//! Port of `server/gilgamesh_actions.py`.
//! kit: 10000088 Gilgamesh

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, pyround, P};
use super::super::melee::piercing_step;
use super::super::num::{dl, ds, Dec, School};
use super::super::protocol::{props, Packet, Packets, Scene};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 362100), (1, 362201), (2, 362301), (10, 362401)];
const SPACE_BUFFS: [i64; 4] = [362302, 362303, 362304, 362305];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Mark {
    hits: Vec<i64>,
    target_generation: u32,
    version: Option<i64>,
}

#[derive(Clone)]
struct Sweep {
    serial: u64,
    begin: i64,
    generation: u32,
    direction: P,
}

#[derive(Default)]
struct State {
    fields: IndexMap<u32, u64>,
    marks: IndexMap<u32, Mark>,
    sweep: Option<Sweep>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Gilgamesh;

impl Gilgamesh {
    fn end_sweep(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).sweep = None;
        let mut packets = Vec::new();
        for t in SPACE_BUFFS {
            if ar.active_buffs.contains_key(&(id, t)) {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
        }
        packets
    }

    fn hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, generation: u32, now: i64, periodic: bool) -> Packets {
        let (mut packets, lost) = ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, periodic, ..Default::default() });
        if !lost || !ar.a(target).alive() || !ar.a(id).alive() || ar.a(id).generation != generation {
            return packets;
        }
        let tg = ar.a(target).generation;
        let has = ar.has_buff(target, 362103, now);
        let ver = ar.a(target).buff_versions.get(&362103).copied();
        let mut hits: Vec<i64> = match st(ar, id).marks.get(&target) {
            Some(m) if m.target_generation == tg && has && ver == m.version => m.hits.iter().copied().filter(|b| *b >= now - 2000).collect(),
            _ => vec![],
        };
        hits.push(now);
        if hits.len() >= 7 {
            stm(ar, id).marks.shift_remove(&target);
            packets.extend(ar.remove_buff(target, 362103, now, false));
            packets.extend(ar.buff(id, 362107, now, Some(target), Some(2000), None, false));
            let tp = ar.a(target).position_at(now);
            let (ident, packet) = ar.add_object(id, 362403, tp);
            ar.q(id, now + 500, Kind::ObjectExpire(ident));
            packets.push(packet);
            return packets;
        }
        packets.extend(ar.b(id, 362103, now, Some(target)));
        if ar.has_buff(target, 362103, now) {
            let version = ar.a(target).buff_versions.get(&362103).copied();
            stm(ar, id).marks.insert(target, Mark { hits, target_generation: tg, version });
        }
        packets
    }

    fn weapon_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        Self::hit(ar, id, target, f.raw, f.source_generation, now, false)
    }
}

impl Kit for Gilgamesh {
    fn bot_is_sweeping(&self, ar: &Arena, id: u32, now: i64) -> bool {
        st(ar, id).sweep.as_ref().map_or(false, |s| now < s.begin)
    }
    fn bot_sweep_direction(&self, ar: &Arena, id: u32) -> Option<P> {
        st(ar, id).sweep.as_ref().map(|s| s.direction)
    }
    fn name(&self) -> &'static str {
        "GilgameshActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let mut b = props(slot_id(slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).marks.clear();
        let mut p = ar.b(id, 362101, now, None);
        p.extend(ar.b(id, 362102, now, None));
        p
    }

    fn cc_immune(&self, ar: &Arena, id: u32, now: i64) -> bool {
        st(ar, id).sweep.as_ref().map_or(false, |s| now < s.begin)
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let swept = st(ar, id).sweep.as_ref().map_or(false, |s| now >= s.begin);
        if !ar.a(id).alive() || swept { Self::end_sweep(ar, id, now) } else { vec![] }
    }

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let swept = st(ar, id).sweep.as_ref().map_or(false, |s| now >= s.begin);
        if swept && ar.skill_sealed(id, 2, now) { Self::end_sweep(ar, id, now) } else { vec![] }
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, _now: i64) -> Packets {
        stm(ar, id).marks.shift_remove(&target);
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        if f.template != 362501 {
            return None;
        }
        Some(piercing_step(ar, id, f, now, &Gilgamesh::weapon_hit, false, 36.0))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "gil_field" => {
                let fid = data["id"].as_u64().unwrap_or(0) as u32;
                if st(ar, id).fields.get(&fid).copied() != data["serial"].as_u64() {
                    return vec![];
                }
                let pos = (data["pos"][0].as_f64().unwrap_or(0.0), data["pos"][1].as_f64().unwrap_or(0.0));
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let gen = data["generation"].as_u64().unwrap_or(0) as u32;
                let index = data["index"].as_i64().unwrap_or(1);
                let mut packets = Vec::new();
                for t in ar.enemies(id, true) {
                    if dist(pos, ar.a(t).position_at(now)) <= 144.0 {
                        packets.extend(Self::hit(ar, id, t, power * dl(".6"), gen, now, true));
                        packets.extend(ar.buff(id, 362203, now, Some(t), None, Some(1), false));
                    }
                }
                if index == 10 {
                    stm(ar, id).fields.shift_remove(&fid);
                    packets.extend(ar.remove_object(fid, false));
                } else {
                    let mut d = data.clone();
                    d["index"] = json!(index + 1);
                    ar.qc(id, now + 300, kind, d);
                }
                packets
            }
            "gil_weapon" => {
                let cast = match &st(ar, id).sweep {
                    Some(s) if Some(s.serial) == data["cast"].as_u64() => s.clone(),
                    _ => return vec![],
                };
                if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                if ar.skill_sealed(id, 2, now) {
                    return Self::end_sweep(ar, id, now);
                }
                let (x, y) = ar.a(id).position_at(now);
                let (dx, dy) = cast.direction;
                let offset = ar.rng.uniform(-48.0, 48.0);
                let start = (pyround(x - dy * offset) as f64, pyround(y + dx * offset) as f64);
                let dest = (pyround(start.0 + dx * 840.0) as f64, pyround(start.1 + dy * 840.0) as f64);
                let raw = ar.combat_stat(id, "iEgAtk", now) * dl(".72");
                let mut packets = ar.shoot(id, 362501, start, dest, now, raw, Shot { school: School::Energy, through_walls: true, ..Default::default() });
                let index = data["index"].as_i64().unwrap_or(0);
                if index < 39 {
                    ar.qc(id, now + 100, kind, json!({"cast": cast.serial, "index": index + 1}));
                } else {
                    packets.extend(Self::end_sweep(ar, id, now));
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
        if ((slot == 0 || slot == 2) && start == dest) || (slot == 1 && (!ar.geometry.inside(dest) || dist(start, dest) > 600.0)) {
            return vec![];
        }
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 25000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets;
        if slot == 0 {
            let p = ar.combat_stat(id, "iEgAtk", now);
            packets = ar.shoot(id, 362100, start, dest, now, p, Shot { school: School::Energy, basic: true, ..Default::default() });
        } else if slot == 1 {
            let (ident, packet) = ar.add_object(id, 362201, dest);
            let power = ar.combat_stat(id, "iEgAtk", now);
            let gen = ar.a(id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.fields.insert(ident, s.serial);
                s.serial
            };
            ar.qc(id, now + 300, "gil_field", json!({"id": ident, "serial": serial, "pos": [dest.0, dest.1], "power": power.to_string(), "generation": gen, "index": 1}));
            packets = vec![Scene { skills: vec![ar.skill_ev(id, 362201, start, dest, 0, 0)], ..Default::default() }.packet(), packet];
        } else if slot == 2 {
            let length = dist(start, dest);
            let gen = ar.a(id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.sweep = Some(Sweep { serial: s.serial, begin: now + 300, generation: gen, direction: ((dest.0 - start.0) / length, (dest.1 - start.1) / length) });
                s.serial
            };
            ar.qc(id, now + 400, "gil_weapon", json!({"cast": serial, "index": 0}));
            packets = vec![Scene { skills: vec![ar.skill_ev(id, 362301, start, dest, 0, 1)], ..Default::default() }.packet()];
            for t in SPACE_BUFFS {
                packets.extend(ar.b(id, t, now, None));
            }
        } else {
            packets = vec![Scene { skills: vec![ar.skill_ev(id, 362401, start, start, 0, 0)], ..Default::default() }.packet()];
            packets.extend(ar.b(id, 362401, now, None));
            packets.extend(ar.b(id, 362403, now, None));
            let amount = ar.a(id).max_hp * dl(".2");
            packets.extend(ar.add_shield(id, 362402, amount, now, None, None));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
