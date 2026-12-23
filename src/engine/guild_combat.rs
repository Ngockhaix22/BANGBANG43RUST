//! Port of `d:\BANGBANG\server\guild_combat.py`: frozen active Guild skills (slot 4),
//! weaken debuff factor, stealth break, and active casts (1100..3300).

use super::arena::{Arena, Dmg, Kind};
use super::bot::team_visible;
use super::data::{buff, skill, RowExt};
use super::geometry::{dist, pyround, rect_contact, P};
use super::loadouts::{eligible, military_cooldown_rate};
use super::melee::{aimed, prepare_displacement};
use super::num::{d, dl, ds, to_f64, Dec, School};
use super::protocol::{move_event, props, skill_event, stop_move, Packet, Packets, Scene, W};
use serde_json::{json, Value};

pub fn passive_buff(template: i64) -> bool {
    (500101..=508109).contains(&template)
}

pub fn weaken_buff(template: i64) -> bool {
    (510801..=510839).contains(&template)
}

/// `guild_combat.weaken_factor(actor, attributes, now)`.
pub fn weaken_factor(ar: &Arena, id: u32, attributes: &[i64], now: i64) -> Dec {
    let buffs: Vec<i64> = ar.a(id).buff_started.keys().copied().collect();
    if buffs.is_empty() {
        return Dec::ONE;
    }
    let mut factor = Dec::ONE;
    for b in buffs {
        if !weaken_buff(b) || !ar.has_buff(id, b, now) {
            continue;
        }
        if let Some(row) = buff(b) {
            if attributes.contains(&row.i("nTypeParam")) {
                let m = (Dec::ONE + row.dec("fEffectValA")).max(Dec::ZERO);
                factor *= m;
            }
        }
    }
    factor
}

/// Returns `(group, level, skill)` of the actor's active guild skill (slot `"1"`), if eligible.
pub fn active(ar: &Arena, id: u32) -> Option<(i64, i64, i64)> {
    let a = ar.a(id);
    if !eligible(a) {
        return None;
    }
    let item = a.info.guild.as_object()?.get("1")?;
    Some((
        item.get("group")?.as_i64()?,
        item.get("level")?.as_i64()?,
        item.get("skill")?.as_i64()?,
    ))
}

/// `guild_combat.command(build)`: packed `(group << 4) | level` for room/loadout packets.
pub fn command(guild: &Value) -> u32 {
    let Some(item) = guild.as_object().and_then(|g| g.get("1")) else {
        return 0;
    };
    let group = item.get("group").and_then(|v| v.as_u64()).unwrap_or(0);
    let level = item.get("level").and_then(|v| v.as_u64()).unwrap_or(0);
    ((group << 4) | level) as u32
}

pub fn guild_ready_at(ar: &Arena, id: u32) -> i64 {
    ar.a(id).info.int("_guild_ready_at")
}

pub fn set_guild_ready_at(ar: &mut Arena, id: u32, ready_at: i64) {
    ar.am(id)
        .info
        .extra
        .insert("_guild_ready_at".into(), json!(ready_at));
}

/// `guild_combat.slot(actor, now)` -> 22-byte props body for slot 4.
pub fn slot_body(ar: &Arena, id: u32, now: i64) -> Option<Vec<u8>> {
    let (group, _, mut sid) = active(ar, id)?;
    let mut end = guild_ready_at(ar, id);
    if group == 2750 && ar.has_buff(id, 511201, now) {
        sid = 511210;
        end = ar.a(id).buff_started.get(&511201).copied().unwrap_or(now) + 1000;
    }
    Some(props(sid as u32, 4, -1, end.max(0) as u64, 0))
}

/// `guild_combat.notify(actor, now, changed)`.
pub fn notify(ar: &Arena, id: u32, now: i64, changed: bool) -> Packets {
    let Some(body) = slot_body(ar, id, now) else {
        return vec![];
    };
    if changed && id == 1 {
        vec![Packet::new(1579, body)]
    } else {
        let mut full = body;
        full.extend(W::default().u32(id).done());
        vec![Packet::new(1572, full)]
    }
}

fn has_line(ar: &Arena, id: u32, target: u32, now: i64) -> bool {
    let start = ar.a(id).position_at(now);
    let end = ar.a(target).position_at(now);
    let excl: Vec<_> = ar.a(target).map_rect.into_iter().collect();
    if ar
        .geometry
        .wall_contact(start, end, 0.0, &excl, false)
        .is_some()
    {
        return false;
    }
    let water = ar.water_rects(now);
    rect_contact(start, end, &water, 0.0).is_none()
}

fn target_for(ar: &Arena, id: u32, ident: u32, radius: f64, now: i64) -> Option<u32> {
    let camp = ar.a(id).camp;
    let t = ar.actors.get(&ident)?;
    if !t.alive() || t.camp == camp || ar.is_untargetable(ident) {
        return None;
    }
    if dist(ar.a(id).position_at(now), t.position_at(now)) > radius {
        return None;
    }
    if !has_line(ar, id, ident, now) || !team_visible(ar, id, ident, now) {
        return None;
    }
    Some(ident)
}

pub(crate) fn nearby(
    ar: &Arena,
    id: u32,
    radius: f64,
    now: i64,
    allies: bool,
    tanks_only: bool,
) -> Vec<u32> {
    let camp = ar.a(id).camp;
    let start = ar.a(id).position_at(now);
    ar.actors
        .values()
        .filter(|a| {
            a.alive()
                && (a.camp == camp) == allies
                && (!tanks_only || !a.info.npc())
                && if allies {
                    !ar.in_stasis(a.id)
                } else {
                    ar.is_area_targetable(a.id)
                }
                && dist(start, a.position_at(now)) <= radius
                && has_line(ar, id, a.id, now)
        })
        .map(|a| a.id)
        .collect()
}

fn mobile_npc(ar: &Arena, id: u32) -> bool {
    let a = ar.a(id);
    a.info.npc()
        && ![
            "map_object",
            "map_turret",
            "totem",
            "cow",
            "bomb_cart",
            "base_main",
        ]
        .iter()
        .any(|k| a.info.flag(k))
        && a.stat_i("iSpeed") > 0
}

/// `guild_combat.break_stealth(actor, now)`.
pub fn break_stealth(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let mut out = Vec::new();
    for b in [510501i64, 510510] {
        if ar.has_buff(id, b, now) {
            out.extend(ar.remove_buff(id, b, now, false));
        }
    }
    out
}

/// Version of the Guild stealth before a cast, for `reveal_after_cast`.
pub fn stealth_version(ar: &Arena, id: u32) -> Option<i64> {
    ar.a(id).buff_versions.get(&510501).copied()
}

/// Shooting or casting reveals a tank under Guild stealth; a stealth that this very cast
/// started (`before` differs) stays.
pub fn reveal_after_cast(ar: &mut Arena, id: u32, before: Option<i64>, now: i64) -> Packets {
    if before.is_some() && ar.has_buff(id, 510501, now) && stealth_version(ar, id) == before {
        return break_stealth(ar, id, now);
    }
    vec![]
}

/// `guild_combat.extra_shots(actor, flight, now)`:
/// - `510401` (Tán Xạ / group 1900): fires 2 extra spread bullets at -15° and +15°.
/// - `510301` (Liên Xạ / group 1800): queues 2 extra burst bullets at +100ms and +200ms.
pub fn extra_shots(ar: &mut Arena, id: u32, flight: &super::arena::Flight, now: i64) -> Packets {
    let mode = if ar.has_buff(id, 510401, now) {
        105u8
    } else if ar.has_buff(id, 510301, now) {
        106u8
    } else {
        return vec![];
    };
    if !ar.a(id).alive() || ar.a(id).info.npc() {
        return vec![];
    }
    if !flight.basic
        || flight.proc_
        || flight.reflected
        || flight.target.is_some()
        || !flight.hits.is_empty()
        || flight.template == 386100
    {
        return vec![];
    }
    let tank_id = ar.a(id).info.tank_id;
    let base_bullet = super::data::table_row("TankBaseTemplate_table.xml", &[("nTankId", tank_id)])
        .map(|r| r.i("nBullet"))
        .unwrap_or(0);
    if flight.template != base_bullet {
        return vec![];
    }
    let buff_templates: Vec<i64> = ar.a(id).buff_started.keys().copied().collect();
    for tpl in buff_templates {
        if matches!(tpl, 203 | 204 | 510301 | 510401) || !ar.has_buff(id, tpl, now) {
            continue;
        }
        if let Some(row) = buff(tpl) {
            if matches!(row.i("nEffectType"), 24 | 25 | 52) {
                return vec![];
            }
        }
    }
    let key_json = json!([
        flight.attack_key.0,
        flight.attack_key.1,
        flight.attack_key.2,
        flight.attack_key.3
    ]);
    if ar.a(id).info.extra.get("_guild_shot_key") == Some(&key_json) {
        return vec![];
    }
    ar.am(id)
        .info
        .extra
        .insert("_guild_shot_key".into(), key_json);
    let gen = ar.a(id).generation;
    let mut packets = Vec::new();
    for i in [1i64, 2] {
        let mut extra = flight.clone();
        extra.id = ar.new_id(2);
        extra.hits.clear();
        extra.source_generation = gen;
        if mode == 105 {
            let base_ang = (flight.end.1 - flight.start.1).atan2(flight.end.0 - flight.start.0);
            let ang = base_ang + (if i == 1 { -15.0f64 } else { 15.0f64 }).to_radians();
            let length = dist(flight.start, flight.end);
            extra.end = (
                pyround(flight.start.0 + length * ang.cos()) as f64,
                pyround(flight.start.1 + length * ang.sin()) as f64,
            );
            packets.extend(super::map_objects::launch_extra(ar, id, extra, now));
        } else {
            ar.q(id, now + i * 100, Kind::MapAmmoShot(Box::new(extra)));
        }
    }
    packets
}

/// `guild_combat.cast(actor, dest, ident, now)`.
pub fn cast(ar: &mut Arena, id: u32, dest: P, ident: u32, now: i64) -> Packets {
    let Some((group, _, sid)) = active(ar, id) else {
        return vec![];
    };
    if !ar.a(id).alive() || ar.in_stasis(id) {
        return vec![];
    }
    if ar.a(id).ext.dracula_ritual.is_some() || ar.a(id).ext.caocao_hostage.is_some() {
        return vec![];
    }
    if group == 2750 && ar.has_buff(id, 511201, now) {
        let started = ar.a(id).buff_started.get(&511201).copied().unwrap_or(now);
        if now < started + 1000 {
            return vec![];
        }
        let mut packets = Vec::new();
        for b in [511201, 511202, 511203, 511204] {
            packets.extend(ar.remove_buff(id, b, now, false));
        }
        packets.extend(notify(ar, id, now, true));
        return packets;
    }
    if now < guild_ready_at(ar, id) {
        return vec![];
    }
    if group != 2300 && (ar.blocked(id, "attack", now) || ar.skill_sealed(id, 4, now)) {
        return vec![];
    }
    let Some(row) = skill(sid) else {
        return vec![];
    };
    let target = if matches!(group, 2000 | 2400 | 3200) {
        let Some(tid) = target_for(ar, id, ident, row.i("iRange") as f64, now) else {
            return vec![];
        };
        if group == 3200 && ar.a(tid).info.npc() && !mobile_npc(ar, tid) {
            return vec![];
        }
        Some(tid)
    } else {
        None
    };
    if group == 3000 && ar.blocked(id, "move", now) {
        return vec![];
    }
    let cdr = military_cooldown_rate(ar.a(id));
    let cd = pyround(to_f64(
        row.dec("iCoolTime") * (Dec::ONE + cdr).max(Dec::ZERO),
    ))
    .max(0);
    set_guild_ready_at(ar, id, now + cd);

    let start = ar.a(id).position_at(now);
    let ev_dest = match target {
        Some(tid) => ar.a(tid).position_at(now),
        None if group == 3000 => dest,
        None => start,
    };
    let ready_flag = u8::from(row.i("iReadyTime") > 0);
    let mut packets = vec![Scene {
        skills: vec![skill_event(
            sid as u32,
            start,
            ev_dest,
            target.unwrap_or(id),
            id,
            ready_flag,
        )],
        ..Default::default()
    }
    .packet()];

    let effect = row.i("fEffect");
    match group {
        1100 => {
            for ally in nearby(ar, id, 192.0, now, true, true) {
                let heal = ar.a(ally).max_hp * dl(".15");
                packets.extend(ar.restore_hp(ally, heal, now));
                packets.extend(ar.b(id, 510110, now, Some(ally)));
            }
        }
        1500 => {
            if let Some(sh) = buff(effect) {
                let amt = sh.dec("fEffectValA") + sh.dec("fFixParam") * ar.a(id).max_hp;
                packets.extend(ar.add_shield(id, effect, amt, now, None, None));
            }
        }
        1800 | 1900 => {
            packets.extend(ar.b(id, effect, now, None));
        }
        2000 => {
            if let Some(tid) = target {
                packets.extend(ar.b(id, effect, now, Some(tid)));
                packets.extend(ar.b(id, 510610, now, Some(tid)));
                if ar.has_buff(tid, effect, now) {
                    let tgen = ar.a(tid).generation;
                    let bver = ar.a(tid).buff_versions.get(&effect).copied().unwrap_or(0);
                    let sgen = ar.a(id).generation;
                    let raw = (ar.a(tid).max_hp * dl(".03")).normalize().to_string();
                    for tick in 1..=5i64 {
                        ar.q(
                            id,
                            now + 1000 * tick,
                            Kind::Custom(
                                "guild_bleed".into(),
                                json!([tid, tgen, effect, bver, sgen, raw]),
                            ),
                        );
                    }
                }
            }
        }
        2300 => {
            packets.extend(ar.cleanse(id, now));
            packets.extend(ar.b(id, 510711, now, None));
            packets.extend(ar.b(id, 510720, now, None));
        }
        2400 => {
            if let Some(tid) = target {
                for b in [effect, effect + 10, effect + 20, effect + 30, 510841] {
                    packets.extend(ar.b(id, b, now, Some(tid)));
                }
            }
        }
        2600 => {
            packets.extend(ar.b(id, 510901, now, None));
            packets.extend(ar.b(id, 510911, now, None));
        }
        2700 => {
            packets.extend(ar.b(id, 511101, now, None));
            packets.extend(ar.b(id, 511111, now, None));
            for enemy in nearby(ar, id, 240.0, now, false, false) {
                if !ar.cc_immune(enemy, now, false) && !ar.effect_blocked(enemy) {
                    let (origin, stopped) = prepare_displacement(ar, enemy, now, true, false);
                    packets.extend(stopped);
                    let len = dist(start, origin);
                    let end = if len > 0.0 {
                        (
                            pyround(start.0 + (origin.0 - start.0) * (1.0 + 240.0 / len)) as f64,
                            pyround(start.1 + (origin.1 - start.1) * (1.0 + 240.0 / len)) as f64,
                        )
                    } else {
                        (origin.0 + 240.0, origin.1)
                    };
                    let dur = ar.set_motion(enemy, origin, end, 720, now, 1, false);
                    ar.am(enemy).forced_until = now + dur;
                    if let Some((_, dest_p, _, _)) = ar.a(enemy).motion {
                        packets.push(
                            Scene {
                                moves: vec![move_event(dest_p, 720, 1, enemy)],
                                ..Default::default()
                            }
                            .packet(),
                        );
                    }
                }
                packets.extend(ar.b(id, 511113, now, Some(enemy)));
            }
        }
        2750 => {
            for b in [511201, 511202, 511203, 511204] {
                packets.extend(ar.b(id, b, now, None));
            }
            let sgen = ar.a(id).generation;
            ar.q(
                id,
                now + 3000,
                Kind::Custom("guild_stasis_end".into(), json!([sgen])),
            );
        }
        2900 => {
            packets.extend(ar.b(id, 510501, now, None));
            packets.extend(ar.b(id, 510510, now, None));
        }
        3000 => {
            let bdest = ar.blink_destination(id, start, aimed(start, dest, 288.0, false));
            let sgen = ar.a(id).generation;
            ar.q(
                id,
                now + 50,
                Kind::Custom("guild_blink".into(), json!([sgen, bdest.0, bdest.1])),
            );
        }
        3100 => {
            for enemy in nearby(ar, id, 192.0, now, false, true) {
                let missing = (ar.a(enemy).max_hp - ar.a(enemy).hp).max(Dec::ZERO) * dl(".2");
                let mut opt = Dmg::to(enemy);
                opt.school = School::True;
                let (pkts, _) = ar.damage(id, missing, now, opt);
                packets.extend(pkts);
            }
        }
        3200 => {
            if let Some(tid) = target {
                packets.extend(ar.b(id, 511501, now, Some(tid)));
                if !ar.a(tid).info.npc() {
                    packets.extend(ar.b(id, 511511, now, Some(tid)));
                }
                let raw = if ar.a(tid).info.npc() {
                    d(2000)
                } else {
                    ar.a(tid).max_hp * dl(".05")
                };
                let mut opt = Dmg::to(tid);
                opt.school = School::True;
                let (pkts, _) = ar.damage(id, raw, now, opt);
                packets.extend(pkts);
            }
        }
        3300 => {
            if let Some(cd_e) = ar.am(id).cooldowns.get_mut(&1) {
                *cd_e = (*cd_e - 10000).max(now);
            }
            if ar.a(id).cooldowns.contains_key(&1) {
                let k = ar.a(id).kit;
                packets.push(k.cooldown(ar, id, 1, false));
            }
        }
        _ => {}
    }

    packets.extend(notify(ar, id, now, group == 2750));
    packets
}

/// `guild_combat.event(actor, now, kind, data)`.
pub fn handle_event(ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
    match kind {
        "guild_bleed" => {
            let tid = data.get(0).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let tgen = data.get(1).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let b_id = data.get(2).and_then(|v| v.as_i64()).unwrap_or(0);
            let bver = data.get(3).and_then(|v| v.as_i64()).unwrap_or(0);
            let sgen = data.get(4).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let raw = ds(data.get(5).and_then(|v| v.as_str()).unwrap_or("0"));
            if let Some(t) = ar.actors.get(&tid) {
                if t.alive()
                    && t.generation == tgen
                    && t.buff_versions.get(&b_id).copied() == Some(bver)
                {
                    let mut opt = Dmg::to(tid);
                    opt.school = School::True;
                    opt.periodic = true;
                    opt.source_generation = Some(sgen);
                    return ar.damage(id, raw, now, opt).0;
                }
            }
            vec![]
        }
        "guild_blink" => {
            let sgen = data.get(0).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let dx = data.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0);
            let dy = data.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0);
            if ar.a(id).alive()
                && ar.a(id).generation == sgen
                && !ar.blocked(id, "move", now)
                && !ar.skill_sealed(id, 4, now)
            {
                let cur = ar.a(id).position_at(now);
                let landed = ar.blink_destination(id, cur, (dx, dy));
                ar.am(id).position = landed;
                ar.am(id).motion = None;
                return vec![stop_move(ar.scene_id, id, landed)];
            }
            vec![]
        }
        "guild_stasis_end" => {
            let sgen = data.get(0).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if ar.a(id).generation == sgen {
                notify(ar, id, now, true)
            } else {
                vec![]
            }
        }
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guild_command_packing() {
        let g = json!({ "1": { "group": 1100, "level": 5, "skill": 510105 } });
        assert_eq!(command(&g), (1100 << 4) | 5);
        assert_eq!(command(&Value::Null), 0);
        assert!(passive_buff(500101));
        assert!(weaken_buff(510810));
    }

    #[test]
    fn self_snapshot_includes_equipped_guild_slot_4() {
        use crate::engine::arena::{Arena, Info};
        use crate::engine::data::init_for_tests;
        use crate::engine::geometry::BattleMap;
        if !init_for_tests() {
            return;
        }
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        let conn =
            rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .expect("open test db");
        let map = BattleMap::load(&conn, 4).expect("load map 4");
        let spawn = map.spawn(1, 0, false);
        let mut ar = Arena::new(100, map, 7);
        let info = Info {
            acct_id: 1001,
            name: "Tester".into(),
            tank_id: 10000001,
            tank_level: 5,
            human: true,
            in_room: true,
            spawn_index: 0,
            guild: json!({ "1": { "group": 1900, "level": 1, "skill": 510901 } }),
            ..Default::default()
        };
        ar.spawn_actor(1, info, 1, spawn);
        ar.start_pk(1000, false);
        let pkts = crate::engine::entry::self_snapshot_packets(&ar, 1, 1000);
        let s1550 = pkts
            .iter()
            .find(|p| p.mid == 1550)
            .expect("S1550 snapshot present");
        let expected_prefix = [
            (510901u32).to_le_bytes()[0],
            (510901u32).to_le_bytes()[1],
            (510901u32).to_le_bytes()[2],
            (510901u32).to_le_bytes()[3],
            4u8,  // slot 4 ([Q] Guild active skill)
            0xFF, // count = -1 (unlimited charges, matches Python props default)
        ];
        assert!(
            s1550.body.windows(6).any(|w| w == expected_prefix),
            "S1550 must include equipped guild skill 510901 in slot 4 with count=-1"
        );
        let cast_pkts = cast(&mut ar, 1, spawn, 0, 5000);
        assert!(
            !cast_pkts.is_empty(),
            "Guild skill slot 4 cast must emit packets"
        );
        assert!(
            guild_ready_at(&ar, 1) > 5000,
            "Guild skill cast must arm cooldown"
        );
    }

    #[test]
    fn guild_stealth_breaks_when_the_tank_attacks() {
        use crate::engine::arena::{Arena, Info};
        use crate::engine::data::init_for_tests;
        use crate::engine::geometry::BattleMap;
        if !init_for_tests() {
            return;
        }
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        let conn =
            rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .expect("open test db");
        let shot = |slot: u8, to: P| {
            let mut v = 102u32.to_le_bytes().to_vec();
            v.extend(0u32.to_le_bytes());
            v.push(slot);
            v.extend((to.0 as i16).to_le_bytes());
            v.extend((to.1 as i16).to_le_bytes());
            v
        };
        for (slot, by_bot) in [(0u8, false), (1, false), (2, false), (10, false), (0, true)] {
            let map = BattleMap::load(&conn, 4).expect("load map 4");
            let spawn = map.spawn(1, 0, false);
            let mut ar = Arena::new(102, map, 7);
            let info = Info {
                acct_id: 1003,
                name: "TangHinh".into(),
                tank_id: 10000001,
                tank_level: 5,
                human: !by_bot,
                in_room: true,
                spawn_index: 0,
                guild: json!({ "1": { "group": 2900, "level": 1, "skill": 510501 } }),
                ..Default::default()
            };
            ar.spawn_actor(1, info, 1, spawn);
            ar.start_pk(1000, false);
            let dest = (spawn.0 + 200.0, spawn.1);
            if by_bot {
                // A bare test bot has no Guild loadout to cast from.
                let _ = ar.b(1, 510501, 5000, None);
                let _ = ar.b(1, 510510, 5000, None);
            } else {
                let _ = ar.handle(1, 503, &shot(4, spawn), 5000);
            }
            assert!(ar.has_buff(1, 510501, 5000), "slot {slot} bot {by_bot}: stealth must start");
            assert!(ar.has_buff(1, 510501, 5600), "no attack: still hidden");
            let out = if by_bot {
                crate::engine::bot::perform(&mut ar, 1, slot, dest, 0, 5600)
            } else {
                ar.handle(1, 503, &shot(slot, dest), 5600)
            };
            if out.is_empty() {
                assert!(ar.has_buff(1, 510501, 5600), "slot {slot} did nothing, stay hidden");
                assert_ne!(slot, 0, "the basic attack must fire");
                continue;
            }
            assert!(!ar.has_buff(1, 510501, 5600), "slot {slot} bot {by_bot} must reveal");
            assert!(!ar.has_buff(1, 510510, 5600));
        }
    }

    #[test]
    fn guild_tan_xa_fires_three_spread_bullets() {
        use crate::engine::arena::{Arena, Info, Shot};
        use crate::engine::data::init_for_tests;
        use crate::engine::geometry::BattleMap;
        if !init_for_tests() {
            return;
        }
        let src =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
        let conn =
            rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .expect("open test db");
        let map = BattleMap::load(&conn, 4).expect("load map 4");
        let spawn = map.spawn(1, 0, false);
        let mut ar = Arena::new(101, map, 7);
        let info = Info {
            acct_id: 1002,
            name: "TanXaTester".into(),
            tank_id: 10000001,
            tank_level: 5,
            human: true,
            in_room: true,
            spawn_index: 0,
            guild: json!({ "1": { "group": 1900, "level": 1, "skill": 510401 } }),
            ..Default::default()
        };
        ar.spawn_actor(1, info, 1, spawn);
        ar.start_pk(1000, false);
        let _ = cast(&mut ar, 1, spawn, 0, 5000);
        assert!(
            ar.has_buff(1, 510401, 5050),
            "510401 Tán Xạ buff must be active"
        );
        let dest = (spawn.0 + 300.0, spawn.1);
        let base_bullet =
            super::super::data::table_row("TankBaseTemplate_table.xml", &[("nTankId", 10000001)])
                .unwrap()
                .i("nBullet");
        let fire_pkts = ar.shoot(
            1,
            base_bullet,
            spawn,
            dest,
            5100,
            d(200),
            Shot {
                basic: true,
                ..Default::default()
            },
        );
        assert_eq!(
            fire_pkts.len(),
            3,
            "Tán Xạ (510401) must fire 1 primary + 2 spread bullets"
        );
    }
}
