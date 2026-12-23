use crate::protocol::{RoomBotSummary, RoomPlayerSummary, RoomStatus, RoomSummary};
use crate::telemetry::Telemetry;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Pre-warms `m6_asset_catalog.json` bot external-id table in the background at server startup
/// so the first room creation never stalls waiting for JSON parsing.
pub fn prewarm_bot_external_ids() {
    let _ = bot_external_id_for(10000001, 1);
}

/// Resolves the authoritative HTML5 battle `external_id` for AI bots from `m6_asset_catalog.json`
/// (`tanks[tank_id].botExternalByLevel[level]`) so tanks like Natsu (`10000090` -> `723`) never render invisibly.
pub(crate) fn bot_external_id_for(tank_id: u32, level: u8) -> u32 {
    static MAP: OnceLock<HashMap<(u32, u8), u32>> = OnceLock::new();
    let table = MAP.get_or_init(|| {
        let mut out = HashMap::new();
        let cat_path = crate::preview_proxy::www_root_from_env()
            .join("html5")
            .join("m6_asset_catalog.json");
        if let Ok(raw) = std::fs::read_to_string(&cat_path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(tanks) = v.get("tanks").and_then(|t| t.as_object()) {
                    for (tid_s, tval) in tanks {
                        if let Ok(tid) = tid_s.parse::<u32>() {
                            if let Some(bm) =
                                tval.get("botExternalByLevel").and_then(|x| x.as_object())
                            {
                                for (lv_s, ext_v) in bm {
                                    if let (Ok(lv), Some(ext)) =
                                        (lv_s.parse::<u8>(), ext_v.as_u64())
                                    {
                                        if ext > 0 {
                                            out.insert((tid, lv), ext as u32);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        out
    });
    let raw = table
        .get(&(tank_id, level))
        .or_else(|| table.get(&(tank_id, 1)))
        .copied()
        .unwrap_or(0);
    let sanitized = crate::tank_skins::sanitize_external_id(tank_id as i64, raw);
    if sanitized > 0 {
        sanitized
    } else {
        crate::tank_skins::tier_for_level(tank_id as i64, level)
    }
}

/// Abstract monotonic clock so lobby expiration can be tested deterministically without sleeping.
pub trait Clock: Send + Sync + 'static {
    fn now_ms(&self) -> u64;
}

/// Real monotonic clock anchored at process start.
#[derive(Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        self.origin.elapsed().as_millis().min(u64::MAX as u128) as u64
    }
}

/// Deterministic manual clock for unit & simulation tests.
#[derive(Debug, Default)]
pub struct ManualClock {
    now_ms: AtomicU64,
}

impl ManualClock {
    pub fn new(initial_ms: u64) -> Self {
        Self {
            now_ms: AtomicU64::new(initial_ms),
        }
    }

    pub fn advance(&self, delta: Duration) {
        let add = delta.as_millis().min(u64::MAX as u128) as u64;
        self.now_ms.fetch_add(add, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.now_ms.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone)]
pub struct LobbyPlayer {
    pub player_id: u64,
    pub player_name: String,
    pub ready: bool,
    pub camp: u8,
}

#[derive(Debug, Clone)]
pub struct Room {
    pub room_id: u64,
    pub name: String,
    pub host_id: u64,
    pub status: RoomStatus,
    pub max_players: usize,
    pub players: Vec<LobbyPlayer>,
    pub bots: Vec<RoomBotSummary>,
    pub revision: u64,
    pub map_id: u32,
    pub mode: u8,
    pub next_bot_seq: u64,
    pub created_at_ms: u64,
    pub last_activity_ms: u64,
}

impl Room {
    pub fn summary(&self) -> RoomSummary {
        RoomSummary {
            room_id: self.room_id,
            name: self.name.clone(),
            host_id: self.host_id,
            status: self.status.clone(),
            max_players: self.max_players,
            players: self
                .players
                .iter()
                .map(|p| RoomPlayerSummary {
                    player_id: p.player_id,
                    player_name: p.player_name.clone(),
                    ready: p.ready,
                    camp: p.camp,
                })
                .collect(),
            bots: self.bots.clone(),
            revision: self.revision,
            map_id: self.map_id,
            mode: self.mode,
        }
    }
}

#[derive(Debug)]
struct LobbyState {
    next_room_id: u64,
    rooms: HashMap<u64, Room>,
    player_to_room: HashMap<u64, u64>,
}

pub struct LobbyManager {
    state: Mutex<LobbyState>,
    clock: Arc<dyn Clock>,
    room_ttl_ms: u64,
    max_rooms: usize,
    default_max_players: usize,
    telemetry: Arc<Telemetry>,
}

impl LobbyManager {
    pub fn new(
        clock: Arc<dyn Clock>,
        room_ttl: Duration,
        max_rooms: usize,
        default_max_players: usize,
        telemetry: Arc<Telemetry>,
    ) -> Self {
        Self {
            state: Mutex::new(LobbyState {
                next_room_id: 100_001,
                rooms: HashMap::new(),
                player_to_room: HashMap::new(),
            }),
            clock,
            room_ttl_ms: room_ttl.as_millis().max(1) as u64,
            max_rooms,
            default_max_players,
            telemetry,
        }
    }

    pub fn create_room(
        &self,
        host_id: u64,
        host_name: String,
        name: String,
        max_players: Option<usize>,
    ) -> Result<RoomSummary, String> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        if st.player_to_room.contains_key(&host_id) {
            return Err("player is already in a room".to_string());
        }
        if st.rooms.len() >= self.max_rooms {
            return Err("max room capacity reached".to_string());
        }

        let cap = max_players
            .unwrap_or(self.default_max_players)
            .clamp(1, self.default_max_players);
        let now = self.clock.now_ms();
        let room_id = st.next_room_id;
        st.next_room_id += 1;

        let room = Room {
            room_id,
            name: if name.trim().is_empty() {
                format!("Room-{}", room_id)
            } else {
                name
            },
            host_id,
            status: RoomStatus::Waiting,
            max_players: cap,
            players: vec![LobbyPlayer {
                player_id: host_id,
                player_name: host_name,
                ready: false,
                camp: 1,
            }],
            bots: Vec::new(),
            revision: 1,
            map_id: 12,
            mode: 1,
            next_bot_seq: 1,
            created_at_ms: now,
            last_activity_ms: now,
        };

        let summary = room.summary();
        st.rooms.insert(room_id, room);
        st.player_to_room.insert(host_id, room_id);
        self.telemetry.set_active_rooms(st.rooms.len());
        Ok(summary)
    }

    pub fn join_room(
        &self,
        room_id: u64,
        player_id: u64,
        player_name: String,
    ) -> Result<RoomSummary, String> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        if st.player_to_room.contains_key(&player_id) {
            return Err("player is already in a room".to_string());
        }
        let now = self.clock.now_ms();
        let room = st
            .rooms
            .get_mut(&room_id)
            .ok_or_else(|| format!("room {} not found", room_id))?;

        if room.status != RoomStatus::Waiting {
            return Err("room is not accepting new players".to_string());
        }
        if room.players.len() >= room.max_players {
            return Err("room is full".to_string());
        }

        let assigned_camp = if room.mode == 4 || (room.mode == 9 && room.max_players <= 5) {
            1
        } else {
            let c1 = room.players.iter().filter(|p| p.camp == 1).count();
            let c2 = room.players.iter().filter(|p| p.camp == 2).count();
            if c1 <= c2 {
                1
            } else {
                2
            }
        };
        room.players.push(LobbyPlayer {
            player_id,
            player_name,
            ready: false,
            camp: assigned_camp,
        });
        room.revision += 1;
        room.last_activity_ms = now;
        let summary = room.summary();
        st.player_to_room.insert(player_id, room_id);
        Ok(summary)
    }

    /// Removes a player from their current room. Returns `(room_id, remaining_players_count)`.
    pub fn leave_room(&self, player_id: u64) -> Option<(u64, usize)> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let room_id = st.player_to_room.remove(&player_id)?;
        let now = self.clock.now_ms();

        let mut remove_room = false;
        let mut remaining = 0;

        if let Some(room) = st.rooms.get_mut(&room_id) {
            room.players.retain(|p| p.player_id != player_id);
            room.last_activity_ms = now;
            remaining = room.players.len();
            if remaining == 0 {
                remove_room = true;
            } else if room.host_id == player_id {
                room.host_id = room.players[0].player_id;
            }
        }

        if remove_room {
            st.rooms.remove(&room_id);
            self.telemetry.set_active_rooms(st.rooms.len());
        }

        Some((room_id, remaining))
    }

    pub fn set_ready(&self, player_id: u64, ready: bool) -> Result<RoomSummary, String> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let room_id = *st
            .player_to_room
            .get(&player_id)
            .ok_or_else(|| "player is not in a room".to_string())?;
        let now = self.clock.now_ms();
        let room = st
            .rooms
            .get_mut(&room_id)
            .ok_or_else(|| "room not found".to_string())?;

        if room.status == RoomStatus::Finished {
            room.status = RoomStatus::Waiting;
            for p in room.players.iter_mut() {
                p.ready = false;
            }
        }
        if room.status != RoomStatus::Waiting {
            return Err("cannot change ready state outside waiting lobby".to_string());
        }
        if let Some(p) = room.players.iter_mut().find(|p| p.player_id == player_id) {
            p.ready = ready;
            room.revision += 1;
            room.last_activity_ms = now;
        }
        Ok(room.summary())
    }

    /// Adds an AI bot to `camp` (1 or 2) in the player's room (host only).
    pub fn add_bot(
        &self,
        requester_id: u64,
        camp: u8,
        tank_level: u8,
    ) -> Result<RoomSummary, String> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let room_id = *st
            .player_to_room
            .get(&requester_id)
            .ok_or_else(|| "Bạn chưa ở trong phòng.".to_string())?;
        let now = self.clock.now_ms();
        let room = st
            .rooms
            .get_mut(&room_id)
            .ok_or_else(|| "Không tìm thấy phòng.".to_string())?;
        if room.host_id != requester_id {
            return Err("Chỉ chủ phòng mới có thể thêm bot.".to_string());
        }
        let target_camp = if camp == 2 { 2 } else { 1 };
        let (slot_start, slot_end) = if target_camp == 1 {
            (0usize, 5usize)
        } else {
            (5, 10)
        };
        let humans_in_camp = room
            .players
            .iter()
            .filter(|p| p.camp == target_camp)
            .count();
        let bots_in_camp = room.bots.iter().filter(|b| b.camp == target_camp).count();
        if humans_in_camp + bots_in_camp >= 5 {
            return Err(format!("Phe {} đã đủ 5 vị trí.", target_camp));
        }

        // Find first free slot in [slot_start..slot_end)
        let mut used_slots = std::collections::HashSet::new();
        let mut h_idx = slot_start;
        for p in &room.players {
            if p.camp == target_camp && h_idx < slot_end {
                used_slots.insert(h_idx);
                h_idx += 1;
            }
        }
        for b in &room.bots {
            if b.camp == target_camp {
                used_slots.insert(b.slot);
            }
        }
        let slot = (slot_start..slot_end)
            .find(|s| !used_slots.contains(s))
            .ok_or_else(|| format!("Phe {} không còn chỗ trống.", target_camp))?;

        let seq = room.next_bot_seq;
        room.next_bot_seq += 1;
        let catalog = crate::fixtures::GameCatalog::shared();
        let ai_ready: Vec<u32> = crate::engine::bot::BOT_AI_TANKS
            .into_iter()
            .filter(|id| {
                crate::engine::kits::is_ported(*id as i64) && catalog.tanks.contains_key(id)
            })
            .collect();
        let pool: Vec<u32> = if !ai_ready.is_empty() {
            ai_ready
        } else {
            catalog.starter_garage_tanks().to_vec()
        };
        let used: std::collections::HashSet<u32> = room.bots.iter().map(|b| b.tank_id).collect();
        let fresh: Vec<u32> = pool
            .iter()
            .copied()
            .filter(|id| !used.contains(id))
            .collect();
        let base_choices: &[u32] = if !fresh.is_empty() { &fresh } else { &pool };

        // Balance team roles (DPS / Tank / Support) symmetrically across camps so
        // neither side ends up stacked with supports/tanks while the other gets all DPS.
        let count_roles = |camp_id: u8| -> (usize, usize, usize) {
            let mut dps = 0usize;
            let mut tank = 0usize;
            let mut sup = 0usize;
            for b in room.bots.iter().filter(|b| b.camp == camp_id) {
                match crate::engine::bot::bot_tank_role(b.tank_id) {
                    crate::engine::bot::BotRole::Dps => dps += 1,
                    crate::engine::bot::BotRole::Tank => tank += 1,
                    crate::engine::bot::BotRole::Support => sup += 1,
                }
            }
            (dps, tank, sup)
        };
        let other_camp = if target_camp == 1 { 2 } else { 1 };
        let (my_dps, my_tanks, my_sups) = count_roles(target_camp);
        let (_other_dps, other_tanks, other_sups) = count_roles(other_camp);
        let my_total = my_dps + my_tanks + my_sups;

        let role_filtered: Vec<u32> = if other_tanks > my_tanks && my_tanks < 2 {
            base_choices
                .iter()
                .copied()
                .filter(|&id| {
                    crate::engine::bot::bot_tank_role(id) == crate::engine::bot::BotRole::Tank
                })
                .collect()
        } else if other_sups > my_sups && my_sups < 1 {
            base_choices
                .iter()
                .copied()
                .filter(|&id| {
                    crate::engine::bot::bot_tank_role(id) == crate::engine::bot::BotRole::Support
                })
                .collect()
        } else if my_tanks == 0 && my_total >= 2 {
            base_choices
                .iter()
                .copied()
                .filter(|&id| {
                    crate::engine::bot::bot_tank_role(id) == crate::engine::bot::BotRole::Tank
                })
                .collect()
        } else {
            base_choices
                .iter()
                .copied()
                .filter(|&id| match crate::engine::bot::bot_tank_role(id) {
                    crate::engine::bot::BotRole::Support => my_sups < 1,
                    crate::engine::bot::BotRole::Tank => my_tanks < 2,
                    crate::engine::bot::BotRole::Dps => true,
                })
                .collect()
        };
        let choices: &[u32] = if !role_filtered.is_empty() {
            &role_filtered
        } else {
            base_choices
        };
        let tank_id = if choices.is_empty() {
            10000001
        } else {
            use rand::Rng;
            let idx = rand::thread_rng().gen_range(0..choices.len());
            choices[idx]
        };
        let tank_name = catalog
            .tanks
            .get(&tank_id)
            .map(|t| t.name.as_str())
            .unwrap_or("Bot");
        // All bots spawn at uniform LV 5 so both teams stay balanced with players
        let _ = tank_level;
        let clamped_lv = 5u8;
        let bot = RoomBotSummary {
            bot_id: 1_900_000_000 + room_id * 100 + seq,
            name: format!("Bot {} #{}", tank_name, seq),
            camp: target_camp,
            slot,
            tank_id,
            tank_level: clamped_lv,
            external_id: bot_external_id_for(tank_id, clamped_lv),
        };
        room.bots.push(bot);
        room.revision += 1;
        room.last_activity_ms = now;
        Ok(room.summary())
    }

    /// Gives a bot the tank it locked in the Ranked draft; returns the look it will use.
    pub fn set_bot_tank(&self, room_id: u64, bot_id: u64, tank_id: u32) -> Option<u32> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let room = st.rooms.get_mut(&room_id)?;
        let bot = room.bots.iter_mut().find(|b| b.bot_id == bot_id)?;
        let catalog = crate::fixtures::GameCatalog::shared();
        let name = catalog.tanks.get(&tank_id).map_or("Bot", |t| t.name.as_str());
        bot.name = format!("Bot {} #{}", name, bot_id % 100);
        bot.tank_id = tank_id;
        bot.external_id = bot_external_id_for(tank_id, bot.tank_level);
        let external = bot.external_id;
        room.revision += 1;
        Some(external)
    }

    /// Replaces any Ranked bot tank that collides with `banned` or with a teammate's tank on the
    /// same camp (human or earlier bot) so a Ranked team never starts with two identical tanks.
    pub fn dedupe_ranked_bot_tanks(
        &self,
        room_id: u64,
        banned: &std::collections::HashSet<u32>,
        human_tanks_by_camp: &std::collections::HashMap<u8, std::collections::HashSet<u32>>,
    ) {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let Some(room) = st.rooms.get_mut(&room_id) else {
            return;
        };
        let catalog = crate::fixtures::GameCatalog::shared();
        let all_pool: Vec<u32> = catalog
            .tanks
            .keys()
            .copied()
            .filter(|&id| {
                crate::engine::kits::is_ported(id as i64) && crate::engine::bot::has_bot_ai(id)
            })
            .collect();
        let mut used_by_camp: std::collections::HashMap<u8, std::collections::HashSet<u32>> =
            human_tanks_by_camp.clone();
        let mut changed = false;
        for bot in &mut room.bots {
            let camp_used = used_by_camp.entry(bot.camp).or_default();
            if !banned.contains(&bot.tank_id) && camp_used.insert(bot.tank_id) {
                continue;
            }
            let replacement = all_pool
                .iter()
                .copied()
                .find(|id| !banned.contains(id) && !camp_used.contains(id))
                .or_else(|| all_pool.iter().copied().find(|id| !camp_used.contains(id)));
            if let Some(new_tid) = replacement {
                camp_used.insert(new_tid);
                let seq = bot.bot_id % 100;
                let tank_name = catalog
                    .tanks
                    .get(&new_tid)
                    .map(|t| t.name.as_str())
                    .unwrap_or("Bot");
                bot.tank_id = new_tid;
                bot.external_id = bot_external_id_for(new_tid, bot.tank_level);
                bot.name = format!("Bot {} #{}", tank_name, seq);
                changed = true;
            }
        }
        if changed {
            room.revision += 1;
        }
    }

    /// Removes an AI bot from the player's room (host only).
    pub fn remove_bot(
        &self,
        requester_id: u64,
        expected_bot_id: u64,
    ) -> Result<RoomSummary, String> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let room_id = *st
            .player_to_room
            .get(&requester_id)
            .ok_or_else(|| "Bạn chưa ở trong phòng.".to_string())?;
        let now = self.clock.now_ms();
        let room = st
            .rooms
            .get_mut(&room_id)
            .ok_or_else(|| "Không tìm thấy phòng.".to_string())?;
        if room.host_id != requester_id {
            return Err("Chỉ chủ phòng mới có thể xóa bot.".to_string());
        }
        let before = room.bots.len();
        room.bots.retain(|b| b.bot_id != expected_bot_id);
        if room.bots.len() == before {
            return Err("Không tìm thấy bot cần xóa.".to_string());
        }
        room.revision += 1;
        room.last_activity_ms = now;
        Ok(room.summary())
    }

    /// Switches a player's camp between 1 and 2.
    pub fn switch_camp(
        &self,
        player_id: u64,
        target_camp: Option<u8>,
    ) -> Result<RoomSummary, String> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let room_id = *st
            .player_to_room
            .get(&player_id)
            .ok_or_else(|| "Bạn chưa ở trong phòng.".to_string())?;
        let now = self.clock.now_ms();
        let room = st
            .rooms
            .get_mut(&room_id)
            .ok_or_else(|| "Không tìm thấy phòng.".to_string())?;
        let cur_camp = room
            .players
            .iter()
            .find(|p| p.player_id == player_id)
            .map(|p| p.camp)
            .unwrap_or(1);
        let next_camp = match target_camp {
            Some(1) => 1,
            Some(2) => 2,
            _ => {
                if cur_camp == 1 {
                    2
                } else {
                    1
                }
            }
        };
        let occupied = room.players.iter().filter(|p| p.camp == next_camp).count()
            + room.bots.iter().filter(|b| b.camp == next_camp).count();
        if next_camp != cur_camp && occupied >= 5 {
            return Err(format!("Phe {} đã đủ 5 vị trí.", next_camp));
        }
        if let Some(p) = room.players.iter_mut().find(|p| p.player_id == player_id) {
            p.camp = next_camp;
        }
        room.revision += 1;
        room.last_activity_ms = now;
        Ok(room.summary())
    }

    /// Changes the room's map ID (host only).
    pub fn set_room_map(&self, requester_id: u64, map_id: u32) -> Result<RoomSummary, String> {
        self.set_room_map_config(requester_id, map_id, None, None)
    }

    /// Applies an authoritative map config (see [`room_map_config`]) to the requester's room.
    pub fn set_room_map_config(
        &self,
        requester_id: u64,
        map_id: u32,
        mode: Option<u8>,
        name: Option<String>,
    ) -> Result<RoomSummary, String> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let room_id = *st
            .player_to_room
            .get(&requester_id)
            .ok_or_else(|| "Bạn chưa ở trong phòng.".to_string())?;
        let now = self.clock.now_ms();
        let room = st
            .rooms
            .get_mut(&room_id)
            .ok_or_else(|| "Không tìm thấy phòng.".to_string())?;
        if room.host_id != requester_id {
            return Err("Chỉ chủ phòng mới có thể đổi bản đồ.".to_string());
        }
        if room.status == RoomStatus::Finished {
            room.status = RoomStatus::Waiting;
        }
        room.map_id = map_id;
        if let Some(m) = mode {
            room.mode = m;
        }
        if let Some(n) = name {
            room.name = n;
        }
        for p in room.players.iter_mut() {
            if p.player_id != room.host_id {
                p.ready = false;
            }
        }
        room.revision += 1;
        room.last_activity_ms = now;
        Ok(room.summary())
    }

    /// Transfers host ownership of `room_id` to `new_host_id` (if present in the room)
    /// and optionally restores the room's display name.
    pub fn set_room_host(
        &self,
        room_id: u64,
        new_host_id: u64,
        new_name: Option<String>,
    ) -> Option<RoomSummary> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let now = self.clock.now_ms();
        let room = st.rooms.get_mut(&room_id)?;
        if !room.players.iter().any(|p| p.player_id == new_host_id) {
            return None;
        }
        room.host_id = new_host_id;
        if let Some(name) = new_name {
            if !name.trim().is_empty() {
                room.name = name;
            }
        }
        room.revision += 1;
        room.last_activity_ms = now;
        Some(room.summary())
    }

    /// Marks the room as `InBattle` if the caller is the host and all players are ready.
    /// Returns `(room_id, player_ids)`.
    pub fn start_battle(&self, requester_id: u64) -> Result<(u64, Vec<u64>), String> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let room_id = *st
            .player_to_room
            .get(&requester_id)
            .ok_or_else(|| "player is not in a room".to_string())?;
        let now = self.clock.now_ms();
        let room = st
            .rooms
            .get_mut(&room_id)
            .ok_or_else(|| "room not found".to_string())?;

        if room.host_id != requester_id {
            return Err("only the room host can start the battle".to_string());
        }
        if room.status != RoomStatus::Waiting {
            return Err("room is not in waiting state".to_string());
        }
        if room.players.is_empty() {
            return Err("room has no players".to_string());
        }
        if !room.players.iter().all(|p| p.ready) {
            return Err("all players must be ready before starting battle".to_string());
        }

        room.status = RoomStatus::InBattle;
        room.last_activity_ms = now;
        let player_ids = room.players.iter().map(|p| p.player_id).collect();
        Ok((room_id, player_ids))
    }

    pub fn finish_battle(&self, room_id: u64) {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let now = self.clock.now_ms();
        if let Some(room) = st.rooms.get_mut(&room_id) {
            room.status = RoomStatus::Finished;
            room.last_activity_ms = now;
        }
    }

    /// Restore an active `InBattle` room on server startup from an L8 persisted match checkpoint.
    pub fn restore_battle_room(
        &self,
        room_id: u64,
        map_id: u32,
        humans: Vec<(u64, String, u8)>,
        bots: Vec<(u64, String, u32, u8)>,
    ) {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        if st.rooms.contains_key(&room_id) {
            return;
        }
        if st.next_room_id <= room_id {
            st.next_room_id = room_id + 1;
        }
        let now = self.clock.now_ms();
        let host_id = humans.first().map(|h| h.0).unwrap_or(0);
        let players: Vec<LobbyPlayer> = humans
            .iter()
            .map(|(pid, name, camp)| LobbyPlayer {
                player_id: *pid,
                player_name: name.clone(),
                ready: true,
                camp: *camp,
            })
            .collect();
        let room_bots: Vec<RoomBotSummary> = bots
            .into_iter()
            .enumerate()
            .map(|(idx, (bid, name, tank_id, camp))| RoomBotSummary {
                bot_id: bid,
                name,
                camp,
                slot: idx,
                tank_id,
                tank_level: 5,
                external_id: 0,
            })
            .collect();
        for (pid, _, _) in &humans {
            st.player_to_room.insert(*pid, room_id);
        }
        let room = Room {
            room_id,
            name: format!("Recovered #{}", room_id),
            host_id,
            status: RoomStatus::InBattle,
            max_players: (players.len() + room_bots.len()).max(2),
            players,
            bots: room_bots,
            revision: 1,
            map_id,
            mode: 1,
            next_bot_seq: 100,
            created_at_ms: now,
            last_activity_ms: now,
        };
        st.rooms.insert(room_id, room);
        self.telemetry.set_active_rooms(st.rooms.len());
    }

    /// C613 ExitBattleEnd: the player goes back to their room's waiting phase after the
    /// settlement screen (ready flags cleared, like Python's post-match room retire).
    pub fn return_to_room(&self, player_id: u64) -> Option<RoomSummary> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let room_id = *st.player_to_room.get(&player_id)?;
        let now = self.clock.now_ms();
        let room = st.rooms.get_mut(&room_id)?;
        if room.status == RoomStatus::InBattle {
            return None;
        }
        if room.status == RoomStatus::Finished {
            room.status = RoomStatus::Waiting;
            for p in room.players.iter_mut() {
                p.ready = false;
            }
            room.revision += 1;
        }
        room.last_activity_ms = now;
        Some(room.summary())
    }

    /// Refreshes the idle timer of the player's room (called for every frame they send).
    pub fn touch_player(&self, player_id: u64) {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let Some(&room_id) = st.player_to_room.get(&player_id) else {
            return;
        };
        let now = self.clock.now_ms();
        if let Some(room) = st.rooms.get_mut(&room_id) {
            room.last_activity_ms = now;
        }
    }

    pub fn room_of_player(&self, player_id: u64) -> Option<u64> {
        let st = self.state.lock().expect("lobby mutex poisoned");
        st.player_to_room.get(&player_id).copied()
    }

    /// The player's room and camp, `(0, 0)` when they are in no room.
    pub fn seat_of_player(&self, player_id: u64) -> (u64, u8) {
        let st = self.state.lock().expect("lobby mutex poisoned");
        let Some(room) = st.player_to_room.get(&player_id).and_then(|id| st.rooms.get(id)) else {
            return (0, 0);
        };
        let camp = room.players.iter().find(|p| p.player_id == player_id).map_or(0, |p| p.camp);
        (room.room_id, camp)
    }

    pub fn list_rooms(&self) -> Vec<RoomSummary> {
        let st = self.state.lock().expect("lobby mutex poisoned");
        let mut rooms: Vec<RoomSummary> = st.rooms.values().map(Room::summary).collect();
        rooms.sort_by_key(|r| r.room_id);
        rooms
    }

    /// Reaps rooms that are idle past `room_ttl` (in Waiting or Finished state) or empty.
    /// Returns the list of reaped room IDs.
    pub fn cleanup_stale_rooms(&self) -> Vec<u64> {
        let mut st = self.state.lock().expect("lobby mutex poisoned");
        let now = self.clock.now_ms();

        let expired_ids: Vec<u64> = st
            .rooms
            .iter()
            .filter_map(|(&id, room)| {
                let idle_ms = now.saturating_sub(room.last_activity_ms);
                let is_empty = room.players.is_empty();
                let is_stale_waiting_or_finished =
                    matches!(room.status, RoomStatus::Waiting | RoomStatus::Finished)
                        && idle_ms >= self.room_ttl_ms;
                if is_empty || is_stale_waiting_or_finished {
                    Some(id)
                } else {
                    None
                }
            })
            .collect();

        for &id in &expired_ids {
            if let Some(room) = st.rooms.remove(&id) {
                for p in room.players {
                    st.player_to_room.remove(&p.player_id);
                }
            }
        }

        if !expired_ids.is_empty() {
            self.telemetry.set_active_rooms(st.rooms.len());
            self.telemetry
                .add_expired_rooms_reaped(expired_ids.len() as u64);
        }

        expired_ids
    }

    /// Spawns a background task that periodically cleans up stale/hanging rooms.
    pub fn spawn_reaper(
        self: &Arc<Self>,
        interval: Duration,
        mut shutdown_rx: watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<()> {
        let lobby = Arc::clone(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        let _ = lobby.cleanup_stale_rooms();
                    }
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() || *shutdown_rx.borrow() {
                            break;
                        }
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_room_cleanup_with_manual_clock() {
        let clock = Arc::new(ManualClock::new(1_000));
        let telemetry = Arc::new(Telemetry::new());
        let lobby = LobbyManager::new(
            clock.clone(),
            Duration::from_secs(30),
            10,
            4,
            telemetry.clone(),
        );

        let r1 = lobby
            .create_room(1, "alice".into(), "Alpha".into(), Some(2))
            .unwrap();
        let r2 = lobby
            .create_room(2, "bob".into(), "Beta".into(), Some(2))
            .unwrap();
        assert_eq!(lobby.list_rooms().len(), 2);

        // Advance 20s and touch r2 by setting ready; r1 remains idle.
        clock.advance(Duration::from_secs(20));
        lobby.set_ready(2, true).unwrap();

        // Advance another 15s (r1 idle=35s >= 30s, r2 idle=15s < 30s).
        clock.advance(Duration::from_secs(15));
        let reaped = lobby.cleanup_stale_rooms();
        assert_eq!(reaped, vec![r1.room_id]);

        let remaining = lobby.list_rooms();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].room_id, r2.room_id);
        assert_eq!(telemetry.snapshot().expired_rooms_reaped, 1);
        assert_eq!(telemetry.snapshot().active_rooms, 1);
    }

    #[test]
    fn room_lifecycle_ready_start_and_host_transfer() {
        let clock = Arc::new(ManualClock::new(0));
        let telemetry = Arc::new(Telemetry::new());
        let lobby = LobbyManager::new(clock, Duration::from_secs(60), 10, 4, telemetry);

        let room = lobby
            .create_room(10, "host".into(), "Match".into(), Some(4))
            .unwrap();
        lobby.join_room(room.room_id, 11, "guest".into()).unwrap();

        // Cannot start while not all ready
        assert!(lobby.start_battle(10).is_err());

        lobby.set_ready(10, true).unwrap();
        assert!(lobby.start_battle(10).is_err());

        lobby.set_ready(11, true).unwrap();
        // Guest cannot start
        assert!(lobby.start_battle(11).is_err());

        // Host can start
        let (started_id, players) = lobby.start_battle(10).unwrap();
        assert_eq!(started_id, room.room_id);
        assert_eq!(players, vec![10, 11]);

        // Host leaves -> guest becomes host
        let (_, remaining) = lobby.leave_room(10).unwrap();
        assert_eq!(remaining, 1);
        assert_eq!(lobby.list_rooms()[0].host_id, 11);

        // Last player leaves -> room removed automatically
        let (_, remaining2) = lobby.leave_room(11).unwrap();
        assert_eq!(remaining2, 0);
        assert!(lobby.list_rooms().is_empty());
    }
}

/// Authoritative PvP map table — mirrors `MODE_MAPS` in `server/bot_setup.py`.
pub const MODE_MAPS: &[(&str, u32)] = &[
    ("escort_bomb", 70),
    ("death_city", 40),
    ("death_mine", 30),
    ("base_polar", 169),
    ("base_ruins", 14),
    ("base_mineral", 12),
    ("base_town", 50),
    ("pk_mine", 36),
    ("pk_fortress", 35),
    ("pk_polar", 34),
    ("pk_lightning", 21),
    ("pk_fastfood", 17),
    ("pk_snow", 4),
    ("pk_maya", 1),
    ("occupy_quicksand", 170),
    ("occupy_military", 37),
    ("occupy_freight", 10),
    ("occupy_tomb", 9),
    ("occupy_desert", 7),
    ("pk_robo", 19),
    ("pk_cow", 20),
    ("pk_totem", 18),
    ("test", 101),
    ("test_desert", 7),
];

/// Resolved room map metadata (`room_map_config` in `server/bot_setup.py`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomMapConfig {
    pub map_id: u32,
    pub mode: u8,
    pub room_type: u8,
    pub name: String,
    pub setup_mode: String,
}

/// Resolves a PvP map key into `(map_id, mode, room_type, name)` exactly like Python.
pub fn room_map_config(mode_key: &str) -> Result<RoomMapConfig, String> {
    let invalid = || "Bản đồ không hợp lệ cho phòng đấu.".to_string();
    if mode_key == "test" || mode_key == "test_desert" {
        return Err(invalid());
    }
    let map_id = MODE_MAPS
        .iter()
        .find(|(k, _)| *k == mode_key)
        .map(|(_, v)| *v)
        .ok_or_else(invalid)?;
    let mk = |mode: u8, name: String| RoomMapConfig {
        map_id,
        mode,
        room_type: 2,
        name,
        setup_mode: mode_key.to_string(),
    };
    if matches!(map_id, 7 | 9 | 10 | 37 | 170) {
        let title = match mode_key {
            "occupy_desert" => "Việt Dã",
            "occupy_tomb" => "Cổ Mộ",
            "occupy_freight" => "Trung Tâm Vận Chuyển",
            "occupy_military" => "Quân Khu Tử Thần",
            _ => "Vùng Cát Lún",
        };
        return Ok(mk(2, format!("Chiếm cờ {} - 1.000 điểm / 10 phút", title)));
    }
    match mode_key {
        "escort_bomb" => {
            return Ok(RoomMapConfig {
                map_id: 70,
                ..mk(1, "Hộ tống xe bom - về đích / 15 phút".into())
            })
        }
        "death_city" => {
            return Ok(RoomMapConfig {
                map_id: 40,
                ..mk(4, "Sinh Tử Thành Tận Thế - thắng 2 vòng".into())
            })
        }
        "death_mine" => {
            return Ok(RoomMapConfig {
                map_id: 30,
                ..mk(4, "Sinh Tử Mỏ Khoáng Sụp Đổ - thắng 2 vòng".into())
            })
        }
        "base_town" | "base_mineral" | "base_ruins" | "base_polar" => {
            let title = match mode_key {
                "base_town" => "Thị Trấn Ánh Dương",
                "base_mineral" => "Tranh Đoạt Tinh Khoáng",
                "base_ruins" => "Di Tích Maya",
                _ => "Địa Cực Dota",
            };
            return Ok(mk(1, format!("Phá nhà {} - 15 phút", title)));
        }
        _ => {}
    }
    let title = match mode_key {
        "pk_mine" => "Khu Mỏ Phóng Xạ",
        "pk_fortress" => "Pháo Đài Không Gian",
        "pk_polar" => "Tiền Đồn Cực Địa",
        "pk_lightning" => "Điện Chớp Sấm Rền",
        "pk_fastfood" => "Quán Ăn Vui Vẻ",
        "pk_snow" => "Băng Thiên Tuyết Địa",
        "pk_maya" => "Lời Tiên Tri Maya",
        "pk_robo" => "Robo",
        "pk_cow" => "Dắt bò",
        "pk_totem" => "Vật Tổ",
        _ => return Err(invalid()),
    };
    let duration = if matches!(mode_key, "pk_totem" | "pk_polar") {
        "3 phút 30 giây"
    } else {
        "4 phút"
    };
    Ok(mk(3, format!("PK {} - 25 điểm / {}", title, duration)))
}

#[cfg(test)]
mod room_map_config_tests {
    use super::*;

    #[test]
    fn matches_python_bot_setup_room_map_config() {
        let c = room_map_config("pk_robo").unwrap();
        assert_eq!((c.map_id, c.mode, c.room_type), (19, 3, 2));
        assert_eq!(c.name, "PK Robo - 25 điểm / 4 phút");
        let c = room_map_config("occupy_tomb").unwrap();
        assert_eq!((c.map_id, c.mode), (9, 2));
        let c = room_map_config("base_mineral").unwrap();
        assert_eq!((c.map_id, c.mode), (12, 1));
        assert_eq!(c.name, "Phá nhà Tranh Đoạt Tinh Khoáng - 15 phút");
        assert_eq!(room_map_config("death_mine").unwrap().map_id, 30);
        assert_eq!(
            room_map_config("pk_polar").unwrap().name,
            "PK Tiền Đồn Cực Địa - 25 điểm / 3 phút 30 giây"
        );
        assert!(room_map_config("test").is_err());
        assert!(room_map_config("nope").is_err());
    }

    #[test]
    fn add_bot_only_rolls_from_39_bot_ai_tanks() {
        assert_eq!(crate::engine::bot::BOT_AI_TANKS.len(), 39);
        for w in crate::engine::bot::BOT_AI_TANKS.windows(2) {
            assert!(w[0] < w[1], "BOT_AI_TANKS must stay strictly sorted");
        }
        for &id in &crate::engine::bot::BOT_AI_TANKS {
            assert!(
                crate::engine::kits::is_ported(id as i64),
                "BOT_AI_TANKS contains unported tank {}",
                id
            );
            assert!(crate::engine::bot::has_bot_ai(id));
        }
        let clock = Arc::new(SystemClock::new());
        let lobby = LobbyManager::new(
            clock,
            Duration::from_secs(600),
            64,
            10,
            Arc::new(Telemetry::default()),
        );
        for trial in 0..10u64 {
            let host = 100 + trial;
            let _ = lobby.create_room(host, format!("Host{}", trial), "Test".into(), Some(10));
            for camp in [1u8, 2u8] {
                for _ in 0..4 {
                    let _ = lobby.add_bot(host, camp, 5);
                }
            }
            let room = lobby
                .list_rooms()
                .into_iter()
                .find(|r| r.host_id == host)
                .unwrap();
            assert!(!room.bots.is_empty());
            for b in &room.bots {
                assert!(
                    crate::engine::bot::has_bot_ai(b.tank_id),
                    "bot rolled tank {} without AI",
                    b.tank_id
                );
                assert_eq!(b.tank_level, 5, "all bots must spawn at uniform LV 5");
            }
            for camp_id in [1u8, 2u8] {
                let sups = room
                    .bots
                    .iter()
                    .filter(|b| {
                        b.camp == camp_id
                            && crate::engine::bot::bot_tank_role(b.tank_id)
                                == crate::engine::bot::BotRole::Support
                    })
                    .count();
                let tanks = room
                    .bots
                    .iter()
                    .filter(|b| {
                        b.camp == camp_id
                            && crate::engine::bot::bot_tank_role(b.tank_id)
                                == crate::engine::bot::BotRole::Tank
                    })
                    .count();
                assert!(sups <= 1, "camp {} got {} supports", camp_id, sups);
                assert!(tanks <= 2, "camp {} got {} tanks", camp_id, tanks);
            }
        }
    }
}
