//! Port of `server/mermaid_actions.py`.
//! kit: 10000065 Mermaid

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, ds, Dec, School};
use super::super::protocol::{blown, expired, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 340100), (1, 340201), (2, 340301), (10, 340401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    ready: Option<Ready>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Mermaid;

impl Mermaid {
    fn enemies(ar: &Arena, id: u32, center: P, radius: f64, now: i64) -> Vec<u32> {
        let camp = ar.a(id).camp;
        ar.actors
            .values()
            .filter(|a| a.alive() && a.camp != camp && ar.is_area_targetable(a.id) && dist(center, a.position_at(now)) <= radius)
            .map(|a| a.id)
            .collect()
    }

    fn hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, now: i64) -> Packets {
        let marked = ar.has_buff(target, 340103, now) && ar.a(target).buff_sources.get(&340103) == Some(&id);
        let (mut packets, lost) = ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, ..Default::default() });
        if !lost {
            return packets;
        }
        if marked && ar.a(target).alive() {
            let raw = ar.a(target).max_hp * dl(".1");
            packets.extend(ar.damage(id, raw, now, Dmg { target: Some(target), school: School::True, ..Default::default() }).0);
        }
        for b in [340102, 340103, 340104] {
            packets.extend(ar.b(id, b, now, Some(target)));
        }
        packets
    }

    fn burst(&self, ar: &mut Arena, id: u32, f: &Flight, center: P, now: i64) -> Packets {
        let targets = Self::enemies(ar, id, center, 120.0, now);
        let mut packets = Vec::new();
        for &t in &targets {
            packets.extend(Self::hit(ar, id, t, f.raw, now));
        }
        if !targets.is_empty() && ar.a(id).alive() && f.source_generation == ar.a(id).generation {
            let c = ar.a(id).cooldowns.get(&10).copied().unwrap_or(0);
            ar.am(id).cooldowns.insert(10, now.max(c - 3000));
            packets.extend(ar.add_shield(id, 340403, f.power * dl("1.5"), now, None, None));
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn interrupt_now(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(340301).done()));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}

impl Kit for Mermaid {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn name(&self) -> &'static str {
        "MermaidActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(2), start, r.dest, 0, 1)], ..Default::default() }.packet()]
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
        ar.b(id, 340101, now, None)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() { Some(0) } else { None }
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 2, now) { self.interrupt_now(ar, id, now) } else { vec![] }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        self.interrupt_now(ar, id, now)
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 340100 {
            return None;
        }
        let (previous, begin, finish) = (f.previous, f.begin, f.finish);
        let span = (finish - begin) as f64;
        let start = point_at(f.start, f.end, (previous - begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - begin) as f64 / span).min(1.0));
        let wave = f.template == 340301;
        let camp = ar.a(id).camp;
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for t in ar.ids() {
            let ta = ar.a(t);
            if !ta.alive() || ta.camp == camp || ar.is_untargetable(t) || f.hits.contains(&(t, ta.generation)) {
                continue;
            }
            if let Some(hit) = ar.actor_contact(start, end, t, previous, now, if wave { 156.0 } else { 84.0 }) {
                contacts.push((hit, t));
            }
        }
        contacts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut packets = Vec::new();
        for (hit, t) in contacts {
            if ar.projectile_blocked(id, t, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            if !wave {
                let c = point_at(start, end, hit);
                let center = (pyround(c.0) as f64, pyround(c.1) as f64);
                let mut p = self.burst(ar, id, &f, center, now);
                p.push(blown(f.id));
                return Some(p);
            }
            let g = ar.a(t).generation;
            f.hits.insert((t, g));
            packets.extend(Self::hit(ar, id, t, f.raw, now));
            packets.extend(ar.b(id, 340302, now, Some(t)));
        }
        if now >= finish {
            if !wave {
                let e = f.end;
                packets.extend(self.burst(ar, id, &f, e, now));
            }
            packets.push(if wave { expired(f.id) } else { blown(f.id) });
            return Some(packets);
        }
        f.previous = now;
        ar.q(id, (now + 20).min(finish), Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "mermaid_geyser" => {
                let pos = (data["pos"][0].as_f64().unwrap_or(0.0), data["pos"][1].as_f64().unwrap_or(0.0));
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let mut packets = ar.remove_object(data["object"].as_u64().unwrap_or(0) as u32, false);
                let (ident, p) = ar.add_object(id, 340202, pos);
                packets.push(p);
                packets.extend(ar.remove_object(ident, true));
                for t in Self::enemies(ar, id, pos, 120.0, now) {
                    packets.extend(Self::hit(ar, id, t, power * dl("2.16"), now));
                    packets.extend(ar.b(id, 340212, now, Some(t)));
                }
                packets
            }
            "mermaid_wave" => {
                let ok = st(ar, id).ready.as_ref().map(|r| r.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() || st(ar, id).ready.as_ref().unwrap().generation != ar.a(id).generation {
                    return vec![];
                }
                if ar.skill_sealed(id, 2, now) {
                    return self.interrupt_now(ar, id, now);
                }
                let r = stm(ar, id).ready.take().unwrap();
                let mut packets = ar.sync_speed(id, now);
                let start = ar.a(id).position_at(now);
                packets.extend(ar.shoot(id, 340301, start, r.dest, now, r.power * dl("4.44"), Shot { school: School::Energy, power: Some(r.power), through_walls: true, ..Default::default() }));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
            || !ar.geometry.inside(dest)
            || start == dest
        {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 25000,
            _ => 6000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets;
        if slot == 0 || slot == 10 {
            let raw = power * if slot != 0 { dl("2.05") } else { Dec::ONE };
            packets = ar.shoot(id, slot_id(slot) as i64, start, dest, now, raw, Shot { school: School::Energy, basic: slot == 0, power: Some(power), through_walls: slot == 10, ..Default::default() });
        } else if slot == 1 {
            let mut dest = dest;
            if dist(start, dest) > 600.0 {
                let p = point_at(start, dest, 600.0 / dist(start, dest));
                dest = (pyround(p.0) as f64, pyround(p.1) as f64);
            }
            let (ident, packet) = ar.add_object(id, 340201, dest);
            ar.qc(id, now + 800, "mermaid_geyser", json!({"pos": [dest.0, dest.1], "power": power.to_string(), "object": ident}));
            packets = vec![packet, Scene { skills: vec![ar.skill_ev(id, 340201, start, dest, 0, 0)], ..Default::default() }.packet()];
        } else {
            let gen = ar.a(id).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(Ready { serial: s.serial, dest, power, generation: gen });
                s.serial
            };
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            {
                let a = ar.am(id);
                a.position = if !stopped.is_empty() { body } else { start };
                a.motion = None;
            }
            ar.qc(id, now + 500, "mermaid_wave", json!({"cast": serial}));
            packets = vec![Scene { skills: vec![ar.skill_ev(id, 340301, start, dest, 0, 1)], ..Default::default() }.packet()];
            packets.extend(ar.sync_speed(id, now));
            packets.extend(stopped);
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
