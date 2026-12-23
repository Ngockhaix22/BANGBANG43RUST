//! Real PVP Rank V2 scoring, season management, and atomic SQLite WAL persistence.
//! Exact parity with `d:\BANGBANG\server\ranked_matches.py`.

use crate::db::DbStore;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const INITIAL_RATING: i32 = 1000;
pub const MAX_RATING: i32 = 32767;
pub const SEASON_SECS: i64 = 14 * 86400;
/// `datetime(2026, 10, 28, tzinfo=timezone(timedelta(hours=7))).timestamp()` (`ranked_matches.py:31`).
pub const SEASON_ANCHOR: i64 = 1_793_120_400;
pub const MIN_WIN_DELTA: i32 = 6;

pub fn season_number(now_s: i64) -> i64 {
    (1 + (now_s - SEASON_ANCHOR).div_euclid(SEASON_SECS)).max(1)
}
pub const MAX_LOSS_DELTA: i32 = -6;
pub const PVP_ELO_MAX_GAIN_BONUS: i32 = 4;
pub const PVP_ELO_MAX_GAIN_PENALTY: i32 = -3;
pub const PVP_ELO_MAX_LOSS_RELIEF: i32 = 3;
pub const PVP_ELO_MAX_LOSS_EXTRA: i32 = -4;

/// Initial ranked bot rating mirrors ranked_matches.bot_rating. Once an entry
/// exists, its earned rating is authoritative and is never rebased to the host.
pub fn bot_rating(rating: i32) -> i32 {
    let current = section_for_rating(rating);
    if current.section_type == 1 {
        return INITIAL_RATING;
    }
    let lower: Vec<_> = SECTIONS
        .iter()
        .filter(|s| s.section_type == current.section_type.saturating_sub(1))
        .collect();
    let own: Vec<_> = SECTIONS
        .iter()
        .filter(|s| s.section_type == current.section_type)
        .collect();
    let offset = current
        .id
        .saturating_sub(own.first().map_or(current.id, |s| s.id)) as usize;
    lower
        .get(offset.min(lower.len().saturating_sub(1)))
        .map_or(INITIAL_RATING, |s| s.threshold)
}

/// Return the rank rating attached to this owner's stable bot identity,
/// creating the Python-compatible initial entry if this is its first match.
pub fn ranked_bot_rating(db: &DbStore, owner_id: u64, bot_id: u64, host_rating: i32) -> i32 {
    let now = now_ms();
    let entry_key = format!("bot:{}:{}", owner_id, bot_id);
    db.with_conn_mut(|conn| {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let (season, _, _) = ensure_season_tx(&tx, now / 1000)?;
        let existing = tx
            .query_row(
                "SELECT rating FROM rank_entries WHERE season_id = ?1 AND entry_key = ?2",
                params![season, entry_key],
                |r| r.get::<_, i32>(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let rating = match existing {
            Some(rating) => rating,
            None => {
                let seeded = bot_rating(host_rating);
                tx.execute(
                    "INSERT OR IGNORE INTO rank_entries(season_id, entry_key, profile_id, owner_id, is_bot, object_id, rating, updated_ms, data) VALUES(?1, ?2, ?3, ?4, 1, ?5, ?6, ?7, '{}')",
                    params![season, entry_key, bot_id as i64, owner_id as i64, bot_id as i64, seeded, now],
                )
                .map_err(|e| e.to_string())?;
                tx.query_row(
                    "SELECT rating FROM rank_entries WHERE season_id = ?1 AND entry_key = ?2",
                    params![season, entry_key],
                    |r| r.get::<_, i32>(0),
                )
                .map_err(|e| e.to_string())?
            }
        };
        tx.commit().map_err(|e| e.to_string())?;
        Ok(rating)
    })
    .unwrap_or_else(|_| bot_rating(host_rating))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RankOutcome {
    Win,
    Loss,
    Draw,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RankSection {
    pub id: u8,
    pub threshold: i32,
    #[serde(rename = "type")]
    pub section_type: u8,
    pub name: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RankTier {
    pub key: &'static str,
    pub min_rating: i32,
    pub max_rating: i32,
    pub section_type: u8,
    pub label: &'static str,
    pub win: i32,
    pub loss: i32,
    pub forfeit_extra: i32,
    pub streak_bonus: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedMatchResult {
    pub season_id: i64,
    pub old_rating: i32,
    pub new_rating: i32,
    pub delta: i32,
    pub win_streak: u32,
    pub played: i64,
    pub wins: i64,
    pub losses: i64,
    pub draws: i64,
    pub section_name: String,
    pub tier_label: String,
}

pub const SECTIONS: &[RankSection] = &[
    RankSection {
        id: 1,
        threshold: 1000,
        section_type: 1,
        name: "Đồng I",
    },
    RankSection {
        id: 2,
        threshold: 1050,
        section_type: 1,
        name: "Đồng II",
    },
    RankSection {
        id: 3,
        threshold: 1100,
        section_type: 1,
        name: "Đồng III",
    },
    RankSection {
        id: 4,
        threshold: 1150,
        section_type: 2,
        name: "Bạc I",
    },
    RankSection {
        id: 5,
        threshold: 1200,
        section_type: 2,
        name: "Bạc II",
    },
    RankSection {
        id: 6,
        threshold: 1250,
        section_type: 2,
        name: "Bạc III",
    },
    RankSection {
        id: 7,
        threshold: 1300,
        section_type: 3,
        name: "Vàng I",
    },
    RankSection {
        id: 8,
        threshold: 1350,
        section_type: 3,
        name: "Vàng II",
    },
    RankSection {
        id: 9,
        threshold: 1400,
        section_type: 3,
        name: "Vàng III",
    },
    RankSection {
        id: 10,
        threshold: 1450,
        section_type: 4,
        name: "Bạch Kim I",
    },
    RankSection {
        id: 11,
        threshold: 1500,
        section_type: 4,
        name: "Bạch Kim II",
    },
    RankSection {
        id: 12,
        threshold: 1550,
        section_type: 4,
        name: "Bạch Kim III",
    },
    RankSection {
        id: 13,
        threshold: 1600,
        section_type: 5,
        name: "Kim Cương I",
    },
    RankSection {
        id: 14,
        threshold: 1650,
        section_type: 5,
        name: "Kim Cương II",
    },
    RankSection {
        id: 15,
        threshold: 1700,
        section_type: 5,
        name: "Kim Cương III",
    },
    RankSection {
        id: 16,
        threshold: 1750,
        section_type: 5,
        name: "Kim Cương IV",
    },
    RankSection {
        id: 17,
        threshold: 1800,
        section_type: 6,
        name: "Chỉ Huy",
    },
];

pub const TIERS: &[RankTier] = &[
    RankTier {
        key: "bronze",
        min_rating: 1000,
        max_rating: 1149,
        section_type: 1,
        label: "Đồng (I–III)",
        win: 30,
        loss: -10,
        forfeit_extra: -5,
        streak_bonus: true,
    },
    RankTier {
        key: "silver",
        min_rating: 1150,
        max_rating: 1299,
        section_type: 2,
        label: "Bạc (I–III)",
        win: 26,
        loss: -14,
        forfeit_extra: -5,
        streak_bonus: true,
    },
    RankTier {
        key: "gold",
        min_rating: 1300,
        max_rating: 1449,
        section_type: 3,
        label: "Vàng (I–III)",
        win: 22,
        loss: -17,
        forfeit_extra: -5,
        streak_bonus: true,
    },
    RankTier {
        key: "platinum",
        min_rating: 1450,
        max_rating: 1599,
        section_type: 4,
        label: "Bạch Kim (I–III)",
        win: 19,
        loss: -18,
        forfeit_extra: -6,
        streak_bonus: false,
    },
    RankTier {
        key: "diamond",
        min_rating: 1600,
        max_rating: 1799,
        section_type: 5,
        label: "Kim Cương (I–IV)",
        win: 16,
        loss: -19,
        forfeit_extra: -6,
        streak_bonus: false,
    },
    RankTier {
        key: "commander",
        min_rating: 1800,
        max_rating: 2199,
        section_type: 6,
        label: "Chỉ Huy (1800+)",
        win: 13,
        loss: -20,
        forfeit_extra: -8,
        streak_bonus: false,
    },
    RankTier {
        key: "grand_commander",
        min_rating: 2200,
        max_rating: MAX_RATING,
        section_type: 6,
        label: "Đại Chỉ Huy (2200+)",
        win: 10,
        loss: -22,
        forfeit_extra: -10,
        streak_bonus: false,
    },
];

pub fn section_for_rating(rating: i32) -> RankSection {
    let r = rating.max(INITIAL_RATING);
    SECTIONS
        .iter()
        .rev()
        .find(|s| r >= s.threshold)
        .copied()
        .unwrap_or(SECTIONS[0])
}

pub fn tier_for_rating(rating: i32) -> RankTier {
    let r = rating.max(INITIAL_RATING);
    TIERS
        .iter()
        .rev()
        .find(|t| r >= t.min_rating)
        .copied()
        .unwrap_or(TIERS[0])
}

/// Exact V2 ELO rating delta matching `ranked_matches.py::calculate_rating_delta`.
pub fn calculate_rating_delta(
    rating: i32,
    outcome: RankOutcome,
    forfeit: bool,
    win_streak: u32,
    enemy_ratings: Option<&[i32]>,
) -> i32 {
    if outcome == RankOutcome::Draw {
        return 0;
    }
    let r = rating.max(INITIAL_RATING);
    let tier = tier_for_rating(r);
    let avg_enemy = enemy_ratings.and_then(|vals| {
        if vals.is_empty() {
            None
        } else {
            let sum: f64 = vals.iter().map(|&v| v.max(INITIAL_RATING) as f64).sum();
            Some(sum / (vals.len() as f64))
        }
    });

    match outcome {
        RankOutcome::Win => {
            let mut delta = tier.win;
            if tier.streak_bonus {
                if win_streak >= 5 {
                    delta += 6;
                } else if win_streak >= 3 {
                    delta += 4;
                }
            }
            if let Some(avg) = avg_enemy {
                let adj = crate::engine::geometry::pyround((avg - (r as f64)) / 100.0) as i32;
                delta += adj.clamp(PVP_ELO_MAX_GAIN_PENALTY, PVP_ELO_MAX_GAIN_BONUS);
            }
            delta.max(MIN_WIN_DELTA)
        }
        RankOutcome::Loss => {
            let mut delta = tier.loss;
            if let Some(avg) = avg_enemy {
                let adj = crate::engine::geometry::pyround((avg - (r as f64)) / 100.0) as i32;
                delta += adj.clamp(PVP_ELO_MAX_LOSS_EXTRA, PVP_ELO_MAX_LOSS_RELIEF);
            }
            delta = delta.min(MAX_LOSS_DELTA);
            if forfeit {
                delta += tier.forfeit_extra;
            }
            delta
        }
        RankOutcome::Draw => 0,
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn ensure_season_tx(tx: &rusqlite::Transaction<'_>, now_s: i64) -> Result<(i64, i64, i64), String> {
    let last: i64 = tx
        .query_row("SELECT COALESCE(MAX(id), 1) FROM rank_seasons", [], |r| {
            r.get(0)
        })
        .unwrap_or(1);
    let current = last.max(season_number(now_s));
    for ident in (current - 1).max(1)..=current {
        let starts = SEASON_ANCHOR + (ident - 1) * SEASON_SECS;
        tx.execute(
            "INSERT OR IGNORE INTO rank_seasons(id, starts_at, ends_at) VALUES(?1, ?2, ?3)",
            params![ident, starts, starts + SEASON_SECS],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.execute(
        "DELETE FROM rank_seasons WHERE id < ?1",
        params![current - 1],
    )
    .map_err(|e| e.to_string())?;
    let starts = SEASON_ANCHOR + (current - 1) * SEASON_SECS;
    Ok((current, starts, starts + SEASON_SECS))
}

/// Atomically settles a PVP ranked match in SQLite WAL (`rank_entries` + `worlds.state.elo`).
pub fn record_ranked_match(
    db: &DbStore,
    profile_id: u64,
    outcome: RankOutcome,
    forfeit: bool,
    enemy_ratings: Option<&[i32]>,
) -> Result<RankedMatchResult, String> {
    let now_s = now_secs();
    let ms = now_ms();
    let entry_key = format!("player:{}", profile_id);

    db.with_conn_mut(|conn| {
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let (season_id, _, _) = ensure_season_tx(&tx, now_s)?;

        let existing: Option<(i64, i64, i64, i64, i64, String)> = tx
            .query_row(
                "SELECT rating, played, wins, losses, draws, data
                 FROM rank_entries WHERE season_id = ?1 AND entry_key = ?2",
                params![season_id, entry_key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let (old_rating, played, wins, losses, draws, mut data_val) = match existing {
            Some((r, p, w, l, d, ds)) => (
                r as i32,
                p,
                w,
                l,
                d,
                serde_json::from_str::<serde_json::Value>(&ds)
                    .unwrap_or_else(|_| serde_json::json!({})),
            ),
            None => (INITIAL_RATING, 0, 0, 0, 0, serde_json::json!({})),
        };

        let prev_streak = data_val
            .get("win_streak")
            .and_then(|x| x.as_u64())
            .unwrap_or(0) as u32;
        let next_streak = match outcome {
            RankOutcome::Win => prev_streak.saturating_add(1),
            RankOutcome::Loss => 0,
            RankOutcome::Draw => prev_streak,
        };

        let delta = calculate_rating_delta(old_rating, outcome, forfeit, next_streak, enemy_ratings);
        let new_rating = (old_rating + delta).clamp(INITIAL_RATING, MAX_RATING);
        let new_played = played + 1;
        let new_wins = wins + i64::from(outcome == RankOutcome::Win);
        let new_losses = losses + i64::from(outcome == RankOutcome::Loss);
        let new_draws = draws + i64::from(outcome == RankOutcome::Draw);

        if let Some(obj) = data_val.as_object_mut() {
            obj.insert("win_streak".to_string(), serde_json::json!(next_streak));
            let outcome_str = match outcome {
                RankOutcome::Win => "win",
                RankOutcome::Loss => "loss",
                RankOutcome::Draw => "draw",
            };
            let sec_now = section_for_rating(new_rating);
            let tier_now = tier_for_rating(new_rating);
            obj.insert(
                "last_match".to_string(),
                serde_json::json!({
                    "old_rating": old_rating,
                    "new_rating": new_rating,
                    "delta": delta,
                    "outcome": outcome_str,
                    "forfeit": forfeit,
                    "win_streak": next_streak,
                    "section_name": sec_now.name,
                    "tier_label": tier_now.label,
                    "ts": ms
                }),
            );
        }

        tx.execute(
            "INSERT INTO rank_entries(season_id, entry_key, profile_id, owner_id, is_bot, object_id, rating, played, wins, losses, draws, updated_ms, data)
             VALUES(?1, ?2, ?3, ?3, 0, 0, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(season_id, entry_key) DO UPDATE SET
               rating = excluded.rating,
               played = excluded.played,
               wins = excluded.wins,
               losses = excluded.losses,
               draws = excluded.draws,
               updated_ms = excluded.updated_ms,
               data = excluded.data",
            params![
                season_id,
                entry_key,
                profile_id as i64,
                new_rating as i64,
                new_played,
                new_wins,
                new_losses,
                new_draws,
                ms,
                data_val.to_string(),
            ],
        )
        .map_err(|e| format!("upsert rank_entries failed: {}", e))?;

        // Keep worlds.state.elo synchronized
        let sec = section_for_rating(new_rating);
        if let Ok(Some(st_str)) = tx
            .query_row(
                "SELECT state FROM worlds WHERE profile_id = ?1",
                params![profile_id as i64],
                |r| r.get::<_, String>(0),
            )
            .optional()
        {
            if let Ok(mut st) = serde_json::from_str::<serde_json::Value>(&st_str) {
                if let Some(obj) = st.as_object_mut() {
                    obj.insert("elo".to_string(), serde_json::json!(new_rating));
                    obj.insert("elo_section".to_string(), serde_json::json!(sec.id));
                }
                let _ = tx.execute(
                    "UPDATE worlds SET state = ?1, updated_ms = ?2 WHERE profile_id = ?3",
                    params![st.to_string(), ms, profile_id as i64],
                );
            }
        }

        tx.commit().map_err(|e| e.to_string())?;
        let tier = tier_for_rating(new_rating);
        Ok(RankedMatchResult {
            season_id,
            old_rating,
            new_rating,
            delta,
            win_streak: next_streak,
            played: new_played,
            wins: new_wins,
            losses: new_losses,
            draws: new_draws,
            section_name: sec.name.to_string(),
            tier_label: tier.label.to_string(),
        })
    })
}

/// Real DB-backed `/crankstatus.php` payload for `m813_ranked.js`.
/// Rank section type (1 Đồng .. 6 Chỉ Huy) a player holds, whatever the season: a new season keeps
/// the last rank until the first ranked match in it. Never played = Đồng, like the rank screen.
pub fn section_type_of(conn: &rusqlite::Connection, profile_id: u64) -> u8 {
    conn.query_row(
        "SELECT rating FROM rank_entries
         WHERE entry_key = ?1 AND played > 0 ORDER BY season_id DESC LIMIT 1",
        params![format!("player:{}", profile_id)],
        |r| r.get::<_, i64>(0),
    )
    .map_or(1, |rating| section_for_rating(rating as i32).section_type)
}

pub fn status_json(db: &DbStore, profile_id: u64) -> serde_json::Value {
    let now_s = now_secs();
    let entry_key = format!("player:{}", profile_id);

    let (season_id, starts_at, ends_at, rating, played, wins, losses, draws, win_streak, rank, last_match) = db
        .with_conn(|conn| {
            let (sid, st, en) = conn
                .query_row(
                    "SELECT id, starts_at, ends_at FROM rank_seasons ORDER BY id DESC LIMIT 1",
                    [],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
                )
                .unwrap_or((1, now_s - 86400, now_s + SEASON_SECS - 86400));

            let row: Option<(i64, i64, i64, i64, i64, String)> = conn
                .query_row(
                    "SELECT rating, played, wins, losses, draws, data
                     FROM rank_entries WHERE season_id = ?1 AND entry_key = ?2",
                    params![sid, entry_key],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .optional()
                .unwrap_or(None);

            let (rat, pl, w, l, d, ws, lm) = match row {
                Some((r, p, w, l, d, ds)) => {
                    let v: serde_json::Value =
                        serde_json::from_str(&ds).unwrap_or_else(|_| serde_json::json!({}));
                    let streak = v.get("win_streak").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                    let last_m = v.get("last_match").cloned().unwrap_or(serde_json::Value::Null);
                    (r as i32, p, w, l, d, streak, last_m)
                }
                None => (INITIAL_RATING, 0, 0, 0, 0, 0, serde_json::Value::Null),
            };

            let higher: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM rank_entries r
                     INNER JOIN characters c ON c.profile_id = r.profile_id
                     WHERE r.season_id = ?1 AND r.is_bot = 0 AND r.rating > ?2",
                    params![sid, rat as i64],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            Ok((sid, st, en, rat, pl, w, l, d, ws, higher + 1, lm))
        })
        .unwrap_or((1, now_s - 86400, now_s + SEASON_SECS, INITIAL_RATING, 0, 0, 0, 0, 0, 1, serde_json::Value::Null));

    let sec = section_for_rating(rating);
    let tier = tier_for_rating(rating);

    serde_json::json!({
        "season": { "id": season_id, "starts_at": starts_at, "ends_at": ends_at },
        "server_time": now_s,
        "rating": rating,
        "section": sec,
        "rank": rank,
        "challenger": rating >= 1800 && rank <= 10,
        "played": played,
        "wins": wins,
        "losses": losses,
        "draws": draws,
        "win_streak": win_streak,
        "current_tier": tier,
        "last_match": last_match,
        "history": [],
        "rules": {
            "version": 2,
            "win": tier.win,
            "loss": tier.loss,
            "forfeit_extra": tier.forfeit_extra,
            "draw": 0,
            "initial": INITIAL_RATING,
            "days": 14,
            "keep_seasons": 2,
            "history_limit": 20,
            "tiers": TIERS,
            "streak_bonuses": [
                { "min_streak": 5, "bonus": 6 },
                { "min_streak": 3, "bonus": 4 }
            ],
            "pvp_elo_range": [PVP_ELO_MAX_GAIN_PENALTY, PVP_ELO_MAX_GAIN_BONUS],
            "bot_initial_tier_offset": -1,
            "bot_persistent": true,
            "bot_rating_by_match_result": true
        }
    })
}

fn resolve_season_id(conn: &rusqlite::Connection, season_arg: &str) -> i64 {
    let now_s = now_secs();
    let offset = if season_arg == "previous" { 1 } else { 0 };
    conn.query_row(
        "SELECT id FROM rank_seasons ORDER BY id DESC LIMIT 1 OFFSET ?1",
        params![offset],
        |r| r.get::<_, i64>(0),
    )
    .ok()
    .unwrap_or_else(|| {
        if offset == 0 {
            let _ = conn.execute(
                "INSERT INTO rank_seasons(starts_at, ends_at) VALUES(?1, ?2)",
                params![now_s, now_s + SEASON_SECS],
            );
            conn.query_row(
                "SELECT id FROM rank_seasons ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap_or(1)
        } else {
            0
        }
    })
}

fn resolve_season_id_readonly(conn: &rusqlite::Connection, season_arg: &str) -> i64 {
    let offset = if season_arg == "previous" { 1 } else { 0 };
    conn.query_row(
        "SELECT id FROM rank_seasons ORDER BY id DESC LIMIT 1 OFFSET ?1",
        params![offset],
        |r| r.get::<_, i64>(0),
    )
    .ok()
    .unwrap_or(0)
}

fn collect_ranked_rows(
    db: &DbStore,
    season_arg: &str,
) -> (i64, std::sync::Arc<Vec<serde_json::Value>>) {
    if let Some(cached) = db.cached_ranked_board(season_arg) {
        return cached;
    }
    let _refresh_guard = db
        .ranked_board_refresh_lock()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(cached) = db.cached_ranked_board(season_arg) {
        return cached;
    }
    let hero_map = db.list_all_public_hero_map_arc();
    let season_key = season_arg.to_string();
    let res = db
        .with_read_conn(|conn| {
            let mut season_id = resolve_season_id_readonly(conn, &season_key);
            if season_id <= 0 {
                if season_key == "previous" {
                    return Ok((0, Vec::new()));
                }
                // Only fall back to writable connection once when no season row exists yet.
                season_id = db
                    .with_conn(|wconn| Ok(resolve_season_id(wconn, &season_key)))
                    .unwrap_or(1);
                if season_id <= 0 {
                    return Ok((0, Vec::new()));
                }
            }
            let mut entries: Vec<(u64, String, i32, bool, i64, i64)> = Vec::new();
            if let Ok(mut stmt) = conn.prepare(
                "SELECT COALESCE(profile_id, 0), entry_key, rating, is_bot, wins, played
                 FROM rank_entries
                 WHERE season_id = ?1 AND is_bot = 0
                 ORDER BY rating DESC, wins DESC, played DESC, entry_key ASC",
            ) {
                if let Ok(rows) = stmt.query_map(params![season_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)? as u64,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)? as i32,
                        r.get::<_, i64>(3)? != 0,
                        r.get::<_, i64>(4)?,
                        r.get::<_, i64>(5)?,
                    ))
                }) {
                    for row in rows.flatten() {
                        entries.push(row);
                    }
                }
            }
            // Ensure existing human accounts appear on current season board with their initial 1000 rating
            // so the Ranked leaderboard is always populated and shows real players immediately.
            if season_key != "previous" {
                let seen_pids: std::collections::HashSet<u64> = entries
                    .iter()
                    .filter(|(_, _, _, is_bot, _, _)| !*is_bot)
                    .map(|(pid, _, _, _, _, _)| *pid)
                    .collect();
                for &oid in hero_map.keys() {
                    if !seen_pids.contains(&oid) {
                        entries.push((oid, format!("player:{}", oid), INITIAL_RATING, false, 0, 0));
                    }
                }
                entries.sort_by(|a, b| {
                    b.2.cmp(&a.2)
                        .then_with(|| b.4.cmp(&a.4))
                        .then_with(|| a.3.cmp(&b.3))
                        .then_with(|| a.0.cmp(&b.0))
                });
            }

            let mut out = Vec::with_capacity(entries.len());
            for (pid, _entry_key, rating, is_bot, wins, played) in entries.into_iter() {
                if is_bot {
                    continue;
                }
                // Only show real human characters on the Ranked leaderboard (exclude all bot/orphan rows).
                let Some(base) = hero_map.get(&pid) else {
                    continue;
                };
                let sec = section_for_rating(rating);
                let rank_no = out.len() + 1;
                let mut row = base.clone();
                if let Some(obj) = row.as_object_mut() {
                    obj.insert("char_rank".into(), serde_json::json!(rank_no));
                    obj.insert("char_point".into(), serde_json::json!(rating));
                    obj.insert("rank_name".into(), serde_json::json!(sec.name));
                    obj.insert("rank_type".into(), serde_json::json!(sec.section_type));
                    obj.insert("wins".into(), serde_json::json!(wins));
                    obj.insert("played".into(), serde_json::json!(played));
                    obj.insert("is_bot".into(), serde_json::json!(false));
                }
                out.push(row);
            }
            Ok((season_id, out))
        })
        .unwrap_or((1, Vec::new()));
    let rows_arc = std::sync::Arc::new(res.1);
    db.store_ranked_board(season_arg, res.0, std::sync::Arc::clone(&rows_arc));
    (res.0, rows_arc)
}

/// Real DB-backed Ranked Leaderboard (`crankquery.php?rt=4&season=current|previous`).
pub fn leaderboard_json(
    db: &DbStore,
    season_arg: &str,
    page: usize,
    size: usize,
) -> serde_json::Value {
    let (season_id, all) = collect_ranked_rows(db, season_arg);
    let start = (page * size).min(all.len());
    let end = (start + size).min(all.len());
    serde_json::json!({
        "season_id": season_id,
        "amount": all.len(),
        "rank": &all[start..end],
    })
}

/// Real DB-backed Own Ranked Placement (`ccharrankquery.php?rt=4&season=...`).
pub fn own_rank_json(
    db: &DbStore,
    season_arg: &str,
    char_q: &str,
    authed_pid: Option<u64>,
) -> serde_json::Value {
    let (season_id, all) = collect_ranked_rows(db, season_arg);
    let target_pid = authed_pid
        .or_else(|| char_q.parse::<u64>().ok())
        .or_else(|| {
            db.load_profile_by_username(char_q)
                .ok()
                .flatten()
                .map(|p| p.profile_id)
        });
    let rank = all
        .iter()
        .position(|r| {
            let oid = r.get("char_oid").and_then(|x| x.as_u64());
            let name = r.get("char_name").and_then(|x| x.as_str());
            let uuid = r.get("char_uuid").and_then(|x| x.as_str());
            (target_pid.is_some() && oid == target_pid)
                || (!char_q.is_empty() && (name == Some(char_q) || uuid == Some(char_q)))
        })
        .map(|i| i + 1)
        .unwrap_or(0);
    serde_json::json!({
        "season_id": season_id,
        "today_rank": rank,
        "yestoday_rank": 0,
        "total_rank": rank,
    })
}

pub const ADMIN_RANKED_REWARDS_SETTING: &str = "admin_ranked_rewards_v1";

pub fn default_season_rewards() -> serde_json::Value {
    serde_json::json!([
        { "id": "bronze", "tierName": "Đồng (I–III)", "minRating": 1000, "cash": 200, "gift": 500, "silver": 50000, "itemId": 3000006, "itemQty": 10, "title": "Chiến Binh Đồng" },
        { "id": "silver", "tierName": "Bạc (I–III)", "minRating": 1150, "cash": 500, "gift": 1000, "silver": 100000, "itemId": 3000006, "itemQty": 20, "title": "Chiến Binh Bạc" },
        { "id": "gold", "tierName": "Vàng (I–III)", "minRating": 1300, "cash": 1000, "gift": 2000, "silver": 200000, "itemId": 3000151, "itemQty": 5, "title": "Chiến Binh Vàng" },
        { "id": "platinum", "tierName": "Bạch Kim (I–III)", "minRating": 1450, "cash": 2000, "gift": 4000, "silver": 350000, "itemId": 3000151, "itemQty": 10, "title": "Chiến Binh Bạch Kim" },
        { "id": "diamond", "tierName": "Kim Cương (I–IV)", "minRating": 1600, "cash": 3500, "gift": 7000, "silver": 500000, "itemId": 3000151, "itemQty": 15, "title": "Chiến Binh Kim Cương" },
        { "id": "commander", "tierName": "Chỉ Huy (1800+)", "minRating": 1800, "cash": 6000, "gift": 12000, "silver": 800000, "itemId": 3000952, "itemQty": 5, "title": "Chỉ Huy Tinh Anh" },
        { "id": "grand_commander", "tierName": "Đại Chỉ Huy (Top / 2200+)", "minRating": 2200, "cash": 12000, "gift": 25000, "silver": 1500000, "itemId": 3000952, "itemQty": 10, "title": "Đại Chỉ Huy Truyền Thuyết" }
    ])
}

pub fn load_season_rewards(db: &DbStore) -> serde_json::Value {
    if let Ok(Some(raw)) = db.get_setting(ADMIN_RANKED_REWARDS_SETTING) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if v.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
                return v;
            }
        }
    }
    default_season_rewards()
}

pub fn save_season_rewards(
    db: &DbStore,
    rewards: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let arr = rewards
        .as_array()
        .ok_or_else(|| "Danh sách phần thưởng xếp hạng không hợp lệ.".to_string())?;
    let mut cleaned = Vec::with_capacity(arr.len());
    for (idx, row) in arr.iter().enumerate() {
        let id = row
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("tier_{}", idx + 1));
        let tier_name = row
            .get("tierName")
            .and_then(|v| v.as_str())
            .unwrap_or("Hạng mới")
            .trim()
            .to_string();
        let num = |k: &str| {
            row.get(k)
                .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
                .unwrap_or(0)
                .max(0)
        };
        let qty_min = {
            let m = num("itemQtyMin");
            if m > 0 {
                m
            } else {
                num("itemQty")
            }
        };
        let qty_max = num("itemQtyMax").max(qty_min);
        cleaned.push(serde_json::json!({
            "id": id,
            "tierName": tier_name,
            "minRating": num("minRating"),
            "cash": num("cash"),
            "gift": num("gift"),
            "silver": num("silver"),
            "itemId": num("itemId"),
            "itemQty": qty_min,
            "itemQtyMin": qty_min,
            "itemQtyMax": qty_max,
            "title": row.get("title").and_then(|v| v.as_str()).unwrap_or("").trim(),
        }));
    }
    let val = serde_json::Value::Array(cleaned);
    db.set_setting(ADMIN_RANKED_REWARDS_SETTING, &val.to_string())
        .map_err(|e| e.to_string())?;
    Ok(val)
}

pub fn reset_season_rewards(db: &DbStore) -> serde_json::Value {
    let _ = db.set_setting(ADMIN_RANKED_REWARDS_SETTING, "");
    default_season_rewards()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranked_v2_elo_scoring_streak_forfeit_and_db_persistence() {
        // Bronze win (+30), 3-win streak (+4 => +34), 5-win streak (+6 => +36)
        assert_eq!(
            calculate_rating_delta(1000, RankOutcome::Win, false, 1, None),
            30
        );
        assert_eq!(
            calculate_rating_delta(1000, RankOutcome::Win, false, 3, None),
            34
        );
        assert_eq!(
            calculate_rating_delta(1000, RankOutcome::Win, false, 5, None),
            36
        );
        // Platinum disables win streak bonus (+19 flat)
        assert_eq!(
            calculate_rating_delta(1500, RankOutcome::Win, false, 5, None),
            19
        );
        // Diamond forfeit loss (-19 + -6 = -25)
        assert_eq!(
            calculate_rating_delta(1650, RankOutcome::Loss, true, 0, None),
            -25
        );
        // Draw = 0
        assert_eq!(
            calculate_rating_delta(1300, RankOutcome::Draw, false, 0, None),
            0
        );

        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_ranked_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("rank_player", "secret123").expect("register");

        let r1 = record_ranked_match(&db, sess.profile_id, RankOutcome::Win, false, Some(&[1200]))
            .expect("win 1");
        assert_eq!(r1.old_rating, 1000);
        assert_eq!(r1.delta, 32); // +30 base +2 vs 1200 enemy
        // Loading-screen frame: the section type, Đồng until a ranked match is played.
        let frame = |id: u64| db.with_conn(|c| Ok(section_type_of(c, id))).unwrap();
        assert_eq!((frame(sess.profile_id), frame(sess.profile_id + 1)), (1, 1));
        for (rating, section) in [(1150, 2), (1300, 3), (1450, 4), (1600, 5), (1800, 6), (2500, 6)] {
            db.with_conn(|c| {
                c.execute("UPDATE rank_entries SET rating = ?1", [rating]).map_err(|e| e.to_string())
            })
            .unwrap();
            assert_eq!(frame(sess.profile_id), section, "{rating}");
        }
        // A new season without a match in it keeps the last rank; the first match there replaces it.
        db.with_conn(|c| {
            c.execute("INSERT INTO rank_seasons SELECT MAX(id) + 1, 0, 0 FROM rank_seasons", [])
                .map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(frame(sess.profile_id), 6);
        db.with_conn(|c| {
            c.execute(
                "INSERT INTO rank_entries SELECT season_id + 1, entry_key, profile_id, owner_id, is_bot,
                 object_id, 1160, 1, 1, 0, 0, updated_ms, data FROM rank_entries",
                [],
            )
            .map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(frame(sess.profile_id), 2);
        db.with_conn(|c| {
            c.execute_batch(
                "DELETE FROM rank_entries WHERE season_id = (SELECT MAX(id) FROM rank_seasons);
                 DELETE FROM rank_seasons WHERE id = (SELECT MAX(id) FROM rank_seasons);",
            )
            .map_err(|e| e.to_string())
        })
        .unwrap();
        db.with_conn(|c| {
            c.execute("UPDATE rank_entries SET rating = ?1", [r1.new_rating]).map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(r1.new_rating, 1032);
        assert_eq!(r1.wins, 1);

        let r2 = record_ranked_match(&db, sess.profile_id, RankOutcome::Loss, true, None)
            .expect("forfeit loss");
        assert_eq!(r2.delta, -15); // -10 bronze -5 forfeit
        assert_eq!(r2.new_rating, 1017);
        assert_eq!(r2.win_streak, 0);

        let st = status_json(&db, sess.profile_id);
        assert_eq!(st["rating"], 1017);
        assert_eq!(st["played"], 2);
        assert_eq!(st["wins"], 1);
        assert_eq!(st["losses"], 1);
        assert_eq!(st["section"]["name"], "Đồng I");

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn ranked_bot_rating_is_seeded_once_per_owner_and_stable_bot() {
        assert_eq!(bot_rating(1000), 1000);
        assert_eq!(bot_rating(1300), 1150);
        assert_eq!(bot_rating(1650), 1500);

        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_ranked_bot_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let owner = db
            .register("rank_bot_owner", "secret123")
            .expect("register");
        let first = ranked_bot_rating(&db, owner.profile_id, 2, 1650);
        assert_eq!(first, 1500);

        // Same identity keeps its own seeded rating even if the host advances.
        assert_eq!(ranked_bot_rating(&db, owner.profile_id, 2, 1800), 1500);
        // A distinct stable roster slot has an independent identity and seed.
        assert_eq!(ranked_bot_rating(&db, owner.profile_id, 3, 1800), 1600);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn ranked_v2_bankers_rounding_and_anchor_seasons_match_python() {
        // Banker's rounding on exact .5 Elo diff: (1050 - 1000)/100 = 0.5 -> Python round(0.5) = 0.
        assert_eq!(
            calculate_rating_delta(1000, RankOutcome::Win, false, 0, Some(&[1050])),
            30
        );
        // (1150 - 1000)/100 = 1.5 -> Python round(1.5) = 2.
        assert_eq!(
            calculate_rating_delta(1000, RankOutcome::Win, false, 0, Some(&[1150])),
            32
        );
        // Season anchor matches `datetime(2026, 10, 28, tzinfo=+07:00)`.
        assert_eq!(season_number(SEASON_ANCHOR - 1), 1);
        assert_eq!(season_number(SEASON_ANCHOR), 1);
        assert_eq!(season_number(SEASON_ANCHOR + SEASON_SECS), 2);
        assert_eq!(season_number(SEASON_ANCHOR + 5 * SEASON_SECS), 6);
    }

    #[test]
    fn ranked_leaderboard_includes_all_real_players_and_valid_section_badge_types() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_ranked_lb_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        // Register 105 accounts so the last player would have been truncated by the old LIMIT 100.
        let mut last_pid = 0u64;
        for i in 0..105 {
            let s = db
                .register(&format!("lb_user_{:03}", i), "secret123")
                .expect("register");
            last_pid = s.profile_id;
        }
        // Promote the 105th player to Kim Cương (1686) via record_ranked_match + rating update.
        record_ranked_match(&db, last_pid, RankOutcome::Win, false, None).expect("record win");
        let sid = db.with_conn(|c| Ok(resolve_season_id(c, "current"))).unwrap();
        db.with_conn_mut(|c| {
            c.execute(
                "UPDATE rank_entries SET rating = 1686, wins = 34, played = 40 WHERE season_id = ?1 AND profile_id = ?2",
                params![sid, last_pid as i64],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .expect("seed diamond entry");

        let lb = leaderboard_json(&db, "current", 0, 10);
        assert_eq!(lb["amount"].as_u64(), Some(105));
        let top = &lb["rank"][0];
        assert_eq!(top["char_oid"].as_u64(), Some(last_pid));
        assert_eq!(top["char_rank"].as_u64(), Some(1));
        assert_eq!(top["char_point"].as_i64(), Some(1686));
        // Kim Cương II -> section_type = 5 (NOT sec.id = 14)
        assert_eq!(top["rank_type"].as_u64(), Some(5));
        assert_eq!(top["rank_name"].as_str(), Some("Kim Cương II"));
        // Second row (1000 ELO) -> Đồng I -> section_type = 1
        assert_eq!(lb["rank"][1]["rank_type"].as_u64(), Some(1));

        let own = own_rank_json(&db, "current", "", Some(last_pid));
        assert_eq!(own["total_rank"].as_u64(), Some(1));

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    #[ignore]
    fn diff_l7d_ranked_vs_python() {
        let Ok(path) = std::env::var("BB_L7D_RANKED_JSON") else {
            return;
        };
        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let mut checked = 0usize;
        for c in doc["cases"].as_array().unwrap() {
            let r = c["r"].as_i64().unwrap() as i32;
            let outcome = match c["outcome"].as_str().unwrap() {
                "win" => RankOutcome::Win,
                "loss" => RankOutcome::Loss,
                _ => RankOutcome::Draw,
            };
            let forfeit = c["forfeit"].as_bool().unwrap();
            let streak = c["streak"].as_u64().unwrap() as u32;
            let enemies_vec: Option<Vec<i32>> = c["enemies"]
                .as_array()
                .map(|a| a.iter().map(|v| v.as_i64().unwrap() as i32).collect());
            let expected = c["delta"].as_i64().unwrap() as i32;
            let got = calculate_rating_delta(r, outcome, forfeit, streak, enemies_vec.as_deref());
            assert_eq!(got, expected, "mismatch on case {c}");
            checked += 1;
        }
        for s in doc["sections"].as_array().unwrap() {
            let r = s["r"].as_i64().unwrap() as i32;
            let sec = section_for_rating(r);
            assert_eq!(sec.id as i64, s["id"].as_i64().unwrap());
            assert_eq!(sec.section_type as i64, s["type"].as_i64().unwrap());
            assert_eq!(bot_rating(r) as i64, s["bot"].as_i64().unwrap());
            checked += 1;
        }
        for se in doc["seasons"].as_array().unwrap() {
            let ts = se["ts"].as_i64().unwrap();
            assert_eq!(season_number(ts), se["season"].as_i64().unwrap());
            checked += 1;
        }
        println!("identical: {checked} ranked_matches cases");
    }
}
