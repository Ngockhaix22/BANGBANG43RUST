//! Thread-safe in-memory Lobby Chat engine (`world`, `room`, `team`, `guild`, `whisper`).
//! Mirrors the HTTP contract of `d:\BANGBANG\server\lobby_chat.py` without modifying anything in `d:\BANGBANG\`.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_RING_MESSAGES: usize = 200;
const RATE_LIMIT_MS: u64 = 500;
const ONLINE_TTL_MS: u64 = 120_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatIdentity {
    pub username: String,
    pub name: String,
    pub profile_id: u64,
    pub level: u8,
    pub avatar: u32,
    #[serde(rename = "guildId", default)]
    pub guild_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: u64,
    pub ts: u64,
    #[serde(rename = "createdMs")]
    pub created_ms: u64,
    pub channel: String,
    pub from: String,
    #[serde(rename = "senderName")]
    pub sender_name: String,
    #[serde(rename = "fromUser")]
    pub from_user: String,
    #[serde(rename = "senderUser")]
    pub sender_user: String,
    #[serde(rename = "fromProfileId")]
    pub from_profile_id: u64,
    pub level: u8,
    #[serde(rename = "senderLevel")]
    pub sender_level: u8,
    #[serde(rename = "senderVip")]
    pub sender_vip: u8,
    pub avatar: u32,
    #[serde(rename = "guildId", default)]
    pub guild_id: u64,
    #[serde(rename = "roomId", default)]
    pub room_id: u64,
    #[serde(default)]
    pub camp: u8,
    pub text: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(rename = "targetUser", default)]
    pub target_user: String,
    #[serde(rename = "targetName", default)]
    pub target_name: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerAnnouncement {
    pub id: u64,
    pub text: String,
    pub sender: String,
    pub duration_sec: u64,
    pub sound: bool,
    pub created_ms: u64,
    pub expires_ms: u64,
}

#[derive(Debug)]
struct ChatInner {
    next_id: u64,
    messages: VecDeque<ChatMessage>,
    last_send_ms: HashMap<String, u64>,
    online: HashMap<String, (ChatIdentity, u64)>,
    announcement: String,
    announcement_obj: Option<ServerAnnouncement>,
    announcement_seq: u64,
}

#[derive(Debug, Clone)]
pub struct ChatStore {
    inner: Arc<Mutex<ChatInner>>,
}

impl Default for ChatStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatStore {
    pub fn new() -> Self {
        let messages = VecDeque::with_capacity(MAX_RING_MESSAGES);
        Self {
            inner: Arc::new(Mutex::new(ChatInner {
                next_id: 1,
                messages,
                last_send_ms: HashMap::new(),
                online: HashMap::new(),
                announcement: String::new(),
                announcement_obj: None,
                announcement_seq: 0,
            })),
        }
    }

    pub fn touch_online(&self, ident: &ChatIdentity) -> Vec<ChatIdentity> {
        let now = now_ms();
        let mut st = self.inner.lock().expect("chat mutex poisoned");
        st.online
            .insert(ident.username.clone(), (ident.clone(), now));
        st.online
            .retain(|_, (_, ts)| now.saturating_sub(*ts) <= ONLINE_TTL_MS);
        st.online.values().map(|(id, _)| id.clone()).collect()
    }

    pub fn list_messages(
        &self,
        ident: &ChatIdentity,
        since_id: u64,
    ) -> (Vec<ChatMessage>, u64, Vec<ChatIdentity>, String) {
        self.list_messages_for_room(ident, since_id, (0, 0))
    }

    pub fn list_messages_for_room(
        &self,
        ident: &ChatIdentity,
        since_id: u64,
        (live_room_id, live_camp): (u64, u8),
    ) -> (Vec<ChatMessage>, u64, Vec<ChatIdentity>, String) {
        let now = now_ms();
        let mut st = self.inner.lock().expect("chat mutex poisoned");
        st.online
            .insert(ident.username.clone(), (ident.clone(), now));
        st.online
            .retain(|_, (_, ts)| now.saturating_sub(*ts) <= ONLINE_TTL_MS);

        let msgs: Vec<ChatMessage> = st
            .messages
            .iter()
            .filter(|m| {
                if m.id <= since_id {
                    return false;
                }
                if m.channel == "room" || m.channel == "team" {
                    // Team chat never reaches the other camp (lobby_chat.py `_message_visible_to`).
                    let same_camp = m.channel == "room"
                        || live_camp == 0
                        || m.camp == 0
                        || m.camp == live_camp;
                    return live_room_id > 0 && m.room_id == live_room_id && same_camp;
                }
                if m.channel == "guild" {
                    return ident.guild_id > 0 && m.guild_id == ident.guild_id;
                }
                if m.channel == "whisper" {
                    let is_sender = m.from_user.eq_ignore_ascii_case(&ident.username);
                    let is_target = m
                        .target
                        .as_deref()
                        .map(|t| {
                            t.eq_ignore_ascii_case(&ident.username)
                                || t.eq_ignore_ascii_case(&ident.name)
                        })
                        .unwrap_or(false);
                    return is_sender || is_target;
                }
                true
            })
            .cloned()
            .collect();

        let last_id = st.messages.back().map(|m| m.id).unwrap_or(since_id);
        let online: Vec<ChatIdentity> = st.online.values().map(|(id, _)| id.clone()).collect();
        let ann = st.announcement.clone();
        (msgs, last_id, online, ann)
    }

    pub fn send_message(
        &self,
        ident: &ChatIdentity,
        raw_channel: &str,
        raw_text: &str,
        raw_target: Option<&str>,
    ) -> Result<ChatMessage, String> {
        self.send_message_with_room(ident, raw_channel, raw_text, raw_target, (0, 0))
    }

    pub fn send_message_with_room(
        &self,
        ident: &ChatIdentity,
        raw_channel: &str,
        raw_text: &str,
        raw_target: Option<&str>,
        (room_id, camp): (u64, u8),
    ) -> Result<ChatMessage, String> {
        let cleaned = raw_text.replace(['\r', '\n'], " ").trim().to_string();
        if cleaned.is_empty() {
            return Err("Nội dung tin nhắn không được để trống.".to_string());
        }

        let mut channel = raw_channel.trim().to_ascii_lowercase();
        let mut target = raw_target
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mut text = cleaned;

        // Support `/w <player> <message>` inline whisper syntax
        if let Some(rest) = text
            .strip_prefix("/w ")
            .or_else(|| text.strip_prefix("/W "))
        {
            if let Some((who, body)) = rest.trim().split_once(' ') {
                let b = body.trim();
                if !who.is_empty() && !b.is_empty() {
                    channel = "whisper".to_string();
                    target = Some(who.to_string());
                    text = b.to_string();
                }
            }
        }

        if !matches!(
            channel.as_str(),
            "world" | "room" | "team" | "guild" | "whisper"
        ) {
            channel = "world".to_string();
        }
        if text.chars().count() > 240 {
            text = text.chars().take(240).collect();
        }

        if channel == "guild" && ident.guild_id == 0 {
            return Err("Bạn chưa tham gia Guild nào.".to_string());
        }
        if (channel == "room" || channel == "team") && room_id == 0 {
            return Err("Bạn hiện không ở trong phòng nào.".to_string());
        }
        let now = now_ms();
        let mut st = self.inner.lock().expect("chat mutex poisoned");
        if let Some(&prev) = st.last_send_ms.get(&ident.username) {
            if now.saturating_sub(prev) < RATE_LIMIT_MS {
                return Err("Bạn gửi hơi nhanh, vui lòng đợi giây lát.".to_string());
            }
        }
        st.last_send_ms.insert(ident.username.clone(), now);
        st.online
            .insert(ident.username.clone(), (ident.clone(), now));

        let id = st.next_id;
        st.next_id += 1;
        let target_str = target.clone().unwrap_or_default();
        let camp = if channel == "team" { camp } else { 0 };
        let msg = ChatMessage {
            id,
            ts: now,
            created_ms: now,
            channel,
            from: ident.name.clone(),
            sender_name: ident.name.clone(),
            from_user: ident.username.clone(),
            sender_user: ident.username.clone(),
            from_profile_id: ident.profile_id,
            level: ident.level,
            sender_level: ident.level,
            sender_vip: 0,
            avatar: ident.avatar,
            guild_id: ident.guild_id,
            room_id,
            camp,
            text: text.clone(),
            body: text,
            target,
            target_user: target_str.clone(),
            target_name: target_str,
        };
        if st.messages.len() >= MAX_RING_MESSAGES {
            st.messages.pop_front();
        }
        st.messages.push_back(msg.clone());
        Ok(msg)
    }

    pub fn set_announcement(&self, text: &str) {
        let _ = self.set_announcement_full(text, 15, true);
    }

    pub fn set_announcement_full(
        &self,
        text: &str,
        duration_sec: u64,
        sound: bool,
    ) -> Option<ServerAnnouncement> {
        let mut st = self.inner.lock().expect("chat mutex poisoned");
        st.announcement = text.trim().to_string();
        st.announcement_seq = st.announcement_seq.wrapping_add(1);
        if st.announcement.is_empty() {
            st.announcement_obj = None;
            return None;
        }
        let id = st.next_id;
        st.next_id += 1;
        let now = now_ms();
        let dur = duration_sec.clamp(3, 300);
        let ann = ServerAnnouncement {
            id: now.max(id),
            text: st.announcement.clone(),
            sender: "Admin".to_string(),
            duration_sec: dur,
            sound,
            created_ms: now,
            expires_ms: now.saturating_add(dur.saturating_mul(1000)),
        };
        st.announcement_obj = Some(ann.clone());
        let msg = ChatMessage {
            id,
            ts: now,
            created_ms: now,
            channel: "system".to_string(),
            from: "Hệ thống".to_string(),
            sender_name: "Hệ thống".to_string(),
            from_user: "system".to_string(),
            sender_user: "system".to_string(),
            from_profile_id: 0,
            level: 0,
            sender_level: 0,
            sender_vip: 0,
            avatar: 0,
            guild_id: 0,
            room_id: 0,
            camp: 0,
            text: st.announcement.clone(),
            body: st.announcement.clone(),
            target: None,
            target_user: String::new(),
            target_name: String::new(),
        };
        if st.messages.len() >= MAX_RING_MESSAGES {
            st.messages.pop_front();
        }
        st.messages.push_back(msg);
        Some(ann)
    }

    pub fn get_active_announcement(&self) -> (u64, Option<ServerAnnouncement>) {
        let now = now_ms();
        let st = self.inner.lock().expect("chat mutex poisoned");
        let active = st
            .announcement_obj
            .as_ref()
            .filter(|a| !a.text.is_empty() && now < a.expires_ms)
            .cloned();
        (st.announcement_seq, active)
    }

    pub fn get_announcement(&self) -> String {
        let st = self.inner.lock().expect("chat mutex poisoned");
        st.announcement.clone()
    }

    pub fn online_snapshot(&self) -> Vec<ChatIdentity> {
        let now = now_ms();
        let mut st = self.inner.lock().expect("chat mutex poisoned");
        st.online
            .retain(|_, (_, ts)| now.saturating_sub(*ts) <= ONLINE_TTL_MS);
        st.online.values().map(|(id, _)| id.clone()).collect()
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_store_world_and_whisper_isolation() {
        let store = ChatStore::new();
        let alice = ChatIdentity {
            username: "alice".to_string(),
            name: "Alice".to_string(),
            profile_id: 1,
            level: 20,
            avatar: 1,
            guild_id: 10,
        };
        let bob = ChatIdentity {
            username: "bob".to_string(),
            name: "Bob".to_string(),
            profile_id: 2,
            level: 25,
            avatar: 2,
            guild_id: 10,
        };
        let charlie = ChatIdentity {
            username: "charlie".to_string(),
            name: "Charlie".to_string(),
            profile_id: 3,
            level: 10,
            avatar: 3,
            guild_id: 0,
        };

        let m1 = store
            .send_message(&alice, "world", "Hello world!", None)
            .expect("send world");
        assert_eq!(m1.channel, "world");

        let m2 = store
            .send_message(&bob, "world", "/w Alice Secret hi", None)
            .expect("send whisper");
        assert_eq!(m2.channel, "whisper");
        assert_eq!(m2.target.as_deref(), Some("Alice"));

        let (alice_msgs, _, _, _) = store.list_messages(&alice, 0);
        assert_eq!(alice_msgs.len(), 2);

        let (charlie_msgs, _, _, _) = store.list_messages(&charlie, 0);
        assert_eq!(charlie_msgs.len(), 1);
        assert_eq!(charlie_msgs[0].text, "Hello world!");
    }

    #[test]
    fn chat_store_room_and_team_isolation() {
        let store = ChatStore::new();
        let alice = ChatIdentity {
            username: "alice".to_string(),
            name: "Alice".to_string(),
            profile_id: 1,
            level: 20,
            avatar: 1,
            guild_id: 0,
        };
        let bob = ChatIdentity {
            username: "bob".to_string(),
            name: "Bob".to_string(),
            profile_id: 2,
            level: 20,
            avatar: 2,
            guild_id: 0,
        };
        assert!(store
            .send_message_with_room(&alice, "room", "no room", None, (0, 0))
            .is_err());
        assert!(store
            .send_message_with_room(&alice, "team", "no team", None, (0, 0))
            .is_err());

        let sender_world = ChatIdentity {
            username: "sender_w".to_string(),
            name: "SenderW".to_string(),
            profile_id: 10,
            level: 20,
            avatar: 1,
            guild_id: 0,
        };
        let sender_team = ChatIdentity {
            username: "sender_t".to_string(),
            name: "SenderT".to_string(),
            profile_id: 11,
            level: 20,
            avatar: 1,
            guild_id: 0,
        };
        store
            .send_message_with_room(&sender_world, "world", "hi all", None, (0, 0))
            .expect("world ok");
        store
            .send_message_with_room(&alice, "room", "room 101 secret", None, (101, 1))
            .expect("room ok");
        store
            .send_message_with_room(&sender_team, "team", "team 101 secret", None, (101, 1))
            .expect("team ok");

        // Lobby player (room 0) must only see world message, never room/team
        let (lobby_msgs, _, _, _) = store.list_messages_for_room(&bob, 0, (0, 0));
        assert_eq!(lobby_msgs.len(), 1);
        assert_eq!(lobby_msgs[0].channel, "world");

        // Player in another room (202) must NOT see room 101 messages
        let (other_room_msgs, _, _, _) = store.list_messages_for_room(&bob, 0, (202, 1));
        assert_eq!(other_room_msgs.len(), 1);
        assert_eq!(other_room_msgs[0].channel, "world");

        // Same room, same camp: world + room + team
        let (same_room_msgs, _, _, _) = store.list_messages_for_room(&bob, 0, (101, 1));
        assert_eq!(same_room_msgs.len(), 3);

        // Same room, other camp: the room message, never the team one
        let (enemy_msgs, _, _, _) = store.list_messages_for_room(&bob, 0, (101, 2));
        let channels: Vec<&str> = enemy_msgs.iter().map(|m| m.channel.as_str()).collect();
        assert_eq!(channels, ["world", "room"]);
    }

    #[test]
    fn server_announcement_lifecycle_tracks_seq_and_clear() {
        let store = ChatStore::new();
        let (seq0, ann0) = store.get_active_announcement();
        assert_eq!(seq0, 0);
        assert!(ann0.is_none());

        let sent = store
            .set_announcement_full("Bảo trì 5 phút nhé ae", 20, true)
            .expect("active announcement");
        assert_eq!(sent.text, "Bảo trì 5 phút nhé ae");
        assert_eq!(sent.duration_sec, 20);
        assert!(sent.sound);
        assert!(sent.expires_ms > sent.created_ms);

        let (seq1, ann1) = store.get_active_announcement();
        assert_eq!(seq1, 1);
        assert_eq!(ann1.unwrap().text, "Bảo trì 5 phút nhé ae");

        assert!(store.set_announcement_full("", 0, false).is_none());
        let (seq2, ann2) = store.get_active_announcement();
        assert_eq!(seq2, 2);
        assert!(ann2.is_none());
    }
}
