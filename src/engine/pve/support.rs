//! Port of `d:\BANGBANG\server\pve_support.py`: Chapter 4 NPC support abilities, suicide/oil explosions,
//! signal blasts, and flame ticks.

use super::super::arena::{Arena, Dmg, Kind};
use super::super::geometry::{dist, rect_contact, P};
use super::super::modes::death_city::DeathCityState;
use super::super::num::{d, dl, School};
use super::super::protocol::{removed, Packets};
use super::npc::PveNpcState;
use super::shots::targets;
use serde_json::{json, Value};

pub const MAPS: [i64; 6] = [701, 702, 703, 304, 305, 306];
pub const SUPPORT_SKILLS: [i64; 3] = [1000057, 1000060, 1000061];

pub fn allies(ar: &Arena, id: u32, radius: f64, now: i64, healing: bool) -> Vec<u32> {
    let pos = ar.a(id).position_at(now);
    let camp = ar.a(id).camp;
    let water = ar.water_rects(now);
    let mut out = Vec::new();
    for t in ar.actors.values() {
        if !t.info.flag("pve_npc")
            || t.camp != camp
            || !t.alive()
            || ar.in_stasis(t.id)
            || t.info.flag("pve_hostage")
            || t.info.flag("pve_trap")
        {
            continue;
        }
        if healing && (t.info.flag("pve_stationary") || t.id == id || t.hp >= t.max_hp) {
            continue;
        }
        let dest = t.position_at(now);
        if dist(pos, dest) > radius {
            continue;
        }
        if ar
            .geometry
            .wall_contact(pos, dest, 0.0, &[], false)
            .is_some()
        {
            continue;
        }
        if rect_contact(pos, dest, &water, 0.0).is_some() {
            continue;
        }
        out.push(t.id);
    }
    out
}

pub fn pulse(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let skill = ar.a(id).st::<PveNpcState>().shot_skill;
    let radius = if skill == 1000057 { 216.0 } else { 200.0 };
    let list = allies(ar, id, radius, now, skill == 1000057);
    let mut packets = Vec::new();
    for tid in list {
        if skill == 1000057 {
            let heal = d(300) + ar.a(tid).max_hp * dl(".05");
            packets.extend(ar.restore_hp(tid, heal, now));
        } else if skill == 1000061 {
            packets.extend(ar.b(id, 252, now, Some(tid)));
        } else {
            packets.extend(ar.b(id, 251, now, Some(tid)));
            packets.extend(ar.b(id, 247, now, Some(tid)));
        }
    }
    packets
}

pub fn cast_support(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let cd0 = ar.a(id).cooldowns.get(&0).copied().unwrap_or(0);
    if ar.blocked(id, "attack", now) || ar.skill_sealed(id, 0, now) || now < cd0 {
        return vec![];
    }
    let (skill, pve_count, pve_break, gen) = {
        let a = ar.a(id);
        let st = a.st::<PveNpcState>();
        (st.shot_skill, st.pve_count, st.pve_break, a.generation)
    };
    if skill == 1000057 && allies(ar, id, 216.0, now, true).is_empty() {
        return vec![];
    }
    let interv = ar.fire_interval(id, now);
    ar.am(id)
        .cooldowns
        .insert(0, now + (pve_count - 1).max(0) * pve_break + interv);
    if skill == 1000060 {
        for idx in 1..5 {
            ar.q(
                id,
                now + idx * 1000,
                Kind::Custom("pve_support_pulse".into(), json!(gen)),
            );
        }
    }
    pulse(ar, id, now)
}

pub fn explode(ar: &mut Arena, id: u32, now: i64) -> Packets {
    if ar.a(id).st::<PveNpcState>().pve_exploded {
        return vec![];
    }
    ar.am(id).st_mut::<PveNpcState>().pve_exploded = true;
    let skill = ar.a(id).st::<PveNpcState>().shot_skill;
    let oil = skill == 1000062;
    let atk = ar.combat_stat(id, "iAttack", now);
    let raw = if oil { d(100) + atk } else { atk * d(10) };
    let pos = ar.a(id).position_at(now);
    let radius = if oil { 144.0 } else { 216.0 };
    let tlist = targets(ar, id, pos, radius, now, &[]);
    let mut packets = Vec::new();
    for tid in tlist {
        let mut opt = Dmg::to(tid);
        opt.school = if oil { School::True } else { School::Physical };
        opt.basic = true;
        packets.extend(ar.damage(id, raw, now, opt).0);
    }
    if ar.a(id).alive() {
        packets.extend(ar.commit_hp(id, super::super::num::Dec::ZERO, now, false));
    }
    packets
}

pub fn signal(ar: &mut Arena, id: u32, pos: P, now: i64) -> Packets {
    let gen = ar.a(id).generation;
    let (ident, pkt) = DeathCityState::put_scene(ar, 253, pos);
    ar.q(
        id,
        now + 2000,
        Kind::Custom("pve_signal_blast".into(), json!([ident, pos.0, pos.1, gen])),
    );
    vec![pkt]
}

pub fn handle_event(
    ar: &mut Arena,
    id: u32,
    now: i64,
    kind: &str,
    data: &Value,
) -> Option<Packets> {
    if kind == "pve_support_pulse" {
        let gen = data.as_u64().unwrap_or(0) as u32;
        if ar.a(id).generation == gen
            && !ar.blocked(id, "attack", now)
            && !ar.skill_sealed(id, 0, now)
        {
            return Some(pulse(ar, id, now));
        }
        return Some(vec![]);
    }
    if kind == "pve_signal_blast" {
        let arr = data.as_array()?;
        let ident = arr.first()?.as_u64()? as u32;
        let pos = (arr.get(1)?.as_f64()?, arr.get(2)?.as_f64()?);
        let gen = arr.get(3)?.as_u64()? as u32;
        let mut packets = vec![removed(ident)];
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return Some(packets);
        }
        for tid in targets(ar, id, pos, 216.0, now, &[]) {
            let mut opt = Dmg::to(tid);
            opt.school = School::Physical;
            opt.basic = true;
            opt.source_generation = Some(gen);
            packets.extend(ar.damage(id, d(220), now, opt).0);
        }
        return Some(packets);
    }
    if kind == "pve_flame_tick" {
        let arr = data.as_array()?;
        let tid = arr.first()?.as_u64()? as u32;
        let version = arr.get(1)?.as_i64()?;
        let gen = arr.get(2)?.as_u64()? as u32;
        let remaining = arr.get(3)?.as_i64()?;
        let ok = ar.actors.get(&tid).map_or(false, |t| {
            t.alive()
                && t.buff_versions.get(&224).copied() == Some(version)
                && t.buff_sources.get(&224).copied() == Some(id)
                && (ar.has_buff(tid, 224, now) || remaining == 1)
        });
        if !ok {
            return Some(vec![]);
        }
        let mut opt = Dmg::to(tid);
        opt.school = School::True;
        opt.periodic = true;
        opt.source_generation = Some(gen);
        let packets = ar.damage(id, d(10), now, opt).0;
        if remaining > 1 && !ar.pk.as_ref().map_or(false, |p| p.finished) {
            ar.q(
                id,
                now + 1000,
                Kind::Custom(kind.into(), json!([tid, version, gen, remaining - 1])),
            );
        }
        return Some(packets);
    }
    None
}
