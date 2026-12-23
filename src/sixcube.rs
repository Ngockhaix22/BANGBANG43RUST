//! Sixcube binary wire framing & HTML5 client packet codecs.
//! Matches `d:\BANGBANG\www\html5\{sixcube,protocol,room_protocol,scene_protocol,combat_protocol}.js`.

use crate::db::{GarageTankRow, PlayerProfile};
use crate::fixtures::DEFAULT_MAP_ID;
use crate::protocol::{
    FireEvent, HpChangeEvent, KillFeedEvent, ObjectiveScoreHud, PlayerSnapshot, RoomStatus,
    RoomSummary, SkillCastEvent, MAX_SIXCUBE_FRAME_BYTES, SKILL_SLOT_E, SKILL_SLOT_R,
    SKILL_SLOT_SPACE,
};
use std::time::{SystemTime, UNIX_EPOCH};

/// 2-byte Flash CNetConnection handshake sent immediately when a WebSocket channel opens.
pub const HANDSHAKE_BYTES: [u8; 2] = [0x00, 0x00];
pub const HEADER_LEN: usize = 8;

/// Client -> Server Sixcube message IDs (HTML5 client).
pub const C_LOGIN: u16 = 51;
pub const C_VERSION: u16 = 52;
pub const C_BIND: u16 = 54;
pub const C_ENTER: u16 = 56;
pub const C_CHAT_HEARTBEAT: u16 = 60;
pub const C_TICK: u16 = 61;
pub const C_READY: u16 = 72;
pub const C_SYNC: u16 = 165;
pub const C_SELECT_TANK: u16 = 215;
pub const C_MOVE_FORWARD: u16 = 501;
pub const C_USE_SKILL: u16 = 503;
pub const C_EXIT_BATTLE: u16 = 509;
pub const C_AUTO_BULLET: u16 = 510;
pub const C_CACHE_SKILL_DEST: u16 = 514;
pub const C_BATTLE_ENTER: u16 = 552;
pub const C_CREATE_ROOM: u16 = 600;
pub const C_JOIN_ROOM: u16 = 601;
pub const C_ROOM_OP: u16 = 602;
pub const C_RENAME_CHAR: u16 = 75;
pub const C_SETTING_FLAGS: u16 = 79;
pub const C_PLAYER_OPTIONS: u16 = 88;
pub const C_PRIMARY_TANK: u16 = 200;
pub const C_ADVANCE_TANK: u16 = 203;
pub const C_STRENGTHEN_TANK: u16 = 204;
pub const C_EQUIP_SKIN: u16 = 207;
pub const C_EQUIP_HALO: u16 = 210;
pub const C_LOAD_PROGRESS: u16 = 605;
pub const C_HALL_REQUEST: u16 = 607;
pub const C_START_MATCH: u16 = 610;
pub const C_CANCEL_MATCH: u16 = 611;
pub const C_EXIT_BATTLE_END: u16 = 613;
pub const C_CONFIRM_TANK: u16 = 614;
pub const C_ENTER_WORLD_BOSS: u16 = 350;
pub const C_WORLD_BOSS_OPEN: u16 = 556;
pub const C_WORLD_BOSS_CLOSE: u16 = 557;
pub const C_WORLD_BOSS_META: u16 = 60002;
pub const C_ROOMS_REQUEST: u16 = 60006;
pub const C_SHOP_REQUEST: u16 = 60008;

/// Server -> Client Sixcube message IDs (HTML5 client).
pub const S_CHAR_FIELD_UPDATED: u16 = 85;
pub const S_AUTH_OK: u16 = 901;
pub const S_AUTH_ERROR: u16 = 902;
pub const S_VERSION_OK: u16 = 903;
pub const S_SERVER_LIST: u16 = 906;
pub const S_TICK: u16 = 1003;
pub const S_WORLD_ENTERED: u16 = 1005;
pub const S_CHAR_PICKED: u16 = 1008;
pub const S_CHAR_DATA: u16 = 1016;
pub const S_BACK_TO_MAIN: u16 = 1017;
pub const S_USE_AVATAR: u16 = 1023;
pub const S_HONOR: u16 = 1028;
pub const S_HONOR_LIST: u16 = 1029;
pub const S_SYNC_SETTING: u16 = 1036;
pub const S_CURRENCY_UPDATED: u16 = 1039;
pub const S_LIMITS: u16 = 1045;
pub const S_CHAR_OPTION: u16 = 1047;
pub const S_QQ_VIP: u16 = 1050;
pub const S_CONTAINER: u16 = 1100;
pub const S_GARAGE: u16 = 1150;
pub const S_TANK_UPDATED: u16 = 1151;
pub const S_TANK_OP_FAILED: u16 = 1153;
pub const S_TANK_HALO_RESULT: u16 = 1160;
pub const S_SHOP_REPLY: u16 = 60009;
pub const S_GUILD_SLOTS: u16 = 1350;
pub const S_GUILD_SKILLS: u16 = 1351;
pub const S_CRYSTAL_BOARDS: u16 = 1454;
pub const S_CRYSTAL_NAMES: u16 = 1455;
pub const S_HP_CHANGE: u16 = 1605;
pub const S_WORLD_TRACK_CONFIRM: u16 = 1503;
pub const S_SCENE_SELF: u16 = 1550;
pub const S_SCENE_OTHERS: u16 = 1551;
pub const S_TANK_RELIVE: u16 = 1553;
pub const S_SCENE_OBJECT_ADD: u16 = 1556;
pub const S_SCENE_STATS: u16 = 1561;
pub const S_SCENE_UPDATE: u16 = 1564;
pub const S_KILL_INFO: u16 = 1566;
pub const S_SKILL_COOLDOWN: u16 = 1572;
pub const S_SCENE_ENTERED: u16 = 1586;
pub const S_ROOM_ENTERED: u16 = 1700;
pub const S_ROOM_OP: u16 = 1701;
pub const S_BATTLE_START: u16 = 1705;
pub const S_SCENE_EXIT: u16 = 1707;
pub const S_BATTLE_END: u16 = 1708;
pub const S_ROOM_LOADED: u16 = 1709;
pub const S_PREBATTLE: u16 = 1721;
pub const S_HALL: u16 = 1724;
pub const S_TANK_SELECTED: u16 = 1727;
pub const S_TANK_LOCKED: u16 = 1728;
pub const S_CAMP_SCORE: u16 = 1731;
pub const S_WORLD_BOSS_STATE: u16 = 1951;
pub const S_WORLD_BOSS_RANK: u16 = 1952;
pub const S_ACT_INFO: u16 = 1955;
pub const S_CHAT_READY: u16 = 3500;
pub const S_WORLD_BOSS_META: u16 = 60003;
pub const S_ROOMS_REPLY: u16 = 60007;

pub const ROOM_OP_LEAVE: u8 = 1;
pub const ROOM_OP_READY: u8 = 2;
pub const ROOM_OP_CANCEL_READY: u8 = 3;
pub const ROOM_OP_ENTER_SCENE: u8 = 24;

pub const CONTAINER_IDS: [u32; 8] = [0, 2, 3, 4, 6, 7, 9, 10];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SixcubeFrame {
    pub msg_id: u16,
    pub payload: Vec<u8>,
}

/// Encode a Sixcube binary frame: `[u16 len][u16 msg_id][u32 reserved=0][payload]`.
pub fn encode_sixcube_frame(msg_id: u16, payload: &[u8]) -> Result<Vec<u8>, String> {
    let size = payload.len() + HEADER_LEN;
    if size > MAX_SIXCUBE_FRAME_BYTES {
        return Err(format!(
            "Sixcube frame size {} exceeds limit {}",
            size, MAX_SIXCUBE_FRAME_BYTES
        ));
    }
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&(size as u16).to_le_bytes());
    out.extend_from_slice(&msg_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

/// Incremental binary frame parser matching `SixcubeStream` in `sixcube.js`.
#[derive(Debug, Default)]
pub struct SixcubeParser {
    buffer: Vec<u8>,
}

impl SixcubeParser {
    pub fn new() -> Self {
        Self { buffer: Vec::new() }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<SixcubeFrame>, String> {
        self.buffer.extend_from_slice(chunk);
        if self.buffer.len() > 1024 * 1024 {
            return Err("Sixcube stream buffer overflow".to_string());
        }
        let mut frames = Vec::new();
        while self.buffer.len() >= 2 {
            let len = u16::from_le_bytes([self.buffer[0], self.buffer[1]]) as usize;
            if len < HEADER_LEN || len > MAX_SIXCUBE_FRAME_BYTES {
                return Err(format!("Bad Sixcube frame length: {}", len));
            }
            if self.buffer.len() < len {
                break;
            }
            let msg_id = u16::from_le_bytes([self.buffer[2], self.buffer[3]]);
            let payload = self.buffer[HEADER_LEN..len].to_vec();
            self.buffer.drain(..len);
            frames.push(SixcubeFrame { msg_id, payload });
        }
        Ok(frames)
    }
}

/// Little-endian binary writer matching `Writer` in `protocol.js`.
#[derive(Debug, Default)]
pub struct BinWriter {
    buf: Vec<u8>,
}

impl BinWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.buf.push(v);
        self
    }
    pub fn i8(&mut self, v: i8) -> &mut Self {
        self.buf.push(v as u8);
        self
    }
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.buf.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i16(&mut self, v: i16) -> &mut Self {
        self.buf.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.buf.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.buf.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u64_le_parts(&mut self, v: u64) -> &mut Self {
        let low = (v & 0xffff_ffff) as u32;
        let high = (v >> 32) as u32;
        self.u32(low).u32(high)
    }
    pub fn string(&mut self, s: &str) -> &mut Self {
        let bytes = s.as_bytes();
        self.u16(bytes.len().min(u16::MAX as usize) as u16);
        self.buf
            .extend_from_slice(&bytes[..bytes.len().min(u16::MAX as usize)]);
        self
    }
    pub fn zeros(&mut self, count: usize) -> &mut Self {
        self.buf.resize(self.buf.len() + count, 0);
        self
    }
    pub fn finish(self) -> Vec<u8> {
        self.buf
    }
}

/// Little-endian binary reader matching `Reader` in `protocol.js`.
pub struct BinReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> BinReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }
    fn need(&self, size: usize) -> Result<(), String> {
        if self.offset + size > self.bytes.len() {
            Err(format!(
                "truncated payload at offset {}: need {}, have {}",
                self.offset,
                size,
                self.bytes.len().saturating_sub(self.offset)
            ))
        } else {
            Ok(())
        }
    }
    pub fn u8(&mut self) -> Result<u8, String> {
        self.need(1)?;
        let v = self.bytes[self.offset];
        self.offset += 1;
        Ok(v)
    }
    pub fn u16(&mut self) -> Result<u16, String> {
        self.need(2)?;
        let v = u16::from_le_bytes([self.bytes[self.offset], self.bytes[self.offset + 1]]);
        self.offset += 2;
        Ok(v)
    }
    pub fn i16(&mut self) -> Result<i16, String> {
        self.need(2)?;
        let v = i16::from_le_bytes([self.bytes[self.offset], self.bytes[self.offset + 1]]);
        self.offset += 2;
        Ok(v)
    }
    pub fn u32(&mut self) -> Result<u32, String> {
        self.need(4)?;
        let v = u32::from_le_bytes([
            self.bytes[self.offset],
            self.bytes[self.offset + 1],
            self.bytes[self.offset + 2],
            self.bytes[self.offset + 3],
        ]);
        self.offset += 4;
        Ok(v)
    }
    pub fn i32(&mut self) -> Result<i32, String> {
        self.need(4)?;
        let v = i32::from_le_bytes([
            self.bytes[self.offset],
            self.bytes[self.offset + 1],
            self.bytes[self.offset + 2],
            self.bytes[self.offset + 3],
        ]);
        self.offset += 4;
        Ok(v)
    }
    pub fn string(&mut self) -> Result<String, String> {
        let len = self.u16()? as usize;
        self.need(len)?;
        let s = std::str::from_utf8(&self.bytes[self.offset..self.offset + len])
            .map_err(|e| format!("invalid utf-8 string: {}", e))?
            .to_string();
        self.offset += len;
        Ok(s)
    }
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// S903: Version OK (`00 00`).
pub fn encode_s903_version_ok() -> Vec<u8> {
    encode_sixcube_frame(S_VERSION_OK, &[0, 0]).unwrap()
}

/// S901: Auth OK.
pub fn encode_s901_auth_ok(session_key: u32, account_id: u32) -> Vec<u8> {
    let mut w = BinWriter::new();
    let expires_at = (now_unix_ms() / 1000) as u32 + 3600;
    w.u32(session_key)
        .u32(expires_at)
        .u32(1) // hasCharacter
        .u32(account_id);
    encode_sixcube_frame(S_AUTH_OK, &w.finish()).unwrap()
}

/// S902: auth/session error (`<iI` 1, 0 + message) as sent by `sixcube_server`.
pub fn encode_s902_error(message: &str) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.i32(1).u32(0).string(message);
    encode_sixcube_frame(S_AUTH_ERROR, &w.finish()).unwrap()
}

/// S906: Server list with a single local Rust GATE/CHAT endpoint.
pub fn encode_s906_server_list(gate_host: &str, gate_port: u16) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(1) // 1 server
        .u32(1) // regionId
        .string("BangBang-Rust-Local")
        .string(gate_host)
        .u16(gate_port)
        .string(gate_host)
        .u16(gate_port)
        .i8(1) // currentLoad
        .i8(1) // isPvp
        .u32(0); // openTime
    encode_sixcube_frame(S_SERVER_LIST, &w.finish()).unwrap()
}

/// S1003: Server tick / ping response.
pub fn encode_s1003_tick() -> Vec<u8> {
    encode_s1003_tick_at(now_unix_ms())
}

/// S1003 with an explicit epoch-ms server time (in battle: the room's engine clock, see
/// `engine::service::engine_now_ms`).
pub fn encode_s1003_tick_at(ms: u64) -> Vec<u8> {
    let secs = (ms / 1000) as u32;
    let mut w = BinWriter::new();
    w.u64_le_parts(ms).u32(secs);
    encode_sixcube_frame(S_TICK, &w.finish()).unwrap()
}

/// S1005: World entered.
pub fn encode_s1005_world_entered(account_id: u32, game_token: u32) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(account_id).u32(game_token);
    encode_sixcube_frame(S_WORLD_ENTERED, &w.finish()).unwrap()
}

/// S1008: Character picked.
pub fn encode_s1008_char_picked(char_uuid: &str) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.string(char_uuid);
    encode_sixcube_frame(S_CHAR_PICKED, &w.finish()).unwrap()
}

/// S1016: Character data (matches exact 126-byte CHAR_BASIC prefix + name + charUuid + currency + queryUrl + technologies).
pub fn encode_s1016_char_data(account_id: u32, name: &str, char_uuid: &str) -> Vec<u8> {
    let mut w = BinWriter::new();
    // CHAR_BASIC fixed prefix = 126 bytes
    w.u32(account_id) // 4
        .u8(1) // sex (5)
        .u8(30) // level (6)
        .zeros(120) // remaining 120 bytes of CHAR_BASIC fixed fields
        .string(name)
        .string(char_uuid)
        // currency: 6 * i32
        .i32(1000)
        .i32(5000)
        .i32(10000)
        .i32(100)
        .i32(50)
        .i32(0)
        .string("") // queryUrl
        .u16(0); // technologies vector
    encode_sixcube_frame(S_CHAR_DATA, &w.finish()).unwrap()
}

/// S1016: Character data populated from a real `PlayerProfile` in SQLite.
pub fn encode_s1016_char_profile(profile: &PlayerProfile) -> Vec<u8> {
    let mut w = BinWriter::new();
    // CHAR_BASIC fixed prefix = 126 bytes
    // offset 0..4: accountId (u32)
    // offset 4..5: sex (u8)
    // offset 5..6: level (u8)
    // offset 6..46: 40 bytes (vipTime..vipPointsAddToday)
    // offset 46..50: avatarId (u32)
    // offset 50..126: 76 bytes
    w.u32(profile.profile_id as u32)
        .u8(profile.sex)
        .u8(profile.level)
        .zeros(40)
        .u32(profile.avatar_id)
        .zeros(76)
        .string(&profile.name)
        .string(&profile.char_uuid)
        // currency: 6 * i32
        .i32(profile.currency.cash.min(i32::MAX as i64) as i32)
        .i32(profile.currency.golden.min(i32::MAX as i64) as i32)
        .i32(profile.currency.silver.min(i32::MAX as i64) as i32)
        .i32(profile.currency.honor.min(i32::MAX as i64) as i32)
        .i32(profile.currency.crystal.min(i32::MAX as i64) as i32)
        .i32(profile.currency.present_point.min(i32::MAX as i64) as i32)
        .string("") // queryUrl
        .u16(0); // technologies vector
    encode_sixcube_frame(S_CHAR_DATA, &w.finish()).unwrap()
}

fn write_garage_tank_row(w: &mut BinWriter, t: &GarageTankRow) {
    w.string(&t.uuid)
        .u32(t.tank_id)
        .u8(t.level)
        .u32(t.exp)
        .u32(t.ext_flag)
        .u8(t.strengthen_level)
        .u32(t.external_id)
        .u32(t.war_count)
        .u32(t.week_war_count)
        .u8(t.container_type)
        .u8(t.cash_hire)
        .u8(t.coin_hire)
        .u32(t.exist_time)
        .u32(t.halo_id)
        .u8(t.skin_frame_type)
        .u32(t.own_time)
        .u8(t.strengthen_count)
        .u32(t.common_skill_id)
        .u8(t.crystal_scheme_id)
        .string(&t.talent_page_uuid)
        .u32(t.proficiency)
        .i32(t.battle_gains);
}

/// S1150: Garage populated from real `garage` table rows (preserving skins `external_id`, `skin_frame_type`, `level`, `ext_flag`).
pub fn encode_s1150_garage_rows(rows: &[GarageTankRow]) -> Vec<u8> {
    let mut w = BinWriter::new();
    // Cap at 500 tanks per frame to stay safely under 65535-byte Sixcube limit
    let slice = &rows[..rows.len().min(500)];
    w.u16(slice.len() as u16);
    for t in slice {
        write_garage_tank_row(&mut w, t);
    }
    w.u8(1) // notifyType = 1 (PLAYER_LOGIN_TANK)
        .u8(0); // containerType = 0 (OWN)
    encode_sixcube_frame(S_GARAGE, &w.finish()).unwrap()
}

/// S1151: Single tank instance update (op=8 primary, op=4 strengthen, op=2 advance).
pub fn encode_s1151_tank_updated(t: &GarageTankRow, op: u8) -> Vec<u8> {
    let mut w = BinWriter::new();
    write_garage_tank_row(&mut w, t);
    w.u8(op);
    encode_sixcube_frame(S_TANK_UPDATED, &w.finish()).unwrap()
}

/// S1153: Tank operation failed.
pub fn encode_s1153_tank_op_failed(tank_uuid: &str, op: u32) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.string(tank_uuid).u32(op);
    encode_sixcube_frame(S_TANK_OP_FAILED, &w.finish()).unwrap()
}

/// Max rows per S1100 frame; a frame length is a u16, so large bags are split. [deku-skin-patch]
const S1100_ROWS_PER_FRAME: usize = 300;

fn s1100_frame(container_type: u32, rows: &[crate::db::BagItemRow], notify_type: u8) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(container_type).u16(rows.len() as u16);
    for it in rows {
        w.string(&it.uuid)
            .u32(it.template_id)
            .u32(it.life_time)
            .u32(it.ext_flag)
            .i32(it.count)
            .u8(it.level)
            .u8(it.upgrade_level)
            .i32(it.exp)
            .u8(it.rank)
            .i32(it.upgrade_cost)
            .i32(it.rank_cost)
            .u32(it.create_time)
            .i16(it.slot_no);
    }
    w.u8(notify_type);
    encode_sixcube_frame(S_CONTAINER, &w.finish()).unwrap()
}

/// S1100: Container populated with real `inventory` rows.
/// The first frame uses `notifyType = 1` (reset, required by `m8_meta_state.js`); a bag larger than
/// `S1100_ROWS_PER_FRAME` continues in extra frames with `notifyType = 2` (append), concatenated
/// into the same buffer. The client's `SixcubeStream` splits them. Previously rows past 300 were
/// dropped, so e.g. a 334th skin in container 6 never reached the garage.
pub fn encode_s1100_container_rows(container_type: u32, rows: &[crate::db::BagItemRow]) -> Vec<u8> {
    if rows.len() <= S1100_ROWS_PER_FRAME {
        return s1100_frame(container_type, rows, 1);
    }
    let mut out = Vec::new();
    for (i, chunk) in rows.chunks(S1100_ROWS_PER_FRAME).enumerate() {
        out.extend(s1100_frame(container_type, chunk, if i == 0 { 1 } else { 2 }));
    }
    out
}

/// S1100: Empty container packet (`notifyType = 1` required by `m8_meta_state.js`).
pub fn encode_s1100_container(container_type: u32) -> Vec<u8> {
    encode_s1100_container_rows(container_type, &[])
}

/// S1039: Currency updated (`flow=2, reason=0, cash, golden, silver, honor, crystal, presentPoint`).
pub fn encode_s1039_currency_updated(c: &crate::db::CurrencyState) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(2)
        .u16(0)
        .i32(c.cash.min(i32::MAX as i64) as i32)
        .i32(c.golden.min(i32::MAX as i64) as i32)
        .i32(c.silver.min(i32::MAX as i64) as i32)
        .i32(c.honor.min(i32::MAX as i64) as i32)
        .i32(c.crystal.min(i32::MAX as i64) as i32)
        .i32(c.present_point.min(i32::MAX as i64) as i32);
    encode_sixcube_frame(S_CURRENCY_UPDATED, &w.finish()).unwrap()
}

/// S85: Character field updated (e.g. rename -> fieldType=1, value=0, text=newName).
pub fn encode_s85_char_field_updated(field_type: u8, value: u32, text: &str) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u8(field_type).u32(value).string(text);
    encode_sixcube_frame(S_CHAR_FIELD_UPDATED, &w.finish()).unwrap()
}

/// S1160: Tank halo equip result.
pub fn encode_s1160_tank_halo_result(success: u8, tank_uuid: &str, halo_id: u32) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u8(success).string(tank_uuid).u32(halo_id);
    encode_sixcube_frame(S_TANK_HALO_RESULT, &w.finish()).unwrap()
}

/// S60009: `m81345_shop_protocol.js` shop reply wrapped in a u16-prefixed JSON string.
pub fn encode_s60009_shop_reply(body: &serde_json::Value) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.string(&body.to_string());
    encode_sixcube_frame(S_SHOP_REPLY, &w.finish()).unwrap()
}

/// S1150: Garage with starter tanks loaded from `GameCatalog` (`notifyType = 1` = PLAYER_LOGIN_TANK).
pub fn encode_s1150_garage_list(tank_ids: &[u32]) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(tank_ids.len() as u16);
    for (idx, &tank_id) in tank_ids.iter().enumerate() {
        let uuid = format!("tank-{}", tank_id);
        let ext_flag = if idx == 0 { 2u32 } else { 0u32 }; // bit 1 = selected
        w.string(&uuid)
            .u32(tank_id)
            .u8(10) // level
            .u32(0) // exp
            .u32(ext_flag)
            .u8(0) // strengthenLevel
            .u32(0) // externalId
            .u32(0) // warCount
            .u32(0) // weekWarCount
            .u8(0) // containerType
            .u8(0) // cashHireCount
            .u8(0) // coinHireCount
            .u32(0) // existTime
            .u32(0) // haloId
            .u8(0) // skinFrameType
            .u32(0) // ownTime
            .u8(0) // strengthenCount
            .u32(0) // commonSkillId
            .u8(0) // crystalSchemeId
            .string("") // talentPageUuid
            .u32(0) // proficiency
            .i32(0); // battleGains
    }
    w.u8(1) // notifyType = 1 (PLAYER_LOGIN_TANK, required by m8_meta_state.js)
        .u8(0); // containerType = 0 (OWN)
    encode_sixcube_frame(S_GARAGE, &w.finish()).unwrap()
}

/// S1150: Garage with 1 selected tank.
pub fn encode_s1150_garage(tank_uuid: &str, tank_id: u32) -> Vec<u8> {
    let _ = tank_uuid;
    encode_s1150_garage_list(&[tank_id])
}

/// S1045: Limits (includes IDs 2, 12, 220 required by `net.js` final sync check).
pub fn encode_s1045_limits() -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(3).u32(2).i32(0).u32(12).i32(0).u32(220).i32(0);
    encode_sixcube_frame(S_LIMITS, &w.finish()).unwrap()
}

/// S1351 / S1350 / S1455 / S1454 empty vectors.
pub fn encode_empty_u16_u32(msg_id: u16) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(0).u32(0);
    encode_sixcube_frame(msg_id, &w.finish()).unwrap()
}

pub fn encode_empty_u16(msg_id: u16) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(0);
    encode_sixcube_frame(msg_id, &w.finish()).unwrap()
}

/// S3500: Chat ready (10-byte legacy body expected by `protocol.js`).
pub fn encode_s3500_chat_ready() -> Vec<u8> {
    encode_sixcube_frame(S_CHAT_READY, &[0u8; 10]).unwrap()
}

#[derive(Debug, Clone)]
pub struct PlayerVisual {
    pub level: u8,
    pub avatar_id: u32,
    pub vip_level: u8,
    pub tank_id: u32,
    pub tank_level: u8,
    pub external_id: u32,
    pub halo_id: u32,
    pub skin_frame_type: u8,
    pub bt_item_id: u32,
    pub bt_rank: u8,
    pub bt_level: u8,
    pub bt_up_level: u8,
    pub bt_up_cost: u32,
    pub bt_rank_cost: u32,
    pub bt_attack: u32,
    /// Guild shown with the player (PLAYER_BRIEF `teamPlace` / `teamName`); empty = no guild.
    pub team_place: u32,
    pub team_name: String,
}

impl Default for PlayerVisual {
    fn default() -> Self {
        Self {
            level: 30,
            avatar_id: 0,
            vip_level: 0,
            tank_id: 10000001,
            tank_level: 10,
            external_id: 0,
            halo_id: 0,
            skin_frame_type: 0,
            bt_item_id: 0,
            bt_rank: 0,
            bt_level: 0,
            bt_up_level: 0,
            bt_up_cost: 0,
            bt_rank_cost: 0,
            bt_attack: 0,
            team_place: 0,
            team_name: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct OnlineEntry {
    pub account_id: u64,
    pub name: String,
    pub avatar_id: u32,
    pub level: u8,
    pub status: String,
    pub can_invite: bool,
}

fn write_player_brief(w: &mut BinWriter, account_id: u32, name: &str, v: &PlayerVisual) {
    let char_uuid = format!("char-{}", account_id);
    w.u32(account_id)
        .string(&char_uuid)
        .string(name)
        .u8(v.level) // level
        .u8(1) // sex
        .u8(v.vip_level) // vipLevel
        .u8(1) // eloSection
        .u8(1) // preEloSection
        .u32(v.avatar_id) // avatarId
        .u32(0) // decorateId
        .u16(0) // graduate
        .i16(1200) // elo
        .u32(0) // honorId
        .u32(v.bt_attack) // boosterAttack
        .u32(0) // militaryStar
        .u32(v.team_place) // teamPlace (guild id)
        .string(&v.team_name); // teamName (guild name)
}

fn write_other_brief(w: &mut BinWriter, v: &PlayerVisual, include_booster: bool) {
    let (bt_id, bt_r, bt_lv, bt_up, bt_uc, bt_rc, bt_atk) = if include_booster && v.bt_item_id > 0 {
        (
            v.bt_item_id,
            v.bt_rank,
            v.bt_level,
            v.bt_up_level,
            v.bt_up_cost,
            v.bt_rank_cost,
            v.bt_attack,
        )
    } else {
        (0, 0, 0, 0, 0, 0, 0)
    };
    w.u32(v.tank_id)
        .u8(v.tank_level) // tankLevel
        .u8(0) // tryTank
        .u32(bt_id) // btItemId
        .u8(bt_r) // btRank
        .u8(bt_lv) // btLevel
        .u8(bt_up) // btUpLevel
        .u32(bt_uc) // btUpCost
        .u32(bt_rc) // btRankCost
        .u32(0) // honorId
        .u32(v.external_id) // externalId
        .u32(v.halo_id) // haloId
        .u8(v.skin_frame_type) // skinFrameType
        .u32(bt_atk) // btAttack
        .u32(0) // tankPartScore
        .u32(0) // commandSkill
        .u32(0); // sprayId
}

fn write_char_brief(w: &mut BinWriter, account_id: u32, name: &str, camp: u8, v: &PlayerVisual) {
    write_char_brief_ext(w, account_id, name, camp, v, false);
}

fn write_char_brief_ext(
    w: &mut BinWriter,
    account_id: u32,
    name: &str,
    camp: u8,
    v: &PlayerVisual,
    include_booster: bool,
) {
    write_player_brief(w, account_id, name, v);
    write_other_brief(w, v, include_booster);
    w.u32(1) // regionUid
        .u32(0) // ip
        .u8(camp)
        .u16(0); // buffs vector
}

/// S1724: Hall room list.
/// Client (`m84_flow.js::hallRoomAppearance`) expects:
///   state = 0 -> Waiting (joinable)
///   state = 2 -> Pairing / Pick Tank (not joinable)
///   state = 3 -> Running / InBattle (not joinable)
pub fn encode_s1724_hall(rooms: &[RoomSummary], room_type: u8, site: i32) -> Vec<u8> {
    encode_s1724_hall_with_prebattle(rooms, &std::collections::HashSet::new(), room_type, site)
}

/// S1724: Hall room list with explicit prebattle (Pick Tank) room IDs.
pub fn encode_s1724_hall_with_prebattle(
    rooms: &[RoomSummary],
    prebattle_ids: &std::collections::HashSet<u64>,
    room_type: u8,
    site: i32,
) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(rooms.len() as u16);
    for r in rooms {
        let state = match r.status {
            RoomStatus::Waiting => {
                if prebattle_ids.contains(&r.room_id) {
                    2u8
                } else {
                    0u8
                }
            }
            RoomStatus::InBattle => 3u8,
            RoomStatus::Finished => 3u8,
        };
        w.u32(r.room_id as u32)
            .u32(r.players.len() as u32)
            .u32(r.max_players as u32)
            .u32(if r.map_id > 0 {
                r.map_id
            } else {
                DEFAULT_MAP_ID
            })
            .u32(u32::from(r.mode.max(1))) // mode
            .u8(state)
            .u8(0) // isValidate
            .u8(room_type)
            .string(&r.name)
            .u32(0); // teamId
    }
    w.u16(0) // scenes vector
        .i32(site)
        .u8(room_type);
    encode_sixcube_frame(S_HALL, &w.finish()).unwrap()
}

/// S1700: Room entered / room state (with real player visuals and room bots).
pub fn encode_s1700_room_entered_with_visuals(
    room: &RoomSummary,
    visuals: &std::collections::HashMap<u64, PlayerVisual>,
) -> Vec<u8> {
    let mut w = BinWriter::new();
    let state = match room.status {
        RoomStatus::Waiting => 0u8,
        RoomStatus::InBattle => 1u8,
        RoomStatus::Finished => 2u8,
    };
    let map_id = if room.map_id > 0 {
        room.map_id
    } else {
        DEFAULT_MAP_ID
    };
    let total_chars = room.players.len() + room.bots.len();
    let is_pve = crate::pve::resolve_pve_map(room.map_id).is_ok();
    let room_type = if is_pve {
        4u8
    } else if room.mode == 9 {
        9u8
    } else {
        1u8
    };
    let wire_mode = if room_type == 4 {
        1u32
    } else {
        u32::from(room.mode.max(1))
    };
    w.u32(room.room_id as u32)
        .u32(room.host_id as u32)
        .u8(room.max_players as u8)
        .u8(1) // minPlayers
        .u8(0) // observerCapacity
        .u32(0) // password
        .string(&room.name)
        .u8(state)
        .u8(room_type) // roomType
        .u32(wire_mode) // mode
        // RoomConfig
        .u32(map_id)
        .u8(0) // banRobot
        .u8(1) // tankAvailableLevel
        .u8(0) // ladderMin
        .u8(0) // ladderMax
        // characters: vector<RoomCharBrief>
        .u16(total_chars as u16);
    let default_vis = PlayerVisual::default();
    for p in &room.players {
        let vis = visuals.get(&p.player_id).unwrap_or(&default_vis);
        w.u8(if p.ready { 1 } else { 0 }).u8(0); // ready, battle
        write_char_brief_ext(
            &mut w,
            p.player_id as u32,
            &p.player_name,
            p.camp,
            vis,
            is_pve,
        );
    }
    for b in &room.bots {
        let bvis = PlayerVisual {
            level: b.tank_level.max(1) * 5,
            tank_id: b.tank_id,
            tank_level: b.tank_level,
            external_id: b.external_id,
            ..Default::default()
        };
        w.u8(1).u8(0); // bot is always ready
        write_char_brief(&mut w, b.bot_id as u32, &b.name, b.camp, &bvis);
    }
    w.u16(0); // observers
    encode_sixcube_frame(S_ROOM_ENTERED, &w.finish()).unwrap()
}

/// S1700: Room entered / room state (default visuals wrapper).
pub fn encode_s1700_room_entered(room: &RoomSummary) -> Vec<u8> {
    encode_s1700_room_entered_with_visuals(room, &std::collections::HashMap::new())
}

/// S1701: Room op acknowledgement.
pub fn encode_s1701_room_op(op: u8, start_account_id: u32, target: u32) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u8(op).u32(start_account_id).u32(target);
    encode_sixcube_frame(S_ROOM_OP, &w.finish()).unwrap()
}

/// S1721: Pre-battle Tank Selection (`SelectTankWindow` / Ranked Ban-Pick).
pub fn encode_s1721_prebattle_with_visuals(
    scene_id: u32,
    room: &RoomSummary,
    visuals: &std::collections::HashMap<u64, PlayerVisual>,
    room_type: u8,
    remaining_seconds: u32,
) -> Vec<u8> {
    encode_s1721_prebattle_with_state(scene_id, room, visuals, room_type, remaining_seconds, &[])
}

/// S1721 with explicit already-locked human account IDs (used on reconnect during Pick Tank).
pub fn encode_s1721_prebattle_with_state(
    scene_id: u32,
    room: &RoomSummary,
    visuals: &std::collections::HashMap<u64, PlayerVisual>,
    room_type: u8,
    remaining_seconds: u32,
    locked_human_ids: &[u64],
) -> Vec<u8> {
    let include_auto_bot = room.players.len() == 1 && room.bots.is_empty();
    let total_chars = room.players.len() + room.bots.len() + if include_auto_bot { 1 } else { 0 };
    let map_id = if room.map_id > 0 {
        room.map_id
    } else {
        DEFAULT_MAP_ID
    };
    let mut w = BinWriter::new();
    w.u32(scene_id)
        .u32(map_id)
        .u8(room_type)
        .u16(total_chars as u16);
    let default_vis = PlayerVisual::default();
    let mut locked_ids: Vec<u32> = Vec::new();
    for p in &room.players {
        let vis = visuals.get(&p.player_id).unwrap_or(&default_vis);
        write_char_brief(&mut w, p.player_id as u32, &p.player_name, p.camp, vis);
        if locked_human_ids.contains(&p.player_id) {
            locked_ids.push(p.player_id as u32);
        }
    }
    for b in &room.bots {
        let bvis = PlayerVisual {
            level: b.tank_level.max(1) * 5,
            tank_id: b.tank_id,
            tank_level: b.tank_level,
            external_id: b.external_id,
            ..Default::default()
        };
        write_char_brief(&mut w, b.bot_id as u32, &b.name, b.camp, &bvis);
        locked_ids.push(b.bot_id as u32);
    }
    if include_auto_bot {
        write_char_brief(
            &mut w,
            crate::engine::handle::AUTO_BOT_ID as u32,
            "Bot_IronMan",
            2,
            &default_vis,
        );
        locked_ids.push(crate::engine::handle::AUTO_BOT_ID as u32);
    }
    w.u16(locked_ids.len() as u16);
    for id in locked_ids {
        w.u32(id);
    }
    w.u32(remaining_seconds);
    encode_sixcube_frame(S_PREBATTLE, &w.finish()).unwrap()
}

/// S1705: Battle start with real player visuals, real map ID, and configured room bots.
pub fn encode_s1705_battle_start_with_visuals(
    scene_id: u32,
    room: &RoomSummary,
    visuals: &std::collections::HashMap<u64, PlayerVisual>,
) -> Vec<u8> {
    let is_wb = room.map_id == crate::world_boss_store::MAP as u32;
    let is_pve = crate::pve::resolve_pve_map(room.map_id).is_ok();
    let room_type = if is_wb {
        7u8
    } else if is_pve {
        4u8
    } else if room.mode == 9 {
        9u8
    } else {
        1u8
    };
    let include_auto_bot =
        room_type != 4 && room_type != 7 && room.players.len() == 1 && room.bots.is_empty();
    let total_chars = room.players.len() + room.bots.len() + if include_auto_bot { 1 } else { 0 };
    let map_id = if room.map_id > 0 {
        room.map_id
    } else {
        DEFAULT_MAP_ID
    };
    let mut w = BinWriter::new();
    w.u32(scene_id)
        .u32(map_id)
        .u8(room_type) // roomType
        .u16(total_chars as u16);
    let default_vis = PlayerVisual::default();
    for p in &room.players {
        let vis = visuals.get(&p.player_id).unwrap_or(&default_vis);
        write_char_brief_ext(
            &mut w,
            p.player_id as u32,
            &p.player_name,
            p.camp,
            vis,
            is_pve,
        );
    }
    for b in &room.bots {
        let bvis = PlayerVisual {
            level: b.tank_level.max(1) * 5,
            tank_id: b.tank_id,
            tank_level: b.tank_level,
            external_id: b.external_id,
            ..Default::default()
        };
        write_char_brief(&mut w, b.bot_id as u32, &b.name, b.camp, &bvis);
    }
    if include_auto_bot {
        write_char_brief(
            &mut w,
            crate::engine::handle::AUTO_BOT_ID as u32,
            "Bot_IronMan",
            2,
            &default_vis,
        );
    }
    w.u16(0) // backData
        .u8(0); // enterType
    encode_sixcube_frame(S_BATTLE_START, &w.finish()).unwrap()
}

/// S1705: Battle start (auto-includes camp-2 AI bot when solo so client roster renders both camps).
pub fn encode_s1705_battle_start(scene_id: u32, room: &RoomSummary) -> Vec<u8> {
    encode_s1705_battle_start_with_visuals(scene_id, room, &std::collections::HashMap::new())
}

/// S1709: Room load progress.
pub fn encode_s1709_room_loaded(account_id: u32, delay: u32, loaded: u32) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(account_id).u32(delay).u32(loaded);
    encode_sixcube_frame(S_ROOM_LOADED, &w.finish()).unwrap()
}

fn write_tank_info(w: &mut BinWriter, p: &PlayerSnapshot, name: &str) {
    w.u32(p.player_id as u32) // objectId
        .u32(p.player_id as u32) // accountId
        .i16(p.x.round() as i16)
        .i16(p.y.round() as i16)
        .i32(p.hp)
        .i32(p.max_hp)
        .u8(1) // star
        .u8(p.camp)
        .string(name)
        .u16(0) // buffs
        .i16(3) // lifeCount
        .u32(0) // battleExp
        .u8(1) // battleLevel
        .u8(10) // tankLevel
        .i32(p.mp)
        .i32(p.max_mp)
        .i32(p.shield);
}

fn write_props_info(w: &mut BinWriter, skill_id: u32, slot: u8, end_time_ms: u64) {
    w.u32(skill_id)
        .u8(slot)
        .i8(1) // count
        .u64_le_parts(end_time_ms)
        .u64_le_parts(0); // nextChargeTime
}

/// S1550: Scene self (includes HP, MP, shield, and Basic/E/Space/Passive/R skill slots from `GameCatalog`).
pub fn encode_s1550_scene_self(self_player: &PlayerSnapshot, name: &str) -> Vec<u8> {
    let now = now_unix_ms();
    let basic_id = if self_player.cooldowns.skill_basic_id != 0 {
        self_player.cooldowns.skill_basic_id
    } else {
        363100
    };
    let e_id = if self_player.cooldowns.skill_e_id != 0 {
        self_player.cooldowns.skill_e_id
    } else {
        363201
    };
    let sp_id = if self_player.cooldowns.skill_space_id != 0 {
        self_player.cooldowns.skill_space_id
    } else {
        363301
    };
    let r_id = if self_player.cooldowns.skill_r_id != 0 {
        self_player.cooldowns.skill_r_id
    } else {
        363401
    };
    let passive_id = self_player.cooldowns.skill_passive_id;
    let skill_count: u16 = if passive_id > 0 { 5 } else { 4 };
    let mut w = BinWriter::new();
    write_tank_info(&mut w, self_player, name);
    w.i16(250) // fireRate (ms between basic shots)
        .i16(self_player.move_speed.max(120)) // real tank speed
        .u16(skill_count);
    write_props_info(&mut w, basic_id, 0, 0);
    write_props_info(
        &mut w,
        e_id,
        SKILL_SLOT_E,
        if self_player.cooldowns.slot_e_ms > 0 {
            now + self_player.cooldowns.slot_e_ms as u64
        } else {
            0
        },
    );
    write_props_info(
        &mut w,
        sp_id,
        SKILL_SLOT_SPACE,
        if self_player.cooldowns.slot_space_ms > 0 {
            now + self_player.cooldowns.slot_space_ms as u64
        } else {
            0
        },
    );
    if passive_id > 0 {
        write_props_info(&mut w, passive_id, 3, 0);
    }
    write_props_info(
        &mut w,
        r_id,
        SKILL_SLOT_R,
        if self_player.cooldowns.slot_r_ms > 0 {
            now + self_player.cooldowns.slot_r_ms as u64
        } else {
            0
        },
    );
    w.u16(0) // items
        .u8(0) // kills
        .u8(0) // deaths
        .u8(0); // assists
    encode_sixcube_frame(S_SCENE_SELF, &w.finish()).unwrap()
}

/// S1551: Scene others with real bot/player names.
pub fn encode_s1551_scene_others_named(others: &[(&PlayerSnapshot, &str)]) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(others.len() as u16);
    for (p, name) in others {
        write_tank_info(&mut w, p, name);
    }
    encode_sixcube_frame(S_SCENE_OTHERS, &w.finish()).unwrap()
}

/// S1551: Scene others.
pub fn encode_s1551_scene_others(others: &[&PlayerSnapshot]) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(others.len() as u16);
    for p in others {
        let name = format!("tank_{}", p.player_id);
        write_tank_info(&mut w, p, &name);
    }
    encode_sixcube_frame(S_SCENE_OTHERS, &w.finish()).unwrap()
}

/// S1586: Scene entered.
pub fn encode_s1586_scene_entered() -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32((now_unix_ms() / 1000) as u32).u8(0);
    encode_sixcube_frame(S_SCENE_ENTERED, &w.finish()).unwrap()
}

/// S1564: SyncSceneData (10 vectors: moves, fires, skills, hp, npcDeaths, mp, blownBullets, removedObjects, expiredBullets, shields).
pub fn encode_s1564_scene_update(
    players: &[PlayerSnapshot],
    fires: &[FireEvent],
    skill_casts: &[SkillCastEvent],
) -> Vec<u8> {
    encode_s1564_scene_update_full(players, fires, skill_casts, &[], &[])
}

/// S1564: Full SyncSceneData including blown & expired bullet IDs.
pub fn encode_s1564_scene_update_full(
    players: &[PlayerSnapshot],
    fires: &[FireEvent],
    skill_casts: &[SkillCastEvent],
    blown_bullets: &[u32],
    expired_bullets: &[u32],
) -> Vec<u8> {
    let mut w = BinWriter::new();
    // 1. moves (real direction 0..7 when moving, 8 when idle; real effective speed)
    w.u16(players.len() as u16);
    for p in players {
        w.u32(p.player_id as u32)
            .i16(p.x.round() as i16)
            .i16(p.y.round() as i16)
            .i16(p.move_speed)
            .u8(p.move_dir)
            .u8(0); // moveType
    }
    // 2. fires (22 bytes each: bulletId, objectId, startX, startY, destX, destY, speed, templateId)
    w.u16(fires.len() as u16);
    for f in fires {
        w.u32(f.bullet_id)
            .u32(f.owner_id as u32)
            .i16(f.start_x.round() as i16)
            .i16(f.start_y.round() as i16)
            .i16(f.dest_x.round() as i16)
            .i16(f.dest_y.round() as i16)
            .i16(f.speed)
            .u32(f.template_id);
    }
    // 3. skills (22 bytes each: casterId, targetId, skillId, startX, startY, x, y, isReady, count)
    // Emit execute event (isReady=0) so `battle_effects.js` plays skill VFX + sound immediately
    // without triggering `readyCast` movement/attack lock.
    w.u16(skill_casts.len() as u16);
    for s in skill_casts {
        w.u32(s.caster_id as u32)
            .u32(s.target_id as u32)
            .u32(s.skill_id)
            .i16(s.start_x.round() as i16)
            .i16(s.start_y.round() as i16)
            .i16(s.dest_x.round() as i16)
            .i16(s.dest_y.round() as i16)
            .u8(0) // isReady=0 (execute)
            .u8(1); // count
    }
    // 4. hp
    w.u16(players.len() as u16);
    for p in players {
        w.u32(p.player_id as u32).i32(p.hp);
    }
    // 5. npcDeaths
    w.u16(0);
    // 6. mp
    w.u16(players.len() as u16);
    for p in players {
        w.u32(p.player_id as u32).i32(p.mp);
    }
    // 7. blownBullets
    w.u16(blown_bullets.len() as u16);
    for &bid in blown_bullets {
        w.u32(bid);
    }
    // 8. removedObjects
    w.u16(0);
    // 9. expiredBullets
    w.u16(expired_bullets.len() as u16);
    for &bid in expired_bullets {
        w.u32(bid);
    }
    // 10. shields
    w.u16(players.len() as u16);
    for p in players {
        w.u32(p.player_id as u32).i32(p.shield);
    }
    encode_sixcube_frame(S_SCENE_UPDATE, &w.finish()).unwrap()
}

/// S1605: Floating HP change notifications (`NotifyHpVary`: vector of {objectId, delta, fury, casterId}).
pub fn encode_s1605_hp_change(changes: &[HpChangeEvent]) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(changes.len() as u16);
    for c in changes {
        w.u32(c.object_id).i32(c.delta).u8(c.fury).u32(c.caster_id);
    }
    encode_sixcube_frame(S_HP_CHANGE, &w.finish()).unwrap()
}

/// S1566: KillInfo notification wrapper from `KillFeedEvent`.
pub fn encode_s1566_kill_event(k: &KillFeedEvent) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(k.killer_id)
        .u32(k.victim_id)
        .u32(k.skill_id)
        .i16(k.x)
        .i16(k.y)
        .u8(1) // multiCount
        .u8(1) // killerStreak
        .u8(0) // victimStreak
        .u8(0) // firstBlood
        .u16(0); // assists
    encode_sixcube_frame(S_KILL_INFO, &w.finish()).unwrap()
}

/// S1561: Scene scoreboard stats snapshot (`sceneStats`).
/// The HTML5 client waits for this ordered marker after all `S1556` static objects
/// before setting `combat.objectsReady = true` and unlocking player movement/skills.
pub fn encode_s1561_scene_stats(actors: &[(u32, u8)]) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u16(actors.len() as u16);
    for &(account_id, battle_level) in actors {
        w.u32(account_id);
        w.u16(21);
        for _ in 0..21 {
            w.i32(0);
        }
        w.u8(battle_level);
    }
    encode_sixcube_frame(S_SCENE_STATS, &w.finish()).unwrap()
}

/// S1572: Skill cooldown update (PropsInfo precedes ownerId on wire, per `combat_protocol.js`).
pub fn encode_s1572_skill_cooldown(
    owner_id: u32,
    skill_id: u32,
    slot: u8,
    remaining_ms: u32,
) -> Vec<u8> {
    let end_time = if remaining_ms > 0 {
        now_unix_ms() + remaining_ms as u64
    } else {
        0
    };
    let mut w = BinWriter::new();
    write_props_info(&mut w, skill_id, slot, end_time);
    w.u32(owner_id);
    encode_sixcube_frame(S_SKILL_COOLDOWN, &w.finish()).unwrap()
}

/// S1731: Camp / objective score update.
pub fn encode_s1731_camp_score(scores: &ObjectiveScoreHud) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(scores.camp1).u32(scores.camp2);
    encode_sixcube_frame(S_CAMP_SCORE, &w.finish()).unwrap()
}

/// S1556: SceneObjectAdd (Bases, Turrets, Map NPCs).
pub fn encode_s1556_scene_object_add(scene_id: u32, npc: &crate::db::MapNpcSpawn) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(scene_id)
        .u32(npc.object_id)
        .u32(npc.template_id)
        .i16(npc.x.round() as i16)
        .i16(npc.y.round() as i16)
        .i32(npc.max_hp)
        .u8(npc.camp)
        .i32(npc.max_hp)
        .u32(0) // ownerId
        .i32(0) // shield
        .u16(0); // buffs vector
    encode_sixcube_frame(S_SCENE_OBJECT_ADD, &w.finish()).unwrap()
}

/// S1553: TankRelive countdown.
pub fn encode_s1553_tank_relive(account_id: u32, remaining_ms: i32) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(account_id).i32(remaining_ms);
    encode_sixcube_frame(S_TANK_RELIVE, &w.finish()).unwrap()
}

/// S1566: KillInfo notification.
pub fn encode_s1566_kill_info(
    killer_id: u32,
    victim_id: u32,
    skill_id: u32,
    x: i16,
    y: i16,
    first_blood: bool,
) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(killer_id)
        .u32(victim_id)
        .u32(skill_id)
        .i16(x)
        .i16(y)
        .u8(1) // multiCount
        .u8(1) // killerStreak
        .u8(0) // victimStreak
        .u8(if first_blood { 1 } else { 0 })
        .u16(0); // assists vector
    encode_sixcube_frame(S_KILL_INFO, &w.finish()).unwrap()
}

/// S1708: BattleEnd settlement packet matching `combat_protocol.js:182-190`.
pub fn encode_s1708_battle_end(
    scene_id: u32,
    map_id: u32,
    battle_secs: u32,
    win_camp: u8,
    actors: &[(u32, u32, u8, i16, i16)], // (account_id, tank_id, camp, old_elo, new_elo)
    scene_uuid: &str,
) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(scene_id)
        .u32(map_id)
        .u32(battle_secs)
        .u8(1) // roomType
        .u8(win_camp)
        .u8(1) // winType (base destroyed / score)
        .i16(0) // redLifeCount
        .i16(0) // blueLifeCount
        .u16(actors.len() as u16);
    for &(aid, tid, camp, old_elo, new_elo) in actors {
        let is_win = if camp == win_camp { 1u8 } else { 0u8 };
        w.u32(aid)
            .u32(tid)
            .u16(0) // stats vector
            .i16(0) // teamMerit
            .i16(old_elo)
            .i16(new_elo)
            .i16(10) // tankGains
            .i32(10) // newTankGains
            .u8(0) // award
            .u8(is_win)
            .u8(0) // robotType
            .u8(1) // eloSection
            .u8(1) // battleLevel
            .u8(1) // roomCount
            .u8(camp)
            .u16(0) // exp vector
            .u16(0) // coins vector
            .u16(0) // tankExp vector
            .u16(0) // items vector
            .u8(0)
            .u8(0)
            .u8(0)
            .u8(0)
            .u8(0); // pve 5x u8
    }
    w.u16(0); // escaped vector
    w.buf.extend_from_slice(&1.0f32.to_le_bytes()); // serverExpRate
    w.buf.extend_from_slice(&1.0f32.to_le_bytes()); // tokenGoldRate
    w.u8(0) // bpvpActOpen
        .u32(100) // itemDropRate
        .u32(0) // killerId
        .u32(0) // assisterId
        .u32(0) // kdaId
        .u32(0) // destroyerId
        .u32(0) // victoryMvpId
        .u32(0) // defeatMvpId
        .string(scene_uuid);
    encode_sixcube_frame(S_BATTLE_END, &w.finish()).unwrap()
}

/// S1710/S1731/S1733: camp score with an explicit message id (`pk_rules.score_packets`).
pub fn encode_camp_score_with_id(msg_id: u16, scores: &ObjectiveScoreHud) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(scores.camp1).u32(scores.camp2);
    encode_sixcube_frame(msg_id, &w.finish()).unwrap()
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ActorSettleRewards {
    pub team_merit: i16,
    pub old_elo: i16,
    pub new_elo: i16,
    pub elo_section: u8,
    pub exp_gain: i32,
    pub silver_gain: i32,
}

/// S1708 settlement exactly as `pk_rules.settlement` packs it
/// (`<IIIBBBhhH` header, `<IIH21i4hi7B4H5B` rows, `<HffB7IH` tail + uuid).
pub fn encode_s1708_settlement(
    scene_id: u32,
    result: &crate::protocol::BattleResult,
    ranked: bool,
) -> Vec<u8> {
    encode_s1708_settlement_with_rewards(
        scene_id,
        result,
        ranked,
        &std::collections::HashMap::new(),
    )
}

pub fn encode_s1708_settlement_with_rewards(
    scene_id: u32,
    result: &crate::protocol::BattleResult,
    ranked: bool,
    rewards: &std::collections::HashMap<u64, ActorSettleRewards>,
) -> Vec<u8> {
    let mut w = BinWriter::new();
    let winner = result.winner;
    w.u32(scene_id)
        .u32(result.map_id)
        .u32(result.elapsed_secs)
        .u8(if ranked { 9 } else { 2 })
        .u8(winner)
        .u8(if winner == 0 { 4 } else { 1 })
        .i16(result.score_camp1.clamp(i16::MIN as i32, i16::MAX as i32) as i16)
        .i16(result.score_camp2.clamp(i16::MIN as i32, i16::MAX as i32) as i16)
        .u16(result.actors.len() as u16);
    for a in &result.actors {
        let team = result.actors.iter().filter(|o| o.camp == a.camp).count() as u8;
        let rw = rewards.get(&a.account_id).copied().unwrap_or_default();
        w.u32(a.account_id as u32).u32(a.tank_id).u16(21);
        for v in a.stats {
            w.i32(v);
        }
        w.i16(rw.team_merit)
            .i16(rw.old_elo)
            .i16(rw.new_elo)
            .i16(0) // tankGains
            .i32(0) // newTankGains
            .u8(0) // award
            .u8(u8::from(winner == a.camp))
            .u8(u8::from(a.is_bot))
            .u8(rw.elo_section)
            .u8(5) // tank level
            .u8(team)
            .u8(a.camp);
        if rw.exp_gain > 0 {
            w.u16(1).i32(1).i32(rw.exp_gain);
        } else {
            w.u16(0);
        }
        if rw.silver_gain > 0 {
            w.u16(1).i32(1).i32(rw.silver_gain);
        } else {
            w.u16(0);
        }
        w.u16(0)
            .u16(0) // tankExp, items vectors
            .u8(0)
            .u8(0)
            .u8(0)
            .u8(0)
            .u8(0);
    }
    let best = |idx: usize| -> u32 {
        result
            .actors
            .iter()
            .filter(|a| a.stats[idx] > 0)
            .max_by_key(|a| (a.stats[idx], a.stats[6], std::cmp::Reverse(a.account_id)))
            .map(|a| a.account_id as u32)
            .unwrap_or(0)
    };
    let mvp = result
        .actors
        .iter()
        .filter(|a| a.camp == winner)
        .max_by(|x, y| {
            let fx = (x.stats[1] + x.stats[3]) as f64 / x.stats[0].max(1) as f64;
            let fy = (y.stats[1] + y.stats[3]) as f64 / y.stats[0].max(1) as f64;
            fx.partial_cmp(&fy)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(x.stats[6].cmp(&y.stats[6]))
                .then(y.account_id.cmp(&x.account_id))
        })
        .map(|a| a.account_id as u32)
        .unwrap_or(0);
    let destroyer = if crate::engine::handle::is_base_map(result.map_id) {
        best(7)
    } else {
        0
    };
    w.u16(0); // escaped vector
    w.buf.extend_from_slice(&1.0f32.to_le_bytes());
    w.buf.extend_from_slice(&1.0f32.to_le_bytes());
    w.u8(0)
        .u32(0)
        .u32(best(1))
        .u32(best(3))
        .u32(mvp)
        .u32(destroyer)
        .u32(mvp)
        .u32(0)
        .string(&if result.match_uuid.is_empty() {
            format!("local-pk-{}", scene_id)
        } else {
            result.match_uuid.clone()
        });
    encode_sixcube_frame(S_BATTLE_END, &w.finish()).unwrap()
}

/// S1707: Scene exit.
pub fn encode_s1707_scene_exit(scene_id: u32, account_id: u32) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(0) // errorId
        .u32(scene_id)
        .u32(account_id)
        .u32(0) // exitType
        .u32(0); // isObserver
    encode_sixcube_frame(S_SCENE_EXIT, &w.finish()).unwrap()
}

/// S1017: Back to main.
pub fn encode_s1017_back_to_main() -> Vec<u8> {
    encode_sixcube_frame(S_BACK_TO_MAIN, &[]).unwrap()
}

/// S60007: `m81337_rooms_protocol.js` multiplayer rooms JSON reply with real visuals, bots, and online roster.
pub fn encode_s60007_rooms_reply_with_visuals(
    action: &str,
    request_id: &str,
    room: Option<&RoomSummary>,
    visuals: &std::collections::HashMap<u64, PlayerVisual>,
    online: &[OnlineEntry],
) -> Vec<u8> {
    let default_vis = PlayerVisual::default();
    let room_json = room.map(|r| {
        let mut seats = Vec::with_capacity(10);
        let mut occupied: [Option<serde_json::Value>; 10] = Default::default();
        let mut used_ids: std::collections::HashSet<u64> = std::collections::HashSet::new();
        let mut actual_humans = 0usize;
        let mut actual_bots = 0usize;

        // Place humans FIRST (owner first so validRoom's owner-in-seats invariant always holds).
        let mut ordered_players: Vec<_> = r.players.iter().collect();
        ordered_players.sort_by_key(|p| if p.player_id == r.host_id { 0u8 } else { 1u8 });
        for p in ordered_players {
            if p.player_id == 0 || !used_ids.insert(p.player_id) {
                continue;
            }
            let pref_range = if p.camp == 2 { 5..10 } else { 0..5 };
            let slot_opt = pref_range
                .clone()
                .find(|&s| occupied[s].is_none())
                .or_else(|| (0..10).find(|&s| occupied[s].is_none()));
            let Some(slot) = slot_opt else { continue };
            let camp = if slot < 5 { 1 } else { 2 };
            let vis = visuals.get(&p.player_id).unwrap_or(&default_vis);
            occupied[slot] = Some(serde_json::json!({
                "slot": slot,
                "camp": camp,
                "kind": "human",
                "account_id": p.player_id,
                "name": p.player_name,
                "level": vis.level.min(255),
                "avatar_id": vis.avatar_id,
                "tank_id": vis.tank_id,
                "tank_level": vis.tank_level.min(255),
                "external_id": vis.external_id,
                "guild_name": vis.team_name,
                "ready": p.ready,
                "connected": true
            }));
            actual_humans += 1;
        }

        // Place bots into remaining free slots of their camp (never colliding with humans or each other).
        for b in &r.bots {
            if b.bot_id == 0 || !used_ids.insert(b.bot_id) {
                continue;
            }
            let pref_range = if b.camp == 2 { 5..10 } else { 0..5 };
            let slot_opt = if b.slot < 10
                && pref_range.contains(&b.slot)
                && occupied[b.slot].is_none()
            {
                Some(b.slot)
            } else {
                pref_range.clone().find(|&s| occupied[s].is_none())
            };
            let Some(slot) = slot_opt else { continue };
            let camp = if slot < 5 { 1 } else { 2 };
            occupied[slot] = Some(serde_json::json!({
                "slot": slot,
                "camp": camp,
                "kind": "bot",
                "account_id": b.bot_id,
                "name": b.name,
                "level": (b.tank_level.max(1) as u32 * 5).min(255),
                "avatar_id": 0,
                "tank_id": b.tank_id,
                "tank_level": (b.tank_level as u32).min(255),
                "external_id": b.external_id,
                "ready": true,
                "connected": true
            }));
            actual_bots += 1;
        }

        for (slot, entry) in occupied.into_iter().enumerate() {
            let camp = if slot < 5 { 1 } else { 2 };
            match entry {
                Some(v) => seats.push(v),
                None => seats.push(serde_json::json!({
                    "slot": slot,
                    "camp": camp,
                    "kind": "empty",
                    "account_id": null
                })),
            }
        }

        let phase = match r.status {
            RoomStatus::Waiting => "waiting",
            RoomStatus::InBattle => "battle",
            RoomStatus::Finished => "waiting",
        };
        let code = format!("{:06}", r.room_id);
        let map_id = if r.map_id > 0 {
            r.map_id
        } else {
            DEFAULT_MAP_ID
        };
        let is_ranked = r.mode == 9;
        let is_ranked_team = is_ranked && r.status == RoomStatus::Waiting && actual_bots == 0;
        serde_json::json!({
            "room_id": r.room_id,
            "code": code,
            "owner_id": r.host_id,
            "revision": r.revision.max(1),
            "phase": phase,
            "ranked": is_ranked,
            "ranked_team": is_ranked_team,
            "max_num": if is_ranked_team { 5 } else { 10 },
            "min_num": if is_ranked_team { 1 } else { 2 },
            "map_id": map_id,
            "room_type": if is_ranked { 9 } else { 1 },
            "mode": r.mode.max(1),
            "name": r.name,
            "bot_ai_camps": { "1": "legacy", "2": "legacy" },
            "seats": seats,
            "human_count": actual_humans,
            "bot_count": actual_bots
        })
    });

    let mut seen_online: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let online_json: Vec<serde_json::Value> = online
        .iter()
        .filter(|o| o.account_id > 0 && seen_online.insert(o.account_id))
        .take(100)
        .map(|o| {
            serde_json::json!({
                "account_id": o.account_id,
                "name": o.name,
                "avatar_id": o.avatar_id,
                "level": o.level.min(255),
                "status": o.status,
                "can_invite": o.can_invite
            })
        })
        .collect();

    let body = serde_json::json!({
        "v": 1,
        "ok": true,
        "action": action,
        "request_id": request_id,
        "server_time_ms": now_unix_ms(),
        "room": room_json,
        "online": online_json,
        "invites": [],
        "queue": {
            "active": false,
            "status": "idle",
            "wait_remaining_ms": 0,
            "accept": null
        }
    });

    let mut w = BinWriter::new();
    w.string(&body.to_string());
    encode_sixcube_frame(S_ROOMS_REPLY, &w.finish()).unwrap()
}

#[derive(Clone, Debug)]
pub struct RoomInvite {
    pub invite_id: String,
    pub room_id: u64,
    pub from_id: u64,
    pub from_name: String,
    pub to_id: u64,
    pub camp: u8,
    pub expires_at_ms: u64,
}

fn room_invites_store() -> &'static std::sync::Mutex<Vec<RoomInvite>> {
    static STORE: std::sync::OnceLock<std::sync::Mutex<Vec<RoomInvite>>> =
        std::sync::OnceLock::new();
    STORE.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

pub fn create_room_invite(
    room_id: u64,
    from_id: u64,
    from_name: String,
    to_id: u64,
    camp: u8,
) -> RoomInvite {
    let now = now_unix_ms();
    let expires = now + 30_000;
    let inv = RoomInvite {
        invite_id: format!("inv-{}-{}-{}-{}", room_id, from_id, to_id, now),
        room_id,
        from_id,
        from_name,
        to_id,
        camp: if camp == 2 { 2 } else { 1 },
        expires_at_ms: expires,
    };
    if let Ok(mut list) = room_invites_store().lock() {
        list.retain(|x| x.expires_at_ms > now && !(x.room_id == room_id && x.to_id == to_id));
        list.push(inv.clone());
    }
    inv
}

pub fn take_room_invite(to_id: u64, invite_id: &str) -> Option<RoomInvite> {
    let now = now_unix_ms();
    let mut list = room_invites_store().lock().ok()?;
    list.retain(|x| x.expires_at_ms > now);
    let pos = list
        .iter()
        .position(|x| x.to_id == to_id && x.invite_id == invite_id)?;
    Some(list.remove(pos))
}

/// Room an invitation leads to, without using the invitation up.
pub fn room_of_invite(to_id: u64, invite_id: &str) -> Option<u64> {
    let list = room_invites_store().lock().ok()?;
    let invite = list.iter().find(|x| x.to_id == to_id && x.invite_id == invite_id)?;
    Some(invite.room_id)
}

pub fn list_room_invites_json(to_id: u64) -> Vec<serde_json::Value> {
    let now = now_unix_ms();
    let Ok(mut list) = room_invites_store().lock() else {
        return Vec::new();
    };
    list.retain(|x| x.expires_at_ms > now);
    list.iter()
        .filter(|x| x.to_id == to_id)
        .map(|x| {
            serde_json::json!({
                "invite_id": x.invite_id,
                "room_id": x.room_id,
                "code": x.room_id.to_string(),
                "from_id": x.from_id,
                "from_name": x.from_name,
                "camp": x.camp,
                "expires_at_ms": x.expires_at_ms,
            })
        })
        .collect()
}

pub fn attach_room_invites(base_frame: Vec<u8>, target_pid: u64) -> Vec<u8> {
    let invites = list_room_invites_json(target_pid);
    if invites.is_empty() {
        return base_frame;
    }
    let mut r = BinReader::new(&base_frame[8..]);
    if let Ok(json_str) = r.string() {
        if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&json_str) {
            if let Some(obj) = v.as_object_mut() {
                obj.insert("invites".to_string(), serde_json::Value::Array(invites));
            }
            let mut w = BinWriter::new();
            w.string(&v.to_string());
            return encode_sixcube_frame(S_ROOMS_REPLY, &w.finish()).unwrap();
        }
    }
    base_frame
}

/// S60007: `m81337_rooms_protocol.js` multiplayer rooms JSON reply with custom `queue` state (Ranked 5v5 matchmaking).
pub fn encode_s60007_rooms_reply_with_queue(
    action: &str,
    request_id: &str,
    room: Option<&RoomSummary>,
    visuals: &std::collections::HashMap<u64, PlayerVisual>,
    online: &[OnlineEntry],
    queue_json: serde_json::Value,
) -> Vec<u8> {
    let base_frame =
        encode_s60007_rooms_reply_with_visuals(action, request_id, room, visuals, online);
    let mut r = BinReader::new(&base_frame[8..]);
    if let Ok(json_str) = r.string() {
        if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&json_str) {
            if let Some(obj) = v.as_object_mut() {
                obj.insert("queue".to_string(), queue_json);
            }
            let mut w = BinWriter::new();
            w.string(&v.to_string());
            return encode_sixcube_frame(S_ROOMS_REPLY, &w.finish()).unwrap();
        }
    }
    base_frame
}

/// Adds the Ranked draft to an S60007 frame. Seats show a tank only once it is locked, so nobody
/// can read the other team's plans from the packet.
pub fn attach_rank_draft(base_frame: Vec<u8>, draft: serde_json::Value) -> Vec<u8> {
    let Ok(json_str) = BinReader::new(&base_frame[8..]).string() else {
        return base_frame;
    };
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&json_str) else {
        return base_frame;
    };
    let mut locked = std::collections::HashMap::new();
    for team in ["1", "2"] {
        for s in draft["teams"][team].as_array().into_iter().flatten() {
            locked.insert(s["account_id"].as_u64(), (s["tank_id"].clone(), s["name"].clone()));
        }
    }
    let Some(room) = v.get_mut("room").and_then(|r| r.as_object_mut()) else {
        return base_frame;
    };
    // The other team stays anonymous until the draft is over (loading screen).
    let hide = draft["phase"] != "done";
    for seat in room.get_mut("seats").and_then(|s| s.as_array_mut()).into_iter().flatten() {
        if let Some((tank, name)) = locked.get(&seat["account_id"].as_u64()) {
            if hide && seat["camp"] != draft["camp"] {
                seat["name"] = name.clone();
                seat["avatar_id"] = serde_json::json!(0);
                seat["level"] = serde_json::json!(1);
                if seat.get("guild_name").is_some() {
                    seat["guild_name"] = serde_json::json!("");
                }
            }
            if tank != 0 {
                seat["tank_id"] = tank.clone();
            } else {
                seat["tank_id"] = serde_json::json!(0);
                seat["external_id"] = serde_json::json!(0);
                seat["name"] = name.clone();
            }
        }
    }
    room.insert("draft".to_string(), draft);
    let mut w = BinWriter::new();
    w.string(&v.to_string());
    encode_sixcube_frame(S_ROOMS_REPLY, &w.finish()).unwrap()
}

/// S60007: `m81337_rooms_protocol.js` multiplayer rooms JSON error reply (`ok: false`).
pub fn encode_s60007_rooms_error(
    action: &str,
    request_id: &str,
    code: &str,
    message: &str,
    room: Option<&RoomSummary>,
    visuals: &std::collections::HashMap<u64, PlayerVisual>,
    online: &[OnlineEntry],
) -> Vec<u8> {
    let base_frame =
        encode_s60007_rooms_reply_with_visuals(action, request_id, room, visuals, online);
    let mut r = BinReader::new(&base_frame[8..]);
    if let Ok(json_str) = r.string() {
        if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&json_str) {
            if let Some(obj) = v.as_object_mut() {
                obj.insert("ok".to_string(), serde_json::json!(false));
                obj.insert(
                    "error".to_string(),
                    serde_json::json!({ "code": code, "message": message }),
                );
            }
            let mut w = BinWriter::new();
            w.string(&v.to_string());
            return encode_sixcube_frame(S_ROOMS_REPLY, &w.finish()).unwrap();
        }
    }
    base_frame
}

/// S60007: default wrapper without custom visuals.
pub fn encode_s60007_rooms_reply(
    action: &str,
    request_id: &str,
    room: Option<&RoomSummary>,
) -> Vec<u8> {
    encode_s60007_rooms_reply_with_visuals(
        action,
        request_id,
        room,
        &std::collections::HashMap::new(),
        &[],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s1100_large_bag_is_split_not_truncated() {
        // [deku-skin-patch]
        let row = |i: usize| crate::db::BagItemRow {
            uuid: format!("skin-exch-3005616-{:012}", i),
            template_id: 3000000 + i as u32,
            life_time: 0,
            ext_flag: 1,
            count: 1,
            level: 0,
            upgrade_level: 0,
            exp: 0,
            rank: 0,
            upgrade_cost: 0,
            rank_cost: 0,
            create_time: 1797830527,
            slot_no: i as i16,
        };
        let parse = |bytes: &[u8]| SixcubeParser::new().push(bytes).expect("parse");
        let small: Vec<_> = (0..12).map(row).collect();
        let f = parse(&encode_s1100_container_rows(6, &small));
        assert_eq!(f.len(), 1);
        assert_eq!(*f[0].payload.last().unwrap(), 1);
        let big: Vec<_> = (0..334).map(row).collect();
        let f = parse(&encode_s1100_container_rows(6, &big));
        assert_eq!(f.len(), 2);
        let count = |p: &[u8]| u16::from_le_bytes([p[4], p[5]]) as usize;
        assert!(f.iter().all(|fr| fr.msg_id == S_CONTAINER));
        assert_eq!(count(&f[0].payload), 300);
        assert_eq!(*f[0].payload.last().unwrap(), 1);
        assert_eq!(count(&f[1].payload), 34);
        assert_eq!(*f[1].payload.last().unwrap(), 2);
    }

    #[test]
    fn sixcube_frame_roundtrip_and_chunked_parsing() {
        let f1 = encode_s903_version_ok();
        let f2 = encode_s1003_tick();
        let mut combined = Vec::new();
        combined.extend_from_slice(&f1);
        combined.extend_from_slice(&f2);

        let mut parser = SixcubeParser::new();
        // Feed 3 bytes at a time to test stream reassembly
        let mut parsed = Vec::new();
        for chunk in combined.chunks(3) {
            parsed.extend(parser.push(chunk).unwrap());
        }
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].msg_id, S_VERSION_OK);
        assert_eq!(parsed[0].payload, vec![0, 0]);
        assert_eq!(parsed[1].msg_id, S_TICK);
        assert_eq!(parsed[1].payload.len(), 12);
    }

    #[test]
    fn reject_bad_sixcube_length() {
        let mut parser = SixcubeParser::new();
        // Length = 4 (< 8 header)
        let err = parser.push(&[4, 0, 52, 0, 0, 0, 0, 0]);
        assert!(err.is_err());
    }

    #[test]
    fn hall_s1724_state_mapping_and_rooms_error_reply() {
        use crate::protocol::{RoomPlayerSummary, RoomStatus, RoomSummary};
        let mk = |id: u64, status: RoomStatus| RoomSummary {
            room_id: id,
            name: format!("Room-{id}"),
            host_id: 1,
            max_players: 4,
            map_id: 18,
            mode: 1,
            revision: 1,
            status,
            players: vec![RoomPlayerSummary {
                player_id: 1,
                player_name: "Host".into(),
                ready: false,
                camp: 1,
            }],
            bots: Vec::new(),
        };
        let rooms = vec![
            mk(10, RoomStatus::Waiting),
            mk(11, RoomStatus::Waiting),
            mk(12, RoomStatus::InBattle),
        ];
        let mut pre = std::collections::HashSet::new();
        pre.insert(11u64);
        let frame = encode_s1724_hall_with_prebattle(&rooms, &pre, 1, 0);
        let mut r = BinReader::new(&frame[8..]);
        let count = r.u16().unwrap();
        assert_eq!(count, 3);
        let mut states = Vec::new();
        for _ in 0..count {
            let rid = r.u32().unwrap();
            let _cur = r.u32().unwrap();
            let _max = r.u32().unwrap();
            let _map = r.u32().unwrap();
            let _mode = r.u32().unwrap();
            let st = r.u8().unwrap();
            let _is_val = r.u8().unwrap();
            let _rt = r.u8().unwrap();
            let _name = r.string().unwrap();
            let _team = r.u32().unwrap();
            states.push((rid, st));
        }
        assert_eq!(states, vec![(10, 0), (11, 2), (12, 3)]);

        let err_frame = encode_s60007_rooms_error(
            "join",
            "req-1",
            "room_in_battle",
            "Phòng đang trong trận.",
            None,
            &std::collections::HashMap::new(),
            &[],
        );
        let mut er = BinReader::new(&err_frame[8..]);
        let v: serde_json::Value = serde_json::from_str(&er.string().unwrap()).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"]["code"], "room_in_battle");
    }
}
