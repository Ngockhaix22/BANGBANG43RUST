//! Port of `server/lubu_actions.py` (per-cast shields, bounded E recast and one reward per basic volley).
//! kit: 10000075 LuBu

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::Row;
use super::super::geometry::{dist, point_at, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, in_cone, piercing_step, prepare_displacement};
use super::super::num::{d, dl, Dec};
use super::super::protocol::{blown, expired, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 349100), (1, 349201), (2, 349301), (10, 349401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    slot: u8,
    skill: u32,
    start: P,
    dest: P,
    power: Dec,
    object: Option<u32>,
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

pub struct LuBu;

impl LuBu {
    fn res(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.in_stasis(id) {
            return vec![];
        }
        let max_mp = ar.a(id).stat_i("iMp");
        let old = ar.a(id).mp;
        let new_mp = (old + delta).clamp(0, max_mp);
        ar.am(id).mp = new_mp;
        if old != new_mp {
            vec![Scene { mp: vec![W::default().u32(id).i32(new_mp as i32).done()], ..Default::default() }.packet()]
        } else {
            vec![]
        }
    }

    fn empower(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let amount = ar.a(id).max_hp * dl(".15");
        let mut packets = ar.add_shield(id, 349112, amount, now, None, None);
        for t in [349111, 349113, 349114] {
            packets.extend(ar.b(id, t, now, None));
        }
        packets.push(self.cooldown(ar, id, 0, true));
        packets
    }

    fn stop_packets(ar: &Arena, id: u32, packets: Packets, position: P) -> Packets {
        let stop = stop_move(ar.scene_id, id, position);
        let mut attrs = Vec::new();
        let mut rest = Vec::new();
        for p in packets {
            if p.mid == 1560 {
                attrs.push(p);
            } else if !(p.mid == stop.mid && p.body == stop.body) {
                rest.push(p);
            }
        }
        rest.push(stop);
        rest.extend(attrs);
        rest
    }

    fn r_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let mut packets = ar.damage(id, f.raw, now, Dmg::to(target)).0;
        packets.extend(ar.b(id, 349402, now, Some(target)));
        if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
            packets.extend(Self::res(ar, id, 20));
        }
        packets
    }
}

impl Kit for LuBu {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn name(&self) -> &'static str {
        "LuBuActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, r.skill, start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::res(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let now = ar.clock();
        let second = slot == 1 && ar.has_buff(id, 349204, now);
        let enhanced = slot == 0 && ar.has_buff(id, 349111, now);
        let skill = if second { 349211 } else if enhanced { 349121 } else { slot_id(slot) };
        let end = if second { 0 } else { ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64 };
        let body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            let mut b = body;
            b.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, b)
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let max_mp = ar.a(id).stat_i("iMp");
        ar.am(id).mp = max_mp;
        let gen = ar.a(id).generation;
        ar.qc(id, now + 5000, "lubu_regen", json!([gen]));
        let mut p = ar.b(id, 349101, now, None);
        p.push(self.cooldown(ar, id, 0, true));
        p.push(self.cooldown(ar, id, 1, true));
        p
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, now: i64, _expired: bool, _existed: bool) -> Packets {
        let mut packets = Vec::new();
        if template == 349111 {
            packets.extend(ar.remove_buff(id, 349113, now, false));
            packets.extend(ar.remove_buff(id, 349114, now, false));
            packets.push(self.cooldown(ar, id, 0, true));
        }
        if template == 349204 {
            packets.push(self.cooldown(ar, id, 1, true));
        }
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).ready.as_ref().map_or(false, |r| r.slot == 2)
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        st(ar, id).ready.as_ref().map_or(false, |r| r.slot == 2) && ar.a(source).camp != ar.a(id).camp
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let Some(cast) = stm(ar, id).ready.take() else { return vec![] };
        {
            let extra = &mut ar.am(id).info.extra;
            extra.remove("untargetable");
            extra.remove("damage_immune");
        }
        let mut packets = cast.object.map(|o| ar.remove_object(o, false)).unwrap_or_default();
        packets.push(Packet::new(1583, W::default().u32(id).u32(cast.skill).done()));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let sealed = st(ar, id).ready.as_ref().map_or(false, |r| r.slot != 2) && ar.skill_sealed(id, 1, now);
        if sealed { self.interrupt(ar, id, now, false) } else { vec![] }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 349401 {
            return Some(piercing_step(ar, id, f, now, &Self::r_hit, true, TANK_CONTACT_RADIUS));
        }
        if f.template != 349100 && f.template != 349121 {
            return None;
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for a in ar.enemies(id, false) {
            if let Some(h) = ar.actor_contact(start, end, a, f.previous, now, TANK_CONTACT_RADIUS) {
                contacts.push((h, a));
            }
        }
        let best = contacts.into_iter().min_by(|a, b| a.partial_cmp(b).unwrap());
        let wall = ar.geometry.wall_contact(start, end, 0.0, &[], false);
        let mut packets = Vec::new();
        if let Some((hit, target)) = best.filter(|(h, _)| wall.map_or(true, |w| *h < w)) {
            if ar.projectile_blocked(id, target, now) {
                return Some(vec![expired(f.id)]);
            }
            let center = point_at(start, end, hit);
            let mut landed = false;
            let radius = if f.template == 349121 { 120.0 } else { 96.0 };
            for victim in ar.enemies(id, true) {
                if !ar.has(victim) {
                    continue;
                }
                if victim == target || dist(center, ar.a(victim).position_at(now)) <= radius {
                    let (result, lost) = ar.damage(id, f.raw, now, Dmg { target: Some(victim), basic: true, ..Default::default() });
                    packets.extend(result);
                    landed = landed || lost;
                }
            }
            if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                packets.extend(Self::res(ar, id, if f.template == 349121 { 15 } else { 5 }));
                if landed && f.template == 349121 {
                    for slot in [1u8, 2, 10] {
                        let c = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
                        ar.am(id).cooldowns.insert(slot, now.max(c - 1000));
                        packets.push(self.cooldown(ar, id, slot, false));
                    }
                }
            }
            packets.push(blown(f.id));
            return Some(packets);
        }
        if wall.is_some() || now >= f.finish {
            return Some(vec![if wall.is_some() { blown(f.id) } else { expired(f.id) }]);
        }
        f.previous = now;
        let due = (now + 20).min(f.finish);
        ar.q(id, due, Kind::Flight(Box::new(f)));
        Some(vec![])
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "lubu_regen" => {
                if !ar.a(id).alive() || data[0].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 5000, kind, data.clone());
                Self::res(ar, id, 10)
            }
            "lubu_arrive" => {
                if st(ar, id).ready.as_ref().map(|r| r.serial) != data["cast"].as_u64() || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let pos = ar.blink_destination(id, cast.start, cast.dest);
                {
                    let a = ar.am(id);
                    a.info.extra.remove("untargetable");
                    a.info.extra.remove("damage_immune");
                    a.position = pos;
                    a.motion = None;
                }
                let mut packets = vec![stop_move(ar.scene_id, id, pos)];
                if cast.slot == 1 {
                    packets.push(Scene { skills: vec![ar.skill_ev(id, 349201, cast.start, pos, 0, 0)], ..Default::default() }.packet());
                } else {
                    if let Some(o) = cast.object {
                        packets.extend(ar.remove_object(o, true));
                    }
                    packets.extend(ar.remove_buff(id, 349302, now, false));
                }
                let mut landed = false;
                let radius = if cast.slot == 1 { 168.0 } else { 192.0 };
                let mul = if cast.slot == 1 { dl("1.55") } else { dl("3.88") };
                let buffs: [i64; 2] = if cast.slot == 1 { [349205, 349203] } else { [349322, 349323] };
                for t in ar.enemies(id, true) {
                    if !ar.has(t) {
                        continue;
                    }
                    if dist(pos, ar.a(t).position_at(now)) <= radius {
                        let (result, lost) = ar.damage(id, cast.power * mul, now, Dmg::to(t));
                        packets.extend(result);
                        landed = landed || lost;
                        for b in buffs {
                            packets.extend(ar.b(id, b, now, Some(t)));
                        }
                    }
                }
                if cast.slot == 1 && landed {
                    packets.extend(ar.b(id, 349204, now, None));
                    packets.push(self.cooldown(ar, id, 1, true));
                }
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        let second = slot == 1 && ar.has_buff(id, 349204, now);
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || (!second && ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now) {
            return vec![];
        }
        if !ar.geometry.inside(dest) || start == dest {
            return vec![];
        }
        let cost = if second {
            0
        } else {
            match slot {
                0 => 0,
                1 => 30,
                2 => 50,
                _ => 20,
            }
        };
        if ar.a(id).mp < cost {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        if !second {
            let base = match slot {
                0 => ar.fire_interval(id, now),
                1 => 8000,
                2 => 25000,
                _ => 6000,
            };
            let cd = ar.skill_cooldown(id, base, Some(slot));
            ar.am(id).cooldowns.insert(slot, now + cd);
        }
        let mut packets = Self::res(ar, id, -cost);
        packets.push(self.cooldown(ar, id, slot, false));
        if slot == 0 {
            let enhanced = ar.has_buff(id, 349111, now);
            if enhanced {
                packets.extend(ar.remove_buff(id, 349111, now, false));
            }
            let raw = if enhanced { power * d(2) } else { power };
            packets.extend(ar.shoot(id, if enhanced { 349121 } else { 349100 }, start, dest, now, raw, Shot::physical_basic()));
            return packets;
        }
        packets.extend(self.empower(ar, id, now));
        if second {
            packets.extend(ar.remove_buff(id, 349204, now, false));
            packets.push(Scene { skills: vec![ar.skill_ev(id, 349211, start, dest, 0, 0)], ..Default::default() }.packet());
            for t in ar.enemies(id, true) {
                if !ar.has(t) {
                    continue;
                }
                if in_cone(ar.a(t).position_at(now), start, dest, 168.0, 180.0) {
                    packets.extend(ar.damage(id, power * dl("1.58"), now, Dmg::to(t)).0);
                    let heal = (ar.a(id).max_hp - ar.a(id).hp) * dl(".15");
                    packets.extend(ar.restore_hp(id, heal, now));
                }
            }
            return packets;
        }
        if slot == 10 {
            packets.extend(ar.shoot(id, 349401, start, dest, now, power * dl("1.84"), Shot { through_walls: true, ..Default::default() }));
            return packets;
        }
        let (origin, stopped) = if slot == 1 { prepare_displacement(ar, id, now, false, false) } else { (start, vec![]) };
        let body = if !stopped.is_empty() { origin } else { start };
        let dest = ar.blink_destination(id, start, aimed(start, dest, if slot == 1 { 240.0 } else { 720.0 }, false));
        {
            let a = ar.am(id);
            a.position = body;
            a.motion = None;
        }
        let serial = {
            let s = stm(ar, id);
            s.serial += 1;
            s.ready = Some(Ready { serial: s.serial, slot, skill: slot_id(slot), start, dest, power, object: None });
            s.serial
        };
        if slot == 2 {
            {
                let extra = &mut ar.am(id).info.extra;
                extra.insert("untargetable".into(), json!(true));
                extra.insert("damage_immune".into(), json!(true));
            }
            let (ident, packet) = ar.add_object(id, 349311, dest);
            if let Some(r) = stm(ar, id).ready.as_mut() {
                r.object = Some(ident);
            }
            packets.push(packet);
            packets.extend(ar.b(id, 349302, now, None));
        }
        ar.qc(id, now + if slot == 1 { 50 } else { 1000 }, "lubu_arrive", json!({"cast": serial}));
        packets.push(Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 1)], ..Default::default() }.packet());
        packets.extend(ar.sync_speed(id, now));
        Self::stop_packets(ar, id, packets, body)
    }
}
