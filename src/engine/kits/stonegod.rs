//! Port of `server/stonegod_actions.py`.
//! kit: 10000109 StoneGod

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::data::{table_row, Row, RowExt};
use super::super::geometry::{dist, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, piercing_step, prepare_displacement};
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 384100), (1, 384201), (2, 384301), (10, 384401)];
const BURROW: [i64; 12] = [
    384201, 384202, 384203, 384204, 384205, 384206, 384207, 384208, 384209, 384210, 384217, 384218,
];
const STORM: [i64; 8] = [
    384401, 384402, 384414, 384415, 384416, 384417, 384418, 384431,
];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    slot: u8,
    skill: u32,
    dest: P,
    power: Dec,
    generation: u32,
    object: Option<u32>,
}

#[derive(Clone)]
struct BurrowCast {
    serial: u64,
    begin: i64,
    phase_end: i64,
    power: Dec,
}

#[derive(Clone)]
struct StormCast {
    serial: u64,
    end: i64,
    count: i64,
    phase_end: i64,
    power: Dec,
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    power: Dec,
    previous: i64,
    end: i64,
    origin: P,
}

#[derive(Clone)]
struct AttachCast {
    serial: u64,
    target: u32,
    target_generation: u32,
    end: i64,
    origin: P,
    was_immune: bool,
    power: Dec,
    max_hp: Dec,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    burrow: Option<BurrowCast>,
    storm: Option<StormCast>,
    dash: Option<DashCast>,
    attach: Option<AttachCast>,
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

pub struct StoneGod;

impl StoneGod {
    fn is_attached(ar: &Arena, id: u32) -> bool {
        if ar.a(id).info.tank_id != 10000109 {
            return false;
        }
        st(ar, id).attach.is_some()
    }

    fn end_storm(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if stm(ar, id).storm.take().is_none() {
            return vec![];
        }
        let cd = ar.skill_cooldown(id, 6000, Some(10));
        ar.am(id).cooldowns.insert(10, now + cd);
        let mut packets = Vec::new();
        for t in STORM {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.push(StoneGod.cooldown(ar, id, 10, true));
        packets.push(StoneGod.cooldown(ar, id, 10, false));
        packets
    }

    fn end_burrow(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if stm(ar, id).burrow.take().is_none() {
            return vec![];
        }
        let cd = ar.skill_cooldown(id, 8000, Some(1));
        ar.am(id).cooldowns.insert(1, now + cd);
        let mut packets = Vec::new();
        for t in BURROW {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.push(StoneGod.cooldown(ar, id, 1, true));
        packets.push(StoneGod.cooldown(ar, id, 1, false));
        packets
    }

    fn end_attach(ar: &mut Arena, id: u32, now: i64, burst: bool) -> Packets {
        if st(ar, id).attach.is_none() {
            return vec![];
        }
        let pos = ar.pos_at(id, now);
        let cast = stm(ar, id).attach.take().unwrap();
        ar.am(id)
            .info
            .extra
            .insert("damage_immune".into(), json!(cast.was_immune));
        let landed = ar.blink_destination(id, cast.origin, pos);
        {
            let a = ar.am(id);
            a.position = landed;
            a.motion = None;
        }
        let mut packets = Vec::new();
        if ar.has(cast.target) && ar.a(cast.target).generation == cast.target_generation {
            for t in [
                384321, 384322, 384331, 384335, 384336, 384337, 384338, 384340,
            ] {
                if ar.a(cast.target).buff_sources.get(&t).copied() == Some(id) {
                    packets.extend(ar.remove_buff(cast.target, t, now, false));
                }
            }
        }
        for t in [384311, 384312, 384333] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.push(
            Scene {
                moves: vec![move_event(landed, 0, 5, id)],
                ..Default::default()
            }
            .packet(),
        );
        if burst && ar.a(id).alive() {
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 384341, landed, landed, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            for enemy in ar.enemies(id, true) {
                if dist(landed, ar.a(enemy).position_at(now)) <= 168.0 {
                    let (dp, _) = ar.damage(
                        id,
                        cast.power * dl("2.24"),
                        now,
                        Dmg {
                            target: Some(enemy),
                            ..Default::default()
                        },
                    );
                    packets.extend(dp);
                    packets.extend(ar.b(id, 384342, now, Some(enemy)));
                }
            }
            let my_camp = ar.a(id).camp;
            for ally in ar.ids() {
                if ar.has(ally)
                    && ar.a(ally).alive()
                    && ar.a(ally).camp == my_camp
                    && dist(landed, ar.a(ally).position_at(now)) <= 168.0
                {
                    packets.extend(ar.add_shield(
                        ally,
                        384343,
                        cast.max_hp * dl(".2"),
                        now,
                        Some(id),
                        None,
                    ));
                }
            }
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn bullet_hit(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let (mut packets, _) = ar.damage(
            id,
            f.raw,
            now,
            Dmg {
                target: Some(target),
                basic: f.basic,
                ..Default::default()
            },
        );
        if !f.basic {
            packets.extend(ar.b(id, 384422, now, Some(target)));
            packets.extend(ar.b(id, 384423, now, Some(target)));
        }
        packets
    }

    fn emerge(ar: &mut Arena, id: u32, serial: u64, now: i64) -> Packets {
        let Some(cast) = st(ar, id).ready.clone() else {
            return vec![];
        };
        if cast.serial != serial || !ar.a(id).alive() {
            return vec![];
        }
        stm(ar, id).ready = None;
        let cur = ar.pos_at(id, now);
        let pos = ar.blink_destination(id, cur, cast.dest);
        let mut packets = Self::end_burrow(ar, id, now);
        if let Some(obj) = cast.object {
            packets.extend(ar.remove_object(obj, true));
        }
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
        }
        packets.push(
            Scene {
                moves: vec![move_event(pos, 0, 5, id)],
                skills: vec![ar.skill_ev(id, 384211, pos, pos, 0, 0)],
                ..Default::default()
            }
            .packet(),
        );
        for target in ar.enemies(id, true) {
            if dist(pos, ar.a(target).position_at(now)) > 168.0 {
                continue;
            }
            let (dp, _) = ar.damage(
                id,
                cast.power * dl("1.62"),
                now,
                Dmg {
                    target: Some(target),
                    ..Default::default()
                },
            );
            packets.extend(dp);
            packets.extend(ar.b(id, 384222, now, Some(target)));
            let tgen = ar.a(target).generation;
            ar.qc(
                id,
                now + 100,
                "stone_fall",
                json!([target, tgen, now + 1000]),
            );
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}

impl Kit for StoneGod {
    fn name(&self) -> &'static str {
        "StoneGodActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let mut skill = slot_id(slot);
        let s = st(ar, id);
        if slot == 1 && s.burrow.as_ref().map_or(false, |b| ar.clock() < b.phase_end) {
            skill = 384211;
        }
        if slot == 10 && s.storm.as_ref().map_or(false, |st| st.count == 5) {
            skill = 384421;
        }
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.ready = None;
            s.burrow = None;
            s.storm = None;
            s.dash = None;
            s.attach = None;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "stone_shield", json!(gen));
        let mut packets = ar.b(id, 384101, now, None);
        packets.extend(ar.b(id, 384103, now, None));
        for (slot, _) in SLOTS {
            packets.push(self.cooldown(ar, id, slot, true));
        }
        packets
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.burrow.is_some() || s.attach.is_some() || s.dash.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.burrow.is_some() || s.attach.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn untargetable(&self, ar: &Arena, id: u32) -> bool {
        let now = ar.clock();
        st(ar, id).attach.is_some()
            || (ar.has_buff(id, 384208, now) && !ar.buff_types(id, now).contains(&32))
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).attach.is_some()
    }

    fn area_targetable(&self, ar: &Arena, id: u32) -> Option<bool> {
        let s = st(ar, id);
        if s.attach.is_some() {
            Some(false)
        } else if s.burrow.is_some() {
            Some(true)
        } else {
            None
        }
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        st(ar, id).attach.is_some() && ar.a(source).camp != ar.a(id).camp
    }

    fn position_override(&self, ar: &Arena, id: u32, now: i64) -> Option<P> {
        let cast = st(ar, id).attach.as_ref()?;
        if ar.has(cast.target) && ar.a(cast.target).generation == cast.target_generation {
            Some(ar.a(cast.target).position_at(now))
        } else {
            None
        }
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        if st(ar, id).attach.as_ref().map(|a| a.target) == Some(target) {
            Self::end_attach(ar, id, now, true)
        } else {
            vec![]
        }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if ar.a(id).alive() && st(ar, id).ready.as_ref().map_or(false, |r| r.slot == 1) {
            return vec![];
        }
        let mut packets = Vec::new();
        if let Some(ready) = stm(ar, id).ready.take() {
            packets.push(Packet::new(
                1583,
                W::default().u32(id).u32(ready.skill).done(),
            ));
            if let Some(obj) = ready.object {
                packets.extend(ar.remove_object(obj, false));
            }
        }
        if stm(ar, id).dash.take().is_some() {
            let pos = ar.stop_position(id, now, None);
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
                a.forced_until = now;
            }
            packets.extend(ar.remove_buff(id, 384302, now, false));
            packets.push(
                Scene {
                    moves: vec![move_event(pos, 0, 5, id)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        if !ar.a(id).alive() {
            packets.extend(Self::end_burrow(ar, id, now));
            packets.extend(Self::end_storm(ar, id, now));
            packets.extend(Self::end_attach(ar, id, now, false));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let Some(row) = table_row("BuffTemplate_table.xml", &[("nBuffId", template)]) else {
            return vec![];
        };
        if matches!(row.i("nEffectType"), 30 | 35 | 66) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        let pierce = f.template == 384421;
        Some(piercing_step(
            ar,
            id,
            f,
            now,
            &Self::bullet_hit,
            pierce,
            TANK_CONTACT_RADIUS,
        ))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "stone_shield" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                ar.qc(id, now + 3000, kind, json!(gen));
                let max_hp = ar.a(id).max_hp;
                ar.add_shield(id, 384111, max_hp * dl(".05"), now, None, None)
            }
            "stone_burrow" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).burrow.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                let missing = ar.a(id).max_hp - ar.a(id).hp;
                let mut packets = ar.restore_hp(id, missing * dl(".05"), now);
                if now == cast.begin + 1000 {
                    for t in [384208, 384217, 384218] {
                        packets.extend(ar.b(id, t, now, None));
                    }
                }
                if now == cast.phase_end {
                    packets.push(self.cooldown(ar, id, 1, true));
                }
                if now == cast.begin + 3500 && st(ar, id).ready.is_none() {
                    let pos = ar.pos_at(id, now);
                    let (ident, pkt) = ar.add_object(id, 384213, pos);
                    packets.push(pkt);
                    let rserial = next_serial(ar, id);
                    let gen = ar.a(id).generation;
                    stm(ar, id).ready = Some(ReadyCast {
                        serial: rserial,
                        slot: 1,
                        skill: 384211,
                        dest: pos,
                        power: cast.power,
                        generation: gen,
                        object: Some(ident),
                    });
                    ar.qc(id, now + 500, "stone_emerge", json!(rserial));
                }
                packets
            }
            "stone_emerge" => Self::emerge(ar, id, data.as_u64().unwrap_or(0), now),
            "stone_fall" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let gen = data[1].as_u64().unwrap_or(0) as u32;
                let finish = data[2].as_i64().unwrap_or(0);
                if !ar.has(ident) || !ar.a(ident).alive() || ar.a(ident).generation != gen {
                    return vec![];
                }
                if ar.has_buff(ident, 384222, now) && now < finish {
                    ar.qc(id, (now + 100).min(finish), kind, data.clone());
                    return vec![];
                }
                ar.buff(id, 384223, now, Some(ident), Some(2000), None, false)
            }
            "stone_storm" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(mut cast) = st(ar, id).storm.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                let mut packets = Vec::new();
                if cast.count < 5 && cast.phase_end <= now {
                    cast.count = 0;
                    for t in 384414..384418 {
                        packets.extend(ar.remove_buff(id, t, now, false));
                    }
                }
                let my_pos = ar.pos_at(id, now);
                for target in ar.enemies(id, true) {
                    let distance = dist(my_pos, ar.a(target).position_at(now));
                    if distance > 192.0 {
                        continue;
                    }
                    packets.extend(ar.b(id, 384411, now, Some(target)));
                    if distance <= 120.0 {
                        packets.extend(ar.b(id, 384412, now, Some(target)));
                    }
                    let mult = if distance > 120.0 { d(5) } else { Dec::ONE };
                    let (res, lost) = ar.damage(
                        id,
                        cast.power * dl(".25") * mult,
                        now,
                        Dmg {
                            target: Some(target),
                            ..Default::default()
                        },
                    );
                    packets.extend(res);
                    if lost && cast.count < 5 {
                        for t in 384414..384418 {
                            packets.extend(ar.remove_buff(id, t, now, false));
                        }
                        cast.count += 1;
                        cast.phase_end = now + 3000;
                        packets.extend(ar.b(id, 384413 + cast.count, now, None));
                        if cast.count == 5 {
                            cast.phase_end = now + 5000;
                            packets.extend(ar.remove_buff(id, 384402, now, false));
                            packets.extend(ar.b(id, 384431, now, None));
                            ar.am(id).cooldowns.insert(10, now);
                            stm(ar, id).storm = Some(cast.clone());
                            packets.push(self.cooldown(ar, id, 10, true));
                            ar.qc(id, cast.phase_end, "stone_storm_end", json!(serial));
                        }
                    }
                }
                stm(ar, id).storm = Some(cast.clone());
                if now < cast.end {
                    ar.qc(id, (now + 500).min(cast.end), kind, json!(serial));
                } else if cast.count < 5 {
                    packets.extend(Self::end_storm(ar, id, now));
                }
                packets
            }
            "stone_storm_end" => {
                let serial = data.as_u64().unwrap_or(0);
                if st(ar, id).storm.as_ref().map(|s| s.serial) == Some(serial) {
                    Self::end_storm(ar, id, now)
                } else {
                    vec![]
                }
            }
            "stone_cast" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let mut packets = ar.sync_speed(id, now);
                let start = ar.pos_at(id, now);
                if cast.slot == 10 {
                    let angle = (cast.dest.1 - start.1).atan2(cast.dest.0 - start.0);
                    for deg in [0.0f64, 72.0, -72.0, 144.0, -144.0] {
                        let a = angle + deg.to_radians();
                        let dest = (
                            pyround(start.0 + 480.0 * a.cos()) as f64,
                            pyround(start.1 + 480.0 * a.sin()) as f64,
                        );
                        packets.extend(ar.shoot(
                            id,
                            384421,
                            start,
                            dest,
                            now,
                            cast.power * dl("2.08"),
                            Shot {
                                school: School::Physical,
                                through_walls: true,
                                ..Default::default()
                            },
                        ));
                    }
                    return packets;
                }
                let ddest = aimed(start, cast.dest, 480.0, true);
                let duration = ar.set_motion(id, start, ddest, 960, now, 3, false);
                ar.am(id).forced_until = now + duration;
                let dserial = next_serial(ar, id);
                stm(ar, id).dash = Some(DashCast {
                    serial: dserial,
                    power: cast.power,
                    previous: now,
                    end: now + duration,
                    origin: start,
                });
                packets.extend(ar.buff(id, 384302, now, None, Some(duration), None, false));
                let mdest = ar.a(id).motion.map(|m| m.1).unwrap_or(ddest);
                packets.push(
                    Scene {
                        moves: vec![move_event(mdest, 960, 3, id)],
                        ..Default::default()
                    }
                    .packet(),
                );
                ar.qc(id, now + duration.min(20), "stone_dash", json!(dserial));
                packets
            }
            "stone_dash" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).dash.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                let start = ar.a(id).position_at(cast.previous);
                let end = ar.a(id).position_at(now);
                let mut contacts: Vec<(f64, u32)> = Vec::new();
                for target in ar.ids() {
                    if target == id
                        || !ar.a(target).alive()
                        || ar.a(target).info.int("npc_template") != 0
                        || ar.is_untargetable(target)
                        || Self::is_attached(ar, target)
                    {
                        continue;
                    }
                    if let Some(h) =
                        ar.actor_contact(start, end, target, cast.previous, now, TANK_CONTACT_RADIUS)
                    {
                        contacts.push((h, target));
                    }
                }
                if !contacts.is_empty() {
                    contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                    let target = contacts[0].1;
                    let tgen = ar.a(target).generation;
                    let was_immune = ar.a(id).info.flag("damage_immune");
                    let max_hp = ar.a(id).max_hp;
                    {
                        let a = ar.am(id);
                        a.motion = None;
                        a.forced_until = now;
                        a.info.extra.insert("damage_immune".into(), json!(true));
                    }
                    let aserial = next_serial(ar, id);
                    {
                        let s = stm(ar, id);
                        s.dash = None;
                        s.attach = Some(AttachCast {
                            serial: aserial,
                            target,
                            target_generation: tgen,
                            end: now + 5000,
                            origin: cast.origin,
                            was_immune,
                            power: cast.power,
                            max_hp,
                        });
                    }
                    let mut packets = ar.remove_buff(id, 384302, now, false);
                    for t in [384311, 384312] {
                        packets.extend(ar.buff(id, t, now, None, Some(5000), None, false));
                    }
                    for t in [384321, 384322] {
                        packets.extend(ar.b(id, t, now, Some(target)));
                    }
                    ar.qc(id, now + 500, "stone_attach", json!(aserial));
                    packets.extend(ar.sync_speed(id, now));
                    return packets;
                }
                if now >= cast.end || ar.a(id).motion.map_or(true, |m| now >= m.3) {
                    stm(ar, id).dash = None;
                    ar.am(id).forced_until = now;
                    return ar.remove_buff(id, 384302, now, false);
                }
                if let Some(d) = stm(ar, id).dash.as_mut() {
                    d.previous = now;
                }
                ar.qc(id, (now + 20).min(cast.end), kind, json!(serial));
                vec![]
            }
            "stone_attach" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).attach.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                if !ar.has(cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                {
                    return Self::end_attach(ar, id, now, true);
                }
                let my_pos = ar.pos_at(id, now);
                let tpos = ar.a(cast.target).position_at(now);
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 384331, my_pos, tpos, cast.target, 0)],
                    ..Default::default()
                }
                .packet()];
                let dur = (cast.end - now).max(1).min(600);
                packets.extend(ar.buff(id, 384333, now, None, Some(dur), None, false));
                if ar.a(cast.target).camp == ar.a(id).camp {
                    packets.extend(ar.add_shield(
                        cast.target,
                        384334,
                        cast.max_hp * dl(".1"),
                        now,
                        Some(id),
                        None,
                    ));
                    for t in [384335, 384336] {
                        packets.extend(ar.b(id, t, now, Some(cast.target)));
                    }
                } else {
                    for t in [384337, 384338] {
                        packets.extend(ar.b(id, t, now, Some(cast.target)));
                    }
                    let (dp, _) = ar.damage(
                        id,
                        cast.power * dl(".35"),
                        now,
                        Dmg {
                            target: Some(cast.target),
                            periodic: true,
                            ..Default::default()
                        },
                    );
                    packets.extend(dp);
                }
                if st(ar, id).attach.as_ref().map(|a| a.serial) != Some(serial) {
                    return packets;
                }
                packets.extend(ar.b(id, 384340, now, Some(cast.target)));
                if now >= cast.end {
                    packets.extend(Self::end_attach(ar, id, now, true));
                } else {
                    ar.qc(id, now + 500, kind, json!(serial));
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
        let e2 = slot == 1
            && st(ar, id)
                .burrow
                .as_ref()
                .map_or(false, |b| b.begin + 1000 <= now && now < b.phase_end)
            && st(ar, id).ready.is_none();
        let r2 = slot == 10 && st(ar, id).storm.as_ref().map_or(false, |s| s.count == 5);
        if slot_id(slot) == 0
            || !ar.a(id).alive()
            || ar.skill_sealed(id, slot, now)
            || (ar.blocked(id, "attack", now) && !e2)
            || now < ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0)
        {
            return vec![];
        }
        if (matches!(slot, 0 | 2) || r2) && start == dest {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let mut packets = Vec::new();
        let mut stopped = Vec::new();
        if slot == 0 {
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            packets.extend(ar.shoot(
                id,
                384100,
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
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if e2 {
            if !ar.geometry.inside(dest) || dist(start, dest) > 480.0 {
                return vec![];
            }
            let bdest = ar.blink_destination(id, start, dest);
            let (ident, pkt) = ar.add_object(id, 384213, bdest);
            packets.push(pkt);
            let rserial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ready = Some(ReadyCast {
                serial: rserial,
                slot: 1,
                skill: 384211,
                dest: bdest,
                power,
                generation: gen,
                object: Some(ident),
            });
            packets.extend(ar.remove_buff(id, 384207, now, false));
            if let Some(b) = stm(ar, id).burrow.as_mut() {
                b.phase_end = now;
            }
            ar.qc(id, now + 500, "stone_emerge", json!(rserial));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 384211, start, bdest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
            );
        } else if slot == 1 {
            let (body, stp) = prepare_displacement(ar, id, now, false, false);
            let pos = if !stp.is_empty() { body } else { start };
            stopped = stp;
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
            }
            let bserial = next_serial(ar, id);
            stm(ar, id).burrow = Some(BurrowCast {
                serial: bserial,
                begin: now,
                phase_end: now + 3000,
                power,
            });
            ar.am(id).cooldowns.insert(1, now + 1000);
            for t in (384201..384208).chain([384209, 384210]) {
                packets.extend(ar.b(id, t, now, None));
            }
            let max_hp = ar.a(id).max_hp;
            packets.extend(ar.add_shield(id, 384111, max_hp * dl(".05"), now, None, None));
            for step in 1..=8 {
                ar.qc(id, now + 500 * step, "stone_burrow", json!(bserial));
            }
            packets.push(self.cooldown(ar, id, 1, true));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 384201, start, start, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
        } else if slot == 10 && !r2 {
            let sserial = next_serial(ar, id);
            stm(ar, id).storm = Some(StormCast {
                serial: sserial,
                end: now + 5000,
                count: 0,
                phase_end: now + 3000,
                power,
            });
            ar.am(id).cooldowns.insert(10, now + 5000);
            packets.extend(ar.b(id, 384401, now, None));
            packets.extend(ar.b(id, 384402, now, None));
            ar.qc(id, now + 500, "stone_storm", json!(sserial));
        } else {
            packets.extend(Self::end_storm(ar, id, now));
            if slot == 2 {
                let cd = ar.skill_cooldown(id, 30000, Some(2));
                ar.am(id).cooldowns.insert(2, now + cd);
            }
            let skill = if slot == 10 { 384421 } else { 384301 };
            let (body, stp) = prepare_displacement(ar, id, now, false, false);
            let pos = if !stp.is_empty() { body } else { start };
            stopped = stp;
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
            }
            let rserial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ready = Some(ReadyCast {
                serial: rserial,
                slot,
                skill,
                dest,
                power,
                generation: gen,
                object: None,
            });
            ar.qc(
                id,
                now + if slot == 10 { 150 } else { 300 },
                "stone_cast",
                json!(rserial),
            );
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, skill, start, dest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}
