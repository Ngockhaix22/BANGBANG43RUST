//! Process-wide runtime registry shared by the WebSocket gateway and the HTTP API, like the
//! single-process Python server (`characters._sessions`, `player_ops._ACTIVE_CONNS`).
//!
//! * native game sessions: `C51` login issues a random key bound to the profile for 1 hour;
//!   `C54` bind must present the same `(key, profile)` (`characters.bind`).
//! * online players with a kick channel (`player_ops.kick_user`, admin "online/kick").
//! * a weak handle to the in-process gateway so HTTP endpoints can reach live battles/rooms.

use crate::gateway::GatewayState;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use tokio::sync::watch;

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_ms() -> i64 {
    now_s() * 1000
}

// ------------------------------------------------------------------ native sessions

fn sessions() -> &'static Mutex<HashMap<u32, (u64, i64)>> {
    static CELL: OnceLock<Mutex<HashMap<u32, (u64, i64)>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `characters._login_identity`: returns `(key, expires)` for a verified profile.
pub fn issue_session(profile_id: u64) -> (u32, i64) {
    let mut m = sessions().lock().expect("sessions");
    let t = now_s();
    m.retain(|_, v| v.1 >= t);
    let mut key: u32 = rand::random();
    while key == 0 || m.contains_key(&key) {
        key = rand::random();
    }
    let exp = t + 3600;
    m.insert(key, (profile_id, exp));
    (key, exp)
}

/// `characters.bind`.
pub fn bind_session(key: u32, profile_id: u64) -> bool {
    let m = sessions().lock().expect("sessions");
    matches!(m.get(&key), Some(&(pid, exp)) if pid == profile_id && exp >= now_s())
}

/// `characters.invalidate_profile_sessions` (admin reset/delete/kick).
pub fn invalidate_profile_sessions(profile_id: u64) {
    sessions()
        .lock()
        .expect("sessions")
        .retain(|_, v| v.0 != profile_id);
}

// ------------------------------------------------------------------ online registry

#[derive(Clone, Debug)]
pub struct OnlineEntry {
    pub profile_id: u64,
    pub username: String,
    pub ip: String,
    pub since_ms: i64,
    kick_tx: watch::Sender<Option<String>>,
}

fn online() -> &'static Mutex<HashMap<u64, OnlineEntry>> {
    static CELL: OnceLock<Mutex<HashMap<u64, OnlineEntry>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Registers a gate connection; the receiver yields a reason when the player must be kicked.
pub fn register_online(
    profile_id: u64,
    username: &str,
    ip: &str,
) -> watch::Receiver<Option<String>> {
    let (tx, rx) = watch::channel(None);
    let mut m = online().lock().expect("online");
    if let Some(old) = m.remove(&profile_id) {
        let _ = old
            .kick_tx
            .send(Some("Tài khoản đã đăng nhập ở nơi khác.".into()));
    }
    m.insert(
        profile_id,
        OnlineEntry {
            profile_id,
            username: username.to_string(),
            ip: ip.to_string(),
            since_ms: now_ms(),
            kick_tx: tx,
        },
    );
    rx
}

pub fn unregister_online(profile_id: u64, rx: &watch::Receiver<Option<String>>) {
    let mut m = online().lock().expect("online");
    if let Some(e) = m.get(&profile_id) {
        if e.kick_tx.subscribe().same_channel(rx) {
            m.remove(&profile_id);
        }
    }
}

pub fn online_list() -> Vec<OnlineEntry> {
    let mut v: Vec<OnlineEntry> = online().lock().expect("online").values().cloned().collect();
    v.sort_by_key(|e| e.since_ms);
    v
}

pub fn online_count() -> usize {
    online().lock().expect("online").len()
}

pub fn is_online(username: &str) -> bool {
    online()
        .lock()
        .expect("online")
        .values()
        .any(|e| e.username.eq_ignore_ascii_case(username))
}

/// `player_ops.kick_user`: returns true when a live connection was signalled.
pub fn kick_user(username: &str, reason: &str) -> bool {
    let m = online().lock().expect("online");
    let mut hit = false;
    for e in m
        .values()
        .filter(|e| e.username.eq_ignore_ascii_case(username))
    {
        let _ = e.kick_tx.send(Some(reason.to_string()));
        hit = true;
    }
    hit
}

pub fn kick_profile(profile_id: u64, reason: &str) -> bool {
    let m = online().lock().expect("online");
    match m.get(&profile_id) {
        Some(e) => {
            let _ = e.kick_tx.send(Some(reason.to_string()));
            true
        }
        None => false,
    }
}

// ------------------------------------------------------------------ in-process gateway

fn gateway_cell() -> &'static Mutex<Weak<GatewayState>> {
    static CELL: OnceLock<Mutex<Weak<GatewayState>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(Weak::new()))
}

pub fn set_gateway(state: &Arc<GatewayState>) {
    *gateway_cell().lock().expect("gateway") = Arc::downgrade(state);
}

pub fn gateway() -> Option<Arc<GatewayState>> {
    gateway_cell().lock().expect("gateway").upgrade()
}

/// Immediately pushes authoritative `py_storage` wallet (`S1039`) and optional bag containers
/// (`S1100` containers 2 & 3) to an online player's Gate WebSocket so HUD currency updates live
/// right after HTTP claims (gifts, quests, VIP, wheel, giftcodes, admin edits).
pub fn push_wallet_sync(db: &crate::db::DbStore, profile_id: u64, sync_bags: bool) {
    let Some(gw) = gateway() else {
        return;
    };
    if let Ok(Some(w)) = db.with_conn(|c| Ok(crate::py_storage::read_wallet(c, profile_id))) {
        let cur = crate::db::CurrencyState {
            cash: w[0],
            golden: w[1],
            silver: w[2],
            honor: w[3],
            crystal: w[4],
            present_point: w[5],
        };
        gw.send_to_peer(
            profile_id,
            crate::gateway::PeerEvent::SendFrame(crate::sixcube::encode_s1039_currency_updated(
                &cur,
            )),
        );
    }
    if sync_bags {
        for cid in [2u32, 3u32, 4u32, 6u32, 7u32, 9u32] {
            let rows = db.load_bag_container(profile_id, cid);
            gw.send_to_peer(
                profile_id,
                crate::gateway::PeerEvent::SendFrame(crate::sixcube::encode_s1100_container_rows(
                    cid, &rows,
                )),
            );
        }
    }
}

/// Push fresh unread mailbox count (`S1230` + `S60001` changed) to a live WS player so the
/// lobby envelope icon lights up immediately after receiving giftcode or admin mail.
/// Re-send the garage (S1150) to an online player after a tank was granted outside the WS flow.
pub fn push_garage_sync(db: &crate::db::DbStore, profile_id: u64) {
    let Some(gw) = gateway() else {
        return;
    };
    if let Ok(tanks) = db.load_garage_tanks(profile_id) {
        let tanks: Vec<_> = tanks
            .into_iter()
            .filter(|t| crate::engine::kits::is_ported(t.tank_id as i64))
            .collect();
        gw.send_to_peer(
            profile_id,
            crate::gateway::PeerEvent::SendFrame(crate::sixcube::encode_s1150_garage_rows(&tanks)),
        );
    }
}

pub fn push_mailbox_unread(db: &crate::db::DbStore, profile_id: u64) {
    let Some(gw) = gateway() else {
        return;
    };
    let unread = crate::mail::unread_count(db, profile_id);
    if let Ok(frame) = crate::sixcube::encode_sixcube_frame(1230, &(unread as i32).to_le_bytes()) {
        gw.send_to_peer(profile_id, crate::gateway::PeerEvent::SendFrame(frame));
    }
    let pending: u32 = db
        .with_conn(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM offline_mail_v1 WHERE profile_id = ?1 AND claimed_at IS NULL",
                rusqlite::params![profile_id as i64],
                |r| r.get::<_, u32>(0),
            )
            .unwrap_or(unread))
        })
        .unwrap_or(unread);
    let payload = serde_json::json!({
        "v": 1,
        "request_id": "",
        "action": "changed",
        "ok": true,
        "unread": unread,
        "pending": pending,
    });
    let mut w = crate::sixcube::BinWriter::new();
    w.string(&payload.to_string());
    if let Ok(frame) = crate::sixcube::encode_sixcube_frame(60001, &w.finish()) {
        gw.send_to_peer(profile_id, crate::gateway::PeerEvent::SendFrame(frame));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_requires_issued_key_for_same_profile() {
        let (k, _) = issue_session(4242);
        assert!(bind_session(k, 4242));
        assert!(!bind_session(k, 4243));
        assert!(!bind_session(k.wrapping_add(1), 4242));
        invalidate_profile_sessions(4242);
        assert!(!bind_session(k, 4242));
    }

    #[test]
    fn kick_signals_registered_connection() {
        let mut rx = register_online(777001, "kick_me", "127.0.0.1");
        assert!(is_online("KICK_ME"));
        assert!(kick_user("kick_me", "bye"));
        assert!(rx.has_changed().unwrap());
        assert_eq!(rx.borrow_and_update().as_deref(), Some("bye"));
        unregister_online(777001, &rx);
        assert!(!is_online("kick_me"));
    }
}
