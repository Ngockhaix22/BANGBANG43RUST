//! Port of `server/assassin_actions.py`.
//! kit: 10000048 Assassin

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::Row;
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 322100), (1, 322201), (2, 322301), (10, 322401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    dest: P,
    power: Dec,
    generation: u32,
}

#[derive(Clone, PartialEq, Eq)]
enum DashKind {
    Roll,
    Track,
    Pierce,
}

#[derive(Clone)]
struct DashCast {
    serial: u64,
    kind: DashKind,
    start: P,
    previous: i64,
    generation: u32,
    hits: HashSet<(u32, u32)>,
    target: u32,
    target_generation: u32,
    aim: P,
    power: Dec,
    critical: bool,
}

#[derive(Clone)]
struct MarkEntry {
    serial: u64,
    target_generation: u32,
    source_generation: u32,
    version: i64,
    end: i64,
    first: bool,
    multiplier: Dec,
}

struct State {
    serial: u64,
    space_count: i64,
    space_next_charge: i64,
    ready: Option<ReadyCast>,
    dash: Option<DashCast>,
    marks: HashMap<u32, MarkEntry>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            space_count: 3,
            space_next_charge: 0,
            ready: None,
            dash: None,
            marks: HashMap::new(),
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

pub struct Assassin;

impl Assassin {
    fn basic_slot(ar: &Arena, id: u32) -> Packets {
        vec![
            Assassin.cooldown(ar, id, 0, true),
            Assassin.cooldown(ar, id, 0, false),
        ]
    }

    fn space_slot(ar: &Arena, id: u32) -> Packets {
        vec![
            Assassin.cooldown(ar, id, 2, true),
            Assassin.cooldown(ar, id, 2, false),
        ]
    }

    fn stab_target(ar: &Arena, id: u32, start: P, cursor: P, now: i64) -> Option<u32> {
        let my_camp = ar.a(id).camp;
        let mut candidates: Vec<(u32, f64, f64)> = Vec::new();
        for a in ar.actors.values() {
            if !matches!(a.camp, 1 | 2)
                || a.camp == my_camp
                || !a.alive()
                || a.info.int("npc_template") != 0
                || ar.is_untargetable(a.id)
            {
                continue;
            }
            let types = ar.buff_types(a.id, now);
            if (types.contains(&26) && !types.contains(&32)) || !team_visible(ar, id, a.id, now) {
                continue;
            }
            let pos = a.position_at(now);
            let distance = dist(start, pos);
            if distance > 0.0 && distance <= 300.0 {
                candidates.push((a.id, distance, dist(cursor, pos)));
            }
        }
        let mut near: Vec<(u32, f64, f64)> =
            candidates.iter().copied().filter(|r| r.2 <= 72.0).collect();
        if !near.is_empty() {
            near.sort_by(|a, b| {
                a.2.total_cmp(&b.2)
                    .then_with(|| a.1.total_cmp(&b.1))
                    .then_with(|| a.0.cmp(&b.0))
            });
            return Some(near[0].0);
        }
        candidates.sort_by(|a, b| {
            let ra = ar.a(a.0).hp / ar.a(a.0).max_hp;
            let rb = ar.a(b.0).hp / ar.a(b.0).max_hp;
            ra.cmp(&rb)
                .then_with(|| a.1.total_cmp(&b.1))
                .then_with(|| a.0.cmp(&b.0))
        });
        candidates.first().map(|r| r.0)
    }

    fn isolated(ar: &Arena, id: u32, now: i64) -> bool {
        let my_camp = ar.a(id).camp;
        let my_pos = ar.a(id).position_at(now);
        !ar.actors.values().any(|a| {
            a.id != id
                && a.alive()
                && a.camp == my_camp
                && !a.info.flag("map_object")
                && dist(my_pos, a.position_at(now)) <= 300.0
        })
    }

    fn visibility(ar: &mut Arena, id: u32, now: i64) {
        let types = ar.buff_types(id, now);
        let unt = types.contains(&26) && !types.contains(&32);
        ar.am(id)
            .info
            .extra
            .insert("untargetable".into(), json!(unt));
    }

    fn reveal(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.remove_buff(id, 322201, now, false);
        packets.extend(ar.remove_buff(id, 322303, now, false));
        packets
    }

    fn end_dash(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut pos = ar.a(id).position_at(now);
        if let Some(dash) = st(ar, id).dash.as_ref() {
            pos = ar.move_destination(id, dash.start, pos);
        }
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
            a.forced_until = now;
        }
        stm(ar, id).dash = None;
        let mut packets = vec![stop_move(ar.scene_id, id, pos)];
        for t in [322311, 322312, 322341, 50353] {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn deal(
        ar: &mut Arena,
        id: u32,
        raw: Dec,
        target: u32,
        now: i64,
        generation: u32,
        basic: bool,
        school: School,
        multiplier: Option<Dec>,
        critical_handled: bool,
    ) -> Packets {
        let mult = multiplier.unwrap_or_else(|| {
            if Self::isolated(ar, id, now) {
                dl("1.25")
            } else {
                Dec::ONE
            }
        });
        let was_alive = ar.a(target).alive();
        let (mut packets, _) = ar.damage(
            id,
            raw * mult,
            now,
            Dmg {
                target: Some(target),
                basic,
                school,
                critical_handled,
                critical_display: critical_handled,
                ..Default::default()
            },
        );
        if ar.pk_finished() {
            return packets;
        }
        if was_alive
            && !ar.a(target).alive()
            && ar.a(id).alive()
            && generation == ar.a(id).generation
        {
            ar.am(id).cooldowns.insert(1, 0);
            ar.am(id).cooldowns.insert(10, 0);
            packets.push(Assassin.cooldown(ar, id, 1, false));
            packets.push(Assassin.cooldown(ar, id, 10, false));
            packets.extend(ar.b(id, 322113, now, None));
        }
        packets
    }

    fn mark(ar: &mut Arena, id: u32, target: u32, _power: Dec, generation: u32, now: i64) -> Packets {
        if !ar.a(target).alive() {
            return vec![];
        }
        let mut fake_map = HashMap::new();
        fake_map.insert("nEffectType".to_string(), "201".to_string());
        let fake = Row::new(fake_map);
        let tk = ar.a(target).kit;
        if tk.reject_buff_mut(ar, target, &fake, id, now) {
            return vec![];
        }
        let mut packets = Vec::new();
        for t in [322402, 322403, 322404, 322405, 322406, 322407, 322409] {
            packets.extend(ar.b(id, t, now, Some(target)));
        }
        if !ar.has_buff(target, 322404, now)
            || ar.a(target).buff_sources.get(&322404).copied() != Some(id)
        {
            return packets;
        }
        let serial = next_serial(ar, id);
        let tgen = ar.a(target).generation;
        let ver = ar.a(target).buff_versions.get(&322404).copied().unwrap_or(0);
        let mult = if Self::isolated(ar, id, now) {
            dl("1.25")
        } else {
            Dec::ONE
        };
        stm(ar, id).marks.insert(
            target,
            MarkEntry {
                serial,
                target_generation: tgen,
                source_generation: generation,
                version: ver,
                end: now + 3000,
                first: true,
                multiplier: mult,
            },
        );
        ar.qc(id, now + 3000, "assassin_mark_end", json!([target, serial]));
        packets
    }

    fn own_mark(ar: &Arena, id: u32, target: u32, now: i64) -> Option<MarkEntry> {
        let m = st(ar, id).marks.get(&target)?;
        if m.end > now
            && m.target_generation == ar.a(target).generation
            && ar.has_buff(target, 322404, now)
            && ar.a(target).buff_versions.get(&322404).copied() == Some(m.version)
        {
            Some(m.clone())
        } else {
            None
        }
    }

    fn basic_hit(
        ar: &mut Arena,
        id: u32,
        target: u32,
        power: Dec,
        generation: u32,
        now: i64,
        stab: bool,
        critical: bool,
    ) -> Packets {
        let mark = Self::own_mark(ar, id, target, now);
        let ratio = if stab { dl("1.8") } else { Dec::ONE };
        let mut amp = if mark.is_some() { dl(".25") } else { Dec::ZERO };
        if stab
            && ar.has_buff(target, 322322, now)
            && ar.a(target).buff_sources.get(&322322).copied() == Some(id)
        {
            let stacks = ar.a(target).buff_stacks.get(&322322).copied().unwrap_or(0) as i64;
            amp += dl(".25") * d(stacks);
        }
        let raw = power * ratio * (Dec::ONE + amp) * if critical { dl("1.5") } else { Dec::ONE };
        let mut packets = Self::deal(
            ar,
            id,
            raw,
            target,
            now,
            generation,
            true,
            School::Physical,
            None,
            critical,
        );
        if ar.pk_finished() {
            return packets;
        }
        if let Some(m) = mark {
            if m.first && generation == m.source_generation && generation == ar.a(id).generation && ar.a(id).alive() {
                if let Some(me) = stm(ar, id).marks.get_mut(&target) {
                    if me.serial == m.serial {
                        me.first = false;
                    }
                }
                packets.extend(ar.restore_hp(id, power * dl("1.5"), now));
                packets.extend(ar.b(id, 322422, now, None));
                packets.extend(ar.b(id, 322431, now, Some(target)));
            }
        }
        if stab {
            packets.extend(ar.b(id, 322322, now, Some(target)));
            packets.extend(ar.b(id, 322323, now, Some(target)));
            let my_pos = ar.a(id).position_at(now);
            let tpos = ar.a(target).position_at(now);
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 322321, my_pos, tpos, target, 0)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        packets
    }

    fn start_dash(
        ar: &mut Arena,
        id: u32,
        start: P,
        dest: P,
        now: i64,
        kind: DashKind,
        target: u32,
        target_generation: u32,
        aim: P,
        power: Dec,
        critical: bool,
    ) -> Packets {
        let mk = if kind == DashKind::Roll { 4 } else { 3 };
        let duration = ar.set_motion(id, start, dest, 720, now, mk, false);
        ar.am(id).forced_until = now + duration;
        let serial = next_serial(ar, id);
        let gen = ar.a(id).generation;
        stm(ar, id).dash = Some(DashCast {
            serial,
            kind,
            start,
            previous: now,
            generation: gen,
            hits: HashSet::new(),
            target,
            target_generation,
            aim,
            power,
            critical,
        });
        ar.qc(id, now + duration.min(20), "assassin_dash", json!(serial));
        let mut packets = ar.b(id, 50353, now, None);
        packets.push(stop_move(ar.scene_id, id, start));
        let mdest = ar.a(id).motion.map(|m| m.1).unwrap_or(dest);
        let mkind = ar.a(id).motion_kind;
        packets.push(
            Scene {
                moves: vec![move_event(mdest, 720, mkind, id)],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn dash_step(ar: &mut Arena, id: u32, serial: u64, now: i64) -> Packets {
        if ar.pk_finished() {
            stm(ar, id).dash = None;
            return vec![];
        }
        let Some(dash) = st(ar, id).dash.clone() else {
            return vec![];
        };
        if dash.serial != serial || !ar.a(id).alive() || dash.generation != ar.a(id).generation {
            return vec![];
        }
        if ar.a(id).motion.is_none() {
            return Self::end_dash(ar, id, now);
        }
        let start = ar.a(id).position_at(dash.previous);
        let end = ar.a(id).position_at(now);
        let my_camp = ar.a(id).camp;
        let mut packets = Vec::new();
        let mut touched = false;
        if dash.kind != DashKind::Roll {
            for tid in ar.ids() {
                if !ar.has(tid) {
                    continue;
                }
                let tgen = ar.a(tid).generation;
                let key = (tid, tgen);
                let already_hit = st(ar, id)
                    .dash
                    .as_ref()
                    .map_or(true, |d| d.hits.contains(&key));
                if ar.a(tid).alive() && ar.a(tid).camp != my_camp && !already_hit {
                    if ar
                        .actor_contact(start, end, tid, dash.previous, now, TANK_CONTACT_RADIUS)
                        .is_some()
                    {
                        if let Some(d) = stm(ar, id).dash.as_mut() {
                            d.hits.insert(key);
                        }
                        packets.extend(Self::basic_hit(
                            ar,
                            id,
                            tid,
                            dash.power,
                            dash.generation,
                            now,
                            true,
                            dash.critical,
                        ));
                        if ar.pk_finished() {
                            stm(ar, id).dash = None;
                            return packets;
                        }
                        if st(ar, id).dash.as_ref().map(|d| d.serial) != Some(serial) {
                            return packets;
                        }
                        if ar.a(id).motion.is_none() {
                            packets.extend(Self::end_dash(ar, id, now));
                            return packets;
                        }
                        if tid == dash.target {
                            touched = true;
                        }
                    }
                }
            }
        }
        if dash.kind == DashKind::Track {
            let t_alive = ar.has(dash.target)
                && ar.a(dash.target).alive()
                && ar.a(dash.target).generation == dash.target_generation;
            let my_m = ar.a(id).motion.unwrap();
            if touched || now >= my_m.3 || !t_alive {
                let mut direction = my_m.1;
                if direction == start {
                    direction = dash.aim;
                }
                let ratio = (dist(start, end) + 240.0) / dist(start, direction).max(1.0);
                let pdest = point_at(start, direction, ratio);
                if let Some(d) = stm(ar, id).dash.as_mut() {
                    d.kind = DashKind::Pierce;
                }
                ar.set_motion(id, end, pdest, 720, now, 4, false);
                let (mdest, mend) = ar.a(id).motion.map(|m| (m.1, m.3)).unwrap_or((pdest, now));
                ar.am(id).forced_until = mend;
                packets.extend(ar.remove_buff(id, 322312, now, false));
                for t in [322332, 322341] {
                    packets.extend(ar.b(id, t, now, None));
                }
                packets.push(
                    Scene {
                        moves: vec![move_event(mdest, 720, 4, id)],
                        ..Default::default()
                    }
                    .packet(),
                );
            } else {
                let tpos = ar.a(dash.target).position_at(now);
                if tpos != my_m.1 {
                    ar.set_motion(id, end, tpos, 720, now, 3, false);
                    let (mdest, mend) = ar.a(id).motion.map(|m| (m.1, m.3)).unwrap_or((tpos, now));
                    ar.am(id).forced_until = mend;
                    packets.push(
                        Scene {
                            moves: vec![move_event(mdest, 720, 3, id)],
                            ..Default::default()
                        }
                        .packet(),
                    );
                }
            }
        } else if ar.a(id).motion.map_or(true, |m| now >= m.3) {
            packets.extend(Self::end_dash(ar, id, now));
            return packets;
        }
        let mend = ar.a(id).motion.map(|m| m.3).unwrap_or(now);
        if let Some(d) = stm(ar, id).dash.as_mut() {
            d.previous = now;
        }
        ar.qc(id, (now + 20).min(mend), "assassin_dash", json!(serial));
        packets
    }
}

impl Kit for Assassin {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.space_next_charge]
    }

    fn name(&self) -> &'static str {
        "AssassinActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(2)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let recast = slot == 2 && ar.has_buff(id, 322302, ar.clock());
        let body = if recast {
            props(322311, slot, -1, 0, 0)
        } else {
            let s = st(ar, id);
            let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
            props(
                slot_id(slot),
                slot,
                if slot == 2 { s.space_count as i8 } else { -1 },
                end,
                if slot == 2 {
                    s.space_next_charge.max(0) as u64
                } else {
                    0
                },
            )
        };
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            Packet::new(1572, W::default().bytes(&body).u32(id).done())
        }
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if attrs.contains(&1) && ar.has_buff(id, 322101, now) {
            -dl(".25")
        } else {
            Dec::ZERO
        }
    }

    fn speed_override(&self, ar: &Arena, id: u32, now: i64) -> Option<i64> {
        let mut value = ar.speed_base(id, now);
        if ar.has_buff(id, 322113, now) && ar.has_buff(id, 322203, now) {
            value -= pyround(ar.a(id).stat_i("iSpeed") as f64 * 0.25);
        }
        Some(value.max(0))
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for t in [322102, 322103] {
            packets.extend(ar.b(id, t, now, None));
        }
        Self::visibility(ar, id, now);
        packets.extend(Self::basic_slot(ar, id));
        packets.extend(Self::space_slot(ar, id));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).dash.is_some() && ar.a(id).motion.is_none() {
            packets.extend(Self::end_dash(ar, id, now));
        }
        let isolated = ar.a(id).alive() && Self::isolated(ar, id, now);
        if isolated && !ar.has_buff(id, 322101, now) {
            packets.extend(ar.b(id, 322101, now, None));
        } else if !isolated && ar.has_buff(id, 322101, now) {
            packets.extend(ar.remove_buff(id, 322101, now, false));
        }
        Self::visibility(ar, id, now);
        if st(ar, id).space_next_charge != 0 && now >= st(ar, id).space_next_charge {
            while st(ar, id).space_count < 3 && now >= st(ar, id).space_next_charge {
                let add = ar.skill_cooldown(id, 6000, None);
                let s = stm(ar, id);
                s.space_count += 1;
                s.space_next_charge += add;
            }
            if st(ar, id).space_count == 3 {
                stm(ar, id).space_next_charge = 0;
            }
            packets.push(self.cooldown(ar, id, 2, false));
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
        existed: bool,
    ) -> Packets {
        let mut packets = Vec::new();
        if template == 322201 && existed {
            for other in [322202, 322203, 322204] {
                packets.extend(ar.remove_buff_base(id, other, now, false));
            }
            if ar.a(id).alive() {
                for other in [322211, 322212, 322213, 322214] {
                    packets.extend(ar.buff(id, other, now, None, Some(3000), None, false));
                }
            }
        }
        if template == 322302 && existed {
            packets.extend(Self::space_slot(ar, id));
        }
        if matches!(template, 322201 | 322202 | 322303) {
            Self::visibility(ar, id, now);
        }
        packets
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = if st(ar, id).dash.is_some() {
            Self::end_dash(ar, id, now)
        } else {
            vec![]
        };
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(322401).done()));
        }
        if !ar.a(id).alive() {
            ar.am(id)
                .info
                .extra
                .insert("untargetable".into(), json!(false));
        }
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, _now: i64) -> Packets {
        stm(ar, id).marks.remove(&target);
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        let span = (f.finish - f.begin).max(1) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let my_camp = ar.a(id).camp;
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for tid in ar.ids() {
            let a = ar.a(tid);
            if a.alive() && a.camp != my_camp && !f.hits.contains(&(tid, a.generation)) {
                if let Some(h) =
                    ar.actor_contact(start, end, tid, f.previous, now, TANK_CONTACT_RADIUS)
                {
                    contacts.push((h, tid));
                }
            }
        }
        let wall = if f.template == 322100 {
            ar.geometry.wall_contact(start, end, 0.0, &[], true)
        } else {
            None
        };
        contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let mut packets = Vec::new();
        for (contact, ident) in contacts {
            if wall.map_or(false, |w| contact >= w) {
                break;
            }
            let tgen = ar.a(ident).generation;
            f.hits.insert((ident, tgen));
            if ar.projectile_blocked(id, ident, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            if f.template == 322100 {
                packets.extend(Self::basic_hit(
                    ar,
                    id,
                    ident,
                    f.power,
                    f.source_generation,
                    now,
                    false,
                    f.proc_,
                ));
                packets.push(blown(f.id));
                return Some(packets);
            }
            packets.extend(Self::deal(
                ar,
                id,
                f.raw,
                ident,
                now,
                f.source_generation,
                false,
                School::Physical,
                None,
                false,
            ));
            packets.extend(Self::mark(ar, id, ident, f.power, f.source_generation, now));
        }
        if now >= f.finish || wall.is_some() {
            packets.push(if wall.is_some() { blown(f.id) } else { expired(f.id) });
            return Some(packets);
        }
        f.previous = now;
        ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "assassin_dash" => Self::dash_step(ar, id, data.as_u64().unwrap_or(0), now),
            "assassin_warn" => {
                let gen = data[0].as_u64().unwrap_or(0) as u32;
                let ver = data[1].as_i64().unwrap_or(0);
                if gen != ar.a(id).generation
                    || !ar.has_buff(id, 322201, now)
                    || ar.a(id).buff_versions.get(&322201).copied() != Some(ver)
                {
                    return vec![];
                }
                let mut packets = Vec::new();
                let my_camp = ar.a(id).camp;
                let my_pos = ar.a(id).position_at(now);
                for tid in ar.ids() {
                    if ar.has(tid)
                        && ar.a(tid).alive()
                        && ar.a(tid).camp != my_camp
                        && dist(my_pos, ar.a(tid).position_at(now)) <= 600.0
                    {
                        packets.extend(ar.b(id, 305221, now, Some(tid)));
                    }
                }
                ar.qc(id, now + 1000, kind, json!([gen, ver]));
                packets
            }
            "assassin_ready" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() || cast.generation != ar.a(id).generation {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let pos = ar.a(id).position_at(now);
                ar.shoot(
                    id,
                    322401,
                    pos,
                    cast.dest,
                    now,
                    cast.power * dl("1.25"),
                    Shot {
                        school: School::Physical,
                        power: Some(cast.power),
                        through_walls: true,
                        ..Default::default()
                    },
                )
            }
            "assassin_mark_end" => {
                let ident = data[0].as_u64().unwrap_or(0) as u32;
                let serial = data[1].as_u64().unwrap_or(0);
                if st(ar, id).marks.get(&ident).map(|m| m.serial) != Some(serial) {
                    return vec![];
                }
                let mark = stm(ar, id).marks.remove(&ident).unwrap();
                if !ar.has(ident)
                    || !ar.a(ident).alive()
                    || ar.a(ident).generation != mark.target_generation
                    || ar.a(ident).buff_versions.get(&322404).copied() != Some(mark.version)
                {
                    return vec![];
                }
                let missing = ar.a(ident).max_hp - ar.a(ident).hp;
                let mut packets = Self::deal(
                    ar,
                    id,
                    missing * dl(".2"),
                    ident,
                    now,
                    mark.source_generation,
                    false,
                    School::True,
                    Some(mark.multiplier),
                    false,
                );
                packets.extend(ar.b(id, 322412, now, Some(ident)));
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
        let recast = slot == 2 && ar.has_buff(id, 322302, now);
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || (!recast && ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now)
        {
            return vec![];
        }
        if slot == 1 {
            if ar.has_buff(id, 322201, now) {
                return vec![];
            }
            let cd = ar.skill_cooldown(id, 10000, Some(1));
            ar.am(id).cooldowns.insert(1, now + cd);
            let mut packets = Vec::new();
            for t in [322201, 322202, 322203, 322204] {
                packets.extend(ar.b(id, t, now, None));
            }
            let gen = ar.a(id).generation;
            let ver = ar.a(id).buff_versions.get(&322201).copied().unwrap_or(0);
            ar.qc(id, now + 1000, "assassin_warn", json!([gen, ver]));
            Self::visibility(ar, id, now);
            packets.push(self.cooldown(ar, id, 1, false));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 322201, start, start, id, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            return packets;
        }
        if recast {
            let Some(target) = Self::stab_target(ar, id, start, dest, now) else {
                return vec![];
            };
            let tpos = ar.a(target).position_at(now);
            let tgen = ar.a(target).generation;
            let mut packets = Self::reveal(ar, id, now);
            packets.extend(ar.remove_buff(id, 322302, now, false));
            packets.extend(ar.remove_buff(id, 322307, now, false));
            packets.extend(ar.b(id, 322312, now, None));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 322311, start, tpos, target, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            let power = ar.combat_stat(id, "iAttack", now);
            let critical = ar.has_buff(id, 322212, now);
            packets.extend(Self::start_dash(
                ar,
                id,
                start,
                tpos,
                now,
                DashKind::Track,
                target,
                tgen,
                tpos,
                power,
                critical,
            ));
            return packets;
        }
        if !ar.geometry.inside(dest) || start == dest {
            return vec![];
        }
        if slot == 2 && st(ar, id).space_count <= 0 {
            return vec![];
        }
        let mut packets = if matches!(slot, 0 | 10) {
            Self::reveal(ar, id, now)
        } else {
            vec![]
        };
        let power = ar.combat_stat(id, "iAttack", now);
        if slot == 0 {
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            let proc_ = ar.has_buff(id, 322212, now);
            packets.extend(ar.shoot(
                id,
                322100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Physical,
                    basic: true,
                    power: Some(power),
                    proc_,
                    ..Default::default()
                },
            ));
            return packets;
        }
        if slot == 10 {
            let cd = ar.skill_cooldown(id, 8000, Some(10));
            ar.am(id).cooldowns.insert(10, now + cd);
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                dest,
                power,
                generation: gen,
            });
            ar.qc(id, now + 100, "assassin_ready", json!(serial));
            let (origin, stopped) = prepare_displacement(ar, id, now, false, true);
            let pos = if !stopped.is_empty() { origin } else { start };
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
            }
            packets.push(self.cooldown(ar, id, 10, false));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 322401, start, dest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(stopped);
            return packets;
        }
        let add = ar.skill_cooldown(id, 6000, None);
        {
            let s = stm(ar, id);
            s.space_count -= 1;
            if s.space_next_charge == 0 {
                s.space_next_charge = now + add;
            }
        }
        let cd = ar.skill_cooldown(id, 1000, Some(2));
        ar.am(id).cooldowns.insert(2, now + cd);
        let rdest = ar.move_destination(id, start, point_at(start, dest, 240.0 / dist(start, dest)));
        for t in [322302, 322303, 322304, 322305, 322306, 322307, 322311] {
            let dur = if t == 322303 { Some(500) } else { None };
            packets.extend(ar.buff(id, t, now, None, dur, None, false));
        }
        Self::visibility(ar, id, now);
        packets.extend(Self::space_slot(ar, id));
        let ident = ar.new_id(2);
        let fire_rec = W::default()
            .u32(ident)
            .u32(id)
            .i16(pyround(start.0) as i16)
            .i16(pyround(start.1) as i16)
            .i16(pyround(rdest.0) as i16)
            .i16(pyround(rdest.1) as i16)
            .i16(720)
            .u32(322301)
            .done();
        packets.push(
            Scene {
                fires: vec![fire_rec],
                expired_bullets: vec![W::default().u32(ident).done()],
                ..Default::default()
            }
            .packet(),
        );
        packets.extend(Self::start_dash(
            ar,
            id,
            start,
            rdest,
            now,
            DashKind::Roll,
            0,
            0,
            rdest,
            Dec::ZERO,
            false,
        ));
        packets
    }
}
