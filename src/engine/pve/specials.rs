//! Port of `pve_bosses.py`, `pve_bio.py`, `pve_bomb_puzzles.py`, `pve_final_attacks.py`, and `pve_factory505.py`.

use super::super::arena::{Arena, Dmg, Flight, Kind, Shot};
use super::super::geometry::{dist, rect_contact, Rect, P};
use super::super::num::{d, dl, Dec, School};
use super::super::protocol::{skill_event, Packet, Packets, Scene, W};
use super::npc::PveNpcState;
use super::shots::targets;
use serde_json::{json, Value};

// ── Bosses (3160211 Death-Ray 1000150) ──

pub const BOSS_TEMPLATE: i64 = 3160211;
pub const BOSS_SKILL: i64 = 1000150;
pub const BOSS_RADIUS: f64 = 300.0;
pub const BOSS_RANGE: f64 = 800.0;
pub const BOSS_CHARGE_MS: i64 = 2000;
pub const BOSS_INTERVAL_MS: i64 = 5000;

pub fn boss_interrupt(id: u32) -> Packet {
    Packet::new(1583, W::default().u32(id).u32(BOSS_SKILL as u32).done())
}

pub fn boss_shot(ar: &mut Arena, id: u32, target_id: u32, now: i64) -> Packets {
    if ar.pk.as_ref().map_or(false, |p| p.finished)
        || !ar.a(id).alive()
        || ar.blocked(id, "attack", now)
        || ar.skill_sealed(id, 0, now)
    {
        return vec![];
    }
    let Some(t) = ar.actors.get(&target_id) else {
        return vec![];
    };
    if !t.alive()
        || t.camp == ar.a(id).camp
        || !ar.is_area_targetable(target_id)
        || t.info.flag("pve_hostage")
    {
        return vec![];
    }
    let start = ar.a(id).position_at(now);
    let dest = t.position_at(now);
    if dist(start, dest) > BOSS_RANGE {
        return vec![];
    }
    let tgen = t.generation;
    let gen = ar.a(id).generation;
    let raw = d(1000) + ar.combat_stat(id, "iEgAtk", now);
    let finish = now + BOSS_CHARGE_MS;
    ar.am(id).cooldowns.insert(0, now + BOSS_INTERVAL_MS);
    let cast = json!({
        "sx": start.0, "sy": start.1,
        "dx": dest.0, "dy": dest.1,
        "target": target_id, "tgen": tgen,
        "gen": gen, "finish": finish,
        "raw": raw.to_string(),
    });
    ar.q(id, finish, Kind::Custom("pve_boss_ray".into(), cast));
    vec![Scene {
        skills: vec![skill_event(
            BOSS_SKILL as u32,
            start,
            dest,
            target_id,
            id,
            1,
        )],
        ..Default::default()
    }
    .packet()]
}

pub fn boss_ray_release(ar: &mut Arena, id: u32, cast: &Value, now: i64) -> Packets {
    if ar.pk.as_ref().map_or(false, |p| p.finished) {
        return vec![];
    }
    let start = (
        cast["sx"].as_f64().unwrap_or(0.0),
        cast["sy"].as_f64().unwrap_or(0.0),
    );
    let dest = (
        cast["dx"].as_f64().unwrap_or(0.0),
        cast["dy"].as_f64().unwrap_or(0.0),
    );
    let tid = cast["target"].as_u64().unwrap_or(0) as u32;
    let tgen = cast["tgen"].as_u64().unwrap_or(0) as u32;
    let gen = cast["gen"].as_u64().unwrap_or(0) as u32;
    let raw = cast["raw"].as_str().map(dl).unwrap_or(Dec::ZERO);
    let valid_target = ar.actors.get(&tid).map_or(false, |t| {
        t.alive() && t.generation == tgen && t.camp != ar.a(id).camp && ar.is_area_targetable(tid)
    });
    if !ar.a(id).alive()
        || ar.a(id).generation != gen
        || ar.blocked(id, "attack", now)
        || ar.skill_sealed(id, 0, now)
        || !valid_target
    {
        return vec![boss_interrupt(id)];
    }
    let mut packets = vec![Scene {
        skills: vec![skill_event(BOSS_SKILL as u32, start, dest, tid, id, 0)],
        ..Default::default()
    }
    .packet()];
    for victim in targets(ar, id, dest, BOSS_RADIUS, now, &[]) {
        let mut opt = Dmg::to(victim);
        opt.school = School::Energy;
        opt.source_generation = Some(gen);
        packets.extend(ar.damage(id, raw, now, opt).0);
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return packets;
        }
    }
    packets
}

// ── Bio NPCs (pve_bio.py) ──

pub fn bio_poison(ar: &mut Arena, id: u32, target_id: u32, now: i64, buff_id: i64) -> Packets {
    if ar.pk.as_ref().map_or(false, |p| p.finished) || !ar.a(target_id).alive() {
        return vec![];
    }
    let packets = ar.buff(id, buff_id, now, Some(target_id), Some(10_000), None, true);
    if ar.has_buff(target_id, buff_id, now)
        && ar.a(target_id).buff_sources.get(&buff_id).copied() == Some(id)
    {
        let ver = ar
            .a(target_id)
            .buff_versions
            .get(&buff_id)
            .copied()
            .unwrap_or(0);
        let tgen = ar.a(target_id).generation;
        let gen = ar.a(id).generation;
        ar.q(
            id,
            now + 1000,
            Kind::Custom(
                "pve_bio_poison".into(),
                json!([target_id, tgen, buff_id, ver, gen, 10]),
            ),
        );
    }
    packets
}

pub fn bio_melee(ar: &mut Arena, id: u32, target_id: Option<u32>, now: i64) -> Packets {
    let (sk, range) = {
        let st = ar.a(id).st::<PveNpcState>();
        (st.shot_skill, st.pve_fire_range as f64)
    };
    let pos = ar.a(id).position_at(now);
    let mut packets = vec![Scene {
        skills: vec![skill_event(sk as u32, pos, pos, 0, id, 0)],
        ..Default::default()
    }
    .packet()];
    let area = matches!(sk, 1000103 | 1000117 | 1000133);
    let mut victims = targets(ar, id, pos, if area { 144.0 } else { range }, now, &[]);
    if !area {
        victims.retain(|&v| Some(v) == target_id);
    }
    let raw = ar.combat_stat(id, "iAttack", now);
    for v in victims {
        let mut opt = Dmg::to(v);
        opt.school = School::Physical;
        opt.basic = true;
        packets.extend(ar.damage(id, raw, now, opt).0);
        if ar.pk.as_ref().map_or(false, |p| p.finished) {
            return packets;
        }
        if matches!(sk, 1000088 | 1000128) {
            packets.extend(bio_poison(ar, id, v, now, 10000882));
        } else if sk == 1000123 {
            packets.extend(bio_poison(ar, id, v, now, 10001062));
        }
    }
    packets
}

pub fn bio_event(ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
    if ar.pk.as_ref().map_or(false, |p| p.finished) {
        return vec![];
    }
    if kind == "pve_plague" {
        let gen = data.as_u64().unwrap_or(0) as u32;
        if !ar.a(id).alive() || ar.a(id).generation != gen || !ar.has_buff(id, 10001091, now) {
            return vec![];
        }
        let pos = ar.a(id).position_at(now);
        let raw = ar.combat_stat(id, "iAttack", now) * dl(".5");
        let mut packets = Vec::new();
        for tid in targets(ar, id, pos, 168.0, now, &[]) {
            let mut opt = Dmg::to(tid);
            opt.school = School::Physical;
            opt.periodic = true;
            packets.extend(ar.damage(id, raw, now, opt).0);
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                return packets;
            }
        }
        ar.q(id, now + 500, Kind::Custom(kind.into(), json!(gen)));
        return packets;
    }
    let Some(arr) = data.as_array() else {
        return vec![];
    };
    let (Some(tid), Some(tgen), Some(buff_id), Some(ver), Some(gen), Some(rem)) = (
        arr.first().and_then(|v| v.as_u64()).map(|v| v as u32),
        arr.get(1).and_then(|v| v.as_u64()).map(|v| v as u32),
        arr.get(2).and_then(|v| v.as_i64()),
        arr.get(3).and_then(|v| v.as_i64()),
        arr.get(4).and_then(|v| v.as_u64()).map(|v| v as u32),
        arr.get(5).and_then(|v| v.as_i64()),
    ) else {
        return vec![];
    };
    let ok = ar.actors.get(&tid).map_or(false, |t| {
        t.alive()
            && t.generation == tgen
            && t.buff_versions.get(&buff_id).copied() == Some(ver)
            && t.buff_sources.get(&buff_id).copied() == Some(id)
            && (ar.has_buff(tid, buff_id, now) || rem == 1)
    });
    if !ok {
        return vec![];
    }
    let raw = ar.a(tid).max_hp * dl(".05");
    let mut opt = Dmg::to(tid);
    opt.school = School::True;
    opt.periodic = true;
    opt.source_generation = Some(gen);
    let packets = ar.damage(id, raw, now, opt).0;
    if rem > 1 && !ar.pk.as_ref().map_or(false, |p| p.finished) {
        ar.q(
            id,
            now + 1000,
            Kind::Custom(kind.into(), json!([tid, tgen, buff_id, ver, gen, rem - 1])),
        );
    }
    packets
}

// ── Final Attacks (pve_final_attacks.py) ──

pub fn chain_attack(
    ar: &mut Arena,
    id: u32,
    start: P,
    target_id: u32,
    now: i64,
    ctx: Option<Value>,
) -> Packets {
    let Some(t) = ar.actors.get(&target_id) else {
        return vec![];
    };
    if !t.alive() {
        return vec![];
    }
    let initial = ctx.is_none();
    let radius = if initial { 450.0 } else { 312.0 };
    if !targets(ar, id, start, radius, now, &[]).contains(&target_id) {
        return vec![];
    }
    let context = ctx.unwrap_or_else(|| json!({ "hits": [], "generation": ar.a(id).generation }));
    let dest = t.position_at(now);
    let raw = t.max_hp * dl(".25");
    let mut opt = Shot::physical_basic();
    opt.school = School::Energy;
    opt.target = Some(target_id);
    opt.context = context;
    ar.shoot(
        id,
        if initial { 1000120 } else { 1001120 },
        start,
        dest,
        now,
        raw,
        opt,
    )
}

pub fn chain_bounce(ar: &mut Arena, id: u32, f: &Flight, target_id: u32, now: i64) -> Packets {
    if f.reflected || ar.pk.as_ref().map_or(false, |p| p.finished) {
        return vec![];
    }
    let mut ctx = f.context.clone();
    let gen = ctx.get("generation").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    if gen != ar.a(id).generation {
        return vec![];
    }
    let tgen = ar.a(target_id).generation;
    let hits = ctx.get_mut("hits").and_then(|v| v.as_array_mut());
    let Some(hits) = hits else { return vec![] };
    hits.push(json!([target_id, tgen]));
    if hits.len() >= 5 {
        return vec![];
    }
    let visited: Vec<(u32, u32)> = hits
        .iter()
        .filter_map(|v| Some((v.get(0)?.as_u64()? as u32, v.get(1)?.as_u64()? as u32)))
        .collect();
    let pos = ar.a(target_id).position_at(now);
    let next_target = targets(ar, id, pos, 312.0, now, &[])
        .into_iter()
        .filter(|&tid| !visited.contains(&(tid, ar.a(tid).generation)))
        .min_by(|&a, &b| {
            dist(pos, ar.a(a).position_at(now))
                .partial_cmp(&dist(pos, ar.a(b).position_at(now)))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        });
    if let Some(nt) = next_target {
        chain_attack(ar, id, pos, nt, now, Some(ctx))
    } else {
        vec![]
    }
}

pub fn spider_explode(ar: &mut Arena, id: u32, now: i64) -> Packets {
    if ar.a(id).st::<PveNpcState>().pve_exploded {
        return vec![];
    }
    ar.am(id).st_mut::<PveNpcState>().pve_exploded = true;
    let pos = ar.a(id).position_at(now);
    let mut packets = vec![Scene {
        skills: vec![skill_event(1000122, pos, pos, 0, id, 0)],
        ..Default::default()
    }
    .packet()];
    let raw = d(100) + ar.combat_stat(id, "iAttack", now);
    for tid in targets(ar, id, pos, 144.0, now, &[]) {
        let mut opt = Dmg::to(tid);
        opt.school = School::True;
        opt.basic = true;
        packets.extend(ar.damage(id, raw, now, opt).0);
    }
    if ar.a(id).alive() {
        packets.extend(ar.commit_hp(id, Dec::ZERO, now, false));
    }
    packets
}

// ── Bomb Puzzles (pve_bomb_puzzles.py) ──

pub struct BombPuzzleGroup {
    pub prop_source: i64,
    pub pos: P,
    pub bricks: &'static [u32],
}

pub fn bomb_puzzle_groups(map_id: i64) -> &'static [BombPuzzleGroup] {
    match map_id {
        211 => &[BombPuzzleGroup {
            prop_source: 4,
            pos: (708.0, 1356.0),
            bricks: &[349, 350, 352, 353],
        }],
        212 => &[
            BombPuzzleGroup {
                prop_source: 3,
                pos: (1020.0, 1044.0),
                bricks: &[308, 309, 310, 311],
            },
            BombPuzzleGroup {
                prop_source: 4,
                pos: (852.0, 2268.0),
                bricks: &[324, 325, 326, 327],
            },
        ],
        301 => &[
            BombPuzzleGroup {
                prop_source: 1,
                pos: (564.0, 660.0),
                bricks: &[158, 159, 160, 161, 162, 163],
            },
            BombPuzzleGroup {
                prop_source: 2,
                pos: (372.0, 2076.0),
                bricks: &[110, 111, 112, 113, 166, 167],
            },
        ],
        302 => &[
            BombPuzzleGroup {
                prop_source: 1,
                pos: (972.0, 3516.0),
                bricks: &[20, 21],
            },
            BombPuzzleGroup {
                prop_source: 18,
                pos: (804.0, 1980.0),
                bricks: &[117, 118, 119, 120, 121, 122, 131, 132],
            },
            BombPuzzleGroup {
                prop_source: 19,
                pos: (804.0, 1692.0),
                bricks: &[
                    144, 145, 146, 147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157, 158, 159,
                    160, 161, 162,
                ],
            },
            BombPuzzleGroup {
                prop_source: 20,
                pos: (804.0, 1332.0),
                bricks: &[
                    177, 178, 179, 180, 181, 182, 183, 184, 185, 186, 187, 188, 189, 198, 199, 209,
                ],
            },
            BombPuzzleGroup {
                prop_source: 64,
                pos: (852.0, 684.0),
                bricks: &[351, 352, 353, 354],
            },
        ],
        303 => &[BombPuzzleGroup {
            prop_source: 5,
            pos: (420.0, 1764.0),
            bricks: &[87, 88, 89, 90],
        }],
        304 => &[
            BombPuzzleGroup {
                prop_source: 23,
                pos: (468.0, 2076.0),
                bricks: &[139, 140, 141, 142, 143],
            },
            BombPuzzleGroup {
                prop_source: 24,
                pos: (828.0, 1260.0),
                bricks: &[150, 151],
            },
        ],
        305 => &[BombPuzzleGroup {
            prop_source: 15,
            pos: (852.0, 1740.0),
            bricks: &[14, 15, 16, 17],
        }],
        306 => &[
            BombPuzzleGroup {
                prop_source: 21,
                pos: (852.0, 3132.0),
                bricks: &[109, 110, 113, 114],
            },
            BombPuzzleGroup {
                prop_source: 22,
                pos: (516.0, 2196.0),
                bricks: &[46, 47],
            },
        ],
        703 => &[
            BombPuzzleGroup {
                prop_source: 1,
                pos: (1788.0, 1932.0),
                bricks: &[100, 101, 102, 103, 104, 105],
            },
            BombPuzzleGroup {
                prop_source: 2,
                pos: (1788.0, 2364.0),
                bricks: &[93, 94, 95, 96, 97, 98],
            },
        ],
        _ => &[],
    }
}

pub fn bomb_activation_radius(map_id: i64, template: u32, source: i64, pos: P) -> f64 {
    if map_id == 302 && template == 800 && source == 20 && pos == (804.0, 1332.0) {
        144.0
    } else {
        72.0
    }
}

// ── Factory 505 Birth Outlet (pve_factory505.py) ──

pub const FACTORY505_SOURCE: P = (2052.0, 1956.0);
pub const FACTORY505_OUTLET: P = (1980.0, 1956.0);
pub const FACTORY505_RECT: Rect = (2028.0, 1932.0, 2076.0, 1980.0);

pub fn apply_factory505_exit(ar: &mut Arena, actor_id: u32, now: i64) {
    if ar.geometry.id != 505 || ar.pk.as_ref().map_or(false, |p| p.finished) {
        return;
    }
    let a = ar.a(actor_id);
    if !a.alive()
        || a.camp != 0
        || !a.info.flag("pve_npc")
        || a.info.int("point") != 901
        || !matches!(a.info.int("npc_template"), 555 | 556)
        || a.position_at(now) != FACTORY505_SOURCE
        || a.spawn != FACTORY505_SOURCE
        || ar.geometry.can_walk_to(FACTORY505_SOURCE)
    {
        return;
    }
    let factory_ok = ar.actors.get(&((3u32 << 26) | 20187)).map_or(false, |f| {
        f.alive()
            && f.info.flag("map_object")
            && f.info.int("npc_template") == 5019
            && f.map_rect == Some(FACTORY505_RECT)
    });
    if !factory_ok {
        return;
    }
    let water = ar.water_rects(now);
    if !ar.geometry.can_walk_to(FACTORY505_OUTLET)
        || ar.geometry.clamp_tank_position(FACTORY505_OUTLET) != FACTORY505_OUTLET
        || ar
            .geometry
            .wall_contact(FACTORY505_OUTLET, FACTORY505_OUTLET, 35.999, &[], false)
            .is_some()
        || ar
            .geometry
            .wall_contact(
                FACTORY505_SOURCE,
                FACTORY505_OUTLET,
                35.999,
                &[FACTORY505_RECT],
                false,
            )
            .is_some()
        || rect_contact(FACTORY505_SOURCE, FACTORY505_OUTLET, &water, 35.999).is_some()
    {
        return;
    }
    let am = ar.am(actor_id);
    am.position = FACTORY505_OUTLET;
    am.spawn = FACTORY505_OUTLET;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bomb_puzzles_and_boss_interrupt_match_python() {
        assert_eq!(bomb_puzzle_groups(302).len(), 5);
        assert_eq!(bomb_activation_radius(302, 800, 20, (804.0, 1332.0)), 144.0);
        assert_eq!(bomb_activation_radius(211, 800, 4, (708.0, 1356.0)), 72.0);
        let pkt = boss_interrupt(99);
        assert_eq!(pkt.mid, 1583);
        assert_eq!(pkt.body.len(), 8);
    }
}
