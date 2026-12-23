//! Port of `d:\BANGBANG\server\map_objects.py`: native destructible scenery, repair boxes,
//! map turrets, item drops, and air drops.

use super::arena::{Actor, Arena, Dmg, Info, Kind, Shot};
use super::data::{skill, table_row, Row, RowExt};
use super::geometry::{dist, pyround, rect_contact, P};
use super::kits::Kit;
use super::loadouts;
use super::num::{ceil_i, d, dl, ds, quantize, Dec, School};
use super::pk;
use super::protocol::{hp_packet, removed, Packet, Packets, W};
use serde_json::{json, Value};
use std::any::Any;
use std::collections::HashMap;

pub const PICKUPS: [i64; 7] = [105, 106, 412, 413, 414, 417, 418];

pub fn is_ordinary_template(tpl: i64) -> bool {
    (2000..2042).contains(&tpl) || (3004..3010).contains(&tpl) || matches!(tpl, 5030 | 5031 | 9003)
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct MapDrop {
    pub id: u32,
    pub template: i64,
    pub pos: P,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct MapObjectState {
    pub ordinary_obstacle: bool,
    pub repair_box: bool,
    pub repair_target: Option<(u32, u32, u64)>,
    pub repair_serial: u64,
    pub explosion: Option<(f64, i64)>,
    pub script_removes: Vec<u32>,
    pub unlocked_by: Vec<u32>,
    pub turret_skill: i64,
    pub turret_next_shot_at: i64,
    pub turret_target: Option<(u32, u32)>,
    pub turret_hits: i64,
    pub turret_shot_serial: u64,
    pub turret_last_hit_serial: u64,
    pub pve_gate: bool,
    pub pve_bomb_only: bool,
    #[serde(default)]
    pub pve_decor_immune: bool,
    #[serde(with = "super::persistence::opt_dec_serde")]
    pub skill_damage_multiplier: Option<Dec>,
    pub spider_nest: Option<i64>,
}

pub struct MapObjectKit;
pub static MAP_OBJECT_KIT: MapObjectKit = MapObjectKit;

pub(crate) fn turret_locked(ar: &Arena, id: u32) -> bool {
    let st = ar.a(id).st::<MapObjectState>();
    st.unlocked_by
        .iter()
        .any(|u| ar.actors.get(u).map_or(false, |a| a.alive()))
}

pub(crate) fn unlocked_by(ar: &Arena, id: u32) -> Vec<u32> {
    ar.a(id).st::<MapObjectState>().unlocked_by.clone()
}

impl Kit for MapObjectKit {
    fn name(&self) -> &'static str {
        "map_object"
    }

    fn new_state(&self, _actor: &Actor) -> Box<dyn Any + Send> {
        Box::new(MapObjectState::default())
    }

    fn dump_state(&self, state: &dyn Any) -> Value {
        state
            .downcast_ref::<MapObjectState>()
            .and_then(|s| serde_json::to_value(s).ok())
            .unwrap_or(Value::Null)
    }

    fn restore_state(&self, _actor: &Actor, data: &Value, delta_ms: i64) -> Box<dyn Any + Send> {
        let rebased = super::persistence::rebase_json_times(data, delta_ms);
        Box::new(serde_json::from_value::<MapObjectState>(rebased).unwrap_or_default())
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

    fn slots(&self) -> &'static [u8] {
        &[]
    }

    fn pinned(&self) -> bool {
        true
    }

    fn no_speed_sync(&self) -> bool {
        true
    }

    fn cc_immune(&self, _ar: &Arena, _id: u32, _now: i64) -> bool {
        true
    }

    fn reject_buff(&self, ar: &Arena, id: u32, row: &Row, source: u32, _now: i64) -> bool {
        let st = ar.a(id).st::<MapObjectState>();
        !(st.repair_box && source == id && row.i("nBuffId") == 40001)
    }

    fn damage_immune(&self, ar: &Arena, id: u32, _now: i64) -> bool {
        let st = ar.a(id).st::<MapObjectState>();
        st.pve_gate || st.pve_bomb_only || st.pve_decor_immune || turret_locked(ar, id)
    }

    fn extra_reductions(
        &self,
        ar: &Arena,
        id: u32,
        _attacker: u32,
        basic: bool,
        _now: i64,
    ) -> Vec<Dec> {
        if !basic {
            if let Some(m) = ar.a(id).st::<MapObjectState>().skill_damage_multiplier {
                if m != Dec::ONE {
                    return vec![Dec::ONE - m];
                }
            }
        }
        vec![]
    }

    fn respawn_override(
        &self,
        _ar: &mut Arena,
        _id: u32,
        _now: i64,
        _generation: u32,
    ) -> Option<Packets> {
        Some(vec![])
    }

    fn commit_hp_override(
        &self,
        ar: &mut Arena,
        id: u32,
        mut hp: Dec,
        now: i64,
        critical: bool,
    ) -> Option<Packets> {
        if !ar.a(id).alive() || ar.pk.as_ref().map_or(false, |p| p.finished) {
            return Some(vec![]);
        }
        let cur_hp = ar.a(id).hp;
        let max_hp = ar.a(id).max_hp;
        let (
            pve_gate,
            pve_bomb,
            pve_decor_immune,
            ordinary,
            is_base,
            script_removes,
            explosion,
            spider_nest,
        ) = {
            let st = ar.a(id).st::<MapObjectState>();
            (
                st.pve_gate,
                st.pve_bomb_only,
                st.pve_decor_immune,
                st.ordinary_obstacle,
                ar.a(id).info.flag("base"),
                st.script_removes.clone(),
                st.explosion,
                st.spider_nest,
            )
        };
        if hp < cur_hp && (pve_gate || pve_bomb || pve_decor_immune || turret_locked(ar, id)) {
            return Some(vec![]);
        }
        if ordinary && hp < cur_hp {
            hp = (cur_hp - max_hp / d(4)).max(Dec::ZERO);
        }
        let before = cur_hp;
        // Match `MapObject.commit_hp`: Python evaluates `max(D(0), quantize(hp))`,
        // retaining exponent zero when both operands compare equal at zero.
        let new_hp = Dec::ZERO.max(quantize(hp));
        {
            let a = ar.am(id);
            a.hp = new_hp;
            a.info.extra.insert("hp".into(), json!(ceil_i(new_hp)));
        }
        pk::record_structure_hp(ar, id, before);
        let delta = ceil_i(new_hp) - ceil_i(before);
        let credit = ar.a(id).damage_credit;
        let fury = u8::from(critical && delta < 0);
        let mut packets = vec![
            Packet::new(
                1605,
                W::default()
                    .u16(1)
                    .u32(id)
                    .i32(delta as i32)
                    .u8(fury)
                    .u32(credit.map(|c| c.0).unwrap_or(id))
                    .done(),
            ),
            hp_packet(id, ceil_i(new_hp)),
        ];

        if !ar.a(id).alive() {
            packets.extend(loadouts::reward_death(ar, id, now));
            if is_base {
                packets.extend(pk::finish(ar, now));
                return Some(packets);
            }
            packets.push(removed(id));
            packets.extend(cancel_repair(ar, id, now));
            for inst in script_removes {
                let oid = (3u32 << 26) | inst;
                if let Some(obj) = ar.actors.get_mut(&oid) {
                    if obj.alive() {
                        obj.hp = Dec::ZERO;
                        obj.info.extra.insert("hp".into(), json!(0));
                        packets.push(removed(oid));
                    }
                }
            }
            rebuild_geometry(ar);
            let pos = ar.a(id).position;
            packets.extend(drop_item(ar, pos));
            if let Some((radius, dmg)) = explosion {
                packets.extend(explode(ar, id, pos, radius, dmg, now, credit));
            }
            if let Some(nest_point) = spider_nest {
                if !ar.pk.as_ref().map_or(false, |p| p.finished) {
                    packets.extend(super::modes::map_mechanics::open_nest(ar, nest_point, now));
                }
            }
            if super::pve::chapters::PveChapterRuntime::is_pve_map(ar)
                && !ar.pk.as_ref().map_or(false, |p| p.finished)
            {
                packets.extend(super::pve::chapters::PveChapterRuntime::object_destroyed(
                    ar, id, now,
                ));
            }
        }
        Some(packets)
    }

    fn event(&self, ar: &mut Arena, id: u32, now: i64, kind: &str, data: &Value) -> Packets {
        if kind == "map_repair" {
            let serial = data.get(0).and_then(|v| v.as_u64()).unwrap_or(0);
            let tid = data.get(1).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let tgen = data.get(2).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let count = data.get(3).and_then(|v| v.as_i64()).unwrap_or(0);
            let amount = ds(data.get(4).and_then(|v| v.as_str()).unwrap_or("0"));
            let active = ar.a(id).st::<MapObjectState>().repair_target;
            if active != Some((tid, tgen, serial)) {
                return vec![];
            }
            let valid_target = ar
                .actors
                .get(&tid)
                .map_or(false, |t| t.alive() && t.generation == tgen);
            if !ar.a(id).alive() || !valid_target {
                return cancel_repair(ar, id, now);
            }
            let mut packets = ar.restore_hp(tid, amount, now);
            if count == 5 {
                packets.extend(cancel_repair(ar, id, now));
            }
            return packets;
        }
        if kind == "turret_shot_result" {
            let serial = data.get(0).and_then(|v| v.as_u64()).unwrap_or(0);
            if ar.a(id).alive() {
                let st = ar.a(id).st::<MapObjectState>();
                if st.turret_last_hit_serial != serial && st.turret_shot_serial == serial {
                    // map_objects.py:194: a chasing shot can outlive the first check.
                    if ar.pending.iter().any(|p| {
                        matches!(&p.ev,
                        super::arena::Ev::Actor(owner, Kind::Flight(f))
                        if *owner == id && f.template == 301 && f.target.is_some()
                            && f.context.as_u64() == Some(serial))
                    }) {
                        ar.q(
                            id,
                            now + 480,
                            Kind::Custom("turret_shot_result".into(), json!([serial])),
                        );
                    } else {
                        ar.am(id).st_mut::<MapObjectState>().turret_hits = 0;
                    }
                }
            }
            return vec![];
        }
        vec![]
    }

    fn projectile_targetable(
        &self,
        ar: &Arena,
        id: u32,
        _f: &super::arena::Flight,
        target: u32,
        _now: i64,
    ) -> Option<bool> {
        if !ar.a(id).info.flag("map_turret") {
            return None;
        }
        if ar.a(target).info.flag("map_object") {
            return Some(false);
        }
        None
    }

    fn flight(
        &self,
        ar: &mut Arena,
        id: u32,
        mut f: super::arena::Flight,
        now: i64,
    ) -> Option<Packets> {
        if ar.a(id).info.flag("map_turret") && f.target.is_some() && f.template == 301 {
            let tid = f.target.unwrap();
            let present = ar.actors.get(&tid).map_or(false, |t| {
                t.alive()
                    && Some(t.generation) == f.target_generation
                    && !ar.in_stasis(tid)
                    && !(t.info.flag("untargetable") && t.info.flag("damage_immune"))
            });
            if !present {
                return Some(vec![super::protocol::Scene {
                    expired_bullets: vec![f.id.to_le_bytes().to_vec()],
                    ..Default::default()
                }
                .packet()]);
            }
            f.finish = now + 480;
            return Some(ar.base_flight(id, f, now));
        }
        None
    }

    fn on_bullet_hit(
        &self,
        ar: &mut Arena,
        id: u32,
        f: &super::arena::Flight,
        target: u32,
        _now: i64,
    ) -> Packets {
        if !ar.a(id).info.flag("map_turret") {
            return vec![];
        }
        let Some(serial) = f.context.as_u64() else {
            return vec![];
        };
        let tgen = ar.a(target).generation;
        let alive = ar.a(id).alive();
        let st = ar.am(id).st_mut::<MapObjectState>();
        st.turret_last_hit_serial = serial;
        if alive && serial == st.turret_shot_serial {
            let key = (target, tgen);
            if st.turret_target != Some(key) {
                st.turret_target = Some(key);
                st.turret_hits = 0;
            }
            st.turret_hits = (st.turret_hits + 1).min(5);
        }
        vec![]
    }
}

/// `map_objects.rebuild_geometry(arena)`: removes all destroyed map objects' collision rects
/// from `arena.geometry` and clears cached bot navigation paths so tanks never get stuck on dead NPCs.
pub fn rebuild_geometry(ar: &mut Arena) {
    let mut removed_rects: Vec<super::geometry::Rect> = ar
        .actors
        .values()
        .filter(|a| a.info.flag("map_object") && !a.alive())
        .filter_map(|a| a.map_rect)
        .collect();
    if !ar.pve_open_doors.is_empty() {
        if let Some(barriers) = ar
            .geometry
            .data
            .get("pve_barriers")
            .and_then(|v| v.as_array())
        {
            for bar in barriers {
                let pt = bar.get("point").and_then(|v| v.as_i64()).unwrap_or(-1);
                if ar.pve_open_doors.contains(&pt) {
                    if let Some(rect) = bar.get("rect").and_then(|v| v.as_array()) {
                        if rect.len() == 4 {
                            if let (Some(x), Some(y), Some(w), Some(h)) = (
                                rect[0].as_f64(),
                                rect[1].as_f64(),
                                rect[2].as_f64(),
                                rect[3].as_f64(),
                            ) {
                                removed_rects.push((x, y, w, h));
                            }
                        }
                    }
                }
            }
        }
    }
    ar.geometry.remove_objects(&removed_rects);
    let gid = ar.geometry.id;
    if let Some(nav) = ar.bots.navigation.as_mut() {
        if matches!(gid, 14 | 19 | 70) {
            nav.remove_obstacles(&removed_rects);
        } else {
            nav.clear_caches();
        }
    }
    for brain in ar.bots.brains.values_mut() {
        brain.repath_at = 0;
        brain.path.clear();
    }
}

fn explode(
    ar: &mut Arena,
    id: u32,
    pos: P,
    radius: f64,
    damage: i64,
    now: i64,
    credit: Option<(u32, u32)>,
) -> Packets {
    let water = ar.water_rects(now);
    let mut targets: Vec<u32> = ar
        .actors
        .values()
        .filter(|t| {
            if t.id == id || !t.alive() || !ar.is_area_targetable(t.id) {
                return false;
            }
            let dest = t.position_at(now);
            if dist(pos, dest) > radius {
                return false;
            }
            let excl: Vec<_> = if t.info.flag("map_object") {
                t.map_rect.into_iter().collect()
            } else {
                vec![]
            };
            ar.geometry
                .wall_contact(pos, dest, 0.0, &excl, false)
                .is_none()
                && rect_contact(pos, dest, &water, 0.0).is_none()
        })
        .map(|t| t.id)
        .collect();
    targets.sort_unstable();
    let owner_camp = credit.and_then(|(oid, _)| ar.actors.get(&oid).map(|a| a.camp));
    let mut packets = Vec::new();
    for tid in targets {
        let mut opt = Dmg::to(tid);
        opt.school = School::Physical;
        opt.allow_friendly = true;
        if let (Some(c), Some(oc)) = (credit, owner_camp) {
            if ar.a(tid).info.flag("map_object") || oc != ar.a(tid).camp {
                opt.credit_override = Some(c);
            }
        }
        packets.extend(ar.damage(id, d(damage), now, opt).0);
    }
    packets
}

pub fn cancel_repair(ar: &mut Arena, id: u32, now: i64) -> Packets {
    let prev = ar.am(id).st_mut::<MapObjectState>().repair_target.take();
    let mut packets = ar.remove_buff(id, 40001, now, false);
    if let Some((tid, tgen, _)) = prev {
        if ar.actors.get(&tid).map_or(false, |t| t.generation == tgen) {
            packets.extend(ar.remove_buff(tid, 10, now, false));
        }
    }
    packets
}

pub fn start_repair(ar: &mut Arena, box_id: u32, target_id: u32, now: i64) -> Packets {
    let tgen = ar.a(target_id).generation;
    let amount = ar.a(target_id).max_hp * dl(".04");
    let serial = {
        let st = ar.am(box_id).st_mut::<MapObjectState>();
        st.repair_serial += 1;
        let s = st.repair_serial;
        st.repair_target = Some((target_id, tgen, s));
        s
    };
    ar.am(target_id)
        .info
        .extra
        .insert("_repair_ready_at".into(), json!(now + 15000));
    let mut packets = ar.buff(box_id, 40001, now, None, Some(5000), None, false);
    packets.extend(ar.buff(box_id, 10, now, Some(target_id), Some(5000), None, false));
    packets.extend(ar.buff(box_id, 11, now, Some(target_id), Some(15000), None, false));
    let amt_s = amount.normalize().to_string();
    for count in 1..=5i64 {
        ar.q(
            box_id,
            now + count * 1000,
            Kind::Custom(
                "map_repair".into(),
                json!([serial, target_id, tgen, count, amt_s]),
            ),
        );
    }
    packets
}

pub fn repair_contact(ar: &Arena, box_id: u32, pos: P, now: i64) -> bool {
    let Some(rect) = ar.a(box_id).map_rect else {
        return false;
    };
    if rect_contact(pos, pos, &[rect], 59.999).is_none() {
        return false;
    }
    let bpos = ar.a(box_id).position;
    let contact = rect_contact(pos, bpos, &[rect], 36.0).unwrap_or(0.0);
    let frac = (contact - 0.0001).max(0.0);
    let end = (
        pos.0 + (bpos.0 - pos.0) * frac,
        pos.1 + (bpos.1 - pos.1) * frac,
    );
    let water = ar.water_rects(now);
    ar.geometry
        .wall_contact(pos, end, 35.999, &[], false)
        .is_none()
        && rect_contact(pos, end, &water, 35.999).is_none()
}

/// `MapObject.snapshot(now)` -> S1556.
pub fn snapshot(ar: &Arena, id: u32) -> Packet {
    let a = ar.a(id);
    let tpl = a.info.int("npc_template") as u32;
    let pos = a.position;
    let body = W::default()
        .u32(ar.scene_id)
        .u32(id)
        .u32(tpl)
        .i16(pyround(pos.0) as i16)
        .i16(pyround(pos.1) as i16)
        .i32(ceil_i(a.hp) as i32)
        .u8(a.camp)
        .i32(ceil_i(a.max_hp) as i32)
        .u32(0)
        .i32(0)
        .u16(0)
        .done();
    Packet::new(1556, body)
}

/// `map_objects.item_packet(arena, item)` -> S1556.
pub fn item_packet(scene_id: u32, item: &MapDrop) -> Packet {
    let body = W::default()
        .u32(scene_id)
        .u32(item.id)
        .u32(item.template as u32)
        .i16(pyround(item.pos.0) as i16)
        .i16(pyround(item.pos.1) as i16)
        .i32(1)
        .u8(0)
        .i32(1)
        .u32(0)
        .i32(0)
        .u16(0)
        .done();
    Packet::new(1556, body)
}

/// Every small tower of a camp (`iType 4` that unlocks nothing) also locks that camp's big tower
/// (the one whose fall unlocks the base), so a siege goes small towers -> big tower -> base.
fn guard_big_towers(npcs: &[Value], unlock_map: &mut HashMap<u32, Vec<u32>>) {
    let int = |def: &Value, key: &str| def.get(key).and_then(|v| v.as_i64()).unwrap_or(0);
    let towers: Vec<(u32, i64, bool)> = npcs
        .iter()
        .filter(|def| {
            int(def, "hp") > 0
                && table_row(
                    "NpcTemplate_table.xml",
                    &[("nTemplateId", int(def, "template"))],
                )
                .map_or(false, |row| row.i("iType") == 4)
        })
        .map(|def| {
            let big = def
                .get("unlocks")
                .and_then(|v| v.as_array())
                .map_or(false, |v| !v.is_empty());
            (int(def, "instance") as u32, int(def, "camp"), big)
        })
        .collect();
    for &(big, camp, _) in towers.iter().filter(|t| t.2) {
        let guards = towers.iter().filter(|t| !t.2 && t.1 == camp);
        unlock_map
            .entry(big)
            .or_default()
            .extend(guards.map(|t| (3u32 << 26) | t.0));
    }
}

/// `map_objects.install(arena)`: spawns all destructible `npcs` from `arena.geometry.data`.
pub fn install(ar: &mut Arena) {
    let npcs = ar
        .geometry
        .data
        .get("npcs")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut script_removed_instances: std::collections::HashSet<u32> =
        std::collections::HashSet::new();
    for key in ["pve_zones", "pve_waves"] {
        if let Some(records) = ar.geometry.data.get(key).and_then(|v| v.as_array()) {
            for rec in records {
                if let Some(scripts) = rec.get("scripts").and_then(|v| v.as_array()) {
                    for sc in scripts {
                        if let Some(arr) = sc.as_array() {
                            if arr.first().and_then(|v| v.as_i64()) == Some(4) {
                                if let Some(inst) = arr.get(1).and_then(|v| v.as_u64()) {
                                    script_removed_instances.insert(inst as u32);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut unlock_map: HashMap<u32, Vec<u32>> = HashMap::new();
    for def in &npcs {
        let inst = def.get("instance").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        if let Some(ul) = def.get("unlocks").and_then(|v| v.as_array()) {
            for target in ul {
                if let Some(ti) = target.as_u64() {
                    unlock_map
                        .entry(ti as u32)
                        .or_default()
                        .push((3u32 << 26) | inst);
                }
            }
        }
    }

    if ar.small_towers_guard_big && pk::BASE_MAPS.contains(&ar.geometry.id) {
        guard_big_towers(&npcs, &mut unlock_map);
    }

    for def in npcs {
        let hp = def.get("hp").and_then(|v| v.as_i64()).unwrap_or(0);
        if hp <= 0
            || def
                .get("script_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        {
            continue;
        }
        let tpl = def.get("template").and_then(|v| v.as_i64()).unwrap_or(0);
        let Some(row) = table_row("NpcTemplate_table.xml", &[("nTemplateId", tpl)]) else {
            continue;
        };
        let inst = def.get("instance").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let id = (3u32 << 26) | inst;
        let mut camp = def.get("camp").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
        let x = def.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let y = def.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let itype = row.i("iType");
        let is_base = def.get("base").and_then(|v| v.as_bool()).unwrap_or(false);
        let explosion = def
            .get("explosion")
            .and_then(|e| Some((e.get("radius")?.as_f64()?, e.get("damage")?.as_i64()?)));
        let spider_nest = def.get("spider_nest").and_then(|v| v.as_i64());
        let ordinary = itype == 1
            && is_ordinary_template(tpl)
            && explosion.is_none()
            && spider_nest.is_none()
            && !is_base;
        if ordinary {
            camp = 0;
        }
        let mut info = Info {
            acct_id: 0,
            name: row.s("szName").to_string(),
            tank_id: 10000019,
            tank_level: 1,
            human: false,
            in_room: true,
            ..Default::default()
        };
        info.extra.insert("map_object".into(), json!(true));
        info.extra.insert("npc_template".into(), json!(tpl));
        info.extra.insert("base".into(), json!(is_base));
        if itype == 4 {
            info.extra.insert("map_turret".into(), json!(true));
        }
        let is_floor_decal = matches!(tpl, 5018 | 5022);
        let is_indestructible_laser = matches!(tpl, 5001 | 5002 | 5003 | 5005);
        let is_scripted_door = matches!(tpl, 4001 | 4002 | 4006 | 4315 | 5014..=5017)
            && script_removed_instances.contains(&inst);
        if is_floor_decal {
            info.extra.insert("untargetable".into(), json!(true));
        }
        ar.spawn_actor_kit(id, info, camp, (x, y), &MAP_OBJECT_KIT);
        let w = row.i("iWidth") as f64;
        let h = row.i("iHeight") as f64;
        let a = ar.am(id);
        a.hp = d(hp);
        a.max_hp = d(hp);
        a.map_rect = Some((x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0));
        a.stats.insert("iHp".into(), hp.to_string());
        a.stats
            .insert("iArmor".into(), row.s("iBdArmor").to_string());
        a.stats.insert("iEgArmor".into(), "0".into());
        a.stats.insert(
            "iAttack".into(),
            if itype == 4 {
                row.s("iAttack").to_string()
            } else {
                "0".into()
            },
        );
        a.stats.insert(
            "iEgAtk".into(),
            if itype == 4 {
                row.s("iEgAtk").to_string()
            } else {
                "0".into()
            },
        );
        a.stats.insert("iCentesis".into(), "0".into());
        a.stats.insert("iEgCtsis".into(), "0".into());
        a.stats.insert("iSpeed".into(), "0".into());
        a.stats.insert("iMp".into(), "0".into());
        if itype == 4 {
            a.stats
                .insert("iFireInterv".into(), row.s("nInterval").to_string());
            a.stats
                .insert("nFireRange".into(), row.s("iAlertRange").to_string());
        }
        if ordinary {
            // `MapObject.ordinary_obstacle` is read by bot_ai.observe / bot_obstacles on the actor.
            a.info
                .extra
                .insert("ordinary_obstacle".into(), serde_json::json!(true));
        }
        let st = a.st_mut::<MapObjectState>();
        st.ordinary_obstacle = ordinary;
        st.repair_box = itype == 6;
        st.explosion = explosion;
        st.script_removes = def
            .get("removes")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_u64().map(|n| n as u32))
                    .collect()
            })
            .unwrap_or_default();
        st.unlocked_by = unlock_map.remove(&inst).unwrap_or_default();
        st.pve_gate = def
            .get("pve_gate")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        st.pve_decor_immune = is_indestructible_laser || is_floor_decal || is_scripted_door;
        st.spider_nest = spider_nest;
        st.skill_damage_multiplier = def.get("skill_damage_multiplier").and_then(|v| {
            if let Some(s) = v.as_str() {
                Some(super::num::dl(s))
            } else {
                v.as_f64().map(|f| super::num::ds(&f.to_string()))
            }
        });
        if itype == 4 {
            st.turret_skill = row.i("nPropsId");
        }
    }
}

/// Fires a map turret if an enemy tank is in range and line-of-sight.
pub fn fire_turret(ar: &mut Arena, id: u32, now: i64) -> Packets {
    if !ar.a(id).alive() || !ar.a(id).info.flag("map_turret") {
        return vec![];
    }
    let (next_at, turret_skill) = {
        let st = ar.a(id).st::<MapObjectState>();
        (st.turret_next_shot_at, st.turret_skill)
    };
    if now < next_at || turret_skill == 0 {
        return vec![];
    }
    let camp = ar.a(id).camp;
    let pos = ar.a(id).position;
    let range = ar.a(id).stat_i("nFireRange") as f64;
    let water = ar.water_rects(now);
    let mut best: Option<(f64, u32, P)> = None;
    for t in ar.actors.values() {
        if !matches!(t.camp, 1 | 2)
            || t.camp == camp
            || t.info.flag("map_object")
            || !t.alive()
            || ar.is_untargetable(t.id)
        {
            continue;
        }
        let types = ar.buff_types(t.id, now);
        if types.contains(&26) && !types.contains(&32) {
            continue;
        }
        let dest = t.position_at(now);
        if ar.geometry.id == 1 {
            let visible = super::modes::map_mechanics::visible_from(ar, pos, dest)
                || ar.actors.values().any(|a| {
                    a.alive()
                        && a.camp == camp
                        && !a.info.npc()
                        && super::modes::map_mechanics::visible_from(ar, a.position_at(now), dest)
                });
            if !visible {
                continue;
            }
        }
        let d_val = dist(pos, dest);
        if d_val <= 0.0 || d_val > range || rect_contact(pos, dest, &water, 0.0).is_some() {
            continue;
        }
        if best.map_or(true, |(bd, bid, _)| {
            d_val < bd || (d_val == bd && t.id < bid)
        }) {
            best = Some((d_val, t.id, dest));
        }
    }
    let Some((_, tid, dest)) = best else {
        return vec![];
    };
    let tgen = ar.a(tid).generation;
    let interval = ar.a(id).stat_i("iFireInterv").max(100);
    let (hits, serial) = {
        let st = ar.am(id).st_mut::<MapObjectState>();
        if st.turret_target != Some((tid, tgen)) {
            st.turret_target = Some((tid, tgen));
            st.turret_hits = 0;
        }
        st.turret_next_shot_at = now + interval;
        st.turret_shot_serial += 1;
        (st.turret_hits, st.turret_shot_serial)
    };
    let raw = ar.a(id).stats.dec("iAttack") * if hits >= 5 { dl("1.2") } else { Dec::ONE };
    let mut opt = Shot::physical_basic();
    opt.through_walls = true;
    opt.context = json!(serial);
    if turret_skill == 301 {
        opt.target = Some(tid);
    }
    let packets = ar.shoot(id, turret_skill, pos, dest, now, raw, opt);
    let lifetime = skill(turret_skill)
        .map(|r| r.i("iLifeTime"))
        .unwrap_or(1000)
        .max(100);
    ar.q(
        id,
        now + lifetime,
        Kind::Custom("turret_shot_result".into(), json!([serial])),
    );
    packets
}

/// Periodic air drop tick (`map_objects.air_drop_tick`): one public pickup every 60s.
/// `drop_item(arena, pos)`: 30 % chance to leave a pickup where an object broke. The drop is
/// stored in `ar.modes.map_drops` (`arena.pk['drops']`).
pub fn drop_item(ar: &mut Arena, pos: P) -> Packets {
    let draw = ar.rng.random();
    if draw >= 0.3 {
        return vec![];
    }
    let template = PICKUPS[((draw / 0.3 * PICKUPS.len() as f64) as usize).min(PICKUPS.len() - 1)];
    let item = MapDrop {
        id: ar.new_id(4),
        template,
        pos,
    };
    let p = item_packet(ar.scene_id, &item);
    ar.modes.map_drops.push(item);
    vec![p]
}

pub fn air_drop_tick(
    ar: &mut Arena,
    drops: &mut Vec<MapDrop>,
    due_at: &mut i64,
    now: i64,
) -> Packets {
    if ar.pk.as_ref().map_or(true, |p| p.finished) || *due_at <= 0 || now < *due_at {
        return vec![];
    }
    let points: Vec<P> = ar
        .geometry
        .data
        .get("air_drops")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let a = p.as_array()?;
                    Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
                })
                .collect()
        })
        .unwrap_or_default();
    if points.is_empty() {
        *due_at += 60_000;
        return vec![];
    }
    let pool: Vec<i64> = if matches!(ar.geometry.id, 12 | 14 | 50 | 169) {
        let mut p = PICKUPS.to_vec();
        p.push(30110);
        p
    } else {
        PICKUPS.to_vec()
    };
    let template = ar.rng.choice(&pool);
    let pos = ar.rng.choice(&points);
    let item = MapDrop {
        id: ar.new_id(4),
        template,
        pos,
    };
    let pkt = item_packet(ar.scene_id, &item);
    drops.push(item);
    *due_at += 60_000;
    vec![pkt]
}

/// Ticks turrets, repair boxes, and pickup collection (`drops`).
pub fn tick(ar: &mut Arena, drops: &mut Vec<MapDrop>, now: i64) -> Packets {
    let mut packets = Vec::new();
    let mut tanks: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| a.alive() && !a.info.npc() && !ar.in_stasis(a.id))
        .map(|a| a.id)
        .collect();
    tanks.sort_unstable();

    let obj_ids: Vec<u32> = ar
        .actors
        .values()
        .filter(|a| a.alive() && a.info.flag("map_object"))
        .map(|a| a.id)
        .collect();

    for oid in obj_ids {
        if ar.a(oid).info.flag("map_turret") {
            packets.extend(fire_turret(ar, oid, now));
        }
        if !ar.a(oid).st::<MapObjectState>().repair_box {
            continue;
        }
        if let Some((tid, tgen, _)) = ar.a(oid).st::<MapObjectState>().repair_target {
            if !ar
                .actors
                .get(&tid)
                .map_or(false, |t| t.alive() && t.generation == tgen)
            {
                packets.extend(cancel_repair(ar, oid, now));
            } else {
                continue;
            }
        }
        let bcamp = ar.a(oid).camp;
        for &tid in &tanks {
            let t = ar.a(tid);
            let ready_at = t.info.int("_repair_ready_at");
            if (bcamp == 0 || bcamp == t.camp) && t.hp < t.max_hp && now >= ready_at {
                let pos = t.position_at(now);
                if repair_contact(ar, oid, pos, now) {
                    packets.extend(start_repair(ar, oid, tid, now));
                    break;
                }
            }
        }
    }

    let mut remaining = Vec::with_capacity(drops.len());
    for drop in drops.drain(..) {
        let mut collected = false;
        for &tid in &tanks {
            let pos = ar.a(tid).position_at(now);
            if dist(pos, drop.pos) > 48.0 {
                continue;
            }
            match drop.template {
                30110 => {
                    if ar.a(tid).info.battle_level >= 20 {
                        continue;
                    }
                    packets.extend(loadouts::grant_battle_exp(
                        ar,
                        tid,
                        150,
                        now,
                        Some(drop.pos),
                        false,
                    ));
                }
                412 => {
                    if ar.a(tid).hp >= ar.a(tid).max_hp {
                        continue;
                    }
                    let heal = ar.a(tid).max_hp * dl(".1");
                    packets.extend(ar.restore_hp(tid, heal, now));
                }
                413 => {
                    packets.extend(ar.buff(tid, 30101, now, None, Some(-1), None, false));
                    if ar.has_buff(tid, 30101, now) {
                        ar.am(tid).map_shield_hits = 3;
                    }
                }
                414 => {
                    for b in [30102, 30108, 30109] {
                        packets.extend(ar.buff(tid, b, now, None, Some(-1), None, false));
                    }
                }
                417 => packets.extend(ar.buff(tid, 30105, now, None, Some(10000), None, false)),
                418 => packets.extend(ar.buff(tid, 30106, now, None, Some(30000), None, false)),
                105 | 106 => {
                    for b in [203, 204] {
                        packets.extend(ar.remove_buff(tid, b, now, false));
                    }
                    ar.am(tid).ext.map_ammo = Some((drop.template, 15));
                    packets.extend(ar.buff(
                        tid,
                        if drop.template == 105 { 203 } else { 204 },
                        now,
                        None,
                        Some(-1),
                        None,
                        false,
                    ));
                }
                _ => continue,
            }
            packets.push(removed(drop.id));
            collected = true;
            break;
        }
        if !collected {
            remaining.push(drop);
        }
    }
    *drops = remaining;
    packets
}

/// Exact port of `map_objects.py::enhance_shot(actor, flight, now)`.
pub fn enhance_shot(ar: &mut Arena, id: u32, flight: &super::arena::Flight, now: i64) -> Packets {
    let Some((ammo_tpl, remaining)) = ar.a(id).ext.map_ammo else {
        return vec![];
    };
    if remaining <= 0 || !ar.a(id).alive() || ar.a(id).info.npc() {
        return vec![];
    }
    if !flight.basic
        || flight.proc_
        || flight.reflected
        || flight.target.is_some()
        || !flight.hits.is_empty()
    {
        return vec![];
    }
    let tank_id = ar.a(id).info.tank_id;
    let base_bullet = super::data::table_row("TankBaseTemplate_table.xml", &[("nTankId", tank_id)])
        .map(|r| r.i("nBullet"))
        .unwrap_or(0);
    if flight.template != base_bullet || flight.template == 386100 {
        return vec![];
    }
    let buff_templates: Vec<i64> = ar.a(id).buff_started.keys().copied().collect();
    for tpl in buff_templates {
        if tpl == 203 || tpl == 204 || !ar.has_buff(id, tpl, now) {
            continue;
        }
        if let Some(row) = super::data::table_row("BuffTemplate_table.xml", &[("nBuffId", tpl)]) {
            if matches!(row.i("nEffectType"), 24 | 25 | 52) {
                return vec![];
            }
        }
    }
    if ar.a(id).ext.map_ammo_shot == Some(flight.attack_key) {
        return vec![];
    }
    ar.am(id).ext.map_ammo_shot = Some(flight.attack_key);
    let next_rem = remaining - 1;
    ar.am(id).ext.map_ammo = Some((ammo_tpl, next_rem));
    let gen = ar.a(id).generation;
    let mut packets = Vec::new();
    for i in [1i64, 2] {
        let mut extra = flight.clone();
        extra.id = ar.new_id(2);
        extra.hits.clear();
        extra.source_generation = gen;
        if ammo_tpl == 105 {
            let angle = (flight.end.1 - flight.start.1).atan2(flight.end.0 - flight.start.0)
                + (if i == 1 { -15.0f64 } else { 15.0 }).to_radians();
            let length = dist(flight.start, flight.end);
            extra.end = (
                pyround(flight.start.0 + length * angle.cos()) as f64,
                pyround(flight.start.1 + length * angle.sin()) as f64,
            );
            packets.extend(launch_extra(ar, id, extra, now));
        } else {
            ar.q(id, now + i * 100, Kind::MapAmmoShot(Box::new(extra)));
        }
    }
    if next_rem == 0 {
        ar.am(id).ext.map_ammo = None;
        packets.extend(ar.remove_buff(id, if ammo_tpl == 105 { 203 } else { 204 }, now, false));
    }
    packets
}

/// Exact port of `map_objects.py::launch_extra(actor, flight, now)`.
pub fn launch_extra(
    ar: &mut Arena,
    id: u32,
    mut flight: super::arena::Flight,
    now: i64,
) -> Packets {
    if !ar.a(id).alive() || ar.a(id).generation != flight.source_generation {
        return vec![];
    }
    let duration = flight.finish - flight.begin;
    let dir = (flight.end.0 - flight.start.0, flight.end.1 - flight.start.1);
    let start = ar.a(id).position_at(now);
    let end = (start.0 + dir.0, start.1 + dir.1);
    flight.start = start;
    flight.pos = start;
    flight.end = end;
    flight.begin = now;
    flight.previous = now;
    flight.finish = now + duration;
    let fire = W::default()
        .u32(flight.id)
        .u32(id)
        .i16(pyround(start.0) as i16)
        .i16(pyround(start.1) as i16)
        .i16(pyround(end.0) as i16)
        .i16(pyround(end.1) as i16)
        .i16(flight.speed as i16)
        .u32(flight.template as u32)
        .done();
    ar.q(id, now + duration.min(20), Kind::Flight(Box::new(flight)));
    vec![super::protocol::Scene {
        fires: vec![fire],
        ..Default::default()
    }
    .packet()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_templates_and_item_packet_layout() {
        assert!(is_ordinary_template(2005));
        assert!(is_ordinary_template(5030));
        assert!(!is_ordinary_template(100));
        let drop = MapDrop {
            id: (4 << 26) | 1,
            template: 412,
            pos: (100.0, 200.0),
        };
        let pkt = item_packet(1, &drop);
        assert_eq!(pkt.mid, 1556);
        assert_eq!(pkt.body.len(), 35);
    }
}
