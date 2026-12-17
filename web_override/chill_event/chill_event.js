// Sự Kiện: Vòng Quay Ô Vuông (1:1 Pixel-Aligned 777 Arcade Cabinet UI)
(function () {
  if (window.__bbChillEventLoaded) return;
  window.__bbChillEventLoaded = true;

  // 20 clockwise perimeter cells [col, row, pointerDirection]
  const PERIMETER_COORDS = [
    [1, 1, 'down'], [2, 1, 'down'], [3, 1, 'down'], [4, 1, 'down'], [5, 1, 'down'], [6, 1, 'down'], // 0..5 top
    [6, 2, 'left'], [6, 3, 'left'], [6, 4, 'left'], [6, 5, 'left'],                                 // 6..9 right
    [6, 6, 'up'], [5, 6, 'up'], [4, 6, 'up'], [3, 6, 'up'], [2, 6, 'up'], [1, 6, 'up'],             // 10..15 bottom
    [1, 5, 'right'], [1, 4, 'right'], [1, 3, 'right'], [1, 2, 'right'],                             // 16..19 left
  ];

  const POINTER_SVG =
    '<svg viewBox="0 0 24 24" width="100%" height="100%" aria-hidden="true">' +
    '<polygon points="12,2 22,20 12,16 2,20" fill="#ffe04a" stroke="#a64b00" stroke-width="2" stroke-linejoin="round"/>' +
    '</svg>';

  const SFX_BASE = '/login_override/chill_event/sfx/';
  const SFX_FILES = {
    spin_start: 'spin_start.wav',
    tick: 'tick.wav',
    win_normal: 'win_normal.wav',
    win_epic: 'win_epic.wav',
    win_legendary: 'win_legendary.wav',
  };
  let sfxCtx = null;
  const sfxBuffers = {};
  const sfxLoading = {};
  let sfxMuted = (() => {
    try { return localStorage.getItem('bb_chill_sfx_muted') === '1'; } catch { return false; }
  })();

  function ensureSfxCtx() {
    if (sfxMuted) return null;
    try {
      if (!sfxCtx) {
        const AC = window.AudioContext || window.webkitAudioContext;
        if (!AC) return null;
        sfxCtx = new AC();
      }
      if (sfxCtx.state === 'suspended') sfxCtx.resume().catch(() => {});
      return sfxCtx;
    } catch {
      return null;
    }
  }

  function preloadSfx(id) {
    if (sfxBuffers[id]) return Promise.resolve(sfxBuffers[id]);
    if (sfxLoading[id]) return sfxLoading[id];
    const ctx = ensureSfxCtx();
    if (!ctx || !SFX_FILES[id]) return Promise.resolve(null);
    sfxLoading[id] = fetch(`${SFX_BASE}${SFX_FILES[id]}?v=1`)
      .then((r) => (r.ok ? r.arrayBuffer() : null))
      .then((buf) => (buf ? ctx.decodeAudioData(buf) : null))
      .then((decoded) => {
        if (decoded) sfxBuffers[id] = decoded;
        return decoded;
      })
      .catch(() => null);
    return sfxLoading[id];
  }

  function preloadAllSfx() {
    if (sfxMuted) return;
    Object.keys(SFX_FILES).forEach((id) => preloadSfx(id));
  }

  function playSfx(id, rate = 1.0, volume = 0.82) {
    if (sfxMuted) return;
    const ctx = ensureSfxCtx();
    if (!ctx) return;
    const fire = (buf) => {
      if (!buf || sfxMuted) return;
      try {
        const src = ctx.createBufferSource();
        src.buffer = buf;
        src.playbackRate.value = rate;
        const g = ctx.createGain();
        g.gain.value = volume;
        src.connect(g).connect(ctx.destination);
        src.start();
      } catch {}
    };
    if (sfxBuffers[id]) {
      fire(sfxBuffers[id]);
    } else {
      preloadSfx(id).then(fire);
    }
  }

  let overlayEl = null;
  let state = null;
  let drawer = null; // null | 'claim' | 'exchange' | 'history'
  let spinning = false;
  let activeSlot = 4; // starts highlighting slot 4 (Thiên Dực) just like the mockup!
  let trailSlot = -1;
  let winnerSlot = -1;
  let statusMsg = '';
  let statusIsErr = false;
  let resultModal = null;

  async function api(path, body) {
    const opts = body
      ? { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body), credentials: 'same-origin' }
      : { method: 'GET', credentials: 'same-origin', cache: 'no-store' };
    const res = await fetch(path, opts);
    const data = await res.json().catch(() => ({ success: false, message: 'Lỗi phản hồi máy chủ.' }));
    if (!res.ok || data.success === false) {
      throw new Error(data.message || 'Thao tác thất bại.');
    }
    return data;
  }

  function esc(str) {
    return String(str ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function fmtTime(ms) {
    if (!ms) return '';
    const d = new Date(ms);
    const pad = (n) => String(n).padStart(2, '0');
    return `${pad(d.getHours())}:${pad(d.getMinutes())} ${pad(d.getDate())}/${pad(d.getMonth() + 1)}`;
  }

  function closeModal() {
    if (spinning) return;
    if (overlayEl) {
      overlayEl.remove();
      overlayEl = null;
    }
    resultModal = null;
    drawer = null;
  }

  async function refreshStatus() {
    try {
      state = await api('/api/chill/status');
      render();
    } catch (err) {
      statusMsg = err.message || 'Không tải được Vòng Quay Ô Vuông.';
      statusIsErr = true;
      render();
    }
  }

  function updateHighlights() {
    if (!overlayEl) return;
    overlayEl.querySelectorAll('.bb-sq-cell').forEach((node) => {
      const idx = Number(node.dataset.slotIndex);
      node.classList.toggle('is-active', idx === activeSlot);
      node.classList.toggle('is-trail', idx === trailSlot && idx !== activeSlot);
      node.classList.toggle('is-winner', idx === winnerSlot);
    });
  }

  function animate777To(targetIndex) {
    return new Promise((resolve) => {
      const N = 20;
      const start = Math.max(0, activeSlot) % N;
      const delta = (targetIndex - start + N) % N;
      const totalSteps = 2 * N + delta;
      let step = 0;
      let cur = start;
      function tick() {
        trailSlot = cur;
        cur = (cur + 1) % N;
        activeSlot = cur;
        updateHighlights();
        step++;
        const remain = totalSteps - step;
        const pitch = remain <= 10 ? 1.0 + (10 - remain) * 0.035 : 0.96 + (step % 4) * 0.02;
        playSfx('tick', pitch, 0.72);
        if (step >= totalSteps) {
          trailSlot = -1;
          winnerSlot = targetIndex;
          updateHighlights();
          setTimeout(resolve, 440);
          return;
        }
        let delay;
        if (step < 5) delay = 92 - step * 11;
        else if (remain > 12) delay = 36;
        else delay = 46 + Math.round(Math.pow(13 - remain, 1.55) * 7);
        setTimeout(tick, delay);
      }
      tick();
    });
  }

  async function doSpin(count) {
    if (spinning || !state) return;
    const cost = count === 10 ? state.spinCost10 : state.spinCost1;
    if ((state.tickets || 0) < cost) {
      statusMsg = `Chưa đủ Vé (cần ${cost} Vé). Mở "NHIỆM VỤ KIẾM VÉ" để nhận thêm!`;
      statusIsErr = true;
      render();
      return;
    }
    drawer = null;
    spinning = true;
    winnerSlot = -1;
    preloadAllSfx();
    playSfx('spin_start', 1.0, 0.82);
    statusMsg = count === 10 ? '🎰 Đang quay 10 lần liên tiếp...' : '🎰 Đang quay vòng 777...';
    statusIsErr = false;
    render();
    try {
      const resp = await api('/api/chill/spin', { count });
      const results = resp.results || [];
      const finalTarget = results.length ? Number(results[results.length - 1].slotIndex || 0) : 0;
      await animate777To(finalTarget);
      state = resp;
      const topRar = bestRarity(results);
      playSfx(
        topRar === 'legendary' ? 'win_legendary' : topRar === 'epic' ? 'win_epic' : 'win_normal',
        1.0,
        0.88
      );
      statusMsg = count === 10
        ? `Quay 10 lần thành công! (-${cost} Vé)`
        : `Trúng thưởng: ${results[0]?.name || 'Quà'}!`;
      statusIsErr = false;
      resultModal = {
        count,
        title: count === 10 ? 'KẾT QUẢ QUAY 10 LẦN' : 'CHÚC MỪNG TRÚNG THƯỞNG',
        items: results,
      };
    } catch (err) {
      statusMsg = err.message || 'Quay thưởng thất bại.';
      statusIsErr = true;
    } finally {
      spinning = false;
      render();
    }
  }

  async function doClaim(kind) {
    if (spinning) return;
    statusMsg = 'Đang nhận vé...';
    statusIsErr = false;
    render();
    try {
      const resp = await api('/api/chill/claim-tickets', { kind });
      state = resp;
      statusMsg = resp.message || 'Đã nhận Vé thành công!';
      statusIsErr = false;
    } catch (err) {
      statusMsg = err.message || 'Chưa thể nhận vé.';
      statusIsErr = true;
    }
    render();
  }

  async function doExchange(offerId) {
    if (spinning) return;
    statusMsg = 'Đang đổi quà...';
    statusIsErr = false;
    render();
    try {
      const resp = await api('/api/chill/exchange', { offerId });
      state = resp;
      statusMsg = resp.message || 'Đổi quà thành công!';
      statusIsErr = false;
    } catch (err) {
      statusMsg = err.message || 'Đổi quà thất bại.';
      statusIsErr = true;
    }
    render();
  }

  function renderDrawerHtml() {
    if (!drawer || !state) return '';
    if (drawer === 'claim') {
      const canDaily = !state.dailyFreeClaimed;
      return `
        <div class="bb-sq-drawer">
          <div class="bb-sq-drawer-head">
            <strong>🎫 NHIỆM VỤ KIẾM VÉ</strong>
            <button type="button" class="bb-sq-back-btn" data-action="closeDrawer">Quay lại</button>
          </div>
          <div class="bb-sq-row">
            <img src="/login_override/icons/chill_ticket.png" alt="Vé Quay 777">
            <div class="bb-sq-row-info">
              <b>Đăng Nhập Nhận Vé Mỗi Ngày</b>
              <span>Điểm danh đăng nhập hàng ngày nhận ngay +${state.dailyFreeAmount || 1} Vé Quay 777!</span>
            </div>
            <button type="button" class="bb-sq-row-btn" data-claim="daily" ${!canDaily ? 'disabled' : ''}>
              ${canDaily ? `NHẬN +${state.dailyFreeAmount || 1} VÉ` : 'ĐÃ NHẬN'}
            </button>
          </div>
          <div class="bb-sq-row">
            <img src="/login_override/icons/chill_ticket.png" alt="Rơi Xếp Hạng">
            <div class="bb-sq-row-info">
              <b>Rơi Trực Tiếp Khi Bắn Xếp Hạng</b>
              <span>Hoàn thành trận XH ≥ 2 phút (không đầu hàng): Tỉ lệ 10% rơi 1 Vé Quay 777 thẳng vào Túi đồ!</span>
            </div>
          </div>
        </div>
      `;
    }
    if (drawer === 'exchange') {
      const rows = (state.offers || [])
        .map((o) => {
          const ok = (state.tickets || 0) >= o.cost;
          return `
            <div class="bb-sq-row">
              <img src="${esc(o.icon)}" alt="" onerror="this.src='/html5/assets_fvn/items/gift_day.webp'">
              <div class="bb-sq-row-info">
                <b>${esc(o.name)} (${esc(o.badge)})</b>
                <span>${esc(o.subtitle)}</span>
              </div>
              <button type="button" class="bb-sq-row-btn" data-exchange-id="${esc(o.id)}" ${!ok ? 'disabled' : ''}>ĐỔI</button>
            </div>
          `;
        })
        .join('');
      return `
        <div class="bb-sq-drawer">
          <div class="bb-sq-drawer-head">
            <strong>🎁 TIỆM ĐỔI QUÀ (Vé: ${state.tickets})</strong>
            <button type="button" class="bb-sq-back-btn" data-action="closeDrawer">Quay lại</button>
          </div>
          ${rows}
        </div>
      `;
    }
    const list = (state.history || []).slice().reverse();
    const rows = list.length
      ? list
          .map(
            (h) => `
          <div class="bb-sq-row">
            <div class="bb-sq-row-info">
              <b style="color:${h.rarity === 'legendary' ? '#ffd94a' : h.rarity === 'epic' ? '#e0b0ff' : '#fff'}">${esc(h.title)}</b>
              <span>${h.cost ? `-${h.cost} Vé · ` : ''}${fmtTime(h.at)}</span>
            </div>
          </div>
        `
          )
          .join('')
      : `<div style="text-align:center;color:#bfd6f8;margin-top:20px;font-size:12px">Chưa có lịch sử trúng thưởng.</div>`;
    return `
      <div class="bb-sq-drawer">
        <div class="bb-sq-drawer-head">
          <strong>📜 LỊCH SỬ TRÚNG</strong>
          <button type="button" class="bb-sq-back-btn" data-action="closeDrawer">Quay lại</button>
        </div>
        ${rows}
      </div>
    `;
  }

  const STAR_SVG =
    '<svg class="bb-res-star-svg" viewBox="0 0 24 24" aria-hidden="true">' +
    '<path d="M12 1.5l2.7 7.2 7.3 2.8-7.3 2.8L12 21.5l-2.7-7.2L2 11.5l7.3-2.8z" fill="#fff4a8" stroke="#c86b00" stroke-width="1.3" stroke-linejoin="round"/>' +
    '</svg>';

  const RARITY_LABELS = {
    legendary: 'SIÊU HIẾM · LEGENDARY',
    epic: 'CỰC HIẾM · EPIC',
    rare: 'VẬT PHẨM HIẾM',
    common: 'QUÀ MAY MẮN',
  };

  function splitRewardName(fullName) {
    const raw = String(fullName || 'Phần thưởng').trim();
    const m = raw.match(/^(.*?)\s*[×xX]\s*([\d.,kKmM]+)$/);
    if (m && m[1]) {
      return { base: m[1].trim(), qty: '×' + m[2] };
    }
    return { base: raw, qty: '' };
  }

  function bestRarity(items) {
    const rank = { legendary: 4, epic: 3, rare: 2, common: 1 };
    let top = 'common';
    for (const it of items || []) {
      const r = it?.rarity || 'common';
      if ((rank[r] || 1) > (rank[top] || 1)) top = r;
    }
    return top;
  }

  function renderResultPopup() {
    if (!resultModal) return '';
    const items = resultModal.items || [];
    const isMulti = items.length > 1;
    const topRar = bestRarity(items);
    const spinAgainCount = resultModal.count === 10 ? 10 : 1;
    const spinAgainCost = spinAgainCount === 10 ? (state?.spinCost10 || 10) : (state?.spinCost1 || 1);
    const canSpinAgain = (state?.tickets || 0) >= spinAgainCost;

    let bodyHtml = '';
    if (!isMulti && items.length === 1) {
      const r = items[0];
      const rar = r.rarity || 'common';
      const { base, qty } = splitRewardName(r.name);
      bodyHtml = `
        <div class="bb-res-tier-pill rar-${esc(rar)}">${RARITY_LABELS[rar] || RARITY_LABELS.common}</div>
        <div class="bb-res-hero-wrap">
          <div class="bb-res-hero-card rar-${esc(rar)}">
            <img src="${esc(r.icon)}" alt="${esc(r.name)}" onerror="this.src='/html5/assets_fvn/items/gift_day.webp'">
            ${qty ? `<span class="bb-res-qty-tag">${esc(qty)}</span>` : ''}
          </div>
          <div class="bb-res-hero-name">${esc(base)}</div>
          <div class="bb-res-hero-sub">Đã cộng trực tiếp vào Túi đồ / Tài khoản của bạn</div>
        </div>
      `;
    } else {
      const itemsHtml = items
        .map((r, i) => {
          const rar = r.rarity || 'common';
          const { base, qty } = splitRewardName(r.name);
          return `
            <div class="bb-chill-result-item rar-${esc(rar)}" style="animation-delay:${i * 38}ms">
              ${qty ? `<span class="bb-res-mini-qty">${esc(qty)}</span>` : ''}
              <img src="${esc(r.icon)}" alt="${esc(r.name)}" onerror="this.src='/html5/assets_fvn/items/gift_day.webp'">
              <span>${esc(base)}</span>
            </div>
          `;
        })
        .join('');
      bodyHtml = `
        <div class="bb-res-tier-pill rar-${esc(topRar)}">${RARITY_LABELS[topRar] || RARITY_LABELS.common} · ${items.length} PHẦN THƯỞNG</div>
        <div class="bb-chill-result-grid">${itemsHtml}</div>
      `;
    }

    return `
      <div class="bb-chill-result-pop tier-${esc(topRar)}" data-action="closeResult">
        <div class="bb-res-sunburst" aria-hidden="true"></div>
        <div class="bb-chill-result-box ${isMulti ? 'is-multi' : 'is-single'} tier-${esc(topRar)}" onclick="event.stopPropagation()">
          <div class="bb-res-ribbon">
            ${STAR_SVG}
            <span class="bb-res-ribbon-text">${esc(resultModal.title)}</span>
            ${STAR_SVG}
          </div>
          ${bodyHtml}
          <div class="bb-res-actions">
            <button type="button" class="bb-res-cta is-blue" data-action="spinAgain" data-spin-count="${spinAgainCount}" ${!canSpinAgain ? 'disabled' : ''}>
              ${spinAgainCount === 10 ? `QUAY TIẾP x10 (${spinAgainCost} VÉ)` : `QUAY TIẾP (${spinAgainCost} VÉ)`}
            </button>
            <button type="button" class="bb-res-cta is-gold" data-action="closeResult">NHẬN QUÀ</button>
          </div>
        </div>
      </div>
    `;
  }

  function render() {
    if (!overlayEl) return;
    const slots = state?.slots || [];
    const tickets = state ? state.tickets : '...';
    const pity = state?.pity || 0;
    const pityMax = state?.pityMax || 30;
    const hasClaimable = state && !state.dailyFreeClaimed;
    const bulbs = Array.from({ length: 13 }, () => '<span class="bb-sq-bulb"></span>').join('');

    const cellsHtml = PERIMETER_COORDS.map(([col, row, dir], idx) => {
      const s = slots[idx];
      if (!s) {
        return `<div class="bb-sq-cell" style="grid-column:${col};grid-row:${row}"></div>`;
      }
      const cls = [
        'bb-sq-cell',
        `rar-${s.rarity || 'common'}`,
        idx === activeSlot ? 'is-active' : '',
        idx === trailSlot && idx !== activeSlot ? 'is-trail' : '',
        idx === winnerSlot ? 'is-winner' : '',
      ].join(' ');
      const crown = s.rarity === 'legendary' ? '<span class="bb-sq-cell-crown">👑</span>' : '';
      return `
        <div class="${cls}" data-slot-index="${idx}" title="${esc(s.name)}" style="grid-column:${col};grid-row:${row}">
          ${crown}
          <img src="${esc(s.icon)}" alt="${esc(s.name)}" onerror="this.src='/html5/assets_fvn/items/gift_day.webp'">
          <div class="bb-sq-cell-lbl">${esc(s.label || s.name)}</div>
          <span class="bb-sq-pointer dir-${dir}">${POINTER_SVG}</span>
        </div>
      `;
    }).join('');

    overlayEl.innerHTML = `
      <div class="bb-chill-stage ${spinning ? 'is-spinning' : ''}">
        <button type="button" class="bb-chill-sfx-btn ${sfxMuted ? 'is-muted' : ''}" data-action="toggleSfx" title="${sfxMuted ? 'Bật âm thanh vòng quay' : 'Tắt âm thanh vòng quay'}" aria-label="Âm thanh">${sfxMuted ? '🔇' : '🔊'}</button>
        <button type="button" class="bb-chill-close" data-action="close" aria-label="Đóng">×</button>

        <div class="bb-sq-bulbs-col is-left">${bulbs}</div>
        <div class="bb-sq-bulbs-col is-right">${bulbs}</div>

        <div class="bb-sq-grid">${cellsHtml}</div>

        <button type="button" class="bb-sq-center-hotspot" data-action="spin1" title="Bắt đầu quay (1 Vé)" aria-label="Bắt đầu quay" ${spinning ? 'disabled' : ''}></button>

        <div class="bb-sq-controls">
          <div class="bb-sq-ticket-row">
            <div class="bb-sq-ticket-pill">SỐ VÉ CỦA BẠN: <b>${tickets}</b> <img src="/login_override/icons/chill_ticket.png" alt="Vé" style="width:2.3cqh;height:2.3cqh;object-fit:contain;vertical-align:middle"></div>
            <div class="bb-sq-pity-badge" title="Quay đủ ${pityMax} lần chắc chắn nổ hũ Siêu Hiếm">🔥 ${pity}/${pityMax}</div>
          </div>

          <div class="bb-sq-spin-row">
            <button type="button" class="bb-sq-btn is-blue" data-action="spin1" ${spinning ? 'disabled' : ''}>
              <strong>QUAY 1 LẦN</strong>
              <small>(${state?.spinCost1 || 1} VÉ)</small>
            </button>
            <button type="button" class="bb-sq-btn is-gold" data-action="spin10" ${spinning ? 'disabled' : ''}>
              <strong>QUAY 10 LẦN</strong>
              <small>(${state?.spinCost10 || 10} VÉ)</small>
            </button>
          </div>

          <div class="bb-sq-subtabs">
            <button type="button" class="bb-sq-subtab" data-drawer="claim">
              NHIỆM VỤ KIẾM VÉ${hasClaimable ? '<span class="bb-sq-dot"></span>' : ''}
            </button>
            <button type="button" class="bb-sq-subtab" data-drawer="exchange">TIỆM ĐỔI QUÀ</button>
            <button type="button" class="bb-sq-subtab" data-drawer="history">LỊCH SỬ TRÚNG</button>
          </div>
        </div>

        ${renderDrawerHtml()}
        ${statusMsg ? `<div class="bb-sq-toast ${statusIsErr ? 'is-err' : ''}">${esc(statusMsg)}</div>` : ''}
        ${renderResultPopup()}
      </div>
    `;

    overlayEl.onclick = (e) => {
      if (e.target === overlayEl) closeModal();
    };
    overlayEl.querySelectorAll('[data-action="close"]').forEach((b) => (b.onclick = closeModal));
    overlayEl.querySelectorAll('[data-action="toggleSfx"]').forEach((b) => (b.onclick = () => {
      sfxMuted = !sfxMuted;
      try { localStorage.setItem('bb_chill_sfx_muted', sfxMuted ? '1' : '0'); } catch {}
      if (!sfxMuted) {
        preloadAllSfx();
        playSfx('tick', 1.05, 0.7);
      }
      render();
    }));
    overlayEl.querySelectorAll('[data-action="closeDrawer"]').forEach((b) => (b.onclick = () => { drawer = null; render(); }));
    overlayEl.querySelectorAll('[data-action="closeResult"]').forEach((b) => (b.onclick = () => { resultModal = null; render(); }));
    overlayEl.querySelectorAll('[data-action="spinAgain"]').forEach((b) => (b.onclick = () => {
      const cnt = Number(b.dataset.spinCount || 1);
      resultModal = null;
      doSpin(cnt);
    }));
    overlayEl.querySelectorAll('[data-action="spin1"]').forEach((b) => (b.onclick = () => doSpin(1)));
    overlayEl.querySelectorAll('[data-action="spin10"]').forEach((b) => (b.onclick = () => doSpin(10)));
    overlayEl.querySelectorAll('[data-drawer]').forEach((b) => (b.onclick = () => {
      if (spinning) return;
      drawer = b.dataset.drawer;
      statusMsg = '';
      render();
    }));
    overlayEl.querySelectorAll('[data-claim]').forEach((b) => (b.onclick = () => doClaim(b.dataset.claim)));
    overlayEl.querySelectorAll('[data-exchange-id]').forEach((b) => (b.onclick = () => doExchange(b.dataset.exchangeId)));
  }

  window.bbOpenChillEvent = function () {
    drawer = null;
    statusMsg = '';
    statusIsErr = false;
    resultModal = null;
    if (!overlayEl) {
      overlayEl = document.createElement('div');
      overlayEl.className = 'bb-chill-overlay';
      overlayEl.dataset.testid = 'bb-chill-event-modal';
      document.body.appendChild(overlayEl);
    }
    render();
    refreshStatus();
  };

  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && overlayEl && !spinning) {
      if (resultModal) {
        resultModal = null;
        render();
      } else if (drawer) {
        drawer = null;
        render();
      } else {
        closeModal();
      }
    }
  });
})();
