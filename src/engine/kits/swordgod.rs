//! Port of `server/swordgod_actions.py` (movement energy, cast snapshots and delayed E-mark consumption).
//! kit: 10000081 SwordGod

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, piercing_step, prepare_displacement};
use super::super::num::{d, dl, ds, Dec, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 355100), (1, 355201), (2, 355301), (10, 355401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    dest: P,
    power: Dec,
    speed: f64,
}

struct Walk {
    pos: P,
    previous: i64,
    end: i64,
    next_stack_at: i64,
    distance: f64,
}

struct State {
    e_count: i64,
    e_next_charge: i64,
    ready: Option<Ready>,
    nearby: bool,
    walk: Walk,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

fn pk_finished(ar: &Arena) -> bool {
    ar.pk.as_ref().map_or(false, |p| p.finished)
}

pub struct SwordGod;

impl SwordGod {
    fn res(ar: &mut Arena, id: u32, delta: i64, now: i64) -> Packets {
        if ar.in_stasis(id) {
            return vec![];
        }
        let old = ar.a(id).mp;
        let new_mp = (old + delta).clamp(0, 100);
        ar.am(id).mp = new_mp;
        if delta > 0 {
            stm(ar, id).walk.end = now + 2000;
        }
        if old != new_mp {
            vec![Scene { mp: vec![W::default().u32(id).i32(new_mp as i32).done()], ..Default::default() }.packet()]
        } else {
            vec![]
        }
    }

    fn blade(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let power = ds(f.context["power"].as_str().unwrap_or("0"));
        let distance = dist(f.start, ar.a(target).position_at(now)).min(840.0);
        let raw = power * (Dec::ONE + ds(&distance.to_string()) / d(840));
        let (mut packets, lost) = ar.damage(id, raw, now, Dmg { target: Some(target), ignore_armor: true, ..Default::default() });
        if pk_finished(ar) {
            return packets;
        }
        if !ar.a(target).info.npc() {
            packets.extend(ar.b(id, 355202, now, Some(target)));
        }
        if lost && ar.a(id).alive() && ar.a(id).generation == f.source_generation {
            let prev = ar.a(id).buff_versions.get(&355204).copied();
            packets.extend(ar.b(id, 355204, now, None));
            let ver = ar.a(id).buff_versions.get(&355204).copied();
            if ver != prev && ar.has_buff(id, 355204, now) && ar.a(id).buff_sources.get(&355204) == Some(&id) {
                let gen = ar.a(id).generation;
                ar.qc(id, now + 300, "sword_refund", json!([gen, ver.unwrap_or(0), 0]));
            }
        }
        packets
    }
}

impl Kit for SwordGod {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn bot_e_next_charge(&self, ar: &Arena, id: u32) -> Option<i64> {
        Some(st(ar, id).e_next_charge)
    }
    fn name(&self) -> &'static str {
        "SwordGodActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(1), start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State {
            e_count: 3,
            e_next_charge: 0,
            ready: None,
            nearby: false,
            walk: Walk { pos: a.position, previous: 0, end: 2000, next_stack_at: 0, distance: 0.0 },
            serial: 0,
        })
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1)
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, now: i64) -> Option<Packets> {
        Some(Self::res(ar, id, delta, now))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let (count, next) = if slot == 1 { (s.e_count as i8, s.e_next_charge.max(0) as u64) } else { (-1, 0) };
        let mut b = props(slot_id(slot), slot, count, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, next);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let pos = ar.a(id).position;
        ar.am(id).mp = 0;
        {
            let s = stm(ar, id);
            s.ready = None;
            s.nearby = false;
            s.walk = Walk { pos, previous: now, end: now + 2000, next_stack_at: 0, distance: 0.0 };
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now, "sword_aura", json!([gen]));
        vec![Scene { mp: vec![W::default().u32(id).i32(0).done()], ..Default::default() }.packet()]
    }

    fn speed_override(&self, ar: &Arena, id: u32, now: i64) -> Option<i64> {
        let base = ar.speed_base(id, now);
        let bonus = if st(ar, id).nearby && !ar.buff_types(id, now).contains(&36) {
            pyround(ar.a(id).stat_i("iSpeed") as f64 * 0.25)
        } else {
            0
        };
        Some(base + bonus)
    }

    fn cleanse_extra(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let camp = ar.a(id).camp;
        let keys: Vec<(u32, i64)> = ar.active_buffs.keys().copied().collect();
        for (owner, template) in keys {
            if owner != id {
                continue;
            }
            let src_diff = ar.a(id).buff_sources.get(&template).and_then(|&s| ar.actors.get(&s)).map_or(false, |s| s.camp != camp);
            let eff = buff(template).map(|r| r.i("nEffectType")).unwrap_or(0);
            if src_diff && matches!(eff, 30 | 35 | 36 | 39 | 62 | 66) {
                packets.extend(ar.remove_buff(id, template, now, false));
            }
        }
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, _now: i64, _stun: bool) -> Packets {
        stm(ar, id).ready = None;
        vec![]
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        loop {
            let next = st(ar, id).e_next_charge;
            if next == 0 || next > now {
                break;
            }
            let count = (st(ar, id).e_count + 1).min(3);
            stm(ar, id).e_count = count;
            let n = if count < 3 { next + ar.skill_cooldown(id, 6000, None) } else { 0 };
            stm(ar, id).e_next_charge = n;
            packets.push(self.cooldown(ar, id, 1, false));
        }
        let pos = ar.a(id).position_at(now);
        let prev = st(ar, id).walk.previous;
        let mut distance = 0.0;
        if ar.a(id).alive() && ar.a(id).motion_kind == 0 {
            if let Some((a, b, began, end)) = ar.a(id).motion {
                let start = began.max(prev);
                let finish = now.min(end);
                if finish > start {
                    distance = dist(a, b) * (finish - start) as f64 / (end - began) as f64;
                }
            }
        }
        if distance != 0.0 {
            let fire = {
                let w = &mut stm(ar, id).walk;
                w.distance += distance;
                w.end = now + 2000;
                if w.distance >= 120.0 && now >= w.next_stack_at {
                    w.distance -= 120.0;
                    w.next_stack_at = now + 1000;
                    true
                } else {
                    false
                }
            };
            if fire {
                packets.extend(Self::res(ar, id, 5, now));
            }
        } else if ar.a(id).alive() && now >= st(ar, id).walk.end {
            stm(ar, id).walk.distance = 0.0;
            packets.extend(Self::res(ar, id, -100, now));
        }
        {
            let w = &mut stm(ar, id).walk;
            w.pos = pos;
            w.previous = now;
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        if f.template == 355201 {
            return Some(piercing_step(ar, id, f, now, &Self::blade, false, TANK_CONTACT_RADIUS));
        }
        None
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "sword_aura" => {
                if !ar.a(id).alive() || data[0].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                let me = ar.a(id).position_at(now);
                let nearby = ar.enemies(id, false).into_iter().any(|t| dist(me, ar.a(t).position_at(now)) <= 360.0);
                stm(ar, id).nearby = nearby;
                ar.qc(id, now + 1000, kind, data.clone());
                ar.sync_speed(id, now)
            }
            "sword_refund" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let ver = data[1].as_i64().unwrap_or(0);
                let idx = data[2].as_i64().unwrap_or(0);
                if !ar.a(id).alive() || ar.a(id).generation != gen || ar.a(id).buff_versions.get(&355204).copied() != Some(ver) {
                    return vec![];
                }
                if idx < 4 {
                    ar.qc(id, now + 300, kind, json!([gen, ver, idx + 1]));
                }
                Self::res(ar, id, 5, now)
            }
            "sword_fire" => {
                if st(ar, id).ready.as_ref().map(|r| r.serial) != data["cast"].as_u64() || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let pos = ar.a(id).position_at(now);
                ar.shoot(
                    id,
                    355201,
                    pos,
                    cast.dest,
                    now,
                    Dec::ZERO,
                    Shot { through_walls: true, speed_multiplier: cast.speed, context: json!({"power": cast.power.to_string()}), ..Default::default() },
                )
            }
            "sword_space" => {
                let tid = data["target"].as_u64().unwrap_or(0) as u32;
                let tg = data["tg"].as_u64().unwrap_or(0) as u32;
                let ver = data["version"].as_i64().unwrap_or(0);
                if !ar.has(tid) || !ar.a(tid).alive() || ar.a(tid).generation != tg || ar.a(tid).buff_versions.get(&355301).copied() != Some(ver) {
                    return vec![];
                }
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let marked = ar.has_buff(tid, 355202, now) && ar.a(tid).buff_sources.get(&355202) == Some(&id);
                let missing = ar.a(tid).max_hp - ar.a(tid).hp;
                let mut packets = ar.remove_buff(tid, 355301, now, false);
                if marked {
                    packets.extend(ar.remove_buff(tid, 355202, now, false));
                }
                packets.extend(ar.damage(id, power * d(if marked { 3 } else { 1 }), now, Dmg::to(tid)).0);
                packets.extend(ar.damage(id, missing * dl(".15"), now, Dmg { target: Some(tid), school: School::True, ..Default::default() }).0);
                packets.extend(ar.b(id, 355305, now, Some(tid)));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || !ar.a(id).alive() || (slot != 10 && (ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now))) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if ((slot == 0 || slot == 1) && start == dest) || (slot == 1 && (st(ar, id).e_count == 0 || st(ar, id).ready.is_some())) {
            return vec![];
        }
        let energy = ar.a(id).mp;
        let power = ar.combat_stat(id, "iAttack", now) * (Dec::ONE + dl(".25") * d(energy) / d(100));
        if slot == 0 {
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            let mut p = ar.shoot(id, 355100, start, dest, now, power, Shot::physical_basic());
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        if slot == 1 {
            stm(ar, id).e_count -= 1;
            if st(ar, id).e_next_charge == 0 {
                let c = ar.skill_cooldown(id, 6000, None);
                stm(ar, id).e_next_charge = now + c;
            }
            let cd = ar.skill_cooldown(id, 2000, Some(1));
            ar.am(id).cooldowns.insert(1, now + cd);
            let epow = ar.combat_stat(id, "iAttack", now) * (Dec::ONE + dl(".5") * d(energy) / d(100));
            let speed = 1.0 + 0.5 * energy as f64 / 100.0;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.ready = Some(Ready { serial: s.serial, dest, power: epow, speed });
                s.serial
            };
            ar.qc(id, now + 50, "sword_fire", json!({"cast": serial}));
            let mut p = Self::res(ar, id, -100, now);
            p.extend(ar.b(id, 355211, now, None));
            p.push(self.cooldown(ar, id, 1, false));
            return p;
        }
        let cd = ar.skill_cooldown(id, if slot == 2 { 25000 } else { 10000 }, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 2 {
            for t in ar.enemies(id, true) {
                if !ar.has(t) || ar.a(t).info.npc() || dist(start, ar.a(t).position_at(now)) > 1200.0 || ar.has_buff(t, 355301, now) {
                    continue;
                }
                packets.extend(ar.b(id, 355301, now, Some(t)));
                if !ar.has_buff(t, 355301, now) || ar.a(t).buff_sources.get(&355301) != Some(&id) {
                    continue;
                }
                let tg = ar.a(t).generation;
                let ver = ar.a(t).buff_versions.get(&355301).copied().unwrap_or(0);
                ar.qc(id, now + 1500, "sword_space", json!({"target": t, "tg": tg, "power": power.to_string(), "version": ver}));
            }
            return packets;
        }
        packets.extend(ar.cleanse(id, now));
        packets.extend(Self::res(ar, id, 50, now));
        packets.extend(ar.b(id, 355403, now, None));
        packets.push(Scene { skills: vec![ar.skill_ev(id, 355401, start, start, 0, 0)], ..Default::default() }.packet());
        for t in ar.enemies(id, true) {
            if !ar.has(t) {
                continue;
            }
            let origin = ar.a(t).position_at(now);
            if dist(start, origin) > 196.0 {
                continue;
            }
            packets.extend(ar.damage(id, power, now, Dmg::to(t)).0);
            if pk_finished(ar) {
                return packets;
            }
            packets.extend(ar.b(id, 355406, now, Some(t)));
            if ar.a(t).alive() && !ar.cc_immune(t, now, false) {
                let (origin, stopped) = prepare_displacement(ar, t, now, true, false);
                packets.extend(stopped);
                let aim_to = if origin != start { origin } else { (start.0 + 1.0, start.1) };
                let dest = aimed(start, aim_to, dist(start, origin) + 240.0, true);
                let duration = ar.set_motion(t, origin, dest, 720, now, 1, false);
                ar.am(t).forced_until = now + duration;
                let m1 = ar.a(t).motion.unwrap().1;
                packets.push(Scene { moves: vec![move_event(m1, 720, 1, t)], ..Default::default() }.packet());
            }
        }
        packets
    }
}
