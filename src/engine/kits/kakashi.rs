//! Port of `server/kakashi_actions.py` + `kakashi_borrowing.py` + `borrowed_e.py` + `KakashiWood`.
//! kit: 10000055 Kakashi

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::team_visible;
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, pyround, P, TANK_CONTACT_RADIUS};
use super::super::melee::{aimed, prepare_displacement};
use super::super::num::{ceil_i, d, dl, Dec, HitResult, School};
use super::super::protocol::{hp_packet, move_event, props, removed, stop_move, Packet, Packets, Scene, W};
use super::hulu::{spawn_summon, summon_info, summon_snapshot, summon_stats, turret};
use super::{is_ported, kit_for, Kit};
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 330100), (1, 330201), (2, 330301), (10, 330401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct ReadyCast {
    serial: u64,
    skill: u32,
    dest: P,
    power: Dec,
    generation: u32,
    pen: Dec,
}

struct VanishCast {
    serial: u64,
    pos: P,
    power: Dec,
    generation: u32,
}

struct KamuiCast {
    serial: u64,
    pos: P,
    power: Dec,
    generation: u32,
    pen: Dec,
    begin: i64,
    end: i64,
    objects: Vec<u32>,
}

struct DashCast {
    serial: u64,
    start: P,
    previous: i64,
    power: Dec,
    pen: Dec,
}

struct BorrowSession {
    kit: &'static dyn Kit,
    state: Option<Box<dyn Any + Send>>,
    cooldowns: IndexMap<u8, i64>,
    generation: u32,
    used: bool,
    base_skill: u32,
    pen: Dec,
    multiplier: Dec,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    dash: Option<DashCast>,
    vanish: Option<VanishCast>,
    kamui: Option<KamuiCast>,
    open_casts: HashMap<u64, KamuiCast>,
    passive_ready_at: i64,
    borrowed: Option<u64>,
    borrow_serial: u64,
    borrow_sessions: IndexMap<u64, BorrowSession>,
    borrow_buff_owners: HashMap<i64, u64>,
    cast_pen: Dec,
    damage_pen: Option<Dec>,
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

fn unpack_slot_packet(p: &Packet) -> Option<(u32, u8, i8, u64, u64)> {
    if (p.mid != 1572 && p.mid != 1579) || p.body.len() < 22 {
        return None;
    }
    let skill = u32::from_le_bytes(p.body[0..4].try_into().ok()?);
    let slot = p.body[4];
    let count = p.body[5] as i8;
    let end = u64::from_le_bytes(p.body[6..14].try_into().ok()?);
    let next = u64::from_le_bytes(p.body[14..22].try_into().ok()?);
    Some((skill, slot, count, end, next))
}

pub struct Kakashi;

impl Kakashi {
    fn resource_impl(ar: &mut Arena, id: u32, amount: i64) -> Packets {
        if !ar.a(id).alive() || ar.in_stasis(id) {
            return vec![];
        }
        let next_mp = (ar.a(id).mp + amount).clamp(0, 150);
        ar.am(id).mp = next_mp;
        vec![Scene {
            mp: vec![W::default().u32(id).i32(next_mp as i32).done()],
            ..Default::default()
        }
        .packet()]
    }

    fn empower(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = ar.b(id, 330111, now, None);
        packets.push(self.cooldown(ar, id, 0, true));
        packets
    }

    fn break_stealth(ar: &mut Arena, id: u32, now: i64) -> Packets {
        if ar.has_buff(id, 330131, now) {
            ar.remove_buff(id, 330131, now, false)
        } else {
            vec![]
        }
    }

    fn stealth_versions(ar: &Arena, id: u32, now: i64) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        for t in [330131, 322201, 305202, 390201] {
            if ar.has_buff(id, t, now) {
                let v = ar.a(id).buff_versions.get(&t).copied().unwrap_or(0);
                out.push((t, v));
            }
        }
        out
    }

    fn break_borrowed_stealth(ar: &mut Arena, id: u32, now: i64, existing: &[(i64, i64)]) -> Packets {
        let mut packets = Vec::new();
        for &(tpl, ver) in existing {
            if ar.has_buff(id, tpl, now) && ar.a(id).buff_versions.get(&tpl).copied() == Some(ver) {
                packets.extend(ar.remove_buff(id, tpl, now, false));
            }
        }
        packets
    }

    fn stop_packets(ar: &Arena, id: u32, packets: Packets, pos: P, movement: Packets) -> Packets {
        let stop = stop_move(ar.scene_id, id, pos);
        let mut attrs = Vec::new();
        let mut main = Vec::new();
        for p in packets {
            if p.mid == 1560 {
                attrs.push(p);
            } else if p != stop && !movement.contains(&p) {
                main.push(p);
            }
        }
        main.push(stop);
        main.extend(movement);
        main.extend(attrs);
        main
    }

    fn substitute(ar: &mut Arena, id: u32, now: i64, lethal: bool) -> Packets {
        if lethal {
            stm(ar, id).passive_ready_at = now + 30000;
            ar.am(id).hp = Dec::ONE;
        }
        let mut packets = if lethal { ar.cleanse(id, now) } else { vec![] };
        let cur_hp = ar.a(id).hp;
        packets.push(hp_packet(id, ceil_i(cur_hp)));
        let pos = ar.a(id).position_at(now);
        packets.push(
            Scene {
                skills: vec![ar.skill_ev(id, 330101, pos, pos, 0, 0)],
                ..Default::default()
            }
            .packet(),
        );
        for tpl in [330131, 330132, 330133, 330135] {
            packets.extend(ar.b(id, tpl, now, None));
        }
        let max_hp = ar.a(id).max_hp;
        let stats = summon_stats(ar, id, now, &[("iHp", max_hp.to_string())]);
        let name = ar.a(id).info.name.clone();
        let gen = ar.a(id).generation;
        let info = summon_info(
            ar,
            id,
            20003,
            ar.a(id).info.tank_id,
            &name,
            &[
                ("source_generation", json!(gen)),
                ("summon_hp", json!(max_hp.to_string())),
            ],
        );
        let camp = ar.a(id).camp;
        let wid = ar.new_id(5);
        spawn_summon(ar, wid, info, camp, pos, &KAKASHI_WOOD, stats, false);
        ar.qc(wid, now + 2500, "kakashi_wood_end", Value::Null);
        packets.push(summon_snapshot(ar, wid, 20003, 0, now));
        packets
    }

    fn end_kamui(&self, ar: &mut Arena, id: u32, now: i64, explode: bool) -> Packets {
        let Some(cast) = stm(ar, id).kamui.take() else {
            return vec![];
        };
        let mut packets = Vec::new();
        let blast = explode && ar.a(id).alive() && ar.a(id).generation == cast.generation;
        for (index, &ident) in cast.objects.iter().enumerate() {
            packets.extend(ar.remove_object(ident, blast && index == 0));
        }
        for tid in ar.ids() {
            if !ar.has(tid) {
                continue;
            }
            for tpl in [330304, 330305] {
                if ar.a(tid).buff_sources.get(&tpl) == Some(&id) {
                    packets.extend(ar.remove_buff(tid, tpl, now, false));
                }
            }
        }
        for tpl in [330307, 330308, 330310] {
            packets.extend(ar.remove_buff(id, tpl, now, false));
        }
        packets.push(self.cooldown(ar, id, 2, true));
        if blast {
            for tid in ar.enemies(id, true) {
                if ar.has(tid) && dist(cast.pos, ar.a(tid).position_at(now)) <= 192.0 {
                    let prev_pen = st(ar, id).damage_pen;
                    stm(ar, id).damage_pen = Some(cast.pen);
                    packets.extend(
                        ar.damage(
                            id,
                            cast.power * dl("3.39"),
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Energy,
                                ..Default::default()
                            },
                        )
                        .0,
                    );
                    stm(ar, id).damage_pen = prev_pen;
                }
            }
        }
        packets
    }

    fn borrow_damage_cb(
        ar: &mut Arena,
        id: u32,
        tid: u32,
        lost: bool,
        basic: bool,
        reflected: bool,
        src_gen: u32,
        now: i64,
    ) -> Packets {
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return vec![];
        }
        let key = (tid, ar.a(tid).generation);
        let already = ar.borrow_hits.contains(&key);
        if !already
            && lost
            && !basic
            && !reflected
            && ar.has(tid)
            && !ar.a(tid).info.npc()
            && ar.a(tid).camp != ar.a(id).camp
            && ar.a(id).alive()
            && ar.a(id).generation == src_gen
        {
            ar.borrow_hits.insert(key);
            let mut pkts = Self::resource_impl(ar, id, 10);
            pkts.extend(ar.b(id, 330122, now, None));
            return pkts;
        }
        vec![]
    }

    fn native_slot_for(ar: &mut Arena, id: u32, serial: u64, slot: u8) -> Option<(u32, u8, i8, u64, u64)> {
        let (donor_kit, mut donor_state, mut donor_cds) = {
            let sess = stm(ar, id).borrow_sessions.get_mut(&serial)?;
            (
                sess.kit,
                sess.state.take()?,
                std::mem::take(&mut sess.cooldowns),
            )
        };
        let host_kit = ar.a(id).kit;
        let host_state = std::mem::replace(&mut ar.am(id).state, donor_state);
        let host_cds = std::mem::replace(&mut ar.am(id).cooldowns, donor_cds);
        ar.am(id).kit = donor_kit;
        let pkt = donor_kit.cooldown(ar, id, slot, false);
        let res = unpack_slot_packet(&pkt);
        ar.am(id).kit = host_kit;
        donor_state = std::mem::replace(&mut ar.am(id).state, host_state);
        donor_cds = std::mem::replace(&mut ar.am(id).cooldowns, host_cds);
        if let Some(sess) = stm(ar, id).borrow_sessions.get_mut(&serial) {
            sess.state = Some(donor_state);
            sess.cooldowns = donor_cds;
        }
        res
    }

    fn borrowed_slot_props(ar: &Arena, id: u32, slot: u8) -> Option<Vec<u8>> {
        if slot != 1 {
            return None;
        }
        let serial = st(ar, id).borrowed?;
        let sess = st(ar, id).borrow_sessions.get(&serial)?;
        let skill = sess.base_skill;
        let end = if !sess.used {
            0
        } else {
            sess.cooldowns.get(&1).copied().unwrap_or(0).max(0) as u64
        };
        Some(props(skill, slot, -1, end, 0))
    }

    fn run_borrowed<F>(&self, ar: &mut Arena, id: u32, serial: u64, is_cast: bool, slot_arg: u8, now: i64, f: F) -> Packets
    where
        F: FnOnce(&mut Arena, &'static dyn Kit) -> Packets,
    {
        let (donor_kit, mut donor_state, mut donor_cds, used, pen, mult, sess_gen) = {
            let Some(sess) = stm(ar, id).borrow_sessions.get_mut(&serial) else {
                return vec![];
            };
            let Some(s) = sess.state.take() else {
                return vec![];
            };
            (
                sess.kit,
                s,
                std::mem::take(&mut sess.cooldowns),
                sess.used,
                sess.pen,
                sess.multiplier,
                sess.generation,
            )
        };
        let first = is_cast && slot_arg == 1 && !used;
        let before = ar.a(id).cooldowns.clone();
        let gate = donor_cds.get(&1).copied().unwrap_or(0);
        for s in [0_u8, 2, 10] {
            if let Some(&v) = before.get(&s) {
                donor_cds.insert(s, v);
            }
        }
        if first {
            donor_cds.insert(1, 0);
        }
        let host_mult = self.damage_bonus(ar, id, 0, now);
        let run_pen = if is_cast {
            if ar.has_buff(id, 305201, now) {
                dl(".25")
            } else {
                Dec::ZERO
            }
        } else {
            pen
        };
        let run_mult = if is_cast || ar.a(id).generation == sess_gen {
            host_mult
        } else {
            mult
        };
        let host_speed_cap = self.speed_override(ar, id, now);
        let host_kit = ar.a(id).kit;
        let host_state = std::mem::replace(&mut ar.am(id).state, donor_state);
        let host_cds = std::mem::replace(&mut ar.am(id).cooldowns, donor_cds);
        ar.am(id).kit = donor_kit;

        let prev_cap = ar.borrow_capture.replace((id, serial));
        let prev_hkit = ar.borrow_host_kit.replace(host_kit);
        let prev_hspd = ar.borrow_host_speed;
        ar.borrow_host_speed = host_speed_cap;
        let prev_pen = ar.borrow_pen.replace(run_pen);
        let prev_mult = ar.borrow_mult.replace(run_mult);
        let prev_cb = ar.borrow_host_damage.replace(Self::borrow_damage_cb);
        let prev_hits = std::mem::take(&mut ar.borrow_hits);
        let prev_buffs = std::mem::take(&mut ar.borrow_buffs);

        let raw_packets = f(ar, donor_kit);
        let donor_pending = donor_kit.bot_has_pending_action(ar, id);
        let donor_slot1_skill = unpack_slot_packet(&donor_kit.cooldown(ar, id, 1, false))
            .map(|t| t.0)
            .unwrap_or(0);

        let captured_buffs = std::mem::replace(&mut ar.borrow_buffs, prev_buffs);
        ar.borrow_hits = prev_hits;
        ar.borrow_host_damage = prev_cb;
        ar.borrow_mult = prev_mult;
        ar.borrow_pen = prev_pen;
        ar.borrow_host_speed = prev_hspd;
        ar.borrow_host_kit = prev_hkit;
        ar.borrow_capture = prev_cap;

        ar.am(id).kit = host_kit;
        donor_state = std::mem::replace(&mut ar.am(id).state, host_state);
        donor_cds = std::mem::replace(&mut ar.am(id).cooldowns, host_cds);

        let mut base_skill = 0;
        let mut is_used = used;
        if let Some(sess) = stm(ar, id).borrow_sessions.get_mut(&serial) {
            if is_cast && !raw_packets.is_empty() && slot_arg == 1 {
                sess.used = true;
                is_used = true;
            }
            if is_cast {
                sess.pen = run_pen;
                sess.multiplier = run_mult;
            }
            if !first && !is_cast {
                donor_cds.insert(1, gate);
            }
            base_skill = sess.base_skill;
            sess.state = Some(donor_state);
            sess.cooldowns = donor_cds;
        }
        for tpl in captured_buffs {
            stm(ar, id).borrow_buff_owners.insert(tpl, serial);
        }
        let mut finished_slot = false;
        if st(ar, id).borrowed == Some(serial)
            && is_used
            && donor_slot1_skill == base_skill
            && !donor_pending
        {
            stm(ar, id).borrowed = None;
            finished_slot = true;
        }
        let mut out = Vec::new();
        for p in raw_packets {
            if let Some((_, sl, _, _, _)) = unpack_slot_packet(&p) {
                let changed = p.mid == 1579;
                out.push(self.cooldown(ar, id, sl, changed));
            } else {
                out.push(p);
            }
        }
        if finished_slot {
            out.push(self.cooldown(ar, id, 1, true));
        }
        out
    }
}

impl Kit for Kakashi {
    fn name(&self) -> &'static str {
        "KakashiActions"
    }

    fn notified_of_silence(&self) -> bool {
        true
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }

    fn bot_is_dashing(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).dash.is_some()
    }

    fn bot_has_active_field(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).kamui.is_some()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        if let Some(mut borrowed) = Self::borrowed_slot_props(ar, id, slot) {
            return if changed && id == 1 {
                Packet::new(1579, borrowed)
            } else {
                borrowed.extend_from_slice(&id.to_le_bytes());
                Packet::new(1572, borrowed)
            };
        }
        let mut skill = if slot == 0 && ar.has_buff(id, 330111, ar.clock()) {
            330141
        } else {
            slot_id(slot)
        };
        let mut end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        if slot == 2 {
            if let Some(k) = st(ar, id).kamui.as_ref() {
                skill = 330311;
                end = (k.begin + 1000).max(0) as u64;
            }
        }
        let mut body = props(skill, slot, -1, end, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            body.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, body)
        }
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Self::resource_impl(ar, id, delta))
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.am(id).mp = 150;
        {
            let s = stm(ar, id);
            s.ready = None;
            s.dash = None;
            s.vanish = None;
            s.kamui = None;
            s.passive_ready_at = 0;
            s.borrowed = None;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 1000, "kakashi_regen", json!({"gen": gen}));
        let mut packets = Self::resource_impl(ar, id, 0);
        for tpl in [330101, 330102, 330103] {
            packets.extend(ar.b(id, tpl, now, None));
        }
        for (slot, _) in SLOTS {
            packets.push(self.cooldown(ar, id, slot, true));
        }
        packets
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        if attrs.contains(&34) {
            if let Some(p) = st(ar, id).damage_pen {
                return p;
            }
            if ar.has_buff(id, 305201, now) {
                return dl(".25");
            }
        }
        Dec::ZERO
    }

    fn damage_bonus(&self, ar: &Arena, id: u32, _target: u32, now: i64) -> Dec {
        if ar.has_buff(id, 330122, now) {
            let stacks = ar.a(id).buff_stacks.get(&330122).copied().unwrap_or(0);
            Dec::ONE + dl(".1") * d(stacks)
        } else {
            Dec::ONE
        }
    }

    fn after_damage_dealt(
        &self,
        ar: &mut Arena,
        id: u32,
        target: u32,
        lost: bool,
        _killed: bool,
        basic: bool,
        now: i64,
    ) -> Packets {
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return vec![];
        }
        if lost
            && !basic
            && ar.has(target)
            && !ar.a(target).info.npc()
            && ar.a(target).camp != ar.a(id).camp
            && ar.a(id).alive()
        {
            let mut pkts = Self::resource_impl(ar, id, 10);
            pkts.extend(ar.b(id, 330122, now, None));
            return pkts;
        }
        vec![]
    }

    fn untargetable(&self, ar: &Arena, id: u32) -> bool {
        let now = ar.now();
        st(ar, id).vanish.is_some()
            || (ar.has_buff(id, 330131, now) && !ar.buff_types(id, now).contains(&32))
    }

    fn area_targetable(&self, ar: &Arena, id: u32) -> Option<bool> {
        Some(st(ar, id).vanish.is_none() && !ar.in_stasis(id))
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some()
    }

    fn damage_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some()
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.dash.is_some() || s.vanish.is_some()
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        let s = st(ar, id);
        if s.ready.is_some() || s.dash.is_some() || s.vanish.is_some() {
            Some(0)
        } else {
            None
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
        if template == 330111 {
            return vec![self.cooldown(ar, id, 0, true)];
        }
        vec![]
    }

    fn prevent_lethal_hit(
        &self,
        ar: &mut Arena,
        id: u32,
        hit: &HitResult,
        now: i64,
    ) -> Option<Packets> {
        if ar.a(id).alive() && hit.hp_after == Dec::ZERO && now >= st(ar, id).passive_ready_at {
            ar.am(id).shields = hit.shields.clone();
            let mut packets = Self::substitute(ar, id, now, true);
            packets.push(ar.shield_packet(id, now));
            return Some(packets);
        }
        None
    }

    fn commit_hp_override(
        &self,
        ar: &mut Arena,
        id: u32,
        hp: Dec,
        now: i64,
        _critical: bool,
    ) -> Option<Packets> {
        if ar.a(id).alive() && hp == Dec::ZERO && now >= st(ar, id).passive_ready_at {
            return Some(Self::substitute(ar, id, now, true));
        }
        None
    }

    fn on_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        hit: &HitResult,
        now: i64,
        _school: School,
        _reflected: bool,
        _attacker_ap: Dec,
    ) -> Packets {
        if ar.a(id).alive() && hit.hp_loss > Dec::ZERO {
            return Self::break_stealth(ar, id, now);
        }
        vec![]
    }

    fn on_skill_damage(
        &self,
        ar: &mut Arena,
        id: u32,
        _source: u32,
        hit: &HitResult,
        now: i64,
    ) -> Packets {
        if ar.a(id).alive() && hit.hp_loss > Dec::ZERO && ar.has_buff(id, 330403, now) {
            let mut packets = ar.remove_buff(id, 330403, now, false);
            packets.extend(Self::substitute(ar, id, now, false));
            return packets;
        }
        vec![]
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let eff = buff(template).map(|r| r.i("nEffectType")).unwrap_or(0);
        if (eff == 30 || eff == 35 || eff == 66) && template != 330304 {
            return self.interrupt(ar, id, now, false);
        }
        vec![]
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(ready) = stm(ar, id).ready.take() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(ready.skill).done()));
        }
        if let Some(dash) = stm(ar, id).dash.take() {
            let origin = ar.a(id).motion.map(|m| m.0).unwrap_or(dash.start);
            let cur = ar.a(id).position_at(now);
            let pos = ar.move_destination(id, origin, cur);
            {
                let a = ar.am(id);
                a.position = pos;
                a.motion = None;
            }
            packets.push(stop_move(ar.scene_id, id, pos));
            packets.extend(ar.remove_buff(id, 330402, now, false));
            packets.extend(ar.remove_buff(id, 50353, now, false));
        }
        if !ar.a(id).alive() {
            stm(ar, id).vanish = None;
            if st(ar, id).kamui.is_some() {
                packets.extend(self.end_kamui(ar, id, now, false));
            }
        }
        let gen = ar.a(id).generation;
        let used_serials: Vec<u64> = st(ar, id)
            .borrow_sessions
            .iter()
            .filter(|(_, s)| s.used && s.generation == gen)
            .map(|(&k, _)| k)
            .collect();
        for ser in used_serials {
            packets.extend(self.run_borrowed(ar, id, ser, false, 1, now, |ar, dk| {
                dk.interrupt(ar, id, now, false)
            }));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_death(&self, ar: &mut Arena, id: u32) {
        let s = stm(ar, id);
        s.borrowed = None;
        s.borrow_buff_owners.clear();
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        let serial = f.borrow_serial?;
        let f_backup = f.clone();
        Some(self.run_borrowed(ar, id, serial, false, 1, now, move |ar, dk| {
            dk.flight(ar, id, f, now)
                .unwrap_or_else(|| ar.base_flight(id, f_backup, now))
        }))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "__borrow_ev" {
            let ser = data["s"].as_u64().unwrap_or(0);
            let k = data["k"].as_str().unwrap_or("").to_string();
            let d = data["d"].clone();
            return self.run_borrowed(ar, id, ser, false, 1, now, move |ar, dk| {
                dk.event(ar, id, now, &k, &d)
            });
        }
        if kind == "kakashi_regen" {
            let gen = data["gen"].as_u64().unwrap_or(0) as u32;
            if !ar.a(id).alive() || ar.a(id).generation != gen {
                return vec![];
            }
            ar.qc(id, now + 1000, "kakashi_regen", json!({"gen": gen}));
            return Self::resource_impl(ar, id, 5);
        }
        if kind == "kakashi_ready" {
            let serial = data["cast"].as_u64().unwrap_or(0);
            let ok = st(ar, id).ready.as_ref().map_or(false, |r| {
                r.serial == serial && ar.a(id).alive() && ar.a(id).generation == r.generation
            });
            if !ok {
                return vec![];
            }
            let cast = stm(ar, id).ready.take().unwrap();
            let start = ar.a(id).position_at(now);
            let mut packets = vec![Scene {
                skills: vec![ar.skill_ev(id, cast.skill, start, cast.dest, 0, 0)],
                ..Default::default()
            }
            .packet()];
            if cast.skill == 330141 {
                let dest = ar.blink_destination(id, start, aimed(start, cast.dest, 300.0, false));
                {
                    let a = ar.am(id);
                    a.position = dest;
                    a.motion = None;
                }
                let vserial = next_serial(ar, id);
                stm(ar, id).vanish = Some(VanishCast {
                    serial: vserial,
                    pos: dest,
                    power: cast.power,
                    generation: cast.generation,
                });
                packets.extend(ar.b(id, 330143, now, None));
                packets = Self::stop_packets(ar, id, packets, dest, vec![]);
                for (tpl, pos, dur) in [(330142_u32, start, 700_i64), (330144, dest, 500)] {
                    let (ident, pkt) = ar.add_object(id, tpl, pos);
                    packets.push(pkt);
                    ar.q(id, now + dur, Kind::ObjectExpire(ident));
                }
                ar.qc(id, now + 500, "kakashi_thunder", json!({"cast": vserial}));
            } else {
                let (ident, pkt) = ar.add_object(id, 330301, start);
                packets.push(pkt);
                let oserial = next_serial(ar, id);
                stm(ar, id).open_casts.insert(
                    oserial,
                    KamuiCast {
                        serial: oserial,
                        pos: start,
                        power: cast.power,
                        generation: cast.generation,
                        pen: cast.pen,
                        begin: 0,
                        end: 0,
                        objects: vec![ident],
                    },
                );
                ar.qc(id, now + 250, "kakashi_open", json!({"cast": oserial}));
            }
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        if kind == "kakashi_thunder" {
            let vserial = data["cast"].as_u64().unwrap_or(0);
            let ok = st(ar, id).vanish.as_ref().map_or(false, |v| {
                v.serial == vserial && ar.a(id).alive() && ar.a(id).generation == v.generation
            });
            if !ok {
                return vec![];
            }
            let cast = stm(ar, id).vanish.take().unwrap();
            let mut packets = ar.remove_buff(id, 330143, now, false);
            for tid in ar.enemies(id, true) {
                if ar.has(tid) && dist(cast.pos, ar.a(tid).position_at(now)) <= 120.0 {
                    packets.extend(ar.b(id, 330145, now, Some(tid)));
                    packets.extend(
                        ar.damage(
                            id,
                            cast.power,
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::True,
                                basic: true,
                                ..Default::default()
                            },
                        )
                        .0,
                    );
                }
            }
            packets.extend(ar.sync_speed(id, now));
            return packets;
        }
        if kind == "kakashi_open" {
            let oserial = data["cast"].as_u64().unwrap_or(0);
            let Some(mut cast) = stm(ar, id).open_casts.remove(&oserial) else {
                return vec![];
            };
            let mut packets = Vec::new();
            for ident in cast.objects.drain(..) {
                packets.extend(ar.remove_object(ident, false));
            }
            if !ar.a(id).alive() || ar.a(id).generation != cast.generation {
                return packets;
            }
            cast.begin = now;
            cast.end = now + 3000;
            for tpl in [330302_u32, 330303] {
                let (ident, pkt) = ar.add_object(id, tpl, cast.pos);
                cast.objects.push(ident);
                packets.push(pkt);
            }
            let kserial = cast.serial;
            stm(ar, id).kamui = Some(cast);
            packets.extend(ar.b(id, 330307, now, None));
            packets.extend(ar.b(id, 330308, now, None));
            packets.push(self.cooldown(ar, id, 2, true));
            for i in 1..=3 {
                ar.qc(id, now + 1000 * i, "kakashi_heal", json!({"cast": kserial}));
            }
            packets.extend(self.event(ar, id, now, "kakashi_field", &json!({"cast": kserial})));
            return packets;
        }
        if kind == "kakashi_field" {
            let kserial = data["cast"].as_u64().unwrap_or(0);
            let Some((kpos, kgen, kend)) = st(ar, id)
                .kamui
                .as_ref()
                .filter(|k| k.serial == kserial)
                .map(|k| (k.pos, k.generation, k.end))
            else {
                return vec![];
            };
            if !ar.a(id).alive() || ar.a(id).generation != kgen {
                return self.end_kamui(ar, id, now, false);
            }
            if now >= kend {
                return self.end_kamui(ar, id, now, true);
            }
            let mut packets = Vec::new();
            let dur = 300_i64.min(kend - now);
            for tid in ar.ids() {
                if !ar.has(tid)
                    || !ar.a(tid).alive()
                    || !ar.is_area_targetable(tid)
                    || dist(kpos, ar.a(tid).position_at(now)) > 192.0
                {
                    continue;
                }
                if !ar.cc_immune(tid, now, false) {
                    packets.extend(ar.buff(id, 330304, now, Some(tid), Some(dur), None, false));
                }
                packets.extend(ar.buff(id, 330305, now, Some(tid), Some(dur), None, false));
            }
            ar.qc(
                id,
                (now + 250).min(kend),
                "kakashi_field",
                json!({"cast": kserial}),
            );
            return packets;
        }
        if kind == "kakashi_heal" {
            let kserial = data["cast"].as_u64().unwrap_or(0);
            let Some((kpos, kpower)) = st(ar, id)
                .kamui
                .as_ref()
                .filter(|k| k.serial == kserial && ar.a(id).alive())
                .map(|k| (k.pos, k.power))
            else {
                return vec![];
            };
            if dist(ar.a(id).position_at(now), kpos) <= 192.0 {
                return ar.restore_hp(id, kpower * dl(".75"), now);
            }
            return vec![];
        }
        if kind == "kakashi_dash" {
            let dserial = data["cast"].as_u64().unwrap_or(0);
            let (prev, power, pen) = match st(ar, id).dash.as_ref() {
                Some(d) if d.serial == dserial && ar.a(id).alive() => (d.previous, d.power, d.pen),
                _ => return vec![],
            };
            if ar.a(id).motion.is_none() {
                stm(ar, id).dash = None;
                let pos = ar.a(id).position;
                let mut packets = vec![stop_move(ar.scene_id, id, pos)];
                packets.extend(ar.remove_buff(id, 330402, now, false));
                packets.extend(ar.remove_buff(id, 50353, now, false));
                packets.extend(ar.sync_speed(id, now));
                return packets;
            }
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
            let mut packets = Vec::new();
            if let Some((h, hit_tid)) = best {
                let m0 = ar.a(id).motion.unwrap().0;
                let p = point_at(start, end, h);
                let rp = (pyround(p.0) as f64, pyround(p.1) as f64);
                let pos = ar.move_destination(id, m0, rp);
                {
                    let a = ar.am(id);
                    a.position = pos;
                    a.motion = None;
                }
                packets.push(stop_move(ar.scene_id, id, pos));
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 330411, pos, pos, hit_tid, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                for tid in ar.enemies(id, true) {
                    if !ar.has(tid) || dist(pos, ar.a(tid).position_at(now)) > 144.0 {
                        continue;
                    }
                    let prev_pen = st(ar, id).damage_pen;
                    stm(ar, id).damage_pen = Some(pen);
                    packets.extend(
                        ar.damage(
                            id,
                            power * dl("1.75"),
                            now,
                            Dmg {
                                target: Some(tid),
                                school: School::Energy,
                                ..Default::default()
                            },
                        )
                        .0,
                    );
                    stm(ar, id).damage_pen = prev_pen;
                    if ar.pk.as_ref().map_or(false, |p| p.finished) {
                        break;
                    }
                    packets.extend(ar.b(id, 330412, now, Some(tid)));
                    if ar.has(tid) && ar.a(tid).alive() && !ar.cc_immune(tid, now, false) {
                        let tp = ar.a(tid).position_at(now);
                        let p_dest = if tp != pos {
                            aimed(pos, tp, dist(pos, tp) + 72.0, true)
                        } else {
                            (tp.0 + 72.0, tp.1)
                        };
                        ar.set_motion(tid, tp, p_dest, 480, now, 1, false);
                        if let Some(m) = ar.a(tid).motion {
                            ar.am(tid).forced_until = m.3;
                            packets.push(
                                Scene {
                                    moves: vec![move_event(m.1, 480, 1, tid)],
                                    ..Default::default()
                                }
                                .packet(),
                            );
                        }
                    }
                }
            }
            let m = ar.a(id).motion;
            if best.is_some() || m.is_none() || now >= m.unwrap().3 {
                if best.is_none() {
                    let pos = ar.a(id).position_at(now);
                    {
                        let a = ar.am(id);
                        a.position = pos;
                        a.motion = None;
                    }
                    packets.push(stop_move(ar.scene_id, id, pos));
                }
                stm(ar, id).dash = None;
                packets.extend(ar.remove_buff(id, 330402, now, false));
                packets.extend(ar.remove_buff(id, 50353, now, false));
                packets.extend(ar.sync_speed(id, now));
                return packets;
            }
            if let Some(d) = stm(ar, id).dash.as_mut() {
                d.previous = now;
            }
            ar.qc(
                id,
                (now + 20).min(m.unwrap().3),
                "kakashi_dash",
                json!({"cast": dserial}),
            );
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
        target_id: u32,
        now: i64,
    ) -> Packets {
        if slot == 1 {
            if st(ar, id).ready.is_some()
                || st(ar, id).dash.is_some()
                || st(ar, id).vanish.is_some()
                || ar.blocked_base(id, "attack", now)
                || ar.skill_sealed(id, 1, now)
            {
                return vec![];
            }
            let stealth = Self::stealth_versions(ar, id, now);
            let cur_borrowed = st(ar, id).borrowed;
            if cur_borrowed.is_none() {
                if now < ar.a(id).cooldowns.get(&1).copied().unwrap_or(0)
                    || ar.a(id).mp < 10
                    || !ar.has(target_id)
                    || !ar.a(target_id).alive()
                    || ar.is_untargetable(target_id)
                    || ar.a(target_id).info.npc()
                {
                    return vec![];
                }
                let t_tank = ar.a(target_id).info.tank_id;
                if t_tank == 10000055
                    || !is_ported(t_tank)
                    || dist(start, ar.a(target_id).position_at(now)) > 960.0
                {
                    return vec![];
                }
                if ar.a(target_id).camp != ar.a(id).camp && !team_visible(ar, id, target_id, now) {
                    return vec![];
                }
                let donor_kit = kit_for(t_tank);
                let donor_state = donor_kit.new_state(ar.a(id));
                let mut donor_cds = IndexMap::new();
                for &s in donor_kit.slots() {
                    donor_cds.insert(s, 0);
                }
                let serial = {
                    let s = stm(ar, id);
                    s.borrow_serial += 1;
                    s.borrow_serial
                };
                let gen = ar.a(id).generation;
                stm(ar, id).borrow_sessions.insert(
                    serial,
                    BorrowSession {
                        kit: donor_kit,
                        state: Some(donor_state),
                        cooldowns: donor_cds,
                        generation: gen,
                        used: false,
                        base_skill: 0,
                        pen: Dec::ZERO,
                        multiplier: Dec::ONE,
                    },
                );
                let base_skill = Self::native_slot_for(ar, id, serial, 1)
                    .map(|t| t.0)
                    .unwrap_or(0);
                if let Some(sess) = stm(ar, id).borrow_sessions.get_mut(&serial) {
                    sess.base_skill = base_skill;
                }
                stm(ar, id).borrowed = Some(serial);
                let cd = ar.skill_cooldown(id, 10000, Some(1));
                ar.am(id).cooldowns.insert(1, now + cd);
                let mut packets = Self::break_borrowed_stealth(ar, id, now, &stealth);
                packets.extend(Self::resource_impl(ar, id, -10));
                packets.extend(self.empower(ar, id, now));
                packets.extend(ar.buff(id, 330203, now, None, Some(-1), None, false));
                let tpos = ar.a(target_id).position_at(now);
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 330201, start, tpos, target_id, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                packets.push(self.cooldown(ar, id, 1, true));
                packets.push(self.cooldown(ar, id, 1, false));
                return packets;
            }
            let bser = cur_borrowed.unwrap();
            let mut packets = self.run_borrowed(ar, id, bser, true, 1, now, |ar, dk| {
                dk.cast(ar, id, 1, start, dest, target_id, now)
            });
            if !packets.is_empty() {
                packets.extend(Self::break_borrowed_stealth(ar, id, now, &stealth));
                packets.extend(self.empower(ar, id, now));
            }
            return packets;
        }
        if slot == 2 {
            if let Some(k) = st(ar, id).kamui.as_ref() {
                if !ar.a(id).alive() || ar.in_stasis(id) || now < k.begin + 1000 {
                    return vec![];
                }
                return self.end_kamui(ar, id, now, false);
            }
        }
        let sid = slot_id(slot);
        if sid == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || now < ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0)
        {
            return vec![];
        }
        let fee = match slot {
            0 => 0,
            2 => 75,
            _ => 25,
        };
        if ar.a(id).mp < fee || ((slot == 0 || slot == 10) && start == dest) {
            return vec![];
        }
        let power = ar.combat_stat(id, "iEgAtk", now);
        let pen = if ar.has_buff(id, 305201, now) {
            dl(".25")
        } else {
            Dec::ZERO
        };
        stm(ar, id).cast_pen = pen;
        let stealth = Self::stealth_versions(ar, id, now);
        let mut packets = Self::break_borrowed_stealth(ar, id, now, &stealth);
        packets.extend(Self::resource_impl(ar, id, -fee));
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            2 => 30000,
            _ => 8000,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 && !ar.has_buff(id, 330111, now) {
            packets.extend(ar.shoot(
                id,
                330100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Energy,
                    basic: true,
                    ..Default::default()
                },
            ));
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        let skill = if slot == 0 {
            packets.extend(ar.remove_buff(id, 330111, now, false));
            let wpos = ar.blink_destination(id, start, aimed(start, dest, 300.0, false));
            let (warning, pkt) = ar.add_object(id, 330151, wpos);
            packets.push(pkt);
            ar.q(id, now + 450, Kind::ObjectExpire(warning));
            330141
        } else {
            packets.extend(self.empower(ar, id, now));
            sid
        };
        let (body, handoff) = prepare_displacement(ar, id, now, false, false);
        let body = if handoff.is_empty() { start } else { body };
        let movement = if slot == 10 {
            let target_end = aimed(start, dest, 480.0, false);
            let duration = ar.set_motion(id, body, target_end, 720, now, 3, false);
            let m_end = ar.a(id).motion.map(|m| m.1).unwrap_or(target_end);
            let dserial = next_serial(ar, id);
            stm(ar, id).dash = Some(DashCast {
                serial: dserial,
                start,
                previous: now,
                power,
                pen,
            });
            ar.qc(
                id,
                now + 20_i64.min(duration),
                "kakashi_dash",
                json!({"cast": dserial}),
            );
            for tpl in [50353, 330402, 330403] {
                packets.extend(ar.b(id, tpl, now, None));
            }
            vec![Scene {
                moves: vec![move_event(m_end, 720, 3, id)],
                skills: vec![ar.skill_ev(id, skill, start, dest, 0, 0)],
                ..Default::default()
            }
            .packet()]
        } else {
            {
                let a = ar.am(id);
                a.position = body;
                a.motion = None;
            }
            let rserial = next_serial(ar, id);
            let gen = ar.a(id).generation;
            stm(ar, id).ready = Some(ReadyCast {
                serial: rserial,
                skill,
                dest,
                power,
                generation: gen,
                pen,
            });
            ar.qc(id, now + 50, "kakashi_ready", json!({"cast": rserial}));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, skill, start, dest, 0, 1)],
                    ..Default::default()
                }
                .packet(),
            );
            vec![]
        };
        packets.push(self.cooldown(ar, id, slot, false));
        packets.extend(ar.sync_speed(id, now));
        packets.extend(handoff);
        Self::stop_packets(ar, id, packets, body, movement)
    }
}

struct KakashiWood;

static KAKASHI_WOOD: KakashiWood = KakashiWood;

impl Kit for KakashiWood {
    fn name(&self) -> &'static str {
        "KakashiWood"
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn slots(&self) -> &'static [u8] {
        &[]
    }

    fn cast(&self, _ar: &mut Arena, _id: u32, _slot: u8, _s: P, _d: P, _t: u32, _n: i64) -> Packets {
        vec![]
    }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, _now: i64) -> Packets {
        if was_alive && !ar.a(id).alive() {
            vec![removed(id)]
        } else {
            vec![]
        }
    }

    fn respawn_override(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Option<Packets> {
        Some(turret::respawn(ar, id, now, generation))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, _data: &Value) -> Packets {
        if kind == "kakashi_wood_end" && ar.a(id).alive() {
            return ar.commit_hp(id, Dec::ZERO, now, false);
        }
        vec![]
    }
}
