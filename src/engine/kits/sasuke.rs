//! Port of `server/sasuke_actions.py` (`SasukeActions` + `SasukeShadow`).
//! kit: 10000093 Sasuke

use super::super::arena::{Actor, Arena, Dmg, Ev, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, pyround, P};
use super::super::melee::{aimed, prepare_displacement};
use super::super::num::{dl, quantize, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, move_event, props, removed, skill_event};
use super::hulu::{spawn_summon, summon_info, summon_snapshot, summon_stats, turret};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 368100), (1, 368201), (2, 368301), (10, 368401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct CounterMark {
    target: u32,
    target_generation: u32,
    vector: P,
    end: i64,
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    slot: u8,
    skill: u32,
    dest: P,
    power: Dec,
    generation: u32,
    target: u32,
    target_generation: u32,
    vector: P,
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    generation: u32,
    power: Dec,
    hits: HashSet<(u32, u32)>,
    previous: i64,
    end: i64,
}

#[derive(Clone)]
struct ChainState {
    end: i64,
    visited: HashSet<(u32, u32)>,
}

#[derive(Clone)]
struct DotState {
    serial: u64,
    target: u32,
    target_generation: u32,
    power: Dec,
    generation: u32,
    template: i64,
    version: i64,
    chain_id: u64,
    end: i64,
    form: bool,
}

#[derive(Clone)]
struct ArrowCast {
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    dash: Option<DashCast>,
    counter: Option<CounterMark>,
    dots: HashMap<(u32, u32), DotState>,
    dot_by_serial: HashMap<u64, (u32, u32)>,
    chains: HashMap<u64, ChainState>,
    arrows: HashMap<u64, ArrowCast>,
    ward_count: i64,
    blocked_attacks: HashSet<(u32, u64)>,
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

pub struct Sasuke;

impl Sasuke {
    fn skill_for(ar: &Arena, id: u32, slot: u8, now: i64) -> u32 {
        if slot == 0 && ar.has_buff(id, 368301, now) {
            return 368310;
        }
        if slot == 2 && ar.has_buff(id, 368304, now) {
            return 368320;
        }
        if slot == 10 && ar.has_buff(id, 368404, now) {
            return 368410;
        }
        slot_id(slot)
    }

    fn resource_impl(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let old = ar.a(id).mp;
        let next = (old + delta).clamp(0, 100);
        ar.am(id).mp = next;
        if old != next {
            vec![Scene { mp: vec![W::default().u32(id).i32(next as i32).done()], ..Default::default() }.packet()]
        } else {
            vec![]
        }
    }

    fn visibility(ar: &mut Arena, id: u32, now: i64) {
        let unt = ar.has_buff(id, 368403, now) && !ar.buff_types(id, now).contains(&32);
        ar.am(id).info.extra.insert("untargetable".into(), json!(unt));
    }

    fn ward(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).ward_count = 3;
        ar.buff(id, 368414, now, None, None, None, false)
    }

    fn dot_target(ar: &Arena, id: u32, dot: &DotState, now: i64) -> Option<u32> {
        let target = dot.target;
        if !ar.has(target)
            || !ar.a(target).alive()
            || ar.a(target).generation != dot.target_generation
            || now >= dot.end
            || st(ar, id).dots.get(&(target, dot.target_generation)).map_or(true, |d| d.serial != dot.serial)
            || ar.a(target).buff_versions.get(&dot.template).copied() != Some(dot.version)
        {
            None
        } else {
            Some(target)
        }
    }

    fn dot_hit(ar: &mut Arena, id: u32, dot: &DotState, now: i64) -> Packets {
        let Some(target) = Self::dot_target(ar, id, dot, now) else {
            return vec![];
        };
        let prev = ar.damage_context;
        let ctx_id = ar.new_id(2) as u64;
        ar.damage_context = Some((id, ctx_id));
        let packets = ar
            .damage(id, dot.power * dl(".75"), now, Dmg { target: Some(target), school: School::Energy, periodic: true, ..Default::default() })
            .0;
        ar.damage_context = prev;
        packets
    }

    fn ignite(
        ar: &mut Arena,
        id: u32,
        target: u32,
        power: Dec,
        now: i64,
        generation: u32,
        chain_opt: Option<u64>,
        form: bool,
    ) -> Packets {
        if !ar.a(target).alive() {
            return vec![];
        }
        let key = (target, ar.a(target).generation);
        let chain_id = match chain_opt {
            Some(cid) => cid,
            None => {
                let cid = next_serial(ar, id);
                stm(ar, id).chains.insert(cid, ChainState { end: now + 12000, visited: HashSet::new() });
                cid
            }
        };
        let Some(chain_end) = st(ar, id).chains.get(&chain_id).map(|c| c.end) else {
            return vec![];
        };
        if now >= chain_end || st(ar, id).chains.get(&chain_id).map_or(true, |c| c.visited.contains(&key)) {
            return vec![];
        }
        stm(ar, id).chains.get_mut(&chain_id).unwrap().visited.insert(key);
        let (template, spread) = if form { (368311, 368312) } else { (368102, 368103) };
        let mut packets = Vec::new();
        for t in [368102, 368103, 368311, 368312] {
            packets.extend(ar.remove_buff(target, t, now, false));
        }
        let duration = 4000.min(chain_end - now);
        packets.extend(ar.buff(id, template, now, Some(target), Some(duration), None, false));
        packets.extend(ar.buff(id, spread, now, Some(target), Some(duration), None, false));
        if !ar.has_buff(target, template, now) {
            return packets;
        }
        let ver = ar.a(target).buff_versions.get(&template).copied().unwrap_or(0);
        let serial = next_serial(ar, id);
        let dot = DotState {
            serial,
            target,
            target_generation: key.1,
            power,
            generation,
            template,
            version: ver,
            chain_id,
            end: now + duration,
            form,
        };
        stm(ar, id).dots.insert(key, dot.clone());
        stm(ar, id).dot_by_serial.insert(serial, key);
        packets.extend(Self::dot_hit(ar, id, &dot, now));
        ar.qc(id, now + 1000, "sasuke_dot", json!([serial, 1]));
        ar.qc(id, now + 250, "sasuke_spread", json!(serial));
        packets
    }

    fn hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, power: Dec, now: i64, generation: u32) -> Packets {
        let mut packets = ar.damage(id, raw, now, Dmg { target: Some(target), school: School::Energy, ..Default::default() }).0;
        packets.extend(Self::ignite(ar, id, target, power, now, generation, None, false));
        packets
    }
}

impl Kit for Sasuke {
    fn name(&self) -> &'static str { "SasukeActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = Self::skill_for(ar, id, slot, ar.clock());
        let end = if matches!(skill, 368320 | 368410) {
            0
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64
        };
        let body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_impl(ar, id, delta))
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.ready = None;
        s.dash = None;
        s.counter = None;
        s.ward_count = 0;
        s.blocked_attacks.clear();
        ar.am(id).mp = 100;
        ar.am(id).info.extra.remove("untargetable");
        let gen = ar.a(id).generation;
        ar.qc(id, now + 1000, "sasuke_energy", json!(gen));
        let mut packets = ar.buff(id, 368101, now, None, None, None, false);
        packets.push(Scene { mp: vec![W::default().u32(id).i32(100).done()], ..Default::default() }.packet());
        for (slot, _) in SLOTS {
            packets.push(self.cooldown(ar, id, slot, true));
        }
        packets
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, now: i64, _expired: bool, existed: bool) -> Packets {
        let mut packets = Vec::new();
        if template == 368403 {
            Self::visibility(ar, id, now);
            if existed && ar.a(id).alive() {
                packets.extend(Self::ward(ar, id, now));
            }
        }
        if template == 368414 {
            stm(ar, id).ward_count = 0;
        }
        if template == 368401 && existed && ar.a(id).alive() {
            packets.extend(ar.buff(id, 368408, now, None, None, None, false));
        }
        if matches!(template, 368301 | 368304 | 368404) {
            let slot = if template == 368301 { 0 } else if template == 368304 { 2 } else { 10 };
            packets.push(self.cooldown(ar, id, slot, true));
        }
        packets
    }

    fn block_hit(
        &self,
        ar: &mut Arena,
        id: u32,
        key: (u32, u64),
        amount: Dec,
        now: i64,
        basic: bool,
        periodic: bool,
        source: u32,
    ) -> (bool, Packets) {
        if amount <= Dec::ZERO {
            return (false, vec![]);
        }
        if st(ar, id).blocked_attacks.contains(&key) {
            return (true, vec![]);
        }
        if basic && ar.has_buff(id, 368401, now) && ar.has(source) {
            stm(ar, id).blocked_attacks.insert(key);
            let mut packets = ar.remove_buff(id, 368401, now, false);
            packets.extend(ar.remove_buff(id, 368406, now, false));
            let pos = ar.a(id).position_at(now);
            let (origin, endpoint) = if let Some(fl) = &ar.current_flight {
                (fl.start, fl.end)
            } else {
                (ar.a(source).position_at(now), pos)
            };
            let mut vector = (endpoint.0 - origin.0, endpoint.1 - origin.1);
            if vector == (0.0, 0.0) {
                vector = (1.0, 0.0);
            }
            stm(ar, id).counter = Some(CounterMark {
                target: source,
                target_generation: ar.a(source).generation,
                vector,
                end: now + 3000,
            });
            for t in [368403, 368404] {
                packets.extend(ar.buff(id, t, now, None, None, None, false));
            }
            packets.extend(ar.buff(id, 368405, now, Some(source), None, None, false));
            let rem = (ar.a(id).cooldowns.get(&1).copied().unwrap_or(0) - now).max(0);
            ar.am(id).cooldowns.insert(1, now + pyround(rem as f64 * 0.25));
            let hp = dl(".001").max(quantize(ar.a(id).max_hp * dl(".00001")));
            let stats = summon_stats(ar, id, now, &[("iHp", hp.to_string())]);
            let name = ar.a(id).info.name.clone();
            let tank_id = ar.a(id).info.tank_id;
            let info = summon_info(ar, id, 368402, tank_id, &name, &[("source_generation", json!(ar.a(id).generation))]);
            let shadow_id = ar.new_id(5);
            let camp = ar.a(id).camp;
            spawn_summon(ar, shadow_id, info, camp, pos, &SasukeShadow, stats, false);
            Self::visibility(ar, id, now);
            packets.push(summon_snapshot(ar, shadow_id, 368402, 0, now));
            packets.extend(SasukeShadow.on_spawn(ar, shadow_id, now));
            packets.push(self.cooldown(ar, id, 1, false));
            packets.push(self.cooldown(ar, id, 10, true));
            return (true, packets);
        }
        if !periodic && st(ar, id).ward_count > 0 && ar.has_buff(id, 368414, now) {
            stm(ar, id).ward_count -= 1;
            stm(ar, id).blocked_attacks.insert(key);
            let pkts = if st(ar, id).ward_count == 0 { ar.remove_buff(id, 368414, now, false) } else { vec![] };
            return (true, pkts);
        }
        (false, vec![])
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some() || st(ar, id).dash.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(r) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(r.skill).done()));
        }
        if stm(ar, id).dash.take().is_some() {
            let pos = ar.stop_position(id, now, None);
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
            packets.push(Scene { moves: vec![move_event(pos, 0, 5, id)], ..Default::default() }.packet());
            packets.extend(ar.remove_buff(id, 368201, now, false));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        if (st(ar, id).ready.is_some() || st(ar, id).dash.is_some())
            && buff(template).map_or(false, |r| matches!(r.i("nEffectType"), 30 | 35 | 66))
        {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        Self::visibility(ar, id, now);
        let live: HashSet<(u32, u64)> = ar
            .pending
            .iter()
            .filter_map(|p| match &p.ev {
                Ev::Actor(_, Kind::Flight(f)) => f.context_key(),
                _ => None,
            })
            .collect();
        let s = stm(ar, id);
        s.dots.retain(|_, v| v.end > now);
        s.blocked_attacks.retain(|k| live.contains(k));
        let sealed = st(ar, id).ready.as_ref().map_or(false, |r| ar.skill_sealed(id, r.slot, now));
        if sealed {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template != 368310 {
            return vec![];
        }
        Self::ignite(ar, id, target, f.power, now, f.source_generation, None, true)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "sasuke_energy" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                ar.qc(id, now + 1000, "sasuke_energy", json!(gen));
                Self::resource_impl(ar, id, 2)
            }
            "sasuke_dot" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(&key) = st(ar, id).dot_by_serial.get(&serial) else {
                    return vec![];
                };
                let Some(dot) = st(ar, id).dots.get(&key).cloned().filter(|d| d.serial == serial) else {
                    return vec![];
                };
                let packets = Self::dot_hit(ar, id, &dot, now);
                if index < 3 && Self::dot_target(ar, id, &dot, now).is_some() {
                    ar.qc(id, now + 1000, "sasuke_dot", json!([serial, index + 1]));
                }
                packets
            }
            "sasuke_spread" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(&key) = st(ar, id).dot_by_serial.get(&serial) else {
                    return vec![];
                };
                let Some(dot) = st(ar, id).dots.get(&key).cloned().filter(|d| d.serial == serial) else {
                    return vec![];
                };
                let Some(target) = Self::dot_target(ar, id, &dot, now) else {
                    return vec![];
                };
                let mut packets = Vec::new();
                let pos = ar.a(target).position_at(now);
                for enemy in ar.enemies(id, true) {
                    if (ar.a(enemy).info.npc() && !dot.form) || dist(pos, ar.a(enemy).position_at(now)) > 144.0 {
                        continue;
                    }
                    packets.extend(Self::ignite(ar, id, enemy, dot.power, now, dot.generation, Some(dot.chain_id), dot.form));
                }
                if now + 900 < dot.end {
                    ar.qc(id, now + 900, "sasuke_spread", json!(serial));
                }
                packets
            }
            "sasuke_ready" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone().filter(|c| c.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let start = ar.a(id).position_at(now);
                let mut packets = ar.sync_speed(id, now);
                packets.push(Scene { skills: vec![skill_event(cast.skill, start, cast.dest, cast.target, id, 0)], ..Default::default() }.packet());
                if cast.skill == 368201 {
                    let end = aimed(start, cast.dest, 432.0, true);
                    let duration = ar.set_motion(id, start, end, 960, now, 3, false);
                    ar.am(id).forced_until = now + duration;
                    let dash_serial = next_serial(ar, id);
                    stm(ar, id).dash = Some(DashCast {
                        serial: dash_serial,
                        generation: ar.a(id).generation,
                        power: cast.power,
                        hits: HashSet::new(),
                        previous: now,
                        end: now + duration,
                    });
                    packets.extend(ar.buff(id, 368201, now, None, None, None, false));
                    let m_end = ar.a(id).motion.map(|m| m.1).unwrap_or(end);
                    packets.push(Scene { moves: vec![move_event(m_end, 960, 3, id)], ..Default::default() }.packet());
                    ar.qc(id, now + 20.min(duration), "sasuke_dash", json!(dash_serial));
                } else if cast.skill == 368320 {
                    for tmpl in [368320u32, 368323] {
                        let (ident, pkt) = ar.add_object(id, tmpl, cast.dest);
                        packets.push(pkt);
                        ar.q(id, now + if tmpl == 368320 { 500 } else { 800 }, Kind::ObjectExpire(ident));
                    }
                    let arrow_id = next_serial(ar, id);
                    stm(ar, id).arrows.insert(arrow_id, ArrowCast { dest: cast.dest, power: cast.power, generation: cast.generation });
                    ar.qc(id, now + 500, "sasuke_arrow_art", json!(arrow_id));
                    ar.qc(id, now + 800, "sasuke_arrow_hit", json!(arrow_id));
                } else {
                    if !ar.has(cast.target)
                        || !ar.a(cast.target).alive()
                        || ar.a(cast.target).generation != cast.target_generation
                    {
                        return packets;
                    }
                    let pos = ar.a(cast.target).position_at(now);
                    let (dx, dy) = cast.vector;
                    let length = dx.hypot(dy);
                    let raw_dest = (pyround(pos.0 - 72.0 * dx / length) as f64, pyround(pos.1 - 72.0 * dy / length) as f64);
                    let dest = ar.blink_destination(id, start, raw_dest);
                    {
                        let a = ar.am(id);
                        a.position = dest;
                        a.motion = None;
                        a.forced_until = now;
                    }
                    packets.push(Scene { moves: vec![move_event(dest, 0, 5, id)], ..Default::default() }.packet());
                    packets.extend(Self::hit(ar, id, cast.target, cast.power * Dec::from(2), cast.power, now, cast.generation));
                    packets.extend(ar.buff(id, 368412, now, Some(cast.target), None, None, false));
                    packets.extend(ar.buff(id, 368415, now, Some(cast.target), None, None, false));
                    packets.extend(ar.buff(id, 368413, now, None, None, None, false));
                    packets.extend(Self::resource_impl(ar, id, 30));
                }
                packets
            }
            "sasuke_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone().filter(|d| d.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let mut packets = Vec::new();
                for target in ar.enemies(id, false) {
                    let key = (target, ar.a(target).generation);
                    if st(ar, id).dash.as_ref().map_or(true, |d| d.hits.contains(&key))
                        || ar.actor_contact(start, end, target, cast.previous, now, 36.0).is_none()
                    {
                        continue;
                    }
                    if let Some(d) = stm(ar, id).dash.as_mut() {
                        d.hits.insert(key);
                    }
                    packets.extend(Self::hit(ar, id, target, cast.power * dl("2.06"), cast.power, now, cast.generation));
                    packets.extend(ar.buff(id, 368203, now, Some(target), None, None, false));
                    if ar.has_buff(target, 368305, now) {
                        packets.extend(ar.buff(id, 368204, now, Some(target), None, None, false));
                    }
                    packets.extend(ar.restore_hp(id, cast.power, now));
                    packets.extend(Self::resource_impl(ar, id, 20));
                }
                let m_end = ar.a(id).motion.map(|m| m.3);
                if m_end.map_or(true, |me| now >= cast.end.min(me)) {
                    stm(ar, id).dash = None;
                    packets.extend(ar.remove_buff(id, 368201, now, false));
                } else {
                    let due = (now + 20).min(cast.end).min(m_end.unwrap());
                    if let Some(d) = stm(ar, id).dash.as_mut() {
                        d.previous = now;
                    }
                    ar.qc(id, due, "sasuke_dash", json!(serial));
                }
                packets
            }
            "sasuke_arrow_art" => {
                let arrow_id = data.as_u64().unwrap_or(0);
                let Some(dest) = st(ar, id).arrows.get(&arrow_id).map(|a| a.dest) else {
                    return vec![];
                };
                let mut packets = Vec::new();
                for (tmpl, life) in [(368321u32, 1000i64), (368322, 300)] {
                    let (ident, pkt) = ar.add_object(id, tmpl, dest);
                    packets.push(pkt);
                    ar.q(id, now + life, Kind::ObjectExpire(ident));
                }
                packets
            }
            "sasuke_arrow_hit" => {
                let arrow_id = data.as_u64().unwrap_or(0);
                let Some(cast) = stm(ar, id).arrows.remove(&arrow_id) else {
                    return vec![];
                };
                let mut packets = Vec::new();
                for target in ar.enemies(id, true) {
                    if dist(cast.dest, ar.a(target).position_at(now)) <= 192.0 {
                        packets.extend(Self::hit(ar, id, target, cast.power * dl("3.87"), cast.power, now, cast.generation));
                    }
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target_id: u32, now: i64) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10) || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) {
            return vec![];
        }
        let skill = Self::skill_for(ar, id, slot, now);
        if !matches!(skill, 368320 | 368410) && ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if (matches!(slot, 0 | 1) && start == dest) || (skill == 368301 && ar.a(id).mp < 100) {
            return vec![];
        }
        if skill == 368320 && (!ar.geometry.inside(dest) || dist(start, dest) > 600.0) {
            return vec![];
        }
        if skill == 368410 {
            let Some(mark) = st(ar, id).counter.clone() else {
                return vec![];
            };
            let t = mark.target;
            if !ar.has(t)
                || !ar.enemies(id, false).contains(&t)
                || ar.a(t).generation != mark.target_generation
                || !ar.has_buff(t, 368405, now)
                || ar.a(t).buff_sources.get(&368405) != Some(&id)
                || mark.end <= now
                || dist(start, ar.a(t).position_at(now)) > 720.0
                || (target_id != 0 && target_id != t)
                || !team_visible(ar, id, t, now)
            {
                return vec![];
            }
        }
        let mut packets = ar.remove_buff(id, 368403, now, false);
        let power = ar.combat_stat(id, "iEgAtk", now);
        if !matches!(skill, 368320 | 368410) {
            let base = match slot {
                0 => ar.fire_interval(id, now),
                1 => 6000,
                2 => 20000,
                10 => 8000,
                _ => 0,
            };
            let cd = now + ar.skill_cooldown(id, base, Some(slot));
            ar.am(id).cooldowns.insert(slot, cd);
        }
        if slot == 0 {
            packets.extend(ar.shoot(id, (skill) as i64, start, dest, now, power, Shot { school: School::Energy, basic: true, power: Some(power), ..Default::default() }));
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if matches!(skill, 368201 | 368320 | 368410) {
            let duration = if skill == 368201 { 100 } else { 50 };
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let pos = if stopped.is_empty() { start } else { body };
            ar.am(id).position = pos;
            ar.am(id).motion = None;
            let serial = next_serial(ar, id);
            let mut rc = ReadyCast {
                serial,
                slot,
                skill,
                dest,
                power,
                generation: ar.a(id).generation,
                target: 0,
                target_generation: 0,
                vector: (1.0, 0.0),
            };
            if skill == 368410 {
                if let Some(c) = stm(ar, id).counter.take() {
                    rc.target = c.target;
                    rc.target_generation = c.target_generation;
                    rc.vector = c.vector;
                }
                stm(ar, id).ready = Some(rc);
                packets.extend(ar.remove_buff(id, 368404, now, false));
            } else if skill == 368320 {
                stm(ar, id).ready = Some(rc);
                packets.extend(ar.remove_buff(id, 368304, now, false));
            } else {
                stm(ar, id).ready = Some(rc);
            }
            packets.push(Scene { skills: vec![skill_event(skill, start, dest, 0, id, duration as u8)], ..Default::default() }.packet());
            ar.qc(id, now + duration, "sasuke_ready", json!(serial));
            packets.extend(ar.sync_speed(id, now));
            packets.push(self.cooldown(ar, id, slot, true));
            packets.extend(stopped);
            return packets;
        }
        packets.push(Scene { skills: vec![skill_event(skill, start, dest, 0, id, 0)], ..Default::default() }.packet());
        if skill == 368401 {
            packets.extend(ar.buff(id, 368401, now, None, None, None, false));
            packets.extend(ar.buff(id, 368406, now, None, None, None, false));
        } else {
            packets.extend(Self::resource_impl(ar, id, -100));
            for t in [368301, 368302, 368304] {
                packets.extend(ar.buff(id, t, now, None, None, None, false));
            }
            let gen = ar.a(id).generation;
            for target in ar.enemies(id, true) {
                if dist(start, ar.a(target).position_at(now)) > 192.0 {
                    continue;
                }
                packets.extend(Self::hit(ar, id, target, power * dl("2.46"), power, now, gen));
                packets.extend(ar.buff(id, 368305, now, Some(target), None, None, false));
                packets.extend(ar.buff(id, 368306, now, Some(target), None, None, false));
            }
            packets.push(self.cooldown(ar, id, 0, true));
        }
        packets.push(self.cooldown(ar, id, slot, true));
        packets
    }
}

struct SasukeShadow;

impl Kit for SasukeShadow {
    fn name(&self) -> &'static str { "SasukeShadow" }
    fn no_speed_sync(&self) -> bool { true }
    fn slots(&self) -> &'static [u8] { &[] }
    fn cast(&self, _: &mut Arena, _: u32, _: u8, _: P, _: P, _: u32, _: i64) -> Packets { vec![] }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.qc(id, now + 3000, "sasuke_shadow_end", json!(null));
        vec![]
    }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, now: i64) -> Packets {
        if was_alive && !ar.a(id).alive() {
            let pos = ar.a(id).position_at(now);
            vec![
                Scene { skills: vec![skill_event(368421, pos, pos, 0, id, 0)], ..Default::default() }.packet(),
                removed(id),
            ]
        } else {
            vec![]
        }
    }

    fn respawn_override(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Option<Packets> { Some(turret::respawn(ar, id, now, generation)) }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, _data: &Value) -> Packets {
        if kind == "sasuke_shadow_end" && ar.a(id).alive() {
            ar.commit_hp(id, Dec::ZERO, now, false)
        } else {
            vec![]
        }
    }
}
