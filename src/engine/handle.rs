//! Shared battle session handle, map-score helpers, and fixed-tick JSON gateway loop.
//!
//! Replaces the legacy `crate::battle` module (L9): all production Sixcube battles run
//! exclusively on `crate::engine::service`, while `spawn_gateway_battle_loop` serves the
//! lightweight JSON TCP gateway (`gateway.rs` / `tests/simulation_tests.rs`).

use crate::engine::service::EngineCmd;
use crate::protocol::{ObjectiveScoreHud, PlayerSnapshot, ServerMessage, SkillCooldownHud};
use crate::telemetry::Telemetry;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc, watch};

/// Synthetic account ID used when filling a solo Sixcube room with an auto bot.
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
    pub aim_dest: Option<(f32, f32)>,
    pub preserve_move: bool,
    pub step_ttl_secs: Option<f32>,
    pub step_target: Option<(f32, f32)>,
}

pub fn is_base_map(map_id: u32) -> bool {
    matches!(map_id, 12 | 14 | 50 | 169)
}

pub fn is_occupy_map(map_id: u32) -> bool {
    matches!(map_id, 7 | 9 | 10 | 37 | 170)
}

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

/// Handle returned when a battle session is spawned.
#[derive(Clone)]
pub struct BattleHandle {
    pub room_id: u64,
    pub tick_hz: u32,
    pub input_tx: mpsc::Sender<PlayerInputCommand>,
    pub snapshot_tx: broadcast::Sender<ServerMessage>,
    stop_tx: watch::Sender<bool>,
    /// Set when the room runs on the production engine (`engine::service`); inputs go here raw.
    pub engine_tx: Option<mpsc::Sender<EngineCmd>>,
}

impl BattleHandle {
    pub fn subscribe(&self) -> broadcast::Receiver<ServerMessage> {
        self.snapshot_tx.subscribe()
    }

    pub fn stop(&self) {
        if let Some(tx) = &self.engine_tx {
            let _ = tx.try_send(EngineCmd::Stop);
        }
        let _ = self.stop_tx.send(true);
    }

    /// Handle for a room served by the production engine (`engine::service::spawn_match`).
    pub fn engine(
        room_id: u64,
        snapshot_tx: broadcast::Sender<ServerMessage>,
        engine_tx: mpsc::Sender<EngineCmd>,
    ) -> BattleHandle {
        let (input_tx, _rx) = mpsc::channel::<PlayerInputCommand>(1);
        let (stop_tx, _) = watch::channel(false);
        BattleHandle {
            room_id,
            tick_hz: 50,
            input_tx,
            snapshot_tx,
            stop_tx,
            engine_tx: Some(engine_tx),
        }
    }
}

/// Fixed-timestep battle loop for the generic JSON TCP gateway (`gateway.rs` & simulation tests).
pub fn spawn_gateway_battle_loop(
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

    let join = tokio::spawn(async move {
        telemetry.inc_active_battles();
        let tick_hz = tick_hz.clamp(1, 200);
        let tick_dt = 1.0f32 / tick_hz as f32;
        let tick_period = Duration::from_secs_f64(1.0 / tick_hz as f64);
        let mut interval = tokio::time::interval(tick_period);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Consume initial immediate tick so each subsequent tick advances by `tick_period`.
        interval.tick().await;

        let mut players: HashMap<u64, PlayerSnapshot> = player_ids
            .iter()
            .enumerate()
            .map(|(idx, &pid)| {
                let camp = if idx % 2 == 0 { 1 } else { 2 };
                (
                    pid,
                    PlayerSnapshot {
                        player_id: pid,
                        tank_id: 10000001,
                        x: if camp == 1 { 200.0 } else { 800.0 },
                        y: 300.0 + (idx as f32) * 32.0,
                        aim_angle: 0.0,
                        move_dir: 8,
                        move_speed: 220,
                        hp: 1000,
                        max_hp: 1000,
                        mp: 100,
                        max_mp: 100,
                        shield: 0,
                        camp,
                        target_id: None,
                        cooldowns: SkillCooldownHud::default(),
                        last_input_seq: 0,
                    },
                )
            })
            .collect();

        let mut tick_count: u64 = 0;

        loop {
            tokio::select! {
                biased;
                changed = stop_rx.changed() => {
                    if changed.is_err() || *stop_rx.borrow() {
                        break;
                    }
                }
                _ = interval.tick() => {
                    let started = Instant::now();
                    while let Ok(cmd) = input_rx.try_recv() {
                        if let Some(p) = players.get_mut(&cmd.player_id) {
                            p.x = (p.x + cmd.move_x.clamp(-1.0, 1.0) * 220.0 * tick_dt).clamp(0.0, 2000.0);
                            p.y = (p.y + cmd.move_y.clamp(-1.0, 1.0) * 220.0 * tick_dt).clamp(0.0, 2000.0);
                            p.aim_angle = cmd.aim_angle;
                            p.last_input_seq = cmd.seq;
                        }
                    }
                    tick_count += 1;
                    let mut snap_players: Vec<PlayerSnapshot> = players.values().cloned().collect();
                    snap_players.sort_by_key(|p| p.player_id);
                    let _ = snapshot_tx.send(ServerMessage::BattleSnapshot {
                        room_id,
                        map_id: 4,
                        tick: tick_count,
                        players: snap_players,
                        active_projectiles: 0,
                        objective_scores: ObjectiveScoreHud::default(),
                        fires: Vec::new(),
                        skill_casts: Vec::new(),
                        blown_bullets: Vec::new(),
                        expired_bullets: Vec::new(),
                        hp_changes: Vec::new(),
                        kills: Vec::new(),
                    });
                    telemetry.record_tick(started.elapsed(), tick_period);
                }
            }
        }

        let _ = snapshot_tx.send(ServerMessage::BattleEnded {
            room_id,
            reason: "stopped".to_string(),
        });
        telemetry.dec_active_battles();
        if let Some(cb) = on_finish {
            cb(room_id);
        }
        tick_count
    });

    (handle, join)
}
