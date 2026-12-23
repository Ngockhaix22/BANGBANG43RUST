// fvn_events.js — Godot-matched Lobby Events Strip, Daily Dropdown & Single-Panel Modals
// Reference: Godot ui/lobby.gd, ui/events.gd, ui/bonfire.gd, ui/fair*.gd, ui/training.gd, ui/quest.gd

const BASE = './assets_fvn';
const P = `${BASE}/panels`;
const P2 = `${BASE}/panels2`;
const IT = `${BASE}/items`;
const H = `${BASE}/hud`;
const I = `${BASE}/island`;
const XMAS = `${BASE}/christmas`;

const EVENT_TABS = [
  { id: 'christmas', label: 'Sự Kiện Giáng Sinh', icon: `${XMAS}/xmas_event_btn_compact.png` },
  { id: 'growth',    label: 'Trưởng Thành',  icon: `${BASE}/ev_growth.png` },
  { id: 'sign',      label: 'Báo Danh Ngày', icon: `${P2}/daily_online.png` },
  { id: 'bonfire',   label: 'Sự Kiện Giáng Sinh', icon: `${XMAS}/xmas_event_btn_compact.png` },
  { id: 'newbie',    label: 'Tân Thủ 30N',   icon: `${P}/nb_act.png` },
  { id: 'card',      label: 'Thẻ Tháng',     icon: `${BASE}/ev_monthly.png` },
  { id: 'accum',     label: 'Nạp Tích Lũy',  icon: `${BASE}/ev_topup.png` },
  { id: 'vip',       label: 'VIP',           icon: `${BASE}/ev_vip.png` },
  { id: 'first',     label: 'Nạp Đầu',       icon: `${BASE}/gift.png` },
  { id: 'exchange',  label: 'Đổi & Gift Code', icon: `${H}/main_changemoney.png` },
  { id: 'prize',     label: 'Vui Đổi Thưởng',  icon: `${H}/main_actaward.png` },
  { id: 'training',  label: 'Học Viện Tân Thủ', icon: `${H}/training.png` },
  { id: 'quest',     label: 'Nhiệm Vụ',        icon: `${H}/col_quest.png` },
  { id: 'daily_act', label: 'Độ Hoạt Động Ngày', icon: `${H}/main_livepoint.png` },
  { id: 'wheel',     label: 'Bóng Thần Bí',    icon: `${H}/gambling_0.png` },
];
const VALID_EVENT_TABS = new Set(EVENT_TABS.map(t => t.id));

// Newbie 30-day data
const NEWBIE_BOXES = [
  [58, 154, 0], [175, 154, 0], [292, 154, 0], [410, 154, 0], [525, 154, 0], [642, 154, 0],
  [134, 272, 1], [295, 272, 1], [457, 272, 1], [618, 272, 1],
];
const NEWBIE_DETAIL_XY = [[30, 446], [108, 446], [188, 446], [265, 446], [345, 446], [423, 446]];
const NEWBIE_STAGES = [
  { day: 1,  tag: '1K Xu + NL', icon: `${IT}/icon_upitem_a_01.webp`, rewards: [
    ['Xu Thường', '1.000', `${P}/ev_aw_money.png`], ['Xu Khóa', '1.000', `${IT}/icon_liquan.webp`],
    ['Mảnh Sắt', 100, `${IT}/icon_upitem_a_01.webp`], ['Thủy Tinh Moonlight', 10, `${IT}/icon_jiaxingcailiao02.webp`],
    ['Thạch Anh Mặt Trời', 10, `${IT}/icon_skillitem_01.webp`], ['Bạc', '50.000', `${IT}/chuxuguan.webp`],
  ]},
  { day: 2,  tag: '1K Xu + NL', icon: `${IT}/icon_skillitem_01.webp`, rewards: [
    ['Xu Thường', '1.000', `${P}/ev_aw_money.png`], ['Xu Khóa', '1.000', `${IT}/icon_liquan.webp`],
    ['Mảnh Đồng', 120, `${IT}/icon_upitem_f_01.webp`], ['Thạch Anh Mặt Trời', 15, `${IT}/icon_skillitem_01.webp`],
    ['Thủy Tinh Moonlight', 15, `${IT}/icon_jiaxingcailiao02.webp`], ['Bạc', '80.000', `${IT}/chuxuguan.webp`],
  ]},
  { day: 3,  tag: '1K Xu + NL', icon: `${IT}/icon_upitem_a_03.webp`, rewards: [
    ['Xu Thường', '1.000', `${P}/ev_aw_money.png`], ['Xu Khóa', '1.000', `${IT}/icon_liquan.webp`],
    ['Mảnh Thép', 150, `${IT}/icon_upitem_a_03.webp`], ['Thạch Anh Mặt Trời', 20, `${IT}/icon_skillitem_01.webp`],
    ['Thủy Tinh Moonlight', 20, `${IT}/icon_jiaxingcailiao02.webp`], ['Bạc', '100.000', `${IT}/chuxuguan.webp`],
  ]},
  { day: 4,  tag: '1K Xu + NL', icon: `${IT}/icon_upitem_f_02.webp`, rewards: [
    ['Xu Thường', '1.000', `${P}/ev_aw_money.png`], ['Xu Khóa', '1.000', `${IT}/icon_liquan.webp`],
    ['Carbon', 180, `${IT}/icon_upitem_f_02.webp`], ['Thạch Anh Mặt Trời', 25, `${IT}/icon_skillitem_01.webp`],
    ['Thủy Tinh Moonlight', 25, `${IT}/icon_jiaxingcailiao02.webp`], ['Bạc', '120.000', `${IT}/chuxuguan.webp`],
  ]},
  { day: 5,  tag: '1K Xu + LV6', icon: '/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2', rewards: [
    ['Xu Thường', '1.000', `${P}/ev_aw_money.png`], ['Xu Khóa', '1.000', `${IT}/icon_liquan.webp`],
    ['Alumin', 200, `${IT}/icon_upitem_a_03.webp`], ['Volfram (NL LV.6)', 15, '/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2'],
    ['Thạch Anh Mặt Trời', 30, `${IT}/icon_skillitem_01.webp`], ['Bạc', '150.000', `${IT}/chuxuguan.webp`],
  ]},
  { day: 6,  tag: '1K Xu + LV6', icon: `${IT}/icon_jiaxingcailiao01.webp`, rewards: [
    ['Xu Thường', '1.000', `${P}/ev_aw_money.png`], ['Xu Khóa', '1.000', `${IT}/icon_liquan.webp`],
    ['Volfram (NL LV.6)', 20, '/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2'], ['Thạch Anh Mặt Trời', 35, `${IT}/icon_skillitem_01.webp`],
    ['Thủy Tinh Moonlight', 35, `${IT}/icon_jiaxingcailiao02.webp`], ['Bạc', '180.000', `${IT}/chuxuguan.webp`],
  ]},
  { day: 7,  tag: '1K Xu + Vé', icon: `${IT}/meirongquan.webp`, rewards: [
    ['Xu Thường', '1.000', `${P}/ev_aw_money.png`], ['Xu Khóa', '1.000', `${IT}/icon_liquan.webp`],
    ['Volfram (NL LV.6)', 30, '/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2'], ['Thạch Anh Mặt Trời', 40, `${IT}/icon_skillitem_01.webp`],
    ['Thủy Tinh Moonlight', 40, `${IT}/icon_jiaxingcailiao02.webp`], ['Phiếu Đổi Skin', 5, `${IT}/meirongquan.webp`],
  ]},
  { day: 14, tag: '1K Xu + NL', icon: '/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2', rewards: [
    ['Xu Thường', '1.000', `${P}/ev_aw_money.png`], ['Xu Khóa', '1.000', `${IT}/icon_liquan.webp`],
    ['Volfram (NL LV.6)', 40, '/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2'], ['Mảnh Thép', 300, `${IT}/icon_upitem_a_03.webp`],
    ['Thạch Anh Mặt Trời', 50, `${IT}/icon_skillitem_01.webp`], ['Thủy Tinh Moonlight', 50, `${IT}/icon_jiaxingcailiao02.webp`],
  ]},
  { day: 21, tag: '1K Xu + Vé', icon: `${IT}/meirongquan.webp`, rewards: [
    ['Xu Thường', '1.000', `${P}/ev_aw_money.png`], ['Xu Khóa', '1.000', `${IT}/icon_liquan.webp`],
    ['Volfram (NL LV.6)', 60, '/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2'], ['Thạch Anh Mặt Trời', 60, `${IT}/icon_skillitem_01.webp`],
    ['Thủy Tinh Moonlight', 60, `${IT}/icon_jiaxingcailiao02.webp`], ['Phiếu Đổi Skin', 10, `${IT}/meirongquan.webp`],
  ]},
  { day: 30, tag: '10K Xu + SSS', icon: '/login_override/icons/skin_ticket_sss.png', rewards: [
    ['Xu Thường', '10.000', `${P}/ev_aw_money.png`], ['Xu Khóa', '10.000', `${IT}/icon_liquan.webp`],
    ['Volfram (NL LV.6)', 100, '/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2'], ['Thạch Anh Mặt Trời', 100, `${IT}/icon_skillitem_01.webp`],
    ['Thủy Tinh Moonlight', 100, `${IT}/icon_jiaxingcailiao02.webp`], ['Phiếu Skin Cao Cấp', 5, '/login_override/icons/skin_ticket_sss.png'],
  ]},
];

const MYSTERY_EGG_ICON = '/login_override/icons/mystery_tank_egg.png';
const GROWTH_ROWS = [
  { id: 'lv5',  level: 5,  title: 'Đạt cấp nhân vật Lv.5',  rewards: [
    ['Xu Vàng', '1.000', `${BASE}/shop/shop_money.png`],
    ['Xu Khóa', '1.000', `${IT}/icon_liquan.webp`],
    ['Bạc', '1.000.000', `${P}/ev_aw_money.png`],
    ['Trứng Ngẫu Nhiên', '1', MYSTERY_EGG_ICON],
  ] },
  { id: 'lv10', level: 10, title: 'Đạt cấp nhân vật Lv.10', rewards: [
    ['Xu Vàng', '2.000', `${BASE}/shop/shop_money.png`],
    ['Xu Khóa', '2.000', `${IT}/icon_liquan.webp`],
    ['Bạc', '2.000.000', `${P}/ev_aw_money.png`],
    ['Trứng Ngẫu Nhiên', '1', MYSTERY_EGG_ICON],
  ] },
  { id: 'lv15', level: 15, title: 'Đạt cấp nhân vật Lv.15', rewards: [
    ['Xu Vàng', '3.500', `${BASE}/shop/shop_money.png`],
    ['Xu Khóa', '3.500', `${IT}/icon_liquan.webp`],
    ['Bạc', '3.500.000', `${P}/ev_aw_money.png`],
    ['Trứng Ngẫu Nhiên', '2', MYSTERY_EGG_ICON],
  ] },
  { id: 'lv20', level: 20, title: 'Đạt cấp nhân vật Lv.20', rewards: [
    ['Xu Vàng', '5.000', `${BASE}/shop/shop_money.png`],
    ['Xu Khóa', '5.000', `${IT}/icon_liquan.webp`],
    ['Bạc', '5.000.000', `${P}/ev_aw_money.png`],
    ['Trứng Ngẫu Nhiên', '2', MYSTERY_EGG_ICON],
  ] },
  { id: 'lv25', level: 25, title: 'Đạt cấp nhân vật Lv.25', rewards: [
    ['Xu Vàng', '7.500', `${BASE}/shop/shop_money.png`],
    ['Xu Khóa', '7.500', `${IT}/icon_liquan.webp`],
    ['Bạc', '7.500.000', `${P}/ev_aw_money.png`],
    ['Trứng Ngẫu Nhiên', '3', MYSTERY_EGG_ICON],
  ] },
  { id: 'lv30', level: 30, title: 'Đạt cấp nhân vật Lv.30', rewards: [
    ['Xu Vàng', '10.000', `${BASE}/shop/shop_money.png`],
    ['Xu Khóa', '10.000', `${IT}/icon_liquan.webp`],
    ['Bạc', '10.000.000', `${P}/ev_aw_money.png`],
    ['Trứng Ngẫu Nhiên', '5', MYSTERY_EGG_ICON],
  ] },
];

// Exact 8 Godot Nạp Tích Lũy tiers & item icons from pack/a/l/events.json
const ACCUM_TIERS = [
  { idx: 0, xu: 2000,   title: 'Tích nạp 2000 xu',   rewards: [
    ['Trứng Tank Ngẫu Nhiên', 1, `${IT}/suijiegg.webp`, 4], ['Hồng bảo', 50, `${IT}/icon_upitem_f_02.webp`, 1],
    ['Mảnh Thép', 50, `${IT}/icon_upitem_a_03.webp`, 1], ['Thạch anh mặt trời', 3, `${IT}/icon_skillitem_01.webp`, 3],
    ['Phiếu đổi Skin Tank', 10, `${IT}/meirongquan.webp`, 2], ['Chip Siêu Dẫn No.3', 3, `${IT}/icon_zhushou_jingyan03.webp`, 2],
    ['Tinh Thể Siêu Năng lv1', 3, `${IT}/icon_zhushou_qianghua01.webp`, 1], ['100 xu khóa', 1, `${IT}/icon_liquan.webp`, 3],
  ]},
  { idx: 1, xu: 6000,   title: 'Tích nạp 6000 xu',   rewards: [
    ['Nữ Thần Mặt Trời', 1, `${IT}/icon_zs_fuzhu301.webp`, 3], ['Hồng bảo', 100, `${IT}/icon_upitem_f_02.webp`, 1],
    ['Mảnh Thép', 75, `${IT}/icon_upitem_a_03.webp`, 1], ['Thạch anh mặt trời', 5, `${IT}/icon_skillitem_01.webp`, 3],
    ['Phiếu đổi Skin Tank', 20, `${IT}/meirongquan.webp`, 2], ['Trứng Tank Ngẫu Nhiên', 1, `${IT}/suijiegg.webp`, 4],
    ['Nano Đông Lạnh No.1', 10, `${IT}/icon_zhushou_jinhua1.webp`, 2], ['300 xu khóa', 1, `${IT}/icon_liquan.webp`, 3],
  ]},
  { idx: 2, xu: 10000,  title: 'Tích nạp 10000 xu',  rewards: [
    ['Gói Tank Ngẫu Nhiên', 1, `${IT}/suijiegg02.webp`, 4], ['Hồng bảo', 250, `${IT}/icon_upitem_f_02.webp`, 1],
    ['Mảnh Thép', 100, `${IT}/icon_upitem_a_03.webp`, 1], ['Thạch anh mặt trời', 8, `${IT}/icon_skillitem_01.webp`, 3],
    ['Phiếu đổi Skin Tank', 50, `${IT}/meirongquan.webp`, 2], ['Tinh Thể Siêu Năng lv2', 5, `${IT}/icon_zhushou_qianghua02.webp`, 1],
    ['Nano Đông Lạnh No.2', 5, `${IT}/icon_zhushou_jinhua2.webp`, 2], ['500 xu khóa', 1, `${IT}/icon_liquan.webp`, 3],
  ]},
  { idx: 3, xu: 20000,  title: 'Tích nạp 20000 xu',  rewards: [
    ['Gloomy', 1, `${IT}/icon_zs_gongji402.webp`, 3], ['Hồng bảo', 750, `${IT}/icon_upitem_f_02.webp`, 1],
    ['Mảnh Thép', 250, `${IT}/icon_upitem_a_03.webp`, 1], ['Thạch anh mặt trời', 12, `${IT}/icon_skillitem_01.webp`, 3],
    ['Phiếu đổi Skin Tank', 80, `${IT}/meirongquan.webp`, 2], ['Gói Ưu Đãi Trợ Thủ', 1, `${IT}/gift_zhushouyouhui.webp`, 3],
    ['Gói Tank Ngẫu Nhiên', 1, `${IT}/suijiegg02.webp`, 4], ['1000 xu khóa', 1, `${IT}/icon_liquan.webp`, 3],
  ]},
  { idx: 4, xu: 60000,  title: 'Tích nạp 60000 xu',  rewards: [
    ['Rương Siêu Tank', 1, `${IT}/gift_pvp1.webp`, 3], ['Hồng bảo', 1500, `${IT}/icon_upitem_f_02.webp`, 1],
    ['Mảnh Thép', 500, `${IT}/icon_upitem_a_03.webp`, 1], ['Thạch anh mặt trời', 20, `${IT}/icon_skillitem_01.webp`, 3],
    ['Phiếu đổi Skin Tank', 130, `${IT}/meirongquan.webp`, 2], ['Gói Ưu Đãi Trợ Thủ', 2, `${IT}/gift_zhushouyouhui.webp`, 3],
    ['Nano Đông Lạnh No.3', 3, `${IT}/icon_zhushou_jinhua3.webp`, 3], ['3000 xu khóa', 1, `${IT}/icon_liquan.webp`, 3],
  ]},
  { idx: 5, xu: 100000, title: 'Tích nạp 100000 xu', rewards: [
    ['Ngựa Lửa', 1, `${IT}/icon_zs_gongji501.webp`, 3], ['Hồng bảo', 2500, `${IT}/icon_upitem_f_02.webp`, 1],
    ['Mảnh Thép', 750, `${IT}/icon_upitem_a_03.webp`, 1], ['Thạch anh mặt trời', 30, `${IT}/icon_skillitem_01.webp`, 3],
    ['Phiếu đổi Skin Tank', 180, `${IT}/meirongquan.webp`, 2], ['Gói Ưu Đãi Trợ Thủ', 3, `${IT}/gift_zhushouyouhui.webp`, 3],
    ['Rương Siêu Tank', 1, `${IT}/gift_pvp1.webp`, 3], ['5000 xu khóa', 1, `${IT}/icon_liquan.webp`, 3],
  ]},
  { idx: 6, xu: 200000, title: 'Tích nạp 200000 xu', rewards: [
    ['Rương Tank Tích Lũy Lv.1', 1, `${IT}/gift_shenmiqiu04.webp`, 3], ['Hồng bảo', 5000, `${IT}/icon_upitem_f_02.webp`, 1],
    ['Mảnh Thép', 1500, `${IT}/icon_upitem_a_03.webp`, 1], ['Thạch anh mặt trời', 50, `${IT}/icon_skillitem_01.webp`, 3],
    ['Phiếu đổi Skin Tank', 230, `${IT}/meirongquan.webp`, 2], ['Gói Ưu Đãi Trợ Thủ', 5, `${IT}/gift_zhushouyouhui.webp`, 3],
    ['Nano Đông Lạnh No.8', 3, `${IT}/icon_zhushou_jinhua8.webp`, 4], ['10000 xu khóa', 1, `${IT}/icon_liquan.webp`, 4],
  ]},
  { idx: 7, xu: 400000, title: 'Tích nạp 400000 xu', rewards: [
    ['Rương Tank Tích Lũy Lv.2', 1, `${IT}/gift_shenmiqiu05.webp`, 3], ['Hồng bảo', 7500, `${IT}/icon_upitem_f_02.webp`, 1],
    ['Mảnh Thép', 2500, `${IT}/icon_upitem_a_03.webp`, 1], ['Thạch anh mặt trời', 100, `${IT}/icon_skillitem_01.webp`, 3],
    ['Phiếu đổi Skin Tank', 500, `${IT}/meirongquan.webp`, 2], ['Gói Ưu Đãi Trợ Thủ', 8, `${IT}/gift_zhushouyouhui.webp`, 3],
    ['Nano Đông Lạnh No.9', 3, `${IT}/icon_zhushou_jinhua9.webp`, 5], ['10000 xu khóa', 2, `${IT}/icon_liquan.webp`, 4],
  ]},
];

const FIRST_REWARDS = [
  ['Trứng Tank Ngẫu Nhiên', 'x1', `${IT}/suijiegg.webp`],
  ['Tinh Linh Vu Độc', 'x1', `${IT}/icon_zs_gongji201.webp`],
  ['Thẻ VIP Tuần', 'x1', `${IT}/vip02_t.webp`],
  ['200 xu khóa', 'x1', `${IT}/icon_liquan.webp`],
];

// Image 6 — Exact Godot Học Viện Tân Thủ data from ui/training_atlas.gd
const TRAINING_MAPS = {
  82:  ['Luyện Vui Vẻ', 'Đấu Vui Vẻ: phá chướng ngại, nhặt vp, thẻ điểm, tích lũy để phân hạng và nhận thưởng theo điểm'],
  101: ['Luyện Nhiệt Huyết', 'TIPS: Tiêu diệt đối phương để giành điểm số và phần thắng!'],
  102: ['Luyện Căn Cứ', 'TIPS: Phá huỷ căn cứ địch là thắng ngay. Hết giờ mà hai căn cứ chưa bị phá hết thì bên còn nhiều máu căn cứ hơn thắng.'],
  103: ['Luyện Cứ Điểm', 'TIPS: Chiếm lĩnh và bảo vệ nhiều cứ điểm hơn, theo thời gian sẽ tăng thêm điểm, tích lũy đạt 1000 điểm sẽ thắng.'],
  150: ['Luyện Nhiệt Huyết [Căn Cứ Diễn Tập]', 'Căn Cứ Diễn Tập: tránh đòn tấn công của địch, tìm cơ hội hạ Tank địch'],
  151: ['Luyện Nhiệt Huyết [Di Chỉ Khảo Cổ]', 'Di Chỉ Khảo Cổ: dựa vào khối đá lớn giữa bản đồ để vòng đánh địch, phá rương cứu thương trước là lựa chọn không tồi'],
  152: ['Luyện Nhiệt Huyết [Băng Thiên Tuyết Địa]', 'Băng Thiên Tuyết Địa: có ba đường trên, giữa, dưới; dồn quân tiêu diệt từng nhóm địch. Chú ý rương cứu thương trong căn cứ địch'],
  153: ['Luyện Nhiệt Huyết [Di Ngôn Maya]', 'Di Ngôn Maya: phá các viên gạch xếp thành chữ 2013 để tìm rương cứu thương, dựa vào nó cầm cự với địch'],
  166: ['Luyện Căn Cứ [Tranh Đoạt Mỏ Khoáng]', 'Tranh Đoạt Mỏ Khoáng: phá hủy cứ địa địch, phá rương cứu thương và Tháp Pháo địch'],
  167: ['Luyện Căn Cứ [Di Chỉ Maya]', 'Di Chỉ Maya: Nắm bắt tháp pháo khu giữa để tạo ưu thế hạ địch'],
  168: ['Luyện Căn Cứ [DOTA Địa Cực]', 'DOTA Địa Cực: phá tháp pháo tên lửa ở đường giữa sẽ có ưu thế lớn; đánh thẳng không được thì thử đánh lén từ đường biên'],
  175: ['Luyện Cứ Điểm [Việt Dã]', 'Việt Dã: Thi đấu kịch liệt, chiếm lĩnh cứ điểm duy nhất và bảo vệ nó cho đến khi đạt 1000 điểm để giành chiến thắng!'],
};
const TRAINING_LISTS = {
  hot:   [101, 150, 151, 152, 153],
  base:  [102, 166, 167, 168],
  flag:  [103, 175],
  happy: [82],
};

// Image 10 — 10 Bóng Thần Bí wheel items (synced with server progression_extras.WHEEL_POOL, includes Bong Bóng Vòng Quay)
const WHEEL_ITEMS = [
  { name: 'Bong Bóng Vòng Quay',    qty: 1,      icon: `${IT}/shenmiqiu.webp`, rare: true },
  { name: '1.000 Xu Khóa',          qty: 1,      icon: `${IT}/icon_liquan.webp` },
  { name: 'Vé Quét Phó Bản',        qty: 5,      icon: `${IT}/saodangquan.webp` },
  { name: 'Thẻ x2 EXP (1 Ngày)',    qty: 1,      icon: `${IT}/shuangbei02_t.webp` },
  { name: '100.000 Bạc',            qty: 1,      icon: `${IT}/chuxuguan.webp` },
  { name: 'Thạch Anh Mặt Trời',     qty: 3,      icon: `${IT}/icon_skillitem_01.webp` },
  { name: 'Mảnh Sắt',               qty: 50,     icon: `${IT}/icon_upitem_a_01.webp` },
  { name: 'Hồng Bảo',               qty: 30,     icon: `${IT}/icon_upitem_f_02.webp` },
  { name: 'Bóng Thần Bí',           qty: 2,      icon: `${IT}/shenmiqiu.webp` },
  { name: '300 Xu Khóa',            qty: 1,      icon: `${IT}/icon_liquan.webp` },
];
const WHEEL_ITEM_AT = [
  [197, 40], [284, 78], [351, 163], [347, 251], [291, 336],
  [197, 370], [103, 336], [47, 251], [43, 163], [109, 78],
];

// Local state
const store = {
  charName: 'BBer',
  charLevel: 1,
  vipLevel: 0,
  vipPoints: 0,
  activeTab: 'sign',
  vipPrivOpen: false,
  vipPrivPage: 1,
  newbiePick: 0,
  accumPick: 0,
  ruleOpen: false,
  exchangeTab: 'giftcode',
  giftCodeMsg: '',
  giftCodeOk: false,
  trainTopTab: 'pvp',
  trainMode: 'hot',
  trainMapId: 101,
  questCat: 'main',
  wheelCount: 1,
  wheelWedge: 0,
  wheelSpinning: false,
  bonfirePoints: 0,
  bonfireRule: false,
  xmas: null,
  xmasLoading: false,
  xmasBusyOffer: '',
  eventsLoaded: false,
  eventsLoading: false,
  eventsAccountId: '',
  serverClaimedGrowth: new Set(),
  serverClaimedNewbie: new Set(),
  serverLoginDays: 1,
};

function storageKey(suffix) {
  const user = (store.charName || 'guest').replace(/[^a-zA-Z0-9_-]/g, '_');
  const now = new Date();
  return `fvn_ev_${user}_${now.getFullYear()}_${now.getMonth() + 1}_${suffix}`;
}
function readSet(key) {
  try { return new Set(JSON.parse(localStorage.getItem(key) || '[]')); } catch { return new Set(); }
}
function writeSet(key, set) {
  try { localStorage.setItem(key, JSON.stringify([...set])); } catch {}
}
const getSignedDays = () => readSet(storageKey('sign_days'));
const getClaimedChests = () => readSet(storageKey('sign_chests'));
const getClaimedGrowth = () => store.serverClaimedGrowth;
const getClaimedNewbie = () => store.serverClaimedNewbie;

function applyServerEventState(data) {
  if (!data || typeof data !== 'object') return;
  const claimedObj = data.claimed && typeof data.claimed === 'object' ? data.claimed : null;
  if (claimedObj) {
    const gSet = new Set();
    const nSet = new Set();
    for (const [k, v] of Object.entries(claimedObj)) {
      if (v !== true) continue;
      if (k.startsWith('growth:')) gSet.add(k.slice(7));
      else if (k.startsWith('newbie:')) {
        const d = Number(k.slice(7));
        if (Number.isFinite(d) && d > 0) nSet.add(d);
      }
    }
    store.serverClaimedGrowth = gSet;
    store.serverClaimedNewbie = nSet;
  }
  if (Number.isFinite(Number(data.login_days)) && Number(data.login_days) >= 1) {
    store.serverLoginDays = Math.max(1, Math.floor(Number(data.login_days)));
  }
  store.eventsLoaded = true;
}

let _eventsFetchPromise = null;
let _eventsWantAutoPickNewbie = false;

async function loadEventsState(rerender = true, autoPickNewbie = false) {
  if (autoPickNewbie) _eventsWantAutoPickNewbie = true;
  if (_eventsFetchPromise) return _eventsFetchPromise;
  store.eventsLoading = true;
  _eventsFetchPromise = (async () => {
    try {
      const res = await fetch('/api/events/state', { credentials: 'same-origin', cache: 'no-store' });
      if (!res.ok) return;
      const data = await res.json().catch(() => null);
      if (data?.success) {
        applyServerEventState(data);
        store.eventsAccountId = store.charAccountId || store.eventsAccountId;
        if (_eventsWantAutoPickNewbie) {
          _eventsWantAutoPickNewbie = false;
          const nextIdx = NEWBIE_STAGES.findIndex(st => store.serverLoginDays >= st.day && !store.serverClaimedNewbie.has(st.day));
          if (nextIdx >= 0) store.newbiePick = nextIdx;
        }
        refreshBadges();
        if (!overlay.hidden && (store.activeTab === 'growth' || store.activeTab === 'newbie')) {
          renderModal();
        }
      }
    } catch {}
    finally {
      store.eventsLoading = false;
      _eventsFetchPromise = null;
    }
  })();
  return _eventsFetchPromise;
}
// Preload immediately if session cookie is already present.
loadEventsState(false, false);

function isTabDue(tabId) {
  const today = new Date().getDate();
  if (tabId === 'sign') return !getSignedDays().has(today);
  if (tabId === 'growth') {
    const claimed = getClaimedGrowth();
    return GROWTH_ROWS.some(r => store.charLevel >= r.level && !claimed.has(r.id));
  }
  if (tabId === 'newbie') {
    const claimed = getClaimedNewbie();
    const days = Math.max(1, Number(store.serverLoginDays) || 1);
    return NEWBIE_STAGES.some(st => days >= st.day && !claimed.has(st.day));
  }
  if (tabId === 'first') return true;
  return false;
}

// Toast helper (Godot WordTip centered cyan banner)
let toastTimer = null;
const toastEl = document.createElement('div');
toastEl.className = 'fvn-events-toast';
toastEl.setAttribute('role', 'status');
toastEl.setAttribute('aria-live', 'polite');
document.body.append(toastEl);
function showToast(msg) {
  toastEl.textContent = msg;
  toastEl.classList.remove('show');
  void toastEl.offsetWidth;
  toastEl.classList.add('show');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => toastEl.classList.remove('show'), 2600);
}
window.fvnShowToast = showToast;

// ── Item Acquisition Fly-to-Inventory (TÚI) Effect ──
// When an item is obtained: gradually appears -> leaps upward & enlarges in center screen ->
// hovers with glowing aura -> arcs down into the TÚI inventory button with bounce + ring burst.
let acqLayer = null;
let acqAudioCtx = null;
function ensureAcqLayer() {
  if (!acqLayer || !acqLayer.isConnected) {
    acqLayer = document.createElement('div');
    acqLayer.className = 'bb-acq-layer';
    acqLayer.setAttribute('aria-hidden', 'true');
    document.body.append(acqLayer);
  }
  return acqLayer;
}
function playAcqSound(stage) {
  try {
    if (window.bbAudioMuted) return;
    const AC = window.AudioContext || window.webkitAudioContext;
    if (!AC) return;
    if (!acqAudioCtx) acqAudioCtx = new AC();
    if (acqAudioCtx.state === 'suspended') acqAudioCtx.resume().catch(() => {});
    const now = acqAudioCtx.currentTime;
    if (stage === 'pop') {
      [587.33, 880, 1174.66].forEach((freq, idx) => {
        const osc = acqAudioCtx.createOscillator();
        const gain = acqAudioCtx.createGain();
        osc.type = idx === 2 ? 'sine' : 'triangle';
        osc.frequency.setValueAtTime(freq, now + idx * 0.045);
        gain.gain.setValueAtTime(0.0001, now + idx * 0.045);
        gain.gain.exponentialRampToValueAtTime(0.055, now + idx * 0.045 + 0.02);
        gain.gain.exponentialRampToValueAtTime(0.0001, now + idx * 0.045 + 0.22);
        osc.connect(gain);
        gain.connect(acqAudioCtx.destination);
        osc.start(now + idx * 0.045);
        osc.stop(now + idx * 0.045 + 0.24);
      });
    } else if (stage === 'land') {
      const osc = acqAudioCtx.createOscillator();
      const gain = acqAudioCtx.createGain();
      osc.type = 'sine';
      osc.frequency.setValueAtTime(740, now);
      osc.frequency.exponentialRampToValueAtTime(1320, now + 0.09);
      gain.gain.setValueAtTime(0.0001, now);
      gain.gain.exponentialRampToValueAtTime(0.05, now + 0.015);
      gain.gain.exponentialRampToValueAtTime(0.0001, now + 0.14);
      osc.connect(gain);
      gain.connect(acqAudioCtx.destination);
      osc.start(now);
      osc.stop(now + 0.16);
    }
  } catch {}
}
function getInventoryDockTarget() {
  const btn = document.querySelector('[data-testid="m8-nav-inventory"]');
  if (btn) {
    const r = btn.getBoundingClientRect();
    if (r.width > 8 && r.height > 8 && r.bottom > 0 && r.top < window.innerHeight + 20) {
      return { x: r.left + r.width / 2, y: r.top + r.height / 2, el: btn };
    }
  }
  // Fallback to bottom dock position on the game stage (TÚI sits around x=563/1000 of stage width)
  const stage = document.querySelector('.m8-stage');
  if (stage) {
    const sr = stage.getBoundingClientRect();
    if (sr.width > 100 && sr.height > 100) {
      return { x: sr.left + sr.width * 0.563, y: sr.bottom - 24, el: null };
    }
  }
  return { x: window.innerWidth * 0.56, y: window.innerHeight - 30, el: null };
}
function defaultAcquireIconUrl(item) {
  const kind = String(item?.kind || '').toLowerCase();
  const id = String(item?.id ?? '').toLowerCase();
  const name = String(item?.name || '').toLowerCase();
  if (kind === 'currency' || id === 'cash' || id === '1' && kind === 'currency' || name === 'xu') return `${P}/ev_aw_money.png`;
  if (id === 'golden' || name.includes('bạc')) return `${P}/ev_aw_money.png`;
  if (id === 'gift' || name.includes('xu khóa')) return `${P}/ev_aw_gift.png`;
  return `${P}/ev_aw_box.png`;
}
function spawnAcqSparks(layer, cx, cy, count, isGold, radius = 58) {
  for (let i = 0; i < count; i++) {
    const sp = document.createElement('span');
    sp.className = 'bb-acq-spark' + (isGold ? ' is-gold' : '');
    const ang = (Math.PI * 2 * i) / count + (Math.random() - 0.5) * 0.45;
    const dist = radius * (0.65 + Math.random() * 0.65);
    const dur = 360 + Math.random() * 220;
    const t0 = performance.now();
    layer.append(sp);
    const step = (now) => {
      const p = Math.min(1, (now - t0) / dur);
      const ease = 1 - Math.pow(1 - p, 3);
      const x = cx + Math.cos(ang) * dist * ease;
      const y = cy + Math.sin(ang) * dist * ease - 10 * ease;
      sp.style.transform = `translate3d(${x.toFixed(1)}px,${y.toFixed(1)}px,0) scale(${(1.1 - p * 0.85).toFixed(2)})`;
      sp.style.opacity = String(Math.max(0, 1 - p * 1.1).toFixed(2));
      if (p < 1) requestAnimationFrame(step);
      else sp.remove();
    };
    requestAnimationFrame(step);
  }
}
function buildAcquireIconNode(item) {
  const wrap = document.createElement('div');
  wrap.className = 'bb-acq-icon-wrap';
  const ic = item?.icon;
  if (ic && typeof ic === 'object' && ic.url && ic.frame && ic.width && ic.height) {
    const img = document.createElement('img');
    img.src = ic.url;
    img.alt = item.name || '';
    const f = ic.frame;
    const scale = Math.min(86 / f.w, 86 / f.h);
    Object.assign(img.style, {
      position: 'absolute',
      maxWidth: 'none',
      maxHeight: 'none',
      width: `${ic.width * scale}px`,
      height: `${ic.height * scale}px`,
      left: `${(86 - f.w * scale) / 2 - f.x * scale}px`,
      top: `${(86 - f.h * scale) / 2 - f.y * scale}px`,
    });
    wrap.append(img);
    return wrap;
  }
  const url = (typeof ic === 'string' && ic)
    || (ic && typeof ic === 'object' && ic.url)
    || item?.iconUrl
    || defaultAcquireIconUrl(item);
  const img = document.createElement('img');
  img.className = 'bb-acq-icon-img';
  img.src = url;
  img.alt = item?.name || '';
  img.onerror = () => {
    if (!img.dataset.fallbackDone) {
      img.dataset.fallbackDone = '1';
      img.src = `${P}/ev_aw_box.png`;
    }
  };
  wrap.append(img);
  return wrap;
}
function playItemAcquire(rawItems, opts = {}) {
  const list = (Array.isArray(rawItems) ? rawItems : [rawItems])
    .filter(Boolean)
    .slice(0, 6);
  if (!list.length) return;
  const layer = ensureAcqLayer();
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const centerX = vw * 0.5;
  const centerY = vh * 0.45;
  const count = list.length;
  const spacing = count <= 1 ? 0 : Math.min(118, (vw * 0.62) / Math.max(1, count - 1));

  list.forEach((item, idx) => {
    const delay = idx * 145;
    const spreadX = (idx - (count - 1) / 2) * spacing;
    const isGold = !!(
      item.isGold ||
      item.isMain ||
      item.category === 'skin' ||
      item.category === 'tank' ||
      item.category === 'halo' ||
      item.kind === 'tank'
    );

    setTimeout(() => {
      const flyer = document.createElement('div');
      flyer.className = 'bb-acq-flyer' + (isGold ? ' is-gold' : '');
      const aura = document.createElement('div');
      aura.className = 'bb-acq-aura';
      const rays = document.createElement('div');
      rays.className = 'bb-acq-rays';
      const iconWrap = buildAcquireIconNode(item);
      flyer.append(aura, rays, iconWrap);

      const labelText = String(item.name || '').trim();
      const qty = item.quantity ?? item.count;
      if (labelText) {
        const lbl = document.createElement('div');
        lbl.className = 'bb-acq-label';
        lbl.textContent = labelText;
        if (qty != null && String(qty) !== '' && String(qty) !== '0') {
          const qSpan = document.createElement('span');
          qSpan.className = 'bb-acq-qty';
          qSpan.textContent = `×${qty}`;
          lbl.append(qSpan);
        }
        flyer.append(lbl);
      }

      const startX = centerX + spreadX * 0.42;
      const startY = centerY + 72;
      const holdX = centerX + spreadX;
      const holdY = centerY - 12;

      flyer.style.opacity = '0';
      flyer.style.transform = `translate3d(${startX.toFixed(1)}px,${startY.toFixed(1)}px,0) scale(0.25)`;
      layer.append(flyer);

      if (idx === 0) playAcqSound('pop');

      const T_APPEAR = 380;   // Stage 1: gradually appear, leap upward, enlarge in center
      const T_HOLD = 560;     // Stage 2: enlarge showcase hover in center
      const T_FLY = 600;      // Stage 3: parabolic arc falling into TÚI button
      const T_TOTAL = T_APPEAR + T_HOLD + T_FLY;
      const t0 = performance.now();
      let burstDone = false;
      let flyTarget = null;
      let ctrlX = 0;
      let ctrlY = 0;

      const easeOutBack = (t) => {
        const c1 = 1.70158;
        const c3 = c1 + 1;
        return 1 + c3 * Math.pow(t - 1, 3) + c1 * Math.pow(t - 1, 2);
      };

      const tick = (now) => {
        const elapsed = now - t0;
        if (elapsed < T_APPEAR) {
          const p = Math.min(1, elapsed / T_APPEAR);
          const eb = easeOutBack(p);
          const x = startX + (holdX - startX) * Math.min(1, p * 1.15);
          // Leap upward slightly past holdY, then settle
          const y = startY + (holdY - startY) * eb - Math.sin(p * Math.PI) * 26;
          const sc = 0.25 + (1.28 - 0.25) * eb;
          const op = Math.min(1, p * 2.1);
          flyer.style.transform = `translate3d(${x.toFixed(1)}px,${y.toFixed(1)}px,0) scale(${sc.toFixed(3)})`;
          flyer.style.opacity = op.toFixed(3);
          requestAnimationFrame(tick);
          return;
        }

        if (!burstDone) {
          burstDone = true;
          spawnAcqSparks(layer, holdX, holdY, 8, isGold, 66);
        }

        if (elapsed < T_APPEAR + T_HOLD) {
          const p = (elapsed - T_APPEAR) / T_HOLD;
          const bobY = Math.sin(p * Math.PI * 2) * 5;
          const sc = 1.24 + Math.sin(p * Math.PI) * 0.06;
          flyer.style.transform = `translate3d(${holdX.toFixed(1)}px,${(holdY + bobY).toFixed(1)}px,0) scale(${sc.toFixed(3)})`;
          flyer.style.opacity = '1';
          requestAnimationFrame(tick);
          return;
        }

        if (!flyTarget) {
          flyTarget = getInventoryDockTarget();
          ctrlX = (holdX + flyTarget.x) * 0.5 + (flyTarget.x >= holdX ? 42 : -42);
          ctrlY = Math.min(holdY, flyTarget.y) - 96;
          const lbl = flyer.querySelector('.bb-acq-label');
          if (lbl) lbl.style.opacity = '0';
          rays.style.opacity = '0.25';
        }

        const fp = Math.min(1, (elapsed - T_APPEAR - T_HOLD) / T_FLY);
        // Accelerate smoothly downward into inventory (ease-in-quad/cubic blend)
        const ease = fp * fp * (2.2 - 1.2 * fp);
        const inv = 1 - ease;
        const x = inv * inv * holdX + 2 * inv * ease * ctrlX + ease * ease * flyTarget.x;
        const y = inv * inv * holdY + 2 * inv * ease * ctrlY + ease * ease * flyTarget.y;
        const sc = 1.24 * (1 - ease * 0.78);
        const rot = ease * (flyTarget.x >= holdX ? 14 : -14);
        const op = fp > 0.82 ? Math.max(0, 1 - (fp - 0.82) / 0.18) : 1;

        flyer.style.transform = `translate3d(${x.toFixed(1)}px,${y.toFixed(1)}px,0) scale(${sc.toFixed(3)}) rotate(${rot.toFixed(1)}deg)`;
        flyer.style.opacity = op.toFixed(3);

        if (fp < 1) {
          requestAnimationFrame(tick);
        } else {
          flyer.remove();
          // Impact ring + sparkles + TÚI dock button bounce
          const ring = document.createElement('span');
          ring.className = 'bb-acq-ring' + (isGold ? ' is-gold' : '');
          ring.style.left = `${flyTarget.x.toFixed(1)}px`;
          ring.style.top = `${flyTarget.y.toFixed(1)}px`;
          layer.append(ring);
          setTimeout(() => ring.remove(), 500);
          spawnAcqSparks(layer, flyTarget.x, flyTarget.y, 7, isGold, 44);
          if (flyTarget.el) {
            flyTarget.el.classList.remove('bb-tui-bounce');
            void flyTarget.el.offsetWidth;
            flyTarget.el.classList.add('bb-tui-bounce');
            setTimeout(() => flyTarget.el?.classList.remove('bb-tui-bounce'), 460);
          }
          if (idx === list.length - 1 || idx === 0) playAcqSound('land');
        }
      };

      requestAnimationFrame(tick);
    }, delay);
  });
}
window.fvnPlayItemAcquire = playItemAcquire;

// ── Material Synthesis / Exchange Modal (Đổi Nguyên Liệu Cấp Thấp → Cấp Cao) ──
let matExOverlay = null;
let matExState = { cat: 'stones', data: null, busy: false, qtyById: {}, accountUi: null, client: null, targetItemId: 0, onExchanged: null, onOpenShop: null };

function closeMaterialExchange() {
  if (matExOverlay) {
    matExOverlay.remove();
    matExOverlay = null;
  }
}

function renderMaterialExchangeModal() {
  if (!matExOverlay) return;
  const d = matExState.data;
  const modal = matExOverlay.querySelector('.bb-matex-modal');
  if (!modal) return;
  if (!d) {
    modal.innerHTML = `
      <div class="bb-matex-head">
        <h3 class="bb-matex-title">⚡ ĐỔI NGUYÊN LIỆU CẤP CAO</h3>
        <button type="button" class="bb-matex-close" aria-label="Đóng">✕</button>
      </div>
      <div class="bb-matex-body"><div style="padding:28px;text-align:center;color:#cfeaff">Đang tải công thức đổi nguyên liệu…</div></div>
    `;
    modal.querySelector('.bb-matex-close').onclick = closeMaterialExchange;
    return;
  }
  const cats = d.categories || [];
  if (!cats.some(c => c.id === matExState.cat) && cats.length) matExState.cat = cats[0].id;
  const rows = (d.recipes || []).filter(r => r.category === matExState.cat);

  modal.innerHTML = '';
  const head = el('div', 'bb-matex-head');
  const title = el('h3', 'bb-matex-title', '⚡ ĐỔI NGUYÊN LIỆU CẤP CAO');
  const headRight = el('div', 'bb-matex-head-right');
  if (typeof matExState.onOpenShop === 'function') {
    const shopBtn = el('button', 'bb-matex-shop-btn', '🛒 Đến Shop NL');
    shopBtn.type = 'button';
    shopBtn.onclick = () => {
      const fn = matExState.onOpenShop;
      closeMaterialExchange();
      fn();
    };
    headRight.append(shopBtn);
  }
  const closeBtn = el('button', 'bb-matex-close', '✕');
  closeBtn.type = 'button';
  closeBtn.setAttribute('aria-label', 'Đóng');
  closeBtn.onclick = closeMaterialExchange;
  headRight.append(closeBtn);
  head.append(title, headRight);

  const tabBar = el('div', 'bb-matex-tabs');
  for (const c of cats) {
    const canCount = (d.recipes || []).filter(r => r.category === c.id && r.maxCraft > 0).length;
    const tb = el('button', 'bb-matex-tab' + (matExState.cat === c.id ? ' is-on' : ''), canCount > 0 ? `${c.label} (${canCount})` : c.label);
    tb.type = 'button';
    tb.onclick = () => { matExState.cat = c.id; renderMaterialExchangeModal(); };
    tabBar.append(tb);
  }

  const body = el('div', 'bb-matex-body');
  if (!rows.length) {
    body.append(el('div', null, 'Chưa có công thức trong mục này.'));
  }
  for (const r of rows) {
    const canDo = r.maxCraft > 0;
    const maxQ = Math.max(1, Math.min(999, r.maxCraft || 1));
    let curQty = Number(matExState.qtyById[r.id] || 1);
    if (!Number.isInteger(curQty) || curQty < 1) curQty = 1;
    if (canDo && curQty > maxQ) curQty = maxQ;
    matExState.qtyById[r.id] = curQty;

    const isTarget = matExState.targetItemId > 0 && (Number(r.toId) === matExState.targetItemId || Number(r.fromId) === matExState.targetItemId);
    const row = el('div', 'bb-matex-row' + (canDo ? ' is-ready' : '') + (isTarget ? ' is-target' : ''));
    if (isTarget) row.dataset.targetRecipe = '1';

    // Source material
    const left = el('div', 'bb-matex-item');
    const lImg = Object.assign(document.createElement('img'), { className: 'bb-matex-icon', src: r.fromIcon || `${P}/ev_aw_box.png`, alt: r.fromName });
    const lMeta = el('div', 'bb-matex-meta');
    lMeta.append(
      el('div', 'bb-matex-name', r.fromName),
      el('div', 'bb-matex-own ' + (canDo ? 'is-ok' : 'is-lack'), `Có: ${Number(r.fromOwned).toLocaleString('en-US')} (cần ${r.fromQty * curQty})`)
    );
    left.append(lImg, lMeta);

    // Arrow ratio
    const arrow = el('div', 'bb-matex-arrow');
    arrow.innerHTML = `<span>${r.fromQty} ➔ ${r.toQty}</span>`;

    // Target material
    const right = el('div', 'bb-matex-item');
    const rImg = Object.assign(document.createElement('img'), { className: 'bb-matex-icon', src: r.toIcon || `${P}/ev_aw_box.png`, alt: r.toName });
    const rMeta = el('div', 'bb-matex-meta');
    rMeta.append(
      el('div', 'bb-matex-name', r.toName),
      el('div', 'bb-matex-own', `Đang có: ${Number(r.toOwned).toLocaleString('en-US')}`)
    );
    right.append(rImg, rMeta);

    // Controls
    const act = el('div', 'bb-matex-act');
    const qIn = document.createElement('input');
    qIn.type = 'number';
    qIn.min = '1';
    qIn.max = String(maxQ);
    qIn.value = String(curQty);
    qIn.className = 'bb-matex-qty';
    qIn.disabled = !canDo || matExState.busy;
    qIn.oninput = () => {
      const v = Math.max(1, Math.min(maxQ, Math.trunc(Number(qIn.value) || 1)));
      matExState.qtyById[r.id] = v;
      lMeta.lastChild.textContent = `Có: ${Number(r.fromOwned).toLocaleString('en-US')} (cần ${r.fromQty * v})`;
    };

    const doRun = async (reqCount) => {
      if (matExState.busy) return;
      matExState.busy = true;
      renderMaterialExchangeModal();
      try {
        const res = await fetch('/api/inventory/material-exchange', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          credentials: 'same-origin',
          body: JSON.stringify({ recipeId: r.id, count: reqCount }),
        });
        const resp = await res.json().catch(() => ({}));
        if (!res.ok || !resp.success) {
          showToast(resp.message || 'Không thể đổi nguyên liệu.');
        } else {
          matExState.data = resp;
          if (Array.isArray(resp.container3Items)) {
            const cli = matExState.client || matExState.accountUi?.client;
            cli?.applyContainerSnapshot?.(3, resp.container3Items);
            if (matExState.accountUi) {
              matExState.accountUi.snapshot = matExState.accountUi.client?.snapshot?.() || matExState.accountUi.snapshot;
              matExState.accountUi.render?.();
            }
            matExState.onExchanged?.(resp);
          }
          showToast(resp.message || 'Đổi nguyên liệu thành công!');
          if (resp.granted) {
            playItemAcquire([{
              kind: 'item',
              id: resp.granted.itemId,
              name: resp.granted.name,
              quantity: resp.granted.quantity,
              iconUrl: resp.granted.iconUrl,
              isGold: true,
            }]);
          }
        }
      } catch {
        showToast('Mất kết nối máy chủ đổi nguyên liệu.');
      } finally {
        matExState.busy = false;
        renderMaterialExchangeModal();
      }
    };

    const maxBtn = el('button', 'bb-matex-max', 'Max');
    maxBtn.type = 'button';
    maxBtn.disabled = !canDo || matExState.busy;
    maxBtn.title = `Đổi tối đa (${r.maxCraft} lần)`;
    maxBtn.onclick = () => {
      matExState.qtyById[r.id] = Math.min(999, r.maxCraft);
      qIn.value = String(matExState.qtyById[r.id]);
      doRun('max');
    };

    const goBtn = el('button', 'bb-matex-btn', matExState.busy ? '…' : 'ĐỔI');
    goBtn.type = 'button';
    goBtn.disabled = !canDo || matExState.busy;
    goBtn.onclick = () => doRun(Math.max(1, Math.min(999, Math.trunc(Number(qIn.value) || 1))));

    act.append(qIn, maxBtn, goBtn);
    row.append(left, arrow, right, act);
    body.append(row);
  }

  modal.append(head, tabBar, body);
  const targetRow = body.querySelector('[data-target-recipe="1"]');
  if (targetRow) requestAnimationFrame(() => targetRow.scrollIntoView({ block: 'center', behavior: 'smooth' }));
}

async function openMaterialExchange(accountUiOrOpts = null) {
  const isOpts = accountUiOrOpts && typeof accountUiOrOpts === 'object' && !('section' in accountUiOrOpts) && ('targetItemId' in accountUiOrOpts || 'onExchanged' in accountUiOrOpts || 'onOpenShop' in accountUiOrOpts);
  matExState.accountUi = isOpts ? (accountUiOrOpts.accountUi || null) : accountUiOrOpts;
  matExState.client = isOpts ? (accountUiOrOpts.client || accountUiOrOpts.accountUi?.client || null) : (accountUiOrOpts?.client || null);
  matExState.targetItemId = isOpts ? Number(accountUiOrOpts.targetItemId || 0) : 0;
  matExState.onExchanged = isOpts && typeof accountUiOrOpts.onExchanged === 'function' ? accountUiOrOpts.onExchanged : null;
  matExState.onOpenShop = isOpts && typeof accountUiOrOpts.onOpenShop === 'function' ? accountUiOrOpts.onOpenShop : null;
  matExState.data = null;
  matExState.busy = false;
  if (!matExOverlay) {
    matExOverlay = el('div', 'bb-matex-overlay');
    matExOverlay.setAttribute('role', 'dialog');
    matExOverlay.setAttribute('aria-modal', 'true');
    matExOverlay.onclick = (e) => { if (e.target === matExOverlay) closeMaterialExchange(); };
    const modal = el('div', 'bb-matex-modal');
    matExOverlay.append(modal);
    document.body.append(matExOverlay);
  }
  renderMaterialExchangeModal();
  try {
    const res = await fetch('/api/inventory/material-exchange', { credentials: 'same-origin' });
    const data = await res.json().catch(() => ({}));
    if (res.ok && data.success) {
      matExState.data = data;
      if (matExState.targetItemId > 0) {
        const recipes = data.recipes || [];
        const match = recipes.find(r => Number(r.toId) === matExState.targetItemId)
          || recipes.find(r => Number(r.fromId) === matExState.targetItemId);
        if (match?.category) matExState.cat = match.category;
      }
      renderMaterialExchangeModal();
    } else {
      showToast(data.message || 'Không tải được công thức đổi nguyên liệu.');
      closeMaterialExchange();
    }
  } catch {
    showToast('Không kết nối được máy chủ.');
    closeMaterialExchange();
  }
}
window.fvnOpenMaterialExchange = openMaterialExchange;

// DOM helpers
function el(tag, cls, text) {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text != null) n.textContent = text;
  return n;
}
function place(node, x, y, w, h) {
  node.style.position = 'absolute';
  node.style.left = `${x}px`;
  node.style.top = `${y}px`;
  if (w != null) node.style.width = `${w}px`;
  if (h != null) node.style.height = `${h}px`;
  return node;
}
function sprBtn(src, x, y, w, h, title, onClick, disabled = false) {
  const b = el('button', 'fvn-spr-btn');
  b.type = 'button';
  b.title = title;
  b.setAttribute('aria-label', title);
  b.disabled = disabled;
  place(b, x, y, w, h);
  b.append(Object.assign(document.createElement('img'), { src, alt: '' }));
  if (onClick) b.onclick = onClick;
  return b;
}
function tx(text, x, y, opts = {}) {
  const s = el('span', 'fvn-tx', text);
  place(s, x, y, opts.w, opts.h);
  if (opts.size) s.style.fontSize = `${opts.size}px`;
  if (opts.color) s.style.color = opts.color;
  if (opts.align) s.style.textAlign = opts.align;
  if (opts.weight) s.style.fontWeight = String(opts.weight);
  return s;
}

// ── Single-Panel Modal Construction (crisp 1:1 native scale) ──
const overlay = el('div', 'fvn-events-overlay');
overlay.hidden = true;
overlay.setAttribute('role', 'dialog');
overlay.setAttribute('aria-modal', 'true');
overlay.setAttribute('aria-label', 'Sự Kiện & Quà Tặng');
overlay.onclick = e => { if (e.target === overlay) closeModal(); };

const shell = el('div', 'fvn-events-shell');
const panelViewport = el('div', 'fvn-panel-viewport');
shell.append(panelViewport);
overlay.append(shell);
document.body.append(overlay);

let dailyTrayEl = null;
function closeDailyTray() {
  if (dailyTrayEl) dailyTrayEl.hidden = true;
}

function closeModal() {
  overlay.hidden = true;
  store.vipPrivOpen = false;
  store.ruleOpen = false;
  store.bonfireRule = false;
}

document.addEventListener('keydown', e => {
  if (e.key === 'Escape') {
    closeDailyTray();
    if (!overlay.hidden) {
      if (store.ruleOpen) { store.ruleOpen = false; renderModal(); return; }
      if (store.bonfireRule) { store.bonfireRule = false; renderModal(); return; }
      if (store.vipPrivOpen) { store.vipPrivOpen = false; renderModal(); return; }
      closeModal();
    }
  }
});

function refreshBadges() {
  for (const tab of EVENT_TABS) {
    const due = isTabDue(tab.id);
    const stripPip = document.querySelector(`.fvn-act-btn[data-tab="${tab.id}"] .fvn-act-pip`);
    if (stripPip) stripPip.hidden = !due;
  }
}

function makeStage(w, h, bgSrc, bgH = h) {
  const stage = el('div', 'fvn-panel-stage');
  stage.dataset.fvnBaseW = String(w);
  stage.dataset.fvnBaseH = String(h);
  stage.style.width = `${w}px`;
  stage.style.height = `${h}px`;
  const maxW = Math.max(320, window.innerWidth - 40);
  const maxH = Math.max(240, window.innerHeight - 36);
  const scale = Math.min(1, maxW / w, maxH / h);
  stage.style.transform = scale < 0.999 ? `scale(${scale})` : 'none';
  panelViewport.style.width = `${Math.round(w * scale)}px`;
  panelViewport.style.height = `${Math.round(h * scale)}px`;
  if (bgSrc) {
    const bg = Object.assign(document.createElement('img'), { src: bgSrc, alt: '', className: 'fvn-panel-bg' });
    bg.style.height = `${bgH}px`;
    stage.append(bg);
  }
  return stage;
}

// ── 1. Image 2: BÁO DANH NGÀY (Real gift boxes + VIP column icons) ──
function renderSignPanel() {
  const stage = makeStage(669, 590, `${P}/ev_sign.png`);
  const now = new Date();
  const year = now.getFullYear(), month = now.getMonth() + 1, today = now.getDate();
  const daysInMonth = new Date(year, month, 0).getDate();
  const firstDow = new Date(year, month - 1, 1).getDay();

  const signed = getSignedDays();
  const chests = getClaimedChests();
  const signedCount = signed.size;
  const todaySigned = signed.has(today);

  stage.append(el('div', 'fvn-sign-month', `Tháng ${month}`));
  stage.append(sprBtn(`${P}/ev_close.png`, 633, 25, 24, 24, 'Đóng', closeModal));
  stage.append(sprBtn(`${P}/ev_detail.png`, 435, 63, 96, 38, 'Quy tắc điểm danh', () => {
    store.ruleOpen = !store.ruleOpen;
    renderModal();
  }));

  const dayX = [35, 105, 176, 247, 318, 389, 459];
  const dayY = [149, 202, 255, 308, 361, 414];
  for (let d = 1; d <= daysInMonth; d++) {
    const idx = firstDow + d - 1, col = idx % 7, row = Math.floor(idx / 7);
    if (row >= dayY.length) break;
    const isWeekend = col === 0 || col === 6;
    const isPastMissed = d < today && !signed.has(d);
    const cell = el('button', `fvn-sign-cell${isPastMissed ? ' is-missed' : ''}`);
    cell.type = 'button';
    place(cell, dayX[col], dayY[row], 69, 51);
    if (d === today) {
      cell.append(Object.assign(document.createElement('img'), { src: `${P}/ev_today.png`, alt: '', className: 'fvn-day-today' }));
    } else if (isWeekend) {
      cell.append(Object.assign(document.createElement('img'), { src: isPastMissed ? `${P2}/ev_weekend_grey.png` : `${P2}/ev_weekend.png`, alt: '', className: 'fvn-day-today' }));
    } else if (isPastMissed) {
      cell.append(Object.assign(document.createElement('img'), { src: `${P2}/ev_pass.png`, alt: '', className: 'fvn-day-today' }));
    }
    const giftIcon = Object.assign(document.createElement('img'), {
      src: isWeekend ? `${IT}/gift_week.webp` : `${IT}/gift_day.webp`,
      alt: '',
      className: 'fvn-day-gift',
    });
    cell.append(giftIcon, el('span', 'fvn-day-num-rb', String(d)));
    if (signed.has(d)) {
      cell.append(Object.assign(document.createElement('img'), { src: `${P}/ev_signed.png`, alt: 'Đã ký', className: 'fvn-day-check' }));
    }
    cell.onclick = () => {
      if (d === today && !todaySigned) {
        signed.add(today);
        writeSet(storageKey('sign_days'), signed);
        showToast(`Báo danh ngày ${today}/${month} thành công!`);
        refreshBadges();
        renderModal();
      } else if (signed.has(d)) {
        showToast(`Bạn đã báo danh ngày ${d}/${month}.`);
      } else if (d < today) {
        showToast(`Đã qua ngày ${d}/${month}.`);
      } else {
        showToast(`Quà báo danh ngày ${d}/${month}.`);
      }
    };
    stage.append(cell);
  }

  // Right VIP daily bonus items column (Image 2: 5000 Bạc, 40 Topaz, 1 Bóng Thần Bí, 1 Chip, 10 Phiếu)
  const vipSide = el('div', 'fvn-vip-side-list');
  const vipDrops = [
    [`${P2}/ev_aw_money.png`, '5000', 'Bạc x5000'],
    [`${IT}/icon_upitem_f_01.webp`, '40', 'Topaz x40'],
    [`${IT}/gift_shenmiqiu01.webp`, '1', 'Bóng Thần Bí x1'],
    [`${IT}/icon_zhushou_jingyan01.webp`, '1', 'Chip Siêu Dẫn x1'],
    [`${IT}/icon_zhushou_qianghua01.webp`, '10', 'Tinh Thể x10'],
  ];
  for (const [ic, qty, tip] of vipDrops) {
    const slot = el('div', 'fvn-vip-side-icon');
    slot.title = tip;
    slot.append(Object.assign(document.createElement('img'), { src: ic, alt: tip }), el('strong', null, qty));
    vipSide.append(slot);
  }
  stage.append(vipSide);

  stage.append(sprBtn(`${P}/ev_become.png`, 530, 475, 91, 34, 'Nạp VIP', () => {
    store.activeTab = 'vip';
    renderModal();
    loadVipStatus(true);
  }));
  stage.append(sprBtn(
    todaySigned ? `${P}/ev_btn_done.png` : `${P}/ev_btn_sign.png`,
    526, 511, 99, 61,
    todaySigned ? 'Hôm nay đã báo danh' : 'Báo danh ngay',
    () => {
      if (todaySigned) return showToast('Hôm nay bạn đã báo danh rồi!');
      signed.add(today);
      writeSet(storageKey('sign_days'), signed);
      showToast(`Báo danh ngày ${today}/${month} thành công!`);
      refreshBadges();
      renderModal();
    },
    todaySigned
  ));

  const pct = Math.min(100, Math.round((signedCount / 21) * 100));
  const progTrack = el('div', 'fvn-sign-prog-track');
  const progFill = el('div', 'fvn-sign-prog-fill');
  progFill.style.width = `${pct}%`;
  progTrack.append(progFill);
  stage.append(progTrack);
  stage.append(tx(String(signedCount), 78, 532, { size: 12, align: 'center', w: 28, color: '#ffffff' }));

  const marks = [[5, 140, 'ev_got5'], [12, 273, 'ev_got12'], [21, 404, 'ev_got21']];
  for (const [daysReq, cx, iconKey] of marks) {
    const canClaim = signedCount >= daysReq && !chests.has(daysReq);
    const isClaimed = chests.has(daysReq);
    const chestWrap = el('button', `fvn-sign-chest${canClaim ? ' is-ready' : ''}`);
    chestWrap.type = 'button';
    place(chestWrap, cx, 509, 68, 68);
    chestWrap.title = `Quà điểm danh ${daysReq} ngày`;
    chestWrap.append(
      Object.assign(document.createElement('img'), { src: canClaim ? `${P}/ev_chest_sel.png` : `${P}/ev_chest.png`, alt: '', className: 'fvn-chest-bg' }),
      Object.assign(document.createElement('img'), { src: `${P2}/${iconKey}.png`, alt: '', className: 'fvn-chest-ic' })
    );
    if (isClaimed) chestWrap.style.opacity = '0.55';
    chestWrap.onclick = () => {
      if (isClaimed) return showToast(`Đã nhận Quà điểm danh ${daysReq} ngày.`);
      if (signedCount < daysReq) return showToast(`Cần báo danh đủ ${daysReq} ngày (hiện tại: ${signedCount}/${daysReq}).`);
      chests.add(daysReq);
      writeSet(storageKey('sign_chests'), chests);
      showToast(`Đã nhận Quà điểm danh ${daysReq} ngày!`);
      playItemAcquire([{ name: `Quà điểm danh ${daysReq} ngày`, quantity: 1, iconUrl: `${P2}/${iconKey}.png`, isGold: daysReq >= 14 }]);
      renderModal();
    };
    stage.append(chestWrap);
  }

  const rulePop = el('div', 'fvn-rule-popup');
  rulePop.hidden = !store.ruleOpen;
  rulePop.append(
    Object.assign(document.createElement('img'), { src: `${P}/ev_rule.png`, alt: '', className: 'fvn-panel-bg' }),
    sprBtn(`${P}/ev_close.png`, 443, 26, 24, 24, 'Đóng quy tắc', () => { store.ruleOpen = false; renderModal(); }),
    el('div', 'fvn-rule-body',
      '• Đăng nhập mỗi ngày và nhấn nút Báo Danh để nhận quà.\n' +
      '• Tích lũy đủ 5 ngày, 12 ngày và 21 ngày trong tháng để mở Rương Quà đặc biệt.\n' +
      '• Thành viên VIP nhận thêm thưởng đặc quyền mỗi ngày.'
    )
  );
  stage.append(rulePop);
  return stage;
}

// ── 2. SỰ KIỆN GIÁNG SINH - ĐỔI QUÀ (Replaces legacy Bonfire / Egg Exchange) ──
async function loadChristmasStatus() {
  if (store.xmasLoading) return store.xmas;
  store.xmasLoading = true;
  try {
    const res = await fetch('/api/christmas/status', { cache: 'no-store', credentials: 'same-origin' });
    if (res.ok) {
      const data = await res.json();
      if (data?.success) {
        store.xmas = data;
        if (!overlay.hidden && (store.activeTab === 'christmas' || store.activeTab === 'bonfire')) {
          renderModal();
        }
        return data;
      }
    }
  } catch {} finally {
    store.xmasLoading = false;
  }
  return store.xmas;
}
window.fvnRefreshChristmas = loadChristmasStatus;

async function doChristmasExchange(offerOrId) {
  const offerObj = (offerOrId && typeof offerOrId === 'object')
    ? offerOrId
    : (store.xmas?.offers || []).find(o => o.id === offerOrId) || { id: String(offerOrId || '') };
  const recipeId = String(offerObj.recipeId || offerObj.id || '').trim();
  if (!recipeId || store.xmasBusyOffer) return;
  store.xmasBusyOffer = recipeId;
  renderModal();
  try {
    const res = await fetch('/api/christmas/exchange', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      credentials: 'same-origin',
      body: JSON.stringify({
        recipeId,
        offerId: recipeId,
        expectedItemId: Number(offerObj.itemId || 0),
      }),
    });
    const data = await res.json().catch(() => ({}));
    if (res.ok && data?.success) {
      store.xmas = data;
      if (data.containers) window.fvnSyncLiveContainers?.(data.containers);
      showToast(data.message || 'Đổi quà Giáng Sinh thành công!');
      const grantedList = Array.isArray(data.granted) && data.granted.length
        ? data.granted.map(g => ({
            kind: 'item',
            id: Number(g.itemId || 0),
            name: g.name || offerObj.name || 'Quà Giáng Sinh',
            quantity: Math.max(1, Number(g.qty || 1)),
            iconUrl: g.icon || offerObj.icon || `${P}/ev_aw_box.png`,
            isGold: true,
          }))
        : [{
            kind: 'item',
            id: Number(offerObj.itemId || 0),
            name: offerObj.name || 'Quà Giáng Sinh',
            quantity: Math.max(1, Number(offerObj.rewardCount || 1)),
            iconUrl: offerObj.icon || `${P}/ev_aw_box.png`,
            isGold: true,
          }];
      playItemAcquire(grantedList);
    } else {
      showToast(data?.message || 'Chưa đủ nguyên liệu Giáng Sinh để đổi quà.');
    }
  } catch {
    showToast('Không kết nối được máy chủ đổi quà.');
  } finally {
    store.xmasBusyOffer = '';
    if (!overlay.hidden && (store.activeTab === 'christmas' || store.activeTab === 'bonfire')) {
      renderModal();
    }
  }
}

function renderChristmasPanel() {
  const stage = makeStage(1024, 571, `${XMAS}/xmas_modal_frame.png?v=bb43-xmas-3`);
  stage.classList.add('fvn-xmas-stage');
  const xdata = store.xmas;

  // Balance pill inside the dark-green header bar (x=282..742, y=122..152)
  const balBar = el('div', 'fvn-xmas-bal');
  place(balBar, 282, 121, 460, 31);
  const candyVal = xdata ? Number(xdata.candy || 0) : '...';
  const snowVal = xdata ? Number(xdata.snowflake || 0) : '...';
  balBar.append(
    (() => {
      const seg = el('div', 'fvn-xmas-bal-seg');
      seg.append(
        el('span', 'fvn-xmas-bal-lbl', 'Kẹo Giáng Sinh'),
        Object.assign(document.createElement('img'), { src: `${XMAS}/item_xmas_candy.png`, alt: '' }),
        el('strong', 'fvn-xmas-bal-num', `x${candyVal}`)
      );
      return seg;
    })(),
    el('span', 'fvn-xmas-bal-sep', ''),
    (() => {
      const seg = el('div', 'fvn-xmas-bal-seg');
      seg.append(
        el('span', 'fvn-xmas-bal-lbl', 'Bông Tuyết'),
        Object.assign(document.createElement('img'), { src: `${XMAS}/item_xmas_snowflake.png`, alt: '' }),
        el('strong', 'fvn-xmas-bal-num is-snow', `x${snowVal}`)
      );
      return seg;
    })()
  );
  stage.append(balBar);

  // Inner frosted blue exchange grid (x=184..840, y=186..530)
  const board = el('div', 'fvn-xmas-board');
  place(board, 184, 186, 656, 344);
  board.style.overflowY = 'auto';
  board.style.overflowX = 'hidden';

  const offers = xdata?.offers || [];
  if (!offers.length) {
    board.append(el('div', 'fvn-xmas-loading', 'Đang tải danh sách đổi quà Giáng Sinh...'));
    if (!store.xmasLoading) loadChristmasStatus(false);
  } else {
    const grid = el('div', 'fvn-xmas-grid');
    grid.style.gridTemplateRows = 'none';
    grid.style.gridAutoRows = '102px';
    grid.style.height = 'auto';
    for (const offer of offers) {
      const card = el('div', `fvn-xmas-card is-${offer.category}`);
      card.title = offer.description || offer.name;

      // Full-width crisp header inside each card so title NEVER clips or truncates
      const cardHead = el('div', 'fvn-xmas-card-head');
      cardHead.append(
        el('span', 'fvn-xmas-name', offer.name),
        el('span', 'fvn-xmas-cat-pill', offer.category === 'tank_upgrade' ? 'TANK' : offer.category === 'pet_egg' ? 'TRỨNG' : 'TRỢ THỦ')
      );

      const cardBody = el('div', 'fvn-xmas-card-body');
      const iconWrap = el('div', 'fvn-xmas-icon-box');
      iconWrap.append(
        Object.assign(document.createElement('img'), { src: offer.icon, alt: offer.name }),
        el('span', 'fvn-xmas-qty', offer.qtyLabel || 'x1')
      );

      const rightCol = el('div', 'fvn-xmas-right');
      const costs = el('div', 'fvn-xmas-costs');
      const cRow = el('div', `fvn-xmas-cost${(xdata.candy >= offer.candy) ? '' : ' is-short'}`);
      cRow.append(
        Object.assign(document.createElement('img'), { src: `${XMAS}/item_xmas_candy.png`, alt: '' }),
        el('span', null, `${offer.candy} Kẹo Giáng Sinh`)
      );
      const sRow = el('div', `fvn-xmas-cost${(xdata.snowflake >= offer.snowflake) ? '' : ' is-short'}`);
      sRow.append(
        Object.assign(document.createElement('img'), { src: `${XMAS}/item_xmas_snowflake.png`, alt: '' }),
        el('span', null, `${offer.snowflake} Bông Tuyết`)
      );
      costs.append(cRow, sRow);

      const busy = store.xmasBusyOffer === offer.id;
      const btn = el('button', `fvn-xmas-btn${offer.canAfford ? ' is-ready' : ' is-dim'}`);
      btn.type = 'button';
      btn.disabled = busy || !offer.canAfford;
      btn.dataset.xmasOffer = offer.id;
      if (offer.itemId) btn.dataset.xmasItemId = String(offer.itemId);
      btn.append(el('span', 'fvn-xmas-btn-txt', busy ? 'ĐANG ĐỔI...' : 'ĐỔI QUÀ'));
      btn.onclick = () => { if (!btn.disabled) doChristmasExchange(offer); };

      rightCol.append(costs, btn);
      cardBody.append(iconWrap, rightCol);
      card.append(cardHead, cardBody);
      grid.append(card);
    }
    board.append(grid);
  }
  stage.append(board);

  // Glossy image-asset close button at top-right (centered icon, no misaligned X)
  const closeX = el('button', 'fvn-xmas-close-x');
  closeX.type = 'button';
  closeX.title = 'Đóng';
  closeX.setAttribute('aria-label', 'Đóng');
  closeX.append(Object.assign(document.createElement('img'), { src: `${XMAS}/btn_xmas_close.png?v=2`, alt: 'Đóng' }));
  place(closeX, 976, 8, 38, 38);
  closeX.onclick = closeModal;
  stage.append(closeX);

  return stage;
}
function renderBonfirePanel() { return renderChristmasPanel(); }

// ── 3. Image 4: ĐỔI + NHẬP GIFT CODE (ui/fairc_atlas.gd + fairp_atlas.gd) ──
function renderExchangePanel() {
  const stage = makeStage(861, 530, `${P2}/fa_cv_frame.png`);
  stage.append(sprBtn(`${P2}/fa_x.png`, 825, 33, 24, 24, 'Đóng', closeModal));

  const tabs = [
    ['giftcode', 'GIFT CODE'],
    ['act', 'HOẠT ĐỘNG'],
    ['mat', 'VẬT LIỆU'],
    ['gem', 'BẢO THẠCH'],
    ['helper', 'TRỢ THỦ'],
    ['tank', 'TANK ITEM'],
  ];
  tabs.forEach(([id, label], idx) => {
    const on = store.exchangeTab === id;
    const b = el('button', `fvn-ex-tab${on ? ' active' : ''}`);
    b.type = 'button';
    place(b, 33 + idx * 103, 66, 101, 33);
    b.append(
      Object.assign(document.createElement('img'), { src: on ? `${P2}/fa_tab_on.png` : `${P2}/fa_tab.png`, alt: '' }),
      el('span', null, label)
    );
    b.onclick = () => { store.exchangeTab = id; store.giftCodeMsg = ''; if (id === 'tank') store.tankItems = null; renderModal(); };
    stage.append(b);
  });

  const body = el('div', 'fvn-ex-body');
  if (store.exchangeTab === 'giftcode') {
    const gcBox = el('form', 'fvn-giftcode-card');
    gcBox.append(
      el('h3', null, 'NHẬP MÃ GIFT CODE'),
      el('p', null, 'Nhập mã quà tặng Bang Bang 43 để nhận Tank, Xu Khóa và vật phẩm trực tiếp vào hòm thư hoặc kho đồ.')
    );
    const inputWrap = el('div', 'fvn-gc-input-wrap');
    const inp = Object.assign(document.createElement('input'), {
      type: 'text',
      className: 'fvn-gc-input',
      placeholder: 'Nhập mã Gift Code...',
      maxLength: 48,
      autocomplete: 'off',
    });
    inp.dataset.testid = 'fvn-giftcode-input';
    inputWrap.append(inp);

    const submitBtn = el('button', 'fvn-gc-submit');
    submitBtn.type = 'submit';
    submitBtn.dataset.testid = 'fvn-giftcode-submit';
    submitBtn.append(el('span', null, 'NHẬN QUÀ'));

    const msgEl = el('div', `fvn-gc-msg${store.giftCodeOk ? ' ok' : ''}`, store.giftCodeMsg || '');
    gcBox.append(inputWrap, submitBtn, msgEl);
    gcBox.onsubmit = async (e) => {
      e.preventDefault();
      const code = inp.value.trim().toUpperCase();
      if (!code) {
        store.giftCodeOk = false;
        store.giftCodeMsg = 'Vui lòng nhập mã Gift Code trước khi xác nhận.';
        renderModal();
        return;
      }
      const redeemedKey = `fvn_gc_${(store.charName || 'guest').replace(/[^a-zA-Z0-9_-]/g, '_')}`;
      const used = readSet(redeemedKey);
      if (used.has(code)) {
        store.giftCodeOk = false;
        store.giftCodeMsg = `Mã "${code}" đã được sử dụng trên tài khoản này.`;
        renderModal();
        return;
      }
      // Try backend endpoint if present; otherwise inform cleanly
      try {
        const res = await fetch('/api/giftcode', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ code }),
        });
        if (res.ok) {
          const data = await res.json();
          if (data?.success) {
            used.add(code);
            writeSet(redeemedKey, used);
            store.giftCodeOk = true;
            store.giftCodeMsg = data.message || `Đổi mã "${code}" thành công! Kiểm tra Hòm thư.`;
            const gcItems = Array.isArray(data.rewards) && data.rewards.length
              ? data.rewards.map(r => ({ name: r.name || r.label || 'Quà Gift Code', quantity: r.quantity || r.count || 1, iconUrl: r.icon || `${P}/ev_aw_gift.png`, isGold: true }))
              : [{ name: `Quà mã ${code}`, quantity: 1, iconUrl: `${P}/ev_aw_gift.png`, isGold: true }];
            playItemAcquire(gcItems);
            if (typeof window.bbNotifyNewMail === 'function') window.bbNotifyNewMail(1);
            renderModal();
            return;
          }
          store.giftCodeOk = false;
          store.giftCodeMsg = data?.message || `Mã "${code}" không hợp lệ hoặc đã hết hạn.`;
          renderModal();
          return;
        }
      } catch {}
      store.giftCodeOk = false;
      store.giftCodeMsg = `Mã "${code}" không tồn tại hoặc máy chủ cục bộ chưa phát hành mã này.`;
      renderModal();
    };
    body.append(gcBox);
  } else if (store.exchangeTab === 'tank') {
    renderTankItemExchange(body);
  } else {
    body.append(el('div', 'fvn-ex-empty', 'Hiện chưa có vật phẩm đổi trong mục này.'));
  }
  stage.append(body);

  // Bottom pager matching Image 4
  const pager = el('div', 'fvn-ex-pager');
  pager.append(
    Object.assign(document.createElement('img'), { src: `${P2}/fa_pg_last.png`, alt: '' }),
    el('span', 'fvn-ex-page-dot', '1'),
    Object.assign(document.createElement('img'), { src: `${P2}/fa_pg_next.png`, alt: '' })
  );
  stage.append(pager);
  return stage;
}

// ── ĐỔI > TANK ITEM: 100 Mảnh của một tank đổi lấy tank đó (server: tank_exchange.rs) ──
async function loadTankItems(force = false) {
  if (store.tankItemsLoading || (store.tankItems && !force)) return;
  store.tankItemsLoading = true;
  try {
    const res = await fetch('/api/exchange/tank-items', { cache: 'no-store', credentials: 'same-origin' });
    const data = await res.json().catch(() => null);
    store.tankItems = data?.success ? data : { items: [], message: data?.message || 'Không tải được danh sách.' };
  } catch {
    store.tankItems = { items: [], message: 'Không kết nối được máy chủ.' };
  } finally {
    store.tankItemsLoading = false;
    if (!overlay.hidden && store.exchangeTab === 'tank') renderModal();
  }
}

async function doTankItemExchange(item) {
  if (!item || store.tankItemBusy) return;
  store.tankItemBusy = item.tankId;
  renderModal();
  try {
    const res = await fetch('/api/exchange/tank-item', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      credentials: 'same-origin',
      body: JSON.stringify({ tankId: Number(item.tankId) }),
    });
    const data = await res.json().catch(() => ({}));
    if (res.ok && data?.success) {
      store.tankItems = data;
      showToast(data.message || `Đổi thành công ${item.tankName}!`);
    } else {
      showToast(data?.message || 'Đổi tank thất bại.');
    }
  } catch {
    showToast('Không kết nối được máy chủ.');
  } finally {
    store.tankItemBusy = 0;
    renderModal();
  }
}

function renderTankItemExchange(body) {
  if (!store.tankItems) {
    loadTankItems();
    body.append(el('div', 'fvn-ex-empty', 'Đang tải danh sách tank...'));
    return;
  }
  const items = (store.tankItems.items || []).slice().sort((a, b) =>
    Number(b.canExchange) - Number(a.canExchange) || Number(a.owned) - Number(b.owned)
    || (b.have || 0) - (a.have || 0) || a.tankId - b.tankId);
  if (!items.length) {
    body.append(el('div', 'fvn-ex-empty', store.tankItems.message || 'Hiện chưa có vật phẩm đổi trong mục này.'));
    return;
  }
  const list = document.createElement('div');
  Object.assign(list.style, {
    position: 'absolute', left: '24px', right: '24px', top: '8px', bottom: '8px', overflowY: 'auto',
    display: 'grid', gridTemplateColumns: 'repeat(3, minmax(0, 1fr))', gap: '8px', alignContent: 'start',
  });
  for (const it of items) {
    const card = document.createElement('div');
    Object.assign(card.style, {
      display: 'flex', flexDirection: 'column', gap: '4px', padding: '8px 10px', borderRadius: '10px',
      background: it.canExchange ? 'rgba(40,140,60,0.35)' : 'rgba(0,40,80,0.45)',
      border: `1px solid ${it.canExchange ? '#7dff8a' : 'rgba(150,210,255,0.35)'}`,
      color: '#e9f7ff', fontWeight: '800', fontSize: '13px', textShadow: '0 1px 2px rgba(0,16,36,0.85)',
    });
    const name = document.createElement('div');
    name.textContent = it.tankName || `Tank ${it.tankId}`;
    name.style.fontSize = '14px';
    const prog = document.createElement('div');
    const have = Number(it.have || 0), need = Number(it.need || 100);
    prog.textContent = `${it.shardName || 'Mảnh'}: ${have}/${need}`;
    prog.style.color = have >= need ? '#8dff9e' : '#ffd3a8';
    const bar = document.createElement('div');
    Object.assign(bar.style, { height: '6px', borderRadius: '3px', background: 'rgba(255,255,255,0.15)', overflow: 'hidden' });
    const fill = document.createElement('div');
    Object.assign(fill.style, { height: '100%', width: `${Math.min(100, (have / need) * 100)}%`, background: have >= need ? '#58e06a' : '#ffb347' });
    bar.append(fill);
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.dataset.testid = `tank-item-exchange-${it.tankId}`;
    const busy = store.tankItemBusy === it.tankId;
    btn.textContent = it.owned ? 'ĐÃ SỞ HỮU' : busy ? 'ĐANG ĐỔI...' : 'ĐỔI TANK';
    btn.disabled = !it.canExchange || !!store.tankItemBusy;
    Object.assign(btn.style, {
      marginTop: '2px', padding: '4px 0', border: '0', borderRadius: '6px', fontWeight: '900', fontSize: '12px',
      color: '#fff', cursor: btn.disabled ? 'default' : 'pointer',
      background: btn.disabled ? '#5b6b7a' : 'linear-gradient(#6fd04a,#2f9a1f)',
    });
    btn.onclick = () => doTankItemExchange(it);
    card.append(name, prog, bar, btn);
    list.append(card);
  }
  body.append(list);
}

// ── 4. Image 5: VUI ĐỔI THƯỞNG / ĐỔI THƯỞNG (ui/fairp_atlas.gd) ──
function renderPrizePanel() {
  const stage = makeStage(579, 524, `${P2}/fa_pz_frame.png`);
  stage.append(sprBtn(`${P2}/fa_x.png`, 543, 33, 24, 24, 'Đóng', closeModal));
  stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/fa_pz_none.png`, alt: 'Tạm không có phần thưởng' }), 40, 225, 499, 75));
  stage.append(sprBtn(`${P2}/fa_pz_last.png`, 189, 468, 33, 29, 'Trang trước', () => showToast('Đang ở trang 1/1.')));
  stage.append(tx('1/1', 239, 472, { size: 14, color: '#ffffff', align: 'center', w: 85, weight: 800 }));
  stage.append(sprBtn(`${P2}/fa_pz_next.png`, 339, 468, 33, 29, 'Trang sau', () => showToast('Đang ở trang 1/1.')));
  return stage;
}

// ── 5. Image 6: SỔ TAY HUẤN LUYỆN / HỌC VIỆN TÂN THỦ (ui/training_atlas.gd) ──
function renderTrainingPanel() {
  const stage = makeStage(618, 500, null);
  stage.classList.add('fvn-train-stage');

  // Outer Godot sky-blue frame + header tab "HỌC VIỆN TÂN THỦ" + close X
  const frame = el('div', 'fvn-train-shell');
  const titleTab = el('div', 'fvn-train-title-tab');
  titleTab.append(Object.assign(document.createElement('img'), { src: `${P2}/tr_title.png`, alt: 'Học Viện Tân Thủ' }));
  frame.append(titleTab, sprBtn(`${P}/ev_close.png`, 584, 12, 24, 24, 'Đóng', closeModal));
  stage.append(frame);

  // Outer inner panel artwork
  stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/tr_outer.png`, alt: '', className: 'fvn-train-outer' }), 21, 88, 575, 344));

  // Top tabs: GIẢI ĐẤU vs GIẢI ĐẤU VUI VẺ
  const isPvp = store.trainTopTab === 'pvp';
  stage.append(sprBtn(isPvp ? `${P2}/tr_tab_pvp_on.png` : `${P2}/tr_tab_pvp_off.png`, 36, 49, 145, 41, 'Giải Đấu', () => {
    store.trainTopTab = 'pvp';
    store.trainMode = 'hot';
    store.trainMapId = 101;
    renderModal();
  }));
  stage.append(sprBtn(!isPvp ? `${P2}/tr_tab_teach_on.png` : `${P2}/tr_tab_teach_off.png`, 185, 49, 145, 41, 'Giải Đấu Vui Vẻ', () => {
    store.trainTopTab = 'teach';
    store.trainMode = 'happy';
    store.trainMapId = 82;
    renderModal();
  }));

  // Left mode selector buttons + building
  if (isPvp) {
    const modes = [
      ['hot', 102, 'tr_hot_on', 'tr_hot_off', 'Nhiệt Huyết'],
      ['base', 152, 'tr_base_on', 'tr_base_off', 'Cứ Địa'],
      ['flag', 202, 'tr_flag_on', 'tr_flag_off', 'Cứ Điểm'],
    ];
    for (const [m, y, onKey, offKey, title] of modes) {
      stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/tr_roomtype_bk.png`, alt: '' }), 33, y, 153, 53));
      stage.append(sprBtn(`${P2}/${store.trainMode === m ? onKey : offKey}.png`, 39, y + 6, 140, 40, title, () => {
        store.trainMode = m;
        store.trainMapId = TRAINING_LISTS[m][0];
        renderModal();
      }));
    }
    stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/tr_build_pvp.png`, alt: '' }), 46, 300, 120, 108));
  } else {
    stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/tr_roomtype_bk.png`, alt: '' }), 33, 102, 153, 53));
    stage.append(sprBtn(`${P2}/tr_happy_on.png`, 39, 108, 140, 40, 'Đấu Vui Vẻ', () => {}));
    stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/tr_build_teach.png`, alt: '' }), 34, 290, 150, 120));
  }

  // Right accordion list of training maps
  const acc = el('div', 'fvn-train-acc');
  place(acc, 188, 105, 395, 314);
  const mapIds = TRAINING_LISTS[store.trainMode] || [101];
  for (const id of mapIds) {
    const [title, desc] = TRAINING_MAPS[id] || [`Map ${id}`, ''];
    const open = store.trainMapId === id;
    const item = el('div', `fvn-train-item${open ? ' open' : ''}`);
    const head = el('button', 'fvn-train-head');
    head.type = 'button';
    head.append(
      Object.assign(document.createElement('img'), { src: open ? `${P2}/tr_head_on.png` : `${P2}/tr_head.png`, alt: '' }),
      el('span', null, title)
    );
    head.onclick = () => { store.trainMapId = id; renderModal(); };
    item.append(head);
    if (open) {
      item.append(el('div', 'fvn-train-desc', desc));
    }
    acc.append(item);
  }
  stage.append(acc);

  // Bottom green BẮT ĐẦU button
  stage.append(sprBtn(`${P2}/tr_confirm.png`, 249, 447, 120, 35, 'Bắt đầu huấn luyện', () => {
    closeModal();
    if (lobbyCallbacks.onHall) lobbyCallbacks.onHall();
    else lobbyCallbacks.onRanked?.();
  }));
  return stage;
}

// ── 6. Image 7: NHIỆM VỤ NGÀY & TUẦN (server-backed /api/player/quests) ──
let _questsCache = null;
let _questsLoading = false;
async function fetchQuests(force = false) {
  if (_questsLoading || (!force && _questsCache)) return;
  _questsLoading = true;
  try {
    const res = await fetch('/api/player/quests', { cache: 'no-store', credentials: 'same-origin' });
    const data = await res.json().catch(() => null);
    if (data?.success) _questsCache = data;
  } catch (_) {}
  _questsLoading = false;
  if (store.activeTab === 'quest') renderModal();
}

function renderQuestPanel() {
  const stage = makeStage(791, 510, `${P2}/qu_main.png`);
  stage.append(sprBtn(`${P2}/qu_close.png`, 755, 33, 24, 24, 'Đóng', closeModal));
  if (!['daily', 'weekly', 'main'].includes(store.questCat)) store.questCat = 'daily';
  if (!_questsCache) fetchQuests(false);

  const cats = [
    ['daily',  'Nhiệm vụ ngày',  80],
    ['weekly', 'Nhiệm vụ tuần', 124],
    ['main',   'Nhiệm vụ chính', 400],
  ];
  for (const [id, label, y] of cats) {
    const on = store.questCat === id;
    const b = el('button', `fvn-qu-cat${on ? ' active' : ''}`);
    b.type = 'button';
    place(b, 30, y, 188, 38);
    b.append(
      Object.assign(document.createElement('img'), { src: on ? `${P2}/qu_head_on.png` : `${P2}/qu_head.png`, alt: '' }),
      el('span', null, label)
    );
    b.onclick = () => { store.questCat = id; renderModal(); };
    stage.append(b);
  }

  const right = el('div', 'fvn-qu-right');
  const formatReward = (q) => {
    const parts = [];
    if (q.reward_silver) parts.push(`${Number(q.reward_silver).toLocaleString('vi-VN')} Bạc`);
    if (q.reward_gift) parts.push(`${q.reward_gift} Xu Khóa`);
    for (const it of (q.reward_items || [])) parts.push(`${it.name} x${it.qty}`);
    return parts.join(' · ');
  };
  let items = [];
  if (store.questCat === 'daily') items = _questsCache?.daily || [];
  else if (store.questCat === 'weekly') items = _questsCache?.weekly || [];
  else {
    items = [
      { id: 'main_1', title: 'Chiến Binh Sơ Cấp', desc: 'Hoàn thành 1 trận Đấu Trường Xếp Hạng hoặc PvE.', progress: 0, target: 1, reward_silver: 10000, reward_gift: 50, done: false, claimed: false },
      { id: 'main_2', title: 'Nâng Cấp Chiến Xa', desc: 'Nâng cấp Tank và Huân chương Tank lên Lv.6 trong Gara / Thành tích.', progress: store.charLevel >= 2 ? 1 : 0, target: 1, reward_silver: 50000, reward_gift: 100, done: store.charLevel >= 2, claimed: false },
    ];
  }
  const claimQuest = async (q) => {
    try {
      const res = await fetch('/api/player/quests/claim', {
        method: 'POST', credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ id: q.id }),
      });
      const out = await res.json().catch(() => null);
      if (out?.quests) _questsCache = out.quests;
      showToast(out?.message || (out?.success ? 'Đã nhận thưởng!' : 'Không thể nhận thưởng.'));
      renderModal();
    } catch (_) {
      showToast('Lỗi kết nối máy chủ.');
    }
  };

  if (!items.length) {
    right.append(el('div', 'fvn-qu-empty', _questsLoading ? 'Đang tải danh sách nhiệm vụ…' : 'Hiện chưa có nhiệm vụ nào.'));
  } else {
    for (const q of items) {
      const card = el('div', 'fvn-qu-card');
      card.style.display = 'flex';
      card.style.justifyContent = 'space-between';
      card.style.alignItems = 'center';
      card.style.gap = '10px';
      const info = el('div', null);
      info.append(
        el('strong', null, q.title),
        el('p', null, q.desc),
        el('div', 'fvn-qu-meta', `Tiến độ: ${q.progress} / ${q.target}  ·  Thưởng: ${formatReward(q)}`)
      );
      card.append(info);
      if (store.questCat !== 'main') {
        const btn = el('button', null, q.claimed ? 'Đã nhận' : q.done ? 'Nhận thưởng' : 'Chưa xong');
        btn.type = 'button';
        btn.disabled = !q.done || q.claimed;
        Object.assign(btn.style, {
          padding: '6px 10px', borderRadius: '6px', border: 'none', fontWeight: '700', fontSize: '12px', whiteSpace: 'nowrap',
          background: q.claimed ? '#475569' : q.done ? '#16a34a' : '#334155', color: '#fff',
          cursor: q.done && !q.claimed ? 'pointer' : 'default',
        });
        btn.onclick = () => claimQuest(q);
        card.append(btn);
      }
      right.append(card);
    }
  }
  stage.append(right);

  const firstClaimable = items.find(q => q.done && !q.claimed && store.questCat !== 'main');
  stage.append(sprBtn(firstClaimable ? `${P2}/qu_get.png` : `${P2}/qu_get_off.png`, 443, 450, 100, 33, 'Nhận thưởng', () => {
    if (firstClaimable) claimQuest(firstClaimable);
    else showToast('Chưa có nhiệm vụ hoàn thành để nhận thưởng.');
  }, !firstClaimable));
  return stage;
}

// ── 7. Image 9: H.Đ NGÀY / ĐỘ HOẠT ĐỘNG NGÀY (ui/quest_atlas.gd qu_live) ──
function renderDailyActivityPanel() {
  const stage = makeStage(607, 450, `${P2}/qu_live.png`);
  stage.append(sprBtn(`${P2}/qu_close.png`, 571, 33, 24, 24, 'Đóng', closeModal));

  const points = getSignedDays().has(new Date().getDate()) ? 25 : 0;
  stage.append(tx(String(points), 68, 100, { size: 15, color: '#ffffff', align: 'center', w: 36, weight: 900 }));

  const chestMarks = [
    [25, 114, 80], [50, 171, 80], [75, 229, 79], [100, 290, 79],
    [150, 406, 79], [175, 462, 79], [200, 518, 79],
  ];
  for (const [req, cx, cy] of chestMarks) {
    const unlocked = points >= req;
    stage.append(sprBtn(unlocked ? `${P2}/qu_chest_has.png` : `${P2}/qu_chest_no.png`, cx, cy, 50, 50, `Rương mốc ${req} điểm`, async () => {
      if (!unlocked) return showToast(`Cần đạt ${req} điểm Độ Hoạt Động (hiện tại: ${points}).`);
      try {
        const res = await fetch('/api/events/claim', {
          method: 'POST', credentials: 'same-origin',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ kind: 'activity_chest', id: String(req) }),
        });
        const out = await res.json().catch(() => null);
        showToast(out?.message || `Đã mở Rương Độ Hoạt Động ${req} điểm!`);
      } catch {
        showToast('Lỗi kết nối máy chủ.');
      }
    }));
  }

  const rowsWrap = el('div', 'fvn-live-list');
  const activities = [
    ['Đăng nhập & Báo danh ngày', getSignedDays().has(new Date().getDate()) ? '1/1' : '0/1', '+25'],
    ['Hoàn thành 1 trận Đấu Trường PvP', '0/1', '+25'],
    ['Hoàn thành 1 trận Phụ Bản PvE', '0/1', '+25'],
    ['Chiến thắng 2 trận bất kỳ', '0/2', '+25'],
    ['Nâng cấp Tank hoặc Ngọc 1 lần', '0/1', '+50'],
    ['Tham gia Boss Thế Giới', '0/1', '+50'],
  ];
  for (const [name, prog, pts] of activities) {
    const row = el('div', 'fvn-live-row');
    row.append(el('span', 'c1', name), el('span', 'c2', prog), el('span', 'c3', pts));
    rowsWrap.append(row);
  }
  stage.append(rowsWrap);
  return stage;
}

// ── 8. Image 10: VÒNG QUAY BÍ ẨN / BÓNG THẦN BÍ (server-backed /api/player/wheel) ──
let _wheelCache = null;
let _wheelLoading = false;
async function fetchWheel(force = false) {
  if (_wheelLoading || (!force && _wheelCache)) return;
  _wheelLoading = true;
  try {
    const res = await fetch('/api/player/wheel', { cache: 'no-store', credentials: 'same-origin' });
    const data = await res.json().catch(() => null);
    if (data?.success) _wheelCache = data;
  } catch (_) {}
  _wheelLoading = false;
  if (store.activeTab === 'wheel') renderModal();
}

function renderWheelPanel() {
  const stage = makeStage(1027, 496, null);
  stage.classList.add('fvn-wheel-stage');
  if (!_wheelCache) fetchWheel(false);
  const wData = _wheelCache || { balls: 0, free_available: false, spins: 0, points: 0, wheel_bubble_owned: false, wheel_bubble_equipped: false };

  stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/fa_dial_l.png`, alt: '' }), 2, 2, 515, 492));
  stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/fa_dial_r.png`, alt: '' }), 515, 0, 512, 461));
  stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/fa_plate.png`, alt: '' }), 36, 36, 425, 425));

  // Highlighted wedge rotating smoothly around center (248.5, 248.5)
  if (typeof store.wheelAngle !== 'number') store.wheelAngle = (store.wheelWedge || 0) * 36;
  const wedge = place(Object.assign(document.createElement('img'), { src: `${P2}/fa_wedge.png`, alt: '', className: 'fvn-wheel-wedge' }), 182.5, 36, 132, 213);
  wedge.style.transition = 'none';
  wedge.style.transform = `rotate(${store.wheelAngle}deg)`;
  stage.append(wedge);

  // Wheel items (live admin-configured slots from /api/player/wheel, fallback to WHEEL_ITEMS)
  const liveSlots = Array.isArray(wData?.config?.slots) && wData.config.slots.length
    ? wData.config.slots.slice(0, WHEEL_ITEM_AT.length).map((s, idx) => ({
        name: s.label || WHEEL_ITEMS[idx % WHEEL_ITEMS.length].name,
        qty: Number(s.itemQty || 1),
        icon: s.icon || WHEEL_ITEMS[idx % WHEEL_ITEMS.length].icon,
        rare: !!s.rare,
      }))
    : WHEEL_ITEMS;
  liveSlots.forEach((it, idx) => {
    const [ix, iy] = WHEEL_ITEM_AT[idx] || WHEEL_ITEM_AT[0];
    const slot = el('div', 'fvn-wheel-item');
    place(slot, ix, iy, 100, 82);
    slot.title = `${it.name}${it.qty > 1 ? ' x' + it.qty : ''}`;
    if (it.rare) slot.style.filter = 'drop-shadow(0 0 6px rgba(250,204,21,0.85))';
    slot.append(
      Object.assign(document.createElement('img'), { src: it.icon, alt: it.name }),
      el('span', null, `${it.name}${it.qty > 1 ? ' x' + it.qty : ''}`)
    );
    stage.append(slot);
  });

  // Pointer arrow + center glowing ball + BẮT ĐẦU button
  stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/fa_arrow.png`, alt: '', className: 'fvn-wheel-arrow' }), 222, 122, 52, 70));
  const spinBtn = el('button', 'fvn-wheel-spin');
  spinBtn.type = 'button';
  spinBtn.title = wData.free_available ? 'Quay MIỄN PHÍ hôm nay!' : 'Bắt đầu quay Bóng Thần Bí';
  place(spinBtn, 166, 167, 161, 161);
  spinBtn.append(
    Object.assign(document.createElement('img'), { src: `${P2}/fa_ball.png`, alt: '', className: 'fvn-wheel-ball' }),
    Object.assign(document.createElement('img'), { src: `${P2}/fa_start.png`, alt: 'Bắt Đầu', className: 'fvn-wheel-start' })
  );
  spinBtn.onclick = async () => {
    if (store.wheelSpinning) return;
    store.wheelSpinning = true;
    try {
      const res = await fetch('/api/player/wheel/spin', {
        method: 'POST', credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ count: store.wheelCount, vip: !!store.wheelVipMode }),
      });
      const out = await res.json().catch(() => null);
      if (!out?.success) {
        store.wheelSpinning = false;
        showToast(out?.message || 'Không thể quay lúc này.');
        return;
      }
      const targetWedge = Number(out.wedge || 0) % 10;
      const targetMod = (targetWedge * 36) % 360;
      const curAngle = Number(store.wheelAngle || 0);
      const curMod = ((curAngle % 360) + 360) % 360;
      let delta = targetMod - curMod;
      if (delta <= 0) delta += 360;
      const nextAngle = curAngle + (5 * 360) + delta;
      store.wheelWedge = targetWedge;
      store.wheelAngle = nextAngle;
      // Hardware-accelerated smooth cubic-bezier deceleration over 3.8s
      void wedge.offsetWidth;
      wedge.style.transition = 'transform 3.8s cubic-bezier(0.15, 0.85, 0.25, 1)';
      wedge.style.transform = `rotate(${nextAngle}deg)`;
      let finished = false;
      const finishSpin = () => {
        if (finished) return;
        finished = true;
        store.wheelSpinning = false;
        if (out.wheel) _wheelCache = out.wheel;
        showToast(out.message || 'Quay thành công!');
        renderModal();
      };
      wedge.addEventListener('transitionend', finishSpin, { once: true });
      setTimeout(finishSpin, 3900);
    } catch (_) {
      store.wheelSpinning = false;
      showToast('Lỗi kết nối máy chủ.');
    }
  };
  stage.append(spinBtn);

  // Spin count stepper (- 1 +)
  stage.append(sprBtn(`${P2}/fa_dec.png`, 170, 470, 25, 25, 'Giảm lượt quay', () => {
    store.wheelCount = Math.max(1, store.wheelCount - 1);
    renderModal();
  }));
  stage.append(place(el('div', 'fvn-wheel-qty', String(store.wheelCount)), 199, 466, 100, 32));
  stage.append(sprBtn(`${P2}/fa_add.png`, 304, 470, 25, 25, 'Tăng lượt quay', () => {
    store.wheelCount = Math.min(10, store.wheelCount + 1);
    renderModal();
  }));

  // ĐẾN VÒNG QUAY VIP (unlocked for VIP >= 3, e.g. VIP 6) + Ball count + MUA + Close X
  const effVip = Math.max(Number(wData.vip_level || 0), Number(store.vipLevel || 0));
  const vipBtn = sprBtn(`${P2}/fa_to_vip.png`, 393, 328, 90, 117,
    store.wheelVipMode ? 'Quay về Vòng Quay Thường' : 'Đến Vòng Quay VIP (VIP 3+)',
    () => {
      if (effVip < 3) {
        showToast('Vòng Quay VIP mở khóa từ VIP 3 trở lên!');
        return;
      }
      store.wheelVipMode = !store.wheelVipMode;
      showToast(store.wheelVipMode ? `Đã mở Vòng Quay VIP (VIP ${effVip} · x2 tỉ lệ quà hiếm & x2 điểm)!` : 'Đã chuyển về Vòng Quay Thường.');
      renderModal();
    });
  if (store.wheelVipMode) vipBtn.style.filter = 'drop-shadow(0 0 10px #facc15) brightness(1.15)';
  stage.append(vipBtn);
  stage.append(tx(String(wData.balls || 0) + (wData.free_available ? ' (+1 Free)' : ''), 734, 56, { size: 14, color: '#ffffff', align: 'right', w: 170, weight: 900 }));
  const buyBtn = sprBtn(`${P2}/fa_buy.png`, 914, 50, 62, 30, 'Mua 1 Bóng Thần Bí (100 Xu / 200 Xu khóa)', async () => {
    try {
      const res = await fetch('/api/player/wheel/buy', {
        method: 'POST', credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ count: 1 }),
      });
      const out = await res.json().catch(() => null);
      if (out?.wheel) _wheelCache = out.wheel;
      showToast(out?.message || (out?.success ? 'Đã mua 1 Bóng Thần Bí!' : 'Không đủ tiền mua Bóng Thần Bí.'));
      renderModal();
    } catch (_) {
      showToast('Lỗi kết nối máy chủ.');
    }
  });
  buyBtn.style.zIndex = '7';
  stage.append(buyBtn);
  const closeBtn = sprBtn(`${P2}/fa_close.png`, 993, 42, 24, 24, 'Đóng', closeModal);
  closeBtn.style.zIndex = '8';
  stage.append(closeBtn);

  // Progress bar + 5 milestone chests (20 / 50 / 80 / 120 / 180)
  stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/fa_line_bg.png`, alt: '' }), 469, 95, 529, 74));
  stage.append(tx(String(wData.spins || 0), 470, 124, { size: 13, color: '#ffffff', align: 'center', w: 34, weight: 900 }));
  const almsX = [535, 632, 728, 824, 921];
  const almsNeed = [20, 50, 80, 120, 180];
  almsX.forEach((ax, idx) => {
    const ch = el('div', 'fvn-wheel-chest');
    place(ch, ax, 96, 78, 84);
    ch.append(
      Object.assign(document.createElement('img'), { src: `${P2}/fa_gift${idx + 1}.png`, alt: '' }),
      el('span', null, `TIÊU ĐỦ ${almsNeed[idx]} ĐỂ NHẬN`)
    );
    stage.append(ch);
  });

  // Clean opaque overlay covering baked-in static headers ("BẢNG XẾP HẠNG GIÀU CÓ" / "TÍCH LŨY NHẬN QUÀ GẦN ĐÂY")
  const rightOverlay = el('div', 'fvn-wheel-right-overlay');
  place(rightOverlay, 522, 178, 476, 272);
  Object.assign(rightOverlay.style, {
    background: 'linear-gradient(180deg, #0b1b38 0%, #0f254a 100%)',
    border: '1px solid rgba(96, 165, 250, 0.45)',
    borderRadius: '12px',
    padding: '12px 14px',
    boxSizing: 'border-box',
    display: 'flex',
    flexDirection: 'column',
    gap: '10px',
    zIndex: '6',
    boxShadow: 'inset 0 1px 0 rgba(255,255,255,0.12)',
  });

  const headerRow = el('div', null);
  Object.assign(headerRow.style, {
    display: 'flex', justifyContent: 'space-between', alignItems: 'center',
    borderBottom: '1px solid rgba(148, 163, 184, 0.25)', paddingBottom: '8px',
  });
  const styled = (node, css) => { node.style.cssText = css; return node; };
  headerRow.append(
    styled(el('span', null, store.wheelVipMode ? '👑 VÒNG QUAY VIP (x2 QUÀ HIẾM)' : '🎯 VÒNG QUAY BÓNG THẦN BÍ'), 'font-size:13px;font-weight:900;color:#fde047;letter-spacing:0.3px'),
    styled(el('span', null, store.wheelVipMode ? `VIP ${effVip} · +20đ/lượt` : 'Quay nhận quà thật · Miễn phí 1 lượt/ngày'), 'font-size:11px;font-weight:800;color:#4ade80')
  );
  rightOverlay.append(headerRow);

  // Bong Bóng Vòng Quay (Wheel Bubble) Exchange / Equip Card
  const bubbleBox = el('div', null);
  Object.assign(bubbleBox.style, {
    background: 'rgba(15, 23, 42, 0.88)', border: '1px solid rgba(250, 204, 21, 0.55)',
    borderRadius: '10px', padding: '12px 14px', color: '#f8fafc',
    display: 'flex', alignItems: 'center', gap: '12px', boxSizing: 'border-box',
  });
  const bImg = Object.assign(document.createElement('img'), { src: `${IT}/shenmiqiu.webp`, alt: 'Bong Bóng Vòng Quay' });
  Object.assign(bImg.style, { width: '58px', height: '58px', objectFit: 'contain', filter: 'drop-shadow(0 0 8px #facc15)' });
  const bInfo = el('div', null);
  bInfo.style.flex = '1';
  bInfo.append(
    styled(el('div', null, '🫧 Bong Bóng Vòng Quay (Đặc Biệt)'), 'font-size:14px;font-weight:800;color:#fde047;margin-bottom:4px'),
    styled(el('div', null, `Điểm Vòng Quay: ${wData.points || 0} · Trạng thái: ${wData.wheel_bubble_owned ? (wData.wheel_bubble_equipped ? 'Đang trang bị' : 'Đã sở hữu') : 'Chưa sở hữu (50 điểm để đổi hoặc quay trúng)'}`), 'font-size:12px;color:#cbd5e1;line-height:1.35')
  );
  const bBtn = el('button', null, wData.wheel_bubble_owned ? (wData.wheel_bubble_equipped ? 'Tháo' : 'Trang bị') : 'Đổi (50đ)');
  bBtn.type = 'button';
  Object.assign(bBtn.style, {
    padding: '8px 12px', borderRadius: '8px', border: 'none', fontWeight: '800', fontSize: '12px', cursor: 'pointer',
    background: wData.wheel_bubble_owned ? '#2563eb' : '#f59e0b', color: wData.wheel_bubble_owned ? '#fff' : '#111827',
  });
  bBtn.onclick = async () => {
    try {
      const res = await fetch('/api/player/wheel/bubble', {
        method: 'POST', credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ action: wData.wheel_bubble_owned ? 'equip' : 'exchange' }),
      });
      const out = await res.json().catch(() => null);
      if (out?.wheel) _wheelCache = out.wheel;
      showToast(out?.message || 'Đã cập nhật Bong Bóng Vòng Quay.');
      renderModal();
    } catch (_) {
      showToast('Lỗi kết nối máy chủ.');
    }
  };
  bubbleBox.append(bImg, bInfo, bBtn);
  rightOverlay.append(bubbleBox);

  const tipsBox = el('div', null);
  Object.assign(tipsBox.style, {
    background: 'rgba(30, 58, 138, 0.35)', border: '1px solid rgba(96, 165, 250, 0.25)',
    borderRadius: '8px', padding: '10px 12px', fontSize: '11.5px', color: '#e2e8f0', lineHeight: '1.45',
  });
  tipsBox.innerHTML = '<div>• Mỗi lượt quay nhận <b>+10 Điểm Vòng Quay</b> & quà gửi thẳng vào Túi Đồ.</div>'
    + '<div>• Dùng nút <b>MUA</b> góc trên (100 Xu / 200 Xu khóa) hoặc hoàn thành <b>Nhiệm Vụ Ngày/Tuần</b> để nhận thêm Bóng Thần Bí.</div>';
  rightOverlay.append(tipsBox);

  stage.append(rightOverlay);
  return stage;
}

// ── 9. Growth, Newbie, Card, Accum, VIP (Image 8), First ──
function renderGrowthPanel() {
  const stage = makeStage(751, 590, `${P}/eg_grow.png`);
  stage.append(sprBtn(`${P}/ev_close.png`, 717, 71, 24, 24, 'Đóng', closeModal));
  stage.append(tx(`Cấp hiện tại: Lv.${store.charLevel}`, 46, 114, { size: 14, color: '#ffe878', weight: 900 }));

  const claimed = getClaimedGrowth();
  if (!store.eventsLoaded && !store.eventsLoading) loadEventsState(true, false);
  const list = el('div', 'fvn-grow-list');
  for (const row of GROWTH_ROWS) {
    const item = el('div', 'fvn-grow-row');
    const isClaimed = claimed.has(row.id), unlocked = store.charLevel >= row.level;
    item.append(el('div', 'fvn-grow-title', row.title), el('div', 'fvn-grow-prog', unlocked ? 'Đã đạt điều kiện' : `Lv.${store.charLevel} / Lv.${row.level}`));
    const rew = el('div', 'fvn-grow-rewards');
    for (const [name, qty, icon] of row.rewards) {
      const chip = el('div', 'fvn-reward-chip');
      chip.append(Object.assign(document.createElement('img'), { src: icon, alt: '' }), el('span', null, name), el('strong', null, `x${qty}`));
      rew.append(chip);
    }
    item.append(rew);
    if (isClaimed) {
      item.append(place(Object.assign(document.createElement('img'), { src: `${P}/eg_got.png`, alt: 'Đã nhận' }), 533, 50, 92, 63));
    } else if (unlocked) {
      item.append(sprBtn(`${P}/eg_get.png`, 538, 66, 81, 34, 'Nhận thưởng', async () => {
        try {
          const res = await fetch('/api/events/claim', {
            method: 'POST', credentials: 'same-origin',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ kind: 'growth', id: row.id }),
          });
          const out = await res.json().catch(() => null);
          if (!res.ok || (!out?.success && !out?.already_claimed)) {
            showToast(out?.message || 'Không thể nhận quà lúc này.');
            return;
          }
          claimed.add(row.id);
          if (out?.claimed || out?.login_days) applyServerEventState(out);
          if (out?.wallet) window.fvnSyncLiveWallet?.(out.wallet);
          showToast(out?.message || `Đã nhận Quà Trưởng Thành (${row.title})!`);
          if (out?.success) playItemAcquire(row.rewards.map(([name, qty, icon]) => ({ name, quantity: qty, iconUrl: icon })));
          refreshBadges();
          renderModal();
        } catch {
          showToast('Lỗi kết nối máy chủ.');
        }
      }));
    } else {
      item.append(sprBtn(`${P}/eg_get_off.png`, 538, 66, 81, 34, 'Chưa đủ cấp', () => showToast(`Cần đạt cấp ${row.level} để nhận mốc này.`)));
    }
    list.append(item);
  }
  stage.append(list);
  return stage;
}

function renderNewbiePanel() {
  const stage = makeStage(813, 543, `${P}/nb_frame.png`);
  stage.append(sprBtn(`${P}/nb_close.png`, 776, 31, 24, 24, 'Đóng', closeModal));
  const claimed = getClaimedNewbie();
  const loginDays = Math.max(1, Number(store.serverLoginDays) || 1);

  NEWBIE_STAGES.forEach((st, idx) => {
    const [bx, by, isBig] = NEWBIE_BOXES[idx];
    const side = isBig ? 109 : 83;
    const isSel = store.newbiePick === idx, isGot = claimed.has(st.day);
    const box = el('button', 'fvn-nb-box');
    box.type = 'button';
    place(box, bx, by, side, side);
    box.append(Object.assign(document.createElement('img'), { src: isBig ? `${P}/nb_big.png` : `${P}/nb_small.png`, alt: '', className: 'fvn-nb-bg' }));
    if (isSel) box.append(Object.assign(document.createElement('img'), { src: isBig ? `${P}/nb_big_sel.png` : `${P}/nb_small_sel.png`, alt: '', className: 'fvn-nb-sel' }));
    if (st.icon) {
      const ico = Object.assign(document.createElement('img'), { src: st.icon, alt: st.tag });
      Object.assign(ico.style, {
        position: 'relative', zIndex: '2', width: isBig ? '42px' : '32px', height: isBig ? '42px' : '32px',
        objectFit: 'contain', filter: 'drop-shadow(0 2px 3px rgba(0,0,0,0.65))', pointerEvents: 'none',
      });
      box.append(ico);
    }
    box.append(el('span', 'fvn-nb-day', `Ngày ${st.day}`), el('span', 'fvn-nb-tag', st.tag));
    if (isGot) box.append(Object.assign(document.createElement('img'), { src: `${P}/nb_got.png`, alt: 'Đã nhận', className: 'fvn-nb-got' }));
    box.onclick = () => { store.newbiePick = idx; renderModal(); };
    stage.append(box);
  });

  const picked = NEWBIE_STAGES[store.newbiePick] || NEWBIE_STAGES[0];
  stage.append(tx(`Thưởng tích lũy login ${picked.day} ngày`, 38, 420, { size: 14, color: '#ffffff', weight: 900 }));
  stage.append(tx(`Tích lũy login ${loginDays} ngày`, 579, 420, { size: 12.5, color: '#ffe878', align: 'center', w: 200 }));
  picked.rewards.slice(0, 6).forEach(([name, qty, iconUrl], i) => {
    const [dx, dy] = NEWBIE_DETAIL_XY[i];
    const tile = el('div', 'fvn-nb-detail-tile');
    place(tile, dx, dy, 70, 70);
    Object.assign(tile.style, {
      display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'space-between',
      padding: '3px 2px', boxSizing: 'border-box', overflow: 'hidden',
    });
    tile.title = `${name} x${qty}`;
    if (iconUrl) {
      const img = Object.assign(document.createElement('img'), { src: iconUrl, alt: name });
      Object.assign(img.style, {
        width: '36px', height: '36px', objectFit: 'contain',
        filter: 'drop-shadow(0 1px 3px rgba(0,0,0,0.65))', flexShrink: '0',
      });
      tile.append(img);
    }
    const nm = el('span', 'fvn-nb-tname', name);
    Object.assign(nm.style, { fontSize: '9.5px', lineHeight: '1.05', maxWidth: '66px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', textAlign: 'center' });
    const qt = el('span', 'fvn-nb-tnum', `x${qty}`);
    Object.assign(qt.style, { fontSize: '10.5px', fontWeight: '900', color: '#ffe866', lineHeight: '1' });
    tile.append(nm, qt);
    stage.append(tile);
  });

  const alreadyGot = claimed.has(picked.day), canGet = loginDays >= picked.day && !alreadyGot;
  if (alreadyGot) {
    stage.append(place(Object.assign(document.createElement('img'), { src: `${P}/nb_got.png`, alt: 'Đã nhận' }), 631, 440, 92, 63));
  } else {
    const getBtn = sprBtn(`${P}/nb_get.png`, 633, 442, 88, 59, canGet ? 'Nhận quà tân thủ' : `Cần tích lũy ${picked.day} ngày`, async () => {
      if (!canGet) return showToast(`Cần tích lũy đăng nhập đủ ${picked.day} ngày (hiện tại: ${loginDays}/${picked.day}).`);
      try {
        const res = await fetch('/api/events/claim', {
          method: 'POST', credentials: 'same-origin',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ kind: 'newbie', id: String(picked.day) }),
        });
        const out = await res.json().catch(() => null);
        if (!res.ok || (!out?.success && !out?.already_claimed)) {
          showToast(out?.message || 'Không thể nhận quà tân thủ.');
          return;
        }
        claimed.add(picked.day);
        if (out?.claimed || out?.login_days) applyServerEventState(out);
        if (out?.wallet) window.fvnSyncLiveWallet?.(out.wallet);
        showToast(out?.message || `Đã nhận Quà Tân Thủ Ngày ${picked.day}!`);
        if (out?.success) playItemAcquire(picked.rewards.slice(0, 6).map(([name, qty, iconUrl]) => ({ name, quantity: qty, iconUrl, isGold: picked.day >= 7 })));
        refreshBadges();
        renderModal();
      } catch {
        showToast('Lỗi kết nối máy chủ.');
      }
    });
    if (!canGet) { getBtn.style.opacity = '0.48'; getBtn.style.filter = 'grayscale(0.75)'; }
    stage.append(getBtn);
  }
  return stage;
}

function renderCardPanel() {
  const stage = makeStage(671, 408, `${P}/ev_rebate.png`);
  stage.append(sprBtn(`${P}/ev_close.png`, 635, 25, 24, 24, 'Đóng', closeModal));
  for (const [sx, sy, ic, lbl, num] of [[240, 128, `${P}/ev_aw_gift.png`, 'Xu Khóa', 'x30'], [388, 128, `${P}/ev_aw_money.png`, 'Bạc', 'x50K']]) {
    const chip = el('div', 'fvn-card-chip');
    place(chip, sx, sy, 62, 68);
    chip.append(Object.assign(document.createElement('img'), { src: ic, alt: '' }), el('span', null, lbl), el('strong', null, num));
    stage.append(chip);
  }
  stage.append(tx('Thẻ Tháng Bang Bang 43 — nhận Xu Khóa & Bạc mỗi ngày trong 30 ngày.', 222, 228, { size: 12.5, color: '#eaf6ff', w: 410 }));
  stage.append(tx('0', 224, 302, { size: 25, color: '#fdff60', weight: 900 }));
  stage.append(tx('0', 504, 302, { size: 25, color: '#fdff60', weight: 900 }));
  stage.append(sprBtn(`${P}/ev_rb_pay.png`, 552, 300, 73, 43, 'Gia hạn thẻ tháng', () => showToast('Chức năng nạp đang phát triển trên máy chủ cục bộ!')));
  stage.append(sprBtn(`${P}/ev_rb_buy.png`, 241, 360, 140, 33, 'Kích hoạt Thẻ Tháng', () => showToast('Chức năng nạp đang phát triển trên máy chủ cục bộ!')));
  return stage;
}

function renderAccumPanel() {
  const stage = makeStage(859, 617, `${P}/ew_tc.png`);
  stage.append(sprBtn(`${P}/ev_close.png`, 823, 22, 24, 24, 'Đóng', closeModal));
  stage.append(tx('0', 749, 220, { size: 16, color: '#fede04', weight: 900, w: 70 }));

  const list = el('div', 'fvn-tc-list');
  ACCUM_TIERS.forEach((tier, i) => {
    const btn = el('button', `fvn-tc-tier${store.accumPick === i ? ' active' : ''}`);
    btn.type = 'button';
    btn.append(el('span', 'fvn-tc-badge', String(tier.idx)), el('span', 'fvn-tc-label', tier.title));
    btn.onclick = () => { store.accumPick = i; renderModal(); };
    list.append(btn);
  });
  stage.append(list);

  const cur = ACCUM_TIERS[store.accumPick] || ACCUM_TIERS[0];
  stage.append(tx(cur.title, 336, 322, { size: 22, color: '#ffffff', weight: 900, w: 430, align: 'center' }));
  stage.append(tx('PHẦN\nTHƯỞNG', 318, 360, { size: 10, color: '#ffffff', weight: 900, w: 68, align: 'center' }));

  const rewBox = el('div', 'fvn-tc-rewards');
  for (const [name, qty, ic, q] of cur.rewards) {
    const item = el('div', 'fvn-tc-item');
    item.title = `${name} ×${qty}`;
    const frame = el('div', `fvn-tc-tile q-${q || 1}`);
    frame.append(Object.assign(document.createElement('img'), { src: ic, alt: name }), el('span', 'fvn-tc-name', name));
    item.append(frame, el('strong', 'fvn-tc-qty', String(qty)));
    rewBox.append(item);
  }
  stage.append(rewBox);
  stage.append(sprBtn(`${P}/ew_tc_go.png`, 569, 551, 112, 45, 'Nạp ngay', () => showToast('Chức năng nạp đang phát triển trên máy chủ cục bộ!')));
  return stage;
}

function applyVipPayload(d) {
  if (!d || typeof d !== 'object') return;
  if (d.vipLevel != null) store.vipLevel = Number(d.vipLevel || 0);
  if (d.vipPoints != null) store.vipPoints = Number(d.vipPoints || 0);
  if (d.vipTime != null) store.vipTime = Number(d.vipTime || 0);
  if (d.daysLeft != null) store.vipDaysLeft = Number(d.daysLeft || 0);
  if (d.nextLevel != null) store.vipNextLevel = Number(d.nextLevel || 1);
  if (d.nextTarget != null) store.vipNextTarget = Number(d.nextTarget || 10);
  if (Array.isArray(d.claimed)) store.vipClaimed = d.claimed.map(x => Number(x)).filter(Number.isFinite);
  if (d.cash != null) store.vipCash = Number(d.cash || 0);
  if (Array.isArray(d.packages)) store.vipPackages = d.packages;
  if (d.currency || d.vipPoints != null || d.vipTime != null) {
    const xmlMinPts = [0, 10, 250, 500, 2000, 7000, 15000][Math.max(0, Math.min(6, store.vipLevel || 0))] || 0;
    const syncedVip = { ...d, vipPoints: Math.max(Number(d.vipPoints || 0), xmlMinPts) };
    window.fvnSyncLiveWallet?.(d.currency || null, syncedVip);
  }
}

async function loadVipStatus(rerender = true) {
  try {
    const res = await fetch('/api/vip/status', { cache: 'no-store' });
    if (!res.ok) return;
    const d = await res.json();
    if (!d?.success) return;
    applyVipPayload(d);
    if (rerender && !overlay.hidden && store.activeTab === 'vip') renderModal();
  } catch {}
}

async function buyVipPackage(pkgId) {
  if (store.vipBusy) return;
  store.vipBusy = true;
  renderModal();
  try {
    const res = await fetch('/api/vip/buy', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ packageId: pkgId }),
    });
    const d = await res.json().catch(() => ({}));
    if (!res.ok || !d.success) {
      showToast(d.message || 'Không thể kích hoạt VIP.');
      return;
    }
    applyVipPayload(d);
    store.vipBuyOpen = false;
    showToast(d.message || `Kích hoạt VIP${store.vipLevel} thành công!`);
  } catch {
    showToast('Mất kết nối máy chủ khi nạp VIP.');
  } finally {
    store.vipBusy = false;
    renderModal();
  }
}

async function claimVipGift(tier) {
  if (store.vipBusy) return;
  store.vipBusy = true;
  renderModal();
  try {
    const res = await fetch('/api/vip/claim', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ level: tier }),
    });
    const d = await res.json().catch(() => ({}));
    if (!res.ok || !d.success) {
      showToast(d.message || 'Chưa thể nhận quà VIP.');
      return;
    }
    applyVipPayload(d);
    showToast(d.message || `Đã nhận quà VIP${tier}!`);
    const vipItems = Array.isArray(d.granted) && d.granted.length
      ? d.granted.map(r => ({ name: r.name || `Quà VIP${tier}`, quantity: r.quantity || r.count || 1, iconUrl: r.icon || `${P}/ev_aw_gift.png`, isGold: true }))
      : [{ name: `Quà VIP${tier}`, quantity: 1, iconUrl: `${P}/ev_aw_gift.png`, isGold: true }];
    playItemAcquire(vipItems);
  } catch {
    showToast('Mất kết nối máy chủ.');
  } finally {
    store.vipBusy = false;
    renderModal();
  }
}

// Image 8: VIP panel matching Godot pixel-for-pixel + Live VIP Upgrade & Gift Claim
function renderVipPanel() {
  if (store.vipPrivOpen) {
    const stage = makeStage(825, 563, `${P}/ep_priv.png`);
    stage.append(sprBtn(`${P}/ep_close.png`, 789, 27, 24, 24, 'Quay lại VIP', () => { store.vipPrivOpen = false; renderModal(); }));
    const page = store.vipPrivPage;
    const ptsMap = [0, 10, 100, 300, 700, 1500, 3000];
    stage.append(tx(`VIP ${page}`, 152, 154, { size: 18, color: '#ffe86b', weight: 900 }));
    stage.append(tx(`${ptsMap[page] || page * 500} điểm VIP`, 288, 160, { size: 14, color: '#ffffff', weight: 700 }));
    const desc = el('div', 'fvn-tx');
    place(desc, 178, 198, 308, 300);
    desc.style.fontSize = '13px'; desc.style.lineHeight = '1.65'; desc.style.whiteSpace = 'pre-line';
    desc.textContent =
      `Đặc quyền VIP ${page}:\n` +
      `• Giảm thời gian hồi sinh: -${page} Giây\n` +
      `• Lượt hồi sinh thêm: +${page >= 5 ? 3 : page >= 3 ? 2 : 1}\n` +
      `• Cộng thêm Bạc & EXP sau trận: +${50 + (page - 1) * 10}%\n` +
      `• Vật liệu Phụ Bản: +${20 + (page - 1) * 5}%\n` +
      `• Tăng Thể Lực mỗi ngày: +${20 + (page - 1) * 10}`;
    stage.append(desc);
    stage.append(sprBtn(`${P}/ep_left.png`, 57, 301, 52, 99, 'VIP trước', () => { store.vipPrivPage = page > 1 ? page - 1 : 6; renderModal(); }));
    stage.append(sprBtn(`${P}/ep_right.png`, 707, 301, 52, 99, 'VIP tiếp', () => { store.vipPrivPage = page < 6 ? page + 1 : 1; renderModal(); }));
    stage.append(sprBtn(`${P}/ep_more.png`, 659, 85, 75, 36, 'Nạp VIP', () => { store.vipPrivOpen = false; store.vipBuyOpen = true; renderModal(); }));
    return stage;
  }

  const stage = makeStage(661, 606, `${P}/ew_vip.png`);
  stage.append(sprBtn(`${P}/ev_close.png`, 625, 31, 24, 24, 'Đóng', closeModal));

  const headerAvatar = document.querySelector('.m8-header .m83-character-avatar img, .m8-header img[src*="avatar"]');
  const avatarSrc = (headerAvatar && headerAvatar.src && !headerAvatar.src.includes('coin')) ? headerAvatar.src : `${BASE}/ev_vip.png`;
  stage.append(Object.assign(document.createElement('img'), { src: avatarSrc, alt: '', className: 'fvn-vip-avatar' }));

  const vipTag = store.vipLevel > 0 ? `  [VIP${store.vipLevel} · còn ${store.vipDaysLeft || 30} ngày]` : '';
  stage.append(tx(`${store.charName || 'BBer'}${vipTag}`, 94, 66, { size: 15, color: store.vipLevel > 0 ? '#ffe86b' : '#004b9e', weight: 900 }));
  stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/ew_tobe.png`, alt: '' }), 221, 104, 122, 22));
  stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/ew_buy_bg.png`, alt: '' }), 344, 96, 100, 38));
  stage.append(sprBtn(`${P2}/ew_buy.png`, 350, 97, 89, 30, 'Nạp VIP bằng Xu', () => {
    store.vipBuyOpen = !store.vipBuyOpen;
    renderModal();
  }));
  stage.append(sprBtn(`${P}/ew_priv.png`, 501, 59, 98, 37, 'Đặc Quyền VIP', () => {
    store.vipBuyOpen = false;
    store.vipPrivOpen = true;
    store.vipPrivPage = Math.max(1, Math.min(6, store.vipLevel || 1));
    renderModal();
  }));

  const nextLv = store.vipNextLevel || Math.min(6, store.vipLevel + 1);
  const targetPts = store.vipNextTarget || (store.vipLevel >= 1 ? 100 : 10);
  const barTrack = el('div', 'fvn-vip-bar-track');
  const barFill = el('div', 'fvn-vip-bar-fill');
  barFill.style.width = `${Math.min(100, Math.round((store.vipPoints / Math.max(1, targetPts)) * 100))}%`;
  barTrack.append(barFill);
  stage.append(barTrack);
  stage.append(tx(`${store.vipPoints}/${targetPts}`, 98, 192, { size: 14, color: '#ffffff', align: 'center', w: 320 }));
  const badgeLv = Math.max(1, Math.min(6, store.vipLevel > 0 ? store.vipLevel : nextLv));
  const vipBadgePill = el('div', 'fvn-vip-lv-pill', `VIP${badgeLv}`);
  Object.assign(vipBadgePill.style, {
    position: 'absolute', left: '420px', top: '186px', width: '54px', height: '26px',
    display: 'flex', alignItems: 'center', justifyContent: 'center',
    borderRadius: '13px', background: 'linear-gradient(180deg,#ffe066,#d97706)',
    border: '2px solid #fff6cc', color: '#3b1d00', fontWeight: '900', fontSize: '13px',
    boxShadow: '0 2px 6px rgba(0,0,0,0.45)',
  });
  stage.append(vipBadgePill);

  // Claimable VIP Gift Box (claims lowest unclaimed tier <= vipLevel)
  const claimed = store.vipClaimed || [];
  let claimableTier = 0;
  for (let t = 1; t <= store.vipLevel; t++) {
    if (!claimed.includes(t)) { claimableTier = t; break; }
  }
  const giftBtn = el('button', `fvn-spr-btn fvn-vip-gift-btn${claimableTier ? ' is-ready' : ''}`);
  giftBtn.type = 'button';
  giftBtn.disabled = !!store.vipBusy;
  place(giftBtn, 486, 168, 76, 76);
  giftBtn.title = claimableTier ? `Nhấn để nhận quà VIP${claimableTier}` : `Đạt VIP${nextLv} để mở hộp quà`;
  giftBtn.append(Object.assign(document.createElement('img'), { src: `${IT}/gift_icon_level_vip1.webp`, alt: 'Quà VIP', className: 'fvn-vip-giftbox' }));
  if (claimableTier) {
    giftBtn.append(el('span', 'fvn-vip-gift-badge', `Nhận VIP${claimableTier}`));
  }
  giftBtn.onclick = () => {
    if (claimableTier) claimVipGift(claimableTier);
    else if (store.vipLevel > 0) showToast(`Bạn đã nhận hết quà tới VIP${store.vipLevel}! Nâng cấp VIP${nextLv} để nhận tiếp.`);
    else { store.vipBuyOpen = true; renderModal(); }
  };
  stage.append(giftBtn);

  const subMsg = claimableTier
    ? `Chúc mừng VIP${store.vipLevel}! Nhấn hộp quà bên phải để nhận quà VIP${claimableTier}!`
    : (store.vipLevel >= 6 ? 'Bạn đã đạt cấp VIP tối đa (VIP6)!' : `Tăng thành VIP${nextLv} được nhận 1 quà VIP${nextLv}`);
  stage.append(tx(subMsg, 64, 236, { size: 14.5, color: claimableTier ? '#ffe86b' : '#ffffff', align: 'center', w: 400, weight: 800 }));
  if (store.vipLevel === 0) {
    stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/ew_c22.png`, alt: '' }), 40, 278, 384, 23));
  } else {
    stage.append(tx(`Đang kích hoạt VIP${store.vipLevel} · Còn ${store.vipDaysLeft || 30} ngày · Điểm Tôn Quý: ${store.vipPoints}`, 40, 278, { size: 13.5, color: '#9effb8', weight: 800 }));
  }

  // Exact 9 perk values & locks (dynamically unlock as VIP level rises!)
  const lv = store.vipLevel || 0;
  const perkValues = [
    [31, 339, `-${Math.max(1, lv)}Giây`, lv < 1],
    [141, 339, `+${lv >= 3 ? 2 : 1}`, lv < 1],
    [251, 339, `+${50 + Math.max(0, lv - 1) * 10}%`, lv < 1],
    [361, 339, `+${20 + Math.max(0, lv - 1) * 5}%`, lv < 1],
    [471, 339, `${20 + Math.max(0, lv - 1) * 10}`, lv < 1],
    [31, 433, 'VIP1', lv < 1], [141, 433, 'VIP2', lv < 2], [251, 433, 'VIP3', lv < 3], [361, 433, 'VIP4', lv < 4],
  ];
  for (const [px, py, val, locked] of perkValues) {
    if (val) stage.append(tx(val, px + 8, py + 52, { size: 12, color: locked ? '#cbd5e1' : '#ffe86b', align: 'right', w: 62, weight: 900 }));
    if (locked) stage.append(place(Object.assign(document.createElement('img'), { src: `${P2}/ew_lock.png`, alt: 'Khóa', className: 'fvn-vip-lock' }), px, py, 77, 73));
  }

  // Interactive VIP Purchase Drawer overlay inside VIP modal
  if (store.vipBuyOpen) {
    const drawer = el('div', 'fvn-vip-buy-drawer');
    const head = el('div', 'fvn-vip-buy-head');
    head.append(el('strong', null, `Kích Hoạt / Nâng Cấp VIP (Xu hiện có: ${(store.vipCash || 0).toLocaleString('vi-VN')} Xu)`));
    const closeDrawer = el('button', 'fvn-vip-buy-x', '✕');
    closeDrawer.type = 'button';
    closeDrawer.onclick = () => { store.vipBuyOpen = false; renderModal(); };
    head.append(closeDrawer);
    drawer.append(head);

    const pkgs = store.vipPackages?.length ? store.vipPackages : [
      { id: 'vip_month', name: 'Gói VIP 30 Ngày (+10 ĐTQ)', costCash: 200, points: 10, days: 30 },
      { id: 'vip_pack_100', name: 'Gói VIP Bạc (+100 ĐTQ · 30 Ngày)', costCash: 1500, points: 100, days: 30 },
      { id: 'vip_pack_500', name: 'Gói Siêu VIP (+500 ĐTQ · 90 Ngày)', costCash: 5000, points: 500, days: 90 },
    ];
    for (const pkg of pkgs) {
      const row = el('div', 'fvn-vip-pkg-row');
      const info = el('div', 'fvn-vip-pkg-info');
      info.append(el('strong', null, pkg.name), el('span', null, `Giá: ${pkg.costCash.toLocaleString('vi-VN')} Xu`));
      const btn = el('button', 'fvn-vip-pkg-btn', store.vipBusy ? 'Đang xử lý…' : 'Mua ngay');
      btn.type = 'button';
      btn.disabled = !!store.vipBusy;
      btn.onclick = () => buyVipPackage(pkg.id);
      row.append(info, btn);
      drawer.append(row);
    }
    stage.append(drawer);
  }
  return stage;
}

function renderFirstPanel() {
  const stage = makeStage(722, 444, `${P}/ef_first.png`, 378);
  stage.append(sprBtn(`${P}/ef_close.png`, 650, 70, 42, 38, 'Đóng', closeModal));
  const slotX = [26, 125, 224, 323];
  FIRST_REWARDS.forEach(([name, qty, ic], idx) => {
    const slot = el('div', 'fvn-first-slot');
    place(slot, slotX[idx], 264, 88, 98);
    slot.append(Object.assign(document.createElement('img'), { src: ic, alt: '' }), el('span', null, name), el('strong', null, qty));
    stage.append(slot);
  });
  stage.append(sprBtn(`${P}/ef_go.png`, 290, 386, 139, 53, 'Nạp Lần Đầu', () => showToast('Chức năng nạp đang phát triển trên máy chủ cục bộ!')));
  return stage;
}

function renderModal() {
  panelViewport.replaceChildren();
  let stage;
  switch (store.activeTab) {
    case 'christmas':
    case 'bonfire':   stage = renderChristmasPanel(); break;
    case 'growth':    stage = renderGrowthPanel(); break;
    case 'newbie':    stage = renderNewbiePanel(); break;
    case 'card':      stage = renderCardPanel(); break;
    case 'accum':     stage = renderAccumPanel(); break;
    case 'vip':       stage = renderVipPanel(); break;
    case 'first':     stage = renderFirstPanel(); break;
    case 'exchange':  stage = renderExchangePanel(); break;
    case 'prize':     stage = renderPrizePanel(); break;
    case 'training':  stage = renderTrainingPanel(); break;
    case 'quest':     stage = renderQuestPanel(); break;
    case 'daily_act': stage = renderDailyActivityPanel(); break;
    case 'wheel':     stage = renderWheelPanel(); break;
    case 'sign':
    default:          stage = renderSignPanel(); break;
  }
  panelViewport.append(stage);
  refreshBadges();
}

function rescaleModalViewport() {
  if (overlay.hidden) return;
  const stage = panelViewport.firstElementChild;
  if (!stage) return;
  const active = document.activeElement;
  if (active && overlay.contains(active) && active.matches('input,textarea,[contenteditable="true"]')) {
    try { active.scrollIntoView({ block: 'center', inline: 'nearest' }); } catch {}
    return;
  }
  const w = Number(stage.dataset.fvnBaseW) || parseFloat(stage.style.width) || 0;
  const h = Number(stage.dataset.fvnBaseH) || parseFloat(stage.style.height) || 0;
  if (!(w > 0 && h > 0)) return;
  const maxW = Math.max(320, window.innerWidth - 40);
  const maxH = Math.max(240, window.innerHeight - 36);
  const scale = Math.min(1, maxW / w, maxH / h);
  stage.style.transform = scale < 0.999 ? `scale(${scale})` : 'none';
  panelViewport.style.width = `${Math.round(w * scale)}px`;
  panelViewport.style.height = `${Math.round(h * scale)}px`;
}

window.addEventListener('resize', rescaleModalViewport);

// Public API
window.fvnOpenEvents = (tabId) => {
  closeDailyTray();
  if (tabId && VALID_EVENT_TABS.has(tabId)) store.activeTab = tabId;
  store.vipPrivOpen = false;
  store.vipBuyOpen = false;
  store.ruleOpen = false;
  store.bonfireRule = false;
  overlay.hidden = false;
  renderModal();
  if (store.activeTab === 'vip') loadVipStatus(true);
  if (store.activeTab === 'growth') loadEventsState(true, false);
  if (store.activeTab === 'newbie') loadEventsState(true, true);
  if (store.activeTab === 'christmas' || store.activeTab === 'bonfire') loadChristmasStatus(false);
};

window.fvnOpenReputation = (state) => {
  closeDailyTray();
  const ch = state?.meta?.character || {};
  const rep = Number(ch.reputation ?? ch.credit ?? ch.honorScore ?? 100);
  const score = Number.isFinite(rep) ? Math.max(0, Math.min(100, rep)) : 100;
  const rankLabel = score >= 95 ? 'Rất Tốt' : score >= 80 ? 'Tốt' : score >= 60 ? 'Cảnh Báo' : 'Hạn Chế';
  panelViewport.replaceChildren();
  const stage = el('div', 'fvn-panel-stage fvn-rep-stage');
  const w = 440, h = 340;
  stage.style.width = `${w}px`;
  stage.style.height = `${h}px`;
  const scale = Math.min(1, (window.innerWidth - 40) / w, (window.innerHeight - 40) / h);
  stage.style.transform = scale < 0.999 ? `scale(${scale})` : 'none';
  panelViewport.style.width = `${Math.round(w * scale)}px`;
  panelViewport.style.height = `${Math.round(h * scale)}px`;

  const card = el('div', 'fvn-rep-card');
  const head = el('div', 'fvn-rep-head');
  head.append(
    Object.assign(document.createElement('img'), { src: `${BASE}/hud/rep_title.png`, alt: 'Điểm Uy Tín', className: 'fvn-rep-title-img' }),
    sprBtn(`${P}/ev_close.png`, 398, 10, 24, 24, 'Đóng', closeModal)
  );
  const body = el('div', 'fvn-rep-body');
  const badge = el('div', 'fvn-rep-score-box');
  badge.append(
    Object.assign(document.createElement('img'), { src: `${BASE}/hud/social_rep.png`, alt: '' }),
    el('strong', 'fvn-rep-score-num', `${score} / 100`),
    el('span', 'fvn-rep-rank', `Trạng thái: ${rankLabel}`)
  );
  const bar = el('div', 'fvn-rep-bar');
  const fill = el('div', 'fvn-rep-bar-fill');
  fill.style.width = `${score}%`;
  bar.append(fill);
  const desc = el('div', 'fvn-rep-desc',
    '• Hoàn thành trận đấu PvP / PvE để duy trì và hồi phục Điểm Uy Tín.\n' +
    '• Thoát trận giữa chừng hoặc AFK sẽ bị trừ Điểm Uy Tín.\n' +
    '• Điểm Uy Tín từ 80 trở lên được tham gia Đấu Xếp Hạng và nhận đủ thưởng.'
  );
  const okBtn = el('button', 'fvn-rep-ok', 'Đã hiểu');
  okBtn.type = 'button';
  okBtn.onclick = closeModal;
  body.append(badge, bar, desc, okBtn);
  card.append(head, body);
  stage.append(card);
  panelViewport.append(stage);
  overlay.hidden = false;
};

let lobbyCallbacks = {};
const lobbyChromeNodes = [];

// ── Top-Right Floating Godot `acts`, Daily Tray (Image 1), Left/Right Columns & Chat ──
window.fvnMountLobbyEvents = (headerHost, stageHost, callbacks) => {
  if (callbacks) lobbyCallbacks = { ...lobbyCallbacks, ...callbacks };
  const target = headerHost || document.querySelector('.m8-header');
  const stage = stageHost || document.querySelector('.m8-stage');
  if (!target) return;

  if (!target.querySelector('.fvn-acts-strip')) {
    const strip = el('div', 'fvn-acts-strip');
    strip.setAttribute('role', 'toolbar');
    strip.setAttribute('aria-label', 'Sự kiện sảnh');

    // Image 1: Daily dropdown tray under QUÀ MỖI NGÀY
    dailyTrayEl = el('div', 'fvn-daily-tray');
    dailyTrayEl.hidden = true;
    dailyTrayEl.setAttribute('role', 'menu');
    const trayItems = [
      { id: 'trian',   label: 'Quà Tri Ân',     icon: `${P2}/btn_trian.png`,   onClick: () => { store.exchangeTab = 'giftcode'; window.fvnOpenEvents('exchange'); } },
      { id: 'sign',    label: 'Điểm Danh Ngày', icon: `${P2}/daily_online.png`, onClick: () => window.fvnOpenEvents('sign') },
    ];
    for (const ti of trayItems) {
      const tb = el('button', 'fvn-daily-tray-btn');
      tb.type = 'button';
      tb.dataset.trayItem = ti.id;
      tb.title = ti.label;
      tb.append(Object.assign(document.createElement('img'), { src: ti.icon, alt: '' }), el('span', null, ti.label));
      tb.onclick = (e) => { e.stopPropagation(); closeDailyTray(); ti.onClick(); };
      dailyTrayEl.append(tb);
    }

    const topActs = [
      { id: 'chill', title: 'Sự Kiện: Vòng Quay Ô Vuông (777)', icon: '/login_override/chill_event/btn_chill_event.png?v=2', isXmasHero: true, label: 'VÒNG QUAY', testId: 'fvn-chill-event-btn', onClick: () => { closeDailyTray(); window.bbOpenChillEvent?.(); } },
      { id: 'christmas', title: 'Sự Kiện Giáng Sinh · Đổi Quà', icon: `${XMAS}/xmas_event_btn_notified.png?v=1`, isXmasHero: true, testId: 'fvn-xmas-event-btn', onClick: () => window.fvnOpenEvents('christmas') },
      { id: 'growth', title: 'Quà Trưởng Thành', icon: `${H}/main_growth_gift.png`, word: `${H}/main_word_growth_gift_t.png`, tall: true, onClick: () => window.fvnOpenEvents('growth') },
      { id: 'sign',   title: 'Quà Mỗi Ngày',     icon: `${H}/main_daily_reward.png`, word: `${H}/main_word_daily_reward_t.png`, onClick: (e) => { e?.stopPropagation?.(); dailyTrayEl.hidden = !dailyTrayEl.hidden; } },
      { id: 'newbie', title: 'Quà Tân Thủ 30N',  icon: `${P}/nb_act.png`, label: 'QUÀ TÂN THỦ', onClick: () => window.fvnOpenEvents('newbie') },
      { id: 'boss',   title: 'Boss Thế Giới',    icon: `${H}/main_worldBoss.png`, word: `${H}/main_word_worldBoss_t.png`, testId: 'm30-nav-worldboss', onClick: () => { closeDailyTray(); lobbyCallbacks.onWorldBoss?.(); } },
      { id: 'accum',  title: 'Nạp Tích Lũy',     icon: `${H}/main_accumulate.png`, word: `${H}/main_word_accumulate_t.png`, onClick: () => window.fvnOpenEvents('accum') },
      { id: 'card',   title: 'Phúc Lợi Thẻ Tháng', icon: `${H}/main_cashBack_t.png`, word: `${H}/main_word_cashBack_t.png`, onClick: () => window.fvnOpenEvents('card') },
      { id: 'first',  title: 'Quà Nạp Lần Đầu',  icon: `${H}/main_firstPayAward.png`, word: `${H}/main_word_firstPay_t.png`, onClick: () => window.fvnOpenEvents('first') },
    ];

    for (const act of topActs) {
      const btn = el('button', `fvn-act-btn${act.isXmasHero ? ' is-xmas-hero' : ''}`);
      btn.type = 'button';
      btn.dataset.tab = act.id;
      if (act.testId) btn.dataset.testid = act.testId;
      btn.title = act.title;
      btn.setAttribute('aria-label', act.title);
      btn.append(Object.assign(document.createElement('img'), { src: act.icon, alt: '', className: 'fvn-act-icon' }));
      if (act.word) btn.append(Object.assign(document.createElement('img'), { src: act.word, alt: '', className: `fvn-act-word${act.tall ? ' is-tall' : ''}` }));
      else if (act.label) btn.append(el('span', 'fvn-act-label', act.label));
      if (VALID_EVENT_TABS.has(act.id)) {
        const pip = Object.assign(document.createElement('img'), { src: `${H}/public_tip.png`, alt: '', className: 'fvn-act-pip' });
        pip.hidden = !isTabDue(act.id);
        btn.append(pip);
      }
      btn.onclick = act.onClick;
      strip.append(btn);
    }
    strip.append(dailyTrayEl);
    strip.hidden = document.querySelector('.m8-shell')?.dataset?.screen !== 'lobby';
    target.append(strip);
    if (!lobbyChromeNodes.includes(strip)) lobbyChromeNodes.push(strip);

    document.addEventListener('pointerdown', (e) => {
      if (dailyTrayEl && !dailyTrayEl.hidden && !strip.contains(e.target)) closeDailyTray();
    });
  }

  if (stage && !stage.querySelector('.fvn-side-col.is-left')) {
    const makeSideBtn = ({ id, title, icon, word, overlayWord, testId, onClick }) => {
      const b = el('button', 'fvn-side-btn');
      b.type = 'button';
      if (id) b.dataset.sideId = id;
      b.title = title;
      b.setAttribute('aria-label', title);
      if (testId) b.dataset.testid = testId;
      b.append(
        Object.assign(document.createElement('img'), { src: icon, alt: '', className: 'fvn-side-ic' }),
        Object.assign(document.createElement('img'), { src: word, alt: '', className: `fvn-side-word${overlayWord ? ' is-overlay' : ''}` })
      );
      b.onclick = onClick;
      return b;
    };

    // Left column (Images 7, 8, 9, 10)
    const leftCol = el('div', 'fvn-side-col is-left');
    leftCol.append(
      makeSideBtn({ id: 'quest',     title: 'Nhiệm vụ',           icon: `${H}/col_quest.png`,      word: `${H}/main_word_quest_t.png`,     onClick: () => window.fvnOpenEvents('quest') }),
      makeSideBtn({ id: 'vip',       title: 'VIP',                icon: `${H}/main_vip.png`,       word: `${H}/main_word_vip.png`,         onClick: () => window.fvnOpenEvents('vip') }),
      makeSideBtn({ id: 'daily_act', title: 'Độ Hoạt Động Ngày',  icon: `${H}/main_livepoint.png`, word: `${H}/main_word_livepoint_t.png`, onClick: () => window.fvnOpenEvents('daily_act') }),
      makeSideBtn({ id: 'wheel',     title: 'Vòng Quay Bí Ẩn',    icon: `${H}/gambling_0.png`,     word: `${H}/word_gambling_t.png`,       onClick: () => window.fvnOpenEvents('wheel') })
    );

    // Right column (Images 4, 5, 6)
    const rightCol = el('div', 'fvn-side-col is-right');
    rightCol.append(
      makeSideBtn({ id: 'exchange', title: 'Đổi & Nhập Gift Code', icon: `${H}/main_changemoney.png`, word: `${H}/main_word_changemoney_t.png`, onClick: () => { store.exchangeTab = 'giftcode'; window.fvnOpenEvents('exchange'); } }),
      makeSideBtn({ id: 'prize',    title: 'Vui Đổi Thưởng',       icon: `${H}/main_actaward.png`,    word: `${H}/main_word_actaward_t.png`,    onClick: () => window.fvnOpenEvents('prize') }),
      makeSideBtn({ id: 'training', title: 'Sổ Tay Huấn Luyện',    icon: `${H}/training.png`,         word: `${H}/word_training_t.png`, overlayWord: true, onClick: () => window.fvnOpenEvents('training') })
    );

    // Bottom-left Godot Warning Banner + Real-Time Multi-Player Chat Panel
    const chatWrap = el('div', 'fvn-lobby-chat');
    chatWrap.append(Object.assign(document.createElement('img'), { src: `${H}/chat_image_warning.png`, alt: '', className: 'fvn-chat-warn' }));
    const chatBox = el('div', 'fvn-chat-box');
    const chatTabs = el('div', 'fvn-chat-tabs');
    const CHAT_TABS = [
      { id: 'all',     label: 'Tổng',       send: 'world',   btnLabel: 'Thế Giới' },
      { id: 'room',    label: 'Room',       send: 'room',    btnLabel: 'Room',  empty: 'Vào một phòng để chat với mọi người trong phòng.' },
      { id: 'team',    label: 'Team',       send: 'team',    btnLabel: 'Team',  empty: 'Vào một phòng để chat với đội của bạn.' },
      { id: 'guild',   label: 'Guild',      send: 'guild',   btnLabel: 'Guild', empty: 'Chưa có tin nhắn trong Guild.' },
      { id: 'whisper', label: 'Chat riêng', send: 'whisper', btnLabel: 'Mật' },
    ];
    const CH_META = {
      system:  { tag: 'Hệ thống', cls: 'is-sys' },
      world:   { tag: 'Thế Giới', cls: 'is-world' },
      room:    { tag: 'Phòng',    cls: 'is-room' },
      team:    { tag: 'Đội',      cls: 'is-team' },
      guild:   { tag: 'Guild',    cls: 'is-guild' },
      whisper: { tag: 'Mật',      cls: 'is-whisper' },
    };
    const QUICK_PHRASES = [
      'Xin chào mọi người! 👋',
      'Ai đi Phó Bản cùng không?',
      'Ai vào Đấu Trường PK 1v1 nào! 🔥',
      'Đánh hay quá, GGWP! 🏆',
      'Cảm ơn nhiều nhé! ❤️',
    ];
    const EMOTES = ['😀', '😂', '😎', '🔥', '❤️', '👍', '🎉', '💀', '❄️', '🧧', '🏆', '💥', '⚡', '🛡️', '🎯', '👋'];

    let viewTab = 'all';
    let sendChannel = 'world';
    let whisperTarget = null; // { username, name }
    let chatSelf = null;
    let chatLastId = -1; // -1 = fresh join (start blank, only receive messages sent after arrival)
    let chatMessages = [];
    const chatSeenIds = new Set();
    let chatOnline = [];
    let chatDirectory = [];
    let chatPollBusy = false;
    let unreadWhisper = false;
    let activeChatPop = null;
    let friendUsers = new Set();

    let friendUsersLoaded = false;
    const loadFriendSet = async (force = false) => {
      if (friendUsersLoaded && !force) return;
      const scr = document.querySelector('.m8-shell')?.dataset?.screen || '';
      if (!scr || scr === 'boot' || scr === 'login') return;
      try {
        const res = await fetch('/api/player/friends', { cache: 'no-store' });
        if (!res.ok) return;
        const d = await res.json();
        if (d?.success && Array.isArray(d.friends)) {
          friendUsers = new Set(d.friends.map(f => String(f.username || '').toLowerCase()));
          friendUsersLoaded = true;
        }
      } catch {}
    };

    const playerMenu = el('div', 'fvn-player-menu');
    playerMenu.hidden = true;
    playerMenu.setAttribute('role', 'menu');
    document.body.append(playerMenu);

    const closePlayerMenu = () => {
      playerMenu.hidden = true;
      playerMenu.replaceChildren();
    };

    const toggleFriendAction = async (targetUser, targetName, onDone) => {
      const key = String(targetUser || '').toLowerCase();
      const already = friendUsers.has(key);
      const url = already ? '/api/player/friend/remove' : '/api/player/friend/add';
      try {
        const res = await fetch(url, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ target: targetUser || targetName }),
        });
        const d = await res.json().catch(() => ({}));
        if (!res.ok || !d.success) {
          showToast(d.message || 'Không thể cập nhật danh sách bạn bè.');
          return;
        }
        if (d.isFriend) friendUsers.add(key);
        else friendUsers.delete(key);
        showToast(d.message || (d.isFriend ? `Đã kết bạn với ${targetName}!` : `Đã hủy kết bạn với ${targetName}.`));
        onDone?.(!!d.isFriend);
      } catch {
        showToast('Mất kết nối máy chủ.');
      }
    };

    const openPlayerInfoModal = async (targetUser, targetName) => {
      closeDailyTray();
      closePlayerMenu();
      const renderCard = (profile, loadingText = '') => {
        panelViewport.replaceChildren();
        const card = el('div', 'fvn-panel-stage fvn-player-info-card');
        const w = 430, h = 352;
        card.style.width = `${w}px`;
        card.style.height = `${h}px`;
        const scale = Math.min(1, (window.innerWidth - 40) / w, (window.innerHeight - 40) / h);
        card.style.transform = scale < 0.999 ? `scale(${scale})` : 'none';
        panelViewport.style.width = `${Math.round(w * scale)}px`;
        panelViewport.style.height = `${Math.round(h * scale)}px`;

        const head = el('div', 'fvn-pi-head');
        const titleWrap = el('div', 'fvn-pi-title-wrap');
        const displayName = profile?.name || targetName || targetUser || 'Người chơi';
        const dot = el('span', `fvn-pl-dot${profile?.online ? ' is-on' : ''}`);
        const nameEl = el('h3', 'fvn-pi-name', displayName);
        titleWrap.append(dot, nameEl);
        if (profile && profile.vipLevel > 0) {
          titleWrap.append(el('span', 'fvn-pi-vip', `VIP${profile.vipLevel}`));
        }
        const xBtn = el('button', 'fvn-pi-close', '✕');
        xBtn.type = 'button';
        xBtn.setAttribute('aria-label', 'Đóng');
        xBtn.onclick = closeModal;
        head.append(titleWrap, xBtn);
        card.append(head);

        if (loadingText) {
          card.append(el('div', 'fvn-pi-loading', loadingText));
        } else if (profile) {
          const statusRow = el('div', 'fvn-pi-sub', `${profile.online ? 'Đang trực tuyến' : 'Ngoại tuyến'} · ID: #${profile.profileId}`);
          const grid = el('div', 'fvn-pi-grid');
          const stats = [
            ['Cấp độ', `Lv.${profile.level}`],
            ['Cấp VIP', profile.vipLevel > 0 ? `VIP ${profile.vipLevel} (${Number(profile.vipPoints || 0).toLocaleString('vi-VN')} ĐTQ)` : 'Chưa kích hoạt'],
            ['Xếp hạng ELO', `${Number(profile.elo || 1000).toLocaleString('vi-VN')} điểm`],
            ['Tank sở hữu', `${profile.tankCount || 0} tank`],
            ['Bang hội', profile.guildName || 'Chưa vào Bang hội'],
            ['Uy tín', `${profile.credit ?? 100} / 100`],
          ];
          for (const [k, v] of stats) {
            const cell = el('div', 'fvn-pi-stat');
            cell.append(el('span', 'fvn-pi-stat-k', k), el('strong', 'fvn-pi-stat-v', v));
            grid.append(cell);
          }
          const foot = el('div', 'fvn-pi-actions');
          if (!profile.isSelf) {
            const isFr = !!profile.isFriend || friendUsers.has(String(profile.username || '').toLowerCase());
            const frBtn = el('button', `fvn-pi-btn${isFr ? ' is-friend' : ' is-primary'}`, isFr ? '✓ Hủy kết bạn' : '➕ Kết bạn');
            frBtn.type = 'button';
            frBtn.onclick = () => toggleFriendAction(profile.username, profile.name, (nowFriend) => {
              profile.isFriend = nowFriend;
              renderCard(profile);
            });
            const chatBtn = el('button', 'fvn-pi-btn is-chat', '💬 Chat riêng');
            chatBtn.type = 'button';
            chatBtn.onclick = () => {
              closeModal();
              startWhisperTo(profile.username, profile.name);
            };
            foot.append(frBtn, chatBtn);
          }
          const okBtn = el('button', 'fvn-pi-btn is-close', 'Đóng');
          okBtn.type = 'button';
          okBtn.onclick = closeModal;
          foot.append(okBtn);
          card.append(statusRow, grid, foot);
        }

        panelViewport.append(card);
        overlay.hidden = false;
      };

      renderCard(null, 'Đang tải thông tin người chơi…');
      try {
        const res = await fetch(`/api/player/profile?user=${encodeURIComponent(targetUser || targetName)}`, { cache: 'no-store' });
        const d = await res.json().catch(() => ({}));
        if (!res.ok || !d.success || !d.profile) {
          renderCard(null, d.message || 'Không tìm thấy thông tin người chơi.');
          return;
        }
        const key = String(d.profile.username || '').toLowerCase();
        if (d.profile.isFriend) friendUsers.add(key);
        else friendUsers.delete(key);
        renderCard(d.profile);
      } catch {
        renderCard(null, 'Mất kết nối máy chủ khi tải hồ sơ.');
      }
    };

    const openPlayerMenu = (anchorEl, targetUser, targetName, isSelf = false, onWhisper = null) => {
      if (!anchorEl) return;
      closeChatPop();
      const key = String(targetUser || '').toLowerCase();
      const isOnline = isSelf || chatOnline.some(p => String(p.username || '').toLowerCase() === key);
      const isFr = friendUsers.has(key);

      playerMenu.replaceChildren();
      const head = el('div', 'fvn-pm-head');
      head.append(
        el('span', `fvn-pl-dot${isOnline ? ' is-on' : ''}`),
        el('span', 'fvn-pm-name', targetName || targetUser || 'Người chơi')
      );
      playerMenu.append(head);

      const addItem = (icon, label, cls, onClick) => {
        const b = el('button', `fvn-pm-item ${cls || ''}`);
        b.type = 'button';
        b.setAttribute('role', 'menuitem');
        b.append(el('span', 'fvn-pm-ic', icon), el('span', null, label));
        b.onclick = (ev) => {
          ev.stopPropagation();
          closePlayerMenu();
          onClick();
        };
        playerMenu.append(b);
      };

      if (!isSelf && targetUser) {
        addItem(isFr ? '✓' : '➕', isFr ? 'Hủy kết bạn' : 'Kết bạn', isFr ? 'is-friend' : '', () => {
          toggleFriendAction(targetUser, targetName);
        });
        addItem('💬', 'Chat riêng', 'is-chat', () => {
          if (typeof onWhisper === 'function') onWhisper(targetUser, targetName);
          else startWhisperTo(targetUser, targetName);
        });
      }
      addItem('👤', 'Xem thông tin', 'is-info', () => {
        if (typeof window.fvnOpenPlayerProfile === 'function') {
          window.fvnOpenPlayerProfile(targetUser || targetName);
        } else {
          openPlayerInfoModal(targetUser, targetName);
        }
      });

      playerMenu.hidden = false;
      const rect = anchorEl.getBoundingClientRect();
      const mw = playerMenu.offsetWidth || 176;
      const mh = playerMenu.offsetHeight || 136;
      let left = rect.left;
      let top = rect.top - mh - 6;
      if (top < 10) top = rect.bottom + 6;
      if (left + mw > window.innerWidth - 10) left = window.innerWidth - mw - 10;
      if (left < 10) left = 10;
      playerMenu.style.left = `${Math.round(left)}px`;
      playerMenu.style.top = `${Math.round(top)}px`;
    };

    const chatLog = el('div', 'fvn-chat-log');
    const sysWelcome = el('p', 'sys', lobbyEventsConfig?.chatWelcome || '[Hệ thống] Chào mừng đến với sảnh đảo Bang Bang 43!');
    chatLog.append(sysWelcome);

    const chLbl = el('button', 'fvn-chat-channel-lbl', 'Thế Giới');
    chLbl.type = 'button';
    chLbl.title = 'Chọn kênh chat';

    const whisperPill = el('div', 'fvn-chat-whisper-pill');
    whisperPill.hidden = true;
    const whisperText = el('span', 'fvn-whisper-target-name');
    const whisperPickBtn = el('button', 'fvn-whisper-pick', 'Chọn người');
    whisperPickBtn.type = 'button';
    const whisperClearBtn = el('button', 'fvn-whisper-x', '✕');
    whisperClearBtn.type = 'button';
    whisperClearBtn.title = 'Thoát chat riêng';
    whisperPill.append(whisperText, whisperPickBtn, whisperClearBtn);

    const chatPopup = el('div', 'fvn-chat-pop');
    chatPopup.hidden = true;

    const closeChatPop = () => {
      activeChatPop = null;
      chatPopup.hidden = true;
      chatPopup.replaceChildren();
    };

    const fmtChatTime = (ms) => {
      const d = new Date(ms || Date.now());
      return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
    };

    const updateChannelUI = () => {
      const meta = CHAT_TABS.find(t => t.send === sendChannel) || CHAT_TABS[0];
      chLbl.textContent = sendChannel === 'whisper' && whisperTarget ? `Mật: ${whisperTarget.name.slice(0, 7)}` : meta.btnLabel;
      if (sendChannel === 'whisper') {
        whisperPill.hidden = false;
        whisperText.textContent = whisperTarget
          ? `Gửi riêng tới: ${whisperTarget.name}`
          : 'Chưa chọn người nhận (bấm tên hoặc Chọn người)';
        whisperClearBtn.hidden = !whisperTarget;
      } else {
        whisperPill.hidden = true;
      }
      chatField.placeholder = sendChannel === 'whisper'
        ? (whisperTarget ? `Nhắn riêng cho ${whisperTarget.name}…` : 'Gõ /w <tên> <tin nhắn> hoặc chọn người…')
        : 'Nhập tin nhắn… (gõ /w <tên> để chat riêng)';
    };

    const startWhisperTo = (username, name) => {
      if (!username) return;
      if (chatSelf && chatSelf.username === username) {
        showToast('Không thể nhắn tin riêng cho chính mình.');
        return;
      }
      whisperTarget = { username, name: name || username };
      sendChannel = 'whisper';
      viewTab = 'whisper';
      unreadWhisper = false;
      syncTabButtons();
      updateChannelUI();
      renderChatMessages(true);
      closeChatPop();
      chatField.focus();
    };

    const appendNotice = (text) => {
      const p = el('p', 'fvn-chat-row is-err', `[Thông báo] ${text}`);
      chatLog.append(p);
      chatLog.scrollTop = chatLog.scrollHeight;
    };

    const buildMsgRow = (m) => {
      const p = el('p', `fvn-chat-row ${CH_META[m.channel]?.cls || 'is-world'}`);
      const tm = el('span', 'fvn-chat-ts', fmtChatTime(m.createdMs));
      const isMe = !!(chatSelf && m.senderUser === chatSelf.username);
      if (m.channel === 'whisper') {
        const peerUser = isMe ? (m.targetUser || '') : (m.senderUser || '');
        const peerName = isMe ? (m.targetName || m.targetUser || '') : (m.senderName || m.senderUser || '');
        const prefix = el('span', 'fvn-chat-tag', isMe ? '[Mật → ' : '[Mật ← ');
        const peerBtn = el('button', `fvn-chat-sender${isMe ? ' is-me' : ''}`, peerName);
        peerBtn.type = 'button';
        peerBtn.title = `Nhấn vào ${peerName} để mở tùy chọn`;
        if (peerUser) peerBtn.onclick = (ev) => { ev.stopPropagation(); openPlayerMenu(peerBtn, peerUser, peerName, false); };
        const suffix = el('span', 'fvn-chat-tag', ']');
        p.append(tm, ' ', prefix, peerBtn, suffix, ': ', el('span', 'fvn-chat-body', m.body));
        return p;
      }
      const tag = el('span', 'fvn-chat-tag', `[${CH_META[m.channel]?.tag || m.channel}]`);
      p.append(tm, ' ', tag, ' ');
      if (m.channel !== 'system') {
        const senderLabel = m.senderName || m.senderUser;
        const senderBtn = el('button', `fvn-chat-sender${isMe ? ' is-me' : ''}`, senderLabel);
        senderBtn.type = 'button';
        senderBtn.title = `Nhấn vào ${senderLabel} để mở tùy chọn`;
        senderBtn.onclick = (ev) => {
          ev.stopPropagation();
          openPlayerMenu(senderBtn, m.senderUser, senderLabel, isMe);
        };
        p.append(senderBtn, ': ');
      }
      p.append(el('span', 'fvn-chat-body', m.body));
      return p;
    };

    const isVisibleInTab = (m) => {
      // Room and team messages belong to one room: only in their own tabs, never in the server-wide one.
      if (viewTab === 'all') return m.channel !== 'room' && m.channel !== 'team';
      return m.channel === viewTab;
    };

    const renderChatMessages = (forceBottom = false) => {
      const nearBottom = forceBottom || (chatLog.scrollHeight - chatLog.scrollTop - chatLog.clientHeight < 36);
      const frag = document.createDocumentFragment();
      frag.append(sysWelcome);
      for (const m of chatMessages) {
        if (isVisibleInTab(m)) frag.append(buildMsgRow(m));
      }
      const hint = CHAT_TABS.find(t => t.id === viewTab)?.empty;
      if (hint && frag.childElementCount === 1) frag.append(el('p', 'fvn-chat-row is-hint', hint));
      chatLog.replaceChildren(frag);
      if (nearBottom) chatLog.scrollTop = chatLog.scrollHeight;
    };

    const tabButtons = [];
    const syncTabButtons = () => {
      for (const { btn, def } of tabButtons) {
        btn.classList.toggle('active', def.id === viewTab);
        btn.classList.toggle('has-unread', def.id === 'whisper' && unreadWhisper);
      }
    };

    CHAT_TABS.forEach((def, idx) => {
      const tb = el('button', `fvn-chat-tab${idx === 0 ? ' active' : ''}`, def.label);
      tb.type = 'button';
      tb.dataset.chatTab = def.id;
      tb.onclick = () => {
        viewTab = def.id;
        sendChannel = def.send;
        if (def.id === 'whisper') unreadWhisper = false;
        syncTabButtons();
        updateChannelUI();
        renderChatMessages(true);
      };
      tabButtons.push({ btn: tb, def });
      chatTabs.append(tb);
    });

    const openChannelPop = () => {
      if (activeChatPop === 'channel') return closeChatPop();
      activeChatPop = 'channel';
      chatPopup.className = 'fvn-chat-pop is-channels';
      const head = el('div', 'fvn-chat-pop-head', 'Chọn kênh gửi tin');
      const list = el('div', 'fvn-chat-pop-list');
      for (const def of CHAT_TABS) {
        const b = el('button', `fvn-chat-pop-item${sendChannel === def.send ? ' is-on' : ''}`, def.btnLabel);
        b.type = 'button';
        b.onclick = () => {
          sendChannel = def.send;
          if (def.id !== 'all') viewTab = def.id;
          if (def.id === 'whisper') unreadWhisper = false;
          syncTabButtons();
          updateChannelUI();
          renderChatMessages(true);
          closeChatPop();
          if (def.send === 'whisper' && !whisperTarget) openOnlinePop();
          else chatField.focus();
        };
        list.append(b);
      }
      chatPopup.replaceChildren(head, list);
      chatPopup.hidden = false;
    };

    const openOnlinePop = async () => {
      if (activeChatPop === 'online') return closeChatPop();
      activeChatPop = 'online';
      chatPopup.className = 'fvn-chat-pop is-online';
      const renderList = () => {
        const head = el('div', 'fvn-chat-pop-head', `Người chơi (Online: ${chatOnline.length})`);
        const list = el('div', 'fvn-chat-pop-list');
        const source = chatDirectory.length ? chatDirectory : chatOnline;
        if (!source.length) {
          list.append(el('div', 'fvn-chat-pop-empty', 'Chưa có người chơi khác.'));
        } else {
          for (const pl of source) {
            const isSelf = chatSelf && pl.username === chatSelf.username;
            const row = el('button', `fvn-chat-pop-item fvn-chat-pl${isSelf ? ' is-self' : ''}`);
            row.type = 'button';
            const dot = el('span', `fvn-pl-dot${pl.online ? ' is-on' : ''}`);
            const nm = el('span', 'fvn-pl-name', `${pl.name}${isSelf ? ' (Bạn)' : ''}`);
            const lv = el('span', 'fvn-pl-lv', `LV.${pl.level || 1}`);
            row.append(dot, nm, lv);
            if (isSelf) {
              row.disabled = true;
            } else {
              row.title = `Nhắn riêng cho ${pl.name}`;
              row.onclick = () => startWhisperTo(pl.username, pl.name);
            }
            list.append(row);
          }
        }
        chatPopup.replaceChildren(head, list);
        chatPopup.hidden = false;
      };
      renderList();
      try {
        const res = await fetch('/api/chat/online', { cache: 'no-store' });
        if (res.ok) {
          const data = await res.json();
          if (data?.success) {
            chatSelf = data.self || chatSelf;
            chatOnline = data.online || [];
            chatDirectory = data.players || chatOnline;
            if (activeChatPop === 'online') renderList();
          }
        }
      } catch {}
    };

    const openPhrasePop = () => {
      if (activeChatPop === 'phrases') return closeChatPop();
      activeChatPop = 'phrases';
      chatPopup.className = 'fvn-chat-pop is-phrases';
      const head = el('div', 'fvn-chat-pop-head', 'Câu chat nhanh');
      const list = el('div', 'fvn-chat-pop-list');
      for (const phrase of QUICK_PHRASES) {
        const b = el('button', 'fvn-chat-pop-item', phrase);
        b.type = 'button';
        b.onclick = () => {
          closeChatPop();
          sendChatText(phrase);
        };
        list.append(b);
      }
      chatPopup.replaceChildren(head, list);
      chatPopup.hidden = false;
    };

    const openEmotePop = () => {
      if (activeChatPop === 'emotes') return closeChatPop();
      activeChatPop = 'emotes';
      chatPopup.className = 'fvn-chat-pop is-emotes';
      const head = el('div', 'fvn-chat-pop-head', 'Biểu cảm');
      const grid = el('div', 'fvn-chat-emote-grid');
      for (const em of EMOTES) {
        const b = el('button', 'fvn-chat-emote-btn', em);
        b.type = 'button';
        b.onclick = () => {
          chatField.value = `${chatField.value}${em}`.slice(0, 200);
          closeChatPop();
          chatField.focus();
        };
        grid.append(b);
      }
      chatPopup.replaceChildren(head, grid);
      chatPopup.hidden = false;
    };

    chLbl.onclick = openChannelPop;
    whisperPickBtn.onclick = openOnlinePop;
    whisperClearBtn.onclick = () => {
      whisperTarget = null;
      sendChannel = 'world';
      viewTab = 'all';
      syncTabButtons();
      updateChannelUI();
      renderChatMessages(true);
    };

    const tools = el('div', 'fvn-chat-tools');
    const toolDefs = [
      ['chat_chat_upend',   'Lên đầu',      () => { chatLog.scrollTop = 0; }],
      ['chat_chat_clear',   'Xóa khung chat', () => { chatMessages = []; renderChatMessages(true); }],
      ['chat_chat_up',      'Cuộn lên',     () => { chatLog.scrollTop = Math.max(0, chatLog.scrollTop - 52); }],
      ['chat_chat_down',    'Cuộn xuống',   () => { chatLog.scrollTop += 52; }],
      ['chat_chat_downend', 'Xuống cuối',   () => { chatLog.scrollTop = chatLog.scrollHeight; }],
    ];
    for (const [ic, tip, fn] of toolDefs) {
      const tb = el('button', 'fvn-chat-tool-btn');
      tb.type = 'button';
      tb.title = tip;
      tb.append(Object.assign(document.createElement('img'), { src: `${I}/${ic}.png`, alt: tip }));
      tb.onclick = fn;
      tools.append(tb);
    }
    chatBox.append(chatTabs, tools, chatLog);

    const inputBar = el('form', 'fvn-chat-input-bar');
    const bgL = el('div', 'fvn-chat-bg-l');
    bgL.onclick = openChannelPop;
    bgL.style.cursor = 'pointer';
    inputBar.append(bgL, el('div', 'fvn-chat-bg-m'), el('div', 'fvn-chat-bg-r'), chLbl);
    const chatField = Object.assign(document.createElement('input'), {
      type: 'text',
      className: 'fvn-chat-field',
      placeholder: 'Nhập tin nhắn… (gõ /w <tên> để chat riêng)',
      maxLength: 200,
    });
    const sendBtn = Object.assign(document.createElement('button'), { type: 'submit', className: 'fvn-chat-send', title: 'Gửi tin nhắn' });
    const chatIcons = el('div', 'fvn-chat-icons');
    const mkChatIcon = (src, title, fn) => {
      const b = el('button', 'fvn-chat-ic-btn');
      b.type = 'button';
      b.title = title;
      b.append(Object.assign(document.createElement('img'), { src, alt: title }));
      b.onclick = fn;
      return b;
    };
    const onlineBtn = mkChatIcon(`${I}/chat_chat_friend.png`, 'Người chơi Online / Chat riêng', openOnlinePop);
    const onlineCountBadge = el('span', 'fvn-chat-online-cnt', '');
    onlineCountBadge.hidden = true;
    onlineBtn.append(onlineCountBadge);
    chatIcons.append(
      onlineBtn,
      mkChatIcon(`${I}/chat_chat_word.png`, 'Câu chat nhanh', openPhrasePop),
      mkChatIcon(`${H}/emote.png`, 'Biểu cảm', openEmotePop)
    );
    inputBar.append(chatField, sendBtn, chatIcons);

    const pingChatTabs = () => {
      const stamp = String(Date.now());
      try {
        const bc = new BroadcastChannel('bb43_chat_sync');
        bc.postMessage({ ts: stamp });
        bc.close();
      } catch {}
      try { localStorage.setItem('bb43_chat_ping', stamp); } catch {}
    };

    const chatBusListeners = new Set();
    const notifyChatBus = () => {
      const snap = {
        self: chatSelf,
        messages: chatMessages,
        online: chatOnline,
        directory: chatDirectory,
        lastId: chatLastId,
      };
      for (const fn of Array.from(chatBusListeners)) {
        try { fn(snap); } catch {}
      }
    };

    const applyChatPayload = (data, replaceAll = false) => {
      if (!data?.success) return;
      const prevUser = chatSelf?.username || '';
      chatSelf = data.self || chatSelf;
      if (prevUser && chatSelf?.username && prevUser !== chatSelf.username) {
        chatLastId = -1;
        chatMessages = [];
        chatSeenIds.clear();
        whisperTarget = null;
        unreadWhisper = false;
        replaceAll = true;
      }
      if (Array.isArray(data.online)) chatOnline = data.online;
      if (data.players) chatDirectory = data.players;
      if (chatOnline.length > 0) {
        onlineCountBadge.textContent = String(chatOnline.length);
        onlineCountBadge.hidden = false;
      } else {
        onlineCountBadge.hidden = true;
      }
      const incoming = data.messages || [];
      if (replaceAll) {
        chatMessages = [];
        chatSeenIds.clear();
        for (const m of incoming) {
          chatMessages.push(m);
          chatSeenIds.add(m.id);
        }
        if (chatMessages.length > 100) {
          chatMessages = chatMessages.slice(-100);
          chatSeenIds.clear();
          for (const m of chatMessages) chatSeenIds.add(m.id);
        }
        chatLastId = Math.max(0, Number(data.lastId || 0));
        renderChatMessages(true);
      } else if (incoming.length) {
        let added = 0;
        let gotWhisper = false;
        for (const m of incoming) {
          if (!chatSeenIds.has(m.id)) {
            chatMessages.push(m);
            chatSeenIds.add(m.id);
            added++;
            if (m.channel === 'whisper' && chatSelf && m.senderUser !== chatSelf.username && viewTab !== 'whisper') {
              gotWhisper = true;
            }
          }
        }
        if (chatMessages.length > 100) {
          chatMessages = chatMessages.slice(-100);
          chatSeenIds.clear();
          for (const m of chatMessages) chatSeenIds.add(m.id);
        }
        chatLastId = Math.max(chatLastId, Number(data.lastId || 0));
        if (gotWhisper) {
          unreadWhisper = true;
          syncTabButtons();
        }
        if (added) renderChatMessages(false);
      } else if (data.lastId != null) {
        chatLastId = Math.max(chatLastId, Number(data.lastId || 0));
      }
      notifyChatBus();
    };

    const canStreamChat = () => {
      if (document.visibilityState === 'hidden') return false;
      if (document.body.dataset.m8Battle === 'true') return true;
      const scr = document.querySelector('.m8-shell')?.dataset?.screen || '';
      return Boolean(scr) && scr !== 'boot' && scr !== 'login';
    };

    const pollLobbyChat = async (forceFull = false) => {
      if (!canStreamChat() || chatPollBusy) return;
      chatPollBusy = true;
      try {
        const since = (forceFull || chatLastId < 0) ? 'latest' : String(chatLastId);
        const res = await fetch(`/api/chat/messages?since=${since}`, { cache: 'no-store' });
        if (!res.ok) return;
        const data = await res.json();
        applyChatPayload(data, forceFull || chatLastId < 0);
        if (data.announcement) handleServerAnnouncement(data.announcement, { isInit: false });
      } catch {}
      finally { chatPollBusy = false; }
    };

    let chatStream = null;
    // ── Server-Wide Notification Banner (Pastel Megaphone Pill + Chime Sound) ──
    let lastAnnId = 0;
    let annEl = null;
    let annHideTimer = null;
    const MEGAPHONE_SVG = `<svg class="bb-srv-notify-icon" viewBox="0 0 84 74" aria-hidden="true">
      <g stroke="#373c64" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round">
        <!-- Puffy white sound clouds -->
        <path d="M58 14c3-5 11-5 13 0 5 1 6 8 2 11 1 5-6 8-10 5-5 1-8-4-6-8-3-3-2-7 1-8z" fill="#eef6ff" stroke="#536694" stroke-width="2"/>
        <path d="M59 49c2-3 8-3 9 1 3 1 4 6 1 8 0 3-4 5-7 3-3 1-5-3-4-5-2-2-1-6 1-7z" fill="#eef6ff" stroke="#536694" stroke-width="2"/>
        <!-- Megaphone handle -->
        <path d="M22 43l6 15c1.2 3 5.4 3.4 7.2 1.2l2.6-3.2c1.2-1.5 1-3.8-.3-5.2L32 41z" fill="#ffb085"/>
        <path d="M26 44l4.5 11" stroke="#ffe1cc" stroke-width="2"/>
        <!-- Megaphone rear cap -->
        <ellipse cx="14" cy="39" rx="5.5" ry="9" transform="rotate(-18 14 39)" fill="#ff9e72"/>
        <!-- Megaphone main cone -->
        <path d="M14 30l30-16c4-2 9 3 12 12s3 17-1 19l-33 4c-4.5.5-8.5-3.5-9.5-9.5S11 31.6 14 30z" fill="url(#bbMegaCone)"/>
        <!-- Glossy highlight on cone -->
        <path d="M21 31l21-10.5" stroke="#ffffff" stroke-width="3.2" opacity="0.85"/>
        <!-- Cone mouth -->
        <ellipse cx="47" cy="29.5" rx="7.5" ry="17" transform="rotate(-18 47 29.5)" fill="#c9d6ff"/>
        <ellipse cx="48.5" cy="29" rx="4" ry="10.5" transform="rotate(-18 48.5 29)" fill="#94a9e8" stroke="none"/>
        <!-- Orange collar band -->
        <path d="M22 26.5c3.5 3.5 5.8 11.5 4.8 18.2l-5.2.8c1-6.5-1.2-13.8-4.4-17.2z" fill="#ffb085"/>
      </g>
      <defs>
        <linearGradient id="bbMegaCone" x1="14" y1="16" x2="52" y2="48" gradientUnits="userSpaceOnUse">
          <stop offset="0%" stop-color="#f7fbff"/>
          <stop offset="55%" stop-color="#c6e4ff"/>
          <stop offset="100%" stop-color="#9cb8f5"/>
        </linearGradient>
      </defs>
    </svg>`;

    const playServerNotifySound = () => {
      const AudioCtx = window.AudioContext || window.webkitAudioContext;
      if (!AudioCtx) return;
      try {
        const ctx = playServerNotifySound._ctx || (playServerNotifySound._ctx = new AudioCtx());
        if (ctx.state === 'suspended') ctx.resume().catch(() => {});
        const t0 = ctx.currentTime + 0.02;
        // Pleasant 3-note crystal announcement bell chime (G5 -> B5 -> D6)
        const notes = [
          [783.99, 0.00, 0.24, 0.14],
          [987.77, 0.11, 0.28, 0.14],
          [1174.66, 0.22, 0.55, 0.16],
        ];
        for (const [freq, off, dur, peak] of notes) {
          const osc = ctx.createOscillator();
          const over = ctx.createOscillator();
          const gain = ctx.createGain();
          osc.type = 'triangle';
          over.type = 'sine';
          osc.frequency.setValueAtTime(freq, t0 + off);
          over.frequency.setValueAtTime(freq * 2, t0 + off);
          gain.gain.setValueAtTime(0.0001, t0 + off);
          gain.gain.exponentialRampToValueAtTime(peak, t0 + off + 0.018);
          gain.gain.exponentialRampToValueAtTime(0.0001, t0 + off + dur);
          osc.connect(gain);
          over.connect(gain);
          gain.connect(ctx.destination);
          osc.start(t0 + off);
          over.start(t0 + off);
          osc.stop(t0 + off + dur + 0.03);
          over.stop(t0 + off + dur + 0.03);
        }
      } catch {}
    };

    const hideServerAnnouncement = () => {
      if (annHideTimer) { clearTimeout(annHideTimer); annHideTimer = null; }
      if (!annEl) return;
      annEl.classList.remove('is-open', 'is-visible');
      const target = annEl;
      setTimeout(() => {
        if (target && !target.classList.contains('is-open') && target.parentNode) {
          target.remove();
        }
      }, 450);
    };

    const handleServerAnnouncement = (ann, { isInit = false } = {}) => {
      if (!ann || !ann.text) {
        hideServerAnnouncement();
        return;
      }
      const id = Number(ann.id || 0);
      const isNew = id > 0 && id !== lastAnnId;
      if (id > 0) lastAnnId = id;

      // Ưu tiên thông báo Admin: tạm ẩn dòng quảng cáo Discord để không chồng lên nhau
      try { window.bbPromoTicker?.hide?.(); } catch {}

      if (!annEl || !annEl.isConnected) {
        annEl = document.createElement('div');
        annEl.className = 'bb-srv-notify bb-promo-ticker is-admin';
        annEl.setAttribute('role', 'status');
        annEl.setAttribute('aria-live', 'assertive');
        annEl.dataset.testid = 'server-notification-banner';
        annEl.innerHTML =
          `<div class="bb-promo-ticker-link">` +
            `<img class="bb-promo-ticker-bg" src="/login_override/promo_banner.webp?v=2" alt="" draggable="false" />` +
            `<span class="bb-promo-ticker-sheen" aria-hidden="true"></span>` +
            `<span class="bb-promo-sparkle sp-1" aria-hidden="true">✦</span>` +
            `<span class="bb-promo-sparkle sp-2" aria-hidden="true">✧</span>` +
            `<span class="bb-promo-sparkle sp-3" aria-hidden="true">✦</span>` +
            `<span class="bb-promo-sparkle sp-4" aria-hidden="true">✧</span>` +
            `<div class="bb-promo-viewport"><div class="bb-promo-track"></div></div>` +
          `</div>`;
        document.body.appendChild(annEl);
      }
      const text = String(ann.text).trim();
      const viewport = annEl.querySelector('.bb-promo-viewport');
      if (viewport) {
        const track = document.createElement('div');
        track.className = 'bb-promo-track';
        // Điều chỉnh tốc độ chữ chạy mượt theo độ dài câu thông báo (~8.5s - 15s / vòng)
        const loopSec = Math.max(8.5, Math.min(16, 7.2 + text.length * 0.055));
        track.style.setProperty('--bb-promo-loop-dur', `${loopSec.toFixed(2)}s`);
        const tag = document.createElement('span');
        tag.className = 'bb-promo-tag is-admin';
        tag.textContent = 'THÔNG BÁO ADMIN';
        const msgSpan = document.createElement('span');
        msgSpan.className = 'bb-promo-admin-msg';
        msgSpan.textContent = text;
        track.append(tag, msgSpan);
        viewport.replaceChildren(track);
      }
      requestAnimationFrame(() => annEl && annEl.classList.add('is-open', 'is-visible'));

      if (ann.sound !== false && (isNew || !isInit)) {
        playServerNotifySound();
      }

      if (annHideTimer) { clearTimeout(annHideTimer); annHideTimer = null; }
      const exp = Number(ann.expiresMs || 0);
      if (exp > 0) {
        const remain = Math.max(1500, exp - Date.now());
        annHideTimer = setTimeout(hideServerAnnouncement, remain);
      }
    };
    window.bbServerNotify = {
      show: (ann) => handleServerAnnouncement(ann, { isInit: false }),
      hide: hideServerAnnouncement,
      playSound: playServerNotifySound,
    };

    let chatReconnectTimer = null;
    const stopChatStream = () => {
      if (chatReconnectTimer) { clearTimeout(chatReconnectTimer); chatReconnectTimer = null; }
      if (chatStream) { try { chatStream.close(); } catch {} chatStream = null; }
    };
    const startChatStream = () => {
      if (chatStream || !canStreamChat() || typeof EventSource === 'undefined') return;
      try {
        const sinceParam = chatLastId < 0 ? 'latest' : String(chatLastId);
        const es = new EventSource(`/api/chat/stream?since=${sinceParam}`);
        chatStream = es;
        es.addEventListener('init', (ev) => {
          try {
            const payload = JSON.parse(ev.data);
            applyChatPayload(payload, chatLastId < 0);
            if (payload.announcement) handleServerAnnouncement(payload.announcement, { isInit: true });
          } catch {}
        });
        es.addEventListener('messages', (ev) => {
          try { applyChatPayload(JSON.parse(ev.data), false); } catch {}
        });
        es.addEventListener('announcement', (ev) => {
          try {
            const payload = JSON.parse(ev.data);
            handleServerAnnouncement(payload.active ? payload.announcement : null, { isInit: false });
          } catch {}
        });
        es.onerror = () => {
          stopChatStream();
          if (canStreamChat()) {
            chatReconnectTimer = setTimeout(() => {
              chatReconnectTimer = null;
              startChatStream();
            }, 8000);
          }
        };
      } catch {
        stopChatStream();
      }
    };
    const syncChatStream = () => {
      if (canStreamChat()) {
        startChatStream();
        loadFriendSet(false);
      } else {
        stopChatStream();
      }
    };

    const sendChatText = async (raw) => {
      const msg = String(raw || '').trim();
      if (!msg) return;
      if (sendChannel === 'whisper' && !whisperTarget && !/^\/(?:w|m|whisper|pm)\s+/i.test(msg)) {
        appendNotice('Vui lòng chọn người chơi để nhắn riêng hoặc gõ: /w <tên> <nội dung>');
        openOnlinePop();
        return;
      }
      sendBtn.disabled = true;
      try {
        const res = await fetch('/api/chat/send', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({
            channel: sendChannel,
            target: whisperTarget?.username || whisperTarget?.name || '',
            text: msg,
          }),
        });
        const data = await res.json().catch(() => ({}));
        if (!res.ok || !data.success) {
          appendNotice(data.message || 'Không thể gửi tin nhắn.');
          return;
        }
        const m = data.message;
        if (m) {
          if (!chatSeenIds.has(m.id)) { chatMessages.push(m); chatSeenIds.add(m.id); }
          if (chatMessages.length > 100) {
            chatMessages = chatMessages.slice(-100);
            chatSeenIds.clear();
            for (const x of chatMessages) chatSeenIds.add(x.id);
          }
          chatLastId = Math.max(chatLastId, Number(m.id || 0));
          if (m.channel === 'whisper' && m.targetUser) {
            whisperTarget = { username: m.targetUser, name: m.targetName || m.targetUser };
            sendChannel = 'whisper';
            updateChannelUI();
          }
          renderChatMessages(true);
          notifyChatBus();
          pingChatTabs();
        }
      } catch {
        appendNotice('Mất kết nối máy chủ chat.');
      } finally {
        sendBtn.disabled = false;
      }
    };

    const sendExternalChat = async ({ channel = 'world', text = '', target = '', roomId = 0 } = {}) => {
      const msg = String(text || '').trim();
      if (!msg) return { ok: false, error: 'Nội dung tin nhắn không được để trống.' };
      try {
        const res = await fetch('/api/chat/send', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ channel, target: String(target || ''), roomId: Number(roomId || 0), text: msg }),
        });
        const data = await res.json().catch(() => ({}));
        if (!res.ok || !data.success) {
          return { ok: false, error: data.message || 'Không thể gửi tin nhắn.' };
        }
        const m = data.message;
        if (m) {
          if (!chatSeenIds.has(m.id)) { chatMessages.push(m); chatSeenIds.add(m.id); }
          if (chatMessages.length > 100) {
            chatMessages = chatMessages.slice(-100);
            chatSeenIds.clear();
            for (const x of chatMessages) chatSeenIds.add(x.id);
          }
          chatLastId = Math.max(chatLastId, Number(m.id || 0));
          renderChatMessages(false);
          notifyChatBus();
          pingChatTabs();
        }
        return { ok: true, message: m };
      } catch {
        return { ok: false, error: 'Mất kết nối máy chủ chat.' };
      }
    };

    const clearRoomMessages = () => {
      const prevLen = chatMessages.length;
      if (!prevLen) return;
      chatMessages = chatMessages.filter(m => m.channel !== 'room' && m.channel !== 'team');
      if (chatMessages.length !== prevLen) {
        chatSeenIds.clear();
        for (const m of chatMessages) chatSeenIds.add(m.id);
        renderChatMessages(true);
        notifyChatBus();
      }
    };

    const resetChatSession = () => {
      stopChatStream();
      chatLastId = -1;
      chatMessages = [];
      chatSeenIds.clear();
      whisperTarget = null;
      unreadWhisper = false;
      updateChannelUI();
      syncTabButtons();
      renderChatMessages(true);
      notifyChatBus();
    };

    window.fvnChatBus = {
      getState: () => ({
        self: chatSelf,
        messages: chatMessages,
        online: chatOnline,
        directory: chatDirectory,
        lastId: chatLastId,
      }),
      subscribe: (fn) => {
        chatBusListeners.add(fn);
        syncChatStream();
        try { fn(window.fvnChatBus.getState()); } catch {}
        return () => chatBusListeners.delete(fn);
      },
      send: sendExternalChat,
      openPlayerMenu,
      clearRoomMessages,
      resetSession: resetChatSession,
      ensureStream: () => {
        syncChatStream();
      },
    };
    window.dispatchEvent(new CustomEvent('fvn-chat-bus-ready'));

    inputBar.onsubmit = (e) => {
      e.preventDefault();
      const msg = chatField.value.trim();
      if (!msg) return;
      chatField.value = '';
      closeChatPop();
      sendChatText(msg);
    };

    document.addEventListener('click', (e) => {
      if (activeChatPop && !chatWrap.contains(e.target)) closeChatPop();
      if (!playerMenu.hidden && !playerMenu.contains(e.target)) closePlayerMenu();
    });
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        if (activeChatPop) closeChatPop();
        if (!playerMenu.hidden) closePlayerMenu();
      }
    });

    try {
      const chatBc = new BroadcastChannel('bb43_chat_sync');
      chatBc.onmessage = () => { if (!chatStream) pollLobbyChat(false); };
    } catch {}
    window.addEventListener('storage', (e) => {
      if (e.key === 'bb43_chat_ping' && !chatStream) pollLobbyChat(false);
    });
    document.addEventListener('visibilitychange', syncChatStream);
    window.addEventListener('beforeunload', stopChatStream);
    window.fvnRefreshLobbyChat = () => syncChatStream();
    window.fvnRestartLobbyChat = () => {
      resetChatSession();
      syncChatStream();
    };
    setTimeout(() => { syncChatStream(); loadFriendSet(); }, 250);

    chatWrap.append(chatBox, whisperPill, chatPopup, inputBar);
    stage.append(leftCol, rightCol, chatWrap);
    lobbyChromeNodes.push(leftCol, rightCol, chatWrap);
    const isLobby = document.querySelector('[data-screen]')?.dataset?.screen === 'lobby';
    window.fvnSetLobbyChromeVisible(isLobby, false);
    updateChannelUI();
  }
  refreshBadges();
};

window.fvnSetLobbyChromeVisible = (visible, inert = false) => {
  if (!visible) closeDailyTray();
  for (const node of lobbyChromeNodes) {
    node.hidden = !visible;
    node.inert = !!inert;
  }
  window.fvnRefreshLobbyChat?.();
};

window.fvnSyncLobbyState = (state) => {
  const ch = state?.meta?.character;
  if (!ch) return;
  const acctId = String(ch.accountId || state?.accountId || ch.name || '');
  const accountChanged = Boolean(acctId && store.charAccountId && store.charAccountId !== acctId);
  if (acctId) store.charAccountId = acctId;
  store.charName = ch.name || ch.username || store.charName;
  store.charLevel = Math.max(1, Number(ch.level) || 1);
  if (ch.currency?.cash != null) store.vipCash = Number(ch.currency.cash) || 0;
  if (accountChanged) {
    store.vipLevel = 0;
    store.vipPoints = 0;
    store.vipClaimed = [];
    store.vipDaysLeft = 0;
    store.eventsLoaded = false;
    store.serverClaimedGrowth = new Set();
    store.serverClaimedNewbie = new Set();
    store.serverLoginDays = 1;
    loadVipStatus(false);
    loadEventsState(false, false);
    window.fvnRestartLobbyChat?.();
  } else {
    const wsPts = Number(ch.vipPoints) || 0;
    if (wsPts > (store.vipPoints || 0)) store.vipPoints = wsPts;
    const explicitLv = Number(ch.vipLevel ?? ch.vip);
    if (Number.isFinite(explicitLv) && explicitLv > (store.vipLevel || 0)) {
      store.vipLevel = explicitLv;
    }
    if (!store.eventsLoaded || (acctId && store.eventsAccountId !== acctId)) {
      loadEventsState(false, false);
    }
  }
  refreshBadges();
};

const THEME_CACHE_KEY = 'bb43_lobby_theme_cache_v1';
const EVENTS_CACHE_KEY = 'bb43_lobby_events_cache_v1';
function _loadCachedJson(key) {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === 'object' && parsed.success ? parsed : null;
  } catch { return null; }
}
function _saveCachedJson(key, data) {
  try { localStorage.setItem(key, JSON.stringify(data)); } catch {}
}

let _obsRaf = 0;
let _syncingDom = false;
let _wasInRoomOrMatch = false;
let _lastShellScreen = '';
var lobbyThemeData = _loadCachedJson(THEME_CACHE_KEY);
var lobbyEventsConfig = _loadCachedJson(EVENTS_CACHE_KEY);
let _themeFetchedOnce = false;
let _eventsFetchedOnce = false;
let _preloadedThemeBgUrl = '';
function _preloadThemeBackground(data) {
  const id = data?.activeTheme || 'default';
  const img = data?.theme?.image;
  if (id === 'default' || !img) return;
  const url = `${img}?t=${data.updatedAt || 1}`;
  if (url === _preloadedThemeBgUrl) return;
  _preloadedThemeBgUrl = url;
  try { const pre = new Image(); pre.decoding = 'async'; pre.src = url; } catch {}
}
if (lobbyThemeData) _preloadThemeBackground(lobbyThemeData);
function _runObsSync() {
  _obsRaf = 0;
  if (_syncingDom) return;
  _syncingDom = true;
  try {
    const shellScreen = document.querySelector('.m8-shell')?.dataset?.screen || '';
    const inBattle = document.body.dataset.m8Battle === 'true';
    const inRoomOrMatch = inBattle || shellScreen === 'room' || shellScreen === 'selecting' || shellScreen === 'loading' || shellScreen === 'battle';
    if (_wasInRoomOrMatch && !inRoomOrMatch) {
      window.fvnChatBus?.clearRoomMessages?.();
      if (shellScreen === 'lobby') loadChristmasStatus(true);
    }
    _wasInRoomOrMatch = inRoomOrMatch;
    if (shellScreen === 'lobby' && _lastShellScreen !== 'lobby') {
      loadChristmasStatus(true);
      if (!_themeFetchedOnce) pollLobbyTheme(true);
      if (!_eventsFetchedOnce) pollLobbyEventsConfig(true);
    }
    if (shellScreen === 'login' && _lastShellScreen && _lastShellScreen !== 'login') {
      window.fvnChatBus?.resetSession?.();
    }
    _lastShellScreen = shellScreen;
    const header = document.querySelector('.m8-header');
    if (shellScreen === 'lobby' && header && !header.querySelector('.fvn-acts-strip')) window.fvnMountLobbyEvents(header);
    applyLobbyThemeToShell();
    applyLobbyEventsConfig();
  } finally {
    _obs.takeRecords();
    _syncingDom = false;
  }
}
const _obs = new MutationObserver(() => {
  if (_syncingDom || _obsRaf) return;
  _obsRaf = requestAnimationFrame(_runObsSync);
});

// ═══════════════════════════════════════════════════════════════════════════
// Live Seasonal Lobby Theme Sync + Ambient Particle Canvas (/api/lobby-theme)
// ═══════════════════════════════════════════════════════════════════════════
let fxCanvas = null;
let fxCtx = null;
let fxRaf = 0;
let fxMode = 'none';
let fxParticles = [];
let fxLastDrawAt = 0;

function _isLowGfxActive() {
  return document.documentElement?.dataset?.bbLowGfx === '1';
}

function ensureFxCanvas(shell) {
  if (!shell) return null;
  const worldBg = shell.querySelector('.m83-world-background');
  const host = worldBg?.parentNode || shell;
  if (!fxCanvas || !host.contains(fxCanvas)) {
    fxCanvas = document.createElement('canvas');
    fxCanvas.className = 'fvn-theme-fx';
    if (worldBg) worldBg.after(fxCanvas);
    else host.prepend(fxCanvas);
    fxCtx = fxCanvas.getContext('2d');
  }
  const w = Math.max(1, host.clientWidth || shell.clientWidth || window.innerWidth);
  const h = Math.max(1, host.clientHeight || shell.clientHeight || window.innerHeight);
  if (fxCanvas.width !== w || fxCanvas.height !== h) {
    fxCanvas.width = w;
    fxCanvas.height = h;
  }
  return fxCanvas;
}

function seedParticles(mode, w, h) {
  fxParticles = [];
  const count = mode === 'snow' ? 68 : mode === 'petals' ? 42 : mode === 'spooky' ? 38 : 0;
  for (let i = 0; i < count; i++) {
    fxParticles.push({
      x: Math.random() * w,
      y: Math.random() * h,
      r: mode === 'snow' ? 1.5 + Math.random() * 3.2 : mode === 'petals' ? 3.5 + Math.random() * 4.5 : 2 + Math.random() * 3.5,
      vx: mode === 'petals' ? -0.45 - Math.random() * 0.65 : (Math.random() - 0.5) * 0.6,
      vy: mode === 'spooky' ? -(0.25 + Math.random() * 0.55) : 0.45 + Math.random() * 1.1,
      phase: Math.random() * Math.PI * 2,
      spin: (Math.random() - 0.5) * 0.04,
      angle: Math.random() * Math.PI * 2,
      hue: Math.random() < 0.5 ? 0 : 1,
      alpha: 0.45 + Math.random() * 0.5,
    });
  }
}

function stopFxLoop() {
  if (fxRaf) { cancelAnimationFrame(fxRaf); fxRaf = 0; }
  if (fxCtx && fxCanvas) fxCtx.clearRect(0, 0, fxCanvas.width, fxCanvas.height);
}

const THEME_ACTIVE_SCREENS = new Set([
  'lobby', 'garage', 'crystals', 'inventory', 'shop', 'profile',
  'military', 'leaderboard', 'guild', 'companions', 'mailbox', 'worldboss',
  'hall', 'room', 'pve',
]);
function isThemeScreen(shell) {
  return !!shell && THEME_ACTIVE_SCREENS.has(shell.dataset.screen || '');
}

function runFxLoop(now) {
  fxRaf = 0;
  const shell = document.querySelector('.m8-shell');
  if (!isThemeScreen(shell) || fxMode === 'none' || _isLowGfxActive()
      || document.hidden || document.body.dataset.m8Battle === 'true') {
    stopFxLoop();
    return;
  }
  if (fxLastDrawAt && now - fxLastDrawAt < 32) {
    fxRaf = requestAnimationFrame(runFxLoop);
    return;
  }
  fxLastDrawAt = now;
  const canvas = (fxCanvas && fxCanvas.isConnected) ? fxCanvas : ensureFxCanvas(shell);
  if (!canvas || !fxCtx) return;
  const w = canvas.width, h = canvas.height;
  if (!fxParticles.length) seedParticles(fxMode, w, h);

  fxCtx.clearRect(0, 0, w, h);
  for (const p of fxParticles) {
    p.phase += 0.025;
    p.angle += p.spin;
    p.x += p.vx + Math.sin(p.phase) * 0.35;
    p.y += p.vy;
    if (fxMode === 'spooky') {
      if (p.y < -12) { p.y = h + 12; p.x = Math.random() * w; }
    } else {
      if (p.y > h + 12) { p.y = -12; p.x = Math.random() * w; }
    }
    if (p.x < -16) p.x = w + 16;
    if (p.x > w + 16) p.x = -16;

    fxCtx.save();
    fxCtx.translate(p.x, p.y);
    if (fxMode === 'snow') {
      fxCtx.fillStyle = `rgba(240, 250, 255, ${p.alpha})`;
      fxCtx.beginPath();
      fxCtx.arc(0, 0, p.r, 0, Math.PI * 2);
      fxCtx.fill();
    } else if (fxMode === 'petals') {
      fxCtx.rotate(p.angle);
      fxCtx.fillStyle = p.hue === 0
        ? `rgba(255, 212, 58, ${p.alpha})`   // Hoa Mai vàng
        : `rgba(255, 138, 178, ${p.alpha})`; // Hoa Đào hồng
      fxCtx.beginPath();
      fxCtx.ellipse(0, 0, p.r, p.r * 0.56, 0, 0, Math.PI * 2);
      fxCtx.fill();
    } else if (fxMode === 'spooky') {
      const pulse = 0.55 + 0.45 * Math.sin(p.phase * 2.2);
      const a = p.alpha * pulse;
      const g = fxCtx.createRadialGradient(0, 0, 0, 0, 0, p.r * 3.2);
      if (p.hue === 0) {
        g.addColorStop(0, `rgba(255, 186, 68, ${a})`);
        g.addColorStop(1, 'rgba(255, 120, 24, 0)');
      } else {
        g.addColorStop(0, `rgba(196, 120, 255, ${a})`);
        g.addColorStop(1, 'rgba(130, 56, 255, 0)');
      }
      fxCtx.fillStyle = g;
      fxCtx.beginPath();
      fxCtx.arc(0, 0, p.r * 3.2, 0, Math.PI * 2);
      fxCtx.fill();
    }
    fxCtx.restore();
  }
  fxRaf = requestAnimationFrame(runFxLoop);
}

// Normalized (u, v) pad anchor centers & compact crisp native-cap scales
// Works identically for 1024x423, 2048x846, and 4K (3840x1586+) theme images
const SEASONAL_DEFAULT_ASPECT = 1024 / 423;
const SEASONAL_PADS = {
  arena:  { u: 500 / 1024, v: 162 / 423, scale: 0.62 },
  events: { u: 752 / 1024, v: 146 / 423, scale: 0.58 },
  shop:   { u: 492 / 1024, v: 274 / 423, scale: 0.68 },
  pve:    { u: 654 / 1024, v: 290 / 423, scale: 0.62 },
  rank:   { u: 306 / 1024, v: 104 / 423, scale: 0.56 },
  guild:  { u: 318 / 1024, v: 214 / 423, scale: 0.56 },
};

function syncSeasonalUiAssets(shell, theme) {
  const ui = (shell.dataset.lobbyThemeCustom === '1' && theme?.ui) ? theme.ui : null;
  const uiFlag = ui ? '1' : '0';
  if (shell.dataset.lobbyThemeUi !== uiFlag) shell.dataset.lobbyThemeUi = uiFlag;
  if (document.body.dataset.lobbyThemeUi !== uiFlag) document.body.dataset.lobbyThemeUi = uiFlag;
  const tid = shell.dataset.lobbyTheme || 'default';
  if (document.body.dataset.lobbyTheme !== tid) document.body.dataset.lobbyTheme = tid;
  const vars = [
    ['--fvn-ui-payment', ui?.payment],
    ['--fvn-ui-char-frame', ui?.charFrame],
    ['--fvn-ui-currency-bar', ui?.currencyBar],
    ['--fvn-ui-shop', ui?.shop],
    ['--fvn-ui-pill', ui?.pill],
    ['--fvn-ui-tank-box', ui?.tankBox],
    ['--fvn-ui-circle', ui?.circle],
    ['--fvn-ui-chat-world', ui?.chatWorld],
  ];
  for (const [k, url] of vars) {
    const nextVal = url ? `url("${url}")` : '';
    if (shell.style.getPropertyValue(k) !== nextVal) {
      if (nextVal) shell.style.setProperty(k, nextVal);
      else shell.style.removeProperty(k);
    }
  }

  const swapImg = (img, url) => {
    if (!img) return;
    if (!img.dataset.origSrc) img.dataset.origSrc = img.getAttribute('src') || '';
    const target = url || img.dataset.origSrc;
    if (img.getAttribute('src') !== target) img.setAttribute('src', target);
  };

  // Character HUD frame
  swapImg(shell.querySelector('.m83-character-chrome > img.m8-art'), ui?.charFrame);
  // Top-right wallet payment & currency capsules
  swapImg(shell.querySelector('.fvn-hud-payment > img'), ui?.payment);
  for (const curBg of shell.querySelectorAll('.fvn-hud-cur-bg')) {
    swapImg(curBg, ui?.currencyBar);
  }
  // Bottom dock buttons (preserve native Bang Bang icons & labels!)
  swapImg(shell.querySelector('.fvn-dock-btn.is-shop > img:first-child'), ui?.shop);
  for (const btn of shell.querySelectorAll('.fvn-dock-btn.is-pill > img:first-child, .fvn-dock-btn.is-pill-full > img:first-child')) {
    swapImg(btn, ui?.pill);
  }
  // Right circular utility buttons (Cộng đồng, !, Cài đặt, Thoát)
  for (const img of shell.querySelectorAll('.fvn-hud-circle > img:first-child')) {
    swapImg(img, ui?.circle);
  }
}

function syncSeasonalBuildingSprites(shell, theme) {
  const parts = shell.querySelectorAll('.fvn-isle-part[data-building]');
  const map = (shell.dataset.lobbyThemeCustom === '1' && theme?.buildings) ? theme.buildings : null;
  for (const el of parts) {
    const id = el.dataset.building;
    const baseImg = el.querySelector('.fvn-isle-art.is-base');
    const overImg = el.querySelector('.fvn-isle-art.is-over');
    const pair = map?.[id];
    if (baseImg) {
      if (!baseImg.dataset.origSrc) baseImg.dataset.origSrc = baseImg.getAttribute('src') || '';
      const target = pair ? pair[0] : baseImg.dataset.origSrc;
      if (baseImg.getAttribute('src') !== target) baseImg.setAttribute('src', target);
    }
    if (overImg) {
      if (!overImg.dataset.origSrc) overImg.dataset.origSrc = overImg.getAttribute('src') || '';
      const target = pair ? pair[1] : overImg.dataset.origSrc;
      if (overImg.getAttribute('src') !== target) overImg.setAttribute('src', target);
    }
  }
}

function syncSeasonalBuildingLayout() {
  const shell = document.querySelector('.m8-shell');
  if (!shell) return;
  const parts = shell.querySelectorAll('.fvn-isle-part[data-building]');
  if (!parts.length) return;
  const isCustom = shell.dataset.lobbyThemeCustom === '1' && isThemeScreen(shell);

  if (!isCustom) {
    for (const el of parts) {
      if (el.dataset.origLeft != null) {
        el.style.left = el.dataset.origLeft;
        el.style.top = el.dataset.origTop;
        el.style.transform = '';
      }
    }
    return;
  }

  const worldBg = shell.querySelector('.m83-world-background');
  const content = parts[0].parentElement || shell.querySelector('.m8-content');
  if (!worldBg || !content) return;
  const bgRect = worldBg.getBoundingClientRect();
  const cRect = content.getBoundingClientRect();
  if (bgRect.width < 10 || cRect.width < 10) return;

  const theme = lobbyThemeData?.theme;
  const imgAspect = (theme?.imageWidth > 0 && theme?.imageHeight > 0)
    ? (theme.imageWidth / theme.imageHeight)
    : SEASONAL_DEFAULT_ASPECT;

  const contentScaleX = cRect.width / 1000;
  const contentScaleY = cRect.height / 600;
  const bgW = Math.max(bgRect.width, bgRect.height * imgAspect);
  const bgH = bgW / imgAspect;
  const bgLeft = bgRect.left + (bgRect.width - bgW) / 2;
  const bgTop = bgRect.top + (bgRect.height - bgH) / 2;
  const heightRatio = bgH / 423;

  for (const el of parts) {
    const id = el.dataset.building;
    const pad = SEASONAL_PADS[id];
    if (!pad) continue;
    if (el.dataset.origLeft == null) {
      el.dataset.origLeft = el.style.left;
      el.dataset.origTop = el.style.top;
    }
    const baseW = parseFloat(el.style.width) || el.offsetWidth || 160;
    const baseH = parseFloat(el.style.height) || el.offsetHeight || 160;
    const screenX = bgLeft + pad.u * bgW;
    const screenY = bgTop + pad.v * bgH;
    const localCenterX = (screenX - cRect.left) / contentScaleX;
    const localCenterY = (screenY - cRect.top) / contentScaleY;
    // Cap building & label scale at 1.02x so sprites stay compact and razor-sharp (never blurry)
    const spriteScale = Math.min(1.02, (pad.scale * heightRatio) / contentScaleX);

    el.style.left = `${(localCenterX - baseW / 2).toFixed(1)}px`;
    el.style.top = `${(localCenterY - baseH / 2).toFixed(1)}px`;
    el.style.transform = Math.abs(spriteScale - 1) < 0.01 ? 'none' : `scale(${spriteScale.toFixed(4)})`;
  }
}

let _layoutRaf = 0;
function scheduleBuildingLayout() {
  if (_layoutRaf) return;
  _layoutRaf = requestAnimationFrame(() => {
    _layoutRaf = 0;
    syncSeasonalBuildingLayout();
  });
}

function applyLobbyThemeToShell() {
  const shell = document.querySelector('.m8-shell') || document.getElementById('m8-shell');
  if (!shell || !lobbyThemeData) return;
  const id = lobbyThemeData.activeTheme || 'default';
  const theme = lobbyThemeData.theme || {};
  const isCustom = id !== 'default';
  const customFlag = isCustom ? '1' : '0';
  if (shell.dataset.lobbyTheme !== id) shell.dataset.lobbyTheme = id;
  if (shell.dataset.lobbyThemeCustom !== customFlag) shell.dataset.lobbyThemeCustom = customFlag;
  const nextBg = (isCustom && theme.image) ? `url("${theme.image}?t=${lobbyThemeData.updatedAt || 1}")` : '';
  const nextAccent = (isCustom && theme.image) ? (theme.accent || '#64d8ff') : '';
  if (shell.style.getPropertyValue('--fvn-theme-bg') !== nextBg) {
    if (nextBg) shell.style.setProperty('--fvn-theme-bg', nextBg);
    else shell.style.removeProperty('--fvn-theme-bg');
  }
  if (shell.style.getPropertyValue('--fvn-theme-accent') !== nextAccent) {
    if (nextAccent) shell.style.setProperty('--fvn-theme-accent', nextAccent);
    else shell.style.removeProperty('--fvn-theme-accent');
  }
  syncSeasonalUiAssets(shell, theme);
  syncSeasonalBuildingSprites(shell, theme);
  syncSeasonalBuildingLayout();
  scheduleBuildingLayout();
  const nextMode = lobbyThemeData.effectiveParticles || 'none';
  const onTheme = isThemeScreen(shell);
  if (nextMode !== fxMode) {
    fxMode = nextMode;
    fxParticles = [];
  }
  if (onTheme && fxMode !== 'none' && !_isLowGfxActive() && !document.hidden && document.body.dataset.m8Battle !== 'true') {
    if (!fxRaf) fxRaf = requestAnimationFrame(runFxLoop);
  } else {
    stopFxLoop();
  }
}

let _themePollBusy = false;
let _themeLastAt = 0;
let _themeRetryTimer = 0;
async function pollLobbyTheme(force = false) {
  if (_themePollBusy) return;
  if (document.visibilityState === 'hidden' && _themeFetchedOnce && !force) return;
  const now = Date.now();
  if (!force && _themeFetchedOnce && now - _themeLastAt < 10000) return;
  _themePollBusy = true;
  let ok = false;
  try {
    const res = await fetch('/api/lobby-theme', { cache: 'no-store' });
    if (!res.ok) return;
    const data = await res.json();
    if (!data?.success) return;
    ok = true;
    _themeFetchedOnce = true;
    _themeLastAt = Date.now();
    _saveCachedJson(THEME_CACHE_KEY, data);
    _preloadThemeBackground(data);
    const changed = !lobbyThemeData
      || lobbyThemeData.updatedAt !== data.updatedAt
      || lobbyThemeData.activeTheme !== data.activeTheme
      || lobbyThemeData.effectiveParticles !== data.effectiveParticles;
    lobbyThemeData = data;
    if (changed) applyLobbyThemeToShell();
    else {
      applyLobbyThemeToShell();
      syncSeasonalBuildingLayout();
    }
  } catch {}
  finally {
    _themePollBusy = false;
    if (!ok && !_themeFetchedOnce && !_themeRetryTimer) {
      _themeRetryTimer = setTimeout(() => {
        _themeRetryTimer = 0;
        if (!_themeFetchedOnce) pollLobbyTheme(true);
      }, 1500);
    }
  }
}

const EVENT_TOP_ALIAS = { sign: 'daily', boss: 'destroyer' };

function applyLobbyEventsConfig() {
  if (!lobbyEventsConfig) return;
  const enabled = lobbyEventsConfig.enabledEvents || {};
  for (const btn of document.querySelectorAll('.fvn-acts-strip .fvn-act-btn[data-tab]')) {
    const key = EVENT_TOP_ALIAS[btn.dataset.tab] || btn.dataset.tab;
    const nextDisp = enabled[key] === false ? 'none' : '';
    if (btn.style.display !== nextDisp) btn.style.display = nextDisp;
  }
  for (const btn of document.querySelectorAll('.fvn-side-btn[data-side-id]')) {
    const key = btn.dataset.sideId;
    const nextDisp = enabled[key] === false ? 'none' : '';
    if (btn.style.display !== nextDisp) btn.style.display = nextDisp;
  }
  const sysLine = document.querySelector('.fvn-chat-log > p.sys');
  if (sysLine && lobbyEventsConfig.chatWelcome && sysLine.textContent !== lobbyEventsConfig.chatWelcome) {
    sysLine.textContent = lobbyEventsConfig.chatWelcome;
  }
}

let _eventsPollBusy = false;
let _eventsLastAt = 0;
async function pollLobbyEventsConfig(force = false) {
  if (_eventsPollBusy) return;
  if (document.visibilityState === 'hidden' && _eventsFetchedOnce && !force) return;
  const now = Date.now();
  if (!force && _eventsFetchedOnce && now - _eventsLastAt < 10000) return;
  _eventsPollBusy = true;
  try {
    const res = await fetch('/api/lobby-events-config', { cache: 'no-store' });
    if (!res.ok) return;
    const data = await res.json();
    if (!data?.success) return;
    _eventsFetchedOnce = true;
    _eventsLastAt = Date.now();
    _saveCachedJson(EVENTS_CACHE_KEY, data);
    const changed = !lobbyEventsConfig || lobbyEventsConfig.updatedAt !== data.updatedAt;
    lobbyEventsConfig = data;
    if (changed) applyLobbyEventsConfig();
  } catch {}
  finally { _eventsPollBusy = false; }
}

window.fvnRefreshLobbyTheme = () => { pollLobbyTheme(true); pollLobbyEventsConfig(true); };
try {
  const bc = new BroadcastChannel('bb43_live_sync');
  bc.onmessage = () => { pollLobbyTheme(true); pollLobbyEventsConfig(true); };
} catch {}
window.addEventListener('storage', (e) => {
  if (e.key === 'bb43_live_sync_ping') { pollLobbyTheme(true); pollLobbyEventsConfig(true); }
});
window.addEventListener('resize', () => {
  syncSeasonalBuildingLayout();
  scheduleBuildingLayout();
  if (fxCanvas && fxMode !== 'none') {
    const shell = document.querySelector('.m8-shell');
    if (shell) ensureFxCanvas(shell);
  }
});
window.addEventListener('focus', () => { pollLobbyTheme(); pollLobbyEventsConfig(); });
window.addEventListener('bb-graphics-quality', () => {
  applyLobbyThemeToShell();
});
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'visible') {
    pollLobbyTheme(!_themeFetchedOnce);
    pollLobbyEventsConfig(!_eventsFetchedOnce);
    applyLobbyThemeToShell();
  } else {
    stopFxLoop();
  }
});
_obs.observe(document.getElementById('m8-shell') || document.body || document.documentElement, {
  childList: true,
  subtree: true,
  attributes: true,
  attributeFilter: ['data-screen'],
});
window.fvnMountLobbyEvents();
if (lobbyThemeData) applyLobbyThemeToShell();
if (lobbyEventsConfig) applyLobbyEventsConfig();
pollLobbyTheme(true);
pollLobbyEventsConfig(true);
setInterval(() => { pollLobbyTheme(); pollLobbyEventsConfig(); }, 60000);
