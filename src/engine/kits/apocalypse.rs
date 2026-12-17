//! Port of `server/apocalypse_actions.py` (bounded pellet budget, timed bursts and non-lethal recovery).
//! kit: 10000072 Apocalypse

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, pyround, rp, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, in_cone, in_strip, piercing_step, prepare_displacement};
use super::super::num::{d, dl, ds, Dec, HitResult, School};
use super::super::protocol::{blown, expired, move_event, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 346100), (1, 346201), (2, 346301), (10, 346401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Ready {
    serial: u64,
    slot: u8,
    skill: u32,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    ready: Option<Ready>,
    burst_count: i64,
    passive_ready_at: i64,
    serial: u64,
    budgets: HashMap<u64, HashMap<(u32, u32), Dec>>,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Apocalypse;

impl Apocalypse {
    fn pellet(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let serial = f.context["cast"].as_u64().unwrap_or(0);
        let power = ds(f.context["power"].as_str().unwrap_or("0"));
        let key = (target, ar.a(target).generation);
        let raw = {
            let budget = stm(ar, id).budgets.entry(serial).or_default();
            let used = budget.get(&key).copied().unwrap_or(Dec::ZERO);
            let raw = f.raw.min((power * dl("2.5") - used).max(Dec::ZERO));
            budget.insert(key, used + raw);
            raw
        };
        let mut packets = ar.damage(id, raw, now, Dmg { target: Some(target), basic: true, ..Default::default() }).0;
        packets.extend(ar.b(id, 346201, now, Some(target)));
        packets
    }
}

impl Kit for Apocalypse {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn name(&self) -> &'static str {
        "ApocalypseActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, r.skill, start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_is_busy(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn bot_apoc_burst_active(&self, ar: &Arena, id: u32, now: i64) -> bool {
        (st(ar, id).burst_count != 0 && ar.has_buff(id, 346131, now)) || ar.has_buff(id, 346121, now)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        ar.cooldown_packet(id, slot_id(slot), slot, end, changed)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.ready = None;
            s.burst_count = 0;
            s.passive_ready_at = 0;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "apoc_reload", json!([gen]));
        let mut packets = Vec::new();
        for t in [346101, 346102, 346103] {
            packets.extend(ar.b(id, t, now, None));
        }
        packets
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() { Some(0) } else { None }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(r) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(r.skill).done()));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let eff = buff(template).map(|r| r.i("nEffectType")).unwrap_or(0);
        if matches!(eff, 30 | 35 | 66) { self.interrupt(ar, id, now, false) } else { vec![] }
    }

    fn on_damage(&self, ar: &mut Arena, id: u32, _source: u32, hit: &HitResult, now: i64, _school: School, _reflected: bool, _attacker_ap: Dec) -> Packets {
        let a = ar.a(id);
        if !a.alive() || hit.hp_loss <= Dec::ZERO || a.hp >= a.max_hp / d(2) || now < st(ar, id).passive_ready_at {
            return vec![];
        }
        stm(ar, id).passive_ready_at = now + 30000;
        let mut packets = ar.cleanse(id, now);
        packets.extend(ar.b(id, 346112, now, None));
        packets.extend(ar.buff(id, 346113, now, None, Some(30000), None, false));
        let heal = ar.a(id).max_hp * dl(".1");
        packets.extend(ar.restore_hp(id, heal, now));
        let gen = ar.a(id).generation;
        for tick in 1..6 {
            ar.qc(id, now + 1000 * tick, "apoc_heal", json!([gen]));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 346401 {
            return Some(piercing_step(ar, id, f, now, &Self::pellet, false, TANK_CONTACT_RADIUS));
        }
        if f.template != 346301 {
            return None;
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for t in ar.enemies(id, false) {
            if let Some(h) = ar.actor_contact(start, end, t, f.previous, now, TANK_CONTACT_RADIUS) {
                contacts.push((h, t));
            }
        }
        if let Some((h, target)) = contacts.into_iter().min_by(|a, b| a.partial_cmp(b).unwrap()) {
            if ar.projectile_blocked(id, target, now) {
                return Some(vec![expired(f.id)]);
            }
            let pos = rp(point_at(start, end, h));
            let ratio = Dec::ONE.min(ds(&dist(f.start, pos).to_string()) / d(840));
            let raw = f.raw * (dl("2.03") + dl("3.15") * ratio);
            let (ident, packet) = ar.add_object(id, 346302, pos);
            ar.q(id, now + 2000, Kind::ObjectExpire(ident));
            let mut packets = vec![packet, blown(f.id)];
            for enemy in ar.enemies(id, true) {
                if !ar.has(enemy) {
                    continue;
                }
                if dist(pos, ar.a(enemy).position_at(now)) <= 120.0 {
                    packets.extend(ar.damage(id, raw, now, Dmg::to(enemy)).0);
                    packets.extend(ar.b(id, 346303, now, Some(enemy)));
                }
            }
            return Some(packets);
        }
        if now >= f.finish {
            return Some(vec![expired(f.id)]);
        }
        f.previous = now;
        let due = (now + 20).min(f.finish);
        ar.q(id, due, Kind::Flight(Box::new(f)));
        Some(vec![])
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "apoc_reload" => {
                if !ar.a(id).alive() || data[0].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                let gen = ar.a(id).generation;
                ar.qc(id, now + 3000, kind, json!([gen]));
                ar.b(id, 346121, now, None)
            }
            "apoc_heal" => {
                if ar.a(id).alive() && data[0].as_u64() == Some(ar.a(id).generation as u64) {
                    let heal = ar.a(id).max_hp * dl(".04");
                    ar.restore_hp(id, heal, now)
                } else {
                    vec![]
                }
            }
            "apoc_burst" => {
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) || ar.blocked(id, "attack", now) || ar.skill_sealed(id, 0, now) {
                    return vec![];
                }
                let start = ar.a(id).position_at(now);
                let dest = (start.0 + data["dir"][0].as_f64().unwrap_or(0.0), start.1 + data["dir"][1].as_f64().unwrap_or(0.0));
                let power = ds(data["power"].as_str().unwrap_or("0"));
                ar.shoot(id, 346100, start, dest, now, power * dl("1.5"), Shot { basic: true, speed_multiplier: 1.5, proc_: true, ..Default::default() })
            }
            "apoc_cast" => {
                let ok = st(ar, id).ready.as_ref().map(|r| r.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() || st(ar, id).ready.as_ref().unwrap().generation != ar.a(id).generation {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                let (start, dest) = (ar.a(id).position_at(now), cast.dest);
                let mut packets = ar.sync_speed(id, now);
                stm(ar, id).burst_count = 2;
                packets.extend(ar.b(id, 346131, now, None));
                packets.extend(ar.b(id, 346132, now, None));
                if cast.slot == 1 {
                    packets.push(Scene { skills: vec![ar.skill_ev(id, 346201, start, dest, 0, 0)], ..Default::default() }.packet());
                    for t in ar.enemies(id, true) {
                        if !ar.has(t) {
                            continue;
                        }
                        if in_strip(ar.a(t).position_at(now), start, dest, 480.0, 72.0) {
                            packets.extend(ar.damage(id, cast.power * dl("1.5"), now, Dmg::to(t)).0);
                            packets.extend(ar.b(id, 346203, now, Some(t)));
                        }
                    }
                    packets.extend(ar.b(id, 346204, now, None));
                } else if cast.slot == 10 {
                    for t in ar.enemies(id, true) {
                        if !ar.has(t) {
                            continue;
                        }
                        if in_cone(ar.a(t).position_at(now), start, dest, 168.0, 30.0) && !ar.cc_immune(t, now, false) {
                            let (pos, stopped) = prepare_displacement(ar, t, now, false, false);
                            packets.extend(stopped);
                            let pushed = aimed(start, pos, dist(start, pos) + 240.0, true);
                            let clipped = ar.clip_motion(pos, pushed, now, false);
                            ar.set_motion(t, pos, clipped, 720, now, 1, false);
                            let m = ar.a(t).motion.unwrap();
                            ar.am(t).forced_until = m.3;
                            packets.push(Scene { moves: vec![move_event(m.1, 720, 1, t)], ..Default::default() }.packet());
                        }
                    }
                    let angle = (dest.1 - start.1).atan2(dest.0 - start.0);
                    let ctx = json!({"cast": cast.serial, "power": cast.power.to_string()});
                    for degree in [-15.0f64, -7.5, 0.0, 7.5, 15.0] {
                        let rad = angle + degree.to_radians();
                        let endpoint = (pyround(start.0 + 600.0 * rad.cos()) as f64, pyround(start.1 + 600.0 * rad.sin()) as f64);
                        packets.extend(ar.shoot(
                            id,
                            346401,
                            start,
                            endpoint,
                            now,
                            cast.power * dl("1.6"),
                            Shot { basic: true, through_walls: true, context: ctx.clone(), ..Default::default() },
                        ));
                    }
                } else {
                    packets.extend(ar.shoot(id, 346301, start, dest, now, cast.power, Shot { through_walls: true, ..Default::default() }));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || start == dest || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || now < ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 25000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut packets = ar.shoot(id, 346100, start, dest, now, power * dl("1.5"), Shot { basic: true, speed_multiplier: 1.5, ..Default::default() });
            let mut burst = false;
            if ar.has_buff(id, 346131, now) && st(ar, id).burst_count > 0 {
                stm(ar, id).burst_count -= 1;
                burst = true;
                if st(ar, id).burst_count == 0 {
                    packets.extend(ar.remove_buff(id, 346131, now, false));
                    packets.extend(ar.remove_buff(id, 346132, now, false));
                }
            } else if ar.has_buff(id, 346121, now) {
                burst = true;
                packets.extend(ar.remove_buff(id, 346121, now, false));
            }
            if burst {
                let gen = ar.a(id).generation;
                let data = json!({"power": power.to_string(), "dir": [dest.0 - start.0, dest.1 - start.1], "generation": gen});
                for delay in [100, 200] {
                    ar.qc(id, now + delay, "apoc_burst", data.clone());
                }
            }
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        let (body, stopped) = prepare_displacement(ar, id, now, false, true);
        {
            let a = ar.am(id);
            a.position = if !stopped.is_empty() { body } else { start };
            a.motion = None;
        }
        let gen = ar.a(id).generation;
        let serial = {
            let s = stm(ar, id);
            s.serial += 1;
            s.ready = Some(Ready { serial: s.serial, slot, skill: slot_id(slot), dest, power, generation: gen });
            s.serial
        };
        ar.qc(id, now + 100, "apoc_cast", json!({"cast": serial}));
        let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 1)], ..Default::default() }.packet(), self.cooldown(ar, id, slot, false)];
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}
