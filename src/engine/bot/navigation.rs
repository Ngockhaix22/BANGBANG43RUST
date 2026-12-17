//! Port of `bot_ai.Navigation`: native 24-unit walk steps, cached edges, bounded A*.

use super::super::arena::DIRECTIONS;
use super::super::geometry::{dist, pyround, BattleMap, P};
use super::super::heapq::{heappop, heappush};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

type Cell = (i64, i64);
const DIAG_DELTA: f64 = std::f64::consts::SQRT_2 - 1.0;

fn cp(c: Cell) -> P {
    (c.0 as f64, c.1 as f64)
}

fn integral(p: P) -> Option<Cell> {
    if p.0 == p.0.round() && p.1 == p.1.round() {
        Some((p.0 as i64, p.1 as i64))
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct Node(f64, f64, Cell);

#[derive(Default)]
pub struct Navigation {
    walk_cells: HashMap<Cell, bool>,
    neighbor_edges: HashMap<Cell, Arc<Vec<(Cell, f64)>>>,
    components: HashMap<Cell, Arc<HashSet<Cell>>>,
    clear_cache: HashMap<(Cell, Cell), bool>,
    nearest_cache: HashMap<Cell, Option<Cell>>,
    /// `removed_objects` (Counter of rects) and `obstacle_gen`.
    removed_objects: Vec<super::super::geometry::Rect>,
    pub obstacle_gen: u64,
}

impl Navigation {
    pub fn new() -> Navigation {
        Navigation::default()
    }

    /// `clear.cache_clear(); components.clear(); _nearest_cached.cache_clear()` —
    /// `walk_cells` and `neighbor_edges` are deliberately kept (as in the original).
    pub fn clear_caches(&mut self) {
        self.clear_cache.clear();
        self.components.clear();
        self.nearest_cache.clear();
    }

    /// `remove_obstacles(rectangles)` (maps 14/19/70).
    pub fn remove_obstacles(&mut self, rects: &[super::super::geometry::Rect]) {
        // changed = symmetric multiset difference of the new and previous removal sets.
        let mut changed: Vec<super::super::geometry::Rect> = Vec::new();
        let mut prev = self.removed_objects.clone();
        for r in rects {
            if let Some(i) = prev.iter().position(|x| x == r) {
                prev.remove(i);
            } else {
                changed.push(*r);
            }
        }
        changed.extend(prev);
        self.removed_objects = rects.to_vec();
        if !changed.is_empty() {
            self.obstacle_gen += 1;
        }
        let near = |p: &Cell, pad: f64| {
            changed.iter().any(|(l, t, r, b)| {
                l - pad <= p.0 as f64
                    && p.0 as f64 <= r + pad
                    && t - pad <= p.1 as f64
                    && p.1 as f64 <= b + pad
            })
        };
        self.walk_cells.retain(|p, _| !near(p, 36.0));
        self.neighbor_edges.retain(|p, _| !near(p, 60.0));
        self.clear_caches();
    }

    pub fn clear(&mut self, geo: &BattleMap, a: P, b: P) -> bool {
        if let (Some(ca), Some(cb)) = (integral(a), integral(b)) {
            if let Some(v) = self.clear_cache.get(&(ca, cb)) {
                return *v;
            }
            let v = self.clear_uncached(geo, a, b);
            if self.clear_cache.len() > 60000 {
                self.clear_cache.clear();
            }
            self.clear_cache.insert((ca, cb), v);
            return v;
        }
        self.clear_uncached(geo, a, b)
    }

    fn clear_uncached(&mut self, geo: &BattleMap, a: P, b: P) -> bool {
        if (a.0 - b.0).abs().max((a.1 - b.1).abs()) <= 24.0 {
            if let (Some(ca), Some(cb)) = (integral(a), integral(b)) {
                for c in [ca, cb] {
                    let ok = *self
                        .walk_cells
                        .entry(c)
                        .or_insert_with(|| geo.can_walk_to(cp(c)));
                    if !ok {
                        return false;
                    }
                }
                return true;
            }
        }
        geo.can_walk_to(a) && geo.walk_end(a, b, &[]) == b
    }

    pub fn neighbors(&mut self, geo: &BattleMap, p: Cell) -> Arc<Vec<(Cell, f64)>> {
        if let Some(e) = self.neighbor_edges.get(&p) {
            return e.clone();
        }
        let mut out = Vec::new();
        for (dx, dy) in &DIRECTIONS[..8] {
            let q = (p.0 + 24 * *dx as i64, p.1 + 24 * *dy as i64);
            if self.clear(geo, cp(p), cp(q)) {
                out.push((q, dx.hypot(*dy) * 24.0));
            }
        }
        let e = Arc::new(out);
        self.neighbor_edges.insert(p, e.clone());
        e
    }

    pub fn reachable(&mut self, geo: &BattleMap, source: Cell) -> Arc<HashSet<Cell>> {
        if let Some(c) = self.components.get(&source) {
            return c.clone();
        }
        let mut queue = VecDeque::from([source]);
        let mut seen: HashSet<Cell> = HashSet::from([source]);
        while let Some(p) = queue.pop_front() {
            for (q, _) in self.neighbors(geo, p).iter() {
                if seen.insert(*q) {
                    queue.push_back(*q);
                }
            }
        }
        let comp = Arc::new(seen);
        for p in comp.iter() {
            self.components.insert(*p, comp.clone());
        }
        comp
    }

    fn center(pos: P) -> Cell {
        (
            pyround((pos.0 - 12.0) / 24.0) * 24 + 12,
            pyround((pos.1 - 12.0) / 24.0) * 24 + 12,
        )
    }

    pub fn nearest(&mut self, geo: &BattleMap, pos: P) -> Option<Cell> {
        let key = integral(pos);
        if let Some(k) = key {
            if let Some(v) = self.nearest_cache.get(&k) {
                return *v;
            }
        }
        let c = Self::center(pos);
        let mut choices: Vec<Cell> = Vec::with_capacity(49);
        for x in -3..4 {
            for y in -3..4 {
                choices.push((c.0 + 24 * x, c.1 + 24 * y));
            }
        }
        choices.sort_by(|a, b| dist(pos, cp(*a)).partial_cmp(&dist(pos, cp(*b))).unwrap());
        let mut found = None;
        for p in choices {
            if self.clear(geo, cp(p), cp(p)) && self.clear(geo, pos, cp(p)) {
                found = Some(p);
                break;
            }
        }
        if let Some(k) = key {
            if self.nearest_cache.len() > 2048 {
                self.nearest_cache.clear();
            }
            self.nearest_cache.insert(k, found);
        }
        found
    }

    /// `Navigation.path(start, goal, threats, blockers)`.
    pub fn path(
        &mut self,
        geo: &BattleMap,
        start: P,
        goal: P,
        threats: &[P],
        blockers: &[P],
    ) -> Vec<P> {
        let Some(source) = self.nearest(geo, start) else {
            return vec![];
        };
        let mut end = self.nearest(geo, goal);
        if end.is_none() {
            let c = Self::center(goal);
            let reach = self.reachable(geo, source);
            let mut cells: Vec<Cell> = Vec::new();
            for x in -6..7 {
                for y in -6..7 {
                    let p = (c.0 + 24 * x, c.1 + 24 * y);
                    if reach.contains(&p) {
                        cells.push(p);
                    }
                }
            }
            if cells.is_empty() {
                if ![12, 14, 50, 169].contains(&geo.id) {
                    return vec![];
                }
                let mut all: Vec<Cell> = reach.iter().copied().collect();
                all.sort();
                cells = all;
            }
            end = cells
                .into_iter()
                .min_by(|a, b| dist(goal, cp(*a)).partial_cmp(&dist(goal, cp(*b))).unwrap());
        }
        let mut end = end.unwrap();
        if !blockers.is_empty() && blockers.iter().any(|b| dist(cp(end), *b) < 64.0) {
            let reach = self.reachable(geo, source);
            let mut cells: Vec<Cell> = Vec::new();
            for x in -6..7 {
                for y in -6..7 {
                    let p = (end.0 + 24 * x, end.1 + 24 * y);
                    if reach.contains(&p) && blockers.iter().all(|b| dist(cp(p), *b) >= 64.0) {
                        cells.push(p);
                    }
                }
            }
            match cells
                .into_iter()
                .min_by(|a, b| dist(goal, cp(*a)).partial_cmp(&dist(goal, cp(*b))).unwrap())
            {
                Some(c) => end = c,
                None => return vec![],
            }
        }
        let (ex, ey) = (end.0 as f64, end.1 as f64);
        let h = |q: Cell| {
            let dx = (q.0 as f64 - ex).abs();
            let dy = (q.1 as f64 - ey).abs();
            if dx > dy {
                dx + DIAG_DELTA * dy
            } else {
                dy + DIAG_DELTA * dx
            }
        };
        let mut queue: Vec<Node> = vec![Node(h(source), 0.0, source)];
        let mut cost: HashMap<Cell, f64> = HashMap::from([(source, 0.0)]);
        let mut parent: HashMap<Cell, Cell> = HashMap::new();
        let mut best = source;
        let d2 = |p: Cell| (p.0 as f64 - ex).powi(2) + (p.1 as f64 - ey).powi(2);
        let mut best_d2 = d2(source);
        let mut danger_cache: HashMap<Cell, f64> = HashMap::new();
        let plain = blockers.is_empty() && threats.is_empty();
        let bounds = if blockers.is_empty() {
            (0.0, 0.0, 0.0, 0.0)
        } else {
            (
                blockers.iter().map(|b| b.0).fold(f64::MAX, f64::min) - 64.0,
                blockers.iter().map(|b| b.1).fold(f64::MAX, f64::min) - 64.0,
                blockers.iter().map(|b| b.0).fold(f64::MIN, f64::max) + 64.0,
                blockers.iter().map(|b| b.1).fold(f64::MIN, f64::max) + 64.0,
            )
        };
        let iterations = if plain { 1800 } else { 4500 };
        for _ in 0..iterations {
            let Some(Node(_, g, p)) = heappop(&mut queue) else {
                break;
            };
            if g != cost[&p] {
                continue;
            }
            let dp = d2(p);
            if dp < best_d2 {
                best_d2 = dp;
                best = p;
            }
            if p == end {
                break;
            }
            let limits: Vec<(P, f64)> = blockers
                .iter()
                .map(|b| (*b, 64f64.min(dist(cp(p), *b))))
                .collect();
            for (q, step) in self.neighbors(geo, p).iter() {
                let q = *q;
                if !plain {
                    let qp = cp(q);
                    if !blockers.is_empty()
                        && (bounds.0 < qp.0
                            && qp.0 < bounds.2
                            && bounds.1 < qp.1
                            && qp.1 < bounds.3)
                        && limits.iter().any(|(b, lim)| dist(qp, *b) < *lim)
                    {
                        continue;
                    }
                }
                let danger = if threats.is_empty() {
                    0.0
                } else {
                    *danger_cache.entry(q).or_insert_with(|| {
                        threats
                            .iter()
                            .map(|t| (1.0 - dist(cp(q), *t) / 360.0).max(0.0))
                            .sum()
                    })
                };
                let ng = if plain {
                    g + step
                } else {
                    g + step + danger * 48.0
                };
                if ng < *cost.get(&q).unwrap_or(&f64::INFINITY) {
                    cost.insert(q, ng);
                    parent.insert(q, p);
                    heappush(&mut queue, Node(ng + h(q), ng, q));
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
}
