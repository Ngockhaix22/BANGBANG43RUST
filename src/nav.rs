//! Grid A* navigation for battle bots.
//!
//! The Python server routes bots around terrain (`bot_pro_navigation.py`, `bot_obstacles.py`)
//! instead of driving straight into walls. This module builds a walkability grid from the
//! same axis-aligned `movement_walls` the simulation collides against (tank half-size 20px),
//! runs 8-directional A* without corner cutting and smooths the path with line-of-sight
//! checks so bots follow corridors to their target.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

pub const CELL: f32 = 24.0;
pub const TANK_HALF: f32 = 20.0;

#[derive(Debug, Clone)]
pub struct NavGrid {
    origin_x: f32,
    origin_y: f32,
    cols: usize,
    rows: usize,
    blocked: Vec<bool>,
    walls: Vec<(f32, f32, f32, f32)>,
    bounds: (f32, f32, f32, f32),
}

#[derive(Copy, Clone, PartialEq)]
struct Node {
    f: f32,
    idx: usize,
}
impl Eq for Node {}
impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f.partial_cmp(&self.f).unwrap_or(Ordering::Equal)
    }
}
impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl NavGrid {
    pub fn build(
        walls: &[(f32, f32, f32, f32)],
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
    ) -> Self {
        let cols = (((max_x - min_x) / CELL).ceil() as usize).max(1) + 1;
        let rows = (((max_y - min_y) / CELL).ceil() as usize).max(1) + 1;
        let mut g = NavGrid {
            origin_x: min_x,
            origin_y: min_y,
            cols,
            rows,
            blocked: vec![false; cols * rows],
            walls: walls.to_vec(),
            bounds: (min_x, min_y, max_x, max_y),
        };
        for r in 0..rows {
            for c in 0..cols {
                let (x, y) = g.center(c, r);
                let b = !g.point_walkable(x, y);
                g.blocked[r * cols + c] = b;
            }
        }
        g
    }

    fn center(&self, c: usize, r: usize) -> (f32, f32) {
        (
            (self.origin_x + c as f32 * CELL).min(self.bounds.2),
            (self.origin_y + r as f32 * CELL).min(self.bounds.3),
        )
    }

    /// Same rule as the simulation's movement collision.
    pub fn point_walkable(&self, x: f32, y: f32) -> bool {
        let (l0, t0, r0, b0) = self.bounds;
        if x < l0 - 0.5 || x > r0 + 0.5 || y < t0 - 0.5 || y > b0 + 0.5 {
            return false;
        }
        !self.walls.iter().any(|&(l, t, r, b)| {
            x + TANK_HALF > l && x - TANK_HALF < r && y + TANK_HALF > t && y - TANK_HALF < b
        })
    }

    /// True when a tank can drive in a straight line between the two points.
    pub fn line_walkable(&self, ax: f32, ay: f32, bx: f32, by: f32) -> bool {
        let dx = bx - ax;
        let dy = by - ay;
        let dist = (dx * dx + dy * dy).sqrt();
        let steps = (dist / 8.0).ceil().max(1.0) as usize;
        (0..=steps).all(|i| {
            let t = i as f32 / steps as f32;
            self.point_walkable(ax + dx * t, ay + dy * t)
        })
    }

    fn cell_of(&self, x: f32, y: f32) -> (usize, usize) {
        let c = ((x - self.origin_x) / CELL)
            .round()
            .clamp(0.0, (self.cols - 1) as f32) as usize;
        let r = ((y - self.origin_y) / CELL)
            .round()
            .clamp(0.0, (self.rows - 1) as f32) as usize;
        (c, r)
    }

    /// Nearest walkable cell (spiral search) — tanks may sit partially inside a blocked cell.
    fn nearest_open(&self, c: usize, r: usize) -> Option<usize> {
        if !self.blocked[r * self.cols + c] {
            return Some(r * self.cols + c);
        }
        for rad in 1..8i32 {
            let mut best: Option<(i32, usize)> = None;
            for dr in -rad..=rad {
                for dc in -rad..=rad {
                    if dr.abs() != rad && dc.abs() != rad {
                        continue;
                    }
                    let nc = c as i32 + dc;
                    let nr = r as i32 + dr;
                    if nc < 0 || nr < 0 || nc >= self.cols as i32 || nr >= self.rows as i32 {
                        continue;
                    }
                    let idx = nr as usize * self.cols + nc as usize;
                    if !self.blocked[idx] {
                        let d = dr * dr + dc * dc;
                        if best.map_or(true, |(bd, _)| d < bd) {
                            best = Some((d, idx));
                        }
                    }
                }
            }
            if let Some((_, idx)) = best {
                return Some(idx);
            }
        }
        None
    }

    /// A* path from `(sx,sy)` to `(gx,gy)`; returns smoothed waypoints (excluding the start).
    pub fn find_path(&self, sx: f32, sy: f32, gx: f32, gy: f32) -> Option<Vec<(f32, f32)>> {
        let (sc, sr) = self.cell_of(sx, sy);
        let (gc, gr) = self.cell_of(gx, gy);
        let start = self.nearest_open(sc, sr)?;
        let goal = self.nearest_open(gc, gr)?;
        let n = self.cols * self.rows;
        let mut g_cost = vec![f32::INFINITY; n];
        let mut came = vec![usize::MAX; n];
        let mut closed = vec![false; n];
        let h = |idx: usize| -> f32 {
            let (c, r) = ((idx % self.cols) as f32, (idx / self.cols) as f32);
            let (gc, gr) = ((goal % self.cols) as f32, (goal / self.cols) as f32);
            let dx = (c - gc).abs();
            let dy = (r - gr).abs();
            dx.max(dy) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dy)
        };
        let mut open = BinaryHeap::new();
        g_cost[start] = 0.0;
        open.push(Node {
            f: h(start),
            idx: start,
        });
        let mut expanded = 0usize;
        while let Some(Node { idx, .. }) = open.pop() {
            if closed[idx] {
                continue;
            }
            if idx == goal {
                break;
            }
            closed[idx] = true;
            expanded += 1;
            if expanded > 60_000 {
                return None;
            }
            let c = (idx % self.cols) as i32;
            let r = (idx / self.cols) as i32;
            for (dc, dr) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let nc = c + dc;
                let nr = r + dr;
                if nc < 0 || nr < 0 || nc >= self.cols as i32 || nr >= self.rows as i32 {
                    continue;
                }
                let nidx = nr as usize * self.cols + nc as usize;
                if self.blocked[nidx] || closed[nidx] {
                    continue;
                }
                if dc != 0 && dr != 0 {
                    // no corner cutting
                    let a = r as usize * self.cols + nc as usize;
                    let b = nr as usize * self.cols + c as usize;
                    if self.blocked[a] || self.blocked[b] {
                        continue;
                    }
                }
                let step = if dc != 0 && dr != 0 {
                    std::f32::consts::SQRT_2
                } else {
                    1.0
                };
                let ng = g_cost[idx] + step;
                if ng < g_cost[nidx] {
                    g_cost[nidx] = ng;
                    came[nidx] = idx;
                    open.push(Node {
                        f: ng + h(nidx),
                        idx: nidx,
                    });
                }
            }
        }
        if start != goal && came[goal] == usize::MAX {
            return None;
        }
        let mut cells = vec![goal];
        let mut cur = goal;
        while cur != start {
            cur = came[cur];
            if cur == usize::MAX {
                return None;
            }
            cells.push(cur);
        }
        cells.reverse();
        let mut pts: Vec<(f32, f32)> = cells
            .iter()
            .map(|&i| self.center(i % self.cols, i / self.cols))
            .collect();
        if self.point_walkable(gx, gy) {
            if let Some(last) = pts.last_mut() {
                *last = (gx, gy);
            }
        }
        // String-pull smoothing.
        let mut out = Vec::new();
        let (mut ax, mut ay) = (sx, sy);
        let mut i = 0;
        while i < pts.len() {
            let mut j = pts.len() - 1;
            while j > i && !self.line_walkable(ax, ay, pts[j].0, pts[j].1) {
                j -= 1;
            }
            out.push(pts[j]);
            ax = pts[j].0;
            ay = pts[j].1;
            i = j + 1;
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_around_a_wall() {
        // Vertical wall between start and goal with a gap at the bottom.
        let walls = vec![(400.0, 0.0, 440.0, 700.0)];
        let g = NavGrid::build(&walls, 50.0, 50.0, 950.0, 950.0);
        assert!(!g.line_walkable(200.0, 300.0, 700.0, 300.0));
        let path = g.find_path(200.0, 300.0, 700.0, 300.0).expect("path");
        assert!(path.len() >= 2);
        let (mut x, mut y) = (200.0, 300.0);
        for &(px, py) in &path {
            assert!(g.line_walkable(x, y, px, py));
            x = px;
            y = py;
        }
        assert!((x - 700.0).abs() < 1.0 && (y - 300.0).abs() < 1.0);
    }
}
