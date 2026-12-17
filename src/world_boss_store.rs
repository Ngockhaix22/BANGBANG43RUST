//! Shared World Boss event ledger — 1:1 port of `d:\BANGBANG\server\world_boss_store.py`.
//!
//! HP uses integer thousandths (`MAX_HP * 1000 = 10_000_000_000`), matching combat quantization.
//! Each run submits cumulative damage so retries/reconnections cannot double-count a hit.

use crate::db::DbStore;
use crate::sixcube::{self, BinWriter};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAP: i64 = 40002;
pub const ACTIVITY: i32 = 8;
pub const MAX_HP: i64 = 10_000_000;
pub const DURATION_MS: i64 = 1_800_000;
pub const INTERMISSION_MS: i64 = 60_000;
pub const META_REQUEST: u16 = 60002;
pub const META_REPLY: u16 = 60003;
pub const META_VERSION: u8 = 1;

/// `pve_progress.REWARD_V3` — 8 items (7 distinct icons, `3700002` x2).
pub const REWARD_V3: &[u32] = &[
    3700002, 3700002, 3800001, 3800002, 4400001, 4400002, 3900002, 4000001,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundRow {
    pub id: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub hp: i64,
    pub closed_ms: Option<i64>,
    pub next_ms: Option<i64>,
    pub revision: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreRow {
    pub round_id: i64,
    pub profile_id: i64,
    pub uuid: String,
    pub name: String,
    pub damage: i64,
    pub attained: i64,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn ensure_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS world_boss_rounds (
            id INTEGER PRIMARY KEY,
            start_ms INTEGER NOT NULL,
            end_ms INTEGER NOT NULL,
            hp INTEGER NOT NULL,
            closed_ms INTEGER,
            next_ms INTEGER,
            revision INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS world_boss_runs (
            run TEXT PRIMARY KEY,
            round_id INTEGER NOT NULL,
            profile_id INTEGER NOT NULL,
            submitted INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS world_boss_scores (
            round_id INTEGER NOT NULL,
            profile_id INTEGER NOT NULL,
            uuid TEXT NOT NULL,
            name TEXT NOT NULL,
            damage INTEGER NOT NULL,
            attained INTEGER NOT NULL,
            PRIMARY KEY(round_id, profile_id)
        );
        CREATE TABLE IF NOT EXISTS world_boss_rewards (
            round_id INTEGER NOT NULL,
            profile_id INTEGER NOT NULL,
            delivered INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(round_id, profile_id)
        );",
    )
}

fn current(conn: &Connection) -> Result<Option<RoundRow>, rusqlite::Error> {
    conn.query_row(
        "SELECT id, start_ms, end_ms, hp, closed_ms, next_ms, revision
         FROM world_boss_rounds ORDER BY id DESC LIMIT 1",
        [],
        |r| {
            Ok(RoundRow {
                id: r.get(0)?,
                start_ms: r.get(1)?,
                end_ms: r.get(2)?,
                hp: r.get(3)?,
                closed_ms: r.get(4)?,
                next_ms: r.get(5)?,
                revision: r.get(6)?,
            })
        },
    )
    .optional()
}

fn close_round(conn: &Connection, row: RoundRow, now: i64) -> Result<RoundRow, rusqlite::Error> {
    if row.closed_ms.is_some() {
        return Ok(row);
    }
    let closed = now.min(row.end_ms);
    let next = closed + INTERMISSION_MS;
    conn.execute(
        "UPDATE world_boss_rounds SET closed_ms=?1, next_ms=?2 WHERE id=?3 AND closed_ms IS NULL",
        params![closed, next, row.id],
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO world_boss_rewards(round_id, profile_id)
         SELECT round_id, profile_id FROM world_boss_scores WHERE round_id=?1 AND damage>0",
        params![row.id],
    )?;
    Ok(RoundRow {
        closed_ms: Some(closed),
        next_ms: Some(next),
        ..row
    })
}

pub fn advance_in_tx(conn: &Connection, now: i64) -> Result<RoundRow, rusqlite::Error> {
    ensure_schema(conn)?;
    let mut row = current(conn)?;
    if let Some(r) = row.clone() {
        if r.closed_ms.is_none() && (r.hp <= 0 || now >= r.end_ms) {
            row = Some(close_round(conn, r, now)?);
        }
    }
    let need_new = match &row {
        None => true,
        Some(r) => r.closed_ms.is_some() && r.next_ms.is_some_and(|n| now >= n),
    };
    if need_new {
        conn.execute(
            "INSERT INTO world_boss_rounds(start_ms, end_ms, hp) VALUES(?1, ?2, ?3)",
            params![now, now + DURATION_MS, MAX_HP * 1000],
        )?;
        row = current(conn)?;
    }
    Ok(row.expect("world_boss_rounds row created"))
}

pub fn poll(db: &DbStore, now: Option<i64>) -> Result<RoundRow, String> {
    let now = now.unwrap_or_else(now_ms);
    db.with_conn(|conn| {
        (|| -> Result<RoundRow, rusqlite::Error> {
            ensure_schema(conn)?;
            let row = current(conn)?;
            let stale = match &row {
                None => true,
                Some(r) => {
                    (r.closed_ms.is_none() && (r.hp <= 0 || now >= r.end_ms))
                        || (r.closed_ms.is_some() && r.next_ms.is_some_and(|n| now >= n))
                }
            };
            if stale {
                let tx = conn.unchecked_transaction()?;
                let updated = advance_in_tx(&tx, now)?;
                tx.commit()?;
                Ok(updated)
            } else {
                Ok(row.unwrap())
            }
        })()
        .map_err(|e| e.to_string())
    })
}

pub fn ranking(db: &DbStore, round_id: i64) -> Result<Vec<ScoreRow>, String> {
    db.with_conn(|conn| {
        (|| -> Result<Vec<ScoreRow>, rusqlite::Error> {
            ensure_schema(conn)?;
            let mut stmt = conn.prepare(
                "SELECT round_id, profile_id, uuid, name, damage, attained
                 FROM world_boss_scores WHERE round_id=?1
                 ORDER BY damage DESC, attained ASC, profile_id ASC",
            )?;
            let rows = stmt.query_map(params![round_id], |r| {
                Ok(ScoreRow {
                    round_id: r.get(0)?,
                    profile_id: r.get(1)?,
                    uuid: r.get(2)?,
                    name: r.get(3)?,
                    damage: r.get(4)?,
                    attained: r.get(5)?,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })()
        .map_err(|e| e.to_string())
    })
}

pub fn validate_meta_request(payload: &[u8]) -> bool {
    payload == [META_VERSION]
}

fn encode_s1951_state(active: bool) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.i32(ACTIVITY).i32(if active { 2 } else { 3 }).u32(0);
    sixcube::encode_sixcube_frame(sixcube::S_WORLD_BOSS_STATE, &w.finish()).unwrap_or_default()
}

fn encode_s1952_rank(row: &RoundRow, board: &[ScoreRow], profile_id: u64) -> Vec<u8> {
    let mut own_rank: u32 = 0;
    let mut own_dmg: i32 = 0;
    for (idx, entry) in board.iter().enumerate() {
        if entry.profile_id == profile_id as i64 {
            own_rank = (idx + 1) as u32;
            own_dmg = (entry.damage / 1000).clamp(0, i32::MAX as i64) as i32;
            break;
        }
    }
    let active = row.closed_ms.is_none();
    let hp_disp = if active {
        ((row.hp + 999) / 1000).clamp(0, MAX_HP) as i32
    } else {
        0
    };
    let top_n = board.len().min(10);
    let mut w = BinWriter::new();
    w.i32(ACTIVITY)
        .i32(hp_disp)
        .i32(MAX_HP as i32)
        .i32(own_dmg)
        .u32(own_rank)
        .u32(0)
        .u16(top_n as u16);
    for entry in board.iter().take(top_n) {
        w.string(&entry.uuid)
            .string(&entry.name)
            .i32((entry.damage / 1000).clamp(0, i32::MAX as i64) as i32);
    }
    sixcube::encode_sixcube_frame(sixcube::S_WORLD_BOSS_RANK, &w.finish()).unwrap_or_default()
}

/// Exact port of `world_boss_store.packets(db, row, transition=...)`.
pub fn sync_packets(
    db: &DbStore,
    row: &RoundRow,
    profile_id: u64,
    transition: bool,
) -> Vec<Vec<u8>> {
    let board = ranking(db, row.id).unwrap_or_default();
    let active = row.closed_ms.is_none();
    let state_pkt = encode_s1951_state(active);
    let rank_pkt = encode_s1952_rank(row, &board, profile_id);
    let mut out = Vec::with_capacity(2);
    if transition && active {
        out.push(state_pkt.clone());
    }
    out.push(rank_pkt);
    if transition && !active {
        out.push(state_pkt);
    }
    out
}

/// Exact port of `world_boss_store.metadata(db, row, now)`.
pub fn metadata_packet(db: &DbStore, row: &RoundRow, profile_id: u64, now: Option<i64>) -> Vec<u8> {
    let now = now.unwrap_or_else(now_ms);
    let (receipt, pending): (Option<i64>, i64) = db
        .with_conn(|conn| {
            (|| -> Result<(Option<i64>, i64), rusqlite::Error> {
                ensure_schema(conn)?;
                let r: Option<i64> = conn
                    .query_row(
                        "SELECT delivered FROM world_boss_rewards WHERE round_id=?1 AND profile_id=?2",
                        params![row.id, profile_id as i64],
                        |q| q.get(0),
                    )
                    .optional()?;
                let p: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM world_boss_rewards WHERE profile_id=?1 AND delivered=0",
                    params![profile_id as i64],
                    |q| q.get(0),
                )?;
                Ok((r, p))
            })()
            .map_err(|e| e.to_string())
        })
        .unwrap_or((None, 0));

    let active = row.closed_ms.is_none();
    let status = match receipt {
        None => "none",
        Some(d) if d != 0 => "delivered",
        Some(_) => "pending",
    };
    let hp_disp = if active {
        ((row.hp + 999) / 1000).clamp(0, MAX_HP)
    } else {
        0
    };
    let payload_json = json!({
        "version": META_VERSION,
        "activity": ACTIVITY,
        "round_id": row.id,
        "state": if active { 2 } else { 3 },
        "server_now_ms": now,
        "starts_at_ms": row.start_ms,
        "ends_at_ms": row.end_ms,
        "reopens_at_ms": row.next_ms,
        "hp": hp_disp,
        "max_hp": MAX_HP,
        "revision": row.revision,
        "rewards": {
            "round_id": row.id,
            "status": status,
            "item_count": REWARD_V3.len(),
            "pending_rounds": pending,
        }
    });
    let raw = serde_json::to_vec(&payload_json).unwrap_or_default();
    let mut body = Vec::with_capacity(2 + raw.len());
    body.extend_from_slice(&(raw.len() as u16).to_le_bytes());
    body.extend_from_slice(&raw);
    sixcube::encode_sixcube_frame(META_REPLY, &body).unwrap_or_default()
}

/// Atomically submits cumulative damage (`total_milli`) for a World Boss battle run,
/// caps concurrent overkill against `row.hp`, updates leaderboard & revision, and returns the updated round.
pub fn checkpoint(
    db: &DbStore,
    round_id: i64,
    run_id: &str,
    profile_id: u64,
    char_uuid: &str,
    name: &str,
    total_milli: i64,
    now: Option<i64>,
) -> Result<RoundRow, String> {
    let now = now.unwrap_or_else(now_ms);
    db.with_conn(|conn| {
        (|| -> Result<RoundRow, rusqlite::Error> {
            ensure_schema(conn)?;
            let tx = conn.unchecked_transaction()?;
            let mut row = advance_in_tx(&tx, now)?;
            if row.id == round_id {
                let old: Option<(i64, i64, i64)> = tx
                    .query_row(
                        "SELECT round_id, profile_id, submitted FROM world_boss_runs WHERE run=?1",
                        params![run_id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .optional()?;
                let submitted = match old {
                    None => {
                        tx.execute(
                            "INSERT INTO world_boss_runs(run, round_id, profile_id) VALUES(?1, ?2, ?3)",
                            params![run_id, row.id, profile_id as i64],
                        )?;
                        0
                    }
                    Some((old_round, old_profile, sub)) => {
                        if old_round != row.id || old_profile != profile_id as i64 {
                            return Err(rusqlite::Error::InvalidQuery);
                        }
                        sub
                    }
                };
                let delta = (total_milli - submitted).max(0);
                if row.closed_ms.is_none() && delta > 0 {
                    let credit = delta.min(row.hp).max(0);
                    tx.execute(
                        "UPDATE world_boss_runs SET submitted=?1 WHERE run=?2",
                        params![total_milli.max(submitted), run_id],
                    )?;
                    if credit > 0 {
                        row.hp -= credit;
                        row.revision += 1;
                        tx.execute(
                            "UPDATE world_boss_rounds SET hp=?1, revision=?2 WHERE id=?3",
                            params![row.hp, row.revision, row.id],
                        )?;
                        tx.execute(
                            "INSERT INTO world_boss_scores(round_id, profile_id, uuid, name, damage, attained)
                             VALUES(?1, ?2, ?3, ?4, ?5, ?6)
                             ON CONFLICT(round_id, profile_id) DO UPDATE SET
                               damage = damage + excluded.damage,
                               attained = excluded.attained,
                               name = excluded.name,
                               uuid = excluded.uuid",
                            params![row.id, profile_id as i64, char_uuid, name, credit, row.revision],
                        )?;
                    }
                }
            }
            let final_row = advance_in_tx(&tx, now)?;
            tx.commit()?;
            Ok(final_row)
        })()
        .map_err(|e| e.to_string())
    })
}

/// Delivers all pending `world_boss_rewards` for `profile_id` into container 3 (materials)
/// and returns bag update (`S_CONTAINER 1100`) + tip (`S_TIP 1501`) frames.
pub fn deliver_rewards(db: &DbStore, profile_id: u64) -> Vec<Vec<u8>> {
    let delivered_count = db
        .with_conn(|conn| {
            (|| -> Result<usize, rusqlite::Error> {
                ensure_schema(conn)?;
                let tx = conn.unchecked_transaction()?;
                let _ = advance_in_tx(&tx, now_ms())?;
                let round_ids: Vec<i64> = {
                    let mut stmt = tx.prepare(
                        "SELECT round_id FROM world_boss_rewards
                         WHERE profile_id=?1 AND delivered=0 ORDER BY round_id",
                    )?;
                    let rows = stmt.query_map(params![profile_id as i64], |r| r.get(0))?;
                    let mut ids = Vec::new();
                    for r in rows {
                        ids.push(r?);
                    }
                    ids
                };
                if round_ids.is_empty() {
                    tx.commit()?;
                    return Ok(0usize);
                }
                let mut delivered = 0usize;
                for rid in &round_ids {
                    for &item_id in REWARD_V3 {
                        let _ = crate::progression::grant_item(&tx, profile_id, item_id as u64, 1);
                    }
                    tx.execute(
                        "UPDATE world_boss_rewards SET delivered=1 WHERE round_id=?1 AND profile_id=?2",
                        params![rid, profile_id as i64],
                    )?;
                    delivered += 1;
                }
                tx.commit()?;
                Ok(delivered)
            })()
            .map_err(|e| e.to_string())
        })
        .unwrap_or(0);

    if delivered_count == 0 {
        return vec![];
    }
    let mut out = Vec::new();
    let rows = db.load_bag_container(profile_id, 3);
    out.push(sixcube::encode_s1100_container_rows(3, &rows));
    let mut tw = BinWriter::new();
    tw.u32(0).i32(3997).u16(1).string(&format!(
        "Đã nhận {delivered_count} bộ nguyên liệu Boss Thế Giới vào túi."
    ));
    out.push(sixcube::encode_sixcube_frame(1501, &tw.finish()).unwrap_or_default());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_boss_store_round_checkpoint_ranking_and_meta() {
        let dir = std::env::temp_dir().join(format!("wb_store_test_{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let db_path = dir.join("wb.sqlite3");
        let db = DbStore::open(db_path.to_str().unwrap()).expect("open db");

        let t0 = 1_700_000_000_000_i64;
        let r1 = poll(&db, Some(t0)).expect("poll round 1");
        assert_eq!(r1.hp, MAX_HP * 1000);
        assert!(r1.closed_ms.is_none());

        // Submit 250_000 damage (250_000_000 milli)
        let r2 = checkpoint(
            &db,
            r1.id,
            "run-1",
            101,
            "uuid-101",
            "Khaidz",
            250_000_000,
            Some(t0 + 1000),
        )
        .expect("checkpoint 1");
        assert_eq!(r2.hp, MAX_HP * 1000 - 250_000_000);
        assert_eq!(r2.revision, 1);

        // Retrying the same cumulative total cannot double-count
        let r2b = checkpoint(
            &db,
            r1.id,
            "run-1",
            101,
            "uuid-101",
            "Khaidz",
            250_000_000,
            Some(t0 + 2000),
        )
        .expect("checkpoint retry");
        assert_eq!(r2b.hp, r2.hp);
        assert_eq!(r2b.revision, 1);

        // Verify ranking & packets & metadata JSON
        let pkts = sync_packets(&db, &r2b, 101, true);
        assert_eq!(pkts.len(), 2); // 1951 + 1952
        let meta = metadata_packet(&db, &r2b, 101, Some(t0 + 2000));
        // Strip 8-byte sixcube header + 2-byte u16 len -> JSON
        let json_str = std::str::from_utf8(&meta[10..]).expect("utf8 json");
        let v: serde_json::Value = serde_json::from_str(json_str).expect("valid json");
        assert_eq!(v["version"], 1);
        assert_eq!(v["activity"], 8);
        assert_eq!(v["state"], 2);
        assert_eq!(v["hp"], MAX_HP - 250_000);
        assert_eq!(v["max_hp"], MAX_HP);
        assert_eq!(v["rewards"]["item_count"], 8);

        // Kill boss to 0 HP -> deliver_rewards must emit valid S1100 + valid S1501 (u32 req, i32 err, u16 count, string)
        let r3 = checkpoint(
            &db,
            r1.id,
            "run-1",
            101,
            "uuid-101",
            "Khaidz",
            MAX_HP * 1000,
            Some(t0 + 3000),
        )
        .expect("checkpoint kill");
        assert_eq!(r3.hp, 0);
        assert!(r3.closed_ms.is_some());
        let reward_frames = deliver_rewards(&db, 101);
        assert_eq!(reward_frames.len(), 2, "must emit S1100 + S1501");
        let tip_frame = &reward_frames[1];
        let mut parser = sixcube::SixcubeParser::new();
        let parsed = parser.push(tip_frame).expect("valid sixcube frame");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].msg_id, 1501);
        let mut br = sixcube::BinReader::new(&parsed[0].payload);
        assert_eq!(br.u32().unwrap(), 0);
        assert_eq!(br.i32().unwrap(), 3997);
        assert_eq!(br.u16().unwrap(), 1);
        let tip_msg = br.string().unwrap();
        assert!(tip_msg.contains("Boss Thế Giới"));
        assert!(br.u8().is_err(), "S1501 must have zero trailing bytes");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
