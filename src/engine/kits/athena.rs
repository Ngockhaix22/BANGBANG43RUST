//! Port of `server/athena_actions.py` (Q83 and the user-approved three-second death floor).
//! kit: 10000085 Athena

use super::super::arena::{Actor, Arena, AthenaGrant, Dmg, Shot};
use super::super::bot::observable;
use super::super::geometry::{dist, P};
use super::super::num::{dl, ds, Dec, School};
use super::super::protocol::{props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 359100), (1, 359201), (2, 359301), (10, 359401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    target: u32,
    target_generation: u32,
    power: Dec,
    max_hp: Dec,
}

struct State {
    r_count: i64,
    r_next_charge: i64,
    ready: Option<Ready>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Athena;

impl Athena {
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

    fn passive(ar: &mut Arena, id: u32, power: Dec, now: i64) -> Packets {
        let camp = ar.a(id).camp;
        let me = ar.a(id).position_at(now);
        let best = ar
            .actors
            .values()
            .filter(|a| a.alive() && a.camp == camp && (a.id >> 26) == 0 && dist(me, a.position_at(now)) <= 300.0)
            .min_by(|x, y| (x.hp / x.max_hp, x.id).cmp(&(y.hp / y.max_hp, y.id)))
            .map(|a| a.id);
        let mut packets = Vec::new();
        if let Some(t) = best {
            let tp = ar.a(t).position_at(now);
            packets.push(Scene { skills: vec![ar.skill_ev(id, 359111, me, tp, t, 0)], ..Default::default() }.packet());
            packets.extend(ar.b(id, 359112, now, Some(t)));
            packets.extend(ar.restore_hp(t, power * dl("1.5"), now));
        }
        packets.extend(ar.b(id, 359113, now, None));
        let gen = ar.a(id).generation;
        let ver = ar.a(id).buff_versions.get(&359113).copied().unwrap_or(0);
        let amount = (power * dl(".3")).to_string();
        for i in 1..6 {
            ar.qc(id, now + 400 * i, "athena_hot", json!([gen, ver, amount]));
        }
        packets
    }
}

impl Kit for Athena {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn bot_athena_r_count(&self, ar: &Arena, id: u32) -> i64 {
        st(ar, id).r_count
    }

    fn name(&self) -> &'static str {
        "AthenaActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { r_count: 3, r_next_charge: 0, ready: None, serial: 0 })
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(10)
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::res(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let (count, next) = if slot == 10 { (s.r_count as i8, s.r_next_charge.max(0) as u64) } else { (-1, 0) };
        let mut b = props(slot_id(slot), slot, count, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, next);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let max_mp = ar.a(id).stat_i("iMp");
        ar.am(id).mp = max_mp;
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "athena_mp", json!([gen]));
        let mut p = ar.b(id, 359101, now, None);
        p.push(Scene { mp: vec![W::default().u32(id).i32(max_mp as i32).done()], ..Default::default() }.packet());
        p
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 1, now) {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        loop {
            let next = st(ar, id).r_next_charge;
            if next == 0 || next > now {
                break;
            }
            let count = (st(ar, id).r_count + 1).min(3);
            stm(ar, id).r_count = count;
            let n = if count < 3 { next + ar.skill_cooldown(id, 6000, None) } else { 0 };
            stm(ar, id).r_next_charge = n;
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if stm(ar, id).ready.take().is_none() {
            return vec![];
        }
        let mut p = vec![Packet::new(1583, W::default().u32(id).u32(359201).done())];
        p.extend(ar.sync_speed(id, now));
        p
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "athena_mp" => {
                if !ar.a(id).alive() || data[0].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 3000, kind, data.clone());
                Self::res(ar, id, 10)
            }
            "athena_hot" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let ver = data[1].as_i64().unwrap_or(0);
                if ar.a(id).alive() && ar.a(id).generation == gen && ar.a(id).buff_versions.get(&359113).copied() == Some(ver) {
                    let amount = ds(data[2].as_str().unwrap_or("0"));
                    ar.restore_hp(id, amount, now)
                } else {
                    vec![]
                }
            }
            "athena_e" => {
                if st(ar, id).ready.as_ref().map(|r| r.serial) != data["cast"].as_u64() {
                    return vec![];
                }
                if !ar.a(id).alive() || ar.skill_sealed(id, 1, now) || ar.blocked_base(id, "attack", now) {
                    return self.interrupt(ar, id, now, false);
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let mut packets = ar.sync_speed(id, now);
                let tid = cast.target;
                if !ar.has(tid) || !ar.a(tid).alive() || ar.a(tid).generation != cast.target_generation {
                    return packets;
                }
                let (me, tp) = (ar.a(id).position_at(now), ar.a(tid).position_at(now));
                packets.push(Scene { skills: vec![ar.skill_ev(id, 359201, me, tp, tid, 0)], ..Default::default() }.packet());
                packets.extend(ar.cleanse(tid, now));
                let prev = ar.a(tid).buff_versions.get(&359201).copied().unwrap_or(0);
                packets.extend(ar.add_shield(tid, 359201, cast.max_hp * dl(".3"), now, Some(id), None));
                if ar.has_buff(tid, 359201, now) && ar.a(tid).buff_versions.get(&359201).copied().unwrap_or(0) > prev {
                    let gen = ar.a(id).generation;
                    ar.am(tid).ext.athena_shield = Some(AthenaGrant { owner: id, generation: gen, step: cast.max_hp * dl(".03"), absorbed: Dec::ZERO });
                }
                packets.extend(Self::passive(ar, id, cast.power, now));
                packets
            }
            "athena_blessing" => {
                let tid = data[0].as_u64().unwrap_or(0) as u32;
                let tg = data[1].as_u64().unwrap_or(0) as u32;
                let ver = data[2].as_i64().unwrap_or(0);
                if ar.has(tid) && ar.a(tid).alive() && ar.a(tid).generation == tg && ar.a(tid).buff_versions.get(&359302).copied() == Some(ver) {
                    let amount = ds(data[3].as_str().unwrap_or("0"));
                    ar.restore_hp(tid, amount, now)
                } else {
                    vec![]
                }
            }
            "athena_mark" => {
                let tid = data["target"].as_u64().unwrap_or(0) as u32;
                let tg = data["tg"].as_u64().unwrap_or(0) as u32;
                let ver = data["version"].as_i64().unwrap_or(0);
                if !ar.has(tid) || !ar.a(tid).alive() || ar.a(tid).generation != tg || ar.a(tid).buff_versions.get(&359401).copied() != Some(ver) {
                    return vec![];
                }
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let pos = ar.a(tid).position_at(now);
                let (ident, packet) = ar.add_object(id, 359701, pos);
                ar.q(id, now + 500, super::super::arena::Kind::ObjectExpire(ident));
                let mut packets = vec![packet];
                let camp = ar.a(id).camp;
                for e in ar.ids() {
                    if !ar.has(e) || !ar.a(e).alive() || ar.a(e).camp == camp || dist(pos, ar.a(e).position_at(now)) > 96.0 {
                        continue;
                    }
                    let missing = ar.a(e).max_hp - ar.a(e).hp;
                    packets.extend(ar.damage(id, power * dl("1.76"), now, Dmg { target: Some(e), school: School::Energy, ..Default::default() }).0);
                    packets.extend(ar.damage(id, missing * dl(".15"), now, Dmg { target: Some(e), school: School::True, ..Default::default() }).0);
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target_id: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if slot == 0 {
            if start == dest || !ar.geometry.inside(dest) {
                return vec![];
            }
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            let power = ar.combat_stat(id, "iEgAtk", now);
            let mut p = ar.shoot(id, 359100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() });
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        let camp = ar.a(id).camp;
        let target = if slot == 1 || slot == 2 {
            if !ar.has(target_id) || !ar.a(target_id).alive() || ar.a(target_id).camp != camp || dist(start, ar.a(target_id).position_at(now)) > 480.0 {
                return vec![];
            }
            target_id
        } else {
            if st(ar, id).r_count == 0 || ar.a(id).mp < 50 {
                return vec![];
            }
            let scouts: Vec<u32> = ar.actors.values().filter(|a| a.alive() && a.camp == camp && !a.info.npc()).map(|a| a.id).collect();
            let best = ar
                .actors
                .values()
                .filter(|a| {
                    a.alive()
                        && a.camp != camp
                        && !ar.is_untargetable(a.id)
                        && dist(start, a.position_at(now)) <= 600.0
                        && scouts.iter().any(|&s| observable(ar, s, a.id, now))
                })
                .min_by(|x, y| {
                    let kx = ((x.id >> 26) != 0, dist(start, x.position_at(now)), x.id);
                    let ky = ((y.id >> 26) != 0, dist(start, y.position_at(now)), y.id);
                    kx.partial_cmp(&ky).unwrap()
                })
                .map(|a| a.id);
            let Some(t) = best else { return vec![] };
            t
        };
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base = match slot {
            1 => 8000,
            2 => 25000,
            _ => 2000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let tp = ar.a(target).position_at(now);
        let tg = ar.a(target).generation;
        let max_hp = ar.a(id).max_hp;
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 1 {
            {
                let a = ar.am(id);
                a.position = start;
                a.motion = None;
            }
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(Ready { serial: s.serial, target, target_generation: tg, power, max_hp });
                s.serial
            };
            ar.qc(id, now + 50, "athena_e", json!({"cast": serial}));
            packets.push(Scene { skills: vec![ar.skill_ev(id, 359201, start, tp, target, 1)], ..Default::default() }.packet());
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        packets.push(Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, tp, target, 0)], ..Default::default() }.packet());
        if slot == 2 {
            let ver = ar.a(target).buff_versions.get(&359302).copied().unwrap_or(0) + 1;
            let amt = (max_hp * dl(".3")).to_string();
            ar.qc(id, now + 3000, "athena_blessing", json!([target, tg, ver, amt]));
            packets.extend(ar.buff(id, 359301, now, Some(target), Some(3000), None, false));
            packets.extend(ar.b(id, 359302, now, Some(target)));
        } else {
            stm(ar, id).r_count -= 1;
            if st(ar, id).r_next_charge == 0 {
                let c = ar.skill_cooldown(id, 6000, None);
                stm(ar, id).r_next_charge = now + c;
            }
            packets.extend(Self::res(ar, id, -50));
            packets.extend(ar.b(id, 359401, now, Some(target)));
            if ar.has_buff(target, 359401, now) {
                let ver = ar.a(target).buff_versions.get(&359401).copied().unwrap_or(0);
                ar.qc(id, now + 1000, "athena_mark", json!({"target": target, "tg": tg, "power": power.to_string(), "version": ver}));
            }
            packets[0] = self.cooldown(ar, id, 10, false);
        }
        packets.extend(Self::passive(ar, id, power, now));
        packets
    }
}
