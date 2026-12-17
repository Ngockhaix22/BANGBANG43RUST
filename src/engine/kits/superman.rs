//! Port of `server/superman_actions.py` (Superman has no R slot in the original base template).
//! kit: 10000053 Superman

use super::super::arena::{Actor, Arena, Dmg, Shot};
use super::super::bot::team_visible;
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 3] = [(0, 328100), (1, 328201), (2, 328301)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Dash {
    serial: u64,
    previous: i64,
    power: Dec,
    hits: Vec<(u32, u32)>,
    count: i64,
    direction: P,
}

#[derive(Default)]
struct State {
    dash: Option<Dash>,
    nearby: i64,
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

pub struct Superman;

impl Kit for Superman {
    fn bot_has_pending_action(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).dash.is_some()
    }
    fn name(&self) -> &'static str {
        "SupermanActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_is_busy(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).dash.is_some()
    }

    fn slots(&self) -> &'static [u8] {
        &[0, 1, 2]
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let mut b = props(slot_id(slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).nearby = 0;
        let gen = ar.a(id).generation;
        ar.qc(id, now, "superman_aura", json!([gen]));
        ar.b(id, 328131, now, None)
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if st(ar, id).dash.is_none() {
            return vec![];
        }
        stm(ar, id).dash = None;
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
        }
        let mut p = ar.remove_buff(id, 328212, now, false);
        p.extend(ar.sync_speed(id, now));
        p
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "superman_aura" => {
                if !ar.a(id).alive() || data[0].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                let camp = ar.a(id).camp;
                let me = ar.a(id).position_at(now);
                let count = ar.actors.values().filter(|a| a.alive() && a.camp != camp && !a.info.npc() && dist(me, a.position_at(now)) <= 408.0).count().min(5) as i64;
                let mut packets = Vec::new();
                let nearby = st(ar, id).nearby;
                if count != nearby {
                    if nearby != 0 {
                        for t in [328100 + nearby, 328110 + nearby, 328120 + nearby] {
                            packets.extend(ar.remove_buff(id, t, now, false));
                        }
                    }
                    stm(ar, id).nearby = count;
                }
                if count != 0 {
                    for t in [328100 + count, 328110 + count, 328120 + count] {
                        packets.extend(ar.b(id, t, now, None));
                    }
                }
                ar.qc(id, now + 1000, kind, data.clone());
                packets
            }
            "superman_dash" => {
                let ok = st(ar, id).dash.as_ref().map(|d| d.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() {
                    return vec![];
                }
                let previous = st(ar, id).dash.as_ref().unwrap().previous;
                let (start, end) = (ar.a(id).position_at(previous), ar.a(id).position_at(now));
                let mut packets = Vec::new();
                let camp = ar.a(id).camp;
                for t in ar.ids() {
                    if !ar.has(t) {
                        continue;
                    }
                    let key = (t, ar.a(t).generation);
                    let hit_before = st(ar, id).dash.as_ref().map_or(false, |d| d.hits.contains(&key));
                    if !ar.a(t).alive() || ar.a(t).camp == camp || hit_before || ar.is_untargetable(t) {
                        continue;
                    }
                    if ar.actor_contact(start, end, t, previous, now, TANK_CONTACT_RADIUS).is_none() {
                        continue;
                    }
                    let (power, direction) = {
                        let d = stm(ar, id).dash.as_mut().unwrap();
                        d.hits.push(key);
                        (d.power, d.direction)
                    };
                    packets.extend(ar.damage(id, power * dl("1.32"), now, Dmg::to(t)).0);
                    if pk_finished(ar) {
                        break;
                    }
                    let immune = ar.cc_immune(t, now, false);
                    packets.extend(ar.b(id, 328222, now, Some(t)));
                    if ar.a(t).alive() && !immune {
                        let origin = ar.a(t).position_at(now);
                        let dest = (origin.0 + direction.0 * 72.0, origin.1 + direction.1 * 72.0);
                        let duration = ar.set_motion(t, origin, dest, 480, now, 1, false);
                        ar.am(t).forced_until = now + duration;
                        let m = ar.a(t).motion.unwrap().1;
                        packets.push(Scene { moves: vec![move_event(m, 480, 1, t)], ..Default::default() }.packet());
                    }
                    if !ar.a(t).info.npc() {
                        let count = {
                            let d = stm(ar, id).dash.as_mut().unwrap();
                            d.count = (d.count + 1).min(4);
                            d.count
                        };
                        for b in 328231..328236 {
                            packets.extend(ar.remove_buff(id, b, now, false));
                        }
                        packets.extend(ar.b(id, 328230 + count, now, None));
                    }
                }
                let motion = ar.a(id).motion;
                match motion {
                    Some(m) if now < m.3 => {
                        if let Some(d) = stm(ar, id).dash.as_mut() {
                            d.previous = now;
                        }
                        ar.qc(id, (now + 20).min(m.3), kind, data.clone());
                    }
                    _ => {
                        stm(ar, id).dash = None;
                        packets.extend(ar.remove_buff(id, 328212, now, false));
                    }
                }
                packets
            }
            "superman_landing" => {
                let warning = data["warning"].as_u64().unwrap_or(0) as u32;
                let mut packets = ar.remove_object(warning, false);
                let tid = data["target"].as_u64().unwrap_or(0) as u32;
                if !ar.has(tid) || !ar.a(tid).alive() || data["target_generation"].as_u64() != Some(ar.a(tid).generation as u64) {
                    return packets;
                }
                let power = super::super::num::ds(data["power"].as_str().unwrap_or("0"));
                let pos = ar.a(tid).position_at(now);
                packets.extend(ar.b(id, 328304, now, Some(tid)));
                packets.extend(ar.b(id, 328307, now, Some(tid)));
                let camp = ar.a(id).camp;
                for e in ar.ids() {
                    if !ar.has(e) {
                        continue;
                    }
                    if ar.a(e).alive() && ar.a(e).camp != camp && dist(pos, ar.a(e).position_at(now)) <= 120.0 {
                        packets.extend(ar.damage(id, power * dl("2.62"), now, Dmg::to(e)).0);
                        packets.extend(ar.b(id, 328306, now, Some(e)));
                    }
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
        if !ar.geometry.inside(dest) || ((slot == 0 || slot == 1) && start == dest) {
            return vec![];
        }
        let mut target = 0u32;
        if slot == 2 {
            let camp = ar.a(id).camp;
            let mut candidates: Vec<(f64, u32)> = Vec::new();
            for a in ar.actors.values() {
                if a.alive() && a.camp != camp && !ar.is_untargetable(a.id) && dist(start, a.position_at(now)) <= 240.0 && team_visible(ar, id, a.id, now) {
                    candidates.push((dist(start, a.position_at(now)), a.id));
                }
            }
            let Some(best) = candidates.into_iter().min_by(|a, b| a.partial_cmp(b).unwrap()) else { return vec![] };
            target = best.1;
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            _ => 20000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut p = ar.shoot(id, 328100, start, dest, now, power, Shot::physical_basic());
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 1 {
            let distance = dist(start, dest);
            let direction = ((dest.0 - start.0) / distance, (dest.1 - start.1) / distance);
            let endpoint = point_at(start, dest, (480.0 / distance).min(1.0));
            let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
            let origin = if !stopped.is_empty() { origin } else { start };
            let duration = ar.set_motion(id, origin, endpoint, 600, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.dash = Some(Dash { serial: s.serial, previous: now, power, hits: Vec::new(), count: 0, direction });
                s.serial
            };
            let m = ar.a(id).motion.unwrap();
            ar.qc(id, (now + 20).min(m.3), "superman_dash", json!({"cast": serial}));
            packets.extend(ar.buff(id, 328212, now, None, Some(duration), None, false));
            packets.extend(stopped);
            packets.push(Scene { skills: vec![ar.skill_ev(id, 328201, start, m.1, 0, 0)], moves: vec![move_event(m.1, 600, 3, id)], ..Default::default() }.packet());
            return packets;
        }
        let distance = dist(start, dest);
        let desired = point_at(start, dest, (528.0 / distance.max(1.0)).min(1.0));
        let mut origin = ar.a(target).position_at(now);
        let immune = ar.cc_immune(target, now, false);
        let mut stopped = vec![];
        if !immune {
            let (o, s) = prepare_displacement(ar, target, now, true, false);
            origin = o;
            stopped = s;
        }
        let landing = if !immune { ar.move_destination(target, origin, desired) } else { origin };
        packets.push(Scene { skills: vec![ar.skill_ev(id, 328301, start, landing, target, 0)], ..Default::default() }.packet());
        if !immune {
            packets.extend(stopped);
            let speed_f = (dist(origin, landing) * 1000.0 / 900.0).max(1.0);
            let duration = set_motion_f(ar, target, origin, landing, speed_f, now, 4);
            ar.am(target).forced_until = now + duration;
            let m = ar.a(target).motion.unwrap().1;
            packets.push(Packet::new(
                1578,
                W::default().u32(target).i16(pyround(origin.0) as i16).i16(pyround(origin.1) as i16).i16(pyround(m.0) as i16).i16(pyround(m.1) as i16).u32(duration as u32).u8(0).done(),
            ));
        }
        let (warning, packet) = ar.add_object(id, 328311, landing);
        packets.push(packet);
        packets.extend(ar.damage(id, power * dl("1.05"), now, Dmg::to(target)).0);
        let tg = ar.a(target).generation;
        packets.extend(ar.b(id, 328303, now, Some(target)));
        let motion_json = if !immune {
            ar.a(target).motion.map(|(ms, md, mb, me)| json!([[ms.0, ms.1], [md.0, md.1], mb, me]))
        } else {
            None
        };
        let mut payload = json!({"target": target, "target_generation": tg, "power": power.to_string(), "warning": warning});
        if let Some(mj) = motion_json {
            payload["motion"] = mj;
        }
        ar.qc(id, now + 1000, "superman_landing", payload);
        packets
    }
}

/// `_set_motion` with a float speed (`max(1, dist*1000/900)`), which `Arena::set_motion` (i64) cannot take.
fn set_motion_f(ar: &mut Arena, id: u32, start: P, dest: P, speed: f64, now: i64, kind: u8) -> i64 {
    let dest = if ar.effect_blocked(id) { start } else { dest };
    let start = ar.geometry.clamp_tank_position(start);
    let dest = ar.clip_motion(start, dest, now, false);
    let duration = (pyround(dist(start, dest) * 1000.0 / speed)).max(1);
    let a = ar.am(id);
    a.position = dest;
    a.motion = Some((start, dest, now, now + duration));
    a.motion_kind = kind;
    duration
}
