# AGENTS.md — hướng dẫn cho agent không phải Claude (Antigravity)

Dự án: port server game Python `D:\BANGBANG\server` sang Rust (`D:\BANGBANG_RUST`), khớp **từng byte gói tin**.

1. **Đọc `PARALLEL_PORT.md` trước tiên.** File đó quy định bạn làm tank nào, được sửa file nào, cách đối chiếu và
   cách publish. Đọc thêm mục "Engine chiến đấu mới" trong `PORT_STATUS.md` để hiểu cấu trúc `src/engine/`.
2. Bạn làm việc trong bản sao `D:\BANGBANG_RUST_AG`, **không sửa trực tiếp** `D:\BANGBANG_RUST` ngoài
   `port/LOG_ANTIGRAVITY.md` và `port/REQUESTS.md` (chỉ thêm dòng). Code vào bản chính qua cổng gộp của Claude
   (ghi `READY_TO_MERGE` trong REQUESTS); sau mỗi lần gộp chạy `tools\parallel\sync_from_main.ps1`.
   Chơi thử trên server thì dùng **bản copy** của DB, không dùng `data/bangbang_test.sqlite3`.
3. Tuyệt đối không sửa gì trong `D:\BANGBANG` (bản gốc, chỉ đọc).
4. Phân công hiện tại: `PARALLEL_PORT.md` mục 2 (bản 4): **bạn làm toàn bộ L1–L9**, theo thứ tự; Claude không sửa
   code nữa. Tự gộp bằng `tools/parallel/merge_from_ag.sh` (chỉ `--apply` khi test + diff đều `identical`).
   Không port tank mới khi người dùng chưa chỉ định tên. Không sửa `tools/diff/**` để cho khớp.
5. Một kit chỉ "xong" khi 3 lệnh `tools/diff/run_diff.sh` đều in `identical` (xem PARALLEL_PORT.md mục 3).
   Không sửa harness để cho khớp.
6. Shell: các script `.sh` chạy bằng Git Bash; script `.ps1` chạy bằng PowerShell.
7. Lộ trình việc còn lại (L0–L9, đúng thứ tự, tiêu chí "xong"): `ROADMAP_L4_L9.md`.
