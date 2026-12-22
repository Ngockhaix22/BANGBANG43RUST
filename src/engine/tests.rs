//! Engine integration tests on the real templates / maps of the shared database.

use super::arena::{Arena, Info};
use super::data::{init_for_tests, RowExt};
use super::geometry::BattleMap;
use super::num::{d, damage_amount, DamageArgs, Dec};
use super::protocol::Packet;

fn arena_19() -> Option<Arena> {
    if !init_for_tests() {
        return None;
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
    let conn =
        rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .ok()?;
    let map = BattleMap::load(&conn, 19)?;
    Some(Arena::new(7, map, 1))
}

fn info(acct: u32, tank: i64, human: bool) -> Info {
    Info {
        acct_id: acct,
        name: format!("p{}", acct),
        tank_id: tank,
        tank_level: 5,
        human,
        in_room: true,
        ..Default::default()
    }
}

fn hp_deltas(p: &[Packet], target: u32) -> Vec<i32> {
    p.iter()
        .filter(|x| x.mid == 1605)
        .filter(|x| u32::from_le_bytes([x.body[2], x.body[3], x.body[4], x.body[5]]) == target)
        .map(|x| i32::from_le_bytes([x.body[6], x.body[7], x.body[8], x.body[9]]))
        .collect()
}

fn c503(scene: u32, slot: u8, x: i16, y: i16) -> Vec<u8> {
    let mut v = scene.to_le_bytes().to_vec();
    v.extend(0u32.to_le_bytes());
    v.push(slot);
    v.extend(x.to_le_bytes());
    v.extend(y.to_le_bytes());
    v
}

#[test]
fn ironman_basic_attack_damage_matches_python_formula() {
    let Some(mut ar) = arena_19() else { return };
    let s1 = ar.geometry.spawn(1, 0, false);
    ar.spawn_actor(1, info(101, 10000001, true), 1, s1);
    ar.spawn_actor(2, info(102, 10000001, false), 2, (s1.0 + 200.0, s1.1));
    // Spawn shields (30% max HP) like on_spawn.
    let mut out = ar.dispatch_spawn_all(0);
    assert!(out.iter().any(|p| p.mid == 1558), "passive shield buff");
    let shield0 = ar.shield_amount(2, 0);
    assert_eq!(
        shield0,
        super::num::quantize(ar.a(2).max_hp * super::num::dl(".3"))
    );

    ar.clock_ms = 1000;
    let t = ar.a(2).position_at(1000);
    out = ar.handle(1, 503, &c503(7, 0, t.0 as i16, t.1 as i16), 1000);
    assert!(out.iter().any(|p| p.mid == 1564), "fire event");
    assert!(out.iter().any(|p| p.mid == 1572), "basic cooldown");
    let mut all = Vec::new();
    for now in (1020..=2000).step_by(20) {
        all.extend(ar.tick(now));
    }
    // The bullet hits the shield first: no HP change, shield reduced by the formula.
    let atk = ar.combat_stat(1, "iAttack", 1000);
    let armor = ar.combat_stat(2, "iArmor", 1000);
    let pen = ar.combat_stat(1, "iCentesis", 1000);
    let expected = damage_amount(
        atk,
        &DamageArgs {
            armor,
            penetration_flat: pen,
            ..Default::default()
        },
    );
    let shield1 = ar.shield_amount(2, 2000);
    assert_eq!(
        shield0 - shield1,
        expected,
        "shield absorbed exactly the V1 damage"
    );
    assert!(hp_deltas(&all, 2).is_empty());
}

#[test]
fn ironman_kit_skills_cooldowns_death_and_respawn() {
    let Some(mut ar) = arena_19() else { return };
    let s1 = ar.geometry.spawn(1, 0, false);
    ar.spawn_actor(1, info(101, 10000001, true), 1, s1);
    ar.spawn_actor(2, info(102, 10000001, false), 2, (s1.0 + 150.0, s1.1));
    super::pk::initialize(&mut ar, 0);
    ar.dispatch_spawn_all(0);
    let tpos = ar.a(2).position_at(0);
    // E: area object, then ticks of power*0.75 for 3s.
    ar.clock_ms = 100;
    let out = ar.handle(1, 503, &c503(7, 1, tpos.0 as i16, tpos.1 as i16), 100);
    assert!(out.iter().any(|p| p.mid == 1564));
    let e_cd = ar.a(1).cooldowns[&1];
    assert!(e_cd > 100);
    // Recast while on cooldown does nothing.
    assert!(ar
        .handle(1, 503, &c503(7, 1, tpos.0 as i16, tpos.1 as i16), 120)
        .iter()
        .all(|p| p.mid != 1572));
    let mut all = Vec::new();
    for now in (120..=5000).step_by(20) {
        all.extend(ar.tick(now));
    }
    assert!(all.iter().any(|p| p.mid == 1556), "E area object added");
    let before = ar.a(2).hp;
    // Strip the shield then keep hitting: HP must drop and eventually the bot dies & respawns.
    let mut now = 5000;
    let mut died = false;
    for _ in 0..400 {
        now += 50;
        ar.clock_ms = now;
        let t = ar.a(2).position_at(now);
        let p = ar.handle(1, 503, &c503(7, 0, t.0 as i16, t.1 as i16), now);
        if p.iter().any(|x| x.mid == 1553) {
            died = true;
            break;
        }
        let p2 = ar.tick(now + 25);
        if p2.iter().any(|x| x.mid == 1553) {
            died = true;
            break;
        }
    }
    assert!(ar.a(2).hp < before || died);
    assert!(died, "bot dies under sustained fire");
    assert_eq!(
        ar.pk.as_ref().unwrap().scores[1],
        1,
        "PK map 19 scores +1 per kill"
    );
    let mut respawned = false;
    for t in (now..now + 6000).step_by(50) {
        if ar.tick(t).iter().any(|p| p.mid == 1552) {
            respawned = true;
            break;
        }
    }
    assert!(respawned, "respawn after 5s in PK");
    assert_eq!(ar.a(2).hp, ar.a(2).max_hp);
    assert_eq!(ar.a(2).generation, 1);
    let _ = d(0) + Dec::ONE;
    let _ = ar.a(1).stats.i("iHp");
}

/// Differential harness: `BB_DIFF_SCRIPT=script.json BB_DIFF_OUT=rs_out.json cargo test --lib diff_ironman -- --ignored`.
#[test]
#[ignore]
fn diff_ironman_map101() {
    let (Ok(script), Ok(outp)) = (
        std::env::var("BB_DIFF_SCRIPT"),
        std::env::var("BB_DIFF_OUT"),
    ) else {
        return;
    };
    assert!(init_for_tests());
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
    let conn =
        rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let mut ar = Arena::new(7, BattleMap::map101(&conn).unwrap(), 1);
    ar.multiplayer = false;
    let ta: i64 = std::env::var("BB_DIFF_A")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10000001);
    let tb: i64 = std::env::var("BB_DIFF_B")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10000001);
    ar.spawn_actor(1, info(101, ta, true), 1, (444.0, 612.0));
    let mut bot = info(102, tb, false);
    bot.name = "p102".into();
    ar.spawn_actor(2, bot, 2, (780.0, 804.0));
    ar.queue(0, super::arena::Ev::Spawn(1));
    ar.queue(0, super::arena::Ev::Spawn(2));
    let steps: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(script).unwrap()).unwrap();
    let mut out = Vec::new();
    for st in steps {
        let t = st["t"].as_i64().unwrap();
        ar.clock_ms = t;
        let packets = if st["op"] == "tick" {
            ar.tick(t)
        } else {
            let hex = st["payload"].as_str().unwrap();
            let body: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            let who = if st["op"] == "in2" { 2 } else { 1 };
            ar.handle(who, st["msg"].as_u64().unwrap() as u16, &body, t)
        };
        for p in packets {
            out.push(serde_json::json!([
                t,
                p.mid,
                p.body
                    .iter()
                    .map(|b| format!("{:02x}", b))
                    .collect::<String>()
            ]));
        }
    }
    let res =
        serde_json::json!({"packets": out, "hp": [ar.a(1).hp.to_string(), ar.a(2).hp.to_string()]});
    std::fs::write(outp, res.to_string()).unwrap();
}

/// Bot AI differential harness (see tools/diff/run_bot_diff.sh): human idle + 3 legacy bots.
#[test]
#[ignore]
fn diff_bot_pk() {
    let Ok(outp) = std::env::var("BB_DIFF_OUT") else {
        return;
    };
    assert!(init_for_tests());
    let env = |k: &str, d: i64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let (map, end, seed) = (
        env("BB_BOT_MAP", 4),
        env("BB_BOT_END", 60000),
        env("BB_BOT_SEED", 7),
    );
    let tanks: Vec<i64> = std::env::var("BB_BOT_TANK")
        .unwrap_or_else(|_| "10000001".into())
        .split(',')
        .map(|x| x.parse().unwrap())
        .collect();
    let tank_of = |i: usize| tanks[(i - 1) % tanks.len()];
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
    let conn =
        rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let mut ar = Arena::new(7, BattleMap::load(&conn, map).unwrap(), seed as u64);
    ar.multiplayer = false; // diff_bot.py has no multiplayer_players
    let mut idx = [0usize, 1, 0];
    let p = ar.geometry.spawn(1, 0, false);
    let mut me = info(101, tank_of(1), true);
    me.spawn_index = 0;
    ar.spawn_actor(1, me, 1, p);
    for (i, camp) in [(2u32, 1u8), (3, 2), (4, 2)] {
        let mut b = info(100 + i, tank_of(i as usize), false);
        b.name = format!("b{}", i);
        b.spawn_index = idx[camp as usize];
        let p = ar.geometry.spawn(camp, idx[camp as usize], false);
        idx[camp as usize] += 1;
        ar.spawn_actor(i, b, camp, p);
    }
    ar.clock_ms = 0;
    ar.start_pk(0, true);
    let dbg_cfg: Option<(u32, i64, i64)> = std::env::var("BB_BOT_DEBUG").ok().map(|v| {
        let x: Vec<i64> = v.split(':').map(|n| n.parse().unwrap()).collect();
        (x[0] as u32, x[1], x[2])
    });
    let mut dbg: Vec<serde_json::Value> = Vec::new();
    let mut out = Vec::new();
    let mut t = 0;
    while t <= end {
        ar.clock_ms = t;
        for p in ar.tick(t) {
            out.push(serde_json::json!([
                t,
                p.mid,
                p.body
                    .iter()
                    .map(|b| format!("{:02x}", b))
                    .collect::<String>()
            ]));
        }
        if let Some((who, a, b)) = dbg_cfg {
            if a <= t && t <= b {
                let p = ar.a(who).position_at(t);
                let r3 = |v: f64| (v * 1000.0).round() / 1000.0;
                let br = ar.bots.brains.get(&who);
                dbg.push(serde_json::json!([
                    t,
                    [r3(p.0), r3(p.1)],
                    br.and_then(|b| b.goal).map(|g| vec![g.0, g.1]),
                    br.map(|b| b
                        .path
                        .iter()
                        .take(4)
                        .map(|p| vec![p.0, p.1])
                        .collect::<Vec<_>>())
                        .unwrap_or_default(),
                    br.map(|b| b.repath_at),
                    br.and_then(|b| b.target),
                    br.map(|b| b.notice_at),
                    br.map_or(false, |b| b.route_blocker.is_some()),
                    br.map(|b| b
                        .observations
                        .iter()
                        .map(|o| serde_json::json!([o.id, [r3(o.pos.0), r3(o.pos.1)], o.barrier]))
                        .collect::<Vec<_>>())
                        .unwrap_or_default()
                ]));
            }
        }
        if t == 1000 || t == end {
            for viewer in [1u32] {
                let mut ps = super::entry::entry_packets(&ar, viewer, t, 1_700_000_000);
                ps.extend(super::entry::resume_packets(&ar, viewer, t));
                for p in ps {
                    out.push(serde_json::json!([
                        -(viewer as i64),
                        p.mid,
                        p.body
                            .iter()
                            .map(|b| format!("{:02x}", b))
                            .collect::<String>()
                    ]));
                }
            }
        }
        t += 50;
    }
    if dbg_cfg.is_some() {
        std::fs::write(
            std::path::Path::new(&outp).with_file_name("rs_dbg.json"),
            serde_json::Value::Array(dbg).to_string(),
        )
        .unwrap();
    }
    let ids = ar.ids();
    let res = serde_json::json!({"packets": out, "hp": ids.iter().map(|i| ar.a(*i).hp.to_string()).collect::<Vec<_>>()});
    std::fs::write(outp, res.to_string()).unwrap();
}

/// Single-player PvE differential harness (tools/diff/run_pve_diff.sh).
#[test]
#[ignore]
fn diff_pve_single_player() {
    let Ok(outp) = std::env::var("BB_DIFF_OUT") else {
        return;
    };
    assert!(init_for_tests());
    let env = |k: &str, d: i64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let (map, end, seed, tank) = (
        env("BB_PVE_MAP", 201),
        env("BB_PVE_END", 60000),
        env("BB_PVE_SEED", 7),
        env("BB_PVE_TANK", 10000001),
    );
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
    let conn =
        rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let mut ar = Arena::new(7, BattleMap::load(&conn, map).unwrap(), seed as u64);
    ar.multiplayer = false;
    let mut player = info(101, tank, true);
    player.spawn_index = 0;
    let spawn = ar.geometry.spawn(1, 0, false);
    ar.spawn_actor(1, player, 1, spawn);
    ar.clock_ms = 0;
    ar.start_pk(0, true);
    let mut out = Vec::new();
    let mut t = 0;
    while t <= end {
        ar.clock_ms = t;
        for p in ar.tick(t) {
            out.push(serde_json::json!([
                t,
                p.mid,
                p.body
                    .iter()
                    .map(|b| format!("{:02x}", b))
                    .collect::<String>()
            ]));
        }
        if t == 1000 || t == end {
            let ep = super::entry::entry_packets(&ar, 1, t, 1_700_000_000);
            let rp = super::entry::resume_packets(&ar, 1, t);
            let mut ps = ep;
            ps.extend(rp);
            for p in ps {
                out.push(serde_json::json!([
                    -1,
                    p.mid,
                    p.body
                        .iter()
                        .map(|b| format!("{:02x}", b))
                        .collect::<String>()
                ]));
            }
        }
        t += 50;
    }
    let mut ids = ar.ids();
    ids.sort_unstable();
    let res = serde_json::json!({
        "packets": out,
        "actors": ids.iter().map(|i| serde_json::json!({
            "id": i,
            "hp": ar.a(*i).hp.to_string(),
            "pos": ar.a(*i).position_at(end),
        })).collect::<Vec<_>>(),
    });
    std::fs::write(outp, res.to_string()).unwrap();
}

/// Elite V1 + Guild AI differential test (compare with scratch/diff_elite.py).
#[test]
#[ignore]
fn diff_bot_elite() {
    let Ok(outp) = std::env::var("BB_DIFF_OUT") else {
        return;
    };
    assert!(init_for_tests());
    let env = |k: &str, d: i64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let (map, end, seed) = (
        env("BB_BOT_MAP", 4),
        env("BB_BOT_END", 120000),
        env("BB_BOT_SEED", 3),
    );
    let guild_on = env("BB_BOT_GUILD", 0) != 0;
    let tanks: Vec<i64> = std::env::var("BB_BOT_TANK")
        .unwrap_or_else(|_| "10000001,10000019,10000031,10000056".into())
        .split(',')
        .map(|x| x.parse().unwrap())
        .collect();
    let tank_of = |i: usize| tanks[(i - 1) % tanks.len()];
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/bangbang_test.sqlite3");
    let conn =
        rusqlite::Connection::open_with_flags(&src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let mut ar = Arena::new(7, BattleMap::load(&conn, map).unwrap(), seed as u64);
    ar.multiplayer = false;
    ar.bots.bot_ai = "elite_v1".into();
    ar.bots.room_type = 2;
    let mut idx = [0usize, 1, 0];
    let p = ar.geometry.spawn(1, 0, false);
    let mut me = info(101, tank_of(1), true);
    me.spawn_index = 0;
    ar.spawn_actor(1, me, 1, p);
    let guild_skills = [
        (1100i64, 510105i64),
        (1500, 510205),
        (1800, 510305),
        (2600, 510905),
    ];
    for (i, camp) in [(2u32, 1u8), (3, 2), (4, 2)] {
        let mut b = info(100 + i, tank_of(i as usize), false);
        b.name = format!("b{}", i);
        b.spawn_index = idx[camp as usize];
        if guild_on {
            let (grp, sk) = guild_skills[(i as usize - 2) % guild_skills.len()];
            b.guild = serde_json::json!({"1": {"group": grp, "level": 5, "skill": sk}});
            b.extra
                .insert("object_id".into(), serde_json::json!(i as i64));
            b.extra
                .insert("bot_loadout_version".into(), serde_json::json!(1));
        }
        let p = ar.geometry.spawn(camp, idx[camp as usize], false);
        idx[camp as usize] += 1;
        ar.spawn_actor(i, b, camp, p);
    }
    ar.clock_ms = 0;
    ar.start_pk(0, true);
    let mut out = Vec::new();
    let mut t = 0;
    while t <= end {
        ar.clock_ms = t;
        for p in ar.tick(t) {
            out.push(serde_json::json!([
                t,
                p.mid,
                p.body
                    .iter()
                    .map(|b| format!("{:02x}", b))
                    .collect::<String>()
            ]));
        }
        if t == 1000 || t == end {
            for viewer in [1u32] {
                let mut ps = super::entry::entry_packets(&ar, viewer, t, 1_700_000_000);
                ps.extend(super::entry::resume_packets(&ar, viewer, t));
                for p in ps {
                    out.push(serde_json::json!([
                        -(viewer as i64),
                        p.mid,
                        p.body
                            .iter()
                            .map(|b| format!("{:02x}", b))
                            .collect::<String>()
                    ]));
                }
            }
        }
        t += 50;
    }
    let mut ids = ar.ids();
    ids.sort_unstable();
    let res = serde_json::json!({
        "packets": out,
        "hp": ids.iter().map(|i| ar.a(*i).hp.to_string()).collect::<Vec<_>>(),
        "pos": ids.iter().map(|i| ar.a(*i).position_at(end)).collect::<Vec<_>>(),
    });
    std::fs::write(outp, res.to_string()).unwrap();
}

/// Dumps `tank_stats` for every tank (compare with tools/diff/stats_py.py).
#[test]
#[ignore]
fn dump_tank_stats() {
    let Ok(outp) = std::env::var("BB_DIFF_OUT") else {
        return;
    };
    assert!(init_for_tests());
    let tanks: Vec<i64> = serde_json::from_str(&std::env::var("BB_TANKS").unwrap()).unwrap();
    let mut out = serde_json::Map::new();
    for t in tanks {
        for lv in [1, 5, 10, 20, 30] {
            for st in [0, 5, 10] {
                let s = super::data::tank_stats(t, lv, st);
                out.insert(
                    format!("{}:{}:{}", t, lv, st),
                    serde_json::to_value(s).unwrap(),
                );
            }
        }
    }
    std::fs::write(outp, serde_json::Value::Object(out).to_string()).unwrap();
}

/// `skin_effects.translate_packets` (multiplayer): every fighter's skin by actor id, not only
/// actor 1, plus reviewed NPCs owned by a skinned fighter.
#[test]
fn skin_effects_translate_for_every_fighter_and_owned_npc() {
    use crate::tank_skins::{translate_frames_for_arena, SkinEffectCatalog, SkinEffectSpec};
    let Some(mut ar) = arena_19() else { return };
    let s1 = ar.geometry.spawn(1, 0, false);
    ar.spawn_actor(1, info(101, 10000001, true), 1, s1);
    ar.spawn_actor(2, info(102, 10000001, false), 2, (s1.0 + 300.0, s1.1));
    let mut skinned = info(103, 10000001, true);
    skinned.tank_ext = 777;
    ar.spawn_actor(3, skinned, 1, (s1.0 + 100.0, s1.1));
    let mut npc = info(0, 10000001, false);
    npc.extra.insert("npc_template".into(), serde_json::json!(5555));
    npc.extra.insert("owner".into(), serde_json::json!(3));
    ar.spawn_actor(9, npc, 1, (s1.0 + 120.0, s1.1));
    let mut spec = SkinEffectSpec { tank_id: 10000001, ..Default::default() };
    spec.skill.insert(111, 999);
    spec.npc.insert(5555, 6666);
    let mut cat = SkinEffectCatalog::default();
    cat.by_ext.insert(777, spec);
    // S1583 (skill end): u32 owner, u32 skill id.
    let pkt = |owner: u32| (1583u16, [owner.to_le_bytes(), 111u32.to_le_bytes()].concat());
    let out = translate_frames_for_arena(&cat, &ar, 1, vec![pkt(3), pkt(2), pkt(9)]);
    let skill = |i: usize| u32::from_le_bytes(out[i].1[4..8].try_into().unwrap());
    assert_eq!(skill(0), 999, "actor 3 wears the skin -> cosmetic id");
    assert_eq!(skill(1), 111, "actor 2 has no skin -> base id");
    assert_eq!(skill(2), 999, "npc owned by actor 3 inherits the skin");
    // Wrong tank for that skin ext -> no translation.
    ar.am(3).info.tank_id = 10000002;
    let out = translate_frames_for_arena(&cat, &ar, 1, vec![pkt(3)]);
    assert_eq!(u32::from_le_bytes(out[0].1[4..8].try_into().unwrap()), 111);
}

/// Live-only `wide_turret_hitbox`: Stars War turrets (map 19, template 1152/1153) are hit on
/// their 72×72 body, not only on the 24×24 barrel box; off = Python parity.
#[test]
fn stars_war_turret_body_hitbox() {
    let Some(mut ar) = arena_19() else { return };
    super::map_objects::install(&mut ar);
    let tid = *ar
        .actors
        .iter()
        .find(|(_, a)| matches!(a.info.int("npc_template"), 1152 | 1153))
        .expect("turret on map 19")
        .0;
    let r = ar.a(tid).map_rect.unwrap();
    let (cx, cy) = ((r.0 + r.2) / 2.0, (r.1 + r.3) / 2.0);
    // Horizontal shot 30 px below the centre: misses the 24×24 box, crosses the 72×72 body.
    let (s, e) = ((cx - 200.0, cy + 30.0), (cx + 200.0, cy + 30.0));
    let centre = ((cx - 200.0, cy), (cx + 200.0, cy));
    let radius = super::geometry::TANK_CONTACT_RADIUS;
    ar.wide_turret_hitbox = false;
    assert!(ar.actor_contact(s, e, tid, 0, 0, radius).is_none(), "parity: barrel box only");
    assert!(ar.actor_contact(centre.0, centre.1, tid, 0, 0, radius).is_some());
    ar.wide_turret_hitbox = true;
    assert!(ar.actor_contact(s, e, tid, 0, 0, radius).is_some(), "body hit counts");
    assert!(ar.actor_contact(centre.0, centre.1, tid, 0, 0, radius).is_some());
    // Far outside the body still misses.
    assert!(ar.actor_contact((cx - 200.0, cy + 60.0), (cx + 200.0, cy + 60.0), tid, 0, 0, radius).is_none());
}

#[test]
fn mermaid_space_applies_knockup_buff_340302() {
    let Some(mut ar) = arena_19() else { return };
    let origin = (1000.0, 1000.0);
    let enemy_pos = (1220.0, 1000.0);
    ar.spawn_actor(1, info(101, 10000065, true), 1, origin);
    ar.spawn_actor(2, info(102, 10000001, false), 2, enemy_pos);
    let _ = ar.a(1).kit.cast(&mut ar, 1, 2, origin, enemy_pos, 0, 1000);
    let mut now = 1000;
    let mut knocked = false;
    while now <= 2500 {
        let _ = ar.tick(now);
        if ar.has_buff(2, 340302, now) {
            knocked = true;
            assert!(ar.blocked(2, "move", now));
            assert!(ar.blocked(2, "attack", now));
            break;
        }
        now += 20;
    }
    assert!(knocked, "Mermaid Space (340301) must apply knockup buff 340302");
}

#[test]
fn quanvu_e_dash_pierces_npcs_and_stops_on_enemy_tank() {
    let Some(mut ar) = arena_19() else { return };
    let origin = (1000.0, 1000.0);
    let npc_pos = (1160.0, 1000.0);
    let tank_pos = (1340.0, 1000.0);
    let dest = (1460.0, 1000.0);
    ar.spawn_actor(1, info(101, 10000056, true), 1, origin);
    let mut npc = info(0, 10000001, false);
    npc.extra.insert("npc_template".into(), serde_json::json!(5555));
    ar.spawn_actor(10, npc, 2, npc_pos);
    ar.spawn_actor(2, info(102, 10000001, false), 2, tank_pos);
    let npc_hp_before = ar.a(10).hp;
    let tank_hp_before = ar.a(2).hp;

    let _ = ar.a(1).kit.cast(&mut ar, 1, 1, origin, dest, 0, 1000);
    let mut now = 1000;
    while now <= 1700 {
        let _ = ar.tick(now);
        now += 20;
    }
    assert!(ar.a(10).hp < npc_hp_before, "QuanVu E1 must damage NPC while piercing");
    assert!(ar.a(2).hp < tank_hp_before, "QuanVu E1 must pierce past NPC and hit enemy tank behind it");
    let final_x = ar.a(1).position_at(1700).0;
    assert!(
        final_x > npc_pos.0 + 60.0 && final_x <= tank_pos.0 + 40.0,
        "QuanVu E1 must pass through NPC (x={}) and stop on enemy tank (x={}), got x={final_x}",
        npc_pos.0,
        tank_pos.0
    );
}
