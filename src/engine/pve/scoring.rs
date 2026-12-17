//! Port of `d:\BANGBANG\server\pve_scoring.py`: M29 offline PvE grading (5-byte native grades + SSS gate).

use super::super::num::{d, Dec};
use std::collections::HashMap;

pub const POLICY: &str = "m29_helper_weighted_v1";

#[derive(Clone, Debug)]
pub struct PveScoringProfile {
    pub map_id: i64,
    pub requested_map_id: i64,
    pub difficulty: i64,
    pub helper_power: i64,
    pub recommended_power: i64,
    pub target_seconds: i64,
}

#[derive(Clone, Debug)]
pub struct HpLedgerEntry {
    pub maximum: Dec,
    pub lowest: Dec,
}

#[derive(Clone, Debug, Default)]
pub struct PveScoringLedger {
    pub entries: HashMap<u32, HpLedgerEntry>,
    pub effective_damage: Dec,
}

impl PveScoringLedger {
    /// Record fresh HP loss on a finite hostile PvE NPC; healing never resets the HP budget.
    pub fn record_hp(
        &mut self,
        actor_id: u32,
        max_hp: Dec,
        before: Dec,
        after: Dec,
        credited: bool,
    ) {
        if max_hp <= Dec::ZERO {
            return;
        }
        let row = self
            .entries
            .entry(actor_id)
            .or_insert_with(|| HpLedgerEntry {
                maximum: max_hp,
                lowest: before.max(Dec::ZERO).min(max_hp),
            });
        let remaining = after.max(Dec::ZERO).min(row.maximum);
        let fresh = (row.lowest - remaining).max(Dec::ZERO);
        if remaining < row.lowest {
            row.lowest = remaining;
        }
        if credited && fresh > Dec::ZERO {
            self.effective_damage += fresh;
        }
    }

    pub fn damage_totals(&self) -> (Dec, Dec) {
        let total: Dec = self.entries.values().map(|e| e.maximum).sum();
        let damage = self.effective_damage.min(total);
        (damage, total)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PveGradeResult {
    pub grades: [u8; 5],
    pub points: i64,
    pub eligible_sss: bool,
}

/// Pure M29 evaluation matching `pve_scoring.metrics(...)`.
pub fn evaluate_m29(
    profile: &PveScoringProfile,
    won: bool,
    damage: Dec,
    damage_total: Dec,
    deaths: i64,
    elapsed: i64,
) -> PveGradeResult {
    let helper = profile.helper_power.max(0);
    let rec = profile.recommended_power.max(1);
    let target = profile.target_seconds.clamp(1, 900);
    let total_hp = damage_total.max(Dec::ZERO);
    let dmg = damage.max(Dec::ZERO).min(total_hp);

    let (helper_grade, helper_points): (u8, i64) = if helper > 0 {
        [
            (125, 7, 20),
            (100, 6, 18),
            (80, 5, 14),
            (50, 4, 10),
            (0, 3, 5),
        ]
        .into_iter()
        .find(|&(pct, _, _)| helper * 100 >= rec * pct)
        .map(|(_, g, p)| (g, p))
        .unwrap_or((3, 5))
    } else {
        (3, 0)
    };

    let (harm_grade, harm_points): (u8, i64) = [(85, 5, 35), (65, 4, 25), (0, 3, 10)]
        .into_iter()
        .find(|&(pct, _, _)| {
            (total_hp > Dec::ZERO && dmg * d(100) >= total_hp * d(pct)) || pct == 0
        })
        .map(|(_, g, p)| (g, p))
        .unwrap_or((3, 10));

    let (dead_grade, dead_points): (u8, i64) = if deaths <= 0 {
        (5, 25)
    } else if deaths <= 1 {
        (4, 12)
    } else {
        (3, 0)
    };

    let (time_grade, time_points): (u8, i64) = [(100, 5, 20), (150, 4, 16), (200, 3, 8)]
        .into_iter()
        .find(|&(pct, _, _)| elapsed * 100 <= target * pct)
        .map(|(_, g, p)| (g, p))
        .unwrap_or((3, 0));

    let points = helper_points + harm_points + dead_points + time_points;
    let eligible_sss = won
        && total_hp > Dec::ZERO
        && dmg * d(100) >= total_hp * d(85)
        && deaths <= 0
        && elapsed * 100 <= target * 150;

    let mut total_grade: u8 = [(90, 7), (80, 6), (65, 5), (50, 4), (0, 3)]
        .into_iter()
        .find(|&(thr, _)| points >= thr)
        .map(|(_, g)| g)
        .unwrap_or(3);
    if !eligible_sss {
        total_grade = total_grade.min(6);
    }

    let grades = if won {
        [
            total_grade,
            harm_grade,
            dead_grade,
            time_grade,
            helper_grade,
        ]
    } else {
        [0, 0, 0, 0, 0]
    };

    PveGradeResult {
        grades,
        points: if won { points } else { 0 },
        eligible_sss,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m29_sss_and_death_cap() {
        let prof = PveScoringProfile {
            map_id: 201,
            requested_map_id: 201,
            difficulty: 0,
            helper_power: 700,
            recommended_power: 500,
            target_seconds: 180,
        };
        // Perfect run -> 20 + 35 + 25 + 20 = 100 pts, SSS eligible -> grade 7
        let r = evaluate_m29(&prof, true, d(1000), d(1000), 0, 120);
        assert!(r.eligible_sss);
        assert_eq!(r.grades, [7, 5, 5, 5, 7]);

        // 1 death -> cannot get SSS (capped at 6 even if points >= 90)
        let r2 = evaluate_m29(&prof, true, d(1000), d(1000), 1, 120);
        assert!(!r2.eligible_sss);
        assert!(r2.grades[0] <= 6);

        // Loss -> all zeros
        let r3 = evaluate_m29(&prof, false, d(1000), d(1000), 3, 120);
        assert_eq!(r3.grades, [0, 0, 0, 0, 0]);
    }

    #[test]
    fn ledger_never_double_credits_healed_hp() {
        let mut ledger = PveScoringLedger::default();
        ledger.record_hp(10, d(1000), d(1000), d(400), true); // +600
        ledger.record_hp(10, d(1000), d(800), d(500), true); // healed to 800, hit to 500 -> lowest still 400 -> +0
        ledger.record_hp(10, d(1000), d(500), d(200), true); // 400 -> 200 -> +200
        assert_eq!(ledger.damage_totals(), (d(800), d(1000)));
    }
}
