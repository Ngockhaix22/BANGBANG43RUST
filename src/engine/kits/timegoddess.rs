//! Port of `server/timegoddess_actions.py` (`TimeGoddessActions` + summoned `TimeGuardian`).
//! kit: 10000113 TimeGoddess

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::RowExt;
use super::super::geometry::{dist, point_at, rect_contact, P};
use super::super::melee::piercing_step;
use super::super::num::{dl, ds, Dec, HitResult, School};
use super::super::protocol::{blown, expired, props, Packet, Packets, Scene, W};
use super::hulu::{spawn_summon, summon_info, summon_snapshot, summon_stats, turret, TurretState};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 389100), (1, 389201), (2, 389301), (10, 389401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

fn finished(ar: &Arena) -> bool {
    ar.pk.as_ref().map_or(false, |p| p.finished)
}

/// `clear_line(actor, start, end, now)`.
pub fn clear_line(ar: &Arena, start: P, end: P, now: i64) -> bool {
    let water = ar.water_rects(now);
    ar.geometry.wall_contact(start, end, 0.0, &[], false).is_none() && rect_contact(start, end, water.iter(), 0.0).is_none()
}

#[derive(Default)]
struct State {
    time_combat_until: i64,
}

fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct TimeGoddess;

impl TimeGoddess {
    fn mp_packet(id: u32, mp: i64) -> Packet {
        Scene { mp: vec![W::default().u32(id).i32(mp as i32).done()], ..Default::default() }.packet()
    }

    fn impact(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template == 389201 {
            let mut packets = ar.damage(id, f.raw, now, Dmg { target: Some(target), school: School::Energy, source_generation: Some(f.source_generation), ..Default::default() }).0;
            if finished(ar) {
                return packets;
            }
            packets.extend(ar.b(id, 389202, now, Some(target)));
            packets.extend(ar.b(id, 389203, now, Some(target)));
            return packets;
        }
        let pos = ar.a(target).position_at(now);
        let mut packets = Vec::new();
        for e in ar.enemies(id, true) {
            let ep = ar.a(e).position_at(now);
            if dist(pos, ep) > 144.0 {
                continue;
            }
            let water = ar.water_rects(now);
            if rect_contact(pos, ep, water.iter(), 0.0).is_some() {
                continue;
            }
            let distance = 720f64.min(dist(f.start, ep));
            let factor = dl(".5") + ds(&super::super::num::py_float_str(distance / 1440.0));
            packets.extend(
                ar.damage(id, f.power * factor, now, Dmg { target: Some(e), school: School::Energy, basic: true, ignore_reductions: distance >= 720.0, source_generation: Some(f.source_generation), ..Default::default() })
                    .0,
            );
            if finished(ar) {
                return packets;
            }
        }
        let camp = ar.a(id).camp;
        for a in ar.ids() {
            let ap = ar.a(a).position_at(now);
            if ar.a(a).alive() && ar.a(a).camp == camp && !ar.a(a).info.npc() && dist(pos, ap) <= 144.0 && clear_line(ar, pos, ap, now) {
                if a != id || ar.a(id).generation == f.source_generation {
                    packets.extend(ar.restore_hp(a, f.power, now));
                }
            }
        }
        packets
    }
}

impl Kit for TimeGoddess {
    fn name(&self) -> &'static str {
        "TimeGoddessActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_basic_range(&self, _ar: &Arena, _id: u32, _now: i64) -> Option<f64> {
        Some(720.0)
    }

    fn bot_desired_range(&self, _ar: &Arena, _id: u32, _now: i64) -> Option<f64> {
        Some(500.0)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let mut b = props(slot_id(slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        if !ar.a(id).alive() || ar.in_stasis(id) {
            return Some(vec![]);
        }
        let old = ar.a(id).mp;
        let mp = (old + delta).clamp(0, 100);
        ar.am(id).mp = mp;
        Some(if mp != old { vec![Self::mp_packet(id, mp)] } else { vec![] })
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.am(id).mp = 100;
        stm(ar, id).time_combat_until = now;
        let gen = ar.a(id).generation;
        ar.qc(id, now + 500, "time_energy", json!({"generation": gen}));
        vec![Self::mp_packet(id, 100)]
    }

    fn on_combat(&self, ar: &mut Arena, id: u32, now: i64) {
        stm(ar, id).time_combat_until = now + 4000;
    }

    fn on_damage(&self, ar: &mut Arena, id: u32, _source: u32, hit: &HitResult, now: i64, _school: School, _reflected: bool, _ap: Dec) -> Packets {
        if finished(ar) {
            return vec![];
        }
        if hit.potential > Dec::ZERO {
            self.on_combat(ar, id, now);
        }
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 389100 {
            let span = (f.finish - f.begin) as f64;
            let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
            let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
            let camp = ar.a(id).camp;
            let mut targets = ar.enemies(id, false);
            targets.extend(ar.actors.values().filter(|a| a.id != id && a.alive() && a.camp == camp && !a.info.npc() && !ar.in_stasis(a.id)).map(|a| a.id));
            let mut contacts: Vec<(f64, u32)> = targets.iter().filter_map(|t| ar.actor_contact(start, end, *t, f.previous, now, 24.0).map(|h| (h, *t))).collect();
            contacts.sort_by(|a, b| a.partial_cmp(b).unwrap());
            if let Some(&(_, t)) = contacts.first() {
                if ar.a(t).camp != camp && ar.projectile_blocked(id, t, now) {
                    return Some(vec![expired(f.id)]);
                }
                let mut p = TimeGoddess::impact(ar, id, &f, t, now);
                p.push(blown(f.id));
                return Some(p);
            }
            if now >= f.finish {
                return Some(vec![expired(f.id)]);
            }
            f.previous = now;
            let due = (now + 20).min(f.finish);
            ar.q(id, due, Kind::Flight(Box::new(f)));
            return Some(vec![]);
        }
        if f.template == 389201 {
            return Some(piercing_step(ar, id, f, now, &TimeGoddess::impact, false, 36.0));
        }
        None
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "time_energy" => {
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 500, kind, data.clone());
                if now >= ar.a(id).st::<State>().time_combat_until { self.resource(ar, id, 10, now).unwrap() } else { vec![] }
            }
            "time_reload" => {
                if ar.a(id).alive() && data["generation"].as_u64() == Some(ar.a(id).generation as u64) && data["version"].as_i64() == ar.a(id).buff_versions.get(&389121).copied() {
                    let mut p = ar.remove_buff(id, 389121, now, false);
                    p.extend(self.resource(ar, id, 100, now).unwrap());
                    p
                } else {
                    vec![]
                }
            }
            "time_rewind" => {
                let t = data["target"].as_u64().unwrap_or(0) as u32;
                if !ar.has(t) || !ar.a(t).alive() || ar.in_stasis(t) || data["target_generation"].as_u64() != Some(ar.a(t).generation as u64) || data["version"].as_i64() != ar.a(t).buff_versions.get(&389301).copied() {
                    return vec![];
                }
                let mut packets = ar.remove_buff(t, 389301, now, false);
                packets.extend(ar.remove_buff(t, 389305, now, false));
                let hp = ar.a(t).max_hp.min(ds(data["hp"].as_str().unwrap_or("0")));
                packets.extend(ar.commit_hp(t, hp, now, false));
                packets.extend(ar.b(id, 389302, now, Some(t)));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if finished(ar) {
            return vec![];
        }
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if !ar.geometry.inside(dest) || ((slot == 0 || slot == 1) && start == dest) {
            return vec![];
        }
        if (slot == 2 || slot == 10) && dist(start, dest) > 480.0 {
            return vec![];
        }
        if slot == 0 && ar.a(id).mp < 20 {
            return vec![];
        }
        if slot == 10 {
            let water = ar.water_rects(now);
            if ar.geometry.clamp_tank_position(dest) != dest || ar.geometry.wall_contact(dest, dest, 36.0, &[], false).is_some() || rect_contact(dest, dest, water.iter(), 36.0).is_some() {
                return vec![];
            }
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let cd = if slot == 0 { ar.fire_interval(id, now) } else { ar.skill_cooldown(id, match slot { 1 => 8000, 2 => 30000, _ => 8000 }, Some(slot)) };
        ar.am(id).cooldowns.insert(slot, now + cd);
        self.on_combat(ar, id, now);
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 0 || slot == 1 {
            let raw = power * if slot == 0 { Dec::ONE } else { dl("1.75") };
            packets.extend(ar.shoot(id, slot_id(slot) as i64, start, dest, now, raw, Shot { school: School::Energy, basic: slot == 0, through_walls: true, power: Some(power), ..Default::default() }));
            if slot == 0 {
                packets.extend(self.resource(ar, id, -20, now).unwrap());
                if ar.a(id).mp == 0 {
                    let version = ar.a(id).buff_versions.get(&389121).copied().unwrap_or(0) + 1;
                    let gen = ar.a(id).generation;
                    ar.qc(id, now + 1000, "time_reload", json!({"generation": gen, "version": version}));
                    packets.extend(ar.b(id, 389121, now, None));
                }
            }
            return packets;
        }
        packets.push(Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 0)], ..Default::default() }.packet());
        if slot == 2 {
            let camp = ar.a(id).camp;
            for a in ar.ids() {
                if !ar.has(a) {
                    continue;
                }
                let ap = ar.a(a).position_at(now);
                if !ar.a(a).alive() || ar.a(a).camp != camp || ar.a(a).info.npc() || ar.in_stasis(a) || dist(dest, ap) > 300.0 || !clear_line(ar, dest, ap, now) || !clear_line(ar, start, ap, now) {
                    continue;
                }
                let version = ar.a(a).buff_versions.get(&389301).copied().unwrap_or(0) + 1;
                let (tg, hp) = (ar.a(a).generation, ar.a(a).hp);
                ar.qc(id, now + 2000, "time_rewind", json!({"target": a, "target_generation": tg, "hp": hp.to_string(), "version": version}));
                packets.extend(ar.b(id, 389301, now, Some(a)));
                packets.extend(ar.b(id, 389305, now, Some(a)));
                let tank = ar.a(a).info.tank_id;
                if tank != 10000104 && tank != 10000060 {
                    let k = ar.a(a).kit;
                    if let Some(p) = k.resource(ar, a, 100, now) {
                        packets.extend(p);
                    }
                }
            }
            packets.extend(ar.b(id, 389304, now, None));
            return packets;
        }
        let mut overrides: Vec<(&str, String)> = vec![("iHp", (ar.a(id).max_hp * dl(".5")).to_string())];
        overrides.extend([("iSpeed", "0".to_string()), ("iFireInterv", "1000".into()), ("nFireRange", "0".into())]);
        let stats = summon_stats(ar, id, now, &overrides);
        let gen = ar.a(id).generation;
        let tank = ar.a(id).info.tank_id;
        let info = summon_info(ar, id, 389401, tank, "Thủ Hộ Thời Gian", &[("source_generation", json!(gen))]);
        let ident = ar.new_id(5);
        let camp = ar.a(id).camp;
        spawn_summon(ar, ident, info, camp, dest, &TimeGuardian, stats, true);
        packets.push(summon_snapshot(ar, ident, 389401, 0, now));
        packets.extend(TimeGuardian.on_spawn(ar, ident, now));
        packets
    }
}

pub struct TimeGuardian;

impl Kit for TimeGuardian {
    fn name(&self) -> &'static str {
        "TimeGuardian"
    }
    fn slots(&self) -> &'static [u8] {
        &[]
    }
    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<TurretState>::default()
    }
    fn pinned(&self) -> bool {
        true
    }
    fn no_speed_sync(&self) -> bool {
        true
    }
    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, _now: i64) -> Packets {
        turret::after_commit_hp(ar, id, was_alive)
    }
    fn respawn_override(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Option<Packets> {
        Some(turret::respawn(ar, id, now, generation))
    }
    fn cast(&self, _ar: &mut Arena, _id: u32, _slot: u8, _start: P, _dest: P, _target: u32, _now: i64) -> Packets {
        vec![]
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.qc(id, now + 1000, "time_guardian", json!({}));
        let mut p = ar.b(id, 389402, now, None);
        p.extend(ar.b(id, 389403, now, None));
        p
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, _data: &Value) -> Packets {
        if kind != "time_guardian" || !ar.a(id).alive() {
            return vec![];
        }
        let hp = Dec::ZERO.max(ar.a(id).hp - ar.a(id).max_hp * dl(".08"));
        let mut packets = ar.commit_hp(id, hp, now, false);
        if !ar.a(id).alive() || finished(ar) {
            return packets;
        }
        if !ar.blocked(id, "attack", now) && !ar.skill_sealed(id, 0, now) {
            let pos = ar.a(id).position_at(now);
            let owner = ar.a(id).info.int("owner") as u32;
            let source_generation = ar.a(id).info.int("source_generation") as u32;
            let camp = ar.a(id).camp;
            let heal = ar.a(id).stats.dec("iEgAtk") * dl(".75");
            for a in ar.ids() {
                let ap = ar.a(a).position_at(now);
                if !ar.a(a).alive() || ar.a(a).camp != camp || ar.a(a).info.npc() || dist(pos, ap) > 300.0 || !clear_line(ar, pos, ap, now) {
                    continue;
                }
                if a == owner && ar.a(a).generation != source_generation {
                    continue;
                }
                packets.extend(ar.restore_hp(a, heal, now));
            }
        }
        ar.qc(id, now + 1000, kind, json!({}));
        packets
    }
}
