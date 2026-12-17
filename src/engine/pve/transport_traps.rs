//! Port of `d:\BANGBANG\server\pve_transport_traps.py`: Chapter 5 & Maze (31601) pull emitters.

use super::super::arena::{Arena, Flight, Kind};
use super::super::data::{skill, RowExt};
use super::super::geometry::{circle_contact, dist, point_at, pyround, rect_contact, Rect, P};
use super::super::map_objects::MapObjectState;
use super::super::modes::map_mechanics::PortalState;
use super::super::protocol::{blown, expired, stop_move, Packets, Scene, W};
use super::npc::PveNpcState;
use serde_json::{json, Value};
use std::collections::HashMap;

pub const RANGE: f64 = 600.0;
pub const GLOBAL_COOLDOWN: i64 = 3000;

type RectKey = (u64, u64, u64, u64);

fn rect_key(r: Rect) -> RectKey {
    (r.0.to_bits(), r.1.to_bits(), r.2.to_bits(), r.3.to_bits())
}

fn subtract_rects(base: &[Rect], remove: &[Rect]) -> Vec<Rect> {
    let mut counts: HashMap<RectKey, usize> = HashMap::new();
    for &r in remove {
        *counts.entry(rect_key(r)).or_insert(0) += 1;
    }
    let mut out = Vec::with_capacity(base.len());
    for &r in base {
        let k = rect_key(r);
        if let Some(c) = counts.get_mut(&k) {
            if *c > 0 {
                *c -= 1;
                continue;
            }
        }
        out.push(r);
    }
    out
}

pub fn source_spec(map_id: i64, point: i64) -> Option<(i64, P, (f64, f64))> {
    let (tpl, pos) = match (map_id, point) {
        (501, 6) => (519, (1740.0, 1572.0)),
        (501, 8) => (519, (1740.0, 2052.0)),
        (501, 16) => (520, (996.0, 1188.0)),
        (502, 54) => (520, (804.0, 1476.0)),
        (502, 36) => (519, (1572.0, 900.0)),
        (502, 38) => (518, (2052.0, 516.0)),
        (502, 68) => (520, (420.0, 2052.0)),
        (503, 8) => (520, (900.0, 1764.0)),
        (503, 20) => (517, (1668.0, 1356.0)),
        (503, 38) => (519, (1500.0, 900.0)),
        (503, 40) => (520, (1380.0, 324.0)),
        (31601, 711) => (3160116, (843.0, 430.0)),
        (31601, 712) => (3160113, (442.0, 650.0)),
        (31601, 713) => (3160115, (1356.0, 765.0)),
        _ => return None,
    };
    let dir = match tpl {
        517 | 3160113 => (0.0, -1.0),
        518 => (0.0, 1.0),
        519 | 3160115 => (-1.0, 0.0),
        520 | 3160116 => (1.0, 0.0),
        _ => return None,
    };
    Some((tpl, pos, dir))
}

fn transit_decor(map_id: i64, point: i64) -> &'static [(u32, i64, Rect)] {
    match (map_id, point) {
        (503, 8) => &[(140, 5002, (936.0, 1728.0, 960.0, 1752.0))],
        (503, 38) => &[
            (158, 5002, (1440.0, 912.0, 1464.0, 936.0)),
            (161, 5001, (1392.0, 864.0, 1416.0, 888.0)),
            (162, 5001, (1320.0, 864.0, 1344.0, 888.0)),
            (163, 5001, (1248.0, 864.0, 1272.0, 888.0)),
            (164, 5001, (1176.0, 864.0, 1200.0, 888.0)),
            (165, 5001, (1104.0, 864.0, 1128.0, 888.0)),
        ],
        (503, 40) => &[
            (241, 5001, (1776.0, 336.0, 1800.0, 360.0)),
            (243, 5001, (1704.0, 336.0, 1728.0, 360.0)),
            (244, 5001, (1632.0, 336.0, 1656.0, 360.0)),
            (245, 5001, (1560.0, 336.0, 1584.0, 360.0)),
            (246, 5001, (1488.0, 336.0, 1512.0, 360.0)),
        ],
        _ => &[],
    }
}

pub fn landing_override(map_id: i64, point: i64, origin: P) -> P {
    if map_id == 31601 && point == 712 {
        (442.0, 636.0)
    } else {
        origin
    }
}

pub fn outside_corridor(pos: P, origin: P, dir: (f64, f64)) -> bool {
    let dx = pos.0 - origin.0;
    let dy = pos.1 - origin.1;
    let along = dx * dir.0 + dy * dir.1;
    let across = (dx * dir.1 - dy * dir.0).abs();
    along < 0.0 || along > RANGE + 36.0 || across > 36.0
}

/// Only the first contiguous static terrain wall span on the exact authored bearing.
fn housing_rects(ar: &Arena, origin: P, dir: (f64, f64)) -> Vec<Rect> {
    let terrain = ar.geometry.base_terrain_walls();
    let horizontal = dir.0 != 0.0;
    let sign = if horizontal { dir.0 } else { dir.1 };
    let mut intervals: Vec<(f64, f64, Rect)> = Vec::new();
    for r in terrain {
        let (o_low, o_high, o_val) = if horizontal {
            (r.1, r.3, origin.1)
        } else {
            (r.0, r.2, origin.0)
        };
        if !(o_low <= o_val && o_val <= o_high) {
            continue;
        }
        let (a, b) = if horizontal {
            ((r.0 - origin.0) * sign, (r.2 - origin.0) * sign)
        } else {
            ((r.1 - origin.1) * sign, (r.3 - origin.1) * sign)
        };
        let (low, high) = (a.min(b), a.max(b));
        if high > 0.0 && low <= RANGE {
            intervals.push((low.max(0.0), high, r));
        }
    }
    intervals.sort_by(|x, y| x.0.total_cmp(&y.0).then_with(|| x.1.total_cmp(&y.1)));
    let Some(&(begin, mut end, _)) = intervals.first() else {
        return vec![];
    };
    if !(begin > 0.0 && begin <= 96.0) {
        return vec![];
    }
    let mut allowed = Vec::new();
    for (low, high, r) in intervals {
        if low > end {
            break;
        }
        end = end.max(high);
        allowed.push(r);
    }
    if end - begin > 480.0 {
        return vec![];
    }
    allowed
}

fn blockers(ar: &Arena, origin: P, dir: (f64, f64)) -> Vec<Rect> {
    let housing = housing_rects(ar, origin, dir);
    subtract_rects(&ar.geometry.movement_walls, &housing)
}

fn transit_objects(ar: &Arena, map_id: i64, point: i64) -> Vec<Rect> {
    let mut skip = Vec::new();
    for &(instance, template, rect) in transit_decor(map_id, point) {
        let obj_id = (3_u32 << 26) | instance;
        let center = ((rect.0 + rect.2) / 2.0, (rect.1 + rect.3) / 2.0);
        let Some(obj) = ar.actors.get(&obj_id) else {
            continue;
        };
        if !obj.alive()
            || !obj.info.flag("map_object")
            || obj.info.int("npc_template") != template
            || obj.map_rect != Some(rect)
            || obj.position != center
        {
            continue;
        }
        let st = obj.st::<MapObjectState>();
        if st.pve_gate || st.pve_bomb_only {
            continue;
        }
        skip.push(rect);
    }
    subtract_rects(ar.geometry.current_walk_objects(), &skip)
}

fn is_emitter_latched(ar: &Arena, target_id: u32, emitter_id: u32, emitter_gen: u32) -> bool {
    let target = ar.a(target_id);
    if target.info.int("pve_transport_gen") != target.generation as i64 {
        return false;
    }
    let Some(map) = target
        .info
        .extra
        .get("pve_transport_latches")
        .and_then(Value::as_object)
    else {
        return false;
    };
    let Some(entry) = map.get(&emitter_id.to_string()).and_then(Value::as_object) else {
        return false;
    };
    entry.get("gen").and_then(Value::as_u64) == Some(emitter_gen as u64)
}

fn latch_emitter(ar: &mut Arena, target_id: u32, emitter_id: u32, emitter_gen: u32, now: i64) {
    let t = ar.am(target_id);
    let tgen = t.generation as i64;
    if t.info.int("pve_transport_gen") != tgen {
        t.info.extra.insert("pve_transport_gen".into(), json!(tgen));
        t.info
            .extra
            .insert("pve_transport_latches".into(), json!({}));
    }
    let map = t
        .info
        .extra
        .entry("pve_transport_latches")
        .or_insert_with(|| json!({}));
    if let Some(obj) = map.as_object_mut() {
        obj.insert(
            emitter_id.to_string(),
            json!({ "gen": emitter_gen, "hit_at": now }),
        );
    }
}

fn release_latch(
    ar: &mut Arena,
    emitter_id: u32,
    target_id: u32,
    origin: P,
    dir: (f64, f64),
    now: i64,
) {
    let emitter_gen = ar.a(emitter_id).generation;
    let should_remove = {
        let t = ar.a(target_id);
        if t.info.int("pve_transport_gen") != t.generation as i64 {
            false
        } else if let Some(entry) = t
            .info
            .extra
            .get("pve_transport_latches")
            .and_then(Value::as_object)
            .and_then(|m| m.get(&emitter_id.to_string()))
            .and_then(Value::as_object)
        {
            let entry_gen = entry.get("gen").and_then(Value::as_u64).unwrap_or(0) as u32;
            let hit_at = entry.get("hit_at").and_then(Value::as_i64).unwrap_or(0);
            if entry_gen != emitter_gen {
                true
            } else if let Some((m_start, m_end, m_begin, _)) = t.motion {
                t.motion_kind == 0
                    && m_begin > hit_at
                    && m_start != m_end
                    && outside_corridor(t.position_at(now), origin, dir)
            } else {
                false
            }
        } else {
            false
        }
    };
    if should_remove {
        if let Some(obj) = ar
            .am(target_id)
            .info
            .extra
            .get_mut("pve_transport_latches")
            .and_then(Value::as_object_mut)
        {
            obj.remove(&emitter_id.to_string());
        }
    }
}

/// Port of `pve_transport_traps.py::tick_emitter`: periodically fires pull beams
/// from Chapter 5 (`517..=520`) and Maze (`3160113/3160115/3160116`) emitters.
pub fn tick_emitter(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let point = ar.a(id).info.int("point");
    let Some((tpl, origin, dir)) = source_spec(ar.geometry.id, point) else {
        return vec![];
    };
    if !ar.a(id).alive()
        || !ar.a(id).info.flag("pve_npc")
        || ar.a(id).info.int("npc_template") != tpl
        || ar.a(id).spawn != origin
    {
        return vec![];
    }
    let targets: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| a.alive() && !a.info.npc())
        .map(|a| a.id)
        .collect();
    for tid in targets {
        release_latch(ar, id, tid, origin, dir, now);
    }
    let interval = ar.a(id).stat_i("iFireInterv").max(500);
    let next_at = ar.a(id).st::<PveNpcState>().turret_next_shot_at;
    if next_at == 0 {
        ar.am(id).st_mut::<PveNpcState>().turret_next_shot_at = now + interval;
        return vec![];
    }
    if now < next_at {
        return vec![];
    }
    ar.am(id).st_mut::<PveNpcState>().turret_next_shot_at = now + interval;
    if ar.blocked(id, "attack", now) || ar.skill_sealed(id, 0, now) {
        return vec![];
    }
    let dest = (origin.0 + dir.0 * RANGE, origin.1 + dir.1 * RANGE);
    shot(ar, id, dest, now)
}

pub fn shot(ar: &mut Arena, id: u32, dest: P, now: i64) -> Packets {
    let point = ar.a(id).info.int("point");
    let Some((_, origin, dir)) = source_spec(ar.geometry.id, point) else {
        return vec![];
    };
    if ar.blocked(id, "attack", now) || ar.skill_sealed(id, 0, now) {
        return vec![];
    }
    let end = (origin.0 + dir.0 * RANGE, origin.1 + dir.1 * RANGE);
    if dest != end {
        return vec![];
    }
    let sk = ar.a(id).st::<PveNpcState>().shot_skill;
    let Some(row) = skill(sk) else { return vec![] };
    let fly_range = row.i("iFlyRange").max(1) as f64;
    let life = row.i("iLifeTime").max(1) as f64;
    let speed = pyround(fly_range * 1000.0 / life).max(1);
    let duration = pyround(RANGE * 1000.0 / speed as f64).max(1);
    let ident = ar.new_id(2);
    let gen = ar.a(id).generation;
    let my_camp = ar.a(id).camp;
    let gens: serde_json::Map<String, Value> = ar
        .actors
        .values()
        .filter(|a| a.alive() && !a.info.npc() && a.camp != my_camp)
        .map(|a| (a.id.to_string(), json!(a.generation)))
        .collect();
    let mut f = Flight::blank(id, gen);
    f.id = ident;
    f.template = sk;
    f.start = origin;
    f.end = end;
    f.begin = now;
    f.previous = now;
    f.finish = now + duration;
    f.speed = speed;
    f.context = json!({
        "pve_transport": true,
        "generations": gens,
    });
    ar.q(id, now + duration.min(20), Kind::Flight(Box::new(f)));
    let fire = W::default()
        .u32(ident)
        .u32(id)
        .i16(pyround(origin.0) as i16)
        .i16(pyround(origin.1) as i16)
        .i16(pyround(end.0) as i16)
        .i16(pyround(end.1) as i16)
        .i16(speed as i16)
        .u32(sk as u32)
        .done();
    vec![Scene {
        fires: vec![fire],
        ..Default::default()
    }
    .packet()]
}

fn find_landing(
    ar: &Arena,
    actor_id: u32,
    target_id: u32,
    point: i64,
    origin: P,
    now: i64,
) -> Option<P> {
    let dest = landing_override(ar.geometry.id, point, origin);
    let water = ar.water_rects(now);
    if ar.geometry.clamp_tank_position(dest) != dest
        || !ar.geometry.in_playable_region(dest)
        || !ar.geometry.can_walk_to(dest)
        || ar
            .geometry
            .wall_contact(dest, dest, 35.999, &[], false)
            .is_some()
        || rect_contact(dest, dest, &water, 35.999).is_some()
    {
        return None;
    }
    let crowded = ar.actors.values().any(|a| {
        a.id != target_id
            && a.id != actor_id
            && a.alive()
            && !a.info.flag("map_object")
            && !ar.is_untargetable(a.id)
            && dist(a.position_at(now), dest) < 72.0
    });
    if crowded {
        return None;
    }
    for (dx, dy) in [(24.0, 0.0), (-24.0, 0.0), (0.0, 24.0), (0.0, -24.0)] {
        let step = (dest.0 + dx, dest.1 + dy);
        if ar.geometry.can_walk_to(step)
            && ar
                .geometry
                .wall_contact(dest, step, 35.999, &[], false)
                .is_none()
            && rect_contact(dest, step, &water, 35.999).is_none()
        {
            return Some(dest);
        }
    }
    None
}

pub fn flight_step(ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Packets {
    let point = ar.a(id).info.int("point");
    let map_id = ar.geometry.id;
    let Some((_, origin, dir)) = source_spec(map_id, point) else {
        return vec![expired(f.id)];
    };
    let emitter_gen = ar.a(id).generation;
    if emitter_gen != f.source_generation || f.start != origin {
        return vec![expired(f.id)];
    }
    let span = (f.finish - f.begin).max(1) as f64;
    let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
    let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
    let water = ar.water_rects(now);
    let block_rects = blockers(ar, origin, dir);
    let wall = [
        rect_contact(start, end, &block_rects, 0.0),
        rect_contact(start, end, &water, 0.0),
    ]
    .into_iter()
    .flatten()
    .reduce(f64::min);
    let my_camp = ar.a(id).camp;
    let gens = f.context.get("generations").and_then(|v| v.as_object());
    let mut best: Option<(f64, u32)> = None;
    for t in ar.actors.values() {
        if !t.alive() || t.info.npc() || t.camp == my_camp || ar.is_untargetable(t.id) {
            continue;
        }
        let expected_gen = gens
            .and_then(|m| m.get(&t.id.to_string()))
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);
        if expected_gen != Some(t.generation) || outside_corridor(t.position_at(now), origin, dir) {
            continue;
        }
        if let Some(h) = circle_contact(
            start,
            end,
            t.position_at(f.previous),
            t.position_at(now),
            36.0,
        ) {
            if wall.map_or(true, |w| h < w)
                && best.map_or(true, |(bh, bid)| h < bh || (h == bh && t.id < bid))
            {
                best = Some((h, t.id));
            }
        }
    }
    if let Some((_, tid)) = best {
        if ar.projectile_blocked(id, tid, now) {
            return vec![expired(f.id)];
        }
        let mut packets = Vec::new();
        let safe_until = ar.a(tid).info.int("pve_transport_safe_until");
        let latched = is_emitter_latched(ar, tid, id, emitter_gen);
        if now >= safe_until
            && !latched
            && PortalState::eligible(ar, tid, now)
            && !ar.cc_immune(tid, now, false)
        {
            if let Some(dest) = find_landing(ar, id, tid, point, origin, now) {
                let target_pos = ar.a(tid).position_at(now);
                let transit_objs = transit_objects(ar, map_id, point);
                let path_clear = dest != target_pos
                    && !outside_corridor(target_pos, origin, dir)
                    && rect_contact(target_pos, dest, &block_rects, 0.0).is_none()
                    && rect_contact(target_pos, dest, &transit_objs, 35.999).is_none()
                    && rect_contact(target_pos, dest, &water, 35.999).is_none();
                if path_clear {
                    let t = ar.am(tid);
                    t.position = dest;
                    t.motion = None;
                    t.motion_kind = 0;
                    t.info.extra.insert(
                        "pve_transport_safe_until".into(),
                        json!(now + GLOBAL_COOLDOWN),
                    );
                    latch_emitter(ar, tid, id, emitter_gen, now);
                    if let Some(brain) = ar.bots.brains.get_mut(&tid) {
                        brain.path.clear();
                        brain.repath_at = 0;
                    }
                    packets.push(stop_move(ar.scene_id, tid, dest));
                }
            }
        }
        packets.push(blown(f.id));
        return packets;
    }
    if wall.is_some() || now >= f.finish {
        return vec![expired(f.id)];
    }
    f.previous = now;
    ar.q(id, (now + 20).min(f.finish), Kind::Flight(Box::new(f)));
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_sources_and_landing_override() {
        assert!(source_spec(501, 6).is_some());
        assert!(source_spec(31601, 712).is_some());
        assert_eq!(landing_override(31601, 712, (442.0, 650.0)), (442.0, 636.0));
        assert_eq!(landing_override(501, 6, (1740.0, 1572.0)), (1740.0, 1572.0));
    }
}
