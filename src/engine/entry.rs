//! Port of `server/battle_entry.py`: TankInfo / NotifySelfData snapshots.

use super::arena::Arena;
use super::data::{skill, RowExt};
use super::geometry::pyround;
use super::kits::slot_skill;
use super::num::ceil_i;
use super::protocol::{Packet, W};

/// `_tank_info(...)` (TankInfo).
#[allow(clippy::too_many_arguments)]
pub fn tank_info(
    obj: u32,
    acct: u32,
    name: &str,
    level: i64,
    camp: u8,
    pos: (f64, f64),
    hp: i64,
    max_hp: i64,
    mp: i64,
    max_mp: i64,
    shield: i64,
    battle_level: i64,
    battle_exp: i64,
    lives: i16,
) -> Vec<u8> {
    let raw = name.as_bytes();
    let mut w = W::default()
        .u32(obj)
        .u32(acct)
        .i16(pyround(pos.0) as i16)
        .i16(pyround(pos.1) as i16)
        .i32(hp as i32)
        .i32(max_hp as i32)
        .u8(0)
        .u8(camp)
        .u16(raw.len() as u16)
        .bytes(raw);
    if level == 6 {
        w = w
            .u16(1)
            .u32(15001)
            .u32((7u32 << 26) - 1 - obj)
            .u8(1)
            .u32(obj);
    } else {
        w = w.u16(0);
    }
    w.i16(lives)
        .u32(battle_exp as u32)
        .u8(battle_level as u8)
        .u8(level as u8)
        .i32(mp as i32)
        .i32(max_mp as i32)
        .i32(shield as i32)
        .done()
}

/// `actor_info(actor, now)`.
pub fn actor_info(ar: &Arena, id: u32, now: i64) -> Vec<u8> {
    let a = ar.a(id);
    tank_info(
        id,
        a.info.acct_id,
        &a.info.name,
        a.info.tank_level,
        a.camp,
        a.position_at(now),
        ceil_i(a.hp),
        ceil_i(a.max_hp),
        a.mp,
        a.stat_i("iMp"),
        ceil_i(ar.shield_amount(id, now)),
        a.info.battle_level.max(1),
        a.info.battle_exp,
        if super::pve::chapters::PveChapterRuntime::is_pve_map(ar)
            && ar.geometry.id != super::modes::world_boss::MAP
        {
            ar.pve_lives as i16
        } else {
            -1
        },
    )
}

/// `self_snapshot_packets(state, actor)` → S1550 (+ S1560 for out-of-range intervals).
pub fn self_snapshot_packets(ar: &Arena, id: u32, now: i64) -> Vec<Packet> {
    let a = ar.a(id);
    let k = a.kit;
    let mut skills: Vec<Vec<u8>> = Vec::new();
    for slot in [0u8, 1, 2, 3, 10] {
        let sid = slot_skill(a, slot);
        if a.info.tank_id == 10000095 && slot == 3 && sid == 370101 {
            continue;
        }
        if sid == 0 {
            continue;
        }
        let Some(row) = skill(sid as i64) else {
            continue;
        };
        let count = row.i("iStackCount") as i8;
        let mut body = W::default()
            .u32(sid)
            .u8(slot)
            .i8(count)
            .u32(0)
            .u32(0)
            .u32(0)
            .u32(0)
            .done();
        if a.cooldowns.contains_key(&slot) {
            let p = k.cooldown(ar, id, slot, false);
            body = p.body[..22].to_vec();
        }
        skills.push(body);
    }
    if let Some(guild_slot) = super::guild_combat::slot_body(ar, id, now) {
        skills.push(guild_slot);
    }
    let kda = ar
        .pk
        .as_ref()
        .and_then(|p| p.stats.get(&id))
        .map(|t| {
            [
                t[2].min(255) as u8,
                t[0].min(255) as u8,
                t[3].min(255) as u8,
            ]
        })
        .unwrap_or([0, 0, 0]);
    let interval = ar.fire_interval(id, now);
    let mut body = actor_info(ar, id, now);
    body.extend(
        W::default()
            .i16(interval.clamp(-32768, 32767) as i16)
            .i16(ar.speed(id, now) as i16)
            .u16(skills.len() as u16)
            .done(),
    );
    for s in skills {
        body.extend(s);
    }
    body.extend(W::default().u16(0).u8(kda[0]).u8(kda[1]).u8(kda[2]).done());
    let mut out = vec![Packet::new(1550, body)];
    if !(-32768..=32767).contains(&interval) {
        out.push(Packet::new(
            1560,
            W::default()
                .u32(a.info.acct_id)
                .u8(4)
                .i32(interval as i32)
                .done(),
        ));
    }
    out
}

// ---------------------------------------------------------------------------- PK entry

use super::arena::{Ev, Kind};
use super::geometry::point_at;
use super::protocol::{move_event, Scene};

/// PvP maps served by `entry_packets` (battle_entry.py PK branch).
pub const PK_ENTRY_MAPS: [i64; 22] = [
    1, 4, 7, 9, 10, 12, 14, 17, 18, 19, 20, 21, 30, 40, 34, 35, 36, 37, 50, 70, 169, 170,
];

/// `pk_rules.static_packets(arena)`: S1556 for every static/destructible map NPC.
pub fn static_packets(ar: &Arena) -> Vec<Packet> {
    let mut out = Vec::new();
    let npcs = ar
        .geometry
        .data
        .get("npcs")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for npc in npcs {
        if npc
            .get("script_only")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            continue;
        }
        let g = |k: &str| npc.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
        let ident = (3u32 << 26) | g("instance") as u32;
        if let Some(a) = ar.actors.get(&ident) {
            if a.alive() {
                out.push(super::map_objects::snapshot(ar, ident));
            }
            continue;
        }
        let body = W::default()
            .u32(ar.scene_id)
            .u32(ident)
            .u32(g("template") as u32)
            .i16(g("x") as i16)
            .i16(g("y") as i16)
            .i32(g("hp") as i32)
            .u8(g("camp") as u8)
            .i32(g("hp") as i32)
            .u32(0)
            .i32(0)
            .u16(0)
            .done();
        out.push(Packet::new(1556, body));
    }
    out
}

/// Live S1556 ObjInfo snapshot for any non-map_object NPC (Robo, Mascot, Totem, Cow, Tower, Cart, Tornado, PvE NPC).
pub fn npc_snapshot(ar: &Arena, id: u32, now: i64) -> Packet {
    let a = ar.a(id);
    let tpl = a.info.int("npc_template") as u32;
    let pos = a.position_at(now);
    let (hp, max_hp) =
        if a.info.flag("cow_object") || a.info.flag("electric_tower") || a.info.flag("tornado") {
            (-1i32, -1i32)
        } else {
            (ceil_i(a.hp) as i32, ceil_i(a.max_hp) as i32)
        };
    let owner = a.info.int("owner").max(0) as u32;
    let shield = ceil_i(
        a.shields
            .iter()
            .filter(|s| s.expires_ms > now)
            .map(|s| s.remaining)
            .sum(),
    ) as i32;
    let body = W::default()
        .u32(ar.scene_id)
        .u32(id)
        .u32(tpl)
        .i16(pyround(pos.0) as i16)
        .i16(pyround(pos.1) as i16)
        .i32(hp)
        .u8(a.camp)
        .i32(max_hp)
        .u32(owner)
        .i32(shield)
        .u16(0)
        .done();
    Packet::new(1556, body)
}

fn intro_locks(ar: &Arena, now: i64) -> Vec<Packet> {
    let mut out = Vec::new();
    let Some(pk) = ar.pk.as_ref() else { return out };
    let remaining = pk.intro_until - now;
    if remaining > 0 {
        for (actor, a, b, c) in &pk.intro_buffs {
            for (template, ident) in [(50353u32, *a), (336302, *b), (4083, *c)] {
                out.push(Packet::new(
                    1558,
                    W::default()
                        .u32(*actor)
                        .u32(template)
                        .u32(ident)
                        .u8(1)
                        .u32(*actor)
                        .u32(remaining as u32)
                        .done(),
                ));
            }
        }
    }
    out
}

/// `entry_packets(state, arena, viewer)` for PvP maps. `unix_secs` = `int(time.time())`.
pub fn entry_packets(ar: &Arena, viewer: u32, now: i64, unix_secs: i64) -> Vec<Packet> {
    if super::pve::chapters::PveChapterRuntime::is_pve_map(ar)
        || ar.geometry.id == super::modes::world_boss::MAP
    {
        let begin = ar.pk.as_ref().map_or(now, |p| p.begin);
        let end = ar.pk.as_ref().map_or(now, |p| p.end);
        // `pve_rules.entry_packets` deliberately preserves the negative intro
        // countdown (Python floor division) in S1586 until the run begins.
        // World Boss (`battle_entry.py:143-144`) computes `1800 - max(0, (end - now) // 1000)`.
        let elapsed = if ar.geometry.id == super::modes::world_boss::MAP {
            1800 - (end - now).div_euclid(1000).max(0)
        } else {
            (now - begin).div_euclid(1000)
        };
        let mut out = vec![Packet::new(
            1586,
            W::default().u32((unix_secs - elapsed) as u32).u8(0).done(),
        )];
        out.extend(self_snapshot_packets(ar, viewer, now));
        out.push(Packet::new(1551, W::default().u16(0).done()));
        out.extend(static_packets(ar));
        out.extend(
            super::pk::score_packets(ar)
                .into_iter()
                .filter(|p| p.mid == 1561),
        );
        out.extend(intro_locks(ar, now));
        return out;
    }
    let others_ids: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| a.id != viewer && !a.info.npc())
        .map(|a| a.id)
        .collect();
    let mut others = W::default().u16(others_ids.len() as u16).done();
    for o in others_ids {
        others.extend(actor_info(ar, o, now));
    }
    let begin = ar.pk.as_ref().map_or(now, |p| p.begin);
    let elapsed = ((now - begin) / 1000).max(0);
    let mut out = vec![Packet::new(
        1586,
        W::default().u32((unix_secs - elapsed) as u32).u8(0).done(),
    )];
    out.extend(self_snapshot_packets(ar, viewer, now));
    out.push(Packet::new(1551, others));
    out.extend(static_packets(ar));
    let mut flags = Vec::new();
    if matches!(ar.geometry.id, 7 | 9 | 10 | 37 | 170) {
        if let Some(ref occ) = ar.modes.occupy {
            flags.push(occ.snapshot(now));
        }
    }
    if matches!(ar.geometry.id, 35 | 40) {
        if let Some(ref portals) = ar.modes.portals {
            flags.push(portals.snapshot());
        }
    }
    if matches!(ar.geometry.id, 30 | 40) {
        if let Some(ref death) = ar.modes.death {
            let intro_until = ar.pk.as_ref().map_or(0, |p| p.intro_until);
            if death.round_phase == super::modes::death::RoundPhase::Playing && now < intro_until {
                flags.push(death.round_packet(ar));
            }
        }
    }
    if matches!(ar.geometry.id, 30 | 40) {
        out.extend(super::pk::score_packets(ar));
        out.extend(flags);
    } else {
        out.extend(flags);
        out.extend(super::pk::score_packets(ar));
    }
    out.extend(intro_locks(ar, now));
    out
}

/// `(changed before, changed after)` extra `_cooldown(slot, True)` packets that
/// `resume_packets` sends for the viewer's own tank.
fn resume_changed(tank: i64, slot: u8) -> (bool, bool) {
    let before = (matches!(slot, 1 | 2) && matches!(tank, 10000056 | 10000001))
        || (matches!(slot, 0 | 2) && tank == 10000033)
        || (matches!(slot, 0 | 1 | 2) && tank == 10000094)
        || (slot == 0 && tank == 10000008)
        || (matches!(slot, 0 | 2) && matches!(tank, 10000048 | 10000051))
        || (slot == 0 && matches!(tank, 10000063 | 10000069 | 10000105))
        || (slot == 10 && matches!(tank, 10000112 | 10000073 | 10000050))
        || (matches!(slot, 1 | 10) && tank == 10000090)
        || (slot == 1 && matches!(tank, 10000035 | 10000059 | 10000079))
        || (slot == 0 && tank == 10000104)
        || (slot == 0 && matches!(tank, 10000095 | 10000108))
        || ((slot == 0 && matches!(tank, 10000036 | 10000075))
            || (slot == 1 && matches!(tank, 10000066 | 10000075)));
    let after = [
        (slot == 0 && matches!(tank, 10000096 | 10000101))
            || (matches!(slot, 2 | 10) && tank == 10000099)
            || (matches!(slot, 0 | 2 | 10) && tank == 10000064)
            || (slot == 2 && tank == 10000102),
        (slot == 0 && tank == 10000062) || (matches!(slot, 0 | 1 | 2 | 10) && tank == 10000082),
        (slot == 0 && tank == 10000044) || tank == 10000061 || (slot == 1 && tank == 10000070),
        [
            10000092, 10000093, 10000087, 10000084, 10000109, 10000110, 10000114, 10000083,
            10000098, 10000106, 10000054, 10000057, 10000080, 10000091, 10000115, 10000055,
            10000116, 10000117,
        ]
        .contains(&tank),
    ];
    (before, after.iter().any(|x| *x))
}

const MP_TANKS: [i64; 24] = [
    10000033, 10000008, 10000112, 10000073, 10000085, 10000058, 10000104, 10000066, 10000075,
    10000078, 10000102, 10000064, 10000081, 10000060, 10000062, 10000044, 10000093, 10000084,
    10000108, 10000110, 10000114, 10000111, 10000055, 10000113,
];

/// `battle_persistence.resume_packets(arena, viewer)`: recreate ongoing scene state.
pub fn resume_packets(ar: &Arena, viewer: u32, now: i64) -> Vec<Packet> {
    let mut packets = Vec::new();
    if ar.pk.as_ref().map_or(false, |p| p.finished) {
        if ar.geometry.id == super::modes::world_boss::MAP {
            let acct = ar.actors.get(&1).map(|a| a.info.acct_id).unwrap_or(0);
            return vec![Packet::new(
                1707,
                W::default()
                    .u32(0)
                    .u32(ar.scene_id)
                    .u32(acct)
                    .u32(1)
                    .u32(0)
                    .done(),
            )];
        }
        if let Some(pve) = ar.modes.pve.as_ref() {
            let won = ar.pk.as_ref().is_some_and(|p| p.winner == 1);
            let elapsed = ar.pk.as_ref().map_or(0, |p| p.elapsed.max(0) as u32);
            return vec![
                pve.run.reward_packet(won),
                pve.run.settlement_packet(ar, pve.player_id, elapsed, won),
            ];
        }
        return vec![super::pk::settlement(ar, false)];
    }
    if ar.pk.is_some() {
        for drop in &ar.modes.map_drops {
            packets.push(super::map_objects::item_packet(ar.scene_id, drop));
        }
        if let Some(wb) = ar.modes.world_boss.as_ref() {
            for drop in &wb.drops {
                packets.push(super::map_objects::item_packet(
                    ar.scene_id,
                    &super::map_objects::MapDrop {
                        id: drop.id,
                        template: drop.template,
                        pos: drop.pos,
                    },
                ));
            }
        }
    }
    if matches!(ar.geometry.id, 30 | 40) {
        if let Some(death) = ar.modes.death.as_ref() {
            if death.round_phase == super::modes::death::RoundPhase::Result {
                let remaining = (death.round_reset_at - now).max(0) as u32;
                for &(owner, ident, template) in &death.result_locks {
                    packets.push(Packet::new(
                        1558,
                        W::default()
                            .u32(owner)
                            .u32(template)
                            .u32(ident)
                            .u8(1)
                            .u32(owner)
                            .u32(remaining)
                            .done(),
                    ));
                }
            }
        }
    }
    let mut thrown = std::collections::HashSet::new();
    for e in &ar.pending {
        let Ev::Actor(_, Kind::Custom(kind, data)) = &e.ev else {
            continue;
        };
        if kind != "superman_landing" {
            continue;
        }
        let Some(tid) = data
            .get("target")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32)
        else {
            continue;
        };
        let Some(t) = ar.actors.get(&tid) else {
            continue;
        };
        let tgen = data
            .get("target_generation")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32);
        let Some(m_arr) = data.get("motion").and_then(|v| v.as_array()) else {
            continue;
        };
        if m_arr.len() != 4 {
            continue;
        }
        let cm = (
            (
                m_arr[0][0].as_f64().unwrap_or(0.0),
                m_arr[0][1].as_f64().unwrap_or(0.0),
            ),
            (
                m_arr[1][0].as_f64().unwrap_or(0.0),
                m_arr[1][1].as_f64().unwrap_or(0.0),
            ),
            m_arr[2].as_i64().unwrap_or(0),
            m_arr[3].as_i64().unwrap_or(0),
        );
        if t.alive() && Some(t.generation) == tgen && t.motion == Some(cm) && cm.3 > now {
            thrown.insert(tid);
        }
    }
    for a in ar.actors.values() {
        if a.info.npc() && !a.info.flag("map_object") && a.alive() {
            packets.push(npc_snapshot(ar, a.id, now));
        }
    }
    for a in ar.actors.values() {
        if a.info.npc() && !a.alive() {
            continue;
        }
        let id = a.id;
        if !a.alive() && !a.info.npc() && (!matches!(ar.geometry.id, 30 | 40) || id == viewer) {
            let due = if a.respawn_at != 0 {
                a.respawn_at
            } else {
                ar.pending
                    .iter()
                    .find_map(|e| match &e.ev {
                        Ev::Actor(o, Kind::Respawn(_)) if *o == id => Some(e.due),
                        _ => None,
                    })
                    .unwrap_or(now)
            };
            packets.push(if matches!(ar.geometry.id, 30 | 40) {
                Packet::new(1588, vec![]).private(id)
            } else {
                Packet::new(
                    1553,
                    W::default()
                        .u32(a.info.acct_id)
                        .i32((due - now).max(0) as i32)
                        .done(),
                )
            });
        }
        let skip_cd = a.info.flag("robo")
            || a.info.flag("base_robot")
            || a.info.flag("map_spider")
            || a.info.flag("pve_npc");
        if !skip_cd {
            let tank = a.info.tank_id;
            for slot in a.cooldowns.keys().copied() {
                let (before, after) = if id == viewer {
                    resume_changed(tank, slot)
                } else {
                    (false, false)
                };
                if before {
                    packets.push(a.kit.cooldown(ar, id, slot, true));
                }
                packets.push(a.kit.cooldown(ar, id, slot, false));
                if after {
                    packets.push(a.kit.cooldown(ar, id, slot, true));
                }
            }
        }
        let beam = a.kit.bot_beam_angles(ar, id, now);
        if let Some((angle, _)) = beam {
            let start = a.position_at(now);
            packets.push(Packet::new(
                1603,
                W::default()
                    .u32(id)
                    .i16(pyround(start.0 + 2000.0 * angle.cos()) as i16)
                    .i16(pyround(start.1 + 2000.0 * angle.sin()) as i16)
                    .done(),
            ));
        }
        for ((owner, template), (ident, end)) in &ar.active_buffs {
            if *owner == id && *end > now {
                let duration = if *end == i64::MAX {
                    0xffff_ffffu32
                } else {
                    (end - now) as u32
                };
                packets.push(Packet::new(
                    1558,
                    W::default()
                        .u32(*owner)
                        .u32(*template as u32)
                        .u32(*ident)
                        .u8(a.buff_stacks.get(template).copied().unwrap_or(1) as u8)
                        .u32(a.buff_sources.get(template).copied().unwrap_or(0))
                        .u32(duration)
                        .done(),
                ));
            }
        }
        if let Some((_, goal)) = beam {
            let start = a.position_at(now);
            packets.push(Packet::new(
                1603,
                W::default()
                    .u32(id)
                    .i16(pyround(start.0 + 2000.0 * goal.cos()) as i16)
                    .i16(pyround(start.1 + 2000.0 * goal.sin()) as i16)
                    .done(),
            ));
        }
        if !a.info.npc() {
            packets.push(Packet::new(
                1560,
                W::default()
                    .u32(a.info.acct_id)
                    .u8(1)
                    .i32(ar.speed(id, now) as i32)
                    .done(),
            ));
            packets.push(Packet::new(
                1560,
                W::default()
                    .u32(a.info.acct_id)
                    .u8(4)
                    .i32(ar.fire_interval(id, now) as i32)
                    .done(),
            ));
            if MP_TANKS.contains(&a.info.tank_id) {
                packets.push(
                    Scene {
                        mp: vec![W::default().u32(id).i32(a.mp as i32).done()],
                        ..Default::default()
                    }
                    .packet(),
                );
            }
        }
        if let Some(m) = a.motion.filter(|m| m.3 > now) {
            let start = a.position_at(now);
            let (dest, end) = (m.1, m.3);
            let speed =
                pyround(super::geometry::dist(start, dest) * 1000.0 / (end - now) as f64).max(1);
            if thrown.contains(&id) {
                packets.push(Packet::new(
                    1578,
                    W::default()
                        .u32(id)
                        .i16(pyround(start.0) as i16)
                        .i16(pyround(start.1) as i16)
                        .i16(pyround(dest.0) as i16)
                        .i16(pyround(dest.1) as i16)
                        .u32((end - now) as u32)
                        .u8(0)
                        .done(),
                ));
            } else {
                let kind = if ar.pk.is_some() && id != viewer && a.motion_kind == 0 {
                    3
                } else {
                    a.motion_kind
                };
                packets.push(
                    Scene {
                        moves: vec![move_event(dest, speed, kind, id)],
                        ..Default::default()
                    }
                    .packet(),
                );
            }
        }
    }
    let viewer_camp = ar.a(viewer).camp;
    for body in ar.objects.values() {
        let raw: Vec<u8> = (0..body.len())
            .step_by(2)
            .filter_map(|i| u8::from_str_radix(&body[i..i + 2], 16).ok())
            .collect();
        if raw.len() < 17 {
            continue;
        }
        let template = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
        let camp = raw[16];
        if ![307211, 376401, 358301].contains(&template) || camp == viewer_camp {
            let mut b = ar.scene_id.to_le_bytes().to_vec();
            b.extend(raw);
            packets.push(Packet::new(1556, b));
        }
    }
    for e in &ar.pending {
        match &e.ev {
            Ev::Actor(owner, Kind::Custom(kind, data)) => {
                if let Some(a) = ar.actors.get(owner) {
                    packets.extend(a.kit.resume_event(ar, *owner, kind, data, now));
                }
            }
            Ev::Actor(owner, Kind::Flight(f)) => {
                if f.kind != "bullet" || f.finish <= now {
                    continue;
                }
                let position = if f.target.is_some() {
                    f.pos
                } else {
                    point_at(
                        f.start,
                        f.end,
                        ((now - f.begin) as f64 / (f.finish - f.begin) as f64).clamp(0.0, 1.0),
                    )
                };
                packets.push(
                    Scene {
                        fires: vec![W::default()
                            .u32(f.id)
                            .u32(*owner)
                            .i16(pyround(position.0) as i16)
                            .i16(pyround(position.1) as i16)
                            .i16(pyround(f.end.0) as i16)
                            .i16(pyround(f.end.1) as i16)
                            .i16(f.speed as i16)
                            .u32(f.template as u32)
                            .done()],
                        ..Default::default()
                    }
                    .packet(),
                );
            }
            _ => {}
        }
    }
    for a in ar.actors.values() {
        packets.extend(a.kit.resume_presentations(ar, a.id, viewer, now));
    }
    if ar.geometry.id == super::modes::world_boss::MAP {
        packets.extend(super::modes::world_boss::resume(ar, now));
    }
    packets
}
