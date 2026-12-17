//! Port of `d:\BANGBANG\server\fastfood_map.py`: Map 17 KFC mascots with 10s AoE heal (300 + 5% max HP).

use super::super::arena::{Actor, Arena, Info, Kind};
use super::super::geometry::{dist, rect_contact, P};
use super::super::kits::Kit;
use super::super::num::{d, dl};
use super::super::protocol::{skill_event, Packets, Scene};
use serde_json::{json, Value};
use std::any::Any;

pub const MASCOT_HEAL_SKILL: i64 = 1000058;
pub const MASCOT_HEAL_INTERVAL_MS: i64 = 10_000;
pub const MASCOT_HEAL_RANGE: f64 = 216.0;

pub struct MascotKit;
pub static MASCOT_KIT: MascotKit = MascotKit;

impl Kit for MascotKit {
    fn name(&self) -> &'static str {
        "mascot"
    }

    fn slots(&self) -> &'static [u8] {
        &[]
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(())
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

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, _now: i64) -> Packets {
        if was_alive && !ar.a(id).alive() {
            vec![super::super::protocol::removed(id)]
        } else {
            vec![]
        }
    }

    fn respawn_override(
        &self,
        ar: &mut Arena,
        id: u32,
        now: i64,
        generation: u32,
    ) -> Option<Packets> {
        if ar.a(id).alive() || ar.a(id).generation != generation {
            return Some(vec![]);
        }
        {
            let a = ar.am(id);
            a.generation += 1;
            a.hp = a.max_hp;
            a.info
                .extra
                .insert("hp".into(), json!(super::super::num::ceil_i(a.hp)));
            a.position = a.spawn;
            a.motion = None;
            a.forced_until = 0;
            a.respawn_at = 0;
            a.damage_credit = None;
            a.cooldowns.clear();
            a.last_speed = 60;
        }
        let mut packets = vec![super::super::entry::npc_snapshot(ar, id, now)];
        packets.extend(self.on_spawn(ar, id, now));
        Some(packets)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let gen = ar.a(id).generation;
        let camp = ar.a(id).camp;
        ar.q(
            id,
            now + MASCOT_HEAL_INTERVAL_MS,
            Kind::Custom("mascot_heal".into(), json!(gen)),
        );
        ar.buff(
            id,
            if camp == 1 { 249 } else { 250 },
            now,
            None,
            Some(-1),
            None,
            false,
        )
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind != "mascot_heal" {
            return vec![];
        }
        let gen = data.as_u64().unwrap_or(0) as u32;
        if gen != ar.a(id).generation
            || !ar.a(id).alive()
            || ar.pk.as_ref().map_or(false, |p| p.finished)
        {
            return vec![];
        }
        ar.q(
            id,
            now + MASCOT_HEAL_INTERVAL_MS,
            Kind::Custom("mascot_heal".into(), json!(gen)),
        );
        if ar.blocked(id, "skill", now) || ar.skill_sealed(id, 1, now) {
            return vec![];
        }
        let pos = ar.a(id).position_at(now);
        let my_camp = ar.a(id).camp;
        let water = ar.water_rects(now);
        let targets: Vec<(u32, P)> = ar
            .actors
            .values()
            .filter(|t| {
                !t.info.npc()
                    && t.camp == my_camp
                    && t.alive()
                    && ar.is_area_targetable(t.id)
                    && t.hp < t.max_hp
            })
            .map(|t| (t.id, t.position_at(now)))
            .filter(|&(_, dest)| {
                dist(pos, dest) <= MASCOT_HEAL_RANGE
                    && ar
                        .geometry
                        .wall_contact(pos, dest, 0.0, &[], false)
                        .is_none()
                    && rect_contact(pos, dest, &water, 0.0).is_none()
            })
            .collect();
        let mut packets = Vec::new();
        for (tid, dest) in targets {
            let heal = d(300) + ar.a(tid).max_hp * dl(".05");
            packets.extend(ar.restore_hp(tid, heal, now));
            packets.push(
                Scene {
                    skills: vec![skill_event(MASCOT_HEAL_SKILL as u32, pos, dest, tid, id, 0)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        packets
    }
}

pub fn install(ar: &mut Arena) {
    let defs: Vec<Value> = ar
        .geometry
        .data
        .get("mascots")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for def in defs {
        let ident = ar.new_id(5);
        let camp = def.get("camp").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
        let pos_a = def.get("position").and_then(|v| v.as_array());
        let spawn = (
            pos_a.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0),
            pos_a.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0),
        );
        let mut info = Info::default();
        info.tank_id = 10000019;
        info.tank_level = 1;
        info.in_room = true;
        info.name = format!("Ông Già KFC {} (1 điểm)", if camp == 1 { "A" } else { "B" });
        info.extra.insert("robo".into(), json!(false));
        info.extra.insert("mascot".into(), json!(true));
        info.extra.insert("hp".into(), json!(5000));
        info.extra.insert("max_hp".into(), json!(5000));
        if let Some(t) = def
            .get("npc_template")
            .or_else(|| def.get("template"))
            .and_then(|v| v.as_i64())
        {
            info.extra.insert("npc_template".into(), json!(t));
        }
        for k in ["point", "logic", "paths"] {
            if let Some(v) = def.get(k) {
                info.extra.insert(k.into(), v.clone());
            }
        }

        ar.spawn_actor_kit(ident, info, camp, spawn, &MASCOT_KIT);
        let a = ar.am(ident);
        for (k, v) in [
            ("iHp", "5000"),
            ("iArmor", "25"),
            ("iEgArmor", "25"),
            ("iSpeed", "60"),
            ("iAttack", "135"),
            ("iEgAtk", "135"),
            ("iFireInterv", "10000"),
            ("nFireRange", "216"),
        ] {
            a.stats.insert(k.into(), v.into());
        }
        a.hp = d(5000);
        a.max_hp = d(5000);
        a.last_speed = 60;
        a.cooldowns.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mascot_constants_match_python() {
        assert_eq!(MASCOT_HEAL_SKILL, 1000058);
        assert_eq!(MASCOT_HEAL_INTERVAL_MS, 10_000);
        assert_eq!(MASCOT_HEAL_RANGE, 216.0);
    }
}
