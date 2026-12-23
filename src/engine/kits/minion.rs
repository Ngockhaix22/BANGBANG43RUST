//! Port of `server/minion_actions.py` (`MinionActions` + `MinionTurret`).
//! kit: 10000060 Minion

use super::super::arena::{Actor, Arena, Dmg, Shot};
use super::super::bot::{observable, team_visible};
use super::super::geometry::{dist, pyround, rect_contact, P};
use super::super::melee::{in_strip, prepare_displacement};
use super::super::num::{ceil_i, d, dl, ds, quantize, Dec, School};
use super::super::protocol::{props, Packet, Packets, Scene, W};
use super::hulu::{spawn_summon, summon_info, summon_snapshot, summon_stats, turret};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 335100), (1, 335201), (2, 335301), (10, 335401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    dest: P,
    power: Dec,
}

#[derive(Clone)]
struct ComponentItem {
    id: u32,
    pos: P,
    generation: u32,
    end: i64,
}

#[derive(Clone)]
struct DeviceCast {
    prepare: u32,
    visual: u32,
    id: u32,
    pos: P,
    power: Dec,
    generation: u32,
    end: i64,
}

#[derive(Clone)]
struct TurretMark {
    stacks: i64,
    end: i64,
}

struct State {
    serial: u64,
    e_count: i64,
    e_next_charge: i64,
    ready: Option<ReadyCast>,
    components: HashMap<u32, ComponentItem>,
    devices: HashMap<u64, DeviceCast>,
    turret_marks: HashMap<(u32, u32, u32), TurretMark>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            e_count: 2,
            e_next_charge: 0,
            ready: None,
            components: HashMap::new(),
            devices: HashMap::new(),
            turret_marks: HashMap::new(),
        }
    }
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}

fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

fn next_serial(ar: &mut Arena, id: u32) -> u64 {
    let s = stm(ar, id);
    s.serial += 1;
    s.serial
}

pub struct Minion;

impl Minion {
    fn resource_impl(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let old = ar.a(id).mp;
        let new_mp = (old + delta).clamp(0, 100);
        ar.am(id).mp = new_mp;
        if old != new_mp {
            vec![Scene {
                mp: vec![W::default().u32(id).i32(new_mp as i32).done()],
                ..Default::default()
            }
            .packet()]
        } else {
            vec![]
        }
    }

    fn drop_component(ar: &mut Arena, id: u32, pos: P, generation: u32, now: i64) -> Packets {
        let (ident, pkt) = ar.add_object(id, 335101, pos);
        stm(ar, id).components.insert(
            ident,
            ComponentItem {
                id: ident,
                pos,
                generation,
                end: now + 5000,
            },
        );
        ar.qc(id, now + 100, "minion_pickup", json!(ident));
        vec![pkt]
    }

    fn pickup(ar: &mut Arena, id: u32, item: ComponentItem, now: i64) -> Packets {
        stm(ar, id).components.remove(&item.id);
        let mut packets = ar.remove_object(item.id, false);
        packets.extend(Self::resource_impl(ar, id, 10));
        for slot in [2u8, 10u8] {
            let cur = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
            ar.am(id).cooldowns.insert(slot, now.max(cur - 4000));
            packets.push(Minion.cooldown(ar, id, slot, false));
        }
        if st(ar, id).e_next_charge != 0 {
            let s = stm(ar, id);
            s.e_next_charge = now.max(s.e_next_charge - 4000);
        }
        packets.extend(ar.update(id, now));
        packets.push(Minion.cooldown(ar, id, 1, false));
        let power = ar.combat_stat(id, "iAttack", now);
        packets.extend(ar.add_shield(id, 335103, power, now, None, None));
        if ar.has_buff(id, 335103, now) {
            let gen = ar.a(id).generation;
            let ver = ar.a(id).buff_versions.get(&335103).copied().unwrap_or(0);
            let amt = (power * dl(".1")).to_string();
            for i in 1..=4 {
                ar.qc(id, now + i * 1000, "minion_shield", json!([gen, ver, amt]));
            }
        }
        packets
    }

    fn device_area(ar: &mut Arena, id: u32, cast: &DeviceCast, now: i64) -> Packets {
        let mut packets = Vec::new();
        for target in ar.enemies(id, true) {
            let distance = dist(cast.pos, ar.a(target).position_at(now));
            if distance <= 240.0 {
                for template in [335311, 335312] {
                    packets.extend(ar.b(id, template, now, Some(target)));
                }
            }
            if (240.0..=264.0).contains(&distance) {
                for template in [335313, 335314] {
                    packets.extend(ar.b(id, template, now, Some(target)));
                }
            }
        }
        if ar.a(id).alive()
            && ar.a(id).generation == cast.generation
            && dist(cast.pos, ar.a(id).position_at(now)) <= 264.0
        {
            packets.extend(ar.b(id, 335315, now, None));
        }
        packets
    }
}

impl Kit for Minion {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn name(&self) -> &'static str {
        "MinionActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1)
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_impl(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let body = props(
            slot_id(slot),
            slot,
            if slot == 1 { s.e_count as i8 } else { -1 },
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64,
            if slot == 1 { s.e_next_charge.max(0) as u64 } else { 0 },
        );
        Packet::new(1572, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.am(id).mp = 100;
        stm(ar, id).ready = None;
        let gen = ar.a(id).generation;
        ar.qc(id, now + 1000, "minion_energy", json!(gen));
        vec![
            Scene {
                mp: vec![W::default().u32(id).i32(100).done()],
                ..Default::default()
            }
            .packet(),
            self.cooldown(ar, id, 1, false),
        ]
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if stm(ar, id).ready.take().is_none() {
            return vec![];
        }
        let cd = ar.skill_cooldown(id, 3000, Some(10));
        ar.am(id).cooldowns.insert(10, now + cd);
        let mut packets = vec![
            Packet::new(1583, W::default().u32(id).u32(335401).done()),
            self.cooldown(ar, id, 10, false),
        ];
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        stm(ar, id).turret_marks.retain(|_, v| v.end > now);
        if st(ar, id).ready.is_some()
            && (ar.blocked_base(id, "attack", now) || ar.skill_sealed(id, 10, now))
        {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let add = ar.skill_cooldown(id, 6000, None);
            let s = stm(ar, id);
            s.e_count = (s.e_count + 1).min(2);
            s.e_next_charge = if s.e_count < 2 {
                s.e_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets
    }

    fn before_damage_raw(
        &self,
        ar: &Arena,
        id: u32,
        mut raw: Dec,
        target: u32,
        basic: bool,
        now: i64,
    ) -> Dec {
        if basic
            && ar.has_buff(target, 335311, now)
            && ar.a(target).buff_sources.get(&335311).copied() == Some(id)
        {
            raw *= dl("1.25");
        }
        raw
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "minion_energy" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                ar.qc(id, now + 1000, "minion_energy", json!(gen));
                Self::resource_impl(ar, id, 5)
            }
            "minion_laser" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                if ar.blocked_base(id, "attack", now) || ar.skill_sealed(id, 10, now) {
                    return self.interrupt(ar, id, now, false);
                }
                stm(ar, id).ready = None;
                let start = ar.a(id).position_at(now);
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 335401, start, cast.dest, 0, 0)],
                    ..Default::default()
                }
                .packet()];
                packets.extend(ar.sync_speed(id, now));
                for target in ar.enemies(id, true) {
                    if in_strip(ar.a(target).position_at(now), start, cast.dest, 600.0, 96.0) {
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl("1.99"),
                            now,
                            Dmg {
                                target: Some(target),
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        packets.extend(ar.b(id, 335402, now, Some(target)));
                    }
                }
                packets
            }
            "minion_pickup" => {
                let ident = data.as_u64().unwrap_or(0) as u32;
                let Some(item) = st(ar, id).components.get(&ident).cloned() else {
                    return vec![];
                };
                if now >= item.end {
                    stm(ar, id).components.remove(&ident);
                    return ar.remove_object(ident, false);
                }
                if ar.a(id).alive()
                    && ar.a(id).generation == item.generation
                    && dist(ar.a(id).position_at(now), item.pos) <= 72.0
                {
                    return Self::pickup(ar, id, item, now);
                }
                ar.qc(id, (now + 100).min(item.end), "minion_pickup", json!(ident));
                vec![]
            }
            "minion_shield" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let ver = data[1].as_i64().unwrap_or(0);
                let amt = ds(data[2].as_str().unwrap_or("0"));
                if !ar.a(id).alive()
                    || ar.a(id).generation != gen
                    || ar.a(id).buff_versions.get(&335103).copied() != Some(ver)
                {
                    return vec![];
                }
                let mut changed = false;
                for s in &mut ar.am(id).shields {
                    if s.id == "335103" {
                        s.remaining = quantize(Dec::ZERO.max(s.remaining - amt));
                        changed = true;
                        break;
                    }
                }
                if changed {
                    vec![ar.shield_packet(id, now)]
                } else {
                    vec![]
                }
            }
            "minion_device_start" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).devices.get(&serial).cloned() else {
                    return vec![];
                };
                let mut packets = ar.remove_object(cast.prepare, false);
                for target in ar.enemies(id, true) {
                    if dist(cast.pos, ar.a(target).position_at(now)) <= 240.0 {
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl("3.98"),
                            now,
                            Dmg {
                                target: Some(target),
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                    }
                }
                let ident = ar.new_id(5);
                let buff_id = ar.new_id(6);
                let camp = ar.a(id).camp;
                let body = W::default()
                    .u32(ident)
                    .u32(20007)
                    .i16(pyround(cast.pos.0) as i16)
                    .i16(pyround(cast.pos.1) as i16)
                    .i32(1)
                    .u8(camp)
                    .i32(1)
                    .u32(id)
                    .i32(0)
                    .u16(1)
                    .u32(335321)
                    .u32(buff_id)
                    .u8(1)
                    .u32(3000)
                    .done();
                let hex_body: String = body.iter().map(|b| format!("{b:02x}")).collect();
                ar.objects.insert(ident, hex_body);
                cast.id = ident;
                cast.end = now + 3000;
                stm(ar, id).devices.insert(serial, cast.clone());
                packets.push(Packet::new(
                    1556,
                    W::default().u32(ar.scene_id).bytes(&body).done(),
                ));
                packets.extend(Self::device_area(ar, id, &cast, now));
                ar.qc(id, now + 100, "minion_device_tick", json!(serial));
                packets
            }
            "minion_device_tick" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).devices.get(&serial).cloned() else {
                    return vec![];
                };
                if now >= cast.end {
                    stm(ar, id).devices.remove(&serial);
                    let mut packets = ar.remove_object(cast.id, true);
                    packets.extend(ar.remove_object(cast.visual, false));
                    packets.extend(Self::drop_component(ar, id, cast.pos, cast.generation, now));
                    return packets;
                }
                ar.qc(id, now + 100, "minion_device_tick", json!(serial));
                Self::device_area(ar, id, &cast, now)
            }
            _ => vec![],
        }
    }

    fn cast(
        &self,
        ar: &mut Arena,
        id: u32,
        slot: u8,
        start: P,
        dest: P,
        _target_id: u32,
        now: i64,
    ) -> Packets {
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if (slot == 0 || slot == 10) && start == dest {
            return vec![];
        }
        if (slot == 1 || slot == 2)
            && (!ar.geometry.inside(dest) || dist(start, dest) > if slot == 1 { 480.0 } else { 600.0 })
        {
            return vec![];
        }
        if slot == 1 {
            let water = ar.water_rects(now);
            if st(ar, id).e_count < 1
                || ar.a(id).mp < 30
                || ar.geometry.clamp_tank_position(dest) != dest
                || ar.geometry.wall_contact(dest, dest, 36.0, &[], false).is_some()
                || rect_contact(dest, dest, water.iter(), 36.0).is_some()
            {
                return vec![];
            }
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 1000,
            2 => 25000,
            10 => 8000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut packets = ar.shoot(
                id,
                335100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Physical,
                    basic: true,
                    ..Default::default()
                },
            );
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 10 {
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let pos = if !stopped.is_empty() { body } else { start };
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
            }
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                dest,
                power,
            });
            ar.qc(id, now + 600, "minion_laser", json!(serial));
            let mut packets = vec![
                Scene {
                    skills: vec![ar.skill_ev(id, 335401, start, dest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
                self.cooldown(ar, id, 10, false),
            ];
            packets.extend(ar.sync_speed(id, now));
            packets.extend(stopped);
            return packets;
        }
        let mut packets = vec![Scene {
            skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 0)],
            ..Default::default()
        }
        .packet()];
        if slot == 1 {
            let charge_cd = ar.skill_cooldown(id, 6000, None);
            {
                let s = stm(ar, id);
                s.e_count -= 1;
                if s.e_next_charge == 0 {
                    s.e_next_charge = now + charge_cd;
                }
            }
            packets.extend(Self::resource_impl(ar, id, -30));
            let hp = (ar.a(id).max_hp * dl(".6")).to_string();
            let stats = summon_stats(
                ar,
                id,
                now,
                &[
                    ("iHp", hp),
                    ("iSpeed", "0".into()),
                    ("iFireInterv", "1000".into()),
                    ("nFireRange", "480".into()),
                ],
            );
            let gen = ar.a(id).generation;
            let info = summon_info(
                ar,
                id,
                20006,
                10000060,
                "Minion",
                &[("owner_generation", json!(gen))],
            );
            let ident = ar.new_id(5);
            let camp = ar.a(id).camp;
            spawn_summon(ar, ident, info, camp, dest, &MinionTurret, stats, true);
            let shield = ceil_i(
                ar.a(ident)
                    .shields
                    .iter()
                    .filter(|s| s.expires_ms > now)
                    .map(|s| s.remaining)
                    .sum::<Dec>(),
            );
            packets.push(summon_snapshot(ar, ident, 20006, shield, now));
            packets.extend(MinionTurret.on_spawn(ar, ident, now));
        } else {
            let (prepare, p) = ar.add_object(id, 335301, dest);
            let (visual, v) = ar.add_object(id, 335304, dest);
            packets.push(p);
            packets.push(v);
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).devices.insert(
                serial,
                DeviceCast {
                    prepare,
                    visual,
                    id: 0,
                    pos: dest,
                    power,
                    generation: gen,
                    end: 0,
                },
            );
            ar.qc(id, now + 1000, "minion_device_start", json!(serial));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}

#[derive(Default)]
struct MinionTurretState {
    passive_ready_at: i64,
    component_dropped: bool,
}

pub struct MinionTurret;

impl MinionTurret {
    fn taunt_attack(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let start = ar.a(id).position_at(now);
        let dest = ar.a(target).position_at(now);
        let ready_at = ar.a(id).st::<MinionTurretState>().passive_ready_at;
        let water = ar.water_rects(now);
        if !ar.a(id).alive()
            || !ar.a(target).alive()
            || ar.is_untargetable(target)
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, 0, now)
            || now < ready_at
            || dist(start, dest) > 480.0
            || ar.geometry.wall_contact(start, dest, 0.0, &[], true).is_some()
            || rect_contact(start, dest, water.iter(), 0.0).is_some()
        {
            return vec![];
        }
        ar.am(id).st_mut::<MinionTurretState>().passive_ready_at = now + 1000;
        let raw = ar.combat_stat(id, "iAttack", now) * dl(".5");
        ar.shoot(
            id,
            335211,
            start,
            dest,
            now,
            raw,
            Shot {
                school: School::Physical,
                basic: true,
                target: Some(target),
                ..Default::default()
            },
        )
    }
}

impl Kit for MinionTurret {
    fn name(&self) -> &'static str {
        "MinionTurret"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(MinionTurretState::default())
    }

    fn pinned(&self) -> bool {
        true
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn slots(&self) -> &'static [u8] {
        &[]
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let ts = ar.am(id).st_mut::<MinionTurretState>();
            ts.passive_ready_at = now + 1000;
            ts.component_dropped = false;
        }
        ar.qc(id, now + 1000, "minion_turret_tick", json!(1));
        ar.b(id, 335221, now, None)
    }

    fn respawn_override(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Option<Packets> {
        Some(turret::respawn(ar, id, now, generation))
    }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, now: i64) -> Packets {
        let mut packets = turret::after_commit_hp(ar, id, was_alive);
        let should_drop = was_alive
            && !ar.a(id).alive()
            && !ar.a(id).st::<MinionTurretState>().component_dropped;
        if should_drop {
            ar.am(id).st_mut::<MinionTurretState>().component_dropped = true;
            let owner = ar.a(id).info.int("owner") as u32;
            let owner_gen = ar.a(id).info.int("owner_generation") as u32;
            if ar.actors.contains_key(&owner) && ar.a(owner).info.tank_id == 10000060 {
                let pos = ar.a(id).position_at(now);
                packets.extend(Minion::drop_component(ar, owner, pos, owner_gen, now));
            }
        }
        packets
    }

    fn before_damage_raw(
        &self,
        ar: &Arena,
        id: u32,
        mut raw: Dec,
        target: u32,
        basic: bool,
        now: i64,
    ) -> Dec {
        let owner = ar.a(id).info.int("owner") as u32;
        if basic && ar.actors.contains_key(&owner) && ar.a(owner).info.tank_id == 10000060 {
            let owner_gen = ar.a(id).info.int("owner_generation") as u32;
            let key = (owner_gen, target, ar.a(target).generation);
            let stacks = st(ar, owner)
                .turret_marks
                .get(&key)
                .filter(|m| m.end > now)
                .map_or(0, |m| m.stacks);
            raw *= Dec::ONE + dl(".025") * d(stacks);
            if ar.has_buff(target, 335312, now)
                && ar.a(target).buff_sources.get(&335312).copied() == Some(owner)
            {
                raw *= dl("1.25");
            }
        }
        raw
    }

    fn after_damage_dealt(
        &self,
        ar: &mut Arena,
        id: u32,
        target: u32,
        _lost: bool,
        _killed: bool,
        basic: bool,
        now: i64,
    ) -> Packets {
        let owner = ar.a(id).info.int("owner") as u32;
        if basic
            && ar.a(target).alive()
            && ar.actors.contains_key(&owner)
            && ar.a(owner).info.tank_id == 10000060
        {
            let owner_gen = ar.a(id).info.int("owner_generation") as u32;
            let key = (owner_gen, target, ar.a(target).generation);
            let prev = st(ar, owner)
                .turret_marks
                .get(&key)
                .filter(|m| m.end > now)
                .map_or(0, |m| m.stacks);
            let next_stacks = (prev + 1).min(40);
            stm(ar, owner).turret_marks.insert(
                key,
                TurretMark {
                    stacks: next_stacks,
                    end: now + 1500,
                },
            );
            return ar.buff(id, 335212, now, Some(target), None, Some(next_stacks), false);
        }
        vec![]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "minion_turret_tick" {
            if !ar.a(id).alive() {
                return vec![];
            }
            let tick = data.as_i64().unwrap_or(1);
            let new_hp = if tick >= 20 {
                Dec::ZERO
            } else {
                Dec::ZERO.max(ar.a(id).hp - ar.a(id).max_hp * dl(".05"))
            };
            let mut packets = ar.commit_hp(id, new_hp, now, false);
            if !ar.a(id).alive() {
                return packets;
            }
            let start = ar.a(id).position_at(now);
            let water = ar.water_rects(now);
            let mut candidates: Vec<u32> = ar
                .enemies(id, false)
                .into_iter()
                .filter(|&t| {
                    let tp = ar.a(t).position_at(now);
                    dist(start, tp) <= 480.0
                        && (observable(ar, id, t, now) || team_visible(ar, id, t, now))
                        && ar.geometry.wall_contact(start, tp, 0.0, &[], true).is_none()
                        && rect_contact(start, tp, water.iter(), 0.0).is_none()
                })
                .collect();
            if !candidates.is_empty()
                && !ar.blocked(id, "attack", now)
                && !ar.skill_sealed(id, 0, now)
            {
                candidates.sort_by(|&a, &b| {
                    dist(start, ar.a(a).position_at(now))
                        .total_cmp(&dist(start, ar.a(b).position_at(now)))
                        .then_with(|| a.cmp(&b))
                });
                packets.extend(Self::taunt_attack(ar, id, candidates[0], now));
            }
            ar.qc(id, now + 1000, "minion_turret_tick", json!(tick + 1));
            return packets;
        }
        vec![]
    }

    fn cast(
        &self,
        _ar: &mut Arena,
        _id: u32,
        _slot: u8,
        _start: P,
        _dest: P,
        _target: u32,
        _now: i64,
    ) -> Packets {
        vec![]
    }
}
