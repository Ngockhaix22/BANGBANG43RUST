//! Port of `server/wolf_actions.py`.
//! kit: 10000040 Wolf

use super::super::arena::{Actor, Arena, Dmg, Flight, Motion, Shot};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, prepare_displacement};
use super::super::num::{dl, Dec, HitResult, School};
use super::super::protocol::{move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 314100), (1, 314201), (2, 314301), (10, 314401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct DashState {
    serial: u64,
    previous: i64,
    power: Dec,
    bullet: u32,
}

#[derive(Clone)]
struct TauntCast {
    serial: u64,
    target_generation: u32,
    generation: u32,
    end: i64,
    version: i64,
    motion: Option<Motion>,
}

struct State {
    serial: u64,
    r_count: i8,
    r_next_charge: i64,
    passive_ready_at: i64,
    counter_ready_at: i64,
    dash: Option<DashState>,
    taunts: IndexMap<u32, TauntCast>,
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

pub struct Wolf;

impl Wolf {
    fn end_dash(ar: &mut Arena, id: u32, now: i64, hit: bool) -> Packets {
        let Some(cast) = stm(ar, id).dash.take() else {
            return vec![];
        };
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
        }
        let mut sc = Scene {
            moves: vec![move_event(pos, 0, 5, id)],
            ..Default::default()
        };
        let b = W::default().u32(cast.bullet).done();
        if hit {
            sc.blown_bullets.push(b);
        } else {
            sc.expired_bullets.push(b);
        }
        let mut packets = vec![sc.packet()];
        packets.extend(ar.remove_buff(id, 314202, now, false));
        packets
    }

    fn end_taunt(ar: &mut Arena, id: u32, tid: u32, cast: &TauntCast, now: i64) -> Packets {
        stm(ar, id).taunts.shift_remove(&tid);
        if !ar.has(tid)
            || ar.a(tid).generation != cast.target_generation
            || ar.a(tid).buff_sources.get(&314303) != Some(&id)
        {
            return vec![];
        }
        if ar.has_buff(tid, 314303, now)
            && ar.a(tid).buff_versions.get(&314303).copied() != Some(cast.version)
        {
            return vec![];
        }
        let mut packets = Vec::new();
        for tpl in [314303, 314304, 314305] {
            packets.extend(ar.remove_buff(tid, tpl, now, false));
        }
        if ar.a(tid).motion.is_some() && ar.a(tid).motion == cast.motion {
            let pos = ar.a(tid).position_at(now);
            {
                let a = ar.am(tid);
                a.position = pos;
                a.motion = None;
                a.forced_until = now;
            }
            packets.push(
                Scene {
                    moves: vec![move_event(pos, 0, 5, tid)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        packets
    }

    #[allow(clippy::too_many_arguments)]
    fn hit(
        ar: &mut Arena,
        id: u32,
        tid: u32,
        raw: Dec,
        now: i64,
        own_ratio: Option<&str>,
        space: bool,
        basic: bool,
        current: bool,
        reflected: bool,
    ) -> Packets {
        let missing = ar.a(id).max_hp - ar.a(id).hp;
        let target_hp = ar.a(tid).hp;
        let vamp = dl(".25")
            + if !basic {
                dl(".25") * missing / ar.a(id).max_hp
            } else {
                Dec::ZERO
            };
        let ls = if current { vamp } else { Dec::ZERO };
        let (mut packets, mut lost) = ar.damage(
            id,
            raw,
            now,
            Dmg {
                target: Some(tid),
                school: School::Physical,
                basic,
                reflected,
                lifesteal: ls,
                ..Default::default()
            },
        );
        if let Some(ratio) = own_ratio {
            if ar.has(tid) && ar.a(tid).alive() {
                let (h, extra_lost) = ar.damage(
                    id,
                    missing * dl(ratio),
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::True,
                        lifesteal: ls,
                        reflected,
                        ..Default::default()
                    },
                );
                packets.extend(h);
                lost = lost || extra_lost;
            }
        }
        let bonus = space || (!basic && lost && current && now >= st(ar, id).passive_ready_at);
        if bonus {
            if current {
                stm(ar, id).passive_ready_at = now + 250;
            }
            if ar.has(tid) && ar.a(tid).alive() {
                packets.extend(
                    ar.damage(
                        id,
                        target_hp * dl(".05"),
                        now,
                        Dmg {
                            target: Some(tid),
                            school: School::True,
                            lifesteal: ls,
                            reflected,
                            ..Default::default()
                        },
                    )
                    .0,
                );
            }
            if current {
                packets.extend(ar.b(id, 314112, now, None));
            }
        }
        packets
    }

    fn r_cast(ar: &mut Arena, id: u32, now: i64, reflected: bool) -> Packets {
        let pos = ar.a(id).position_at(now);
        let mut packets = vec![Scene {
            skills: vec![ar.skill_ev(id, 314401, pos, pos, 0, 0)],
            ..Default::default()
        }
        .packet()];
        let power = ar.combat_stat(id, "iAttack", now);
        for tid in ar.enemies(id, true) {
            if ar.has(tid) && dist(ar.a(id).position_at(now), ar.a(tid).position_at(now)) <= 168.0 {
                packets.extend(Self::hit(
                    ar,
                    id,
                    tid,
                    power,
                    now,
                    Some(".05"),
                    false,
                    false,
                    true,
                    reflected,
                ));
            }
        }
        packets
    }

    fn taunt(ar: &mut Arena, id: u32, tid: u32, now: i64) -> Packets {
        if ar.cc_immune(tid, now, false) {
            return vec![];
        }
        let mut packets = ar.buff(id, 314303, now, Some(tid), Some(3000), None, false);
        if !ar.has_buff(tid, 314303, now) {
            return packets;
        }
        let end = ar
            .active_buffs
            .get(&(tid, 314303))
            .map(|e| e.1)
            .unwrap_or(now);
        for tpl in [314304, 314305] {
            packets.extend(ar.buff(id, tpl, now, Some(tid), Some(3000), None, false));
        }
        let (_, stopped) = prepare_displacement(ar, tid, now, true, false);
        packets.extend(stopped);
        let serial = next_serial(ar, id);
        let cast = TauntCast {
            serial,
            target_generation: ar.a(tid).generation,
            generation: ar.a(id).generation,
            end,
            version: ar.a(tid).buff_versions.get(&314303).copied().unwrap_or(0),
            motion: None,
        };
        stm(ar, id).taunts.insert(tid, cast);
        packets.extend(Self::taunt_step(ar, id, tid, serial, now));
        packets
    }

    fn taunt_step(ar: &mut Arena, id: u32, tid: u32, serial: u64, now: i64) -> Packets {
        if !ar.has(tid) {
            return vec![];
        }
        let Some(cast) = st(ar, id).taunts.get(&tid).filter(|c| c.serial == serial).cloned() else {
            return vec![];
        };
        if !ar.a(id).alive()
            || ar.a(id).generation != cast.generation
            || !ar.a(tid).alive()
            || ar.a(tid).generation != cast.target_generation
            || now >= cast.end
            || !ar.has_buff(tid, 314303, now)
            || ar.a(tid).buff_versions.get(&314303).copied() != Some(cast.version)
        {
            return Self::end_taunt(ar, id, tid, &cast, now);
        }
        let mut packets = Vec::new();
        let pos = ar.a(tid).position_at(now);
        let dest = ar.a(id).position_at(now);
        let npc = ar.a(tid).info.npc();
        let t_types = ar.buff_types(tid, now);
        if (!npc || ar.a(tid).info.flag("taunt_mobile"))
            && !t_types.contains(&30)
            && !t_types.contains(&36)
        {
            let distance = dist(pos, dest);
            if distance > 72.0 {
                let speed = pyround(ar.a(tid).stat_i("iSpeed") as f64 * 0.15).max(1);
                let (origin, stopped) = prepare_displacement(ar, tid, now, false, false);
                packets.extend(stopped);
                let remaining = (dist(origin, dest) - 72.0).max(0.0);
                let step = speed as f64 * 100_i64.min(cast.end - now) as f64 / 1000.0;
                let end = aimed(origin, dest, remaining.min(step), false);
                let elapsed = ar.set_motion(tid, origin, end, speed, now, 1, false);
                ar.am(tid).forced_until = now + elapsed;
                let m = ar.a(tid).motion;
                if let Some(c) = stm(ar, id).taunts.get_mut(&tid) {
                    c.motion = m;
                }
                if let Some(m) = m {
                    packets.push(
                        Scene {
                            moves: vec![move_event(m.1, speed, 1, tid)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                }
            }
        }
        if !ar.is_untargetable(id)
            && dist(pos, dest) <= ar.a(tid).stat_i("nFireRange") as f64
            && ar.geometry.wall_contact(pos, dest, 0.0, &[], false).is_none()
        {
            let prev_forced = ar.forced_basic_actor;
            ar.forced_basic_actor = Some(tid);
            if !npc {
                let tk = ar.a(tid).kit;
                packets.extend(tk.cast(ar, tid, 0, pos, dest, id, now));
            }
            ar.forced_basic_actor = prev_forced;
        }
        ar.qc(
            id,
            (now + 100).min(cast.end),
            "wolf_taunt",
            json!({"tid": tid, "serial": serial}),
        );
        packets
    }
}

impl Kit for Wolf {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn name(&self) -> &'static str {
        "WolfActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State {
            serial: 0,
            r_count: 2,
            r_next_charge: 0,
            passive_ready_at: 0,
            counter_ready_at: 0,
            dash: None,
            taunts: IndexMap::new(),
        })
    }

    fn bot_is_dashing(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).dash.is_some()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let count = if slot == 10 { s.r_count } else { -1 };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let next = if slot == 10 {
            s.r_next_charge.max(0) as u64
        } else {
            0
        };
        let mut body = props(slot_id(slot), slot, count, end, next);
        body.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, body)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.passive_ready_at = 0;
            s.counter_ready_at = 0;
        }
        let mut packets = Vec::new();
        for t in [314101, 314102, 314103, 314104] {
            packets.extend(ar.b(id, t, now, None));
        }
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        while st(ar, id).r_next_charge != 0 && st(ar, id).r_next_charge <= now {
            let cd = ar.skill_cooldown(id, 8000, None);
            {
                let s = stm(ar, id);
                s.r_count = (s.r_count + 1).min(2);
                s.r_next_charge = if s.r_count < 2 {
                    s.r_next_charge + cd
                } else {
                    0
                };
            }
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).dash.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Self::end_dash(ar, id, now, false);
        if !ar.a(id).alive() {
            let list: Vec<(u32, TauntCast)> = st(ar, id)
                .taunts
                .iter()
                .map(|(&tid, c)| (tid, c.clone()))
                .collect();
            for (tid, cast) in list {
                if ar.has(tid) {
                    packets.extend(Self::end_taunt(ar, id, tid, &cast, now));
                }
            }
        }
        packets
    }

    fn on_basic_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        _hit: &HitResult,
        now: i64,
    ) -> Packets {
        if !ar.a(id).alive() || now < st(ar, id).counter_ready_at {
            return vec![];
        }
        stm(ar, id).counter_ready_at = now + 250;
        if ar.rng.random() >= 0.25 {
            return vec![];
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 50, "wolf_counter", json!({"gen": gen}));
        let mut packets = ar.b(id, 314121, now, None);
        packets.extend(ar.b(id, 314122, now, None));
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 314100 {
            f.lifesteal = if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                dl(".25")
            } else {
                Dec::ZERO
            };
            return Some(ar.base_flight(id, f, now));
        }
        None
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "wolf_counter" {
            let gen = data["gen"].as_u64().unwrap_or(0) as u32;
            return if ar.a(id).alive() && ar.a(id).generation == gen {
                Self::r_cast(ar, id, now, true)
            } else {
                vec![]
            };
        }
        if kind == "wolf_taunt" {
            let tid = data["tid"].as_u64().unwrap_or(0) as u32;
            let serial = data["serial"].as_u64().unwrap_or(0);
            return Self::taunt_step(ar, id, tid, serial, now);
        }
        if kind == "wolf_dash" {
            let serial = data["dash"].as_u64().unwrap_or(0);
            let (prev, power) = match st(ar, id).dash.as_ref() {
                Some(d) if d.serial == serial && ar.a(id).alive() => (d.previous, d.power),
                _ => return vec![],
            };
            let start = ar.a(id).position_at(prev);
            let end = ar.a(id).position_at(now);
            let mut best: Option<(f64, u32)> = None;
            for tid in ar.enemies(id, false) {
                if let Some(h) = ar.actor_contact(start, end, tid, prev, now, TANK_CONTACT_RADIUS) {
                    if best.map_or(true, |b| h < b.0 || (h == b.0 && tid < b.1)) {
                        best = Some((h, tid));
                    }
                }
            }
            if let Some((contact, tid)) = best {
                let raw_imp = point_at(start, end, contact);
                let impact = (pyround(raw_imp.0) as f64, pyround(raw_imp.1) as f64);
                let stopped_pos = ar.stop_position(id, now, Some(impact));
                {
                    let a = ar.am(id);
                    a.position = stopped_pos;
                    a.motion = None;
                }
                let mut packets = vec![stop_move(ar.scene_id, id, stopped_pos)];
                packets.extend(Self::end_dash(ar, id, now, true));
                packets.extend(Self::hit(
                    ar,
                    id,
                    tid,
                    power * dl("1.67"),
                    now,
                    Some(".05"),
                    false,
                    false,
                    true,
                    false,
                ));
                for tpl in [314212, 314213] {
                    packets.extend(ar.b(id, tpl, now, Some(tid)));
                }
                let tpos = ar.a(tid).position_at(now);
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 314211, impact, tpos, tid, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                return packets;
            }
            let end_t = match ar.a(id).motion {
                Some(m) if now < m.3 => m.3,
                _ => return Self::end_dash(ar, id, now, false),
            };
            if let Some(d) = stm(ar, id).dash.as_mut() {
                d.previous = now;
            }
            ar.qc(id, (now + 20).min(end_t), "wolf_dash", json!({"dash": serial}));
            return vec![];
        }
        vec![]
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
        let sid = slot_id(slot);
        if sid == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if (slot == 10 && st(ar, id).r_count <= 0) || ((slot == 0 || slot == 1) && start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 30000,
            _ => 4000,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut pkts = ar.shoot(
                id,
                314100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Physical,
                    basic: true,
                    ..Default::default()
                },
            );
            pkts.push(self.cooldown(ar, id, 0, false));
            return pkts;
        }
        if slot == 10 {
            let need = st(ar, id).r_next_charge == 0;
            let ccd = if need {
                ar.skill_cooldown(id, 8000, None)
            } else {
                0
            };
            {
                let s = stm(ar, id);
                s.r_count -= 1;
                if need {
                    s.r_next_charge = now + ccd;
                }
            }
            let mut pkts = Self::r_cast(ar, id, now, false);
            pkts.push(self.cooldown(ar, id, 10, false));
            return pkts;
        }
        let mut packets = vec![Scene {
            skills: vec![ar.skill_ev(id, sid, start, dest, 0, 0)],
            ..Default::default()
        }
        .packet()];
        if slot == 1 {
            let end = aimed(start, dest, 360.0, true);
            let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
            let origin = if !stopped.is_empty() { origin } else { start };
            let elapsed = ar.set_motion(id, origin, end, 720, now, 3, false);
            ar.am(id).forced_until = now + elapsed;
            let bullet = ar.new_id(2);
            let serial = next_serial(ar, id);
            stm(ar, id).dash = Some(DashState {
                serial,
                previous: now,
                power,
                bullet,
            });
            packets.extend(ar.b(id, 314202, now, None));
            packets.extend(stopped);
            let m_end = ar.a(id).motion.map(|m| m.1).unwrap_or(end);
            packets.push(
                Scene {
                    fires: vec![W::default()
                        .u32(bullet)
                        .u32(id)
                        .i16(pyround(start.0) as i16)
                        .i16(pyround(start.1) as i16)
                        .i16(pyround(m_end.0) as i16)
                        .i16(pyround(m_end.1) as i16)
                        .i16(720)
                        .u32(314201)
                        .done()],
                    ..Default::default()
                }
                .packet(),
            );
            packets.push(
                Scene {
                    moves: vec![move_event(m_end, 720, 3, id)],
                    ..Default::default()
                }
                .packet(),
            );
            ar.qc(
                id,
                now + 20_i64.min(elapsed),
                "wolf_dash",
                json!({"dash": serial}),
            );
        } else {
            for tid in ar.enemies(id, true) {
                if ar.has(tid) && dist(start, ar.a(tid).position_at(now)) <= 192.0 {
                    packets.extend(Self::hit(
                        ar,
                        id,
                        tid,
                        power * dl("2.68"),
                        now,
                        Some(".1"),
                        true,
                        false,
                        true,
                        false,
                    ));
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        break;
                    }
                    if ar.has(tid) && ar.a(tid).alive() {
                        packets.extend(Self::taunt(ar, id, tid, now));
                    }
                }
            }
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
