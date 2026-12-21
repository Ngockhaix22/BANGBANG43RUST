/* BangBang UI Polish — Player Context Menu (classic inspect card) */
(function () {
  if (window.__bbUiPolishInit) return;
  window.__bbUiPolishInit = true;

  // Ensure crisp Bang Bang 43 game logo favicon on the browser tab
  (function ensureFavicon() {
    try {
      const head = document.head || document.documentElement;
      if (!head) return;
      document.querySelectorAll('link[rel~="icon"]').forEach((n) => n.remove());
      const l1 = document.createElement('link');
      l1.rel = 'icon';
      l1.type = 'image/png';
      l1.sizes = '64x64';
      l1.href = '/login_override/icons/favicon-64.png?v=1';
      const l2 = document.createElement('link');
      l2.rel = 'shortcut icon';
      l2.href = '/favicon.ico?v=1';
      head.append(l1, l2);
    } catch {}
  })();

  const BLACKLIST_KEY = 'bb43_player_blacklist_v1';
  const loadBlacklist = () => {
    try {
      const raw = JSON.parse(localStorage.getItem(BLACKLIST_KEY) || '[]');
      return new Set(Array.isArray(raw) ? raw.map((s) => String(s).toLowerCase()) : []);
    } catch {
      return new Set();
    }
  };
  const saveBlacklist = (set) => {
    try {
      localStorage.setItem(BLACKLIST_KEY, JSON.stringify([...set]));
    } catch {}
  };

  const notify = (msg) => {
    if (typeof window.fvnShowToast === 'function') {
      window.fvnShowToast(msg);
      return;
    }
    const toast = document.createElement('div');
    toast.textContent = msg;
    Object.assign(toast.style, {
      position: 'fixed',
      left: '50%',
      bottom: '28px',
      transform: 'translateX(-50%)',
      zIndex: '9999',
      padding: '8px 16px',
      borderRadius: '10px',
      background: 'rgba(10, 32, 62, 0.94)',
      border: '1px solid #7dd3fc',
      color: '#ffffff',
      font: '700 13px/1.3 Tahoma, Arial, sans-serif',
      boxShadow: '0 6px 20px rgba(0,0,0,0.4)',
      pointerEvents: 'none',
    });
    document.body.append(toast);
    setTimeout(() => toast.remove(), 2400);
  };

  let activeMenu = null;
  function closeMenu() {
    if (!activeMenu) return;
    activeMenu.backdrop?.remove();
    activeMenu.card?.remove();
    window.removeEventListener('keydown', activeMenu.onKey);
    activeMenu = null;
  }

  function openWhisper(targetName) {
    const field = document.querySelector('.fvn-chat-field');
    if (field) {
      field.value = `/w ${targetName} `;
      field.focus();
      notify(`Đã mở chat riêng với ${targetName}.`);
      return;
    }
    notify(`Gõ /w ${targetName} <nội dung> trong khung chat để chat riêng.`);
  }

  function copyName(text) {
    if (!text) return;
    if (navigator.clipboard?.writeText) {
      navigator.clipboard.writeText(text).then(
        () => notify(`Đã copy tên gọi: ${text}`),
        () => notify(`Tên gọi: ${text}`)
      );
    } else {
      try {
        const ta = document.createElement('textarea');
        ta.value = text;
        ta.style.position = 'fixed';
        ta.style.opacity = '0';
        document.body.append(ta);
        ta.select();
        document.execCommand('copy');
        ta.remove();
        notify(`Đã copy tên gọi: ${text}`);
      } catch {
        notify(`Tên gọi: ${text}`);
      }
    }
  }

  window.bbOpenPlayerMenu = function bbOpenPlayerMenu(opts = {}) {
    closeMenu();
    const { anchor, accountId, username, name, level, own = false, isFriend: initFriend = false, inBattle = false, ui } = opts;
    const displayName = String(name || username || (accountId ? `Người chơi #${accountId}` : 'Người chơi'));
    const lookupKey = username || (accountId ? String(accountId) : displayName);

    const backdrop = document.createElement('div');
    backdrop.className = 'bb-player-menu-backdrop';
    backdrop.addEventListener('click', closeMenu);
    backdrop.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      closeMenu();
    });

    const card = document.createElement('div');
    card.className = 'bb-player-menu';
    card.setAttribute('role', 'menu');
    card.setAttribute('aria-label', `Menu người chơi ${displayName}`);

    const nameEl = document.createElement('div');
    nameEl.className = 'bb-pm-name';
    nameEl.textContent = displayName;

    const guildEl = document.createElement('div');
    guildEl.className = 'bb-pm-meta';
    guildEl.textContent = 'Guild: Chưa có';

    const teamEl = document.createElement('div');
    teamEl.className = 'bb-pm-meta';
    teamEl.textContent = `Team: Cấp ${Number(level) || 1}`;

    const divider = document.createElement('div');
    divider.className = 'bb-pm-divider';

    const list = document.createElement('div');
    list.className = 'bb-pm-list';

    const state = {
      isFriend: !!initFriend,
      username: username || '',
      guildName: '',
      guildLevel: 0,
      teamName: '',
      teamLevel: 0,
      blocked: loadBlacklist().has(displayName.toLowerCase()),
    };

    const mkItem = (label, onClick, disabled = false) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'bb-pm-item';
      btn.textContent = label;
      btn.disabled = !!disabled;
      if (!disabled && typeof onClick === 'function') {
        btn.addEventListener('click', (e) => {
          e.stopPropagation();
          onClick();
        });
      }
      return btn;
    };

    const renderItems = () => {
      list.replaceChildren();
      guildEl.textContent = state.guildName
        ? `Guild: ${state.guildName}(${state.guildLevel} lv)`
        : 'Guild: Chưa có';
      teamEl.textContent = state.teamName
        ? `Team: ${state.teamName}(${state.teamLevel || 1}lv)`
        : `Cấp nhân vật: Lv.${Number(level) || 1}`;

      const targetIdForFriend = state.username || displayName;

      // 1. Thêm bạn bè
      list.append(
        mkItem(
          state.isFriend ? 'Đã là bạn bè' : 'Thêm bạn bè',
          async () => {
            try {
              const res = await fetch('/api/player/friend/add', {
                method: 'POST',
                credentials: 'same-origin',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ target: targetIdForFriend }),
              });
              const out = await res.json().catch(() => null);
              if (out?.success) {
                state.isFriend = true;
                notify(out.message || `Đã thêm ${displayName} vào danh sách bạn bè!`);
                renderItems();
              } else {
                notify(out?.message || 'Không thể kết bạn.');
              }
            } catch {
              notify('Lỗi kết nối máy chủ.');
            }
          },
          own || state.isFriend
        )
      );

      // 2. Bái làm Sư Phụ
      list.append(
        mkItem(
          'Bái làm Sư Phụ',
          () => {
            notify(`Đã gửi lời mời bái ${displayName} làm Sư Phụ!`);
            closeMenu();
          },
          own
        )
      );

      // 3. Chat riêng
      list.append(
        mkItem(
          'Chat riêng',
          () => {
            closeMenu();
            openWhisper(state.username || displayName);
          },
          own
        )
      );

      // 4. Copy tên gọi
      list.append(
        mkItem('Copy tên gọi', () => {
          copyName(displayName);
          closeMenu();
        })
      );

      // 5. Thêm vào sổ đen / Gỡ sổ đen
      list.append(
        mkItem(
          state.blocked ? 'Gỡ khỏi sổ đen' : 'Thêm vào sổ đen',
          () => {
            const set = loadBlacklist();
            const k = displayName.toLowerCase();
            if (set.has(k)) {
              set.delete(k);
              state.blocked = false;
              notify(`Đã gỡ ${displayName} khỏi sổ đen.`);
            } else {
              set.add(k);
              state.blocked = true;
              notify(`Đã thêm ${displayName} vào sổ đen.`);
            }
            saveBlacklist(set);
            renderItems();
          },
          own
        )
      );

      // 6. Mời vào Guild
      list.append(
        mkItem(
          'Mời vào Guild',
          () => {
            notify(`Đã gửi lời mời ${displayName} gia nhập Guild.`);
            closeMenu();
          },
          own || !!state.guildName
        )
      );

      // 7. Xóa (xóa bạn bè)
      list.append(
        mkItem(
          'Xóa',
          async () => {
            try {
              const res = await fetch('/api/player/friend/remove', {
                method: 'POST',
                credentials: 'same-origin',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ target: targetIdForFriend }),
              });
              const out = await res.json().catch(() => null);
              if (out?.success) {
                state.isFriend = false;
                notify(`Đã xóa ${displayName} khỏi danh sách bạn bè.`);
                renderItems();
              } else {
                notify(out?.message || 'Không thể xóa bạn bè.');
              }
            } catch {
              notify('Lỗi kết nối máy chủ.');
            }
          },
          own || !state.isFriend
        )
      );

      // 8. Quan sát (trận đấu)
      list.append(
        mkItem(
          'Quan sát',
          () => {
            closeMenu();
            if (own) ui?.navigate?.('profile');
            else ui?.openPlayerProfile?.(state.username || accountId || displayName);
          },
          !inBattle
        )
      );
    };

    const watchBtn = document.createElement('button');
    watchBtn.type = 'button';
    watchBtn.className = 'bb-pm-watch-btn';
    watchBtn.textContent = 'QUAN SÁT';
    watchBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      closeMenu();
      if (own) ui?.navigate?.('profile');
      else ui?.openPlayerProfile?.(state.username || accountId || displayName);
    });

    card.append(nameEl, guildEl, teamEl, divider, list, watchBtn);
    renderItems();

    document.body.append(backdrop, card);

    // Position neatly next to the clicked anchor button, clamped inside viewport
    const rect = anchor?.getBoundingClientRect?.() || { left: window.innerWidth / 2, top: window.innerHeight / 2, right: window.innerWidth / 2, bottom: window.innerHeight / 2 };
    const cardW = 214;
    const cardH = Math.max(296, card.offsetHeight || 296);
    let left = rect.left - cardW - 8;
    if (left < 10) left = Math.min(window.innerWidth - cardW - 10, rect.right + 8);
    let top = rect.top - 10;
    if (top + cardH > window.innerHeight - 10) top = Math.max(10, window.innerHeight - cardH - 10);
    if (top < 10) top = 10;
    card.style.left = `${Math.round(left)}px`;
    card.style.top = `${Math.round(top)}px`;

    const onKey = (e) => {
      if (e.key === 'Escape') closeMenu();
    };
    window.addEventListener('keydown', onKey);
    activeMenu = { backdrop, card, onKey };

    // Live-hydrate Guild/Friend/Team info from server
    if (lookupKey) {
      fetch(`/api/player/profile?user=${encodeURIComponent(lookupKey)}`, { credentials: 'same-origin', cache: 'no-store' })
        .then((r) => (r.ok ? r.json() : null))
        .then((data) => {
          if (!data?.success || !card.isConnected) return;
          if (data.username) state.username = data.username;
          if (typeof data.isFriend === 'boolean') state.isFriend = data.isFriend;
          if (data.guildName) {
            state.guildName = data.guildName;
            state.guildLevel = Number(data.guildLevel || 1);
          }
          if (data.teamName) {
            state.teamName = data.teamName;
            state.teamLevel = Number(data.teamLevel || 1);
          }
          if (data.profile?.name) nameEl.textContent = data.profile.name;
          renderItems();
        })
        .catch(() => {});
    }
  };
  // Live sync: ensure player bar shows "Đang ghép trận" whenever ranked search dock is active
  function syncMatchingStatusAndMailGlow() {
    const searching = !!document.querySelector('.m84-rank-start-dock.is-searching:not([hidden])');
    const statuses = document.querySelectorAll('.m81337-online-player .m81337-online-status');
    for (const el of statuses) {
      const txt = (el.textContent || '').trim();
      if (searching) {
        if (txt.includes('Trong phòng') || txt === 'Tìm trận rank' || txt === 'Đang ghép rank') {
          el.dataset.bbOrigStatus = txt;
          el.textContent = 'Đang ghép trận';
          el.title = 'Đang ghép trận';
          el.style.color = '#ffe875';
        }
      } else if (el.dataset.bbOrigStatus && txt === 'Đang ghép trận') {
        el.textContent = el.dataset.bbOrigStatus;
        el.title = el.dataset.bbOrigStatus;
        el.style.color = '';
        delete el.dataset.bbOrigStatus;
      }
    }
    const mailBtn = document.querySelector('.fvn-social-item[aria-label="Hòm thư"]');
    const mailBadge = mailBtn?.querySelector('.fvn-social-badge');
    const socialBtn = document.querySelector('.fvn-social-btn');
    const hasUnread = !!(mailBadge && !mailBadge.hidden && Number(mailBadge.textContent) > 0);
    if (mailBtn) mailBtn.classList.toggle('bb-mail-glow', hasUnread);
    if (socialBtn) socialBtn.classList.toggle('bb-mail-glow', hasUnread);

    // Suppress duplicate error bars when an identical native tip is already visible
    const now = Date.now();
    const nativeTips = [...document.querySelectorAll('.m8-tip, .m84-tip, .fvn-toast, [role="status"]')];
    const errEl = document.querySelector('.m8-error');
    if (errEl && !errEl.hidden) {
      const txt = (errEl.textContent || '').trim();
      if (!txt) {
        errEl.classList.add('bb-dup-hidden');
      } else {
        const dup = nativeTips.some((n) => n !== errEl && !n.hidden && (n.textContent || '').trim() === txt);
        errEl.classList.toggle('bb-dup-hidden', dup);
      }
    }
    for (const stEl of document.querySelectorAll('.m8-account-status, .m8-status')) {
      const txt = (stEl.textContent || '').trim();
      if (!txt) {
        stEl.classList.add('bb-faded');
        continue;
      }
      if (stEl.dataset.bbLastTxt !== txt) {
        stEl.dataset.bbLastTxt = txt;
        stEl.dataset.bbShownAt = String(now);
        stEl.classList.remove('bb-faded');
      } else if (now - Number(stEl.dataset.bbShownAt || now) > 3400) {
        stEl.classList.add('bb-faded');
      }
    }
  }
  setInterval(syncMatchingStatusAndMailGlow, 400);

  let bbToastTimer = 0;
  window.bbShowToast = function bbShowToast(message, tone = 'ok') {
    const text = String(message || '').trim();
    if (!text) return;
    let el = document.getElementById('bb-one-shot-toast');
    if (!el) {
      el = document.createElement('div');
      el.id = 'bb-one-shot-toast';
      Object.assign(el.style, {
        position: 'fixed',
        top: '18px',
        left: '50%',
        transform: 'translateX(-50%)',
        zIndex: '2147483000',
        padding: '9px 22px',
        borderRadius: '10px',
        fontWeight: '800',
        fontSize: '14px',
        color: '#fff',
        pointerEvents: 'none',
        boxShadow: '0 8px 24px rgba(0,0,0,0.45)',
        transition: 'opacity 0.25s ease',
        maxWidth: '88vw',
        textAlign: 'center',
      });
      document.body.appendChild(el);
    }
    if (tone === 'err') {
      el.style.background = 'linear-gradient(180deg,rgba(180,28,36,0.95),rgba(120,16,24,0.95))';
      el.style.border = '1.5px solid #ffd86b';
    } else {
      el.style.background = 'linear-gradient(180deg,rgba(14,96,74,0.95),rgba(8,60,48,0.95))';
      el.style.border = '1.5px solid #6ef2c4';
    }
    el.textContent = text;
    el.style.opacity = '1';
    el.hidden = false;
    if (bbToastTimer) clearTimeout(bbToastTimer);
    bbToastTimer = setTimeout(() => {
      el.style.opacity = '0';
      setTimeout(() => { if (el.style.opacity === '0') el.hidden = true; }, 260);
    }, 2400);
  };

  window.bbNotifyNewMail = function bbNotifyNewMail(addCount = 1) {
    const mailBtn = document.querySelector('.fvn-social-item[aria-label="Hòm thư"]');
    const mailBadge = mailBtn?.querySelector('.fvn-social-badge');
    const socialBtn = document.querySelector('.fvn-social-btn');
    const socialBadge = socialBtn?.querySelector('.fvn-social-badge');
    const cur = mailBadge && !mailBadge.hidden ? (parseInt(mailBadge.textContent, 10) || 0) : 0;
    const next = Math.max(1, cur + (Number(addCount) || 1));
    const txt = next > 99 ? '99+' : String(next);
    if (mailBadge) {
      mailBadge.textContent = txt;
      mailBadge.hidden = false;
    }
    if (socialBadge) {
      socialBadge.textContent = txt;
      socialBadge.hidden = false;
    }
    if (mailBtn) {
      mailBtn.title = `Hòm thư (${txt} chưa đọc)`;
      mailBtn.classList.add('bb-mail-glow');
    }
    if (socialBtn) {
      socialBtn.classList.add('bb-mail-glow');
    }
    try {
      window.__bbClient?.refreshMailbox?.();
    } catch {}
  };

  /* ── Periodic Discord Promo Marquee Banner (every 60s, 2 full loops, outer Lobby ONLY) ── */
  (function initDiscordPromoTicker() {
    if (window.__bbPromoTickerInit) return;
    window.__bbPromoTickerInit = true;

    const CYCLE_MS = 60_000;      // Lặp lại mỗi 1 phút
    const LOOP_MS = 9_500;        // Mỗi vòng chạy ~9.5s x 2 vòng = ~19s rồi tự tắt
    const LOOPS = 2;
    const FIRST_DELAY_MS = 3_000; // Lượt đầu hiện sau 3 giây khi vào sảnh
    const DEFAULT_DISCORD_URL = 'https://discord.gg/4USNuXh5R';

    const PROMO_MESSAGES = [
      '<span class="bb-promo-tag">DISCORD</span> Tham gia Discord Bang Bang 43 để <span class="bb-promo-hi">báo lỗi, góp ý</span> &amp; săn <span class="bb-promo-hi">Giftcode miễn phí</span> mỗi tuần! <span class="bb-promo-cta">Vào ngay</span>',
      '<span class="bb-promo-tag">GIFTCODE</span> Event phát <span class="bb-promo-hi">Code Xu &amp; Skin</span> độc quyền đang diễn ra trên Discord Bang Bang 43 — báo lỗi nhanh, nhận quà sớm! <span class="bb-promo-cta">Nhấn để tham gia</span>',
      '<span class="bb-promo-tag">CỘNG ĐỒNG</span> Tìm đồng đội <span class="bb-promo-hi">leo Xếp Hạng</span>, xem lịch bảo trì &amp; nhận <span class="bb-promo-hi">Code sự kiện</span> tại Discord chính thức Bang Bang 43! <span class="bb-promo-cta">Mở Discord</span>',
    ];

    let msgIdx = 0;
    let hostEl = null;
    let hideTimer = null;
    let nextTimer = null;

    const getDiscordUrl = () => {
      const a = document.querySelector('a[data-testid="m8-social-discord"]');
      return (a && a.href && /^https?:\/\//i.test(a.href)) ? a.href : DEFAULT_DISCORD_URL;
    };

    const hasOpenOverlay = () => {
      const selectors = [
        '.bb-srv-notify.is-open',
        '.bb-chill-overlay',
        '.m8-modal-shade',
        '.m8-account-modal',
        '.m85-settings-surface',
        '.m81332-economy-shade',
        '.fvn-ev-backdrop',
        '.fvn-modal',
        '.fvn-overlay',
        '[role="dialog"]',
      ];
      for (const sel of selectors) {
        for (const n of document.querySelectorAll(sel)) {
          if (n.hidden) continue;
          const cs = window.getComputedStyle(n);
          if (cs.display !== 'none' && cs.visibility !== 'hidden' && Number(cs.opacity) > 0.05) {
            return true;
          }
        }
      }
      return false;
    };

    // Chỉ hiển thị ở Lobby ngoài (ẩn hoàn toàn khi mở bất kỳ phòng, gara, shop, sự kiện, modal hay vào trận)
    const isLobbyVisible = () => {
      if (document.body.dataset.m8Battle === 'true') return false;
      const shell = document.querySelector('.m8-shell');
      if (!shell || shell.hidden) return false;
      if ((shell.dataset?.screen || '') !== 'lobby') return false;
      const battle = document.getElementById('battle-panel');
      if (battle && !battle.hidden && window.getComputedStyle(battle).display !== 'none') return false;
      if (hasOpenOverlay()) return false;
      return true;
    };

    const ensureHost = () => {
      if (hostEl && hostEl.isConnected) return hostEl;
      hostEl = document.createElement('div');
      hostEl.className = 'bb-promo-ticker';
      hostEl.setAttribute('role', 'region');
      hostEl.setAttribute('aria-label', 'Thông báo Discord Bang Bang 43');
      hostEl.innerHTML =
        `<a class="bb-promo-ticker-link" href="${DEFAULT_DISCORD_URL}" target="_blank" rel="noopener noreferrer" title="Nhấn để tham gia Discord Bang Bang 43">` +
          `<img class="bb-promo-ticker-bg" src="/login_override/promo_banner.webp?v=2" alt="" draggable="false" />` +
          `<span class="bb-promo-ticker-sheen" aria-hidden="true"></span>` +
          `<span class="bb-promo-sparkle sp-1" aria-hidden="true">✦</span>` +
          `<span class="bb-promo-sparkle sp-2" aria-hidden="true">✧</span>` +
          `<span class="bb-promo-sparkle sp-3" aria-hidden="true">✦</span>` +
          `<span class="bb-promo-sparkle sp-4" aria-hidden="true">✧</span>` +
          `<div class="bb-promo-viewport"><div class="bb-promo-track"></div></div>` +
        `</a>`;
      document.body.appendChild(hostEl);
      return hostEl;
    };

    const hideBanner = () => {
      if (hideTimer) { clearTimeout(hideTimer); hideTimer = null; }
      if (hostEl) hostEl.classList.remove('is-visible');
    };

    const showBanner = ({ force = false } = {}) => {
      if (!force && !isLobbyVisible()) return false;
      const el = ensureHost();
      const link = el.querySelector('.bb-promo-ticker-link');
      if (link) link.href = getDiscordUrl();
      const viewport = el.querySelector('.bb-promo-viewport');
      if (viewport) {
        const html = PROMO_MESSAGES[msgIdx % PROMO_MESSAGES.length];
        msgIdx = (msgIdx + 1) % PROMO_MESSAGES.length;
        const track = document.createElement('div');
        track.className = 'bb-promo-track';
        track.style.setProperty('--bb-promo-loop-dur', `${(LOOP_MS / 1000).toFixed(2)}s`);
        track.innerHTML = html;
        track.addEventListener('animationend', hideBanner, { once: true });
        viewport.replaceChildren(track);
      }
      requestAnimationFrame(() => el.classList.add('is-visible'));
      if (hideTimer) clearTimeout(hideTimer);
      hideTimer = setTimeout(hideBanner, LOOP_MS * LOOPS + 500);
      return true;
    };

    const scheduleNext = (delayMs) => {
      if (nextTimer) clearTimeout(nextTimer);
      nextTimer = setTimeout(() => {
        if (isLobbyVisible()) {
          showBanner();
          scheduleNext(CYCLE_MS);
        } else {
          scheduleNext(3_000);
        }
      }, delayMs);
    };

    // Tự ẩn ngay lập tức nếu người chơi rời sảnh ngoài (mở Gara/Shop/Phòng/Sự kiện/Vào trận)
    setInterval(() => {
      if (hostEl && hostEl.classList.contains('is-visible') && !isLobbyVisible()) {
        hideBanner();
      }
    }, 250);

    scheduleNext(FIRST_DELAY_MS);
    window.bbPromoTicker = {
      showNow: () => { showBanner({ force: true }); scheduleNext(CYCLE_MS); },
      hide: hideBanner,
    };
  })();
})();
