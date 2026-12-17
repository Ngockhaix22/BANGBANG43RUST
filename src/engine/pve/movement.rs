//! Port of `d:\BANGBANG\server\pve_movement.py`: flying 24px grid stepping with ally spacing.

use super::super::arena::Arena;
use super::super::geometry::{dist, pyround, P};
use super::super::protocol::{stop_move, Packets, Scene, W};

// Exact Sixcube `DIRECTIONS` from `battle_runtime.py:248` (index 0 = NW, 1 = N, 2 = NE, 3 = E, 4 = SE, 5 = S, 6 = SW, 7 = W).
const DIRS: [(f64, f64); 8] = [
    (-1.0, -1.0),
    (0.0, -1.0),
    (1.0, -1.0),
    (1.0, 0.0),
    (1.0, 1.0),
    (0.0, 1.0),
    (-1.0, 1.0),
    (-1.0, 0.0),
];

/// Stops an active PvE NPC movement cleanly so the client halts at the exact server position.
pub fn stop_npc(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let cur = {
        let a = ar.a(id);
        if a.motion.is_none() {
            return vec![];
        }
        a.position_at(now)
    };
    let a = ar.am(id);
    a.position = cur;
    a.motion = None;
    a.st_mut::<super::npc::PveNpcState>().last_move_dir = None;
    vec![stop_move(ar.scene_id, id, cur)]
}

/// One native 24px air step for flying PvE NPCs (`pve_movement.flight_move`).
pub fn flight_move(ar: &mut Arena, id: u32, goal: P, now: i64) -> Packets {
    if ar.pk.as_ref().map_or(false, |p| p.finished) {
        return vec![];
    }
    let a = ar.a(id);
    if !a.alive()
        || ar.in_stasis(id)
        || !a.info.flag("pve_flying")
        || a.info.flag("pve_stationary")
        || ar.blocked(id, "move", now)
        || a.motion.map_or(false, |m| m.3 > now)
    {
        return vec![];
    }
    let speed = ar.speed(id, now);
    if speed <= 0 || !goal.0.is_finite() || !goal.1.is_finite() {
        return vec![];
    }
    let pos = a.position_at(now);
    let camp = a.camp;
    let clamped_goal = ar.geometry.clamp_tank_position(goal);
    let cur_dist = dist(pos, clamped_goal);
    if cur_dist <= 12.0 {
        return vec![];
    }
    let friends: Vec<P> = ar
        .actors
        .values()
        .filter(|other| {
            other.id != id
                && other.alive()
                && other.camp == camp
                && !other.info.flag("map_object")
                && dist(pos, other.position_at(now)) < 240.0
        })
        .map(|other| other.position_at(now))
        .collect();

    let mut best: Option<(f64, u8, P)> = None;
    for (dir, &(dx, dy)) in DIRS.iter().enumerate() {
        let end = (pos.0 + 24.0 * dx, pos.1 + 24.0 * dy);
        let d_end = dist(end, clamped_goal);
        if ar.geometry.clamp_tank_position(end) != end || d_end >= cur_dist {
            continue;
        }
        if friends
            .iter()
            .any(|&p| dist(end, p) < (dist(pos, p) - 1.0).min(64.0))
        {
            continue;
        }
        if best.map_or(true, |(bd, bdir, _)| {
            d_end < bd || (d_end == bd && (dir as u8) < bdir)
        }) {
            best = Some((d_end, dir as u8, end));
        }
    }
    let Some((_, direction, end)) = best else {
        return vec![];
    };
    let dur = pyround(dist(pos, end) * 1000.0 / speed as f64).max(1);
    let a = ar.am(id);
    a.position = end;
    a.motion = Some((pos, end, now, now + dur));
    a.motion_kind = 0;
    let mv = W::default()
        .u32(id)
        .i16(pyround(pos.0) as i16)
        .i16(pyround(pos.1) as i16)
        .i16(speed as i16)
        .u8(direction)
        .u8(0)
        .done();
    vec![Scene {
        moves: vec![mv],
        ..Default::default()
    }
    .packet()]
}

/// Port of `pve_movement.move` for ground NPCs: share the cached A* route and
/// native 24px walk with `bot_ai.walk` so ally avoidance persists across ticks.
pub fn ground_move(ar: &mut Arena, id: u32, goal: P, now: i64) -> Packets {
    if ar.pk.as_ref().map_or(false, |p| p.finished)
        || !ar.a(id).alive()
        || ar.in_stasis(id)
        || ar.a(id).info.flag("pve_stationary")
        || ar.blocked(id, "move", now)
        || !goal.0.is_finite()
        || !goal.1.is_finite()
    {
        return vec![];
    }
    if ar.bots.brains.get(&id).and_then(|b| b.pve_last_walk_at) == Some(now) {
        return vec![];
    }
    let generation = ar.a(id).generation;
    let ready = !ar.a(id).motion.map_or(false, |m| m.3 > now);
    let trap_goal_changed = ar.a(id).info.flag("pve_trap")
        && ready
        && ar.bots.brains.get(&id).and_then(|b| b.pve_path_goal) != Some(goal);
    let b = ar
        .bots
        .brains
        .entry(id)
        .or_insert_with(|| super::super::bot::Brain {
            generation,
            ..Default::default()
        });
    if b.generation != generation {
        *b = super::super::bot::Brain {
            generation,
            ..Default::default()
        };
    }
    b.pve_last_walk_at = Some(now);
    if b.pve_patrolling && ready && b.pve_path_goal != Some(goal) {
        b.path.clear();
        b.repath_at = 0;
    }
    b.goal = Some(goal);
    if b.pve_patrolling && ready {
        b.pve_path_goal = Some(goal);
    }
    super::super::bot::walk_pve(ar, id, goal, now, trap_goal_changed)
}

pub fn set_ground_goal(ar: &mut Arena, id: u32, goal: P, patrolling: bool) {
    let generation = ar.a(id).generation;
    let b = ar
        .bots
        .brains
        .entry(id)
        .or_insert_with(|| super::super::bot::Brain {
            generation,
            ..Default::default()
        });
    if b.generation != generation {
        *b = super::super::bot::Brain {
            generation,
            ..Default::default()
        };
    }
    b.pve_patrolling = patrolling;
    b.goal = Some(goal);
    if !patrolling {
        // pve_movement.move drops this marker on every combat-controlled tick.
        // The next ready patrol tick must compare its waypoint with the last
        // actually used patrol path, rather than a goal chosen mid-motion.
        b.pve_path_goal = None;
    }
}
