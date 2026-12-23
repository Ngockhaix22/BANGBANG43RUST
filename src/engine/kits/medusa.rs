//! Port of `server/medusa_actions.py`.
//! kit: 10000058 Medusa

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::{buff, Row, RowExt};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{expired, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 333100), (1, 333201), (2, 333301), (10, 333401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    dest: P,
    power: Dec,
}

#[derive(Clone)]
struct ChannelCast {
    serial: u64,
    dest: P,
}

#[derive(Clone)]
struct BounceCast {
    hits: HashSet<(u32, u32)>,
    power: Dec,
}

struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    channel: Option<ChannelCast>,
    e_count: i64,
    e_next_charge: i64,
    bounces: HashMap<u64, BounceCast>,
    volleys: HashMap<u64, HashMap<(u32, u32), i64>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            serial: 0,
            ready: None,
            channel: None,
            e_count: 2,
            e_next_charge: 0,
            bounces: HashMap::new(),
            volleys: HashMap::new(),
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

pub struct Medusa;

impl Medusa {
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

    fn drain_mp(ar: &mut Arena, target: u32, amount: i64, now: i64) -> Packets {
        let tk = ar.a(target).kit;
        tk.resource(ar, target, -amount, now).unwrap_or_default()
    }

    fn silence_row(template: i64) -> bool {
        let Some(row) = buff(template) else {
            return false;
        };
        let eff = row.i("nEffectType");
        let val_b = row.i("fEffectValB");
        (eff == 35 || eff == 66) && (val_b == 0 || (val_b & 4) != 0)
    }

    fn end_channel(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if stm(ar, id).channel.take().is_none() {
            return vec![];
        }
        let cd = ar.skill_cooldown(id, 15000, Some(2));
        ar.am(id).cooldowns.insert(2, now + cd);
        let mut packets = Vec::new();
        for template in 333302..333306 {
            packets.extend(ar.remove_buff(id, template, now, false));
        }
        if ar.has_buff(id, 333301, now) {
            let rem = ar
                .active_buffs
                .get(&(id, 333301))
                .map_or(0, |&(_, end)| (end - now).min(500));
            packets.extend(ar.buff(id, 333301, now, None, Some(rem), None, false));
        }
        packets.push(Medusa.cooldown(ar, id, 2, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn curse(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let fake: Row = std::sync::Arc::new(HashMap::from([("nEffectType".into(), "49".into())]));
        if ar.a(target).kit.reject_buff(ar, target, &fake, id, now) {
            return vec![];
        }
        let mut count = 0i64;
        for t in 333121..333125 {
            if ar.has_buff(target, t, now) && ar.a(target).buff_sources.get(&t).copied() == Some(id)
            {
                count = count.max(t - 333120);
            }
        }
        let penalty = if ar.has_buff(target, 333112, now)
            && ar.a(target).buff_sources.get(&333112).copied() == Some(id)
        {
            ar.a(target).buff_stacks.get(&333112).copied().unwrap_or(0)
        } else {
            0
        };
        let mut packets = Vec::new();
        for t in 333121..333125 {
            if ar.a(target).buff_sources.get(&t).copied() == Some(id) {
                packets.extend(ar.remove_buff(target, t, now, false));
            }
        }
        count += 1;
        packets.extend(ar.buff(
            id,
            333112,
            now,
            Some(target),
            Some(2000),
            Some((penalty + 1).min(5)),
            false,
        ));
        if count >= 5 {
            packets.extend(ar.b(id, 333125, now, Some(target)));
        } else {
            packets.extend(ar.buff(
                id,
                333120 + count,
                now,
                Some(target),
                Some(2000),
                None,
                false,
            ));
        }
        packets.extend(Self::drain_mp(ar, target, 5, now));
        packets.extend(Self::resource_impl(ar, id, 5));
        packets
    }
}

impl Kit for Medusa {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn name(&self) -> &'static str {
        "MedusaActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn charged_slot(&self, slot: Option<u8>) -> bool {
        slot == Some(1)
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_impl(ar, id, delta))
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let s = st(ar, id);
        let body = props(
            slot_id(slot),
            slot,
            if slot == 1 { s.e_count as i8 } else { -1 },
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64,
            if slot == 1 { s.e_next_charge.max(0) as u64 } else { 0 },
        );
        Packet::new(1572, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let max_mp = ar.a(id).stat_i("iMp");
        ar.am(id).mp = max_mp;
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "medusa_regen", json!(gen));
        let mut packets = ar.b(id, 333101, now, None);
        packets.extend(ar.b(id, 333102, now, None));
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
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Self::end_channel(ar, id, now);
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(333401).done()));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id).ready.is_some() && ar.skill_sealed(id, 10, now) {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        if st(ar, id).channel.is_some() {
            let started: Vec<i64> = ar.a(id).buff_started.keys().copied().collect();
            let sealed = started
                .into_iter()
                .any(|t| t != 333304 && ar.has_buff(id, t, now) && Self::silence_row(t));
            if sealed {
                packets.extend(Self::end_channel(ar, id, now));
            }
        }
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let add = ar.skill_cooldown(id, 8000, None);
            let s = stm(ar, id);
            s.e_count = (s.e_count + 1).min(2);
            s.e_next_charge = if s.e_count < 2 {
                s.e_next_charge + add
            } else {
                0
            };
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let current = ar.a(id).alive() && f.source_generation == ar.a(id).generation;
        if current {
            packets.extend(Self::curse(ar, id, target, now));
        }
        if f.template != 333201 && f.template != 333211 {
            return packets;
        }
        packets.extend(Self::drain_mp(ar, target, 10, now));
        if current && st(ar, id).e_next_charge != 0 {
            let s = stm(ar, id);
            s.e_next_charge = now.max(s.e_next_charge - 800);
            packets.push(self.cooldown(ar, id, 1, false));
        }
        let bounce_id = f.context.get("bounce").and_then(|v| v.as_u64()).unwrap_or(0);
        let tkey = (target, ar.a(target).generation);
        let (hits_len, power, hits_snapshot) = {
            let Some(bc) = stm(ar, id).bounces.get_mut(&bounce_id) else {
                return packets;
            };
            bc.hits.insert(tkey);
            (bc.hits.len(), bc.power, bc.hits.clone())
        };
        if hits_len >= 5 {
            return packets;
        }
        let pos = ar.a(target).position_at(now);
        let my_camp = ar.a(id).camp;
        let mut choices: Vec<u32> = ar
            .ids()
            .into_iter()
            .filter(|&aid| {
                let a = ar.a(aid);
                a.alive()
                    && a.camp != my_camp
                    && !ar.is_untargetable(aid)
                    && !hits_snapshot.contains(&(aid, a.generation))
                    && dist(pos, a.position_at(now)) <= 336.0
                    && team_visible(ar, id, aid, now)
            })
            .collect();
        if !choices.is_empty() {
            choices.sort_by(|&a, &b| {
                dist(pos, ar.a(a).position_at(now))
                    .total_cmp(&dist(pos, ar.a(b).position_at(now)))
                    .then_with(|| a.cmp(&b))
            });
            let next_target = choices[0];
            let ntpos = ar.a(next_target).position_at(now);
            let raw = power * dl("1.51") * (Dec::ONE + dl(".1") * d(hits_len as i64));
            packets.extend(ar.shoot(
                id,
                333211,
                pos,
                ntpos,
                now,
                raw,
                Shot {
                    school: School::Energy,
                    target: Some(next_target),
                    through_walls: true,
                    context: f.context.clone(),
                    attack_key: Some(f.attack_key),
                    ..Default::default()
                },
            ));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 333311 {
            if let Some(gen) = f.context.get("generation").and_then(|v| v.as_u64()) {
                f.source_generation = gen as u32;
            }
            return Some(ar.base_flight(id, f, now));
        }
        let dur = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / dur);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / dur).min(1.0));
        let my_camp = ar.a(id).camp;
        let mut contacts: Vec<(f64, u32, (u32, u32))> = Vec::new();
        for tid in ar.ids() {
            let t = ar.a(tid);
            let key = (tid, t.generation);
            if !t.alive() || t.camp == my_camp || f.hits.contains(&key) || ar.is_untargetable(tid)
            {
                continue;
            }
            if let Some(hit) = ar.actor_contact(start, end, tid, f.previous, now, 36.0) {
                contacts.push((hit, tid, key));
            }
        }
        contacts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let volley_id = f.context.get("volley").and_then(|v| v.as_u64()).unwrap_or(0);
        let mut packets = Vec::new();
        for (_, tid, key) in contacts {
            if ar.projectile_blocked(id, tid, now) {
                packets.push(expired(f.id));
                return Some(packets);
            }
            f.hits.insert(key);
            let prev_count = {
                let counts = stm(ar, id).volleys.entry(volley_id).or_default();
                let c = counts.get(&key).copied().unwrap_or(0);
                counts.insert(key, c + 1);
                c
            };
            let mut mult = Dec::ONE;
            for _ in 0..prev_count {
                mult *= dl(".75");
            }
            let raw = f.raw * mult;
            let (dp, _) = ar.damage(
                id,
                raw,
                now,
                Dmg {
                    target: Some(tid),
                    school: School::Energy,
                    ..Default::default()
                },
            );
            packets.extend(dp);
            if ar.a(id).alive() && f.source_generation == ar.a(id).generation {
                packets.extend(Self::curse(ar, id, tid, now));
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

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "medusa_regen" => {
                let gen = data.as_u64().unwrap_or(0) as u32;
                if !ar.a(id).alive() || ar.a(id).generation != gen {
                    return vec![];
                }
                ar.qc(id, now + 3000, "medusa_regen", json!(gen));
                Self::resource_impl(ar, id, 10)
            }
            "medusa_channel" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).channel.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                if ar.a(id).mp < 25 {
                    return Self::end_channel(ar, id, now);
                }
                let mut packets = Self::resource_impl(ar, id, -25);
                packets.extend(ar.buff(id, 333301, now, None, Some(500), None, false));
                let start = ar.a(id).position_at(now);
                let dest = cast.dest;
                let theta = (dest.1 - start.1).atan2(dest.0 - start.0);
                let volley_id = next_serial(ar, id);
                stm(ar, id).volleys.insert(volley_id, HashMap::new());
                let gen = ar.a(id).generation;
                let power = ar.combat_stat(id, "iEgAtk", now);
                for angle in [-15.0_f64, 0.0, 15.0] {
                    let rad = theta + angle.to_radians();
                    let end = (
                        start.0 + pyround(600.0 * rad.cos()) as f64,
                        start.1 + pyround(600.0 * rad.sin()) as f64,
                    );
                    packets.extend(ar.shoot(
                        id,
                        333311,
                        start,
                        end,
                        now,
                        power,
                        Shot {
                            school: School::Energy,
                            through_walls: true,
                            context: json!({ "volley": volley_id, "generation": gen }),
                            ..Default::default()
                        },
                    ));
                }
                ar.qc(id, now + 500, "medusa_channel", json!(serial));
                packets
            }
            "medusa_gaze" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial || !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let start = ar.a(id).position_at(now);
                let theta = (cast.dest.1 - start.1).atan2(cast.dest.0 - start.0);
                let mut packets = vec![Scene {
                    skills: vec![ar.skill_ev(id, 333401, start, cast.dest, 0, 0)],
                    ..Default::default()
                }
                .packet()];
                let my_camp = ar.a(id).camp;
                for tid in ar.ids() {
                    if !ar.a(tid).alive()
                        || ar.a(tid).camp == my_camp
                        || dist(start, ar.a(tid).position_at(now)) > 480.0
                    {
                        continue;
                    }
                    let pos = ar.a(tid).position_at(now);
                    let angle = (pos.1 - start.1).atan2(pos.0 - start.0) - theta;
                    if angle.sin().atan2(angle.cos()).abs() > 30.0_f64.to_radians() {
                        continue;
                    }
                    let (dp, _) = ar.damage(
                        id,
                        cast.power * dl("1.87"),
                        now,
                        Dmg {
                            target: Some(tid),
                            school: School::Energy,
                            ..Default::default()
                        },
                    );
                    packets.extend(dp);
                    packets.extend(ar.b(id, 333402, now, Some(tid)));
                    packets.extend(Self::curse(ar, id, tid, now));
                }
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            _ => vec![],
        }
    }

    fn handle(
        &self,
        ar: &mut Arena,
        id: u32,
        message: u16,
        payload: &[u8],
        now: i64,
    ) -> Option<Packets> {
        if message != 514 {
            return None;
        }
        if payload.len() == 8 && st(ar, id).channel.is_some() {
            let sid = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
            let x = i16::from_le_bytes([payload[4], payload[5]]) as f64;
            let y = i16::from_le_bytes([payload[6], payload[7]]) as f64;
            if sid == ar.scene_id && (x, y) != ar.a(id).position_at(now) {
                if let Some(c) = stm(ar, id).channel.as_mut() {
                    c.dest = (x, y);
                }
            }
        }
        Some(vec![])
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
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if (slot == 0 || slot == 10) && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        let my_camp = ar.a(id).camp;
        if slot == 1 {
            if st(ar, id).e_count <= 0 || !ar.actors.contains_key(&target_id) {
                return vec![];
            }
            let t = ar.a(target_id);
            if !t.alive()
                || t.camp == my_camp
                || ar.is_untargetable(target_id)
                || dist(start, t.position_at(now)) > 600.0
                || !team_visible(ar, id, target_id, now)
            {
                return vec![];
            }
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 3000,
            2 => 0,
            10 => 10000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut packets = ar.shoot(
                id,
                333100,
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
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 1 {
            let charge_cd = ar.skill_cooldown(id, 8000, None);
            let gen = ar.a(id).generation;
            let bounce_id = next_serial(ar, id);
            {
                let s = stm(ar, id);
                s.e_count -= 1;
                if s.e_next_charge == 0 {
                    s.e_next_charge = now + charge_cd;
                }
                s.bounces.insert(
                    bounce_id,
                    BounceCast {
                        hits: HashSet::new(),
                        power,
                    },
                );
            }
            let tpos = ar.a(target_id).position_at(now);
            let mut packets = ar.shoot(
                id,
                333201,
                start,
                tpos,
                now,
                power * dl("1.51"),
                Shot {
                    school: School::Energy,
                    target: Some(target_id),
                    through_walls: true,
                    context: json!({ "bounce": bounce_id, "generation": gen }),
                    ..Default::default()
                },
            );
            packets.push(self.cooldown(ar, id, 1, false));
            return packets;
        }
        if slot == 2 {
            let serial = next_serial(ar, id);
            let cdest = if dest != start {
                dest
            } else {
                (start.0 + 600.0, start.1)
            };
            stm(ar, id).channel = Some(ChannelCast {
                serial,
                dest: cdest,
            });
            ar.qc(id, now + 500, "medusa_channel", json!(serial));
            let mut packets = vec![Scene {
                skills: vec![ar.skill_ev(id, 333301, start, start, id, 0)],
                ..Default::default()
            }
            .packet()];
            for t in 333301..333306 {
                packets.extend(ar.b(id, t, now, None));
            }
            packets.push(self.cooldown(ar, id, 2, false));
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        let (origin, stopped) = prepare_displacement(ar, id, now, false, false);
        let pos = if !stopped.is_empty() { origin } else { start };
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
        }
        let serial = next_serial(ar, id);
        stm(ar, id).ready = Some(ReadyCast {
            serial,
            dest,
            power,
        });
        ar.qc(id, now + 500, "medusa_gaze", json!(serial));
        let mut packets = vec![
            self.cooldown(ar, id, 10, false),
            Scene {
                skills: vec![ar.skill_ev(id, 333401, start, dest, 0, 1)],
                ..Default::default()
            }
            .packet(),
        ];
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}
