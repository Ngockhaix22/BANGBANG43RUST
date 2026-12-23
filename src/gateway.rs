use crate::config::ServerConfig;
use crate::db::DbStore;
use crate::engine::handle::{spawn_gateway_battle_loop, BattleHandle, PlayerInputCommand};
use crate::lobby::{Clock, LobbyManager, SystemClock};
use crate::protocol::{decode_frame, encode_frame, ClientMessage, ServerMessage};
use crate::telemetry::Telemetry;
use crate::ws_adapter;
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc, watch};

#[derive(Clone, Debug)]
pub enum PeerEvent {
    SendFrame(Vec<u8>),
    SetActiveScene(u32),
    AttachBattle { room_id: u64, scene_id: u32 },
}

pub struct OnlinePeer {
    pub account_id: u64,
    pub name: String,
    pub tx: mpsc::UnboundedSender<PeerEvent>,
}

#[derive(Clone, Debug)]
pub struct PrebattleSession {
    pub room_id: u64,
    pub room_type: u8,
    pub deadline_ms: u64,
    pub generation: u64,
}

impl PrebattleSession {
    pub fn remaining_seconds(&self, now_ms: u64) -> u32 {
        let rem_ms = self.deadline_ms.saturating_sub(now_ms);
        ((rem_ms + 999) / 1000) as u32
    }
}

pub struct GatewayState {
    pub config: ServerConfig,
    pub lobby: Arc<LobbyManager>,
    pub telemetry: Arc<Telemetry>,
    pub db: Option<DbStore>,
    next_player_id: AtomicU64,
    next_prebattle_gen: AtomicU64,
    battles: Mutex<HashMap<u64, BattleHandle>>,
    peers: Mutex<HashMap<u64, OnlinePeer>>,
    confirmed_tanks: Mutex<HashMap<u64, HashSet<u64>>>,
    prebattles: Mutex<HashMap<u64, PrebattleSession>>,
}

static ACTIVE_GATEWAY: std::sync::OnceLock<Mutex<Option<std::sync::Weak<GatewayState>>>> =
    std::sync::OnceLock::new();

/// Room and camp of a player, `(0, 0)` outside any room (chat visibility).
pub fn seat_of_player(profile_id: u64) -> (u64, u8) {
    let gw = ACTIVE_GATEWAY
        .get()
        .and_then(|lock| lock.lock().ok()?.as_ref()?.upgrade());
    gw.map_or((0, 0), |gw| gw.lobby.seat_of_player(profile_id))
}

pub fn current_room_of_player(profile_id: u64) -> Option<u64> {
    let lock = ACTIVE_GATEWAY.get()?.lock().ok()?;
    let gw = lock.as_ref()?.upgrade()?;
    gw.lobby.room_of_player(profile_id)
}

fn pings() -> &'static Mutex<HashMap<u64, u32>> {
    static CELL: std::sync::OnceLock<Mutex<HashMap<u64, u32>>> =
        std::sync::OnceLock::new();
    CELL.get_or_init(Default::default)
}

/// Latency a client measured itself and reported while loading a match (0 = not measured yet).
pub fn note_ping(profile_id: u64, ms: u32) {
    if ms > 0 {
        if let Ok(mut m) = pings().lock() {
            m.insert(profile_id, ms.min(9999));
        }
    }
}

pub fn ping_of(profile_id: u64) -> u32 {
    pings().lock().ok().and_then(|m| m.get(&profile_id).copied()).unwrap_or(0)
}

pub fn online_profile_ids() -> HashSet<u64> {
    let Some(cell) = ACTIVE_GATEWAY.get() else {
        return HashSet::new();
    };
    let Ok(lock) = cell.lock() else {
        return HashSet::new();
    };
    let Some(gw) = lock.as_ref().and_then(|w| w.upgrade()) else {
        return HashSet::new();
    };
    gw.list_online_peers()
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

pub fn send_frame_to_profile(profile_id: u64, frame: Vec<u8>) {
    if let Some(cell) = ACTIVE_GATEWAY.get() {
        if let Ok(lock) = cell.lock() {
            if let Some(gw) = lock.as_ref().and_then(|w| w.upgrade()) {
                gw.send_to_peer(profile_id, PeerEvent::SendFrame(frame));
            }
        }
    }
}

impl GatewayState {
    pub fn new(config: ServerConfig, clock: Arc<dyn Clock>) -> Arc<Self> {
        let default_db = std::env::var("BANGBANG_DB_PATH")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("data")
                    .join("bangbang_test.sqlite3")
            });
        let db = if default_db.is_file() {
            DbStore::open(&default_db).ok()
        } else {
            None
        };
        Self::new_with_db(config, clock, db)
    }

    pub fn new_with_db(
        config: ServerConfig,
        clock: Arc<dyn Clock>,
        db: Option<DbStore>,
    ) -> Arc<Self> {
        let telemetry = Arc::new(Telemetry::new());
        let lobby = Arc::new(LobbyManager::new(
            clock,
            config.room_ttl(),
            config.max_rooms,
            config.max_players_per_room,
            telemetry.clone(),
        ));
        let arc = Arc::new(Self {
            config,
            lobby,
            telemetry,
            db,
            next_player_id: AtomicU64::new(1),
            next_prebattle_gen: AtomicU64::new(1),
            battles: Mutex::new(HashMap::new()),
            peers: Mutex::new(HashMap::new()),
            confirmed_tanks: Mutex::new(HashMap::new()),
            prebattles: Mutex::new(HashMap::new()),
        });
        let slot = ACTIVE_GATEWAY.get_or_init(|| Mutex::new(None));
        if let Ok(mut g) = slot.lock() {
            *g = Some(Arc::downgrade(&arc));
        }
        arc
    }

    pub fn register_peer(
        &self,
        account_id: u64,
        name: String,
        tx: mpsc::UnboundedSender<PeerEvent>,
    ) {
        if account_id == 0 {
            return;
        }
        if let Ok(mut map) = self.peers.lock() {
            map.insert(
                account_id,
                OnlinePeer {
                    account_id,
                    name,
                    tx,
                },
            );
        }
    }

    pub fn unregister_peer(&self, account_id: u64, tx: &mpsc::UnboundedSender<PeerEvent>) {
        if let Ok(mut map) = self.peers.lock() {
            if map
                .get(&account_id)
                .map_or(false, |p| p.tx.same_channel(tx))
            {
                map.remove(&account_id);
            }
        }
    }

    pub fn list_online_peers(&self) -> Vec<(u64, String)> {
        self.peers
            .lock()
            .map(|map| {
                map.values()
                    .map(|p| (p.account_id, p.name.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn send_to_peer(&self, account_id: u64, ev: PeerEvent) {
        if let Ok(map) = self.peers.lock() {
            if let Some(peer) = map.get(&account_id) {
                let _ = peer.tx.send(ev);
            }
        }
    }

    pub fn broadcast_room_frames(
        &self,
        room: &crate::protocol::RoomSummary,
        exclude_id: u64,
        frames: &[Vec<u8>],
    ) {
        if let Ok(map) = self.peers.lock() {
            for p in &room.players {
                if p.player_id == exclude_id {
                    continue;
                }
                if let Some(peer) = map.get(&p.player_id) {
                    for f in frames {
                        let _ = peer.tx.send(PeerEvent::SendFrame(f.clone()));
                    }
                }
            }
        }
    }

    pub fn is_peer_online(&self, account_id: u64) -> bool {
        self.peers
            .lock()
            .map(|map| map.contains_key(&account_id))
            .unwrap_or(false)
    }

    pub fn clear_confirmed_tanks(&self, room_id: u64) {
        if let Ok(mut m) = self.confirmed_tanks.lock() {
            m.remove(&room_id);
        }
    }

    pub fn confirmed_tanks_of(&self, room_id: u64) -> Vec<u64> {
        self.confirmed_tanks
            .lock()
            .ok()
            .and_then(|m| m.get(&room_id).map(|s| s.iter().copied().collect()))
            .unwrap_or_default()
    }

    pub fn start_prebattle(
        &self,
        room_id: u64,
        room_type: u8,
        duration_secs: u32,
        now_ms: u64,
    ) -> PrebattleSession {
        self.clear_confirmed_tanks(room_id);
        let generation = self.next_prebattle_gen.fetch_add(1, Ordering::Relaxed);
        let session = PrebattleSession {
            room_id,
            room_type,
            deadline_ms: now_ms.saturating_add((duration_secs as u64).saturating_mul(1000)),
            generation,
        };
        if let Ok(mut map) = self.prebattles.lock() {
            map.insert(room_id, session.clone());
        }
        session
    }

    pub fn get_prebattle(&self, room_id: u64) -> Option<PrebattleSession> {
        self.prebattles
            .lock()
            .ok()
            .and_then(|map| map.get(&room_id).cloned())
    }

    pub fn is_in_prebattle(&self, room_id: u64) -> bool {
        self.prebattles
            .lock()
            .map(|map| map.contains_key(&room_id))
            .unwrap_or(false)
    }

    /// Atomically removes and returns the prebattle session if `expected_gen` is `None`
    /// or matches the active session's generation. Also clears `confirmed_tanks`.
    pub fn take_prebattle(
        &self,
        room_id: u64,
        expected_gen: Option<u64>,
    ) -> Option<PrebattleSession> {
        let mut map = self.prebattles.lock().ok()?;
        if let Some(exp) = expected_gen {
            if map.get(&room_id).map(|s| s.generation) != Some(exp) {
                return None;
            }
        }
        let taken = map.remove(&room_id);
        drop(map);
        if taken.is_some() {
            self.clear_confirmed_tanks(room_id);
        }
        taken
    }

    pub fn clear_prebattle(&self, room_id: u64) {
        if let Ok(mut map) = self.prebattles.lock() {
            map.remove(&room_id);
        }
        self.clear_confirmed_tanks(room_id);
    }

    /// Marks `account_id` as having locked their tank in `room`, returning `true` once all human players in `room` have confirmed.
    pub fn mark_tank_confirmed(
        &self,
        room: &crate::protocol::RoomSummary,
        account_id: u64,
    ) -> bool {
        let mut m = self.confirmed_tanks.lock().expect("confirmed_tanks mutex");
        let set = m.entry(room.room_id).or_default();
        set.insert(account_id);
        let all_ready = room.players.iter().all(|p| set.contains(&p.player_id));
        if all_ready {
            m.remove(&room.room_id);
        }
        all_ready
    }

    pub fn with_system_clock(config: ServerConfig) -> Arc<Self> {
        Self::new(config, Arc::new(SystemClock::new()))
    }

    pub(crate) fn alloc_player_id(&self) -> u64 {
        self.next_player_id.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn get_battle(&self, room_id: u64) -> Option<BattleHandle> {
        self.battles
            .lock()
            .expect("battles mutex poisoned")
            .get(&room_id)
            .cloned()
    }

    pub(crate) fn insert_battle(&self, room_id: u64, handle: BattleHandle) {
        self.battles
            .lock()
            .expect("battles mutex poisoned")
            .insert(room_id, handle);
    }

    pub(crate) fn remove_battle(&self, room_id: u64) -> Option<BattleHandle> {
        self.battles
            .lock()
            .expect("battles mutex poisoned")
            .remove(&room_id)
    }

    fn stop_all_battles(&self) {
        let handles: Vec<BattleHandle> = {
            let mut map = self.battles.lock().expect("battles mutex poisoned");
            map.drain().map(|(_, h)| h).collect()
        };
        for h in handles {
            h.stop();
        }
    }

    /// L8 startup recovery: restore active `multiplayer_matches` checkpoints into live rooms.
    pub fn recover_persisted_matches(self: &Arc<Self>) -> usize {
        let Some(db) = self.db.clone() else {
            return 0;
        };
        let _ = db.with_conn(|c| Ok(crate::engine::data::init(c)));
        let Ok(rows) = crate::engine::persistence::load_recoverable_matches(&db) else {
            return 0;
        };
        let mut recovered = 0usize;
        for pm in rows {
            if !crate::engine::persistence::saving_matches() {
                // Left by a server that still saved: play it once, never restore this copy again.
                let _ = crate::engine::persistence::retire_match_checkpoint(
                    &db,
                    pm.room_id,
                    "abandoned",
                    crate::world_boss_store::now_ms(),
                );
            }
            let meta: serde_json::Value =
                serde_json::from_str(&pm.state_json).unwrap_or(serde_json::Value::Null);
            let map_id = meta.get("map_id").and_then(|v| v.as_i64()).unwrap_or(4);
            let geom = db
                .with_conn(|c| Ok(crate::engine::geometry::BattleMap::load(c, map_id)))
                .ok()
                .flatten();
            let Some(geometry) = geom else {
                continue;
            };
            let mut humans = Vec::new();
            let mut bots = Vec::new();
            if let Some(arr) = meta.get("members").and_then(|v| v.as_array()) {
                for m in arr {
                    let pid = m.get("profile").and_then(|v| v.as_u64()).unwrap_or(0);
                    let name = m
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Player")
                        .to_string();
                    let camp = m.get("camp").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
                    let tank_id = m
                        .get("tank_id")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(10000001) as u32;
                    let is_human = m.get("human").and_then(|v| v.as_bool()).unwrap_or(false);
                    if is_human {
                        // The Pick Tank choice lives in memory only: without it a player coming
                        // back after a restart sees the Garage primary tank's body.
                        crate::ws_adapter::pick_battle_tank(self, pid, tank_id);
                        humans.push((pid, name, camp));
                    } else {
                        bots.push((pid, name, tank_id, camp));
                    }
                }
            }
            let (out_tx, _) = tokio::sync::broadcast::channel::<ServerMessage>(2048);
            let st_done = Arc::clone(self);
            let rid = pm.room_id;
            let on_finish: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |_| {
                st_done.remove_battle(rid);
                st_done.lobby.finish_battle(rid);
            });
            if let Ok(tx) = crate::engine::service::spawn_recovered_match(
                &pm,
                geometry,
                Some(db.clone()),
                out_tx.clone(),
                Some(on_finish),
            ) {
                self.lobby
                    .restore_battle_room(rid, map_id as u32, humans, bots);
                self.insert_battle(rid, BattleHandle::engine(rid, out_tx, tx));
                recovered += 1;
            }
        }
        recovered
    }
}

pub struct RunningGateway {
    pub local_addr: SocketAddr,
    pub state: Arc<GatewayState>,
    pub server_task: tokio::task::JoinHandle<()>,
}

/// Starts the isolated local gateway (supports both HTML5 WebSocket/Sixcube and TCP/NDJSON on the same port).
pub async fn start_gateway(
    config: ServerConfig,
    shutdown_rx: watch::Receiver<bool>,
) -> Result<RunningGateway, String> {
    config.validate()?;
    let state = GatewayState::with_system_clock(config.clone());
    start_gateway_with_state(state, shutdown_rx).await
}

pub async fn start_gateway_with_state(
    state: Arc<GatewayState>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<RunningGateway, String> {
    let listener = TcpListener::bind(&state.config.bind_addr)
        .await
        .map_err(|e| format!("failed to bind {}: {}", state.config.bind_addr, e))?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| format!("failed to query local_addr: {}", e))?;
    let local_port = local_addr.port();
    crate::runtime::set_gateway(&state);
    let _ = state.recover_persisted_matches();

    let reaper_handle = state
        .lobby
        .spawn_reaper(state.config.cleanup_interval(), shutdown_rx.clone());

    let maint_db = state.db.clone();
    let mut maint_shutdown = shutdown_rx.clone();
    let maint_handle = tokio::spawn(async move {
        if let Some(ref db) = maint_db {
            let _ = db.run_wal_maintenance();
        }
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    if let Some(ref db) = maint_db {
                        let _ = db.run_wal_maintenance();
                    }
                }
                changed = maint_shutdown.changed() => {
                    if changed.is_err() || *maint_shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    });

    let task_state = Arc::clone(&state);
    let server_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, _peer)) => {
                            let conn_state = Arc::clone(&task_state);
                            let conn_shutdown = shutdown_rx.clone();
                            tokio::spawn(async move {
                                dispatch_connection(stream, conn_state, local_port, conn_shutdown).await;
                            });
                        }
                        Err(_) => break,
                    }
                }
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
        task_state.stop_all_battles();
        let _ = reaper_handle.await;
        let _ = maint_handle.await;
    });

    Ok(RunningGateway {
        local_addr,
        state,
        server_task,
    })
}

/// Peeks the first 4 bytes to distinguish HTTP WebSocket Upgrade (`GET `) from raw TCP NDJSON (`{...}`).
async fn dispatch_connection(
    stream: TcpStream,
    state: Arc<GatewayState>,
    local_port: u16,
    shutdown_rx: watch::Receiver<bool>,
) {
    let mut head = [0u8; 4];
    match stream.peek(&mut head).await {
        Ok(n) if n >= 4 && &head == b"GET " => {
            ws_adapter::handle_ws_connection(stream, state, local_port, shutdown_rx).await;
        }
        Ok(0) | Err(_) => {}
        Ok(_) => {
            handle_ndjson_connection(stream, state, shutdown_rx).await;
        }
    }
}

async fn send_msg(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    telemetry: &Telemetry,
    msg: &ServerMessage,
) -> bool {
    match encode_frame(msg) {
        Ok(frame) => {
            if writer.write_all(frame.as_bytes()).await.is_ok() {
                telemetry.inc_messages_out();
                true
            } else {
                false
            }
        }
        Err(_) => false,
    }
}

async fn handle_ndjson_connection(
    stream: TcpStream,
    state: Arc<GatewayState>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let _ = stream.set_nodelay(true);
    state.telemetry.on_connection_open();

    let player_id = state.alloc_player_id();
    let mut player_name = format!("player_{}", player_id);

    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    let mut battle_rx: Option<broadcast::Receiver<ServerMessage>> = None;

    loop {
        line.clear();
        tokio::select! {
            read_res = reader.read_line(&mut line) => {
                match read_res {
                    Ok(0) => break, // EOF
                    Ok(_) => {
                        state.telemetry.inc_messages_in();
                        match decode_frame::<ClientMessage>(&line) {
                            Ok(cmd) => {
                                let should_continue = process_client_message(
                                    cmd,
                                    player_id,
                                    &mut player_name,
                                    &state,
                                    &mut write_half,
                                    &mut battle_rx,
                                ).await;
                                if !should_continue {
                                    break;
                                }
                            }
                            Err(err) => {
                                let msg = ServerMessage::Error {
                                    code: "bad_frame".to_string(),
                                    message: err,
                                };
                                if !send_msg(&mut write_half, &state.telemetry, &msg).await {
                                    break;
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            snap_res = async {
                match battle_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                match snap_res {
                    Ok(msg) => {
                        let ended = matches!(msg, ServerMessage::BattleEnded { .. });
                        if !send_msg(&mut write_half, &state.telemetry, &msg).await {
                            break;
                        }
                        if ended {
                            battle_rx = None;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        // Drop old snapshots for slow clients; keep latest ticks flowing.
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        battle_rx = None;
                    }
                }
            }
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }

    // Cleanup player membership on disconnect
    if let Some((room_id, remaining)) = state.lobby.leave_room(player_id) {
        if remaining == 0 {
            if let Some(handle) = state.remove_battle(room_id) {
                handle.stop();
            }
        }
    }
    state.telemetry.on_connection_close();
}

async fn process_client_message(
    cmd: ClientMessage,
    player_id: u64,
    player_name: &mut String,
    state: &Arc<GatewayState>,
    write_half: &mut tokio::net::tcp::OwnedWriteHalf,
    battle_rx: &mut Option<broadcast::Receiver<ServerMessage>>,
) -> bool {
    match cmd {
        ClientMessage::Hello {
            player_name: new_name,
        } => {
            if !new_name.trim().is_empty() {
                *player_name = new_name;
            }
            send_msg(
                write_half,
                &state.telemetry,
                &ServerMessage::Welcome {
                    player_id,
                    player_name: player_name.clone(),
                },
            )
            .await
        }
        ClientMessage::Ping { seq, client_ts_ms } => {
            send_msg(
                write_half,
                &state.telemetry,
                &ServerMessage::Pong { seq, client_ts_ms },
            )
            .await
        }
        ClientMessage::ListRooms => {
            let rooms = state.lobby.list_rooms();
            send_msg(
                write_half,
                &state.telemetry,
                &ServerMessage::RoomList { rooms },
            )
            .await
        }
        ClientMessage::CreateRoom { name, max_players } => {
            let resp =
                match state
                    .lobby
                    .create_room(player_id, player_name.clone(), name, max_players)
                {
                    Ok(room) => ServerMessage::RoomState { room },
                    Err(message) => ServerMessage::Error {
                        code: "create_room_failed".to_string(),
                        message,
                    },
                };
            send_msg(write_half, &state.telemetry, &resp).await
        }
        ClientMessage::JoinRoom { room_id } => {
            let resp = match state
                .lobby
                .join_room(room_id, player_id, player_name.clone())
            {
                Ok(room) => ServerMessage::RoomState { room },
                Err(message) => ServerMessage::Error {
                    code: "join_room_failed".to_string(),
                    message,
                },
            };
            send_msg(write_half, &state.telemetry, &resp).await
        }
        ClientMessage::LeaveRoom => {
            *battle_rx = None;
            let resp = match state.lobby.leave_room(player_id) {
                Some((room_id, remaining)) => {
                    if remaining == 0 {
                        if let Some(handle) = state.remove_battle(room_id) {
                            handle.stop();
                        }
                    }
                    ServerMessage::LeftRoom { room_id }
                }
                None => ServerMessage::Error {
                    code: "not_in_room".to_string(),
                    message: "player is not in any room".to_string(),
                },
            };
            send_msg(write_half, &state.telemetry, &resp).await
        }
        ClientMessage::SetReady { ready } => {
            let resp = match state.lobby.set_ready(player_id, ready) {
                Ok(room) => ServerMessage::RoomState { room },
                Err(message) => ServerMessage::Error {
                    code: "set_ready_failed".to_string(),
                    message,
                },
            };
            send_msg(write_half, &state.telemetry, &resp).await
        }
        ClientMessage::StartBattle => match state.lobby.start_battle(player_id) {
            Ok((room_id, player_ids)) => {
                let tick_hz = state.config.tick_hz;
                let state_weak = Arc::downgrade(state);
                let on_finish = Arc::new(move |rid: u64| {
                    if let Some(st) = state_weak.upgrade() {
                        st.lobby.finish_battle(rid);
                        let _ = st.remove_battle(rid);
                    }
                });
                let (handle, _join) = spawn_gateway_battle_loop(
                    room_id,
                    player_ids,
                    tick_hz,
                    state.telemetry.clone(),
                    Some(on_finish),
                );
                *battle_rx = Some(handle.subscribe());
                state.insert_battle(room_id, handle);

                send_msg(
                    write_half,
                    &state.telemetry,
                    &ServerMessage::BattleStarted { room_id, tick_hz },
                )
                .await
            }
            Err(message) => {
                send_msg(
                    write_half,
                    &state.telemetry,
                    &ServerMessage::Error {
                        code: "start_battle_failed".to_string(),
                        message,
                    },
                )
                .await
            }
        },
        ClientMessage::BattleInput {
            seq,
            move_x,
            move_y,
            aim_angle,
            fire,
            skill_slot,
            target_id,
        } => {
            if let Some(room_id) = state.lobby.room_of_player(player_id) {
                if let Some(handle) = state.get_battle(room_id) {
                    if battle_rx.is_none() {
                        *battle_rx = Some(handle.subscribe());
                    }
                    let _ = handle.input_tx.try_send(PlayerInputCommand {
                        player_id,
                        seq,
                        move_x,
                        move_y,
                        aim_angle,
                        fire,
                        skill_slot,
                        target_id,
                        ..Default::default()
                    });
                    return true;
                }
            }
            send_msg(
                write_half,
                &state.telemetry,
                &ServerMessage::Error {
                    code: "no_active_battle".to_string(),
                    message: "player is not in an active battle".to_string(),
                },
            )
            .await
        }
        ClientMessage::GetTelemetry => {
            let snapshot = state.telemetry.snapshot();
            send_msg(
                write_half,
                &state.telemetry,
                &ServerMessage::TelemetryReport { snapshot },
            )
            .await
        }
    }
}
