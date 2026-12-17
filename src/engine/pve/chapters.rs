//! Unified PvE chapter controller (Map 201 + Chapters 1–9 full 49 normal / 44 hard stages,
//! multi-wave progression, barrier door opening, Boss encounters, Booster stat + active combat escort,
//! and S1707/S1708 finish).

use super::super::arena::{Arena, Info, Kind};
use super::super::data::{skill, RowExt};
use super::super::geometry::{dist, P};
use super::super::kits::Kit;
use super::super::map_objects;
use super::super::num::{d, dl};
use super::super::protocol::{hp_packet, removed, Packet, Packets};
use super::hazards::{self, PveHazard};
use super::movement::{ground_move, stop_npc};
use super::npc::{PveNpcKit, PveNpcState, PVE_NPC_KIT};
use super::rules::PveRunState;
use super::shots;
use serde_json::{json, Value};

fn freeze_actors(ar: &mut Arena, now: i64) {
    for actor in ar.actors.values_mut() {
        actor.position = actor.position_at(now);
        actor.motion = None;
    }
}

#[derive(Clone, Debug)]
pub struct PendingSpawn {
    pub point: i64,
    pub position: P,
    pub template: i64,
    pub camp: u8,
    pub due_at: i64,
    pub is_boss: bool,
    pub is_elite: bool,
    pub authored: Option<AuthoredSpawn>,
}

#[derive(Clone, Debug)]
pub struct AuthoredSpawn {
    pub rule: i64,
    pub remaining: i64,
    pub looping: bool,
    pub interval: i64,
}

#[derive(Clone, Debug, Default)]
pub struct PveChapterRuntime {
    pub run: PveRunState,
    pub balance: Option<super::balance::PveBalanceProfile>,
    pub hazards: Vec<PveHazard>,
    hazards_initialized: bool,
    pub pending_spawns: Vec<PendingSpawn>,
    pub active_rules: Vec<i64>,
    pub stopped_rules: Vec<i64>,
    pub deferred_rules: Vec<i64>,
    pub disabled_zones: Vec<i64>,
    pub rule_kills: std::collections::HashMap<i64, i64>,
    pub boss_kills: i64,
    pub goal_kills: std::collections::HashMap<i64, i64>,
    pub switches: Vec<i64>,
    pub claimed_guns: Vec<i64>,
    pub allies_called: bool,
    pub at_exit: bool,
    pub bridge: bool,
    pub laser_disabled: bool,
    pub escort_done: Vec<i64>,
    pub deferred_boss: Vec<i64>,
    pub crossing_latched: bool,
    /// Pre-planned wave 2 and wave 3 (Boss) spawns for Chapters 1–9 (non-201 maps).
    pub wave2_queue: Vec<(i64, P, i64)>,
    pub boss_spawn: Option<(i64, P, i64)>,
    pub chapter: u8,
    pub difficulty: u8,
    /// Stage: 0 = Wave 1 / un-staged, 1..N = current authored stage.
    pub stage: u8,
    pub ambush_triggered: bool,
    pub ambush_id: Option<u32>,
    pub boss_stage_started: bool,
    pub boss_spawned: bool,
    pub boss_id: Option<u32>,
    pub zone_done: Vec<i64>,
    pub rescued: Vec<u32>,
    pub next_ai_at: i64,
    pub player_id: u32,
    /// Active Booster (Trợ Thủ) combat escort state.
    pub booster_active: bool,
    pub booster_atk: i64,
    pub booster_hp: i64,
    pub next_booster_atk_at: i64,
    pub next_booster_heal_at: i64,
}

fn is_switch_template(tpl: i64) -> bool {
    matches!(tpl, 416 | 1416)
}

fn is_laser_door_template(tpl: i64) -> bool {
    matches!(tpl, 414 | 415 | 1414)
}

fn is_hostage_template(tpl: i64) -> bool {
    matches!(
        tpl,
        265 | 266
            | 409
            | 440
            | 612
            | 613
            | 1409
            | 353
            | 342
            | 1350
            | 1351
            | 1353
            | 2612
            | 2613
            | 2673
            | 2676
    )
}

fn is_helper_template(tpl: i64) -> bool {
    matches!(tpl, 261 | 263 | 264)
}

fn is_chapter2_decor(tpl: i64) -> bool {
    matches!(tpl, 409 | 414 | 415 | 416 | 440 | 612 | 613)
}

fn is_chapter3_decor(tpl: i64) -> bool {
    matches!(tpl, 1409 | 1414 | 1416 | 1440 | 353 | 342)
}

fn is_chapter4_decor(tpl: i64) -> bool {
    matches!(tpl, 1350 | 1351 | 1353 | 2612 | 2613 | 2673 | 2676)
}

fn is_chapter5_decor(tpl: i64) -> bool {
    matches!(tpl, 517..=520 | 522 | 524..=527 | 567 | 578)
}

fn is_chapter6_decor(tpl: i64) -> bool {
    matches!(tpl, 717..=721 | 3110112 | 3110113)
}

fn is_chapter7_decor(tpl: i64) -> bool {
    matches!(tpl, 3130108 | 3130210 | 3130211)
}

fn is_chapter8_9_decor(tpl: i64) -> bool {
    matches!(
        tpl,
        3150209 | 3150210 | 3160112 | 3160113 | 3160115 | 3160116
    )
}

fn is_decor_for_chapter(chapter: u8, tpl: i64) -> bool {
    match chapter {
        1 => tpl == 255 || is_hostage_template(tpl) || is_helper_template(tpl),
        2 => is_chapter2_decor(tpl),
        3 => is_chapter3_decor(tpl),
        4 => is_chapter4_decor(tpl),
        5 => is_chapter5_decor(tpl),
        6 => is_chapter6_decor(tpl),
        7 => is_chapter7_decor(tpl),
        _ => is_chapter8_9_decor(tpl),
    }
}

fn chapter_stages(map_id: i64) -> Option<&'static [u8]> {
    match map_id {
        204 => Some(&[1, 2, 3, 5, 6, 7, 8]),
        205 => Some(&[1, 3, 4, 5]),
        203 => Some(&[1, 2, 3]),
        206 => Some(&[1, 2, 3, 4, 5]),
        401 => Some(&[1, 2, 3, 4, 5]),
        402 => Some(&[1, 2, 3, 4, 5]),
        403 => Some(&[1, 2, 3, 4]),
        404 => Some(&[1, 2, 3, 4, 5, 6]),
        405 => Some(&[1, 2, 3, 4, 5]),
        406 => Some(&[1, 2, 3, 4]),
        701 => Some(&[1, 2, 3, 4, 5]),
        702 => Some(&[1, 2, 3, 4]),
        703 => Some(&[1, 2]),
        501 => Some(&[1, 2, 3, 4, 5, 6]),
        502 => Some(&[1, 2, 3, 4, 5, 6, 7]),
        503 => Some(&[1, 2, 3, 4, 5, 6]),
        601 => Some(&[1, 2, 3, 4, 5]),
        602 => Some(&[1, 2]),
        603 => Some(&[1, 2, 3, 4, 5]),
        _ => None,
    }
}

fn chapter_boss_template(map_id: i64) -> Option<i64> {
    match map_id {
        201 => Some(1120),
        211 => Some(614),
        212 => Some(625),
        213 => Some(633),
        401 => Some(413),
        403 => Some(422),
        304 => Some(1331),
        306 => Some(1332),
        702 => Some(2641),
        703 => Some(2610),
        503 => Some(515),
        506 => Some(566),
        602 => Some(710),
        603 => Some(715),
        30101 => Some(3110108),
        30102 => Some(3110211),
        30103 => Some(3110312),
        31201 => Some(3120106),
        31202 => Some(3120209),
        31203 => Some(3120309),
        31302 => Some(3130209),
        31303 => Some(3130313),
        31401 => Some(3140111),
        31402 => Some(3140209),
        31403 => Some(3140314),
        31501 => Some(3150109),
        31502 => Some(3150208),
        31503 => Some(3150314),
        31601 => Some(3160111),
        31602 => Some(3160211),
        _ => None,
    }
}

fn chapter3_goals(map_id: i64) -> &'static [(i64, i64)] {
    match map_id {
        405 => &[(1437, 2)],
        406 => &[(1430, 1)],
        301 => &[(322, 4)],
        302 => &[(346, 4)],
        303 => &[(347, 1), (359, 1)],
        _ => &[],
    }
}

fn is_objective_record(map_id: i64, chapter: u8, row: &Value, tpl: i64) -> bool {
    let camp = row.get("camp").and_then(Value::as_i64).unwrap_or(0);
    let repeat = row.get("repeat").and_then(Value::as_i64).unwrap_or(0);
    let point = row.get("point").and_then(Value::as_i64).unwrap_or(0);
    match chapter {
        1 => {
            let wave = row.get("wave").and_then(Value::as_u64).unwrap_or(0) as u8;
            let in_stage = chapter_stages(map_id).map_or(false, |s| s.contains(&wave))
                || (map_id == 205 && wave == 0);
            in_stage
                && camp == 0
                && repeat >= 0
                && tpl != 255
                && !is_hostage_template(tpl)
                && !is_helper_template(tpl)
        }
        2 => camp == 0 && repeat >= 0 && !is_chapter2_decor(tpl),
        3 => {
            camp != 1
                && repeat >= 0
                && !is_chapter3_decor(tpl)
                && (camp == 0 || (map_id == 405 && matches!(tpl, 1408 | 1421 | 1437)))
        }
        4 => {
            if map_id == 703 && point == 105 {
                false
            } else if map_id == 305 {
                repeat == 0 && matches!(tpl, 1321..=1324)
            } else {
                camp == 0 && repeat >= 0 && !is_chapter4_decor(tpl)
            }
        }
        5 => {
            !matches!((map_id, point), (502, 33) | (503, 15))
                && camp == 0
                && repeat >= 0
                && !is_chapter5_decor(tpl)
        }
        6 => {
            !(map_id == 601 && point == 53)
                && !(map_id == 602 && point == 171 && tpl != 710)
                && camp == 0
                && repeat >= 0
                && !is_chapter6_decor(tpl)
        }
        7 => camp == 0 && repeat >= 0 && !is_chapter7_decor(tpl),
        _ => camp == 0 && repeat >= 0 && !is_chapter8_9_decor(tpl),
    }
}

fn crossing_ends(map_id: i64) -> Option<(P, P)> {
    match map_id {
        501 => Some(((588.0, 1548.0), (540.0, 1500.0))),
        502 => Some(((1116.0, 900.0), (1092.0, 828.0))),
        603 => Some(((1188.0, 2916.0), (996.0, 2892.0))),
        31302 => Some(((348.0, 324.0), (468.0, 324.0))),
        _ => None,
    }
}

fn chapter2_switches(map_id: i64) -> &'static [(i64, i64, f64)] {
    match map_id {
        402 => &[(67, 3, 96.0)],
        403 => &[(63, 2, 72.0), (62, 3, 72.0), (61, 4, 72.0), (68, 65, 96.0)],
        _ => &[],
    }
}

fn is_invisible_marker_or_trap(tpl: i64) -> bool {
    tpl == 255
        || matches!(
            tpl,
            517 | 518
                | 519
                | 520
                | 524
                | 525
                | 526
                | 567
                | 718
                | 719
                | 720
                | 721
                | 3110112
                | 3130108
                | 3130210
                | 3130211
        )
}

fn chapter_of_map(map_id: i64) -> u8 {
    match map_id {
        201 | 203 | 204 | 205 | 206 => 1,
        211..=213 | 401..=403 => 2,
        404..=406 | 301..=303 => 3,
        701..=703 | 304..=306 => 4,
        501..=506 => 5,
        601..=603 | 30101..=30103 => 6,
        31201..=31203 | 31301..=31303 => 7,
        31401..=31403 | 31501..=31503 => 8,
        31601 | 31602 => 9,
        _ => 1,
    }
}

fn chapter8_9_damage_total(ar: &Arena) -> super::super::num::Dec {
    let mut total = super::super::num::Dec::ZERO;
    let Some(spawns) = ar.geometry.data.get("pve_spawns").and_then(Value::as_array) else {
        return total;
    };
    for spawn in spawns {
        if spawn.get("camp").and_then(Value::as_i64).unwrap_or(0) != 0 {
            continue;
        }
        let repeat = spawn.get("repeat").and_then(Value::as_i64).unwrap_or(0);
        if repeat < 0 {
            continue;
        }
        let templates: Vec<i64> = spawn
            .get("templates")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_i64)
            .collect();
        for template in templates {
            if matches!(
                template,
                3150209 | 3150210 | 3160112 | 3160113 | 3160115 | 3160116
            ) {
                continue;
            }
            if let Ok(stats) = super::balance::PveBalanceProfile::source_npc_stats(template) {
                let hp = stats.get("iHp").map(|value| dl(value)).unwrap_or_default();
                total += hp * d(repeat + 1);
            }
        }
    }
    total
}

fn is_chapter8_9_boss(map_id: i64, template: i64) -> bool {
    matches!(
        (map_id, template),
        (31401, 3140111)
            | (31402, 3140209)
            | (31403, 3140314)
            | (31501, 3150109)
            | (31502, 3150208)
            | (31503, 3150314)
            | (31601, 3160111)
            | (31602, 3160211)
    )
}

/// `pve_chapter1._patrol`: select exactly one authored graph edge and return
/// its first remaining raw waypoint. Unlike `patrol_goal`, this does not snap
/// through successive short legs; the chapter-5 factory exit hook uses it
/// before the spawn snapshot.
fn authored_patrol_waypoint(ar: &mut Arena, id: u32, now: i64) -> P {
    let pos = ar.a(id).position_at(now);
    if ar.a(id).st::<PveNpcState>().route_queue.is_empty() {
        let point = ar.a(id).st::<PveNpcState>().route_point;
        let previous = ar.a(id).st::<PveNpcState>().route_previous;
        let logic_id = ar.a(id).info.int("pve_logic");
        let next: Vec<i64> = ar
            .geometry
            .data
            .get("pve_logics")
            .and_then(Value::as_array)
            .and_then(|logics| {
                logics
                    .iter()
                    .find(|logic| logic.get("id").and_then(Value::as_i64) == Some(logic_id))
            })
            .and_then(|logic| logic.get("points").and_then(Value::as_array))
            .and_then(|points| {
                points
                    .iter()
                    .find(|node| node.get("id").and_then(Value::as_i64) == Some(point))
            })
            .and_then(|node| node.get("next").and_then(Value::as_array))
            .map(|items| items.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        if next.is_empty() {
            return pos;
        }
        let options: Vec<i64> = next
            .iter()
            .copied()
            .filter(|candidate| Some(*candidate) != previous)
            .collect();
        let choices = if options.is_empty() { &next } else { &options };
        let end = ar.rng.choice(choices);
        let edge = ar
            .geometry
            .data
            .get("pve_paths")
            .and_then(Value::as_array)
            .and_then(|paths| {
                paths.iter().find(|path| {
                    let Some(ends) = path.get("ends").and_then(Value::as_array) else {
                        return false;
                    };
                    let a = ends.first().and_then(Value::as_i64);
                    let b = ends.get(1).and_then(Value::as_i64);
                    (a == Some(point) && b == Some(end)) || (a == Some(end) && b == Some(point))
                })
            });
        let Some(edge) = edge else { return pos };
        let first = edge
            .get("ends")
            .and_then(Value::as_array)
            .and_then(|ends| ends.first())
            .and_then(Value::as_i64);
        let mut route: Vec<P> = edge
            .get("points")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|value| {
                let xy = value.as_array()?;
                Some((xy.first()?.as_f64()?, xy.get(1)?.as_f64()?))
            })
            .filter(|waypoint| {
                ar.a(id).info.flag("pve_flying") || ar.geometry.can_walk_to(*waypoint)
            })
            .collect();
        if first != Some(point) {
            route.reverse();
        }
        let state = ar.am(id).st_mut::<PveNpcState>();
        state.route_queue = route;
        state.route_previous = Some(point);
        state.route_point = end;
    }
    while ar
        .a(id)
        .st::<PveNpcState>()
        .route_queue
        .first()
        .is_some_and(|waypoint| dist(pos, *waypoint) < 24.0)
    {
        ar.am(id).st_mut::<PveNpcState>().route_queue.remove(0);
    }
    ar.a(id)
        .st::<PveNpcState>()
        .route_queue
        .first()
        .copied()
        .unwrap_or(pos)
}

fn boss_title_for_map(map_id: i64, chapter: u8) -> String {
    match map_id {
        201 => "BOSS Lính Đánh Thuê".into(),
        204 => "BOSS Pháo Đài Sấm Sét".into(),
        205 => "BOSS Thiết Giáp Tiền Tuyến".into(),
        203 => "BOSS Thủ Lĩnh Mỏ Vàng".into(),
        206 => "BOSS Kẻ Bắt Cóc".into(),
        403 => "BOSS Nhện Siêu Cấp".into(),
        303 => "BOSS Chiến Hạm Trọng Yếu".into(),
        306 => "BOSS Tank Cuồng Bạo".into(),
        506 => "BOSS Thủ Lĩnh Hành Tinh".into(),
        30103 => "BOSS Bá Tước Dooku".into(),
        31303 => "BOSS Red Bee Tối Thượng".into(),
        31503 => "BOSS Nguồn Gốc Tận Thế".into(),
        31602 => "BOSS Nữ Thần Báo Thù".into(),
        _ => format!("BOSS Chương {chapter}"),
    }
}

fn add_stat(stats: &mut std::collections::HashMap<String, String>, key: &str, delta: i64) {
    if delta == 0 {
        return;
    }
    let cur = stats
        .get(key)
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);
    stats.insert(
        key.into(),
        format!("{}", (cur + delta as f64).round() as i64),
    );
}

impl PveChapterRuntime {
    /// `pve_rules.record_hp`: track credited player damage in the legacy result
    /// row and the M29 lowest-HP ledger when a hostile PvE NPC loses health.
    pub fn record_hp(ar: &mut Arena, id: u32, before: super::super::num::Dec) {
        let Some(target) = ar.actors.get(&id) else {
            return;
        };
        let Some(player_id) = ar
            .actors
            .values()
            .find(|actor| actor.info.human && actor.camp == 1)
            .map(|actor| actor.id)
        else {
            return;
        };
        if ar.pk.as_ref().is_some_and(|pk| pk.finished)
            || !target.info.flag("pve_npc")
            || target.camp == ar.a(player_id).camp
            || target.info.flag("pve_unscored")
        {
            return;
        }
        let after = target.hp;
        let maximum = target.max_hp;
        let camp = target.camp;
        let credit = target.damage_credit;
        let loss = (before - after).max(super::super::num::Dec::ZERO);
        if loss <= super::super::num::Dec::ZERO {
            return;
        }
        let credited = credit.is_some_and(|(source_id, generation)| {
            ar.actors.get(&source_id).is_some_and(|source| {
                if source.generation != generation || source.camp == camp {
                    return false;
                }
                let owner_id = if source_id == player_id {
                    player_id
                } else {
                    source.info.int("owner") as u32
                };
                ar.actors
                    .get(&owner_id)
                    .is_some_and(|owner| owner_id == player_id && owner.camp == source.camp)
            })
        });
        ar.pve_score_ledger
            .record_hp(id, maximum, before, after, credited);
        if credited {
            ar.pve_damage += loss;
            if let Some(stats) = ar.pk.as_mut().and_then(|pk| pk.stats.get_mut(&player_id)) {
                stats[6] =
                    super::super::geometry::pyround(super::super::num::to_f64(ar.pve_damage));
            }
        }
    }

    fn sync_result_ledger(&mut self, ar: &Arena) {
        self.run.damage = ar.pve_damage;
        self.run.ledger = ar.pve_score_ledger.clone();
    }

    /// `pve_chapter2..8_9.object_destroyed`: destroying a map object executes its
    /// authored `pve_scripts` (`kind = 3/4/5/7`).
    pub fn object_destroyed(ar: &mut Arena, obj_id: u32, now: i64) -> Packets {
        if ar.pk.as_ref().is_some_and(|pk| pk.finished) {
            return vec![];
        }
        let chapter = chapter_of_map(ar.geometry.id);
        if chapter < 2 {
            return vec![];
        }
        if let Some(mut runtime) = ar.modes.pve.take() {
            let packets = runtime.apply_object_destroyed(ar, obj_id, now);
            ar.modes.pve = Some(runtime);
            return packets;
        }
        ar.pve_pending_destroyed_objects.push((obj_id, now));
        vec![]
    }

    fn apply_object_destroyed(&mut self, ar: &mut Arena, obj_id: u32, now: i64) -> Packets {
        if ar.geometry.id == 506 {
            let inst = obj_id & 0x03ff_ffff;
            let sw = match inst {
                20068 => Some(1i64),
                20069 => Some(2i64),
                20070 => Some(3i64),
                _ => None,
            };
            if let Some(zid) = sw {
                if !self.switches.contains(&zid) {
                    self.switches.push(zid);
                }
            }
        }
        let scripts: Option<Vec<Value>> = ar
            .geometry
            .data
            .get("npcs")
            .and_then(Value::as_array)
            .and_then(|rows| {
                rows.iter().find(|r| {
                    r.get("instance")
                        .and_then(Value::as_u64)
                        .map(|inst| (3u32 << 26) | (inst as u32))
                        == Some(obj_id)
                })
            })
            .and_then(|r| r.get("pve_scripts"))
            .and_then(Value::as_array)
            .cloned();
        if let Some(scripts) = scripts {
            self.run_scripts(ar, &scripts, now)
        } else {
            vec![]
        }
    }

    fn apply_rule_kill(
        &mut self,
        ar: &mut Arena,
        rule: i64,
        template: i64,
        point: i64,
        looping: bool,
        now: i64,
    ) -> Packets {
        if ar.pk.as_ref().is_some_and(|pk| pk.finished) {
            return vec![];
        }
        let map_id = ar.geometry.id;
        if rule >= 0 {
            *self.rule_kills.entry(rule).or_insert(0) += 1;
        }
        if map_id == 601 && template == 716 {
            let stop_pt = match point {
                69 => Some(56),
                65 => Some(53),
                _ => None,
            };
            if let Some(pt) = stop_pt {
                return self.stop_points(ar, &[pt]);
            }
        }
        if self.chapter == 3 && !looping {
            let goals = chapter3_goals(map_id);
            if goals.iter().any(|(tpl, _)| *tpl == template) {
                *self.goal_kills.entry(template).or_insert(0) += 1;
                if goals
                    .iter()
                    .all(|(tpl, count)| self.goal_kills.get(tpl).copied().unwrap_or(0) >= *count)
                {
                    self.pending_spawns.clear();
                    self.active_rules.clear();
                    return self.finish_win(ar, now);
                }
            }
        }
        if chapter_boss_template(map_id) == Some(template) {
            self.boss_kills += 1;
            match self.chapter {
                1 => {
                    if map_id == 201 {
                        return self.finish_win(ar, now);
                    }
                }
                2 => {
                    let needed = if map_id == 213 { 2 } else { 1 };
                    if map_id != 212 && self.boss_kills >= needed {
                        self.pending_spawns.clear();
                        self.active_rules.clear();
                        return self.finish_win(ar, now);
                    }
                    if map_id == 212 && self.balance.is_some() {
                        return vec![super::super::modes::quicksand::notice(
                            "Đã hạ Boss! Hãy đi tới điểm thoát để hoàn thành màn chơi.",
                        )];
                    }
                }
                4 => {
                    if matches!(map_id, 304 | 306 | 703) {
                        self.pending_spawns.clear();
                        self.active_rules.clear();
                        return self.finish_win(ar, now);
                    }
                    if map_id == 702 {
                        self.pending_spawns.clear();
                        self.active_rules.clear();
                    }
                }
                5 => {
                    self.pending_spawns.clear();
                    self.active_rules.clear();
                    return self.finish_win(ar, now);
                }
                6 => {
                    let mut packets = Vec::new();
                    if map_id == 602 {
                        packets.extend(self.enter_stage(ar, 3, now));
                    }
                    self.pending_spawns.clear();
                    self.active_rules.clear();
                    packets.extend(self.finish_win(ar, now));
                    return packets;
                }
                7 | 8 | 9 => {
                    self.pending_spawns.clear();
                    self.active_rules.clear();
                    return self.finish_win(ar, now);
                }
                _ => {}
            }
        }
        vec![]
    }

    /// `pve_chapter1..8_9.death`: track kills, respawns, rule clears, and boss/goal victory.
    pub fn npc_death(ar: &mut Arena, id: u32, now: i64) -> Packets {
        let Some(actor) = ar.actors.get(&id) else {
            return vec![];
        };
        let template = actor.info.int("npc_template");
        if !actor.info.flag("pve_npc") {
            return vec![];
        }
        let map_id = ar.geometry.id;
        let chapter = chapter_of_map(map_id);
        if actor.info.flag("pve_fortification")
            || actor.info.flag("pve_boss_add")
            || actor.info.flag("pve_local_forklift")
        {
            return vec![];
        }
        let point = actor.info.int("point");
        let position = actor.spawn;
        let camp = actor.camp;
        let rule = actor.info.int("pve_rule");
        let has_rule = actor.info.extra.contains_key("pve_rule");
        let remaining = actor.info.int("pve_remaining");
        let looping = actor.info.flag("pve_loop");
        let interval = actor.info.int("pve_interval").max(1);
        let helper = chapter == 1 && is_helper_template(template);

        if ar.pk.as_ref().is_some_and(|pk| pk.finished) {
            return vec![];
        }
        // Chapter 8-9 escorts: Alice (3160203) has no respawn; 3140212 respawns in 5s.
        if chapter >= 8 && template == 3160203 {
            return vec![];
        }
        if chapter >= 8 && template == 3140212 {
            let spawn = PendingSpawn {
                point,
                position,
                template,
                camp,
                due_at: now + 5000,
                is_boss: false,
                is_elite: false,
                authored: has_rule.then_some(AuthoredSpawn {
                    rule,
                    remaining: 0,
                    looping: false,
                    interval: 5,
                }),
            };
            if let Some(runtime) = ar.modes.pve.as_mut() {
                runtime.pending_spawns.push(spawn);
            } else {
                ar.pve_pending_spawns.push(spawn);
            }
            return vec![];
        }

        let clears_manual_rules =
            (map_id == 203 && template == 233) || (map_id == 206 && template == 226);
        let clear_rule_ids: Vec<i64> = if clears_manual_rules {
            ar.geometry
                .data
                .get("pve_spawns")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|row| {
                    row.get("wave").and_then(Value::as_i64) == Some(0)
                        && row.get("camp").and_then(Value::as_u64).unwrap_or(0) == 0
                })
                .filter_map(|row| row.get("index").and_then(Value::as_i64))
                .collect()
        } else {
            Vec::new()
        };

        if let Some(mut runtime) = ar.modes.pve.take() {
            if clears_manual_rules {
                runtime
                    .active_rules
                    .retain(|active| !clear_rule_ids.contains(active));
                runtime.pending_spawns.retain(|spawn| {
                    spawn
                        .authored
                        .as_ref()
                        .map_or(true, |authored| !clear_rule_ids.contains(&authored.rule))
                });
            } else if helper {
                runtime.pending_spawns.push(PendingSpawn {
                    point,
                    position,
                    template,
                    camp: 1,
                    due_at: now + 3000,
                    is_boss: false,
                    is_elite: false,
                    authored: has_rule.then_some(AuthoredSpawn {
                        rule,
                        remaining: (remaining - 1).max(0),
                        looping,
                        interval,
                    }),
                });
            } else if has_rule && runtime.active_rules.contains(&rule) && (looping || remaining > 0)
            {
                runtime.pending_spawns.push(PendingSpawn {
                    point,
                    position,
                    template,
                    camp,
                    due_at: now + interval * 1000,
                    is_boss: false,
                    is_elite: false,
                    authored: Some(AuthoredSpawn {
                        rule,
                        remaining: (remaining - 1).max(0),
                        looping,
                        interval,
                    }),
                });
            }
            let packets = runtime.apply_rule_kill(
                ar,
                if has_rule { rule } else { -1 },
                template,
                point,
                looping,
                now,
            );
            ar.modes.pve = Some(runtime);
            return packets;
        }

        // `ar.modes.pve` is temporarily taken by `MapTick`: queue state updates for flush.
        if clears_manual_rules {
            ar.pve_pending_rule_clears.extend(clear_rule_ids);
        } else if helper || (has_rule && (looping || remaining > 0)) {
            ar.pve_pending_spawns.push(PendingSpawn {
                point,
                position,
                template,
                camp: if helper { 1 } else { camp },
                due_at: now + if helper { 3000 } else { interval * 1000 },
                is_boss: false,
                is_elite: false,
                authored: if helper && !has_rule {
                    None
                } else {
                    Some(AuthoredSpawn {
                        rule,
                        remaining: (remaining - 1).max(0),
                        looping,
                        interval,
                    })
                },
            });
        }
        ar.pve_pending_rule_kills.push((
            if has_rule { rule } else { -1 },
            template,
            point,
            looping,
            now,
        ));
        if is_chapter8_9_boss(map_id, template) {
            ar.pve_boss_death_pending = Some(now);
        }
        vec![]
    }

    fn schedule_record(
        &mut self,
        ar: &Arena,
        row: &Value,
        now: i64,
        triggered: bool,
        force_loop: bool,
        force_delay: Option<i64>,
    ) {
        let map_id = ar.geometry.id;
        let point = row.get("point").and_then(Value::as_i64).unwrap_or(0);
        if self.chapter == 4 && map_id == 703 && point == 105 {
            return;
        }
        let rule = row.get("index").and_then(Value::as_i64).unwrap_or(-1);
        if self.chapter >= 8 && map_id == 31402 {
            let boss_tpl = chapter_boss_template(map_id);
            let has_boss = boss_tpl.is_some_and(|bt| {
                row.get("templates")
                    .and_then(Value::as_array)
                    .map_or(false, |arr| arr.iter().any(|v| v.as_i64() == Some(bt)))
            });
            if has_boss && self.escort_done.len() < 2 {
                if rule >= 0 && !self.deferred_boss.contains(&rule) {
                    self.deferred_boss.push(rule);
                }
                return;
            }
        }
        if rule >= 0 && (self.active_rules.contains(&rule) || self.stopped_rules.contains(&rule)) {
            return;
        }
        if rule >= 0 {
            self.active_rules.push(rule);
        }
        let pos = row
            .get("position")
            .and_then(Value::as_array)
            .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)))
            .unwrap_or((600.0, 400.0));
        let delay_raw = row.get("delay").and_then(Value::as_i64).unwrap_or(0);
        let delay = if let Some(d) = force_delay {
            d
        } else {
            match self.chapter {
                1 | 2 | 4 => delay_raw.max(0),
                3 => {
                    if triggered && map_id == 406 && delay_raw < -1 {
                        delay_raw.abs()
                    } else {
                        delay_raw.max(0)
                    }
                }
                5 => {
                    if map_id >= 504 {
                        delay_raw.abs()
                    } else {
                        delay_raw.max(0)
                    }
                }
                _ => delay_raw.abs(),
            }
        };
        let repeat_raw = row.get("repeat").and_then(Value::as_i64).unwrap_or(0);
        let interval = row
            .get("interval")
            .and_then(Value::as_i64)
            .unwrap_or(1)
            .max(1);
        let rec_camp = row.get("camp").and_then(Value::as_u64).unwrap_or(0) as u8;
        let Some(templates) = row.get("templates").and_then(Value::as_array) else {
            return;
        };
        for (idx, template) in templates.iter().filter_map(Value::as_i64).enumerate() {
            if (self.chapter == 1 && template == 255)
                || (self.chapter == 2 && matches!(template, 416 | 440))
                || (self.chapter == 3 && matches!(template, 1416 | 1440))
                || (self.chapter == 4 && template == 2613)
                || (self.chapter == 5 && template == 578)
            {
                continue;
            }
            let decor = is_decor_for_chapter(self.chapter, template);
            let camp = if self.chapter == 1
                && (is_hostage_template(template) || is_helper_template(template))
            {
                1
            } else {
                rec_camp
            };
            let remaining = if self.chapter >= 7 {
                repeat_raw
            } else if decor && self.chapter >= 2 {
                0
            } else {
                repeat_raw
            };
            let looping = if self.chapter == 1 {
                force_loop
            } else if self.chapter >= 7 {
                repeat_raw < 0
            } else {
                !decor && repeat_raw < 0
            };
            self.pending_spawns.push(PendingSpawn {
                point,
                position: pos,
                template,
                camp,
                due_at: now + (delay + idx as i64 * interval) * 1000,
                is_boss: chapter_boss_template(map_id) == Some(template),
                is_elite: false,
                authored: (rule >= 0).then_some(AuthoredSpawn {
                    rule,
                    remaining,
                    looping,
                    interval,
                }),
            });
        }
    }

    fn stop_points(&mut self, ar: &mut Arena, points: &[i64]) -> Packets {
        let removed_rules: Vec<i64> = ar
            .geometry
            .data
            .get("pve_spawns")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|row| {
                row.get("point")
                    .and_then(Value::as_i64)
                    .is_some_and(|pt| points.contains(&pt))
            })
            .filter_map(|row| row.get("index").and_then(Value::as_i64))
            .collect();
        if self.chapter >= 4 {
            for r in &removed_rules {
                if !self.stopped_rules.contains(r) {
                    self.stopped_rules.push(*r);
                }
            }
            self.stopped_rules.sort_unstable();
        }
        self.active_rules
            .retain(|rule| !removed_rules.contains(rule));
        self.pending_spawns.retain(|spawn| {
            spawn
                .authored
                .as_ref()
                .map_or(true, |authored| !removed_rules.contains(&authored.rule))
        });
        let mut packets = Vec::new();
        if self.chapter == 6 {
            let laser_ids: Vec<u32> = ar
                .actors
                .values()
                .filter(|a| {
                    a.alive()
                        && a.info.flag("pve_npc")
                        && points.contains(&a.info.int("point"))
                        && matches!(a.info.int("npc_template"), 719 | 720 | 721 | 3110112)
                })
                .map(|a| a.id)
                .collect();
            for lid in laser_ids {
                let actor = ar.am(lid);
                actor.hp = d(0);
                actor.info.extra.insert("hp".into(), json!(0));
                actor.info.in_room = false;
                actor.motion = None;
                packets.push(removed(lid));
            }
        }
        packets
    }

    fn activate_manual_point(&mut self, ar: &Arena, point: i64, now: i64) {
        let map_id = ar.geometry.id;
        let records: Vec<Value> = ar
            .geometry
            .data
            .get("pve_spawns")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for row in &records {
            if row.get("point").and_then(Value::as_i64) != Some(point)
                || row.get("delay").and_then(Value::as_i64).unwrap_or(0) >= 0
            {
                continue;
            }
            let wave = row.get("wave").and_then(Value::as_i64).unwrap_or(0);
            let rule = row.get("index").and_then(Value::as_i64).unwrap_or(-1);
            match self.chapter {
                1 => {
                    if wave != 0 {
                        continue;
                    }
                    self.schedule_record(ar, row, now, true, true, Some(0));
                }
                2 => {
                    if wave != 0 && wave != self.stage as i64 {
                        if rule >= 0 && !self.deferred_rules.contains(&rule) {
                            self.deferred_rules.push(rule);
                        }
                        continue;
                    }
                    self.schedule_record(ar, row, now, true, false, None);
                }
                3 => {
                    let camp = row.get("camp").and_then(Value::as_u64).unwrap_or(0);
                    let is_gun = camp == 1
                        && row
                            .get("templates")
                            .and_then(Value::as_array)
                            .map_or(false, |t| t.iter().any(|v| v.as_i64() == Some(1432)));
                    if is_gun {
                        continue;
                    }
                    if chapter_stages(map_id).is_some() && wave != 0 && wave != self.stage as i64 {
                        if rule >= 0 && !self.deferred_rules.contains(&rule) {
                            self.deferred_rules.push(rule);
                        }
                        continue;
                    }
                    self.schedule_record(ar, row, now, true, false, None);
                }
                4 => {
                    if chapter_stages(map_id).is_some() && wave != 0 && wave != self.stage as i64 {
                        if rule >= 0 && !self.deferred_rules.contains(&rule) {
                            self.deferred_rules.push(rule);
                        }
                        continue;
                    }
                    self.schedule_record(ar, row, now, true, false, None);
                }
                5 | 6 => {
                    if wave != 0 && wave != self.stage as i64 {
                        continue;
                    }
                    self.schedule_record(ar, row, now, true, false, None);
                }
                _ => {
                    self.schedule_record(ar, row, now, true, false, None);
                }
            }
        }
    }

    fn run_scripts(&mut self, ar: &mut Arena, scripts: &[Value], now: i64) -> Packets {
        let mut packets = Vec::new();
        for sc in scripts {
            let Some(args) = sc.as_array() else {
                continue;
            };
            let kind = args.first().and_then(Value::as_i64).unwrap_or(0);
            let arg = args.get(1).and_then(Value::as_i64).unwrap_or(0);
            match kind {
                3 if self.chapter == 5 => {
                    if !self.disabled_zones.contains(&arg) {
                        self.disabled_zones.push(arg);
                    }
                }
                4 if arg > 0 => {
                    packets.extend(Self::open_barrier_doors(ar, Some(&[arg as u32])));
                }
                5 => {
                    packets.extend(self.stop_points(ar, &[arg]));
                }
                7 => {
                    self.activate_manual_point(ar, arg, now);
                }
                _ => {}
            }
        }
        packets
    }

    fn enter_stage(&mut self, ar: &mut Arena, wave: u8, now: i64) -> Packets {
        let map_id = ar.geometry.id;
        let old = self.stage;
        self.stage = wave;
        let mut packets = Vec::new();
        let records: Vec<Value> = ar
            .geometry
            .data
            .get("pve_spawns")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        // Cancel old phase looping schedules (matching Python ch2..ch6 `stage()`).
        if self.chapter == 2 {
            let mut looping_rules: Vec<i64> = self
                .pending_spawns
                .iter()
                .filter_map(|s| s.authored.as_ref().filter(|a| a.looping).map(|a| a.rule))
                .collect();
            for a in ar.actors.values() {
                if a.info.flag("pve_loop") {
                    let r = a.info.int("pve_rule");
                    if !looping_rules.contains(&r) {
                        looping_rules.push(r);
                    }
                }
            }
            self.active_rules.retain(|r| !looping_rules.contains(r));
            self.pending_spawns.retain(|s| {
                s.authored
                    .as_ref()
                    .map_or(true, |a| !looping_rules.contains(&a.rule))
            });
        } else if matches!(self.chapter, 3..=6) && old != 0 {
            let old_loop_pts: Vec<i64> = records
                .iter()
                .filter(|r| {
                    r.get("wave").and_then(Value::as_u64) == Some(old as u64)
                        && r.get("repeat").and_then(Value::as_i64).unwrap_or(0) < 0
                })
                .filter_map(|r| r.get("point").and_then(Value::as_i64))
                .collect();
            if !old_loop_pts.is_empty() {
                packets.extend(self.stop_points(ar, &old_loop_pts));
            }
        }

        // Schedule wave records.
        for row in &records {
            if row.get("wave").and_then(Value::as_u64) != Some(wave as u64) {
                continue;
            }
            if self.chapter == 1 {
                if map_id == 205 && wave == 4 {
                    continue;
                }
                self.schedule_record(ar, row, now, false, false, None);
            } else if row.get("delay").and_then(Value::as_i64).unwrap_or(0) >= 0 {
                self.schedule_record(ar, row, now, false, false, None);
            }
        }

        // Flush deferred zone-triggered rules for this wave (Ch2, Ch3, Ch4).
        if !self.deferred_rules.is_empty() {
            let deferred = std::mem::take(&mut self.deferred_rules);
            let mut keep = Vec::new();
            for idx in deferred {
                if let Some(row) = records.get(idx as usize) {
                    if row.get("wave").and_then(Value::as_u64) == Some(wave as u64) {
                        self.schedule_record(ar, row, now, true, false, None);
                    } else {
                        keep.push(idx);
                    }
                }
            }
            self.deferred_rules = keep;
        }

        // Execute authored `pve_waves` scripts for this wave.
        let wave_scripts: Vec<Value> = ar
            .geometry
            .data
            .get("pve_waves")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|row| row.get("fields").and_then(Value::as_u64) == Some(wave as u64))
            .filter_map(|row| row.get("scripts").and_then(Value::as_array))
            .flatten()
            .cloned()
            .collect();
        if !wave_scripts.is_empty() {
            packets.extend(self.run_scripts(ar, &wave_scripts, now));
        }

        // Chapter 1 Map 203 Wave 3 also activates looping points 27 and 30.
        if map_id == 203 && wave == 3 {
            for row in &records {
                if matches!(row.get("point").and_then(Value::as_i64), Some(27 | 30)) {
                    self.schedule_record(ar, row, now, false, true, Some(0));
                }
            }
        }

        // Chapters 5 & 6: zones entered earlier still activate their future-stage spawn records.
        if matches!(self.chapter, 5 | 6) {
            let zones: Vec<Value> = ar
                .geometry
                .data
                .get("pve_zones")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let done_snapshot = self.zone_done.clone();
            for idx in done_snapshot {
                if let Some(zone) = zones.get(idx as usize) {
                    let zid = zone
                        .get("fields")
                        .and_then(Value::as_array)
                        .and_then(|f| f.first())
                        .and_then(Value::as_i64)
                        .unwrap_or(-1);
                    if self.chapter == 5 && self.disabled_zones.contains(&zid) {
                        continue;
                    }
                    if let Some(sc) = zone.get("scripts").and_then(Value::as_array) {
                        packets.extend(self.run_scripts(ar, sc, now));
                    }
                }
            }
        }

        packets
    }

    fn completed_rule(&self, ar: &Arena, row: &Value) -> bool {
        let rule = row.get("index").and_then(Value::as_i64).unwrap_or(-1);
        if self.stopped_rules.contains(&rule) {
            return true;
        }
        let delay = row.get("delay").and_then(Value::as_i64).unwrap_or(0);
        if self.chapter == 5 && !self.active_rules.contains(&rule) && delay < 0 {
            let point = row.get("point").and_then(Value::as_i64).unwrap_or(-1);
            let zones: Vec<&Value> = ar
                .geometry
                .data
                .get("pve_zones")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|z| {
                    z.get("scripts")
                        .and_then(Value::as_array)
                        .map_or(false, |arr| {
                            arr.iter().any(|s| {
                                s.as_array().map_or(false, |a| {
                                    a.first().and_then(Value::as_i64) == Some(7)
                                        && a.get(1).and_then(Value::as_i64) == Some(point)
                                })
                            })
                        })
                })
                .collect();
            if !zones.is_empty()
                && zones.iter().all(|z| {
                    let zid = z
                        .get("fields")
                        .and_then(Value::as_array)
                        .and_then(|f| f.first())
                        .and_then(Value::as_i64)
                        .unwrap_or(-1);
                    self.disabled_zones.contains(&zid)
                })
            {
                return true;
            }
        }
        let repeat = row.get("repeat").and_then(Value::as_i64).unwrap_or(0);
        let obj_count: i64 = row
            .get("templates")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_i64)
            .filter(|tpl| is_objective_record(ar.geometry.id, self.chapter, row, *tpl))
            .count() as i64;
        let expected = obj_count * (repeat + 1).max(0);
        self.rule_kills.get(&rule).copied().unwrap_or(0) >= expected
    }

    pub fn is_pve_map(ar: &Arena) -> bool {
        if ar.geometry.id == 40002 {
            return false;
        }
        ar.geometry.id >= 201
            || ar
                .geometry
                .data
                .get("pve_spawns")
                .and_then(|v| v.as_array())
                .map_or(false, |a| !a.is_empty())
    }

    /// `pve_rules.death`: a PvE player spends one life and respawns through
    /// the shared five-second actor timer. Only the final life settles a loss.
    pub fn player_death(&mut self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        let is_human = ar.actors.get(&id).is_some_and(|a| a.info.human);
        if (!is_human && id != self.player_id) || ar.pk.as_ref().map_or(true, |pk| pk.finished) {
            return vec![];
        }
        if let Some(pk) = ar.pk.as_mut() {
            if let Some(stats) = pk.stats.get_mut(&id) {
                stats[0] += 1;
            }
        }
        self.run.lives = (self.run.lives - 1).max(0);
        ar.pve_lives = self.run.lives;
        let acct = ar.a(id).info.acct_id;
        let mut packets = vec![PveRunState::lives_packet(acct, self.run.lives)];
        let any_other_human_alive = ar
            .actors
            .values()
            .any(|a| a.info.human && a.id != id && a.alive());
        if self.run.lives == 0 && !any_other_human_alive {
            packets.extend(self.settle_loss(ar, id, now));
        }
        packets
    }

    pub fn finish_win(&mut self, ar: &mut Arena, now: i64) -> Packets {
        if ar.pk.as_ref().is_some_and(|pk| pk.finished) {
            return vec![];
        }
        self.sync_result_ledger(ar);
        freeze_actors(ar, now);
        if let Some(pk) = ar.pk.as_mut() {
            pk.finished = true;
            pk.winner = 1;
            pk.elapsed = ((now - pk.begin) / 1000).max(0);
        }
        let elapsed = ar.pk.as_ref().map(|pk| pk.elapsed as u32).unwrap_or(0);
        let acct = ar
            .actors
            .get(&self.player_id)
            .map(|a| a.info.acct_id)
            .unwrap_or(0);
        vec![
            PveRunState::exit_end_packet(ar.scene_id, acct),
            self.run.reward_packet(true),
            self.run
                .settlement_packet(ar, self.player_id, elapsed, true),
        ]
    }

    fn settle_loss(&mut self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        self.sync_result_ledger(ar);
        freeze_actors(ar, now);
        if let Some(pk) = ar.pk.as_mut() {
            pk.finished = true;
            pk.winner = 0;
            pk.elapsed = ((now - pk.begin) / 1000).max(0);
        }
        let elapsed = ar.pk.as_ref().map(|pk| pk.elapsed as u32).unwrap_or(0);
        let acct = ar.actors.get(&id).map(|a| a.info.acct_id).unwrap_or(0);
        vec![
            PveRunState::exit_end_packet(ar.scene_id, acct),
            self.run.reward_packet(false),
            self.run.settlement_packet(ar, id, elapsed, false),
        ]
    }

    pub fn install(ar: &mut Arena, player_id: u32, now: i64) -> (Self, Packets) {
        let map_id = ar.geometry.id;
        let chapter = chapter_of_map(map_id);
        let difficulty = ar
            .actors
            .get(&player_id)
            .and_then(|a| a.info.extra.get("pve_difficulty"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u8;

        let requested_map_id = ar
            .actors
            .get(&player_id)
            .and_then(|a| a.info.extra.get("pve_requested_map_id"))
            .and_then(|v| v.as_i64());
        let balance = requested_map_id.and_then(|req_id| {
            super::balance::PveBalanceProfile::for_room(map_id, req_id, difficulty as i64).ok()
        });

        let mut run = PveRunState::default();
        if chapter >= 8 {
            run.damage_total = chapter8_9_damage_total(ar);
        }
        if let Some(info) = ar.actors.get(&player_id).map(|a| &a.info) {
            run.reward_version = info
                .extra
                .get("pve_reward_version")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u8;
            run.second_pet_reward = info
                .extra
                .get("pve_second_pet_reward")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            run.pve_run_uid = info
                .extra
                .get("pve_run_uid")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
        }
        let initial_stage = if map_id == 201 {
            0
        } else if matches!(map_id, 211..=213 | 301..=303) {
            0
        } else {
            1
        };
        let mut rt = Self {
            run,
            balance,
            chapter,
            difficulty,
            stage: initial_stage,
            player_id,
            next_ai_at: now + 200,
            next_booster_atk_at: now + 2200,
            next_booster_heal_at: now + 4000,
            ..Default::default()
        };
        let human_count = ar.actors.values().filter(|a| a.info.human).count();
        if human_count > 1 {
            rt.run.lives = 3 + ((human_count as i32 - 1) * 2);
        }
        ar.pve_lives = rt.run.lives;

        let mut packets = Vec::new();

        // Apply Booster (Trợ Thủ) flat PvE stats (`boosters.py::apply_flat`) to all human players
        let human_ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| a.info.human)
            .map(|a| a.id)
            .collect();
        for hid in human_ids {
            let (bt_hp, bt_atk, bt_arm, bt_pen, bt_item) = {
                let a = ar.a(hid);
                (
                    a.info
                        .extra
                        .get("booster_hp")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0),
                    a.info
                        .extra
                        .get("booster_attack")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0),
                    a.info
                        .extra
                        .get("booster_armor")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0),
                    a.info
                        .extra
                        .get("booster_penetration")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0),
                    a.info
                        .extra
                        .get("booster_item_id")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                )
            };
            if bt_item > 0 || bt_hp > 0 || bt_atk > 0 {
                let a = ar.am(hid);
                add_stat(&mut a.stats, "iHp", bt_hp);
                add_stat(&mut a.stats, "iAttack", bt_atk);
                add_stat(&mut a.stats, "iEgAtk", bt_atk);
                add_stat(&mut a.stats, "iArmor", bt_arm);
                add_stat(&mut a.stats, "iEgArmor", bt_arm);
                add_stat(&mut a.stats, "iCentesis", bt_pen);
                add_stat(&mut a.stats, "iEgCtsis", bt_pen);
                a.max_hp += d(bt_hp);
                a.hp += d(bt_hp);
                let new_hp = a.hp.to_string().parse::<f64>().unwrap_or(1000.0).round() as i64;
                packets.push(hp_packet(hid, new_hp));
                if hid == player_id {
                    rt.booster_active = true;
                    rt.booster_atk = bt_atk.max(60);
                    rt.booster_hp = bt_hp.max(150);
                }
            }
        }

        // Parse authored `pve_spawns` from map geometry
        let spawns: Vec<Value> = ar
            .geometry
            .data
            .get("pve_spawns")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();

        if map_id == 201 {
            // Map 201 starts with ambush zone trigger (point 27 -> 1109)
            rt.ambush_triggered = false;
        } else if map_id == 203 {
            // Chapter 1's wave-one spawn schedule is authored in the map data.
            // The runtime is installed before the 3 s intro finishes, while
            // Python starts stage 1 at the first PvE tick (3000 ms).
            for sp in &spawns {
                if sp.get("wave").and_then(|v| v.as_i64()) != Some(1)
                    || sp.get("camp").and_then(|v| v.as_u64()).unwrap_or(0) != 0
                {
                    continue;
                }
                let rule = sp.get("index").and_then(Value::as_i64).unwrap_or(-1);
                if rule >= 0 && !rt.active_rules.contains(&rule) {
                    rt.active_rules.push(rule);
                }
                let point = sp.get("point").and_then(|v| v.as_i64()).unwrap_or(0);
                let pos = sp
                    .get("position")
                    .and_then(Value::as_array)
                    .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)))
                    .unwrap_or((600.0, 400.0));
                let delay = sp.get("delay").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
                let repeat = sp.get("repeat").and_then(|v| v.as_i64()).unwrap_or(0);
                let interval = sp
                    .get("interval")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1)
                    .max(1);
                if let Some(templates) = sp.get("templates").and_then(Value::as_array) {
                    for (idx, template) in templates.iter().filter_map(Value::as_i64).enumerate() {
                        if is_invisible_marker_or_trap(template) {
                            continue;
                        }
                        rt.pending_spawns.push(PendingSpawn {
                            point,
                            position: pos,
                            template,
                            camp: 0,
                            due_at: now + 3000 + (delay + idx as i64 * interval) * 1000,
                            is_boss: false,
                            is_elite: false,
                            authored: (rule >= 0).then_some(AuthoredSpawn {
                                rule,
                                remaining: repeat,
                                looping: false,
                                interval,
                            }),
                        });
                    }
                }
            }
        } else if matches!(map_id, 204 | 205 | 206) {
            // Chapter one follows pve_chapter1.tick's authored schedule. Wave 1
            // and nonnegative wave-0 records are queued at the first PvE tick
            // (3 s after installation); wave-0 records with negative delay are
            // activated only by their map script.
            for sp in &spawns {
                let wave = sp.get("wave").and_then(|v| v.as_i64()).unwrap_or(-1);
                let delay = sp.get("delay").and_then(|v| v.as_i64()).unwrap_or(0);
                let camp = sp.get("camp").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
                if !((wave == 1 && camp == 0)
                    || (wave == 0 && delay >= 0 && (camp == 0 || map_id == 206)))
                {
                    continue;
                }
                let rule = sp.get("index").and_then(Value::as_i64).unwrap_or(-1);
                if rule >= 0 && !rt.active_rules.contains(&rule) {
                    rt.active_rules.push(rule);
                }
                let point = sp.get("point").and_then(|v| v.as_i64()).unwrap_or(0);
                let pos = sp
                    .get("position")
                    .and_then(Value::as_array)
                    .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)))
                    .unwrap_or((600.0, 400.0));
                let repeat = sp.get("repeat").and_then(|v| v.as_i64()).unwrap_or(0);
                let interval = sp
                    .get("interval")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1)
                    .max(1);
                if let Some(templates) = sp.get("templates").and_then(Value::as_array) {
                    for (idx, template) in templates.iter().filter_map(Value::as_i64).enumerate() {
                        if template == 255 {
                            continue;
                        }
                        let allied = is_hostage_template(template) || is_helper_template(template);
                        rt.pending_spawns.push(PendingSpawn {
                            point,
                            position: pos,
                            template,
                            camp: if allied { 1 } else { camp },
                            due_at: now + 3000 + (delay.max(0) + idx as i64 * interval) * 1000,
                            is_boss: false,
                            is_elite: false,
                            authored: (rule >= 0).then_some(AuthoredSpawn {
                                rule,
                                remaining: repeat,
                                looping: false,
                                interval,
                            }),
                        });
                    }
                }
            }
        } else if matches!(rt.chapter, 2 | 3) {
            // Chapters 2 and 3 queue authored records on their first PvE tick,
            // after the three second intro. Stage maps schedule wave 1 first,
            // then nonnegative wave-0 records; other maps only schedule wave 0.
            let mut waves = Vec::new();
            if matches!(map_id, 401..=406) {
                waves.push(1);
            }
            waves.push(0);
            for wave in waves {
                for sp in &spawns {
                    if sp.get("wave").and_then(|v| v.as_i64()) != Some(wave)
                        || sp.get("delay").and_then(|v| v.as_i64()).unwrap_or(0) < 0
                    {
                        continue;
                    }
                    let rule = sp.get("index").and_then(Value::as_i64).unwrap_or(-1);
                    if rule >= 0 && !rt.active_rules.contains(&rule) {
                        rt.active_rules.push(rule);
                    }
                    let point = sp.get("point").and_then(|v| v.as_i64()).unwrap_or(0);
                    let pos = sp
                        .get("position")
                        .and_then(Value::as_array)
                        .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)))
                        .unwrap_or((600.0, 400.0));
                    let delay = sp.get("delay").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
                    let repeat = sp.get("repeat").and_then(|v| v.as_i64()).unwrap_or(0);
                    let interval = sp
                        .get("interval")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1)
                        .max(1);
                    let camp = sp.get("camp").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
                    if let Some(templates) = sp.get("templates").and_then(Value::as_array) {
                        for (idx, template) in
                            templates.iter().filter_map(Value::as_i64).enumerate()
                        {
                            if (rt.chapter == 2 && matches!(template, 416 | 440))
                                || (rt.chapter == 3 && matches!(template, 1416 | 1440))
                            {
                                continue;
                            }
                            let decor = is_decor_for_chapter(rt.chapter, template);
                            rt.pending_spawns.push(PendingSpawn {
                                point,
                                position: pos,
                                template,
                                camp,
                                due_at: now + 3000 + (delay + idx as i64 * interval) * 1000,
                                is_boss: chapter_boss_template(map_id) == Some(template),
                                is_elite: false,
                                authored: (rule >= 0).then_some(AuthoredSpawn {
                                    rule,
                                    remaining: if decor { 0 } else { repeat },
                                    looping: !decor && repeat < 0,
                                    interval,
                                }),
                            });
                        }
                    }
                }
            }
            rt.ambush_triggered = true;
        } else {
            // Later chapters: Ch4-6 schedule wave 1 then wave 0; Ch7-9 schedule
            // all records with `delay >= 0` in authored order.
            let iter_rows: Vec<&Value> = if rt.chapter >= 7 {
                spawns
                    .iter()
                    .filter(|sp| sp.get("delay").and_then(Value::as_i64).unwrap_or(0) >= 0)
                    .collect()
            } else {
                let mut rows = Vec::new();
                for wave in [1_i64, 0_i64] {
                    for sp in &spawns {
                        if sp.get("wave").and_then(Value::as_i64) == Some(wave)
                            && sp.get("delay").and_then(Value::as_i64).unwrap_or(0) >= 0
                        {
                            rows.push(sp);
                        }
                    }
                }
                rows
            };
            for sp in iter_rows {
                let point = sp.get("point").and_then(Value::as_i64).unwrap_or(0);
                if rt.chapter == 4 && map_id == 703 && point == 105 {
                    continue;
                }
                let delay_raw = sp.get("delay").and_then(Value::as_i64).unwrap_or(0);
                let rule = sp.get("index").and_then(Value::as_i64).unwrap_or(-1);
                let camp = sp.get("camp").and_then(Value::as_u64).unwrap_or(0) as u8;
                let pos = sp
                    .get("position")
                    .and_then(Value::as_array)
                    .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)))
                    .unwrap_or((600.0, 400.0));
                let interval = sp
                    .get("interval")
                    .and_then(Value::as_i64)
                    .unwrap_or(1)
                    .max(1);
                let remaining = sp.get("repeat").and_then(Value::as_i64).unwrap_or(0);
                let delay = if rt.chapter == 5 && map_id >= 504 {
                    delay_raw.abs()
                } else {
                    delay_raw.max(0)
                };
                if rule >= 0 && !rt.active_rules.contains(&rule) {
                    rt.active_rules.push(rule);
                }
                if let Some(templates) = sp.get("templates").and_then(Value::as_array) {
                    for (idx, tpl) in templates.iter().filter_map(Value::as_i64).enumerate() {
                        if (rt.chapter == 4 && tpl == 2613) || (rt.chapter == 5 && tpl == 578) {
                            continue;
                        }
                        rt.pending_spawns.push(PendingSpawn {
                            point,
                            position: pos,
                            template: tpl,
                            camp,
                            due_at: now + 3000 + (delay + idx as i64 * interval) * 1000,
                            is_boss: chapter_boss_template(map_id) == Some(tpl),
                            is_elite: false,
                            authored: (rule >= 0).then_some(AuthoredSpawn {
                                rule,
                                remaining: if is_chapter2_decor(tpl)
                                    || is_chapter3_decor(tpl)
                                    || (rt.chapter == 4
                                        && matches!(
                                            tpl,
                                            1350 | 1351 | 1353 | 2612 | 2613 | 2673 | 2676
                                        )) {
                                    0
                                } else {
                                    remaining
                                },
                                looping: remaining < 0 && !is_invisible_marker_or_trap(tpl),
                                interval,
                            }),
                        });
                    }
                }
            }
            rt.stage = 1;
            rt.ambush_triggered = true;
        }
        packets.extend(rt.spawn_due(ar, now));
        (rt, packets)
    }

    fn spawn_point_pos(ar: &Arena, point: i64, fallback: P) -> P {
        ar.geometry
            .data
            .get("pve_spawns")
            .and_then(|v| v.as_array())
            .and_then(|arr| {
                arr.iter()
                    .find(|r| r.get("point").and_then(|x| x.as_i64()) == Some(point))
            })
            .and_then(|r| r.get("position")?.as_array())
            .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)))
            .unwrap_or(fallback)
    }

    /// Chapter NPC patrols follow the authored `pve_logics` / `pve_paths`
    /// graph, matching `pve_chapter1._patrol` and `pve_chapter2.patrol_goal`.
    pub(super) fn patrol_goal(ar: &mut Arena, id: u32, now: i64) -> P {
        Self::patrol_goal_impl(ar, id, now, true)
    }

    /// One authored edge selection, as `pve_chapter1._patrol` does during an
    /// NPC perception decision. Movement-boundary callers can then advance
    /// any immediately exhausted legs separately.
    pub(super) fn patrol_goal_once(ar: &mut Arena, id: u32, now: i64) -> P {
        Self::patrol_goal_impl(ar, id, now, false)
    }

    fn patrol_goal_impl(ar: &mut Arena, id: u32, now: i64, cross_edges: bool) -> P {
        let pos = ar.a(id).position_at(now);
        if ar.a(id).motion.map_or(false, |m| m.3 > now)
            || ar.blocked(id, "move", now)
            || ar.a(id).info.flag("pve_stationary")
            || ar.speed(id, now) <= 0
        {
            return ar.bots.brains.get(&id).and_then(|b| b.goal).unwrap_or(pos);
        }
        let logic_id = ar.a(id).info.int("pve_logic");
        let flying = ar.a(id).info.flag("pve_flying");
        let mut selected_edge = !ar.a(id).st::<PveNpcState>().route_queue.is_empty();
        let mut visited = Vec::new();
        loop {
            let point = ar.a(id).st::<PveNpcState>().route_point;
            if ar.a(id).st::<PveNpcState>().route_queue.is_empty() {
                if selected_edge && !cross_edges {
                    return pos;
                }
                let previous = ar.a(id).st::<PveNpcState>().route_previous;
                let edge_key = (previous, point);
                if visited.contains(&edge_key) {
                    return pos;
                }
                visited.push(edge_key);
                let next: Vec<i64> = ar
                    .geometry
                    .data
                    .get("pve_logics")
                    .and_then(Value::as_array)
                    .and_then(|logics| {
                        logics
                            .iter()
                            .find(|l| l.get("id").and_then(Value::as_i64) == Some(logic_id))
                    })
                    .and_then(|logic| logic.get("points").and_then(Value::as_array))
                    .and_then(|points| {
                        points
                            .iter()
                            .find(|p| p.get("id").and_then(Value::as_i64) == Some(point))
                    })
                    .and_then(|node| node.get("next").and_then(Value::as_array))
                    .map(|next| next.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                if next.is_empty() {
                    return pos;
                }
                let options: Vec<i64> = next
                    .iter()
                    .copied()
                    .filter(|n| Some(*n) != previous)
                    .collect();
                let choices = if options.is_empty() { &next } else { &options };
                let end = ar.rng.choice(choices);
                selected_edge = true;
                let edge = ar
                    .geometry
                    .data
                    .get("pve_paths")
                    .and_then(Value::as_array)
                    .and_then(|paths| {
                        paths.iter().find(|path| {
                            let Some(ends) = path.get("ends").and_then(Value::as_array) else {
                                return false;
                            };
                            let a = ends.first().and_then(Value::as_i64);
                            let b = ends.get(1).and_then(Value::as_i64);
                            (a == Some(point) && b == Some(end))
                                || (a == Some(end) && b == Some(point))
                        })
                    });
                let Some(edge) = edge else { return pos };
                let first = edge
                    .get("ends")
                    .and_then(Value::as_array)
                    .and_then(|ends| ends.first())
                    .and_then(Value::as_i64);
                let mut route: Vec<P> = edge
                    .get("points")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|p| {
                        let a = p.as_array()?;
                        Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
                    })
                    .filter(|p| flying || ar.geometry.can_walk_to(*p))
                    .collect();
                if first != Some(point) {
                    route.reverse();
                }
                let st = ar.am(id).st_mut::<PveNpcState>();
                st.route_queue = route;
                st.route_previous = Some(point);
                st.route_point = end;
            }
            let Some(raw_goal) = ar.a(id).st::<PveNpcState>().route_queue.first().copied() else {
                continue;
            };
            // `pve_chapter1._patrol` consumes authored points within 24px
            // before the outer movement helper applies its 12px air / 20px
            // ground arrival threshold. Keep the raw-point check separate
            // from the snapped navigation-cell check below.
            if dist(pos, raw_goal) < 24.0 {
                ar.am(id).st_mut::<PveNpcState>().route_queue.remove(0);
                continue;
            }
            let cell = if flying {
                Some(raw_goal)
            } else {
                if ar.bots.navigation.is_none() {
                    ar.bots.navigation = Some(super::super::bot::Navigation::new());
                }
                let mut nav = ar.bots.navigation.take().unwrap();
                let cell = nav
                    .nearest(&ar.geometry, raw_goal)
                    .map(|p| (p.0 as f64, p.1 as f64));
                ar.bots.navigation = Some(nav);
                cell
            };
            let Some(cell) = cell else { return pos };
            if dist(pos, cell) >= if flying { 12.0 } else { 20.0 } {
                return cell;
            }
            ar.am(id).st_mut::<PveNpcState>().route_queue.remove(0);
        }
    }

    fn spawn_npc(
        &self,
        ar: &mut Arena,
        point: i64,
        pos: P,
        template: i64,
        camp: u8,
        is_boss: bool,
        is_elite: bool,
        now: i64,
    ) -> (u32, Packet) {
        let mut pos = pos;
        if ar.geometry.id == 213 && template == 631 && point == 4 && pos == (1188.0, 2436.0) {
            // `pve_chapter2.spawn`: the authored guard cell is blocked for
            // tank movement; use the closest legal cell in the same chamber.
            pos = (1140.0, 2436.0);
        }
        let ident = ar.new_id(5);
        let mobile_support_2676 = self.chapter == 4 && template == 2676;
        let hostage = is_hostage_template(template) && !mobile_support_2676;
        let mobile_rescue_hostage = ar.geometry.id == 206 && template == 266;
        let helper = is_helper_template(template);
        let is_switch = is_switch_template(template);
        let is_door = is_laser_door_template(template);
        // `PveNpc` keeps the authored spawn record's camp. Hostage/helper
        // templates are peaceful by their flags, but chapter-2 decor such as
        // 613 can intentionally be authored on camp 2.
        // Chapter 1's `pve_chapter1.spawn` explicitly moves hostages/helpers
        // to camp 1. Chapters 2+ pass each authored record's camp unchanged;
        // their hostage flag only controls targeting and damage immunity.
        let eff_camp = if self.chapter == 1 && (hostage || helper) {
            1
        } else {
            camp
        };
        let mut info = Info::default();
        info.tank_id = 10000019;
        info.tank_level = self.chapter.clamp(1, 6) as i64;
        info.in_room = true;
        let boss_flag =
            !hostage && !helper && !is_switch && !is_door && (is_boss || template == 1120);
        info.name = if is_switch {
            "Công Tắc Mở Cổng".into()
        } else if is_door {
            "Cổng Laser".into()
        } else if hostage {
            "Con Tin".into()
        } else if helper {
            "Đồng Minh".into()
        } else if boss_flag {
            boss_title_for_map(ar.geometry.id, self.chapter)
        } else if is_elite {
            format!("Tinh Anh #{template}")
        } else {
            format!("Lính PvE #{template}")
        };
        info.extra.insert("pve_npc".into(), json!(true));
        info.extra.insert("npc_template".into(), json!(template));
        info.extra.insert("point".into(), json!(point));
        if (self.chapter == 4 && matches!(template, 1350 | 1351 | 2612 | 2613 | 2673 | 2676))
            || (self.chapter == 5 && matches!(template, 517..=520 | 524..=526 | 567))
            || (self.chapter == 6 && matches!(template, 718 | 719 | 720 | 721 | 3110112))
            || (self.chapter == 7 && matches!(template, 3130108 | 3130210 | 3130211))
            || (self.chapter >= 8
                && matches!(
                    template,
                    3150209 | 3150210 | 3160112 | 3160113 | 3160115 | 3160116
                ))
        {
            info.extra.insert("pve_trap".into(), json!(true));
        }
        let chapter3_map = matches!(ar.geometry.id, 301..=303 | 404..=406);
        let flying = if chapter3_map {
            matches!(template, 311 | 312 | 313 | 1436)
        } else if self.chapter == 4 {
            matches!(template, 1331 | 2635 | 2609 | 2610)
        } else if self.chapter == 6 {
            template == 716
        } else {
            matches!(template, 260 | 626 | 633 | 413)
        };
        if flying {
            info.extra.insert("pve_flying".into(), json!(true));
        }
        if let Some(logic) = ar
            .geometry
            .data
            .get("pve_spawns")
            .and_then(Value::as_array)
            .and_then(|rows| {
                rows.iter()
                    .find(|r| r.get("point").and_then(Value::as_i64) == Some(point))
            })
            .and_then(|r| r.get("logic").and_then(Value::as_i64))
        {
            info.extra.insert("pve_logic".into(), json!(logic));
        }
        if is_switch && self.chapter < 5 {
            info.extra.insert("pve_switch".into(), json!(true));
            info.extra.insert("pve_stationary".into(), json!(true));
        }
        if is_door && self.chapter < 5 {
            info.extra.insert("pve_hostage".into(), json!(true));
            info.extra.insert("pve_laser_door".into(), json!(true));
            info.extra.insert("damage_immune".into(), json!(true));
            info.extra.insert("pve_stationary".into(), json!(true));
        }
        if hostage {
            info.extra.insert("pve_hostage".into(), json!(true));
            info.extra.insert("damage_immune".into(), json!(true));
            if !mobile_rescue_hostage {
                info.extra.insert("pve_stationary".into(), json!(true));
            }
        }
        if mobile_support_2676 {
            info.extra.insert("pve_hostage".into(), json!(true));
            info.extra.insert("damage_immune".into(), json!(true));
        }
        if boss_flag {
            info.extra.insert("pve_boss".into(), json!(true));
        }

        // Read real speed & stationary flag from `AINpcTemplate_table.xml` + `AINpcArmsTemplate_table.xml`
        let arms_row =
            super::super::data::table_row("AINpcTemplate_table.xml", &[("nTemplateId", template)])
                .and_then(|r| r.get("nArmsId").and_then(|s| s.parse::<i64>().ok()))
                .and_then(|aid| {
                    super::super::data::table_row(
                        "AINpcArmsTemplate_table.xml",
                        &[("nTemplateId", aid)],
                    )
                });
        let tpl_speed = arms_row
            .as_ref()
            .and_then(|r| r.get("iSpeed"))
            .and_then(|s| s.parse::<i64>().ok());
        let neg_hp = arms_row
            .as_ref()
            .and_then(|r| r.get("fHpCoef"))
            .and_then(|s| s.parse::<f64>().ok())
            .map(|v| self.chapter >= 5 && v < 0.0)
            .unwrap_or(false);
        if neg_hp && !is_switch && !mobile_rescue_hostage {
            info.extra.insert("pve_hostage".into(), json!(true));
            info.extra.insert("damage_immune".into(), json!(true));
        }
        let is_stationary = if self.chapter >= 5 {
            tpl_speed.unwrap_or(0) <= 0
                || (self.chapter != 6 && template == 522)
                || (self.chapter == 6 && matches!(template, 717 | 3110113))
        } else {
            (hostage && !mobile_rescue_hostage && !(self.chapter == 4 && template == 2676))
                || (is_switch && self.chapter < 5)
                || (is_door && self.chapter < 5)
                || tpl_speed.unwrap_or(0) <= 0
                || matches!(
                    template,
                    224 | 265
                        | 409
                        | 414
                        | 415
                        | 416
                        | 440
                        | 605
                        | 610
                        | 612
                        | 613
                        | 632
                        | 410
                        | 411
                        | 419
                        | 420
                )
        };
        if is_stationary {
            info.extra.insert("pve_stationary".into(), json!(true));
        }

        let source_stats = self
            .balance
            .as_ref()
            .and_then(|b| b.npc_stats(template, eff_camp).ok())
            .or_else(|| super::balance::PveBalanceProfile::source_npc_stats(template).ok());
        ar.spawn_actor_kit(ident, info, eff_camp, pos, &PVE_NPC_KIT);
        let mut factory_route_started = false;
        // Chapter 5 authored factory exits advance the patrol route before
        // the spawn snapshot when the NPC starts inside its own live factory.
        let factory_exit = match (ar.geometry.id, point) {
            (501, 9) => Some((83_u32, (2052.0, 1764.0))),
            (502, 9) => Some((46_u32, (804.0, 1572.0))),
            (502, 39) => Some((120_u32, (1668.0, 300.0))),
            (502, 30) => Some((193_u32, (1836.0, 1188.0))),
            (503, 9) => Some((99_u32, (1956.0, 1092.0))),
            (503, 67) => Some((268_u32, (516.0, 324.0))),
            _ => None,
        };
        if self.chapter == 5
            && camp == 0
            && factory_exit.is_some_and(|(_, source)| source == pos)
            && ar.speed(ident, now) > 0
            && !ar.a(ident).info.flag("pve_stationary")
            && !ar.geometry.can_walk_to(pos)
        {
            let (instance, _) = factory_exit.unwrap();
            let factory_id = (3_u32 << 26) | instance;
            let factory_ok = ar.actors.get(&factory_id).map_or(false, |factory| {
                factory.alive()
                    && factory.info.flag("map_object")
                    && factory.info.int("npc_template") == 5019
                    && factory.position_at(now) == pos
            });
            if factory_ok {
                ar.am(ident).st_mut::<PveNpcState>().route_point = point;
                let dest = authored_patrol_waypoint(ar, ident, now);
                if !ar.a(ident).st::<PveNpcState>().route_queue.is_empty()
                    && ar.geometry.can_walk_to(dest)
                {
                    let actor = ar.am(ident);
                    actor.position = dest;
                    actor.spawn = dest;
                    factory_route_started = true;
                }
            }
        }
        let a = ar.am(ident);

        if is_switch {
            // Switch button: shootable (50 HP) OR walk-near triggered, never shoots back or moves!
            for (k, v) in [
                ("iHp", "50".to_string()),
                ("iAttack", "0".into()),
                ("iEgAtk", "0".into()),
                ("iArmor", "0".into()),
                ("iEgArmor", "0".into()),
                ("iSpeed", "0".into()),
                ("nFireRange", "0".into()),
                ("iFireInterv", "999999".into()),
                ("iMp", "0".into()),
            ] {
                a.stats.insert(k.into(), v);
            }
            a.hp = d(50);
            a.max_hp = d(50);
            a.last_speed = 0;
            let st = a.st_mut::<PveNpcState>();
            st.shot_skill = 0;
            st.pve_fire_range = 0;
            st.route_point = point;
            return (ident, PveNpcKit::snapshot(ar, ident, now));
        }

        if mobile_rescue_hostage {
            let speed = tpl_speed.unwrap_or(100).max(1);
            for (key, value) in [
                ("iHp", "1".to_string()),
                ("iAttack", "0".into()),
                ("iEgAtk", "0".into()),
                ("iArmor", "9999".into()),
                ("iEgArmor", "9999".into()),
                ("iSpeed", speed.to_string()),
                ("nFireRange", "0".into()),
                ("iFireInterv", "999999".into()),
                ("iMp", "0".into()),
            ] {
                a.stats.insert(key.into(), value);
            }
            a.hp = d(1);
            a.max_hp = d(1);
            a.last_speed = speed;
            a.cooldowns.insert(0, 0);
            let st = a.st_mut::<PveNpcState>();
            st.shot_skill = 0;
            st.pve_fire_range = 0;
            st.route_point = point;
            return (ident, PveNpcKit::snapshot(ar, ident, now));
        }

        if (hostage && !mobile_rescue_hostage && self.chapter < 5) || (is_door && self.chapter < 5)
        {
            let is_laser_turret = matches!(template, 342 | 612 | 613 | 1350 | 1351 | 2612 | 2673);
            if is_laser_turret {
                if let Some(source_stats) = source_stats {
                    for (key, value) in source_stats {
                        a.stats.insert(key, value);
                    }
                }
            } else {
                for (k, v) in [
                    ("iAttack", "0".into()),
                    ("iEgAtk", "0".into()),
                    ("nFireRange", "0".into()),
                    ("iFireInterv", "999999".into()),
                ] {
                    a.stats.insert(k.into(), v);
                }
            }
            for (k, v) in [
                ("iHp", "1".to_string()),
                ("iArmor", "9999".into()),
                ("iEgArmor", "9999".into()),
                ("iSpeed", "0".into()),
                ("iMp", "0".into()),
            ] {
                a.stats.insert(k.into(), v);
            }
            a.hp = d(1);
            a.max_hp = d(1);
            a.last_speed = 0;
            let st = a.st_mut::<PveNpcState>();
            // Chapter decor guns are hostages for targeting and damage rules,
            // but their mechanisms hook still fires the authored arms skill with authentic attack stats.
            st.shot_skill = if is_laser_turret {
                arms_row.as_ref().map(|r| r.i("nSkillId")).unwrap_or(0)
            } else {
                0
            };
            st.pve_fire_range = 0;
            st.route_point = point;
            if matches!(template, 342 | 612 | 613) {
                st.turret_next_shot_at = now + 5000;
            }
            if self.chapter == 4 && matches!(template, 1350 | 1351 | 2612 | 2673) {
                st.turret_next_shot_at = now + if template == 2612 { 500 } else { 5000 };
            }
            return (ident, PveNpcKit::snapshot(ar, ident, now));
        }

        // PvE NPC attributes come from the source NPC role/arms rows and the
        // frozen map-quality profile (`pve_balance.py::npc_stats`), not from a
        // chapter/elite heuristic.
        if let Some(source_stats) = source_stats {
            for (key, value) in source_stats {
                a.stats.insert(key, value);
            }
        }
        if mobile_support_2676 || (self.chapter >= 5 && hostage) {
            a.stats.insert("iHp".into(), "1".into());
        }
        if neg_hp {
            a.stats.insert("iHp".into(), "1".into());
        }
        let hp = a
            .stats
            .get("iHp")
            .map(|v| super::super::num::dl(v))
            .unwrap_or_else(|| d(420));
        let speed = if is_stationary {
            0
        } else {
            tpl_speed.unwrap_or(0)
        };
        let fire_interv = arms_row
            .as_ref()
            .and_then(|r| r.get("iFireInterv"))
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(1000);
        let fire_range = arms_row
            .as_ref()
            .and_then(|r| r.get("iFireRange"))
            .and_then(|s| s.parse::<i64>().ok())
            .map(|v| {
                if arms_row
                    .as_ref()
                    .and_then(|r| r.get("nSkillId"))
                    .map(String::as_str)
                    == Some("1000009")
                {
                    360
                } else {
                    v
                }
            })
            .unwrap_or(0);
        let shot_skill = match template {
            261 => 304100,
            263 => 363100,
            264 => 301100,
            _ => arms_row.as_ref().map(|r| r.i("nSkillId")).unwrap_or(0),
        };
        let shot_row = skill(shot_skill);
        let mut pve_fire_range =
            fire_range.min(shot_row.as_ref().map(|r| r.i("iRange")).unwrap_or(0));
        // Match PveNpc.__init__: suicide weapons have no normal skill range;
        // their authored arms trigger range controls when the explosion fires.
        if matches!(
            shot_skill,
            1000034
                | 1000088
                | 1000103
                | 1000105
                | 1000117
                | 1000118
                | 1000119
                | 1000123
                | 1000128
                | 1000133
                | 1000151
                | 1000122
        ) {
            pve_fire_range = arms_row
                .as_ref()
                .map(|r| r.i("iFireRange"))
                .unwrap_or(fire_range);
        }
        if matches!(shot_skill, 1000054 | 1000057 | 1000060 | 1000061) {
            pve_fire_range = match shot_skill {
                1000054 => 480,
                1000057 => 216,
                _ => 600,
            };
        }
        if self.chapter == 5 && shot_skill == 1000040 {
            pve_fire_range = 96;
        }
        if self.chapter == 5 && matches!(template, 502 | 552) {
            pve_fire_range = 100;
        }
        let pve_count = arms_row
            .as_ref()
            .map(|r| r.i("iFireCount"))
            .unwrap_or(1)
            .max(1);
        let pve_break = arms_row
            .as_ref()
            .map(|r| r.i("iFireBreak"))
            .unwrap_or(0)
            .max(0);
        let pve_scatter = arms_row
            .as_ref()
            .map(|r| r.s("iBuffId1") == "30107")
            .unwrap_or(false);
        for (k, v) in [
            ("iSpeed", speed.to_string()),
            ("nFireRange", fire_range.to_string()),
            ("iFireInterv", fire_interv.to_string()),
            ("iMp", "0".into()),
        ] {
            a.stats.insert(k.into(), v);
        }
        a.hp = hp;
        a.max_hp = hp;
        a.last_speed = speed;
        a.cooldowns.insert(0, 0);
        let (pve_armor_constant, pve_damage_multiplier) = match self.balance.as_ref() {
            Some(b) => (
                b.armor_constant(template),
                b.enemy_multiplier(template, "enemy_damage_multiplier", eff_camp),
            ),
            None => (d(300), d(1)),
        };
        let st = a.st_mut::<PveNpcState>();
        st.shot_skill = shot_skill;
        st.pve_fire_range = pve_fire_range;
        st.pve_count = pve_count;
        st.pve_break = pve_break;
        st.pve_scatter = pve_scatter;
        st.pve_armor_constant = pve_armor_constant;
        st.pve_damage_multiplier = pve_damage_multiplier;
        if !factory_route_started {
            st.route_point = point;
        }
        if matches!(template, 612 | 613) {
            st.turret_next_shot_at = now + 5000;
        }
        if self.chapter == 5 && matches!(template, 524 | 525 | 526) {
            st.turret_next_shot_at = now + 3500;
        }
        if (self.chapter == 6 && matches!(template, 719 | 720 | 721 | 3110112))
            || (self.chapter == 7 && matches!(template, 3130210 | 3130211))
            || (self.chapter >= 8 && matches!(template, 3150209 | 3150210))
        {
            let interval = ar.fire_interval(ident, now);
            ar.am(ident).st_mut::<PveNpcState>().turret_next_shot_at = now + interval;
        }
        (ident, PveNpcKit::snapshot(ar, ident, now))
    }

    fn open_barrier_doors(ar: &mut Arena, specific_ids: Option<&[u32]>) -> Packets {
        let mut packets = Vec::new();
        let mut opened_any = false;
        let targets: Vec<u32> = if let Some(ids) = specific_ids {
            ids.iter().map(|&inst| (3u32 << 26) | inst).collect()
        } else {
            ar.actors
                .values()
                .filter(|a| (a.id >> 26) == 3 && a.alive())
                .map(|a| a.id)
                .collect()
        };
        for oid in targets {
            if let Some(obj) = ar.actors.get_mut(&oid) {
                if obj.alive() {
                    obj.hp = d(0);
                    obj.info.extra.insert("hp".into(), json!(0));
                    packets.push(hp_packet(oid, 0));
                    packets.push(removed(oid));
                    opened_any = true;
                }
            }
        }
        if opened_any {
            map_objects::rebuild_geometry(ar);
        }
        packets
    }

    fn spawn_due(&mut self, ar: &mut Arena, now: i64) -> Packets {
        let mut packets = Vec::new();
        let mut keep = Vec::new();
        let queued = std::mem::take(&mut self.pending_spawns);
        for sp in queued {
            if now >= sp.due_at {
                let is_boss =
                    sp.is_boss || chapter_boss_template(ar.geometry.id) == Some(sp.template);
                let (nid, pkt) = self.spawn_npc(
                    ar,
                    sp.point,
                    sp.position,
                    sp.template,
                    sp.camp,
                    is_boss,
                    sp.is_elite,
                    now,
                );
                if let Some(authored) = sp.authored {
                    let unscored = ar
                        .geometry
                        .data
                        .get("pve_spawns")
                        .and_then(Value::as_array)
                        .and_then(|rows| rows.get(authored.rule as usize))
                        .map(|row| {
                            if self.chapter == 1 {
                                authored.looping
                                    || is_hostage_template(sp.template)
                                    || is_helper_template(sp.template)
                            } else {
                                !is_objective_record(ar.geometry.id, self.chapter, row, sp.template)
                            }
                        })
                        .unwrap_or(false);
                    let info = &mut ar.am(nid).info;
                    info.extra.insert("pve_rule".into(), json!(authored.rule));
                    info.extra
                        .insert("pve_remaining".into(), json!(authored.remaining));
                    info.extra
                        .insert("pve_loop".into(), json!(authored.looping));
                    info.extra
                        .insert("pve_interval".into(), json!(authored.interval));
                    info.extra.insert("pve_unscored".into(), json!(unscored));
                }
                if is_boss || sp.template == 1120 {
                    self.boss_spawned = true;
                    self.boss_id = Some(nid);
                }
                packets.push(pkt);
                if self.chapter == 4 && sp.template == 2619 {
                    packets.extend(ar.buff(nid, 50316, now, None, None, None, false));
                }
                if self.chapter == 5 && matches!(sp.template, 514 | 565) {
                    packets.extend(ar.buff(nid, 30101, now, None, None, None, false));
                    ar.am(nid).map_shield_hits = 3;
                }
                if self.chapter == 5 && sp.template == 577 {
                    self.allies_called = true;
                }
                if self.chapter == 6 && sp.template == 3110310 {
                    packets.extend(ar.buff(nid, 50350, now, None, None, None, false));
                }
                if self.chapter == 7 && sp.template == 3130313 {
                    packets.extend(ar.buff(nid, 10001091, now, None, None, None, false));
                }
                if self.chapter >= 8 && sp.template == 3160211 {
                    packets.extend(ar.buff(nid, 15101, now, None, None, None, false));
                }
            } else {
                keep.push(sp);
            }
        }
        self.pending_spawns = keep;
        packets
    }

    fn tick_chapter2_turrets(ar: &mut Arena, now: i64) -> Packets {
        let ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                a.alive()
                    && a.info.flag("pve_npc")
                    && matches!(a.info.int("npc_template"), 612 | 613)
                    && a.st::<PveNpcState>().turret_next_shot_at <= now
            })
            .map(|a| a.id)
            .collect();
        let mut packets = Vec::new();
        for id in ids {
            let template = ar.a(id).info.int("npc_template");
            let (x, y) = ar.a(id).position_at(now);
            ar.am(id).st_mut::<PveNpcState>().turret_next_shot_at = now + 5000;
            packets.extend(shots::shot(
                ar,
                id,
                (x + if template == 612 { -360.0 } else { 360.0 }, y),
                now,
                None,
            ));
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                break;
            }
        }
        packets
    }

    /// Port of `pve_chapter5.mechanisms` for the fixed laser turrets and
    /// proximity-rescued hostages on chapter-five maps.
    fn tick_chapter5_mechanisms(
        ar: &mut Arena,
        rescued: &mut Vec<u32>,
        live_local_mechanics: bool,
        now: i64,
    ) -> Packets {
        let Some((player_pos, player_ready)) = ar
            .actors
            .values()
            .find(|actor| actor.info.human)
            .map(|player| {
                (
                    player.position_at(now),
                    player.alive() && !ar.in_stasis(player.id),
                )
            })
        else {
            return vec![];
        };
        let ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|actor| actor.alive() && actor.info.flag("pve_npc"))
            .map(|actor| actor.id)
            .collect();
        let mut packets = Vec::new();
        for id in ids {
            let template = ar.a(id).info.int("npc_template");
            let pos = ar.a(id).position_at(now);
            if template == 522 && player_ready && dist(player_pos, pos) <= 72.0 {
                let rule = ar.a(id).info.int("pve_rule") as u32;
                if !rescued.contains(&rule) {
                    rescued.push(rule);
                }
                let actor = ar.am(id);
                actor.hp = d(0);
                actor.info.extra.insert("hp".into(), json!(0));
                actor.info.in_room = false;
                actor.motion = None;
                packets.push(removed(id));
            } else if matches!(template, 517 | 518 | 519 | 520) && live_local_mechanics {
                packets.extend(super::transport_traps::tick_emitter(ar, id, now));
            } else if matches!(template, 524 | 525 | 526)
                && ar.a(id).st::<PveNpcState>().turret_next_shot_at <= now
            {
                ar.am(id).st_mut::<PveNpcState>().turret_next_shot_at = now + 4400;
                let offset = match template {
                    524 => (0.0, 360.0),
                    525 => (-360.0, 0.0),
                    _ => (360.0, 0.0),
                };
                let dest = (pos.0 + offset.0, pos.1 + offset.1);
                packets.extend(shots::shot(ar, id, dest, now, None));
                if ar.pk.as_ref().is_some_and(|pk| pk.finished) {
                    break;
                }
                let generation = ar.a(id).generation;
                for delay in [450_i64, 900] {
                    ar.q(
                        id,
                        now + delay,
                        Kind::Custom(
                            "pve_fixed_laser".into(),
                            json!([generation, dest.0, dest.1]),
                        ),
                    );
                }
            }
        }
        packets
    }

    /// `pve_chapter3.mechanisms`: rescue shoreline hostages and fire their
    /// authored fixed guns before hazards and mobile NPC AI run this tick.
    fn tick_chapter3_mechanisms(
        ar: &mut Arena,
        player_id: u32,
        rescued: &mut Vec<u32>,
        now: i64,
    ) -> Packets {
        let Some((player_pos, player_ready)) = ar
            .actors
            .get(&player_id)
            .map(|p| (p.position_at(now), p.alive() && !ar.in_stasis(player_id)))
        else {
            return vec![];
        };
        let mut packets = Vec::new();
        let ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| a.alive() && a.info.flag("pve_npc"))
            .map(|a| a.id)
            .collect();
        for id in ids {
            let template = ar.a(id).info.int("npc_template");
            if matches!(template, 1409 | 353)
                && player_ready
                && dist(player_pos, ar.a(id).position_at(now)) <= 72.0
            {
                let rule = ar.a(id).info.int("pve_rule") as u32;
                if !rescued.contains(&rule) {
                    rescued.push(rule);
                }
                let actor = ar.am(id);
                actor.hp = d(0);
                actor.info.extra.insert("hp".into(), json!(0));
                actor.info.in_room = false;
                actor.motion = None;
                packets.push(removed(id));
            } else if template == 342 && ar.a(id).st::<PveNpcState>().turret_next_shot_at <= now {
                let (x, y) = ar.a(id).position_at(now);
                ar.am(id).st_mut::<PveNpcState>().turret_next_shot_at = now + 5000;
                packets.extend(shots::shot(ar, id, (x, y - 360.0), now, None));
                if ar.pk.as_ref().is_some_and(|p| p.finished) {
                    break;
                }
            }
        }
        packets
    }

    /// `pve_chapter4.mechanisms`: rescue support NPCs and fire authored fixed guns.
    fn tick_chapter4_mechanisms(
        ar: &mut Arena,
        player_id: u32,
        rescued: &mut Vec<u32>,
        now: i64,
    ) -> Packets {
        let Some((player_pos, player_ready)) = ar
            .actors
            .get(&player_id)
            .map(|p| (p.position_at(now), p.alive() && !ar.in_stasis(player_id)))
        else {
            return vec![];
        };
        let ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| a.alive() && a.info.flag("pve_npc"))
            .map(|a| a.id)
            .collect();
        let mut packets = Vec::new();
        for id in ids {
            let template = ar.a(id).info.int("npc_template");
            let pos = ar.a(id).position_at(now);
            if template == 1353 && player_ready && dist(player_pos, pos) <= 72.0 {
                let rule = ar.a(id).info.int("pve_rule") as u32;
                if !rescued.contains(&rule) {
                    rescued.push(rule);
                }
                let actor = ar.am(id);
                actor.hp = d(0);
                actor.info.extra.insert("hp".into(), json!(0));
                actor.info.in_room = false;
                actor.motion = None;
                packets.push(removed(id));
            } else if matches!(template, 1350 | 1351 | 2612 | 2673)
                && ar.a(id).st::<PveNpcState>().turret_next_shot_at <= now
            {
                ar.am(id).st_mut::<PveNpcState>().turret_next_shot_at =
                    now + if template == 2612 { 500 } else { 5000 };
                let offset = match template {
                    1350 => (-360.0, 0.0),
                    1351 => (360.0, 0.0),
                    2612 => (300.0, 0.0),
                    _ => (0.0, -360.0),
                };
                packets.extend(shots::shot(
                    ar,
                    id,
                    (pos.0 + offset.0, pos.1 + offset.1),
                    now,
                    None,
                ));
                if ar.pk.as_ref().is_some_and(|pk| pk.finished) {
                    break;
                }
            }
        }
        packets
    }

    fn tick_chapter6_mechanisms(
        ar: &mut Arena,
        player_id: u32,
        rescued: &mut Vec<u32>,
        now: i64,
    ) -> Packets {
        let Some((player_pos, player_ready)) = ar
            .actors
            .get(&player_id)
            .map(|p| (p.position_at(now), p.alive() && !ar.in_stasis(player_id)))
        else {
            return vec![];
        };
        let ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| a.alive() && a.info.flag("pve_npc"))
            .map(|a| a.id)
            .collect();
        let mut packets = Vec::new();
        for id in ids {
            let template = ar.a(id).info.int("npc_template");
            let pos = ar.a(id).position_at(now);
            if template == 717 && player_ready && dist(player_pos, pos) <= 72.0 {
                if !rescued.contains(&id) {
                    rescued.push(id);
                }
                let actor = ar.am(id);
                actor.hp = d(0);
                actor.info.extra.insert("hp".into(), json!(0));
                actor.info.in_room = false;
                actor.motion = None;
                packets.push(removed(id));
            } else if matches!(template, 719 | 720 | 721 | 3110112)
                && ar.a(id).st::<PveNpcState>().turret_next_shot_at <= now
            {
                let offset = match template {
                    719 => (-360.0, 0.0),
                    720 => (360.0, 0.0),
                    721 => (0.0, -300.0),
                    _ => (0.0, 300.0),
                };
                let dest = (pos.0 + offset.0, pos.1 + offset.1);
                let (generation, count, brk) = {
                    let a = ar.a(id);
                    let st = a.st::<PveNpcState>();
                    (a.generation, st.pve_count, st.pve_break)
                };
                let interval = ar.fire_interval(id, now);
                ar.am(id).st_mut::<PveNpcState>().turret_next_shot_at =
                    now + (count - 1) * brk + interval;
                packets.extend(shots::shot(ar, id, dest, now, None));
                if ar.pk.as_ref().is_some_and(|pk| pk.finished) {
                    break;
                }
                for n in 1..count {
                    ar.q(
                        id,
                        now + n * brk,
                        Kind::Custom(
                            "pve_fixed_laser".into(),
                            json!([generation, dest.0, dest.1]),
                        ),
                    );
                }
            }
        }
        packets
    }

    fn tick_chapter8_9_mechanisms(ar: &mut Arena, live_local_mechanics: bool, now: i64) -> Packets {
        let ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| a.alive() && a.info.flag("pve_npc"))
            .map(|a| a.id)
            .collect();
        let mut packets = Vec::new();
        for id in ids {
            let template = ar.a(id).info.int("npc_template");
            if live_local_mechanics && matches!(template, 3160113 | 3160115 | 3160116) {
                packets.extend(super::transport_traps::tick_emitter(ar, id, now));
                continue;
            }
            if template == 3160211 && !ar.has_buff(id, 15101, now) {
                packets.extend(ar.buff(id, 15101, now, None, None, None, false));
            }
            if matches!(template, 3150209 | 3150210)
                && ar.a(id).st::<PveNpcState>().turret_next_shot_at <= now
            {
                let pos = ar.a(id).position_at(now);
                let offset = if template == 3150209 {
                    (-360.0, 0.0)
                } else {
                    (360.0, 0.0)
                };
                let dest = (pos.0 + offset.0, pos.1 + offset.1);
                let (generation, count, brk) = {
                    let a = ar.a(id);
                    let st = a.st::<PveNpcState>();
                    (a.generation, st.pve_count, st.pve_break)
                };
                let interval = ar.fire_interval(id, now);
                ar.am(id).st_mut::<PveNpcState>().turret_next_shot_at =
                    now + (count - 1) * brk + interval;
                packets.extend(shots::shot(ar, id, dest, now, None));
                if ar.pk.as_ref().is_some_and(|pk| pk.finished) {
                    break;
                }
                for n in 1..count {
                    ar.q(
                        id,
                        now + n * brk,
                        Kind::Custom(
                            "pve_fixed_laser".into(),
                            json!([generation, dest.0, dest.1]),
                        ),
                    );
                }
            }
        }
        packets
    }

    /// Active Booster (Trợ Thủ) PvE hook: flat stats are applied at battle start
    /// (`boosters.py::apply_flat`); Boosters never invisibly kill nearby mobs.
    fn tick_booster_escort(&mut self, _ar: &mut Arena, _now: i64) -> Packets {
        vec![]
    }

    /// Port of the per-actor cadence in `pve_chapter1._ai` and
    /// `pve_movement.move`. Decisions are actor-local (200 ms), while a ready
    /// actor advances its existing walk on every 50 ms map tick.
    fn tick_chapter_npcs(&mut self, ar: &mut Arena, now: i64) -> Packets {
        let ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                a.info.flag("pve_npc")
                    && a.alive()
                    && !(self.chapter == 4
                        && is_chapter4_decor(a.info.int("npc_template"))
                        && a.info.int("npc_template") != 2676)
                    && !(self.chapter == 5
                        && matches!(
                            a.info.int("npc_template"),
                            517..=520 | 522 | 524..=526 | 578
                        ))
                    && !(self.chapter == 2 && is_chapter2_decor(a.info.int("npc_template")))
                    && !(self.chapter == 3 && is_chapter3_decor(a.info.int("npc_template")))
                    && !(self.chapter == 6
                        && is_chapter6_decor(a.info.int("npc_template"))
                        && a.info.int("npc_template") != 718)
                    && !(self.chapter == 7
                        && matches!(a.info.int("npc_template"), 3130210 | 3130211))
                    && !(self.chapter >= 8
                        && matches!(
                            a.info.int("npc_template"),
                            3150209 | 3150210 | 3160113 | 3160115 | 3160116
                        ))
            })
            .map(|a| a.id)
            .collect();
        let mut packets = Vec::new();
        for id in ids {
            if !ar.has(id) || !ar.a(id).alive() || ar.a(id).info.int("npc_template") == 265 {
                continue;
            }
            let tactics = super::tactics::tick(ar, id, now);
            if let Some(tactics) = tactics {
                packets.extend(tactics);
                continue;
            }
            let generation = ar.a(id).generation;
            let (notice_at, mut goal) = {
                let b = ar
                    .bots
                    .brains
                    .entry(id)
                    .or_insert_with(|| super::super::bot::Brain {
                        generation,
                        ..Default::default()
                    });
                if b.generation != generation {
                    *b = super::super::bot::Brain {
                        generation,
                        ..Default::default()
                    };
                }
                (b.notice_at, b.goal)
            };
            if now >= notice_at {
                if let Some(b) = ar.bots.brains.get_mut(&id) {
                    b.notice_at = now + 200;
                    b.pve_patrolling = false;
                }
                let pos = ar.a(id).position_at(now);
                let target = ar
                    .actors
                    .values()
                    .filter(|t| {
                        t.camp != ar.a(id).camp
                            && t.alive()
                            && !t.info.flag("map_object")
                            && !t.info.flag("pve_hostage")
                            && ar.is_area_targetable(t.id)
                            && super::super::bot::observable(ar, id, t.id, now)
                    })
                    .filter_map(|t| {
                        let tpos = t.position_at(now);
                        let distance = dist(pos, tpos);
                        (distance <= 600.0).then_some((t.id, tpos, distance))
                    })
                    .min_by(|a, b| {
                        a.2.partial_cmp(&b.2)
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then_with(|| a.0.cmp(&b.0))
                    });
                let template = ar.a(id).info.int("npc_template");
                if self.chapter == 5 && matches!(template, 527 | 567) {
                    let patrol = Self::patrol_goal_once(ar, id, now);
                    goal = Some(patrol);
                    super::movement::set_ground_goal(ar, id, patrol, true);
                    if template == 567 {
                        if let Some((target_id, target_pos, distance)) = target {
                            if distance <= 72.0
                                && now >= ar.a(id).cooldowns.get(&0).copied().unwrap_or(0)
                            {
                                ar.am(id).cooldowns.insert(0, now + 1000);
                                packets.extend(shots::shot(
                                    ar,
                                    id,
                                    target_pos,
                                    now,
                                    Some(target_id),
                                ));
                            }
                        }
                    }
                } else if self.chapter >= 8 && template == 3160112 {
                    let patrol = Self::patrol_goal_once(ar, id, now);
                    goal = Some(patrol);
                    super::movement::set_ground_goal(ar, id, patrol, true);
                    if let Some((target_id, target_pos, distance)) = target {
                        if distance <= 72.0
                            && !ar.blocked(id, "attack", now)
                            && now >= ar.a(id).cooldowns.get(&0).copied().unwrap_or(0)
                        {
                            let interval = ar.fire_interval(id, now).max(1);
                            ar.am(id).cooldowns.insert(0, now + interval);
                            packets.extend(shots::shot(ar, id, target_pos, now, Some(target_id)));
                        }
                    }
                } else if self.chapter == 4 && matches!(template, 1354 | 2676) {
                    let patrol = Self::patrol_goal_once(ar, id, now);
                    goal = Some(patrol);
                    super::movement::set_ground_goal(ar, id, patrol, true);
                    if let Some((target_id, target_pos, distance)) = target {
                        if template == 1354 && distance <= 144.0 {
                            packets.extend(super::support::explode(ar, id, now));
                        } else if template == 2676
                            && distance <= 72.0
                            && !ar.blocked(id, "attack", now)
                            && now >= ar.a(id).cooldowns.get(&0).copied().unwrap_or(0)
                        {
                            ar.am(id).cooldowns.insert(0, now + 1000);
                            packets.extend(shots::shot(ar, id, target_pos, now, Some(target_id)));
                        }
                    }
                } else if let Some((target_id, target_pos, distance)) = target {
                    let range = ar.a(id).st::<PveNpcState>().pve_fire_range as f64;
                    let in_range = distance <= range;
                    let g = if in_range { pos } else { target_pos };
                    goal = Some(g);
                    super::movement::set_ground_goal(ar, id, g, false);
                    if in_range {
                        packets.extend(stop_npc(ar, id, now));
                        packets
                            .extend(PVE_NPC_KIT.cast(ar, id, 0, pos, target_pos, target_id, now));
                    }
                } else {
                    let mut patrol = Self::patrol_goal_once(ar, id, now);
                    let mut patrolling = true;
                    if ar.a(id).info.int("npc_template") == 266 {
                        let st = ar.a(id).st::<PveNpcState>();
                        if st.route_queue.is_empty() && matches!(st.route_point, 12 | 14 | 16) {
                            patrol = ar.geometry.spawn(1, 0, false);
                            patrolling = false;
                        }
                    }
                    goal = Some(patrol);
                    super::movement::set_ground_goal(ar, id, patrol, patrolling);
                }
            }
            if ar.bots.brains.get(&id).map_or(false, |b| b.pve_patrolling)
                && !ar.a(id).info.flag("pve_trap")
                && !ar.a(id).motion.map_or(false, |m| m.3 > now)
                && !ar.blocked(id, "move", now)
                && ar.speed(id, now) > 0
            {
                // Between 200 ms perception ticks Python's `patrol_goal`
                // returns the current position at the hostage route endpoint.
                // The extraction extension is selected by `_ai` on the next
                // perception tick, not by this movement-boundary handoff.
                let patrol = Self::patrol_goal(ar, id, now);
                goal = Some(patrol);
                super::movement::set_ground_goal(ar, id, patrol, true);
            }
            if let Some(g) = goal {
                // `bot_ai.walk` advances pve_trap route legs on every ready
                // movement boundary via `pve_chapter1.trap_patrol_goal`, in
                // addition to the 200 ms perception decision above.
                let g = if ar.a(id).info.flag("pve_trap")
                    && !ar.a(id).motion.map_or(false, |m| m.3 > now)
                    && !ar.blocked(id, "move", now)
                    && ar.speed(id, now) > 0
                {
                    Self::patrol_goal(ar, id, now)
                } else {
                    g
                };
                if ar.a(id).info.flag("pve_flying") {
                    packets.extend(PveNpcKit::fly(ar, id, g, now));
                } else {
                    // Chapter 4's 2676 support aliens all enter the authored
                    // patrol together. The Python chapter controller walks
                    // each one immediately; do not let unrelated pathfinds
                    // earlier in this MapTick defer them to the next tick.
                    let template = ar.a(id).info.int("npc_template");
                    if self.chapter == 4 && template == 2676 {
                        ar.bots.repaths_tick_now = None;
                    }
                    packets.extend(ground_move(ar, id, g, now));
                }
            }
            if ar.geometry.id == 206
                && ar.a(id).info.int("npc_template") == 266
                && dist(ar.a(id).position_at(now), ar.geometry.spawn(1, 0, false)) <= 120.0
                && !self.rescued.contains(&id)
            {
                self.rescued.push(id);
                let actor = ar.am(id);
                actor.info.in_room = false;
                actor.motion = None;
                packets.push(removed(id));
            }
            // Chapter 8-9 escorts (`pve_chapter8_9.py:165-179`).
            if self.chapter >= 8 {
                let tpl = ar.a(id).info.int("npc_template");
                if matches!(tpl, 3140212 | 3160203) {
                    let pt = ar.a(id).info.int("point");
                    let end = match (ar.geometry.id, pt) {
                        (31402, 901) => Some((1898.0, 1395.0)),
                        (31402, 902) => Some((1088.0, 505.0)),
                        (31602, 301) => Some((1026.0, 933.0)),
                        _ => None,
                    };
                    if let Some(end_pos) = end {
                        let apos = ar.a(id).position_at(now);
                        if !self.escort_done.contains(&pt) && dist(apos, end_pos) <= 24.0 {
                            self.escort_done.push(pt);
                            if tpl == 3140212 {
                                let actor = ar.am(id);
                                actor.hp = d(0);
                                actor.info.in_room = false;
                                actor.motion = None;
                                packets.push(removed(id));
                            }
                        }
                    }
                }
            }
        }
        packets
    }

    fn flush_pending(&mut self, ar: &mut Arena) -> Packets {
        let mut packets = Vec::new();
        for (obj_id, at) in std::mem::take(&mut ar.pve_pending_destroyed_objects) {
            packets.extend(self.apply_object_destroyed(ar, obj_id, at));
        }
        for (rule, tpl, pt, looping, at) in std::mem::take(&mut ar.pve_pending_rule_kills) {
            packets.extend(self.apply_rule_kill(ar, rule, tpl, pt, looping, at));
            if ar.pk.as_ref().is_some_and(|pk| pk.finished) {
                return packets;
            }
        }
        packets
    }

    fn tick_crossing(&mut self, ar: &mut Arena, now: i64) -> Packets {
        let Some((end_a, end_b)) = crossing_ends(ar.geometry.id) else {
            return vec![];
        };
        let Some((ppos, alive, in_stasis)) = ar
            .actors
            .get(&self.player_id)
            .map(|p| (p.position_at(now), p.alive(), ar.in_stasis(self.player_id)))
        else {
            return vec![];
        };
        if dist(ppos, end_a) > 24.0 && dist(ppos, end_b) > 24.0 {
            self.crossing_latched = false;
        }
        if self.crossing_latched || !alive || in_stasis {
            return vec![];
        }
        for (start, dest) in [(end_a, end_b), (end_b, end_a)] {
            if dist(ppos, start) > 24.0
                || ar
                    .geometry
                    .wall_contact(ppos, start, 0.0, &[], false)
                    .is_some()
            {
                continue;
            }
            if ar
                .geometry
                .wall_contact(dest, dest, 35.999, &[], false)
                .is_some()
                || !ar.geometry.can_walk_to(dest)
            {
                continue;
            }
            let occupied = ar.actors.values().any(|a| {
                a.id != self.player_id
                    && a.alive()
                    && !a.info.flag("map_object")
                    && dist(a.position_at(now), dest) < 72.0
            });
            if occupied {
                continue;
            }
            {
                let p = ar.am(self.player_id);
                p.position = dest;
                p.motion = None;
                p.motion_kind = 0;
            }
            self.crossing_latched = true;
            return vec![super::super::protocol::stop_move(
                ar.scene_id,
                self.player_id,
                dest,
            )];
        }
        vec![]
    }

    fn tick_chapter7_mechanisms(ar: &mut Arena, now: i64) -> Packets {
        let ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                a.alive()
                    && a.info.flag("pve_npc")
                    && matches!(a.info.int("npc_template"), 3130210 | 3130211)
                    && a.st::<PveNpcState>().turret_next_shot_at <= now
            })
            .map(|a| a.id)
            .collect();
        let mut packets = Vec::new();
        for id in ids {
            let template = ar.a(id).info.int("npc_template");
            let pos = ar.a(id).position_at(now);
            let offset = if template == 3130210 {
                (-360.0, 0.0)
            } else {
                (360.0, 0.0)
            };
            let dest = (pos.0 + offset.0, pos.1 + offset.1);
            let (generation, count, brk) = {
                let a = ar.a(id);
                let st = a.st::<PveNpcState>();
                (a.generation, st.pve_count, st.pve_break)
            };
            let interval = ar.fire_interval(id, now);
            ar.am(id).st_mut::<PveNpcState>().turret_next_shot_at =
                now + (count - 1) * brk + interval;
            packets.extend(shots::shot(ar, id, dest, now, None));
            if ar.pk.as_ref().is_some_and(|pk| pk.finished) {
                break;
            }
            for n in 1..count {
                ar.q(
                    id,
                    now + n * brk,
                    Kind::Custom(
                        "pve_fixed_laser".into(),
                        json!([generation, dest.0, dest.1]),
                    ),
                );
            }
        }
        packets
    }

    fn tick_chapter_switches(&mut self, ar: &mut Arena, ppos: P, now: i64) -> Packets {
        let mut packets = Vec::new();
        let map_id = ar.geometry.id;
        // Chapter 2 authored switches (`402/403` template 416 in `pve_spawns`).
        if self.chapter == 2 {
            let switches = chapter2_switches(map_id);
            if !switches.is_empty() {
                let records: Vec<Value> = ar
                    .geometry
                    .data
                    .get("pve_spawns")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for &(point, door, radius) in switches {
                    if ar.pve_open_doors.contains(&door) {
                        continue;
                    }
                    let sw_pos = records.iter().find_map(|r| {
                        if r.get("point").and_then(Value::as_i64) != Some(point) {
                            return None;
                        }
                        let has_416 = r
                            .get("templates")
                            .and_then(Value::as_array)
                            .map_or(false, |t| t.iter().any(|v| v.as_i64() == Some(416)));
                        if !has_416 {
                            return None;
                        }
                        let pos = r.get("position").and_then(Value::as_array)?;
                        Some((pos.first()?.as_f64()?, pos.get(1)?.as_f64()?))
                    });
                    let Some(spos) = sw_pos else {
                        continue;
                    };
                    let eff_radius = if self.balance.is_some() {
                        radius.max(108.0)
                    } else {
                        radius
                    };
                    if dist(ppos, spos) > eff_radius {
                        continue;
                    }
                    ar.pve_open_doors.push(door);
                    let door_ids: Vec<u32> = ar
                        .actors
                        .values()
                        .filter(|a| {
                            a.alive()
                                && matches!(a.info.int("npc_template"), 414 | 415)
                                && a.info.int("point") == door
                        })
                        .map(|a| a.id)
                        .collect();
                    for did in door_ids {
                        let dr = ar.am(did);
                        dr.hp = d(0);
                        dr.info.extra.insert("hp".into(), json!(0));
                        dr.info.in_room = false;
                        dr.motion = None;
                        packets.push(removed(did));
                    }
                    self.pending_spawns
                        .retain(|s| !(matches!(s.template, 414 | 415) && s.point == door));
                    map_objects::rebuild_geometry(ar);
                }
            }
        }
        // Chapter 3 Map 405 claimed allied guns (points 14, 15 in stage 2) & Map 406 switch 1416 -> door 48.
        if self.chapter == 3 {
            let records: Vec<Value> = ar
                .geometry
                .data
                .get("pve_spawns")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if map_id == 405 && self.stage == 2 {
                for point in [14_i64, 15_i64] {
                    if self.claimed_guns.contains(&point) {
                        continue;
                    }
                    let gun_row = records.iter().find(|r| {
                        r.get("point").and_then(Value::as_i64) == Some(point)
                            && r.get("templates")
                                .and_then(Value::as_array)
                                .map_or(false, |t| t.iter().any(|v| v.as_i64() == Some(1432)))
                    });
                    let Some(gun_row) = gun_row else {
                        continue;
                    };
                    let gpos = gun_row
                        .get("position")
                        .and_then(Value::as_array)
                        .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)));
                    let Some(gpos) = gpos else {
                        continue;
                    };
                    if dist(ppos, gpos) > 100.0 {
                        continue;
                    }
                    let enemy_rules: Vec<i64> = records
                        .iter()
                        .filter(|r| {
                            r.get("point").and_then(Value::as_i64) == Some(point)
                                && r.get("templates")
                                    .and_then(Value::as_array)
                                    .map_or(false, |t| t.iter().any(|v| v.as_i64() == Some(1427)))
                        })
                        .filter_map(|r| r.get("index").and_then(Value::as_i64))
                        .collect();
                    let enemy_pending = self.pending_spawns.iter().any(|s| {
                        s.authored
                            .as_ref()
                            .map_or(false, |a| enemy_rules.contains(&a.rule))
                    });
                    let enemy_alive = ar
                        .actors
                        .values()
                        .any(|a| a.alive() && enemy_rules.contains(&a.info.int("pve_rule")));
                    if !enemy_pending && !enemy_alive {
                        self.claimed_guns.push(point);
                        self.schedule_record(ar, gun_row, now, true, false, None);
                    }
                }
            }
            if map_id == 406 && !ar.pve_open_doors.contains(&48) {
                let sw_pos = records.iter().find_map(|r| {
                    let has_1416 = r
                        .get("templates")
                        .and_then(Value::as_array)
                        .map_or(false, |t| t.iter().any(|v| v.as_i64() == Some(1416)));
                    if !has_1416 {
                        return None;
                    }
                    let pos = r.get("position").and_then(Value::as_array)?;
                    Some((pos.first()?.as_f64()?, pos.get(1)?.as_f64()?))
                });
                if let Some(spos) = sw_pos {
                    let eff_radius = if self.balance.is_some() { 108.0 } else { 96.0 };
                    if dist(ppos, spos) <= eff_radius {
                        ar.pve_open_doors.push(48);
                        let door_ids: Vec<u32> = ar
                            .actors
                            .values()
                            .filter(|a| a.alive() && a.info.int("npc_template") == 1414)
                            .map(|a| a.id)
                            .collect();
                        for did in door_ids {
                            let dr = ar.am(did);
                            dr.hp = d(0);
                            dr.info.extra.insert("hp".into(), json!(0));
                            dr.info.in_room = false;
                            dr.motion = None;
                            packets.push(removed(did));
                        }
                        self.pending_spawns.retain(|s| s.template != 1414);
                        map_objects::rebuild_geometry(ar);
                    }
                }
            }
        }
        // Chapter 4 Map 703 laser controller & two blue star pads (`5036` at `(444, 2796)` and `(324, 2988)`).
        if self.chapter == 4 && map_id == 703 && !self.laser_disabled {
            let on_controller =
                dist(ppos, (540.0, 2820.0)) <= if self.balance.is_some() { 108.0 } else { 96.0 };
            let on_blue_pad = self.balance.is_some()
                && (dist(ppos, (444.0, 2796.0)) <= 72.0 || dist(ppos, (324.0, 2988.0)) <= 72.0);
            if on_controller || on_blue_pad {
                self.laser_disabled = true;
                packets.extend(self.stop_points(ar, &[145, 146]));
                let laser_ids: Vec<u32> = ar
                    .actors
                    .values()
                    .filter(|a| a.alive() && matches!(a.info.int("npc_template"), 2612 | 2613))
                    .map(|a| a.id)
                    .collect();
                for lid in laser_ids {
                    let actor = ar.am(lid);
                    actor.hp = d(0);
                    actor.info.extra.insert("hp".into(), json!(0));
                    actor.info.in_room = false;
                    actor.motion = None;
                    packets.push(removed(lid));
                }
                if self.balance.is_some() {
                    packets.push(super::super::modes::quicksand::notice(
                        "Đã tắt hàng rào điện!",
                    ));
                }
            }
        }
        // Live play: shock player if touching an active electric fence barrier (`414`/`415`/`1414`)
        // on Maps 402/403/406 before disabling its switch.
        if self.balance.is_some() && matches!(map_id, 402 | 403 | 406) {
            let last_shock = ar.a(self.player_id).info.int("_pve_fence_shock_at");
            if now >= last_shock + 500 {
                let barriers: Vec<(i64, [f64; 4])> = ar
                    .geometry
                    .data
                    .get("pve_barriers")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|b| {
                        let pt = b.get("point")?.as_i64()?;
                        let r = b.get("rect")?.as_array()?;
                        if r.len() < 4 {
                            return None;
                        }
                        Some((
                            pt,
                            [
                                r[0].as_f64()?,
                                r[1].as_f64()?,
                                r[2].as_f64()?,
                                r[3].as_f64()?,
                            ],
                        ))
                    })
                    .collect();
                let touched = barriers.iter().any(|(pt, r)| {
                    !ar.pve_open_doors.contains(pt)
                        && ppos.0 >= r[0] - 40.0
                        && ppos.0 <= r[2] + 40.0
                        && ppos.1 >= r[1] - 40.0
                        && ppos.1 <= r[3] + 40.0
                });
                if touched {
                    ar.am(self.player_id)
                        .info
                        .extra
                        .insert("_pve_fence_shock_at".into(), json!(now));
                    let next_hp = (ar.a(self.player_id).hp - d(250)).max(d(0));
                    packets.extend(ar.commit_hp(self.player_id, next_hp, now, false));
                }
            }
        }
        packets
    }

    pub fn tick(&mut self, ar: &mut Arena, now: i64) -> Packets {
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return vec![];
        }
        let mut packets = Vec::new();
        packets.extend(self.flush_pending(ar));
        if ar.pk.as_ref().is_some_and(|p| p.finished) {
            return packets;
        }

        // Chapter controllers initialize generic hazards on their first PvE
        // tick, after the three second intro. Chapters 2 and 3/4 pass
        // different airstrike policies; the other chapters do not initialize
        // this generic hazard table at all.
        if !self.hazards_initialized {
            self.hazards_initialized = true;
            if matches!(self.chapter, 2 | 3 | 4) {
                let (hazards, initial_packets) = hazards::initialize(ar, self.chapter >= 3);
                self.hazards = hazards;
                packets.extend(initial_packets);
            }
            // Map 502 removes its temporary entrance blocker as part of the
            // first chapter tick, before the authored wave's due spawns.
            if self.chapter == 5 && ar.geometry.id == 502 {
                packets.extend(Self::open_barrier_doors(ar, Some(&[177])));
            }
        }

        // 0a. Approved crossings (Maps 501, 502, 603, 31302).
        packets.extend(self.tick_crossing(ar, now));

        // 0b. Process map `pve_zones` triggers (Ch1 uses zone display ID; Ch2-9 use zone array index).
        let mut human_ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| a.info.human && a.alive() && !ar.in_stasis(a.id))
            .map(|a| a.id)
            .collect();
        human_ids.sort_unstable();
        if human_ids.is_empty() {
            if let Some(p) = ar
                .actors
                .get(&self.player_id)
                .filter(|p| p.alive() && !ar.in_stasis(self.player_id))
            {
                human_ids.push(p.id);
            }
        }
        for hid in &human_ids {
            let ppos = ar.a(*hid).position_at(now);
            packets.extend(self.tick_chapter_switches(ar, ppos, now));
        }
        if let Some(p) = ar
            .actors
            .get(&self.player_id)
            .filter(|p| p.alive() && !ar.in_stasis(self.player_id))
        {
            let ppos = p.position_at(now);
            let map_id = ar.geometry.id;
            let zones: Vec<Value> = ar
                .geometry
                .data
                .get("pve_zones")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            for (zone_index, z) in zones.iter().enumerate() {
                let Some(fields) = z.get("fields").and_then(|v| v.as_array()) else {
                    continue;
                };
                if fields.len() < 5 {
                    continue;
                }
                let zid = fields[0].as_i64().unwrap_or(0);
                let done_key = if self.chapter == 1 {
                    zid
                } else {
                    zone_index as i64
                };
                if self.zone_done.contains(&done_key) {
                    continue;
                }
                if self.chapter == 5 && self.disabled_zones.contains(&zid) {
                    continue;
                }
                let mut x = fields[1].as_f64().unwrap_or(0.0);
                let mut y = fields[2].as_f64().unwrap_or(0.0);
                let mut w = fields[3].as_f64().unwrap_or(0.0);
                let mut h = fields[4].as_f64().unwrap_or(0.0);
                // `pve_chapter6.zone_fields`: Map 30101 switch approach offsets.
                if map_id == 30101 && zid == 1 {
                    x -= 24.0;
                    w += 24.0;
                } else if map_id == 30101 && zid == 6 {
                    w += 144.0;
                } else if self.balance.is_some() && map_id == 30103 && zid == 2 {
                    // Tight floor switch behind collision border (closest walkable 99.6px).
                    x -= 108.0;
                    y -= 108.0;
                    w += 216.0;
                    h += 216.0;
                } else if self.balance.is_some() && map_id == 504 && zid == 4 {
                    // Tight floor switch (closest walkable 66.9px).
                    x -= 72.0;
                    y -= 72.0;
                    w += 144.0;
                    h += 144.0;
                }
                let inside = ppos.0 >= x && ppos.0 <= x + w && ppos.1 >= y && ppos.1 <= y + h;
                if inside {
                    self.zone_done.push(done_key);
                    if self.chapter == 2 && self.stage == 0 {
                        let final_zone = match map_id {
                            211 => Some(6),
                            212 => Some(1),
                            213 => Some(3),
                            _ => None,
                        };
                        if final_zone == Some(zid) {
                            packets.extend(self.enter_stage(ar, 1, now));
                        }
                    }
                    if let Some(scripts) = z.get("scripts").and_then(|v| v.as_array()) {
                        packets.extend(self.run_scripts(ar, scripts, now));
                    }
                    if map_id == 506 {
                        self.switches.push(zid);
                    }
                }
            }
            // Chapter 1 Map 205 bridge ambush trigger (`pve_chapter1.py:222-225`).
            if map_id == 205 && self.stage == 4 && self.zone_done.contains(&1) && !self.bridge {
                self.bridge = true;
                let w4: Vec<Value> = ar
                    .geometry
                    .data
                    .get("pve_spawns")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|r| r.get("wave").and_then(Value::as_u64) == Some(4))
                    .cloned()
                    .collect();
                for (n, row) in w4.iter().enumerate() {
                    self.schedule_record(ar, row, now, false, false, Some(2 + (n as i64) * 2));
                }
            }
            // Chapter 5 Map 504 exit check.
            if map_id == 504 {
                self.at_exit =
                    ppos.0 >= 2030.0 && ppos.0 <= 2110.0 && ppos.1 >= 380.0 && ppos.1 <= 440.0;
            }

            // Chapter 2 hostage 409 rescue (`pve_chapter2.py:153`).
            let hostages_near: Vec<u32> = ar
                .actors
                .values()
                .filter(|a| {
                    a.alive()
                        && a.info.int("npc_template") == 409
                        && dist(ppos, a.position_at(now)) <= 72.0
                })
                .map(|a| a.id)
                .collect();
            for hid in hostages_near {
                let rule = ar.a(hid).info.int("pve_rule") as u32;
                if !self.rescued.contains(&rule) {
                    self.rescued.push(rule);
                }
                let h = ar.am(hid);
                h.hp = d(0);
                h.info.extra.insert("hp".into(), json!(0));
                h.info.in_room = false;
                h.motion = None;
                packets.push(removed(hid));
            }
        }

        // 1. Map 201 Ambush / Boss trigger (`pve_rules.py`).
        if ar.geometry.id == 201 {
            if !self.ambush_triggered {
                for hid in &human_ids {
                    if self.ambush_triggered {
                        break;
                    }
                    let (px, py) = ar.a(*hid).position_at(now);
                    if let Some(zone) = ar
                        .geometry
                        .data
                        .get("pve_ambush_zone")
                        .and_then(|v| v.as_array())
                    {
                        if zone.len() >= 4 {
                            let (l, t, w, h) = (
                                zone[0].as_f64().unwrap_or(0.0),
                                zone[1].as_f64().unwrap_or(0.0),
                                zone[2].as_f64().unwrap_or(0.0),
                                zone[3].as_f64().unwrap_or(0.0),
                            );
                            if px >= l && px <= l + w && py >= t && py <= t + h {
                                self.ambush_triggered = true;
                                let pt27 = Self::spawn_point_pos(ar, 27, (px + 240.0, py));
                                let (nid, pkt) =
                                    self.spawn_npc(ar, 27, pt27, 1109, 0, false, false, now);
                                self.ambush_id = Some(nid);
                                packets.push(pkt);
                            }
                        }
                    }
                }
            } else if !self.boss_stage_started {
                let ambush_dead = self
                    .ambush_id
                    .map(|aid| ar.actors.get(&aid).map_or(true, |a| !a.alive()))
                    .unwrap_or(true);
                if ambush_dead {
                    self.boss_stage_started = true;
                    packets.extend(Self::open_barrier_doors(ar, Some(&[22, 23, 24])));
                    for pt in [10i64, 12] {
                        let pos = Self::spawn_point_pos(ar, pt, (600.0, 400.0));
                        for (idx, tpl) in [1102i64, 1115].iter().enumerate() {
                            self.pending_spawns.push(PendingSpawn {
                                point: pt,
                                position: pos,
                                template: *tpl,
                                camp: 0,
                                due_at: now + ((idx as i64) + 1) * 1000,
                                is_boss: false,
                                is_elite: idx == 1,
                                authored: None,
                            });
                        }
                    }
                    let boss_pos = Self::spawn_point_pos(ar, 6, (600.0, 260.0));
                    self.pending_spawns.push(PendingSpawn {
                        point: 6,
                        position: boss_pos,
                        template: 1120,
                        camp: 0,
                        due_at: now + 5000,
                        is_boss: true,
                        is_elite: false,
                        authored: None,
                    });
                }
            }
        }

        // 2. Spawn queued NPCs, tick chapter mechanisms, hazards, & Booster escort.
        packets.extend(self.spawn_due(ar, now));
        if self.chapter == 2 {
            packets.extend(Self::tick_chapter2_turrets(ar, now));
        }
        let live_local_mechanics = self.balance.is_some();
        if self.chapter == 5 {
            packets.extend(Self::tick_chapter5_mechanisms(
                ar,
                &mut self.rescued,
                live_local_mechanics,
                now,
            ));
        }
        if self.chapter == 3 {
            for hid in &human_ids {
                packets.extend(Self::tick_chapter3_mechanisms(
                    ar,
                    *hid,
                    &mut self.rescued,
                    now,
                ));
            }
        }
        if self.chapter == 4 {
            for hid in &human_ids {
                packets.extend(Self::tick_chapter4_mechanisms(
                    ar,
                    *hid,
                    &mut self.rescued,
                    now,
                ));
            }
        }
        if self.chapter == 6 {
            for hid in &human_ids {
                packets.extend(Self::tick_chapter6_mechanisms(
                    ar,
                    *hid,
                    &mut self.rescued,
                    now,
                ));
            }
        }
        if self.chapter == 7 {
            packets.extend(Self::tick_chapter7_mechanisms(ar, now));
        }
        if self.chapter >= 8 {
            packets.extend(Self::tick_chapter8_9_mechanisms(
                ar,
                live_local_mechanics,
                now,
            ));
        }
        packets.extend(hazards::tick(ar, &mut self.hazards, self.player_id, now));
        packets.extend(self.tick_booster_escort(ar, now));
        packets.extend(self.flush_pending(ar));
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return packets;
        }

        // 3. NPC combat AI tick.
        if ar.geometry.id == 201 {
            // 3a. High-frequency (20ms) motion boundary handoff: immediately continue or stop NPCs right when their motion ends
            // so the client never overshoots and snaps back ("tele 1 tí").
            if let Some(player) = ar.actors.get(&self.player_id).filter(|p| p.alive()) {
                let ppos = player.position_at(now);
                let mut finished_movers: Vec<(u32, P, bool, f64)> = ar
                    .actors
                    .values()
                    .filter(|a| {
                        a.info.flag("pve_npc")
                            && a.alive()
                            && a.camp == 0
                            && !a.info.flag("pve_hostage")
                            && !a.info.flag("pve_trap")
                            && !a.info.flag("pve_switch")
                            && !a.info.flag("pve_stationary")
                            && now < self.next_ai_at
                            && a.motion.map_or(false, |m| now >= m.3)
                    })
                    .map(|a| {
                        let range = a.st::<PveNpcState>().pve_fire_range as f64;
                        (a.id, a.position_at(now), a.info.flag("pve_flying"), range)
                    })
                    .collect();
                finished_movers.sort_by_key(|(id, _, _, _)| *id);
                for (nid, npos, flying, range) in finished_movers {
                    let d_np = dist(npos, ppos);
                    let has_los = ar
                        .geometry
                        .wall_contact(npos, ppos, 0.0, &[], true)
                        .is_none();
                    if d_np <= 600.0 && has_los && d_np > range {
                        if flying {
                            packets.extend(PveNpcKit::fly(ar, nid, ppos, now));
                        } else {
                            super::movement::set_ground_goal(ar, nid, ppos, false);
                            packets.extend(ground_move(ar, nid, ppos, now));
                        }
                    } else if d_np > 600.0 || !has_los {
                        let goal = Self::patrol_goal(ar, nid, now);
                        if flying {
                            packets.extend(PveNpcKit::fly(ar, nid, goal, now));
                        } else {
                            super::movement::set_ground_goal(ar, nid, goal, true);
                            packets.extend(ground_move(ar, nid, goal, now));
                        }
                    } else if !flying {
                        super::movement::set_ground_goal(ar, nid, npos, false);
                        packets.extend(stop_npc(ar, nid, now));
                    }
                }
            }

            // 3b. NPC combat AI tick (200ms cadence): only shoot with clear line-of-sight (never shoot into walls/barrels!)
            if now >= self.next_ai_at {
                self.next_ai_at = now + 200;
                let mut npcs: Vec<(u32, P, bool, f64)> = ar
                    .actors
                    .values()
                    .filter(|a| {
                        a.info.flag("pve_npc")
                            && a.alive()
                            && a.camp == 0
                            && !a.info.flag("pve_hostage")
                            && !a.info.flag("pve_trap")
                            && !a.info.flag("pve_switch")
                    })
                    .map(|a| {
                        let range = a.st::<PveNpcState>().pve_fire_range as f64;
                        (a.id, a.position_at(now), a.info.flag("pve_flying"), range)
                    })
                    .collect();
                // Python's actor dictionary keeps NPC spawn order. The native
                // object serial is monotonic within the NPC class, so use it to
                // preserve that order even when dead actors were removed/re-added.
                npcs.sort_by_key(|(id, _, _, _)| *id);

                if let Some(player) = ar.actors.get(&self.player_id).filter(|p| p.alive()) {
                    let ppos = player.position_at(now);
                    for (nid, npos, flying, range) in npcs {
                        let d_np = dist(npos, ppos);
                        let has_los = ar
                            .geometry
                            .wall_contact(npos, ppos, 0.0, &[], true)
                            .is_none();
                        let in_range = d_np <= range && d_np <= 600.0 && has_los;
                        if in_range {
                            // pve_chapter1._ai calls bot_ai.stop before casting whenever
                            // the observed player enters this NPC's true weapon range.
                            // It also sets the movement goal to the current position;
                            // clear any cached pursuit goal before the 50 ms walker runs.
                            super::movement::set_ground_goal(ar, nid, npos, false);
                            packets.extend(stop_npc(ar, nid, now));
                            packets.extend(PVE_NPC_KIT.cast(
                                ar,
                                nid,
                                0,
                                npos,
                                ppos,
                                self.player_id,
                                now,
                            ));
                        }
                        // Only pursue an observable target; otherwise follow the authored patrol graph.
                        if d_np <= 600.0 && has_los && d_np > range {
                            if flying {
                                packets.extend(PveNpcKit::fly(ar, nid, ppos, now));
                            } else {
                                super::movement::set_ground_goal(ar, nid, ppos, false);
                                packets.extend(ground_move(ar, nid, ppos, now));
                            }
                        } else if d_np > 600.0 || !has_los {
                            let goal = Self::patrol_goal(ar, nid, now);
                            if flying {
                                packets.extend(PveNpcKit::fly(ar, nid, goal, now));
                            } else {
                                super::movement::set_ground_goal(ar, nid, goal, true);
                                packets.extend(ground_move(ar, nid, goal, now));
                            }
                        } else if !in_range && !flying {
                            super::movement::set_ground_goal(ar, nid, npos, false);
                            packets.extend(stop_npc(ar, nid, now));
                        }
                    }
                }
            }
            // Execute cached ground movement every simulation tick. Python refreshes
            // decisions every 200 ms but calls pve_movement.move on every 50 ms tick.
            let mut ground_ids: Vec<u32> = ar
                .actors
                .values()
                .filter(|a| {
                    a.info.flag("pve_npc")
                        && a.alive()
                        && a.camp == 0
                        && !a.info.flag("pve_hostage")
                        && !a.info.flag("pve_trap")
                        && !a.info.flag("pve_switch")
                        && !a.info.flag("pve_stationary")
                        && !a.info.flag("pve_flying")
                        && a.motion.map_or(true, |m| m.3 <= now)
                        && ar.bots.brains.get(&a.id).and_then(|b| b.goal).is_some()
                })
                .map(|a| a.id)
                .collect();
            ground_ids.sort_unstable();
            for id in ground_ids {
                let goal = ar.bots.brains.get(&id).and_then(|b| b.goal).unwrap();
                packets.extend(ground_move(ar, id, goal, now));
            }
        } else {
            packets.extend(self.tick_chapter_npcs(ar, now));
        }

        packets.extend(self.flush_pending(ar));
        self.run.lives = ar.pve_lives;
        if let Some((dead_id, death_at)) = ar.pve_player_death_pending.take() {
            if self.run.lives == 0 && !ar.pk.as_ref().is_some_and(|pk| pk.finished) {
                packets.extend(self.settle_loss(ar, dead_id, death_at));
            }
        }
        if let Some(death_at) = ar.pve_boss_death_pending.take() {
            packets.extend(self.finish_win(ar, death_at));
            return packets;
        }
        if ar.pk.as_ref().is_some_and(|p| p.finished) {
            return packets;
        }

        // 4. Authoritative per-chapter stage progression & non-boss victory checks.
        let map_id = ar.geometry.id;
        let records: Vec<Value> = ar
            .geometry
            .data
            .get("pve_spawns")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        match self.chapter {
            1 => {
                if map_id == 201 {
                    let boss_dead = self
                        .boss_id
                        .map(|bid| ar.actors.get(&bid).map_or(true, |a| !a.alive()))
                        .unwrap_or(false);
                    if self.boss_spawned && boss_dead {
                        packets.extend(self.finish_win(ar, now));
                    }
                } else if let Some(stages) = chapter_stages(map_id) {
                    let enemies = ar.actors.values().any(|a| {
                        a.alive()
                            && a.info.flag("pve_npc")
                            && a.camp != 1
                            && !a.info.flag("pve_hostage")
                    });
                    let waiting = self.pending_spawns.iter().any(|s| {
                        !is_helper_template(s.template) && !is_hostage_template(s.template)
                    });
                    if map_id == 206 && self.stage == 5 {
                        if self.rescued.len() == 3 {
                            packets.extend(self.finish_win(ar, now));
                        }
                    } else if !enemies && !waiting {
                        if map_id == 204 && self.stage == 8 {
                            let at_exit = ar
                                .actors
                                .get(&self.player_id)
                                .filter(|p| p.alive())
                                .and_then(|p| {
                                    let ppos = p.position_at(now);
                                    ar.geometry
                                        .data
                                        .get("pve_zones")
                                        .and_then(Value::as_array)
                                        .and_then(|zs| {
                                            zs.iter().find(|z| {
                                                z.get("fields")
                                                    .and_then(Value::as_array)
                                                    .and_then(|f| f.first())
                                                    .and_then(Value::as_i64)
                                                    == Some(1)
                                            })
                                        })
                                        .and_then(|z| z.get("fields").and_then(Value::as_array))
                                        .map(|f| {
                                            let x = f.get(1).and_then(Value::as_f64).unwrap_or(0.0);
                                            let y = f.get(2).and_then(Value::as_f64).unwrap_or(0.0);
                                            let w = f.get(3).and_then(Value::as_f64).unwrap_or(0.0);
                                            let h = f.get(4).and_then(Value::as_f64).unwrap_or(0.0);
                                            ppos.0 >= x
                                                && ppos.0 <= x + w
                                                && ppos.1 >= y
                                                && ppos.1 <= y + h
                                        })
                                })
                                .unwrap_or(false);
                            if at_exit {
                                packets.extend(self.finish_win(ar, now));
                            }
                        } else if map_id == 205 && self.stage == 4 && !self.bridge {
                            // Wait for bridge zone trigger.
                        } else if map_id == 204 && self.stage == 2 && !self.zone_done.contains(&9) {
                            // Wait for zone 9 trigger.
                        } else if Some(&self.stage) == stages.last() {
                            packets.extend(self.finish_win(ar, now));
                        } else if let Some(pos) = stages.iter().position(|&w| w == self.stage) {
                            if let Some(&next_wave) = stages.get(pos + 1) {
                                packets.extend(self.enter_stage(ar, next_wave, now));
                            }
                        }
                    }
                }
            }
            2 => {
                if map_id == 212 && self.boss_kills > 0 {
                    if let Some(p) = ar.actors.get(&self.player_id).filter(|p| p.alive()) {
                        if dist(p.position_at(now), (852.0, 324.0)) <= 120.0 {
                            packets.extend(self.finish_win(ar, now));
                            return packets;
                        }
                    }
                }
                if let Some(stages) = chapter_stages(map_id) {
                    let enemies = ar.actors.values().any(|a| {
                        a.alive()
                            && a.info.flag("pve_npc")
                            && a.camp == 0
                            && !is_chapter2_decor(a.info.int("npc_template"))
                    });
                    let waiting = self
                        .pending_spawns
                        .iter()
                        .any(|s| s.camp == 0 && !is_chapter2_decor(s.template));
                    if !enemies && !waiting {
                        if let Some(pos) = stages.iter().position(|&w| w == self.stage) {
                            if let Some(&next_wave) = stages.get(pos + 1) {
                                packets.extend(self.enter_stage(ar, next_wave, now));
                            } else if map_id == 402 {
                                packets.extend(self.finish_win(ar, now));
                            }
                        }
                    }
                }
            }
            3 => {
                if let Some(stages) = chapter_stages(map_id) {
                    let enemies = ar.actors.values().any(|a| {
                        a.alive() && a.info.flag("pve_npc") && !a.info.flag("pve_unscored")
                    });
                    let waiting = self.pending_spawns.iter().any(|s| {
                        s.authored
                            .as_ref()
                            .and_then(|a| records.get(a.rule as usize))
                            .map_or(s.camp == 0, |row| {
                                is_objective_record(map_id, 3, row, s.template)
                            })
                    });
                    if !enemies && !waiting {
                        if !(map_id == 405 && self.stage == 2 && self.claimed_guns.len() < 2) {
                            if let Some(pos) = stages.iter().position(|&w| w == self.stage) {
                                if let Some(&next_wave) = stages.get(pos + 1) {
                                    packets.extend(self.enter_stage(ar, next_wave, now));
                                } else if map_id == 404 {
                                    packets.extend(self.finish_win(ar, now));
                                }
                            }
                        }
                    }
                }
            }
            4 => {
                if let Some(stages) = chapter_stages(map_id) {
                    let last = *stages.last().unwrap_or(&1);
                    if self.stage < last
                        && records
                            .iter()
                            .filter(|r| {
                                r.get("wave").and_then(Value::as_u64) == Some(self.stage as u64)
                            })
                            .all(|r| self.completed_rule(ar, r))
                    {
                        packets.extend(self.enter_stage(ar, self.stage + 1, now));
                    }
                    if matches!(map_id, 701 | 703)
                        && self.stage == last
                        && records.iter().all(|r| self.completed_rule(ar, r))
                    {
                        packets.extend(self.finish_win(ar, now));
                    }
                }
                if map_id == 702 && self.boss_kills > 0 {
                    let live = ar.actors.values().any(|a| {
                        a.alive()
                            && a.info.flag("pve_npc")
                            && a.camp == 0
                            && !is_chapter4_decor(a.info.int("npc_template"))
                    });
                    if !live {
                        packets.extend(self.finish_win(ar, now));
                    }
                } else if map_id == 305 {
                    let factories_dead = [33u32, 34, 35, 36].iter().all(|&inst| {
                        ar.actors
                            .get(&((3u32 << 26) | inst))
                            .map_or(true, |a| !a.alive())
                    });
                    let tanks_alive = ar
                        .actors
                        .values()
                        .any(|a| a.alive() && matches!(a.info.int("npc_template"), 1321..=1324));
                    if factories_dead && !tanks_alive {
                        packets.extend(self.finish_win(ar, now));
                    }
                }
            }
            5 => {
                if let Some(stages) = chapter_stages(map_id) {
                    let last = *stages.last().unwrap_or(&1);
                    if self.stage < last
                        && records
                            .iter()
                            .filter(|r| {
                                r.get("wave").and_then(Value::as_u64) == Some(self.stage as u64)
                            })
                            .all(|r| self.completed_rule(ar, r))
                    {
                        packets.extend(self.enter_stage(ar, self.stage + 1, now));
                    }
                }
                let all_clear = records.iter().all(|r| self.completed_rule(ar, r))
                    && !ar.actors.values().any(|a| {
                        a.alive() && a.info.flag("pve_npc") && !a.info.flag("pve_unscored")
                    });
                if matches!(map_id, 501 | 502) {
                    let last = chapter_stages(map_id)
                        .and_then(|s| s.last().copied())
                        .unwrap_or(6);
                    if self.stage == last && all_clear && (map_id == 501 || self.rescued.len() == 6)
                    {
                        packets.extend(self.finish_win(ar, now));
                    }
                } else if map_id == 504 && all_clear && self.allies_called && self.at_exit {
                    packets.extend(self.finish_win(ar, now));
                } else if map_id == 505 {
                    let factory_dead = ar
                        .actors
                        .get(&((3u32 << 26) | 20187))
                        .map_or(false, |f| !f.alive());
                    let no_live = !ar.actors.values().any(|a| {
                        a.alive()
                            && a.camp == 0
                            && a.info.flag("pve_npc")
                            && !is_chapter5_decor(a.info.int("npc_template"))
                    });
                    let base_clear = records.iter().all(|r| {
                        let delay = r.get("delay").and_then(Value::as_i64).unwrap_or(0);
                        let idx = r.get("index").and_then(Value::as_i64).unwrap_or(-1);
                        if delay >= 0 || self.active_rules.contains(&idx) {
                            self.completed_rule(ar, r)
                        } else {
                            true
                        }
                    });
                    if factory_dead && no_live && self.pending_spawns.is_empty() && base_clear {
                        for r in &records {
                            let delay = r.get("delay").and_then(Value::as_i64).unwrap_or(0);
                            let idx = r.get("index").and_then(Value::as_i64).unwrap_or(-1);
                            if delay < 0
                                && !self.active_rules.contains(&idx)
                                && !self.stopped_rules.contains(&idx)
                            {
                                self.stopped_rules.push(idx);
                            }
                        }
                        packets.extend(self.finish_win(ar, now));
                    }
                } else if map_id == 506 && self.stage == 1 {
                    let mut uniq = self.switches.clone();
                    uniq.sort_unstable();
                    uniq.dedup();
                    if uniq.len() == 3 {
                        packets.extend(self.enter_stage(ar, 2, now));
                    }
                }
            }
            6 => {
                if let Some(stages) = chapter_stages(map_id) {
                    let last = *stages.last().unwrap_or(&1);
                    if self.stage < last
                        && records
                            .iter()
                            .filter(|r| {
                                r.get("wave").and_then(Value::as_u64) == Some(self.stage as u64)
                            })
                            .all(|r| self.completed_rule(ar, r))
                    {
                        packets.extend(self.enter_stage(ar, self.stage + 1, now));
                    }
                }
                if map_id == 601 && self.stage == 5 && !self.rescued.is_empty() {
                    packets.extend(self.finish_win(ar, now));
                }
            }
            7 => {
                if map_id == 31301 && records.iter().all(|r| self.completed_rule(ar, r)) {
                    packets.extend(self.finish_win(ar, now));
                }
            }
            _ => {
                let needed = if map_id == 31402 { 2 } else { 0 };
                if self.escort_done.len() >= needed && !self.deferred_boss.is_empty() {
                    let waiting = std::mem::take(&mut self.deferred_boss);
                    for idx in waiting {
                        if let Some(row) = records.get(idx as usize) {
                            self.schedule_record(ar, row, now, true, false, None);
                        }
                    }
                }
            }
        }

        packets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pve_chapter_runtime_defaults() {
        let rt = PveChapterRuntime::default();
        assert_eq!(rt.run.lives, 3);
        assert!(rt.pending_spawns.is_empty());
        assert_eq!(chapter_of_map(201), 1);
        assert_eq!(chapter_of_map(30103), 6);
        assert_eq!(chapter_of_map(31602), 9);
    }

    fn test_pve_arena(map_id: i64) -> Option<Arena> {
        let db_path = "data/bangbang_test.sqlite3";
        let conn = rusqlite::Connection::open(db_path).ok()?;
        let _ = super::super::super::data::init(&conn);
        let geom = super::super::super::geometry::BattleMap::load(&conn, map_id)?;
        let mut ar = Arena::new(1001, geom, 3);
        ar.multiplayer = false;
        let mut info = Info::default();
        info.acct_id = 101;
        info.name = "Tester".into();
        info.tank_id = 10000019;
        info.tank_level = 6;
        info.human = true;
        info.in_room = true;
        info.extra.insert("pve_reward_version".into(), json!(3));
        let spawn = ar.geometry.spawn(1, 0, false);
        ar.spawn_actor(1, info, 1, spawn);
        ar.start_pk(0, false);
        Some(ar)
    }

    #[test]
    fn active_combat_map_31201_zones_objects_and_boss_win() {
        let Some(mut ar) = test_pve_arena(31201) else {
            return;
        };
        // Advance past 3s intro + initial wave spawns (up to 15s)
        let mut t = 0_i64;
        for _ in 0..300 {
            t += 50;
            ar.tick(t);
        }
        let initial_enemies: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| a.alive() && a.info.flag("pve_npc") && a.camp == 0)
            .map(|a| a.id)
            .collect();
        assert!(
            !initial_enemies.is_empty(),
            "31201 should spawn initial wave enemies"
        );

        // Kill all initial enemies
        for eid in initial_enemies {
            ar.am(eid).damage_credit = Some((1, ar.a(1).generation));
            let _ = ar.commit_hp(eid, d(0), t, false);
        }

        // Destroy every destructible map object with `pve_scripts` AND walk player through every `pve_zones`
        let obj_ids: Vec<u32> = ar
            .geometry
            .data
            .get("npcs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|n| {
                n.get("pve_scripts")
                    .and_then(Value::as_array)
                    .map_or(false, |s| !s.is_empty())
            })
            .filter_map(|n| n.get("instance").and_then(Value::as_u64))
            .map(|inst| (3u32 << 26) | (inst as u32))
            .collect();
        for oid in obj_ids {
            for _ in 0..10 {
                if !ar.actors.get(&oid).map_or(false, |a| a.alive()) {
                    break;
                }
                let _ = ar.commit_hp(oid, d(0), t, false);
            }
        }
        let zone_centers: Vec<P> = ar
            .geometry
            .data
            .get("pve_zones")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|z| {
                let f = z.get("fields")?.as_array()?;
                Some((
                    f.get(1)?.as_f64()? + f.get(3)?.as_f64()? * 0.5,
                    f.get(2)?.as_f64()? + f.get(4)?.as_f64()? * 0.5,
                ))
            })
            .collect();
        for center in zone_centers {
            ar.am(1).position = center;
            ar.am(1).motion = None;
            t += 50;
            ar.tick(t);
        }

        // Advance simulation so triggered ambush & boss rules spawn
        for _ in 0..400 {
            t += 50;
            ar.tick(t);
        }
        let boss_tpl = chapter_boss_template(31201).unwrap();
        let spawned_boss = ar
            .actors
            .values()
            .find(|a| a.alive() && a.info.int("npc_template") == boss_tpl)
            .map(|a| a.id);
        assert!(
            spawned_boss.is_some(),
            "31201 must spawn ambush waves and boss {boss_tpl} after zones/objects trigger"
        );

        // Kill the boss and verify victory settlement packets (1707 + 1708)
        let bid = spawned_boss.unwrap();
        ar.am(bid).damage_credit = Some((1, ar.a(1).generation));
        let mut pkts = ar.commit_hp(bid, d(0), t, false);
        t += 50;
        pkts.extend(ar.tick(t));
        assert!(
            ar.pk
                .as_ref()
                .is_some_and(|pk| pk.finished && pk.winner == 1),
            "Killing 31201 boss must settle victory"
        );
        assert!(
            pkts.iter().any(|p| p.mid == 1708),
            "Victory must emit PvE S1708 settlement"
        );
    }

    #[test]
    fn active_combat_staged_maps_advance_waves_past_stage_1() {
        for map_id in [204_i64, 401, 701, 501, 602] {
            let Some(mut ar) = test_pve_arena(map_id) else {
                continue;
            };
            let mut t = 0_i64;
            for _ in 0..300 {
                t += 50;
                ar.tick(t);
            }
            // Keep killing all spawned camp-0 enemies and walking zones until stage advances past 1
            for round in 0..8 {
                let live: Vec<u32> = ar
                    .actors
                    .values()
                    .filter(|a| {
                        a.alive()
                            && a.info.flag("pve_npc")
                            && a.camp == 0
                            && !is_decor_for_chapter(
                                chapter_of_map(map_id),
                                a.info.int("npc_template"),
                            )
                    })
                    .map(|a| a.id)
                    .collect();
                for eid in live {
                    ar.am(eid).damage_credit = Some((1, ar.a(1).generation));
                    let _ = ar.commit_hp(eid, d(0), t, false);
                }
                for _ in 0..160 {
                    t += 50;
                    ar.tick(t);
                }
                if ar.modes.pve.as_ref().map_or(false, |rt| rt.stage >= 2) {
                    break;
                }
                if round == 1 {
                    // Destroy map objects with `pve_scripts` (e.g. Map 701 entrance barricades)
                    let obj_ids: Vec<u32> = ar
                        .geometry
                        .data
                        .get("npcs")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|n| {
                            n.get("pve_scripts")
                                .and_then(Value::as_array)
                                .map_or(false, |s| !s.is_empty())
                        })
                        .filter_map(|n| n.get("instance").and_then(Value::as_u64))
                        .map(|inst| (3u32 << 26) | (inst as u32))
                        .collect();
                    for oid in obj_ids {
                        for _ in 0..10 {
                            if !ar.actors.get(&oid).map_or(false, |a| a.alive()) {
                                break;
                            }
                            let _ = ar.commit_hp(oid, d(0), t, false);
                        }
                    }
                    for _ in 0..80 {
                        t += 50;
                        ar.tick(t);
                    }
                }
                if round == 2 {
                    // Visit zones in case stage 1/2 waits for a zone trigger
                    let centers: Vec<P> = ar
                        .geometry
                        .data
                        .get("pve_zones")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|z| {
                            let f = z.get("fields")?.as_array()?;
                            Some((
                                f.get(1)?.as_f64()? + f.get(3)?.as_f64()? * 0.5,
                                f.get(2)?.as_f64()? + f.get(4)?.as_f64()? * 0.5,
                            ))
                        })
                        .collect();
                    for c in centers {
                        ar.am(1).position = c;
                        ar.am(1).motion = None;
                        t += 50;
                        ar.tick(t);
                    }
                }
            }
            let stage = ar.modes.pve.as_ref().map(|rt| rt.stage).unwrap_or(0);
            assert!(
                stage >= 2,
                "Map {map_id} failed to advance past stage 1 (got stage={stage})"
            );
        }
    }

    #[test]
    fn pve_map703_ocean_guard_electric_fence_dual_pads_and_boss_win() {
        let db_path = "data/bangbang_test.sqlite3";
        let Ok(conn) = rusqlite::Connection::open(db_path) else {
            return;
        };
        let _ = super::super::super::data::init(&conn);
        let Some(geom) = super::super::super::geometry::BattleMap::load(&conn, 703) else {
            return;
        };
        let mut ar = Arena::new(10703, geom, 3);
        ar.multiplayer = false;
        let mut info = Info::default();
        info.acct_id = 101;
        info.name = "Tester".into();
        info.tank_id = 10000071; // Joker
        info.tank_level = 6;
        info.human = true;
        info.in_room = true;
        info.extra.insert("pve_reward_version".into(), json!(3));
        info.extra.insert("pve_requested_map_id".into(), json!(703));
        info.extra.insert("booster_hp".into(), json!(800));
        info.extra.insert("booster_attack".into(), json!(600));
        info.extra.insert("booster_penetration".into(), json!(1500));
        info.extra.insert("booster_item_id".into(), json!(4440004));
        let spawn = ar.geometry.spawn(1, 0, false);
        ar.spawn_actor(1, info, 1, spawn);
        ar.start_pk(0, false);
        assert!(
            ar.a(1).stats.i("iCentesis") >= 1500 && ar.a(1).stats.i("iEgCtsis") >= 1500,
            "Booster penetration must apply to iCentesis and iEgCtsis in PvE"
        );
        assert!(
            ar.modes
                .pve
                .as_ref()
                .and_then(|p| p.balance.as_ref())
                .is_some(),
            "Map 703 live PvE balance profile must load from MapTemplate_table.xml"
        );

        // Verify high-quality Chapter 9 map (31602, quality=79, iArmor=6553, iK=1533) uses
        // PveBalanceProfile::armor_constant (iK=1533) instead of PvP K=300 so high-attack
        // Boosters deal proper damage (~1838 instead of ~452).
        if let Some(geom31602) = super::super::super::geometry::BattleMap::load(&conn, 31602) {
            let mut ar9 = Arena::new(131602, geom31602, 3);
            ar9.multiplayer = false;
            let mut p9 = Info::default();
            p9.acct_id = 30000794;
            p9.name = "Khaidz".into();
            p9.tank_id = 10000071; // Joker
            p9.tank_level = 5;
            p9.human = true;
            p9.in_room = true;
            p9.extra.insert("pve_reward_version".into(), json!(3));
            p9.extra.insert("pve_requested_map_id".into(), json!(31602));
            p9.extra.insert("booster_hp".into(), json!(36458));
            p9.extra.insert("booster_attack".into(), json!(6890));
            p9.extra.insert("booster_armor".into(), json!(6653));
            p9.extra.insert("booster_penetration".into(), json!(2033));
            p9.extra.insert("booster_item_id".into(), json!(4411007));
            let sp9 = ar9.geometry.spawn(1, 0, false);
            ar9.spawn_actor(1, p9, 1, sp9);
            ar9.start_pk(0, false);
            let mut t9 = 0i64;
            for _ in 0..80 {
                t9 += 50;
                ar9.tick(t9);
            }
            let mob9 = ar9
                .actors
                .values()
                .find(|a| {
                    a.alive() && a.info.flag("pve_npc") && a.camp == 0 && !a.info.flag("pve_trap")
                })
                .map(|a| (a.id, a.hp, a.st::<PveNpcState>().pve_armor_constant))
                .expect("map 31602 wave 1 mob spawned");
            assert!(
                mob9.2 > d(1000),
                "Map 31602 NPC must use table iK (~1533), got {}",
                mob9.2
            );
            let raw = ar9.combat_stat(1, "iAttack", t9);
            let (_pkts, _) = ar9.damage(
                1,
                raw,
                t9,
                super::super::super::arena::Dmg {
                    target: Some(mob9.0),
                    basic: true,
                    ..Default::default()
                },
            );
            let dealt = mob9.1 - ar9.a(mob9.0).hp;
            assert!(
                dealt > d(1500),
                "Joker Lv5 + Booster (atk=6890, pen=2033) on map 31602 must deal >1500 damage with iK=1533, got {}",
                dealt
            );
        }

        // 1. Exterior ocean guard: wall-piercing blink aimed at ocean (1850, 200) must stay on deck.
        assert!(!ar.geometry.in_playable_region((1850.0, 200.0)));
        assert!(ar.geometry.in_playable_region((804.0, 500.0)));
        let landed = ar.blink_destination(1, (804.0, 500.0), (1850.0, 200.0));
        assert!(
            ar.geometry.in_playable_region(landed),
            "Blink must never land in exterior ocean: got {:?}",
            landed
        );

        // Advance past 3s intro so stage 1 & electric fence 2612 spawn.
        let mut t = 0i64;
        for _ in 0..80 {
            t += 50;
            ar.tick(t);
        }

        // 2. No invisible Booster auto-nuke: place player near a mob without shooting for 3s.
        let sample_mob = ar
            .actors
            .values()
            .find(|a| {
                a.alive() && a.info.flag("pve_npc") && a.camp == 0 && !a.info.flag("pve_trap")
            })
            .map(|a| (a.id, a.hp, a.position_at(t)))
            .expect("Map 703 stage 1 mob must exist");
        ar.am(1).position = (sample_mob.2 .0, sample_mob.2 .1 + 120.0);
        ar.am(1).motion = None;
        for _ in 0..60 {
            t += 50;
            ar.tick(t);
        }
        assert_eq!(
            ar.a(sample_mob.0).hp,
            sample_mob.1,
            "Booster must NOT invisibly kill nearby mobs"
        );

        // 3. Electric fence 2612 deals real damage when player crosses its beam at (760, 2820).
        let hp_before = ar.a(1).hp;
        ar.am(1).position = (760.0, 2820.0);
        ar.am(1).motion = None;
        for _ in 0..20 {
            t += 50;
            ar.tick(t);
        }
        assert!(
            ar.a(1).hp < hp_before,
            "Electric fence 2612 must damage player crossing (760, 2820); before={}, after={}",
            hp_before,
            ar.a(1).hp
        );

        // 4. Stepping onto bottom blue star pad (324, 2988) while alive disables electric fence 2612.
        ar.am(1).hp = ar.a(1).max_hp;
        ar.am(1).respawn_at = 0;
        ar.am(1).position = (324.0, 2988.0);
        ar.am(1).motion = None;
        t += 50;
        ar.tick(t);
        assert!(
            ar.modes.pve.as_ref().unwrap().laser_disabled,
            "Bottom blue pad (324, 2988) must disable electric fence 2612"
        );
        assert!(
            !ar.actors
                .values()
                .any(|a| a.alive() && a.info.int("npc_template") == 2612),
            "Electric fence 2612 actor must be removed after disabling"
        );

        // 5. Killing Boss 2610 completes Map 703 immediately even if optional crates/side mobs remain.
        // Clear wave 1 so stage 2 opens, then enter boss zone 11 (800, 700) to spawn Boss 2610.
        let w1_ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                a.alive() && a.info.flag("pve_npc") && a.camp == 0 && !a.info.flag("pve_trap")
            })
            .map(|a| a.id)
            .collect();
        for eid in w1_ids {
            ar.am(eid).damage_credit = Some((1, ar.a(1).generation));
            let _ = ar.commit_hp(eid, d(0), t, false);
        }
        for _ in 0..60 {
            t += 50;
            ar.tick(t);
        }
        ar.am(1).position = (800.0, 700.0);
        ar.am(1).motion = None;
        for _ in 0..60 {
            t += 50;
            ar.tick(t);
        }
        let boss_id = ar
            .actors
            .values()
            .find(|a| a.alive() && a.info.int("npc_template") == 2610)
            .map(|a| a.id)
            .expect("Boss 2610 must spawn in zone 11 at stage 2");
        ar.am(boss_id).damage_credit = Some((1, ar.a(1).generation));
        let _ = ar.commit_hp(boss_id, d(0), t, false);
        t += 50;
        ar.tick(t);
        assert!(
            ar.pk
                .as_ref()
                .map_or(false, |pk| pk.finished && pk.winner == 1),
            "Killing Boss 2610 must immediately complete Map 703"
        );
    }

    #[test]
    fn pve_chapter5_transport_emitters_and_indestructible_lasers() {
        use super::super::super::geometry::BattleMap;
        let db_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("bangbang_test.sqlite3");
        if !db_path.is_file() {
            return;
        }
        let db = rusqlite::Connection::open(&db_path).expect("open bangbang_test.sqlite3");
        let _ = super::super::super::data::init(&db);

        let make_arena = |map_id: i64| -> Arena {
            let map = BattleMap::load(&db, map_id).expect("battle_map");
            let spawn = map.spawn(1, 0, false);
            let mut ar = Arena::new(map_id as u32, map, 1);
            let mut info = Info::default();
            info.tank_id = 10000019;
            info.tank_level = 6;
            info.human = true;
            info.in_room = true;
            info.extra.insert("pve_reward_version".into(), json!(3));
            info.extra
                .insert("pve_requested_map_id".into(), json!(map_id));
            ar.spawn_actor(1, info, 1, spawn);
            ar.start_pk(0, false);
            ar.am(1).hp = d(20_000);
            ar.am(1).max_hp = d(20_000);
            ar
        };

        // 1. Map 503: transport emitter (point 8, tpl 520 at (900, 1764) -> right) pulls player from (1116, 1764) to (900, 1764),
        //    and decorative laser beams (5001/5002/5003) are damage_immune so shooting them cannot leave invisible walls.
        {
            let mut ar = make_arena(503);

            // Verify 5002 cyan laser beam is damage_immune (cannot be shot away).
            let laser_5002 = ar
                .actors
                .values()
                .find(|a| a.info.flag("map_object") && a.info.int("npc_template") == 5002)
                .map(|a| (a.id, a.hp))
                .expect("Map 503 must have 5002 cyan laser");
            let _ = ar.commit_hp(laser_5002.0, d(0), 100, false);
            assert_eq!(
                ar.a(laser_5002.0).hp,
                laser_5002.1,
                "5002 decorative laser beam must be immune to damage so it never leaves an invisible wall"
            );

            // Advance past 3s intro + 1s delay so wave-0 emitter 520 at (900, 1764) spawns.
            let mut t = 0i64;
            for _ in 0..90 {
                t += 50;
                ar.tick(t);
            }
            assert!(
                ar.actors
                    .values()
                    .any(|a| a.alive() && a.info.int("npc_template") == 520),
                "Map 503 wave-0 transport emitter 520 must spawn"
            );

            // Destroy the authored blocking fan crate (inst=15, tpl=5035 at (1044, 1764)) in front of the beam,
            // leaving only decorative 5002 rail (inst=140, allowed by TRANSIT_DECOR), then verify pull to (900, 1764).
            let crate_15 = (3_u32 << 26) | 15;
            assert!(ar.a(crate_15).alive());
            let _ = ar.commit_hp(crate_15, d(0), t, false);
            assert!(!ar.a(crate_15).alive());

            // Place player at red transport target (1116, 1764) in front of 520 (900, 1764) -> must pull to (900, 1764)!
            ar.am(1).position = (1116.0, 1764.0);
            ar.am(1).motion = None;
            for _ in 0..60 {
                t += 50;
                ar.tick(t);
                if ar.a(1).position == (900.0, 1764.0) {
                    break;
                }
            }
            assert_eq!(
                ar.a(1).position,
                (900.0, 1764.0),
                "Map 503 transport emitter 520 must pull player from (1116, 1764) to (900, 1764)"
            );
        }

        // 2. Map 502: transport emitter (point 68, tpl 520 at (420, 2052) -> right) pulls player from (876, 2052) to (420, 2052).
        {
            let mut ar = make_arena(502);

            let mut t = 0i64;
            for _ in 0..90 {
                t += 50;
                ar.tick(t);
            }
            ar.am(1).position = (876.0, 2052.0);
            ar.am(1).motion = None;
            for _ in 0..60 {
                t += 50;
                ar.tick(t);
                if ar.a(1).position == (420.0, 2052.0) {
                    break;
                }
            }
            assert_eq!(
                ar.a(1).position,
                (420.0, 2052.0),
                "Map 502 transport emitter 520 must pull player from (876, 2052) to (420, 2052)"
            );
        }

        // 3. Map 501: red laser 5005 (inst 258) is immune to gunfire, yet cleanly removed by Zone 17 [1968, 1128, 144, 120].
        {
            let mut ar = make_arena(501);

            let red_laser = (3_u32 << 26) | 258;
            assert!(ar.a(red_laser).alive());
            let _ = ar.commit_hp(red_laser, d(0), 100, false);
            assert!(
                ar.a(red_laser).alive(),
                "5005 red laser must NOT be destroyed by gunfire"
            );

            let mut t = 0i64;
            for _ in 0..70 {
                t += 50;
                ar.tick(t);
            }
            ar.am(1).position = (2020.0, 1188.0);
            ar.am(1).motion = None;
            t += 50;
            ar.tick(t);
            assert!(
                !ar.a(red_laser).alive(),
                "Zone 17 trigger must cleanly remove 5005 red laser"
            );
        }
    }
}
