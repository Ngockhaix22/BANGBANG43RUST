//! Port of `d:\BANGBANG\server\occupy_rules.py`: capture flags, S1565 snapshot, S1732 score tick, 3-flag double bonus.

use super::super::arena::Arena;
use super::super::geometry::{dist, P};
use super::super::pk;
use super::super::protocol::{Packet, Packets, W};

pub const RADIUS: f64 = 60.0;
pub const SCORE_INTERVAL: i64 = 3000;
pub const WIN_SCORE: i64 = 1000;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FlagWire {
    pub index: i32,
    pub camp: i32,
    pub locked: i32,
    pub progress: i32,
    pub score_time: u32,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Flag {
    pub index: i32,
    pub position: P,
    pub camp: u8,
    pub locked: i32,
    pub capture_ms: i64,
    pub score: i64,
    pub capture_camp: u8,
    pub capture_started_at: i64,
    pub score_due_at: i64,
    pub wire: Option<FlagWire>,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct OccupyState {
    pub flags: Vec<Flag>,
    pub flag_orders: std::collections::HashMap<
        u8,
        (Vec<u8>, Vec<u32>, i64, std::collections::HashMap<u32, i32>),
    >,
}

impl OccupyState {
    pub fn install(ar: &Arena) -> Self {
        let mut flags = Vec::new();
        if let Some(arr) = ar.geometry.data.get("flags").and_then(|v| v.as_array()) {
            for def in arr {
                let pos = def.get("position").and_then(|v| v.as_array());
                let x = pos.and_then(|a| a.first()?.as_f64()).unwrap_or(0.0);
                let y = pos.and_then(|a| a.get(1)?.as_f64()).unwrap_or(0.0);
                flags.push(Flag {
                    index: def.get("index").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    position: (x, y),
                    camp: def.get("camp").and_then(|v| v.as_u64()).unwrap_or(0) as u8,
                    locked: def.get("locked").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    capture_ms: def
                        .get("capture_ms")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(5000)
                        .max(1000),
                    score: def.get("score").and_then(|v| v.as_i64()).unwrap_or(10),
                    capture_camp: 0,
                    capture_started_at: 0,
                    score_due_at: 0,
                    wire: None,
                });
            }
        }
        Self {
            flags,
            flag_orders: std::collections::HashMap::new(),
        }
    }

    pub fn eligible(ar: &Arena, id: u32, now: i64) -> bool {
        let a = ar.a(id);
        a.alive()
            && matches!(a.camp, 1 | 2)
            && !a.info.npc()
            && !ar.is_untargetable(id)
            && !ar.in_stasis(id)
            && !ar.buff_types(id, now).contains(&26)
    }

    pub fn wire(f: &Flag, now: i64) -> FlagWire {
        let secs = if f.capture_camp != 0 {
            ((now - f.capture_started_at).max(0) / 1000).min(f.capture_ms / 1000) as i32
        } else {
            0
        };
        let progress = if f.capture_camp == 1 { -secs } else { secs };
        FlagWire {
            index: f.index,
            camp: f.camp as i32,
            locked: f.locked,
            progress,
            score_time: 0,
        }
    }

    pub fn snapshot(&self, now: i64) -> Packet {
        let mut w = W::default().u16(self.flags.len() as u16);
        for f in &self.flags {
            let fw = Self::wire(f, now);
            w = w
                .i32(fw.index)
                .i32(fw.camp)
                .i32(fw.locked)
                .i32(fw.progress)
                .u32(fw.score_time);
        }
        Packet::new(1565, w.done())
    }

    pub fn tick(&mut self, ar: &mut Arena, now: i64) -> Packets {
        let Some(pk_st) = ar.pk.as_ref() else {
            return vec![];
        };
        if pk_st.finished || now < pk_st.intro_until {
            return vec![];
        }
        let tanks: Vec<(u8, P)> = ar
            .actors
            .values()
            .filter(|a| Self::eligible(ar, a.id, now))
            .map(|a| (a.camp, a.position_at(now)))
            .collect();

        let mut packets = Vec::new();
        let mut changed = false;
        for f in &mut self.flags {
            let c1 = tanks
                .iter()
                .filter(|(c, p)| *c == 1 && dist(*p, f.position) <= RADIUS)
                .count();
            let c2 = tanks
                .iter()
                .filter(|(c, p)| *c == 2 && dist(*p, f.position) <= RADIUS)
                .count();
            let leading = if c1 > c2 {
                1
            } else if c2 > c1 {
                2
            } else {
                0
            };
            if f.locked != 0 || leading == 0 || leading == f.camp {
                f.capture_camp = 0;
                f.capture_started_at = 0;
            } else if leading != f.capture_camp {
                f.capture_camp = leading;
                f.capture_started_at = now;
            } else if now - f.capture_started_at >= f.capture_ms {
                f.camp = leading;
                f.capture_camp = 0;
                f.capture_started_at = 0;
                f.score_due_at = now + SCORE_INTERVAL;
            }
            let w = Self::wire(f, now);
            if f.wire.as_ref() != Some(&w) {
                f.wire = Some(w);
                changed = true;
            }
        }

        let double = self.flags.len() == 3
            && self.flags[0].camp != 0
            && self.flags.iter().all(|f| f.camp == self.flags[0].camp);

        for f in &mut self.flags {
            if f.camp != 0 && f.score_due_at != 0 && now >= f.score_due_at {
                let camp = f.camp as usize;
                let cur = ar.pk.as_ref().map(|p| p.scores[camp]).unwrap_or(0);
                let gain = (f.score * if double { 2 } else { 1 }).min((WIN_SCORE - cur).max(0));
                if let Some(p) = ar.pk.as_mut() {
                    p.scores[camp] += gain;
                }
                f.score_due_at = now + SCORE_INTERVAL;
                packets.push(Packet::new(
                    1732,
                    W::default()
                        .i32(f.index)
                        .i32(f.camp as i32)
                        .i32(gain as i32)
                        .done(),
                ));
            }
        }
        if changed {
            packets.insert(0, self.snapshot(now));
        }
        let max_score = ar
            .pk
            .as_ref()
            .map(|p| p.scores[1].max(p.scores[2]))
            .unwrap_or(0);
        if max_score >= WIN_SCORE {
            packets.extend(pk::finish(ar, now));
        }
        packets
    }
}

/// Exact port of `occupy_rules.py::goal(arena, actor, seen, now)` + `assignments`.
pub fn goal(
    ar: &mut Arena,
    id: u32,
    seen: &[super::super::bot::Obs],
    now: i64,
) -> Option<(String, P)> {
    let camp = ar.a(id).camp;
    let flags: Vec<Flag> = ar.modes.occupy.as_ref()?.flags.clone();
    if flags.is_empty() {
        return None;
    }
    let orders: Option<std::collections::HashMap<u32, i32>> = if flags.len() > 1 {
        let friends: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| {
                !a.info.human
                    && a.camp == camp
                    && OccupyState::eligible(ar, a.id, now)
                    && ar
                        .bots
                        .brains
                        .get(&a.id)
                        .map_or(true, |b| b.repair_goal.is_none())
            })
            .map(|a| a.id)
            .collect();
        let sig_camps: Vec<u8> = flags.iter().map(|f| f.camp).collect();
        let cached = ar
            .modes
            .occupy
            .as_ref()
            .and_then(|o| o.flag_orders.get(&camp))
            .filter(|(sc, sf, until, _)| *sc == sig_camps && *sf == friends && now < *until)
            .map(|(_, _, _, m)| m.clone());
        if let Some(m) = cached {
            Some(m)
        } else {
            let mut reports: std::collections::HashMap<u32, super::super::bot::Obs> =
                std::collections::HashMap::new();
            for &fid in &friends {
                if let Some(br) = ar.bots.brains.get(&fid) {
                    for s in &br.observations {
                        reports.insert(s.id, s.clone());
                    }
                }
            }
            for s in seen {
                reports.insert(s.id, s.clone());
            }
            let enemies: Vec<&super::super::bot::Obs> = reports
                .values()
                .filter(|s| !s.objective && now - s.observed_at <= 700)
                .collect();
            let mut tasks: Vec<(usize, usize, usize)> = Vec::new();
            for (fi, f) in flags.iter().enumerate() {
                let near = enemies
                    .iter()
                    .filter(|s| dist(s.pos, f.position) < 240.0)
                    .count();
                let present = ar
                    .actors
                    .values()
                    .filter(|a| {
                        a.info.human
                            && a.camp == camp
                            && OccupyState::eligible(ar, a.id, now)
                            && dist(a.position_at(now), f.position) <= RADIUS
                    })
                    .count();
                let count = if f.camp != camp || near > 0 {
                    (near + 1).min(4).saturating_sub(present)
                } else {
                    0
                };
                if count > 0 {
                    tasks.push((fi, count, near));
                }
            }
            let mut available = friends.clone();
            let mut result: std::collections::HashMap<u32, i32> = std::collections::HashMap::new();
            while !tasks.is_empty() && !available.is_empty() {
                let best_ti = (0..tasks.len())
                    .min_by(|&a, &b| {
                        let score_t = |ti: usize| -> f64 {
                            let (fi, _, near) = tasks[ti];
                            let f = &flags[fi];
                            let min_d = available
                                .iter()
                                .map(|&aid| dist(ar.a(aid).position_at(now), f.position))
                                .fold(f64::INFINITY, f64::min);
                            min_d - (f.score as f64) * 12.0
                                + if near >= available.len() { 450.0 } else { 0.0 }
                        };
                        score_t(a)
                            .partial_cmp(&score_t(b))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .unwrap();
                let (fi, count, _) = tasks.remove(best_ti);
                let f = &flags[fi];
                let mut squad = available.clone();
                squad.sort_by(|&a, &b| {
                    dist(ar.a(a).position_at(now), f.position)
                        .partial_cmp(&dist(ar.a(b).position_at(now), f.position))
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.cmp(&b))
                });
                squad.truncate(count);
                for aid in squad {
                    result.insert(aid, f.index);
                    available.retain(|&x| x != aid);
                }
            }
            for aid in available {
                let apos = ar.a(aid).position_at(now);
                let best_f = flags
                    .iter()
                    .min_by(|a, b| {
                        let score_f = |f: &Flag| -> f64 {
                            let assigned =
                                result.values().filter(|&&idx| idx == f.index).count() as f64;
                            dist(apos, f.position)
                                + assigned * 450.0
                                + if f.camp == camp { 450.0 } else { 0.0 }
                                - (f.score as f64) * 12.0
                        };
                        score_f(a)
                            .partial_cmp(&score_f(b))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .unwrap();
                result.insert(aid, best_f.index);
            }
            if let Some(occ) = ar.modes.occupy.as_mut() {
                occ.flag_orders
                    .insert(camp, (sig_camps, friends, now + 2400, result.clone()));
            }
            Some(result)
        }
    } else {
        None
    };

    let flag = orders
        .as_ref()
        .and_then(|o| o.get(&id).copied())
        .and_then(|idx| flags.iter().find(|f| f.index == idx))
        .unwrap_or(&flags[0]);
    let center = flag.position;
    let pos = ar.a(id).position_at(now);
    let enemies: Vec<&super::super::bot::Obs> = seen
        .iter()
        .filter(|s| dist(s.pos, center) < 480.0)
        .collect();
    let on_flag = enemies
        .iter()
        .filter(|s| dist(s.pos, center) <= RADIUS)
        .count();
    let mut friends: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| {
            a.camp == camp
                && OccupyState::eligible(ar, a.id, now)
                && (!a.info.human || dist(a.position_at(now), center) <= RADIUS)
                && (orders.is_none()
                    || a.info.human
                    || orders.as_ref().and_then(|o| o.get(&a.id).copied()) == Some(flag.index))
                && ar
                    .bots
                    .brains
                    .get(&a.id)
                    .map_or(true, |b| b.repair_goal.is_none())
        })
        .map(|a| a.id)
        .collect();
    friends.sort_by(|&a, &b| {
        let key = |aid: u32| {
            let act = ar.a(aid);
            let d_c = dist(act.position_at(now), center);
            let hp_r = (act.hp / act.max_hp.max(super::super::num::Dec::ONE))
                .to_string()
                .parse::<f64>()
                .unwrap_or(1.0);
            let not_front = !matches!(act.info.tank_id, 10000056 | 10000031);
            (d_c > RADIUS, hp_r < 0.4, not_front, d_c, aid)
        };
        let ka = key(a);
        let kb = key(b);
        ka.0.cmp(&kb.0)
            .then_with(|| ka.1.cmp(&kb.1))
            .then_with(|| ka.2.cmp(&kb.2))
            .then_with(|| ka.3.partial_cmp(&kb.3).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| ka.4.cmp(&kb.4))
    });
    let mut needed = (on_flag + 1).max(1).min(4);
    if orders.is_some() && flag.camp == camp && enemies.is_empty() {
        needed = 0;
    }
    let holders: Vec<u32> = friends.iter().copied().take(needed).collect();
    if let Some(slot) = holders.iter().position(|&x| x == id) {
        let offset = if needed > 1 {
            [(-48.0, 0.0), (48.0, 0.0), (0.0, -48.0), (0.0, 48.0)][slot]
        } else {
            (0.0, 0.0)
        };
        let mut dest = (center.0 + offset.0, center.1 + offset.1);
        if dist(pos, center) > RADIUS && dist(pos, dest) <= 24.0 {
            dest = center;
        }
        return Some(("flag_hold".into(), dest));
    }
    let mut angle = if let Some(nearest) = enemies.iter().min_by(|a, b| {
        dist(a.pos, center)
            .partial_cmp(&dist(b.pos, center))
            .unwrap_or(std::cmp::Ordering::Equal)
    }) {
        (nearest.pos.1 - center.1).atan2(nearest.pos.0 - center.0)
    } else {
        let start = ar.geometry.spawn(camp, 0, false);
        (start.1 - center.1).atan2(start.0 - center.0)
    };
    let covers: Vec<u32> = friends
        .into_iter()
        .filter(|aid| !holders.contains(aid))
        .collect();
    let slot = covers
        .iter()
        .position(|&x| x == id)
        .unwrap_or((id % 4) as usize);
    angle += (slot as f64 - (covers.len() as f64 - 1.0) / 2.0) * 0.65;
    let d_cov = if ar.a(id).info.tank_id == 10000056 {
        180.0
    } else {
        240.0
    };
    Some((
        "flag_cover".into(),
        (
            center.0 + angle.cos() * d_cov,
            center.1 + angle.sin() * d_cov,
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occupy_snapshot_wire_format() {
        let st = OccupyState {
            flag_orders: std::collections::HashMap::new(),
            flags: vec![Flag {
                index: 1,
                position: (100.0, 200.0),
                camp: 1,
                locked: 0,
                capture_ms: 5000,
                score: 10,
                capture_camp: 0,
                capture_started_at: 0,
                score_due_at: 3000,
                wire: None,
            }],
        };
        let pkt = st.snapshot(1000);
        assert_eq!(pkt.mid, 1565);
        assert!(!pkt.body.is_empty());
    }
}
