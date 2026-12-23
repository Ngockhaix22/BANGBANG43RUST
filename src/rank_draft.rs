//! Turn-based Ranked draft (Liên Quân style). Not part of the Python server.
//!
//! * Ban: the first three seats of each team ban at the same time.
//! * Pick: 1-2-2-2-2-1, no tank twice in the match.
//! * "Cấm dùm": a seat with a ban slot can ban what a teammate asked for; teammate bots and the
//!   timeout do it on their own.
//! * "Chọn dùm": the seat on turn can lock the tank a teammate asked for and takes that teammate's
//!   later turn in exchange.
//! * Ready: a few seconds for skin / Guild skill / crystals.
//!
//! Pure rules only: time and the random seed come from the caller; networking is in `ws_adapter`.

use crate::ranked_queue::{choose_timeout_tank, loaner_timeout_tank, OwnedTankRecord, RANK_BOT_BAN_POOL};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

pub const BANS_PER_TEAM: usize = 3;
const CHAT_KEEP: usize = 30;
const CHAT_MAX_CHARS: usize = 80;
const CHAT_GAP_MS: i64 = 700;

#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub ban_ms: i64,
    pub pick_ms: i64,
    pub ready_ms: i64,
    /// Shortest `ready` phase, so the final line-up is visible even when everybody is done.
    pub ready_min_ms: i64,
}

pub const TIMING: Timing = Timing {
    ban_ms: 20_000,
    pick_ms: 15_000,
    ready_ms: 10_000,
    ready_min_ms: 3_000,
};

impl Timing {
    /// Longest possible draft in seconds, with slack for the driver's tick.
    pub fn longest_secs(&self) -> u32 {
        ((self.ban_ms + 6 * self.pick_ms + self.ready_ms) / 1000 + 8) as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Ban,
    Pick,
    Ready,
    Done,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Phase::Ban => "ban",
            Phase::Pick => "pick",
            Phase::Ready => "ready",
            Phase::Done => "done",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Seat {
    pub id: u64,
    pub camp: u8,
    pub name: String,
    pub bot: bool,
    /// Tank this seat asked for (to ban during `Ban`, to play during `Pick`); own team only.
    pub want: i64,
    /// Locked tank, 0 until then.
    pub tank: i64,
    /// Look of the locked tank, for the portraits.
    pub external_id: u32,
    pub halo_id: u32,
    pub tank_level: u32,
    pub skin_ok: bool,
    /// Left the room for good: decided at once instead of using up the clock.
    pub gone: bool,
    /// Who locked it on this seat's behalf.
    pub picked_by: Option<String>,
    pub owned: Vec<OwnedTankRecord>,
    pub primary_uuid: String,
    /// Tank a bot would like to play.
    pub bot_pref: i64,
    pub last_chat_ms: i64,
}

#[derive(Clone, Debug)]
pub struct Ban {
    pub seat_id: u64,
    pub done: bool,
    /// 0 = no ban.
    pub tank: i64,
    /// Name of the teammate who asked for it.
    pub asked_by: Option<String>,
}

#[derive(Clone, Debug)]
struct Chat {
    seq: u64,
    camp: u8,
    id: u64,
    name: String,
    text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftError(pub &'static str, pub String);

fn err<T>(code: &'static str, message: &str) -> Result<T, DraftError> {
    Err(DraftError(code, message.to_string()))
}

pub struct Draft {
    pub room_id: u64,
    pub created_ms: i64,
    timing: Timing,
    phase: Phase,
    /// Seats per camp (index 0 = camp 1) in pick order.
    teams: [Vec<Seat>; 2],
    bans: [Vec<Ban>; 2],
    first_camp: u8,
    step: usize,
    started_ms: i64,
    deadline_ms: i64,
    bot_due: HashMap<u64, i64>,
    supported: Vec<i64>,
    bot_pool: Vec<i64>,
    same_role: fn(i64, i64) -> bool,
    chat: Vec<Chat>,
    chat_seq: u64,
    /// Seats locked since the last `take_locks`.
    fresh_locks: Vec<(u64, i64)>,
    rev: u64,
    rng: u64,
}

pub struct Setup {
    pub room_id: u64,
    pub now_ms: i64,
    pub seed: u64,
    pub timing: Timing,
    pub seats: Vec<Seat>,
    /// Tanks that can enter a match (sorted).
    pub supported: Vec<i64>,
    /// Tanks with a bot AI.
    pub bot_pool: Vec<i64>,
    pub same_role: fn(i64, i64) -> bool,
}

/// (camp offset from the first camp, seats) of each pick step.
const STEPS: [(u8, usize); 6] = [(0, 1), (1, 2), (0, 2), (1, 2), (0, 2), (1, 1)];

impl Draft {
    pub fn new(s: Setup) -> Self {
        let mut teams = [Vec::new(), Vec::new()];
        for seat in s.seats {
            teams[usize::from(seat.camp == 2)].push(seat);
        }
        let slots = |t: &Vec<Seat>| -> Vec<Ban> {
            t.iter()
                .take(BANS_PER_TEAM)
                .map(|x| Ban { seat_id: x.id, done: false, tank: 0, asked_by: None })
                .collect()
        };
        let bans = [slots(&teams[0]), slots(&teams[1])];
        let mut d = Self {
            room_id: s.room_id,
            created_ms: s.now_ms,
            timing: s.timing,
            phase: Phase::Ban,
            teams,
            bans,
            first_camp: 1,
            step: 0,
            started_ms: s.now_ms,
            deadline_ms: s.now_ms + s.timing.ban_ms,
            bot_due: HashMap::new(),
            supported: s.supported,
            bot_pool: s.bot_pool,
            same_role: s.same_role,
            chat: Vec::new(),
            chat_seq: 0,
            fresh_locks: Vec::new(),
            rev: 1,
            rng: s.seed | 1,
        };
        d.first_camp = 1 + (d.roll(2) as u8);
        let ids: Vec<u64> = d.seats().filter(|x| x.bot).map(|x| x.id).collect();
        for id in ids {
            let due = s.now_ms + 1500 + d.roll(3000) as i64;
            d.bot_due.insert(id, due);
        }
        d
    }

    /// xorshift64*: only spreads bot choices, nothing here needs to be unpredictable.
    fn roll(&mut self, n: usize) -> usize {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n.max(1)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Grows with every visible change.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn seats(&self) -> impl Iterator<Item = &Seat> {
        self.teams.iter().flatten()
    }

    fn seat(&self, id: u64) -> Option<&Seat> {
        self.seats().find(|s| s.id == id)
    }

    fn seat_mut(&mut self, id: u64) -> Option<&mut Seat> {
        self.teams.iter_mut().flatten().find(|s| s.id == id)
    }

    fn known(&self, id: u64) -> Result<&Seat, DraftError> {
        match self.seat(id) {
            Some(s) => Ok(s),
            None => err("draft_not_member", "Bạn không ở trong phòng xếp hạng này."),
        }
    }

    pub fn banned(&self) -> HashSet<i64> {
        self.bans.iter().flatten().map(|b| b.tank).filter(|&t| t > 0).collect()
    }

    pub fn taken(&self) -> HashSet<i64> {
        self.seats().map(|s| s.tank).filter(|&t| t > 0).collect()
    }

    fn free(&self, tank: i64) -> bool {
        self.supported.binary_search(&tank).is_ok()
            && !self.banned().contains(&tank)
            && !self.taken().contains(&tank)
    }

    /// Camp and seat range of a pick step.
    fn step_seats(&self, step: usize) -> (u8, std::ops::Range<usize>) {
        let (off, n) = STEPS[step];
        let camp = if off == 0 { self.first_camp } else { 3 - self.first_camp };
        let from: usize = STEPS[..step].iter().filter(|s| s.0 == off).map(|s| s.1).sum();
        let len = self.teams[usize::from(camp - 1)].len();
        (camp, from.min(len)..(from + n).min(len))
    }

    /// Seats that have to lock a tank right now.
    pub fn active(&self) -> Vec<u64> {
        if self.phase != Phase::Pick {
            return vec![];
        }
        let (camp, range) = self.step_seats(self.step);
        self.teams[usize::from(camp - 1)][range]
            .iter()
            .filter(|s| s.tank == 0)
            .map(|s| s.id)
            .collect()
    }

    pub fn take_locks(&mut self) -> Vec<(u64, i64)> {
        std::mem::take(&mut self.fresh_locks)
    }

    pub fn set_look(&mut self, id: u64, external_id: u32, halo_id: u32, tank_level: u32) {
        if let Some(s) = self.seat_mut(id) {
            if (s.external_id, s.halo_id, s.tank_level) != (external_id, halo_id, tank_level) {
                (s.external_id, s.halo_id, s.tank_level) = (external_id, halo_id, tank_level);
                self.rev += 1;
            }
        }
    }

    /// Humans still in the room; anybody else is decided automatically.
    pub fn set_present(&mut self, present: &HashSet<u64>) {
        for s in self.teams.iter_mut().flatten() {
            s.gone = !s.bot && !present.contains(&s.id);
        }
    }

    // ---- Player actions -------------------------------------------------------------------

    /// "Tôi muốn": show a tank to the own team. 0 clears it.
    pub fn want(&mut self, id: u64, tank: i64) -> Result<(), DraftError> {
        let s = self.known(id)?;
        match self.phase {
            Phase::Ban => {}
            Phase::Pick if s.tank == 0 => {
                if tank > 0 && !s.owned.iter().any(|t| t.tank_id == tank) {
                    return err("draft_not_owned", "Bạn chưa sở hữu tank này.");
                }
            }
            _ => return err("draft_locked", "Bạn đã khóa tank rồi."),
        }
        if tank > 0 && !self.free(tank) {
            return err("draft_unavailable", "Tank này đã bị cấm hoặc đã có người chọn.");
        }
        if let Some(s) = self.seat_mut(id) {
            s.want = tank.max(0);
        }
        self.rev += 1;
        Ok(())
    }

    /// Uses the caller's ban slot; `tank` 0 = no ban. A teammate asking for that tank is credited.
    pub fn ban(&mut self, id: u64, tank: i64, now: i64) -> Result<(), DraftError> {
        let camp = self.known(id)?.camp;
        if self.phase != Phase::Ban {
            return err("draft_phase", "Đã hết lượt cấm.");
        }
        let c = usize::from(camp - 1);
        let Some(slot) = self.bans[c].iter().position(|b| b.seat_id == id) else {
            return err("draft_no_ban", "Bạn không có lượt cấm. Hãy bấm Tôi muốn để nhờ đồng đội cấm dùm.");
        };
        if self.bans[c][slot].done {
            return err("draft_banned", "Bạn đã dùng lượt cấm rồi.");
        }
        if tank > 0 && !self.free(tank) {
            return err("draft_unavailable", "Tank này đã bị cấm.");
        }
        self.put_ban(c, slot, tank.max(0));
        if self.bans.iter().flatten().all(|b| b.done) {
            self.open_pick(now);
        }
        Ok(())
    }

    fn put_ban(&mut self, c: usize, slot: usize, tank: i64) {
        let holder = self.bans[c][slot].seat_id;
        let asked_by = (tank > 0)
            .then(|| self.teams[c].iter().find(|s| s.id != holder && s.want == tank))
            .flatten()
            .map(|s| s.name.clone());
        self.bans[c][slot] = Ban { seat_id: holder, done: true, tank, asked_by };
        if let Some(s) = self.seat_mut(holder) {
            s.want = 0;
        }
        self.drop_wants(tank);
        self.rev += 1;
    }

    /// A banned / taken tank is public, so nobody keeps asking for it.
    fn drop_wants(&mut self, tank: i64) {
        for s in self.teams.iter_mut().flatten() {
            if tank > 0 && s.want == tank && s.tank == 0 {
                s.want = 0;
            }
        }
    }

    /// Lock the caller's own tank.
    pub fn lock(&mut self, id: u64, tank: i64, now: i64) -> Result<(), DraftError> {
        let s = self.known(id)?;
        if s.tank > 0 {
            return err("draft_locked", "Bạn đã khóa tank rồi.");
        }
        if !self.active().contains(&id) {
            return err("draft_not_turn", "Chưa tới lượt bạn chọn tank.");
        }
        if !s.owned.iter().any(|t| t.tank_id == tank) {
            return err("draft_not_owned", "Bạn chưa sở hữu tank này.");
        }
        if !self.free(tank) {
            return err("draft_unavailable", "Tank này đã bị cấm hoặc đã có người chọn.");
        }
        self.put_lock(id, tank, None);
        self.advance(now);
        Ok(())
    }

    /// "Chọn dùm": lock what `target` asked for now, and take their later turn.
    pub fn pick_for(&mut self, id: u64, target: u64, now: i64) -> Result<(), DraftError> {
        let me = self.known(id)?;
        let (camp, my_name) = (me.camp, me.name.clone());
        if !self.active().contains(&id) {
            return err("draft_not_turn", "Chưa tới lượt bạn chọn tank.");
        }
        let team = &self.teams[usize::from(camp - 1)];
        let (Some(a), Some(b)) = (
            team.iter().position(|s| s.id == id),
            team.iter().position(|s| s.id == target),
        ) else {
            return err("draft_not_teammate", "Chỉ chọn dùm được cho đồng đội.");
        };
        let mate = &team[b];
        if a == b || mate.tank > 0 {
            return err("draft_locked", "Đồng đội này đã có tank.");
        }
        if self.active().contains(&target) {
            return err("draft_their_turn", "Đồng đội này đang tới lượt tự chọn.");
        }
        let tank = mate.want;
        if tank == 0 {
            return err("draft_no_want", "Đồng đội chưa bấm Tôi muốn.");
        }
        if !self.free(tank) || !mate.owned.iter().any(|t| t.tank_id == tank) {
            return err("draft_unavailable", "Tank này đã bị cấm hoặc đã có người chọn.");
        }
        self.teams[usize::from(camp - 1)].swap(a, b);
        self.put_lock(target, tank, Some(my_name));
        self.advance(now);
        Ok(())
    }

    fn put_lock(&mut self, id: u64, tank: i64, by: Option<String>) {
        if let Some(s) = self.seat_mut(id) {
            s.tank = tank;
            s.want = 0;
            s.picked_by = by;
        }
        self.drop_wants(tank);
        self.fresh_locks.push((id, tank));
        self.rev += 1;
    }

    pub fn skin_ok(&mut self, id: u64) -> Result<(), DraftError> {
        if self.known(id)?.tank == 0 {
            return err("draft_no_tank", "Hãy khóa tank trước khi chọn skin.");
        }
        if let Some(s) = self.seat_mut(id) {
            s.skin_ok = true;
        }
        self.rev += 1;
        Ok(())
    }

    /// Team chat; only the own team ever receives it.
    pub fn say(&mut self, id: u64, text: &str, now: i64) -> Result<(), DraftError> {
        let s = self.known(id)?;
        let text: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
            .trim()
            .chars()
            .take(CHAT_MAX_CHARS)
            .collect();
        if text.is_empty() {
            return err("draft_chat_empty", "Hãy nhập nội dung.");
        }
        if now - s.last_chat_ms < CHAT_GAP_MS {
            return err("draft_chat_fast", "Bạn nhắn nhanh quá, chờ một chút nhé.");
        }
        let (camp, name) = (s.camp, s.name.clone());
        if let Some(s) = self.seat_mut(id) {
            s.last_chat_ms = now;
        }
        self.chat_seq += 1;
        self.chat.push(Chat { seq: self.chat_seq, camp, id, name, text });
        if self.chat.len() > 2 * CHAT_KEEP {
            self.chat.drain(..CHAT_KEEP);
        }
        self.rev += 1;
        Ok(())
    }

    // ---- Clock ----------------------------------------------------------------------------

    fn open_pick(&mut self, now: i64) {
        for s in self.teams.iter_mut().flatten() {
            s.want = 0;
        }
        self.phase = Phase::Pick;
        self.step = 0;
        self.open_step(now);
        self.advance(now);
    }

    fn open_step(&mut self, now: i64) {
        self.started_ms = now;
        self.deadline_ms = now + self.timing.pick_ms;
        for id in self.active() {
            if self.seat(id).is_some_and(|s| s.bot) {
                let due = now + 1200 + self.roll(1600) as i64;
                self.bot_due.insert(id, due);
            }
        }
        self.rev += 1;
    }

    /// Moves on while the current step has nobody left to lock.
    fn advance(&mut self, now: i64) {
        while self.phase == Phase::Pick && self.active().is_empty() {
            if self.step + 1 < STEPS.len() {
                self.step += 1;
                self.open_step(now);
            } else {
                self.phase = Phase::Ready;
                self.started_ms = now;
                self.deadline_ms = now + self.timing.ready_ms;
                self.rev += 1;
            }
        }
    }

    /// Bots, players who left, timeouts. Returns whether anything visible changed.
    pub fn tick(&mut self, now: i64) -> bool {
        let before = self.rev;
        match self.phase {
            Phase::Ban => self.tick_ban(now),
            Phase::Pick => self.tick_pick(now),
            Phase::Ready => {
                let all = self.seats().all(|s| s.bot || s.gone || s.skin_ok);
                if now >= self.deadline_ms
                    || (all && now >= self.started_ms + self.timing.ready_min_ms)
                {
                    self.phase = Phase::Done;
                    self.rev += 1;
                }
            }
            Phase::Done => {}
        }
        self.rev != before
    }

    fn tick_ban(&mut self, now: i64) {
        let late = now >= self.deadline_ms;
        for c in 0..2 {
            for slot in 0..self.bans[c].len() {
                if self.bans[c][slot].done {
                    continue;
                }
                let holder = self.bans[c][slot].seat_id;
                let Some(s) = self.seat(holder) else { continue };
                let (bot, own) = (s.bot, s.want);
                let due = bot && now >= *self.bot_due.get(&holder).unwrap_or(&0);
                if !(late || due || s.gone) {
                    continue;
                }
                // Own wish, then "cấm dùm" for a teammate without a slot, then (bots) the pool.
                let mut tank = own;
                if tank == 0 {
                    let pending: HashSet<u64> = self.bans[c]
                        .iter()
                        .filter(|b| !b.done && !late)
                        .map(|b| b.seat_id)
                        .collect();
                    tank = self.teams[c]
                        .iter()
                        .find(|s| s.want > 0 && !pending.contains(&s.id))
                        .map_or(0, |s| s.want);
                }
                if tank == 0 && bot {
                    let pool: Vec<i64> =
                        RANK_BOT_BAN_POOL.iter().copied().filter(|&t| self.free(t)).collect();
                    if !pool.is_empty() {
                        tank = pool[self.roll(pool.len())];
                    }
                }
                self.put_ban(c, slot, tank);
            }
        }
        if self.bans.iter().flatten().all(|b| b.done) {
            self.open_pick(now);
        }
    }

    fn tick_pick(&mut self, now: i64) {
        let late = now >= self.deadline_ms;
        for id in self.active() {
            let Some(s) = self.seat(id) else { continue };
            let due = s.bot && now >= *self.bot_due.get(&id).unwrap_or(&0);
            if !(late || due || s.gone) {
                continue;
            }
            let tank = if s.bot { self.bot_choice(id) } else { self.auto_choice(id) };
            self.put_lock(id, tank, None);
        }
        self.advance(now);
    }

    /// Timeout of a human: their wish, their main tank, their best free tank, a loaner.
    fn auto_choice(&self, id: u64) -> i64 {
        let Some(s) = self.seat(id) else { return 0 };
        if s.want > 0 && self.free(s.want) {
            return s.want;
        }
        let (banned, taken) = (self.banned(), self.taken());
        let blocked: HashSet<i64> = banned.union(&taken).copied().collect();
        let supported: HashSet<i64> = self.supported.iter().copied().collect();
        choose_timeout_tank(&s.owned, &s.primary_uuid, &blocked, &HashSet::new(), &supported)
            .map(|t| t.tank_id)
            .or_else(|| loaner_timeout_tank(&blocked, &HashSet::new(), &self.supported))
            .unwrap_or(10_000_001)
    }

    fn bot_choice(&mut self, id: u64) -> i64 {
        let Some(s) = self.seat(id) else { return 0 };
        let (camp, pref) = (s.camp, s.bot_pref);
        // Leave alone what a teammate is waiting to pick.
        let asked: HashSet<i64> = self.teams[usize::from(camp - 1)]
            .iter()
            .filter(|s| s.tank == 0)
            .map(|s| s.want)
            .collect();
        let ok: Vec<i64> = self
            .bot_pool
            .iter()
            .copied()
            .filter(|&t| self.free(t) && !asked.contains(&t))
            .collect();
        if ok.contains(&pref) {
            return pref;
        }
        let role: Vec<i64> = ok.iter().copied().filter(|&t| (self.same_role)(t, pref)).collect();
        let from = if role.is_empty() { ok } else { role };
        if from.is_empty() {
            return self.auto_choice(id);
        }
        from[self.roll(from.len())]
    }

    // ---- What one team sees ---------------------------------------------------------------

    /// Wishes and chat stay inside `camp`; bans and locked tanks are public. Who the other team is
    /// stays hidden until the loading screen.
    pub fn view(&self, camp: u8, now: i64) -> Value {
        let active = self.active();
        let team = |c: u8| -> Vec<Value> {
            let i = usize::from(c - 1);
            self.teams[i]
                .iter()
                .enumerate()
                .map(|(n, s)| {
                    let ban = self.bans[i].iter().find(|b| b.seat_id == s.id);
                    json!({
                        "account_id": s.id,
                        "name": if c == camp { s.name.clone() } else { hidden_name(n) },
                        "bot": c == camp && s.bot,
                        "tank_id": s.tank,
                        "external_id": s.external_id,
                        "halo_id": s.halo_id,
                        "tank_level": s.tank_level,
                        "want_id": if c == camp { s.want } else { 0 },
                        "active": active.contains(&s.id)
                            || (self.phase == Phase::Ban && ban.is_some_and(|b| !b.done)),
                        "can_ban": ban.is_some(),
                        "ban_done": ban.is_some_and(|b| b.done),
                        "picked_by": if c == camp { s.picked_by.clone() } else { None },
                        "skin_ok": s.skin_ok || s.bot,
                    })
                })
                .collect()
        };
        let bans = |c: u8| -> Vec<Value> {
            self.bans[usize::from(c - 1)]
                .iter()
                .map(|b| {
                    json!({
                        "tank_id": b.tank,
                        "done": b.done,
                        "asked_by": if c == camp { b.asked_by.clone() } else { None },
                    })
                })
                .collect()
        };
        let steps: Vec<Value> = (0..STEPS.len())
            .map(|i| {
                let (c, range) = self.step_seats(i);
                json!({"camp": c, "count": range.len()})
            })
            .collect();
        let chat: Vec<Value> = {
            let mine: Vec<&Chat> = self.chat.iter().filter(|m| m.camp == camp).collect();
            mine[mine.len().saturating_sub(CHAT_KEEP)..]
                .iter()
                .map(|m| json!({"seq": m.seq, "account_id": m.id, "name": m.name, "text": m.text}))
                .collect()
        };
        json!({
            "v": 1,
            "rev": self.rev,
            "phase": self.phase.name(),
            "camp": camp,
            "step": self.step,
            "steps": steps,
            "remaining_ms": (self.deadline_ms - now).max(0),
            "total_ms": self.deadline_ms - self.started_ms,
            "teams": {"1": team(1), "2": team(2)},
            "bans": {"1": bans(1), "2": bans(2)},
            "chat": chat,
        })
    }
}

/// What players see instead of the name of the `n`-th (from 0) opponent before the loading screen.
pub fn hidden_name(n: usize) -> String {
    format!("Đối thủ {}", n + 1)
}

/// Drafts by room id. A finished draft stays until its room is torn down (its bans still matter
/// for the line-up check at launch).
pub fn global() -> &'static Mutex<HashMap<u64, Draft>> {
    static CELL: OnceLock<Mutex<HashMap<u64, Draft>>> = OnceLock::new();
    CELL.get_or_init(Default::default)
}

pub fn with<T>(room_id: u64, f: impl FnOnce(&mut Draft) -> T) -> Option<T> {
    global().lock().ok()?.get_mut(&room_id).map(f)
}

pub fn insert(d: Draft) {
    if let Ok(mut m) = global().lock() {
        let now = d.created_ms;
        m.retain(|_, x| now - x.created_ms < 2 * 3600 * 1000);
        m.insert(d.room_id, d);
    }
}

pub fn remove(room_id: u64) {
    if let Ok(mut m) = global().lock() {
        m.remove(&room_id);
    }
}

pub fn exists(room_id: u64) -> bool {
    global().lock().map(|m| m.contains_key(&room_id)).unwrap_or(false)
}

/// Still choosing, i.e. native select / confirm packets must go through the turn rules.
pub fn running(room_id: u64) -> bool {
    with(room_id, |d| d.phase() != Phase::Done).unwrap_or(false)
}

pub fn banned_tanks(room_id: u64) -> HashSet<i64> {
    with(room_id, |d| d.banned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 10_000_000;

    fn seat(id: u64, camp: u8, bot: bool) -> Seat {
        Seat {
            id,
            camp,
            bot,
            name: format!("P{id}"),
            owned: (1..=30)
                .map(|n| OwnedTankRecord { uuid: format!("{id}-{n}"), tank_id: T + n, level: 5, cont_type: 0 })
                .collect(),
            primary_uuid: format!("{id}-7"),
            bot_pref: T + 40 + id as i64,
            ..Default::default()
        }
    }

    /// Humans 1..=h1 on camp 1 and 6..6+h2 on camp 2, bots elsewhere; camp 1 starts.
    fn draft(h1: u64, h2: u64) -> Draft {
        let seats = (1..=10u64)
            .map(|i| if i <= 5 { seat(i, 1, i > h1) } else { seat(i, 2, i - 5 > h2) })
            .collect();
        let mut d = Draft::new(Setup {
            room_id: 1,
            now_ms: 0,
            seed: 99,
            timing: TIMING,
            seats,
            supported: (1..=130).map(|n| T + n).collect(),
            bot_pool: (31..=70).map(|n| T + n).collect(),
            same_role: |_, _| true,
        });
        d.first_camp = 1;
        d
    }

    fn all_ban(d: &mut Draft, now: i64) {
        for (k, id) in [1u64, 2, 3, 6, 7, 8].into_iter().enumerate() {
            d.ban(id, T + 20 + k as i64, now).unwrap();
        }
    }

    #[test]
    fn full_human_draft_follows_1_2_2_2_2_1_and_never_repeats_a_tank() {
        let mut d = draft(5, 5);
        assert_eq!(d.ban(4, T + 20, 0).unwrap_err().0, "draft_no_ban");
        d.ban(1, T + 20, 0).unwrap();
        assert_eq!(d.ban(6, T + 20, 0).unwrap_err().0, "draft_unavailable", "same ban twice");
        assert_eq!(d.ban(1, T + 21, 0).unwrap_err().0, "draft_banned");
        for (id, t) in [(2u64, 21), (3, 0), (6, 23), (7, 24)] {
            d.ban(id, if t == 0 { 0 } else { T + t }, 0).unwrap();
        }
        assert_eq!(d.phase(), Phase::Ban);
        d.ban(8, T + 25, 1000).unwrap();
        assert_eq!(d.phase(), Phase::Pick, "opens as soon as the last ban is in");

        let mut order = vec![];
        let mut n = 0;
        while d.phase() == Phase::Pick {
            let active = d.active();
            order.push(active.len());
            let camp = d.seat(active[0]).unwrap().camp;
            let other = d.seats().find(|s| s.camp != camp && s.tank == 0).map(|s| s.id);
            if let Some(o) = other {
                assert_eq!(d.lock(o, T + 1, 2000).unwrap_err().0, "draft_not_turn");
            }
            for id in active {
                n += 1;
                assert_eq!(d.lock(id, T + 20, 2000).unwrap_err().0, "draft_unavailable");
                assert_eq!(d.lock(id, T + 99, 2000).unwrap_err().0, "draft_not_owned");
                d.lock(id, T + n, 2000).unwrap();
                if d.phase() == Phase::Pick {
                    let next = d.active()[0];
                    assert_eq!(d.lock(next, T + n, 2000).unwrap_err().0, "draft_unavailable");
                }
            }
        }
        assert_eq!(order, [1, 2, 2, 2, 2, 1]);
        assert_eq!((d.phase(), d.taken().len()), (Phase::Ready, 10));
        assert_eq!(d.take_locks().len(), 10);
        // Everybody confirms the skin: starts after the short minimum, not the full 10 s.
        for id in 1..=10 {
            d.skin_ok(id).unwrap();
        }
        d.tick(2000 + TIMING.ready_min_ms - 1);
        assert_eq!(d.phase(), Phase::Ready);
        d.tick(2000 + TIMING.ready_min_ms);
        assert_eq!(d.phase(), Phase::Done);
    }

    #[test]
    fn picking_for_a_teammate_swaps_turns() {
        let mut d = draft(5, 5);
        all_ban(&mut d, 0);
        assert_eq!(d.pick_for(1, 4, 0).unwrap_err().0, "draft_no_want");
        d.want(4, T + 9).unwrap();
        d.want(6, T + 9).unwrap();
        assert_eq!(d.pick_for(1, 6, 0).unwrap_err().0, "draft_not_teammate");
        d.pick_for(1, 4, 0).unwrap();
        let mate = d.seat(4).unwrap();
        assert_eq!((mate.tank, mate.picked_by.as_deref()), (T + 9, Some("P1")));
        assert_eq!(d.seat(6).unwrap().want, 0, "the enemy cannot keep asking for it");
        assert_eq!(d.active(), [6, 7]);
        for (id, t) in [(6u64, 1), (7, 2)] {
            d.lock(id, T + t, 0).unwrap();
        }
        assert_eq!(d.active(), [2, 3]);
        d.want(3, T + 5).unwrap();
        assert_eq!(d.pick_for(2, 3, 0).unwrap_err().0, "draft_their_turn");
        for (id, t) in [(2u64, 3), (3, 4), (8, 5), (9, 6)] {
            d.lock(id, T + t, 0).unwrap();
        }
        assert_eq!(d.active(), [1, 5], "seat 1 picks at seat 4's old turn");
    }

    #[test]
    fn bans_asked_by_teammates_are_used_by_the_holder_the_bots_and_the_timeout() {
        // Holder bans what seat 4 asked for.
        let mut d = draft(5, 5);
        d.want(4, T + 20).unwrap();
        d.ban(1, T + 20, 0).unwrap();
        assert_eq!(d.bans[0][0].asked_by.as_deref(), Some("P4"));
        assert_eq!(d.seat(4).unwrap().want, 0);
        // Timeout: seat 5's wish goes to an idle slot; the other idle slots ban nothing.
        d.want(5, T + 21).unwrap();
        d.tick(TIMING.ban_ms);
        assert_eq!(d.phase(), Phase::Pick);
        assert_eq!(d.banned(), HashSet::from([T + 20, T + 21]));
        // A bot teammate does it well before the timeout.
        let mut d = draft(1, 1);
        d.ban(1, T + 22, 0).unwrap();
        d.want(1, T + 23).unwrap();
        d.tick(4600);
        assert!(d.banned().contains(&(T + 23)));
    }

    #[test]
    fn afk_players_get_their_wish_then_their_main_tank_and_never_stall() {
        let mut d = draft(5, 5);
        all_ban(&mut d, 0);
        d.want(1, T + 11).unwrap();
        let mut now = 0;
        let mut steps = 0;
        while d.phase() == Phase::Pick {
            now += TIMING.pick_ms;
            assert!(d.tick(now));
            steps += 1;
        }
        assert_eq!(steps, 6);
        assert_eq!(d.seat(1).unwrap().tank, T + 11);
        assert_eq!(d.seat(6).unwrap().tank, T + 7, "main tank");
        assert_eq!(d.taken().len(), 10);
        now += TIMING.ready_ms;
        d.tick(now);
        assert_eq!(d.phase(), Phase::Done);
        assert!(TIMING.ban_ms + now <= i64::from(TIMING.longest_secs()) * 1000);
    }

    #[test]
    fn owner_of_only_banned_tanks_gets_a_loaner() {
        let mut d = draft(5, 5);
        d.seat_mut(1).unwrap().owned.truncate(1);
        d.ban(6, T + 1, 0).unwrap();
        d.tick(TIMING.ban_ms);
        d.tick(TIMING.ban_ms + TIMING.pick_ms);
        let t = d.seat(1).unwrap().tank;
        assert!(t > 0 && t != T + 1);
    }

    #[test]
    fn one_human_with_nine_bots_is_quick() {
        let mut d = draft(1, 0);
        let mut now = 0;
        while d.phase() != Phase::Done {
            now += 200;
            d.tick(now);
            if d.phase() == Phase::Ban && now == 2000 {
                d.ban(1, T + 5, now).unwrap();
            }
            if d.active().contains(&1) {
                d.lock(1, T + 8, now).unwrap();
                d.skin_ok(1).unwrap();
            }
            assert!(now < 40_000);
        }
        assert!(now < 26_000, "took {now} ms");
        assert_eq!((d.banned().len(), d.taken().len()), (6, 10));
    }

    #[test]
    fn a_player_who_left_does_not_hold_up_the_others() {
        let mut d = draft(5, 5);
        all_ban(&mut d, 0);
        d.set_present(&(2..=10).collect());
        d.tick(200);
        assert_eq!(d.active(), [6, 7]);
        assert_eq!(d.seat(1).unwrap().tank, T + 7);
    }

    #[test]
    fn wishes_and_chat_stay_inside_the_team() {
        let mut d = draft(5, 5);
        d.want(4, T + 9).unwrap();
        d.say(4, "  Cấm\n dùm  ", 9000).unwrap();
        assert_eq!(d.say(4, "spam", 9100).unwrap_err().0, "draft_chat_fast");
        d.say(5, &"x".repeat(500), 9100).unwrap();
        let (own, enemy) = (d.view(1, 0), d.view(2, 0));
        assert_eq!(own["teams"]["1"][3]["want_id"], T + 9);
        assert_eq!(enemy["teams"]["1"][3]["want_id"], 0);
        assert_eq!(own["chat"][0]["text"], "Cấm  dùm");
        assert_eq!(own["chat"][1]["text"].as_str().unwrap().len(), CHAT_MAX_CHARS);
        assert_eq!(enemy["chat"], json!([]));
        assert!(!enemy.to_string().contains(&(T + 9).to_string()));
    }

    #[test]
    fn the_other_team_is_anonymous() {
        let mut d = draft(3, 5);
        d.put_lock(2, T + 9, Some("P1".into()));
        let (own, enemy) = (d.view(1, 0), d.view(2, 0));
        assert_eq!(own["teams"]["1"][1]["name"], "P2");
        assert_eq!(own["teams"]["1"][1]["picked_by"], "P1");
        assert_eq!(own["teams"]["2"][0]["name"], "Đối thủ 1");
        let hidden = &enemy["teams"]["1"];
        assert_eq!((&hidden[1]["name"], &hidden[1]["tank_id"]), (&json!("Đối thủ 2"), &json!(T + 9)));
        assert_eq!((&hidden[1]["picked_by"], &hidden[4]["bot"]), (&Value::Null, &json!(false)));
    }
}
