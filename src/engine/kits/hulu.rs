//! Port of `server/hulu_actions.py` (`HuluActions` + summoned `HuluTurret`).
//! kit: 10000037 Hulu

use super::super::arena::{Actor, Arena, Dmg, Info, Shot};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::num::{ceil_i, dl, ds, quantize, Dec, School};
use super::super::protocol::{blown, props, removed, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 311100), (1, 311201), (2, 311301), (10, 311401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Area {
    id: u32,
    pos: P,
    power: Dec,
    end: i64,
}

#[derive(Default)]
struct State {
    areas: HashMap<u64, Area>,
    serial: u64,
}

pub struct Hulu;

impl Hulu {
    fn area(ar: &mut Arena, id: u32, pos: P, power: Dec, end: i64, now: i64, healing: bool) -> Packets {
        let mut packets = Vec::new();
        let camp = ar.a(id).camp;
        for t in ar.ids() {
            if !(ar.a(t).alive() && ar.a(t).camp == camp && dist(pos, ar.a(t).position_at(now)) <= 264.0) {
                continue;
            }
            if healing {
                packets.extend(ar.restore_hp(t, power * dl(".5"), now));
            }
            let duration = 550.min(end - now);
            if duration > 0 {
                packets.extend(ar.buff(id, 311312, now, Some(t), Some(duration), None, false));
                packets.extend(ar.buff(id, 311313, now, Some(t), Some(duration), None, false));
            }
        }
        packets
    }
}

/// `summon_stats`: the owner's stats with live combat stats and the summon overrides.
pub fn summon_stats(ar: &Arena, owner: u32, now: i64, overrides: &[(&str, String)]) -> HashMap<String, String> {
    let mut stats = ar.a(owner).stats.clone();
    for key in ["iAttack", "iEgAtk", "iArmor", "iEgArmor", "iCentesis", "iEgCtsis"] {
        stats.insert(key.into(), ar.combat_stat(owner, key, now).to_string());
    }
    for (k, v) in overrides {
        stats.insert((*k).into(), v.clone());
    }
    stats
}

/// `HuluTurret.__init__` (TankActions init, then the summon overrides). `turret`: also
/// `last_speed, last_interval = 0, 1000` (HuluTurret / TimeGuardian, not JokerClone).
pub fn spawn_summon(ar: &mut Arena, ident: u32, info: Info, camp: u8, pos: P, kit: &'static dyn Kit, stats: HashMap<String, String>, turret: bool) {
    ar.spawn_actor_kit(ident, info, camp, pos, kit);
    let hp = ds(&stats["iHp"]);
    let a = ar.am(ident);
    a.stats = stats;
    a.hp = hp;
    a.max_hp = hp;
    a.info.extra.insert("hp".into(), json!(ceil_i(hp)));
    a.info.extra.insert("max_hp".into(), json!(ceil_i(hp)));
    a.cooldowns.clear();
    if turret {
        a.last_speed = 0;
        a.last_interval = 1000;
    }
}

/// NPC `Info` of a summon (`dict(acct_id=..., npc_template=..., owner=...)`).
pub fn summon_info(ar: &Arena, owner: u32, npc_template: i64, tank_id: i64, name: &str, extra: &[(&str, Value)]) -> Info {
    let o = &ar.a(owner).info;
    let mut info = Info { acct_id: o.acct_id, name: name.into(), tank_id, tank_level: o.tank_level, human: false, in_room: true, ..Default::default() };
    info.extra.insert("npc_template".into(), json!(npc_template));
    info.extra.insert("owner".into(), json!(owner));
    for (k, v) in extra {
        info.extra.insert((*k).into(), v.clone());
    }
    info
}

/// `snapshot(now)`: S1556 NotifyAddObject for a summon.
pub fn summon_snapshot(ar: &Arena, id: u32, template: u32, shield: i64, now: i64) -> Packet {
    let a = ar.a(id);
    let pos = a.position_at(now);
    let owner = a.info.int("owner") as u32;
    Packet::new(
        1556,
        W::default()
            .u32(ar.scene_id)
            .u32(id)
            .u32(template)
            .i16(pos.0 as i16)
            .i16(pos.1 as i16)
            .i32(ceil_i(a.hp) as i32)
            .u8(a.camp)
            .i32(ceil_i(a.max_hp) as i32)
            .u32(owner)
            .i32(shield as i32)
            .u16(0)
            .done(),
    )
}

#[derive(Default)]
pub struct TurretState {
    pub passive_ready_at: i64,
}

/// Shared `HuluTurret` behaviour (TimeGuardian reuses these).
pub mod turret {
    use super::*;

    pub fn st(ar: &Arena, id: u32) -> &TurretState {
        ar.a(id).st::<TurretState>()
    }
    pub fn stm(ar: &mut Arena, id: u32) -> &mut TurretState {
        ar.am(id).st_mut::<TurretState>()
    }

    pub fn after_commit_hp(ar: &Arena, id: u32, was_alive: bool) -> Packets {
        if was_alive && !ar.a(id).alive() { vec![removed(id)] } else { vec![] }
    }

    pub fn respawn(ar: &mut Arena, id: u32, now: i64, generation: u32) -> Packets {
        if ar.pending_refers(id) {
            ar.q(id, now + 1000, super::super::super::arena::Kind::Respawn(generation));
        } else {
            ar.actors.shift_remove(&id);
        }
        vec![]
    }

    pub fn taunt_attack(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let start = ar.a(id).position_at(now);
        let tp = ar.a(target).position_at(now);
        if !ar.a(id).alive()
            || !ar.a(target).alive()
            || ar.is_untargetable(target)
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, 0, now)
            || now < st(ar, id).passive_ready_at
            || dist(start, tp) > 360.0
            || ar.geometry.wall_contact(start, tp, 0.0, &[], false).is_some()
        {
            return vec![];
        }
        stm(ar, id).passive_ready_at = now + 1000;
        let mut dest = point_at(start, tp, 360.0 / dist(start, tp).max(1.0));
        if let Some(wall) = ar.geometry.wall_contact(start, dest, 0.0, &[], false) {
            dest = point_at(start, dest, (wall - 0.001).max(0.0));
        }
        let dest = (pyround(dest.0) as f64, pyround(dest.1) as f64);
        let ident = ar.new_id(2);
        let mut packets = vec![Scene {
            fires: vec![W::default().u32(ident).u32(id).i16(start.0 as i16).i16(start.1 as i16).i16(dest.0 as i16).i16(dest.1 as i16).i16(32767).u32(311411).done()],
            ..Default::default()
        }
        .packet()];
        let camp = ar.a(id).camp;
        for e in ar.ids() {
            if !ar.has(e) {
                continue;
            }
            if ar.a(e).alive() && ar.a(e).camp != camp && ar.actor_contact(start, dest, e, now, now, 48.0).is_some() {
                let raw = ar.combat_stat(id, "iEgAtk", now) * dl(".5");
                let (damage_packets, _) = ar.damage(id, raw, now, Dmg { target: Some(e), school: School::Energy, basic: true, ..Default::default() });
                packets.extend(damage_packets);
                packets.extend(ar.b(id, 311412, now, Some(e)));
            }
        }
        packets.push(Packet::new(1562, W::default().u32(ident).i16(dest.0 as i16).i16(dest.1 as i16).i16(dest.0 as i16).i16(dest.1 as i16).done()));
        packets.push(blown(ident));
        packets
    }
}

pub struct HuluTurret;

impl Kit for HuluTurret {
    fn name(&self) -> &'static str {
        "HuluTurret"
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
        turret::stm(ar, id).passive_ready_at = now + 1000;
        ar.qc(id, now + 1000, "turret_tick", json!({"tick": 1}));
        ar.qc(id, now + 250, "turret_reveal", json!({}));
        let mut p = ar.b(id, 311421, now, None);
        p.extend(ar.b(id, 311431, now, None));
        p
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "turret_reveal" => {
                if !ar.a(id).alive() {
                    return vec![];
                }
                let mut packets = Vec::new();
                let (me, camp) = (ar.a(id).position_at(now), ar.a(id).camp);
                for t in ar.ids() {
                    if ar.a(t).alive() && ar.a(t).camp != camp && dist(me, ar.a(t).position_at(now)) <= 480.0 {
                        packets.extend(ar.b(id, 311422, now, Some(t)));
                    }
                }
                ar.qc(id, now + 250, kind, json!({}));
                packets
            }
            "turret_tick" => {
                if !ar.a(id).alive() {
                    return vec![];
                }
                let tick = data["tick"].as_i64().unwrap_or(1);
                if tick == 10 {
                    return ar.commit_hp(id, Dec::ZERO, now, false);
                }
                let hp = Dec::ZERO.max(ar.a(id).hp - ar.a(id).max_hp * dl(".02"));
                let mut packets = ar.commit_hp(id, hp, now, false);
                if !ar.a(id).alive() {
                    return packets;
                }
                let (start, camp) = (ar.a(id).position_at(now), ar.a(id).camp);
                let targets: Vec<u32> = ar
                    .actors
                    .values()
                    .filter(|a| a.alive() && a.camp != camp && !ar.is_untargetable(a.id) && dist(start, a.position_at(now)) <= 360.0 && ar.geometry.wall_contact(start, a.position_at(now), 0.0, &[], false).is_none())
                    .map(|a| a.id)
                    .collect();
                if !targets.is_empty() && !ar.blocked(id, "attack", now) && !ar.skill_sealed(id, 0, now) {
                    let target = *targets.iter().min_by(|a, b| (dist(start, ar.a(**a).position_at(now)), **a).partial_cmp(&(dist(start, ar.a(**b).position_at(now)), **b)).unwrap()).unwrap();
                    packets.extend(turret::taunt_attack(ar, id, target, now));
                }
                ar.qc(id, now + 1000, kind, json!({"tick": tick + 1}));
                packets
            }
            _ => vec![],
        }
    }
}

impl Kit for Hulu {
    fn bot_has_active_field_at(&self, ar: &Arena, id: u32, now: i64) -> bool {
        ar.a(id).st::<State>().areas.values().any(|area| area.end > now)
    }

    fn name(&self) -> &'static str {
        "HuluActions"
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
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "hulu_passive", json!({"generation": gen}));
        ar.b(id, 311101, now, None)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "hulu_passive" => {
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 3000, kind, data.clone());
                let (pos, power) = (ar.a(id).position_at(now), ar.combat_stat(id, "iEgAtk", now));
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, 311111, pos, pos, id, 0)], ..Default::default() }.packet()];
                let camp = ar.a(id).camp;
                for t in ar.ids() {
                    if ar.a(t).alive() && ar.a(t).camp == camp && dist(pos, ar.a(t).position_at(now)) <= 360.0 {
                        packets.extend(ar.restore_hp(t, power * dl(".5"), now));
                    }
                }
                packets
            }
            "hulu_convert" => {
                let t = data["target"].as_u64().unwrap_or(0) as u32;
                if !ar.has(t) || !ar.a(t).alive() || data["generation"].as_u64() != Some(ar.a(t).generation as u64) || data["version"].as_i64() != ar.a(t).buff_versions.get(&311201).copied() {
                    return vec![];
                }
                let Some(idx) = ar.a(t).shields.iter().position(|s| s.id == "311201" && s.expires_ms >= now) else { return vec![] };
                let amount = ds(data["amount"].as_str().unwrap_or("0"));
                let remaining = ar.a(t).shields[idx].remaining;
                let converted = remaining.min(amount);
                ar.am(t).shields[idx].remaining = quantize(remaining - converted);
                let mut packets = ar.restore_hp(t, converted, now);
                if converted == remaining {
                    packets.extend(ar.remove_buff(t, 311201, now, false));
                }
                packets.push(ar.shield_packet(t, now));
                packets
            }
            "hulu_area" => {
                let key = data["cast"].as_u64().unwrap_or(0);
                let Some(c) = ar.a(id).st::<State>().areas.get(&key) else { return vec![] };
                let (obj, pos, power, end) = (c.id, c.pos, c.power, c.end);
                let mut packets = Hulu::area(ar, id, pos, power, end, now, true);
                if now < end {
                    ar.qc(id, now + 500, kind, data.clone());
                } else {
                    packets.extend(ar.remove_object(obj, false));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        let camp = ar.a(id).camp;
        if slot == 1 {
            if !ar.has(target) || !ar.a(target).alive() || ar.a(target).camp != camp || dist(start, ar.a(target).position_at(now)) > 480.0 {
                return vec![];
            }
        } else if !ar.geometry.inside(dest) || (slot == 0 && start == dest) {
            return vec![];
        } else if (slot == 2 || slot == 10) && dist(start, dest) > if slot == 2 { 480.0 } else { 336.0 } {
            return vec![];
        }
        if slot == 10 && (ar.geometry.clamp_tank_position(dest) != dest || ar.geometry.wall_contact(dest, dest, 36.0, &[], false).is_some()) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 25000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut p = ar.shoot(id, 311100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() });
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        let (sdest, starget) = if slot == 1 { (ar.a(target).position_at(now), target) } else { (dest, 0) };
        let mut packets = vec![self.cooldown(ar, id, slot, false), Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, sdest, starget, 0)], ..Default::default() }.packet()];
        if slot == 1 {
            let version = ar.a(target).buff_versions.get(&311201).copied().unwrap_or(0) + 1;
            let tg = ar.a(target).generation;
            for i in 1..6 {
                ar.qc(id, now + i * 1200, "hulu_convert", json!({"target": target, "generation": tg, "version": version, "amount": (power * dl(".45")).to_string()}));
            }
            packets.extend(ar.add_shield(target, 311201, power * dl("2.25"), now, Some(id), None));
            if ar.has_buff(target, 311201, now) && ar.a(target).buff_versions.get(&311201) == Some(&version) {
                for b in [311202, 311203, 311204] {
                    packets.extend(ar.b(id, b, now, Some(target)));
                }
            }
        } else if slot == 2 {
            let (ident, packet) = ar.add_object(id, 311301, dest);
            let end = now + 4000;
            let key = {
                let s = ar.am(id).st_mut::<State>();
                s.serial += 1;
                s.areas.insert(s.serial, Area { id: ident, pos: dest, power, end });
                s.serial
            };
            packets.push(packet);
            packets.extend(Hulu::area(ar, id, dest, power, end, now, false));
            ar.qc(id, now + 500, "hulu_area", json!({"cast": key}));
        } else {
            let half = (ar.a(id).max_hp * dl(".5")).to_string();
            let stats = summon_stats(ar, id, now, &[("iHp", half), ("iSpeed", "0".into()), ("iFireInterv", "1000".into()), ("nFireRange", "360".into())]);
            let info = summon_info(ar, id, 20017, 10000037, "Hồ Lô", &[]);
            let ident = ar.new_id(5);
            spawn_summon(ar, ident, info, camp, dest, &HuluTurret, stats, true);
            let shield = ceil_i(ar.a(ident).shields.iter().filter(|s| s.expires_ms > now).map(|s| s.remaining).sum::<Dec>());
            packets.push(summon_snapshot(ar, ident, 20017, shield, now));
            packets.extend(HuluTurret.on_spawn(ar, ident, now));
        }
        packets
    }
}
