//! Port of `server/sontinh_actions.py`.
//! kit: 10000051 SonTinh

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec, School};
use super::super::protocol::{blown, expired, move_event, props, stop_move, Packet, Packets, Scene, W};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 326100), (1, 326201), (2, 326301), (10, 326401)];
const RAGE: [i64; 5] = [326201, 326202, 326203, 326204, 326205];
const FORM: [i64; 11] = [
    326301, 326304, 326305, 326306, 326307, 326308, 326309, 326310, 326316, 326321, 326322,
];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FormPhase {
    Gathering,
    Active,
}

struct FormState {
    serial: u64,
    phase: FormPhase,
    saved_hp: Dec,
}

struct ReadyCast {
    serial: u64,
    slot: u8,
    dest: P,
    power: Dec,
    generation: u32,
}

struct LandCast {
    form_serial: u64,
    id: u32,
    pos: P,
    power: Dec,
}

struct CurseArea {
    id: u32,
    pos: P,
    power: Dec,
}

#[derive(Clone)]
struct CurseObj {
    serial: u64,
    target: u32,
    target_generation: u32,
    power: Dec,
    version: i64,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    form: Option<FormState>,
    untargetable: bool,
    rage_until: i64,
    curses: IndexMap<u32, CurseObj>,
    lands: HashMap<u64, LandCast>,
    curse_areas: HashMap<u64, CurseArea>,
    shared_hits: HashMap<u64, HashSet<(u32, u32)>>,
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

pub struct SonTinh;

impl SonTinh {
    fn slots_pkts(&self, ar: &Arena, id: u32) -> Packets {
        vec![
            self.cooldown(ar, id, 0, true),
            self.cooldown(ar, id, 0, false),
            self.cooldown(ar, id, 2, true),
            self.cooldown(ar, id, 2, false),
        ]
    }

    fn end_form(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(form) = stm(ar, id).form.take() else {
            return vec![];
        };
        let (position, _) = prepare_displacement(ar, id, now, false, false);
        stm(ar, id).untargetable = false;
        let cd = ar.skill_cooldown(id, 30000, Some(2));
        {
            let a = ar.am(id);
            a.info.extra.remove("death_floor");
            a.position = position;
            a.motion = None;
            a.forced_until = now;
            a.cooldowns.insert(2, now + cd);
        }
        let mut packets = vec![stop_move(ar.scene_id, id, position)];
        for tpl in FORM {
            packets.extend(ar.remove_buff(id, tpl, now, false));
        }
        packets.extend(ar.commit_hp_base(id, form.saved_hp, now, false));
        packets.extend(self.slots_pkts(ar, id));
        for tpl in [326341, 326343, 326344] {
            packets.extend(ar.b(id, tpl, now, None));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn end_rage(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        if st(ar, id).rage_until == 0 {
            return vec![];
        }
        stm(ar, id).rage_until = 0;
        let cd = ar.skill_cooldown(id, 8000, Some(1));
        ar.am(id).cooldowns.insert(1, now + cd);
        let mut packets = Vec::new();
        for tpl in RAGE {
            packets.extend(ar.remove_buff(id, tpl, now, false));
        }
        packets.extend(ar.b(id, 326211, now, None));
        packets.push(self.cooldown(ar, id, 1, false));
        packets
    }

    fn fire(ar: &mut Arena, id: u32, start: P, dest: P, now: i64, power: Dec) -> Packets {
        let stone = st(ar, id)
            .form
            .as_ref()
            .map_or(false, |f| f.phase == FormPhase::Active);
        let template = if stone { 326331 } else { 326100 };
        let rage = st(ar, id).rage_until > now;
        let shared_serial = if rage {
            let s = next_serial(ar, id);
            stm(ar, id).shared_hits.insert(s, HashSet::new());
            Some(s)
        } else {
            None
        };
        let angle = (dest.1 - start.1).atan2(dest.0 - start.0);
        let offsets: &[f64] = if rage { &[0.0, -15.0, 15.0] } else { &[0.0] };
        let mut packets = Vec::new();
        for &offset in offsets {
            let direction = angle + offset.to_radians();
            let aim = (
                pyround(start.0 + 600.0 * direction.cos()) as f64,
                pyround(start.1 + 600.0 * direction.sin()) as f64,
            );
            let ctx = shared_serial.map_or(Value::Null, |s| json!({"shared": s}));
            packets.extend(ar.shoot(
                id,
                template,
                start,
                aim,
                now,
                if stone { power } else { power * dl("1.5") },
                Shot {
                    school: School::Physical,
                    basic: true,
                    power: Some(power),
                    speed_multiplier: 1.5,
                    lifesteal: if rage { dl(".5") } else { dl(".25") },
                    context: ctx,
                    ..Default::default()
                },
            ));
        }
        packets
    }

    fn hit(ar: &mut Arena, id: u32, f: &mut Flight, tid: u32, now: i64) -> Packets {
        let key = (tid, ar.a(tid).generation);
        let shared = f.context["shared"].as_u64();
        let already = if let Some(s) = shared {
            st(ar, id)
                .shared_hits
                .get(&s)
                .map_or(false, |h| h.contains(&key))
        } else {
            f.hits.contains(&key)
        };
        if already || !ar.a(tid).alive() {
            return vec![];
        }
        if let Some(s) = shared {
            stm(ar, id).shared_hits.entry(s).or_default().insert(key);
        } else {
            f.hits.insert(key);
        }
        let steal = if f.source_generation == ar.a(id).generation {
            f.lifesteal
        } else {
            Dec::ZERO
        };
        let (mut packets, _) = ar.damage(
            id,
            f.raw,
            now,
            Dmg {
                target: Some(tid),
                basic: true,
                ignore_armor: f.template == 326331,
                lifesteal: steal,
                ..Default::default()
            },
        );
        if ar.has(tid) && ar.a(tid).alive() {
            let bonus = (ar.a(tid).max_hp - ar.a(tid).hp) * dl(".03");
            packets.extend(
                ar.damage(
                    id,
                    bonus,
                    now,
                    Dmg {
                        target: Some(tid),
                        basic: true,
                        ignore_armor: true,
                        lifesteal: steal,
                        ..Default::default()
                    },
                )
                .0,
            );
            packets.extend(ar.b(id, 326112, now, Some(tid)));
            if f.template == 326331 {
                packets.extend(ar.b(id, 326332, now, Some(tid)));
            }
        }
        packets
    }
}

impl Kit for SonTinh {
    fn name(&self) -> &'static str {
        "SonTinhActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn untargetable(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).untargetable
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }

    fn bot_form_active(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).form.is_some()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let active = s
            .form
            .as_ref()
            .map_or(false, |f| f.phase == FormPhase::Active);
        let skill = if slot == 0 && active {
            326331
        } else if slot == 2 && s.form.is_some() {
            326371
        } else {
            slot_id(slot)
        };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let mut body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            body.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, body)
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.b(id, 326101, now, None)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some()
            || s.form
                .as_ref()
                .map_or(false, |f| f.phase == FormPhase::Gathering)
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some()
            || s.form
                .as_ref()
                .map_or(false, |f| f.phase == FormPhase::Gathering)
        {
            Some(0)
        } else {
            None
        }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = if !ar.a(id).alive() {
            self.end_rage(ar, id, now)
        } else {
            vec![]
        };
        let Some(ready) = stm(ar, id).ready.take() else {
            return packets;
        };
        if ready.slot == 2 {
            let cd = ar.skill_cooldown(id, 30000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
        }
        let skill = if ready.slot == 2 { 326301 } else { 326331 };
        packets.push(Packet::new(1583, W::default().u32(id).u32(skill).done()));
        packets.push(self.cooldown(ar, id, ready.slot, false));
        packets
    }

    fn commit_hp_override(
        &self,
        ar: &mut Arena,
        id: u32,
        hp: Dec,
        now: i64,
        _critical: bool,
    ) -> Option<Packets> {
        if st(ar, id)
            .form
            .as_ref()
            .map_or(false, |f| f.phase == FormPhase::Active)
            && hp <= Dec::ZERO
        {
            return Some(self.end_form(ar, id, now));
        }
        None
    }

    fn on_death(&self, ar: &mut Arena, id: u32) {
        stm(ar, id).ready = None;
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, _now: i64) -> Packets {
        stm(ar, id).curses.retain(|_, c| c.target != target);
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 326100 && f.template != 326331 {
            return None;
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let camp = ar.a(id).camp;
        let mut best: Option<(f64, u32)> = None;
        for tid in ar.ids() {
            if ar.a(tid).alive() && ar.a(tid).camp != camp {
                if let Some(hit) =
                    ar.actor_contact(start, end, tid, f.previous, now, TANK_CONTACT_RADIUS)
                {
                    if best.map_or(true, |b| hit < b.0 || (hit == b.0 && tid < b.1)) {
                        best = Some((hit, tid));
                    }
                }
            }
        }
        let wall = ar.geometry.wall_contact(start, end, 0.0, &[], false);
        if let Some((bhit, tid)) = best {
            if wall.map_or(true, |w| bhit < w) {
                if ar.projectile_blocked(id, tid, now) {
                    return Some(vec![expired(f.id)]);
                }
                let targets: Vec<u32> = if f.template == 326331 {
                    let tpos = ar.a(tid).position_at(now);
                    ar.ids()
                        .into_iter()
                        .filter(|&a| {
                            ar.a(a).alive()
                                && ar.a(a).camp != camp
                                && dist(ar.a(a).position_at(now), tpos) <= 120.0
                        })
                        .collect()
                } else {
                    vec![tid]
                };
                let mut packets = Vec::new();
                for victim in targets {
                    packets.extend(Self::hit(ar, id, &mut f, victim, now));
                }
                packets.push(blown(f.id));
                return Some(packets);
            }
        }
        if wall.is_some() || now >= f.finish {
            return Some(vec![if wall.is_some() {
                blown(f.id)
            } else {
                expired(f.id)
            }]);
        }
        f.previous = now;
        let next = (now + 20).min(f.finish);
        ar.q(id, next, Kind::Flight(Box::new(f)));
        Some(vec![])
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "son_rage_end" {
            let gen = data["gen"].as_u64().unwrap_or(0) as u32;
            return if gen == ar.a(id).generation && st(ar, id).rage_until == now {
                self.end_rage(ar, id, now)
            } else {
                vec![]
            };
        }
        if kind == "son_ready" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let ok = st(ar, id).ready.as_ref().map_or(false, |r| {
                r.serial == serial && ar.a(id).alive() && ar.a(id).generation == r.generation
            });
            if !ok {
                return vec![];
            }
            let cast = stm(ar, id).ready.take().unwrap();
            if cast.slot == 0 {
                let pos = ar.a(id).position_at(now);
                return Self::fire(ar, id, pos, cast.dest, now, cast.power);
            }
            let saved_hp = ar.a(id).hp;
            let fserial = next_serial(ar, id);
            stm(ar, id).form = Some(FormState {
                serial: fserial,
                phase: FormPhase::Gathering,
                saved_hp,
            });
            let max_hp = ar.a(id).max_hp;
            let mut packets = ar.commit_hp_base(id, max_hp, now, false);
            stm(ar, id).untargetable = true;
            let cur = ar.a(id).position_at(now);
            let dest = ar.blink_destination(id, cur, cast.dest);
            {
                let a = ar.am(id);
                a.info.extra.insert("death_floor".into(), json!(1));
                a.position = dest;
                a.motion = None;
            }
            packets.push(
                Scene {
                    moves: vec![move_event(dest, 0, 5, id)],
                    ..Default::default()
                }
                .packet(),
            );
            for tpl in [326301, 326304, 326305, 326306, 326307, 326308, 326316] {
                packets.extend(ar.b(id, tpl, now, None));
            }
            let (ident, pkt) = ar.add_object(id, 326309, dest);
            let lserial = next_serial(ar, id);
            stm(ar, id).lands.insert(
                lserial,
                LandCast {
                    form_serial: fserial,
                    id: ident,
                    pos: dest,
                    power: cast.power,
                },
            );
            ar.qc(id, now + 1000, "son_land", json!({"cast": lserial}));
            packets.push(pkt);
            packets.extend(self.slots_pkts(ar, id));
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        if kind == "son_land" {
            let lserial = data["cast"].as_u64().unwrap_or(0);
            let Some(cast) = stm(ar, id).lands.remove(&lserial) else {
                return vec![];
            };
            let mut packets = ar.remove_object(cast.id, false);
            if st(ar, id)
                .form
                .as_ref()
                .map_or(true, |f| f.serial != cast.form_serial)
            {
                return packets;
            }
            let camp = ar.a(id).camp;
            for tid in ar.ids() {
                if ar.has(tid)
                    && ar.a(tid).alive()
                    && ar.a(tid).camp != camp
                    && dist(cast.pos, ar.a(tid).position_at(now)) <= 168.0
                {
                    packets.extend(ar.damage(id, cast.power * dl("3.51"), now, Dmg::to(tid)).0);
                    packets.extend(ar.b(id, 326312, now, Some(tid)));
                }
            }
            let (ident, pkt) = ar.add_object(id, 326313, cast.pos);
            ar.qc(
                id,
                now + 1600,
                "son_form",
                json!({"form": cast.form_serial, "id": ident}),
            );
            packets.push(pkt);
            return packets;
        }
        if kind == "son_form" {
            let fserial = data["form"].as_u64().unwrap_or(0);
            let ident = data["id"].as_u64().unwrap_or(0) as u32;
            let mut packets = ar.remove_object(ident, false);
            if st(ar, id)
                .form
                .as_ref()
                .map_or(true, |f| f.serial != fserial)
            {
                return packets;
            }
            {
                let s = stm(ar, id);
                if let Some(f) = s.form.as_mut() {
                    f.phase = FormPhase::Active;
                }
                s.untargetable = false;
            }
            ar.am(id).info.extra.remove("death_floor");
            for tpl in [326304, 326305] {
                packets.extend(ar.remove_buff(id, tpl, now, false));
            }
            for tpl in [326309, 326310, 326316, 326321, 326322] {
                packets.extend(ar.buff(id, tpl, now, None, Some(12000), None, false));
            }
            ar.qc(id, now + 12000, "son_form_end", json!({"form": fserial}));
            packets.extend(self.slots_pkts(ar, id));
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        if kind == "son_form_end" {
            let fserial = data["form"].as_u64().unwrap_or(0);
            return if st(ar, id)
                .form
                .as_ref()
                .map_or(false, |f| f.serial == fserial)
            {
                self.end_form(ar, id, now)
            } else {
                vec![]
            };
        }
        if kind == "son_curse_area" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let Some(cast) = stm(ar, id).curse_areas.remove(&serial) else {
                return vec![];
            };
            let mut packets = ar.remove_object(cast.id, true);
            let camp = ar.a(id).camp;
            for tid in ar.ids() {
                if !ar.has(tid)
                    || !ar.a(tid).alive()
                    || ar.a(tid).camp == camp
                    || dist(cast.pos, ar.a(tid).position_at(now)) > 168.0
                {
                    continue;
                }
                for tpl in [326402, 326403, 326404] {
                    packets.extend(ar.b(id, tpl, now, Some(tid)));
                }
                if !ar.has_buff(tid, 326403, now) {
                    continue;
                }
                let Some(&(token, _)) = ar.active_buffs.get(&(tid, 326403)) else {
                    continue;
                };
                let cserial = next_serial(ar, id);
                let ver = ar.a(tid).buff_versions.get(&326403).copied().unwrap_or(0);
                let tgen = ar.a(tid).generation;
                stm(ar, id).curses.insert(
                    token,
                    CurseObj {
                        serial: cserial,
                        target: tid,
                        target_generation: tgen,
                        power: cast.power,
                        version: ver,
                    },
                );
                ar.qc(
                    id,
                    now + 2500,
                    "son_petrify",
                    json!({"token": token, "serial": cserial}),
                );
                ar.qc(
                    id,
                    now + 3000,
                    "son_curse_end",
                    json!({"token": token, "serial": cserial}),
                );
            }
            return packets;
        }
        if kind == "son_petrify" || kind == "son_curse_end" {
            let token = data["token"].as_u64().unwrap_or(0) as u32;
            let cserial = data["serial"].as_u64().unwrap_or(0);
            let Some(curse) = st(ar, id)
                .curses
                .get(&token)
                .filter(|c| c.serial == cserial)
                .cloned()
            else {
                return vec![];
            };
            let tid = curse.target;
            if !ar.has(tid)
                || !ar.a(tid).alive()
                || ar.a(tid).generation != curse.target_generation
                || ar.a(tid).buff_versions.get(&326403).copied() != Some(curse.version)
            {
                stm(ar, id).curses.shift_remove(&token);
                return vec![];
            }
            if kind == "son_petrify" {
                return ar.b(id, 326411, now, Some(tid));
            }
            stm(ar, id).curses.shift_remove(&token);
            let mut packets = ar.damage(id, curse.power * dl("2.23"), now, Dmg::to(tid)).0;
            packets.extend(ar.b(id, 326422, now, Some(tid)));
            return packets;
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
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if slot == 1 {
            if st(ar, id).rage_until != 0 {
                return vec![];
            }
            let until = now + 4000;
            stm(ar, id).rage_until = until;
            let gen = ar.a(id).generation;
            ar.qc(id, until, "son_rage_end", json!({"gen": gen}));
            let mut packets = Vec::new();
            for tpl in RAGE {
                packets.extend(ar.b(id, tpl, now, None));
            }
            return packets;
        }
        if !ar.geometry.inside(dest) || start == dest {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        if slot == 0 {
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            if st(ar, id).form.is_none() {
                return Self::fire(ar, id, start, dest, now, power);
            }
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                slot: 0,
                dest,
                power,
                generation: gen,
            });
            ar.qc(id, now + 100, "son_ready", json!({"cast": serial}));
            let (ident, pkt) = ar.add_object(id, 326351, dest);
            ar.q(id, now + 500, Kind::ObjectExpire(ident));
            let mut packets = vec![
                pkt,
                Scene {
                    skills: vec![ar.skill_ev(id, 326331, start, dest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
            ];
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        if slot == 2 && st(ar, id).form.is_some() {
            return vec![];
        }
        let distance = dist(start, dest);
        let p = point_at(start, dest, (480.0 / distance).min(1.0));
        let dest = (pyround(p.0) as f64, pyround(p.1) as f64);
        if slot == 2 {
            let bdest = ar.blink_destination(id, start, dest);
            let (body, stopped) = prepare_displacement(ar, id, now, false, false);
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                slot: 2,
                dest: bdest,
                power,
                generation: gen,
            });
            {
                let a = ar.am(id);
                a.position = if !stopped.is_empty() { body } else { start };
                a.motion = None;
            }
            ar.qc(id, now + 100, "son_ready", json!({"cast": serial}));
            let mut packets = vec![Scene {
                skills: vec![ar.skill_ev(id, 326301, start, bdest, 0, 1)],
                ..Default::default()
            }
            .packet()];
            packets.extend(ar.sync_speed(id, now));
            packets.extend(stopped);
            return packets;
        }
        let cd = ar.skill_cooldown(id, 10000, Some(10));
        ar.am(id).cooldowns.insert(10, now + cd);
        let (ident, pkt) = ar.add_object(id, 326401, dest);
        let serial = next_serial(ar, id);
        stm(ar, id).curse_areas.insert(
            serial,
            CurseArea {
                id: ident,
                pos: dest,
                power,
            },
        );
        ar.qc(id, now + 1000, "son_curse_area", json!({"cast": serial}));
        vec![pkt, self.cooldown(ar, id, 10, false)]
    }
}
