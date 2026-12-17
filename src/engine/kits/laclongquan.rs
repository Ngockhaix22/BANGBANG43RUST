//! Port of `server/laclongquan_actions.py` (`LacLongQuanActions`).
//! kit: 10000094 LacLongQuan

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Motion, Shot};
use super::super::bot::team_visible;
use super::super::geometry::{dist, rect_contact, P};
use super::super::melee::{accept_water_reclip, aimed, piercing_step, prepare_displacement};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, move_event, props, skill_event, stop_move};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 387100), (1, 387201), (2, 387301), (10, 387401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    previous: i64,
    motion: Option<Motion>,
    water_origin: Option<Motion>,
    generation: u32,
    power: Dec,
    direction: P,
    distance: f64,
    speed: i64,
    second: bool,
    hits: HashSet<(u32, u32)>,
}

#[derive(Clone)]
struct FormState {
    serial: u64,
    end: i64,
    used: bool,
}

#[derive(Clone)]
struct WaveCast {
    pos: P,
    power: Dec,
    generation: u32,
    enhanced: bool,
}

#[derive(Default)]
struct State {
    serial: u64,
    dash: Option<DashCast>,
    form: Option<FormState>,
    e_second_until: i64,
    e_gap_until: i64,
    passive_ready_at: i64,
    waves: HashMap<u64, WaveCast>,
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

pub struct LacLongQuan;

impl LacLongQuan {
    fn targets(ar: &Arena, id: u32, pos: P, radius: f64, now: i64) -> Vec<u32> {
        let water = ar.water_rects(now);
        ar.enemies(id, true)
            .into_iter()
            .filter(|&a| {
                let ap = ar.a(a).position_at(now);
                dist(pos, ap) <= radius && rect_contact(pos, ap, &water, 0.0).is_none()
            })
            .collect()
    }

    fn water_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let tpos = ar.a(target).position_at(now);
        for enemy in Self::targets(ar, id, tpos, 144.0, now) {
            let half = ar.a(enemy).info.flag("map_turret") || ar.a(enemy).info.flag("base");
            let raw = if half { f.raw * dl(".5") } else { f.raw };
            packets.extend(
                ar.damage(id, raw, now, Dmg { target: Some(enemy), basic: true, source_generation: Some(f.source_generation), ..Default::default() })
                .0,
            );
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                return packets;
            }
            packets.extend(ar.buff(id, 387312, now, Some(enemy), None, None, false));
            packets.extend(ar.buff(id, 387316, now, Some(enemy), None, None, false));
        }
        if ar.a(id).alive() && ar.a(id).generation == f.source_generation && st(ar, id).form.is_some() {
            let missing = (ar.a(id).max_hp - ar.a(id).hp).max(Dec::ZERO);
            packets.extend(ar.restore_hp(id, missing * dl(".05"), now));
            let count = if ar.has_buff(id, 387313, now) {
                (ar.a(id).buff_stacks.get(&387313).copied().unwrap_or(0) + 1).min(5)
            } else {
                1
            };
            packets.extend(ar.buff(id, 387313, now, None, None, Some(count), false));
            packets.extend(ar.buff(id, 387314, now, None, None, Some(count), false));
            let visual = 387350 + count.min(4);
            for other in 387351..387355 {
                if other != visual && ar.has_buff(id, other, now) {
                    packets.extend(ar.remove_buff(id, other, now, false));
                }
            }
            packets.extend(ar.buff(id, visual, now, None, None, None, false));
            if count >= 4 {
                if let Some(form) = st(ar, id).form.as_ref().filter(|fm| !fm.used) {
                    let dur = (form.end - now).max(1);
                    packets.extend(ar.buff(id, 387318, now, None, Some(dur), None, false));
                }
            }
            packets.push(LacLongQuan.cooldown(ar, id, 2, true));
        }
        packets
    }

    fn push(ar: &mut Arena, target: u32, cast: &DashCast, now: i64) -> Packets {
        if !ar.a(target).alive() || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let (start, mut packets) = prepare_displacement(ar, target, now, true, false);
        let (dx, dy) = cast.direction;
        let raw_dest = aimed(start, (start.0 + dx, start.1 + dy), cast.distance, true);
        let dest = ar.move_destination(target, start, raw_dest);
        if dest == start {
            return packets;
        }
        let duration = ar.set_motion(target, start, dest, cast.speed, now, 1, false);
        ar.am(target).forced_until = now + duration;
        let m_end = ar.a(target).motion.map(|m| m.1).unwrap_or(dest);
        packets.push(Scene { moves: vec![move_event(m_end, cast.speed, 1, target)], ..Default::default() }.packet());
        packets
    }
}

impl Kit for LacLongQuan {
    fn name(&self) -> &'static str { "LacLongQuanActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }
    fn e_second_until(&self, ar: &Arena, id: u32) -> i64 { st(ar, id).e_second_until }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let now = ar.now();
        let s = st(ar, id);
        let mut skill = slot_id(slot);
        let mut end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        if slot == 0 && s.form.is_some() {
            skill = 387311;
        }
        if slot == 1 && now < s.e_second_until {
            skill = 387231;
            end = s.e_gap_until;
        }
        if slot == 2 {
            if let Some(form) = &s.form {
                skill = if ar.has_buff(id, 387313, now)
                    && ar.a(id).buff_stacks.get(&387313).copied().unwrap_or(0) >= 4
                {
                    387331
                } else {
                    387321
                };
                end = if form.used { ar.a(id).cooldowns.get(&2).copied().unwrap_or(0) } else { 0 };
            }
        }
        let body = props(skill, slot, -1, end.max(0) as u64, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.dash = None;
        s.form = None;
        s.e_second_until = 0;
        s.e_gap_until = 0;
        s.passive_ready_at = 0;
        let amt = ar.a(id).max_hp * dl(".15");
        let mut packets = ar.add_shield(id, 387101, amt, now, None, None);
        for slot in [0u8, 1, 2] {
            packets.push(self.cooldown(ar, id, slot, true));
        }
        packets
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if attrs.contains(&5) && ar.has_buff(id, 387313, now) {
            let stacks = ar.a(id).buff_stacks.get(&387313).copied().unwrap_or(1);
            -(dl(".05") * Dec::from(stacks))
        } else {
            Dec::ZERO
        }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).dash.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).dash.take().is_some() {
            let pos = ar.stop_position(id, now, None);
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
            packets.push(stop_move(ar.scene_id, id, pos));
            for t in [387201, 387206] {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
        }
        if !ar.a(id).alive() && st(ar, id).form.is_some() {
            let cd = now + ar.skill_cooldown(id, 30000, Some(2));
            ar.am(id).cooldowns.insert(2, cd);
            stm(ar, id).form = None;
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, now: i64, _expired: bool, _existed: bool) -> Packets {
        let mut packets = Vec::new();
        if template == 387313 {
            for visual in 387351..387355 {
                if ar.has_buff(id, visual, now) {
                    packets.extend(ar.remove_buff(id, visual, now, false));
                }
            }
        }
        if template == 387202 && st(ar, id).e_second_until != 0 && now >= st(ar, id).e_second_until {
            stm(ar, id).e_second_until = 0;
            packets.push(self.cooldown(ar, id, 1, true));
        }
        packets
    }

    fn on_shield_break(&self, ar: &mut Arena, id: u32, template: i64, now: i64) -> Packets {
        if template != 387101 || !ar.a(id).alive() {
            return vec![];
        }
        let ready_at = now + 15000;
        stm(ar, id).passive_ready_at = ready_at;
        let gen = ar.a(id).generation;
        ar.qc(id, ready_at, "lac_shield", json!(gen));
        let mut packets = ar.buff(id, 387102, now, None, None, None, false);
        packets.extend(ar.buff(id, 387104, now, None, None, None, false));
        let pos = ar.a(id).position_at(now);
        for target in Self::targets(ar, id, pos, 192.0, now) {
            let raw = ar.combat_stat(id, "iAttack", now) * dl("2.31");
            packets.extend(ar.damage(id, raw, now, Dmg { target: Some(target), ..Default::default() }).0);
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                return packets;
            }
            packets.extend(ar.buff(id, 387105, now, Some(target), None, None, false));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        if f.template == 387311 {
            return Some(piercing_step(ar, id, f, now, &Self::water_hit, false, 48.0));
        }
        None
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "lac_visual_remove" => {
                let ident = data.as_u64().unwrap_or(0) as u32;
                ar.remove_object(ident, true)
            }
            "lac_shield" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if ar.a(id).alive() && ar.a(id).generation == gen {
                    let amt = ar.a(id).max_hp * dl(".15");
                    ar.add_shield(id, 387101, amt, now, None, None)
                } else {
                    vec![]
                }
            }
            "lac_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).dash.clone().filter(|d| d.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                if ar.a(id).motion != cast.motion {
                    if !accept_water_reclip(ar, id, cast.motion, &mut cast.water_origin) {
                        return self.interrupt(ar, id, now, false);
                    }
                    if let Some(d) = stm(ar, id).dash.as_mut() {
                        d.water_origin = cast.water_origin;
                    }
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let mut packets = Vec::new();
                for target in ar.enemies(id, true) {
                    let key = (target, ar.a(target).generation);
                    if st(ar, id).dash.as_ref().map_or(true, |d| d.hits.contains(&key)) {
                        continue;
                    }
                    if ar.actor_contact(start, end, target, cast.previous, now, 36.0).is_some() {
                        if let Some(d) = stm(ar, id).dash.as_mut() {
                            d.hits.insert(key);
                        }
                        packets.extend(Self::push(ar, target, &cast, now));
                        if ar.pk.as_ref().map_or(false, |p| p.finished) {
                            return packets;
                        }
                    }
                }
                let m_end = ar.a(id).motion.map(|m| m.3).unwrap_or(now);
                if now < m_end {
                    if let Some(d) = stm(ar, id).dash.as_mut() {
                        d.previous = now;
                    }
                    ar.qc(id, (now + 20).min(m_end), "lac_dash", json!(serial));
                    return packets;
                }
                let stop_pos = ar.stop_position(id, now, None);
                {
                    let a = ar.am(id);
                    a.position = stop_pos;
                    a.motion = None;
                    a.forced_until = now;
                }
                stm(ar, id).dash = None;
                for t in [387201, 387206] {
                    packets.extend(ar.remove_buff(id, t, now, false));
                }
                packets.push(stop_move(ar.scene_id, id, stop_pos));
                packets.extend(ar.buff(id, if cast.second { 387207 } else { 387203 }, now, None, None, None, false));
                for target in Self::targets(ar, id, stop_pos, 168.0, now) {
                    let mut raw = cast.power * if cast.second { dl("1.57") } else { dl("1.23") };
                    if ar.a(target).info.flag("map_turret") || ar.a(target).info.flag("base") {
                        raw *= dl(".5");
                    }
                    packets.extend(
                        ar.damage(id, raw, now, Dmg { target: Some(target), source_generation: Some(cast.generation), ..Default::default() }).0,
                    );
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        return packets;
                    }
                    if cast.second {
                        packets.extend(ar.buff(id, 387210, now, Some(target), None, None, false));
                    }
                }
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "lac_form_end" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id).form.as_ref().map_or(true, |f| f.serial != serial) {
                    return vec![];
                }
                stm(ar, id).form = None;
                let cd = now + ar.skill_cooldown(id, 30000, Some(2));
                ar.am(id).cooldowns.insert(2, cd);
                let mut packets = Vec::new();
                for t in [387301, 387302, 387303, 387304, 387318] {
                    packets.extend(ar.remove_buff(id, t, now, false));
                }
                packets.push(self.cooldown(ar, id, 0, true));
                packets.push(self.cooldown(ar, id, 2, true));
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "lac_wave" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).waves.get(&serial).cloned() else {
                    return vec![];
                };
                let raw = cast.power * if cast.enhanced && index == 1 { dl("3.68") } else { dl("2.16") };
                let debuff = if index == 2 {
                    387339
                } else if cast.enhanced {
                    387337
                } else {
                    387327
                };
                let mut packets = Vec::new();
                for target in Self::targets(ar, id, cast.pos, 192.0, now) {
                    packets.extend(
                        ar.damage(id, raw, now, Dmg { target: Some(target), source_generation: Some(cast.generation), ..Default::default() }).0,
                    );
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        return packets;
                    }
                    packets.extend(ar.buff(id, debuff, now, Some(target), None, None, false));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, mut dest: P, _target_id: u32, now: i64) -> Packets {
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return vec![];
        }
        if !matches!(slot, 0 | 1 | 2 | 10) || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) {
            return vec![];
        }
        let second = slot == 1 && now < st(ar, id).e_second_until;
        let wave = slot == 2 && st(ar, id).form.is_some();
        let form_used = st(ar, id).form.as_ref().map_or(false, |f| f.used);
        let gate = if second {
            st(ar, id).e_gap_until
        } else if wave && !form_used {
            0
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0)
        };
        if gate > now || (wave && form_used) {
            return vec![];
        }
        if matches!(slot, 0 | 1) && (start == dest || !ar.geometry.inside(dest)) {
            return vec![];
        }
        if wave && (!ar.geometry.inside(dest) || dist(start, dest) > 600.0) {
            return vec![];
        }
        let mut r_target = 0u32;
        if slot == 10 {
            let mut targets: Vec<(bool, f64, u32)> = ar
                .enemies(id, false)
                .into_iter()
                .filter_map(|a| {
                    let d0 = dist(start, ar.a(a).position_at(now));
                    if d0 <= 192.0 && team_visible(ar, id, a, now) {
                        Some((ar.a(a).info.npc(), d0, a))
                    } else {
                        None
                    }
                })
                .collect();
            if targets.is_empty() {
                return vec![];
            }
            targets.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
            r_target = targets[0].2;
            dest = ar.a(r_target).position_at(now);
        }
        let power = ar.combat_stat(id, "iAttack", now);
        if slot == 0 {
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            let in_form = st(ar, id).form.is_some();
            let mut packets = vec![self.cooldown(ar, id, 0, false)];
            packets.extend(ar.shoot(id, (if in_form { 387311 } else { 387100 }) as i64, start, dest, now, if in_form { power * dl("1.5") } else { power }, Shot { school: School::Physical, basic: true, power: Some(power), ..Default::default() }));
            return packets;
        }
        if !second && !wave {
            let base = match slot {
                1 => 8000,
                2 => 30000,
                10 => 6000,
                _ => 0,
            };
            let cd = now + ar.skill_cooldown(id, base, Some(slot));
            ar.am(id).cooldowns.insert(slot, cd);
        }
        let skill = if second {
            387231
        } else if wave && ar.has_buff(id, 387313, now) && ar.a(id).buff_stacks.get(&387313).copied().unwrap_or(0) >= 4 {
            387331
        } else if wave {
            387321
        } else {
            slot_id(slot)
        };
        let mut packets = vec![Scene { skills: vec![skill_event(skill, start, dest, r_target, id, 0)], ..Default::default() }.packet()];
        if slot == 1 {
            let (s_pos, pre) = prepare_displacement(ar, id, now, false, false);
            packets.extend(pre);
            let (distance, speed) = if second { (240.0, 600) } else { (192.0, 480) };
            let raw_end = aimed(s_pos, dest, distance, false);
            let end = ar.move_destination(id, s_pos, raw_end);
            let duration = ar.set_motion(id, s_pos, end, speed, now, 1, false);
            ar.am(id).forced_until = now + duration;
            let serial = next_serial(ar, id);
            let motion = ar.a(id).motion;
            let gen = ar.a(id).generation;
            stm(ar, id).dash = Some(DashCast {
                serial,
                previous: now,
                motion,
                water_origin: None,
                generation: gen,
                power,
                direction: (dest.0 - s_pos.0, dest.1 - s_pos.1),
                distance,
                speed,
                second,
                hits: HashSet::new(),
            });
            if second {
                stm(ar, id).e_second_until = 0;
                packets.extend(ar.remove_buff(id, 387202, now, false));
            } else {
                stm(ar, id).e_second_until = now + 2000;
                stm(ar, id).e_gap_until = now + 500;
                packets.extend(ar.buff(id, 387202, now, None, None, None, false));
            }
            packets.extend(ar.buff(id, if second { 387206 } else { 387201 }, now, None, Some(duration), None, false));
            packets.push(Scene { moves: vec![move_event(end, speed, 1, id)], ..Default::default() }.packet());
            ar.qc(id, now + 20.min(duration), "lac_dash", json!(serial));
        } else if slot == 2 && !wave {
            let serial = next_serial(ar, id);
            let form_end = now + 8000;
            stm(ar, id).form = Some(FormState { serial, end: form_end, used: false });
            let cd = form_end + ar.skill_cooldown(id, 30000, Some(2));
            ar.am(id).cooldowns.insert(2, cd);
            for t in [387301, 387302, 387303, 387304] {
                packets.extend(ar.buff(id, t, now, None, None, None, false));
            }
            ar.qc(id, form_end, "lac_form_end", json!(serial));
            packets.push(self.cooldown(ar, id, 0, true));
        } else if wave {
            if let Some(f) = stm(ar, id).form.as_mut() {
                f.used = true;
            }
            let enhanced = skill == 387331;
            let wave_id = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).waves.insert(wave_id, WaveCast { pos: dest, power, generation: gen, enhanced });
            let (obj, pkt) = ar.add_object(id, if enhanced { 387331 } else { 387321 }, dest);
            packets.push(pkt);
            ar.q(id, now + 1000, Kind::ObjectExpire(obj));
            let visuals: &[(u32, i64)] = if enhanced { &[(387332, 300), (387333, 1300)] } else { &[(387322, 300)] };
            for &(tmpl, delay) in visuals {
                let (vobj, vpkt) = ar.add_object(id, tmpl, dest);
                packets.push(vpkt);
                ar.qc(id, now + delay, "lac_visual_remove", json!(vobj));
            }
            ar.qc(id, now + 1000, "lac_wave", json!([wave_id, 1]));
            if enhanced {
                ar.qc(id, now + 2000, "lac_wave", json!([wave_id, 2]));
            }
            for t in [387304, 387318] {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
        } else {
            let (obj, pkt) = ar.add_object(id, 387401, dest);
            packets.push(pkt);
            ar.qc(id, now + 50, "lac_visual_remove", json!(obj));
            for enemy in Self::targets(ar, id, dest, 168.0, now) {
                let half = ar.a(enemy).info.flag("map_turret") || ar.a(enemy).info.flag("base");
                let raw = power * dl("2.04") * if half { dl(".5") } else { Dec::ONE };
                packets.extend(ar.damage(id, raw, now, Dmg { target: Some(enemy), ..Default::default() }).0);
                if ar.pk.as_ref().map_or(false, |p| p.finished) {
                    return packets;
                }
                packets.extend(ar.buff(id, 387402, now, Some(enemy), None, None, false));
                packets.extend(ar.buff(id, 387404, now, Some(enemy), None, None, false));
            }
            let sh = ar.a(id).max_hp * dl(".15");
            packets.extend(ar.add_shield(id, 387405, sh, now, None, None));
        }
        packets.push(self.cooldown(ar, id, slot, true));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}
