//! Port of `server/pea_actions.py`.
//! kit: 10000033 Pea

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot};
use super::super::bot::team_visible;
use super::super::geometry::{dist, pyround, P};
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{expired, props, Packet, Packets, Scene, W};
use super::Kit;
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 307100), (1, 307201), (2, 307301), (10, 307401)];
const GATLING_BUFFS: [i64; 6] = [307301, 307302, 307303, 307304, 307305, 307306];
const PHOTO_BUFFS: [i64; 3] = [307131, 307132, 307133];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

struct TrapObj {
    id: u32,
    pos: P,
    power: Dec,
    previous: i64,
    end: Option<i64>,
}

struct BombObj {
    target: u32,
    generation: u32,
    power: Dec,
    buff_id: u32,
}

struct State {
    e_count: i8,
    e_next_charge: i64,
    gatling: bool,
    photo_epoch: u64,
    photosynthesis: bool,
    untargetable: bool,
    traps: IndexMap<u32, TrapObj>,
    bombs: IndexMap<u32, BombObj>,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}

fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Pea;

impl Pea {
    fn fire_rate_packet(ar: &Arena, id: u32) -> Packet {
        let interval = ar.fire_interval(id, ar.clock()) as i32;
        let acct_id = ar.a(id).info.acct_id;
        Packet::new(1560, W::default().u32(acct_id).u8(4).i32(interval).done())
    }

    fn end_gatling(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        stm(ar, id).gatling = false;
        let mut packets = Vec::new();
        for tpl in GATLING_BUFFS {
            packets.extend(ar.remove_buff(id, tpl, now, false));
        }
        for slot in [0_u8, 2] {
            packets.push(self.cooldown(ar, id, slot, true));
            packets.push(self.cooldown(ar, id, slot, false));
        }
        packets.push(Self::fire_rate_packet(ar, id));
        packets
    }

    fn resource_impl(&self, ar: &mut Arena, id: u32, delta: i64, now: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let max_mp = ar.a(id).stat_i("iMp");
        let before = ar.a(id).mp;
        let after = (before + delta).clamp(0, max_mp);
        ar.am(id).mp = after;
        let gatling = st(ar, id).gatling;
        let mut packets = if before != after {
            vec![Scene {
                mp: vec![W::default().u32(id).i32(after as i32).done()],
                ..Default::default()
            }
            .packet()]
        } else {
            vec![]
        };
        if gatling && after == 0 {
            packets.extend(self.end_gatling(ar, id, now));
        }
        packets
    }

    fn activity(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let epoch = {
            let s = stm(ar, id);
            s.photo_epoch += 1;
            s.photosynthesis = false;
            s.untargetable = false;
            s.photo_epoch
        };
        let mut packets = Vec::new();
        for tpl in PHOTO_BUFFS {
            packets.extend(ar.remove_buff(id, tpl, now, false));
        }
        let stationary = ar.a(id).motion.map_or(now, |m| now.max(m.3));
        let gen = ar.a(id).generation;
        ar.qc(
            id,
            stationary + 2500,
            "photo_begin",
            json!({"gen": gen, "epoch": epoch}),
        );
        packets
    }

    fn trap_object(ar: &mut Arena, id: u32, template: u32, pos: P) -> (u32, Packets) {
        let ident = ar.new_id(4);
        let camp = ar.a(id).camp;
        let body = W::default()
            .u32(ident)
            .u32(template)
            .i16(pyround(pos.0) as i16)
            .i16(pyround(pos.1) as i16)
            .i32(0)
            .u8(camp)
            .i32(0)
            .u32(id)
            .i32(0)
            .u16(0)
            .done();
        let hex: String = body.iter().map(|b| format!("{b:02x}")).collect();
        ar.objects.insert(ident, hex);
        let pkt = Packet::new(1556, W::default().u32(ar.scene_id).bytes(&body).done());
        let packets = if template == 307201 {
            vec![pkt]
        } else {
            ar.friendly(id, pkt)
        };
        (ident, packets)
    }

    fn detonate_bomb(
        &self,
        ar: &mut Arena,
        id: u32,
        bomb: &BombObj,
        carrier: u32,
        now: i64,
    ) -> Packets {
        if !ar.a(id).alive()
            || !ar.has(carrier)
            || !ar.a(carrier).alive()
            || ar.a(carrier).generation != bomb.generation
        {
            return vec![];
        }
        let center = ar.a(carrier).position_at(now);
        let camp = ar.a(id).camp;
        let mut packets = ar.b(id, 307403, now, Some(carrier));
        for tid in ar.ids() {
            if ar.has(tid)
                && ar.a(tid).alive()
                && ar.a(tid).camp != camp
                && dist(center, ar.a(tid).position_at(now)) <= 144.0
            {
                let (hit, lost) = ar.damage(
                    id,
                    bomb.power * dl("2.78"),
                    now,
                    Dmg {
                        target: Some(tid),
                        school: School::Energy,
                        lifesteal: dl(".5"),
                        ..Default::default()
                    },
                );
                packets.extend(hit);
                if lost {
                    packets.extend(self.resource_impl(ar, id, 25, now));
                }
            }
        }
        packets
    }
}

impl Kit for Pea {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn name(&self) -> &'static str {
        "PeaActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State {
            e_count: 2,
            e_next_charge: 0,
            gatling: false,
            photo_epoch: 0,
            photosynthesis: false,
            untargetable: false,
            traps: IndexMap::new(),
            bombs: IndexMap::new(),
        })
    }

    fn untargetable(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).untargetable
    }

    fn bot_form_active(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).gatling
    }

    fn bot_e_next_charge(&self, ar: &Arena, id: u32) -> Option<i64> {
        Some(st(ar, id).e_next_charge)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let skill = if s.gatling && (slot == 0 || slot == 2) {
            if slot == 0 {
                307321
            } else {
                307311
            }
        } else {
            slot_id(slot)
        };
        let end = if s.gatling && slot == 2 {
            0
        } else {
            ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64
        };
        let count = if slot == 1 { s.e_count } else { -1 };
        let next = if slot == 1 {
            s.e_next_charge.max(0) as u64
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

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, now: i64) -> Option<Packets> {
        Some(self.resource_impl(ar, id, delta, now))
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let max_mp = ar.a(id).stat_i("iMp");
        ar.am(id).mp = max_mp;
        stm(ar, id).gatling = false;
        let mut packets = Self::activity(ar, id, now);
        let interv = ar.a(id).stat_i("iMpRecInterv");
        let gen = ar.a(id).generation;
        ar.qc(id, now + interv, "mp_regen", json!({"gen": gen}));
        packets.push(Self::fire_rate_packet(ar, id));
        packets.push(
            Scene {
                mp: vec![W::default().u32(id).i32(max_mp as i32).done()],
                ..Default::default()
            }
            .packet(),
        );
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = if st(ar, id).photosynthesis {
            Self::activity(ar, id, now)
        } else {
            vec![]
        };
        if !ar.a(id).alive() {
            if st(ar, id).gatling {
                packets.extend(self.end_gatling(ar, id, now));
            }
            let trap_ids: Vec<u32> = st(ar, id).traps.values().map(|t| t.id).collect();
            for tid in trap_ids {
                ar.objects.shift_remove(&tid);
                packets.push(expired(tid));
            }
            stm(ar, id).traps.clear();
            let bombs: Vec<(u32, u32)> = st(ar, id)
                .bombs
                .values()
                .map(|b| (b.target, b.buff_id))
                .collect();
            for (target, buff_id) in bombs {
                if ar.active_buffs.get(&(target, 307401)).map(|e| e.0) == Some(buff_id) {
                    packets.extend(ar.remove_buff(target, 307401, now, false));
                }
            }
            stm(ar, id).bombs.clear();
        }
        packets
    }

    fn on_death(&self, ar: &mut Arena, id: u32) {
        let s = stm(ar, id);
        s.gatling = false;
        s.photosynthesis = false;
        s.photo_epoch += 1;
        s.untargetable = false;
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, _now: i64) -> Packets {
        stm(ar, id).bombs.retain(|_, b| b.target != target);
        vec![]
    }

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let photo = st(ar, id).photosynthesis;
        let unt = photo && !ar.buff_types(id, now).contains(&32);
        stm(ar, id).untargetable = unt;
        let next = st(ar, id).e_next_charge;
        if next != 0 && now >= next {
            while st(ar, id).e_count < 2 && now >= st(ar, id).e_next_charge {
                let cd = ar.skill_cooldown(id, 8000, None);
                let s = stm(ar, id);
                s.e_count += 1;
                s.e_next_charge += cd;
            }
            if st(ar, id).e_count == 2 {
                stm(ar, id).e_next_charge = 0;
            }
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets
    }

    fn before_damage_raw(
        &self,
        ar: &Arena,
        id: u32,
        mut raw: Dec,
        target: u32,
        basic: bool,
        now: i64,
    ) -> Dec {
        if basic
            && ar.has_buff(target, 307121, now)
            && ar.a(target).buff_sources.get(&307121) == Some(&id)
        {
            let stacks = ar.a(target).buff_stacks.get(&307121).copied().unwrap_or(1);
            raw *= Dec::ONE + dl(".05") * d(stacks);
        }
        raw
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if !ar.a(id).alive() || ar.a(id).generation != f.source_generation {
            return vec![];
        }
        let mut packets = self.resource_impl(ar, id, 5, now);
        for tpl in [307121, 307122] {
            packets.extend(ar.b(id, tpl, now, Some(target)));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 307321 {
            f.through_walls = true;
            return Some(ar.base_flight(id, f, now));
        }
        None
    }

    fn after_handle(
        &self,
        ar: &mut Arena,
        id: u32,
        message: u16,
        _payload: &[u8],
        now: i64,
    ) -> Packets {
        if message == 501 {
            if let Some(m) = ar.a(id).motion {
                if m.2 == now && m.0 != m.1 {
                    return Self::activity(ar, id, now);
                }
            }
        }
        vec![]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "mp_regen" {
            let gen = data["gen"].as_u64().unwrap_or(0) as u32;
            if !ar.a(id).alive() || ar.a(id).generation != gen {
                return vec![];
            }
            let interv = ar.a(id).stat_i("iMpRecInterv");
            let rec = ar.a(id).stat_i("iMpRecover");
            ar.qc(id, now + interv, "mp_regen", json!({"gen": gen}));
            return self.resource_impl(ar, id, rec, now);
        }
        if kind == "photo_begin" || kind == "photo_tick" {
            let gen = data["gen"].as_u64().unwrap_or(0) as u32;
            let epoch = data["epoch"].as_u64().unwrap_or(0);
            if !ar.a(id).alive()
                || ar.a(id).generation != gen
                || st(ar, id).photo_epoch != epoch
            {
                return vec![];
            }
            if ar.a(id).motion.map_or(false, |m| m.3 > now) {
                return Self::activity(ar, id, now);
            }
            let mut packets = Vec::new();
            if kind == "photo_begin" {
                {
                    let s = stm(ar, id);
                    s.photosynthesis = true;
                    s.untargetable = true;
                }
                for tpl in PHOTO_BUFFS {
                    packets.extend(ar.b(id, tpl, now, None));
                }
            } else {
                let heal = ar.a(id).max_hp * dl(".025");
                packets.extend(ar.restore_hp(id, heal, now));
                packets.extend(self.resource_impl(ar, id, 5, now));
            }
            ar.qc(
                id,
                now + 500,
                "photo_tick",
                json!({"gen": gen, "epoch": epoch}),
            );
            return packets;
        }
        if kind == "trap_arm" {
            let token = data["token"].as_u64().unwrap_or(0) as u32;
            let Some((old, pos)) = st(ar, id).traps.get(&token).map(|t| (t.id, t.pos)) else {
                return vec![];
            };
            ar.objects.shift_remove(&old);
            let (new_id, mut pkts) = Self::trap_object(ar, id, 307211, pos);
            if let Some(t) = stm(ar, id).traps.get_mut(&token) {
                t.id = new_id;
                t.previous = now;
                t.end = Some(now + 45000);
            }
            ar.qc(id, now, "trap_check", json!({"token": token}));
            let mut out = vec![expired(old)];
            out.append(&mut pkts);
            return out;
        }
        if kind == "trap_check" {
            let token = data["token"].as_u64().unwrap_or(0) as u32;
            let Some((tid_obj, pos, power, prev, Some(end))) = st(ar, id)
                .traps
                .get(&token)
                .map(|t| (t.id, t.pos, t.power, t.previous, t.end))
            else {
                return vec![];
            };
            if now >= end {
                stm(ar, id).traps.shift_remove(&token);
                ar.objects.shift_remove(&tid_obj);
                return vec![expired(tid_obj)];
            }
            let camp = ar.a(id).camp;
            for target in ar.ids() {
                if !ar.a(target).alive() || ar.a(target).camp == camp {
                    continue;
                }
                if ar
                    .actor_contact(pos, pos, target, prev, now, 72.0)
                    .is_none()
                {
                    continue;
                }
                stm(ar, id).traps.shift_remove(&token);
                ar.objects.shift_remove(&tid_obj);
                let mut packets = vec![Scene {
                    removed: vec![W::default().u32(tid_obj).done()],
                    ..Default::default()
                }
                .packet()];
                let (hit, lost) = ar.damage(
                    id,
                    power * dl("1.57"),
                    now,
                    Dmg {
                        target: Some(target),
                        school: School::Energy,
                        lifesteal: dl(".5"),
                        ..Default::default()
                    },
                );
                packets.extend(hit);
                if lost {
                    packets.extend(self.resource_impl(ar, id, 25, now));
                }
                packets.extend(ar.buff(id, 307231, now, Some(target), Some(1500), None, false));
                packets.extend(ar.b(id, 307232, now, Some(target)));
                return packets;
            }
            if let Some(t) = stm(ar, id).traps.get_mut(&token) {
                t.previous = now;
            }
            ar.qc(id, (now + 20).min(end), "trap_check", json!({"token": token}));
            return vec![];
        }
        if kind == "bomb" {
            let token = data["token"].as_u64().unwrap_or(0) as u32;
            let Some(bomb) = stm(ar, id).bombs.shift_remove(&token) else {
                return vec![];
            };
            return self.detonate_bomb(ar, id, &bomb, bomb.target, now);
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
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) {
            return vec![];
        }
        if slot == 2 && st(ar, id).gatling {
            return self.end_gatling(ar, id, now);
        }
        if ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
            || (slot == 1 && st(ar, id).e_count <= 0)
        {
            return vec![];
        }
        if (slot == 0 || slot == 1) && !ar.geometry.inside(dest) {
            return vec![];
        }
        if slot == 0 && (start == dest || (st(ar, id).gatling && ar.a(id).mp < 10)) {
            return vec![];
        }
        if slot == 1 && dist(start, dest) > 360.0 {
            return vec![];
        }
        if slot == 10 {
            if !ar.has(target_id) || !ar.a(target_id).alive() {
                return vec![];
            }
            let enemy = ar.a(target_id).camp != ar.a(id).camp;
            if enemy && (ar.is_untargetable(target_id) || !team_visible(ar, id, target_id, now)) {
                return vec![];
            }
            if dist(start, ar.a(target_id).position_at(now)) > 480.0 {
                return vec![];
            }
        }
        if slot == 2 && ar.a(id).mp < 10 {
            return vec![];
        }
        let mut packets = Self::activity(ar, id, now);
        let power = ar.combat_stat(id, "iEgAtk", now);
        if slot == 0 {
            let gatling = st(ar, id).gatling;
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            packets.extend(ar.shoot(
                id,
                if gatling { 307321 } else { 307100 },
                start,
                dest,
                now,
                power * dl("1.5"),
                Shot {
                    school: School::Energy,
                    basic: true,
                    speed_multiplier: if gatling { 1.0 } else { 1.5 },
                    ..Default::default()
                },
            ));
            if gatling {
                packets.extend(self.resource_impl(ar, id, -10, now));
            }
        } else if slot == 1 {
            let cd = ar.skill_cooldown(id, 1000, Some(1));
            ar.am(id).cooldowns.insert(1, now + cd);
            let need_charge = st(ar, id).e_next_charge == 0;
            let charge_cd = if need_charge {
                ar.skill_cooldown(id, 8000, None)
            } else {
                0
            };
            {
                let s = stm(ar, id);
                s.e_count -= 1;
                if need_charge {
                    s.e_next_charge = now + charge_cd;
                }
            }
            let (ident, objects) = Self::trap_object(ar, id, 307201, dest);
            stm(ar, id).traps.insert(
                ident,
                TrapObj {
                    id: ident,
                    pos: dest,
                    power,
                    previous: now,
                    end: None,
                },
            );
            ar.qc(id, now + 1000, "trap_arm", json!({"token": ident}));
            packets.push(
                Scene {
                    skills: vec![ar.skill_ev(id, 307201, start, dest, 0, 0)],
                    ..Default::default()
                }
                .packet(),
            );
            packets.extend(objects);
        } else if slot == 2 {
            let cd = ar.skill_cooldown(id, 20000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
            stm(ar, id).gatling = true;
            for tpl in GATLING_BUFFS {
                packets.extend(ar.b(id, tpl, now, None));
            }
            for changed in [0_u8, 2] {
                packets.push(self.cooldown(ar, id, changed, true));
                packets.push(self.cooldown(ar, id, changed, false));
            }
            packets.push(Self::fire_rate_packet(ar, id));
        } else {
            let cd = ar.skill_cooldown(id, 10000, Some(10));
            ar.am(id).cooldowns.insert(10, now + cd);
            packets.extend(ar.b(id, 307401, now, Some(target_id)));
            if ar.has_buff(target_id, 307401, now) {
                if let Some(&(ident, _)) = ar.active_buffs.get(&(target_id, 307401)) {
                    let tgen = ar.a(target_id).generation;
                    stm(ar, id).bombs.insert(
                        ident,
                        BombObj {
                            target: target_id,
                            generation: tgen,
                            power,
                            buff_id: ident,
                        },
                    );
                    ar.qc(id, now + 2000, "bomb", json!({"token": ident}));
                }
            }
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }

    fn clear_hidden_traps(&self, ar: &mut Arena, id: u32, center: P, radius: f64, _now: i64) -> Packets {
        let mut packets = Vec::new();
        let keys: Vec<(u32, u32)> = st(ar, id)
            .traps
            .iter()
            .filter(|(_, t)| t.end.is_some() && dist(center, t.pos) <= radius)
            .map(|(&tok, t)| (tok, t.id))
            .collect();
        for (tok, obj_id) in keys {
            stm(ar, id).traps.shift_remove(&tok);
            ar.objects.shift_remove(&obj_id);
            packets.push(
                Scene {
                    expired_bullets: vec![W::default().u32(obj_id).done()],
                    ..Default::default()
                }
                .packet(),
            );
        }
        packets
    }
}
