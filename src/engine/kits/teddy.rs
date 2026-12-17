//! Port of `server/teddy_actions.py`.
//! kit: 10000032 Teddy

use super::super::arena::{Arena, Dmg, Flight, Kind, Shot};
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, point_at, pyround, P};
use super::super::num::{dl, School};
use super::super::protocol::{blown, expired, props, Packet, Packets, Scene, W};
use super::Kit;

const SLOTS: [(u8, u32); 3] = [(0, 306100), (1, 306201), (2, 306301)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

/// `_lob`-style point flight shared by Teddy/Sponge: fire packet + flight queued at now+20.
#[allow(clippy::too_many_arguments)]
pub fn lob(ar: &mut Arena, id: u32, template: i64, start: P, dest: P, now: i64, factor: f64, raw: super::super::num::Dec, power: super::super::num::Dec) -> Packets {
    let ident = ar.new_id(2);
    let speed = pyround(dist(start, dest) * factor).max(1);
    let mut f = super::super::arena::Flight::blank(id, ar.a(id).generation);
    f.kind = "bullet".into();
    f.id = ident;
    f.template = template;
    f.start = start;
    f.end = dest;
    f.pos = start;
    f.begin = now;
    f.previous = now;
    f.finish = now + pyround(1000.0 / factor);
    f.speed = speed;
    f.raw = raw;
    f.power = power;
    ar.q(id, now + 20, Kind::Flight(Box::new(f)));
    vec![Scene {
        fires: vec![W::default().u32(ident).u32(id).i16(start.0 as i16).i16(start.1 as i16).i16(dest.0 as i16).i16(dest.1 as i16).i16(speed as i16).u32(template as u32).done()],
        ..Default::default()
    }
    .packet()]
}

pub struct Teddy;

impl Kit for Teddy {
    fn name(&self) -> &'static str {
        "TeddyActions"
    }

    fn slots(&self) -> &'static [u8] {
        &[0, 1, 2]
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, _changed: bool) -> Packet {
        let mut b = props(slot_id(slot), slot, -1, ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0).max(0) as u64, 0);
        b.extend_from_slice(&id.to_le_bytes());
        Packet::new(1572, b)
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if f.template != 306100 {
            return vec![];
        }
        let mut packets = Vec::new();
        for t in [306101, 306102, 306103] {
            packets.extend(ar.b(id, t, now, Some(target)));
        }
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template != 306301 {
            return None;
        }
        let (begin, finish, previous) = (f.begin, f.finish, f.previous);
        let span = (finish - begin) as f64;
        let start = point_at(f.start, f.end, (previous - begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - begin) as f64 / span).min(1.0));
        let camp = ar.a(id).camp;
        for t in ar.ids() {
            if ar.a(t).alive()
                && ar.a(t).camp != camp
                && ar.actor_contact(start, end, t, previous, now, 36.0).is_some()
                && ar.projectile_blocked(id, t, now)
            {
                return Some(vec![expired(f.id)]);
            }
        }
        if now < finish {
            f.previous = now;
            ar.q(id, (now + 20).min(finish), Kind::Flight(Box::new(f)));
            return Some(vec![]);
        }
        let mut packets = vec![blown(f.id)];
        for t in ar.ids() {
            if !ar.has(t) {
                continue;
            }
            let distance = dist(f.end, ar.a(t).position_at(now));
            if !ar.a(t).alive() || ar.a(t).camp == camp || distance > 216.0 {
                continue;
            }
            packets.extend(ar.damage(id, f.raw, now, Dmg { target: Some(t), school: School::Energy, ..Default::default() }).0);
            if distance <= 144.0 {
                for tpl in [306311, 306321, 306331, 306341] {
                    packets.extend(ar.b(id, tpl, now, Some(t)));
                }
            }
        }
        Some(packets)
    }

    fn cast(&self, ar: &mut Arena, id: u32, slot: u8, start: P, dest: P, _target: u32, now: i64) -> Packets {
        if slot_id(slot) == 0 || !ar.a(id).alive() || ar.skill_sealed(id, slot, now) || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now {
            return vec![];
        }
        if slot != 1 && ar.blocked(id, "attack", now) {
            return vec![];
        }
        if slot != 1 && (!ar.geometry.inside(dest) || start == dest) {
            return vec![];
        }
        if slot == 2 && dist(start, dest) > 528.0 {
            return vec![];
        }
        let base = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            _ => 25000,
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let mut packets;
        if slot == 0 {
            let p = ar.combat_stat(id, "iEgAtk", now);
            packets = ar.shoot(id, 306100, start, dest, now, p, Shot { school: School::Energy, basic: true, ..Default::default() });
        } else if slot == 1 {
            packets = vec![Scene { skills: vec![ar.skill_ev(id, 306201, start, start, id, 0)], ..Default::default() }.packet()];
            let camp = ar.a(id).camp;
            let mut allies: Vec<(f64, u32)> = ar
                .actors
                .values()
                .filter(|a| a.id != id && a.camp == camp && a.alive() && !a.info.flag("map_object"))
                .map(|a| (dist(start, a.position_at(now)), a.id))
                .collect();
            allies.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let mut targets = vec![id];
            targets.extend(allies.iter().take(2).map(|a| a.1));
            for t in targets {
                let amount = ar.a(t).max_hp * dl(".2");
                packets.extend(ar.restore_hp(t, amount, now));
            }
            let keys: Vec<(u32, i64)> = ar.active_buffs.keys().copied().collect();
            for (owner, template) in keys {
                if owner == id && buff(template).map_or(false, |r| r.s("iAspect") == "-1") {
                    packets.extend(ar.remove_buff(id, template, now, false));
                }
            }
        } else {
            let factor = if ar.has_buff(id, 10400233, now) { 1.15 } else { 1.0 };
            let raw = ar.combat_stat(id, "iEgAtk", now) * dl("3.79");
            packets = lob(ar, id, 306301, start, dest, now, factor, raw, super::super::num::Dec::ZERO);
        }
        packets.push(self.cooldown(ar, id, slot, false));
        packets
    }
}
