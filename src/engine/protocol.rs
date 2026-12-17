//! Port of `server/combat_protocol.py` + recipient metadata of `battle_participants.py`.

use super::geometry::{pyround, P};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Audience {
    All,
    Only(Vec<u32>),
    Except(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub mid: u16,
    pub body: Vec<u8>,
    pub audience: Audience,
}

impl Packet {
    pub fn new(mid: u16, body: Vec<u8>) -> Packet {
        Packet {
            mid,
            body,
            audience: Audience::All,
        }
    }
    /// `private(actor, packet)`
    pub fn private(self, actor: u32) -> Packet {
        Packet {
            audience: Audience::Only(vec![actor]),
            ..self
        }
    }
    /// `other_viewers(actor, packet)`
    pub fn others(self, actor: u32) -> Packet {
        Packet {
            audience: Audience::Except(actor),
            ..self
        }
    }
}

pub type Packets = Vec<Packet>;

#[derive(Default)]
pub struct W(pub Vec<u8>);

impl W {
    pub fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    pub fn i8(mut self, v: i8) -> Self {
        self.0.push(v as u8);
        self
    }
    pub fn u16(mut self, v: u16) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i16(mut self, v: i16) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u32(mut self, v: u32) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i32(mut self, v: i32) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u64(mut self, v: u64) -> Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn bytes(mut self, b: &[u8]) -> Self {
        self.0.extend_from_slice(b);
        self
    }
    pub fn done(self) -> Vec<u8> {
        self.0
    }
}

pub fn r16(v: f64) -> i16 {
    pyround(v) as i16
}

/// `props(skill, slot, count=-1, end=0, next_charge=0)` → `<IBbQQ`
pub fn props(skill: u32, slot: u8, count: i8, end: u64, next_charge: u64) -> Vec<u8> {
    W::default()
        .u32(skill)
        .u8(slot)
        .i8(count)
        .u64(end)
        .u64(next_charge)
        .done()
}

#[derive(Default, Clone, Debug)]
pub struct Scene {
    pub moves: Vec<Vec<u8>>,
    pub fires: Vec<Vec<u8>>,
    pub skills: Vec<Vec<u8>>,
    pub hp: Vec<Vec<u8>>,
    pub mp: Vec<Vec<u8>>,
    pub blown_bullets: Vec<Vec<u8>>,
    pub expired_bullets: Vec<Vec<u8>>,
    pub shields: Vec<Vec<u8>>,
    pub removed: Vec<Vec<u8>>,
}

impl Scene {
    /// `scene(...)` → S1564 (moves, fires, skills, hp, npcDeaths, mp, blown, removed, expired, shields).
    pub fn packet(self) -> Packet {
        let mut b = Vec::new();
        for v in [
            self.moves,
            self.fires,
            self.skills,
            self.hp,
            Vec::new(),
            self.mp,
            self.blown_bullets,
            self.removed,
            self.expired_bullets,
            self.shields,
        ] {
            b.extend_from_slice(&(v.len() as u16).to_le_bytes());
            for item in v {
                b.extend_from_slice(&item);
            }
        }
        Packet::new(1564, b)
    }
}

pub fn id_bytes(id: u32) -> Vec<u8> {
    id.to_le_bytes().to_vec()
}

pub fn blown(id: u32) -> Packet {
    Scene {
        blown_bullets: vec![id_bytes(id)],
        ..Default::default()
    }
    .packet()
}

pub fn expired(id: u32) -> Packet {
    Scene {
        expired_bullets: vec![id_bytes(id)],
        ..Default::default()
    }
    .packet()
}

pub fn removed(id: u32) -> Packet {
    Scene {
        removed: vec![id_bytes(id)],
        ..Default::default()
    }
    .packet()
}

/// `skill_event(skill,start,dest,target,owner,ready)` → `<IIIhhhhBB`
pub fn skill_event(skill: u32, start: P, dest: P, target: u32, owner: u32, ready: u8) -> Vec<u8> {
    W::default()
        .u32(owner)
        .u32(target)
        .u32(skill)
        .i16(r16(start.0))
        .i16(r16(start.1))
        .i16(r16(dest.0))
        .i16(r16(dest.1))
        .u8(ready)
        .u8(1)
        .done()
}

/// `move_event(position, speed, kind, owner)` → `<IhhhBB` (direction 8)
pub fn move_event(pos: P, speed: i64, kind: u8, owner: u32) -> Vec<u8> {
    W::default()
        .u32(owner)
        .i16(r16(pos.0))
        .i16(r16(pos.1))
        .i16(speed as i16)
        .u8(8)
        .u8(kind)
        .done()
}

/// `stop_move(scene_id, owner, position)` → S1554
pub fn stop_move(scene_id: u32, owner: u32, pos: P) -> Packet {
    Packet::new(
        1554,
        W::default()
            .u32(scene_id)
            .u32(owner)
            .i16(r16(pos.0))
            .i16(r16(pos.1))
            .done(),
    )
}

pub fn hp_packet(owner: u32, hp_ceil: i64) -> Packet {
    Scene {
        hp: vec![W::default().u32(owner).i32(hp_ceil as i32).done()],
        ..Default::default()
    }
    .packet()
}

pub fn shield_packet(owner: u32, amount_ceil: i64) -> Packet {
    Scene {
        shields: vec![W::default().u32(owner).i32(amount_ceil as i32).done()],
        ..Default::default()
    }
    .packet()
}

/// `for_viewer`: filter recipients and convert local-slot S1579 for remote humans.
pub fn for_viewer(packets: &[Packet], viewer: u32) -> Vec<(u16, Vec<u8>)> {
    let mut out = Vec::new();
    for p in packets {
        match &p.audience {
            Audience::Only(v) if !v.contains(&viewer) => continue,
            Audience::Except(x) if *x == viewer => continue,
            _ => {}
        }
        let (mut mid, mut body) = (p.mid, p.body.clone());
        if mid == 1579 {
            let owner = if body.len() >= 26 {
                u32::from_le_bytes([body[22], body[23], body[24], body[25]])
            } else {
                1
            };
            body.truncate(22);
            body.extend_from_slice(&owner.to_le_bytes());
            mid = 1572;
        }
        if matches!(mid, 1581 | 1585 | 1588 | 1590) && p.audience == Audience::All && viewer != 1 {
            continue;
        }
        if mid == 1550
            && body.len() >= 4
            && u32::from_le_bytes([body[0], body[1], body[2], body[3]]) != viewer
        {
            continue;
        }
        out.push((mid, body));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_struct_formats() {
        assert_eq!(props(1, 2, -1, 3, 4).len(), 4 + 1 + 1 + 8 + 8);
        assert_eq!(skill_event(1, (0., 0.), (1., 1.), 0, 1, 0).len(), 22);
        assert_eq!(move_event((1., 2.), 3, 5, 9).len(), 12);
        let s = Scene {
            blown_bullets: vec![id_bytes(7)],
            ..Default::default()
        }
        .packet();
        assert_eq!(s.mid, 1564);
        assert_eq!(s.body.len(), 10 * 2 + 4);
    }
}
