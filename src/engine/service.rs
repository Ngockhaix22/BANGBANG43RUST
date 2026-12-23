//! Shared PvP room runner — port of the core of `server/multiplayer_battle.py`
//! (`_start`, `_loaded`, `_entry`/barrier, `_handle`, `_tick`, `_fanout`/`_queue_for`,
//! `_disconnect`, `_leave`). One tokio task per room, fixed 20 ms cadence (`TICK_SECONDS`).
//!
//! Not ported (TODO, see PORT_STATUS.md): checkpoints/recovery (`battle_persistence`),
//! ranked settlement (`ranked_matches`), surrender votes, skin presentation
//! (`skin_effects.present_packets`), Robo/map objects/mode installers.
//!
//! The arena is created when the loading barrier opens, at real wall-clock time. The
//! original builds it at `_start` and then `_rebase_clock`s every deadline to real time;
//! since nothing ticks while loading, both give the same arena.

use super::afk::{AfkEvent, AfkWatch, Tank};
use super::arena::{Arena, Info};
use super::geometry::BattleMap;
use super::protocol::{for_viewer, removed, stop_move, Packet};
use crate::protocol::{BattleResult, BattleResultActor, ServerMessage};
use indexmap::IndexMap;
use std::collections::{HashSet, VecDeque};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc};

pub const TICK_MS: u64 = 20;
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(8);
const LOADING_TIMEOUT: Duration = Duration::from_secs(20);
const DISCONNECT_GRACE: Duration = Duration::from_secs(120);
const FINISHED_RETIRE: Duration = Duration::from_secs(90);

/// A room member (human or bot) as `_start` places it.
#[derive(Clone, Debug)]
pub struct Member {
    pub profile: u64,
    pub object_id: u32,
    pub camp: u8,
    pub info: Info,
    pub human: bool,
}

pub enum EngineCmd {
    Input {
        profile: u64,
        mid: u16,
        payload: Vec<u8>,
    },
    Loaded {
        profile: u64,
        progress: i64,
    },
    /// `entry(profile)`: the snapshot (or barrier opening) is sent as `EngineFrames`.
    Entry {
        profile: u64,
    },
    Bind {
        profile: u64,
    },
    Disconnect {
        profile: u64,
    },
    Leave {
        profile: u64,
    },
    Surrender {
        winner_camp: u8,
    },
    Stop,
}

#[derive(PartialEq, Clone, Copy)]
enum Phase {
    Loading,
    Battle,
    Finished,
}

struct Match {
    room_id: u64,
    scene_id: u32,
    map_id: i64,
    geometry: Option<BattleMap>,
    members: Vec<Member>,
    humans: IndexMap<u64, u32>,
    arena: Option<Arena>,
    phase: Phase,
    connected: HashSet<u64>,
    entered: HashSet<u64>,
    initialized: HashSet<u64>,
    left: HashSet<u64>,
    loaded: IndexMap<u64, i64>,
    disconnected_at: IndexMap<u64, Instant>,
    inputs: VecDeque<(u64, u16, Vec<u8>)>,
    created: Instant,
    last_real: Instant,
    clock_ms: i64,
    remainder: f64,
    finished_at: Option<Instant>,
    settled: bool,
    match_uuid: String,
    db: Option<crate::db::DbStore>,
    last_checkpoint: Instant,
    wb_last_sync: Instant,
    ranked: bool,
    /// Only matches between people: Ranked, or at least two humans outside PvE / World Boss.
    afk: Option<AfkWatch>,
    afk_last: Instant,
    out: broadcast::Sender<ServerMessage>,
}

fn debug() -> bool {
    static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *D.get_or_init(|| std::env::var("BB_ENGINE_DEBUG").map_or(false, |v| v == "1"))
}

/// `wall_ms - engine clock_ms` per live room. The engine clock pauses while no human is in the
/// battle (`advance_clock`), so after such a pause it runs behind wall time. The original
/// re-bases every deadline to UTC (`multiplayer_battle._rebase_clock`); here instead S1003 in
/// battle reports the engine clock, so the client's `serverTimeAt` (cooldowns, fire spacing,
/// motion interpolation) always matches the deadlines the engine sends.
fn room_clock_offsets() -> &'static std::sync::Mutex<std::collections::HashMap<u64, i64>> {
    static OFFSETS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, i64>>> =
        std::sync::OnceLock::new();
    OFFSETS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Current engine clock (epoch ms) of a room that is in its battle phase.
pub fn engine_now_ms(room_id: u64) -> Option<i64> {
    let off = *room_clock_offsets().lock().ok()?.get(&room_id)?;
    Some(unix_ms() - off)
}

type GuildCommands = std::collections::HashMap<u32, u32>;

/// Active guild skill (`group << 4 | level`) of everybody in a running match, by account id.
/// Only the loading screen reads it; the S1705 packet stays as the original sends it.
fn room_guild_commands() -> &'static std::sync::Mutex<std::collections::HashMap<u64, GuildCommands>> {
    static CELL: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<u64, GuildCommands>>,
    > = std::sync::OnceLock::new();
    CELL.get_or_init(Default::default)
}

pub fn guild_commands_of_room(room_id: u64) -> GuildCommands {
    let rooms = room_guild_commands().lock();
    rooms.ok().and_then(|m| m.get(&room_id).cloned()).unwrap_or_default()
}

fn publish_room_clock(room_id: u64, offset: Option<i64>) {
    if let Ok(mut m) = room_clock_offsets().lock() {
        match offset {
            Some(o) => {
                m.insert(room_id, o);
            }
            None => {
                m.remove(&room_id);
            }
        }
    }
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Match {
    fn persist_state_json(&self) -> String {
        let players: Vec<serde_json::Value> = self
            .members
            .iter()
            .map(|mem| {
                serde_json::json!({
                    "profile": mem.profile,
                    "object_id": mem.object_id,
                    "camp": mem.camp,
                    "human": mem.human,
                    "name": mem.info.name,
                    "tank_id": mem.info.tank_id,
                })
            })
            .collect();
        serde_json::json!({
            "room_id": self.room_id,
            "scene_id": self.scene_id,
            "map_id": self.map_id,
            "match_uuid": self.match_uuid,
            "members": players,
        })
        .to_string()
    }

    fn tick_afk(&mut self) {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.afk_last);
        if elapsed < Duration::from_millis(500) {
            return;
        }
        self.afk_last = now;
        // With nobody in the battle its clock stands still, so nobody lets anyone down either.
        if self.phase != Phase::Battle || !self.active() {
            return;
        }
        let (Some(watch), Some(ar)) = (self.afk.as_mut(), self.arena.as_ref()) else {
            return;
        };
        let (humans, entered) = (&self.humans, &self.entered);
        let events = watch.tick(elapsed.as_millis().min(2_000) as i64, |p| {
            if !entered.contains(&p) {
                return Tank::Alive;
            }
            humans.get(&p).map_or(Tank::Out, |&id| Tank::of(ar.a(id)))
        });
        for (profile, event) in events {
            push_afk_event(profile, event);
        }
    }

    /// Hand the outcome of this match to `conduct`, once per player.
    fn report_conduct(&mut self, results: Vec<(u64, crate::conduct::Outcome)>) {
        let Some(db) = self.db.clone().filter(|_| !results.is_empty()) else {
            return;
        };
        let now = unix_ms();
        tokio::task::spawn_blocking(move || crate::conduct::report(&db, &results, now));
    }

    /// `finished`: the battle was decided, so everyone still playing has a clean match.
    fn close_conduct(&mut self, finished: bool) {
        use crate::conduct::Outcome;
        let Some(watch) = self.afk.as_mut() else {
            return;
        };
        let mut results = Vec::new();
        for &profile in self.humans.keys() {
            match watch.close(profile) {
                Some(true) => results.push((profile, Outcome::Afk)),
                Some(false) if finished && self.entered.contains(&profile) => {
                    results.push((profile, Outcome::Clean))
                }
                _ => {}
            }
        }
        self.report_conduct(results);
    }

    /// The player pressed "leave" (a lost connection only counts as standing still).
    fn quit_conduct(&mut self, profile: u64) {
        use crate::conduct::Outcome;
        let running = self.phase != Phase::Finished && !self.left.contains(&profile);
        let afk = self.afk.as_mut().and_then(|w| w.close(profile));
        if running && afk == Some(true) {
            self.report_conduct(vec![(profile, Outcome::Afk)]);
        } else if running && self.ranked && self.humans.contains_key(&profile) {
            self.report_conduct(vec![(profile, Outcome::Left)]);
        }
    }

    fn maybe_checkpoint(&mut self, force: bool) {
        let Some(db) = self.db.clone() else {
            return;
        };
        if self.phase != Phase::Battle || !super::persistence::saving_matches() {
            return;
        }
        let now = Instant::now();
        if !force && now.saturating_duration_since(self.last_checkpoint) < CHECKPOINT_INTERVAL {
            return;
        }
        let Some(ar) = self.arena.as_ref() else {
            return;
        };
        let Ok(arena_json) = super::persistence::dump_arena(ar) else {
            return;
        };
        self.last_checkpoint = now;
        let room_id = self.room_id;
        let match_uuid = self.match_uuid.clone();
        let state_json = self.persist_state_json();
        let ts = unix_ms();
        tokio::task::spawn_blocking(move || {
            let _ = super::persistence::save_match_checkpoint(
                &db,
                room_id,
                &match_uuid,
                "battle",
                &state_json,
                Some(&arena_json),
                ts,
            );
        });
    }

    fn retire_checkpoint(&self, phase: &'static str) {
        if !super::persistence::saving_matches() {
            return;
        }
        let Some(db) = self.db.clone() else {
            return;
        };
        let room_id = self.room_id;
        let ts = unix_ms();
        tokio::task::spawn_blocking(move || {
            let _ = super::persistence::retire_match_checkpoint(&db, room_id, phase, ts);
        });
    }

    fn active(&self) -> bool {
        self.connected
            .iter()
            .any(|p| self.entered.contains(p) && !self.left.contains(p))
    }

    fn advance_clock(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last_real).as_secs_f64();
        self.last_real = now;
        if self.phase == Phase::Battle && self.active() {
            let precise = elapsed * 1000.0 + self.remainder;
            let whole = precise.floor();
            self.remainder = precise - whole;
            self.clock_ms += whole as i64;
        }
    }

    /// `BattleArena.__init__` multiplayer path, at the barrier.
    fn build_arena(&mut self) {
        let geometry = self.geometry.take().expect("geometry");
        let mut ar = Arena::new(self.scene_id, geometry, rand::random::<u32>() as u64);
        ar.multiplayer = true;
        ar.wide_turret_hitbox = true;
        ar.zhaoyun_live_rules = true;
        ar.respawn_cuts_cooldowns = true;
        ar.small_towers_guard_big = true;
        ar.clock_ms = self.clock_ms;
        for m in &self.members {
            if !m.human {
                if let Some(p) = m.info.extra.get("ai_policy").and_then(|v| v.as_str()) {
                    ar.bots
                        .bot_ai_camps
                        .entry(m.camp)
                        .or_insert_with(|| p.to_string());
                }
            }
        }
        // Host (object 1) first, then the other humans, then bots (room_bots order).
        let host_camp = self
            .members
            .iter()
            .find(|m| m.object_id == 1)
            .map(|m| m.camp)
            .unwrap_or(1);
        let mut indices = [0usize, 0, 0];
        indices[host_camp as usize] = 1;
        let mut order: Vec<Member> = self
            .members
            .iter()
            .filter(|m| m.object_id == 1)
            .cloned()
            .collect();
        order.extend(
            self.members
                .iter()
                .filter(|m| m.human && m.object_id != 1)
                .cloned(),
        );
        order.extend(self.members.iter().filter(|m| !m.human).cloned());
        for m in order {
            let mut info = m.info.clone();
            let spawn = if m.object_id == 1 {
                info.spawn_index = 0;
                ar.geometry.spawn(m.camp, 0, false)
            } else {
                let i = indices[m.camp as usize];
                indices[m.camp as usize] += 1;
                info.spawn_index = i;
                ar.geometry.spawn(m.camp, i, false)
            };
            ar.spawn_actor(m.object_id, info, m.camp, spawn);
        }
        // Robos, mascots, map objects and every mode installer run inside `start_pk`
        // in `BattleArena.__init__` order (state in `ar.modes`).
        let now = self.clock_ms;
        if self.map_id == super::modes::world_boss::MAP {
            if let Some(db) = self.db.as_ref() {
                if let Ok(row) = crate::world_boss_store::poll(db, None) {
                    let wall_now = crate::world_boss_store::now_ms();
                    let rem = (row.end_ms - wall_now).max(0);
                    ar.modes.world_boss = Some(super::modes::world_boss::WorldBossState {
                        round_id: row.id,
                        initial_hp_milli: row.hp,
                        remaining_ms: rem,
                        ..Default::default()
                    });
                }
            }
        }
        ar.start_pk(now, true);
        if let Some(pk) = ar.pk.as_mut() {
            pk.match_uuid = self.match_uuid.clone();
        }
        self.arena = Some(ar);
    }

    fn sync_world_boss_ledger(&mut self, force: bool, pending: &mut Vec<Packet>) {
        if self.map_id != super::modes::world_boss::MAP || self.phase != Phase::Battle {
            return;
        }
        let Some(db) = self.db.clone() else {
            return;
        };
        let now_inst = Instant::now();
        if !force && now_inst.saturating_duration_since(self.wb_last_sync) < Duration::from_secs(1)
        {
            return;
        }
        self.wb_last_sync = now_inst;
        let Some(ar) = self.arena.as_mut() else {
            return;
        };
        let Some((round_id, total_milli)) = ar.modes.world_boss.as_ref().map(|wb| {
            let milli = super::geometry::pyround(super::num::to_f64(wb.damage) * 1000.0);
            (wb.round_id, milli)
        }) else {
            return;
        };
        let (profile_id, char_uuid, char_name) = self
            .members
            .iter()
            .find(|m| m.human)
            .map(|m| {
                let uuid = m
                    .info
                    .extra
                    .get("char_uuid")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("profile-{}", m.profile));
                (m.profile, uuid, m.info.name.clone())
            })
            .unwrap_or((0, String::new(), String::new()));
        if profile_id == 0 {
            return;
        }
        if let Ok(row) = crate::world_boss_store::checkpoint(
            &db,
            round_id,
            &self.match_uuid,
            profile_id,
            &char_uuid,
            &char_name,
            total_milli,
            None,
        ) {
            if let Some(mut wb) = ar.modes.world_boss.take() {
                let sync_pkts =
                    wb.synchronize(ar, row.id, row.hp, row.closed_ms.is_some(), self.clock_ms);
                ar.modes.world_boss = Some(wb);
                pending.extend(sync_pkts);
            }
        }
    }

    /// `skin_effects.present_packets`: cosmetic skin IDs for every fighter, per viewer.
    fn present(&self, object: u32, frames: Vec<(u16, Vec<u8>)>) -> Vec<(u16, Vec<u8>)> {
        let Some(ar) = self.arena.as_ref() else {
            return frames;
        };
        let catalog = crate::tank_skins::loaded_catalog()
            .or_else(|| self.db.as_ref().map(crate::tank_skins::preload_effects));
        match catalog {
            Some(cat) => crate::tank_skins::translate_frames_for_arena(&cat, ar, object, frames),
            None => frames,
        }
    }

    fn send(&self, profile: u64, packets: &[Packet]) {
        let Some(&object) = self.humans.get(&profile) else {
            return;
        };
        let frames = self.present(object, for_viewer(packets, object));
        if !frames.is_empty() {
            let _ = self.out.send(ServerMessage::EngineFrames {
                room_id: self.room_id,
                profile,
                frames,
            });
        }
    }

    /// `_fanout(match, packets, loading=)`.
    fn fanout(&self, packets: &[Packet], loading: bool) {
        for profile in self.humans.keys() {
            if !self.connected.contains(profile) || self.left.contains(profile) {
                continue;
            }
            if !loading && !self.initialized.contains(profile) {
                continue;
            }
            self.send(*profile, packets);
        }
    }

    fn rate_packets(&self) -> Vec<Packet> {
        let mut out: Vec<Packet> = self
            .humans
            .keys()
            .map(|p| {
                Packet::new(
                    1709,
                    rates(*p as u32, 15, *self.loaded.get(p).unwrap_or(&0) as u32),
                )
            })
            .collect();
        for m in self.members.iter().filter(|m| !m.human) {
            out.push(Packet::new(1709, rates(m.info.acct_id, 10, 100)));
        }
        out
    }

    /// `_snapshot_packets(match, profile)`.
    fn snapshot_packets(&mut self, profile: u64) -> Vec<Packet> {
        self.initialized.insert(profile);
        let object = self.humans[&profile];
        let ar = self.arena.as_ref().expect("arena");
        let now = ar.clock_ms;
        let mut out = self.rate_packets();
        out.extend(super::entry::entry_packets(ar, object, now, now / 1000));
        out.extend(super::entry::resume_packets(ar, object, now));
        out
    }

    /// `_open_barrier(match, direct_profile)`.
    fn open_barrier(&mut self, direct: Option<u64>) -> Vec<(u16, Vec<u8>)> {
        self.clock_ms = unix_ms();
        self.remainder = 0.0;
        self.build_arena();
        self.phase = Phase::Battle;
        if self.ranked {
            let begin = self.arena.as_ref().and_then(|ar| ar.pk.as_ref()).map_or(0, |pk| pk.begin);
            crate::surrender::ranked_battle_begins(self.room_id, begin - self.clock_ms);
        }
        self.last_real = Instant::now();
        self.afk_last = self.last_real;
        if let Some(watch) = self.afk.as_mut() {
            for profile in self.humans.keys().filter(|p| !self.left.contains(*p)) {
                watch.watch(*profile);
            }
        }
        let mut direct_frames = Vec::new();
        let mut ids: Vec<u64> = self
            .connected
            .iter()
            .copied()
            .filter(|p| self.entered.contains(p) && !self.left.contains(p))
            .collect();
        ids.sort();
        for p in ids {
            let packets = self.snapshot_packets(p);
            if Some(p) == direct {
                direct_frames = for_viewer(&packets, self.humans[&p]);
            } else {
                self.send(p, &packets);
            }
        }
        direct_frames
    }

    fn loaded_cmd(&mut self, profile: u64, progress: i64) {
        if !self.humans.contains_key(&profile) || !(0..=100).contains(&progress) {
            return;
        }
        self.loaded.insert(profile, progress);
        let mut packets: Vec<Packet> = self
            .humans
            .keys()
            .map(|p| {
                Packet::new(
                    1709,
                    rates(*p as u32, 15, *self.loaded.get(p).unwrap_or(&0) as u32),
                )
            })
            .collect();
        for (idx, m) in self.members.iter().filter(|m| !m.human).enumerate() {
            let pct = if progress >= 100 {
                100
            } else {
                99.min(progress + 12 + ((idx as i64 * 17) % 28))
            };
            packets.push(Packet::new(1709, rates(m.info.acct_id, 10, pct as u32)));
        }
        self.fanout(&packets, true);
    }

    fn entry_cmd(&mut self, profile: u64) -> Vec<(u16, Vec<u8>)> {
        if !self.humans.contains_key(&profile) || self.initialized.contains(&profile) {
            return vec![];
        }
        self.advance_clock(Instant::now());
        self.connected.insert(profile);
        self.entered.insert(profile);
        self.disconnected_at.shift_remove(&profile);
        self.loaded.insert(profile, 100);
        if self.phase == Phase::Loading {
            let waiting = self
                .connected
                .iter()
                .any(|p| !self.entered.contains(p) && !self.left.contains(p));
            if !waiting {
                return self.open_barrier(Some(profile));
            }
            self.fanout(&[Packet::new(1709, rates(profile as u32, 15, 100))], true);
            return vec![];
        }
        // After a server restart the clock starts when the player is back.
        if let Some(watch) = self.afk.as_mut() {
            watch.watch(profile);
        }
        let object = self.humans[&profile];
        let packets = self.snapshot_packets(profile);
        for_viewer(&packets, object)
    }

    fn disconnect_cmd(&mut self, profile: u64) {
        if !self.humans.contains_key(&profile) {
            return;
        }
        self.advance_clock(Instant::now());
        self.connected.remove(&profile);
        self.entered.remove(&profile);
        self.initialized.remove(&profile);
        self.inputs.retain(|i| i.0 != profile);
        self.disconnected_at
            .entry(profile)
            .or_insert_with(Instant::now);
        let Some(ar) = self.arena.as_mut() else {
            return;
        };
        let id = self.humans[&profile];
        let now = self.clock_ms;
        let pos = ar.a(id).position_at(now);
        {
            let a = ar.am(id);
            a.position = pos;
            a.motion = None;
        }
        let p = vec![stop_move(ar.scene_id, id, pos)];
        self.fanout(&p, false);
    }

    /// `_leave(profile, forfeit=False)` (non-ranked).
    fn leave_cmd(&mut self, profile: u64) {
        if !self.humans.contains_key(&profile) || self.left.contains(&profile) {
            return;
        }
        self.advance_clock(Instant::now());
        let id = self.humans[&profile];
        let now = self.clock_ms;
        let remaining: Vec<u64> = self
            .humans
            .keys()
            .copied()
            .filter(|p| !self.left.contains(p) && *p != profile)
            .collect();
        let mut publish = Vec::new();
        if let Some(ar) = self.arena.as_mut() {
            if !ar.pk.as_ref().map_or(false, |p| p.finished) {
                let pos = ar.a(id).position_at(now);
                {
                    let a = ar.am(id);
                    a.position = pos;
                    a.motion = None;
                    a.generation += 1;
                    a.info.in_room = false;
                }
                let mut auto_winner = None;
                if self.humans.len() >= 2 && remaining.len() == 1 {
                    auto_winner = Some(ar.a(self.humans[&remaining[0]]).camp);
                } else if remaining.len() >= 2 {
                    let mut camps: HashSet<u8> = remaining
                        .iter()
                        .map(|p| ar.a(self.humans[p]).camp)
                        .collect();
                    for m in self.members.iter().filter(|m| !m.human) {
                        camps.insert(m.camp);
                    }
                    camps.remove(&0);
                    if camps.len() == 1 {
                        auto_winner = camps.into_iter().next();
                    }
                }
                publish.push(removed(id));
                if let Some(w) = auto_winner {
                    super::pk::finish(ar, now);
                    ar.pk.as_mut().unwrap().winner = w;
                    publish.push(super::pk::settlement(ar, false));
                }
            }
        }
        if !publish.is_empty() {
            self.fanout(&publish, false);
        }
        self.disconnected_at.shift_remove(&profile);
        self.left.insert(profile);
        self.connected.remove(&profile);
        self.entered.remove(&profile);
        self.initialized.remove(&profile);
        self.inputs.retain(|i| i.0 != profile);
    }

    fn surrender_cmd(&mut self, winner_camp: u8) {
        if self.settled {
            return;
        }
        self.advance_clock(Instant::now());
        let now = self.clock_ms;
        let map_id = self.map_id;
        let done = if let Some(ar) = self.arena.as_mut() {
            if !ar.pk.as_ref().map_or(false, |p| p.finished) {
                super::pk::finish(ar, now);
            }
            if let Some(pk) = ar.pk.as_mut() {
                pk.winner = winner_camp;
            }
            let mut res = battle_result(ar, map_id);
            res.surrendered = true;
            Some((super::pk::settlement(ar, false), res))
        } else {
            None
        };
        if let Some((settle, res)) = done {
            self.settled = true;
            self.phase = Phase::Finished;
            let _ = self.out.send(ServerMessage::EngineSettled {
                room_id: self.room_id,
                result: res,
            });
            self.fanout(&[settle], false);
            self.close_conduct(true);
        }
    }

    fn handle_cmd(&mut self, profile: u64, mid: u16, payload: Vec<u8>) {
        let min = match mid {
            501 => 9,
            503 => 13,
            510 => 12,
            514 => 8,
            _ => return,
        };
        if self.phase != Phase::Battle
            || !self.connected.contains(&profile)
            || !self.entered.contains(&profile)
            || payload.len() < min
            || payload.len() > 128
        {
            if debug() {
                eprintln!("[engine {}] drop input {} from {} (phase ok={}, connected={}, entered={}, len={})", self.room_id, mid, profile, self.phase == Phase::Battle, self.connected.contains(&profile), self.entered.contains(&profile), payload.len());
            }
            return;
        }
        if mid == 503 {
            let target = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
            let slot = payload[8];
            let ar = self.arena.as_ref().unwrap();
            if (target != 0 && !ar.has(target)) || ![0, 1, 2, 4, 10].contains(&slot) {
                return;
            }
        }
        if let Some(event) = self.afk.as_mut().and_then(|w| w.input(profile, mid, &payload)) {
            push_afk_event(profile, event);
        }
        if self.inputs.len() >= 256 {
            return;
        }
        self.inputs.push_back((profile, mid, payload));
    }

    /// `_tick(match, now)`; returns false when the room should be retired.
    fn tick(&mut self) -> bool {
        let now = Instant::now();
        if self.phase == Phase::Finished && self.settled {
            match self.finished_at {
                None => self.finished_at = Some(now),
                Some(at) if now.duration_since(at) >= FINISHED_RETIRE => return false,
                _ => {}
            }
        }
        let expired: Vec<u64> = self
            .disconnected_at
            .iter()
            .filter(|(p, at)| {
                !self.left.contains(*p) && now.duration_since(**at) >= DISCONNECT_GRACE
            })
            .map(|(p, _)| *p)
            .collect();
        let remaining: HashSet<u64> = self
            .humans
            .keys()
            .copied()
            .filter(|p| !self.left.contains(p))
            .collect();
        let nobody = !self.connected.iter().any(|p| !self.left.contains(p));
        if !expired.is_empty() && nobody {
            return !(expired.iter().copied().collect::<HashSet<_>>() == remaining);
        }
        for p in expired {
            self.leave_cmd(p);
        }
        if self.phase == Phase::Loading && self.connected.iter().any(|p| !self.left.contains(p)) {
            let waiting = self
                .connected
                .iter()
                .any(|p| !self.entered.contains(p) && !self.left.contains(p));
            if (!waiting && self.active()) || now.duration_since(self.created) >= LOADING_TIMEOUT {
                if self.entered.iter().any(|p| !self.left.contains(p)) {
                    self.open_barrier(None);
                }
            }
        }
        self.advance_clock(Instant::now());
        self.tick_afk();
        let mut pending = Vec::new();
        if self.phase == Phase::Battle && self.active() {
            let ar = self.arena.as_mut().unwrap();
            if !ar.pk.as_ref().map_or(false, |p| p.finished) {
                ar.clock_ms = self.clock_ms;
                pending.extend(ar.tick(self.clock_ms));
                // Map objects, modes, and death rounds all tick inside `Arena::tick`.
                while let Some((profile, mid, payload)) = self.inputs.pop_front() {
                    if !self.connected.contains(&profile)
                        || !self.entered.contains(&profile)
                        || self.left.contains(&profile)
                    {
                        continue;
                    }
                    let ar = self.arena.as_mut().unwrap();
                    ar.shared_input_dispatch = true;
                    let id = self.humans[&profile];
                    let out = ar.handle(id, mid, &payload, self.clock_ms);
                    ar.shared_input_dispatch = false;
                    if debug() {
                        eprintln!(
                            "[engine {}] input {} from {} -> {:?}",
                            self.room_id,
                            mid,
                            profile,
                            out.iter().map(|p| p.mid).collect::<Vec<_>>()
                        );
                    }
                    pending.extend(out);
                }
            }
        }
        if self.phase == Phase::Battle && self.active() {
            self.sync_world_boss_ledger(false, &mut pending);
            // Filter native slot-1 (E) S1572 cooldown while World Boss 8-stack energy beam owns E HUD.
            if self.map_id == super::modes::world_boss::MAP {
                let energy_full = self
                    .arena
                    .as_ref()
                    .and_then(|a| a.modes.world_boss.as_ref())
                    .map_or(false, |wb| wb.energy >= 8);
                if energy_full {
                    pending.retain(|p| {
                        !(p.mid == 1572
                            && p.body.len() >= 26
                            && p.body[4] == 1
                            && u32::from_le_bytes([p.body[22], p.body[23], p.body[24], p.body[25]])
                                == 1)
                    });
                }
            }
        }
        let finished = self
            .arena
            .as_ref()
            .map_or(false, |a| a.pk.as_ref().map_or(false, |p| p.finished));
        if finished && !self.settled {
            if self.map_id == super::modes::world_boss::MAP {
                self.sync_world_boss_ledger(true, &mut pending);
            }
            let ar = self.arena.as_ref().unwrap();
            let is_pve = super::pve::chapters::PveChapterRuntime::is_pve_map(ar);
            let is_wb = self.map_id == super::modes::world_boss::MAP;
            if !is_pve && !is_wb {
                // _publish_committed: S1708 is rebuilt from the final arena on PvP maps.
                pending.retain(|p| p.mid != 1708);
                pending.push(super::pk::settlement(ar, false));
            }
            self.settled = true;
            self.phase = Phase::Finished;
            let _ = self.out.send(ServerMessage::EngineSettled {
                room_id: self.room_id,
                result: battle_result(ar, self.map_id),
            });
            self.close_conduct(true);
        }
        if !pending.is_empty() {
            self.fanout(&pending, false);
        }
        if (self.left.len() == self.humans.len()
            || (self.map_id == super::modes::world_boss::MAP && self.settled))
            && (self.phase == Phase::Finished || !self.active())
        {
            return false;
        }
        true
    }
}

fn push_afk_event(profile: u64, event: AfkEvent) {
    let (kind, title, message, remaining_ms) = match event {
        AfkEvent::Warn { remaining_ms } => (
            "warn",
            "BẠN ĐANG TREO MÁY!",
            "Di chuyển hoặc bắn ngay, nếu không trận này bị tính là treo máy.",
            remaining_ms,
        ),
        AfkEvent::Marked => (
            "marked",
            "TRẬN NÀY ĐÃ BỊ TÍNH LÀ TREO MÁY",
            "Treo máy 2 trận liên tiếp sẽ bị cấm chơi.",
            0,
        ),
        AfkEvent::Back => ("clear", "", "", 0),
    };
    crate::conduct::push(
        profile,
        &crate::conduct::Notice {
            kind,
            title: title.into(),
            message: message.into(),
            remaining_ms,
        },
    );
}

fn rates(acct: u32, kind: u32, pct: u32) -> Vec<u8> {
    let mut v = acct.to_le_bytes().to_vec();
    v.extend(kind.to_le_bytes());
    v.extend(pct.to_le_bytes());
    v
}

/// Result rows for `match_rewards.record_match_completion` (from `pk['stats']`).
pub fn battle_result(ar: &Arena, map_id: i64) -> BattleResult {
    let pk = ar.pk.as_ref().expect("pk");
    let mut actors = Vec::new();
    for (ident, stats) in &pk.stats {
        let Some(a) = ar.actors.get(ident) else {
            continue;
        };
        let mut s = [0i32; 21];
        for (i, v) in stats.iter().enumerate() {
            s[i] = *v as i32;
        }
        actors.push(BattleResultActor {
            account_id: a.info.acct_id as u64,
            tank_id: a.info.tank_id as u32,
            camp: a.camp,
            is_bot: !a.human(),
            stats: s,
        });
    }
    BattleResult {
        match_uuid: pk.match_uuid.clone(),
        map_id: map_id as u32,
        winner: pk.winner,
        elapsed_secs: ((ar.clock_ms - pk.begin).max(0) / 1000) as u32,
        score_camp1: pk.scores[1] as i32,
        score_camp2: pk.scores[2] as i32,
        surrendered: false,
        actors,
    }
}

fn afk_watch(ranked: bool, humans: usize, map_id: i64) -> Option<AfkWatch> {
    let versus = map_id != super::modes::world_boss::MAP
        && crate::pve::resolve_pve_map(map_id as u32).is_err();
    (versus && (ranked || humans >= 2)).then(AfkWatch::default)
}

/// `_start(room_id, config, human_states, bots)`: spawn the room task.
pub fn spawn_match(
    room_id: u64,
    map_id: i64,
    geometry: BattleMap,
    members: Vec<Member>,
    out: broadcast::Sender<ServerMessage>,
    on_finish: Option<std::sync::Arc<dyn Fn(u64) + Send + Sync>>,
) -> mpsc::Sender<EngineCmd> {
    spawn_match_with_db(room_id, map_id, geometry, members, None, false, out, on_finish)
}

/// Spawn a room task with optional SQLite `multiplayer_matches` 8-second checkpointing
/// (L8, off unless `persistence::saving_matches`).
pub fn spawn_match_with_db(
    room_id: u64,
    map_id: i64,
    geometry: BattleMap,
    members: Vec<Member>,
    db: Option<crate::db::DbStore>,
    ranked: bool,
    out: broadcast::Sender<ServerMessage>,
    on_finish: Option<std::sync::Arc<dyn Fn(u64) + Send + Sync>>,
) -> mpsc::Sender<EngineCmd> {
    let (tx, rx) = mpsc::channel::<EngineCmd>(1024);
    let humans: IndexMap<u64, u32> = members
        .iter()
        .filter(|m| m.human)
        .map(|m| (m.profile, m.object_id))
        .collect();
    if let Ok(mut rooms) = room_guild_commands().lock() {
        let commands = members
            .iter()
            .map(|m| (m.info.acct_id, super::guild_combat::command(&m.info.guild)))
            .collect();
        rooms.insert(room_id, commands);
    }
    let loaded = humans.keys().map(|p| (*p, 0)).collect();
    let afk = afk_watch(ranked, humans.len(), map_id);
    let m = Match {
        room_id,
        scene_id: room_id as u32,
        map_id,
        geometry: Some(geometry),
        connected: humans.keys().copied().collect(),
        humans,
        members,
        arena: None,
        phase: Phase::Loading,
        entered: HashSet::new(),
        initialized: HashSet::new(),
        left: HashSet::new(),
        loaded,
        disconnected_at: IndexMap::new(),
        inputs: VecDeque::new(),
        created: Instant::now(),
        last_real: Instant::now(),
        clock_ms: unix_ms(),
        remainder: 0.0,
        finished_at: None,
        settled: false,
        match_uuid: uuid_hex(),
        db,
        last_checkpoint: Instant::now(),
        wb_last_sync: Instant::now(),
        ranked,
        afk,
        afk_last: Instant::now(),
        out,
    };
    spawn_match_loop(m, rx, on_finish);
    tx
}

/// Resurrect an in-progress battle from a SQLite `multiplayer_matches` checkpoint (L8).
pub fn spawn_recovered_match(
    persisted: &super::persistence::PersistedMatch,
    geometry: BattleMap,
    db: Option<crate::db::DbStore>,
    out: broadcast::Sender<ServerMessage>,
    on_finish: Option<std::sync::Arc<dyn Fn(u64) + Send + Sync>>,
) -> Result<mpsc::Sender<EngineCmd>, String> {
    let arena_json = persisted
        .arena_json
        .as_deref()
        .ok_or_else(|| "persisted match missing arena snapshot".to_string())?;
    let now_ms = unix_ms();
    let mut ar = super::persistence::restore_arena(arena_json, geometry, now_ms)?;
    ar.wide_turret_hitbox = true;
    ar.zhaoyun_live_rules = true;
    ar.respawn_cuts_cooldowns = true;
    let map_id = ar.geometry.id;
    let scene_id = ar.scene_id;
    let mut members = Vec::new();
    let mut humans = IndexMap::new();
    let mut loaded = IndexMap::new();
    let mut disconnected_at = IndexMap::new();
    let now_inst = Instant::now();
    for a in ar.actors.values() {
        if a.info.npc() {
            continue;
        }
        let profile = a.info.acct_id as u64;
        let is_human = a.human();
        members.push(Member {
            profile,
            object_id: a.id,
            camp: a.camp,
            info: a.info.clone(),
            human: is_human,
        });
        if is_human {
            humans.insert(profile, a.id);
            loaded.insert(profile, 100);
            // Recovered humans start disconnected until they log back in and Bind.
            disconnected_at.insert(profile, now_inst);
        }
    }
    let afk = afk_watch(false, humans.len(), map_id);
    let (tx, rx) = mpsc::channel::<EngineCmd>(1024);
    let m = Match {
        room_id: persisted.room_id,
        scene_id,
        map_id,
        geometry: None,
        connected: HashSet::new(),
        humans,
        members,
        arena: Some(ar),
        phase: Phase::Battle,
        entered: HashSet::new(),
        initialized: HashSet::new(),
        left: HashSet::new(),
        loaded,
        disconnected_at,
        inputs: VecDeque::new(),
        created: now_inst,
        last_real: now_inst,
        clock_ms: now_ms,
        remainder: 0.0,
        finished_at: None,
        settled: false,
        match_uuid: persisted.match_uuid.clone(),
        db,
        last_checkpoint: now_inst,
        wb_last_sync: now_inst,
        ranked: false,
        afk,
        afk_last: now_inst,
        out,
    };
    spawn_match_loop(m, rx, on_finish);
    Ok(tx)
}

fn spawn_match_loop(
    mut m: Match,
    mut rx: mpsc::Receiver<EngineCmd>,
    mut on_finish: Option<std::sync::Arc<dyn Fn(u64) + Send + Sync>>,
) {
    let room_id = m.room_id;
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_millis(TICK_MS));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                cmd = rx.recv() => {
                    match cmd {
                        Some(EngineCmd::Input { profile, mid, payload }) => m.handle_cmd(profile, mid, payload),
                        Some(EngineCmd::Loaded { profile, progress }) => m.loaded_cmd(profile, progress),
                        Some(EngineCmd::Entry { profile }) => {
                            let frames = m.entry_cmd(profile);
                            if m.phase == Phase::Battle {
                                publish_room_clock(room_id, Some(unix_ms() - m.clock_ms));
                            }
                            let frames = match m.humans.get(&profile).copied() {
                                Some(object) => m.present(object, frames),
                                None => frames,
                            };
                            if !frames.is_empty() {
                                let _ = m.out.send(ServerMessage::EngineFrames { room_id: m.room_id, profile, frames });
                            }
                            m.maybe_checkpoint(true);
                        }
                        Some(EngineCmd::Bind { profile }) => {
                            if m.humans.contains_key(&profile) && !m.left.contains(&profile) {
                                if !m.connected.contains(&profile) {
                                    m.advance_clock(Instant::now());
                                    m.connected.insert(profile);
                                }
                                m.disconnected_at.shift_remove(&profile);
                            }
                        }
                        Some(EngineCmd::Disconnect { profile }) => {
                            m.disconnect_cmd(profile);
                            m.maybe_checkpoint(true);
                        }
                        Some(EngineCmd::Leave { profile }) => {
                            m.quit_conduct(profile);
                            m.leave_cmd(profile);
                        }
                        Some(EngineCmd::Surrender { winner_camp }) => m.surrender_cmd(winner_camp),
                        Some(EngineCmd::Stop) | None => break,
                    }
                }
                _ = ticker.tick() => {
                    let keep = m.tick();
                    if m.phase == Phase::Battle {
                        publish_room_clock(room_id, Some(unix_ms() - m.clock_ms));
                    }
                    m.maybe_checkpoint(false);
                    if m.settled {
                        m.retire_checkpoint("finished");
                        if let Some(cb) = on_finish.take() {
                            cb(room_id);
                        }
                    }
                    if !keep {
                        break;
                    }
                }
            }
        }
        m.close_conduct(false);
        publish_room_clock(room_id, None);
        if let Ok(mut rooms) = room_guild_commands().lock() {
            rooms.remove(&room_id);
        }
        m.retire_checkpoint(if m.settled { "finished" } else { "abandoned" });
        let _ = m.out.send(ServerMessage::BattleEnded {
            room_id,
            reason: "retired".into(),
        });
        if let Some(cb) = on_finish.take() {
            cb(room_id);
        }
    });
}

/// `uuid.uuid4().hex`.
pub fn uuid_hex() -> String {
    let r: u128 = rand::random();
    let r = (r & !(0xf000u128 << 64)) | (0x4000u128 << 64);
    let r = (r & !(0xc000u128 << 48)) | (0x8000u128 << 48);
    format!("{:032x}", r)
}
