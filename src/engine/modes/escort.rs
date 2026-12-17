//! Port of `d:\BANGBANG\server\escort_mode.py` (Map 70 two-team BombCart escort race).

use super::super::arena::{Actor, Arena, Info};
use super::super::data::Row;
use super::super::geometry::{dist, pyround, P};
use super::super::kits::Kit;
use super::super::num::{ceil_i, d, Dec};
use super::super::pk;
use super::super::protocol::{move_event, removed, stop_move, Packet, Packets, Scene, W};
use serde_json::json;
use std::any::Any;
use std::collections::HashSet;

pub const SPEEDS: [i64; 6] = [0, 50, 60, 70, 75, 80];

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct BombCartState {
    pub route: Vec<P>,
    pub route_lengths: Vec<f64>,
    pub route_index: usize,
    pub cart_speed: i64,
    pub herders: Vec<u32>,
    pub herder_buff: i64,
    pub cart_buffs: HashSet<i64>,
}

pub struct BombCartKit;
pub static BOMB_CART_KIT: BombCartKit = BombCartKit;

impl Kit for BombCartKit {
    fn name(&self) -> &'static str {
        "bomb_cart"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(BombCartState::default())
    }

    fn dump_state(&self, state: &dyn Any) -> serde_json::Value {
        state
            .downcast_ref::<BombCartState>()
            .and_then(|s| serde_json::to_value(s).ok())
            .unwrap_or(serde_json::Value::Null)
    }

    fn restore_state(
        &self,
        _actor: &Actor,
        data: &serde_json::Value,
        _delta_ms: i64,
    ) -> Box<dyn Any + Send> {
        Box::new(serde_json::from_value::<BombCartState>(data.clone()).unwrap_or_default())
    }

    fn slots(&self) -> &'static [u8] {
        &[]
    }

    fn cast(
        &self,
        _ar: &mut Arena,
        _id: u32,
        _slot: u8,
        _start: P,
        _dest: P,
        _target: u32,
        _now: i64,
    ) -> Packets {
        vec![]
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        vec![snapshot(ar, id, now)]
    }

    fn extra_reductions(
        &self,
        ar: &Arena,
        id: u32,
        _attacker: u32,
        _basic: bool,
        now: i64,
    ) -> Vec<Dec> {
        let pos = ar.a(id).position_at(now);
        let camp = ar.a(id).camp;
        let escorted = ar.actors.values().any(|a| {
            a.camp == camp
                && a.alive()
                && !a.info.npc()
                && !ar.is_untargetable(a.id)
                && !ar.buff_types(a.id, now).contains(&26)
                && dist(pos, a.position_at(now)) <= 200.0
        });
        if escorted {
            vec![super::super::num::dl(".9")]
        } else {
            vec![]
        }
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn cc_immune(&self, _ar: &Arena, _id: u32, _now: i64) -> bool {
        true
    }

    fn reject_buff(&self, ar: &Arena, id: u32, _row: &Row, source: u32, _now: i64) -> bool {
        source != id && ar.a(source).camp == ar.a(id).camp
    }

    fn commit_hp_override(
        &self,
        ar: &mut Arena,
        id: u32,
        hp: Dec,
        now: i64,
        critical: bool,
    ) -> Option<Packets> {
        if !ar.a(id).alive() || hp >= ar.a(id).hp {
            return Some(vec![]);
        }
        let mut packets = ar.commit_hp_base(id, hp, now, critical);
        if !ar.a(id).alive() {
            let (herders, hbuff) = {
                let st = ar.am(id).st_mut::<BombCartState>();
                let h = std::mem::take(&mut st.herders);
                let b = st.herder_buff;
                st.herder_buff = 0;
                st.cart_buffs.clear();
                st.cart_speed = 0;
                st.route_index = 1;
                (h, b)
            };
            for hid in herders {
                if ar.a(hid).buff_sources.get(&hbuff).copied() == Some(id) {
                    packets.extend(ar.remove_buff(hid, hbuff, now, false));
                }
            }
            let spawn = ar.a(id).spawn;
            ar.am(id).position = spawn;
            ar.am(id).motion = None;
            packets.push(removed(id));
        }
        Some(packets)
    }

    fn respawn_override(
        &self,
        ar: &mut Arena,
        id: u32,
        now: i64,
        generation: u32,
    ) -> Option<Packets> {
        if ar.a(id).alive() || ar.a(id).generation != generation {
            return Some(vec![]);
        }
        let a = ar.am(id);
        a.generation += 1;
        a.hp = a.max_hp;
        a.respawn_at = 0;
        a.position = a.spawn;
        a.motion = None;
        a.forced_until = 0;
        a.damage_credit = None;
        Some(vec![snapshot(ar, id, now)])
    }
}

pub fn snapshot(ar: &Arena, id: u32, now: i64) -> Packet {
    let a = ar.a(id);
    let pos = a.position_at(now);
    let body = W::default()
        .u32(ar.scene_id)
        .u32(id)
        .u32(1601)
        .i16(pyround(pos.0) as i16)
        .i16(pyround(pos.1) as i16)
        .i32(ceil_i(a.hp) as i32)
        .u8(a.camp)
        .i32(7500)
        .u32(0)
        .i32(0)
        .u16(0)
        .done();
    Packet::new(1556, body)
}

pub fn progress(ar: &Arena, id: u32, now: i64) -> f64 {
    let a = ar.a(id);
    if !a.alive() {
        return 0.0;
    }
    let st = a.st::<BombCartState>();
    if st.route_index >= st.route.len() || st.route_lengths.is_empty() {
        return 1.0;
    }
    let total: f64 = st.route_lengths.iter().sum();
    if total <= 0.0 {
        return 1.0;
    }
    let prev: f64 = st.route_lengths[..st.route_index.saturating_sub(1)]
        .iter()
        .sum();
    let cur = dist(st.route[st.route_index - 1], a.position_at(now));
    // Python round(progress, 8) before comparison.
    let ratio = ((prev + cur) / total).min(1.0);
    format!("{ratio:.8}").parse().unwrap_or(ratio)
}

pub fn install(ar: &mut Arena) {
    let defs = ar
        .geometry
        .data
        .get("bomb_carts")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for def in defs {
        let id = ar.new_id(5);
        let camp = def.get("camp").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
        let pos_a = def.get("position").and_then(|v| v.as_array());
        let spawn = (
            pos_a.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0),
            pos_a.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0),
        );
        let mut info = Info {
            acct_id: 0,
            name: "Xe Bom".into(),
            tank_id: 10000019,
            tank_level: 1,
            human: false,
            in_room: true,
            ..Default::default()
        };
        info.extra.insert("npc_template".into(), json!(1601));
        info.extra.insert("bomb_cart".into(), json!(true));
        ar.spawn_actor_kit(id, info, camp, spawn, &BOMB_CART_KIT);
        let a = ar.am(id);
        a.hp = d(7500);
        a.max_hp = d(7500);
        for (k, v) in [
            ("iHp", "7500"),
            ("iArmor", "113"),
            ("iEgArmor", "113"),
            ("iSpeed", "20"),
            ("iAttack", "0"),
            ("iEgAtk", "0"),
        ] {
            a.stats.insert(k.into(), v.into());
        }
        let points: Vec<P> = def
            .get("route")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?)))
                    .collect()
            })
            .unwrap_or_default();
        let mut route = Vec::new();
        if !points.is_empty() {
            route.push(points[0]);
            for i in 1..points.len().saturating_sub(1) {
                let (a_p, p, b_p) = (points[i - 1], points[i], points[i + 1]);
                if (p.0 - a_p.0) * (b_p.1 - p.1) != (p.1 - a_p.1) * (b_p.0 - p.0) {
                    route.push(p);
                }
            }
            if points.len() > 1 {
                route.push(*points.last().unwrap());
            }
        }
        let lengths: Vec<f64> = route.windows(2).map(|w| dist(w[0], w[1])).collect();
        let st = a.st_mut::<BombCartState>();
        st.route = route;
        st.route_lengths = lengths;
        st.route_index = 1;
    }
}

pub fn tick(ar: &mut Arena, now: i64) -> Packets {
    let carts: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| a.info.flag("bomb_cart"))
        .map(|a| a.id)
        .collect();
    let mut packets = Vec::new();
    let mut done = false;
    for cid in carts {
        if !ar.a(cid).alive() {
            continue;
        }
        if let Some((_, dest, _, fin)) = ar.a(cid).motion {
            if now >= fin {
                ar.am(cid).position = dest;
                ar.am(cid).motion = None;
                ar.am(cid).st_mut::<BombCartState>().route_index += 1;
            }
        }
        if ar.a(cid).st::<BombCartState>().route_index
            >= ar.a(cid).st::<BombCartState>().route.len()
        {
            done = true;
            continue;
        }
        let pos = ar.a(cid).position_at(now);
        let camp = ar.a(cid).camp;
        let friends: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                a.alive()
                    && !a.info.npc()
                    && !ar.is_untargetable(a.id)
                    && !ar.buff_types(a.id, now).contains(&26)
                    && a.camp == camp
                    && dist(pos, a.position_at(now)) <= 200.0
            })
            .map(|a| a.id)
            .collect();
        let opponents = ar
            .actors
            .values()
            .filter(|a| {
                a.alive()
                    && !a.info.npc()
                    && !ar.is_untargetable(a.id)
                    && !ar.buff_types(a.id, now).contains(&26)
                    && a.camp != camp
                    && matches!(a.camp, 1 | 2)
                    && dist(pos, a.position_at(now)) <= 200.0
            })
            .count();
        let contested = opponents > 0 && opponents >= friends.len();
        let speed = if friends.len() > opponents {
            SPEEDS[friends.len().min(5)]
        } else {
            0
        };
        if speed != ar.a(cid).st::<BombCartState>().cart_speed {
            ar.am(cid).st_mut::<BombCartState>().cart_speed = 0;
            if ar.a(cid).motion.is_some() {
                let cur = ar.a(cid).position_at(now);
                ar.am(cid).position = cur;
                ar.am(cid).motion = None;
                packets.push(stop_move(ar.scene_id, cid, cur));
            }
        }
        // sync_effects(friends, contested, now)
        let count = friends.len().min(5) as i64;
        let buff = if count > 0 {
            7_000_000 + count * 10 + 1
        } else {
            0
        };
        let (prev_herders, prev_hbuff, prev_cbuffs) = {
            let st = ar.a(cid).st::<BombCartState>();
            (st.herders.clone(), st.herder_buff, st.cart_buffs.clone())
        };
        for &hid in &prev_herders {
            if !friends.contains(&hid) || buff != prev_hbuff {
                if ar
                    .actors
                    .get(&hid)
                    .and_then(|a| a.buff_sources.get(&prev_hbuff).copied())
                    == Some(cid)
                {
                    packets.extend(ar.remove_buff(hid, prev_hbuff, now, false));
                }
            }
        }
        for &fid in &friends {
            if !ar.has_buff(fid, buff, now) {
                packets.extend(ar.buff(cid, buff, now, Some(fid), Some(-1), None, false));
            }
        }
        let mut sorted_herders = friends.clone();
        sorted_herders.sort_unstable();
        let mut desired: Vec<i64> = Vec::new();
        if count > 0 {
            desired.push(7_000_000 + count * 10 + 3);
        }
        if count > 0 && !contested {
            desired.push(7_000_000 + count * 10 + 2);
            desired.push(7_000_000 + count * 10 + 4);
        } else {
            desired.push(if contested { 7_000_056 } else { 7_000_055 });
        }
        desired.sort_by_key(|&x| x & 7);
        let desired_set: HashSet<i64> = desired.iter().copied().collect();
        let mut to_remove: Vec<i64> = prev_cbuffs.difference(&desired_set).copied().collect();
        to_remove.sort_by_key(|&x| x & 7);
        for tpl in to_remove {
            packets.extend(ar.remove_buff(cid, tpl, now, false));
        }
        for &tpl in &desired {
            if !ar.has_buff(cid, tpl, now) {
                packets.extend(ar.buff(cid, tpl, now, None, Some(-1), None, false));
            }
        }
        {
            let st = ar.am(cid).st_mut::<BombCartState>();
            st.herders = sorted_herders;
            st.herder_buff = buff;
            st.cart_buffs = desired_set;
        }
        if speed > 0 && ar.a(cid).motion.is_none() {
            let start = ar.a(cid).position_at(now);
            let idx = ar.a(cid).st::<BombCartState>().route_index;
            let dest = ar.a(cid).st::<BombCartState>().route[idx];
            let dur = pyround(dist(start, dest) * 1000.0 / speed as f64).max(1);
            ar.am(cid).st_mut::<BombCartState>().cart_speed = speed;
            ar.am(cid).motion_kind = 3;
            ar.am(cid).motion = Some((start, dest, now, now + dur));
            packets.push(
                Scene {
                    moves: vec![move_event(dest, speed, 3, cid)],
                    ..Default::default()
                }
                .packet(),
            );
        }
        if progress(ar, cid, now) >= 1.0 {
            done = true;
        }
    }
    if done {
        packets.extend(pk::finish(ar, now));
    }
    packets
}

/// Exact port of `escort_mode.py::goal(arena, actor, seen, now)`.
pub fn goal(
    ar: &mut Arena,
    id: u32,
    seen: &[super::super::bot::Obs],
    now: i64,
) -> Option<(String, P)> {
    let camp = ar.a(id).camp;
    let own_id = ar
        .actors
        .values()
        .find(|a| a.info.flag("bomb_cart") && a.camp == camp)?
        .id;
    let enemy_id = ar
        .actors
        .values()
        .find(|a| a.info.flag("bomb_cart") && a.camp != camp)?
        .id;
    let own_pos = if ar.a(own_id).alive() {
        ar.a(own_id).position_at(now)
    } else {
        ar.a(own_id).spawn
    };
    let own_herders = ar.a(own_id).st::<BombCartState>().herders.clone();
    let volunteers: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| {
            if a.camp != camp
                || !a.alive()
                || a.info.npc()
                || ar.is_untargetable(a.id)
                || ar.buff_types(a.id, now).contains(&26)
            {
                return false;
            }
            let r = (a.hp / a.max_hp.max(Dec::ONE))
                .to_string()
                .parse::<f64>()
                .unwrap_or(0.0);
            (r >= 0.4 || a.id == id)
                && (!a.info.human || dist(a.position_at(now), own_pos) <= 200.0)
        })
        .map(|a| a.id)
        .collect();
    let opposition = seen
        .iter()
        .filter(|s| !s.objective && dist(s.pos, own_pos) <= 300.0)
        .count();
    let desired_count = if opposition == 0 {
        2
    } else {
        (opposition + 1).min(3)
    };
    let count = volunteers.len().min(desired_count.max(1));
    let mut escorts = volunteers.clone();
    escorts.sort_by(|&a, &b| {
        let key = |aid: u32| -> (f64, u32) {
            let bonus = if own_herders.contains(&aid) {
                180.0
            } else {
                0.0
            };
            (dist(ar.a(aid).position_at(now), own_pos) - bonus, aid)
        };
        let ka = key(a);
        let kb = key(b);
        ka.0.partial_cmp(&kb.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| ka.1.cmp(&kb.1))
    });
    escorts.truncate(count);
    let pushing = escorts.contains(&id) || !ar.a(enemy_id).alive();
    let cart_id = if pushing { own_id } else { enemy_id };
    let center = if ar.a(cart_id).alive() {
        ar.a(cart_id).position_at(now)
    } else {
        ar.a(cart_id).spawn
    };
    let dest = {
        let st = ar.a(cart_id).st::<BombCartState>();
        let idx = st.route_index.min(st.route.len().saturating_sub(1));
        st.route.get(idx).copied().unwrap_or(center)
    };
    let length = dist(center, dest).max(1.0);
    let (dx, dy) = ((dest.0 - center.0) / length, (dest.1 - center.1) / length);
    let team: Vec<u32> = if pushing {
        escorts
    } else {
        volunteers
            .into_iter()
            .filter(|a| !escorts.contains(a))
            .collect()
    };
    let slot = team.iter().position(|&a| a == id).unwrap_or(0);
    let side = (if slot % 2 == 0 { -1.0 } else { 1.0 }) * (if slot < 2 { 64.0 } else { 120.0 });
    let ahead = if pushing { 48.0 } else { 96.0 };
    let mut wanted = (
        center.0 + dx * ahead - dy * side,
        center.1 + dy * ahead + dx * side,
    );
    if ar.bots.navigation.is_none() {
        ar.bots.navigation = Some(super::super::bot::Navigation::new());
    }
    let mut nav = ar.bots.navigation.take().unwrap();
    let apos = ar.a(id).position_at(now);
    if let Some(source) = nav.nearest(&ar.geometry, apos) {
        let connected = nav.reachable(&ar.geometry, source);
        let base_x = pyround((center.0 - 12.0) / 24.0) as f64 * 24.0 + 12.0;
        let base_y = pyround((center.1 - 12.0) / 24.0) as f64 * 24.0 + 12.0;
        let mut best: Option<(f64, P)> = None;
        for x in -8..=8 {
            for y in -8..=8 {
                let p = (base_x + x as f64 * 24.0, base_y + y as f64 * 24.0);
                if connected.contains(&(p.0 as i64, p.1 as i64)) && dist(p, center) <= 180.0 {
                    let d_w = dist(p, wanted);
                    if best.map_or(true, |(bd, bp)| d_w < bd || (d_w == bd && p < bp)) {
                        best = Some((d_w, p));
                    }
                }
            }
        }
        if let Some((_, p)) = best {
            wanted = p;
        }
    }
    ar.bots.navigation = Some(nav);
    let label = if pushing {
        "bomb_escort"
    } else {
        "bomb_intercept"
    };
    Some((label.into(), ar.geometry.clamp_tank_position(wanted)))
}

/// Exact port of `escort_mode.py::targets(actor, seen, tanks, objective)`.
pub fn targets(
    ar: &Arena,
    id: u32,
    seen: &[super::super::bot::Obs],
    tanks: &[super::super::bot::Obs],
    objective: Option<&(String, P)>,
    now: i64,
) -> Vec<super::super::bot::Obs> {
    let pos = ar.a(id).position_at(now);
    let relevant: Vec<super::super::bot::Obs> = tanks
        .iter()
        .filter(|s| {
            dist(s.pos, pos) <= 360.0 || objective.map_or(false, |o| dist(s.pos, o.1) <= 300.0)
        })
        .cloned()
        .collect();
    if !relevant.is_empty() {
        return relevant;
    }
    seen.iter()
        .filter(|s| {
            s.barrier
                || s.bomb_cart
                || (s.structure
                    && (dist(pos, s.pos) <= 360.0
                        || objective.map_or(false, |o| dist(s.pos, o.1) <= 360.0)))
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escort_speed_table_matches_python() {
        assert_eq!(SPEEDS, [0, 50, 60, 70, 75, 80]);
    }
}
