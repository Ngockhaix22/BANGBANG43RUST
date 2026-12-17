//! Port of `sign_in.py`, `character_rename.py`, `tank_halos.py`, and `cosmetic_shop.py`:
//! Daily Sign-In (C360/C361/C362 -> S1400), Character Rename (C75, card 2600002),
//! Tank Halo equip (C210 -> S1160), and Cosmetic Shop XML query + S1501 tip framing.

use crate::db::DbStore;
use crate::engine::protocol::{Packet, W};
use crate::player_loadout::is_supported_halo;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

// ── Cosmetic Shop & S1501 Tip Framing ──

pub const COSMETIC_PRICE: i64 = 100;
pub const COSMETIC_SILVER_COIN: i32 = 2;
pub const COSMETIC_GOODS_BASE: i64 = 70_000_000;
pub const TIP_CODE: i32 = 3997;

/// Build S1501 system tip packet (`cosmetic_shop.tip(mid, message)`).
pub fn tip_packet(mid: u32, message: &str) -> Packet {
    let raw = message.as_bytes();
    let mut body = W::default()
        .u32(mid)
        .i32(TIP_CODE)
        .u16(1)
        .u16(raw.len() as u16)
        .done();
    body.extend_from_slice(raw);
    Packet::new(1501, body)
}

/// Build native XML response for cosmetic shop tabs (`gt=3` avatar / `gt=8` background).
pub fn cosmetic_shop_query_xml(
    catalog_rows: &[(i64, i64)],
    gt: i64,
    st: i64,
    page: usize,
    size: usize,
) -> String {
    let size = size.clamp(1, 100);
    let mut rows: Vec<i64> = catalog_rows
        .iter()
        .filter(|&&(_, label)| label == gt && st == 1)
        .map(|&(id, _)| id)
        .collect();
    rows.sort_unstable();
    let now_s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut xml = format!(
        "<?xml version='1.0' encoding='utf-8'?>\n<query amount=\"{}\" cur_time=\"{}\">",
        rows.len(),
        now_s
    );
    let goods_type = if gt == 3 { 3 } else { 8 };
    for &id in rows.iter().skip(page * size).take(size) {
        xml.push_str(&format!(
            "<row goods_id=\"{}\" template_oid=\"{}\" slot_no=\"0\" first_label=\"{}\" second_label=\"1\" \
             goods_type=\"{}\" coin_type=\"{}\" price1=\"{}\" price2=\"0\" price3=\"0\" \
             count_1=\"0\" count_2=\"0\" count_3=\"0\" coin_type2=\"0\" is_agio=\"0\" is_new=\"0\" \
             is_hot=\"0\" is_limit_time=\"0\" is_limit_count=\"0\" limit_level=\"0\" vip_level=\"0\" can_use_gift=\"0\" />",
            COSMETIC_GOODS_BASE + id,
            id,
            gt,
            goods_type,
            COSMETIC_SILVER_COIN,
            COSMETIC_PRICE
        ));
    }
    xml.push_str("</query>");
    xml
}

// ── Daily Sign-In (sign_in.py: C360/C361/C362 -> S1400) ──

pub const SIGNIN_TODAY: u16 = 360;
pub const SIGNIN_MARK: u16 = 361;
pub const SIGNIN_VIP: u16 = 362;
pub const SIGNIN_STATE: u16 = 1400;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct SignInRecord {
    pub year: i32,
    pub month: u32,
    pub flag: u32,
    pub stage: u32,
}

fn vietnam_now() -> (i32, u32, u32) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + 7 * 3600;
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
    (year, m as u32, d as u32)
}

fn signin_key(profile_id: u64) -> String {
    if profile_id == 1 {
        "sign_in_v1".into()
    } else {
        format!("sign_in_v1:{profile_id}")
    }
}

pub fn load_sign_in(db: &DbStore, profile_id: u64, ymd: Option<(i32, u32, u32)>) -> SignInRecord {
    let (year, month, _) = ymd.unwrap_or_else(vietnam_now);
    let key = signin_key(profile_id);
    if let Ok(Some(raw)) = db.get_setting(&key) {
        if let Ok(rec) = serde_json::from_str::<SignInRecord>(&raw) {
            if rec.year == year && rec.month == month {
                return rec;
            }
        }
    }
    SignInRecord {
        year,
        month,
        flag: 0,
        stage: 0,
    }
}

pub fn sign_in_state_packet(rec: &SignInRecord, day: u32) -> Packet {
    let body = W::default()
        .u32(rec.flag)
        .u32(0)
        .u32(rec.year as u32)
        .u32(rec.month)
        .u32(day)
        .u32(rec.flag.count_ones())
        .u32(rec.stage)
        .done();
    Packet::new(SIGNIN_STATE, body)
}

pub fn sign_in_today(
    db: &DbStore,
    profile_id: u64,
    ymd: Option<(i32, u32, u32)>,
) -> Result<(SignInRecord, Packet), String> {
    let (year, month, day) = ymd.unwrap_or_else(vietnam_now);
    let mut rec = load_sign_in(db, profile_id, Some((year, month, day)));
    if day >= 32 {
        return Err("Ngày không hợp lệ.".into());
    }
    if (rec.flag >> day) & 1 != 0 {
        return Err("Hôm nay bạn đã điểm danh rồi.".into());
    }
    rec.flag |= 1u32 << day;
    let json = serde_json::to_string(&rec).map_err(|e| e.to_string())?;
    db.set_setting(&signin_key(profile_id), &json)
        .map_err(|e| e.to_string())?;
    let pkt = sign_in_state_packet(&rec, day);
    Ok((rec, pkt))
}

// ── Character Rename (character_rename.py: C75, card 2600002) ──

pub const RENAME_CARD_TEMPLATE: i64 = 2600002;

pub fn validate_character_name(raw: &str) -> Result<String, String> {
    let name = raw.trim().to_string();
    let count = name.chars().count();
    if !(1..=12).contains(&count) {
        return Err("Tên cần từ 1–12 ký tự, không chứa ký tự điều khiển hoặc < > &.".into());
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | '&'))
    {
        return Err("Tên cần từ 1–12 ký tự, không chứa ký tự điều khiển hoặc < > &.".into());
    }
    Ok(name)
}

pub fn parse_rename_payload(payload: &[u8]) -> Result<String, String> {
    if payload.len() < 6 {
        return Err("Yêu cầu đổi tên không hợp lệ.".into());
    }
    let size = u16::from_le_bytes([payload[0], payload[1]]) as usize;
    if !(1..=96).contains(&size) || payload.len() < 6 + size {
        return Err("Tên nhân vật không hợp lệ.".into());
    }
    let s = std::str::from_utf8(&payload[2..2 + size])
        .map_err(|_| "Tên nhân vật không hợp lệ.".to_string())?;
    let sex = i32::from_le_bytes(payload[2 + size..6 + size].try_into().unwrap());
    if sex != 0 {
        return Err("Yêu cầu đổi tên không hợp lệ.".into());
    }
    validate_character_name(s)
}

/// Apply C75 character rename atomically: checks uniqueness across `worlds`, consumes 1 card `2600002` from bag 2,
/// and updates `worlds.state["name"]`.
pub fn apply_character_rename(
    db: &DbStore,
    profile_id: u64,
    new_name: &str,
    in_battle: bool,
) -> Result<String, String> {
    let name = validate_character_name(new_name)?;
    if in_battle {
        return Err("Hãy về sảnh để đổi tên nhân vật.".into());
    }
    db.with_conn(|conn| {
        let raw_state: String = conn
            .query_row(
                "SELECT state FROM worlds WHERE profile_id=?1",
                [profile_id as i64],
                |r| r.get(0),
            )
            .map_err(|_| "Không tìm thấy nhân vật.".to_string())?;
        let mut st: Value = serde_json::from_str(&raw_state).map_err(|e| e.to_string())?;
        if st.get("name").and_then(|v| v.as_str()) == Some(name.as_str()) {
            return Ok(name.clone());
        }
        // Check duplicate name (case-insensitive) across all other profiles
        let mut stmt = conn
            .prepare("SELECT profile_id, state FROM worlds WHERE profile_id != ?1")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query([profile_id as i64]).map_err(|e| e.to_string())?;
        let lower_target = name.to_lowercase();
        while let Some(r) = rows.next().map_err(|e| e.to_string())? {
            if let Ok(other_raw) = r.get::<_, String>(1) {
                if let Ok(other_v) = serde_json::from_str::<Value>(&other_raw) {
                    if other_v
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_lowercase() == lower_target)
                        .unwrap_or(false)
                    {
                        return Err("Tên này đã có nhân vật khác sử dụng.".into());
                    }
                }
            }
        }
        drop(rows);
        drop(stmt);

        // Consume 1 Rename Card (2600002) from container 2 (prefer canonical py_storage)
        if let Some(mut inv) = crate::py_storage::read_inventory(conn, profile_id) {
            crate::py_storage::remove_item(&mut inv, RENAME_CARD_TEMPLATE as u64, Some(2), 1)
                .map_err(|_| "Cần 1 Thẻ Đổi Tên để đổi tên nhân vật.".to_string())?;
            crate::py_storage::write_inventory(conn, profile_id, &inv)?;
        } else {
            let bag_raw: Option<String> = conn
                .query_row(
                    "SELECT data FROM inventory WHERE profile_id=?1 AND container=2",
                    [profile_id as i64],
                    |r| r.get(0),
                )
                .ok();
            let mut items: Vec<Value> = bag_raw
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            let idx = items
                .iter()
                .position(|it| {
                    it.get("template_id").and_then(|v| v.as_i64()) == Some(RENAME_CARD_TEMPLATE)
                        && it.get("count").and_then(|v| v.as_i64()).unwrap_or(0) > 0
                        && it.get("life_time").and_then(|v| v.as_i64()).unwrap_or(0) == 0
                })
                .ok_or_else(|| "Cần 1 Thẻ Đổi Tên để đổi tên nhân vật.".to_string())?;
            let new_cnt = items[idx]
                .get("count")
                .and_then(|v| v.as_i64())
                .unwrap_or(1)
                - 1;
            if new_cnt <= 0 {
                items.remove(idx);
            } else {
                items[idx]["count"] = serde_json::json!(new_cnt);
            }
            let encoded_bag = serde_json::to_string(&items).map_err(|e| e.to_string())?;
            conn.execute(
                "UPDATE inventory SET data=?1 WHERE profile_id=?2 AND container=2",
                rusqlite::params![encoded_bag, profile_id as i64],
            )
            .map_err(|e| e.to_string())?;
        }

        st["name"] = serde_json::json!(name);
        let encoded_state = serde_json::to_string(&st).map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE worlds SET state=?1 WHERE profile_id=?2",
            rusqlite::params![encoded_state, profile_id as i64],
        )
        .map_err(|e| e.to_string())?;
        Ok(name.clone())
    })
}

// ── Tank Halo Equip (tank_halos.py: C210 -> S1160) ──

pub fn parse_halo_payload(payload: &[u8]) -> Result<(String, u32), String> {
    if payload.len() < 6 {
        return Err("Yêu cầu vòng sáng không hợp lệ.".into());
    }
    let size = u16::from_le_bytes([payload[0], payload[1]]) as usize;
    if !(1..=200).contains(&size) || payload.len() < 6 + size {
        return Err("Yêu cầu vòng sáng không hợp lệ.".into());
    }
    let uuid = std::str::from_utf8(&payload[2..2 + size])
        .map_err(|_| "Yêu cầu vòng sáng không hợp lệ.".to_string())?
        .to_string();
    let halo = u32::from_le_bytes(payload[2 + size..6 + size].try_into().unwrap());
    if halo != 0 && !is_supported_halo(halo) {
        return Err("Vòng sáng này chưa đủ tài nguyên gốc để sử dụng.".into());
    }
    Ok((uuid, halo))
}

pub fn halo_ack_packet(ok: bool, uuid: &str, halo: u32) -> Packet {
    let raw = uuid.as_bytes();
    let mut body = W::default()
        .u8(if ok { 1 } else { 0 })
        .u16(raw.len() as u16)
        .done();
    body.extend_from_slice(raw);
    body.extend_from_slice(&halo.to_le_bytes());
    Packet::new(1160, body)
}

/// Apply halo equip atomically to SQLite `garage` and `worlds.state`.
pub fn apply_halo_equip(
    db: &DbStore,
    profile_id: u64,
    uuid: &str,
    halo: u32,
) -> Result<Packet, String> {
    if halo != 0 && !is_supported_halo(halo) {
        return Err("Vòng sáng này chưa đủ tài nguyên gốc để sử dụng.".into());
    }
    db.with_conn(|conn| {
        let raw: String = conn
            .query_row(
                "SELECT data FROM garage WHERE profile_id=?1 AND uuid=?2",
                rusqlite::params![profile_id as i64, uuid],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let mut rec: Value = serde_json::from_str(&raw).unwrap_or_default();
        rec["halo_id"] = serde_json::json!(halo);
        let updated = serde_json::to_string(&rec).unwrap_or(raw);
        conn.execute(
            "UPDATE garage SET data=?1 WHERE profile_id=?2 AND uuid=?3",
            rusqlite::params![updated, profile_id as i64, uuid],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .map_err(|_| "Bạn chưa sở hữu tank này.".to_string())?;
    Ok(halo_ack_packet(true, uuid, halo))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_and_halo_and_tip_packets_match_python() {
        assert_eq!(
            validate_character_name("  ChiếnBinh ").unwrap(),
            "ChiếnBinh"
        );
        assert!(validate_character_name("Bad<Name>").is_err());
        assert!(validate_character_name("1234567890123").is_err());

        let tip = tip_packet(75, "OK");
        assert_eq!(tip.mid, 1501);
        assert_eq!(tip.body.len(), 4 + 4 + 2 + 2 + 2);

        let ack = halo_ack_packet(true, "u1", 5500002);
        assert_eq!(ack.mid, 1160);
        assert_eq!(ack.body.len(), 1 + 2 + 2 + 4);

        let xml = cosmetic_shop_query_xml(&[(2801001, 3), (2801002, 3), (90001, 8)], 3, 1, 0, 10);
        assert!(xml.contains("amount=\"2\""));
        assert!(xml.contains("goods_id=\"72801001\""));
    }

    #[test]
    fn sign_in_state_packet_layout() {
        let rec = SignInRecord {
            year: 2026,
            month: 12,
            flag: (1 << 1) | (1 << 14),
            stage: 0,
        };
        let pkt = sign_in_state_packet(&rec, 14);
        assert_eq!(pkt.mid, 1400);
        assert_eq!(pkt.body.len(), 28);
    }
}
