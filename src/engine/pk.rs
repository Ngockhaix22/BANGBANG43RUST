//! Port of `server/pk_rules.py` (score/time rules and native settlement packets).

use super::arena::{Arena, Pk};
use super::data::{table_row, RowExt};
use super::geometry::pyround;
use super::num::{d, to_f64, Dec};
use super::protocol::{Packet, Packets, W};
use indexmap::IndexMap;

pub const BASE_MAPS: [i64; 4] = [12, 14, 50, 169];
const NO_KILL_SCORE: [i64; 12] = [7, 9, 10, 12, 14, 30, 40, 37, 50, 70, 169, 170];
pub const MULTI_KILL_WINDOW_MS: i64 = 8000;

pub fn duration_secs(map_id: i64) -> i64 {
    match map_id {
        30 | 40 => 150,
        12 | 14 | 50 | 70 | 169 => 900,
        7 | 9 | 10 | 37 | 170 => 600,
        18 | 34 => 210,
        _ => 240,
    }
}

/// `initialize(arena, now)`.
pub fn initialize(ar: &mut Arena, now: i64) {
    let mut stats = IndexMap::new();
    for a in ar.actors.values() {
        if !a.info.npc() {
            stats.insert(a.id, [0i64; 21]);
        }
    }
    // match_uuid comes from `state['battle']['match_uuid']` (multiplayer: uuid4().hex); the
    // caller sets `pk.match_uuid`, settlement falls back to `local-pk-{scene}`.
    ar.pk = Some(Pk {
        match_started_at: now,
        begin: now,
        end: now + duration_secs(ar.geometry.id) * 1000,
        stats,
        ..Default::default()
    });
}

/// `base_mode.respawn_delay`.
pub fn respawn_delay(ar: &Arena, now: i64) -> i64 {
    let begin = ar.pk.as_ref().map_or(now, |p| p.begin);
    30000i64.min(5000 * (1 + (now - begin).max(0) / 120000))
}

/// `record_hp`: credit actual HP loss before death is scored.
pub fn record_hp(ar: &mut Arena, target: u32, before: Dec, now: i64) {
    let Some(pk) = ar.pk.as_ref() else { return };
    if pk.finished || !pk.stats.contains_key(&target) {
        return;
    }
    let loss = (before - ar.a(target).hp).max(Dec::ZERO);
    if loss == Dec::ZERO {
        return;
    }
    let loss_i = pyround(to_f64(loss));
    let credit = ar.a(target).damage_credit;
    let tgen = ar.a(target).generation;
    let tcamp = ar.a(target).camp;
    let source = credit.and_then(|(s, g)| {
        ar.actors
            .get(&s)
            .filter(|a| a.generation == g)
            .map(|a| (a.id, a.camp, a.generation))
    });
    let pk = ar.pk.as_mut().unwrap();
    pk.stats.get_mut(&target).unwrap()[13] += loss_i;
    let Some((sid, scamp, sgen)) = source else {
        return;
    };
    if scamp == tcamp || !pk.stats.contains_key(&sid) {
        return;
    }
    pk.stats.get_mut(&sid).unwrap()[6] += loss_i;
    pk.contributors
        .entry(target)
        .or_default()
        .insert(sid, (sgen, tgen, now));
}

/// `record_structure_hp`.
pub fn record_structure_hp(ar: &mut Arena, target: u32, before: Dec) {
    if !BASE_MAPS.contains(&ar.geometry.id) || ar.pk.as_ref().map_or(true, |p| p.finished) {
        return;
    }
    let t = ar.a(target);
    if !(t.camp == 1 || t.camp == 2) || !(t.info.flag("base") || t.info.flag("map_turret")) {
        return;
    }
    let loss = (before - t.hp).max(Dec::ZERO);
    let Some((sid, sg)) = t.damage_credit else {
        return;
    };
    let Some(src) = ar.actors.get(&sid) else {
        return;
    };
    if loss == Dec::ZERO || src.generation != sg || src.camp == t.camp {
        return;
    }
    let owner = if ar.pk.as_ref().unwrap().stats.contains_key(&sid) {
        Some(sid)
    } else {
        src.info
            .extra
            .get("owner")
            .and_then(|v| v.as_u64())
            .map(|v| v as u32)
    };
    let Some(owner) = owner else { return };
    let pk = ar.pk.as_mut().unwrap();
    if !pk.stats.contains_key(&owner) {
        return;
    }
    let total = pk.structure_damage.entry(owner).or_insert(Dec::ZERO);
    *total += loss;
    let v = pyround(to_f64(*total));
    pk.stats.get_mut(&owner).unwrap()[7] = v;
}

/// `score_packets`.
pub fn score_packets(ar: &Arena) -> Packets {
    let Some(pk) = ar.pk.as_ref() else {
        return vec![];
    };
    let mut rows = Vec::new();
    for (ident, stats) in &pk.stats {
        let Some(a) = ar.actors.get(ident) else {
            continue;
        };
        let mut w = W::default().u32(a.info.acct_id).u16(21);
        for v in stats {
            w = w.i32(*v as i32);
        }
        rows.push(w.u8(a.info.tank_level as u8).done());
    }
    let mut table = (rows.len() as u16).to_le_bytes().to_vec();
    for r in rows {
        table.extend(r);
    }
    let map = ar.geometry.id;
    let score = Packet::new(
        if [7, 9, 10, 37, 170].contains(&map) {
            1731
        } else {
            1710
        },
        W::default()
            .u32(pk.scores[1] as u32)
            .u32(pk.scores[2] as u32)
            .done(),
    );
    let stats = Packet::new(1561, table);
    if matches!(map, 30 | 40) {
        return vec![
            Packet::new(
                1733,
                W::default()
                    .u32(pk.scores[1] as u32)
                    .u32(pk.scores[2] as u32)
                    .done(),
            ),
            super::modes::death::DeathState::alive_packet(ar),
            stats,
        ];
    }
    if [12, 14, 50, 70, 169].contains(&map) {
        return vec![stats];
    }
    vec![score, stats]
}

/// `death(arena, victim, now)`.
pub fn death(ar: &mut Arena, victim: u32, now: i64) -> Packets {
    let Some(pk) = ar.pk.as_ref() else {
        return vec![];
    };
    let v = ar.a(victim);
    if pk.finished
        || (v.info.npc() && !(v.info.flag("robo") || v.info.flag("mascot") || v.info.flag("totem")))
    {
        return vec![];
    }
    let killer = v.damage_credit.and_then(|(s, g)| {
        ar.actors
            .get(&s)
            .filter(|a| a.generation == g)
            .map(|a| a.id)
    });
    let camp = 3 - v.camp as i64;
    if camp != 1 && camp != 2 {
        return vec![];
    }
    let camp = camp as u8;
    let map = ar.geometry.id;
    let vnpc = v.info.npc();
    let vgen = v.generation;
    let vpos = v.position_at(now);
    let kcamp = killer.map(|k| ar.a(k).camp);
    let pk = ar.pk.as_mut().unwrap();
    if !NO_KILL_SCORE.contains(&map) {
        pk.scores[camp as usize] += 1;
    }
    if let Some(s) = pk.stats.get_mut(&victim) {
        s[0] += 1;
    }
    if let Some(k) = killer {
        if kcamp == Some(camp) {
            if let Some(s) = pk.stats.get_mut(&k) {
                s[1] += i64::from(!vnpc);
                s[2] += 1;
            }
        }
    }
    let dead_streak = pk.streaks.remove(&victim).unwrap_or(0);
    let mut assistants: Vec<u32> = Vec::new();
    let (mut multi, mut streak, mut first) = (0i64, 0i64, 0u8);
    if !vnpc {
        let records = pk.contributors.remove(&victim).unwrap_or_default();
        for (ident, (g, vg, at)) in records {
            if Some(ident) == killer {
                continue;
            }
            let ok = ar
                .actors
                .get(&ident)
                .map_or(false, |a| a.camp == camp && a.generation == g)
                && vg == vgen
                && now - at <= 5000;
            if ok {
                assistants.push(ident);
            }
        }
        let pk = ar.pk.as_mut().unwrap();
        for a in &assistants {
            if let Some(s) = pk.stats.get_mut(a) {
                s[3] += 1;
            }
        }
        if let Some(k) = killer.filter(|k| pk.stats.contains_key(k)) {
            streak = *pk.streaks.entry(k).and_modify(|s| *s += 1).or_insert(1);
            let old = pk.multi.get(&k).copied().unwrap_or((0, 0));
            multi = if now - old.1 <= MULTI_KILL_WINDOW_MS {
                old.0 + 1
            } else {
                1
            };
            pk.multi.insert(k, (multi, now));
            first = u8::from(!pk.first_blood);
            pk.first_blood = true;
        }
        pk.multi.remove(&victim);
    }
    let mut packets = Vec::new();
    if let Some(k) = killer.filter(|_| kcamp == Some(camp)) {
        let ka = ar.a(k);
        let skill = ar
            .current_flight
            .as_ref()
            .map(|f| f.template)
            .filter(|t| *t != 0)
            .unwrap_or_else(|| {
                table_row(
                    "TankBaseTemplate_table.xml",
                    &[("nTankId", ka.info.tank_id)],
                )
                .map(|r| r.i("nBullet"))
                .unwrap_or(0)
            });
        assistants.sort_unstable();
        let mut w = W::default()
            .u32(k)
            .u32(victim)
            .u32(skill as u32)
            .i16(vpos.0 as i16)
            .i16(vpos.1 as i16)
            .u8(multi.min(255) as u8)
            .u8(streak.min(255) as u8)
            .u8(dead_streak.min(255) as u8)
            .u8(first)
            .u16(assistants.len() as u16);
        for a in &assistants {
            w = w.u32(*a);
        }
        packets.push(Packet::new(1566, w.done()));
    }
    packets.extend(score_packets(ar));
    if ar.multiplayer {
        packets.extend(super::loadouts::reward_death(ar, victim, now));
    }
    let pk = ar.pk.as_ref().unwrap();
    if !NO_KILL_SCORE.contains(&map) && pk.scores[1].max(pk.scores[2]) >= 25 {
        packets.extend(finish(ar, now));
    }
    packets
}

/// `finish(arena, now)`.
pub fn finish(ar: &mut Arena, now: i64) -> Packets {
    let Some(pk) = ar.pk.as_mut() else {
        return vec![];
    };
    if pk.finished {
        return vec![];
    }
    pk.finished = true;
    pk.elapsed = ((pk.end - pk.begin) / 1000)
        .min((now - pk.begin) / 1000)
        .max(0);
    // pk_rules.finish: death-mode rounds restart the clock, but not the match.
    if matches!(ar.geometry.id, 30 | 40) {
        pk.elapsed = ((now - pk.match_started_at) / 1000).max(0);
    }
    let (mut a, mut b) = (d(pk.scores[1]), d(pk.scores[2]));
    if BASE_MAPS.contains(&ar.geometry.id) {
        let ratio = |camp: u8| {
            ar.actors
                .values()
                .find(|x| x.info.flag("base") && x.camp == camp)
                .map(|x| x.hp / x.max_hp.max(Dec::ONE))
                .unwrap_or(Dec::ZERO)
        };
        a = ratio(1);
        b = ratio(2);
    }
    let pk = ar.pk.as_mut().unwrap();
    pk.winner = if a > b {
        1
    } else if b > a {
        2
    } else {
        0
    };
    if ar.geometry.id == 70 {
        // escort_mode.progress is independent of the kill counters in S1708.
        let progress = |camp| {
            ar.actors
                .values()
                .find(|x| x.info.flag("bomb_cart") && x.camp == camp)
                .map_or(0., |cart| super::modes::escort::progress(ar, cart.id, now))
        };
        let (left, right) = (progress(1), progress(2));
        ar.pk.as_mut().unwrap().winner = if left > right {
            1
        } else if right > left {
            2
        } else {
            0
        };
    }
    ar.pending.clear();
    for id in ar.ids() {
        let pos = ar.a(id).position_at(now);
        let x = ar.am(id);
        x.position = pos;
        x.motion = None;
    }
    vec![settlement(ar, false)]
}

/// `settlement(arena)` → S1708.
pub fn settlement(ar: &Arena, ranked: bool) -> Packet {
    let pk = ar.pk.as_ref().expect("pk");
    let winner = pk.winner;
    let mut rows = Vec::new();
    for (ident, stats) in &pk.stats {
        let Some(a) = ar.actors.get(ident) else {
            continue;
        };
        let team = ar
            .actors
            .values()
            .filter(|v| v.camp == a.camp && !v.info.npc())
            .count() as u8;
        let mut w = W::default()
            .u32(a.info.acct_id)
            .u32(a.info.tank_id as u32)
            .u16(21);
        for v in stats {
            w = w.i32(*v as i32);
        }
        w = w
            .i16(0)
            .i16(0)
            .i16(0)
            .i16(0)
            .i32(0)
            .u8(0)
            .u8(u8::from(winner == a.camp))
            .u8(u8::from(!a.info.human))
            .u8(0)
            .u8(a.info.tank_level as u8)
            .u8(team)
            .u8(a.camp);
        w = w.u16(0).u16(0).u16(0).u16(0).u8(0).u8(0).u8(0).u8(0).u8(0);
        rows.push(w.done());
    }
    let mut body = W::default()
        .u32(ar.scene_id)
        .u32(ar.geometry.id as u32)
        .u32(pk.elapsed as u32)
        .u8(if ranked { 9 } else { 2 })
        .u8(winner)
        .u8(if winner == 0 { 4 } else { 1 })
        .i16(pk.scores[1] as i16)
        .i16(pk.scores[2] as i16)
        .u16(rows.len() as u16)
        .done();
    for r in rows {
        body.extend(r);
    }
    let best = |idx: usize| -> u32 {
        pk.stats
            .iter()
            .filter(|(_, s)| s[idx] > 0)
            .max_by_key(|(i, s)| (s[idx], s[6], std::cmp::Reverse(**i)))
            .and_then(|(i, _)| ar.actors.get(i).map(|a| a.info.acct_id))
            .unwrap_or(0)
    };
    let mvp = pk
        .stats
        .iter()
        .filter(|(i, _)| ar.actors.get(*i).map_or(false, |a| a.camp == winner))
        .max_by(|(ix, x), (iy, y)| {
            let fx = (x[1] + x[3]) as f64 / x[0].max(1) as f64;
            let fy = (y[1] + y[3]) as f64 / y[0].max(1) as f64;
            fx.partial_cmp(&fy)
                .unwrap()
                .then(x[6].cmp(&y[6]))
                .then(iy.cmp(ix))
        })
        .and_then(|(i, _)| ar.actors.get(i).map(|a| a.info.acct_id))
        .unwrap_or(0);
    let destroyer = if BASE_MAPS.contains(&ar.geometry.id) {
        pk.structure_damage
            .iter()
            .filter(|(_, v)| **v > Dec::ZERO)
            .max_by(|(ia, a), (ib, b)| {
                a.cmp(b)
                    .then(pk.stats[*ia][6].cmp(&pk.stats[*ib][6]))
                    .then(ib.cmp(ia))
            })
            .and_then(|(i, _)| ar.actors.get(i).map(|a| a.info.acct_id))
            .unwrap_or(0)
    } else {
        0
    };
    let uid = if pk.match_uuid.is_empty() {
        format!("local-pk-{}", ar.scene_id)
    } else {
        pk.match_uuid.clone()
    };
    body.extend(
        W::default()
            .u16(0)
            .bytes(&1.0f32.to_le_bytes())
            .bytes(&1.0f32.to_le_bytes())
            .u8(0)
            .u32(0)
            .u32(best(1))
            .u32(best(3))
            .u32(mvp)
            .u32(destroyer)
            .u32(mvp)
            .u32(0)
            .u16(uid.len() as u16)
            .bytes(uid.as_bytes())
            .done(),
    );
    Packet::new(1708, body)
}
