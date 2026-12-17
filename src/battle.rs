use crate::fixtures::{GameCatalog, MapAiProfile, SkillDef, DEFAULT_MAP_ID, DEFAULT_TANK_ID};
use crate::protocol::{
    FireEvent, HpChangeEvent, KillFeedEvent, ObjectiveScoreHud, PlayerSnapshot, ServerMessage,
    SkillCastEvent, SkillCooldownHud, SKILL_SLOT_E, SKILL_SLOT_R, SKILL_SLOT_SPACE,
};
use crate::telemetry::Telemetry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::Instant;

const PROJECTILE_SPEED: f32 = 540.0;
const PROJECTILE_TTL_SECS: f32 = 1.6;
const HIT_RADIUS_SQ: f32 = 42.0 * 42.0;
const PROJECTILE_DAMAGE: i32 = 85;
const AOE_CHARGE_SECS: f32 = 0.25;
const AOE_RADIUS: f32 = 140.0;
const AOE_DAMAGE: i32 = 165;
const MULTI_PULSE_INTERVAL_SECS: f32 = 0.12;
pub const AUTO_BOT_ID: u64 = 900_001;

#[derive(Debug, Clone, Default)]
pub struct PlayerInputCommand {
    pub player_id: u64,
    pub seq: u32,
    pub move_x: f32,
    pub move_y: f32,
    pub aim_angle: f32,
    pub fire: bool,
    pub skill_slot: Option<u8>,
    pub target_id: Option<u64>,
    /// Optional world-space aim destination `(dest_x, dest_y)` from Sixcube `C503`/`C510`.
    /// When set, `aim_angle` is computed relative to the tank's current `(x, y)`.
    pub aim_dest: Option<(f32, f32)>,
    /// When true (`C503`/`C510`), firing or casting a skill does NOT overwrite current movement.
    pub preserve_move: bool,
    /// Optional finite duration for a single Sixcube `C501` 24px step.
    pub step_ttl_secs: Option<f32>,
    /// Optional authoritative 24px step destination from Sixcube `C501 (startX + dx*24, startY + dy*24)`.
    pub step_target: Option<(f32, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Slow,
    Stun,
    SpeedBoost,
    Stealth,
    Burn,
}

#[derive(Debug, Clone)]
pub struct NpcEntity {
    pub object_id: u32,
    pub template_id: u32,
    pub x: f32,
    pub y: f32,
    pub camp: u8,
    pub hp: i32,
    pub max_hp: i32,
    pub is_base: bool,
}

#[derive(Debug, Clone)]
struct StatusEffect {
    kind: StatusKind,
    remaining_secs: f32,
}

#[derive(Debug, Clone)]
struct ChargedAoePending {
    owner_id: u64,
    owner_camp: u8,
    skill_id: u32,
    target_x: f32,
    target_y: f32,
    remaining_secs: f32,
}

#[derive(Debug, Clone)]
struct MultiPulsePending {
    owner_id: u64,
    skill_id: u32,
    remaining_pulses: u8,
    next_pulse_secs: f32,
    aim_angle: f32,
}

#[derive(Debug, Clone)]
struct TankEntity {
    player_id: u64,
    tank_id: u32,
    camp: u8,
    is_bot: bool,
    waypoint_idx: usize,
    x: f32,
    y: f32,
    spawn_x: f32,
    spawn_y: f32,
    respawn_secs: f32,
    burn_tick_secs: f32,
    mp_regen_acc: f32,
    aim_angle: f32,
    aim_dest: Option<(f32, f32)>,
    hp: i32,
    max_hp: i32,
    mp: i32,
    max_mp: i32,
    speed: f32,
    shield: i32,
    skill_basic_id: u32,
    skill_passive_id: u32,
    skill_e: SkillDef,
    skill_space: SkillDef,
    skill_r: SkillDef,
    statuses: Vec<StatusEffect>,
    target_id: Option<u64>,
    last_input_seq: u32,
    move_x: f32,
    move_y: f32,
    move_step_ttl: Option<f32>,
    fire_requested: bool,
    pending_skill_slot: Option<u8>,
    /// Skill requests that arrived while one was already pending this tick (never dropped).
    queued_skills: std::collections::VecDeque<u8>,
    fire_cooldown_secs: f32,
    cooldown_e_secs: f32,
    cooldown_r_secs: f32,
    cooldown_space_secs: f32,
    /// Bot navigation: smoothed A* waypoints toward `nav_goal`.
    nav_path: Vec<(f32, f32)>,
    nav_goal: (f32, f32),
    nav_repath_ticks: u32,
}

impl TankEntity {
    fn is_stunned(&self) -> bool {
        self.statuses.iter().any(|s| s.kind == StatusKind::Stun)
    }

    fn effective_speed(&self) -> f32 {
        let mut mul = 1.0f32;
        if self.statuses.iter().any(|s| s.kind == StatusKind::Slow) {
            mul *= 0.55;
        }
        if self
            .statuses
            .iter()
            .any(|s| s.kind == StatusKind::SpeedBoost)
        {
            mul *= 1.25;
        }
        self.speed * mul
    }

    fn add_status(&mut self, kind: StatusKind, duration_secs: f32) {
        if let Some(existing) = self.statuses.iter_mut().find(|s| s.kind == kind) {
            existing.remaining_secs = existing.remaining_secs.max(duration_secs);
        } else {
            self.statuses.push(StatusEffect {
                kind,
                remaining_secs: duration_secs,
            });
        }
    }

    fn cleanse_negative_statuses(&mut self) {
        self.statuses
            .retain(|s| !matches!(s.kind, StatusKind::Slow | StatusKind::Stun));
    }
}

#[derive(Debug, Clone)]
struct Projectile {
    bullet_id: u32,
    owner_id: u64,
    owner_camp: u8,
    skill_id: u32,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    ttl_secs: f32,
    damage: i32,
}

/// Pure deterministic battle simulation stepped at fixed `dt_secs` (e.g., 1/50s = 20ms).
#[derive(Debug)]
pub struct BattleSimulation {
    pub room_id: u64,
    pub map_profile: MapAiProfile,
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub movement_walls: Vec<(f32, f32, f32, f32)>,
    pub bullet_walls: Vec<(f32, f32, f32, f32)>,
    pub npcs: Vec<NpcEntity>,
    pub winner_camp: Option<u8>,
    pub tick: u64,
    next_bullet_id: u32,
    tanks: HashMap<u64, TankEntity>,
    projectiles: Vec<Projectile>,
    charged_aoes: Vec<ChargedAoePending>,
    multi_pulses: Vec<MultiPulsePending>,
    objective_scores: ObjectiveScoreHud,
    nav: Option<crate::nav::NavGrid>,
    /// Match clock / settlement (`server/pk_rules.py`).
    pub elapsed_secs: f32,
    pub finished: bool,
    stats: HashMap<u64, [i32; 21]>,
    result: Option<crate::protocol::BattleResult>,
}

impl BattleSimulation {
    pub fn new(room_id: u64, player_ids: &[u64]) -> Self {
        Self::new_with_options(
            room_id,
            DEFAULT_MAP_ID,
            player_ids,
            &HashSet::new(),
            &HashMap::new(),
            &GameCatalog::shared(),
        )
    }

    pub fn new_with_options(
        room_id: u64,
        map_id: u32,
        player_ids: &[u64],
        bot_ids: &HashSet<u64>,
        selected_tanks: &HashMap<u64, u32>,
        catalog: &GameCatalog,
    ) -> Self {
        let map_profile = MapAiProfile::for_map(map_id);
        let mut all_ids: Vec<(u64, bool)> = player_ids
            .iter()
            .map(|&pid| (pid, bot_ids.contains(&pid)))
            .collect();

        // If only 1 player is in the room (e.g. solo preview test), spawn an enemy AI bot on camp 2
        if all_ids.len() == 1 && !all_ids[0].1 {
            all_ids.push((AUTO_BOT_ID, true));
        }

        let mut tanks = HashMap::with_capacity(all_ids.len());
        for (idx, (pid, is_bot)) in all_ids.iter().copied().enumerate() {
            let angle = (idx as f32) * std::f32::consts::TAU / (all_ids.len().max(1) as f32);
            let camp = if idx % 2 == 0 { 1 } else { 2 };
            let tank_id = selected_tanks.get(&pid).copied().unwrap_or(DEFAULT_TANK_ID);
            let def = catalog.tank_or_default(tank_id);
            tanks.insert(
                pid,
                TankEntity {
                    player_id: pid,
                    tank_id: def.tank_id,
                    camp,
                    is_bot,
                    waypoint_idx: 0,
                    x: angle.cos() * 150.0,
                    y: angle.sin() * 150.0,
                    spawn_x: angle.cos() * 150.0,
                    spawn_y: angle.sin() * 150.0,
                    respawn_secs: 0.0,
                    burn_tick_secs: 0.0,
                    mp_regen_acc: 0.0,
                    aim_angle: angle + std::f32::consts::PI,
                    aim_dest: None,
                    hp: def.max_hp,
                    max_hp: def.max_hp,
                    mp: def.max_mp,
                    max_mp: def.max_mp,
                    speed: def.speed,
                    shield: def.default_shield,
                    skill_basic_id: def.skill_basic_id,
                    skill_passive_id: def.skill_passive_id,
                    skill_e: def.skill_e.clone(),
                    skill_space: def.skill_space.clone(),
                    skill_r: def.skill_r.clone(),
                    statuses: Vec::new(),
                    target_id: None,
                    last_input_seq: 0,
                    move_x: 0.0,
                    move_y: 0.0,
                    move_step_ttl: None,
                    fire_requested: false,
                    pending_skill_slot: None,
                    queued_skills: std::collections::VecDeque::new(),
                    fire_cooldown_secs: 0.0,
                    cooldown_e_secs: 0.0,
                    cooldown_r_secs: 0.0,
                    cooldown_space_secs: 0.0,
                    nav_path: Vec::new(),
                    nav_goal: (0.0, 0.0),
                    nav_repath_ticks: 0,
                },
            );
        }

        let arena_half = map_profile.arena_half_size;
        Self {
            room_id,
            map_profile,
            min_x: -arena_half,
            min_y: -arena_half,
            max_x: arena_half,
            max_y: arena_half,
            movement_walls: Vec::new(),
            bullet_walls: Vec::new(),
            npcs: Vec::new(),
            winner_camp: None,
            tick: 0,
            next_bullet_id: 1,
            tanks,
            projectiles: Vec::new(),
            charged_aoes: Vec::new(),
            multi_pulses: Vec::new(),
            objective_scores: ObjectiveScoreHud { camp1: 0, camp2: 0 },
            nav: None,
            elapsed_secs: 0.0,
            finished: false,
            stats: HashMap::new(),
            result: None,
        }
    }

    /// Creates a battle simulation positioned on real map pixel coordinates (`MapGeometry`)
    /// with explicit `(player_id, camp, tank_id, is_bot)` participants.
    pub fn new_with_map_geometry(
        room_id: u64,
        map_id: u32,
        participants: &[(u64, u8, u32, bool)],
        geom: &crate::db::MapGeometry,
        catalog: &GameCatalog,
    ) -> Self {
        let map_profile = MapAiProfile::for_map(map_id);
        let mut list = participants.to_vec();
        if list.len() == 1 && !list[0].3 {
            let enemy_camp = if list[0].1 == 1 { 2 } else { 1 };
            list.push((AUTO_BOT_ID, enemy_camp, DEFAULT_TANK_ID, true));
        }

        let mut tanks = HashMap::with_capacity(list.len());
        let mut c1_idx = 0usize;
        let mut c2_idx = 0usize;
        for &(pid, camp, tank_id, is_bot) in &list {
            let (sx, sy) = if camp == 1 {
                let p = geom.spawns_camp1[c1_idx % geom.spawns_camp1.len().max(1)];
                c1_idx += 1;
                p
            } else {
                let p = geom.spawns_camp2[c2_idx % geom.spawns_camp2.len().max(1)];
                c2_idx += 1;
                p
            };
            let def = catalog.tank_or_default(tank_id);
            let aim = if camp == 1 { 0.0 } else { std::f32::consts::PI };
            tanks.insert(
                pid,
                TankEntity {
                    player_id: pid,
                    tank_id: def.tank_id,
                    camp,
                    is_bot,
                    waypoint_idx: 0,
                    x: sx.clamp(geom.min_x, geom.max_x),
                    y: sy.clamp(geom.min_y, geom.max_y),
                    spawn_x: sx.clamp(geom.min_x, geom.max_x),
                    spawn_y: sy.clamp(geom.min_y, geom.max_y),
                    respawn_secs: 0.0,
                    burn_tick_secs: 0.0,
                    mp_regen_acc: 0.0,
                    aim_angle: aim,
                    aim_dest: None,
                    hp: def.max_hp,
                    max_hp: def.max_hp,
                    mp: def.max_mp,
                    max_mp: def.max_mp,
                    speed: def.speed,
                    shield: def.default_shield,
                    skill_basic_id: def.skill_basic_id,
                    skill_passive_id: def.skill_passive_id,
                    skill_e: def.skill_e.clone(),
                    skill_space: def.skill_space.clone(),
                    skill_r: def.skill_r.clone(),
                    statuses: Vec::new(),
                    target_id: None,
                    last_input_seq: 0,
                    move_x: 0.0,
                    move_y: 0.0,
                    move_step_ttl: None,
                    fire_requested: false,
                    pending_skill_slot: None,
                    queued_skills: std::collections::VecDeque::new(),
                    fire_cooldown_secs: 0.0,
                    cooldown_e_secs: 0.0,
                    cooldown_r_secs: 0.0,
                    cooldown_space_secs: 0.0,
                    nav_path: Vec::new(),
                    nav_goal: (0.0, 0.0),
                    nav_repath_ticks: 0,
                },
            );
        }

        Self {
            room_id,
            map_profile,
            min_x: geom.min_x,
            min_y: geom.min_y,
            max_x: geom.max_x,
            max_y: geom.max_y,
            movement_walls: geom.movement_walls.clone(),
            bullet_walls: geom.bullet_walls.clone(),
            npcs: geom
                .npcs
                .iter()
                .map(|n| NpcEntity {
                    object_id: n.object_id,
                    template_id: n.template_id,
                    x: n.x,
                    y: n.y,
                    camp: n.camp,
                    hp: n.max_hp,
                    max_hp: n.max_hp,
                    is_base: n.is_base,
                })
                .collect(),
            winner_camp: None,
            tick: 0,
            next_bullet_id: 1,
            tanks,
            projectiles: Vec::new(),
            charged_aoes: Vec::new(),
            multi_pulses: Vec::new(),
            objective_scores: ObjectiveScoreHud { camp1: 0, camp2: 0 },
            nav: None,
            elapsed_secs: 0.0,
            finished: false,
            stats: HashMap::new(),
            result: None,
        }
    }

    pub fn apply_input(&mut self, cmd: PlayerInputCommand) {
        let (min_x, min_y, max_x, max_y) = (self.min_x, self.min_y, self.max_x, self.max_y);
        let walls = &self.movement_walls;
        let point_inside_wall = |px: f32, py: f32| -> bool {
            walls
                .iter()
                .any(|&(l, t, r, b)| px > l && px < r && py > t && py < b)
        };
        if let Some(tank) = self.tanks.get_mut(&cmd.player_id) {
            if cmd.seq == 0 || cmd.seq >= tank.last_input_seq {
                if cmd.seq > 0 {
                    tank.last_input_seq = cmd.seq;
                }
                if !cmd.preserve_move {
                    if let Some((tx, ty)) = cmd.step_target {
                        let cx = tx.clamp(min_x, max_x);
                        let cy = ty.clamp(min_y, max_y);
                        // Keep server tank position synced to Sixcube C501 24px steps
                        if !tank.is_stunned() {
                            if !point_inside_wall(cx, cy) {
                                tank.x = cx;
                                tank.y = cy;
                            } else {
                                if !point_inside_wall(cx, tank.y) {
                                    tank.x = cx;
                                }
                                if !point_inside_wall(tank.x, cy) {
                                    tank.y = cy;
                                }
                            }
                        }
                        tank.move_x = 0.0;
                        tank.move_y = 0.0;
                        tank.move_step_ttl = None;
                    } else {
                        tank.move_x = cmd.move_x.clamp(-1.0, 1.0);
                        tank.move_y = cmd.move_y.clamp(-1.0, 1.0);
                        tank.move_step_ttl = cmd.step_ttl_secs;
                    }
                }
                if let Some((dx, dy)) = cmd.aim_dest {
                    tank.aim_dest = Some((dx, dy));
                    let rx = dx - tank.x;
                    let ry = dy - tank.y;
                    if rx.abs() > 0.01 || ry.abs() > 0.01 {
                        tank.aim_angle = ry.atan2(rx);
                    }
                } else if (!cmd.preserve_move && !tank.fire_requested && tank.pending_skill_slot.is_none())
                    || cmd.fire
                    || cmd.skill_slot.is_some()
                {
                    tank.aim_angle = cmd.aim_angle;
                }
                if cmd.target_id.is_some() {
                    tank.target_id = cmd.target_id;
                }
                if cmd.fire {
                    tank.fire_requested = true;
                }
                if let Some(slot) = cmd.skill_slot {
                    if tank.pending_skill_slot.is_some() {
                        if tank.queued_skills.len() < 8 {
                            tank.queued_skills.push_back(slot);
                        }
                    } else {
                        tank.pending_skill_slot = Some(slot);
                    }
                }
            }
        }
    }

    pub fn remove_player(&mut self, player_id: u64) {
        self.tanks.remove(&player_id);
    }

    pub fn player_count(&self) -> usize {
        self.tanks.len()
    }

    pub fn has_status(&self, player_id: u64, kind: StatusKind) -> bool {
        self.tanks
            .get(&player_id)
            .map(|t| t.statuses.iter().any(|s| s.kind == kind))
            .unwrap_or(false)
    }

    fn alloc_bullet_id(&mut self) -> u32 {
        let id = self.next_bullet_id;
        self.next_bullet_id = self.next_bullet_id.wrapping_add(1).max(1);
        id
    }

    fn update_bot_ai(&mut self) {
        let snapshot: Vec<(u64, u8, f32, f32, i32, bool)> = self
            .tanks
            .values()
            .map(|t| {
                let stealthed = t.statuses.iter().any(|s| s.kind == StatusKind::Stealth);
                (t.player_id, t.camp, t.x, t.y, t.hp, stealthed)
            })
            .collect();

        let engage_range = self.map_profile.engage_range;
        let preferred_dist = self.map_profile.preferred_distance;
        let waypoints = &self.map_profile.objective_waypoints;

        if self.nav.is_none() {
            self.nav = Some(crate::nav::NavGrid::build(
                &self.movement_walls,
                self.min_x,
                self.min_y,
                self.max_x,
                self.max_y,
            ));
        }
        let nav = self.nav.as_ref().expect("nav grid built");

        for tank in self.tanks.values_mut() {
            if !tank.is_bot || tank.hp <= 0 || tank.is_stunned() {
                continue;
            }

            // Find nearest alive, non-stealthed enemy
            let nearest = snapshot
                .iter()
                .filter(|&&(oid, camp, _, _, hp, stealthed)| {
                    oid != tank.player_id && camp != tank.camp && hp > 0 && !stealthed
                })
                .map(|&(oid, _, ex, ey, _, _)| {
                    let dx = ex - tank.x;
                    let dy = ey - tank.y;
                    (oid, ex, ey, (dx * dx + dy * dy).sqrt())
                })
                .min_by(|a, b| a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal));

            if let Some((enemy_id, ex, ey, dist)) = nearest {
                tank.target_id = Some(enemy_id);
                let dx = ex - tank.x;
                let dy = ey - tank.y;
                tank.aim_angle = dy.atan2(dx);

                let direct = nav.line_walkable(tank.x, tank.y, ex, ey);
                if !direct && dist > preferred_dist * 0.5 {
                    // Route around terrain (bot_pro_navigation.py parity)
                    if let Some((mx, my)) = steer_along_path(nav, tank, ex, ey) {
                        tank.move_x = mx;
                        tank.move_y = my;
                    }
                } else if dist > preferred_dist + 25.0 {
                    // Advance toward enemy
                    tank.nav_path.clear();
                    tank.move_x = dx / dist.max(1.0);
                    tank.move_y = dy / dist.max(1.0);
                } else if dist < preferred_dist - 35.0 {
                    // Kite / back off
                    tank.move_x = -dx / dist.max(1.0);
                    tank.move_y = -dy / dist.max(1.0);
                } else {
                    // Tactical strafe perpendicular to enemy
                    tank.move_x = -dy / dist.max(1.0);
                    tank.move_y = dx / dist.max(1.0);
                }

                if dist <= engage_range && (direct || dist <= preferred_dist) {
                    tank.fire_requested = true;
                    if tank.hp < tank.max_hp / 2 && tank.cooldown_r_secs <= 0.0 {
                        tank.pending_skill_slot = Some(SKILL_SLOT_R);
                    } else if tank.cooldown_e_secs <= 0.0 {
                        tank.pending_skill_slot = Some(SKILL_SLOT_E);
                    } else if dist <= AOE_RADIUS * 1.6 && tank.cooldown_space_secs <= 0.0 {
                        tank.pending_skill_slot = Some(SKILL_SLOT_SPACE);
                    }
                }
            } else if !waypoints.is_empty() {
                // Patrol map objective waypoints
                let (wx, wy) = waypoints[tank.waypoint_idx % waypoints.len()];
                let dx = wx - tank.x;
                let dy = wy - tank.y;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < 40.0 {
                    tank.waypoint_idx = (tank.waypoint_idx + 1) % waypoints.len();
                    tank.nav_path.clear();
                } else if let Some((mx, my)) = steer_along_path(nav, tank, wx, wy) {
                    tank.move_x = mx;
                    tank.move_y = my;
                    tank.aim_angle = my.atan2(mx);
                }
            }
        }
    }

    pub fn step(&mut self, dt_secs: f32) -> ServerMessage {
        self.tick += 1;
        let kill_pts = pk_kill_points(self.map_profile.map_id);
        let (min_x, min_y, max_x, max_y) = (self.min_x, self.min_y, self.max_x, self.max_y);
        let mut fires_emitted: Vec<FireEvent> = Vec::new();
        let mut skills_emitted: Vec<SkillCastEvent> = Vec::new();
        let mut blown_bullets: Vec<u32> = Vec::new();
        let mut expired_bullets: Vec<u32> = Vec::new();
        let mut hp_changes: Vec<HpChangeEvent> = Vec::new();
        let mut kills: Vec<KillFeedEvent> = Vec::new();

        // 0. Run map-aware bot AI decisions
        self.update_bot_ai();

        // 1. Tick statuses, movement, cooldowns, & cast skills / basic fire
        let mut new_projectiles: Vec<(u64, u8, f32, f32, f32, f32, i32, u32)> = Vec::new();
        let mut new_aoes: Vec<ChargedAoePending> = Vec::new();
        let mut new_pulses: Vec<MultiPulsePending> = Vec::new();

        for tank in self.tanks.values_mut() {
            if tank.hp <= 0 {
                if tank.respawn_secs > 0.0 {
                    tank.respawn_secs -= dt_secs;
                    if tank.respawn_secs <= 0.0 {
                        tank.hp = tank.max_hp;
                        tank.mp = tank.max_mp;
                        tank.x = tank.spawn_x;
                        tank.y = tank.spawn_y;
                        tank.statuses.clear();
                    }
                }
                continue;
            }

            // Decay active status effects & apply periodic Burn DoT
            let is_burning = tank.statuses.iter().any(|s| s.kind == StatusKind::Burn);
            if is_burning {
                tank.burn_tick_secs += dt_secs;
                if tank.burn_tick_secs >= 0.5 {
                    tank.burn_tick_secs -= 0.5;
                    tank.hp = (tank.hp - 25).max(0);
                    if tank.hp == 0 {
                        tank.respawn_secs = 5.0;
                        continue;
                    }
                }
            } else {
                tank.burn_tick_secs = 0.0;
            }
            for s in &mut tank.statuses {
                s.remaining_secs -= dt_secs;
            }
            tank.statuses.retain(|s| s.remaining_secs > 0.0);

            // Passive MP regeneration (+10 MP/sec)
            if tank.mp < tank.max_mp {
                tank.mp_regen_acc += 10.0 * dt_secs;
                if tank.mp_regen_acc >= 1.0 {
                    let gain = tank.mp_regen_acc.floor() as i32;
                    tank.mp_regen_acc -= gain as f32;
                    tank.mp = (tank.mp + gain).min(tank.max_mp);
                }
            } else {
                tank.mp_regen_acc = 0.0;
            }

            // Movement (blocked while stunned; slides cleanly against real map `movement_walls`)
            if !tank.is_stunned() {
                let len = (tank.move_x * tank.move_x + tank.move_y * tank.move_y).sqrt();
                let (nx, ny) = if len > 1.0 {
                    (tank.move_x / len, tank.move_y / len)
                } else {
                    (tank.move_x, tank.move_y)
                };
                let spd = tank.effective_speed();
                let cand_x = (tank.x + nx * spd * dt_secs).clamp(min_x, max_x);
                let cand_y = (tank.y + ny * spd * dt_secs).clamp(min_y, max_y);
                let hits_wall = |px: f32, py: f32| -> bool {
                    const HALF: f32 = 20.0;
                    self.movement_walls
                        .iter()
                        .any(|&(l, t, r, b)| px + HALF > l && px - HALF < r && py + HALF > t && py - HALF < b)
                };
                if !hits_wall(cand_x, tank.y) {
                    tank.x = cand_x;
                }
                if !hits_wall(tank.x, cand_y) {
                    tank.y = cand_y;
                }
                if let Some(rem) = tank.move_step_ttl.as_mut() {
                    *rem -= dt_secs;
                    if *rem <= 0.0 {
                        tank.move_x = 0.0;
                        tank.move_y = 0.0;
                        tank.move_step_ttl = None;
                    }
                }
            }

            tank.fire_cooldown_secs = (tank.fire_cooldown_secs - dt_secs).max(0.0);
            tank.cooldown_e_secs = (tank.cooldown_e_secs - dt_secs).max(0.0);
            tank.cooldown_r_secs = (tank.cooldown_r_secs - dt_secs).max(0.0);
            tank.cooldown_space_secs = (tank.cooldown_space_secs - dt_secs).max(0.0);

            if tank.pending_skill_slot.is_none() {
                tank.pending_skill_slot = tank.queued_skills.pop_front();
            }
            if let Some(slot) = tank.pending_skill_slot.take() {
                let kit = crate::tank_skills::kit_for_tank(tank.tank_id);
                let (orig_x, orig_y, orig_aim, orig_dest) =
                    (tank.x, tank.y, tank.aim_angle, tank.aim_dest);
                let aim_point = |default_dist: f32, max_range: f32| -> (f32, f32) {
                    if let Some((ax, ay)) = orig_dest {
                        let dx = ax - orig_x;
                        let dy = ay - orig_y;
                        let dist = (dx * dx + dy * dy).sqrt();
                        if dist > 1.0 {
                            let clamped = dist.min(max_range);
                            return (
                                (orig_x + (dx / dist) * clamped).clamp(min_x, max_x),
                                (orig_y + (dy / dist) * clamped).clamp(min_y, max_y),
                            );
                        }
                    }
                    (
                        (orig_x + orig_aim.cos() * default_dist).clamp(min_x, max_x),
                        (orig_y + orig_aim.sin() * default_dist).clamp(min_y, max_y),
                    )
                };
                match slot {
                    // E (slot 1): Specialized tank skill E from 93-tank `tank_skills` registry
                    SKILL_SLOT_E
                        if !tank.is_stunned()
                            && tank.cooldown_e_secs <= 0.0 =>
                    {
                        let mp_cost = if tank.skill_e.mp_cost > 0 {
                            tank.skill_e.mp_cost
                        } else {
                            25.min(tank.max_mp)
                        };
                        if tank.mp >= mp_cost {
                            tank.mp = (tank.mp - mp_cost).max(0);
                            tank.cooldown_e_secs = (tank.skill_e.cooldown_ms as f32) / 1000.0;
                            let (dest_x, dest_y) = match kit.slot_e {
                                crate::tank_skills::SkillKind::DashStrike { dash_dist, dmg_mult, .. } => {
                                    let (nx, ny) = aim_point(dash_dist, dash_dist);
                                    tank.x = nx;
                                    tank.y = ny;
                                    let dmg = ((PROJECTILE_DAMAGE as f32) * dmg_mult).round() as i32;
                                    new_projectiles.push((
                                        tank.player_id, tank.camp, tank.x, tank.y,
                                        tank.aim_angle.cos() * PROJECTILE_SPEED * 1.3,
                                        tank.aim_angle.sin() * PROJECTILE_SPEED * 1.3,
                                        dmg, tank.skill_e.skill_id,
                                    ));
                                    (nx, ny)
                                }
                                crate::tank_skills::SkillKind::HealAndShieldAura { heal_pct, shield_amt, speed_ms, cleanse } => {
                                    let heal = ((tank.max_hp as f32) * heal_pct).round() as i32;
                                    tank.hp = (tank.hp + heal).min(tank.max_hp);
                                    tank.shield = (tank.shield + shield_amt).min(600);
                                    if cleanse { tank.cleanse_negative_statuses(); }
                                    tank.add_status(StatusKind::SpeedBoost, (speed_ms as f32) / 1000.0);
                                    if heal > 0 {
                                        hp_changes.push(HpChangeEvent {
                                            object_id: tank.player_id as u32,
                                            delta: heal,
                                            fury: 0,
                                            caster_id: tank.player_id as u32,
                                        });
                                    }
                                    (tank.x, tank.y)
                                }
                                crate::tank_skills::SkillKind::SniperPierceShot { range, dmg_mult, crit_mult } => {
                                    let dmg = ((PROJECTILE_DAMAGE as f32) * dmg_mult * crit_mult).round() as i32;
                                    new_projectiles.push((
                                        tank.player_id, tank.camp, tank.x, tank.y,
                                        tank.aim_angle.cos() * PROJECTILE_SPEED * 1.6,
                                        tank.aim_angle.sin() * PROJECTILE_SPEED * 1.6,
                                        dmg, tank.skill_e.skill_id,
                                    ));
                                    aim_point(range, range)
                                }
                                crate::tank_skills::SkillKind::TimeCloneStealth { dash_dist, speed_ms, shield_amt, .. } => {
                                    let (nx, ny) = aim_point(dash_dist, dash_dist);
                                    tank.x = nx;
                                    tank.y = ny;
                                    tank.shield = (tank.shield + shield_amt).min(600);
                                    tank.add_status(StatusKind::SpeedBoost, (speed_ms as f32) / 1000.0);
                                    tank.add_status(StatusKind::Stealth, 3.0);
                                    new_projectiles.push((
                                        tank.player_id, tank.camp, tank.x, tank.y,
                                        tank.aim_angle.cos() * PROJECTILE_SPEED * 1.25,
                                        tank.aim_angle.sin() * PROJECTILE_SPEED * 1.25,
                                        PROJECTILE_DAMAGE + 40, tank.skill_e.skill_id,
                                    ));
                                    (nx, ny)
                                }
                                _ => {
                                    let (tx, ty) = aim_point(240.0, 420.0);
                                    let vx = tank.aim_angle.cos() * PROJECTILE_SPEED * 1.2;
                                    let vy = tank.aim_angle.sin() * PROJECTILE_SPEED * 1.2;
                                    new_projectiles.push((
                                        tank.player_id,
                                        tank.camp,
                                        tank.x,
                                        tank.y,
                                        vx,
                                        vy,
                                        (PROJECTILE_DAMAGE as f32 * 1.4).round() as i32,
                                        tank.skill_e.skill_id,
                                    ));
                                    new_pulses.push(MultiPulsePending {
                                        owner_id: tank.player_id,
                                        skill_id: tank.skill_e.skill_id,
                                        remaining_pulses: 2,
                                        next_pulse_secs: MULTI_PULSE_INTERVAL_SECS,
                                        aim_angle: tank.aim_angle,
                                    });
                                    (tx, ty)
                                }
                            };
                            skills_emitted.push(SkillCastEvent {
                                caster_id: tank.player_id,
                                target_id: tank.target_id.unwrap_or(0),
                                skill_id: tank.skill_e.skill_id,
                                start_x: tank.x,
                                start_y: tank.y,
                                dest_x,
                                dest_y,
                            });
                        }
                    }
                    // Space (slot 2): High-impact aimed projectile + Charged AoE explosion at aimed destination
                    SKILL_SLOT_SPACE
                        if !tank.is_stunned()
                            && tank.cooldown_space_secs <= 0.0 =>
                    {
                        let mp_cost = if tank.skill_space.mp_cost > 0 {
                            tank.skill_space.mp_cost
                        } else {
                            40.min(tank.max_mp)
                        };
                        if tank.mp >= mp_cost {
                            tank.mp = (tank.mp - mp_cost).max(0);
                            tank.cooldown_space_secs = (tank.skill_space.cooldown_ms as f32) / 1000.0;
                            let (tx, ty) = aim_point(220.0, 420.0);
                            new_projectiles.push((
                                tank.player_id,
                                tank.camp,
                                tank.x,
                                tank.y,
                                tank.aim_angle.cos() * PROJECTILE_SPEED * 1.35,
                                tank.aim_angle.sin() * PROJECTILE_SPEED * 1.35,
                                (PROJECTILE_DAMAGE as f32 * 1.6).round() as i32,
                                tank.skill_space.skill_id,
                            ));
                            new_aoes.push(ChargedAoePending {
                                owner_id: tank.player_id,
                                owner_camp: tank.camp,
                                skill_id: tank.skill_space.skill_id,
                                target_x: tx,
                                target_y: ty,
                                remaining_secs: AOE_CHARGE_SECS,
                            });
                            skills_emitted.push(SkillCastEvent {
                                caster_id: tank.player_id,
                                target_id: tank.target_id.unwrap_or(0),
                                skill_id: tank.skill_space.skill_id,
                                start_x: tank.x,
                                start_y: tank.y,
                                dest_x: tx,
                                dest_y: ty,
                            });
                        }
                    }
                    // R (slot 10): Shield + Cleanse + SpeedBoost + aimed energy burst projectile (usable even while stunned)
                    SKILL_SLOT_R if tank.cooldown_r_secs <= 0.0 => {
                        let mp_cost = if tank.skill_r.mp_cost > 0 {
                            tank.skill_r.mp_cost
                        } else {
                            20.min(tank.max_mp)
                        };
                        if tank.mp >= mp_cost {
                            tank.mp = (tank.mp - mp_cost).max(0);
                            tank.cooldown_r_secs = (tank.skill_r.cooldown_ms as f32) / 1000.0;
                            tank.shield = (tank.shield + 150).min(500);
                            tank.cleanse_negative_statuses();
                            tank.add_status(StatusKind::SpeedBoost, 3.0);
                            let (tx, ty) = aim_point(260.0, 450.0);
                            new_projectiles.push((
                                tank.player_id,
                                tank.camp,
                                tank.x,
                                tank.y,
                                tank.aim_angle.cos() * PROJECTILE_SPEED * 1.4,
                                tank.aim_angle.sin() * PROJECTILE_SPEED * 1.4,
                                (PROJECTILE_DAMAGE as f32 * 1.5).round() as i32,
                                tank.skill_r.skill_id,
                            ));
                            skills_emitted.push(SkillCastEvent {
                                caster_id: tank.player_id,
                                target_id: tank.target_id.unwrap_or(tank.player_id),
                                skill_id: tank.skill_r.skill_id,
                                start_x: tank.x,
                                start_y: tank.y,
                                dest_x: tx,
                                dest_y: ty,
                            });
                        }
                    }
                    // Q (slot 4): Guild skill burst (shield + brief speed)
                    4 if tank.cooldown_r_secs <= 0.0 => {
                        tank.shield = (tank.shield + 100).min(600);
                        tank.add_status(StatusKind::SpeedBoost, 2.0);
                        skills_emitted.push(SkillCastEvent {
                            caster_id: tank.player_id,
                            target_id: tank.player_id,
                            skill_id: 4,
                            start_x: tank.x,
                            start_y: tank.y,
                            dest_x: tank.x,
                            dest_y: tank.y,
                        });
                    }
                    _ => {}
                }
            }

            if tank.fire_requested && !tank.is_stunned() && tank.fire_cooldown_secs <= 0.0 {
                tank.fire_requested = false;
                tank.fire_cooldown_secs = 0.25;
                let vx = tank.aim_angle.cos() * PROJECTILE_SPEED;
                let vy = tank.aim_angle.sin() * PROJECTILE_SPEED;
                new_projectiles.push((
                    tank.player_id,
                    tank.camp,
                    tank.x,
                    tank.y,
                    vx,
                    vy,
                    PROJECTILE_DAMAGE,
                    tank.skill_basic_id,
                ));
            }
        }

        // 2. Process pending multi-pulse follow-up shots
        let mut active_pulses = Vec::with_capacity(self.multi_pulses.len() + new_pulses.len());
        for mut pulse in self.multi_pulses.drain(..).chain(new_pulses) {
            pulse.next_pulse_secs -= dt_secs;
            if pulse.next_pulse_secs <= 0.0 && pulse.remaining_pulses > 0 {
                if let Some(caster) = self.tanks.get(&pulse.owner_id) {
                    if caster.hp > 0 {
                        let spread = if pulse.remaining_pulses % 2 == 0 { 0.08 } else { -0.08 };
                        let ang = pulse.aim_angle + spread;
                        new_projectiles.push((
                            caster.player_id,
                            caster.camp,
                            caster.x,
                            caster.y,
                            ang.cos() * PROJECTILE_SPEED * 1.2,
                            ang.sin() * PROJECTILE_SPEED * 1.2,
                            PROJECTILE_DAMAGE * 2,
                            pulse.skill_id,
                        ));
                    }
                }
                pulse.remaining_pulses -= 1;
                pulse.next_pulse_secs = MULTI_PULSE_INTERVAL_SECS;
            }
            if pulse.remaining_pulses > 0 {
                active_pulses.push(pulse);
            }
        }
        self.multi_pulses = active_pulses;

        // Allocate bullet IDs & emit FireEvents
        for (owner_id, owner_camp, x, y, vx, vy, damage, template_id) in new_projectiles {
            let bullet_id = self.alloc_bullet_id();
            fires_emitted.push(FireEvent {
                bullet_id,
                owner_id,
                start_x: x,
                start_y: y,
                dest_x: x + vx * 0.5,
                dest_y: y + vy * 0.5,
                speed: (vx * vx + vy * vy).sqrt().round() as i16,
                template_id,
            });
            self.projectiles.push(Projectile {
                bullet_id,
                owner_id,
                owner_camp,
                skill_id: template_id,
                x,
                y,
                vx,
                vy,
                ttl_secs: PROJECTILE_TTL_SECS,
                damage,
            });
        }

        // 3. Process charged AoE detonations
        let mut active_aoes = Vec::with_capacity(self.charged_aoes.len() + new_aoes.len());
        let aoe_radius_sq = AOE_RADIUS * AOE_RADIUS;
        for mut aoe in self.charged_aoes.drain(..).chain(new_aoes) {
            aoe.remaining_secs -= dt_secs;
            if aoe.remaining_secs <= 0.0 {
                let mut killed_camps = Vec::new();
                for tank in self.tanks.values_mut() {
                    if tank.player_id == aoe.owner_id
                        || tank.camp == aoe.owner_camp
                        || tank.hp <= 0
                    {
                        continue;
                    }
                    let dx = tank.x - aoe.target_x;
                    let dy = tank.y - aoe.target_y;
                    if dx * dx + dy * dy <= aoe_radius_sq {
                        let mut dmg = AOE_DAMAGE;
                        if tank.shield > 0 {
                            let absorbed = tank.shield.min(dmg);
                            tank.shield -= absorbed;
                            dmg -= absorbed;
                        }
                        if dmg > 0 {
                            tank.hp = (tank.hp - dmg).max(0);
                            hp_changes.push(HpChangeEvent {
                                object_id: tank.player_id as u32,
                                delta: -dmg,
                                fury: 0,
                                caster_id: aoe.owner_id as u32,
                            });
                            if tank.hp == 0 {
                                tank.respawn_secs = 5.0;
                                killed_camps.push(tank.camp);
                                kills.push(KillFeedEvent {
                                    killer_id: aoe.owner_id as u32,
                                    victim_id: tank.player_id as u32,
                                    skill_id: aoe.skill_id,
                                    x: tank.x.round() as i16,
                                    y: tank.y.round() as i16,
                                });
                            }
                        }
                        tank.add_status(StatusKind::Slow, 1.5);
                    }
                }
                for camp in killed_camps {
                    if camp == 1 {
                        self.objective_scores.camp2 += kill_pts;
                    } else {
                        self.objective_scores.camp1 += kill_pts;
                    }
                }
                skills_emitted.push(SkillCastEvent {
                    caster_id: aoe.owner_id,
                    target_id: 0,
                    skill_id: aoe.skill_id,
                    start_x: aoe.target_x,
                    start_y: aoe.target_y,
                    dest_x: aoe.target_x,
                    dest_y: aoe.target_y,
                });
            } else {
                active_aoes.push(aoe);
            }
        }
        self.charged_aoes = active_aoes;

        // 4. Advance projectiles & resolve hits
        let mut remaining_projectiles = Vec::with_capacity(self.projectiles.len());
        for mut proj in self.projectiles.drain(..) {
            let _ = proj.bullet_id;
            proj.x += proj.vx * dt_secs;
            proj.y += proj.vy * dt_secs;
            proj.ttl_secs -= dt_secs;

            let hit_wall = self
                .bullet_walls
                .iter()
                .any(|&(l, t, r, b)| proj.x >= l && proj.x <= r && proj.y >= t && proj.y <= b);
            if hit_wall {
                blown_bullets.push(proj.bullet_id);
                continue;
            }
            if proj.ttl_secs <= 0.0
                || proj.x < min_x
                || proj.x > max_x
                || proj.y < min_y
                || proj.y > max_y
            {
                expired_bullets.push(proj.bullet_id);
                continue;
            }

            let mut hit = false;
            let mut killed_camp = None;
            for tank in self.tanks.values_mut() {
                if tank.player_id == proj.owner_id || tank.camp == proj.owner_camp || tank.hp <= 0 {
                    continue;
                }
                let dx = tank.x - proj.x;
                let dy = tank.y - proj.y;
                if dx * dx + dy * dy <= HIT_RADIUS_SQ {
                    let mut dmg = proj.damage;
                    if tank.shield > 0 {
                        let absorbed = tank.shield.min(dmg);
                        tank.shield -= absorbed;
                        dmg -= absorbed;
                    }
                    if dmg > 0 {
                        tank.hp = (tank.hp - dmg).max(0);
                        hp_changes.push(HpChangeEvent {
                            object_id: tank.player_id as u32,
                            delta: -dmg,
                            fury: 0,
                            caster_id: proj.owner_id as u32,
                        });
                        if tank.hp == 0 {
                            tank.respawn_secs = 5.0;
                            killed_camp = Some(tank.camp);
                            kills.push(KillFeedEvent {
                                killer_id: proj.owner_id as u32,
                                victim_id: tank.player_id as u32,
                                skill_id: proj.skill_id,
                                x: tank.x.round() as i16,
                                y: tank.y.round() as i16,
                            });
                        }
                    }
                    blown_bullets.push(proj.bullet_id);
                    hit = true;
                    break;
                }
            }
            // Also check hits against enemy Map NPCs (Bases & Turrets)
            if !hit {
                for npc in &mut self.npcs {
                    if npc.camp == proj.owner_camp || npc.hp <= 0 {
                        continue;
                    }
                    let dx = npc.x - proj.x;
                    let dy = npc.y - proj.y;
                    if dx * dx + dy * dy <= 48.0 * 48.0 {
                        npc.hp = (npc.hp - proj.damage).max(0);
                        hp_changes.push(HpChangeEvent {
                            object_id: npc.object_id,
                            delta: -proj.damage,
                            fury: 0,
                            caster_id: proj.owner_id as u32,
                        });
                        if npc.hp == 0 {
                            // pk_rules.death: destroying turrets/structures adds no camp
                            // score; only the enemy main base decides a base-map match.
                            if npc.is_base {
                                self.winner_camp = Some(proj.owner_camp);
                            }
                        }
                        blown_bullets.push(proj.bullet_id);
                        hit = true;
                        break;
                    }
                }
            }
            if let Some(camp) = killed_camp {
                if camp == 1 {
                    self.objective_scores.camp2 += kill_pts;
                } else {
                    self.objective_scores.camp1 += kill_pts;
                }
            }
            if !hit {
                remaining_projectiles.push(proj);
            }
        }
        self.projectiles = remaining_projectiles;

        let vec_to_dir = |mx: f32, my: f32| -> u8 {
            if mx.abs() < 0.05 && my.abs() < 0.05 {
                return 8;
            }
            let ang = my.atan2(mx); // -PI..PI, 0=E, PI/2=S, -PI/2=N
            let deg = ang.to_degrees();
            // 0=NW(-135), 1=N(-90), 2=NE(-45), 3=E(0), 4=SE(45), 5=S(90), 6=SW(135), 7=W(±180)
            if (-157.5..-112.5).contains(&deg) { 0 }
            else if (-112.5..-67.5).contains(&deg) { 1 }
            else if (-67.5..-22.5).contains(&deg) { 2 }
            else if (-22.5..22.5).contains(&deg) { 3 }
            else if (22.5..67.5).contains(&deg) { 4 }
            else if (67.5..112.5).contains(&deg) { 5 }
            else if (112.5..157.5).contains(&deg) { 6 }
            else { 7 }
        };

        let mut players: Vec<PlayerSnapshot> = self
            .tanks
            .values()
            .map(|t| PlayerSnapshot {
                player_id: t.player_id,
                tank_id: t.tank_id,
                x: t.x,
                y: t.y,
                aim_angle: t.aim_angle,
                move_dir: vec_to_dir(t.move_x, t.move_y),
                move_speed: t.effective_speed().round() as i16,
                hp: t.hp,
                max_hp: t.max_hp,
                mp: t.mp,
                max_mp: t.max_mp,
                shield: t.shield,
                camp: t.camp,
                target_id: t.target_id,
                cooldowns: SkillCooldownHud {
                    skill_basic_id: t.skill_basic_id,
                    skill_passive_id: t.skill_passive_id,
                    skill_e_id: t.skill_e.skill_id,
                    skill_r_id: t.skill_r.skill_id,
                    skill_space_id: t.skill_space.skill_id,
                    slot_e_ms: (t.cooldown_e_secs * 1000.0).round() as u32,
                    slot_r_ms: (t.cooldown_r_secs * 1000.0).round() as u32,
                    slot_space_ms: (t.cooldown_space_secs * 1000.0).round() as u32,
                },
                last_input_seq: t.last_input_seq,
            })
            .collect();
        players.sort_by_key(|p| p.player_id);

        self.update_match_state(dt_secs, &hp_changes, &kills);

        ServerMessage::BattleSnapshot {
            room_id: self.room_id,
            tick: self.tick,
            players,
            active_projectiles: self.projectiles.len(),
            objective_scores: self.objective_scores.clone(),
            fires: fires_emitted,
            skill_casts: skills_emitted,
            blown_bullets,
            expired_bullets,
            hp_changes,
            kills,
            map_id: self.map_profile.map_id,
        }
    }

    /// Takes the settlement once the match has finished.
    pub fn take_result(&mut self) -> Option<crate::protocol::BattleResult> {
        self.result.take()
    }

    /// Stats, score cap, base destruction and match timer — `pk_rules.death/finish`.
    fn update_match_state(&mut self, dt_secs: f32, hp_changes: &[HpChangeEvent], kills: &[KillFeedEvent]) {
        if self.finished {
            return;
        }
        let ids: Vec<u64> = self.tanks.keys().copied().collect();
        for id in ids {
            self.stats.entry(id).or_insert([0; 21]);
        }
        let tank_camp = |sim: &Self, id: u32| sim.tanks.get(&u64::from(id)).map(|t| t.camp);
        for c in hp_changes {
            if c.delta >= 0 {
                continue;
            }
            let loss = -c.delta;
            if let Some(st) = self.stats.get_mut(&u64::from(c.object_id)) {
                st[13] += loss;
            }
            let victim_camp = tank_camp(self, c.object_id);
            let src_camp = tank_camp(self, c.caster_id);
            let is_npc_victim = victim_camp.is_none();
            if src_camp.is_some() && src_camp != victim_camp {
                if let Some(st) = self.stats.get_mut(&u64::from(c.caster_id)) {
                    st[6] += loss;
                    if is_npc_victim {
                        st[7] += loss;
                    }
                }
            }
        }
        for k in kills {
            if let Some(st) = self.stats.get_mut(&u64::from(k.victim_id)) {
                st[0] += 1;
            }
            if let Some(st) = self.stats.get_mut(&u64::from(k.killer_id)) {
                st[1] += 1;
                st[2] += 1;
            }
        }

        self.elapsed_secs += dt_secs;
        let map_id = self.map_profile.map_id;
        let (c1, c2) = (self.objective_scores.camp1, self.objective_scores.camp2);
        let mut winner: Option<u8> = None;
        if let Some(w) = self.winner_camp.filter(|_| is_base_map(map_id)) {
            winner = Some(w);
        } else if pk_kill_points(map_id) > 0 && c1.max(c2) >= PK_SCORE_CAP {
            winner = Some(if c1 > c2 { 1 } else { 2 });
        } else if self.elapsed_secs >= match_duration_secs(map_id) {
            winner = Some(if is_base_map(map_id) {
                let ratio = |camp: u8| {
                    self.npcs
                        .iter()
                        .find(|n| n.is_base && n.camp == camp)
                        .map(|n| n.hp as f32 / n.max_hp.max(1) as f32)
                        .unwrap_or(0.0)
                };
                let (a, b) = (ratio(1), ratio(2));
                if a > b { 1 } else if b > a { 2 } else { 0 }
            } else if c1 > c2 {
                1
            } else if c2 > c1 {
                2
            } else {
                0
            });
        }
        let Some(winner) = winner else { return };
        self.finished = true;
        for t in self.tanks.values_mut() {
            t.move_x = 0.0;
            t.move_y = 0.0;
            t.fire_requested = false;
            t.pending_skill_slot = None;
            t.queued_skills.clear();
        }
        let mut actors: Vec<crate::protocol::BattleResultActor> = self
            .tanks
            .values()
                        .map(|t| crate::protocol::BattleResultActor {
                account_id: t.player_id,
                tank_id: t.tank_id,
                camp: t.camp,
                is_bot: t.is_bot,
                stats: self.stats.get(&t.player_id).copied().unwrap_or([0; 21]),
            })
            .collect();
        actors.sort_by_key(|a| a.account_id);
        let duration = match_duration_secs(map_id);
        let r: u128 = rand::random();
        let match_uuid = format!(
            "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
            (r >> 96) as u32,
            (r >> 80) as u16,
            (r >> 68) as u16 & 0xfff,
            ((r >> 52) as u16 & 0x3fff) | 0x8000,
            r as u64 & 0xffff_ffff_ffff
        );
        self.result = Some(crate::protocol::BattleResult {
            match_uuid,
            map_id,
            winner,
            elapsed_secs: self.elapsed_secs.min(duration).max(0.0) as u32,
            score_camp1: c1 as i32,
            score_camp2: c2 as i32,
            actors,
        });
    }
}

/// PK modes end at 25 kills (`pk_rules.death`).
pub const PK_SCORE_CAP: u32 = 25;

/// Maps whose kills do not add camp score in `pk_rules.death`.
const NO_KILL_SCORE_MAPS: [u32; 12] = [7, 9, 10, 12, 14, 30, 40, 37, 50, 70, 169, 170];

pub fn pk_kill_points(map_id: u32) -> u32 {
    if NO_KILL_SCORE_MAPS.contains(&map_id) { 0 } else { 1 }
}

pub fn is_base_map(map_id: u32) -> bool {
    matches!(map_id, 12 | 14 | 50 | 169)
}

pub fn is_occupy_map(map_id: u32) -> bool {
    matches!(map_id, 7 | 9 | 10 | 37 | 170)
}

/// Match length in seconds (`pk_rules.initialize`).
pub fn match_duration_secs(map_id: u32) -> f32 {
    match map_id {
        30 | 40 => 150.0,
        12 | 14 | 50 | 70 | 169 => 900.0,
        7 | 9 | 10 | 37 | 170 => 600.0,
        18 | 34 => 210.0,
        _ => 240.0,
    }
}

/// Camp score packet id for the map (`pk_rules.score_packets`): 1731 occupy, 1710 PK, none for base maps.
pub fn camp_score_msg_id(map_id: u32) -> Option<u16> {
    if is_base_map(map_id) || map_id == 70 {
        None
    } else if is_occupy_map(map_id) {
        Some(1731)
    } else if matches!(map_id, 30 | 40) {
        Some(1733)
    } else {
        Some(1710)
    }
}

/// Handle returned when a fixed-tick battle session is spawned.
#[derive(Clone)]
pub struct BattleHandle {
    pub room_id: u64,
    pub tick_hz: u32,
    pub input_tx: mpsc::Sender<PlayerInputCommand>,
    pub snapshot_tx: broadcast::Sender<ServerMessage>,
    stop_tx: watch::Sender<bool>,
    /// Set when the room runs on the new engine (`engine::service`); inputs go here raw.
    pub engine_tx: Option<mpsc::Sender<crate::engine::service::EngineCmd>>,
}

impl BattleHandle {
    pub fn subscribe(&self) -> broadcast::Receiver<ServerMessage> {
        self.snapshot_tx.subscribe()
    }

    pub fn stop(&self) {
        if let Some(tx) = &self.engine_tx {
            let _ = tx.try_send(crate::engine::service::EngineCmd::Stop);
        }
        let _ = self.stop_tx.send(true);
    }

    /// Handle for a room served by the new engine (`engine::service::spawn_match`).
    pub fn engine(room_id: u64, snapshot_tx: broadcast::Sender<ServerMessage>, engine_tx: mpsc::Sender<crate::engine::service::EngineCmd>) -> BattleHandle {
        let (input_tx, _rx) = mpsc::channel::<PlayerInputCommand>(1);
        let (stop_tx, _) = watch::channel(false);
        BattleHandle { room_id, tick_hz: 50, input_tx, snapshot_tx, stop_tx, engine_tx: Some(engine_tx) }
    }
}

/// Spawns an asynchronous fixed-timestep battle loop with real map geometry, selected tanks, and room bots.
pub fn spawn_battle_loop_configured(
    room_id: u64,
    map_id: u32,
    participants: Vec<(u64, u8, u32, bool)>,
    geom: crate::db::MapGeometry,
    tick_hz: u32,
    telemetry: Arc<Telemetry>,
    on_finish: Option<Arc<dyn Fn(u64) + Send + Sync>>,
) -> (BattleHandle, tokio::task::JoinHandle<u64>) {
    let (input_tx, mut input_rx) = mpsc::channel::<PlayerInputCommand>(256);
    let (snapshot_tx, _) = broadcast::channel::<ServerMessage>(64);
    let (stop_tx, mut stop_rx) = watch::channel(false);

    let handle = BattleHandle {
        room_id,
        tick_hz,
        input_tx,
        snapshot_tx: snapshot_tx.clone(),
        stop_tx,
        engine_tx: None,
    };

    let tick_budget = Duration::from_secs_f64(1.0 / f64::from(tick_hz));
    let dt_secs = 1.0 / (tick_hz as f32);

    telemetry.inc_active_battles();

    let join_handle = tokio::spawn(async move {
        let catalog = GameCatalog::shared();
        let mut sim =
            BattleSimulation::new_with_map_geometry(room_id, map_id, &participants, &geom, &catalog);
        let mut ticker = tokio::time::interval(tick_budget);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await;

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    let tick_start = Instant::now();
                    while let Ok(cmd) = input_rx.try_recv() {
                        sim.apply_input(cmd);
                    }
                    let snap = sim.step(dt_secs);
                    let elapsed = tick_start.elapsed();
                    telemetry.record_tick(elapsed, tick_budget);
                    let _ = snapshot_tx.send(snap);
                    if let Some(result) = sim.take_result() {
                        let _ = snapshot_tx.send(ServerMessage::BattleFinished { room_id, result });
                        break;
                    }
                }
                changed = stop_rx.changed() => {
                    if changed.is_err() || *stop_rx.borrow() {
                        let _ = snapshot_tx.send(ServerMessage::BattleEnded {
                            room_id,
                            reason: "stopped".to_string(),
                        });
                        break;
                    }
                }
            }
        }

        telemetry.dec_active_battles();
        if let Some(cb) = on_finish {
            cb(room_id);
        }
        sim.tick
    });

    (handle, join_handle)
}

/// Spawns an asynchronous fixed-timestep battle loop running at `tick_hz` (40–50 Hz).
pub fn spawn_battle_loop(
    room_id: u64,
    player_ids: Vec<u64>,
    tick_hz: u32,
    telemetry: Arc<Telemetry>,
    on_finish: Option<Arc<dyn Fn(u64) + Send + Sync>>,
) -> (BattleHandle, tokio::task::JoinHandle<u64>) {
    let (input_tx, mut input_rx) = mpsc::channel::<PlayerInputCommand>(256);
    let (snapshot_tx, _) = broadcast::channel::<ServerMessage>(64);
    let (stop_tx, mut stop_rx) = watch::channel(false);

    let handle = BattleHandle {
        room_id,
        tick_hz,
        input_tx,
        snapshot_tx: snapshot_tx.clone(),
        stop_tx,
        engine_tx: None,
    };

    let tick_budget = Duration::from_secs_f64(1.0 / f64::from(tick_hz));
    let dt_secs = 1.0 / (tick_hz as f32);

    telemetry.inc_active_battles();

    let join_handle = tokio::spawn(async move {
        let mut sim = BattleSimulation::new(room_id, &player_ids);
        let mut ticker = tokio::time::interval(tick_budget);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await;

        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    let tick_start = Instant::now();
                    while let Ok(cmd) = input_rx.try_recv() {
                        sim.apply_input(cmd);
                    }
                    let snap = sim.step(dt_secs);
                    let elapsed = tick_start.elapsed();
                    telemetry.record_tick(elapsed, tick_budget);
                    let _ = snapshot_tx.send(snap);
                    if let Some(result) = sim.take_result() {
                        let _ = snapshot_tx.send(ServerMessage::BattleFinished { room_id, result });
                        break;
                    }
                }
                changed = stop_rx.changed() => {
                    if changed.is_err() || *stop_rx.borrow() {
                        let _ = snapshot_tx.send(ServerMessage::BattleEnded {
                            room_id,
                            reason: "stopped".to_string(),
                        });
                        break;
                    }
                }
            }
        }

        telemetry.dec_active_battles();
        if let Some(cb) = on_finish {
            cb(room_id);
        }
        sim.tick
    });

    (handle, join_handle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulation_steps_movement_skills_and_hud_fields() {
        let catalog = GameCatalog::shared();
        let ironman = catalog.tank_or_default(DEFAULT_TANK_ID);

        let mut sim = BattleSimulation::new(1, &[1, 2]);
        sim.apply_input(PlayerInputCommand {
            player_id: 1,
            seq: 1,
            move_x: 1.0,
            move_y: 0.0,
            aim_angle: 0.0,
            fire: true,
            skill_slot: Some(SKILL_SLOT_R),
            target_id: Some(2),
            ..Default::default()
        });

        let msg = sim.step(0.02);
        match msg {
            ServerMessage::BattleSnapshot {
                room_id,
                tick,
                players,
                active_projectiles,
                objective_scores,
                fires,
                skill_casts,
                ..
            } => {
                assert_eq!(room_id, 1);
                assert_eq!(tick, 1);
                assert_eq!(players.len(), 2);
                assert_eq!(active_projectiles, 2);
                assert_eq!(fires.len(), 2);
                assert_eq!(skill_casts.len(), 1);
                assert_eq!(players[0].tank_id, ironman.tank_id);
                assert_eq!(players[0].hp, ironman.max_hp);
                assert_eq!(players[0].max_hp, ironman.max_hp);
                let expected_r_mp = if ironman.skill_r.mp_cost > 0 {
                    ironman.skill_r.mp_cost
                } else {
                    20.min(ironman.max_mp)
                };
                assert_eq!(players[0].mp, ironman.max_mp - expected_r_mp);
                assert_eq!(players[0].shield, ironman.default_shield + 150);
                assert_eq!(players[0].target_id, Some(2));
                assert_eq!(players[0].cooldowns.slot_r_ms, ironman.skill_r.cooldown_ms);
                assert_eq!(objective_scores, ObjectiveScoreHud { camp1: 0, camp2: 0 });
            }
            other => panic!("unexpected message: {:?}", other),
        }
    }

    #[test]
    fn charged_aoe_skill_damages_multiple_enemies_and_applies_status() {
        let mut sim = BattleSimulation::new(1, &[1, 2, 3, 4]);
        // Place player 1 (camp 1) at (0, 0) aiming east (+X), and enemies 2 & 4 (camp 2) inside AoE target (140, 0)
        sim.tanks.get_mut(&1).unwrap().x = 0.0;
        sim.tanks.get_mut(&1).unwrap().y = 0.0;
        sim.tanks.get_mut(&2).unwrap().x = 130.0;
        sim.tanks.get_mut(&2).unwrap().y = 10.0;
        sim.tanks.get_mut(&4).unwrap().x = 155.0;
        sim.tanks.get_mut(&4).unwrap().y = -15.0;

        sim.apply_input(PlayerInputCommand {
            player_id: 1,
            seq: 1,
            move_x: 0.0,
            move_y: 0.0,
            aim_angle: 0.0,
            fire: false,
            skill_slot: Some(SKILL_SLOT_SPACE),
            target_id: Some(2),
            ..Default::default()
        });

        // Advance 20 ticks (0.40s > 0.30s charge time)
        for _ in 0..20 {
            sim.step(0.02);
        }

        // Both camp-2 enemies took overflow damage beyond their 100 shield and received Slow status
        for enemy_id in [2u64, 4u64] {
            let e = sim.tanks.get(&enemy_id).unwrap();
            assert_eq!(e.shield, 0, "enemy {} shield should be broken by AoE", enemy_id);
            assert!(
                e.hp < e.max_hp - 50,
                "enemy {} should take significant overflow AoE damage (hp={}/{})",
                enemy_id,
                e.hp,
                e.max_hp
            );
            assert!(
                sim.has_status(enemy_id, StatusKind::Slow),
                "enemy {} should be slowed by AoE",
                enemy_id
            );
        }
    }

    #[test]
    fn multi_pulse_skill_and_shield_buff_cleanse() {
        let mut sim = BattleSimulation::new(1, &[1, 2]);
        // Apply negative Stun + Slow on player 1, then cast R to cleanse + grant SpeedBoost
        sim.tanks.get_mut(&1).unwrap().add_status(StatusKind::Stun, 2.0);
        sim.tanks.get_mut(&1).unwrap().add_status(StatusKind::Slow, 2.0);

        sim.apply_input(PlayerInputCommand {
            player_id: 1,
            seq: 1,
            move_x: 0.0,
            move_y: 0.0,
            aim_angle: 0.0,
            fire: false,
            skill_slot: Some(SKILL_SLOT_R),
            target_id: None,
            ..Default::default()
        });
        sim.step(0.02);
        assert!(!sim.has_status(1, StatusKind::Stun));
        assert!(!sim.has_status(1, StatusKind::Slow));
        assert!(sim.has_status(1, StatusKind::SpeedBoost));

        // Now cast E (multi-pulse burst = 1 initial + 2 follow-up pulses over ~0.3s)
        sim.apply_input(PlayerInputCommand {
            player_id: 1,
            seq: 2,
            move_x: 0.0,
            move_y: 0.0,
            aim_angle: 0.0,
            fire: false,
            skill_slot: Some(SKILL_SLOT_E),
            target_id: Some(2),
            ..Default::default()
        });

        let mut total_fires = 0usize;
        for _ in 0..20 {
            if let ServerMessage::BattleSnapshot { fires, .. } = sim.step(0.02) {
                total_fires += fires.len();
            }
        }
        assert_eq!(total_fires, 3, "multi-pulse E should emit 3 staggered shots");
    }

    #[test]
    fn aim_dest_relative_and_preserve_move_and_step_stop() {
        let geom = crate::db::MapGeometry::default();
        let catalog = GameCatalog::shared();
        // Kirito (10000096) has DashStrike on E
        let mut sim = BattleSimulation::new_with_map_geometry(
            1,
            12,
            &[(1, 1, 10000096, false), (2, 2, 10000001, false)],
            &geom,
            &catalog,
        );
        let start_x = sim.tanks[&1].x;
        let start_y = sim.tanks[&1].y;

        // 1. Move East (dir=3) for 1 step (0.16s)
        sim.apply_input(PlayerInputCommand {
            player_id: 1,
            move_x: 1.0,
            move_y: 0.0,
            step_ttl_secs: Some(0.16),
            ..Default::default()
        });
        // 2. While moving, fire North (aim_dest directly above tank) with preserve_move=true
        sim.apply_input(PlayerInputCommand {
            player_id: 1,
            fire: true,
            aim_dest: Some((start_x, start_y - 200.0)),
            preserve_move: true,
            ..Default::default()
        });

        let snap1 = sim.step(0.02);
        if let ServerMessage::BattleSnapshot { players, fires, .. } = snap1 {
            let p1 = players.iter().find(|p| p.player_id == 1).unwrap();
            assert!(p1.x > start_x, "firing with preserve_move must not freeze movement");
            assert_eq!(p1.move_dir, 3, "S1564 move_dir should be East (3) while moving");
            assert!((p1.aim_angle - (-std::f32::consts::FRAC_PI_2)).abs() < 0.05, "aim_dest must be relative to tank pos, not (0,0)");
            assert_eq!(fires.len(), 1);
            assert!(fires[0].dest_y < fires[0].start_y, "bullet must travel North");
        } else {
            panic!("expected BattleSnapshot");
        }

        // Advance past 0.16s step TTL -> tank stops cleanly (move_dir == 8)
        for _ in 0..10 {
            sim.step(0.02);
        }
        if let ServerMessage::BattleSnapshot { players, .. } = sim.step(0.02) {
            let p1 = players.iter().find(|p| p.player_id == 1).unwrap();
            assert_eq!(p1.move_dir, 8, "tank must stop after C501 step TTL expires");
        }
    }

    #[test]
    fn base_destruction_wins_match_and_burn_stealth_respawn_work() {
        let mut geom = crate::db::MapGeometry::default();
        geom.npcs.push(crate::db::MapNpcSpawn {
            object_id: 500_902,
            template_id: 1002,
            x: 500.0,
            y: 612.0,
            camp: 2,
            is_base: true,
            max_hp: 40, // low HP for test
        });
        let catalog = GameCatalog::shared();
        let mut sim = BattleSimulation::new_with_map_geometry(
            1,
            12,
            &[(1, 1, 10000001, false), (2, 2, 10000001, true)],
            &geom,
            &catalog,
        );

        // Test Stealth hides player 1 from bot 2
        sim.tanks.get_mut(&1).unwrap().add_status(StatusKind::Stealth, 3.0);
        sim.step(0.02);
        assert_eq!(sim.tanks[&2].target_id, None, "bot must not target stealthed enemy");

        // Test Burn DoT ticks real HP damage over 0.6s
        let hp_before = sim.tanks[&2].hp;
        sim.tanks.get_mut(&2).unwrap().add_status(StatusKind::Burn, 2.0);
        for _ in 0..30 {
            sim.step(0.02);
        }
        assert!(sim.tanks[&2].hp < hp_before, "Burn DoT must reduce HP");

        // Test Auto-Respawn after 5.0s
        {
            let t2 = sim.tanks.get_mut(&2).unwrap();
            t2.hp = 0;
            t2.respawn_secs = 0.04;
            t2.x = 999.0;
        }
        for _ in 0..5 {
            sim.step(0.02);
        }
        assert_eq!(sim.tanks[&2].hp, sim.tanks[&2].max_hp, "dead tank must auto-respawn with full HP");

        // Test destroying enemy Main Base sets winner_camp = Some(1)
        sim.tanks.get_mut(&1).unwrap().x = 460.0;
        sim.tanks.get_mut(&1).unwrap().y = 612.0;
        for _ in 0..3 {
            sim.apply_input(PlayerInputCommand {
                player_id: 1,
                fire: true,
                aim_dest: Some((500.0, 612.0)),
                preserve_move: true,
                ..Default::default()
            });
            for _ in 0..15 {
                sim.step(0.02);
            }
        }
        assert_eq!(sim.winner_camp, Some(1), "destroying enemy Main Base must set winner_camp = Some(1)");
        assert_eq!(sim.objective_scores.camp1, 0, "structures add no camp score (pk_rules.death)");
    }

    #[test]
    fn bot_ai_on_heavy_maps_17_50_21_19_moves_and_engages() {
        let catalog = GameCatalog::shared();
        for map_id in [17u32, 50, 21, 19] {
            let bots = HashSet::from([2u64]);
            let mut sim = BattleSimulation::new_with_options(
                100_001,
                map_id,
                &[1, 2],
                &bots,
                &HashMap::new(),
                &catalog,
            );
            assert_eq!(sim.map_profile.map_id, map_id);
            let initial_pos = (sim.tanks[&2].x, sim.tanks[&2].y);

            let mut bot_fired = false;
            let mut bot_cast_skill = false;
            for _ in 0..30 {
                if let ServerMessage::BattleSnapshot {
                    fires, skill_casts, ..
                } = sim.step(0.02)
                {
                    if fires.iter().any(|f| f.owner_id == 2) {
                        bot_fired = true;
                    }
                    if skill_casts.iter().any(|s| s.caster_id == 2) {
                        bot_cast_skill = true;
                    }
                }
            }
            let new_pos = (sim.tanks[&2].x, sim.tanks[&2].y);
            assert_ne!(initial_pos, new_pos, "bot on map {} should move", map_id);
            assert!(bot_fired, "bot on map {} should engage with fire", map_id);
            assert!(
                bot_cast_skill,
                "bot on map {} should cast skills when in range",
                map_id
            );
        }
    }
}

/// Follows (and periodically recomputes) an A* path toward `(gx, gy)`; returns a unit move vector.
fn steer_along_path(nav: &crate::nav::NavGrid, tank: &mut TankEntity, gx: f32, gy: f32) -> Option<(f32, f32)> {
    let goal_moved = {
        let (ox, oy) = tank.nav_goal;
        (ox - gx).abs() + (oy - gy).abs() > 96.0
    };
    if tank.nav_repath_ticks > 0 {
        tank.nav_repath_ticks -= 1;
    }
    if tank.nav_path.is_empty() || goal_moved || tank.nav_repath_ticks == 0 {
        tank.nav_path = nav.find_path(tank.x, tank.y, gx, gy).unwrap_or_default();
        tank.nav_goal = (gx, gy);
        tank.nav_repath_ticks = 25;
    }
    while let Some(&(px, py)) = tank.nav_path.first() {
        let dx = px - tank.x;
        let dy = py - tank.y;
        let d = (dx * dx + dy * dy).sqrt();
        if d < 14.0 {
            tank.nav_path.remove(0);
            continue;
        }
        return Some((dx / d, dy / d));
    }
    // No route: fall back to straight-line steering.
    let dx = gx - tank.x;
    let dy = gy - tank.y;
    let d = (dx * dx + dy * dy).sqrt();
    if d < 1.0 {
        None
    } else {
        Some((dx / d, dy / d))
    }
}

#[cfg(test)]
mod real_map_bot_diag {
    use super::*;

    #[test]
    #[ignore]
    fn diag_bot_moves_on_real_db_maps() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        let tmp = std::env::temp_dir().join("bb_diag.sqlite3");
        std::fs::copy(&src, &tmp).unwrap();
        let db = crate::db::DbStore::open(&tmp).unwrap();
        let catalog = GameCatalog::shared();
        for map_id in [12u32, 19, 17, 21, 1, 4, 7, 9, 50] {
            let geom = db.load_battle_map_geometry(map_id);
            let parts = vec![(1u64, 1u8, DEFAULT_TANK_ID, false), (2u64, 2u8, DEFAULT_TANK_ID, true)];
            let mut sim = BattleSimulation::new_with_map_geometry(1, map_id, &parts, &geom, &catalog);
            let p0 = (sim.tanks[&2].x, sim.tanks[&2].y);
            let mut fired = 0;
            for _ in 0..1500 {
                if let ServerMessage::BattleSnapshot { fires, .. } = sim.step(0.02) {
                    fired += fires.iter().filter(|f| f.owner_id == 2).count();
                }
            }
            let p1 = (sim.tanks[&2].x, sim.tanks[&2].y);
            let me = (sim.tanks[&1].x, sim.tanks[&1].y);
            let d0 = ((p0.0 - me.0).powi(2) + (p0.1 - me.1).powi(2)).sqrt();
            let d1 = ((p1.0 - me.0).powi(2) + (p1.1 - me.1).powi(2)).sqrt();
            println!("map {} dist {:.0} -> {:.0} hp_me={}", map_id, d0, d1, sim.tanks[&1].hp);
            println!(
                "map {} walls={} spawn1={:?} spawn2={:?} bot {:?} -> {:?} fired={} target={:?} wp={}",
                map_id,
                geom.movement_walls.len(),
                geom.spawns_camp1.first(),
                geom.spawns_camp2.first(),
                p0,
                p1,
                fired,
                sim.tanks[&2].target_id,
                sim.map_profile.objective_waypoints.len()
            );
        }
    }
}

#[cfg(test)]
mod match_rules_tests {
    use super::*;

    #[test]
    fn pk_kill_scores_one_point_and_timer_settles_match() {
        assert_eq!(pk_kill_points(19), 1);
        assert_eq!(pk_kill_points(12), 0);
        assert_eq!(match_duration_secs(19), 240.0);
        assert_eq!(match_duration_secs(34), 210.0);
        assert_eq!(match_duration_secs(12), 900.0);
        assert_eq!(camp_score_msg_id(19), Some(1710));
        assert_eq!(camp_score_msg_id(9), Some(1731));
        assert_eq!(camp_score_msg_id(12), None);

        let catalog = GameCatalog::shared();
        let bots = HashSet::from([2u64]);
        let mut sim = BattleSimulation::new_with_options(1, 19, &[1, 2], &bots, &HashMap::new(), &catalog);
        let mut result = None;
        for _ in 0..(241 * 50) {
            sim.step(0.02);
            assert!(sim.objective_scores.camp1 <= PK_SCORE_CAP && sim.objective_scores.camp2 <= PK_SCORE_CAP);
            if let Some(r) = sim.take_result() {
                result = Some(r);
                break;
            }
        }
        let r = result.expect("PK match must settle by score cap or 4-minute timer");
        assert!(sim.finished);
        assert_eq!(r.actors.len(), 2);
        let total_kills: i32 = r.actors.iter().map(|a| a.stats[1]).sum();
        assert_eq!(total_kills as u32, r.score_camp1 as u32 + r.score_camp2 as u32);
        let pkt = crate::sixcube::encode_s1708_settlement(7, &r, false);
        assert_eq!(u16::from_le_bytes([pkt[2], pkt[3]]), 1708);
    }
}
