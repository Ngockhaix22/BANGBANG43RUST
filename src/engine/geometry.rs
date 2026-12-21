//! Port of `server/combat_geometry.py` and `server/battle_map.py` (BattleMap).

use super::data::{table_row, RowExt};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

pub type P = (f64, f64);
pub type Rect = (f64, f64, f64, f64);

pub const TANK_CONTACT_RADIUS: f64 = 36.0;
pub const TANK_MOVE_HALF: f64 = 36.0;

/// Python `round()` (half to even) to an integer.
pub fn pyround(v: f64) -> i64 {
    let r = v.round();
    if (v - v.trunc()).abs() == 0.5 {
        let t = v.trunc();
        if (t as i64) % 2 == 0 {
            t as i64
        } else {
            r as i64
        }
    } else {
        r as i64
    }
}

pub fn rp(p: P) -> P {
    (pyround(p.0) as f64, pyround(p.1) as f64)
}

pub fn dist(a: P, b: P) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

pub fn point_at(start: P, end: P, f: f64) -> P {
    (
        start.0 + (end.0 - start.0) * f,
        start.1 + (end.1 - start.1) * f,
    )
}

/// First contact fraction of two linearly moving centres.
pub fn circle_contact(start: P, end: P, cs: P, ce: P, radius: f64) -> Option<f64> {
    let x = start.0 - cs.0;
    let y = start.1 - cs.1;
    let dx = (end.0 - start.0) - (ce.0 - cs.0);
    let dy = (end.1 - start.1) - (ce.1 - cs.1);
    let c = x * x + y * y - radius * radius;
    if c <= 0.0 {
        return Some(0.0);
    }
    let a = dx * dx + dy * dy;
    let b = 2.0 * (x * dx + y * dy);
    let disc = b * b - 4.0 * a * c;
    if a == 0.0 || disc < 0.0 {
        return None;
    }
    let t = (-b - disc.sqrt()) / (2.0 * a);
    if (0.0..=1.0).contains(&t) {
        Some(t)
    } else {
        None
    }
}

/// Swept segment vs axis-aligned rectangles (slab clipping); earliest fraction.
pub fn rect_contact<'a, I: IntoIterator<Item = &'a Rect>>(
    start: P,
    end: P,
    rects: I,
    padding: f64,
) -> Option<f64> {
    let (x, y) = start;
    let (dx, dy) = (end.0 - x, end.1 - y);
    let mut first: Option<f64> = None;
    for &(l, t, r, b) in rects {
        let (mut low, mut high) = (0.0f64, 1.0f64);
        if dx == 0.0 {
            if !(l - padding <= x && x <= r + padding) {
                continue;
            }
        } else {
            let (mut t1, mut t2) = ((l - padding - x) / dx, (r + padding - x) / dx);
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            if t1 > low {
                low = t1;
            }
            if t2 < high {
                high = t2;
            }
            if low > high {
                continue;
            }
        }
        if dy == 0.0 {
            if !(t - padding <= y && y <= b + padding) {
                continue;
            }
        } else {
            let (mut t1, mut t2) = ((t - padding - y) / dy, (b + padding - y) / dy);
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            if t1 > low {
                low = t1;
            }
            if t2 < high {
                high = t2;
            }
            if low > high {
                continue;
            }
        }
        if first.map_or(true, |f| low < f) {
            first = Some(low);
        }
        if first == Some(0.0) {
            return first;
        }
    }
    first
}

fn toward(edge: P, start: P, dest: P) -> P {
    let f = |v: f64, a: f64, z: f64| {
        if z > a {
            v.floor()
        } else if z < a {
            v.ceil()
        } else {
            pyround(v) as f64
        }
    };
    (f(edge.0, start.0, dest.0), f(edge.1, start.1, dest.1))
}

type Bins = HashMap<(i64, i64), Vec<Rect>>;

fn index(rects: &[Rect]) -> Bins {
    let mut bins: Bins = HashMap::new();
    for &r in rects {
        let (l, t, rr, b) = r;
        for x in (l / 192.0).floor() as i64..=(rr / 192.0).floor() as i64 {
            for y in (t / 192.0).floor() as i64..=(b / 192.0).floor() as i64 {
                let v = bins.entry((x, y)).or_default();
                if !v.contains(&r) {
                    v.push(r);
                }
            }
        }
    }
    bins
}

fn gather(bins: &Bins, start: P, end: P, pad: f64) -> Vec<Rect> {
    let mut seen: HashSet<(u64, u64, u64, u64)> = HashSet::new();
    let mut out = Vec::new();
    for x in ((start.0.min(end.0) - pad) / 192.0).floor() as i64
        ..=((start.0.max(end.0) + pad) / 192.0).floor() as i64
    {
        for y in ((start.1.min(end.1) - pad) / 192.0).floor() as i64
            ..=((start.1.max(end.1) + pad) / 192.0).floor() as i64
        {
            if let Some(v) = bins.get(&(x, y)) {
                for r in v {
                    if seen.insert((r.0.to_bits(), r.1.to_bits(), r.2.to_bits(), r.3.to_bits())) {
                        out.push(*r);
                    }
                }
            }
        }
    }
    out
}

fn rects_of(v: Option<&serde_json::Value>) -> Vec<Rect> {
    v.and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    let r = r.as_array()?;
                    Some((
                        r.first()?.as_f64()?,
                        r.get(1)?.as_f64()?,
                        r.get(2)?.as_f64()?,
                        r.get(3)?.as_f64()?,
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug)]
pub struct BattleMap {
    pub id: i64,
    pub data: serde_json::Value,
    pub width: f64,
    pub height: f64,
    pub bounds: Rect,
    pub walls: Vec<Rect>,
    pub movement_walls: Vec<Rect>,
    base_walls: Vec<Rect>,
    base_movement_walls: Vec<Rect>,
    base_walk_objects: Vec<Rect>,
    playable_exterior: Vec<Rect>,
    bullet_bins: Bins,
    move_bins: Bins,
    walk_objects: Vec<Rect>,
    walk_terrain_bins: Bins,
    walk_object_bins: Bins,
    playable_grid: Option<(usize, usize, Vec<u8>)>,
    walk_cache: RefCell<HashMap<(i64, i64), bool>>,
}

/// Authored `-1` terrain walls for Map 12 (`data12_c.map`, "Tranh đoạt mỏ khoáng" / "Tinh Khoáng"),
/// merged from its 1,703 solid 24px grid cells (`980,928 px²`, identical to client `battle_geometry.js`).
/// `settings['battle_map_12']` in SQLite historically imported only the 99 static NPC rects and omitted
/// these terrain walls, causing jump/dash skills to land inside client walls and freeze players.
const MAP12_TERRAIN_WALLS: [Rect; 48] = [
    (0.0, 0.0, 1992.0, 168.0),
    (0.0, 168.0, 96.0, 528.0),
    (1176.0, 168.0, 1560.0, 240.0),
    (1872.0, 168.0, 1992.0, 312.0),
    (1152.0, 240.0, 1560.0, 264.0),
    (1128.0, 264.0, 1560.0, 312.0),
    (816.0, 312.0, 840.0, 504.0),
    (1152.0, 312.0, 1560.0, 336.0),
    (1920.0, 312.0, 1992.0, 480.0),
    (576.0, 336.0, 600.0, 528.0),
    (1440.0, 336.0, 1536.0, 384.0),
    (1464.0, 384.0, 1536.0, 408.0),
    (1464.0, 408.0, 1560.0, 432.0),
    (1512.0, 432.0, 1560.0, 504.0),
    (1896.0, 480.0, 1992.0, 720.0),
    (792.0, 504.0, 864.0, 552.0),
    (1128.0, 504.0, 1152.0, 528.0),
    (0.0, 528.0, 264.0, 576.0),
    (480.0, 528.0, 624.0, 576.0),
    (1104.0, 528.0, 1176.0, 576.0),
    (0.0, 576.0, 96.0, 864.0),
    (1128.0, 576.0, 1440.0, 600.0),
    (1128.0, 600.0, 1512.0, 624.0),
    (1344.0, 624.0, 1368.0, 648.0),
    (1416.0, 624.0, 1512.0, 648.0),
    (1704.0, 720.0, 1752.0, 768.0),
    (1848.0, 720.0, 1992.0, 768.0),
    (1704.0, 768.0, 1728.0, 840.0),
    (1896.0, 768.0, 1992.0, 1056.0),
    (0.0, 864.0, 264.0, 912.0),
    (0.0, 912.0, 96.0, 1464.0),
    (1032.0, 960.0, 1440.0, 1008.0),
    (1704.0, 960.0, 1728.0, 1056.0),
    (1032.0, 1008.0, 1056.0, 1080.0),
    (1416.0, 1008.0, 1440.0, 1056.0),
    (432.0, 1056.0, 864.0, 1080.0),
    (1416.0, 1056.0, 1512.0, 1104.0),
    (1680.0, 1056.0, 1992.0, 1104.0),
    (432.0, 1080.0, 456.0, 1128.0),
    (840.0, 1080.0, 864.0, 1272.0),
    (1416.0, 1104.0, 1440.0, 1128.0),
    (1896.0, 1104.0, 1992.0, 1464.0),
    (1032.0, 1176.0, 1056.0, 1248.0),
    (456.0, 1224.0, 720.0, 1248.0),
    (1416.0, 1224.0, 1440.0, 1248.0),
    (432.0, 1248.0, 720.0, 1464.0),
    (1032.0, 1248.0, 1440.0, 1320.0),
    (0.0, 1464.0, 1992.0, 1512.0),
];

impl BattleMap {
    /// `data` is `settings['battle_map_<id>']`.
    pub fn new(id: i64, data: serde_json::Value) -> BattleMap {
        let width = data.get("width").and_then(|v| v.as_f64()).unwrap_or(1440.0);
        let height = data.get("height").and_then(|v| v.as_f64()).unwrap_or(936.0);
        let b = data
            .get("bounds")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let g = |i: usize, d: f64| b.get(i).and_then(|v| v.as_f64()).unwrap_or(d);
        let bounds = (
            g(0, 72.0),
            g(1, 72.0),
            g(2, width - 72.0),
            g(3, height - 72.0),
        );
        let mut walls = rects_of(data.get("walls"));
        let mut movement_walls = rects_of(data.get("movement_walls"));
        let playable_exterior = if id == 7 {
            vec![(0.0, 0.0, width, 216.0), (0.0, 0.0, 216.0, 504.0)]
        } else {
            vec![]
        };
        let mut objects = Vec::new();
        for npc in data
            .get("npcs")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
        {
            if id == 70
                && npc
                    .get("script_only")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            {
                continue;
            }
            let tpl = npc.get("template").and_then(|v| v.as_i64()).unwrap_or(0);
            let Some(row) = table_row("NpcTemplate_table.xml", &[("nTemplateId", tpl)]) else {
                continue;
            };
            let ty = row.i("iType");
            if matches!(ty, 51 | 52 | 53) {
                continue;
            }
            let (w, h) = (row.i("iWidth") as f64, row.i("iHeight") as f64);
            if w > 0.0 && h > 0.0 {
                let x = npc.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let y = npc.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
                objects.push((x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0));
            }
        }
        for bar in data
            .get("pve_barriers")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
        {
            objects.extend(rects_of(Some(&serde_json::json!([bar
                .get("rect")
                .cloned()
                .unwrap_or_default()]))));
        }
        // Counter(movement_walls) - Counter(objects)
        let mut terrain = movement_walls.clone();
        for o in &objects {
            if let Some(i) = terrain.iter().position(|r| r == o) {
                terrain.remove(i);
            }
        }
        if id == 12 && terrain.is_empty() {
            walls.extend_from_slice(&MAP12_TERRAIN_WALLS);
            movement_walls.extend_from_slice(&MAP12_TERRAIN_WALLS);
            terrain.extend_from_slice(&MAP12_TERRAIN_WALLS);
        }
        // Compute terrain-only reachable grid for PvE maps (`id >= 200`) so wall-piercing
        // dashes/blinks can never land in exterior oceans/voids outside ship/carrier decks.
        let playable_grid = if id >= 200 {
            Self::build_playable_grid(id, width, height, &terrain, &data)
        } else {
            None
        };
        BattleMap {
            id,
            width,
            height,
            bounds,
            bullet_bins: index(&walls),
            move_bins: index(&movement_walls),
            walk_terrain_bins: index(&terrain),
            walk_object_bins: index(&objects),
            playable_grid,
            base_walls: walls.clone(),
            base_movement_walls: movement_walls.clone(),
            base_walk_objects: objects.clone(),
            walk_objects: objects,
            walls,
            movement_walls,
            playable_exterior,
            data,
            walk_cache: RefCell::new(HashMap::new()),
        }
    }

    /// `BattleMap.remove_objects(removed)`: subtracts destroyed destructible NPCs' rects from
    /// walls, movement_walls, and walk_objects so tanks and bullets pass freely through cleared gaps.
    pub fn remove_objects(&mut self, removed: &[Rect]) {
        fn subtract(base: &[Rect], rem: &[Rect]) -> Vec<Rect> {
            let mut out = base.to_vec();
            for r in rem {
                if let Some(pos) = out.iter().position(|x| x == r) {
                    out.remove(pos);
                }
            }
            out
        }
        self.walls = subtract(&self.base_walls, removed);
        self.movement_walls = subtract(&self.base_movement_walls, removed);
        self.walk_objects = subtract(&self.base_walk_objects, removed);
        self.bullet_bins = index(&self.walls);
        self.move_bins = index(&self.movement_walls);
        self.walk_object_bins = index(&self.walk_objects);
        self.walk_cache.borrow_mut().clear();
    }

    /// Static terrain movement walls (authored `movement_walls` minus authored map-object rects).
    pub fn base_terrain_walls(&self) -> Vec<Rect> {
        let mut out = self.base_movement_walls.clone();
        for r in &self.base_walk_objects {
            if let Some(pos) = out.iter().position(|x| x == r) {
                out.remove(pos);
            }
        }
        out
    }

    /// Currently living map-object & closed-barrier movement rects.
    pub fn current_walk_objects(&self) -> &[Rect] {
        &self.walk_objects
    }

    pub fn load(conn: &rusqlite::Connection, id: i64) -> Option<BattleMap> {
        if id == 40002 {
            let sidecar = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("data")
                .join("world_boss_map_40002.json");
            if let Ok(raw) = std::fs::read_to_string(&sidecar) {
                if let Ok(val) = serde_json::from_str(&raw) {
                    return Some(BattleMap::new(id, val));
                }
            }
            if let Some(val) = crate::fixtures::load_json("server/world_boss_map_40002.json") {
                return Some(BattleMap::new(id, val));
            }
        }
        let raw: String = conn
            .query_row(
                "SELECT value FROM settings WHERE name=?1",
                [format!("battle_map_{}", id)],
                |r| r.get(0),
            )
            .ok()?;
        Some(BattleMap::new(id, serde_json::from_str(&raw).ok()?))
    }

    /// Local map 101 (`combat_geometry.map101_*` from `settings['map101_walls']`).
    pub fn map101(conn: &rusqlite::Connection) -> Option<BattleMap> {
        let raw: String = conn
            .query_row(
                "SELECT value FROM settings WHERE name='map101_walls'",
                [],
                |r| r.get(0),
            )
            .ok()?;
        let walls: Vec<Rect> = rects_of(Some(&serde_json::from_str(&raw).ok()?));
        let left = walls
            .iter()
            .filter(|w| w.0 == 0.0 && w.1 == 0.0 && w.3 == 936.0)
            .map(|w| w.2)
            .fold(f64::MIN, f64::max);
        let right = walls
            .iter()
            .filter(|w| w.2 == 1440.0 && w.1 == 0.0 && w.3 == 936.0)
            .map(|w| w.0)
            .fold(f64::MAX, f64::min);
        let top = walls
            .iter()
            .filter(|w| w.1 == 0.0 && w.0 <= left && w.2 >= right)
            .map(|w| w.3)
            .fold(f64::MIN, f64::max);
        let bottom = walls
            .iter()
            .filter(|w| w.3 == 936.0 && w.0 <= left && w.2 >= right)
            .map(|w| w.1)
            .fold(f64::MAX, f64::min);
        let w: Vec<serde_json::Value> = walls
            .iter()
            .map(|r| serde_json::json!([r.0, r.1, r.2, r.3]))
            .collect();
        Some(BattleMap::new(
            101,
            serde_json::json!({
                "width": 1440, "height": 936,
                "bounds": [left + 36.0, top + 36.0, right - 36.0, bottom - 36.0],
                "walls": w, "movement_walls": w,
                "spawns": {"1": [[444, 612]], "2": [[780, 804]]}, "respawns": {"1": [[444, 612]], "2": [[780, 804]]},
                "npcs": [], "robos": []
            }),
        ))
    }

    pub fn spawn(&self, camp: u8, index: usize, respawn: bool) -> P {
        let key = if respawn { "respawns" } else { "spawns" };
        let pts = self
            .data
            .get(key)
            .and_then(|s| s.get(camp.to_string()))
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if pts.is_empty() {
            return (
                (self.bounds.0 + self.bounds.2) / 2.0,
                (self.bounds.1 + self.bounds.3) / 2.0,
            );
        }
        let p = &pts[index % pts.len()];
        let raw = (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0));
        if self.id == 12 && (!self.can_walk_to(raw) || !self.is_mobile(raw, &[])) {
            if let Some(safe) = self.unstuck_position(raw, &[], &[], 192.0) {
                return safe;
            }
        }
        raw
    }

    pub fn inside(&self, p: P) -> bool {
        0.0 <= p.0 && p.0 <= self.width && 0.0 <= p.1 && p.1 <= self.height
    }

    pub fn clamp_tank_position(&self, p: P) -> P {
        let (l, t, r, b) = self.bounds;
        (
            pyround(r.min(l.max(p.0))) as f64,
            pyround(b.min(t.max(p.1))) as f64,
        )
    }

    fn build_playable_grid(
        id: i64,
        width: f64,
        height: f64,
        terrain: &[Rect],
        data: &serde_json::Value,
    ) -> Option<(usize, usize, Vec<u8>)> {
        let gx = ((width / 24.0).floor() as usize).max(1);
        let gy = ((height / 24.0).floor() as usize).max(1);
        if gx * gy > 250_000 {
            return None;
        }
        let mut blocked = vec![0u8; gx * gy];
        for &(l, t, r, b) in terrain {
            let x0 = (((l - 35.999 - 12.0) / 24.0).floor() as isize).max(0) as usize;
            let x1 = ((((r + 35.999 - 12.0) / 24.0).ceil() as isize) + 1)
                .clamp(0, (gx - 1) as isize) as usize;
            let y0 = (((t - 35.999 - 12.0) / 24.0).floor() as isize).max(0) as usize;
            let y1 = ((((b + 35.999 - 12.0) / 24.0).ceil() as isize) + 1)
                .clamp(0, (gy - 1) as isize) as usize;
            for cy in y0..=y1 {
                let py = 12.0 + 24.0 * cy as f64;
                if !(t - 35.999 < py && py < b + 35.999) {
                    continue;
                }
                let row = cy * gx;
                for cx in x0..=x1 {
                    let px = 12.0 + 24.0 * cx as f64;
                    if l - 35.999 < px && px < r + 35.999 {
                        blocked[row + cx] = 1;
                    }
                }
            }
        }
        for cy in 0..gy {
            let py = 12.0 + 24.0 * cy as f64;
            for cx in 0..gx {
                let px = 12.0 + 24.0 * cx as f64;
                if px < 36.0 || py < 36.0 || px > width - 36.0 || py > height - 36.0 {
                    blocked[cy * gx + cx] = 1;
                }
            }
        }
        let mut seeds: Vec<P> = Vec::new();
        if let Some(sp) = data.get("spawns").and_then(|v| v.as_object()) {
            for arr in sp.values().filter_map(|v| v.as_array()) {
                for pt in arr {
                    if let Some(a) = pt.as_array() {
                        if let (Some(x), Some(y)) = (
                            a.first().and_then(|v| v.as_f64()),
                            a.get(1).and_then(|v| v.as_f64()),
                        ) {
                            seeds.push((x, y));
                        }
                    }
                }
            }
        }
        if let Some(resp) = data.get("pve_respawns").and_then(|v| v.as_array()) {
            for r in resp.iter().filter_map(|v| v.as_array()) {
                if let (Some(x), Some(y)) = (
                    r.get(1).and_then(|v| v.as_f64()),
                    r.get(2).and_then(|v| v.as_f64()),
                ) {
                    seeds.push((x, y));
                }
            }
        }
        if let Some(zones) = data.get("pve_zones").and_then(|v| v.as_array()) {
            for z in zones {
                if let Some(f) = z.get("fields").and_then(|v| v.as_array()) {
                    if f.len() >= 5 {
                        let x = f[1].as_f64().unwrap_or(0.0);
                        let y = f[2].as_f64().unwrap_or(0.0);
                        let w = f[3].as_f64().unwrap_or(0.0);
                        let h = f[4].as_f64().unwrap_or(0.0);
                        seeds.push((x + w * 0.5, y + h * 0.5));
                    }
                }
            }
        }
        let crossings: &[(f64, f64)] = match id {
            501 => &[
                (588.0, 1548.0),
                (540.0, 1500.0),
                (1740.0, 1572.0),
                (1740.0, 2052.0),
                (996.0, 1188.0),
            ],
            502 => &[
                (1116.0, 900.0),
                (1092.0, 828.0),
                (804.0, 1476.0),
                (1572.0, 900.0),
                (2052.0, 516.0),
                (420.0, 2052.0),
            ],
            503 => &[
                (900.0, 1764.0),
                (1668.0, 1356.0),
                (1500.0, 900.0),
                (1380.0, 324.0),
            ],
            603 => &[(1188.0, 2916.0), (996.0, 2892.0)],
            31302 => &[(1380.0, 1500.0), (1140.0, 1500.0)],
            31601 => &[(843.0, 430.0), (442.0, 636.0), (1356.0, 765.0)],
            _ => &[],
        };
        seeds.extend_from_slice(crossings);

        let mut vis = vec![0u8; gx * gy];
        let mut queue = std::collections::VecDeque::new();
        for (sx, sy) in seeds {
            let cx0 = ((sx / 24.0).floor() as isize).clamp(0, (gx - 1) as isize);
            let cy0 = ((sy / 24.0).floor() as isize).clamp(0, (gy - 1) as isize);
            let mut found = None;
            'search: for rad in 0..=2isize {
                for dy in -rad..=rad {
                    for dx in -rad..=rad {
                        let nx = cx0 + dx;
                        let ny = cy0 + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < gx && (ny as usize) < gy {
                            let idx = ny as usize * gx + nx as usize;
                            if blocked[idx] == 0 {
                                found = Some((nx as usize, ny as usize));
                                break 'search;
                            }
                        }
                    }
                }
            }
            if let Some((fx, fy)) = found {
                let idx = fy * gx + fx;
                if vis[idx] == 0 {
                    vis[idx] = 1;
                    queue.push_back((fx, fy));
                }
            }
        }
        while let Some((cx, cy)) = queue.pop_front() {
            for (dx, dy) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                let nx = cx as isize + dx;
                let ny = cy as isize + dy;
                if nx >= 0 && ny >= 0 && (nx as usize) < gx && (ny as usize) < gy {
                    let idx = ny as usize * gx + nx as usize;
                    if blocked[idx] == 0 && vis[idx] == 0 {
                        vis[idx] = 1;
                        queue.push_back((nx as usize, ny as usize));
                    }
                }
            }
        }
        let unblocked = blocked.iter().filter(|&&b| b == 0).count();
        let reachable = vis.iter().filter(|&&v| v != 0).count();
        if reachable > 0 && unblocked > reachable {
            Some((gx, gy, vis))
        } else {
            None
        }
    }

    pub fn in_playable_region(&self, p: P) -> bool {
        if !self.playable_exterior.is_empty()
            && rect_contact(p, p, &self.playable_exterior, 35.999).is_some()
        {
            return false;
        }
        if let Some((gx, gy, ref vis)) = self.playable_grid {
            let cx = (p.0 / 24.0).floor() as isize;
            let cy = (p.1 / 24.0).floor() as isize;
            if cx < 0 || cy < 0 || (cx as usize) >= gx || (cy as usize) >= gy {
                return false;
            }
            if vis[cy as usize * gx + cx as usize] != 0 {
                return true;
            }
            // Allow sub-cell poses whose center is within 12px of an adjacent reachable 24px cell.
            for (dx, dy) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                let nx = cx + dx;
                let ny = cy + dy;
                if nx >= 0 && ny >= 0 && (nx as usize) < gx && (ny as usize) < gy {
                    if vis[ny as usize * gx + nx as usize] != 0 {
                        let ncx = 12.0 + 24.0 * nx as f64;
                        let ncy = 12.0 + 24.0 * ny as f64;
                        if (p.0 - ncx).abs() <= 24.0 && (p.1 - ncy).abs() <= 24.0 {
                            return true;
                        }
                    }
                }
            }
            return false;
        }
        true
    }

    fn clip_playable_motion(&self, start: P, dest: P) -> P {
        if self.playable_exterior.is_empty() {
            return dest;
        }
        match rect_contact(start, dest, &self.playable_exterior, 35.999) {
            None => dest,
            Some(h) => toward(point_at(start, dest, h), start, dest),
        }
    }

    pub fn clip_tank_motion(&self, start: P, dest: P) -> P {
        let start = self.clamp_tank_position(start);
        let (l, t, r, b) = self.bounds;
        let mut f = 1.0f64;
        for (a, z, lo, hi) in [(start.0, dest.0, l, r), (start.1, dest.1, t, b)] {
            if z > hi {
                f = f.min((hi - a) / (z - a));
            } else if z < lo {
                f = f.min((lo - a) / (z - a));
            }
        }
        let dest = self.clamp_tank_position(point_at(start, dest, f));
        self.clip_playable_motion(start, dest)
    }

    pub fn wall_contact(
        &self,
        start: P,
        dest: P,
        padding: f64,
        exclude: &[Rect],
        bullets: bool,
    ) -> Option<f64> {
        let bins = if bullets || padding == 0.0 {
            &self.bullet_bins
        } else {
            &self.move_bins
        };
        let mut rects = gather(bins, start, dest, padding);
        if !exclude.is_empty() {
            rects.retain(|r| !exclude.contains(r));
        }
        rect_contact(start, dest, &rects, padding)
    }

    /// Bullet / sight line against map walls (`wall_contact(start,end)`).
    pub fn bullet_wall(&self, start: P, end: P) -> Option<f64> {
        self.wall_contact(start, end, 0.0, &[], false)
    }

    fn walk_contact(&self, start: P, end: P, objects: bool) -> Option<f64> {
        let bins = if objects {
            &self.walk_object_bins
        } else {
            &self.walk_terrain_bins
        };
        rect_contact(start, end, &gather(bins, start, end, 36.0), 35.999)
    }

    fn walk_bounds(&self, p: P) -> bool {
        let (l, t, r, b) = self.bounds;
        l <= p.0 && p.0 <= r && t <= p.1 && p.1 <= b && self.in_playable_region(p)
    }

    fn walk_grid(p: P) -> P {
        (
            ((p.0 - 36.0) / 24.0).floor() * 24.0 + 36.0,
            ((p.1 - 36.0) / 24.0).floor() * 24.0 + 36.0,
        )
    }

    fn walk_grid_clear(&self, p: P) -> bool {
        let g = Self::walk_grid(p);
        self.walk_bounds(g) && self.walk_contact(g, g, false).is_none()
    }

    pub fn can_walk_to(&self, p: P) -> bool {
        let key = ((p.0 * 1000.0) as i64, (p.1 * 1000.0) as i64);
        if let Some(v) = self.walk_cache.borrow().get(&key) {
            return *v;
        }
        let v = self.walk_bounds(p)
            && self.walk_contact(p, p, true).is_none()
            && (self.walk_grid_clear(p) || self.walk_contact(p, p, false).is_none());
        let mut c = self.walk_cache.borrow_mut();
        if c.len() > 20000 {
            c.clear();
        }
        c.insert(key, v);
        v
    }

    pub fn can_walk_step(&self, start: P, dest: P, water: &[Rect]) -> bool {
        if !self.can_walk_to(start) || !self.can_walk_to(dest) {
            return false;
        }
        if self.walk_contact(start, dest, true).is_some()
            || rect_contact(start, dest, water, 35.999).is_some()
            || rect_contact(start, dest, &self.playable_exterior, 35.999).is_some()
            || !self.in_playable_region(dest)
        {
            return false;
        }
        if self.walk_contact(start, dest, false).is_none() {
            return true;
        }
        let mut cuts: Vec<f64> = vec![0.0, 1.0];
        for (a, b) in [(start.0, dest.0), (start.1, dest.1)] {
            if a == b {
                continue;
            }
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            let c0 = ((lo - 36.0) / 24.0).floor() as i64 + 1;
            let c1 = ((hi - 36.0) / 24.0).ceil() as i64;
            for cell in c0..c1 {
                let f = (36.0 + 24.0 * cell as f64 - a) / (b - a);
                if 0.0 < f && f < 1.0 && !cuts.contains(&f) {
                    cuts.push(f);
                }
            }
        }
        cuts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        if cuts[1..cuts.len() - 1]
            .iter()
            .any(|&t| !self.can_walk_to(point_at(start, dest, t)))
        {
            return false;
        }
        for w in cuts.windows(2) {
            if self.walk_grid_clear(point_at(start, dest, (w[0] + w[1]) / 2.0)) {
                continue;
            }
            if self
                .walk_contact(
                    point_at(start, dest, w[0]),
                    point_at(start, dest, w[1]),
                    false,
                )
                .is_some()
            {
                return false;
            }
        }
        true
    }

    pub fn is_mobile(&self, p: P, water: &[Rect]) -> bool {
        const DIRS: [(f64, f64); 8] = [
            (-1., -1.),
            (0., -1.),
            (1., -1.),
            (1., 0.),
            (1., 1.),
            (0., 1.),
            (-1., 1.),
            (-1., 0.),
        ];
        DIRS.iter()
            .any(|(x, y)| self.can_walk_step(p, (p.0 + 24.0 * x, p.1 + 24.0 * y), water))
    }

    pub fn walk_end(&self, start: P, dest: P, water: &[Rect]) -> P {
        let steps = (((dest.0 - start.0).abs().max((dest.1 - start.1).abs())) / 24.0)
            .ceil()
            .max(1.0) as i64;
        let mut end = start;
        for i in 1..=steps {
            let p = rp(point_at(start, dest, i as f64 / steps as f64));
            if !self.can_walk_step(end, p, water) {
                break;
            }
            end = p;
        }
        end
    }

    pub fn recover_walk_position(&self, pos: P, water: &[Rect], occupied: &[P]) -> Option<P> {
        if self.can_walk_to(pos) && rect_contact(pos, pos, water, 35.999).is_none() {
            return Some(pos);
        }
        if !self.walk_bounds(pos) {
            return None;
        }
        let mut rects: Vec<Rect> = Vec::new();
        for r in self
            .movement_walls
            .iter()
            .chain(&self.playable_exterior)
            .chain(water)
        {
            if !rects.contains(r) {
                rects.push(*r);
            }
        }
        let overlaps: Vec<Rect> = rects
            .iter()
            .copied()
            .filter(|r| rect_contact(pos, pos, [r], 35.999).is_some())
            .collect();
        if overlaps.is_empty() {
            return None;
        }
        let mut xs = vec![pos.0];
        let mut ys = vec![pos.1];
        let mut exits = Vec::new();
        for &(l, t, r, b) in &overlaps {
            let ds = [
                pos.0 - (l - 36.0),
                r + 36.0 - pos.0,
                pos.1 - (t - 36.0),
                b + 36.0 - pos.1,
            ];
            let nearest = ds.iter().cloned().fold(f64::INFINITY, f64::min);
            let sides: Vec<usize> = (0..4).filter(|&i| ds[i] <= nearest + 0.001).collect();
            if sides.contains(&0) {
                xs.push((l - 36.0).floor());
            }
            if sides.contains(&1) {
                xs.push((r + 36.0).ceil());
            }
            if sides.contains(&2) {
                ys.push((t - 36.0).floor());
            }
            if sides.contains(&3) {
                ys.push((b + 36.0).ceil());
            }
            exits.push((l, t, r, b, sides));
        }
        let others: Vec<Rect> = rects
            .iter()
            .copied()
            .filter(|r| !overlaps.contains(r))
            .collect();
        let mut legal: Vec<P> = Vec::new();
        for &x in &xs {
            for &y in &ys {
                let d = (x, y);
                if d == pos || (x - pos.0).abs().max((y - pos.1).abs()) > 24.0 {
                    continue;
                }
                if !self.can_walk_to(d) || rect_contact(d, d, &rects, 35.999).is_some() {
                    continue;
                }
                if occupied.iter().any(|o| dist(d, *o) < 72.0)
                    || rect_contact(pos, d, &others, 35.999).is_some()
                {
                    continue;
                }
                let ok = exits.iter().all(|(l, t, r, b, s)| {
                    (s.contains(&0) && x <= l - 36.0)
                        || (s.contains(&1) && x >= r + 36.0)
                        || (s.contains(&2) && y <= t - 36.0)
                        || (s.contains(&3) && y >= b + 36.0)
                });
                if ok && !legal.contains(&d) {
                    legal.push(d);
                }
            }
        }
        legal.into_iter().min_by(|a, b| {
            (dist(pos, *a), *a)
                .partial_cmp(&(dist(pos, *b), *b))
                .unwrap()
        })
    }

    pub fn unstuck_position(
        &self,
        pos: P,
        water: &[Rect],
        occupied: &[P],
        max_radius: f64,
    ) -> Option<P> {
        let pos = self.clamp_tank_position(pos);
        let valid = |p: P| {
            self.clamp_tank_position(p) == p
                && self.in_playable_region(p)
                && self.can_walk_to(p)
                && self.wall_contact(p, p, 35.999, &[], false).is_none()
                && (water.is_empty() || rect_contact(p, p, water, 35.999).is_none())
                && !occupied.iter().any(|o| dist(p, *o) < 72.0)
                && self.is_mobile(p, water)
        };
        if valid(pos) {
            return Some(pos);
        }
        if let Some(rec) = self.recover_walk_position(pos, water, occupied) {
            if valid(rec) {
                return Some(rec);
            }
        }
        for r in [
            4., 8., 12., 16., 20., 24., 30., 36., 44., 52., 60., 72., 84., 96., 120., 144., 168.,
            192.,
        ] {
            if r > max_radius {
                break;
            }
            let mut best: Option<(f64, P)> = None;
            for i in 0..16 {
                let ang = i as f64 * std::f64::consts::PI / 8.0;
                let c = (
                    pyround(pos.0 + ang.cos() * r) as f64,
                    pyround(pos.1 + ang.sin() * r) as f64,
                );
                if !valid(c) {
                    continue;
                }
                let d = dist(pos, c);
                if best.map_or(true, |(bd, _)| d < bd) {
                    best = Some((d, c));
                }
            }
            if let Some((_, b)) = best {
                return Some(b);
            }
        }
        None
    }

    fn mobile_tank_landing(&self, start: P, dest: P, water: &[Rect]) -> P {
        if self.in_playable_region(dest)
            && self.can_walk_to(dest)
            && self.wall_contact(dest, dest, 35.999, &[], false).is_none()
            && (water.is_empty() || rect_contact(dest, dest, water, 35.999).is_none())
            && self.is_mobile(dest, water)
        {
            return dest;
        }
        let start = self.clamp_tank_position(start);
        let steps = ((dest.0 - start.0).abs().max((dest.1 - start.1).abs()))
            .ceil()
            .max(1.0) as i64;
        let mut previous = dest;
        for i in (0..steps).rev() {
            let p = rp(point_at(start, dest, i as f64 / steps as f64));
            if p == previous {
                continue;
            }
            previous = p;
            if !self.in_playable_region(p)
                || !self.can_walk_to(p)
                || self.wall_contact(p, p, 35.999, &[], false).is_some()
            {
                continue;
            }
            if !water.is_empty() && rect_contact(p, p, water, 35.999).is_some() {
                continue;
            }
            if self.is_mobile(p, water) {
                return p;
            }
        }
        self.unstuck_position(dest, water, &[], 192.0)
            .or_else(|| self.unstuck_position(start, water, &[], 192.0))
            .unwrap_or(start)
    }

    pub fn clear_tank_landing(
        &self,
        start: P,
        dest: P,
        water: &[Rect],
        ignore_walls: bool,
        stop_at_walls: bool,
    ) -> P {
        let start = self.clamp_tank_position(start);
        let mut dest = self.clip_playable_motion(start, self.clamp_tank_position(dest));
        let landing: Vec<Rect> = self
            .movement_walls
            .iter()
            .chain(&self.playable_exterior)
            .copied()
            .collect();
        if stop_at_walls && !ignore_walls && start != dest {
            if let Some(h) = self.wall_contact(start, dest, 35.999, &[], false) {
                if 0.0 < h && h < 1.0 {
                    let c = toward(point_at(start, dest, (h - 0.001).max(0.0)), start, dest);
                    if self.can_walk_to(c) && self.wall_contact(c, c, 35.999, &[], false).is_none()
                    {
                        dest = c;
                    }
                }
            }
        }
        if ignore_walls {
            if self.in_playable_region(dest)
                && self.can_walk_to(dest)
                && self.wall_contact(dest, dest, 35.999, &[], false).is_none()
                && (water.is_empty() || rect_contact(dest, dest, water, 35.999).is_none())
                && self.is_mobile(dest, water)
            {
                return dest;
            }
            if !self.in_playable_region(dest) {
                return self.mobile_tank_landing(start, dest, water);
            }
            if let Some(f) = self.unstuck_position(dest, water, &[], 192.0) {
                return f;
            }
            return self.mobile_tank_landing(start, dest, water);
        }
        for _ in 0..landing.len().max(1) {
            let blocked: Vec<Rect> = landing
                .iter()
                .copied()
                .filter(|r| rect_contact(dest, dest, [r], 35.999).is_some())
                .collect();
            if blocked.is_empty() {
                return self.mobile_tank_landing(start, dest, water);
            }
            if !stop_at_walls {
                if let Some(f) = self.unstuck_position(dest, water, &[], 48.0) {
                    return f;
                }
            }
            let f = blocked
                .iter()
                .filter_map(|r| rect_contact(start, dest, [r], 36.0))
                .fold(None, |a: Option<f64>, h| Some(a.map_or(h, |x| x.min(h))))
                .unwrap_or(0.0);
            if f <= 0.0 {
                return self.mobile_tank_landing(start, start, water);
            }
            let nxt = toward(point_at(start, dest, f), start, dest);
            if nxt == dest {
                break;
            }
            dest = nxt;
        }
        self.mobile_tank_landing(start, start, water)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_round_and_contacts() {
        assert_eq!(pyround(2.5), 2);
        assert_eq!(pyround(3.5), 4);
        assert_eq!(pyround(-2.5), -2);
        assert_eq!(pyround(2.6), 3);
        assert_eq!(
            circle_contact((0., 0.), (100., 0.), (50., 0.), (50., 0.), 10.0),
            Some(0.4)
        );
        assert_eq!(
            rect_contact((0., 5.), (100., 5.), [&(50., 0., 60., 10.)], 0.0),
            Some(0.5)
        );
        assert_eq!(
            rect_contact((0., 50.), (100., 50.), [&(50., 0., 60., 10.)], 0.0),
            None
        );
    }

    #[test]
    fn real_map_walking_and_landing() {
        if !super::super::data::init_for_tests() {
            return;
        }
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        let conn =
            rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let m = BattleMap::load(&conn, 19).expect("map 19");
        let s = m.spawn(1, 0, false);
        assert!(m.can_walk_to(s), "spawn must be walkable");
        assert!(m.is_mobile(s, &[]));
        let far = (s.0 + 2000.0, s.1);
        let landed = m.clear_tank_landing(s, m.clip_tank_motion(s, far), &[], false, false);
        assert!(m.can_walk_to(landed));
    }

    #[test]
    fn map12_terrain_walls_and_dash_landings() {
        if !super::super::data::init_for_tests() {
            return;
        }
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        let conn =
            rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let m = BattleMap::load(&conn, 12).expect("map 12");
        let terrain = m.base_terrain_walls();
        assert_eq!(terrain.len(), MAP12_TERRAIN_WALLS.len());
        let area: f64 = terrain.iter().map(|r| (r.2 - r.0) * (r.3 - r.1)).sum();
        assert_eq!(area, 980_928.0);
        // Interior crystal wall and border walls must block walking and bullets.
        assert!(!m.can_walk_to((1200.0, 200.0)));
        assert!(!m.can_walk_to((600.0, 1300.0)));
        assert!(m
            .wall_contact((1100.0, 200.0), (1300.0, 200.0), 0.0, &[], true)
            .is_some());
        // Every spawn & respawn on Map 12 must be walkable and mobile.
        for respawn in [false, true] {
            for camp in [1u8, 2u8] {
                for idx in 0..5 {
                    let sp = m.spawn(camp, idx, respawn);
                    assert!(
                        m.can_walk_to(sp) && m.is_mobile(sp, &[]),
                        "map12 spawn camp={camp} idx={idx} respawn={respawn} at {sp:?} must be clear & mobile"
                    );
                }
            }
        }
        // Simulate dash/jump skills (e.g. Aquaman E 480px, wall-stop dashes, wall-piercing blinks)
        // from walkable cells near every Map 12 wall in all 8 directions.
        let dirs: [(f64, f64); 8] = [
            (1.0, 0.0),
            (-1.0, 0.0),
            (0.0, 1.0),
            (0.0, -1.0),
            (0.7071, 0.7071),
            (-0.7071, 0.7071),
            (0.7071, -0.7071),
            (-0.7071, -0.7071),
        ];
        // Sample real walkable cells adjacent to Map 12 walls across the entire arena
        // and simulate dash/jump skills (Aquaman E 480px, wall-stop dashes, wall-piercing blinks)
        // in all 8 directions.
        let mut probes: Vec<P> = Vec::new();
        let mut idx = 0usize;
        for gy in (180..=1452).step_by(48) {
            for gx in (108..=1884).step_by(48) {
                let p = (gx as f64, gy as f64);
                if m.can_walk_to(p)
                    && m.wall_contact(p, p, 35.999, &[], false).is_none()
                    && m.is_mobile(p, &[])
                    && m.wall_contact(p, p, 96.0, &[], false).is_some()
                {
                    if idx % 4 == 0 {
                        probes.push(p);
                    }
                    idx += 1;
                }
            }
        }
        assert!(probes.len() >= 30, "expected >= 30 near-wall probes, got {}", probes.len());
        for &start in &probes {
            for &(dx, dy) in &dirs {
                for &dist_px in &[120.0, 300.0, 480.0] {
                    let dest = (start.0 + dx * dist_px, start.1 + dy * dist_px);
                    for &(ignore_walls, stop_at_walls) in
                        &[(false, false), (false, true), (true, false)]
                    {
                        let landed = m.clear_tank_landing(
                            start,
                            dest,
                            &[],
                            ignore_walls,
                            stop_at_walls,
                        );
                        assert!(
                            m.in_playable_region(landed)
                                && m.can_walk_to(landed)
                                && m.wall_contact(landed, landed, 35.999, &[], false).is_none()
                                && m.is_mobile(landed, &[]),
                            "stuck landing on map12: start={start:?} dest={dest:?} ignore={ignore_walls} stop={stop_at_walls} -> {landed:?}"
                        );
                    }
                }
            }
        }
    }
}
