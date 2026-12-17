//! Exact port of `d:\BANGBANG\server\bot_policy.py`: explicit frozen PvP bot policy (`legacy` vs `elite_v1`).

use super::super::arena::Arena;

pub const LEGACY: &str = "legacy";
pub const ELITE: &str = "elite_v1";

pub fn validate(value: &str) -> Result<&'static str, &'static str> {
    match value {
        LEGACY => Ok(LEGACY),
        ELITE => Ok(ELITE),
        _ => Err("AI bot phải là Bot gốc hoặc Bot V3."),
    }
}

/// Resolve the frozen bot policy for `actor_id` from `ar.bots` (`bot_ai` / `bot_ai_camps`).
/// Mirrors `bot_policy.policy_for(arena, actor)` 1:1.
pub fn policy_for(ar: &Arena, actor_id: u32) -> &'static str {
    let a = ar.a(actor_id);
    if a.human() || a.info.npc() || ar.pk.is_none() || ar.tank_test || ar.bots.room_type == 4 {
        return LEGACY;
    }
    if let Some(choice) = ar.bots.bot_ai_camps.get(&a.camp) {
        return validate(choice.as_str()).unwrap_or(LEGACY);
    }
    validate(ar.bots.bot_ai.as_str()).unwrap_or(LEGACY)
}

#[inline]
pub fn is_elite(ar: &Arena, actor_id: u32) -> bool {
    policy_for(ar, actor_id) == ELITE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_accepts_legacy_and_elite() {
        assert_eq!(validate("legacy"), Ok(LEGACY));
        assert_eq!(validate("elite_v1"), Ok(ELITE));
        assert!(validate("invalid").is_err());
    }
}
