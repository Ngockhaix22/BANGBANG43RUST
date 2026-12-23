//! Port of `server/pegasus_actions.py`.
//! kit: 10000035 Pegasus

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::Row;
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::prepare_displacement;
use super::super::num::{dl, Dec, School};
use super::super::protocol::{expired, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 309100), (1, 309201), (2, 309301), (10, 309401)];
const VANISH: [i64; 10] = [
    309201, 309202, 309203, 309204, 309205, 309206, 309207, 309208, 309209, 309210,
];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct VanishCast {
    serial: u64,
    begin: i64,
    power: Dec,
    generation: u32,
}

struct ReadyCast {
    serial: u64,
    dest: P,
    power: Dec,
    attack_id: u32,
}

struct CombatWindow {
    serial: u64,
    generation: u32,
}

struct AssistMark {
    end: i64,
    generation: u32,
}

struct ImpactCast {
    pos: P,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    serial: u64,
    vanish: Option<VanishCast>,
    ready: Option<ReadyCast>,
    combat: Option<CombatWindow>,
    ward_count: i32,
    shield_blocked: HashSet<(u32, u64)>,
    r_count: i8,
    r_next_charge: i64,
    assists: HashMap<(u32, u32), AssistMark>,
    rewarded: HashSet<(u32, u32)>,
    impacts: HashMap<u64, ImpactCast>,
    meteor_counts: HashMap<u64, HashMap<(u32, u32), u32>>,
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

pub struct Pegasus;

impl Pegasus {
    fn ward(ar: &mut Arena, id: u32, now: i64, skill: bool) -> Packets {
        stm(ar, id).ward_count = 3;
        let mut packets = ar.remove_buff(id, 309111, now, false);
        packets.extend(ar.remove_buff(id, 309131, now, false));
        packets.extend(ar.b(id, if skill { 309131 } else { 309111 }, now, None));
        packets
    }

    fn engage(ar: &mut Arena, id: u32, now: i64) {
        let serial = next_serial(ar, id);
        let gen = ar.a(id).generation;
        stm(ar, id).combat = Some(CombatWindow {
            serial,
            generation: gen,
        });
        ar.qc(id, now + 5000, "pegasus_idle", json!({"cast": serial}));
    }

    fn appear(&self, ar: &mut Arena, id: u32, now: i64, dead: bool) -> Packets {
        let Some(cast) = stm(ar, id).vanish.take() else {
            return vec![];
        };
        let cd = ar.skill_cooldown(id, 8000, Some(1));
        ar.am(id).cooldowns.insert(1, now + cd);
        let mut packets = Vec::new();
        for t in VANISH {
            packets.extend(ar.remove_buff(id, t, now, false));
        }
        if !dead {
            let pos = ar.a(id).position_at(now);
            let iserial = cast.serial;
            stm(ar, id).impacts.insert(
                iserial,
                ImpactCast {
                    pos,
                    power: cast.power,
                    generation: cast.generation,
                },
            );
            ar.qc(id, now + 200, "pegasus_impact", json!({"cast": iserial}));
            for t in [309211, 309214, 309215] {
                packets.extend(ar.b(id, t, now, None));
            }
            packets.extend(Self::ward(ar, id, now, true));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 309211, pos, pos, id, 0)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        packets.push(self.cooldown(ar, id, 1, true));
        packets.push(self.cooldown(ar, id, 1, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}

impl Kit for Pegasus {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn name(&self) -> &'static str {
        "PegasusActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State {
            r_count: 2,
            ..Default::default()
        })
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }

    fn bot_has_pending_action(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some() || st(ar, id).vanish.is_some()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let vanish_begin = s.vanish.as_ref().map(|v| v.begin);
        let skill = if slot == 1 && vanish_begin.is_some() {
            309211
        } else {
            slot_id(slot)
        };
        let count = if slot == 10 { s.r_count } else { -1 };
        let end = if slot == 1 && vanish_begin.is_some() {
            (vanish_begin.unwrap() + 1000).max(0) as u64
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64
        };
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

    fn after_remove_buff(
        &self,
        ar: &mut Arena,
        id: u32,
        template: i64,
        now: i64,
        expired: bool,
        _existed: bool,
    ) -> Packets {
        if template == 309131 && expired && ar.a(id).alive() && st(ar, id).combat.is_none() {
            return Self::ward(ar, id, now, false);
        }
        vec![]
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.assists.clear();
            s.rewarded.clear();
            s.shield_blocked.clear();
            s.combat = None;
        }
        let mut packets = Vec::new();
        for t in 309101..309106 {
            packets.extend(ar.b(id, t, now, None));
        }
        packets.extend(Self::ward(ar, id, now, false));
        packets.push(self.cooldown(ar, id, 1, true));
        packets
    }

    fn on_combat(&self, ar: &mut Arena, id: u32, now: i64) {
        if ar.a(id).alive() {
            Self::engage(ar, id, now);
        }
    }

    fn block_hit(
        &self,
        ar: &mut Arena,
        id: u32,
        key: (u32, u64),
        amount: Dec,
        now: i64,
        _basic: bool,
        _periodic: bool,
        _source: u32,
    ) -> (bool, Packets) {
        if amount <= Dec::ZERO {
            return (false, vec![]);
        }
        Self::engage(ar, id, now);
        if st(ar, id).shield_blocked.contains(&key) {
            return (true, vec![]);
        }
        if st(ar, id).ward_count > 0
            && (ar.has_buff(id, 309111, now) || ar.has_buff(id, 309131, now))
        {
            let zero = {
                let s = stm(ar, id);
                s.ward_count -= 1;
                s.shield_blocked.insert(key);
                s.ward_count == 0
            };
            let mut packets = Vec::new();
            if zero {
                packets.extend(ar.remove_buff(id, 309111, now, false));
                packets.extend(ar.remove_buff(id, 309131, now, false));
            }
            return (true, packets);
        }
        (false, vec![])
    }

    fn after_damage_dealt(
        &self,
        ar: &mut Arena,
        id: u32,
        _target: u32,
        _lost: bool,
        killed: bool,
        _basic: bool,
        now: i64,
    ) -> Packets {
        if killed && ar.a(id).alive() {
            return Self::ward(ar, id, now, false);
        }
        vec![]
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some() && ar.a(source).camp != ar.a(id).camp
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some()
    }

    fn untargetable(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).vanish.is_some()
    }

    fn damage_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).ready.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).ready.is_some() {
            stm(ar, id).ready = None;
            packets.push(Packet::new(1583, W::default().u32(id).u32(309301).done()));
        }
        if !ar.a(id).alive() {
            packets.extend(self.appear(ar, id, now, true));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = if st(ar, id).ready.is_some() && ar.skill_sealed(id, 2, now) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        };
        while st(ar, id).r_next_charge != 0 && st(ar, id).r_next_charge <= now {
            let cd = ar.skill_cooldown(id, 6000, None);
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
        let live = ar.live_flight_keys();
        stm(ar, id).shield_blocked.retain(|k| live.contains(k));
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let key = (target, ar.a(target).generation);
        let mark = stm(ar, id).assists.remove(&key);
        let Some(mark) = mark else {
            return vec![];
        };
        if !ar.a(id).alive()
            || mark.generation != ar.a(id).generation
            || mark.end < now
            || st(ar, id).rewarded.contains(&key)
        {
            return vec![];
        }
        stm(ar, id).rewarded.insert(key);
        ar.am(id).cooldowns.insert(1, now);
        vec![self.cooldown(ar, id, 1, false)]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        let serial = data["cast"].as_u64().unwrap_or(0);
        if kind == "pegasus_idle" {
            let matches = st(ar, id).combat.as_ref().map_or(false, |c| {
                c.serial == serial && ar.a(id).alive() && c.generation == ar.a(id).generation
            });
            if matches {
                stm(ar, id).combat = None;
                return Self::ward(ar, id, now, false);
            }
            return vec![];
        }
        if kind == "pegasus_appear" {
            let matches = st(ar, id)
                .vanish
                .as_ref()
                .map_or(false, |v| v.serial == serial && ar.a(id).alive());
            return if matches {
                self.appear(ar, id, now, false)
            } else {
                vec![]
            };
        }
        if kind == "pegasus_impact" {
            let Some(cast) = stm(ar, id).impacts.remove(&serial) else {
                return vec![];
            };
            if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                return vec![];
            }
            let camp = ar.a(id).camp;
            let mut packets = Vec::new();
            for tid in ar.ids() {
                if ar.has(tid)
                    && ar.a(tid).alive()
                    && ar.a(tid).camp != camp
                    && dist(cast.pos, ar.a(tid).position_at(now)) <= 144.0
                {
                    packets.extend(
                        ar.damage(
                            id,
                            cast.power * dl("2.17"),
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Energy,
                                ..Default::default()
                            },
                        )
                        .0,
                    );
                    packets.extend(ar.b(id, 309222, now, Some(tid)));
                }
            }
            return packets;
        }
        if kind == "pegasus_meteors" {
            let is_cur = st(ar, id).ready.as_ref().map_or(false, |r| r.serial == serial);
            if !is_cur {
                return vec![];
            }
            if !ar.a(id).alive() || ar.skill_sealed(id, 2, now) {
                return self.interrupt(ar, id, now, false);
            }
            let cast = stm(ar, id).ready.take().unwrap();
            let start = ar.a(id).position_at(now);
            let theta = (cast.dest.1 - start.1).atan2(cast.dest.0 - start.0);
            let mut packets = vec![Scene {
                skills: vec![ar.skill_ev(id, 309301, start, cast.dest, 0, 0)],
                ..Default::default()
            }
            .packet()];
            stm(ar, id).meteor_counts.insert(cast.serial, HashMap::new());
            let gen = ar.a(id).generation;
            for index in 0_u32..12 {
                let angle = theta + (index as f64 * 30.0).to_radians();
                let dest = (
                    start.0 + pyround(480.0 * angle.cos()) as f64,
                    start.1 + pyround(480.0 * angle.sin()) as f64,
                );
                packets.extend(ar.shoot(
                    id,
                    309301,
                    start,
                    dest,
                    now,
                    cast.power * dl("2.1"),
                    Shot {
                        school: School::Energy,
                        through_walls: true,
                        context: json!({"cast": cast.serial}),
                        attack_key: Some((id, gen, 309301, (cast.attack_id << 4) | index)),
                        ..Default::default()
                    },
                ));
            }
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 309100 {
            return None;
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let camp = ar.a(id).camp;
        let radius = if f.template == 309401 { 84.0 } else { 36.0 };
        let mut packets = Vec::new();
        for tid in ar.ids() {
            if !ar.has(tid) {
                continue;
            }
            let key = (tid, ar.a(tid).generation);
            if !ar.a(tid).alive()
                || ar.a(tid).camp == camp
                || f.hits.contains(&key)
                || ar.is_untargetable(tid)
            {
                continue;
            }
            if ar
                .actor_contact(start, end, tid, f.previous, now, radius)
                .is_none()
            {
                continue;
            }
            if ar.projectile_blocked(id, tid, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            f.hits.insert(key);
            let mut raw = f.raw;
            if f.template == 309301 {
                let cserial = f.context["cast"].as_u64().unwrap_or(0);
                let count = {
                    let counts = stm(ar, id).meteor_counts.entry(cserial).or_default();
                    let cur = *counts.get(&key).unwrap_or(&0);
                    counts.insert(key, cur + 1);
                    cur
                };
                for _ in 0..count {
                    raw *= dl(".95");
                }
                if f.source_generation == ar.a(id).generation && ar.a(id).alive() {
                    let gen = ar.a(id).generation;
                    stm(ar, id).assists.insert(
                        key,
                        AssistMark {
                            end: now + 5000,
                            generation: gen,
                        },
                    );
                }
            }
            packets.extend(
                ar.damage(
                    id,
                    raw,
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        ..Default::default()
                    },
                )
                .0,
            );
            if f.template == 309401 {
                packets.extend(ar.b(id, 309402, now, Some(tid)));
            }
        }
        if now >= f.finish {
            packets.push(expired(f.id));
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
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) {
            return vec![];
        }
        if slot == 1 {
            if let Some(v) = st(ar, id).vanish.as_ref() {
                return if now >= v.begin + 1000 {
                    self.appear(ar, id, now, false)
                } else {
                    vec![]
                };
            }
        }
        if st(ar, id).vanish.is_some()
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
            || (slot == 10 && st(ar, id).r_count <= 0)
        {
            return vec![];
        }
        if (slot == 0 || slot == 2 || slot == 10) && (start == dest || !ar.geometry.inside(dest)) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 0,
            2 => 20000,
            _ => 3000,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut pkts = ar.shoot(
                id,
                309100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Energy,
                    basic: true,
                    ..Default::default()
                },
            );
            pkts.push(self.cooldown(ar, id, 0, false));
            return pkts;
        }
        let mut packets = Self::ward(ar, id, now, true);
        let mut stopped = Vec::new();
        if slot == 1 {
            let serial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).vanish = Some(VanishCast {
                serial,
                begin: now,
                power,
                generation: gen,
            });
            ar.qc(id, now + 3000, "pegasus_appear", json!({"cast": serial}));
            for t in VANISH {
                packets.extend(ar.b(id, t, now, None));
            }
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 309201, start, start, id, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.push(self.cooldown(ar, id, 1, true));
        } else if slot == 10 {
            let need = st(ar, id).r_next_charge == 0;
            let ccd = if need {
                ar.skill_cooldown(id, 6000, None)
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
            packets.extend(ar.shoot(
                id,
                309401,
                start,
                dest,
                now,
                power * dl("2.26"),
                Shot {
                    school: School::Energy,
                    through_walls: true,
                    ..Default::default()
                },
            ));
        } else {
            let (_, stop_pkts) = prepare_displacement(ar, id, now, false, false);
            stopped = stop_pkts;
            let attack_id = ar.new_id(2);
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                dest,
                power,
                attack_id,
            });
            ar.qc(id, now + 150, "pegasus_meteors", json!({"cast": serial}));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 309301, start, dest, 0, 1)],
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
