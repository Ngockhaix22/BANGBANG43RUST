//! Port of `server/thachsanh_actions.py` (per-target arrow budget, critical basics and extended Space).
//! kit: 10000063 ThachSanh

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, to_f64, Dec};
use super::super::protocol::{blown, expired, move_event, props, Packet, Packets, Scene};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 338100), (1, 338201), (2, 338301), (10, 338101)];
const SPACE: [i64; 5] = [338302, 338303, 338304, 338305, 338306];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Default)]
struct State {
    roll: Option<u64>,
    serial: u64,
    budgets: HashMap<u64, HashMap<(u32, u32), Dec>>,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct ThachSanh;

impl ThachSanh {
    fn basic_slot(&self, ar: &Arena, id: u32) -> Packets {
        let mut p = Vec::new();
        if id == 1 {
            p.push(self.cooldown(ar, id, 0, true));
        }
        p.push(self.cooldown(ar, id, 0, false));
        p
    }

    fn reward(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Packets {
        if !ar.a(id).alive() || ar.a(id).generation != generation {
            return vec![];
        }
        let mut packets = ar.b(id, 338421, now, None);
        if ar.has_buff(id, 338305, now) {
            for t in SPACE {
                let end = ar.active_buffs.get(&(id, t)).map(|e| e.1).unwrap_or(0);
                if end > now {
                    packets.extend(ar.buff(id, t, now, None, Some(end - now + 5000), None, false));
                }
            }
            packets.extend(ar.b(id, 338405, now, None));
            packets.extend(ar.b(id, 338406, now, None));
            ar.am(id).cooldowns.insert(10, 0);
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let key = (target, ar.a(target).generation);
        let mut raw = f.raw;
        if f.template == 338201 {
            let serial = f.context["cast"].as_u64().unwrap_or(0);
            let budget = stm(ar, id).budgets.entry(serial).or_default();
            let used = budget.get(&key).copied().unwrap_or(Dec::ZERO);
            raw = raw.min((f.power * dl("2.25") - used).max(Dec::ZERO));
            budget.insert(key, used + raw);
        }
        let mut packets = Vec::new();
        if raw != Dec::ZERO {
            let was_alive = ar.a(target).alive();
            let steal = if f.source_generation == ar.a(id).generation { f.lifesteal } else { Dec::ZERO };
            packets.extend(
                ar.damage(
                    id,
                    raw,
                    now,
                    Dmg {
                        target: Some(target),
                        basic: f.basic,
                        lifesteal: steal,
                        critical_handled: f.basic,
                        crystal_vamp: !f.basic,
                        critical_display: f.critical_display,
                        ..Default::default()
                    },
                )
                .0,
            );
            if was_alive && !ar.a(target).alive() {
                packets.extend(self.reward(ar, id, now, f.source_generation));
            }
        }
        if f.template == 338201 {
            packets.extend(ar.b(id, 338202, now, Some(target)));
        }
        packets
    }
}

impl Kit for ThachSanh {
    fn bot_is_rolling(&self, ar: &Arena, id: u32) -> bool { st(ar, id).roll.is_some() }
    fn name(&self) -> &'static str {
        "ThachSanhActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 && ar.has_buff(id, 338302, ar.clock()) { 338311 } else { slot_id(slot) };
        let body = props(skill, slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        if changed {
            Packet::new(1579, body)
        } else {
            let mut b = body;
            b.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, b)
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for t in [338411, 338412, 338413] {
            packets.extend(ar.b(id, t, now, None));
        }
        packets.extend(self.basic_slot(ar, id));
        packets
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, _now: i64, _expired: bool, existed: bool) -> Packets {
        if template == 338302 && existed { self.basic_slot(ar, id) } else { vec![] }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).roll.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if st(ar, id).roll.is_none() {
            return vec![];
        }
        stm(ar, id).roll = None;
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
        }
        let mut p = vec![Scene { moves: vec![move_event(pos, 0, 5, id)], ..Default::default() }.packet()];
        p.extend(ar.remove_buff(id, 338106, now, false));
        p
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        let (previous, begin, finish) = (f.previous, f.begin, f.finish);
        let span = (finish - begin) as f64;
        let start = point_at(f.start, f.end, (previous - begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - begin) as f64 / span).min(1.0));
        let camp = ar.a(id).camp;
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for a in ar.actors.values() {
            if a.alive() && a.camp != camp && !f.hits.contains(&(a.id, a.generation)) {
                if let Some(h) = ar.actor_contact(start, end, a.id, previous, now, TANK_CONTACT_RADIUS) {
                    contacts.push((h, a.id));
                }
            }
        }
        contacts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let wall = if f.through_walls || f.template == 338311 {
            None
        } else {
            ar.geometry.wall_contact(start, end, 0.0, &[], false)
        };
        let mut packets = Vec::new();
        for (hit, ident) in contacts {
            if wall.map_or(false, |w| hit >= w) {
                break;
            }
            let tg = ar.a(ident).generation;
            f.hits.insert((ident, tg));
            if ar.projectile_blocked(id, ident, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            packets.extend(self.hit(ar, id, &f, ident, now));
            if f.template != 338311 {
                packets.push(blown(f.id));
                return Some(packets);
            }
        }
        if now >= finish || wall.is_some() {
            packets.push(if wall.is_some() { blown(f.id) } else { expired(f.id) });
            return Some(packets);
        }
        f.previous = now;
        ar.q(id, (now + 20).min(finish), Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind != "thach_roll_end" {
            return vec![];
        }
        if st(ar, id).roll != data["roll"].as_u64() {
            return vec![];
        }
        let (_, mut stopped) = prepare_displacement(ar, id, now, false, false);
        stopped.extend(self.interrupt(ar, id, now, false));
        stopped
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0
            || !ar.a(id).alive()
            || st(ar, id).roll.is_some()
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
            || (slot != 10 && ar.blocked(id, "attack", now))
        {
            return vec![];
        }
        if slot != 2 && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        let base = match slot {
            0 => ar.fire_interval(id, now),
            2 => 30000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        let power = ar.combat_stat(id, "iAttack", now);
        if slot == 0 {
            let crit_rate = Dec::ONE.min(ar.attr_bonus(id, &[27], now));
            let critical = ar.rng.random() < to_f64(crit_rate);
            let ratio = if critical { Dec::ONE.max(d(2) + ar.attr_bonus(id, &[31], now)) } else { Dec::ONE };
            let template = if ar.has_buff(id, 338302, now) { 338311 } else { 338100 };
            let lifesteal = ar.attr_bonus(id, &[28], now);
            packets.extend(ar.shoot(
                id,
                template,
                start,
                dest,
                now,
                power * dl("1.5") * ratio,
                Shot {
                    basic: true,
                    power: Some(power),
                    speed_multiplier: 1.5,
                    lifesteal,
                    critical_display: critical,
                    through_walls: template == 338311,
                    ..Default::default()
                },
            ));
            return packets;
        }
        if slot == 1 {
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.serial
            };
            let angle = (dest.1 - start.1).atan2(dest.0 - start.0);
            let ctx = json!({"cast": serial});
            for offset in [-15.0f64, -7.5, 0.0, 7.5, 15.0] {
                let rad = angle + offset.to_radians();
                let aim = (pyround(start.0 + 600.0 * rad.cos()) as f64, pyround(start.1 + 600.0 * rad.sin()) as f64);
                packets.extend(ar.shoot(id, 338201, start, aim, now, power * dl("1.5"), Shot { power: Some(power), context: ctx.clone(), ..Default::default() }));
            }
            return packets;
        }
        if slot == 2 {
            let heal = ar.a(id).max_hp * dl(".25");
            packets.extend(ar.restore_hp(id, heal, now));
            for t in SPACE {
                packets.extend(ar.b(id, t, now, None));
            }
            packets.extend(self.basic_slot(ar, id));
            return packets;
        }
        let (body, stopped) = prepare_displacement(ar, id, now, false, false);
        let body = if !stopped.is_empty() { body } else { start };
        let keys: Vec<(u32, i64)> = ar.active_buffs.keys().copied().collect();
        for (owner, template) in keys {
            if owner != id {
                continue;
            }
            if let Some(row) = buff(template) {
                let eff = row.i("nEffectType");
                if row.s("iAspect") == "-1" && (matches!(eff, 30 | 35 | 36 | 66) || (eff == 201 && row.s("nTypeParam") == "11" && row.dec("fEffectValA") < Dec::ZERO)) {
                    packets.extend(ar.remove_buff(id, template, now, false));
                }
            }
        }
        ar.am(id).cooldowns.insert(1, 0);
        packets.push(self.cooldown(ar, id, 1, false));
        for t in [338103, 338104, 338105, 338106] {
            packets.extend(ar.b(id, t, now, None));
        }
        let dest = point_at(start, dest, 264.0 / dist(start, dest));
        let duration = ar.set_motion(id, body, dest, 720, now, 4, false);
        let m = ar.a(id).motion.unwrap();
        ar.am(id).forced_until = m.3;
        let serial = {
            let s = stm(ar, id);
            s.serial += 1;
            s.roll = Some(s.serial);
            s.serial
        };
        ar.qc(id, now + duration, "thach_roll_end", json!({"roll": serial}));
        packets.extend(stopped);
        packets.push(Scene { moves: vec![move_event(m.1, 720, 4, id)], skills: vec![ar.skill_ev(id, 338101, start, m.1, 0, 0)], ..Default::default() }.packet());
        packets
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::arena::{Arena, Info};
    use super::super::super::geometry::BattleMap;
    use super::super::super::protocol::W;

    fn c503(scene_id: u32, target: u32, slot: u8, x: i16, y: i16) -> Vec<u8> {
        W::default().u32(scene_id).u32(target).u8(slot).i16(x).i16(y).done()
    }

    #[test]
    fn thach_sanh_space_arrows_pierce_walls_while_normal_arrows_stop() {
        let conn = rusqlite::Connection::open("data/bangbang_test.sqlite3").expect("test db");
        let _ = super::super::super::data::init(&conn);
        let geom = BattleMap::load(&conn, 4).expect("map 4");
        // Find a clear pair of positions separated by an inner wall within arrow range.
        let mut pair = None;
        'search: for y in (200..(geom.height as i32 - 200)).step_by(40) {
            for x in (200..(geom.width as i32 - 500)).step_by(40) {
                let p1 = (x as f64, y as f64);
                let p2 = ((x + 300) as f64, y as f64);
                if geom.wall_contact(p1, p1, 36.0, &[], false).is_none()
                    && geom.wall_contact(p2, p2, 36.0, &[], false).is_none()
                    && geom.wall_contact(p1, p2, 0.0, &[], false).is_some()
                {
                    pair = Some((p1, p2));
                    break 'search;
                }
            }
        }
        let (p1, p2) = pair.expect("map 4 should have two open points separated by a wall");

        let mut ar = Arena::new(1, geom, 1000);
        let ts = ar.spawn_actor(
            101,
            Info {
                acct_id: 101,
                name: "ThachSanh".into(),
                tank_id: 10000063,
                tank_level: 5,
                human: true,
                in_room: true,
                ..Default::default()
            },
            1,
            p1,
        );
        let enemy = ar.spawn_actor(
            102,
            Info {
                acct_id: 102,
                name: "Enemy".into(),
                tank_id: 10000001,
                tank_level: 5,
                human: true,
                in_room: true,
                ..Default::default()
            },
            2,
            p2,
        );

        let t0 = 10_000i64;
        let hp_before = ar.a(enemy).hp;

        // 1. Normal basic shot (338100) must stop at the wall and deal 0 damage.
        let _ = ar.handle(ts, 503, &c503(1, 0, 0, p2.0 as i16, p2.1 as i16), t0);
        for dt in (20..=1500).step_by(20) {
            let _ = ar.tick(t0 + dt);
        }
        assert_eq!(ar.a(enemy).hp, hp_before, "normal basic arrow should stop at wall");

        // 2. Activate Space (slot 2 -> buff 338302), then shoot enhanced arrow (338311) through the wall.
        let t1 = t0 + 2000;
        let _ = ar.handle(ts, 503, &c503(1, 0, 2, p1.0 as i16, p1.1 as i16), t1);
        assert!(ar.has_buff(ts, 338302, t1), "Space buff 338302 should be active");
        let _ = ar.handle(ts, 503, &c503(1, 0, 0, p2.0 as i16, p2.1 as i16), t1 + 100);
        for dt in (20..=1600).step_by(20) {
            let _ = ar.tick(t1 + 100 + dt);
        }
        assert!(
            ar.a(enemy).hp < hp_before,
            "Space-enhanced arrow (338311) should pierce walls and damage enemy behind wall"
        );
    }
}
