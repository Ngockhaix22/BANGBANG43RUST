//! Port of `server/songoku_actions.py`.
//! kit: 10000042 Songoku

use super::super::arena::{Actor, Arena, Dmg, Shot};
use super::super::geometry::{dist, P};
use super::super::melee::{aimed, prepare_displacement};
use super::super::num::{dl, Dec, School};
use super::super::protocol::{move_event, props, Packet, Packets, Scene};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 3] = [(0, 316100), (1, 316201), (2, 316301)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

fn form_value(form: i64) -> Dec {
    [Dec::ONE, dl("1.1"), dl("1.3"), dl("1.5")][form as usize]
}

struct Teleport {
    serial: u64,
    target: u32,
    target_generation: u32,
    power: Dec,
}

#[derive(Default)]
struct State {
    nearby: i64,
    teleport: Option<Teleport>,
    serial: u64,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}
fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

pub struct Songoku;

impl Songoku {
    fn count(ar: &Arena, id: u32, now: i64) -> i64 {
        let me = ar.a(id);
        let pos = me.position_at(now);
        let n = ar.actors.values().filter(|a| a.alive() && a.camp != me.camp && !a.info.npc() && dist(pos, a.position_at(now)) <= 432.0).count() as i64;
        n.min(3)
    }

    fn form(ar: &Arena, id: u32, now: i64) -> Option<i64> {
        (316311..316315).find(|t| ar.has_buff(id, *t, now)).map(|t| t - 316311)
    }

    fn power(ar: &Arena, id: u32, now: i64) -> Dec {
        let base = ar.combat_stat(id, "iEgAtk", now);
        match Self::form(ar, id, now) {
            Some(f) => base * (Dec::ONE + form_value(f)),
            None => base,
        }
    }

    fn aura(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let count = if Self::form(ar, id, now).is_some() { 0 } else { Self::count(ar, id, now) };
        let mut packets = Vec::new();
        let nearby = st(ar, id).nearby;
        if count != nearby {
            if nearby != 0 {
                packets.extend(ar.remove_buff(id, 316130 + nearby, now, false));
            }
            stm(ar, id).nearby = count;
        }
        if count != 0 {
            packets.extend(ar.b(id, 316130 + count, now, None));
        }
        packets
    }
}

impl Kit for Songoku {
    fn name(&self) -> &'static str {
        "SongokuActions"
    }

    fn slots(&self) -> &'static [u8] {
        &[0, 1, 2]
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::<State>::default()
    }

    fn bot_is_busy(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).teleport.is_some()
    }

    fn bot_form_active(&self, ar: &Arena, id: u32, now: i64) -> bool {
        Self::form(ar, id, now).is_some()
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let mut b = props(slot_id(slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn attr_bonus_adjust(&self, ar: &Arena, id: u32, attrs: &[i64], now: i64) -> Dec {
        match Self::form(ar, id, now) {
            Some(f) if attrs.contains(&5) => -form_value(f),
            _ => Dec::ZERO,
        }
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.nearby = 0;
            s.teleport = None;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now, "goku_aura", json!({"generation": gen}));
        ar.b(id, 316141, now, None)
    }

    fn strip_defenses_extra(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        for start in [316311, 316321, 316331] {
            for t in start..start + 4 {
                packets.extend(ar.remove_buff(id, t, now, false));
            }
        }
        packets.extend(Self::aura(ar, id, now));
        packets
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, _now: i64, _stun: bool) -> Packets {
        if !ar.a(id).alive() {
            stm(ar, id).teleport = None;
        }
        vec![]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "goku_aura" => {
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 1000, kind, data.clone());
                Self::aura(ar, id, now)
            }
            "goku_teleport" => {
                let ok = st(ar, id).teleport.as_ref().map(|t| t.serial) == data["cast"].as_u64();
                if !ok || !ar.a(id).alive() {
                    return vec![];
                }
                let cast = stm(ar, id).teleport.take().unwrap();
                let t = cast.target;
                if !ar.has(t) || !ar.a(t).alive() || ar.a(t).generation != cast.target_generation {
                    return vec![];
                }
                let start = ar.a(id).position_at(now);
                let tp = ar.a(t).position_at(now);
                let dest = ar.blink_destination(id, start, tp);
                {
                    let a = ar.am(id);
                    a.position = dest;
                    a.motion = None;
                    a.forced_until = now;
                }
                let mut packets = vec![Scene { moves: vec![move_event(dest, 0, 5, id)], ..Default::default() }.packet()];
                if ar.a(t).camp != ar.a(id).camp {
                    packets.extend(ar.damage(id, cast.power * Dec::TWO, now, Dmg { target: Some(t), school: School::Energy, ..Default::default() }).0);
                    packets.extend(ar.b(id, 316213, now, Some(t)));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if slot == 0 && start == dest {
            return vec![];
        }
        let has_target = ar.has(target);
        if slot == 1 && (!has_target || !ar.a(target).alive() || ar.is_untargetable(target) || dist(start, ar.a(target).position_at(now)) > 432.0) {
            return vec![];
        }
        if slot == 1 && ar.a(target).camp != ar.a(id).camp && !super::super::bot::team_visible(ar, id, target, now) {
            return vec![];
        }
        let power = Self::power(ar, id, now);
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 6000,
            _ => 20000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut p = ar.shoot(id, 316100, start, dest, now, power, Shot { school: School::Energy, basic: true, ..Default::default() });
            p.push(self.cooldown(ar, id, 0, false));
            return p;
        }
        let mut packets = vec![self.cooldown(ar, id, slot, false), Scene { skills: vec![ar.skill_ev(id, slot_id(slot), start, dest, target, 0)], ..Default::default() }.packet()];
        if slot == 1 {
            let tg = ar.a(target).generation;
            let serial = {
                let s = stm(ar, id);
                s.serial += 1;
                s.teleport = Some(Teleport { serial: s.serial, target, target_generation: tg, power });
                s.serial
            };
            packets.extend(ar.b(id, 316201, now, Some(target)));
            ar.qc(id, now + 1000, "goku_teleport", json!({"cast": serial}));
            return packets;
        }
        let count = Self::count(ar, id, now);
        for t in ar.enemies(id, true) {
            let origin = ar.a(t).position_at(now);
            if dist(start, origin) > 144.0 {
                continue;
            }
            packets.extend(ar.damage(id, power * Dec::TWO, now, Dmg { target: Some(t), school: School::Energy, ..Default::default() }).0);
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                break;
            }
            packets.extend(ar.b(id, 316302, now, Some(t)));
            if ar.a(t).alive() && !ar.cc_immune(t, now, false) {
                let (origin, stopped) = prepare_displacement(ar, t, now, true, false);
                packets.extend(stopped);
                let toward = if origin != start { origin } else { (start.0 + 1.0, start.1) };
                let dest = aimed(start, toward, dist(start, origin) + 144.0, true);
                let duration = ar.set_motion(t, origin, dest, 720, now, 1, false);
                ar.am(t).forced_until = now + duration;
                let end = ar.a(t).motion.unwrap().1;
                packets.push(Scene { moves: vec![move_event(end, 720, 1, t)], ..Default::default() }.packet());
            }
        }
        for tpl in [316311 + count, 316321 + count, 316331 + count] {
            packets.extend(ar.b(id, tpl, now, None));
        }
        packets.extend(Self::aura(ar, id, now));
        packets
    }
}
