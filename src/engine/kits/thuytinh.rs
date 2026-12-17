//! Port of `server/thuytinh_actions.py`.
//! kit: 10000079 ThuyTinh

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot, WaterReclip};
use super::super::data::Row;
use super::super::geometry::{dist, pyround, rect_contact, Rect, P};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec, School};
use super::super::protocol::{blown, move_event, Packet, Packets, Scene, W};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;

const SLOTS: [(u8, u32); 4] = [(0, 353100), (1, 353201), (2, 353301), (10, 353101)];
const MARKS: [i64; 4] = [353200, 353201, 353202, 353204];
const ICE: [i64; 4] = [353121, 353122, 353123, 353125];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct IceCast {
    serial: u64,
    generation: u32,
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    dest: P,
    power: Dec,
}

#[derive(Clone)]
struct WallState {
    serial: u64,
    blocks: Vec<(u32, P)>,
    prop: u32,
}

#[derive(Clone)]
struct AreaCast {
    id: u32,
    pos: P,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    serial: u64,
    ice: Option<IceCast>,
    ready: Option<ReadyCast>,
    water_wall: Option<WallState>,
    passive_ready_at: i64,
    areas: HashMap<u64, AreaCast>,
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

pub struct ThuyTinh;

impl ThuyTinh {
    fn end_ice(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if stm(ar, id).ice.take().is_none() {
            return vec![];
        }
        let mut packets = Vec::new();
        for t in ICE {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.extend(ar.b(id, 353131, now, None));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn mark(ar: &mut Arena, id: u32, target: u32, now: i64, count: usize) -> Packets {
        let fake: Row = Arc::new(HashMap::from([("nEffectType".into(), "201".into())]));
        if !ar.a(target).alive()
            || ar.has_buff(target, 353403, now)
            || ar.a(target).kit.reject_buff(ar, target, &fake, id, now)
        {
            return vec![];
        }
        let mut stage = 0usize;
        for (i, &t) in MARKS.iter().enumerate() {
            if ar.has_buff(target, t, now) {
                stage = stage.max(i + 1);
            }
        }
        let mut packets = Vec::new();
        for &t in &MARKS {
            if ar.has_buff(target, t, now) {
                packets.extend(ar.remove_buff(target, t, now, false));
            }
        }
        if stage + count < 5 {
            packets.extend(ar.b(id, MARKS[stage + count - 1], now, Some(target)));
            return packets;
        }
        for t in [353401, 353403, 353205] {
            packets.extend(ar.b(id, t, now, Some(target)));
        }
        packets
    }

    fn remove_wall(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(wall) = stm(ar, id).water_wall.take() else {
            return vec![];
        };
        let mut packets = Vec::new();
        for (ident, _) in wall.blocks {
            packets.extend(ar.remove_object(ident, true));
        }
        packets.extend(ar.remove_object(wall.prop, false));
        packets.extend(ar.remove_buff(id, 353501, now, false));
        packets.push(ThuyTinh.cooldown(ar, id, 1, true));
        packets.push(ThuyTinh.cooldown(ar, id, 1, false));
        packets
    }

    fn create_wall(ar: &mut Arena, id: u32, start: P, center: P, power: Dec, now: i64) -> Packets {
        let length = dist(start, center);
        let normal = ((center.0 - start.0) / length, (center.1 - start.1) / length);
        let axis = (-normal.1, normal.0);
        let mut packets = Vec::new();
        let my_camp = ar.a(id).camp;
        for tid in ar.ids() {
            let pos = ar.a(tid).position_at(now);
            let offset = (pos.0 - center.0, pos.1 - center.1);
            let along = (offset.0 * axis.0 + offset.1 * axis.1).abs();
            let perp = (offset.0 * normal.0 + offset.1 * normal.1).abs();
            if ar.a(tid).alive() && ar.a(tid).camp != my_camp && along <= 108.0 && perp <= 36.0 {
                let (dp, _) = ar.damage(
                    id,
                    power * dl("2.21"),
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        ..Default::default()
                    },
                );
                packets.extend(dp);
                if ar.pk.as_ref().map_or(false, |pk| pk.finished) {
                    return packets;
                }
                packets.extend(Self::mark(ar, id, tid, now, 2));
            }
        }
        let mut planned: Vec<(P, Rect)> = Vec::new();
        for index in -4..=4 {
            let p = (
                pyround(center.0 + axis.0 * (index * 72) as f64) as f64,
                pyround(center.1 + axis.1 * (index * 72) as f64) as f64,
            );
            if ar.geometry.clamp_tank_position(p) == p {
                planned.push((p, (p.0 - 36.0, p.1 - 36.0, p.0 + 36.0, p.1 + 36.0)));
            }
        }
        let planned_rects: Vec<Rect> = planned.iter().map(|&(_, r)| r).collect();
        let (prop_id, pkt) = ar.add_object(id, 353205, center);
        let wserial = next_serial(ar, id);
        stm(ar, id).water_wall = Some(WallState {
            serial: wserial,
            blocks: Vec::new(),
            prop: prop_id,
        });
        packets.push(pkt);
        for (pos, rect) in planned {
            let mut pushes: Option<IndexMap<u32, P>> = Some(IndexMap::new());
            for tid in ar.ids() {
                let current = ar.a(tid).position_at(now);
                if !ar.a(tid).alive()
                    || rect_contact(current, current, &[rect], 36.0 - 0.001).is_none()
                {
                    continue;
                }
                if ar.a(tid).info.npc() {
                    pushes = None;
                    break;
                }
                let pmap = pushes.as_ref().unwrap();
                let occupied: Vec<P> = ar
                    .ids()
                    .into_iter()
                    .filter(|&aid| ar.a(aid).alive() && aid != tid)
                    .map(|aid| pmap.get(&aid).copied().unwrap_or_else(|| ar.a(aid).position_at(now)))
                    .collect();
                let Some(dest) = ar.free_position(current, now, &planned_rects, &occupied) else {
                    pushes = None;
                    break;
                };
                pushes.as_mut().unwrap().insert(tid, dest);
            }
            let Some(pushes) = pushes else {
                continue;
            };
            for (owner, dest) in pushes {
                let tk = ar.a(owner).kit;
                packets.extend(tk.interrupt(ar, owner, now, false));
                {
                    let a = ar.am(owner);
                    a.position = dest;
                    a.motion = None;
                    a.forced_until = now;
                }
                packets.push(
                    Scene {
                        moves: vec![move_event(dest, 0, 5, owner)],
                        ..Default::default()
                    }
                    .packet(),
                );
            }
            let block = ar.new_id(3);
            let body = W::default()
                .u32(block)
                .u32(353201)
                .i16(pyround(pos.0) as i16)
                .i16(pyround(pos.1) as i16)
                .i32(-1)
                .u8(my_camp)
                .i32(-1)
                .u32(id)
                .i32(0)
                .u16(0)
                .done();
            let hex_body: String = body.iter().map(|b| format!("{b:02x}")).collect();
            ar.objects.insert(block, hex_body);
            if let Some(w) = stm(ar, id).water_wall.as_mut() {
                w.blocks.push((block, pos));
            }
            packets.push(Packet::new(
                1556,
                W::default().u32(ar.scene_id).bytes(&body).done(),
            ));
        }
        // Clip movements already under way when the obstacle appeared.
        for tid in ar.ids() {
            let Some(old_motion) = ar.a(tid).motion else {
                continue;
            };
            if !ar.a(tid).alive() || old_motion.3 <= now {
                continue;
            }
            let origin = ar.a(tid).position_at(now);
            let dest = old_motion.1;
            let water = ar.water_rects(now);
            if ar.a(tid).motion_kind == 0
                && ar.a(tid).forced_until <= now
                && rect_contact(origin, dest, water.iter(), 36.0 - 0.001).is_none()
            {
                continue;
            }
            let clipped0 = ar.clip_motion(origin, dest, now, false);
            if clipped0 != dest {
                let tgen = ar.a(tid).generation;
                let origin_motion = match &ar.a(tid).ext.water_motion_reclip {
                    Some(rec) if rec.generation == tgen && rec.motion == old_motion => {
                        rec.origin_motion.or(Some(rec.motion))
                    }
                    _ => Some(old_motion),
                };
                let speed =
                    1i64.max(pyround(dist(origin, dest) * 1000.0 / (old_motion.3 - now) as f64));
                let kind = ar.a(tid).motion_kind;
                let (origin2, stopped) = prepare_displacement(ar, tid, now, false, false);
                packets.extend(stopped);
                let clipped = ar.clip_motion(origin2, dest, now, false);
                let duration = ar.set_motion(tid, origin2, clipped, speed, now, kind, false);
                let prev_forced = ar.a(tid).forced_until;
                ar.am(tid).forced_until = prev_forced.min(now + duration);
                if kind == 1 {
                    if let Some(new_m) = ar.a(tid).motion {
                        ar.am(tid).ext.water_motion_reclip = Some(WaterReclip {
                            generation: tgen,
                            motion: new_m,
                            origin_motion,
                        });
                    }
                }
                packets.push(
                    Scene {
                        moves: vec![move_event(clipped, speed, kind, tid)],
                        ..Default::default()
                    }
                    .packet(),
                );
            }
        }
        ar.qc(id, now + 4000, "thuy_wall_end", json!(wserial));
        packets.extend(ar.b(id, 353501, now, None));
        packets.push(ThuyTinh.cooldown(ar, id, 1, true));
        packets
    }
}

impl Kit for ThuyTinh {
    fn name(&self) -> &'static str {
        "ThuyTinhActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn water_rects(&self, ar: &Arena, id: u32, _now: i64) -> Vec<Rect> {
        match st(ar, id).water_wall.as_ref() {
            Some(w) => w
                .blocks
                .iter()
                .map(|&(_, p)| (p.0 - 36.0, p.1 - 36.0, p.0 + 36.0, p.1 + 36.0))
                .collect(),
            None => vec![],
        }
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let cancel =
            slot == 1 && st(ar, id).water_wall.is_some() && ar.has_buff(id, 353501, ar.clock());
        let skill = if cancel { 353501 } else { slot_id(slot) };
        let end = if cancel {
            0
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0)
        };
        ar.cooldown_packet(id, skill, slot, end, changed)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.b(id, 353111, now, None);
        packets.push(self.cooldown(ar, id, 1, true));
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.ice.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).ice.is_some()
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        st(ar, id).ice.is_some() && ar.a(source).camp != ar.a(id).camp
    }

    fn commit_hp_override(
        &self,
        ar: &mut Arena,
        id: u32,
        hp: Dec,
        now: i64,
        critical: bool,
    ) -> Option<Packets> {
        if ar.a(id).hp > Dec::ZERO
            && hp == Dec::ZERO
            && st(ar, id).ice.is_none()
            && now >= st(ar, id).passive_ready_at
        {
            let mut packets = self.interrupt(ar, id, now, false);
            packets.extend(ar.cleanse(id, now));
            stm(ar, id).passive_ready_at = now + 15000;
            packets.extend(ar.commit_hp_base(id, Dec::ONE, now, critical));
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ice = Some(IceCast {
                serial,
                generation: gen,
            });
            for index in 1..=4 {
                ar.qc(id, now + index * 500, "thuy_ice", json!([serial, index]));
            }
            for t in ICE {
                packets.extend(ar.buff(id, t, now, None, Some(2000), None, false));
            }
            packets.extend(ar.buff(id, 353124, now, None, Some(15000), None, false));
            packets.extend(ar.sync_speed(id, now));
            return Some(packets);
        }
        None
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(353301).done()));
        }
        if !ar.a(id).alive() {
            packets.extend(Self::end_ice(ar, id, now));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 2, now) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template == 353100 {
            Self::mark(ar, id, target, now, 1)
        } else {
            vec![]
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 353100 {
            return None;
        }
        if now < f.finish {
            f.previous = now;
            ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
            return Some(vec![]);
        }
        let (ident, pkt) = ar.add_object(id, 353301, f.end);
        let aserial = next_serial(ar, id);
        stm(ar, id).areas.insert(
            aserial,
            AreaCast {
                id: ident,
                pos: f.end,
                power: f.power,
                generation: f.source_generation,
            },
        );
        ar.qc(id, now + 500, "thuy_area", json!([aserial, 1]));
        Some(vec![blown(f.id), pkt])
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "thuy_ice" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).ice.clone() else {
                    return vec![];
                };
                if cast.serial != serial
                    || !ar.a(id).alive()
                    || ar.a(id).generation != cast.generation
                {
                    return vec![];
                }
                let heal = ar.a(id).max_hp * dl(".0375");
                let mut packets = ar.restore_hp(id, heal, now);
                if index == 4 {
                    packets.extend(Self::end_ice(ar, id, now));
                }
                packets
            }
            "thuy_wall_end" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id)
                    .water_wall
                    .as_ref()
                    .map_or(false, |w| w.serial == serial)
                {
                    Self::remove_wall(ar, id, now)
                } else {
                    vec![]
                }
            }
            "thuy_space_cast" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial {
                    return vec![];
                }
                if !ar.a(id).alive() || ar.skill_sealed(id, 2, now) {
                    return self.interrupt(ar, id, now, false);
                }
                stm(ar, id).ready = None;
                let start = ar.a(id).position_at(now);
                let mut packets = ar.shoot(
                    id,
                    353301,
                    start,
                    cast.dest,
                    now,
                    Dec::ZERO,
                    Shot {
                        school: School::Energy,
                        power: Some(cast.power),
                        through_walls: true,
                        fixed_destination: true,
                        ..Default::default()
                    },
                );
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "thuy_area" => {
                let aserial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).areas.get(&aserial).cloned() else {
                    return vec![];
                };
                let my_camp = ar.a(id).camp;
                let mut packets = Vec::new();
                for tid in ar.ids() {
                    if ar.a(tid).alive()
                        && ar.a(tid).camp != my_camp
                        && dist(cast.pos, ar.a(tid).position_at(now)) <= 288.0
                    {
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl(".81"),
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Energy,
                                periodic: true,
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        packets.extend(Self::mark(ar, id, tid, now, 1));
                        packets.extend(ar.b(id, 353304, now, Some(tid)));
                    }
                }
                if ar.a(id).alive()
                    && ar.a(id).generation == cast.generation
                    && dist(cast.pos, ar.a(id).position_at(now)) <= 288.0
                {
                    packets.extend(ar.restore_hp(id, cast.power * dl(".5"), now));
                }
                if index == 8 {
                    stm(ar, id).areas.remove(&aserial);
                    packets.extend(ar.remove_object(cast.id, false));
                } else {
                    ar.qc(id, now + 500, "thuy_area", json!([aserial, index + 1]));
                }
                packets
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
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) {
            return vec![];
        }
        let cancel = slot == 1 && st(ar, id).water_wall.is_some() && ar.has_buff(id, 353501, now);
        if !cancel && ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if !cancel
            && (!ar.geometry.inside(dest)
                || ((slot == 0 || slot == 1) && start == dest)
                || (slot != 0 && dist(start, dest) > 600.0))
        {
            return vec![];
        }
        if cancel {
            let mut packets = Self::end_ice(ar, id, now);
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 353501, start, start, id, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(Self::remove_wall(ar, id, now));
            return packets;
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 10000,
            2 => 25000,
            10 => 6000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut packets = ar.shoot(
                id,
                353100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Energy,
                    basic: true,
                    ..Default::default()
                },
            );
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        let mut packets = Self::end_ice(ar, id, now);
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(
                    id,
                    slot_id(slot),
                    start,
                    dest,
                    0,
                    if slot == 2 { 1 } else { 0 },
                )],
                ..Default::default()
            }
            .packet(),
        );
        if slot == 10 {
            let my_camp = ar.a(id).camp;
            for tid in ar.ids() {
                if !ar.a(tid).alive()
                    || ar.a(tid).camp == my_camp
                    || dist(dest, ar.a(tid).position_at(now)) > 192.0
                {
                    continue;
                }
                let missing = ar.a(tid).max_hp - ar.a(tid).hp;
                packets.extend(ar.b(id, 353300, now, Some(tid)));
                packets.extend(Self::mark(ar, id, tid, now, 1));
                let version = ar.a(tid).buff_versions.get(&353205).copied().unwrap_or(0);
                let prev_consumed = ar
                    .a(tid)
                    .info
                    .extra
                    .get("freeze_consumed_version")
                    .and_then(|v| v.as_i64());
                let extra = ar.has_buff(tid, 353205, now) && prev_consumed != Some(version);
                if extra {
                    ar.am(tid)
                        .info
                        .extra
                        .insert("freeze_consumed_version".into(), json!(version));
                }
                let (dp, _) = ar.damage(
                    id,
                    power * dl("1.75"),
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        ..Default::default()
                    },
                );
                packets.extend(dp);
                if extra {
                    let (ep, _) = ar.damage(
                        id,
                        power * dl("2.25") + missing * dl(".15"),
                        now,
                        Dmg {
                            target: Some(tid),
                            school: School::Energy,
                            ..Default::default()
                        },
                    );
                    packets.extend(ep);
                    packets.extend(ar.b(id, 353601, now, Some(tid)));
                    ar.am(id).cooldowns.insert(10, now);
                }
            }
        } else if slot == 1 {
            packets.extend(Self::create_wall(ar, id, start, dest, power, now));
        } else {
            let (_, stopped) = prepare_displacement(ar, id, now, false, false);
            let (ident, pkt) = ar.add_object(id, 353801, dest);
            ar.q(id, now + 50, Kind::ObjectExpire(ident));
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                dest,
                power,
            });
            ar.qc(id, now + 50, "thuy_space_cast", json!(serial));
            packets.push(pkt);
            packets.push(self.cooldown(ar, id, slot, false));
            packets.extend(ar.sync_speed(id, now));
            packets.extend(stopped);
            return packets;
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}
