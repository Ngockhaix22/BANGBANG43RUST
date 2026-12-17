use crate::telemetry::TelemetrySnapshot;
use serde::{Deserialize, Serialize};

pub const MAX_FRAME_BYTES: usize = 64 * 1024;
pub const MAX_SIXCUBE_FRAME_BYTES: usize = 65535;

/// Native HTML5 skill slot indices from `m7_robo_hud.js` (`SLOT`).
pub const SKILL_SLOT_BASIC: u8 = 0;
pub const SKILL_SLOT_E: u8 = 1;
pub const SKILL_SLOT_SPACE: u8 = 2;
pub const SKILL_SLOT_P: u8 = 3;
pub const SKILL_SLOT_Q: u8 = 4;
pub const SKILL_SLOT_R: u8 = 10;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello {
        #[serde(alias = "name", alias = "username")]
        player_name: String,
    },
    Ping {
        #[serde(default)]
        seq: u64,
        #[serde(default, alias = "ts", alias = "clientTimeMs")]
        client_ts_ms: u64,
    },
    ListRooms,
    CreateRoom {
        name: String,
        #[serde(default, alias = "maxPlayers")]
        max_players: Option<usize>,
    },
    JoinRoom {
        #[serde(alias = "roomId")]
        room_id: u64,
    },
    LeaveRoom,
    SetReady {
        ready: bool,
    },
    StartBattle,
    BattleInput {
        #[serde(default)]
        seq: u32,
        #[serde(default, alias = "moveX")]
        move_x: f32,
        #[serde(default, alias = "moveY")]
        move_y: f32,
        #[serde(default, alias = "aimAngle")]
        aim_angle: f32,
        #[serde(default)]
        fire: bool,
        #[serde(default, alias = "slot")]
        skill_slot: Option<u8>,
        #[serde(default, alias = "targetId")]
        target_id: Option<u64>,
    },
    GetTelemetry,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RoomStatus {
    Waiting,
    InBattle,
    Finished,
}

fn default_camp_one() -> u8 {
    1
}

fn default_room_map() -> u32 {
    12
}

fn default_room_mode() -> u8 {
    1
}

fn default_revision() -> u64 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoomPlayerSummary {
    pub player_id: u64,
    pub player_name: String,
    pub ready: bool,
    #[serde(default = "default_camp_one")]
    pub camp: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoomBotSummary {
    pub bot_id: u64,
    pub name: String,
    pub camp: u8,
    pub slot: usize,
    pub tank_id: u32,
    pub tank_level: u8,
    pub external_id: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoomSummary {
    pub room_id: u64,
    pub name: String,
    pub host_id: u64,
    pub status: RoomStatus,
    pub max_players: usize,
    pub players: Vec<RoomPlayerSummary>,
    #[serde(default)]
    pub bots: Vec<RoomBotSummary>,
    #[serde(default = "default_revision")]
    pub revision: u64,
    #[serde(default = "default_room_map")]
    pub map_id: u32,
    #[serde(default = "default_room_mode")]
    pub mode: u8,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SkillCooldownHud {
    #[serde(default)]
    pub skill_basic_id: u32,
    #[serde(default)]
    pub skill_passive_id: u32,
    #[serde(default)]
    pub skill_e_id: u32,
    #[serde(default)]
    pub skill_r_id: u32,
    #[serde(default)]
    pub skill_space_id: u32,
    pub slot_e_ms: u32,
    pub slot_r_ms: u32,
    pub slot_space_ms: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ObjectiveScoreHud {
    pub camp1: u32,
    pub camp2: u32,
}

fn default_move_dir() -> u8 {
    8
}

fn default_move_speed() -> i16 {
    180
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlayerSnapshot {
    pub player_id: u64,
    #[serde(default)]
    pub tank_id: u32,
    pub x: f32,
    pub y: f32,
    pub aim_angle: f32,
    #[serde(default = "default_move_dir")]
    pub move_dir: u8,
    #[serde(default = "default_move_speed")]
    pub move_speed: i16,
    pub hp: i32,
    #[serde(default)]
    pub max_hp: i32,
    #[serde(default)]
    pub mp: i32,
    #[serde(default)]
    pub max_mp: i32,
    #[serde(default)]
    pub shield: i32,
    #[serde(default)]
    pub camp: u8,
    #[serde(default)]
    pub target_id: Option<u64>,
    #[serde(default)]
    pub cooldowns: SkillCooldownHud,
    pub last_input_seq: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FireEvent {
    pub bullet_id: u32,
    pub owner_id: u64,
    pub start_x: f32,
    pub start_y: f32,
    pub dest_x: f32,
    pub dest_y: f32,
    pub speed: i16,
    pub template_id: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkillCastEvent {
    pub caster_id: u64,
    pub target_id: u64,
    pub skill_id: u32,
    pub start_x: f32,
    pub start_y: f32,
    pub dest_x: f32,
    pub dest_y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HpChangeEvent {
    pub object_id: u32,
    pub delta: i32,
    pub fury: u8,
    pub caster_id: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KillFeedEvent {
    pub killer_id: u32,
    pub victim_id: u32,
    pub skill_id: u32,
    pub x: i16,
    pub y: i16,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// New engine (`engine::service`): native frames for one profile, already filtered
    /// with `for_viewer` (msg id, payload).
    EngineFrames {
        room_id: u64,
        profile: u64,
        frames: Vec<(u16, Vec<u8>)>,
    },
    /// New engine: the match settled (S1708 already sent in `EngineFrames`); persist results.
    EngineSettled {
        room_id: u64,
        result: BattleResult,
    },
    Welcome {
        player_id: u64,
        player_name: String,
    },
    Pong {
        seq: u64,
        client_ts_ms: u64,
    },
    RoomList {
        rooms: Vec<RoomSummary>,
    },
    RoomState {
        room: RoomSummary,
    },
    LeftRoom {
        room_id: u64,
    },
    BattleStarted {
        room_id: u64,
        tick_hz: u32,
    },
    BattleSnapshot {
        room_id: u64,
        tick: u64,
        players: Vec<PlayerSnapshot>,
        active_projectiles: usize,
        #[serde(default)]
        objective_scores: ObjectiveScoreHud,
        #[serde(default)]
        fires: Vec<FireEvent>,
        #[serde(default)]
        skill_casts: Vec<SkillCastEvent>,
        #[serde(default)]
        blown_bullets: Vec<u32>,
        #[serde(default)]
        expired_bullets: Vec<u32>,
        #[serde(default)]
        hp_changes: Vec<HpChangeEvent>,
        #[serde(default)]
        kills: Vec<KillFeedEvent>,
        #[serde(default)]
        map_id: u32,
    },
    BattleEnded {
        room_id: u64,
        reason: String,
    },
    /// Match settled by `pk_rules.finish` rules (score cap, base destroyed or timeout).
    BattleFinished {
        room_id: u64,
        result: BattleResult,
    },
    TelemetryReport {
        snapshot: TelemetrySnapshot,
    },
    Error {
        code: String,
        message: String,
    },
}

/// Encode a message as a single newline-delimited JSON frame.
pub fn encode_frame<T: Serialize>(msg: &T) -> Result<String, String> {
    let mut line = serde_json::to_string(msg).map_err(|e| format!("encode error: {}", e))?;
    if line.len() + 1 > MAX_FRAME_BYTES {
        return Err(format!(
            "encoded frame exceeds limit of {} bytes",
            MAX_FRAME_BYTES
        ));
    }
    line.push('\n');
    Ok(line)
}

/// Decode a newline-delimited JSON frame into a typed message.
pub fn decode_frame<T: for<'de> Deserialize<'de>>(line: &str) -> Result<T, String> {
    if line.len() > MAX_FRAME_BYTES {
        return Err(format!(
            "incoming frame exceeds limit of {} bytes",
            MAX_FRAME_BYTES
        ));
    }
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err("empty frame".to_string());
    }
    serde_json::from_str(trimmed).map_err(|e| format!("decode error: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_client_and_server_frames() {
        let msg = ClientMessage::BattleInput {
            seq: 42,
            move_x: 1.0,
            move_y: -0.5,
            aim_angle: 1.57,
            fire: true,
            skill_slot: Some(SKILL_SLOT_E),
            target_id: Some(2),
        };
        let encoded = encode_frame(&msg).unwrap();
        assert!(encoded.ends_with('\n'));
        let decoded: ClientMessage = decode_frame(&encoded).unwrap();
        assert_eq!(msg, decoded);

        let srv = ServerMessage::Welcome {
            player_id: 7,
            player_name: "tank_01".to_string(),
        };
        let srv_encoded = encode_frame(&srv).unwrap();
        let srv_decoded: ServerMessage = decode_frame(&srv_encoded).unwrap();
        assert_eq!(srv, srv_decoded);
    }

    #[test]
    fn battle_input_accepts_camel_case_aliases_and_defaults() {
        let raw = r#"{"type":"battle_input","moveX":0.5,"moveY":-0.5,"slot":10,"targetId":99}"#;
        let decoded: ClientMessage = decode_frame(raw).unwrap();
        assert_eq!(
            decoded,
            ClientMessage::BattleInput {
                seq: 0,
                move_x: 0.5,
                move_y: -0.5,
                aim_angle: 0.0,
                fire: false,
                skill_slot: Some(SKILL_SLOT_R),
                target_id: Some(99),
            }
        );
    }

    #[test]
    fn reject_oversized_frame() {
        let huge = "a".repeat(MAX_FRAME_BYTES + 10);
        let res: Result<ClientMessage, _> = decode_frame(&huge);
        assert!(res.is_err());
    }
}

/// Per-actor settlement row (`pk['stats']` in `server/pk_rules.py`; 21 native stat slots).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BattleResultActor {
    pub account_id: u64,
    pub tank_id: u32,
    pub camp: u8,
    pub is_bot: bool,
    /// Native stat vector: [0]=deaths [1]=kills [2]=kills incl. NPC [3]=assists
    /// [6]=damage dealt [7]=structure damage [13]=damage taken.
    pub stats: [i32; 21],
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BattleResult {
    /// Shared match UUID (S1708 sceneUuid, `/api/christmas/match-reward?matchUuid=`).
    #[serde(default)]
    pub match_uuid: String,
    pub map_id: u32,
    pub winner: u8,
    pub elapsed_secs: u32,
    pub score_camp1: i32,
    pub score_camp2: i32,
    #[serde(default)]
    pub surrendered: bool,
    pub actors: Vec<BattleResultActor>,
}
