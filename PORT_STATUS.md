# Tình trạng port Rust so với bản gốc `D:\BANGBANG`

> **Quy ước:** làm xong phần port nào thì cập nhật file này ngay (mục "Bàn giao" + bảng tiến độ),
> để session mới đọc là làm tiếp được.

Bản gốc: ~80.000 dòng Python (`D:\BANGBANG\server`, 285 file). **Không bao giờ sửa `D:\BANGBANG`**:
chỉ đọc; dữ liệu cần thì copy sang `fixtures/bangbang_ref/`. Khi chạy Python gốc để đối chiếu: dùng bản sao
DB (`BB_DATABASE=...`) và `sys.dont_write_bytecode = True` / `python -I` để không sinh `__pycache__`.

---

## BÀN GIAO — đọc trước khi làm tiếp (cập nhật 14/12/2026)

### Chạy & kiểm tra
```
cargo test                                     # toàn bộ test (≈60)
cargo run --release --bin bangbang_server      # server 1 tiến trình: http://127.0.0.1:8080/ (gateway 9001)
tools/diff/run_diff.sh 10000001 10000001       # đối chiếu engine Python ↔ Rust (2 tank, map 101)
tools/diff/run_diff.sh 10000056 10000001 script2.json  # kịch bản 2: xoay vòng mọi chiêu lên mục tiêu 2 trong 40s
tools/diff/run_bot_diff.sh 4 10000001 180000 3 # đối chiếu bot AI: map, tank (hoặc t1,t2,t3,t4), thời lượng ms, seed
```
(Trong Git Bash nên đặt `TMPDIR` về thư mục tạm của Windows; script chỉ đọc `D:\BANGBANG`.)
- Tài khoản thử: `1` / `1` (DB `data/bangbang_test.sqlite3`, dùng chung schema với bản gốc).
- Binary cũ `bangbang-rust-backend` + `local_preview_proxy` (2 tiến trình) vẫn còn nhưng thiếu online/kick/hàng chờ.
- `tools/gen_sidecar_rows.py`: sinh lại `fixtures/bangbang_ref/data/sidecar_template_rows.json` bằng chính
  `merge_rows` của các tank phụ (Bát Giới, Long Thương, Giao Long, Xích Lôi, Madara, Hắc Bạch). Đường dẫn trong
  script đang ghi cứng, sửa trước khi chạy.

### Engine chiến đấu mới `src/engine/` (port 1:1 `battle_runtime.py`)
Đang **chạy song song** engine cũ `src/battle.rs` (chưa nối vào server thật — xem "Việc tiếp theo").

| File | Port từ | Trạng thái |
|---|---|---|
| `num.rs` | `combat_math.py` (Decimal HALF_UP, quantize 0.001, damage_amount, apply_damage, heal) | ✅ |
| `data.rs` | `combat_data.py` (bảng template từ SQLite + dòng tank phụ, `tank_stats`, `buff_meta`) | ✅ |
| `geometry.rs` | `combat_geometry.py` + `battle_map.py` (đi bộ lưới 24px, landing, unstuck, map 101) | ✅ (chưa có cache C++/`remove_objects`) |
| `protocol.rs` | `combat_protocol.py` + `battle_participants.py` (S1564 scene, props, for_viewer) | ✅ |
| `arena.rs` (`start_pk`) | `BattleArena.__init__` phần PvP: `pk_rules.initialize`, intro 3s + khoá intro S1559, `_map_tick` (bonus 10400231..233 của `quicksand_map.apply_bonuses`), on_spawn, `_pk_tick` → `bot::tick` | ✅ (chưa có map_objects/air drop/mode) |
| `arena.rs` | `BattleArena` + `TankActions` (event heap, buff, speed, blocked/sealed, damage với toàn bộ danh sách giảm sát thương, commit_hp, shield, shoot, `_flight`, `_event`, respawn, handle C501/C503/C510) | ✅ lõi; thiếu: water/aquaman absorb, map_objects, world boss, guild cast/extra_shots, booster, `tank_balance` (đang = 1) |
| `pk.rs` | `pk_rules.py` (initialize, record_hp, death + assist/streak/multi/first blood, finish, settlement S1708, score_packets) | ✅ |
| `entry.rs` | `battle_entry.py` (TankInfo, S1550, `entry_packets` PK) + `pk_rules.static_packets` + `battle_persistence.resume_packets` (lõi) | ✅ **đối chiếu khớp byte** (harness bot, lúc mở màn và giữa trận); TODO trong `resume_packets`: drop, death-mode lock, Superman 1578, beam Iron Man bot, `ready`/channel kit, summon snapshot |
| `service.rs` | lõi `multiplayer_battle.py`: start, loaded (S1709), entry + rào chờ mọi người vào, input 501/503/510/514 (`_shared_input_dispatch`), nhịp 20 ms, `for_viewer` từng người, disconnect (giữ chỗ 120 s), leave (auto-winner), settlement S1708 + ghi kết quả | ✅ chạy thật trong client HTML5; TODO: checkpoint/khôi phục, ranked, đầu hàng, `skin_effects.present_packets`, Robo/map object/mode installers, build crystal/military/guild/booster từ DB |
| `loadouts.rs` | crystal/military/guild flat bonus, CDR, `battle_levels.cooldown` | ✅ một phần (`reward_death`/`grant` EXP trận phá nhà chưa có) |
| `melee.rs` | `melee_common.py` | ✅ |
| `pyrandom.rs` | `random.Random` của CPython (MT19937, randint/uniform/gauss/choice) — bit-exact | ✅ `Arena.rng` dùng nó |
| `heapq.rs` | `heapq` của CPython (cùng bố cục mảng → `Arena.pending` duyệt đúng thứ tự như Python) | ✅ |
| `bot/mod.rs` | `bot_ai.py` nhánh **legacy**: observe, observe_bullets, evade, walk, aim, perform, decide, `_native_combat`, tick | ✅ **đối chiếu khớp byte** (xem Bot AI) |
| `bot/navigation.rs` | `bot_ai.Navigation` (A* 24px, reachable, nearest, blockers/threats) | ✅ |
| `kits/mod.rs` | trait `Kit` = các hook mà lớp con `*_actions.py` override; `kit_for(tank_id)` | ✅ |
| `kits/ironman.rs` | `ironman_actions.py` | ✅ **đối chiếu 167/167 gói khớp byte** |
| `kits/generic.rs` | fallback cho tank chưa port (đạn cơ bản + chiêu bắn đạn theo template) | tạm |

**Cách port 1 tank** (mỗi tank ~150–600 dòng Python):
1. Đọc `D:\BANGBANG\server\<tên>_actions.py`. Map: `_cooldown`→`Kit::cooldown`, `cast`→`cast`, `_event`→`event`
   (dữ liệu sự kiện là JSON; đối tượng cast được tham chiếu bằng `serial` lưu trong state), `_flight`→`flight`
   (trả `None` để dùng base), `blocked`→`blocked_extra`, `_speed`→`speed_override`, các `on_*` cùng tên.
2. State riêng của tank: struct trong file kit, tạo ở `new_state`, truy cập `ar.a(id).st::<State>()`.
3. Đăng ký ở `kits::kit_for` + `ported_tanks()`.
4. Thêm kịch bản vào `tools/diff/script.json` nếu cần, chạy `tools/diff/run_diff.sh <tank> <tank>` → phải
   `identical`. Nếu lệch: in gói đầu tiên khác (cmp.py) rồi sửa.
5. Ghi vào bảng tiến độ tank bên dưới.

Quy ước bắt buộc khi port: làm tròn = `geometry::pyround` (half-even như Python), Decimal dùng `num::dl("...")`,
thứ tự duyệt actor/buff giữ theo `IndexMap` (thứ tự chèn như dict Python), mọi `self._new_id()` phải gọi đúng thứ
tự vì id nằm trong gói tin.

### Bot AI — legacy xong (14/12/2026)
- Đối chiếu `tools/diff/run_bot_diff.sh` (người chơi đứng yên + 1 bot đồng minh + 2 bot địch, tất cả Iron Man;
  Python dùng `rng=random.Random(seed)` và tắt `map_objects`):
  map 4 seed 7 60s → **1230/1230 gói khớp**; map 4 seed 3 180s → **3864/3864**; map 34 → khớp.
  Map 17/21/36 lệch vì cơ chế riêng của map chưa port (linh vật fastfood, sét, bò) — không phải lỗi bot.
- Chưa có (đánh dấu TODO trong `bot/mod.rs`):
  - chính sách riêng từng tank `bot_ai01..20` (`support_choices`, `choices`, `desired_range`, `LAST_STAND`,
    `adjust_goal`, `recast`...): hiện chỉ có nhánh mặc định trong `_native_combat` (Gundam 10000019, Iron Man,
    Quan Vũ 10000056, Captain 10000031, Tiên Cá 10000065); khi port tank nào thì port luôn policy của nó;
  - `bot_obstacles.note_blockage` (cần map_objects), `seek_repair` hộp sửa, `decide_robo` (Robo/NPC),
    mục tiêu chế độ (`death_mode`, `base_mode`, `occupy_rules`, `escort_mode`, `cow_objectives`,
    `lightning_map`, `totem_objectives`, `maya_map`, `map_portals`), `bot_guild_ai`, map 170/40;
  - chính sách `elite_v1` (`bot_elite.py` + `bot_teamwork.py` + `bot_engagement.py` + `bot_execution.py`),
    chỉ dùng khi `battle.bot_ai == 'elite_v1'`; mặc định là legacy.
- Hook kit cho bot: `Kit::bot_channel` (đang channel → ngắm tiếp, Iron Man đã có), `Kit::e_second_until` (Quan Vũ).

### Việc tiếp theo (theo thứ tự)
1. ~~Bot AI legacy~~ ✅ (còn `bot_ai01..20` theo từng tank).
2. ~~Nối engine mới vào server~~ ✅ (14/12/2026): phòng PvP mặc định chạy `engine::service`
   (`ws_adapter::start_engine_match`); `BB_OLD_ENGINE=1` (hoặc `ServerConfig.old_engine`) quay về engine cũ.
   Log input: `BB_ENGINE_DEBUG=1`. Còn thiếu của phần này: xem dòng `service.rs` ở bảng trên; đặc biệt
   **loadout người chơi** (crystal/military/guild/booster, cấp tank thật) chưa nạp vào `Info` khi vào trận.
3. Chính sách bot riêng từng tank `bot_ai01..20` (2.711 dòng) — bot các tank ngoài 5 tank gốc mới chỉ bắn thường.
4. `map_objects.py` (súng/hộp sửa/air drop, vật cản phá được) — cần cho mọi map PK.
5. Các chế độ chơi (base/occupy/escort/cow/totem/death/lightning/maya/portals), Robo/NPC (`robo_actions`, `decide_robo`).
6. Admin center (`admin_center.py` 3.148 dòng; đăng nhập PBKDF2 `admin_center_auth`, Rust đang chỉ `admin123`).
7. Đầu hàng (`multiplayer_battle.surrender_*`), ranked (`ranked_matches`).
8. Kit tank: **Claude đã dừng port tank theo yêu cầu người dùng (14/12/2026)**; Antigravity tiếp tục (xem PARALLEL_PORT.md).

### Tiến độ tank (99 kit)
Chỉ số gốc (`combat_data.tank_stats`, TankUp + TankStrengthen): **484/484 tổ hợp tank×cấp×cường hoá hợp lệ khớp**
(test `dump_tank_stats`, ignored). Python báo lỗi khi thiếu dòng; Rust trả map rỗng.

Mỗi tank đối chiếu bằng `run_diff.sh <tank> 10000001` (script.json + script2.json) và `run_bot_diff.sh 4 <tank>`.

| Tank | Kit gốc | Rust | Đối chiếu |
|---|---|---|---|
| 10000001 Iron Man | `ironman_actions.py` | `kits/ironman.rs` | ✅ script 167, script2 474, bot 3864 |
| 10000019 Gundam | `gundam_actions.py` | `kits/gundam.rs` | ✅ script2 549, bot 5 phút 3152 |
| 10000056 Quan Vũ | `quanvu_actions.py` | `kits/quanvu.rs` | ✅ script2 330, bot 4490 + đội trộn |
| 10000031 Captain | `captain_actions.py` | `kits/captain.rs` | ✅ script2 441, bot 10080 |
| 10000065 Tiên Cá | `mermaid_actions.py` | `kits/mermaid.rs` | ✅ script2 412, bot đội trộn 5989 |
| 10000032 Teddy | `teddy_actions.py` | `kits/teddy.rs` (+ `lob` dùng chung) | ✅ script2 332/445 |
| 10000045 Sponge | `sponge_actions.py` | `kits/sponge.rs` | ✅ script2 142/428 |
| 10000042 Songoku | `songoku_actions.py` | `kits/songoku.rs` | ✅ script2 228/579 |
| 10000076 Kaneki | `kaneki_actions.py` | `kits/kaneki.rs` | ✅ script2 513/368 |
| 10000034 Hulk | `hulk_actions.py` | `kits/hulk.rs` | ✅ script2 260/433 |
| 10000088 Gilgamesh | `gilgamesh_actions.py` | `kits/gilgamesh.rs` | ✅ script2 730/445 |
| 10000087 Erlang | `erlang_actions.py` | `kits/erlang.rs` | ✅ script2 329/457 |
| 10000097 Magneto | `magneto_actions.py` | `kits/magneto.rs` | ✅ script2 491/444 |
| 10000106 Elsa | `elsa_actions.py` | `kits/elsa.rs` | ✅ script2 393/1165 |
| 10000037 Hồ Lô | `hulu_actions.py` | `kits/hulu.rs` (+`HuluTurret`, helper triệu hồi) | ✅ script2 760/463, script4 7 trụ |
| 10000113 Time Goddess | `timegoddess_actions.py` | `kits/timegoddess.rs` (+`TimeGuardian`) | ✅ script2 396/434, script4 7 Thủ Hộ |
| 10000053 Superman, 10000029 Chopper | (Antigravity) | `kits/superman.rs`, `kits/chopper.rs` | ✅ xem `port/LOG_ANTIGRAVITY.md` |
| 10000071 Joker, 10000110 Aquaman, 10000064 Ichigo | `joker/aquaman/ichigo_actions.py` | `kits/joker.rs` (+JokerClone), `aquaman.rs`, `ichigo.rs` | ✅ script2/3/4/5 |
| còn lại | `*_actions.py` | `kits/generic.rs` (tạm) | xem `port/LOG_ANTIGRAVITY.md` cho phần Antigravity | `*_actions.py` | `kits/generic.rs` (tạm) | — |

(“script2 a/b”: a = tank đó là người chơi đánh Iron Man, b = tank đó làm mục tiêu.)

**Thứ tự gợi ý tiếp theo** (file nhỏ trước): superman 156, erlang 161, chopper 164, magneto 164, wukong 164,
transformer 165, luffy 166, swordgod 167, apocalypse 170, athena 170, optimus 176, giong 180, elsa 181, thachsanh 183,
angel 184, darkknight 185, edwina 187, lubu 191, timegoddess 192, natsu 195, pikachu 195, … (xem `wc -l *_actions.py`).
Đăng ký kit: chỉ cần dòng `//! kit: <tank_id> <Type>` ở đầu file (build.rs tự quét). Phân công: `PARALLEL_PORT.md`.

**Chính sách bot riêng từng tank** (`bot_ai01..20`, 2.711 dòng) chưa port: bot của các tank trên hiện chỉ bắn thường,
nên `run_bot_diff.sh` với các tank đó sẽ lệch khi bot Python dùng chiêu (ví dụ Kaneki dùng R ở ~8.7s). Khi port
policy của tank nào thì chạy lại bot diff với tank đó.

Hook mới: `Kit::slots()` (khoá `self.cooldowns` ban đầu, ví dụ Teddy/Sponge/Songoku chỉ 0,1,2),
`Kit::attr_bonus_adjust` (kit override `attr_bonus`), `Kit::strip_defenses_extra`, `Flight::blank`, `Flight::context_key`,
`bot::team_visible`.
Ghi chú khi port: hook `Kit::pre_update` = phần chạy trước `super().update`, `Kit::update` = phần sau;
`Arena::launch` = `_launch` (dash dùng `Actor.dash_id`); flight không có `attack_key` (dash) dùng (owner, order) của sự kiện;
set Python `{a, b}` → `captain::py_pair_set`.

---|---|---|---|
| 10000001 Iron Man | `ironman_actions.py` | `kits/ironman.rs` | ✅ 167/167 |
| còn lại (98) | `*_actions.py` | `kits/generic.rs` (tạm) | — |

---

## Lịch sử các đợt sửa

### Đợt 1 (13/12/2026) — phòng, bot, luật trận
| Lỗi | Sửa |
|---|---|
| Chọn chế độ/map nhưng phòng luôn "Tranh Đoạt Tinh Khoáng" | `src/bot_setup.rs` (port `bot_setup.py`), `room_map_config` + `MODE_MAPS` (`lobby.rs`), `apply_saved_bot_setup` |
| Phòng không có `mode` | Thêm `mode`, gửi đúng S1700/S1724/S60007 |
| Bot đứng yên/kẹt tường (engine cũ) | `src/nav.rs` A* |
| PK 1 mạng = 100 điểm | Luật `pk_rules.death` (engine cũ) |
| Trận không kết thúc / không có S1708 | Đồng hồ + settlement (engine cũ) |
| Gói điểm sai loại; NPC +200 điểm | Theo `score_packets` |
| "Về" sau trận bị treo | C613 ExitBattleEnd |
| Phòng bị xoá khi người chơi còn ngồi | `touch_player` mỗi gói tin |

### Đợt 2 (13/12/2026) — dữ liệu người chơi, tiến trình, bảo mật
| Lỗi | Sửa |
|---|---|
| Tiền/túi đồ đọc sai chỗ (luôn mặc định/rỗng) | `src/py_storage.rs` (`cosmetic_shop_profile`, `inventory` settings) |
| S1016 thiếu EXP/VIP/thể lực… | `src/login_frames.rs` (khung `lobby_frames` + vá như `_template_batch`) |
| Tài khoản mới không gara/túi | `src/characters.rs` (`for_username` + `apply_starter_config`) |
| Giáng Sinh/phần thưởng sau trận | `src/match_rewards.rs` + `record_match_completion` (port `_settle`) |
| Nhiệm vụ/thành tích/huân chương/vòng quay | `src/progression.rs` |
| VIP | `src/vip.rs` |
| Túi move/sort, đổi nguyên liệu | `src/inventory_actions.rs` |
| `/api/match/record` tự chế (farm bạc) | Đã bỏ |
| API không tồn tại trả success | 404 |
| **C51/C54 cho mạo danh** | `src/runtime.rs` phiên native |
| Bảo trì/giới hạn online/hàng chờ | `src/player_ops.rs` (`fvn_maintenance`, `fvn_online_limit`, FIFO, kick, presence) |
| HTTP & gateway tách tiến trình | binary `bangbang_server` |
| 2 kỹ năng cùng tick bị mất (engine cũ) | hàng đợi kỹ năng |

### Đợt 3 (13–14/12/2026) — engine chiến đấu mới
Xem bảng engine ở mục Bàn giao.

### Đợt 4 (14/12/2026) — bot AI legacy
`engine/heapq.rs`, `Arena.rng = PyRandom`, `Arena::start_pk`, bonus map, thứ tự respawn (bonus trước on_spawn),
`engine/bot/{mod,navigation}.rs`, `tools/diff/{diff_bot.py,run_bot_diff.sh}`, test `diff_bot_pk` (ignored).

### Đợt 5 (14/12/2026) — chỉ số + kit tank
Đối chiếu chỉ số 99 tank; kit Gundam, Quan Vũ, Captain, Tiên Cá; `pk.match_uuid` không tự sinh nữa (giống bản gốc:
lấy từ state, mặc định `local-pk-<scene>`); harness map 101 dùng `random.Random(1)`; `tools/diff/script2.json`; thêm Teddy, Sponge, Songoku, Kaneki,
Hulk, Gilgamesh (11/99 kit khớp byte).

### Đợt 7 (14/12/2026) — phần Claude của port song song
Erlang, Magneto, Elsa, Hồ Lô, Time Goddess, Joker, Aquaman, Ichigo; hạ tầng triệu hồi; `ActorExt`; hook `resource`, `after_remove_buff`;
`script3.json`/`script4.json`. Antigravity: Superman, Chopper. Tổng **18/99** tank (19 file kit).

### Đợt 6 (14/12/2026) — chuẩn bị port song song
`build.rs` tự đăng ký kit từ header `//! kit: <id> <Type>` (bỏ sửa tay `kits/mod.rs`); `PARALLEL_PORT.md`,
`AGENTS.md`, `port/{REQUESTS,LOG_ANTIGRAVITY,LOG_CLAUDE}.md`, `tools/parallel/{setup_ag,sync_from_main,publish_kit}.ps1`.

## Còn thiếu khác
- HTTP admin: `auth/password`, `balance/*`, `broadcast/*`, `giftcodes/*`, `guild/*`, `mail/*`, `music/*`,
  `rank/update`, `shop/*`, `starter/*`, `system/save`, `user/*`, `users/bulk-*`, `theme-admin/*`, `/admin/buff`,
  `/admin/themes` (online/kick/limit/maintenance đã xong).
- Người chơi: `/api/battle/surrender/*`, `/api/ranked/teams` (stub), `/api/pve/sweep*` (bản Rust tự chế; bản gốc ở
  `progression_extras.pve_sweep`), `/api/bots/get|save` ✅.
- Admin đăng nhập `admin123` mặc định — bản gốc lưu PBKDF2 ở `admin_center_auth`.

### Đợt 8 (14/12/2026) — nối engine mới vào server
`engine/entry.rs` (`entry_packets`, `static_packets`, `resume_packets`), `engine/service.rs` (phòng chung),
`BattleHandle.engine_tx`, `ServerMessage::{EngineFrames, EngineSettled}`, `ws_adapter` chuyển 501/503/510/514/552/605/
509/613 cho engine, `ServerConfig.old_engine`. Test `html5_protocol_tests` viết lại theo luồng gốc (rào chờ, S1586 trước,
khoá 3 s mở màn). Kiểm bằng client thật: map 4, vào trận, bắn, đi được.

### Đợt 9 (14/12/2026) — gộp lần 1 với Antigravity + chia việc bản 2
Bản AG là bộ cha của bản chính (75 file mới, 21 file mới hơn, không file nào của bản chính mới hơn) → gộp qua cổng
`tools/parallel/merge_from_ag.sh` (sao lưu `D:\BANGBANG_RUST_backup_premerge_20261214`). Kiểm loadout người chơi của AG:
834/834 tổ hợp khớp Python sau khi sửa khoá `stth_level`; bot loadout 91/97 (lệch 10000116–121, giao AG). Sửa lỗi lõi
S1552 hồi sinh bot (mp = `stats['iMp']`). Chia việc mới: `PARALLEL_PORT.md` bản 2 (AG: kit + bot policy + hệ thống
người chơi; Claude: cổng gộp, đối chiếu byte cho map objects/chế độ/bot elite/PvE, lõi).

### Đợt 10 (14/12/2026) — chỉ dùng tank đã port, dừng thêm tank
`kits::is_ported`: garage S1150 ẩn tank chưa port (không xoá dữ liệu), `C_SELECT_TANK` từ chối, xe chủ lực chưa port →
tank đã port đầu tiên của người chơi (`resolve_player_visual`), bot (`starter_garage_tanks`) và shop chỉ dùng tank đã
port. 39 tank đang mở: xem header `//! kit:` trong `src/engine/kits/`. Lỗi tồn đọng: PARALLEL_PORT.md mục 2 (L1–L9).

### Đợt 11 (14/12/2026) — L1 map objects (đang làm)
- Chế độ + vật thể map chuyển vào arena (`ar.modes: modes::ModeRuntime`): cài trong `Arena::start_pk` theo thứ tự
  `BattleArena.__init__` (robo/mascot trước `initialize`, base trước intro, rồi occupy, totem, escort, cow,
  `map_objects.install`, portals, lightning, air drop (không có map 1 — sửa), maya, quicksand, death); tick trong
  `Ev::MapTick` mỗi 50 ms theo thứ tự `_map_tick` (trước đây `service.rs` chạy mỗi 20 ms ngoài heap → lệch).
  Còn ở `service.rs`: `death.check_round/check_transition` (TODO L2: gốc chạy sau mỗi lô sự kiện trong `tick`).
- Bot: nối `bot_obstacles` (`note_blockage` ở 2 chỗ trong `walk`, `selected` + lọc barrier trong `decide`), sửa
  `obstacles.rs` (thứ tự `DIRECTIONS`, thiếu phép thử `_without`/`walk_end`); `firing_position` (base_mode);
  nhánh goal vật cản/công trình, hộ tống, giữ cờ; nhánh bắn vật cản trong `_native_combat` (+ Thạch Sanh Space).
- `map_objects`: cờ `info.ordinary_obstacle`, `drop_item` khi vỡ, `rebuild_geometry` giữ cache dẫn đường như gốc
  (`Navigation::clear_caches` / `remove_obstacles` cho map 14/19/70).
- Kết quả `run_bot_diff.sh 4 …` (map objects BẬT): 219 → **651 gói khớp**; còn lệch hướng đi bot ở 15,65 s.

### Đợt 12 (14/12/2026) — L1 gần xong, bàn giao toàn bộ cho Antigravity
`seek_repair` port đầy đủ (hộp sửa thật); bot diff map 4 bật map objects: **1923/1923 gói khớp suốt 60 s**, chỉ còn lệch
ở gói vào-lại-trận (drop + flags sai vị trí). Harness thêm `BB_BOT_DEBUG` (dump não bot hai bên). Theo yêu cầu người
dùng, Claude ngừng sửa code; toàn bộ L1–L9 giao Antigravity (`PARALLEL_PORT.md` bản 4).

### Đợt 13 (20/12/2026) — Ping vọt ~500ms / PvP giật + lỗi Chọn Tank XH
- **Ping:** bảng xếp hạng (`crankquery`/`ccharrankquery`) mỗi lần ~0,3s giữ khoá DB chung trên 2 worker tokio → mọi trận khựng. AG sửa: cache BXH 30s (SWR, kết nối SQLite chỉ đọc riêng), cache skin/visual theo trận trong `EngineFrames`, `spawn_blocking` cho API HTTP, bỏ poll `/crankstatus.php` trong trận; CL làm nhẹ `ranked_result.js`. Live sau deploy: dồn 24 request BXH → ping 72–75ms (max 102ms, trước 639ms). Ping nền ~69ms là mạng qua Cloudflare.
- **Chọn Tank XH:** `launch_battle_for_room` dựng trận sau `take_prebattle` nên `build_room_context` bỏ qua tank vừa chọn → dùng `build_room_context_ex(force_picked=true)`. Đã kiểm tay + test `ranked_party_*`.
- VPS: xoá drop-in `profile.conf`/`workers.conf` (biến Python thừa), sao lưu ở `/root/bangbang_dropin_backup_20261220_121724`.
