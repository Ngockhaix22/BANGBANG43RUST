//! Per-profile PvP room / bot setup.
//!
//! Mirrors `d:\BANGBANG\server\bot_setup.py` (`default_setup`, `validate_setup`,
//! `load_setup`, `save_setup`) and the `/api/bots/get` + `/api/bots/save` HTTP contract
//! in `app.py`. The setup is stored in the SQLite `settings` table under the personal key
//! `profile:{id}:pk_bot_setup` (same naming as `storage.setting_key`).

use crate::db::DbStore;
use crate::lobby::MODE_MAPS;
use serde_json::{json, Value};

pub const SETTING: &str = "pk_bot_setup";
/// `PROFILE_ID` in `server/storage.py`: the shared sandbox profile uses the bare key.
pub const SANDBOX_PROFILE_ID: u64 = 30000791;
pub const TEST_DESERT_TANKS: [u32; 5] = [10000019, 10000003, 10000034, 10000042, 10000044];
const POLICIES: [&str; 2] = ["legacy", "elite_v1"];

pub fn setting_key(profile_id: u64) -> String {
    if profile_id == SANDBOX_PROFILE_ID {
        SETTING.to_string()
    } else {
        format!("profile:{}:{}", profile_id, SETTING)
    }
}

pub fn default_setup() -> Value {
    json!({
        "mode": "pk_robo",
        "allies": [5, 5, 5, 5],
        "enemies": [5, 5, 5, 5, 5],
        "quanvu_execute_hint": false,
        "bot_guild": false,
        "bot_crystals": false,
        "bot_military": false,
        "bot_ai": "legacy",
        "bot_ai_allies": "legacy",
        "bot_ai_enemies": "legacy"
    })
}

fn validate_policy(v: Option<&Value>, fallback: &str) -> Result<String, String> {
    let s = match v {
        None => fallback.to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(_) => return Err("AI bot phải là Bot gốc hoặc Bot V3.".into()),
    };
    if POLICIES.contains(&s.as_str()) {
        Ok(s)
    } else {
        Err("AI bot phải là Bot gốc hoặc Bot V3.".into())
    }
}

/// `validate_setup` from `bot_setup.py` (same rules and Vietnamese error texts).
pub fn validate_setup(value: &Value) -> Result<Value, String> {
    let mode = value
        .get("mode")
        .and_then(|m| m.as_str())
        .filter(|m| MODE_MAPS.iter().any(|(k, _)| k == m))
        .ok_or_else(|| {
            "Chọn Chiếm cờ Việt Dã/Cổ Mộ/Trung Tâm Vận Chuyển/Quân Khu Tử Thần/Vùng Cát Lún, PK Băng Thiên Tuyết Địa, PK Maya, PK Robo, PK Dắt bò, PK Vật Tổ hoặc phòng thử tank.".to_string()
        })?
        .to_string();
    let mut out = serde_json::Map::new();
    out.insert("mode".into(), json!(mode));
    for (key, max) in [("allies", 4usize), ("enemies", 5usize)] {
        let err = || "Mỗi bot cần cấp tank từ 1 đến 6; tối đa 5 xe mỗi phe.".to_string();
        let arr = value.get(key).and_then(|v| v.as_array()).ok_or_else(err)?;
        if arr.len() > max {
            return Err(err());
        }
        let mut levels = Vec::with_capacity(arr.len());
        for lv in arr {
            // Python requires `type(level) is int` (bools rejected).
            let n = lv.as_i64().filter(|_| !lv.is_boolean()).ok_or_else(err)?;
            if !(1..=6).contains(&n) {
                return Err(err());
            }
            levels.push(n);
        }
        out.insert(key.into(), json!(levels));
    }
    let hint = match value.get("quanvu_execute_hint") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("Gợi ý trảm Quan Vũ cần chọn bật hoặc tắt.".into()),
    };
    out.insert("quanvu_execute_hint".into(), json!(hint));
    let bot_ai = validate_policy(value.get("bot_ai"), "legacy")?;
    for side in ["allies", "enemies"] {
        let p = validate_policy(value.get(&format!("bot_ai_{}", side)), &bot_ai)?;
        out.insert(format!("bot_ai_{}", side), json!(p));
    }
    out.insert("bot_ai".into(), json!(bot_ai));
    for flag in ["bot_guild", "bot_crystals", "bot_military"] {
        let v = match value.get(flag) {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err("Trang bị bot cần chọn bật hoặc tắt.".into()),
        };
        out.insert(flag.into(), json!(v));
    }
    if mode == "test_desert" {
        out.insert("allies".into(), json!([]));
        out.insert("enemies".into(), json!([6, 6, 6, 6, 6]));
    }
    Ok(Value::Object(out))
}

pub fn load_setup(db: &DbStore, profile_id: u64) -> Value {
    db.get_setting(&setting_key(profile_id))
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| validate_setup(&v).ok())
        .unwrap_or_else(default_setup)
}

pub fn save_setup(db: &DbStore, profile_id: u64, value: &Value) -> Result<Value, String> {
    let v = validate_setup(value)?;
    db.set_setting(&setting_key(profile_id), &v.to_string())?;
    Ok(v)
}

/// Display names of the AI tank pool (`AI_TANKS.values()` in Python), returned as `tanks`.
pub fn ai_tank_names() -> Value {
    crate::fixtures::load_json("data/ai_tank_names.json")
        .filter(|v| v.is_array())
        .unwrap_or_else(|| json!([]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_matches_python_rules() {
        let ok =
            validate_setup(&json!({"mode": "pk_snow", "allies": [], "enemies": [1, 6]})).unwrap();
        assert_eq!(ok["mode"], "pk_snow");
        assert_eq!(ok["bot_ai_enemies"], "legacy");
        assert!(validate_setup(&json!({"mode": "nope", "allies": [], "enemies": []})).is_err());
        assert!(validate_setup(&json!({"mode": "pk_snow", "allies": [7], "enemies": []})).is_err());
        assert!(validate_setup(
            &json!({"mode": "pk_snow", "allies": [1, 1, 1, 1, 1], "enemies": []})
        )
        .is_err());
        assert!(
            validate_setup(&json!({"mode": "pk_snow", "allies": [true], "enemies": []})).is_err()
        );
        let t =
            validate_setup(&json!({"mode": "test_desert", "allies": [3], "enemies": []})).unwrap();
        assert_eq!(t["enemies"], json!([6, 6, 6, 6, 6]));
        assert_eq!(t["allies"], json!([]));
        assert_eq!(setting_key(5), "profile:5:pk_bot_setup");
        assert_eq!(setting_key(SANDBOX_PROFILE_ID), "pk_bot_setup");
    }
}
