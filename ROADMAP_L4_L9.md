# Lộ trình hoàn tất port: L4 → L9 (cập nhật 15/12/2026)

Mục tiêu: `D:\BANGBANG_RUST` khớp **từng byte** với server Python `D:\BANGBANG` (chỉ đọc) trên 39 tank đã mở.
Không thêm tank mới khi người dùng chưa chỉ định tên. Chi tiết quy tắc, cổng gộp: `PARALLEL_PORT.md`.

## Ai làm gì

| Vai | Ai | Việc |
|---|---|---|
| Viết code + tự kiểm | **Antigravity** (trong `D:\BANGBANG_RUST_AG`) | Toàn bộ L0–L9 dưới đây, đúng thứ tự |
| Gộp vào bản chính | **Antigravity** | `tools/parallel/merge_from_ag.sh --apply` (chỉ khi test + diff đều `identical`) |
| Kiểm thử chơi thật | **Người dùng** | Chơi thử sau mỗi mốc (cách chạy: build release, chạy với bản copy DB) |
| Rà soát độc lập | **Claude** — chỉ khi người dùng yêu cầu | Chạy lại diff với seed khác, đọc code đối chiếu Python, ghi lỗi vào `port/REQUESTS.md` |

**"Xong" của mọi mục** = có đối chiếu với Python và đều `identical` với **ít nhất 4 seed (3, 5, 11, 13) và trận 120 s**,
không chỉ seed 7. Ghi kết quả vào `port/LOG_ANTIGRAVITY.md`, cập nhật bảng ở `PARALLEL_PORT.md` mục 2.

## Thứ tự và lý do

```
L0 dọn nợ ─► L2 chốt ─► L4 bot dùng chiêu ─► L5 bot rank ─► L6 nguồn tank ─► L9 bỏ engine cũ ─► L8 khôi phục trận ─► L7 đối chiếu hệ thống lớn
```
L4–L6 ảnh hưởng trực tiếp tới trận người chơi thấy hằng ngày; L9 dọn dẹp để L8/L7 làm trên một engine duy nhất;
L7 lớn nhất (≈10.000 dòng Python) nên để cuối, tách nhỏ.

---

## L0 — Dọn nợ trước khi làm tiếp (bắt buộc, nhỏ)
- Gộp các sửa đang nằm riêng ở bản AG (L2 seed 11 cho map 70/30/1, 5 map 14/18/20/40/50, các bản vá live-test 14–15/12).
- Sửa test đang lỗi `match_rewards::ranked_award_is_idempotent_and_pk_grants_nothing` (sau khi bỏ mục Bạc trùng ở UI):
  đối chiếu `ranked_matches`/`match_rewards` gốc — nếu gốc **có** thưởng Bạc thì sửa code, nếu không thì sửa test,
  không xoá test.
- **Kiểm:** `merge_from_ag.sh` (không `--apply`) báo OK.

## L2 — Chốt các chế độ (gần xong)
- 19+ map chế độ (1, 7, 9, 10, 12, 14, 17, 18, 20, 21, 30, 34, 35, 36, 37, 40, 50, 70, 169, 170) với seed 3, 5, 11, 13 × 60 s
  và 120 s.
- **Kiểm:** `tools/diff/run_bot_diff.sh <map> 10000001,10000056,10000019,10000031 <ms> <seed>` → `identical` toàn bộ.

## L4 — Bot biết dùng chiêu cho 34 tank đã port
Hiện bot của các tank này chỉ bắn thường; 5 tank Iron Man, Gundam, Quan Vũ, Captain, Tiên Cá đã có nhánh riêng sẵn.
Port **chỉ phần của tank đã mở** trong các module `bot_ai01..20.py` (mỗi module 100–210 dòng):

| Module | Tank đã port cần làm | Module | Tank đã port cần làm |
|---|---|---|---|
| bot_ai01 | Chopper, Teddy, Thạch Sanh | bot_ai09 | Dark Knight, Joker |
| bot_ai02 | Hồ Lô, Athena | bot_ai10 | Kaneki |
| bot_ai03 | Thor, Gióng, Pikachu | bot_ai11 | Songoku, Optimus, Ichigo |
| bot_ai04 | Hulk, Wukong, Luffy, Edwina | bot_ai12 | Angel, Hades |
| bot_ai05 | Lữ Bố, Kiếm Thần | bot_ai13 | Transformer, Superman, Natsu |
| bot_ai06 | Sponge, Fox, Elsa | bot_ai15 | Apocalypse, Erlang |
| bot_ai07 | Gilgamesh | bot_ai16 | Time Goddess |
| bot_ai08 | Aquaman | bot_ai20 | Magneto, Time Goddess |

Mỗi module gồm (tuỳ module): `choices`, `support_choices`, `desired_range`, `basic_range`, `structure_choices`,
`can_recover`, `steer`, `hold_*`, `observation`, `LAST_STAND`, `adjust_goal`, `recast`. Nối vào đúng chỗ gọi trong
`bot_ai.py` (`decide`, `_native_combat`, `support`, `observe`) và xoá 3 chỗ `TODO(L4)` trong `src/engine/bot/mod.rs`.
Phần của tank chưa mở: để `TODO` ghi rõ, không port.
- **Kiểm:** với mỗi module, `run_bot_diff.sh 4 <tankA>,<tankB>,<tankC>,<tankD>` (đội trộn các tank của module đó)
  + 1 map chế độ (12 hoặc 7) → `identical` 4 seed.

## L5 — Bot trong trận rank đúng luật gốc
- Bỏ bảng tự chế "bot theo trình độ rank" (ngưỡng 1100–1900) trong `ws_adapter::start_engine_match`.
- Port `bot_loadouts.apply`: bot đủ đồ (guild + crystal + quân hàm) khi `setup.ranked` và `section(bot.elo)['type'] >= 3`
  (elo của **chính bot**, từ `ranked_matches._rank_fields` / `bot_rating`); không đổi cấp tank, không đổi AI.
- Sửa luôn fallback build: tank không có mẫu → build của 10000032 (Teddy) như `builds.get(10000032)`.
- **Kiểm:** so `Info` + chỉ số cuối của bot với Python cho mọi tank đã mở ở 3 mức elo (Đồng/Vàng/Kim Cương); trận rank
  thật trong client: bot hạng thấp không có đồ, hạng Vàng+ có.

## L6 — Không nguồn nào đưa ra tank chưa mở
Các file Rust có chỗ trao tank: `gacha.rs`, `mail.rs`, `admin_center.rs`, `characters.rs` (seed tài khoản mới),
`preview_proxy.rs` (giftcode/sự kiện), `db.rs` (shop đã chặn), `ws_adapter.rs`.
- Với mỗi nguồn: xem bản gốc làm gì (bản gốc không có khái niệm "tank chưa mở" → quy tắc là **của bản Rust**:
  không trao tank chưa mở; gacha thì quay lại/đổi phần thưởng theo cách người dùng chọn — hỏi người dùng trước).
- Client vẫn liệt kê tank chưa mở trong shop (danh sách tĩnh ở client): lọc ở API trả danh mục nếu có, không sửa
  `D:\BANGBANG`.
- **Kiểm:** quay gacha / nhận thư / dùng giftcode có tank chưa mở → không xuất hiện trong garage; test tự động cho từng nguồn.

## L9 — Bỏ engine cũ
- Viết lại `tests/html5_protocol_tests.rs::test_e2e_preview_proxy_8080_to_rust_9001` cho engine mới (hiện đặt
  `old_engine = true` và kiểm chỉ số tự chế của engine cũ): kiểm HUD bằng số liệu khớp Python (HP/MP/khiên/cooldown).
- Xoá `src/battle.rs` (2.045 dòng), cờ `old_engine`/`BB_OLD_ENGINE`, nhánh cũ trong `ws_adapter.rs`, `gateway.rs`,
  `sixcube.rs`, `tests/simulation_tests.rs`.
- **Kiểm:** `cargo test` toàn bộ qua; client thật vào trận PK + 1 chế độ bình thường.

## L8 — Khôi phục trận khi server khởi động lại
Port `battle_persistence.py` (477 dòng: `dump_arena` / `restore_arena`) và phần lưu của `multiplayer_battle.py`
(`_persist`, `_persist_many`, `_checkpoint_writer_loop` mỗi 8 s, `_recover` khi khởi động, bảng `multiplayer_matches`).
Mọi state của kit/mode phải lưu được (serial cast, flight, buff, sự kiện chờ, RNG).
- **Kiểm:** harness mới: chạy trận T giây → dump → restore → chạy tiếp; gói tin phải `identical` với trận chạy liền
  (và với Python `restore_arena`). Thử thật: tắt server giữa trận, bật lại, người chơi vào lại đúng chỗ.

## L7 — Đối chiếu byte các hệ thống lớn (tách 4 phần, làm lần lượt)
| Phần | Python gốc | Ghi chú / lỗi đã biết |
|---|---|---|
| L7a PvE (phó bản) | 32 file `pve_*.py`, ≈6.100 dòng | Đã biết: animation di chuyển quái (`pve/movement.rs`, `pve/npc.rs`), nút bấm/công tắc từng màn (`pve/chapters.rs`). Viết harness PvE (phòng đơn, phe 1), từng chương. |
| L7b Bot elite / teamwork | `bot_elite.py` 1.113, `bot_teamwork.py` 1.125, `bot_engagement.py`, `bot_execution.py`, `bot_policy.py`, `bot_guild_ai.py` | Chỉ chạy khi `bot_ai == 'elite_v1'`; harness: `diff_bot.py` thêm `battle.bot_ai_camps`. |
| L7c World boss | `world_boss_mode.py` 441, `world_boss_store.py`, `world_boss_data.py` | Map 40002. |
| L7d Rank settle + guild combat | `ranked_matches.py` 753, `guild_combat.py` 265, `battle_levels.py` | So kết quả trận (ELO, thưởng, S1708) với Python trên cùng DB copy. |
- **Kiểm:** mỗi phần một harness như `tools/diff/diff_bot.py`; `identical` 4 seed.

---

## Mốc báo cáo cho người dùng
| Mốc | Sau khi xong | Người dùng thử |
|---|---|---|
| M1 | L0 + L2 | Chơi mọi chế độ, đổi map |
| M2 | L4 + L5 | Bot dùng chiêu, trận rank với bot |
| M3 | L6 + L9 | Gacha/quà/shop; server chỉ còn engine mới |
| M4 | L8 | Tắt/bật server giữa trận |
| M5 | L7a–d | Phó bản, world boss, kết quả rank |
