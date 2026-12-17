//! Port of `server/phoenix_actions.py`.
//! kit: 10000059 Phoenix

use super::super::arena::{Actor, Arena, Dmg, Shot};
use super::super::data::Row;
use super::super::geometry::{dist, point_at, P};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{move_event, Packet, Packets, Scene};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 334010), (1, 334021), (2, 334031), (10, 334041)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    previous: i64,
    end: i64,
    power: Dec,
    hits: HashSet<(u32, u32)>,
    second: bool,
    recast_granted: bool,
}

#[derive(Clone)]
struct EggCast {
    serial: u64,
    id: u32,
    pos: P,
    power: Dec,
}

#[derive(Clone)]
struct BurnMark {
    serial: u64,
    target: u32,
    target_generation: u32,
    end: i64,
    version: i64,
}

#[derive(Clone)]
struct TrailArea {
    id: u32,
    pos: P,
    power: Dec,
    end: i64,
}

#[derive(Default)]
struct State {
    serial: u64,
    dash: Option<DashCast>,
    egg: Option<EggCast>,
    e_second_until: i64,
    burns: HashMap<(u32, u32), BurnMark>,
    trail_hits: HashMap<(u32, u32), i64>,
    trails: HashMap<u64, TrailArea>,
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

pub struct Phoenix;

impl Phoenix {
    fn burn(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let fake: Row = std::sync::Arc::new(HashMap::from([("nEffectType".into(), "201".into())]));
        if !ar.a(target).alive() || ar.a(target).kit.reject_buff(ar, target, &fake, id, now) {
            return vec![];
        }
        let tgen = ar.a(target).generation;
        let key = (target, tgen);
        let cur_before = ar.a(target).buff_versions.get(&334111).copied();
        let fresh = match st(ar, id).burns.get(&key) {
            None => true,
            Some(m) => m.end < now || cur_before != Some(m.version),
        };
        let mut packets = ar.b(id, 334111, now, Some(target));
        packets.extend(ar.b(id, 334112, now, Some(target)));
        if !ar.has_buff(target, 334111, now) {
            return packets;
        }
        let ver = ar.a(target).buff_versions.get(&334111).copied().unwrap_or(0);
        if fresh {
            let serial = next_serial(ar, id);
            stm(ar, id).burns.insert(
                key,
                BurnMark {
                    serial,
                    target,
                    target_generation: tgen,
                    end: now + 2000,
                    version: ver,
                },
            );
            ar.qc(id, now + 1000, "phoenix_burn", json!([target, tgen, serial]));
        } else if let Some(m) = stm(ar, id).burns.get_mut(&key) {
            m.end = now + 2000;
            m.version = ver;
        }
        packets
    }

    fn hurt(ar: &mut Arena, id: u32, target: u32, raw: Dec, now: i64, periodic: bool) -> Packets {
        let (mut packets, _) = ar.damage(
            id,
            raw,
            now,
            Dmg {
                target: Some(target),
                school: School::Energy,
                periodic,
                ..Default::default()
            },
        );
        if ar.a(target).alive() {
            packets.extend(Self::burn(ar, id, target, now));
        }
        packets
    }

    fn end_dash(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if stm(ar, id).dash.take().is_none() {
            return vec![];
        }
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
        }
        let mut packets = vec![Scene {
            moves: vec![move_event(pos, 0, 5, id)],
            ..Default::default()
        }
        .packet()];
        for t in [334210, 334211, 334212, 334252, 334261] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn end_egg(ar: &mut Arena, id: u32, now: i64, success: bool) -> Packets {
        let Some(cast) = stm(ar, id).egg.take() else {
            return vec![];
        };
        let mut packets = ar.remove_object(cast.id, false);
        for t in [334301, 334303, 334304, 334305, 334307] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.push(ar.shield_packet(id, now));
        if success && ar.a(id).alive() {
            let heal = ar.a(id).max_hp * d(5);
            packets.extend(ar.restore_hp(id, heal, now));
            packets.extend(ar.b(id, 334333, now, None));
            ar.am(id).cooldowns.insert(1, now);
            ar.am(id).cooldowns.insert(10, now);
            packets.push(Phoenix.cooldown(ar, id, 1, false));
            packets.push(Phoenix.cooldown(ar, id, 10, false));
            let my_camp = ar.a(id).camp;
            for tid in ar.ids() {
                if ar.a(tid).alive()
                    && ar.a(tid).camp != my_camp
                    && dist(cast.pos, ar.a(tid).position_at(now)) <= 288.0
                {
                    packets.extend(ar.b(id, 334332, now, Some(tid)));
                }
            }
        } else {
            packets.extend(ar.b(id, 334321, now, None));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}

impl Kit for Phoenix {
    fn name(&self) -> &'static str {
        "PhoenixActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let second = slot == 1 && st(ar, id).e_second_until > ar.clock();
        let skill = if second { 334023 } else { slot_id(slot) };
        let end = if second { 0 } else { ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) };
        ar.cooldown_packet(id, skill, slot, end, changed)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.b(id, 334101, now, None);
        packets.push(self.cooldown(ar, id, 1, true));
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.egg.is_some() || s.dash.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.egg.is_some() || s.dash.is_some()
    }

    fn on_shield_break(&self, ar: &mut Arena, id: u32, template: i64, now: i64) -> Packets {
        if template == 334304 {
            Self::end_egg(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Self::end_dash(ar, id, now);
        if !ar.a(id).alive() {
            packets.extend(Self::end_egg(ar, id, now, false));
            stm(ar, id).e_second_until = 0;
        }
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).e_second_until != 0 && now >= st(ar, id).e_second_until {
            stm(ar, id).e_second_until = 0;
            packets.extend(ar.remove_buff(id, 334232, now, false));
            packets.push(self.cooldown(ar, id, 1, true));
            packets.push(self.cooldown(ar, id, 1, false));
        }
        stm(ar, id).trail_hits.retain(|_, end| *end > now);
        packets
    }

    fn e_second_until(&self, ar: &Arena, id: u32) -> i64 {
        st(ar, id).e_second_until
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "phoenix_burn" => {
                let target = data[0].as_u64().unwrap_or(0) as u32;
                let tgen = data[1].as_u64().unwrap_or(0) as u32;
                let serial = data[2].as_u64().unwrap_or(0);
                let Some(mark) = st(ar, id).burns.get(&(target, tgen)).cloned() else {
                    return vec![];
                };
                if mark.serial != serial
                    || !ar.actors.contains_key(&mark.target)
                    || !ar.a(mark.target).alive()
                    || ar.a(mark.target).generation != mark.target_generation
                    || ar.a(mark.target).buff_versions.get(&334111).copied() != Some(mark.version)
                {
                    return vec![];
                }
                let raw = ar.a(mark.target).max_hp * dl(".03");
                let (packets, _) = ar.damage(
                    id,
                    raw,
                    now,
                    Dmg {
                        target: Some(mark.target),
                        school: School::Energy,
                        periodic: true,
                        ..Default::default()
                    },
                );
                if now + 1000 <= mark.end {
                    ar.qc(id, now + 1000, "phoenix_burn", data.clone());
                }
                packets
            }
            "phoenix_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                if ar.a(id).motion.is_none() {
                    return Self::end_dash(ar, id, now);
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let my_camp = ar.a(id).camp;
                let mut packets = Vec::new();
                for tid in ar.ids() {
                    let key = (tid, ar.a(tid).generation);
                    let already = st(ar, id)
                        .dash
                        .as_ref()
                        .map_or(true, |d| d.hits.contains(&key));
                    if ar.a(tid).alive()
                        && ar.a(tid).camp != my_camp
                        && !already
                        && !ar.is_untargetable(tid)
                        && ar.actor_contact(start, end, tid, cast.previous, now, 60.0).is_some()
                    {
                        if let Some(d) = stm(ar, id).dash.as_mut() {
                            d.hits.insert(key);
                        }
                        packets.extend(Self::hurt(ar, id, tid, cast.power * dl("1.38"), now, false));
                        let grant = st(ar, id)
                            .dash
                            .as_ref()
                            .map_or(false, |d| !d.second && !d.recast_granted);
                        if grant {
                            if let Some(d) = stm(ar, id).dash.as_mut() {
                                d.recast_granted = true;
                            }
                            stm(ar, id).e_second_until = now + 3000;
                            packets.extend(ar.b(id, 334232, now, None));
                            packets.push(self.cooldown(ar, id, 1, true));
                            packets.push(self.cooldown(ar, id, 1, false));
                        }
                    }
                }
                if now >= cast.end {
                    packets.extend(Self::end_dash(ar, id, now));
                    return packets;
                }
                if let Some(d) = stm(ar, id).dash.as_mut() {
                    d.previous = now;
                }
                ar.qc(id, (now + 20).min(cast.end), "phoenix_dash", json!(serial));
                packets
            }
            "phoenix_trail_create" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                let pos = ar.a(id).position_at(now);
                let (ident, pkt) = ar.add_object(id, 334241, pos);
                let area_serial = next_serial(ar, id);
                stm(ar, id).trails.insert(
                    area_serial,
                    TrailArea {
                        id: ident,
                        pos,
                        power: cast.power,
                        end: now + 3000,
                    },
                );
                ar.qc(id, now + 1000, "phoenix_trail", json!(area_serial));
                vec![
                    pkt,
                    Scene {
                        skills: vec![ar.skill_ev(id, 334022, pos, pos, id, 0)],
                        ..Default::default()
                    }
                    .packet(),
                ]
            }
            "phoenix_trail" => {
                let area_serial = data.as_u64().unwrap_or(0);
                let Some(area) = st(ar, id).trails.get(&area_serial).cloned() else {
                    return vec![];
                };
                let my_camp = ar.a(id).camp;
                let mut packets = Vec::new();
                for tid in ar.ids() {
                    let key = (tid, ar.a(tid).generation);
                    if ar.a(tid).alive()
                        && ar.a(tid).camp != my_camp
                        && dist(area.pos, ar.a(tid).position_at(now)) <= 72.0
                    {
                        if st(ar, id).trail_hits.get(&key).copied().unwrap_or(0) > now {
                            continue;
                        }
                        stm(ar, id).trail_hits.insert(key, now + 1000);
                        packets.extend(ar.b(id, 334251, now, Some(tid)));
                        packets.extend(Self::hurt(
                            ar,
                            id,
                            tid,
                            area.power * dl(".91"),
                            now,
                            true,
                        ));
                    }
                }
                if now < area.end {
                    ar.qc(id, now + 1000, "phoenix_trail", json!(area_serial));
                } else {
                    stm(ar, id).trails.remove(&area_serial);
                    packets.extend(ar.remove_object(area.id, false));
                }
                packets
            }
            "phoenix_egg" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).egg.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                let my_camp = ar.a(id).camp;
                let mut packets = Vec::new();
                for tid in ar.ids() {
                    if ar.a(tid).alive()
                        && ar.a(tid).camp != my_camp
                        && dist(cast.pos, ar.a(tid).position_at(now)) <= 288.0
                    {
                        packets.extend(Self::hurt(
                            ar,
                            id,
                            tid,
                            cast.power * dl(".88"),
                            now,
                            true,
                        ));
                        packets.extend(ar.b(id, 334312, now, Some(tid)));
                        packets.extend(ar.b(id, 334313, now, Some(tid)));
                    }
                }
                if index == 5 {
                    let survived = ar
                        .a(id)
                        .shields
                        .iter()
                        .any(|s| s.id == "334304" && s.remaining > Dec::ZERO);
                    packets.extend(Self::end_egg(ar, id, now, survived));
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
            || !ar.a(id).alive()
            || ar.skill_sealed(id, slot, now)
            || st(ar, id).egg.is_some()
        {
            return vec![];
        }
        if slot != 2 && ar.blocked(id, "attack", now) {
            return vec![];
        }
        let second = slot == 1 && st(ar, id).e_second_until > now;
        if !second && ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if (slot == 0 || slot == 1) && (!ar.geometry.inside(dest) || dest == start) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        if !second {
            let base_cd = match slot {
                0 => ar.fire_interval(id, now),
                1 => 6000,
                2 => 25000,
                10 => 8000,
                _ => 0,
            };
            let cd = ar.skill_cooldown(id, base_cd, Some(slot));
            ar.am(id).cooldowns.insert(slot, now + cd);
        }
        if slot == 0 {
            let mut packets = ar.shoot(
                id,
                334010,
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
        let mut packets = Vec::new();
        if slot == 1 {
            if second {
                stm(ar, id).e_second_until = 0;
                packets.extend(ar.remove_buff(id, 334232, now, false));
                packets.push(self.cooldown(ar, id, 1, true));
            }
            let d_to = point_at(start, dest, 432.0 / dist(start, dest));
            let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
            let origin = if !stopped.is_empty() { origin } else { start };
            let duration = ar.set_motion(id, origin, d_to, 600, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let serial = next_serial(ar, id);
            stm(ar, id).dash = Some(DashCast {
                serial,
                previous: now,
                end: now + duration,
                power,
                hits: HashSet::new(),
                second,
                recast_granted: false,
            });
            let mut offset = 144;
            while offset <= duration {
                ar.qc(id, now + offset, "phoenix_trail_create", json!(serial));
                offset += 144;
            }
            ar.qc(id, now + duration.min(20), "phoenix_dash", json!(serial));
            for t in [334210, if second { 334261 } else { 334211 }, 334212, 334252] {
                packets.extend(ar.buff(id, t, now, None, Some(duration), None, false));
            }
            packets.extend(stopped);
            let m_end = ar.a(id).motion.as_ref().map_or(origin, |m| m.1);
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(
                        id,
                        if second { 334023 } else { 334021 },
                        start,
                        m_end,
                        0,
                        0,
                    )],
                    moves: vec![move_event(m_end, 600, 3, id)],
                    ..Default::default()
                }
                .packet(),
            );
        } else if slot == 10 {
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 334041, start, start, id, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            let my_camp = ar.a(id).camp;
            for tid in ar.ids() {
                if ar.a(tid).alive()
                    && ar.a(tid).camp != my_camp
                    && dist(start, ar.a(tid).position_at(now)) <= 192.0
                {
                    packets.extend(Self::hurt(ar, id, tid, power * dl("2.14"), now, false));
                    packets.extend(ar.b(id, 334411, now, Some(tid)));
                    packets.extend(ar.b(id, 334412, now, Some(tid)));
                }
            }
        } else {
            packets.extend(Self::end_dash(ar, id, now));
            packets.extend(ar.b(id, 334301, now, None));
            let new_hp = Dec::ONE.max(ar.a(id).hp - ar.a(id).max_hp * dl(".5"));
            packets.extend(ar.commit_hp(id, new_hp, now, false));
            let (ident, pkt) = ar.add_object(id, 334306, start);
            let serial = next_serial(ar, id);
            stm(ar, id).egg = Some(EggCast {
                serial,
                id: ident,
                pos: start,
                power,
            });
            for index in 1..=5 {
                ar.qc(id, now + index * 500, "phoenix_egg", json!([serial, index]));
            }
            for t in [334303, 334305, 334307] {
                packets.extend(ar.b(id, t, now, None));
            }
            let sh = ar.a(id).max_hp * dl(".5");
            packets.extend(ar.add_shield(id, 334304, sh, now, None, Some(2500)));
            packets.push(pkt);
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 334031, start, start, id, 0)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}
