//! Port of `server/kaneki_actions.py`.
//! kit: 10000076 Kaneki

use super::super::arena::{Actor, Arena, Dmg, Ev, Flight, Kind, Shot};
use super::super::geometry::P;
use super::super::melee::{in_cone, piercing_step};
use super::super::num::{dl, quantize, Dec};
use super::super::protocol::{expired, props, Packet, Packets, Scene};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 350100), (1, 350201), (2, 350301), (10, 350401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct State {
    r_count: i64,
    r_next_charge: i64,
    passive_ready_at: i64,
    hit_caps: HashMap<(u32, u64), Dec>,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Kaneki;

impl Kaneki {
    fn proc_(ar: &mut Arena, id: u32, now: i64, generation: u32) -> Packets {
        if !ar.a(id).alive() || generation != ar.a(id).generation || now < st(ar, id).passive_ready_at {
            return vec![];
        }
        stm(ar, id).passive_ready_at = now + 100;
        let mut p = ar.b(id, 350111, now, None);
        p.extend(ar.b(id, 350112, now, None));
        p
    }

    fn e_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let current = ar.a(id).alive() && ar.a(id).generation == f.source_generation;
        let raw = f.power * dl("1.47") + (ar.a(id).max_hp - ar.a(id).hp) * dl(".1");
        let (mut packets, lost) = ar.damage(id, raw, now, Dmg::to(target));
        if lost {
            packets.extend(Self::proc_(ar, id, now, f.source_generation));
        }
        if current {
            let heal = ar.a(id).max_hp * dl(".1");
            packets.extend(ar.restore_hp(id, heal, now));
            let cd = ar.skill_cooldown(id, 1500, Some(1));
            ar.am(id).cooldowns.insert(1, now + cd);
            packets.push(Kaneki.cooldown(ar, id, 1, false));
        }
        packets.extend(ar.b(id, 350215, now, Some(target)));
        packets
    }
}

impl Kit for Kaneki {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn name(&self) -> &'static str {
        "KanekiActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { r_count: 2, r_next_charge: 0, passive_ready_at: 0, hit_caps: HashMap::new() })
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(slot_id(slot), slot, if slot == 10 { s.r_count as i8 } else { -1 }, end, if slot == 10 { s.r_next_charge.max(0) as u64 } else { 0 });
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            let mut b = body;
            b.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, b)
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.hit_caps.clear();
        s.passive_ready_at = 0;
        ar.b(id, 350101, now, None)
    }

    fn limit_hit(&self, ar: &mut Arena, id: u32, key: (u32, u64), amount: Dec, now: i64) -> Dec {
        if !ar.has_buff(id, 350302, now) {
            return amount;
        }
        let cap = quantize(ar.a(id).max_hp * dl(".05"));
        let s = stm(ar, id);
        let remaining = *s.hit_caps.get(&key).unwrap_or(&cap);
        let allowed = amount.min(remaining);
        s.hit_caps.insert(key, remaining - allowed);
        allowed
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        while st(ar, id).r_next_charge != 0 && st(ar, id).r_next_charge <= now {
            let add = ar.skill_cooldown(id, 10000, None);
            let s = stm(ar, id);
            s.r_count = (s.r_count + 1).min(2);
            s.r_next_charge = if s.r_count < 2 { s.r_next_charge + add } else { 0 };
            packets.push(self.cooldown(ar, id, 10, false));
        }
        let live: HashSet<Option<(u32, u64)>> = ar
            .pending
            .iter()
            .filter_map(|e| match &e.ev {
                Ev::Actor(_, Kind::Flight(f)) => Some(f.context_key()),
                _ => None,
            })
            .collect();
        stm(ar, id).hit_caps.retain(|k, _| live.contains(&Some(*k)));
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        if f.template != 350211 {
            return None;
        }
        if !ar.a(id).alive() || ar.a(id).generation != f.source_generation {
            return Some(vec![expired(f.id)]);
        }
        Some(piercing_step(ar, id, f, now, &Kaneki::e_hit, false, 36.0))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind != "kaneki_regen" {
            return vec![];
        }
        if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) || data["version"].as_i64() != ar.a(id).buff_versions.get(&350301).copied() {
            return vec![];
        }
        let heal = (ar.a(id).max_hp - ar.a(id).hp) * dl(".05");
        let packets = ar.restore_hp(id, heal, now);
        let index = data["index"].as_i64().unwrap_or(0);
        if index < 10 {
            ar.qc(id, now + 500, "kaneki_regen", json!({"generation": data["generation"], "version": data["version"], "index": index + 1}));
        }
        packets
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || !ar.a(id).alive() || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if (slot != 2 && ar.blocked(id, "attack", now)) || (slot == 10 && st(ar, id).r_count == 0) {
            return vec![];
        }
        if matches!(slot, 0 | 1 | 10) && start == dest {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 20000,
            _ => 5000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut p = ar.shoot(id, 350100, start, dest, now, power, Shot::physical_basic());
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 0)], ..Default::default() }.packet()];
        if slot == 1 || slot == 10 {
            let hp = ar.a(id).hp;
            let cost = hp.min(Dec::ONE.max(hp * if slot == 1 { dl(".85") } else { dl(".8") }));
            packets.extend(ar.commit_hp(id, cost, now, false));
        }
        if slot == 1 {
            packets.extend(ar.shoot(id, 350211, start, dest, now, Dec::ZERO, Shot { through_walls: true, power: Some(power), ..Default::default() }));
        } else if slot == 10 {
            stm(ar, id).r_count -= 1;
            if st(ar, id).r_next_charge == 0 {
                let c = ar.skill_cooldown(id, 10000, None);
                stm(ar, id).r_next_charge = now + c;
            }
            let raw = power * dl("1.64") + (ar.a(id).max_hp - ar.a(id).hp) * dl(".1");
            let gen = ar.a(id).generation;
            for t in ar.enemies(id, true) {
                if !in_cone(ar.a(t).position_at(now), start, dest, 408.0, 60.0) {
                    continue;
                }
                let (hit, lost) = ar.damage(id, raw, now, Dmg::to(t));
                packets.extend(hit);
                if lost {
                    packets.extend(Self::proc_(ar, id, now, gen));
                }
                let heal = ar.a(id).max_hp * dl(".1");
                packets.extend(ar.restore_hp(id, heal, now));
                packets.extend(ar.b(id, 350405, now, Some(t)));
            }
        } else {
            stm(ar, id).hit_caps.clear();
            for t in [350301, 350302, 350303] {
                packets.extend(ar.b(id, t, now, None));
            }
            let gen = ar.a(id).generation;
            let version = ar.a(id).buff_versions.get(&350301).copied();
            ar.qc(id, now + 500, "kaneki_regen", json!({"generation": gen, "version": version, "index": 1}));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
