# BANGBANG_RUST

Bản port Rust của server Python `D:\BANGBANG` (game Bang Bang 43, client HTML5).

**Đọc `PORT_STATUS.md` trước tiên** — mục "BÀN GIAO" có trạng thái hiện tại, cách chạy, cách port một tank,
bộ đối chiếu byte-by-byte với engine Python và danh sách việc tiếp theo.

**Đang port song song với Antigravity**: đọc `PARALLEL_PORT.md` (chia việc, file nào ai được sửa, quy trình).
Claude làm ở bản chính `D:\BANGBANG_RUST`, Antigravity ở `D:\BANGBANG_RUST_AG`. Mỗi khi xong một việc, đọc
`port/REQUESTS.md` (yêu cầu hook/API từ Antigravity: ưu tiên cao nhất) và gộp `port/LOG_ANTIGRAVITY.md` vào `PORT_STATUS.md`.

Quy tắc:
- Không sửa bất kỳ file nào trong `D:\BANGBANG` (chỉ đọc; copy dữ liệu cần thiết sang `fixtures/`).
- Port 1:1 hành vi bản gốc, không tự chế luật/endpoint. Kiểm bằng `tools/diff/run_diff.sh` khi đụng engine.
- Làm xong phần nào thì cập nhật `PORT_STATUS.md` ngay.
