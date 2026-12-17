// bb_item_locale_vi.js — Complete Vietnamese item localization & invisible-icon recovery
// Runs after M8UIAssets.load() and inside M8AccountUI to guarantee:
//   1. Zero invisible/blank or broken-image item slots across all Bag tabs.
//   2. Zero raw Chinese (CJK) names or descriptions in item tooltips/modals.

const CJK_RE = /[\u4e00-\u9fff]/;

// Exact Vietnamese overrides for Container 3 materials, Container 2 cards/eggs/boxes, and special items
export const ITEM_VI_OVERRIDES = Object.freeze({
  // Tank upgrade core materials (3000001..3000161)
  3000001: ['Mảnh Sắt (NL LV.1)', 'Nguyên liệu giáp sắt dùng để nâng cấp và cường hóa Tank cấp 1.'],
  3000002: ['Mảnh Đồng (NL LV.2)', 'Nguyên liệu giáp đồng dùng để nâng cấp và cường hóa Tank cấp 2.', '/login_override/icons/items/icon_upitem_a_02.png'],
  3000003: ['Mảnh Thép (NL LV.3)', 'Nguyên liệu giáp thép dùng để nâng cấp và cường hóa Tank cấp 3.'],
  3000004: ['Carbon (NL LV.4)', 'Nguyên liệu hợp kim Carbon dùng để nâng cấp và cường hóa Tank cấp 4.'],
  3000005: ['Alumin (NL LV.5)', 'Nguyên liệu hợp kim Alumin dùng để nâng cấp và cường hóa Tank cấp 5.'],
  3000006: ['Volfram (NL LV.6)', 'Nguyên liệu hợp kim Volfram quý hiếm dùng để nâng cấp Tank lên cấp 6.'],
  3000011: ['Ốc Vít', 'Nguyên liệu nâng cấp Tank cấp 1 thông dụng, dùng để cường hóa các loại Tank.', '/login_override/icons/items/icon_upitem_b_01.png'],
  3000012: ['Bánh Răng', 'Nguyên liệu nâng cấp Tank cấp 2 thông dụng, dùng cho hệ thống truyền động Tank.', '/login_override/icons/items/icon_upitem_b_01.png'],
  3000013: ['Cờ Lê', 'Nguyên liệu nâng cấp Tank cấp 3 thông dụng, dùng sửa chữa và cường hóa Tank.', '/login_override/icons/items/icon_upitem_b_01.png'],
  3000014: ['Lò Xo', 'Nguyên liệu cơ khí thông dụng dùng để nâng cấp và cường hóa Tank.', '/login_override/icons/items/icon_upitem_b_01.png'],
  3000015: ['Dây Xích', 'Nguyên liệu nâng cấp Tank cấp 4 thông dụng, bộ phận truyền động chính của Tank.', '/login_override/icons/items/icon_upitem_b_01.png'],
  3000016: ['Trục Bánh Xe', 'Nguyên liệu nâng cấp Tank cấp 5 thông dụng, tăng độ bền khung gầm Tank.', '/login_override/icons/items/icon_upitem_b_01.png'],
  3000021: ['Nòng Pháo Cường Hóa', 'Nguyên liệu cường hóa hỏa lực dùng để nâng cấp Tank.', '/html5/assets_fvn/items/icon_upitem_a_03.webp'],
  3000022: ['Tháp Pháo Cường Hóa', 'Nguyên liệu cường hóa tháp pháo dùng để nâng cấp Tank.', '/html5/assets_fvn/items/icon_upitem_a_03.webp'],
  3000023: ['Ống Ngắm Chính Xác', 'Nguyên liệu nâng cao độ chính xác dùng để nâng cấp Tank.', '/html5/assets_fvn/items/icon_upitem_a_03.webp'],
  3000024: ['Radar Chính Xác', 'Nguyên liệu cảm biến chiến thuật dùng để nâng cấp Tank.', '/html5/assets_fvn/items/icon_upitem_a_03.webp'],
  3000025: ['Động Cơ Cường Hóa', 'Nguyên liệu tăng công suất động cơ dùng để nâng cấp Tank.', '/html5/assets_fvn/items/icon_upitem_a_03.webp'],
  3000026: ['Xích Xe Cường Hóa', 'Nguyên liệu gia cố bánh xích dùng để nâng cấp Tank.', '/html5/assets_fvn/items/icon_upitem_a_03.webp'],
  3000031: ['Hoàng Tinh Thạch', 'Tinh thạch năng lượng dùng để nâng cấp kỹ năng Tank.', '/html5/assets_fvn/items/icon_upitem_f_01.webp'],
  3000032: ['Hồng Tinh Thạch', 'Tinh thạch năng lượng dùng để nâng cấp kỹ năng Tank.', '/html5/assets_fvn/items/icon_upitem_f_02.webp'],
  3000033: ['Lục Tinh Thạch', 'Tinh thạch năng lượng dùng để nâng cấp kỹ năng Tank.', '/html5/assets_fvn/items/icon_upitem_f_01.webp'],
  3000034: ['Tử Tinh Thạch', 'Tinh thạch năng lượng dùng để nâng cấp kỹ năng Tank.', '/html5/assets_fvn/items/icon_upitem_f_02.webp'],
  3000035: ['Lam Tinh Thạch', 'Tinh thạch năng lượng dùng để nâng cấp kỹ năng Tank.', '/html5/assets_fvn/items/icon_jiaxingcailiao02.webp'],
  3000036: ['Lam Coban Tinh Thạch', 'Tinh thạch năng lượng cao cấp dùng để nâng cấp kỹ năng Tank.', '/html5/assets_fvn/items/icon_jiaxingcailiao02.webp'],
  3000041: ['Ngọc Bích', 'Ngọc cường hóa dùng để nâng cấp chỉ số Tank.', '/html5/assets_fvn/items/icon_upitem_f_01.webp'],
  3000042: ['Thanh Ngọc', 'Ngọc cường hóa dùng để nâng cấp chỉ số Tank.', '/html5/assets_fvn/items/icon_upitem_f_01.webp'],
  3000043: ['Bạch Ngọc', 'Ngọc cường hóa dùng để nâng cấp chỉ số Tank.', '/html5/assets_fvn/items/icon_jiaxingcailiao01.webp'],
  3000044: ['Thủy Ngọc', 'Ngọc cường hóa dùng để nâng cấp chỉ số Tank.', '/html5/assets_fvn/items/icon_jiaxingcailiao02.webp'],
  3000045: ['Huyết Ngọc', 'Ngọc cường hóa dùng để nâng cấp chỉ số Tank.', '/html5/assets_fvn/items/icon_upitem_f_02.webp'],
  3000046: ['Hỏa Ngọc', 'Ngọc cường hóa dùng để nâng cấp chỉ số Tank.', '/html5/assets_fvn/items/icon_upitem_f_02.webp'],
  3000056: ['Hồn Bảo Thạch', 'Đá quý hiếm dùng để nâng cấp và đột phá cấp Tank.', '/html5/assets_fvn/items/icon_upitem_f_02.webp'],
  3000101: ['Xăng Năng Lượng', 'Nguyên liệu tăng sinh lực dùng để cường hóa Tank.', '/html5/assets_fvn/items/icon_upitem_a_01.webp'],
  3000111: ['Hắc Thiết', 'Nguyên liệu cường hóa Tank cấp 1 rất cứng chắc.', '/html5/assets_fvn/items/icon_upitem_a_01.webp'],
  3000112: ['Thorium', 'Nguyên liệu cường hóa sát thương Tank cấp 2.', '/html5/assets_fvn/items/icon_upitem_a_03.webp'],
  3000113: ['Bạch Kim', 'Nguyên liệu cường hóa sát thương Tank cấp 3.', '/html5/assets_fvn/items/icon_upitem_a_03.webp'],
  3000114: ['Titan', 'Nguyên liệu cường hóa sát thương Tank cấp 4.', '/login_override/icons/items/icon_upitem_a_04.webp'],
  3000115: ['Obsidian', 'Nguyên liệu cường hóa sát thương Tank cấp 5.', '/login_override/icons/items/icon_upitem_a_05.webp'],
  3000116: ['Hạt Năng Lượng Cao', 'Nguyên liệu cường hóa sát thương Tank cao cấp.', '/login_override/icons/items/icon_upitem_a_06.webp'],
  3000121: ['Mảnh Giáp Đồng Tím', 'Nguyên liệu cường hóa giáp phòng thủ Tank cấp 1.', '/login_override/icons/items/icon_upitem_a_02.png'],
  3000122: ['Mảnh Giáp Mithril', 'Nguyên liệu cường hóa giáp phòng thủ Tank cấp 2.', '/html5/assets_fvn/items/icon_upitem_a_03.webp'],
  3000123: ['Mảnh Giáp Tinh Kim', 'Nguyên liệu cường hóa giáp phòng thủ Tank cấp 3.', '/login_override/icons/items/icon_upitem_a_04.webp'],
  3000124: ['Mảnh Giáp Hợp Kim Urani', 'Nguyên liệu cường hóa giáp phòng thủ Tank cấp 4.', '/login_override/icons/items/icon_upitem_a_04.webp'],
  3000125: ['Mảnh Giáp Hợp Kim Titan', 'Nguyên liệu cường hóa giáp phòng thủ Tank cấp 5.', '/login_override/icons/items/icon_upitem_a_05.webp'],
  3000126: ['Mảnh Giáp Hợp Kim Krypton', 'Nguyên liệu cường hóa giáp phòng thủ Tank cấp 6.', '/login_override/icons/items/icon_upitem_a_06.webp'],
  3000131: ['Đạn Khoan Giáp', 'Nguyên liệu cường hóa xuyên giáp Tank cấp 1.', '/html5/assets_fvn/items/icon_upitem_a_01.webp'],
  3000132: ['Đạn Xoáy Nổ', 'Nguyên liệu cường hóa xuyên giáp Tank cấp 2.', '/html5/assets_fvn/items/icon_upitem_a_03.webp'],
  3000133: ['Đạn Ăn Mòn', 'Nguyên liệu cường hóa xuyên giáp Tank cấp 3.', '/login_override/icons/items/icon_upitem_a_04.webp'],
  3000134: ['Đạn Axit', 'Nguyên liệu cường hóa xuyên giáp Tank cấp 4.', '/login_override/icons/items/icon_upitem_a_04.webp'],
  3000135: ['Đạn Nung Giáp', 'Nguyên liệu cường hóa xuyên giáp Tank cấp 5.', '/login_override/icons/items/icon_upitem_a_05.webp'],
  3000136: ['Đạn Urani Xuyên Giáp', 'Nguyên liệu cường hóa xuyên giáp Tank cấp 6.', '/login_override/icons/items/icon_upitem_a_06.webp'],
  3000141: ['Đá Lựu Hỏa', 'Nguyên liệu phụ trợ nâng cấp kỹ năng Tank.', '/html5/assets_fvn/items/icon_skillitem_01.webp'],
  3000142: ['Đá Lựu Huyết', 'Nguyên liệu phụ trợ nâng cấp kỹ năng Tank.', '/html5/assets_fvn/items/icon_skillitem_01.webp'],
  3000143: ['Đá Bình Minh', 'Nguyên liệu nâng cấp kỹ năng thường của Tank.', '/html5/assets_fvn/items/icon_skillitem_01.webp'],
  3000144: ['Đá Thanh Minh', 'Nguyên liệu nâng cấp kỹ năng thường của Tank.', '/html5/assets_fvn/items/icon_jiaxingcailiao02.webp'],
  3000145: ['Đá Mặt Trăng', 'Nguyên liệu nâng cấp tuyệt chiêu (Skill Space) của Tank.', '/html5/assets_fvn/items/icon_jiaxingcailiao02.webp'],
  3000146: ['Pha Lê Nâng Cấp', 'Nguyên liệu nâng cấp tuyệt chiêu (Skill Space) của Tank.', '/html5/assets_fvn/items/icon_jiaxingcailiao02.webp'],
  3000147: ['Thủy Tinh Moonlight', 'Nguyên liệu quý dùng để cường hóa và nâng cấp Tank.'],
  3000148: ['Thạch Anh Mặt Trời', 'Nguyên liệu quý dùng để cường hóa và nâng cấp Tank.'],
  3000150: ['Nguyên Liệu Thông Dụng Lv.1', 'Nguyên liệu thông dụng dùng để nâng cấp Tank cấp 1.', '/html5/assets_fvn/items/icon_upitem_a_01.webp'],
  3000151: ['Phiếu Đổi Skin Tank', 'Dùng tại Gara → Trang phục để đổi Skin Tank hạng A (5 vé), S (10 vé), SS (15 vé) hoặc nâng cấp Tank lên Lv.6 (10 vé).', '/login_override/icons/skin_ticket_ss.png'],
  3000152: ['Nguyên Liệu Thông Dụng Lv.1', 'Nguyên liệu thông dụng dùng để nâng cấp Tank cấp 1.', '/html5/assets_fvn/items/icon_upitem_a_01.webp'],
  3000155: ['Mảnh Đá Vỡ', 'Mảnh đá vụn có thể bán trong Túi đồ để đổi lấy Bạc.', '/html5/assets_fvn/items/icon_upitem_a_01.webp'],
  3000161: ['Nguyên Liệu Riêng Ngẫu Nhiên', 'Nguyên liệu riêng ngẫu nhiên dùng để nâng cấp Tank lên cấp 6.', '/html5/assets_fvn/items/icon_skillitem_01.webp'],
  3000301: ['Kẹo Cầu Vồng', 'Vật phẩm sự kiện dùng để đổi phần thưởng hấp dẫn.'],
  3000302: ['Kẹo Thụy Sĩ', 'Vật phẩm sự kiện dùng để đổi phần thưởng hấp dẫn.'],
  3000303: ['Kẹo Sữa', 'Vật phẩm sự kiện dùng để đổi phần thưởng hấp dẫn.'],
  3000304: ['Kẹo Trái Cây', 'Vật phẩm sự kiện dùng để đổi phần thưởng hấp dẫn.'],
  3000306: ['Kem Vani', 'Vật phẩm sự kiện dùng để đổi phần thưởng hấp dẫn.'],
  3000311: ['Kem Sô-cô-la', 'Vật phẩm sự kiện dùng để đổi phần thưởng hấp dẫn.'],
  3000312: ['Kem Xoài', 'Vật phẩm sự kiện dùng để đổi phần thưởng hấp dẫn.'],
  3000313: ['Kem Trà Xanh', 'Vật phẩm sự kiện dùng để đổi phần thưởng hấp dẫn.'],
  3000314: ['Kem Anh Đào', 'Vật phẩm sự kiện dùng để đổi phần thưởng hấp dẫn.'],
  3000918: ['Nguyên Liệu Tiến Hóa Tank', 'Nguyên liệu đặc biệt dùng để nâng cấp và đột phá Tank cấp cao.', '/login_override/icons/items/icon_upitem_a_06.webp'],
  3000952: ['Phiếu Đổi Skin Cao Cấp (SSS)', 'Phiếu cao cấp dùng tại Gara → Trang phục để đổi trực tiếp Skin Tank hạng SSS (10 vé).', '/login_override/icons/skin_ticket_sss.png'],
  3300301: ['Nguyên Liệu Tăng Sao Trợ Thủ I', 'Nguyên liệu dùng để tăng sao cho Trợ Thủ.', '/html5/assets_fvn/items/icon_jiaxingcailiao01.webp'],
  3300302: ['Nguyên Liệu Tăng Sao Trợ Thủ II', 'Nguyên liệu dùng để tăng sao cho Trợ Thủ.', '/html5/assets_fvn/items/icon_jiaxingcailiao02.webp'],
  3300303: ['Nguyên Liệu Tăng Sao Trợ Thủ III', 'Nguyên liệu dùng để tăng sao cho Trợ Thủ.', '/html5/assets_fvn/items/icon_jiaxingcailiao02.webp'],
  3300304: ['Nguyên Liệu Tăng Sao Trợ Thủ IV', 'Nguyên liệu dùng để tăng sao cho Trợ Thủ.', '/html5/assets_fvn/items/icon_jiaxingcailiao02.webp'],
  3300305: ['Nguyên Liệu Tăng Sao Trợ Thủ V', 'Nguyên liệu dùng để tăng sao cho Trợ Thủ.', '/html5/assets_fvn/items/icon_jiaxingcailiao02.webp'],
  3300401: ['Mảnh Bộ Lưu Trữ Trợ Thủ', 'Mảnh ghép dùng để chế tạo Máy Lưu Trữ Thông Tin Trợ Thủ.', '/html5/assets_fvn/items/icon_zhushou_zhuanyi.webp'],
  4000001: ['Máy Lưu Trữ Thông Tin', 'Dùng để chuyển cấp độ, bậc cường hóa và số sao của Trợ Thủ sang Trợ Thủ khác.', '/html5/assets_fvn/items/icon_zhushou_zhuanyi.webp'],
  4301400: ['Biệt Động Đãng Trí', 'Trợ thủ tấn công cực mạnh, gia tăng sát thương lớn cho chủ nhân trong chiến đấu.'],
  // Special event / tickets / tokens / eggs / cards
  2000097: ['Thẻ Tank Đặc Biệt', 'Sử dụng trong Túi đồ để nhận Tank vĩnh viễn.', '/html5/assets_fvn/items/suijiegg.webp'],
  2003129: ['Vé Cửa Hàng Thần Bí', 'Thu thập đủ vé để vào Cửa Hàng Thần Bí đổi quà hiếm.'],
  2003161: ['Huân Chương May Mắn', 'Dùng trong mục Đổi Thưởng để đổi phần quà giá trị.'],
  2003171: ['Vé Quay 777', 'Vé đặc biệt dùng trong Sự Kiện Vòng Quay Ô Vuông (777). Rơi khi bắn Xếp Hạng hoặc điểm danh đăng nhập mỗi ngày!', '/login_override/icons/chill_ticket.png'],
  2003173: ['Mũ Công Nhân', 'Vật phẩm sự kiện dùng để đổi phần thưởng giá trị.', '/html5/assets_fvn/items/gift_day.webp'],
  2003201: ['Mảnh Minion', 'Thu thập đủ mảnh để đổi Tank Minion vĩnh viễn.'],
  2003211: ['Mảnh Bọt Biển', 'Thu thập đủ mảnh để đổi Tank Bọt Biển vĩnh viễn.'],
  2003215: ['Mảnh Transformer', 'Thu thập đủ mảnh để đổi Tank Transformer vĩnh viễn.'],
  2003218: ['Mảnh Teddy Bear', 'Thu thập đủ mảnh để đổi Tank Teddy Bear vĩnh viễn.'],
  2003225: ['Mảnh Hulk', 'Thu thập đủ mảnh để đổi Tank Hulk vĩnh viễn.'],
  2003233: ['Mảnh Superman', 'Thu thập đủ mảnh để đổi Tank Superman vĩnh viễn.'],
  2003235: ['Mảnh Kakashi', 'Thu thập đủ mảnh để đổi Tank Kakashi vĩnh viễn.'],
  2003240: ['Mảnh Ichigo', 'Thu thập đủ mảnh để đổi Tank Ichigo vĩnh viễn.'],
  2003250: ['Mảnh Deadpool', 'Thu thập đủ mảnh để đổi Tank Deadpool vĩnh viễn.'],
  2003252: ['Mảnh Baymax', 'Thu thập đủ mảnh để đổi Tank Baymax vĩnh viễn.'],
  2003274: ['Mảnh Long Vương', 'Thu thập đủ mảnh để đổi Tank Long Vương vĩnh viễn.'],
  2003319: ['Mảnh Optimus Prime', 'Thu thập đủ mảnh để đổi Tank Optimus Prime vĩnh viễn.'],
  2004328: ['Chứng Nhận Sư Phụ', 'Vật phẩm chứng nhận hệ thống Sư Đồ.'],
  2004351: ['Gạo Nếp Tuyển Chọn', 'Nguyên liệu sự kiện dùng để gói bánh và đổi phần thưởng.'],
  2005018: ['Trứng Trợ Thủ - Cao', 'Mở nhận ngẫu nhiên Trợ Thủ tư chất 15–20, có cơ hội nhận Trợ Thủ hiếm tư chất 30 (Kỳ Lân / Thiên Mã).'],
  2009308: ['Trứng Giao Long', 'Mở 1 trứng có cơ hội nhận Tank hiếm vĩnh viễn hoặc nguyên liệu nâng cấp Tank.', '/login_override/icons/items/2018HappyNewYear_Box.webp'],
  2010010: ['Trứng Tư Mã Ý', 'Mở trong Túi đồ để nhận nguyên liệu nâng cấp hoặc cơ hội sở hữu Tank Tư Mã Ý vĩnh viễn.', '/login_override/icons/items/ds_sima.webp'],
  2019999: ['Trứng Tank Ngẫu Nhiên', 'Mở để nhận ngẫu nhiên 1 quả Trứng Tank trong danh sách sự kiện đang mở!', '/login_override/icons/mystery_tank_egg.png'],
  2300002: ['Thẻ x2 EXP (1 Ngày)', 'Sử dụng nhận hiệu ứng nhân đôi (x2) kinh nghiệm trong 1 ngày.', '/html5/assets_fvn/items/shuangbei02_t.webp'],
  2600050: ['Vé Olympic', 'Vật phẩm sự kiện dùng để mở Vòng Quay Olympic.', '/html5/assets_fvn/items/meirongquan.webp'],
  2600052: ['Bó Hoa Nữ Thần', 'Vật phẩm sự kiện dùng để tặng hoặc đổi thưởng.'],
  2600102: ['Huân Chương Huyền Thoại', 'Huân chương vinh danh chiến tích mùa giải Xếp Hạng.'],
  // Custom halos
  5500012: ['Vòng Sáng Pha Lê', 'Tinh thể xanh lam, bọt nước và ánh sao lấp lánh trên vành sáng pha lê.', '/login_override/icons/halo_5500012.png'],
  5500013: ['Vòng Sáng Thiên Dực', 'Đôi cánh vàng ôm lấy tinh thạch, mây trắng và quỹ đạo ánh sáng.', '/login_override/icons/halo_5500013.png'],
  5500014: ['Vòng Sáng Ngân Hà', 'Hành tinh tím hồng và những dải sao xanh chuyển động giữa ngân hà.', '/login_override/icons/halo_5500014.png'],
  2600200: ['Điểm Tích Nạp', 'Điểm tích lũy dùng để đổi quà tại sự kiện.'],
  7002001: ['Hiệu Ứng Xuất Hiện', 'Hiệu ứng hoạt ảnh khi Tank xuất hiện vào trận đấu.'],
  8000007: ['Xu Lì Xì', 'Vật phẩm sự kiện Tết dùng để đổi quà hấp dẫn.'],
  8000009: ['Thẻ Rút Skin', 'Dùng để rút thưởng trang phục Tank.'],
  8000010: ['Điểm Khai Trường', 'Vật phẩm sự kiện dùng để đổi phần thưởng.'],
  10000077: ['Vật Phẩm Sự Kiện Đặc Biệt', 'Vật phẩm lưu niệm sự kiện trong Bang Bang 43.', '/html5/assets_fvn/items/gift_day.webp'],
  72802005: ['Rương Quà Đặc Biệt', 'Vật phẩm quà tặng sự kiện trong Bang Bang 43.', '/html5/assets_fvn/items/eggbox_01.webp'],
});

// Chinese tank names -> Vietnamese Bang Bang names (longest-first replacement)
const CN_TANK_MAP = [
  ['终极擎天', 'Optimus Prime'], ['黑暗骑士', 'Dark Knight'], ['精灵王子', 'Legolas'],
  ['草帽小子', 'Luffy'], ['暗影刺客', 'Sát Thủ'], ['时空猎人', 'Thợ Săn Thời Gian'],
  ['肥皂宝宝', 'Bọt Biển'], ['豌豆射手', 'Pea Shooter'], ['圣诞老人', 'Ông Già Noel'],
  ['冰雪女王', 'Elsa'], ['万磁之王', 'Magneto'], ['星际游侠', 'Star-Lord'],
  ['足球小子', 'Tsubasa'], ['时光女神', 'Nữ Thần Thời Gian'], ['黑夜之翼', 'Nightwing'],
  ['海贼猎人', 'Zoro'], ['绮翡之心', 'Hikari'], ['花木兰', 'Hoa Mộc Lan'],
  ['小狸猫', 'Chopper'], ['泰迪熊', 'Teddy Bear'], ['绿巨人', 'Hulk'],
  ['大黄蜂', 'Transformer'], ['南瓜车', 'Bí Ngô Vương'], ['卡卡西', 'Kakashi'],
  ['小黄人', 'Minion'], ['龙太子', 'Long Vương'], ['英雄王', 'Gilgamesh'],
  ['司马懿', 'Tư Mã Ý'], ['夜魔侠', 'Daredevil'], ['钢铁侠', 'Iron Man'],
  ['蜘蛛侠', 'Spider Man'], ['孙悟空', 'Ngộ Không'], ['金刚天马', 'Thiên Mã Kim Cương'],
  ['烈焰天马', 'Thiên Mã Lửa'], ['紫罗兰马驹', 'Thiên Mã Tím'],
  ['钢铁', 'Iron Man'], ['飞翼', 'Gundam'], ['上尉', 'Captain'], ['天马', 'Pegasus'],
  ['悟空', 'Ngộ Không'], ['葫芦', 'Hồ Lô'], ['恶灵', 'Ghost Rider'], ['雷神', 'Thor'],
  ['钢爪', 'Người Sói'], ['赛亚', 'Songoku'], ['网虫', 'Spider Man'], ['圣勇', 'Thánh Gióng'],
  ['漩涡', 'Naruto'], ['比卡', 'Pikachu'], ['山精', 'Sơn Tinh'], ['超人', 'Superman'],
  ['关羽', 'Quan Công'], ['死神', 'Ichigo'], ['死侍', 'Deadpool'], ['大白', 'Baymax'],
  ['天使', 'Thiên Thần'], ['凤凰', 'Phượng Hoàng'], ['擎天', 'Optimus Prime'],
  ['阿宝', 'Panda'], ['貂蝉', 'Điêu Thuyền'], ['妖狐', 'Fox'], ['鹰痕', 'Hawkeye'],
  ['树人', 'Groot'], ['影刃', 'Shadow Blade'], ['岩铠', 'Thạch Thần'], ['海王', 'Aquaman'],
  ['周瑜', 'Chu Du'], ['电魂', 'Razor'], ['黄忠', 'An Dương Vương'], ['吕布', 'Lữ Bố'],
  ['赵云', 'Triệu Vân'], ['曹操', 'Tào Tháo'], ['雅典娜', 'Athena'], ['哈迪斯', 'Hades'],
  ['阿瑞斯', 'Ares'], ['波塞冬', 'Poseidon'], ['宙斯', 'Zeus'], ['哪吒', 'Na Tra'],
  ['杨戬', 'Dương Tiễn'], ['猪八戒', 'Trư Bát Giới'], ['燎', 'Lửa'],
];

const CN_PHRASE_MAP = [
  ['小伙伴累计登陆', 'Quà Đăng Nhập Tích Lũy '],
  ['小伙伴每日登陆礼包', 'Quà Đăng Nhập Mỗi Ngày'],
  ['天登陆礼包', ' Ngày Đăng Nhập'],
  ['日礼包', ' Ngày'],
  ['次日礼包', 'Quà Đăng Nhập Ngày 2'],
  ['登录礼包', 'Gói Quà Đăng Nhập'],
  ['登陆礼包', 'Gói Quà Đăng Nhập'],
  ['首充', 'Nạp Đầu '],
  ['充值礼包', 'Gói Quà Nạp'],
  ['充值奖励', 'Thưởng Nạp'],
  ['充值宝箱', 'Rương Quà Nạp '],
  ['充值', 'Nạp '],
  ['奖励', ' Thưởng'],
  ['元', ' Xu '],
  ['点券', ' Xu'],
  ['礼券', ' Xu Khóa'],
  ['金币', ' Bạc'],
  ['助手超级优惠礼包', 'Gói Ưu Đãi Trợ Thủ'],
  ['装甲片宝箱', 'Rương Mảnh Giáp'],
  ['宝石宝箱', 'Rương Đá Quý'],
  ['木质宝箱', 'Rương Gỗ'],
  ['黄铜宝箱', 'Rương Đồng'],
  ['白银宝箱', 'Rương Bạc'],
  ['黄金宝箱', 'Rương Vàng'],
  ['镶钻宝箱', 'Rương Kim Cương'],
  ['惊喜兑换券', 'Phiếu Đổi Quà Bất Ngờ'],
  ['双倍经验天卡', 'Thẻ x2 EXP (1 Ngày)'],
  ['双倍经验周卡', 'Thẻ x2 EXP (7 Ngày)'],
  ['双倍经验卡', 'Thẻ x2 EXP'],
  ['双倍金币卡', 'Thẻ x2 Bạc'],
  ['双倍', 'x2 '],
  ['体验卡', ' (Trải Nghiệm)'],
  ['（30分钟）', ' (30 Phút)'],
  ['(30分钟)', ' (30 Phút)'],
  ['（1天）', ' (1 Ngày)'],
  ['（3天）', ' (3 Ngày)'],
  ['（7天）', ' (7 Ngày)'],
  ['（15天）', ' (15 Ngày)'],
  ['（30天）', ' (30 Ngày)'],
  ['碎片', ' (Mảnh)'],
  ['礼盒', ' (Hộp Quà)'],
  ['礼包', ' (Gói Quà)'],
  ['宝箱', ' (Rương)'],
  ['皮肤', 'Skin '],
  ['专属材料', 'Nguyên Liệu Riêng'],
  ['材料', 'Nguyên Liệu'],
  ['兑换券', 'Phiếu Đổi'],
  ['门票', 'Vé Vào'],
  ['勋章', 'Huân Chương'],
  ['徽章', 'Huy Hiệu'],
  ['精华', 'Tinh Hoa'],
  ['结晶', 'Kết Tinh'],
  ['能量器', 'Bộ Năng Lượng'],
  ['羽扇', 'Quạt Lông Vũ'],
  ['三叉戟', 'Đinh Ba'],
  ['战衣', 'Giáp Chiến'],
  ['球衣', 'Áo Đấu'],
  ['苦无', 'Kunai'],
  ['项链', 'Dây Chuyền'],
  ['神盾', 'Khiên Thần'],
  ['法球', 'Cầu Phép'],
  ['之弩', ' Nỏ'],
  ['之灵', ' Linh Hồn'],
  ['冰透晶', 'Băng Tinh'],
  ['风车', 'Chong Chóng'],
  ['炎锻石', 'Đá Rèn Lửa'],
  ['自然', 'Tự Nhiên'],
  ['御风', 'Ngự Phong'],
  ['噬魂', 'Phệ Hồn'],
  ['漆夜', 'Đêm Đen'],
  ['月石', 'Đá Mặt Trăng'],
  ['尼普顿', 'Neptune'],
  ['朱雀', 'Chu Tước'],
  ['时光', 'Thời Gian'],
  ['夜翼', 'Nightwing'],
  ['御天', 'Ngự Thiên'],
  ['号', ' Số '],
  ['级', ' Cấp '],
  ['天', ' Ngày'],
  ['分钟', ' Phút'],
];

function replaceCnTerms(text) {
  let out = String(text || '');
  for (const [cn, vi] of CN_TANK_MAP) {
    if (out.includes(cn)) out = out.split(cn).join(vi);
  }
  for (const [cn, vi] of CN_PHRASE_MAP) {
    if (out.includes(cn)) out = out.split(cn).join(vi);
  }
  // Fix "Mảnh" prefix if "X (Mảnh)"
  out = out.replace(/^(.+?)\s*\(Mảnh\)$/, 'Mảnh $1');
  return out.replace(/\s{2,}/g, ' ').trim();
}

function stripNativeMarkup(s) {
  return String(s || '')
    .replace(/#ENTER#/g, '\n')
    .replace(/#COLOR_[0-9a-fA-F]+_/g, '')
    .replace(/_END#/g, '')
    .replace(/<[^>]*>/g, '')
    .trim();
}

export function translateNameVi(tid, rawName, containerType) {
  const id = Number(tid || 0);
  if (ITEM_VI_OVERRIDES[id]) return ITEM_VI_OVERRIDES[id][0];
  const base = stripNativeMarkup(rawName || '');
  if (!base) {
    if (containerType === 3) return 'Nguyên Liệu Nâng Cấp';
    if (containerType === 6) return 'Skin Tank';
    if (containerType === 5) return 'Trợ Thủ';
    if (containerType === 9) return 'Hào Quang Tank';
    if (containerType === 10) return 'Tinh Thể';
    return 'Vật Phẩm';
  }
  if (!CJK_RE.test(base)) return base;
  const translated = replaceCnTerms(base);
  if (!CJK_RE.test(translated)) return translated;
  // Clean fallback without any CJK characters
  const cleaned = translated.replace(/[\u4e00-\u9fff\u3000-\u303f\uff00-\uffef]+/g, ' ').replace(/\s{2,}/g, ' ').trim();
  if (cleaned && /[A-Za-z0-9]/.test(cleaned)) {
    if (containerType === 3) return `Nguyên Liệu ${cleaned}`;
    if (containerType === 6) return `Skin ${cleaned}`;
    return cleaned;
  }
  if (containerType === 3) return 'Nguyên Liệu Nâng Cấp Tank';
  if (containerType === 6) return 'Trang Phục Tank';
  if (containerType === 5) return 'Trợ Thủ Chiến Đấu';
  if (containerType === 9) return 'Hào Quang Tank';
  if (containerType === 10) return 'Tinh Thể Năng Lượng';
  return 'Vật Phẩm Sự Kiện';
}

export function translateDescVi(tid, rawDesc, viName, containerType) {
  const id = Number(tid || 0);
  if (ITEM_VI_OVERRIDES[id]) return ITEM_VI_OVERRIDES[id][1];
  const raw = stripNativeMarkup(rawDesc || '');
  if (!raw) {
    if (containerType === 3) return 'Nguyên liệu dùng để nâng cấp và cường hóa Tank.';
    if (containerType === 6) return 'Trang bị tại Gara → Trang phục để thay đổi ngoại hình Tank.';
    if (containerType === 5) return 'Trợ thủ chiến đấu hỗ trợ gia tăng chỉ số cho Tank.';
    return 'Vật phẩm trong Bang Bang 43.';
  }
  if (!CJK_RE.test(raw)) return raw;

  // 1. Skin descriptions: 型号：... 评级：SS级 ...
  if (containerType === 6 || raw.includes('型号：') || raw.includes('评级：')) {
    const tierMatch = raw.match(/评级[：:]\s*([A-Z]{1,3})\s*级?/i);
    const tier = tierMatch ? tierMatch[1].toUpperCase() : '';
    return tier
      ? `Trang phục Tank: ${viName} (Hạng ${tier}).\nTrang bị tại Gara → Trang phục để đổi ngoại hình chiến đấu.`
      : `Trang phục Tank: ${viName}.\nTrang bị tại Gara → Trang phục để đổi ngoại hình chiến đấu.`;
  }

  // 2. Tank Card: 在包裹中使用，获得“...”这辆坦克
  const cardMatch = raw.match(/获得[“"]([^”"]+)[”"]这辆坦克/);
  if (cardMatch) {
    const tankVi = replaceCnTerms(cardMatch[1]);
    const cleanTank = CJK_RE.test(tankVi) ? viName : tankVi;
    return `Sử dụng trong Túi đồ để mở khóa Tank ${cleanTank}.`;
  }

  // 3. Lv.6 Exclusive upgrade material: ...专属升六级材料 / 六级升级专属材料
  if (raw.includes('升六级') || raw.includes('六级升级') || raw.includes('升级到6级')) {
    const owner = replaceCnTerms(raw.split(/专属|升六级|六级/)[0] || '');
    const cleanOwner = !CJK_RE.test(owner) && owner.length >= 2 && owner.length <= 28 ? owner : '';
    return cleanOwner
      ? `Nguyên liệu riêng dùng để nâng cấp Tank ${cleanOwner} lên cấp 6.`
      : 'Nguyên liệu riêng quý hiếm dùng để nâng cấp Tank lên cấp 6.';
  }

  // 4. Tank fragment: 集齐...碎片即可...兑换...
  if (raw.includes('碎片') && raw.includes('兑换')) {
    const numMatch = raw.match(/(\d+)/);
    const need = numMatch ? `${numMatch[1]} ` : 'đủ ';
    return `Thu thập ${need}mảnh ghép để đổi Tank tương ứng trong mục Đổi Thưởng.`;
  }

  // 5. Tank Egg / Gacha Box
  if (raw.includes('双击打开') || raw.includes('开启后可获得') || raw.includes('打开可获得') || raw.includes('打开可以获得')) {
    if (raw.includes('助手')) {
      return 'Mở trong Túi đồ để nhận ngẫu nhiên Trợ Thủ chiến đấu cao cấp.';
    }
    if (raw.includes('坦克')) {
      return 'Mở trong Túi đồ để nhận nguyên liệu nâng cấp và có cơ hội nhận Tank vĩnh viễn!';
    }
    return 'Mở trong Túi đồ để nhận phần thưởng ngẫu nhiên hấp dẫn!';
  }

  // 6. Trial skin / card: Mở ra nhận 30 ngày dùng thử ...
  if (raw.includes('Mở ra nhận') && raw.includes('dùng thử')) {
    const cleaned = replaceCnTerms(raw).replace(/[\u4e00-\u9fff]+/g, '').replace(/\s{2,}/g, ' ').trim();
    if (cleaned) return cleaned;
  }

  // 7. Upgrade materials
  if (raw.includes('坦克') && (raw.includes('材料') || raw.includes('强化'))) {
    return 'Nguyên liệu dùng để nâng cấp và cường hóa sức mạnh Tank.';
  }
  if (raw.includes('技能升级')) {
    return 'Nguyên liệu dùng để nâng cấp kỹ năng Tank.';
  }
  if (raw.includes('助手')) {
    return 'Vật phẩm hỗ trợ nâng cấp và tăng sức mạnh cho Trợ Thủ.';
  }
  if (raw.includes('兑换')) {
    return 'Vật phẩm sự kiện dùng để đổi phần thưởng giá trị trong mục Đổi Thưởng.';
  }

  // 8. General fallback — never leave Chinese characters visible!
  const attempt = replaceCnTerms(raw);
  if (!CJK_RE.test(attempt)) return attempt;
  if (containerType === 3) return 'Nguyên liệu nâng cấp dùng trong Bang Bang 43.';
  if (containerType === 6) return 'Trang phục Tank dùng tại Gara → Trang phục.';
  if (containerType === 5) return 'Trợ thủ chiến đấu hỗ trợ gia tăng chỉ số cho Tank.';
  if (containerType === 9) return 'Hào quang trang trí đặc biệt cho Tank.';
  if (containerType === 10) return 'Tinh thể khảm bảng giúp gia tăng chỉ số chiến đấu cho Tank.';
  return 'Vật phẩm dùng trong Bang Bang 43.';
}

export function fallbackIconUrlForItem(item, def, bagType) {
  const tid = Number(item?.templateId || def?.itemId || 0);
  if (ITEM_VI_OVERRIDES[tid]?.[2]) return ITEM_VI_OVERRIDES[tid][2];
  if ((tid >= 5500002 && tid <= 5500008) || (tid >= 5500012 && tid <= 5500014)) return `/login_override/icons/halo_${tid}.png`;
  const ct = Number(bagType || def?.containerType || 0);
  const name = String(def?.name || '').toLowerCase();
  if (ct === 10 || (tid >= 5610000 && tid <= 5699999)) return '/login_override/icons/crystals/5650105.png?v=3';
  if (ct === 9 || (tid >= 5500000 && tid <= 5599999)) return '/login_override/icons/halo_5500002.png';
  if (ct === 6 || (tid >= 2900000 && tid <= 3199999)) return '/login_override/icons/skin_ticket_ss.png';
  if (ct === 5 || (tid >= 4300000 && tid <= 4499999)) return '/html5/assets_fvn/items/icon_zhushou_jingyan02.webp';
  if (name.includes('trứng')) return '/html5/assets_fvn/items/suijiegg.webp';
  if (name.includes('rương') || name.includes('hộp') || name.includes('gói')) return '/html5/assets_fvn/items/eggbox_01.webp';
  if (ct === 3 || (tid >= 3000000 && tid <= 4999999)) {
    if (tid >= 3000011 && tid <= 3000019) return '/login_override/icons/items/icon_upitem_b_01.png';
    if (tid >= 3000031 && tid <= 3000059) return '/html5/assets_fvn/items/icon_upitem_f_02.webp';
    return '/html5/assets_fvn/items/icon_upitem_a_03.webp';
  }
  return '/html5/assets_fvn/items/gift_day.webp';
}

export async function applyVietnameseItemLocaleAndIcons(assets) {
  if (!assets) return;
  // 1. Register recovered icon map from JSON (generated from pack/a/l/it + assets_fvn/items)
  let recoveredMap = {};
  try {
    const res = await fetch('/login_override/icons/recovered_icons.json?v=1', { cache: 'no-cache' });
    if (res.ok) recoveredMap = await res.json();
  } catch {}

  const registerIcon = (logical, url) => {
    if (!logical || !url) return;
    const obj = { logical, url, exists: true, width: 100, height: 100, transparent: false };
    assets.resources?.set?.(logical, obj);
    assets.resources?.set?.(url, obj);
  };

  for (const [logical, url] of Object.entries(recoveredMap || {})) {
    registerIcon(logical, url);
  }

  // 2. Patch all 11 Lv5 crystals (bypass Cloudflare 30-day cached 404)
  const lv5Crystals = [
    [5650101, 'zh_CN/icon/item/js_hgj05.png'],
    [5650103, 'zh_CN/icon/item/js_hyh05.png'],
    [5650104, 'zh_CN/icon/item/js_hjx05.png'],
    [5650105, 'zh_CN/icon/item/js_hfg05.png'],
    [5650205, 'zh_CN/icon/item/js_lwf05.png'],
    [5650206, 'zh_CN/icon/item/js_lss05.png'],
    [5650208, 'zh_CN/icon/item/js_hpx05.png'],
    [5650209, 'zh_CN/icon/item/js_lff05.png'],
    [5650309, 'zh_CN/icon/item/js_hsm05.png'],
    [5650311, 'zh_CN/icon/item/js_hpb05.png'],
    [5650312, 'zh_CN/icon/item/js_hfc05.png'],
  ];
  for (const [cid, logical] of lv5Crystals) {
    const key = String(cid);
    const freshIcon = { logical, url: `/login_override/icons/crystals/${cid}.png?v=3`, exists: true, width: 100, height: 100, transparent: false };
    if (assets.crystals?.items?.[key]) {
      assets.crystals.items[key] = { ...assets.crystals.items[key], icon: freshIcon };
    }
    if (assets.garage?.items?.[key]) {
      assets.garage.items[key] = { ...assets.garage.items[key], icon: logical };
    }
    assets.resources?.set?.(logical, freshIcon);
    assets.resources?.set?.(freshIcon.url, freshIcon);
  }

  // 3. Ensure synthetic/missing definitions exist in garage.items
  const items = assets.garage?.items;
  if (items) {
    for (const [idStr, tuple] of Object.entries(ITEM_VI_OVERRIDES)) {
      const id = Number(idStr);
      const [viName, viDesc, customUrl] = tuple;
      if (!items[idStr]) {
        const logical = `bb43/override_${id}.png`;
        items[idStr] = {
          itemId: id,
          name: viName,
          description: viDesc,
          icon: logical,
          type: id === 2019999 ? 20 : 26,
          containerType: id >= 3000000 && id < 4000000 ? 3 : 2,
          quality: 5,
          stackMax: 999,
        };
        if (customUrl) registerIcon(logical, customUrl);
      } else if (customUrl) {
        const logical = items[idStr].icon || `bb43/override_${id}.png`;
        items[idStr].icon = logical;
        registerIcon(logical, customUrl);
      }
    }

    // 4. Localize EVERY item in garage.items to Vietnamese and ensure valid icon resource
    for (const [key, item] of Object.entries(items)) {
      if (!item || typeof item !== 'object') continue;
      const tid = Number(item.itemId || key || 0);
      const ct = Number(item.containerType || 0);
      const viName = translateNameVi(tid, item.name, ct);
      const viDesc = translateDescVi(tid, item.description, viName, ct);
      item.name = viName;
      item.description = viDesc;
      const icKey = item.icon;
      const hasRes = icKey && assets.resources?.get?.(icKey)?.url;
      if (!hasRes) {
        const fbUrl = fallbackIconUrlForItem({ templateId: tid }, item, ct);
        const logical = icKey || `bb43/fb_${tid}.png`;
        item.icon = logical;
        registerIcon(logical, fbUrl);
      }
    }
  }
}
