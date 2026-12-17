//! Port of `server/kurumi_actions.py` (`KurumiActions` + `KurumiClone`).
//! kit: 10000095 Kurumi

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::bot::{observable, team_visible};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, pyround, rect_contact, P};
use super::super::melee::{aimed, in_strip, prepare_displacement};
use super::super::num::{ceil_i, dl, ds, quantize, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W, blown, move_event, props, removed, skill_event};
use super::hulu::{spawn_summon, summon_info, summon_snapshot, turret};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

const SLOTS: [(u8, u32); 4] = [(0, 370100), (1, 370201), (2, 370301), (10, 370401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    dest: P,
}

#[derive(Clone)]
struct FieldState {
    id: u32,
    pos: P,
    end: i64,
}

#[derive(Clone)]
struct SpawnCast {
    pos: P,
    stats: HashMap<String, String>,
    hp: Dec,
    generation: u32,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    combo_count: i64,
    combo_until: i64,
    fields: HashMap<u64, FieldState>,
    spawns: HashMap<u64, SpawnCast>,
    passive_ready_at: i64,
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

pub struct Kurumi;

impl Kurumi {
    fn basic(ar: &Arena, id: u32, now: i64) -> u32 {
        if ar.has_buff(id, 370207, now) {
            return 370220;
        }
        if ar.has_buff(id, 370203, now) {
            return 370210;
        }
        if ar.has_buff(id, 370204, now) {
            return 370211;
        }
        370100
    }

    fn refund(ar: &mut Arena, id: u32, now: i64, generation: u32) -> Packets {
        if ar.a(id).info.npc() {
            let owner = ar.a(id).info.int("owner") as u32;
            let sgen = ar.a(id).info.int("source_generation") as u32;
            if ar.has(owner) {
                return Self::refund(ar, owner, now, sgen);
            }
            return vec![];
        }
        let cd1 = ar.a(id).cooldowns.get(&1).copied().unwrap_or(0);
        if !ar.a(id).alive() || ar.a(id).generation != generation || cd1 <= now {
            return vec![];
        }
        ar.am(id).cooldowns.insert(1, now.max(cd1 - 500));
        vec![Kurumi.cooldown(ar, id, 1, false)]
    }

    fn beam(ar: &mut Arena, id: u32, start: P, dest: P, now: i64, template: u32) -> Packets {
        let mut end = aimed(start, dest, 600.0, true);
        let water = ar.water_rects(now);
        if let Some(wall) = rect_contact(start, end, &water, 0.0) {
            let pt = point_at(start, end, (wall - 0.001).max(0.0));
            end = (pyround(pt.0) as f64, pyround(pt.1) as f64);
        }
        let mut packets = vec![Scene { skills: vec![skill_event(template, start, end, 0, id, 0)], ..Default::default() }.packet()];
        let power = ar.combat_stat(id, "iAttack", now);
        let generation = ar.a(id).generation;
        let mut hit = false;
        let beam_len = dist(start, end);
        for target in ar.enemies(id, true) {
            let pos = ar.a(target).position_at(now);
            if !in_strip(pos, start, end, beam_len, 48.0) {
                continue;
            }
            let mult = if template == 370220 { Dec::from(2) } else { Dec::ONE };
            packets.extend(
                ar.damage(id, power * dl("2.25") * mult, now, Dmg { target: Some(target), basic: true, critical_display: template == 370220, ..Default::default() })
                .0,
            );
            packets.extend(Self::refund(ar, id, now, generation));
            if template == 370220 {
                packets.extend(ar.buff(id, 370221, now, Some(target), None, None, false));
            }
            hit = true;
        }
        if hit && ar.a(id).alive() && ar.a(id).generation == generation && template != 370211 {
            if template == 370220 {
                packets.extend(ar.restore_hp(id, power * dl("2.09"), now));
            } else {
                let cur = if now < st(ar, id).combo_until { st(ar, id).combo_count } else { 0 };
                let next = (cur + 1).min(2);
                let s = stm(ar, id);
                s.combo_count = next;
                s.combo_until = now + 10000;
                packets.extend(ar.remove_buff(id, 370205, now, false));
                packets.extend(ar.remove_buff(id, 370206, now, false));
                packets.extend(ar.buff(id, 370204 + next, now, None, None, None, false));
            }
        }
        for b in [370203, 370204, 370207, 370209, 370231] {
            packets.extend(ar.remove_buff(id, b, now, false));
        }
        packets
    }
}

impl Kit for Kurumi {
    fn name(&self) -> &'static str { "KurumiActions" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = if slot == 0 { Self::basic(ar, id, ar.clock()) } else { slot_id(slot) };
        let end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64;
        let body = props(skill, slot, -1, end, 0);
        let msg = if changed && id == 1 { 1579 } else { 1572 };
        Packet::new(msg, W::default().bytes(&body).u32(id).done())
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, _now: i64) -> Packets {
        let s = stm(ar, id);
        s.ready = None;
        s.combo_count = 0;
        s.combo_until = 0;
        vec![self.cooldown(ar, id, 0, true)]
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, _now: i64, _expired: bool, existed: bool) -> Packets {
        if existed && matches!(template, 370203 | 370207) && !ar.a(id).info.npc() {
            vec![self.cooldown(ar, id, 0, true)]
        } else {
            vec![]
        }
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if stm(ar, id).ready.take().is_some() {
            packets.push(Packet::new(1583, W::default().u32(id).u32(370301).done()));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        let kind = buff(template).map_or(0, |r| r.i("nEffectType"));
        if st(ar, id).ready.is_some() && matches!(kind, 30 | 35 | 66) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, _target: u32, now: i64) -> Packets {
        if f.template == 370100 {
            Self::refund(ar, id, now, f.source_generation)
        } else {
            vec![]
        }
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 370301 {
            return None;
        }
        if now < f.finish {
            f.previous = now;
            let due = (now + 20).min(f.finish);
            ar.q(id, due, Kind::Flight(Box::new(f)));
            return Some(vec![]);
        }
        let pos = f.end;
        let (ident, pkt) = ar.add_object(id, 370301, pos);
        let (visual, vpkt) = ar.add_object(id, 370307, pos);
        ar.qc(id, now + 3000, "kurumi_visual_remove", json!(visual));
        let serial = next_serial(ar, id);
        stm(ar, id).fields.insert(serial, FieldState { id: ident, pos, end: now + 3000 });
        ar.qc(id, now, "kurumi_field", json!(serial));
        let mut packets = vec![blown(f.id), pkt, vpkt];
        for target in ar.enemies(id, true) {
            if dist(pos, ar.a(target).position_at(now)) <= 192.0 {
                packets.extend(ar.buff(id, 370306, now, Some(target), None, None, false));
            }
        }
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "kurumi_visual_remove" => {
                let ident = data.as_u64().unwrap_or(0) as u32;
                ar.remove_object(ident, true)
            }
            "kurumi_ready" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone().filter(|r| r.serial == serial) else {
                    return vec![];
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let pos = ar.a(id).position_at(now);
                let mut packets = ar.shoot(id, 370301, pos, cast.dest, now, Dec::ZERO, Shot { school: School::Physical, through_walls: true, fixed_destination: true, ..Default::default() });
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            "kurumi_field" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).fields.get(&serial).cloned() else {
                    return vec![];
                };
                if now >= cast.end {
                    stm(ar, id).fields.remove(&serial);
                    return ar.remove_object(cast.id, false);
                }
                let mut packets = Vec::new();
                for target in ar.enemies(id, true) {
                    if dist(cast.pos, ar.a(target).position_at(now)) <= 192.0 {
                        for b in [370302, 370303, 370304, 370308] {
                            packets.extend(ar.buff(id, b, now, Some(target), None, None, false));
                        }
                    }
                }
                ar.qc(id, (now + 150).min(cast.end), "kurumi_field", json!(serial));
                packets
            }
            "kurumi_spawn" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = stm(ar, id).spawns.remove(&serial) else {
                    return vec![];
                };
                let Some(pos) = ar.free_position(cast.pos, now, &[], &[]) else { return vec![]; };
                let name = ar.a(id).info.name.clone();
                let info = summon_info(
                    ar,
                    id,
                    370402,
                    10000095,
                    &name,
                    &[("source_generation", json!(cast.generation)), ("summon_hp", json!(cast.hp.to_string()))],
                );
                let clone_id = ar.new_id(5);
                let camp = ar.a(id).camp;
                spawn_summon(ar, clone_id, info, camp, pos, &KurumiClone, cast.stats, false);
                let hp_clamped = ar.a(clone_id).max_hp.min(cast.hp);
                ar.am(clone_id).hp = hp_clamped;
                ar.am(clone_id).info.extra.insert("hp".into(), json!(ceil_i(hp_clamped)));
                let mut packets = vec![summon_snapshot(ar, clone_id, 370402, 0, now)];
                packets.extend(KurumiClone.on_spawn(ar, clone_id, now));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10)
            || !ar.a(id).alive()
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if !ar.geometry.inside(dest) || (matches!(slot, 0 | 1) && start == dest) {
            return vec![];
        }
        if slot == 2 && dist(start, dest) > 600.0 {
            return vec![];
        }
        if slot == 10 {
            let water = ar.water_rects(now);
            if dist(start, dest) > 336.0
                || ar.geometry.clamp_tank_position(dest) != dest
                || ar.geometry.wall_contact(dest, dest, 36.0 - 0.001, &[], false).is_some()
                || rect_contact(dest, dest, &water, 36.0 - 0.001).is_some()
            {
                return vec![];
            }
        }
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            2 => 30000,
            10 => 8000,
            _ => 0,
        };
        let cd = now + ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, cd);
        if slot == 0 {
            let template = Self::basic(ar, id, now);
            let mut packets = if template != 370100 {
                Self::beam(ar, id, start, dest, now, template)
            } else {
                let raw = ar.combat_stat(id, "iAttack", now) * dl("1.5");
                ar.shoot(id, (template) as i64, start, dest, now, raw, Shot { school: School::Physical, basic: true, speed_multiplier: 1.5, ..Default::default() })
            };
            packets.push(self.cooldown(ar, id, 0, false));
            return packets;
        }
        if slot == 1 {
            let intended = aimed(start, dest, 300.0, false);
            let (body_p, stopped) = prepare_displacement(ar, id, now, false, false);
            let body = if stopped.is_empty() { start } else { body_p };
            let mut packets = Vec::new();
            for b in [370203, 370207, 370209] {
                packets.extend(ar.remove_buff(id, b, now, false));
            }
            let third = st(ar, id).combo_count >= 2 && st(ar, id).combo_until > now;
            if third {
                let s = stm(ar, id);
                s.combo_count = 0;
                s.combo_until = 0;
                packets.extend(ar.remove_buff(id, 370205, now, false));
                packets.extend(ar.remove_buff(id, 370206, now, false));
                packets.extend(ar.buff(id, 370209, now, None, None, None, false));
            }
            packets.extend(ar.buff(id, if third { 370207 } else { 370203 }, now, None, None, None, false));
            packets.extend(ar.buff(id, 370202, now, None, None, None, false));
            packets.extend(ar.buff(id, 370231, now, None, None, None, false));
            ar.set_motion(id, body, intended, 960, now, 4, false);
            let m = ar.a(id).motion.unwrap();
            ar.am(id).forced_until = m.3;
            packets.extend(stopped);
            packets.push(Scene { moves: vec![move_event(m.1, 960, 4, id)], ..Default::default() }.packet());
            let my_gen = ar.a(id).generation;
            for cid in ar.ids() {
                let ca = ar.a(cid);
                if ca.alive()
                    && ca.info.int("npc_template") == 370402
                    && ca.info.int("owner") as u32 == id
                    && ca.info.int("source_generation") as u32 == my_gen
                {
                    packets.extend(ar.buff(id, 370204, now, Some(cid), None, None, false));
                }
            }
            packets.push(self.cooldown(ar, id, 0, true));
            packets.push(self.cooldown(ar, id, 1, false));
            return packets;
        }
        if slot == 10 {
            let mut stats = ar.a(id).stats.clone();
            for key in ["iAttack", "iEgAtk", "iArmor", "iEgArmor", "iCentesis", "iEgCtsis"] {
                let mult = if matches!(key, "iAttack" | "iEgAtk") { dl(".5") } else { Dec::ONE };
                stats.insert(key.into(), (ar.combat_stat(id, key, now) * mult).to_string());
            }
            stats.insert("iHp".into(), ar.a(id).max_hp.to_string());
            stats.insert("iSpeed".into(), "150".into());
            stats.insert("iFireInterv".into(), "1000".into());
            stats.insert("nFireRange".into(), "432".into());
            let serial = next_serial(ar, id);
            let hp = ar.a(id).hp;
            let gen = ar.a(id).generation;
            stm(ar, id).spawns.insert(serial, SpawnCast { pos: dest, stats, hp, generation: gen });
            ar.qc(id, now + 500, "kurumi_spawn", json!(serial));
            let mut packets = vec![
                Scene { skills: vec![skill_event(370401, start, dest, 0, id, 1)], ..Default::default() }.packet(),
                self.cooldown(ar, id, 10, false),
            ];
            for (tmpl, dur) in [(370401u32, 1300i64), (370403, 500)] {
                let (ident, pkt) = ar.add_object(id, tmpl, dest);
                packets.push(pkt);
                ar.q(id, now + dur, Kind::ObjectExpire(ident));
            }
            return packets;
        }
        let serial = next_serial(ar, id);
        stm(ar, id).ready = Some(ReadyCast { serial, dest });
        let (_, stopped) = prepare_displacement(ar, id, now, false, false);
        let cur = ar.a(id).position_at(now);
        ar.am(id).position = cur;
        ar.am(id).motion = None;
        ar.qc(id, now + 50, "kurumi_ready", json!(serial));
        let (ident, pkt) = ar.add_object(id, 370305, dest);
        ar.q(id, now + 1000, Kind::ObjectExpire(ident));
        let mut packets = vec![
            pkt,
            Scene { skills: vec![skill_event(370301, start, dest, 0, id, 1)], ..Default::default() }.packet(),
            self.cooldown(ar, id, 2, false),
        ];
        packets.extend(ar.sync_speed(id, now));
        packets.extend(stopped);
        packets
    }
}

struct KurumiClone;

impl KurumiClone {
    fn taunt_attack(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let pos = ar.a(id).position_at(now);
        let dest = ar.a(target).position_at(now);
        if !ar.a(id).alive()
            || !ar.a(target).alive()
            || ar.is_untargetable(target)
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, 0, now)
            || now < st(ar, id).passive_ready_at
            || dist(pos, dest) > 432.0
        {
            return vec![];
        }
        let fi = ar.fire_interval(id, now);
        stm(ar, id).passive_ready_at = now + fi;
        if Kurumi::basic(ar, id, now) == 370211 {
            return Kurumi::beam(ar, id, pos, dest, now, 370211);
        }
        if pos != dest {
            let raw = ar.combat_stat(id, "iAttack", now) * dl("1.5");
            ar.shoot(id, 370100, pos, dest, now, raw, Shot { school: School::Physical, basic: true, speed_multiplier: 1.5, ..Default::default() })
        } else {
            vec![]
        }
    }
}

impl Kit for KurumiClone {
    fn name(&self) -> &'static str { "KurumiClone" }
    fn new_state(&self, _: &Actor) -> Box<dyn Any + Send> { Box::new(State::default()) }
    fn no_speed_sync(&self) -> bool { true }
    fn slots(&self) -> &'static [u8] { &[] }
    fn cast(&self, _: &mut Arena, _: u32, _: u8, _: P, _: P, _: u32, _: i64) -> Packets { vec![] }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.qc(id, now + 8000, "kurumi_clone_end", json!(null));
        ar.qc(id, now + 100, "kurumi_ai", json!(null));
        ar.buff(id, 370404, now, None, None, None, false)
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, _target: u32, now: i64) -> Packets {
        if f.template == 370100 {
            Kurumi::refund(ar, id, now, f.source_generation)
        } else {
            vec![]
        }
    }

    fn limit_hit(&self, _: &mut Arena, _: u32, _: (u32, u64), amount: Dec, _: i64) -> Dec {
        quantize(amount * Dec::from(2))
    }

    fn commit_hp_override(&self, ar: &mut Arena, id: u32, hp: Dec, now: i64, critical: bool) -> Option<Packets> {
        let before = ar.a(id).alive();
        let mut packets = ar.commit_hp_base(id, hp, now, critical);
        if before && !ar.a(id).alive() {
            let pos = ar.a(id).position_at(now);
            packets.insert(0, Scene { skills: vec![skill_event(370411, pos, pos, 0, id, 0)], ..Default::default() }.packet());
            let power = ar.combat_stat(id, "iAttack", now).to_string();
            ar.qc(id, now, "kurumi_clone_explode", json!([pos.0, pos.1, power]));
            packets.push(removed(id));
        }
        Some(packets)
    }

    fn respawn_override(&self, ar: &mut Arena, id: u32, now: i64, generation: u32) -> Option<Packets> {
        Some(turret::respawn(ar, id, now, generation))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "kurumi_clone_end" => {
                if ar.a(id).alive() { ar.commit_hp(id, Dec::ZERO, now, false) } else { vec![] }
            }
            "kurumi_clone_explode" => {
                let pos = (data[0].as_f64().unwrap_or(0.0), data[1].as_f64().unwrap_or(0.0));
                let power = ds(data[2].as_str().unwrap_or("0"));
                let mut packets = Vec::new();
                for target in ar.enemies(id, true) {
                    if dist(pos, ar.a(target).position_at(now)) <= 144.0 {
                        packets.extend(ar.damage(id, power * dl("2.07"), now, Dmg { target: Some(target), ..Default::default() }).0);
                    }
                }
                packets
            }
            "kurumi_ai" => {
                if !ar.a(id).alive() {
                    return vec![];
                }
                ar.qc(id, now + 100, "kurumi_ai", json!(null));
                let pos = ar.a(id).position_at(now);
                let mut candidates: Vec<(f64, u32)> = ar
                    .enemies(id, false)
                    .into_iter()
                    .filter_map(|a| {
                        let d0 = dist(pos, ar.a(a).position_at(now));
                        if d0 <= 960.0 && (observable(ar, id, a, now) || team_visible(ar, id, a, now)) {
                            Some((d0, a))
                        } else {
                            None
                        }
                    })
                    .collect();
                candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let target = candidates.first().map(|c| c.1);
                let mut packets = Vec::new();
                if let Some(t) = target {
                    let td = dist(pos, ar.a(t).position_at(now));
                    if td > 432.0 {
                        let spd = ar.speed(id, now);
                        if !ar.blocked(id, "move", now) && spd > 0 {
                            let tpos = ar.a(t).position_at(now);
                            let dest = aimed(pos, tpos, td - 432.0, false);
                            ar.set_motion(id, pos, dest, spd, now, 3, false);
                            let m_end = ar.a(id).motion.map(|m| m.1).unwrap_or(dest);
                            packets.push(Scene { moves: vec![move_event(m_end, spd, 3, id)], ..Default::default() }.packet());
                        }
                    } else if ar.a(id).motion.is_some() && now >= ar.a(id).forced_until {
                        ar.am(id).position = pos;
                        ar.am(id).motion = None;
                        packets.push(Scene { moves: vec![move_event(pos, 0, 5, id)], ..Default::default() }.packet());
                    }
                    if dist(pos, ar.a(t).position_at(now)) <= 432.0
                        && !ar.blocked(id, "attack", now)
                        && !ar.skill_sealed(id, 0, now)
                        && now >= st(ar, id).passive_ready_at
                    {
                        packets.extend(Self::taunt_attack(ar, id, t, now));
                    }
                } else if ar.a(id).motion.is_some() && now >= ar.a(id).forced_until {
                    ar.am(id).position = pos;
                    ar.am(id).motion = None;
                    packets.push(Scene { moves: vec![move_event(pos, 0, 5, id)], ..Default::default() }.packet());
                }
                packets
            }
            _ => vec![],
        }
    }
}
