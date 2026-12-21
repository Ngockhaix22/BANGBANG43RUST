//! Port of `server/darkknight_actions.py` (ending-based stealth cooldown, five darts and versioned poison).
//! kit: 10000030 DarkKnight

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::{buff, Row, RowExt};
use super::super::geometry::{dist, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, in_cone, piercing_step, prepare_displacement};
use super::super::num::{dl, ds, Dec, HitResult, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 305100), (1, 305201), (2, 305301), (10, 305401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

fn pow_dec(base: Dec, exp: usize) -> Dec {
    let mut r = Dec::ONE;
    for _ in 0..exp {
        r *= base;
    }
    r
}

struct Channel {
    serial: u64,
    vector: P,
    power: Dec,
    pen: Dec,
}

struct Dot {
    serial: u64,
    end: i64,
    count: i64,
    buff_id: i64,
    version: i64,
    pen: Dec,
}

#[derive(Default)]
struct State {
    channel: Option<Channel>,
    poisons: HashMap<(u32, u32), Dot>,
    impact_pen: Option<Dec>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct DarkKnight;

impl DarkKnight {
    fn deal(ar: &mut Arena, id: u32, raw: Dec, target: u32, now: i64, pen: Dec, opt: Dmg) -> Packets {
        stm(ar, id).impact_pen = Some(pen);
        let packets = ar.damage(id, raw, now, Dmg { target: Some(target), ..opt }).0;
        stm(ar, id).impact_pen = None;
        packets
    }

    fn poison(ar: &mut Arena, id: u32, target: u32, now: i64, pen: Dec) -> Packets {
        let row = Row::new(HashMap::from([("nEffectType".into(), "60".into())]));
        if !ar.a(target).alive() || ar.a(target).kit.reject_buff(ar, target, &row, id, now) {
            return vec![];
        }
        let tg = ar.a(target).generation;
        let key = (target, tg);
        let (valid, count) = {
            if let Some(dot) = st(ar, id).poisons.get(&key) {
                let v = dot.end > now && ar.a(target).buff_versions.get(&dot.buff_id).copied() == Some(dot.version);
                (v, if v { (dot.count + 1).min(3) } else { 1 })
            } else {
                (false, 1)
            }
        };
        let mut packets = Vec::new();
        for t in [305100, 305101, 305102] {
            if ar.a(target).buff_sources.get(&t) == Some(&id) {
                packets.extend(ar.remove_buff(target, t, now, false));
            }
        }
        let template = 305099 + count;
        packets.extend(ar.b(id, template, now, Some(target)));
        if !ar.has_buff(target, template, now) {
            return packets;
        }
        let version = ar.a(target).buff_versions.get(&template).copied().unwrap_or(0);
        if !valid {
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.poisons.insert(key, Dot { serial: s.serial, end: now + 3000, count, buff_id: template, version, pen });
                s.serial
            };
            ar.qc(id, now + 1000, "dark_poison", json!({"dot": serial, "target": target, "tg": tg}));
        } else if let Some(dot) = stm(ar, id).poisons.get_mut(&key) {
            dot.end = now + 3000;
            dot.count = count;
            dot.buff_id = template;
            dot.version = version;
            dot.pen = pen;
        }
        packets.extend(ar.b(id, 305112, now, Some(target)));
        packets
    }

    fn dart_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let raw = f.raw * pow_dec(dl(".5"), f.hits.len().saturating_sub(1));
        let pen = ds(f.context["pen"].as_str().unwrap_or("0"));
        let mut packets = Self::deal(ar, id, raw, target, now, pen, Dmg { basic: true, ..Default::default() });
        packets.extend(Self::poison(ar, id, target, now, pen));
        packets
    }
}

impl Kit for DarkKnight {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).channel.is_some()
    }
    fn bot_is_channel(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).channel.is_some()
    }
    fn name(&self) -> &'static str {
        "DarkKnightActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if attrs.contains(&34) {
            if let Some(p) = st(ar, id).impact_pen {
                p
            } else if ar.has_buff(id, 305201, now) {
                dl(".25")
            } else {
                Dec::ZERO
            }
        } else {
            Dec::ZERO
        }
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let raw = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        // While E stealth is active, server stores `i64::MAX` as an ending-based CD sentinel
        // (buff 305204 seals slot 1 with the red lock icon). Send `0` on wire so the client
        // never displays `Number.MAX_SAFE_INTEGER` (9007199...) before the 8s CD begins.
        let wire_end = if raw == i64::MAX { 0u64 } else { raw.max(0) as u64 };
        let mut b = props(slot_id(slot), slot, -1, wire_end, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn untargetable(&self, ar: &Arena, id: u32) -> bool {
        let now = ar.now();
        ar.has_buff(id, 305202, now) && !ar.buff_types(id, now).contains(&32)
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, now: i64, _expired: bool, existed: bool) -> Packets {
        if template == 305202 && existed {
            let mut packets = Vec::new();
            for other in [305201, 305203, 305204, 305205] {
                packets.extend(ar.remove_buff_base(id, other, now, false));
            }
            let cd = ar.skill_cooldown(id, 8000, Some(1));
            ar.am(id).cooldowns.insert(1, now + cd);
            packets.push(self.cooldown(ar, id, 1, false));
            packets
        } else {
            vec![]
        }
    }

    fn on_damage(&self, ar: &mut Arena, id: u32, _source: u32, hit: &HitResult, now: i64, _school: School, _reflected: bool, _attacker_ap: Dec) -> Packets {
        if hit.hp_loss > Dec::ZERO { ar.remove_buff(id, 305202, now, false) } else { vec![] }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).channel.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(305401).done()));
            for t in [305401, 305402, 305403, 305404] {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
        }
        if !ar.a(id).alive() {
            packets.extend(ar.remove_buff(id, 305202, now, false));
        }
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let kind = buff(template).map(|r| r.i("nEffectType")).unwrap_or(0);
        if matches!(kind, 30 | 35 | 66) { self.interrupt(ar, id, now, false) } else { vec![] }
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        if f.template == 305411 {
            return Some(piercing_step(ar, id, f, now, &Self::dart_hit, true, TANK_CONTACT_RADIUS));
        }
        if f.template == 305100 {
            return Some(piercing_step(ar, id, f, now, &Self::dart_hit, false, TANK_CONTACT_RADIUS));
        }
        None
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "dark_poison" => {
                let serial = data["dot"].as_u64().unwrap_or(0);
                let target = data["target"].as_u64().unwrap_or(0) as u32;
                let tg = data["tg"].as_u64().unwrap_or(0) as u32;
                let key = (target, tg);
                let info = st(ar, id).poisons.get(&key).filter(|d| d.serial == serial).map(|d| (d.end, d.count, d.buff_id, d.version, d.pen));
                let Some((end, count, buff_id, version, pen)) = info else { return vec![] };
                let valid = ar.has(target)
                    && ar.a(target).alive()
                    && ar.a(target).generation == tg
                    && ar.a(target).buff_versions.get(&buff_id).copied() == Some(version)
                    && now <= end;
                if !valid {
                    if st(ar, id).poisons.get(&key).map(|d| d.serial) == Some(serial) {
                        stm(ar, id).poisons.remove(&key);
                    }
                    return vec![];
                }
                let raw = ar.a(target).max_hp * dl(".01") * super::super::num::d(count);
                let packets = Self::deal(ar, id, raw, target, now, pen, Dmg { periodic: true, ..Default::default() });
                if now < end {
                    ar.qc(id, now + 1000, kind, data.clone());
                } else {
                    stm(ar, id).poisons.remove(&key);
                }
                packets
            }
            "dark_space_tick" => {
                let target = data["target"].as_u64().unwrap_or(0) as u32;
                let tg = data["tg"].as_u64().unwrap_or(0) as u32;
                let version = data["version"].as_i64().unwrap_or(0);
                let index = data["index"].as_i64().unwrap_or(0);
                if !ar.has(target) || !ar.a(target).alive() || ar.a(target).generation != tg || ar.a(target).buff_versions.get(&305301).copied() != Some(version) {
                    return vec![];
                }
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let pen = ds(data["pen"].as_str().unwrap_or("0"));
                let packets = Self::deal(ar, id, power * dl(".9"), target, now, pen, Dmg { periodic: true, ..Default::default() });
                if index < 5 {
                    let mut next = data.clone();
                    next["index"] = json!(index + 1);
                    ar.qc(id, now + 1000, kind, next);
                }
                packets
            }
            "dark_dart" => {
                let serial = data["cast"].as_u64().unwrap_or(0);
                let index = data["index"].as_i64().unwrap_or(0);
                let ok = st(ar, id).channel.as_ref().map(|c| c.serial) == Some(serial);
                if !ok || !ar.a(id).alive() {
                    return vec![];
                }
                let (vector, power, pen) = {
                    let c = st(ar, id).channel.as_ref().unwrap();
                    (c.vector, c.power, c.pen)
                };
                let pos = ar.a(id).position_at(now);
                let dest = (pos.0 + vector.0, pos.1 + vector.1);
                let packets = ar.shoot(
                    id,
                    305411,
                    pos,
                    dest,
                    now,
                    power,
                    Shot { basic: true, through_walls: true, context: json!({"pen": pen.to_string()}), ..Default::default() },
                );
                if index < 5 {
                    ar.qc(id, now + 200, kind, json!({"cast": serial, "index": index + 1}));
                }
                packets
            }
            "dark_channel_end" => {
                if st(ar, id).channel.as_ref().map(|c| c.serial) == data["cast"].as_u64() {
                    self.interrupt(ar, id, now, false)
                } else {
                    vec![]
                }
            }
            "dark_warning" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let index = data[1].as_i64().unwrap_or(0);
                if ar.a(id).generation != gen || !ar.has_buff(id, 305202, now) {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, 305221, pos, pos, 0, 0)], ..Default::default() }.packet()];
                for t in ar.enemies(id, false) {
                    if dist(ar.a(id).position_at(now), ar.a(t).position_at(now)) <= 480.0 {
                        packets.extend(ar.b(id, 305221, now, Some(t)));
                    }
                }
                if index < 4 {
                    ar.qc(id, now + 1000, kind, json!([gen, index + 1]));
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
        if (st(ar, id).channel.is_some() && matches!(slot, 0 | 2 | 10)) || (matches!(slot, 0 | 2 | 10) && start == dest) {
            return vec![];
        }
        let pen = if ar.has_buff(id, 305201, now) { dl(".25") } else { Dec::ZERO };
        // Dark Knight's E stealth (305202) stays active while firing/casting skills so his
        // 5s stealth + 25% speed + 25% armor-pen window works as described (only map pickup
        // stealth breaks on attack).
        let mut packets = Vec::new();
        let power = ar.combat_stat(id, "iAttack", now);
        if slot == 1 {
            ar.am(id).cooldowns.insert(1, i64::MAX);
            for t in [305201, 305202, 305203, 305204, 305205] {
                packets.extend(ar.b(id, t, now, None));
            }
            let gen = ar.a(id).generation;
            ar.qc(id, now + 1000, "dark_warning", json!([gen, 1]));
        } else {
            let base = match slot {
                0 => ar.fire_interval(id, now),
                2 => 25000,
                _ => 6000,
            };
            let cd = ar.skill_cooldown(id, base, Some(slot));
            ar.am(id).cooldowns.insert(slot, now + cd);
        }
        if slot == 0 {
            packets.extend(ar.shoot(
                id,
                305100,
                start,
                dest,
                now,
                power * dl("1.5"),
                Shot { basic: true, speed_multiplier: 1.5, context: json!({"pen": pen.to_string()}), ..Default::default() },
            ));
        } else if slot == 10 {
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.channel = Some(Channel { serial: s.serial, vector: (dest.0 - start.0, dest.1 - start.1), power, pen });
                s.serial
            };
            for t in [305401, 305402, 305403, 305404] {
                packets.extend(ar.b(id, t, now, None));
            }
            ar.qc(id, now + 50, "dark_dart", json!({"cast": serial, "index": 1}));
            ar.qc(id, now + 1000, "dark_channel_end", json!({"cast": serial}));
        } else if slot == 2 {
            for t in ar.enemies(id, true) {
                if !ar.has(t) {
                    continue;
                }
                let npc = ar.a(t).info.int("npc_template");
                if matches!(npc, 20006 | 20017) || !in_cone(ar.a(t).position_at(now), start, dest, 240.0, 90.0) {
                    continue;
                }
                packets.extend(ar.b(id, 305301, now, Some(t)));
                if !ar.has_buff(t, 305301, now) {
                    continue;
                }
                for b in [305313, 305314] {
                    packets.extend(ar.b(id, b, now, Some(t)));
                }
                let tg = ar.a(t).generation;
                let ver = ar.a(t).buff_versions.get(&305301).copied().unwrap_or(0);
                ar.qc(id, now + 1000, "dark_space_tick", json!({"target": t, "tg": tg, "power": power.to_string(), "pen": pen.to_string(), "version": ver, "index": 1}));
                packets.extend(Self::poison(ar, id, t, now, pen));
            }
            let end = aimed(start, (2.0 * start.0 - dest.0, 2.0 * start.1 - dest.1), 192.0, true);
            let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
            let origin = if !stopped.is_empty() { origin } else { start };
            let duration = ar.set_motion(id, origin, end, 960, now, 4, false);
            ar.am(id).forced_until = now + duration;
            let m1 = ar.a(id).motion.unwrap().1;
            packets.extend(stopped);
            packets.push(Scene { moves: vec![move_event(m1, 960, 4, id)], ..Default::default() }.packet());
        }
        if slot != 0 {
            packets.push(Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 0)], ..Default::default() }.packet());
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::arena::{Arena, Info};
    use super::super::super::geometry::BattleMap;
    use super::super::super::protocol::W;

    fn make_dark_knight_arena() -> (Arena, u32, u32) {
        let conn = rusqlite::Connection::open("data/bangbang_test.sqlite3").expect("test db");
        let _ = super::super::super::data::init(&conn);
        let geom = BattleMap::load(&conn, 4).expect("map 4");
        let mut ar = Arena::new(1, geom, 1000);
        let dk = ar.spawn_actor(
            101,
            Info {
                acct_id: 101,
                name: "DK".into(),
                tank_id: 10000030,
                tank_level: 5,
                human: true,
                in_room: true,
                ..Default::default()
            },
            1,
            (400.0, 400.0),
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
            (650.0, 400.0),
        );
        (ar, dk, enemy)
    }

    fn c503(scene_id: u32, target: u32, slot: u8, x: i16, y: i16) -> Vec<u8> {
        W::default().u32(scene_id).u32(target).u8(slot).i16(x).i16(y).done()
    }

    #[test]
    fn dark_knight_e_stealth_persists_when_shooting_and_hides_sentinel_cd() {
        let (mut ar, dk, _enemy) = make_dark_knight_arena();
        let t0 = 10_000i64;

        // 1. Cast E (slot 1): enters 5s stealth (305202 + 305201..305205) and wire S1572 end == 0 (not i64::MAX)
        let cast_e = ar.handle(dk, 503, &c503(1, 0, 1, 400, 400), t0);
        assert!(ar.has_buff(dk, 305202, t0), "must gain stealth buff 305202");
        assert!(ar.has_buff(dk, 305201, t0), "must gain armor-pen buff 305201");
        assert!(ar.has_buff(dk, 305204, t0), "must gain E-seal buff 305204");
        assert_eq!(ar.a(dk).cooldowns.get(&1).copied(), Some(i64::MAX));

        // Verify wire S1572 for slot 1 encodes end_time == 0 (not i64::MAX -> 9007199...)
        let s1572_e = cast_e
            .iter()
            .find(|p| p.mid == 1572 && p.body.len() >= 19 && p.body[4] == 1)
            .expect("must emit S1572 for slot 1");
        let wire_end = u64::from_le_bytes(s1572_e.body[7..15].try_into().unwrap());
        assert_eq!(wire_end, 0, "ending-based stealth CD must send 0 on wire, not i64::MAX");

        // 2. Shoot basic attack (slot 0) while stealthed -> MUST remain stealthed!
        let t1 = t0 + 500;
        let _ = ar.handle(dk, 503, &c503(1, 0, 0, 650, 400), t1);
        assert!(ar.has_buff(dk, 305202, t1), "shooting basic attack must NOT break Dark Knight E stealth");
        assert!(ar.has_buff(dk, 305201, t1), "25% armor pen buff must remain active while shooting");

        // 3. Cast R (slot 10) while stealthed -> MUST remain stealthed!
        let t2 = t0 + 1200;
        let _ = ar.handle(dk, 503, &c503(1, 0, 10, 650, 400), t2);
        assert!(ar.has_buff(dk, 305202, t2), "casting R must NOT break Dark Knight E stealth");

        // 4. Map stealth pickup (30105) MUST STILL break when shooting!
        let _ = ar.buff(dk, 30105, t2 + 100, None, Some(10_000), None, false);
        assert!(ar.has_buff(dk, 30105, t2 + 100));
        let _ = ar.handle(dk, 503, &c503(1, 0, 0, 650, 400), t2 + 1200);
        assert!(!ar.has_buff(dk, 30105, t2 + 1200), "map stealth pickup 30105 must STILL break on attack");
        assert!(ar.has_buff(dk, 305202, t2 + 1200), "Dark Knight E stealth 305202 still active until 5s expiry");

        // 5. After 5s stealth expires -> buffs removed and 8s cooldown starts cleanly
        let t_end = t0 + 5000;
        let _ = ar.tick(t_end);
        assert!(!ar.has_buff(dk, 305202, t_end), "stealth must expire at 5s");
        assert!(!ar.has_buff(dk, 305204, t_end), "E-seal must clear when stealth ends");
        let cd_end = ar.a(dk).cooldowns.get(&1).copied().unwrap_or(0);
        assert!(cd_end > t_end && cd_end <= t_end + 8000, "real 8s CD must begin after stealth ends, got {}", cd_end - t_end);
    }
}
