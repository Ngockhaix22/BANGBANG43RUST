//! Port of `d:\BANGBANG\server\quicksand_map.py`: Map 170 tornadoes, S1501 battle notices, and map bonus buffs.

use super::super::arena::{Actor, Arena, Info};
use super::super::geometry::{dist, pyround, P};
use super::super::kits::Kit;
use super::super::num::{d, Dec};
use super::super::protocol::{move_event, Packet, Packets, Scene, W};
use serde_json::json;
use std::any::Any;

pub const BONUSES: [i64; 3] = [10400231, 10400232, 10400233];
pub const NOTICE_ID: i32 = 3996;
pub const TORNADO_TEMPLATE: u32 = 3260216;

/// Build S1501 (`SystemErrorMessage` -> `SystemTipTool`) battle notice packet.
pub fn notice(text: &str) -> Packet {
    let raw = text.as_bytes();
    let mut body = W::default()
        .u32(0)
        .i32(NOTICE_ID)
        .u16(1)
        .u16(raw.len() as u16)
        .done();
    body.extend_from_slice(raw);
    Packet::new(1501, body)
}

#[derive(Clone, Debug, Default)]
pub struct TornadoState {
    pub spawn_due_at: i64,
    pub spawn_ms: i64,
    pub warned: bool,
    pub next_tick_at: i64,
    pub route: Vec<P>,
    pub route_index: usize,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct WindObs {
    pub pos: P,
    pub velocity: P,
    pub observed_at: i64,
}

pub struct TornadoKit;
pub static TORNADO_KIT: TornadoKit = TornadoKit;

impl Kit for TornadoKit {
    fn name(&self) -> &'static str {
        "tornado"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(TornadoState::default())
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

    fn on_spawn(&self, _ar: &mut Arena, _id: u32, _now: i64) -> Packets {
        vec![]
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn commit_hp_override(
        &self,
        _ar: &mut Arena,
        _id: u32,
        _hp: Dec,
        _now: i64,
        _critical: bool,
    ) -> Option<Packets> {
        Some(vec![])
    }

    fn cc_immune(&self, _ar: &Arena, _id: u32, _now: i64) -> bool {
        true
    }

    fn reject_buff(
        &self,
        _ar: &Arena,
        id: u32,
        _row: &super::super::data::Row,
        source: u32,
        _now: i64,
    ) -> bool {
        use super::super::data::RowExt;
        !(source == id && _row.i("nBuffId") == 10400192)
    }
}

pub fn tornado_snapshot(ar: &Arena, id: u32, now: i64) -> Packet {
    let pos = ar.a(id).position_at(now);
    let body = W::default()
        .u32(ar.scene_id)
        .u32(id)
        .u32(TORNADO_TEMPLATE)
        .i16(pyround(pos.0) as i16)
        .i16(pyround(pos.1) as i16)
        .i32(-1)
        .u8(0)
        .i32(-1)
        .u32(0)
        .i32(0)
        .u16(0)
        .done();
    Packet::new(1556, body)
}

pub fn install(ar: &mut Arena) {
    let defs: Vec<serde_json::Value> = ar
        .geometry
        .data
        .get("tornadoes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let begin = ar.pk.as_ref().map(|p| p.begin).unwrap_or(0);
    let intro = ar.pk.as_ref().map(|p| p.intro_until).unwrap_or(0);
    for def in defs {
        let ident = ar.new_id(5);
        let pos_a = def.get("position").and_then(|v| v.as_array());
        let spawn = (
            pos_a.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0),
            pos_a.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0),
        );
        let spawn_ms = def.get("spawn_ms").and_then(|v| v.as_i64()).unwrap_or(0);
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
                let (before, p, after) = (points[i - 1], points[i], points[i + 1]);
                if (p.0 - before.0, p.1 - before.1) != (after.0 - p.0, after.1 - p.1) {
                    route.push(p);
                }
            }
            if points.len() > 1 {
                route.push(*points.last().unwrap());
            }
        }

        let mut info = Info::default();
        info.tank_id = 10000019;
        info.tank_level = 1;
        info.in_room = true;
        info.name = "Lốc Xoáy".into();
        info.extra
            .insert("npc_template".into(), json!(TORNADO_TEMPLATE));
        info.extra.insert("tornado".into(), json!(true));
        info.extra.insert("untargetable".into(), json!(true));
        info.extra.insert("damage_immune".into(), json!(true));
        info.extra.insert("spawn_ms".into(), json!(spawn_ms));

        ar.spawn_actor_kit(ident, info, 0, spawn, &TORNADO_KIT);
        let a = ar.am(ident);
        a.stats.insert("iHp".into(), "1".into());
        a.stats.insert("iSpeed".into(), "100".into());
        a.stats.insert("iMp".into(), "0".into());
        a.hp = Dec::ZERO;
        a.max_hp = d(1);
        a.cooldowns.clear();
        let st = a.st_mut::<TornadoState>();
        st.spawn_due_at = (begin + spawn_ms).max(intro);
        st.spawn_ms = spawn_ms;
        st.route = route;
        st.route_index = 1;
    }
}

pub fn apply_bonuses(ar: &mut Arena, id: u32, now: i64) -> Packets {
    if ![1, 4, 12, 14, 17, 21, 34, 35, 36, 50, 70, 169, 170].contains(&ar.geometry.id) {
        return vec![];
    }
    if ar.a(id).info.npc() || !ar.a(id).alive() {
        return vec![];
    }
    let mut packets = Vec::new();
    for b in BONUSES {
        if !ar.has_buff(id, b, now) {
            packets.extend(ar.buff(id, b, now, None, Some(-1), Some(1), false));
        }
    }
    packets
}

pub fn advance_tornado(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let mut packets = Vec::new();
    if !ar.a(id).alive() {
        let (due, warned, spawn_ms) = {
            let st = ar.a(id).st::<TornadoState>();
            (st.spawn_due_at, st.warned, st.spawn_ms)
        };
        if now < due {
            if !warned && now >= due - 3000 {
                ar.am(id).st_mut::<TornadoState>().warned = true;
                packets.push(notice("Lốc xoáy mới xuất hiện sau 3 giây!"));
            }
            return packets;
        }
        ar.am(id).hp = d(1);
        ar.am(id).st_mut::<TornadoState>().warned = true;
        let text = if spawn_ms == 0 {
            "Lốc đầu đã xuất hiện: né lốc để tránh hất 1,5s và chậm dần; không gây sát thương."
        } else {
            "Lốc xoáy đã xuất hiện — chú ý né tránh!"
        };
        packets.push(tornado_snapshot(ar, id, now));
        packets.push(notice(text));
        packets.extend(ar.buff(id, 10400192, now, None, Some(-1), None, false));
    }

    if let Some((_, dest, _, fin)) = ar.a(id).motion {
        if now >= fin {
            ar.am(id).position = dest;
            ar.am(id).motion = None;
            let st = ar.am(id).st_mut::<TornadoState>();
            st.route_index += 1;
            if st.route_index >= st.route.len() {
                st.route_index = 1;
            }
        }
    }

    if ar.a(id).motion.is_none() {
        let start = ar.a(id).position;
        let dest = {
            let st = ar.a(id).st::<TornadoState>();
            st.route.get(st.route_index).copied()
        };
        if let Some(dest) = dest {
            let dur = pyround(dist(start, dest) * 10.0).max(1);
            ar.am(id).motion = Some((start, dest, now, now + dur));
            ar.am(id).motion_kind = 3;
            packets.push(
                Scene {
                    moves: vec![move_event(dest, 100, 3, id)],
                    ..Default::default()
                }
                .packet(),
            );
        }
    }

    if now >= ar.a(id).st::<TornadoState>().next_tick_at {
        ar.am(id).st_mut::<TornadoState>().next_tick_at = now + 200;
        let pos = ar.a(id).position_at(now);
        let targets: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                !a.info.npc()
                    && a.alive()
                    && ar.is_area_targetable(a.id)
                    && !ar.has_buff(a.id, 10400196, now)
                    && dist(pos, a.position_at(now)) <= 120.0
                    && !ar.cc_immune(a.id, now, false)
            })
            .map(|a| a.id)
            .collect();
        for tid in targets {
            packets.extend(ar.b(id, 10400191, now, Some(tid)));
            packets.extend(ar.b(id, 10400193, now, Some(tid)));
            packets.extend(ar.b(id, 10400196, now, Some(tid)));
        }
    }
    packets
}

pub fn tick(ar: &mut Arena, now: i64) -> Packets {
    if ar.geometry.id != 170 {
        return vec![];
    }
    if ar
        .pk
        .as_ref()
        .map_or(true, |p| p.finished || now < p.intro_until)
    {
        return vec![];
    }
    let ids: Vec<(u32, bool, bool)> = ar
        .actors
        .values()
        .map(|a| (a.id, a.info.flag("tornado"), a.alive() && !a.info.npc()))
        .collect();
    let mut packets = Vec::new();
    for (id, is_tornado, is_hero) in ids {
        if is_tornado {
            packets.extend(advance_tornado(ar, id, now));
        } else if is_hero {
            packets.extend(apply_bonuses(ar, id, now));
        }
    }
    packets
}

pub fn observe(ar: &Arena, actor_id: u32, now: i64) -> Vec<WindObs> {
    let pos = ar.a(actor_id).position_at(now);
    let mut seen = Vec::new();
    for wind in ar.actors.values() {
        if !wind.info.flag("tornado") || !wind.alive() {
            continue;
        }
        let point = wind.position_at(now);
        if dist(pos, point) > 600.0
            || ar
                .geometry
                .wall_contact(pos, point, 0.0, &[], false)
                .is_some()
        {
            continue;
        }
        let velocity = if let Some((s, e, b, f)) = wind.motion {
            let span = (f - b).max(1) as f64;
            ((e.0 - s.0) * 1000.0 / span, (e.1 - s.1) * 1000.0 / span)
        } else {
            (0.0, 0.0)
        };
        seen.push(WindObs {
            pos: point,
            velocity,
            observed_at: now,
        });
    }
    seen
}

pub fn evade(ar: &Arena, actor_id: u32, winds: &[WindObs], now: i64) -> Option<P> {
    let pos = ar.a(actor_id).position_at(now);
    let water = ar.water_rects(now);
    for w in winds {
        let age = (now - w.observed_at) as f64 / 1000.0;
        if !(0.0 < age && age < 1.0) {
            continue;
        }
        let center = (
            w.pos.0 + w.velocity.0 * (age + 0.4),
            w.pos.1 + w.velocity.1 * (age + 0.4),
        );
        if dist(pos, center) > 210.0 {
            continue;
        }
        let angle = (pos.1 - center.1).atan2(pos.0 - center.0);
        for offset in [0.0, 0.8, -0.8] {
            let dest = (
                pyround(pos.0 + (angle + offset).cos() * 144.0) as f64,
                pyround(pos.1 + (angle + offset).sin() * 144.0) as f64,
            );
            if ar.geometry.walk_end(pos, dest, &water) == dest {
                return Some(dest);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_packet_layout_matches_python() {
        let pkt = notice("Test");
        assert_eq!(pkt.mid, 1501);
        // u32(0) + i32(3996) + u16(1) + u16(4) + b"Test"
        assert_eq!(pkt.body.len(), 4 + 4 + 2 + 2 + 4);
    }
}
