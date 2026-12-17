//! Port of `server/dracula_actions.py`.
//! kit: 10000057 Dracula

use super::super::arena::{Actor, Arena, Dmg, Flight, Shot, StatLoan};
use super::super::bot::team_visible;
use super::super::data::{buff, RowExt};
use super::super::geometry::{dist, P};
use super::super::melee::prepare_displacement;
use super::super::num::{d, dl, quantize, Dec, School};
use super::super::protocol::{Packet, Packets, Scene, W};
use super::Kit;
use serde_json::{json, Value};
use std::any::Any;
use std::collections::{HashMap, HashSet};

const SLOTS: [(u8, u32); 4] = [(0, 332100), (1, 332201), (2, 332301), (10, 332401)];

fn slot_id(slot: u8) -> u32 {
    SLOTS.iter().find(|s| s.0 == slot).map(|s| s.1).unwrap_or(0)
}

#[derive(Clone)]
struct BatCast {
    serial: u64,
    power: Dec,
    generation: u32,
    begin: i64,
}

#[derive(Clone)]
struct ReadyCast {
    serial: u64,
    target: u32,
    target_generation: u32,
    power: Dec,
}

#[derive(Clone)]
struct LinkCast {
    serial: u64,
    token: u32,
    target: u32,
    target_generation: u32,
    generation: u32,
    end: i64,
    next_tick_at: i64,
    values: Option<(Dec, Dec)>, // (iAttack, iArmor)
    versions: Option<[i64; 4]>, // [332413, 332415, 332414, 332416]
}

#[derive(Clone)]
struct RegenCast {
    serial: u64,
    end: i64,
    generation: u32,
}

#[derive(Clone)]
struct DotMark {
    serial: u64,
    target: u32,
    target_generation: u32,
    end: i64,
    version: i64,
}

#[derive(Default)]
struct State {
    serial: u64,
    ready: Option<ReadyCast>,
    bat: Option<BatCast>,
    link: Option<LinkCast>,
    regen: Option<RegenCast>,
    dots: HashMap<(u32, u32, u32), DotMark>,
    last_hp_loss: bool,
}

fn st(ar: &Arena, id: u32) -> &State {
    ar.a(id).st::<State>()
}

fn stm(ar: &mut Arena, id: u32) -> &mut State {
    ar.am(id).st_mut::<State>()
}

fn next_serial(ar: &mut Arena, id: u32) -> u64 {
    let s = stm(ar, id);
    s.serial += 1;
    s.serial
}

pub struct Dracula;

impl Dracula {
    fn dot(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        if ar.pk.as_ref().map_or(false, |pk| pk.finished) {
            return vec![];
        }
        let mut packets = ar.b(id, 332111, now, Some(target));
        packets.extend(ar.b(id, 332112, now, None));
        let gen = ar.a(id).generation;
        let extend_regen = st(ar, id)
            .regen
            .as_ref()
            .map_or(false, |r| r.generation == gen && r.end > now);
        if extend_regen {
            if let Some(r) = stm(ar, id).regen.as_mut() {
                r.end = now + 3000;
            }
        } else {
            let serial = next_serial(ar, id);
            stm(ar, id).regen = Some(RegenCast {
                serial,
                end: now + 3000,
                generation: gen,
            });
            ar.qc(id, now + 1000, "dracula_regen", json!(serial));
        }
        if !ar.a(target).alive() || !ar.has_buff(target, 332111, now) {
            return packets;
        }
        let tgen = ar.a(target).generation;
        let cur_ver = ar.a(target).buff_versions.get(&332111).copied().unwrap_or(0);
        let key = (target, tgen, gen);
        let extend_mark = st(ar, id)
            .dots
            .get(&key)
            .map_or(false, |m| m.end > now && m.version + 1 == cur_ver);
        if extend_mark {
            if let Some(m) = stm(ar, id).dots.get_mut(&key) {
                m.end = now + 3000;
                m.version = cur_ver;
            }
        } else {
            let serial = next_serial(ar, id);
            stm(ar, id).dots.insert(
                key,
                DotMark {
                    serial,
                    target,
                    target_generation: tgen,
                    end: now + 3000,
                    version: cur_ver,
                },
            );
            ar.qc(id, now + 1000, 
                    "dracula_dot", json!([target, tgen, gen, serial]),
            );
        }
        packets
    }

    fn hit(ar: &mut Arena, id: u32, target: u32, raw: Dec, now: i64, generation: u32, basic: bool) -> Packets {
        let current = ar.a(id).alive() && ar.a(id).generation == generation;
        let vampire = if current && !basic {
            dl(".25") + Dec::ONE - ar.a(id).hp / ar.a(id).max_hp
        } else {
            Dec::ZERO
        };
        let (mut packets, lost) = ar.damage(
            id,
            raw,
            now,
            Dmg {
                target: Some(target),
                school: School::Physical,
                basic,
                lifesteal: vampire,
                ..Default::default()
            },
        );
        if current && lost {
            packets.extend(Self::dot(ar, id, target, now));
        }
        packets
    }

    fn end_bat(ar: &mut Arena, id: u32, now: i64, burst: bool) -> Packets {
        let Some(cast) = stm(ar, id).bat.take() else {
            return vec![];
        };
        let mut packets = Vec::new();
        for template in 332202..332211 {
            packets.extend(ar.remove_buff(id, template, now, false));
        }
        if ar.a(id).alive() && cast.generation == ar.a(id).generation {
            packets.extend(ar.b(id, 332221, now, None));
            if burst {
                let pos = ar.a(id).position_at(now);
                for target in ar.enemies(id, true) {
                    if dist(pos, ar.a(target).position_at(now)) <= 120.0 {
                        packets.extend(Self::hit(
                            ar,
                            id,
                            target,
                            cast.power * dl(".95"),
                            now,
                            cast.generation,
                            false,
                        ));
                    }
                }
            }
        }
        packets.push(Dracula.cooldown(ar, id, 1, true));
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn loan(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let Some(link) = st(ar, id).link.clone() else {
            return vec![];
        };
        let key = format!("dracula:{}:{}", id, link.token);
        let (atk_v, arm_v) = link.values.unwrap_or_else(|| {
            let atk = Dec::ZERO.max(ar.combat_stat(target, "iAttack", now)) * dl(".1");
            let arm = Dec::ZERO.max(ar.combat_stat(target, "iArmor", now)) * dl(".1");
            (atk, arm)
        });
        let grants: [(i64, u32); 4] = [
            (332413, id),
            (332415, id),
            (332414, target),
            (332416, target),
        ];
        let before: [Option<i64>; 4] = [
            ar.a(id).buff_versions.get(&332413).copied(),
            ar.a(id).buff_versions.get(&332415).copied(),
            ar.a(target).buff_versions.get(&332414).copied(),
            ar.a(target).buff_versions.get(&332416).copied(),
        ];
        let mut packets = Vec::new();
        for (template, actor_id) in grants {
            packets.extend(ar.b(id, template, now, Some(actor_id)));
        }
        let after: [Option<i64>; 4] = [
            ar.a(id).buff_versions.get(&332413).copied(),
            ar.a(id).buff_versions.get(&332415).copied(),
            ar.a(target).buff_versions.get(&332414).copied(),
            ar.a(target).buff_versions.get(&332416).copied(),
        ];
        let failed = grants.iter().enumerate().any(|(i, &(t, aid))| {
            after[i] == before[i]
                || !ar.has_buff(aid, t, now)
                || ar.a(aid).buff_sources.get(&t).copied() != Some(id)
        });
        if failed {
            packets.extend(Self::end_link(ar, id, now, true));
            return packets;
        }
        let vers = [
            after[0].unwrap_or(0),
            after[1].unwrap_or(0),
            after[2].unwrap_or(0),
            after[3].unwrap_or(0),
        ];
        if let Some(l) = stm(ar, id).link.as_mut() {
            l.values = Some((atk_v, arm_v));
            l.versions = Some(vers);
        }
        let end = now + 1500;
        let mut pos_vals = HashMap::new();
        pos_vals.insert("iAttack".into(), atk_v);
        pos_vals.insert("iArmor".into(), arm_v);
        ar.am(id).ext.stat_loans.insert(
            key.clone(),
            StatLoan {
                values: pos_vals,
                end,
                armor_buff: 332415,
                attack_buff: 332413,
            },
        );
        let mut neg_vals = HashMap::new();
        neg_vals.insert("iAttack".into(), -atk_v);
        neg_vals.insert("iArmor".into(), -arm_v);
        ar.am(target).ext.stat_loans.insert(
            key,
            StatLoan {
                values: neg_vals,
                end,
                armor_buff: 332416,
                attack_buff: 332414,
            },
        );
        packets
    }

    fn end_link(ar: &mut Arena, id: u32, now: i64, immediate: bool) -> Packets {
        let Some(link) = stm(ar, id).link.take() else {
            return vec![];
        };
        let cd = ar.skill_cooldown(id, 6000, Some(10));
        ar.am(id).cooldowns.insert(10, now + cd);
        let mut packets = Vec::new();
        if ar.a(id).buff_sources.get(&332401).copied() == Some(id) {
            packets.extend(ar.remove_buff(id, 332401, now, false));
        }
        packets.extend(ar.remove_buff(id, 332402, now, false));
        packets.push(Dracula.cooldown(ar, id, 10, false));
        let target_exists = ar.actors.contains_key(&link.target);
        if target_exists && ar.a(link.target).buff_sources.get(&332401).copied() == Some(id) {
            packets.extend(ar.remove_buff(link.target, 332401, now, false));
        }
        let key = format!("dracula:{}:{}", id, link.token);
        let pairs: [(Option<u32>, [i64; 2]); 2] = [
            (Some(id), [332413, 332415]),
            (target_exists.then_some(link.target), [332414, 332416]),
        ];
        for (actor_opt, templates) in pairs {
            let Some(aid) = actor_opt else { continue };
            if immediate {
                ar.am(aid).ext.stat_loans.remove(&key);
                for template in templates {
                    if ar.a(aid).buff_sources.get(&template).copied() == Some(id) {
                        packets.extend(ar.remove_buff(aid, template, now, false));
                    }
                }
            } else if let Some(loan) = ar.am(aid).ext.stat_loans.get_mut(&key) {
                loan.end = now + 1500;
                for template in templates {
                    if ar.a(aid).buff_sources.get(&template).copied() == Some(id) {
                        packets.extend(ar.buff(id, template, now, Some(aid), Some(1500), None, false));
                    }
                }
            }
        }
        packets
    }

    fn clear_loans(ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let prefix = format!("dracula:{}:", id);
        let keys: HashSet<String> = ar
            .a(target)
            .ext
            .stat_loans
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        if keys.is_empty() {
            return vec![];
        }
        let mut packets = Vec::new();
        for aid in ar.ids() {
            for key in &keys {
                if let Some(loan) = ar.am(aid).ext.stat_loans.remove(key) {
                    packets.extend(ar.remove_buff(aid, loan.armor_buff, now, false));
                    packets.extend(ar.remove_buff(aid, loan.attack_buff, now, false));
                }
            }
        }
        packets
    }

    fn unlock(ar: &mut Arena, id: u32, cast: &ReadyCast, now: i64) -> Packets {
        let mut packets = Vec::new();
        for ident in [id, cast.target] {
            if ar.actors.contains_key(&ident)
                && ar.a(ident).ext.dracula_ritual == Some(cast.serial)
            {
                ar.am(ident).ext.dracula_ritual = None;
                for template in [332311, 332312, 332313] {
                    packets.extend(ar.remove_buff(ident, template, now, false));
                }
                packets.extend(ar.sync_speed(ident, now));
            }
        }
        packets
    }
}

impl Kit for Dracula {
    fn name(&self) -> &'static str {
        "DraculaActions"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(State::default())
    }

    fn cooldown(&self, ar: &Arena, id: u32, slot: u8, changed: bool) -> Packet {
        let s = st(ar, id);
        let (skill, end) = if slot == 1 {
            if let Some(b) = &s.bat {
                (332221, b.begin + 500)
            } else {
                (slot_id(slot), ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0))
            }
        } else {
            (slot_id(slot), ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0))
        };
        ar.cooldown_packet(id, skill, slot, end, changed)
    }

    fn on_spawn(&self, ar: &mut Arena, id: u32, now: i64) -> Packets {
        {
            let s = stm(ar, id);
            s.ready = None;
            s.bat = None;
            s.link = None;
            s.regen = None;
        }
        let mut packets = vec![self.cooldown(ar, id, 1, true)];
        for template in [332101, 332102, 332103] {
            packets.extend(ar.b(id, template, now, None));
        }
        packets
    }

    fn speed_override(&self, ar: &Arena, id: u32, _now: i64) -> Option<i64> {
        st(ar, id).ready.as_ref().map(|_| 0)
    }

    fn blocked_extra(&self, ar: &Arena, id: u32, _action: &str, _now: i64) -> bool {
        st(ar, id).ready.is_some()
    }

    fn notified_of_silence(&self) -> bool {
        true
    }

    fn on_control(&self, ar: &mut Arena, id: u32, _source: u32, template: i64, now: i64) -> Packets {
        if st(ar, id).ready.is_none() {
            return vec![];
        }
        let Some(row) = buff(template) else {
            return vec![];
        };
        let eff = row.s("nEffectType");
        let mask = row.i("fEffectValB");
        if (eff == "35" || eff == "66") && (mask == 0 || (mask & 4) != 0) {
            self.interrupt(ar, id, now, false)
        } else {
            vec![]
        }
    }

    fn interrupt(&self, ar: &mut Arena, id: u32, now: i64, _stun: bool) -> Packets {
        let mut packets = Vec::new();
        if let Some(cast) = stm(ar, id).ready.take() {
            let cd = ar.skill_cooldown(id, 6000, Some(2));
            ar.am(id).cooldowns.insert(2, now + cd);
            packets.extend(Self::unlock(ar, id, &cast, now));
            packets.push(Packet::new(1583, W::default().u32(id).u32(332301).done()));
            packets.push(self.cooldown(ar, id, 2, false));
        }
        if !ar.a(id).alive() {
            packets.extend(Self::end_link(ar, id, now, true));
            packets.extend(Self::end_bat(ar, id, now, false));
        }
        packets.extend(ar.sync_speed(id, now));
        packets
    }

    fn on_target_death(&self, ar: &mut Arena, id: u32, target: u32, now: i64) -> Packets {
        let mut packets = Self::clear_loans(ar, id, target, now);
        if st(ar, id).link.as_ref().map_or(false, |l| l.target == target) {
            packets.extend(Self::end_link(ar, id, now, true));
        }
        if st(ar, id).ready.as_ref().map_or(false, |r| r.target == target) {
            packets.extend(self.interrupt(ar, id, now, false));
        }
        packets
    }

    fn on_ally_cleansed(&self, ar: &mut Arena, id: u32, cleansed: u32, now: i64) -> Packets {
        let mut packets = Vec::new();
        if st(ar, id)
            .link
            .as_ref()
            .map_or(false, |l| cleansed == id || cleansed == l.target)
        {
            packets.extend(Self::end_link(ar, id, now, true));
        }
        packets.extend(Self::clear_loans(ar, id, cleansed, now));
        packets
    }

    fn flight(&self, ar: &mut Arena, id: u32, mut f: Flight, now: i64) -> Option<Packets> {
        if f.template == 332211 {
            f.lifesteal = if ar.a(id).alive() && ar.a(id).generation == f.source_generation {
                dl(".25") + Dec::ONE - ar.a(id).hp / ar.a(id).max_hp
            } else {
                Dec::ZERO
            };
        }
        Some(ar.base_flight(id, f, now))
    }

    fn after_damage_dealt(
        &self,
        ar: &mut Arena,
        id: u32,
        _target: u32,
        lost: bool,
        _killed: bool,
        _basic: bool,
        _now: i64,
    ) -> Packets {
        stm(ar, id).last_hp_loss = lost;
        vec![]
    }

    fn on_bullet_hit(&self, ar: &mut Arena, id: u32, f: &Flight, target: u32, now: i64) -> Packets {
        if ar.a(id).alive()
            && ar.a(id).generation == f.source_generation
            && st(ar, id).last_hp_loss
        {
            return Self::dot(ar, id, target, now);
        }
        vec![]
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        match kind {
            "dracula_dot" => {
                let target = data[0].as_u64().unwrap_or(0) as u32;
                let tgen = data[1].as_u64().unwrap_or(0) as u32;
                let gen = data[2].as_u64().unwrap_or(0) as u32;
                let serial = data[3].as_u64().unwrap_or(0);
                let Some(mark) = st(ar, id).dots.get(&(target, tgen, gen)).cloned() else {
                    return vec![];
                };
                if mark.serial != serial
                    || !ar.actors.contains_key(&mark.target)
                    || !ar.a(mark.target).alive()
                    || ar.a(mark.target).generation != mark.target_generation
                    || ar.a(mark.target).buff_versions.get(&332111).copied() != Some(mark.version)
                    || now > mark.end
                {
                    return vec![];
                }
                let raw = ar.a(mark.target).max_hp * dl(".01");
                let (packets, _) = ar.damage(
                    id,
                    raw,
                    now,
                    Dmg {
                        target: Some(mark.target),
                        school: School::True,
                        periodic: true,
                        crystal_vamp: false,
                        ..Default::default()
                    },
                );
                if now + 1000 <= mark.end {
                    ar.qc(id, now + 1000, "dracula_dot", data.clone());
                }
                packets
            }
            "dracula_regen" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).regen.clone() else {
                    return vec![];
                };
                if cast.serial != serial
                    || !ar.a(id).alive()
                    || ar.a(id).generation != cast.generation
                    || now > cast.end
                {
                    return vec![];
                }
                let heal = ar.a(id).max_hp * dl(".01");
                let packets = ar.restore_hp(id, heal, now);
                if now + 1000 <= cast.end {
                    ar.qc(id, now + 1000, "dracula_regen", json!(serial));
                }
                packets
            }
            "dracula_bat" => {
                let serial = data[0].as_u64().unwrap_or(0);
                let index = data[1].as_i64().unwrap_or(0);
                let Some(cast) = st(ar, id).bat.clone() else {
                    return vec![];
                };
                if cast.serial != serial
                    || !ar.a(id).alive()
                    || ar.a(id).generation != cast.generation
                {
                    return vec![];
                }
                let start = ar.a(id).position_at(now);
                let mut targets: Vec<u32> = ar
                    .enemies(id, false)
                    .into_iter()
                    .filter(|&t| {
                        dist(start, ar.a(t).position_at(now)) <= 360.0
                            && team_visible(ar, id, t, now)
                    })
                    .collect();
                let mut packets = Vec::new();
                if !targets.is_empty() {
                    targets.sort_by(|&a, &b| {
                        dist(start, ar.a(a).position_at(now))
                            .total_cmp(&dist(start, ar.a(b).position_at(now)))
                            .then_with(|| a.cmp(&b))
                    });
                    let target = targets[0];
                    let tpos = ar.a(target).position_at(now);
                    packets.extend(ar.shoot(
                        id,
                        332211,
                        start,
                        tpos,
                        now,
                        cast.power * dl(".66"),
                        Shot {
                            school: School::Physical,
                            target: Some(target),
                            through_walls: true,
                            ..Default::default()
                        },
                    ));
                }
                if index == 6 {
                    packets.extend(Self::end_bat(ar, id, now, true));
                } else {
                    ar.qc(id, now + 500, "dracula_bat", json!([serial, index + 1]));
                }
                packets
            }
            "dracula_link" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(link) = st(ar, id).link.clone() else {
                    return vec![];
                };
                if link.serial != serial {
                    return vec![];
                }
                if !ar.a(id).alive()
                    || ar.a(id).generation != link.generation
                    || ar.in_stasis(id)
                    || !ar.actors.contains_key(&link.target)
                    || !ar.a(link.target).alive()
                    || ar.a(link.target).generation != link.target_generation
                {
                    return Self::end_link(ar, id, now, true);
                }
                if let Some(vers) = link.versions {
                    let broken = [
                        (id, 332413, vers[0]),
                        (id, 332415, vers[1]),
                        (link.target, 332414, vers[2]),
                        (link.target, 332416, vers[3]),
                    ]
                    .iter()
                    .any(|&(aid, t, v)| ar.a(aid).buff_versions.get(&t).copied() != Some(v));
                    if broken {
                        return Self::end_link(ar, id, now, true);
                    }
                }
                if ar.is_untargetable(link.target)
                    || dist(
                        ar.a(id).position_at(now),
                        ar.a(link.target).position_at(now),
                    ) > 360.0
                {
                    return Self::end_link(ar, id, now, false);
                }
                let mut packets = Vec::new();
                if now >= link.next_tick_at {
                    let raw = ar.combat_stat(id, "iAttack", now);
                    packets.extend(Self::loan(ar, id, link.target, now));
                    if st(ar, id).link.as_ref().map_or(true, |l| l.serial != serial) {
                        return packets;
                    }
                    packets.extend(Self::hit(ar, id, link.target, raw, now, link.generation, false));
                    if let Some(l) = stm(ar, id).link.as_mut() {
                        l.next_tick_at += 1000;
                    }
                }
                if st(ar, id).link.as_ref().map_or(true, |l| l.serial != serial) {
                    return packets;
                }
                if now >= link.end {
                    packets.extend(Self::end_link(ar, id, now, false));
                    return packets;
                }
                ar.qc(id, (now + 50).min(link.end), "dracula_link", json!(serial));
                packets
            }
            "dracula_swap" => {
                let serial = data.as_u64().unwrap_or(0);
                let Some(cast) = st(ar, id).ready.clone() else {
                    return vec![];
                };
                if cast.serial != serial {
                    return vec![];
                }
                if !ar.a(id).alive()
                    || !ar.actors.contains_key(&cast.target)
                    || !ar.a(cast.target).alive()
                    || ar.a(cast.target).generation != cast.target_generation
                    || ar.is_untargetable(cast.target)
                {
                    return self.interrupt(ar, id, now, false);
                }
                let (ch, cm) = (ar.a(id).hp, ar.a(id).max_hp);
                let (th, tm) = (ar.a(cast.target).hp, ar.a(cast.target).max_hp);
                let vampire = dl(".25") + Dec::ONE - ch / cm;
                stm(ar, id).ready = None;
                let mut packets = Self::unlock(ar, id, &cast, now);
                let my_pos = ar.a(id).position_at(now);
                let t_pos = ar.a(cast.target).position_at(now);
                packets.push(
                    Scene {
                        skills: vec![ar.skill_ev(id, 332301, my_pos, t_pos, cast.target, 0)],
                        ..Default::default()
                    }
                    .packet(),
                );
                let candidate = Dec::ONE.min(tm).max(tm.min(quantize(ch / cm * tm)));
                let after = Dec::ONE.min(cm).max(cm.min(quantize(th / tm * cm)));
                if ar.a(cast.target).camp == ar.a(id).camp {
                    packets.extend(ar.commit_hp(cast.target, candidate, now, false));
                    packets.extend(ar.commit_hp(id, after, now, false));
                } else {
                    let df = d(ar.a(cast.target).info.int("death_floor"));
                    let bfloor = if ar.has_buff(cast.target, 359301, now) {
                        Dec::ONE
                    } else {
                        Dec::ZERO
                    };
                    let floor = th.min(df.max(bfloor));
                    let loss = Dec::ZERO
                        .max(th - candidate)
                        .min(Dec::ZERO.max(th - floor));
                    packets.extend(ar.commit_hp(cast.target, th - loss, now, false));
                    packets.extend(ar.commit_hp(id, ch.max(after), now, false));
                    let (hit, lost) = ar.damage(
                        id,
                        cast.power * dl("3.58"),
                        now,
                        Dmg {
                            target: Some(cast.target),
                            school: School::Physical,
                            lifesteal: vampire,
                            hp_swap_loss: loss,
                            ..Default::default()
                        },
                    );
                    packets.extend(hit);
                    if lost {
                        packets.extend(Self::dot(ar, id, cast.target, now));
                    }
                }
                packets.extend(ar.sync_speed(id, now));
                packets
            }
            _ => vec![],
        }
    }

    fn cast(
        &self,
        ar: &mut Arena,
        id: u32,
        slot: u8,
        start: P,
        dest: P,
        target_id: u32,
        now: i64,
    ) -> Packets {
        if slot == 1 {
            if let Some(b) = st(ar, id).bat.clone() {
                return if now >= b.begin + 500
                    && !ar.blocked(id, "attack", now)
                    && !ar.skill_sealed(id, 1, now)
                {
                    Self::end_bat(ar, id, now, true)
                } else {
                    vec![]
                };
            }
        }
        if slot_id(slot) == 0
            || ar.blocked(id, "attack", now)
            || ar.skill_sealed(id, slot, now)
            || ar.a(id).cooldowns.get(&slot).copied().unwrap_or(0) > now
        {
            return vec![];
        }
        let my_camp = ar.a(id).camp;
        if slot == 2 || slot == 10 {
            if !ar.actors.contains_key(&target_id) || target_id == id {
                return vec![];
            }
            let t = ar.a(target_id);
            let max_r = if slot == 2 { 264.0 } else { 360.0 };
            if !t.alive()
                || ar.is_untargetable(target_id)
                || t.info.npc()
                || dist(start, t.position_at(now)) > max_r
                || (slot == 10 && t.camp == my_camp)
            {
                return vec![];
            }
            if t.camp != my_camp && !team_visible(ar, id, target_id, now) {
                return vec![];
            }
        }
        if slot == 2 && st(ar, id).link.is_some() {
            return vec![];
        }
        if slot == 0 && start == dest {
            return vec![];
        }
        let power = ar.combat_stat(id, "iAttack", now);
        let base_cd = match slot {
            0 => ar.fire_interval(id, now),
            1 => 8000,
            2 => 30000,
            10 => 5000,
            _ => 0,
        };
        let cd = ar.skill_cooldown(id, base_cd, Some(slot));
        ar.am(id).cooldowns.insert(slot, now + cd);
        if slot == 0 {
            let mut packets = ar.shoot(
                id,
                332100,
                start,
                dest,
                now,
                power,
                Shot {
                    school: School::Physical,
                    basic: true,
                    ..Default::default()
                },
            );
            packets.push(self.cooldown(ar, id, slot, false));
            return packets;
        }
        let serial = next_serial(ar, id);
        let token = ar.new_id(2);
        let gen = ar.a(id).generation;
        let mut packets = vec![Scene {
            skills: vec![ar.skill_ev(
                id,
                slot_id(slot),
                start,
                dest,
                target_id,
                if slot == 2 { 1 } else { 0 },
            )],
            ..Default::default()
        }
        .packet()];
        if slot == 1 {
            stm(ar, id).bat = Some(BatCast {
                serial,
                power,
                generation: gen,
                begin: now,
            });
            for enemy in ar.enemies(id, true) {
                if dist(start, ar.a(enemy).position_at(now)) <= 120.0 {
                    packets.extend(Self::hit(
                        ar,
                        id,
                        enemy,
                        power * dl(".68"),
                        now,
                        gen,
                        false,
                    ));
                }
            }
            for template in 332202..332211 {
                packets.extend(ar.b(id, template, now, None));
            }
            ar.qc(id, now + 500, "dracula_bat", json!([serial, 1]));
        } else if slot == 10 {
            let tgen = ar.a(target_id).generation;
            stm(ar, id).link = Some(LinkCast {
                serial,
                token,
                target: target_id,
                target_generation: tgen,
                generation: gen,
                end: now + 5000,
                next_tick_at: now + 1000,
                values: None,
                versions: None,
            });
            packets.extend(ar.b(id, 332401, now, Some(target_id)));
            packets.extend(ar.b(id, 332402, now, None));
            ar.qc(id, now + 50, "dracula_link", json!(serial));
        } else {
            let tgen = ar.a(target_id).generation;
            stm(ar, id).ready = Some(ReadyCast {
                serial,
                target: target_id,
                target_generation: tgen,
                power,
            });
            for (aid, template) in [(id, 332311), (target_id, 332313)] {
                if ar.a(aid).camp != my_camp && ar.cc_immune(aid, now, false) {
                    continue;
                }
                let (origin, stopped) = prepare_displacement(ar, aid, now, false, false);
                packets.extend(stopped);
                {
                    let a = ar.am(aid);
                    a.position = origin;
                    a.motion = None;
                }
                packets.extend(ar.b(id, template, now, Some(aid)));
                ar.am(aid).ext.dracula_ritual = Some(serial);
                packets.extend(ar.sync_speed(aid, now));
            }
            ar.qc(id, now + 1500, "dracula_swap", json!(serial));
        }
        packets.push(self.cooldown(ar, id, slot, slot == 1));
        packets.extend(ar.sync_speed(id, now));
        packets
    }
}
