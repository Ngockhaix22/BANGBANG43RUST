//! Port of `server/caocao_actions.py` (`CaoCaoActions`).
//! kit: 10000091 CaoCao

use super::super::arena::{Actor, Arena, Dmg, Flight, Hostage, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, P};
use super::super::melee::{aimed, prepare_displacement};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, blown, move_event, props, skill_event};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 366100), (1, 366201), (2, 366301), (10, 366401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct AuraState {
    serial: u64,
    end: i64,
    generation: u32,
}

#[derive(Clone)]
struct GrabCast {
    serial: u64,
    target: u32,
    target_generation: u32,
    generation: u32,
    power: Dec,
    end: i64,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<GrabCast>,
    dash: Option<GrabCast>,
    aura: Option<AuraState>,
    hostage: Option<GrabCast>,
    passive_damage: Dec,
    passive_ready_at: i64,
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

pub struct CaoCao;

impl CaoCao {
    fn start_aura(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if !ar.a(id).alive() {
            return vec![];
        }
        let active = st(ar, id).aura.as_ref().map_or(false, |a| a.end >= now);
        if active {
            if let Some(a) = stm(ar, id).aura.as_mut() {
                a.end = now + 5000;
            }
        } else {
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).aura = Some(AuraState { serial, end: now + 5000, generation: gen });
            ar.qc(id, now + 500, "cao_aura", json!(serial));
        }
        let mut packets = Vec::new();
        for t in [366401, 366402, 366403, 366404] {
            packets.extend(ar.buff(id, t, now, None, None, None, false));
        }
        packets
    }

    fn release(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(cast) = stm(ar, id).hostage.take() else {
            return vec![];
        };
        let mut packets = Vec::new();
        let groups: [(u32, &[i64]); 2] = [
            (id, &[366806, 366807, 366808, 366809, 366810, 366811]),
            (cast.target, &[366301, 366601, 366801, 366802, 366803, 366804, 366805]),
        ];
        for (ident, templates) in groups {
            if !ar.has(ident) {
                continue;
            }
            if ar.a(ident).ext.caocao_hostage.as_ref().map_or(false, |h| h.serial == cast.serial) {
                ar.am(ident).ext.caocao_hostage = None;
            }
            for &t in templates {
                packets.extend(ar.remove_buff(ident, t, now, false));
            }
            if ar.a(ident).alive() {
                packets.extend(ar.buff(id, 366901, now, Some(ident), None, None, false));
            }
            packets.extend(ar.sync_speed(ident, now));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn hold(ar: &mut Arena, id: u32, mut cast: GrabCast, target: u32, now: i64) -> Packets {
        stm(ar, id).dash = None;
        let my_pos = ar.stop_position(id, now, None);
        {
            let a = ar.am(id);
            a.position = my_pos;
            a.motion = None;
            a.forced_until = 0;
        }
        let mut packets = ar.remove_buff(id, 366302, now, false);
        if !ar.a(target).alive()
            || ar.is_untargetable(target)
            || ar.a(target).generation != cast.target_generation
        {
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        let keys: Vec<(u32, i64)> = ar.active_buffs.keys().copied().collect();
        for (owner, tmpl) in keys {
            if owner == target && buff(tmpl).map_or(false, |r| r.i("nEffectType") == 54) {
                packets.extend(ar.remove_buff(target, tmpl, now, false));
            }
        }
        let tpos = ar.stop_position(target, now, None);
        {
            let ta = ar.am(target);
            ta.position = tpos;
            ta.motion = None;
            ta.forced_until = 0;
        }
        packets.extend({ let k = ar.a(target).kit; k.interrupt(ar, target, now, false) });
        for t in [366801, 366802, 366803, 366804, 366805] {
            packets.extend(ar.buff(id, t, now, Some(target), None, None, false));
        }
        for t in [366806, 366807, 366808, 366809, 366810, 366811] {
            packets.extend(ar.buff(id, t, now, None, None, None, false));
        }
        cast.end = now + 3000;
        let serial = cast.serial;
        let gen = cast.generation;
        stm(ar, id).hostage = Some(cast);
        ar.am(target).ext.caocao_hostage = Some(Hostage { serial, owner: id, generation: gen, end: now + 3000 });
        packets.push(
            Scene {
                moves: vec![move_event(my_pos, 0, 5, id), move_event(tpos, 0, 5, target)],
                ..Default::default()
            }
            .packet(),
        );
        ar.qc(id, now + 250, "cao_hostage", json!([serial, 1]));
        packets.extend(ar.sync_speed(id, now));
        packets.extend(ar.sync_speed(target, now));
        packets
    }
}

impl Kit for CaoCao {
    fn name(&self) -> &'static str { "CaoCaoActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }
    fn notified_of_silence(&self) -> bool { true }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(slot_id(slot), slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let s = stm(ar, id);
        s.ready = None;
        s.dash = None;
        s.aura = None;
        s.hostage = None;
        s.passive_damage = Dec::ZERO;
        s.passive_ready_at = 0;
        let mut p = ar.buff(id, 366101, now, None, None, None, false);
        p.extend(ar.buff(id, 366102, now, None, None, None, false));
        p
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some() || s.hostage.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.dash.is_some() || s.hostage.is_some() { Some(0) } else { None }
    }

    fn on_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        hit: &super::super::num::HitResult,
        now: i64,
        _school: School,
        _reflected: bool,
        _attacker_ap: Dec,
    ) -> Packets {
        if !ar.a(id).alive() || hit.hp_loss <= Dec::ZERO {
            return vec![];
        }
        let mut packets = Vec::new();
        if now >= st(ar, id).passive_ready_at {
            stm(ar, id).passive_damage += hit.hp_loss;
            let threshold = ar.a(id).max_hp * dl(".3");
            if st(ar, id).passive_damage >= threshold {
                let s = stm(ar, id);
                s.passive_damage -= threshold;
                s.passive_ready_at = now + 15000;
                packets.extend(ar.buff(id, 366103, now, None, None, None, false));
                packets.extend(ar.buff(id, 366104, now, None, None, None, false));
            }
        }
        packets
    }

    fn on_skill_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        hit: &super::super::num::HitResult,
        now: i64,
    ) -> Packets {
        if ar.a(id).alive() && hit.hp_loss > Dec::ZERO && ar.has_buff(id, 366103, now) {
            let amt = ar.a(id).max_hp * dl(".03");
            ar.restore_hp(id, amt, now)
        } else {
            vec![]
        }
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).hostage.as_ref().map_or(false, |h| h.target == target) {
            packets.extend(Self::release(ar, id, now));
        }
        if st(ar, id).dash.as_ref().map_or(false, |d| d.target == target) {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        let gen = ar.a(id).generation;
        if ar.a(id).alive()
            && ar.a(target).camp != ar.a(id).camp
            && !ar.a(target).info.npc()
            && ar.a(target).damage_credit == Some((id, gen))
        {
            packets.extend(Self::start_aura(ar, id, now));
        }
        packets
    }

    fn redirect_damage(&self, ar: &mut Arena, id: u32, amount: Dec, school: School, now: i64) -> Option<(Dec, Packets)> {
        let cast = st(ar, id).hostage.clone()?;
        if !ar.has(cast.target)
            || !ar.a(cast.target).alive()
            || cast.end <= now
            || ar.a(cast.target).generation != cast.target_generation
        {
            return Some((amount, Self::release(ar, id, now)));
        }
        let half = amount / Dec::from(2);
        let (packets, _) = ar.damage(id, half, now, Dmg { target: Some(cast.target), school, reflected: true, resolved: Some(half), ..Default::default() });
        Some((amount - half, packets))
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(366301).done()));
        }
        if stm(ar, id).dash.take().is_some() {
            let pos = ar.stop_position(id, now, None);
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = 0;
            packets.extend(ar.remove_buff(id, 366302, now, false));
            packets.push(Scene { moves: vec![move_event(pos, 0, 5, id)], ..Default::default() }.packet());
        }
        if !ar.a(id).alive() {
            stm(ar, id).aura = None;
            packets.extend(Self::release(ar, id, now));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let Some(row) = buff(template) else {
            return vec![];
        };
        let eff = row.i("nEffectType");
        let mask = row.i("fEffectValB");
        if (st(ar, id).ready.is_some() || st(ar, id).dash.is_some())
            && matches!(eff, 30 | 35 | 66)
            && (mask == 0 || (mask & 4) != 0)
        {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 366201 {
            return None;
        }
        if now < f.finish {
            f.previous = now;
            let due = (now + 20).min(f.finish);
            ar.q(id, due, Kind::Flight(Box::new(f)));
            return Some(vec![]);
        }
        let mut packets = vec![blown(f.id)];
        let pos = f.end;
        for target in ar.enemies(id, true) {
            let old = ar.a(target).position_at(now);
            if dist(pos, old) > 144.0 {
                continue;
            }
            packets.extend(
                ar.damage(id, f.raw, now, Dmg { target: Some(target), source_generation: Some(f.source_generation), ..Default::default() })
                .0,
            );
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                return Some(packets);
            }
            packets.extend(ar.buff(id, 366202, now, Some(target), None, None, false));
            if ar.a(target).alive() && !ar.cc_immune(target, now, false) {
                let (old2, stopped) = prepare_displacement(ar, target, now, false, false);
                packets.extend(stopped);
                let dest = aimed(old2, pos, 72.0, false);
                ar.set_motion(target, old2, dest, 300, now, 1, false);
                let m = ar.a(target).motion.unwrap();
                ar.am(target).forced_until = m.3;
                packets.push(Scene { moves: vec![move_event(m.1, 300, 1, target)], ..Default::default() }.packet());
            }
        }
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "cao_aura" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).aura.clone().filter(|a| a.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() || cast.generation != ar.a(id).generation {
                    return vec![];
                }
                if now > cast.end {
                    stm(ar, id).aura = None;
                    return vec![];
                }
                let mut packets = Vec::new();
                let power = ar.combat_stat(id, "iAttack", now);
                for target in ar.enemies(id, true) {
                    if dist(ar.a(id).position_at(now), ar.a(target).position_at(now)) <= 240.0 {
                        let (more, lost) = ar.damage(id, power * dl(".5"), now, Dmg { target: Some(target), ..Default::default() });
                        packets.extend(more);
                        if lost && !ar.a(target).info.npc() {
                            let amt = ar.a(id).max_hp * dl(".02");
                            packets.extend(ar.restore_hp(id, amt, now));
                        }
                    }
                }
                let end = st(ar, id).aura.as_ref().map(|a| a.end).unwrap_or(cast.end);
                if now < end {
                    ar.qc(id, now + 500, "cao_aura", json!(serial));
                } else {
                    stm(ar, id).aura = None;
                }
                packets
            }
            "cao_ready" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).ready.clone().filter(|c| c.serial == serial) else {
                    return vec![];
                };
                stm(ar, id).ready = None;
                if !ar.a(id).alive()
                    || !ar.has(cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.is_untargetable(cast.target)
                    || ar.a(cast.target).generation != cast.target_generation
                {
                    return ar.sync_speed(id, now);
                }
                let start = ar.a(id).position_at(now);
                let dest = ar.a(cast.target).position_at(now);
                ar.set_motion(id, start, dest, 960, now, 3, false);
                let m = ar.a(id).motion.unwrap();
                cast.end = m.3;
                stm(ar, id).dash = Some(cast);
                ar.qc(id, (now + 20).min(m.3), "cao_dash", json!(serial));
                let mut packets = Self::start_aura(ar, id, now);
                packets.extend(ar.buff(id, 366302, now, None, None, None, false));
                packets.push(
                    Scene {
                        moves: vec![move_event(m.1, 960, 3, id)],
                        skills: vec![skill_event(366301, start, dest, st(ar, id).dash.as_ref().unwrap().target, id, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "cao_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone().filter(|c| c.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive()
                    || !ar.has(cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                {
                    return self.interrupt(ar, id, now, false);
                }
                if dist(ar.a(id).position_at(now), ar.a(cast.target).position_at(now)) <= 72.0 {
                    let tgt = cast.target;
                    return Self::hold(ar, id, cast, tgt, now);
                }
                let Some(m) = ar.a(id).motion else {
                    return self.interrupt(ar, id, now, false);
                };
                if now >= cast.end.min(m.3) {
                    return self.interrupt(ar, id, now, false);
                }
                ar.qc(id, (now + 20).min(cast.end), "cao_dash", json!(serial));
                vec![]
            }
            "cao_hostage" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let tick = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).hostage.clone().filter(|c| c.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive()
                    || !ar.has(cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                {
                    return Self::release(ar, id, now);
                }
                let mut packets = ar
                    .damage(
                        id,
                        cast.power * dl(".2"),
                        now,
                        Dmg { target: Some(cast.target), periodic: true, ..Default::default() },
                    )
                    .0;
                if st(ar, id).hostage.as_ref().map_or(false, |c| c.serial == serial) {
                    if tick < 12 {
                        ar.qc(id, now + 250, "cao_hostage", json!([serial, tick + 1]));
                    } else {
                        packets.extend(Self::release(ar, id, now));
                    }
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target: u32, now: i64) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10)
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if slot == 2 {
            if !ar.has(target)
                || !ar.a(target).alive()
                || ar.a(target).camp == ar.a(id).camp
                || ar.a(target).info.npc()
                || ar.is_untargetable(target)
                || ar.has_buff(target, 366806, now)
                || ar.a(target).ext.caocao_hostage.is_some()
                || dist(start, ar.a(target).position_at(now)) > 264.0
                || !team_visible(ar, id, target, now)
            {
                return vec![];
            }
        }
        if matches!(slot, 0 | 1) && (start == dest || !ar.geometry.inside(dest)) {
            return vec![];
        }
        if slot == 0 {
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            let power = ar.combat_stat(id, "iAttack", now);
            let mut packets = ar.shoot(id, 366100, start, dest, now, power, Shot { school: School::Physical, basic: true, ..Default::default() });
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        let base_cd = match slot {
            1 => 6000,
            2 => 30000,
            10 => 10000,
            _ => 0,
        };
        let cd = now + ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, cd);
        if slot == 1 {
            let power = ar.combat_stat(id, "iAttack", now);
            let mut packets = ar.shoot(id, 366201, start, aimed(start, dest, 480.0, false), now, power * dl("1.83"), Shot { school: School::Physical, through_walls: true, fixed_destination: true, ..Default::default() });
            packets.push(self.cooldown(ar, id, 1, false));
            return packets;
        }
        if slot == 10 {
            let mut packets = Self::start_aura(ar, id, now);
            packets.push(Scene { skills: vec![skill_event(366401, start, start, 0, id, 0)], ..Default::default() }.packet());
            packets.push(self.cooldown(ar, id, 10, false));
            return packets;
        }
        let tpos = ar.a(target).position_at(now);
        let serial = next_serial(ar, id);
        let power = ar.combat_stat(id, "iAttack", now);
        stm(ar, id).ready = Some(GrabCast {
            serial,
            target,
            target_generation: ar.a(target).generation,
            generation: ar.a(id).generation,
            power,
            end: 0,
        });
        ar.qc(id, now + 10, "cao_ready", json!(serial));
        let mut packets = ar.buff(id, 366301, now, Some(target), None, None, false);
        packets.push(Scene { skills: vec![skill_event(366301, start, tpos, target, id, 1)], ..Default::default() }.packet());
        packets.push(self.cooldown(ar, id, 2, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}
