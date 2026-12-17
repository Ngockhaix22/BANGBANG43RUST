//! Frozen build bonuses: `bot_loadouts.eligible`, `crystal_combat.apply_flat`,
//! `military_rank` (flat stats, CDR), `guild_combat` passives and `battle_levels`.

use super::arena::{Actor, Arena, Info};
use super::data::{buff_meta, table_row, tank_stats, RowExt};
use super::geometry::{dist, pyround};
use super::num::{ceil_i, d, ds, Dec};
use super::protocol::{Packet, Packets, W};
use std::collections::HashMap;

pub fn eligible_info(id: u32, info: &Info) -> bool {
    !info.npc()
        && (info.human
            || ((2..=10).contains(&id)
                && info.int("object_id") == id as i64
                && info.int("bot_loadout_version") == 1))
}

pub fn eligible(a: &Actor) -> bool {
    eligible_info(a.id, &a.info)
}

fn flat_fields(attr: i64) -> &'static [&'static str] {
    match attr {
        2 => &["iArmor", "iEgArmor"],
        4 => &["iAttack"],
        5 => &["iEgAtk"],
        6 => &["iArmor"],
        7 => &["iEgArmor"],
        8 => &["iCentesis"],
        9 => &["iEgCtsis"],
        12 => &["iHp"],
        _ => &[],
    }
}

fn military_flat_fields(attr: i64) -> &'static [&'static str] {
    match attr {
        1 => &["iAttack", "iEgAtk"],
        3 => &["iCentesis", "iEgCtsis"],
        6 => &["iArmor"],
        7 => &["iEgArmor"],
        12 => &["iHp"],
        _ => &[],
    }
}

fn military_attrs(info: &Info) -> Vec<(i64, i64, Dec)> {
    info.extra
        .get("military")
        .and_then(|m| m.get("attributes"))
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    let r = r.as_array()?;
                    Some((
                        r.first()?.as_i64()?,
                        r.get(1)?.as_i64()?,
                        ds(&r.get(2)?.to_string().trim_matches('"').to_string()),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn military_equipped(id: u32, info: &Info) -> bool {
    if !eligible_info(id, info) {
        return false;
    }
    if info.human {
        return true;
    }
    let stars = info.int("military_star");
    stars > 0
        && info
            .extra
            .get("military")
            .and_then(|m| m.get("stars"))
            .and_then(|v| v.as_i64())
            == Some(stars)
}

fn add(stats: &mut HashMap<String, String>, field: &str, v: Dec) {
    let cur = ds(stats.get(field).map(|s| s.as_str()).unwrap_or("0"));
    stats.insert(field.into(), (cur + v).normalize().to_string());
}

/// `TankActions.__init__` flat bonuses: crystals → military → guild passives.
pub fn apply_flat_bonuses(stats: &mut HashMap<String, String>, id: u32, info: &Info) {
    if !eligible_info(id, info) {
        return;
    }
    for (attr, kind, value) in &info.crystals {
        if *kind == 1 {
            for f in flat_fields(*attr) {
                add(stats, f, *value);
            }
        }
    }
    if military_equipped(id, info) {
        for (attr, kind, value) in military_attrs(info) {
            if kind == 1 {
                for f in military_flat_fields(attr) {
                    add(stats, f, value);
                }
            }
        }
    }
    for skill in guild_passive_ids(info) {
        let m = buff_meta(skill);
        let field = match m.type_param {
            4 => "iAttack",
            5 => "iEgAtk",
            6 => "iArmor",
            7 => "iEgArmor",
            8 => "iCentesis",
            9 => "iEgCtsis",
            10 => "iFireInterv",
            11 => "iSpeed",
            12 => "iHp",
            _ => continue,
        };
        let value = ds(stats.get(field).map(|s| s.as_str()).unwrap_or("0"));
        let row = super::data::buff(skill).unwrap_or_default();
        let amount = m.val_a;
        let new = if m.type_param == 10 {
            d(super::geometry::pyround(super::num::to_f64(value / (Dec::ONE + amount))).max(1))
        } else if m.type_param == 8 || m.type_param == 9 {
            value * (Dec::ONE + row.dec("fFixParam")) + amount
        } else if row.i("iValType") == 1 {
            value + amount
        } else {
            value * (Dec::ONE + amount)
        };
        stats.insert(field.into(), new.normalize().to_string());
    }
}

pub fn guild_passive_ids(info: &Info) -> Vec<i64> {
    info.guild
        .as_object()
        .map(|g| {
            g.iter()
                .filter(|(k, _)| k.as_str() != "1")
                .filter_map(|(_, v)| v.get("skill").and_then(|s| s.as_i64()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn spawn_guild_passives(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let a = ar.a(id);
    if !eligible(a) || a.info.guild.is_null() {
        return vec![];
    }
    let mut packets = Vec::new();
    for t in guild_passive_ids(&ar.a(id).info) {
        if !ar.has_buff(id, t, now) {
            packets.extend(ar.b(id, t, now, None));
        }
    }
    packets
}

pub fn military_cooldown_rate(a: &Actor) -> Dec {
    if !military_equipped(a.id, &a.info) {
        return Dec::ZERO;
    }
    military_attrs(&a.info)
        .iter()
        .filter(|(attr, kind, _)| *attr == 14 && *kind == 2)
        .map(|x| x.2)
        .sum()
}

fn battle_levels_enabled(ar: &Arena, id: u32) -> bool {
    matches!(ar.geometry.id, 12 | 14 | 50 | 169) && !ar.a(id).info.npc()
}

pub fn battle_level_rate(ar: &Arena, id: u32) -> Dec {
    if !battle_levels_enabled(ar, id) {
        return Dec::ZERO;
    }
    table_row(
        "BattleExpTemplate_table.xml",
        &[("nMode", 1), ("nLevel", ar.a(id).info.battle_level.max(1))],
    )
    .map(|r| r.dec("fSkillCoolTimeReduceRate"))
    .unwrap_or(Dec::ZERO)
}

/// `battle_levels.cooldown`.
pub fn battle_level_cooldown(ar: &Arena, id: u32, duration: i64, slot: Option<u8>) -> i64 {
    if !battle_levels_enabled(ar, id) || slot == Some(0) || ar.a(id).kit.charged_slot(slot) {
        return duration;
    }
    let rate = battle_level_rate(ar, id);
    super::geometry::pyround(super::num::to_f64(d(duration) * (Dec::ONE - rate))).max(0)
}

/// `battle_levels.refresh_stats`: rebuild battle-level scaled stats without healing.
pub fn refresh_battle_stats(ar: &mut Arena, id: u32) {
    if !battle_levels_enabled(ar, id) {
        return;
    }
    let level = ar.a(id).info.battle_level.max(1);
    if level <= 1 {
        return;
    }
    let Some(bonus) = table_row(
        "BattleExpTemplate_table.xml",
        &[("nMode", 1), ("nLevel", level)],
    ) else {
        return;
    };
    let info = ar.a(id).info.clone();
    let mut base = tank_stats(info.tank_id, info.tank_level, info.tank_strength);
    apply_flat_bonuses(&mut base, id, &info);
    let hp_rate = bonus.dec("fMaxHpAddRate");
    let atk_rate = bonus.dec("fAtkAddRate");
    let a = ar.am(id);
    for (k, rate) in [
        ("iHp", hp_rate),
        ("iAttack", atk_rate),
        ("iEgAtk", atk_rate),
    ] {
        let bv = ds(base.get(k).map(|s| s.as_str()).unwrap_or("0"));
        a.stats
            .insert(k.into(), (bv * (Dec::ONE + rate)).normalize().to_string());
    }
}

/// `battle_levels.grant`: grant battle EXP on base maps, emit S1595 level-up, S1585 private EXP, S1560 max HP.
pub fn grant_battle_exp(
    ar: &mut Arena,
    id: u32,
    amount: i64,
    now: i64,
    pos: Option<(f64, f64)>,
    kill: bool,
) -> Packets {
    if !battle_levels_enabled(ar, id) || amount <= 0 {
        return vec![];
    }
    let mut level = ar.a(id).info.battle_level.max(1);
    if level >= 20 {
        return vec![];
    }
    let old_level = level;
    let mut exp = ar.a(id).info.battle_exp + amount;
    let mut packets = Vec::new();
    let is_human = ar.a(id).info.human;
    let p = pos.unwrap_or_else(|| ar.a(id).position_at(now));
    while level < 20 {
        let req = table_row(
            "BattleExpTemplate_table.xml",
            &[("nMode", 1), ("nLevel", level)],
        )
        .map(|r| r.i("nExp"))
        .unwrap_or(0);
        if req <= 0 || exp < req {
            break;
        }
        exp -= req;
        level += 1;
        packets.push(Packet::new(
            1595,
            W::default().u32(id).u8(level as u8).done(),
        ));
        if is_human {
            packets.push(
                Packet::new(
                    1585,
                    W::default()
                        .u16(0)
                        .i16(pyround(p.0) as i16)
                        .i16(pyround(p.1) as i16)
                        .u8(u8::from(kill))
                        .done(),
                )
                .private(id),
            );
        }
    }
    {
        let a = ar.am(id);
        a.info.battle_exp = if level < 20 { exp } else { 0 };
        a.info.battle_level = level;
    }
    if level != old_level {
        let new_rate = table_row(
            "BattleExpTemplate_table.xml",
            &[("nMode", 1), ("nLevel", level)],
        )
        .map(|r| r.dec("fMaxHpAddRate"))
        .unwrap_or(Dec::ZERO);
        let old_rate = table_row(
            "BattleExpTemplate_table.xml",
            &[("nMode", 1), ("nLevel", old_level)],
        )
        .map(|r| r.dec("fMaxHpAddRate"))
        .unwrap_or(Dec::ZERO);
        let factor = (Dec::ONE + new_rate) / (Dec::ONE + old_rate);
        {
            let a = ar.am(id);
            a.max_hp *= factor;
            a.hp *= factor;
        }
        refresh_battle_stats(ar, id);
        let acct_id = ar.a(id).info.acct_id;
        let max_hp_i = ceil_i(ar.a(id).max_hp) as i32;
        packets.push(Packet::new(
            1560,
            W::default().u32(acct_id).u8(3).i32(max_hp_i).done(),
        ));
        packets.push(super::protocol::hp_packet(id, ceil_i(ar.a(id).hp)));
    }
    if is_human {
        let cur_exp = ar.a(id).info.battle_exp as u16;
        packets.push(
            Packet::new(
                1585,
                W::default()
                    .u16(cur_exp)
                    .i16(pyround(p.0) as i16)
                    .i16(pyround(p.1) as i16)
                    .u8(u8::from(kill))
                    .done(),
            )
            .private(id),
        );
    }
    packets
}

/// `battle_levels.reward_death`: award battle EXP on hero kill (50) or map_object / base_robot kill.
pub fn reward_death(ar: &mut Arena, victim: u32, now: i64) -> Packets {
    if !matches!(ar.geometry.id, 12 | 14 | 50 | 169) || ar.pk.as_ref().map_or(true, |p| p.finished)
    {
        return vec![];
    }
    let Some((src_id, src_gen)) = ar.a(victim).damage_credit else {
        return vec![];
    };
    let v_camp = ar.a(victim).camp;
    let Some(src) = ar.actors.get(&src_id) else {
        return vec![];
    };
    if src.generation != src_gen || !matches!(src.camp, 1 | 2) || src.camp == v_camp {
        return vec![];
    }
    let src_camp = src.camp;
    let v_pos = ar.a(victim).position_at(now);
    if !ar.a(victim).info.npc() {
        return grant_battle_exp(ar, src_id, 50, now, Some(v_pos), true);
    }
    let npc_tpl = ar.a(victim).info.int("npc_template");
    let reward_row = if ar.a(victim).info.flag("map_object") {
        table_row("NpcTemplate_table.xml", &[("nTemplateId", npc_tpl)])
    } else if ar.a(victim).info.flag("base_robot") {
        table_row("AINpcTemplate_table.xml", &[("nTemplateId", npc_tpl)])
    } else {
        None
    };
    let Some(row) = reward_row else {
        return vec![];
    };
    let common = row.i("nCampBattleExp");
    let single = row.i("nSingleBattleExp");
    let radius = row.i("nCampBattleRadius") as f64;
    let mut targets: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| {
            a.alive()
                && a.camp == src_camp
                && !a.info.npc()
                && dist(a.position_at(now), v_pos) <= radius
        })
        .map(|a| a.id)
        .collect();
    targets.sort_unstable();
    let mut packets = Vec::new();
    if common > 0 && !targets.is_empty() {
        let share = common / targets.len() as i64;
        let rem = (common % targets.len() as i64) as usize;
        for (i, tid) in targets.into_iter().enumerate() {
            packets.extend(grant_battle_exp(
                ar,
                tid,
                share + i64::from(i < rem),
                now,
                Some(v_pos),
                false,
            ));
        }
    }
    packets.extend(grant_battle_exp(ar, src_id, single, now, Some(v_pos), true));
    packets
}
