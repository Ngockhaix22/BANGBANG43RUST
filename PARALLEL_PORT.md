# PORT SONG SONG: Claude + Antigravity (bản 2 — 14/12/2026)

Mục tiêu chung: `D:\BANGBANG_RUST` khớp **từng byte** với server Python `D:\BANGBANG` (chỉ đọc).
Trạng thái tổng: `PORT_STATUS.md`. Bản 1 (chỉ AG làm kit) đã lỗi thời: AG làm được nhiều mảng, nên chia lại
theo thế mạnh: **Antigravity làm rộng (port nhanh nhiều hệ thống), Claude làm sâu (lõi, đối chiếu byte, gộp)**.

## 1. Luồng code — một bản chính, một cổng gộp

| | Claude | Antigravity |
|---|---|---|
| Thư mục | `D:\BANGBANG_RUST` (**bản chính**, nguồn sự thật) | `D:\BANGBANG_RUST_AG` (bản làm việc) |
| Đưa code vào bản chính | tự sửa trực tiếp | ghi `READY_TO_MERGE` vào `port/REQUESTS.md`; Claude chạy cổng gộp |
| Kéo code mới | — | `tools\parallel\sync_from_main.ps1` sau mỗi lần Claude gộp (không mất file mới hơn của AG) |

**Cổng gộp** (`tools/parallel/merge_from_ag.sh [--apply]`, Claude chạy): chụp bản AG → build + `cargo test` với
**DB sạch của bản chính** → `run_diff.sh` (script, script5), script5 cho *mọi* kit, `run_bot_diff.sh` → chỉ khi tất cả
`identical` mới sao lưu bản chính (`D:\BANGBANG_RUST_backup_<giờ>`) và chép code. Không bao giờ chép `data/`
(DB của AG trôi theo lúc chơi thử: ví tiền chạm trần 2 tỷ… làm test sai), cũng không chép các file `.md`/`port/`.
Lần gộp 1: 14/12/2026 — toàn bộ việc AG đến lúc đó (kit, skin, ranked, guild, map objects, chế độ, bot V3, PvE,
admin, loadout…) đã vào bản chính; 39/39 kit khớp script5, 101+9 test qua.

Quy tắc chung:
- Không ai sửa `D:\BANGBANG`. Chạy Python gốc chỉ qua `tools/diff/*` (DB copy, `python -I`).
- Không tự chế luật/endpoint. Mỗi chức năng ghi rõ port từ file/dòng Python nào; chỗ chưa port ghi `TODO(...)`.
- "Xong" = có đối chiếu với Python (byte-diff, hoặc so số liệu như loadout) — "cargo test qua" chưa đủ.
- Chơi thử trên server thật thì dùng **bản copy DB**, đừng dùng `data/bangbang_test.sqlite3`.

## 2. Chia việc — bản 3 (14/12/2026): KHÔNG thêm tank, tập trung sửa lỗi tồn đọng

**Người dùng: chưa thêm tank mới.** Game chỉ dùng 39 tank đã có kit (`kits::is_ported`): garage S1150 ẩn tank chưa
port (dữ liệu người chơi giữ nguyên), chọn xe từ chối, xe chủ lực chưa port → tự dùng tank đã port đầu tiên của người
chơi, bot chỉ lấy tank đã port, shop không bán tank chưa port. Muốn mở tank nào: người dùng chỉ định tên → viết kit
đó (header `//! kit:` là tank tự hiện lại). **Không ai port tank khi chưa được yêu cầu.**

**Cập nhật 14/12/2026 (bản 4): người dùng giao TOÀN BỘ việc sửa lỗi cho Antigravity. Claude không sửa code nữa**
(chỉ giao việc / kiểm khi được hỏi). Antigravity vẫn làm trong `D:\BANGBANG_RUST_AG`; vì không còn người chạy cổng gộp,
Antigravity tự chạy `tools/parallel/merge_from_ag.sh` (chỉ `--apply` khi toàn bộ test + diff `identical`).
Trước khi làm: `sync_from_main.ps1` để lấy các sửa mới nhất của Claude (L1 dở dang, xem dưới).

**Lộ trình chi tiết L0–L9 (việc, thứ tự, ai làm, cách kiểm): `ROADMAP_L4_L9.md`.**

Danh sách lỗi tồn đọng — tất cả của **Antigravity**, làm theo thứ tự:

| # | Việc | Chi tiết / cách kiểm |
|---|---|---|
| L1 | Map objects khớp byte | ✅ XONG (Claude kiểm 14/12: map 4 60 s/180 s, map 19, 17 identical) |
| L2 | Các chế độ khớp byte | ⚠️ CHƯA XONG: seed 7/30 s identical cả 14 map, nhưng seed 11/60 s lệch map 70, 30, 1 — chi tiết + lệnh tái hiện trong `port/REQUESTS.md` (mục KIỂM TRA L1–L3). Sửa xong mới làm L4; kiểm bằng nhiều seed (3, 5, 11, 13) và 120 s. |
| L3 | Vào lại trận | ✅ XONG (theo log AG; resume giữa trận identical trong harness) |
| L4 | Bot dùng chiêu cho 34/39 tank đã port | Sau L2. Port phần `bot_ai01..20` của các tank đã có kit (choices, desired_range, basic_range, structure_choices, can_recover, steer…), kể cả các chỗ `TODO(L4)` trong `bot/mod.rs`. Kiểm: `run_bot_diff.sh 4 <tank>,<tank>,…`. |
| L5 | Bảng bot theo rank tự chế | Thay bằng nhánh `ranked_full` gốc (`bot_loadouts.apply`). |
| L6 | Gacha/quà trao tank chưa port; shop client liệt kê tank chưa port | Theo bản gốc nếu có quy định, nếu không thì chặn/ẩn như `kits::is_ported`. |
| L7 | Bot elite/teamwork, PvE, world boss, ranked settle, guild combat chưa đối chiếu byte | Viết harness tương tự `diff_bot.py` cho từng hệ thống, sửa lệch. |
| L8 | Khôi phục trận khi server khởi động lại | Port `battle_persistence` (dump/restore arena) + `multiplayer_battle._recover`. |
| L9 | Test HUD còn chạy engine cũ | Viết lại `test_e2e_preview_proxy…` cho engine mới rồi bỏ `battle.rs` cũ. |

Quy tắc không đổi: **không port tank mới** khi người dùng chưa chỉ định tên; không sửa `D:\BANGBANG`; không sửa
harness cho khớp; chơi thử dùng bản copy DB; mỗi việc xong ghi `port/LOG_ANTIGRAVITY.md`.

## 3. Quy trình một kit (Antigravity)

Như bản 1: viết `src/engine/kits/<tên>.rs` với header `//! kit: <id> <Type>`, `cargo build`, rồi trong Git Bash
(`export TMPDIR=/d/BANGBANG_RUST_AG/.diff_tmp`): `run_diff.sh <tank> 10000001 script2.json`, `run_diff.sh 10000001 <tank> script2.json`,
`run_diff.sh <tank> 10000001 script5.json` (hai bên cùng đánh) — kit có triệu hồi/đặt vật thêm `script3.json`/`script4.json`.
Kit chỉ đụng file của nó thì vẫn có thể `publish_kit.ps1 <tên>`; còn lại gom vào READY_TO_MERGE.

## 4. Cách port 1 kit (tóm tắt từ 11 kit đã khớp byte)

Kit mẫu: đơn giản `gundam.rs`; chiêu chờ + sự kiện `hulk.rs`/`mermaid.rs`; flight tuỳ biến `captain.rs`/`teddy.rs`;
`limit_hit` + `piercing_step` `kaneki.rs`; dấu ấn + RNG `gilgamesh.rs`; đổi `attr_bonus` `songoku.rs`/`hulk.rs`;
sạc chiêu `quanvu.rs`.

| Python | Rust |
|---|---|
| `class XActions(TankActions)` + `__init__` state | `pub struct X;` + `struct State` riêng, `new_state`, truy cập `ar.a(id).st::<State>()` / `ar.am(id).st_mut::<State>()` |
| `_cooldown(slot, changed=False)` | `Kit::cooldown` (dùng `props(...)`; 1579 chỉ khi `changed && id==1`) |
| `cast(slot,start,dest,target,now)` | `Kit::cast` (trả `Packets`; điều kiện kiểm tra **đúng thứ tự** gốc) |
| `_event(now,kind,data)` + `_queue(t,'kind',...)` | `Kit::event` + `ar.qc(id, t, "kind", json!{..})` |
| cast dict so sánh bằng `is` | lưu `serial` trong state, gửi `{"cast": serial}` trong JSON, so serial |
| Decimal trong data sự kiện | `.to_string()` rồi `num::ds(...)` khi đọc (chính xác tuyệt đối) |
| `_flight(flight,now)` | `Kit::flight` trả `None` để dùng base, `Some(p)` khi tự xử lý |
| `update(now)`: phần trước `super().update` / phần sau | `Kit::pre_update` / `Kit::update` |
| `blocked`, `_speed`, `attr_bonus`, `cooldowns.pop(10)` | `blocked_extra`, `speed_override`, `attr_bonus_adjust`, `slots()` |
| `remove_buff` override (`existed` + `super()` + phần thêm) | `Kit::after_remove_buff`; trong đó `ar.remove_buff_base` = `super().remove_buff` |
| `def _resource(...)` | **bắt buộc** `Kit::resource` (Time Goddess gọi cho đồng minh) |
| `self._buff(t,now,target,duration=,stacks=,refresh=)` | `ar.b(id,t,now,Some(target))` hoặc `ar.buff(id,t,now,owner,dur,stacks,refresh)` |
| `self.damage(raw,now,target=,school=,...)` → `(packets, lost)` | `ar.damage(id, raw, now, Dmg{..})` → `(Packets, bool)` |
| `self.shoot(...)` | `ar.shoot(id, tpl, start, dest, now, raw, Shot{..})` |
| `round(x)` | `geometry::pyround` (half-even như Python) |
| `D('1.5')` | `num::dl("1.5")` |
| `for t in list(self.arena.actors.values())` | `for t in ar.ids()` (+ `ar.has(t)` nếu có thể bị xoá) |
| `self._new_id(k)` | `ar.new_id(k)`: **thứ tự gọi phải giữ nguyên** (id nằm trong gói tin) |
| `self.arena.rng.*` | `ar.rng.random()/uniform/gauss/choice/randint`: số lần gọi và thứ tự phải giữ nguyên |
| set Python `{a, b}` | `captain::py_pair_set(a, b)` |

Chưa có hook hoặc API Rust tương ứng thì **không tự thêm vào lõi**: ghi REQUEST (mục 5).

## 5. Giao tiếp: `port/REQUESTS.md`
Mỗi yêu cầu là một dòng, không sửa dòng của người khác (chỉ thêm trạng thái ở cuối):
```
- [AG] 2026-12-15 10:20 | darkknight | cần hook Kit::on_heal(ar,id,amount,now) gọi trong Arena::restore_hp | OPEN
- [CL] ... | DONE (arena.rs restore_hp gọi k.on_heal) 
```
Claude đọc file này mỗi khi xong một việc. Khi Claude đổi API lõi mà kit hiện có đang dùng, Claude phải tự sửa luôn các
kit đó trong bản chính. Antigravity sync lại trước khi sửa tiếp.

## 6. Log
- `port/LOG_ANTIGRAVITY.md`: chỉ Antigravity ghi, mỗi kit 1 dòng: ngày | module | tank | 3 kết quả diff | ghi chú.
- `port/LOG_CLAUDE.md`: chỉ Claude ghi.
- `PORT_STATUS.md`: chỉ Claude ghi, gộp từ hai log trên.
