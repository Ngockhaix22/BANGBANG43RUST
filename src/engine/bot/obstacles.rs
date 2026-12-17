//! Port of `d:\BANGBANG\server\bot_obstacles.py`: observed breakable cover at a blocked walk step.

use super::super::arena::Arena;
use super::super::geometry::{dist, rect_contact, Rect, P};
use super::Obs;

/// `_without(arena, rectangles)`: hypothetical geometry for a probe only — a fresh map minus
/// the objects already broken in this arena and minus `rects`.
fn without(ar: &Arena, rects: &[Rect]) -> super::super::geometry::BattleMap {
    let mut g = super::super::geometry::BattleMap::new(ar.geometry.id, ar.geometry.data.clone());
    let mut removed: Vec<Rect> = Vec::new();
    let mut current = ar.geometry.movement_walls.clone();
    for r in &g.movement_walls {
        if let Some(i) = current.iter().position(|x| x == r) {
            current.remove(i);
        } else {
            removed.push(*r);
        }
    }
    let mut key = rects.to_vec();
    key.sort_by(|a, b| a.partial_cmp(b).unwrap());
    removed.extend(key);
    g.remove_objects(&removed);
    g
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RouteBlocker {
    pub id: u32,
    pub generation: u32,
    pub goal: P,
    pub origin: P,
}

/// Detect whether an observed breakable `ordinary_obstacle` blocks the next step toward `waypoint`.
pub fn detect_blockage(
    ar: &Arena,
    actor_id: u32,
    observations: &[Obs],
    waypoint: P,
    goal: P,
    now: i64,
) -> Option<RouteBlocker> {
    let actor = ar.a(actor_id);
    if actor.info.npc() {
        return None;
    }
    let pos = actor.position_at(now);
    let mut observed: Vec<(&Obs, Rect)> = Vec::new();
    for row in observations {
        let Some(target) = ar.actors.get(&row.id) else {
            continue;
        };
        if row.barrier
            && target.alive()
            && target.generation == row.generation
            && target.info.flag("ordinary_obstacle")
            && target.camp != actor.camp
            && dist(pos, row.pos) < 480.0
        {
            if let Some(rect) = target.map_rect {
                observed.push((row, rect));
            }
        }
    }
    if observed.is_empty() {
        return None;
    }
    let cur_d = dist(pos, waypoint);
    let mut steps: Vec<(f64, usize, P)> = super::super::arena::DIRECTIONS[..8]
        .iter()
        .enumerate()
        .map(|(i, &(dx, dy))| {
            let dest = (pos.0 + 24.0 * dx, pos.1 + 24.0 * dy);
            (dist(dest, waypoint), i, dest)
        })
        .collect();
    steps.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.cmp(&b.1))
    });

    for (d_val, _, dest) in steps {
        if d_val >= cur_d {
            continue;
        }
        let blocked: Vec<(&Obs, Rect)> = observed
            .iter()
            .copied()
            .filter(|&(_, rect)| rect_contact(dest, dest, &[rect], 35.999).is_some())
            .collect();
        if blocked.is_empty() {
            continue;
        }
        // Prove that these observed objects, not terrain/water/pickups, block the real step.
        let rects: Vec<Rect> = blocked.iter().map(|(_, r)| *r).collect();
        let water = ar.water_rects(now);
        if without(ar, &rects).walk_end(pos, dest, &water) != dest {
            continue;
        }
        let visible: Vec<&Obs> = blocked
            .iter()
            .filter(|&&(row, rect)| {
                ar.geometry
                    .wall_contact(pos, row.pos, 12.0, &[rect], true)
                    .is_none()
            })
            .map(|&(row, _)| row)
            .collect();
        if visible.is_empty() {
            continue;
        }
        let best = visible.into_iter().min_by(|a, b| {
            dist(pos, a.pos)
                .partial_cmp(&dist(pos, b.pos))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.id.cmp(&b.id))
        })?;
        return Some(RouteBlocker {
            id: best.id,
            generation: best.generation,
            goal,
            origin: pos,
        });
    }
    None
}

/// Validate a queued `RouteBlocker` against the current delayed `seen` observations.
pub fn selected<'a>(
    hint: &mut Option<RouteBlocker>,
    seen: &'a [Obs],
    objective_pos: Option<P>,
    position: Option<P>,
) -> Option<&'a Obs> {
    let h = hint.as_ref()?;
    if objective_pos.map_or(false, |op| dist(h.goal, op) > 96.0)
        || position.map_or(false, |pos| dist(pos, h.origin) > 96.0)
    {
        *hint = None;
        return None;
    }
    let found = seen
        .iter()
        .find(|s| s.id == h.id && s.generation == h.generation && s.barrier);
    if found.is_none() {
        *hint = None;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_clears_when_moved_far_from_origin() {
        let mut hint = Some(RouteBlocker {
            id: 9,
            generation: 1,
            goal: (500.0, 500.0),
            origin: (100.0, 100.0),
        });
        let seen = vec![Obs {
            id: 9,
            generation: 1,
            barrier: true,
            ..Default::default()
        }];
        assert!(selected(&mut hint, &seen, Some((500.0, 500.0)), Some((110.0, 100.0))).is_some());
        assert!(selected(&mut hint, &seen, Some((500.0, 500.0)), Some((250.0, 100.0))).is_none());
        assert!(hint.is_none());
    }
}
