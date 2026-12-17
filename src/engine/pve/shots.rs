//! Port of `d:\BANGBANG\server\pve_shots.py`: PvE NPC projectile variants (lasers, lobs, fans,
//! scatter, AoE splash, poison ticks, and nuclear radiation zones).

use super::super::arena::{Arena, Dmg, Flight, Kind, Shot};
use super::super::data::{skill, RowExt};
use super::super::geometry::{dist, point_at, pyround, rect_contact, P};
use super::super::melee::in_strip;
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{blown, expired, removed, skill_event, Packets, Scene, W};
use super::npc::PveNpcState;
use super::support;
use serde_json::{json, Value};

pub fn targets(ar: &Arena, id: u32, pos: P, radius: f64, now: i64, exclude: &[u32]) -> Vec<u32> {
    let camp = ar.a(id).camp;
    let water = ar.water_rects(now);
    let mut out = Vec::new();
    for t in ar.actors.values() {
        if exclude.contains(&t.id)
            || t.camp == camp
            || !t.alive()
            || !ar.is_area_targetable(t.id)
            || t.info.flag("pve_hostage")
        {
            continue;
        }
        let dest = t.position_at(now);
        if dist(pos, dest) > radius {
            continue;
        }
        let excl: Vec<_> = t.map_rect.into_iter().collect();
        if ar
            .geometry
            .wall_contact(pos, dest, 0.0, &excl, false)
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

/// Narrow offline repair for Map 703 wall-mounted emitter 2612 at point 145.
fn fixed_laser_origin(ar: &Arena, id: u32, start: P, end: P, now: i64) -> P {
    let a = ar.a(id);
    let st = a.st::<PveNpcState>();
    if ar.geometry.id != 703
        || st.shot_skill != 1000056
        || !a.info.flag("pve_npc")
        || a.info.int("npc_template") != 2612
        || a.info.int("point") != 145
        || !a.info.flag("pve_trap")
        || !a.info.flag("pve_stationary")
        || start != (612.0, 2820.0)
        || a.spawn != (612.0, 2820.0)
        || end.0 <= start.0
        || end.1 != start.1
    {
        return start;
    }
    let housing = (552.0, 2784.0, 672.0, 2856.0);
    let muzzle = (673.0, 2820.0);
    let water = ar.water_rects(now);
    if ar
        .geometry
        .wall_contact(start, muzzle, 0.0, &[housing], false)
        .is_some()
        || rect_contact(start, muzzle, &water, 0.0).is_some()
    {
        return start;
    }
    muzzle
}

pub fn shot(ar: &mut Arena, id: u32, dest: P, now: i64, target: Option<u32>) -> Packets {
    let start = ar.a(id).position_at(now);
    let (sk, scatter, gen) = {
        let a = ar.a(id);
        let st = a.st::<PveNpcState>();
        (st.shot_skill, st.pve_scatter, a.generation)
    };
    if start == dest && sk != 1000034 {
        return vec![];
    }
    if matches!(
        sk,
        1000088
            | 1000103
            | 1000105
            | 1000117
            | 1000118
            | 1000119
            | 1000123
            | 1000128
            | 1000133
            | 1000151
    ) {
        return super::specials::bio_melee(ar, id, target, now);
    }
    if matches!(sk, 1000055 | 1000134) {
        return super::transport_traps::shot(ar, id, dest, now);
    }
    if sk == 1000120 {
        return target.map_or_else(Vec::new, |tid| {
            super::specials::chain_attack(ar, id, start, tid, now, None)
        });
    }
    if sk == 1000122 {
        return super::specials::spider_explode(ar, id, now);
    }
    if sk == 1000040 {
        let mut packets = vec![Scene {
            skills: vec![skill_event(sk as u32, start, start, 0, id, 0)],
            ..Default::default()
        }
        .packet()];
        let raw = ar.combat_stat(id, "iAttack", now) * dl(".5");
        for tid in targets(ar, id, start, 96.0, now, &[]) {
            let mut opt = Dmg::to(tid);
            opt.school = School::Physical;
            opt.basic = true;
            packets.extend(ar.damage(id, raw, now, opt).0);
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                return packets;
            }
            if ar.a(tid).alive() {
                packets.extend(ar.b(id, 222, now, Some(tid)));
            }
        }
        return packets;
    }
    if sk == 1000054 {
        return support::signal(ar, id, dest, now);
    }
    if matches!(sk, 1000034 | 1000062) {
        return support::explode(ar, id, now);
    }
    // Instantaneous native lasers
    if matches!(
        sk,
        1000009 | 1000031 | 1000032 | 1000033 | 1000039 | 1000056
    ) {
        let length = match sk {
            1000031 | 1000032 => 500.0,
            1000039 => 200.0,
            1000056 => 300.0,
            _ => 360.0,
        };
        let d_sd = dist(start, dest).max(1.0);
        let raw_end = point_at(start, dest, length / d_sd);
        let end_r = (pyround(raw_end.0) as f64, pyround(raw_end.1) as f64);
        let origin = fixed_laser_origin(ar, id, start, end_r, now);
        let wall = ar.geometry.wall_contact(origin, end_r, 0.0, &[], false);
        let water = rect_contact(origin, end_r, &ar.water_rects(now), 0.0);
        let frac = [wall, water].into_iter().flatten().fold(1.0f64, f64::min);
        let clipped = point_at(origin, end_r, frac);
        let end = (pyround(clipped.0) as f64, pyround(clipped.1) as f64);
        let ident = ar.new_id(2);
        let fire = W::default()
            .u32(ident)
            .u32(id)
            .i16(pyround(origin.0) as i16)
            .i16(pyround(origin.1) as i16)
            .i16(pyround(end.0) as i16)
            .i16(pyround(end.1) as i16)
            .i16(32767)
            .u32(sk as u32)
            .done();
        let mut packets = vec![Scene {
            fires: vec![fire],
            blown_bullets: vec![ident.to_le_bytes().to_vec()],
            ..Default::default()
        }
        .packet()];
        let physical = matches!(sk, 1000031 | 1000056);
        let raw = ar.combat_stat(id, if physical { "iAttack" } else { "iEgAtk" }, now);
        let beam_len = dist(origin, end);
        for tid in targets(ar, id, origin, length + 36.0, now, &[]) {
            if in_strip(ar.a(tid).position_at(now), origin, end, beam_len, 24.0)
                && !ar.projectile_blocked(id, tid, now)
            {
                let mut opt = Dmg::to(tid);
                opt.school = if physical {
                    School::Physical
                } else {
                    School::Energy
                };
                opt.basic = true;
                packets.extend(ar.damage(id, raw, now, opt).0);
                if ar.pk.as_ref().map_or(false, |p| p.finished) {
                    return packets;
                }
                if sk == 1000039 && ar.a(tid).alive() {
                    let prev_ver = ar.a(tid).buff_versions.get(&224).copied();
                    packets.extend(ar.b(id, 224, now, Some(tid)));
                    let cur_ver = ar.a(tid).buff_versions.get(&224).copied();
                    if cur_ver != prev_ver {
                        if let Some(v) = cur_ver {
                            ar.q(
                                id,
                                now + 1000,
                                Kind::Custom("pve_flame_tick".into(), json!([tid, v, gen, 5])),
                            );
                        }
                    }
                }
            }
        }
        return packets;
    }

    // Lobbed artillery / nuclear shells
    if matches!(sk, 1000010 | 1000017 | 1000037 | 1000065 | 1000069) {
        let Some(row) = skill(sk) else { return vec![] };
        let fly_range = row.i("iFlyRange") as f64;
        let duration = row.i("iLifeTime").max(1);
        let d_sd = dist(start, dest).max(1.0);
        let p = point_at(start, dest, (fly_range / d_sd).min(1.0));
        let end = (pyround(p.0) as f64, pyround(p.1) as f64);
        let ident = ar.new_id(2);
        let speed = pyround(dist(start, end) * 1000.0 / duration as f64).max(1);
        let atk = ar.combat_stat(id, "iAttack", now);
        let eg_atk = ar.combat_stat(id, "iEgAtk", now);
        let mut f = Flight::blank(id, gen);
        f.id = ident;
        f.template = sk;
        f.start = start;
        f.end = end;
        f.begin = now;
        f.finish = now + duration;
        f.previous = now;
        f.speed = speed;
        f.raw = atk;
        f.attacker_ap = Some(atk);
        f.basic = true;
        f.school = if matches!(sk, 1000065 | 1000069) {
            School::Energy
        } else {
            School::Physical
        };
        f.through_walls = true;
        f.context = json!({
            "pve_lob": true,
            "energy_ap": eg_atk.to_string(),
        });
        ar.q(id, now + 20, Kind::Flight(Box::new(f)));
        let fire = W::default()
            .u32(ident)
            .u32(id)
            .i16(pyround(start.0) as i16)
            .i16(pyround(start.1) as i16)
            .i16(pyround(end.0) as i16)
            .i16(pyround(end.1) as i16)
            .i16(speed as i16)
            .u32(sk as u32)
            .done();
        return vec![Scene {
            fires: vec![fire],
            ..Default::default()
        }
        .packet()];
    }

    // Standard / scatter / fan projectiles
    let angles: Vec<f64> = if sk == 50333 {
        (0..5).map(|i| -37.5 + i as f64 * 75.0 / 4.0).collect()
    } else if sk == 50337 {
        (0..7).map(|i| -45.0 + i as f64 * 90.0 / 6.0).collect()
    } else if scatter || sk == 1000071 {
        vec![-15.0, 0.0, 15.0]
    } else {
        vec![0.0]
    };

    let mut packets = Vec::new();
    let energy = matches!(
        sk,
        1000006
            | 1000008
            | 1000015
            | 1000018
            | 1000025
            | 1000027
            | 1000043
            | 1000064
            | 1000072
            | 1000073
    );
    let mut raw = if sk == 1000016 {
        Dec::ZERO
    } else {
        ar.combat_stat(id, if energy { "iEgAtk" } else { "iAttack" }, now)
    };
    if sk == 1000030 {
        raw *= d(3);
    } else if sk == 1000038 {
        raw *= dl(".5");
    } else if sk == 1000071 {
        raw = d(300) + raw * dl(".5");
    } else if sk == 50337 {
        raw *= d(2);
    }
    let lifesteal = if sk == 1000087 {
        dl(".1")
    } else if matches!(sk, 1020040 | 1020050) {
        dl(".02")
    } else {
        Dec::ZERO
    };
    let homing_target = if matches!(sk, 1000015 | 1000025 | 1000026) {
        target
    } else {
        None
    };
    let (dx, dy) = (dest.0 - start.0, dest.1 - start.1);
    for deg in angles {
        let rad = deg.to_radians();
        let aim = (
            pyround(start.0 + dx * rad.cos() - dy * rad.sin()) as f64,
            pyround(start.1 + dx * rad.sin() + dy * rad.cos()) as f64,
        );
        let mut opt = Shot::physical_basic();
        opt.school = if energy {
            School::Energy
        } else {
            School::Physical
        };
        opt.lifesteal = lifesteal;
        opt.target = homing_target;
        packets.extend(ar.shoot(id, sk, start, aim, now, raw, opt));
    }
    packets
}

pub fn on_hit(ar: &mut Arena, id: u32, f: &Flight, target_id: u32, now: i64) -> Packets {
    if ar.pk.as_ref().map_or(false, |p| p.finished) || ar.geometry.id == 201 {
        return vec![];
    }
    let tpl = f.template;
    if matches!(tpl, 1000120 | 1001120) {
        return super::specials::chain_bounce(ar, id, f, target_id, now);
    }
    if matches!(tpl, 1000106 | 1000125 | 1000131) {
        return super::specials::bio_poison(ar, id, target_id, now, 10001062);
    }
    if matches!(tpl, 1000043 | 1000064 | 1000073) {
        if !ar.a(target_id).alive() {
            return vec![];
        }
        let b = match tpl {
            1000043 => 244,
            1000064 => 50307,
            _ => 101503,
        };
        let packets = ar.buff(id, b, now, Some(target_id), None, None, true);
        if b == 244
            && ar.has_buff(target_id, 244, now)
            && ar.a(target_id).buff_sources.get(&244).copied() == Some(id)
        {
            let ver = ar
                .a(target_id)
                .buff_versions
                .get(&244)
                .copied()
                .unwrap_or(0);
            let gen = ar.a(id).generation;
            let tgen = ar.a(target_id).generation;
            ar.q(
                id,
                now + 2000,
                Kind::Custom(
                    "pve_poison_tick".into(),
                    json!([target_id, ver, gen, 20, tgen]),
                ),
            );
        }
        return packets;
    }
    if matches!(tpl, 1000016 | 50337) {
        return ar.b(id, 3, now, Some(target_id));
    }
    if !matches!(tpl, 1000018 | 1000004 | 1000030 | 1000038) {
        return vec![];
    }
    let mut packets = if tpl == 1000038 {
        ar.b(id, 222, now, Some(target_id))
    } else {
        vec![]
    };
    let radius = match tpl {
        1000004 => 144.0,
        1000018 => 72.0,
        1000030 => 216.0,
        _ => 24.0,
    };
    let pos = ar.a(target_id).position_at(now);
    for other in targets(ar, id, pos, radius, now, &[target_id]) {
        if matches!(tpl, 1000004 | 1000030) && ar.projectile_blocked(id, other, now) {
            continue;
        }
        let mut opt = Dmg::to(other);
        opt.school = f.school;
        opt.basic = true;
        opt.source_generation = Some(f.source_generation);
        packets.extend(ar.damage(id, f.raw, now, opt).0);
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return packets;
        }
        if tpl == 1000038 {
            packets.extend(ar.b(id, 222, now, Some(other)));
        }
    }
    packets
}

pub fn poison_tick(ar: &mut Arena, id: u32, now: i64, data: &Value) -> Packets {
    let Some(arr) = data.as_array() else {
        return vec![];
    };
    let (Some(tid), Some(ver), Some(gen), Some(rem), Some(tgen)) = (
        arr.first().and_then(|v| v.as_u64()).map(|v| v as u32),
        arr.get(1).and_then(|v| v.as_i64()),
        arr.get(2).and_then(|v| v.as_u64()).map(|v| v as u32),
        arr.get(3).and_then(|v| v.as_i64()),
        arr.get(4).and_then(|v| v.as_u64()).map(|v| v as u32),
    ) else {
        return vec![];
    };
    if ar.pk.as_ref().map_or(false, |p| p.finished) {
        return vec![];
    }
    let ok = ar.actors.get(&tid).map_or(false, |t| {
        t.alive()
            && t.generation == tgen
            && t.buff_versions.get(&244).copied() == Some(ver)
            && t.buff_sources.get(&244).copied() == Some(id)
            && (ar.has_buff(tid, 244, now) || rem == 1)
    });
    if !ok {
        return vec![];
    }
    let mut opt = Dmg::to(tid);
    opt.school = School::True;
    opt.periodic = true;
    opt.source_generation = Some(gen);
    let packets = ar.damage(id, d(30), now, opt).0;
    if rem > 1 && !ar.pk.as_ref().map_or(false, |p| p.finished) {
        ar.q(
            id,
            now + 2000,
            Kind::Custom(
                "pve_poison_tick".into(),
                json!([tid, ver, gen, rem - 1, tgen]),
            ),
        );
    }
    packets
}

pub fn lob(ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Packets {
    let span = (f.finish - f.begin).max(1) as f64;
    let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
    let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
    if rect_contact(start, end, &ar.water_rects(now), 0.0).is_some() {
        return vec![expired(f.id)];
    }
    if now < f.finish {
        f.previous = now;
        ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
        return vec![];
    }
    let mut packets = vec![blown(f.id)];
    let nuclear = matches!(f.template, 1000065 | 1000069);
    let radius = if nuclear { 144.0 } else { 108.0 };
    let energy_ap = f
        .context
        .get("energy_ap")
        .and_then(|v| v.as_str())
        .map(dl)
        .unwrap_or(Dec::ZERO);
    for tid in targets(ar, id, f.end, radius, now, &[]) {
        if f.template == 1000010 && ar.projectile_blocked(id, tid, now) {
            continue;
        }
        let raw = if f.template == 1000065 {
            d(200) + energy_ap
        } else if nuclear {
            d(1000) + ar.a(tid).max_hp * dl(".1")
        } else {
            f.raw
        };
        let mut opt = Dmg::to(tid);
        opt.school = if nuclear {
            School::Energy
        } else {
            School::Physical
        };
        opt.basic = true;
        opt.source_generation = Some(f.source_generation);
        packets.extend(ar.damage(id, raw, now, opt).0);
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return packets;
        }
        if f.template == 1000010 && ar.a(tid).alive() {
            packets.extend(ar.buff(id, 20001, now, Some(tid), Some(3000), None, false));
        }
    }
    if nuclear && !ar.pk.as_ref().map_or(false, |p| p.finished) {
        let (zid, pkt) = ar.add_object(id, 50303, f.end);
        packets.push(pkt);
        let dur = if f.template == 1000065 { 3000 } else { 5000 };
        let mut zone = json!({
            "id": zid,
            "x": f.end.0,
            "y": f.end.1,
            "end": now + dur,
            "generation": f.source_generation,
            "next_tick_at": now + 1000,
        });
        if f.template == 1000065 {
            zone["energy_raw"] = json!((d(80) + energy_ap * dl(".75")).to_string());
        }
        packets.extend(radiation(ar, id, zone, now));
    }
    packets
}

pub fn radiation(ar: &mut Arena, id: u32, mut zone: Value, now: i64) -> Packets {
    let zid = zone.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    if ar.pk.as_ref().map_or(false, |p| p.finished) {
        return vec![removed(zid)];
    }
    let pos = (
        zone.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
        zone.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0),
    );
    let end = zone.get("end").and_then(|v| v.as_i64()).unwrap_or(now);
    let gen = zone.get("generation").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let next_tick = zone
        .get("next_tick_at")
        .and_then(|v| v.as_i64())
        .unwrap_or(now);
    let tick = now >= next_tick;
    let energy_raw = zone.get("energy_raw").and_then(|v| v.as_str()).map(dl);
    let mut packets = Vec::new();
    for tid in targets(ar, id, pos, 144.0, now, &[]) {
        if now < end {
            packets.extend(ar.buff(
                id,
                50311,
                now,
                Some(tid),
                Some((end - now).min(100)),
                None,
                true,
            ));
        }
        if !tick {
            continue;
        }
        let last_hit = ar
            .a(id)
            .st::<PveNpcState>()
            .radiation_hits
            .get(&tid)
            .copied()
            .unwrap_or(-1000);
        if last_hit + 1000 > now {
            continue;
        }
        ar.am(id)
            .st_mut::<PveNpcState>()
            .radiation_hits
            .insert(tid, now);
        let raw = energy_raw.unwrap_or_else(|| ar.a(tid).max_hp * dl(".06"));
        let mut opt = Dmg::to(tid);
        opt.school = if energy_raw.is_some() {
            School::Energy
        } else {
            School::Physical
        };
        opt.periodic = true;
        opt.source_generation = Some(gen);
        packets.extend(ar.damage(id, raw, now, opt).0);
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return packets;
        }
    }
    if tick {
        zone["next_tick_at"] = json!(now + 1000);
    }
    if now >= end {
        packets.push(expired(zid));
    } else {
        ar.q(
            id,
            (now + 100).min(end),
            Kind::Custom("pve_radiation".into(), zone),
        );
    }
    packets
}
