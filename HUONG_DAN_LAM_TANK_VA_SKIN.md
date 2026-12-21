# Hướng dẫn làm TANK mới và SKIN tank (BangBang 43)

Tài liệu tổng hợp cách đã làm Madara, Hắc Bạch Vô Thường (tank mới) và Kurama, Deku (skin). Dùng cho lần sau.

Hai dự án đang dùng:

| Dự án | Đường dẫn | Dùng cho |
|---|---|---|
| Server Python + client HTML5 gốc | `D:\BANGBANG` (server `server/`, client `www/html5/`) | Tank mới (sidecar), deploy VPS |
| Server Rust | `D:\BANGBANG_RUST_AG` (code `src/`, client ghi đè `web_override/html5/`) | Skin tùy chỉnh (Kurama, Deku) |

Server Rust lấy client gốc **chỉ đọc** từ `D:\BANGBANG\www\html5`. File cùng tên trong `web_override/html5/` sẽ được dùng thay file gốc.

---

## 0. Tìm asset gốc của một tank

Trong game, file ảnh mang tên gốc tiếng Trung và nằm dưới tên hash, nên **tìm theo tên tiếng Việt sẽ không ra**.

1. **Tìm mã tank:**
   - `server/bot_setup.py` (bảng tên), hoặc `www/html5/m4_asset_catalog.json` → `tanks[<id>].name`.
   - Ví dụ: Naruto = 10000044, Quan Công = **Quan Vũ** 10000056.
2. **Mã ngoại hình theo cấp:** `server/tank_level_evolution.py`.
   - Ví dụ: Naruto `(293, 294, 295)`, Quan Vũ `(393, 394, 395)`.
3. **Thân và nòng:** `m4_asset_catalog.json` → `appearances[<ext>]`.
   - `body.source.logical` / `sourcePath` (ví dụ `zh_CN/tank/body/xuanwo03_body.png`, 150×1200, 8 hướng).
   - Nòng ở mục `cannon`.
4. **Ảnh garage và ảnh đại diện:** cùng tên gốc, ở `zh_CN/avatar/<tên>.png` và `zh_CN/avatar/head/<tên>.png`.
5. **Kỹ năng:**
   - `tanks[<id>].skillIds`, rồi `skills[<id>]` → `szName`, `szIconPath1`, `exhibitIds`.
   - `exhibits[<id>]` → `szBulletImage`, `szExplodeFileName`, `szFireEffectSwf`, `szFireSound`.
   - Buff của tank: `buffs[<id>]` → `szBuffSwf`, `szBuffIcon`.
6. **Hiệu ứng SWF đã tách thành ảnh:**
   - Tìm trong `www/html5/assets_m*/derived_index.json` theo `sourceLogical`.
   - Mỗi mục có atlas PNG (`assets[].url`) và vị trí từng khung (`frames[]`: `sx`, `sy`, `w`, `h`, `offsetX`, `offsetY`), chạy 24 fps.
   - Cần quét **mọi** `assets_m*/derived_index.json`, không chỉ m5 và m6. Ví dụ Quan Vũ nằm ở `assets_m4`.
7. **Cách lấy file:** viết script duyệt mọi `*.json` trong `www/html5`, gom các object có `logical` khớp tên gốc, rồi copy file từ `sourcePath` sang `assets/<tank>_skin_src/` dưới tên dễ đọc.
   - Đã làm sẵn: `assets/naruto_skin_src`, `assets/quancong_skin_src`.
   - **Không sửa file gốc trong `www/rez`.**

---

## 1. Làm SKIN tùy chỉnh (server Rust, `D:\BANGBANG_RUST_AG`)

Skin chỉ thay ngoại hình. Bộ chiêu, thời gian, âm thanh và hiệu ứng trúng đòn giữ của tank gốc.

### 1.1 Server (`src/tank_skins.rs`)

1. **Chọn mã vật phẩm skin** chưa dùng (ví dụ Kurama `3004416`, Deku `3005616`). Mã này cũng chính là `externalId` khi skin được mặc.
   - Trước khi chọn, grep toàn bộ `web_override` và `src` để chắc không trùng.
   - Từng bị trùng: file cũ `hokuto/skin.js` cũng khai báo `3005616`. File đó không còn được import nên chưa gây lỗi, nhưng nên tránh.
2. **Khai báo hằng số và nối vào các hàm:**
   - Thêm `XXX_SKIN_ITEM_ID` và `XXX_TANK_ID` (tank được phép mặc).
   - Thêm vào `custom_skin_tank()`. Hàm này giới hạn skin chỉ cho đúng một tank.
   - Thêm nhánh trong `exchange_skin_with_ticket()`: `(29, 5, TANK_ID, ITEM_ID, "Tên hiển thị")`. Số 5 là hạng SSS, đổi bằng 10 Phiếu Đổi Skin Cao Cấp `3000952`.
3. **Thêm test** giống `kurama_is_naruto_only_and_requires_sss_ticket_exchange`.
4. **Build:** `cargo build --bin bangbang_server`.
   - Nếu file exe đang bị server chạy khóa, đổi tên `target/debug/bangbang_server.exe` thành `.old_*.exe` rồi build lại. Windows cho phép đổi tên file đang chạy.

### 1.2 Client (`web_override/html5/`)

1. **`<skin>/skin.js`** (ví dụ `deku/skin.js`):
   - Hằng số mã skin và tên hiển thị.
   - Atlas trong trận: `{url, width, height, sha256}`. Ví dụ Deku: lưới 12×12 ô 168 px, gồm 72 khung thân + 72 khung mũ/nòng, vẽ ra 146 px.
   - Ảnh đại diện và ảnh garage (WebP động 200×200).
   - Hàm vẽ `drawXxx(view, pos, angle, time, alpha, turret)` dùng `view.drawFrame(asset, frame, x, y, angle, alpha)`.
2. **`battle_view.js`:**
   - Import hàm vẽ.
   - Trong `filtered('body', ...)` thêm nhánh `if(Number(external)===XXX){...; return;}`.
   - Trong `filtered('cannon', ...)` thêm nhánh `if(xxxReady){...; return;}`.
3. **`m6_assets.js` (trận):**
   - Sao `appearances` của tank gốc sang mã skin để giữ timing, cách chết và tài nguyên. Ví dụ: `catalog.appearances[DEKU]={...catalog.appearances[395],externalId:DEKU}`.
   - Tải trước atlas khi `scene.characters` có mã skin: dùng `pinnedUrls.add` và `coreTasks.push(loadImage)`.
4. **`m7_robo_hud.js`:** ảnh chân dung trên HUD.
5. **`m8_assets.js`:** ảnh trong menu, sảnh, phòng chờ.
6. **`m8_garage.js`:**
   - `skinGalleryWithCustom`: thêm dòng `tankId → {id, name}`.
   - Tên skin (khoảng dòng 367).
   - Danh sách `externalId===KURAMA||...` ở các chỗ lọc hạng.
7. **(Tùy chọn) `pick_tank.js`:** icon kỹ năng riêng ở màn chọn tank. **`tank_level_evolution.js`:** tên skin.

### 1.3 Bóng đổ cho skin (bắt buộc nếu skin tự vẽ atlas)

Tank gốc có bóng vẽ sẵn trong ảnh thân. Skin vẽ bằng atlas riêng lại bị **xoay** khi vẽ, nên không vẽ sẵn bóng vào khung được: bóng sẽ xoay theo tank.

Cách làm, đã áp dụng cho Deku:
- `tools/deku_shadow.py`: lấy kênh alpha của từng khung, làm mờ Gaussian 3 px, nhân 0.62, giảm còn nửa độ phân giải. Kết quả là `shadow.webp`, lossless.
- `skin.js` → `drawDekuShadow()`: vẽ khung bóng tương ứng với cùng góc của thân, lệch cố định `SHADOW_DX=6`, `SHADOW_DY=9` (ánh sáng từ trên bên trái, nên bóng đổ về dưới bên phải).
- `battle_view.js`: gọi hàm vẽ bóng **trước** khi vẽ thân.
- `m6_assets.js`: tải trước atlas bóng.
- Chỉ vẽ bóng của thân, không vẽ bóng mũ/nòng, để vùng chồng không tối gấp đôi.

Làm skin mới: copy script, đổi `ROOT` / `CELL`, chạy `python -I tools/<skin>_shadow.py`, rồi cập nhật `sha256` và tăng `?v=` trong `skin.js`.

### 1.4 Cache khi test (server Rust)

- File JS trong `web_override` được gửi với `no-store`: chỉ cần F5.
- Ảnh có `?v=` được cache rất lâu (immutable). **Đổi ảnh thì phải tăng `?v=`.**

### 1.5 Cấp skin để test

- Đổi bằng vé trong garage. Nút "Đổi 10 Vé SSS" gọi `POST /api/skins/exchange`.
- Hoặc gửi thư có vật phẩm vào túi trang phục (container 6).
- Database đang dùng: biến `BANGBANG_DB_PATH`. Ví dụ server 8080 dùng `data/thanh_long_5500015_local.sqlite3`.
- Túi đồ nằm trong bảng `settings`, khóa `profile:<id>:inventory`, ngăn `"6"`.

### 1.6 Lỗi đã gặp: mua skin rồi mà không có nút "Sử dụng"

- **Triệu chứng:** đã đổi vé thành công (vé bị trừ), nhưng thẻ skin vẫn hiện "Đổi 10 Vé SSS" bị xám.
- **Nguyên nhân:** `src/sixcube.rs` → `encode_s1100_container_rows` chỉ gửi 300 vật phẩm đầu tiên mỗi ngăn. Tài khoản test có 334 trang phục, skin mới nằm thứ 334 nên client không bao giờ nhận được.
- **Đã sửa:** túi lớn được chia nhiều gói. Gói đầu `notifyType=1` (thay toàn bộ túi), các gói sau `notifyType=2` (thêm vào), ghép chung trong một lần gửi. Test: `s1100_large_bag_is_split_not_truncated`.
- **Kiểm tra nhanh khi gặp lại:** đếm `len(inv["6"])` của tài khoản trong database. Nếu skin có trong túi mà garage vẫn hiện nút đổi, lỗi nằm ở khâu gửi túi đồ, không phải ở client.

---

## 2. Làm TANK mới (server Python, `D:\BANGBANG`, kiểu "sidecar")

Chi tiết đầy đủ có trong `D:\BANGBANG\tools\tank_anim\README.md`, mục 4 (checklist). Tóm tắt:

### 2.1 Server

1. **`server/<tank>_data.py`:**
   - `merge_rows` sao các dòng của tank cho mượn (donor) sang mã mới.
   - Chọn mã tank, mã ngoại hình, mã component, mã thẻ tank. Kiểm tra chưa bị dùng trong `TankBaseTemplate` và `ItemTemplate`.
   - Đặt `nSkill1..4` và `BUFF_ROWS`. Buff ẩn dùng effect 201 với `nTypeParam`: 1 = công, 2 = giáp, 10 = tốc bắn, 11 = tốc chạy.
2. **`server/<tank>_actions.py`:**
   - Class kế thừa `TankActions`, chứa toàn bộ bộ chiêu.
   - `SLOTS` chỉ gồm các ô có thật. `cooldowns` giới hạn theo `SLOTS`, và `_cooldown` dùng `SLOTS.get`. Nếu không làm vậy sẽ gặp KeyError, gây reload liên tục khi vào trận.
   - Nội tại cần chạy ngay đầu trận thì đặt trong `update()` với cờ `started`, vì `on_spawn` chỉ chạy khi hồi sinh.
3. **Đăng ký tank:**
   - `battle_runtime.py`: thêm vào `SUPPORTED_TANKS` và map `TANK_ID: Actions`.
   - `storage.py` và `mail_rewards.py`: thêm `merge_rows`.
   - `tank_level_evolution.py`: `TANK_ID: (ext, ext, ext)`.
   - `bot_setup.py`: thêm vào `AI_TANKS`. **Bắt buộc**, nếu thiếu thì không gửi tank qua thư được.
   - `battle_persistence.py`: thêm các trường thời gian mới vào `TIMES`.
4. **Viết `server/test_<tank>.py`** và chạy.

### 2.2 Client

1. **Tạo ảnh và hiệu ứng:**
   - `tools/tank_anim/build_<tank>.py` tạo catalog sidecar và chép ảnh vào `www/html5/assets/<tank>/`.
   - Hiệu ứng đặc biệt dùng `<tank>_fx.py` (cắt sheet) và `<tank>_garage.py` (ảnh garage động từ ảnh 3/4).
2. **Module `www/html5/m8135x_<tank>.js`:** loader, các hàm `merge*`, và class vẽ hiệu ứng.
3. **Nối module vào client:**
   - `m6_assets.js` (trận), `m7_assets.js` (HUD), `m8_assets.js` (menu).
   - Importmap trong `index.html`.
   - `m6_control_contract.js` (`NATIVE_TANK_IDS`) và `tank_level_evolution.js`.
   - Hook trong `battle_effects.js`, `battle_view.js`, `battle_input.js`, `m7_robo_hud.js`, `m810_targeting.js` khi cần.
4. **Các phần ngoại hình tùy chọn của `battle_view.drawPart`:**
   - `appearance.underlay`: lớp dưới thân, 1 hướng, client tự xoay.
   - `appearance.overlay`: lớp trên thân.
   - `appearance.cannonAlt` + `whenBuff`: nòng thay thế khi có buff.
5. **Cache:** mỗi file JS đổi thì tăng `?v=` trong `index.html`. URL asset mang chuỗi `VERSION`.

### 2.3 Quy tắc hiệu ứng (người dùng đã yêu cầu)

- Lửa và sét chỉ **cộng thêm** lên trên. **Không bao giờ** làm méo hay biến dạng thân tank.
- Giữ pixel gốc và vẽ gần kích thước gốc để hiệu ứng nét. Hạn chế làm mờ.
- Nền đục: tách nền bằng màu (key), hoặc trộn với vignette hình elip. Chừa 2 px giữa các ô để màu không lem sang ô bên cạnh.
- Đo lag theo **bộ nhớ ảnh sau giải nén** (rộng × cao × 4 byte), không theo dung lượng file.
  - Ví dụ Madara: 273 MB xuống 127 MB, bằng cách giảm chiều cao hiệu ứng (`SLIM_HEIGHT`) và giữ chiều rộng ô là số nguyên.

### 2.4 Âm thanh

Đặt file `.mp3` đã chuẩn hóa âm lượng vào `assets/<tank>/sfx/`, khai báo trong `SOUNDS` của `build_<tank>.py`, và gọi qua helper trong `battle_effects.js`.

---

## 3. Deploy lên VPS (server Python)

1. Build client bằng `tools/build_client/build.mjs`. Ghi đè các file dùng chung bằng bản đã gỡ móc của những tank chưa được deploy, ví dụ Xích Lôi.
2. Tải code server hiện tại trên VPS về, **chỉ ghép đúng các dòng** của tank hoặc bản sửa cần deploy, rồi chạy test trên chính bản đó.
3. Trước khi ghi đè, kiểm tra các file trên VPS không bị đổi kể từ lúc tải về.
4. Sao lưu vào `~/bangbang/backups_code/<timestamp>`.
5. Tải lên kèm file `.gz` (nginx dùng `gzip_static`), đặt lại quyền sở hữu `bb43srv`, rồi so md5.
6. Kiểm tra cú pháp bằng `py_compile` và chạy test ngay trên VPS. Sau đó `systemctl restart bangbang.service`, rồi kiểm tra `/health`, log, và các `?v=` mà web đang trả về.
7. Lỗi "port 843 bind failed" có ở mọi lần khởi động. Bỏ qua được.

---

## 4. Tài khoản test

- Local: tài khoản `1` / mật khẩu `1` (Khaidz, profile 30000794).
- Tài khoản này có rất nhiều trang phục (hơn 300), nên rất hợp để kiểm tra lỗi túi đồ lớn.
- Đăng nhập test sẽ đá phiên khác của cùng tài khoản. Thoát ra (đóng tab) trước khi người khác test.
