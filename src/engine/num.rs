//! Port of `server/combat_math.py` (balance V1 arithmetic). Decimal with ROUND_HALF_UP,
//! quantized to 0.001 at event commit, exactly as the Python `Decimal` context.

use rust_decimal::prelude::*;
pub use rust_decimal::Decimal as Dec;
use rust_decimal::RoundingStrategy;

pub const K: Dec = Dec::from_parts(300, 0, 0, false, 0);

pub fn d(v: i64) -> Dec {
    Dec::from(v)
}

/// Parses template strings like "0.25" / "-1" (missing → 0).
pub fn ds(s: &str) -> Dec {
    let t = s.trim();
    if t.is_empty() {
        return Dec::ZERO;
    }
    Dec::from_str(t)
        .or_else(|_| Dec::from_scientific(t))
        .unwrap_or(Dec::ZERO)
}

/// `D('x')` helper for literals in code.
pub fn dl(s: &str) -> Dec {
    Dec::from_str(s).expect("decimal literal")
}

pub fn quantize(v: Dec) -> Dec {
    let mut out = v.round_dp_with_strategy(3, RoundingStrategy::MidpointAwayFromZero);
    // Python Decimal.quantize(Decimal("0.001")) preserves the three-place
    // exponent even when the rounded value is integral (for example 25.000).
    out.rescale(3);
    out
}

pub fn ceil_i(v: Dec) -> i64 {
    v.ceil().to_i64().unwrap_or(0)
}

pub fn to_f64(v: Dec) -> f64 {
    v.to_f64().unwrap_or(0.0)
}

fn fraction(v: Dec) -> Dec {
    v.max(Dec::ZERO).min(Dec::ONE)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum School {
    Physical,
    Energy,
    True,
}

impl School {
    pub fn parse(s: &str) -> School {
        match s {
            "energy" => School::Energy,
            "true" => School::True,
            _ => School::Physical,
        }
    }
}

pub fn effective_armor(
    armor: Dec,
    reduction_pct: Dec,
    reduction_flat: Dec,
    pen_pct: Dec,
    pen_flat: Dec,
) -> Dec {
    let a = armor * (Dec::ONE - fraction(reduction_pct)) - reduction_flat.max(Dec::ZERO);
    if a < Dec::ZERO {
        a
    } else {
        (a * (Dec::ONE - fraction(pen_pct)) - pen_flat.max(Dec::ZERO)).max(Dec::ZERO)
    }
}

pub fn armor_multiplier(effective: Dec, k: Dec) -> Dec {
    if effective >= Dec::ZERO {
        k / (k + effective)
    } else {
        d(2) - k / (k - effective)
    }
}

#[derive(Clone, Debug)]
pub struct DamageArgs {
    pub school: School,
    pub armor: Dec,
    pub reduction_pct: Dec,
    pub penetration_pct: Dec,
    pub penetration_flat: Dec,
    pub source_condition_multiplier: Dec,
    pub incoming_bonus: Dec,
    pub reductions: Vec<Dec>,
    pub critical: bool,
    pub immune: bool,
    pub inverse_armor: bool,
    pub armor_constant: Dec,
}

impl Default for DamageArgs {
    fn default() -> Self {
        DamageArgs {
            school: School::Physical,
            armor: Dec::ZERO,
            reduction_pct: Dec::ZERO,
            penetration_pct: Dec::ZERO,
            penetration_flat: Dec::ZERO,
            source_condition_multiplier: Dec::ONE,
            incoming_bonus: Dec::ZERO,
            reductions: Vec::new(),
            critical: false,
            immune: false,
            inverse_armor: false,
            armor_constant: K,
        }
    }
}

/// `damage_amount`: potential damage before shields/HP (critical multiplier 2).
pub fn damage_amount(raw: Dec, a: &DamageArgs) -> Dec {
    let raw = raw.max(Dec::ZERO);
    if a.immune {
        return Dec::ZERO;
    }
    let mut value = raw * a.source_condition_multiplier.max(Dec::ZERO);
    if a.school != School::True {
        if a.critical {
            value *= d(2);
        }
        let armor_factor = if a.inverse_armor {
            let x = effective_armor(a.armor, a.reduction_pct, Dec::ZERO, Dec::ZERO, Dec::ZERO)
                .max(Dec::ZERO);
            Dec::ONE + x / (a.armor_constant + x)
        } else {
            armor_multiplier(
                effective_armor(
                    a.armor,
                    a.reduction_pct,
                    Dec::ZERO,
                    a.penetration_pct,
                    a.penetration_flat,
                ),
                a.armor_constant,
            )
        };
        let in_factor = (Dec::ONE + a.incoming_bonus).max(Dec::ZERO);
        value *= armor_factor * in_factor;
        for r in &a.reductions {
            value *= Dec::ONE - fraction(*r);
        }
    }
    quantize(value)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shield {
    pub id: String,
    pub remaining: Dec,
    pub school: Option<School>, // None = all
    pub expires_ms: i64,
}

#[derive(Clone, Debug)]
pub struct HitResult {
    pub potential: Dec,
    pub absorbed: Dec,
    pub hp_loss: Dec,
    pub hp_after: Dec,
    pub overkill: Dec,
    pub killed: bool,
    pub shields: Vec<Shield>,
    pub broken: Vec<String>,
}

/// `apply_damage`: specialised shields first, then "all"; earlier expiry first.
pub fn apply_damage(
    amount: Dec,
    hp: Dec,
    shields: &[Shield],
    school: School,
    now: i64,
    hp_floor: Dec,
) -> HitResult {
    let potential = quantize(amount.max(Dec::ZERO));
    let health = quantize(hp.max(Dec::ZERO));
    let floor = quantize(hp_floor.max(Dec::ZERO)).min(health);
    let mut remaining: Vec<Shield> = shields
        .iter()
        .filter(|s| s.expires_ms > now && quantize(s.remaining) > Dec::ZERO)
        .map(|s| Shield {
            remaining: quantize(s.remaining),
            ..s.clone()
        })
        .collect();
    if health == Dec::ZERO {
        return HitResult {
            potential,
            absorbed: Dec::ZERO,
            hp_loss: Dec::ZERO,
            hp_after: health,
            overkill: Dec::ZERO,
            killed: false,
            shields: remaining,
            broken: vec![],
        };
    }
    let mut order: Vec<usize> = (0..remaining.len())
        .filter(|&i| remaining[i].school.map_or(true, |s| s == school))
        .collect();
    order.sort_by(|&a, &b| {
        let (sa, sb) = (&remaining[a], &remaining[b]);
        (sa.school.is_none(), sa.expires_ms, sa.id.clone()).cmp(&(
            sb.school.is_none(),
            sb.expires_ms,
            sb.id.clone(),
        ))
    });
    let (mut left, mut absorbed) = (potential, Dec::ZERO);
    let mut broken = Vec::new();
    let mut drop = Vec::new();
    for i in order {
        let used = remaining[i].remaining.min(left);
        left -= used;
        absorbed += used;
        let new_amount = remaining[i].remaining - used;
        if new_amount == Dec::ZERO && used > Dec::ZERO {
            broken.push(remaining[i].id.clone());
            drop.push(i);
        } else {
            remaining[i].remaining = new_amount;
        }
        if left == Dec::ZERO {
            break;
        }
    }
    drop.sort_unstable_by(|a, b| b.cmp(a));
    for i in drop {
        remaining.remove(i);
    }
    let lost = left.min((health - floor).max(Dec::ZERO));
    let after = health - lost;
    HitResult {
        potential,
        absorbed,
        hp_loss: lost,
        hp_after: after,
        overkill: left - lost,
        killed: after == Dec::ZERO,
        shields: remaining,
        broken,
    }
}

/// `heal` → (potential, effective, hp_after).
pub fn heal(raw: Dec, hp: Dec, max_hp: Dec, wound_reductions: &[Dec]) -> (Dec, Dec, Dec) {
    let mut amount = raw.max(Dec::ZERO);
    for r in wound_reductions {
        amount *= Dec::ONE - fraction(*r);
    }
    let amount = quantize(amount);
    let current = quantize(hp.max(Dec::ZERO));
    let maximum = quantize(max_hp);
    let effective = if current > Dec::ZERO {
        amount.min((maximum - current).max(Dec::ZERO))
    } else {
        Dec::ZERO
    };
    (amount, effective, current + effective)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_matches_python_v1_formula() {
        // 100 raw, armor 300, K300 → factor 0.5 → 50.000
        let a = DamageArgs {
            armor: d(300),
            ..Default::default()
        };
        assert_eq!(damage_amount(d(100), &a), dl("50.000"));
        // penetration flat 100 → armor 200 → 300/500 = 0.6 → 60
        let a = DamageArgs {
            armor: d(300),
            penetration_flat: d(100),
            ..Default::default()
        };
        assert_eq!(damage_amount(d(100), &a), dl("60.000"));
        // negative armor: 2 - 300/(300+100) = 1.25
        let a = DamageArgs {
            armor: d(-100),
            ..Default::default()
        };
        assert_eq!(damage_amount(d(100), &a), dl("125.000"));
        // reductions multiply; true damage skips armor
        let a = DamageArgs {
            armor: d(300),
            reductions: vec![dl(".5")],
            ..Default::default()
        };
        assert_eq!(damage_amount(d(100), &a), dl("25.000"));
        let a = DamageArgs {
            school: School::True,
            armor: d(300),
            ..Default::default()
        };
        assert_eq!(damage_amount(d(100), &a), dl("100.000"));
        // 1/3 rounding half-up at 0.001
        let a = DamageArgs {
            armor: d(600),
            ..Default::default()
        };
        assert_eq!(damage_amount(d(100), &a), dl("33.333"));
    }

    #[test]
    fn shields_absorb_before_hp() {
        let s = vec![Shield {
            id: "1".into(),
            remaining: d(30),
            school: None,
            expires_ms: 10_000,
        }];
        let h = apply_damage(d(50), d(100), &s, School::Physical, 0, Dec::ZERO);
        assert_eq!((h.absorbed, h.hp_loss, h.hp_after), (d(30), d(20), d(80)));
        assert_eq!(h.broken, vec!["1".to_string()]);
        let h = apply_damage(d(500), d(100), &[], School::Physical, 0, d(1));
        assert_eq!(h.hp_after, d(1));
        assert!(!h.killed);
    }
}

/// `str(float)` for `D(str(x))`: shortest round-trip digits (same value as Python's repr).
pub fn py_float_str(x: f64) -> String {
    format!("{}", x)
}
