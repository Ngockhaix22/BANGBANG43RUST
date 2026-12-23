//! Port of `server/bot_ai.py` — the **legacy** bot policy (delayed observations, A* navigation,
//! native kit execution). `elite_v1` (`bot_elite.py`, `bot_teamwork.py`, ...) is not ported yet.
//!
//! Not ported yet (TODO, see PORT_STATUS.md): per-tank policy modules `bot_ai01..20`
//! (tanks listed there currently fall back to the default branches), mode objectives
//! (`death_mode`, `base_mode`, `occupy_rules`, `escort_mode`, `cow_objectives`, `lightning_map`,
//! `totem_objectives`, `maya_map`, `map_portals`), repair boxes (`map_objects`), Robo/NPC routes
//! (`decide_robo`), guild AI, map 170/40 hazards.

pub mod elite;
pub mod guild_ai;
pub mod navigation;
pub mod obstacles;
pub mod policy;
pub mod pro_hazards;
pub mod pro_navigation;
pub mod teamwork;

use super::arena::{Arena, Ev, Kind};
use super::geometry::{dist, point_at, pyround, Rect, P};
use super::num::Dec;
use super::protocol::{stop_move, Packets, Scene, W};
use indexmap::IndexMap;
pub use navigation::Navigation;

/// The 39 tanks with full combat & support AI ported (5 original + 34 L4).
/// Keep sorted ascending so `has_bot_ai` can binary-search.
pub const BOT_AI_TANKS: [u32; 39] = [
    10000001, // ironman
    10000019, // gundam
    10000029, // chopper
    10000030, // darkknight
    10000031, // captain
    10000032, // teddy
    10000034, // hulk
    10000036, // wukong
    10000037, // hulu
    10000039, // thor
    10000042, // songoku
    10000043, // giong
    10000045, // sponge
    10000046, // luffy
    10000047, // pikachu
    10000049, // transformer
    10000053, // superman
    10000056, // quanvu
    10000061, // angel
    10000062, // optimus
    10000063, // thachsanh
    10000064, // ichigo
    10000065, // mermaid
    10000066, // edwina
    10000071, // joker
    10000072, // apocalypse
    10000075, // lubu
    10000076, // kaneki
    10000081, // swordgod
    10000085, // athena
    10000086, // fox
    10000087, // erlang
    10000088, // gilgamesh
    10000090, // natsu
    10000092, // hades
    10000097, // magneto
    10000106, // elsa
    10000110, // aquaman
    10000113, // timegoddess
];

pub fn has_bot_ai(tank_id: u32) -> bool {
    BOT_AI_TANKS.binary_search(&tank_id).is_ok()
}

/// Official tank classification (`client_TankBaseTemplate_table.nClassification`)
/// for role-balanced bot team generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotRole {
    Dps,
    Tank,
    Support,
}

pub fn bot_tank_role(tank_id: u32) -> BotRole {
    match tank_id {
        10000032 | 10000034 | 10000045 | 10000046 | 10000053 | 10000062 | 10000066 | 10000076
        | 10000090 => BotRole::Tank,
        10000029 | 10000031 | 10000037 | 10000061 | 10000085 | 10000113 => BotRole::Support,
        _ => BotRole::Dps,
    }
}

fn default_elite_tank_id() -> Option<i64> {
    Some(0)
}
fn default_elite_range() -> i64 {
    420
}
fn default_track_stability() -> f64 {
    0.85
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Obs {
    pub id: u32,
    pub generation: u32,
    pub pos: P,
    pub velocity: P,
    pub hp: f64,
    pub observed_at: i64,
    pub robo: bool,
    pub objective: bool,
    pub turret_rect: Option<Rect>,
    pub bomb_cart: bool,
    pub barrier: bool,
    pub structure: bool,
    /// Delayed bot_ai03 mark/control observations; never read from target live in combat.
    pub ai03_marks: u8,
    pub ai03_controlled: bool,
    pub ai06_controlled: bool,
    pub ai09_tank: bool,
    /// Delayed AI05 mark, attributed to this observer when applicable.
    pub ai05_mark: bool,
    #[serde(default)]
    pub hades_mark: bool,
    #[serde(default)]
    pub ichigo_mark: bool,
    #[serde(default)]
    pub airborne: bool,
    #[serde(default)]
    pub transformer_e: bool,
    #[serde(default)]
    pub transformer_r: bool,
    #[serde(default)]
    pub transformer_combo: bool,
    #[serde(default)]
    pub erlang_mark: bool,
    #[serde(default)]
    pub time_sleep: bool,
    #[serde(default)]
    pub magneto_lift: bool,
    #[serde(default = "default_elite_tank_id")]
    pub elite_tank_id: Option<i64>,
    #[serde(default = "default_elite_range")]
    pub elite_range: i64,
    #[serde(default)]
    pub elite_shield: f64,
    #[serde(default)]
    pub elite_guarded: bool,
    #[serde(default)]
    pub elite_control_ms: i64,
    #[serde(default)]
    pub elite_projectile_guard_ms: i64,
    #[serde(default = "default_track_stability")]
    pub elite_track_stability: f64,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct BulletObs {
    pub pos: P,
    pub velocity: P,
    pub observed_at: i64,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Brain {
    pub generation: u32,
    pub notice_at: i64,
    pub observations: Vec<Obs>,
    pub path: Vec<P>,
    pub goal: Option<P>,
    pub repath_at: i64,
    pub avoid_allies_until: i64,
    pub avoid_repath_at: i64,
    pub target: Option<u32>,
    pub objective: Option<String>,
    pub advance_stage: usize,
    pub bullets: Vec<BulletObs>,
    pub repair_check_at: i64,
    pub repair_goal: Option<P>,
    pub repair_box: Option<u32>,
    pub repair_threats: Vec<P>,
    /// `brain['route_blocker']` (bot_obstacles.note_blockage hint).
    pub route_blocker: Option<obstacles::RouteBlocker>,
    /// Patrol route state for Robo / Mascot / BaseRobot (`robo_actions.py` / `bot_ai.py::decide_robo`).
    pub route_point: Option<i64>,
    pub route_previous: Option<i64>,
    pub route_queue: Vec<P>,
    pub route_gen: u32,
    pub winds: Vec<super::modes::quicksand::WindObs>,
    pub vents: Vec<super::modes::death_city::VentObs>,
    pub siege_target: Option<u32>,
    /// Cached authored patrol destination used by PvE's per-tick ground walk.
    pub pve_patrolling: bool,
    pub pve_path_goal: Option<P>,
    pub pve_last_walk_at: Option<i64>,
    /// Elite V1 (`bot_elite`, `bot_execution`, `bot_engagement`, `bot_pro_hazards`) state.
    #[serde(default)]
    pub elite_micro_policy: Option<String>,
    #[serde(default)]
    pub elite_native_goal: bool,
    #[serde(default)]
    pub elite_task: Option<String>,
    #[serde(default)]
    pub elite_role: Option<String>,
    #[serde(default)]
    pub elite_stance: Option<String>,
    #[serde(default)]
    pub elite_anchor: Option<P>,
    #[serde(default)]
    pub elite_hold_center: Option<P>,
    #[serde(default)]
    pub elite_hold_radius: f64,
    #[serde(default)]
    pub elite_pressure: Option<(f64, f64)>,
    #[serde(default)]
    pub elite_retreat_until: i64,
    #[serde(default)]
    pub elite_final_push: bool,
    #[serde(default)]
    pub elite_target_generation: Option<u32>,
    #[serde(default)]
    pub elite_target_until: i64,
    #[serde(default)]
    pub elite_contact_target: Option<u32>,
    #[serde(default)]
    pub elite_contact_generation: Option<u32>,
    #[serde(skip)]
    pub elite_contact_previous_goal: Option<P>,
    #[serde(skip)]
    pub pro_cast_context: Option<elite::ProCastContext>,
    #[serde(default)]
    pub pro_fire_plan: Option<elite::ProFirePlan>,
    #[serde(default)]
    pub pro_isolated_contact: bool,
    #[serde(default)]
    pub elite_hazards: Vec<pro_hazards::HazardObs>,
    #[serde(default)]
    pub elite_hazard_goal: Option<P>,
    #[serde(default)]
    pub aim: Option<P>,
}

#[derive(Default)]
pub struct BotState {
    pub brains: IndexMap<u32, Brain>,
    pub navigation: Option<Navigation>,
    pub tick_seq: i64,
    pub repaths_tick_now: Option<i64>,
    pub repaths_this_tick: i64,
    /// Live Occupy flag snapshot synced from `service::Match` (`(index, pos, owner_camp, locked)`).
    pub occupy_flags: Vec<(i32, P, u8, bool)>,
    /// Frozen PvP bot policy (`"legacy"` or `"elite_v1"`).
    pub bot_ai: String,
    /// Optional per-camp policy override (`camp -> "legacy" | "elite_v1"`).
    pub bot_ai_camps: std::collections::HashMap<u8, String>,
    /// Room type (`4` = custom/practice excludes elite_v1).
    pub room_type: i64,
    /// Shared Elite V1 team plans (`pk['elite_teams']`).
    pub elite_teams: std::collections::HashMap<u8, teamwork::EliteTeamPlan>,
}

fn ratio(ar: &Arena, id: u32) -> f64 {
    let a = ar.a(id);
    (a.hp / a.max_hp.max(Dec::ONE))
        .to_string()
        .parse::<f64>()
        .unwrap_or(0.0)
}

fn incoming_threat(ar: &Arena, id: u32, now: i64) -> bool {
    let pos = ar.a(id).position_at(now);
    ar.bots.brains.get(&id).is_some_and(|brain| {
        brain.bullets.iter().any(|shot| {
            let (vx, vy) = shot.velocity;
            let speed2 = vx * vx + vy * vy;
            if speed2 == 0.0 {
                return false;
            }
            let age = ((now - shot.observed_at) as f64 / 1000.0).max(0.0);
            let (bx, by) = (shot.pos.0 + vx * age, shot.pos.1 + vy * age);
            let eta = ((pos.0 - bx) * vx + (pos.1 - by) * vy) / speed2;
            (0.0..=0.8).contains(&eta) && dist(pos, (bx + vx * eta, by + vy * eta)) < 90.0
        })
    })
}

fn safe_endpoint(ar: &Arena, id: u32, seen: &[Obs], endpoint: P, now: i64, retreat: bool) -> bool {
    let pos = ar.a(id).position_at(now);
    if !mobility_goal_ok(ar, id, pos, endpoint) {
        return false;
    }
    let threat_count = |point: P, radius: f64| {
        seen.iter()
            .filter(|s| !s.barrier && dist(point, s.pos) <= radius)
            .count()
    };
    if retreat {
        return threat_count(endpoint, 300.0) <= threat_count(pos, 300.0);
    }
    let allies = ar
        .actors
        .values()
        .filter(|a| {
            a.alive()
                && a.camp == ar.a(id).camp
                && !a.info.npc()
                && dist(endpoint, a.position_at(now)) <= 480.0
        })
        .count();
    ratio(ar, id) >= 0.45 && threat_count(endpoint, 360.0) <= allies + 1
}

fn aim_in_range(pos: P, dest: P, radius: f64) -> P {
    let distance = dist(pos, dest);
    let point = point_at(pos, dest, ((radius - 8.0) / distance.max(1.0)).min(1.0));
    (pyround(point.0) as f64, pyround(point.1) as f64)
}

fn holds_close_range_spacing(tank: i64, desired: f64) -> bool {
    if matches!(tank, 10000056 | 10000003) {
        return true;
    }
    let threshold = match tank {
        10000002 | 10000037 | 10000073 | 10000085 => Some((200.0, false)),
        10000039 | 10000047 | 10000043 | 10000069 | 10000089 => Some((240.0, false)),
        10000034 | 10000036 | 10000046 | 10000066 => Some((200.0, false)),
        10000067 | 10000075 | 10000077 | 10000081 | 10000096 | 10000099 | 10000118 => {
            Some((200.0, true))
        }
        10000105 | 10000112 | 10000058 | 10000088 | 10000098 => Some((200.0, true)),
        10000008 | 10000100 | 10000078 | 10000110 | 10000111 => Some((210.0, true)),
        10000038 | 10000059 | 10000070 | 10000076 => Some((200.0, true)),
        10000051 | 10000042 | 10000064 | 10000062 | 10000082 => Some((200.0, true)),
        10000061 | 10000092 | 10000044 | 10000093 => Some((200.0, true)),
        10000049 | 10000053 | 10000090 | 10000104 | 10000102 => Some((200.0, true)),
        10000072 | 10000087 => Some((200.0, true)),
        10000050 | 10000109 | 10000083 | 10000080 => Some((200.0, true)),
        10000094 | 10000097 | 10000113 | 10000116 | 10000117 => Some((200.0, true)),
        _ => None,
    };
    threshold.map_or(false, |(limit, inclusive)| {
        if inclusive {
            desired <= limit
        } else {
            desired < limit
        }
    })
}

fn mobility_goal_ok(ar: &Arena, id: u32, pos: P, endpoint: P) -> bool {
    let Some(brain) = ar.bots.brains.get(&id) else {
        return true;
    };
    if !matches!(
        brain.objective.as_deref(),
        Some("flag_hold" | "bomb_escort" | "bomb_intercept" | "survive" | "base_defend")
    ) {
        return true;
    }
    let goal = brain.goal.unwrap_or(pos);
    dist(endpoint, goal) <= dist(pos, goal).max(144.0)
}

fn mobility(
    ar: &Arena,
    id: u32,
    target: &Obs,
    seen: &[Obs],
    dest: P,
    retreat: bool,
    now: i64,
    length: f64,
    fixed: bool,
    blink: bool,
) -> Option<P> {
    let pos = ar.a(id).position_at(now);
    let distance = dist(pos, target.pos);
    let direction = if retreat {
        point_at(pos, target.pos, -1.0)
    } else {
        dest
    };
    let direction = ar.geometry.clamp_tank_position(direction);
    if dist(pos, direction) < 1.0 {
        return None;
    }
    let requested = super::melee::aimed(pos, direction, length, fixed);
    let endpoint = if blink {
        ar.blink_destination(id, pos, requested)
    } else {
        ar.move_destination(id, pos, requested)
    };
    if dist(pos, endpoint) < 72.0 || !mobility_goal_ok(ar, id, pos, endpoint) {
        return None;
    }
    let after = dist(endpoint, target.pos);
    if retreat {
        if after < distance + 72.0 {
            return None;
        }
    } else {
        if after > 200.0 || after > distance - 60.0 {
            return None;
        }
        let friends = ar
            .actors
            .values()
            .filter(|a| {
                a.alive()
                    && a.camp == ar.a(id).camp
                    && !a.info.npc()
                    && dist(endpoint, a.position_at(now)) <= 480.0
            })
            .count();
        let threats = seen
            .iter()
            .filter(|s| !s.barrier && dist(endpoint, s.pos) < 360.0)
            .count();
        if ratio(ar, id) < 0.45 || threats > friends + 1 {
            return None;
        }
    }
    Some(if fixed { direction } else { requested })
}

fn special_npc(ar: &Arena, id: u32) -> bool {
    let i = &ar.a(id).info;
    i.flag("robo") || i.flag("base_robot") || i.flag("mascot") || i.flag("map_spider")
}

fn nav(ar: &mut Arena) -> &mut Navigation {
    if ar.bots.navigation.is_none() {
        ar.bots.navigation = Some(Navigation::new());
    }
    ar.bots.navigation.as_mut().unwrap()
}

/// `navigation.path(...)` with the arena geometry.
fn nav_path(ar: &mut Arena, start: P, goal: P, threats: &[P], blockers: &[P]) -> Vec<P> {
    if ar.bots.navigation.is_none() {
        ar.bots.navigation = Some(Navigation::new());
    }
    let mut n = ar.bots.navigation.take().unwrap();
    let r = n.path(&ar.geometry, start, goal, threats, blockers);
    ar.bots.navigation = Some(n);
    r
}

// ------------------------------------------------------------------ observation

/// `_visible_kind` → Some((turret, barrier)).
fn visible_kind(
    ar: &Arena,
    observer: u32,
    target: u32,
    now: i64,
    navigation: bool,
) -> Option<(bool, bool)> {
    let (o, t) = (ar.a(observer), ar.a(target));
    if t.camp == o.camp || !t.alive() {
        return None;
    }
    let ti = &t.info;
    let is_map_obj = ti.flag("map_object");
    let gid = ar.geometry.id;
    if is_map_obj && gid == 35 && o.info.flag("robo") {
        return None;
    }
    let turret = ([1, 9, 10, 12, 14, 17, 21, 35, 36, 37, 50, 70, 169, 170].contains(&gid)
        && ti.flag("map_turret"))
        || ([12, 14, 50, 169].contains(&gid) && ti.flag("base"));
    let npc_t = ti.int("npc_template");
    let mut barrier = (is_map_obj && [12, 14, 50, 70, 169].contains(&gid) && !turret)
        || (gid == 21 && ti.flag("energy_barrier"))
        || (gid == 34 && is_map_obj && (npc_t == 2034 || npc_t == 2035));
    // map 35 portal-adjacent 2039 gates: requires map_portals data (not ported).
    barrier = barrier || (navigation && !o.info.npc() && ti.flag("ordinary_obstacle"));
    if o.info.flag("base_robot") && ti.npc() && !(ti.flag("base_robot") || turret) {
        return None;
    }
    if is_map_obj && !(turret || barrier) {
        return None;
    }
    if turret && super::map_objects::turret_locked(ar, target) {
        return None;
    }
    if !is_map_obj {
        if ar.is_untargetable(target) {
            return None;
        }
        let types = ar.buff_types(target, now);
        if types.contains(&26) && !types.contains(&32) {
            return None;
        }
    }
    Some((turret, barrier))
}

fn visible_line(ar: &Arena, start: P, mut radius: f64, pos: P, exclude: &[Rect]) -> bool {
    if ar.geometry.id == 40 {
        radius = radius.min(600.0);
    }
    if dist(start, pos) > radius {
        return false;
    }
    if matches!(ar.geometry.id, 1 | 40)
        && !super::modes::map_mechanics::visible_from(ar, start, pos)
    {
        return false;
    }
    ar.geometry
        .wall_contact(start, pos, 0.0, exclude, false)
        .is_none()
}

/// `observable(arena, observer, target, now, radius=960)`.
pub fn observable_range(ar: &Arena, observer: u32, target: u32, now: i64, range: f64) -> bool {
    let Some(kind) = visible_kind(ar, observer, target, now, false) else {
        return false;
    };
    let ex: Vec<Rect> = if kind.0 || kind.1 {
        ar.a(target).map_rect.into_iter().collect()
    } else {
        vec![]
    };
    visible_line(
        ar,
        ar.a(observer).position_at(now),
        range,
        ar.a(target).position_at(now),
        &ex,
    )
}

/// `observable(arena, observer, target, now)`.
pub fn observable(ar: &Arena, observer: u32, target: u32, now: i64) -> bool {
    observable_range(ar, observer, target, now, 960.0)
}

/// `team_visible(arena, actor, target, now)`: native target-lock check (also for human casts).
pub fn team_visible(ar: &Arena, id: u32, target: u32, now: i64) -> bool {
    let camp = ar.a(id).camp;
    ar.actors
        .values()
        .any(|s| s.alive() && s.camp == camp && !s.info.npc() && observable(ar, s.id, target, now))
}

/// `observe(arena, actor, brain, now)`.
pub fn observe(ar: &Arena, id: u32, previous: &[Obs], now: i64) -> Vec<Obs> {
    let me = ar.a(id);
    let scouts: Vec<P> = if special_npc(ar, id) {
        vec![me.position_at(now)]
    } else {
        ar.actors
            .values()
            .filter(|a| a.alive() && a.camp == me.camp && !a.info.npc())
            .map(|a| a.position_at(now))
            .collect()
    };
    let radius = if me.info.flag("base_robot") {
        650.0
    } else if special_npc(ar, id) {
        600.0
    } else {
        960.0
    };
    if scouts.is_empty() {
        return vec![];
    }
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for s in &scouts {
        x0 = x0.min(s.0);
        x1 = x1.max(s.0);
        y0 = y0.min(s.1);
        y1 = y1.max(s.1);
    }
    let (x0, x1, y0, y1) = (x0 - radius, x1 + radius, y0 - radius, y1 + radius);
    let mut seen = Vec::new();
    for t in ar.actors.values() {
        if t.camp == me.camp || !t.alive() {
            continue;
        }
        if t.motion.is_none() {
            let (tx, ty) = t.position;
            if tx < x0 || tx > x1 || ty < y0 || ty > y1 {
                continue;
            }
        }
        let Some((turret, barrier)) = visible_kind(ar, id, t.id, now, true) else {
            continue;
        };
        let pos = t.position_at(now);
        let ex: Vec<Rect> = if turret || barrier {
            t.map_rect.into_iter().collect()
        } else {
            vec![]
        };
        if !scouts
            .iter()
            .any(|s| visible_line(ar, *s, radius, pos, &ex))
        {
            continue;
        }
        let mut velocity = (0.0, 0.0);
        if let Some(old) = previous.iter().find(|o| o.id == t.id) {
            if old.generation == t.generation {
                let dt = (now - old.observed_at).max(1) as f64 / 1000.0;
                velocity = (
                    ((pos.0 - old.pos.0) / dt).clamp(-400.0, 400.0),
                    ((pos.1 - old.pos.1) / dt).clamp(-400.0, 400.0),
                );
            }
        }
        let observed_tank = ar.a(id).info.tank_id;
        let ai03_marks = match observed_tank {
            10000039 => {
                if ar.has_buff(t.id, 313132, now) {
                    2
                } else if ar.has_buff(t.id, 313131, now) {
                    1
                } else {
                    0
                }
            }
            10000047 => (1..=4)
                .rev()
                .find(|n| ar.has_buff(t.id, 321120 + *n as i64, now))
                .unwrap_or(0),
            _ => 0,
        };
        let buff_types = ar.buff_types(t.id, now);
        let ai03_controlled = buff_types.iter().any(|v| [30, 35, 36, 62].contains(v));
        let ai06_controlled = buff_types.iter().any(|v| [30, 35, 36, 62, 66].contains(v));
        let ai05_mark = observed_tank == 10000081
            && ar.has_buff(t.id, 355202, now)
            && t.buff_sources.get(&355202) == Some(&id);
        let hades_mark = observed_tank == 10000092
            && (367203..=367206)
                .any(|b| ar.has_buff(t.id, b, now) && t.buff_sources.get(&b) == Some(&id));
        let ichigo_mark = observed_tank == 10000064
            && ar.has_buff(t.id, 339210, now)
            && t.buff_sources.get(&339210) == Some(&id);
        let airborne = observed_tank == 10000064 && ar.a(id).kit.bot_is_airborne(ar, id, t.id, now);
        let transformer_e = observed_tank == 10000049
            && ar.has_buff(t.id, 324203, now)
            && t.buff_sources.get(&324203) == Some(&id);
        let transformer_r = observed_tank == 10000049
            && ar.has_buff(t.id, 324402, now)
            && t.buff_sources.get(&324402) == Some(&id);
        let transformer_combo = observed_tank == 10000049
            && ar.has_buff(t.id, 324413, now)
            && t.buff_sources.get(&324413) == Some(&id);
        let erlang_mark = observed_tank == 10000087
            && ar.has_buff(t.id, 361403, now)
            && t.buff_sources.get(&361403) == Some(&id);
        let time_sleep = observed_tank == 10000113 && ar.has_buff(t.id, 389202, now);
        let magneto_lift = observed_tank == 10000097 && ar.has_buff(t.id, 372202, now);
        let i = &t.info;
        seen.push(Obs {
            id: t.id,
            generation: t.generation,
            pos,
            velocity,
            hp: (t.hp / t.max_hp.max(Dec::ONE))
                .to_string()
                .parse::<f64>()
                .unwrap_or(0.0),
            observed_at: now,
            robo: i.flag("robo"),
            objective: i.flag("robo")
                || i.flag("base_robot")
                || i.flag("mascot")
                || i.flag("totem")
                || i.flag("bomb_cart")
                || turret
                || barrier,
            turret_rect: if turret || barrier { t.map_rect } else { None },
            bomb_cart: i.flag("bomb_cart"),
            barrier,
            structure: turret,
            ai03_marks,
            ai03_controlled,
            ai06_controlled,
            ai09_tank: !t.info.npc(),
            ai05_mark,
            hades_mark,
            ichigo_mark,
            airborne,
            transformer_e,
            transformer_r,
            transformer_combo,
            erlang_mark,
            time_sleep,
            magneto_lift,
            elite_tank_id: Some(0),
            elite_range: 420,
            elite_shield: 0.0,
            elite_guarded: false,
            elite_control_ms: 0,
            elite_projectile_guard_ms: 0,
            elite_track_stability: 0.85,
        });
    }
    seen
}

/// `observe_bullets`.
pub fn observe_bullets(ar: &Arena, id: u32, now: i64) -> Vec<BulletObs> {
    if special_npc(ar, id) {
        return vec![];
    }
    let pos = ar.a(id).position_at(now);
    let camp = ar.a(id).camp;
    let mut seen = Vec::new();
    let mut ids = Vec::new();
    for e in &ar.pending {
        let Ev::Actor(owner, Kind::Flight(f)) = &e.ev else {
            continue;
        };
        if f.kind != "bullet"
            || ar.actors.get(owner).map_or(true, |a| a.camp == camp)
            || ids.contains(&f.id)
        {
            continue;
        }
        ids.push(f.id);
        let point = if f.target.is_some() {
            f.pos
        } else {
            point_at(
                f.start,
                f.end,
                ((now - f.begin) as f64 / (f.finish - f.begin).max(1) as f64).clamp(0.0, 1.0),
            )
        };
        if dist(pos, point) > 600.0 || ar.geometry.bullet_wall(pos, point).is_some() {
            continue;
        }
        let (dx, dy) = (f.end.0 - point.0, f.end.1 - point.1);
        let length = dx.hypot(dy);
        if length != 0.0 {
            let speed = f.speed as f64;
            seen.push(BulletObs {
                pos: point,
                velocity: (dx / length * speed, dy / length * speed),
                observed_at: now,
            });
        }
    }
    seen
}

/// `evade`.
fn evade(ar: &mut Arena, id: u32, now: i64) {
    let pos = ar.a(id).position_at(now);
    let bullets = ar.bots.brains[&id].bullets.clone();
    for shot in bullets {
        let (vx, vy) = shot.velocity;
        let speed2 = vx * vx + vy * vy;
        if speed2 == 0.0 {
            continue;
        }
        let age = (now - shot.observed_at) as f64 / 1000.0;
        let (bx, by) = (shot.pos.0 + vx * age, shot.pos.1 + vy * age);
        let arrival = ((pos.0 - bx) * vx + (pos.1 - by) * vy) / speed2;
        if !(0.0 < arrival && arrival < 0.7)
            || dist(pos, (bx + vx * arrival, by + vy * arrival)) > 68.0
        {
            continue;
        }
        let speed = speed2.sqrt();
        let side = if id % 2 == 1 { 1.0 } else { -1.0 };
        let water = ar.water_rects(now);
        for sign in [side, -side] {
            let dest = (
                pyround(pos.0 - sign * vy / speed * 96.0) as f64,
                pyround(pos.1 + sign * vx / speed * 96.0) as f64,
            );
            if ar.geometry.walk_end(pos, dest, &water) == dest {
                let b = ar.bots.brains.get_mut(&id).unwrap();
                b.goal = Some(dest);
                b.repath_at = 0;
                return;
            }
        }
    }
}

pub(crate) fn stop(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let a = ar.a(id);
    if a.motion.is_none() || a.motion_kind != 0 {
        return vec![];
    }
    let pos = a.position_at(now);
    let a = ar.am(id);
    a.position = pos;
    a.motion = None;
    vec![stop_move(ar.scene_id, id, pos)]
}

fn repath_budget(ar: &mut Arena, now: i64) {
    if ar.bots.repaths_tick_now != Some(now) {
        ar.bots.repaths_tick_now = Some(now);
        ar.bots.repaths_this_tick = 0;
    }
}

/// `bot_obstacles.note_blockage(arena, actor, brain, waypoint, goal, now)`.
fn note_blockage(ar: &mut Arena, id: u32, waypoint: P, goal: P, now: i64) {
    let obs = ar.bots.brains[&id].observations.clone();
    if let Some(hint) = obstacles::detect_blockage(ar, id, &obs, waypoint, goal, now) {
        ar.bots.brains.get_mut(&id).unwrap().route_blocker = Some(hint);
    }
}

/// `walk(arena, actor, brain, goal, now)`.
pub(crate) fn walk(ar: &mut Arena, id: u32, goal: P, now: i64) -> Packets {
    walk_with_repath_override(ar, id, goal, now, false)
}

/// PvE trap waypoints invalidate their cached route immediately. Python's
/// `bot_ai.walk` exempts that authored waypoint change from the room A* cap.
pub(super) fn walk_pve(ar: &mut Arena, id: u32, goal: P, now: i64, route_changed: bool) -> Packets {
    walk_with_repath_override(ar, id, goal, now, route_changed)
}

fn walk_with_repath_override(
    ar: &mut Arena,
    id: u32,
    goal: P,
    now: i64,
    route_changed: bool,
) -> Packets {
    if ar.blocked(id, "move", now) || ar.speed(id, now) <= 0 {
        return vec![];
    }
    if ar.a(id).motion.map_or(false, |m| m.3 > now) {
        return vec![];
    }
    let pos = ar.a(id).position_at(now);
    if dist(pos, goal) < 20.0 {
        return stop(ar, id, now);
    }
    if ar.bots.navigation.is_none() {
        ar.bots.navigation = Some(Navigation::new());
    }
    let camp = ar.a(id).camp;
    let friends: Vec<P> = ar
        .actors
        .values()
        .filter(|a| {
            a.id != id
                && a.camp == camp
                && a.alive()
                && !a.info.flag("map_object")
                && !a.info.flag("cow_object")
                && !a.info.flag("bomb_cart")
                && !a.info.flag("totem")
        })
        .map(|a| a.position_at(now))
        .collect();
    let nearby: Vec<P> = friends
        .iter()
        .copied()
        .filter(|p| dist(pos, *p) < 240.0)
        .collect();
    let gid = ar.geometry.id;
    {
        let b = ar.bots.brains.get_mut(&id).unwrap();
        let has_path = !b.path.is_empty();
        if gid == 70
            && has_path
            && 0 < b.repath_at
            && b.repath_at <= now
            && now >= b.avoid_allies_until
            && b.repair_box.is_none()
            && dist(pos, b.path[0]) <= 48.0
            && dist(goal, *b.path.last().unwrap()) <= 72.0
        {
            b.repath_at = now + 500;
        }
        if !b.path.is_empty()
            && 0 < b.repath_at
            && b.repath_at <= now
            && now >= b.avoid_allies_until
            && b.repair_box.is_none()
            && dist(pos, b.path[0]) <= 64.0
            && dist(goal, *b.path.last().unwrap()) <= 96.0
        {
            b.repath_at = now + 900 + (id % 4) as i64 * 150;
        }
    }
    let mut need = now >= ar.bots.brains[&id].repath_at;
    repath_budget(ar, now);
    if need {
        if ar.bots.repaths_this_tick >= 2 && !route_changed {
            need = false;
        } else {
            ar.bots.repaths_this_tick += 1;
        }
    }
    if need {
        let (threats, avoid) = {
            let b = &ar.bots.brains[&id];
            (b.repair_threats.clone(), now < b.avoid_allies_until)
        };
        let blk: &[P] = if avoid { &nearby } else { &[] };
        let mut path = if policy::is_elite(ar, id) {
            let mut n = ar.bots.navigation.take().unwrap();
            let r = pro_navigation::path(&mut n, &ar.geometry, pos, goal, &threats, blk);
            ar.bots.navigation = Some(n);
            r
        } else {
            nav_path(ar, pos, goal, &threats, blk)
        };
        if matches!(ar.geometry.id, 35 | 40) && !ar.a(id).info.npc() {
            path = super::modes::map_mechanics::PortalState::route(ar, id, goal, path, now);
        }
        let b = ar.bots.brains.get_mut(&id).unwrap();
        b.path = path;
        b.repath_at = now + 1400 + (id % 4) as i64 * 200;
    }
    {
        let b = ar.bots.brains.get_mut(&id).unwrap();
        while !b.path.is_empty() && dist(pos, b.path[0]) < 18.0 {
            b.path.remove(0);
        }
        if b.path.is_empty() {
            note_blockage(ar, id, goal, goal, now);
            return vec![];
        }
    }
    let water = ar.water_rects(now);
    let forward = |ar: &Arena, waypoint: P| -> Option<(f64, usize, P)> {
        let mut steps: Vec<(f64, usize, P)> = super::arena::DIRECTIONS[..8]
            .iter()
            .enumerate()
            .map(|(i, (dx, dy))| {
                let p = (pos.0 + 24.0 * dx, pos.1 + 24.0 * dy);
                (dist(p, waypoint), i, p)
            })
            .collect();
        steps.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let d0 = dist(pos, waypoint);
        steps
            .into_iter()
            .find(|s| s.0 < d0 && ar.geometry.walk_end(pos, s.2, &water) == s.2)
    };
    let p0 = ar.bots.brains[&id].path[0];
    let mut step = forward(ar, p0);
    if step.is_none() && ar.bots.brains[&id].path.len() > 1 && dist(pos, p0) < 24.0 {
        let p1 = ar.bots.brains[&id].path[1];
        step = forward(ar, p1);
        if step.is_some() {
            ar.bots.brains.get_mut(&id).unwrap().path.remove(0);
        }
    }
    let Some((_, direction, dest)) = step else {
        let wp = ar.bots.brains[&id].path[0];
        note_blockage(ar, id, wp, goal, now);
        let b = ar.bots.brains.get_mut(&id).unwrap();
        b.path.clear();
        b.repath_at = now + 500;
        return stop(ar, id, now);
    };
    if friends
        .iter()
        .any(|p| dist(dest, *p) < 64.0 && dist(dest, *p) < dist(pos, *p) - 1.0)
    {
        ar.bots.brains.get_mut(&id).unwrap().avoid_allies_until = now + 2000;
        if now >= ar.bots.brains[&id].avoid_repath_at && ar.bots.repaths_this_tick < 2 {
            ar.bots.repaths_this_tick += 1;
            let threats = ar.bots.brains[&id].repair_threats.clone();
            let path = nav_path(ar, pos, goal, &threats, &nearby);
            let b = ar.bots.brains.get_mut(&id).unwrap();
            b.path = path;
            b.repath_at = now + 1400 + (id % 4) as i64 * 150;
            b.avoid_repath_at = b.repath_at;
        }
        return stop(ar, id, now);
    }
    let speed = ar.speed(id, now);
    let dur = (pyround(dist(pos, dest) * 1000.0 / speed as f64)).max(1);
    {
        let a = ar.am(id);
        a.position = pos;
        a.motion = Some((pos, dest, now, now + dur));
        a.motion_kind = 0;
    }
    vec![Scene {
        moves: vec![W::default()
            .u32(id)
            .i16(pos.0 as i16)
            .i16(pos.1 as i16)
            .i16(speed as i16)
            .u8(direction as u8)
            .u8(0)
            .done()],
        ..Default::default()
    }
    .packet()]
}

fn elite_contact(ar: &Arena, id: u32) -> bool {
    ar.bots
        .brains
        .get(&id)
        .and_then(|b| b.elite_micro_policy.as_deref())
        == Some("legacy_contact")
        && policy::is_elite(ar, id)
        && elite::LOCAL_LEGACY_MAPS.contains(&ar.geometry.id)
}

/// `aim` (dispatches to `bot_elite.aim` during `legacy_contact`, else `_legacy_aim`).
fn aim(ar: &mut Arena, id: u32, o: &Obs, now: i64) -> P {
    if elite_contact(ar, id) {
        return elite::aim(ar, id, o, now);
    }
    let start = ar.a(id).position_at(now);
    let pos = o.pos;
    let distance = dist(start, pos);
    let travel = (distance / 850.0).min(0.65);
    let lead = ar.rng.uniform(0.5, 0.95);
    let error = ar.rng.gauss(0.0, 8.0 + distance * 0.025);
    let angle = (pos.1 - start.1).atan2(pos.0 - start.0);
    ar.geometry.clamp_tank_position((
        pos.0 + o.velocity.0 * travel * lead - angle.sin() * error,
        pos.1 + o.velocity.1 * travel * lead + angle.cos() * error,
    ))
}

/// `perform` (PRO slot-0 projectile-guard check + `_native_perform` including slot 4 guild skill).
pub fn perform(ar: &mut Arena, id: u32, slot: u8, dest: P, target: u32, now: i64) -> Packets {
    if slot == 0 && policy::is_elite(ar, id) {
        let ctx_match = ar
            .bots
            .brains
            .get(&id)
            .and_then(|b| b.pro_cast_context.as_ref())
            .filter(|ctx| {
                ctx.observed_at == now
                    && ctx.sample.id == target
                    && ctx.cursor == dest
                    && ar.a(id).cooldowns.get(&0).copied().unwrap_or(now + 1) <= now
            })
            .map(|ctx| ctx.sample.clone());
        if let Some(sample) = ctx_match {
            if elite::basic_profile(ar, id, now).is_some()
                && !elite::basic_target_open(ar, Some(id), &sample, now)
            {
                return vec![];
            }
        }
    }
    if slot == 4 {
        let ctx = ar.new_id(2) as u64;
        ar.damage_context = Some((id, ctx));
        ar.current_slot = Some(4);
        let stealth = super::guild_combat::stealth_version(ar, id);
        let mut packets = super::guild_combat::cast(ar, id, dest, target, now);
        if !packets.is_empty() {
            ar.am(id).pk_safe_until = 0;
            packets.extend(super::guild_combat::reveal_after_cast(ar, id, stealth, now));
            for buff in [358902i64, 30105] {
                if ar.has_buff(id, buff, now) {
                    packets.extend(ar.remove_buff(id, buff, now, false));
                }
            }
        }
        ar.damage_context = None;
        ar.current_slot = None;
        return packets;
    }
    let tank = ar.a(id).info.tank_id;
    let cleanse = tank == 10000081 && slot == 10 || ar.a(id).kit.bot_cleanse(ar, id, slot, now);
    let recast = tank == 10000075 && slot == 1 && ar.has_buff(id, 349204, now)
        || tank == 10000110 && slot == 2 && ar.a(id).kit.bot_charge_started_at(ar, id).is_some()
        || ar.a(id).kit.bot_recast(ar, id, slot, now);
    if !cleanse && !recast && ar.skill_sealed(id, slot, now) {
        return vec![];
    }
    if !recast && ar.a(id).cooldowns.get(&slot).map_or(true, |c| *c > now) {
        return vec![];
    }
    let ctx = ar.new_id(2) as u64;
    ar.damage_context = Some((id, ctx));
    ar.current_slot = Some(slot);
    let k = ar.a(id).kit;
    let start = ar.a(id).position_at(now);
    let stealth = super::guild_combat::stealth_version(ar, id);
    let mut packets = k.cast(ar, id, slot, start, dest, target, now);
    if !packets.is_empty() {
        ar.am(id).pk_safe_until = 0;
        packets.extend(super::guild_combat::reveal_after_cast(ar, id, stealth, now));
        if ar.has_buff(id, 358902, now) {
            packets.extend(ar.remove_buff(id, 358902, now, false));
        }
        if ar.has_buff(id, 30105, now) {
            packets.extend(ar.remove_buff(id, 30105, now, false));
        }
    }
    ar.damage_context = None;
    ar.current_slot = None;
    packets
}

/// Port of bot_ai01.support_choices for the supported AI01 kits.
fn support(ar: &mut Arena, id: u32, allies: &[u32], seen: &[Obs], now: i64) -> Packets {
    let tank = ar.a(id).info.tank_id;
    let pos = ar.a(id).position_at(now);
    let objective = ar.bots.brains.get(&id).and_then(|b| b.objective.as_deref());
    let recovering = ar
        .bots
        .brains
        .get(&id)
        .and_then(|b| b.repair_goal)
        .is_some();
    if !recovering
        && !matches!(
            objective,
            Some("flag_hold" | "survive" | "base_defend" | "bomb_escort" | "bomb_intercept")
        )
    {
        let seen_positions: Vec<(P, bool)> = seen.iter().map(|s| (s.pos, s.barrier)).collect();
        if let Some(goal) = ar.a(id).kit.bot_adjust_goal(ar, id, &seen_positions, now) {
            if let Some(brain) = ar.bots.brains.get_mut(&id) {
                brain.goal = Some(goal);
            }
        }
    }
    if tank == 10000110 {
        if let Some(started) = ar.a(id).kit.bot_charge_started_at(ar, id) {
            let elapsed = now - started;
            let radius = 120.0 + 240.0 * (elapsed as f64 / 3000.0).clamp(0.0, 1.0);
            let combat: Vec<&Obs> = seen.iter().filter(|s| !s.barrier && !s.structure).collect();
            let release = elapsed >= 750
                && (recovering
                    || combat.is_empty()
                    || combat.iter().any(|s| dist(pos, s.pos) <= radius)
                        && (elapsed >= 1500 || ratio(ar, id) < 0.35));
            if release {
                let p = perform(ar, id, 2, pos, id, now);
                if !p.is_empty() {
                    return p;
                }
            }
        }
    }
    if tank == 10000030 && !ar.has_buff(id, 305202, now) {
        let distance = seen
            .iter()
            .filter(|s| s.ai09_tank)
            .map(|s| dist(pos, s.pos))
            .fold(f64::INFINITY, f64::min);
        if distance < 600.0
            && (recovering
                || incoming_threat(ar, id, now)
                || (300.0 < distance && distance < 600.0))
        {
            let p = perform(ar, id, 1, pos, id, now);
            if !p.is_empty() {
                return p;
            }
        }
    }
    if tank == 10000034 && !ar.has_buff(id, 308601, now) {
        let pressure = seen
            .iter()
            .filter(|s| !s.barrier && dist(pos, s.pos) <= 300.0)
            .count();
        if ratio(ar, id) < 0.45 || ratio(ar, id) < 0.8 && pressure > 0 {
            let p = perform(ar, id, 2, pos, id, now);
            if !p.is_empty() {
                return p;
            }
        }
    }
    if tank == 10000088 && !ar.has_buff(id, 362401, now) {
        let near = seen.iter().any(|s| !s.barrier && dist(pos, s.pos) <= 650.0);
        let incoming = incoming_threat(ar, id, now);
        if near && !recovering || incoming {
            let p = perform(ar, id, 10, pos, id, now);
            if !p.is_empty() {
                return p;
            }
        }
    }
    if tank == 10000066 {
        let combat: Vec<&Obs> = seen.iter().filter(|s| !s.barrier && !s.structure).collect();
        let channel = ar.a(id).kit.bot_is_channel(ar, id);
        let near = |radius: f64| combat.iter().any(|s| dist(pos, s.pos) <= radius);
        if channel && (ar.a(id).mp < 20 || !near(200.0))
            || !channel && ar.a(id).mp >= 30 && near(140.0)
        {
            let p = perform(ar, id, 1, pos, id, now);
            if !p.is_empty() {
                return p;
            }
        }
    }
    if tank == 10000081 && ar.blocked(id, "attack", now) {
        let p = perform(ar, id, 10, pos, id, now);
        if !p.is_empty() {
            return p;
        }
    }
    if tank == 10000037 {
        let friends: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                a.alive()
                    && a.camp == ar.a(id).camp
                    && !a.info.npc()
                    && !ar.is_untargetable(a.id)
                    && dist(pos, a.position_at(now)) <= 600.0
            })
            .map(|a| a.id)
            .collect();
        let pressure = |p: P, radius: f64| -> usize {
            seen.iter()
                .filter(|s| !s.barrier && dist(p, s.pos) <= radius)
                .count()
        };
        let mut points = vec![pos];
        for ally in &friends {
            let p = ar.a(*ally).position_at(now);
            let d = dist(pos, p);
            let aim = point_at(pos, p, (472.0 / d.max(1.0)).min(1.0));
            points.push((pyround(aim.0) as f64, pyround(aim.1) as f64));
        }
        let mut best: Option<(f64, f64, P)> = None;
        for point in points.into_iter().filter(|p| ar.geometry.inside(*p)) {
            let covered: Vec<u32> = friends
                .iter()
                .copied()
                .filter(|a| dist(point, ar.a(*a).position_at(now)) <= 240.0)
                .collect();
            let wounded: Vec<u32> = covered
                .iter()
                .copied()
                .filter(|a| ratio(ar, *a) < 0.8)
                .collect();
            let n = pressure(point, 264.0);
            if !(wounded.len() >= 2
                || wounded.iter().any(|a| ratio(ar, *a) < 0.55)
                || n >= 2 && covered.len() >= 2)
            {
                continue;
            }
            let score: f64 = covered
                .iter()
                .map(|a| {
                    let cc = ar
                        .buff_types(*a, now)
                        .iter()
                        .any(|k| [30, 35, 36, 62, 66].contains(k));
                    (1.0 - ratio(ar, *a)) * 4.0 + f64::from(cc)
                })
                .sum::<f64>()
                + n as f64 * 0.35;
            let candidate = (score, -dist(pos, point), point);
            if best.as_ref().is_none_or(|old| {
                candidate
                    .0
                    .total_cmp(&old.0)
                    .then_with(|| candidate.1.total_cmp(&old.1))
                    .then_with(|| candidate.2 .0.total_cmp(&old.2 .0))
                    .then_with(|| candidate.2 .1.total_cmp(&old.2 .1))
                    .is_gt()
            }) {
                best = Some(candidate);
            }
        }
        if let Some((_, _, point)) = best {
            if !ar.a(id).kit.bot_has_active_field_at(ar, id, now) {
                let packets = perform(ar, id, 2, point, 0, now);
                if !packets.is_empty() {
                    return packets;
                }
            }
        }
        if let Some(target) = friends
            .iter()
            .copied()
            .filter(|a| {
                dist(pos, ar.a(*a).position_at(now)) <= 480.0
                    && !ar.has_buff(*a, 311201, now)
                    && (ratio(ar, *a) < 0.85 || pressure(ar.a(*a).position_at(now), 360.0) > 0)
            })
            .min_by(|a, b| {
                (ratio(ar, *a) - 0.12 * pressure(ar.a(*a).position_at(now), 240.0) as f64)
                    .total_cmp(
                        &(ratio(ar, *b) - 0.12 * pressure(ar.a(*b).position_at(now), 240.0) as f64),
                    )
                    .then_with(|| a.cmp(b))
            })
        {
            let packets = perform(ar, id, 1, ar.a(target).position_at(now), target, now);
            if !packets.is_empty() {
                return packets;
            }
        }
    }
    // bot_ai02: Athena's emergency rescue and ally shield selection use only
    // the shared delayed sightings, while ally health/buffs are live public state.
    if tank == 10000085 {
        let eligible: Vec<u32> = allies
            .iter()
            .copied()
            .filter(|a| {
                ar.has(*a)
                    && ar.a(*a).alive()
                    && dist(pos, ar.a(*a).position_at(now)) <= 480.0
                    && !ar.is_untargetable(*a)
            })
            .collect();
        let pressure = |p: P, radius: f64| -> usize {
            seen.iter()
                .filter(|s| !s.barrier && dist(p, s.pos) <= radius)
                .count()
        };
        if let Some(target) = eligible
            .iter()
            .copied()
            .filter(|a| {
                ratio(ar, *a) < 0.32
                    && !ar.has_buff(*a, 359301, now)
                    && pressure(ar.a(*a).position_at(now), 480.0) > 0
            })
            .min_by(|a, b| {
                ratio(ar, *a)
                    .partial_cmp(&ratio(ar, *b))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.cmp(b))
            })
        {
            let p = perform(ar, id, 2, ar.a(target).position_at(now), target, now);
            if !p.is_empty() {
                return p;
            }
        }
        if let Some(target) = eligible
            .into_iter()
            .filter(|a| {
                let health = ratio(ar, *a);
                let controlled = ar
                    .buff_types(*a, now)
                    .iter()
                    .any(|kind| [30, 35, 36, 62, 66].contains(kind));
                !ar.has_buff(*a, 359201, now)
                    && (controlled
                        || health < 0.72
                        || health < 0.9 && pressure(ar.a(*a).position_at(now), 360.0) > 0)
            })
            .min_by(|a, b| {
                let score = |a: u32| {
                    ratio(ar, a)
                        - if ar
                            .buff_types(a, now)
                            .iter()
                            .any(|kind| [30, 35, 36, 62, 66].contains(kind))
                        {
                            0.25
                        } else {
                            0.0
                        }
                };
                score(*a)
                    .partial_cmp(&score(*b))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.cmp(b))
            })
        {
            let p = perform(ar, id, 1, ar.a(target).position_at(now), target, now);
            if !p.is_empty() {
                return p;
            }
        }
    }
    if tank == 10000032 {
        let control = ar.blocked(id, "move", now) || ar.blocked(id, "attack", now);
        let mut recipients: Vec<(f64, u32)> = ar
            .actors
            .values()
            .filter(|a| {
                a.id != id && a.alive() && a.camp == ar.a(id).camp && !a.info.flag("map_object")
            })
            .map(|a| (dist(pos, a.position_at(now)), a.id))
            .collect();
        recipients.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });
        if control
            || ratio(ar, id) <= 0.78
            || recipients
                .iter()
                .take(2)
                .any(|(_, a)| ratio(ar, *a) <= 0.78)
        {
            let p = perform(ar, id, 1, pos, id, now);
            if !p.is_empty() {
                return p;
            }
        }
    }
    if tank == 10000063
        && ratio(ar, id) < 0.55
        && !ar.has_buff(id, 338302, now)
        && !ar.a(id).kit.bot_is_rolling(ar, id)
    {
        let p = perform(ar, id, 2, pos, id, now);
        if !p.is_empty() {
            return p;
        }
    }
    if tank == 10000029 {
        let k = ar.a(id).kit;
        let eligible: Vec<u32> = allies
            .iter()
            .copied()
            .filter(|a| {
                ar.has(*a)
                    && ar.a(*a).alive()
                    && dist(pos, ar.a(*a).position_at(now)) <= 480.0
                    && !ar.is_untargetable(*a)
            })
            .collect();
        let wounded: Vec<u32> = eligible
            .iter()
            .copied()
            .filter(|a| ratio(ar, *a) < 0.78)
            .collect();
        let group_wounded = wounded
            .iter()
            .filter(|a| dist(pos, ar.a(**a).position_at(now)) <= 300.0)
            .count();
        if !k.bot_has_aura(ar, id)
            && (group_wounded >= 2 || wounded.iter().any(|a| ratio(ar, *a) < 0.4))
        {
            let packets = perform(ar, id, 2, pos, id, now);
            if !packets.is_empty() {
                return packets;
            }
        }
        if let Some(target) = wounded.into_iter().min_by(|a, b| {
            ratio(ar, *a)
                .partial_cmp(&ratio(ar, *b))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| (ar.a(*b).max_hp - ar.a(*b).hp).cmp(&(ar.a(*a).max_hp - ar.a(*a).hp)))
                .then_with(|| a.cmp(b))
        }) {
            return perform(ar, id, 1, ar.a(target).position_at(now), target, now);
        }
    }
    // bot_ai10: Kaneki defensive Space shield (350301).
    if tank == 10000076 {
        let hp = ratio(ar, id);
        let close = seen
            .iter()
            .filter(|s| !s.barrier && dist(pos, s.pos) <= 400.0)
            .count();
        let shot = incoming_threat(ar, id, now);
        if !ar.has_buff(id, 350301, now)
            && (hp < 0.65 || (ar.blocked(id, "attack", now) && (close > 0 || shot)))
        {
            let p = perform(ar, id, 2, pos, id, now);
            if !p.is_empty() {
                return p;
            }
        }
    }
    // bot_ai11: Songoku (10000042) & Ichigo (10000064) support choices.
    if matches!(tank, 10000042 | 10000064) && !ar.a(id).kit.bot_is_busy(ar, id, now) {
        let hp = ratio(ar, id);
        let near_600 = seen
            .iter()
            .filter(|s| !s.barrier && dist(pos, s.pos) <= 600.0)
            .count();
        if tank == 10000064
            && !ar.has_buff(id, 339308, now)
            && (ar.blocked(id, "attack", now) || (ar.a(id).mp < 70 && near_600 > 0))
        {
            return perform(ar, id, 2, pos, id, now);
        }
        if (recovering || hp < 0.3) && near_600 > 0 {
            if let Some((slot, pt, tid)) = ai11_ally_escape(ar, id, allies, seen, now) {
                let p = perform(ar, id, slot, pt, tid, now);
                if !p.is_empty() {
                    return p;
                }
            }
        }
        if tank == 10000042 && !ar.a(id).kit.bot_form_active(ar, id, now) {
            let close: Vec<&Obs> = seen
                .iter()
                .filter(|s| s.ai09_tank && dist(pos, s.pos) <= 432.0)
                .collect();
            let close_170 = close
                .iter()
                .filter(|s| !s.barrier && dist(pos, s.pos) <= 170.0)
                .count();
            if close.len() >= 2 || (!close.is_empty() && (hp < 0.55 || close_170 > 0)) {
                let p = perform(ar, id, 2, pos, id, now);
                if !p.is_empty() {
                    return p;
                }
            }
        }
    }
    // bot_ai12: Angel (10000061) & Hades (10000092) support choices.
    if matches!(tank, 10000061 | 10000092) && !ar.a(id).kit.bot_is_busy(ar, id, now) {
        let hp = ratio(ar, id);
        if tank == 10000061 {
            if !ar.a(id).kit.bot_fallen_form(ar, id) {
                let wounded = allies
                    .iter()
                    .any(|&a| dist(pos, ar.a(a).position_at(now)) <= 240.0 && ratio(ar, a) < 0.6);
                let near_480 = seen
                    .iter()
                    .filter(|s| !s.barrier && dist(pos, s.pos) <= 480.0)
                    .count();
                let near_360 = seen
                    .iter()
                    .filter(|s| !s.barrier && dist(pos, s.pos) <= 360.0)
                    .count();
                if (wounded && near_480 > 0) || (hp < 0.45 && near_360 > 0) {
                    let p = perform(ar, id, 2, pos, id, now);
                    if !p.is_empty() {
                        return p;
                    }
                }
                if hp < 0.85
                    || allies.iter().any(|&a| {
                        ratio(ar, a) < 0.8 && dist(pos, ar.a(a).position_at(now)) <= 336.0
                    })
                {
                    let p = perform(ar, id, 1, pos, id, now);
                    if !p.is_empty() {
                        return p;
                    }
                }
            } else if (recovering || hp < 0.45) && !seen.is_empty() {
                if let Some(target) = seen
                    .iter()
                    .min_by(|a, b| dist(pos, a.pos).total_cmp(&dist(pos, b.pos)))
                {
                    if let Some(point) = mobility(
                        ar, id, target, seen, target.pos, true, now, 360.0, true, false,
                    ) {
                        let p = perform(ar, id, 10, point, target.id, now);
                        if !p.is_empty() {
                            return p;
                        }
                    }
                }
            }
        } else if ar.a(id).kit.bot_in_melee_form(ar, id) && (recovering || hp < 0.28) {
            let p = perform(ar, id, 10, pos, id, now);
            if !p.is_empty() {
                return p;
            }
        }
    }
    // bot_ai13: Superman (10000053) & Natsu (10000090) support choices.
    if matches!(tank, 10000053 | 10000090) && !ar.a(id).kit.bot_is_busy(ar, id, now) {
        if tank == 10000090 && !ar.a(id).kit.bot_has_aura(ar, id) && ratio(ar, id) < 0.5 {
            let p = perform(ar, id, 2, pos, id, now);
            if !p.is_empty() {
                return p;
            }
        }
        if recovering && !seen.is_empty() {
            if let Some(target) = seen
                .iter()
                .min_by(|a, b| dist(pos, a.pos).total_cmp(&dist(pos, b.pos)))
            {
                let (slot, length) = if tank == 10000053 {
                    (1u8, 480.0)
                } else {
                    (10u8, 336.0)
                };
                if let Some(point) = mobility(
                    ar, id, target, seen, target.pos, true, now, length, false, false,
                ) {
                    let p = perform(ar, id, slot, point, target.id, now);
                    if !p.is_empty() {
                        return p;
                    }
                }
            }
        }
    }
    // bot_ai15: Erlang (10000087) support choices.
    if tank == 10000087
        && recovering
        && !ar.a(id).kit.bot_is_busy(ar, id, now)
        && now >= ar.a(id).forced_until
    {
        if let Some(end) = erlang_dog_landing(ar, id, seen, now, None, true) {
            let p = perform(ar, id, 1, end, id, now);
            if !p.is_empty() {
                return p;
            }
        }
        let goal = ar.bots.brains.get(&id).and_then(|b| b.goal).unwrap_or(pos);
        if ar.a(id).kit.bot_erlang_dog(ar, id).is_none()
            && !seen.is_empty()
            && dist(pos, goal) >= 144.0
        {
            let p = perform(ar, id, 1, goal, id, now);
            if !p.is_empty() {
                return p;
            }
        }
    }
    // bot_ai20: TimeGoddess (10000113) support choices.
    if tank == 10000113 {
        let friends: Vec<u32> = allies
            .iter()
            .copied()
            .filter(|&a| {
                ar.has(a)
                    && ar.a(a).alive()
                    && !ar.in_stasis(a)
                    && !ar.a(a).info.npc()
                    && dist(pos, ar.a(a).position_at(now)) <= 480.0
                    && super::kits::timegoddess::clear_line(ar, pos, ar.a(a).position_at(now), now)
            })
            .collect();
        let threatened: Vec<u32> = friends
            .iter()
            .copied()
            .filter(|&a| {
                let ap = ar.a(a).position_at(now);
                let near_480 = seen
                    .iter()
                    .filter(|s| !s.barrier && dist(ap, s.pos) <= 480.0)
                    .count();
                (near_480 > 0 || (a == id && incoming_threat(ar, id, now)))
                    && !ar.has_buff(a, 389301, now)
            })
            .collect();
        if !threatened.is_empty()
            && (recovering || threatened.iter().any(|&a| ratio(ar, a) < 0.65) || seen.len() >= 2)
        {
            if let Some(&target) = threatened
                .iter()
                .min_by(|a, b| ratio(ar, **a).total_cmp(&ratio(ar, **b)))
            {
                let p = perform(ar, id, 2, ar.a(target).position_at(now), target, now);
                if !p.is_empty() {
                    return p;
                }
            }
        }
        let wounded: Vec<u32> = friends
            .iter()
            .copied()
            .filter(|&a| ratio(ar, a) < 0.8)
            .collect();
        if !wounded.is_empty() {
            if let Some(&target) = wounded
                .iter()
                .min_by(|a, b| ratio(ar, **a).total_cmp(&ratio(ar, **b)))
            {
                let point = ar.a(target).position_at(now);
                let camp = ar.a(id).camp;
                let covered = ar.actors.values().any(|a| {
                    a.alive()
                        && a.info.int("npc_template") == 389401
                        && a.camp == camp
                        && dist(a.position_at(now), point) <= 240.0
                });
                if !covered || ratio(ar, target) < 0.4 || wounded.len() >= 3 {
                    let p = perform(ar, id, 10, point, target, now);
                    if !p.is_empty() {
                        return p;
                    }
                }
            }
        }
        if ar.a(id).mp >= 20 {
            let healable: Vec<u32> = allies
                .iter()
                .copied()
                .filter(|&a| {
                    a != id
                        && ar.has(a)
                        && ar.a(a).alive()
                        && !ar.in_stasis(a)
                        && !ar.a(a).info.npc()
                        && ratio(ar, a) < 0.8
                        && {
                            let d = dist(pos, ar.a(a).position_at(now));
                            d > 24.0 && d <= 720.0
                        }
                })
                .collect();
            if let Some(&target) = healable
                .iter()
                .min_by(|a, b| ratio(ar, **a).total_cmp(&ratio(ar, **b)))
            {
                let p = perform(ar, id, 0, ar.a(target).position_at(now), target, now);
                if !p.is_empty() {
                    return p;
                }
            }
        }
    }
    vec![]
}

fn safe_endpoint_ai11(ar: &Arena, id: u32, seen: &[Obs], end: P, now: i64) -> bool {
    let pos = ar.a(id).position_at(now);
    let camp = ar.a(id).camp;
    let friends = ar
        .actors
        .values()
        .filter(|a| {
            a.alive() && a.camp == camp && !a.info.npc() && dist(end, a.position_at(now)) <= 480.0
        })
        .count();
    let threats = seen
        .iter()
        .filter(|s| !s.barrier && dist(end, s.pos) <= 360.0)
        .count();
    mobility_goal_ok(ar, id, pos, end) && threats <= friends + 1
}

fn ai11_ally_escape(
    ar: &Arena,
    id: u32,
    allies: &[u32],
    seen: &[Obs],
    now: i64,
) -> Option<(u8, P, u32)> {
    let pos = ar.a(id).position_at(now);
    let goal = ar.bots.brains.get(&id).and_then(|b| b.goal).unwrap_or(pos);
    let mut best: Option<(f64, u32, P)> = None;
    for &ally in allies {
        if ally == id || !ar.has(ally) || !ar.a(ally).alive() || ar.is_untargetable(ally) {
            continue;
        }
        let point = ar.a(ally).position_at(now);
        if dist(pos, point) > 432.0 {
            continue;
        }
        let end = ar.blink_destination(id, pos, point);
        if dist(end, goal) > dist(pos, goal) - 72.0 {
            continue;
        }
        if !seen.is_empty() {
            let min_end = seen
                .iter()
                .map(|s| dist(end, s.pos))
                .fold(f64::INFINITY, f64::min);
            let min_pos = seen
                .iter()
                .map(|s| dist(pos, s.pos))
                .fold(f64::INFINITY, f64::min);
            if min_end < min_pos + 72.0 {
                continue;
            }
        }
        if safe_endpoint_ai11(ar, id, seen, end, now) {
            let cand = (dist(end, goal), ally, point);
            if best.map_or(true, |b| cand.0 < b.0 || (cand.0 == b.0 && cand.1 < b.1)) {
                best = Some(cand);
            }
        }
    }
    best.map(|(_, ident, point)| (1, point, ident))
}

fn apoc_burst_pending(ar: &Arena, id: u32) -> bool {
    let gen = ar.a(id).generation as u64;
    ar.pending.iter().any(|e| {
        matches!(
            &e.ev,
            Ev::Actor(owner, Kind::Custom(name, data))
                if *owner == id
                    && name == "apoc_burst"
                    && data.get("generation").and_then(|v| v.as_u64()) == Some(gen)
        )
    })
}

fn erlang_dog_landing(
    ar: &Arena,
    id: u32,
    seen: &[Obs],
    now: i64,
    target: Option<&Obs>,
    retreat: bool,
) -> Option<P> {
    let (start, dog_end, begin, finish) = ar.a(id).kit.bot_erlang_dog(ar, id)?;
    if !ar.has_buff(id, 361201, now) || now + 50 >= finish {
        return None;
    }
    let frac = (now + 50 - begin) as f64 / (finish - begin).max(1) as f64;
    let point = point_at(start, dog_end, frac);
    let pos = ar.a(id).position_at(now);
    let end = ar.blink_destination(id, pos, point);
    if dist(pos, end) < 72.0 || !safe_endpoint_ai11(ar, id, seen, end, now) {
        return None;
    }
    if retreat {
        let goal = ar.bots.brains.get(&id).and_then(|b| b.goal).unwrap_or(pos);
        if dist(end, goal) > dist(pos, goal) - 72.0 {
            return None;
        }
        if !seen.is_empty() {
            let min_end = seen
                .iter()
                .map(|s| dist(end, s.pos))
                .fold(f64::INFINITY, f64::min);
            let min_pos = seen
                .iter()
                .map(|s| dist(pos, s.pos))
                .fold(f64::INFINITY, f64::min);
            if min_end < min_pos + 72.0 {
                return None;
            }
        }
    } else {
        let tgt = target?;
        if ratio(ar, id) < 0.4
            || dist(end, tgt.pos) > 192.0
            || dist(end, tgt.pos) > dist(pos, tgt.pos) - 60.0
        {
            return None;
        }
    }
    Some(end)
}

fn last_stand_slots(tank: i64) -> &'static [u8] {
    match tank {
        10000029 => &[1, 2, 10],
        10000032 | 10000063 => &[1, 2],
        10000039 => &[1, 10],
        10000043 => &[1, 2],
        10000047 => &[2, 10],
        10000037 | 10000085 => &[1, 2],
        10000034 | 10000036 | 10000066 => &[2, 10],
        10000046 => &[1, 2],
        10000056 => &[10, 1],
        10000031 | 10000065 => &[10, 2],
        10000045 => &[2, 1],
        10000030 | 10000071 | 10000076 => &[2, 10],
        10000042 => &[1, 2],
        10000062 => &[1, 10],
        10000064 => &[2, 10],
        10000061 => &[1, 2],
        10000092 => &[1, 2],
        10000049 => &[1, 2, 10],
        10000053 => &[1, 2],
        10000090 => &[2, 10],
        10000075 => &[1, 2],
        10000081 => &[10, 2],
        10000072 | 10000087 => &[10, 2],
        10000097 => &[2, 1, 10],
        10000113 => &[2, 10, 1],
        10000106 => &[2, 1],
        10000086 => &[2, 10],
        10000088 => &[10, 1],
        10000110 => &[2, 10],
        _ => &[],
    }
}

/// `useful_last_stand`.
fn useful_last_stand(ar: &Arena, id: u32, allies: &[u32], tanks: &[&Obs], now: i64) -> bool {
    let pos = ar.a(id).position_at(now);
    let close: Vec<&&Obs> = tanks.iter().filter(|s| dist(pos, s.pos) <= 360.0).collect();
    let support = allies
        .iter()
        .filter(|a| **a != id && dist(pos, ar.a(**a).position_at(now)) <= 450.0)
        .count();
    if close.is_empty() || support == 0 || close.len() > support + 1 {
        return false;
    }
    if close.iter().any(|s| s.hp < 0.25) {
        return true;
    }
    last_stand_slots(ar.a(id).info.tank_id).iter().any(|s| {
        ar.a(id).cooldowns.get(s).map_or(false, |c| *c <= now) && !ar.skill_sealed(id, *s, now)
    })
}

/// `seek_repair` (repair boxes come from `map_objects`, not ported: always False after bookkeeping).
fn seek_repair(ar: &mut Arena, id: u32, seen: &[Obs], now: i64) -> bool {
    use super::map_objects::{repair_contact, MapObjectState};
    if now < ar.a(id).info.int("_repair_ready_at") || ar.has_buff(id, 10, now) {
        return false;
    }
    nav(ar);
    let pos = ar.a(id).position_at(now);
    if now >= ar.bots.brains[&id].repair_check_at {
        ar.bots.brains.get_mut(&id).unwrap().repair_check_at = now + 1000;
        let threats: Vec<P> = seen
            .iter()
            .filter(|s| !s.objective)
            .map(|s| s.pos)
            .collect();
        let camp = ar.a(id).camp;
        let friends: Vec<P> = ar
            .actors
            .values()
            .filter(|a| a.id != id && a.camp == camp && a.alive() && !a.info.npc())
            .map(|a| a.position_at(now))
            .collect();
        let boxes: Vec<u32> = ar
            .actors
            .values()
            .filter(|b| {
                b.alive()
                    && b.info.flag("map_object")
                    && b.state
                        .downcast_ref::<MapObjectState>()
                        .map_or(false, |st| st.repair_box)
                    && (b.camp == 0 || b.camp == camp)
            })
            .map(|b| b.id)
            .collect();
        let mut options: Vec<(f64, u32, P)> = Vec::new();
        for bx in boxes {
            let busy = ar.a(bx).st::<MapObjectState>().repair_target.is_some();
            let queued = ar.bots.brains.iter().any(|(i, b)| {
                *i < id
                    && b.repair_box == Some(bx)
                    && ar.has(*i)
                    && ar.a(*i).alive()
                    && ar.a(*i).camp == camp
                    && b.repair_check_at > now
            });
            let waiting = busy || queued;
            let Some((left, top, right, bottom)) = ar.a(bx).map_rect else {
                continue;
            };
            let (cx, cy) = ar.a(bx).position;
            let gap = if waiting { 144.0 } else { 36.0 };
            for candidate in [
                (left - gap, cy),
                (right + gap, cy),
                (cx, top - gap),
                (cx, bottom + gap),
            ] {
                let point = {
                    let mut n = ar.bots.navigation.take().unwrap();
                    let r = n.nearest(&ar.geometry, candidate);
                    ar.bots.navigation = Some(n);
                    r
                };
                let Some(point) = point.map(|c| (c.0 as f64, c.1 as f64)) else {
                    continue;
                };
                if !waiting && !repair_contact(ar, bx, point, now) {
                    continue;
                }
                if friends.iter().any(|f| dist(point, *f) < 64.0) {
                    continue;
                }
                let danger: f64 = threats
                    .iter()
                    .map(|t| (400.0 - dist(point, *t)).max(0.0) * 3.0)
                    .sum();
                options.push((
                    dist(pos, point) + danger + if waiting { 120.0 } else { 0.0 },
                    bx,
                    point,
                ));
            }
        }
        options.sort_by(|a, b| a.partial_cmp(b).unwrap());
        {
            let b = ar.bots.brains.get_mut(&id).unwrap();
            b.repair_goal = None;
            b.repair_box = None;
        }
        if !options.is_empty() {
            let mut n = ar.bots.navigation.take().unwrap();
            let reachable = n
                .nearest(&ar.geometry, pos)
                .map(|s| n.reachable(&ar.geometry, s));
            ar.bots.navigation = Some(n);
            if let Some(reach) = reachable {
                for (_, ident, point) in options {
                    if reach.contains(&(point.0 as i64, point.1 as i64)) {
                        let b = ar.bots.brains.get_mut(&id).unwrap();
                        b.repair_box = Some(ident);
                        b.repair_goal = Some(point);
                        b.repair_threats = threats.clone();
                        b.repath_at = 0;
                        break;
                    }
                }
            }
        }
    }
    let b = ar.bots.brains.get_mut(&id).unwrap();
    match b.repair_goal {
        Some(g) => {
            b.goal = Some(g);
            true
        }
        None => false,
    }
}

/// `advance_goal`.
fn advance_goal(ar: &mut Arena, id: u32, now: i64) -> P {
    let camp = ar.a(id).camp;
    let start = ar.geometry.spawn(camp, 0, false);
    let end = ar.geometry.spawn(3 - camp, 0, false);
    let stage = ar.bots.brains[&id].advance_stage;
    let (x, y) = point_at(start, end, [0.5, 0.7][stage]);
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let length = dx.hypot(dy).max(1.0);
    let lane = ((id % 3) as f64 - 1.0) * 96.0;
    let goal = ar
        .geometry
        .clamp_tank_position((x - dy / length * lane, y + dx / length * lane));
    if dist(ar.a(id).position_at(now), goal) < 120.0 {
        ar.bots.brains.get_mut(&id).unwrap().advance_stage = 1 - stage;
    }
    goal
}

/// Legacy `bot_ai01..20.desired_range` for already ported tanks whose policy
/// is fixed. State-dependent values belong in the corresponding Kit hook.
pub fn desired_range(ar: &Arena, id: u32, tank: i64, now: i64) -> f64 {
    let reach = ar.a(id).stat_i("nFireRange") as f64;
    match tank {
        10000029 => 340.0_f64.min(reach - 36.0),
        10000037 | 10000085 => 420.0_f64.min(reach - 36.0),
        10000032 | 10000063 => 420.0_f64.min(reach - 36.0),
        10000039 | 10000043 | 10000047 => 410.0_f64.min(reach - 36.0),
        10000034 => 140.0,
        10000036 => 135.0,
        10000046 => 250.0,
        10000066 => 180.0,
        10000045 => 250.0,
        10000086 => 350.0,
        10000106 => 420.0,
        10000088 => 500.0,
        10000110 => 140.0,
        10000030 => 240.0,
        10000071 => 330.0,
        10000075 => {
            if ar.has_buff(id, 349204, now) {
                130.0
            } else {
                200.0
            }
        }
        10000081 => 430.0,
        10000076 => 300.0,
        10000062 => 330.0,
        10000042 => 280.0_f64.min(reach - 36.0),
        10000064 => 300.0_f64.min(basic_range(ar, id, now) - 36.0),
        10000092 => 330.0,
        10000061 => 300.0,
        10000049 => 410.0_f64.min(reach - 36.0),
        10000053 => 170.0_f64.min(reach - 36.0),
        10000090 => 300.0,
        10000072 => 400.0,
        10000087 => 145.0,
        10000097 => 400.0,
        10000113 => 500.0,
        10000056 => 125.0,
        10000031 => 340.0,
        _ => 420.0,
    }
}

/// Mode-specific objective goal for PvP maps (Occupy, Base, Escort, Cow, Totem, Lightning, Death, Maya).
/// Returns `None` on pure PK maps like map 4 so `run_bot_diff.sh 4` stays byte-identical.
fn mode_objective(
    ar: &mut Arena,
    id: u32,
    camp: u8,
    _pos: P,
    nearby: &[Obs],
    tanks: &[Obs],
    recovering: bool,
    now: i64,
) -> Option<(String, P)> {
    let gid = ar.geometry.id;
    // 6. Death maps (30, 40): exact `death_mode.survival_goal` (runs even while recovering!)
    if matches!(gid, 30 | 40) {
        let angle = (id % 5) as f64 * std::f64::consts::TAU / 5.0;
        let radius = 130.0;
        let c = super::modes::death::DeathState::center(gid);
        let point = (
            pyround(c.0 + radius * angle.cos()) as f64,
            pyround(c.1 + radius * angle.sin()) as f64,
        );
        let chosen = if ar.geometry.can_walk_to(point) {
            point
        } else {
            c
        };
        return Some(("survive".into(), chosen));
    }
    if recovering {
        return None;
    }
    // 1. Base maps (12, 14, 50, 169): exact `base_mode.goal`
    if matches!(gid, 12 | 14 | 50 | 169) {
        return super::modes::base::goal(ar, id, nearby, now);
    }
    // 2. Occupy maps (7, 9, 10, 37, 170): exact `occupy_rules.goal`
    if matches!(gid, 7 | 9 | 10 | 37 | 170) {
        return super::modes::occupy::goal(ar, id, tanks, now);
    }
    // 3. Escort map (70): exact `escort_mode.goal`
    if gid == 70 {
        return super::modes::escort::goal(ar, id, nearby, now);
    }
    // 4. Cow / Mine Cart maps (20, 36): exact `cow_objectives.goal`
    if matches!(gid, 20 | 36) {
        return super::modes::map_mechanics::cow_goal(ar, id, tanks, now);
    }
    // 5. Lightning map (21): exact `lightning_map.goal` (only when no enemy tanks nearby)
    if gid == 21 && tanks.is_empty() {
        return super::modes::map_mechanics::lightning_goal(ar, id, now);
    }
    // 5b. Totem map (18): only when no enemy tanks nearby
    if gid == 18 && tanks.is_empty() {
        let enemy_totem = ar
            .actors
            .values()
            .find(|a| a.alive() && a.info.flag("totem") && a.camp != camp)
            .map(|a| a.spawn);
        if let Some(p) = enemy_totem {
            return Some(("totem".into(), p));
        }
    }
    // 5c. Maya map (1): exact `maya_map.goal` (only when no enemy tanks nearby)
    if gid == 1 && tanks.is_empty() {
        return super::modes::map_mechanics::maya_goal(ar, id, nearby, now);
    }
    None
}

/// Simple lane-advance & basic-shot AI for special NPCs (`robo`, `base_robot`, `mascot`, `map_spider`).
/// Exact port of `bot_ai.py::decide_robo(arena, actor, brain, seen, now)`.
fn decide_special_npc(ar: &mut Arena, id: u32, seen: &[Obs], now: i64) -> Packets {
    let pos = ar.a(id).position_at(now);
    let is_mascot = ar.a(id).info.flag("mascot");
    let is_base_robot = ar.a(id).info.flag("base_robot");
    let is_spider = ar.a(id).info.flag("map_spider");
    let aggro_range = if is_base_robot { 650.0 } else { 600.0 };
    let targets: Vec<&Obs> = seen
        .iter()
        .filter(|s| {
            !is_mascot
                && dist(pos, s.pos) <= aggro_range
                && (!is_spider || ar.actors.get(&s.id).map_or(false, |t| !t.info.npc()))
        })
        .collect();
    if let Some(target) = targets.into_iter().min_by(|a, b| {
        dist(pos, a.pos)
            .partial_cmp(&dist(pos, b.pos))
            .unwrap_or(std::cmp::Ordering::Equal)
    }) {
        let reach = ar.a(id).stat_i("nFireRange") as f64;
        let goal = if is_base_robot || dist(pos, target.pos) <= reach - 60.0 {
            pos
        } else {
            target.pos
        };
        ar.bots.brains.get_mut(&id).unwrap().goal = Some(goal);
        if dist(pos, target.pos) <= reach {
            let dest = aim(ar, id, target, now);
            return perform(ar, id, 0, dest, target.id, now);
        }
        return vec![];
    }

    // Initialize / reset patrol route on first tick or respawn generation change
    let gen = ar.a(id).generation;
    let init_point = ar.a(id).info.int("point");
    {
        let br = ar.bots.brains.get_mut(&id).unwrap();
        if br.route_point.is_none() || br.route_gen != gen {
            br.route_point = Some(init_point);
            br.route_previous = None;
            br.route_queue.clear();
            br.route_gen = gen;
        }
    }

    let need_next = ar.bots.brains.get(&id).unwrap().route_queue.is_empty();
    if need_next {
        let (cur_pt, prev_pt) = {
            let br = ar.bots.brains.get(&id).unwrap();
            (br.route_point.unwrap_or(init_point), br.route_previous)
        };
        let route_val: Option<serde_json::Value> = if is_base_robot {
            let widx = ar.a(id).info.int("wave_index") as usize;
            ar.geometry
                .data
                .get("base_waves")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.get(widx))
                .cloned()
        } else {
            let logic = ar.a(id).info.extra.get("logic").cloned();
            let paths = ar.a(id).info.extra.get("paths").cloned();
            match (logic, paths) {
                (Some(l), Some(p)) => Some(serde_json::json!({ "logic": l, "paths": p })),
                _ => None,
            }
        };
        let next_opts: Vec<i64> = route_val
            .as_ref()
            .and_then(|rv| rv.get("logic")?.as_array())
            .and_then(|nodes| {
                nodes
                    .iter()
                    .find(|n| n.get("id").and_then(|v| v.as_i64()) == Some(cur_pt))
            })
            .and_then(|node| node.get("next")?.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_i64()).collect())
            .unwrap_or_default();
        if next_opts.is_empty() {
            ar.bots.brains.get_mut(&id).unwrap().goal = Some(pos);
            return vec![];
        }
        let filtered: Vec<i64> = next_opts
            .iter()
            .copied()
            .filter(|&i| Some(i) != prev_pt)
            .collect();
        let options = if filtered.is_empty() {
            next_opts
        } else {
            filtered
        };
        let end = ar.rng.choice(&options);
        let points: Vec<P> = route_val
            .as_ref()
            .and_then(|rv| rv.get("paths")?.as_array())
            .and_then(|edges| {
                edges.iter().find(|e| {
                    let Some(ends) = e.get("ends").and_then(|v| v.as_array()) else {
                        return false;
                    };
                    let a = ends.first().and_then(|v| v.as_i64());
                    let b = ends.get(1).and_then(|v| v.as_i64());
                    (a == Some(cur_pt) && b == Some(end)) || (a == Some(end) && b == Some(cur_pt))
                })
            })
            .map(|edge| {
                let first_end = edge
                    .get("ends")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_i64());
                let mut pts: Vec<P> = edge
                    .get("points")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|p| {
                                let a = p.as_array()?;
                                Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if first_end != Some(cur_pt) {
                    pts.reverse();
                }
                pts
            })
            .unwrap_or_default();
        let br = ar.bots.brains.get_mut(&id).unwrap();
        br.route_queue = points;
        br.route_previous = Some(cur_pt);
        br.route_point = Some(end);
    }

    let br = ar.bots.brains.get_mut(&id).unwrap();
    while !br.route_queue.is_empty() && dist(pos, br.route_queue[0]) < 24.0 {
        br.route_queue.remove(0);
    }
    if let Some(&wp) = br.route_queue.first() {
        br.goal = Some(wp);
    }
    vec![]
}

/// `decide(arena, actor, brain, seen, now)`.
fn decide(ar: &mut Arena, id: u32, seen: &[Obs], now: i64) -> Packets {
    let pos = ar.a(id).position_at(now);
    let nearby: Vec<Obs> = seen
        .iter()
        .filter(|s| dist(pos, s.pos) < 960.0)
        .cloned()
        .collect();
    if special_npc(ar, id) {
        return decide_special_npc(ar, id, &nearby, now);
    }
    let camp = ar.a(id).camp;
    let allies: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| {
            a.alive() && a.camp == camp && !a.info.npc() && dist(pos, a.position_at(now)) < 600.0
        })
        .map(|a| a.id)
        .collect();
    let tanks: Vec<&Obs> = nearby.iter().filter(|s| !s.objective).collect();
    let r = ratio(ar, id);
    let commit = r < 0.4 && useful_last_stand(ar, id, &allies, &tanks, now);
    // bot_ai10/11/16/17/19 can_recover: transformations and pending native
    // casts that replace the repair-box recovery window.
    let can_recover = ar.a(id).kit.bot_can_recover(ar, id, now);
    let recovering = can_recover && r < 0.4 && !commit && seek_repair(ar, id, &nearby, now);
    let gid = ar.geometry.id;
    let tanks_owned: Vec<Obs> = tanks.iter().map(|t| (*t).clone()).collect();
    let mut objective: Option<(String, P)> =
        mode_objective(ar, id, camp, pos, &nearby, &tanks_owned, recovering, now);
    if objective.is_none() && (gid == 34 || gid == 35) && !recovering && tanks.is_empty() {
        objective = Some(("clear_path".into(), advance_goal(ar, id, now)));
    }
    ar.bots.brains.get_mut(&id).unwrap().objective = objective.as_ref().map(|o| o.0.clone());
    if !recovering {
        let b = ar.bots.brains.get_mut(&id).unwrap();
        b.repair_box = None;
        b.repair_goal = None;
        b.repair_threats.clear();
    }
    // bot_obstacles.selected + barrier filter (bot_ai.decide).
    let no_tanks = tanks.is_empty();
    let blocker = {
        let b = ar.bots.brains.get_mut(&id).unwrap();
        obstacles::selected(
            &mut b.route_blocker,
            &nearby,
            objective.as_ref().map(|o| o.1),
            Some(pos),
        )
        .map(|o| (o.id, o.generation))
    };
    let base_map = [12, 14, 50, 169].contains(&gid);
    let nearby: Vec<Obs> = nearby
        .into_iter()
        .filter(|s| {
            !s.barrier
                || ((no_tanks || base_map)
                    && !recovering
                    && (Some((s.id, s.generation)) == blocker
                        || ([12, 14, 21, 34, 35, 50, 70, 169].contains(&gid)
                            && objective.as_ref().map_or(false, |o| {
                                s.turret_rect.map_or(false, |r| {
                                    super::geometry::rect_contact(pos, o.1, [&r], 0.0).is_some()
                                })
                            }))))
        })
        .collect();
    let tanks: Vec<Obs> = nearby.iter().filter(|s| !s.objective).cloned().collect();
    if nearby.is_empty() {
        ar.bots.brains.get_mut(&id).unwrap().target = None;
        if !recovering {
            let g = match &objective {
                Some(o) => o.1,
                None => advance_goal(ar, id, now),
            };
            ar.bots.brains.get_mut(&id).unwrap().goal = Some(g);
        }
        return support(ar, id, &allies, &nearby, now);
    }
    let focus: Vec<Option<u32>> = ar
        .bots
        .brains
        .iter()
        .filter(|(i, _)| **i != id && ar.actors.get(*i).map_or(false, |a| a.camp == camp))
        .map(|(_, b)| b.target)
        .collect();
    let candidates: Vec<Obs> = if gid == 70 && !recovering {
        let c = super::modes::escort::targets(ar, id, &nearby, &tanks, objective.as_ref(), now);
        if c.is_empty() {
            let g = objective
                .as_ref()
                .map(|o| o.1)
                .unwrap_or_else(|| advance_goal(ar, id, now));
            let b = ar.bots.brains.get_mut(&id).unwrap();
            b.target = None;
            b.goal = Some(g);
            return support(ar, id, &allies, &nearby, now);
        }
        c
    } else if matches!(gid, 12 | 14 | 50 | 169) && !recovering {
        let c =
            super::modes::base::targets(ar, id, &nearby, &tanks, &allies, objective.as_ref(), now);
        if c.is_empty() {
            let g = objective
                .as_ref()
                .map(|o| o.1)
                .unwrap_or_else(|| advance_goal(ar, id, now));
            let b = ar.bots.brains.get_mut(&id).unwrap();
            b.target = None;
            b.goal = Some(g);
            return support(ar, id, &allies, &nearby, now);
        }
        c
    } else if tanks.is_empty() {
        nearby.clone()
    } else {
        tanks.clone()
    };
    let score = |s: &Obs| {
        dist(pos, s.pos) + s.hp * 180.0
            - 40.0 * focus.iter().filter(|t| **t == Some(s.id)).count() as f64
            + objective.as_ref().map_or(0.0, |o| dist(o.1, s.pos) * 0.4)
    };
    let mut target = candidates[0].clone();
    let mut best = score(&target);
    for c in &candidates[1..] {
        let v = score(c);
        if v < best {
            best = v;
            target = c.clone();
        }
    }
    ar.bots.brains.get_mut(&id).unwrap().target = Some(target.id);
    let distance = dist(pos, target.pos);
    let dest = aim(ar, id, &target, now);
    let exclude: Vec<Rect> = target.turret_rect.into_iter().collect();
    let blocked = ar
        .geometry
        .wall_contact(pos, target.pos, 0.0, &exclude, false)
        .is_some();
    let base = [12, 14, 50, 169].contains(&gid);
    let outnumbered = tanks
        .iter()
        .filter(|s| !base || dist(pos, s.pos) < 480.0)
        .count()
        > allies.len() + 1;
    let retreat = recovering || (!commit && (r < 0.28 || (outnumbered && r < 0.55)));
    let tank = ar.a(id).info.tank_id;
    let desired = ar
        .a(id)
        .kit
        .bot_desired_range(ar, id, now)
        .unwrap_or_else(|| desired_range(ar, id, tank, now));
    let goal = if recovering {
        None
    } else if retreat {
        let si = ar.a(id).info.spawn_index;
        Some(if matches!(gid, 30 | 40) {
            objective.as_ref().map(|o| o.1).unwrap_or(pos)
        } else {
            ar.geometry.spawn(camp, si, true)
        })
    } else if target.barrier || ([12, 14, 50, 169].contains(&gid) && target.structure) {
        let reach = ar.a(id).kit.bot_basic_range(ar, id, now);
        let fp = if ar.has(target.id) {
            firing_position(ar, id, target.id, now, reach)
        } else {
            None
        };
        Some(fp.unwrap_or_else(|| objective.as_ref().map(|o| o.1).unwrap_or(target.pos)))
    } else if let Some(o) = objective
        .as_ref()
        .filter(|o| matches!(o.0.as_str(), "bomb_escort" | "bomb_intercept" | "flag_hold"))
    {
        Some(o.1)
    } else if let Some(o) = objective.as_ref().filter(|o| {
        !["totem", "clear_path", "base_push"].contains(&o.0.as_str())
            && (distance > 300.0 || dist(target.pos, o.1) > 360.0)
    }) {
        Some(o.1)
    } else if distance > desired + 50.0 || blocked {
        Some(if blocked {
            target.pos
        } else {
            point_at(target.pos, pos, desired / distance.max(1.0))
        })
    } else if distance < desired - 70.0 && !holds_close_range_spacing(tank, desired) {
        Some(point_at(pos, target.pos, -120.0 / distance.max(1.0)))
    } else {
        let side = if id % 2 == 1 { 1.0 } else { -1.0 };
        let (dx, dy) = (target.pos.0 - pos.0, target.pos.1 - pos.1);
        Some((
            pos.0 - side * dy / distance.max(1.0) * 72.0,
            pos.1 + side * dx / distance.max(1.0) * 72.0,
        ))
    };
    if let Some(g) = goal {
        ar.bots.brains.get_mut(&id).unwrap().goal = Some(g);
    }
    if matches!(gid, 30 | 40) && !tanks.is_empty() {
        let friend_pos = if r < 0.28 {
            ar.actors
                .values()
                .filter(|a| a.id != id && a.alive() && a.camp == camp && !a.info.npc())
                .map(|a| a.position_at(now))
                .min_by(|a, b| {
                    dist(pos, *a)
                        .partial_cmp(&dist(pos, *b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        } else {
            None
        };
        if let Some(fp) = friend_pos {
            ar.bots.brains.get_mut(&id).unwrap().goal = Some(fp);
        }
        if let Some(ref death) = ar.modes.death {
            if now >= death.collapse_at - 5000 {
                let c = super::modes::death::DeathState::center(gid);
                let cur_goal = ar.bots.brains.get(&id).and_then(|b| b.goal).unwrap_or(pos);
                if dist(cur_goal, c) > super::modes::death::RADIUS - 45.0 {
                    if let Some((_, sg)) =
                        mode_objective(ar, id, camp, pos, &nearby, &tanks, recovering, now)
                    {
                        ar.bots.brains.get_mut(&id).unwrap().goal = Some(sg);
                    }
                }
            }
        }
    }
    combat(
        ar, id, seen, &nearby, &allies, target, dest, retreat, blocked, recovering, now,
    )
}

pub(super) fn hold_stealth(ar: &Arena, id: u32, target: &Obs, retreat: bool, now: i64) -> bool {
    let tank = ar.a(id).info.tank_id;
    if matches!(tank, 10000030 | 10000071)
        && ar.has_buff(id, if tank == 10000030 { 305202 } else { 451403 }, now)
    {
        let reach = if target.structure || target.barrier {
            ar.a(id).stat_i("nFireRange") as f64
        } else {
            desired_range(ar, id, tank, now) + 60.0
        };
        return retreat || dist(ar.a(id).position_at(now), target.pos) > reach;
    }
    false
}

/// `bot_ai.structure_range(actor, now)`.
pub(super) fn structure_range(ar: &Arena, id: u32, now: i64) -> Option<f64> {
    let tank = ar.a(id).info.tank_id;
    if matches!(tank, 10000039 | 10000043 | 10000047) {
        return None;
    }
    if let Some(reach) = ar.a(id).kit.bot_basic_range(ar, id, now) {
        return Some(reach);
    }
    match tank {
        10000036 if ar.has_buff(id, 310111, now) => Some(192.0),
        10000075 if ar.has_buff(id, 349111, now) => Some(480.0),
        10000064 if ar.has_buff(id, 339111, now) => Some(408.0),
        10000097 => Some(48.0),
        10000113 => Some(720.0),
        _ => None,
    }
}

/// `bot_ai.combat` wrapper: dispatches `elite_v1` contact/engagement hooks around `_native_combat`.
#[allow(clippy::too_many_arguments)]
pub(super) fn combat(
    ar: &mut Arena,
    id: u32,
    seen: &[Obs],
    nearby: &[Obs],
    allies: &[u32],
    mut target: Obs,
    mut dest: P,
    mut retreat: bool,
    mut blocked: bool,
    recovering: bool,
    now: i64,
) -> Packets {
    if !policy::is_elite(ar, id) {
        return native_combat(ar, id, nearby, allies, &target, dest, retreat, now);
    }
    if elite_contact(ar, id) {
        let (t2, d2, r2, b2) = elite::contact_combat(
            ar, id, seen, nearby, allies, target, dest, retreat, blocked, recovering, now,
        );
        target = t2;
        dest = d2;
        retreat = r2;
        blocked = b2;
    }
    let _ = blocked;
    retreat = elite::engagement_prepare(ar, id, nearby, &target, retreat, recovering, now);
    let before = ar.bots.brains[&id].goal;
    ar.bots.brains.get_mut(&id).unwrap().pro_cast_context = Some(elite::ProCastContext {
        sample: target.clone(),
        cursor: dest,
        observed_at: now,
    });
    let packets = native_combat(ar, id, nearby, allies, &target, dest, retreat, now);
    let b = ar.bots.brains.get_mut(&id).unwrap();
    b.pro_cast_context = None;
    let after = b.goal;
    b.elite_native_goal = after != before;
    packets
}

/// Native `bot_aiNN.basic_range` overrides for already ported kits.
pub(super) fn basic_range(ar: &Arena, id: u32, now: i64) -> f64 {
    let a = ar.a(id);
    if let Some(reach) = a.kit.bot_basic_range(ar, id, now) {
        return reach;
    }
    let tank = a.info.tank_id;
    if tank == 10000036 && ar.has_buff(id, 310111, now) {
        return 192.0;
    }
    if tank == 10000075 && ar.has_buff(id, 349111, now) {
        return 480.0;
    }
    if tank == 10000064 && ar.has_buff(id, 339111, now) {
        return 408.0;
    }
    if tank == 10000097 {
        return 48.0;
    }
    if tank == 10000113 {
        return 720.0;
    }
    a.stat_i("nFireRange") as f64
}
/// `base_mode.firing_position(arena, actor, target, now, reach=)`: reachable firing cell for a
/// static target (map object / building). `None` when no reachable cell exists.
pub fn firing_position(
    ar: &mut Arena,
    id: u32,
    target: u32,
    now: i64,
    reach: Option<f64>,
) -> Option<P> {
    if ar.bots.navigation.is_none() {
        ar.bots.navigation = Some(Navigation::new());
    }
    let mut nav = ar.bots.navigation.take().unwrap();
    let pos = ar.a(id).position_at(now);
    let result = (|| {
        let source = nav.nearest(&ar.geometry, pos)?;
        let reach = reach.unwrap_or(ar.a(id).stat_i("nFireRange") as f64);
        let tpos = ar.a(target).position;
        let ex: Vec<Rect> = ar.a(target).map_rect.into_iter().collect();
        let grid = |v: f64| pyround((v - 12.0) / 24.0) as f64 * 24.0 + 12.0;
        let mut cells: Vec<P> = Vec::new();
        for radius in [72f64.max(reach - 36.0), 72f64.max(reach * 0.65)] {
            for step in 0..32 {
                let angle = step as f64 * std::f64::consts::TAU / 32.0;
                let p = (
                    grid(tpos.0 + angle.cos() * radius),
                    grid(tpos.1 + angle.sin() * radius),
                );
                if !cells.contains(&p)
                    && nav.clear(&ar.geometry, p, p)
                    && dist(p, tpos) <= reach - 12.0
                    && ar.geometry.wall_contact(p, tpos, 12.0, &ex, true).is_none()
                {
                    cells.push(p);
                }
            }
        }
        cells.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let reachable = nav.reachable(&ar.geometry, source);
        let key = |p: &P| (p.0 as i64, p.1 as i64);
        let mut cells: Vec<P> = cells
            .into_iter()
            .filter(|p| reachable.contains(&key(p)))
            .collect();
        if cells.is_empty() {
            let centre = (grid(tpos.0), grid(tpos.1));
            let steps = (reach / 24.0).ceil() as i64;
            for dx in -steps..=steps {
                for dy in -steps..=steps {
                    let p = (centre.0 + dx as f64 * 24.0, centre.1 + dy as f64 * 24.0);
                    if dist(p, tpos) <= reach - 12.0
                        && nav.clear(&ar.geometry, p, p)
                        && ar.geometry.wall_contact(p, tpos, 12.0, &ex, true).is_none()
                        && reachable.contains(&key(&p))
                    {
                        cells.push(p);
                    }
                }
            }
        }
        if cells.is_empty() {
            return None;
        }
        let camp = ar.a(id).camp;
        let friends: Vec<P> = ar
            .actors
            .values()
            .filter(|a| a.id != id && a.alive() && a.camp == camp && !a.info.flag("map_object"))
            .map(|a| a.position_at(now))
            .collect();
        if dist(pos, tpos) <= reach - 12.0
            && ar
                .geometry
                .wall_contact(pos, tpos, 12.0, &ex, true)
                .is_none()
            && friends.iter().all(|f| dist(pos, *f) >= 64.0)
        {
            return Some(pos);
        }
        let score = |p: &P| {
            dist(pos, *p)
                + friends
                    .iter()
                    .map(|q| (96.0 - dist(*p, *q)).max(0.0) * 4.0)
                    .sum::<f64>()
        };
        let mut best = cells[0];
        let mut best_score = score(&best);
        for c in &cells[1..] {
            let v = score(c);
            if v < best_score {
                best = *c;
                best_score = v;
            }
        }
        Some(best)
    })();
    ar.bots.navigation = Some(nav);
    result
}

/// `_native_combat` (default branches; per-tank policies not ported).
#[allow(clippy::too_many_arguments)]
fn native_combat(
    ar: &mut Arena,
    id: u32,
    nearby: &[Obs],
    allies: &[u32],
    target: &Obs,
    dest: P,
    retreat: bool,
    now: i64,
) -> Packets {
    let pos = ar.a(id).position_at(now);
    let r = ratio(ar, id);
    let distance = dist(pos, target.pos);
    let tank = ar.a(id).info.tank_id;
    let exclude: Vec<Rect> = target.turret_rect.into_iter().collect();
    let blocked = ar
        .geometry
        .wall_contact(pos, target.pos, 0.0, &exclude, false)
        .is_some();
    let k = ar.a(id).kit;
    if tank == 10000088 && !retreat {
        if let Some((dx, dy)) = k.bot_sweep_direction(ar, id) {
            let lateral = (dest.0 - pos.0) * -dy + (dest.1 - pos.1) * dx;
            let step = lateral.clamp(-96.0, 96.0);
            let point = (
                pyround(pos.0 - dy * step) as f64,
                pyround(pos.1 + dx * step) as f64,
            );
            if mobility_goal_ok(ar, id, pos, point)
                && ar.geometry.walk_end(pos, point, &ar.water_rects(now)) == point
            {
                if let Some(brain) = ar.bots.brains.get_mut(&id) {
                    brain.goal = Some(point);
                }
            }
        }
    }
    if let Some(p) = k.bot_channel(ar, id, dest, now) {
        return p;
    }
    let packets = support(ar, id, allies, nearby, now);
    if !packets.is_empty() {
        return packets;
    }
    if matches!(tank, 10000030 | 10000071)
        && ar.has_buff(id, if tank == 10000030 { 305202 } else { 451403 }, now)
    {
        let reach = if target.structure || target.barrier {
            ar.a(id).stat_i("nFireRange") as f64
        } else {
            desired_range(ar, id, tank, now) + 60.0
        };
        if retreat || dist(pos, target.pos) > reach {
            return vec![];
        }
    }
    if tank == 10000081 && ar.blocked(id, "attack", now) {
        let p = perform(ar, id, 10, pos, id, now);
        if !p.is_empty() {
            return p;
        }
    }
    if tank == 10000066 && ar.blocked(id, "attack", now) {
        if ar.a(id).forced_until <= now {
            let escape = retreat || distance < 300.0 && (r < 0.45 || ar.blocked(id, "attack", now));
            let (try_mobility, mobility_retreat) = if escape && distance < 360.0 {
                (true, true)
            } else if !escape && distance > 200.0 && distance < 520.0 {
                (true, false)
            } else if distance < 240.0 && (r < 0.65 || ar.a(id).mp < 40) {
                (true, true)
            } else {
                (false, false)
            };
            if try_mobility {
                if let Some(point) = mobility(
                    ar,
                    id,
                    target,
                    nearby,
                    dest,
                    mobility_retreat,
                    now,
                    336.0,
                    true,
                    false,
                ) {
                    let p = perform(ar, id, 10, point, target.id, now);
                    if !p.is_empty() {
                        return p;
                    }
                }
            }
        }
        return vec![];
    }
    if ar.blocked(id, "attack", now) {
        return vec![];
    }
    let basic_range = basic_range(ar, id, now);
    // Breakable cover / siege structure: basic attacks (plus native structure casts).
    if target.barrier || ([12, 14, 50, 169].contains(&ar.geometry.id) && target.structure) {
        if distance <= basic_range
            && ar
                .geometry
                .wall_contact(pos, dest, 0.0, &exclude, false)
                .is_none()
        {
            if tank == 10000063 && !ar.has_buff(id, 338302, now) && !retreat {
                let p = perform(ar, id, 2, pos, id, now);
                if !p.is_empty() {
                    return p;
                }
            }
            if !retreat {
                let mut s_choices = Vec::new();
                if tank == 10000042 && !k.bot_form_active(ar, id, now) {
                    s_choices.push((2, pos, id));
                } else if tank == 10000062 {
                    if !k.bot_in_melee_form(ar, id) && ar.a(id).mp >= 100 && distance <= 216.0 {
                        s_choices.push((2, pos, id));
                    }
                } else if tank == 10000072 {
                    if !k.bot_is_busy(ar, id, now) && !apoc_burst_pending(ar, id) {
                        if k.bot_apoc_burst_active(ar, id, now) {
                            s_choices.push((0, dest, target.id));
                        } else {
                            if distance <= 600.0 {
                                s_choices.push((10, dest, target.id));
                            }
                            if distance <= 480.0 {
                                s_choices.push((1, dest, target.id));
                            }
                        }
                    }
                } else {
                    s_choices = k.bot_structure_choices(ar, id, dest, now);
                }
                for (slot, point, target) in s_choices {
                    let packets = perform(ar, id, slot, point, target, now);
                    if !packets.is_empty() {
                        return packets;
                    }
                }
            }
            return perform(ar, id, 0, dest, target.id, now);
        }
        return vec![];
    }
    let mut choices: Vec<(u8, P, u32)> = Vec::new();
    let t = target.id;
    match tank {
        10000063 => {
            if (retreat || distance < 250.0 || ar.blocked(id, "move", now))
                && !k.bot_is_rolling(ar, id)
            {
                let away = point_at(pos, target.pos, -1.0);
                let requested = point_at(pos, away, 264.0 / dist(pos, away).max(1.0));
                let end = ar.move_destination(id, pos, requested);
                if dist(pos, end) >= 96.0 && dist(end, target.pos) > distance + 48.0 {
                    choices.push((10, end, t));
                }
            }
            if !blocked
                && distance <= ar.a(id).stat_i("nFireRange") as f64
                && !ar.has_buff(id, 338302, now)
                && (!retreat || r < 0.75)
            {
                choices.push((2, pos, id));
            }
            if !blocked && distance <= 600.0 {
                choices.push((1, dest, t));
            }
        }
        10000039 => {
            let marks = target.ai03_marks;
            let cluster = nearby
                .iter()
                .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 180.0)
                .count();
            if distance <= 600.0 && (marks == 2 || retreat || cluster >= 2 || distance < 320.0) {
                choices.push((10, aim_in_range(pos, dest, 600.0), t));
            }
            if distance <= 700.0
                && !k.bot_has_active_field(ar, id)
                && (cluster >= 2 || target.ai03_controlled || target.hp < 0.55)
            {
                choices.push((2, aim_in_range(pos, dest, 720.0), t));
            }
            if distance <= 600.0 {
                choices.push((1, dest, t));
            }
        }
        10000043 => {
            let cluster = nearby
                .iter()
                .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 180.0)
                .count();
            let reach = ar.a(id).stat_i("nFireRange") as f64
                * if ar.has_buff(id, 317402, now) {
                    1.25
                } else {
                    1.0
                };
            if distance <= reach && !blocked && !ar.has_buff(id, 317402, now) {
                choices.push((10, aim_in_range(pos, dest, 552.0), t));
            }
            if distance <= 480.0 {
                choices.push((1, aim_in_range(pos, dest, 480.0), t));
            }
            if distance <= 940.0
                && !retreat
                && (target.hp < 0.55 || cluster >= 2 || target.ai03_controlled)
            {
                choices.push((2, dest, t));
            }
        }
        10000019 => {
            if distance < 270.0 || retreat {
                choices.push((10, dest, t));
            }
            if distance < 560.0 {
                choices.push((1, dest, t));
            }
            if distance < 650.0 && (nearby.len() > 1 || target.hp < 0.65) {
                choices.push((2, dest, t));
            }
        }
        10000001 => {
            if distance < 600.0 {
                choices.push((1, dest, t));
            }
            if distance < 650.0 {
                choices.push((10, dest, t));
            }
            if distance < 550.0 && !retreat && allies.len() >= 2 {
                choices.push((2, dest, t));
            }
        }
        10000056 => {
            if distance <= 288.0 && target.hp < 0.30 {
                choices.push((2, dest, t));
            }
            if distance <= 216.0 {
                choices.push((10, dest, t));
            }
            let e_second = ar.a(id).kit.e_second_until(ar, id);
            if (e_second > now && distance < 480.0) || (distance > 200.0 && !retreat) {
                choices.push((1, dest, t));
            }
        }
        10000031 => {
            let weak = allies
                .iter()
                .copied()
                .min_by(|a, b| ratio(ar, *a).partial_cmp(&ratio(ar, *b)).unwrap());
            if let Some(w) = weak {
                if ratio(ar, w) < 0.6 {
                    choices.push((10, pos, w));
                }
            }
            if allies.len() > 1 && (r < 0.65 || nearby.len() >= 2) {
                choices.push((2, pos, id));
            }
            if distance < 560.0 {
                choices.push((1, dest, t));
            }
        }
        10000110 => {
            let k = ar.a(id).kit;
            let phase = k.bot_r_window_phase(ar, id);
            if k.bot_charge_started_at(ar, id).is_none() && !k.bot_is_dashing(ar, id) {
                if distance <= if phase == Some(2) { 192.0 } else { 168.0 } {
                    choices.push((10, dest, t));
                }
                if phase.is_none() {
                    let cluster = nearby
                        .iter()
                        .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 180.0)
                        .count();
                    if distance <= 300.0
                        && (cluster >= 2 || distance < 210.0 || incoming_threat(ar, id, now))
                    {
                        choices.push((2, pos, id));
                    }
                    if (retreat && distance < 350.0)
                        || (!retreat && distance > 300.0 && distance < 630.0)
                    {
                        if let Some(point) = mobility(
                            ar, id, target, nearby, dest, retreat, now, 480.0, true, false,
                        ) {
                            let direction_distance = dist(pos, point);
                            let requested =
                                point_at(pos, point, 480.0 / direction_distance.max(1.0));
                            let requested =
                                (pyround(requested.0) as f64, pyround(requested.1) as f64);
                            let endpoint = ar.move_destination(id, pos, requested);
                            if safe_endpoint(ar, id, nearby, endpoint, now, retreat) {
                                choices.push((1, point, t));
                            }
                        }
                    }
                }
            }
        }
        10000030 => {
            if !ar.a(id).kit.bot_is_channel(ar, id) {
                if distance <= 240.0 {
                    let away = point_at(pos, dest, -1.0);
                    let requested = super::melee::aimed(pos, away, 192.0, true);
                    let endpoint = ar.move_destination(id, pos, requested);
                    let near_count = |point: P| {
                        nearby
                            .iter()
                            .filter(|s| !s.barrier && dist(point, s.pos) <= 300.0)
                            .count()
                    };
                    if dist(pos, endpoint) >= 72.0
                        && mobility_goal_ok(ar, id, pos, endpoint)
                        && near_count(endpoint) <= near_count(pos)
                    {
                        choices.push((2, dest, t));
                    }
                }
                if distance <= 600.0 {
                    choices.push((10, dest, t));
                }
            }
        }
        10000071 => {
            if (retreat && distance < 450.0)
                || (distance < 230.0 && (incoming_threat(ar, id, now) || ratio(ar, id) < 0.65))
            {
                if let Some(point) =
                    mobility(ar, id, target, nearby, dest, true, now, 336.0, false, true)
                {
                    choices.push((10, point, t));
                }
            }
            if distance <= 600.0 {
                choices.push((1, aim_in_range(pos, dest, 600.0), t));
            }
            let cluster = nearby
                .iter()
                .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 180.0)
                .count();
            if distance <= 650.0
                && (target.hp < 0.65
                    || cluster >= 2
                    || target.velocity.0.hypot(target.velocity.1) > 50.0)
            {
                choices.push((2, dest, t));
            }
        }
        10000045 => {
            if distance <= 288.0 {
                choices.push((2, pos, t));
            }
            if distance <= 420.0 {
                choices.push((1, aim_in_range(pos, dest, 360.0), t));
            }
        }
        // bot_ai06: Fox blink setup and ranged follow-up.
        10000086 => {
            if (retreat && distance < 360.0) || (!retreat && distance > 240.0 && distance < 550.0) {
                if let Some(point) = mobility(
                    ar, id, target, nearby, dest, retreat, now, 336.0, false, true,
                ) {
                    choices.push((2, point, t));
                }
            }
            if distance <= 480.0 {
                choices.push((10, dest, t));
            }
            if distance <= 600.0 {
                choices.push((1, dest, t));
            }
        }
        10000106 => {
            let cluster = nearby
                .iter()
                .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 180.0)
                .count();
            if !k.bot_is_channel(ar, id) {
                if distance < 300.0 && (retreat || distance < 200.0) {
                    choices.push((1, dest, t));
                }
                if distance <= 600.0 {
                    let aim_distance = dist(pos, dest);
                    let ring = point_at(pos, dest, (aim_distance + 100.0) / aim_distance.max(1.0));
                    choices.push((10, aim_in_range(pos, ring, 600.0), t));
                }
                if !retreat && distance <= 600.0 && (cluster >= 2 || target.ai06_controlled) {
                    choices.push((2, aim_in_range(pos, dest, 600.0), t));
                }
                if distance <= 350.0 {
                    choices.push((1, dest, t));
                }
            }
        }
        10000061 => {
            let forced_motion = ar
                .a(id)
                .motion
                .map_or(false, |m| ar.a(id).motion_kind != 0 && m.3 > now);
            if !k.bot_is_busy(ar, id, now) && !forced_motion {
                if k.bot_fallen_form(ar, id) {
                    if distance <= 216.0 {
                        choices.push((2, pos, id));
                    }
                    if distance <= 408.0 {
                        choices.push((1, dest, t));
                    }
                } else {
                    if distance <= 336.0 {
                        choices.push((1, pos, id));
                    }
                    if !retreat && r > 0.65 && distance > 240.0 && distance < 550.0 {
                        if let Some(point) =
                            mobility(ar, id, target, nearby, dest, false, now, 360.0, true, false)
                        {
                            choices.push((10, point, t));
                        }
                    }
                }
            }
        }
        10000092 => {
            if !k.bot_is_busy(ar, id, now) {
                if k.bot_in_melee_form(ar, id) {
                    if !retreat && distance <= 192.0 {
                        choices.push((1, dest, t));
                    }
                    if retreat || distance > 360.0 {
                        choices.push((10, pos, id));
                    }
                } else {
                    if distance <= 480.0 {
                        choices.push((1, dest, t));
                    }
                    if !retreat && distance <= 180.0 && r > 0.35 {
                        choices.push((10, pos, id));
                    }
                }
                let cluster = nearby
                    .iter()
                    .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 264.0)
                    .count();
                if !retreat
                    && distance > 180.0
                    && distance <= 480.0
                    && (target.hades_mark || cluster >= 2 || target.hp < 0.5)
                {
                    let end = ar.blink_destination(id, pos, target.pos);
                    if safe_endpoint_ai11(ar, id, nearby, end, now) {
                        choices.push((2, dest, t));
                    }
                }
            }
        }
        10000076 => {
            if !(r < 0.2 && !ar.has_buff(id, 350301, now)) {
                if super::melee::in_cone(target.pos, pos, dest, 408.0, 60.0) {
                    choices.push((10, dest, t));
                }
                if distance > 0.0
                    && distance <= 480.0
                    && super::melee::in_cone(target.pos, pos, dest, 480.0, 12.0)
                {
                    choices.push((1, dest, t));
                }
            }
        }
        10000042 => {
            if !retreat && !k.bot_is_busy(ar, id, now) && distance > 144.0 && distance <= 432.0 {
                let end = ar.blink_destination(id, pos, target.pos);
                if safe_endpoint_ai11(ar, id, nearby, end, now) {
                    choices.push((1, dest, t));
                }
            }
            if !k.bot_form_active(ar, id, now) && distance <= 432.0 {
                choices.push((2, pos, id));
            }
        }
        10000064 => {
            if !k.bot_is_busy(ar, id, now) {
                if !retreat && k.bot_recast(ar, id, 2, now) {
                    if let Some(air) = nearby
                        .iter()
                        .filter(|s| s.airborne && dist(pos, s.pos) <= 600.0)
                        .min_by(|a, b| {
                            dist(pos, a.pos)
                                .total_cmp(&dist(pos, b.pos))
                                .then_with(|| a.id.cmp(&b.id))
                        })
                    {
                        let end = ar.blink_destination(id, pos, air.pos);
                        if safe_endpoint_ai11(ar, id, nearby, end, now) {
                            choices.push((2, air.pos, air.id));
                        }
                    }
                }
                if ar.has_buff(id, 339111, now)
                    && super::melee::in_strip(target.pos, pos, dest, 408.0, 72.0)
                {
                    choices.push((0, dest, t));
                }
                if !retreat && distance > 180.0 && distance <= 432.0 && !target.ichigo_mark {
                    let end = ar.blink_destination(id, pos, target.pos);
                    if safe_endpoint_ai11(ar, id, nearby, end, now) {
                        choices.push((1, dest, t));
                    }
                }
                if distance <= 600.0 {
                    choices.push((10, dest, t));
                }
                if !ar.has_buff(id, 339308, now) && distance <= 600.0 {
                    choices.push((2, pos, id));
                }
            }
        }
        10000049 => {
            if !k.bot_is_busy(ar, id, now) {
                if target.transformer_combo && distance <= 960.0 {
                    choices.push((2, aim_in_range(pos, dest, 960.0), t));
                }
                if target.transformer_e && distance <= 720.0 {
                    choices.push((10, dest, t));
                }
                if target.transformer_r && distance <= 720.0 {
                    choices.push((1, dest, t));
                }
                if distance <= 720.0 {
                    choices.push((1, dest, t));
                    choices.push((10, dest, t));
                }
                let cluster = nearby
                    .iter()
                    .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 192.0)
                    .count();
                if distance <= 960.0 && (cluster >= 2 || target.hp < 0.5) {
                    choices.push((2, aim_in_range(pos, dest, 960.0), t));
                }
            }
        }
        10000053 => {
            if !k.bot_is_busy(ar, id, now) {
                if distance <= 240.0 {
                    if let Some(closest) = nearby.iter().min_by(|a, b| {
                        dist(pos, a.pos)
                            .total_cmp(&dist(pos, b.pos))
                            .then_with(|| a.id.cmp(&b.id))
                    }) {
                        let cluster = nearby
                            .iter()
                            .filter(|s| !s.barrier && dist(closest.pos, s.pos) <= 120.0)
                            .count();
                        let pt = if cluster >= 2 { closest.pos } else { pos };
                        choices.push((2, pt, closest.id));
                    }
                }
                if retreat || (distance > 200.0 && distance <= 560.0) {
                    if let Some(point) = mobility(
                        ar, id, target, nearby, dest, retreat, now, 480.0, false, false,
                    ) {
                        choices.push((1, point, t));
                    }
                }
            }
        }
        10000090 => {
            if !k.bot_is_busy(ar, id, now) {
                if !k.bot_has_aura(ar, id) && distance <= 300.0 {
                    choices.push((2, pos, id));
                }
                let e_range = if ar.has_buff(id, 365405, now) {
                    528.0
                } else {
                    480.0
                };
                if distance <= e_range {
                    choices.push((1, dest, t));
                }
                if retreat || (distance > 170.0 && distance <= 480.0) {
                    if let Some(point) = mobility(
                        ar, id, target, nearby, dest, retreat, now, 336.0, false, false,
                    ) {
                        choices.push((10, point, t));
                    }
                }
            }
        }
        10000072 => {
            if !k.bot_is_busy(ar, id, now)
                && now >= ar.a(id).forced_until
                && !apoc_burst_pending(ar, id)
            {
                if distance <= 168.0 && retreat {
                    choices.push((10, dest, t));
                }
                if distance <= ar.a(id).stat_i("nFireRange") as f64
                    && !blocked
                    && k.bot_apoc_burst_active(ar, id, now)
                {
                    choices.push((0, dest, t));
                } else {
                    let cluster = nearby
                        .iter()
                        .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 120.0)
                        .count();
                    if distance <= 840.0 && (distance >= 360.0 || cluster >= 2) {
                        choices.push((2, dest, t));
                    }
                    if distance <= 600.0 {
                        choices.push((10, dest, t));
                    }
                    if distance <= 480.0 {
                        choices.push((1, dest, t));
                    }
                }
            }
        }
        10000087 => {
            if !k.bot_is_busy(ar, id, now) && now >= ar.a(id).forced_until {
                if let Some(end) = erlang_dog_landing(ar, id, nearby, now, Some(target), retreat) {
                    choices.push((1, end, t));
                }
                if distance <= 192.0 && !target.erlang_mark {
                    choices.push((10, dest, t));
                }
                let space_range = if k.bot_erlang_phase3(ar, id, now) {
                    600.0
                } else {
                    192.0
                };
                if distance <= space_range {
                    choices.push((2, dest, t));
                }
                if distance <= 192.0 {
                    choices.push((10, dest, t));
                }
                if k.bot_erlang_dog(ar, id).is_none() && distance <= 720.0 {
                    let point = if retreat {
                        ar.bots.brains.get(&id).and_then(|b| b.goal).unwrap_or(pos)
                    } else {
                        dest
                    };
                    if point != pos {
                        choices.push((1, point, t));
                    }
                }
            }
        }
        10000097 => {
            let enemy_tanks = nearby.iter().filter(|s| s.ai09_tank).count();
            if enemy_tanks > 0
                && !ar.has_buff(id, 372301, now)
                && (enemy_tanks >= 2 || target.hp < 0.5 || distance <= 360.0)
            {
                choices.push((2, pos, id));
            }
            if distance <= 600.0 {
                let point = aim_in_range(pos, dest, 600.0);
                if !target.magneto_lift {
                    choices.push((1, point, t));
                }
                choices.push((10, point, t));
            }
        }
        10000113 => {
            if distance <= 720.0 && !target.time_sleep {
                choices.push((1, aim_in_range(pos, dest, 720.0), t));
            }
            if blocked && distance <= 720.0 && ar.a(id).mp >= 20 {
                choices.push((0, dest, t));
            }
        }
        10000075 => {
            if ar.has_buff(id, 349204, now) && distance <= 160.0 {
                choices.push((1, dest, t));
            }
            if !blocked && distance <= basic_range && ar.has_buff(id, 349111, now) {
                choices.push((0, dest, t));
            }
            if distance <= 160.0 && !retreat {
                choices.push((1, dest, t));
            }
            let second = ar.has_buff(id, 349204, now);
            if !second
                && (retreat && distance < 320.0 || !retreat && distance > 180.0 && distance < 390.0)
            {
                if let Some(point) = mobility(
                    ar, id, target, nearby, dest, retreat, now, 240.0, false, true,
                ) {
                    choices.push((1, point, t));
                }
            }
            let cluster = nearby
                .iter()
                .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 180.0)
                .count();
            if distance <= 700.0 && (retreat || cluster >= 2 || target.hp < 0.55) {
                if let Some(point) = mobility(
                    ar, id, target, nearby, dest, retreat, now, 720.0, false, true,
                ) {
                    choices.push((2, point, t));
                } else if !retreat && distance < 180.0 {
                    let point = aim_in_range(pos, dest, 120.0);
                    if mobility_goal_ok(ar, id, pos, ar.blink_destination(id, pos, point)) {
                        choices.push((2, point, t));
                    }
                }
            }
            if distance <= 480.0 {
                choices.push((10, dest, t));
            }
        }
        10000062 => {
            if !k.bot_is_busy(ar, id, now) {
                if ar.a(id).mp >= 100 && !k.bot_in_melee_form(ar, id) && distance <= 216.0 {
                    choices.push((2, pos, id));
                }
                if distance <= 480.0 {
                    if !k.bot_has_swords(ar, id) {
                        choices.push((10, aim_in_range(pos, dest, 480.0), t));
                    }
                    match k.bot_sword_endpoint(ar, id, dest, now) {
                        None => choices.push((1, dest, t)),
                        Some(end)
                            if safe_endpoint_ai11(ar, id, nearby, end, now)
                                && (!retreat || dist(end, target.pos) > distance) =>
                        {
                            choices.push((1, dest, t));
                        }
                        _ => {}
                    }
                }
                if distance <= 540.0 {
                    choices.push((10, aim_in_range(pos, dest, 480.0), t));
                }
            }
        }
        10000081 => {
            if (retreat && distance < 450.0)
                || distance < 196.0
                || (ar.a(id).mp < 25 && distance < 840.0)
            {
                choices.push((10, pos, id));
            }
            let marked_or_weak = nearby
                .iter()
                .any(|s| !s.objective && dist(pos, s.pos) <= 1200.0 && (s.hp < 0.5 || s.ai05_mark));
            if distance <= 1200.0 && marked_or_weak {
                choices.push((2, dest, t));
            }
            if distance <= 820.0 {
                choices.push((1, dest, t));
            }
        }
        10000088 => {
            let cluster = nearby
                .iter()
                .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 180.0)
                .count();
            if distance <= 600.0 {
                choices.push((1, aim_in_range(pos, dest, 600.0), t));
            }
            if k.bot_sweep_direction(ar, id).is_none()
                && !retreat
                && distance <= 800.0
                && (cluster >= 2 || distance <= 600.0)
            {
                choices.push((2, dest, t));
            }
        }
        10000085 => {
            if distance <= 600.0
                && ar.a(id).mp >= 50
                && k.bot_athena_r_count(ar, id) > 0
                && (ar.a(id).mp >= 100 || target.hp < 0.65 || retreat)
            {
                choices.push((10, pos, t));
            }
        }
        10000065 => {
            if distance < 600.0 {
                choices.push((1, dest, t));
            }
            if distance < 620.0 {
                choices.push((10, dest, t));
            }
            if distance < 750.0 && (nearby.len() >= 2 || retreat) {
                choices.push((2, dest, t));
            }
        }
        _ => {}
    }
    // bot_ai02: Hulu turret placement uses the target's observed position,
    // not the predicted aim point used by ordinary projectiles.
    if tank == 10000037
        && !retreat
        && distance <= 650.0
        && ar
            .geometry
            .wall_contact(pos, target.pos, 0.0, &exclude, false)
            .is_none()
    {
        let observed = target.pos;
        let fraction = (distance - 220.0).max(0.0).min(240.0) / distance.max(1.0);
        let center = point_at(pos, observed, fraction);
        let camp = ar.a(id).camp;
        let mut occupied: Vec<P> = ar
            .actors
            .values()
            .filter(|a| {
                a.alive()
                    && a.camp == camp
                    && !a.info.npc()
                    && !ar.is_untargetable(a.id)
                    && dist(pos, a.position_at(now)) <= 600.0
            })
            .map(|a| a.position_at(now))
            .collect();
        occupied.extend(ar.actors.values().filter_map(|a| {
            (a.alive()
                && a.info.extra.get("owner").and_then(|v| v.as_u64()) == Some(id as u64)
                && a.info.extra.get("npc_template").and_then(|v| v.as_i64()) == Some(20017))
            .then(|| a.position_at(now))
        }));
        let mut candidates: Vec<(f64, f64, P)> = Vec::new();
        for (dx, dy) in [
            (0.0, 0.0),
            (96.0, 0.0),
            (-96.0, 0.0),
            (0.0, 96.0),
            (0.0, -96.0),
            (72.0, 72.0),
            (-72.0, 72.0),
            (72.0, -72.0),
            (-72.0, -72.0),
        ] {
            let p = (pyround(center.0 + dx) as f64, pyround(center.1 + dy) as f64);
            if dist(pos, p) > 336.0
                || dist(p, observed) > 350.0
                || occupied.iter().any(|q| dist(p, *q) < 72.0)
                || ar.geometry.clamp_tank_position(p) != p
                || ar.geometry.wall_contact(p, p, 36.0, &[], false).is_some()
                || ar
                    .geometry
                    .wall_contact(p, observed, 0.0, &[], false)
                    .is_some()
            {
                continue;
            }
            candidates.push(((dist(p, observed) - 220.0).abs(), dist(pos, p), p));
        }
        if let Some((_, _, point)) = candidates.into_iter().min_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.total_cmp(&b.1))
                .then_with(|| a.2 .0.total_cmp(&b.2 .0))
                .then_with(|| a.2 .1.total_cmp(&b.2 .1))
        }) {
            choices.push((10, point, 0));
        }
    }
    // bot_ai03: Pikachu uses delayed observed marks and native contact/dash state.
    if tank == 10000047 {
        let contact = k.bot_pikachu_contact(ar, id);
        let discharge = k.bot_pikachu_discharge(ar, id);
        if distance <= 230.0 && !discharge {
            choices.push((2, pos, id));
        }
        if retreat && distance < 300.0
            || !retreat && distance > 270.0 && distance < 540.0 && !contact
        {
            let direction = if retreat {
                point_at(pos, target.pos, -1.0)
            } else {
                dest
            };
            let direction = ar.geometry.clamp_tank_position(direction);
            let length = 360.0;
            let requested = point_at(pos, direction, length / dist(pos, direction).max(1.0));
            let endpoint = ar.move_destination(id, pos, requested);
            let after = dist(endpoint, target.pos);
            let friends = ar
                .actors
                .values()
                .filter(|a| {
                    a.alive()
                        && a.camp == ar.a(id).camp
                        && !a.info.npc()
                        && dist(endpoint, a.position_at(now)) < 480.0
                })
                .count();
            let threats = nearby
                .iter()
                .filter(|s| !s.barrier && dist(endpoint, s.pos) < 360.0)
                .count();
            let valid = dist(pos, endpoint) >= 96.0
                && ar.geometry.inside(endpoint)
                && if retreat {
                    after > distance + 72.0
                } else {
                    after < distance - 72.0 && after <= 220.0 && r > 0.55 && threats <= friends + 1
                };
            if valid {
                choices.push((1, direction, t));
            }
        }
        let cluster = nearby
            .iter()
            .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 180.0)
            .count();
        if distance <= 600.0
            && (target.ai03_marks >= 3
                || k.bot_pikachu_r_count(ar, id) == 2
                || retreat
                || cluster >= 2)
        {
            choices.push((10, aim_in_range(pos, dest, 600.0), t));
        }
    }
    // bot_ai04: direct casts whose selection depends only on public delayed observations.
    if tank == 10000034 {
        if distance <= 190.0 {
            choices.push((10, pos, id));
        }
        if retreat && distance < 320.0 || !retreat && distance > 220.0 && distance < 550.0 {
            let direction = if retreat {
                point_at(pos, target.pos, -1.0)
            } else {
                dest
            };
            let direction = ar.geometry.clamp_tank_position(direction);
            if dist(pos, direction) >= 1.0 {
                let requested = super::melee::aimed(pos, direction, 408.0, false);
                let endpoint = ar.move_destination(id, pos, requested);
                let after = dist(endpoint, target.pos);
                let objective = ar.bots.brains.get(&id).and_then(|b| b.objective.as_deref());
                let goal_ok = if matches!(
                    objective,
                    Some(
                        "flag_hold" | "bomb_escort" | "bomb_intercept" | "survive" | "base_defend"
                    )
                ) {
                    ar.bots
                        .brains
                        .get(&id)
                        .and_then(|b| b.goal)
                        .map_or(true, |goal| {
                            dist(endpoint, goal) <= dist(pos, goal).max(144.0)
                        })
                } else {
                    true
                };
                let valid = dist(pos, endpoint) >= 72.0
                    && goal_ok
                    && if retreat {
                        after >= distance + 72.0
                    } else {
                        let friends = ar
                            .actors
                            .values()
                            .filter(|a| {
                                a.alive()
                                    && a.camp == ar.a(id).camp
                                    && !a.info.npc()
                                    && dist(endpoint, a.position_at(now)) <= 480.0
                            })
                            .count();
                        let threats = nearby
                            .iter()
                            .filter(|s| !s.barrier && dist(endpoint, s.pos) < 360.0)
                            .count();
                        after <= 200.0
                            && after <= distance - 60.0
                            && r >= 0.45
                            && threats <= friends + 1
                    };
                if valid {
                    choices.push((1, requested, t));
                }
            }
        }
    } else if tank == 10000036 {
        if !(ar.has_buff(id, 310211, now) && distance > 192.0) {
            if !retreat && !blocked && distance <= 185.0 && ar.has_buff(id, 310111, now) {
                choices.push((0, dest, t));
            }
            if distance <= 210.0 {
                choices.push((10, pos, id));
            }
            if retreat && distance < 320.0 || !retreat && distance > 220.0 && distance < 560.0 {
                if let Some(point) = mobility(
                    ar, id, target, nearby, dest, retreat, now, 384.0, true, false,
                ) {
                    choices.push((1, point, t));
                }
            }
            if retreat && distance < 260.0 {
                if let Some(point) =
                    mobility(ar, id, target, nearby, dest, true, now, 264.0, false, true)
                {
                    choices.push((2, point, t));
                }
            } else if !retreat && distance <= 430.0 {
                let cluster = nearby
                    .iter()
                    .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 180.0)
                    .count();
                if cluster >= 2 || target.hp < 0.55 || distance < 200.0 {
                    let point = aim_in_range(pos, dest, 264.0);
                    let endpoint = ar.blink_destination(id, pos, point);
                    if dist(endpoint, target.pos) <= 185.0
                        && mobility_goal_ok(ar, id, pos, endpoint)
                    {
                        choices.push((2, point, t));
                    }
                }
            }
        }
    } else if tank == 10000046 {
        if distance <= 335.0 && (!retreat || ar.has_buff(id, 320101, now)) {
            choices.push((
                2,
                point_at(pos, dest, (352.0 / distance.max(1.0)).min(1.0)),
                t,
            ));
        }
        if distance <= 350.0 {
            choices.push((
                1,
                point_at(pos, dest, (352.0 / distance.max(1.0)).min(1.0)),
                t,
            ));
        }
    } else if tank == 10000066 {
        if ar.a(id).forced_until <= now {
            let escape = retreat || distance < 300.0 && (r < 0.45 || ar.blocked(id, "attack", now));
            let (try_mobility, mobility_retreat) = if escape && distance < 360.0 {
                (true, true)
            } else if !escape && distance > 200.0 && distance < 520.0 {
                (true, false)
            } else if distance < 240.0 && (r < 0.65 || ar.a(id).mp < 40) {
                (true, true)
            } else {
                (false, false)
            };
            if try_mobility {
                let direction = if mobility_retreat {
                    point_at(pos, target.pos, -1.0)
                } else {
                    dest
                };
                let direction = ar.geometry.clamp_tank_position(direction);
                if dist(pos, direction) >= 1.0 {
                    let requested = super::melee::aimed(pos, direction, 336.0, true);
                    let endpoint = ar.move_destination(id, pos, requested);
                    let after = dist(endpoint, target.pos);
                    let objective = ar.bots.brains.get(&id).and_then(|b| b.objective.as_deref());
                    let goal_ok = if matches!(
                        objective,
                        Some(
                            "flag_hold"
                                | "bomb_escort"
                                | "bomb_intercept"
                                | "survive"
                                | "base_defend"
                        )
                    ) {
                        ar.bots
                            .brains
                            .get(&id)
                            .and_then(|b| b.goal)
                            .map_or(true, |goal| {
                                dist(endpoint, goal) <= dist(pos, goal).max(144.0)
                            })
                    } else {
                        true
                    };
                    let mut valid = dist(pos, endpoint) >= 72.0 && goal_ok;
                    if mobility_retreat {
                        valid &= after >= distance + 72.0;
                    } else {
                        let friends = ar
                            .actors
                            .values()
                            .filter(|a| {
                                a.alive()
                                    && a.camp == ar.a(id).camp
                                    && !a.info.npc()
                                    && dist(endpoint, a.position_at(now)) <= 480.0
                            })
                            .count();
                        let threats = nearby
                            .iter()
                            .filter(|s| !s.barrier && dist(endpoint, s.pos) < 360.0)
                            .count();
                        valid &= after <= 200.0
                            && after <= distance - 60.0
                            && r >= 0.45
                            && threats <= friends + 1;
                    }
                    if valid {
                        choices.push((10, direction, t));
                    }
                }
            }
            if distance <= 590.0
                && (nearby
                    .iter()
                    .filter(|s| !s.barrier && dist(target.pos, s.pos) <= 180.0)
                    .count()
                    >= 2
                    || target.hp < 0.65
                    || r < 0.65
                    || ar.a(id).mp < 40)
            {
                choices.push((
                    2,
                    point_at(pos, dest, (592.0 / distance.max(1.0)).min(1.0)),
                    t,
                ));
            }
        }
    } // bot_ai01: Chopper's peel/disruption cast and Teddy's clustered/execute AOE.
    if tank == 10000029
        && distance <= 550.0
        && (distance < 300.0
            || retreat
            || nearby
                .iter()
                .filter(|s| dist(target.pos, s.pos) <= 180.0)
                .count()
                >= 2)
        && ar
            .geometry
            .wall_contact(pos, target.pos, 0.0, &exclude, false)
            .is_none()
    {
        choices.push((10, dest, t));
    }
    if tank == 10000032
        && distance <= 528.0
        && (nearby
            .iter()
            .filter(|s| dist(target.pos, s.pos) <= 180.0)
            .count()
            >= 2
            || target.hp < 0.65
            || retreat
            || distance < 360.0)
    {
        choices.push((
            2,
            point_at(pos, dest, (520.0 / distance.max(1.0)).min(1.0)),
            t,
        ));
    }
    for (slot, point, ident) in choices {
        let p = perform(ar, id, slot, point, ident, now);
        if !p.is_empty() {
            return p;
        }
    }
    if distance <= basic_range
        && ar
            .geometry
            .wall_contact(pos, dest, 0.0, &exclude, false)
            .is_none()
    {
        return perform(ar, id, 0, dest, target.id, now);
    }
    vec![]
}

/// `bot_ai.tick(arena, now)` (legacy policy).
pub fn tick(ar: &mut Arena, now: i64) -> Packets {
    let mut packets = Vec::new();
    ar.bots.tick_seq += 1;
    let seq = ar.bots.tick_seq;
    ar.bots.repaths_this_tick = 0;
    for id in ar.ids() {
        if !ar.has(id) {
            continue;
        }
        let a = ar.a(id);
        if a.human() || !a.alive() || (a.info.npc() && !special_npc(ar, id)) {
            continue;
        }
        let stagger = (id % 4) as i64 * 75;
        // dict(...) argument of setdefault is evaluated every tick (consumes RNG).
        let jitter = ar.rng.randint(0, 120);
        let gen = ar.a(id).generation;
        ar.bots.brains.entry(id).or_insert_with(|| Brain {
            generation: gen,
            notice_at: now + 180 + stagger + jitter,
            ..Default::default()
        });
        if ar.bots.brains[&id].generation != gen {
            ar.bots.brains.insert(
                id,
                Brain {
                    generation: gen,
                    notice_at: now + 200 + stagger,
                    ..Default::default()
                },
            );
        }
        let notice_at = ar.bots.brains[&id].notice_at;
        let due = now >= notice_at && ((seq + id as i64) % 3 == 0 || now - notice_at >= 150);
        if due {
            let seen = ar.bots.brains[&id].observations.clone();
            let is_elite = policy::is_elite(ar, id);
            if is_elite {
                packets.extend(elite::decide(ar, id, &seen, now));
                if ar.pk.as_ref().map_or(false, |p| p.finished) {
                    break;
                }
                elite::execution_prepare(ar, id, &seen, now);
            } else {
                packets.extend(decide(ar, id, &seen, now));
            }
            let has_guild_loadout = ar
                .a(id)
                .info
                .guild
                .as_object()
                .map_or(false, |m| !m.is_empty())
                && ar
                    .a(id)
                    .info
                    .extra
                    .get("bot_loadout_version")
                    .and_then(|v| v.as_i64())
                    .map_or(false, |v| v != 0);
            if has_guild_loadout {
                packets.extend(guild_ai::decide(ar, id, &seen, now));
            }
            if is_elite {
                if ar.pk.as_ref().map_or(false, |p| p.finished) {
                    break;
                }
                elite::evade(ar, id, now);
            } else if !special_npc(ar, id) {
                evade(ar, id, now);
            }
            if ar.geometry.id == 170 {
                let winds = ar.bots.brains[&id].winds.clone();
                if let Some(dest) = super::modes::quicksand::evade(ar, id, &winds, now) {
                    let b = ar.bots.brains.get_mut(&id).unwrap();
                    b.goal = Some(dest);
                    b.repath_at = 0;
                }
                let obs = super::modes::quicksand::observe(ar, id, now);
                ar.bots.brains.get_mut(&id).unwrap().winds = obs;
            }
            if ar.geometry.id == 40 {
                let vents = ar.bots.brains[&id].vents.clone();
                let goal = ar.bots.brains[&id]
                    .goal
                    .unwrap_or_else(|| ar.a(id).position_at(now));
                if let Some(dest) = ar
                    .modes
                    .death_city
                    .as_ref()
                    .and_then(|dc| dc.evade(ar, id, &vents, goal, now))
                {
                    let b = ar.bots.brains.get_mut(&id).unwrap();
                    b.goal = Some(dest);
                    b.repath_at = 0;
                }
                let obs = ar
                    .modes
                    .death_city
                    .as_ref()
                    .map(|dc| dc.observe(ar, id, now))
                    .unwrap_or_default();
                ar.bots.brains.get_mut(&id).unwrap().vents = obs;
            }
            let prev = ar.bots.brains[&id].observations.clone();
            let obs = if is_elite {
                elite::observe(ar, id, &prev, now)
            } else {
                observe(ar, id, &prev, now)
            };
            let bullets = observe_bullets(ar, id, now);
            let next = now + ar.rng.randint(260, if is_elite { 340 } else { 420 });
            let b = ar.bots.brains.get_mut(&id).unwrap();
            b.observations = obs;
            b.bullets = bullets;
            b.notice_at = next;
        }
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            break;
        }
        if ar.bots.brains[&id].pro_fire_plan.is_some() {
            packets.extend(elite::execution_tick(ar, id, now));
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                break;
            }
        }
        if let Some(goal) = ar.bots.brains[&id].goal {
            packets.extend(walk(ar, id, goal, now));
        }
    }
    packets
}
