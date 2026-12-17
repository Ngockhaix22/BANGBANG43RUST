//! Port of `server/gundam_actions.py`.
//! kit: 10000019 Gundam

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::{table_row, Row, RowExt};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::prepare_displacement;
use super::super::num::{ds, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::{skill_row, Kit};
use serde_json::{json, Value};
use std::any::Any;

const EXTRA_MISSILE_CHANCE: f64 = 0.25;
const SLOTS: [(u8, u32); 4] = [(0, 302600), (1, 302701), (2, 302801), (10, 302901)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

fn effect(id: i64) -> Row {
    table_row("EffectTemplate_table.xml", &[("nId", id)]).expect("gundam effect")
}

fn add_val(id: i64) -> super::super::num::Dec {
    ds(&effect(id).s("fAddVal"))
}

#[derive(Default)]
struct State {
    ready: Option<u64>,
    cast_serial: u64,
    combo_target: Option<(u32, u32)>,
    combo_count: i64,
    combo_until: i64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Gundam;

impl Kit for Gundam {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn name(&self) -> &'static str {
        "GundamActions"
    }

    fn resume_event(&self, ar: &Arena, id: u32, kind: &str, data: &Value, _now: i64) -> Packets {
        if kind != "laser" {
            return vec![];
        }
        if !ar.a(id).alive()
            || data["generation"].as_u64() != Some(ar.a(id).generation as u64)
            || st(ar, id).ready != data["token"].as_u64()
        {
            return vec![];
        }
        let start = (
            data["start"][0].as_f64().unwrap_or(0.0),
            data["start"][1].as_f64().unwrap_or(0.0),
        );
        let dest = (
            data["dest"][0].as_f64().unwrap_or(0.0),
            data["dest"][1].as_f64().unwrap_or(0.0),
        );
        vec![Scene { skills: vec![ar.skill_ev(id, 302801, start, dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let mut b = props(slot_id(slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn on_death(&self, ar: &mut Arena, id: u32) {
        let s = stm(ar, id);
        s.ready = None;
        s.combo_target = None;
        s.combo_count = 0;
        s.combo_until = 0;
    }

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        if now >= s.combo_until {
            s.combo_target = None;
            s.combo_count = 0;
        }
        vec![]
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if st(ar, id).ready.is_none() {
            return vec![];
        }
        stm(ar, id).ready = None;
        let base = skill_row(302801).map(|r| r.i("iSkillBreakCoolTime")).unwrap_or(0);
        let cd = ar.skill_cooldown(id, base, Some(2));
        ar.am(id).cooldowns.insert(2, now + cd);
        vec![Packet::new(1583, W::default().u32(id).u32(302801).done()), self.cooldown(ar, id, 2, false)]
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if f.template == 302911 {
            packets.extend(ar.b(id, 302912, now, Some(target)));
        }
        if f.proc_ || !f.basic || !ar.a(id).alive() || f.source_generation != ar.a(id).generation || !ar.a(target).alive() {
            return packets;
        }
        let key = (target, ar.a(target).generation);
        {
            let s = stm(ar, id);
            if s.combo_target != Some(key) || now >= s.combo_until {
                s.combo_count = 0;
            }
            s.combo_target = Some(key);
            s.combo_count += 1;
        }
        let persist = super::super::data::buff(302601).map(|r| r.i("iPersistTime")).unwrap_or(0);
        stm(ar, id).combo_until = now + persist;
        // _clear_marks: pops the marks without removal hooks.
        for template in [302601, 302602] {
            if let Some(item) = ar.active_buffs.shift_remove(&(target, template)) {
                packets.push(Packet::new(1559, W::default().u32(target).u32(item.0).done()));
            }
        }
        if st(ar, id).combo_count == 3 {
            stm(ar, id).combo_count = 0;
            packets.extend(ar.b(id, 302612, now, Some(target)));
            let raw = f.power * add_val(302611);
            packets.extend(ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, basic: true, ..Default::default() }).0);
        } else {
            let c = st(ar, id).combo_count;
            packets.extend(ar.b(id, 302600 + c, now, Some(target)));
        }
        if ar.a(target).alive() && ar.rng.random() < EXTRA_MISSILE_CHANCE {
            let (s, d) = (ar.a(id).position_at(now), ar.a(target).position_at(now));
            let raw = f.power * add_val(302701);
            packets.extend(ar.shoot(
                id,
                302602,
                s,
                d,
                now,
                raw,
                Shot { school: School::Energy, basic: true, target: Some(target), proc_: true, power: Some(f.power), ..Default::default() },
            ));
        }
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "missile" => {
                let tid = data["target"].as_u64().unwrap_or(0) as u32;
                let ok = ar.a(id).alive()
                    && data["generation"].as_u64() == Some(ar.a(id).generation as u64)
                    && ar.has(tid)
                    && ar.a(tid).alive()
                    && data["target_generation"].as_u64() == Some(ar.a(tid).generation as u64);
                if !ok {
                    return vec![];
                }
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let (s, d) = (ar.a(id).position_at(now), ar.a(tid).position_at(now));
                ar.shoot(id, 302701, s, d, now, power * add_val(302701), Shot { school: School::Energy, basic: true, target: Some(tid), power: Some(power), ..Default::default() })
            }
            "laser" => {
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) || st(ar, id).ready != data["token"].as_u64() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let p = |k: &str| (data[k][0].as_f64().unwrap_or(0.0), data[k][1].as_f64().unwrap_or(0.0));
                let (start, dest) = (p("start"), p("dest"));
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, 302801, start, dest, 0, 0)], ..Default::default() }.packet()];
                let distance = dist(start, dest);
                let (ux, uy) = ((dest.0 - start.0) / distance, (dest.1 - start.1) / distance);
                let e = effect(302801);
                let length = e.i("iRange1") as f64;
                let half_width = e.i("iRange2") as f64 / 2.0;
                let raw = power * ds(&e.s("fAddVal"));
                let camp = ar.a(id).camp;
                for t in ar.ids() {
                    if !ar.has(t) || !ar.a(t).alive() || ar.a(t).camp == camp {
                        continue;
                    }
                    let (tx, ty) = ar.a(t).position_at(now);
                    let (dx, dy) = (tx - start.0, ty - start.1);
                    let (along, side) = (dx * ux + dy * uy, -dx * uy + dy * ux);
                    let ox = 0f64.max(-along).max(along - length);
                    let oy = 0f64.max(side.abs() - half_width);
                    if ox.hypot(oy) <= TANK_CONTACT_RADIUS {
                        packets.extend(ar.damage(id, raw, now, Dmg { target: Some(t), school: School::Energy, ..Default::default() }).0);
                    }
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, mut dest: P, target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        let skill = slot_id(slot);
        let Some(row) = skill_row(skill) else { return vec![] };
        let power = ar.combat_stat(id, "iEgAtk", now);
        if slot == 1 {
            let camp = ar.a(id).camp;
            if !ar.has(target) || !ar.a(target).alive() || ar.a(target).camp == camp || ar.is_untargetable(target) || dist(start, ar.a(target).position_at(now)) > row.i("iRange") as f64 {
                return vec![];
            }
            dest = ar.a(target).position_at(now);
        } else if !ar.geometry.inside(dest) || start == dest {
            return vec![];
        }
        let base = if slot == 0 { ar.fire_interval(id, now) } else { row.i("iCoolTime") };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut p = ar.shoot(id, skill as i64, start, dest, now, power * add_val(302600), Shot { school: School::Energy, basic: true, speed_multiplier: 2.0, power: Some(power), ..Default::default() });
            p.push(self.cooldown(ar, id, slot, false));
            return p;
        }
        if slot == 1 {
            let gen = ar.a(id).generation;
            let tg = ar.a(target).generation;
            for count in 1..=row.i("iCount") {
                ar.qc(id, now + count * row.i("iInterval"), "missile", json!({"generation": gen, "target": target, "target_generation": tg, "power": power.to_string()}));
            }
            return vec![Scene { skills: vec![ar.skill_ev(id, skill, start, dest, target, 0)], ..Default::default() }.packet(), self.cooldown(ar, id, slot, false)];
        }
        if slot == 10 {
            let mut packets = ar.shoot(id, 302911, start, dest, now, power * add_val(302911), Shot { school: School::Energy, basic: true, power: Some(power), ..Default::default() });
            let e = effect(302902);
            let mut end = point_at(start, dest, -(e.i("nEffectValB") as f64) / dist(start, dest));
            end = ar.geometry.clamp_tank_position(end);
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if !stopped.is_empty() { body } else { start };
            if let Some(wall) = ar.geometry.wall_contact(body, end, TANK_CONTACT_RADIUS, &[], false) {
                end = point_at(body, end, (wall - 0.001).max(0.0));
            }
            let end = (pyround(end.0) as f64, pyround(end.1) as f64);
            let speed = e.i("fEffectVal");
            let dur = ar.set_motion(id, body, end, speed, now, 3, false);
            ar.am(id).forced_until = now + dur;
            let end = ar.a(id).motion.unwrap().1;
            packets.extend(stopped);
            packets.push(Scene { moves: vec![move_event(end, speed, 3, id)], ..Default::default() }.packet());
            packets.push(self.cooldown(ar, id, slot, false));
            return packets;
        }
        let token = {
            let s = stm(ar, id);
            s.cast_serial += 1;
            s.ready = Some(s.cast_serial);
            s.cast_serial
        };
        let (body, stopped) = prepare_displacement(ar, id, now, false, false);
        {
            let a = ar.am(id);
            a.position = if !stopped.is_empty() { body } else { start };
            a.motion = None;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + row.i("iReadyTime"), "laser", json!({"token": token, "generation": gen, "start": [start.0, start.1], "dest": [dest.0, dest.1], "power": power.to_string()}));
        let mut packets = vec![
            Scene { moves: vec![move_event(start, 0, 5, id)], skills: vec![ar.skill_ev(id, skill, start, dest, 0, 1)], ..Default::default() }.packet(),
            self.cooldown(ar, id, slot, false),
        ];
        packets.extend(stopped);
        packets
    }
}
