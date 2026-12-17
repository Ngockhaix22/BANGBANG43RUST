//! Port of `d:\BANGBANG\server\pve_hazards.py`: one-shot PvE mines (700), airstrikes (600), and bombs (800).

use super::super::arena::Arena;
use super::super::geometry::{dist, rect_contact, P};
use super::super::modes::death_city::DeathCityState;
use super::super::num::{d, dl, Dec};
use super::super::protocol::{removed, Packets};

#[derive(Clone, Debug)]
pub struct PveHazard {
    pub source: i64,
    pub template: u32,
    pub camp: u8,
    pub position: P,
    pub active: bool,
    pub done: bool,
    pub end_at: i64,
    pub visual: Option<u32>,
}

pub fn initialize(ar: &mut Arena, airstrikes: bool) -> (Vec<PveHazard>, Packets) {
    let mut hazards = Vec::new();
    let mut packets = Vec::new();
    let props: Vec<(i64, u32, u8, P)> = ar
        .geometry
        .data
        .get("pve_props")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let a = item.as_array()?;
                    Some((
                        a.first()?.as_i64()?,
                        a.get(1)?.as_u64()? as u32,
                        a.get(2)?.as_u64()? as u8,
                        (a.get(3)?.as_f64()?, a.get(4)?.as_f64()?),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();

    for (source, tpl, camp, pos) in props {
        let allowed = if airstrikes {
            matches!(tpl, 600 | 700 | 800)
        } else {
            matches!(tpl, 700 | 800)
        };
        if !allowed {
            continue;
        }
        let visual = if tpl == 800 {
            let (vid, pkt) = DeathCityState::put_scene(ar, tpl, pos);
            packets.push(pkt);
            Some(vid)
        } else {
            None
        };
        hazards.push(PveHazard {
            source,
            template: tpl,
            camp,
            position: pos,
            active: false,
            done: false,
            end_at: 0,
            visual,
        });
    }
    (hazards, packets)
}

fn contacts(ar: &Arena, rec: &PveHazard, radius: f64, now: i64) -> Vec<u32> {
    let water = ar.water_rects(now);
    let mut out = Vec::new();
    for a in ar.actors.values() {
        if !a.alive() || a.info.flag("pve_hostage") {
            continue;
        }
        if matches!(rec.template, 600 | 700) && (a.camp == rec.camp || a.info.flag("map_object")) {
            continue;
        }
        let dest = a.position_at(now);
        if dist(rec.position, dest) > radius || !ar.is_area_targetable(a.id) {
            continue;
        }
        let excl: Vec<_> = a.map_rect.into_iter().collect();
        if ar
            .geometry
            .wall_contact(rec.position, dest, 0.0, &excl, false)
            .is_some()
        {
            continue;
        }
        if rect_contact(rec.position, dest, &water, 0.0).is_none() {
            out.push(a.id);
        }
    }
    out
}

pub fn tick(ar: &mut Arena, hazards: &mut [PveHazard], player_id: u32, now: i64) -> Packets {
    let mut packets = Vec::new();
    for rec in hazards.iter_mut() {
        if rec.done {
            continue;
        }
        let mine = rec.template == 700;
        let airstrike = rec.template == 600;
        if !rec.active {
            let trigger = if mine || airstrike {
                !contacts(ar, rec, 60.0, now).is_empty()
            } else {
                ar.actors.get(&player_id).map_or(false, |p| {
                    p.alive()
                        && !ar.in_stasis(player_id)
                        && dist(p.position_at(now), rec.position) <= 96.0
                })
            };
            if !trigger {
                continue;
            }
            if let Some(vid) = rec.visual.take() {
                packets.push(removed(vid));
            }
            rec.active = true;
            rec.end_at = now
                + if mine {
                    1200
                } else if airstrike {
                    2000
                } else {
                    5000
                };
            let active_tpl = if mine {
                702
            } else if airstrike {
                602
            } else {
                802
            };
            let (vid, pkt) = DeathCityState::put_scene(ar, active_tpl, rec.position);
            rec.visual = Some(vid);
            packets.push(pkt);
        }
        if now < rec.end_at {
            continue;
        }
        rec.done = true;
        if let Some(vid) = rec.visual.take() {
            packets.push(removed(vid));
        }
        let radius = if mine {
            120.0
        } else if airstrike {
            192.0
        } else {
            216.0
        };
        let victims = contacts(ar, rec, radius, now);
        for tid in victims {
            let max_hp = ar.a(tid).max_hp;
            let raw = if mine {
                max_hp * dl(".25")
            } else if airstrike {
                max_hp * dl(".4")
            } else {
                d(1000) + max_hp * dl(".55")
            };
            let new_hp = (ar.a(tid).hp - raw).max(Dec::ZERO);
            packets.extend(ar.commit_hp(tid, new_hp, now, false));
            if ar.pk.as_ref().map_or(false, |p| p.finished) {
                return packets;
            }
        }
    }
    packets
}
