//! Fallback for tanks whose original `*_actions.py` kit is not ported yet: native basic
//! attack (TankBase `nBullet`) and each active slot fired as its own skill projectile with the
//! template cooldown. Marked `ported() == false` so callers can report coverage.

use super::super::arena::{Arena, Shot};
use super::super::data::RowExt;
use super::super::geometry::{dist, P};
use super::super::num::{dl, School};
use super::super::protocol::Packets;
use super::{skill_row, slot_skill, Kit};

pub struct Generic;

impl Kit for Generic {
    fn name(&self) -> &'static str {
        "Generic"
    }
    fn ported(&self) -> bool {
        false
    }

    fn cast(
        &self,
        ar: &mut Arena,
        id: u32,
        slot: u8,
        start: P,
        dest: P,
        _target: u32,
        now: i64,
    ) -> Packets {
        if !matches!(slot, 0 | 1 | 2 | 10)
            || ar.blocked(id, "attack", now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        if !ar.geometry.inside(dest) || start == dest {
            return vec![];
        }
        let sid = slot_skill(ar.a(id), slot);
        let Some(row) = skill_row(sid) else {
            return vec![];
        };
        if slot != 0 && row.i("iRange") > 0 && dist(start, dest) > row.i("iRange") as f64 * 1.5 {
            return vec![];
        }
        let base = if slot == 0 {
            ar.fire_interval(id, now)
        } else {
            row.i("iCoolTime")
        };
        let cd = ar.skill_cooldown(id, base, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        let power = ar.combat_stat(id, "iAttack", now);
        let (raw, basic) = if slot == 0 {
            (power, true)
        } else {
            (power * dl("2"), false)
        };
        let mut p = ar.shoot(
            id,
            sid as i64,
            start,
            dest,
            now,
            raw,
            Shot {
                school: School::Physical,
                basic,
                ..Default::default()
            },
        );
        let k = ar.a(id).kit;
        p.push(k.cooldown(ar, id, slot, false));
        p
    }
}
