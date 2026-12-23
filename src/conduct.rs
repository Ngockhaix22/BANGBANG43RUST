//! Fair-play penalties (not in the Python original): two AFK matches in a row ban the player from
//! matches with other people, longer each time. The match side is `engine::afk`; refusing ready
//! checks is handled by `ranked_queue`. Players see everything through the S60019 notice.

use crate::db::DbStore;
use crate::sixcube::{encode_sixcube_frame, BinWriter};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const S_CONDUCT: u16 = 60019;
const SETTING: &str = "conduct";
/// AFK matches in a row that lead to a ban.
const STREAK_LIMIT: u32 = 2;
const FIRST_BAN_MINUTES: i64 = 15;
const MAX_BAN_MINUTES: i64 = 24 * 60;
/// A day without a new ban brings the next one back to the first step.
const LEVEL_RESET_MS: i64 = 24 * 3_600_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Played until the end; breaks the streak.
    Clean,
    Afk,
    /// Walked out of a Ranked match.
    Left,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub streak: u32,
    /// Bans already served without a quiet day in between.
    pub level: u32,
    pub ban_until_ms: i64,
}

impl Record {
    /// Minutes of the ban this match leads to, if any.
    pub fn finish_match(&mut self, outcome: Outcome, now_ms: i64) -> Option<i64> {
        if outcome == Outcome::Clean {
            self.streak = 0;
            return None;
        }
        if now_ms - self.ban_until_ms >= LEVEL_RESET_MS {
            self.level = 0;
        }
        self.streak += 1;
        if self.streak < STREAK_LIMIT {
            return None;
        }
        let minutes = (FIRST_BAN_MINUTES << self.level.min(7)).min(MAX_BAN_MINUTES);
        self.level += 1;
        self.ban_until_ms = now_ms + minutes * 60_000;
        Some(minutes)
    }
}

pub fn load(conn: &Connection, profile_id: u64) -> Record {
    conn.query_row(
        "SELECT value FROM settings WHERE name=?1",
        params![crate::py_storage::setting_key(profile_id, SETTING)],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|s| serde_json::from_str(&s).ok())
    .unwrap_or_default()
}

fn save(conn: &Connection, profile_id: u64, record: &Record) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
        params![
            crate::py_storage::setting_key(profile_id, SETTING),
            serde_json::to_string(record).map_err(|e| e.to_string())?
        ],
    )
    .map(|_| ())
    .map_err(|e| format!("conduct write failed: {e}"))
}

pub fn ban_remaining_ms(db: &DbStore, profile_id: u64, now_ms: i64) -> i64 {
    db.with_conn(|c| Ok((load(c, profile_id).ban_until_ms - now_ms).max(0)))
        .unwrap_or(0)
}

/// Store the outcome of one match for each player and tell those who broke the rules.
pub fn report(db: &DbStore, results: &[(u64, Outcome)], now_ms: i64) {
    for &(pid, outcome) in results {
        let done = db.with_conn(|c| {
            let before = load(c, pid);
            let mut record = before.clone();
            let ban = record.finish_match(outcome, now_ms);
            if record != before {
                save(c, pid, &record)?;
            }
            Ok((ban, record))
        });
        match done {
            Ok(_) if outcome == Outcome::Clean => {}
            Ok((ban, record)) => push(pid, &match_notice(outcome, ban, &record)),
            Err(e) => eprintln!("[conduct] profile {pid}: {e}"),
        }
    }
}

fn match_notice(outcome: Outcome, ban: Option<i64>, record: &Record) -> Notice {
    let what = if outcome == Outcome::Left {
        "Bạn đã rời trận Xếp Hạng giữa chừng, tính như một trận treo máy."
    } else {
        "Bạn đã treo máy trong trận vừa rồi."
    };
    match ban {
        Some(minutes) => Notice {
            kind: "ban",
            title: "BẠN BỊ CẤM CHƠI".into(),
            message: format!(
                "{what} Đây là trận thứ {} liên tiếp nên bạn bị cấm chơi {}. Tái phạm sẽ bị cấm lâu hơn.",
                record.streak,
                duration_text(minutes * 60_000)
            ),
            remaining_ms: minutes * 60_000,
        },
        None => Notice {
            kind: "notice",
            title: "CẢNH BÁO TREO MÁY".into(),
            message: format!(
                "{what} Treo máy thêm 1 trận liên tiếp nữa, bạn sẽ bị cấm chơi ít nhất {FIRST_BAN_MINUTES} phút."
            ),
            remaining_ms: 0,
        },
    }
}

/// `kind`: `warn` / `marked` / `clear` drive the banner in battle, `notice` / `ban` open the dialog.
#[derive(Clone, Debug)]
pub struct Notice {
    pub kind: &'static str,
    pub title: String,
    pub message: String,
    pub remaining_ms: i64,
}

impl Notice {
    pub fn frame(&self) -> Vec<u8> {
        let mut w = BinWriter::new();
        w.string(
            &json!({"v": 1, "kind": self.kind, "title": self.title, "message": self.message,
                "remaining_ms": self.remaining_ms.max(0)})
            .to_string(),
        );
        encode_sixcube_frame(S_CONDUCT, &w.finish()).unwrap_or_default()
    }

    /// Shown when a banned player tries to get into a match.
    pub fn banned(remaining_ms: i64) -> Self {
        Self {
            kind: "ban",
            title: "BẠN ĐANG BỊ CẤM CHƠI".into(),
            // The dialog has its own running clock.
            message: "Bạn đã treo máy nhiều trận liên tiếp. Trong lúc chờ bạn vẫn chơi được phó bản.".into(),
            remaining_ms,
        }
    }
}

pub fn banned_text(name: Option<&str>, remaining_ms: i64) -> String {
    let left = duration_text(remaining_ms);
    match name {
        Some(name) => format!("{name} đang bị cấm chơi vì treo máy, còn {left}."),
        None => format!("Bạn bị cấm chơi vì treo máy nhiều trận liên tiếp. Còn {left}. Trong lúc chờ bạn vẫn chơi được phó bản."),
    }
}

pub fn push(profile_id: u64, notice: &Notice) {
    if let Some(gw) = crate::runtime::gateway() {
        gw.send_to_peer(
            profile_id,
            crate::gateway::PeerEvent::SendFrame(notice.frame()),
        );
    }
}

/// "1 giờ 30 phút", "14 phút 5 giây", "9 giây".
pub fn duration_text(ms: i64) -> String {
    let secs = ((ms + 999) / 1000).max(1);
    let parts = [(secs / 3600, "giờ"), (secs / 60 % 60, "phút"), (secs % 60, "giây")];
    parts
        .iter()
        .filter(|(n, _)| *n > 0)
        .take(2)
        .map(|(n, unit)| format!("{n} {unit}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    const MIN: i64 = 60_000;

    #[test]
    fn two_afk_matches_in_a_row_ban_15_minutes_then_longer() {
        let (mut r, mut now) = (Record::default(), 1_000_000_000_000);
        assert_eq!(r.finish_match(Outcome::Afk, now), None);
        assert_eq!(r.finish_match(Outcome::Clean, now), None);
        assert_eq!(r.finish_match(Outcome::Afk, now), None, "a clean match breaks the streak");
        for minutes in [15, 30, 60, 120, 240, 480, 960, 1440, 1440] {
            assert_eq!(r.finish_match(Outcome::Afk, now), Some(minutes));
            assert_eq!(r.ban_until_ms, now + minutes * MIN);
            now = r.ban_until_ms + MIN;
        }
        // A clean match needs two new AFK matches again, but the step is kept for a day.
        r = Record { level: 1, ban_until_ms: now, streak: 2 };
        r.finish_match(Outcome::Clean, now + MIN);
        assert_eq!(r.finish_match(Outcome::Left, now + MIN), None);
        assert_eq!(r.finish_match(Outcome::Afk, now + 2 * MIN), Some(30));
        now = r.ban_until_ms + LEVEL_RESET_MS;
        r.finish_match(Outcome::Clean, now);
        r.finish_match(Outcome::Afk, now);
        assert_eq!(r.finish_match(Outcome::Afk, now), Some(15));
    }

    #[test]
    fn records_survive_in_the_settings_table() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE settings (name TEXT PRIMARY KEY, value TEXT)")
            .unwrap();
        assert_eq!(load(&c, 7), Record::default());
        let r = Record { streak: 2, level: 1, ban_until_ms: 99 };
        save(&c, 7, &r).unwrap();
        assert_eq!(load(&c, 7), r);
        assert_eq!(load(&c, 8), Record::default());
    }

    #[test]
    fn durations_read_naturally() {
        assert_eq!(duration_text(90 * MIN), "1 giờ 30 phút");
        assert_eq!(duration_text(14 * MIN + 4_500), "14 phút 5 giây");
        assert_eq!(duration_text(15 * MIN), "15 phút");
        assert_eq!(duration_text(0), "1 giây");
    }
}
