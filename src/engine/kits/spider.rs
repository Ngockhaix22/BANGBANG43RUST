//! Port of `server/spider_actions.py`.
//! kit: 10000008 Spider

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::Row;
use super::super::geometry::{circle_contact, dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::num::{dl, ds, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 303100), (1, 303201), (2, 303301), (10, 303401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct WebObj {
    id: u32,
    pos: P,
    power: Dec,
    end: i64,
}

struct FieldObj {
    id: u32,
    pos: P,
    power: Dec,
    begin: i64,
    end: i64,
    previous: i64,
}

struct WebDot {
    serial: u64,
    end: i64,
    power: Dec,
    version: i64,
}

struct DashState {
    serial: u64,
    power: Dec,
    previous: i64,
    end: i64,
    hits: HashSet<(u32, u32)>,
}

struct PullWeb {
    target: u32,
    generation: u32,
    previous: i64,
    end: i64,
    rooted: bool,
}

struct State {
    r_count: i8,
    r_next_charge: i64,
    webs: IndexMap<u32, WebObj>,
    fields: IndexMap<u32, FieldObj>,
    web_dots: HashMap<(u32, u32), WebDot>,
    dash: Option<DashState>,
    pulls: HashMap<u64, PullWeb>,
    serial: u64,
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

pub struct Spider;

impl Spider {
    fn resource_impl(ar: &mut Arena, id: u32, amount: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let max_mp = ar.a(id).stat_i("iMp");
        let old = ar.a(id).mp;
        let new_mp = (old + amount).clamp(0, max_mp);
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

    fn web(ar: &mut Arena, id: u32, pos: P, power: Dec, now: i64) -> Packets {
        let (ident, packet) = ar.add_object(id, 303402, pos);
        stm(ar, id).webs.insert(
            ident,
            WebObj {
                id: ident,
                pos,
                power,
                end: now + 8000,
            },
        );
        ar.qc(id, now, "web_tick", json!({"token": ident}));
        vec![packet]
    }

    fn web_contact(ar: &mut Arena, id: u32, tid: u32, web_power: Dec, now: i64) -> Packets {
        let mut map = HashMap::new();
        map.insert("nEffectType".into(), "201".into());
        let dummy = Row::new(map);
        let tk = ar.a(tid).kit;
        if tk.reject_buff(ar, tid, &dummy, id, now) {
            return vec![];
        }
        let key = (tid, ar.a(tid).generation);
        let valid = st(ar, id).web_dots.get(&key).map_or(false, |dot| {
            dot.end >= now && ar.a(tid).buff_versions.get(&303403).copied() == Some(dot.version)
        });
        let mut packets = Vec::new();
        for tpl in [303403, 303404, 303405] {
            packets.extend(ar.b(id, tpl, now, Some(tid)));
        }
        packets.extend(ar.b(id, 303406, now, None));
        if !ar.has_buff(tid, 303403, now) || ar.a(tid).buff_sources.get(&303403) != Some(&id) {
            return packets;
        }
        let ver = ar.a(tid).buff_versions.get(&303403).copied().unwrap_or(0);
        if !valid {
            let serial = next_serial(ar, id);
            stm(ar, id).web_dots.insert(
                key,
                WebDot {
                    serial,
                    end: now + 2000,
                    power: web_power,
                    version: ver,
                },
            );
            ar.qc(
                id,
                now + 1000,
                "web_dot",
                json!({"tid": key.0, "gen": key.1, "serial": serial}),
            );
        }
        if let Some(dot) = stm(ar, id).web_dots.get_mut(&key) {
            dot.end = now + 2000;
            dot.power = web_power;
            dot.version = ver;
        }
        packets
    }

    fn clipped(ar: &Arena, start: P, dest: P) -> P {
        let mut d = ar.geometry.clamp_tank_position(dest);
        if let Some(wall) = ar.geometry.wall_contact(start, d, 36.0, &[], false) {
            d = point_at(start, d, (wall - 0.001).max(0.0));
        }
        (pyround(d.0) as f64, pyround(d.1) as f64)
    }
}

impl Kit for Spider {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn name(&self) -> &'static str {
        "SpiderActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State {
            r_count: 3,
            r_next_charge: 0,
            webs: IndexMap::new(),
            fields: IndexMap::new(),
            web_dots: HashMap::new(),
            dash: None,
            pulls: HashMap::new(),
            serial: 0,
        })
    }

    fn bot_is_dashing(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).dash.is_some()
    }

    fn bot_has_active_field(&self, ar: &Arena, id: u32) -> bool {
        !st(ar, id).fields.is_empty()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 && ar.has_buff(id, 303113, ar.clock()) {
            303131
        } else {
            slot_id(slot)
        };
        let s = st(ar, id);
        let count = if slot == 10 { s.r_count } else { -1 };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let next = if slot == 10 {
            s.r_next_charge.max(0) as u64
        } else {
            0
        };
        let mut body = props(skill, slot, count, end, next);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            body.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, body)
        }
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_impl(ar, id, delta))
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let max_mp = ar.a(id).stat_i("iMp");
        ar.am(id).mp = max_mp;
        let gen = ar.a(id).generation;
        ar.qc(id, now + 1000, "spider_regen", json!({"gen": gen}));
        let mut packets = vec![Scene {
            mp: vec![W::default().u32(id).i32(max_mp as i32).done()],
            ..Default::default()
        }
        .packet()];
        for tpl in [303101, 303102] {
            packets.extend(ar.b(id, tpl, now, None));
        }
        packets
    }

    fn after_remove_buff(
        &self,
        ar: &mut Arena,
        id: u32,
        template: i64,
        _now: i64,
        _expired: bool,
        _existed: bool,
    ) -> Packets {
        if template == 303113 {
            return vec![
                self.cooldown(ar, id, 0, true),
                self.cooldown(ar, id, 0, false),
            ];
        }
        vec![]
    }

    fn after_damage_dealt(
        &self,
        ar: &mut Arena,
        id: u32,
        _target: u32,
        lost: bool,
        _killed: bool,
        basic: bool,
        now: i64,
    ) -> Packets {
        if lost && !basic && ar.a(id).alive() {
            let mut packets = Vec::new();
            for tpl in [303121, 303122] {
                packets.extend(ar.b(id, tpl, now, None));
            }
            return packets;
        }
        vec![]
    }

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let next = st(ar, id).r_next_charge;
        if next != 0 && now >= next {
            while st(ar, id).r_count < 3 && now >= st(ar, id).r_next_charge {
                let cd = ar.skill_cooldown(id, 6000, None);
                let s = stm(ar, id);
                s.r_count += 1;
                s.r_next_charge += cd;
            }
            if st(ar, id).r_count == 3 {
                stm(ar, id).r_next_charge = 0;
            }
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).dash.is_some() {
            stm(ar, id).dash = None;
            for tpl in [303202, 303203] {
                packets.extend(ar.remove_buff(id, tpl, now, false));
            }
        }
        if !ar.a(id).alive() {
            let ids: Vec<u32> = st(ar, id)
                .webs
                .values()
                .map(|w| w.id)
                .chain(st(ar, id).fields.values().map(|f| f.id))
                .collect();
            for oid in ids {
                packets.extend(ar.remove_object(oid, false));
            }
            let s = stm(ar, id);
            s.webs.clear();
            s.fields.clear();
            s.web_dots.clear();
        }
        packets
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, tid: u32, now: i64) -> Packets {
        if f.template != 303131
            || !ar.a(id).alive()
            || !ar.a(tid).alive()
            || ar.a(id).generation != f.source_generation
        {
            return vec![];
        }
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return vec![];
        }
        let mut packets = ar.b(id, 303136, now, None);
        let a = ar.a(id).position_at(now);
        let b = ar.a(tid).position_at(now);
        let distance = dist(a, b);
        if distance <= 72.0 || ar.cc_immune(tid, now, false) {
            return packets;
        }
        let half = (distance - 72.0) / 2.0;
        let dest_self = Self::clipped(ar, a, point_at(a, b, half / distance));
        let dest_target = Self::clipped(ar, b, point_at(b, a, half / distance));
        for (actor_id, dest) in [(id, dest_self), (tid, dest_target)] {
            let origin = ar.a(actor_id).position_at(now);
            let duration = ar.set_motion(actor_id, origin, dest, 720, now, 3, false);
            let final_dest = ar.a(actor_id).motion.map(|m| m.1).unwrap_or(dest);
            ar.am(actor_id).forced_until = now + duration;
            let ak = ar.a(actor_id).kit;
            packets.extend(ak.interrupt(ar, actor_id, now, false));
            packets.push(
                Scene {
                    moves: vec![move_event(final_dest, 720, 3, actor_id)],
                    ..Default::default()
                }
                .packet(),
            );
            if actor_id == tid {
                for tpl in [303132, 303133, 303134, 303135] {
                    packets.extend(ar.buff(id, tpl, now, Some(tid), Some(duration), None, false));
                }
                let pserial = next_serial(ar, id);
                let tgen = ar.a(tid).generation;
                stm(ar, id).pulls.insert(
                    pserial,
                    PullWeb {
                        target: tid,
                        generation: tgen,
                        previous: now,
                        end: now + duration,
                        rooted: false,
                    },
                );
                ar.qc(
                    id,
                    now + 20_i64.min(duration),
                    "pull_web",
                    json!({"pull": pserial}),
                );
            }
        }
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "pull_web" {
            let pserial = data["pull"].as_u64().unwrap_or(0);
            let Some((tid, tgen, prev, end, rooted)) = st(ar, id)
                .pulls
                .get(&pserial)
                .map(|p| (p.target, p.generation, p.previous, p.end, p.rooted))
            else {
                return vec![];
            };
            if !ar.has(tid) || !ar.a(tid).alive() || ar.a(tid).generation != tgen || rooted {
                return vec![];
            }
            let start = ar.a(tid).position_at(prev);
            let cur = ar.a(tid).position_at(now);
            let web_positions: Vec<P> = st(ar, id).webs.values().map(|w| w.pos).collect();
            for wp in web_positions {
                if circle_contact(start, cur, wp, wp, 72.0).is_some() {
                    if let Some(p) = stm(ar, id).pulls.get_mut(&pserial) {
                        p.rooted = true;
                    }
                    return ar.b(id, 303141, now, Some(tid));
                }
            }
            if let Some(p) = stm(ar, id).pulls.get_mut(&pserial) {
                p.previous = now;
            }
            if now < end {
                ar.qc(id, (now + 20).min(end), "pull_web", json!({"pull": pserial}));
            } else {
                stm(ar, id).pulls.remove(&pserial);
            }
            return vec![];
        }
        if kind == "spider_regen" {
            let gen = data["gen"].as_u64().unwrap_or(0) as u32;
            if !ar.a(id).alive() || ar.a(id).generation != gen {
                return vec![];
            }
            ar.qc(id, now + 1000, "spider_regen", json!({"gen": gen}));
            let rec = ar.a(id).stat_i("iMpRecover");
            return Self::resource_impl(ar, id, rec);
        }
        if kind == "spider_shot" {
            let gen = data["gen"].as_u64().unwrap_or(0) as u32;
            if !ar.a(id).alive() || gen != ar.a(id).generation || ar.blocked(id, "attack", now) {
                return vec![];
            }
            let template = data["template"].as_i64().unwrap_or(0);
            let start = (
                data["start"][0].as_f64().unwrap_or(0.0),
                data["start"][1].as_f64().unwrap_or(0.0),
            );
            let dest = (
                data["dest"][0].as_f64().unwrap_or(0.0),
                data["dest"][1].as_f64().unwrap_or(0.0),
            );
            let power = ds(data["power"].as_str().unwrap_or("0"));
            let mult = if template == 303401 {
                dl("1.05")
            } else {
                dl("1.5")
            };
            return ar.shoot(
                id,
                template,
                start,
                dest,
                now,
                power * mult,
                Shot {
                    school: School::Energy,
                    basic: template == 303131,
                    power: Some(power),
                    ..Default::default()
                },
            );
        }
        if kind == "spider_dash" {
            let serial = data["dash"].as_u64().unwrap_or(0);
            let (power, prev, end) = match st(ar, id).dash.as_ref() {
                Some(d) if d.serial == serial && ar.a(id).alive() => (d.power, d.previous, d.end),
                _ => return vec![],
            };
            let start = ar.a(id).position_at(prev);
            let cur = ar.a(id).position_at(now);
            let camp = ar.a(id).camp;
            let mut packets = Vec::new();
            for tid in ar.ids() {
                if !ar.has(tid) {
                    continue;
                }
                let key = (tid, ar.a(tid).generation);
                if !ar.a(tid).alive()
                    || ar.a(tid).camp == camp
                    || st(ar, id).dash.as_ref().map_or(true, |d| d.hits.contains(&key))
                {
                    continue;
                }
                if ar
                    .actor_contact(start, cur, tid, prev, now, 72.0)
                    .is_none()
                {
                    continue;
                }
                if let Some(d) = stm(ar, id).dash.as_mut() {
                    d.hits.insert(key);
                }
                packets.extend(
                    ar.damage(
                        id,
                        power * dl("2.46"),
                        now,
                        Dmg {
                            target: Some(tid),
                            school: School::Energy,
                            ..Default::default()
                        },
                    )
                    .0,
                );
                for tpl in [303213, 303214, 303215] {
                    packets.extend(ar.b(id, tpl, now, Some(tid)));
                }
                packets.extend(Self::resource_impl(ar, id, 25));
                packets.extend(ar.restore_hp(id, power * dl(".75"), now));
            }
            let web_list: Vec<(u32, u32, P)> = st(ar, id)
                .webs
                .iter()
                .map(|(&tok, w)| (tok, w.id, w.pos))
                .collect();
            for (tok, wid, wpos) in web_list {
                if circle_contact(start, cur, wpos, wpos, 144.0).is_some() {
                    stm(ar, id).webs.shift_remove(&tok);
                    packets.extend(ar.remove_object(wid, true));
                    ar.am(id).cooldowns.insert(1, now);
                    packets.push(self.cooldown(ar, id, 1, false));
                }
            }
            if now >= end {
                stm(ar, id).dash = None;
                for tpl in [303202, 303203] {
                    packets.extend(ar.remove_buff(id, tpl, now, false));
                }
            } else {
                if let Some(d) = stm(ar, id).dash.as_mut() {
                    d.previous = now;
                }
                ar.qc(id, (now + 20).min(end), "spider_dash", json!({"dash": serial}));
            }
            return packets;
        }
        if kind == "web_tick" {
            let token = data["token"].as_u64().unwrap_or(0) as u32;
            let Some((wid, wpos, wpower, wend)) = st(ar, id)
                .webs
                .get(&token)
                .map(|w| (w.id, w.pos, w.power, w.end))
            else {
                return vec![];
            };
            if now >= wend {
                stm(ar, id).webs.shift_remove(&token);
                return ar.remove_object(wid, false);
            }
            let camp = ar.a(id).camp;
            let mut packets = Vec::new();
            for tid in ar.ids() {
                if ar.has(tid)
                    && ar.a(tid).alive()
                    && ar.a(tid).camp != camp
                    && dist(wpos, ar.a(tid).position_at(now)) <= 72.0
                {
                    packets.extend(Self::web_contact(ar, id, tid, wpower, now));
                }
            }
            ar.qc(id, (now + 100).min(wend), "web_tick", json!({"token": token}));
            return packets;
        }
        if kind == "web_dot" {
            let tid = data["tid"].as_u64().unwrap_or(0) as u32;
            let gen = data["gen"].as_u64().unwrap_or(0) as u32;
            let serial = data["serial"].as_u64().unwrap_or(0);
            let key = (tid, gen);
            let power = match st(ar, id).web_dots.get(&key) {
                Some(dot)
                    if dot.serial == serial
                        && ar.has(tid)
                        && ar.a(tid).alive()
                        && ar.a(tid).generation == gen
                        && now <= dot.end
                        && ar.a(tid).buff_versions.get(&303403).copied() == Some(dot.version) =>
                {
                    dot.power
                }
                _ => return vec![],
            };
            ar.qc(
                id,
                now + 1000,
                "web_dot",
                json!({"tid": tid, "gen": gen, "serial": serial}),
            );
            return ar
                .damage(
                    id,
                    power * dl(".5"),
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        periodic: true,
                        ..Default::default()
                    },
                )
                .0;
        }
        if kind == "spider_field_open" {
            let token = data["token"].as_u64().unwrap_or(0) as u32;
            let Some((old_id, fpos)) = st(ar, id).fields.get(&token).map(|f| (f.id, f.pos)) else {
                return vec![];
            };
            let mut packets = ar.remove_object(old_id, true);
            let (new_id, pkt) = ar.add_object(id, 303301, fpos);
            if let Some(f) = stm(ar, id).fields.get_mut(&token) {
                f.id = new_id;
                f.previous = now;
            }
            packets.push(pkt);
            for offset in (1000..=6000).step_by(1000) {
                ar.qc(id, now + offset, "spider_field_damage", json!({"token": token}));
            }
            ar.qc(id, now + 20, "spider_field_clock", json!({"token": token}));
            ar.qc(id, now, "spider_field_presence", json!({"token": token}));
            ar.qc(id, now + 6000, "spider_field_end", json!({"token": token}));
            return packets;
        }
        if kind == "spider_field_presence" {
            let token = data["token"].as_u64().unwrap_or(0) as u32;
            let Some((fpos, fend)) = st(ar, id).fields.get(&token).map(|f| (f.pos, f.end)) else {
                return vec![];
            };
            if now >= fend {
                return vec![];
            }
            let camp = ar.a(id).camp;
            let mut packets = Vec::new();
            for tid in ar.ids() {
                if ar.has(tid)
                    && ar.a(tid).alive()
                    && ar.a(tid).camp != camp
                    && dist(fpos, ar.a(tid).position_at(now)) <= 300.0
                {
                    for tpl in [303303, 303305] {
                        packets.extend(ar.b(id, tpl, now, Some(tid)));
                    }
                }
            }
            ar.qc(id, now + 500, "spider_field_presence", json!({"token": token}));
            return packets;
        }
        if kind == "spider_field_damage" {
            let token = data["token"].as_u64().unwrap_or(0) as u32;
            let Some((fpos, fpower)) = st(ar, id).fields.get(&token).map(|f| (f.pos, f.power)) else {
                return vec![];
            };
            let camp = ar.a(id).camp;
            let mut packets = Vec::new();
            for tid in ar.ids() {
                if ar.has(tid)
                    && ar.a(tid).alive()
                    && ar.a(tid).camp != camp
                    && dist(fpos, ar.a(tid).position_at(now)) <= 300.0
                {
                    packets.extend(
                        ar.damage(
                            id,
                            fpower * dl(".6"),
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Energy,
                                periodic: true,
                                ..Default::default()
                            },
                        )
                        .0,
                    );
                }
            }
            if dist(fpos, ar.a(id).position_at(now)) <= 300.0 {
                packets.extend(Self::resource_impl(ar, id, 20));
            }
            return packets;
        }
        if kind == "spider_field_clock" {
            let token = data["token"].as_u64().unwrap_or(0) as u32;
            let Some((fpos, fbegin, fend, fprev)) = st(ar, id)
                .fields
                .get(&token)
                .map(|f| (f.pos, f.begin, f.end, f.previous))
            else {
                return vec![];
            };
            let mut packets = Vec::new();
            if dist(fpos, ar.a(id).position_at(now)) <= 300.0 {
                let extra = (now - fprev) * 2;
                for slot in [1_u8, 10] {
                    let cur = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
                    if cur > now {
                        ar.am(id).cooldowns.insert(slot, now.max(cur - extra));
                    }
                }
                if st(ar, id).r_next_charge != 0 {
                    stm(ar, id).r_next_charge -= extra;
                }
                packets.extend(ar.update(id, now));
                if (now - fbegin) % 500 == 0 {
                    packets.push(self.cooldown(ar, id, 1, false));
                    packets.push(self.cooldown(ar, id, 10, false));
                }
            }
            if let Some(f) = stm(ar, id).fields.get_mut(&token) {
                f.previous = now;
            }
            if now < fend {
                ar.qc(
                    id,
                    (now + 20).min(fend),
                    "spider_field_clock",
                    json!({"token": token}),
                );
            }
            return packets;
        }
        if kind == "spider_field_end" {
            let token = data["token"].as_u64().unwrap_or(0) as u32;
            let mut packets = self.event(ar, id, now, "spider_field_clock", data);
            if let Some(field) = stm(ar, id).fields.shift_remove(&token) {
                packets.extend(ar.remove_object(field.id, true));
            }
            return packets;
        }
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 303401 {
            return None;
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let wall = ar.geometry.wall_contact(start, end, 0.0, &[], false);
        let camp = ar.a(id).camp;
        let mut best: Option<(f64, u32)> = None;
        for tid in ar.ids() {
            if ar.a(tid).alive() && ar.a(tid).camp != camp {
                if let Some(hit) =
                    ar.actor_contact(start, end, tid, f.previous, now, TANK_CONTACT_RADIUS)
                {
                    if wall.map_or(true, |w| hit < w)
                        && best.map_or(true, |b| hit < b.0 || (hit == b.0 && tid < b.1))
                    {
                        best = Some((hit, tid));
                    }
                }
            }
        }
        let mut packets = Vec::new();
        if let Some((_, tid)) = best {
            if ar.projectile_blocked(id, tid, now) {
                return Some(vec![expired(f.id)]);
            }
            packets.extend(
                ar.damage(
                    id,
                    f.raw,
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        ..Default::default()
                    },
                )
                .0,
            );
        }
        if best.is_some() || wall.is_some() || now >= f.finish {
            let t = best.map(|b| b.0).or(wall).unwrap_or(1.0);
            let pos = point_at(start, end, t);
            packets.push(blown(f.id));
            if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                let rpos = (pyround(pos.0) as f64, pyround(pos.1) as f64);
                packets.extend(Self::web(ar, id, rpos, f.power, now));
            }
            return Some(packets);
        }
        f.previous = now;
        let next = (now + 20).min(f.finish);
        ar.q(id, next, Kind::Flight(Box::new(f)));
        Some(packets)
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
        if slot != 2 && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        if (slot == 1 && (ar.a(id).mp < 25 || st(ar, id).dash.is_some()))
            || (slot == 10 && st(ar, id).r_count <= 0)
        {
            return vec![];
        }
        if slot == 0 && ar.has_buff(id, 303112, now) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 25000,
            _ => 1500,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = if slot != 0 {
            ar.b(id, 303111, now, None)
        } else {
            vec![]
        };
        if slot == 0 {
            if ar.has_buff(id, 303113, now) {
                packets.extend(ar.remove_buff(id, 303113, now, false));
                let gen = ar.a(id).generation;
                ar.qc(
                    id,
                    now + 100,
                    "spider_shot",
                    json!({
                        "gen": gen,
                        "template": 303131,
                        "start": [start.0, start.1],
                        "dest": [dest.0, dest.1],
                        "power": power.to_string(),
                    }),
                );
            } else {
                packets.extend(ar.shoot(
                    id,
                    303100,
                    start,
                    dest,
                    now,
                    power,
                    Shot {
                        school: School::Energy,
                        basic: true,
                        ..Default::default()
                    },
                ));
            }
        } else if slot == 10 {
            let need_charge = st(ar, id).r_next_charge == 0;
            let charge_cd = if need_charge {
                ar.skill_cooldown(id, 6000, None)
            } else {
                0
            };
            {
                let s = stm(ar, id);
                s.r_count -= 1;
                if need_charge {
                    s.r_next_charge = now + charge_cd;
                }
            }
            for tpl in [303112, 303113] {
                packets.extend(ar.b(id, tpl, now, None));
            }
            packets.push(self.cooldown(ar, id, 0, true));
            packets.push(self.cooldown(ar, id, 0, false));
            let gen = ar.a(id).generation;
            ar.qc(
                id,
                now + 100,
                "spider_shot",
                json!({
                    "gen": gen,
                    "template": 303401,
                    "start": [start.0, start.1],
                    "dest": [dest.0, dest.1],
                    "power": power.to_string(),
                }),
            );
        } else if slot == 1 {
            packets.extend(Self::resource_impl(ar, id, -25));
            let dash_dest = Self::clipped(ar, start, point_at(start, dest, 360.0 / dist(start, dest)));
            let duration = ar.set_motion(id, start, dash_dest, 720, now, 3, false);
            let final_dest = ar.a(id).motion.map(|m| m.1).unwrap_or(dash_dest);
            ar.am(id).forced_until = now + duration;
            let serial = next_serial(ar, id);
            stm(ar, id).dash = Some(DashState {
                serial,
                power,
                previous: now,
                end: now + duration,
                hits: HashSet::new(),
            });
            for tpl in [303202, 303203] {
                packets.extend(ar.buff(id, tpl, now, None, Some(duration), None, false));
            }
            packets.push(
                Scene {
                    moves: vec![move_event(final_dest, 720, 3, id)],
                    skills: vec![ar.skill_ev(id, 303201, start, final_dest, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            ar.qc(
                id,
                now + 20_i64.min(duration),
                "spider_dash",
                json!({"dash": serial}),
            );
        } else {
            let (ident, pkt) = ar.add_object(id, 303311, start);
            stm(ar, id).fields.insert(
                ident,
                FieldObj {
                    id: ident,
                    pos: start,
                    power,
                    begin: now + 500,
                    end: now + 6500,
                    previous: now + 500,
                },
            );
            ar.qc(id, now + 500, "spider_field_open", json!({"token": ident}));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 303301, start, start, id, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.push(pkt);
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
