//! Port of `d:\BANGBANG\server\pve_npc.py`: `PveNpcKit` implementing `Kit` for PvE NPCs.

use super::super::arena::{Actor, Arena, Flight, Kind};
use super::super::geometry::{dist, pyround, P};
use super::super::kits::Kit;
use super::super::num::{ceil_i, Dec};
use super::super::protocol::{removed, Packet, Packets, Scene, W};
use super::{shots, support};
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

// Exact Sixcube `DIRECTIONS` from `battle_runtime.py:248`.
const DIRS: [(f64, f64); 8] = [
    (-1.0, -1.0),
    (0.0, -1.0),
    (1.0, -1.0),
    (1.0, 0.0),
    (1.0, 1.0),
    (0.0, 1.0),
    (-1.0, 1.0),
    (-1.0, 0.0),
];

#[derive(Clone, Debug, Default)]
pub struct PveNpcState {
    pub shot_skill: i64,
    pub pve_fire_range: i64,
    pub pve_count: i64,
    pub pve_break: i64,
    pub pve_scatter: bool,
    pub pve_exploded: bool,
    pub pve_armor_constant: Dec,
    pub pve_damage_multiplier: Dec,
    pub route_point: i64,
    pub route_previous: Option<i64>,
    pub route_queue: Vec<P>,
    pub radiation_hits: HashMap<u32, i64>,
    pub last_move_dir: Option<u8>,
    pub turret_next_shot_at: i64,
    pub local_tactics: Option<super::tactics::LocalTacticsState>,
}

pub struct PveNpcKit;
pub static PVE_NPC_KIT: PveNpcKit = PveNpcKit;

impl PveNpcKit {
    pub fn snapshot(ar: &Arena, id: u32, now: i64) -> Packet {
        let a = ar.a(id);
        let pos = a.position_at(now);
        let tpl = a.info.int("npc_template") as u32;
        let body = W::default()
            .u32(ar.scene_id)
            .u32(id)
            .u32(tpl)
            .i16(pyround(pos.0) as i16)
            .i16(pyround(pos.1) as i16)
            .i32(ceil_i(a.hp) as i32)
            .u8(a.camp)
            .i32(ceil_i(a.max_hp) as i32)
            .u32(0)
            .i32(0)
            .u16(0)
            .done();
        Packet::new(1556, body)
    }

    pub fn fly(ar: &mut Arena, id: u32, dest: P, now: i64) -> Packets {
        if let Some((_, _, _, fin)) = ar.a(id).motion {
            if fin > now {
                return vec![];
            }
        }
        let speed = ar.speed(id, now);
        if speed <= 0 {
            return vec![];
        }
        let start = ar.a(id).position_at(now);
        let clamped = ar.geometry.clamp_tank_position(dest);
        if dist(start, clamped) <= 12.0 {
            return vec![];
        }
        let (_, dir, end) = DIRS
            .iter()
            .enumerate()
            .map(|(i, &(dx, dy))| {
                let p = (start.0 + 24.0 * dx, start.1 + 24.0 * dy);
                (dist(p, clamped), i as u8, p)
            })
            .min_by(|a, b| {
                a.0.partial_cmp(&b.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.1.cmp(&b.1))
            })
            .unwrap();
        let dur = pyround(dist(start, end) * 1000.0 / speed as f64).max(1);
        let a = ar.am(id);
        a.position = end;
        a.motion = Some((start, end, now, now + dur));
        a.motion_kind = 0;
        let mv = W::default()
            .u32(id)
            .i16(pyround(start.0) as i16)
            .i16(pyround(start.1) as i16)
            .i16(speed as i16)
            .u8(dir)
            .u8(0)
            .done();
        vec![Scene {
            moves: vec![mv],
            ..Default::default()
        }
        .packet()]
    }
}

impl Kit for PveNpcKit {
    fn name(&self) -> &'static str {
        "pve_npc"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(PveNpcState {
            pve_count: 1,
            pve_armor_constant: super::super::num::d(300),
            pve_damage_multiplier: Dec::ONE,
            ..Default::default()
        })
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn armor_constant(&self, ar: &Arena, id: u32) -> Dec {
        ar.a(id).st::<PveNpcState>().pve_armor_constant
    }

    fn damage_bonus(&self, ar: &Arena, id: u32, _target: u32, _now: i64) -> Dec {
        ar.a(id).st::<PveNpcState>().pve_damage_multiplier
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        ar.a(id).info.flag("pve_hostage")
    }

    fn reject_buff(
        &self,
        ar: &Arena,
        id: u32,
        _row: &super::super::data::Row,
        _source: u32,
        _now: i64,
    ) -> bool {
        ar.a(id).info.flag("pve_hostage")
    }

    fn commit_hp_override(
        &self,
        ar: &mut Arena,
        id: u32,
        hp: Dec,
        now: i64,
        critical: bool,
    ) -> Option<Packets> {
        if ar.a(id).info.flag("pve_hostage") {
            return Some(vec![]);
        }
        let alive = ar.a(id).alive();
        let tpl = ar.a(id).info.int("npc_template");
        let (sk, exploded) = {
            let st = ar.a(id).st::<PveNpcState>();
            (st.shot_skill, st.pve_exploded)
        };
        if alive && hp <= Dec::ZERO && sk == 1000062 && !matches!(tpl, 502 | 552) && !exploded {
            return Some(support::explode(ar, id, now));
        }
        // Python's PvE chapter death hook credits a lethal NPC before the
        // chapter hook can settle a boss victory. Keep that ordering here too:
        // `commit_hp_base` dispatches `npc_death`, which may mark the PK as
        // finished before this hit hook returns.
        if alive && hp <= Dec::ZERO {
            let defeated_camp = ar.a(id).camp;
            if defeated_camp != 1 {
                if let Some(stats) = ar.pk.as_mut().and_then(|pk| pk.stats.get_mut(&1)) {
                    stats[2] += 1;
                }
            }
        }
        let mut packets = ar.commit_hp_base(id, hp, now, critical);
        if alive && !ar.a(id).alive() {
            packets.push(removed(id));
        }
        Some(packets)
    }

    fn cast(
        &self,
        ar: &mut Arena,
        id: u32,
        slot: u8,
        start: P,
        dest: P,
        target: u32,
        now: i64,
    ) -> Packets {
        if ar.a(id).info.flag("pve_hostage") {
            return vec![];
        }
        let (sk, pve_count, pve_break, gen) = {
            let a = ar.a(id);
            let st = a.st::<PveNpcState>();
            (st.shot_skill, st.pve_count, st.pve_break, a.generation)
        };
        let cd0 = ar.a(id).cooldowns.get(&0).copied().unwrap_or(0);
        if sk == 0
            || slot != 0
            || !ar.a(id).alive()
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, 0, now)
            || cd0 > now
            || (start == dest && sk != 1000034)
        {
            return vec![];
        }
        if support::SUPPORT_SKILLS.contains(&sk) {
            return support::cast_support(ar, id, now);
        }
        let tpl = ar.a(id).info.int("npc_template");
        let interv = ar.fire_interval(id, now);
        if tpl == 1120 {
            ar.am(id).cooldowns.insert(0, now + 4000);
            for offset in [1000, 2000] {
                ar.q(
                    id,
                    now + offset,
                    Kind::Custom("pve_burst".into(), json!([gen, target])),
                );
            }
        } else if ar.geometry.id != 201 {
            ar.am(id)
                .cooldowns
                .insert(0, now + (pve_count - 1).max(0) * pve_break + interv);
            for i in 1..pve_count {
                ar.q(
                    id,
                    now + i * pve_break,
                    Kind::Custom("pve_burst".into(), json!([gen, target])),
                );
            }
        } else {
            ar.am(id).cooldowns.insert(0, now + interv);
        }
        let tgt = if target > 0 { Some(target) } else { None };
        shots::shot(ar, id, dest, now, tgt)
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        if f.context
            .get("pve_transport")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return Some(super::transport_traps::flight_step(ar, id, f, now));
        }
        if f.context
            .get("pve_lob")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            return Some(shots::lob(ar, id, f, now));
        }
        None
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        shots::on_hit(ar, id, f, target, now)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "pve_fixed_laser" {
            let Some(values) = data.as_array() else {
                return vec![];
            };
            let generation = values.first().and_then(Value::as_u64).unwrap_or(0) as u32;
            let x = values.get(1).and_then(Value::as_f64).unwrap_or(f64::NAN);
            let y = values.get(2).and_then(Value::as_f64).unwrap_or(f64::NAN);
            if ar.a(id).alive()
                && ar.a(id).generation == generation
                && !ar.pk.as_ref().is_some_and(|pk| pk.finished)
                && x.is_finite()
                && y.is_finite()
            {
                return shots::shot(ar, id, (x, y), now, None);
            }
            return vec![];
        }
        if kind == "pve_poison_tick" {
            return shots::poison_tick(ar, id, now, data);
        }
        if kind == "pve_bio_poison" || kind == "pve_plague" {
            return super::specials::bio_event(ar, id, now, kind, data);
        }
        if kind == "pve_radiation" {
            return shots::radiation(ar, id, data.clone(), now);
        }
        if kind == "pve_burst" {
            if let Some(arr) = data.as_array() {
                let gen = arr.first().and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let tid = arr.get(1).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                if ar.a(id).alive()
                    && ar.a(id).generation == gen
                    && !ar.pk.as_ref().map_or(false, |p| p.finished)
                {
                    if let Some(t) = ar.actors.get(&tid).filter(|t| t.alive()) {
                        let dest = t.position_at(now);
                        return shots::shot(ar, id, dest, now, Some(tid));
                    }
                }
            }
            return vec![];
        }
        if kind.starts_with("pve_support_")
            || kind.starts_with("pve_signal_")
            || kind.starts_with("pve_flame_")
        {
            if let Some(pkts) = support::handle_event(ar, id, now, kind, data) {
                return pkts;
            }
        }
        vec![]
    }
}
