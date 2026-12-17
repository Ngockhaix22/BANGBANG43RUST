//! Exact port of `d:\BANGBANG\server\bot_guild_ai.py`:
//! guild active skill decisions after the existing kit AI, on its delayed observations.

use super::super::arena::Arena;
use super::super::geometry::dist;
use super::super::guild_combat;
use super::super::modes::death::RoundPhase;
use super::super::num::dl;
use super::super::protocol::Packets;
use super::Obs;

/// Exact port of `bot_guild_ai.busy(actor, now)`.
pub fn busy(ar: &Arena, id: u32, now: i64) -> bool {
    let a = ar.a(id);
    if now < a.forced_until {
        return true;
    }
    if a.kit.bot_has_pending_action(ar, id)
        || a.ext.dracula_ritual.is_some()
        || a.ext.caocao_hostage.is_some()
    {
        return true;
    }
    let tank = a.info.tank_id;
    let has_recast = |slot: u8| -> bool {
        (tank == 10000075 && slot == 1 && ar.has_buff(id, 349204, now))
            || (tank == 10000110 && slot == 2 && a.kit.bot_charge_started_at(ar, id).is_some())
            || a.kit.bot_recast(ar, id, slot, now)
    };
    [1u8, 2, 10].into_iter().any(has_recast)
}

/// Exact port of `bot_guild_ai.decide(arena, actor, brain, seen, now)`.
pub fn decide(ar: &mut Arena, id: u32, seen: &[Obs], now: i64) -> Packets {
    let a = ar.a(id);
    let has_loadout = a
        .info
        .extra
        .get("bot_loadout_version")
        .and_then(|v| v.as_i64())
        .map_or(false, |v| v != 0);
    let has_guild = a.info.guild.as_object().map_or(false, |m| !m.is_empty());
    if !has_loadout || !has_guild {
        return vec![];
    }
    let Some((group, _level, _skill)) = guild_combat::active(ar, id) else {
        return vec![];
    };
    let pk_finished = ar.pk.as_ref().map_or(false, |p| p.finished);
    let intro_until = ar.pk.as_ref().map_or(0, |p| p.intro_until);
    let round_result = ar
        .modes
        .death
        .as_ref()
        .map_or(false, |d| d.round_phase == RoundPhase::Result);
    if !a.alive()
        || ar.in_stasis(id)
        || pk_finished
        || now < intro_until
        || round_result
        || now < guild_combat::guild_ready_at(ar, id)
        || busy(ar, id, now)
    {
        return vec![];
    }
    if ar.is_untargetable(id) || ar.has_buff(id, 510501, now) {
        return vec![];
    }
    let pos = a.position_at(now);
    let visible: Vec<&Obs> = seen
        .iter()
        .filter(|s| {
            now - s.observed_at <= 750
                && !s.structure
                && !s.barrier
                && dist(pos, s.pos) <= 600.0
                && ar
                    .geometry
                    .wall_contact(pos, s.pos, 0.0, &[], false)
                    .is_none()
        })
        .collect();

    let use_skill = match group {
        1100 => {
            let allies = guild_combat::nearby(ar, id, 192.0, now, true, true);
            allies
                .into_iter()
                .any(|aid| ar.a(aid).hp <= ar.a(aid).max_hp * dl(".80"))
        }
        1500 => {
            let has_bullets = ar
                .bots
                .brains
                .get(&id)
                .map_or(false, |b| !b.bullets.is_empty());
            let threatened = visible.iter().any(|s| dist(pos, s.pos) <= 480.0) || has_bullets;
            threatened && a.hp <= a.max_hp * dl(".72") && a.shields.is_empty()
        }
        1800 | 2600 => {
            let reach = (a.stat_i("nFireRange").clamp(192, 600)) as f64;
            let mut ok = visible.iter().any(|s| dist(pos, s.pos) <= reach);
            if group == 1800 {
                let cd0 = a.cooldowns.get(&0).copied().unwrap_or(0);
                ok = ok && cd0 <= now + 500;
            }
            ok
        }
        3100 => visible
            .iter()
            .any(|s| !s.objective && s.hp <= 0.35 && dist(pos, s.pos) <= 180.0),
        3300 => {
            let refill = a
                .kit
                .bot_e_next_charge(ar, id)
                .unwrap_or_else(|| a.cooldowns.get(&1).copied().unwrap_or(0));
            !visible.is_empty() && refill >= now + 3500
        }
        _ => false,
    };

    if !use_skill {
        return vec![];
    }
    super::perform(ar, id, 4, pos, 0, now)
}
