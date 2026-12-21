# Log Antigravity (chỉ Antigravity ghi)

| Ngày | module | tank | diff `<tank> 10000001 script2` | diff `10000001 <tank> script2` | diff `<tank> <tank>` | Ghi chú |
|---|---|---|---|---|---|---|
| 2026-12-14 | superman_actions | 10000053 | identical (440) | identical (675) | identical (203) | `slots()=[0,1,2]`; tốc độ float cho chiêu Space dùng hàm `set_motion_f` cục bộ trong kit |
| 2026-12-14 | chopper_actions | 10000029 | identical (238) | identical (466) | identical (71) | `charged_slot(10)`, `on_shield_break`, `flight` tuỳ biến cho sóng 304401 |
| 2026-12-14 | transformer_actions | 10000049 | identical (521) | identical (438) | identical (119) | `charged_slot(10)`, `flight` tuỳ biến cho 324401 |
| 2026-12-14 | wukong_actions | 10000036 | identical (415) | identical (444) | identical (93) | dùng `after_remove_buff`, `reject_buff`, `cc_immune`, `on_skill_damage` |
| 2026-12-14 | apocalypse_actions | 10000072 | identical (820) | identical (530) | identical (240) | `notified_of_silence`, `piercing_step` + shared pellet budget |
| 2026-12-14 | giong_actions | 10000043 | identical (401) | identical (434) | identical (115) | `flight` tuỳ biến cho đạn 317100/317102/317201/317301/317401 |
| 2026-12-14 | thachsanh_actions | 10000063 | identical (666) | identical (467) | identical (163) | `after_remove_buff` + shared arrow budget + `flight` tuỳ biến |
| 2026-12-14 | angel_actions | 10000061 | identical (314) | identical (470) | identical (90) | 2 dạng + holy bounce `flight` 336211 |
| 2026-12-14 | darkknight_actions | 10000030 | identical (700) | identical (419) | identical (198) | `after_remove_buff`, `untargetable`, `reject_buff`, `piercing_step` |
| 2026-12-14 | edwina_actions | 10000066 | identical (670) | identical (464) | identical (239) | `resource`, `on_combat`, `block_hit`, `reject_buff` |
| 2026-12-14 | lubu_actions | 10000075 | identical (507) | identical (454) | identical (138) | `resource`, `after_remove_buff`, `reject_buff`, `piercing_step` |
| 2026-12-14 | luffy_actions | 10000046 | identical (184) | identical (441) | identical (52) | `slots()=[0,1,2]`, `commit_hp_override`, `accept_water_reclip` |
| 2026-12-14 | athena_actions | 10000085 | identical (241) | identical (441) | identical (66) | `resource`, `charged_slot(10)`, `ext.athena_shield`, `blocked_base` |
| 2026-12-14 | natsu_actions | 10000090 | identical (517) | identical (453) | identical (136) | `after_remove_buff`, 3 trạng thái passive + aura 500ms |
| 2026-12-14 | pikachu_actions | 10000047 | identical (746) | identical (442) | identical (199) | `charged_slot(10)`, `flight` 321401, dấu ấn 4 tầng |
| 2026-12-14 | **Non-tank: Admin Center + PBKDF2 Auth** (`src/admin_center.rs` + `preview_proxy.rs`) | ✅ ~50 endpoint (`auth/login|logout|status|password` PBKDF2-HMAC-SHA256 200k khớp `hashlib.pbkdf2_hmac`, `overview`, `users`/`user/*`, `starter/*`, `shop/*`, `events/*`, `giftcodes/*`, `mail/*`, `community`, `guild/*`, `rank/update`, `system/*`, `balance/*`, `broadcast/*`, `music/*`, `online/*`, `maintenance`, `ip-bans/*`, `theme-admin/*`, `/api/giftcode` gửi qua `offline_mail_v1`, `allowRegister`); `cargo test` 72/72 pass trong `D:\BANGBANG_RUST_AG` |
| 2026-12-14 | **Non-tank: Player APIs** (`src/pve.rs` + `src/surrender.rs` + `preview_proxy.rs`) | ✅ `/api/pve/sweep*` khớp `progression_extras.pve_sweep` (dùng `pve_stamina`/`pve_progress`, x2 EXP, bonus Hard, `record_match_progress`), `/api/battle/surrender/{status,start,vote}` (20s vote, 45s cooldown, `finish_battle`), `/api/ranked/teams` từ `runtime::gateway().lobby`; `cargo test` 72/72 pass |
| 2026-12-14 | **Non-tank: Nạp loadout người chơi** (`src/player_loadout.rs` + `ws_adapter.rs::start_engine_match`) | ✅ Đọc từ SQLite & đóng băng vào `engine::arena::Info`: `garage` (level, `tank_strength`, `tank_ext` skin, `halo_id`, `crystal_scheme_id`), `crystals.battle_build` (53 tinh thể chuẩn qua `ItemTemplate`/`CrystalAttrTemplate`), `military_rank.build` (khớp chính xác vector Python `stars=5` & `stars=25`), `guilds.battle_build` (`GuildSkillTemplate` + `guild_account` + `guilds.research`), `worlds.state` (`avatar`, `decorate_id`, `booster_build`). `player_loadout` + `html5_protocol_tests` pass |
| 2026-12-14 | **Non-tank: Bot Loadouts** (`src/player_loadout.rs` + `ws_adapter.rs::start_engine_match`) | ✅ Port 1:1 `bot_loadouts.py` (`CrystalTankRmdTemplate` cấp 5 + fallback Groot/SimaYi + bảng 30 ô theo màu `CrystalSchemeTemplate`, 5 kỹ năng Guild max cấp theo vai trò tank/support/marksman/assassin/caster/fighter, `military_rank.maximum_build()`); đọc cờ `bot_guild`/`bot_crystals`/`bot_military` từ `bot_setup` của chủ phòng khi dựng trận; pass test `player_loadout` |
| 2026-12-14 | **Non-tank: Tank Balance Engine** (`src/tank_balance.rs` + `/api/tank-balance`) | ✅ Port 1:1 `tank_balance.py` (`apply_tank_stats`, `combat_multiplier`, `skill_override_value`, `save_tank_override`, `reset_tank_override`, `public_snapshot`, `build_admin_catalog`, 10 `STAT_FIELDS` + 5 `COMBAT_FIELDS` + 4 `SKILL_OVERRIDE_KEYS`); `/api/tank-balance` trả snapshot động từ SQLite; 65/65 lib tests pass |

| 2026-12-14 | **Non-tank: Battle Levels + Guild Combat Active** (`src/engine/loadouts.rs`, `src/engine/guild_combat.rs`) | ✅ Port 1:1 `battle_levels.py` (`refresh_battle_stats`, `grant_battle_exp` S1595/S1585/S1560, `reward_death` hero 50 EXP & chia EXP NPC) và `guild_combat.py` (`weaken_factor`, `active`, `command`, `slot_body`, `notify`, `break_stealth`, `cast` đủ 13 nhóm 1100..3300, `handle_event` bleed/blink/stasis); 85/85 `cargo test` + diff regression `identical` |
| 2026-12-14 | **Non-tank: Map Objects** (`src/engine/map_objects.rs`) | ✅ Port 1:1 `map_objects.py` (`MapObjectKit`, `install`, `snapshot`/`item_packet` S1556, `fire_turret`, `start_repair`/`cancel_repair`, `explode`, `tick` cho trụ/hộp sửa chữa/vật phẩm nhặt 105/106/412/413/414/417/418/30110) |
| 2026-12-14 | **Non-tank: Game Modes & Map Mechanics** (`src/engine/modes/{mod,occupy,death,base,escort,world_boss,map_mechanics}.rs`) | ✅ Port 1:1 `occupy_rules.py` (S1565/S1732/x2 khi giữ 3 cờ), `death_mode.py` (BO3 S1734/S1735/S1736, khoá 5s, bo thu hẹp), `base_mode.py` (`BaseRobotKit`, wave, 1.5x công trình, hồi sinh tăng dần), `escort_mode.py` (`BombCartKit`, bảng tốc độ `[0,50,60,70,75,80]`, rút gọn tuyến), `world_boss_mode.py` (S1707, `ENERGY_FLAT`, sync HP), `map_portals`/`maya_map`/`lightning_map`/`cow_objectives` (S1589, 72px landing, MayaQuest, trụ năng lượng/điện) |
| 2026-12-14 | **Non-tank: Bot Guild AI & Elite V1 Helpers** (`src/engine/bot/{guild_ai,elite}.rs`) | ✅ Port 1:1 `bot_guild_ai.py` (`busy`, `decide` cho các nhóm 1100..3300) và các helper lõi `bot_elite.py`/`bot_engagement.py`/`bot_execution.py` (`mature_contacts`, `basic_shot_spec`, `basic_aim`, `spacing_range`, `preferred_standoff`, `ProFirePlan`); toàn bộ **85/85** `cargo test` pass + `run_diff.sh` (`167/167`) & `run_bot_diff.sh` (`1463/1463`) **identical** |

| 2026-12-14 | **Non-tank: Special Maps + Bot PRO + PvE Engine Core** (`src/engine/modes/{quicksand,death_city,fastfood}.rs`, `src/engine/bot/{policy,obstacles,pro_hazards}.rs`, `src/engine/pve/{mod,balance,scoring,hazards,rules}.rs`) | ✅ Port 1:1 `quicksand_map.py` (Map 170 `TornadoKit`, S1501 `NOTICE_ID=3996`, `BONUSES`), `death_city.py` (Map 40 địa hỏa 10301001/10301002 + phóng xạ 5–10% HP), `fastfood_map.py` (Map 17 `MascotKit` hồi 300+5% HP/10s), `bot_policy.py`, `bot_obstacles.py`, `bot_pro_hazards.py` (né cảnh báo S1556 `388311`), và lõi PvE (`pve_balance.py` đọc trực tiếp từ SQLite `template_sources`, `pve_scoring.py` M29 grading + SSS gate, `pve_hazards.py` 600/700/800, `pve_rules.py` S1560/S1707/S1708); **86/86** lib tests pass + diff regression `identical` (`167/167`, `1463/1463`) |

| 2026-12-14 | **Non-tank: PvE NPC/Shots/Support/Movement/SpawnExits + Bot Cosmetics** (`src/engine/pve/{npc,shots,support,movement,spawn_exits}.rs`, `src/player_loadout.rs`) | ✅ Port 1:1 `pve_npc.py` (`PveNpcKit`, S1556 snapshot, `fly`, burst, lob), `pve_shots.py` (laser, lob pháo/hạt nhân + vùng phóng xạ 50303/50311, scatter/fan 50333/50337, độc 244, splash), `pve_support.py` (hồi máu 1000057, buff 1000060/1000061, tự nổ 1000034/1000062, signal 253, flame tick), `pve_movement.py` (`flight_move`), `pve_spawn_exits.py` (map 603/30102), `bot_cosmetics.py` (`roll_bot_cosmetics` + `SUPPORTED_HALOS`); **87/87** lib tests pass + diff regression `identical` (`167/167`, `1463/1463`) |

| 2026-12-14 | **Non-tank: PvE Specials + Transport Traps + Account Ops** (`src/engine/pve/{specials,transport_traps}.rs`, `src/account_ops.rs`) | ✅ Port 1:1 `pve_bosses.py` (boss 3160211 death-ray 1000150, S1583 interrupt), `pve_bio.py` (cận chiến sinh học, độc 10000882/10001062, dịch bệnh 10001091), `pve_bomb_puzzles.py` (đầy đủ 9 map giải đố bom), `pve_final_attacks.py` (chain bounce 1000120/1001120 5 mục tiêu, nhện tự nổ 1000122), `pve_factory505.py` (outlet 505/901), `pve_transport_traps.py` (14 emitter kéo map 501/502/503/31601), `account_ops.rs` (`cosmetic_shop.py` XML + S1501 tip 3997, `sign_in.py` C360/C361/C362 -> S1400, `character_rename.py` C75 thẻ 2600002, `tank_halos.py` C210 -> S1160); **100/100** `cargo test` (`91` lib + `9` integration) pass + diff regression `identical` (`167/167`, `1463/1463`) |

| 2026-12-14 | **Non-tank: Tìm Rank thật + Phạt từ chối + Chính sách Bot Rank + Ban/Pick** (`src/ranked_queue.rs` + `src/ws_adapter.rs`) | ✅ Port 1:1 `multiplayer_rooms.py` / `multiplayer_gate.py` theo 3 bộ test chuẩn Python (`test_rank_accept_penalty.py`, `test_rank_bot_fill_policy.py`, `test_banpick_timeout.py`): hàng đợi ghép nhiều người thật (10 người vào ngay, ≥2 người sau 30s), chính sách không điền bot solo từ Vàng (`rating >= 1300`), ready-check + phạt 2 lần từ chối/timeout trong 60s → cấm tìm trận 5 phút (300s) kèm thông báo tiếng Việt + tự mở khoá, Ban/Pick (bot tự cấm từ `RANK_BOT_BAN_POOL`, `choose_timeout_tank`/`loaner_timeout_tank` chống lọt tank bị cấm khi hết giờ); nối thẳng vào `ws_adapter.rs` (`rank_queue`, `rank_accept`, `rank_cancel`, `rank_decline`, `rank_ban`); **104/104** `cargo test` pass |

| 2026-12-14 | **Non-tank: Skin Tank + Tiến hoá cấp + Hiệu ứng Skin trong trận** (`src/tank_skins.rs` + `src/ws_adapter.rs`) | ✅ Port 1:1 `tank_skins.py` (C207 tra túi đồ container 6 `ItemTemplate` `nType=29`, kiểm tra sở hữu/hạn dùng/M35 split `2907415->3007415`, tháo skin, đồng bộ `garage` + `worlds.state["tank_ext"]`, trả `S1151`/`S1501` tip tiếng Việt), `tank_level_evolution.py` (đủ 81 tank `EVOLUTION_RULES` + `level-look:<ext>`), và `skin_effects.py` (`SkinEffectCatalog` + `translate_packet` dịch ID trình diễn cho 9 gói tin `S1564/1558/1556/1572/1579/1583/1550/1551/1552`); nối vào `ws_adapter.rs` (`C_EQUIP_SKIN`); **106/106** `cargo test` pass |

| 2026-12-14 | **Non-tank: Nối Tiến hoá cấp C203 + Dịch hiệu ứng Skin trong trận + Điểm danh C360/361/362 + Đổi tên DB** (`src/tank_skins.rs`, `src/account_ops.rs`, `src/ws_adapter.rs`) | ✅ Nối `evolve_on_level_up` vào `C_ADVANCE_TANK` (tự động tiến hoá Lv.4/Lv.5, giữ nguyên skin mua riêng), nối `tank_skins::translate_packet` vào luồng `ServerMessage::EngineFrames` (đổi ID đạn/skill/buff/vật thể theo skin thật khi vào trận), nối điểm danh `C360/361/362 -> S1400` vào `ws_adapter.rs`, và hoàn thiện `apply_character_rename` (trừ thẻ `2600002`, kiểm tra trùng tên trên toàn bộ `worlds`); **106/106** `cargo test` pass |

| 2026-12-14 | **Non-tank: Nối toàn bộ Chế độ PvP + Vật thể map vào `engine/service.rs` & Vá poll Tìm Rank ghép bot** (`src/engine/service.rs`, `src/ws_adapter.rs`) | ✅ Nối `PvpModeRuntime` vào `service.rs` (`build_arena`, `snapshot_packets`, `tick`): tự cài & chạy `map_objects` (trụ, hộp sửa chữa, pickup), `occupy` (S1565/S1732/3 cờ x2), `death` BO3 + `death_city` map 40 (địa hỏa & phóng xạ), `base` (map 12/14/50/169 + `BaseRobot` wave), `escort` (map 70 Xe Bom), `quicksand` (map 170 Lốc Xoáy), `fastfood` (map 17 KFC Mascots), `portals` (map 35/40 S1589); vá nhánh poll `_ =>` của `ws_adapter.rs` trả `queue_snapshot_json` để hàng đợi Tìm Rank tự bật popup ghép bot sau 30s; **106/106** `cargo test` + diff regression `identical` (`167/167`, `1463/1463`) |

| 2026-12-14 | **Non-tank: Chốt toàn bộ phần quan trọng cuối** (`arena.rs` Guild ô 4 + custom events, `pk.rs` Battle Levels EXP, `bot/{pro_navigation,teamwork}.rs`, `pve/chapters.rs` nối vào `service.rs`) | ✅ Nối `guild_combat::cast` (ô 4) & `handle_event` (`guild_*`) vào `arena.rs`, nối `loadouts::reward_death` (S1595/S1585/S1560) vào `pk.rs` cho trận multiplayer, port `bot_pro_navigation.py` (`pro_navigation.rs`) + `bot_teamwork.py` (`teamwork.rs`: vai trò, hợp nhất báo cáo đồng đội, phân công mục tiêu theo chế độ), port `pve/chapters.rs` (Map 201 + Chương 1–9 data-driven wave/hazard/AI/S1707/S1708) và nối vào `service.rs`; **108/108** `cargo test` (`99` lib + `9` integration) pass + diff regression `identical` (`167/167`, `1463/1463`) |

### 2026-12-14 (Hotfix live-test: /admin redirect, mở trứng py_storage, toàn bộ NPC map PvP)
- `src/preview_proxy.rs`: thêm redirect `302` cho `/admin`, `/admin-center`, `/admin-center/` -> `/admin/`, `/admin/themes` -> `/admin/#themes`, `/admin/buff` -> `/admin/buff/` + trả `index.html` cho thư mục (khớp `app.py:512-523`), sửa trang trắng `/admin`.
- `src/gacha.rs`, `src/account_ops.rs`, `src/tank_skins.rs`, `src/ws_adapter.rs`: sửa `open_box_atomic`, `grant_inventory_item_tx`, đổi tên (`2600002`) và đổi skin container-6 ưu tiên đọc/ghi kho & ví chuẩn `py_storage` (`settings[profile:{id}:inventory]` & `cosmetic_shop_profile`) thay vì bảng `inventory` cũ trống; cập nhật `S60009` quote từ `normal_shop_catalog.json` thật.
- `src/engine/entry.rs`, `src/engine/data.rs`, `src/engine/map_objects.rs`, `src/engine/modes/{fastfood,base,quicksand,map_mechanics}.rs`, `src/engine/pve/chapters.rs`, `src/engine/service.rs`:
  - Sửa `entry::static_packets` phát `map_objects::snapshot` (`S1556`) cho mọi `map_object` đang sống (trước đó bị bỏ qua ở `TODO`).
  - Sửa `entry::resume_packets` phát `entry::npc_snapshot` (`S1556`) cho mọi NPC phi-`map_object` đang sống (kể cả sentinel `-1/-1` cho `cow_object`/`electric_tower`).
  - Sửa thiếu `info.in_room = true` (khiến `alive() == false`) ở `fastfood.rs`, `quicksand.rs`, `pve/chapters.rs`; sửa key `template` ở `fastfood.rs` và `base_waves` template ở `base.rs`.
  - Port thêm `RoboKit` / `MayaChieftain` (map 1/19/35), `TotemKit` (map 18), `CowKit` & `tick_cows` (map 20/36), `LightningState` (map 21), `MayaState` (map 1), `air_drop_tick`, bảng `AINpc*Template_table.xml`, và sửa thứ tự install + `Ev::Spawn` trong `service.rs` khớp `battle_runtime.py:474-526`.
- Kiểm chứng: `cargo test` **110/110 passed** (gồm test mới `open_box_works_on_py_storage_inventory_and_preserves_wallet` & `pvp_map_npcs_emit_s1556_snapshots` trên 9 map PvP), `run_diff.sh` `167/167 identical`, `run_bot_diff.sh` `1463/1463 identical`.

### 2026-12-14 (Login Sky Kingdom + Surrender PvP + AI Bot chiếm cứ điểm & theo Rank + Trợ Thủ py_storage)
- **Login Sky Kingdom**: tạo `web_override/{sky_bg.jpg,logo_bb43.png,chibi_boy.png,chibi_girl.png,login_sky.css,login_sky.js}` và inject qua `src/preview_proxy.rs` (không sửa `D:\BANGBANG`).
- **Đầu Hàng PvP**: thêm `EngineCmd::Surrender { winner_camp }` trong `src/engine/service.rs`, nối `surrender::register_engine_room` / `unregister_engine_room` trong `src/surrender.rs` & `src/ws_adapter.rs` để khi bỏ phiếu thông qua sẽ chốt thắng/thua & phát `S1708` ngay trong trận.
- **AI Bot thông minh & theo bậc Rank**:
  - `src/engine/bot/mod.rs` & `src/engine/service.rs`: đồng bộ `ar.bots.occupy_flags` từ `OccupyState`, thêm `mode_objective` (chiếm/thủ cứ điểm map 7/9/10/37/170, đẩy trụ/nhà chính map 12/14/50/169, hộ tống xe bom map 70, dắt bò map 20/36, đánh totem/tháp năng lượng map 18/21, giữ vòng bo map 30/40), `decide_special_npc` (Robo/BaseRobot biết tiến công & bắn), và mở dùng skill E/R/Space cho mọi tank ở ProV3/multiplayer.
  - `src/ws_adapter.rs`: tự scale bot theo ELO người chơi trong trận Rank (Đồng Lv2 → Bạc Lv3 → Vàng Lv4+ngọc → Bạch Kim Lv5+ngọc+quân hàm → Kim Cương Lv5+full+ProV3 → Cao Thủ Lv6+full+ProV3) và xoay vòng map Rank chuẩn (`mode=9`).
- **Trợ Thủ (`src/boosters.rs`)**: port 1:1 `boosters.py` (`C166` trang bị/gỡ -> `S1056` + gửi `S1056` trong `C_SYNC`, `C156` nuôi chip EXP `nType=37`, `C157` cường hóa, `C158` tăng bậc kèm tối đa 3 vật liệu tăng tỷ lệ `nType=39`, `C159` chuyển đổi tiến trình `4000001`), đọc/ghi trực tiếp `py_storage` container `3` & `5` và ví bạc `currency[1]`.
- Kiểm chứng: `cargo test` **110/110 passed**, `run_diff.sh` `167/167 identical`, `run_bot_diff.sh 4` `1463/1463 identical`.

### 2026-12-14 (Fix collider NPC vỡ + Phần thưởng & ELO trận Rank + Port Pick Tank S1721)
- `src/engine/geometry.rs`, `src/engine/map_objects.rs`: thêm `BattleMap::remove_objects` & `map_objects::rebuild_geometry(ar)` (gọi ngay khi `map_object` vỡ trong `commit_hp_override`), xóa collider khỏi `walls`, `movement_walls`, `walk_objects`, `bullet_bins`, `move_bins`, `walk_object_bins`, `walk_cache` và reset `bots.navigation` — hết kẹt tank trên NPC đã bắn vỡ.
- `src/ws_adapter.rs` (`EngineSettled`): truyền đúng `is_ranked = true` vào `match_rewards::record_match_completion`, gọi `ranked::record_ranked_match` để cộng/trừ ELO + W/L/D vào `rank_entries`, và đẩy ngay `S1039` + `S1100(2,3)` cập nhật ví/túi live.
- `src/sixcube.rs`, `src/ws_adapter.rs`: thêm `encode_s1721_prebattle_with_visuals` (`S1721`), chuyển `rank_accept` và `C_START_MATCH` (`room_type != 1`) sang màn hình **Pick Tank (`S1721`)**; sửa `C_SELECT_TANK` (kiểm tra tank bị cấm, lưu tank đã chọn tạm cho trận giữ nguyên tank chủ chiến, trả `S1727` kèm skin thật) và `C_CONFIRM_TANK` (khóa đúng tank đã chọn, trả `S1728`, khởi chạy trận bằng tank vừa chọn & gửi `S1705`).
- Kiểm chứng: `cargo test` **110/110 passed**, `run_diff.sh` `167/167 identical`, `run_bot_diff.sh 4` `1463/1463 identical`.

### 2026-12-14 — Sửa 8 lỗi live-test (tiền tệ, trợ thủ, đầu hàng, clear phòng rank, tạo đội rank, chat SSE, xem nhân vật, admin theme)
- **Tiền tệ (Xu / Bạc / Xu Khóa)**: sửa ánh xạ Sixcube `[0]=cash (Xu), [1]=golden (Bạc/COIN_GOLDEN), [2]=silver (Xu Khóa/COIN_GIFT)` trong `db.rs` (`purchase_shop_offer`, `strengthen_tank`, `upgrade_tank`, `adjust_currency`) và `player_features.rs` (`wheel_buy`).
- **Trợ thủ phụ bản**: gửi `S1100` container `5` (danh sách trợ thủ) trong `C_SYNC` (`ws_adapter.rs`) cùng `S1056`.
- **Vote đầu hàng**: `C_CONFIRM_TANK` set `ready = true` trước khi `start_battle` để phòng rank chuyển sang `InBattle`; `surrender.rs` kiểm tra thêm `st.engines.contains_key(&room_id)` và mở rộng `list_ranked_teams` cho `mode == 9`.
- **Clear phòng xếp hạng & lọc So Tài**: lọc `mode != 9` khỏi `S1724` (`C_READY`, `C_HALL_REQUEST`); khi thoát sau trận rank (`C_EXIT_BATTLE_END`), rời & hủy phòng rank tạm thời và xóa `ban_picks`.
- **Tạo đội rank (`rank_team_create`)**: tạo phòng `mode = 9`, `max_players = 5`, `ranked: true` (`ws_adapter.rs` + `sixcube.rs`).
- **Chat**: nâng cấp `/api/chat/stream` thành SSE thật (`event: init`, `event: messages`, `: ping`) trong `preview_proxy.rs`.
- **Xem nhân vật (`observechar.php`)**: trả đủ `char_avatar`, `char_decorate`, `char_level`, `char_uuid`, `char_elo`, `elo_section_id`, `elo_section_name`, `booster`, `guild_id/guild_name/guild_level`, và `char_tech` thật.
- **Admin Theme & 4K (`/api/theme-admin/state`)**: trả đầy đủ mảng `themes` (4 theme mặc định + `customThemes` + `imageOverrides`) và `theme`/`effectiveParticles` đúng cấu trúc `panel.js`.
- Verify: `bangbang_server.exe` build OK; `tools/diff/run_diff.sh 10000001 10000001` = `167/167 identical`; `tools/diff/run_bot_diff.sh 4 10000001 60000 7` = `1463/1463 identical`.

### 2026-12-14 — Sửa port Shop, Mở vật phẩm ra Trợ Thủ / Tank, và Tạo đội Xếp Hạng 5 slot
- **Mua ở Shop chuẩn Python (`normal_shop.py`)** (`db.rs`, `ws_adapter.rs`):
  - Xác định đúng container thật từ `offer.container_type` / `client_ItemTemplate_table.nContType` (2=VP, 3=Nguyên liệu, 5=Trợ thủ, 6=Skin, 7=Tinh thể, 9=Đạo cụ); bỏ double-grant vào container 2.
  - Mua **Tank**: kiểm tra sở hữu trong `garage`, chèn thẳng vào bảng `garage` kèm `external_id = tier_for_level(tid, 1)` và đẩy `S1150` về client.
  - Mua **Skin**: chống mua trùng nếu đã có trong `py_storage` container `6`, đẩy `S1100(6)`.
  - Mua bằng **Xu Khóa (`coin_type = 3`)**: tự trừ Xu Khóa trước rồi bù phần thiếu từ Xu thường (`cash`), giống `normal_shop.py:321-330`.
  - Quote/Receipt `S60009` trả đúng `kind`, `category`, `container`, và `quantity = payment.quantity * qty`.
- **Mở vật phẩm ra Trợ Thủ / Tank (`shop_boxes.py`)** (`gacha.rs`, `ws_adapter.rs`):
  - Tra `client_ItemTemplate_table.nContType` cho phần thưởng item; khi `nContType == 5` (Trợ Thủ, vd `4440001`), khởi tạo từng pet riêng (`count=1, level=1, rank=1, uuid="booster-..."`) trong `py_storage` container `5` và đẩy `S1100(5)`.
  - Mở ra **Tank mới**: chèn vào `garage` kèm `external_id = tier_for_level(tid, 1)` + `own_time` và đẩy `S1150`. Mở ra **Tank trùng**: tra đúng thẻ tank Lv.1 (`nType=46, nContType=2, nParam1=tid`) trong `client_ItemTemplate_table` thay vì nhét `tank_id`.
  - Sửa ngược tiền tệ thưởng gacha (`golden/silver` -> Bạc slot 1, `gift` -> Xu Khóa slot 2) và giữ `id` dạng số nguyên dương trong `S60009` cho `validReward`.
- **Tạo đội Xếp Hạng 5 slot** (`sixcube.rs`):
  - Thêm `"ranked_team": true`, `"max_num": 5`, `"min_num": 1` trong `S60007` cho phòng đội xếp hạng (`mode == 9` đang chờ, chưa có bot) để UI `m84_flow.js` hiện đúng đội 5 slot, ẩn phe 2, ẩn nút Thêm Bot / Đổi phe, và nút Vào game gọi `startRanked()`.
- Verify: `gacha::tests` 2/2 passed; `html5_protocol_tests` 2/2 passed; `tools/diff/run_diff.sh 10000001 10000001` = `167/167 identical`; `tools/diff/run_bot_diff.sh 4 10000001 60000 7` = `1463/1463 identical`.

### 2026-12-14 — Hoàn thành L1 (Map objects khớp byte) & Gộp sang bản chính
- `entry.rs`: thêm `item_packet` của mọi drop (`ar.modes.map_drops`) ngay sau nhánh `finished` trong `resume_packets`; bổ sung `flags` (occupy/portals/death `round_packet`) đúng thứ tự gốc trong `entry_packets`; dọn phần trùng trong `service.rs::snapshot_packets`.
- `map_objects.rs`: sửa `air_drop_tick` dùng `ar.rng.choice`; thêm `iCentesis="0"`/`iEgCtsis="0"`; thêm `MapObjectKit::{on_bullet_hit, projectile_targetable, flight (homing 301)}`; port 1:1 `enhance_shot` + `launch_extra` (pickup 105/106, `Kind::MapAmmoShot` trong `arena.rs`, gỡ 30108/30109 khi gỡ 30102).
- `bot/mod.rs` & `modes/{fastfood,map_mechanics}.rs`: port 1:1 `decide_robo` (patrol route `point`/`logic`/`paths` cho Robo/Mascot/BaseRobot); thêm `MascotKit::{slots, after_commit_hp, respawn_override}`.
- Đối chiếu byte:
  - Map 4 (60s s7): **1979/1979 identical**
  - Map 4 (180s s3): **5125/5125 identical**
  - Map 19 (60s s7): **2350/2350 identical**
  - Map 17 (60s s7): **2824/2824 identical**
- Cổng gộp `tools/parallel/merge_from_ag.sh --apply`: **101+9 tests passed**, `167/167`, `880/880`, `3830/3830 identical` → `MERGED (backup: D:\BANGBANG_RUST_backup_20261214_163824)`.

### 2026-12-14 — Hoàn thành L2 (Các chế độ khớp byte 100%) & Gộp sang bản chính
- **Death (30, 40)**: chuyển `check_round` & `check_transition` vào `Arena::tick`; thêm `DeathState::alive_packet` vào `pk.rs::score_packets`; port 1:1 `death_mode::survival_goal` + `constrain_goal` trong `bot/mod.rs`.
- **Occupy (7, 9, 10, 37, 170) & Quicksand (170)**: port 1:1 `occupy_rules::goal` + `assignments` (cache `flag_orders`); nối `quicksand::{observe, evade}` vào `bot/mod.rs`; sửa `entry::npc_snapshot` trả sentinel `-1/-1` cho `tornado`.
- **Cow / Mine Cart (20, 36)**: port 1:1 `cow_objectives::goal`; sửa `tick_cows` gỡ buff `50315` khi đổi tốc độ trước khi cấp lại.
- **Lightning (21)**: thêm `next_tick_at` (200ms) reset về `now` trong `TotemKit::on_spawn`; port `ElectricTower` (`flight`, `on_bullet_hit` dây chuyền `1001114` + `10001141`, `event` `electric_damage`, bỏ qua `raw == 0` trong `Arena::damage`); port 1:1 `lightning_map::goal`.
- **Base (12, 14, 50, 169)**: port 1:1 `base_mode::{goal, targets}` + `siege_target`; thêm `BaseRobotKit::{slots, no_speed_sync}` & lưu `point` trong `BaseWave`; thêm `skill_damage_multiplier` vào `MapObjectKit::extra_reductions`; kiểm tra `turret_locked` trong `bot/mod.rs::visible_kind`.
- **Escort (70)**: port `sync_effects` (thứ tự set Python `x & 7`), `BombCartKit::{on_spawn, extra_reductions (90% khi hộ tống)}`, và `escort_mode::{goal, targets}`.
- **Maya (1)**: sinh đủ 4 `MineSpider` trong `MayaState::install`, dùng `rng.choice(&[1, 2])`, gọi `apply_map_bonuses` + `air_drop_tick` trong `MayaState::tick`; port `in_bush`/`visible_from` (map 1 & 40) và `maya_goal`.
- **Verify (tất cả 30s seed 7 `10000001,10000056,10000019,10000031`, đều `identical`)**:
  - Occupy: Map 7 (`1239/1239`), Map 9 (`1071/1071`), Map 10 (`987/987`), Map 37 (`1195/1195`), Map 170 (`1140/1140`).
  - Base: Map 12 (`1288/1288`), Map 14 (`1149/1149`), Map 50 (`1584/1584`), Map 169 (`1294/1294`).
  - Escort: Map 70 (`578/578`). Cow/Mine Cart: Map 20 (`947/947`), Map 36 (`930/930`).
  - Totem: Map 18 (`identical`). Lightning: Map 21 (`1493/1493`). Maya: Map 1 (`1428/1428`).
  - Portals/Death/Fastfood: Map 35 (`1199/1199`), Map 30 (`662/662`), Map 40 (`793/793`), Map 17 (`2824/2824` @ 60s).
- **Merge gate (`merge_from_ag.sh --apply`)**: **101 lib + 9 integration tests passed**, 39/39 kit `script5.json` `identical`, `167/167`, `880/880`, `3830/3830` `identical` → `MERGED (backup: /d/BANGBANG_RUST_backup_20261214_171612)`.

### 2026-12-14 — Hoàn thành L3 (Vào lại trận `entry::resume_packets`) & Gộp sang bản chính
- `entry.rs`:
  - Thêm death-mode `result_locks` (`S1558` với thời gian còn lại `round_reset_at - now` khi `round_phase == Result`).
  - Thêm Superman throw (`S1578` thay `move_event` khi tồn tại sự kiện `superman_landing` khớp `motion`/`target_generation` chưa kết thúc; bổ sung trường `"motion"` vào payload `superman_landing` ở `superman.rs`).
  - Thêm Iron Man bot beam (`S1603` trước & sau `active_buffs` qua `Kit::bot_beam_angles`).
  - Thêm `Kit::resume_event` (Gundam `laser` pending phát `skill_event(302801, ..., ready=1)`) và `Kit::resume_presentations` cho 18 kit có `ready` (`IronMan`, `Hulk`, `Mermaid`, `Captain`, `Apocalypse`, `Angel`, `Aquaman`, `Edwina`, `Erlang`, `Fox`, `Giong`, `LuBu`, `Natsu`, `Pikachu`, `SwordGod`, `Thor`, `Transformer`, `Wukong`).
- Verify: `run_bot_diff.sh` `identical` ở cả 7 mốc giữa trận (`Map 4 @ 12s/18s/25s/45s`: `547/547`, `922/922`, `1042/1042`, `...`; `Map 30 @ 15s/25s/40s`: `638/638`, `661/661`, `662/662`).
- **Merge gate (`merge_from_ag.sh --apply`)**: **101 lib + 9 integration tests passed**, 39/39 kit `script5.json` `identical`, `167/167`, `880/880`, `3830/3830` `identical` → `MERGED (backup: /d/BANGBANG_RUST_backup_20261214_172515)`.

### 2026-12-15 — Báo cáo tình hình port thực tế (`PORT_REPORT_HONEST.md`)
- Đã lập báo cáo trung thực đầy đủ tại `D:\BANGBANG_RUST_AG\PORT_REPORT_HONEST.md`.
- Ghi nhận rõ các điểm **chưa đạt / còn lỗi**:
  - **Phó bản (PvE)**: còn lỗi animation di chuyển quái (`pve/movement.rs`, `pve/npc.rs`) và lỗi logic các nút bấm / công tắc / cơ chế từng màn (`pve/chapters.rs`), chưa có byte-diff với Python gốc.
  - **L2**: còn lệch ở seed 11/60s (Map 70, 30, 1); **L4–L9** chưa hoàn thành.
  - **`cargo test --lib`**: `100 passed, 1 failed` (`match_rewards::tests::ranked_award_is_idempotent_and_pk_grants_nothing` do mới bỏ mục Bạc trùng ở `VẬT PHẨM THƯỞNG` theo yêu cầu UI).
  - Các bản vá live-test từ tối 14/12 đến 15/12 mới nằm ở `D:\BANGBANG_RUST_AG`, chưa merge vào `D:\BANGBANG_RUST`.
- 2026-12-16 | AG mobile HUD | web_override/mobile_hud.js + .css, src/preview_proxy.rs v3 | Chrome RoboHud/RoboWorld với dữ liệu mô phỏng 962x443, 1024x576, 844x390, 667x375, 568x320, chat và tắt HUD OK. cargo check --lib và build debug OK. Chưa thử trận thật, chưa gộp do AG có nhiều thay đổi ngoài HUD.
- 2026-12-16 | AG mobile HUD | joystick gọi activate + hướng BattleInput, 4 nút skill gốc bên phải, chiến trường 80%, giữ HUD. Chrome mô phỏng BattleInput + RoboHud đạt 8 hướng, thả dừng, 2 ngón di chuyển + E, 5 cỡ màn hình. Server AG 8080 đang phục vụ JS/CSS mới, chưa test trận thật hay gộp.
- 2026-12-16 | AG HUD v5 | joystick 21vh, ổn định hướng và tiếp tục sau mất focus khi giữ, Q cạnh HP, banner 54%, chiến trường 2/3. Bản riêng 8081/9002 dùng hud5_play_copy.sqlite3. Chrome tải tài nguyên từ 8081, mô phỏng 6 kích thước, 8 hướng và 180 tick + chạm E đạt. Chưa thử trận thật, chưa gộp.

- 2026-12-16 | L8 + L7a + L7c + L7d complete (in `D:\BANGBANG_RUST_AG`) | L9 (legacy `src/battle.rs` removed), L8 (full crash-recovery + 4-seed `3,5,11,13` Map 19 & Map 12 byte-identical), L7a PvE (**49/49 maps `identical`** vs Python + 48/48 4-seed across 9 chapters), L7c World Boss map 40002 (**4/4 seeds `identical`**: 759/761/629/718 packets), L7d Rank Settle (**6,831/6,831** `ranked_matches.py` cases + **117/117** ranked bot loadouts `identical`). `cargo fmt --all -- --check` + `cargo test --offline --no-fail-fast`: **109 lib + 9 integration tests passed, 0 failed, 6 ignored**. Remaining: L4 (deferred), L7b (`elite_v1` full parity), Mobile HUD polish.
- 2026-12-16 | AG first_name | UI đặt tên lần đầu qua /api/session, đánh dấu hồ sơ mới, kiểm tra trùng và lưu trong transaction. Bản thử 8082 dùng name_preview_copy.sqlite3. Chrome đăng ký, đóng/mở lại, lỗi trùng, tên tiếng Việt, vào sảnh, reload OK ở desktop/mobile. Chưa gộp.
- 2026-12-16 | AG đăng ký | bắt buộc email và di động VN trên UI và /api/register, lưu registration_contacts cùng giao dịch. Unit + 3 integration test qua. Chrome 4 kích thước, đăng ký, kiểm tra DB, đặt tên và đăng nhập lại OK. Bản thử 8083 dùng contacts_preview_copy.sqlite3, chưa gộp.
- 2026-12-16 | AG pick_tank | giao diện 1774x887 dùng sky.png nguyên bản người dùng, 5x2, chỉ số garage, Guild/ngọc/skin. Chrome localhost:8083 phòng bot kiểm tra với roomType=2 trong client thử, tìm/lọc/chọn/Xác nhận sang loading, kiểm tra desktop + mobile. Preview thử phân trang và skin. Chưa gộp.

- 2026-12-16 | Pick Tank skin ownership lock + L4 (100%) + L7b (`elite_v1` + `bot_guild_ai`, 100%) + `map_portals.route` | Completed remaining roadmap L4–L9 to 100% byte-parity on all 39 ported tanks: Pick Tank unowned skin lock (UI + backend `equip_skin_c207`), L4 72/72 120s 4-seed `identical` (all 39 tanks), L7b `elite_v1` + `bot_guild_ai` + `map_portals.route` 48/48 120s 4-seed `identical` across 12 mode maps (`4+guild, 7, 12, 70, 30, 20, 1, 18, 21, 35, 40, 170`), legacy L2 8/8 120s `identical`, unused `src/battle.rs` removed.
- 2026-12-17 | AG web_override/mobile_hud.js | Adaptive mobile resolution 0.60–1.00, idle aim clear skipped, HUD polling reduced. Chrome 954x440 bot match on DB copy idle clears 1558 to 0 in 6.5s. Synthetic timing, saved modes and touch checks passed. Existing 844x390 Guild gap 20px vs expected <=16px. Device FPS unverified. No merge.
- 2026-12-17 | AG web_override/mobile_hud.js + mobile_hud.css | Removed mobile Auto, use native SELECT.ENEMY for nearest visible tank on tap/hold, shared skill preview and drag aim. Chrome input checks and 12 basic shots in bot match on DB copy passed. No merge.
- 2026-12-17 | AG mobile_hud.js, mobile_hud.css, html5/battle_view.js | Single skill aiming preview, native object validation, responsive controls and music panel hidden during mobile battle. Chrome bot match DB copy 844x390 568x320 390x844 and 13 viewport fixture checks passed. No merge.
- 2026-12-17 | AG web_override/login_sky.css, web_override/mobile_hud.js | Static mobile login/boot sky and thin target ring without connector. Chrome mobile login checked 1164x848, 844x390, 390x844 and desktop control, bot match on database copy and drag tests. No merge.
- 2026-12-17 | AG web_override/mobile_hud.js, mobile_hud.css, manifest.json, icons/app-512.svg | Mobile fullscreen/install options, keyboard and wake lock, responsive lobby and enlarged close buttons. Chrome emulation on DB copy verified 9 menu types, five viewport dock checks, standalone and fullscreen fallbacks, mock wake lock. No physical device test or merge.

- 2026-12-17 | Page 4 tanks (13 kits) | 10000003 Panda (`panda.rs`), 10000008 Spider Man (`spider.rs`), 10000033 Pea Shooter (`pea.rs`), 10000035 Pegasus (`pegasus.rs`), 10000038 Ghost Rider (`ghost.rs`), 10000040 Người Sói (`wolf.rs`), 10000041 Legolas (`legolas.rs`), 10000044 Naruto (`naruto.rs`), 10000050 Thợ Săn Thời Gian (`timehunter.rs`), 10000051 Sơn Tinh (`sontinh.rs`), 10000052 Bí Ngô Vương (`pumpkin.rs`), 10000054 Ông già Noel (`noel.rs`), 10000055 Kakashi (`kakashi.rs`) | **50/50** `run_diff.sh` (`script2` 2 chiều + `script5` + `script3`/`script4` cho kit đặt vật/triệu hồi) đều `identical`; `cargo fmt --all` + `cargo test --offline --no-fail-fast`: **132/132 passed** (121 unit + 11 integration); `merge_from_ag.sh --apply` **52/52 kits + bot diff `identical`** → merged local vào `D:\BANGBANG_RUST` (`backup: /d/BANGBANG_RUST_backup_20261217_122252`), chưa deploy VPS.

- 2026-12-17 | Local fix: PvE ở So Tài + `+ GIA NHẬP` đứng + Chat Phòng/Đội ngoài phòng + Tổ đội Xếp Hạng | Sửa lọc phòng PvE/Ranked/rỗng/kết thúc khỏi `S1724` So Tài & map đúng trạng thái `0=Waiting/2=Prebattle/3=InBattle` (`sixcube.rs`, `ws_adapter.rs`, `m84_flow.js`); `+ GIA NHẬP` gọi `joinRoomCode` + trả lỗi ngay `ok: false` thay vì treo 12s; ẩn tab/kênh `Room`/`Team` ngoài phòng & lọc `room_id` ở `chat.rs`/`preview_proxy.rs`/`m84_flow.js`/`fvn_events.js`; Tổ đội Xếp Hạng (`ranked_queue.rs`, `lobby.rs`, `ws_adapter.rs`) ghép nguyên đội cùng phe, đồng bộ xác nhận/hủy tới tất cả thành viên và cùng vào Chọn Tank. `node --check` OK; `cargo test`: **135/135 passed**; `merge_from_ag.sh --apply`: **52/52 kits + bot diff `identical`** → merged local (`backup: /d/BANGBANG_RUST_backup_20261217_124259`), chưa deploy VPS.

- 2026-12-17 | Page 5 tanks (13 kits) | 10000057 Dracula (`dracula.rs`), 10000058 Medusa (`medusa.rs`), 10000059 Phượng Hoàng Lửa (`phoenix.rs`), 10000060 Minion (`minion.rs`), 10000002 Groot (`groot.rs`), 10000067 Triệu Vân (`zhaoyun.rs`), 10000069 Bò Cạp Độc (`scorpion.rs`), 10000070 Deadpool (`deadpool.rs`), 10000073 Baymax (`baymax.rs`), 10000074 Điêu Thuyền (`diaochan.rs`), 10000077 Zoro (`zoro.rs`), 10000078 Mikasa (`mikasa.rs`), 10000079 Thủy Tinh (`thuytinh.rs`) | Engine hooks bổ sung: `ActorExt::stat_loans` (Dracula/Groot), `Kit::block_heal` (Deadpool), `Kit::reflect_projectile` trong `projectile_blocked` (Zoro), `Kit::uses_inverse_armor` (Mikasa); **52/52** `run_diff.sh` (`script2` 2 chiều + `<tank> <tank>` + `script5`) đều `identical`; `cargo test`: **135/135 passed**; `merge_from_ag.sh --apply`: **65/65 kits + bot diff `identical`** → merged local (`backup: /d/BANGBANG_RUST_backup_20261217_132709`), chưa deploy VPS. Tổng đã port: **65 / 91 tank**.

- 2026-12-17 | Page 6 tanks (13 kits) | 10000080 Doraemon (`doraemon.rs`), 10000082 Na Tra (`nezha.rs`), 10000083 Doctor Strange (`strange.rs`), 10000084 Gia Cát Lượng (`zhuge.rs`), 10000089 Star Lord (`starlord.rs`), 10000091 Tào Tháo (`caocao.rs`), 10000093 Sasuke (`sasuke.rs`), 10000094 Lạc Long Quân (`laclongquan.rs`), 10000095 Kurumi (`kurumi.rs`), 10000101 Sniper (`sniper.rs`), 10000096 Kirito (`kirito.rs`), 10000099 Hoa Mộc Lan (`mulan.rs`), 10000098 Tư Mã Ý (`simayi.rs`) | Engine hooks bổ sung: `ActorExt::{dora_next_tick, portal_safe_until}` + `dora_travel` trong `cc_immune` (Doraemon), `Kit::{reject_buff_mut, effect_blocked_mut}` (Gia Cát Lượng), `Kit::redirect_damage` trong `Arena::damage` (Tào Tháo); **52/52** `run_diff.sh` (`script2` 2 chiều + `<tank> <tank>` + `script5`) đều `identical`; `cargo test`: **135/135 passed**; `merge_from_ag.sh --apply`: **78/78 kits + bot diff `3830/3830` `identical`** → merged local (`backup: /d/BANGBANG_RUST_backup_20261217_143416`), chưa deploy VPS. Tổng đã port: **78 / 91 tank** (còn 13 tank trang 7).

- 2026-12-17 | Fix PvE event drop + Xóa mục Sự Kiện Giáng Sinh trong Quà Mỗi Ngày + Reset VPS DB & Deploy VPS (78/91 tank) | Sửa `match_rewards.rs` chặn rớt `candy`/`snowflake` khi `norm == "pve"` (giữ nguyên EXP PvE) + thêm unit test (`cargo test`: **135/135 passed**); xóa mục `christmas` khỏi `trayItems` trong `web_override/html5/fvn_events.js` + nâng cache-bust `bb43-p6-1` (`preview_proxy.rs`); `merge_from_ag.sh --apply` (`backup: /d/BANGBANG_RUST_backup_20261217_144813`) **78/78 kits + bot diff `3830/3830` `identical`**; backup DB VPS (`/home/bb43srv/bangbang_rust/backups/bangbang_pre_xmas_reset_20261217_155527.sqlite3`), reset **88/88** tài khoản về `20 Kẹo Giáng Sinh` + `20 Bông Tuyết`, thu hồi toàn bộ **2** `Phiếu Đổi Skin Cao Cấp (SSS)` (`3000952`) từ `30000824` & `30000845` (còn lại `0`); biên dịch release và restart `bangbang.service` (`active`) trên VPS `160.250.180.219`.

## 2026-12-17 — Tạo & tích hợp 3 vòng sáng mới (local)
- Tạo 3 vòng sáng hoạt ảnh 24 FPS (chuẩn `portraitBottom` 248×164×24f, `portraitSurface` 248×196×24f, `battleTopDown` 160×160×36f, WebP động & icon 128×128):
  - `5500009` (buff `15009`): **Vòng Sáng Quán Quân** (`halo_top1_gold`)
  - `5500010` (buff `15010`): **Vòng Sáng Á Quân** (`halo_top2_silver`)
  - `5500011` (buff `15011`): **Vòng Sáng Quý Quân** (`halo_top3_fire`)
- Tích hợp local không đụng `D:\BANGBANG\`:
  - `src/preview_proxy.rs`: tự động inject `web_override/halos/custom_halos.json` vào `m812_halo_catalog.json`, `m83_presentation_catalog.json`, `m83_battle_halo_catalog.json` kèm SHA256 thật.
  - `src/player_loadout.rs`, `src/account_ops.rs`: cho phép trang bị `5500009..5500011` qua `C210`, giữ nguyên `SUPPORTED_HALOS` (6 mục) để bot RNG `identical`.
  - `src/db.rs`, `src/match_rewards.rs`, `src/characters.rs`, `src/progression.rs`, `src/gacha.rs`, `src/admin_center.rs`: ánh xạ container `9`, tên tiếng Việt & danh mục Admin (`shop/grantable`, `panel.js`).
  - `web_override/html5/m812_halos.js`, `m83_battle_halo.js`, `m8_account_ui.js`, `web_override/bb_item_locale_vi.js`.
- Kiểm định & gộp: `cargo test` 136/136 pass, 78/78 kit + bot `identical`, `MERGED (backup: /d/BANGBANG_RUST_backup_20261217_164151)` (local only, chưa deploy VPS).

## 2026-12-17 — Lọc pool 39 tank AI, bot full LV 5 & cân bằng 2 phe với player (local)
- `src/engine/bot/mod.rs`: thêm danh sách chuẩn `BOT_AI_TANKS` (39 tank có AI dùng chiêu: 5 gốc + 34 L4), `has_bot_ai()`, và phân loại `BotRole` (`Dps` / `Tank` / `Support`) theo `nClassification` gốc.
- `src/lobby.rs`: `add_bot()` chỉ random trong 39 tank `BOT_AI_TANKS`, cố định cấp bot **LV 5** (`tank_level = 5`), và cân bằng vai trò giữa 2 phe (đối xứng Tank/Hỗ trợ, tối đa 1 Hỗ trợ & 2 Tank mỗi phe, ưu tiên không trùng tank).
- `src/ws_adapter.rs`: đồng bộ 1 `ai_policy` duy nhất cho cả 2 phe bot, cố định `tank_level = 5`, dùng chung 1 mốc Elo trung bình của player thật và đồng bộ trang bị (Guild / Tinh thể / Quân hàm) giống hệt nhau cho cả 2 phe bot theo trang bị của player thật trong phòng — loại bỏ tình trạng bên full đồ / bên 0 đồ hay bên khôn / bên ngu.
- Kiểm định & gộp: `cargo test` 137/137 pass (có test mới `add_bot_only_rolls_from_39_bot_ai_tanks`), 78/78 kit + bot `identical`, `MERGED (backup: /d/BANGBANG_RUST_backup_20261217_194303)` (local only).
- 2026-12-17 | Vòng Sáng Pha Lê 5500012, Thiên Dực 5500013, Ngân Hà 5500014 (15012–15014). Verified 9 atlas hashes, 15 animated WebPs, 3 C210 equips and battle resource loads with DB copy. Cargo test 137 passed, 7 ignored. Concurrent clean merge 194303 included all 38 halo files verified identical in main and AG. Synced AG. Local only.

## 2026-12-17 — Rơi 1–2 mảnh nâng cấp Tank LV.6 từ trận Xếp hạng (local)
- `src/match_rewards.rs`:
  - Sửa lỗi truy vấn SQLite trong `lv5_upgrade_item_for_tank` (`nItemId1..nItemId4`, bỏ cột `nItemId5` không tồn tại khiến trước đây rơi về `3000006` thay vì mảnh riêng của tank).
  - Trong `award_match_completion_with_duration`: mọi trận Xếp hạng hợp lệ (hoàn thành ≥ 2 phút, không đầu hàng) luôn rơi **1–2 mảnh** nguyên liệu riêng nâng cấp LV.6 của tank vừa chơi vào Túi đồ (container 3) và hiển thị trong bảng thưởng cuối trận.
- Kiểm định & gộp: `cargo test` 137/137 pass, 78/78 kit + bot `identical`, `MERGED (backup: /d/BANGBANG_RUST_backup_20261217_195031)` (giữ nguyên toàn bộ 6 vòng sáng `5500009..5500014`).

## 2026-12-17 — Xóa 3 vòng xếp hạng 5500009..5500011 & làm lại vòng trận đấu cho 5500012..5500014
- Gỡ hoàn toàn `5500009`, `5500010`, `5500011` khỏi `src/player_loadout.rs`, `src/admin_center.rs`, `src/preview_proxy.rs`, `web_override/halos/custom_halos.json`, `web_override/html5/m812_halos.js`, `m8_account_ui.js`, `bb_item_locale_vi.js`, `admin/panel.js` và xóa thư mục/icon cũ.
- Vẽ lại toàn bộ 36 frame vòng trận đấu (`*_battle_atlas.png` + `*_battle.webp` + SHA256 mới) cho `5500012` (Pha Lê), `5500013` (Thiên Dực), `5500014` (Ngân Hà) theo phong cách ánh sáng thuần, tâm rỗng thoáng, bỏ sạch viền đen/đục để dịu mắt trên cả map băng sáng lẫn map tối (giữ nguyên portrait Gara).
- Kiểm định & gộp: `cargo test` 137/137 pass, 78/78 kit + bot `identical`, `MERGED (backup: /d/BANGBANG_RUST_backup_20261217_202126)`.

## 2026-12-17 — Tạo sự kiện local: Vòng Quay Ô Vuông 777 (Quay bằng Vé)
- Thêm module `src/chill_event.rs` + 4 API `/api/chill/status`, `/api/chill/claim-tickets`, `/api/chill/spin`, `/api/chill/exchange` trong `src/preview_proxy.rs` (tự động đồng bộ Ví & Túi đồ qua `push_wallet_sync`):
  - Dùng vật phẩm thật `2003171` (Vé Vòng Quay May Mắn, Container 2).
  - **20 ô vuông chạy viền 6×6** chuẩn kiểu máy 777: Quay 1 Lần (`1 Vé`), Quay 10 Lần (`10 Vé`), **100% trúng quà**, bảo hiểm Nổ Hũ Siêu Hiếm tại mốc `30` lượt (Vòng Sáng Thiên Dực `5500013` / Ngân Hà `5500014` / Pha Lê `5500012` — trùng tự quy đổi Phiếu Skin SSS, cùng Phiếu Skin SSS, Trứng Tank Ngẫu Nhiên, Vé Quay Thêm x2/x3, Xu, Bạc, Bóng Thần Bí, NL LV.6, NL Trợ Thủ).
  - Kèm sẵn **Nhiệm Vụ Kiếm Vé** (+35 Vé miễn phí/ngày + 5 Vé/trận Xếp hạng), **Tiệm Đổi Quà** (4 gói 10/20/50/100 Vé) và **Lịch Sử Trúng**.
- UI: `web_override/chill_event/chill_event.css`, `chill_event.js`, `chill_bg.jpg`, `btn_chill_event.png` + nút **VÒNG QUAY** ngay đầu thanh sự kiện sảnh (`web_override/html5/fvn_events.js`).
- Kiểm định & gộp: `chill_event` pass, 78/78 kit + bot `identical`, `MERGED (git-tracked, no D:\ backup folder created)`.

## 2026-12-17 — Polish Sự Kiện Vòng Quay 777 (Fix Hover Đen, Nét 2K, Asset Vé & Logo 777, Rơi Vé Xếp Hạng)
- **Fix hover đen mờ trên nút BẮT ĐẦU QUAY**: `web_override/chill_event/chill_event.css` ép `background: transparent !important; background-image: none !important;` cho `.bb-sq-center-hotspot` mọi trạng thái (`:hover`, `:focus-visible`, `:active`, `:disabled`), giữ sáng vầng hào quang mà không bị CSS `button:hover` toàn cục đè vòng tròn xám đen.
- **Fix mờ giao diện event**: nâng cấp ảnh nền lên `2048x1152` sắc nét (`web_override/chill_event/chill_bg_clean.webp?v=4`) và bỏ `transform: scale(...)` khỏi animation mở modal.
- **Asset vé riêng & Logo Vòng Quay 777**: vẽ mới `web_override/icons/chill_ticket.png` (128x128 trong suốt) cho item `2003171` ("Vé Quay 777") và `web_override/chill_event/btn_chill_event.png` (160x160 trong suốt, hero size trên sảnh ngang bằng Sự Kiện Giáng Sinh trong `web_override/html5/fvn_events.js`).
- **Nhiệm vụ kiếm vé + Rơi vé khi bắn Xếp Hạng**:
  - `src/chill_event.rs`: `DAILY_FREE_TICKETS = 10` (Đăng nhập nhận vé mỗi ngày).
  - `src/match_rewards.rs`: Trận Xếp Hạng hợp lệ (≥ 2 phút, không đầu hàng) có tỉ lệ rơi thẳng `2003171` (Vé Quay 777) vào túi đồ: **Thắng 75%** (`45%` rơi 1 Vé, `30%` rơi 2 Vé), **Thua/Hòa 50%** rơi 1 Vé.
  - Đồng bộ icon/tên `"Vé Quay 777"` trong `bb_item_locale_vi.js`, `m8_account_ui.js`, `admin_center.rs`, `admin/panel.js`, cache-bust `preview_proxy.rs` (`?v=4`).
- **Kiểm tra & Gộp**: `merge_from_ag.sh --apply` PASS 100% (138 tests + diff `identical`, `MERGED`).

## 2026-12-17 — Remaster HD 3D Toàn Bộ Vòng Quay 777 & Popup Trúng Thưởng (Bỏ hoàn toàn cảm giác "nhựa")
- **Nền tủ 777 Remaster siêu nét**: vẽ lại nguyên bản chuẩn 1:1 `1344×756` (`web_override/chill_event/chill_bg_hd.webp?v=6`) — giữ 100% nhân vật, logo, đèn marquee, nút vàng `BẮT ĐẦU QUAY (1 VÉ)` với 20 hốc gỗ âm sạch sẽ và khung navy dưới sạch để đặt nút 3D thật.
- **4 khung ô ngọc 3D vẽ tay (`256×256` PNG trong suốt)**: `tile_legendary.png`, `tile_epic.png`, `tile_rare.png`, `tile_common.png` — dùng cho cả 20 ô vòng quay lẫn thẻ quà trong popup trúng thưởng, kèm đổ bóng sâu.
- **3 nút bấm 3D nổi vẽ tay (`420px` PNG trong suốt)**: `btn_blue_3d.png`, `btn_gold_3d.png`, `btn_navy_3d.png` — đổ bóng đen sâu, nhún vật lý khi bấm (`QUAY 1 LẦN`, `QUAY 10 LẦN`, `NHIỆM VỤ KIẾM VÉ`, `TIỆM ĐỔI QUÀ`, `LỊCH SỬ TRÚNG`, `QUAY TIẾP`, `NHẬN QUÀ`, `ĐỔI`).
- **3 icon tiền tệ HD (`256×256` PNG trong suốt)**: `icon_gold_hd.png` (Xu Vàng), `icon_bound_gold_hd.png` (Xu Khóa), `icon_silver_hd.png` (Bạc) thay thế icon 50×50 cũ bị mờ trong `src/chill_event.rs`.
- **Popup Trúng Thưởng AAA Arcade**: tủ navy-vàng đồng bộ, dải ruy-băng đỏ chữ vàng + sao SVG, tia hào quang xoay theo độ hiếm, bệ trưng bày vật phẩm nổi (quay x1) & lưới 5×2 (quay x10), nút `QUAY TIẾP` + `NHẬN QUÀ`.
- **Cache-bust & Gộp**: `preview_proxy.rs` (`?v=6`), `merge_from_ag.sh --apply` PASS 100% (138 tests + diff `identical`, `MERGED`).

## 2026-12-17 — Fix Sync Hào Quang Trúng Quay, 1 Vé/Ngày, Drop XH 10%, Fix Lỗi Ghép Trận & Disconnect Đội, Bản Nghe Thử SFX 777
- **Fix quay trúng Vòng Sáng (Ngân Hà / Thiên Dực / Pha Lê) hiện "Chưa sở hữu"**: xác nhận DB đã cộng đủ 100% 13 phần thưởng (kể cả `5500014` trong container 9); nguyên nhân do `src/runtime.rs::push_wallet_sync` chỉ đẩy `S1100` cho container `[2, 3]`, bỏ sót `[4, 6, 7, 9]`. Đã mở rộng đẩy live cả `[2, 3, 4, 6, 7, 9]`.
- **Chỉnh vé đăng nhập & drop Xếp Hạng**:
  - `src/chill_event.rs`: `DAILY_FREE_TICKETS = 1` (đăng nhập nhận 1 Vé/ngày).
  - `src/match_rewards.rs`: trận Xếp Hạng hợp lệ (≥ 2 phút, không đầu hàng) có tỉ lệ phẳng **10%** rơi 1 Vé Quay 777 (`2003171`).
  - Cập nhật mô tả trong `web_override/chill_event/chill_event.js?v=7`.
- **Fix lỗi mất tìm trận khi bấm chỗ khác / bấm lại hiện giây cũ / tự tìm không bấm gì**:
  - Thêm `encode_s60007_for_peer` trong `src/ws_adapter.rs` luôn đính kèm `queue_snapshot_json(pid)` thật + `attach_room_invites(pid)` vào mọi gói `S60007` (`broadcast_online_presence`, `broadcast_hall_rooms`, `ready`, `invite`, `accept`, `decline`, `status`, `list`, `subscribe`), chấm dứt việc client bị ghi đè `queue.active = false` trong khi server vẫn giữ trong hàng chờ.
  - Thêm `RankedMatchmaker::remove_player_on_disconnect` trong `src/ranked_queue.rs` dọn sạch cả hàng chờ lẫn phiên Chấp nhận trận (`reservation`) khi thoát/rời phòng/nhận lời mời phòng khác.
- **Fix lỗi vào đội sẵn sàng xong 1 người bị mất kết nối còn đồng đội vào bắn bình thường**:
  - `src/sixcube.rs::encode_s60007_rooms_reply_with_visuals`: đặt người chơi trước (`owner_id` đầu tiên), bot sau vào slot trống đúng phe, clamp `level <= 255` & `online <= 100`, tính `human_count`/`bot_count` theo đúng ghế đã xếp để `validRoom` không bao giờ fail gây `socket.close(4002)`.
  - `src/ws_adapter.rs`: `rank_accept` luôn tạo phòng 10 chỗ mới sạch (không tái sử dụng phòng cũ còn bot tồn dư); `launch_battle_for_room` ép ready toàn bộ human trước `start_battle`; reset `scene_entered = false` & `sent_enriched_s1708 = false` mỗi lần `SetActiveScene` / `AttachBattle` / `C_CONFIRM_TANK` để không bắn nhầm `S1564` trước `S1550`.
- **Bản nghe thử SFX Vòng Quay 777**: tạo 5 file âm thanh stereo 44.1kHz (`spin_start.wav`, `tick.wav`, `win_normal.wav`, `win_epic.wav`, `win_legendary.wav`) + trang nghe thử tương tác `web_override/chill_event/sfx_preview.html` (chưa gắn vào `chill_event.js` chờ duyệt).
- **Kiểm tra & Gộp**: `merge_from_ag.sh --apply` PASS 100% (138 tests + diff `identical`, `MERGED`).

## 2026-12-17 — Gắn SFX Vòng Quay 777, Tổ Đội Xếp Hạng Đủ 5 Người & Giữ Phòng Sau Trận
- **Gắn 5 SFX vào Vòng Quay 777**: `web_override/chill_event/chill_event.js?v=8` & `chill_event.css?v=8` tích hợp Web Audio (`spin_start.wav`, `tick.wav` tăng cao độ khi chậm dần về ô trúng, `win_normal.wav`, `win_epic.wav`, `win_legendary.wav`) cùng nút bật/tắt âm thanh (`🔊`/`🔇`, lưu `localStorage['bb_chill_sfx_muted']`) ngay cạnh nút `×`.
- **Fix tổ đội Xếp Hạng chỉ nhận 4 người thành đủ 5 người**: `src/config.rs` nâng `ServerConfig::default().max_players_per_room` từ `4` → `10` (và `room_ttl_secs` từ `60` → `600`), chấm dứt việc `LobbyManager::create_room` ép trần 4 người lên phòng Tổ đội XH (`Some(5)`) và phòng 5v5 (`Some(10)`).
- **Fix xong trận giữ lại phòng thay vì đẩy ra lobby**:
  - `src/ws_adapter.rs`: lưu nhóm xuất phát (`record_ranked_post_match_groups`) khi ghép trận Xếp Hạng; ở `C_EXIT_BATTLE_END` tự động đưa toàn bộ thành viên cùng đội quay lại chung một phòng **Đội Xếp Hạng (5 người)** sạch (`S1700` + `S60007`) và đồng bộ live cho đồng đội đã về trước; phòng PK thường giữ nguyên phòng + broadcast `S1700`/`S60007` cho đồng đội; `C_TICK` gọi `touch_player` chống hết hạn phòng khi đang chờ/xem tổng kết.
- **Kiểm tra & Gộp**: `merge_from_ag.sh --apply` + `cargo test --offline --test html5_protocol_tests` PASS 100% (`3/3`, tổng `138/138` + diff `identical`).

## 2026-12-17 — Admin Center Catalog & Mail/Ticket Sync (`2003171` Vé Quay 777)
- `src/admin_center.rs`:
  - Thêm `2003171` (**Vé Quay 777**), `3000151` (Phiếu Đổi Skin Tank), `3000952` (Phiếu Đổi Skin Cao Cấp SSS), 3 vòng sáng mới (`5500012..5500014`) và vật phẩm sự kiện/nâng cấp vào `GET /api/admin-center/catalog` (dùng cho Gửi Thư Quà & Gift Code) và `GET /api/admin-center/shop/grantable` (dùng cho Admin Shop).
- `src/progression.rs` & `src/chill_event.rs`:
  - Ép `grant_item` ghi `2003171` vào Container `2` (thay vì Container `3` từ bảng template cũ); đồng thời `ticket_count` và `deduct_tickets` đọc/trừ vé ở cả Container `2` và `3` để gửi thư/giftcode/shop đều cộng vé dùng quay được ngay.
- `src/mail.rs`:
  - Đồng bộ thêm Container `4, 6, 7, 9` (gồm Vòng Sáng & Skin) khi nhận thư quà.
- `web_override/admin/panel.js`:
  - Hiển thị tên tiếng Việt của vật phẩm/tank trong bảng lịch sử `Thư Đang Có Trong Hệ Thống`.
- Kiểm chứng: `merge_from_ag.sh --apply` PASS (toàn bộ 138 unit/integration tests + 3 diff `identical`).

## 2026-12-17 — Build & Merge Speed Optimization (13x–38x faster)
- `Cargo.toml` (`[profile.release]`): đổi từ `opt-level = 3, lto = "thin", codegen-units = 1` sang `opt-level = 2, lto = false, codegen-units = 16, incremental = true, strip = "symbols"`.
  - Đo thực tế build `--release` gia tăng trên VPS (`touch src/admin_center.rs`): **445s (7m 25s) → 11.7s** (**nhanh hơn ~38x**).
- `tools/parallel/merge_from_ag.sh`:
  - Cache snapshot bền vững + đồng bộ gia tăng (chỉ copy file đổi giữa AG ↔ SNAP ↔ MAIN để giữ nóng cache Cargo).
  - Chạy `cargo test --offline` **1 lần** duy nhất thay vì 2 lần.
  - Tự động bỏ qua vòng lặp byte-diff 40+ tank khi không sửa `src/engine/` (và chạy song song `xargs -P 4` với `TMPDIR` tách biệt khi sửa core engine / `--full`; khi chỉ sửa 1 kit thì chỉ diff đúng kit đó).
  - Đo thực tế: **452s (7m 32s) → 34.2s** (có sửa Rust, chạy đủ 138 test) và **0.8s** (chỉ sửa UI/script).
- `tools/deploy_vps.sh`:
  - Script deploy gia tăng lên VPS: so SHA-256 chỉ tải file thay đổi (`tar -xzfm` giữ nguyên mtime các file `.rs` chưa sửa); nếu chỉ sửa `web_override/` thì xong trong ~2–3s không cần build lại Rust hay restart server; tự động backup DB VPS và giữ 5 bản gần nhất.

## 2026-12-17 — Fix Ranked Exit Room, Leaderboard Bots, Ranked Rewards, +10% 777 Odds & VPS Halo Nginx Sync
- `src/ws_adapter.rs` & `src/gateway.rs`:
  - `record_ranked_post_match_groups` / `restore_ranked_post_match_room`: chỉ giữ & đưa về phòng Đội Xếp Hạng 5 người khi người chơi ghép từ **Tạo Đội** (`party_id == Some`); người chơi đi **Gia Nhập Nhanh** (`party_id == None`) thoát sạch về sảnh (`S1707` + `S1701` + `S60007(None)` + `S1017`), không bao giờ rơi lại phòng So Tài có bot.
  - Theo dõi `ranked_battle_rooms` theo `room_id` + tăng broadcast channel `256 → 2048` để `EngineSettled` không bao giờ mất cờ `is_ranked` hay bị drop gói thưởng khi nhiều người chơi thoát trận cùng lúc.
- `src/ranked.rs`:
  - Lọc `is_bot = 0` và chỉ giữ nhân vật thật tồn tại trong `characters`/`hero_map` cho cả Bảng Xếp Hạng lẫn `Hạng của tôi` (loại bỏ toàn bộ dòng bot `player:300008xx`).
- `src/match_rewards.rs`:
  - Đổi điều kiện thưởng Xếp Hạng: chỉ trừ thưởng khi **đầu hàng dưới 2 phút** (`forfeit && duration < 120s`); mọi trận XH hoàn thành bình thường hoặc đầu hàng từ ≥ 2 phút đều nhận đầy đủ Xu/Xu Khóa/Bạc/mảnh LV.6/EXP/tỉ lệ vé quay.
- `src/chill_event.rs`:
  - Tăng tỉ lệ trúng quà hiếm Vòng Quay 777 thêm **+10%** (Legendary+Epic `9.65% → 20.0%`, Rare+Epic+Legendary `37.6% → 49.5%`, tổng weight = 1000).
- `tools/deploy_vps.sh`:
  - Chuẩn bị sẵn bước tự động cập nhật rule nginx VPS cho `m812_halos.js`, `m83_battle_halo.js`, `m812_halo_catalog.json`, `m83_presentation_catalog.json`, `m83_battle_halo_catalog.json` proxy qua Rust `127.0.0.1:18083` để 3 hào quang mới hiển thị ngay trên VPS khi deploy.
- Kiểm chứng: `merge_from_ag.sh --apply` PASS (138/138 test Rust trong 47.2s). Chưa deploy lên VPS theo yêu cầu.

## 2026-12-17 — Nerf Bot Stats to Base LV.5 & Fix Live Admin Tank Balance (Buff/Nerf)
- `src/ws_adapter.rs`:
  - Bỏ `apply_ranked_bot_loadout` khi spawn bot: toàn bộ bot giờ chỉ dùng đúng **chỉ số gốc tank LV.5** (`tank_level = 5, tank_strength = 0`, không Tinh Thể / Quân Hàm / nội tại Guild ảo) và giữ chung `ai_policy` cân bằng giữa 2 phe.
  - Tự động gọi `tank_balance::sync_live_from_db(db)` trước mỗi trận để áp dụng hot-reload Cân Bằng Tank.
- `src/tank_balance.rs`:
  - Sửa `build_admin_catalog` đọc đúng chỉ số gốc **LV.6 thật** từ `TankUpTemplate_table.xml` (`iHp`, `iAttack`, `iEgAtk`, `iArmor`, `iEgArmor`, `iCentesis`, `iEgCtsis`, `iSpeed`, `iFireInterv`, `nFireRange`) và **danh sách kỹ năng thật** (`Đánh Thường`, `R`, `E`, `Space`, `Nội Tại` kèm `iCoolTime`, `iRange`, `iFlyRange`, `iSelectRange`) từ `TankBaseTemplate_table.xml` + `SkillTemplate_table.xml` (xóa hoàn toàn chỉ số giả `100 / 50 / []` và lỗi `0 -> 1`).
  - Thêm bộ nhớ đệm live (`AtomicBool` + `RwLock`), cập nhật tức thì khi Admin bấm **Lưu** hoặc **Reset**.
- `src/engine/arena.rs` & `src/engine/data.rs`:
  - Nối trực tiếp live Cân Bằng Tank vào `Arena::spawn_actor_kit` (toàn bộ 10 chỉ số cơ bản), `Arena::damage` (`basicDamagePct`, `skillDamagePct`, `damageTakenPct`), `Arena::add_shield` / `Arena::restore_hp` (`shieldHealPct`), `Arena::skill_cooldown` (`skillCooldownPct`) và `data::skill` (`iCoolTime`, `iRange`, `iFlyRange`, `iSelectRange`).
- Kiểm chứng: `merge_from_ag.sh --apply` PASS (138/138 test Rust + **78/78 tank byte-diff `identical`** + bot diff `identical` trong 1m 43s). Chưa deploy VPS.

## 2026-12-18 — Allow Solo Ranked Bot-Fill for All Tiers (Disable Gold+ >=1300 Restriction)
- `src/ranked_queue.rs`:
  - Sửa `solo_bot_fill_allowed` luôn trả `true` cho mọi mức điểm (tắt giới hạn chặn điền bot từ mốc Vàng ≥ 1.300 điểm). Nếu có ≥ 2 người chơi thật cùng tìm trong thời gian chờ 15s thì vẫn ưu tiên ghép chung với nhau; nếu chỉ có 1 người tìm sau 15s thì tự điền bot 5v5 để không bị treo chờ mãi mãi.
- Kiểm chứng: `cargo test` PASS (139/139 test) + deploy gia tăng lên VPS.

## 2026-12-18 — Merge & Local Test Setup: Skin SSS Naruto Cửu Vĩ Lục Đạo V2 (`3004416`)
- Đã kiểm tra và gộp toàn bộ 17 file của skin **Naruto · Cửu Vĩ Lục Đạo V2 (SSS — ID `3004416`)** từ `D:\BANGBANG_RUST_AG` vào `D:\BANGBANG_RUST`:
  - `src/tank_skins.rs`: đăng ký `level-look:3004416` dành riêng cho Naruto (`10000044`), kèm test `kurama_is_naruto_only`.
  - `web_override/html5/kurama/`: `garage.webp` (48 khung 24 FPS), `atlas.webp` (36 khung trận + 6 hiệu ứng), `portrait.webp`, 4 icon kỹ năng (`b/e/k/r.webp`), `skin.js`.
  - `web_override/html5/{tank_level_evolution.js,m8_garage.js,m8_assets.js,m6_assets.js,m7_robo_hud.js,battle_view.js}` & `web_override/pick_tank.js`.
  - `tools/deploy_vps.sh`: chuẩn bị sẵn rule proxy nginx cho `/html5/kurama/.+` và 4 file JS mới (`m6_assets.js`, `m7_robo_hud.js`, `m8_assets.js`, `tank_level_evolution.js`) khi nào deploy VPS.
- Kiểm chứng: `node --check` 8/8 file JS OK; `merge_from_ag.sh --apply` PASS (139/139 test Rust trong 27.9s). Chưa deploy VPS.

## 2026-12-18 — Update Kurama SSS Skill Effects (`skills.webp`) & V2 Gara Portrait (`portrait.webp`) in Local
- Đã kiểm tra (`node --check` + khớp SHA-256 `skills.webp`) và gộp bộ hiệu ứng kỹ năng mới của **Naruto · Cửu Vĩ Lục Đạo SSS (`3004416`)**: `kurama/skills.webp`, `kurama/skin.js`, `battle_view.js`, `m6_assets.js`.
- Đã đồng bộ ảnh đại diện tĩnh `kurama/portrait.webp` sang bản V2 (khớp hoàn toàn với `kurama/garage.webp` động 48 khung 24 FPS trong Gara, ô chọn tank và phòng chờ).

## 2026-12-18 — Replace Kurama SSS Space & Skill E Projectile Sprites + Room Animation Fix
- `web_override/html5/kurama/skill_space.webp` (6 khung `172×172` = `1032×172`): vòng xoáy 9 đuôi lửa + Rasengan lõi xanh + 3 ngọc đen xoay cho cả lúc tụ lực Space (`case 8`) lẫn khi đạn Space (`318301`) bay.
- `web_override/html5/kurama/skill_e.webp` (2 hàng × 6 khung `180×224` = `1080×448`, tự lật trái/phải theo hướng bắn): Cáo Cửu Vĩ lửa lao tới (chuyển từ bóng lửa sang dạng 9 đuôi + vòng ngọc đen) cho đạn kỹ năng E (`318211`).
- `web_override/html5/kurama/skin.js` & `m6_assets.js`: nối & preload sẵn `spaceAtlas` + `skillEAtlas`, đồng thời bật animation 48 khung 24 FPS trong cả phòng chờ (`size >= 55`).

## 2026-12-18 — Ranked Leaderboard Real-time & Badge Icons + Remove Military Stats + Guild Leave/Active Skill Fixes
- **Real-time Ranked Leaderboard & Badge Icons** (`src/db.rs`, `src/ranked.rs`, `web_override/html5/m8_account_ui.js`):
  - Removed `LIMIT 100 ORDER BY tank_cnt DESC` bottleneck via `DbStore::list_all_public_hero_map()` (2-query fast loader with no cap) so every real player appears immediately on the Ranked leaderboard regardless of tank count.
  - Fixed `rank_type` from `sec.id` (`1..17`) to `sec.section_type` (`1..6`) so Bronze/Silver/Gold/Platinum/Diamond/Commander badge icons map 1:1 to `flow.sectionIcon1..6`, and set `rank_name` to `sec.name`.
  - Disabled stale client cache reuse for `leaderboard` / `ownRank` queries so opening/switching tabs always fetches live data.
- **Remove Military Rank (`Quân Hàm`) Stat Bonuses** (`src/ws_adapter.rs`, `web_override/html5/m81_military.js`, `web_override/html5/m8_account_ui.js`, `tests/html5_protocol_tests.rs`):
  - Stripped `military_star` (`0`) and `military` from human combat loadouts in `launch_battle_for_room` (zero HP/ATK/Armor/Pen/CDR bonus in battle while preserving visual Quân Hàm badge/stars).
  - Updated Quân Hàm UI (`m81_military.js`) and Profile (`m8_account_ui.js`) to show `+0` / `0,0%` and remove the military stat table.
- **Guild Leave Cleanup & Active Skill Learning** (`src/guilds.rs`, `src/player_loadout.rs`, `web_override/html5/m81343_guild_skills.js`, `web_override/html5/m8_account_ui.js`):
  - Added `clear_member_guild_skills()` on `leave_guild`, `C_GUILD_KICK`, and `join_member_tx` to wipe `learned`, `slots`, and `worlds.state["guild_build"]`; filtered stale unresearched slots in `guild_snapshot_packets` and disabled stale `worlds.state["guild_build"]` fallback in `player_loadout.rs` when `guild_members` exists.
  - Removed legacy `nCharLevelMin` (Lv.11–18) lock in `C_GUILD_LEARN`, `m81343_guild_skills.js`, and `m8_account_ui.js` so members can learn any researched active Guild skill (`Tán Xạ`, `Mưa Sương`, `Khiên Thép`, etc.) immediately.
- **Verification**: `tools/parallel/merge_from_ag.sh --apply` — 141/141 tests passed (including 2 new regression tests in `ranked.rs` & `guilds.rs` and full E2E `html5_protocol_tests`), merged into `D:\BANGBANG_RUST`.

## 2026-12-18 — Server-Backed Cumulative Login Days & Growth Quest State Sync
- **Server (`src/preview_proxy.rs`)**:
  - Added `vn_today_ymd()` (UTC+7 Vietnam date) and `touch_and_load_event_state()` storing deduplicated login dates in `settings["events_login_days:<pid>"]`, with automatic migration preserving existing `newbie:*` claims so players who claimed Day 1 earlier immediately advance to Day 2 today.
  - Updated `GET /api/events/state` to return `{ success, claimed, login_days, today }` and `POST /api/events/claim` to enforce `login_days >= req_day` for `newbie` and return updated `claimed` + `login_days`.
- **Client (`web_override/html5/fvn_events.js`)**:
  - Replaced `localStorage`-only tracking (`getClaimedGrowth`, `getClaimedNewbie`, `getSignedDays().size`) with live server-backed `loadEventsState()` synced on lobby login, account switch, and opening `growth` / `newbie` panels.
  - Auto-selects the next claimable Newbie milestone and updates tab notification badges accurately from server state.
- **Verification**: `tools/parallel/merge_from_ag.sh --apply` — 142/142 tests passed (including `event_login_days_persists_across_days_and_migrates_claimed_newbie`), merged into `D:\BANGBANG_RUST`.

## 2026-12-18 — Zero Ctrl+Shift+R Cache-Busting & Battle Halo Loading Fix
- **Root Cause on VPS**:
  1. `www/html5/index.html` has `<script type="importmap" id="m813-runtime-importmap">` pinning `m83_battle_halo.js`, `m812_halos.js`, `fvn_events.js`, etc. to hardcoded `?v=bb43-local4-6`.
  2. VPS nginx bypassed cache only on `^/html5/...` while the live site runs at root `/` (`bangbang43.space/m83_battle_halo.js`), causing Cloudflare to cache old `m83_battle_halo.js` and custom halo battle atlases for 4 hours (`max-age=14400`) and browsers for 30 days (`immutable`), failing `binding.custom` or SHA-256 verification in battle.
- **Permanent Fix (`src/preview_proxy.rs`, `web_override/html5/m83_battle_halo.js`, `m8_ui.js`, `m8_account_ui.js`)**:
  - Added `rewrite_index_override_versions()` to auto-compute per-file SHA-256 hashes (`?v=ov-<10hex>`) for every `web_override/html5/*.js` and dynamically rewrite `m813-runtime-importmap`, `modulepreload`, and `fvn_events.js` script tags inside `index.html` (which always sends `Cache-Control: no-store`).
  - Added `versioned_halo_url()` appending `?v=<sha12>` to all custom halo atlas PNG URLs in `m812_halo_catalog.json` & `m83_battle_halo_catalog.json`.
  - Updated `m83_battle_halo.js` to fetch `./m83_battle_halo_catalog.json?v=bb43-halo-2` with `{ cache: 'no-store' }` and removed hardcoded `?v=3/4/5` imports in `m8_ui.js` / `m8_account_ui.js`.
  - Upgraded `Cache-Control` in `preview_proxy.rs` to `no-store, no-cache, must-revalidate, max-age=0` for unversioned overrides & catalogs, and `public, max-age=31536000, immutable` for `?v=ov-` / content-hashed PNGs.
- **Verification**: 142/142 tests passed, merged via `tools/parallel/merge_from_ag.sh --apply`.

## 2026-12-18 — Fix giữ đủ thành viên phòng Đội Xếp Hạng (5 người) sau trận (local)
- **Nguyên nhân**:
  1. `restore_ranked_post_match_room` trước đây chỉ khôi phục từng người một khi bấm `Về phòng`: chủ phòng bấm trước bị rơi vào phòng mới `1/5` (thiếu thành viên), thành viên bấm trước lại chiếm quyền chủ phòng, hoặc nếu `room_of_player` bị clear / trận kết thúc đã set `RoomStatus::Finished` thì thành viên bị rơi vào nhánh `None` → gửi `S1017` đá ra sảnh.
  2. `broadcast_hall_rooms` / `broadcast_online_presence` / `rank_tick` không bỏ qua phòng `RoomStatus::Finished`, nên khi chủ phòng rời trận trước, các thành viên đang xem bảng tổng kết bị đẩy `S60007` của phòng trận cũ (`phase="waiting"`, `ranked_team=false`).
  3. `C_EXIT_BATTLE_END` trước đây gửi `S1700` trước `S60007`, làm client chuyển sang màn hình `room` khi `multiplayer.room` vẫn giữ phòng trận cũ.
- **Đã sửa** (`src/ranked_queue.rs`, `src/lobby.rs`, `src/ws_adapter.rs`, `tests/html5_protocol_tests.rs`):
  - Lưu `party_host_id` & `party_name` theo `QueueEntry` và `PartyReturnMeta` + `pending_return` + `in_postmatch` trong `RankedReturnStore`.
  - Khi người đầu tiên của tổ đội bấm `Về phòng`, khôi phục nguyên phòng Đội Xếp Hạng 5 người (`mode=9`, giữ đúng chủ đội gốc) và giữ chỗ sẵn cho toàn bộ thành viên còn online trong tổ đội; thành viên vẫn xem bảng tổng kết bình thường (không bị đẩy `S1700` sớm), khi bấm `Về phòng` sẽ vào đúng phòng đó cùng chủ phòng, gửi `S60007` trước `S1700`.
  - Bổ sung `LobbyManager::set_room_host`, chặn `rank_queue` khi còn đồng đội ở màn kết quả, bỏ qua broadcast tới peer ở `RoomStatus::Finished`/`in_postmatch`, giữ nguyên hành vi solo `Gia Nhập Nhanh` về sảnh XH.
- **Kiểm tra**: 144/144 test pass (gồm unit test `ranked_party_post_match_preserves_all_members_and_original_host` + E2E 2 client WS `ranked_party_two_clients_return_to_same_team_room_after_match`). Chưa deploy VPS.

## 2026-12-18 — Fix Dark Knight (10000030) skill E tàng hình & số CD 9007199 (local)
- **Nguyên nhân**:
  1. `src/engine/kits/darkknight.rs` (port 1:1 từ Python cũ) gọi `ar.remove_buff(id, 305202, now, false)` mỗi khi bắn/dùng chiêu (`slot != 1`), làm bắn thường cũng mất tàng hình 5s của chiêu E (mất luôn +25% tốc & xuyên 25% giáp).
  2. Khi E đang tàng hình, server gán `cooldowns[1] = i64::MAX` (chờ hết tàng hình mới bắt đầu hồi 8s) và gửi thẳng `i64::MAX` qua `S1572`, client `combat_state.js` kẹp về `Number.MAX_SAFE_INTEGER` (`9007199254740991`) và `m7_robo_hud.js` hiển thị `9007199...` tràn khỏi ô E.
- **Đã sửa** (chỉ chỉnh riêng Dark Knight + guard HUD, giữ nguyên nhặt phẩm tàng hình `30105` trên map bắn là mất):
  - `src/engine/kits/darkknight.rs`: Bỏ xóa buff `305202` khi bắn/dùng chiêu; trong `cooldown()` gửi `0` trên wire khi `raw == i64::MAX` (buff `305204` vẫn khóa ô E bằng icon cấm đỏ, hết 5s tàng hình mới bắt đầu đếm ngược 8s). Bổ sung unit test `dark_knight_e_stealth_persists_when_shooting_and_hides_sentinel_cd`.
  - `web_override/html5/m7_robo_hud.js`: Ẩn chữ & vòng quay CD khi `remainingMs >= 86_400_000` (sentinel CD tạm dừng).
- **Kiểm tra**: 145/145 test pass + `node --check m7_robo_hud.js` OK (lưu ý `10000030` cố ý khác hành vi Python gốc theo yêu cầu gameplay của user). Chưa deploy VPS.

## 2026-12-18 — Fix character EXP overflow (146%–149% không lên cấp) & live S85 level/EXP sync
- **Nguyên nhân**:
  1. `pve::sweep_stage_v2` (Càn Quét Phó Bản) cộng thẳng `ws["exp"] = prev_exp + exp_gained` vào `worlds.state` mà không qua bảng cấp `CharLevelTemplate_table`, làm EXP vượt >100% (VD: `Lv.12 10170/6800 (149%)`) mà không tự tăng cấp.
  2. `match_rewards::level_update_packets` (`S85` field `28: level`, `29: exp`) chưa được gửi sau trận (`ws_adapter.rs` `EngineSettled`) hoặc sau càn quét PvE (`preview_proxy.rs` `/api/pve/sweep`), nên thanh cấp/EXP ngoài sảnh không cập nhật trực tiếp.
- **Sửa đổi**:
  - `src/pve.rs`: `sweep_stage_v2` gọi `match_rewards::apply_character_exp(c, profile_id, exp_gained)` để tự cộng dồn và lên nhiều cấp đúng bảng `CharLevelTemplate_table`, trả thêm `newLevel`/`newExp`/`leveledUp`.
  - `src/preview_proxy.rs`: `/api/pve/sweep` đẩy live `S85` (level/EXP), `S1039` (tiền), `S1027` (thể lực), `S1100` (túi đồ) cho client đang online.
  - `src/ws_adapter.rs`: đẩy live `S85` sau khi kết thúc trận (`EngineSettled`) và gọi `apply_character_exp(c, pid, 0)` ở `C_ENTER` khi đăng nhập để tự động sửa các tài khoản đã bị tràn EXP trước đó (VD: `Lv.12 10170/6800` → `Lv.13 3370/8300`).
  - `src/match_rewards.rs`: `apply_character_exp` bỏ qua `UPDATE worlds` nếu `gain == 0` và không tràn EXP; thêm unit test `character_exp_rolls_over_levels_and_auto_heals_overflow`.
- **Kiểm tra**: Toàn bộ 146 bài test Rust đạt (`146 passed, 0 failed, 7 ignored`).

## 2026-12-18 — Profile Chủ Chiến lên hàng đầu + Bảng XH Thường & Bảng XH Tank hiện skin & vòng sáng động như Gara
- **Profile (`XEM NHÂN VẬT`)**:
  - `src/preview_proxy.rs` (`observechar.php`): sắp xếp tank **Chủ Chiến** (`(ext_flag & 2) != 0` → fallback `selected_tank_uuid` / `tank_id`) lên vị trí đầu tiên (`index 0`), trả kèm `is_primary`, `ext_flag`, `char_maintank*`, `halo_id`.
  - `web_override/html5/m84_profile.js`: luôn đưa Chủ Chiến lên hàng đầu, tự chọn mặc định khi đổi hồ sơ, gắn nhãn `Chủ chiến` gọn và render tank + vòng sáng 2 lớp (`haloBehindBody: false`) giống hệt Gara.
- **Bảng XH Thường (`X.HẠNG` & `QUÂN HÀM`)**:
  - `src/db.rs` (`list_all_public_hero_rows_with_tank_cnt`): lấy đúng tank **Chủ Chiến** (`ext_flag & 2 != 0`) cùng `level`, `external_id` (skin) và `halo_id` (vòng sáng) thực tế thay vì luôn lấy tank mặc định đầu tiên (`ordinal = 0`); đồng bộ `char_avatar` từ `cosmetic_shop_profile`.
  - `web_override/html5/m81_profile.js` & `web_override/login_sky.css`: hiển thị tank + skin + vòng sáng 2 lớp (`haloBehindBody: false`, `size: 218`) ở phía trước trên bục (`z-index: 2`) và đẩy avatar nhân vật gọn sang phía sau bên phải (`z-index: 1`) để không che tank và vòng sáng.
- **Bảng XH Tank (`TANK`)**:
  - `src/db.rs` (`list_mastery_tanks_catalog` & `tank_mastery_leaderboard`): đọc thêm `level`, `external_id` (skin) và `halo_id` (vòng sáng) từ `garage` của người chơi Top 1 cho từng tank (`top1Level`, `top1ExternalId`, `top1HaloId`).
  - `web_override/html5/m82_leaderboard.js` & `web_override/login_sky.css`: bỏ `clearEffect: true` và vòng CSS giả `.bb-tm-ring`, render từng ô tank bằng skin + cấp + vòng sáng động thật của Top 1 (`animate: true, haloBehindBody: false`) giống hệt Gara.
- **Kiểm tra**: `node --check` 3 file JS đạt; toàn bộ **147/147** bài test Rust đạt (`0 failed, 7 ignored`, bao gồm test mới `leaderboard_uses_primary_tank_and_mastery_top1_skin_and_halo`).

## 2026-12-18 — Fix chat thế giới / người ngoài trận lọt vào khung chat trong trận
- **Nguyên nhân**: `web_override/html5/battle_view.js` (`attachBattleChatBus`) chỉ lọc `m.channel === 'system'` nên mọi tin nhắn `world` (Thế Giới), `guild`, `whisper` từ `fvnChatBus` đều bị đẩy vào `battleChatLog` trong trận đấu.
- **Sửa đổi**: `web_override/html5/battle_view.js` chỉ nhận kênh `room` / `team`, đối chiếu đúng `roomId` phòng hiện tại và bắt buộc người gửi phải thuộc danh sách `combat.actors` trong trận đấu hiện tại (`fromProfileId` / `accountId` / tên).
- **Kiểm tra**: `node --check battle_view.js` đạt; đồng bộ sang `D:\BANGBANG_RUST\web_override\html5\battle_view.js`, server local tự cập nhật hash `?v=ov-...` trong `importmap`.

## 2026-12-18 — Banner quảng cáo Discord chạy chữ định kỳ ngoài sảnh
- Cắt gọn ảnh banner khung vàng xanh trong suốt thành `web_override/promo_banner.webp` (`984×165`, WebP RGBA).
- Thêm hiệu ứng & trình chạy chữ quảng cáo Discord trong `web_override/ui_polish.css` và `web_override/ui_polish.js`:
  - Hiển thị gọn ở vùng trời phía trên chính giữa sảnh, tự ẩn khi vào trận / màn đăng nhập / có thông báo admin.
  - Chu kỳ **60 giây (1 phút) / lần**, mỗi lượt chạy mượt **14 giây** (lượt đầu xuất hiện sau 5 giây khi vào sảnh), xoay vòng 3 nội dung mời vào Discord báo lỗi & nhận Giftcode.
  - Hiệu ứng trượt bật nhẹ khi xuất hiện, ánh sáng viền vàng dịu, vệt sáng lướt qua khung kính, sao lấp lánh 2 bên, chữ chạy mượt mờ 2 đầu khung, rê chuột tạm dừng để bấm mở link Discord (`https://discord.gg/4USNuXh5R`) và có nút `×` ẩn nhanh.
- Kiểm tra: `node --check ui_polish.js` đạt; đồng bộ sang `D:\BANGBANG_RUST\web_override\`, kiểm tra HTTP 200 cả 3 asset trên local.

## 2026-12-18 — Fix Trứng Tank Ngẫu Nhiên & Vé Quay 777 rơi vào tab Nguyên Liệu và lỗi không mở được trứng
- **Nguyên nhân**:
  1. `match_rewards::container_for` (khi nhận thưởng trận / đổi quà sự kiện) và nhánh fallback của `gacha::open_box_atomic` trả về container `3` (`NGUYÊN LIỆU`) cho các item tuỳ biến chưa có trong `client_ItemTemplate_table` như `2019999` (`Trứng Tank Ngẫu Nhiên`) và `2003171` (`Vé Quay 777`).
  2. `gacha::open_box_atomic` chỉ kiểm tra và trừ trứng ở container `2` (`VP`), nên trứng đang nằm ở container `3` báo lỗi `"Không đủ số lượng Trứng/Hộp trong Túi để mở."`.
- **Sửa đổi**:
  - `src/py_storage.rs`: thêm `must_be_vp_container`, `normalize_misplaced_in_map`, `normalize_misplaced_bag_items` để tự động chuyển toàn bộ Trứng Tank Ngẫu Nhiên (`2019999`), Trứng Tank (`raw_boxes`) và Vé Quay 777 (`2003171`) lỡ nằm ở ngăn `3` (`NGUYÊN LIỆU`) về ngăn `2` (`VP`).
  - `src/match_rewards.rs`, `src/progression.rs`, `src/gacha.rs`: ép các vật phẩm trên luôn vào ngăn `2` (`VP`); `open_box_atomic` tự chuẩn hóa ngăn `3 → 2` ngay trước khi mở nên trứng nằm sẵn ở `NGUYÊN LIỆU` vẫn mở thành công ngay lập tức.
  - `src/ws_adapter.rs`: gọi `normalize_misplaced_bag_items` lúc đăng nhập (`C_ENTER`) để tự sửa tài khoản cũ (như `IZ9`).
- **Kiểm tra**: unit test mới `mystery_egg_in_material_bag_auto_migrates_to_vp_and_opens` cùng toàn bộ 136 lib tests đạt (`0 failed, 7 ignored`).

## 2026-12-18 — Sửa UI bán vật phẩm nhỏ gọn nút 3D + chuyển toàn bộ tiền bán ra thành Bạc
- **Backend** (`src/boosters.rs`):
  - `build_economy_quote` (`sell` / `dismantle`): chuyển `currency: "silver"`, đơn giá **100 Bạc / đơn vị** (bán vật phẩm/nguyên liệu) và **1.000 Bạc / trợ thủ** (tách trợ thủ).
  - `handle_economy_request` (`apply`): cộng tiền vào **`wallet[1]` (Bạc)** thay vì `wallet[0]` (Xu Vàng), đẩy `S1039` cập nhật ví Bạc trực tiếp.
  - Thêm unit test `sell_item_credits_silver_not_cash` xác nhận Xu Vàng & Xu Khóa không đổi, Bạc tăng đúng `qty * 100`.
- **Frontend** (`web_override/html5/m81332_economy_protocol.js`, `m81332_economy_ui.js`, `m81332_economy.css`):
  - Cập nhật validator `validQuote` hỗ trợ `currency: "silver"` (giữ tương thích ngược `"cash"`).
  - Thiết kế lại hộp thoại bán vật phẩm nhỏ gọn (`max-width: 372px`), khung kính xanh Bang Bang, tiêu đề nổi + nút đóng `×` tròn 3D, bộ chỉnh số lượng 3D (`−`, ô số, `+`, `Tất cả`) cập nhật tổng Bạc tức thì, và toàn bộ nút bấm 3D bóng nổi (`Bán ngay` vàng cam, `Xác nhận bán` xanh lá, `Chọn lại` xanh dương, `Hủy` đỏ).
- **Kiểm tra**: `node --check` 2 file JS đạt; unit test `sell_item_credits_silver_not_cash` đạt.

## 2026-12-18 — Chế độ chọn bán nhiều vật phẩm cùng lúc + mở rộng thêm 2 trang túi đồ (3 trang = 135 ô)
- **Mở rộng túi đồ (+2 trang → 3 trang = 135 ô cho cả VP và Nguyên liệu)**:
  - `web_override/html5/m8_account_ui.js` (`inventoryPage`): nâng sức chứa tối thiểu ngăn `2` (`VP`) và ngăn `3` (`NGUYÊN LIỆU`) từ `45` (1 trang) lên `135` (3 trang `1/3`, `2/3`, `3/3`).
  - `src/inventory_actions.rs`, `src/login_frames.rs`, `src/match_rewards.rs`: nâng `grocery_capacity` mặc định lên `135` (`grocery_add = 90`) để di chuyển/kéo thả mượt trên cả 3 trang.
- **Chọn bán nhiều vật phẩm cùng lúc**:
  - `web_override/html5/m8_account_ui.js` & `web_override/ui_polish.css`: bấm **`BÁN VP`** chuyển sang chế độ chọn nhiều; bấm lần lượt các ô cần bán (kể cả qua nhiều trang) sẽ sáng viền vàng + dấu tick `✓`, kèm thanh xác nhận nhỏ gọn (`Đã chọn N ô`, nút 3D **`Bán (N)`** và **`Hủy`**).
  - `web_override/html5/m81332_economy_ui.js` & `m81332_economy.css`: hỗ trợ số lượng riêng từng món (`quantities` Map, mặc định chọn cả chồng khi bán nhiều món, kèm nút `− / +` mini từng dòng), cộng tổng Bạc trực tiếp và bán tất cả trong 1 giao dịch nguyên tử `C60004`.
- **Kiểm tra**: `node --check` đạt; toàn bộ 137/137 lib tests đạt (`0 failed, 7 ignored`).


## 2026-12-18 — Đổi nút Zalo trang Login sang Fanpage Facebook (asset 3D đồng bộ 100%)
- **Asset mới**: vẽ lại `web_override/out/16_btn_fanpage.png` (`376×111` RGBA, supersample 2× LANCZOS) đồng bộ 100% style bóng 3D kẹo với `09_btn_tai_client.png` và `11_btn_discord.png` (viền xanh dương sáng, điểm chói góc trên trái, huy hiệu chữ `f` trắng tròn, chữ `Tham gia / Fanpage` và mũi tên `>`).
- **Trang Login** (`web_override/login_sky.js`):
  - Xóa nút `Tham gia Zalo` (`16_btn_zalo.png`), thay bằng nút `Tham gia Fanpage` (`16_btn_fanpage.png?v=1`) trỏ thẳng tới `https://www.facebook.com/profile.php?id=61597325213662`.
  - Cập nhật nội dung modal "Quên mật khẩu?" từ `Discord hoặc Zalo` sang `Discord hoặc Fanpage`.
- **Kiểm tra**: `node --check` đạt; kiểm tra thực tế trên Chrome tại `http://127.0.0.1:8080/html5/` xác nhận hiển thị sắc nét cả 3 nút (`Tải Client`, `Tham gia Discord`, `Tham gia Fanpage`), `zaloCount === 0`, đúng link Facebook và `0` lỗi console.


## 2026-12-18 — Kiểm tra toàn bộ 96 tank & fix triệt để mọi lỗi tank/skin bị tàng hình (Gara + trong trận)
- **Nguyên nhân đã phát hiện**:
  1. **Tranh chấp DOM node trong Skin Gallery (`m8_garage.js`)**: 41 thẻ skin trùng `externalId` dùng chung key cache `this.portraits`, khiến thẻ thứ 2 kéo mất node ảnh của thẻ thứ 1 → bệ xanh trống trơn (đúng lỗi `Thạch Sanh 2` bị tàng hình).
  2. **Bảng tiến hóa cấp tank (`tank_level_evolution.js` & `src/tank_skins.rs`)**:
     - 13 tank dùng `base` externalId không tồn tại trong HUD & battle catalog (`Groot 483→833`, `Minion 10504→10711`, `Thạch Sanh 452→453`, `Na Tra 641→642`, `Gia Cát Lượng 661→662`, `Natsu 721→722`, `Kirito 781→782`, `Tư Mã Ý 867→868`, `Ngưu Ma Vương 823→824`, `Hỏa Thần 870→871`, `Hikari 864→865`, `Thạch Thần 880→881`, `Tsubasa 886→887`).
     - 15 tank trùng `lv4 == lv5` dù có sẵn hình bậc II hợp lệ (`Thạch Sanh 454/455`, `Người Sói 244/245`, `Lữ Bố 574/575`, `Kaneki 584/585`, `Zoro 594/595`, `Thủy Tinh 614/615`, `Doraemon 624/625`, `Doctor Strange 652/653`, `Kurumi 772/773`, `Hoa Mộc Lan 812/813`, `Sniper 818/819`, `Elsa 862/863`, `Chu Du 890/891`, `Night Wing 896/897`, `Daredevil 899/900`), cộng các tank 1 hình thái (`10000116..10000121`) sinh thẻ lặp.
  3. **Skin lỗi catalog (`m85_tank_ui.js`)**: `Fire Dance (Điêu Thuyền)` (`2907415`) dùng `candidate.externalId = 10701` (rỗng) thay vì `definition.externalId = 3007415`; 2 skin chưa có asset (`Xe Bí Ngô II 10701`, `Xạ Thủ Bóng Đêm 10648`) hiện thẻ rỗng khi chưa sở hữu.
  4. **Lưới an toàn trong trận (`tank_appearance.js`, `m6_assets.js`)**: nếu `externalId` bị hỏng/cũ trong DB hoặc buff biến hình type 55 trỏ tới ID thiếu (vd buff `410111 → 10721`), `actorAppearance` trả về `null` làm tank tàng hình hoàn toàn.
- **Đã sửa & đồng bộ**:
  - `web_override/html5/tank_level_evolution.js`, `m8_garage.js`, `m85_tank_ui.js`, `m8_assets.js`, `tank_appearance.js`, `m6_assets.js`.
  - `src/tank_skins.rs` (đồng bộ `EVOLUTION_RULES`, thêm `sanitize_external_id` + unit test `evolution_rules_have_no_duplicate_or_known_broken_externals`), `src/db.rs` (tự động sanitize `external_id` hỏng cũ khi đọc DB), `src/lobby.rs` (bot fallback an toàn).
- **Kiểm tra**: `node --check` 6/6 file JS đạt; `cargo test --lib` đạt **138/138** (`0 failed, 7 ignored`); quét trực tiếp trên Chrome toàn bộ **96 tank × 6 cấp + 415 thẻ skin**: `missingHudCount = 0`, `missingBattleCount = 0`, `dupLevelLooksCount = 0`, `legacyFailuresCount = 0`, `buff410111Visible = true`, `all96SceneDepsSupported = true`; chụp kiểm tra trực quan Gara **Thạch Sanh / Thạch Sanh 2 / Thạch Sanh 3** hiển thị đủ cả 3 hình.


## 2026-12-18 — Chuyển Thông Báo Toàn Server của Admin sang chạy trên dải banner vàng chữ chạy
- **Frontend**:
  - `web_override/html5/fvn_events.js` (`handleServerAnnouncement`): chuyển banner thông báo Admin sang dùng chung khung `promo_banner.webp?v=2` + hiệu ứng ánh sáng/lấp lánh + chữ chạy marquee mượt theo độ dài câu (`THÔNG BÁO ADMIN` nhãn đỏ-vàng 3D), giữ nguyên âm thanh chuông báo, không có nút `×`, không chặn click (`pointer-events: none`), tự tạm ẩn quảng cáo Discord khi Admin phát thông báo để không chồng lên nhau.
  - `web_override/ui_polish.css`: thêm style `.bb-srv-notify.bb-promo-ticker.is-admin` (`z-index: 2147482500`, lặp marquee suốt thời lượng Admin cấu hình, hiển thị xuyên suốt Sảnh, Phòng & Trong Trận).
- **Kiểm tra**: `node --check` đạt; kiểm tra thực tế trên Chrome tại `http://127.0.0.1:8080/html5/` xác nhận `promoBefore: true -> promoAfter: false`, banner Admin hiển thị chuẩn giữa màn hình, `0` lỗi console.
- **Fix bổ sung SSE phía Rust (`src/chat.rs`, `src/admin_center.rs`, `src/preview_proxy.rs`)**:
  - Trước đó `/api/chat/stream` chưa phát `event: announcement` trong vòng lặp SSE và gói `init` gửi chuỗi thô thay vì object `{ id, text, durationSec, sound, expiresMs }`.
  - Đã thêm `ServerAnnouncement` + `set_announcement_full` / `get_active_announcement` trong `src/chat.rs` (kèm unit test `server_announcement_lifecycle_tracks_seq_and_clear`), nối `admin_center.rs` và phát `event: announcement` theo thời gian thực qua `/api/chat/stream` (kể cả khi tắt hoặc hết hạn).
  - Kiểm thử end-to-end thật (`POST /api/admin-center/broadcast` → SSE → tự bật trên Chrome, `POST /api/admin-center/broadcast/clear` → tự tắt ngay), `0` lỗi console.


## 2026-12-18 — Deploy toàn bộ thay đổi mới nhất lên VPS (`bangbang43.space`)
- **Pre-check**: `cargo test --lib` tại `D:\BANGBANG_RUST` đạt **139/139** (`0 failed, 7 ignored`).
- **Triển khai**:
  - Cập nhật `tools/deploy_vps.sh` bổ sung đầy đủ 8 file HTML5 override mới vào block proxy nginx (`m81332_economy.{css,protocol.js,ui.js}`, `m81_profile.js`, `m82_leaderboard.js`, `m84_profile.js`, `m85_tank_ui.js`, `tank_appearance.js`).
  - Upload `web_override/out/16_btn_fanpage.png` + 38 file thay đổi (Rust + `web_override`), backup nóng DB VPS (`bangbang_pre_deploy_20261218_175346.sqlite3`), build release & restart `bangbang.service`, reload `nginx`.
- **Xác minh thực tế trên `https://bangbang43.space`**: `bangbang.service` & `nginx` đều `active`; 14/14 route công khai mới (`16_btn_fanpage.png`, `promo_banner.webp`, `login_sky.js`, `ui_polish.*`, `tank_appearance.js`, `m85_tank_ui.js`, `m81332_economy.*`, `m82_leaderboard.js`, `m84_profile.js`, `fvn_events.js`) trả **HTTPS 200** và đúng nội dung override mới.


## 2026-12-18 — Fix lag / đơ trình duyệt khi mở Bảng Anh Hùng (tab TANK / QUÂN HÀM) & Hồ Sơ + deploy VPS (2s)
- **Nguyên nhân**:
  1. Tab **TANK** (`web_override/html5/m82_leaderboard.js`) tạo cùng lúc **96 portrait có `animate: true`** cho toàn bộ danh sách 96 tank, khởi chạy hàng chục player Ruffle/SWF WebAssembly + 96 vòng `requestAnimationFrame` cùng lúc.
  2. `m8_account_ui.js` (`render` / `dispose`) và `m84_profile.js` thay DOM (`replaceChildren` / `node.remove`) mà không gọi `.dispose()` trên `.m8-portrait`, làm rò rỉ vĩnh viễn Ruffle players & animation loops mỗi lần đổi tab hoặc bấm dòng → đơ trình duyệt.
- **Đã sửa & deploy VPS (`2s`, không cần restart server)**:
  - `m82_leaderboard.js`: chỉ chạy animation cho **1 tank đang chọn** (`animate: isSelected, preferNative: false`), các ô thumbnail 90px còn lại dùng ảnh tĩnh + `loading="lazy"`.
  - `m8_account_ui.js`: luôn gọi `p.dispose?.()` cho toàn bộ `.m8-portrait` cũ trước `replaceChildren` và khi đóng modal `dispose()`.
  - `m84_profile.js` & `m81_profile.js`: dọn `.dispose()` khi cuộn danh sách tank Hồ Sơ, thumbnail 60px dùng `animate: false`, preview lớn dùng `preferNative: false` (sprite HTML5 24 FPS mượt thay vì khởi tạo Ruffle WASM mỗi lần click dòng).


## 2026-12-18 — Fix nguyên liệu nâng tank & chip/đá nâng trợ thủ rơi nhầm tab VP (container 2) + tự động chuyển về tab Nguyên Liệu (container 3)
- **Nguyên nhân**:
  - `admin_center.rs` (thêm vật phẩm vào Shop) mặc định `containerType = 2`, và `db.rs::buy_shop_offer` tin `offer.container_type > 0` trước khi tra `client_ItemTemplate_table.nContType`, khiến nguyên liệu nâng tank (`3000001..3000006`, đá, sao, mảnh...) và chip/tinh thể/dung dịch/đá trợ thủ (`3700001..`, `3800001..`, `3900001..`, `4000001`) mua từ Shop rơi vào tab **VP (`2`)**.
  - `boosters.rs` chỉ đọc chip & nguyên liệu nâng trợ thủ từ tab **NGUYÊN LIỆU (`3`)**, nên không nâng cấp trợ thủ được khi nguyên liệu bị kẹt ở tab `VP`.
- **Đã sửa (local — chưa restart VPS)**:
  - `src/py_storage.rs`: thêm `canonical_item_container(conn, item_id, fallback)` (tra chuẩn `client_ItemTemplate_table.nContType`, giữ nguyên Trứng Tank `2019999` / Vé Quay `2003171` / Rương mở được ở tab `2`, Phiếu Skin SSS `3000952` & toàn bộ nguyên liệu tank/trợ thủ ở tab `3`). Nâng cấp `normalize_misplaced_bag_items` tự động sửa **2 chiều** khi đăng nhập (`C_ENTER`): rương/trứng/vé quay bị nhầm ở `3 → 2`, và toàn bộ nguyên liệu tank/trợ thủ bị kẹt ở `2 → 3`.
  - `src/db.rs` (`buy_shop_offer`), `src/admin_center.rs` (thêm/bulk-add Shop), `src/progression.rs` (`grant_item`), `src/gacha.rs` (`open_box_atomic`): đều dùng `canonical_item_container` thống nhất.
  - `src/boosters.rs`: tự chạy `normalize_misplaced_bag_items` trước các thao tác cho ăn / nâng bậc / tăng sao / chuyển đổi trợ thủ và đồng bộ `S1100` cho cả container `[2, 3, 5]`.
- **Kiểm tra**: thêm unit test `normalize_misplaced_bag_items_sorts_materials_to_3_and_eggs_to_2`; toàn bộ **140/140** lib tests đạt (`0 failed, 7 ignored`); đã build bản release local và khởi động server local `http://127.0.0.1:8080/`.
- **Deploy VPS (`bangbang43.space`)**: tải 6 file Rust (`py_storage.rs`, `db.rs`, `admin_center.rs`, `progression.rs`, `gacha.rs`, `boosters.rs`), backup nóng DB `bangbang_pre_deploy_20261218_190722.sqlite3`, build release + restart `bangbang.service` thành công (`active`, `HEALTH_OK 200 /html5/`).

## 2026-12-19 — Mobile performance, Gift Code keyboard, original snowy lobby HUD & Thach Sanh Space wall-pierce
- Fixed Thạch Sanh Space-enhanced arrows (`338311` Xuyên Tâm Tiễn) in `src/engine/kits/thachsanh.rs` (`through_walls: true`, skipping inner wall stop in `flight()`) while keeping normal arrows (`338100`) blocked by walls; added unit test (`141 passed, 0 failed`).
- Fixed mobile virtual keyboard dismissal on Gift Code / event modal inputs in `web_override/html5/fvn_events.js` (`rescaleModalViewport()` in place instead of `renderModal()` destroying DOM on `resize`).
- Restored original snowy glossy lobby bottom HUD bar on mobile (`web_override/mobile_hud.css`, `web_override/mobile_hud.js`).
- Integrated mobile battle optimizations (`web_override/mobile_hud.js`, `battle_loading.js`, `html5/battle_input.js`, `html5/battle_view.js`, `html5/m6_assets.js`, `html5/m7_robo_hud.js`, `html5/m8_assets.js`) eliminating forced synchronous layouts (`getBoundingClientRect` / `getClientRects` → 0/3s), background loading canvas loop, and ~77% DOM mutations; added `battle_input` to `tools/deploy_vps.sh` nginx proxy rules.

### 2026-12-19 — Deploy VPS (assets-only, 0 downtime): Mobile MOBA HUD, Custom Layout Editor & Crowded-Fight Target Lock
- **Merged AG -> Main (`merge_from_ag.sh --apply`) & Deployed (`tools/deploy_vps.sh`, 2s, ZERO Rust rebuild / ZERO restart)**:
  - `web_override/mobile_hud.js`
  - `web_override/mobile_hud.css`
  - `web_override/html5/battle_input.js`
- **Changes live on `https://bangbang43.space`**:
  - Floating dynamic left-corner joystick (`.bb-mob-joy-zone`), compact attack button (`74x74`), circular `✕` cancel button, respawn banner repositioned near HP bar.
  - Dedicated 3D `📱 Mobile` tab in Settings + full-screen drag-and-drop Custom HUD Layout Editor (`localStorage`, live real-time CSS updates without reload).
  - Wild Rift MOBA aiming & crowded-fight target lock: 5-slot stable concentric portrait arc (`.bb-mob-tlock`), locked-target priority for both basic attacks and point/selected skills (`forcedTargetId` in `BattleInput.sendCast`), clean click-to-shoot preservation for direct canvas taps.
- **Verified**: `node --check` passed; 4/4 live HTTPS asset checks `200 OK` with `no-store` cache headers and updated markers confirmed.

### 2026-12-19 — Deploy VPS (assets-only, 0 downtime): Fix Mobile Cooldown Display & OOM/Auto-Reload Prevention
- **Merged AG -> Main (`merge_from_ag.sh --apply`) & Deployed (`tools/deploy_vps.sh`, 2s, ZERO Rust rebuild / ZERO restart)**:
  - `web_override/mobile_hud.css`
  - `web_override/mobile_hud.js`
  - `web_override/anti_devtools.js`
  - `web_override/html5/m6_assets.js`
  - `web_override/html5/battle_view.js`
- **Changes live on `https://bangbang43.space`**:
  - Centered mobile `.m7-skill-time` cooldown text (`100% × 100%`), brightened text by scoping `:disabled` grayscale filter to `.m7-skill-icon` only, high-contrast radial `.m7-skill-clock`, moved `.m7-skill-count`/`.m7-skill-charge-ring` inside circular rim, `object-fit: contain` for lock/ban icons.
  - Reduced mobile OOM/reload risk: lowered decoded image budget (`144 MB` iOS / `184 MB` Android), cleared `image.src = ''` on eviction, capped mobile GPU prewarm (`64 MB`), mobile DPR (`1.35×`), and `aimCanvas` DPR (`1.25×`, shrunk to `1×1` outside battle), and skipped `anti_devtools.js` `checkDebuggerTiming()` on touch/mobile devices to prevent >500ms GC stalls from false-tripping F12 reload lockouts.
- **Verified**: `node --check` passed; 5/5 live HTTPS checks `200 OK` with updated markers confirmed.

### 2026-12-19 — Hotfix VPS (assets-only, 0 downtime): Fix Mobile 95% Loading Stall & Fixed 5-Slot Target Lock
- **Deployed ONLY 3 asset files (`tools/deploy_vps.sh`, 2s, ZERO Rust rebuild / ZERO restart; tank-primary sync in `src/ws_adapter.rs` kept in AG for later)**:
  - `web_override/html5/m6_assets.js`: restored mobile `maxDecodedBytes` to `288 MB` and ensured pinned required scene assets (`pinnedUrls`) never throw `decoded_memory_limit` to stall 5v5 loading at 78%/95%.
  - `web_override/mobile_hud.js` & `web_override/mobile_hud.css`: permanent per-match fixed 5-slot enemy target-lock positions (`[data-slot="0".."4"]`) so hiding enemies 2 & 4 never shifts enemies 3 & 5 out of place.
- **Verified**: `node --check` passed; 3/3 live HTTPS checks `200 OK` with updated markers confirmed.


### 2026-12-21 — Port 13 Tank Kits (Batch 1 + Batch 2, 78/97 → 91/97) — 100% Byte-Identical
- **Core engine hooks (`src/engine/arena.rs`, `src/engine/kits/mod.rs`, `src/engine/kits/pea.rs`, `src/engine/kits/sniper.rs`)**:
  - Added `uses_inverse_armor_at`, `clear_hidden_traps`, `try_reflect_projectile`, `dodge_projectile`, `restore_hp_scale`, `defer_heal`, `defer_hit`, `skill_cooldown_override`, `position_override` + `Arena::pos_at`, `Arena::set_motion_f64`, `Arena::erase_enemy_bullets`, `Arena::pk_finished`.
- **13 Tank IDs ported & verified 3/3 `identical` (`script2` A, `script2` B, `script5` — 39/39 runs)**:
  1. `10000118` Giao Long (`src/engine/kits/zoro.rs`): `366/366`, `445/445`, `896/896`
  2. `10000119` Xích Lôi Ma Thần (`src/engine/kits/zoro.rs`): `629/629`, `445/445`, `945/945`
  3. `10000104` Falcon (`src/engine/kits/falcon.rs`): `756/756`, `498/498`, `1294/1294`
  4. `10000107` Hikari (`src/engine/kits/hikari.rs`): `682/682`, `457/457`, `1025/1025`
  5. `10000111` Tsubasa (`src/engine/kits/tsubasa.rs`): `511/511`, `433/433`, `832/832`
  6. `10000103` Ox / Ngưu Ma Vương (`src/engine/kits/ox.rs`): `659/659`, `609/609`, `1210/1210`
  7. `10000102` Saitama (`src/engine/kits/saitama.rs`): `405/405`, `587/587`, `950/950`
  8. `10000115` Daredevil (`src/engine/kits/daredevil.rs`): `643/643`, `627/627`, `1526/1526`
  9. `10000114` NightWing (`src/engine/kits/nightwing.rs`): `776/776`, `478/478`, `1295/1295`
  10. `10000108` Shadowblade (`src/engine/kits/shadowblade.rs`): `728/728`, `546/546`, `1141/1141`
  11. `10000048` Assassin (`src/engine/kits/assassin.rs`): `854/854`, `484/484`, `981/981`
  12. `10000109` StoneGod (`src/engine/kits/stonegod.rs`): `676/676`, `522/522`, `1101/1101`
  13. `10000105` FireGod (`src/engine/kits/firegod.rs`): `665/665`, `468/468`, `1032/1032`
- **Test update (`src/gacha.rs`)**: Updated `open_box_works_on_py_storage_inventory_and_preserves_wallet` now that Giao Long (`10000118` / egg `2009308`) is ported and opens cleanly while preserving wallet.
- **Verified**: All 167/167 Rust tests pass + full combat byte-diff suite (`10000001`, all 89 untouched/new kits, bot diff `3830/3830` identical; only the 2 intentional user-requested gameplay overrides `10000030` Dark Knight & `10000063` Thạch Sanh differ from legacy Python). Merged into `D:\BANGBANG_RUST` (6 remaining Batch 3 WIP kits stashed in scratch for next batch).
