//! Exact port of `d:\BANGBANG\server\bot_elite.py`, `bot_engagement.py`, and `bot_execution.py`:
//! PRO / `elite_v1` tactical policy, contact refinement, engagement spacing/disengage,
//! held-fire execution, and coarse projectile evasion.

use super::super::arena::{Arena, DIRECTIONS};
use super::super::data::{buff, skill, RowExt};
use super::super::geometry::{dist, point_at, pyround, rect_contact, Rect, P};
use super::super::modes::death::{DeathState, RADIUS as DEATH_RADIUS};
use super::super::modes::escort;
use super::super::modes::occupy::RADIUS as OCCUPY_RADIUS;
use super::super::num::{to_f64, Dec, School};
use super::super::protocol::Packets;
use super::policy::is_elite;
use super::teamwork::{self, EliteOrder};
use super::{obstacles, pro_hazards, Brain, Navigation, Obs};
use std::collections::{HashMap, HashSet};

pub const MIN_REACTION_MS: i64 = 180;
pub const MAX_CONTACT_AGE_MS: i64 = 1000;
pub const BASE_MAPS: &[i64] = &[12, 14, 50, 169];
pub const SURVIVAL_MAPS: &[i64] = &[30, 40];
pub const HOLD_TASKS: &[&str] = &["flag_hold", "bomb_escort", "bomb_intercept", "escort"];
pub const LOCAL_LEGACY_MAPS: &[i64] = &[1, 4, 17, 18, 19, 20, 21, 34, 35, 36];

pub const PROJECTILE_GUARDS: &[i64] = &[
    332206, 386111, 351401, 323401, 382121, 334212, 341401, 318402,
];

/// Transient synchronous context for PRO slot-0 projectile-guard check in `perform()`.
#[derive(Clone, Debug)]
pub struct ProCastContext {
    pub sample: Obs,
    pub cursor: P,
    pub observed_at: i64,
}

/// Latched held-fire plan (`bot_execution.py`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ProFirePlan {
    pub generation: u32,
    pub contact: Obs,
    pub cursor: P,
    pub observed_at: i64,
    pub retreat: bool,
    #[serde(default)]
    pub contacts: Vec<Obs>,
}

#[inline]
fn ratio(ar: &Arena, id: u32) -> f64 {
    let a = ar.a(id);
    if a.max_hp == Dec::ZERO {
        return 0.0;
    }
    (a.hp / a.max_hp).to_string().parse::<f64>().unwrap_or(0.0)
}

#[inline]
fn is_tank(sample: &Obs) -> bool {
    !sample.objective
}

#[inline]
fn has_pending_action(ar: &Arena, id: u32, now: i64) -> bool {
    let a = ar.a(id);
    a.kit.bot_has_pending_action(ar, id)
        || a.ext.dracula_ritual.is_some()
        || a.ext.caocao_hostage.is_some()
        || now < a.forced_until
        || a.motion.map_or(false, |m| m.3 > now && a.motion_kind != 0)
}

#[inline]
fn set_goal(brain: &mut Brain, goal: P) {
    brain.goal = Some((pyround(goal.0) as f64, pyround(goal.1) as f64));
}

#[inline]
fn refresh_route(brain: &mut Brain, previous: Option<P>) {
    if let Some(g) = brain.goal {
        if previous.map_or(true, |p| dist(p, g) > 96.0) {
            brain.repath_at = 0;
        }
    }
}

/// Filter delayed observations to `[MIN_REACTION_MS, MAX_CONTACT_AGE_MS]`.
pub fn mature_contacts(seen: &[Obs], now: i64) -> Vec<Obs> {
    seen.iter()
        .filter(|s| {
            let age = now - s.observed_at;
            (MIN_REACTION_MS..=MAX_CONTACT_AGE_MS).contains(&age)
        })
        .cloned()
        .collect()
}

/// Exact port of `bot_elite.observe(arena, actor, brain, now)`.
pub fn observe(ar: &mut Arena, id: u32, previous: &[Obs], now: i64) -> Vec<Obs> {
    let mut seen = super::observe(ar, id, previous, now);
    let prev_map: HashMap<u32, &Obs> = previous.iter().map(|s| (s.id, s)).collect();
    for sample in &mut seen {
        let target = ar.a(sample.id);
        sample.elite_tank_id = if target.info.npc() {
            None
        } else {
            Some(target.info.tank_id)
        };
        sample.elite_range = target
            .stats
            .get("nFireRange")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(420);
        let shield_sum: Dec = target
            .shields
            .iter()
            .filter(|s| s.expires_ms > now)
            .map(|s| s.remaining)
            .sum();
        sample.elite_shield = if target.max_hp > Dec::ZERO {
            to_f64(shield_sum / target.max_hp).min(2.0)
        } else {
            0.0
        };
        sample.elite_guarded = ar.damage_immune(sample.id, School::Physical, now, false)
            && ar.damage_immune(sample.id, School::Energy, now, false);

        let mut control_ms = 0i64;
        let mut projectile_guard_ms = 0i64;
        let tid = sample.id;
        let t_tank_id = target.info.tank_id;
        for (&(owner, template), &(_, end)) in &ar.active_buffs {
            if owner != tid || end <= now {
                continue;
            }
            if let Some(row) = buff(template) {
                if matches!(row.i("nEffectType"), 30 | 36 | 62) {
                    control_ms = control_ms.max((end - now).min(3000));
                }
            }
            if PROJECTILE_GUARDS.contains(&template)
                && (template != 386111 || matches!(t_tank_id, 10000111 | 10000055))
            {
                projectile_guard_ms = projectile_guard_ms.max((end - now).min(10000));
            }
        }
        sample.elite_control_ms = control_ms;
        sample.elite_projectile_guard_ms = projectile_guard_ms;

        let mut stability = 0.85;
        if let Some(old) = prev_map.get(&sample.id) {
            if old.generation == sample.generation {
                let (vx, vy) = sample.velocity;
                let (ox, oy) = old.velocity;
                let speed = vx.hypot(vy);
                let prior_speed = ox.hypot(oy);
                if speed > 20.0 && prior_speed > 20.0 {
                    let alignment = ((vx * ox + vy * oy) / (speed * prior_speed)).clamp(-1.0, 1.0);
                    stability = 0.65 + 0.35 * alignment.max(0.0);
                } else if speed <= 20.0 && prior_speed <= 20.0 {
                    stability = 1.0;
                }
            }
        }
        sample.elite_track_stability = stability;
    }
    pro_hazards::observe(ar, id, now);
    seen
}

/// Exact port of `bot_elite.aim(arena, actor, sample, now)`.
pub fn aim(ar: &mut Arena, id: u32, sample: &Obs, now: i64) -> P {
    let pos = ar.a(id).position_at(now);
    let distance = dist(pos, sample.pos);
    let age = ((now - sample.observed_at) as f64 / 1000.0).clamp(0.0, 0.5);
    let travel = (distance / 1100.0).min(0.40);
    let mut horizon = (age + travel).min(0.55) * ar.rng.uniform(0.75, 0.95);
    let (mut vx, mut vy) = sample.velocity;
    let speed = vx.hypot(vy);
    if speed > 400.0 {
        vx = vx * 400.0 / speed;
        vy = vy * 400.0 / speed;
    }
    if sample.elite_control_ms > now - sample.observed_at + 120 {
        horizon *= 0.15;
    }
    let error = ar.rng.gauss(0.0, 5.0 + distance * 0.014);
    let angle = (sample.pos.1 - pos.1).atan2(sample.pos.0 - pos.0);
    let dest = (
        sample.pos.0 + vx * horizon - angle.sin() * error,
        sample.pos.1 + vy * horizon + angle.cos() * error,
    );
    ar.geometry.clamp_tank_position(dest)
}

/// Exact port of `bot_elite._basic_profile(actor, now)`.
pub fn basic_profile(ar: &Arena, id: u32, now: i64) -> Option<(i64, f64, f64)> {
    match ar.a(id).kit.name() {
        "GundamActions" => Some((302600, 2.0, 0.0)),
        "IronManActions" => Some((363100, 1.0, 0.0)),
        "CaptainActions" => Some((323100, 1.0, 0.0)),
        "MermaidActions" => Some((340100, 1.0, 0.0)),
        "PandaActions" => Some((301100, 1.0, 0.0)),
        "ChopperActions" => Some((304100, 1.0, 0.0)),
        "TeddyActions" => Some((306100, 1.0, 0.0)),
        "LegolasActions" => Some((315100, 1.5, 0.0)),
        "ThorActions" => Some((313100, 1.0, 0.0)),
        "HuluActions" => Some((311100, 1.0, 0.0)),
        "AthenaActions" => Some((359100, 1.0, 0.0)),
        "GilgameshActions" => Some((362100, 1.0, 0.0)),
        "HikariActions" => Some((382100, 1.0, 0.0)),
        "ElsaActions" => Some((381100, 1.0, 0.0)),
        "ThuyTinhActions" => Some((353100, 1.0, 0.0)),
        "SwordGodActions" => Some((355100, 1.0, 0.0)),
        "NoelActions" => Some((329100, 1.0, 0.0)),
        "CaoCaoActions" => Some((366100, 1.0, 0.0)),
        "TsubasaActions" => Some((386100, 1.5, 0.0)),
        "ZoroActions" => Some((351100, 1.0, 0.0)),
        "DarkKnightActions" => Some((305100, 1.5, 0.0)),
        "StoneGodActions" => Some((384100, 1.0, 0.0)),
        "MulanActions" => Some((374100, 1.0, 0.0)),
        "ThachSanhActions" => Some((
            if ar.has_buff(id, 338302, now) {
                338311
            } else {
                338100
            },
            1.5,
            0.0,
        )),
        _ => None,
    }
}

/// Exact port of `bot_elite.basic_target_open(sample, now, actor)`.
pub fn basic_target_open(ar: &Arena, id: Option<u32>, sample: &Obs, now: i64) -> bool {
    let age = now - sample.observed_at;
    if !(MIN_REACTION_MS..=MAX_CONTACT_AGE_MS).contains(&age) {
        return false;
    }
    if let Some(actor_id) = id {
        match basic_profile(ar, actor_id, now) {
            None => return true,
            Some((tpl, _, _)) if tpl == 0 => return true,
            _ => {}
        }
    }
    sample.elite_projectile_guard_ms <= age
}

fn intercept_time(delta: P, velocity: P, speed: f64) -> f64 {
    let (dx, dy) = delta;
    let (vx, vy) = velocity;
    let a = vx * vx + vy * vy - speed * speed;
    let b = 2.0 * (dx * vx + dy * vy);
    let c = dx * dx + dy * dy;
    if a.abs() < 1e-6 {
        return if b < -1e-6 {
            (-c / b).clamp(0.0, 0.75)
        } else {
            (c.sqrt() / speed.max(1.0)).min(0.75)
        };
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return (c.sqrt() / speed.max(1.0)).min(0.75);
    }
    let root = disc.sqrt();
    let t1 = (-b - root) / (2.0 * a);
    let t2 = (-b + root) / (2.0 * a);
    let mut best = f64::INFINITY;
    if t1 >= 0.0 {
        best = best.min(t1);
    }
    if t2 >= 0.0 {
        best = best.min(t2);
    }
    if best.is_finite() {
        best.min(0.75)
    } else {
        (c.sqrt() / speed.max(1.0)).min(0.75)
    }
}

/// Exact port of `bot_elite.basic_aim(arena, actor, sample, now)`.
pub fn basic_aim(ar: &mut Arena, id: u32, sample: &Obs, now: i64) -> P {
    let mut profile = basic_profile(ar, id, now);
    if profile.is_none() && ar.a(id).kit.name() == "MedusaActions" {
        profile = Some((333100, 1.0, 0.0));
    }
    let Some((template, multiplier, windup)) = profile else {
        return aim(ar, id, sample, now);
    };
    let start = ar.a(id).position_at(now);
    let age = ((now - sample.observed_at) as f64 / 1000.0).clamp(0.0, 0.8);
    let (mut vx, mut vy) = sample.velocity;
    let speed = vx.hypot(vy);
    if speed > 400.0 {
        vx = vx * 400.0 / speed;
        vy = vy * 400.0 / speed;
    }
    let stability = sample.elite_track_stability.clamp(0.65, 1.0);
    vx *= stability;
    vy *= stability;
    let observed = sample.pos;
    let current = (observed.0 + vx * age, observed.1 + vy * age);
    let travel = if template != 0 {
        let Some(row) = skill(template) else {
            return aim(ar, id, sample, now);
        };
        let life = row.i("iLifeTime");
        let fly_range = row.i("iFlyRange");
        if life <= 0 || fly_range <= 0 {
            return aim(ar, id, sample, now);
        }
        let spd_mult = (1.0 + to_f64(ar.attr_bonus(id, &[23], now))).max(0.01);
        let own_speed =
            pyround(fly_range as f64 * 1000.0 / life as f64 * multiplier * spd_mult).max(1) as f64;
        intercept_time(
            (current.0 - start.0, current.1 - start.1),
            (vx, vy),
            own_speed,
        )
    } else {
        0.0
    };
    let mut horizon = (age + windup + travel).min(1.0);
    let controlled = sample.elite_control_ms as f64 / 1000.0;
    if controlled != 0.0 {
        horizon = (horizon - controlled).max(0.0) * 0.5;
    }
    horizon *= 0.5 * ar.rng.uniform(0.92, 1.02);
    let point = (observed.0 + vx * horizon, observed.1 + vy * horizon);
    let distance = dist(start, observed);
    let error = ar.rng.gauss(0.0, 4.0 + distance * 0.008);
    let angle = (point.1 - start.1).atan2(point.0 - start.0);
    let point = (point.0 - angle.sin() * error, point.1 + angle.cos() * error);
    ar.geometry.clamp_tank_position(point)
}

/// Exact port of `bot_elite.pressure(pos, allies, tanks, now)`.
pub fn pressure(ar: &Arena, pos: P, allies: &[u32], tanks: &[Obs], now: i64) -> (f64, f64) {
    let friendly: f64 = allies
        .iter()
        .map(|&aid| {
            (0.35 + 0.85 * ratio(ar, aid))
                * (1.0 - dist(pos, ar.a(aid).position_at(now)) / 720.0).max(0.0)
        })
        .sum();
    let hostile: f64 = tanks
        .iter()
        .map(|s| {
            let cc_factor = if s.elite_control_ms > now - s.observed_at + 180 {
                0.65
            } else {
                1.0
            };
            (0.35 + 0.85 * s.hp) * (1.0 - dist(pos, s.pos) / 720.0).max(0.0) * cc_factor
        })
        .sum();
    (friendly, hostile)
}

fn guard_preference_context(
    ar: &Arena,
    id: u32,
    candidates: &[Obs],
    now: i64,
) -> HashSet<(u32, u32)> {
    let Some((tpl, _, _)) = basic_profile(ar, id, now) else {
        return HashSet::new();
    };
    if tpl == 0 || has_pending_action(ar, id, now) {
        return HashSet::new();
    }
    let contacts = mature_contacts(candidates, now);
    let guarded: HashSet<(u32, u32)> = contacts
        .iter()
        .filter(|s| !s.elite_guarded && s.elite_projectile_guard_ms - (now - s.observed_at) > 180)
        .map(|s| (s.id, s.generation))
        .collect();
    if guarded.is_empty() {
        return guarded;
    }
    let reach = super::basic_range(ar, id, now);
    let pos = ar.a(id).position_at(now);
    for s in &contacts {
        if guarded.contains(&(s.id, s.generation))
            || s.elite_guarded
            || s.elite_projectile_guard_ms > now - s.observed_at
            || dist(pos, s.pos) > reach
        {
            continue;
        }
        let exclude: Vec<Rect> = s.turret_rect.into_iter().collect();
        if ar
            .geometry
            .wall_contact(pos, s.pos, 0.0, &exclude, false)
            .is_none()
        {
            return guarded;
        }
    }
    HashSet::new()
}

#[allow(clippy::too_many_arguments)]
fn target_score(
    ar: &Arena,
    id: u32,
    lock_target: Option<u32>,
    lock_gen: Option<u32>,
    lock_until: i64,
    sample: &Obs,
    allies: &[u32],
    order: &EliteOrder,
    now: i64,
    guarded: &HashSet<(u32, u32)>,
) -> (f64, u32) {
    let pos = ar.a(id).position_at(now);
    let distance = dist(pos, sample.pos);
    let mut score = distance * 0.72 + sample.hp * 240.0 + sample.elite_shield * 150.0;
    if sample.elite_guarded {
        score += 560.0;
    }
    if guarded.contains(&(sample.id, sample.generation)) {
        score += 360.0;
    }
    if order.focus == Some(sample.id) && order.focus_generation == Some(sample.generation) {
        score -= 240.0;
    }
    if lock_target == Some(sample.id) && lock_gen == Some(sample.generation) && now < lock_until {
        score -= 85.0;
    }
    if sample.hp <= 0.23 {
        score -= 140.0;
    }
    if sample.elite_control_ms > now - sample.observed_at + 120 {
        score -= 90.0;
    }
    if is_tank(sample) {
        let mut max_peel = 0.0_f64;
        let mut any_endangered = false;
        let mut nearby_friends = 0usize;
        for &aid in allies {
            let apos = ar.a(aid).position_at(now);
            if dist(apos, sample.pos) <= 420.0 {
                nearby_friends += 1;
            }
            if aid != id {
                let r = ratio(ar, aid);
                if r < 0.55 && dist(apos, sample.pos) < 264.0 {
                    any_endangered = true;
                    max_peel = max_peel.max((1.0 - r) * 250.0);
                }
            }
        }
        if any_endangered {
            score -= max_peel;
        }
        score -= nearby_friends.min(3) as f64 * 30.0;
        if order.role == "skirmisher" && sample.elite_range >= 450 {
            score -= 45.0;
        }
    }
    if !matches!(order.task.as_str(), "skirmish" | "regroup") {
        score += (dist(order.goal, sample.pos) - 200.0).max(0.0) * 0.28;
    }
    (score, sample.id)
}

fn select_target(
    ar: &mut Arena,
    id: u32,
    candidates: &[Obs],
    allies: &[u32],
    order: &EliteOrder,
    now: i64,
) -> Option<Obs> {
    if candidates.is_empty() {
        let b = ar.bots.brains.get_mut(&id).unwrap();
        b.target = None;
        b.elite_target_generation = None;
        b.elite_target_until = 0;
        return None;
    }
    let (lock_t, lock_g, lock_u) = {
        let b = &ar.bots.brains[&id];
        (b.target, b.elite_target_generation, b.elite_target_until)
    };
    let guarded = guard_preference_context(ar, id, candidates, now);
    let target = candidates
        .iter()
        .min_by(|a, b| {
            let sa = target_score(
                ar, id, lock_t, lock_g, lock_u, a, allies, order, now, &guarded,
            );
            let sb = target_score(
                ar, id, lock_t, lock_g, lock_u, b, allies, order, now, &guarded,
            );
            sa.0.total_cmp(&sb.0).then(sa.1.cmp(&sb.1))
        })
        .unwrap()
        .clone();
    let b = ar.bots.brains.get_mut(&id).unwrap();
    if (b.target, b.elite_target_generation) != (Some(target.id), Some(target.generation)) {
        b.elite_target_until = now + 650;
    }
    b.target = Some(target.id);
    b.elite_target_generation = Some(target.generation);
    Some(target)
}

fn survival_goal_point(ar: &Arena, id: u32) -> P {
    let angle = (id % 5) as f64 * std::f64::consts::TAU / 5.0;
    let c = DeathState::center(ar.geometry.id);
    let point = (
        pyround(c.0 + 130.0 * angle.cos()) as f64,
        pyround(c.1 + 130.0 * angle.sin()) as f64,
    );
    if ar.geometry.can_walk_to(point) {
        point
    } else {
        c
    }
}

fn retreat_goal(
    ar: &Arena,
    id: u32,
    allies: &[u32],
    tanks: &[Obs],
    order_goal: Option<P>,
    now: i64,
) -> P {
    let pos = ar.a(id).position_at(now);
    if SURVIVAL_MAPS.contains(&ar.geometry.id) {
        return survival_goal_point(ar, id);
    }
    let friends: Vec<u32> = allies
        .iter()
        .copied()
        .filter(|&aid| aid != id && ratio(ar, aid) > 0.38)
        .collect();
    if !friends.is_empty() {
        let friend = friends
            .into_iter()
            .min_by(|&a, &b| {
                let score = |aid: u32| {
                    let pt = ar.a(aid).position_at(now);
                    let danger: f64 = tanks
                        .iter()
                        .map(|s| (360.0 - dist(pt, s.pos)).max(0.0))
                        .sum();
                    (dist(pos, pt) + danger * 1.3 - ratio(ar, aid) * 180.0, aid)
                };
                let sa = score(a);
                let sb = score(b);
                sa.0.total_cmp(&sb.0).then(sa.1.cmp(&sb.1))
            })
            .unwrap();
        let fpos = ar.a(friend).position_at(now);
        let mut goal = fpos;
        if !tanks.is_empty() {
            let nearest = tanks
                .iter()
                .min_by(|a, b| dist(goal, a.pos).total_cmp(&dist(goal, b.pos)))
                .unwrap();
            let d = dist(goal, nearest.pos).max(1.0);
            goal = point_at(goal, nearest.pos, -144.0 / d);
        }
        goal = ar.geometry.clamp_tank_position(goal);
        if ar.geometry.can_walk_to(goal) {
            return goal;
        }
        return fpos;
    }
    if !tanks.is_empty() {
        let threat = tanks
            .iter()
            .min_by(|a, b| dist(pos, a.pos).total_cmp(&dist(pos, b.pos)))
            .unwrap();
        let d = dist(pos, threat.pos).max(1.0);
        let pt = ar
            .geometry
            .clamp_tank_position(point_at(pos, threat.pos, -216.0 / d));
        if ar.geometry.can_walk_to(pt) {
            return pt;
        }
    }
    order_goal.unwrap_or_else(|| ar.geometry.spawn(ar.a(id).camp, 0, true))
}

/// Exact port of `bot_engagement.spacing_range`.
pub fn spacing_range(
    ar: &Arena,
    id: u32,
    target: &Obs,
    order: &EliteOrder,
    desired: f64,
    now: i64,
) -> f64 {
    if !is_elite(ar, id) {
        return desired;
    }
    if !matches!(order.task.as_str(), "skirmish" | "clear_path" | "survive")
        || target.objective
        || has_pending_action(ar, id, now)
    {
        return desired;
    }
    let a = ar.a(id);
    let tank = a.info.tank_id;
    for slot in [1u8, 2, 10] {
        if ar.skill_sealed(id, slot, now) {
            continue;
        }
        if a.cooldowns.get(&slot).copied().unwrap_or(now + 1000) <= now + 350 {
            return desired;
        }
        let recast = (tank == 10000075 && slot == 1 && ar.has_buff(id, 349204, now))
            || (tank == 10000110 && slot == 2 && a.kit.bot_charge_started_at(ar, id).is_some())
            || a.kit.bot_recast(ar, id, slot, now);
        if recast {
            return desired;
        }
    }
    let reach = super::basic_range(ar, id, now);
    if reach < desired + 120.0 {
        return desired;
    }
    (reach - 45.0).min(desired + 180.0)
}

/// Exact port of `bot_engagement.prepare`.
pub fn engagement_prepare(
    ar: &mut Arena,
    id: u32,
    seen: &[Obs],
    target: &Obs,
    retreat: bool,
    recovering: bool,
    now: i64,
) -> bool {
    if !is_elite(ar, id) || !LOCAL_LEGACY_MAPS.contains(&ar.geometry.id) {
        return retreat;
    }
    if let Some(b) = ar.bots.brains.get_mut(&id) {
        b.pro_isolated_contact = false;
    }
    let a = ar.a(id);
    if retreat
        || recovering
        || !a.alive()
        || ar.blocked(id, "move", now)
        || has_pending_action(ar, id, now)
    {
        return retreat;
    }
    let contacts: Vec<Obs> = mature_contacts(seen, now)
        .into_iter()
        .filter(|s| !s.objective)
        .collect();
    let pos = a.position_at(now);
    let threats: Vec<&Obs> = contacts
        .iter()
        .filter(|s| dist(pos, s.pos) <= 600.0)
        .collect();
    if threats.len() < 2 {
        return retreat;
    }
    let camp = a.camp;
    let allies: Vec<u32> = ar
        .actors
        .values()
        .filter(|f| f.camp == camp && f.id != id && f.alive() && !f.info.npc())
        .map(|f| f.id)
        .collect();
    let mut all_plus_self = vec![id];
    all_plus_self.extend_from_slice(&allies);
    let contact_refs: Vec<&Obs> = contacts.iter().collect();
    if ratio(ar, id) < 0.4 && super::useful_last_stand(ar, id, &all_plus_self, &contact_refs, now) {
        return retreat;
    }
    let ready: Vec<u32> = allies
        .into_iter()
        .filter(|&fid| {
            ratio(ar, fid) >= 0.35
                && !ar.blocked(fid, "attack", now)
                && ar
                    .bots
                    .brains
                    .get(&fid)
                    .map_or(true, |b| b.repair_goal.is_none())
        })
        .collect();
    if ready
        .iter()
        .any(|&fid| dist(pos, ar.a(fid).position_at(now)) <= 420.0)
    {
        return retreat;
    }
    if ready
        .iter()
        .any(|&fid| dist(target.pos, ar.a(fid).position_at(now)) <= 480.0)
    {
        return retreat;
    }
    if target.hp <= 0.18 && dist(pos, target.pos) <= 220.0 {
        return retreat;
    }
    let cur_goal = ar.bots.brains.get(&id).and_then(|b| b.goal).unwrap_or(pos);
    let goal = retreat_goal(ar, id, &ready, &contacts, Some(cur_goal), now);
    let rounded = (pyround(goal.0) as f64, pyround(goal.1) as f64);
    let b = ar.bots.brains.get_mut(&id).unwrap();
    let old_goal = b.goal;
    b.goal = Some(rounded);
    if old_goal.map_or(true, |og| dist(og, rounded) > 96.0) {
        b.repath_at = 0;
    }
    b.pro_isolated_contact = true;
    true
}

fn contagion_friends(ar: &Arena, id: u32, allies: &[u32], order: &EliteOrder, now: i64) -> Vec<P> {
    if !matches!(order.task.as_str(), "skirmish" | "clear_path")
        || ar.blocked(id, "move", now)
        || has_pending_action(ar, id, now)
    {
        return vec![];
    }
    let spreading = ar.has_buff(id, 368103, now) || ar.has_buff(id, 368312, now);
    let camp = ar.a(id).camp;
    allies
        .iter()
        .copied()
        .filter(|&aid| {
            aid != id
                && ar.a(aid).alive()
                && ar.a(aid).camp == camp
                && (spreading || ar.has_buff(aid, 368103, now) || ar.has_buff(aid, 368312, now))
        })
        .map(|aid| ar.a(aid).position_at(now))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn combat_goal(
    ar: &Arena,
    id: u32,
    allies: &[u32],
    tanks: &[Obs],
    target: &Obs,
    order: &EliteOrder,
    desired: f64,
    blocked: bool,
    now: i64,
) -> P {
    let desired = spacing_range(ar, id, target, order, desired, now);
    let pos = ar.a(id).position_at(now);
    let distance = dist(pos, target.pos);
    let task = order.task.as_str();
    let objective = order.goal;
    if HOLD_TASKS.contains(&task) {
        return objective;
    }
    if task == "regroup" && distance > 240.0 {
        return objective;
    }
    let leash = if order.target_radius > 0.0 {
        order.target_radius
    } else {
        720.0
    };
    if !matches!(task, "skirmish" | "base_push" | "clear_path")
        && (dist(target.pos, objective) > leash
            || (dist(pos, objective) > 300.0 && distance > 300.0))
    {
        return objective;
    }

    let friends: Vec<P> = allies
        .iter()
        .copied()
        .filter(|&aid| aid != id)
        .map(|aid| ar.a(aid).position_at(now))
        .collect();
    let contagious = contagion_friends(ar, id, allies, order, now);
    let crowded = friends.iter().any(|&p| dist(pos, p) < 88.0)
        || contagious.iter().any(|&p| dist(pos, p) < 180.0);
    let threats_close = tanks
        .iter()
        .any(|s| dist(pos, s.pos) < 260.0_f64.min(desired - 70.0));
    if !blocked && (distance - desired).abs() < 65.0 && !crowded && !threats_close {
        return pos;
    }

    let angle = (pos.1 - target.pos.1).atan2(pos.0 - target.pos.0);
    let turn = if id % 2 == 1 { 1.0 } else { -1.0 };
    let radius = desired.max(84.0);
    let mut points = Vec::new();
    for offset_ang in [0.0, turn * 0.28, -turn * 0.28, turn * 0.56, -turn * 0.56] {
        let p = ar.geometry.clamp_tank_position((
            target.pos.0 + (angle + offset_ang).cos() * radius,
            target.pos.1 + (angle + offset_ang).sin() * radius,
        ));
        if !ar.geometry.can_walk_to(p) {
            continue;
        }
        if !matches!(task, "skirmish" | "base_push" | "clear_path" | "regroup")
            && dist(p, objective) > leash
        {
            continue;
        }
        points.push(p);
    }
    if points.is_empty() {
        return if blocked && matches!(task, "skirmish" | "base_push" | "clear_path") {
            target.pos
        } else {
            objective
        };
    }

    if blocked {
        let clear: Vec<P> = points
            .iter()
            .copied()
            .filter(|&pt| {
                dist(pos, pt) >= 48.0
                    && ar
                        .geometry
                        .wall_contact(pt, target.pos, 0.0, &[], false)
                        .is_none()
            })
            .collect();
        if clear.is_empty() {
            return if matches!(task, "skirmish" | "base_push" | "clear_path") {
                target.pos
            } else {
                objective
            };
        }
        points = clear;
    }

    if contagious.iter().any(|&f| dist(pos, f) < 180.0) {
        let exposure = |pt: P| -> f64 {
            contagious
                .iter()
                .map(|&f| (180.0 - dist(pt, f)).max(0.0))
                .sum()
        };
        let cur_exp = exposure(pos);
        let mut moving: Vec<P> = points
            .iter()
            .copied()
            .filter(|&pt| dist(pos, pt) >= 48.0 && exposure(pt) < cur_exp)
            .collect();
        let closest = *contagious
            .iter()
            .min_by(|&&a, &&b| dist(pos, a).total_cmp(&dist(pos, b)))
            .unwrap();
        let away = (pos.1 - closest.1).atan2(pos.0 - closest.0);
        let water = ar.water_rects(now);
        for offset_ang in [0.0, turn * 0.28, -turn * 0.28, turn * 0.56, -turn * 0.56] {
            let proposed = ar.geometry.clamp_tank_position((
                pos.0 + (away + offset_ang).cos() * 96.0,
                pos.1 + (away + offset_ang).sin() * 96.0,
            ));
            let pt = ar.geometry.walk_end(pos, proposed, &water);
            if dist(pos, pt) >= 48.0 && exposure(pt) < cur_exp && ar.geometry.can_walk_to(pt) {
                moving.push(pt);
            }
        }
        if !moving.is_empty() {
            points = moving;
        }
    }

    let role_mult = if matches!(order.role.as_str(), "support" | "artillery") {
        1.5
    } else {
        0.7
    };
    let score = |pt: P| -> f64 {
        let mut spacing: f64 = friends
            .iter()
            .map(|&p| (100.0 - dist(pt, p)).max(0.0) * 4.0)
            .sum();
        spacing += contagious
            .iter()
            .map(|&p| ((180.0 - dist(pt, p)).max(0.0) - (100.0 - dist(pt, p)).max(0.0)) * 4.0)
            .sum::<f64>();
        let danger: f64 = tanks
            .iter()
            .filter(|s| s.id != target.id)
            .map(|s| (240.0 - dist(pt, s.pos)).max(0.0))
            .sum::<f64>()
            * role_mult;
        let line = if ar
            .geometry
            .wall_contact(pt, target.pos, 0.0, &[], false)
            .is_some()
        {
            160.0
        } else {
            0.0
        };
        let leash_cost = if !matches!(task, "skirmish" | "base_push" | "clear_path") {
            dist(pt, objective) * 0.18
        } else {
            0.0
        };
        dist(pos, pt) + spacing + danger + line + leash_cost
    };

    points
        .into_iter()
        .min_by(|&a, &b| score(a).total_cmp(&score(b)))
        .unwrap()
}

fn survival_constraint(ar: &mut Arena, id: u32, tanks: &[Obs], now: i64) {
    if !SURVIVAL_MAPS.contains(&ar.geometry.id) {
        return;
    }
    let gid = ar.geometry.id;
    let pos = ar.a(id).position_at(now);
    let camp = ar.a(id).camp;
    if !tanks.is_empty() {
        if ratio(ar, id) < 0.28 {
            if let Some(fp) = ar
                .actors
                .values()
                .filter(|a| a.id != id && a.alive() && a.camp == camp && !a.info.npc())
                .map(|a| a.position_at(now))
                .min_by(|a, b| dist(pos, *a).total_cmp(&dist(pos, *b)))
            {
                ar.bots.brains.get_mut(&id).unwrap().goal = Some(fp);
            }
        }
        if let Some(ref death) = ar.modes.death {
            if now >= death.collapse_at - 5000 {
                let c = DeathState::center(gid);
                let cur_goal = ar.bots.brains[&id].goal.unwrap_or(pos);
                if dist(cur_goal, c) > DEATH_RADIUS - 45.0 {
                    let sg = survival_goal_point(ar, id);
                    ar.bots.brains.get_mut(&id).unwrap().goal = Some(sg);
                }
            }
        }
    }
    if let Some(ref death) = ar.modes.death {
        if now >= death.collapse_at - 5000 {
            let c = DeathState::center(gid);
            let cur_goal = ar.bots.brains[&id].goal.unwrap_or(pos);
            if dist(cur_goal, c) > DEATH_RADIUS - 45.0 {
                let sg = survival_goal_point(ar, id);
                set_goal(ar.bots.brains.get_mut(&id).unwrap(), sg);
            }
        }
    }
}

fn flag_hold_arrival(ar: &mut Arena, id: u32, order: &EliteOrder, now: i64) -> Option<P> {
    let center = order.objective_center?;
    let a = ar.a(id);
    if order.task != "flag_hold"
        || a.kit.bot_has_channel_or_ready(ar, id)
        || a.motion.map_or(false, |m| m.3 > now && a.motion_kind != 0)
    {
        return None;
    }
    let pos = a.position_at(now);
    let goal = order.goal;
    if dist(pos, center) <= OCCUPY_RADIUS
        || dist(pos, goal) > 24.0
        || ar.blocked(id, "move", now)
        || ar.speed(id, now) <= 0
    {
        return None;
    }
    let camp = a.camp;
    let friends: Vec<P> = ar
        .actors
        .values()
        .filter(|x| {
            x.id != id
                && x.camp == camp
                && x.alive()
                && !x.info.flag("map_object")
                && !x.info.flag("cow_object")
                && !x.info.flag("bomb_cart")
                && !x.info.flag("totem")
        })
        .map(|x| x.position_at(now))
        .collect();
    let water = ar.water_rects(now);
    let legal_steps: Vec<P> = DIRECTIONS[..8]
        .iter()
        .map(|&(dx, dy)| (pos.0 + dx * 24.0, pos.1 + dy * 24.0))
        .filter(|&pt| {
            dist(pt, center) <= OCCUPY_RADIUS
                && friends.iter().all(|&f| dist(pt, f) >= 64.0)
                && ar.geometry.walk_end(pos, pt, &water) == pt
        })
        .collect();
    if legal_steps.is_empty() {
        return None;
    }
    if ar.bots.navigation.is_none() {
        ar.bots.navigation = Some(Navigation::new());
    }
    let mut nav = ar.bots.navigation.take().unwrap();
    let grid = (
        pyround((center.0 - 12.0) / 24.0) * 24 + 12,
        pyround((center.1 - 12.0) / 24.0) * 24 + 12,
    );
    let mut candidates = Vec::new();
    for dx in -3..=3 {
        for dy in -3..=3 {
            let p = ((grid.0 + dx * 24) as f64, (grid.1 + dy * 24) as f64);
            if dist(p, center) <= OCCUPY_RADIUS
                && dist(p, pos) >= 20.0
                && nav.clear(&ar.geometry, p, p)
                && friends.iter().all(|&f| dist(p, f) >= 64.0)
            {
                candidates.push(p);
            }
        }
    }
    candidates.sort_by(|&a, &b| {
        dist(a, goal)
            .total_cmp(&dist(b, goal))
            .then(dist(a, center).total_cmp(&dist(b, center)))
            .then(a.0.total_cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
    });
    let avoid = now < ar.bots.brains[&id].avoid_allies_until;
    let blockers: Vec<P> = if avoid {
        friends
            .iter()
            .copied()
            .filter(|&p| dist(p, pos) < 240.0)
            .collect()
    } else {
        vec![]
    };
    let next_step = |waypoint: P| -> Option<P> {
        let mut choices: Vec<(f64, usize, P)> = DIRECTIONS[..8]
            .iter()
            .enumerate()
            .map(|(i, &(dx, dy))| {
                let p = (pos.0 + 24.0 * dx, pos.1 + 24.0 * dy);
                (dist(p, waypoint), i, p)
            })
            .collect();
        choices.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let cur = dist(pos, waypoint);
        choices
            .into_iter()
            .find(|&(d, _, p)| d < cur && ar.geometry.walk_end(pos, p, &water) == p)
            .map(|(_, _, p)| p)
    };
    let mut found = None;
    for point in candidates {
        let mut path = nav.path(&ar.geometry, pos, point, &[], &blockers);
        while !path.is_empty() && dist(pos, path[0]) < 18.0 {
            path.remove(0);
        }
        if path.is_empty() {
            continue;
        }
        let mut step = next_step(path[0]);
        if step.is_none() && path.len() > 1 && dist(pos, path[0]) < 24.0 {
            step = next_step(path[1]);
        }
        if let Some(st) = step {
            if legal_steps.contains(&st) {
                found = Some(point);
                break;
            }
        }
    }
    ar.bots.navigation = Some(nav);
    found
}

fn base_target_objective(
    ar: &Arena,
    id: u32,
    order: &EliteOrder,
    nearby: &[Obs],
    objective: (String, P),
    now: i64,
) -> (String, P) {
    let Some(center) = order.objective_center else {
        return objective;
    };
    if order.task != "base_defend" {
        return objective;
    }
    let threats: Vec<Obs> = mature_contacts(nearby, now)
        .into_iter()
        .filter(|s| !s.barrier && !s.structure && dist(s.pos, center) < 660.0)
        .collect();
    if threats.is_empty() {
        return objective;
    }
    let pos = ar.a(id).position_at(now);
    let threat = threats
        .into_iter()
        .min_by(|a, b| {
            dist(pos, a.pos)
                .total_cmp(&dist(pos, b.pos))
                .then(a.id.cmp(&b.id))
        })
        .unwrap();
    (objective.0, threat.pos)
}

fn finishing_cart(ar: &Arena, id: u32, order: &EliteOrder, now: i64) -> bool {
    let a = ar.a(id);
    let b = &ar.bots.brains[&id];
    if order.task != "bomb_escort"
        || !order.final_push
        || ratio(ar, id) < 0.40
        || b.repair_goal.is_some()
        || b.generation != a.generation
    {
        return false;
    }
    let elig = a.alive()
        && !a.info.npc()
        && !ar.is_untargetable(id)
        && !ar.in_stasis(id)
        && !ar.buff_types(id, now).contains(&26);
    if !elig {
        return false;
    }
    let pos = a.position_at(now);
    ar.actors.values().any(|cart| {
        cart.camp == a.camp
            && cart.info.flag("bomb_cart")
            && cart.alive()
            && escort::progress(ar, cart.id, now) > 0.87
            && dist(pos, cart.position_at(now)) <= 200.0
    })
}

fn distant_contact_focus(
    ar: &Arena,
    id: u32,
    candidates: &[Obs],
    order: &EliteOrder,
    now: i64,
) -> Option<(u32, u32)> {
    if !LOCAL_LEGACY_MAPS.contains(&ar.geometry.id) || has_pending_action(ar, id, now) {
        return None;
    }
    let contacts: Vec<Obs> = mature_contacts(candidates, now)
        .into_iter()
        .filter(is_tank)
        .collect();
    let focus = contacts
        .iter()
        .find(|s| Some(s.id) == order.focus && Some(s.generation) == order.focus_generation)?;
    let reach = super::basic_range(ar, id, now);
    let pos = ar.a(id).position_at(now);
    if dist(pos, focus.pos) <= reach + 24.0 {
        return None;
    }
    if contacts.iter().any(|s| {
        s.id != focus.id
            && !s.elite_guarded
            && dist(pos, s.pos) <= reach
            && ar
                .geometry
                .wall_contact(pos, s.pos, 0.0, &[], false)
                .is_none()
    }) {
        return Some((focus.id, focus.generation));
    }
    None
}

fn recover_blocker(ar: &Arena, id: u32, seen: &[Obs], now: i64) -> Option<Obs> {
    let b = &ar.bots.brains[&id];
    let repair = b.repair_goal?;
    let hint = b.route_blocker.as_ref()?;
    let goal = b.goal?;
    let a = ar.a(id);
    if !b.path.is_empty()
        || dist(goal, repair) > 20.0
        || dist(hint.goal, repair) > 96.0
        || !a.alive()
        || a.info.npc()
        || ar.blocked(id, "move", now)
        || ar.blocked(id, "attack", now)
        || a.motion.map_or(false, |m| m.3 > now)
        || a.kit.bot_has_pending_action(ar, id)
        || a.ext.dracula_ritual.is_some()
        || a.ext.caocao_hostage.is_some()
    {
        return None;
    }
    let pos = a.position_at(now);
    if dist(pos, hint.origin) > 96.0 || dist(pos, repair) < 20.0 {
        return None;
    }
    let contacts = mature_contacts(seen, now);
    let blocker = contacts.iter().find(|s| {
        s.barrier && s.turret_rect.is_some() && s.id == hint.id && s.generation == hint.generation
    })?;
    let reach = super::basic_range(ar, id, now);
    let rect = [blocker.turret_rect.unwrap()];
    if dist(pos, blocker.pos) > reach
        || rect_contact(pos, repair, &rect, 35.999).is_none()
        || ar
            .geometry
            .wall_contact(pos, blocker.pos, 0.0, &rect, false)
            .is_some()
    {
        return None;
    }
    if contacts.iter().any(|s| {
        is_tank(s)
            && dist(pos, s.pos) <= reach.max(360.0)
            && ar
                .geometry
                .wall_contact(pos, s.pos, 0.0, &[], false)
                .is_none()
    }) {
        return None;
    }
    Some(blocker.clone())
}

/// Exact port of `bot_elite.contact_combat`.
#[allow(clippy::too_many_arguments)]
pub fn contact_combat(
    ar: &mut Arena,
    id: u32,
    seen: &[Obs],
    nearby: &[Obs],
    allies: &[u32],
    mut target: Obs,
    mut dest: P,
    retreat: bool,
    mut blocked: bool,
    recovering: bool,
    now: i64,
) -> (Obs, P, bool, bool) {
    let pos = ar.a(id).position_at(now);
    let camp = ar.a(id).camp;
    let tanks: Vec<Obs> = mature_contacts(nearby, now)
        .into_iter()
        .filter(is_tank)
        .collect();
    let mut order = teamwork::orders(ar, camp, now)
        .get(&id)
        .cloned()
        .unwrap_or_default();
    order.role = teamwork::role_for(ar, id).to_string();
    order.task = ar.bots.brains[&id]
        .objective
        .clone()
        .unwrap_or_else(|| "skirmish".into());
    order.goal = ar.bots.brains[&id].goal.unwrap_or(pos);

    let repair_blocker = if recovering {
        recover_blocker(ar, id, seen, now)
    } else {
        None
    };
    let candidates: Vec<Obs> = if let Some(ref rb) = repair_blocker {
        vec![rb.clone()]
    } else if !tanks.is_empty() {
        tanks.clone()
    } else {
        vec![target.clone()]
    };
    let (previous_goal, c_target, c_gen, lock_until) = {
        let b = &ar.bots.brains[&id];
        (
            b.elite_contact_previous_goal.or(b.goal),
            b.elite_contact_target,
            b.elite_contact_generation,
            b.elite_target_until,
        )
    };
    let distant_focus = distant_contact_focus(ar, id, &candidates, &order, now);
    let guarded = guard_preference_context(ar, id, &candidates, now);

    let score = |sample: &Obs| -> (f64, u32) {
        let mut val = target_score(
            ar, id, c_target, c_gen, lock_until, sample, allies, &order, now, &guarded,
        )
        .0;
        if distant_focus == Some((sample.id, sample.generation)) {
            val += 180.0;
        }
        if ar
            .geometry
            .wall_contact(pos, sample.pos, 0.0, &[], false)
            .is_some()
        {
            val += 200.0;
        }
        val += (dist(pos, sample.pos) - 540.0).max(0.0) * 0.5;
        (val, sample.id)
    };

    let chosen = candidates
        .iter()
        .min_by(|a, b| {
            let sa = score(a);
            let sb = score(b);
            sa.0.total_cmp(&sb.0).then(sa.1.cmp(&sb.1))
        })
        .unwrap()
        .clone();
    if chosen.id != target.id {
        target = chosen;
        dest = aim(ar, id, &target, now);
        let exclude: Vec<Rect> = if repair_blocker.is_some() {
            target.turret_rect.into_iter().collect()
        } else {
            vec![]
        };
        blocked = ar
            .geometry
            .wall_contact(pos, target.pos, 0.0, &exclude, false)
            .is_some();
        ar.bots.brains.get_mut(&id).unwrap().target = Some(target.id);
    }
    {
        let b = ar.bots.brains.get_mut(&id).unwrap();
        b.elite_target_generation = Some(target.generation);
        b.elite_contact_target = Some(target.id);
        b.elite_contact_generation = Some(target.generation);
        b.elite_target_until = now + 700;
    }
    if retreat && !recovering {
        let rg = retreat_goal(ar, id, allies, &tanks, Some(order.goal), now);
        set_goal(ar.bots.brains.get_mut(&id).unwrap(), rg);
    } else if !recovering
        && is_tank(&target)
        && matches!(order.task.as_str(), "skirmish" | "clear_path")
    {
        let tank = ar.a(id).info.tank_id;
        let desired = ar
            .a(id)
            .kit
            .bot_desired_range(ar, id, now)
            .unwrap_or_else(|| super::desired_range(ar, id, tank, now));
        let cg = combat_goal(
            ar, id, allies, &tanks, &target, &order, desired, blocked, now,
        );
        set_goal(ar.bots.brains.get_mut(&id).unwrap(), cg);
    }
    refresh_route(ar.bots.brains.get_mut(&id).unwrap(), previous_goal);
    (target, dest, retreat, blocked)
}

/// Exact port of `bot_elite.decide(arena, actor, brain, seen, now)`.
pub fn decide(ar: &mut Arena, id: u32, seen: &[Obs], now: i64) -> Packets {
    {
        let b = ar.bots.brains.get_mut(&id).unwrap();
        b.elite_micro_policy = Some("elite".into());
        b.elite_native_goal = false;
    }
    if ar.a(id).info.npc() {
        return super::decide(ar, id, seen, now);
    }
    let pos = ar.a(id).position_at(now);
    let previous_goal = ar.bots.brains[&id].goal;
    let delivered = mature_contacts(seen, now);

    if LOCAL_LEGACY_MAPS.contains(&ar.geometry.id)
        && delivered
            .iter()
            .any(|s| !s.barrier && dist(pos, s.pos) < 960.0)
    {
        {
            let b = ar.bots.brains.get_mut(&id).unwrap();
            b.elite_micro_policy = Some("legacy_contact".into());
            b.elite_task = None;
            b.elite_role = None;
            b.elite_stance = None;
            b.elite_anchor = None;
            b.elite_hold_center = None;
            b.elite_hold_radius = 0.0;
            b.elite_pressure = None;
            b.elite_retreat_until = 0;
            b.elite_final_push = false;
            if b.elite_contact_target.is_none() {
                b.elite_target_generation = None;
                b.elite_target_until = 0;
            }
            b.elite_contact_previous_goal = previous_goal;
        }
        let packets = super::decide(ar, id, &delivered, now);
        let role = teamwork::role_for(ar, id).to_string();
        let b = ar.bots.brains.get_mut(&id).unwrap();
        b.elite_contact_previous_goal = None;
        b.elite_task = Some(b.objective.clone().unwrap_or_else(|| "combat".into()));
        b.elite_role = Some(role);
        b.elite_stance = Some("native_contact".into());
        b.elite_anchor = Some(b.goal.unwrap_or(pos));
        return packets;
    }

    let mut nearby: Vec<Obs> = delivered
        .iter()
        .filter(|s| dist(pos, s.pos) < 960.0)
        .cloned()
        .collect();
    let tanks: Vec<Obs> = nearby.iter().filter(|s| is_tank(s)).cloned().collect();
    let camp = ar.a(id).camp;
    let friends: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| a.camp == camp && a.alive() && !a.info.npc())
        .map(|a| a.id)
        .collect();
    let allies: Vec<u32> = friends
        .iter()
        .copied()
        .filter(|&aid| dist(pos, ar.a(aid).position_at(now)) < 720.0)
        .collect();

    let mut order = match teamwork::orders(ar, camp, now).get(&id).cloned() {
        Some(o) => o,
        None => EliteOrder {
            task: "skirmish".into(),
            goal: super::advance_goal(ar, id, now),
            role: "fighter".into(),
            stance: "engage".into(),
            target_radius: 720.0,
            ..Default::default()
        },
    };
    order = teamwork::resolve_order(ar, id, &order, now);
    if let Some(arrival) = flag_hold_arrival(ar, id, &order, now) {
        order.goal = arrival;
        ar.bots.brains.get_mut(&id).unwrap().repath_at = 0;
    }
    let final_push = finishing_cart(ar, id, &order, now);
    {
        let b = ar.bots.brains.get_mut(&id).unwrap();
        b.objective = Some(order.task.clone());
        b.elite_task = Some(order.task.clone());
        b.elite_role = Some(order.role.clone());
        b.elite_stance = Some(order.stance.clone());
        b.elite_anchor = Some(order.goal);
        b.elite_hold_center = order.objective_center;
        b.elite_hold_radius = order.hold_radius;
        b.elite_final_push = final_push;
        b.siege_target = order.siege_target;
        set_goal(b, order.goal);
    }

    let (friendly, hostile) = pressure(ar, pos, &allies, &tanks, now);
    ar.bots.brains.get_mut(&id).unwrap().elite_pressure = Some((
        (friendly * 1000.0).round() / 1000.0,
        (hostile * 1000.0).round() / 1000.0,
    ));
    let r = ratio(ar, id);
    let tank_refs: Vec<&Obs> = tanks.iter().collect();
    let commit = r < 0.4 && super::useful_last_stand(ar, id, &allies, &tank_refs, now);
    let overwhelmed = hostile > 1.1_f64.max(friendly * 1.4) && tanks.len() >= 2;
    let danger = !tanks.is_empty() && (r < 0.26 || (overwhelmed && r < 0.68));
    let retreat_now = !commit && danger && !final_push;
    if retreat_now {
        ar.bots.brains.get_mut(&id).unwrap().elite_retreat_until = now + 700;
    }
    let mut retreat = retreat_now
        || (!commit
            && !final_push
            && !tanks.is_empty()
            && now < ar.bots.brains[&id].elite_retreat_until);
    let recover_limit = if matches!(order.role.as_str(), "support" | "artillery") {
        0.48
    } else {
        0.40
    };
    let can_recover = ar.a(id).kit.bot_can_recover(ar, id, now);
    let recovering = can_recover
        && r < recover_limit
        && !commit
        && !final_push
        && super::seek_repair(ar, id, &nearby, now);
    if !recovering {
        let b = ar.bots.brains.get_mut(&id).unwrap();
        b.repair_box = None;
        b.repair_goal = None;
        b.repair_threats.clear();
    }
    retreat = retreat || recovering;
    if retreat && !recovering {
        let rg = retreat_goal(ar, id, &friends, &tanks, Some(order.goal), now);
        set_goal(ar.bots.brains.get_mut(&id).unwrap(), rg);
    }

    let objective = (order.task.clone(), order.goal);
    let repair_blocker = if recovering {
        recover_blocker(ar, id, &delivered, now)
    } else {
        None
    };
    let rb_id = repair_blocker.as_ref().map(|s| s.id);
    let blocker_id = rb_id.or_else(|| {
        let b = ar.bots.brains.get_mut(&id).unwrap();
        obstacles::selected(&mut b.route_blocker, &nearby, Some(objective.1), Some(pos))
            .map(|s| s.id)
    });
    let gid = ar.geometry.id;
    nearby.retain(|s| {
        if rb_id == Some(s.id) || !s.barrier {
            return true;
        }
        if recovering || (!tanks.is_empty() && !BASE_MAPS.contains(&gid)) {
            return false;
        }
        if blocker_id == Some(s.id) {
            return true;
        }
        if matches!(gid, 12 | 14 | 21 | 34 | 35 | 50 | 70 | 169) {
            if let Some(rect) = s.turret_rect {
                return rect_contact(pos, objective.1, &[rect], 0.0).is_some();
            }
        }
        false
    });

    let mut candidates: Vec<Obs> = if let Some(rb) = repair_blocker {
        vec![rb]
    } else if !tanks.is_empty() {
        tanks.clone()
    } else {
        nearby.clone()
    };
    if gid == 70 && !recovering {
        candidates = escort::targets(ar, id, &nearby, &tanks, Some(&objective), now);
    } else if BASE_MAPS.contains(&gid) && !recovering {
        let target_obj = base_target_objective(ar, id, &order, &nearby, objective, now);
        candidates = super::super::modes::base::targets(
            ar,
            id,
            &nearby,
            &tanks,
            &allies,
            Some(&target_obj),
            now,
        );
    } else if !matches!(order.task.as_str(), "skirmish" | "regroup" | "clear_path") && !retreat {
        let leash = if order.target_radius > 0.0 {
            order.target_radius
        } else {
            720.0
        };
        candidates.retain(|s| dist(s.pos, order.goal) <= leash || dist(pos, s.pos) <= 280.0);
    }

    let target = select_target(ar, id, &candidates, &allies, &order, now);
    let Some(target) = target else {
        survival_constraint(ar, id, &tanks, now);
        refresh_route(ar.bots.brains.get_mut(&id).unwrap(), previous_goal);
        let tactical_goal = ar.bots.brains[&id].goal;
        let sup_seen = if ar.a(id).info.tank_id == 10000112 {
            &delivered
        } else {
            &nearby
        };
        let packets = super::support(ar, id, &allies, sup_seen, now);
        let after = ar.bots.brains[&id].goal;
        ar.bots.brains.get_mut(&id).unwrap().elite_native_goal = after != tactical_goal;
        return packets;
    };

    let dest = aim(ar, id, &target, now);
    let exclude: Vec<Rect> = target.turret_rect.into_iter().collect();
    let blocked = ar
        .geometry
        .wall_contact(pos, target.pos, 0.0, &exclude, false)
        .is_some();
    if !retreat {
        if target.barrier || (target.structure && BASE_MAPS.contains(&gid)) {
            let valid_struct = ar
                .actors
                .get(&target.id)
                .map_or(false, |s| s.generation == target.generation);
            if valid_struct {
                let reach = super::structure_range(ar, id, now);
                let pt = super::firing_position(ar, id, target.id, now, reach);
                set_goal(
                    ar.bots.brains.get_mut(&id).unwrap(),
                    pt.unwrap_or(order.goal),
                );
            }
        } else {
            let tank = ar.a(id).info.tank_id;
            let desired = ar
                .a(id)
                .kit
                .bot_desired_range(ar, id, now)
                .unwrap_or_else(|| super::desired_range(ar, id, tank, now));
            let cg = combat_goal(
                ar, id, &allies, &tanks, &target, &order, desired, blocked, now,
            );
            set_goal(ar.bots.brains.get_mut(&id).unwrap(), cg);
        }
    }
    survival_constraint(ar, id, &tanks, now);
    refresh_route(ar.bots.brains.get_mut(&id).unwrap(), previous_goal);
    let tactical_goal = ar.bots.brains[&id].goal;
    let packets = super::combat(
        ar, id, &delivered, &nearby, &allies, target, dest, retreat, blocked, recovering, now,
    );
    let after = ar.bots.brains[&id].goal;
    ar.bots.brains.get_mut(&id).unwrap().elite_native_goal = after != tactical_goal;
    packets
}

fn projectile_risk(pos: P, point: P, shots: &[super::BulletObs], now: i64, move_speed: f64) -> f64 {
    let walk_time = (dist(pos, point) / move_speed.max(1.0)).max(0.05);
    let mut risk = 0.0;
    for shot in shots {
        let age = (now - shot.observed_at) as f64 / 1000.0;
        if !(MIN_REACTION_MS as f64 / 1000.0 <= age && age <= 0.8) {
            continue;
        }
        let (vx, vy) = shot.velocity;
        let speed2 = vx * vx + vy * vy;
        if speed2 == 0.0 {
            continue;
        }
        let (bx, by) = (shot.pos.0 + vx * age, shot.pos.1 + vy * age);
        let arrival = ((pos.0 - bx) * vx + (pos.1 - by) * vy) / speed2;
        if !(-0.1..=0.65).contains(&arrival) {
            continue;
        }
        for future in [0.12, 0.28, 0.45, 0.60] {
            let tank = point_at(pos, point, (future / walk_time).min(1.0));
            let gap = dist(tank, (bx + vx * future, by + vy * future));
            risk += (88.0 - gap).max(0.0) * (1.0 - future * 0.5);
        }
    }
    risk
}

/// Exact port of `bot_elite.evade(arena, actor, brain, now)`.
pub fn evade(ar: &mut Arena, id: u32, now: i64) {
    if pro_hazards::evade(ar, id, now) {
        return;
    }
    let micro_legacy = ar.bots.brains[&id].elite_micro_policy.as_deref() == Some("legacy_contact");
    if micro_legacy {
        let a = ar.a(id);
        let b = &ar.bots.brains[&id];
        if !LOCAL_LEGACY_MAPS.contains(&ar.geometry.id)
            || !a.alive()
            || b.generation != a.generation
            || a.info.npc()
            || ar.blocked(id, "move", now)
            || a.kit.bot_has_channel_or_ready(ar, id)
            || a.motion.map_or(false, |m| m.3 > now && a.motion_kind != 0)
            || b.elite_native_goal
        {
            return;
        }
        super::evade(ar, id, now);
        return;
    }
    let a = ar.a(id);
    let b = &ar.bots.brains[&id];
    if a.info.npc()
        || ar.blocked(id, "move", now)
        || a.kit.bot_has_channel_or_ready(ar, id)
        || b.elite_native_goal
    {
        return;
    }
    if b.bullets.is_empty() {
        return;
    }
    let pos = a.position_at(now);
    let speed = ar.speed(id, now);
    if speed <= 0 {
        return;
    }
    let shots = b.bullets.clone();
    let stay_risk = projectile_risk(pos, pos, &shots, now, speed as f64);
    if stay_risk < 18.0 {
        return;
    }
    let goal = b.goal.unwrap_or(pos);
    let camp = a.camp;
    let friends: Vec<P> = ar
        .actors
        .values()
        .filter(|x| x.id != id && x.camp == camp && x.alive() && !x.info.npc())
        .map(|x| x.position_at(now))
        .collect();
    let water = ar.water_rects(now);
    let hold_center = b.elite_hold_center;
    let hold_radius = b.elite_hold_radius;
    let final_push = b.elite_final_push;
    let hold_flag = matches!(ar.geometry.id, 7 | 9 | 10 | 37 | 170)
        && b.generation == a.generation
        && b.elite_task.as_deref() == Some("flag_hold")
        && hold_center.map_or(false, |hc| {
            hold_radius > 0.0 && hold_radius <= 60.0 && dist(pos, hc) <= hold_radius
        })
        && ratio(ar, id) >= 0.4
        && b.repair_goal.is_none()
        && b.repair_box.is_none()
        && now >= b.elite_retreat_until;

    let safe_center = if SURVIVAL_MAPS.contains(&ar.geometry.id)
        && ar
            .modes
            .death
            .as_ref()
            .map_or(false, |d| now >= d.collapse_at - 5000)
    {
        let c = DeathState::center(ar.geometry.id);
        Some((c, dist(pos, c)))
    } else {
        None
    };

    let mut choices: Vec<(f64, f64, f64)> = Vec::with_capacity(16);
    if hold_flag {
        for &(dx, dy) in &DIRECTIONS[..8] {
            choices.push((dx, dy, 48.0));
        }
    }
    for &(dx, dy) in &DIRECTIONS[..8] {
        choices.push((dx, dy, 96.0));
    }

    let mut best: Option<(f64, f64, P)> = None;
    for (dx, dy, radius) in choices {
        let norm = dx.hypot(dy).max(1.0);
        let point = (
            pyround(pos.0 + dx * radius / norm) as f64,
            pyround(pos.1 + dy * radius / norm) as f64,
        );
        if ar.geometry.walk_end(pos, point, &water) != point {
            continue;
        }
        if let Some((sc, safe_dist)) = safe_center {
            let end_dist = dist(point, sc);
            if end_dist > DEATH_RADIUS && (safe_dist <= DEATH_RADIUS || end_dist >= safe_dist) {
                continue;
            }
        }
        if friends
            .iter()
            .any(|&p| dist(point, p) < 68.0_f64.min(dist(pos, p)))
        {
            continue;
        }
        if (final_push || hold_flag) && hold_radius > 0.0 {
            if let Some(hc) = hold_center {
                let cur_d = dist(pos, hc);
                let next_d = dist(point, hc);
                if next_d > hold_radius && (cur_d <= hold_radius || next_d >= cur_d) {
                    continue;
                }
            }
        }
        let r = projectile_risk(pos, point, &shots, now, speed as f64);
        if r >= stay_risk - 12.0 {
            continue;
        }
        let mut penalty = dist(point, goal) * 0.025;
        if hold_radius > 0.0 {
            if let Some(hc) = hold_center {
                penalty += (dist(point, hc) - hold_radius).max(0.0) * 0.35;
            }
        }
        let cand = (r + penalty, dist(point, goal), point);
        if best.map_or(true, |old| cand < old) {
            best = Some(cand);
        }
    }
    if let Some((_, _, pt)) = best {
        let brain = ar.bots.brains.get_mut(&id).unwrap();
        set_goal(brain, pt);
        brain.repath_at = 0;
    }
}

/// Exact port of `bot_execution._permitted`.
fn execution_permitted(ar: &Arena, id: u32, contact: &Obs, now: i64, retreat: bool) -> bool {
    let a = ar.a(id);
    let cd0 = a.cooldowns.get(&0).copied().unwrap_or(now + 1);
    if !a.alive()
        || ar.blocked(id, "attack", now)
        || ar.skill_sealed(id, 0, now)
        || ar.is_untargetable(id)
        || cd0 > now
    {
        return false;
    }
    if a.kit.bot_has_pending_action(ar, id)
        || now < a.forced_until
        || a.motion.map_or(false, |m| m.3 > now && a.motion_kind != 0)
    {
        return false;
    }
    if super::hold_stealth(ar, id, contact, retreat, now) {
        return false;
    }
    true
}

/// Exact port of `bot_execution.prepare(arena, actor, brain, seen, now)`.
pub fn execution_prepare(ar: &mut Arena, id: u32, seen: &[Obs], now: i64) {
    ar.bots.brains.get_mut(&id).unwrap().pro_fire_plan = None;
    let contacts = mature_contacts(seen, now);
    let target_id = ar.bots.brains[&id].target;
    let Some(target) = contacts.iter().find(|s| Some(s.id) == target_id).cloned() else {
        return;
    };
    let retreat = {
        let b = &ar.bots.brains[&id];
        b.repair_goal.is_some() || now < b.elite_retreat_until
    };
    let cursor = basic_aim(ar, id, &target, now);
    let gen = ar.a(id).generation;
    let keep_contacts = if ar.a(id).info.tank_id == 10000055 {
        contacts
    } else {
        vec![]
    };
    ar.bots.brains.get_mut(&id).unwrap().pro_fire_plan = Some(ProFirePlan {
        generation: gen,
        contact: target,
        cursor,
        observed_at: now,
        retreat,
        contacts: keep_contacts,
    });
}

/// Exact port of `bot_execution.tick(arena, actor, brain, now)`.
pub fn execution_tick(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let Some(plan) = ar
        .bots
        .brains
        .get(&id)
        .and_then(|b| b.pro_fire_plan.clone())
    else {
        return vec![];
    };
    if !is_elite(ar, id) || ar.pk.as_ref().map_or(false, |p| p.finished) {
        return vec![];
    }
    if plan.generation != ar.a(id).generation {
        ar.bots.brains.get_mut(&id).unwrap().pro_fire_plan = None;
        return vec![];
    }
    let minimum = if LOCAL_LEGACY_MAPS.contains(&ar.geometry.id) {
        20
    } else {
        60
    };
    let plan_age = now - plan.observed_at;
    if !(minimum..=350).contains(&plan_age) {
        return vec![];
    }
    let contact_age = now - plan.contact.observed_at;
    if !(MIN_REACTION_MS..=MAX_CONTACT_AGE_MS).contains(&contact_age) {
        return vec![];
    }
    if !execution_permitted(ar, id, &plan.contact, now, plan.retreat) {
        return vec![];
    }
    if !basic_target_open(ar, Some(id), &plan.contact, now) {
        return vec![];
    }
    let Some(identity) = ar.actors.get(&plan.contact.id) else {
        return vec![];
    };
    if identity.generation != plan.contact.generation {
        return vec![];
    }
    let pos = ar.a(id).position_at(now);
    if dist(pos, plan.contact.pos) > super::basic_range(ar, id, now) {
        return vec![];
    }
    let exclude: Vec<Rect> = plan.contact.turret_rect.into_iter().collect();
    if ar
        .geometry
        .wall_contact(pos, plan.cursor, 0.0, &exclude, false)
        .is_some()
    {
        return vec![];
    }
    super::perform(ar, id, 0, plan.cursor, plan.contact.id, now)
}
