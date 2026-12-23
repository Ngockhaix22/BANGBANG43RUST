//! Port of `server/battle_runtime.py`: `BattleArena` (event heap, actors, buffs, ticks) and the
//! shared `TankActions` base behaviour. Tank-specific behaviour lives in `kits::*` behind the
//! [`Kit`] trait, mirroring the Python subclasses' overridden hooks.

use super::data::{buff, buff_meta, skill, table_row, tank_stats, Row, RowExt};
use super::geometry::{
    circle_contact, dist, point_at, pyround, rect_contact, rp, BattleMap, Rect, P,
    TANK_CONTACT_RADIUS,
};
use super::kits::Kit;
use super::num::{
    apply_damage, ceil_i, d, damage_amount, dl, heal, quantize, to_f64, DamageArgs, Dec, School,
    Shield,
};
use super::protocol::{
    blown, expired, move_event, props, skill_event, stop_move, Packet, Packets, Scene, W,
};
use indexmap::IndexMap;
use serde_json::{json, Map, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

pub const DIRECTIONS: [(f64, f64); 9] = [
    (-1., -1.),
    (0., -1.),
    (1., -1.),
    (1., 0.),
    (1., 1.),
    (0., 1.),
    (-1., 1.),
    (-1., 0.),
    (0., 0.),
];
const ATTR_SKIP: [i64; 18] = [
    416412, 416413, 416415, 416416, 388112, 336106, 344207, 358923, 305110, 305111, 305112, 305314,
    381203, 381204, 391103, 391104, 391105, 330122,
];
const SPEED_SKIP: [i64; 4] = [391103, 391104, 391105, 330122];

fn combat_attrs(key: &str) -> &'static [i64] {
    match key {
        "iAttack" => &[1, 4],
        "iEgAtk" => &[1, 5],
        "iArmor" => &[2, 6],
        "iEgArmor" => &[2, 7],
        "iCentesis" => &[3, 8],
        "iEgCtsis" => &[3, 9],
        _ => &[],
    }
}

fn seal_mask(slot: u8) -> i64 {
    match slot {
        0 => 1,
        1 => 2,
        2 => 4,
        10 => 8,
        4 => 16,
        _ => 0,
    }
}

// ------------------------------------------------------------------ actor

/// Tank / NPC description (`info` dict in Python).
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub acct_id: u32,
    pub name: String,
    pub tank_id: i64,
    pub tank_level: i64,
    pub tank_strength: i64,
    pub tank_ext: i64,
    pub human: bool,
    pub in_room: bool,
    pub spawn_index: usize,
    /// (attribute, kind, value) frozen crystal build.
    pub crystals: Vec<(i64, i64, Dec)>,
    pub guild: Value,
    pub battle_level: i64,
    pub battle_exp: i64,
    /// Other flags (`npc_template`, `map_object`, `bomb_cart`, `robo`, `death_floor`, ...).
    pub extra: Map<String, Value>,
}

impl Info {
    pub fn flag(&self, k: &str) -> bool {
        self.extra
            .get(k)
            .map(|v| {
                v.as_bool()
                    .unwrap_or(v.as_i64().map_or(!v.is_null(), |n| n != 0))
            })
            .unwrap_or(false)
    }
    pub fn int(&self, k: &str) -> i64 {
        self.extra.get(k).and_then(|v| v.as_i64()).unwrap_or(0)
    }
    pub fn npc(&self) -> bool {
        self.flag("npc_template")
    }
}

pub type Motion = (P, P, i64, i64);

pub struct Actor {
    pub id: u32,
    pub info: Info,
    pub camp: u8,
    pub stats: HashMap<String, String>,
    pub position: P,
    pub spawn: P,
    pub motion: Option<Motion>,
    pub motion_kind: u8,
    pub hp: Dec,
    pub max_hp: Dec,
    pub mp: i64,
    pub generation: u32,
    pub forced_until: i64,
    pub cooldowns: IndexMap<u8, i64>,
    pub last_speed: i64,
    pub speed_lock: Option<u32>,
    pub buff_started: IndexMap<i64, i64>,
    pub buff_stacks: HashMap<i64, i64>,
    pub buff_versions: HashMap<i64, i64>,
    pub buff_sources: HashMap<i64, u32>,
    pub shields: Vec<Shield>,
    pub last_interval: i64,
    pub last_attack: Option<(i64, i64, u32)>,
    pub respawn_at: i64,
    pub pk_safe_until: i64,
    pub crystal_crits: HashMap<(u32, u64), bool>,
    pub crystal_heal_at: i64,
    pub damage_credit: Option<(u32, u32)>,
    /// `self.dash_id`: a dash flight only runs while its id is current.
    pub dash_id: u32,
    pub map_rect: Option<Rect>,
    pub map_shield_hits: i64,
    /// State other kits attach to this actor (`target.caocao_hostage = ...` in Python).
    pub ext: ActorExt,
    pub kit: &'static dyn Kit,
    pub state: Box<dyn Any + Send>,
}

/// Attributes that *other* actors' kits set on this actor in the original
/// (`noel_box`, `dora_travel`, `dracula_ritual`, `caocao_hostage`, `athena_shield`,
/// `water_motion_reclip`). The core reads them like `TankActions` does.
#[derive(Clone, Debug)]
pub struct StatLoan {
    pub values: HashMap<String, Dec>,
    pub end: i64,
    pub armor_buff: i64,
    pub attack_buff: i64,
}

#[derive(Clone, Debug, Default)]
pub struct ActorExt {
    pub noel_box: Option<u32>,
    pub dora_travel: Option<u64>,
    pub dracula_ritual: Option<u64>,
    pub caocao_hostage: Option<Hostage>,
    pub athena_shield: Option<AthenaGrant>,
    pub water_motion_reclip: Option<WaterReclip>,
    pub map_ammo: Option<(i64, i32)>,
    pub map_ammo_shot: Option<(u32, u32, i64, u32)>,
    pub stat_loans: HashMap<String, StatLoan>,
    pub dora_next_tick: i64,
    pub portal_safe_until: i64,
}

#[derive(Clone, Debug)]
pub struct Hostage {
    pub serial: u64,
    pub owner: u32,
    pub generation: u32,
    pub end: i64,
}

#[derive(Clone, Debug)]
pub struct AthenaGrant {
    pub owner: u32,
    pub generation: u32,
    pub absorbed: Dec,
    pub step: Dec,
}

#[derive(Clone, Debug)]
pub struct WaterReclip {
    pub generation: u32,
    pub motion: Motion,
    /// `record['origin']['motion']`.
    pub origin_motion: Option<Motion>,
}

impl Actor {
    /// `dracula_ritual or caocao_hostage`: held by another tank's skill.
    pub fn held(&self) -> bool {
        self.ext.dracula_ritual.is_some() || self.ext.caocao_hostage.is_some()
    }

    pub fn alive(&self) -> bool {
        self.hp > Dec::ZERO && self.info.in_room
    }

    pub fn human(&self) -> bool {
        !self.info.npc() && self.info.human
    }

    pub fn position_at(&self, now: i64) -> P {
        let Some((start, dest, begin, end)) = self.motion else {
            return self.position;
        };
        let span = end - begin;
        let f = if span <= 1 {
            if now >= begin + 1 {
                1.0
            } else if now <= begin {
                0.0
            } else {
                (now - begin) as f64
            }
        } else {
            ((now - begin) as f64 / span as f64).clamp(0.0, 1.0)
        };
        (
            pyround(start.0 + (dest.0 - start.0) * f) as f64,
            pyround(start.1 + (dest.1 - start.1) * f) as f64,
        )
    }

    pub fn st<T: 'static>(&self) -> &T {
        self.state.downcast_ref::<T>().expect("kit state type")
    }

    pub fn st_mut<T: 'static>(&mut self) -> &mut T {
        self.state.downcast_mut::<T>().expect("kit state type")
    }

    pub fn stat_i(&self, k: &str) -> i64 {
        self.stats.i(k)
    }
}

// ------------------------------------------------------------------ flights & events

#[derive(Clone, Debug)]
pub struct Flight {
    pub kind: String, // "bullet" | "dash" | kit-specific
    pub id: u32,
    pub start: P,
    pub end: P,
    pub begin: i64,
    pub finish: i64,
    pub previous: i64,
    pub raw: Dec,
    pub school: School,
    pub basic: bool,
    pub template: i64,
    pub proc_: bool,
    pub source_generation: u32,
    pub target: Option<u32>,
    pub target_generation: Option<u32>,
    pub pos: P,
    pub speed: i64,
    pub attacker_ap: Option<Dec>,
    pub lifesteal: Dec,
    pub reflected: bool,
    pub power: Dec,
    pub hits: HashSet<(u32, u32)>,
    pub through_walls: bool,
    pub attack_key: (u32, u32, i64, u32),
    pub hp_fraction: Option<Dec>,
    pub critical_display: bool,
    /// Kakashi borrowed-E session serial (when flight was queued inside `run_borrowed`).
    pub borrow_serial: Option<u64>,
    /// Kit-specific shared cast state (`flight['context']`) and extra fields.
    pub context: Value,
}

impl Flight {
    /// `flight['attack_key']` as the arena's damage-context key (None when the dict has no key).
    pub fn context_key(&self) -> Option<(u32, u64)> {
        if self.attack_key == (0, 0, 0, 0) {
            None
        } else {
            Some((
                self.attack_key.0,
                ((self.attack_key.3 as u64) << 20) ^ self.attack_key.2 as u64,
            ))
        }
    }

    /// A flight dict with only the base keys (`kind`, ids and times are filled by the caller).
    pub fn blank(_src: u32, source_generation: u32) -> Flight {
        Flight {
            kind: "bullet".into(),
            id: 0,
            start: (0.0, 0.0),
            end: (0.0, 0.0),
            begin: 0,
            finish: 0,
            previous: 0,
            raw: Dec::ZERO,
            school: School::Physical,
            basic: false,
            template: 0,
            proc_: false,
            source_generation,
            target: None,
            target_generation: None,
            pos: (0.0, 0.0),
            speed: 0,
            attacker_ap: None,
            lifesteal: Dec::ZERO,
            reflected: false,
            power: Dec::ZERO,
            hits: HashSet::new(),
            through_walls: false,
            attack_key: (0, 0, 0, 0),
            hp_fraction: None,
            critical_display: false,
            borrow_serial: None,
            context: Value::Null,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Kind {
    Flight(Box<Flight>),
    Damage {
        generation: u32,
        raw: Dec,
        buff_id: i64,
        version: i64,
        target: Option<u32>,
        source_generation: Option<u32>,
    },
    Respawn(u32),
    Unbuff((u32, i64), u32),
    ObjectExpire(u32),
    MapAmmoShot(Box<Flight>),
    /// Kit event: name + JSON payload (cast dicts are referenced by a cast serial inside).
    Custom(String, Value),
}

#[derive(Clone, Debug)]
pub struct Pending {
    pub due: i64,
    pub serial: u64,
    pub ev: Ev,
}

impl PartialEq for Pending {
    fn eq(&self, o: &Self) -> bool {
        (self.due, self.serial) == (o.due, o.serial)
    }
}

impl PartialOrd for Pending {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        (self.due, self.serial).partial_cmp(&(o.due, o.serial))
    }
}

#[derive(Clone, Debug)]
pub enum Ev {
    Actor(u32, Kind),
    Spawn(u32),
    MapTick,
    PkTick,
}

// ------------------------------------------------------------------ PK bookkeeping (pk_rules)

#[derive(Clone, Debug, Default)]
pub struct Pk {
    pub match_started_at: i64,
    pub begin: i64,
    pub end: i64,
    pub finished: bool,
    pub winner: u8,
    pub scores: [i64; 3],
    pub stats: IndexMap<u32, [i64; 21]>,
    pub contributors: HashMap<u32, HashMap<u32, (u32, u32, i64)>>,
    pub streaks: HashMap<u32, i64>,
    pub multi: HashMap<u32, (i64, i64)>,
    pub first_blood: bool,
    pub structure_damage: HashMap<u32, Dec>,
    pub intro_until: i64,
    pub elapsed: i64,
    pub match_uuid: String,
    /// Presentation-only intro locks `(actor, id1, id2, id3)` removed by the first map tick.
    pub intro_buffs: Vec<(u32, u32, u32, u32)>,
}

// ------------------------------------------------------------------ arena

pub struct Arena {
    pub scene_id: u32,
    pub geometry: BattleMap,
    pub actors: IndexMap<u32, Actor>,
    pub active_buffs: IndexMap<(u32, i64), (u32, i64)>,
    pub objects: IndexMap<u32, String>,
    pub pk: Option<Pk>,
    pub serial: u32,
    event_serial: u64,
    /// `BattleArena.pending` (CPython heapq layout).
    pub pending: Vec<Pending>,
    pub clock_ms: i64,
    pub event_now: Option<i64>,
    pub damage_context: Option<(u32, u64)>,
    pub forced_basic_actor: Option<u32>,
    pub current_flight: Option<Flight>,
    pub current_slot: Option<u8>,
    /// Kakashi borrowed-E capture `(host_id, serial)` + active pen/mult/hit-set.
    pub borrow_capture: Option<(u32, u64)>,
    pub borrow_host_kit: Option<&'static dyn Kit>,
    pub borrow_host_speed: Option<i64>,
    pub borrow_pen: Option<Dec>,
    pub borrow_mult: Option<Dec>,
    pub borrow_hits: HashSet<(u32, u32)>,
    pub borrow_buffs: Vec<i64>,
    pub borrow_host_damage: Option<fn(&mut Arena, u32, u32, bool, bool, bool, u32, i64) -> Packets>,
    pub rng: super::pyrandom::PyRandom,
    /// `arena._shared_input_dispatch`: `handle` skips its eager tick.
    pub shared_input_dispatch: bool,
    /// Map objects + game-mode runtimes (installed in `start_pk`, ticked by `Ev::MapTick`).
    pub modes: super::modes::ModeRuntime,
    /// PvE NPC respawns produced while `Ev::MapTick` temporarily owns `modes`.
    pub pve_pending_spawns: Vec<super::pve::chapters::PendingSpawn>,
    pub pve_pending_rule_clears: Vec<i64>,
    pub pve_pending_destroyed_objects: Vec<(u32, i64)>,
    pub pve_pending_rule_kills: Vec<(i64, i64, i64, bool, i64)>,
    pub pve_open_doors: Vec<i64>,
    /// PvE damage/grade ledger remains reachable while `MapTick` owns `modes` locally.
    pub pve_damage: Dec,
    pub pve_score_ledger: super::pve::scoring::PveScoringLedger,
    /// PvE lives stay reachable while `Ev::MapTick` temporarily owns modes.
    pub pve_lives: i32,
    pub pve_player_death_pending: Option<(u32, i64)>,
    pub pve_boss_death_pending: Option<i64>,
    /// `arena.bot_brains`, `arena.navigation` and the AI tick counters.
    pub bots: super::bot::BotState,
    pub tank_test: bool,
    pub multiplayer: bool,
    /// Server-only presentation fix (not in the Python original, OFF by default so the byte-diff
    /// harness stays identical): map turrets (`iType 4`, e.g. "Pháo Đài (Stars War)" 1152/1153)
    /// have a 24×24 template box — only the barrel — while the sprite is 120×120. When set,
    /// bullets hit a 72×72 body box instead. Movement collision is unchanged.
    pub wide_turret_hitbox: bool,
    /// Live-only Triệu Vân rules (off for Python diffs): basic shots always heal a flat 25% of
    /// damage (stacks only raise E / R), and a Space that pulls someone blinks him to its centre.
    pub zhaoyun_live_rules: bool,
    /// Live-only siege order on the base maps (off for Python diffs, where only the base is
    /// locked): the big tower takes no damage while a small tower of its camp stands. Set it
    /// before `start_pk`; the lock itself lives in `MapObjectState::unlocked_by`.
    pub small_towers_guard_big: bool,
    /// Live-only (off for Python diffs): a hero coming back to life keeps only 20% of what was
    /// left of each skill cooldown, recharge timer and Guild skill, see `cut_cooldowns`.
    pub respawn_cuts_cooldowns: bool,
    /// Hook for the bot brain (`bot_ai.tick`), set by the owner of the arena.
    pub bot_tick: Option<fn(&mut Arena, i64) -> Packets>,
    /// Hook for map scripts (`map_objects.tick` and friends).
    pub map_tick: Option<fn(&mut Arena, i64) -> Packets>,
}

impl Arena {
    pub fn new(scene_id: u32, geometry: BattleMap, seed: u64) -> Arena {
        Arena {
            scene_id,
            geometry,
            actors: IndexMap::new(),
            active_buffs: IndexMap::new(),
            objects: IndexMap::new(),
            pk: None,
            serial: 0,
            event_serial: 0,
            pending: Vec::new(),
            clock_ms: 0,
            event_now: None,
            damage_context: None,
            forced_basic_actor: None,
            current_flight: None,
            current_slot: None,
            borrow_capture: None,
            borrow_host_kit: None,
            borrow_host_speed: None,
            borrow_pen: None,
            borrow_mult: None,
            borrow_hits: HashSet::new(),
            borrow_buffs: Vec::new(),
            borrow_host_damage: None,
            rng: super::pyrandom::PyRandom::new(seed),
            shared_input_dispatch: false,
            modes: Default::default(),
            pve_pending_spawns: Vec::new(),
            pve_pending_rule_clears: Vec::new(),
            pve_pending_destroyed_objects: Vec::new(),
            pve_pending_rule_kills: Vec::new(),
            pve_open_doors: Vec::new(),
            pve_damage: Dec::ZERO,
            pve_score_ledger: Default::default(),
            pve_lives: 3,
            pve_player_death_pending: None,
            pve_boss_death_pending: None,
            bots: Default::default(),
            tank_test: false,
            multiplayer: true,
            wide_turret_hitbox: false,
            zhaoyun_live_rules: false,
            small_towers_guard_big: false,
            respawn_cuts_cooldowns: false,
            bot_tick: None,
            map_tick: None,
        }
    }

    pub fn clock(&self) -> i64 {
        self.clock_ms
    }

    pub fn now(&self) -> i64 {
        self.event_now.unwrap_or(self.clock_ms)
    }

    pub fn event_serial(&self) -> u64 {
        self.event_serial
    }

    pub fn set_event_serial(&mut self, v: u64) {
        self.event_serial = v;
    }

    pub fn a(&self, id: u32) -> &Actor {
        &self.actors[&id]
    }

    pub fn am(&mut self, id: u32) -> &mut Actor {
        self.actors.get_mut(&id).expect("actor")
    }

    pub fn has(&self, id: u32) -> bool {
        self.actors.contains_key(&id)
    }

    pub fn ids(&self) -> Vec<u32> {
        self.actors.keys().copied().collect()
    }

    pub fn new_id(&mut self, object_type: u32) -> u32 {
        self.serial += 1;
        (object_type << 26) | self.serial
    }

    pub fn queue(&mut self, due: i64, ev: Ev) {
        self.event_serial += 1;
        let serial = self.event_serial;
        super::heapq::heappush(&mut self.pending, Pending { due, serial, ev });
    }

    /// `TankActions._queue(due, kind, *data)`.
    pub fn q(&mut self, owner: u32, due: i64, kind: Kind) {
        let cap = self
            .borrow_capture
            .filter(|&(h, _)| h == owner)
            .map(|(_, s)| s);
        let kind = match kind {
            Kind::Flight(mut f) => {
                if f.kind == "bullet" && f.attacker_ap.is_none() {
                    f.attacker_ap =
                        Some(self.combat_stat(owner, "iAttack", f.begin.max(due.min(f.begin))));
                }
                if f.borrow_serial.is_none() {
                    f.borrow_serial = cap;
                }
                Kind::Flight(f)
            }
            Kind::Custom(name, data) if cap.is_some() && name != "__borrow_ev" => Kind::Custom(
                "__borrow_ev".into(),
                serde_json::json!({"s": cap.unwrap(), "k": name, "d": data}),
            ),
            k => k,
        };
        self.queue(due, Ev::Actor(owner, kind));
    }

    pub fn qc(&mut self, owner: u32, due: i64, name: &str, data: Value) {
        if let Some((_, s)) = self.borrow_capture.filter(|&(h, _)| h == owner) {
            if name != "__borrow_ev" {
                self.queue(
                    due,
                    Ev::Actor(
                        owner,
                        Kind::Custom(
                            "__borrow_ev".into(),
                            serde_json::json!({"s": s, "k": name, "d": data}),
                        ),
                    ),
                );
                return;
            }
        }
        self.queue(due, Ev::Actor(owner, Kind::Custom(name.to_string(), data)));
    }

    /// Removes pending enemy bullet flights matching `predicate(pos)` and returns S1564 expired_bullets.
    pub fn erase_enemy_bullets<F: FnMut(P) -> bool>(
        &mut self,
        id: u32,
        now: i64,
        mut predicate: F,
    ) -> Packets {
        let my_camp = self.a(id).camp;
        let mut ids: Vec<u32> = Vec::new();
        let mut keep = Vec::with_capacity(self.pending.len());
        for event in std::mem::take(&mut self.pending) {
            let mut drop_it = false;
            if let Ev::Actor(owner, Kind::Flight(ref f)) = event.ev {
                if f.kind == "bullet"
                    && self.has(owner)
                    && self.a(owner).camp != my_camp
                {
                    let pos = if f.target.is_some() {
                        f.pos
                    } else {
                        let frac = ((now - f.begin) as f64 / (f.finish - f.begin).max(1) as f64)
                            .clamp(0.0, 1.0);
                        point_at(f.start, f.end, frac)
                    };
                    if predicate(pos) {
                        ids.push(f.id);
                        drop_it = true;
                    }
                }
            }
            if !drop_it {
                keep.push(event);
            }
        }
        self.pending = keep;
        super::heapq::heapify(&mut self.pending);
        if ids.is_empty() {
            return vec![];
        }
        ids.sort_unstable();
        ids.dedup();
        vec![Scene {
            expired_bullets: ids.into_iter().map(|i| W::default().u32(i).done()).collect(),
            ..Default::default()
        }
        .packet()]
    }

    pub fn pk_finished(&self) -> bool {
        self.pk.as_ref().map_or(false, |p| p.finished)
    }

    pub fn pos_at(&self, id: u32, now: i64) -> P {
        if let Some(p) = self.a(id).kit.position_override(self, id, now) {
            p
        } else {
            self.a(id).position_at(now)
        }
    }

    /// Removes the pending flight events of `flight_id` (water-wall cut).
    fn cancel_flight(&mut self, flight_id: u32) -> bool {
        let before = self.pending.len();
        self.pending
            .retain(|e| !matches!(&e.ev, Ev::Actor(_, Kind::Flight(f)) if f.id == flight_id));
        if before != self.pending.len() {
            super::heapq::heapify(&mut self.pending);
            true
        } else {
            false
        }
    }

    pub fn water_rects(&self, now: i64) -> Vec<Rect> {
        let mut out = Vec::new();
        for a in self.actors.values() {
            out.extend(a.kit.water_rects(self, a.id, now));
        }
        out
    }

    pub fn clip_motion(&self, start: P, dest: P, now: i64, ignore_walls: bool) -> P {
        let mut dest = self.geometry.clip_tank_motion(start, dest);
        let water = self.water_rects(now);
        if !ignore_walls {
            if let Some(h) = rect_contact(start, dest, &water, 36.0 - 0.001) {
                dest = rp(point_at(start, dest, (h - 0.0001).max(0.0)));
            }
        }
        self.geometry.clear_tank_landing(
            self.geometry.clamp_tank_position(start),
            dest,
            &water,
            ignore_walls,
            false,
        )
    }

    pub fn free_position(&self, pos: P, now: i64, extra: &[Rect], occupied: &[P]) -> Option<P> {
        let pos = self.geometry.clamp_tank_position(pos);
        let mut rects = self.water_rects(now);
        rects.extend_from_slice(extra);
        let mut cands = vec![pos];
        for &(l, t, r, b) in &rects {
            for c in [
                (pyround(l - 36.0) as f64, pos.1),
                (pyround(r + 36.0) as f64, pos.1),
                (pos.0, pyround(t - 36.0) as f64),
                (pos.0, pyround(b + 36.0) as f64),
            ] {
                if !cands.contains(&c) {
                    cands.push(c);
                }
            }
        }
        cands
            .into_iter()
            .filter(|&p| {
                self.geometry.clamp_tank_position(p) == p
                    && self.geometry.in_playable_region(p)
                    && rect_contact(p, p, &rects, 36.0 - 0.001).is_none()
                    && self
                        .geometry
                        .wall_contact(p, p, 36.0 - 0.001, &[], false)
                        .is_none()
                    && occupied.iter().all(|q| dist(p, *q) >= 72.0)
            })
            .min_by(|a, b| {
                (dist(pos, *a), *a)
                    .partial_cmp(&(dist(pos, *b), *b))
                    .unwrap()
            })
    }

    pub fn input_open(&self, now: i64, actor: Option<u32>) -> bool {
        if let Some(id) = actor {
            if !self.has(id) {
                return false;
            }
        }
        if let Some(pk) = &self.pk {
            if pk.finished || now < pk.intro_until {
                return false;
            }
        }
        true
    }

    // ------------------------------------------------------------- tick

    /// `BattleArena.tick`.
    pub fn tick(&mut self, now: i64) -> Packets {
        self.clock_ms = self.clock_ms.max(now);
        if let Some(pk) = &self.pk {
            if now < pk.intro_until || pk.finished {
                return vec![];
            }
        }
        if matches!(self.geometry.id, 30 | 40)
            && self.modes.death.as_ref().map_or(false, |d| {
                d.round_phase == super::modes::death::RoundPhase::Result
            })
        {
            let mut dm = self.modes.death.take();
            let out = if let Some(ref mut death) = dm {
                death.check_transition(self, now)
            } else {
                vec![]
            };
            self.modes.death = dm;
            return out;
        }
        let deadline = self.pk.as_ref().filter(|_| !self.tank_test).map(|p| p.end);
        let now = deadline.map_or(now, |d| now.min(d));
        let mut packets = Vec::new();
        while let Some(first) = self.pending.first() {
            let due = first.due;
            if due > now || self.pk.as_ref().map_or(false, |p| p.finished) {
                break;
            }
            let Pending { serial, ev, .. } =
                super::heapq::heappop(&mut self.pending).expect("pending");
            let owner = match &ev {
                Ev::Actor(id, _) | Ev::Spawn(id) => *id,
                _ => 0,
            };
            let flight = match &ev {
                Ev::Actor(_, Kind::Flight(f)) => Some((**f).clone()),
                _ => None,
            };
            self.damage_context = Some(match &flight {
                // flights without `attack_key` (dash) use the event's (owner, order)
                Some(f) => f.context_key().unwrap_or((owner, serial)),
                None => (owner, serial),
            });
            self.current_flight = flight.clone();
            self.event_now = Some(due);
            if let Some(f) = flight.as_ref() {
                if self.aquaman_absorbs(owner, f, due) {
                    packets.push(expired(f.id));
                    self.damage_context = None;
                    self.current_flight = None;
                    self.event_now = None;
                    continue;
                }
            }
            let wall_due = flight
                .as_ref()
                .and_then(|f| self.water_blocked_flight(f, due));
            let at = wall_due.unwrap_or(due);
            let out = self.dispatch(ev, at);
            packets.extend(out);
            if let Some(death_at) = self.pve_boss_death_pending {
                if let Some(mut runtime) = self.modes.pve.take() {
                    self.pve_boss_death_pending = None;
                    packets.extend(runtime.finish_win(self, death_at));
                    self.modes.pve = Some(runtime);
                }
            }
            if let (Some(_), Some(f)) = (wall_due, flight.as_ref()) {
                if self.cancel_flight(f.id) {
                    packets.push(expired(f.id));
                }
            }
            self.damage_context = None;
            self.current_flight = None;
            self.event_now = None;
            if matches!(self.geometry.id, 30 | 40)
                && self.pending.first().map_or(true, |p| p.due > due)
            {
                let mut dm = self.modes.death.take();
                let mut entered_result = false;
                if let Some(ref mut death) = dm {
                    packets.extend(death.check_round(self, due));
                    entered_result = death.round_phase == super::modes::death::RoundPhase::Result;
                }
                self.modes.death = dm;
                if entered_result {
                    return packets;
                }
            }
        }
        if self.pk.as_ref().map_or(false, |p| p.finished) {
            return packets;
        }
        for id in self.ids() {
            if self.has(id) && !self.a(id).info.flag("map_object") {
                packets.extend(self.update(id, now));
            }
        }
        if let Some(d) = deadline {
            if now >= d {
                packets.extend(super::pk::finish(self, d));
            }
        }
        packets
    }

    fn dispatch(&mut self, ev: Ev, now: i64) -> Packets {
        match ev {
            Ev::Spawn(id) => {
                if !self.has(id) {
                    return vec![];
                }
                let k = self.a(id).kit;
                k.on_spawn(self, id, now)
            }
            Ev::MapTick => {
                let mut p = Vec::new();
                let intro = self
                    .pk
                    .as_mut()
                    .map(|pk| std::mem::take(&mut pk.intro_buffs))
                    .unwrap_or_default();
                for (actor, a, b, c) in intro {
                    for ident in [a, b, c] {
                        p.push(Packet::new(1559, W::default().u32(actor).u32(ident).done()));
                    }
                }
                // `_map_tick` order: map_objects.tick, (world boss), PvE, bonuses + air drop, base,
                // death hazards, portals, lightning, maya, quicksand, occupy flags, escort, cows.
                let mut m = std::mem::take(&mut self.modes);
                let fin = |ar: &Arena| ar.pk.as_ref().map_or(true, |p| p.finished);
                if m.map_objects {
                    p.extend(super::map_objects::tick(self, &mut m.map_drops, now));
                }
                // Drops created while `modes` is taken (objects broken by turrets) land in
                // `self.modes.map_drops`; keep them. TODO(L1): same-tick pickup of such drops.
                m.map_drops
                    .extend(std::mem::take(&mut self.modes.map_drops));
                if let Some(f) = self.map_tick {
                    p.extend(f(self, now));
                }
                if let Some(wb) = m.world_boss.as_mut() {
                    if !fin(self) {
                        p.extend(super::modes::world_boss::tick(self, wb, now));
                    }
                }
                if let Some(rt) = m.pve.as_mut() {
                    if !self.pve_pending_rule_clears.is_empty() {
                        rt.active_rules
                            .retain(|rule| !self.pve_pending_rule_clears.contains(rule));
                        rt.pending_spawns.retain(|spawn| {
                            spawn.authored.as_ref().map_or(true, |authored| {
                                !self.pve_pending_rule_clears.contains(&authored.rule)
                            })
                        });
                        self.pve_pending_rule_clears.clear();
                    }
                    for spawn in std::mem::take(&mut self.pve_pending_spawns) {
                        if spawn
                            .authored
                            .as_ref()
                            .map_or(true, |authored| rt.active_rules.contains(&authored.rule))
                        {
                            rt.pending_spawns.push(spawn);
                        }
                    }
                    if !fin(self) {
                        p.extend(rt.tick(self, now));
                    }
                }
                let gid = self.geometry.id;
                if [4, 12, 14, 17, 21, 30, 40, 34, 35, 36, 50, 70, 169].contains(&gid) && !fin(self)
                {
                    for id in self.ids() {
                        if !self.a(id).info.flag("map_object") {
                            p.extend(self.apply_map_bonuses(id, now));
                        }
                    }
                    p.extend(super::map_objects::air_drop_tick(
                        self,
                        &mut m.map_drops,
                        &mut m.air_drop_due_at,
                        now,
                    ));
                }
                if !fin(self) {
                    if let Some(b) = m.base.as_mut() {
                        p.extend(b.tick(self, now));
                    }
                }
                if !fin(self) {
                    if let Some(d) = m.death.as_mut() {
                        p.extend(d.collapse_tick(self, now));
                    }
                    if let Some(dc) = m.death_city.as_mut() {
                        p.extend(dc.tick(self, now));
                    }
                }
                if !fin(self) {
                    if let Some(x) = m.portals.as_mut() {
                        p.extend(x.tick(self, now));
                    }
                }
                if !fin(self) {
                    if let Some(x) = m.lightning.as_mut() {
                        p.extend(x.tick(self, now));
                    }
                }
                if !fin(self) {
                    if let Some(x) = m.maya.as_mut() {
                        p.extend(x.tick(self, &mut m.map_drops, &mut m.air_drop_due_at, now));
                    }
                }
                if m.quicksand && !fin(self) {
                    p.extend(super::modes::quicksand::tick(self, now));
                }
                if !fin(self) {
                    if let Some(occ) = m.occupy.as_mut() {
                        p.extend(occ.tick(self, now));
                        self.bots.occupy_flags = occ
                            .flags
                            .iter()
                            .map(|f| (f.index, f.position, f.camp, f.locked != 0))
                            .collect();
                    }
                }
                if m.escort && !fin(self) {
                    p.extend(super::modes::escort::tick(self, now));
                }
                if m.cows && !fin(self) {
                    p.extend(super::modes::map_mechanics::tick_cows(self, now));
                }
                m.map_drops
                    .extend(std::mem::take(&mut self.modes.map_drops));
                self.modes = m;
                if !self.pk.as_ref().map_or(true, |p| p.finished) {
                    self.queue(now + 50, Ev::MapTick);
                }
                p
            }
            Ev::PkTick => {
                let mut p = Vec::new();
                if !self.tank_test {
                    if let Some(f) = self.bot_tick {
                        p = f(self, now);
                    }
                }
                if !self.pk.as_ref().map_or(true, |p| p.finished) {
                    self.queue(now + 50, Ev::PkTick);
                }
                p
            }
            Ev::Actor(id, kind) => {
                if !self.has(id) {
                    return vec![];
                }
                self.event(id, now, kind)
            }
        }
    }

    fn water_blocked_flight(&self, f: &Flight, due: i64) -> Option<i64> {
        if f.kind != "bullet" || f.template == 352501 {
            return None;
        }
        let rects = self.water_rects(due);
        if rects.is_empty() {
            return None;
        }
        let (prev, begin, finish) = (f.previous, f.begin, f.finish);
        let (start, end) = match f.target.and_then(|t| self.actors.get(&t)) {
            Some(t) => {
                let dest = t.position_at(due);
                let e = point_at(
                    f.pos,
                    dest,
                    (f.speed as f64 * (due - prev) as f64 / 1000.0 / dist(f.pos, dest).max(1.0))
                        .min(1.0),
                );
                (f.pos, e)
            }
            None => (
                point_at(
                    f.start,
                    f.end,
                    (prev - begin) as f64 / (finish - begin).max(1) as f64,
                ),
                point_at(
                    f.start,
                    f.end,
                    ((due - begin) as f64 / (finish - begin).max(1) as f64).min(1.0),
                ),
            ),
        };
        let hit = rect_contact(
            start,
            end,
            &rects,
            if f.template == 386301 { 96.0 } else { 0.0 },
        )?;
        Some(prev.max((finish - 1).min(prev + ((due - prev) as f64 * hit).floor() as i64)))
    }

    // ------------------------------------------------------------- buffs & status

    pub fn has_buff(&self, id: u32, template: i64, now: i64) -> bool {
        self.active_buffs
            .get(&(id, template))
            .map_or(false, |e| e.1 > now)
    }

    pub fn in_stasis(&self, id: u32) -> bool {
        let a = self.a(id);
        if a.ext.noel_box.is_some() || a.ext.dora_travel.is_some() || a.kit.in_stasis(self, id) {
            return true;
        }
        self.active_buffs
            .get(&(id, 357402))
            .map_or(false, |e| e.1 > self.now())
    }

    pub fn effect_blocked(&self, id: u32) -> bool {
        self.in_stasis(id)
    }

    pub fn effect_blocked_mut(&mut self, id: u32) -> bool {
        if self.effect_blocked(id) {
            return true;
        }
        let k = self.a(id).kit;
        k.effect_blocked_mut(self, id)
    }

    pub fn is_untargetable(&self, id: u32) -> bool {
        if self.in_stasis(id)
            || self.a(id).info.flag("untargetable")
            || self.a(id).kit.untargetable(self, id)
        {
            return true;
        }
        let now = self.now();
        self.active_buffs
            .get(&(id, 358902))
            .map_or(false, |e| e.1 > now)
            && !self.buff_types(id, now).contains(&32)
    }

    pub fn is_area_targetable(&self, id: u32) -> bool {
        self.a(id)
            .kit
            .area_targetable(self, id)
            .unwrap_or_else(|| !self.is_untargetable(id))
    }

    pub fn cc_immune(&self, id: u32, now: i64, slow: bool) -> bool {
        self.a(id).ext.dora_travel.is_some()
            || self.a(id).kit.cc_immune(self, id, now)
            || self.has_buff(id, 311313, now)
            || self.has_buff(id, 510711, now)
            || (!slow && self.buff_types(id, now).contains(&54))
    }

    pub fn owner_buffs(&self, id: u32) -> Vec<(i64, i64)> {
        self.active_buffs
            .iter()
            .filter(|(k, _)| k.0 == id)
            .map(|(k, v)| (k.1, v.1))
            .collect()
    }

    pub fn buff_types(&self, id: u32, now: i64) -> HashSet<i64> {
        self.owner_buffs(id)
            .into_iter()
            .filter(|(_, end)| *end > now)
            .map(|(t, _)| buff_meta(t).effect_type)
            .collect()
    }

    fn crystal_bonus(&self, id: u32, attrs: &[i64], value_type: i64) -> Dec {
        let a = self.a(id);
        if a.info.crystals.is_empty() || !super::loadouts::eligible(a) {
            return Dec::ZERO;
        }
        a.info
            .crystals
            .iter()
            .filter(|(attr, kind, _)| *kind == value_type && attrs.contains(attr))
            .map(|c| c.2)
            .sum()
    }

    pub fn weaken_factor(&self, id: u32, attrs: &[i64], now: i64) -> Dec {
        let a = self.a(id);
        let mut f = Dec::ONE;
        for (&b, _) in a.buff_started.iter() {
            if !(510801..=510839).contains(&b) || !self.has_buff(id, b, now) {
                continue;
            }
            let m = buff_meta(b);
            if attrs.contains(&m.type_param) {
                f *= (Dec::ONE + m.val_a).max(Dec::ZERO);
            }
        }
        f
    }

    pub fn attr_bonus(&self, id: u32, attrs: &[i64], now: i64) -> Dec {
        let mut value = self.crystal_bonus(id, attrs, 2);
        let a = self.a(id);
        for (template, end) in self.owner_buffs(id) {
            if end <= now
                || (500101..=508109).contains(&template)
                || (510801..=510839).contains(&template)
                || ATTR_SKIP.contains(&template)
            {
                continue;
            }
            let m = buff_meta(template);
            let attribute = if template == 358607 { 10 } else { m.type_param };
            if m.effect_type == 201 && attrs.contains(&attribute) {
                let mut amount = m.val_a
                    + m.stack_add * d(a.buff_stacks.get(&template).copied().unwrap_or(1) - 1);
                if let Some(tva) = m.time_val_a {
                    if m.cool_time > 0 {
                        let started = a.buff_started.get(&template).copied().unwrap_or(now);
                        let changed = amount + tva * d((now - started).div_euclid(m.cool_time));
                        amount = if amount > Dec::ZERO {
                            changed.max(Dec::ZERO)
                        } else {
                            changed.min(Dec::ZERO)
                        };
                    }
                }
                value += amount;
            }
        }
        value + a.kit.attr_bonus_adjust(self, id, attrs, now)
    }

    pub fn combat_stat(&self, id: u32, key: &str, now: i64) -> Dec {
        let a = self.a(id);
        if a.info.flag("world_boss_main")
            && (key == "iArmor" || key == "iEgArmor")
            && now
                < a.st::<super::modes::world_boss::WorldBossNpcState>()
                    .wb_weak_until
        {
            return Dec::ZERO;
        }
        let attrs = combat_attrs(key);
        let mut value = a.stats.dec(key) * (Dec::ONE + self.attr_bonus(id, attrs, now));
        if self.geometry.id == super::modes::world_boss::MAP
            && (key == "iAttack" || key == "iEgAtk")
        {
            let energy = super::modes::world_boss::energy_level(self, id, now);
            if energy > 0 {
                value +=
                    d(super::modes::world_boss::ENERGY_FLAT[energy]) + a.stats.dec(key) * dl(".05");
            }
        }
        if !a.ext.stat_loans.is_empty() {
            let is_armor = key == "iArmor" || key == "iEgArmor";
            for loan in a.ext.stat_loans.values() {
                let b = if is_armor {
                    loan.armor_buff
                } else {
                    loan.attack_buff
                };
                if loan.end > now && self.has_buff(id, b, now) {
                    if let Some(&v) = loan.values.get(key) {
                        value += v;
                    }
                }
            }
        }
        value += a.kit.stat_loan(self, id, key, now);
        value *= self.weaken_factor(id, attrs, now);
        if key == "iArmor" || key == "iEgArmor" {
            value
        } else {
            value.max(Dec::ZERO)
        }
    }

    pub fn fire_interval(&self, id: u32, now: i64) -> i64 {
        let a = self.a(id);
        let base = a.stat_i("iFireInterv");
        if self.owner_buffs(id).is_empty()
            && a.info.crystals.is_empty()
            && a.buff_started.is_empty()
        {
            return base.max(1);
        }
        let f = ((Dec::ONE + self.attr_bonus(id, &[10], now)) * self.weaken_factor(id, &[10], now))
            .max(dl(".01"));
        (pyround(to_f64(d(base) / f)) as i64).max(1)
    }

    pub fn speed(&self, id: u32, now: i64) -> i64 {
        let base = if let Some(v) = self.a(id).kit.speed_override(self, id, now) {
            v
        } else {
            self.speed_base(id, now)
        };
        if self.borrow_capture.map_or(false, |(h, _)| h == id) {
            if let Some(hs) = self.borrow_host_speed {
                return base.min(hs);
            }
        }
        base
    }

    /// `TankActions._speed` (what a kit's `super()._speed(now)` calls).
    pub fn speed_base(&self, id: u32, now: i64) -> i64 {
        let a = self.a(id);
        if self.in_stasis(id) || (a.held() || a.kit.speed_zero(self, id)) {
            return 0;
        }
        let base = a.stat_i("iSpeed") as f64;
        let owner = self.owner_buffs(id);
        if owner.is_empty() {
            if a.info.crystals.is_empty() && a.buff_started.is_empty() {
                return base.max(0.0) as i64;
            }
            let c = to_f64(self.crystal_bonus(id, &[11], 2));
            let wf = to_f64(self.weaken_factor(id, &[11], now));
            return pyround((base * (1.0 + c).max(0.0)).max(0.0) * wf);
        }
        if self.buff_types(id, now).contains(&36) {
            return 0;
        }
        let mut bonuses = vec![to_f64(self.crystal_bonus(id, &[11], 2))];
        let mut slows: Vec<f64> = Vec::new();
        let mut flat = 0.0;
        for (template, end) in owner {
            if end <= now
                || (500101..=508109).contains(&template)
                || (510801..=510839).contains(&template)
            {
                continue;
            }
            if template == 30106 {
                flat += 72.0;
                continue;
            }
            if SPEED_SKIP.contains(&template) {
                continue;
            }
            let m = buff_meta(template);
            if m.effect_type == 201
                && (m.type_param == 11 || template == 381203)
                && template != 358607
            {
                let stacks = a.buff_stacks.get(&template).copied().unwrap_or(1);
                let mut value = to_f64(m.val_a) + to_f64(m.stack_add) * (stacks - 1) as f64;
                match template {
                    310122 => value = -0.4,
                    341212 => value = -0.3 * stacks.min(2) as f64,
                    384223 | 362107 => value = -0.5,
                    350112 => value = 0.05 * stacks as f64,
                    _ => {}
                }
                if template != 362107 && template != 384223 {
                    if let Some(tva) = m.time_val_a {
                        if m.cool_time > 0 {
                            let started = a.buff_started.get(&template).copied().unwrap_or(now);
                            let changed = value
                                + to_f64(tva) * ((now - started).div_euclid(m.cool_time)) as f64;
                            value = if value > 0.0 {
                                changed.max(0.0)
                            } else {
                                changed.min(0.0)
                            };
                        }
                    }
                }
                if value < 0.0 {
                    slows.push(value)
                } else {
                    bonuses.push(value)
                }
            }
        }
        let min_slow = slows.iter().cloned().fold(0.0f64, f64::min);
        let sum: f64 = bonuses.iter().sum();
        pyround(
            ((base * (1.0 + sum + min_slow).max(0.0)) + flat).max(0.0)
                * to_f64(self.weaken_factor(id, &[11], now)),
        )
    }

    pub fn blocked(&self, id: u32, action: &str, now: i64) -> bool {
        if self.geometry.id == super::modes::world_boss::MAP
            && super::modes::world_boss::beam_active(self, id, now)
        {
            return true;
        }
        let a = self.a(id);
        if !a.alive() || self.in_stasis(id) || (a.held() || a.kit.speed_zero(self, id)) {
            return true;
        }
        a.kit.blocked_extra(self, id, action, now) || self.blocked_base(id, action, now)
    }

    /// `TankActions.blocked` (what a kit's `super().blocked(...)` calls).
    pub fn blocked_base(&self, id: u32, action: &str, now: i64) -> bool {
        let a = self.a(id);
        if !a.alive() || self.in_stasis(id) || (a.held() || a.kit.speed_zero(self, id)) {
            return true;
        }
        let types = self.buff_types(id, now);
        let forced_basic = action == "attack" && self.forced_basic_actor == Some(id);
        let charm = if forced_basic {
            self.a(id).buff_started.keys().any(|&t| {
                self.has_buff(id, t, now)
                    && buff_meta(t).effect_type == 62
                    && !(forced_basic && t == 314304)
            })
        } else {
            types.contains(&62)
        };
        if types.contains(&30) || charm {
            return true;
        }
        if action == "attack" && self.has_buff(id, 320311, now) {
            return true;
        }
        action == "move" && (now < a.forced_until || types.contains(&36))
    }

    pub fn skill_sealed(&self, id: u32, slot: u8, now: i64) -> bool {
        if self.geometry.id == super::modes::world_boss::MAP
            && super::modes::world_boss::beam_active(self, id, now)
        {
            return true;
        }
        if self.in_stasis(id) || (self.a(id).held() || self.a(id).kit.speed_zero(self, id)) {
            return true;
        }
        if self.has_buff(id, 314303, now) && !(slot == 0 && self.forced_basic_actor == Some(id)) {
            return true;
        }
        let mask = seal_mask(slot);
        if mask == 0 {
            return false;
        }
        for (template, end) in self.owner_buffs(id) {
            if end <= now {
                continue;
            }
            let m = buff_meta(template);
            if m.effect_type == 66 || (m.effect_type == 35 && slot != 0) {
                if m.val_b == 0 || m.val_b & mask != 0 {
                    return true;
                }
            }
        }
        false
    }

    pub fn defense_buff(template: i64) -> bool {
        const LIST: [i64; 36] = [
            331224, 363309, 304302, 304312, 307303, 323122, 321302, 322214, 322305, 338105, 338306,
            364303, 365403, 380147, 380401, 311312, 347104, 347303, 339204, 339113, 318202, 336401,
            336503, 344110, 344113, 335315, 8190103, 8190421, 8190422, 356112, 350302, 367406,
            368302, 314101, 383323, 381307,
        ];
        if LIST.contains(&template)
            || (328231..328236).contains(&template)
            || (316311..316315).contains(&template)
            || (316321..316325).contains(&template)
            || (316331..316335).contains(&template)
        {
            return true;
        }
        let m = buff_meta(template);
        m.effect_type == 201 && [2, 6, 7].contains(&m.type_param) && m.val_a > Dec::ZERO
    }

    /// `TankActions._buff(template, now, owner, duration, stacks, refresh)` cast by `src`.
    pub fn buff(
        &mut self,
        src: u32,
        template: i64,
        now: i64,
        owner: Option<u32>,
        duration: Option<i64>,
        stacks: Option<i64>,
        refresh: bool,
    ) -> Packets {
        let tid = owner.unwrap_or(src);
        if !self.has(tid) || !self.a(tid).alive() || self.in_stasis(tid) {
            return vec![];
        }
        let Some(row) = buff(template) else {
            return vec![];
        };
        let tk = if self.borrow_capture.map_or(false, |(h, _)| h == tid) {
            self.borrow_host_kit.unwrap_or(self.a(tid).kit)
        } else {
            self.a(tid).kit
        };
        if tk.reject_buff_mut(self, tid, &row, src, now) {
            return vec![];
        }
        let effect = row.i("nEffectType");
        let harmful = self.a(src).camp != self.a(tid).camp;
        let is_cc = [30, 35, 36, 39, 62, 66, 88].contains(&effect)
            || template == 357402
            || template == 381203
            || (effect == 201 && row.s("nTypeParam") == "11" && row.dec("fEffectValA") < Dec::ZERO);
        let silence_channel = tk.channel_ignores_silence(self, tid, effect, row.i("fEffectValB"));
        if harmful && is_cc && !silence_channel && self.cc_immune(tid, now, effect == 201) {
            return vec![];
        }
        if Self::defense_buff(template)
            && (self.has_buff(tid, 416315, now) || self.has_buff(tid, 416323, now))
        {
            return vec![];
        }
        let mut duration = duration.unwrap_or_else(|| row.i("iPersistTime"));
        if harmful && is_cc && duration > 0 {
            for (b, f) in [
                (357103, 1.25),
                (323402, 0.5),
                (321304, 0.5),
                (326316, 0.25),
                (365404, 0.7),
                (308603, 0.5),
                (356111, 0.5),
                (318117, 0.75),
                (391308, 0.75),
                (367407, 0.5),
            ] {
                if self.has_buff(tid, b, now) {
                    duration = pyround(duration as f64 * f);
                }
            }
        }
        let end = if duration >= 0 {
            now + duration
        } else {
            i64::MAX
        };
        let ident = self.new_id(6);
        let key = (tid, template);
        let mut packets = Vec::new();
        let src_tank = self.a(src).info.tank_id;
        let max_stacks = if template == 327113 {
            6
        } else if template == 351112 && src_tank == 10000118 {
            5
        } else if row.s("iStackCount").is_empty() {
            1
        } else {
            row.i("iStackCount")
        };
        let had = self.has_buff(tid, template, now);
        let stacks = match stacks {
            None => {
                if had {
                    max_stacks.min(self.a(tid).buff_stacks.get(&template).copied().unwrap_or(0) + 1)
                } else {
                    1
                }
            }
            Some(s) => s.min(max_stacks).max(1),
        };
        let reuse = refresh
            && had
            && self.a(tid).buff_sources.get(&template) == Some(&src)
            && self.a(tid).buff_stacks.get(&template) == Some(&stacks);
        let ident = if reuse {
            self.active_buffs[&key].0
        } else {
            if let Some(old) = self.active_buffs.get(&key) {
                packets.push(Packet::new(1559, W::default().u32(tid).u32(old.0).done()));
            }
            ident
        };
        {
            let t = self.am(tid);
            t.buff_stacks.insert(template, stacks);
            *t.buff_versions.entry(template).or_insert(0) += 1;
            t.buff_started.insert(template, now);
            t.buff_sources.insert(template, src);
        }
        self.active_buffs.insert(key, (ident, end));
        if duration >= 0 {
            self.q(src, end, Kind::Unbuff(key, ident));
        }
        if !reuse {
            packets.push(Packet::new(
                1558,
                W::default()
                    .u32(tid)
                    .u32(template as u32)
                    .u32(ident)
                    .u8(stacks as u8)
                    .u32(src)
                    .u32(duration as u32)
                    .done(),
            ));
        } else if self.a(tid).human() {
            packets.push(
                Packet::new(
                    1581,
                    W::default()
                        .u32(ident)
                        .u32(duration as u32)
                        .u8(stacks as u8)
                        .done(),
                )
                .private(tid),
            );
        }
        if effect == 30 || effect == 36 || template == 357402 {
            let pos = self.stop_position(tid, now, None);
            let t = self.am(tid);
            t.position = pos;
            t.motion = None;
            packets.push(
                Scene {
                    moves: vec![move_event(pos, 0, 5, tid)],
                    ..Default::default()
                }
                .packet(),
            );
            if effect == 30 || template == 357402 {
                packets.extend(tk.interrupt(self, tid, now, effect == 30));
            }
        }
        packets.extend(self.sync_speed(tid, now));
        let vb = row.i("fEffectValB");
        let received_control = effect == 30
            || effect == 36
            || ((effect == 35 || effect == 66) && (vb == 0 || vb & 8 != 0));
        if harmful
            && (received_control || (tk.notified_of_silence() && (effect == 35 || effect == 66)))
        {
            packets.extend(tk.on_control(self, tid, src, template, now));
        }
        if self.borrow_capture.map_or(false, |(h, _)| h == src) && tid == src && !packets.is_empty()
        {
            self.borrow_buffs.push(template);
        }
        packets
    }

    /// Shorthand for `self._buff(template, now)` / `self._buff(template, now, target)`.
    pub fn b(&mut self, src: u32, template: i64, now: i64, target: Option<u32>) -> Packets {
        self.buff(src, template, now, target, None, None, false)
    }

    /// `self.remove_buff(template, now, expired=)`: base removal, then the kit's override tail
    /// (`Kit::after_remove_buff`).
    pub fn remove_buff(&mut self, id: u32, template: i64, now: i64, expired_: bool) -> Packets {
        let existed = self.active_buffs.contains_key(&(id, template));
        let mut packets = self.remove_buff_base(id, template, now, expired_);
        let k = self.a(id).kit;
        packets.extend(k.after_remove_buff(self, id, template, now, expired_, existed));
        packets
    }

    /// `TankActions.remove_buff` (what a kit's `super().remove_buff(...)` calls).
    pub fn remove_buff_base(
        &mut self,
        id: u32,
        template: i64,
        now: i64,
        expired_: bool,
    ) -> Packets {
        let old = self.active_buffs.shift_remove(&(id, template));
        {
            let a = self.am(id);
            if !expired_ {
                *a.buff_versions.entry(template).or_insert(0) += 1;
            }
            a.buff_started.shift_remove(&template);
            a.buff_stacks.remove(&template);
            let tid = template.to_string();
            a.shields.retain(|s| s.id != tid);
        }
        let mut packets: Packets = old
            .map(|o| vec![Packet::new(1559, W::default().u32(id).u32(o.0).done())])
            .unwrap_or_default();
        packets.extend(self.sync_speed(id, now));
        let deps: &[i64] = match template {
            323301 => &[323302, 323303],
            311201 => &[311202, 311203, 311204],
            30102 => &[30108, 30109],
            _ => &[],
        };
        for &dep in deps {
            packets.extend(self.remove_buff(id, dep, now, false));
        }
        if template == 30101 {
            self.am(id).map_shield_hits = 0;
        }
        if template == 30102 {
            for dep in [30108i64, 30109] {
                packets.extend(self.remove_buff(id, dep, now, false));
            }
        }
        if template == 359201 {
            self.am(id).ext.athena_shield = None;
        }
        let k = self.a(id).kit;
        k.on_buff_removed(self, id, template);
        packets
    }

    pub fn cleanse(&mut self, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let keys: Vec<(u32, i64)> = self.active_buffs.keys().copied().collect();
        for (owner, template) in keys {
            if owner != id {
                continue;
            }
            let harmful = buff(template).map_or(false, |r| r.s("iAspect") == "-1");
            let foreign = [344207, 344211, 368305, 368405].contains(&template)
                && self.a(id).buff_sources.get(&template) != Some(&id);
            if harmful || foreign {
                packets.extend(self.remove_buff(id, template, now, false));
            }
        }
        for other in self.ids() {
            let k = self.a(other).kit;
            packets.extend(k.on_ally_cleansed(self, other, id, now));
        }
        let k = self.a(id).kit;
        packets.extend(k.cleanse_extra(self, id, now));
        packets
    }

    pub fn strip_defenses(&mut self, id: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        let keys: Vec<(u32, i64)> = self.active_buffs.keys().copied().collect();
        for (owner, template) in keys {
            if owner == id && Self::defense_buff(template) {
                packets.extend(self.remove_buff(id, template, now, false));
            }
        }
        let k = self.a(id).kit;
        packets.extend(k.strip_defenses_extra(self, id, now));
        packets
    }

    pub fn sync_speed(&mut self, id: u32, now: i64) -> Packets {
        if self.a(id).kit.no_speed_sync() {
            return vec![];
        }
        let speed =
            if self.in_stasis(id) || (self.a(id).held() || self.a(id).kit.speed_zero(self, id)) {
                0
            } else {
                self.speed(id, now)
            };
        let mut packets = Vec::new();
        if speed != self.a(id).last_speed {
            self.am(id).last_speed = speed;
            if speed == 0 && self.a(id).alive() {
                if !self.buff_types(id, now).contains(&45) {
                    packets.extend(self.b(id, 50353, now, None));
                    let lock = self.active_buffs.get(&(id, 50353)).map(|e| e.0);
                    self.am(id).speed_lock = lock;
                }
                let mut pos = self.pos_at(id, now);
                let a = self.a(id);
                if let Some(m) = a.motion {
                    if a.motion_kind == 0 && a.forced_until > now && m.3 > now {
                        pos = self.stop_position(id, now, None);
                    }
                }
                packets.push(stop_move(self.scene_id, id, pos));
                let a = self.a(id);
                match a.motion {
                    Some((start, dest, begin, end)) if a.motion_kind != 0 && end > now => {
                        let velocity =
                            (pyround(dist(start, dest) * 1000.0 / (end - begin).max(1) as f64))
                                .max(1);
                        packets.push(
                            Scene {
                                moves: vec![move_event(dest, velocity, a.motion_kind, id)],
                                ..Default::default()
                            }
                            .packet(),
                        );
                    }
                    Some(_) => {
                        let a = self.am(id);
                        a.position = pos;
                        a.motion = None;
                    }
                    None => {}
                }
            }
            packets.push(Packet::new(
                1560,
                W::default()
                    .u32(self.a(id).info.acct_id)
                    .u8(1)
                    .i32(speed as i32)
                    .done(),
            ));
        }
        let a = self.a(id);
        if speed > 0 && a.speed_lock.is_some() && a.motion.map_or(true, |m| m.3 <= now) {
            let ident = self.am(id).speed_lock.take();
            if self.active_buffs.get(&(id, 50353)).map(|e| e.0) == ident {
                packets.extend(self.remove_buff(id, 50353, now, false));
            }
        }
        let interval = self.fire_interval(id, now);
        if interval != self.a(id).last_interval {
            self.am(id).last_interval = interval;
            packets.push(Packet::new(
                1560,
                W::default()
                    .u32(self.a(id).info.acct_id)
                    .u8(4)
                    .i32(interval as i32)
                    .done(),
            ));
        }
        packets
    }

    pub fn shield_amount(&self, id: u32, now: i64) -> Dec {
        self.a(id)
            .shields
            .iter()
            .filter(|s| s.expires_ms > now)
            .map(|s| s.remaining)
            .sum()
    }

    pub fn shield_packet(&self, id: u32, now: i64) -> Packet {
        super::protocol::shield_packet(id, ceil_i(self.shield_amount(id, now)))
    }

    pub fn add_shield(
        &mut self,
        id: u32,
        template: i64,
        amount: Dec,
        now: i64,
        caster: Option<u32>,
        duration: Option<i64>,
    ) -> Packets {
        let info = &self.a(id).info;
        if info.flag("bomb_cart")
            || info.flag("cow_object")
            || info.flag("tornado")
            || info.flag("noel_box_actor")
        {
            return vec![];
        }
        if !self.a(id).alive() || self.in_stasis(id) || self.has_buff(id, 382213, now) {
            return vec![];
        }
        let mut amount = amount;
        let shield_bal = crate::tank_balance::live_combat_multiplier(
            self.a(caster.unwrap_or(id)).info.tank_id,
            "shieldHealPct",
        );
        if shield_bal != Dec::ONE {
            amount *= shield_bal;
        }
        for (b, f) in [
            (321114, ".5"),
            (375309, ".5"),
            (376421, ".5"),
            (356322, ".5"),
            (361112, ".7"),
        ] {
            if self.has_buff(id, b, now) {
                amount *= dl(f);
            }
        }
        let prev = self.a(id).buff_versions.get(&template).copied();
        let src = caster.unwrap_or(id);
        let mut packets = self.buff(src, template, now, Some(id), duration, None, false);
        if self.a(id).buff_versions.get(&template).copied() == prev {
            return packets;
        }
        let end = self.active_buffs[&(id, template)].1;
        let tid = template.to_string();
        let a = self.am(id);
        a.shields.retain(|s| s.id != tid);
        a.shields.push(Shield {
            id: tid,
            remaining: quantize(amount),
            school: None,
            expires_ms: end,
        });
        packets.push(self.shield_packet(id, now));
        packets
    }

    pub fn restore_hp(&mut self, id: u32, amount: Dec, now: i64) -> Packets {
        let info = &self.a(id).info;
        if info.flag("map_object")
            || info.flag("bomb_cart")
            || info.flag("cow_object")
            || info.flag("tornado")
            || info.flag("totem")
            || info.flag("world_boss_main")
            || info.flag("noel_box_actor")
        {
            return vec![];
        }
        if !self.a(id).alive()
            || self.in_stasis(id)
            || self.has_buff(id, 510610, now)
            || self.a(id).kit.block_heal(self, id, now)
        {
            return vec![];
        }
        let mut amount = amount * self.a(id).kit.restore_hp_scale(self, id, now);
        let heal_bal =
            crate::tank_balance::live_combat_multiplier(self.a(id).info.tank_id, "shieldHealPct");
        if heal_bal != Dec::ONE {
            amount *= heal_bal;
        }
        if self.has_buff(id, 510901, now) {
            amount *= dl("1.3");
        }
        let poison = (343111..343121)
            .chain([
                364102, 364105, 364106, 364107, 334111, 368102, 368311, 305100, 305101, 305102,
                305301,
            ])
            .chain(380121..380126)
            .any(|t| self.has_buff(id, t, now));
        let wound = if poison { dl(".3") } else { Dec::ZERO };
        let raw = amount * (Dec::ONE + self.attr_bonus(id, &[21], now)).max(Dec::ZERO);
        let (potential, effective, after) = heal(raw, self.a(id).hp, self.a(id).max_hp, &[wound]);
        let k = self.a(id).kit;
        if let Some(p) = k.defer_heal(self, id, potential, now) {
            return p;
        }
        if effective > Dec::ZERO {
            self.commit_hp(id, after, now, false)
        } else {
            vec![]
        }
    }

    /// `skill_cooldown` (crystal CDR + base-mode battle level rate + live Admin balance).
    pub fn skill_cooldown(&self, id: u32, duration: i64, slot: Option<u8>) -> i64 {
        if let Some(cd) = self.a(id).kit.skill_cooldown_override(self, id, duration, slot) {
            return cd;
        }
        self.skill_cooldown_base(id, duration, slot)
    }

    pub fn skill_cooldown_base(&self, id: u32, duration: i64, slot: Option<u8>) -> i64 {
        let mut duration = duration;
        if slot != Some(0) {
            let cd_bal = crate::tank_balance::live_combat_multiplier(
                self.a(id).info.tank_id,
                "skillCooldownPct",
            );
            if cd_bal != Dec::ONE {
                duration = pyround(to_f64(d(duration) * cd_bal)).max(0);
            }
        }
        let rate =
            self.crystal_bonus(id, &[16], 2) + super::loadouts::military_cooldown_rate(self.a(id));
        if rate == Dec::ZERO {
            return super::loadouts::battle_level_cooldown(self, id, duration, slot);
        }
        if slot == Some(0) || self.a(id).kit.charged_slot(slot) {
            return duration;
        }
        let level_rate = super::loadouts::battle_level_rate(self, id);
        (pyround(to_f64(
            d(duration) * (Dec::ONE - level_rate + rate).max(Dec::ZERO),
        )))
        .max(0)
    }

    pub fn commit_hp(&mut self, id: u32, hp: Dec, now: i64, critical: bool) -> Packets {
        let k = self.a(id).kit;
        if let Some(p) = k.commit_hp_override(self, id, hp, now, critical) {
            return p;
        }
        let was_alive = self.a(id).alive();
        let mut packets = self.commit_hp_base(id, hp, now, critical);
        let k = self.a(id).kit;
        packets.extend(k.after_commit_hp(self, id, was_alive, now));
        packets
    }

    /// `TankActions.commit_hp` (what a kit's `super().commit_hp(...)` calls).
    pub fn commit_hp_base(&mut self, id: u32, hp: Dec, now: i64, critical: bool) -> Packets {
        if self.pk.as_ref().map_or(false, |p| p.finished) {
            return vec![];
        }
        let before = self.a(id).hp;
        if self.a(id).info.flag("world_boss_main") && hp > before {
            return vec![];
        }
        let new_hp = self.a(id).max_hp.min(quantize(hp));
        self.am(id).hp = new_hp;
        let delta = ceil_i(new_hp) - ceil_i(before);
        let credit = self.a(id).damage_credit;
        let fury = u8::from(critical && delta < 0);
        let mut packets = Vec::new();
        if delta != 0 {
            packets.push(Packet::new(
                1605,
                W::default()
                    .u16(1)
                    .u32(id)
                    .i32(delta as i32)
                    .u8(fury)
                    .u32(credit.map_or(id, |c| c.0))
                    .done(),
            ));
        }
        packets.push(super::protocol::hp_packet(id, ceil_i(new_hp)));
        if self.pk.is_some() && self.geometry.id != super::modes::world_boss::MAP {
            super::pk::record_hp(self, id, before, now);
        }
        if super::pve::chapters::PveChapterRuntime::is_pve_map(self) {
            super::pve::chapters::PveChapterRuntime::record_hp(self, id, before);
        }
        if self.geometry.id == super::modes::world_boss::MAP {
            super::modes::world_boss::record_hp(self, id, before);
        }
        if before > Dec::ZERO && new_hp == Dec::ZERO {
            packets.extend(super::loadouts::reward_death(self, id, now));
            let pos = self.a(id).position_at(now);
            {
                let a = self.am(id);
                a.map_shield_hits = 0;
                a.position = pos;
                a.motion = None;
            }
            let k = self.a(id).kit;
            packets.extend(k.interrupt(self, id, now, false));
            let keys: Vec<((u32, i64), u32)> = self
                .active_buffs
                .iter()
                .filter(|(k, _)| k.0 == id)
                .map(|(k, v)| (*k, v.0))
                .collect();
            for (key, ident) in keys {
                packets.push(Packet::new(1559, W::default().u32(id).u32(ident).done()));
                self.active_buffs.shift_remove(&key);
            }
            k.on_death(self, id);
            for other in self.ids() {
                let ok = self.a(other).kit;
                packets.extend(ok.on_target_death(self, other, id, now));
            }
            {
                let a = self.am(id);
                a.shields.clear();
                a.ext.athena_shield = None;
                a.ext.map_ammo = None;
                a.ext.map_ammo_shot = None;
                a.buff_started.clear();
                a.buff_stacks.clear();
            }
            packets.push(self.shield_packet(id, now));
            if self.pk.is_some() {
                if self.geometry.id == super::modes::world_boss::MAP {
                    packets.extend(super::modes::world_boss::death(self, id, now));
                } else if super::pve::chapters::PveChapterRuntime::is_pve_map(self) {
                    if let Some(mut runtime) = self.modes.pve.take() {
                        packets.extend(runtime.player_death(self, id, now));
                        self.modes.pve = Some(runtime);
                    } else if self.a(id).info.human {
                        if let Some(stats) = self.pk.as_mut().and_then(|pk| pk.stats.get_mut(&id)) {
                            stats[0] += 1;
                        }
                        self.pve_lives = (self.pve_lives - 1).max(0);
                        packets.push(super::pve::rules::PveRunState::lives_packet(
                            self.a(id).info.acct_id,
                            self.pve_lives,
                        ));
                        self.pve_player_death_pending = Some((id, now));
                    }
                } else {
                    packets.extend(super::pk::death(self, id, now));
                }
            }
            if self.a(id).info.flag("world_boss_npc") {
                self.am(id).respawn_at = 0;
                return packets;
            }
            if self.a(id).info.flag("pve_npc") {
                self.am(id).respawn_at = 0;
                packets.extend(super::pve::chapters::PveChapterRuntime::npc_death(
                    self, id, now,
                ));
                return packets;
            }
            let info = &self.a(id).info;
            if matches!(self.geometry.id, 30 | 40) && !info.npc() {
                self.am(id).respawn_at = 0;
                if self.a(id).human() {
                    packets.push(Packet::new(1588, vec![]).private(id));
                }
                return packets;
            }
            let mut delay = if info.flag("bomb_cart") {
                10000
            } else if info.flag("robo") || info.flag("mascot") || info.flag("totem") {
                30000
            } else if self.pk.is_some() && !info.npc() {
                5000
            } else {
                2000
            };
            if matches!(self.geometry.id, 12 | 14 | 50 | 70 | 169) && !info.npc() {
                delay = super::pk::respawn_delay(self, now);
            }
            let finished = self.pk.as_ref().map_or(false, |p| p.finished);
            if !finished && !info.flag("base_robot") {
                let npc = info.npc();
                let acct = info.acct_id;
                let gen = self.a(id).generation;
                self.am(id).respawn_at = now + delay;
                self.q(id, now + delay, Kind::Respawn(gen));
                if !npc {
                    packets.push(Packet::new(
                        1553,
                        W::default().u32(acct).i32(delay as i32).done(),
                    ));
                }
            }
        }
        packets
    }

    pub fn damage_immune(&self, id: u32, school: School, now: i64, periodic: bool) -> bool {
        if self.geometry.id == super::modes::world_boss::MAP
            && super::modes::world_boss::beam_active(self, id, now)
        {
            return true;
        }
        let a = self.a(id);
        a.info.flag("damage_immune")
            || now < a.pk_safe_until
            || now < a.ext.portal_safe_until
            || self.has_buff(id, 511202, now)
            || (school == School::Physical && self.has_buff(id, 332205, now))
            || (school == School::True && self.has_buff(id, 330305, now))
            || (school == School::Energy && self.has_buff(id, 333301, now))
            || (!periodic && self.has_buff(id, 303111, now))
            || [
                330132, 303136, 386312, 312111, 320101, 326341, 338103, 348202, 353121, 371111,
                336108, 336507, 336301, 336311, 344103, 327222, 379202, 379207,
            ]
            .iter()
            .any(|&b| self.has_buff(id, b, now))
            || a.kit.damage_immune(self, id, now)
    }

    /// `TankActions.damage(raw, now, target=..., school=..., basic=..., ...)`.
    pub fn damage(&mut self, src: u32, raw: Dec, now: i64, opt: Dmg) -> (Packets, bool) {
        if self.pk.as_ref().map_or(false, |p| p.finished) {
            return (vec![], false);
        }
        if self.a(src).info.flag("electric_tower") && raw.is_zero() {
            return (vec![], false);
        }
        let Some(tid) = opt.target.or_else(|| self.nearest_enemy(src, now)) else {
            return (vec![], false);
        };
        if !self.has(tid) {
            return (vec![], false);
        }
        let ti = &self.a(tid).info;
        if !opt.allow_friendly
            && (ti.flag("map_object") || ti.flag("totem") || ti.flag("bomb_cart"))
            && self.a(tid).camp == self.a(src).camp
        {
            return (vec![], false);
        }
        if !self.a(tid).alive() || self.in_stasis(tid) {
            return (vec![], false);
        }
        let target_was_alive = self.a(tid).alive();
        let mut raw = self
            .a(src)
            .kit
            .before_damage_raw(self, src, raw, tid, opt.basic, now);
        let src_dmg_bal = crate::tank_balance::live_combat_multiplier(
            self.a(src).info.tank_id,
            if opt.basic {
                "basicDamagePct"
            } else {
                "skillDamagePct"
            },
        );
        if src_dmg_bal != Dec::ONE {
            raw *= src_dmg_bal;
        }
        let school = opt.school;
        let basic = opt.basic;
        let (armor_key, pen_key) = if school == School::Physical {
            ("iArmor", "iCentesis")
        } else {
            ("iEgArmor", "iEgCtsis")
        };
        let key = match self.damage_context {
            Some(k) if !opt.reflected && k.0 == src => k,
            _ => (src, self.new_id(2) as u64),
        };
        let crit = self.roll_critical(
            src,
            key,
            basic,
            school,
            opt.critical_handled,
            opt.reflected,
            opt.resolved.is_some(),
        );
        let h = |b: i64| self.has_buff(tid, b, now);
        let hs =
            |b: i64| self.has_buff(src, b, now) && self.a(src).buff_sources.get(&b) == Some(&tid);
        let stacks = |b: i64| d(self.a(tid).buff_stacks.get(&b).copied().unwrap_or(1));
        let frac_missing = Dec::ONE - self.a(tid).hp / self.a(tid).max_hp.max(Dec::ONE);
        let mut red: Vec<Dec> = Vec::new();
        let p = |s: &str| dl(s);
        if !basic && h(331224) {
            red.push(p(".5"));
        }
        if !basic && h(510720) {
            red.push(p(".5"));
        }
        if h(330305) {
            red.push(p(".99"));
        }
        if self.has_buff(src, 381204, now) {
            red.push(p(".25"));
        }
        if h(381307) {
            red.push(p(".25"));
        }
        if h(396103) {
            red.push(p(".5"));
        }
        if !basic && h(384101) {
            red.push(p(".6") * frac_missing);
        }
        if h(384205) {
            red.push(p(".25"));
        }
        if h(393315) {
            red.push(p(".20"));
        }
        if basic && h(314101) {
            red.push(p(".6") * frac_missing);
        }
        if h(383323) {
            red.push(p(".1") * stacks(383323));
        }
        if hs(383404) {
            red.push(p(".25"));
        }
        if basic && h(358915) {
            red.push(p(".15"));
        }
        if self.has_buff(src, 358923, now) {
            red.push(p(".3"));
        }
        if school == School::Energy && h(363309) {
            red.push(p(".5"));
        }
        if h(304302) {
            red.push(p(".5"));
        }
        if !basic && h(304312) {
            red.push(p(".25"));
        }
        if h(307303) {
            red.push(p(".25"));
        }
        if basic && h(323122) {
            red.push(p(".25"));
        }
        if h(321302) {
            red.push(p(".5"));
        }
        if h(322214) {
            red.push(p(".25"));
        }
        if h(322305) {
            red.push(p(".5"));
        }
        if !basic && h(325202) {
            red.push(p(".5"));
        }
        if h(325605) {
            red.push(p(".5"));
        }
        if h(334252) {
            red.push(p(".5"));
        }
        if h(310203) {
            red.push(p(".5"));
        }
        if h(341313) {
            red.push(p(".3"));
        }
        if !basic && h(342403) {
            red.push(p(".5"));
        }
        if !basic && h(352504) {
            red.push(p(".5"));
        }
        if [374126, 374207, 374315, 374412].iter().any(|&b| h(b)) {
            red.push(p(".75"));
        }
        if h(377122) || h(377325) {
            red.push(p(".5"));
        }
        if h(339204) {
            red.push(p(".25"));
        }
        if !basic && h(339113) {
            red.push(p(".15") * stacks(339113));
        }
        if h(335315) {
            red.push(p(".25"));
        }
        if h(8190103) {
            red.push(p(".5") * d(self.a(tid).mp) / d(200));
        }
        if h(8190421) {
            red.push(p(".5"));
        } else if h(8190422) {
            red.push(p(".25"));
        }
        if !basic && h(356112) {
            red.push(p(".5"));
        }
        if h(318202) {
            red.push(p(".5"));
        }
        if h(336401) || h(336503) {
            red.push(p(".25"));
        }
        if h(344110) {
            red.push(p(".5"));
        }
        if h(344113) {
            red.push(p(".15") * stacks(344113));
        }
        if self.has_buff(src, 344207, now) {
            red.push(p(".5"));
        }
        if h(367406) {
            red.push(p(".5"));
        }
        if h(368302) {
            red.push(p(".25"));
        }
        if hs(367102) {
            red.push(p(".3"));
        }
        for (t, amount) in (316321..316325).zip([".1", ".2", ".4", ".6"]) {
            if h(t) {
                red.push(p(amount));
            }
        }
        if hs(355406) {
            red.push(p(".25"));
        }
        if hs(351113) {
            red.push(p(".25"));
        }
        for t in 328231..328236 {
            if h(t) {
                red.push(p(".15") * d((t - 328230).min(4)));
            }
        }
        if hs(360203) {
            red.push(p(".3"));
        }
        if hs(334313) {
            red.push(p(".5"));
        }
        if !basic && h(338105) {
            red.push(p(".5"));
        }
        if h(338306) {
            red.push(p(".25"));
        }
        if hs(321213) {
            red.push(p(".5"));
        }
        if (343111..343121).any(|t| hs(t)) {
            red.push(p(".2"));
        }
        if hs(343304) {
            red.push(p(".25"));
        }
        if h(364303) {
            red.push(p(".25"));
        }
        if h(365403) {
            red.push(p(".3"));
        }
        if h(311312) {
            red.push(p(".25"));
        }
        if h(347104) || h(347303) {
            red.push(p(".5"));
        }
        if hs(340104) {
            red.push(p(".25"));
        }
        if !basic && self.has_buff(src, 378302, now) {
            red.push(p(".5"));
        }
        if hs(388411) {
            red.push(p(".25"));
        }
        if school == School::Physical && self.has_buff(src, 388112, now) {
            red.push(p(".05") * d(self.a(src).buff_stacks.get(&388112).copied().unwrap_or(1)));
        }
        if basic && h(380401) {
            red.push(p(".5"));
        }
        if h(387302) {
            red.push(p(".25"));
        }
        if h(387314) {
            red.push(p(".05") * stacks(387314));
        }
        if !basic && h(389305) {
            red.push(p(".25"));
        }
        let tk = if self.borrow_capture.map_or(false, |(h, _)| h == tid) {
            self.borrow_host_kit.unwrap_or(self.a(tid).kit)
        } else {
            self.a(tid).kit
        };
        red.extend(tk.extra_reductions(self, tid, src, basic, now));
        if h(306341) || opt.ignore_reductions {
            red.clear();
        }
        let armor_reduction: Dec = (if school == School::Physical {
            [306101, 306311]
        } else {
            [306102, 306321]
        })
        .iter()
        .filter(|&&t| h(t))
        .map(|&t| {
            if t == 306101 || t == 306102 {
                p(".2")
            } else {
                p(".4")
            }
        })
        .sum();
        let mut incoming = Dec::ZERO;
        if h(303305) {
            incoming += p(".3");
        }
        if h(510841) {
            incoming += p(".15");
        }
        if (h(381131) && h(381132)) || (h(381412) && h(381415)) {
            incoming += p(".1");
        }
        if h(321113) {
            incoming += p(".25");
        }
        if basic && h(379412) {
            incoming += p(".25");
        }
        if h(358505) {
            incoming += p(".15");
        }
        if basic && h(384337) {
            incoming += p(".5");
        }
        let mut pen_pct = self.attr_bonus(src, &[34], now) + opt.extra_penetration;
        if self.borrow_capture.map_or(false, |(h, _)| h == src) {
            if let Some(bp) = self.borrow_pen {
                pen_pct += bp;
            }
        }
        if school == School::Physical && self.has_buff(src, 358913, now) {
            pen_pct -= p(".15");
        }
        if school == School::Physical && self.has_buff(src, 377121, now) {
            pen_pct += p(".5");
        }
        let sk = self.a(src).kit;
        let args = DamageArgs {
            school,
            armor: if opt.ignore_armor {
                Dec::ZERO
            } else {
                self.combat_stat(tid, armor_key, now)
            },
            reduction_pct: armor_reduction,
            penetration_pct: pen_pct.max(Dec::ZERO),
            penetration_flat: self.combat_stat(src, pen_key, now),
            source_condition_multiplier: if self.borrow_capture.map_or(false, |(h, _)| h == src) {
                self.borrow_mult.unwrap_or(Dec::ONE)
            } else {
                sk.damage_bonus(self, src, tid, now)
            },
            incoming_bonus: incoming,
            reductions: red,
            critical: crit,
            immune: self.damage_immune(tid, school, now, opt.periodic),
            inverse_armor: opt.inverse_armor
                || sk.uses_inverse_armor_at(self, src, basic, school, now),
            armor_constant: tk.armor_constant(self, tid),
        };
        let mut amount = (damage_amount(raw, &args) - opt.hp_swap_loss).max(Dec::ZERO);
        if opt.resolved.is_none() {
            let tgt_taken_bal = crate::tank_balance::live_combat_multiplier(
                self.a(tid).info.tank_id,
                "damageTakenPct",
            );
            if tgt_taken_bal != Dec::ONE {
                amount *= tgt_taken_bal;
            }
        }
        if let Some(r) = opt.resolved {
            amount = if self.damage_immune(tid, school, now, opt.periodic) {
                Dec::ZERO
            } else {
                r
            };
        }
        if opt.resolved.is_none() && !basic && self.has_buff(tid, 416313, now) {
            return (self.restore_hp(tid, amount, now), false);
        }
        if opt.resolved.is_none() {
            amount = tk.limit_hit(self, tid, key, amount, now);
        }
        if amount > Dec::ZERO && self.a(tid).info.flag("ordinary_obstacle") {
            amount = self.a(tid).max_hp / d(4);
        }
        if amount > Dec::ZERO {
            sk.on_combat(self, src, now);
        }
        if opt.resolved.is_none() {
            let (blocked_, ward) =
                tk.block_hit(self, tid, key, amount, now, basic, opt.periodic, src);
            if blocked_ {
                return (ward, false);
            }
        }
        if amount > Dec::ZERO
            && basic
            && self.has_buff(tid, 30101, now)
            && self.a(tid).map_shield_hits > 0
            && !self.has_buff(src, 30102, now)
        {
            self.am(tid).map_shield_hits -= 1;
            let p = if self.a(tid).map_shield_hits == 0 {
                self.remove_buff(tid, 30101, now, false)
            } else {
                vec![]
            };
            return (p, false);
        }
        let mut transfer_packets = Vec::new();
        if opt.resolved.is_none() {
            if let Some((new_amount, tp)) = tk.redirect_damage(self, tid, amount, school, now) {
                amount = new_amount;
                transfer_packets = tp;
            }
        }
        let old_shields = self.a(tid).shields.clone();
        let floor = self
            .a(tid)
            .hp
            .min(
                d(self.a(tid).info.int("death_floor")).max(if self.has_buff(tid, 359301, now) {
                    Dec::ONE
                } else {
                    Dec::ZERO
                }),
            );
        let hit = apply_damage(
            amount,
            self.a(tid).hp,
            &self.a(tid).shields,
            school,
            now,
            floor,
        );
        let hit = tk.defer_hit(
            self,
            tid,
            hit,
            now,
            src,
            school,
            opt.source_generation,
            opt.resolved.is_some(),
            opt.credit_override,
        );
        if let Some(prot) = tk.prevent_lethal_hit(self, tid, &hit, now) {
            transfer_packets.extend(prot);
            return (transfer_packets, false);
        }
        self.am(tid).shields = hit.shields.clone();
        let mut shield_packets = Vec::new();
        if self.a(tid).ext.athena_shield.is_some() && self.has_buff(tid, 359201, now) {
            let sum = |v: &[Shield], live: bool| {
                v.iter()
                    .filter(|s| s.id == "359201" && (!live || s.expires_ms > now))
                    .map(|s| s.remaining)
                    .sum::<Dec>()
            };
            let used = sum(&old_shields, true) - sum(&hit.shields, false);
            let grant = self.a(tid).ext.athena_shield.clone().unwrap();
            let caster_ok = self.has(grant.owner)
                && self.a(grant.owner).alive()
                && self.a(grant.owner).generation == grant.generation;
            if used > Dec::ZERO && caster_ok {
                let g = self.am(tid).ext.athena_shield.as_mut().unwrap();
                g.absorbed += used;
                let count = (g.absorbed / g.step).floor();
                g.absorbed -= count * g.step;
                let count = count.to_string().parse::<i64>().unwrap_or(0);
                if count != 0 {
                    let ck = self.a(grant.owner).kit;
                    if let Some(p) = ck.resource(self, grant.owner, 15 * count, now) {
                        shield_packets.extend(p);
                    }
                }
            }
        }
        shield_packets.extend(tk.after_shield_absorb(self, tid, &old_shields, &hit, now));
        let src_gen = opt.source_generation.unwrap_or(self.a(src).generation);
        let mut credit = opt.credit_override.unwrap_or((src, src_gen));
        if let Some(h) = self
            .a(tid)
            .ext
            .caocao_hostage
            .as_ref()
            .filter(|h| h.end > now)
        {
            credit = (h.owner, h.generation);
        }
        self.am(tid).damage_credit = if hit.hp_loss > Dec::ZERO {
            Some(credit)
        } else {
            None
        };
        let display_crit = (crit || opt.critical_display)
            && school != School::True
            && !opt.reflected
            && opt.resolved.is_none()
            && !self.borrow_capture.map_or(false, |(h, _)| h == src);
        let mut packets = transfer_packets;
        packets.extend(self.commit_hp(tid, hit.hp_after, now, display_crit));
        self.am(tid).damage_credit = None;
        if hit.hp_loss > Dec::ZERO && self.has_buff(tid, 358902, now) {
            packets.extend(self.remove_buff(tid, 358902, now, false));
        }
        if hit.potential > Dec::ZERO
            && self.has_buff(tid, 389202, now)
            && now
                - self
                    .a(tid)
                    .buff_started
                    .get(&389202)
                    .copied()
                    .unwrap_or(now)
                >= 1000
        {
            packets.extend(self.remove_buff(tid, 389202, now, false));
            packets.extend(self.remove_buff(tid, 389203, now, false));
        }
        packets.append(&mut shield_packets);
        if old_shields != self.a(tid).shields {
            packets.push(self.shield_packet(tid, now));
        }
        for ident in &hit.broken {
            let t: i64 = ident.parse().unwrap_or(0);
            packets.extend(self.remove_buff(tid, t, now, false));
            packets.extend(tk.on_shield_break(self, tid, t, now));
        }
        let vamp = if opt.crystal_vamp
            && !opt.reflected
            && opt.resolved.is_none()
            && self.a(tid).camp != self.a(src).camp
        {
            self.crystal_bonus(src, &[if basic { 28 } else { 29 }], 2)
        } else {
            Dec::ZERO
        };
        let lifesteal = opt.lifesteal + vamp;
        if lifesteal != Dec::ZERO {
            packets.extend(self.restore_hp(src, hit.hp_loss * lifesteal, now));
        }
        let lost = hit.hp_loss > Dec::ZERO;
        let killed = target_was_alive && (!self.has(tid) || !self.a(tid).alive());
        if opt.resolved.is_some() {
            packets.extend(sk.after_damage_dealt(self, src, tid, lost, killed, basic, now));
            return (packets, lost);
        }
        let ap = opt
            .attacker_ap
            .unwrap_or_else(|| self.combat_stat(src, "iAttack", now));
        packets.extend(tk.on_damage(self, tid, src, &hit, now, school, opt.reflected, ap));
        if basic && lost && !(opt.reflected && self.a(tid).info.tank_id == 10000040) {
            packets.extend(tk.on_basic_damage(self, tid, src, &hit, now));
        }
        if !basic && hit.potential > Dec::ZERO {
            packets.extend(tk.on_skill_damage(self, tid, src, &hit, now));
        }
        for other in self.ids() {
            let ok = self.a(other).kit;
            packets.extend(ok.after_any_damage(self, other, now));
        }
        let killed = target_was_alive && (!self.has(tid) || !self.a(tid).alive());
        if let Some(cb) = self
            .borrow_host_damage
            .filter(|_| self.borrow_capture.map_or(false, |(h, _)| h == src))
        {
            packets.extend(cb(self, src, tid, lost, basic, opt.reflected, src_gen, now));
        } else {
            packets.extend(sk.after_damage_dealt(self, src, tid, lost, killed, basic, now));
        }
        (packets, lost)
    }

    fn roll_critical(
        &mut self,
        src: u32,
        key: (u32, u64),
        basic: bool,
        school: School,
        handled: bool,
        reflected: bool,
        resolved: bool,
    ) -> bool {
        let rate = self.crystal_bonus(src, &[27], 2);
        if !basic || school == School::True || handled || reflected || resolved || rate <= Dec::ZERO
        {
            return false;
        }
        if let Some(v) = self.a(src).crystal_crits.get(&key) {
            return *v;
        }
        let v = self.rng.random() < to_f64(rate.min(Dec::ONE));
        self.am(src).crystal_crits.insert(key, v);
        v
    }

    /// `enemy` property (PK: nearest alive, targetable, then lowest id).
    pub fn nearest_enemy(&self, id: u32, now: i64) -> Option<u32> {
        let me = self.a(id);
        let pos = me.position_at(now);
        self.actors
            .values()
            .filter(|a| a.camp != me.camp)
            .min_by(|x, y| {
                let kx = (
                    !x.alive(),
                    self.is_untargetable(x.id),
                    dist(pos, x.position_at(now)),
                    x.id,
                );
                let ky = (
                    !y.alive(),
                    self.is_untargetable(y.id),
                    dist(pos, y.position_at(now)),
                    y.id,
                );
                kx.partial_cmp(&ky).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|a| a.id)
    }

    /// `melee_common.enemies(actor, area=...)`.
    pub fn enemies(&self, id: u32, area: bool) -> Vec<u32> {
        let camp = self.a(id).camp;
        self.actors
            .values()
            .filter(|a| {
                a.alive()
                    && a.camp != camp
                    && if area {
                        self.is_area_targetable(a.id)
                    } else {
                        !self.is_untargetable(a.id)
                    }
            })
            .map(|a| a.id)
            .collect()
    }

    pub fn projectile_blocked(&mut self, src: u32, tid: u32, now: i64) -> bool {
        let tk = if self.borrow_capture.map_or(false, |(h, _)| h == tid) {
            self.borrow_host_kit.unwrap_or(self.a(tid).kit)
        } else {
            self.a(tid).kit
        };
        if tk.dodge_projectile(self, tid, now) {
            return true;
        }
        if tk.blocks_projectile(self, tid, src, now) {
            return true;
        }
        if self.has_buff(tid, 332206, now)
            && self.current_flight.as_ref().map_or(false, |f| f.basic)
        {
            return true;
        }
        if matches!(self.a(tid).info.tank_id, 10000111 | 10000055)
            && self.has_buff(tid, 386111, now)
        {
            if let Some(fl) = self.current_flight.clone() {
                if tk.try_reflect_projectile(self, tid, &fl, now) {
                    return true;
                }
            }
        }
        if self.has_buff(tid, 351401, now) && self.a(tid).info.tank_id != 10000118 {
            if let Some(fl) = self.current_flight.clone() {
                tk.reflect_projectile(self, tid, &fl, now);
            }
            return true;
        }
        [323401, 382121, 334212, 341401, 318402]
            .iter()
            .any(|&b| self.has_buff(tid, b, now))
    }

    // ------------------------------------------------------------- motion helpers

    pub fn stop_position(&self, id: u32, now: i64, position: Option<P>) -> P {
        let a = self.a(id);
        let pos = position.unwrap_or_else(|| self.pos_at(id, now));
        let origin = a.motion.map(|m| m.0).unwrap_or(pos);
        self.clip_motion(origin, pos, now, false)
    }

    pub fn set_motion_f64(
        &mut self,
        id: u32,
        start: P,
        dest: P,
        speed: f64,
        now: i64,
        kind: u8,
        ignore_walls: bool,
    ) -> i64 {
        if self.a(id).kit.pinned() {
            let a = self.am(id);
            a.position = a.spawn;
            a.motion = Some((a.spawn, a.spawn, now, now + 1));
            return 1;
        }
        let dest = if self.effect_blocked_mut(id) {
            start
        } else {
            dest
        };
        let start = self.geometry.clamp_tank_position(start);
        let dest = self.clip_motion(start, dest, now, ignore_walls);
        let duration = (pyround(dist(start, dest) * 1000.0 / speed.max(1.0))).max(1);
        let a = self.am(id);
        a.position = dest;
        a.motion = Some((start, dest, now, now + duration));
        a.motion_kind = kind;
        duration
    }

    pub fn set_motion(
        &mut self,
        id: u32,
        start: P,
        dest: P,
        speed: i64,
        now: i64,
        kind: u8,
        ignore_walls: bool,
    ) -> i64 {
        self.set_motion_f64(id, start, dest, speed as f64, now, kind, ignore_walls)
    }

    pub fn move_destination(&self, id: u32, start: P, dest: P) -> P {
        if self.a(id).kit.pinned() {
            return start;
        }
        if self.effect_blocked(id) {
            return start;
        }
        self.clip_motion(start, dest, self.clock(), false)
    }

    pub fn blink_destination(&self, id: u32, start: P, dest: P) -> P {
        if self.effect_blocked(id) {
            return start;
        }
        let water = self.water_rects(self.clock());
        let g = &self.geometry;
        let d = g.clear_tank_landing(
            g.clamp_tank_position(start),
            g.clip_tank_motion(start, dest),
            &water,
            true,
            false,
        );
        if rect_contact(d, d, &water, 36.0 - 0.001).is_none() && g.is_mobile(d, &water) {
            return d;
        }
        self.free_position(d, self.clock(), &[], &[])
            .or_else(|| g.unstuck_position(d, &water, &[], 192.0))
            .or_else(|| g.unstuck_position(start, &water, &[], 192.0))
            .unwrap_or(start)
    }

    pub fn add_object(&mut self, id: u32, template: u32, position: P) -> (u32, Packet) {
        let ident = self.new_id(4);
        let camp = self.a(id).camp;
        let body = W::default()
            .u32(ident)
            .u32(template)
            .i16(pyround(position.0) as i16)
            .i16(pyround(position.1) as i16)
            .i32(0)
            .u8(camp)
            .i32(0)
            .u32(id)
            .i32(0)
            .u16(0)
            .done();
        self.objects
            .insert(ident, body.iter().map(|b| format!("{:02x}", b)).collect());
        let mut full = self.scene_id.to_le_bytes().to_vec();
        full.extend(body);
        (ident, Packet::new(1556, full))
    }

    pub fn remove_object(&mut self, ident: u32, destroyed: bool) -> Packets {
        if self.objects.shift_remove(&ident).is_none() {
            return vec![];
        }
        vec![if destroyed {
            super::protocol::removed(ident)
        } else {
            expired(ident)
        }]
    }

    pub fn skill_ev(
        &self,
        owner: u32,
        skill: u32,
        start: P,
        dest: P,
        target: u32,
        ready: u8,
    ) -> Vec<u8> {
        skill_event(skill, start, dest, target, owner, ready)
    }

    /// Default `_cooldown(slot, changed)` → S1579 (self, changed) / S1572 + owner.
    pub fn cooldown_packet(
        &self,
        id: u32,
        skill_id: u32,
        slot: u8,
        end: i64,
        changed: bool,
    ) -> Packet {
        let body = props(skill_id, slot, -1, end.max(0) as u64, 0);
        if changed && id == 1 {
            Packet::new(1579, body)
        } else {
            let mut b = body;
            b.extend_from_slice(&id.to_le_bytes());
            Packet::new(1572, b)
        }
    }

    // ------------------------------------------------------------- shooting

    /// `TankActions.shoot(template, start, dest, now, raw, school=..., ...)`.
    pub fn shoot(
        &mut self,
        src: u32,
        template: i64,
        start: P,
        dest: P,
        now: i64,
        raw: Dec,
        o: Shot,
    ) -> Packets {
        let Some(row) = skill(template) else {
            return vec![];
        };
        let mut duration = row.i("iLifeTime").max(1);
        let launch = to_f64(Dec::ONE + self.attr_bonus(src, &[if o.basic { 23 } else { 37 }], now))
            .max(0.01);
        let speed_mul = o.speed_multiplier * launch;
        let fly = row.i("iFlyRange");
        let mut speed = (pyround(fly as f64 * 1000.0 / duration as f64 * speed_mul)).max(1);
        let mut dest = dest;
        if o.fixed_destination {
            speed = (pyround(dist(start, dest) * 1000.0 / duration as f64 * launch)).max(1);
            duration = (pyround(duration as f64 / launch)).max(1);
        } else if o.target.is_some() {
            duration = (pyround(duration as f64 / launch)).max(1);
        } else {
            let distance = to_f64(d(fly) * o.range_multiplier);
            let aim = dist(start, dest);
            if aim == 0.0 {
                return vec![];
            }
            dest = point_at(start, dest, distance / aim);
            duration = (pyround(distance * 1000.0 / speed as f64)).max(1);
        }
        let dest = rp(dest);
        let ident = self.new_id(2);
        let fire = W::default()
            .u32(ident)
            .u32(src)
            .i16(pyround(start.0) as i16)
            .i16(pyround(start.1) as i16)
            .i16(dest.0 as i16)
            .i16(dest.1 as i16)
            .i16(speed as i16)
            .u32(template as u32)
            .done();
        let packet = Scene {
            fires: vec![fire],
            ..Default::default()
        }
        .packet();
        let gen = self.a(src).generation;
        let attack_key = match o.attack_key {
            Some(k) => k,
            None => {
                let attack_id = if !o.proc_ && !o.reflected {
                    let la = self.a(src).last_attack;
                    if la.map_or(true, |(b, t, _)| b != now || t != template) {
                        self.am(src).last_attack = Some((now, template, ident));
                    }
                    self.a(src).last_attack.unwrap().2
                } else {
                    ident
                };
                (src, gen, template, attack_id)
            }
        };
        let flight = Flight {
            kind: "bullet".into(),
            id: ident,
            start,
            end: dest,
            begin: now,
            finish: now + duration,
            previous: now,
            raw,
            school: o.school,
            basic: o.basic,
            template,
            proc_: o.proc_,
            source_generation: gen,
            target: o.target,
            target_generation: o.target.map(|t| self.a(t).generation),
            pos: start,
            speed,
            attacker_ap: Some(self.combat_stat(src, "iAttack", now)),
            lifesteal: o.lifesteal,
            reflected: o.reflected,
            power: o
                .power
                .unwrap_or_else(|| self.combat_stat(src, "iEgAtk", now)),
            hits: o.hit_ids.into_iter().collect(),
            through_walls: o.through_walls,
            attack_key,
            hp_fraction: None,
            critical_display: o.critical_display,
            borrow_serial: None,
            context: o.context,
        };
        let can_enhance = self.pk.is_some()
            && o.range_multiplier == Dec::ONE
            && !o.fixed_destination
            && flight.hits.is_empty();
        let enhance_copy = if can_enhance {
            Some(flight.clone())
        } else {
            None
        };
        self.q(src, now + duration.min(20), Kind::Flight(Box::new(flight)));
        let mut extra = if let Some(ref f) = enhance_copy {
            super::map_objects::enhance_shot(self, src, f, now)
        } else {
            vec![]
        };
        if let Some(ref f) = enhance_copy {
            extra.extend(super::guild_combat::extra_shots(self, src, f, now));
        }
        let mut out = vec![packet];
        out.extend(extra);
        out
    }

    /// Base `TankActions._flight`.
    /// `BattleArena._aquaman_absorbs(owner, flight, now)`.
    pub fn aquaman_absorbs(&self, owner: u32, f: &Flight, now: i64) -> bool {
        if f.kind != "bullet" || !self.has(owner) {
            return false;
        }
        let source_camp = self.a(owner).camp;
        let absorbers: Vec<u32> = self
            .actors
            .values()
            .filter(|a| a.camp != source_camp && a.alive() && a.kit.absorbs_bullets(self, a.id))
            .map(|a| a.id)
            .collect();
        if absorbers.is_empty() {
            return false;
        }
        let previous = f.previous;
        let target = f.target.filter(|t| self.has(*t));
        let (start, end) = match target {
            Some(t) => {
                let dest = self.a(t).position_at(now);
                (
                    f.pos,
                    point_at(
                        f.pos,
                        dest,
                        (f.speed as f64 * (now - previous) as f64
                            / 1000.0
                            / dist(f.pos, dest).max(1.0))
                        .min(1.0),
                    ),
                )
            }
            None => {
                let span = (f.finish - f.begin).max(1) as f64;
                (
                    point_at(f.start, f.end, (previous - f.begin) as f64 / span),
                    point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0)),
                )
            }
        };
        let sk = self.a(owner).kit;
        let turret_source = self.a(owner).info.flag("map_turret");
        for a in absorbers {
            let Some(hit) = self.actor_contact(start, end, a, previous, now, 96.0) else {
                continue;
            };
            let wall = if f.through_walls {
                None
            } else {
                self.geometry.wall_contact(start, end, 0.0, &[], false)
            };
            let water_rects = self.water_rects(now);
            let water = rect_contact(start, end, water_rects.iter(), 0.0);
            if [wall, water]
                .iter()
                .any(|h| matches!(h, Some(h) if *h < hit))
            {
                continue;
            }
            let earlier = self.actors.values().any(|t| {
                t.alive()
                    && t.camp != source_camp
                    && sk.projectile_targetable(self, owner, f, t.id, now).unwrap_or_else(|| !self.is_untargetable(t.id))
                    && (!turret_source || target.is_none() || Some(t.id) == target)
                    && matches!(self.actor_contact(start, end, t.id, previous, now, TANK_CONTACT_RADIUS), Some(h) if h < hit)
            });
            if !earlier {
                return true;
            }
        }
        false
    }

    /// HuluTurret `_respawn` tombstone check: does any queued event belong to or mention `id`?
    pub fn pending_refers(&self, id: u32) -> bool {
        fn json_has(v: &Value, id: u32) -> bool {
            match v {
                Value::Number(n) => n.as_u64() == Some(id as u64),
                Value::Array(a) => a.iter().any(|x| json_has(x, id)),
                Value::Object(o) => o.values().any(|x| json_has(x, id)),
                _ => false,
            }
        }
        self.pending.iter().any(|e| match &e.ev {
            Ev::Actor(owner, kind) => {
                *owner == id
                    || match kind {
                        Kind::Flight(f) => {
                            f.id == id
                                || f.target == Some(id)
                                || f.hits.iter().any(|h| h.0 == id)
                                || f.attack_key.0 == id
                                || json_has(&f.context, id)
                        }
                        Kind::Damage { target, .. } => *target == Some(id),
                        Kind::Unbuff(k, ident) => k.0 == id || *ident == id,
                        Kind::ObjectExpire(ident) => *ident == id,
                        Kind::Custom(_, data) => json_has(data, id),
                        Kind::Respawn(_) | Kind::MapAmmoShot(_) => false,
                    }
            }
            Ev::Spawn(a) => *a == id,
            _ => false,
        })
    }

    /// Is flight `flight_id` of `owner` still queued (`any(... args[1][0] is flight ...)`).
    pub fn flight_pending(&self, owner: u32, flight_id: u32) -> bool {
        self.pending.iter().any(
            |e| matches!(&e.ev, Ev::Actor(o, Kind::Flight(f)) if *o == owner && f.id == flight_id),
        )
    }

    /// Latest queued flight of `owner` (`next(... reversed(sorted(arena.pending)) ...)`).
    pub fn last_pending_flight(&self, owner: u32) -> Option<&Flight> {
        self.pending
            .iter()
            .filter_map(|e| match &e.ev {
                Ev::Actor(o, Kind::Flight(f)) if *o == owner => Some(((e.due, e.serial), &**f)),
                _ => None,
            })
            .max_by_key(|x| x.0)
            .map(|x| x.1)
    }

    /// `_launch(kind, ident, start, dest, duration, raw, now)`.
    #[allow(clippy::too_many_arguments)]
    pub fn launch(
        &mut self,
        src: u32,
        kind: &str,
        ident: u32,
        start: P,
        dest: P,
        duration: i64,
        raw: Dec,
        now: i64,
    ) {
        let f = Flight {
            kind: kind.into(),
            id: ident,
            start,
            end: dest,
            begin: now,
            finish: now + duration,
            previous: now,
            raw,
            school: School::Physical,
            basic: false,
            source_generation: self.a(src).generation,
            template: 0,
            proc_: false,
            target: None,
            target_generation: None,
            pos: start,
            speed: 0,
            attacker_ap: None,
            lifesteal: Dec::ZERO,
            reflected: false,
            power: Dec::ZERO,
            hits: HashSet::new(),
            through_walls: false,
            attack_key: (0, 0, 0, 0),
            hp_fraction: None,
            critical_display: false,
            borrow_serial: None,
            context: Value::Null,
        };
        self.q(src, now + duration.min(20), Kind::Flight(Box::new(f)));
    }

    pub fn base_flight(&mut self, src: u32, mut f: Flight, now: i64) -> Packets {
        if f.kind == "dash" && (f.id != self.a(src).dash_id || !self.a(src).alive()) {
            return vec![];
        }
        let (previous, begin, finish) = (f.previous, f.begin, f.finish);
        let mut packets = Vec::new();
        let homing = f.target.filter(|t| self.has(*t));
        let (start, end);
        if f.kind == "dash" {
            start = self.a(src).position_at(previous);
            end = self.a(src).position_at(now);
        } else if let Some(t) = homing {
            if !self.a(t).alive() || Some(self.a(t).generation) != f.target_generation {
                return vec![expired(f.id)];
            }
            let dest = self.a(t).position_at(now);
            let distance = dist(f.pos, dest);
            start = f.pos;
            end = point_at(
                f.pos,
                dest,
                (f.speed as f64 * (now - previous) as f64 / 1000.0 / distance.max(1.0)).min(1.0),
            );
            if dest != f.end {
                packets.push(Packet::new(
                    1562,
                    W::default()
                        .u32(f.id)
                        .i16(pyround(start.0) as i16)
                        .i16(pyround(start.1) as i16)
                        .i16(pyround(dest.0) as i16)
                        .i16(pyround(dest.1) as i16)
                        .done(),
                ));
                f.end = dest;
            }
            f.pos = end;
        } else {
            start = point_at(
                f.start,
                f.end,
                (previous - begin) as f64 / (finish - begin) as f64,
            );
            end = point_at(
                f.start,
                f.end,
                ((now - begin) as f64 / (finish - begin) as f64).min(1.0),
            );
        }
        let camp = self.a(src).camp;
        let mut contacts: Vec<(f64, u32)> = Vec::new();
        let candidates: Vec<u32> = match homing {
            Some(t) => vec![t],
            None => self
                .actors
                .values()
                .filter(|a| a.camp != camp && a.alive())
                .map(|a| a.id)
                .collect(),
        };
        let sk = self.a(src).kit;
        for t in candidates {
            if !self.a(t).alive() {
                continue;
            }
            if let Some(h) = self.actor_contact(start, end, t, previous, now, TANK_CONTACT_RADIUS) {
                if sk
                    .projectile_targetable(self, src, &f, t, now)
                    .unwrap_or_else(|| !self.is_untargetable(t))
                {
                    contacts.push((h, t));
                }
            }
        }
        let best = contacts
            .iter()
            .cloned()
            .min_by(|a, b| a.partial_cmp(b).unwrap());
        let own_rect: Vec<Rect> = if self.a(src).info.flag("map_turret") {
            self.a(src).map_rect.into_iter().collect()
        } else {
            vec![]
        };
        let wall = if f.kind == "bullet" && !f.through_walls {
            self.geometry
                .wall_contact(start, end, 0.0, &own_rect, false)
        } else {
            None
        };
        let contact = best.filter(|(h, _)| wall.map_or(true, |w| *h < w));
        if let Some((hit, tid)) = contact {
            if f.kind == "bullet" && self.projectile_blocked(src, tid, now) {
                packets.push(expired(f.id));
                return packets;
            }
            let raw = match f.hp_fraction {
                Some(fr) => self.a(tid).max_hp * fr,
                None => f.raw,
            };
            let lifesteal = if f.source_generation == self.a(src).generation
                && (!self.a(tid).info.npc() || self.a(src).kit.lifesteal_on_npc())
            {
                f.lifesteal
            } else {
                Dec::ZERO
            };
            let (p, _) = self.damage(
                src,
                raw,
                now,
                Dmg {
                    target: Some(tid),
                    school: f.school,
                    basic: f.basic,
                    lifesteal,
                    reflected: f.reflected,
                    attacker_ap: f.attacker_ap,
                    source_generation: Some(f.source_generation),
                    ..Default::default()
                },
            );
            packets.extend(p);
            if f.kind == "dash" {
                let pos = rp(point_at(start, end, hit));
                let mut first = sk.on_dash_hit(self, src, pos, tid, now);
                first.extend(packets);
                packets = first;
            } else {
                packets.extend(sk.on_bullet_hit(self, src, &f, tid, now));
            }
        }
        let a = self.a(src);
        let stopped = contact.is_some()
            || wall.is_some()
            || now >= finish
            || (f.kind == "dash" && a.motion.map_or(true, |m| now >= m.3));
        if stopped && f.kind == "bullet" {
            packets.push(if contact.is_some() || wall.is_some() {
                blown(f.id)
            } else {
                expired(f.id)
            });
        }
        if !stopped {
            f.previous = now;
            self.q(src, (now + 20).min(finish), Kind::Flight(Box::new(f)));
        }
        packets
    }

    pub fn actor_contact(
        &self,
        start: P,
        end: P,
        tid: u32,
        previous: i64,
        now: i64,
        radius: f64,
    ) -> Option<f64> {
        let t = self.a(tid);
        if let Some(mut r) = t.map_rect {
            if self.wide_turret_hitbox && t.info.flag("map_turret") {
                const HALF: f64 = 36.0; // 72×72 body
                let (cx, cy) = ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0);
                r = (
                    r.0.min(cx - HALF),
                    r.1.min(cy - HALF),
                    r.2.max(cx + HALF),
                    r.3.max(cy + HALF),
                );
            }
            let hit = rect_contact(start, end, [&r], (radius - TANK_CONTACT_RADIUS).max(0.0))?;
            return Some((hit - 1e-7).max(0.0));
        }
        circle_contact(
            start,
            end,
            t.position_at(previous),
            t.position_at(now),
            radius,
        )
    }

    // ------------------------------------------------------------- events, respawn, update

    fn event(&mut self, id: u32, now: i64, kind: Kind) -> Packets {
        let k = self.a(id).kit;
        match kind {
            Kind::Flight(f) => {
                let f = *f;
                match k.flight(self, id, f.clone(), now) {
                    Some(p) => p,
                    None => self.base_flight(id, f, now),
                }
            }
            Kind::ObjectExpire(ident) => self.remove_object(ident, false),
            Kind::MapAmmoShot(f) => super::map_objects::launch_extra(self, id, *f, now),
            Kind::Damage {
                generation,
                raw,
                buff_id,
                version,
                target,
                source_generation,
            } => {
                let tid = target.or_else(|| self.nearest_enemy(id, now));
                match tid {
                    Some(t)
                        if self.has(t)
                            && self.a(t).generation == generation
                            && self.a(t).buff_versions.get(&buff_id) == Some(&version) =>
                    {
                        self.damage(
                            id,
                            raw,
                            now,
                            Dmg {
                                target: Some(t),
                                periodic: true,
                                source_generation,
                                ..Default::default()
                            },
                        )
                        .0
                    }
                    _ => vec![],
                }
            }
            Kind::Respawn(generation) => match k.respawn_override(self, id, now, generation) {
                Some(p) => p,
                None => self.respawn(id, now, generation),
            },
            Kind::Unbuff(key, ident) => {
                if self
                    .active_buffs
                    .get(&key)
                    .map_or(false, |e| e.0 == ident && e.1 <= now)
                    && self.has(key.0)
                {
                    let tid = key.1.to_string();
                    let shield = self.a(key.0).shields.iter().any(|s| s.id == tid);
                    let mut p = self.remove_buff(key.0, key.1, now, true);
                    if shield {
                        p.push(self.shield_packet(key.0, now));
                    }
                    p
                } else {
                    vec![]
                }
            }
            Kind::Custom(name, data) => {
                if name == "world_boss_beam" || name == "world_boss_beam_end" {
                    super::modes::world_boss::player_event(self, id, now, &name, &data)
                } else if name.starts_with("guild_") {
                    super::guild_combat::handle_event(self, id, now, &name, &data)
                } else {
                    k.event(self, id, now, &name, &data)
                }
            }
        }
    }

    /// Takes 80% off everything `id` still waits for: skill slots, the next charge of multi-charge
    /// skills and the Guild skill. Must run before the respawn snapshot, which carries the ends.
    fn cut_cooldowns(&mut self, id: u32, now: i64) {
        // An end beyond this is a "locked until something happens" mark, not a cooldown.
        const LOCK: i64 = 3_600_000;
        let cut = |end: &mut i64| {
            let left = end.saturating_sub(now);
            if left > 0 && left < LOCK {
                *end = now + (left + 4) / 5;
            }
        };
        let k = self.a(id).kit;
        let a = self.am(id);
        a.cooldowns.values_mut().for_each(cut);
        k.charge_timers(a).into_iter().for_each(cut);
        let mut guild = super::guild_combat::guild_ready_at(self, id);
        if guild > now {
            cut(&mut guild);
            super::guild_combat::set_guild_ready_at(self, id, guild);
        }
    }

    pub fn respawn(&mut self, id: u32, now: i64, generation: u32) -> Packets {
        let a = self.a(id);
        if generation != a.generation || a.alive() || !a.info.in_room {
            return vec![];
        }
        let pk = self.pk.is_some();
        let spawn = if pk {
            self.geometry.spawn(a.camp, a.info.spawn_index, true)
        } else {
            a.spawn
        };
        {
            let a = self.am(id);
            a.generation += 1;
            a.respawn_at = 0;
            if pk {
                a.pk_safe_until = now + 2000;
                a.mp = a.stat_i("iMp");
                a.spawn = spawn;
            }
            a.hp = a.max_hp;
            a.position = a.spawn;
            a.motion = None;
            a.forced_until = 0;
            a.last_speed = a.stat_i("iSpeed");
        }
        if self.respawn_cuts_cooldowns && !self.a(id).info.npc() {
            self.cut_cooldowns(id, now);
        }
        let k = self.a(id).kit;
        let map_bonuses = if [1, 4, 12, 14, 17, 21, 30, 40, 34, 35, 36, 50, 70, 169, 170]
            .contains(&self.geometry.id)
        {
            self.apply_map_bonuses(id, now)
        } else {
            vec![]
        };
        if self.a(id).human() {
            let mut packets: Packets = super::entry::self_snapshot_packets(self, id, now)
                .into_iter()
                .map(|p| p.private(id))
                .collect();
            let slots: Vec<u8> = self.a(id).cooldowns.keys().copied().collect();
            for s in slots {
                packets.push(k.cooldown(self, id, s, false));
            }
            if self.multiplayer {
                packets.push(Packet::new(1552, super::entry::actor_info(self, id, now)).others(id));
            }
            packets.extend(map_bonuses);
            packets.extend(k.on_spawn(self, id, now));
            return packets;
        }
        // Non-human respawn: `_tank_info(id, acct, name, level, camp, spawn, int(hp), int(stats['iMp']),
        // battle_level=, battle_exp=)` — max_hp = hp, max_mp = mp, shield 0, lives -1.
        let a = self.a(id);
        let (hp, mp) = (
            a.hp.trunc().to_string().parse::<i64>().unwrap_or(0),
            a.stat_i("iMp"),
        ); // int(self.hp)
        let body = super::entry::tank_info(
            id,
            a.info.acct_id,
            &a.info.name,
            a.info.tank_level,
            a.camp,
            a.spawn,
            hp,
            hp,
            mp,
            mp,
            0,
            a.info.battle_level.max(1),
            a.info.battle_exp,
            -1,
        );
        let mut packets = vec![Packet::new(1552, body)];
        packets.extend(map_bonuses);
        packets.extend(k.on_spawn(self, id, now));
        packets
    }

    /// `quicksand_map.apply_bonuses`.
    pub fn apply_map_bonuses(&mut self, id: u32, now: i64) -> Packets {
        let gid = self.geometry.id;
        if ![1, 4, 12, 14, 17, 21, 34, 35, 36, 50, 70, 169, 170].contains(&gid)
            || self.a(id).info.npc()
            || !self.a(id).alive()
        {
            return vec![];
        }
        let mut p = Vec::new();
        for b in [10400231, 10400232, 10400233] {
            if !self.has_buff(id, b, now) {
                p.extend(self.buff(id, b, now, None, Some(-1), Some(1), false));
            }
        }
        p
    }

    pub fn update(&mut self, id: u32, now: i64) -> Packets {
        let k = self.a(id).kit;
        let mut packets = k.pre_update(self, id, now);
        if !self.a(id).ext.stat_loans.is_empty() {
            self.am(id).ext.stat_loans.retain(|_, loan| loan.end > now);
        }
        packets.extend(self.sync_speed(id, now));
        // crystal_combat.regenerate
        let regen = self.crystal_bonus(id, &[26], 1);
        if regen != Dec::ZERO {
            if !self.a(id).alive() || self.in_stasis(id) {
                self.am(id).crystal_heal_at = now + 5000;
            } else {
                while self.a(id).crystal_heal_at <= now {
                    let at = self.a(id).crystal_heal_at;
                    packets.extend(self.restore_hp(id, regen, at));
                    self.am(id).crystal_heal_at += 5000;
                }
            }
        }
        packets.extend(super::loadouts::spawn_guild_passives(self, id, now));
        let k = self.a(id).kit;
        packets.extend(k.update(self, id, now));
        packets
    }

    // ------------------------------------------------------------- input

    pub fn live_flight_keys(&self) -> HashSet<(u32, u64)> {
        self.pending
            .iter()
            .filter_map(|p| match &p.ev {
                Ev::Actor(_, Kind::Flight(f)) => f.context_key(),
                _ => None,
            })
            .collect()
    }

    pub fn friendly(&self, id: u32, p: Packet) -> Packets {
        if self.multiplayer {
            let camp = self.a(id).camp;
            let viewers: Vec<u32> = self
                .actors
                .values()
                .filter(|a| a.human() && a.camp == camp)
                .map(|a| a.id)
                .collect();
            vec![Packet {
                audience: super::protocol::Audience::Only(viewers),
                ..p
            }]
        } else if self.has(1) && self.a(id).camp == self.a(1).camp {
            vec![p]
        } else {
            vec![]
        }
    }

    /// `TankActions.handle(message, payload)` for actor `id`.
    pub fn handle(&mut self, id: u32, message: u16, payload: &[u8], now: i64) -> Packets {
        let mut packets = self.handle_base(id, message, payload, now);
        if self.has(id) {
            let k = self.a(id).kit;
            packets.extend(k.after_handle(self, id, message, payload, now));
        }
        packets
    }

    fn handle_base(&mut self, id: u32, message: u16, payload: &[u8], now: i64) -> Packets {
        // Shared rooms advance the world once per input frame (`_shared_input_dispatch`).
        let mut packets = if self.shared_input_dispatch {
            vec![]
        } else {
            self.tick(now)
        };
        if !self.input_open(now, Some(id)) {
            return packets;
        }
        let k = self.a(id).kit;
        if let Some(p) = k.handle(self, id, message, payload, now) {
            packets.extend(p);
            return packets;
        }
        let rd16 = |o: usize| u16::from_le_bytes([payload[o], payload[o + 1]]);
        let rdi16 = |o: usize| i16::from_le_bytes([payload[o], payload[o + 1]]);
        let rd32 = |o: usize| {
            u32::from_le_bytes([payload[o], payload[o + 1], payload[o + 2], payload[o + 3]])
        };
        let (scene_id, target, slot, start, x, y);
        match message {
            501 if payload.len() >= 9 => {
                let (px, py, direction, sid) =
                    (rd16(0) as f64, rd16(2) as f64, payload[4], rd32(5));
                if sid != self.scene_id
                    || direction > 8
                    || !self.geometry.inside((px, py))
                    || self.blocked(id, "move", now)
                {
                    return packets;
                }
                let (dx, dy) = DIRECTIONS[direction as usize];
                let dest = (px + 24.0 * dx, py + 24.0 * dy);
                let spd = self.speed(id, now);
                if spd > 0 {
                    let startp = (px, py);
                    let water = self.water_rects(now);
                    if !self.geometry.in_playable_region(startp)
                        || !self.geometry.can_walk_to(startp)
                        || rect_contact(startp, startp, &water, 35.999).is_some()
                        || !self.geometry.is_mobile(startp, &water)
                    {
                        let mut current = self.a(id).position_at(now);
                        let occupied: Vec<P> = self
                            .actors
                            .values()
                            .filter(|a| a.id != id && a.alive() && !a.info.flag("map_object"))
                            .map(|a| a.position_at(now))
                            .collect();
                        if rect_contact(current, current, &water, 35.999).is_some() {
                            current = self
                                .free_position(current, now, &[], &occupied)
                                .unwrap_or(current);
                        }
                        if !self.geometry.can_walk_to(current)
                            || self
                                .geometry
                                .wall_contact(current, current, 35.999, &[], false)
                                .is_some()
                            || !self.geometry.is_mobile(current, &water)
                        {
                            current = self
                                .geometry
                                .unstuck_position(current, &water, &occupied, 192.0)
                                .or_else(|| {
                                    self.geometry
                                        .recover_walk_position(current, &water, &occupied)
                                })
                                .unwrap_or(current);
                        }
                        let a = self.am(id);
                        a.position = current;
                        a.motion = None;
                        packets.push(stop_move(self.scene_id, id, current));
                        return packets;
                    }
                    let end = self.geometry.walk_end(startp, dest, &water);
                    if end == dest {
                        let duration = (pyround(dist(startp, end) * 1000.0 / spd as f64)).max(1);
                        let human = self.a(id).human();
                        {
                            let a = self.am(id);
                            a.position = end;
                            a.motion = Some((startp, end, now, now + duration));
                            a.motion_kind = 0;
                        }
                        if self.multiplayer && human {
                            let p = if direction == 8 {
                                stop_move(self.scene_id, id, end)
                            } else {
                                Scene {
                                    moves: vec![W::default()
                                        .u32(id)
                                        .i16(px as i16)
                                        .i16(py as i16)
                                        .i16(spd as i16)
                                        .u8(direction)
                                        .u8(0)
                                        .done()],
                                    ..Default::default()
                                }
                                .packet()
                            };
                            packets.push(p.others(id));
                        }
                    } else {
                        let mut end = end;
                        if !self.geometry.can_walk_to(end) || !self.geometry.is_mobile(end, &water)
                        {
                            end = self
                                .geometry
                                .unstuck_position(end, &water, &[], 192.0)
                                .unwrap_or_else(|| self.clip_motion(startp, end, now, false));
                        }
                        let a = self.am(id);
                        a.position = end;
                        a.motion = None;
                        packets.push(
                            Scene {
                                moves: vec![move_event(end, 0, 5, id)],
                                ..Default::default()
                            }
                            .packet(),
                        );
                    }
                }
                return packets;
            }
            503 if payload.len() >= 13 => {
                scene_id = rd32(0);
                target = rd32(4);
                slot = payload[8];
                x = rdi16(9) as f64;
                y = rdi16(11) as f64;
                start = self.a(id).position_at(now);
            }
            510 if payload.len() >= 12 => {
                scene_id = rd32(0);
                let (sx, sy) = (rdi16(4) as f64, rdi16(6) as f64);
                x = rdi16(8) as f64;
                y = rdi16(10) as f64;
                if !self.geometry.inside((sx, sy)) {
                    return packets;
                }
                start = self.geometry.clamp_tank_position((sx, sy));
                target = 0;
                slot = 0;
                if scene_id == self.scene_id && !self.blocked(id, "attack", now) {
                    let water = self.water_rects(now);
                    let a = self.a(id);
                    let crossing = a.motion.map_or(false, |m| a.motion_kind != 0 && m.3 > now);
                    if crossing && !self.geometry.in_playable_region(start) {
                        return packets;
                    }
                    if !crossing
                        && (!self.geometry.can_walk_to(start)
                            || rect_contact(start, start, &water, 35.999).is_some())
                    {
                        let current = self.pos_at(id, now);
                        if self.geometry.can_walk_to(current)
                            && rect_contact(current, current, &water, 35.999).is_none()
                        {
                            let a = self.am(id);
                            a.position = current;
                            a.motion = None;
                            packets.push(stop_move(self.scene_id, id, current));
                            return packets;
                        }
                    }
                }
            }
            _ => return packets,
        }
        if scene_id == self.scene_id
            && self.geometry.id == super::modes::world_boss::MAP
            && slot == 1
            && self
                .modes
                .world_boss
                .as_ref()
                .map_or(false, |wb| wb.energy >= 8)
        {
            let ctx = self.new_id(2) as u64;
            self.damage_context = Some((id, ctx));
            let stealth = super::guild_combat::stealth_version(self, id);
            let cast_pkts = super::modes::world_boss::cast_energy(self, id, (x, y), now);
            if !cast_pkts.is_empty() {
                packets.extend(super::guild_combat::reveal_after_cast(self, id, stealth, now));
            }
            self.damage_context = None;
            packets.extend(cast_pkts);
            return packets;
        }
        if scene_id == self.scene_id && slot == 4 {
            let ctx = self.new_id(2) as u64;
            self.damage_context = Some((id, ctx));
            let cast_pkts = super::guild_combat::cast(self, id, (x, y), target, now);
            self.damage_context = None;
            packets.extend(cast_pkts);
            return packets;
        }
        let has_slot = self.a(id).cooldowns.contains_key(&slot);
        if scene_id == self.scene_id && has_slot && !self.skill_sealed(id, slot, now) {
            let ctx = self.new_id(2) as u64;
            self.damage_context = Some((id, ctx));
            self.current_slot = Some(slot);
            let stealth = super::guild_combat::stealth_version(self, id);
            let cast = k.cast(self, id, slot, start, (x, y), target, now);
            if !cast.is_empty() {
                self.am(id).pk_safe_until = 0;
                packets.extend(super::guild_combat::reveal_after_cast(self, id, stealth, now));
                if self.has_buff(id, 358902, now) {
                    packets.extend(self.remove_buff(id, 358902, now, false));
                }
                if self.has_buff(id, 30105, now) {
                    packets.extend(self.remove_buff(id, 30105, now, false));
                }
            }
            packets.extend(cast);
            self.damage_context = None;
            self.current_slot = None;
        }
        packets
    }

    /// PvP part of `BattleArena.__init__`: `pk_rules.initialize`, 3s intro with native locks,
    /// `_map_tick`, every `on_spawn` and (with `bot_attacks`) `_pk_tick` → `bot::tick`.
    pub fn start_pk(&mut self, now: i64, bot_attacks: bool) {
        use super::modes::{
            base, death, death_city, escort, fastfood, map_mechanics, occupy, quicksand,
        };
        let gid = self.geometry.id;
        if gid == super::modes::world_boss::MAP {
            let (round_id, initial_hp, remaining_ms) = self
                .modes
                .world_boss
                .as_ref()
                .map(|wb| {
                    (
                        wb.round_id,
                        if wb.initial_hp_milli > 0 {
                            wb.initial_hp_milli
                        } else {
                            super::modes::world_boss::MAX_HP * 1000
                        },
                        if wb.remaining_ms > 0 {
                            wb.remaining_ms
                        } else {
                            1_800_000
                        },
                    )
                })
                .unwrap_or((0, super::modes::world_boss::MAX_HP * 1000, 1_800_000));
            super::modes::world_boss::install(self, now, initial_hp, remaining_ms);
            if let Some(wb) = self.modes.world_boss.as_mut() {
                wb.round_id = round_id;
            }
            return;
        }
        // PvE has its own 15 minute run clock and 3 second intro. Python's
        // pve_rules.install does not pass through pk_rules.initialize or any
        // of the PvP mode installers below.
        if super::pve::chapters::PveChapterRuntime::is_pve_map(self) {
            super::pk::initialize(self, now);
            let ready = now + 3000;
            let ids: Vec<u32> = self
                .actors
                .values()
                .filter(|a| a.info.human)
                .map(|a| a.id)
                .collect();
            let mut intro_buffs = Vec::new();
            for id in ids {
                let (x, y, z) = (self.new_id(6), self.new_id(6), self.new_id(6));
                intro_buffs.push((id, x, y, z));
            }
            if let Some(pk) = self.pk.as_mut() {
                pk.begin = ready;
                pk.end = ready + 900_000;
                pk.intro_until = ready;
                pk.intro_buffs = intro_buffs;
            }
            super::map_objects::install(self);
            self.modes.map_objects = true;
            let (rt, _initial_packets) =
                super::pve::chapters::PveChapterRuntime::install(self, 1, now);
            self.modes.pve = Some(rt);
            self.queue(ready, Ev::Spawn(1));
            self.queue(ready, Ev::MapTick);
            return;
        }
        // battle_runtime.py: robos and fastfood mascots join before `pk_rules.initialize`.
        if self
            .geometry
            .data
            .get("robos")
            .and_then(|v| v.as_array())
            .map_or(false, |a| !a.is_empty())
        {
            map_mechanics::install_robos(self);
        }
        if gid == 17 {
            fastfood::install(self);
        }
        super::pk::initialize(self, now);
        let mut m = super::modes::ModeRuntime::default();
        if matches!(gid, 12 | 14 | 50 | 169) {
            m.base = Some(base::BaseModeState::install(self));
        }
        if !self.tank_test {
            let intro_until = now + 3000;
            let ids: Vec<u32> = self
                .actors
                .values()
                .filter(|a| !a.info.npc())
                .map(|a| a.id)
                .collect();
            let mut intro = Vec::new();
            for a in ids {
                let (x, y, z) = (self.new_id(6), self.new_id(6), self.new_id(6));
                intro.push((a, x, y, z));
            }
            let pk = self.pk.as_mut().unwrap();
            pk.intro_until = intro_until;
            pk.intro_buffs = intro;
        }
        // Remaining installers in `BattleArena.__init__` order.
        if matches!(gid, 7 | 9 | 10 | 37 | 170) {
            m.occupy = Some(occupy::OccupyState::install(self));
        }
        if gid == 18 {
            map_mechanics::install_totems(self);
        }
        if gid == 70 {
            escort::install(self);
            m.escort = true;
        }
        if matches!(gid, 20 | 36) {
            map_mechanics::install_cows(self);
            m.cows = true;
        }
        super::map_objects::install(self);
        m.map_objects = true;
        if matches!(gid, 35 | 40) {
            m.portals = Some(map_mechanics::PortalState::install(self));
        }
        if gid == 21 {
            m.lightning = Some(map_mechanics::LightningState::install(self));
        }
        if gid == 1 {
            m.maya = Some(map_mechanics::MayaState::install(self));
        }
        if gid == 170 {
            quicksand::install(self);
            m.quicksand = true;
        }
        if matches!(gid, 30 | 40) {
            let d = death::DeathState::install(self, now);
            if gid == 40 {
                m.death_city = Some(death_city::DeathCityState::install(self, &d));
            }
            m.death = Some(d);
        }
        if matches!(
            gid,
            1 | 4 | 12 | 14 | 17 | 21 | 30 | 40 | 34 | 35 | 36 | 50 | 70 | 169
        ) {
            m.air_drop_due_at = self.pk.as_ref().map_or(now, |p| p.begin) + 60_000;
        }
        if super::pve::chapters::PveChapterRuntime::is_pve_map(self) {
            let (rt, _init) = super::pve::chapters::PveChapterRuntime::install(self, 1, now);
            m.pve = Some(rt);
        }
        self.modes = m;
        let ready = self
            .pk
            .as_ref()
            .map(|p| {
                if p.intro_until > 0 {
                    p.intro_until
                } else {
                    now
                }
            })
            .unwrap_or(now);
        let has_intro = self.pk.as_ref().map_or(false, |p| p.intro_until > 0);
        self.queue(if has_intro { ready } else { ready + 50 }, Ev::MapTick);
        for id in self.ids() {
            self.queue(ready, Ev::Spawn(id));
        }
        if bot_attacks && !self.tank_test {
            self.bot_tick = Some(super::bot::tick);
            self.queue(ready + 200, Ev::PkTick);
        }
    }

    /// Runs every actor's `on_spawn` (the arena queues these at the intro end).
    pub fn dispatch_spawn_all(&mut self, now: i64) -> Packets {
        let mut out = Vec::new();
        for id in self.ids() {
            let k = self.a(id).kit;
            out.extend(k.on_spawn(self, id, now));
        }
        out
    }

    // ------------------------------------------------------------- spawning actors

    /// Creates an actor with the base `TankActions.__init__` state.
    pub fn spawn_actor(&mut self, id: u32, info: Info, camp: u8, spawn: P) -> u32 {
        let kit = super::kits::kit_for(info.tank_id);
        self.spawn_actor_kit(id, info, camp, spawn, kit)
    }

    /// `KitClass(arena, ident, info, camp, spawn)` with an explicit kit (summons).
    pub fn spawn_actor_kit(
        &mut self,
        id: u32,
        mut info: Info,
        camp: u8,
        spawn: P,
        kit: &'static dyn super::kits::Kit,
    ) -> u32 {
        let mut stats = tank_stats(info.tank_id, info.tank_level, info.tank_strength);
        crate::tank_balance::apply_live_tank_stats(info.tank_id, &mut stats);
        super::loadouts::apply_flat_bonuses(&mut stats, id, &info);
        let hp = stats.dec("iHp");
        info.extra.insert("hp".into(), json!(ceil_i(hp)));
        let now = self.clock();
        let mut cooldowns = IndexMap::new();
        for s in kit.slots() {
            cooldowns.insert(*s, 0);
        }
        let mut actor = Actor {
            id,
            camp,
            last_speed: stats.i("iSpeed"),
            last_interval: stats.i("iFireInterv"),
            // SwordGod starts with an empty MP bar in `swordgod_actions.py::__init__`;
            // its first `on_spawn` runs after the 3 s intro, so entry snapshots must
            // also expose zero instead of the tank template's maximum MP.
            mp: if matches!(info.tank_id, 10000081 | 10000062) {
                0
            } else {
                stats.i("iMp")
            },
            stats,
            position: spawn,
            spawn,
            motion: None,
            motion_kind: 0,
            hp,
            max_hp: hp,
            generation: 0,
            forced_until: 0,
            cooldowns,
            speed_lock: None,
            buff_started: IndexMap::new(),
            buff_stacks: HashMap::new(),
            buff_versions: HashMap::new(),
            buff_sources: HashMap::new(),
            shields: Vec::new(),
            last_attack: None,
            respawn_at: 0,
            pk_safe_until: 0,
            crystal_crits: HashMap::new(),
            crystal_heal_at: now + 5000,
            damage_credit: None,
            dash_id: 0,
            map_rect: None,
            map_shield_hits: 0,
            ext: ActorExt::default(),
            info,
            kit,
            state: Box::new(()),
        };
        actor.state = kit.new_state(&actor);
        self.actors.insert(id, actor);
        id
    }
}

/// Options of `TankActions.damage`.
#[derive(Clone, Debug)]
pub struct Dmg {
    pub target: Option<u32>,
    pub school: School,
    pub basic: bool,
    pub lifesteal: Dec,
    pub reflected: bool,
    pub attacker_ap: Option<Dec>,
    pub periodic: bool,
    pub ignore_armor: bool,
    pub inverse_armor: bool,
    pub hp_swap_loss: Dec,
    pub resolved: Option<Dec>,
    pub source_generation: Option<u32>,
    pub credit_override: Option<(u32, u32)>,
    pub allow_friendly: bool,
    pub critical_handled: bool,
    pub crystal_vamp: bool,
    pub critical_display: bool,
    pub ignore_reductions: bool,
    pub extra_penetration: Dec,
}

impl Default for Dmg {
    fn default() -> Self {
        Dmg {
            target: None,
            school: School::Physical,
            basic: false,
            lifesteal: Dec::ZERO,
            reflected: false,
            attacker_ap: None,
            periodic: false,
            ignore_armor: false,
            inverse_armor: false,
            hp_swap_loss: Dec::ZERO,
            resolved: None,
            source_generation: None,
            credit_override: None,
            allow_friendly: false,
            critical_handled: false,
            crystal_vamp: true,
            critical_display: false,
            ignore_reductions: false,
            extra_penetration: Dec::ZERO,
        }
    }
}

impl Dmg {
    pub fn to(t: u32) -> Dmg {
        Dmg {
            target: Some(t),
            ..Default::default()
        }
    }
}

/// Options of `TankActions.shoot`.
#[derive(Clone, Debug)]
pub struct Shot {
    pub school: School,
    pub basic: bool,
    pub target: Option<u32>,
    pub speed_multiplier: f64,
    pub proc_: bool,
    pub power: Option<Dec>,
    pub lifesteal: Dec,
    pub reflected: bool,
    pub hit_ids: Vec<(u32, u32)>,
    pub range_multiplier: Dec,
    pub through_walls: bool,
    pub context: Value,
    pub attack_key: Option<(u32, u32, i64, u32)>,
    pub fixed_destination: bool,
    pub critical_display: bool,
}

impl Default for Shot {
    fn default() -> Self {
        Shot {
            school: School::Physical,
            basic: false,
            target: None,
            speed_multiplier: 1.0,
            proc_: false,
            power: None,
            lifesteal: Dec::ZERO,
            reflected: false,
            hit_ids: Vec::new(),
            range_multiplier: Dec::ONE,
            through_walls: false,
            context: Value::Null,
            attack_key: None,
            fixed_destination: false,
            critical_display: false,
        }
    }
}

impl Shot {
    pub fn physical_basic() -> Shot {
        Shot {
            basic: true,
            ..Default::default()
        }
    }
}

/// Row-typed convenience used by kits.
pub fn row_i(r: &Row, k: &str) -> i64 {
    r.i(k)
}

pub fn template_row(file: &str, keys: &[(&str, i64)]) -> Option<Row> {
    table_row(file, keys)
}
