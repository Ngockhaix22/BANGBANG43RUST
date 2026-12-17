//! Port of `server/ironman_actions.py` (Iron Man base kit).
//! kit: 10000001 IronMan

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::{skill_row, Kit};
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 363100), (1, 363201), (2, 363301), (10, 363401)];
const CHANNEL_BUFFS: [i64; 6] = [363301, 363303, 363304, 363302, 363308, 363309];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Cast {
    serial: u64,
    slot: u8,
    start: P,
    dest: P,
    #[serde(with = "super::super::persistence::dec_serde")]
    power: super::super::num::Dec,
    generation: u32,
    began: i64,
    beam_angle: Option<f64>,
    beam_goal: Option<f64>,
    beam_aim_at: Option<i64>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct State {
    ready: Option<Cast>,
    channel: Option<Cast>,
    shield_epoch: i64,
    cancel_available: bool,
    serial: u64,
}

pub struct IronMan;

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

impl IronMan {
    fn bot_beam_dest(&self, ar: &mut Arena, id: u32, now: i64) -> P {
        let start = ar.a(id).position_at(now);
        let speed = (buff(363301).map(|r| r.i("fEffectValB")).unwrap_or(0) as f64).to_radians();
        let s = stm(ar, id);
        let c = s.channel.as_mut().expect("channel");
        let mut angle = c.beam_angle.unwrap_or_else(|| (c.dest.1 - start.1).atan2(c.dest.0 - start.0));
        let goal = c.beam_goal.unwrap_or(angle);
        let delta = (goal - angle + std::f64::consts::PI).rem_euclid(2.0 * std::f64::consts::PI) - std::f64::consts::PI;
        let step = speed * ((now - c.beam_aim_at.unwrap_or(c.began)).max(0) as f64) / 1000.0;
        angle += delta.clamp(-step, step);
        c.beam_angle = Some(angle);
        c.beam_goal = Some(goal);
        c.beam_aim_at = Some(now);
        (pyround(start.0 + 2000.0 * angle.cos()) as f64, pyround(start.1 + 2000.0 * angle.sin()) as f64)
    }

    /// `aim_bot_channel(dest, now)` used by bot AI.
    pub fn aim_bot_channel(ar: &mut Arena, id: u32, dest: P, now: i64) -> Packets {
        if st(ar, id).channel.is_none() {
            return vec![];
        }
        IronMan.bot_beam_dest(ar, id, now);
        let start = ar.a(id).position_at(now);
        stm(ar, id).channel.as_mut().unwrap().beam_goal = Some((dest.1 - start.1).atan2(dest.0 - start.0));
        vec![Packet::new(1603, W::default().u32(id).i16(dest.0 as i16).i16(dest.1 as i16).done())]
    }

    fn area_object(ar: &mut Arena, id: u32, template: u32, pos: P) -> (u32, Packet) {
        ar.add_object(id, template, pos)
    }

    fn cast_matches(c: &Option<Cast>, data: &Value) -> bool {
        c.as_ref().map(|c| c.serial) == data.get("cast").and_then(|v| v.as_u64())
    }
}

impl Kit for IronMan {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        let s = st(ar, id);
        s.channel.is_some() || s.ready.is_some()
    }
    fn name(&self) -> &'static str {
        "IronManActions"
    }

    fn bot_beam_angles(&self, ar: &Arena, id: u32, now: i64) -> Option<(f64, f64)> {
        if ar.a(id).info.human {
            return None;
        }
        let c = st(ar, id).channel.as_ref()?;
        let start = ar.a(id).position_at(now);
        let angle = c.beam_angle.unwrap_or_else(|| (c.dest.1 - start.1).atan2(c.dest.0 - start.0));
        let goal = c.beam_goal.unwrap_or(angle);
        Some((angle, goal))
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(r.slot), start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn dump_state(&self, state: &dyn Any) -> Value {
        state
            .downcast_ref::<State>()
            .and_then(|s| serde_json::to_value(s).ok())
            .unwrap_or(Value::Null)
    }

    fn restore_state(&self, _a: &Actor, data: &Value, delta_ms: i64) -> Box<dyn Any + Send> {
        let rebased = super::super::persistence::rebase_json_times(data, delta_ms);
        Box::new(serde_json::from_value::<State>(rebased).unwrap_or_default())
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let cancel = slot == 2 && s.cancel_available;
        let skill = if cancel { 363601 } else { slot_id(slot) };
        let end = if cancel { 0 } else { ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) };
        let body = props(skill, slot, -1, end.max(0) as u64, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            let mut b = body;
            b.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, b)
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).shield_epoch += 1;
        let amount = ar.a(id).max_hp * dl(".3");
        ar.add_shield(id, 363102, amount, now, None, None)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.channel.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).channel.is_some() { Some(0) } else { None }
    }

    fn on_shield_break(&self, ar: &mut Arena, id: u32, template: i64, now: i64) -> Packets {
        if template != 363102 {
            return vec![];
        }
        stm(ar, id).shield_epoch += 1;
        let mut packets = ar.b(id, 363104, now, None);
        if ar.a(id).alive() {
            packets.extend(ar.b(id, 363103, now, None));
            let (gen, epoch) = (ar.a(id).generation, st(ar, id).shield_epoch);
            ar.qc(id, now + 15000, "shield_return", json!({"generation": gen, "epoch": epoch}));
        }
        let me = ar.a(id).position_at(now);
        let camp = ar.a(id).camp;
        for t in ar.ids() {
            let ta = ar.a(t);
            if ta.alive() && ta.camp != camp && ar.is_area_targetable(t) && dist(me, ta.position_at(now)) <= 300.0 {
                let raw = ar.combat_stat(id, "iAttack", now) * dl("2.36");
                packets.extend(ar.damage(id, raw, now, Dmg::to(t)).0);
            }
        }
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(c) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(slot_id(c.slot)).done()));
        }
        if stm(ar, id).channel.take().is_some() {
            stm(ar, id).cancel_available = false;
            for t in CHANNEL_BUFFS.iter().chain([363601].iter()) {
                packets.extend(ar.remove_buff(id, *t, now, false));
            }
            packets.push(self.cooldown(ar, id, 2, true));
            packets.push(self.cooldown(ar, id, 2, false));
        }
        packets
    }

    fn on_death(&self, ar: &mut Arena, id: u32) {
        let s = stm(ar, id);
        s.ready = None;
        s.channel = None;
        s.cancel_available = false;
        s.shield_epoch += 1;
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template != 363401 {
            return vec![];
        }
        let mut packets = Vec::new();
        if ar.has_buff(target, 363206, now) {
            packets.extend(ar.b(id, 363203, now, Some(target)));
        }
        packets.extend(ar.b(id, 363402, now, Some(target)));
        packets.extend(ar.b(id, 363403, now, Some(target)));
        packets
    }

    fn handle(&self, ar: &mut Arena, id: u32, message: u16, payload: &[u8], now: i64) -> Option<Packets> {
        if message != 514 {
            return None;
        }
        if payload.len() == 8 && st(ar, id).channel.is_some() && ar.a(id).alive() {
            let sid = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
            let x = i16::from_le_bytes([payload[4], payload[5]]) as f64;
            let y = i16::from_le_bytes([payload[6], payload[7]]) as f64;
            if sid == ar.scene_id && (x, y) != ar.a(id).position_at(now) {
                stm(ar, id).channel.as_mut().unwrap().dest = (x, y);
            }
        }
        Some(vec![])
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "shield_return" => {
                let ok = ar.a(id).alive()
                    && data["generation"].as_u64() == Some(ar.a(id).generation as u64)
                    && data["epoch"].as_i64() == Some(st(ar, id).shield_epoch);
                if ok { self.on_spawn(ar, id, now) } else { vec![] }
            }
            "prepared" => {
                if !Self::cast_matches(&st(ar, id).ready, data) || !ar.a(id).alive() {
                    return vec![];
                }
                let c = st(ar, id).ready.clone().unwrap();
                if c.generation != ar.a(id).generation {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, slot_id(c.slot), c.start, c.dest, 0, 0)], ..Default::default() }.packet()];
                if c.slot == 1 {
                    let (ident, p) = Self::area_object(ar, id, 363201, c.dest);
                    packets.push(p);
                    ar.qc(id, now + 50, "area_start", json!({"old": ident, "dest": [c.dest.0, c.dest.1], "power": c.power.to_string()}));
                } else if c.slot == 10 {
                    packets.extend(ar.shoot(id, 363401, c.start, c.dest, now, c.power * dl("2.67"), Shot { school: School::Physical, ..Default::default() }));
                } else {
                    let mut c2 = c.clone();
                    c2.began = now;
                    stm(ar, id).channel = Some(c2);
                    if !ar.a(id).human() {
                        self.bot_beam_dest(ar, id, now);
                        packets.push(Packet::new(1603, W::default().u32(id).i16(c.dest.0 as i16).i16(c.dest.1 as i16).done()));
                    }
                    stm(ar, id).shield_epoch += 1;
                    packets.extend(ar.remove_buff(id, 363103, now, false));
                    let amount = ar.a(id).max_hp * dl(".3");
                    packets.extend(ar.add_shield(id, 363102, amount, now, None, None));
                    for b in CHANNEL_BUFFS {
                        packets.extend(ar.b(id, b, now, None));
                    }
                    for offset in (200..=4000).step_by(200) {
                        ar.qc(id, now + offset, "beam_tick", json!({"cast": c.serial}));
                    }
                    ar.qc(id, now + 1000, "enable_cancel", json!({"cast": c.serial}));
                    ar.qc(id, now + 4000, "channel_end", json!({"cast": c.serial}));
                }
                packets
            }
            "area_start" => {
                let old = data["old"].as_u64().unwrap_or(0) as u32;
                let dest = (data["dest"][0].as_f64().unwrap_or(0.0), data["dest"][1].as_f64().unwrap_or(0.0));
                ar.objects.shift_remove(&old);
                let (ident, p) = Self::area_object(ar, id, 363204, dest);
                for offset in (500..=3000).step_by(500) {
                    ar.qc(id, now + offset, "area_tick", json!({"dest": [dest.0, dest.1], "power": data["power"]}));
                }
                ar.qc(id, now + 3000, "area_end", json!({"ident": ident}));
                vec![super::super::protocol::removed(old), p]
            }
            "area_end" => {
                let ident = data["ident"].as_u64().unwrap_or(0) as u32;
                ar.objects.shift_remove(&ident);
                vec![super::super::protocol::removed(ident)]
            }
            "area_tick" => {
                let dest = (data["dest"][0].as_f64().unwrap_or(0.0), data["dest"][1].as_f64().unwrap_or(0.0));
                let power = super::super::num::ds(data["power"].as_str().unwrap_or("0"));
                let camp = ar.a(id).camp;
                let mut packets = Vec::new();
                for t in ar.ids() {
                    let ta = ar.a(t);
                    if !ta.alive() || ta.camp == camp || !ar.is_area_targetable(t) || dist(dest, ta.position_at(now)) > 144.0 {
                        continue;
                    }
                    packets.extend(ar.damage(id, power * dl(".75"), now, Dmg::to(t)).0);
                    if ar.has_buff(t, 363402, now) {
                        packets.extend(ar.b(id, 363203, now, Some(t)));
                    }
                    packets.extend(ar.b(id, 363206, now, Some(t)));
                }
                packets
            }
            "beam_tick" | "enable_cancel" | "channel_end" => {
                if !Self::cast_matches(&st(ar, id).channel, data) || !ar.a(id).alive() {
                    return vec![];
                }
                if kind == "channel_end" {
                    return self.interrupt(ar, id, now, false);
                }
                if kind == "enable_cancel" {
                    stm(ar, id).cancel_available = true;
                    return vec![self.cooldown(ar, id, 2, true), self.cooldown(ar, id, 2, false)];
                }
                let start = ar.a(id).position_at(now);
                let dest = if !ar.a(id).human() { self.bot_beam_dest(ar, id, now) } else { st(ar, id).channel.as_ref().unwrap().dest };
                let (dx, dy) = (dest.0 - start.0, dest.1 - start.1);
                let length = dx.hypot(dy);
                if length == 0.0 {
                    return vec![];
                }
                let power = st(ar, id).channel.as_ref().unwrap().power;
                let mut packets = vec![Scene { skills: vec![ar.skill_ev(id, 363501, start, dest, 0, 0)], ..Default::default() }.packet()];
                let camp = ar.a(id).camp;
                for t in ar.ids() {
                    let ta = ar.a(t);
                    if !ta.alive() || ta.camp == camp || !ar.is_area_targetable(t) {
                        continue;
                    }
                    let (tx, ty) = ta.position_at(now);
                    let (ax, ay) = (tx - start.0, ty - start.1);
                    let along = (ax * dx + ay * dy) / length;
                    let side = (-ax * dy + ay * dx) / length;
                    if (0f64.max(-along).max(along - 600.0)).hypot((side.abs() - 24.0).max(0.0)) <= TANK_CONTACT_RADIUS {
                        packets.extend(ar.damage(id, power * dl("1.25"), now, Dmg { target: Some(t), lifesteal: dl(".25"), ..Default::default() }).0);
                    }
                }
                packets
            }
            _ => vec![],
        }
    }

    fn bot_channel(&self, ar: &mut Arena, id: u32, dest: P, now: i64) -> Option<Packets> {
        if st(ar, id).channel.is_some() { Some(Self::aim_bot_channel(ar, id, dest, now)) } else { None }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot == 2 && st(ar, id).channel.is_some() && st(ar, id).cancel_available && ar.a(id).alive() {
            return self.interrupt(ar, id, now, false);
        }
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if !ar.geometry.inside(dest) || (start == dest && slot != 1) {
            return vec![];
        }
        let Some(row) = skill_row(slot_id(slot)) else { return vec![] };
        if slot == 1 && dist(start, dest) > row.i("iRange") as f64 {
            return vec![];
        }
        let base = if slot == 0 { ar.fire_interval(id, now) } else { row.i("iCoolTime") };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let power = ar.combat_stat(id, "iAttack", now);
        if slot == 0 {
            let mut p = ar.shoot(id, 363100, start, dest, now, power, Shot::physical_basic());
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        let (body, stopped) = prepare_displacement(ar, id, now, false, false);
        {
            let a = ar.am(id);
            a.position = if !stopped.is_empty() { body } else { start };
            a.motion = None;
        }
        let gen = ar.a(id).generation;
        let s = stm(ar, id);
        s.serial += 1;
        let serial = s.serial;
        s.ready = Some(Cast { serial, slot, start, dest, power, generation: gen, began: 0, beam_angle: None, beam_goal: None, beam_aim_at: None });
        ar.qc(id, now + row.i("iReadyTime"), "prepared", json!({"cast": serial}));
        let mut packets = vec![
            Scene { moves: vec![move_event(start, 0, 5, id)], skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, 0, 1)], ..Default::default() }.packet(),
            self.cooldown(ar, id, slot, false),
        ];
        packets.extend(stopped);
        packets
    }
}
