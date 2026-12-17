//! Port of `server/ghost_actions.py`.
//! kit: 10000038 Ghost

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, P};
use super::super::melee::prepare_displacement;
use super::super::num::{ceil_i, d, dl, ds, Dec, School};
use super::super::protocol::{blown, expired, hp_packet, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 312100), (1, 312201), (2, 312301), (10, 312401)];
const FORM_BUFFS: [i64; 7] = [312111, 312114, 312115, 312116, 312117, 312118, 312121];
const EMBERS: [i64; 9] = [
    312151, 312152, 312153, 312154, 312155, 312156, 312157, 312158, 312159,
];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct SoulState {
    serial: u64,
    power: Dec,
}

struct ChannelState {
    serial: u64,
    target: u32,
    target_generation: u32,
    power: Dec,
    end: i64,
}

struct DeathFlame {
    id: u32,
    pos: P,
    power: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    serial: u64,
    soul: Option<SoulState>,
    channel: Option<ChannelState>,
    passive_ready_at: i64,
    death_flames: HashMap<u64, DeathFlame>,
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

pub struct Ghost;

impl Ghost {
    fn max_hp_packet(ar: &Arena, id: u32) -> Packet {
        let acct = ar.a(id).info.acct_id;
        let max_hp = ceil_i(ar.a(id).max_hp) as i32;
        Packet::new(1560, W::default().u32(acct).u8(3).i32(max_hp).done())
    }

    fn clear_form(ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).soul = None;
        let mut packets = Vec::new();
        for tpl in FORM_BUFFS.into_iter().chain(EMBERS) {
            if ar.has_buff(id, tpl, now) {
                packets.extend(ar.remove_buff(id, tpl, now, false));
            }
        }
        let base_hp = d(ar.a(id).stat_i("iHp"));
        ar.am(id).max_hp = base_hp;
        packets.push(Self::max_hp_packet(ar, id));
        packets
    }

    fn ember(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut stage = 0usize;
        for (i, &t) in EMBERS.iter().enumerate() {
            if ar.has_buff(id, t, now) {
                stage = i + 1;
            }
        }
        let mut packets = Vec::new();
        for tpl in EMBERS {
            if ar.has_buff(id, tpl, now) {
                packets.extend(ar.remove_buff(id, tpl, now, false));
            }
        }
        if stage < 9 {
            packets.extend(ar.buff(id, EMBERS[stage], now, None, Some(4000), None, false));
            return packets;
        }
        let hp = ar.a(id).hp + d(ar.a(id).stat_i("iHp")) * dl(".5");
        packets.extend(Self::clear_form(ar, id, now));
        let capped = hp.min(ar.a(id).max_hp);
        packets.extend(ar.commit_hp_base(id, capped, now, false));
        packets.extend(ar.b(id, 312161, now, None));
        packets
    }

    fn flame(&self, ar: &mut Arena, id: u32, pos: P, power: Dec, now: i64, death: bool) -> Packets {
        let camp = ar.a(id).camp;
        let mut packets = Vec::new();
        let mut lost_any = false;
        for tid in ar.ids() {
            if !ar.has(tid)
                || !ar.a(tid).alive()
                || ar.a(tid).camp == camp
                || dist(pos, ar.a(tid).position_at(now)) > 192.0
            {
                continue;
            }
            let missing = ar.a(tid).max_hp - ar.a(tid).hp;
            let factor = if death && ar.has_buff(tid, 312124, now) {
                let stacks = ar.a(tid).buff_stacks.get(&312124).copied().unwrap_or(0);
                Dec::ONE + dl(".1") * d(stacks)
            } else {
                Dec::ONE
            };
            let (first, lost) = ar.damage(
                id,
                power * dl("2.21") * factor,
                now,
                Dmg {
                    target: Some(tid),
                    school: School::Energy,
                    ..Default::default()
                },
            );
            packets.extend(first);
            let (second, lost2) = ar.damage(
                id,
                missing * dl(".15") * factor,
                now,
                Dmg {
                    target: Some(tid),
                    school: School::True,
                    ..Default::default()
                },
            );
            packets.extend(second);
            lost_any |= lost || lost2;
            packets.extend(ar.b(id, 312403, now, Some(tid)));
        }
        if lost_any && !death {
            let cur = ar.a(id).cooldowns.get(&10).copied().unwrap_or(0);
            ar.am(id).cooldowns.insert(10, now.max(cur - 2000));
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }
}

impl Kit for Ghost {
    fn name(&self) -> &'static str {
        "GhostActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_is_channel(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).channel.is_some()
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).channel.is_some()
    }

    fn bot_form_active(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).soul.is_some()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let mut body = props(slot_id(slot), slot, -1, end, 0);
        body.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, body)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.b(id, 312101, now, None)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        (action == "attack" && s.soul.is_some()) || s.channel.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).channel.is_some() {
            Some(0)
        } else {
            None
        }
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        let s = st(ar, id);
        s.channel.is_some() || s.soul.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let Some(cast) = stm(ar, id).channel.take() else {
            return vec![];
        };
        let mut packets = vec![Packet::new(1583, W::default().u32(id).u32(312301).done())];
        for (actor_id, templates) in [(id, [312331, 312341]), (cast.target, [312311, 312321])] {
            if !ar.has(actor_id) {
                continue;
            }
            for tpl in templates {
                if ar.a(actor_id).buff_sources.get(&tpl) == Some(&id) {
                    packets.extend(ar.remove_buff(actor_id, tpl, now, false));
                }
            }
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn commit_hp_override(
        &self,
        ar: &mut Arena,
        id: u32,
        hp: Dec,
        now: i64,
        critical: bool,
    ) -> Option<Packets> {
        if ar.a(id).hp > Dec::ZERO && hp == Dec::ZERO {
            if st(ar, id).soul.is_none() && now >= st(ar, id).passive_ready_at {
                let (_, stopped) = prepare_displacement(ar, id, now, false, false);
                let mut packets = self.interrupt(ar, id, now, false);
                let pos = ar.a(id).position_at(now);
                let power = ar.combat_stat(id, "iEgAtk", now);
                let new_max = d(ar.a(id).stat_i("iHp")) * dl("1.5");
                {
                    let a = ar.am(id);
                    a.position = pos;
                    a.motion = None;
                    a.forced_until = 0;
                    a.max_hp = new_max;
                    a.hp = new_max;
                }
                let serial = next_serial(ar, id);
                {
                    let s = stm(ar, id);
                    s.passive_ready_at = now + 10000;
                    s.soul = Some(SoulState { serial, power });
                }
                for (template, _) in ar.owner_buffs(id) {
                    if let Some(row) = buff(template) {
                        let eff = row.i("nEffectType");
                        let cc = [30, 35, 36, 66].contains(&eff)
                            || (eff == 201
                                && row.s("nTypeParam") == "11"
                                && ds(row.s("fEffectValA")) < Dec::ZERO);
                        if row.s("iAspect") == "-1" && cc {
                            packets.extend(ar.remove_buff(id, template, now, false));
                        }
                    }
                }
                packets.push(Self::max_hp_packet(ar, id));
                packets.push(hp_packet(id, ceil_i(new_max)));
                for tpl in FORM_BUFFS {
                    packets.extend(ar.b(id, tpl, now, None));
                }
                ar.qc(id, now + 300, "hellfire", json!({"soul": serial}));
                packets.extend(stopped);
                return Some(packets);
            }
            if st(ar, id).soul.is_some() {
                let pos = ar.a(id).position_at(now);
                let power = ar.combat_stat(id, "iEgAtk", now);
                let gen = ar.a(id).generation;
                let mut packets = Self::clear_form(ar, id, now);
                packets.extend(ar.commit_hp_base(id, Dec::ZERO, now, critical));
                let (ident, pkt) = ar.add_object(id, 312411, pos);
                let dserial = next_serial(ar, id);
                stm(ar, id).death_flames.insert(
                    dserial,
                    DeathFlame {
                        id: ident,
                        pos,
                        power,
                        generation: gen,
                    },
                );
                ar.qc(id, now + 410, "death_flame", json!({"cast": dserial}));
                packets.push(pkt);
                return Some(packets);
            }
        }
        None
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        if st(ar, id)
            .channel
            .as_ref()
            .map_or(false, |c| c.target == target)
        {
            return self.interrupt(ar, id, now, false);
        }
        vec![]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "hellfire" {
            let serial = data["soul"].as_u64().unwrap_or(0);
            let power = match st(ar, id).soul.as_ref() {
                Some(s) if s.serial == serial && ar.a(id).alive() => s.power,
                _ => return vec![],
            };
            let camp = ar.a(id).camp;
            let mut packets = Vec::new();
            for tid in ar.ids() {
                if !ar.has(tid)
                    || !ar.a(tid).alive()
                    || ar.a(tid).camp == camp
                    || dist(ar.a(id).position_at(now), ar.a(tid).position_at(now)) > 168.0
                {
                    continue;
                }
                let (hit, lost) = ar.damage(
                    id,
                    power * dl(".75"),
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        periodic: true,
                        ..Default::default()
                    },
                );
                packets.extend(hit);
                packets.extend(ar.b(id, 312122, now, Some(tid)));
                if lost {
                    packets.extend(ar.b(id, 312124, now, Some(tid)));
                    packets.extend(Self::ember(ar, id, now));
                    if st(ar, id).soul.as_ref().map_or(true, |s| s.serial != serial) {
                        break;
                    }
                }
            }
            if st(ar, id).soul.as_ref().map_or(false, |s| s.serial == serial) {
                ar.qc(id, now + 300, "hellfire", json!({"soul": serial}));
            }
            return packets;
        }
        if kind == "death_flame" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let Some(df) = stm(ar, id).death_flames.remove(&serial) else {
                return vec![];
            };
            let mut packets = ar.remove_object(df.id, true);
            if df.generation == ar.a(id).generation {
                packets.extend(self.flame(ar, id, df.pos, df.power, now, true));
            }
            return packets;
        }
        if kind == "judgment" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let (tid, tgen, power, end) = match st(ar, id).channel.as_ref() {
                Some(c) if c.serial == serial && ar.a(id).alive() => {
                    (c.target, c.target_generation, c.power, c.end)
                }
                _ => return vec![],
            };
            if !ar.has(tid)
                || !ar.a(tid).alive()
                || ar.a(tid).generation != tgen
                || dist(ar.a(id).position_at(now), ar.a(tid).position_at(now)) > 264.0
            {
                return self.interrupt(ar, id, now, false);
            }
            let mut packets = ar
                .damage(
                    id,
                    power * dl("1.5"),
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        periodic: true,
                        ..Default::default()
                    },
                )
                .0;
            if now >= end || !ar.a(tid).alive() {
                packets.extend(self.interrupt(ar, id, now, false));
                return packets;
            }
            ar.qc(id, now + 500, "judgment", json!({"cast": serial}));
            return packets;
        }
        vec![]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 312201 {
            return None;
        }
        let span = (f.finish - f.begin) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let camp = ar.a(id).camp;
        let mut best: Option<(f64, u32)> = None;
        for tid in ar.ids() {
            if ar.a(tid).alive() && ar.a(tid).camp != camp {
                if let Some(hit) = ar.actor_contact(start, end, tid, f.previous, now, 54.0) {
                    if best.map_or(true, |b| hit < b.0 || (hit == b.0 && tid < b.1)) {
                        best = Some((hit, tid));
                    }
                }
            }
        }
        if let Some((_, tid)) = best {
            if ar.projectile_blocked(id, tid, now) {
                return Some(vec![expired(f.id)]);
            }
            let mut packets = Vec::new();
            let center = ar.a(id).position_at(now);
            let origin = ar.a(tid).position_at(now);
            let distance = dist(center, origin);
            if ar.a(id).alive()
                && ar.a(id).generation == f.source_generation
                && distance > 72.0
                && !ar.cc_immune(tid, now, false)
            {
                let (body, stopped) = prepare_displacement(ar, tid, now, false, false);
                let body = if stopped.is_empty() { origin } else { body };
                let dest = ar.move_destination(tid, body, point_at(center, origin, 72.0 / distance));
                {
                    let a = ar.am(tid);
                    a.position = dest;
                    a.motion = None;
                }
                let tk = ar.a(tid).kit;
                packets.extend(tk.interrupt(ar, tid, now, false));
                packets.extend(stopped);
                packets.push(
                    Scene {
                        moves: vec![move_event(dest, 0, 5, tid)],
                        ..Default::default()
                    }
                    .packet(),
                );
            }
            packets.extend(
                ar.damage(
                    id,
                    f.raw,
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        ..Default::default()
                    },
                )
                .0,
            );
            packets.extend(ar.b(id, 312212, now, Some(tid)));
            packets.push(blown(f.id));
            return Some(packets);
        }
        if now >= f.finish {
            return Some(vec![expired(f.id)]);
        }
        f.previous = now;
        let next = (now + 20).min(f.finish);
        ar.q(id, next, Kind::Flight(Box::new(f)));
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
        let sid = slot_id(slot);
        if sid == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if (slot == 0 || slot == 1) && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        if slot == 2 {
            if !ar.has(target_id)
                || !ar.a(target_id).alive()
                || ar.a(target_id).camp == ar.a(id).camp
                || ar.is_untargetable(target_id)
                || dist(start, ar.a(target_id).position_at(now)) > 264.0
                || !team_visible(ar, id, target_id, now)
            {
                return vec![];
            }
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 25000,
            _ => 6000,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets = if slot == 0 || slot == 1 {
            ar.shoot(
                id,
                sid as i64,
                start,
                dest,
                now,
                if slot != 0 { power * dl("2.35") } else { power },
                Shot {
                    school: School::Energy,
                    basic: slot == 0,
                    ..Default::default()
                },
            )
        } else if slot == 10 {
            let mut pkts = vec![Scene {
                skills: vec![ar.skill_ev(id, 312401, start, start, id, 0)],
                ..Default::default()
            }
            .packet()];
            pkts.extend(self.flame(ar, id, start, power, now, false));
            pkts
        } else {
            let serial = next_serial(ar, id);
            let tgen = ar.a(target_id).generation;
            let tpos = ar.a(target_id).position_at(now);
            stm(ar, id).channel = Some(ChannelState {
                serial,
                target: target_id,
                target_generation: tgen,
                power,
                end: now + 2500,
            });
            {
                let a = ar.am(id);
                a.position = start;
                a.motion = None;
            }
            let mut pkts = vec![Scene {
                skills: vec![ar.skill_ev(id, 312301, start, tpos, target_id, 0)],
                moves: vec![move_event(start, 0, 5, id)],
                ..Default::default()
            }
            .packet()];
            for (actor_id, templates) in [(target_id, [312311, 312321]), (id, [312331, 312341])] {
                for tpl in templates {
                    pkts.extend(ar.buff(id, tpl, now, Some(actor_id), Some(2500), None, false));
                }
            }
            pkts.extend(ar.sync_speed(id, now));
            ar.qc(id, now + 500, "judgment", json!({"cast": serial}));
            pkts
        };
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
