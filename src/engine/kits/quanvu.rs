//! Port of `server/quanvu_actions.py`.
//! kit: 10000056 QuanVu

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind};
use super::super::data::{buff, table_row, Row, RowExt};
use super::super::geometry::{dist, point_at, pyround, rp, P, TANK_CONTACT_RADIUS};
use super::super::num::{dl, ds, Dec};
use super::super::protocol::{move_event, props, stop_move, Packet, Packets, Scene};
use super::{skill_row, Kit};
use std::any::Any;

const R_USE_INTERVAL_MS: i64 = 1500;

fn eff(id: i64) -> Row {
    table_row("EffectTemplate_table.xml", &[("nId", id)]).expect("quanvu effect")
}
fn sk(id: u32) -> Row {
    skill_row(id).expect("quanvu skill")
}
fn bf(id: i64) -> Row {
    buff(id).expect("quanvu buff")
}

struct State {
    e_second_until: i64,
    r_count: i64,
    r_next_charge: i64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct QuanVu;

impl QuanVu {
    fn space_hit(&self, ar: &mut Arena, id: u32, start: P, now: i64, victim: u32) -> Packets {
        let threshold = ds(&eff(331301).s("fEffectVal"));
        let execute = ar.a(victim).hp <= ar.a(victim).max_hp * threshold;
        let mut packets = Vec::new();
        if execute {
            let vi = &ar.a(victim).info;
            let floor = vi.extra.get("death_floor").and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0.0);
            if !vi.flag("execute_immune") && floor == 0.0 {
                let gen = ar.a(id).generation;
                ar.am(victim).damage_credit = Some((id, gen));
                let p = ar.commit_hp(victim, Dec::ZERO, now, false);
                ar.am(victim).damage_credit = None;
                packets.extend(p);
                if ar.a(victim).alive() {
                    return packets;
                }
                packets.push(Scene { skills: vec![ar.skill_ev(id, 331101, start, start, id, 0)], ..Default::default() }.packet());
                let heal = (ar.a(id).max_hp - ar.a(id).hp) * dl("0.25");
                packets.extend(ar.restore_hp(id, heal, now));
                let max = sk(331221).i("iStackCount");
                {
                    let s = stm(ar, id);
                    s.e_second_until = 0;
                    s.r_count = max;
                    s.r_next_charge = 0;
                }
                let cd2 = ar.skill_cooldown(id, 1500, Some(2));
                let a = ar.am(id);
                a.cooldowns.insert(1, 0);
                a.cooldowns.insert(10, 0);
                a.cooldowns.insert(2, now + cd2);
                packets.push(self.cooldown(ar, id, 1, true));
                packets.push(self.cooldown(ar, id, 1, false));
                packets.push(self.cooldown(ar, id, 10, false));
                packets.push(self.cooldown(ar, id, 2, false));
            }
        } else {
            let raw = ar.combat_stat(id, "iAttack", now) * ds(&eff(331302).s("fAddVal"));
            packets.extend(ar.damage(id, raw, now, Dmg::to(victim)).0);
        }
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return packets;
        }
        if ar.a(victim).alive() && !ar.cc_immune(victim, now, false) {
            let current = ar.a(victim).position_at(now);
            let origin = ar.stop_position(victim, now, None);
            let distance = dist(start, origin);
            if distance != 0.0 {
                if origin != current {
                    let v = ar.am(victim);
                    v.position = origin;
                    v.motion = None;
                }
                let vk = ar.a(victim).kit;
                packets.extend(vk.interrupt(ar, victim, now, false));
                if origin != current {
                    packets.push(stop_move(ar.scene_id, victim, origin));
                }
                let e = eff(331303);
                let mut dest = point_at(start, origin, 1.0 + e.i("nEffectValB") as f64 / distance);
                if let Some(wall) = ar.geometry.wall_contact(origin, dest, TANK_CONTACT_RADIUS, &[], false) {
                    dest = point_at(origin, dest, (wall - 0.001).max(0.0));
                }
                let dest = (pyround(dest.0) as f64, pyround(dest.1) as f64);
                let speed = e.i("fEffectVal");
                let duration = ar.set_motion(victim, origin, dest, speed, now, 3, false);
                let dest = ar.a(victim).motion.unwrap().1;
                ar.am(victim).forced_until = now + duration;
                packets.push(Scene { moves: vec![move_event(dest, speed, 3, victim)], ..Default::default() }.packet());
            }
        }
        packets
    }
}

impl Kit for QuanVu {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.r_next_charge]
    }

    fn name(&self) -> &'static str {
        "QuanVuActions"
    }

    // battle_levels.cooldown excludes the fixed action lock of charged R.
    fn charged_slot(&self, slot: Option<u8>) -> bool { slot == Some(10) }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { e_second_until: 0, r_count: sk(331221).i("iStackCount"), r_next_charge: 0 })
    }

    fn e_second_until(&self, ar: &Arena, id: u32) -> i64 {
        st(ar, id).e_second_until
    }

    fn damage_bonus(&self, ar: &Arena, _id: u32, target: u32, _now: i64) -> Dec {
        let t = ar.a(target);
        Dec::ONE + if t.hp * Dec::TWO < t.max_hp { ds(&bf(331102).s("fEffectValA")) } else { Dec::ZERO }
    }

    fn on_death(&self, ar: &mut Arena, id: u32) {
        stm(ar, id).e_second_until = 0;
        ar.am(id).dash_id += 1;
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.kind != "dash" {
            return None;
        }
        if f.id != ar.a(id).dash_id || !ar.a(id).alive() {
            return Some(vec![]);
        }
        let (previous, finish) = (f.previous, f.finish);
        let start = ar.a(id).position_at(previous);
        let end = ar.a(id).position_at(now);
        let camp = ar.a(id).camp;
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        for t in ar.ids() {
            let ta = ar.a(t);
            if !ta.alive() || ta.camp == camp || f.hits.contains(&(t, ta.generation)) {
                continue;
            }
            if let Some(h) = ar.actor_contact(start, end, t, previous, now, TANK_CONTACT_RADIUS) {
                if !ar.is_untargetable(t) {
                    contacts.push((h, t));
                }
            }
        }
        contacts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut packets = Vec::new();
        let mut hit_tank = false;
        for (hit, tid) in contacts {
            if !ar.a(tid).alive() {
                continue;
            }
            let gen = ar.a(tid).generation;
            f.hits.insert((tid, gen));
            let is_npc = ar.a(tid).info.npc();
            let (dmg_pkts, _) = ar.damage(
                id,
                f.raw,
                now,
                Dmg {
                    target: Some(tid),
                    school: f.school,
                    basic: f.basic,
                    attacker_ap: f.attacker_ap,
                    source_generation: Some(f.source_generation),
                    ..Default::default()
                },
            );
            if !is_npc {
                let pos = rp(point_at(start, end, hit));
                let mut first = self.on_dash_hit(ar, id, pos, tid, now);
                first.extend(dmg_pkts);
                packets.extend(first);
                hit_tank = true;
                break;
            }
            // Pierce through NPCs: deal damage + root without stopping QuanVu's dash.
            let pos = rp(point_at(start, end, hit));
            let tp = ar.a(tid).position_at(now);
            packets.push(Scene { skills: vec![ar.skill_ev(id, 331203, pos, tp, tid, 0)], ..Default::default() }.packet());
            if ar.a(tid).alive() {
                packets.extend(ar.b(id, 331204, now, Some(tid)));
            }
            packets.extend(dmg_pkts);
        }
        let stopped = hit_tank
            || now >= finish
            || ar.a(id).motion.map_or(true, |m| now >= m.3);
        if !stopped {
            f.previous = now;
            ar.q(id, (now + 20).min(finish), Kind::Flight(Box::new(f)));
        }
        Some(packets)
    }

    fn on_dash_hit(&self, ar: &mut Arena, id: u32, pos: P, target: u32, now: i64) -> Packets {
        let position = ar.stop_position(id, now, Some(pos));
        {
            let a = ar.am(id);
            a.position = position;
            a.motion = None;
            a.forced_until = now;
        }
        let tp = ar.a(target).position_at(now);
        let mut packets = vec![
            stop_move(ar.scene_id, id, position),
            Scene { skills: vec![ar.skill_ev(id, 331203, position, tp, target, 0)], ..Default::default() }.packet(),
        ];
        if ar.a(target).alive() {
            packets.extend(ar.b(id, 331204, now, Some(target)));
        }
        packets
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let mut skill = match slot {
            0 => 331100,
            1 => 331201,
            2 => 331301,
            _ => 331221,
        };
        let mut end = ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0);
        if slot == 1 && s.e_second_until != 0 {
            skill = 331211;
            end = 0;
        }
        let body = props(skill, slot, if slot == 10 { s.r_count as i8 } else { -1 }, end.max(0) as u64, if slot == 10 { s.r_next_charge.max(0) as u64 } else { 0 });
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            let mut b = body;
            b.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, b)
        }
    }

    fn update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let e2 = st(ar, id).e_second_until;
        if e2 != 0 && now >= e2 {
            stm(ar, id).e_second_until = 0;
            packets.push(self.cooldown(ar, id, 1, true));
            packets.push(self.cooldown(ar, id, 1, false));
        }
        let next = st(ar, id).r_next_charge;
        if next != 0 && now >= next {
            let maximum = sk(331221).i("iStackCount");
            let recharge = sk(331221).i("iCoolTime");
            while st(ar, id).r_count < maximum && now >= st(ar, id).r_next_charge {
                let add = ar.skill_cooldown(id, recharge, None);
                let s = stm(ar, id);
                s.r_count += 1;
                s.r_next_charge += add;
            }
            if st(ar, id).r_count == maximum {
                stm(ar, id).r_next_charge = 0;
            }
            packets.push(self.cooldown(ar, id, 10, false));
        }
        packets
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, mut dest: P, target: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let second_e = slot == 1 && st(ar, id).e_second_until > now;
        if ar.blocked(id, "attack", now) || (ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now && !second_e) {
            return packets;
        }
        if !matches!(slot, 0 | 1 | 2 | 10) {
            return packets;
        }
        if second_e || slot == 2 {
            let camp = ar.a(id).camp;
            if !ar.has(target) || ar.a(target).camp == camp || !ar.a(target).alive() || ar.is_untargetable(target) {
                return packets;
            }
            let tpl = sk(if second_e { 331211 } else { 331301 });
            dest = ar.a(target).position_at(now);
            if dist(start, dest) > tpl.i("iRange") as f64 {
                return packets;
            }
        } else if (slot == 0 || slot == 1) && (!ar.geometry.inside(dest) || dest == start) {
            return packets;
        }
        if slot == 0 {
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            let power = ar.combat_stat(id, "iAttack", now);
            packets.extend(ar.shoot(id, 331100, start, dest, now, power, super::super::arena::Shot::physical_basic()));
            packets.push(self.cooldown(ar, id, 0, false));
        } else if second_e {
            let victim = target;
            let dest = ar.blink_destination(id, start, dest);
            ar.am(id).dash_id += 1;
            stm(ar, id).e_second_until = 0;
            {
                let a = ar.am(id);
                a.position = dest;
                a.motion = None;
                a.forced_until = 0;
            }
            packets.push(Scene { moves: vec![move_event(dest, 0, 5, id)], skills: vec![ar.skill_ev(id, 331211, start, dest, target, 0)], ..Default::default() }.packet());
            packets.push(self.cooldown(ar, id, 1, true));
            packets.push(self.cooldown(ar, id, 1, false));
            packets.extend(ar.b(id, 331211, now, Some(victim)));
            packets.extend(ar.b(id, 331212, now, Some(victim)));
            let dot = bf(331212);
            let raw = ar.combat_stat(id, "iAttack", now) * ds(&dot.s("fFixParam"));
            packets.extend(ar.damage(id, raw, now, Dmg::to(victim)).0);
            if ar.has_buff(victim, 331212, now) {
                let (step, persist) = (dot.i("iCoolTime"), dot.i("iPersistTime"));
                let mut offset = step;
                while offset <= persist {
                    let k = Kind::Damage {
                        generation: ar.a(victim).generation,
                        raw,
                        buff_id: 331212,
                        version: ar.a(victim).buff_versions.get(&331212).copied().unwrap_or(0),
                        target: Some(victim),
                        source_generation: Some(ar.a(id).generation),
                    };
                    ar.q(id, now + offset, k);
                    offset += step;
                }
            }
        } else if slot == 1 {
            let distance = dist(start, dest);
            let length = distance.min(sk(331201).i("iRange") as f64);
            let dest = (pyround(start.0 + (dest.0 - start.0) * length / distance) as f64, pyround(start.1 + (dest.1 - start.1) * length / distance) as f64);
            let speed = ds(&eff(331201).s("fEffectVal")).trunc().to_string().parse::<i64>().unwrap_or(0);
            let duration = ar.set_motion(id, start, dest, speed, now, 3, true);
            let dest = ar.a(id).motion.unwrap().1;
            ar.am(id).forced_until = now + duration;
            let cd = ar.skill_cooldown(id, sk(331201).i("iCoolTime"), Some(1));
            ar.am(id).cooldowns.insert(1, now + cd);
            stm(ar, id).e_second_until = now + bf(331205).i("iPersistTime");
            packets.push(Scene { moves: vec![move_event(dest, speed, 3, id)], skills: vec![ar.skill_ev(id, 331201, start, dest, 0, 0)], ..Default::default() }.packet());
            packets.extend(ar.b(id, 331202, now, None));
            packets.extend(ar.b(id, 331206, now, None));
            packets.push(self.cooldown(ar, id, 1, true));
            ar.am(id).dash_id += 1;
            let ident = ar.a(id).dash_id;
            let raw = ar.combat_stat(id, "iAttack", now) * ds(&eff(331203).s("fAddVal"));
            ar.launch(id, "dash", ident, start, dest, duration, raw, now);
        } else if slot == 10 {
            if st(ar, id).r_count == 0 {
                return packets;
            }
            stm(ar, id).r_count -= 1;
            let cd = ar.skill_cooldown(id, R_USE_INTERVAL_MS, Some(10));
            ar.am(id).cooldowns.insert(10, now + cd);
            if st(ar, id).r_next_charge == 0 {
                let c = ar.skill_cooldown(id, sk(331221).i("iCoolTime"), None);
                stm(ar, id).r_next_charge = now + c;
            }
            packets.push(Scene { skills: vec![ar.skill_ev(id, 331221, start, start, id, 0)], ..Default::default() }.packet());
            packets.push(self.cooldown(ar, id, 10, false));
            let mut any_damage = false;
            let e = eff(331221);
            let (range, add) = (e.i("iRange1") as f64, ds(&e.s("fAddVal")));
            let camp = ar.a(id).camp;
            for v in ar.ids() {
                if !ar.has(v) {
                    continue;
                }
                let va = ar.a(v);
                if !(va.alive() && va.camp != camp && ar.is_area_targetable(v) && dist(start, va.position_at(now)) <= range) {
                    continue;
                }
                let raw = ar.combat_stat(id, "iAttack", now) * add;
                let (hp, damaged) = ar.damage(id, raw, now, Dmg::to(v));
                packets.extend(hp);
                any_damage |= damaged;
                if ar.a(v).alive() {
                    packets.extend(ar.b(id, 331222, now, Some(v)));
                }
            }
            if any_damage {
                let c1 = ar.a(id).cooldowns.get(&1).copied().unwrap_or(0);
                if c1 > now {
                    ar.am(id).cooldowns.insert(1, now.max(c1 - 1000));
                }
                packets.push(self.cooldown(ar, id, 1, false));
                packets.extend(ar.b(id, 331224, now, None));
            }
        } else if slot == 2 {
            let cd = ar.skill_cooldown(id, sk(331301).i("iCoolTime"), Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
            packets.push(Scene { skills: vec![ar.skill_ev(id, 331301, start, dest, target, 0)], ..Default::default() }.packet());
            packets.push(self.cooldown(ar, id, 2, false));
            packets.extend(ar.b(id, 331304, now, None));
            packets.extend(self.space_hit(ar, id, start, now, target));
        }
        packets
    }
}
