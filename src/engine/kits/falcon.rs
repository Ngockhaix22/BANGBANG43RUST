//! Port of `server/falcon_actions.py`.
//! kit: 10000104 Falcon

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::geometry::{dist, point_at, P};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, ds, Dec, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 379100), (1, 379201), (2, 379301), (10, 379401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct FalconMark {
    target_generation: u32,
    generation: u32,
    power: Dec,
    version: i64,
    index: i64,
    end: i64,
}

#[derive(Default)]
struct State {
    serial: u64,
    enhanced: i32,
    precision_count: usize,
    reload: Option<u64>,
    dash: Option<u64>,
    marks: HashMap<u32, FalconMark>,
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

pub struct Falcon;

impl Falcon {
    fn resource_delta(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let max_mp = ar.a(id).stat_i("iMp");
        let old = ar.a(id).mp;
        let new_mp = (old + delta).clamp(0, max_mp);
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

    fn reload(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).reload.is_some() || !ar.a(id).alive() || ar.a(id).mp >= 10 {
            return vec![];
        }
        let serial = next_serial(ar, id);
        stm(ar, id).reload = Some(serial);
        ar.qc(id, now + 1000, "falcon_reload", json!(serial));
        ar.b(id, 379114, now, None)
    }

    fn precision(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let pbuffs = [379111i64, 379121, 379122];
        let pc = st(ar, id).precision_count;
        if pc > 0 && !ar.has_buff(id, pbuffs[pc - 1], now) {
            stm(ar, id).precision_count = 0;
        }
        let mut packets = Vec::new();
        for t in pbuffs {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        let new_pc = st(ar, id).precision_count + 1;
        if new_pc == 4 {
            stm(ar, id).precision_count = 0;
            packets.extend(ar.b(id, 379113, now, None));
        } else {
            stm(ar, id).precision_count = new_pc;
            packets.extend(ar.b(id, pbuffs[new_pc - 1], now, None));
        }
        packets
    }

    fn radar(ar: &mut Arena, id: u32, pos: P, now: i64) -> Packets {
        let my_camp = ar.a(id).camp;
        let mut packets = Vec::new();
        for tid in ar.ids() {
            if !ar.has(tid) {
                continue;
            }
            if ar.a(tid).camp != my_camp {
                let tk = ar.a(tid).kit;
                packets.extend(tk.clear_hidden_traps(ar, tid, pos, 192.0, now));
            }
            if ar.has(tid)
                && ar.a(tid).alive()
                && ar.a(tid).camp != my_camp
                && dist(pos, ar.a(tid).position_at(now)) <= 192.0
            {
                packets.extend(ar.b(id, 379411, now, Some(tid)));
                packets.extend(ar.b(id, 379412, now, Some(tid)));
            }
        }
        packets
    }
}

impl Kit for Falcon {
    fn name(&self) -> &'static str {
        "FalconActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 && st(ar, id).enhanced > 0 {
            379211
        } else {
            slot_id(slot)
        };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_delta(ar, id, delta))
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let max_mp = ar.a(id).stat_i("iMp");
        ar.am(id).mp = max_mp;
        {
            let s = stm(ar, id);
            s.reload = None;
            s.dash = None;
            s.enhanced = 0;
            s.precision_count = 0;
        }
        let mut packets = Vec::new();
        for t in 379101..379107 {
            packets.extend(ar.b(id, t, now, None));
        }
        packets.push(self.cooldown(ar, id, 0, true));
        packets.push(
            Scene {
                mp: vec![W::default().u32(id).i32(max_mp as i32).done()],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], _now: i64) -> Dec {
        if attrs.iter().any(|&a| a == 5 || a == 28) {
            let a = ar.a(id);
            dl(".5") * (Dec::ONE - a.hp / a.max_hp)
        } else {
            Dec::ZERO
        }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if st(ar, id).dash.is_none() {
            return vec![];
        }
        stm(ar, id).dash = None;
        let (_, mut stopped) = prepare_displacement(ar, id, now, false, true);
        stopped.extend(ar.remove_buff(id, 379202, now, false));
        stopped.extend(ar.remove_buff(id, 379207, now, false));
        stopped
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        Self::reload(ar, id, now)
    }

    fn uses_inverse_armor_at(
        &self,
        ar: &Arena,
        id: u32,
        basic: bool,
        _school: School,
        now: i64,
    ) -> bool {
        basic && ar.has_buff(id, 379113, now)
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let current = ar.a(id).alive() && f.source_generation == ar.a(id).generation;
        if f.template == 379301 {
            let mut packets = ar.b(id, 379302, now, Some(target));
            packets.extend(ar.b(id, 379303, now, Some(target)));
            if ar.has_buff(target, 379302, now)
                && ar.a(target).buff_sources.get(&379302).copied() == Some(id)
                && ar.has_buff(target, 379303, now)
                && ar.a(target).buff_sources.get(&379303).copied() == Some(id)
            {
                let tgen = ar.a(target).generation;
                let ver = ar.a(target).buff_versions.get(&379302).copied().unwrap_or(0);
                stm(ar, id).marks.insert(
                    target,
                    FalconMark {
                        target_generation: tgen,
                        generation: f.source_generation,
                        power: f.power,
                        version: ver,
                        index: 0,
                        end: now + 4000,
                    },
                );
            }
            return packets;
        }
        if !f.basic {
            return vec![];
        }
        let mut packets = if current {
            Self::precision(ar, id, now)
        } else {
            vec![]
        };
        if f.template == 379211 && ar.rng.random() < 0.25 {
            packets.extend(ar.b(id, 379212, now, Some(target)));
        }
        let mark_opt = st(ar, id).marks.get(&target).cloned();
        if let Some(mark) = mark_opt {
            if ar.a(target).alive()
                && mark.target_generation == ar.a(target).generation
                && mark.end > now
                && ar.has_buff(target, 379302, now)
                && ar.a(target).buff_versions.get(&379302).copied() == Some(mark.version)
                && mark.index < 4
                && f.source_generation == mark.generation
            {
                let index = mark.index;
                if let Some(m) = stm(ar, id).marks.get_mut(&target) {
                    m.index += 1;
                }
                let pos = ar.a(target).position_at(now);
                let (ident, pkt) = ar.add_object(id, (379321 + index) as u32, pos);
                packets.push(pkt);
                ar.qc(
                    id,
                    now + 400,
                    "falcon_explosion",
                    json!([ident, pos.0, pos.1, mark.power.to_string(), index]),
                );
                let rm_buff = if index == 0 { 379303 } else { 379310 + index };
                packets.extend(ar.remove_buff(target, rm_buff, now, false));
                if index < 3 {
                    packets.extend(ar.buff(
                        id,
                        379311 + index,
                        now,
                        Some(target),
                        Some(mark.end - now),
                        None,
                        false,
                    ));
                }
            }
        }
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, _now: i64) -> Packets {
        stm(ar, id).marks.remove(&target);
        vec![]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "falcon_reload" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id).reload != Some(serial) || !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).reload = None;
                let mut packets = Self::resource_delta(ar, id, 100);
                packets.extend(ar.remove_buff(id, 379114, now, false));
                packets
            }
            "falcon_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id).dash != Some(serial) || !ar.a(id).alive() {
                    return vec![];
                }
                {
                    let s = stm(ar, id);
                    s.dash = None;
                    s.reload = None;
                    s.enhanced = 5;
                }
                let mut packets = Self::resource_delta(ar, id, 100);
                packets.extend(ar.remove_buff(id, 379114, now, false));
                for t in [379203, 379204, 379206] {
                    packets.extend(ar.b(id, t, now, None));
                }
                packets.push(self.cooldown(ar, id, 0, true));
                packets.push(self.cooldown(ar, id, 0, false));
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "falcon_radar" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let pos = (
                    data[1].as_f64().unwrap_or(0.0),
                    data[2].as_f64().unwrap_or(0.0),
                );
                let end = data[3].as_i64().unwrap_or(0);
                let mut packets = Self::radar(ar, id, pos, now);
                if now < end {
                    ar.qc(id, (now + 250).min(end), kind, data.clone());
                } else {
                    packets.extend(ar.remove_object(ident, false));
                }
                packets
            }
            "falcon_explosion" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let pos = (
                    data[1].as_f64().unwrap_or(0.0),
                    data[2].as_f64().unwrap_or(0.0),
                );
                let power = ds(data[3].as_str().unwrap_or("0"));
                let index = data[4].as_i64().unwrap_or(0);
                let mut packets = ar.remove_object(ident, false);
                let my_camp = ar.a(id).camp;
                for tid in ar.ids() {
                    if !ar.has(tid) || !ar.a(tid).alive() || ar.a(tid).camp == my_camp {
                        continue;
                    }
                    let distance = dist(pos, ar.a(tid).position_at(now));
                    if distance <= 192.0 {
                        let d_dec = ds(&format!("{distance}"));
                        let raw = power
                            * (dl(".75") + dl(".25") * d(index))
                            * (Dec::ONE - dl(".5") * d_dec / d(192));
                        let (dp, _) = ar.damage(
                            id,
                            raw,
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Energy,
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                    }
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
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if !ar.geometry.inside(dest)
            || (slot != 10 && start == dest)
            || (slot == 10 && dist(start, dest) > 600.0)
        {
            return vec![];
        }
        if slot == 0 && ar.a(id).mp < 10 {
            return Self::reload(ar, id, now);
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 25000,
            10 => 8000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = Vec::new();
        if slot == 0 {
            let enhanced = st(ar, id).enhanced > 0;
            let lifesteal =
                ar.attr_bonus(id, &[28], now) + if enhanced { dl(".5") } else { Dec::ZERO };
            packets.extend(ar.shoot(
                id,
                if enhanced { 379211 } else { 379100 },
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Energy,
                    basic: true,
                    speed_multiplier: 1.5,
                    lifesteal,
                    power: Some(power),
                    ..Default::default()
                },
            ));
            packets.extend(Self::resource_delta(ar, id, -10));
            if enhanced {
                stm(ar, id).enhanced -= 1;
                if st(ar, id).enhanced == 0 {
                    packets.extend(ar.remove_buff(id, 379203, now, false));
                    packets.extend(ar.remove_buff(id, 379204, now, false));
                    packets.push(self.cooldown(ar, id, 0, true));
                }
            }
            packets.extend(Self::reload(ar, id, now));
        } else if slot == 1 {
            let dlen = dist(start, dest);
            let target_dest = point_at(start, dest, (336.0 / dlen).min(1.0));
            let (body, handoff) = prepare_displacement(ar, id, now, false, false);
            let body = if handoff.is_empty() { start } else { body };
            let duration = ar.set_motion(id, body, target_dest, 720, now, 4, false);
            ar.am(id).forced_until = now + duration;
            let serial = next_serial(ar, id);
            stm(ar, id).dash = Some(serial);
            ar.qc(id, now + 450, "falcon_dash", json!(serial));
            packets.extend(ar.b(id, 379202, now, None));
            packets.extend(ar.b(id, 379207, now, None));
            packets.extend(handoff);
            let mdest = ar.a(id).motion.map(|m| m.1).unwrap_or(target_dest);
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 379201, start, mdest, 0, 0)],
                    moves: vec![move_event(mdest, 720, 4, id)],
                    ..Default::default()
                }
                .packet(),
            );
        } else if slot == 2 {
            packets.extend(ar.shoot(
                id,
                379301,
                start,
                dest,
                now,
                power * dl("1.57"),
                Shot {
                    school: School::Energy,
                    through_walls: true,
                    power: Some(power),
                    ..Default::default()
                },
            ));
        } else {
            let (ident, pkt) = ar.add_object(id, 379402, dest);
            packets.push(pkt);
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 379401, start, dest, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(Self::radar(ar, id, dest, now));
            ar.qc(
                id,
                now + 250,
                "falcon_radar",
                json!([ident, dest.0, dest.1, now + 5000]),
            );
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
