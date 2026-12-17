//! Port of `d:\BANGBANG\server\pve_rules.py`: solo PvE run state, legacy + M29 grading, S1560 lives, S1707/S1708 settlement.

use super::super::arena::Arena;
use super::super::num::{d, Dec};
use super::super::protocol::{Packet, W};
use super::scoring::{evaluate_m29, PveScoringLedger, PveScoringProfile};

#[derive(Clone, Debug)]
pub struct PveRunState {
    pub lives: i32,
    pub damage: Dec,
    pub damage_total: Dec,
    pub pve_run_uid: String,
    pub reward_version: u8,
    pub second_pet_reward: bool,
    pub scoring_profile: Option<PveScoringProfile>,
    pub ledger: PveScoringLedger,
}

impl Default for PveRunState {
    fn default() -> Self {
        Self {
            lives: 3,
            damage: Dec::ZERO,
            damage_total: d(1950),
            pve_run_uid: String::new(),
            reward_version: 0,
            second_pet_reward: false,
            scoring_profile: None,
            ledger: PveScoringLedger::default(),
        }
    }
}

impl PveRunState {
    /// S1560 lives update packet sent when the player dies in PvE.
    pub fn lives_packet(acct_id: u32, lives: i32) -> Packet {
        Packet::new(1560, W::default().u32(acct_id).u8(5).i32(lives).done())
    }

    /// S1707 `EXIT_END` packet that clears Flash's `isInBattle` without leaving the PvE result panel.
    pub fn exit_end_packet(scene_id: u32, acct_id: u32) -> Packet {
        Packet::new(
            1707,
            W::default()
                .u32(0)
                .u32(scene_id)
                .u32(acct_id)
                .u32(1)
                .u32(0)
                .done(),
        )
    }

    /// `crystals.award_packet(..., kind=1)` included by `pve_rules.finish`.
    pub fn reward_packet(&self, won: bool) -> Packet {
        let mut items = if self.reward_version == 3 {
            vec![
                3700002, 3700002, 3800001, 3800002, 4400001, 4400002, 3900002, 4000001,
            ]
        } else {
            vec![3700002, 3700002, 3800001]
        };
        if self.reward_version == 3 && self.second_pet_reward {
            items.push(4300000);
        }
        if !won {
            items.clear();
        }
        let mut entries: Vec<(u32, i32)> = Vec::new();
        for item in items {
            if let Some((_, count)) = entries.iter_mut().find(|(ident, _)| *ident == item) {
                *count += 1;
            } else {
                entries.push((item, 1));
            }
        }
        let mut w = W::default()
            .u32(1)
            .i32(0)
            .i32(0)
            .i32(0)
            .i32(0)
            .u16(1)
            .u32(0)
            .u16(entries.len() as u16);
        for (ident, count) in entries {
            w = w.u32(ident).i32(count);
        }
        Packet::new(1104, w.u16(0).i32(0).u16(0).u8(1).u32(0).done())
    }

    /// Compute the 5-byte native PvE evaluation tuple (M29 if frozen profile present, else legacy).
    pub fn evaluation(&self, won: bool, deaths: i64, elapsed: i64) -> [u8; 5] {
        if let Some(ref prof) = self.scoring_profile {
            let (dmg, total) = self.ledger.damage_totals();
            return evaluate_m29(prof, won, dmg, total, deaths, elapsed).grades;
        }
        if !won {
            return [0, 0, 0, 0, 0];
        }
        let time_grade: u8 = [(180, 7), (300, 6), (480, 5), (720, 4)]
            .into_iter()
            .find(|&(lim, _)| elapsed <= lim)
            .map(|(_, g)| g)
            .unwrap_or(3);
        let harm_grade: u8 = [(100, 7), (85, 6), (65, 5), (40, 4)]
            .into_iter()
            .find(|&(pct, _)| self.damage * d(100) >= self.damage_total * d(pct))
            .map(|(_, g)| g)
            .unwrap_or(3);
        let dead_grade: u8 = [7, 5, 3][deaths.clamp(0, 2) as usize];
        let total_grade = (time_grade + harm_grade + dead_grade) / 3;
        [total_grade, harm_grade, dead_grade, time_grade, 0]
    }

    /// Build the S1708 PvE settlement wire packet matching `pve_rules.settlement(arena)`.
    pub fn settlement_packet(&self, ar: &Arena, player_id: u32, elapsed: u32, won: bool) -> Packet {
        let a = ar.a(player_id);
        let winner: u8 = if won { 1 } else { 0 };
        let stats: [i32; 21] = ar
            .pk
            .as_ref()
            .and_then(|p| p.stats.get(&player_id))
            .map(|v| {
                let mut arr = [0i32; 21];
                for (i, slot) in arr.iter_mut().enumerate() {
                    *slot = v.get(i).copied().unwrap_or(0) as i32;
                }
                arr
            })
            .unwrap_or([0; 21]);
        let deaths = stats[0] as i64;
        let eval = self.evaluation(won, deaths, elapsed as i64);

        let mut w = W::default()
            // header: `<IIIBBBhhH`
            .u32(ar.scene_id)
            .u32(ar.geometry.id as u32)
            .u32(elapsed)
            .u8(4)
            .u8(winner)
            .u8(1)
            .i16(self.lives as i16)
            .i16(0)
            .u16(1)
            // row: `<IIH21i4hi7B4H5B`
            .u32(a.info.acct_id)
            .u32(a.info.tank_id as u32)
            .u16(21);
        for s in stats {
            w = w.i32(s);
        }
        w = w
            .i16(0)
            .i16(0)
            .i16(0)
            .i16(0)
            .i32(0)
            .u8(0)
            .u8(winner)
            .u8(0)
            .u8(0)
            .u8(a.info.tank_level as u8)
            .u8(1)
            .u8(1)
            .u16(0)
            .u16(0)
            .u16(0)
            .u16(0);
        for g in eval {
            w = w.u8(g);
        }
        // tail: `<HffB7IH` + uid
        w = w.u16(0).u32(1.0f32.to_bits()).u32(1.0f32.to_bits()).u8(0);
        for _ in 0..7 {
            w = w.u32(0);
        }
        let uid_str = if !self.pve_run_uid.is_empty() {
            self.pve_run_uid.as_str()
        } else {
            ar.pk.as_ref().map(|p| p.match_uuid.as_str()).unwrap_or("")
        };
        let uid = uid_str.as_bytes();
        let mut body = w.u16(uid.len() as u16).done();
        body.extend_from_slice(uid);
        Packet::new(1708, body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_evaluation_and_wire_packets() {
        let mut st = PveRunState::default();
        st.damage = d(1950);
        assert_eq!(st.evaluation(true, 0, 120), [7, 7, 7, 7, 0]);
        assert_eq!(st.evaluation(false, 3, 120), [0, 0, 0, 0, 0]);
        assert_eq!(PveRunState::lives_packet(101, 2).mid, 1560);
        assert_eq!(PveRunState::exit_end_packet(7, 101).mid, 1707);
    }
}
