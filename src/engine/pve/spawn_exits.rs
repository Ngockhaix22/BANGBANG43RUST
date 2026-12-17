//! Port of `d:\BANGBANG\server\pve_spawn_exits.py`: explicit local chapter-6 spawn exits
//! when authored unrouted NPCs overlap live destructible cover.

use super::super::arena::Arena;
use super::super::geometry::{dist, rect_contact, Rect, P};

struct ExitRule {
    map_id: i64,
    point: i64,
    origin: P,
    wave: i64,
    repeat: i64,
    births: &'static [(i64, P)],
    covers: &'static [(u32, i64, Rect)],
}

const EXITS: &[ExitRule] = &[
    ExitRule {
        map_id: 603,
        point: 301,
        origin: (250.0, 1000.0),
        wave: 3,
        repeat: 0,
        births: &[(702, (324.0, 996.0)), (703, (324.0, 1068.0))],
        covers: &[
            (20005, 2004, (191.0, 952.0, 263.0, 1024.0)),
            (20006, 2003, (167.0, 1024.0, 239.0, 1096.0)),
        ],
    },
    ExitRule {
        map_id: 30102,
        point: 211,
        origin: (359.0, 1418.0),
        wave: 1,
        repeat: 1,
        births: &[(3110201, (348.0, 1380.0)), (3110202, (420.0, 1380.0))],
        covers: &[(21001, 4318, (267.0, 1426.0, 411.0, 1570.0))],
    },
];

pub fn resolve_spawn_position(
    ar: &Arena,
    point: i64,
    source: P,
    camp: u8,
    wave: i64,
    repeat: i64,
    template: i64,
    local_mechanics_enabled: bool,
    now: i64,
) -> P {
    if !local_mechanics_enabled || camp != 0 || ar.geometry.can_walk_to(source) {
        return source;
    }
    let Some(rule) = EXITS
        .iter()
        .find(|r| r.map_id == ar.geometry.id && r.point == point)
    else {
        return source;
    };
    if wave != rule.wave || repeat != rule.repeat || source != rule.origin {
        return source;
    }
    let Some(&(_, birth)) = rule.births.iter().find(|&&(t, _)| t == template) else {
        return source;
    };
    let mut live: Vec<Rect> = Vec::new();
    for &(instance, kind, rect) in rule.covers {
        let Some(actor) = ar.actors.get(&((3u32 << 26) | instance)) else {
            continue;
        };
        if !actor.alive() {
            continue;
        }
        if actor.info.int("npc_template") != kind || actor.map_rect != Some(rect) {
            return source;
        }
        live.push(rect);
    }
    if live.is_empty()
        || rect_contact(source, source, &live, 35.999).is_none()
        || ar
            .geometry
            .wall_contact(source, source, 35.999, &live, false)
            .is_some()
    {
        return source;
    }
    let water = ar.water_rects(now);
    if dist(source, birth) > 128.0
        || !ar.geometry.can_walk_to(birth)
        || ar
            .geometry
            .wall_contact(source, birth, 35.999, &live, false)
            .is_some()
        || rect_contact(source, birth, &water, 35.999).is_some()
    {
        return source;
    }
    birth
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exits_table_contains_chapter6_rules() {
        assert_eq!(EXITS.len(), 2);
        assert_eq!(EXITS[0].map_id, 603);
        assert_eq!(EXITS[1].map_id, 30102);
    }
}
