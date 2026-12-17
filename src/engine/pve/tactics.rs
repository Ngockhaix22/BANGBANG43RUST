//! Port of the opt-in local mob decisions in `server/pve_tactics.py`.
//!
//! This layer only changes NPC decisions. Native NPC movement and cast code
//! still owns collision, cooldowns, damage, and packet encoding.

use super::super::arena::Arena;
use super::super::geometry::{dist, pyround, rect_contact, P};
use super::super::kits::Kit;
use super::super::protocol::Packets;
use super::chapters::PveChapterRuntime;
use super::movement::{flight_move, ground_move};
use super::npc::{PveNpcState, PVE_NPC_KIT};
use crate::engine::bot;

const PERCEPTION_MS: i64 = 200;
const PLAN_MS: i64 = 800;
const MEMORY_MS: i64 = 1800;
const NOTICE_RANGE: f64 = 600.0;
const SCRIPTED: &[i64] = &[
    255, 261, 263, 264, 265, 266, 409, 414, 415, 416, 440, 612, 613, 1409, 1414, 1416, 1440, 353,
    342, 1350, 1351, 1353, 1354, 2612, 2613, 2673, 2676, 517, 518, 519, 520, 522, 524, 525, 526,
    527, 567, 578, 717, 718, 719, 720, 721, 3110112, 3110113, 3110310, 3110312, 3130108, 3130210,
    3130211, 3140212, 3160203, 3150209, 3150210, 3160111, 3160112, 3160113, 3160115, 3160116,
    3160211,
];
const SPECIAL_WEAPONS: &[i64] = &[
    0, 1000034, 1000062, 1000122, 1000054, 1000055, 1000057, 1000060, 1000061, 1000134, 50332,
];
const LOB_WEAPONS: &[i64] = &[1000010, 1000017, 1000037, 1000065, 1000069];
const DIRECTIONS: [(f64, f64); 8] = [
    (-1.0, -1.0),
    (0.0, -1.0),
    (1.0, -1.0),
    (1.0, 0.0),
    (1.0, 1.0),
    (0.0, 1.0),
    (-1.0, 1.0),
    (-1.0, 0.0),
];

#[derive(Clone, Debug, Default)]
pub struct LocalTacticsState {
    generation: u32,
    notice_at: i64,
    next_tick_at: i64,
    end: i64,
    maneuver: i64,
    target: Option<u32>,
    target_generation: u32,
    position: Option<P>,
}

fn weapon_line(ar: &Arena, from: P, to: P, now: i64, lob: bool) -> bool {
    ar.geometry
        .wall_contact(from, to, 0.0, &[], false)
        .is_none()
        && ((lob && !upgraded(ar)) || rect_contact(from, to, &ar.water_rects(now), 0.0).is_none())
}

fn profile_version(ar: &Arena, key: &str) -> bool {
    ar.actors
        .values()
        .find(|actor| actor.info.human)
        .is_some_and(|actor| actor.info.int(key) == 1)
}

fn upgraded(ar: &Arena) -> bool {
    profile_version(ar, "pve_mob_tactics_version")
        && !matches!(ar.geometry.id, 201 | 203 | 204 | 205 | 206)
}

fn enabled(ar: &Arena) -> bool {
    profile_version(ar, "pve_tactics_version")
}

fn eligible(ar: &Arena, id: u32, now: i64) -> bool {
    let a = ar.a(id);
    let st = a.st::<PveNpcState>();
    // The chapter runtime is temporarily removed from `Arena.modes` while its
    // map tick runs, so resolve the solo player from the actor roster.
    let player_camp = ar
        .actors
        .values()
        .find(|actor| actor.info.human)
        .map(|actor| actor.camp)
        .unwrap_or(1);
    let extended = upgraded(ar);
    a.info.flag("pve_npc")
        && a.camp != player_camp
        && !SCRIPTED.contains(&a.info.int("npc_template"))
        && ![
            "pve_hostage",
            "pve_trap",
            "pve_fortification",
            "pve_local_forklift",
            "map_object",
        ]
        .iter()
        .any(|key| a.info.flag(key))
        && (extended || (!a.info.flag("pve_stationary") && !a.info.flag("pve_flying")))
        && !SPECIAL_WEAPONS.contains(&st.shot_skill)
        && st.pve_fire_range > 0
        && ar.speed(id, now) > 0
}

fn choose_goal(ar: &Arena, id: u32, target: P, now: i64, strafe: bool) -> P {
    let pos = ar.a(id).position_at(now);
    let radius = ar.a(id).st::<PveNpcState>().pve_fire_range as f64;
    let melee = radius <= 180.0;
    let ideal = if melee {
        (radius * 0.65).max(48.0)
    } else {
        (radius * 0.66).clamp(144.0, 360.0)
    };
    let distance = dist(pos, target);
    let water = ar.water_rects(now);
    let mut friends: Vec<P> = ar
        .actors
        .values()
        .filter(|a| {
            a.id != id
                && a.alive()
                && a.camp == ar.a(id).camp
                && !a.info.flag("map_object")
                && dist(pos, a.position_at(now)) < 240.0
        })
        .map(|a| a.position_at(now))
        .collect();
    friends.sort_by(|a, b| dist(pos, *a).total_cmp(&dist(pos, *b)));
    friends.truncate(8);
    let (dx, dy) = (target.0 - pos.0, target.1 - pos.1);
    let length = dist(pos, target).max(1.0);
    let side = if id % 2 == 1 { 1.0 } else { -1.0 };
    let mut choices = vec![pos];
    for step in [48.0, 96.0] {
        for (ux, uy) in DIRECTIONS {
            let p = (
                pyround(pos.0 + ux * step) as f64,
                pyround(pos.1 + uy * step) as f64,
            );
            if ar.geometry.walk_end(pos, p, &water) == p {
                choices.push(p);
            }
        }
    }
    let score = |p: P| {
        let gap = dist(p, target);
        let mut spacing = (gap - ideal).abs();
        if melee && gap <= radius {
            spacing *= 0.35;
        }
        let blocked = if weapon_line(ar, p, target, now, LOB_WEAPONS.contains(&a_skill(ar, id))) {
            0.0
        } else {
            300.0
        };
        let crowd: f64 = friends
            .iter()
            .map(|q| (84.0 - dist(p, *q)).max(0.0) * 2.0)
            .sum();
        let travel = dist(pos, p) * 0.07;
        let lateral = ((p.1 - pos.1) * dx - (p.0 - pos.0) * dy) / length;
        let orbit = if strafe && !melee && distance <= radius {
            -(side * lateral).max(0.0).mul_add(0.35, 0.0).min(24.0)
        } else {
            0.0
        };
        spacing + blocked + crowd + travel + orbit
    };
    let current = score(pos);
    choices.sort_by(|a, b| {
        score(*a)
            .total_cmp(&score(*b))
            .then_with(|| dist(pos, *a).total_cmp(&dist(pos, *b)))
            .then_with(|| a.0.total_cmp(&b.0))
            .then_with(|| a.1.total_cmp(&b.1))
    });
    let goal = choices.first().copied().unwrap_or(pos);
    if !weapon_line(ar, pos, target, now, LOB_WEAPONS.contains(&a_skill(ar, id))) {
        let mut clear: Vec<P> = choices
            .iter()
            .copied()
            .filter(|p| weapon_line(ar, *p, target, now, LOB_WEAPONS.contains(&a_skill(ar, id))))
            .collect();
        if !clear.is_empty() {
            clear.sort_by(|a, b| {
                score(*a)
                    .total_cmp(&score(*b))
                    .then_with(|| dist(pos, *a).total_cmp(&dist(pos, *b)))
                    .then_with(|| a.0.total_cmp(&b.0))
                    .then_with(|| a.1.total_cmp(&b.1))
            });
            return clear[0];
        }
        let limit = (radius * 1.15)
            .max(distance + 24.0)
            .min(NOTICE_RANGE - 24.0);
        let mut probes: Vec<P> = choices
            .iter()
            .copied()
            .filter(|p| *p != pos && dist(*p, target) <= limit)
            .collect();
        probes.sort_by(|a, b| {
            let probe_score = |p: P| {
                let lateral = ((p.1 - pos.1) * dx - (p.0 - pos.0) * dy) / length;
                (dist(p, target) - ideal).abs() * 0.2
                    + friends
                        .iter()
                        .map(|q| (84.0 - dist(p, *q)).max(0.0) * 2.0)
                        .sum::<f64>()
                    - lateral.abs()
                    - if side * lateral > 0.0 { 16.0 } else { 0.0 }
            };
            probe_score(*a)
                .total_cmp(&probe_score(*b))
                .then_with(|| dist(pos, *a).total_cmp(&dist(pos, *b)))
                .then_with(|| a.0.total_cmp(&b.0))
                .then_with(|| a.1.total_cmp(&b.1))
        });
        if let Some(p) = probes.first() {
            return *p;
        }
    }
    if score(goal) < current - 2.0 {
        goal
    } else if distance > radius * 0.9 {
        target
    } else {
        pos
    }
}

fn choose_air_goal(ar: &Arena, id: u32, target: P, now: i64, strafe: bool) -> P {
    let pos = ar.a(id).position_at(now);
    let radius = ar.a(id).st::<PveNpcState>().pve_fire_range as f64;
    let ideal = (radius * 0.66).clamp(144.0, 360.0);
    let distance = dist(pos, target);
    let mut friends: Vec<P> = ar
        .actors
        .values()
        .filter(|a| {
            a.id != id
                && a.alive()
                && a.camp == ar.a(id).camp
                && !a.info.flag("map_object")
                && dist(pos, a.position_at(now)) < 240.0
        })
        .map(|a| a.position_at(now))
        .collect();
    friends.sort_by(|a, b| dist(pos, *a).total_cmp(&dist(pos, *b)));
    friends.truncate(8);
    let (dx, dy) = (target.0 - pos.0, target.1 - pos.1);
    let length = dist(pos, target).max(1.0);
    let side = if id % 2 == 1 { 1.0 } else { -1.0 };
    let mut choices = vec![pos];
    for step in [48.0, 96.0] {
        for (ux, uy) in DIRECTIONS {
            let p = (
                pyround(pos.0 + ux * step) as f64,
                pyround(pos.1 + uy * step) as f64,
            );
            if ar.geometry.clamp_tank_position(p) == p && ar.geometry.in_playable_region(p) {
                choices.push(p);
            }
        }
    }
    let score = |p: P| {
        let lateral = ((p.1 - pos.1) * dx - (p.0 - pos.0) * dy) / length;
        (dist(p, target) - ideal).abs()
            + friends
                .iter()
                .map(|q| (84.0 - dist(p, *q)).max(0.0) * 2.0)
                .sum::<f64>()
            + dist(pos, p) * 0.07
            + if strafe && distance <= radius {
                -((side * lateral).max(0.0) * 0.35).min(24.0)
            } else {
                0.0
            }
    };
    let lob = LOB_WEAPONS.contains(&a_skill(ar, id));
    let mut clear: Vec<P> = choices
        .iter()
        .copied()
        .filter(|p| weapon_line(ar, *p, target, now, lob))
        .collect();
    clear.sort_by(|a, b| {
        score(*a)
            .total_cmp(&score(*b))
            .then_with(|| dist(pos, *a).total_cmp(&dist(pos, *b)))
            .then_with(|| a.0.total_cmp(&b.0))
            .then_with(|| a.1.total_cmp(&b.1))
    });
    if let Some(best) = clear.first().copied() {
        if !weapon_line(ar, pos, target, now, lob) || score(best) < score(pos) - 2.0 {
            return best;
        }
    } else {
        let mut probes: Vec<P> = choices
            .iter()
            .copied()
            .filter(|p| *p != pos && dist(*p, target) <= (NOTICE_RANGE - 24.0).max(distance + 24.0))
            .collect();
        probes.sort_by(|a, b| {
            let probe = |p: P| {
                let lateral = ((p.1 - pos.1) * dx - (p.0 - pos.0) * dy) / length;
                score(p) * 0.2 - lateral.abs() - if side * lateral > 0.0 { 16.0 } else { 0.0 }
            };
            probe(*a)
                .total_cmp(&probe(*b))
                .then_with(|| a.0.total_cmp(&b.0))
                .then_with(|| a.1.total_cmp(&b.1))
        });
        if let Some(p) = probes.first() {
            return *p;
        }
    }
    if distance > radius * 0.9 {
        ar.geometry.clamp_tank_position(target)
    } else {
        pos
    }
}

fn a_skill(ar: &Arena, id: u32) -> i64 {
    ar.a(id).st::<PveNpcState>().shot_skill
}

fn choose_target(
    ar: &Arena,
    id: u32,
    now: i64,
    state: &LocalTacticsState,
) -> Option<(u32, u32, P)> {
    let pos = ar.a(id).position_at(now);
    let mut choices: Vec<(u32, u32, P)> = ar
        .actors
        .values()
        .filter(|t| {
            t.id != id
                && !t.info.flag("map_object")
                && !t.info.flag("pve_hostage")
                && bot::observable(ar, id, t.id, now)
                && dist(pos, t.position_at(now)) <= NOTICE_RANGE
        })
        .map(|t| (t.id, t.generation, t.position_at(now)))
        .collect();
    choices.sort_by(|a, b| {
        dist(pos, a.2)
            .total_cmp(&dist(pos, b.2))
            .then_with(|| a.0.cmp(&b.0))
    });
    let Some(nearest) = choices.first().copied() else {
        return None;
    };
    if let Some(current) = choices
        .iter()
        .copied()
        .find(|(tid, gen, _)| Some(*tid) == state.target && *gen == state.target_generation)
    {
        if dist(pos, current.2) <= dist(pos, nearest.2) + 96.0 {
            return Some(current);
        }
    }
    Some(nearest)
}

/// Returns `None` when the chapter's authored AI owns this NPC; otherwise
/// returns this policy's packets (including an empty owned tick).
pub fn tick(ar: &mut Arena, id: u32, now: i64) -> Option<Packets> {
    if !enabled(ar) || !eligible(ar, id, now) {
        return None;
    }
    if !ar.has(id) || !ar.a(id).alive() || ar.in_stasis(id) {
        return Some(vec![]);
    }
    let generation = ar.a(id).generation;
    let mut state = ar
        .a(id)
        .st::<PveNpcState>()
        .local_tactics
        .clone()
        .unwrap_or_default();
    if state.generation != generation {
        state = LocalTacticsState {
            generation,
            ..Default::default()
        };
        ar.bots.brains.entry(id).or_default().path.clear();
        ar.bots.brains.get_mut(&id).unwrap().repath_at = 0;
    }
    let mut packets = Vec::new();
    if now >= state.notice_at {
        state.notice_at = now + PERCEPTION_MS;
        if let Some(brain) = ar.bots.brains.get_mut(&id) {
            brain.notice_at = state.notice_at;
        }
        let target = choose_target(ar, id, now, &state);
        let boundary = !ar.a(id).motion.is_some_and(|m| m.3 > now);
        if let Some((tid, tgen, point)) = target {
            let changed = state.target != Some(tid) || state.target_generation != tgen;
            state.target = Some(tid);
            state.target_generation = tgen;
            state.position = Some(point);
            state.end = now + MEMORY_MS;
            if boundary && (changed || now >= state.next_tick_at) {
                state.maneuver += 1;
                let strafe = ar.a(id).cooldowns.get(&0).copied().unwrap_or(0) > now + PERCEPTION_MS
                    && state.maneuver % 3 != 0;
                let goal = if ar.a(id).info.flag("pve_flying") && upgraded(ar) {
                    choose_air_goal(ar, id, point, now, strafe)
                } else {
                    choose_goal(ar, id, point, now, strafe)
                };
                let brain = ar.bots.brains.entry(id).or_default();
                if brain.goal.is_none_or(|old| dist(old, goal) >= 24.0) {
                    brain.path.clear();
                    brain.repath_at = 0;
                }
                brain.goal = Some(goal);
                brain.pve_patrolling = false;
                state.next_tick_at = now + PLAN_MS;
            }
            let pos = ar.a(id).position_at(now);
            if dist(pos, point) <= ar.a(id).st::<PveNpcState>().pve_fire_range as f64
                && weapon_line(ar, pos, point, now, LOB_WEAPONS.contains(&a_skill(ar, id)))
            {
                packets.extend(PVE_NPC_KIT.cast(ar, id, 0, pos, point, tid, now));
            }
        } else {
            let remembered = state
                .target
                .and_then(|tid| {
                    ar.actors
                        .get(&tid)
                        .map(|a| a.alive() && a.generation == state.target_generation)
                })
                .unwrap_or(false)
                && now < state.end
                && state.position.is_some();
            if remembered {
                if boundary && now >= state.next_tick_at {
                    let goal = state.position.unwrap();
                    let brain = ar.bots.brains.entry(id).or_default();
                    if brain.goal.is_none_or(|old| dist(old, goal) >= 24.0) {
                        brain.path.clear();
                        brain.repath_at = 0;
                    }
                    brain.goal = Some(goal);
                    brain.pve_patrolling = false;
                    state.next_tick_at = now + PLAN_MS;
                }
            } else {
                state.target = None;
                state.end = 0;
                state.next_tick_at = now;
                let goal = PveChapterRuntime::patrol_goal_once(ar, id, now);
                let brain = ar.bots.brains.entry(id).or_default();
                brain.goal = Some(goal);
                brain.pve_patrolling = true;
            }
        }
    }
    ar.am(id).st_mut::<PveNpcState>().local_tactics = Some(state);
    if ar.a(id).info.flag("pve_flying") {
        if let Some(goal) = ar.bots.brains.get(&id).and_then(|b| b.goal) {
            packets.extend(flight_move(ar, id, goal, now));
        }
    } else if let Some(goal) = ar.bots.brains.get(&id).and_then(|b| b.goal) {
        let patrol_ready = ar.bots.brains.get(&id).is_some_and(|b| b.pve_patrolling)
            && !ar.a(id).motion.is_some_and(|m| m.3 > now)
            && !ar.blocked(id, "move", now)
            && ar.speed(id, now) > 0;
        let goal = if patrol_ready {
            PveChapterRuntime::patrol_goal(ar, id, now)
        } else {
            goal
        };
        let brain = ar.bots.brains.entry(id).or_default();
        if !brain.pve_patrolling {
            // `pve_movement.move` drops this marker on combat-controlled walks
            // so a later patrol cannot reuse an unrelated combat route.
            brain.pve_path_goal = None;
        }
        brain.goal = Some(goal);
        packets.extend(ground_move(ar, id, goal, now));
    }
    Some(packets)
}
