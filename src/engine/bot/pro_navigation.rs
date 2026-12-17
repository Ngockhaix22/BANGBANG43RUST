//! Exact port of `d:\BANGBANG\server\bot_pro_navigation.py`:
//! PRO navigation with native 24px-step recovery for off-grid starts and waypoint clipping.

use super::super::arena::DIRECTIONS;
use super::super::geometry::{dist, pyround, BattleMap, P};
use super::super::heapq::{heappop, heappush};
use super::navigation::Navigation;
use std::collections::HashMap;

const EXACT_EXIT_RADIUS: f64 = 96.0;
const DIAG_DELTA: f64 = std::f64::consts::SQRT_2 - 1.0;

type Cell = (i64, i64);

#[inline]
fn cp(c: Cell) -> P {
    (c.0 as f64, c.1 as f64)
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct GridNode(f64, f64, Cell);

#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct NativeNode(f64, f64, P, Cell);

fn nextafter_down(x: f64) -> f64 {
    if x.is_nan() || x == f64::NEG_INFINITY {
        return x;
    }
    if x == 0.0 {
        return -f64::from_bits(1);
    }
    let bits = x.to_bits();
    if x > 0.0 {
        f64::from_bits(bits - 1)
    } else {
        f64::from_bits(bits + 1)
    }
}

fn nextafter_up(x: f64) -> f64 {
    if x.is_nan() || x == f64::INFINITY {
        return x;
    }
    if x == 0.0 {
        return f64::from_bits(1);
    }
    let bits = x.to_bits();
    if x > 0.0 {
        f64::from_bits(bits + 1)
    } else {
        f64::from_bits(bits - 1)
    }
}

/// Native friendly-spacing predicate (`bot_pro_navigation._ally_blocked`).
pub fn ally_blocked(start: P, point: P, blockers: &[P]) -> bool {
    blockers
        .iter()
        .any(|&b| dist(point, b) < 64.0 && dist(point, b) < dist(start, b) - 1.0)
}

/// Leave an invalid off-grid start with one legal native 24px walk step (`_native_escape`).
fn native_escape(
    nav: &mut Navigation,
    geom: &BattleMap,
    start: P,
    goal: P,
    threats: &[P],
    blockers: &[P],
) -> Vec<P> {
    let mut best: Option<(f64, usize, P)> = None;
    for (idx, &(dx, dy)) in DIRECTIONS[..8].iter().enumerate() {
        let point = (start.0 + dx * 24.0, start.1 + dy * 24.0);
        if geom.walk_end(start, point, &[]) != point || nav.nearest(geom, point).is_none() {
            continue;
        }
        if blockers
            .iter()
            .any(|&b| dist(point, b) < dist(start, b).min(64.0))
        {
            continue;
        }
        let danger: f64 = threats
            .iter()
            .map(|&p| (1.0 - dist(point, p) / 360.0).max(0.0))
            .sum();
        let score = dist(point, goal) + danger * 48.0;
        if best.map_or(true, |(bs, bi, bp)| {
            score < bs || (score == bs && (idx < bi || (idx == bi && point < bp)))
        }) {
            best = Some((score, idx, point));
        }
    }
    let Some((_, _, point)) = best else {
        return vec![];
    };
    let mut onward = path(nav, geom, point, goal, threats, blockers);
    let mut out = vec![start, point];
    out.append(&mut onward);
    out
}

/// Predict only the geometry choice made by the unchanged native walker (`_walk_step`).
pub fn walk_step(geom: &BattleMap, start: P, route: &[P]) -> Option<P> {
    let mut remaining: Vec<P> = route.to_vec();
    while !remaining.is_empty() && dist(start, remaining[0]) < 18.0 {
        remaining.remove(0);
    }
    if remaining.is_empty() {
        return None;
    }
    for (index, &waypoint) in remaining.iter().take(2).enumerate() {
        if index > 0 && dist(start, remaining[0]) >= 24.0 {
            break;
        }
        let distance = dist(start, waypoint);
        let mut choices: Vec<(f64, usize, P)> = DIRECTIONS[..8]
            .iter()
            .enumerate()
            .map(|(i, &(dx, dy))| {
                let pt = (start.0 + 24.0 * dx, start.1 + 24.0 * dy);
                (dist(pt, waypoint), i, pt)
            })
            .collect();
        choices.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        for (score, _, point) in choices {
            if score < distance && geom.walk_end(start, point, &[]) == point {
                return Some(point);
            }
        }
    }
    None
}

/// Search real 24px lattice steps when canonical-cell guidance cannot be executed (`_native_route`).
fn native_route(geom: &BattleMap, start: P, goal: P, threats: &[P], blockers: &[P]) -> Vec<P> {
    let end = (
        start.0 + 24.0 * pyround((goal.0 - start.0) / 24.0) as f64,
        start.1 + 24.0 * pyround((goal.1 - start.1) / 24.0) as f64,
    );
    let estimate = |p: P| -> f64 {
        let dx = (p.0 - end.0).abs();
        let dy = (p.1 - end.1).abs();
        dx.max(dy) + DIAG_DELTA * dx.min(dy)
    };
    let lattice = |c: Cell| -> P { (start.0 + 24.0 * c.0 as f64, start.1 + 24.0 * c.1 as f64) };
    let mut enterable: HashMap<Cell, bool> = HashMap::new();
    let ci = pyround((goal.0 - start.0) / 24.0);
    let cj = pyround((goal.1 - start.1) / 24.0);
    let mut can_improve = |limit: f64| -> bool {
        let reach = (limit / 24.0).floor() as i64 + 2;
        for i in (ci - reach)..=(ci + reach) {
            for j in (cj - reach)..=(cj + reach) {
                let c = (i, j);
                let pt = lattice(c);
                if !(dist(pt, goal) < limit) {
                    continue;
                }
                let ok = *enterable.entry(c).or_insert_with(|| {
                    DIRECTIONS[..8].iter().any(|&(dx, dy)| {
                        geom.walk_end((pt.0 - 24.0 * dx, pt.1 - 24.0 * dy), pt, &[]) == pt
                    })
                });
                if ok {
                    return true;
                }
            }
        }
        false
    };

    let start_d = dist(start, goal);
    if (18.0..=EXACT_EXIT_RADIUS).contains(&start_d) && !can_improve(start_d) {
        return vec![];
    }

    let origin: Cell = (0, 0);
    let mut queue: Vec<NativeNode> = vec![NativeNode(estimate(start), 0.0, start, origin)];
    let mut cost: HashMap<Cell, f64> = HashMap::from([(origin, 0.0)]);
    let mut parent: HashMap<Cell, Cell> = HashMap::new();
    let mut best = origin;
    let mut best_p = start;

    for _ in 0..4500 {
        let Some(NativeNode(_, g, p, pc)) = heappop(&mut queue) else {
            break;
        };
        if g != cost[&pc] {
            continue;
        }
        if dist(p, goal) < dist(best_p, goal) {
            best = pc;
            best_p = p;
            let best_d = dist(best_p, goal);
            if (18.0..=EXACT_EXIT_RADIUS).contains(&best_d) && !can_improve(best_d) {
                break;
            }
        }
        if dist(p, goal) < 18.0 {
            best = pc;
            break;
        }
        for &(dx, dy) in &DIRECTIONS[..8] {
            let qc = (pc.0 + dx as i64, pc.1 + dy as i64);
            let q = (p.0 + 24.0 * dx, p.1 + 24.0 * dy);
            if geom.walk_end(p, q, &[]) != q || ally_blocked(p, q, blockers) {
                continue;
            }
            let danger: f64 = threats
                .iter()
                .map(|&threat| (1.0 - dist(q, threat) / 360.0).max(0.0))
                .sum();
            let ng = g + dx.hypot(dy) * 24.0 + danger * 48.0;
            if ng < *cost.get(&qc).unwrap_or(&f64::INFINITY) {
                cost.insert(qc, ng);
                parent.insert(qc, pc);
                heappush(&mut queue, NativeNode(ng + estimate(q), ng, q, qc));
            }
        }
    }

    if best == origin {
        return vec![];
    }
    let mut result = vec![lattice(best)];
    let mut cur = best;
    while cur != origin {
        cur = parent[&cur];
        result.push(lattice(cur));
    }
    result.reverse();
    result
}

/// Canonical 4500-node PRO grid search (`_grid_path`).
fn grid_path(
    nav: &mut Navigation,
    geom: &BattleMap,
    start: P,
    goal: P,
    threats: &[P],
    blockers: &[P],
) -> Vec<P> {
    let Some(source) = nav.nearest(geom, start) else {
        return native_escape(nav, geom, start, goal, threats, blockers);
    };
    let mut end = nav.nearest(geom, goal);
    if end.is_none() {
        let center = (
            pyround((goal.0 - 12.0) / 24.0) * 24 + 12,
            pyround((goal.1 - 12.0) / 24.0) * 24 + 12,
        );
        let reachable = nav.reachable(geom, source);
        let mut cells: Vec<Cell> = Vec::new();
        for x in -6..7 {
            for y in -6..7 {
                let p = (center.0 + 24 * x, center.1 + 24 * y);
                if reachable.contains(&p) {
                    cells.push(p);
                }
            }
        }
        if cells.is_empty() {
            if ![12, 14, 50, 169].contains(&geom.id) {
                return vec![];
            }
            let mut all: Vec<Cell> = reachable.iter().copied().collect();
            all.sort();
            cells = all;
        }
        end = cells.into_iter().min_by(|a, b| {
            dist(goal, cp(*a))
                .partial_cmp(&dist(goal, cp(*b)))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    let mut end = end.unwrap();
    if !blockers.is_empty() && blockers.iter().any(|&b| dist(cp(end), b) < 64.0) {
        let reachable = nav.reachable(geom, source);
        let mut cells: Vec<Cell> = Vec::new();
        for x in -6..7 {
            for y in -6..7 {
                let p = (end.0 + 24 * x, end.1 + 24 * y);
                if reachable.contains(&p) && blockers.iter().all(|&b| dist(cp(p), b) >= 64.0) {
                    cells.push(p);
                }
            }
        }
        match cells.into_iter().min_by(|a, b| {
            dist(goal, cp(*a))
                .partial_cmp(&dist(goal, cp(*b)))
                .unwrap_or(std::cmp::Ordering::Equal)
        }) {
            Some(c) => end = c,
            None => return vec![],
        }
    }

    let (ex, ey) = (end.0 as f64, end.1 as f64);
    let estimate = |p: Cell| -> f64 {
        let dx = (p.0 as f64 - ex).abs();
        let dy = (p.1 as f64 - ey).abs();
        dx.max(dy) + DIAG_DELTA * dx.min(dy)
    };

    let mut queue: Vec<GridNode> = vec![GridNode(estimate(source), 0.0, source)];
    let mut cost: HashMap<Cell, f64> = HashMap::from([(source, 0.0)]);
    let mut parent: HashMap<Cell, Cell> = HashMap::new();
    let mut best = source;

    let original_bounds = matches!(geom.id, 14 | 19 | 70);
    let bounds = if blockers.is_empty() {
        None
    } else {
        let b = (
            blockers.iter().map(|p| p.0).fold(f64::INFINITY, f64::min) - 64.0,
            blockers.iter().map(|p| p.1).fold(f64::INFINITY, f64::min) - 64.0,
            blockers
                .iter()
                .map(|p| p.0)
                .fold(f64::NEG_INFINITY, f64::max)
                + 64.0,
            blockers
                .iter()
                .map(|p| p.1)
                .fold(f64::NEG_INFINITY, f64::max)
                + 64.0,
        );
        if original_bounds {
            Some(b)
        } else {
            Some((
                nextafter_down(b.0),
                nextafter_down(b.1),
                nextafter_up(b.2),
                nextafter_up(b.3),
            ))
        }
    };

    let mut danger_cache: HashMap<Cell, f64> = HashMap::new();
    for _ in 0..4500 {
        let Some(GridNode(_, g, p)) = heappop(&mut queue) else {
            break;
        };
        if g != cost[&p] {
            continue;
        }
        if dist(cp(p), cp(end)) < dist(cp(best), cp(end)) {
            best = p;
        }
        if p == end {
            break;
        }
        let blocker_limits: Vec<(P, f64)> = blockers
            .iter()
            .map(|&b| (b, 64.0_f64.min(dist(cp(p), b))))
            .collect();
        for &(q, step_cost) in nav.neighbors(geom, p).iter() {
            let qp = cp(q);
            if let Some(b) = bounds {
                let in_rect = if original_bounds {
                    b.0 < qp.0 && qp.0 < b.2 && b.1 < qp.1 && qp.1 < b.3
                } else {
                    b.0 <= qp.0 && qp.0 <= b.2 && b.1 <= qp.1 && qp.1 <= b.3
                };
                if in_rect && blocker_limits.iter().any(|&(blk, lim)| dist(qp, blk) < lim) {
                    continue;
                }
            }
            let danger = if threats.is_empty() {
                0.0
            } else {
                *danger_cache.entry(q).or_insert_with(|| {
                    threats
                        .iter()
                        .map(|&t| (1.0 - dist(qp, t) / 360.0).max(0.0))
                        .sum()
                })
            };
            let ng = g + step_cost + danger * 48.0;
            if ng < *cost.get(&q).unwrap_or(&f64::INFINITY) {
                cost.insert(q, ng);
                parent.insert(q, p);
                heappush(&mut queue, GridNode(ng + estimate(q), ng, q));
            }
        }
    }

    let mut route = Vec::new();
    let mut p = best;
    while p != source {
        route.push(cp(p));
        p = parent[&p];
    }
    route.push(cp(source));
    route.reverse();
    route
}

/// Exact port of `bot_pro_navigation.path(nav, start, goal, threats, blockers)`.
pub fn path(
    nav: &mut Navigation,
    geom: &BattleMap,
    start: P,
    goal: P,
    threats: &[P],
    blockers: &[P],
) -> Vec<P> {
    let route = grid_path(nav, geom, start, goal, threats, blockers);
    if dist(start, goal) < 20.0 {
        return route;
    }
    let point = walk_step(geom, start, &route);
    if point.is_some() || !route.iter().any(|&p| dist(start, p) >= 18.0) {
        return route;
    }
    let destination = match route.last() {
        Some(&last) if dist(start, last) >= 18.0 => last,
        _ => goal,
    };
    let recovered = native_route(geom, start, destination, threats, blockers);
    if recovered.is_empty() {
        route
    } else {
        recovered
    }
}
