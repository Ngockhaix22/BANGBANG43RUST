"""Re-apply the custom skin server code (Deku, Sasuke) + the S1100 large-bag fix to this Rust tree.

Why: src/sixcube.rs and src/tank_skins.rs get overwritten when files are synced from
D:/BANGBANG_RUST. Run this after any such sync. It is idempotent: every edit carries the
marker  [deku-skin-patch]  and is skipped when the marker is already in the file.

  1. src/sixcube.rs     encode_s1100_container_rows no longer drops rows past 300: big bags are
                        split into frames (first notifyType=1 reset, then notifyType=2 append).
                        Without it a player with >300 skins never receives the newest ones
                        (bought skin shows "Đổi 10 Vé SSS" instead of "Sử dụng").
  2. src/tank_skins.rs  custom SSS skin Deku Full Cowl (item 3005616) for Quan Vũ (10000056):
                        10-SSS-ticket exchange, equip only on Quan Vũ (shared custom_skin_tank
                        helper also used for Kurama 3004416 on Naruto).

Usage (from the project root):  python -I patches/apply_deku_patch.py
Then build when the tree compiles:  cargo test --lib s1100 deku ; cargo build --bin bangbang_server
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MARK = "[deku-skin-patch]"
changed = []


def patch(rel, steps):
    path = ROOT / rel
    text = path.read_text(encoding="utf-8")
    crlf = "\r\n" in text
    text = text.replace("\r\n", "\n")
    if MARK in text:
        print(f"{rel}: already patched, skipped")
        return
    for name, pattern, repl in steps:
        new, n = re.subn(pattern, repl, text, count=1, flags=re.S)
        if n != 1:
            sys.exit(f"{rel}: step '{name}' did not match; the file changed shape, patch by hand")
        text = new
    if crlf:
        text = text.replace("\n", "\r\n")
    path.write_text(text, encoding="utf-8", newline="")
    changed.append(rel)
    print(f"{rel}: patched ({len(steps)} edits)")


# ── 1. sixcube.rs ──────────────────────────────────────────────────────────────────────────
S1100_NEW = r'''/// Max rows per S1100 frame; a frame length is a u16, so large bags are split. [deku-skin-patch]
const S1100_ROWS_PER_FRAME: usize = 300;

fn s1100_frame(container_type: u32, rows: &[crate::db::BagItemRow], notify_type: u8) -> Vec<u8> {
    let mut w = BinWriter::new();
    w.u32(container_type).u16(rows.len() as u16);
    for it in rows {
        w.string(&it.uuid)
            .u32(it.template_id)
            .u32(it.life_time)
            .u32(it.ext_flag)
            .i32(it.count)
            .u8(it.level)
            .u8(it.upgrade_level)
            .i32(it.exp)
            .u8(it.rank)
            .i32(it.upgrade_cost)
            .i32(it.rank_cost)
            .u32(it.create_time)
            .i16(it.slot_no);
    }
    w.u8(notify_type);
    encode_sixcube_frame(S_CONTAINER, &w.finish()).unwrap()
}

/// S1100: Container populated with real `inventory` rows.
/// The first frame uses `notifyType = 1` (reset, required by `m8_meta_state.js`); a bag larger than
/// `S1100_ROWS_PER_FRAME` continues in extra frames with `notifyType = 2` (append), concatenated
/// into the same buffer. The client's `SixcubeStream` splits them. Previously rows past 300 were
/// dropped, so e.g. a 334th skin in container 6 never reached the garage.
pub fn encode_s1100_container_rows(container_type: u32, rows: &[crate::db::BagItemRow]) -> Vec<u8> {
    if rows.len() <= S1100_ROWS_PER_FRAME {
        return s1100_frame(container_type, rows, 1);
    }
    let mut out = Vec::new();
    for (i, chunk) in rows.chunks(S1100_ROWS_PER_FRAME).enumerate() {
        out.extend(s1100_frame(container_type, chunk, if i == 0 { 1 } else { 2 }));
    }
    out
}
'''

S1100_TEST = r'''mod tests {
    use super::*;

    #[test]
    fn s1100_large_bag_is_split_not_truncated() {
        // [deku-skin-patch]
        let row = |i: usize| crate::db::BagItemRow {
            uuid: format!("skin-exch-3005616-{:012}", i),
            template_id: 3000000 + i as u32,
            life_time: 0,
            ext_flag: 1,
            count: 1,
            level: 0,
            upgrade_level: 0,
            exp: 0,
            rank: 0,
            upgrade_cost: 0,
            rank_cost: 0,
            create_time: 1797830527,
            slot_no: i as i16,
        };
        let parse = |bytes: &[u8]| SixcubeParser::new().push(bytes).expect("parse");
        let small: Vec<_> = (0..12).map(row).collect();
        let f = parse(&encode_s1100_container_rows(6, &small));
        assert_eq!(f.len(), 1);
        assert_eq!(*f[0].payload.last().unwrap(), 1);
        let big: Vec<_> = (0..334).map(row).collect();
        let f = parse(&encode_s1100_container_rows(6, &big));
        assert_eq!(f.len(), 2);
        let count = |p: &[u8]| u16::from_le_bytes([p[4], p[5]]) as usize;
        assert!(f.iter().all(|fr| fr.msg_id == S_CONTAINER));
        assert_eq!(count(&f[0].payload), 300);
        assert_eq!(*f[0].payload.last().unwrap(), 1);
        assert_eq!(count(&f[1].payload), 34);
        assert_eq!(*f[1].payload.last().unwrap(), 2);
    }
'''

patch("src/sixcube.rs", [
    ("s1100 encoder",
     r"/// S1100: Container populated with real `inventory` rows[^\n]*\npub fn encode_s1100_container_rows\(.*?\n}\n",
     lambda m: S1100_NEW),
    ("s1100 test", r"mod tests \{\n    use super::\*;\n", lambda m: S1100_TEST),
])

# ── 2. tank_skins.rs ───────────────────────────────────────────────────────────────────────
DEKU_CONSTS = r'''pub const KURAMA_TANK_ID: i64 = 10000044;
/// Custom SSS skin: Deku Full Cowl on Quan Vũ (requires 10 SSS tickets). [deku-skin-patch]
pub const DEKU_SKIN_ITEM_ID: u64 = 3005616;
pub const DEKU_TANK_ID: i64 = 10000056;

/// Custom skins have no ItemTemplate row; each one fits a single tank.
fn custom_skin_tank(item: i64) -> Option<i64> {
    match item as u64 {
        KURAMA_SKIN_ITEM_ID => Some(KURAMA_TANK_ID),
        DEKU_SKIN_ITEM_ID => Some(DEKU_TANK_ID),
        _ => None,
    }
}
'''

DEKU_TEST = r'''    #[test]
    fn deku_is_quan_vu_only_and_requires_sss_ticket_exchange() {
        // [deku-skin-patch]
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_deku_sss_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("deku_tester", "secret123").expect("register");
        for (uuid, tid) in [("tank-quanvu-deku-test", 10000056i64), ("tank-naruto-deku-test", 10000044i64)] {
            db.with_conn_mut(|conn| {
                conn.execute(
                    "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, 98, ?2, ?3, ?4)",
                    rusqlite::params![
                        sess.profile_id as i64,
                        uuid,
                        tid,
                        json!({"uuid": uuid, "tank_id": tid, "level": 5, "cont_type": 0, "external_id": 0}).to_string()
                    ],
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
            })
            .expect("seed tank");
        }
        let tanks = db.load_garage_tanks(sess.profile_id).unwrap();
        let quanvu = tanks.iter().find(|t| t.tank_id == 10000056).expect("quan vu").uuid.clone();
        let naruto = tanks.iter().find(|t| t.tank_id == 10000044).expect("naruto").uuid.clone();

        assert!(exchange_skin_with_ticket(&db, sess.profile_id, DEKU_SKIN_ITEM_ID).is_err());
        db.with_conn_mut(|conn| {
            crate::py_storage::add_item_to_container(conn, sess.profile_id, 2, SKIN_TICKET_SSS_ID, 10)
        })
        .expect("grant sss tickets");
        let ex = exchange_skin_with_ticket(&db, sess.profile_id, DEKU_SKIN_ITEM_ID).expect("exchange");
        assert_eq!(ex["success"], json!(true));
        assert_eq!(ex["skinName"], json!("Deku Full Cowl"));

        let skin_uuid = db
            .load_bag_container(sess.profile_id, 6)
            .into_iter()
            .find(|it| it.template_id == DEKU_SKIN_ITEM_ID as u32)
            .expect("deku item in container 6")
            .uuid;
        assert!(equip_skin_c207(&db, sess.profile_id, &naruto, &skin_uuid, 0, false).is_err());
        let eq = equip_skin_c207(&db, sess.profile_id, &quanvu, &skin_uuid, 0, false).expect("equip");
        assert_eq!(eq.external_id, DEKU_SKIN_ITEM_ID as u32);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn kurama_is_naruto_only_and_requires_sss_ticket_exchange() {'''

patch("src/tank_skins.rs", [
    ("deku consts", r"pub const KURAMA_TANK_ID: i64 = 10000044;\n", lambda m: DEKU_CONSTS),
    ("exchange branch",
     r"(\n(\s*))if skin_item_id == KURAMA_SKIN_ITEM_ID \{",
     lambda m: f"{m.group(1)}if skin_item_id == DEKU_SKIN_ITEM_ID {{"
               f"{m.group(1)}    (29, 5, DEKU_TANK_ID, DEKU_SKIN_ITEM_ID as i64, \"Deku Full Cowl\".to_string())"
               f"{m.group(1)}}} else if skin_item_id == KURAMA_SKIN_ITEM_ID {{"),
    ("equip by external",
     r"if tpl_id == KURAMA_SKIN_ITEM_ID as i64\s*&& tank_id == KURAMA_TANK_ID\s*&& ext == KURAMA_SKIN_ITEM_ID as u32\s*\{",
     lambda m: "if custom_skin_tank(tpl_id) == Some(tank_id) && ext == tpl_id as u32 {"),
    ("equip by uuid",
     r"if tpl_id == KURAMA_SKIN_ITEM_ID as i64 \{(\s*)if tank_id != KURAMA_TANK_ID \{(.*?)\}(\s*)return Ok\(KURAMA_SKIN_ITEM_ID as u32\);",
     lambda m: f"if let Some(owner) = custom_skin_tank(tpl_id) {{{m.group(1)}if tank_id != owner {{{m.group(2)}}}"
               f"{m.group(3)}return Ok(tpl_id as u32);"),
    ("deku test",
     r"    #\[test\]\n    fn kurama_is_naruto_only_and_requires_sss_ticket_exchange\(\) \{",
     lambda m: DEKU_TEST),
])


# ── 3. tank_skins.rs: custom SSS skin Sasuke · Chidori Sharingan (3009316) on Sasuke (10000093) ──
SASUKE_MARK = "[sasuke-skin-patch]"
SASUKE_TEST = r"""    #[test]
    fn sasuke_skin_is_sasuke_only_and_requires_sss_ticket_exchange() {
        // [sasuke-skin-patch]
        assert_eq!(custom_skin_tank(SASUKE_SSS_ITEM_ID as i64), Some(SASUKE_TANK_ID));
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_sasuke_sss_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = DbStore::open(&tmp).expect("open db");
        let sess = db.register("sasuke_tester", "secret123").expect("register");
        for (uuid, tid) in [("tank-sasuke-skin-test", 10000093i64), ("tank-naruto-sasuke-test", 10000044i64)] {
            db.with_conn_mut(|conn| {
                conn.execute(
                    "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, 97, ?2, ?3, ?4)",
                    rusqlite::params![
                        sess.profile_id as i64,
                        uuid,
                        tid,
                        json!({"uuid": uuid, "tank_id": tid, "level": 5, "cont_type": 0, "external_id": 0}).to_string()
                    ],
                )
                .map(|_| ())
                .map_err(|e| e.to_string())
            })
            .expect("seed tank");
        }
        let tanks = db.load_garage_tanks(sess.profile_id).unwrap();
        let sasuke = tanks.iter().find(|t| t.tank_id == 10000093).expect("sasuke").uuid.clone();
        let naruto = tanks.iter().find(|t| t.tank_id == 10000044).expect("naruto").uuid.clone();

        assert!(exchange_skin_with_ticket(&db, sess.profile_id, SASUKE_SSS_ITEM_ID).is_err());
        db.with_conn_mut(|conn| {
            crate::py_storage::add_item_to_container(conn, sess.profile_id, 2, SKIN_TICKET_SSS_ID, 10)
        })
        .expect("grant sss tickets");
        let ex = exchange_skin_with_ticket(&db, sess.profile_id, SASUKE_SSS_ITEM_ID).expect("exchange");
        assert_eq!(ex["success"], json!(true));
        assert_eq!(ex["skinName"], json!("Chidori Sharingan"));

        let skin_uuid = db
            .load_bag_container(sess.profile_id, 6)
            .into_iter()
            .find(|it| it.template_id == SASUKE_SSS_ITEM_ID as u32)
            .expect("sasuke item in container 6")
            .uuid;
        assert!(equip_skin_c207(&db, sess.profile_id, &naruto, &skin_uuid, 0, false).is_err());
        let eq = equip_skin_c207(&db, sess.profile_id, &sasuke, &skin_uuid, 0, false).expect("equip");
        assert_eq!(eq.external_id, SASUKE_SSS_ITEM_ID as u32);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn kurama_is_naruto_only_and_requires_sss_ticket_exchange() {"""


def patch_sasuke():
    rel = "src/tank_skins.rs"
    path = ROOT / rel
    text = path.read_text(encoding="utf-8")
    crlf = "\r\n" in text
    text = text.replace("\r\n", "\n")
    if SASUKE_MARK in text:
        print(f"{rel}: sasuke already patched, skipped")
        return
    steps = []
    if "SASUKE_SSS_ITEM_ID" in text:          # already ported by hand: tag it and add the test
        steps.append(("sasuke mark", r"pub const SASUKE_SSS_ITEM_ID: u64 = 3009316;",
                      lambda m: "/// Custom SSS skin: Sasuke · Chidori Sharingan (10 SSS tickets). " + SASUKE_MARK
                                + "\npub const SASUKE_SSS_ITEM_ID: u64 = 3009316;"))
    else:                                      # wiped by a sync: add everything back
        steps += [
            ("sasuke consts", r"pub const DEKU_TANK_ID: i64 = 10000056;\n",
             lambda m: m.group(0) + "/// Custom SSS skin: Sasuke · Chidori Sharingan (10 SSS tickets). " + SASUKE_MARK
                       + "\npub const SASUKE_SSS_ITEM_ID: u64 = 3009316;\nconst SASUKE_TANK_ID: i64 = 10000093;\n"),
            ("sasuke owner", r"        DEKU_SKIN_ITEM_ID => Some\(DEKU_TANK_ID\),\n",
             lambda m: m.group(0) + "        SASUKE_SSS_ITEM_ID => Some(SASUKE_TANK_ID),\n"),
            ("sasuke exchange", r"(\n(\s*))if skin_item_id == DEKU_SKIN_ITEM_ID \{",
             lambda m: f"{m.group(1)}if skin_item_id == SASUKE_SSS_ITEM_ID {{"
                       f"{m.group(1)}    (29, 5, SASUKE_TANK_ID, SASUKE_SSS_ITEM_ID as i64, \"Chidori Sharingan\".to_string())"
                       f"{m.group(1)}}} else if skin_item_id == DEKU_SKIN_ITEM_ID {{"),
        ]
    steps.append(("sasuke test", r"    #\[test\]\n    fn kurama_is_naruto_only_and_requires_sss_ticket_exchange\(\) \{",
                  lambda m: SASUKE_TEST))
    for name, pattern, repl in steps:
        new, n = re.subn(pattern, repl, text, count=1, flags=re.S)
        if n != 1:
            sys.exit(f"{rel}: step '{name}' did not match; patch by hand")
        text = new
    if crlf:
        text = text.replace("\n", "\r\n")
    path.write_text(text, encoding="utf-8", newline="")
    changed.append(rel + " (sasuke)")
    print(f"{rel}: sasuke patched ({len(steps)} edits)")


patch_sasuke()

print("changed:", changed or "nothing")
