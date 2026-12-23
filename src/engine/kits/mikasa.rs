//! Port of `server/mikasa_actions.py`.
//! kit: 10000078 Mikasa

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, rect_contact, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, prepare_displacement};
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{expired, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashSet;

const SLOTS: [(u8, u32); 4] = [(0, 352100), (1, 352201), (2, 352301), (10, 352401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct HookCast {
    serial: u64,
    power: Dec,
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    end: i64,
    previous: i64,
    hits: HashSet<(u32, u32)>,
    power: Dec,
    bullet: Option<u32>,
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    dest: P,
}

struct State {
    serial: u64,
    e_count: i64,
    space_count: i64,
    e_next_charge: i64,
    space_next_charge: i64,
    ready: Option<ReadyCast>,
    hook: Option<HookCast>,
    dash: Option<DashCast>,
    reload: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            e_count: 3,
            space_count: 3,
            e_next_charge: 0,
            space_next_charge: 0,
            ready: None,
            hook: None,
            dash: None,
            reload: false,
        }
    }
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

pub struct Mikasa;

impl Mikasa {
    fn resource_impl(ar: &mut Arena, id: u32, delta: i64) -> Packets {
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

    fn end_reload(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if !st(ar, id).reload {
            return vec![];
        }
        stm(ar, id).reload = false;
        let cd = ar.skill_cooldown(id, 7000, Some(10));
        ar.am(id).cooldowns.insert(10, now + cd);
        let mut packets = Vec::new();
        for template in [352404, 352405, 352407] {
            packets.extend(ar.remove_buff(id, template, now, false));
        }
        packets.push(Mikasa.cooldown(ar, id, 10, false));
        packets
    }

    fn end_hook(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).hook = None;
        let mut packets = ar.remove_buff(id, 352201, now, false);
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn remove_hook_line(ar: &mut Arena, id: u32) -> Packets {
        let ident = stm(ar, id)
            .dash
            .as_mut()
            .and_then(|d| d.bullet.take());
        match ident {
            Some(bid) => vec![expired(bid)],
            None => vec![],
        }
    }
}

impl Kit for Mikasa {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge, &mut s.space_next_charge]
    }

    fn name(&self) -> &'static str {
        "MikasaActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn uses_inverse_armor(&self) -> bool {
        true
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1) || slot == Some(2)
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_impl(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let count = match slot {
            1 => s.e_count as i8,
            2 => s.space_count as i8,
            _ => -1,
        };
        let next_charge = match slot {
            1 => s.e_next_charge.max(0) as u64,
            2 => s.space_next_charge.max(0) as u64,
            _ => 0,
        };
        let body = props(
            slot_id(slot),
            slot,
            count,
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64,
            next_charge,
        );
        Packet::new(1572, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let max_mp = ar.a(id).stat_i("iMp");
        ar.am(id).mp = max_mp;
        {
            let s = stm(ar, id);
            s.hook = None;
            s.dash = None;
            s.ready = None;
            s.reload = false;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 1000, "mikasa_energy", json!(gen));
        let mut packets = ar.b(id, 352101, now, None);
        packets.push(
            Scene {
                mp: vec![W::default().u32(id).i32(max_mp as i32).done()],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.hook.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.hook.is_some()
    }

    fn cc_immune(&self, ar: &Arena, id: u32, now: i64) -> bool {
        st(ar, id).dash.is_some() || ar.has_buff(id, 352404, now)
    }

    fn cleanse_extra(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let my_camp = ar.a(id).camp;
        let keys: Vec<(u32, i64)> = ar.active_buffs.keys().copied().collect();
        let mut packets = Vec::new();
        for (owner, template) in keys {
            if owner != id {
                continue;
            }
            let src_camp = ar
                .a(id)
                .buff_sources
                .get(&template)
                .and_then(|sid| ar.actors.get(sid))
                .map(|a| a.camp);
            if src_camp.map_or(true, |c| c == my_camp) {
                continue;
            }
            let eff = buff(template).map_or(0, |r| r.i("nEffectType"));
            if matches!(eff, 30 | 35 | 36 | 39 | 62 | 66) {
                packets.extend(ar.remove_buff(id, template, now, false));
            }
        }
        packets
    }

    fn after_remove_buff(
        &self,
        ar: &mut Arena,
        id: u32,
        template: i64,
        now: i64,
        _expired: bool,
        _existed: bool,
    ) -> Packets {
        if template == 352406 {
            Self::end_reload(ar, id, now)
        } else {
            vec![]
        }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if ar.a(id).alive() && st(ar, id).dash.is_some() {
            return vec![];
        }
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(352401).done()));
        }
        packets.extend(Self::remove_hook_line(ar, id));
        {
            let s = stm(ar, id);
            s.hook = None;
            s.dash = None;
        }
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
        }
        packets.extend(ar.remove_buff(id, 352201, now, false));
        packets.extend(ar.remove_buff(id, 352601, now, false));
        if !ar.a(id).alive() {
            packets.extend(Self::end_reload(ar, id, now));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let mut changed_e = false;
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let add = ar.skill_cooldown(id, 4000, None);
            let s = stm(ar, id);
            s.e_count = (s.e_count + 1).min(3);
            s.e_next_charge = if s.e_count < 3 {
                s.e_next_charge + add
            } else {
                0
            };
            changed_e = true;
        }
        if changed_e {
            packets.push(self.cooldown(ar, id, 1, false));
        }
        let mut changed_s = false;
        while st(ar, id).space_next_charge != 0 && st(ar, id).space_next_charge <= now {
            let add = ar.skill_cooldown(id, 4000, None);
            let s = stm(ar, id);
            s.space_count = (s.space_count + 1).min(3);
            s.space_next_charge = if s.space_count < 3 {
                s.space_next_charge + add
            } else {
                0
            };
            changed_s = true;
        }
        if changed_s {
            packets.push(self.cooldown(ar, id, 2, false));
        }
        packets
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, _target: u32, _now: i64) -> Packets {
        if f.basic && ar.a(id).alive() && f.source_generation == ar.a(id).generation {
            Self::resource_impl(ar, id, 5)
        } else {
            vec![]
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 352501 {
            return None;
        }
        let hserial = f.context.get("hook").and_then(|v| v.as_u64()).unwrap_or(0);
        let Some(cast) = st(ar, id).hook.clone() else {
            return Some(vec![expired(f.id)]);
        };
        if cast.serial != hserial || !ar.a(id).alive() || f.source_generation != ar.a(id).generation
        {
            return Some(vec![expired(f.id)]);
        }
        let dur = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / dur);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / dur).min(1.0));
        let water = ar.water_rects(now);
        let c1 = ar.geometry.wall_contact(start, end, 0.0, &[], true);
        let c2 = rect_contact(start, end, water.iter(), 0.0);
        let hit_t = match (c1, c2) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        if let Some(t) = hit_t {
            let latch = point_at(start, end, t);
            let mut packets = Self::end_hook(ar, id, now);
            let origin = ar.a(id).position_at(now);
            let body_hit = ar.geometry.wall_contact(origin, latch, 36.0, &[], false);
            let dest = match body_hit {
                Some(h) => point_at(origin, latch, (h - 0.0001).max(0.0)),
                None => latch,
            };
            let duration = ar.set_motion(id, origin, dest, 720, now, 3, false);
            ar.am(id).forced_until = now + duration;
            let dserial = next_serial(ar, id);
            stm(ar, id).dash = Some(DashCast {
                serial: dserial,
                end: now + duration,
                previous: now,
                hits: HashSet::new(),
                power: cast.power,
                bullet: Some(f.id),
            });
            ar.qc(id, now + duration.min(20), "mikasa_dash", json!(dserial));
            packets.extend(ar.b(id, 352502, now, None));
            packets.extend(ar.b(id, 352504, now, None));
            packets.extend(ar.buff(id, 352601, now, None, Some(duration), None, false));
            let m_end = ar.a(id).motion.map_or(origin, |m| m.1);
            packets.push(
                Scene {
                    blown_bullets: vec![W::default().u32(f.id).done()],
                    moves: vec![move_event(m_end, 720, 3, id)],
                    ..Default::default()
                }
                .packet(),
            );
            return Some(packets);
        }
        if now >= f.finish {
            let mut packets = Self::end_hook(ar, id, now);
            packets.push(expired(f.id));
            return Some(packets);
        }
        f.previous = now;
        ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
        Some(vec![])
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "mikasa_energy" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if gen != ar.a(id).generation || !ar.a(id).alive() {
                    return vec![];
                }
                ar.qc(id, now + 1000, "mikasa_energy", json!(gen));
                Self::resource_impl(ar, id, 5)
            }
            "mikasa_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let mut packets = Vec::new();
                for target in ar.enemies(id, false) {
                    let key = (target, ar.a(target).generation);
                    let already = st(ar, id)
                        .dash
                        .as_ref()
                        .map_or(true, |d| d.hits.contains(&key));
                    if !already
                        && ar
                            .actor_contact(start, end, target, cast.previous, now, TANK_CONTACT_RADIUS)
                            .is_some()
                    {
                        if let Some(d) = stm(ar, id).dash.as_mut() {
                            d.hits.insert(key);
                        }
                        let (dp, _) = ar.damage(
                            id,
                            cast.power,
                            now,
                            Dmg {
                                target: Some(target),
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        packets.extend(ar.b(id, 352602, now, Some(target)));
                    }
                }
                let m_end = ar.a(id).motion.map(|m| m.3);
                if m_end.map_or(true, |me| now >= me) || now >= cast.end {
                    packets.extend(Self::remove_hook_line(ar, id));
                    stm(ar, id).dash = None;
                    packets.extend(ar.remove_buff(id, 352601, now, false));
                } else {
                    if let Some(d) = stm(ar, id).dash.as_mut() {
                        d.previous = now;
                    }
                    ar.qc(id, (now + 20).min(cast.end), "mikasa_dash", json!(serial));
                }
                packets
            }
            "mikasa_reload" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let start = ar.a(id).position_at(now);
                let dest = aimed(start, cast.dest, 336.0, true);
                let dur = ar.set_motion(id, start, dest, 960, now, 3, false);
                ar.am(id).forced_until = now + dur;
                stm(ar, id).reload = true;
                let mut packets = ar.cleanse(id, now);
                packets.extend(Self::resource_impl(ar, id, 75));
                for template in [352404, 352405, 352407] {
                    packets.extend(ar.b(id, template, now, None));
                }
                let sh = ar.a(id).max_hp * dl(".25");
                packets.extend(ar.add_shield(id, 352406, sh, now, None, None));
                let m_end = ar.a(id).motion.map_or(start, |m| m.1);
                packets.push(
                    Scene {
                        moves: vec![move_event(m_end, 960, 3, id)],
                        ..Default::default()
                    }
                    .packet(),
                );
                packets.extend(ar.sync_speed(id, now));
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
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if (slot != 10 && ar.blocked(id, "attack", now))
            || (slot == 10 && (st(ar, id).reload || st(ar, id).ready.is_some()))
        {
            return vec![];
        }
        if ((slot == 0 || slot == 1 || slot == 10) && start == dest)
            || (slot == 1 && (st(ar, id).e_count <= 0 || ar.a(id).mp < 50))
            || (slot == 2 && st(ar, id).space_count <= 0)
        {
            return vec![];
        }
        let mut packets = Vec::new();
        if slot == 0 {
            let cd = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + cd);
            let power = ar.combat_stat(id, "iAttack", now);
            packets.extend(ar.shoot(
                id,
                352100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Physical,
                    basic: true,
                    ..Default::default()
                },
            ));
        } else if slot == 1 {
            let charge_cd = ar.skill_cooldown(id, 4000, None);
            let cd = ar.skill_cooldown(id, 1500, Some(1));
            {
                let s = stm(ar, id);
                s.e_count -= 1;
                if s.e_next_charge == 0 {
                    s.e_next_charge = now + charge_cd;
                }
            }
            ar.am(id).cooldowns.insert(1, now + cd);
            packets.extend(Self::resource_impl(ar, id, -50));
            let power = ar.combat_stat(id, "iAttack", now);
            let hserial = next_serial(ar, id);
            stm(ar, id).hook = Some(HookCast {
                serial: hserial,
                power,
            });
            packets.extend(ar.buff(id, 352201, now, None, Some(401), None, false));
            packets.extend(ar.shoot(
                id,
                352501,
                start,
                dest,
                now,
                Dec::ZERO,
                Shot {
                    school: School::Physical,
                    context: json!({ "hook": hserial }),
                    ..Default::default()
                },
            ));
        } else if slot == 2 {
            let charge_cd = ar.skill_cooldown(id, 4000, None);
            let cd = ar.skill_cooldown(id, 1500, Some(2));
            {
                let s = stm(ar, id);
                s.space_count -= 1;
                if s.space_next_charge == 0 {
                    s.space_next_charge = now + charge_cd;
                }
            }
            ar.am(id).cooldowns.insert(2, now + cd);
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 352301, start, start, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            let critical = ar.has_buff(id, 352502, now);
            let power = ar.combat_stat(id, "iAttack", now) * d(if critical { 2 } else { 1 });
            for target in ar.enemies(id, true) {
                if dist(start, ar.a(target).position_at(now)) > 144.0 {
                    continue;
                }
                let stacks = if ar.has_buff(target, 352302, now)
                    && ar.a(target).buff_sources.get(&352302).copied() == Some(id)
                {
                    ar.a(target).buff_stacks.get(&352302).copied().unwrap_or(0)
                } else {
                    0
                };
                let raw = power * (Dec::ONE + dl(".25") * d(stacks));
                let (dp, _) = ar.damage(
                    id,
                    raw,
                    now,
                    Dmg {
                        target: Some(target),
                        lifesteal: dl(".5"),
                        critical_display: critical,
                        ..Default::default()
                    },
                );
                packets.extend(dp);
                packets.extend(ar.buff(
                    id,
                    352302,
                    now,
                    Some(target),
                    None,
                    Some((stacks + 1).min(3)),
                    false,
                ));
            }
        } else {
            let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
            packets.extend(Self::remove_hook_line(ar, id));
            {
                let s = stm(ar, id);
                s.hook = None;
                s.dash = None;
            }
            packets.extend(ar.remove_buff(id, 352201, now, false));
            packets.extend(ar.remove_buff(id, 352601, now, false));
            packets.extend(ar.cleanse(id, now));
            let pos = if !stopped.is_empty() { origin } else { start };
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
                a.forced_until = now;
            }
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ReadyCast { serial, dest });
            ar.qc(id, now + 150, "mikasa_reload", json!(serial));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 352401, start, dest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(ar.sync_speed(id, now));
            packets.extend(stopped);
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
