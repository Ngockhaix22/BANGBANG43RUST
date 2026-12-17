//! Port of `server/edwina_actions.py` (paid mobile E, projectile ward R and a persistent sword field).
//! kit: 10000066 Edwina

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::Row;
use super::super::geometry::{dist, P};
use super::super::melee::{aimed, in_strip, prepare_displacement};
use super::super::num::{dl, ds, Dec, School};
use super::super::protocol::{move_event, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 341100), (1, 341201), (2, 341301), (10, 341401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct Channel {
    serial: u64,
    slows: HashMap<(u32, u32), (i64, i64)>,
}

struct Ready {
    serial: u64,
    start: P,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    channel: Option<Channel>,
    ready: Option<Ready>,
    combat_end: Option<i64>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Edwina;

impl Edwina {
    fn res(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.in_stasis(id) {
            return vec![];
        }
        let max_mp = ar.a(id).stat_i("iMp");
        let old = ar.a(id).mp;
        let new_mp = (old + delta).clamp(0, max_mp);
        ar.am(id).mp = new_mp;
        if old != new_mp {
            vec![Scene { mp: vec![W::default().u32(id).i32(new_mp as i32).done()], ..Default::default() }.packet()]
        } else {
            vec![]
        }
    }

    fn end_channel(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).channel.is_none() {
            return vec![];
        }
        stm(ar, id).channel = None;
        let cd = ar.skill_cooldown(id, 1000, Some(1));
        ar.am(id).cooldowns.insert(1, now + cd);
        let mut packets = Vec::new();
        for t in [341201, 341202, 341203, 341204] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.push(self.cooldown(ar, id, 1, true));
        packets.push(self.cooldown(ar, id, 1, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}

impl Kit for Edwina {
    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        let s = st(ar, id);
        s.channel.is_some() || s.ready.is_some()
    }
    fn bot_is_channel(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).channel.is_some()
    }

    fn bot_desired_range(&self, ar: &Arena, id: u32, now: i64) -> Option<f64> {
        let a = ar.a(id);
        let aggressive = st(ar, id).channel.is_some()
            || a.mp >= 30
                && a.hp / a.max_hp.max(dl("1")) > dl(".4")
                && a.cooldowns.get(&1).copied().unwrap_or(0) <= now;
        Some(if aggressive { 90.0 } else { 340.0 })
    }

    fn name(&self) -> &'static str {
        "EdwinaActions"
    }

    fn resume_presentations(&self, ar: &Arena, id: u32, _viewer: u32, now: i64) -> Packets {
        let Some(r) = st(ar, id).ready.as_ref() else { return vec![] };
        let start = ar.a(id).position_at(now);
        vec![Scene { skills: vec![ar.skill_ev(id, slot_id(2), start, r.dest, 0, 1)], ..Default::default() }.packet()]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::res(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 1 && st(ar, id).channel.is_some() { 341221 } else { slot_id(slot) };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        ar.cooldown_packet(id, skill, slot, end, changed)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let max_mp = ar.a(id).stat_i("iMp");
        ar.am(id).mp = max_mp;
        stm(ar, id).combat_end = None;
        let gen = ar.a(id).generation;
        ar.qc(id, now + 1000, "edwina_idle", json!([gen]));
        let mut packets = Vec::new();
        for t in [341101, 341102, 341103, 341104] {
            packets.extend(ar.b(id, t, now, None));
        }
        packets.push(self.cooldown(ar, id, 1, true));
        packets
    }

    fn on_combat(&self, ar: &mut Arena, id: u32, now: i64) {
        if ar.a(id).alive() {
            stm(ar, id).combat_end = Some(now + 5000);
        }
    }

    fn block_hit(&self, ar: &mut Arena, id: u32, _key: (u32, u64), amount: Dec, now: i64, _basic: bool, _periodic: bool, _source: u32) -> (bool, Packets) {
        if amount > Dec::ZERO {
            self.on_combat(ar, id, now);
        }
        (false, vec![])
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        st(ar, id).ready.is_some() && ar.a(source).camp != ar.a(id).camp
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if ar.a(id).alive() {
            return vec![];
        }
        stm(ar, id).ready = None;
        ar.am(id).info.extra.remove("damage_immune");
        let mut packets = self.end_channel(ar, id, now);
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, _target: u32, _now: i64) -> Packets {
        if ar.a(id).alive() && f.source_generation == ar.a(id).generation {
            Self::res(ar, id, 5)
        } else {
            vec![]
        }
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "edwina_idle" => {
                if !ar.a(id).alive() || data[0].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 1000, kind, data.clone());
                let idle = {
                    let s = st(ar, id);
                    s.channel.is_none() && s.ready.is_none() && !ar.has_buff(id, 341401, now) && s.combat_end.map_or(true, |end| now >= end)
                };
                let mut packets = Vec::new();
                for t in [341111, 341112] {
                    if idle && !ar.has_buff(id, t, now) {
                        packets.extend(ar.b(id, t, now, None));
                    }
                    if !idle {
                        packets.extend(ar.remove_buff(id, t, now, false));
                    }
                }
                if idle {
                    let heal = ar.a(id).max_hp * dl(".03");
                    packets.extend(ar.restore_hp(id, heal, now));
                    packets.extend(Self::res(ar, id, 5));
                }
                packets
            }
            "edwina_aura" => {
                let serial = data["cast"].as_u64().unwrap_or(0);
                let index = data["index"].as_i64().unwrap_or(0);
                if st(ar, id).channel.as_ref().map(|c| c.serial) != Some(serial) || !ar.a(id).alive() {
                    return vec![];
                }
                if ar.a(id).mp < 10 {
                    return self.end_channel(ar, id, now);
                }
                let mut packets = Self::res(ar, id, -10);
                if index % 2 == 0 {
                    let start = ar.a(id).position_at(now);
                    for t in ar.enemies(id, true) {
                        if !ar.has(t) {
                            continue;
                        }
                        if dist(start, ar.a(t).position_at(now)) <= 144.0 {
                            let raw = ar.combat_stat(id, "iEgAtk", now) * dl("1.52");
                            packets.extend(ar.damage(id, raw, now, Dmg { target: Some(t), school: School::Energy, lifesteal: dl(".3"), ..Default::default() }).0);
                            let key = (t, ar.a(t).generation);
                            let count = st(ar, id)
                                .channel
                                .as_ref()
                                .and_then(|c| c.slows.get(&key).copied())
                                .filter(|&(_, end)| end >= now)
                                .map(|(c, _)| c)
                                .unwrap_or(0);
                            let next_stacks = (count + 1).min(2);
                            packets.extend(ar.buff(id, 341212, now, Some(t), Some(1000), Some(next_stacks), false));
                            if ar.has_buff(t, 341212, now) {
                                if let Some(ch) = stm(ar, id).channel.as_mut() {
                                    ch.slows.insert(key, (next_stacks, now + 1000));
                                }
                            }
                        }
                    }
                }
                ar.qc(id, now + 500, kind, json!({"cast": serial, "index": index + 1}));
                packets
            }
            "edwina_guard_heal" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let ver = data[1].as_i64().unwrap_or(0);
                if !ar.a(id).alive() || ar.a(id).generation != gen || ar.a(id).buff_versions.get(&341401).copied() != Some(ver) {
                    return vec![];
                }
                let heal = ar.a(id).max_hp * dl(".03");
                let mut p = ar.restore_hp(id, heal, now);
                p.extend(Self::res(ar, id, 10));
                p
            }
            "edwina_sword" => {
                if st(ar, id).ready.as_ref().map(|r| r.serial) != data["cast"].as_u64() || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).ready.take().unwrap();
                ar.am(id).info.extra.remove("damage_immune");
                let mut packets = ar.remove_buff(id, 341321, now, false);
                packets.push(Scene { skills: vec![ar.skill_ev(id, 341301, cast.start, cast.dest, 0, 0)], ..Default::default() }.packet());
                for t in ar.enemies(id, true) {
                    if !ar.has(t) {
                        continue;
                    }
                    if in_strip(ar.a(t).position_at(now), cast.start, cast.dest, 600.0, 150.0) {
                        packets.extend(ar.damage(id, cast.power * dl("2.23"), now, Dmg { target: Some(t), school: School::Energy, ..Default::default() }).0);
                    }
                }
                let (ident, packet) = ar.add_object(id, 341302, cast.start);
                packets.push(packet);
                let end = now + 6000;
                for index in 1..=12 {
                    ar.qc(
                        id,
                        now + index * 500,
                        "edwina_field",
                        json!({"id": ident, "start": [cast.start.0, cast.start.1], "dest": [cast.dest.0, cast.dest.1], "power": cast.power.to_string(), "generation": cast.generation, "end": end, "index": index}),
                    );
                }
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "edwina_field" => {
                let ident = data["id"].as_u64().unwrap_or(0) as u32;
                let start = (data["start"][0].as_f64().unwrap_or(0.0), data["start"][1].as_f64().unwrap_or(0.0));
                let dest = (data["dest"][0].as_f64().unwrap_or(0.0), data["dest"][1].as_f64().unwrap_or(0.0));
                let power = ds(data["power"].as_str().unwrap_or("0"));
                let gen = data["generation"].as_u64().unwrap_or(0) as u32;
                let end = data["end"].as_i64().unwrap_or(0);
                let index = data["index"].as_i64().unwrap_or(0);
                let mut packets = Vec::new();
                for t in ar.enemies(id, true) {
                    if !ar.has(t) {
                        continue;
                    }
                    if in_strip(ar.a(t).position_at(now), start, dest, 600.0, 150.0) {
                        packets.extend(ar.damage(id, power * dl(".82"), now, Dmg { target: Some(t), school: School::Energy, periodic: true, ..Default::default() }).0);
                        packets.extend(ar.buff(id, 341311, now, Some(t), Some(550), None, false));
                        packets.extend(ar.buff(id, 341312, now, Some(t), Some(550), None, false));
                    }
                }
                if ar.a(id).alive() && ar.a(id).generation == gen && in_strip(ar.a(id).position_at(now), start, dest, 600.0, 150.0) {
                    let dur = 550.min((end - now).max(1));
                    packets.extend(ar.buff(id, 341313, now, None, Some(dur), None, false));
                    if index % 2 == 0 {
                        let heal = ar.a(id).max_hp * dl(".03");
                        packets.extend(ar.restore_hp(id, heal, now));
                        packets.extend(Self::res(ar, id, 15));
                    }
                }
                if index == 12 {
                    packets.extend(ar.remove_object(ident, false));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || !ar.a(id).alive() || st(ar, id).ready.is_some() || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if slot != 10 && ar.blocked(id, "attack", now) {
            return vec![];
        }
        if slot == 1 && st(ar, id).channel.is_some() {
            return self.end_channel(ar, id, now);
        }
        if matches!(slot, 0 | 2 | 10) && (start == dest || !ar.geometry.inside(dest)) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 1000,
            2 => ar.skill_cooldown(id, 25000, Some(2)),
            _ => ar.skill_cooldown(id, 10000, Some(10)),
        };
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 0 {
            packets.extend(ar.shoot(id, 341100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() }));
            return packets;
        }
        if slot == 1 {
            if ar.a(id).mp < 10 {
                ar.am(id).cooldowns.insert(1, now);
                return vec![];
            }
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.channel = Some(Channel { serial: s.serial, slows: HashMap::new() });
                s.serial
            };
            for t in [341201, 341202, 341203, 341204] {
                packets.extend(ar.b(id, t, now, None));
            }
            ar.qc(id, now + 500, "edwina_aura", json!({"cast": serial, "index": 1}));
            packets.push(self.cooldown(ar, id, 1, true));
            return packets;
        }
        if slot == 10 {
            let endpoint = aimed(start, dest, 336.0, true);
            let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
            let origin = if !stopped.is_empty() { origin } else { start };
            let duration = ar.set_motion(id, origin, endpoint, 600, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let version = ar.a(id).buff_versions.get(&341401).copied().unwrap_or(0) + 1;
            let gen = ar.a(id).generation;
            for offset in (500..=2500).step_by(500) {
                ar.qc(id, now + offset, "edwina_guard_heal", json!([gen, version]));
            }
            for t in [341401, 341402, 341403, 341404] {
                packets.extend(ar.b(id, t, now, None));
            }
            packets.extend(stopped);
            let m1 = ar.a(id).motion.unwrap().1;
            packets.push(Scene { moves: vec![move_event(m1, 600, 3, id)], ..Default::default() }.packet());
            return packets;
        }
        let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
        let rdest = aimed(start, dest, 600.0, true);
        {
            let a = ar.am(id);
            a.position = if !stopped.is_empty() { origin } else { start };
            a.motion = None;
            a.info.extra.insert("damage_immune".into(), json!(true));
        }
        let gen = ar.a(id).generation;
        let serial = {
            let s = stm(ar, id);
            s.serial += 1;
            s.ready = Some(Ready { serial: s.serial, start, dest: rdest, power, generation: gen });
            s.serial
        };
        ar.qc(id, now + 500, "edwina_sword", json!({"cast": serial}));
        packets.extend(ar.buff(id, 341321, now, None, Some(500), None, false));
        packets.push(Scene { skills: vec![ar.skill_ev(id, 341301, start, rdest, 0, 1)], ..Default::default() }.packet());
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}
