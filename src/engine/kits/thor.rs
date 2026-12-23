//! Port of `server/thor_actions.py` (chain lightning, hammer field and lightning strike).
//! kit: 10000039 Thor

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, rp, P, TANK_CONTACT_RADIUS};
use super::super::num::{dl, ds, Dec, School};
use super::super::protocol::{blown, expired, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 313100), (1, 313201), (2, 313301), (10, 313401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    dest: P,
    power: Dec,
    generation: u32,
}

struct Field {
    id: u32,
    pos: P,
    power: Dec,
}

struct State {
    e_count: i64,
    e_next_charge: i64,
    ready: Option<Ready>,
    fields: HashMap<u32, Field>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Thor;

impl Thor {
    fn hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, now: i64, periodic: bool) -> Packets {
        let generation = ar.a(target).generation;
        let (mut packets, lost) = ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, periodic, ..Default::default() });
        if !lost || !ar.a(target).alive() || ar.a(target).generation != generation {
            return packets;
        }
        let true_raw = ar.a(target).max_hp * dl(".03");
        packets.extend(ar.damage(id, true_raw, now, Dmg { target: Some(target), school: School::True, periodic, ..Default::default() }).0);
        if !ar.a(target).alive() || ar.has_buff(target, 313121, now) {
            return packets;
        }
        let stage = if ar.has_buff(target, 313132, now) {
            2
        } else if ar.has_buff(target, 313131, now) {
            1
        } else {
            0
        };
        for t in [313131, 313132] {
            if ar.has_buff(target, t, now) {
                packets.extend(ar.remove_buff(target, t, now, false));
            }
        }
        if stage == 2 {
            packets.extend(ar.b(id, 313121, now, Some(target)));
            packets.extend(ar.b(id, 313133, now, Some(target)));
        } else {
            packets.extend(ar.b(id, 313131 + stage, now, Some(target)));
        }
        packets
    }

    fn field(ar: &mut Arena, id: u32, pos: P, power: Dec, now: i64) -> Packets {
        let (ident, packet) = ar.add_object(id, 313302, pos);
        stm(ar, id).fields.insert(ident, Field { id: ident, pos, power });
        for offset in [900, 1800, 2700, 3600] {
            ar.qc(id, now + offset, "thunder_field", json!([ident]));
        }
        ar.qc(id, now + 4000, "thunder_end", json!([ident]));
        vec![packet]
    }
}

impl Kit for Thor {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn bot_has_active_field(&self, ar: &Arena, id: u32) -> bool {
        !st(ar, id).fields.is_empty()
    }
    fn name(&self) -> &'static str {
        "ThorActions"
    }
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn bot_e_next_charge(&self, ar: &Arena, id: u32) -> Option<i64> {
        Some(st(ar, id).e_next_charge)
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(2), start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { e_count: 2, e_next_charge: 0, ready: None, fields: HashMap::new(), serial: 0 })
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let (count, next) = if slot == 1 { (s.e_count as i8, s.e_next_charge.max(0) as u64) } else { (-1, 0) };
        let mut b = props(slot_id(slot), slot, count, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, next);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.b(id, 313101, now, None)
    }

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let next = st(ar, id).e_next_charge;
        if next != 0 && now >= next {
            while st(ar, id).e_count < 2 && now >= st(ar, id).e_next_charge {
                let cd = ar.skill_cooldown(id, 6000, None);
                let s = stm(ar, id);
                s.e_count += 1;
                s.e_next_charge += cd;
            }
            if st(ar, id).e_count == 2 {
                stm(ar, id).e_next_charge = 0;
            }
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if stm(ar, id).ready.take().is_none() {
            return vec![];
        }
        let cd = ar.skill_cooldown(id, 10000, Some(2));
        ar.am(id).cooldowns.insert(2, now + cd);
        vec![Packet::new(1583, W::default().u32(id).u32(313301).done()), self.cooldown(ar, id, 2, false)]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "thor_visual_remove" => ar.remove_object(data[0].as_u64().unwrap_or(0) as u32, true),
            "hammer_cast" => {
                let ok = st(ar, id).ready.as_ref().map(|r| r.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() || st(ar, id).ready.as_ref().unwrap().generation != ar.a(id).generation {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let pos = ar.a(id).position_at(now);
                ar.shoot(id, 313301, pos, cast.dest, now, cast.power * dl("1.7"), Shot { school: School::Energy, power: Some(cast.power), ..Default::default() })
            }
            "thunder_strike" => {
                let ident = data["id"].as_u64().unwrap_or(0) as u32;
                let mut packets = ar.remove_object(ident, true);
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) {
                    return packets;
                }
                let pos = (data["pos"][0].as_f64().unwrap_or(0.0), data["pos"][1].as_f64().unwrap_or(0.0));
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let camp = ar.a(id).camp;
                for t in ar.ids() {
                    if !ar.has(t) {
                        continue;
                    }
                    if ar.a(t).alive() && ar.a(t).camp != camp && dist(pos, ar.a(t).position_at(now)) <= 120.0 {
                        packets.extend(Self::hit(ar, id, t, power * dl("2.29"), now, false));
                        packets.extend(ar.b(id, 313412, now, Some(t)));
                    }
                }
                packets
            }
            "thunder_field" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let Some((pos, power)) = st(ar, id).fields.get(&ident).map(|f| (f.pos, f.power)) else { return vec![] };
                let camp = ar.a(id).camp;
                let mut packets = Vec::new();
                for t in ar.ids() {
                    if !ar.has(t) {
                        continue;
                    }
                    if ar.a(t).alive() && ar.a(t).camp != camp && dist(pos, ar.a(t).position_at(now)) <= 192.0 {
                        packets.extend(Self::hit(ar, id, t, power * dl(".85"), now, true));
                        packets.extend(ar.b(id, 313312, now, Some(t)));
                    }
                }
                packets
            }
            "thunder_end" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                match stm(ar, id).fields.remove(&ident) {
                    Some(f) => ar.remove_object(f.id, true),
                    None => vec![],
                }
            }
            _ => vec![],
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if !matches!(f.template, 313201 | 313211 | 313301) {
            return None;
        }
        let previous = f.previous;
        let chain = f.template != 313301;
        let mut packets = Vec::new();
        let (start, end, candidates);
        if chain {
            let tid = f.target.unwrap_or(0);
            if !ar.has(tid) || !ar.a(tid).alive() || Some(ar.a(tid).generation) != f.target_generation {
                return Some(vec![expired(f.id)]);
            }
            start = f.pos;
            let dest = ar.a(tid).position_at(now);
            end = point_at(start, dest, (f.speed as f64 * (now - previous) as f64 / 1000.0 / dist(start, dest).max(1.0)).min(1.0));
            if dest != f.end {
                packets.push(Packet::new(
                    1562,
                    W::default().u32(f.id).i16(pyround(start.0) as i16).i16(pyround(start.1) as i16).i16(pyround(dest.0) as i16).i16(pyround(dest.1) as i16).done(),
                ));
                f.end = dest;
            }
            candidates = vec![tid];
        } else {
            let span = (f.finish - f.begin) as f64;
            start = point_at(f.start, f.end, (previous - f.begin) as f64 / span);
            end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
            let camp = ar.a(id).camp;
            candidates = ar.actors.values().filter(|a| a.alive() && a.camp != camp).map(|a| a.id).collect();
        }
        let mut hits: Vec<(f64, u32)> = Vec::new();
        for a in candidates {
            if let Some(c) = ar.actor_contact(start, end, a, previous, now, TANK_CONTACT_RADIUS) {
                hits.push((c, a));
            }
        }
        let contact = hits.into_iter().min_by(|a, b| a.partial_cmp(b).unwrap());
        if let Some((_, tid)) = contact {
            if ar.projectile_blocked(id, tid, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
        }
        if contact.is_some() || now >= f.finish {
            let pos = rp(point_at(start, end, contact.map_or(1.0, |c| c.0)));
            packets.push(blown(f.id));
            if !chain {
                let camp = ar.a(id).camp;
                for a in ar.ids() {
                    if !ar.has(a) {
                        continue;
                    }
                    if ar.a(a).alive() && ar.a(a).camp != camp && dist(pos, ar.a(a).position_at(now)) <= 192.0 {
                        packets.extend(Self::hit(ar, id, a, f.raw, now, false));
                    }
                }
                if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                    packets.extend(Self::field(ar, id, pos, f.power, now));
                }
            } else if let Some((_, tid)) = contact {
                packets.extend(Self::hit(ar, id, tid, f.raw, now, false));
                f.hits.insert((tid, 0));
                let camp = ar.a(id).camp;
                let mut next_targets: Vec<(f64, u32)> = ar
                    .actors
                    .values()
                    .filter(|a| a.alive() && a.camp != camp && !f.hits.contains(&(a.id, 0)) && !ar.is_untargetable(a.id) && dist(pos, a.position_at(now)) <= 336.0)
                    .map(|a| (dist(pos, a.position_at(now)), a.id))
                    .collect();
                next_targets.sort_by(|a, b| a.partial_cmp(b).unwrap());
                if f.hits.len() < 5 && !next_targets.is_empty() && ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                    let nxt = next_targets[0].1;
                    let np = ar.a(nxt).position_at(now);
                    let hit_ids: Vec<(u32, u32)> = f.hits.iter().copied().collect();
                    packets.extend(ar.shoot(
                        id,
                        313211,
                        pos,
                        np,
                        now,
                        f.raw * dl(".75"),
                        Shot { school: School::Energy, target: Some(nxt), power: Some(f.power), hit_ids, ..Default::default() },
                    ));
                }
            }
            return Some(packets);
        }
        f.pos = end;
        f.previous = now;
        let due = (now + 20).min(f.finish);
        ar.q(id, due, Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target_id: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if !ar.geometry.inside(dest) || ((slot == 0 || slot == 2) && start == dest) {
            return vec![];
        }
        if slot == 1 {
            let camp = ar.a(id).camp;
            if st(ar, id).e_count == 0
                || !ar.has(target_id)
                || !ar.a(target_id).alive()
                || ar.a(target_id).camp == camp
                || ar.is_untargetable(target_id)
                || dist(start, ar.a(target_id).position_at(now)) > 600.0
            {
                return vec![];
            }
        }
        if slot == 10 && dist(start, dest) > 600.0 {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 3000,
            2 => 25000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets;
        if slot == 0 {
            packets = ar.shoot(id, 313100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() });
        } else if slot == 1 {
            stm(ar, id).e_count -= 1;
            if st(ar, id).e_next_charge == 0 {
                let c = ar.skill_cooldown(id, 6000, None);
                stm(ar, id).e_next_charge = now + c;
            }
            let tp = ar.a(target_id).position_at(now);
            packets = ar.shoot(id, 313201, start, tp, now, power * dl("1.93"), Shot { school: School::Energy, target: Some(target_id), power: Some(power), ..Default::default() });
        } else if slot == 2 {
            let gen = ar.a(id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(Ready { serial: s.serial, dest, power, generation: gen });
                s.serial
            };
            ar.qc(id, now + 150, "hammer_cast", json!({"cast": serial}));
            packets = vec![Scene { skills: vec![ar.skill_ev(id, 313301, start, dest, 0, 1)], ..Default::default() }.packet()];
        } else {
            let (ident, packet) = ar.add_object(id, 313401, dest);
            let (other, other_packet) = ar.add_object(id, 313402, dest);
            let gen = ar.a(id).generation;
            ar.qc(id, now + 500, "thor_visual_remove", json!([ident]));
            ar.qc(id, now + 600, "thunder_strike", json!({"id": other, "pos": [dest.0, dest.1], "power": power.to_string(), "generation": gen}));
            packets = vec![packet, other_packet];
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
