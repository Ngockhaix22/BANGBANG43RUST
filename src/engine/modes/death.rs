//! Port of `d:\BANGBANG\server\death_mode.py`: one-life rounds, best-of-3 trophies (S1734/S1735/S1736),
//! 5s round-result lock, and shrinking collapse zone.

use super::super::arena::Arena;
use super::super::geometry::{dist, P};
use super::super::num::{dl, Dec};
use super::super::pk;
use super::super::protocol::{stop_move, Packet, Packets, W};

pub const CENTER: P = (1092.0, 852.0);
pub const CENTER_MAP40: P = (1092.0, 840.0);
pub const RADIUS: f64 = 250.0;
pub const ZONE_TEMPLATE: i64 = 9000030;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RoundPhase {
    Playing,
    Result,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct DeathState {
    pub round_phase: RoundPhase,
    pub round_number: u32,
    pub round_winner: u8,
    pub round_reset_at: i64,
    pub collapse_at: i64,
    pub collapse_tick_at: i64,
    pub collapse_warned: bool,
    pub collapse_started: bool,
    pub result_locks: Vec<(u32, u32, u32)>,
}

impl DeathState {
    pub fn center(map_id: i64) -> P {
        if map_id == 40 {
            CENTER_MAP40
        } else {
            CENTER
        }
    }

    pub fn install(ar: &mut Arena, _now: i64) -> Self {
        let intro_until = ar.pk.as_ref().map(|p| p.intro_until).unwrap_or(0);
        if let Some(p) = ar.pk.as_mut() {
            p.begin = intro_until;
            p.end = intro_until + 150_000;
        }
        Self {
            round_phase: RoundPhase::Playing,
            round_number: 1,
            round_winner: 0,
            round_reset_at: 0,
            collapse_at: intro_until + 60_000,
            collapse_tick_at: intro_until + 60_500,
            collapse_warned: false,
            collapse_started: false,
            result_locks: Vec::new(),
        }
    }

    pub fn alive_packet(ar: &Arena) -> Packet {
        let mut c1 = 0u32;
        let mut c2 = 0u32;
        if let Some(p) = ar.pk.as_ref() {
            for &id in p.stats.keys() {
                if let Some(a) = ar.actors.get(&id) {
                    if a.alive() {
                        if a.camp == 1 {
                            c1 += 1;
                        } else if a.camp == 2 {
                            c2 += 1;
                        }
                    }
                }
            }
        }
        Packet::new(1736, W::default().u32(c1).u32(c2).done())
    }

    pub fn round_packet(&self, ar: &Arena) -> Packet {
        let begin_s = ar.pk.as_ref().map(|p| (p.begin / 1000) as u32).unwrap_or(0);
        Packet::new(
            1734,
            W::default()
                .u32(begin_s)
                .u32(self.round_number)
                .u32(ar.scene_id)
                .done(),
        )
    }

    pub fn check_round(&mut self, ar: &mut Arena, now: i64) -> Packets {
        let (finished, intro_until, end_at, tank_ids) = match ar.pk.as_ref() {
            Some(p) => (
                p.finished,
                p.intro_until,
                p.end,
                p.stats.keys().copied().collect::<Vec<_>>(),
            ),
            None => return vec![],
        };
        if finished || self.round_phase != RoundPhase::Playing || now < intro_until {
            return vec![];
        }
        let mut g1 = Vec::new();
        let mut g2 = Vec::new();
        for &id in &tank_ids {
            if let Some(a) = ar.actors.get(&id) {
                if a.alive() {
                    if a.camp == 1 {
                        g1.push(id);
                    } else if a.camp == 2 {
                        g2.push(id);
                    }
                }
            }
        }
        if !g1.is_empty() && !g2.is_empty() && now < end_at {
            return vec![];
        }
        let ratio = |g: &[u32]| -> Dec {
            g.iter()
                .filter_map(|id| ar.actors.get(id))
                .map(|a| {
                    if a.max_hp > Dec::ZERO {
                        a.hp / a.max_hp
                    } else {
                        Dec::ZERO
                    }
                })
                .sum()
        };
        let v1 = (g1.len(), ratio(&g1));
        let v2 = (g2.len(), ratio(&g2));
        let winner = if v1 > v2 {
            1
        } else if v2 > v1 {
            2
        } else {
            0
        };
        self.round_phase = RoundPhase::Result;
        self.round_winner = winner;
        self.round_reset_at = now + 5000;
        if winner != 0 {
            if let Some(p) = ar.pk.as_mut() {
                p.scores[winner as usize] += 1;
            }
        }
        let mut packets = Vec::new();
        for &id in &tank_ids {
            let pos = ar.a(id).position_at(now);
            ar.am(id).position = pos;
            ar.am(id).motion = None;
            packets.push(stop_move(ar.scene_id, id, pos));
            for tpl in [50353u32, 336302, 4083] {
                let ident = ar.new_id(6);
                self.result_locks.push((id, ident, tpl));
                packets.push(Packet::new(
                    1558,
                    W::default()
                        .u32(id)
                        .u32(tpl)
                        .u32(ident)
                        .u8(1)
                        .u32(id)
                        .u32(5000)
                        .done(),
                ));
            }
        }
        if winner != 0 {
            packets.push(Packet::new(1735, W::default().i32(winner as i32).done()));
        } else {
            packets.push(super::quicksand::notice(
                "Hòa vòng — không cộng cúp. Vòng này sẽ đấu lại sau 5 giây.",
            ));
        }
        packets.push(Self::alive_packet(ar));
        packets
    }

    pub fn collapse_tick(&mut self, ar: &mut Arena, now: i64) -> Packets {
        if self.round_phase != RoundPhase::Playing || ar.geometry.id == 40 {
            return vec![];
        }
        let mut packets = Vec::new();
        if now >= self.collapse_at - 5000 && !self.collapse_warned {
            self.collapse_warned = true;
            let ident = ar.new_id(4);
            let body = W::default()
                .u32(ident)
                .u32(ZONE_TEMPLATE as u32)
                .i16(CENTER.0 as i16)
                .i16(CENTER.1 as i16)
                .i32(0)
                .u8(0)
                .i32(0)
                .u32(0)
                .i32(0)
                .u16(0)
                .done();
            ar.objects
                .insert(ident, body.iter().map(|b| format!("{:02x}", b)).collect());
            let mut full = ar.scene_id.to_le_bytes().to_vec();
            full.extend_from_slice(&body);
            packets.push(Packet::new(1556, full));
            packets.push(super::quicksand::notice(
                "Sụp mỏ sau 5 giây! Về vùng bảo vệ giữa bản đồ (bán kính 250).",
            ));
        }
        if now < self.collapse_at {
            return packets;
        }
        if !self.collapse_started {
            self.collapse_started = true;
            packets.push(super::quicksand::notice(
                "Mỏ đang sụp: ngoài vùng giữa mất 4% HP tối đa mỗi giây. Trong vùng không thể tàng hình.",
            ));
        }
        let due = now >= self.collapse_tick_at;
        if due {
            self.collapse_tick_at += 500;
        }
        let tank_ids: Vec<u32> = ar
            .actors
            .values()
            .filter(|a| !a.info.npc())
            .map(|a| a.id)
            .collect();
        for id in tank_ids {
            if !ar.a(id).alive() || ar.in_stasis(id) {
                continue;
            }
            let safe = dist(ar.a(id).position_at(now), CENTER) <= RADIUS;
            let want: &[i64] = if safe {
                &[10300061, 10300063]
            } else {
                &[10300062]
            };
            for tpl in [10300061i64, 10300062, 10300063] {
                if !want.contains(&tpl) && ar.has_buff(id, tpl, now) {
                    packets.extend(ar.remove_buff(id, tpl, now, false));
                }
            }
            for &tpl in want {
                let end = ar.active_buffs.get(&(id, tpl)).map(|v| v.1).unwrap_or(0);
                if end - now < 500 {
                    packets.extend(ar.buff(id, tpl, now, None, Some(1500), None, true));
                }
            }
            if due && !safe {
                let amount = ar.a(id).max_hp * dl(".02");
                packets.extend(Self::environment_hit(ar, id, now, amount));
            }
        }
        packets
    }

    pub fn environment_hit(ar: &mut Arena, id: u32, now: i64, amount: Dec) -> Packets {
        if ar.damage_immune(id, super::super::num::School::True, now, true) {
            return vec![];
        }
        let mut packets = Vec::new();
        let floor = if ar.has_buff(id, 359301, now) {
            Dec::ONE
        } else {
            Dec::ZERO
        };
        let hp_floor = ar.a(id).hp.min(floor);
        let hit = super::super::num::apply_damage(
            amount,
            ar.a(id).hp,
            &ar.a(id).shields,
            super::super::num::School::True,
            now,
            hp_floor,
        );
        let tk = ar.a(id).kit;
        if let Some(prot) = tk.prevent_lethal_hit(ar, id, &hit, now) {
            packets.extend(prot);
        } else {
            let old_shields = ar.a(id).shields.clone();
            ar.am(id).shields = hit.shields.clone();
            ar.am(id).damage_credit = None;
            packets.extend(ar.commit_hp(id, hit.hp_after, now, false));
            if old_shields != ar.a(id).shields {
                packets.push(ar.shield_packet(id, now));
            }
            for sid in hit.broken {
                if let Ok(tpl) = sid.parse::<i64>() {
                    packets.extend(ar.remove_buff(id, tpl, now, false));
                    packets.extend(tk.on_shield_break(ar, id, tpl, now));
                }
            }
        }
        packets
    }

    pub fn check_transition(&mut self, ar: &mut Arena, now: i64) -> Packets {
        if self.round_phase != RoundPhase::Result || now < self.round_reset_at {
            return vec![];
        }
        let max_trophies = ar
            .pk
            .as_ref()
            .map(|p| p.scores[1].max(p.scores[2]))
            .unwrap_or(0);
        if max_trophies >= 2 {
            return pk::finish(ar, now);
        }
        // Exact port of `death_mode.py::reset_round(arena, now)`.
        let mut packets = Vec::new();
        for (&(owner, _), &(ident, _)) in &ar.active_buffs {
            packets.push(Packet::new(1559, W::default().u32(owner).u32(ident).done()));
        }
        for (owner, ident, _) in self.result_locks.drain(..) {
            packets.push(Packet::new(1559, W::default().u32(owner).u32(ident).done()));
        }
        let mut ids = std::collections::BTreeSet::<u32>::new();
        ids.extend(ar.actors.keys().copied());
        ids.extend(ar.objects.keys().copied());
        ids.extend(ar.modes.map_drops.iter().map(|d| d.id));
        if let Some(npcs) = ar.geometry.data.get("npcs").and_then(|v| v.as_array()) {
            for n in npcs {
                if let Some(inst) = n.get("instance").and_then(|v| v.as_u64()) {
                    ids.insert((3u32 << 26) | inst as u32);
                }
            }
        }
        for e in &ar.pending {
            if let super::super::arena::Ev::Actor(_, super::super::arena::Kind::Flight(f)) = &e.ev {
                ids.insert(f.id);
            }
        }
        packets.push(
            super::super::protocol::Scene {
                removed: ids.into_iter().map(|i| i.to_le_bytes().to_vec()).collect(),
                ..Default::default()
            }
            .packet(),
        );

        // Clear transient arena state & restore map geometry.
        ar.active_buffs.clear();
        ar.objects.clear();
        ar.pending.clear();
        ar.bots.brains.clear();
        ar.bots.navigation = None;
        ar.bots.tick_seq = 0;
        ar.modes.map_drops.clear();
        ar.geometry.remove_objects(&[]);

        // Remove all NPCs/summons and reset every hero tank to full HP/MP at spawn.
        ar.actors.retain(|_, a| !a.info.npc());
        let tank_ids: Vec<u32> = ar.actors.keys().copied().collect();
        for &id in &tank_ids {
            let a = ar.am(id);
            a.generation += 1;
            a.hp = a.max_hp;
            a.mp = a.stat_i("iMp");
            a.last_speed = a.stat_i("iSpeed");
            a.last_interval = a.stat_i("iFireInterv");
            a.position = a.spawn;
            a.motion = None;
            a.motion_kind = 0;
            a.forced_until = 0;
            a.speed_lock = None;
            a.buff_started.clear();
            a.buff_stacks.clear();
            a.buff_versions.clear();
            a.buff_sources.clear();
            a.shields.clear();
            a.last_attack = None;
            a.respawn_at = 0;
            a.pk_safe_until = 0;
            a.crystal_crits.clear();
            a.crystal_heal_at = now + 5000;
            a.damage_credit = None;
            a.dash_id = 0;
            a.map_shield_hits = 0;
            a.ext = Default::default();
            a.info.extra.remove("_portal_exit_id");
            a.info.extra.remove("_repair_ready_at");
            for v in a.cooldowns.values_mut() {
                *v = 0;
            }
            let new_state = a.kit.new_state(a);
            a.state = new_state;
        }

        // Reinstall map objects & mode hazards for the new round.
        super::super::map_objects::install(ar);
        let intro_until = now + 3000;
        let mut intro_buffs = Vec::new();
        for &id in &tank_ids {
            let i1 = ar.new_id(6);
            let i2 = ar.new_id(6);
            let i3 = ar.new_id(6);
            intro_buffs.push((id, i1, i2, i3));
        }
        let round_num = if let Some(p) = ar.pk.as_mut() {
            p.intro_until = intro_until;
            p.begin = intro_until;
            p.end = intro_until + 150_000;
            // death_mode.reset_round: only totals, first blood and match time survive.
            p.streaks.clear();
            p.multi.clear();
            p.contributors.clear();
            p.intro_buffs = intro_buffs.clone();
            (p.scores[1] + p.scores[2] + 1) as u32
        } else {
            self.round_number + 1
        };
        self.round_number = round_num;
        self.round_phase = RoundPhase::Playing;
        self.round_winner = 0;
        self.collapse_at = intro_until + 60_000;
        self.collapse_tick_at = intro_until + 60_500;
        self.collapse_warned = false;
        self.collapse_started = false;
        ar.modes.air_drop_due_at = intro_until + 60_000;
        if ar.geometry.id == 40 {
            ar.modes.death_city = Some(super::death_city::DeathCityState::install(ar, self));
            ar.modes.portals = Some(super::map_mechanics::PortalState::install(ar));
        }

        // Re-schedule map tick, on_spawn for every actor, and bot AI tick for the new round.
        ar.queue(intro_until, super::super::arena::Ev::MapTick);
        for id in ar.ids() {
            ar.queue(intro_until, super::super::arena::Ev::Spawn(id));
        }
        if ar.bot_tick.is_some() {
            ar.queue(intro_until + 200, super::super::arena::Ev::PkTick);
        }

        // Emit fresh snapshots for human viewers + static objects + scores + intro locks + S1734.
        let humans: Vec<u32> = tank_ids
            .iter()
            .copied()
            .filter(|&id| ar.a(id).human())
            .collect();
        let viewers: Vec<u32> = if humans.is_empty() {
            tank_ids.first().copied().into_iter().collect()
        } else {
            humans
        };
        for pid in viewers {
            for p in super::super::entry::self_snapshot_packets(ar, pid, now) {
                packets.push(p.private(pid));
            }
            let others: Vec<Vec<u8>> = tank_ids
                .iter()
                .copied()
                .filter(|&id| id != pid)
                .map(|id| super::super::entry::actor_info(ar, id, now))
                .collect();
            let mut w = W::default().u16(others.len() as u16);
            for o in others {
                w = w.bytes(&o);
            }
            packets.push(Packet::new(1551, w.done()).private(pid));
        }
        packets.extend(super::super::entry::static_packets(ar));
        packets.extend(pk::score_packets(ar));
        if ar.geometry.id == 40 {
            if let Some(portals) = ar.modes.portals.as_ref() {
                packets.push(portals.snapshot());
            }
        }
        for (actor, i1, i2, i3) in intro_buffs {
            for (tpl, ident) in [(50353u32, i1), (336302u32, i2), (4083u32, i3)] {
                packets.push(Packet::new(
                    1558,
                    W::default()
                        .u32(actor)
                        .u32(tpl)
                        .u32(ident)
                        .u8(1)
                        .u32(actor)
                        .u32(3000)
                        .done(),
                ));
            }
        }
        packets.push(self.round_packet(ar));
        packets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn death_center_varies_by_map() {
        assert_eq!(DeathState::center(30), CENTER);
        assert_eq!(DeathState::center(40), CENTER_MAP40);
    }
}
