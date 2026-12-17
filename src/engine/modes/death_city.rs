//! Port of `d:\BANGBANG\server\death_city.py`: Map 40 vents (10301001/10301002), area buffs,
//! and escalating 5–10% max HP radiation collapse zone.

use super::super::arena::Arena;
use super::super::geometry::{dist, pyround, P};
use super::super::num::{d, Dec};
use super::super::protocol::{removed, Packet, Packets, W};
use super::death::{DeathState, RADIUS, ZONE_TEMPLATE};
use super::quicksand::notice;
use std::collections::HashMap;

pub const BASE_BUFFS: [i64; 3] = [108001, 108002, 108003];
pub const AREA_BUFFS: [i64; 2] = [10301006, 10301007];

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Vent {
    pub id: u32,
    pub pos: P,
    pub vent_burst_at: i64,
    pub vent_end_at: i64,
    pub vent_tick_at: i64,
    pub active: bool,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct VentObs {
    pub pos: P,
    pub observed_at: i64,
    pub vent_end_at: i64,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct DeathCityState {
    pub vent_due_at: i64,
    pub vents: Vec<Vent>,
    pub radiation_steps: HashMap<u32, i64>,
    pub collapse_warned: bool,
    pub collapse_started: bool,
    pub collapse_at: i64,
    pub collapse_tick_at: i64,
}

impl DeathCityState {
    pub fn install(ar: &Arena, death: &DeathState) -> Self {
        let begin = ar.pk.as_ref().map(|p| p.begin).unwrap_or(0);
        Self {
            vent_due_at: begin + 30_000,
            vents: Vec::new(),
            radiation_steps: HashMap::new(),
            collapse_warned: false,
            collapse_started: false,
            collapse_at: death.collapse_at,
            collapse_tick_at: death.collapse_at + 1000,
        }
    }

    pub fn put_scene(ar: &mut Arena, template: u32, pos: P) -> (u32, Packet) {
        let ident = ar.new_id(4);
        let obj = W::default()
            .u32(ident)
            .u32(template)
            .i16(pyround(pos.0) as i16)
            .i16(pyround(pos.1) as i16)
            .i32(0)
            .u8(0)
            .i32(0)
            .u32(0)
            .i32(0)
            .u16(0)
            .done();
        let hex: String = obj.iter().map(|b| format!("{b:02x}")).collect();
        ar.objects.insert(ident, hex);
        let mut body = ar.scene_id.to_le_bytes().to_vec();
        body.extend_from_slice(&obj);
        (ident, Packet::new(1556, body))
    }

    pub fn remove_scene(ar: &mut Arena, ident: u32) -> Packet {
        ar.objects.shift_remove(&ident);
        removed(ident)
    }

    fn refresh(ar: &mut Arena, id: u32, template: i64, now: i64, duration: i64) -> Packets {
        let threshold = if AREA_BUFFS.contains(&template) {
            100
        } else {
            500
        };
        let remaining = ar
            .active_buffs
            .get(&(id, template))
            .map(|&(_, end)| end - now)
            .unwrap_or(0);
        if remaining > threshold {
            return vec![];
        }
        ar.buff(id, template, now, None, Some(duration), Some(1), true)
    }

    fn environment_hit(ar: &mut Arena, id: u32, now: i64, amount: Dec) -> Packets {
        DeathState::environment_hit(ar, id, now, amount)
    }

    pub fn tick(&mut self, ar: &mut Arena, now: i64) -> Packets {
        let mut packets = Vec::new();
        let members: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| !a.info.npc() && matches!(a.camp, 1 | 2))
            .map(|a| a.id)
            .collect();

        for &id in &members {
            if !ar.a(id).alive() {
                continue;
            }
            for b in BASE_BUFFS {
                if !ar.has_buff(id, b, now) {
                    packets.extend(ar.buff(id, b, now, None, Some(-1), Some(1), false));
                }
            }
        }

        if now >= self.vent_due_at {
            let mut cells = Vec::new();
            let mut x = 108.0;
            while x < ar.geometry.width - 108.0 {
                let mut y = 108.0;
                while y < ar.geometry.height - 108.0 {
                    let p = (x, y);
                    if ar.geometry.can_walk_to(p) {
                        cells.push(p);
                    }
                    y += 48.0;
                }
                x += 48.0;
            }
            let mut chosen: Vec<P> = Vec::new();
            for _ in 0..2 {
                let choices: Vec<P> = cells
                    .iter()
                    .copied()
                    .filter(|&p| chosen.iter().all(|&q| dist(p, q) >= 240.0))
                    .collect();
                if choices.is_empty() {
                    break;
                }
                let pos = ar.rng.choice(&choices);
                chosen.push(pos);
                let (ident, pkt) = Self::put_scene(ar, 10301001, pos);
                packets.push(pkt);
                self.vents.push(Vent {
                    id: ident,
                    pos,
                    vent_burst_at: now + 2000,
                    vent_end_at: now + 7000,
                    vent_tick_at: now + 2500,
                    active: false,
                });
            }
            self.vent_due_at += 20_000;
        }

        let mut i = 0;
        while i < self.vents.len() {
            if now > self.vents[i].vent_end_at {
                let vid = self.vents.remove(i).id;
                packets.push(Self::remove_scene(ar, vid));
                continue;
            }
            if now < self.vents[i].vent_burst_at {
                i += 1;
                continue;
            }
            let vpos = self.vents[i].pos;
            let contacts: Vec<u32> = members
                .iter()
                .copied()
                .filter(|&id| {
                    ar.a(id).alive()
                        && ar.is_area_targetable(id)
                        && dist(ar.a(id).position_at(now), vpos) <= 120.0
                })
                .collect();
            if !self.vents[i].active {
                let old_id = self.vents[i].id;
                packets.push(Self::remove_scene(ar, old_id));
                let (new_id, pkt) = Self::put_scene(ar, 10301002, vpos);
                packets.push(pkt);
                self.vents[i].id = new_id;
                self.vents[i].active = true;
                for &id in &contacts {
                    packets.extend(Self::environment_hit(ar, id, now, d(50)));
                    if ar.a(id).alive() && !ar.cc_immune(id, now, false) {
                        packets.extend(ar.buff(id, 10301004, now, None, Some(1000), None, false));
                    }
                }
            }
            if now >= self.vents[i].vent_tick_at {
                self.vents[i].vent_tick_at += 500;
                for &id in &contacts {
                    packets.extend(Self::environment_hit(ar, id, now, d(25)));
                }
            }
            if now == self.vents[i].vent_end_at {
                let vid = self.vents.remove(i).id;
                packets.push(Self::remove_scene(ar, vid));
                continue;
            }
            i += 1;
        }

        for &id in &members {
            if !ar.a(id).alive() || ar.in_stasis(id) {
                continue;
            }
            let pos = ar.a(id).position_at(now);
            let hot = self
                .vents
                .iter()
                .any(|v| v.active && dist(pos, v.pos) <= 120.0);
            for b in AREA_BUFFS {
                if hot {
                    packets.extend(Self::refresh(ar, id, b, now, 550));
                } else if ar.has_buff(id, b, now) {
                    packets.extend(ar.remove_buff(id, b, now, false));
                }
            }
        }

        let center = DeathState::center(ar.geometry.id);
        if now >= self.collapse_at - 5000 && !self.collapse_warned {
            self.collapse_warned = true;
            let (_, pkt) = Self::put_scene(ar, ZONE_TEMPLATE as u32, center);
            packets.push(pkt);
            packets.push(notice(
                "Phóng xạ lan rộng sau 5 giây! Về vùng bảo vệ giữa bản đồ; vẫn phải né địa hỏa.",
            ));
        }
        if now < self.collapse_at {
            return packets;
        }
        if !self.collapse_started {
            self.collapse_started = true;
            packets.push(notice("Ngoài vùng bảo vệ: mất 5–10% HP tối đa mỗi giây. Vào vùng xóa mức tăng và làm lộ tàng hình."));
        }
        let due = now >= self.collapse_tick_at;
        if due {
            self.collapse_tick_at += 1000;
        }
        for &id in &members {
            if !ar.a(id).alive() {
                continue;
            }
            let safe = dist(ar.a(id).position_at(now), center) <= RADIUS;
            if safe {
                self.radiation_steps.insert(id, 0);
            }
            if ar.in_stasis(id) {
                continue;
            }
            let required: &[i64] = if safe {
                &[10301021, 10301023]
            } else {
                &[10301022]
            };
            for b in [10301021, 10301022, 10301023] {
                if required.contains(&b) {
                    packets.extend(Self::refresh(ar, id, b, now, 1500));
                } else if ar.has_buff(id, b, now) {
                    packets.extend(ar.remove_buff(id, b, now, false));
                }
            }
            if due && !safe {
                let step = *self.radiation_steps.get(&id).unwrap_or(&0);
                let pct = (5 + step).min(10);
                let dmg = ar.a(id).max_hp * d(pct) / d(100);
                packets.extend(Self::environment_hit(ar, id, now, dmg));
                self.radiation_steps.insert(id, (step + 1).min(5));
            }
        }
        packets
    }

    pub fn observe(&self, ar: &Arena, actor_id: u32, now: i64) -> Vec<VentObs> {
        let pos = ar.a(actor_id).position_at(now);
        self.vents
            .iter()
            .filter(|v| {
                dist(pos, v.pos) <= 600.0
                    && ar
                        .geometry
                        .wall_contact(pos, v.pos, 0.0, &[], false)
                        .is_none()
            })
            .map(|v| VentObs {
                pos: v.pos,
                observed_at: now,
                vent_end_at: v.vent_end_at,
            })
            .collect()
    }

    pub fn evade(
        &self,
        ar: &Arena,
        actor_id: u32,
        vents: &[VentObs],
        goal: P,
        now: i64,
    ) -> Option<P> {
        let pos = ar.a(actor_id).position_at(now);
        let hazards: Vec<&VentObs> = vents
            .iter()
            .filter(|v| now < v.vent_end_at && now - v.observed_at < 2000)
            .collect();
        if !hazards
            .iter()
            .any(|v| dist(pos, v.pos) < 180.0 || dist(goal, v.pos) < 150.0)
        {
            return None;
        }
        let center = DeathState::center(ar.geometry.id);
        let mut best: Option<P> = None;
        for i in 0..8 {
            let ang = i as f64 * std::f64::consts::TAU / 8.0;
            let p = (
                pyround(pos.0 + 192.0 * ang.cos()) as f64,
                pyround(pos.1 + 192.0 * ang.sin()) as f64,
            );
            if !ar.geometry.can_walk_to(p) || ar.geometry.walk_end(pos, p, &[]) != p {
                continue;
            }
            if now >= self.collapse_at - 5000 && dist(p, center) > RADIUS - 36.0 {
                continue;
            }
            if hazards.iter().all(|v| dist(p, v.pos) >= 160.0) {
                if best.map_or(true, |b| dist(p, goal) < dist(b, goal)) {
                    best = Some(p);
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn death_city_constants_match_python() {
        assert_eq!(BASE_BUFFS, [108001, 108002, 108003]);
        assert_eq!(AREA_BUFFS, [10301006, 10301007]);
    }
}
