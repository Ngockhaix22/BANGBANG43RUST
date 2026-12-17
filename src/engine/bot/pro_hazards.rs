//! Exact port of `d:\BANGBANG\server\bot_pro_hazards.py`:
//! coarse PRO movement around published visible S1556 warnings (Chu Du `388311`).

use super::super::arena::{Arena, DIRECTIONS};
use super::super::geometry::{dist, pyround, P};
use super::super::modes::death::{DeathState, RoundPhase, RADIUS as DEATH_RADIUS};
use super::policy::is_elite;
use std::collections::{HashMap, HashSet};

pub const MIN_AGE: i64 = 180;
pub const MAX_AGE: i64 = 1000;
pub const SENSOR_RADIUS: f64 = 600.0;

pub fn public_warning_radius(template: u32) -> Option<f64> {
    match template {
        388311 => Some(120.0),
        _ => None,
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct HazardObs {
    pub id: u32,
    pub template: u32,
    pub pos: P,
    pub camp: u8,
    pub body: String,
    pub generation: u32,
    pub observed_at: i64,
}

fn enabled(ar: &Arena, id: u32) -> bool {
    let a = ar.a(id);
    let brain_gen = ar.bots.brains.get(&id).map(|b| b.generation);
    a.alive() && brain_gen == Some(a.generation) && !a.info.npc() && is_elite(ar, id)
}

fn hex_to_bytes(hex: &str) -> Option<Vec<u8>> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let hi = (bytes[i] as char).to_digit(16)?;
        let lo = (bytes[i + 1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

/// Parse a raw S1556 object body (`<IIhhiBiIiH` = 31 bytes + 13 * count).
pub fn parse_warning_object(ident: u32, raw: &[u8]) -> Option<(u32, u32, P, u8)> {
    if raw.len() < 31 {
        return None;
    }
    let key = u32::from_le_bytes(raw[0..4].try_into().ok()?);
    let template = u32::from_le_bytes(raw[4..8].try_into().ok()?);
    let x = i16::from_le_bytes(raw[8..10].try_into().ok()?) as f64;
    let y = i16::from_le_bytes(raw[10..12].try_into().ok()?) as f64;
    let camp = raw[16];
    let count = u16::from_le_bytes(raw[29..31].try_into().ok()?) as usize;
    if key != ident
        || (key >> 26) != 4
        || public_warning_radius(template).is_none()
        || !matches!(camp, 1 | 2)
        || raw.len() != 31 + 13 * count
    {
        return None;
    }
    Some((key, template, (x, y), camp))
}

/// Exact port of `bot_pro_hazards.observe(arena, actor, brain, now)`.
pub fn observe(ar: &mut Arena, id: u32, now: i64) {
    let has_old = ar
        .bots
        .brains
        .get(&id)
        .map_or(false, |b| !b.elite_hazards.is_empty());
    if ar.objects.is_empty() && !has_old {
        return;
    }
    if !enabled(ar, id) {
        return;
    }
    let a_gen = ar.a(id).generation;
    let a_camp = ar.a(id).camp;
    let pos = ar.a(id).position_at(now);
    let previous: HashMap<u32, HazardObs> = ar
        .bots
        .brains
        .get(&id)
        .map(|b| {
            b.elite_hazards
                .iter()
                .filter(|s| s.generation == a_gen)
                .map(|s| (s.id, s.clone()))
                .collect()
        })
        .unwrap_or_default();
    let prev_order: Vec<u32> = ar
        .bots
        .brains
        .get(&id)
        .map(|b| {
            b.elite_hazards
                .iter()
                .filter(|s| s.generation == a_gen)
                .map(|s| s.id)
                .collect()
        })
        .unwrap_or_default();

    let mut rows = Vec::new();
    let mut found = HashSet::new();
    for (&ident, body) in &ar.objects {
        let Some(raw) = hex_to_bytes(body) else {
            continue;
        };
        let Some((key, template, hpos, camp)) = parse_warning_object(ident, &raw) else {
            continue;
        };
        if camp == a_camp
            || dist(pos, hpos) > SENSOR_RADIUS
            || ar
                .geometry
                .wall_contact(pos, hpos, 0.0, &[], false)
                .is_some()
        {
            continue;
        }
        if let Some(prior) = previous.get(&ident) {
            if prior.body == *body {
                rows.push(prior.clone());
                found.insert(ident);
                continue;
            }
        }
        rows.push(HazardObs {
            id: key,
            template,
            pos: hpos,
            camp,
            body: body.clone(),
            generation: a_gen,
            observed_at: now,
        });
        found.insert(ident);
    }
    for ident in prev_order {
        if !found.contains(&ident) {
            if let Some(sample) = previous.get(&ident) {
                let age = now - sample.observed_at;
                if (0..=MAX_AGE).contains(&age) {
                    rows.push(sample.clone());
                    found.insert(ident);
                }
            }
        }
    }
    if let Some(brain) = ar.bots.brains.get_mut(&id) {
        brain.elite_hazards = rows;
    }
}

pub fn mature<'a>(
    hazards: &'a [HazardObs],
    actor_gen: u32,
    actor_camp: u8,
    now: i64,
) -> Vec<&'a HazardObs> {
    hazards
        .iter()
        .filter(|s| {
            s.generation == actor_gen
                && public_warning_radius(s.template).is_some()
                && matches!(s.camp, 1 | 2)
                && s.camp != actor_camp
                && (MIN_AGE..=MAX_AGE).contains(&(now - s.observed_at))
        })
        .collect()
}

pub fn segment_distance(start: P, end: P, point: P) -> f64 {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let len2 = dx * dx + dy * dy;
    let frac = if len2 > 0.0 {
        (((point.0 - start.0) * dx + (point.1 - start.1) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    dist((start.0 + dx * frac, start.1 + dy * frac), point)
}

fn risk(point: P, hazards: &[&HazardObs]) -> f64 {
    hazards
        .iter()
        .map(|h| {
            (public_warning_radius(h.template).unwrap_or(0.0) + 24.0 - dist(point, h.pos)).max(0.0)
        })
        .sum()
}

fn crosses(start: P, end: P, hazards: &[&HazardObs]) -> bool {
    hazards.iter().any(|h| {
        segment_distance(start, end, h.pos)
            < public_warning_radius(h.template).unwrap_or(0.0) + 24.0
    })
}

/// Exact port of `bot_pro_hazards.evade(arena, actor, brain, now)`.
pub fn evade(ar: &mut Arena, id: u32, now: i64) -> bool {
    let has_hazards = ar
        .bots
        .brains
        .get(&id)
        .map_or(false, |b| !b.elite_hazards.is_empty());
    if !has_hazards || !enabled(ar, id) {
        return false;
    }
    let a = ar.a(id);
    let pk_finished = ar.pk.as_ref().map_or(false, |p| p.finished);
    let intro_until = ar.pk.as_ref().map_or(0, |p| p.intro_until);
    let round_playing = ar
        .modes
        .death
        .as_ref()
        .map_or(true, |d| d.round_phase == RoundPhase::Playing);
    let b = &ar.bots.brains[&id];
    if ar.blocked(id, "move", now)
        || a.kit.bot_has_channel_or_ready(ar, id)
        || b.elite_native_goal
        || b.repair_goal.is_some()
        || b.repair_box.is_some()
        || a.motion.map_or(false, |m| m.3 > now && a.motion_kind != 0)
        || pk_finished
        || !round_playing
        || now < intro_until
    {
        return false;
    }
    let hazards_owned = b.elite_hazards.clone();
    let hazards = mature(&hazards_owned, a.generation, a.camp, now);
    if hazards.is_empty() {
        ar.bots.brains.get_mut(&id).unwrap().elite_hazard_goal = None;
        return false;
    }
    let pos = a.position_at(now);
    if ar.speed(id, now) <= 0 {
        return false;
    }
    let goal = b.goal.unwrap_or(pos);
    let distance = dist(pos, goal);
    let lookahead = if distance > 0.0 {
        let f = (240.0 / distance).min(1.0);
        (pos.0 + (goal.0 - pos.0) * f, pos.1 + (goal.1 - pos.1) * f)
    } else {
        pos
    };
    let stay_risk = risk(pos, &hazards);
    if stay_risk == 0.0 && !crosses(pos, lookahead, &hazards) {
        ar.bots.brains.get_mut(&id).unwrap().elite_hazard_goal = None;
        return false;
    }
    let water = ar.water_rects(now);
    let camp = a.camp;
    let friends: Vec<P> = ar
        .actors
        .values()
        .filter(|ally| {
            ally.id != id
                && ally.camp == camp
                && ally.alive()
                && !ally.info.flag("map_object")
                && !ally.info.flag("cow_object")
                && !ally.info.flag("bomb_cart")
                && !ally.info.flag("totem")
        })
        .map(|ally| ally.position_at(now))
        .collect();
    let safe_zone = if matches!(ar.geometry.id, 30 | 40)
        && ar.modes.death.as_ref().map_or(false, |d| d.collapse_warned)
    {
        Some((DeathState::center(ar.geometry.id), DEATH_RADIUS))
    } else {
        None
    };
    let hold_center = b.elite_hold_center;
    let hold_radius = b.elite_hold_radius;
    let final_push = b.elite_final_push;
    let previous = b.elite_hazard_goal;

    let legal = |point: P| -> bool {
        if ar.geometry.walk_end(pos, point, &water) != point {
            return false;
        }
        if friends
            .iter()
            .any(|&p| segment_distance(pos, point, p) + 0.01 < dist(pos, p).min(64.0))
        {
            return false;
        }
        if let Some((sc, sr)) = safe_zone {
            let (old, new) = (dist(pos, sc), dist(point, sc));
            if new > sr && (old <= sr || new >= old) {
                return false;
            }
        }
        if final_push && hold_radius > 0.0 {
            if let Some(hc) = hold_center {
                let (old, new) = (dist(pos, hc), dist(point, hc));
                if new > hold_radius && (old <= hold_radius || new >= old) {
                    return false;
                }
            }
        }
        if stay_risk == 0.0 && crosses(pos, point, &hazards) {
            return false;
        }
        true
    };

    let chosen = if let Some(prev) = previous {
        if legal(prev) && risk(prev, &hazards) <= (stay_risk - 24.0).max(0.0) {
            Some(prev)
        } else {
            None
        }
    } else {
        None
    };

    let chosen = match chosen {
        Some(c) => c,
        None => {
            let mut points = Vec::with_capacity(25);
            if stay_risk == 0.0 {
                points.push(pos);
            }
            for radius in [96.0, 168.0, 240.0] {
                for &(dx, dy) in &DIRECTIONS[..8] {
                    let length = dx.hypot(dy);
                    points.push((
                        pyround(pos.0 + dx * radius / length) as f64,
                        pyround(pos.1 + dy * radius / length) as f64,
                    ));
                }
            }
            let mut best: Option<(f64, f64, P)> = None;
            for point in points {
                let r = risk(point, &hazards);
                if !legal(point) || (stay_risk > 0.0 && r > (stay_risk - 24.0).max(0.0)) {
                    continue;
                }
                let mut penalty = dist(point, goal) * 0.025;
                if hold_radius > 0.0 {
                    if let Some(hc) = hold_center {
                        penalty += (dist(point, hc) - hold_radius).max(0.0) * 0.35;
                    }
                }
                let cand = (r, dist(pos, point) * 0.05 + penalty, point);
                if best.map_or(true, |old| cand < old) {
                    best = Some(cand);
                }
            }
            let Some((_, _, pt)) = best else {
                return false;
            };
            pt
        }
    };

    let brain = ar.bots.brains.get_mut(&id).unwrap();
    if brain.goal.unwrap_or(pos) != chosen {
        brain.repath_at = 0;
    }
    brain.goal = Some(chosen);
    brain.elite_hazard_goal = Some(chosen);
    true
}

#[cfg(test)]
mod tests {
    use super::super::super::protocol::W;
    use super::*;

    #[test]
    fn parses_valid_chudu_warning_and_rejects_unknown() {
        let ident = (4u32 << 26) | 7;
        let body = W::default()
            .u32(ident)
            .u32(388311)
            .i16(500)
            .i16(600)
            .i32(0)
            .u8(2)
            .i32(0)
            .u32(0)
            .i32(0)
            .u16(0)
            .done();
        let parsed = parse_warning_object(ident, &body).expect("should parse");
        assert_eq!(parsed, (ident, 388311, (500.0, 600.0), 2));
    }
}
