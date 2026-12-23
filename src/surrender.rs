//! Port of `multiplayer_battle.py` surrender voting (`surrender_status`, `surrender_start`, `surrender_vote`)
//! and `multiplayer_rooms.py` `list_ranked_teams` (`/api/ranked/teams`).

use crate::protocol::{RoomStatus, RoomSummary};
use crate::runtime;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const VOTE_DURATION_SECS: f64 = 20.0;
const COOLDOWN_SECS: f64 = 45.0;
const NOTICE_TTL_SECS: f64 = 6.0;
/// Ranked battles cannot be surrendered before this much play.
const RANKED_LOCK_SECS: f64 = 120.0;

#[derive(Debug, Clone)]
struct SurrenderVote {
    initiator: u64,
    initiator_name: String,
    expires_at: f64,
    duration: f64,
    teammates: Vec<(u64, String)>,
    votes: HashMap<u64, bool>,
    required: usize,
}

#[derive(Debug, Clone)]
struct SurrenderNotice {
    text: String,
    at: f64,
}

#[derive(Default)]
struct SurrenderState {
    votes: HashMap<(u64, u8), SurrenderVote>,
    cooldowns: HashMap<(u64, u8), f64>,
    notices: HashMap<(u64, u8), SurrenderNotice>,
    engines: HashMap<u64, tokio::sync::mpsc::Sender<crate::engine::service::EngineCmd>>,
    /// Ranked rooms only: when the vote opens (infinite until the battle has begun).
    unlocks: HashMap<u64, f64>,
}

impl SurrenderState {
    /// Whole seconds until this room may vote; `None` = open.
    fn locked_for(&self, room_id: u64, now: f64) -> Option<i64> {
        let left = self.unlocks.get(&room_id)? - now;
        (left > 0.0).then(|| left.min(RANKED_LOCK_SECS).ceil() as i64)
    }
}

pub fn register_engine_room(
    room_id: u64,
    tx: tokio::sync::mpsc::Sender<crate::engine::service::EngineCmd>,
) {
    if let Ok(mut st) = state().lock() {
        st.engines.insert(room_id, tx);
    }
}

/// Called before a ranked engine is spawned: no vote while the match is still loading.
pub fn lock_ranked_room(room_id: u64) {
    if let Ok(mut st) = state().lock() {
        st.unlocks.insert(room_id, f64::INFINITY);
    }
}

/// The battle of a ranked room begins in `starts_in_ms` (after the intro).
pub fn ranked_battle_begins(room_id: u64, starts_in_ms: i64) {
    if let Ok(mut st) = state().lock() {
        let unlock = clock_secs() + starts_in_ms.max(0) as f64 / 1000.0 + RANKED_LOCK_SECS;
        st.unlocks.insert(room_id, unlock);
    }
}

pub fn unregister_engine_room(room_id: u64) {
    if let Ok(mut st) = state().lock() {
        st.engines.remove(&room_id);
        st.unlocks.remove(&room_id);
        st.votes.retain(|(rid, _), _| *rid != room_id);
        st.cooldowns.retain(|(rid, _), _| *rid != room_id);
    }
}

fn state() -> &'static Mutex<SurrenderState> {
    static S: OnceLock<Mutex<SurrenderState>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(SurrenderState::default()))
}

fn clock_secs() -> f64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Majority required to pass surrender (matches `_surrender_required`: 1->1, 2->2, 3->2, 4->3, 5->4).
pub fn surrender_required(team_size: usize) -> usize {
    match team_size {
        0 | 1 => 1,
        2 => 2,
        n => (n * 2 + 2) / 3,
    }
}

fn find_player_battle(profile_id: u64) -> Option<(RoomSummary, u8, String, Vec<(u64, String)>)> {
    let gw = runtime::gateway()?;
    let room_id = gw.lobby.room_of_player(profile_id)?;
    let room = gw
        .lobby
        .list_rooms()
        .into_iter()
        .find(|r| r.room_id == room_id)?;
    let has_engine = state()
        .lock()
        .map(|st| st.engines.contains_key(&room_id))
        .unwrap_or(false);
    if room.status != RoomStatus::InBattle && !has_engine {
        return None;
    }
    let me = room.players.iter().find(|p| p.player_id == profile_id)?;
    let camp = me.camp;
    let my_name = me.player_name.clone();
    let teammates: Vec<(u64, String)> = room
        .players
        .iter()
        .filter(|p| p.camp == camp)
        .map(|p| (p.player_id, p.player_name.clone()))
        .collect();
    Some((room, camp, my_name, teammates))
}

fn prune_vote(st: &mut SurrenderState, key: (u64, u8), now: f64) -> bool {
    if let Some(v) = st.votes.get(&key) {
        if now >= v.expires_at {
            st.votes.remove(&key);
            st.cooldowns.insert(key, now + COOLDOWN_SECS);
            st.notices.insert(
                key,
                SurrenderNotice {
                    text: "Hết thời gian bỏ phiếu đầu hàng.".to_string(),
                    at: now,
                },
            );
            return false;
        }
        return true;
    }
    false
}

fn evaluate_vote(
    st: &mut SurrenderState,
    key: (u64, u8),
    teammates: &[(u64, String)],
    now: f64,
) -> &'static str {
    if !prune_vote(st, key, now) {
        return "none";
    }
    if teammates.is_empty() {
        st.votes.remove(&key);
        return "none";
    }
    let active_ids: Vec<u64> = teammates.iter().map(|(id, _)| *id).collect();
    let Some(vote) = st.votes.get_mut(&key) else {
        return "none";
    };
    vote.teammates = teammates.to_vec();
    vote.votes.retain(|pid, _| active_ids.contains(pid));
    vote.required = surrender_required(active_ids.len());
    let yes_cnt = vote.votes.values().filter(|&&b| b).count();
    let no_cnt = vote.votes.values().filter(|&&b| !b).count();
    let req = vote.required;

    if yes_cnt >= req {
        st.votes.remove(&key);
        st.notices.insert(
            key,
            SurrenderNotice {
                text: "Đội đã đồng ý đầu hàng!".to_string(),
                at: now,
            },
        );
        let winner_camp = if key.1 == 1 { 2 } else { 1 };
        if let Some(tx) = st.engines.get(&key.0).cloned() {
            let _ = tx.try_send(crate::engine::service::EngineCmd::Surrender { winner_camp });
        }
        if let Some(gw) = runtime::gateway() {
            gw.lobby.finish_battle(key.0);
        }
        return "passed";
    }
    let max_possible_yes = active_ids.len().saturating_sub(no_cnt);
    if max_possible_yes < req {
        st.votes.remove(&key);
        st.cooldowns.insert(key, now + COOLDOWN_SECS);
        st.notices.insert(
            key,
            SurrenderNotice {
                text: "Bỏ phiếu đầu hàng không được thông qua.".to_string(),
                at: now,
            },
        );
        return "rejected";
    }
    "active"
}

fn build_payload(
    st: &mut SurrenderState,
    room_id: u64,
    camp: u8,
    profile_id: u64,
    teammates: &[(u64, String)],
    now: f64,
) -> Value {
    let key = (room_id, camp);
    if prune_vote(st, key, now) {
        evaluate_vote(st, key, teammates, now);
    }
    let cd_until = st.cooldowns.get(&key).copied().unwrap_or(0.0);
    let cd_sec = if cd_until > now {
        ((cd_until - now + 0.99) as i64).max(0)
    } else {
        0
    }
    .max(st.locked_for(room_id, now).unwrap_or(0));
    let notice = st
        .notices
        .get(&key)
        .filter(|n| now - n.at < NOTICE_TTL_SECS)
        .map(|n| n.text.as_str())
        .unwrap_or("");

    let Some(vote) = st.votes.get(&key) else {
        return json!({
            "success": true,
            "inBattle": true,
            "finished": false,
            "camp": camp,
            "active": false,
            "canStart": cd_sec == 0,
            "canVote": false,
            "cooldownSeconds": cd_sec,
            "teamSize": teammates.len(),
            "required": surrender_required(teammates.len()),
            "notice": notice,
        });
    };

    let slots: Vec<Value> = vote
        .teammates
        .iter()
        .map(|(pid, name)| {
            let v_str = match vote.votes.get(pid) {
                Some(true) => "yes",
                Some(false) => "no",
                None => "pending",
            };
            json!({
                "accountId": pid,
                "name": name,
                "vote": v_str,
                "self": *pid == profile_id,
            })
        })
        .collect();
    let my_vote = match vote.votes.get(&profile_id) {
        Some(true) => "yes",
        Some(false) => "no",
        None => "pending",
    };
    let yes_cnt = vote.votes.values().filter(|&&b| b).count();
    let no_cnt = vote.votes.values().filter(|&&b| !b).count();
    json!({
        "success": true,
        "inBattle": true,
        "finished": false,
        "camp": camp,
        "active": true,
        "canStart": false,
        "canVote": my_vote == "pending",
        "cooldownSeconds": 0,
        "initiatorId": vote.initiator,
        "initiatorName": vote.initiator_name,
        "remainingMs": ((vote.expires_at - now).max(0.0) * 1000.0) as i64,
        "durationMs": (vote.duration * 1000.0) as i64,
        "yes": yes_cnt,
        "no": no_cnt,
        "total": vote.teammates.len(),
        "required": vote.required,
        "myVote": my_vote,
        "slots": slots,
        "notice": notice,
    })
}

pub fn surrender_status(profile_id: u64) -> Value {
    let Some((room, camp, _, teammates)) = find_player_battle(profile_id) else {
        return json!({ "success": true, "inBattle": false, "canStart": false, "active": false, "canVote": false });
    };
    let mut st = state().lock().expect("surrender lock");
    build_payload(
        &mut st,
        room.room_id,
        camp,
        profile_id,
        &teammates,
        clock_secs(),
    )
}

pub fn surrender_start(profile_id: u64) -> Result<Value, String> {
    let Some((room, camp, my_name, teammates)) = find_player_battle(profile_id) else {
        return Err("Chỉ có thể bỏ phiếu đầu hàng khi đang trong trận đấu.".into());
    };
    if teammates.is_empty() {
        return Err("Không có thành viên nào trong đội.".into());
    }
    let now = clock_secs();
    let key = (room.room_id, camp);
    let mut st = state().lock().expect("surrender lock");
    if prune_vote(&mut st, key, now) {
        return Ok(build_payload(
            &mut st,
            room.room_id,
            camp,
            profile_id,
            &teammates,
            now,
        ));
    }
    if let Some(left) = st.locked_for(room.room_id, now) {
        return Err(format!(
            "Trận Xếp Hạng phải chơi đủ 2 phút mới được đầu hàng (còn {}:{:02}).",
            left / 60,
            left % 60
        ));
    }
    let cd = st.cooldowns.get(&key).copied().unwrap_or(0.0);
    if cd > now {
        let wait = ((cd - now + 0.99) as i64).max(1);
        return Err(format!(
            "Vui lòng chờ {} giây trước khi bỏ phiếu lại.",
            wait
        ));
    }
    let mut votes = HashMap::new();
    votes.insert(profile_id, true);
    st.votes.insert(
        key,
        SurrenderVote {
            initiator: profile_id,
            initiator_name: my_name,
            expires_at: now + VOTE_DURATION_SECS,
            duration: VOTE_DURATION_SECS,
            teammates: teammates.clone(),
            votes,
            required: surrender_required(teammates.len()),
        },
    );
    let outcome = evaluate_vote(&mut st, key, &teammates, now);
    let mut payload = build_payload(&mut st, room.room_id, camp, profile_id, &teammates, now);
    payload["outcome"] = json!(outcome);
    Ok(payload)
}

pub fn surrender_vote(profile_id: u64, agree: bool) -> Result<Value, String> {
    let Some((room, camp, _, teammates)) = find_player_battle(profile_id) else {
        return Err("Trận đấu đã kết thúc.".into());
    };
    let now = clock_secs();
    let key = (room.room_id, camp);
    let mut st = state().lock().expect("surrender lock");
    if !prune_vote(&mut st, key, now) {
        return Err("Không có cuộc bỏ phiếu đầu hàng nào đang diễn ra.".into());
    }
    if let Some(v) = st.votes.get_mut(&key) {
        v.votes.insert(profile_id, agree);
    }
    let outcome = evaluate_vote(&mut st, key, &teammates, now);
    let mut payload = build_payload(&mut st, room.room_id, camp, profile_id, &teammates, now);
    payload["outcome"] = json!(outcome);
    Ok(payload)
}

/// Port of `multiplayer_rooms.HUB.list_ranked_teams` for `/api/ranked/teams`.
pub fn list_ranked_teams() -> Vec<Value> {
    let Some(gw) = runtime::gateway() else {
        return Vec::new();
    };
    let mut rooms = gw.lobby.list_rooms();
    rooms.sort_by_key(|r| r.room_id);
    let mut out = Vec::new();
    for r in rooms {
        if r.status != RoomStatus::Waiting || (r.mode != 9 && r.mode != 3) {
            continue;
        }
        let owner = r
            .players
            .iter()
            .find(|p| p.player_id == r.host_id)
            .or_else(|| r.players.first());
        let members: Vec<Value> = r
            .players
            .iter()
            .map(|p| json!({ "name": p.player_name, "level": 1, "ready": p.ready }))
            .collect();
        out.push(json!({
            "roomId": r.room_id,
            "code": format!("{:06}", r.room_id % 1_000_000),
            "name": r.name,
            "ownerName": owner.map(|o| o.player_name.as_str()).unwrap_or("Đội trưởng"),
            "ownerLevel": 1,
            "memberCount": r.players.len(),
            "maxMembers": 5,
            "members": members,
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surrender_required_thresholds() {
        assert_eq!(surrender_required(1), 1);
        assert_eq!(surrender_required(2), 2);
        assert_eq!(surrender_required(3), 2);
        assert_eq!(surrender_required(4), 3);
        assert_eq!(surrender_required(5), 4);
    }

    #[test]
    fn ranked_rooms_open_the_vote_after_two_minutes() {
        let mut st = SurrenderState::default();
        assert_eq!(st.locked_for(7, 0.0), None, "other modes are never locked");
        st.unlocks.insert(7, f64::INFINITY);
        assert_eq!(st.locked_for(7, 5.0), Some(120), "still loading");
        st.unlocks.insert(7, 10.0 + RANKED_LOCK_SECS);
        assert_eq!(st.locked_for(7, 10.0), Some(120));
        assert_eq!(st.locked_for(7, 129.5), Some(1));
        assert_eq!(st.locked_for(7, 130.0), None);

        let team = vec![(1, "A".to_string())];
        let locked = build_payload(&mut st, 7, 1, 1, &team, 100.0);
        assert_eq!((&locked["canStart"], &locked["cooldownSeconds"]), (&json!(false), &json!(30)));
        let open = build_payload(&mut st, 7, 1, 1, &team, 130.0);
        assert_eq!((&open["canStart"], &open["cooldownSeconds"]), (&json!(true), &json!(0)));
    }

    #[test]
    fn surrender_vote_state_machine_pass_and_reject() {
        let mut st = SurrenderState::default();
        let team = vec![(1, "A".to_string()), (2, "B".to_string())];
        let key = (999, 1);
        let mut votes = HashMap::new();
        votes.insert(1, true);
        st.votes.insert(
            key,
            SurrenderVote {
                initiator: 1,
                initiator_name: "A".into(),
                expires_at: 100.0,
                duration: 20.0,
                teammates: team.clone(),
                votes,
                required: 2,
            },
        );
        assert_eq!(evaluate_vote(&mut st, key, &team, 85.0), "active");
        st.votes.get_mut(&key).unwrap().votes.insert(2, false);
        assert_eq!(evaluate_vote(&mut st, key, &team, 86.0), "rejected");
        assert!(st.cooldowns.get(&key).copied().unwrap_or(0.0) > 100.0);
    }
}
