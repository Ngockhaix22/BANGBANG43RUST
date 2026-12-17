//! Port of `server/deadpool_actions.py`.
//! kit: 10000070 Deadpool

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Motion, Shot};
use super::super::bot::team_visible;
use super::super::data::{buff, Row, RowExt};
use super::super::geometry::{dist, point_at, P};
use super::super::melee::{accept_water_reclip, aimed, prepare_displacement};
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{move_event, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 344100), (1, 344201), (2, 344301), (10, 344101)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct MarkInfo {
    target: u32,
    target_generation: u32,
    version: i64,
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    target: u32,
    target_generation: u32,
    version: i64,
}

#[derive(Clone)]
struct RebirthCast {
    serial: u64,
    was_immune: bool,
    was_untargetable: bool,
}

#[derive(Clone)]
struct PushCast {
    target: u32,
    target_generation: u32,
    power: Dec,
    previous: i64,
    end: i64,
    motion: Motion,
    water_motion_origin: Option<Motion>,
    wall: bool,
    hits: HashSet<(u32, u32)>,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    rebirth: Option<RebirthCast>,
    mark: Option<MarkInfo>,
    pushes: HashMap<u64, PushCast>,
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

pub struct Deadpool;

impl Deadpool {
    fn marked_target(ar: &Arena, id: u32, now: i64) -> Option<u32> {
        let mark = st(ar, id).mark.as_ref()?;
        if !ar.actors.contains_key(&mark.target) {
            return None;
        }
        let t = ar.a(mark.target);
        if t.alive()
            && t.generation == mark.target_generation
            && ar.has_buff(mark.target, 344211, now)
            && t.buff_versions.get(&344211).copied() == Some(mark.version)
        {
            Some(mark.target)
        } else {
            None
        }
    }

    fn push(ar: &mut Arena, id: u32, target: u32, start: P, power: Dec, now: i64) -> Packets {
        if !ar.a(target).alive() || ar.cc_immune(target, now, false) {
            return vec![];
        }
        let current = ar.a(target).position_at(now);
        let pos = ar.stop_position(target, now, None);
        let mut direction = (pos.0 - start.0, pos.1 - start.1);
        if direction == (0.0, 0.0) {
            direction = (1.0, 0.0);
        }
        let mut dest = aimed(pos, (pos.0 + direction.0, pos.1 + direction.1), 480.0, true);
        let wall = ar.geometry.wall_contact(pos, dest, 36.0, &[], false);
        if let Some(w) = wall {
            dest = point_at(pos, dest, (w - 0.00001).max(0.0));
        }
        let requested = dest;
        if pos != current {
            let a = ar.am(target);
            a.position = pos;
            a.motion = None;
        }
        let tk = ar.a(target).kit;
        let mut packets = tk.interrupt(ar, target, now, false);
        if pos != current {
            packets.push(stop_move(ar.scene_id, target, pos));
        }
        let duration = ar.set_motion(target, pos, dest, 720, now, 1, false);
        ar.am(target).forced_until = now + duration;
        let motion = ar.a(target).motion.unwrap();
        let hit_wall = wall.is_some() || dist(requested, motion.1) > 0.1;
        let pserial = next_serial(ar, id);
        let tgen = ar.a(target).generation;
        stm(ar, id).pushes.insert(
            pserial,
            PushCast {
                target,
                target_generation: tgen,
                power,
                previous: now,
                end: now + duration,
                motion,
                water_motion_origin: None,
                wall: hit_wall,
                hits: HashSet::new(),
            },
        );
        ar.qc(id, now + duration.min(20), "deadpool_push", json!(pserial));
        packets.extend(ar.buff(id, 344303, now, Some(target), Some(duration), None, false));
        packets.push(
            Scene {
                moves: vec![move_event(motion.1, 720, 1, target)],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }
}

impl Kit for Deadpool {
    fn name(&self) -> &'static str {
        "DeadpoolActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let follow =
            slot == 1 && st(ar, id).mark.is_some() && ar.has_buff(id, 344212, ar.clock());
        let skill = if follow { 344202 } else { slot_id(slot) };
        let end = if follow {
            0
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0)
        };
        ar.cooldown_packet(id, skill, slot, end, changed)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, _now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.ready = None;
            s.rebirth = None;
            s.mark = None;
        }
        {
            let a = ar.am(id);
            a.info.extra.insert("untargetable".into(), json!(false));
            a.info.extra.insert("damage_immune".into(), json!(false));
        }
        vec![self.cooldown(ar, id, 1, true)]
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if attrs.contains(&4) && ar.has_buff(id, 344112, now) {
            let stacks = ar.a(id).buff_stacks.get(&344112).copied().unwrap_or(0);
            dl(".05") * d(stacks)
        } else {
            Dec::ZERO
        }
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).rebirth.as_ref().map(|_| 0)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.rebirth.is_some() || (s.ready.is_some() && action == "attack")
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        st(ar, id).rebirth.is_some() && ar.a(source).camp != ar.a(id).camp
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).rebirth.is_some()
    }

    fn block_heal(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).rebirth.is_some()
    }

    fn commit_hp_override(
        &self,
        ar: &mut Arena,
        id: u32,
        hp: Dec,
        now: i64,
        critical: bool,
    ) -> Option<Packets> {
        if ar.a(id).alive()
            && hp == Dec::ZERO
            && ar.has_buff(id, 344101, now)
            && st(ar, id).rebirth.is_none()
        {
            let (_, stopped) = prepare_displacement(ar, id, now, false, false);
            let mut packets = self.interrupt(ar, id, now, false);
            packets.extend(ar.remove_buff(id, 344101, now, false));
            packets.extend(ar.cleanse(id, now));
            let pos = ar.a(id).position_at(now);
            let was_immune = ar.a(id).info.flag("damage_immune");
            let was_untargetable = ar.a(id).info.flag("untargetable");
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
                a.forced_until = now;
                a.info.extra.insert("untargetable".into(), json!(true));
                a.info.extra.insert("damage_immune".into(), json!(true));
            }
            let serial = next_serial(ar, id);
            stm(ar, id).rebirth = Some(RebirthCast {
                serial,
                was_immune,
                was_untargetable,
            });
            packets.extend(ar.commit_hp_base(id, Dec::ONE, now, critical));
            packets.extend(ar.b(id, 344103, now, None));
            packets.extend(ar.b(id, 344104, now, None));
            ar.qc(id, now + 1000, "deadpool_return", json!(serial));
            packets.extend(stopped);
            packets.push(
                Scene {
                    moves: vec![move_event(pos, 0, 5, id)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(ar.sync_speed(id, now));
            return Some(packets);
        }
        if st(ar, id).rebirth.is_some() && hp < ar.a(id).hp {
            return Some(vec![]);
        }
        None
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, _now: i64, _stun: bool) -> Packets {
        if stm(ar, id).ready.take().is_none() {
            return vec![];
        }
        vec![Packet::new(1583, W::default().u32(id).u32(344202).done())]
    }

    fn notified_of_silence(&self) -> bool {
        true
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        if st(ar, id).ready.is_none() {
            return vec![];
        }
        let eff = buff(template).map_or(0, |r| r.i("nEffectType"));
        if eff == 30 || eff == 35 || eff == 66 {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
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
        if template == 344212 {
            stm(ar, id).mark = None;
            vec![self.cooldown(ar, id, 1, true)]
        } else {
            vec![]
        }
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).mark.is_some() && Self::marked_target(ar, id, now).is_none() {
            packets.extend(ar.remove_buff(id, 344212, now, false));
        }
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 1, now) {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        packets
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template != 344201 || !ar.a(id).alive() || f.source_generation != ar.a(id).generation {
            return vec![];
        }
        let mut packets = ar.b(id, 344211, now, Some(target));
        if ar.has_buff(target, 344211, now)
            && ar.a(target).buff_sources.get(&344211).copied() == Some(id)
        {
            let tgen = ar.a(target).generation;
            let ver = ar.a(target).buff_versions.get(&344211).copied().unwrap_or(0);
            stm(ar, id).mark = Some(MarkInfo {
                target,
                target_generation: tgen,
                version: ver,
            });
            packets.extend(ar.b(id, 344212, now, None));
            packets.push(self.cooldown(ar, id, 1, true));
        }
        packets
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "deadpool_return" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).rebirth.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).rebirth = None;
                {
                    let a = ar.am(id);
                    a.info
                        .extra
                        .insert("damage_immune".into(), json!(cast.was_immune));
                    a.info
                        .extra
                        .insert("untargetable".into(), json!(cast.was_untargetable));
                }
                let mut packets = ar.remove_buff(id, 344103, now, false);
                packets.extend(ar.remove_buff(id, 344104, now, false));
                let half = ar.a(id).max_hp * dl(".5");
                packets.extend(ar.commit_hp_base(id, half, now, false));
                for template in [344106, 344108, 344109, 344110, 344111, 344112, 344113] {
                    packets.extend(ar.b(id, template, now, None));
                }
                let pos = ar.a(id).position_at(now);
                let (ident, pkt) = ar.add_object(id, 344107, pos);
                packets.push(pkt);
                ar.q(id, now + 1000, Kind::ObjectExpire(ident));
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "deadpool_recast" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                if !ar.actors.contains_key(&cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                    || ar.is_untargetable(cast.target)
                    || !ar.has_buff(cast.target, 344211, now)
                    || ar.a(cast.target).buff_versions.get(&344211).copied() != Some(cast.version)
                {
                    return vec![];
                }
                let start = ar.a(id).position_at(now);
                let tpos = ar.a(cast.target).position_at(now);
                let dest = ar.blink_destination(id, start, tpos);
                {
                    let a = ar.am(id);
                    a.position = dest;
                    a.motion = None;
                    a.forced_until = now;
                }
                let mut packets = vec![
                    Scene {
                        moves: vec![move_event(dest, 0, 5, id)],
                        ..Default::default()
                    }
                    .packet(),
                    Scene {
                        skills: vec![ar.skill_ev(id, 344202, start, dest, cast.target, 0)],
                        ..Default::default()
                    }
                    .packet(),
                ];
                let raw = (ar.a(cast.target).max_hp - ar.a(cast.target).hp) * dl(".25");
                let (dp, _) = ar.damage(
                    id,
                    raw,
                    now,
                    Dmg {
                        target: Some(cast.target),
                        school: School::True,
                        ..Default::default()
                    },
                );
                packets.extend(dp);
                packets.extend(ar.b(id, 344204, now, None));
                packets.extend(ar.b(id, 344205, now, Some(cast.target)));
                packets.extend(ar.b(id, 344207, now, Some(cast.target)));
                packets.extend(ar.b(id, 344206, now, None));
                packets
            }
            "deadpool_push" => {
                let pserial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).pushes.get(&pserial).cloned() else {
                    return vec![];
                };
                if !ar.actors.contains_key(&cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                {
                    stm(ar, id).pushes.remove(&pserial);
                    return vec![];
                }
                let tmotion = ar.a(cast.target).motion;
                if tmotion != Some(cast.motion) {
                    let accepted = if let Some(tm) = tmotion {
                        ar.a(cast.target).motion_kind == 1
                            && tm.3 <= cast.end
                            && ar.has_buff(cast.target, 344303, now)
                            && accept_water_reclip(
                                ar,
                                cast.target,
                                Some(cast.motion),
                                &mut cast.water_motion_origin,
                            )
                    } else {
                        false
                    };
                    if accepted {
                        let tm = ar.a(cast.target).motion.unwrap();
                        cast.motion = tm;
                        cast.previous = cast.previous.max(tm.2);
                        cast.end = tm.3;
                        cast.wall = true;
                        stm(ar, id).pushes.insert(pserial, cast.clone());
                    } else {
                        stm(ar, id).pushes.remove(&pserial);
                        return ar.remove_buff(cast.target, 344303, now, false);
                    }
                }
                let start = ar.a(cast.target).position_at(cast.previous);
                let end = ar.a(cast.target).position_at(now);
                let mut contacts: Vec<(f64, u32, (u32, u32))> = Vec::new();
                for other in ar.enemies(id, false) {
                    let key = (other, ar.a(other).generation);
                    if other == cast.target || cast.hits.contains(&key) {
                        continue;
                    }
                    if let Some(hit) =
                        ar.actor_contact(start, end, other, cast.previous, now, 72.0)
                    {
                        contacts.push((hit, other, key));
                    }
                }
                contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                let mut packets = Vec::new();
                for (_, other, key) in contacts {
                    cast.hits.insert(key);
                    if let Some(p) = stm(ar, id).pushes.get_mut(&pserial) {
                        p.hits.insert(key);
                    }
                    for victim in [cast.target, other] {
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl("2.5"),
                            now,
                            Dmg {
                                target: Some(victim),
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        if ar.pk.as_ref().map_or(false, |pk| pk.finished) {
                            return packets;
                        }
                        if ar.a(victim).alive() {
                            packets.extend(ar.b(id, 344305, now, Some(victim)));
                        }
                    }
                    if !ar.a(cast.target).alive() || ar.is_untargetable(cast.target) {
                        return packets;
                    }
                    {
                        let a = ar.am(cast.target);
                        a.motion = Some(cast.motion);
                        a.position = cast.motion.1;
                        a.motion_kind = 1;
                        a.forced_until = cast.end;
                    }
                    packets.push(
                        Scene {
                            moves: vec![move_event(cast.motion.1, 720, 1, cast.target)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                }
                if now >= cast.end {
                    stm(ar, id).pushes.remove(&pserial);
                    {
                        let a = ar.am(cast.target);
                        a.position = end;
                        a.motion = None;
                        a.forced_until = now;
                    }
                    packets.extend(ar.remove_buff(cast.target, 344303, now, false));
                    packets.push(
                        Scene {
                            moves: vec![move_event(end, 0, 5, cast.target)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                    if cast.wall {
                        let (dp, _) = ar.damage(
                            id,
                            cast.power * dl("2.5"),
                            now,
                            Dmg {
                                target: Some(cast.target),
                                ..Default::default()
                            },
                        );
                        packets.extend(dp);
                        packets.extend(ar.b(id, 344307, now, Some(cast.target)));
                    }
                    return packets;
                }
                if let Some(p) = stm(ar, id).pushes.get_mut(&pserial) {
                    p.previous = now;
                }
                ar.qc(id, (now + 20).min(cast.end), "deadpool_push", json!(pserial));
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
        target_id: u32,
        now: i64,
    ) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) {
            return vec![];
        }
        let follow = slot == 1 && st(ar, id).mark.is_some() && ar.has_buff(id, 344212, now);
        if !follow && ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if follow {
            let Some(target) = Self::marked_target(ar, id, now) else {
                return vec![];
            };
            if (target_id != 0 && target_id != target)
                || ar.is_untargetable(target)
                || dist(start, ar.a(target).position_at(now)) > 600.0
                || !team_visible(ar, id, target, now)
            {
                return vec![];
            }
            let mark = st(ar, id).mark.clone().unwrap();
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                target: mark.target,
                target_generation: mark.target_generation,
                version: mark.version,
            });
            ar.qc(id, now + 50, "deadpool_recast", json!(serial));
            let tpos = ar.a(target).position_at(now);
            let mut packets = ar.remove_buff(id, 344212, now, false);
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 344202, start, tpos, target, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            return packets;
        }
        if (slot == 0 || slot == 1) && start == dest {
            return vec![];
        }
        if slot == 2 {
            let enemies = ar.enemies(id, false);
            if !enemies.contains(&target_id)
                || dist(start, ar.a(target_id).position_at(now)) > 168.0
                || !team_visible(ar, id, target_id, now)
            {
                return vec![];
            }
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 15000,
            10 => 8000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = vec![self.cooldown(ar, id, slot, false)];
        if slot == 0 || slot == 1 {
            let raw = if slot == 1 { power * dl("1.85") } else { power };
            packets.extend(ar.shoot(
                id,
                slot_id(slot) as i64,
                start,
                dest,
                now,
                raw,
                Shot {
                    school: School::Physical,
                    basic: slot == 0,
                    through_walls: slot == 1,
                    ..Default::default()
                },
            ));
            return packets;
        }
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, target_id, 0)],
                ..Default::default()
            }
            .packet(),
        );
        if slot == 10 {
            packets.extend(ar.b(id, 344101, now, None));
            return packets;
        }
        let (dp, _) = ar.damage(
            id,
            power * dl("3.58"),
            now,
            Dmg {
                target: Some(target_id),
                ..Default::default()
            },
        );
        packets.extend(dp);
        if ar.pk.as_ref().map_or(false, |pk| pk.finished) {
            return packets;
        }
        packets.extend(Self::push(ar, id, target_id, start, power, now));
        packets
    }
}
