//! Exact port of `d:\BANGBANG\server\bot_teamwork.py`:
//! Elite V1 team orders built only from friendly state and delayed reports.

use super::super::arena::Arena;
use super::super::geometry::{dist, pyround, P};
use super::super::map_objects::{turret_locked, unlocked_by};
use super::super::modes::death::RoundPhase;
use super::super::modes::escort::{self, BombCartState};
use super::super::modes::map_mechanics::{lightning_goal, CowState};
use super::super::modes::occupy::{Flag, WIN_SCORE};
use super::super::num::Dec;
use super::policy::is_elite;
use super::{firing_position, Navigation, Obs};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

pub const VERSION: u32 = 4;
pub const PLAN_MS: i64 = 600;
pub const ORDER_MS: i64 = 1800;
pub const REACTION_MS: i64 = 180;
pub const MEMORY_MS: i64 = 1000;

pub const PK_MAPS: &[i64] = &[1, 4, 17, 18, 19, 20, 21, 34, 35, 36];
pub const FLAG_MAPS: &[i64] = &[7, 9, 10, 37, 170];
pub const BASE_MAPS: &[i64] = &[12, 14, 50, 169];
pub const DEATH_MAPS: &[i64] = &[30, 40];

fn is_supported_map(id: i64) -> bool {
    PK_MAPS.contains(&id)
        || FLAG_MAPS.contains(&id)
        || BASE_MAPS.contains(&id)
        || DEATH_MAPS.contains(&id)
        || id == 70
}

pub fn role_for_tank(tank: i64) -> &'static str {
    match tank {
        10000002 | 10000029 | 10000031 | 10000037 | 10000054 | 10000061 | 10000065 | 10000073
        | 10000080 | 10000085 | 10000107 | 10000113 => "support",
        10000003 | 10000034 | 10000036 | 10000039 | 10000040 | 10000043 | 10000046 | 10000051
        | 10000056 | 10000066 | 10000067 | 10000075 | 10000082 | 10000094 | 10000097 | 10000103
        | 10000109 | 10000116 | 10000117 => "frontline",
        10000001 | 10000033 | 10000041 | 10000050 | 10000052 | 10000058 | 10000060 | 10000063
        | 10000069 | 10000084 | 10000088 | 10000089 | 10000101 | 10000106 | 10000112 => "artillery",
        10000008 | 10000030 | 10000035 | 10000044 | 10000047 | 10000048 | 10000055 | 10000070
        | 10000076 | 10000077 | 10000078 | 10000081 | 10000087 | 10000093 | 10000096 | 10000099
        | 10000100 | 10000104 | 10000108 | 10000114 | 10000115 | 10000118 => "skirmisher",
        _ => "fighter",
    }
}

pub fn role_for(ar: &Arena, id: u32) -> &'static str {
    role_for_tank(ar.a(id).info.tank_id)
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct EliteOrder {
    pub task: String,
    pub goal: P,
    pub role: String,
    pub focus: Option<u32>,
    pub focus_generation: Option<u32>,
    pub observed_at: i64,
    pub stance: String,
    pub group: String,
    pub target_radius: f64,
    pub objective_center: Option<P>,
    pub hold_radius: f64,
    pub siege_target: Option<u32>,
    pub flag_index: Option<i32>,
    pub member_generation: Option<u32>,
    pub elite_order_until: i64,
    pub flag_backcap: bool,
    pub flag_finish_guard: bool,
    pub route_intercept: bool,
    pub cart_center: Option<P>,
    pub cart_generation: Option<u32>,
    pub escort_eligible: Option<bool>,
    pub escort_continuity: bool,
    pub final_push: bool,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct BaseWatch {
    pub id: u32,
    pub generation: u32,
    pub hp: f64,
    pub elite_order_until: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EliteSignature {
    pub team: Vec<(u32, u32, bool, bool, bool)>,
    pub flags: Vec<(i32, u8, i32, bool)>,
    pub structures: Vec<(u32, bool)>,
    pub carts: Vec<(u32, bool)>,
    pub death: Option<(u32, bool, bool)>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct EliteTeamPlan {
    pub version: u32,
    pub signature: EliteSignature,
    pub contacts: Vec<Obs>,
    pub orders: BTreeMap<u32, EliteOrder>,
    pub advance: usize,
    pub elite_plan_at: i64,
    pub elite_order_until: i64,
    pub base_watch: Option<BaseWatch>,
}

#[derive(Clone, Debug)]
struct Member {
    id: u32,
    generation: u32,
    pos: P,
    hp: f64,
    role: &'static str,
    eligible: bool,
    recovering: bool,
    controlled: bool,
}

fn ratio(ar: &Arena, id: u32) -> f64 {
    let a = ar.a(id);
    if a.max_hp == Dec::ZERO {
        return 0.0;
    }
    (a.hp / a.max_hp).to_string().parse::<f64>().unwrap_or(0.0)
}

fn eligible(ar: &Arena, id: u32, now: i64) -> bool {
    let a = ar.a(id);
    a.alive()
        && !a.info.npc()
        && !ar.is_untargetable(id)
        && !ar.in_stasis(id)
        && !ar.buff_types(id, now).contains(&26)
}

fn members_for(ar: &Arena, camp: u8, now: i64) -> Vec<Member> {
    let mut members: Vec<Member> = ar
        .actors
        .values()
        .filter(|a| a.camp == camp && a.alive() && !a.info.npc())
        .map(|a| Member {
            id: a.id,
            generation: a.generation,
            pos: a.position_at(now),
            hp: ratio(ar, a.id),
            role: role_for_tank(a.info.tank_id),
            eligible: eligible(ar, a.id, now),
            recovering: ar
                .bots
                .brains
                .get(&a.id)
                .map_or(false, |b| b.repair_goal.is_some()),
            controlled: !a.human() && is_elite(ar, a.id),
        })
        .collect();
    members.sort_by_key(|m| m.id);
    members
}

#[inline]
fn mature(observed_at: i64, now: i64) -> bool {
    let age = now - observed_at;
    (REACTION_MS..=MEMORY_MS).contains(&age)
}

fn reports_for(
    ar: &Arena,
    members: &[Member],
    previous: Option<&EliteTeamPlan>,
    now: i64,
) -> Vec<Obs> {
    let mut reports: HashMap<u32, Obs> = HashMap::new();
    let mut ingest = |list: &[Obs]| {
        for obs in list {
            if !mature(obs.observed_at, now) {
                continue;
            }
            if let Some(old) = reports.get(&obs.id) {
                if old.observed_at >= obs.observed_at {
                    continue;
                }
            }
            reports.insert(obs.id, obs.clone());
        }
    };
    if let Some(prev) = previous {
        ingest(&prev.contacts);
    }
    for m in members {
        if let Some(b) = ar.bots.brains.get(&m.id) {
            ingest(&b.observations);
        }
    }
    let mut keys: Vec<u32> = reports.keys().copied().collect();
    keys.sort_unstable();
    keys.into_iter()
        .map(|k| reports.remove(&k).unwrap())
        .collect()
}

fn unit(start: P, end: P) -> P {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let length = dx.hypot(dy).max(1.0);
    (dx / length, dy / length)
}

fn offset(center: P, facing: P, forward: f64, lateral: f64) -> P {
    let (dx, dy) = facing;
    (
        center.0 + dx * forward - dy * lateral,
        center.1 + dy * forward + dx * lateral,
    )
}

fn centroid(members: &[&Member]) -> P {
    let n = members.len().max(1) as f64;
    (
        members.iter().map(|m| m.pos.0).sum::<f64>() / n,
        members.iter().map(|m| m.pos.1).sum::<f64>() / n,
    )
}

fn formation_core<'a>(members: &[&'a Member]) -> Vec<&'a Member> {
    let ready: Vec<&Member> = {
        let r: Vec<&Member> = members.iter().copied().filter(|m| !m.recovering).collect();
        if r.is_empty() {
            members.to_vec()
        } else {
            r
        }
    };
    let anchor = ready
        .iter()
        .copied()
        .min_by(|a, b| {
            let key = |m: &Member| {
                let cluster: f64 = ready
                    .iter()
                    .filter(|n| dist(m.pos, n.pos) <= 480.0)
                    .map(|n| 0.4 + 0.6 * n.hp)
                    .sum();
                (-cluster, m.role != "frontline", -m.hp, m.id)
            };
            let ka = key(a);
            let kb = key(b);
            ka.0.total_cmp(&kb.0)
                .then(ka.1.cmp(&kb.1))
                .then(ka.2.total_cmp(&kb.2))
                .then(ka.3.cmp(&kb.3))
        })
        .unwrap();
    ready
        .into_iter()
        .filter(|m| dist(m.pos, anchor.pos) <= 480.0)
        .collect()
}

fn goal_for(
    ar: &mut Arena,
    member: &Member,
    wanted: P,
    reserved: &[P],
    center: Option<P>,
    radius: Option<f64>,
    strict_spacing: bool,
) -> Option<P> {
    let wanted = ar.geometry.clamp_tank_position(wanted);
    if ar.bots.navigation.is_none() {
        ar.bots.navigation = Some(Navigation::new());
    }
    let mut nav = ar.bots.navigation.take().unwrap();
    let source = nav.nearest(&ar.geometry, member.pos);
    let reachable = source.map(|s| nav.reachable(&ar.geometry, s));

    let (base, steps) = match (center, radius) {
        (Some(c), Some(r)) => (
            (
                pyround((c.0 - 12.0) / 24.0) * 24 + 12,
                pyround((c.1 - 12.0) / 24.0) * 24 + 12,
            ),
            ((r / 24.0).ceil() as i64 + 1).min(12),
        ),
        _ => (
            (
                pyround((wanted.0 - 12.0) / 24.0) * 24 + 12,
                pyround((wanted.1 - 12.0) / 24.0) * 24 + 12,
            ),
            3,
        ),
    };

    let mut cells: Vec<P> = Vec::new();
    for dx in -steps..=steps {
        for dy in -steps..=steps {
            let p = ((base.0 + dx * 24) as f64, (base.1 + dy * 24) as f64);
            if let (Some(c), Some(r)) = (center, radius) {
                if dist(p, c) > r {
                    continue;
                }
            }
            cells.push(p);
        }
    }

    let cost = |point: P| -> (f64, P) {
        let rep: f64 = reserved
            .iter()
            .map(|&q| (64.0 - dist(point, q)).max(0.0) * 8.0)
            .sum();
        (dist(point, wanted) + rep, point)
    };

    let choose = |nav: &mut Navigation, mut candidates: Vec<P>| -> Option<P> {
        candidates.sort_by(|&a, &b| {
            let ca = cost(a);
            let cb = cost(b);
            ca.0.total_cmp(&cb.0)
                .then(ca.1 .0.total_cmp(&cb.1 .0))
                .then(ca.1 .1.total_cmp(&cb.1 .1))
        });
        let mut first_legal = None;
        for point in candidates {
            if strict_spacing && reserved.iter().any(|&q| dist(point, q) < 64.0) {
                continue;
            }
            if !nav.clear(&ar.geometry, point, point) {
                continue;
            }
            if first_legal.is_none() {
                first_legal = Some(point);
            }
            if let Some(ref reach) = reachable {
                if reach.contains(&(point.0 as i64, point.1 as i64)) {
                    return Some(point);
                }
            }
        }
        first_legal
    };

    let mut goal = choose(&mut nav, cells);
    if goal.is_none() && !strict_spacing {
        if center.is_none() || radius.is_none() {
            let mut wide = Vec::with_capacity(625);
            for dx in -12..=12 {
                for dy in -12..=12 {
                    wide.push(((base.0 + dx * 24) as f64, (base.1 + dy * 24) as f64));
                }
            }
            goal = choose(&mut nav, wide);
        }
        if goal.is_none() {
            if let Some(ref reach) = reachable {
                let all: Vec<P> = reach.iter().map(|&(x, y)| (x as f64, y as f64)).collect();
                goal = choose(&mut nav, all);
            }
        }
        if goal.is_none() && nav.clear(&ar.geometry, member.pos, member.pos) {
            goal = Some(member.pos);
        }
    }

    ar.bots.navigation = Some(nav);
    goal
}

#[allow(clippy::too_many_arguments)]
fn add_order(
    ar: &mut Arena,
    result: &mut BTreeMap<u32, EliteOrder>,
    member: &Member,
    task: &str,
    wanted: P,
    group: &str,
    stance: &str,
    radius: f64,
    center: Option<P>,
    hold_radius: Option<f64>,
    avoid: &[P],
    strict_spacing: bool,
    siege_target: Option<u32>,
) -> bool {
    let mut reserved: Vec<P> = avoid.to_vec();
    for o in result.values() {
        if o.group == group {
            reserved.push(o.goal);
        }
    }
    let Some(goal) = goal_for(
        ar,
        member,
        wanted,
        &reserved,
        center,
        hold_radius.map(|r| r - 8.0),
        strict_spacing,
    ) else {
        return false;
    };
    result.insert(
        member.id,
        EliteOrder {
            task: task.to_string(),
            goal,
            role: member.role.to_string(),
            focus: None,
            focus_generation: None,
            observed_at: 0,
            stance: stance.to_string(),
            group: group.to_string(),
            target_radius: radius,
            objective_center: center,
            hold_radius: hold_radius.unwrap_or(0.0),
            siege_target,
            ..Default::default()
        },
    );
    true
}

fn pick(
    available: &mut Vec<Member>,
    count: usize,
    point: P,
    group: &str,
    previous: Option<&EliteTeamPlan>,
    now: i64,
    holders: bool,
) -> Vec<Member> {
    if count == 0 || available.is_empty() {
        return vec![];
    }
    let sticky = previous.map_or(false, |p| now < p.elite_order_until);
    let cost = |m: &Member| -> (f64, u32) {
        let old_same = sticky
            && previous
                .and_then(|p| p.orders.get(&m.id))
                .map_or(false, |o| o.group == group);
        let role_adj = if holders {
            match m.role {
                "frontline" => -100.0,
                "fighter" => 0.0,
                "skirmisher" => 20.0,
                "support" => 110.0,
                "artillery" => 140.0,
                _ => 0.0,
            }
        } else {
            0.0
        };
        let health = (0.6 - m.hp).max(0.0) * 550.0;
        let score = dist(m.pos, point)
            + role_adj
            + health
            + if holders && !m.eligible { 1800.0 } else { 0.0 }
            + if holders && m.recovering { 1800.0 } else { 0.0 }
            - if old_same { 170.0 } else { 0.0 };
        (score, m.id)
    };
    let mut sorted = available.clone();
    sorted.sort_by(|a, b| {
        let ca = cost(a);
        let cb = cost(b);
        ca.0.total_cmp(&cb.0).then(ca.1.cmp(&cb.1))
    });
    let selected: Vec<Member> = sorted.into_iter().take(count).collect();
    let chosen: HashSet<u32> = selected.iter().map(|m| m.id).collect();
    available.retain(|m| !chosen.contains(&m.id));
    selected
}

fn uncontrolled_on<'a>(members: &'a [Member], point: P, radius: f64) -> Vec<&'a Member> {
    members
        .iter()
        .filter(|m| !m.controlled && m.eligible && dist(m.pos, point) <= radius)
        .collect()
}

fn tanks_only(reports: &[Obs]) -> Vec<&Obs> {
    reports.iter().filter(|s| !s.objective).collect()
}

#[inline]
fn capture_body(sample: &Obs) -> bool {
    sample.elite_tank_id.is_some()
}

fn published_flag_capture(flag: &Flag) -> u8 {
    let Some(w) = flag.wire.as_ref() else {
        return 0;
    };
    if w.index != flag.index || w.camp != flag.camp as i32 || w.locked != 0 || w.progress == 0 {
        return 0;
    }
    if w.progress < 0 {
        1
    } else {
        2
    }
}

fn flag_finish_holder<'a>(
    ar: &Arena,
    camp: u8,
    bots: &'a [Member],
    flags: &'a [Flag],
    previous: Option<&EliteTeamPlan>,
) -> Option<(&'a Flag, &'a Member)> {
    let scores = ar.pk.as_ref()?.scores;
    let remaining = WIN_SCORE - scores[camp as usize];
    if remaining <= 0 {
        return None;
    }
    let opposing: Vec<&Flag> = flags.iter().filter(|f| f.camp == 3 - camp).collect();
    let mut enemy_rate: i64 = opposing.iter().map(|f| f.score).sum();
    if flags.len() == 3 && opposing.len() == 3 {
        enemy_rate *= 2;
    }
    let enemy_ticks = if enemy_rate > 0 {
        let rem_e = (WIN_SCORE - scores[(3 - camp) as usize]) as f64;
        (rem_e / enemy_rate as f64).ceil()
    } else {
        f64::INFINITY
    };

    let mut best: Option<((i64, bool, bool, f64, f64, i32, u32), &Flag, &Member)> = None;
    for flag in flags {
        if flag.camp != camp || flag.score <= 0 {
            continue;
        }
        let ticks = ((remaining as f64) / (flag.score as f64)).ceil() as i64;
        if ticks > 6 || (ticks as f64) > enemy_ticks {
            continue;
        }
        for member in bots {
            if !member.eligible || member.recovering || member.hp < 0.4 {
                continue;
            }
            let distance = dist(member.pos, flag.position);
            let old = previous.and_then(|p| p.orders.get(&member.id));
            let returning = old.map_or(false, |o| {
                o.flag_finish_guard
                    && o.flag_index == Some(flag.index)
                    && o.member_generation == Some(member.generation)
                    && distance <= 180.0
            });
            if distance > 60.0 && !returning {
                continue;
            }
            let key = (
                ticks,
                distance > 60.0,
                !returning,
                -member.hp,
                distance,
                flag.index,
                member.id,
            );
            let better = match &best {
                None => true,
                Some((bk, _, _)) => key
                    .0
                    .cmp(&bk.0)
                    .then(key.1.cmp(&bk.1))
                    .then(key.2.cmp(&bk.2))
                    .then(key.3.total_cmp(&bk.3))
                    .then(key.4.total_cmp(&bk.4))
                    .then(key.5.cmp(&bk.5))
                    .then(key.6.cmp(&bk.6))
                    .is_lt(),
            };
            if better {
                best = Some((key, flag, member));
            }
        }
    }
    best.map(|(_, f, m)| (f, m))
}

fn flag_plan(
    ar: &mut Arena,
    camp: u8,
    members: &[Member],
    bots: &[Member],
    reports: &[Obs],
    previous: Option<&EliteTeamPlan>,
    now: i64,
) -> BTreeMap<u32, EliteOrder> {
    let mut result = BTreeMap::new();
    let flags: Vec<Flag> = ar
        .modes
        .occupy
        .as_ref()
        .map(|o| o.flags.iter().filter(|f| f.locked == 0).cloned().collect())
        .unwrap_or_default();
    if flags.is_empty() {
        return result;
    }
    let enemies = tanks_only(reports);
    let mut available: Vec<Member> = bots.to_vec();
    let mut groups: HashMap<i32, Vec<Member>> = HashMap::new();
    let by_index: HashMap<i32, &Flag> = flags.iter().map(|f| (f.index, f)).collect();
    let alerts: HashSet<i32> = flags
        .iter()
        .filter(|f| f.camp == camp && published_flag_capture(f) == 3 - camp)
        .map(|f| f.index)
        .collect();
    let mut responding: HashSet<u32> = HashSet::new();

    let finish = flag_finish_holder(ar, camp, bots, &flags, previous).map(|(f, m)| (f.index, m.id));
    if let Some((f_idx, m_id)) = finish {
        if let Some(pos_idx) = available.iter().position(|m| m.id == m_id) {
            let m = available.remove(pos_idx);
            groups.entry(f_idx).or_default().push(m);
        }
    }

    let continuation = |member: &Member| -> Option<i32> {
        let old = previous.and_then(|p| p.orders.get(&member.id))?;
        let index = old.flag_index?;
        let flag = by_index.get(&index)?;
        if old.member_generation != Some(member.generation) || member.recovering || !member.eligible
        {
            return None;
        }
        let close: Vec<&&Obs> = enemies
            .iter()
            .filter(|s| dist(s.pos, flag.position) <= 360.0)
            .collect();
        let returning = old.flag_backcap
            && now < old.elite_order_until
            && dist(member.pos, flag.position) > 60.0;
        if flag.camp == camp && close.is_empty() && !alerts.contains(&index) && !returning {
            return None;
        }
        if flags.len() > 1
            && close.len() >= bots.len()
            && flags.iter().any(|f| {
                f.index != flag.index
                    && f.camp != camp
                    && !enemies.iter().any(|s| dist(s.pos, f.position) <= 360.0)
            })
        {
            return None;
        }
        if now < old.elite_order_until {
            return Some(flag.index);
        }
        None
    };

    let snapshot_avail = available.clone();
    for member in snapshot_avail {
        if let Some(f_idx) = continuation(&member) {
            groups.entry(f_idx).or_default().push(member.clone());
            available.retain(|m| m.id != member.id);
            if previous
                .and_then(|p| p.orders.get(&member.id))
                .map_or(false, |o| o.flag_backcap)
            {
                responding.insert(member.id);
            }
        }
    }

    let enemy_score = ar.pk.as_ref().map_or(0, |p| p.scores[(3 - camp) as usize]);
    let mut tasks: Vec<(f64, i32, usize)> = Vec::new();
    for flag in &flags {
        let center = flag.position;
        let close: Vec<&&Obs> = enemies
            .iter()
            .filter(|s| dist(s.pos, center) <= 300.0)
            .collect();
        let on = close
            .iter()
            .filter(|s| capture_body(s) && dist(s.pos, center) <= 60.0)
            .count();
        let actual = uncontrolled_on(members, center, 60.0).len();
        let needed = if flag.camp != camp || !close.is_empty() {
            (on + 1).saturating_sub(actual)
        } else {
            0
        };
        if needed == 0 && close.is_empty() && flag.camp == camp {
            continue;
        }
        let size = needed.max((close.len() + 1).min(3));
        let nearest = available
            .iter()
            .map(|m| dist(m.pos, center))
            .fold(f64::INFINITY, f64::min);
        let nearest = if available.is_empty() { 0.0 } else { nearest };
        let mut priority = flag.score as f64 * 16.0 - nearest * 0.35
            + if flag.camp == camp && !close.is_empty() {
                180.0
            } else if flag.camp != 0 && flag.camp != camp {
                120.0
            } else {
                0.0
            }
            - if close.len() >= bots.len() && flags.len() > 1 {
                650.0
            } else {
                0.0
            };
        if flag.camp != 0 && flag.camp != camp && enemy_score >= 900 {
            priority += 450.0;
        }
        tasks.push((priority, flag.index, size));
    }
    tasks.sort_by(|a, b| (-a.0).total_cmp(&(-b.0)).then(a.1.cmp(&b.1)));

    for (_, f_idx, size) in tasks {
        if available.is_empty() {
            break;
        }
        let flag = by_index[&f_idx];
        let center = flag.position;
        let hostile = enemies
            .iter()
            .filter(|s| dist(s.pos, center) <= 300.0)
            .count();
        let other_open = flags.iter().any(|f| {
            f.index != flag.index
                && f.camp != camp
                && !enemies.iter().any(|s| dist(s.pos, f.position) <= 300.0)
        });
        if available.len() <= hostile && other_open {
            continue;
        }
        let group_name = format!("flag:{}", flag.index);
        let cur_len = groups.get(&flag.index).map_or(0, Vec::len);
        let count = size.saturating_sub(cur_len).min(available.len());
        let picked = pick(
            &mut available,
            count,
            center,
            &group_name,
            previous,
            now,
            true,
        );
        groups.entry(flag.index).or_default().extend(picked);
    }

    for member in available.drain(..) {
        let best_flag = flags
            .iter()
            .min_by(|a, b| {
                let key = |f: &Flag| {
                    let quiet_own =
                        f.camp == camp && !enemies.iter().any(|s| dist(s.pos, f.position) <= 360.0);
                    (
                        dist(member.pos, f.position)
                            + groups.get(&f.index).map_or(0, Vec::len) as f64 * 230.0
                            + if quiet_own { 300.0 } else { 0.0 }
                            - f.score as f64 * 9.0,
                        f.index,
                    )
                };
                let ka = key(a);
                let kb = key(b);
                ka.0.total_cmp(&kb.0).then(ka.1.cmp(&kb.1))
            })
            .unwrap();
        groups.entry(best_flag.index).or_default().push(member);
    }

    let capture_need =
        |flag: &Flag, groups: &HashMap<i32, Vec<Member>>, responding: &HashSet<u32>| -> usize {
            let center = flag.position;
            let close: Vec<&&Obs> = enemies
                .iter()
                .filter(|s| dist(s.pos, center) <= 480.0)
                .collect();
            if flag.camp == camp && close.is_empty() && !alerts.contains(&flag.index) {
                if let Some((fi, _)) = finish {
                    if flag.index == fi {
                        return 1usize.saturating_sub(uncontrolled_on(members, center, 60.0).len());
                    }
                }
                if groups
                    .get(&flag.index)
                    .map_or(false, |sq| sq.iter().any(|m| responding.contains(&m.id)))
                {
                    return 1;
                }
                return 0;
            }
            let on = close
                .iter()
                .filter(|s| capture_body(s) && dist(s.pos, center) <= 60.0)
                .count();
            (on + 1)
                .min(4)
                .saturating_sub(uncontrolled_on(members, center, 60.0).len())
        };

    let holder_cmp = |a: &Member, b: &Member, flag: &Flag, responding: &HashSet<u32>| -> Ordering {
        let key = |m: &Member| {
            let guarding = finish.map_or(false, |(fi, mi)| fi == flag.index && mi == m.id);
            (
                !guarding,
                dist(m.pos, flag.position) > 60.0,
                !responding.contains(&m.id),
                m.hp < 0.4,
                !matches!(m.role, "frontline" | "fighter"),
                dist(m.pos, flag.position),
                m.id,
            )
        };
        let ka = key(a);
        let kb = key(b);
        ka.0.cmp(&kb.0)
            .then(ka.1.cmp(&kb.1))
            .then(ka.2.cmp(&kb.2))
            .then(ka.3.cmp(&kb.3))
            .then(ka.4.cmp(&kb.4))
            .then(ka.5.total_cmp(&kb.5))
            .then(ka.6.cmp(&kb.6))
    };

    // Borrow spare ready cover when a member of a flag squad is recovering
    for flag in &flags {
        let has_recovering = groups.get(&flag.index).map_or(false, |sq| {
            !sq.is_empty() && sq.iter().any(|m| m.recovering)
        });
        if !has_recovering {
            continue;
        }
        let ready_len = groups.get(&flag.index).map_or(0, |sq| {
            sq.iter().filter(|m| m.eligible && !m.recovering).count()
        });
        let mut deficit = capture_need(flag, &groups, &responding).saturating_sub(ready_len);
        while deficit > 0 {
            let mut spares: Vec<(Member, i32)> = Vec::new();
            for donor in &flags {
                if donor.index == flag.index {
                    continue;
                }
                let mut donor_ready: Vec<Member> = groups
                    .get(&donor.index)
                    .map(|sq| {
                        sq.iter()
                            .filter(|m| m.eligible && !m.recovering)
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                donor_ready.sort_by(|a, b| holder_cmp(a, b, donor, &responding));
                let need_d = capture_need(donor, &groups, &responding);
                for m in donor_ready.into_iter().skip(need_d) {
                    spares.push((m, donor.index));
                }
            }
            if spares.is_empty() {
                break;
            }
            let (member, donor_index) = spares
                .into_iter()
                .min_by(|a, b| {
                    dist(a.0.pos, flag.position)
                        .total_cmp(&dist(b.0.pos, flag.position))
                        .then((-a.0.hp).total_cmp(&(-b.0.hp)))
                        .then(a.0.id.cmp(&b.0.id))
                })
                .unwrap();
            if let Some(d_sq) = groups.get_mut(&donor_index) {
                d_sq.retain(|m| m.id != member.id);
            }
            groups.entry(flag.index).or_default().push(member);
            deficit -= 1;
        }
    }

    // Respond to public backcap alerts
    let mut sorted_alerts: Vec<i32> = alerts.iter().copied().collect();
    sorted_alerts.sort_unstable();
    for index in sorted_alerts {
        let flag = by_index[&index];
        groups.entry(index).or_default();
        if groups[&index].iter().any(|m| responding.contains(&m.id)) {
            continue;
        }
        let mut options: Vec<(Member, i32)> = groups[&index]
            .iter()
            .filter(|m| m.eligible && !m.recovering && m.hp >= 0.4)
            .map(|m| (m.clone(), index))
            .collect();
        for donor in &flags {
            let donor_index = donor.index;
            if donor_index == index
                || alerts.contains(&donor_index)
                || (donor.camp != camp && enemy_score >= 900)
            {
                continue;
            }
            let mut ready: Vec<Member> = groups
                .get(&donor_index)
                .map(|sq| {
                    sq.iter()
                        .filter(|m| m.eligible && !m.recovering)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            ready.sort_by(|a, b| holder_cmp(a, b, donor, &responding));
            let close = enemies
                .iter()
                .filter(|s| dist(s.pos, donor.position) <= 480.0)
                .count();
            let preserve = capture_need(donor, &groups, &responding).max(if close > 0 {
                (close + 1).min(3)
            } else {
                0
            });
            for m in ready.into_iter().skip(preserve) {
                if m.hp >= 0.4 && !responding.contains(&m.id) {
                    options.push((m, donor_index));
                }
            }
        }
        if options.is_empty() {
            continue;
        }
        let (member, donor_index) = options
            .into_iter()
            .min_by(|a, b| {
                dist(a.0.pos, flag.position)
                    .total_cmp(&dist(b.0.pos, flag.position))
                    .then((-a.0.hp).total_cmp(&(-b.0.hp)))
                    .then(a.0.id.cmp(&b.0.id))
            })
            .unwrap();
        if donor_index != index {
            if let Some(d_sq) = groups.get_mut(&donor_index) {
                d_sq.retain(|m| m.id != member.id);
            }
            groups.entry(index).or_default().push(member.clone());
        }
        responding.insert(member.id);
    }

    for flag in &flags {
        let Some(squad) = groups.get(&flag.index) else {
            continue;
        };
        if squad.is_empty() {
            continue;
        }
        let center = flag.position;
        let group_name = format!("flag:{}", flag.index);
        let close: Vec<&&Obs> = enemies
            .iter()
            .filter(|s| dist(s.pos, center) <= 480.0)
            .collect();
        let actual = uncontrolled_on(members, center, 60.0);
        let actual_pos: Vec<P> = actual.iter().map(|m| m.pos).collect();
        let need = capture_need(flag, &groups, &responding);
        let mut candidates: Vec<Member> = squad
            .iter()
            .filter(|m| m.eligible && !m.recovering)
            .cloned()
            .collect();
        candidates.sort_by(|a, b| holder_cmp(a, b, flag, &responding));
        candidates.truncate(need);

        let mut holders: HashSet<u32> = HashSet::new();
        let mut slots: Vec<P> = if need + actual.len() > 1 {
            vec![(-48.0, 0.0), (48.0, 0.0), (0.0, -48.0), (0.0, 48.0)]
        } else {
            vec![(0.0, 0.0)]
        };
        for member in &candidates {
            if slots.is_empty() {
                break;
            }
            let best_idx = (0..slots.len())
                .min_by(|&i, &j| {
                    let key = |d: P| {
                        let p = (center.0 + d.0, center.1 + d.1);
                        let crowd: f64 = actual
                            .iter()
                            .map(|a| (64.0 - dist(p, a.pos)).max(0.0))
                            .sum();
                        (crowd, dist(member.pos, p), d)
                    };
                    let ki = key(slots[i]);
                    let kj = key(slots[j]);
                    ki.0.total_cmp(&kj.0)
                        .then(ki.1.total_cmp(&kj.1))
                        .then(ki.2 .0.total_cmp(&kj.2 .0))
                        .then(ki.2 .1.total_cmp(&kj.2 .1))
                })
                .unwrap();
            let off = slots.remove(best_idx);
            let wanted = (center.0 + off.0, center.1 + off.1);
            if add_order(
                ar,
                &mut result,
                member,
                "flag_hold",
                wanted,
                &group_name,
                "hold",
                300.0,
                Some(center),
                Some(60.0),
                &actual_pos,
                true,
                None,
            ) {
                holders.insert(member.id);
            }
        }
        let mut cover: Vec<&Member> = squad.iter().filter(|m| !holders.contains(&m.id)).collect();
        cover.sort_by_key(|m| m.id);
        let approach = if !close.is_empty() {
            close
                .iter()
                .min_by(|a, b| {
                    dist(a.pos, center)
                        .total_cmp(&dist(b.pos, center))
                        .then(a.id.cmp(&b.id))
                })
                .unwrap()
                .pos
        } else {
            ar.geometry.spawn(3 - camp, 0, false)
        };
        let facing = unit(center, approach);
        let cover_len = cover.len();
        for (i, member) in cover.into_iter().enumerate() {
            let forward = match member.role {
                "frontline" => 150.0,
                "fighter" => 75.0,
                "skirmisher" => 100.0,
                "support" => -100.0,
                "artillery" => -150.0,
                _ => 75.0,
            };
            let wanted = offset(
                center,
                facing,
                forward,
                (i as f64 - (cover_len as f64 - 1.0) / 2.0) * 96.0,
            );
            let stance = if flag.camp == camp {
                "defend"
            } else {
                "engage"
            };
            add_order(
                ar,
                &mut result,
                member,
                "flag_cover",
                wanted,
                &group_name,
                stance,
                480.0,
                Some(center),
                None,
                &actual_pos,
                false,
                None,
            );
        }
        for member in squad {
            if let Some(order) = result.get_mut(&member.id) {
                let old = previous.and_then(|p| p.orders.get(&member.id));
                let same = old.map_or(false, |o| {
                    o.flag_index == Some(flag.index)
                        && o.member_generation == Some(member.generation)
                });
                let mut deadline = if same {
                    old.map_or(0, |o| o.elite_order_until)
                } else {
                    0
                };
                if deadline <= now {
                    let speed = (ar.a(member.id).stat_i("iSpeed") as f64).max(90.0);
                    let travel = dist(member.pos, center) / speed * 1000.0;
                    let dur = (travel + flag.capture_ms as f64 + 1800.0).clamp(4500.0, 15000.0);
                    deadline = now + pyround(dur);
                }
                order.flag_index = Some(flag.index);
                order.member_generation = Some(member.generation);
                order.elite_order_until = deadline;
                order.flag_backcap = responding.contains(&member.id);
                order.flag_finish_guard =
                    finish.map_or(false, |(fi, mi)| mi == member.id && fi == flag.index);
            }
        }
    }

    result
}

fn base_damage_alarm(
    ar: &Arena,
    home_id: u32,
    enemy_home_id: u32,
    previous_watch: Option<&BaseWatch>,
    now: i64,
    uncovered: bool,
) -> (bool, BaseWatch) {
    let home = ar.a(home_id);
    let same = previous_watch.map_or(false, |o| {
        o.id == home.id && o.generation == home.generation
    });
    let hp = home.hp.to_string().parse::<f64>().unwrap_or(0.0);
    let mut deadline = if same {
        previous_watch.map_or(0, |o| o.elite_order_until)
    } else {
        0
    };
    let emergency = uncovered && ratio(ar, home_id) < ratio(ar, enemy_home_id);
    if !emergency {
        deadline = 0;
    } else if same {
        let old_hp = previous_watch.map_or(hp, |o| o.hp);
        if hp < old_hp - 1.0 {
            deadline = now + 8000;
        }
    }
    let watch = BaseWatch {
        id: home.id,
        generation: home.generation,
        hp,
        elite_order_until: deadline,
    };
    (home.alive() && now < deadline, watch)
}

fn base_plan(
    ar: &mut Arena,
    camp: u8,
    bots: &[Member],
    reports: &[Obs],
    previous: Option<&EliteTeamPlan>,
    now: i64,
) -> (BTreeMap<u32, EliteOrder>, Option<BaseWatch>) {
    let home_id = ar
        .actors
        .values()
        .find(|a| a.info.flag("base") && a.camp == camp)
        .map(|a| a.id);
    let enemy_home_id = ar
        .actors
        .values()
        .find(|a| a.info.flag("base") && a.camp == 3 - camp)
        .map(|a| a.id);
    let (Some(home_id), Some(enemy_home_id)) = (home_id, enemy_home_id) else {
        return (BTreeMap::new(), None);
    };
    let home_pos = ar.a(home_id).position;
    let enemy_home_pos = ar.a(enemy_home_id).position;
    let threats: Vec<&Obs> = reports
        .iter()
        .filter(|s| !s.structure && !s.barrier && dist(s.pos, home_pos) < 660.0)
        .collect();
    let mut available: Vec<Member> = bots.to_vec();
    let mut result = BTreeMap::new();
    let (damaged, watch) = base_damage_alarm(
        ar,
        home_id,
        enemy_home_id,
        previous.and_then(|p| p.base_watch.as_ref()),
        now,
        threats.is_empty(),
    );
    if !threats.is_empty() || damaged {
        let critical =
            ratio(ar, home_id) < 0.4 || threats.iter().any(|s| dist(s.pos, home_pos) < 360.0);
        let mut count = if critical {
            threats.len() + 1
        } else {
            (threats.len() + 1).min(3)
        };
        if damaged {
            count = count.max(if critical { 3 } else { 2 });
        }
        count = count.min(available.len());
        let defenders = pick(
            &mut available,
            count,
            home_pos,
            "base:defend",
            previous,
            now,
            true,
        );
        let approach = if !threats.is_empty() {
            threats
                .iter()
                .min_by(|a, b| {
                    dist(a.pos, home_pos)
                        .total_cmp(&dist(b.pos, home_pos))
                        .then(a.hp.total_cmp(&b.hp))
                        .then(a.id.cmp(&b.id))
                })
                .unwrap()
                .pos
        } else {
            enemy_home_pos
        };
        let facing = unit(home_pos, approach);
        let def_len = defenders.len();
        for (i, member) in defenders.iter().enumerate() {
            let forward = if member.role == "frontline" {
                250.0
            } else {
                150.0
            };
            let wanted = offset(
                home_pos,
                facing,
                forward,
                (i as f64 - (def_len as f64 - 1.0) / 2.0) * 96.0,
            );
            add_order(
                ar,
                &mut result,
                member,
                "base_defend",
                wanted,
                "base:defend",
                "defend",
                720.0,
                Some(home_pos),
                None,
                &[],
                false,
                None,
            );
        }
    }

    let enemy_unlocks = unlocked_by(ar, enemy_home_id);
    let mut structures: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| {
            a.camp == 3 - camp
                && a.alive()
                && (a.info.flag("base") || a.info.flag("map_turret"))
                && !turret_locked(ar, a.id)
        })
        .map(|a| a.id)
        .collect();
    let ref_group: Vec<&Member> = if available.is_empty() {
        bots.iter().collect()
    } else {
        available.iter().collect()
    };
    let ref_center = centroid(&ref_group);
    structures.sort_by(|&a, &b| {
        let key = |aid: u32| {
            let act = ar.a(aid);
            let prio = if act.info.flag("base") {
                0u8
            } else if enemy_unlocks.contains(&aid) {
                1
            } else {
                2
            };
            (prio, dist(ref_center, act.position), aid)
        };
        let ka = key(a);
        let kb = key(b);
        ka.0.cmp(&kb.0)
            .then(ka.1.total_cmp(&kb.1))
            .then(ka.2.cmp(&kb.2))
    });
    if structures.is_empty() {
        structures.push(enemy_home_id);
    }
    let mut target_id = structures[0];
    if !available.is_empty() {
        let leader_id = available
            .iter()
            .max_by(|a, b| {
                (a.role == "frontline")
                    .cmp(&(b.role == "frontline"))
                    .then(a.hp.total_cmp(&b.hp))
                    .then((-(a.id as i64)).cmp(&(-(b.id as i64))))
            })
            .unwrap()
            .id;
        for &sid in &structures {
            if firing_position(ar, leader_id, sid, now, None).is_some() {
                target_id = sid;
                break;
            }
        }
    }
    let target_pos = ar.a(target_id).position;
    for member in &available {
        let point = firing_position(ar, member.id, target_id, now, None);
        let task = if point.is_some() {
            "base_push"
        } else {
            "clear_path"
        };
        add_order(
            ar,
            &mut result,
            member,
            task,
            point.unwrap_or(target_pos),
            "base:push",
            "engage",
            600.0,
            Some(target_pos),
            None,
            &[],
            false,
            Some(target_id),
        );
    }
    (result, Some(watch))
}

fn cart_intercept_center(ar: &Arena, cart_id: u32, member: &Member, now: i64) -> (P, Option<P>) {
    let cart = ar.a(cart_id);
    let center = cart.position_at(now);
    let st = cart.st::<BombCartState>();
    let speed = st.cart_speed as f64;
    if !cart.alive() || speed <= 0.0 || member.recovering || dist(member.pos, center) <= 400.0 {
        return (center, None);
    }
    let own_speed = (ar.speed(member.id, now) as f64).max(1.0);
    let future = |seconds: f64| -> (P, P) {
        let mut remaining = speed * seconds;
        let mut point = center;
        for &endpoint in st.route.iter().skip(st.route_index) {
            let length = dist(point, endpoint);
            if length >= remaining && length > 0.0 {
                let r = remaining / length;
                return (
                    (
                        point.0 + (endpoint.0 - point.0) * r,
                        point.1 + (endpoint.1 - point.1) * r,
                    ),
                    endpoint,
                );
            }
            remaining -= length;
            point = endpoint;
        }
        (point, point)
    };
    let mut seconds = (dist(member.pos, center) / own_speed).min(10.0);
    for _ in 0..3 {
        let (pt, _) = future(seconds);
        seconds = (dist(member.pos, pt) / own_speed).min(10.0);
    }
    let (pt, ep) = future(seconds);
    (pt, Some(ep))
}

#[allow(clippy::too_many_arguments)]
fn route_point(
    ar: &mut Arena,
    cart_id: u32,
    is_bomb_cart: bool,
    member: &Member,
    slot: usize,
    count: usize,
    pushing: bool,
    result: &mut BTreeMap<u32, EliteOrder>,
    group: &str,
    task: &str,
    now: i64,
) {
    let cart = ar.a(cart_id);
    let cart_alive = cart.alive();
    let cart_center = if cart_alive {
        cart.position_at(now)
    } else {
        cart.spawn
    };
    let mut center = cart_center;
    let mut end = if is_bomb_cart {
        let st = cart.st::<BombCartState>();
        if !st.route.is_empty() {
            st.route[st.route_index.min(st.route.len() - 1)]
        } else {
            center
        }
    } else {
        let st = cart.st::<CowState>();
        if !st.route.is_empty() {
            st.route[st.route_index.min(st.route.len() - 1)]
        } else {
            center
        }
    };
    if !pushing && is_bomb_cart && cart_alive {
        let (c2, next_pt) = cart_intercept_center(ar, cart_id, member, now);
        center = c2;
        if let Some(np) = next_pt {
            end = np;
        }
    }
    let facing = unit(center, end);
    let side = (slot as f64 - (count as f64 - 1.0) / 2.0) * 72.0;
    let wanted = offset(center, facing, if pushing { 48.0 } else { 96.0 }, side);
    let radius = if is_bomb_cart { 200.0 } else { 240.0 };
    if add_order(
        ar,
        result,
        member,
        task,
        wanted,
        group,
        if pushing { "hold" } else { "defend" },
        if radius == 240.0 { 400.0 } else { 360.0 },
        Some(center),
        Some(radius),
        &[],
        false,
        None,
    ) {
        if let Some(o) = result.get_mut(&member.id) {
            o.route_intercept = center != cart_center;
            o.cart_center = Some(cart_center);
        }
    }
}

fn escort_continuity(
    ar: &Arena,
    cart_id: u32,
    bots: &[Member],
    previous: Option<&EliteTeamPlan>,
    now: i64,
    urgent: bool,
) -> HashMap<u32, i64> {
    let mut held = HashMap::new();
    let cart = ar.a(cart_id);
    if !cart.alive() || urgent {
        return held;
    }
    let center = cart.position_at(now);
    let Some(prev) = previous else {
        return held;
    };
    for member in bots {
        let Some(old) = prev.orders.get(&member.id) else {
            continue;
        };
        if member.eligible
            || member.hp < 0.6
            || member.recovering
            || dist(member.pos, center) > 200.0
            || old.group != "bomb:escort"
            || old.cart_generation != Some(cart.generation)
            || old.member_generation != Some(member.generation)
        {
            continue;
        }
        let deadline = if old.escort_continuity {
            if now >= old.elite_order_until {
                continue;
            }
            old.elite_order_until
        } else if old.escort_eligible == Some(true) {
            now + 6000
        } else {
            continue;
        };
        held.insert(member.id, deadline);
    }
    held
}

fn escort_plan(
    ar: &mut Arena,
    camp: u8,
    members: &[Member],
    bots: &[Member],
    reports: &[Obs],
    previous: Option<&EliteTeamPlan>,
    now: i64,
) -> BTreeMap<u32, EliteOrder> {
    let own_id = ar
        .actors
        .values()
        .find(|a| a.info.flag("bomb_cart") && a.camp == camp)
        .map(|a| a.id);
    let enemy_id = ar
        .actors
        .values()
        .find(|a| a.info.flag("bomb_cart") && a.camp == 3 - camp)
        .map(|a| a.id);
    let (Some(own_id), Some(enemy_id)) = (own_id, enemy_id) else {
        return BTreeMap::new();
    };
    let own_alive = ar.a(own_id).alive();
    let enemy_alive = ar.a(enemy_id).alive();
    let own_gen = ar.a(own_id).generation;
    let own_pos = if own_alive {
        ar.a(own_id).position_at(now)
    } else {
        ar.a(own_id).spawn
    };
    let enemy_pos = if enemy_alive {
        ar.a(enemy_id).position_at(now)
    } else {
        ar.a(enemy_id).spawn
    };
    let enemies = tanks_only(reports);
    let pressure = enemies
        .iter()
        .filter(|s| capture_body(s) && dist(s.pos, own_pos) <= 300.0)
        .count();
    let guards = enemies
        .iter()
        .filter(|s| capture_body(s) && dist(s.pos, enemy_pos) <= 280.0)
        .count();
    let own_progress = escort::progress(ar, own_id, now);
    let enemy_progress = escort::progress(ar, enemy_id, now);
    let actual = uncontrolled_on(members, own_pos, 200.0).len();
    let mut count = 1usize
        .max(3usize.saturating_sub(actual))
        .max((pressure + 1).saturating_sub(actual));
    let urgent = enemy_progress > own_progress + 0.15 || enemy_progress > 0.8;
    if urgent {
        count = 1.max(count.min(bots.len().saturating_sub(guards.max(2))));
    }
    if own_progress > 0.87 {
        count = count.max(bots.len().saturating_sub(1));
    }
    let mut majority = 0usize;
    if pressure >= 3 {
        majority = count.max(bots.len().min((pressure + 1).saturating_sub(actual)));
        count = bots.len();
    }
    if !enemy_alive {
        count = bots.len();
    }
    if !own_alive {
        count = 0;
    }

    let continuity = escort_continuity(ar, own_id, bots, previous, now, urgent);
    let retained: Vec<Member> = bots
        .iter()
        .filter(|m| continuity.contains_key(&m.id))
        .cloned()
        .collect();
    let mut available: Vec<Member> = bots
        .iter()
        .filter(|m| !continuity.contains_key(&m.id))
        .cloned()
        .collect();

    let mut interceptor: Option<Member> = None;
    if pressure >= 3 && own_alive && enemy_alive {
        let local: Vec<&Member> = available
            .iter()
            .filter(|m| {
                m.eligible
                    && !m.recovering
                    && dist(m.pos, enemy_pos) <= 200.0
                    && previous
                        .and_then(|p| p.orders.get(&m.id))
                        .map_or(false, |o| o.group == "bomb:intercept")
            })
            .collect();
        let eligible_avail = available
            .iter()
            .filter(|m| m.eligible && !m.recovering)
            .count();
        if !local.is_empty() && eligible_avail > majority {
            let best_id = local
                .into_iter()
                .min_by(|a, b| {
                    dist(a.pos, enemy_pos)
                        .total_cmp(&dist(b.pos, enemy_pos))
                        .then(a.id.cmp(&b.id))
                })
                .unwrap()
                .id;
            if let Some(idx) = available.iter().position(|m| m.id == best_id) {
                interceptor = Some(available.remove(idx));
                count = majority;
            }
        }
    }

    let mut escorts = retained;
    let pick_n = available.len().min(count);
    escorts.extend(pick(
        &mut available,
        pick_n,
        own_pos,
        "bomb:escort",
        previous,
        now,
        true,
    ));
    if let Some(inter) = interceptor {
        available.push(inter);
    }
    escorts.sort_by_key(|m| m.id);
    available.sort_by_key(|m| m.id);

    let mut result = BTreeMap::new();
    let esc_len = escorts.len();
    for (i, member) in escorts.iter().enumerate() {
        route_point(
            ar,
            own_id,
            true,
            member,
            i,
            esc_len,
            true,
            &mut result,
            "bomb:escort",
            "bomb_escort",
            now,
        );
        if let Some(o) = result.get_mut(&member.id) {
            o.cart_generation = Some(own_gen);
            o.member_generation = Some(member.generation);
            o.escort_eligible = Some(member.eligible);
            if let Some(&deadline) = continuity.get(&member.id) {
                o.escort_continuity = true;
                o.elite_order_until = deadline;
            }
        }
    }
    let av_len = available.len();
    for (i, member) in available.iter().enumerate() {
        route_point(
            ar,
            enemy_id,
            true,
            member,
            i,
            av_len,
            false,
            &mut result,
            "bomb:intercept",
            "bomb_intercept",
            now,
        );
    }
    if own_alive && own_progress > 0.87 {
        let on = enemies
            .iter()
            .filter(|s| capture_body(s) && dist(s.pos, own_pos) <= 200.0)
            .count();
        let need = (on + 1).saturating_sub(actual);
        let herders = ar.a(own_id).st::<BombCartState>().herders.clone();
        let mut contributors: Vec<&Member> = escorts
            .iter()
            .filter(|m| {
                m.eligible && m.hp >= 0.40 && !m.recovering && dist(m.pos, own_pos) <= 200.0
            })
            .collect();
        contributors.sort_by(|a, b| {
            let ka = (!herders.contains(&a.id), dist(a.pos, own_pos), -a.hp, a.id);
            let kb = (!herders.contains(&b.id), dist(b.pos, own_pos), -b.hp, b.id);
            ka.0.cmp(&kb.0)
                .then(ka.1.total_cmp(&kb.1))
                .then(ka.2.total_cmp(&kb.2))
                .then(ka.3.cmp(&kb.3))
        });
        for member in contributors.into_iter().take(need) {
            if let Some(o) = result.get_mut(&member.id) {
                o.final_push = true;
            }
        }
    }
    result
}

fn cow_plan(
    ar: &mut Arena,
    camp: u8,
    members: &[Member],
    bots: &[Member],
    reports: &[Obs],
    previous: Option<&EliteTeamPlan>,
    now: i64,
) -> BTreeMap<u32, EliteOrder> {
    let own_id = ar
        .actors
        .values()
        .find(|a| {
            a.info.flag("cow_object") && a.camp == camp && !a.st::<CowState>().route.is_empty()
        })
        .map(|a| a.id);
    let enemy_id = ar
        .actors
        .values()
        .find(|a| {
            a.info.flag("cow_object") && a.camp == 3 - camp && !a.st::<CowState>().route.is_empty()
        })
        .map(|a| a.id);
    let (Some(own_id), Some(enemy_id)) = (own_id, enemy_id) else {
        return BTreeMap::new();
    };
    let own = ar.a(own_id);
    let enemy = ar.a(enemy_id);
    let own_alive = own.alive();
    let enemy_alive = enemy.alive();
    let offense = if enemy_alive {
        enemy.position_at(now)
    } else {
        enemy.spawn
    };
    let defense = if own_alive {
        own.position_at(now)
    } else {
        own.spawn
    };
    let threats = tanks_only(reports)
        .iter()
        .filter(|s| dist(s.pos, defense) <= 400.0)
        .count();
    let stealing = own_alive && (own.motion.is_some() || threats > 0);
    let mut available: Vec<Member> = bots.to_vec();
    let actual = uncontrolled_on(members, offense, 240.0).len();
    let mut count = 1usize.max(2usize.saturating_sub(actual));
    if !stealing {
        count = count.max(bots.len().saturating_sub(1));
    }
    if !enemy_alive {
        count = 0;
    }
    let pick_n = bots.len().min(count);
    let escorts = pick(
        &mut available,
        pick_n,
        offense,
        "cow:escort",
        previous,
        now,
        true,
    );
    let mut result = BTreeMap::new();
    let esc_len = escorts.len();
    for (i, member) in escorts.iter().enumerate() {
        route_point(
            ar,
            enemy_id,
            false,
            member,
            i,
            esc_len,
            true,
            &mut result,
            "cow:escort",
            "escort",
            now,
        );
    }
    if stealing || !enemy_alive {
        let av_len = available.len();
        for (i, member) in available.iter().enumerate() {
            route_point(
                ar,
                own_id,
                false,
                member,
                i,
                av_len,
                false,
                &mut result,
                "cow:defend",
                "defend",
                now,
            );
        }
    } else if !available.is_empty() {
        let total = bots.len();
        for (idx, member) in available.iter().enumerate() {
            route_point(
                ar,
                enemy_id,
                false,
                member,
                esc_len + idx,
                total,
                true,
                &mut result,
                "cow:escort",
                "escort",
                now,
            );
        }
    }
    result
}

fn survival_plan(
    ar: &mut Arena,
    camp: u8,
    bots: &[Member],
    reports: &[Obs],
    _now: i64,
) -> BTreeMap<u32, EliteOrder> {
    let center = if ar.geometry.id == 40 {
        (1092.0, 840.0)
    } else {
        (1092.0, 852.0)
    };
    let enemies = tanks_only(reports);
    let towards = if !enemies.is_empty() {
        enemies
            .iter()
            .min_by(|a, b| {
                dist(a.pos, center)
                    .total_cmp(&dist(b.pos, center))
                    .then(a.id.cmp(&b.id))
            })
            .unwrap()
            .pos
    } else {
        ar.geometry.spawn(3 - camp, 0, false)
    };
    let facing = unit(center, towards);
    let mut alive_counts = [0usize; 3];
    if let Some(pk) = ar.pk.as_ref() {
        for &id in pk.stats.keys() {
            if let Some(a) = ar.actors.get(&id) {
                if a.alive() && matches!(a.camp, 1 | 2) {
                    alive_counts[a.camp as usize] += 1;
                }
            }
        }
    }
    let conservative = alive_counts[camp as usize] < alive_counts[(3 - camp) as usize];
    let warned = ar
        .modes
        .death
        .as_ref()
        .map_or(false, |d| d.collapse_warned || d.collapse_started);
    let mut result = BTreeMap::new();
    let mut ordered: Vec<&Member> = bots.iter().collect();
    ordered.sort_by_key(|m| (m.role != "frontline", m.role == "support", m.id));
    let ord_len = ordered.len();
    for (i, member) in ordered.into_iter().enumerate() {
        let mut forward = match member.role {
            "frontline" => 105.0,
            "fighter" => 35.0,
            "skirmisher" => 60.0,
            "support" => -100.0,
            "artillery" => -120.0,
            _ => 35.0,
        };
        if conservative {
            forward -= 45.0;
        }
        let lateral = (i as f64 - (ord_len as f64 - 1.0) / 2.0) * 70.0;
        let point = offset(center, facing, forward, lateral);
        add_order(
            ar,
            &mut result,
            member,
            if warned { "survive" } else { "skirmish" },
            point,
            "survive:team",
            if conservative { "regroup" } else { "hold" },
            if warned { 450.0 } else { 720.0 },
            Some(center),
            Some(if warned { 250.0 } else { 310.0 }),
            &[],
            false,
            None,
        );
    }
    result
}

fn pk_plan(
    ar: &mut Arena,
    camp: u8,
    bots: &[Member],
    reports: &[Obs],
    previous: Option<&EliteTeamPlan>,
    advance_out: &mut usize,
    now: i64,
) -> BTreeMap<u32, EliteOrder> {
    let mut result = BTreeMap::new();
    let mut available: Vec<Member> = bots.to_vec();
    let enemies = tanks_only(reports);
    let bot_refs: Vec<&Member> = bots.iter().collect();
    let team_center = centroid(&formation_core(&bot_refs));
    let nearby_fight = enemies.iter().any(|s| dist(s.pos, team_center) < 700.0);

    if !nearby_fight && matches!(ar.geometry.id, 1 | 18 | 21) {
        let objective: Option<(String, P)> = if ar.geometry.id == 18 {
            ar.actors
                .values()
                .find(|a| a.info.flag("totem") && a.camp == 3 - camp && a.alive())
                .map(|a| ("totem".to_string(), a.spawn))
        } else if ar.geometry.id == 21 {
            lightning_goal(ar, bots[0].id, now)
        } else {
            ar.modes.maya.as_ref().and_then(|maya| {
                if !maya.announced || maya.quest.finished {
                    return None;
                }
                let hunting = maya.quest.hunter == camp;
                let target_camp = if hunting { 3 - camp } else { camp };
                let chief = ar
                    .actors
                    .values()
                    .find(|a| a.info.flag("chieftain") && a.camp == target_camp)?;
                let point = if hunting {
                    reports
                        .iter()
                        .find(|s| s.id == chief.id)
                        .map(|s| s.pos)
                        .unwrap_or(chief.spawn)
                } else {
                    chief.position_at(now)
                };
                Some(("maya_quest".to_string(), point))
            })
        };
        if let Some((task, obj_pos)) = objective {
            let count = if bots.len() < 4 { 1 } else { 2 };
            let squad = pick(
                &mut available,
                count,
                obj_pos,
                "pk:objective",
                previous,
                now,
                false,
            );
            let sq_len = squad.len();
            let facing = unit(obj_pos, ar.geometry.spawn(3 - camp, 0, false));
            for (i, member) in squad.iter().enumerate() {
                let point = offset(
                    obj_pos,
                    facing,
                    -120.0,
                    (i as f64 - (sq_len as f64 - 1.0) / 2.0) * 96.0,
                );
                add_order(
                    ar,
                    &mut result,
                    member,
                    &task,
                    point,
                    "pk:objective",
                    "engage",
                    600.0,
                    Some(obj_pos),
                    None,
                    &[],
                    false,
                    None,
                );
            }
        }
    }

    if available.is_empty() {
        return result;
    }

    let avail_refs: Vec<&Member> = available.iter().collect();
    let core = formation_core(&avail_refs);
    let team_center = centroid(&core);
    let near: Vec<&&Obs> = enemies
        .iter()
        .filter(|s| dist(s.pos, team_center) < 1100.0)
        .collect();
    let (mut center, facing) = if !near.is_empty() {
        let target = near
            .iter()
            .min_by(|a, b| {
                (dist(a.pos, team_center) + a.hp * 300.0)
                    .total_cmp(&(dist(b.pos, team_center) + b.hp * 300.0))
                    .then(a.id.cmp(&b.id))
            })
            .unwrap();
        let f = unit(team_center, target.pos);
        (offset(target.pos, f, -280.0, 0.0), f)
    } else {
        let start = ar.geometry.spawn(camp, 0, false);
        let end = ar.geometry.spawn(3 - camp, 0, false);
        let stage = *advance_out;
        let fraction = [0.50, 0.70, 0.86][stage.min(2)];
        let c = (
            start.0 + (end.0 - start.0) * fraction,
            start.1 + (end.1 - start.1) * fraction,
        );
        if dist(team_center, c) < 180.0 {
            *advance_out = (stage + 1).min(2);
        }
        (c, unit(start, end))
    };

    let spread = available
        .iter()
        .map(|m| dist(m.pos, team_center))
        .fold(0.0_f64, f64::max);
    let separated = available.len() > 1 && spread > 540.0 && !near.iter().any(|s| s.hp < 0.25);
    if separated && near.is_empty() {
        let anchor = available
            .iter()
            .min_by(|a, b| {
                let sum_a: f64 = available.iter().map(|n| dist(a.pos, n.pos)).sum();
                let sum_b: f64 = available.iter().map(|n| dist(b.pos, n.pos)).sum();
                sum_a
                    .total_cmp(&sum_b)
                    .then((a.role != "frontline").cmp(&(b.role != "frontline")))
                    .then(a.id.cmp(&b.id))
            })
            .unwrap();
        center = offset(anchor.pos, facing, 72.0, 0.0);
    }

    let mut ordered: Vec<&Member> = available.iter().collect();
    ordered.sort_by_key(|m| (m.role != "frontline", m.role == "support", m.id));
    let ord_len = ordered.len();
    for (i, member) in ordered.into_iter().enumerate() {
        let forward = match member.role {
            "frontline" => 100.0,
            "fighter" => 20.0,
            "skirmisher" => 55.0,
            "support" => -100.0,
            "artillery" => -120.0,
            _ => 20.0,
        };
        let point = offset(
            center,
            facing,
            forward,
            (i as f64 - (ord_len as f64 - 1.0) / 2.0) * 90.0,
        );
        let regroup = separated
            && dist(member.pos, team_center) > 420.0
            && !near.iter().any(|s| dist(member.pos, s.pos) < 360.0);
        let task = if regroup {
            "regroup"
        } else if near.is_empty() && matches!(ar.geometry.id, 34 | 35) {
            "clear_path"
        } else {
            "skirmish"
        };
        let stance = if regroup {
            "regroup"
        } else if !near.is_empty() {
            "engage"
        } else {
            "rotate"
        };
        add_order(
            ar,
            &mut result,
            member,
            task,
            point,
            "pk:team",
            stance,
            720.0,
            None,
            None,
            &[],
            false,
            None,
        );
    }
    result
}

fn focus_pass(
    result: &mut BTreeMap<u32, EliteOrder>,
    reports: &[Obs],
    members: &[Member],
    previous: Option<&EliteTeamPlan>,
    now: i64,
) {
    let mut groups: Vec<String> = result
        .values()
        .map(|o| o.group.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    groups.sort();
    let friends: HashMap<u32, &Member> = members.iter().map(|m| (m.id, m)).collect();
    let all_tanks = tanks_only(reports);

    for group in groups {
        let ids: Vec<u32> = result
            .iter()
            .filter(|(_, o)| o.group == group)
            .map(|(&i, _)| i)
            .collect();
        let squad: Vec<&Member> = ids.iter().filter_map(|i| friends.get(i).copied()).collect();
        let ready: Vec<&Member> = {
            let r: Vec<&Member> = squad.iter().copied().filter(|m| !m.recovering).collect();
            if r.is_empty() {
                squad
            } else {
                r
            }
        };
        let center = centroid(&ready);
        let orders_here: Vec<&EliteOrder> = ids.iter().map(|i| &result[i]).collect();
        let mut contacts: Vec<&Obs> = all_tanks
            .iter()
            .copied()
            .filter(|s| {
                orders_here
                    .iter()
                    .any(|o| dist(s.pos, o.goal) <= o.target_radius)
            })
            .collect();
        if contacts.is_empty() {
            let siege_ids: HashSet<u32> =
                orders_here.iter().filter_map(|o| o.siege_target).collect();
            contacts = reports
                .iter()
                .filter(|s| {
                    siege_ids.contains(&s.id)
                        || (s.bomb_cart && group == "bomb:intercept")
                        || (s.robo && dist(s.pos, center) < 500.0)
                })
                .collect();
        }
        if contacts.is_empty() {
            continue;
        }
        let value = |contact: &Obs| -> (f64, u32) {
            let support = ready
                .iter()
                .filter(|m| dist(m.pos, contact.pos) <= 650.0)
                .count() as i64;
            let opposition = all_tanks
                .iter()
                .filter(|s| dist(s.pos, contact.pos) <= 350.0)
                .count() as i64;
            let peel = members
                .iter()
                .any(|m| m.hp < 0.5 && dist(m.pos, contact.pos) < 260.0);
            let sticking = previous.map_or(0, |prev| {
                ids.iter()
                    .filter(|i| {
                        prev.orders.get(*i).map_or(false, |o| {
                            o.focus == Some(contact.id)
                                && o.focus_generation == Some(contact.generation)
                        })
                    })
                    .count()
            });
            let control = contact.elite_control_ms > now - contact.observed_at + 180;
            let score = dist(center, contact.pos)
                + contact.hp * 270.0
                + contact.elite_shield * 220.0
                + if contact.elite_guarded { 650.0 } else { 0.0 }
                - if control { 100.0 } else { 0.0 }
                + (opposition - support).max(0) as f64 * 130.0
                - support as f64 * 40.0
                - if peel { 180.0 } else { 0.0 }
                - (sticking * 25).min(100) as f64;
            (score, contact.id)
        };
        let focus = contacts
            .into_iter()
            .min_by(|a, b| {
                let va = value(a);
                let vb = value(b);
                va.0.total_cmp(&vb.0).then(va.1.cmp(&vb.1))
            })
            .unwrap();
        let focus_id = focus.id;
        let focus_gen = focus.generation;
        let focus_obs_at = focus.observed_at;
        let focus_pos = focus.pos;
        for ident in ids {
            if let Some(order) = result.get_mut(&ident) {
                if dist(focus_pos, order.goal) <= order.target_radius {
                    order.focus = Some(focus_id);
                    order.focus_generation = Some(focus_gen);
                    order.observed_at = focus_obs_at;
                }
            }
        }
    }
}

fn signature_for(ar: &Arena, camp: u8, members: &[Member]) -> EliteSignature {
    let team = members
        .iter()
        .map(|m| (m.id, m.generation, m.controlled, m.eligible, m.recovering))
        .collect();
    let mode = ar.geometry.id;
    let mut sig = EliteSignature {
        team,
        ..Default::default()
    };
    if FLAG_MAPS.contains(&mode) {
        if let Some(occ) = ar.modes.occupy.as_ref() {
            sig.flags = occ
                .flags
                .iter()
                .map(|f| {
                    (
                        f.index,
                        f.camp,
                        f.locked,
                        f.camp == camp && published_flag_capture(f) == 3 - camp,
                    )
                })
                .collect();
        }
    } else if BASE_MAPS.contains(&mode) {
        sig.structures = ar
            .actors
            .values()
            .filter(|a| a.info.flag("base") || a.info.flag("map_turret"))
            .map(|a| (a.id, a.alive()))
            .collect();
    } else if mode == 70 {
        sig.carts = ar
            .actors
            .values()
            .filter(|a| a.info.flag("bomb_cart"))
            .map(|a| (a.id, a.alive()))
            .collect();
    } else if DEATH_MAPS.contains(&mode) {
        if let Some(d) = ar.modes.death.as_ref() {
            sig.death = Some((d.round_number, d.collapse_warned, d.collapse_started));
        }
    }
    sig
}

fn fresh_orders(orders_map: &BTreeMap<u32, EliteOrder>, now: i64) -> BTreeMap<u32, EliteOrder> {
    let mut out = BTreeMap::new();
    for (&ident, order) in orders_map {
        let mut val = order.clone();
        if val.focus.is_some() && !mature(val.observed_at, now) {
            val.focus = None;
            val.focus_generation = None;
            val.observed_at = 0;
        }
        out.insert(ident, val);
    }
    out
}

/// Exact port of `bot_teamwork.resolve_order(arena, actor, order, own_delivered, now)`.
pub fn resolve_order(ar: &mut Arena, id: u32, order: &EliteOrder, now: i64) -> EliteOrder {
    let mut result = order.clone();
    let a = ar.a(id);
    if !BASE_MAPS.contains(&ar.geometry.id) || a.human() || a.info.npc() {
        return result;
    }
    if result.task == "base_defend" {
        result.siege_target = None;
        result.hold_radius = 0.0;
        return result;
    }
    if !matches!(result.task.as_str(), "base_push" | "clear_path") {
        return result;
    }
    let pos = a.position_at(now);
    let enemy_camp = 3 - a.camp;
    let home_id = ar
        .actors
        .values()
        .find(|x| x.camp == enemy_camp && x.info.flag("base"))
        .map(|x| x.id);
    let home_unlocks = home_id.map(|hid| unlocked_by(ar, hid)).unwrap_or_default();
    let chosen = result.siege_target;
    let mut structures: Vec<u32> = ar
        .actors
        .values()
        .filter(|x| {
            x.camp == enemy_camp
                && (x.info.flag("base") || x.info.flag("map_turret"))
                && x.alive()
                && !turret_locked(ar, x.id)
        })
        .map(|x| x.id)
        .collect();
    structures.sort_by(|&x, &y| {
        let key = |aid: u32| {
            let act = ar.a(aid);
            let prio = if act.info.flag("base") {
                0u8
            } else if home_unlocks.contains(&aid) {
                1
            } else {
                2
            };
            (Some(aid) != chosen, prio, dist(pos, act.position), aid)
        };
        let kx = key(x);
        let ky = key(y);
        kx.0.cmp(&ky.0)
            .then(kx.1.cmp(&ky.1))
            .then(kx.2.total_cmp(&ky.2))
            .then(kx.3.cmp(&ky.3))
    });
    result.hold_radius = 0.0;
    result.siege_target = None;
    for &tid in &structures {
        if let Some(point) = firing_position(ar, id, tid, now, None) {
            result.task = "base_push".into();
            result.goal = point;
            result.stance = "engage".into();
            result.siege_target = Some(tid);
            result.objective_center = Some(ar.a(tid).position);
            return result;
        }
    }
    if let Some(tid) = structures.first().copied().or(home_id) {
        let tpos = ar.a(tid).position;
        result.task = "clear_path".into();
        result.goal = tpos;
        result.stance = "engage".into();
        result.objective_center = Some(tpos);
    }
    result
}

/// Exact port of `bot_teamwork.orders(arena, camp, now)`.
pub fn orders(ar: &mut Arena, camp: u8, now: i64) -> BTreeMap<u32, EliteOrder> {
    let pk_finished = ar.pk.as_ref().map_or(true, |p| p.finished);
    let round_result = ar
        .modes
        .death
        .as_ref()
        .map_or(false, |d| d.round_phase == RoundPhase::Result);
    if !matches!(camp, 1 | 2)
        || pk_finished
        || round_result
        || !is_supported_map(ar.geometry.id)
        || ar.tank_test
        || ar.bots.room_type == 4
    {
        return BTreeMap::new();
    }
    let members = members_for(ar, camp, now);
    let bots: Vec<Member> = members.iter().filter(|m| m.controlled).cloned().collect();
    if bots.is_empty() {
        return BTreeMap::new();
    }
    let signature = signature_for(ar, camp, &members);
    if let Some(prev) = ar.bots.elite_teams.get(&camp) {
        if prev.version == VERSION && prev.signature == signature && now < prev.elite_plan_at {
            return fresh_orders(&prev.orders, now);
        }
    }
    let previous = ar.bots.elite_teams.get(&camp).cloned();
    let reports = reports_for(ar, &members, previous.as_ref(), now);
    let mode = ar.geometry.id;
    let mut advance = previous.as_ref().map_or(0, |p| p.advance);
    let mut base_watch = previous.as_ref().and_then(|p| p.base_watch.clone());
    let mut result = if FLAG_MAPS.contains(&mode) {
        flag_plan(ar, camp, &members, &bots, &reports, previous.as_ref(), now)
    } else if BASE_MAPS.contains(&mode) {
        let (res, bw) = base_plan(ar, camp, &bots, &reports, previous.as_ref(), now);
        base_watch = bw;
        res
    } else if mode == 70 {
        escort_plan(ar, camp, &members, &bots, &reports, previous.as_ref(), now)
    } else if matches!(mode, 20 | 36) {
        cow_plan(ar, camp, &members, &bots, &reports, previous.as_ref(), now)
    } else if DEATH_MAPS.contains(&mode) {
        survival_plan(ar, camp, &bots, &reports, now)
    } else {
        pk_plan(
            ar,
            camp,
            &bots,
            &reports,
            previous.as_ref(),
            &mut advance,
            now,
        )
    };
    focus_pass(&mut result, &reports, &members, previous.as_ref(), now);
    let lease = previous.as_ref().map_or(0, |p| p.elite_order_until);
    let plan = EliteTeamPlan {
        version: VERSION,
        signature,
        contacts: reports,
        orders: result.clone(),
        advance,
        elite_plan_at: now + PLAN_MS,
        elite_order_until: if now < lease { lease } else { now + ORDER_MS },
        base_watch: if BASE_MAPS.contains(&mode) {
            base_watch
        } else {
            None
        },
    };
    ar.bots.elite_teams.insert(camp, plan);
    fresh_orders(&result, now)
}
