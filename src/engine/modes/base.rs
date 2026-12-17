//! Port of `d:\BANGBANG\server\base_mode.py`: BaseRobot waves, 1.5x structure bonus, progressive respawn delay.

use super::super::arena::{Actor, Arena, Dmg, Flight, Info, Kind};
use super::super::geometry::{dist, point_at, pyround, rect_contact, P, TANK_CONTACT_RADIUS};
use super::super::kits::Kit;
use super::super::num::{ceil_i, d, dl, Dec, School};
use super::super::protocol::{blown, expired, Packet, Packets, Scene, W};
use serde_json::json;
use std::any::Any;

pub const ROBOT_SHOT_SKILL: i64 = 1000165;
pub const ROBOT_SHOT_INTERVAL: i64 = 2400;

pub struct BaseRobotKit;
pub static BASE_ROBOT_KIT: BaseRobotKit = BaseRobotKit;

impl Kit for BaseRobotKit {
    fn name(&self) -> &'static str {
        "base_robot"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(())
    }

    fn slots(&self) -> &'static [u8] {
        &[0]
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn respawn_override(
        &self,
        _ar: &mut Arena,
        _id: u32,
        _now: i64,
        _generation: u32,
    ) -> Option<Packets> {
        Some(vec![])
    }

    fn after_commit_hp(&self, ar: &mut Arena, id: u32, was_alive: bool, _now: i64) -> Packets {
        if was_alive && !ar.a(id).alive() {
            vec![super::super::protocol::removed(id)]
        } else {
            vec![]
        }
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
        let cd0 = ar.a(id).cooldowns.get(&0).copied().unwrap_or(0);
        if slot != 0
            || !ar.a(id).alive()
            || ar.blocked(id, "attack", now)
            || cd0 > now
            || start == dest
        {
            return vec![];
        }
        ar.am(id).cooldowns.insert(0, now + ROBOT_SHOT_INTERVAL);
        let speed = 217i64;
        let duration = pyround(dist(start, dest) * 1000.0 / speed as f64).max(1);
        let ident = ar.new_id(2);
        let end = (pyround(dest.0) as f64, pyround(dest.1) as f64);
        let gen = ar.a(id).generation;
        let mut f = Flight::blank(id, gen);
        f.id = ident;
        f.template = ROBOT_SHOT_SKILL;
        f.start = start;
        f.end = end;
        f.begin = now;
        f.finish = now + duration;
        f.previous = now;
        f.speed = speed;
        f.raw = dl("730.8");
        f.school = School::Physical;
        f.basic = true;
        f.attack_key = (id, gen, ROBOT_SHOT_SKILL, ident);
        ar.q(id, now + duration.min(20), Kind::Flight(Box::new(f)));
        let fire = W::default()
            .u32(ident)
            .u32(id)
            .i16(pyround(start.0) as i16)
            .i16(pyround(start.1) as i16)
            .i16(pyround(end.0) as i16)
            .i16(pyround(end.1) as i16)
            .i16(speed as i16)
            .u32(ROBOT_SHOT_SKILL as u32)
            .done();
        vec![Scene {
            fires: vec![fire],
            ..Default::default()
        }
        .packet()]
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        let span = (f.finish - f.begin).max(1) as f64;
        let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
        let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
        let my_camp = ar.a(id).camp;
        let targets: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| a.alive() && a.camp != my_camp && !ar.is_untargetable(a.id))
            .map(|a| a.id)
            .collect();
        let mut best: Option<(f64, u32)> = None;
        for &tid in &targets {
            // base_mode.BaseRobot._flight uses actor_contact, including static rectangles.
            if let Some(h) = ar.actor_contact(start, end, tid, f.previous, now, TANK_CONTACT_RADIUS)
            {
                if best.map_or(true, |(bh, bid)| h < bh || (h == bh && tid < bid)) {
                    best = Some((h, tid));
                }
            }
        }
        let wall = ar.geometry.wall_contact(start, end, 0.0, &[], false);
        let contact = best.map_or(false, |(h, _)| wall.map_or(true, |w| h <= w));
        if contact {
            let tid = best.unwrap().1;
            if ar.projectile_blocked(id, tid, now) {
                return Some(vec![expired(f.id)]);
            }
        }
        if contact || wall.is_some() || now >= f.finish {
            let frac = if contact {
                best.unwrap().0
            } else {
                wall.unwrap_or(1.0)
            };
            let pos = point_at(start, end, frac);
            let water = ar.water_rects(now);
            let mut packets = Vec::new();
            for &tid in &targets {
                if !ar.is_area_targetable(tid) || dist(pos, ar.a(tid).position_at(now)) > 90.0 {
                    continue;
                }
                let excl: Vec<_> = if ar.a(tid).info.flag("map_object") {
                    ar.a(tid).map_rect.into_iter().collect()
                } else {
                    vec![]
                };
                if ar
                    .geometry
                    .wall_contact(pos, ar.a(tid).position_at(now), 0.0, &excl, false)
                    .is_some()
                {
                    continue;
                }
                if rect_contact(pos, ar.a(tid).position_at(now), &water, 0.0).is_some() {
                    continue;
                }
                let mult = if ar.a(tid).info.flag("base") || ar.a(tid).info.flag("map_turret") {
                    dl("1.5")
                } else {
                    Dec::ONE
                };
                let mut opt = Dmg::to(tid);
                opt.school = School::Physical;
                opt.basic = true;
                opt.source_generation = Some(f.source_generation);
                opt.attacker_ap = Some(f.raw);
                packets.extend(ar.damage(id, f.raw * mult, now, opt).0);
            }
            packets.push(blown(f.id));
            return Some(packets);
        }
        f.previous = now;
        ar.q(
            id,
            (now + 20).min(f.finish),
            Kind::Flight(Box::new(f.clone())),
        );
        Some(vec![])
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct BaseWave {
    pub index: usize,
    pub point: i64,
    pub camp: u8,
    pub template: i64,
    pub position: P,
    pub interval_ms: i64,
    pub due_at: i64,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct BaseModeState {
    pub waves: Vec<BaseWave>,
}

impl BaseModeState {
    pub fn install(ar: &mut Arena) -> Self {
        let begin = ar.pk.as_ref().map(|p| p.begin).unwrap_or(0);
        for a in ar.actors.values_mut() {
            if !a.info.npc() {
                a.info.battle_level = 1;
                a.info.battle_exp = 0;
            }
        }
        let mut waves = Vec::new();
        if let Some(arr) = ar
            .geometry
            .data
            .get("base_waves")
            .and_then(|v| v.as_array())
        {
            for (i, w) in arr.iter().enumerate() {
                let pos = w.get("position").and_then(|v| v.as_array());
                let x = pos.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0);
                let y = pos.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0);
                let begin_s = w
                    .get("begin_seconds")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(10);
                let int_s = w
                    .get("interval_seconds")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(30)
                    .max(5);
                let tpl = w.get("template").and_then(|v| v.as_i64()).unwrap_or(2432);
                let point = w.get("point").and_then(|v| v.as_i64()).unwrap_or(0);
                waves.push(BaseWave {
                    index: i,
                    point,
                    camp: w.get("camp").and_then(|v| v.as_u64()).unwrap_or(1) as u8,
                    template: tpl,
                    position: (x, y),
                    interval_ms: int_s * 1000,
                    due_at: begin + begin_s * 1000,
                });
            }
        }
        Self { waves }
    }

    pub fn tick(&mut self, ar: &mut Arena, now: i64) -> Packets {
        let mut packets = Vec::new();
        for w in &mut self.waves {
            if now < w.due_at {
                continue;
            }
            let ident = ar.new_id(5);
            let mut info = Info {
                acct_id: 0,
                name: "Robot Siêu Cấp".into(),
                tank_id: 10000019,
                tank_level: 1,
                human: false,
                in_room: true,
                ..Default::default()
            };
            info.extra.insert("npc_template".into(), json!(w.template));
            info.extra.insert("base_robot".into(), json!(true));
            info.extra.insert("wave_index".into(), json!(w.index));
            info.extra.insert("point".into(), json!(w.point));
            ar.spawn_actor_kit(ident, info, w.camp, w.position, &BASE_ROBOT_KIT);
            let a = ar.am(ident);
            a.hp = d(2598);
            a.max_hp = d(2598);
            a.last_speed = 90;
            for (k, v) in [
                ("iHp", "2598"),
                ("iAttack", "730.8"),
                ("iEgAtk", "730.8"),
                ("iArmor", "191"),
                ("iEgArmor", "191"),
                ("iCentesis", "0"),
                ("iEgCtsis", "0"),
                ("iSpeed", "90"),
                ("nFireRange", "650"),
                ("iFireInterv", "2400"),
                ("iMp", "0"),
            ] {
                a.stats.insert(k.into(), v.into());
            }
            let body = W::default()
                .u32(ar.scene_id)
                .u32(ident)
                .u32(w.template as u32)
                .i16(pyround(w.position.0) as i16)
                .i16(pyround(w.position.1) as i16)
                .i32(ceil_i(d(2598)) as i32)
                .u8(w.camp)
                .i32(2598)
                .u32(0)
                .i32(0)
                .u16(0)
                .done();
            packets.push(Packet::new(1556, body));
            w.due_at += w.interval_ms;
        }
        packets
    }

    pub fn respawn_delay(begin_ms: i64, now: i64) -> i64 {
        (5000 * (1 + (now - begin_ms).max(0) / 120_000)).min(30_000)
    }
}

/// Exact port of `base_mode.py::goal(arena, actor, seen, now, brain=None)`.
pub fn goal(
    ar: &mut Arena,
    id: u32,
    seen: &[super::super::bot::Obs],
    now: i64,
) -> Option<(String, P)> {
    let pos = ar.a(id).position_at(now);
    let camp = ar.a(id).camp;
    let home_id = ar
        .actors
        .values()
        .find(|a| a.info.flag("base") && a.camp == camp)?
        .id;
    let enemy_home_id = ar
        .actors
        .values()
        .find(|a| a.info.flag("base") && a.camp != camp)?
        .id;
    let home_pos = ar.a(home_id).position;
    if let Some(b) = ar.bots.brains.get_mut(&id) {
        b.siege_target = None;
    }
    let threats: Vec<&super::super::bot::Obs> = seen
        .iter()
        .filter(|s| !s.barrier && !s.structure && dist(s.pos, home_pos) < 660.0)
        .collect();
    if !threats.is_empty() {
        let mut team: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| a.alive() && a.camp == camp && !a.info.npc())
            .map(|a| a.id)
            .collect();
        team.sort_by(|&a, &b| {
            let da = dist(ar.a(a).position_at(now), home_pos);
            let db = dist(ar.a(b).position_at(now), home_pos);
            da.partial_cmp(&db)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.cmp(&b))
        });
        let defenders = (threats.len() + 1).min(3);
        if team.iter().take(defenders).any(|&aid| aid == id) {
            let nearest = threats
                .iter()
                .min_by(|a, b| {
                    dist(pos, a.pos)
                        .partial_cmp(&dist(pos, b.pos))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap();
            return Some(("base_defend".into(), nearest.pos));
        }
    }
    let enemy_unlocks = super::super::map_objects::unlocked_by(ar, enemy_home_id);
    let mut structures: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| {
            a.alive()
                && a.camp != camp
                && (a.info.flag("base") || a.info.flag("map_turret"))
                && !super::super::map_objects::turret_locked(ar, a.id)
        })
        .map(|a| a.id)
        .collect();
    structures.sort_by(|&a, &b| {
        let key = |aid: u32| -> (u8, f64, u32) {
            let act = ar.a(aid);
            let prio = if act.info.flag("base") {
                0
            } else if enemy_unlocks.contains(&aid) {
                1
            } else {
                2
            };
            (prio, dist(pos, act.position), aid)
        };
        let ka = key(a);
        let kb = key(b);
        ka.0.cmp(&kb.0)
            .then_with(|| ka.1.partial_cmp(&kb.1).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| ka.2.cmp(&kb.2))
    });
    for &tid in &structures {
        if let Some(dest) = super::super::bot::firing_position(ar, id, tid, now, None) {
            if let Some(b) = ar.bots.brains.get_mut(&id) {
                b.siege_target = Some(tid);
            }
            return Some(("base_push".into(), dest));
        }
    }
    let fallback_id = structures.first().copied().unwrap_or(enemy_home_id);
    Some(("clear_path".into(), ar.a(fallback_id).position))
}

/// Exact port of `base_mode.py::targets(actor, brain, seen, tanks, allies, objective, now)`.
pub fn targets(
    ar: &Arena,
    id: u32,
    seen: &[super::super::bot::Obs],
    tanks: &[super::super::bot::Obs],
    allies: &[u32],
    objective: Option<&(String, P)>,
    now: i64,
) -> Vec<super::super::bot::Obs> {
    let pos = ar.a(id).position_at(now);
    if let Some((lbl, opos)) = objective {
        if lbl == "base_defend" {
            return seen
                .iter()
                .filter(|s| !s.barrier && !s.structure && dist(s.pos, *opos) <= 360.0)
                .cloned()
                .collect();
        }
    }
    let close: Vec<super::super::bot::Obs> = tanks
        .iter()
        .filter(|s| {
            let d_me = dist(pos, s.pos);
            if d_me <= 360.0 {
                return true;
            }
            if d_me <= 600.0 {
                return allies.iter().any(|&aid| {
                    let a = ar.a(aid);
                    let hp_r = (a.hp / a.max_hp.max(Dec::ONE))
                        .to_string()
                        .parse::<f64>()
                        .unwrap_or(1.0);
                    hp_r < 0.6 && dist(a.position_at(now), s.pos) <= 240.0
                });
            }
            false
        })
        .cloned()
        .collect();
    if !close.is_empty() {
        return close;
    }
    if let Some(st) = ar.bots.brains.get(&id).and_then(|b| b.siege_target) {
        let siege: Vec<super::super::bot::Obs> =
            seen.iter().filter(|s| s.id == st).cloned().collect();
        if !siege.is_empty() {
            return siege;
        }
    }
    seen.iter()
        .filter(|s| s.barrier || (s.objective && !s.structure && dist(pos, s.pos) <= 360.0))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progressive_respawn_delay_scales_and_caps() {
        assert_eq!(BaseModeState::respawn_delay(0, 0), 5_000);
        assert_eq!(BaseModeState::respawn_delay(0, 119_999), 5_000);
        assert_eq!(BaseModeState::respawn_delay(0, 120_000), 10_000);
        assert_eq!(BaseModeState::respawn_delay(0, 360_000), 20_000);
        assert_eq!(BaseModeState::respawn_delay(0, 999_999), 30_000);
    }
}
