//! Port of `server/melee_common.py`.

use super::arena::{Arena, Flight, Kind};
use super::geometry::{dist, point_at, rp, P};
use super::protocol::{blown, expired, stop_move, Packets};

/// `prepare_displacement(target, now, interrupt, cancel_motion)` → (pose, packets).
pub fn prepare_displacement(
    ar: &mut Arena,
    id: u32,
    now: i64,
    interrupt: bool,
    cancel_motion: bool,
) -> (P, Packets) {
    let mut packets = Vec::new();
    let a = ar.a(id);
    let motion = a.motion;
    let forced_until = a.forced_until;
    let kind = a.motion_kind;
    if cancel_motion && motion.is_some() {
        let m = motion.unwrap();
        let mut position = a.position_at(now);
        if (kind != 0 || forced_until > now) && m.3 > now {
            position = ar.stop_position(id, now, None);
        }
        let a = ar.am(id);
        a.position = position;
        a.motion = None;
        packets.push(stop_move(ar.scene_id, id, position));
        if forced_until > now && forced_until == m.3 {
            ar.am(id).forced_until = now;
        }
    } else if let Some(m) = motion {
        if (kind != 0 || forced_until > now) && m.3 > now {
            let current = a.position_at(now);
            let stopped = ar.stop_position(id, now, None);
            if stopped != current {
                let a = ar.am(id);
                a.position = stopped;
                a.motion = None;
                packets.push(stop_move(ar.scene_id, id, stopped));
            }
        }
    }
    if interrupt {
        let k = ar.a(id).kit;
        packets.extend(k.interrupt(ar, id, now, false));
    }
    (ar.a(id).position_at(now), packets)
}

pub fn aimed(start: P, dest: P, distance: f64, fixed: bool) -> P {
    let length = dist(start, dest);
    if length == 0.0 {
        return start;
    }
    rp(point_at(
        start,
        dest,
        if fixed {
            distance / length
        } else {
            (distance / length).min(1.0)
        },
    ))
}

pub fn in_cone(pos: P, start: P, dest: P, radius: f64, degrees: f64) -> bool {
    if dist(start, pos) > radius {
        return false;
    }
    let angle =
        (pos.1 - start.1).atan2(pos.0 - start.0) - (dest.1 - start.1).atan2(dest.0 - start.0);
    angle.sin().atan2(angle.cos()).abs() <= (degrees / 2.0).to_radians()
}

pub fn in_strip(pos: P, start: P, dest: P, length: f64, width: f64) -> bool {
    let (dx, dy) = (dest.0 - start.0, dest.1 - start.1);
    let distance = dx.hypot(dy);
    if distance == 0.0 {
        return false;
    }
    let (x, y) = (pos.0 - start.0, pos.1 - start.1);
    let along = (x * dx + y * dy) / distance;
    0.0 <= along && along <= length && (x * dy - y * dx).abs() / distance <= width / 2.0
}

/// `piercing_step(actor, flight, now, on_hit, pierce, contact_radius)`.
pub fn piercing_step(
    ar: &mut Arena,
    id: u32,
    mut f: Flight,
    now: i64,
    on_hit: &dyn Fn(&mut Arena, u32, &Flight, u32, i64) -> Packets,
    pierce: bool,
    contact_radius: f64,
) -> Packets {
    let span = (f.finish - f.begin).max(1) as f64;
    let start = point_at(f.start, f.end, (f.previous - f.begin) as f64 / span);
    let end = point_at(f.start, f.end, ((now - f.begin) as f64 / span).min(1.0));
    let wall = if f.through_walls {
        None
    } else {
        ar.geometry.bullet_wall(start, end)
    };
    let mut contacts: Vec<(f64, u32, (u32, u32))> = Vec::new();
    for t in ar.enemies(id, false) {
        let key = (t, ar.a(t).generation);
        if f.hits.contains(&key) {
            continue;
        }
        if let Some(h) = ar.actor_contact(start, end, t, f.previous, now, contact_radius) {
            if wall.map_or(true, |w| h < w) {
                contacts.push((h, t, key));
            }
        }
    }
    contacts.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap());
    let mut packets = Vec::new();
    for (_, t, key) in contacts {
        if ar.projectile_blocked(id, t, now) {
            packets.push(expired(f.id));
            return packets;
        }
        f.hits.insert(key);
        packets.extend(on_hit(ar, id, &f, t, now));
        if !pierce {
            packets.push(blown(f.id));
            return packets;
        }
    }
    if wall.is_some() || now >= f.finish {
        packets.push(if wall.is_some() {
            blown(f.id)
        } else {
            expired(f.id)
        });
        return packets;
    }
    f.previous = now;
    let finish = f.finish;
    ar.q(id, (now + 20).min(finish), Kind::Flight(Box::new(f)));
    packets
}

/// `accept_water_reclip(target, cast)`: accept only a recorded continuation of this cast's
/// water-clipped motion (ThuyTinh records `target.ext.water_motion_reclip`). `cast_motion` is
/// `cast['motion']`, `cast_origin` is `cast['water_motion_origin']['motion']` (updated on success).
pub fn accept_water_reclip(
    ar: &Arena,
    target: u32,
    cast_motion: Option<super::arena::Motion>,
    cast_origin: &mut Option<super::arena::Motion>,
) -> bool {
    let t = ar.a(target);
    let Some(record) = &t.ext.water_motion_reclip else {
        return false;
    };
    if record.generation != t.generation || t.motion.is_none() || t.motion != Some(record.motion) {
        return false;
    }
    let Some(origin) = record.origin_motion else {
        return false;
    };
    let expected = cast_origin.or(cast_motion);
    if expected != Some(origin) {
        return false;
    }
    *cast_origin = Some(origin);
    true
}
