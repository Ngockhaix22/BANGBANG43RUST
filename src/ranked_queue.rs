//! Real Ranked Matchmaking Queue, Ready-Check Acceptance, 2-Decline/60s -> 5-Minute Penalty,
//! Gold (>=1300) Bot-Fill Policy, and Ban/Pick + Timeout Tank Resolution.
//!
//! 1:1 port of the ranked matchmaking & ban-pick rules in `multiplayer_rooms.py` and `multiplayer_gate.py`,
//! verified against `test_rank_accept_penalty.py`, `test_rank_bot_fill_policy.py`, and `test_banpick_timeout.py`.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

/// Shared process-wide ranked matchmaker for WebSocket gateway sessions.
pub fn global() -> &'static Mutex<RankedMatchmaker> {
    static CELL: OnceLock<Mutex<RankedMatchmaker>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(RankedMatchmaker::default()))
}

pub const GOLD_RATING_THRESHOLD: i32 = 1300;
pub const MAX_HUMANS_PER_MATCH: usize = 10;

/// Pool of tanks bots auto-ban during ranked Ban/Pick.
pub const RANK_BOT_BAN_POOL: &[i64] = &[
    10000001, 10000003, 10000010, 10000013, 10000019, 10000025, 10000030, 10000036, 10000041,
    10000046, 10000047, 10000053, 10000061, 10000063, 10000072, 10000075,
];

#[derive(Clone, Debug)]
pub struct QueueConfig {
    pub rank_wait_ms: i64,
    pub rank_accept_wait_ms: i64,
    pub rank_requeue_cooldown_ms: i64,
    pub rank_decline_window_ms: i64,
    pub rank_decline_limit: usize,
    pub rank_decline_ban_ms: i64,
}

impl Default for QueueConfig {
    fn default() -> Self {
        Self {
            // Wait up to 1 minute for other humans before a lone unit is bot-filled.
            rank_wait_ms: 60_000,
            rank_accept_wait_ms: 15_000,
            rank_requeue_cooldown_ms: 3_000,
            rank_decline_window_ms: 60_000,
            rank_decline_limit: 2,
            rank_decline_ban_ms: 300_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueError {
    pub code: &'static str,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct QueueEntry {
    pub account_id: u64,
    pub name: String,
    pub avatar_id: u32,
    pub rating: Option<i32>,
    pub joined_at_ms: i64,
    pub immediate: bool,
    pub auto_accept: bool,
    pub party_id: Option<u64>,
    pub party_host_id: Option<u64>,
    pub party_name: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Reservation {
    pub reservation_id: String,
    pub account_ids: Vec<u64>,
    pub players: HashMap<u64, QueueEntry>,
    pub camps: HashMap<u64, u8>,
    pub accepted_ids: HashSet<u64>,
    pub created_at_ms: i64,
    pub accept_deadline_ms: Option<i64>,
    pub all_accepted: bool,
}

#[derive(Clone, Debug)]
pub struct BanPickState {
    pub room_id: u64,
    pub phase: String, // "ban" | "pick" | "done"
    pub bans_camp1: Vec<i64>,
    pub bans_camp2: Vec<i64>,
    pub human_banned: HashSet<u64>,
    pub human_camps: HashMap<u64, u8>,
    pub picks: HashMap<u64, i64>,
    pub locked: HashMap<u64, i64>,
    pub ban_deadline_ms: i64,
    pub pick_deadline_ms: i64,
}

impl BanPickState {
    pub fn new(
        room_id: u64,
        human_camps: HashMap<u64, u8>,
        now_ms: i64,
        ban_ms: i64,
        pick_ms: i64,
    ) -> Self {
        Self {
            room_id,
            phase: "ban".into(),
            bans_camp1: Vec::new(),
            bans_camp2: Vec::new(),
            human_banned: HashSet::new(),
            human_camps,
            picks: HashMap::new(),
            locked: HashMap::new(),
            ban_deadline_ms: now_ms + ban_ms,
            pick_deadline_ms: now_ms + ban_ms + pick_ms,
        }
    }

    pub fn banned_set(&self) -> HashSet<i64> {
        self.bans_camp1
            .iter()
            .chain(self.bans_camp2.iter())
            .copied()
            .filter(|&t| t > 0)
            .collect()
    }

    pub fn submit_ban(
        &mut self,
        account_id: u64,
        tank_id: i64,
        now_ms: i64,
        pick_ms: i64,
    ) -> Result<(), QueueError> {
        if self.phase != "ban" {
            return Ok(());
        }
        let camp = *self.human_camps.get(&account_id).unwrap_or(&1);
        if self.human_banned.contains(&account_id) {
            return Ok(());
        }
        self.human_banned.insert(account_id);
        if tank_id > 0 {
            let list = if camp == 1 {
                &mut self.bans_camp1
            } else {
                &mut self.bans_camp2
            };
            if !list.contains(&tank_id) && list.len() < 2 {
                list.push(tank_id);
            }
        }
        // Check if all humans submitted their ban -> bots fill remaining ban slots & open pick phase
        if self.human_banned.len() >= self.human_camps.len() {
            self.finish_ban_phase(now_ms, pick_ms);
        }
        Ok(())
    }

    pub fn finish_ban_phase(&mut self, now_ms: i64, pick_ms: i64) {
        if self.phase != "ban" {
            return;
        }
        let existing = self.banned_set();
        let mut cursor = (self.room_id as usize) % RANK_BOT_BAN_POOL.len();
        for list in [&mut self.bans_camp1, &mut self.bans_camp2] {
            while list.len() < 2 {
                let mut picked = None;
                for _ in 0..RANK_BOT_BAN_POOL.len() {
                    let cand = RANK_BOT_BAN_POOL[cursor % RANK_BOT_BAN_POOL.len()];
                    cursor += 1;
                    if !existing.contains(&cand) && !list.contains(&cand) {
                        picked = Some(cand);
                        break;
                    }
                }
                if let Some(t) = picked {
                    list.push(t);
                } else {
                    break;
                }
            }
        }
        self.phase = "pick".into();
        self.pick_deadline_ms = now_ms + pick_ms;
    }

    pub fn team_locked_tanks(&self, camp: u8, exclude_pid: Option<u64>) -> Vec<i64> {
        let mut out = Vec::new();
        for (&pid, &tid) in &self.locked {
            if Some(pid) == exclude_pid || tid <= 0 {
                continue;
            }
            if self.human_camps.get(&pid).copied() == Some(camp) && !out.contains(&tid) {
                out.push(tid);
            }
        }
        out
    }

    pub fn submit_pick(&mut self, account_id: u64, tank_id: i64) -> Result<(), QueueError> {
        if self.banned_set().contains(&tank_id) {
            return Err(QueueError {
                code: "tank_banned",
                message: "Tank này đã bị cấm trong trận xếp hạng.".into(),
            });
        }
        if let Some(&camp) = self.human_camps.get(&account_id) {
            if self
                .team_locked_tanks(camp, Some(account_id))
                .contains(&tank_id)
            {
                return Err(QueueError {
                    code: "tank_taken_by_teammate",
                    message: "Đồng đội đã chọn tank này trong trận Xếp Hạng.".into(),
                });
            }
        }
        self.picks.insert(account_id, tank_id);
        Ok(())
    }

    pub fn lock_pick(
        &mut self,
        account_id: u64,
        camp: u8,
        tank_id: i64,
    ) -> Result<(), QueueError> {
        self.human_camps.entry(account_id).or_insert(camp);
        self.submit_pick(account_id, tank_id)?;
        self.locked.insert(account_id, tank_id);
        Ok(())
    }

    pub fn to_json(&self, now_ms: i64) -> Value {
        let rem = if self.phase == "ban" {
            (self.ban_deadline_ms - now_ms).max(0)
        } else if self.phase == "pick" {
            (self.pick_deadline_ms - now_ms).max(0)
        } else {
            0
        };
        let locked_1 = self.team_locked_tanks(1, None);
        let locked_2 = self.team_locked_tanks(2, None);
        json!({
            "phase": self.phase,
            "remaining_ms": rem,
            "bans": {
                "1": self.bans_camp1,
                "2": self.bans_camp2,
            },
            "banned_ids": self.banned_set().into_iter().collect::<Vec<_>>(),
            "picks": self.picks,
            "team_locked_tanks": {
                "1": locked_1,
                "2": locked_2,
            },
        })
    }
}

/// Owned tank summary for timeout conflict resolution (`test_banpick_timeout.py::choose_timeout_tank`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedTankRecord {
    pub uuid: String,
    pub tank_id: i64,
    pub level: i32,
    pub cont_type: i32,
}

/// Port of `multiplayer_gate.choose_timeout_tank`:
/// Never lets a banned tank enter a ranked match when the pick timer expires.
pub fn choose_timeout_tank(
    records: &[OwnedTankRecord],
    primary_uuid: &str,
    banned: &HashSet<i64>,
    teammate_tanks: &HashSet<i64>,
    supported: &HashSet<i64>,
) -> Option<OwnedTankRecord> {
    let eligible: Vec<&OwnedTankRecord> = records
        .iter()
        .filter(|r| {
            r.cont_type == 0 && supported.contains(&r.tank_id) && !banned.contains(&r.tank_id)
        })
        .collect();
    if eligible.is_empty() {
        return None;
    }
    if let Some(primary) = eligible
        .iter()
        .find(|r| r.uuid == primary_uuid && !teammate_tanks.contains(&r.tank_id))
    {
        return Some((*primary).clone());
    }
    let non_dup: Vec<&&OwnedTankRecord> = eligible
        .iter()
        .filter(|r| !teammate_tanks.contains(&r.tank_id))
        .collect();
    let pool: Vec<&OwnedTankRecord> = if !non_dup.is_empty() {
        non_dup.into_iter().copied().collect()
    } else {
        eligible
    };
    pool.into_iter()
        .max_by(|a, b| {
            a.level
                .cmp(&b.level)
                .then_with(|| b.tank_id.cmp(&a.tank_id))
        })
        .cloned()
}

/// Port of `multiplayer_gate.loaner_timeout_tank`: lends a non-banned supported tank if all owned tanks are banned.
pub fn loaner_timeout_tank(
    banned: &HashSet<i64>,
    teammate_tanks: &HashSet<i64>,
    supported: &[i64],
) -> Option<i64> {
    supported
        .iter()
        .copied()
        .find(|t| !banned.contains(t) && !teammate_tanks.contains(t))
        .or_else(|| supported.iter().copied().find(|t| !banned.contains(t)))
}

pub struct RankedMatchmaker {
    pub config: QueueConfig,
    pub queue: Vec<QueueEntry>,
    pub reservations: HashMap<String, Reservation>,
    pub reserved_by_account: HashMap<u64, String>,
    pub decline_timestamps: HashMap<u64, Vec<i64>>,
    pub ban_until_ms: HashMap<u64, i64>,
    pub ban_picks: HashMap<u64, BanPickState>,
    next_res_seq: u64,
}

impl Default for RankedMatchmaker {
    fn default() -> Self {
        Self::new(QueueConfig::default())
    }
}

impl RankedMatchmaker {
    pub fn new(config: QueueConfig) -> Self {
        Self {
            config,
            queue: Vec::new(),
            reservations: HashMap::new(),
            reserved_by_account: HashMap::new(),
            decline_timestamps: HashMap::new(),
            ban_until_ms: HashMap::new(),
            ban_picks: HashMap::new(),
            next_res_seq: 1,
        }
    }

    pub fn ban_remaining_ms(&self, account_id: u64, now_ms: i64) -> i64 {
        self.ban_until_ms
            .get(&account_id)
            .map(|&until| (until - now_ms).max(0))
            .unwrap_or(0)
    }

    fn format_vn_duration(ms: i64) -> String {
        let secs = ((ms + 999) / 1000).max(1);
        let mins = secs / 60;
        let rem = secs % 60;
        if mins > 0 && rem > 0 {
            format!("{mins} phút {rem} giây")
        } else if mins > 0 {
            format!("{mins} phút")
        } else {
            format!("{rem} giây")
        }
    }

    fn record_decline_penalty(&mut self, account_id: u64, now_ms: i64) {
        let window = self.config.rank_decline_window_ms;
        let stamps = self.decline_timestamps.entry(account_id).or_default();
        stamps.retain(|&t| now_ms - t <= window);
        stamps.push(now_ms);
        if stamps.len() >= self.config.rank_decline_limit {
            self.ban_until_ms
                .insert(account_id, now_ms + self.config.rank_decline_ban_ms);
            stamps.clear();
        }
    }

    /// Enqueue a human player into the ranked queue.
    pub fn enqueue(
        &mut self,
        account_id: u64,
        name: String,
        avatar_id: u32,
        rating: Option<i32>,
        now_ms: i64,
        immediate: bool,
        auto_accept: bool,
    ) -> Result<(), QueueError> {
        self.sweep(now_ms);
        let ban_rem = self.ban_remaining_ms(account_id, now_ms);
        if ban_rem > 0 {
            return Err(QueueError {
                code: "rank_queue_banned",
                message: format!(
                    "Bạn đã từ chối trận đấu {} lần liên tiếp. Vui lòng chờ {} để tìm trận lại.",
                    self.config.rank_decline_limit,
                    Self::format_vn_duration(ban_rem)
                ),
            });
        }
        if self.reserved_by_account.contains_key(&account_id) {
            return Ok(());
        }
        if let Some(existing) = self.queue.iter_mut().find(|e| e.account_id == account_id) {
            existing.immediate |= immediate;
            existing.auto_accept |= auto_accept;
            return Ok(());
        }
        self.queue.push(QueueEntry {
            account_id,
            name,
            avatar_id,
            rating,
            joined_at_ms: now_ms,
            immediate,
            auto_accept,
            party_id: None,
            party_host_id: None,
            party_name: None,
        });
        self.try_form_reservations(now_ms);
        Ok(())
    }

    /// Enqueue an entire ranked party atomically so all members queue together and share one camp.
    pub fn enqueue_party(
        &mut self,
        members: Vec<QueueEntry>,
        party_id: u64,
        now_ms: i64,
    ) -> Result<(), QueueError> {
        self.sweep(now_ms);
        if members.is_empty() {
            return Ok(());
        }
        // Validate every member before mutating queue so partial enqueue never occurs.
        for m in &members {
            let ban_rem = self.ban_remaining_ms(m.account_id, now_ms);
            if ban_rem > 0 {
                return Err(QueueError {
                    code: "rank_queue_banned",
                    message: format!(
                        "{} đang bị phạt chờ tìm trận ({}).",
                        m.name,
                        Self::format_vn_duration(ban_rem)
                    ),
                });
            }
        }
        let member_ids: HashSet<u64> = members.iter().map(|m| m.account_id).collect();
        if member_ids
            .iter()
            .all(|pid| self.reserved_by_account.contains_key(pid))
        {
            return Ok(());
        }
        // Clear any stale queue entries belonging to these members before re-inserting as a party.
        self.queue.retain(|e| !member_ids.contains(&e.account_id));
        for mut m in members {
            if self.reserved_by_account.contains_key(&m.account_id) {
                continue;
            }
            m.party_id = Some(party_id);
            m.joined_at_ms = now_ms;
            self.queue.push(m);
        }
        self.try_form_reservations(now_ms);
        Ok(())
    }

    pub fn cancel(&mut self, account_id: u64) -> bool {
        let before = self.queue.len();
        self.queue.retain(|e| e.account_id != account_id);
        self.queue.len() != before
    }

    /// Cancel `account_id` and (if part of a queued party) all teammates sharing the same `party_id`.
    /// Returns every account ID removed from the queue.
    pub fn cancel_party(&mut self, account_id: u64) -> Vec<u64> {
        let party_id = self
            .queue
            .iter()
            .find(|e| e.account_id == account_id)
            .and_then(|e| e.party_id);
        let removed: Vec<u64> = if let Some(pid) = party_id {
            self.queue
                .iter()
                .filter(|e| e.party_id == Some(pid))
                .map(|e| e.account_id)
                .collect()
        } else if self.queue.iter().any(|e| e.account_id == account_id) {
            vec![account_id]
        } else {
            Vec::new()
        };
        if !removed.is_empty() {
            let set: HashSet<u64> = removed.iter().copied().collect();
            self.queue.retain(|e| !set.contains(&e.account_id));
        }
        removed
    }

    /// Cleanly removes a disconnected player from BOTH the ranked waiting queue (including party)
    /// AND any pending non-accepted ready-check reservation so offline players never block or
    /// phantom-pull teammates. Returns all affected account IDs needing a queue snapshot refresh.
    pub fn remove_player_on_disconnect(&mut self, account_id: u64) -> Vec<u64> {
        let mut affected = self.cancel_party(account_id);
        if let Some(res_id) = self.reserved_by_account.get(&account_id).cloned() {
            let can_abort = self
                .reservations
                .get(&res_id)
                .map_or(false, |r| !r.all_accepted);
            if can_abort {
                if let Some(res) = self.reservations.remove(&res_id) {
                    let leaver_party = res.players.get(&account_id).and_then(|e| e.party_id);
                    for &pid in &res.account_ids {
                        self.reserved_by_account.remove(&pid);
                        if !affected.contains(&pid) {
                            affected.push(pid);
                        }
                        if pid != account_id {
                            if let Some(entry) = res.players.get(&pid) {
                                let same_party =
                                    leaver_party.is_some() && entry.party_id == leaver_party;
                                if !same_party && !self.queue.iter().any(|e| e.account_id == pid) {
                                    self.queue.insert(0, entry.clone());
                                }
                            }
                        }
                    }
                }
            }
        }
        affected
    }

    /// Return all human account IDs currently in the reservation associated with `account_id`.
    pub fn reservation_peers_for(&self, account_id: u64, reservation_id: Option<&str>) -> Vec<u64> {
        let res_id = match reservation_id {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => match self.reserved_by_account.get(&account_id) {
                Some(id) => id.clone(),
                None => return Vec::new(),
            },
        };
        self.reservations
            .get(&res_id)
            .map(|r| r.account_ids.clone())
            .unwrap_or_default()
    }

    /// Sweep expired ready-checks (never expires a reservation with `all_accepted == true`)
    /// and try to form new reservations from waiting players.
    pub fn sweep(&mut self, now_ms: i64) {
        let expired_ids: Vec<String> = self
            .reservations
            .values()
            .filter(|r| !r.all_accepted && r.accept_deadline_ms.map_or(false, |dl| now_ms >= dl))
            .map(|r| r.reservation_id.clone())
            .collect();

        for res_id in expired_ids {
            if let Some(res) = self.reservations.remove(&res_id) {
                let mut failed_parties: HashSet<u64> = HashSet::new();
                for &pid in &res.account_ids {
                    if !res.accepted_ids.contains(&pid) {
                        if let Some(party_id) = res.players.get(&pid).and_then(|e| e.party_id) {
                            failed_parties.insert(party_id);
                        }
                    }
                }
                for &pid in &res.account_ids {
                    self.reserved_by_account.remove(&pid);
                    if res.accepted_ids.contains(&pid) {
                        // Accepted players go back to the front of the queue without penalty,
                        // unless a member of their own party timed out (keeps party together).
                        if let Some(entry) = res.players.get(&pid) {
                            let party_failed = entry
                                .party_id
                                .map_or(false, |gid| failed_parties.contains(&gid));
                            if !party_failed && !self.queue.iter().any(|e| e.account_id == pid) {
                                self.queue.insert(0, entry.clone());
                            }
                        }
                    } else {
                        self.record_decline_penalty(pid, now_ms);
                    }
                }
            }
        }
        self.try_form_reservations(now_ms);
    }

    fn solo_bot_fill_allowed(_entry: &QueueEntry) -> bool {
        // Allow all rank tiers (including Gold/Diamond/Commander >=1300) to bot-fill after rank_wait_ms
        // so solo players never get stuck waiting indefinitely when no other humans are queuing.
        true
    }

    /// Check whether a list of atomic party/solo sizes can fit into two camps of capacity `cap`.
    fn can_pack_two_camps(sizes: &[usize], cap: usize) -> bool {
        fn dfs(idx: usize, sizes: &[usize], c1: usize, c2: usize, cap: usize) -> bool {
            if idx == sizes.len() {
                return true;
            }
            let s = sizes[idx];
            if c1 + s <= cap && dfs(idx + 1, sizes, c1 + s, c2, cap) {
                return true;
            }
            if c2 != c1 && c2 + s <= cap && dfs(idx + 1, sizes, c1, c2 + s, cap) {
                return true;
            }
            false
        }
        let mut sorted = sizes.to_vec();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        dfs(0, &sorted, 0, 0, cap)
    }

    /// Extract up to `max_humans` entries from `self.queue` without splitting any party and
    /// ensuring all selected units can fit cleanly into two 5-player camps.
    fn extract_atomic_batch(&mut self, max_humans: usize) -> Vec<QueueEntry> {
        let cap_per_camp = max_humans / 2;
        let mut units: Vec<Vec<usize>> = Vec::new();
        let mut party_unit_idx: HashMap<u64, usize> = HashMap::new();
        for (idx, entry) in self.queue.iter().enumerate() {
            if let Some(gid) = entry.party_id {
                if let Some(&u) = party_unit_idx.get(&gid) {
                    units[u].push(idx);
                } else {
                    let u = units.len();
                    party_unit_idx.insert(gid, u);
                    units.push(vec![idx]);
                }
            } else {
                units.push(vec![idx]);
            }
        }
        let mut chosen_sizes: Vec<usize> = Vec::new();
        let mut chosen_indices: HashSet<usize> = HashSet::new();
        let mut total = 0usize;
        for unit in units {
            let sz = unit.len();
            if sz == 0 || total + sz > max_humans {
                continue;
            }
            chosen_sizes.push(sz);
            if Self::can_pack_two_camps(&chosen_sizes, cap_per_camp) {
                total += sz;
                chosen_indices.extend(unit);
            } else {
                chosen_sizes.pop();
            }
        }
        if chosen_indices.is_empty() {
            return Vec::new();
        }
        let mut batch = Vec::with_capacity(chosen_indices.len());
        let mut remaining =
            Vec::with_capacity(self.queue.len().saturating_sub(chosen_indices.len()));
        for (idx, entry) in self.queue.drain(..).enumerate() {
            if chosen_indices.contains(&idx) {
                batch.push(entry);
            } else {
                remaining.push(entry);
            }
        }
        self.queue = remaining;
        batch
    }

    pub fn try_form_reservations(&mut self, now_ms: i64) {
        // 1. Full 10-human match forms immediately (without splitting parties)
        while self.queue.len() >= MAX_HUMANS_PER_MATCH {
            let group = self.extract_atomic_batch(MAX_HUMANS_PER_MATCH);
            if group.is_empty() {
                break;
            }
            self.create_reservation(group, now_ms);
        }

        // A "unit" is one solo player or one whole party (never split).
        let units = self.queue_unit_count();
        let any_ready = self
            .queue
            .iter()
            .any(|e| now_ms - e.joined_at_ms >= self.config.rank_wait_ms || e.immediate);

        // 2. Two or more units waiting: as soon as the oldest has waited rank_wait_ms, put them
        //    all in one match (humans first, bots only fill the remaining seats).
        if units >= 2 {
            if any_ready {
                let group = self.extract_atomic_batch(MAX_HUMANS_PER_MATCH);
                if !group.is_empty() {
                    self.create_reservation(group, now_ms);
                }
            }
            return;
        }

        // 3. Exactly one unit (a solo player OR a single party): keep waiting for other humans for
        //    the full rank_wait_ms, then bot-fill. (Previously a party of >= 2 counted as "2 humans
        //    waiting" and was matched alone with bots after the wait, so two parties that queued a
        //    few seconds apart never met.)
        if units == 1 && any_ready && self.queue.iter().all(|e| Self::solo_bot_fill_allowed(e)) {
            let group = self.extract_atomic_batch(MAX_HUMANS_PER_MATCH);
            if !group.is_empty() {
                self.create_reservation(group, now_ms);
            }
        }
    }

    /// Number of atomic matchmaking units in the queue (each party counts once).
    fn queue_unit_count(&self) -> usize {
        let mut parties: HashSet<u64> = HashSet::new();
        let mut solos = 0usize;
        for e in &self.queue {
            match e.party_id {
                Some(gid) => {
                    parties.insert(gid);
                }
                None => solos += 1,
            }
        }
        parties.len() + solos
    }

    fn create_reservation(&mut self, group: Vec<QueueEntry>, now_ms: i64) {
        let res_id = format!("res_{}_{}", self.next_res_seq, now_ms % 100_000);
        self.next_res_seq += 1;
        let mut account_ids = Vec::with_capacity(group.len());
        let mut players = HashMap::new();
        let mut camps = HashMap::new();
        let mut accepted_ids = HashSet::new();

        // Group parties so teammates always share the exact same camp, while keeping
        // solo-only queues alternating camp 1 / camp 2 in arrival order.
        let mut party_groups: Vec<(u64, Vec<u64>)> = Vec::new();
        let mut party_pos: HashMap<u64, usize> = HashMap::new();
        let mut solo_ids: Vec<u64> = Vec::new();
        for entry in group {
            let pid = entry.account_id;
            if let Some(gid) = entry.party_id {
                if let Some(&idx) = party_pos.get(&gid) {
                    party_groups[idx].1.push(pid);
                } else {
                    let idx = party_groups.len();
                    party_pos.insert(gid, idx);
                    party_groups.push((gid, vec![pid]));
                }
            } else {
                solo_ids.push(pid);
            }
            if entry.auto_accept {
                accepted_ids.insert(pid);
            }
            account_ids.push(pid);
            players.insert(pid, entry);
            self.reserved_by_account.insert(pid, res_id.clone());
        }

        party_groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
        let mut c1 = 0usize;
        let mut c2 = 0usize;
        for (_, members) in party_groups {
            let sz = members.len();
            let camp = if (c1 <= c2 && c1 + sz <= 5) || c2 + sz > 5 {
                c1 += sz;
                1u8
            } else {
                c2 += sz;
                2u8
            };
            for pid in members {
                camps.insert(pid, camp);
            }
        }
        for pid in solo_ids {
            let camp = if c1 <= c2 {
                c1 += 1;
                1u8
            } else {
                c2 += 1;
                2u8
            };
            camps.insert(pid, camp);
        }

        let all_accepted = !account_ids.is_empty() && accepted_ids.len() == account_ids.len();
        let accept_deadline_ms = if all_accepted {
            None
        } else {
            Some(now_ms + self.config.rank_accept_wait_ms)
        };
        if all_accepted {
            for &pid in &account_ids {
                self.decline_timestamps.remove(&pid);
            }
        }
        self.reservations.insert(
            res_id.clone(),
            Reservation {
                reservation_id: res_id,
                account_ids,
                players,
                camps,
                accepted_ids,
                created_at_ms: now_ms,
                accept_deadline_ms,
                all_accepted,
            },
        );
    }

    /// Accept a ready-check reservation. Returns `Some(reservation)` when all humans have accepted.
    pub fn accept(
        &mut self,
        account_id: u64,
        reservation_id: Option<&str>,
        now_ms: i64,
    ) -> Option<Reservation> {
        self.sweep(now_ms);
        let res_id = match reservation_id {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => self.reserved_by_account.get(&account_id)?.clone(),
        };
        let all_done = {
            let res = self.reservations.get_mut(&res_id)?;
            if !res.account_ids.contains(&account_id) {
                return None;
            }
            res.accepted_ids.insert(account_id);
            if res.accepted_ids.len() >= res.account_ids.len() {
                res.all_accepted = true;
                res.accept_deadline_ms = None;
                true
            } else {
                false
            }
        };
        if all_done {
            if let Some(res) = self.reservations.get(&res_id) {
                for &pid in &res.account_ids {
                    self.decline_timestamps.remove(&pid);
                }
                return Some(res.clone());
            }
        }
        None
    }

    /// Consume a fully accepted reservation once the ranked room has been created.
    pub fn claim_reservation(&mut self, reservation_id: &str) -> Option<Reservation> {
        let ready = self
            .reservations
            .get(reservation_id)
            .map_or(false, |r| r.all_accepted);
        if !ready {
            return None;
        }
        let res = self.reservations.remove(reservation_id)?;
        for &pid in &res.account_ids {
            self.reserved_by_account.remove(&pid);
        }
        Some(res)
    }

    /// Decline a ready-check reservation. Returns `false` if already `all_accepted`.
    pub fn decline(&mut self, account_id: u64, reservation_id: Option<&str>, now_ms: i64) -> bool {
        let res_id = match reservation_id {
            Some(id) if !id.is_empty() => id.to_string(),
            _ => match self.reserved_by_account.get(&account_id) {
                Some(id) => id.clone(),
                None => return false,
            },
        };
        if self.reservations.get(&res_id).map_or(true, |r| {
            r.all_accepted || !r.account_ids.contains(&account_id)
        }) {
            return false;
        }
        if let Some(res) = self.reservations.remove(&res_id) {
            let decliner_party = res.players.get(&account_id).and_then(|e| e.party_id);
            for &pid in &res.account_ids {
                self.reserved_by_account.remove(&pid);
                if pid == account_id {
                    self.record_decline_penalty(pid, now_ms);
                } else if let Some(entry) = res.players.get(&pid) {
                    let same_party = decliner_party.is_some() && entry.party_id == decliner_party;
                    if !same_party && !self.queue.iter().any(|e| e.account_id == pid) {
                        self.queue.insert(0, entry.clone());
                    }
                }
            }
            return true;
        }
        false
    }

    /// Build the S60007 `queue` JSON payload for `account_id`.
    pub fn queue_snapshot_json(&mut self, account_id: u64, now_ms: i64) -> Value {
        self.sweep(now_ms);
        let ban_rem = self.ban_remaining_ms(account_id, now_ms);
        if let Some(res_id) = self.reserved_by_account.get(&account_id).cloned() {
            if let Some(res) = self.reservations.get(&res_id) {
                let rem = res
                    .accept_deadline_ms
                    .map(|dl| (dl - now_ms).max(0))
                    .unwrap_or(0);
                let players: Vec<Value> = res
                    .account_ids
                    .iter()
                    .filter_map(|pid| {
                        let p = res.players.get(pid)?;
                        Some(json!({
                            "account_id": pid,
                            "name": p.name,
                            "avatar_id": p.avatar_id,
                            "camp": res.camps.get(pid).copied().unwrap_or(1),
                            "accepted": res.accepted_ids.contains(pid),
                        }))
                    })
                    .collect();
                return json!({
                    "active": true,
                    "status": "reserved",
                    "ban_remaining_ms": ban_rem,
                    "wait_remaining_ms": rem,
                    "accept": {
                        "reservation_id": res.reservation_id,
                        "remaining_ms": rem,
                        "total_ms": self.config.rank_accept_wait_ms,
                        "all_accepted": res.all_accepted,
                        "accepted_ids": res.accepted_ids.iter().copied().collect::<Vec<_>>(),
                        "human_ids": res.account_ids,
                        "players": players,
                    }
                });
            }
        }
        if let Some(entry) = self.queue.iter().find(|e| e.account_id == account_id) {
            let elapsed = (now_ms - entry.joined_at_ms).max(0);
            let wait_rem = (self.config.rank_wait_ms - elapsed).max(0);
            return json!({
                "active": true,
                "status": "waiting",
                "ban_remaining_ms": ban_rem,
                "wait_remaining_ms": wait_rem,
                "accept": null,
            });
        }
        json!({
            "active": false,
            "status": "idle",
            "wait_remaining_ms": 0,
            "ban_remaining_ms": ban_rem,
            "accept": null,
        })
    }

    /// Lightweight presence check for online player bars.
    pub fn presence_status(&self, account_id: u64) -> Option<&'static str> {
        if self.reserved_by_account.contains_key(&account_id) {
            Some("rank_reserved")
        } else if self.queue.iter().any(|e| e.account_id == account_id) {
            Some("rank_queue")
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_mm() -> RankedMatchmaker {
        RankedMatchmaker::new(QueueConfig {
            rank_wait_ms: 30_000,
            rank_accept_wait_ms: 10_000,
            rank_requeue_cooldown_ms: 3_000,
            rank_decline_window_ms: 60_000,
            rank_decline_limit: 2,
            rank_decline_ban_ms: 300_000,
        })
    }

    #[test]
    fn ten_humans_accept_clears_timer_and_ignores_late_decline() {
        let mut mm = test_mm();
        let mut now = 1_000_000;
        for pid in 2001..=2010 {
            mm.enqueue(pid, format!("P{pid}"), 1, Some(1400), now, false, false)
                .unwrap();
        }
        let res_id = mm
            .reserved_by_account
            .get(&2001)
            .cloned()
            .expect("10 humans match immediately");
        assert_eq!(mm.reservations[&res_id].account_ids.len(), 10);
        assert!(mm.reservations[&res_id].accept_deadline_ms.is_some());

        for pid in 2001..=2009 {
            assert!(mm.accept(pid, Some(&res_id), now).is_none());
        }
        now += 9_950;
        assert!(mm.accept(2010, Some(&res_id), now).is_some());
        assert!(mm.reservations[&res_id].all_accepted);
        assert!(mm.reservations[&res_id].accept_deadline_ms.is_none());

        // Advance past original 10s deadline -> sweep must NOT time it out
        now += 2_500;
        mm.sweep(now);
        assert!(mm.reservations.contains_key(&res_id));

        // Late decline must be ignored with no penalty
        assert!(!mm.decline(2001, Some(&res_id), now));
        assert_eq!(mm.ban_remaining_ms(2001, now), 0);
    }

    #[test]
    fn two_declines_within_60s_bans_5_minutes_and_auto_unlocks() {
        let mut mm = test_mm();
        let mut now = 1_000_000;
        mm.enqueue(4001, "P1".into(), 1, Some(1100), now, false, false)
            .unwrap();
        mm.enqueue(4002, "P2".into(), 1, Some(1100), now, false, false)
            .unwrap();
        now += 31_000;
        mm.sweep(now);
        let res1 = mm.reserved_by_account[&4001].clone();
        assert!(mm.decline(4001, Some(&res1), now));
        assert_eq!(mm.ban_remaining_ms(4001, now), 0);

        // Decline #2 via timeout within 60s
        now += 5_000;
        mm.enqueue(4001, "P1".into(), 1, Some(1100), now, false, false)
            .unwrap();
        now += 31_000;
        mm.sweep(now);
        let res2 = mm.reserved_by_account[&4001].clone();
        mm.accept(4002, Some(&res2), now);
        now += 10_500;
        mm.sweep(now);

        assert_eq!(mm.ban_remaining_ms(4001, now), 300_000);
        assert_eq!(mm.ban_remaining_ms(4002, now), 0);

        now += 65_000;
        let err = mm
            .enqueue(4001, "P1".into(), 1, Some(1100), now, false, false)
            .unwrap_err();
        assert_eq!(err.code, "rank_queue_banned");
        assert!(err.message.contains("3 phút 55 giây"));

        now += 236_000;
        assert_eq!(mm.ban_remaining_ms(4001, now), 0);
        assert!(mm
            .enqueue(4001, "P1".into(), 1, Some(1100), now, false, false)
            .is_ok());
    }

    #[test]
    fn all_tiers_solo_can_bot_fill_after_wait_and_two_humans_match_together() {
        let mut mm = test_mm();
        let mut now = 1_000_000;
        mm.enqueue(5001, "Silver".into(), 1, Some(1299), now, false, false)
            .unwrap();
        assert!(!mm.reserved_by_account.contains_key(&5001));
        now += 30_000;
        mm.sweep(now);
        assert!(mm.reserved_by_account.contains_key(&5001));

        // Gold+ solo (>=1300) also bot-fills after wait timeout instead of hanging forever.
        let mut mm2 = test_mm();
        let mut now2 = 1_000_000;
        mm2.enqueue(5002, "Gold".into(), 1, Some(1800), now2, false, false)
            .unwrap();
        assert!(!mm2.reserved_by_account.contains_key(&5002));
        now2 += 30_000;
        mm2.sweep(now2);
        assert!(mm2.reserved_by_account.contains_key(&5002));

        // When two Gold+ humans queue within the wait window, they still match together.
        let mut mm3 = test_mm();
        let mut now3 = 1_000_000;
        mm3.enqueue(5003, "Gold1".into(), 1, Some(1500), now3, false, false)
            .unwrap();
        mm3.enqueue(5004, "Gold2".into(), 1, Some(1600), now3 + 1_000, false, false)
            .unwrap();
        now3 += 30_000;
        mm3.sweep(now3);
        assert_eq!(
            mm3.reserved_by_account.get(&5003),
            mm3.reserved_by_account.get(&5004)
        );
        assert!(mm3.reserved_by_account.contains_key(&5003));
    }

    #[test]
    fn choose_timeout_tank_never_picks_banned() {
        let banned: HashSet<i64> = [10000113].into_iter().collect();
        let supported: HashSet<i64> = [10000113, 10000001, 10000019, 10000056]
            .into_iter()
            .collect();
        let records = vec![
            OwnedTankRecord {
                uuid: "a".into(),
                tank_id: 10000113,
                level: 6,
                cont_type: 0,
            },
            OwnedTankRecord {
                uuid: "b".into(),
                tank_id: 10000001,
                level: 3,
                cont_type: 0,
            },
            OwnedTankRecord {
                uuid: "c".into(),
                tank_id: 10000019,
                level: 5,
                cont_type: 0,
            },
            OwnedTankRecord {
                uuid: "d".into(),
                tank_id: 10000056,
                level: 6,
                cont_type: 1,
            },
        ];
        // Banned primary -> highest level owned non-banned ("c")
        assert_eq!(
            choose_timeout_tank(&records, "a", &banned, &HashSet::new(), &supported)
                .unwrap()
                .uuid,
            "c"
        );
        // Avoid teammate's tank (10000019) -> picks "b"
        let mates: HashSet<i64> = [10000019].into_iter().collect();
        assert_eq!(
            choose_timeout_tank(&records, "a", &banned, &mates, &supported)
                .unwrap()
                .uuid,
            "b"
        );
        // Valid primary kept
        assert_eq!(
            choose_timeout_tank(&records, "b", &banned, &HashSet::new(), &supported)
                .unwrap()
                .uuid,
            "b"
        );
    }

    #[test]
    fn ranked_party_queues_together_shares_camp_and_cancels_together() {
        let mut mm = RankedMatchmaker::new(QueueConfig {
            rank_wait_ms: 5_000,
            ..QueueConfig::default()
        });
        let t0 = 10_000;
        let members = vec![
            QueueEntry {
                account_id: 7001,
                name: "Host".into(),
                avatar_id: 1,
                rating: Some(1400),
                joined_at_ms: t0,
                immediate: false,
                auto_accept: false,
                party_id: Some(900),
                party_host_id: Some(7001),
                party_name: Some("Đội Xếp Hạng · Host".into()),
            },
            QueueEntry {
                account_id: 7002,
                name: "Mate".into(),
                avatar_id: 2,
                rating: Some(1350),
                joined_at_ms: t0,
                immediate: false,
                auto_accept: false,
                party_id: Some(900),
                party_host_id: Some(7001),
                party_name: Some("Đội Xếp Hạng · Host".into()),
            },
        ];
        mm.enqueue_party(members.clone(), 900, t0).unwrap();
        assert_eq!(mm.queue.len(), 2);

        // Cancel by either member removes the whole party
        let removed = mm.cancel_party(7001);
        assert_eq!(removed.len(), 2);
        assert!(mm.queue.is_empty());

        // Re-enqueue party + a solo opponent -> party stays on camp 1, solo on camp 2
        mm.enqueue_party(members, 900, t0).unwrap();
        mm.enqueue(7003, "Solo".into(), 3, Some(1200), t0, false, false)
            .unwrap();
        mm.sweep(t0 + 5_000);
        let res_id = mm.reserved_by_account.get(&7001).cloned().unwrap();
        assert_eq!(mm.reserved_by_account.get(&7002), Some(&res_id));
        assert_eq!(mm.reserved_by_account.get(&7003), Some(&res_id));
        let res = mm.reservations.get(&res_id).unwrap();
        assert_eq!(res.camps.get(&7001), Some(&1));
        assert_eq!(res.camps.get(&7002), Some(&1));
        assert_eq!(res.camps.get(&7003), Some(&2));
    }

    fn party(ids: &[u64], gid: u64, t: i64) -> Vec<QueueEntry> {
        ids.iter()
            .map(|&id| QueueEntry {
                account_id: id,
                name: format!("p{id}"),
                avatar_id: 1,
                rating: Some(1200),
                joined_at_ms: t,
                immediate: false,
                auto_accept: false,
                party_id: Some(gid),
                party_host_id: Some(ids[0]),
                party_name: Some(format!("Đội {gid}")),
            })
            .collect()
    }

    #[test]
    fn two_parties_queueing_apart_meet_and_lone_party_waits_a_full_minute() {
        let mut mm = RankedMatchmaker::new(QueueConfig::default());
        assert_eq!(mm.config.rank_wait_ms, 60_000);
        let t0 = 1_000_000;
        // Team A (3) queues; alone it must NOT be matched with bots before 60 s.
        mm.enqueue_party(party(&[1, 2, 3], 501, t0), 501, t0).unwrap();
        mm.sweep(t0 + 20_000);
        assert!(mm.reservations.is_empty(), "lone party still waiting for humans");
        // Team B (2) queues 20 s later (old code: A was already matched with bots at 15 s).
        mm.enqueue_party(party(&[4, 5], 502, t0 + 20_000), 502, t0 + 20_000).unwrap();
        mm.sweep(t0 + 59_000);
        assert!(mm.reservations.is_empty(), "nobody has waited a minute yet");
        mm.sweep(t0 + 60_000);
        assert_eq!(mm.reservations.len(), 1, "A and B in ONE match");
        let res = mm.reservations.values().next().unwrap();
        let mut ids = res.account_ids.clone();
        ids.sort();
        assert_eq!(ids, vec![1, 2, 3, 4, 5]);
        let camp_a = res.camps[&1];
        assert!([2, 3].iter().all(|p| res.camps[p] == camp_a), "team A shares a camp");
        assert!([4, 5].iter().all(|p| res.camps[p] != camp_a), "team B on the other camp");

        // A lone party (no one else queues) is bot-filled after exactly one minute.
        let mut mm = RankedMatchmaker::new(QueueConfig::default());
        mm.enqueue_party(party(&[11, 12], 601, t0), 601, t0).unwrap();
        mm.sweep(t0 + 59_999);
        assert!(mm.reservations.is_empty());
        mm.sweep(t0 + 60_000);
        assert_eq!(mm.reservations.len(), 1);

        // A solo player also waits the full minute.
        let mut mm = RankedMatchmaker::new(QueueConfig::default());
        mm.enqueue(21, "solo".into(), 1, Some(1000), t0, false, false).unwrap();
        mm.sweep(t0 + 30_000);
        assert!(mm.reservations.is_empty());
        mm.sweep(t0 + 60_000);
        assert_eq!(mm.reservations.len(), 1);
    }

}
