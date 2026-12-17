(() => {
  const appShell = document.getElementById('ac-app');
  const authGate = document.getElementById('ac-auth-gate');
  const loginForm = document.getElementById('ac-login-form');
  const loginUser = document.getElementById('ac-login-user');
  const loginPass = document.getElementById('ac-login-pass');
  const loginErr = document.getElementById('ac-login-err');
  const loginSubmit = document.getElementById('ac-login-submit');
  const pwToggle = document.getElementById('ac-pw-toggle');
  const adminUserEl = document.getElementById('ac-admin-user');
  const changePwBtn = document.getElementById('ac-change-pw-btn');
  const logoutBtn = document.getElementById('ac-logout-btn');

  const view = document.getElementById('ac-view');
  const nav = document.getElementById('ac-nav');
  const pageTitle = document.getElementById('ac-page-title');
  const pageSub = document.getElementById('ac-page-sub');
  const liveText = document.getElementById('ac-live-text');
  const toastEl = document.getElementById('ac-toast');
  const modal = document.getElementById('ac-modal');
  const modalTitle = document.getElementById('ac-modal-title');
  const modalBody = document.getElementById('ac-modal-body');
  const replaceInput = document.getElementById('ac-replace-file');

  let authState = { authenticated: false, username: '', isDefaultPassword: false };
  let warnedDefaultPw = false;

  const TABS = {
    overview:  ['Tổng Quan Hệ Thống', 'Theo dõi máy chủ, người chơi, theme đang bật & trận đấu gần đây'],
    users:     ['Quản Lý Người Dùng & Ví', 'Tạo tài khoản, đổi mật khẩu, chỉnh Xu / Xu Khóa / Bạc / Cấp / VIP, theo dõi IP & thời gian online'],
    starter:   ['Cấu Hình Tài Khoản Mới', 'Quản lý Tank, cấp độ, VIP, tiền tệ và vật phẩm khởi đầu mặc định hoặc tạo nhanh tài khoản mới'],
    online:    ['Trực Tuyến, Giới Hạn & Hàng Chờ', 'Giới hạn số người online cùng lúc, bật/tắt hàng chờ đăng nhập (FIFO), theo dõi IP & thời gian online'],
    shop:      ['Quản Lý Cửa Hàng (Shop)', 'Thêm/xóa vật phẩm, chỉnh giá, tiền tệ, bật/tắt sản phẩm, giảm giá sự kiện & khôi phục giá gốc'],
    balance:   ['Cân Bằng Tank (Buff / Nerf)', 'Điều chỉnh chỉ số (HP, ATK, Giáp, Tốc độ, Tầm bắn) & kỹ năng (Sát thương, Hồi chiêu, Tầm chiêu) áp dụng trực tiếp vào trận đấu'],
    themes:    ['Giao Diện Sảnh (Theme & 4K)', 'Đổi theme sảnh, tải ảnh gốc 4K không nén, hiệu ứng thời tiết & bộ nút sự kiện'],
    music:     ['Danh Sách Nhạc Nền YouTube', 'Quản lý playlist YouTube phát theo thứ tự ở Sảnh, Phòng chờ & Trong trận đấu'],
    events:    ['Sự Kiện Sảnh & Gift Code', 'Bật/tắt nút sự kiện sảnh, thông báo kênh chat & tạo mã Gift Code nhận quà thật'],
    rewards:   ['Quản Lý Đổi Quà · Xếp Hạng · Vòng Quay', 'Chỉnh phần thưởng Đổi Item Sự Kiện, phần thưởng Mùa Xếp Hạng & Vòng Quay Bóng Thần Bí'],
    mysteryegg:['Cấu Hình Trứng Tank Ngẫu Nhiên', 'Chọn danh sách các quả Trứng Tank có thể mở ra khi người chơi mở Trứng Tank Ngẫu Nhiên (ID 2019999)'],
    mail:      ['Thư Quà & Broadcast', 'Gửi thư đính kèm Xu, Bạc, Tank, Vật phẩm cho 1 người hoặc toàn server'],
    community: ['Bang Hội · Xếp Hạng · Boss Thế Giới', 'Quản lý Guild, điểm xếp hạng mùa giải và bảng sát thương Boss Thế Giới'],
    system:    ['Hệ Thống & Lịch Sử Trận Đấu', 'Cấu hình máy chủ, bật/tắt đăng ký, dọn phiên đăng nhập & lịch sử trận'],
  };

  const COIN_LABELS = { 1: 'Xu', 2: 'Bạc', 3: 'Xu Khóa' };
  let activeTab = (location.hash.replace('#', '') || 'overview');
  if (!TABS[activeTab]) activeTab = 'overview';

  let toastTimer = null;
  let cachedCatalog = null;
  let cachedShopGrantable = null;
  let cachedUsers = null;
  let shopState = { tab: 'all', q: '', data: null };
  let balanceState = { q: '', filter: 'all', selectedId: 0, data: null };
  let userSearch = '';
  let userPage = 1;
  let userPageSize = 25;
  let userFilter = 'all';
  let replaceTargetTheme = null;
  let pendingUploadUrl = '';

  function notifyLiveClients() {
    const stamp = String(Date.now());
    try {
      const bc = new BroadcastChannel('bb43_live_sync');
      bc.postMessage({ ts: stamp });
      bc.close();
    } catch {}
    try { localStorage.setItem('bb43_live_sync_ping', stamp); } catch {}
  }

  function toast(msg, isErr = false) {
    toastEl.textContent = msg;
    toastEl.classList.toggle('is-err', isErr);
    toastEl.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { toastEl.hidden = true; }, 4000);
  }

  function esc(s) {
    return String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  }
  function fmtNum(n) { return Number(n || 0).toLocaleString('vi-VN'); }
  function fmtTime(ts) {
    if (!ts) return '—';
    const ms = ts > 1e12 ? ts : ts * 1000;
    return new Date(ms).toLocaleString('vi-VN', { hour12: false });
  }
  function fmtBytes(b) {
    if (!b) return '0 B';
    if (b >= 1024 * 1024) return `${(b / (1024 * 1024)).toFixed(1)} MB`;
    return `${Math.round(b / 1024)} KB`;
  }
  function fmtUptime(sec) {
    const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
    return `${h}g ${m}p ${s}s`;
  }
  function fmtDuration(sec) {
    const total = Math.max(0, Math.floor(Number(sec || 0)));
    if (total < 60) return `${total}s`;
    const h = Math.floor(total / 3600), m = Math.floor((total % 3600) / 60), s = total % 60;
    if (h > 0) return `${h}g ${m}p`;
    return `${m}p ${s}s`;
  }

  function setLoginError(msg) {
    if (!msg) {
      loginErr.textContent = '';
      loginErr.hidden = true;
    } else {
      loginErr.textContent = msg;
      loginErr.hidden = false;
    }
  }

  function showLoginGate(reason = '') {
    authState = { authenticated: false, username: '', isDefaultPassword: false };
    cachedCatalog = null;
    cachedShopGrantable = null;
    cachedUsers = null;
    shopState = { tab: 'all', q: '', data: null };
    closeModal();
    appShell.hidden = true;
    authGate.hidden = false;
    loginPass.value = '';
    setLoginError(reason);
    setTimeout(() => { (loginUser.value ? loginPass : loginUser).focus(); }, 30);
  }

  function enterApp(status) {
    authState = {
      authenticated: true,
      username: status.username || 'admin',
      isDefaultPassword: !!status.isDefaultPassword,
    };
    adminUserEl.textContent = authState.username;
    setLoginError('');
    authGate.hidden = true;
    appShell.hidden = false;
    setTab(activeTab);
    if (authState.isDefaultPassword && !warnedDefaultPw) {
      warnedDefaultPw = true;
      toast('Đang dùng mật khẩu mặc định — hãy bấm "Đổi MK" để bảo mật trang quản trị!');
    }
  }

  async function api(url, body = null) {
    const res = await fetch(url, {
      method: body ? 'POST' : 'GET',
      cache: 'no-store',
      headers: body ? { 'Content-Type': 'application/json' } : undefined,
      body: body ? JSON.stringify(body) : undefined,
    });
    const data = await res.json().catch(() => ({}));
    if (res.status === 401 || data.authRequired) {
      if (!url.startsWith('/api/admin-center/auth/login')) {
        showLoginGate(data.message || 'Phiên quản trị đã hết hạn. Vui lòng đăng nhập lại.');
      }
      throw new Error(data.message || 'Vui lòng đăng nhập tài khoản quản trị.');
    }
    if (!res.ok || data.success === false) {
      throw new Error(data.message || `Lỗi máy chủ (${res.status})`);
    }
    return data;
  }

  function openModal(title, html) {
    modalTitle.textContent = title;
    modalBody.innerHTML = html;
    modal.hidden = false;
  }
  function closeModal() { modal.hidden = true; modalBody.innerHTML = ''; }
  document.getElementById('ac-modal-x').onclick = closeModal;
  document.getElementById('ac-modal-bg').onclick = closeModal;
  document.addEventListener('keydown', e => { if (e.key === 'Escape' && !modal.hidden) closeModal(); });

  function setTab(tab) {
    if (!TABS[tab]) tab = 'overview';
    activeTab = tab;
    if (location.hash !== `#${tab}`) history.replaceState(null, '', `#${tab}`);
    for (const b of nav.querySelectorAll('.ac-nav-item')) {
      b.classList.toggle('is-active', b.dataset.tab === tab);
    }
    pageTitle.textContent = TABS[tab][0];
    pageSub.textContent = TABS[tab][1];
    renderTab();
  }

  nav.addEventListener('click', e => {
    const b = e.target.closest('.ac-nav-item');
    if (b) setTab(b.dataset.tab);
  });
  window.addEventListener('hashchange', () => {
    const t = location.hash.replace('#', '');
    if (TABS[t] && t !== activeTab) {
      activeTab = t;
      if (authState.authenticated) setTab(t);
    }
  });
  document.getElementById('ac-refresh-btn').onclick = () => { if (authState.authenticated) { musicState = null; renderTab(); } };

  async function renderTab() {
    if (!authState.authenticated) return;
    view.innerHTML = `<div class="ac-panel ac-muted">Đang tải dữ liệu…</div>`;
    try {
      if (activeTab === 'overview')  await renderOverview();
      else if (activeTab === 'users')     await renderUsers();
      else if (activeTab === 'starter')   await renderStarter();
      else if (activeTab === 'online')    await renderOnline();
      else if (activeTab === 'shop')      await renderShop();
      else if (activeTab === 'balance')   await renderBalance();
      else if (activeTab === 'themes')    await renderThemes();
      else if (activeTab === 'music')     await renderMusic();
      else if (activeTab === 'events')    await renderEvents();
      else if (activeTab === 'rewards')   await renderRewards();
      else if (activeTab === 'mysteryegg') await renderMysteryEgg();
      else if (activeTab === 'mail')      await renderMail();
      else if (activeTab === 'community') await renderCommunity();
      else if (activeTab === 'system')    await renderSystem();
    } catch (err) {
      view.innerHTML = `<div class="ac-panel"><strong style="color:#ff7888">Lỗi:</strong> ${esc(err.message)}</div>`;
      toast(err.message, true);
    }
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 1. OVERVIEW
  // ═════════════════════════════════════════════════════════════════════════
  async function renderOverview() {
    const d = await api('/api/admin-center/overview');
    const s = d.stats;
    const th = d.activeTheme || {};
    liveText.textContent = `Theme: ${th.name || 'Mặc định'} · Uptime ${fmtUptime(d.uptimeSec)}`;

    const maxOnlTxt = s.maxOnline > 0 ? `${fmtNum(s.onlineCount)} / ${fmtNum(s.maxOnline)}` : `${fmtNum(s.onlineCount)} / ∞`;
    view.innerHTML = `
      <div class="ac-kpi-grid">
        <div class="ac-kpi" style="cursor:pointer" data-goto="online"><span>Đang Trực Tuyến (Online)</span><strong style="color:#4ade80">${maxOnlTxt}</strong><small>${s.queueLength ? `Đang xếp hàng: ${fmtNum(s.queueLength)}` : 'Quản lý giới hạn & hàng chờ →'}</small></div>
        <div class="ac-kpi"><span>Tổng Tài Khoản</span><strong>${fmtNum(s.users)}</strong><small>${fmtNum(s.characters)} nhân vật đã tạo</small></div>
        <div class="ac-kpi"><span>Tank Trong Gara</span><strong>${fmtNum(s.tanks)}</strong><small>${fmtNum(s.guilds)} Bang hội</small></div>
        <div class="ac-kpi"><span>Sản Phẩm Shop</span><strong>${fmtNum(s.shopOffers)}</strong><small>Chỉnh giá trực tiếp</small></div>
        <div class="ac-kpi"><span>Sự Kiện &amp; Gift Code</span><strong>${s.enabledEvents}/${s.totalEvents}</strong><small>${s.giftCodes} mã Gift Code</small></div>
        <div class="ac-kpi"><span>Thư Chưa Nhận</span><strong>${fmtNum(s.mailPending)}</strong><small>${fmtNum(s.sessions)} phiên lưu</small></div>
        <div class="ac-kpi"><span>Cơ Sở Dữ Liệu (${esc((d.dbEngine || 'sqlite').toUpperCase())})</span><strong>${fmtBytes(d.dbBytes)}</strong><small>C++ Combat: ${d.cpp?.active ? 'Đang chạy' : 'Python'}</small></div>
      </div>

      <div class="ac-grid-2">
        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>Theme Sảnh Đang Áp Dụng</h2>
            <button class="ac-btn is-primary is-sm" data-goto="themes">Quản lý Theme →</button>
          </div>
          <div class="ac-thumb" style="border-radius:10px;margin-bottom:12px" data-goto="themes">
            <img src="${esc(th.image)}?t=${th.updatedAt || d.themeUpdatedAt || 1}" alt="${esc(th.name)}" decoding="async">
            <span class="ac-tbadge is-live">ĐANG HIỂN THỊ</span>
            ${th.imageWidth ? `<span class="ac-tbadge is-res ${th.imageWidth >= 1800 ? 'is-hd' : ''}">${th.imageWidth}×${th.imageHeight}</span>` : ''}
          </div>
          <div style="display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap">
            <div><strong>${esc(th.name)}</strong><div class="ac-muted" style="font-size:12px">Hiệu ứng: ${esc(d.effectiveParticles)} · Đăng ký: ${d.allowRegister ? 'Đang mở' : 'Đang đóng'}</div></div>
            <div class="ac-row-actions">
              <button class="ac-btn is-accent is-sm" data-goto="mail">✉️ Gửi Quà Toàn Server</button>
              <button class="ac-btn is-ghost is-sm" data-goto="events">🎁 Tạo Gift Code</button>
            </div>
          </div>
        </div>

        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>Trận Đấu Gần Đây (${fmtNum(s.matches)})</h2>
            <button class="ac-btn is-ghost is-sm" data-goto="system">Xem tất cả →</button>
          </div>
          <div class="ac-table-wrap">
            <table class="ac-table">
              <thead><tr><th>Người chơi</th><th>Chế độ</th><th>Loại</th><th>Thời gian</th></tr></thead>
              <tbody>
                ${(d.recentMatches || []).map(m => `
                  <tr>
                    <td><strong>${esc(m.username)}</strong></td>
                    <td>${esc(m.mode)}</td>
                    <td><span class="ac-tag ${m.ranked ? 'is-warn' : ''}">${m.ranked ? 'Xếp hạng' : 'Thường'}</span></td>
                    <td class="ac-muted">${fmtTime(m.endedMs)}</td>
                  </tr>
                `).join('') || '<tr><td colspan="4" class="ac-muted">Chưa có trận đấu nào.</td></tr>'}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    `;
    view.querySelectorAll('[data-goto]').forEach(el => {
      el.onclick = () => setTab(el.dataset.goto);
    });
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 2. USERS & WALLET MANAGER
  // ═════════════════════════════════════════════════════════════════════════
  function buildPageNumbers(current, total) {
    if (total <= 7) return Array.from({ length: total }, (_, i) => i + 1);
    const pages = new Set([1, total, current, current - 1, current + 1]);
    if (current <= 3) { pages.add(2); pages.add(3); pages.add(4); }
    if (current >= total - 2) { pages.add(total - 1); pages.add(total - 2); pages.add(total - 3); }
    const sorted = Array.from(pages).filter(p => p >= 1 && p <= total).sort((a, b) => a - b);
    const out = [];
    for (let i = 0; i < sorted.length; i++) {
      if (i > 0 && sorted[i] - sorted[i - 1] > 1) out.push('…');
      out.push(sorted[i]);
    }
    return out;
  }

  async function renderUsers({ keepSearchFocus = false } = {}) {
    const prevSearchEl = keepSearchFocus ? document.getElementById('u-search') : null;
    const selStart = prevSearchEl ? prevSearchEl.selectionStart : null;
    const selEnd = prevSearchEl ? prevSearchEl.selectionEnd : null;

    const params = new URLSearchParams({
      q: userSearch,
      page: String(userPage),
      pageSize: String(userPageSize),
      filter: userFilter,
    });
    const d = await api(`/api/admin-center/users?${params.toString()}`);
    userPage = Math.max(1, Number(d.page) || 1);
    const total = Number(d.total) || 0;
    const totalAll = Number(d.totalAll ?? total) || 0;
    const totalPages = Math.max(1, Number(d.totalPages) || 1);
    const pageSize = Number(d.pageSize) || userPageSize;
    const startIdx = total > 0 ? (userPage - 1) * pageSize + 1 : 0;
    const endIdx = total > 0 ? Math.min(total, startIdx + d.users.length - 1) : 0;
    const regOpen = d.allowRegister !== false;
    const pageItems = buildPageNumbers(userPage, totalPages);

    view.innerHTML = `
      <div class="ac-panel">
        <div class="ac-toolbar" style="flex-wrap:wrap;gap:8px">
          <input type="search" id="u-search" class="ac-input" style="min-width:220px;flex:1" placeholder="Tìm tên đăng nhập, tên nhân vật, ID, Guild, IP…" value="${esc(userSearch)}">
          <select id="u-filter" class="ac-select" style="width:auto;min-width:132px" title="Lọc trạng thái tài khoản">
            <option value="all"${userFilter === 'all' ? ' selected' : ''}>Tất cả (${fmtNum(totalAll)})</option>
            <option value="online"${userFilter === 'online' ? ' selected' : ''}>🟢 Đang Online (${fmtNum(d.onlineCount || 0)})</option>
            <option value="locked"${userFilter === 'locked' ? ' selected' : ''}>🔒 Đã khóa</option>
          </select>
          <span class="ac-tag is-ok">🟢 Online: ${fmtNum(d.onlineCount || 0)}${d.maxOnline > 0 ? ` / ${fmtNum(d.maxOnline)}` : ''}</span>
          <button type="button" class="ac-btn is-ghost is-sm" id="u-ipban-btn" title="Quản lý danh sách chặn IP">🚫 Chặn IP (${fmtNum(d.blockedIpCount || 0)})</button>
          <button type="button" class="ac-btn ${regOpen ? 'is-success' : 'is-danger'} is-sm" id="u-reg-toggle" title="Bấm để bật hoặc tắt đăng ký tài khoản mới">
            ${regOpen ? '🟢 Đăng ký: ĐANG MỞ' : '🔴 Đăng ký: ĐANG TẮT'}
          </button>
          <button type="button" class="ac-btn is-danger is-sm" id="u-bulk-del-btn" disabled>🗑 Xóa đã chọn (0)</button>
          <button type="button" class="ac-btn is-danger is-sm" id="u-bulk-date-btn" title="Lọc & xóa hàng loạt tài khoản theo ngày đăng nhập cuối">🧹 Xóa TK theo ngày Online</button>
          <button type="button" class="ac-btn is-ghost is-sm" id="u-starter-btn">🎁 Cấu hình TK Mới</button>
          <button type="button" class="ac-btn is-accent is-sm" id="u-create-btn">+ Tạo Tài Khoản</button>
        </div>
        <div class="ac-table-wrap">
          <table class="ac-table">
            <thead>
              <tr>
                <th style="width:34px;text-align:center"><input type="checkbox" id="u-sel-all" title="Chọn tất cả trang này"></th>
                <th>Tài khoản / Nhân vật</th>
                <th>Cấp / VIP</th>
                <th>Ví (Xu / Khóa / Bạc)</th>
                <th>Tank</th>
                <th>Trực tuyến / Thời gian</th>
                <th>IP Đăng Nhập</th>
                <th>Trạng thái</th>
                <th>Thao tác</th>
              </tr>
            </thead>
            <tbody>
              ${d.users.map(u => `
                <tr>
                  <td style="text-align:center"><input type="checkbox" class="u-row-chk" data-u-chk="${esc(u.username)}"></td>
                  <td>
                    <strong>${esc(u.username)}</strong>
                    <div class="ac-muted" style="font-size:11.5px">${esc(u.name)}${u.profileId ? ` · #${u.profileId}` : ''}${u.guildName ? ` · [${esc(u.guildName)}]` : ''}</div>
                  </td>
                  <td>${u.profileId ? `Lv.${u.level} <span class="ac-tag is-warn">VIP ${u.vipLevel}</span>` : '<span class="ac-muted">—</span>'}</td>
                  <td style="font-size:12px;line-height:1.45">
                    <span style="color:#ffd85c;font-weight:700">${fmtNum(u.cash)}</span> ·
                    <span style="color:#7ef28e;font-weight:700">${fmtNum(u.gift)}</span> ·
                    <span style="color:#8cd8ff;font-weight:700">${fmtNum(u.golden)}</span>
                  </td>
                  <td>${u.tankCount}</td>
                  <td>
                    ${u.online
                      ? `<span class="ac-tag is-ok">🟢 Online (${fmtDuration(u.currentSessionSec)})</span>`
                      : `<span class="ac-tag">⚪ Offline</span>`}
                    <div class="ac-muted" style="font-size:11px;margin-top:2px">Tổng: ${fmtDuration(u.totalOnlineSec)}${u.loginCount ? ` · ${u.loginCount} lần` : ''}</div>
                  </td>
                  <td>
                    <div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap">
                      <span class="ac-mono" style="font-size:12px">${esc(u.lastIp || '—')}</span>
                      ${u.ipBlocked ? '<span class="ac-tag is-off" style="font-size:10px;padding:1px 6px">🚫 Đã chặn</span>' : ''}
                      ${u.lastIp && !['unknown', '127.0.0.1', '::1'].includes(u.lastIp)
                        ? (u.ipBlocked
                          ? `<button type="button" class="ac-btn is-success is-sm" style="padding:2px 6px;font-size:10.5px" data-u-unban-ip="${esc(u.lastIp)}" title="Bỏ chặn IP ${esc(u.lastIp)}">Bỏ chặn</button>`
                          : `<button type="button" class="ac-btn is-danger is-sm" style="padding:2px 6px;font-size:10.5px" data-u-ban-ip="${esc(u.lastIp)}" data-u-ban-user="${esc(u.username)}" title="Chặn IP ${esc(u.lastIp)}">🚫 Chặn</button>`)
                        : ''}
                    </div>
                    <div class="ac-muted" style="font-size:11px">${u.lastLoginAt ? fmtTime(u.lastLoginAt) : 'Chưa đăng nhập'}</div>
                  </td>
                  <td><span class="ac-tag ${u.deleted ? 'is-off' : 'is-ok'}">${u.deleted ? 'Đã khóa' : 'Hoạt động'}</span></td>
                  <td>
                    <div class="ac-row-actions">
                      ${u.profileId ? `<button class="ac-btn is-primary is-sm" data-u-edit="${esc(u.username)}">Sửa / Ví</button>` : ''}
                      ${u.online ? `<button class="ac-btn is-danger is-sm" data-u-kick="${esc(u.username)}">🚪 Kick</button>` : ''}
                      <button class="ac-btn is-ghost is-sm" data-u-pw="${esc(u.username)}">Đổi MK</button>
                      <button class="ac-btn ${u.deleted ? 'is-success' : 'is-danger'} is-sm" data-u-del="${esc(u.username)}" data-del-next="${u.deleted ? 0 : 1}">${u.deleted ? 'Mở khóa' : 'Khóa'}</button>
                      <button class="ac-btn is-danger is-sm" data-u-hard-del="${esc(u.username)}" title="Xóa vĩnh viễn tài khoản & dữ liệu">🗑 Xóa</button>
                    </div>
                  </td>
                </tr>
              `).join('') || '<tr><td colspan="9" class="ac-muted">Không tìm thấy tài khoản nào.</td></tr>'}
            </tbody>
          </table>
        </div>
        <div class="ac-pagination" id="u-pagination">
          <div class="ac-pagin-info">
            ${total > 0
              ? `Hiển thị <strong>${fmtNum(startIdx)}–${fmtNum(endIdx)}</strong> / <strong>${fmtNum(total)}</strong> tài khoản${(userSearch || userFilter !== 'all') ? ` (lọc từ ${fmtNum(totalAll)})` : ''}`
              : `Không có tài khoản nào${(userSearch || userFilter !== 'all') ? ` khớp bộ lọc (${fmtNum(totalAll)} tổng)` : ''}`}
          </div>
          <div class="ac-pagin-controls">
            <label class="ac-pagin-size">
              <span>Hiển thị</span>
              <select id="u-page-size" class="ac-select ac-pagin-select">
                ${[25, 50, 100].map(sz => `<option value="${sz}"${pageSize === sz ? ' selected' : ''}>${sz} / trang</option>`).join('')}
              </select>
            </label>
            <div class="ac-pagin-btns">
              <button type="button" class="ac-page-btn" data-u-page="1" ${userPage <= 1 ? 'disabled' : ''} title="Trang đầu">«</button>
              <button type="button" class="ac-page-btn" data-u-page="${Math.max(1, userPage - 1)}" ${userPage <= 1 ? 'disabled' : ''} title="Trang trước">‹ Trước</button>
              ${pageItems.map(item => item === '…'
                ? '<span class="ac-page-ellipsis">…</span>'
                : `<button type="button" class="ac-page-btn${item === userPage ? ' is-active' : ''}" data-u-page="${item}" ${item === userPage ? 'aria-current="page"' : ''}>${item}</button>`
              ).join('')}
              <button type="button" class="ac-page-btn" data-u-page="${Math.min(totalPages, userPage + 1)}" ${userPage >= totalPages ? 'disabled' : ''} title="Trang sau">Sau ›</button>
              <button type="button" class="ac-page-btn" data-u-page="${totalPages}" ${userPage >= totalPages ? 'disabled' : ''} title="Trang cuối">»</button>
            </div>
          </div>
        </div>
      </div>
    `;

    const searchInp = document.getElementById('u-search');
    if (keepSearchFocus && searchInp) {
      searchInp.focus();
      if (selStart != null && selEnd != null) {
        try { searchInp.setSelectionRange(selStart, selEnd); } catch {}
      }
    }
    let tmr = null;
    searchInp.oninput = () => {
      userSearch = searchInp.value;
      userPage = 1;
      clearTimeout(tmr);
      tmr = setTimeout(() => renderUsers({ keepSearchFocus: true }), 250);
    };

    const filterSel = document.getElementById('u-filter');
    if (filterSel) {
      filterSel.onchange = () => {
        userFilter = filterSel.value || 'all';
        userPage = 1;
        renderUsers();
      };
    }

    const sizeSel = document.getElementById('u-page-size');
    if (sizeSel) {
      sizeSel.onchange = () => {
        userPageSize = Number(sizeSel.value) || 25;
        userPage = 1;
        renderUsers();
      };
    }

    view.querySelectorAll('[data-u-page]').forEach(btn => {
      btn.onclick = () => {
        const next = Number(btn.dataset.uPage) || 1;
        if (next === userPage) return;
        userPage = next;
        renderUsers();
        const wrap = view.querySelector('.ac-table-wrap');
        if (wrap) wrap.scrollTop = 0;
      };
    });

    document.getElementById('u-starter-btn').onclick = () => setTab('starter');
    const ipBanNavBtn = document.getElementById('u-ipban-btn');
    if (ipBanNavBtn) {
      ipBanNavBtn.onclick = async () => {
        window._scrollToIpBans = true;
        await setTab('online');
      };
    }

    view.querySelectorAll('[data-u-ban-ip]').forEach(btn => {
      btn.onclick = () => openIpBanModal(btn.dataset.uBanIp, `Chặn từ tài khoản ${btn.dataset.uBanUser || ''}`, () => renderUsers());
    });
    view.querySelectorAll('[data-u-unban-ip]').forEach(btn => {
      btn.onclick = async () => {
        const ip = btn.dataset.uUnbanIp;
        if (!confirm(`Bỏ chặn địa chỉ IP "${ip}"?`)) return;
        try {
          const r = await api('/api/admin-center/ip-bans/remove', { ip });
          toast(r.message);
          renderUsers();
        } catch (err) { toast(err.message, true); }
      };
    });

    document.getElementById('u-reg-toggle').onclick = async () => {
      const next = !regOpen;
      try {
        await api('/api/admin-center/system/save', { allowRegister: next });
        toast(next ? 'Đã MỞ đăng ký tài khoản mới!' : 'Đã TẮT đăng ký tài khoản mới!');
        renderUsers();
      } catch (err) { toast(err.message, true); }
    };

    const bulkBtn = document.getElementById('u-bulk-del-btn');
    const selAllBox = document.getElementById('u-sel-all');
    const rowChks = () => Array.from(view.querySelectorAll('.u-row-chk'));
    const syncBulkBtn = () => {
      const checked = rowChks().filter(c => c.checked).map(c => c.dataset.uChk);
      bulkBtn.disabled = checked.length === 0;
      bulkBtn.textContent = `🗑 Xóa đã chọn (${checked.length})`;
      if (selAllBox) {
        const all = rowChks();
        selAllBox.checked = all.length > 0 && checked.length === all.length;
        selAllBox.indeterminate = checked.length > 0 && checked.length < all.length;
      }
    };
    if (selAllBox) {
      selAllBox.onchange = () => {
        for (const c of rowChks()) c.checked = selAllBox.checked;
        syncBulkBtn();
      };
    }
    rowChks().forEach(c => { c.onchange = syncBulkBtn; });
    bulkBtn.onclick = async () => {
      const selected = rowChks().filter(c => c.checked).map(c => c.dataset.uChk);
      if (!selected.length) return;
      if (!confirm(`⚠️ XÓA VĨNH VIỄN ${selected.length} tài khoản đã chọn?\n\nDanh sách: ${selected.slice(0, 8).join(', ')}${selected.length > 8 ? ` (+${selected.length - 8} nữa)` : ''}\n\nKhông thể khôi phục sau khi xóa!`)) return;
      try {
        const r = await api('/api/admin-center/users/bulk-delete', { usernames: selected });
        toast(r.message);
        renderUsers();
      } catch (err) { toast(err.message, true); }
    };
    const bulkDateBtn = document.getElementById('u-bulk-date-btn');
    if (bulkDateBtn) {
      bulkDateBtn.onclick = () => {
        const fmtDateInput = daysAgo => {
          const dt = new Date(Date.now() - daysAgo * 86400000);
          return dt.toISOString().slice(0, 10);
        };
        const fmtTs = ts => ts ? new Date(ts * 1000).toLocaleString('vi-VN') : 'Chưa từng online';
        openModal('🧹 Xóa Hàng Loạt Tài Khoản Theo Ngày Online Cuối', `
          <div style="display:flex;flex-direction:column;gap:12px">
            <div class="ac-form-grid">
              <div class="ac-field">
                <label>Xóa tài khoản có lần Online cuối TRƯỚC ngày</label>
                <input type="date" id="bd-date" class="ac-input" value="${fmtDateInput(30)}">
              </div>
              <div class="ac-field">
                <label>Chọn nhanh mốc thời gian</label>
                <div style="display:flex;gap:6px;flex-wrap:wrap">
                  <button type="button" class="ac-btn is-ghost is-sm" data-bd-days="7">7 ngày</button>
                  <button type="button" class="ac-btn is-ghost is-sm" data-bd-days="14">14 ngày</button>
                  <button type="button" class="ac-btn is-ghost is-sm" data-bd-days="30">30 ngày</button>
                  <button type="button" class="ac-btn is-ghost is-sm" data-bd-days="60">60 ngày</button>
                </div>
              </div>
            </div>
            <label style="display:flex;align-items:center;gap:8px;font-size:13px;cursor:pointer">
              <input type="checkbox" id="bd-never" checked>
              <span>Bao gồm tài khoản chưa từng đăng nhập (tạo trước ngày chọn)</span>
            </label>
            <div style="font-size:12px;color:#94a3b8">
              🛡️ An toàn: Các tài khoản đang <b>Online</b> sẽ tự động được bỏ qua. Hãy bấm <b>Xem trước danh sách</b> trước khi xóa.
            </div>
            <div style="display:flex;gap:8px;align-items:center">
              <button type="button" class="ac-btn is-accent" id="bd-preview-btn">🔍 Xem trước danh sách</button>
              <button type="button" class="ac-btn is-danger" id="bd-exec-btn" disabled>🗑 Xóa vĩnh viễn (0 tài khoản)</button>
            </div>
            <div id="bd-preview-box" style="max-height:260px;overflow:auto;border:1px solid rgba(148,163,184,0.2);border-radius:8px;padding:8px;display:none"></div>
          </div>
        `);
        const dateEl = document.getElementById('bd-date');
        const neverEl = document.getElementById('bd-never');
        const previewBtn = document.getElementById('bd-preview-btn');
        const execBtn = document.getElementById('bd-exec-btn');
        const box = document.getElementById('bd-preview-box');
        let lastPreviewCount = 0;

        document.querySelectorAll('[data-bd-days]').forEach(b => {
          b.onclick = () => {
            dateEl.value = fmtDateInput(Number(b.dataset.bdDays));
            execBtn.disabled = true;
            execBtn.textContent = '🗑 Xóa vĩnh viễn (0 tài khoản)';
            box.style.display = 'none';
          };
        });
        dateEl.onchange = neverEl.onchange = () => {
          execBtn.disabled = true;
          execBtn.textContent = '🗑 Xóa vĩnh viễn (0 tài khoản)';
        };
        previewBtn.onclick = async () => {
          const beforeDate = dateEl.value;
          if (!beforeDate) return toast('Vui lòng chọn ngày mốc.', true);
          previewBtn.disabled = true;
          try {
            const r = await api('/api/admin-center/users/bulk-delete-by-date', {
              beforeDate,
              includeNeverOnline: neverEl.checked,
              dryRun: true,
            });
            lastPreviewCount = Number(r.count || 0);
            execBtn.disabled = lastPreviewCount === 0;
            execBtn.textContent = `🗑 Xóa vĩnh viễn (${fmtNum(lastPreviewCount)} tài khoản)`;
            box.style.display = 'block';
            if (lastPreviewCount === 0) {
              box.innerHTML = `<div style="padding:10px;color:#94a3b8;text-align:center">Không tìm thấy tài khoản nào không hoạt động trước ngày <b>${esc(beforeDate)}</b>.</div>`;
            } else {
              const rows = (r.sample || []).map(u => `
                <tr>
                  <td><b>${esc(u.username)}</b></td>
                  <td>${esc(u.name || '(Chưa tạo)')}</td>
                  <td>Lv.${u.level || 0}</td>
                  <td>${esc(fmtTs(u.lastOnlineAt))}</td>
                  <td>${esc(fmtTs(u.created))}</td>
                </tr>
              `).join('');
              box.innerHTML = `
                <div style="margin-bottom:6px;font-size:13px">Tìm thấy <b>${fmtNum(lastPreviewCount)}</b> tài khoản khớp điều kiện${lastPreviewCount > (r.sample || []).length ? ` (hiển thị ${(r.sample || []).length} tài khoản đầu)` : ''}:</div>
                <table class="ac-table" style="font-size:12px">
                  <thead><tr><th>Username</th><th>Nhân vật</th><th>Cấp</th><th>Online cuối</th><th>Ngày tạo</th></tr></thead>
                  <tbody>${rows}</tbody>
                </table>
              `;
            }
          } catch (err) {
            toast(err.message, true);
          } finally {
            previewBtn.disabled = false;
          }
        };
        execBtn.onclick = async () => {
          const beforeDate = dateEl.value;
          if (!beforeDate || lastPreviewCount <= 0) return;
          if (!confirm(`⚠️ XÓA VĨNH VIỄN ${lastPreviewCount} tài khoản không hoạt động trước ngày ${beforeDate}?\n\nToàn bộ nhân vật, túi đồ, lịch sử và dữ liệu của các tài khoản này sẽ bị xóa vĩnh viễn và KHÔNG THỂ KHÔI PHỤC!`)) return;
          execBtn.disabled = true;
          try {
            const r = await api('/api/admin-center/users/bulk-delete-by-date', {
              beforeDate,
              includeNeverOnline: neverEl.checked,
              dryRun: false,
            });
            toast(r.message);
            closeModal();
            renderUsers();
          } catch (err) {
            toast(err.message, true);
            execBtn.disabled = false;
          }
        };
      };
    }
    view.querySelectorAll('[data-u-kick]').forEach(btn => {
      btn.onclick = async () => {
        const uname = btn.dataset.uKick;
        if (!confirm(`Ngắt kết nối (Kick) người chơi "${uname}" khỏi máy chủ?`)) return;
        try {
          const r = await api('/api/admin-center/online/kick', { username: uname });
          toast(r.message);
          renderUsers();
        } catch (err) { toast(err.message, true); }
      };
    });

    document.getElementById('u-create-btn').onclick = () => {
      openModal('Tạo Tài Khoản Mới', `
        <form id="f-create-user" class="ac-form-grid">
          <div class="ac-field"><label>Tên đăng nhập (3–32 ký tự)</label><input class="ac-input" name="username" required minlength="3" maxlength="32"></div>
          <div class="ac-field"><label>Mật khẩu (tối thiểu 4 ký tự)</label><input class="ac-input" name="password" type="password" required minlength="4" maxlength="128"></div>
          <div class="ac-field is-full"><button type="submit" class="ac-btn is-accent">Tạo tài khoản</button></div>
        </form>
      `);
      document.getElementById('f-create-user').onsubmit = async e => {
        e.preventDefault();
        const fd = new FormData(e.target);
        try {
          const r = await api('/api/admin-center/user/create', { username: fd.get('username'), password: fd.get('password') });
          toast(r.message);
          closeModal();
          renderUsers();
        } catch (err) { toast(err.message, true); }
      };
    };

    view.querySelectorAll('[data-u-pw]').forEach(btn => {
      btn.onclick = () => {
        const uname = btn.dataset.uPw;
        openModal(`Đổi Mật Khẩu · ${uname}`, `
          <form id="f-pw" class="ac-form-grid">
            <div class="ac-field is-full"><label>Mật khẩu mới cho <strong>${esc(uname)}</strong></label><input class="ac-input" name="password" type="password" required minlength="4" maxlength="128"></div>
            <div class="ac-field is-full"><button type="submit" class="ac-btn is-primary">Cập nhật mật khẩu</button></div>
          </form>
        `);
        document.getElementById('f-pw').onsubmit = async e => {
          e.preventDefault();
          try {
            const r = await api('/api/admin-center/user/password', { username: uname, password: new FormData(e.target).get('password') });
            toast(r.message);
            closeModal();
          } catch (err) { toast(err.message, true); }
        };
      };
    });

    view.querySelectorAll('[data-u-del]').forEach(btn => {
      btn.onclick = async () => {
        const uname = btn.dataset.uDel;
        const next = btn.dataset.delNext === '1';
        if (!confirm(`${next ? 'Khóa (xóa mềm)' : 'Khôi phục'} tài khoản "${uname}"?`)) return;
        try {
          const r = await api('/api/admin-center/user/toggle-delete', { username: uname, deleted: next });
          toast(r.message);
          renderUsers();
        } catch (err) { toast(err.message, true); }
      };
    });

    view.querySelectorAll('[data-u-hard-del]').forEach(btn => {
      btn.onclick = async () => {
        const uname = btn.dataset.uHardDel;
        if (!confirm(`⚠️ XÓA VĨNH VIỄN tài khoản "${uname}"?\n\nToàn bộ nhân vật, Gara Tank, Túi đồ và phiên đăng nhập sẽ bị xóa hoàn toàn và không thể khôi phục!`)) return;
        try {
          const r = await api('/api/admin-center/user/delete', { username: uname });
          toast(r.message);
          renderUsers();
        } catch (err) { toast(err.message, true); }
      };
    });

    view.querySelectorAll('[data-u-edit]').forEach(btn => {
      btn.onclick = async () => {
        const uname = btn.dataset.uEdit;
        try {
          const { user } = await api(`/api/admin-center/user?username=${encodeURIComponent(uname)}`);
          openModal(`Hồ Sơ Nhân Vật · ${user.username} (#${user.profileId})`, `
            <form id="f-edit-prof" class="ac-form-grid">
              <div class="ac-field"><label>Tên nhân vật</label><input class="ac-input" name="name" value="${esc(user.name)}" required></div>
              <div class="ac-field"><label>Cấp (1–100)</label><input class="ac-input" name="level" type="number" min="1" max="100" value="${user.level}"></div>
              <div class="ac-field"><label>Cấp VIP (0–12)</label><input class="ac-input" name="vipLevel" type="number" min="0" max="12" value="${user.vipLevel}"></div>
              <div class="ac-field"><label>Điểm Xếp Hạng (Elo)</label><input class="ac-input" name="elo" type="number" min="1000" max="32767" value="${user.elo}"></div>
              <div class="ac-field"><label>Xu (Cash)</label><input class="ac-input" name="cash" type="number" min="0" value="${user.cash}"></div>
              <div class="ac-field"><label>Xu Khóa (Gift)</label><input class="ac-input" name="gift" type="number" min="0" value="${user.gift}"></div>
              <div class="ac-field"><label>Bạc (Golden)</label><input class="ac-input" name="golden" type="number" min="0" value="${user.golden}"></div>
              <div class="ac-field"><label>Sao Quân Hàm</label><input class="ac-input" name="militaryStar" type="number" min="0" value="${user.militaryStar}"></div>
              <div class="ac-field is-full" style="display:flex;flex-direction:row;gap:10px">
                <button type="submit" class="ac-btn is-accent">💾 Lưu Thay Đổi</button>
                <button type="button" class="ac-btn is-primary" id="btn-quick-mail">✉️ Gửi Thư Quà Cho Người Này</button>
              </div>
            </form>
            <div>
              <strong>Gara Tank (${user.tanks.length} tank · ${user.unclaimedMail} thư chưa nhận)</strong>
              <div class="ac-table-wrap" style="max-height:180px;margin-top:8px">
                <table class="ac-table">
                  <thead><tr><th>Tank ID</th><th>Tên Tank</th><th>Cấp</th><th>Skin ID</th></tr></thead>
                  <tbody>
                    ${user.tanks.map(t => `<tr><td class="ac-mono">${t.tankId}</td><td><strong>${esc(t.name)}</strong></td><td>Lv.${t.level}</td><td class="ac-mono">${t.skinId || '—'}</td></tr>`).join('') || '<tr><td colspan="4" class="ac-muted">Chưa có tank.</td></tr>'}
                  </tbody>
                </table>
              </div>
            </div>
            <div style="margin-top:14px">
              <strong>Theo Dõi IP &amp; Thời Gian Online</strong>
              <div class="ac-muted" style="font-size:12px;margin:6px 0">
                Trạng thái: ${user.online ? `<span class="ac-tag is-ok">🟢 Online (${fmtDuration(user.currentSessionSec)})</span>` : '<span class="ac-tag">⚪ Offline</span>'}
                · Tổng online: <strong>${fmtDuration(user.totalOnlineSec)}</strong>
                · Đăng nhập: <strong>${user.loginCount || 0} lần</strong>
                · IP gần nhất: <span class="ac-mono">${esc(user.lastIp || '—')}</span>
              </div>
              <div class="ac-table-wrap" style="max-height:140px">
                <table class="ac-table">
                  <thead><tr><th>Địa chỉ IP</th><th>Thời điểm đăng nhập</th></tr></thead>
                  <tbody>
                    ${(user.ipHistory || []).map(h => `<tr><td class="ac-mono">${esc(h.ip)}</td><td class="ac-muted">${fmtTime(h.at)}</td></tr>`).join('') || '<tr><td colspan="2" class="ac-muted">Chưa có lịch sử đăng nhập.</td></tr>'}
                  </tbody>
                </table>
              </div>
            </div>
          `);
          document.getElementById('btn-quick-mail').onclick = () => {
            closeModal();
            window._prefillMailProfile = user.profileId;
            setTab('mail');
          };
          document.getElementById('f-edit-prof').onsubmit = async e => {
            e.preventDefault();
            const fd = new FormData(e.target);
            try {
              const r = await api('/api/admin-center/user/edit-profile', {
                username: user.username,
                name: fd.get('name'),
                level: Number(fd.get('level')),
                vipLevel: Number(fd.get('vipLevel')),
                elo: Number(fd.get('elo')),
                militaryStar: Number(fd.get('militaryStar')),
                cash: Number(fd.get('cash')),
                gift: Number(fd.get('gift')),
                golden: Number(fd.get('golden')),
              });
              toast(r.message);
              closeModal();
              renderUsers();
            } catch (err) { toast(err.message, true); }
          };
        } catch (err) { toast(err.message, true); }
      };
    });
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 2B. NEW-ACCOUNT STARTER MANAGER (VISUAL TANK/ITEM PICKER & QUICK LEVEL)
  // ═════════════════════════════════════════════════════════════════════════
  async function renderStarter() {
    const d = await api('/api/admin-center/starter');
    const cfg = JSON.parse(JSON.stringify(d.config || {}));
    cfg.tanks = Array.isArray(cfg.tanks) ? cfg.tanks : [];
    cfg.skins = Array.isArray(cfg.skins) ? cfg.skins.map(Number).filter(Boolean) : [];
    cfg.items = Array.isArray(cfg.items) ? cfg.items : [];
    const allTanks = d.tanks || [];
    const allSkins = d.skins || [];
    const allItems = d.items || [];
    const tankById = new Map(allTanks.map(t => [Number(t.id), t]));
    const skinById = new Map(allSkins.map(s => [Number(s.id), s]));
    const itemById = new Map(allItems.map(it => [Number(it.id), it]));

    let pickTankLv = 6;
    let pickTankStr = 0;
    let pickItemQty = 10;
    let tankQuery = '';
    let skinQuery = '';
    let itemQuery = '';

    const readFormState = () => {
      const f = document.getElementById('f-starter-cfg');
      if (!f) return cfg;
      cfg.characterLevel = Math.max(1, Math.min(100, Number(f.querySelector('[name="characterLevel"]')?.value || 36)));
      cfg.vipLevel = Math.max(0, Math.min(15, Number(f.querySelector('[name="vipLevel"]')?.value || 6)));
      cfg.cash = Number(f.querySelector('[name="cash"]')?.value ?? -1);
      cfg.golden = Number(f.querySelector('[name="golden"]')?.value ?? -1);
      cfg.gift = Number(f.querySelector('[name="gift"]')?.value ?? -1);
      cfg.tankMode = f.querySelector('[name="tankMode"]')?.value === 'custom' ? 'custom' : 'seed';
      const sm = f.querySelector('[name="skinMode"]')?.value || 'seed';
      cfg.skinMode = ['seed', 'custom', 'none'].includes(sm) ? sm : 'seed';
      cfg.defaultTankLevel = Math.max(0, Math.min(6, Number(f.querySelector('[name="defaultTankLevel"]')?.value || 0)));
      return cfg;
    };

    view.innerHTML = `
      <div class="ac-grid-2">
        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>🎁 Cấu Hình Khởi Đầu Mặc Định (Tài Khoản Mới)</h2>
            <span id="st-enabled-tag" class="ac-tag ${cfg.enabled ? 'is-ok' : 'is-off'}">${cfg.enabled ? 'ĐANG ÁP DỤNG' : 'CHƯA BẬT'}</span>
          </div>
          <p class="ac-muted" style="font-size:12.5px;margin-top:0">
            Khi bật, mọi tài khoản mới đăng ký (qua game hoặc Admin) sẽ tự động nhận Cấp độ, VIP, Tiền tệ, Tank và Vật phẩm bên dưới.
          </p>
          <form id="f-starter-cfg" class="ac-form-grid">
            <div class="ac-field is-full">
              <button type="button" id="st-enabled-switch" class="st-toggle-bar${cfg.enabled ? ' is-on' : ''}">
                <span class="st-toggle-pill">${cfg.enabled ? '● ĐANG BẬT' : '○ ĐANG TẮT'}</span>
                <span class="st-toggle-text">Áp dụng cấu hình này cho tất cả tài khoản mới đăng ký (bấm để Bật / Tắt ngay)</span>
              </button>
            </div>
            <div class="ac-field">
              <label>Cấp nhân vật (1–100)</label>
              <input class="ac-input" name="characterLevel" type="number" min="1" max="100" value="${cfg.characterLevel ?? 36}">
            </div>
            <div class="ac-field">
              <label>Cấp VIP (0–15)</label>
              <input class="ac-input" name="vipLevel" type="number" min="0" max="15" value="${cfg.vipLevel ?? 6}">
            </div>
            <div class="ac-field">
              <label>Xu (Cash, -1 = mặc định)</label>
              <input class="ac-input" name="cash" type="number" min="-1" max="2000000000" value="${cfg.cash ?? -1}">
            </div>
            <div class="ac-field">
              <label>Bạc (Golden, -1 = mặc định)</label>
              <input class="ac-input" name="golden" type="number" min="-1" max="2000000000" value="${cfg.golden ?? -1}">
            </div>
            <div class="ac-field">
              <label>Xu Khóa (Gift, -1 = mặc định)</label>
              <input class="ac-input" name="gift" type="number" min="-1" max="2000000000" value="${cfg.gift ?? -1}">
            </div>
            <div class="ac-field">
              <label>Chế độ cấp Tank</label>
              <select class="ac-select" name="tankMode">
                <option value="seed" ${cfg.tankMode !== 'custom' ? 'selected' : ''}>Giữ Tank mặc định + thêm Tank chọn</option>
                <option value="custom" ${cfg.tankMode === 'custom' ? 'selected' : ''}>Chỉ cấp đúng danh sách Tank bên dưới</option>
              </select>
            </div>
            <div class="ac-field">
              <label>Chế độ cấp Skin Tank</label>
              <select class="ac-select" name="skinMode">
                <option value="seed" ${(cfg.skinMode || 'seed') === 'seed' ? 'selected' : ''}>Giữ toàn bộ Skin mặc định + thêm Skin chọn</option>
                <option value="custom" ${cfg.skinMode === 'custom' ? 'selected' : ''}>Chỉ cấp đúng danh sách Skin bên dưới</option>
                <option value="none" ${cfg.skinMode === 'none' ? 'selected' : ''}>Không cấp Skin nào (tài khoản trắng Skin)</option>
              </select>
            </div>
            <div class="ac-field">
              <label>Ép cấp Tank mặc định (0 = giữ nguyên)</label>
              <input class="ac-input" name="defaultTankLevel" type="number" min="0" max="6" value="${cfg.defaultTankLevel ?? 0}">
            </div>
            <div class="ac-field is-full">
              <button type="submit" class="ac-btn is-accent">💾 Lưu Cấu Hình Mặc Định</button>
            </div>
          </form>
        </div>

        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>✨ Tạo Nhanh Tài Khoản Mới Với Cấu Hình Này</h2>
          </div>
          <p class="ac-muted" style="font-size:12.5px;margin-top:0">
            Tạo tài khoản và khởi tạo nhân vật <strong>ngay lập tức</strong> bằng toàn bộ Cấp độ, VIP, Tiền tệ, Tank và Vật phẩm đang chọn ở trang này (kể cả khi chưa bật áp dụng mặc định cho người ngoài).
          </p>
          <form id="f-starter-create" class="ac-form-grid">
            <div class="ac-field">
              <label>Tên đăng nhập (3–32 ký tự)</label>
              <input class="ac-input" name="username" required minlength="3" maxlength="32" placeholder="vd: vipplayer01">
            </div>
            <div class="ac-field">
              <label>Mật khẩu (tối thiểu 4 ký tự)</label>
              <input class="ac-input" name="password" type="password" required minlength="4" maxlength="128" placeholder="Nhập mật khẩu">
            </div>
            <div class="ac-field is-full">
              <button type="submit" class="ac-btn is-primary">🚀 Tạo Tài Khoản &amp; Cấp Đồ Ngay</button>
            </div>
          </form>
        </div>
      </div>

      <div class="ac-grid-2" style="margin-top:16px">
        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>🚜 Chọn Nhanh Tank Khởi Đầu (<span id="st-tank-count">${cfg.tanks.length}</span>)</h2>
            <div class="ac-row-actions">
              <button type="button" class="ac-btn is-primary is-sm" id="st-tank-add-all">✅ Chọn tất cả đang lọc</button>
              <button type="button" class="ac-btn is-danger is-sm" id="st-tank-clear">🗑 Bỏ hết</button>
            </div>
          </div>

          <div class="st-pill-bar" id="st-pick-lv-bar">
            <span class="st-pill-lbl">Cấp khi bấm chọn:</span>
            ${[1, 2, 3, 4, 5, 6].map(lv => `<button type="button" class="st-lv-pill${lv === pickTankLv ? ' is-active' : ''}" data-pick-lv="${lv}">Lv.${lv}</button>`).join('')}
            <span class="st-pill-lbl" style="margin-left:6px">CH:</span>
            ${[0, 3, 5, 9].map(st => `<button type="button" class="st-lv-pill${st === pickTankStr ? ' is-active' : ''}" data-pick-str="${st}">+${st}</button>`).join('')}
          </div>

          <div class="st-pill-bar" id="st-bulk-lv-bar">
            <span class="st-pill-lbl">⚡ Đặt nhanh cấp cho TẤT CẢ Tank đã chọn:</span>
            ${[1, 2, 3, 4, 5, 6].map(lv => `<button type="button" class="st-lv-pill is-gold" data-all-lv="${lv}">Tất cả Lv.${lv}</button>`).join('')}
          </div>

          <div class="ac-toolbar" style="margin-bottom:8px">
            <input type="search" id="st-tank-search" class="ac-input" style="flex:1" placeholder="🔍 Tìm nhanh tên hoặc ID Tank… (bấm trực tiếp vào hình Tank để chọn / bỏ chọn)">
          </div>

          <div class="st-asset-grid" id="st-tank-grid"></div>
          <div class="st-sel-list" id="st-tank-selected"></div>
        </div>

        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>🎒 Chọn Nhanh Vật Phẩm Khởi Đầu (<span id="st-item-count">${cfg.items.length}</span>)</h2>
            <button type="button" class="ac-btn is-danger is-sm" id="st-item-clear">🗑 Xóa hết</button>
          </div>

          <div class="st-pill-bar" id="st-item-qty-bar">
            <span class="st-pill-lbl">SL mỗi lần bấm:</span>
            ${[1, 5, 10, 50, 100].map(q => `<button type="button" class="st-lv-pill${q === pickItemQty ? ' is-active' : ''}" data-pick-qty="${q}">×${q}</button>`).join('')}
            <input type="number" id="st-item-qty-custom" class="ac-input" style="width:76px;padding:4px 8px;font-size:12px" min="1" max="99999" value="${pickItemQty}" title="Số lượng tùy chỉnh">
          </div>

          <div class="ac-toolbar" style="margin-bottom:8px">
            <input type="search" id="st-item-search" class="ac-input" style="flex:1" placeholder="🔍 Tìm nhanh tên hoặc ID vật phẩm… (bấm vào hình để thêm nhanh)">
          </div>

          <div class="st-asset-grid" id="st-item-grid"></div>
          <div class="st-sel-list" id="st-item-selected"></div>
        </div>
      </div>

      <div class="ac-panel" style="margin-top:16px">
        <div class="ac-panel-head">
          <h2>🎨 Quản Lý Skin Tank Khởi Đầu (<span id="st-skin-count">${cfg.skins.length}</span> / ${allSkins.length} skin)</h2>
          <div class="ac-row-actions">
            <button type="button" class="ac-btn is-accent is-sm" id="st-skin-match-tanks">⚡ Chọn Skin của các Tank đã chọn</button>
            <button type="button" class="ac-btn is-primary is-sm" id="st-skin-add-all">✅ Chọn tất cả đang lọc</button>
            <button type="button" class="ac-btn is-danger is-sm" id="st-skin-clear">🗑 Bỏ hết</button>
          </div>
        </div>
        <div class="ac-toolbar" style="margin-bottom:8px">
          <input type="search" id="st-skin-search" class="ac-input" style="flex:1" placeholder="🔍 Tìm nhanh tên Skin, tên Tank hoặc ID Skin… (bấm vào hình để chọn / bỏ chọn)">
        </div>
        <div class="st-asset-grid" id="st-skin-grid" style="max-height:330px"></div>
        <div class="st-sel-list" id="st-skin-selected"></div>
      </div>
    `;

    const tankGridEl = document.getElementById('st-tank-grid');
    const tankSelEl = document.getElementById('st-tank-selected');
    const tankCountEl = document.getElementById('st-tank-count');
    const itemGridEl = document.getElementById('st-item-grid');
    const itemSelEl = document.getElementById('st-item-selected');
    const itemCountEl = document.getElementById('st-item-count');
    const skinGridEl = document.getElementById('st-skin-grid');
    const skinSelEl = document.getElementById('st-skin-selected');
    const skinCountEl = document.getElementById('st-skin-count');

    const getFilteredTanks = () => {
      const q = tankQuery.trim().toLowerCase();
      return q ? allTanks.filter(t => t.name.toLowerCase().includes(q) || String(t.id).includes(q)) : allTanks;
    };

    const getFilteredSkins = () => {
      const q = skinQuery.trim().toLowerCase();
      const list = q
        ? allSkins.filter(s => s.name.toLowerCase().includes(q) || (s.tankName || '').toLowerCase().includes(q) || String(s.id).includes(q))
        : allSkins;
      return list.slice(0, 180);
    };

    const getFilteredItems = () => {
      const q = itemQuery.trim().toLowerCase();
      const list = q ? allItems.filter(it => it.name.toLowerCase().includes(q) || String(it.id).includes(q)) : allItems;
      return list.slice(0, 120);
    };

    const renderTankPanels = () => {
      const selectedMap = new Map(cfg.tanks.map(t => [Number(t.tankId), t]));
      tankCountEl.textContent = String(cfg.tanks.length);
      const list = getFilteredTanks();
      tankGridEl.innerHTML = list.map(t => {
        const picked = selectedMap.get(Number(t.id));
        return `
          <div class="st-card${picked ? ' is-selected' : ''}" data-tog-tank="${t.id}" title="Bấm để ${picked ? 'bỏ chọn' : `thêm (Lv.${pickTankLv} +${pickTankStr})`}">
            ${picked ? `<span class="st-card-badge">Lv.${picked.level}${picked.strengthenLevel ? ` +${picked.strengthenLevel}` : ''}</span>` : ''}
            <img class="st-card-img" src="${esc(t.icon || '')}" alt="" loading="lazy">
            <div class="st-card-name">${esc(t.name)}</div>
            <div class="st-card-id">#${t.id}</div>
          </div>
        `;
      }).join('') || '<div class="ac-muted" style="padding:12px">Không tìm thấy Tank phù hợp.</div>';

      tankSelEl.innerHTML = cfg.tanks.map((t, idx) => {
        const meta = tankById.get(Number(t.tankId)) || { name: `Tank #${t.tankId}`, icon: '' };
        return `
          <div class="st-sel-row">
            <img class="st-sel-thumb" src="${esc(meta.icon || '')}" alt="" loading="lazy">
            <div class="st-sel-info">
              <strong>${esc(meta.name)}</strong>
              <span class="ac-mono">#${t.tankId}</span>
            </div>
            <div class="st-mini-lvs" title="Chọn nhanh cấp Tank">
              ${[1, 2, 3, 4, 5, 6].map(lv => `<button type="button" class="st-mini-lv${Number(t.level) === lv ? ' is-on' : ''}" data-set-tlv="${idx}:${lv}">${lv}</button>`).join('')}
            </div>
            <select class="ac-select st-mini-str" data-set-tstr="${idx}" title="Cấp cường hóa">
              ${[0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map(s => `<option value="${s}" ${Number(t.strengthenLevel || 0) === s ? 'selected' : ''}>+${s}</option>`).join('')}
            </select>
            <button type="button" class="ac-btn is-danger is-sm" data-del-tank="${idx}" title="Xóa Tank này">✕</button>
          </div>
        `;
      }).join('') || '<div class="ac-muted" style="font-size:12px;padding:6px 2px">Chưa chọn Tank nào. Bấm trực tiếp vào hình Tank ở trên để thêm siêu nhanh!</div>';
    };

    const renderItemPanels = () => {
      const selectedMap = new Map(cfg.items.map(it => [Number(it.itemId), it]));
      itemCountEl.textContent = String(cfg.items.length);
      const list = getFilteredItems();
      itemGridEl.innerHTML = list.map(it => {
        const picked = selectedMap.get(Number(it.id));
        return `
          <div class="st-card${picked ? ' is-selected' : ''}" data-add-item="${it.id}" title="Bấm để thêm +${pickItemQty}">
            ${picked ? `<span class="st-card-badge">×${fmtNum(picked.count)}</span>` : ''}
            <img class="st-card-img" src="${esc(it.icon || '')}" alt="" loading="lazy">
            <div class="st-card-name">${esc(it.name)}</div>
            <div class="st-card-id">#${it.id}</div>
          </div>
        `;
      }).join('') || '<div class="ac-muted" style="padding:12px">Không tìm thấy vật phẩm phù hợp.</div>';

      itemSelEl.innerHTML = cfg.items.map((it, idx) => {
        const meta = itemById.get(Number(it.itemId)) || { name: `Item #${it.itemId}`, icon: '' };
        return `
          <div class="st-sel-row">
            <img class="st-sel-thumb" src="${esc(meta.icon || '')}" alt="" loading="lazy">
            <div class="st-sel-info">
              <strong>${esc(meta.name)}</strong>
              <span class="ac-mono">#${it.itemId}</span>
            </div>
            <input type="number" class="ac-input" style="width:84px;padding:4px 8px;font-size:12px" min="1" max="99999" value="${it.count}" data-set-icnt="${idx}">
            <button type="button" class="ac-btn is-danger is-sm" data-del-item="${idx}" title="Xóa vật phẩm">✕</button>
          </div>
        `;
      }).join('') || '<div class="ac-muted" style="font-size:12px;padding:6px 2px">Chưa chọn vật phẩm nào. Bấm vào hình vật phẩm ở trên để thêm!</div>';
    };

    // Delegated instant click handlers (no full re-render, zero lag!)
    tankGridEl.onclick = e => {
      const card = e.target.closest('[data-tog-tank]');
      if (!card) return;
      const tid = Number(card.dataset.togTank);
      const idx = cfg.tanks.findIndex(t => Number(t.tankId) === tid);
      if (idx >= 0) cfg.tanks.splice(idx, 1);
      else cfg.tanks.push({ tankId: tid, level: pickTankLv, strengthenLevel: pickTankStr });
      renderTankPanels();
    };

    tankSelEl.onclick = e => {
      const lvBtn = e.target.closest('[data-set-tlv]');
      if (lvBtn) {
        const [idx, lv] = lvBtn.dataset.setTlv.split(':').map(Number);
        if (cfg.tanks[idx]) { cfg.tanks[idx].level = lv; renderTankPanels(); }
        return;
      }
      const delBtn = e.target.closest('[data-del-tank]');
      if (delBtn) {
        cfg.tanks.splice(Number(delBtn.dataset.delTank), 1);
        renderTankPanels();
      }
    };
    tankSelEl.onchange = e => {
      const sel = e.target.closest('[data-set-tstr]');
      if (!sel) return;
      const idx = Number(sel.dataset.setTstr);
      if (cfg.tanks[idx]) { cfg.tanks[idx].strengthenLevel = Number(sel.value || 0); renderTankPanels(); }
    };

    itemGridEl.onclick = e => {
      const card = e.target.closest('[data-add-item]');
      if (!card) return;
      const iid = Number(card.dataset.addItem);
      const existing = cfg.items.find(it => Number(it.itemId) === iid);
      if (existing) existing.count = Math.min(99999, Number(existing.count || 0) + pickItemQty);
      else cfg.items.push({ itemId: iid, count: pickItemQty });
      renderItemPanels();
    };

    itemSelEl.onclick = e => {
      const delBtn = e.target.closest('[data-del-item]');
      if (!delBtn) return;
      cfg.items.splice(Number(delBtn.dataset.delItem), 1);
      renderItemPanels();
    };
    itemSelEl.onchange = e => {
      const inp = e.target.closest('[data-set-icnt]');
      if (!inp) return;
      const idx = Number(inp.dataset.setIcnt);
      if (cfg.items[idx]) {
        cfg.items[idx].count = Math.max(1, Math.min(99999, Number(inp.value || 1)));
        renderItemPanels();
      }
    };

    document.getElementById('st-pick-lv-bar').onclick = e => {
      const lvBtn = e.target.closest('[data-pick-lv]');
      if (lvBtn) {
        pickTankLv = Number(lvBtn.dataset.pickLv);
        document.querySelectorAll('#st-pick-lv-bar [data-pick-lv]').forEach(b => b.classList.toggle('is-active', Number(b.dataset.pickLv) === pickTankLv));
        return;
      }
      const strBtn = e.target.closest('[data-pick-str]');
      if (strBtn) {
        pickTankStr = Number(strBtn.dataset.pickStr);
        document.querySelectorAll('#st-pick-lv-bar [data-pick-str]').forEach(b => b.classList.toggle('is-active', Number(b.dataset.pickStr) === pickTankStr));
      }
    };

    document.getElementById('st-bulk-lv-bar').onclick = e => {
      const btn = e.target.closest('[data-all-lv]');
      if (!btn) return;
      const lv = Number(btn.dataset.allLv);
      if (!cfg.tanks.length) return toast('Chưa có Tank nào trong danh sách để đặt cấp.', true);
      for (const t of cfg.tanks) t.level = lv;
      renderTankPanels();
      toast(`Đã đặt tất cả ${cfg.tanks.length} Tank thành Lv.${lv}!`);
    };

    document.getElementById('st-tank-add-all').onclick = () => {
      const list = getFilteredTanks();
      const have = new Set(cfg.tanks.map(t => Number(t.tankId)));
      let added = 0;
      for (const t of list) {
        if (!have.has(Number(t.id))) {
          cfg.tanks.push({ tankId: Number(t.id), level: pickTankLv, strengthenLevel: pickTankStr });
          have.add(Number(t.id));
          added++;
        }
      }
      renderTankPanels();
      toast(added ? `Đã thêm nhanh ${added} Tank (Lv.${pickTankLv} +${pickTankStr})!` : 'Tất cả Tank đang lọc đã có trong danh sách.');
    };
    document.getElementById('st-tank-clear').onclick = () => {
      if (!cfg.tanks.length) return;
      cfg.tanks = [];
      renderTankPanels();
    };

    document.getElementById('st-item-qty-bar').onclick = e => {
      const btn = e.target.closest('[data-pick-qty]');
      if (!btn) return;
      pickItemQty = Number(btn.dataset.pickQty);
      document.getElementById('st-item-qty-custom').value = String(pickItemQty);
      document.querySelectorAll('#st-item-qty-bar [data-pick-qty]').forEach(b => b.classList.toggle('is-active', Number(b.dataset.pickQty) === pickItemQty));
    };
    document.getElementById('st-item-qty-custom').oninput = e => {
      pickItemQty = Math.max(1, Math.min(99999, Number(e.target.value || 1)));
      document.querySelectorAll('#st-item-qty-bar [data-pick-qty]').forEach(b => b.classList.toggle('is-active', Number(b.dataset.pickQty) === pickItemQty));
    };
    document.getElementById('st-item-clear').onclick = () => {
      if (!cfg.items.length) return;
      cfg.items = [];
      renderItemPanels();
    };

    document.getElementById('st-tank-search').oninput = e => { tankQuery = e.target.value; renderTankPanels(); };
    document.getElementById('st-item-search').oninput = e => { itemQuery = e.target.value; renderItemPanels(); };

    const syncEnabledUI = () => {
      const tag = document.getElementById('st-enabled-tag');
      if (tag) {
        tag.className = `ac-tag ${cfg.enabled ? 'is-ok' : 'is-off'}`;
        tag.textContent = cfg.enabled ? 'ĐANG ÁP DỤNG' : 'CHƯA BẬT';
      }
      const sw = document.getElementById('st-enabled-switch');
      if (sw) {
        sw.classList.toggle('is-on', !!cfg.enabled);
        const pill = sw.querySelector('.st-toggle-pill');
        if (pill) pill.textContent = cfg.enabled ? '● ĐANG BẬT' : '○ ĐANG TẮT';
      }
    };

    document.getElementById('st-enabled-switch').onclick = async () => {
      readFormState();
      cfg.enabled = !cfg.enabled;
      syncEnabledUI();
      try {
        const r = await api('/api/admin-center/starter/save', cfg);
        Object.assign(cfg, r.config);
        syncEnabledUI();
        toast(cfg.enabled ? 'Đã BẬT áp dụng cấu hình cho tất cả tài khoản mới đăng ký!' : 'Đã TẮT áp dụng mặc định cho tài khoản mới.');
      } catch (err) {
        cfg.enabled = !cfg.enabled;
        syncEnabledUI();
        toast(err.message, true);
      }
    };

    document.getElementById('f-starter-cfg').onsubmit = async e => {
      e.preventDefault();
      readFormState();
      try {
        const r = await api('/api/admin-center/starter/save', cfg);
        toast(r.message);
        Object.assign(cfg, r.config);
        syncEnabledUI();
      } catch (err) { toast(err.message, true); }
    };

    document.getElementById('f-starter-create').onsubmit = async e => {
      e.preventDefault();
      readFormState();
      const fd = new FormData(e.target);
      try {
        const r = await api('/api/admin-center/starter/create-account', {
          username: fd.get('username'),
          password: fd.get('password'),
          starter: cfg,
        });
        toast(r.message);
        e.target.reset();
      } catch (err) { toast(err.message, true); }
    };

    const renderSkinPanels = () => {
      const selectedSet = new Set(cfg.skins.map(Number));
      skinCountEl.textContent = String(cfg.skins.length);
      const list = getFilteredSkins();
      skinGridEl.innerHTML = list.map(s => {
        const picked = selectedSet.has(Number(s.id));
        return `
          <div class="st-card${picked ? ' is-selected' : ''}" data-tog-skin="${s.id}" title="${esc(s.name)}${s.tankName ? ` (${esc(s.tankName)})` : ''}">
            ${picked ? '<span class="st-card-badge">✓ Đã chọn</span>' : ''}
            <img class="st-card-img" src="${esc(s.icon || '')}" alt="" loading="lazy">
            <div class="st-card-name">${esc(s.name)}</div>
            <div class="st-card-id">${esc(s.tankName || `#${s.id}`)}</div>
          </div>
        `;
      }).join('') || '<div class="ac-muted" style="padding:12px">Không tìm thấy Skin Tank phù hợp.</div>';

      skinSelEl.innerHTML = cfg.skins.map((sid, idx) => {
        const meta = skinById.get(Number(sid)) || { name: `Skin #${sid}`, tankName: '', icon: '' };
        return `
          <div class="st-sel-row">
            <img class="st-sel-thumb" src="${esc(meta.icon || '')}" alt="" loading="lazy">
            <div class="st-sel-info">
              <strong>${esc(meta.name)}</strong>
              <span class="ac-mono">${meta.tankName ? `${esc(meta.tankName)} · ` : ''}#${sid}</span>
            </div>
            <button type="button" class="ac-btn is-danger is-sm" data-del-skin="${idx}" title="Xóa Skin này">✕</button>
          </div>
        `;
      }).join('') || '<div class="ac-muted" style="font-size:12px;padding:6px 2px">Chưa chọn Skin Tank nào. Bấm vào hình Skin ở trên hoặc dùng nút "⚡ Chọn Skin của các Tank đã chọn"!</div>';
    };

    skinGridEl.onclick = e => {
      const card = e.target.closest('[data-tog-skin]');
      if (!card) return;
      const sid = Number(card.dataset.togSkin);
      const idx = cfg.skins.findIndex(x => Number(x) === sid);
      if (idx >= 0) cfg.skins.splice(idx, 1);
      else cfg.skins.push(sid);
      renderSkinPanels();
    };
    skinSelEl.onclick = e => {
      const delBtn = e.target.closest('[data-del-skin]');
      if (!delBtn) return;
      cfg.skins.splice(Number(delBtn.dataset.delSkin), 1);
      renderSkinPanels();
    };
    document.getElementById('st-skin-search').oninput = e => { skinQuery = e.target.value; renderSkinPanels(); };
    document.getElementById('st-skin-add-all').onclick = () => {
      const list = getFilteredSkins();
      const have = new Set(cfg.skins.map(Number));
      let added = 0;
      for (const s of list) {
        if (!have.has(Number(s.id))) { cfg.skins.push(Number(s.id)); have.add(Number(s.id)); added++; }
      }
      renderSkinPanels();
      toast(added ? `Đã thêm nhanh ${added} Skin Tank!` : 'Tất cả Skin đang lọc đã có trong danh sách.');
    };
    document.getElementById('st-skin-match-tanks').onclick = () => {
      const tankIds = new Set(cfg.tanks.map(t => Number(t.tankId)));
      if (!tankIds.size) return toast('Hãy chọn ít nhất 1 Tank trước khi chọn Skin theo Tank.', true);
      const have = new Set(cfg.skins.map(Number));
      let added = 0;
      for (const s of allSkins) {
        if (tankIds.has(Number(s.tankId)) && !have.has(Number(s.id))) {
          cfg.skins.push(Number(s.id));
          have.add(Number(s.id));
          added++;
        }
      }
      renderSkinPanels();
      toast(added ? `Đã thêm ${added} Skin tương ứng với ${tankIds.size} Tank đã chọn!` : 'Tất cả Skin của các Tank đã chọn đều đã có.');
    };
    document.getElementById('st-skin-clear').onclick = () => {
      if (!cfg.skins.length) return;
      cfg.skins = [];
      renderSkinPanels();
    };

    renderTankPanels();
    renderItemPanels();
    renderSkinPanels();
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 2C. CONCURRENT ONLINE LIMIT, FIFO LOGIN QUEUE & LIVE IP MONITOR
  function openIpBanModal(prefillIp = '', prefillReason = '', onDone = null) {
    openModal('🚫 Chặn Địa Chỉ IP / Dải Mạng', `
      <form id="f-ip-ban-modal" class="ac-form-grid">
        <div class="ac-field is-full">
          <label>Địa chỉ IP hoặc CIDR (ví dụ: 1.52.188.207 hoặc 1.52.188.0/24)</label>
          <input class="ac-input ac-mono" name="ip" value="${esc(prefillIp)}" required placeholder="Nhập IPv4, IPv6 hoặc CIDR…">
        </div>
        <div class="ac-field">
          <label>Thời hạn chặn</label>
          <select class="ac-select" name="durationSec">
            <option value="0" selected>Vĩnh viễn</option>
            <option value="3600">1 giờ</option>
            <option value="21600">6 giờ</option>
            <option value="86400">24 giờ (1 ngày)</option>
            <option value="604800">7 ngày</option>
            <option value="2592000">30 ngày</option>
          </select>
        </div>
        <div class="ac-field">
          <label>Lý do chặn</label>
          <input class="ac-input" name="reason" value="${esc(prefillReason)}" maxlength="240" placeholder="Ví dụ: Spam / Hack / Phá hoại">
        </div>
        <div class="ac-field is-full">
          <label style="display:flex;align-items:center;gap:8px;cursor:pointer">
            <input type="checkbox" name="kickActive" checked>
            <strong>Tự động Kick ngay tất cả tài khoản đang online dùng IP này</strong>
          </label>
        </div>
        <div class="ac-field is-full" style="display:flex;justify-content:flex-end;gap:8px">
          <button type="button" class="ac-btn is-ghost" id="ip-ban-cancel">Hủy</button>
          <button type="submit" class="ac-btn is-danger">🚫 Xác Nhận Chặn IP</button>
        </div>
      </form>
    `);
    document.getElementById('ip-ban-cancel').onclick = closeModal;
    document.getElementById('f-ip-ban-modal').onsubmit = async e => {
      e.preventDefault();
      const fd = new FormData(e.target);
      try {
        const r = await api('/api/admin-center/ip-bans/add', {
          ip: String(fd.get('ip') || '').trim(),
          reason: String(fd.get('reason') || '').trim(),
          durationSec: Number(fd.get('durationSec') || 0),
          kickActive: !!e.target.querySelector('[name="kickActive"]')?.checked,
        });
        toast(r.message);
        closeModal();
        if (typeof onDone === 'function') onDone();
      } catch (err) { toast(err.message, true); }
    };
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 2C. ONLINE LIMIT, FIFO QUEUE & LIVE CONNECTIONS + IP BLOCKER
  // ═════════════════════════════════════════════════════════════════════════
  async function renderOnline() {
    const [d, maintRes] = await Promise.all([
      api('/api/admin-center/online'),
      api('/api/admin-center/maintenance'),
    ]);
    const maint = (maintRes && maintRes.config) || { enabled: false, message: '', allowlist: [] };
    const activeEntries = Object.entries(d.activeUsers || {}).map(([username, info]) => ({
      username,
      ...info,
      stats: (d.statsByUser || {})[username] || {},
    }));
    const queueList = d.queue || [];
    const blockedIps = d.blockedIps || [];
    const maxTxt = d.maxOnline > 0 ? `${fmtNum(d.onlineCount)} / ${fmtNum(d.maxOnline)}` : `${fmtNum(d.onlineCount)} / Không giới hạn`;

    view.innerHTML = `
      <div class="ac-kpi-grid">
        <div class="ac-kpi"><span>Đang Trực Tuyến</span><strong style="color:#4ade80">${maxTxt}</strong><small>Kết nối GATE WebSocket thật</small></div>
        <div class="ac-kpi"><span>Đang Xếp Hàng Chờ</span><strong style="color:#fbbf24">${fmtNum(d.queueLength || 0)}</strong><small>Hàng chờ FIFO: ${d.queueEnabled ? 'Đang Bật' : 'Đang Tắt'}</small></div>
        <div class="ac-kpi"><span>Thời Gian Giữ Slot</span><strong>${fmtNum(d.admitGraceSec || 30)}s</strong><small>Tự gọi người kế tiếp khi có slot</small></div>
        <div class="ac-kpi"><span>IP Đang Bị Chặn</span><strong style="color:#f87171">${fmtNum(blockedIps.length)}</strong><small>Chặn đăng nhập, đăng ký &amp; WebSocket</small></div>
      </div>

      <div class="ac-panel" style="margin-bottom:16px;border:1px solid ${maint.enabled ? '#f87171' : 'transparent'}">
        <div class="ac-panel-head">
          <h2>🛠 Chế Độ Bảo Trì: <span style="color:${maint.enabled ? '#f87171' : '#4ade80'}">${maint.enabled ? 'ĐANG BẬT' : 'Đang tắt'}</span></h2>
          <button type="button" class="ac-btn ${maint.enabled ? 'is-success' : 'is-danger'} is-sm" id="maint-toggle-btn">
            ${maint.enabled ? '✅ Tắt bảo trì' : '⛔ Bật bảo trì'}
          </button>
        </div>
        <form id="f-maintenance" class="ac-form-grid">
          <div class="ac-field is-full">
            <label>Thông báo hiển thị khi người chơi đăng nhập</label>
            <input class="ac-input" name="message" maxlength="300" value="${esc(maint.message || '')}">
          </div>
          <div class="ac-field is-full">
            <label>Tài khoản được phép đăng nhập khi bảo trì (mỗi dòng 1 tài khoản, hoặc cách nhau bằng dấu phẩy)</label>
            <textarea class="ac-input" name="allowlist" rows="4" style="resize:vertical;font-family:monospace">${esc((maint.allowlist || []).join('\n'))}</textarea>
          </div>
          <div class="ac-field is-full">
            <label style="display:flex;align-items:center;gap:8px;cursor:pointer">
              <input type="checkbox" name="kickOnline" checked>
              <strong>Khi bật: ngắt kết nối ngay người chơi đang online không có trong danh sách</strong>
            </label>
          </div>
          <div class="ac-field is-full">
            <button type="submit" class="ac-btn is-accent">💾 Lưu thông báo &amp; danh sách</button>
          </div>
        </form>
      </div>

      <div class="ac-panel" style="margin-bottom:16px">
        <div class="ac-panel-head">
          <h2>⚙️ Quản Lý Giới Hạn Online &amp; Hàng Chờ Đăng Nhập</h2>
          <button type="button" class="ac-btn is-ghost is-sm" id="onl-reload-btn">↻ Cập nhật ngay</button>
        </div>
        <form id="f-online-limit" class="ac-form-grid">
          <div class="ac-field">
            <label>Giới hạn người online cùng lúc (0 = Không giới hạn)</label>
            <input class="ac-input" name="maxOnline" type="number" min="0" max="100000" value="${d.maxOnline ?? 0}">
          </div>
          <div class="ac-field">
            <label>Thời gian giữ slot khi được gọi (10–120 giây)</label>
            <input class="ac-input" name="admitGraceSec" type="number" min="10" max="120" value="${d.admitGraceSec ?? 30}">
          </div>
          <div class="ac-field is-full">
            <label style="display:flex;align-items:center;gap:8px;cursor:pointer">
              <input type="checkbox" name="queueEnabled" ${d.queueEnabled !== false ? 'checked' : ''}>
              <strong>Bật Hàng Chờ Tự Động (FIFO Queue) khi máy chủ đạt giới hạn online</strong>
            </label>
          </div>
          <div class="ac-field is-full">
            <button type="submit" class="ac-btn is-accent">💾 Lưu Cấu Hình Giới Hạn</button>
          </div>
        </form>
      </div>

      <div class="ac-grid-2" style="margin-bottom:16px">
        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>🟢 Người Chơi Đang Trực Tuyến (${activeEntries.length})</h2>
          </div>
          <div class="ac-table-wrap">
            <table class="ac-table">
              <thead><tr><th>Tài khoản</th><th>IP Đăng Nhập</th><th>Phiên hiện tại</th><th>Tổng online</th><th>Thao tác</th></tr></thead>
              <tbody>
                ${activeEntries.map(u => `
                  <tr>
                    <td><strong>${esc(u.username)}</strong><div class="ac-muted" style="font-size:11px">${u.connections || 1} kết nối</div></td>
                    <td class="ac-mono">${esc(u.ip || '—')}</td>
                    <td><span class="ac-tag is-ok">${fmtDuration(u.currentSessionSec)}</span></td>
                    <td class="ac-muted">${fmtDuration(u.stats.totalOnlineSec || u.currentSessionSec)}</td>
                    <td>
                      <div class="ac-row-actions">
                        <button type="button" class="ac-btn is-danger is-sm" data-onl-kick="${esc(u.username)}">🚪 Kick</button>
                        ${u.ip && !['unknown', '127.0.0.1', '::1'].includes(u.ip)
                          ? `<button type="button" class="ac-btn is-danger is-sm" data-onl-ban-ip="${esc(u.ip)}" data-onl-ban-user="${esc(u.username)}" title="Chặn IP ${esc(u.ip)} và Kick">🚫 Chặn IP</button>`
                          : ''}
                      </div>
                    </td>
                  </tr>
                `).join('') || '<tr><td colspan="5" class="ac-muted">Hiện chưa có người chơi nào đang online.</td></tr>'}
              </tbody>
            </table>
          </div>
        </div>

        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>⏳ Hàng Chờ Đăng Nhập FIFO (${queueList.length})</h2>
          </div>
          <div class="ac-table-wrap">
            <table class="ac-table">
              <thead><tr><th>Vị trí</th><th>Tài khoản</th><th>IP</th><th>Đã chờ</th></tr></thead>
              <tbody>
                ${queueList.map(q => `
                  <tr>
                    <td>${q.admitted ? '<span class="ac-tag is-ok">Đã cấp slot</span>' : `<span class="ac-tag is-warn">#${q.position}</span>`}</td>
                    <td><strong>${esc(q.username)}</strong></td>
                    <td class="ac-mono">${esc(q.ip || '—')}</td>
                    <td class="ac-muted">${fmtDuration(q.waitSec)}</td>
                  </tr>
                `).join('') || '<tr><td colspan="4" class="ac-muted">Hàng chờ đang trống.</td></tr>'}
              </tbody>
            </table>
          </div>
        </div>
      </div>

      <div class="ac-panel" id="ip-ban-panel">
        <div class="ac-panel-head">
          <h2>🚫 Quản Lý Chặn IP / Dải Mạng (${blockedIps.length})</h2>
          <span class="ac-muted" style="font-size:12px">IP của bạn: <strong class="ac-mono">${esc(d.adminIp || '—')}</strong> (Admin Panel luôn được miễn chặn)</span>
        </div>
        <form id="f-ip-ban-add" class="ac-form-grid" style="margin-bottom:14px">
          <div class="ac-field">
            <label>Địa chỉ IP hoặc CIDR (IPv4 / IPv6)</label>
            <input class="ac-input ac-mono" name="ip" required placeholder="VD: 1.52.188.207 hoặc 1.52.188.0/24">
          </div>
          <div class="ac-field">
            <label>Thời hạn chặn</label>
            <select class="ac-select" name="durationSec">
              <option value="0" selected>Vĩnh viễn</option>
              <option value="3600">1 giờ</option>
              <option value="21600">6 giờ</option>
              <option value="86400">24 giờ (1 ngày)</option>
              <option value="604800">7 ngày</option>
              <option value="2592000">30 ngày</option>
            </select>
          </div>
          <div class="ac-field is-full">
            <label>Lý do chặn (hiển thị cho người chơi khi bị từ chối)</label>
            <input class="ac-input" name="reason" maxlength="240" placeholder="Ví dụ: Spam tạo tài khoản / Gian lận / Phá hoại">
          </div>
          <div class="ac-field is-full" style="display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:10px">
            <label style="display:flex;align-items:center;gap:8px;cursor:pointer">
              <input type="checkbox" name="kickActive" checked>
              <strong>Tự động Kick ngay tất cả người chơi đang online cùng IP này</strong>
            </label>
            <button type="submit" class="ac-btn is-danger">🚫 Thêm Vào Danh Sách Chặn IP</button>
          </div>
        </form>

        <div class="ac-table-wrap">
          <table class="ac-table">
            <thead>
              <tr>
                <th>IP / Dải Mạng</th>
                <th>Lý Do</th>
                <th>Thời Hạn</th>
                <th>Tài Khoản Liên Quan</th>
                <th>Thời Gian Chặn</th>
                <th>Thao Tác</th>
              </tr>
            </thead>
            <tbody>
              ${blockedIps.map(b => `
                <tr>
                  <td><strong class="ac-mono" style="color:#fca5a5">${esc(b.ip)}</strong></td>
                  <td>${esc(b.reason || 'Không ghi lý do')}</td>
                  <td>
                    ${b.expiresAt > 0
                      ? `<span class="ac-tag is-warn">⏳ Còn ${fmtDuration(b.remainingSec)}</span>`
                      : '<span class="ac-tag is-off">♾ Vĩnh viễn</span>'}
                  </td>
                  <td>
                    ${b.affectedCount > 0
                      ? `<span class="ac-muted" style="font-size:12px">${esc(b.affectedAccounts.join(', '))}${b.affectedCount > b.affectedAccounts.length ? ` (+${b.affectedCount - b.affectedAccounts.length})` : ''}</span>`
                      : '<span class="ac-muted">—</span>'}
                  </td>
                  <td class="ac-muted" style="font-size:12px">${b.createdAt ? fmtTime(b.createdAt) : '—'}</td>
                  <td>
                    <button type="button" class="ac-btn is-success is-sm" data-ip-unban="${esc(b.ip)}">✅ Bỏ chặn</button>
                  </td>
                </tr>
              `).join('') || '<tr><td colspan="6" class="ac-muted">Chưa có địa chỉ IP nào bị chặn.</td></tr>'}
            </tbody>
          </table>
        </div>
      </div>
    `;

    document.getElementById('onl-reload-btn').onclick = () => renderOnline();

    const saveMaintenance = async (enabled) => {
      const form = document.getElementById('f-maintenance');
      const fd = new FormData(form);
      const allowlist = String(fd.get('allowlist') || '').split(/[\n,]+/).map(x => x.trim()).filter(Boolean);
      const kickOnline = !!form.querySelector('[name="kickOnline"]')?.checked;
      if (enabled && !maint.enabled) {
        const warn = kickOnline ? '\nNgười chơi đang online không có trong danh sách sẽ bị ngắt kết nối.' : '';
        if (!confirm(`Bật bảo trì? Chỉ ${allowlist.length} tài khoản trong danh sách được đăng nhập.${warn}`)) return;
      }
      try {
        const r = await api('/api/admin-center/maintenance', {
          enabled, message: String(fd.get('message') || '').trim(), allowlist, kickOnline,
        });
        toast(r.message);
        renderOnline();
      } catch (err) { toast(err.message, true); }
    };
    document.getElementById('maint-toggle-btn').onclick = () => saveMaintenance(!maint.enabled);
    document.getElementById('f-maintenance').onsubmit = e => { e.preventDefault(); saveMaintenance(!!maint.enabled); };

    document.getElementById('f-online-limit').onsubmit = async e => {
      e.preventDefault();
      const fd = new FormData(e.target);
      try {
        const r = await api('/api/admin-center/online/limit', {
          maxOnline: Math.max(0, Number(fd.get('maxOnline') || 0)),
          admitGraceSec: Math.max(10, Math.min(120, Number(fd.get('admitGraceSec') || 30))),
          queueEnabled: !!e.target.querySelector('[name="queueEnabled"]')?.checked,
        });
        toast(r.message);
        renderOnline();
      } catch (err) { toast(err.message, true); }
    };

    document.getElementById('f-ip-ban-add').onsubmit = async e => {
      e.preventDefault();
      const fd = new FormData(e.target);
      try {
        const r = await api('/api/admin-center/ip-bans/add', {
          ip: String(fd.get('ip') || '').trim(),
          reason: String(fd.get('reason') || '').trim(),
          durationSec: Number(fd.get('durationSec') || 0),
          kickActive: !!e.target.querySelector('[name="kickActive"]')?.checked,
        });
        toast(r.message);
        renderOnline();
      } catch (err) { toast(err.message, true); }
    };

    view.querySelectorAll('[data-onl-kick]').forEach(btn => {
      btn.onclick = async () => {
        const uname = btn.dataset.onlKick;
        if (!confirm(`Ngắt kết nối (Kick) "${uname}" để giải phóng 1 slot online?`)) return;
        try {
          const r = await api('/api/admin-center/online/kick', { username: uname });
          toast(r.message);
          renderOnline();
        } catch (err) { toast(err.message, true); }
      };
    });

    view.querySelectorAll('[data-onl-ban-ip]').forEach(btn => {
      btn.onclick = () => openIpBanModal(btn.dataset.onlBanIp, `Chặn từ phiên online của ${btn.dataset.onlBanUser || ''}`, () => renderOnline());
    });

    view.querySelectorAll('[data-ip-unban]').forEach(btn => {
      btn.onclick = async () => {
        const ip = btn.dataset.ipUnban;
        if (!confirm(`Bỏ chặn địa chỉ IP "${ip}"?`)) return;
        try {
          const r = await api('/api/admin-center/ip-bans/remove', { ip });
          toast(r.message);
          renderOnline();
        } catch (err) { toast(err.message, true); }
      };
    });

    if (window._scrollToIpBans) {
      window._scrollToIpBans = false;
      document.getElementById('ip-ban-panel')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 3. SHOP MANAGER
  // ═════════════════════════════════════════════════════════════════════════
  async function renderShop() {
    const d = await api('/api/admin-center/shop');
    shopState.data = d;
    if (!shopState.selected) shopState.selected = new Set();
    const cosmetics = d.cosmetics || [];
    const c4Count = cosmetics.filter(c => Number(c.containerType) === 4).length;
    const c7Count = cosmetics.filter(c => Number(c.containerType) === 7).length;
    const isCosmeticTab = shopState.tab === 'cosmetic:4' || shopState.tab === 'cosmetic:7';
    const cosmeticContainer = shopState.tab === 'cosmetic:4' ? 4 : (shopState.tab === 'cosmetic:7' ? 7 : 0);

    const validIds = isCosmeticTab
      ? new Set(cosmetics.filter(c => Number(c.containerType) === cosmeticContainer).map(c => Number(c.itemId)))
      : new Set((d.offers || []).map(o => Number(o.goodsId)));
    for (const id of [...shopState.selected]) { if (!validIds.has(id)) shopState.selected.delete(id); }

    const tabs = [
      { id: 'all', label: `Tất cả (${d.offers.length})` },
      ...d.tabs,
      { id: 'cosmetic:4', label: `👗 Thời trang (${c4Count})` },
      { id: 'cosmetic:7', label: `🖼️ Trang trí (${c7Count})` },
    ];
    const q = shopState.q.trim().casefold ? shopState.q.trim().toLowerCase() : shopState.q.trim().toLowerCase();
    const filteredCosmetics = isCosmeticTab
      ? cosmetics.filter(c => {
          if (Number(c.containerType) !== cosmeticContainer) return false;
          if (q && !`${c.name} ${c.itemId} ${c.goodsId} ${c.description || ''}`.toLowerCase().includes(q)) return false;
          return true;
        })
      : [];
    const filtered = isCosmeticTab
      ? []
      : d.offers.filter(o => {
          if (shopState.tab !== 'all' && String(o.tab) !== String(shopState.tab)) return false;
          if (q && !`${o.name} ${o.goodsId} ${o.itemId} ${o.description || ''}`.toLowerCase().includes(q)) return false;
          return true;
        });
    const activeTotal = isCosmeticTab ? filteredCosmetics.length : filtered.length;
    const visibleCosmetics = filteredCosmetics.slice(0, 120);
    const visible = filtered.slice(0, 120);
    const allVisibleChecked = isCosmeticTab
      ? (visibleCosmetics.length > 0 && visibleCosmetics.every(c => shopState.selected.has(Number(c.itemId))))
      : (visible.length > 0 && visible.every(o => shopState.selected.has(Number(o.goodsId))));
    const selCount = shopState.selected.size;
    const scopeLabel = selCount > 0
      ? `Đã chọn ${selCount} món`
      : (q ? `Kết quả lọc (${activeTotal} món)` : (shopState.tab === 'all' ? `TẤT CẢ (${activeTotal} món)` : `Tab đang chọn (${activeTotal} món)`));

    const prevWrap = view.querySelector('.ac-table-wrap');
    const prevScrollTop = prevWrap ? prevWrap.scrollTop : 0;

    const renderCosmeticRows = () => visibleCosmetics.map(c => {
      const iid = Number(c.itemId);
      const checked = shopState.selected.has(iid);
      const isAvail = c.available !== false;
      const curBtn = (ct, lbl, activeBg, activeCol) => {
        const isOn = Number(c.coinType) === ct;
        const style = isOn
          ? `background:${activeBg};color:${activeCol};border:1px solid rgba(255,255,255,.35);font-weight:800;padding:3px 7px;border-radius:6px;font-size:11.5px;cursor:default`
          : `background:rgba(255,255,255,.06);color:#9bb0d1;border:1px solid rgba(255,255,255,.12);font-weight:600;padding:3px 7px;border-radius:6px;font-size:11.5px;cursor:pointer`;
        return `<button type="button" data-cos-cur="${iid}" data-ct="${ct}" style="${style}" ${isOn ? 'disabled' : ''} title="Đổi nhanh sang ${lbl}">${lbl}</button>`;
      };
      return `
        <tr${checked ? ' style="background:rgba(66,133,244,.12)"' : ''}>
          <td style="text-align:center"><input type="checkbox" class="shop-row-chk" value="${iid}" ${checked ? 'checked' : ''}></td>
          <td>
            <div class="ac-item-cell">
              ${c.icon?.url ? `<img class="ac-item-icon" src="${esc(c.icon.url)}" alt="" loading="lazy" style="width:42px;height:52px;object-fit:contain;background:rgba(15,28,52,.7);border-radius:6px;padding:2px">` : ''}
              <div>
                <strong>${esc(c.name)}</strong>
                <div class="ac-mono ac-muted">Item #${iid} · Goods #${c.goodsId}</div>
              </div>
            </div>
          </td>
          <td><span class="ac-tag">${Number(c.containerType) === 4 ? '👗 Thời trang' : '🖼️ Trang trí'}</span></td>
          <td style="font-weight:800;color:#ffd85c">${fmtNum(c.price)}</td>
          <td>
            <div style="display:flex;gap:4px;align-items:center;flex-wrap:nowrap">
              ${curBtn(1, 'Xu', 'linear-gradient(180deg,#f5b938,#c98114)', '#1a1000')}
              ${curBtn(2, 'Bạc', 'linear-gradient(180deg,#70c6ff,#2a7bc2)', '#ffffff')}
              ${curBtn(3, 'Xu Khóa', 'linear-gradient(180deg,#3ad28a,#198b55)', '#ffffff')}
            </div>
          </td>
          <td><span class="ac-tag ${isAvail ? 'is-ok' : 'is-off'}">${isAvail ? 'Đang bán' : 'Đang ẩn'}</span></td>
          <td>
            <div class="ac-row-actions">
              <button class="ac-btn is-primary is-sm" data-cos-edit="${iid}">Sửa giá</button>
              <button class="ac-btn ${isAvail ? 'is-ghost' : 'is-success'} is-sm" data-cos-toggle="${iid}" data-next="${isAvail ? 0 : 1}">${isAvail ? 'Ẩn' : 'Hiện'}</button>
              <button class="ac-btn is-danger is-sm" data-cos-remove="${iid}" data-cos-name="${esc(c.name)}">Xóa</button>
            </div>
          </td>
        </tr>
      `;
    }).join('') || '<tr><td colspan="7" class="ac-muted">Không có vật phẩm Thời trang / Trang trí khớp bộ lọc.</td></tr>';

    view.innerHTML = `
      <div class="ac-panel">
        <div class="ac-panel-head">
          <h2>Giảm Giá Sự Kiện &amp; Khôi Phục Shop</h2>
          <span class="ac-muted">Thời trang: ${c4Count} món · Trang trí: ${c7Count} món · Shop thường: ${d.offers.length} món</span>
        </div>
        <div class="ac-toolbar" style="margin-bottom:0">
          <button class="ac-btn is-accent is-sm" data-disc="10">Sale -10%</button>
          <button class="ac-btn is-accent is-sm" data-disc="20">Sale -20%</button>
          <button class="ac-btn is-accent is-sm" data-disc="50">Sale -50%</button>
          <button class="ac-btn is-ghost is-sm" data-disc="0">Giá gốc (0%)</button>
          ${!isCosmeticTab && d.hasBackup ? `<button class="ac-btn is-danger is-sm" id="shop-restore">↺ Khôi phục Shop thường gốc</button>` : ''}
          ${isCosmeticTab && d.cosmeticHasBackup ? `<button class="ac-btn is-danger is-sm" id="shop-cosmetic-restore">↺ Khôi phục Thời trang &amp; Trang trí gốc</button>` : ''}
          <span class="ac-muted" style="font-size:12px">(Áp dụng cho tab đang chọn bên dưới, có hiệu lực ngay trong game)</span>
        </div>
      </div>

      <div class="ac-panel">
        <div class="ac-toolbar">
          <div class="ac-chips" id="shop-tabs">
            ${tabs.map(t => `<button type="button" class="ac-chip ${String(shopState.tab) === String(t.id) ? 'is-on' : ''}" data-stab="${t.id}">${esc(t.label)}</button>`).join('')}
          </div>
          <input type="search" id="shop-q" class="ac-input" style="min-width:200px;margin-left:auto" placeholder="Tìm tên vật phẩm / GoodsID…" value="${esc(shopState.q)}">
          <button type="button" class="ac-btn is-accent" id="shop-add-btn">+ Thêm Vật Phẩm</button>
        </div>

        <div class="ac-toolbar" style="background:rgba(15,28,52,.65);border:1px solid rgba(99,155,255,.22);border-radius:10px;padding:8px 12px;margin-bottom:10px;gap:8px;flex-wrap:wrap">
          <span style="font-size:12.5px;font-weight:700;color:#cfe2ff">⚡ Đổi Nhanh Tiền Tệ · <span id="shop-qcur-scope" style="color:#ffd85c">${esc(scopeLabel)}</span></span>
          <input type="number" id="shop-qcur-price" class="ac-input" min="1" max="999999999" style="width:170px;height:30px;padding:4px 8px;font-size:12.5px" placeholder="Giá mới (trống = giữ giá)" value="${esc(shopState.quickPrice || '')}">
          <button type="button" class="ac-btn is-sm" data-bulk-cur="1" style="background:linear-gradient(180deg,#f5b938,#c98114);color:#1a1000;font-weight:800;border:none">⚡ Đặt Xu</button>
          <button type="button" class="ac-btn is-sm" data-bulk-cur="2" style="background:linear-gradient(180deg,#70c6ff,#2a7bc2);color:#fff;font-weight:800;border:none">⚡ Đặt Bạc</button>
          <button type="button" class="ac-btn is-sm" data-bulk-cur="3" style="background:linear-gradient(180deg,#3ad28a,#198b55);color:#fff;font-weight:800;border:none">⚡ Đặt Xu Khóa</button>
          <button type="button" class="ac-btn is-danger is-sm" id="shop-bulk-delete" ${selCount === 0 && activeTotal === 0 ? 'disabled' : ''}>🗑 Xóa nhanh (${selCount > 0 ? selCount + ' đã chọn' : activeTotal + ' theo lọc'})</button>
          ${selCount > 0 ? `<button type="button" class="ac-btn is-ghost is-sm" id="shop-sel-clear">✕ Bỏ chọn (${selCount})</button>` : `<button type="button" class="ac-btn is-ghost is-sm" id="shop-sel-filtered">✓ Chọn tất cả (${activeTotal})</button>`}
        </div>

        <div class="ac-table-wrap" style="max-height:560px">
          <table class="ac-table">
            <thead>
              <tr>
                <th style="width:32px;text-align:center"><input type="checkbox" id="shop-sel-all" ${allVisibleChecked ? 'checked' : ''} title="Chọn / bỏ chọn các dòng đang hiển thị"></th>
                <th>Vật phẩm</th><th>Tab</th><th>Giá bán</th><th>Tiền tệ (bấm đổi nhanh)</th><th>Trạng thái</th><th>Thao tác</th>
              </tr>
            </thead>
            <tbody>
              ${isCosmeticTab ? renderCosmeticRows() : (visible.map(o => {
                const p0 = (o.payments && o.payments[0]) || { price: 0, coinType: 1, quantity: 1 };
                const tabObj = d.tabs.find(t => t.id === o.tab);
                const checked = shopState.selected.has(Number(o.goodsId));
                const curBtn = (ct, lbl, activeBg, activeCol) => {
                  const isOn = Number(p0.coinType) === ct;
                  const style = isOn
                    ? `background:${activeBg};color:${activeCol};border:1px solid rgba(255,255,255,.35);font-weight:800;padding:3px 7px;border-radius:6px;font-size:11.5px;cursor:default`
                    : `background:rgba(255,255,255,.06);color:#9bb0d1;border:1px solid rgba(255,255,255,.12);font-weight:600;padding:3px 7px;border-radius:6px;font-size:11.5px;cursor:pointer`;
                  return `<button type="button" data-row-cur="${o.goodsId}" data-ct="${ct}" style="${style}" ${isOn ? 'disabled' : ''} title="Đổi nhanh sang ${lbl}">${lbl}</button>`;
                };
                return `
                  <tr${checked ? ' style="background:rgba(66,133,244,.12)"' : ''}>
                    <td style="text-align:center"><input type="checkbox" class="shop-row-chk" value="${o.goodsId}" ${checked ? 'checked' : ''}></td>
                    <td>
                      <div class="ac-item-cell">
                        ${o.icon?.url ? `<img class="ac-item-icon" src="${esc(o.icon.url)}" alt="" loading="lazy">` : ''}
                        <div>
                          <strong>${esc(o.name)}</strong>
                          <div class="ac-mono ac-muted">Goods #${o.goodsId} · Item #${o.itemId} · x${p0.quantity || 1}</div>
                        </div>
                      </div>
                    </td>
                    <td><span class="ac-tag">${esc(tabObj?.label || o.tab)}</span></td>
                    <td style="font-weight:800;color:#ffd85c">${fmtNum(p0.price)}</td>
                    <td>
                      <div style="display:flex;gap:4px;align-items:center;flex-wrap:nowrap">
                        ${curBtn(1, 'Xu', 'linear-gradient(180deg,#f5b938,#c98114)', '#1a1000')}
                        ${curBtn(2, 'Bạc', 'linear-gradient(180deg,#70c6ff,#2a7bc2)', '#ffffff')}
                        ${curBtn(3, 'Xu Khóa', 'linear-gradient(180deg,#3ad28a,#198b55)', '#ffffff')}
                      </div>
                    </td>
                    <td><span class="ac-tag ${o.available ? 'is-ok' : 'is-off'}">${o.available ? 'Đang bán' : 'Đang ẩn'}</span></td>
                    <td>
                      <div class="ac-row-actions">
                        <button class="ac-btn is-primary is-sm" data-s-edit="${o.goodsId}">Sửa giá</button>
                        <button class="ac-btn ${o.available ? 'is-ghost' : 'is-success'} is-sm" data-s-toggle="${o.goodsId}" data-next="${o.available ? 0 : 1}">${o.available ? 'Ẩn' : 'Hiện'}</button>
                        <button class="ac-btn is-danger is-sm" data-s-remove="${o.goodsId}" data-s-name="${esc(o.name)}">Xóa</button>
                      </div>
                    </td>
                  </tr>
                `;
              }).join('') || '<tr><td colspan="7" class="ac-muted">Không có vật phẩm khớp bộ lọc.</td></tr>')}
            </tbody>
          </table>
        </div>
        ${activeTotal > 120 ? `<div class="ac-muted" style="margin-top:8px;font-size:12px">Đang hiển thị 120 / ${activeTotal} vật phẩm. Nhập từ khóa để lọc chính xác (Đổi nhanh tiền tệ theo Tab vẫn áp dụng đủ toàn bộ ${activeTotal} món).</div>` : ''}
      </div>
    `;

    const newWrap = view.querySelector('.ac-table-wrap');
    if (newWrap && prevScrollTop > 0) newWrap.scrollTop = prevScrollTop;

    document.getElementById('shop-tabs').onclick = e => {
      const b = e.target.closest('[data-stab]');
      if (!b) return;
      shopState.tab = b.dataset.stab;
      shopState.selected.clear();
      renderShop();
    };
    const sq = document.getElementById('shop-q');
    let stmr = null;
    sq.oninput = () => { shopState.q = sq.value; clearTimeout(stmr); stmr = setTimeout(renderShop, 220); };

    const qpInput = document.getElementById('shop-qcur-price');
    if (qpInput) qpInput.oninput = () => { shopState.quickPrice = qpInput.value; };

    const selAll = document.getElementById('shop-sel-all');
    if (selAll) selAll.onchange = () => {
      if (isCosmeticTab) {
        visibleCosmetics.forEach(c => {
          if (selAll.checked) shopState.selected.add(Number(c.itemId));
          else shopState.selected.delete(Number(c.itemId));
        });
      } else {
        visible.forEach(o => {
          if (selAll.checked) shopState.selected.add(Number(o.goodsId));
          else shopState.selected.delete(Number(o.goodsId));
        });
      }
      renderShop();
    };
    view.querySelectorAll('.shop-row-chk').forEach(chk => {
      chk.onchange = () => {
        const gid = Number(chk.value);
        if (chk.checked) shopState.selected.add(gid);
        else shopState.selected.delete(gid);
        renderShop();
      };
    });
    const selClear = document.getElementById('shop-sel-clear');
    if (selClear) selClear.onclick = () => { shopState.selected.clear(); renderShop(); };
    const selFiltered = document.getElementById('shop-sel-filtered');
    if (selFiltered) selFiltered.onclick = () => {
      if (isCosmeticTab) filteredCosmetics.forEach(c => shopState.selected.add(Number(c.itemId)));
      else filtered.forEach(o => shopState.selected.add(Number(o.goodsId)));
      renderShop();
    };
    const bulkDelBtn = document.getElementById('shop-bulk-delete');
    if (bulkDelBtn) bulkDelBtn.onclick = async () => {
      if (isCosmeticTab) {
        const targetIds = shopState.selected.size > 0
          ? [...shopState.selected]
          : filteredCosmetics.map(c => Number(c.itemId));
        if (!targetIds.length) return toast('Không có vật phẩm nào để xóa.', true);
        if (!confirm(`Xóa ${targetIds.length} món Thời trang / Trang trí khỏi Shop? (Có thể bấm Khôi phục gốc bất cứ lúc nào)`)) return;
        try {
          const r = await api('/api/admin-center/shop/cosmetic/bulk', { itemIds: targetIds, delete: true });
          shopState.selected.clear();
          toast(r.message);
          renderShop();
        } catch (err) { toast(err.message, true); }
        return;
      }
      const targetIds = shopState.selected.size > 0
        ? [...shopState.selected]
        : filtered.map(o => Number(o.goodsId));
      if (!targetIds.length) return toast('Không có vật phẩm nào để xóa.', true);
      if (!confirm(`XÓA VĨNH VIỄN ${targetIds.length} vật phẩm khỏi Cửa Hàng? Hành động này có hiệu lực ngay!`)) return;
      try {
        const r = await api('/api/admin-center/shop/bulk-remove', { goodsIds: targetIds });
        shopState.selected.clear();
        cachedShopGrantable = null;
        toast(r.message);
        renderShop();
      } catch (err) { toast(err.message, true); }
    };

    // 1-click per-row currency switch (instant, keeps scroll position)
    view.querySelectorAll('[data-row-cur]').forEach(b => {
      b.onclick = async () => {
        const gid = Number(b.dataset.rowCur);
        const ct = Number(b.dataset.ct);
        b.disabled = true;
        try {
          const r = await api('/api/admin-center/shop/update', { goodsId: gid, coinType: ct });
          toast(`Đã đổi sang ${COIN_LABELS[ct] || ct}: ${r.offer?.name || '#' + gid}`);
          renderShop();
        } catch (err) {
          b.disabled = false;
          toast(err.message, true);
        }
      };
    });
    view.querySelectorAll('[data-cos-cur]').forEach(b => {
      b.onclick = async () => {
        const iid = Number(b.dataset.cosCur);
        const ct = Number(b.dataset.ct);
        b.disabled = true;
        try {
          const r = await api('/api/admin-center/shop/cosmetic/update', { itemId: iid, coinType: ct });
          toast(`Đã đổi sang ${COIN_LABELS[ct] || ct}: ${r.message || '#' + iid}`);
          renderShop();
        } catch (err) {
          b.disabled = false;
          toast(err.message, true);
        }
      };
    });

    // Bulk / tab-wide quick set currency (and optional price)
    view.querySelectorAll('[data-bulk-cur]').forEach(b => {
      b.onclick = async () => {
        const ct = Number(b.dataset.bulkCur);
        const cname = COIN_LABELS[ct] || String(ct);
        const priceStr = (document.getElementById('shop-qcur-price')?.value || '').trim();
        const priceVal = priceStr ? Number(priceStr) : null;
        if (priceVal !== null && (!Number.isInteger(priceVal) || priceVal < 1)) {
          return toast('Giá mới phải là số nguyên >= 1 (hoặc để trống để giữ nguyên giá).', true);
        }
        if (isCosmeticTab) {
          const targetIds = shopState.selected.size > 0
            ? [...shopState.selected]
            : (q ? filteredCosmetics.map(c => Number(c.itemId)) : null);
          const targetCount = targetIds ? targetIds.length : filteredCosmetics.length;
          if (!targetCount) return toast('Không có vật phẩm nào để cập nhật.', true);
          const priceNote = priceVal !== null ? ` & đặt giá ${fmtNum(priceVal)}` : ' (giữ nguyên giá hiện tại)';
          if (!confirm(`Đổi tiền tệ thành "${cname}"${priceNote} cho ${targetCount} món Thời trang / Trang trí?`)) return;
          try {
            const payload = { coinType: ct };
            if (targetIds) payload.itemIds = targetIds;
            else payload.containerType = cosmeticContainer;
            if (priceVal !== null) payload.price = priceVal;
            const r = await api('/api/admin-center/shop/cosmetic/bulk', payload);
            toast(r.message);
            renderShop();
          } catch (err) { toast(err.message, true); }
          return;
        }
        const targetIds = shopState.selected.size > 0
          ? [...shopState.selected]
          : (q ? filtered.map(o => Number(o.goodsId)) : null);
        const targetCount = targetIds ? targetIds.length : filtered.length;
        if (!targetCount) return toast('Không có vật phẩm nào để cập nhật.', true);
        const priceNote = priceVal !== null ? ` & đặt giá ${fmtNum(priceVal)}` : ' (giữ nguyên giá hiện tại)';
        if (!confirm(`Đổi tiền tệ thành "${cname}"${priceNote} cho ${targetCount} vật phẩm?`)) return;
        try {
          const payload = { coinType: ct };
          if (targetIds) payload.goodsIds = targetIds;
          else payload.tab = shopState.tab;
          if (priceVal !== null) payload.price = priceVal;
          const r = await api('/api/admin-center/shop/bulk-currency', payload);
          toast(r.message);
          renderShop();
        } catch (err) { toast(err.message, true); }
      };
    });

    view.querySelectorAll('[data-disc]').forEach(b => {
      b.onclick = async () => {
        const pct = Number(b.dataset.disc);
        if (isCosmeticTab) {
          const targetIds = shopState.selected.size > 0
            ? [...shopState.selected]
            : (q ? filteredCosmetics.map(c => Number(c.itemId)) : null);
          const lbl = targetIds ? `${targetIds.length} món đã lọc/chọn` : (cosmeticContainer === 4 ? 'toàn bộ Thời trang' : 'toàn bộ Trang trí');
          if (!confirm(`Áp dụng giảm giá -${pct}% (so với giá gốc) cho ${lbl}?`)) return;
          try {
            const payload = { discountPercent: pct };
            if (targetIds) payload.itemIds = targetIds;
            else payload.containerType = cosmeticContainer;
            const r = await api('/api/admin-center/shop/cosmetic/bulk', payload);
            toast(r.message);
            renderShop();
          } catch (err) { toast(err.message, true); }
          return;
        }
        const label = shopState.tab === 'all' ? 'TẤT CẢ vật phẩm' : `tab đang chọn`;
        if (!confirm(`Áp dụng giảm giá -${pct}% (so với giá gốc) cho ${label}?`)) return;
        try {
          const r = await api('/api/admin-center/shop/discount', { percent: pct, tab: shopState.tab });
          toast(r.message);
          renderShop();
        } catch (err) { toast(err.message, true); }
      };
    });
    const restBtn = document.getElementById('shop-restore');
    if (restBtn) restBtn.onclick = async () => {
      if (!confirm('Khôi phục toàn bộ giá & trạng thái Shop thường về bản sao lưu ban đầu?')) return;
      try { const r = await api('/api/admin-center/shop/restore', {}); toast(r.message); renderShop(); }
      catch (err) { toast(err.message, true); }
    };
    const cosRestBtn = document.getElementById('shop-cosmetic-restore');
    if (cosRestBtn) cosRestBtn.onclick = async () => {
      if (!confirm('Khôi phục toàn bộ 65 món Thời trang & Trang trí về giá gốc ban đầu?')) return;
      try { const r = await api('/api/admin-center/shop/cosmetic/restore', {}); shopState.selected.clear(); toast(r.message); renderShop(); }
      catch (err) { toast(err.message, true); }
    };

    view.querySelectorAll('[data-cos-toggle]').forEach(b => {
      b.onclick = async () => {
        try {
          const r = await api('/api/admin-center/shop/cosmetic/update', { itemId: Number(b.dataset.cosToggle), available: b.dataset.next === '1' });
          toast(r.message);
          renderShop();
        } catch (err) { toast(err.message, true); }
      };
    });
    view.querySelectorAll('[data-cos-remove]').forEach(b => {
      b.onclick = async () => {
        const iid = Number(b.dataset.cosRemove);
        const nm = b.dataset.cosName || `#${iid}`;
        if (!confirm(`Xóa '${nm}' (Item #${iid}) khỏi Shop Thời trang / Trang trí?`)) return;
        try {
          const r = await api('/api/admin-center/shop/cosmetic/bulk', { itemIds: [iid], delete: true });
          toast(r.message);
          renderShop();
        } catch (err) { toast(err.message, true); }
      };
    });
    view.querySelectorAll('[data-cos-edit]').forEach(b => {
      b.onclick = () => {
        const c = cosmetics.find(x => Number(x.itemId) === Number(b.dataset.cosEdit));
        if (!c) return;
        const typeLbl = Number(c.containerType) === 4 ? 'Thời trang (Avatar)' : 'Trang trí (Phông nền)';
        openModal(`Sửa ${typeLbl} · #${c.itemId}`, `
          <form id="f-cosmetic-edit" class="ac-form-grid">
            ${c.icon?.url ? `<div class="ac-field is-full" style="display:flex;align-items:center;gap:14px;background:rgba(15,28,52,.55);padding:10px 14px;border-radius:10px;border:1px solid rgba(99,155,255,.18)"><img src="${esc(c.icon.url)}" alt="" style="width:68px;height:86px;object-fit:contain"><div><strong>${esc(c.name)}</strong><div class="ac-mono ac-muted">Item #${c.itemId} · Goods #${c.goodsId}</div><div class="ac-muted" style="font-size:12px;margin-top:4px">${typeLbl}</div></div></div>` : ''}
            <div class="ac-field is-full"><label>Tên hiển thị trong Shop</label><input class="ac-input" name="name" value="${esc(c.name)}" required maxlength="80"></div>
            <div class="ac-field"><label>Giá bán</label><input class="ac-input" name="price" type="number" min="0" max="999999999" value="${Number(c.price || 0)}" required></div>
            <div class="ac-field"><label>Loại tiền tệ</label>
              <select class="ac-select" name="coinType">
                <option value="1" ${Number(c.coinType) === 1 ? 'selected' : ''}>Xu</option>
                <option value="2" ${Number(c.coinType) === 2 ? 'selected' : ''}>Bạc</option>
                <option value="3" ${Number(c.coinType) === 3 ? 'selected' : ''}>Xu Khóa</option>
              </select>
            </div>
            <div class="ac-field is-full">
              <label style="display:flex;align-items:center;gap:8px;cursor:pointer">
                <input type="checkbox" name="available" ${c.available !== false ? 'checked' : ''} style="width:16px;height:16px">
                <span>Đang mở bán trong Cửa Hàng</span>
              </label>
            </div>
            <div class="ac-field is-full"><button type="submit" class="ac-btn is-accent">💾 Lưu Thay Đổi</button></div>
          </form>
        `);
        document.getElementById('f-cosmetic-edit').onsubmit = async e => {
          e.preventDefault();
          const fd = new FormData(e.target);
          try {
            const r = await api('/api/admin-center/shop/cosmetic/update', {
              itemId: Number(c.itemId),
              name: fd.get('name'),
              price: Number(fd.get('price')),
              coinType: Number(fd.get('coinType')),
              available: e.target.available.checked,
            });
            toast(r.message);
            closeModal();
            renderShop();
          } catch (err) { toast(err.message, true); }
        };
      };
    });

    view.querySelectorAll('[data-s-toggle]').forEach(b => {
      b.onclick = async () => {
        try {
          const r = await api('/api/admin-center/shop/update', { goodsId: Number(b.dataset.sToggle), available: b.dataset.next === '1' });
          toast(r.message);
          renderShop();
        } catch (err) { toast(err.message, true); }
      };
    });

    view.querySelectorAll('[data-s-remove]').forEach(b => {
      b.onclick = async () => {
        const gid = Number(b.dataset.sRemove);
        const nm = b.dataset.sName || `#${gid}`;
        if (!confirm(`Xóa vĩnh viễn '${nm}' (Goods #${gid}) khỏi Cửa Hàng?`)) return;
        try {
          const r = await api('/api/admin-center/shop/remove', { goodsId: gid });
          cachedShopGrantable = null;
          toast(r.message);
          renderShop();
        } catch (err) { toast(err.message, true); }
      };
    });

    const addBtn = document.getElementById('shop-add-btn');
    if (addBtn) addBtn.onclick = async () => {
      openModal('Thêm Vật Phẩm Mới Vào Shop', '<div class="ac-muted">Đang tải danh mục vật phẩm &amp; Tank của game…</div>');
      try {
        cachedShopGrantable = await api('/api/admin-center/shop/grantable');
        const g = cachedShopGrantable;
        let pickCat = shopState.tab === 'cosmetic:4' ? 'avatar' : (shopState.tab === 'cosmetic:7' ? 'decoration' : 'all');
        let pickQ = '';
        let selected = g.items.find(it => pickCat === 'all' || it.category === pickCat) || g.items[0] || null;
        const checkedKeys = new Set();

        const getFiltered = () => {
          const ql = pickQ.trim().toLowerCase();
          return g.items.filter(it => {
            if (pickCat !== 'all' && it.category !== pickCat) return false;
            if (ql && !`${it.name} ${it.itemId} ${it.categoryLabel} ${it.rewardTankName || ''}`.toLowerCase().includes(ql)) return false;
            return true;
          });
        };

        modalBody.innerHTML = `
          <div class="ac-shop-picker">
            <div class="ac-toolbar" style="margin-bottom:8px">
              <div class="ac-chips" id="sa-cats">
                <button type="button" class="ac-chip ${pickCat === 'all' ? 'is-on' : ''}" data-scat="all">Tất cả (${g.items.length})</button>
                ${g.categories.map(c => `<button type="button" class="ac-chip ${pickCat === c.id ? 'is-on' : ''}" data-scat="${esc(c.id)}">${esc(c.label)}${c.count != null ? ` (${c.count})` : ''}</button>`).join('')}
              </div>
              <input type="search" id="sa-q" class="ac-input" style="min-width:190px;margin-left:auto" placeholder="Tìm tên / ID vật phẩm, Tank, Trứng…">
            </div>
            <div style="display:flex;flex-wrap:wrap;align-items:center;gap:6px;margin-bottom:8px;padding:8px 10px;border-radius:10px;background:rgba(56,189,248,0.09);border:1px solid rgba(125,211,252,0.28)">
              <strong style="font-size:12.5px;color:#7dd3fc">⚡ Thêm nhanh / Hàng loạt:</strong>
              <button type="button" class="ac-btn is-ghost is-sm" id="sa-sel-new">✨ Chọn tất cả chưa có trong Shop</button>
              <button type="button" class="ac-btn is-ghost is-sm" id="sa-sel-all">✓ Chọn tất cả đang lọc</button>
              <button type="button" class="ac-btn is-ghost is-sm" id="sa-sel-clear">✕ Bỏ chọn</button>
              <span id="sa-sel-count" class="ac-muted" style="font-size:12px;margin-left:auto">Đã tick: 0 món · Bấm nút ⚡ trên từng món để thêm ngay!</span>
            </div>
            <div id="sa-list" class="ac-shop-pick-grid"></div>
            <form id="f-shop-add" class="ac-form-grid" style="margin-top:12px;padding-top:12px;border-top:1px solid var(--line)">
              <input type="hidden" name="grantKind">
              <input type="hidden" name="itemId">
              <div class="ac-field is-full">
                <label>Vật phẩm / Tank / Trứng đã chọn (cấu hình Tab / Tiền tệ / Giá bên dưới cũng dùng cho Thêm Nhanh &amp; Hàng Loạt)</label>
                <div id="sa-picked" class="ac-shop-picked">Chọn một món ở danh sách phía trên…</div>
              </div>
              <div class="ac-field is-full" id="sa-egg-mode-wrap" hidden>
                <label>Cơ chế mở Trứng Tank</label>
                <select class="ac-select" name="boxMode">
                  <option value="random">Ngẫu nhiên (10% nhận Tank vĩnh viễn · 90% nguyên liệu nâng cấp)</option>
                  <option value="fixed">Cố định (100% mở ra ngay Tank vĩnh viễn)</option>
                </select>
              </div>
              <div class="ac-field is-full"><label>Tên hiển thị trong Shop</label><input class="ac-input" name="name" required maxlength="80"></div>
              <div class="ac-field"><label>Tab cửa hàng</label>
                <select class="ac-select" name="tab">
                  ${d.tabs.map(t => `<option value="${t.id}">${esc(t.label)}</option>`).join('')}
                  <option value="cosmetic:4">👗 Thời trang</option>
                  <option value="cosmetic:7">🖼️ Trang trí</option>
                </select>
              </div>
              <div class="ac-field"><label>Loại tiền tệ</label>
                <select class="ac-select" name="coinType">
                  <option value="1">Xu</option>
                  <option value="3">Xu Khóa (cũng mua được bằng Xu)</option>
                  <option value="2">Bạc</option>
                </select>
              </div>
              <div class="ac-field"><label>Giá bán</label><input class="ac-input" name="price" type="number" min="1" max="2000000000" value="100" required></div>
              <div class="ac-field"><label>Số lượng / lượt mua</label><input class="ac-input" name="quantity" type="number" min="1" max="999" value="1" required></div>
              <div class="ac-field"><label>Giá phụ (tuỳ chọn)</label><input class="ac-input" name="altPrice" type="number" min="0" max="2000000000" placeholder="Để trống nếu không dùng"></div>
              <div class="ac-field"><label>Tiền tệ giá phụ</label>
                <select class="ac-select" name="altCoinType">
                  <option value="0">— Không dùng —</option>
                  <option value="1">Xu</option>
                  <option value="3">Xu Khóa</option>
                  <option value="2">Bạc</option>
                </select>
              </div>
              <div class="ac-field is-full"><label>Mô tả hiển thị</label><textarea class="ac-textarea" name="description" maxlength="240" rows="2"></textarea></div>
              <div class="ac-field is-full" style="display:flex;gap:8px;justify-content:flex-end;flex-wrap:wrap">
                <button type="button" class="ac-btn is-ghost" id="sa-cancel">Đóng</button>
                <button type="button" class="ac-btn is-primary" id="sa-bulk-btn" hidden>⚡ Thêm Hàng Loạt (0 món)</button>
                <button type="submit" class="ac-btn is-accent" id="sa-submit">+ Thêm 1 Món Đang Chọn</button>
              </div>
            </form>
          </div>
        `;

        const form = document.getElementById('f-shop-add');
        const listEl = document.getElementById('sa-list');
        const pickedEl = document.getElementById('sa-picked');
        const eggModeWrap = document.getElementById('sa-egg-mode-wrap');
        const selCountEl = document.getElementById('sa-sel-count');
        const bulkBtn = document.getElementById('sa-bulk-btn');

        const syncBulkUI = () => {
          const n = checkedKeys.size;
          if (selCountEl) selCountEl.textContent = n > 0 ? `Đã tick: ${n} món · Dùng giá & tab bên dưới để thêm hàng loạt` : 'Đã tick: 0 món · Bấm nút ⚡ trên từng món để thêm ngay!';
          if (bulkBtn) {
            bulkBtn.hidden = n === 0;
            bulkBtn.textContent = `⚡ Thêm Hàng Loạt (${n} món)`;
          }
        };

        const syncEggDesc = () => {
          if (!selected || selected.category !== 'tank_egg') return;
          const m = form.boxMode.value;
          form.description.value = m === 'fixed'
            ? `Mở 1 trứng: 100% nhận ngay Tank vĩnh viễn ${selected.rewardTankName || ''}.`
            : `Mở 1 trứng: 10% nhận Tank vĩnh viễn ${selected.rewardTankName || ''}; 90% nhận nguyên liệu nâng cấp tank.`;
        };
        form.boxMode.onchange = syncEggDesc;
        const applySelected = (item) => {
          selected = item;
          if (!item) return;
          const isCos = item.grantKind === 'cosmetic';
          form.grantKind.value = item.grantKind;
          form.itemId.value = String(item.itemId);
          form.name.value = item.name;
          form.tab.value = isCos ? (item.category === 'decoration' ? 'cosmetic:7' : 'cosmetic:4') : String(item.defaultTab || 4);
          form.tab.disabled = isCos;
          if (isCos && item.defaultPrice) form.price.value = String(item.defaultPrice);
          if (isCos && item.defaultCoinType) form.coinType.value = String(item.defaultCoinType);
          form.quantity.value = '1';
          form.quantity.disabled = !!item.unique;
          eggModeWrap.hidden = item.category !== 'tank_egg';
          if (item.category === 'tank_egg') {
            form.boxMode.value = item.boxMode || 'random';
          }
          form.description.value = item.description || '';
          const subExtra = item.category === 'tank_egg' && item.rewardTankName
            ? ` · Mở ra: ${item.rewardTankName}`
            : (isCos ? ` · Bán tại tab ${item.category === 'decoration' ? 'Trang trí' : 'Thời trang'}` : '');
          pickedEl.innerHTML = `${item.iconUrl ? `<img class="ac-item-icon" src="${esc(item.iconUrl)}" alt="">` : ''}<div><strong>${esc(item.name)}</strong><div class="ac-mono ac-muted">${esc(item.categoryLabel)} · #${item.itemId}${subExtra}${item.unique ? ' · Vĩnh viễn (x1)' : ''}${item.inShop ? ' · Đã có trong Shop' : ''}</div></div>`;
          listEl.querySelectorAll('.ac-shop-pick-item').forEach(n => n.classList.toggle('is-selected', n.dataset.key === item.key));
        };
        const renderList = () => {
          const allFiltered = getFiltered();
          const rows = allFiltered.slice(0, 150);
          listEl.innerHTML = rows.map(it => {
            const isChk = checkedKeys.has(it.key);
            return `
            <div class="ac-shop-pick-item ${selected && selected.key === it.key ? 'is-selected' : ''}" data-key="${esc(it.key)}" style="position:relative;cursor:pointer">
              <input type="checkbox" class="sa-chk" data-chk="${esc(it.key)}" ${isChk ? 'checked' : ''} style="flex:none;width:15px;height:15px;cursor:pointer;accent-color:#38bdf8" title="Chọn để thêm hàng loạt">
              ${it.iconUrl ? `<img src="${esc(it.iconUrl)}" alt="" loading="lazy">` : '<span class="ac-shop-pick-ph">?</span>'}
              <span class="ac-shop-pick-meta" style="min-width:0;flex:1">
                <strong>${esc(it.name)}</strong>
                <small>${esc(it.categoryLabel)} · #${it.itemId}${it.rewardTankName ? ` · ${esc(it.rewardTankName)}` : ''}${it.inShop ? ' · <span style="color:#4ade80">Đang bán</span>' : ''}</small>
              </span>
              <button type="button" class="ac-btn is-primary is-sm sa-quick-one" data-quick="${esc(it.key)}" title="Thêm nhanh món này với Tab &amp; Giá hiện tại" style="flex:none;padding:3px 7px;font-size:11.5px">⚡</button>
            </div>`;
          }).join('') || '<div class="ac-muted" style="padding:10px">Không tìm thấy vật phẩm phù hợp.</div>';
          syncBulkUI();
        };

        renderList();
        if (selected) applySelected(selected);

        document.getElementById('sa-cats').onclick = e => {
          const b = e.target.closest('[data-scat]');
          if (!b) return;
          pickCat = b.dataset.scat;
          document.querySelectorAll('#sa-cats .ac-chip').forEach(c => c.classList.toggle('is-on', c === b));
          renderList();
        };
        document.getElementById('sa-q').oninput = e => { pickQ = e.target.value; renderList(); };
        document.getElementById('sa-sel-all').onclick = () => {
          for (const it of getFiltered()) checkedKeys.add(it.key);
          renderList();
        };
        document.getElementById('sa-sel-new').onclick = () => {
          checkedKeys.clear();
          for (const it of getFiltered()) if (!it.inShop) checkedKeys.add(it.key);
          renderList();
        };
        document.getElementById('sa-sel-clear').onclick = () => {
          checkedKeys.clear();
          renderList();
        };
        listEl.onclick = async e => {
          const chk = e.target.closest('.sa-chk');
          if (chk) {
            const k = chk.dataset.chk;
            if (chk.checked) checkedKeys.add(k); else checkedKeys.delete(k);
            syncBulkUI();
            return;
          }
          const qBtn = e.target.closest('.sa-quick-one');
          if (qBtn) {
            e.stopPropagation();
            const item = g.items.find(x => x.key === qBtn.dataset.quick);
            if (!item) return;
            const price = Math.max(1, Number(form.price.value || 100));
            const coinType = Number(form.coinType.value || 1);
            const tabRaw = String(form.tab.value || '');
            const tab = tabRaw.startsWith('cosmetic:') ? 4 : Number(tabRaw || item.defaultTab || 4);
            const qty = item.unique ? 1 : Math.max(1, Number(form.quantity.value || 1));
            qBtn.disabled = true;
            try {
              const payload = {
                grantKind: item.grantKind, itemId: item.itemId, name: item.name,
                tab, coinType, price, quantity: qty, maxCount: item.unique ? 1 : 99,
                altPrice: Number(form.altPrice.value || 0), altCoinType: Number(form.altCoinType.value || 0),
                description: item.description || '',
              };
              if (item.category === 'tank_egg') {
                payload.rewardTankId = item.rewardTankId;
                payload.boxMode = form.boxMode.value || 'random';
              }
              const r = await api('/api/admin-center/shop/add', payload);
              item.inShop = true;
              cachedShopGrantable = null;
              toast(`⚡ ${r.message}`);
              renderList();
            } catch (err) { toast(err.message, true); qBtn.disabled = false; }
            return;
          }
          const btn = e.target.closest('.ac-shop-pick-item');
          if (!btn) return;
          const item = g.items.find(x => x.key === btn.dataset.key);
          if (item) applySelected(item);
        };
        bulkBtn.onclick = async () => {
          const itemsToAdd = g.items.filter(it => checkedKeys.has(it.key));
          if (!itemsToAdd.length) return;
          const price = Math.max(1, Number(form.price.value || 100));
          const coinType = Number(form.coinType.value || 1);
          const tabRaw = String(form.tab.value || '');
          const tab = tabRaw.startsWith('cosmetic:') ? 4 : Number(tabRaw || 4);
          const quantity = Math.max(1, Number(form.quantity.value || 1));
          const coinLbl = coinType === 1 ? 'Xu' : coinType === 3 ? 'Xu Khóa' : 'Bạc';
          if (!confirm(`Thêm nhanh ${itemsToAdd.length} vật phẩm vào Shop với giá ${fmtNum(price)} ${coinLbl}? (Các món đã có trong Shop sẽ tự động bỏ qua)`)) return;
          bulkBtn.disabled = true;
          try {
            const r = await api('/api/admin-center/shop/bulk-add', {
              items: itemsToAdd.map(it => ({
                grantKind: it.grantKind, itemId: it.itemId, name: it.name,
                rewardTankId: it.rewardTankId || 0, defaultTab: it.defaultTab || tab,
                description: it.description || '',
              })),
              tab, coinType, price, quantity,
              altPrice: Number(form.altPrice.value || 0),
              altCoinType: Number(form.altCoinType.value || 0),
              boxMode: form.boxMode.value || 'random',
              skipExisting: true,
            });
            cachedShopGrantable = null;
            toast(r.message);
            closeModal();
            renderShop();
          } catch (err) { toast(err.message, true); bulkBtn.disabled = false; }
        };
        document.getElementById('sa-cancel').onclick = () => { closeModal(); renderShop(); };
        form.onsubmit = async e => {
          e.preventDefault();
          if (!selected) { toast('Vui lòng chọn vật phẩm trước.', true); return; }
          const fd = new FormData(form);
          try {
            const tabRaw = String(fd.get('tab') || '');
            const payload = {
              grantKind: selected.grantKind,
              itemId: selected.itemId,
              name: fd.get('name'),
              tab: tabRaw.startsWith('cosmetic:') ? 4 : Number(tabRaw || selected.defaultTab || 4),
              coinType: Number(fd.get('coinType')),
              price: Number(fd.get('price')),
              quantity: selected.unique ? 1 : Number(fd.get('quantity') || 1),
              maxCount: selected.unique ? 1 : 99,
              altPrice: Number(fd.get('altPrice') || 0),
              altCoinType: Number(fd.get('altCoinType') || 0),
              description: fd.get('description') || '',
            };
            if (selected.category === 'tank_egg') {
              payload.rewardTankId = selected.rewardTankId;
              payload.boxMode = form.boxMode.value || 'random';
            }
            const r = await api('/api/admin-center/shop/add', payload);
            cachedShopGrantable = null;
            toast(r.message);
            closeModal();
            renderShop();
          } catch (err) { toast(err.message, true); }
        };
      } catch (err) {
        modalBody.innerHTML = `<div style="color:#ff7888">Lỗi: ${esc(err.message)}</div>`;
      }
    };

    view.querySelectorAll('[data-s-edit]').forEach(b => {
      b.onclick = () => {
        const o = d.offers.find(x => x.goodsId === Number(b.dataset.sEdit));
        if (!o) return;
        const p0 = (o.payments && o.payments[0]) || { price: 100, coinType: 1, quantity: 1 };
        openModal(`Sửa Sản Phẩm Shop · #${o.goodsId}`, `
          <form id="f-shop-edit" class="ac-form-grid">
            <div class="ac-field is-full"><label>Tên hiển thị</label><input class="ac-input" name="name" value="${esc(o.name)}" required></div>
            <div class="ac-field"><label>Giá bán</label><input class="ac-input" name="price" type="number" min="1" value="${p0.price}" required></div>
            <div class="ac-field"><label>Loại tiền tệ</label>
              <select class="ac-select" name="coinType">
                <option value="1" ${p0.coinType === 1 ? 'selected' : ''}>Xu</option>
                <option value="3" ${p0.coinType === 3 ? 'selected' : ''}>Xu Khóa</option>
                <option value="2" ${p0.coinType === 2 ? 'selected' : ''}>Bạc</option>
              </select>
            </div>
            <div class="ac-field"><label>Tab cửa hàng</label>
              <select class="ac-select" name="tab">
                ${d.tabs.map(t => `<option value="${t.id}" ${t.id === o.tab ? 'selected' : ''}>${esc(t.label)}</option>`).join('')}
              </select>
            </div>
            <div class="ac-field"><label>Số lượng / lượt mua</label><input class="ac-input" name="quantity" type="number" min="1" max="999" value="${p0.quantity || 1}"></div>
            <div class="ac-field is-full"><label>Mô tả</label><textarea class="ac-textarea" name="description">${esc(o.description || '')}</textarea></div>
            <div class="ac-field is-full"><button type="submit" class="ac-btn is-accent">💾 Lưu Vật Phẩm</button></div>
          </form>
        `);
        document.getElementById('f-shop-edit').onsubmit = async e => {
          e.preventDefault();
          const fd = new FormData(e.target);
          try {
            const r = await api('/api/admin-center/shop/update', {
              goodsId: o.goodsId,
              name: fd.get('name'),
              price: Number(fd.get('price')),
              coinType: Number(fd.get('coinType')),
              tab: Number(fd.get('tab')),
              quantity: Number(fd.get('quantity')),
              description: fd.get('description'),
            });
            toast(r.message);
            closeModal();
            renderShop();
          } catch (err) { toast(err.message, true); }
        };
      };
    });
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 4. THEMES MANAGER (full 4K lossless + particles + custom upload)
  // ═════════════════════════════════════════════════════════════════════════
  async function renderThemes() {
    const st = await api('/api/theme-admin/state');
    liveText.textContent = `Theme: ${st.theme?.name || st.activeTheme}`;
    const pOpts = [
      ['auto', 'Tự động theo Theme'],
      ['snow', '❄ Tuyết Noel'],
      ['petals', '🌸 Hoa Tết'],
      ['spooky', '👻 Đêm Halloween'],
      ['none', 'Tắt hiệu ứng'],
    ];

    view.innerHTML = `
      <div class="ac-panel">
        <div class="ac-panel-head" style="margin-bottom:10px">
          <h2>Hiệu Ứng Thời Tiết Sảnh</h2>
          <div class="ac-chips" id="th-particles">
            ${pOpts.map(([k, l]) => `<button type="button" class="ac-chip ${st.particles === k ? 'is-on' : ''}" data-p="${k}">${l}</button>`).join('')}
          </div>
        </div>
        <div class="ac-muted" style="font-size:12px">Thay đổi theme &amp; hiệu ứng tự động đồng bộ trực tiếp tới mọi trình duyệt đang mở game (kèm bộ 4 công trình + 8 bộ nút UI theo chủ đề).</div>
      </div>

      <div class="ac-theme-grid">
        ${st.themes.map(t => {
          const isAct = st.activeTheme === t.id;
          const is4k = (t.imageWidth || 0) >= 3000;
          const isHd = (t.imageWidth || 0) >= 1800;
          return `
            <article class="ac-theme-card ${isAct ? 'is-active' : ''}" data-tid="${esc(t.id)}">
              <div class="ac-thumb" data-t-view="${esc(t.id)}">
                <img src="${esc(t.image)}?t=${st.updatedAt || 1}" alt="${esc(t.name)}" loading="lazy" decoding="async">
                <span class="ac-tbadge">${esc(t.tag || 'Theme')}</span>
                ${isAct ? `<span class="ac-tbadge is-live">ĐANG HIỂN THỊ</span>` : ''}
                ${t.imageWidth ? `<span class="ac-tbadge is-res ${isHd ? 'is-hd' : ''}">${t.imageWidth}×${t.imageHeight}${is4k ? ' · 4K' : isHd ? ' · HD' : ' · Nén thấp'} · ${fmtBytes(t.fileSize)}</span>` : ''}
              </div>
              <div class="ac-theme-body">
                <h3>${esc(t.name)}</h3>
                <p>${esc(t.description || '')}</p>
                <div class="ac-theme-actions">
                  <button type="button" class="ac-btn ${isAct ? 'is-success' : 'is-accent'}" ${isAct ? 'disabled' : ''} data-t-apply="${esc(t.id)}">${isAct ? '✓ Đang sử dụng' : 'Áp dụng ngay'}</button>
                  ${t.id !== 'default' ? `<button type="button" class="ac-btn is-primary is-sm" data-t-rep="${esc(t.id)}">Thay ảnh 4K</button>` : ''}
                  <button type="button" class="ac-btn is-ghost is-sm" data-t-view="${esc(t.id)}">Xem</button>
                  ${!t.builtin ? `<button type="button" class="ac-btn is-danger is-sm" data-t-del="${esc(t.id)}">Xóa</button>` : ''}
                </div>
              </div>
            </article>
          `;
        }).join('')}
      </div>

      <div class="ac-panel">
        <div class="ac-panel-head"><h2>Tải Lên Theme Mới (Tùy Chỉnh · Tối đa 30 MB · Giữ Nguyên Gốc 4K)</h2></div>
        <form id="f-th-up" class="ac-grid-2">
          <label class="ac-dropzone" id="th-dz">
            <input type="file" id="th-file" accept="image/png,image/jpeg,image/webp" hidden>
            <img id="th-prev" alt="" hidden>
            <div id="th-copy"><strong>Kéo thả hoặc nhấn để chọn ảnh 4K (PNG/JPG/WebP)</strong><div class="ac-muted" style="margin-top:6px;font-size:12px">Giữ nguyên độ phân giải gốc không nén</div></div>
          </label>
          <div class="ac-form-grid" style="grid-template-columns:1fr">
            <div class="ac-field"><label>Tên Theme</label><input class="ac-input" name="name" placeholder="Ví dụ: Đảo Trung Thu…" required maxlength="60"></div>
            <div class="ac-field"><label>Mô tả ngắn</label><input class="ac-input" name="description" placeholder="Mô tả giao diện sự kiện" maxlength="180"></div>
            <div class="ac-field"><label>Hiệu ứng mặc định</label>
              <select class="ac-select" name="defaultParticles">
                <option value="none">Không hiệu ứng</option>
                <option value="snow">❄ Tuyết rơi (Noel)</option>
                <option value="petals">🌸 Hoa rơi (Tết)</option>
                <option value="spooky">👻 Đêm Halloween</option>
              </select>
            </div>
            <button type="submit" class="ac-btn is-accent">⬆️ Tải lên &amp; Áp dụng Theme</button>
          </div>
        </form>
      </div>
    `;

    document.getElementById('th-particles').onclick = async e => {
      const b = e.target.closest('[data-p]');
      if (!b) return;
      try { const r = await api('/api/theme-admin/select', { themeId: st.activeTheme, particles: b.dataset.p }); notifyLiveClients(); toast(r.message); renderThemes(); }
      catch (err) { toast(err.message, true); }
    };
    view.querySelectorAll('[data-t-apply]').forEach(b => {
      b.onclick = async () => {
        try { const r = await api('/api/theme-admin/select', { themeId: b.dataset.tApply, particles: st.particles }); notifyLiveClients(); toast(r.message); renderThemes(); }
        catch (err) { toast(err.message, true); }
      };
    });
    view.querySelectorAll('[data-t-rep]').forEach(b => {
      b.onclick = () => {
        replaceTargetTheme = st.themes.find(t => t.id === b.dataset.tRep);
        replaceInput.value = '';
        replaceInput.click();
      };
    });
    view.querySelectorAll('[data-t-del]').forEach(b => {
      b.onclick = async () => {
        if (!confirm('Xóa theme tùy chỉnh này?')) return;
        try { const r = await api('/api/theme-admin/delete', { themeId: b.dataset.tDel }); notifyLiveClients(); toast(r.message); renderThemes(); }
        catch (err) { toast(err.message, true); }
      };
    });
    view.querySelectorAll('[data-t-view]').forEach(el => {
      el.onclick = () => {
        const t = st.themes.find(x => x.id === el.dataset.tView);
        if (!t) return;
        openModal(t.name, `<img src="${esc(t.image)}?t=${st.updatedAt || 1}" style="width:100%;border-radius:10px;max-height:66vh;object-fit:contain;background:#040812"><p class="ac-muted" style="margin:0">${esc(t.description || '')}</p>`);
      };
    });

    pendingUploadUrl = '';
    const fi = document.getElementById('th-file');
    const pv = document.getElementById('th-prev');
    const cp = document.getElementById('th-copy');
    const pick = f => {
      if (!f) return;
      if (f.size > 30 * 1024 * 1024) return toast('Ảnh vượt quá 30 MB.', true);
      const r = new FileReader();
      r.onload = () => { pendingUploadUrl = String(r.result || ''); pv.src = pendingUploadUrl; pv.hidden = false; cp.hidden = true; };
      r.readAsDataURL(f);
    };
    fi.onchange = () => pick(fi.files[0]);
    const dz = document.getElementById('th-dz');
    dz.ondragover = e => e.preventDefault();
    dz.ondrop = e => { e.preventDefault(); pick(e.dataTransfer.files[0]); };
    document.getElementById('f-th-up').onsubmit = async e => {
      e.preventDefault();
      if (!pendingUploadUrl) return toast('Vui lòng chọn ảnh trước.', true);
      const fd = new FormData(e.target);
      try {
        const r = await api('/api/theme-admin/upload', {
          name: fd.get('name'),
          description: fd.get('description'),
          defaultParticles: fd.get('defaultParticles'),
          activate: true,
          dataUrl: pendingUploadUrl,
        });
        pendingUploadUrl = '';
        notifyLiveClients();
        toast(r.message);
        renderThemes();
      } catch (err) { toast(err.message, true); }
    };
  }

  replaceInput.onchange = () => {
    const f = replaceInput.files[0], target = replaceTargetTheme;
    replaceTargetTheme = null;
    if (!f || !target) return;
    if (f.size > 30 * 1024 * 1024) return toast('Ảnh vượt quá 30 MB.', true);
    toast(`Đang tải ảnh gốc "${f.name}" cho ${target.name}…`);
    const r = new FileReader();
    r.onload = async () => {
      try {
        const res = await api('/api/theme-admin/replace', { themeId: target.id, dataUrl: String(r.result || '') });
        notifyLiveClients();
        toast(res.message);
        if (activeTab === 'themes') renderThemes();
      } catch (err) { toast(err.message, true); }
    };
    r.readAsDataURL(f);
  };

  // ═════════════════════════════════════════════════════════════════════════
  // 5. EVENTS & GIFT CODES
  // ═════════════════════════════════════════════════════════════════════════
  async function renderEvents() {
    const [evRes, gcRes] = await Promise.all([
      api('/api/admin-center/events'),
      api('/api/admin-center/giftcodes'),
    ]);
    const cfg = evRes.config;

    view.innerHTML = `
      <div class="ac-panel">
        <div class="ac-panel-head">
          <h2>Bật / Tắt Biểu Tượng Sự Kiện Trên Sảnh (Áp Dụng Live)</h2>
          <button type="button" class="ac-btn is-accent is-sm" id="ev-save-btn">💾 Lưu Cấu Hình Sự Kiện</button>
        </div>
        <div class="ac-toggle-grid" id="ev-toggles">
          ${evRes.eventDefs.map(ev => `
            <label class="ac-toggle-row">
              <div><span>${esc(ev.label)}</span><small>Vị trí: ${ev.group === 'top' ? 'Thanh trên' : ev.group === 'left' ? 'Cột trái' : 'Cột phải'}</small></div>
              <input type="checkbox" data-ev-id="${esc(ev.id)}" ${cfg.enabledEvents[ev.id] !== false ? 'checked' : ''}>
            </label>
          `).join('')}
        </div>
        <div class="ac-form-grid" style="margin-top:16px">
          <div class="ac-field is-full"><label>Tin nhắn chào mừng trong kênh Chat sảnh</label><input class="ac-input" id="ev-welcome" value="${esc(cfg.chatWelcome)}"></div>
          <div class="ac-field is-full"><label>Dòng cảnh báo đỏ phía trên khung Chat</label><input class="ac-input" id="ev-warning" value="${esc(cfg.chatWarning)}"></div>
        </div>
      </div>

      <div class="ac-panel">
        <div class="ac-panel-head" style="flex-wrap:wrap;gap:8px">
          <h2>Quản Lý Mã Gift Code (Nhận Quà Trực Tiếp Trong Mục ĐỔI → GIFT CODE)</h2>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <button type="button" class="ac-btn is-accent is-sm" id="gc-batch-btn">🎯 Tạo Code Cá Nhân (Random Event)</button>
            <button type="button" class="ac-btn is-primary is-sm" id="gc-new-btn">+ Tạo Gift Code Chung</button>
          </div>
        </div>
        <div class="ac-toolbar" style="margin-bottom:10px;gap:8px;flex-wrap:wrap">
          <div class="ac-chips" id="gc-filter-chips">
            <button type="button" class="ac-chip is-on" data-gcf="all">Tất cả (${gcRes.codes.length})</button>
            <button type="button" class="ac-chip" data-gcf="shared">🌐 Code chung (${gcRes.codes.filter(c => !c.personal).length})</button>
            <button type="button" class="ac-chip" data-gcf="personal">🎯 Code cá nhân (${gcRes.codes.filter(c => !!c.personal).length})</button>
            <button type="button" class="ac-chip" data-gcf="unused">✅ Chưa dùng (${gcRes.codes.filter(c => Object.keys(c.redeemedBy || {}).length === 0).length})</button>
            <button type="button" class="ac-chip" data-gcf="used">✔ Đã dùng (${gcRes.codes.filter(c => Object.keys(c.redeemedBy || {}).length > 0).length})</button>
          </div>
          <input type="search" id="gc-q" class="ac-input" style="min-width:210px;margin-left:auto" placeholder="Tìm mã / mô tả / tài khoản đã dùng…">
          <button type="button" class="ac-btn is-ghost is-sm" id="gc-copy-filtered">📋 Copy mã đang lọc</button>
        </div>
        <div id="gc-batches-bar" style="margin-bottom:10px"></div>
        <div class="ac-table-wrap" style="max-height:540px">
          <table class="ac-table">
            <thead><tr><th>Mã Code</th><th>Loại / Mô tả</th><th>Phần thưởng</th><th>Đã dùng / Giới hạn</th><th>Hạn dùng</th><th>Trạng thái</th><th>Thao tác</th></tr></thead>
            <tbody id="gc-tbody"></tbody>
          </table>
        </div>
      </div>
    `;

    let gcFilter = 'all';
    let gcQuery = '';
    const formatGcRewards = (c) => (c.rewards || []).map(r => r.kind === 'currency'
      ? `${r.id === 'cash' ? 'Xu' : r.id === 'gift' ? 'Xu Khóa' : 'Bạc'} x${fmtNum(r.quantity)}`
      : `${r.kind.toUpperCase()} #${r.id} x${r.quantity}`).join(' · ');

    const getFilteredCodes = () => {
      const ql = gcQuery.trim().toLowerCase();
      return (gcRes.codes || []).filter(c => {
        const used = Object.keys(c.redeemedBy || {}).length;
        if (gcFilter === 'shared' && c.personal) return false;
        if (gcFilter === 'personal' && !c.personal) return false;
        if (gcFilter === 'unused' && used > 0) return false;
        if (gcFilter === 'used' && used === 0) return false;
        if (ql) {
          const users = Object.keys(c.redeemedBy || {}).join(' ');
          const hay = `${c.code} ${c.description || ''} ${c.batchId || ''} ${users}`.toLowerCase();
          if (!hay.includes(ql)) return false;
        }
        return true;
      });
    };

    const showGeneratedBatchModal = (title, codes, metaText) => {
      const text = codes.join('\n');
      openModal(title, `
        <div style="display:flex;flex-direction:column;gap:10px">
          <div class="ac-muted" style="font-size:13px">${esc(metaText)}</div>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <button type="button" class="ac-btn is-accent" id="gc-res-copy">📋 Copy Toàn Bộ (${codes.length} mã)</button>
            <button type="button" class="ac-btn is-primary" id="gc-res-dl">⬇ Tải File .TXT</button>
          </div>
          <textarea id="gc-res-text" class="ac-textarea ac-mono" rows="12" readonly style="font-size:13px;line-height:1.55;color:#ffd85c">${esc(text)}</textarea>
        </div>
      `);
      document.getElementById('gc-res-copy').onclick = async () => {
        try {
          await navigator.clipboard.writeText(text);
          toast(`📋 Đã copy ${codes.length} mã Gift Code!`);
        } catch {
          const ta = document.getElementById('gc-res-text');
          ta.select();
          document.execCommand('copy');
          toast(`📋 Đã copy ${codes.length} mã Gift Code!`);
        }
      };
      document.getElementById('gc-res-dl').onclick = () => {
        const blob = new Blob([text + '\n'], { type: 'text/plain;charset=utf-8' });
        const a = document.createElement('a');
        a.href = URL.createObjectURL(blob);
        a.download = `giftcodes_event_${codes.length}.txt`;
        a.click();
        setTimeout(() => URL.revokeObjectURL(a.href), 2000);
      };
    };

    const renderBatchesBar = () => {
      const bar = document.getElementById('gc-batches-bar');
      if (!bar) return;
      const byBatch = new Map();
      for (const c of (gcRes.codes || [])) {
        if (!c.batchId) continue;
        if (!byBatch.has(c.batchId)) {
          byBatch.set(c.batchId, { id: c.batchId, label: c.batchLabel || c.description || c.batchId, total: 0, unused: [] });
        }
        const b = byBatch.get(c.batchId);
        b.total++;
        if (Object.keys(c.redeemedBy || {}).length === 0) b.unused.push(c.code);
      }
      if (!byBatch.size) { bar.innerHTML = ''; return; }
      bar.innerHTML = `
        <div style="display:flex;flex-wrap:wrap;gap:8px;padding:8px 10px;border-radius:10px;background:rgba(245,158,11,0.08);border:1px solid rgba(251,191,36,0.28)">
          <strong style="font-size:12px;color:#fcd34d;width:100%">🎯 Các đợt Gift Code cá nhân (${byBatch.size} đợt):</strong>
          ${[...byBatch.values()].map(b => `
            <div style="display:inline-flex;align-items:center;gap:6px;padding:4px 8px;border-radius:8px;background:rgba(15,23,42,0.75);border:1px solid rgba(148,163,184,0.25);font-size:12px">
              <span><strong>${esc(b.label)}</strong> · còn <b style="color:#4ade80">${b.unused.length}</b>/${b.total}</span>
              <button type="button" class="ac-btn is-ghost is-sm" data-batch-copy="${esc(b.id)}" style="padding:2px 6px;font-size:11px">📋 Copy chưa dùng</button>
              <button type="button" class="ac-btn is-danger is-sm" data-batch-del="${esc(b.id)}" style="padding:2px 6px;font-size:11px">🗑 Xóa đợt</button>
            </div>
          `).join('')}
        </div>
      `;
      bar.querySelectorAll('[data-batch-copy]').forEach(btn => {
        btn.onclick = () => {
          const b = byBatch.get(btn.dataset.batchCopy);
          if (!b || !b.unused.length) { toast('Đợt này không còn mã chưa sử dụng.', true); return; }
          showGeneratedBatchModal(`Mã chưa dùng · ${b.label}`, b.unused, `Còn ${b.unused.length}/${b.total} mã chưa có người nhập.`);
        };
      });
      bar.querySelectorAll('[data-batch-del]').forEach(btn => {
        btn.onclick = async () => {
          const b = byBatch.get(btn.dataset.batchDel);
          if (!b || !confirm(`Xóa toàn bộ ${b.total} mã trong đợt "${b.label}"?`)) return;
          try {
            const r = await api('/api/admin-center/giftcodes/delete-batch', { batchId: b.id });
            toast(r.message);
            renderEvents();
          } catch (err) { toast(err.message, true); }
        };
      });
    };

    const renderGcTable = () => {
      const rows = getFilteredCodes();
      const tbody = document.getElementById('gc-tbody');
      if (!tbody) return;
      tbody.innerHTML = rows.map(c => {
        const redeemedUsers = Object.keys(c.redeemedBy || {});
        const used = redeemedUsers.length;
        const rText = formatGcRewards(c);
        const typeTag = c.personal
          ? `<span class="ac-tag" style="background:rgba(245,158,11,0.18);color:#fcd34d;border-color:rgba(251,191,36,0.4)">🎯 Cá nhân</span>`
          : `<span class="ac-tag">🌐 Chung</span>`;
        const usedDetail = c.personal && redeemedUsers.length > 0
          ? `<div class="ac-muted" style="font-size:11px">Đã nhập: ${esc(redeemedUsers.join(', '))}</div>`
          : '';
        return `
          <tr>
            <td class="ac-mono">
              <strong style="color:#ffd85c;font-size:13.5px">${esc(c.code)}</strong>
              <button type="button" class="ac-btn is-ghost is-sm" data-gc-copy="${esc(c.code)}" title="Copy mã" style="padding:1px 5px;font-size:11px;margin-left:4px">📋</button>
            </td>
            <td>${typeTag} <span style="margin-left:4px">${esc(c.description || '')}</span></td>
            <td style="font-size:12px">${esc(rText)}</td>
            <td>${used} / ${c.maxUses || '∞'}${usedDetail}</td>
            <td class="ac-muted">${esc(c.expiresAt || 'Vô hạn')}</td>
            <td><span class="ac-tag ${c.enabled ? 'is-ok' : 'is-off'}">${c.enabled ? 'Đang bật' : 'Đang tắt'}</span></td>
            <td>
              <div class="ac-row-actions">
                <button class="ac-btn ${c.enabled ? 'is-ghost' : 'is-success'} is-sm" data-gc-tog="${esc(c.code)}" data-next="${c.enabled ? 0 : 1}">${c.enabled ? 'Tắt' : 'Bật'}</button>
                <button class="ac-btn is-danger is-sm" data-gc-del="${esc(c.code)}">Xóa</button>
              </div>
            </td>
          </tr>
        `;
      }).join('') || '<tr><td colspan="7" class="ac-muted">Không có mã Gift Code nào khớp bộ lọc.</td></tr>';

      tbody.querySelectorAll('[data-gc-copy]').forEach(b => {
        b.onclick = async () => {
          try { await navigator.clipboard.writeText(b.dataset.gcCopy); toast(`📋 Đã copy mã ${b.dataset.gcCopy}`); }
          catch { toast(b.dataset.gcCopy); }
        };
      });
      tbody.querySelectorAll('[data-gc-tog]').forEach(b => {
        b.onclick = async () => {
          try { const r = await api('/api/admin-center/giftcodes/toggle', { code: b.dataset.gcTog, enabled: b.dataset.next === '1' }); toast(r.message); renderEvents(); }
          catch (err) { toast(err.message, true); }
        };
      });
      tbody.querySelectorAll('[data-gc-del]').forEach(b => {
        b.onclick = async () => {
          if (!confirm(`Xóa mã Gift Code "${b.dataset.gcDel}"?`)) return;
          try { const r = await api('/api/admin-center/giftcodes/delete', { code: b.dataset.gcDel }); toast(r.message); renderEvents(); }
          catch (err) { toast(err.message, true); }
        };
      });
    };

    renderBatchesBar();
    renderGcTable();

    document.getElementById('gc-filter-chips').onclick = e => {
      const b = e.target.closest('[data-gcf]');
      if (!b) return;
      gcFilter = b.dataset.gcf;
      document.querySelectorAll('#gc-filter-chips .ac-chip').forEach(c => c.classList.toggle('is-on', c === b));
      renderGcTable();
    };
    document.getElementById('gc-q').oninput = e => { gcQuery = e.target.value; renderGcTable(); };
    document.getElementById('gc-copy-filtered').onclick = () => {
      const list = getFilteredCodes().map(c => c.code);
      if (!list.length) { toast('Không có mã nào để copy.', true); return; }
      showGeneratedBatchModal(`Danh sách Gift Code đang lọc (${list.length} mã)`, list, 'Mỗi dòng là 1 mã Gift Code.');
    };

    document.getElementById('ev-save-btn').onclick = async () => {
      const enabledEvents = {};
      view.querySelectorAll('[data-ev-id]').forEach(ch => { enabledEvents[ch.dataset.evId] = ch.checked; });
      try {
        const r = await api('/api/admin-center/events/save', {
          enabledEvents,
          chatWelcome: document.getElementById('ev-welcome').value,
          chatWarning: document.getElementById('ev-warning').value,
        });
        notifyLiveClients();
        toast(r.message);
      } catch (err) { toast(err.message, true); }
    };

    document.getElementById('gc-batch-btn').onclick = async () => {
      if (!cachedCatalog) cachedCatalog = await api('/api/admin-center/catalog');
      openModal('🎯 Tạo Hàng Loạt Gift Code Cá Nhân (Random Event)', `
        <form id="f-gc-batch" class="ac-form-grid">
          <div class="ac-field"><label>Tiền tố mã (VD: EVENT, VIP, TET)</label><input class="ac-input ac-mono" name="prefix" value="EVENT" maxlength="12" style="text-transform:uppercase" required></div>
          <div class="ac-field"><label>Số lượng mã cần tạo (1–200)</label><input class="ac-input" name="count" type="number" min="1" max="200" value="10" required></div>
          <div class="ac-field"><label>Độ dài phần ngẫu nhiên</label>
            <select class="ac-select" name="codeLen">
              <option value="6">6 ký tự (VD: EVENT-7K9M2P)</option>
              <option value="8" selected>8 ký tự (VD: EVENT-7K9M2P4X)</option>
              <option value="10">10 ký tự (bảo mật cao)</option>
            </select>
          </div>
          <div class="ac-field"><label>Hạn sử dụng (tùy chọn)</label><input class="ac-input" name="expiresAt" type="date"></div>
          <div class="ac-field is-full">
            <label style="display:flex;align-items:center;gap:8px;cursor:pointer;color:#fcd34d">
              <input type="checkbox" name="onePerAccountInBatch" checked style="width:16px;height:16px;accent-color:#f59e0b">
              <span><strong>Mỗi tài khoản chỉ được nhập tối đa 1 mã trong đợt Event này</strong> (chống 1 người gom nhiều mã cùng đợt)</span>
            </label>
          </div>
          <div class="ac-field"><label>Xu (Cash)</label><input class="ac-input" name="cash" type="number" min="0" value="2000"></div>
          <div class="ac-field"><label>Xu Khóa (Gift)</label><input class="ac-input" name="gift" type="number" min="0" value="5000"></div>
          <div class="ac-field"><label>Bạc (Golden)</label><input class="ac-input" name="golden" type="number" min="0" value="100000"></div>
          <div class="ac-field"><label>Tặng kèm Tank (tùy chọn)</label>
            <select class="ac-select" name="tankId"><option value="0">— Không —</option>${cachedCatalog.tanks.map(t => `<option value="${t.id}">#${t.id} · ${esc(t.name)}</option>`).join('')}</select>
          </div>
          <div class="ac-field"><label>Tặng kèm Vật phẩm (tùy chọn)</label>
            <select class="ac-select" name="itemId"><option value="0">— Không —</option>${cachedCatalog.items.map(i => `<option value="${i.id}">#${i.id} · ${esc(i.name)}</option>`).join('')}</select>
          </div>
          <div class="ac-field"><label>Số lượng Vật phẩm</label><input class="ac-input" name="itemQty" type="number" min="1" value="1"></div>
          <div class="ac-field is-full"><label>Tên / Mô tả sự kiện (hiện trong thư quà của người chơi)</label><input class="ac-input" name="description" value="Quà trúng thưởng Sự Kiện Bang Bang 43" required></div>
          <div class="ac-field is-full"><button type="submit" class="ac-btn is-accent">🎲 Tạo Danh Sách Mã Cá Nhân (Mỗi Mã 1 Lượt)</button></div>
        </form>
      `);
      document.getElementById('f-gc-batch').onsubmit = async e => {
        e.preventDefault();
        const fd = new FormData(e.target);
        try {
          const r = await api('/api/admin-center/giftcodes/generate-batch', {
            prefix: fd.get('prefix'),
            count: Number(fd.get('count')),
            codeLen: Number(fd.get('codeLen')),
            onePerAccountInBatch: !!e.target.onePerAccountInBatch.checked,
            expiresAt: fd.get('expiresAt'),
            cash: Number(fd.get('cash')),
            gift: Number(fd.get('gift')),
            golden: Number(fd.get('golden')),
            tankId: Number(fd.get('tankId')),
            itemId: Number(fd.get('itemId')),
            itemQty: Number(fd.get('itemQty')),
            description: fd.get('description'),
          });
          toast(r.message);
          await renderEvents();
          showGeneratedBatchModal(
            `🎯 Đã tạo ${r.codes.length} mã Gift Code cá nhân`,
            r.codes,
            `Mỗi mã chỉ nhập được đúng 1 lần duy nhất${r.onePerAccountInBatch ? ' · Mỗi tài khoản chỉ nhận tối đa 1 mã trong đợt này' : ''}.`
          );
        } catch (err) { toast(err.message, true); }
      };
    };

    document.getElementById('gc-new-btn').onclick = async () => {
      if (!cachedCatalog) cachedCatalog = await api('/api/admin-center/catalog');
      openModal('Tạo / Sửa Mã Gift Code Chung', `
        <form id="f-gc" class="ac-form-grid">
          <div class="ac-field"><label>Mã Gift Code (VD: TET2026)</label><input class="ac-input ac-mono" name="code" required placeholder="BANGBANG43" style="text-transform:uppercase"></div>
          <div class="ac-field"><label>Giới hạn lượt (0 = không giới hạn)</label><input class="ac-input" name="maxUses" type="number" min="0" value="0"></div>
          <div class="ac-field"><label>Hạn sử dụng (tùy chọn)</label><input class="ac-input" name="expiresAt" type="date"></div>
          <div class="ac-field"><label>Xu (Cash)</label><input class="ac-input" name="cash" type="number" min="0" value="5000"></div>
          <div class="ac-field"><label>Xu Khóa (Gift)</label><input class="ac-input" name="gift" type="number" min="0" value="2000"></div>
          <div class="ac-field"><label>Bạc (Golden)</label><input class="ac-input" name="golden" type="number" min="0" value="50000"></div>
          <div class="ac-field"><label>Tặng kèm Tank (tùy chọn)</label>
            <select class="ac-select" name="tankId"><option value="0">— Không —</option>${cachedCatalog.tanks.map(t => `<option value="${t.id}">#${t.id} · ${esc(t.name)}</option>`).join('')}</select>
          </div>
          <div class="ac-field"><label>Tặng kèm Vật phẩm (tùy chọn)</label>
            <select class="ac-select" name="itemId"><option value="0">— Không —</option>${cachedCatalog.items.map(i => `<option value="${i.id}">#${i.id} · ${esc(i.name)}</option>`).join('')}</select>
          </div>
          <div class="ac-field"><label>Số lượng Vật phẩm</label><input class="ac-input" name="itemQty" type="number" min="1" value="1"></div>
          <div class="ac-field is-full"><label>Mô tả quà tặng</label><input class="ac-input" name="description" value="Quà sự kiện Bang Bang 43"></div>
          <div class="ac-field is-full"><button type="submit" class="ac-btn is-accent">🎁 Lưu Gift Code</button></div>
        </form>
      `);
      document.getElementById('f-gc').onsubmit = async e => {
        e.preventDefault();
        const fd = new FormData(e.target);
        try {
          const r = await api('/api/admin-center/giftcodes/save', {
            code: fd.get('code'),
            maxUses: Number(fd.get('maxUses')),
            expiresAt: fd.get('expiresAt'),
            cash: Number(fd.get('cash')),
            gift: Number(fd.get('gift')),
            golden: Number(fd.get('golden')),
            tankId: Number(fd.get('tankId')),
            itemId: Number(fd.get('itemId')),
            itemQty: Number(fd.get('itemQty')),
            description: fd.get('description'),
            enabled: true,
          });
          toast(r.message);
          closeModal();
          renderEvents();
        } catch (err) { toast(err.message, true); }
      };
    };
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 6. MAIL & BROADCAST GIFTS
  // ═════════════════════════════════════════════════════════════════════════
  async function renderMail() {
    const [uRes, mRes, catRes, bRes] = await Promise.all([
      cachedUsers ? Promise.resolve({ users: cachedUsers }) : api('/api/admin-center/users?lite=1'),
      api('/api/admin-center/mail'),
      cachedCatalog ? Promise.resolve(cachedCatalog) : api('/api/admin-center/catalog'),
      api('/api/admin-center/broadcast').catch(() => ({ announcement: null, history: [] })),
    ]);
    cachedUsers = uRes.users;
    cachedCatalog = catRes;
    const chars = uRes.users.filter(u => u.profileId && !u.deleted);
    const prePid = window._prefillMailProfile || (chars[0]?.profileId || '');
    window._prefillMailProfile = null;
    const activeAnn = bRes.announcement || null;
    const annHistory = bRes.history || [];

    view.innerHTML = `
      <div class="ac-panel">
        <div class="ac-panel-head">
          <h2>📢 Thông Báo Toàn Server (Banner Loa + Âm Thanh)</h2>
          ${activeAnn ? `<button type="button" class="ac-btn is-danger is-sm" id="bc-clear-btn">✕ Tắt Thông Báo Hiện Tại</button>` : ''}
        </div>
        ${activeAnn ? `
          <div style="margin-bottom:12px;padding:10px 14px;border-radius:10px;background:rgba(56,189,248,0.14);border:1px solid rgba(125,211,252,0.4);display:flex;align-items:center;justify-content:space-between;gap:12px">
            <div>
              <span style="font-size:11px;font-weight:800;color:#7dd3fc;text-transform:uppercase">Đang hiển thị trên toàn server</span>
              <div style="font-size:15px;font-weight:800;color:#fff;margin-top:2px">📢 ${esc(activeAnn.text)}</div>
            </div>
            <span class="ac-muted" style="font-size:12px;white-space:nowrap">${activeAnn.durationSec > 0 ? activeAnn.durationSec + 's' : 'Đang ghim'} · ${activeAnn.sound ? '🔊 Có âm thanh' : '🔇 Im lặng'}</span>
          </div>
        ` : ''}
        <form id="f-broadcast" class="ac-form-grid">
          <div class="ac-field is-full">
            <label>Nội dung thông báo (hiển thị ngay lập tức ở Sảnh, Phòng &amp; Trong Trận)</label>
            <input class="ac-input" name="text" id="bc-text" required maxlength="240" placeholder="Ví dụ: Server bảo trì tí nhé ae">
            <div style="display:flex;flex-wrap:wrap;gap:6px;margin-top:8px">
              <button type="button" class="ac-btn is-ghost is-sm bc-preset" data-msg="Server bảo trì tí nhé ae">🔧 Bảo trì tí nhé ae</button>
              <button type="button" class="ac-btn is-ghost is-sm bc-preset" data-msg="Server chuẩn bị bảo trì sau 5 phút, ae vui lòng hoàn tất trận đấu nhé!">⏰ Bảo trì sau 5 phút</button>
              <button type="button" class="ac-btn is-ghost is-sm bc-preset" data-msg="Chúc toàn thể anh em chơi game Bang Bang 43 vui vẻ!">🎉 Chúc ae vui vẻ</button>
            </div>
          </div>
          <div class="ac-field">
            <label>Thời gian hiển thị</label>
            <select class="ac-select" name="durationSec">
              <option value="10">10 giây</option>
              <option value="15" selected>15 giây (Mặc định)</option>
              <option value="30">30 giây</option>
              <option value="60">60 giây</option>
              <option value="0">📌 Ghim liên tục đến khi Admin tắt</option>
            </select>
          </div>
          <div class="ac-field" style="display:flex;align-items:flex-end;padding-bottom:6px">
            <label style="display:flex;align-items:center;gap:8px;cursor:pointer;margin:0">
              <input type="checkbox" name="sound" checked style="width:16px;height:16px">
              <span>🔊 Phát âm thanh chuông thông báo cho tất cả người chơi</span>
            </label>
          </div>
          <div class="ac-field is-full">
            <button type="submit" class="ac-btn is-primary">📢 Phát Thông Báo Toàn Server Ngay</button>
          </div>
        </form>
        ${annHistory.length ? `
          <div style="margin-top:12px;border-top:1px solid rgba(255,255,255,0.08);padding-top:10px">
            <div class="ac-muted" style="font-size:12px;margin-bottom:6px">Lịch sử thông báo gần đây:</div>
            <div style="display:flex;flex-direction:column;gap:4px">
              ${annHistory.slice(0, 5).map(h => `
                <div style="font-size:12.5px;display:flex;justify-content:space-between;gap:8px;color:#cbd5e1">
                  <span>📢 ${esc(h.text)}</span>
                  <span class="ac-muted">${fmtTime(h.createdMs)} · ${h.durationSec > 0 ? h.durationSec + 's' : 'Ghim'}</span>
                </div>
              `).join('')}
            </div>
          </div>
        ` : ''}
      </div>

      <div class="ac-panel">
        <div class="ac-panel-head"><h2>Gửi Thư Quà (Vào Hòm Thư Trong Game)</h2></div>
        <form id="f-mail" class="ac-form-grid">
          <div class="ac-field"><label>Người nhận</label>
            <select class="ac-select" name="target" id="m-target">
              <option value="single">1 Nhân vật cụ thể</option>
              <option value="all">📢 TẤT CẢ nhân vật (${chars.length} người)</option>
            </select>
          </div>
          <div class="ac-field" id="m-pid-wrap"><label>Chọn nhân vật</label>
            <input class="ac-input" id="m-char-search" type="search" placeholder="🔍 Tìm tên / username / ID nhân vật..." style="margin-bottom:6px">
            <select class="ac-select" name="profileId" id="m-pid-select">
              ${chars.map(c => `<option value="${c.profileId}" ${String(c.profileId) === String(prePid) ? 'selected' : ''}>${esc(c.username)} — ${esc(c.name)} (#${c.profileId})</option>`).join('')}
            </select>
          </div>
          <div class="ac-field"><label>Tiêu đề thư</label><input class="ac-input" name="subject" required maxlength="80" value="Quà Tặng Từ Quản Trị Viên"></div>
          <div class="ac-field"><label>Xu (Cash)</label><input class="ac-input" name="cash" type="number" min="0" value="0"></div>
          <div class="ac-field"><label>Xu Khóa (Gift)</label><input class="ac-input" name="gift" type="number" min="0" value="0"></div>
          <div class="ac-field"><label>Bạc (Golden)</label><input class="ac-input" name="golden" type="number" min="0" value="0"></div>

          <div class="ac-field is-full" style="background:rgba(15,23,42,0.55);border:1px solid rgba(96,165,250,0.28);border-radius:10px;padding:12px">
            <div style="display:flex;flex-wrap:wrap;gap:8px;align-items:center;justify-content:space-between;margin-bottom:10px">
              <strong style="font-size:13.5px;color:#fde047">🎁 Tìm &amp; Đính Kèm Nhiều Vật Phẩm / Trứng / Pet / Tank (tối đa 16 dòng/thư)</strong>
              <div style="display:flex;flex-wrap:wrap;gap:6px" id="m-cat-tabs">
                <button type="button" class="ac-btn is-sm is-primary" data-mcat="all">Tất cả (${catRes.items.length + catRes.tanks.length})</button>
                <button type="button" class="ac-btn is-sm" data-mcat="box">🥚 Trứng / Hộp (${catRes.items.filter(i => i.category === 'box' || /trứng|rương|hộp/i.test(i.name)).length})</button>
                <button type="button" class="ac-btn is-sm" data-mcat="helper">🐾 Pet / Trợ thủ (${catRes.items.filter(i => i.category === 'helper').length})</button>
                <button type="button" class="ac-btn is-sm" data-mcat="tank">🚀 Tank (${catRes.tanks.length + catRes.items.filter(i => i.category === 'tank_item').length})</button>
                <button type="button" class="ac-btn is-sm" data-mcat="other">🎒 Vật phẩm khác</button>
              </div>
            </div>
            <div style="display:flex;gap:8px;margin-bottom:8px;flex-wrap:wrap">
              <input class="ac-input" id="m-item-search" type="search" placeholder="🔍 Tìm tên hoặc ID (vd: trứng, giao long, pet, vé quét, x2, bóng, 8000006, 10000118)..." style="flex:1;min-width:240px">
              <input class="ac-input" id="m-add-qty" type="number" min="1" max="999999" value="1" title="Số lượng mặc định khi bấm + Thêm" style="width:110px" placeholder="Số lượng">
            </div>
            <div id="m-search-results" style="max-height:210px;overflow-y:auto;display:grid;grid-template-columns:repeat(auto-fill,minmax(270px,1fr));gap:6px;padding:4px;background:rgba(2,6,23,0.45);border-radius:8px;border:1px solid rgba(148,163,184,0.18)"></div>

            <div style="margin-top:12px;padding-top:10px;border-top:1px solid rgba(148,163,184,0.2)">
              <div style="display:flex;justify-content:space-between;align-items:center;margin-bottom:6px">
                <span style="font-size:12.5px;font-weight:700;color:#93c5fd">📦 Danh sách đã đính kèm (<span id="m-attach-count">0</span> món):</span>
                <button type="button" class="ac-btn is-sm is-danger" id="m-attach-clear" hidden>Xóa hết</button>
              </div>
              <div id="m-attach-list" style="display:flex;flex-wrap:wrap;gap:6px;min-height:28px;align-items:center">
                <span class="ac-muted" style="font-size:12px">Chưa đính kèm vật phẩm/tank nào. Tìm phía trên và bấm "+ Thêm".</span>
              </div>
            </div>
          </div>

          <div class="ac-field is-full"><label>Nội dung thư</label><textarea class="ac-textarea" name="body">Chúc bạn chơi game Bang Bang 43 vui vẻ!</textarea></div>
          <div class="ac-field is-full"><button type="submit" class="ac-btn is-accent">✉️ Gửi Thư Quà Ngay</button></div>
        </form>
      </div>

      <div class="ac-panel">
        <div class="ac-panel-head"><h2>Thư Đang Có Trong Hệ Thống (${mRes.mails.length})</h2></div>
        <div class="ac-table-wrap">
          <table class="ac-table">
            <thead><tr><th>Người nhận</th><th>Tiêu đề</th><th>Quà đính kèm</th><th>Ngày gửi</th><th>Trạng thái</th><th></th></tr></thead>
            <tbody>
              ${(() => {
                const itemNameById = new Map((catRes.items || []).map(i => [String(i.id), i.name]));
                const tankNameById = new Map((catRes.tanks || []).map(t => [String(t.id), t.name]));
                return mRes.mails.map(m => {
                const rText = (m.rewards || []).map(r => {
                  if (r.kind === 'currency') return `${r.id === 'cash' ? 'Xu' : r.id === 'gift' ? 'Xu Khóa' : 'Bạc'} x${fmtNum(r.quantity)}`;
                  if (r.kind === 'tank') return `${tankNameById.get(String(r.id)) || `Tank #${r.id}`} x${r.quantity}`;
                  const iname = itemNameById.get(String(r.id));
                  return iname ? `${iname} (#${r.id}) x${fmtNum(r.quantity)}` : `${r.kind} #${r.id} x${fmtNum(r.quantity)}`;
                }).join(', ');
                return `
                  <tr>
                    <td><strong>${esc(m.recipient)}</strong> <span class="ac-muted">(${esc(m.username)})</span></td>
                    <td>${esc(m.subject)}</td>
                    <td style="font-size:12px">${esc(rText)}</td>
                    <td class="ac-muted">${fmtTime(m.createdAt)}</td>
                    <td><span class="ac-tag ${m.claimedAt ? 'is-ok' : 'is-warn'}">${m.claimedAt ? 'Đã nhận' : 'Chờ nhận'}</span></td>
                    <td><button class="ac-btn is-danger is-sm" data-m-del="${esc(m.id)}">Xóa</button></td>
                  </tr>
                `;
              }).join('');
              })() || '<tr><td colspan="6" class="ac-muted">Hòm thư hệ thống đang trống.</td></tr>'}
            </tbody>
          </table>
        </div>
      </div>
    `;

    const selT = document.getElementById('m-target');
    const pidWrap = document.getElementById('m-pid-wrap');
    selT.onchange = () => { pidWrap.style.display = selT.value === 'all' ? 'none' : ''; };

    // Vietnamese diacritic-insensitive search helper
    const normSearch = (s) => String(s || '').normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/đ/g, 'd').replace(/Đ/g, 'D').toLowerCase();

    // Live character dropdown search
    const charSearchInp = document.getElementById('m-char-search');
    const pidSel = document.getElementById('m-pid-select');
    if (charSearchInp && pidSel) {
      charSearchInp.oninput = () => {
        const q = normSearch(charSearchInp.value.trim());
        const curVal = pidSel.value;
        const filtered = q
          ? chars.filter(c => normSearch(`${c.username} ${c.name} ${c.profileId}`).includes(q))
          : chars;
        pidSel.innerHTML = filtered.map(c =>
          `<option value="${c.profileId}" ${String(c.profileId) === String(curVal) ? 'selected' : ''}>${esc(c.username)} — ${esc(c.name)} (#${c.profileId})</option>`
        ).join('') || '<option value="0">— Không tìm thấy nhân vật —</option>';
      };
    }

    // Searchable Multi-Item, Egg, Pet & Tank Attachment Picker
    const badgeFor = (e) => {
      if (e.kind === 'tank') return { label: 'TANK', cls: 'is-warn' };
      if (e.category === 'box' || /trứng|rương|hộp/i.test(e.name)) return { label: 'TRỨNG/HỘP', cls: 'is-warn' };
      if (e.category === 'helper') return { label: 'PET', cls: 'is-ok' };
      if (e.category === 'tank_item') return { label: 'THẺ TANK', cls: 'is-warn' };
      if (e.category === 'skin') return { label: 'SKIN', cls: 'is-ok' };
      return { label: 'ITEM', cls: 'is-ok' };
    };
    const allCatalogEntries = [
      ...catRes.tanks.map(t => ({ kind: 'tank', category: 'tank', id: Number(t.id), name: t.name, search: normSearch(`${t.id} ${t.name} tank`) })),
      ...catRes.items.map(i => {
        const cat = String(i.category || 'material');
        const isEgg = cat === 'box' || /trứng|rương|hộp/i.test(i.name);
        return {
          kind: 'item', category: cat, isEgg, id: Number(i.id), name: i.name,
          search: normSearch(`${i.id} ${i.name} ${cat} ${isEgg ? 'trung egg hop ruong' : ''} ${cat === 'helper' ? 'pet tro thu' : ''}`),
        };
      }),
    ];
    const attachments = []; // [{kind, category, id, name, quantity}]
    let activeCat = 'all';

    const searchInp = document.getElementById('m-item-search');
    const addQtyInp = document.getElementById('m-add-qty');
    const resultsBox = document.getElementById('m-search-results');
    const attachList = document.getElementById('m-attach-list');
    const attachCount = document.getElementById('m-attach-count');
    const attachClear = document.getElementById('m-attach-clear');

    const renderAttachments = () => {
      attachCount.textContent = String(attachments.length);
      attachClear.hidden = attachments.length === 0;
      if (!attachments.length) {
        attachList.innerHTML = '<span class="ac-muted" style="font-size:12px">Chưa đính kèm vật phẩm/tank nào. Tìm phía trên và bấm "+ Thêm".</span>';
        return;
      }
      attachList.innerHTML = attachments.map((a, idx) => {
        const b = badgeFor(a);
        return `
        <div style="display:inline-flex;align-items:center;gap:6px;padding:4px 8px;border-radius:8px;background:${a.kind === 'tank' ? 'rgba(245,158,11,0.18)' : 'rgba(56,189,248,0.16)'};border:1px solid ${a.kind === 'tank' ? 'rgba(250,204,21,0.5)' : 'rgba(56,189,248,0.45)'};font-size:12px">
          <span class="ac-tag ${b.cls}" style="font-size:10px;padding:1px 5px">${b.label}</span>
          <strong>#${a.id} · ${esc(a.name)}</strong>
          ${a.kind === 'tank'
            ? '<span class="ac-muted">x1</span>'
            : `<input type="number" min="1" max="999999" value="${a.quantity}" data-att-qty="${idx}" style="width:68px;padding:2px 5px;border-radius:5px;border:1px solid rgba(148,163,184,0.4);background:#0f172a;color:#fff;font-size:12px">`
          }
          <button type="button" data-att-rm="${idx}" style="background:none;border:none;color:#f87171;font-weight:900;cursor:pointer;font-size:14px;padding:0 2px" title="Xóa món này">×</button>
        </div>
      `;
      }).join('');
      attachList.querySelectorAll('[data-att-qty]').forEach(inp => {
        inp.onchange = () => {
          const i = Number(inp.dataset.attQty);
          if (attachments[i]) attachments[i].quantity = Math.max(1, Math.min(999999, Number(inp.value) || 1));
        };
      });
      attachList.querySelectorAll('[data-att-rm]').forEach(btn => {
        btn.onclick = () => {
          attachments.splice(Number(btn.dataset.attRm), 1);
          renderAttachments();
        };
      });
    };

    const addAttachment = (entry) => {
      const qty = entry.kind === 'tank' ? 1 : Math.max(1, Math.min(999999, Number(addQtyInp?.value) || 1));
      const existing = attachments.find(a => a.kind === entry.kind && a.id === entry.id);
      if (existing) {
        if (entry.kind === 'tank') {
          toast(`Tank ${entry.name} đã có trong danh sách đính kèm!`);
          return;
        }
        existing.quantity = Math.min(999999, existing.quantity + qty);
      } else {
        if (attachments.length >= 16) {
          toast('Tối đa 16 món quà đính kèm mỗi thư!', true);
          return;
        }
        attachments.push({ kind: entry.kind, category: entry.category, id: entry.id, name: entry.name, quantity: qty });
      }
      renderAttachments();
    };

    const renderSearchResults = () => {
      const q = normSearch((searchInp?.value || '').trim());
      const tokens = q ? q.split(/\s+/).filter(Boolean) : [];
      const matches = allCatalogEntries.filter(e => {
        if (activeCat === 'box' && !e.isEgg) return false;
        if (activeCat === 'helper' && e.category !== 'helper') return false;
        if (activeCat === 'tank' && e.kind !== 'tank' && e.category !== 'tank_item') return false;
        if (activeCat === 'other' && (e.kind === 'tank' || e.category === 'tank_item' || e.category === 'helper' || e.isEgg)) return false;
        return tokens.every(tok => e.search.includes(tok));
      });
      const shown = matches.slice(0, 60);
      if (!shown.length) {
        resultsBox.innerHTML = '<div class="ac-muted" style="padding:10px;font-size:12px">Không tìm thấy vật phẩm / Trứng / Pet / Tank phù hợp.</div>';
        return;
      }
      resultsBox.innerHTML = shown.map((e, i) => {
        const b = badgeFor(e);
        return `
        <div style="display:flex;align-items:center;justify-content:space-between;gap:6px;padding:5px 8px;border-radius:6px;background:rgba(30,41,59,0.75);border:1px solid rgba(148,163,184,0.16);font-size:12px">
          <div style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap" title="#${e.id} · ${esc(e.name)}">
            <span class="ac-tag ${b.cls}" style="font-size:9.5px;padding:1px 4px;margin-right:4px">${b.label}</span>
            <span class="ac-muted">#${e.id}</span> <strong>${esc(e.name)}</strong>
          </div>
          <button type="button" class="ac-btn is-sm is-primary" data-pick-idx="${i}" style="flex-shrink:0;padding:3px 8px">+ Thêm</button>
        </div>
      `;
      }).join('') + (matches.length > 60 ? `<div class="ac-muted" style="grid-column:1/-1;font-size:11.5px;padding:4px 8px">Đang hiển thị 60 / ${matches.length} kết quả — hãy gõ thêm từ khóa hoặc ID để lọc nhanh hơn.</div>` : '');
      resultsBox.querySelectorAll('[data-pick-idx]').forEach(btn => {
        btn.onclick = () => addAttachment(shown[Number(btn.dataset.pickIdx)]);
      });
    };

    view.querySelectorAll('#m-cat-tabs [data-mcat]').forEach(btn => {
      btn.onclick = () => {
        activeCat = btn.dataset.mcat;
        view.querySelectorAll('#m-cat-tabs [data-mcat]').forEach(b => b.classList.toggle('is-primary', b === btn));
        renderSearchResults();
      };
    });
    if (searchInp) searchInp.oninput = renderSearchResults;
    if (attachClear) attachClear.onclick = () => { attachments.length = 0; renderAttachments(); };
    renderSearchResults();
    renderAttachments();

    view.querySelectorAll('.bc-preset').forEach(btn => {
      btn.onclick = () => {
        const inp = document.getElementById('bc-text');
        if (inp) { inp.value = btn.dataset.msg || ''; inp.focus(); }
      };
    });
    const bcClear = document.getElementById('bc-clear-btn');
    if (bcClear) {
      bcClear.onclick = async () => {
        try {
          const r = await api('/api/admin-center/broadcast/clear', {});
          toast(r.message);
          renderMail();
        } catch (err) { toast(err.message, true); }
      };
    }
    const fBc = document.getElementById('f-broadcast');
    if (fBc) {
      fBc.onsubmit = async e => {
        e.preventDefault();
        const fd = new FormData(e.target);
        try {
          const r = await api('/api/admin-center/broadcast/send', {
            text: fd.get('text'),
            durationSec: Number(fd.get('durationSec')),
            sound: fd.get('sound') === 'on',
          });
          toast(r.message);
          renderMail();
        } catch (err) { toast(err.message, true); }
      };
    }

    document.getElementById('f-mail').onsubmit = async e => {
      e.preventDefault();
      const fd = new FormData(e.target);
      if (fd.get('target') === 'all' && !confirm(`Gửi thư quà này tới TẤT CẢ ${chars.length} nhân vật?`)) return;
      try {
        const r = await api('/api/admin-center/mail/send', {
          target: fd.get('target'),
          profileId: Number(fd.get('profileId')),
          subject: fd.get('subject'),
          body: fd.get('body'),
          cash: Number(fd.get('cash')),
          gift: Number(fd.get('gift')),
          golden: Number(fd.get('golden')),
          attachments: attachments.map(a => ({ kind: a.kind, id: a.id, quantity: a.quantity })),
        });
        toast(r.message);
        renderMail();
      } catch (err) { toast(err.message, true); }
    };

    view.querySelectorAll('[data-m-del]').forEach(b => {
      b.onclick = async () => {
        if (!confirm('Xóa thư này?')) return;
        try { const r = await api('/api/admin-center/mail/delete', { mailId: b.dataset.mDel }); toast(r.message); renderMail(); }
        catch (err) { toast(err.message, true); }
      };
    });
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 7. COMMUNITY (GUILDS, RANKINGS, WORLD BOSS)
  // ═════════════════════════════════════════════════════════════════════════
  async function renderCommunity() {
    const d = await api('/api/admin-center/community');
    view.innerHTML = `
      <div class="ac-panel">
        <div class="ac-panel-head">
          <h2>Bang Hội / Guild (${d.guilds.length})</h2>
          <button type="button" class="ac-btn is-danger is-sm" id="g-clear-all-btn">🗑 Xóa Toàn Bộ Dữ Liệu Guild</button>
        </div>
        <div class="ac-table-wrap">
          <table class="ac-table">
            <thead><tr><th>ID</th><th>Tên Guild</th><th>Cấp</th><th>Thành viên</th><th>Thông báo</th><th>Thao tác</th></tr></thead>
            <tbody>
              ${d.guilds.map(g => `
                <tr>
                  <td class="ac-mono">#${g.id}</td>
                  <td><strong>${esc(g.name)}</strong></td>
                  <td>Lv.${g.level}</td>
                  <td>${g.members}</td>
                  <td class="ac-muted">${esc(g.notice || '—')}</td>
                  <td>
                    <div class="ac-row-actions">
                      <button class="ac-btn is-primary is-sm" data-g-edit="${g.id}">Sửa</button>
                      <button class="ac-btn is-danger is-sm" data-g-del="${g.id}" data-g-name="${esc(g.name)}">🗑 Xóa</button>
                    </div>
                  </td>
                </tr>
              `).join('') || '<tr><td colspan="6" class="ac-muted">Chưa có Guild nào.</td></tr>'}
            </tbody>
          </table>
        </div>
      </div>

      <div class="ac-grid-2">
        <div class="ac-panel">
          <div class="ac-panel-head"><h2>Bảng Xếp Hạng Mùa Giải</h2></div>
          <div class="ac-table-wrap" style="max-height:380px">
            <table class="ac-table">
              <thead><tr><th>#</th><th>Người chơi</th><th>Điểm</th><th>T/B</th><th></th></tr></thead>
              <tbody>
                ${d.ranks.map((r, i) => `
                  <tr>
                    <td><strong>${i + 1}</strong></td>
                    <td>${esc(r.name)} ${r.isBot ? '<span class="ac-tag">BOT</span>' : ''}</td>
                    <td style="color:#ffd85c;font-weight:800">${r.rating}</td>
                    <td class="ac-muted">${r.wins}/${r.losses}</td>
                    <td><button class="ac-btn is-ghost is-sm" data-r-edit="${r.seasonId}|${esc(r.entryKey)}|${r.rating}|${esc(r.name)}">Sửa</button></td>
                  </tr>
                `).join('') || '<tr><td colspan="5" class="ac-muted">Chưa có dữ liệu xếp hạng.</td></tr>'}
              </tbody>
            </table>
          </div>
        </div>

        <div class="ac-panel">
          <div class="ac-panel-head"><h2>Boss Thế Giới (Sát Thương Cao Nhất)</h2></div>
          <div class="ac-table-wrap" style="max-height:380px">
            <table class="ac-table">
              <thead><tr><th>Lượt</th><th>Người chơi</th><th>Sát thương</th><th>Mốc</th></tr></thead>
              <tbody>
                ${d.worldBossScores.map(s => `
                  <tr>
                    <td class="ac-mono">#${s.round_id}</td>
                    <td><strong>${esc(s.name)}</strong></td>
                    <td style="color:#ff9468;font-weight:800">${fmtNum(s.damage)}</td>
                    <td>${s.attained}</td>
                  </tr>
                `).join('') || '<tr><td colspan="4" class="ac-muted">Chưa có lượt đánh Boss.</td></tr>'}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    `;

    document.getElementById('g-clear-all-btn').onclick = async () => {
      if (!confirm('⚠️ XÓA TOÀN BỘ DỮ LIỆU GUILD?\n\nTất cả Bang Hội, thành viên, đơn xin vào và lời mời Guild sẽ bị xóa sạch!')) return;
      try {
        const r = await api('/api/admin-center/guilds/clear', {});
        toast(r.message);
        renderCommunity();
      } catch (err) { toast(err.message, true); }
    };

    view.querySelectorAll('[data-g-del]').forEach(b => {
      b.onclick = async () => {
        const gid = Number(b.dataset.gDel);
        const gname = b.dataset.gName || `#${gid}`;
        if (!confirm(`Xóa vĩnh viễn Guild "${gname}" (#${gid})?`)) return;
        try {
          const r = await api('/api/admin-center/guild/delete', { id: gid });
          toast(r.message);
          renderCommunity();
        } catch (err) { toast(err.message, true); }
      };
    });

    view.querySelectorAll('[data-g-edit]').forEach(b => {
      b.onclick = () => {
        const g = d.guilds.find(x => x.id === Number(b.dataset.gEdit));
        openModal(`Sửa Guild · ${g.name}`, `
          <form id="f-g" class="ac-form-grid">
            <div class="ac-field"><label>Tên Guild</label><input class="ac-input" name="name" value="${esc(g.name)}" required></div>
            <div class="ac-field"><label>Cấp Guild</label><input class="ac-input" name="level" type="number" min="1" max="20" value="${g.level}"></div>
            <div class="ac-field is-full"><label>Thông báo Guild</label><textarea class="ac-textarea" name="notice">${esc(g.notice || '')}</textarea></div>
            <div class="ac-field is-full"><button type="submit" class="ac-btn is-accent">Lưu Guild</button></div>
          </form>
        `);
        document.getElementById('f-g').onsubmit = async e => {
          e.preventDefault();
          const fd = new FormData(e.target);
          try {
            const r = await api('/api/admin-center/guild/update', { id: g.id, name: fd.get('name'), level: Number(fd.get('level')), notice: fd.get('notice') });
            toast(r.message);
            closeModal();
            renderCommunity();
          } catch (err) { toast(err.message, true); }
        };
      };
    });

    view.querySelectorAll('[data-r-edit]').forEach(b => {
      b.onclick = async () => {
        const [sid, key, cur, name] = b.dataset.rEdit.split('|');
        const val = prompt(`Nhập điểm xếp hạng (1000–32767) cho ${name}:`, cur);
        if (val === null) return;
        try {
          const r = await api('/api/admin-center/rank/update', { seasonId: Number(sid), entryKey: key, rating: Number(val) });
          toast(r.message);
          renderCommunity();
        } catch (err) { toast(err.message, true); }
      };
    });
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 8B. TANK BALANCE (STATS & SKILLS BUFF / NERF)
  // ═════════════════════════════════════════════════════════════════════════
  async function renderBalance(preserveData = false) {
    if (!preserveData || !balanceState.data) {
      balanceState.data = await api('/api/admin-center/balance/tanks');
    }
    const d = balanceState.data;
    const sum = d.summary || {};
    const q = (balanceState.q || '').trim().toLowerCase();
    const filtered = (d.tanks || []).filter(t => {
      if (balanceState.filter === 'modified' && t.balanceStatus === 'none') return false;
      if (balanceState.filter === 'buff' && t.balanceStatus !== 'buff' && t.balanceStatus !== 'mixed') return false;
      if (balanceState.filter === 'nerf' && t.balanceStatus !== 'nerf' && t.balanceStatus !== 'mixed') return false;
      if (q && !t.name.toLowerCase().includes(q) && !String(t.tankId).includes(q) && !(t.role || '').toLowerCase().includes(q)) return false;
      return true;
    });
    if (!balanceState.selectedId || !d.tanks.some(t => t.tankId === balanceState.selectedId)) {
      balanceState.selectedId = (filtered[0] || d.tanks[0])?.tankId || 0;
    }
    const sel = d.tanks.find(t => t.tankId === balanceState.selectedId) || filtered[0] || null;

    const badgeLabel = s => s === 'buff' ? 'BUFF' : s === 'nerf' ? 'NERF' : s === 'mixed' ? 'MIXED' : 'Mặc định';

    const previewStatVal = (key, baseVal, pct) => {
      const p = Number(pct || 0);
      const factor = Math.max(0.15, 1 + p / 100);
      let v = Math.max(1, Math.round(Number(baseVal || 0) * factor));
      if (key === 'iFireInterv') v = Math.max(150, v);
      if (key === 'iSpeed') v = Math.max(40, Math.min(600, v));
      return v;
    };

    view.innerHTML = `
      <div class="ac-kpi-grid" style="margin-bottom:16px">
        <div class="ac-kpi"><span>Tổng Số Tank</span><strong>${fmtNum(sum.total)}</strong><small>Áp dụng tức thì cho trận đấu</small></div>
        <div class="ac-kpi"><span>Tank Đã Cân Bằng</span><strong>${fmtNum(sum.modified)}</strong><small>Lưu bền vững trong tank_balance.json</small></div>
        <div class="ac-kpi"><span style="color:#5ef296">Đang Buff</span><strong style="color:#5ef296">${fmtNum(sum.buffed)}</strong><small>Tăng sức mạnh</small></div>
        <div class="ac-kpi"><span style="color:#ff8a8a">Đang Nerf</span><strong style="color:#ff8a8a">${fmtNum(sum.nerfed)}</strong><small>Giảm sức mạnh</small></div>
        <div class="ac-kpi"><span style="color:#ffd166">Điều Chỉnh Hỗn Hợp</span><strong style="color:#ffd166">${fmtNum(sum.mixed)}</strong><small>Vừa Buff vừa Nerf</small></div>
      </div>

      <div class="ac-bal-layout">
        <div class="ac-panel ac-bal-list-panel">
          <div class="ac-panel-head" style="margin-bottom:4px">
            <h2>Danh Sách Tank (${filtered.length})</h2>
            ${sum.modified > 0 ? `<button type="button" class="ac-btn is-danger is-sm" id="bal-reset-all">↺ Reset Tất Cả</button>` : ''}
          </div>
          <input type="search" id="bal-search" class="ac-input" placeholder="Tìm tên tank hoặc ID…" value="${esc(balanceState.q)}">
          <div class="ac-bal-filters">
            ${[['all', 'Tất cả'], ['modified', `Đã chỉnh (${sum.modified || 0})`], ['buff', 'Buff'], ['nerf', 'Nerf']].map(([fid, lbl]) => `
              <button type="button" class="ac-bal-filter${balanceState.filter === fid ? ' is-active' : ''}" data-bfilter="${fid}">${lbl}</button>
            `).join('')}
          </div>
          <div class="ac-bal-list">
            ${filtered.map(t => `
              <button type="button" class="ac-bal-item${sel && t.tankId === sel.tankId ? ' is-selected' : ''}" data-btank="${t.tankId}">
                <div style="min-width:0">
                  <div class="ac-bal-item-name">${esc(t.name)}</div>
                  <div class="ac-bal-item-sub">#${t.tankId} · LV.${t.previewLevel} HP ${fmtNum(t.effectiveStats.iHp)} · ATK ${fmtNum(t.effectiveStats.iAttack)}</div>
                </div>
                <span class="ac-bal-badge is-${t.balanceStatus}">${badgeLabel(t.balanceStatus)}</span>
              </button>
            `).join('') || `<div class="ac-muted" style="padding:12px">Không tìm thấy tank phù hợp.</div>`}
          </div>
        </div>

        <div class="ac-panel">
          ${sel ? `
            <div class="ac-panel-head">
              <div>
                <h2 style="display:flex;align-items:center;gap:10px">
                  <span>${esc(sel.name)}</span>
                  <span class="ac-mono ac-muted" style="font-size:13px">#${sel.tankId}</span>
                  <span class="ac-bal-badge is-${sel.balanceStatus}">${badgeLabel(sel.balanceStatus)}</span>
                </h2>
                <div class="ac-muted" style="font-size:12px;margin-top:3px">
                  ${esc(sel.role || 'Chỉnh % chỉ số (áp dụng cho mọi cấp LV.1–LV.6), hệ số kỹ năng & thông số từng kỹ năng')}
                </div>
              </div>
              <button type="button" class="ac-btn is-danger is-sm" id="bal-reset-one">↺ Khôi phục mặc định</button>
            </div>

            <div class="ac-bal-presets">
              <button type="button" class="ac-btn is-sm" style="background:rgba(34,197,94,.22);border-color:#4ade80;color:#7ef5a8" data-bpreset="buff10">🔥 Buff Nhẹ (+10%)</button>
              <button type="button" class="ac-btn is-sm" style="background:rgba(34,197,94,.32);border-color:#22c55e;color:#9efac0" data-bpreset="buff20">⚡ Buff Mạnh (+20%)</button>
              <button type="button" class="ac-btn is-sm" style="background:rgba(239,68,68,.22);border-color:#f87171;color:#ff9e9e" data-bpreset="nerf10">🧊 Nerf Nhẹ (-10%)</button>
              <button type="button" class="ac-btn is-sm" style="background:rgba(239,68,68,.32);border-color:#ef4444;color:#ffb4b4" data-bpreset="nerf20">💀 Nerf Mạnh (-20%)</button>
              <button type="button" class="ac-btn is-ghost is-sm" data-bpreset="clear">0% Đưa về 0</button>
            </div>

            <form id="f-bal-save">
              <h3 style="margin:0 0 10px;font-size:14px;color:#8ad4ff">1. Chỉ Số Cơ Bản (% trên toàn bộ cấp LV.1–LV.6 · Xem trước tại LV.${sel.previewLevel})</h3>
              <div class="ac-bal-grid" style="margin-bottom:18px">
                ${(d.statFields || []).map(sf => {
                  const pct = Number(sel.override?.stats?.[sf.key] || 0);
                  const baseVal = Number(sel.baseStats?.[sf.key] || 0);
                  const effVal = previewStatVal(sf.key, baseVal, pct);
                  const cls = pct === 0 ? '' : ((sf.lowerIsBetter ? pct < 0 : pct > 0) ? 'is-buff' : 'is-nerf');
                  return `
                    <div class="ac-bal-stat-row" data-stat-row="${sf.key}" data-base="${baseVal}" data-low="${sf.lowerIsBetter ? 1 : 0}">
                      <div class="ac-bal-stat-top">
                        <strong>${esc(sf.label)}</strong>
                        <span class="ac-bal-diff ${cls}" data-diff="${sf.key}">
                          ${fmtNum(baseVal)} → ${fmtNum(effVal)} (${pct > 0 ? '+' : ''}${pct}%)
                        </span>
                      </div>
                      <div class="ac-bal-controls">
                        <input type="range" class="ac-bal-range" min="-60" max="150" step="1" value="${pct}" data-stat-range="${sf.key}">
                        <input type="number" class="ac-input ac-mono" min="-80" max="300" step="1" value="${pct}" data-stat-num="${sf.key}">
                      </div>
                    </div>
                  `;
                }).join('')}
              </div>

              <h3 style="margin:0 0 10px;font-size:14px;color:#ffd970">2. Hệ Số Kỹ Năng &amp; Giao Tranh (Áp Dụng Thực Tế Trong Trận)</h3>
              <div class="ac-bal-grid" style="margin-bottom:18px">
                ${(d.combatFields || []).map(cf => {
                  const pct = Number(sel.override?.combat?.[cf.key] || 0);
                  const cls = pct === 0 ? '' : ((cf.lowerIsBetter ? pct < 0 : pct > 0) ? 'is-buff' : 'is-nerf');
                  return `
                    <div class="ac-bal-stat-row" data-combat-row="${cf.key}" data-low="${cf.lowerIsBetter ? 1 : 0}">
                      <div class="ac-bal-stat-top">
                        <strong>${esc(cf.label)}</strong>
                        <span class="ac-bal-diff ${cls}" data-cdiff="${cf.key}">
                          ${pct > 0 ? '+' : ''}${pct}% (${(Math.max(0.15, 1 + pct / 100) * 100).toFixed(0)}%)
                        </span>
                      </div>
                      <div class="ac-bal-controls">
                        <input type="range" class="ac-bal-range" min="-60" max="150" step="1" value="${pct}" data-combat-range="${cf.key}">
                        <input type="number" class="ac-input ac-mono" min="-80" max="300" step="1" value="${pct}" data-combat-num="${cf.key}">
                      </div>
                    </div>
                  `;
                }).join('')}
              </div>

              <h3 style="margin:0 0 10px;font-size:14px;color:#a8f5c8">3. Thông Số Từng Kỹ Năng (Để trống = dùng giá trị gốc)</h3>
              <div style="margin-bottom:14px">
                ${(sel.skills || []).map(sk => {
                  const ov = sel.override?.skills?.[String(sk.skillId)] || {};
                  return `
                    <div class="ac-bal-skill-card" data-skill-id="${sk.skillId}">
                      <div class="ac-bal-skill-head">
                        <div>
                          <span class="ac-bal-badge is-none" style="margin-right:6px">${esc(sk.slotLabel)}</span>
                          <strong>${esc(sk.name)}</strong>
                          <span class="ac-mono ac-muted" style="font-size:11px;margin-left:6px">#${sk.skillId}</span>
                        </div>
                        <span class="ac-muted" style="font-size:11.5px">Gốc: CD ${fmtNum(sk.base.iCoolTime)}ms · Tầm ${fmtNum(sk.base.iRange)}</span>
                      </div>
                      <div class="ac-bal-skill-fields">
                        <div>
                          <label>Hồi chiêu (ms) · gốc ${sk.base.iCoolTime}</label>
                          <input type="number" class="ac-input ac-mono" min="0" max="300000" step="100" placeholder="${sk.base.iCoolTime}" value="${ov.iCoolTime ?? ''}" data-sk-field="iCoolTime">
                        </div>
                        <div>
                          <label>Tầm thi triển · gốc ${sk.base.iRange}</label>
                          <input type="number" class="ac-input ac-mono" min="0" max="5000" step="10" placeholder="${sk.base.iRange}" value="${ov.iRange ?? ''}" data-sk-field="iRange">
                        </div>
                        <div>
                          <label>Tầm bay đạn · gốc ${sk.base.iFlyRange}</label>
                          <input type="number" class="ac-input ac-mono" min="0" max="5000" step="10" placeholder="${sk.base.iFlyRange}" value="${ov.iFlyRange ?? ''}" data-sk-field="iFlyRange">
                        </div>
                        <div>
                          <label>Phạm vi AoE · gốc ${sk.base.iSelectRange}</label>
                          <input type="number" class="ac-input ac-mono" min="0" max="5000" step="10" placeholder="${sk.base.iSelectRange}" value="${ov.iSelectRange ?? ''}" data-sk-field="iSelectRange">
                        </div>
                      </div>
                    </div>
                  `;
                }).join('') || `<div class="ac-muted">Tank này chưa có danh sách kỹ năng trong SkillTemplate.</div>`}
              </div>

              <div class="ac-field is-full" style="margin-bottom:14px">
                <label>Ghi chú bản vá (Patch Note · tùy chọn)</label>
                <input type="text" class="ac-input" id="bal-note" maxlength="240" placeholder="VD: Buff Iron Man +10% HP, -15% hồi chiêu R..." value="${esc(sel.override?.note || '')}">
              </div>

              <div style="display:flex;gap:10px;align-items:center;flex-wrap:wrap">
                <button type="submit" class="ac-btn is-accent">💾 Lưu &amp; Áp Dụng Ngay (Hot-Reload)</button>
                <span class="ac-muted" style="font-size:12px">Áp dụng tức thì cho các trận mới &amp; toàn bộ battle worker không cần restart server.</span>
              </div>
            </form>
          ` : `<div class="ac-muted">Chọn một tank ở danh sách bên trái để chỉnh chỉ số và kỹ năng.</div>`}
        </div>
      </div>
    `;

    // Wire search & filters
    const searchInp = document.getElementById('bal-search');
    if (searchInp) {
      searchInp.oninput = () => {
        balanceState.q = searchInp.value;
        const pos = searchInp.selectionStart;
        renderBalance(true).then(() => {
          const next = document.getElementById('bal-search');
          if (next) { next.focus(); try { next.setSelectionRange(pos, pos); } catch {} }
        });
      };
    }
    view.querySelectorAll('[data-bfilter]').forEach(btn => {
      btn.onclick = () => { balanceState.filter = btn.dataset.bfilter; renderBalance(true); };
    });
    view.querySelectorAll('[data-btank]').forEach(btn => {
      btn.onclick = () => { balanceState.selectedId = Number(btn.dataset.btank); renderBalance(true); };
    });

    const resetAllBtn = document.getElementById('bal-reset-all');
    if (resetAllBtn) {
      resetAllBtn.onclick = async () => {
        if (!confirm('Khôi phục chỉ số & kỹ năng mặc định cho TẤT CẢ tank đã chỉnh?')) return;
        try {
          balanceState.data = await api('/api/admin-center/balance/reset', { all: true });
          toast(balanceState.data.message || 'Đã reset toàn bộ tank!');
          renderBalance(true);
        } catch (err) { toast(err.message, true); }
      };
    }

    if (!sel) return;

    const resetOneBtn = document.getElementById('bal-reset-one');
    if (resetOneBtn) {
      resetOneBtn.onclick = async () => {
        try {
          balanceState.data = await api('/api/admin-center/balance/reset', { tankId: sel.tankId });
          toast(balanceState.data.message || 'Đã khôi phục mặc định!');
          renderBalance(true);
        } catch (err) { toast(err.message, true); }
      };
    }

    // Live slider <-> input sync + diff preview
    const updateStatPreview = (key, rawVal) => {
      const row = view.querySelector(`[data-stat-row="${key}"]`);
      if (!row) return;
      const baseVal = Number(row.dataset.base || 0);
      const low = row.dataset.low === '1';
      const pct = Math.max(-80, Math.min(300, Number(rawVal || 0)));
      const eff = previewStatVal(key, baseVal, pct);
      const diffEl = row.querySelector(`[data-diff="${key}"]`);
      if (diffEl) {
        diffEl.textContent = `${fmtNum(baseVal)} → ${fmtNum(eff)} (${pct > 0 ? '+' : ''}${pct}%)`;
        diffEl.className = `ac-bal-diff ${pct === 0 ? '' : ((low ? pct < 0 : pct > 0) ? 'is-buff' : 'is-nerf')}`;
      }
      const rInp = row.querySelector(`[data-stat-range="${key}"]`);
      const nInp = row.querySelector(`[data-stat-num="${key}"]`);
      if (rInp) rInp.value = Math.max(-60, Math.min(150, pct));
      if (nInp) nInp.value = pct;
    };

    const updateCombatPreview = (key, rawVal) => {
      const row = view.querySelector(`[data-combat-row="${key}"]`);
      if (!row) return;
      const low = row.dataset.low === '1';
      const pct = Math.max(-80, Math.min(300, Number(rawVal || 0)));
      const diffEl = row.querySelector(`[data-cdiff="${key}"]`);
      if (diffEl) {
        diffEl.textContent = `${pct > 0 ? '+' : ''}${pct}% (${(Math.max(0.15, 1 + pct / 100) * 100).toFixed(0)}%)`;
        diffEl.className = `ac-bal-diff ${pct === 0 ? '' : ((low ? pct < 0 : pct > 0) ? 'is-buff' : 'is-nerf')}`;
      }
      const rInp = row.querySelector(`[data-combat-range="${key}"]`);
      const nInp = row.querySelector(`[data-combat-num="${key}"]`);
      if (rInp) rInp.value = Math.max(-60, Math.min(150, pct));
      if (nInp) nInp.value = pct;
    };

    view.querySelectorAll('[data-stat-range]').forEach(inp => {
      inp.oninput = () => updateStatPreview(inp.dataset.statRange, inp.value);
    });
    view.querySelectorAll('[data-stat-num]').forEach(inp => {
      inp.oninput = () => updateStatPreview(inp.dataset.statNum, inp.value);
    });
    view.querySelectorAll('[data-combat-range]').forEach(inp => {
      inp.oninput = () => updateCombatPreview(inp.dataset.combatRange, inp.value);
    });
    view.querySelectorAll('[data-combat-num]').forEach(inp => {
      inp.oninput = () => updateCombatPreview(inp.dataset.combatNum, inp.value);
    });

    // Quick Buff / Nerf Presets
    const PRESETS = {
      buff10: { stats: { iHp: 10, iAttack: 10, iEgAtk: 10, iArmor: 8, iEgArmor: 8 }, combat: { skillDamagePct: 10, skillCooldownPct: -10 } },
      buff20: { stats: { iHp: 20, iAttack: 20, iEgAtk: 20, iArmor: 15, iEgArmor: 15, iSpeed: 8 }, combat: { basicDamagePct: 15, skillDamagePct: 20, skillCooldownPct: -15 } },
      nerf10: { stats: { iHp: -10, iAttack: -10, iEgAtk: -10 }, combat: { skillDamagePct: -10, skillCooldownPct: 10 } },
      nerf20: { stats: { iHp: -20, iAttack: -20, iEgAtk: -20, iArmor: -12, iEgArmor: -12 }, combat: { basicDamagePct: -15, skillDamagePct: -20, skillCooldownPct: 20 } },
      clear:  { stats: {}, combat: {} },
    };
    view.querySelectorAll('[data-bpreset]').forEach(btn => {
      btn.onclick = () => {
        const p = PRESETS[btn.dataset.bpreset] || PRESETS.clear;
        (d.statFields || []).forEach(sf => updateStatPreview(sf.key, p.stats[sf.key] || 0));
        (d.combatFields || []).forEach(cf => updateCombatPreview(cf.key, p.combat[cf.key] || 0));
        if (btn.dataset.bpreset === 'clear') {
          view.querySelectorAll('[data-sk-field]').forEach(i => { i.value = ''; });
        }
      };
    });

    document.getElementById('f-bal-save').onsubmit = async e => {
      e.preventDefault();
      const stats = {};
      view.querySelectorAll('[data-stat-num]').forEach(inp => {
        const v = Number(inp.value || 0);
        if (v) stats[inp.dataset.statNum] = v;
      });
      const combat = {};
      view.querySelectorAll('[data-combat-num]').forEach(inp => {
        const v = Number(inp.value || 0);
        if (v) combat[inp.dataset.combatNum] = v;
      });
      const skills = {};
      view.querySelectorAll('[data-skill-id]').forEach(card => {
        const sid = card.dataset.skillId;
        const ov = {};
        card.querySelectorAll('[data-sk-field]').forEach(inp => {
          const raw = String(inp.value || '').trim();
          if (raw !== '') ov[inp.dataset.skField] = Number(raw);
        });
        if (Object.keys(ov).length) skills[sid] = ov;
      });
      const note = document.getElementById('bal-note')?.value || '';
      try {
        balanceState.data = await api('/api/admin-center/balance/save', {
          tankId: sel.tankId,
          stats,
          combat,
          skills,
          note,
        });
        toast(balanceState.data.message || 'Đã lưu cân bằng Tank!');
        renderBalance(true);
      } catch (err) {
        toast(err.message, true);
      }
    };
  }

  // ═════════════════════════════════════════════════════════════════════════
  // 8. SYSTEM & MATCH HISTORY
  // ═════════════════════════════════════════════════════════════════════════
  async function renderSystem() {
    const d = await api('/api/admin-center/system');
    view.innerHTML = `
      <div class="ac-panel">
        <div class="ac-panel-head"><h2>Cấu Hình Máy Chủ &amp; Đăng Ký</h2></div>
        <form id="f-sys" class="ac-form-grid">
          <div class="ac-field"><label>Địa chỉ Quảng bá (advertise_host.txt)</label><input class="ac-input ac-mono" name="advertiseHost" value="${esc(d.advertiseHost)}"></div>
          <div class="ac-field"><label>Cho phép tự đăng ký ở màn hình Login</label>
            <select class="ac-select" name="allowRegister">
              <option value="1" ${d.allowRegister ? 'selected' : ''}>Đang mở đăng ký</option>
              <option value="0" ${!d.allowRegister ? 'selected' : ''}>Tạm đóng đăng ký</option>
            </select>
          </div>
          <div class="ac-field" style="justify-content:flex-end">
            <div class="ac-row-actions">
              <button type="submit" class="ac-btn is-accent">💾 Lưu Cấu Hình</button>
              <button type="button" class="ac-btn is-danger" id="sys-clear-sess">Dọn ${d.sessionsCount} phiên</button>
            </div>
          </div>
        </form>
      </div>

      <div class="ac-panel">
        <div class="ac-panel-head"><h2>Lịch Sử 25 Trận Đấu Gần Nhất</h2></div>
        <div class="ac-table-wrap">
          <table class="ac-table">
            <thead><tr><th>Người chơi</th><th>Chế độ</th><th>Loại</th><th>Kết quả</th><th>Thời gian</th></tr></thead>
            <tbody>
              ${d.matches.map(m => `
                <tr>
                  <td><strong>${esc(m.username)}</strong></td>
                  <td>${esc(m.mode || '—')}</td>
                  <td><span class="ac-tag ${m.ranked ? 'is-warn' : ''}">${m.ranked ? 'Xếp hạng' : 'Thường'}</span></td>
                  <td>${esc(m.result || '—')}</td>
                  <td class="ac-muted">${fmtTime(m.endedMs)}</td>
                </tr>
              `).join('') || '<tr><td colspan="5" class="ac-muted">Chưa có trận đấu nào.</td></tr>'}
            </tbody>
          </table>
        </div>
      </div>
    `;

    document.getElementById('f-sys').onsubmit = async e => {
      e.preventDefault();
      const fd = new FormData(e.target);
      try {
        const r = await api('/api/admin-center/system/save', {
          advertiseHost: fd.get('advertiseHost'),
          allowRegister: fd.get('allowRegister') === '1',
        });
        toast(r.message);
        renderSystem();
      } catch (err) { toast(err.message, true); }
    };
    document.getElementById('sys-clear-sess').onclick = async () => {
      if (!confirm('Xóa tất cả phiên đăng nhập đang lưu (mọi trình duyệt sẽ cần đăng nhập lại)?')) return;
      try { const r = await api('/api/admin-center/system/save', { clearSessions: true }); toast(r.message); renderSystem(); }
      catch (err) { toast(err.message, true); }
    };
  }

  // ═════════════════════════════════════════════════════════════════════════
  // TAB: YOUTUBE MUSIC PLAYLIST (ORDERED)
  // ═════════════════════════════════════════════════════════════════════════
  let musicState = null;

  async function renderMusic() {
    if (!musicState) {
      musicState = await api('/api/admin-center/music');
    }
    const st = musicState;
    const tracks = Array.isArray(st.tracks) ? st.tracks : [];

    const draw = () => {
      const enabledCount = st.tracks.filter(t => t.enabled !== false).length;
      view.innerHTML = `
        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>Cài Đặt Trình Phát Nhạc Sảnh, Phòng &amp; Trong Trận</h2>
            <span class="ac-tag is-ok">${enabledCount}/${st.tracks.length} bài đang bật</span>
          </div>
          <div class="ac-toggle-grid" style="margin-bottom:14px">
            <label class="ac-toggle-row">
              <div><span>🎵 Bật trình phát nhạc YouTube</span><small>Hiển thị widget đĩa than xoay ở Sảnh, Phòng chờ &amp; Trong trận đấu</small></div>
              <input type="checkbox" id="mus-enabled" ${st.enabled ? 'checked' : ''}>
            </label>
            <label class="ac-toggle-row">
              <div><span>▶️ Tự động phát khi người chơi tương tác</span><small>Bắt đầu phát bài #1 ngay khi click vào trang</small></div>
              <input type="checkbox" id="mus-autoplay" ${st.autoplay ? 'checked' : ''}>
            </label>
            <label class="ac-toggle-row">
              <div><span>⚔️ Tạm dừng nhạc khi vào trận đấu</span><small>Mặc định tắt để nhạc phát liên tục cả trong trận đấu</small></div>
              <input type="checkbox" id="mus-pause-battle" ${st.pauseInBattle ? 'checked' : ''}>
            </label>
          </div>
          <div class="ac-music-vol-row">
            <label for="mus-def-vol"><strong>🔊 Âm lượng mặc định:</strong> <span id="mus-vol-val">${st.defaultVolume ?? 45}%</span></label>
            <input type="range" id="mus-def-vol" min="0" max="100" value="${st.defaultVolume ?? 45}" class="ac-bal-range" style="max-width:260px">
            <button type="button" class="ac-btn is-primary" id="mus-save-all">💾 Lưu toàn bộ Playlist &amp; Cài đặt</button>
          </div>
        </div>

        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>➕ Thêm Bài Hát YouTube Mới</h2>
            <span class="ac-muted" style="font-size:12px">Hỗ trợ link youtube.com/watch?v=..., youtu.be/..., shorts/... hoặc Video ID</span>
          </div>
          <form id="mus-add-form" class="ac-music-add-grid">
            <input type="text" id="mus-url-in" class="ac-input" placeholder="Dán link YouTube hoặc Video ID (VD: https://youtu.be/K4DyBUG242c)" required>
            <input type="text" id="mus-title-in" class="ac-input" placeholder="Tên bài hát (để trống sẽ tự lấy từ YouTube)">
            <button type="button" class="ac-btn is-ghost" id="mus-resolve-btn">🔍 Lấy tên</button>
            <button type="submit" class="ac-btn is-primary">+ Thêm bài</button>
          </form>
          <div id="mus-preview-note" class="ac-muted" style="font-size:12px;margin-top:8px"></div>
        </div>

        <div class="ac-panel">
          <div class="ac-panel-head">
            <h2>📀 Thứ Tự Phát Nhạc (${st.tracks.length} bài)</h2>
            <span class="ac-muted" style="font-size:12px">Phát đúng thứ tự từ #1 → #${Math.max(1, st.tracks.length)} rồi lặp lại</span>
          </div>
          <div class="ac-music-list" id="mus-list">
            ${st.tracks.length ? st.tracks.map((t, i) => `
              <div class="ac-music-row ${t.enabled === false ? 'is-off' : ''}" data-idx="${i}">
                <div class="ac-music-order">#${i + 1}</div>
                <div class="ac-music-disc-thumb" title="Xem trước đĩa than">
                  <img src="${esc(t.thumbnail || `https://i.ytimg.com/vi/${t.videoId}/hqdefault.jpg`)}" alt="" loading="lazy">
                </div>
                <div class="ac-music-info">
                  <input type="text" class="ac-input ac-music-title-edit" data-idx="${i}" value="${esc(t.title)}" aria-label="Tên bài #${i + 1}">
                  <div class="ac-music-meta">
                    <span class="ac-mono">${esc(t.videoId)}</span>
                    ${t.author ? ` · <span>${esc(t.author)}</span>` : ''}
                    · <a href="${esc(t.url || `https://www.youtube.com/watch?v=${t.videoId}`)}" target="_blank" rel="noopener" class="ac-auth-link">Mở YouTube ↗</a>
                  </div>
                </div>
                <div class="ac-music-actions">
                  <button type="button" class="ac-btn is-ghost is-sm" data-m-up="${i}" ${i === 0 ? 'disabled' : ''} title="Đẩy lên trước">▲</button>
                  <button type="button" class="ac-btn is-ghost is-sm" data-m-down="${i}" ${i === st.tracks.length - 1 ? 'disabled' : ''} title="Đẩy xuống sau">▼</button>
                  <button type="button" class="ac-btn is-sm ${t.enabled === false ? 'is-ghost' : 'is-primary'}" data-m-tog="${i}" title="Bật / Tắt bài này">${t.enabled === false ? 'Đang tắt' : 'Đang bật'}</button>
                  <button type="button" class="ac-btn is-danger is-sm" data-m-del="${i}" title="Xóa bài">🗑</button>
                </div>
              </div>
            `).join('') : '<div class="ac-muted" style="padding:18px;text-align:center">Chưa có bài hát nào. Hãy dán link YouTube ở khung phía trên để thêm!</div>'}
          </div>
        </div>
      `;

      const syncTitlesFromDom = () => {
        document.querySelectorAll('.ac-music-title-edit').forEach(inp => {
          const idx = Number(inp.dataset.idx);
          if (st.tracks[idx]) st.tracks[idx].title = inp.value.trim() || st.tracks[idx].title;
        });
      };

      const saveNow = async (msgOverride = '', { skipTitleSync = false } = {}) => {
        st.enabled = document.getElementById('mus-enabled').checked;
        st.autoplay = document.getElementById('mus-autoplay').checked;
        st.pauseInBattle = document.getElementById('mus-pause-battle').checked;
        st.defaultVolume = Number(document.getElementById('mus-def-vol').value || 45);
        if (!skipTitleSync) syncTitlesFromDom();
        // Stamp explicit 1-based order index on every track before persisting
        const orderedTracks = st.tracks.map((tr, idx) => ({ ...tr, order: idx + 1 }));
        const r = await api('/api/admin-center/music/save', {
          enabled: st.enabled,
          autoplay: st.autoplay,
          pauseInBattle: st.pauseInBattle,
          defaultVolume: st.defaultVolume,
          tracks: orderedTracks,
        });
        musicState = r;
        st.tracks = r.tracks;
        notifyLiveClients();
        toast(msgOverride || r.message);
        draw();
      };

      const volSlider = document.getElementById('mus-def-vol');
      const volLbl = document.getElementById('mus-vol-val');
      volSlider.oninput = () => {
        st.defaultVolume = Number(volSlider.value || 45);
        volLbl.textContent = `${st.defaultVolume}%`;
      };
      document.getElementById('mus-save-all').onclick = () => saveNow().catch(err => toast(err.message, true));

      const urlIn = document.getElementById('mus-url-in');
      const titleIn = document.getElementById('mus-title-in');
      const prevNote = document.getElementById('mus-preview-note');

      const resolveUrl = async () => {
        const raw = urlIn.value.trim();
        if (!raw) throw new Error('Vui lòng dán link YouTube hoặc Video ID.');
        prevNote.textContent = 'Đang lấy thông tin video từ YouTube…';
        const info = await api('/api/admin-center/music/resolve', { url: raw });
        if (!titleIn.value.trim()) titleIn.value = info.title || '';
        prevNote.innerHTML = info.warning
          ? `<span style="color:#ffd166">⚠️ ${esc(info.warning)}</span>`
          : `<span style="color:#5ef296">✓ Tìm thấy: <strong>${esc(info.title)}</strong> (${esc(info.author || info.videoId)})</span>`;
        return info;
      };

      document.getElementById('mus-resolve-btn').onclick = () => {
        resolveUrl().catch(err => { prevNote.textContent = ''; toast(err.message, true); });
      };

      document.getElementById('mus-add-form').onsubmit = async e => {
        e.preventDefault();
        try {
          const info = await resolveUrl();
          const customTitle = titleIn.value.trim() || info.title;
          st.tracks.push({
            id: 'trk_' + Date.now() + '_' + Math.random().toString(36).slice(2, 6),
            videoId: info.videoId,
            url: info.url,
            title: customTitle,
            author: info.author || '',
            thumbnail: info.thumbnail,
            enabled: true,
          });
          await saveNow(`Đã thêm "${customTitle}" vào vị trí #${st.tracks.length}!`);
        } catch (err) {
          toast(err.message, true);
        }
      };

      view.querySelectorAll('[data-m-up]').forEach(btn => {
        btn.onclick = () => {
          const i = Number(btn.dataset.mUp);
          if (i <= 0) return;
          syncTitlesFromDom();
          [st.tracks[i - 1], st.tracks[i]] = [st.tracks[i], st.tracks[i - 1]];
          saveNow(`Đã chuyển "${st.tracks[i - 1].title}" lên vị trí #${i}`, { skipTitleSync: true }).catch(err => toast(err.message, true));
        };
      });
      view.querySelectorAll('[data-m-down]').forEach(btn => {
        btn.onclick = () => {
          const i = Number(btn.dataset.mDown);
          if (i >= st.tracks.length - 1) return;
          syncTitlesFromDom();
          [st.tracks[i], st.tracks[i + 1]] = [st.tracks[i + 1], st.tracks[i]];
          saveNow(`Đã chuyển "${st.tracks[i + 1].title}" xuống vị trí #${i + 2}`, { skipTitleSync: true }).catch(err => toast(err.message, true));
        };
      });
      view.querySelectorAll('[data-m-tog]').forEach(btn => {
        btn.onclick = () => {
          const i = Number(btn.dataset.mTog);
          if (!st.tracks[i]) return;
          syncTitlesFromDom();
          st.tracks[i].enabled = st.tracks[i].enabled === false;
          saveNow(st.tracks[i].enabled ? 'Đã bật bài hát!' : 'Đã tắt bài hát!', { skipTitleSync: true }).catch(err => toast(err.message, true));
        };
      });
      view.querySelectorAll('[data-m-del]').forEach(btn => {
        btn.onclick = () => {
          const i = Number(btn.dataset.mDel);
          syncTitlesFromDom();
          const removed = st.tracks[i];
          if (!removed || !confirm(`Xóa "${removed.title}" khỏi danh sách nhạc?`)) return;
          st.tracks.splice(i, 1);
          saveNow(`Đã xóa "${removed.title}"`, { skipTitleSync: true }).catch(err => toast(err.message, true));
        };
      });
    };

    draw();
  }

  // ═════════════════════════════════════════════════════════════════════════
  // ADMIN AUTH EVENTS & BOOTSTRAP
  // ═════════════════════════════════════════════════════════════════════════
  pwToggle.onclick = () => {
    const isPw = loginPass.type === 'password';
    loginPass.type = isPw ? 'text' : 'password';
    pwToggle.textContent = isPw ? '🙈' : '👁';
  };

  loginForm.onsubmit = async e => {
    e.preventDefault();
    setLoginError('');
    const username = loginUser.value.trim();
    const password = loginPass.value;
    if (!username || !password) {
      setLoginError('Vui lòng nhập đầy đủ tên đăng nhập và mật khẩu.');
      return;
    }
    loginSubmit.disabled = true;
    loginSubmit.textContent = 'Đang xác thực…';
    try {
      const r = await api('/api/admin-center/auth/login', { username, password });
      enterApp(r);
      if (!r.isDefaultPassword) toast(r.message || 'Đăng nhập quản trị thành công!');
    } catch (err) {
      setLoginError(err.message || 'Đăng nhập thất bại.');
      loginPass.focus();
      loginPass.select();
    } finally {
      loginSubmit.disabled = false;
      loginSubmit.textContent = '🔐 Đăng Nhập Quản Trị';
    }
  };

  logoutBtn.onclick = async () => {
    try {
      await fetch('/api/admin-center/auth/logout', { method: 'POST', cache: 'no-store' });
    } catch {}
    showLoginGate('');
  };

  changePwBtn.onclick = () => {
    openModal('Đổi Tài Khoản & Mật Khẩu Quản Trị', `
      <form id="f-admin-pw" class="ac-form-grid">
        <div class="ac-field is-full">
          <label>Tên đăng nhập Admin</label>
          <input class="ac-input" name="newUsername" value="${esc(authState.username)}" minlength="3" maxlength="32" required>
        </div>
        <div class="ac-field is-full">
          <label>Mật khẩu hiện tại</label>
          <input class="ac-input" name="currentPassword" type="password" autocomplete="current-password" required>
        </div>
        <div class="ac-field">
          <label>Mật khẩu mới (≥ 6 ký tự)</label>
          <input class="ac-input" name="newPassword" type="password" minlength="6" maxlength="128" autocomplete="new-password" required>
        </div>
        <div class="ac-field">
          <label>Nhập lại mật khẩu mới</label>
          <input class="ac-input" name="confirmPassword" type="password" minlength="6" maxlength="128" autocomplete="new-password" required>
        </div>
        <div class="ac-field is-full">
          <button type="submit" class="ac-btn is-accent">💾 Lưu Mật Khẩu Mới</button>
        </div>
      </form>
    `);
    document.getElementById('f-admin-pw').onsubmit = async e => {
      e.preventDefault();
      const fd = new FormData(e.target);
      const newPassword = String(fd.get('newPassword') || '');
      const confirmPassword = String(fd.get('confirmPassword') || '');
      if (newPassword !== confirmPassword) {
        toast('Mật khẩu nhập lại không khớp!', true);
        return;
      }
      try {
        const r = await api('/api/admin-center/auth/password', {
          newUsername: String(fd.get('newUsername') || '').trim(),
          currentPassword: String(fd.get('currentPassword') || ''),
          newPassword,
        });
        authState.username = r.username || authState.username;
        authState.isDefaultPassword = false;
        adminUserEl.textContent = authState.username;
        closeModal();
        toast(r.message || 'Đã đổi mật khẩu quản trị!');
      } catch (err) {
        toast(err.message, true);
      }
    };
  };

  // ═════════════════════════════════════════════════════════════════════════
  // REWARDS MANAGER (Event Exchange · Ranked Rewards · Mystery Ball Wheel)
  // ═════════════════════════════════════════════════════════════════════════
  let rewardSubTab = 'exchange';
  const CURATED_REWARD_ITEMS = [
    { itemId: 3000151, name: 'Phiếu Đổi Skin Tank (SS trở xuống)', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/login_override/icons/skin_ticket_ss.png' },
    { itemId: 3000952, name: 'Phiếu Đổi Skin Cao Cấp (SSS)', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/login_override/icons/skin_ticket_sss.png' },
    { itemId: 3000001, name: 'Mảnh Sắt (NL LV.1)', category: 'material', categoryLabel: 'Nguyên liệu', iconUrl: '/html5/assets_fvn/items/tiepian.webp' },
    { itemId: 3000002, name: 'Mảnh Đồng (NL LV.2)', category: 'material', categoryLabel: 'Nguyên liệu', iconUrl: '/html5/assets_fvn/items/tongpian.webp' },
    { itemId: 3000003, name: 'Mảnh Thép (NL LV.3)', category: 'material', categoryLabel: 'Nguyên liệu', iconUrl: '/html5/assets_fvn/items/gangpian.webp' },
    { itemId: 3000004, name: 'Carbon (NL LV.4)', category: 'material', categoryLabel: 'Nguyên liệu', iconUrl: '/html5/assets_fvn/items/tanxianwei.webp' },
    { itemId: 3000005, name: 'Alumin (NL LV.5)', category: 'material', categoryLabel: 'Nguyên liệu', iconUrl: '/html5/assets_fvn/items/lvhejin.webp' },
    { itemId: 3000006, name: 'Volfram (NL LV.6)', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/html5/assets_fvn/christmas/item_xmas_armor_lv6.png?v=2' },
    { itemId: 3000147, name: 'Thủy Tinh Moonlight', category: 'material', categoryLabel: 'Nguyên liệu', iconUrl: '/html5/assets_fvn/items/moonlight.webp' },
    { itemId: 3000148, name: 'Thạch Anh Mặt Trời', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/html5/assets_fvn/items/icon_skillitem_01.webp' },
    { itemId: 2600004, name: 'Bóng Thần Bí', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/html5/assets_fvn/items/shenmiqiu.webp' },
    { itemId: 8000006, name: 'Vé Quét Phó Bản', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/html5/assets_fvn/items/saodangquan.webp' },
    { itemId: 2600002, name: 'Thẻ Đổi Tên', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/html5/assets_fvn/items/gaimingka.webp' },
    { itemId: 2009308, name: 'Trứng Giao Long', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/html5/assets/longvuong/icons/egg_giaolong.png' },
    { itemId: 2005018, name: 'Trứng Trợ Thủ-Cao', category: 'helper', categoryLabel: 'Trợ thủ', iconUrl: '/html5/assets_fvn/items/eggbox_01.webp' },
    { itemId: 2005022, name: 'Trứng Thần Bí', category: 'helper', categoryLabel: 'Trợ thủ', iconUrl: '/html5/assets_fvn/items/suijiegg.webp' },
    { itemId: 2005023, name: 'Trứng Bích Kỳ Lân', category: 'helper', categoryLabel: 'Trợ thủ', iconUrl: '/html5/assets_fvn/items/suijiegg02.webp' },
    { itemId: 2005024, name: 'Trứng Tử Kỳ Lân', category: 'helper', categoryLabel: 'Trợ thủ', iconUrl: '/html5/assets_fvn/items/suijiegg02.webp' },
    { itemId: 2005025, name: 'Trứng Hỏa Kỳ Lân', category: 'helper', categoryLabel: 'Trợ thủ', iconUrl: '/html5/assets_fvn/items/suijiegg02.webp' },
    { itemId: 3700005, name: 'Chip Siêu Dẫn No.5', category: 'helper', categoryLabel: 'Trợ thủ', iconUrl: '/html5/assets_fvn/items/icon_zhushou_jingyan05.webp' },
    { itemId: 3800003, name: 'Tinh Thể Siêu Năng Lv3', category: 'helper', categoryLabel: 'Trợ thủ', iconUrl: '/html5/assets_fvn/items/icon_zhushou_qianghua02.webp' },
    { itemId: 3900003, name: 'Nano Đông Lạnh No.3', category: 'helper', categoryLabel: 'Trợ thủ', iconUrl: '/html5/assets_fvn/items/icon_zhushou_jinhua3.webp' },
    { itemId: 5500002, name: 'Hào Quang Thiên Sứ', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/login_override/icons/halo_5500002.png' },
    { itemId: 5500003, name: 'Hào Quang Lửa Địa Ngục', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/login_override/icons/halo_5500003.png' },
    { itemId: 5500008, name: 'Hào Quang Hoàng Kim', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/login_override/icons/halo_5500008.png' },
    { itemId: 2003171, name: 'Vé Quay 777', category: 'featured', categoryLabel: 'Vé Skin / Hot', iconUrl: '/login_override/icons/chill_ticket.png' },
    { itemId: 5500012, name: 'Vòng Sáng Pha Lê', category: 'decoration', categoryLabel: '🖼️ Trang trí', iconUrl: '/login_override/icons/halo_5500012.png' },
    { itemId: 5500013, name: 'Vòng Sáng Thiên Dực', category: 'decoration', categoryLabel: '🖼️ Trang trí', iconUrl: '/login_override/icons/halo_5500013.png' },
    { itemId: 5500014, name: 'Vòng Sáng Ngân Hà', category: 'decoration', categoryLabel: '🖼️ Trang trí', iconUrl: '/login_override/icons/halo_5500014.png' },
  ];

  async function loadRewardItemCatalog() {
    if (!cachedShopGrantable) {
      try { cachedShopGrantable = await api('/api/admin-center/shop/grantable'); }
      catch { cachedShopGrantable = { items: [] }; }
    }
    const byId = new Map();
    const list = [];
    for (const c of CURATED_REWARD_ITEMS) {
      byId.set(Number(c.itemId), c);
      list.push(c);
    }
    for (const it of (cachedShopGrantable?.items || [])) {
      if (!it || it.grantKind === 'tank') continue;
      const id = Number(it.itemId || 0);
      if (!id) continue;
      if (!byId.has(id)) {
        const entry = {
          itemId: id,
          name: it.name || `Item #${id}`,
          category: it.category || 'item',
          categoryLabel: it.categoryLabel || 'Vật phẩm',
          iconUrl: it.iconUrl || '',
        };
        byId.set(id, entry);
        list.push(entry);
      } else if (!byId.get(id).iconUrl && it.iconUrl) {
        byId.get(id).iconUrl = it.iconUrl;
      }
    }
    return { list, byId };
  }

  async function renderRewards() {
    const [exRes, rkRes, whRes, itemCat] = await Promise.all([
      api('/api/admin-center/event-exchange'),
      api('/api/admin-center/ranked-rewards'),
      api('/api/admin-center/wheel'),
      loadRewardItemCatalog(),
    ]);
    let offers = (exRes.offers || []).map(o => ({ ...o, items: Array.isArray(o.items) ? o.items : [] }));
    let rankRewards = (rkRes.rewards || []).map(r => ({ ...r }));
    let wheelCfg = whRes.config || { ballPriceCash: 100, ballPriceGift: 200, normalSpinBalls: 1, vipSpinBalls: 2, vipMultiplier: 2, bubbleThreshold: 5, bubbleGift: 1500, bubbleSilver: 100000, slots: [] };

    const describeItem = (itemId, fallbackIcon = '') => {
      const id = Number(itemId || 0);
      if (!id) return { id: 0, name: 'Không dùng Item (chỉ tiền tệ)', icon: '' };
      const found = itemCat.byId.get(id);
      return {
        id,
        name: found?.name || `Vật phẩm #${id}`,
        icon: found?.iconUrl || fallbackIcon || '',
      };
    };

    const itemCellHtml = (itemId, fallbackIcon, pickAttr, disabled = false) => {
      const info = describeItem(itemId, fallbackIcon);
      return `
        <div style="display:flex;align-items:center;gap:7px;min-width:215px">
          ${info.icon ? `<img src="${esc(info.icon)}" alt="" style="width:28px;height:28px;object-fit:contain;border-radius:6px;background:rgba(0,0,0,0.35);flex-shrink:0" onerror="this.style.display='none'">` : `<span style="width:28px;height:28px;border-radius:6px;background:rgba(255,255,255,0.06);display:inline-flex;align-items:center;justify-content:center;font-size:13px;flex-shrink:0">📦</span>`}
          <div style="flex:1;min-width:0;line-height:1.25">
            <div style="font-size:12px;font-weight:700;color:#e6f2ff;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;max-width:130px" title="${esc(info.name)}">${esc(info.name)}</div>
            <div class="ac-mono ac-muted" style="font-size:10.5px">#${info.id}</div>
          </div>
          <input type="hidden" data-k="itemId" value="${info.id}">
          <button type="button" class="ac-btn is-ghost is-sm" ${pickAttr} ${disabled ? 'disabled title="Gói NL Riêng LV.6 tự động theo Tank"' : ''} style="padding:3px 7px;font-size:11px;flex-shrink:0">🔍 Chọn</button>
        </div>
      `;
    };

    const openItemPicker = (currentId, allowEmpty, onPick) => {
      let pickCat = 'all';
      let pickQ = '';
      const cats = [
        ['all', `Tất cả (${itemCat.list.length})`],
        ['featured', '⭐ Vé Skin / Hot'],
        ['material', '🔧 Nguyên liệu'],
        ['helper', '🐾 Trợ thủ / Trứng'],
        ['skin', '🎨 Skin Tank'],
        ['item', '📦 Vật phẩm'],
      ];
      openModal('🔍 Chọn Vật Phẩm Phần Thưởng', '<div id="rw-picker-root"></div>');
      const root = document.getElementById('rw-picker-root');
      const renderPicker = () => {
        const q = pickQ.trim().toLowerCase();
        const filtered = itemCat.list.filter(it => {
          if (pickCat !== 'all' && it.category !== pickCat) return false;
          if (!q) return true;
          return String(it.itemId).includes(q) || (it.name || '').toLowerCase().includes(q);
        });
        const shown = filtered.slice(0, 120);
        root.innerHTML = `
          <div style="display:flex;gap:8px;flex-wrap:wrap;margin-bottom:10px;align-items:center">
            <input type="search" id="rw-pick-q" class="ac-input" style="flex:1;min-width:200px" placeholder="Nhập tên vật phẩm (VD: Skin, Volfram, Trứng, Chip...) hoặc mã ID…" value="${esc(pickQ)}">
            ${allowEmpty ? `<button type="button" class="ac-btn is-ghost is-sm" id="rw-pick-none">✕ Không dùng Item (0)</button>` : ''}
          </div>
          <div class="ac-chips" id="rw-pick-cats" style="margin-bottom:10px">
            ${cats.map(([k, lbl]) => `<button type="button" class="ac-chip ${pickCat === k ? 'is-on' : ''}" data-pcat="${k}">${lbl}</button>`).join('')}
          </div>
          <div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(220px,1fr));gap:8px;max-height:420px;overflow-y:auto;padding-right:4px">
            ${shown.map(it => `
              <button type="button" data-pick-id="${it.itemId}" style="display:flex;align-items:center;gap:9px;text-align:left;padding:8px 10px;border-radius:10px;cursor:pointer;background:${Number(currentId) === it.itemId ? 'rgba(56,189,248,0.22)' : 'rgba(15,28,52,0.75)'};border:1.5px solid ${Number(currentId) === it.itemId ? '#38bdf8' : 'rgba(148,184,218,0.22)'};color:#fff">
                ${it.iconUrl ? `<img src="${esc(it.iconUrl)}" alt="" style="width:36px;height:36px;object-fit:contain;border-radius:7px;background:rgba(0,0,0,0.35);flex-shrink:0" onerror="this.style.display='none'">` : `<span style="width:36px;height:36px;border-radius:7px;background:rgba(255,255,255,0.08);display:inline-flex;align-items:center;justify-content:center;font-size:16px;flex-shrink:0">📦</span>`}
                <div style="min-width:0;flex:1">
                  <div style="font-size:12.5px;font-weight:800;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(it.name)}</div>
                  <div class="ac-mono ac-muted" style="font-size:11px">#${it.itemId} · ${esc(it.categoryLabel)}</div>
                </div>
              </button>
            `).join('') || '<div class="ac-muted" style="padding:14px">Không tìm thấy vật phẩm phù hợp.</div>'}
          </div>
          ${filtered.length > 120 ? `<div class="ac-muted" style="margin-top:8px;font-size:11.5px">Đang hiện 120 / ${filtered.length} vật phẩm. Gõ từ khóa để lọc chính xác hơn.</div>` : ''}
        `;
        const qIn = document.getElementById('rw-pick-q');
        if (qIn) {
          qIn.focus();
          qIn.setSelectionRange(qIn.value.length, qIn.value.length);
          let t = null;
          qIn.oninput = () => { pickQ = qIn.value; clearTimeout(t); t = setTimeout(renderPicker, 160); };
        }
        const noneBtn = document.getElementById('rw-pick-none');
        if (noneBtn) noneBtn.onclick = () => { closeModal(); onPick({ itemId: 0, name: '', iconUrl: '' }); };
        document.getElementById('rw-pick-cats').onclick = e => {
          const b = e.target.closest('[data-pcat]');
          if (!b) return;
          pickCat = b.dataset.pcat;
          renderPicker();
        };
        root.querySelectorAll('[data-pick-id]').forEach(b => {
          b.onclick = () => {
            const id = Number(b.dataset.pickId);
            const chosen = itemCat.byId.get(id) || { itemId: id, name: `Item #${id}`, iconUrl: '' };
            closeModal();
            onPick(chosen);
          };
        });
      };
      renderPicker();
    };

    const draw = () => {
      const chips = [
        ['exchange', `🎄 Đổi Item Sự Kiện (${offers.length})`],
        ['ranked', `🏆 Phần Thưởng Xếp Hạng (${rankRewards.length})`],
        ['wheel', `🔮 Vòng Quay Bóng Thần Bí (${(wheelCfg.slots || []).length} ô)`],
      ];
      let bodyHtml = '';
      if (rewardSubTab === 'exchange') {
        bodyHtml = `
          <div class="ac-panel">
            <div class="ac-panel-head">
              <h2>🎄 Quản Lý Đổi Item Sự Kiện (Kẹo Giáng Sinh &amp; Bông Tuyết)</h2>
              <div style="display:flex;gap:8px;flex-wrap:wrap">
                <button type="button" class="ac-btn is-accent is-sm" id="rw-ex-add">+ Thêm gói đổi</button>
                <button type="button" class="ac-btn is-primary is-sm" id="rw-ex-save">💾 Lưu thay đổi</button>
                <button type="button" class="ac-btn is-ghost is-sm" id="rw-ex-reset">↺ Khôi phục mặc định</button>
              </div>
            </div>
            <p class="ac-muted" style="margin-bottom:10px;font-size:12.5px">💡 Bấm <strong>🔍 Chọn</strong> để tìm vật phẩm bằng tên &amp; hình ảnh (có sẵn Vé Skin SS/SSS, Nguyên liệu LV.1–6, Trứng, Trợ thủ, Skin…). Đặt <strong>SL Từ &lt; SL Đến</strong> để bật <strong>Random số lượng</strong> (VD: Từ 1 → Đến 5 nhận ngẫu nhiên 1–5 món).</p>
            <div class="ac-table-wrap" style="max-height:540px">
              <table class="ac-table">
                <thead>
                  <tr><th>Tên gói</th><th>Danh mục</th><th>Kẹo</th><th>Tuyết</th><th>Vật phẩm nhận</th><th>SL Từ</th><th>SL Đến</th><th>Nhãn SL</th><th>Xóa</th></tr>
                </thead>
                <tbody>
                  ${offers.map((o, i) => {
                    const it0 = (o.items && o.items[0]) || [o.iconItemId || 3000006, o.grantQty || 1];
                    const baseQty = Number(o.dynamicLv6 ? (o.grantQty || 3) : (it0[1] || 1));
                    const qMin = Number(o.qtyMin > 0 ? o.qtyMin : baseQty);
                    const qMax = Math.max(qMin, Number(o.qtyMax > 0 ? o.qtyMax : qMin));
                    return `
                      <tr data-ex-row="${i}">
                        <td>
                          <input class="ac-input" data-k="name" value="${esc(o.name || '')}" style="width:155px;font-size:12px">
                          <input type="hidden" data-k="id" value="${esc(o.id || '')}">
                        </td>
                        <td><input class="ac-input" data-k="categoryLabel" value="${esc(o.categoryLabel || 'Quà Sự Kiện')}" style="width:112px;font-size:12px"></td>
                        <td><input type="number" class="ac-input" data-k="candy" value="${Number(o.candy || 0)}" style="width:60px;font-size:12px"></td>
                        <td><input type="number" class="ac-input" data-k="snowflake" value="${Number(o.snowflake || 0)}" style="width:60px;font-size:12px"></td>
                        <td>${itemCellHtml(o.dynamicLv6 ? 3000006 : it0[0], o.icon || '', `data-ex-pick="${i}"`, !!o.dynamicLv6)}</td>
                        <td><input type="number" min="1" class="ac-input" data-k="qtyMin" value="${qMin}" style="width:58px;font-size:12px" title="Số lượng tối thiểu"></td>
                        <td><input type="number" min="1" class="ac-input" data-k="qtyMax" value="${qMax}" style="width:58px;font-size:12px" title="Số lượng tối đa (lớn hơn SL Từ = Random!)"></td>
                        <td><input class="ac-input" data-k="qtyLabel" value="${esc(o.qtyLabel || (qMax > qMin ? `x${qMin}-${qMax}` : `x${qMin}`))}" style="width:66px;font-size:12px"></td>
                        <td><button type="button" class="ac-btn is-danger is-sm" data-ex-del="${i}">Xóa</button></td>
                      </tr>
                    `;
                  }).join('')}
                </tbody>
              </table>
            </div>
          </div>
        `;
      } else if (rewardSubTab === 'ranked') {
        bodyHtml = `
          <div class="ac-panel">
            <div class="ac-panel-head">
              <h2>🏆 Quản Lý Phần Thưởng Mùa Xếp Hạng (Ranked)</h2>
              <div style="display:flex;gap:8px;flex-wrap:wrap">
                <button type="button" class="ac-btn is-accent is-sm" id="rw-rk-add">+ Thêm mốc hạng</button>
                <button type="button" class="ac-btn is-primary is-sm" id="rw-rk-save">💾 Lưu phần thưởng Rank</button>
                <button type="button" class="ac-btn is-ghost is-sm" id="rw-rk-reset">↺ Mặc định</button>
              </div>
            </div>
            <p class="ac-muted" style="margin-bottom:10px;font-size:12.5px">💡 Bấm <strong>🔍 Chọn</strong> để tìm vật phẩm theo tên/ảnh. Đặt <strong>SL Từ &lt; SL Đến</strong> để thưởng số lượng ngẫu nhiên trong khoảng đó.</p>
            <div class="ac-table-wrap" style="max-height:540px">
              <table class="ac-table">
                <thead>
                  <tr><th>Tên bậc hạng</th><th>Điểm min</th><th>Xu</th><th>Xu khóa</th><th>Bạc</th><th>Vật phẩm thưởng</th><th>SL Từ</th><th>SL Đến</th><th>Danh hiệu</th><th>Xóa</th></tr>
                </thead>
                <tbody>
                  ${rankRewards.map((r, i) => {
                    const qMin = Number(r.itemQtyMin ?? r.itemQty ?? 0);
                    const qMax = Math.max(qMin, Number(r.itemQtyMax ?? qMin));
                    return `
                    <tr data-rk-row="${i}">
                      <td><input class="ac-input" data-k="tierName" value="${esc(r.tierName || '')}" style="width:145px;font-size:12px"></td>
                      <td><input type="number" class="ac-input" data-k="minRating" value="${Number(r.minRating || 0)}" style="width:70px;font-size:12px"></td>
                      <td><input type="number" class="ac-input" data-k="cash" value="${Number(r.cash || 0)}" style="width:74px;font-size:12px"></td>
                      <td><input type="number" class="ac-input" data-k="gift" value="${Number(r.gift || 0)}" style="width:74px;font-size:12px"></td>
                      <td><input type="number" class="ac-input" data-k="silver" value="${Number(r.silver || 0)}" style="width:86px;font-size:12px"></td>
                      <td>${itemCellHtml(r.itemId || 0, '', `data-rk-pick="${i}"`)}</td>
                      <td><input type="number" min="0" class="ac-input" data-k="itemQtyMin" value="${qMin}" style="width:56px;font-size:12px"></td>
                      <td><input type="number" min="0" class="ac-input" data-k="itemQtyMax" value="${qMax}" style="width:56px;font-size:12px"></td>
                      <td><input class="ac-input" data-k="title" value="${esc(r.title || '')}" style="width:125px;font-size:12px"></td>
                      <td><button type="button" class="ac-btn is-danger is-sm" data-rk-del="${i}">Xóa</button></td>
                    </tr>
                    `;
                  }).join('')}
                </tbody>
              </table>
            </div>
          </div>
        `;
      } else {
        const slots = wheelCfg.slots || [];
        const totalW = slots.reduce((s, x) => s + Math.max(1, Number(x.weight || 1)), 0) || 1;
        bodyHtml = `
          <div class="ac-panel">
            <div class="ac-panel-head">
              <h2>🔮 Quản Lý Vòng Quay Bóng Thần Bí</h2>
              <div style="display:flex;gap:8px;flex-wrap:wrap">
                <button type="button" class="ac-btn is-accent is-sm" id="rw-wh-add">+ Thêm ô thưởng</button>
                <button type="button" class="ac-btn is-primary is-sm" id="rw-wh-save">💾 Lưu Vòng Quay</button>
                <button type="button" class="ac-btn is-ghost is-sm" id="rw-wh-reset">↺ Mặc định</button>
              </div>
            </div>
            <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(160px,1fr));gap:10px;margin-bottom:14px">
              <label class="ac-field"><span>Giá 1 Bóng (Xu)</span><input type="number" class="ac-input" id="wh-cash" value="${Number(wheelCfg.ballPriceCash || 100)}"></label>
              <label class="ac-field"><span>Giá 1 Bóng (Xu Khóa)</span><input type="number" class="ac-input" id="wh-gift" value="${Number(wheelCfg.ballPriceGift || 200)}"></label>
              <label class="ac-field"><span>Bóng / lượt thường</span><input type="number" class="ac-input" id="wh-nballs" value="${Number(wheelCfg.normalSpinBalls || 1)}"></label>
              <label class="ac-field"><span>Bóng / lượt VIP</span><input type="number" class="ac-input" id="wh-vballs" value="${Number(wheelCfg.vipSpinBalls || 2)}"></label>
              <label class="ac-field"><span>Hệ số nhân VIP</span><input type="number" class="ac-input" id="wh-vmult" value="${Number(wheelCfg.vipMultiplier || 2)}"></label>
              <label class="ac-field"><span>Mốc đổi Bong Bóng</span><input type="number" class="ac-input" id="wh-bth" value="${Number(wheelCfg.bubbleThreshold || 5)}"></label>
              <label class="ac-field"><span>Quà Bong Bóng (Xu Khóa)</span><input type="number" class="ac-input" id="wh-bgift" value="${Number(wheelCfg.bubbleGift || 1500)}"></label>
              <label class="ac-field"><span>Quà Bong Bóng (Bạc)</span><input type="number" class="ac-input" id="wh-bsilv" value="${Number(wheelCfg.bubbleSilver || 100000)}"></label>
            </div>
            <p class="ac-muted" style="margin-bottom:10px;font-size:12.5px">💡 Đặt <strong>SL Từ &lt; SL Đến</strong> để người chơi quay trúng nhận <strong>Random từ SL Từ đến SL Đến</strong> (VD: Từ 1 → Đến 5). Bấm <strong>🔍 Chọn</strong> để chọn vật phẩm bằng tên &amp; hình ảnh.</p>
            <div class="ac-table-wrap" style="max-height:460px">
              <table class="ac-table">
                <thead>
                  <tr><th>Tên hiển thị</th><th>Xu</th><th>Xu Khóa</th><th>Bạc</th><th>Vật phẩm thưởng</th><th>SL Từ</th><th>SL Đến</th><th>Tỉ lệ (%)</th><th>Hiếm</th><th>Xóa</th></tr>
                </thead>
                <tbody>
                  ${slots.map((s, i) => {
                    const pct = ((Math.max(1, Number(s.weight || 1)) / totalW) * 100).toFixed(1);
                    const qMin = Number(s.itemQty || 0);
                    const qMax = Math.max(qMin, Number(s.itemQtyMax || qMin));
                    return `
                      <tr data-wh-row="${i}">
                        <td><input class="ac-input" data-k="label" value="${esc(s.label || '')}" style="width:155px;font-size:12px"></td>
                        <td><input type="number" class="ac-input" data-k="cash" value="${Number(s.cash || 0)}" style="width:68px;font-size:12px"></td>
                        <td><input type="number" class="ac-input" data-k="gift" value="${Number(s.gift || 0)}" style="width:68px;font-size:12px"></td>
                        <td><input type="number" class="ac-input" data-k="silver" value="${Number(s.silver || 0)}" style="width:82px;font-size:12px"></td>
                        <td>${itemCellHtml(s.itemId || 0, s.icon || '', `data-wh-pick="${i}"`)}</td>
                        <td><input type="number" min="0" class="ac-input" data-k="itemQty" value="${qMin}" style="width:54px;font-size:12px"></td>
                        <td><input type="number" min="0" class="ac-input" data-k="itemQtyMax" value="${qMax}" style="width:54px;font-size:12px"></td>
                        <td><input type="number" class="ac-input" data-k="weight" value="${Number(s.weight || 10)}" style="width:54px;font-size:12px"> <span class="ac-muted" style="font-size:11px">${pct}%</span></td>
                        <td style="text-align:center"><input type="checkbox" data-k="rare" ${s.rare ? 'checked' : ''}></td>
                        <td><button type="button" class="ac-btn is-danger is-sm" data-wh-del="${i}">Xóa</button></td>
                      </tr>
                    `;
                  }).join('')}
                </tbody>
              </table>
            </div>
          </div>
        `;
      }

      view.innerHTML = `
        <div class="ac-toolbar" style="margin-bottom:12px">
          <div class="ac-chips" id="rw-subtabs">
            ${chips.map(([k, lbl]) => `<button type="button" class="ac-chip ${rewardSubTab === k ? 'is-on' : ''}" data-rw-sub="${k}">${lbl}</button>`).join('')}
          </div>
        </div>
        ${bodyHtml}
      `;

      document.getElementById('rw-subtabs').onclick = e => {
        const b = e.target.closest('[data-rw-sub]');
        if (!b) return;
        rewardSubTab = b.dataset.rwSub;
        draw();
      };

      const focusAddedRow = (selector, inputKey, msg) => {
        const wrap = view.querySelector('.ac-table-wrap');
        if (wrap) wrap.scrollTop = 0;
        const tr = view.querySelector(selector);
        if (tr) {
          tr.style.background = 'rgba(56, 189, 248, 0.22)';
          tr.style.boxShadow = 'inset 0 0 0 2px #38bdf8';
          const inp = tr.querySelector(`[data-k="${inputKey}"]`);
          if (inp) { inp.focus(); inp.select?.(); }
        }
        toast(msg);
      };

      const collectExchange = () => {
        view.querySelectorAll('[data-ex-row]').forEach(tr => {
          const i = Number(tr.dataset.exRow);
          const o = offers[i];
          if (!o) return;
          const g = k => tr.querySelector(`[data-k="${k}"]`);
          o.id = (g('id')?.value || '').trim() || `offer_${i + 1}`;
          o.name = (g('name')?.value || '').trim() || 'Gói quà';
          o.categoryLabel = (g('categoryLabel')?.value || '').trim() || 'Quà Sự Kiện';
          o.candy = Math.max(0, Number(g('candy')?.value || 0));
          o.snowflake = Math.max(0, Number(g('snowflake')?.value || 0));
          const iid = Math.max(0, Number(g('itemId')?.value || 0));
          const qMin = Math.max(1, Number(g('qtyMin')?.value || 1));
          const qMax = Math.max(qMin, Number(g('qtyMax')?.value || qMin));
          const rawLbl = (g('qtyLabel')?.value || '').trim();
          o.qtyMin = qMin;
          o.qtyMax = qMax;
          o.qtyLabel = rawLbl || (qMax > qMin ? `x${qMin}-${qMax}` : `x${qMin}`);
          if (o.dynamicLv6) {
            o.grantQty = qMin;
          } else {
            const orig0 = (o.items && o.items[0]) || [o.iconItemId || 0, o.grantQty || 1];
            const isMultiOrPool = (Array.isArray(o.items) && o.items.length > 1) || (Array.isArray(o.randomPool) && o.randomPool.length > 0);
            if (!isMultiOrPool || iid !== Number(orig0[0] || 0) || qMin !== Number(orig0[1] || 1)) {
              o.iconItemId = iid;
              o.items = iid > 0 ? [[iid, qMin]] : [];
              o.randomPool = [];
            }
          }
        });
      };

      if (rewardSubTab === 'exchange') {
        view.querySelectorAll('[data-ex-pick]').forEach(b => {
          b.onclick = () => {
            collectExchange();
            const idx = Number(b.dataset.exPick);
            const cur = offers[idx];
            if (!cur || cur.dynamicLv6) return;
            const curId = (cur.items && cur.items[0]?.[0]) || cur.iconItemId || 0;
            openItemPicker(curId, false, chosen => {
              cur.iconItemId = chosen.itemId;
              cur.icon = chosen.iconUrl || cur.icon;
              cur.items = [[chosen.itemId, Math.max(1, cur.qtyMin || 1)]];
              cur.randomPool = [];
              cur.name = chosen.name;
              draw();
              toast(`Đã chọn ${chosen.name} (#${chosen.itemId})!`);
            });
          };
        });
        document.getElementById('rw-ex-add').onclick = () => {
          collectExchange();
          openItemPicker(3000151, false, chosen => {
            offers.unshift({
              id: `event_custom_${Date.now().toString().slice(-4)}`,
              category: 'tank_upgrade',
              categoryLabel: chosen.categoryLabel || 'Quà Sự Kiện',
              name: chosen.name,
              description: `Đổi nhận ${chosen.name}.`,
              candy: 15,
              snowflake: 8,
              qtyMin: 1,
              qtyMax: 5,
              qtyLabel: 'x1-5',
              icon: chosen.iconUrl || '/login_override/icons/skin_ticket_ss.png',
              iconItemId: chosen.itemId,
              dynamicLv6: false,
              grantQty: 0,
              items: [[chosen.itemId, 1]],
              randomPool: [],
            });
            draw();
            focusAddedRow('[data-ex-row="0"]', 'qtyMin', `Đã thêm ${chosen.name} (Random x1-5) ở đầu bảng — chỉnh rồi bấm 💾 Lưu thay đổi!`);
          });
        };
        view.querySelectorAll('[data-ex-del]').forEach(b => {
          b.onclick = () => {
            collectExchange();
            offers.splice(Number(b.dataset.exDel), 1);
            draw();
          };
        });
        document.getElementById('rw-ex-save').onclick = async () => {
          collectExchange();
          try {
            const r = await api('/api/admin-center/event-exchange/save', { offers });
            offers = r.offers || offers;
            toast(r.message);
            draw();
          } catch (err) { toast(err.message, true); }
        };
        document.getElementById('rw-ex-reset').onclick = async () => {
          if (!confirm('Khôi phục toàn bộ gói đổi sự kiện về mặc định?')) return;
          try {
            const r = await api('/api/admin-center/event-exchange/save', { reset: true });
            offers = r.offers || [];
            toast(r.message);
            draw();
          } catch (err) { toast(err.message, true); }
        };
      } else if (rewardSubTab === 'ranked') {
        const collectRank = () => {
          view.querySelectorAll('[data-rk-row]').forEach(tr => {
            const i = Number(tr.dataset.rkRow);
            const r = rankRewards[i];
            if (!r) return;
            const g = k => tr.querySelector(`[data-k="${k}"]`);
            r.tierName = (g('tierName')?.value || '').trim() || 'Hạng mới';
            r.minRating = Math.max(0, Number(g('minRating')?.value || 0));
            r.cash = Math.max(0, Number(g('cash')?.value || 0));
            r.gift = Math.max(0, Number(g('gift')?.value || 0));
            r.silver = Math.max(0, Number(g('silver')?.value || 0));
            r.itemId = Math.max(0, Number(g('itemId')?.value || 0));
            const qMin = Math.max(0, Number(g('itemQtyMin')?.value || 0));
            const qMax = Math.max(qMin, Number(g('itemQtyMax')?.value || qMin));
            r.itemQty = qMin;
            r.itemQtyMin = qMin;
            r.itemQtyMax = qMax;
            r.title = (g('title')?.value || '').trim();
          });
        };
        view.querySelectorAll('[data-rk-pick]').forEach(b => {
          b.onclick = () => {
            collectRank();
            const idx = Number(b.dataset.rkPick);
            const cur = rankRewards[idx];
            if (!cur) return;
            openItemPicker(cur.itemId || 0, true, chosen => {
              cur.itemId = chosen.itemId;
              if (chosen.itemId > 0 && !cur.itemQtyMin) { cur.itemQty = 1; cur.itemQtyMin = 1; cur.itemQtyMax = 1; }
              draw();
              toast(chosen.itemId ? `Đã chọn ${chosen.name} (#${chosen.itemId})!` : 'Đã bỏ vật phẩm thưởng cho mốc này.');
            });
          };
        });
        document.getElementById('rw-rk-add').onclick = () => {
          collectRank();
          rankRewards.unshift({ id: `tier_${Date.now().toString().slice(-4)}`, tierName: 'Top 1 Máy Chủ', minRating: 2500, cash: 20000, gift: 30000, silver: 2000000, itemId: 3000952, itemQty: 10, itemQtyMin: 10, itemQtyMax: 15, title: 'Đệ Nhất Chiến Xa' });
          draw();
          focusAddedRow('[data-rk-row="0"]', 'tierName', 'Đã thêm mốc thưởng Rank mới ở đầu bảng — chỉnh rồi bấm 💾 Lưu!');
        };
        view.querySelectorAll('[data-rk-del]').forEach(b => {
          b.onclick = () => { collectRank(); rankRewards.splice(Number(b.dataset.rkDel), 1); draw(); };
        });
        document.getElementById('rw-rk-save').onclick = async () => {
          collectRank();
          try {
            const r = await api('/api/admin-center/ranked-rewards/save', { rewards: rankRewards });
            rankRewards = r.rewards || rankRewards;
            toast(r.message);
            draw();
          } catch (err) { toast(err.message, true); }
        };
        document.getElementById('rw-rk-reset').onclick = async () => {
          if (!confirm('Khôi phục phần thưởng xếp hạng về mặc định?')) return;
          try {
            const r = await api('/api/admin-center/ranked-rewards/save', { reset: true });
            rankRewards = r.rewards || [];
            toast(r.message);
            draw();
          } catch (err) { toast(err.message, true); }
        };
      } else {
        const collectWheel = () => {
          wheelCfg.ballPriceCash = Math.max(1, Number(document.getElementById('wh-cash')?.value || 100));
          wheelCfg.ballPriceGift = Math.max(1, Number(document.getElementById('wh-gift')?.value || 200));
          wheelCfg.normalSpinBalls = Math.max(1, Number(document.getElementById('wh-nballs')?.value || 1));
          wheelCfg.vipSpinBalls = Math.max(1, Number(document.getElementById('wh-vballs')?.value || 2));
          wheelCfg.vipMultiplier = Math.max(1, Number(document.getElementById('wh-vmult')?.value || 2));
          wheelCfg.bubbleThreshold = Math.max(1, Number(document.getElementById('wh-bth')?.value || 5));
          wheelCfg.bubbleGift = Math.max(0, Number(document.getElementById('wh-bgift')?.value || 1500));
          wheelCfg.bubbleSilver = Math.max(0, Number(document.getElementById('wh-bsilv')?.value || 100000));
          view.querySelectorAll('[data-wh-row]').forEach(tr => {
            const i = Number(tr.dataset.whRow);
            const s = wheelCfg.slots[i];
            if (!s) return;
            const g = k => tr.querySelector(`[data-k="${k}"]`);
            s.label = (g('label')?.value || '').trim() || `Ô ${i + 1}`;
            s.cash = Math.max(0, Number(g('cash')?.value || 0));
            s.gift = Math.max(0, Number(g('gift')?.value || 0));
            s.silver = Math.max(0, Number(g('silver')?.value || 0));
            s.itemId = Math.max(0, Number(g('itemId')?.value || 0));
            const qMin = Math.max(0, Number(g('itemQty')?.value || 0));
            const qMax = Math.max(qMin, Number(g('itemQtyMax')?.value || qMin));
            s.itemQty = qMin;
            s.itemQtyMax = qMax;
            s.weight = Math.max(1, Number(g('weight')?.value || 10));
            s.rare = !!g('rare')?.checked;
          });
        };
        view.querySelectorAll('[data-wh-pick]').forEach(b => {
          b.onclick = () => {
            collectWheel();
            const idx = Number(b.dataset.whPick);
            const cur = wheelCfg.slots[idx];
            if (!cur) return;
            openItemPicker(cur.itemId || 0, true, chosen => {
              cur.itemId = chosen.itemId;
              if (chosen.itemId > 0) {
                cur.icon = chosen.iconUrl || cur.icon;
                if (!cur.itemQty) { cur.itemQty = 1; cur.itemQtyMax = 3; }
                cur.label = `${chosen.name} x${cur.itemQtyMax > cur.itemQty ? `${cur.itemQty}-${cur.itemQtyMax}` : cur.itemQty}`;
              }
              draw();
              toast(chosen.itemId ? `Đã chọn ${chosen.name} (#${chosen.itemId})!` : 'Đã chuyển ô thưởng sang dạng chỉ tiền tệ.');
            });
          };
        });
        document.getElementById('rw-wh-add').onclick = () => {
          collectWheel();
          openItemPicker(3000952, true, chosen => {
            const hasItem = chosen.itemId > 0;
            wheelCfg.slots.unshift({
              id: `s${Date.now().toString().slice(-4)}`,
              label: hasItem ? `${chosen.name} x1-3` : '+1.000 Xu Khóa',
              cash: 0,
              gift: hasItem ? 0 : 1000,
              silver: 0,
              itemId: chosen.itemId,
              itemQty: hasItem ? 1 : 0,
              itemQtyMax: hasItem ? 3 : 0,
              weight: 5,
              rare: true,
              icon: chosen.iconUrl || './assets_fvn/items/gift.png',
            });
            draw();
            focusAddedRow('[data-wh-row="0"]', 'label', 'Đã thêm ô thưởng mới ở đầu bảng — chỉnh SL Từ / Đến rồi bấm 💾 Lưu Vòng Quay!');
          });
        };
        view.querySelectorAll('[data-wh-del]').forEach(b => {
          b.onclick = () => { collectWheel(); wheelCfg.slots.splice(Number(b.dataset.whDel), 1); draw(); };
        });
        document.getElementById('rw-wh-save').onclick = async () => {
          collectWheel();
          try {
            const r = await api('/api/admin-center/wheel/save', { config: wheelCfg });
            wheelCfg = r.config || wheelCfg;
            toast(r.message);
            draw();
          } catch (err) { toast(err.message, true); }
        };
        document.getElementById('rw-wh-reset').onclick = async () => {
          if (!confirm('Khôi phục Vòng Quay Bóng Thần Bí về mặc định?')) return;
          try {
            const r = await api('/api/admin-center/wheel/save', { reset: true });
            wheelCfg = r.config || wheelCfg;
            toast(r.message);
            draw();
          } catch (err) { toast(err.message, true); }
        };
      }
    };
    draw();
  }

  async function renderMysteryEgg() {
    const data = await api('/api/admin-center/mystery-egg/config');
    const available = data.availableEggs || [];
    const selected = new Set((data.selectedEggIds || []).map(Number));
    let filterMode = 'all';
    let query = '';

    const draw = () => {
      const q = query.trim().toLowerCase();
      const filtered = available.filter(e => {
        if (filterMode === 'selected' && !selected.has(Number(e.itemId))) return false;
        if (filterMode === 'unselected' && selected.has(Number(e.itemId))) return false;
        if (filterMode === 'ported' && !e.ported) return false;
        if (q) {
          const hay = `${e.name || ''} ${e.tankName || ''} ${e.itemId} ${e.tankId}`.toLowerCase();
          if (!hay.includes(q)) return false;
        }
        return true;
      });
      const portedCount = available.filter(e => e.ported).length;
      view.innerHTML = `
        <div class="ac-panel">
          <div style="display:flex;align-items:center;gap:16px;flex-wrap:wrap;justify-content:space-between;margin-bottom:14px">
            <div style="display:flex;align-items:center;gap:14px">
              <img src="${esc(data.iconUrl || '/login_override/icons/mystery_tank_egg.png')}" alt="Trứng Tank Ngẫu Nhiên" style="width:68px;height:68px;border-radius:12px;background:rgba(15,23,42,.85);padding:6px;border:1px solid rgba(250,204,21,.45);object-fit:contain">
              <div>
                <h2 style="margin:0 0 4px">🥚 Trứng Tank Ngẫu Nhiên <span class="ac-badge" style="background:rgba(250,204,21,.18);color:#fde047">ID ${esc(data.itemId || 2019999)}</span></h2>
                <div class="ac-muted" style="font-size:13px">
                  Khi người chơi mở quả trứng này trong Túi Đồ, hệ thống sẽ chọn ngẫu nhiên <strong>1 quả Trứng Tank</strong> trong danh sách đã tích chọn bên dưới.
                  <br>Đang chọn: <strong style="color:#4ade80">${selected.size}</strong> / ${available.length} trứng (${portedCount} tank đã port).
                  Dùng được trong Quà Trưởng Thành, Shop, Gift Code, Thư Quà, Đổi Thưởng &amp; Vòng Quay.
                </div>
              </div>
            </div>
            <div style="display:flex;gap:8px;flex-wrap:wrap">
              <button type="button" class="ac-btn is-primary" id="me-save-btn">💾 Lưu Cấu Hình (${selected.size} trứng)</button>
            </div>
          </div>

          <div style="display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin-bottom:12px">
            <input type="text" id="me-search" class="ac-input" value="${esc(query)}" placeholder="Tìm tên trứng, tên tank hoặc ID…" style="min-width:240px;flex:1">
            <select id="me-filter" class="ac-input" style="width:auto">
              <option value="all"${filterMode==='all'?' selected':''}>Tất cả (${available.length})</option>
              <option value="selected"${filterMode==='selected'?' selected':''}>Đang có trong trứng (${selected.size})</option>
              <option value="ported"${filterMode==='ported'?' selected':''}>Tank đã port (${portedCount})</option>
              <option value="unselected"${filterMode==='unselected'?' selected':''}>Chưa chọn (${available.length - selected.size})</option>
            </select>
            <button type="button" class="ac-btn is-ghost is-sm" id="me-pick-ported">✅ Chọn Tank đã port</button>
            <button type="button" class="ac-btn is-ghost is-sm" id="me-pick-all">☑️ Chọn tất cả</button>
            <button type="button" class="ac-btn is-ghost is-sm" id="me-pick-none">⬜ Bỏ chọn</button>
          </div>

          <div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(220px,1fr));gap:10px;max-height:560px;overflow-y:auto;padding:4px">
            ${filtered.map(e => {
              const id = Number(e.itemId);
              const on = selected.has(id);
              return `
                <label data-me-card="${id}" style="display:flex;align-items:center;gap:10px;padding:9px 10px;border-radius:10px;cursor:pointer;border:1px solid ${on?'rgba(74,222,128,.7)':'rgba(148,163,184,.22)'};background:${on?'rgba(22,101,52,.28)':'rgba(15,23,42,.65)'};transition:border-color .15s">
                  <input type="checkbox" data-me-chk="${id}" ${on?'checked':''} style="width:17px;height:17px;accent-color:#22c55e;flex:0 0 auto">
                  <img src="${esc(e.iconUrl || '')}" alt="" style="width:42px;height:42px;object-fit:contain;border-radius:8px;background:rgba(2,6,23,.65);flex:0 0 42px" onerror="this.style.visibility='hidden'">
                  <div style="min-width:0;flex:1">
                    <div style="font-weight:700;font-size:13px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">${esc(e.name)}</div>
                    <div class="ac-muted" style="font-size:11px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">Tank: ${esc(e.tankName)} · #${id}</div>
                    <div style="display:flex;gap:4px;margin-top:3px;flex-wrap:wrap">
                      <span class="ac-badge" style="font-size:10px;padding:1px 6px;background:${e.ported?'rgba(34,197,94,.2)':'rgba(248,113,113,.18)'};color:${e.ported?'#86efac':'#fca5a5'}">${e.ported?'Đã port':'Chưa port'}</span>
                      <span class="ac-badge" style="font-size:10px;padding:1px 6px;background:rgba(56,189,248,.16);color:#7dd3fc">${e.boxMode==='fixed'?'100% Tank':'10% Tank'}</span>
                    </div>
                  </div>
                </label>
              `;
            }).join('') || '<div class="ac-muted" style="padding:18px">Không có quả trứng nào khớp bộ lọc.</div>'}
          </div>
        </div>
      `;

      const searchEl = document.getElementById('me-search');
      if (searchEl) {
        searchEl.oninput = () => {
          query = searchEl.value;
          const pos = searchEl.selectionStart;
          draw();
          const next = document.getElementById('me-search');
          if (next) { next.focus(); try { next.setSelectionRange(pos, pos); } catch {} }
        };
      }
      const filterEl = document.getElementById('me-filter');
      if (filterEl) filterEl.onchange = () => { filterMode = filterEl.value; draw(); };

      view.querySelectorAll('[data-me-chk]').forEach(chk => {
        chk.onchange = () => {
          const id = Number(chk.dataset.meChk);
          if (chk.checked) selected.add(id); else selected.delete(id);
          draw();
        };
      });
      document.getElementById('me-pick-ported').onclick = () => {
        selected.clear();
        available.filter(e => e.ported).forEach(e => selected.add(Number(e.itemId)));
        draw();
      };
      document.getElementById('me-pick-all').onclick = () => {
        available.forEach(e => selected.add(Number(e.itemId)));
        draw();
      };
      document.getElementById('me-pick-none').onclick = () => {
        selected.clear();
        draw();
      };
      document.getElementById('me-save-btn').onclick = async () => {
        if (!selected.size) { toast('Cần chọn ít nhất 1 quả Trứng Tank!', true); return; }
        try {
          const r = await api('/api/admin-center/mystery-egg/config', { eggIds: [...selected] });
          toast(r.message || 'Đã lưu cấu hình Trứng Tank Ngẫu Nhiên!');
        } catch (err) { toast(err.message, true); }
      };
    };
    draw();
  }

  async function bootstrapAuth() {
    try {
      const res = await fetch('/api/admin-center/auth/status', { cache: 'no-store' });
      const data = await res.json().catch(() => ({}));
      if (res.ok && data.authenticated) {
        enterApp(data);
      } else {
        showLoginGate('');
      }
    } catch {
      showLoginGate('Không kết nối được tới máy chủ quản trị.');
    }
  }

  bootstrapAuth();
})();
