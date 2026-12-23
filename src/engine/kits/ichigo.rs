//! Port of `server/ichigo_actions.py`.
//! kit: 10000064 Ichigo

use super::super::arena::{Actor, Arena, Dmg, Flight, Kind, Shot};
use super::super::data::{buff, Row, RowExt};
use super::super::geometry::{dist, rect_contact, P};
use super::super::melee::{in_strip, piercing_step};
use super::super::num::{dl, Dec};
use super::super::protocol::{expired, move_event, props, Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;

const SLOTS: [(u8, u32); 4] = [(0, 339100), (1, 339201), (2, 339301), (10, 339401)];

#[derive(Clone)]
enum Ready {
    Step { serial: u64, target: u32, target_generation: u32, power: Dec },
    Form { serial: u64 },
}

#[derive(Clone)]
struct Vanish {
    serial: u64,
    power: Dec,
    targets: Vec<(u32, u32)>,
    object: u32,
    was_untargetable: Value,
    was_immune: Value,
}

#[derive(Default)]
struct State {
    e_count: i64,
    e_next_charge: i64,
    ready: Option<Ready>,
    vanish: Option<Vanish>,
    next_stack_at: i64,
    serial: u64,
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

pub struct Ichigo;

impl Ichigo {
    fn skill(ar: &Arena, id: u32, slot: u8, now: i64) -> u32 {
        if slot == 0 {
            return if ar.has_buff(id, 339111, now) {
                339121
            } else if ar.has_buff(id, 339308, now) {
                339106
            } else {
                339100
            };
        }
        if slot == 2 && ar.has_buff(id, 339303, now) {
            return 339306;
        }
        if slot == 10 && ar.has_buff(id, 339302, now) {
            return 339305;
        }
        SLOTS.iter().find(|x| x.0 == slot).map(|x| x.1).unwrap_or(0)
    }

    fn res(ar: &mut Arena, id: u32, delta: i64) -> Packets {
        if ar.a(id).ext.noel_box.is_some() {
            return vec![];
        }
        let old = ar.a(id).mp;
        let mp = (old + delta).clamp(0, 150);
        ar.am(id).mp = mp;
        if old != mp { vec![Scene { mp: vec![W::default().u32(id).i32(mp as i32).done()], ..Default::default() }.packet()] } else { vec![] }
    }

    fn empower(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut p = ar.b(id, 339111, now, None);
        p.push(Ichigo.cooldown(ar, id, 0, true));
        p
    }

    fn hit(ar: &mut Arena, id: u32, target: u32, power: Dec, now: i64, critical_display: bool) -> Packets {
        let (mut packets, lost) = ar.damage(id, power, now, Dmg { target: Some(target), critical_display, ..Default::default() });
        if lost && ar.a(id).alive() && now >= st(ar, id).next_stack_at {
            stm(ar, id).next_stack_at = now + 500;
            for t in [339112, 339113, 339114] {
                packets.extend(ar.b(id, t, now, None));
            }
        }
        packets
    }

    fn end_vanish(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(cast) = stm(ar, id).vanish.take() else { return vec![] };
        {
            let ex = &mut ar.am(id).info.extra;
            ex.insert("untargetable".into(), cast.was_untargetable.clone());
            ex.insert("damage_immune".into(), cast.was_immune.clone());
        }
        let mut packets = ar.remove_buff(id, 339336, now, false);
        packets.extend(ar.remove_buff(id, 339346, now, false));
        packets.extend(ar.remove_object(cast.object, false));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn blade(ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.basic {
            let targets: Vec<u32> = if f.template == 339100 {
                vec![target]
            } else {
                let tp = ar.a(target).position_at(now);
                ar.enemies(id, true).into_iter().filter(|t| dist(tp, ar.a(*t).position_at(now)) <= 96.0).collect()
            };
            let mut packets = Vec::new();
            for t in targets {
                packets.extend(ar.damage(id, f.raw, now, Dmg { target: Some(t), basic: true, ..Default::default() }).0);
            }
            return packets;
        }
        let current = ar.a(id).alive() && ar.a(id).generation == f.source_generation;
        let mut packets = if current { Self::hit(ar, id, target, f.raw, now, false) } else { ar.damage(id, f.raw, now, Dmg::to(target)).0 };
        packets.extend(ar.b(id, if f.template == 339305 { 339315 } else { 339402 }, now, Some(target)));
        packets
    }

    fn enhanced(ar: &mut Arena, id: u32, start: P, dest: P, now: i64) -> Packets {
        let power = ar.combat_stat(id, "iAttack", now);
        let mut packets = Vec::new();
        let mut landed = false;
        for t in ar.enemies(id, true) {
            let pos = ar.a(t).position_at(now);
            let water = ar.water_rects(now);
            if !in_strip(pos, start, dest, 408.0, 72.0) || rect_contact(start, pos, water.iter(), 0.0).is_some() {
                continue;
            }
            let tip = !in_strip(pos, start, dest, 240.0, 72.0);
            let (hit, lost) = ar.damage(id, power * if tip { dl("1.5") } else { Dec::ONE }, now, Dmg { target: Some(t), basic: true, ..Default::default() });
            packets.extend(hit);
            landed |= lost;
            if tip {
                packets.extend(ar.b(id, 339122, now, Some(t)));
            }
            if ar.a(t).buff_sources.get(&339210) == Some(&id) {
                packets.extend(ar.remove_buff(t, 339210, now, false));
            }
            packets.extend(ar.b(id, 339127, now, Some(t)));
        }
        if landed {
            packets.extend(ar.restore_hp(id, power, now));
            packets.extend(Self::res(ar, id, 15));
        }
        packets.push(Scene { skills: vec![ar.skill_ev(id, 339121, start, dest, 0, 0)], ..Default::default() }.packet());
        packets.extend(ar.remove_buff(id, 339111, now, false));
        packets
    }

    fn airborne(ar: &Arena, target: u32, now: i64) -> bool {
        ar.active_buffs.iter().any(|((owner, t), (_, end))| *owner == target && *end > now && buff(*t).map_or(false, |r| r.s("nBuffShowType") == "1"))
    }

    fn start_step(ar: &mut Arena, id: u32, target: u32, now: i64, power: Dec) -> Packets {
        stm(ar, id).e_count -= 1;
        if st(ar, id).e_next_charge == 0 {
            let c = ar.skill_cooldown(id, 6000, None);
            stm(ar, id).e_next_charge = now + c;
        }
        let cd = ar.skill_cooldown(id, 1500, Some(1));
        ar.am(id).cooldowns.insert(1, now + cd);
        let serial = next_serial(ar, id);
        let tg = ar.a(target).generation;
        stm(ar, id).ready = Some(Ready::Step { serial, target, target_generation: tg, power });
        ar.qc(id, now + 50, "ichigo_step", json!({"cast": serial}));
        let mut p = Self::res(ar, id, -40);
        p.extend(ar.b(id, 339207, now, None));
        p.push(Ichigo.cooldown(ar, id, 1, false));
        p
    }
}

fn ready_serial(r: &Option<Ready>) -> Option<u64> {
    match r {
        Some(Ready::Step { serial, .. }) | Some(Ready::Form { serial }) => Some(*serial),
        None => None,
    }
}

impl Kit for Ichigo {
    fn charge_timers<'a>(&self, a: &'a mut super::super::arena::Actor) -> Vec<&'a mut i64> {
        let s = a.st_mut::<State>();
        vec![&mut s.e_next_charge]
    }

    fn bot_has_channel_or_ready(&self, ar: &Arena, id: u32) -> bool {
        st(ar, id).ready.is_some()
    }
    fn bot_has_pending_action(&self, ar: &Arena, id: u32) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.vanish.is_some()
    }
    fn bot_e_next_charge(&self, ar: &Arena, id: u32) -> Option<i64> {
        Some(st(ar, id).e_next_charge)
    }
    fn name(&self) -> &'static str {
        "IchigoActions"
    }

    fn new_state(&self, _a: &Actor) -> Box<dyn Any + Send> {
        Box::new(State { e_count: 3, ..Default::default() })
    }

    fn bot_basic_range(&self, ar: &Arena, id: u32, now: i64) -> Option<f64> {
        ar.has_buff(id, 339111, now).then_some(408.0)
    }

    fn bot_can_recover(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_none()
    }

    fn bot_is_busy(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        let s = st(ar, id);
        s.ready.is_some() || s.vanish.is_some()
    }

    fn bot_recast(&self, ar: &Arena, id: u32, slot: u8, now: i64) -> bool {
        slot == 2 && ar.has_buff(id, 339303, now)
    }

    fn bot_cleanse(&self, ar: &Arena, id: u32, slot: u8, now: i64) -> bool {
        slot == 2 && Self::skill(ar, id, 2, now) == 339301
    }

    fn bot_is_airborne(&self, ar: &Arena, _id: u32, target: u32, now: i64) -> bool {
        Self::airborne(ar, target, now)
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let skill = Ichigo::skill(ar, id, slot, ar.clock());
        let s = st(ar, id);
        let end = if skill == 339306 { 0 } else { ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) };
        let body = props(skill, slot, if slot == 1 { s.e_count as i8 } else { -1 }, end.max(0) as u64, if slot == 1 { s.e_next_charge.max(0) as u64 } else { 0 });
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            let mut b = body;
            b.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, b)
        }
    }

    fn resource(&self, ar: &mut Arena, id: u32, delta: i64, _now: i64) -> Option<Packets> {
        Some(Ichigo::res(ar, id, delta))
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        ar.am(id).mp = 150;
        {
            let s = stm(ar, id);
            s.ready = None;
            s.vanish = None;
            s.next_stack_at = 0;
        }
        let gen = ar.a(id).generation;
        ar.qc(id, now + 3000, "ichigo_energy", json!({"generation": gen}));
        let mut p = ar.b(id, 339101, now, None);
        p.extend(ar.b(id, 339102, now, None));
        p.push(Scene { mp: vec![W::default().u32(id).i32(150).done()], ..Default::default() }.packet());
        for s in [0u8, 2, 10] {
            p.push(self.cooldown(ar, id, s, true));
        }
        p
    }

    fn after_remove_buff(&self, ar: &mut Arena, id: u32, template: i64, _now: i64, _expired: bool, _existed: bool) -> Packets {
        let slot = match template {
            339111 | 339308 => 0,
            339303 => 2,
            339302 => 10,
            _ => return vec![],
        };
        vec![self.cooldown(ar, id, slot, true), self.cooldown(ar, id, slot, false)]
    }

    fn cleanse_extra(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let camp = ar.a(id).camp;
        let keys: Vec<(u32, i64)> = ar.active_buffs.keys().copied().collect();
        for (owner, template) in keys {
            if owner != id {
                continue;
            }
            let Some(src) = ar.a(id).buff_sources.get(&template).copied() else { continue };
            if !ar.has(src) || ar.a(src).camp == camp {
                continue;
            }
            let effect = buff(template).map(|r| r.i("nEffectType")).unwrap_or(0);
            if matches!(effect, 30 | 35 | 36 | 39 | 62 | 66) {
                packets.extend(ar.remove_buff(id, template, now, false));
            }
        }
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        if st(ar, id).vanish.is_some() { Some(0) } else { None }
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).vanish.is_some()
    }

    fn cc_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some()
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        st(ar, id).vanish.is_some() && ar.has(source) && ar.a(source).camp != ar.a(id).camp
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        if ar.a(id).alive() && st(ar, id).vanish.is_some() {
            return vec![];
        }
        stm(ar, id).ready = None;
        if !ar.a(id).alive() { Ichigo::end_vanish(ar, id, now) } else { vec![] }
    }

    fn pre_update(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        while st(ar, id).e_next_charge != 0 && st(ar, id).e_next_charge <= now {
            let add = ar.skill_cooldown(id, 6000, None);
            let s = stm(ar, id);
            s.e_count = (s.e_count + 1).min(3);
            s.e_next_charge = if s.e_count < 3 { s.e_next_charge + add } else { 0 };
            packets.push(self.cooldown(ar, id, 1, false));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, f: Flight, now: i64) -> Option<Packets> {
        if f.template == 339201 {
            if now < f.finish {
                let finish = f.finish;
                ar.q(id, finish, Kind::Flight(Box::new(f)));
                return Some(vec![]);
            }
            return Some(vec![expired(f.id)]);
        }
        let pierce = !f.basic;
        Some(piercing_step(ar, id, f, now, &Ichigo::blade, pierce, 36.0))
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        let key = data["cast"].as_u64();
        match kind {
            "ichigo_step" => {
                if ready_serial(&st(ar, id).ready) != key || !ar.a(id).alive() {
                    return vec![];
                }
                let Some(Ready::Step { target, target_generation, power, .. }) = stm(ar, id).ready.take() else { return vec![] };
                if !ar.has(target) || !ar.a(target).alive() || ar.a(target).generation != target_generation {
                    return vec![];
                }
                let start = ar.a(id).position_at(now);
                let aim = ar.a(target).position_at(now);
                let dest = ar.blink_destination(id, start, aim);
                {
                    let a = ar.am(id);
                    a.position = dest;
                    a.motion = None;
                    a.forced_until = now;
                }
                let mut packets = ar.shoot(id, 339201, start, aim, now, Dec::ZERO, Shot { target: Some(target), through_walls: true, fixed_destination: true, ..Default::default() });
                packets.push(Scene { moves: vec![move_event(dest, 0, 5, id)], ..Default::default() }.packet());
                if ar.a(target).camp != ar.a(id).camp {
                    packets.extend(Ichigo::hit(ar, id, target, power * dl("1.25"), now, false));
                    packets.extend(ar.b(id, 339210, now, Some(target)));
                }
                for t in [339204, 339205, 339206] {
                    packets.extend(ar.b(id, t, now, None));
                }
                packets.extend(Ichigo::empower(ar, id, now));
                packets
            }
            "ichigo_energy" => {
                if !ar.a(id).alive() || data["generation"].as_u64() != Some(ar.a(id).generation as u64) {
                    return vec![];
                }
                ar.qc(id, now + 3000, kind, data.clone());
                Ichigo::res(ar, id, 5)
            }
            "ichigo_form" => {
                if ready_serial(&st(ar, id).ready) != key || !ar.a(id).alive() {
                    return vec![];
                }
                stm(ar, id).ready = None;
                let mut packets = ar.cleanse(id, now);
                packets.extend(Ichigo::res(ar, id, 75));
                ar.am(id).cooldowns.insert(10, 0);
                for t in [339301, 339302, 339303, 339308, 339309] {
                    packets.extend(ar.b(id, t, now, None));
                }
                packets.extend(Ichigo::empower(ar, id, now));
                for s in [0u8, 2, 10] {
                    packets.push(self.cooldown(ar, id, s, true));
                }
                packets.push(self.cooldown(ar, id, 10, false));
                packets
            }
            "ichigo_cut" => {
                let cast = match &st(ar, id).vanish {
                    Some(v) if Some(v.serial) == key => v.clone(),
                    _ => return vec![],
                };
                if !ar.a(id).alive() {
                    return vec![];
                }
                let index = data["index"].as_i64().unwrap_or(0);
                let mut packets = Vec::new();
                for (t, g) in &cast.targets {
                    if ar.has(*t) && ar.a(*t).alive() && ar.a(*t).generation == *g {
                        packets.extend(Ichigo::hit(ar, id, *t, cast.power * dl("1.5"), now, true));
                    }
                }
                if index < 3 {
                    ar.qc(id, now + 375, kind, json!({"cast": cast.serial, "index": index + 1}));
                } else {
                    packets.extend(Ichigo::end_vanish(ar, id, now));
                }
                packets
            }
            _ => vec![],
        }
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, target: u32, now: i64) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10) || !ar.a(id).alive() || st(ar, id).vanish.is_some() {
            return vec![];
        }
        let skill = Ichigo::skill(ar, id, slot, now);
        if (slot != 2 || skill == 339306) && (ar.blocked(id, "attack", now) || ar.skill_sealed(id, slot, now)) {
            return vec![];
        }
        if skill != 339306 && ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if ((slot == 0 || slot == 10) && start == dest) || st(ar, id).ready.is_some() {
            return vec![];
        }
        let mut target = target;
        if slot == 1 {
            let ok = st(ar, id).e_count != 0
                && ar.a(id).mp >= 40
                && ar.has(target)
                && target != id
                && ar.a(target).alive()
                && !ar.is_untargetable(target)
                && dist(start, ar.a(target).position_at(now)) <= 432.0;
            if !ok {
                return vec![];
            }
            if ar.has_buff(target, 339210, now) && ar.a(target).buff_sources.get(&339210) == Some(&id) {
                return vec![];
            }
            if ar.a(target).camp != ar.a(id).camp && !super::super::bot::team_visible(ar, id, target, now) {
                return vec![];
            }
        }
        if slot == 10 && ar.a(id).mp < 30 {
            return vec![];
        }
        if skill == 339306 {
            let mut candidates: Vec<(f64, u32)> = ar
                .enemies(id, false)
                .into_iter()
                .filter(|t| Ichigo::airborne(ar, *t, now) && dist(start, ar.a(*t).position_at(now)) <= 600.0 && super::super::bot::team_visible(ar, id, *t, now))
                .map(|t| (dist(start, ar.a(t).position_at(now)), t))
                .collect();
            if candidates.is_empty() {
                return vec![];
            }
            candidates.sort_by(|a, b| a.partial_cmp(b).unwrap());
            target = candidates[0].1;
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let mut packets;
        if slot == 0 {
            let fi = ar.fire_interval(id, now);
            ar.am(id).cooldowns.insert(0, now + fi);
            packets = if skill == 339121 { Ichigo::enhanced(ar, id, start, dest, now) } else { ar.shoot(id, skill as i64, start, dest, now, power, Shot::physical_basic()) };
        } else if slot == 1 {
            return Ichigo::start_step(ar, id, target, now, power);
        } else if slot == 10 {
            let cd = ar.skill_cooldown(id, 8000, Some(10));
            ar.am(id).cooldowns.insert(10, now + cd);
            packets = Ichigo::res(ar, id, -30);
            packets.extend(ar.shoot(id, skill as i64, start, dest, now, power * dl("1.65"), Shot { through_walls: true, ..Default::default() }));
            if skill == 339305 {
                packets.extend(ar.remove_buff(id, 339302, now, false));
            }
            packets.extend(Ichigo::empower(ar, id, now));
        } else if skill == 339301 {
            let cd = ar.skill_cooldown(id, 25000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
            let serial = next_serial(ar, id);
            stm(ar, id).ready = Some(Ready::Form { serial });
            ar.qc(id, now + 50, "ichigo_form", json!({"cast": serial}));
            packets = vec![Scene { skills: vec![ar.skill_ev(id, skill, start, start, 0, 0)], ..Default::default() }.packet()];
        } else {
            let center = ar.a(target).position_at(now);
            let targets: Vec<u32> = ar.enemies(id, true).into_iter().filter(|t| dist(center, ar.a(*t).position_at(now)) <= 96.0).collect();
            let p = ar.blink_destination(id, start, center);
            {
                let a = ar.am(id);
                a.position = p;
                a.motion = None;
            }
            packets = ar.remove_buff(id, 339303, now, false);
            let (ident, packet) = ar.add_object(id, 339327, center);
            packets.push(packet);
            let serial = next_serial(ar, id);
            let keys: Vec<(u32, u32)> = targets.iter().map(|t| (*t, ar.a(*t).generation)).collect();
            let ex = &ar.a(id).info.extra;
            let (wu, wi) = (ex.get("untargetable").cloned().unwrap_or(json!(false)), ex.get("damage_immune").cloned().unwrap_or(json!(false)));
            stm(ar, id).vanish = Some(Vanish { serial, power, targets: keys, object: ident, was_untargetable: wu, was_immune: wi });
            {
                let ex = &mut ar.am(id).info.extra;
                ex.insert("untargetable".into(), json!(true));
                ex.insert("damage_immune".into(), json!(true));
            }
            for t in &targets {
                packets.extend(ar.b(id, 339306, now, Some(*t)));
            }
            for t in [339336, 339346] {
                packets.extend(ar.b(id, t, now, None));
            }
            packets.extend(Ichigo::empower(ar, id, now));
            packets.extend(ar.sync_speed(id, now));
            let pos = ar.a(id).position;
            packets.push(Scene { moves: vec![move_event(pos, 0, 5, id)], ..Default::default() }.packet());
            ar.qc(id, now + 375, "ichigo_cut", json!({"cast": serial, "index": 0}));
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
