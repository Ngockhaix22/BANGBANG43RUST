(() => {
  'use strict';
  if (window.__bbMobileHudInit) return;
  window.__bbMobileHudInit = true;

  const U = '/login_override/mobile_hud/user/';
  const isTouchDevice = () => {
    const ua = (typeof navigator !== 'undefined' && navigator.userAgent) || '';
    if (/Windows NT|Win64|WOW64|Linux x86_64|CrOS/i.test(ua)) return false;
    const uaMobile =
      (typeof navigator !== 'undefined' && navigator.userAgentData?.mobile === true) ||
      /Android|webOS|iPhone|iPad|iPod|BlackBerry|IEMobile|Opera Mini/i.test(ua) ||
      (/Macintosh/i.test(ua) && (navigator.maxTouchPoints || 0) > 1);
    if (uaMobile) return true;
    const coarseOnly =
      !!window.matchMedia?.('(pointer: coarse) and (hover: none)').matches &&
      !window.matchMedia?.('(any-pointer: fine)').matches;
    return coarseOnly;
  };
  const qsMobile = new URLSearchParams(location.search).get('mobile');
  let mobileEnabled = qsMobile === '1' ? true : qsMobile === '0' ? false : isTouchDevice();
  // Điện thoại: tắt hẳn nhạc cho nhẹ máy. File này (defer) chạy trước fvn_music_player.js nên
  // trình phát YouTube không khởi tạo; cờ thứ hai giữ nhạc nền sảnh im. Âm thanh hiệu ứng vẫn còn.
  if (mobileEnabled) {
    window.__bbYoutubeMusicInit = true;
    window.__fvnYoutubeMusicActive = true;
  }

  // ── Mobile Preferences: Anti-Zoom, Fullscreen, Low-Graphics & Scale ──
  const LS_BATTLE_SCALE = 'bb_mob_battle_scale_v1';
  const LS_HUD_SCALE = 'bb_mob_hud_scale_v1';
  const LS_GFX_RES = 'bb_gfx_res_scale_v1';
  const LS_CUSTOM_LAYOUT = 'bb_mob_custom_layout_v1';

  const CUSTOM_CONTROLS = [
    { key: 'joy',     label: 'Joystick di chuyển', shape: 'circle' },
    { key: 'fire',    label: 'Nút Bắn thường',     shape: 'circle' },
    { key: 'npcfire', label: 'Bắn NPC / Trụ / Thùng', shape: 'circle' },
    { key: 'sk1',     label: 'Chiêu 1 (R)',        shape: 'circle', color: '#46dcff', short: 'R' },
    { key: 'sk2',     label: 'Chiêu 2 (E)',        shape: 'circle', color: '#ffbe42', short: 'E' },
    { key: 'sk3',     label: 'Chiêu 3 (Space)',    shape: 'circle', color: '#ff6b8b', short: 'SPACE' },
    { key: 'sk4',     label: 'Chiêu Guild (Q)',    shape: 'circle', color: '#4ade80', short: 'Q' },
    { key: 'targets', label: 'Khóa mục tiêu',      shape: 'arc' },
    { key: 'cancel',  label: 'Nút Hủy chiêu (✕)',  shape: 'circle' },
    { key: 'hp',      label: 'Thanh máu HP',       shape: 'box' },
    { key: 'chat',    label: 'Nút Chat',           shape: 'box' },
  ];

  function loadCustomLayout() {
    try {
      const raw = JSON.parse(localStorage.getItem(LS_CUSTOM_LAYOUT) || '{}');
      if (raw && typeof raw === 'object') return raw;
    } catch (_e) {}
    return {};
  }
  let customLayout = loadCustomLayout();

  function getCustomEntry(layout, key) {
    const e = layout?.[key] || {};
    return {
      dx: clampNum(e.dx, -600, 600, 0),
      dy: clampNum(e.dy, -400, 400, 0),
      s: clampNum(e.s, 0.6, 1.4, 1),
      a: clampNum(e.a, 0.25, 1, 1),
    };
  }

  function applyCustomLayout(layout = customLayout) {
    const targets = [document.documentElement?.style, document.body?.style].filter(Boolean);
    if (!targets.length) return;
    const wheel = parseFloat(document.body?.style.getPropertyValue('--bb-wheel')) || 1;
    const setBoth = (prop, val) => { for (const st of targets) st.setProperty(prop, val); };
    for (const def of CUSTOM_CONTROLS) {
      const e = getCustomEntry(layout, def.key);
      setBoth(`--bb-c-${def.key}-x`, `${Math.round(e.dx)}px`);
      setBoth(`--bb-c-${def.key}-y`, `${Math.round(e.dy)}px`);
      setBoth(`--bb-c-${def.key}-s`, e.s.toFixed(3));
      setBoth(`--bb-c-${def.key}-a`, e.a.toFixed(2));
      if (def.key === 'joy') {
        setBoth('--bb-c-joy-my', `${Math.round(-e.dy)}px`);
        setBoth('--bb-c-joy-idle-a', (0.34 * e.a).toFixed(2));
        setBoth('--bb-c-joy-scale', (hudScale * e.s).toFixed(3));
      } else if (def.key === 'fire') {
        setBoth('--bb-c-fire-lx', `${(e.dx / wheel).toFixed(1)}px`);
        setBoth('--bb-c-fire-ly', `${(e.dy / wheel).toFixed(1)}px`);
      } else if (def.key === 'npcfire') {
        setBoth('--bb-c-npcfire-lx', `${(e.dx / wheel).toFixed(1)}px`);
        setBoth('--bb-c-npcfire-ly', `${(e.dy / wheel).toFixed(1)}px`);
      } else if (def.key === 'targets') {
        setBoth('--bb-c-targets-scale', (wheel * e.s).toFixed(3));
      } else if (def.key === 'sk1' || def.key === 'sk2' || def.key === 'sk3') {
        setBoth(`--bb-c-${def.key}-scale`, (wheel * e.s).toFixed(3));
      } else if (def.key === 'sk4') {
        setBoth('--bb-c-sk4-scale', (0.76 * wheel * e.s).toFixed(3));
      }
    }
  }

  const clampNum = (v, lo, hi, fb) => {
    const n = Number(v);
    return Number.isFinite(n) ? Math.max(lo, Math.min(hi, n)) : fb;
  };
  let battleScale = clampNum(localStorage.getItem(LS_BATTLE_SCALE), 0.65, 1.25, 1.0);
  let hudScale = clampNum(localStorage.getItem(LS_HUD_SCALE) ?? 1, 0.70, 1.30, 1.0);
  let gfxResScale = clampNum(localStorage.getItem(LS_GFX_RES), 0, 2, 0);

  const LS_AUTO = 'bb_mob_auto_resolution_v1';
  let autoResolution = localStorage.getItem(LS_AUTO) === '1' ||
    (!localStorage.getItem(LS_AUTO) && !localStorage.getItem('bb-graphics-quality-locked'));
  let sampleStart = 0, sampleFrames = 0, lastSample = 0, stableWindows = 0;

  function updateResolution(now) {
    if (!sampleStart || now - lastSample > 500) {
      sampleStart = lastSample = now;
      sampleFrames = stableWindows = 0;
      return;
    }
    lastSample = now;
    sampleFrames++;
    const elapsed = now - sampleStart;
    if (elapsed < 1250) return;
    const frameMs = elapsed / sampleFrames;
    sampleStart = now;
    sampleFrames = 0;
    // Recover slowly to avoid repeated canvas reallocations near the threshold.
    stableWindows = frameMs < 17.25 ? stableWindows + 1 : 0;
    const step = frameMs > 18.8 ? -0.1 : stableWindows >= 3 ? 0.06 : 0;
    // Avoid reallocating the canvas during a gesture or a sustained volley.
    if (!step || hasActiveTouchControl()) return;
    stableWindows = 0;
    const next = Number(Math.min(isIOS ? 0.9 : 1, Math.max(0.6, gfxResScale + step)).toFixed(2));
    if (next === gfxResScale) return;
    window.__bbGfxResScale = gfxResScale = next;
    window.dispatchEvent(new CustomEvent('bb-mobile-scale-change', { detail: { battleScale, hudScale, gfxResScale } }));
  }

  let spriteSurfaceMod = null;
  function loadSpriteSurfaceMod() {
    if (spriteSurfaceMod) return Promise.resolve(spriteSurfaceMod);
    return import(resolveGameMod('./sprite_surface.js'))
      .then((m) => { spriteSurfaceMod = m; return m; })
      .catch(() => null);
  }

  function applyMobileScales() {
    window.__bbBattleScale = mobileEnabled ? battleScale : 1.0;
    window.__bbGfxResScale = mobileEnabled ? gfxResScale : 0;
    document.body?.style.setProperty('--bb-user-hud-scale', String(hudScale));
    if (mobileEnabled) {
      // Keep a finger-sized hit area and scale the whole attack arc just once.
      const fit = Math.min(innerWidth / 740, innerHeight / 425);
      const baseWheel = Math.max(0.92, Math.min(1.12, fit * 1.10));
      const cap = Math.max(0.86, Math.min(1.28, innerHeight / 325, innerWidth / 540));
      const wheel = Math.min(cap, Math.max(0.86, baseWheel * hudScale));
      document.body?.style.setProperty('--bb-wheel', wheel.toFixed(3));
    }
    applyCustomLayout();
    try { window.dispatchEvent(new CustomEvent('bb-mobile-scale-change', { detail: { battleScale, hudScale, gfxResScale } })); } catch (_e) {}
  }

  function currentGfxMode() {
    if (autoResolution) return 'auto';
    if (gfxResScale > 0 && gfxResScale < 0.9) return 'ultra';
    try {
      return localStorage.getItem('bb-graphics-quality') === 'low' ? 'low' : 'high';
    } catch (_e) {
      return 'high';
    }
  }

  async function applyMobileGfxMode(mode, { lock = true } = {}) {
    const mod = await loadSpriteSurfaceMod();
    autoResolution = mode === 'auto';
    sampleStart = 0;
    try { localStorage.setItem(LS_AUTO, autoResolution ? '1' : '0'); } catch (_e) {}
    if (autoResolution || mode === 'ultra') {
      gfxResScale = autoResolution ? (isIOS ? 0.76 : 0.82) : 0.72;
      try { localStorage.setItem(LS_GFX_RES, String(gfxResScale)); } catch (_e) {}
      try { mod?.saveGraphicsQualityPreference?.('low', undefined, { lock, syncOptions: true }); } catch (_e) {}
      document.documentElement.dataset.bbLowGfx = '1';
    } else if (mode === 'low') {
      gfxResScale = 1.0;
      try { localStorage.setItem(LS_GFX_RES, '1'); } catch (_e) {}
      try { mod?.saveGraphicsQualityPreference?.('low', undefined, { lock, syncOptions: true }); } catch (_e) {}
      document.documentElement.dataset.bbLowGfx = '1';
    } else {
      gfxResScale = 0;
      try { localStorage.removeItem(LS_GFX_RES); } catch (_e) {}
      try { mod?.saveGraphicsQualityPreference?.('high', undefined, { lock, syncOptions: true }); } catch (_e) {}
      document.documentElement.dataset.bbLowGfx = '0';
    }
    applyMobileScales();
  }

  let toastTimer = null;
  function showMobileToast(msg, ms = 3600) {
    let el = document.getElementById('bb-mob-toast');
    if (!el) {
      el = document.createElement('div');
      el.id = 'bb-mob-toast';
      el.className = 'bb-mob-toast';
      document.body.appendChild(el);
    }
    el.textContent = msg;
    el.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { if (el) el.hidden = true; }, ms);
  }

  const isIOS = /iPhone|iPad|iPod/.test(navigator.userAgent) ||
    (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);
  const inApp = /Zalo|FBAN|FBAV|Instagram|Messenger|; wv\)/i.test(navigator.userAgent);
  // Prompt once per page load, including returning players with an old intro flag.
  let installPrompt, mobileDialog;
  let showIntro = mobileEnabled;
  const isFullscreen = () => document.fullscreenElement || document.webkitFullscreenElement;
  function isStandalonePwa() {
    return navigator.standalone === true || (!isFullscreen() &&
      matchMedia('(display-mode: standalone), (display-mode: fullscreen)').matches);
  }

  window.addEventListener('beforeinstallprompt', (event) => {
    if (!mobileEnabled) return;
    event.preventDefault();
    installPrompt = event;
  });
  window.addEventListener('appinstalled', () => {
    installPrompt = null;
    mobileDialog?.close();
  });

  function installationHelp() {
    if (inApp) return 'Mở menu ⋯ rồi chọn Mở bằng ' + (isIOS ? 'Safari' : 'Chrome') + ' để cài game. Nếu không có mục này, hãy sao chép liên kết sang trình duyệt.';
    if (isIOS) return 'Nhấn Chia sẻ → Thêm vào Màn hình chính → Thêm. Bật “Mở dưới dạng ứng dụng web” nếu có. Nếu thiếu tùy chọn này, hãy mở liên kết trong Safari.';
    if (!window.isSecureContext) return 'Để cài game, hãy mở trang bằng HTTPS. Bạn vẫn có thể chơi trong trình duyệt.';
    return 'Mở menu trình duyệt ⋮ → Cài đặt ứng dụng hoặc Thêm vào màn hình chính. Nếu không có tùy chọn này, hãy thử mở game bằng Chrome.';
  }

  function openMobileOptions() {
    if (!mobileDialog) {
      const dialog = document.createElement('dialog');
      dialog.className = 'bb-play-options';
      dialog.setAttribute('aria-labelledby', 'bb-play-title');
      dialog.innerHTML = `
        <button type="button" class="bb-play-x" aria-label="Đóng">×</button>
        <h2 id="bb-play-title">Chơi trên điện thoại</h2>
        <p role="status"></p>
        <button type="button" data-play="full">⛶ &nbsp; Chơi toàn màn hình</button>
        <button type="button" data-play="install">Thêm vào màn hình chính</button>
        <button type="button" data-play="skip">Tiếp tục trên trình duyệt</button>`;
      document.body.appendChild(dialog);
      mobileDialog = dialog;
      dialog.querySelector('.bb-play-x').onclick = dialog.querySelector('[data-play=skip]').onclick = () => dialog.close();
      dialog.querySelector('[data-play=full]').onclick = async () => {
        const root = document.documentElement;
        const request = root.requestFullscreen || root.webkitRequestFullscreen;
        try {
          if (isFullscreen()) {
            await (document.exitFullscreen || document.webkitExitFullscreen).call(document);
          } else {
            if (!request || (document.fullscreenEnabled ?? document.webkitFullscreenEnabled) === false) throw Error();
            await request.call(root, { navigationUI: 'hide' });
            tryLockLandscape();
          }
          dialog.close();
        } catch {
          dialog.querySelector('p').textContent = 'Không thể bật toàn màn hình trong tab này. ' + installationHelp();
        }
      };
      dialog.querySelector('[data-play=install]').onclick = async () => {
        const prompt = installPrompt;
        installPrompt = null;
        if (prompt) {
          try {
            await prompt.prompt();
            if ((await prompt.userChoice).outcome === 'accepted') return dialog.close();
          } catch {}
        }
        dialog.querySelector('p').textContent = installationHelp();
      };
    }
    if (mobileDialog.open) return;
    if (typeof mobileDialog.showModal !== 'function') {
      showIntro = false;
      showMobileToast(installationHelp(), 8000);
      return;
    }
    const standalone = isStandalonePwa();
    mobileDialog.querySelector('[data-play=install]').hidden = standalone;
    mobileDialog.querySelector('[data-play=skip]').textContent = standalone ? 'Tiếp tục chơi' : 'Tiếp tục trên trình duyệt';
    mobileDialog.querySelector('[data-play=full]').textContent = isFullscreen() ? 'Thoát toàn màn hình' : '⛶  Chơi toàn màn hình';
    mobileDialog.querySelector('p').textContent = inApp ? installationHelp() :
      standalone ? 'Bạn đang mở game từ màn hình chính.' : 'Nhấn Chơi toàn màn hình để bật chế độ ngang. Nếu máy không tự xoay, hãy bật tự động xoay và đặt điện thoại nằm ngang.';
    mobileDialog.showModal();
    showIntro = false;

  }

  let wakeLock, requestingWake = false, keepAwake = false;
  async function updateWakeLock() {
    if (!navigator.wakeLock || requestingWake) return;
    if (!keepAwake || document.hidden) {
      const lock = wakeLock;
      wakeLock = null;
      if (lock) await lock.release().catch(() => {});
      return;
    }
    if (wakeLock) return;
    requestingWake = true;
    try {
      const lock = await navigator.wakeLock.request('screen');
      wakeLock = lock;
      lock.addEventListener('release', () => { if (wakeLock === lock) wakeLock = null; });
    } catch {} finally {
      requestingWake = false;
      if (wakeLock && (!keepAwake || document.hidden)) updateWakeLock();
    }
  }

  function installMobileBrowserControls() {
    if (isStandalonePwa()) { showIntro = false; tryLockLandscape(); }
    document.addEventListener('visibilitychange', updateWakeLock);
    document.addEventListener('fullscreenchange', () => {
      if (isFullscreen()) tryLockLandscape();
    });
    document.addEventListener('click', (event) => {
      if (!event.target.closest('#bb-sky-fs, .m85-gfx-fs-btn, [data-testid="m81-settings-fullscreen-title"], [data-bb-display]')) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      openMobileOptions();
    }, true);
    const updateKeyboard = () => {
      const el = document.activeElement;
      const login = document.querySelector('.fvn-login-root');
      if (!login) return;
      const keyboard = el?.matches('input,textarea') && login.contains(el) &&
        window.visualViewport?.height < innerHeight * 0.8;
      login.classList.toggle('bb-keyboard', !!keyboard);
      if (keyboard) {
        login.style.setProperty('--bb-visible-height', window.visualViewport.height + 'px');
        el.scrollIntoView({ block: 'center', inline: 'nearest' });
      }
    };
    window.visualViewport?.addEventListener('resize', updateKeyboard);
    document.addEventListener('focusout', () => requestAnimationFrame(updateKeyboard));
    window.addEventListener('pageshow', updateWakeLock);
    window.addEventListener('pagehide', () => { keepAwake = false; updateWakeLock(); });
    const refreshMenus = () => {
      nextMenuScan = 0;
      if (hudRoot?.hidden) syncMobileMenus(performance.now());
    };
    window.addEventListener('resize', () => requestAnimationFrame(refreshMenus));
    const shell = document.querySelector('.m8-shell');
    if (shell) new MutationObserver(refreshMenus).observe(shell, { attributes: true, attributeFilter: ['data-screen', 'hidden'] });
  }

  const closeSelector = [
    'button[aria-label^="Đóng" i]', 'button[title^="Đóng" i]', 'button[data-testid$="-close"]',
    'button[class$="-close"]', 'button.m81-native-panel-close', 'button.pve-close',
    'button[aria-label="Close" i]', 'button[title="Close" i]'
  ].join(',');
  let nextMenuScan = 0;
  const mobileInsets = document.createElement('div');
  mobileInsets.className = 'bb-inset-probe';
  let viewportKey = '', safeLeft = 0, safeRight = 0, safeTop = 0, safeBottom = 0;
  function syncMobileMenus(now) {
    if (now < nextMenuScan) return;
    nextMenuScan = now + 180;
    const viewport = innerWidth + '/' + innerHeight + '/' + !!isFullscreen();
    if (viewportKey !== viewport) {
      viewportKey = viewport;
      if (!mobileInsets.isConnected) document.body.appendChild(mobileInsets);
      const style = getComputedStyle(mobileInsets);
      safeLeft = parseFloat(style.paddingLeft) || 0;
      safeRight = parseFloat(style.paddingRight) || 0;
      safeTop = parseFloat(style.paddingTop) || 0;
      safeBottom = parseFloat(style.paddingBottom) || 0;
    }
    const shell = document.querySelector('.m8-shell:not([hidden])');
    const screenName = shell?.dataset.screen;
    if (showIntro && (screenName === 'login' || screenName === 'lobby')) {
      if (isFullscreen() || isStandalonePwa()) showIntro = false;
      else openMobileOptions();
    }
    if (screenName === 'selecting' || screenName === 'loading' || screenName === 'boot') return;
    if (screenName === 'login') {
      const login = shell.querySelector('.fvn-login-root');
      if (login && !login.querySelector('[data-bb-display]')) {
        const button = document.createElement('button');
        button.type = 'button';
        button.dataset.bbDisplay = '';
        button.textContent = '⛶';
        button.setAttribute('aria-label', 'Tùy chọn màn hình');
        login.appendChild(button);
      }
    }
    const stage = shell?.querySelector('.m8-stage');
    const stageScale = stage?.offsetWidth ? stage.getBoundingClientRect().width / stage.offsetWidth : 1;
    if (stageScale > 0 && screenName === 'lobby') {
      const collapse = document.querySelector('.bb-yt-host:not(.is-collapsed) [data-testid=bb-yt-collapse]');
      if (collapse && localStorage.getItem('bb43.yt.music.collapsed.v1') == null) collapse.click();
      const key = [viewport, stageScale].join('/');
      if (stage && stage.dataset.bbInsetFit !== key) {
        stage.dataset.bbInsetFit = key;
        stage.style.setProperty('--bb-bottom-inset', safeBottom / stageScale + 'px');
        stage.style.setProperty('--bb-left-inset', safeLeft / stageScale + 'px');
        stage.style.setProperty('--bb-right-inset', safeRight / stageScale + 'px');
        stage.style.setProperty('--bb-side-size', Math.max(1, Math.min(2.4, 42 / (stageScale * 52), (innerHeight / stageScale - 380) / 228)).toFixed(3));
      }
    }
    // Transform the original button, preserving its own handler, disabled state and stacking.
    for (const btn of document.querySelectorAll(closeSelector)) {
      if (btn.closest('.bb-play-options, .bb-mob-hud, .bb-pt-root, [hidden]') || !btn.offsetWidth) continue;
      const key = [viewport, stageScale, btn.offsetWidth, btn.offsetHeight, screenName].join('/');
      if (btn.dataset.bbCloseFit === key) continue;
      btn.classList.remove('bb-touch-close');
      const r = btn.getBoundingClientRect();
      const size = Math.min(r.width, r.height);
      if (!size || r.width > 2 * r.height || size >= 44) continue;
      const factor = Math.min(6, 44 / size);
      const parentScale = r.width / btn.offsetWidth;
      const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
      const shift = (value, start, end) => (Math.max(start + 24, Math.min(end - 24, value)) - value) / parentScale;
      btn.style.setProperty('--bb-close-scale', factor);
      btn.style.setProperty('--bb-close-x', shift(cx, safeLeft, innerWidth - safeRight) + 'px');
      btn.style.setProperty('--bb-close-y', shift(cy, safeTop, innerHeight - safeBottom) + 'px');
      btn.classList.add('bb-touch-close');
      btn.dataset.bbCloseFit = key;
    }
  }

  function tryLockLandscape() {
    if (!mobileEnabled) return;
    try {
      const p = screen.orientation?.lock?.('landscape');
      if (p && typeof p.catch === 'function') p.catch(() => {});
    } catch (_e) {}
  }

  function installMobileAntiZoom() {
    if (!mobileEnabled) return;
    document.documentElement.classList.add('bb-is-mobile');
    // Lock viewport meta against browser pinch/double-tap zoom
    let vp = document.querySelector('meta[name="viewport"]');
    if (!vp) {
      vp = document.createElement('meta');
      vp.name = 'viewport';
      document.head.appendChild(vp);
    }
    vp.content = 'width=device-width, initial-scale=1.0, minimum-scale=1.0, maximum-scale=1.0, user-scalable=no, viewport-fit=cover';

    // Ensure PWA manifest & Home-Screen meta tags exist
    if (!document.querySelector('link[rel="manifest"]')) {
      const l = document.createElement('link');
      l.rel = 'manifest';
      l.href = '/login_override/manifest.json';
      document.head.appendChild(l);
    }

    for (const name of ['mobile-web-app-capable', 'apple-mobile-web-app-capable']) {
      if (document.querySelector('meta[name="' + name + '"]')) continue;
      const meta = document.createElement('meta');
      meta.name = name;
      meta.content = 'yes';
      document.head.appendChild(meta);
    }
    let icon = document.querySelector('link[rel="apple-touch-icon"]');
    if (!icon) {
      icon = document.createElement('link');
      icon.rel = 'apple-touch-icon';
      document.head.appendChild(icon);
    }
    icon.href = '/login_override/icons/favicon-192.png';
    installMobileBrowserControls();

    // Block iOS Safari gesture pinch-zoom
    for (const ev of ['gesturestart', 'gesturechange', 'gestureend']) {
      document.addEventListener(ev, (e) => e.preventDefault(), { passive: false });
    }
    // Block accidental 2-finger pinch zoom outside active HUD controls
    document.addEventListener('touchmove', (e) => {
      if (e.touches && e.touches.length >= 2) {
        const t0 = e.touches[0]?.target;
        const t1 = e.touches[1]?.target;
        const inHud = (n) => !!n?.closest?.('.bb-mob-hud, .m7-bottom');
        if (!inHud(t0) && !inHud(t1)) e.preventDefault();
      }
    }, { passive: false });
    // Block double-tap zoom on non-interactive page areas (never interfere with multi-touch HUD/buttons)
    let lastTouchEndAt = 0;
    document.addEventListener('touchend', (e) => {
      const target = e.target;
      const tag = target?.tagName;
      if (
        tag === 'INPUT' ||
        tag === 'TEXTAREA' ||
        tag === 'SELECT' ||
        tag === 'BUTTON' ||
        target?.closest?.('.bb-mob-hud, .m7-bottom, #battle-stage, button, a')
      ) {
        return;
      }
      const now = Date.now();
      if (now - lastTouchEndAt <= 280) {
        e.preventDefault();
      }
      lastTouchEndAt = now;
    }, { passive: false });
  }

  let mobileTabActive = false;

  function buildMobileSettingsBox() {
    const box = document.createElement('div');
    box.className = 'bb-mob-settings-box';
    const mode = currentGfxMode();
    const bPct = Math.round(battleScale * 100);
    const hPct = Math.round(hudScale * 100);

    box.innerHTML = `
      <div class="bb-mob-settings-head">
        <div class="bb-mob-head-title">
          <strong>📱 CÀI ĐẶT MOBILE</strong>
          <small>Tối ưu FPS · Thu phóng · Tùy chỉnh nút cảm ứng</small>
        </div>
        <button type="button" data-bb-display class="bb-mob-3d-btn bb-mob-head-fs">⛶ Màn hình</button>
      </div>
      <div class="bb-mob-settings-grid">
        <div>
          <div class="bb-mob-sec-label">Chế độ đồ họa &amp; FPS</div>
          <div class="bb-mob-gfx-row">
            <button type="button" class="bb-mob-pill-btn ${mode === 'auto' ? 'is-active' : ''}" data-mgfx="auto">⚡ Tự động<br>60 FPS</button>
            <button type="button" class="bb-mob-pill-btn ${mode === 'ultra' ? 'is-active' : ''}" data-mgfx="ultra">🚀 Siêu mượt<br>(0.72x)</button>
            <button type="button" class="bb-mob-pill-btn ${mode === 'low' ? 'is-active' : ''}" data-mgfx="low">🔋 Tiết kiệm<br>(1x)</button>
            <button type="button" class="bb-mob-pill-btn ${mode === 'high' ? 'is-active' : ''}" data-mgfx="high">✨ Đồ họa<br>Cao</button>
          </div>
        </div>
        <div class="bb-mob-sliders-card">
          <div class="bb-mob-slider-row">
            <label for="bb-mob-bscale">🔍 Tầm nhìn trận đấu</label>
            <input id="bb-mob-bscale" type="range" min="65" max="125" step="5" value="${bPct}">
            <output id="bb-mob-bscale-val">${bPct}%</output>
          </div>
          <div class="bb-mob-slider-row">
            <label for="bb-mob-hscale">🎮 Kích thước cụm nút</label>
            <input id="bb-mob-hscale" type="range" min="70" max="130" step="5" value="${hPct}">
            <output id="bb-mob-hscale-val">${hPct}%</output>
          </div>
        </div>
        <div class="bb-mob-actions-row">
          <button type="button" id="bb-mob-open-editor">🎛️ TÙY CHỈNH VỊ TRÍ NÚT</button>
          <button type="button" class="is-ghost" id="bb-mob-set-reset">↺ ĐẶT LẠI MẶC ĐỊNH</button>
        </div>
      </div>
    `;

    box.querySelectorAll('[data-mgfx]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const m = btn.dataset.mgfx;
        await applyMobileGfxMode(m, { lock: true });
        box.querySelectorAll('[data-mgfx]').forEach((b) => b.classList.toggle('is-active', b === btn));
        showMobileToast(
          m === 'auto' ? 'Tự điều chỉnh độ phân giải để hướng tới 60 FPS.'
            : m === 'ultra' ? 'Đã bật đồ họa Siêu mượt (0.72x)!'
            : m === 'low'
              ? 'Đã bật đồ họa Tiết kiệm (DPR 1x, tối ưu FPS)!'
              : 'Đã bật đồ họa Cao (mặc định)!',
          2400
        );
      });
    });

    const bSlider = box.querySelector('#bb-mob-bscale');
    const bOut = box.querySelector('#bb-mob-bscale-val');
    bSlider.addEventListener('input', () => {
      const pct = Number(bSlider.value);
      bOut.textContent = `${pct}%`;
      battleScale = clampNum(pct / 100, 0.65, 1.25, 1.0);
      try { localStorage.setItem(LS_BATTLE_SCALE, String(battleScale)); } catch (_e) {}
      applyMobileScales();
    });

    const hSlider = box.querySelector('#bb-mob-hscale');
    const hOut = box.querySelector('#bb-mob-hscale-val');
    hSlider.addEventListener('input', () => {
      const pct = Number(hSlider.value);
      hOut.textContent = `${pct}%`;
      hudScale = clampNum(pct / 100, 0.70, 1.30, 1.0);
      try { localStorage.setItem(LS_HUD_SCALE, String(hudScale)); } catch (_e) {}
      applyMobileScales();
    });

    box.querySelector('#bb-mob-open-editor').addEventListener('click', () => {
      openCustomLayoutEditor();
    });

    box.querySelector('#bb-mob-set-reset').addEventListener('click', () => {
      battleScale = 1.0;
      hudScale = 1.0;
      customLayout = {};
      try {
        localStorage.removeItem(LS_BATTLE_SCALE);
        localStorage.removeItem(LS_HUD_SCALE);
        localStorage.removeItem(LS_CUSTOM_LAYOUT);
      } catch (_e) {}
      bSlider.value = '100';
      bOut.textContent = '100%';
      hSlider.value = '100';
      hOut.textContent = '100%';
      applyMobileScales();
      applyCustomLayout(customLayout);
      if (hudRoot) {
        delete hudRoot.dataset.layout;
        syncLayout();
      }
      showMobileToast('✓ Đã đặt lại toàn bộ Scale & Vị trí nút về mặc định!', 2200);
    });
    return box;
  }

  function injectMobileSettingsPanel() {
    if (!mobileEnabled) return;
    const settingsRoot = document.querySelector('.m81-settings');
    if (!settingsRoot) {
      mobileTabActive = false;
      return;
    }
    const tabsNav = settingsRoot.querySelector('.m81-settings-tabs');
    const bodyEl = settingsRoot.querySelector('.m81-settings-body');
    if (!tabsNav || !bodyEl) return;

    let mobTab = tabsNav.querySelector('.bb-mob-settings-tab');
    if (!mobTab) {
      mobTab = document.createElement('button');
      mobTab.type = 'button';
      mobTab.className = 'bb-mob-settings-tab';
      mobTab.dataset.testid = 'm81-settings-tab-mobile';
      mobTab.setAttribute('aria-pressed', String(mobileTabActive));
      mobTab.innerHTML = '<span>📱</span><span>Mobile</span>';
      mobTab.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        mobileTabActive = true;
        activateMobileSettingsTab(tabsNav, bodyEl, mobTab);
      });
      // Clicking any native tab exits our Mobile tab cleanly
      for (const nativeTab of tabsNav.querySelectorAll('button:not(.bb-mob-settings-tab)')) {
        if (nativeTab.dataset.bbMobHooked) continue;
        nativeTab.dataset.bbMobHooked = '1';
        nativeTab.addEventListener('click', () => { mobileTabActive = false; }, true);
      }
      tabsNav.appendChild(mobTab);
    }

    if (mobileTabActive && !bodyEl.querySelector('.bb-mob-settings-box')) {
      activateMobileSettingsTab(tabsNav, bodyEl, mobTab);
    }
  }

  function activateMobileSettingsTab(tabsNav, bodyEl, mobTab) {
    for (const btn of tabsNav.querySelectorAll('button')) {
      btn.setAttribute('aria-pressed', String(btn === mobTab));
    }
    bodyEl.classList.add('bb-mob-tab-active');
    for (const child of bodyEl.children) {
      if (!child.classList.contains('bb-mob-settings-box')) child.hidden = true;
    }
    if (!bodyEl.querySelector('.bb-mob-settings-box')) {
      bodyEl.appendChild(buildMobileSettingsBox());
    }
  }

  function openCustomLayoutEditor() {
    if (document.querySelector('.bb-hud-editor')) return;
    const draft = {};
    for (const def of CUSTOM_CONTROLS) draft[def.key] = getCustomEntry(customLayout, def.key);

    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const wheel = parseFloat(getComputedStyle(document.body).getPropertyValue('--bb-wheel')) || 1;
    const sLeft = Math.max(8, safeLeft || 0);
    const sRight = Math.max(0, safeRight || 0);
    const sBottom = Math.max(8, safeBottom || 0);

    // Base resting geometries (centerX, centerY, w, h) matching mobile_hud.css defaults
    const joySize = Math.max(74, Math.min(108, vh * 0.21)) * hudScale;
    const fireSize = 74 * wheel;
    const skSize = 52 * wheel;
    const baseGeom = {
      joy:     { cx: sLeft + 12 + joySize / 2, cy: vh - (safeBottom + Math.min(vh * 0.12, 56)) - joySize / 2, w: joySize, h: joySize },
      fire:    { cx: vw - (sRight + 12 + (8 + 37) * wheel), cy: vh - (sBottom + (8 + 37) * wheel), w: fireSize, h: fireSize },
      npcfire: { cx: vw - (sRight + 12 + (8 + 21) * wheel), cy: vh - (sBottom + (90 + 21) * wheel), w: 42 * wheel, h: 42 * wheel },
      sk1:     { cx: vw - (sRight + 12 + 136 * wheel), cy: vh - (sBottom + 50 * wheel), w: skSize, h: skSize },
      sk2:     { cx: vw - (sRight + 12 + 122 * wheel), cy: vh - (sBottom + 114 * wheel), w: skSize, h: skSize },
      sk3:     { cx: vw - (sRight + 12 + 66 * wheel), cy: vh - (sBottom + 152 * wheel), w: skSize, h: skSize },
      sk4:     { cx: vw * 0.5 - 24 + Math.max(64, Math.min(86, vw * 0.085)) + 6 + 20 * wheel, cy: vh - (Math.max(5, safeBottom) + 20 * wheel), w: skSize * 0.76, h: skSize * 0.76 },
      targets: { cx: vw - (sRight + 12) - 115 * wheel, cy: vh - sBottom - 110 * wheel, w: 230, h: 220, isArc: true },
      cancel:  { cx: vw - (sRight + 188 * wheel + 22), cy: vh - (sBottom + 194 * wheel + 22), w: 44, h: 44 },
      hp:      { cx: vw * 0.5 - 24, cy: vh - (Math.max(5, safeBottom) + 6 + 14), w: Math.max(128, Math.min(172, vw * 0.17)), h: 26 },
      chat:    { cx: sLeft + 24, cy: vh - (Math.max(4, safeBottom) + 18), w: 42, h: 36 },
    };

    const editor = document.createElement('div');
    editor.className = 'bb-hud-editor';
    editor.innerHTML = `
      <div class="bb-hud-ed-bar">
        <span class="bb-hud-ed-name" id="bb-ed-name">Nút Bắn thường</span>
        <label class="bb-hud-ed-ctl">Cỡ
          <input id="bb-ed-scale" type="range" min="60" max="140" step="5" value="100">
          <output id="bb-ed-scale-v">100%</output>
        </label>
        <label class="bb-hud-ed-ctl">Mờ
          <input id="bb-ed-alpha" type="range" min="25" max="100" step="5" value="100">
          <output id="bb-ed-alpha-v">100%</output>
        </label>
        <div class="bb-hud-ed-btns">
          <button type="button" class="bb-hud-ed-btn is-reset" id="bb-ed-reset">↺ Mặc định</button>
          <button type="button" class="bb-hud-ed-btn" id="bb-ed-cancel">Hủy</button>
          <button type="button" class="bb-hud-ed-btn is-save" id="bb-ed-save">✓ Lưu</button>
        </div>
      </div>
      <div class="bb-hud-ed-hint">Chạm vào nút để chọn · Kéo thả tự do đến vị trí mong muốn</div>
    `;

    const nameEl = editor.querySelector('#bb-ed-name');
    const scaleIn = editor.querySelector('#bb-ed-scale');
    const scaleOut = editor.querySelector('#bb-ed-scale-v');
    const alphaIn = editor.querySelector('#bb-ed-alpha');
    const alphaOut = editor.querySelector('#bb-ed-alpha-v');
    const nodes = new Map();
    let selectedKey = 'fire';

    function renderItem(key) {
      const node = nodes.get(key);
      const g = baseGeom[key];
      const e = draft[key];
      if (!node || !g || !e) return;
      if (g.isArc) {
        node.style.width = `${g.w}px`;
        node.style.height = `${g.h}px`;
        node.style.right = `${Math.round(sRight + 12)}px`;
        node.style.bottom = `${Math.round(sBottom)}px`;
        node.style.left = 'auto';
        node.style.top = 'auto';
        node.style.transformOrigin = 'right bottom';
        node.style.translate = `${Math.round(e.dx)}px ${Math.round(e.dy)}px`;
        node.style.transform = `scale(${(wheel * e.s).toFixed(3)})`;
        node.style.opacity = String(e.a);
        applyCustomLayout(draft);
        return;
      }
      const w = g.w * e.s;
      const h = g.h * e.s;
      node.style.width = `${Math.round(w)}px`;
      node.style.height = `${Math.round(h)}px`;
      node.style.left = `${Math.round(g.cx + e.dx - w / 2)}px`;
      node.style.top = `${Math.round(g.cy + e.dy - h / 2)}px`;
      node.style.opacity = String(e.a);
      applyCustomLayout(draft);
    }

    function selectItem(key) {
      selectedKey = key;
      const def = CUSTOM_CONTROLS.find((d) => d.key === key);
      const e = draft[key];
      nameEl.textContent = def?.label || key;
      const sp = Math.round(e.s * 100);
      const ap = Math.round(e.a * 100);
      scaleIn.value = String(sp);
      scaleOut.textContent = `${sp}%`;
      alphaIn.value = String(ap);
      alphaOut.textContent = `${ap}%`;
      for (const [k, n] of nodes) n.classList.toggle('is-selected', k === key);
    }

    for (const def of CUSTOM_CONTROLS) {
      const item = document.createElement('div');
      item.className = `bb-hud-ed-item${def.shape === 'box' ? ' is-box' : def.shape === 'arc' ? ' is-arc' : ''}`;
      if (def.key === 'joy') {
        item.innerHTML = `<img src="${U}joy_base.webp?v=1" alt=""><img src="${U}joy_knob.webp?v=1" style="position:absolute;width:44%;height:44%;" alt=""><span class="bb-hud-ed-tag">Joystick</span>`;
      } else if (def.key === 'fire') {
        item.innerHTML = `<img src="/login_override/mobile_hud/ui/btn_attack.webp?v=1" alt=""><span class="bb-hud-ed-tag">Bắn</span>`;
      } else if (def.key === 'npcfire') {
        item.innerHTML = `<div class="bb-hud-ed-skill" style="background:radial-gradient(circle,#523015,#130b04);border:2px solid #f59e0b;color:#fde68a;font-size:11px;">NPC</div><span class="bb-hud-ed-tag">Bắn NPC/Trụ</span>`;
      } else if (def.short) {
        item.innerHTML = `<div class="bb-hud-ed-skill" style="background:radial-gradient(circle,#244b7a,#0a1932);border:2.5px solid ${def.color};">${def.short}</div><span class="bb-hud-ed-tag">${def.label}</span>`;
      } else if (def.key === 'targets') {
        const slots = [[196, 54], [184, 98], [156, 142], [116, 176], [68, 196]];
        item.innerHTML = `
          <svg class="bb-hud-ed-arc-svg" viewBox="0 0 230 220">
            <path d="M 34 166 Q 52 72 162 24" fill="none" stroke="rgba(125,211,252,0.55)" stroke-width="2" stroke-dasharray="5 5"/>
          </svg>
          ${slots.map(([r, b], i) => `<span class="bb-hud-ed-arc-dot" style="right:${r}px;bottom:${b}px;">Đ${i + 1}</span>`).join('')}
          <span class="bb-hud-ed-tag">Khóa địch</span>
        `;
      } else if (def.key === 'cancel') {
        item.innerHTML = `<div class="bb-hud-ed-skill" style="background:radial-gradient(circle,#7c1d2c,#2b0d14);border:2px solid #ff7684;font-size:18px;">✕</div><span class="bb-hud-ed-tag">Hủy chiêu</span>`;
      } else if (def.key === 'hp') {
        item.innerHTML = `<img src="${U}hp_bar.webp?v=1" alt=""><span class="bb-hud-ed-tag">Thanh HP</span>`;
      } else if (def.key === 'chat') {
        item.innerHTML = `<img src="${U}btn_chat.webp?v=1" alt=""><span class="bb-hud-ed-tag">Chat</span>`;
      }

      let dragPtr = null, startX = 0, startY = 0, origDx = 0, origDy = 0;
      item.addEventListener('pointerdown', (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        selectItem(def.key);
        dragPtr = ev.pointerId;
        startX = ev.clientX;
        startY = ev.clientY;
        origDx = draft[def.key].dx;
        origDy = draft[def.key].dy;
        try { (ev.target?.setPointerCapture ? ev.target : item).setPointerCapture(ev.pointerId); } catch (_e) {}
      });
      item.addEventListener('pointermove', (ev) => {
        if (ev.pointerId !== dragPtr) return;
        ev.stopPropagation();
        const g = baseGeom[def.key];
        const e = draft[def.key];
        if (g.isArc) {
          e.dx = Math.round(clampNum(origDx + (ev.clientX - startX), -(vw - 240), 120, 0));
          e.dy = Math.round(clampNum(origDy + (ev.clientY - startY), -(vh - 260), 120, 0));
          renderItem(def.key);
          return;
        }
        const padX = Math.max(16, (g.w * e.s) / 2);
        const padY = Math.max(16, (g.h * e.s) / 2);
        const nextCx = clampNum(g.cx + origDx + (ev.clientX - startX), padX, vw - padX, g.cx);
        const nextCy = clampNum(g.cy + origDy + (ev.clientY - startY), 72 + padY, vh - padY, g.cy);
        e.dx = Math.round(nextCx - g.cx);
        e.dy = Math.round(nextCy - g.cy);
        renderItem(def.key);
      });
      const endDrag = (ev) => {
        if (ev.pointerId !== dragPtr) return;
        dragPtr = null;
      };
      item.addEventListener('pointerup', endDrag);
      item.addEventListener('pointercancel', endDrag);

      editor.appendChild(item);
      nodes.set(def.key, item);
      renderItem(def.key);
    }

    scaleIn.addEventListener('input', () => {
      const pct = Number(scaleIn.value);
      scaleOut.textContent = `${pct}%`;
      draft[selectedKey].s = clampNum(pct / 100, 0.6, 1.4, 1);
      renderItem(selectedKey);
    });
    alphaIn.addEventListener('input', () => {
      const pct = Number(alphaIn.value);
      alphaOut.textContent = `${pct}%`;
      draft[selectedKey].a = clampNum(pct / 100, 0.25, 1, 1);
      renderItem(selectedKey);
    });
    editor.querySelector('#bb-ed-reset').addEventListener('click', () => {
      for (const def of CUSTOM_CONTROLS) {
        draft[def.key] = { dx: 0, dy: 0, s: 1, a: 1 };
        renderItem(def.key);
      }
      selectItem(selectedKey);
      showMobileToast('Đã đặt lại tất cả nút về vị trí mặc định (nhấn Lưu để áp dụng)!', 2000);
    });
    editor.querySelector('#bb-ed-cancel').addEventListener('click', () => {
      applyCustomLayout(customLayout);
      editor.remove();
    });
    editor.querySelector('#bb-ed-save').addEventListener('click', () => {
      customLayout = {};
      for (const def of CUSTOM_CONTROLS) customLayout[def.key] = { ...draft[def.key] };
      try { localStorage.setItem(LS_CUSTOM_LAYOUT, JSON.stringify(customLayout)); } catch (_e) {}
      applyCustomLayout(customLayout);
      if (hudRoot) {
        delete hudRoot.dataset.layout;
        syncLayout();
      }
      invalidateBattleRect();
      editor.remove();
      showMobileToast('✓ Đã lưu và áp dụng bố cục nút Mobile ngay lập tức!', 2200);
    });

    selectItem('fire');
    document.body.appendChild(editor);
  }
  window.bbOpenMobileHudEditor = openCustomLayoutEditor;

  window.addEventListener('resize', () => {
    if (qsMobile !== '1' && qsMobile !== '0') {
      mobileEnabled = isTouchDevice();
    }
    applyMobileScales();
  });

  function resolveGameMod(spec) {
    try {
      const mapEl = document.getElementById('m813-runtime-importmap');
      const imports = mapEl ? (JSON.parse(mapEl.textContent || '{}').imports || {}) : {};
      return new URL(imports[spec] || spec, location.origin + '/html5/').href;
    } catch (_e) {
      return new URL(spec, location.origin + '/html5/').href;
    }
  }

  let liveInput = null;
  function invalidateBattleRect() {
    if (lastBattleView) lastBattleView.mobileCanvasRect = null;
  }
  window.addEventListener('scroll', invalidateBattleRect, {passive: true});
  window.visualViewport?.addEventListener('resize', invalidateBattleRect);
  window.visualViewport?.addEventListener('scroll', invalidateBattleRect);
  let lastAngle = 0;
  let visualPosFn = null;
  let canCastOnSelfFn = null;

  // Track active mobile pointers so BattleInput never drops active state on multi-touch HUD taps
  let joyPtr = null;
  let firePtr = null;
  let npcFirePtr = null;
  let select = { ENEMY: 2, TEAMMATE: 1 };
  let firingHeld = false;
  let npcFiringHeld = false;
  let npcFireTarget = null;
  const fireDrag = {
    active: false, dx: 1, dy: 0, mag: 0,
    startX: 0, startY: 0, btnCx: 0, btnCy: 0, btnR: 46,
    smoothDx: 1, smoothDy: 0, smoothMag: 0,
    snapTargetId: null, startedAt: 0,
  };
  let lockedTargetId = null;
  let lastFirePollAt = 0;
  let joyDirection = 8;
  let resetJoystick = () => {};

  const skillAim = {
    active: false,
    btn: null,
    slot: 1,
    pointerId: null,
    dx: 1,
    dy: 0,
    mag: 0,
    smoothDx: 1,
    smoothDy: 0,
    smoothMag: 0,
    startX: 0,
    startY: 0,
    btnCx: 0,
    btnCy: 0,
    startedAt: 0,
    cancelRect: null,
    range: 280,
    skill: null,
    mode: 'point',
    selfOnly: false,
    color: '#38e8ff',
    cancelled: false,
  };

  function hasActiveTouchControl() {
    return joyPtr !== null || firePtr !== null || firingHeld || npcFirePtr !== null || npcFiringHeld || skillAim.active;
  }

  function entPos(ent, now) {
    if (!ent) return null;
    if (visualPosFn) {
      try {
        const p = visualPosFn(ent, now);
        if (p && Number.isFinite(p.x) && Number.isFinite(p.y)) return p;
      } catch (_e) {}
    }
    const x = ent.x ?? ent.pos?.x;
    const y = ent.y ?? ent.pos?.y;
    return Number.isFinite(x) && Number.isFinite(y) ? { x, y } : null;
  }

  let mapFrame, mapRect;
  let lastBattleView = null;

  // Bind to the running scene. A second import with a different cache key
  // creates a different class, so prototype hooks can silently miss all input.
  if (mobileEnabled) window.__bbAttachMobileHud = (view, visualPosition, canCastOnSelf, limits) => {
    if (liveInput === view.input && lastBattleView === view) return;
    lastBattleView = view;
    const input = liveInput = view.input;
    visualPosFn = visualPosition;
    canCastOnSelfFn = canCastOnSelf;
    select = limits;
    input.mobileAimProvider = (cur, now) => computeMobileLiveAim(input, cur, now);
    const {tick, direction, releaseAll} = input;
    input.releaseAll = function (reason = 'released') {
      // On mobile HUD, tapping outside canvas (skill buttons, target lock, HP bar) or receiving
      // an iOS edge pointercancel must NEVER deactivate battle controls or trigger #battle-paused!
      if (
        this === liveInput &&
        (reason === 'focus' || reason === 'pointer') &&
        !hudRoot?.hidden &&
        document.hasFocus() &&
        !document.hidden &&
        !document.activeElement?.matches('input,textarea,[contenteditable=true]')
      ) {
        return;
      }
      return releaseAll.call(this, reason);
    };

    input.tick = function (...args) {
      const now = args[0] ?? performance.now();
      if (
        !this.active &&
        (this.lastReason === null ||
          this.lastReason === 'focus' ||
          this.lastReason === 'pointer' ||
          this.lastReason === 'session' ||
          this.lastReason === 'unavailable') &&
        !hudRoot?.hidden &&
        document.hasFocus() &&
        !document.hidden &&
        !document.activeElement?.matches('input,textarea,[contenteditable=true]')
      ) {
        this.activate(now);
      }
      return tick.apply(this, args);
    };

    input.direction = function () {
      return this === liveInput && this.active && joyDirection !== 8 && !hudRoot?.hidden
        ? joyDirection
        : direction.call(this);
    };

    const draw = view.roboWorld.drawMinimap;
    // Share CSS-space bounds only. Camera, zoom and shake still update every tick.
    input.getCanvasRect = () => {
      if (view.mobileCanvasRect) return view.mobileCanvasRect;
      const rect = view.canvas.getBoundingClientRect();
      if (rect.width && rect.height && !hudRoot?.hidden) view.mobileCanvasRect = rect;
      return rect;
    };
    const worldPoint = view.worldPoint;
    view.worldPoint = function (x, y, r = input.getCanvasRect()) {
      if (this.roboActive && hudRoot && !hudRoot.hidden) {
        if (r.width && r.height) {
          x = r.left + ((x - r.left) * this.width) / r.width;
          y = r.top + ((y - r.top) * this.height) / r.height;
        }
      }
      return worldPoint.call(this, x, y, r);
    };

    view.roboWorld.drawMinimap = function (...args) {
      if (!mapFrame || hudRoot.hidden) return draw.apply(this, args);
      const view = this.view;
      const surface = view.surface;
      const rect = mapRect || mapFrame.getBoundingClientRect();
      const scaleX = view.width / innerWidth;
      const scaleY = view.height / innerHeight;
      const sx = (rect.width * scaleX) / 200;
      const sy = (rect.height * scaleY) / 200;
      const top = view.height - 211;
      const local = Object.create(this);
      local.view = Object.create(view);
      local.view.surface = {
        backend: surface.backend,
        draw(image, box) {
          return surface.draw(image, {
            ...box,
            x: rect.left * scaleX + box.x * sx,
            y: rect.top * scaleY + (box.y - top) * sy,
            width: box.width * sx,
            height: box.height * sy,
          });
        },
      };
      return draw.apply(local, args);
    };
    document.body.classList.add('bb-map-ready');
  };

  let toggleBtn, hudRoot, aimCanvas, aimCtx, cancelZone, hpTextEl, targetsHost, npcFireBtn;

  function activateControls(now = performance.now()) {
    if (!liveInput) return false;
    if (liveInput.active) return true;
    return liveInput.activate(now) === true;
  }

  const LOCK_CLEAR_RANGE = 1300;
  const SKILL_DRAG_MIN_MAG = 0.14;
  // Permanent per-match fixed slot (0..4) per enemy key so hiding enemies 2 & 4
  // NEVER shifts enemies 3 & 5 out of their fixed arc positions.
  const fixedTargetSlots = new Map();
  let fixedTargetSceneId = null;

  function enemySlotKey(ent) {
    if (!ent) return '';
    if (ent.accountId != null && ent.accountId !== 0) return `a:${ent.accountId}`;
    return `o:${ent.objectId}`;
  }

  function ensureFixedSlot(key, activeKeys) {
    if (!key) return -1;
    if (fixedTargetSlots.has(key)) return fixedTargetSlots.get(key);
    const used = new Set(fixedTargetSlots.values());
    for (let s = 0; s < 5; s++) {
      if (!used.has(s)) {
        fixedTargetSlots.set(key, s);
        return s;
      }
    }
    // If >5 unique enemies appear over a match (e.g. wave PvE), reclaim a slot no longer in actors.
    for (const [oldKey, s] of fixedTargetSlots.entries()) {
      if (!activeKeys.has(oldKey)) {
        fixedTargetSlots.delete(oldKey);
        fixedTargetSlots.set(key, s);
        return s;
      }
    }
    return -1;
  }

  const AI_NPC_OBJ_TYPE = 5;
  const MAP_NPC_OBJ_TYPE = 3;
  const SHOOTABLE_MAP_NPC_TYPES = new Set([1, 3, 4, 5]); // 1: crate/obstacle, 3: base, 4: turret, 5: explosive barrel

  function isShootableAiNpc(bi, ent, cur, now, limit = select.ENEMY) {
    if (!ent || !cur?.self || (ent.objectId >>> 26) !== AI_NPC_OBJ_TYPE) return false;
    if (ent.dead || ent.removed || (ent.hp != null && ent.hp <= 0)) return false;
    if (ent.maxHp != null && ent.maxHp <= 0) return false;
    const cat = lastBattleView?.store?.catalog || bi?.client?.sceneAssets?.catalog;
    const tpl = cat?.aiNPCs?.[String(ent.templateId)];
    // nType=5 are invisible/script map announcer markers, never combat enemies
    if (tpl && Number(tpl.nType) === 5) return false;
    return bi.targetAllowed(ent, cur, now, limit);
  }

  function isShootableStructureNpc(ent, cur, now) {
    if (!ent || !cur?.self || (ent.objectId >>> 26) !== MAP_NPC_OBJ_TYPE) return false;
    if (ent.dead || ent.removed) return false;
    if (!(Number(ent.hp) > 0) || (ent.maxHp != null && Number(ent.maxHp) <= 0)) return false;
    // Allow neutral destructibles (camp 0: crates, sandbags, oil barrels) and enemy structures (turrets, bases); never allies
    if (ent.camp === cur.self.camp) return false;
    const cat = lastBattleView?.store?.catalog;
    const mapNpc = cat?.mapNPCs?.[String(ent.templateId)]?.raw
      || lastBattleView?.prepared?.map?.npcTemplates?.[String(ent.templateId)]?.raw;
    if (mapNpc) {
      const ty = Number(mapNpc.iType ?? 0);
      if (!SHOOTABLE_MAP_NPC_TYPES.has(ty)) return false;
    }
    const pos = entPos(ent, now);
    if (!pos || !cur.geometry) return false;
    if (pos.x < 0 || pos.y < 0 || pos.x > cur.geometry.width || pos.y > cur.geometry.height) return false;
    if (typeof cur.geometry.visibleToSelf === 'function' && !cur.geometry.visibleToSelf(ent, cur.state, now)) return false;
    return true;
  }

  function pickNpcTarget(bi, cur, now, sp, range) {
    if (!cur?.state?.objects || !sp) return null;
    const objects = Object.values(cur.state.objects);
    let bestInRange = null, bestInScore = Infinity;
    let bestAny = null, bestAnyDist = Infinity;
    const maxScan = Math.max(range + 420, 900);
    for (const ent of objects) {
      const kind = ent?.objectId >>> 26;
      const ok = kind === MAP_NPC_OBJ_TYPE
        ? isShootableStructureNpc(ent, cur, now)
        : kind === AI_NPC_OBJ_TYPE
          ? isShootableAiNpc(bi, ent, cur, now, select.ENEMY)
          : false;
      if (!ok) continue;
      const pos = entPos(ent, now);
      if (!pos) continue;
      const dist = Math.hypot(pos.x - sp.x, pos.y - sp.y);
      if (dist > maxScan) continue;
      if (dist <= range + 48) {
        if (dist < bestInScore) {
          bestInScore = dist;
          bestInRange = { ent, x: pos.x, y: pos.y, dist, kind };
        }
      }
      if (dist < bestAnyDist) {
        bestAnyDist = dist;
        bestAny = { ent, x: pos.x, y: pos.y, dist, kind };
      }
    }
    return bestInRange || bestAny;
  }

  function resolveLockedEnemy(bi, cur, now, sp, maxRange = LOCK_CLEAR_RANGE) {
    if (lockedTargetId == null || !cur?.state || !sp) return null;
    const key = String(lockedTargetId);
    const ent = cur.state.actors?.[key] ?? cur.state.objects?.[key];
    if (!ent || ent.objectId === cur.self?.objectId || ent.dead || ent.removed || (ent.hp != null && ent.hp <= 0)) {
      lockedTargetId = null;
      lastTargetsKey = '';
      return null;
    }
    const isObj = !cur.state.actors?.[key];
    const allowed = isObj
      ? ((ent.objectId >>> 26) === AI_NPC_OBJ_TYPE
        ? isShootableAiNpc(bi, ent, cur, now, select.ENEMY)
        : isShootableStructureNpc(ent, cur, now))
      : bi.targetAllowed(ent, cur, now, select.ENEMY);
    if (!allowed) {
      lockedTargetId = null;
      lastTargetsKey = '';
      return null;
    }
    const pos = entPos(ent, now);
    if (!pos) return null;
    const dist = Math.hypot(pos.x - sp.x, pos.y - sp.y);
    if (dist > LOCK_CLEAR_RANGE) {
      lockedTargetId = null;
      lastTargetsKey = '';
      return null;
    }
    if (dist > maxRange) return null;
    return { ent, x: pos.x, y: pos.y, dist };
  }

  function computeMobileLiveAim(bi, cur, now) {
    if (!hudRoot || hudRoot.hidden || !cur?.self || bi?.heldFire) return null;
    const sp = entPos(cur.self, now);
    if (!sp) return null;
    if (npcFiringHeld && npcFireTarget) {
      return { x: npcFireTarget.x, y: npcFireTarget.y };
    }
    if (skillAim.active && !skillAim.selfOnly && skillAim.mag >= SKILL_DRAG_MIN_MAG) {
      return rayPoint(cur, sp, skillAim.dx, skillAim.dy, Math.max(1, skillAim.range - 1) * skillAim.mag);
    }
    if (fireDrag.active) {
      if (fireDrag.snapTargetId != null) {
        const skey = String(fireDrag.snapTargetId);
        const snapEnt = cur.state?.actors?.[skey] ?? cur.state?.objects?.[skey];
        const snapOk = snapEnt && (cur.state?.actors?.[skey]
          ? bi.targetAllowed(snapEnt, cur, now, select.ENEMY)
          : isShootableAiNpc(bi, snapEnt, cur, now, select.ENEMY));
        if (snapOk) {
          const pos = entPos(snapEnt, now);
          if (pos) return pos;
        }
      }
      return rayPoint(cur, sp, fireDrag.dx, fireDrag.dy, Math.max(1, resolveBasicRange(bi, cur, now) - 1));
    }
    if (lockedTargetId != null) {
      const locked = resolveLockedEnemy(bi, cur, now, sp, LOCK_CLEAR_RANGE);
      if (locked) {
        if (locked.dist >= 1) lastAngle = Math.atan2(locked.y - sp.y, locked.x - sp.x);
        return { x: locked.x, y: locked.y };
      }
    }
    return null;
  }

  // Use the native visibility, team and life checks. Never acquire scenery with basic fire.
  function pickMobileTarget(bi, cur, now, sp, range, limit = select.ENEMY, drag = null, skill = null) {
    // Wild Rift style: when not dragging manually, prioritize the locked enemy target first!
    if (!drag && (limit & select.ENEMY)) {
      const locked = resolveLockedEnemy(bi, cur, now, sp, range);
      if (locked) return { x: locked.x, y: locked.y, objectId: locked.ent.objectId };
    }
    let best = null, bestScore = Infinity;
    const scanList = (list, filterFn) => {
      for (const ent of list) {
        if (!ent || ent.objectId === cur.self.objectId || !filterFn(ent)) continue;
        const pos = entPos(ent, now);
        if (!pos) continue;
        const x = pos.x - sp.x, y = pos.y - sp.y;
        const dist = Math.hypot(x, y);
        if (dist > range) continue;
        let score = dist;
        if (drag) {
          const dot = (x * drag.dx + y * drag.dy) / (dist || 1);
          if (dot < 0.94) continue;
          const aimLen = range * (drag.mag || 1);
          score = Math.hypot(x - drag.dx * aimLen, y - drag.dy * aimLen);
        }
        if (score < bestScore) {
          bestScore = score;
          best = { x: pos.x, y: pos.y, objectId: ent.objectId };
        }
      }
    };
    // Priority 1: enemy player/bot tanks (PvP)
    scanList(Object.values(cur.state.actors || {}), (ent) => bi.targetAllowed(ent, cur, now, limit));
    // Priority 2: PvE AI enemies, bosses, World Boss, robo creeps (when no tank is in range / in PvE)
    if (!best && (limit & select.ENEMY)) {
      scanList(Object.values(cur.state.objects || {}), (ent) => isShootableAiNpc(bi, ent, cur, now, limit));
    }
    // Native picking knows which NPCs are valid. Never pull a drag toward a wall.
    if (!best && skill && drag) {
      const cursor = rayPoint(cur, sp, drag.dx, drag.dy, range * drag.mag);
      const hit = bi.pickTarget(skill, cur, now, cursor);
      if (hit && hit.objectId !== cur.self.objectId) {
        const pos = entPos(hit, now);
        if (pos && Math.hypot(pos.x - sp.x, pos.y - sp.y) <= range &&
            Math.hypot(pos.x - cursor.x, pos.y - cursor.y) <= 42) return {x: pos.x, y: pos.y, objectId: hit.objectId};
      }
    }
    return best;
  }

  function findRaySnapEnemy(bi, cur, now, sp, range, dx, dy) {
    let best = null, bestAngle = 0.28; // ~16 deg cone for smooth MOBA magnet lock
    const maxR = range + 140;
    const scanRay = (list, filterFn) => {
      for (const ent of list) {
        if (!ent || ent.objectId === cur.self.objectId || !filterFn(ent)) continue;
        const pos = entPos(ent, now);
        if (!pos) continue;
        const vx = pos.x - sp.x, vy = pos.y - sp.y;
        const dist = Math.hypot(vx, vy);
        if (dist < 1 || dist > maxR) continue;
        const dot = Math.max(-1, Math.min(1, (vx * dx + vy * dy) / dist));
        const ang = Math.acos(dot);
        if (ang < bestAngle) {
          bestAngle = ang;
          best = { ent, x: pos.x, y: pos.y, dist };
        }
      }
    };
    scanRay(Object.values(cur.state.actors || {}), (ent) => bi.targetAllowed(ent, cur, now, select.ENEMY));
    if (!best) {
      scanRay(Object.values(cur.state.objects || {}), (ent) => isShootableAiNpc(bi, ent, cur, now, select.ENEMY));
    }
    return best;
  }

  function rayPoint(cur, sp, dx, dy, reach) {
    const w = cur.geometry.width, h = cur.geometry.height;
    // Shorten at map edges without changing the requested angle.
    const edgeX = dx > 0 ? (w - 1 - sp.x) / dx : dx < 0 ? -sp.x / dx : Infinity;
    const edgeY = dy > 0 ? (h - 1 - sp.y) / dy : dy < 0 ? -sp.y / dy : Infinity;
    const len = Math.max(0, Math.min(reach, edgeX, edgeY));
    return { x: sp.x + dx * len, y: sp.y + dy * len };
  }

  function pointAim(bi, cur, now, sp, range, drag, basic = false) {
    const reach = Math.max(1, range - 1);
    if (drag) {
      if (basic) {
        const snap = findRaySnapEnemy(bi, cur, now, sp, range, drag.dx, drag.dy);
        if (snap) {
          const d = Math.hypot(snap.x - sp.x, snap.y - sp.y);
          return d > reach ? rayPoint(cur, sp, (snap.x - sp.x) / d, (snap.y - sp.y) / d, reach) : { x: snap.x, y: snap.y };
        }
      }
      return rayPoint(cur, sp, drag.dx, drag.dy, reach * (basic ? 1 : drag.mag));
    }
    // Always prioritize the locked enemy for BOTH basic attacks AND directional/point skills!
    // Even if the locked enemy is beyond skill range, push the cast straight toward them at max reach
    // instead of snapping to a different enemy in a crowded teamfight.
    if (lockedTargetId != null) {
      const locked = resolveLockedEnemy(bi, cur, now, sp, LOCK_CLEAR_RANGE);
      if (locked) {
        const dx = locked.x - sp.x, dy = locked.y - sp.y;
        const dist = locked.dist;
        if (dist < 1) return rayPoint(cur, sp, Math.cos(lastAngle), Math.sin(lastAngle), Math.min(reach, 120));
        if (dist > reach) return rayPoint(cur, sp, dx / dist, dy / dist, reach);
        return { x: locked.x, y: locked.y, objectId: locked.ent.objectId };
      }
    }
    const target = pickMobileTarget(bi, cur, now, sp, basic ? Infinity : range);
    if (target) {
      const dx = target.x - sp.x, dy = target.y - sp.y;
      const dist = Math.hypot(dx, dy);
      if (dist > reach) return rayPoint(cur, sp, dx / dist, dy / dist, reach);
      return target;
    }
    return rayPoint(cur, sp, Math.cos(lastAngle), Math.sin(lastAngle), Math.min(reach, 320));
  }

  function resolveBasicRange(bi, cur, now) {
    try {
      const res = bi.resolveCast?.(0, now, cur);
      const r = Number(res?.skill?.iRange || 0);
      if (r > 80) return r;
    } catch (_e) {}
    return 440;
  }

  function fireNpcBasic(now) {
    const bi = liveInput;
    if (!bi || now - lastFirePollAt < 16) return;
    if (!bi.active && !activateControls(now)) return;
    const cur = bi.current?.(now);
    if (!cur?.self) return;
    if (now < cur.state.fireReadyAt ||
        (bi.lastBasicRequestAt != null && now < bi.lastBasicRequestAt + cur.state.selfFireRate)) return;
    lastFirePollAt = now;

    const range = resolveBasicRange(bi, cur, now);
    const sp = entPos(cur.self, now);
    if (!sp) return;
    const reach = Math.max(1, range - 1);
    const hit = pickNpcTarget(bi, cur, now, sp, range);
    npcFireTarget = hit ? { x: hit.x, y: hit.y, objectId: hit.ent.objectId } : null;
    let aim;
    if (hit) {
      const dx = hit.x - sp.x, dy = hit.y - sp.y;
      const d = hit.dist;
      aim = d > reach
        ? rayPoint(cur, sp, dx / d, dy / d, reach)
        : { x: hit.x, y: hit.y };
    } else {
      aim = rayPoint(cur, sp, Math.cos(lastAngle), Math.sin(lastAngle), Math.min(reach, 320));
    }
    if (Math.hypot(aim.x - sp.x, aim.y - sp.y) >= 1) {
      lastAngle = Math.atan2(aim.y - sp.y, aim.x - sp.x);
    }
    bi.aim = aim;
    bi.lastMapAim = { ...aim };
    aimDirty = true;
    try {
      bi.sendCast(0, now, true, aim, false);
    } catch (_e) {}
  }

  function fireBasic(now) {
    const bi = liveInput;
    if (!bi || now - lastFirePollAt < 16) return;
    if (!bi.active && !activateControls(now)) return;
    const cur = bi.current?.(now);
    if (!cur?.self) return;
    // The native sender imposes these same limits. Skip target scans between shots.
    if (now < cur.state.fireReadyAt ||
        (bi.lastBasicRequestAt != null && now < bi.lastBasicRequestAt + cur.state.selfFireRate)) return;
    lastFirePollAt = now;

    const range = resolveBasicRange(bi, cur, now);
    const sp = entPos(cur.self, now);
    if (!sp) return;
    const aim = pointAim(bi, cur, now, sp, range, fireDrag.active ? fireDrag : null, true);
    if (Math.hypot(aim.x - sp.x, aim.y - sp.y) >= 1) {
      lastAngle = Math.atan2(aim.y - sp.y, aim.x - sp.x);
    }
    bi.aim = aim;
    bi.lastMapAim = { ...aim };
    try {
      bi.sendCast(0, now, true, aim, false);
    } catch (_e) {}
  }

  function selfScreenPoint(sp) {
    const fallback = { x: aimCanvas.width * 0.5, y: aimCanvas.height * 0.5, pxPerWorld: 0.67 };
    const view = lastBattleView;
    if (!sp || !view?.camera || !view.canvas) return fallback;
    const r = view.input.getCanvasRect();
    if (!r.width || !r.height || !view.width || !view.height) return fallback;
    const pt = typeof view.screenPoint === 'function'
      ? view.screenPoint(sp.x, sp.y)
      : {
          x: (sp.x - (view.camera.x ?? 0)) * (view.camera.zoom || 1) + view.width / 2,
          y: (sp.y - (view.camera.y ?? 0)) * (view.camera.zoom || 1) + view.height / 2,
        };
    const sx = r.left + (pt.x * r.width) / view.width;
    const sy = r.top + (pt.y * r.height) / view.height;
    const pxPerWorld = (view.camera.zoom || 1) * (r.width / view.width);
    if (!Number.isFinite(sx) || !Number.isFinite(sy)) return fallback;
    return {
      x: sx,
      y: sy,
      pxPerWorld: Number.isFinite(pxPerWorld) && pxPerWorld > 0.1 ? pxPerWorld : 0.67,
    };
  }

  let aimDirty = false;
  let lastAimDrawAt = 0;

  function drawTargetLockRing(ctx, tx, ty, now, isPreview = false) {
    const pulse = 1 + 0.06 * Math.sin(now * 0.008);
    const r = (isPreview ? 24 : 22) * pulse;
    const spin = now * 0.0022;
    const col = isPreview ? '#ff9f1c' : '#ffd43b';
    ctx.save();
    // Soft glowing base aura under the target tank
    const grad = ctx.createRadialGradient(tx, ty, r * 0.25, tx, ty, r * 1.25);
    grad.addColorStop(0, 'rgba(255, 168, 36, 0.02)');
    grad.addColorStop(0.7, isPreview ? 'rgba(255, 140, 20, 0.22)' : 'rgba(255, 208, 48, 0.24)');
    grad.addColorStop(1, 'rgba(255, 140, 20, 0)');
    ctx.fillStyle = grad;
    ctx.beginPath();
    ctx.arc(tx, ty, r * 1.25, 0, Math.PI * 2);
    ctx.fill();

    // Crisp inner circle
    ctx.strokeStyle = col;
    ctx.lineWidth = 2;
    ctx.globalAlpha = 0.92;
    ctx.beginPath();
    ctx.arc(tx, ty, r * 0.78, 0, Math.PI * 2);
    ctx.stroke();

    // 4 rotating Wild Rift corner lock arcs
    ctx.strokeStyle = '#fff5cc';
    ctx.lineWidth = 2.4;
    ctx.lineCap = 'round';
    for (let i = 0; i < 4; i++) {
      const a = spin + i * (Math.PI / 2);
      ctx.beginPath();
      ctx.arc(tx, ty, r, a - 0.26, a + 0.26);
      ctx.stroke();
    }
    ctx.restore();
  }

  function drawMobaArrowOnButton(ctx, cx, cy, radius, angle, col) {
    ctx.save();
    ctx.translate(cx, cy);
    ctx.rotate(angle);
    // Glowing outer ring around the button
    ctx.strokeStyle = col;
    ctx.globalAlpha = 0.55;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.arc(0, 0, radius, 0, Math.PI * 2);
    ctx.stroke();

    // Wild Rift style luminous cyan spear arrow across the Attack button
    const len = radius * 1.18;
    const shaftBack = -radius * 0.62;
    const headBase = len - 18;
    const grad = ctx.createLinearGradient(shaftBack, 0, len, 0);
    grad.addColorStop(0, 'rgba(92, 230, 255, 0.25)');
    grad.addColorStop(0.55, 'rgba(92, 230, 255, 0.85)');
    grad.addColorStop(1, '#e6fcff');
    ctx.globalAlpha = 0.96;
    ctx.strokeStyle = grad;
    ctx.fillStyle = grad;
    ctx.shadowColor = col;
    ctx.shadowBlur = 10;
    ctx.lineWidth = 4.2;
    ctx.lineCap = 'round';
    ctx.beginPath();
    ctx.moveTo(shaftBack, 0);
    ctx.lineTo(headBase, 0);
    ctx.stroke();

    // Diamond spearhead
    ctx.beginPath();
    ctx.moveTo(len, 0);
    ctx.lineTo(headBase - 4, -10);
    ctx.lineTo(headBase + 2, 0);
    ctx.lineTo(headBase - 4, 10);
    ctx.closePath();
    ctx.fill();
    ctx.restore();
  }

  function drawSkillWheel(ctx, cx, cy, radius, dx, dy, mag, col, cancelled) {
    ctx.save();
    // Translucent dark-glass drag ring around the active skill button
    const bg = ctx.createRadialGradient(cx, cy, radius * 0.2, cx, cy, radius);
    bg.addColorStop(0, cancelled ? 'rgba(255, 40, 64, 0.10)' : 'rgba(12, 32, 62, 0.14)');
    bg.addColorStop(1, cancelled ? 'rgba(255, 40, 64, 0.32)' : 'rgba(40, 195, 255, 0.24)');
    ctx.fillStyle = bg;
    ctx.beginPath();
    ctx.arc(cx, cy, radius, 0, Math.PI * 2);
    ctx.fill();

    ctx.strokeStyle = col;
    ctx.globalAlpha = 0.72;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.arc(cx, cy, radius, 0, Math.PI * 2);
    ctx.stroke();

    // Glowing guide vector + thumb puck inside the wheel
    const px = cx + dx * radius * mag;
    const py = cy + dy * radius * mag;
    if (mag > 0.04) {
      ctx.globalAlpha = 0.65;
      ctx.lineWidth = 3;
      ctx.lineCap = 'round';
      ctx.beginPath();
      ctx.moveTo(cx, cy);
      ctx.lineTo(px, py);
      ctx.stroke();
    }
    ctx.globalAlpha = 0.96;
    ctx.fillStyle = cancelled ? '#ff5566' : '#e6fcff';
    ctx.shadowColor = col;
    ctx.shadowBlur = 10;
    ctx.beginPath();
    ctx.arc(px, py, 9, 0, Math.PI * 2);
    ctx.fill();
    ctx.strokeStyle = col;
    ctx.lineWidth = 2.2;
    ctx.stroke();
    ctx.restore();
  }

  function drawAimOverlay(now) {
    if (!aimCanvas || !aimCtx) return;
    const hasLocked = lockedTargetId != null;
    if (!aimDirty && !fireDrag.active && !skillAim.active && !hasLocked && !npcFiringHeld) return;

    const dpr = Math.min(window.devicePixelRatio || 1, 1.25);
    const targetW = Math.round(window.innerWidth * dpr);
    const targetH = Math.round(window.innerHeight * dpr);
    if (aimCanvas.width !== targetW || aimCanvas.height !== targetH) {
      aimCanvas.width = targetW;
      aimCanvas.height = targetH;
    }
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    aimCtx.setTransform(dpr, 0, 0, dpr, 0, 0);

    const dt = lastAimDrawAt ? Math.min(0.05, Math.max(0.001, (now - lastAimDrawAt) / 1000)) : 0.016;
    lastAimDrawAt = now;
    const smoothAngleK = 1 - Math.exp(-15 * dt);
    const smoothMagK = 1 - Math.exp(-14 * dt);
    const lerpDir = (curX, curY, tgtX, tgtY, k) => {
      const a0 = Math.atan2(curY, curX);
      const a1 = Math.atan2(tgtY, tgtX);
      let diff = ((a1 - a0 + Math.PI * 3) % (Math.PI * 2)) - Math.PI;
      const a = a0 + diff * k;
      return [Math.cos(a), Math.sin(a)];
    };

    const isBasicDrag = fireDrag.active && !skillAim.active;
    const isSkillDrag = skillAim.active && !skillAim.selfOnly;
    if (aimDirty) aimCtx.clearRect(0, 0, vw, vh);

    const bi = liveInput;
    const cur = bi?.current?.(now);
    const sp = entPos(cur?.self, now);
    const locked = sp && bi ? resolveLockedEnemy(bi, cur, now, sp, LOCK_CLEAR_RANGE) : null;
    const liveNpcAim = npcFiringHeld && sp && bi
      ? pickNpcTarget(bi, cur, now, sp, resolveBasicRange(bi, cur, now))
      : null;
    if (npcFiringHeld) {
      npcFireTarget = liveNpcAim ? { x: liveNpcAim.x, y: liveNpcAim.y, objectId: liveNpcAim.ent.objectId } : null;
    }

    aimDirty = isSkillDrag || isBasicDrag || !!locked || !!liveNpcAim;
    if (!aimDirty || !sp) return;

    const origin = selfScreenPoint(sp);
    const cx = origin.x;
    const cy = origin.y;

    // 0. Amber targeting ring on crate/turret/base/NPC while holding the NPC Fire button
    if (liveNpcAim) {
      const nx = cx + (liveNpcAim.x - sp.x) * origin.pxPerWorld;
      const ny = cy + (liveNpcAim.y - sp.y) * origin.pxPerWorld;
      drawTargetLockRing(aimCtx, nx, ny, now, true);
    }

    // 1. Always render persistent golden lock-on ring under the locked enemy tank / PvE boss
    if (locked) {
      const lx = cx + (locked.x - sp.x) * origin.pxPerWorld;
      const ly = cy + (locked.y - sp.y) * origin.pxPerWorld;
      const la = Math.atan2(ly - cy, lx - cx);
      drawTargetLockRing(aimCtx, lx, ly, now, false);
      // Crisp directional pointer around our tank pointing toward locked target
      aimCtx.save();
      aimCtx.translate(cx, cy);
      aimCtx.rotate(la);
      aimCtx.fillStyle = '#ffd43b';
      aimCtx.globalAlpha = 0.88;
      aimCtx.beginPath();
      aimCtx.moveTo(32, 0);
      aimCtx.lineTo(24, -5);
      aimCtx.lineTo(26, 0);
      aimCtx.lineTo(24, 5);
      aimCtx.closePath();
      aimCtx.fill();
      aimCtx.restore();
    }

    if (!isBasicDrag && !isSkillDrag) return;

    // 2. Smoothly interpolate drag angle & magnitude for silky, weighty 60 FPS MOBA aiming
    let sDx, sDy, sMag, scaleIn;
    if (isBasicDrag) {
      [fireDrag.smoothDx, fireDrag.smoothDy] = lerpDir(fireDrag.smoothDx, fireDrag.smoothDy, fireDrag.dx, fireDrag.dy, smoothAngleK);
      fireDrag.smoothMag += (fireDrag.mag - fireDrag.smoothMag) * smoothMagK;
      sDx = fireDrag.smoothDx; sDy = fireDrag.smoothDy; sMag = Math.max(0.35, fireDrag.smoothMag);
      const t = Math.min(1, (now - fireDrag.startedAt) / 95);
      scaleIn = 0.86 + 0.14 * (1 - Math.pow(1 - t, 3));
    } else {
      [skillAim.smoothDx, skillAim.smoothDy] = lerpDir(skillAim.smoothDx, skillAim.smoothDy, skillAim.dx, skillAim.dy, smoothAngleK);
      skillAim.smoothMag += (skillAim.mag - skillAim.smoothMag) * smoothMagK;
      sDx = skillAim.smoothDx; sDy = skillAim.smoothDy; sMag = skillAim.smoothMag;
      const t = Math.min(1, (now - skillAim.startedAt) / 95);
      scaleIn = 0.84 + 0.16 * (1 - Math.pow(1 - t, 3));
    }

    const range = isBasicDrag ? resolveBasicRange(bi, cur, now) : skillAim.range;
    const screenRange = range * origin.pxPerWorld * scaleIn;
    const smoothDrag = { dx: sDx, dy: sDy, mag: Math.max(0.05, sMag) };
    const selected = !isBasicDrag && skillAim.mode === 'selected';
    const snapEnemy = isBasicDrag ? findRaySnapEnemy(bi, cur, now, sp, range, sDx, sDy) : null;
    if (isBasicDrag) fireDrag.snapTargetId = snapEnemy ? snapEnemy.ent.objectId : null;

    const hasManualSkillDrag = !isBasicDrag && skillAim.mag >= SKILL_DRAG_MIN_MAG;
    const target = isBasicDrag
      ? (snapEnemy ? { x: snapEnemy.x, y: snapEnemy.y } : rayPoint(cur, sp, sDx, sDy, Math.max(1, range - 1)))
      : selected
        ? selectedAim(bi, cur, now, sp, range, skillAim.skill, hasManualSkillDrag ? smoothDrag : null)
        : pointAim(bi, cur, now, sp, range, hasManualSkillDrag ? smoothDrag : null, false);

    const pt = target || rayPoint(cur, sp, sDx, sDy, range * Math.max(0.2, sMag));
    const tx = cx + (pt.x - sp.x) * origin.pxPerWorld;
    const ty = cy + (pt.y - sp.y) * origin.pxPerWorld;
    const cancelled = !isBasicDrag && (skillAim.cancelled || (selected && !target));
    const baseCol = cancelled ? '#ff384c' : isBasicDrag ? '#4fe3ff' : skillAim.color;
    const beamAngle = Math.atan2(ty - cy, tx - cx);
    const beamDist = Math.hypot(tx - cx, ty - cy);

    // 3. Wild Rift Outer Range Ring (soft glowing outer edge + crisp rim + 4 compass ticks)
    aimCtx.save();
    const ringGrad = aimCtx.createRadialGradient(cx, cy, Math.max(1, screenRange * 0.72), cx, cy, screenRange);
    ringGrad.addColorStop(0, 'rgba(0,0,0,0)');
    ringGrad.addColorStop(0.84, cancelled ? 'rgba(255, 56, 76, 0.05)' : 'rgba(72, 215, 255, 0.05)');
    ringGrad.addColorStop(1, cancelled ? 'rgba(255, 56, 76, 0.24)' : 'rgba(88, 224, 255, 0.22)');
    aimCtx.fillStyle = ringGrad;
    aimCtx.beginPath();
    aimCtx.arc(cx, cy, screenRange, 0, Math.PI * 2);
    aimCtx.fill();

    // Soft outer halo + sharp 1.75px inner rim
    aimCtx.strokeStyle = baseCol;
    aimCtx.globalAlpha = 0.32;
    aimCtx.lineWidth = 4.5;
    aimCtx.beginPath();
    aimCtx.arc(cx, cy, screenRange, 0, Math.PI * 2);
    aimCtx.stroke();

    aimCtx.globalAlpha = 0.82;
    aimCtx.lineWidth = 1.6;
    aimCtx.beginPath();
    aimCtx.arc(cx, cy, screenRange, 0, Math.PI * 2);
    aimCtx.stroke();

    // 4 subtle MOBA compass ticks around the range ring
    aimCtx.strokeStyle = cancelled ? '#ff99a4' : '#dffbff';
    aimCtx.globalAlpha = 0.55;
    aimCtx.lineWidth = 1.5;
    for (let i = 0; i < 4; i++) {
      const a = i * (Math.PI / 2);
      aimCtx.beginPath();
      aimCtx.moveTo(cx + Math.cos(a) * (screenRange - 6), cy + Math.sin(a) * (screenRange - 6));
      aimCtx.lineTo(cx + Math.cos(a) * (screenRange + 2), cy + Math.sin(a) * (screenRange + 2));
      aimCtx.stroke();
    }

    // 4. Unified seamless indicator (no sudden snapping between modes while dragging!)
    if (isBasicDrag && beamDist > 12) {
      const halfW = 10.5;
      const headLen = Math.min(24, beamDist * 0.34);
      const shaftLen = Math.max(0, beamDist - headLen);
      aimCtx.save();
      aimCtx.translate(cx, cy);
      aimCtx.rotate(beamAngle);

      const beamGrad = aimCtx.createLinearGradient(14, 0, beamDist, 0);
      beamGrad.addColorStop(0, 'rgba(79, 227, 255, 0.08)');
      beamGrad.addColorStop(0.65, 'rgba(79, 227, 255, 0.34)');
      beamGrad.addColorStop(1, 'rgba(215, 252, 255, 0.78)');

      aimCtx.fillStyle = beamGrad;
      aimCtx.beginPath();
      aimCtx.moveTo(16, -halfW * 0.65);
      aimCtx.lineTo(shaftLen, -halfW);
      aimCtx.lineTo(shaftLen, -halfW * 1.45);
      aimCtx.lineTo(beamDist, 0);
      aimCtx.lineTo(shaftLen, halfW * 1.45);
      aimCtx.lineTo(shaftLen, halfW);
      aimCtx.lineTo(16, halfW * 0.65);
      aimCtx.closePath();
      aimCtx.fill();

      aimCtx.strokeStyle = '#bff7ff';
      aimCtx.globalAlpha = 0.86;
      aimCtx.lineWidth = 1.6;
      aimCtx.stroke();
      aimCtx.restore();

      if (snapEnemy) {
        drawTargetLockRing(aimCtx, tx, ty, now, true);
      }
    } else if (sMag > 0.015 || selected) {
      // Smooth continuous skill indicator: luminous directional corridor + glowing landing reticle
      const radius = Math.max(15, Math.min(24, Math.min(vw, vh) * 0.044));
      const pad = radius + 4;
      const x = Math.max(pad, Math.min(vw - pad, tx));
      const y = Math.max(pad, Math.min(vh - pad, ty));
      const offscreen = x !== tx || y !== ty;
      const distToReticle = Math.hypot(x - cx, y - cy);

      if (!selected && distToReticle > radius + 12) {
        const halfW = Math.min(11, radius * 0.55);
        const endX = distToReticle - radius * 0.85;
        aimCtx.save();
        aimCtx.translate(cx, cy);
        aimCtx.rotate(Math.atan2(y - cy, x - cx));
        const bGrad = aimCtx.createLinearGradient(14, 0, endX, 0);
        bGrad.addColorStop(0, cancelled ? 'rgba(255, 56, 76, 0.04)' : 'rgba(86, 224, 255, 0.05)');
        bGrad.addColorStop(1, cancelled ? 'rgba(255, 56, 76, 0.28)' : 'rgba(86, 224, 255, 0.28)');
        aimCtx.fillStyle = bGrad;
        aimCtx.beginPath();
        aimCtx.moveTo(16, -halfW * 0.6);
        aimCtx.lineTo(endX, -halfW);
        aimCtx.lineTo(endX, halfW);
        aimCtx.lineTo(16, halfW * 0.6);
        aimCtx.closePath();
        aimCtx.fill();
        aimCtx.strokeStyle = baseCol;
        aimCtx.globalAlpha = 0.55;
        aimCtx.lineWidth = 1.3;
        aimCtx.stroke();
        aimCtx.restore();
      } else if (selected && distToReticle > radius + 16) {
        const lineGrad = aimCtx.createLinearGradient(cx, cy, x, y);
        lineGrad.addColorStop(0, 'rgba(255,255,255,0.06)');
        lineGrad.addColorStop(1, baseCol);
        aimCtx.strokeStyle = lineGrad;
        aimCtx.globalAlpha = 0.6;
        aimCtx.lineWidth = 2;
        aimCtx.setLineDash([6, 5]);
        aimCtx.beginPath();
        aimCtx.moveTo(cx + Math.cos(beamAngle) * 18, cy + Math.sin(beamAngle) * 18);
        aimCtx.lineTo(x - Math.cos(beamAngle) * radius, y - Math.sin(beamAngle) * radius);
        aimCtx.stroke();
        aimCtx.setLineDash([]);
      }

      // Luminous AoE / landing circle
      const aoeGrad = aimCtx.createRadialGradient(x, y, 2, x, y, radius);
      aoeGrad.addColorStop(0, cancelled ? 'rgba(255, 56, 76, 0.34)' : 'rgba(90, 230, 255, 0.32)');
      aoeGrad.addColorStop(0.75, cancelled ? 'rgba(255, 56, 76, 0.12)' : 'rgba(90, 230, 255, 0.12)');
      aoeGrad.addColorStop(1, cancelled ? 'rgba(255, 56, 76, 0.36)' : 'rgba(130, 240, 255, 0.30)');
      aimCtx.fillStyle = aoeGrad;
      aimCtx.globalAlpha = 1;
      aimCtx.beginPath();
      aimCtx.arc(x, y, radius, 0, Math.PI * 2);
      aimCtx.fill();

      aimCtx.strokeStyle = baseCol;
      aimCtx.lineWidth = 2;
      aimCtx.stroke();

      // Rotating crisp 4-arc bracket
      const spin = offscreen ? Math.atan2(ty - y, tx - x) : now * 0.002;
      aimCtx.strokeStyle = cancelled ? '#ff99a4' : '#ffffff';
      aimCtx.lineCap = 'round';
      aimCtx.lineWidth = 1.9;
      const count = offscreen ? 1 : 4;
      const span = offscreen ? 0.62 : 0.24;
      for (let i = 0; i < count; i++) {
        const a = spin + i * (Math.PI / 2);
        aimCtx.beginPath();
        aimCtx.arc(x, y, radius + 3.2, a - span, a + span);
        aimCtx.stroke();
      }
      aimCtx.fillStyle = '#ffffff';
      aimCtx.beginPath();
      aimCtx.arc(x, y, 2.5, 0, Math.PI * 2);
      aimCtx.fill();

      if (selected && target && !cancelled) {
        drawTargetLockRing(aimCtx, x, y, now, true);
      }
    }
    aimCtx.restore();

    // 5. On-button visual feedback: Wild Rift arrow on Attack button, or drag wheel on Skill button
    if (isBasicDrag && fireDrag.btnCx && fireDrag.btnCy) {
      drawMobaArrowOnButton(aimCtx, fireDrag.btnCx, fireDrag.btnCy, fireDrag.btnR, Math.atan2(sDy, sDx), '#5ce6ff');
    } else if (isSkillDrag && skillAim.btnCx && skillAim.btnCy) {
      drawSkillWheel(aimCtx, skillAim.btnCx, skillAim.btnCy, skillAim.radius * 0.72, sDx, sDy, sMag, baseCol, cancelled);
    }
  }

  function buildHud() {
    if (hudRoot) return;

    toggleBtn = document.createElement('button');
    toggleBtn.type = 'button';
    toggleBtn.className = 'bb-mob-toggle';
    toggleBtn.hidden = true;
    toggleBtn.onclick = () => {
      mobileEnabled = !mobileEnabled;
      syncVisibility();
    };
    document.body.appendChild(toggleBtn);

    hudRoot = document.createElement('div');
    hudRoot.className = 'bb-mob-hud';
    hudRoot.hidden = true;
    hudRoot.innerHTML = `
      <div class="bb-mob-map" aria-hidden="true"></div>
      <canvas class="bb-mob-aim-canvas"></canvas>
      <div class="bb-mob-cancel" aria-label="Hủy chiêu">✕</div>

      <div class="bb-mob-joy-zone" data-joy-zone></div>
      <div class="bb-mob-joy" data-joy>
        <img class="bb-mob-joy-base" src="${U}joy_base.webp?v=1" alt="">
        <img class="bb-mob-joy-knob" src="${U}joy_knob.webp?v=1" alt="">
      </div>

      <div class="bb-mob-bl">
        <button type="button" class="bb-mob-chat" title="Chat trận">
          <img src="${U}btn_chat.webp?v=1" alt="Chat">
        </button>
        <img class="bb-mob-logo" src="/login_override/out/hero_logo_bb43.png" alt="Bang Bang 43">
      </div>

      <div class="bb-mob-bc">
        <div class="bb-mob-hp">
          <img src="${U}hp_bar.webp?v=1" alt="">
          <div class="bb-mob-hp-text">-- / --</div>
        </div>
      </div>

      <div class="bb-mob-targets" data-targets></div>

      <div class="bb-mob-combat">
        <button type="button" class="bb-mob-npc-fire" title="Bắn NPC, thùng, trụ, nhà chính gần nhất">
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M6 20h12M8 20v-7l-1.5-2V6h3v2h5V6h3v5L16 13v7" fill="rgba(251,191,36,0.22)"/>
            <circle cx="12" cy="14" r="2.2" fill="#fde047" stroke="none"/>
          </svg>
          <span class="bb-mob-npc-fire-tag">NPC</span>
        </button>
        <button type="button" class="bb-mob-fire" title="Bắn thường (Chạm tự ngắm / Kéo để chỉnh hướng)">
          <img src="/login_override/mobile_hud/ui/btn_attack.webp?v=1" alt="Bắn">
        </button>
      </div>
    `;
    document.body.appendChild(hudRoot);

    mapFrame = hudRoot.querySelector('.bb-mob-map');
    aimCanvas = hudRoot.querySelector('.bb-mob-aim-canvas');
    aimCtx = aimCanvas.getContext('2d');
    cancelZone = hudRoot.querySelector('.bb-mob-cancel');
    hpTextEl = hudRoot.querySelector('.bb-mob-hp-text');
    targetsHost = hudRoot.querySelector('[data-targets]');
    npcFireBtn = hudRoot.querySelector('.bb-mob-npc-fire');

    // 1. Floating dynamic virtual joystick (dims when idle, snaps to touch point in bottom-left zone)
    const joyZone = hudRoot.querySelector('[data-joy-zone]');
    const joyEl = hudRoot.querySelector('[data-joy]');
    const joyKnob = hudRoot.querySelector('.bb-mob-joy-knob');
    let joyOriginX = 0, joyOriginY = 0, joyWidth = 96, joyScale = 1;

    function updateJoy(clientX, clientY) {
      let vx = clientX - joyOriginX;
      let vy = clientY - joyOriginY;
      const MAX_R = joyWidth * 0.31;
      const dist = Math.hypot(vx, vy);
      if (dist > MAX_R) {
        vx = (vx / dist) * MAX_R;
        vy = (vy / dist) * MAX_R;
      }
      const localVx = vx / joyScale;
      const localVy = vy / joyScale;
      joyKnob.style.transform = `translate(calc(-50% + ${localVx}px), calc(-50% + ${localVy}px))`;
      if (dist > joyWidth * (joyDirection === 8 ? 0.08 : 0.04)) {
        const ang = Math.atan2(vy, vx);
        lastAngle = ang;
        const sector = ang / (Math.PI / 4) + 3;
        const delta = Math.abs(((sector - joyDirection + 12) % 8) - 4);
        if (joyDirection === 8 || delta > 0.56) {
          joyDirection = (Math.round(sector) + 8) % 8;
        }
      } else {
        joyDirection = 8;
      }
    }

    joyZone.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (!activateControls()) return;
      // Never lock out if an OS gesture dropped an earlier pointerup; replace stale pointer cleanly
      if (joyPtr !== null && joyPtr !== e.pointerId) endJoy(null);
      try { joyZone.setPointerCapture(e.pointerId); } catch (_e) {}
      joyPtr = e.pointerId;

      // Measure resting center cleanly (without any in-flight return translate)
      joyEl.style.transition = 'none';
      joyEl.style.translate = '0px 0px';
      const zr = joyZone.getBoundingClientRect();
      const jr = joyEl.getBoundingClientRect();
      joyWidth = jr.width || 96;
      joyScale = joyEl.offsetWidth ? (jr.width / joyEl.offsetWidth) : 1;
      const restCx = jr.left + jr.width / 2;
      const restCy = jr.top + jr.height / 2;
      const pad = joyWidth * 0.42;
      const minX = zr.left + pad;
      const maxX = Math.max(minX, zr.right - pad);
      const minY = zr.top + pad;
      const maxY = Math.max(minY, zr.bottom - pad);
      joyOriginX = clampNum(e.clientX, minX, maxX, restCx);
      joyOriginY = clampNum(e.clientY, minY, maxY, restCy);

      joyEl.classList.add('is-active');
      joyEl.style.translate = `${(joyOriginX - restCx).toFixed(1)}px ${(joyOriginY - restCy).toFixed(1)}px`;
      joyEl.style.transition = '';
      updateJoy(e.clientX, e.clientY);
    });
    joyZone.addEventListener('pointermove', (e) => {
      e.stopPropagation();
      if (e.pointerId === joyPtr) updateJoy(e.clientX, e.clientY);
    });
    const endJoy = (e) => {
      if (e && e.pointerId !== joyPtr) return;
      if (joyPtr !== null) {
        try { joyZone.releasePointerCapture(joyPtr); } catch (_e) {}
      }
      joyPtr = null;
      joyEl.classList.remove('is-active');
      joyEl.style.translate = '0px 0px';
      joyKnob.style.transform = 'translate(-50%, -50%)';
      joyDirection = 8;
    };
    resetJoystick = () => endJoy(null);
    joyZone.addEventListener('pointerup', endJoy);
    joyZone.addEventListener('pointercancel', (e) => { e.stopPropagation(); endJoy(e); });
    joyZone.addEventListener('lostpointercapture', endJoy);

    // Global safety net: track skill/joy/fire across window even if iOS drops pointer capture.
    // IMPORTANT: On iOS WebKit, `touchend` fires BEFORE `pointerup` when lifting the last finger,
    // so NEVER synchronously wipe `skillAim` inside `touchend` (that swallowed skill casts!).
    let touchCleanupTimer = 0;
    const cancelTouchCleanup = () => {
      if (touchCleanupTimer) {
        clearTimeout(touchCleanupTimer);
        touchCleanupTimer = 0;
      }
    };
    window.addEventListener('pointermove', (e) => {
      if (skillAim.active && e.pointerId === skillAim.pointerId) {
        updateSkillDrag(e);
      }
    }, { passive: true });
    window.addEventListener('pointerup', (e) => {
      cancelTouchCleanup();
      if (joyPtr !== null && e.pointerId === joyPtr) endJoy(e);
      if (firePtr !== null && e.pointerId === firePtr) endFire(e);
      if (npcFirePtr !== null && e.pointerId === npcFirePtr) endNpcFire(e);
      if (skillAim.active && e.pointerId === skillAim.pointerId) finishSkillPointer(e);
    }, { passive: true });
    window.addEventListener('pointercancel', (e) => {
      cancelTouchCleanup();
      if (joyPtr !== null && e.pointerId === joyPtr) endJoy(e);
      if (firePtr !== null && e.pointerId === firePtr) endFire(e);
      if (npcFirePtr !== null && e.pointerId === npcFirePtr) endNpcFire(e);
      if (skillAim.active && e.pointerId === skillAim.pointerId) finishSkillPointer(e);
    }, { passive: true });
    window.addEventListener('touchstart', cancelTouchCleanup, { passive: true });
    const onGlobalTouchRelease = (e) => {
      if (e.touches && e.touches.length === 0) {
        cancelTouchCleanup();
        // Grace period lets iOS `pointerup` fire and cast the skill first; only cleans truly orphaned states.
        touchCleanupTimer = setTimeout(() => {
          touchCleanupTimer = 0;
          if (joyPtr !== null || joyDirection !== 8) endJoy(null);
          if (firePtr !== null || firingHeld) endFire(null);
          if (npcFirePtr !== null || npcFiringHeld) endNpcFire(null);
          if (skillAim.active) resetSkill();
        }, e.type === 'touchcancel' ? 60 : 140);
      }
    };
    window.addEventListener('touchend', onGlobalTouchRelease, { passive: true });
    window.addEventListener('touchcancel', onGlobalTouchRelease, { passive: true });
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) {
        cancelTouchCleanup();
        endJoy(null);
        endFire(null);
        endNpcFire(null);
        resetSkill();
      }
    });

    // 2. Basic Attack Button (Tap/Hold = auto-aim locked or nearest enemy; Drag = Wild Rift aim + target lock!)
    const fireBtn = hudRoot.querySelector('.bb-mob-fire');
    const FIRE_DRAG_DEAD = 26;
    const updateFireDrag = (clientX, clientY) => {
      const vx = clientX - fireDrag.startX;
      const vy = clientY - fireDrag.startY;
      const dist = Math.hypot(vx, vy);
      if (dist > FIRE_DRAG_DEAD) {
        if (!fireDrag.active) {
          fireDrag.startedAt = performance.now();
          fireDrag.smoothDx = vx / dist;
          fireDrag.smoothDy = vy / dist;
          fireDrag.smoothMag = 0.25;
        }
        fireDrag.active = true;
        fireDrag.dx = vx / dist;
        fireDrag.dy = vy / dist;
        fireDrag.mag = Math.min(1, (dist - FIRE_DRAG_DEAD) / Math.max(42, fireDrag.btnR));
      } else {
        fireDrag.active = false;
        fireDrag.mag = 0;
        fireDrag.snapTargetId = null;
      }
    };
    fireBtn.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (!activateControls()) return;
      if (firePtr !== null && firePtr !== e.pointerId) endFire(null);
      if (firePtr !== null) return;
      try { fireBtn.setPointerCapture(e.pointerId); } catch (_e) {}
      const br = fireBtn.getBoundingClientRect();
      fireDrag.btnCx = br.left + br.width / 2;
      fireDrag.btnCy = br.top + br.height / 2;
      fireDrag.btnR = Math.max(34, br.width * 0.52);
      fireDrag.startX = e.clientX;
      fireDrag.startY = e.clientY;
      fireDrag.snapTargetId = null;
      firePtr = e.pointerId;
      firingHeld = true;
      fireDrag.active = false;
      fireDrag.mag = 0;
      fireBtn.classList.add('is-firing');
      lastFirePollAt = -Infinity;
      fireBasic(performance.now());
    });
    fireBtn.addEventListener('pointermove', (e) => {
      if (e.pointerId !== firePtr) return;
      e.stopPropagation();
      updateFireDrag(e.clientX, e.clientY);
    });
    const endFire = (e) => {
      if (e && e.pointerId !== firePtr) return;
      // Wild Rift drag-to-lock: only lock when the user deliberately dragged well past the deadzone
      if (e?.type === 'pointerup' && fireDrag.active && fireDrag.mag >= 0.35 && fireDrag.snapTargetId != null) {
        lockedTargetId = fireDrag.snapTargetId;
        lastTargetsKey = '';
      }
      firePtr = null;
      firingHeld = false;
      fireDrag.active = false;
      fireDrag.mag = 0;
      fireDrag.snapTargetId = null;
      fireBtn.classList.remove('is-firing');
    };
    fireBtn.addEventListener('pointerup', endFire);
    fireBtn.addEventListener('pointercancel', (e) => { e.stopPropagation(); endFire(e); });
    fireBtn.addEventListener('lostpointercapture', endFire);

    // 2b. Dedicated NPC / Turret / Crate / Base Attack Button
    const endNpcFire = (e) => {
      if (e && e.pointerId !== npcFirePtr) return;
      npcFirePtr = null;
      npcFiringHeld = false;
      npcFireTarget = null;
      npcFireBtn?.classList.remove('is-firing');
      aimDirty = true;
    };
    npcFireBtn?.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (!activateControls()) return;
      if (npcFirePtr !== null && npcFirePtr !== e.pointerId) endNpcFire(null);
      if (npcFirePtr !== null) return;
      try { npcFireBtn.setPointerCapture(e.pointerId); } catch (_e) {}
      npcFirePtr = e.pointerId;
      npcFiringHeld = true;
      npcFireBtn.classList.add('is-firing');
      lastFirePollAt = -Infinity;
      fireNpcBasic(performance.now());
    });
    npcFireBtn?.addEventListener('pointerup', endNpcFire);
    npcFireBtn?.addEventListener('pointercancel', (e) => { e.stopPropagation(); endNpcFire(e); });
    npcFireBtn?.addEventListener('lostpointercapture', endNpcFire);

    window.addEventListener('blur', () => {
      resetJoystick();
      endFire(null);
      endNpcFire(null);
      resetSkill();
    });

    // 4. Quick Chat button
    hudRoot.querySelector('.bb-mob-chat').addEventListener('click', (e) => {
      e.stopPropagation();
      if (document.querySelector('.m7-robo-hud:not([hidden]) .m7-chat-input')) {
        e.currentTarget.dispatchEvent(new KeyboardEvent('keydown', {
          key: 'Enter', code: 'Enter', bubbles: true, cancelable: true,
        }));
        return;
      }
      const inp = document.querySelector('#battle-chat-input, input[placeholder*="chat" i]');
      if (inp) inp.focus();
    });
  }

  function resetSkill() {
    if (skillAim.active && aimDirty && aimCtx) {
      aimCtx.clearRect(0, 0, aimCanvas.width, aimCanvas.height);
      aimDirty = false;
    }
    skillAim.btn?.classList.remove('is-aiming');
    cancelZone?.classList.remove('show', 'hot');
    skillAim.active = false;
    skillAim.btn = null;
    skillAim.pointerId = null;
  }

  function selectedAim(bi, cur, now, sp, range, skill, drag) {
    const limit = Number(skill?.iSelectLimit) || select.ENEMY;
    if (!drag) {
      if ((limit & select.ENEMY) && lockedTargetId != null) {
        const locked = resolveLockedEnemy(bi, cur, now, sp, LOCK_CLEAR_RANGE);
        if (locked && bi.targetAllowed(locked.ent, cur, now, limit)) {
          return { x: locked.x, y: locked.y, objectId: locked.ent.objectId };
        }
      }
      if (skill && canCastOnSelfFn?.(skill)) return sp;
    }
    return pickMobileTarget(bi, cur, now, sp, range, limit, drag, skill);
  }

  function castSkillSmart(bi, slot, now, drag) {
    if (!bi.active && !activateControls(now)) return;
    const cur = bi.current(now);
    const sp = entPos(cur?.self, now);
    if (!sp) return;
    if (skillAim.selfOnly) return bi.sendCast(slot, now, false, null, false);
    const aim = skillAim.mode === 'selected'
      ? selectedAim(bi, cur, now, sp, skillAim.range, skillAim.skill, drag)
      : pointAim(bi, cur, now, sp, skillAim.range, drag);
    if (!aim) return;
    if (aim !== sp && Math.hypot(aim.x - sp.x, aim.y - sp.y) >= 1) {
      lastAngle = Math.atan2(aim.y - sp.y, aim.x - sp.x);
    }
    bi.aim = aim;
    bi.lastMapAim = { ...aim };
    const forcedTargetId = skillAim.mode === 'selected' && aim !== sp && aim.objectId ? aim.objectId : 0;
    bi.sendCast(slot, now, false, aim, aim === sp, forcedTargetId);
  }

  function updateSkillDrag(e) {
    const vx = e.clientX - skillAim.startX;
    const vy = e.clientY - skillAim.startY;
    const dist = Math.hypot(vx, vy);
    // A button near the bottom/right edge still needs to reach full range.
    const edgeX = vx > 0 ? innerWidth - skillAim.startX : skillAim.startX;
    const edgeY = vy > 0 ? innerHeight - skillAim.startY : skillAim.startY;
    const radius = Math.max(18, Math.min(skillAim.radius,
      vx ? (edgeX - 5) * dist / Math.abs(vx) : Infinity,
      vy ? (edgeY - 5) * dist / Math.abs(vy) : Infinity));
    const dead = skillAim.deadZone;
    const rawMag = Math.max(0, Math.min(1, (dist - dead) / Math.max(12, radius - dead)));
    // Gentle sensitivity curve: fine precision near center, full range at outer rim
    skillAim.mag = rawMag > 0 ? Math.pow(rawMag, 1.25) : 0;
    if (skillAim.mag) {
      skillAim.dx = vx / dist;
      skillAim.dy = vy / dist;
    }
    const cz = skillAim.cancelRect || cancelZone.getBoundingClientRect();
    const hot =
      !skillAim.selfOnly &&
      e.clientX >= cz.left - 12 &&
      e.clientX <= cz.right + 12 &&
      e.clientY >= cz.top - 12 &&
      e.clientY <= cz.bottom + 12;
    skillAim.cancelled = hot;
    cancelZone?.classList.toggle('hot', hot);
  }

  function finishSkillPointer(e) {
    if (!skillAim.active || !skillAim.btn || e.pointerId !== skillAim.pointerId) return;
    const btn = skillAim.btn;
    const slot = skillAim.slot;
    try {
      if (e.type !== 'pointerup' || hudRoot.hidden || btn.disabled ||
          Number(btn.dataset.slot) !== slot || !liveInput) return;
      updateSkillDrag(e);
      if (!skillAim.cancelled) {
        const manualDrag = skillAim.mag >= SKILL_DRAG_MIN_MAG ? skillAim : null;
        castSkillSmart(liveInput, slot, performance.now(), manualDrag);
      }
    } finally {
      resetSkill();
    }
  }

  // Reuse the four native skill buttons (keeps live cooldown sweep, MP mask, lock/ban, icons!)
  const boundSkills = new WeakSet();
  const SLOT_COLORS = { 10: '#ff6b8b', 1: '#ffbe42', 2: '#46dcff', 4: '#4ade80' };

  function bindSkills() {
    document.querySelectorAll('.m7-bottom .m7-skill').forEach((btn) => {
      if (boundSkills.has(btn)) return;
      boundSkills.add(btn);

      btn.addEventListener('click', (e) => {
        if (!hudRoot.hidden && e.detail) {
          e.preventDefault();
          e.stopImmediatePropagation();
        }
      }, true);

      btn.addEventListener('pointerdown', (e) => {
        if (hudRoot.hidden) return;
        e.preventDefault();
        e.stopPropagation();
        const now = performance.now();
        if (btn.disabled || !activateControls(now)) return;
        // Replace any stale orphaned skill pointer cleanly instead of locking out all skill taps
        if (skillAim.active && skillAim.pointerId !== e.pointerId) resetSkill();
        if (skillAim.active) return;
        const slot = Number(btn.dataset.slot);
        try { btn.setPointerCapture(e.pointerId); } catch (_e) {}

        const bi = liveInput;
        const cur = bi?.current?.(now);
        let mode = 'point';
        let range = ({ 10: 420, 1: 360, 2: 320, 4: 340 })[slot] || 320;
        let skill = null;
        let selfOnly = false;
        try {
          const res = bi?.resolveCast?.(slot, now, cur);
          if (res?.mode) mode = res.mode;
          if (Number(res?.skill?.iRange) > 0) range = Number(res.skill.iRange);
          skill = res?.skill;
          selfOnly = mode !== 'point' && mode !== 'selected';
        } catch (_e) {}

        skillAim.active = true;
        skillAim.btn = btn;
        skillAim.slot = slot;
        skillAim.pointerId = e.pointerId;
        skillAim.range = range;
        skillAim.skill = skill;
        skillAim.startX = e.clientX;
        skillAim.startY = e.clientY;
        const br = btn.getBoundingClientRect();
        const size = br.width;
        skillAim.btnCx = br.left + br.width / 2;
        skillAim.btnCy = br.top + br.height / 2;
        skillAim.startedAt = now;
        skillAim.deadZone = Math.max(16, size * 0.30);
        skillAim.radius = Math.max(84, Math.min(118, size * 1.88));
        skillAim.mode = mode;
        skillAim.selfOnly = selfOnly;
        skillAim.color = SLOT_COLORS[slot] || '#38e8ff';
        let initAng = lastAngle;
        const sp0 = entPos(cur?.self, now);
        const locked0 = sp0 && bi ? resolveLockedEnemy(bi, cur, now, sp0, LOCK_CLEAR_RANGE) : null;
        if (locked0 && locked0.dist >= 1) {
          initAng = Math.atan2(locked0.y - sp0.y, locked0.x - sp0.x);
        }
        skillAim.dx = Math.cos(initAng);
        skillAim.dy = Math.sin(initAng);
        skillAim.smoothDx = skillAim.dx;
        skillAim.smoothDy = skillAim.dy;
        skillAim.mag = 0;
        skillAim.smoothMag = 0;
        skillAim.cancelled = false;
        btn.classList.add('is-aiming');
        if (!selfOnly) {
          cancelZone.classList.add('show');
          skillAim.cancelRect = cancelZone.getBoundingClientRect();
        } else {
          skillAim.cancelRect = null;
        }
      });

      btn.addEventListener('pointermove', (e) => {
        if (skillAim.btn !== btn || e.pointerId !== skillAim.pointerId) return;
        e.stopPropagation();
        updateSkillDrag(e);
      });

      const endSkill = (e) => {
        if (skillAim.btn !== btn || e.pointerId !== skillAim.pointerId) return;
        e.stopPropagation();
        finishSkillPointer(e);
      };

      btn.addEventListener('pointerup', endSkill);
      btn.addEventListener('pointercancel', endSkill);
    });
  }

  function isBattleVisible() {
    const canvas = document.getElementById('battle-canvas');
    if (!canvas) return false;
    if (canvas.closest('[hidden]')) return false;
    const r = lastBattleView?.canvas === canvas && liveInput?.getCanvasRect
      ? liveInput.getCanvasRect() : canvas.getBoundingClientRect();
    return r.width > 200 && r.height > 150 && (liveInput?.active || !document.querySelector('.m8-shell:not([hidden])'));
  }

  function fitMobilePostmatch() {
    if (!mobileEnabled) return;
    const pm = document.querySelector('.m86-postmatch:not([hidden])');
    if (!pm) return;
    const stage = pm.querySelector('.m86-postmatch-stage');
    if (!stage) return;
    const layout = stage.dataset.layout || '';
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const isPve = layout === 'pve';
    const isResults = layout === 'results';
    // Native SWF title (`honors`) overflows 550x400 stage to ~920x520; results is 977x618; PvE is 1000x600
    const fitW = isPve ? 1000 : isResults ? 977 : 920;
    const fitH = isPve ? 600 : isResults ? 618 : 520;
    const padW = isResults ? 14 : 24;
    const padH = isResults ? 10 : 20;
    const s = Math.max(0.18, Math.min(1, (vw - padW) / fitW, (vh - padH) / fitH));
    const nextTf = `translate(-50%, -50%) scale(${s.toFixed(4)})`;
    if (stage.style.transform !== nextTf) {
      stage.style.transform = nextTf;
    }
  }

  function syncVisibility() {
    if (!hudRoot || !toggleBtn) return;
    const inBattle = isBattleVisible();
    const postmatchOpen = !!document.querySelector('.m86-postmatch:not([hidden])');
    if (postmatchOpen) fitMobilePostmatch();
    // Auto-detect only: never clutter desktop PC with a floating Mobile HUD button.
    if (!toggleBtn.hidden) toggleBtn.hidden = true;
    const showHud = inBattle && mobileEnabled && !postmatchOpen;
    if (keepAwake !== showHud) {
      keepAwake = showHud;
      updateWakeLock();
    }
    if (hudRoot.hidden === showHud) { hudRoot.hidden = !showHud; invalidateBattleRect(); }
    document.body.classList.toggle('bb-mobile-hud-active', inBattle && mobileEnabled);
    if (!showHud) {
      if (hudRoot.dataset.layout) {
        delete hudRoot.dataset.layout;
        resetSkill();
        resetJoystick();
      }
      firingHeld = false;
      firePtr = null;
      npcFiringHeld = false;
      npcFirePtr = null;
      npcFireTarget = null;
      npcFireBtn?.classList.remove('is-firing');
      fireDrag.active = false;
      fireDrag.snapTargetId = null;
      lockedTargetId = null;
      lastTargetsKey = '';
      fixedTargetSlots.clear();
      fixedTargetSceneId = null;
      if (targetsHost && targetsHost.childElementCount) targetsHost.replaceChildren();
      if (aimCanvas && (aimCanvas.width > 1 || aimCanvas.height > 1)) {
        aimCanvas.width = 1;
        aimCanvas.height = 1;
        aimDirty = false;
      }
      joyDirection = 8;
    }
  }

  function syncLayout() {
    if (!hudRoot || hudRoot.hidden) return;
    const rows = Math.max(
      5,
      document.querySelector('.m7-roster-a')?.childElementCount || 0,
      document.querySelector('.m7-roster-b')?.childElementCount || 0
    );
    const key = [innerWidth, innerHeight, rows, hudScale].join('/');
    if (hudRoot.dataset.layout !== key) {
      hudRoot.dataset.layout = key;
      mapRect = mapFrame.getBoundingClientRect();
      const start = mapRect.bottom + 6;
      const end = Math.min(
        document.querySelector('.m7-bottom .m7-skill:nth-of-type(3)')?.getBoundingClientRect().top ?? Infinity,
        ...['.bb-mob-joy', '.bb-mob-fire'].map((sel) => hudRoot.querySelector(sel).getBoundingClientRect().top)
      );
      document.body.style.setProperty('--bb-row-scale', Math.min(0.68, Math.max(0.2, (end - start - 4) / (72 * rows))));
    }
    bindSkills();
  }


  function resolveTankIconUrl(tankId) {
    const cat = lastBattleView?.store?.catalog;
    if (!cat || !tankId) return '';
    const t = cat.tanks?.[String(tankId)];
    const ref = t?.hudIcon?.assetRef || t?.hudIcon?.logical;
    return (ref && cat.assets?.[ref]?.url) || '';
  }

  function resolveAiNpcIconInfo(ent) {
    const cat = lastBattleView?.store?.catalog;
    const tpl = cat?.aiNPCs?.[String(ent?.templateId)];
    const headRef = tpl?.szHeadImage || tpl?.headImage;
    let url = '';
    if (headRef && cat?.assets) {
      url = cat.assets[headRef]?.url
        || cat.assets[`zh_CN/avatar/head/${headRef}`]?.url
        || '';
    }
    const name = String(tpl?.szName || ent?.name || 'NPC');
    const isBoss = /boss/i.test(name) || Number(ent?.maxHp || 0) >= 8000;
    const label = isBoss ? 'BOSS' : name.replace(/^\[.*?\]\s*/, '').slice(0, 2).toUpperCase();
    return { url, name, isBoss, label };
  }

  let lastTargetsKey = '';
  function syncTargetLockBar(bi, state, self, now) {
    if (!targetsHost || !bi || !state?.actors || !self) return;
    const sp = entPos(self, now);
    if (!sp) return;
    const cur = bi.current?.(now);
    const sceneId = state.sceneId ?? null;
    if (sceneId !== fixedTargetSceneId) {
      fixedTargetSceneId = sceneId;
      fixedTargetSlots.clear();
      lastTargetsKey = '';
    }
    // Pre-register enemy roster in stable match order so slot 0..4 never changes all match.
    const activeKeys = new Set();
    let enemyTankCount = 0;
    for (const ent of Object.values(state.actors)) {
      if (!ent || ent.objectId === self.objectId || ent.camp === self.camp) continue;
      if (!ent.tankId && !ent.accountId) continue;
      enemyTankCount += 1;
      activeKeys.add(enemySlotKey(ent));
    }
    if (Array.isArray(state.characters)) {
      for (const ch of state.characters) {
        if (!ch || ch.camp === self.camp || ch.accountId === self.accountId) continue;
        enemyTankCount += 1;
        ensureFixedSlot(enemySlotKey(ch), activeKeys);
      }
    }
    const existing = new Map();
    for (const child of targetsHost.children) existing.set(Number(child.dataset.targetId), child);
    const bySlot = new Map();
    for (const ent of Object.values(state.actors)) {
      if (!ent || ent.objectId === self.objectId || ent.dead || (ent.hp != null && ent.hp <= 0)) continue;
      if (cur && !bi.targetAllowed(ent, cur, now, select.ENEMY)) continue;
      if (!cur && ent.camp === self.camp) continue;
      // Only show tank/hero targets here (PvE AI enemies handled below)
      if (!ent.tankId && !ent.accountId) continue;
      const eKey = enemySlotKey(ent);
      const slot = ensureFixedSlot(eKey, activeKeys);
      if (slot < 0 || slot > 4) continue;
      const pos = entPos(ent, now);
      if (!pos) continue;
      const dist = Math.hypot(pos.x - sp.x, pos.y - sp.y);
      const isLocked = ent.objectId === lockedTargetId;
      const alreadyShown = existing.has(ent.objectId);
      const maxD = isLocked ? LOCK_CLEAR_RANGE : alreadyShown ? 1220 : 1050;
      if (dist > maxD) continue;
      const hp = Math.max(0, Math.round(ent.hp ?? 0));
      const maxHp = Math.max(1, Math.round(ent.maxHp ?? ent.hp ?? 1));
      const pct = Math.max(0, Math.min(100, Math.round((hp / maxHp) * 100)));
      bySlot.set(slot, { ent, dist, pct, locked: isLocked, slot, isPve: false, isBoss: false });
    }
    // In PvE / World Boss (no enemy player tanks), populate target-lock arc with nearby PvE bosses & enemies!
    if (enemyTankCount === 0 && cur && state.objects) {
      const pveCandidates = [];
      for (const ent of Object.values(state.objects)) {
        if (!isShootableAiNpc(bi, ent, cur, now, select.ENEMY)) continue;
        const pos = entPos(ent, now);
        if (!pos) continue;
        const dist = Math.hypot(pos.x - sp.x, pos.y - sp.y);
        const isLocked = ent.objectId === lockedTargetId;
        const alreadyShown = existing.has(ent.objectId);
        const maxD = isLocked ? LOCK_CLEAR_RANGE : alreadyShown ? 1220 : 1050;
        if (dist > maxD) continue;
        const info = resolveAiNpcIconInfo(ent);
        activeKeys.add(enemySlotKey(ent));
        pveCandidates.push({ ent, dist, isLocked, info, maxHp: Number(ent.maxHp || ent.hp || 0) });
      }
      // Prioritize locked target, then Bosses / highest maxHp, then closest
      pveCandidates.sort((a, b) =>
        (b.isLocked ? 1 : 0) - (a.isLocked ? 1 : 0) ||
        (b.info.isBoss ? 1 : 0) - (a.info.isBoss ? 1 : 0) ||
        b.maxHp - a.maxHp ||
        a.dist - b.dist
      );
      for (const cand of pveCandidates.slice(0, 5)) {
        const slot = ensureFixedSlot(enemySlotKey(cand.ent), activeKeys);
        if (slot < 0 || slot > 4 || bySlot.has(slot)) continue;
        const hp = Math.max(0, Math.round(cand.ent.hp ?? 0));
        const maxHp = Math.max(1, Math.round(cand.ent.maxHp ?? cand.ent.hp ?? 1));
        const pct = Math.max(0, Math.min(100, Math.round((hp / maxHp) * 100)));
        bySlot.set(slot, { ent: cand.ent, dist: cand.dist, pct, locked: cand.isLocked, slot, isPve: true, isBoss: cand.info.isBoss, pveInfo: cand.info });
      }
    }
    const shown = [...bySlot.values()].sort((a, b) => a.slot - b.slot);
    if (lockedTargetId != null && !shown.some((x) => x.ent.objectId === lockedTargetId)) {
      const lkey = String(lockedTargetId);
      const ent = state.actors?.[lkey] ?? state.objects?.[lkey];
      const ok = ent && !ent.dead && !ent.removed && !(ent.hp != null && ent.hp <= 0) && (
        state.actors?.[lkey]
          ? (!cur || bi.targetAllowed(ent, cur, now, select.ENEMY))
          : (!cur || isShootableAiNpc(bi, ent, cur, now, select.ENEMY))
      );
      if (!ok) lockedTargetId = null;
    }
    const key = shown.map((x) => `${x.slot}:${x.ent.objectId}:${Math.round(x.pct / 5)}:${x.locked ? 1 : 0}`).join('|');
    if (key === lastTargetsKey) return;
    lastTargetsKey = key;

    const wantedIds = new Set(shown.map((x) => x.ent.objectId));
    for (const [id, node] of existing) {
      if (!wantedIds.has(id)) node.remove();
    }
    for (const item of shown) {
      const id = item.ent.objectId;
      let btn = existing.get(id);
      if (!btn) {
        btn = document.createElement('button');
        btn.type = 'button';
        btn.className = `bb-mob-tlock${item.isBoss ? ' is-pve-boss' : ''}`;
        btn.dataset.targetId = String(id);
        btn.dataset.slot = String(item.slot);
        btn.title = item.pveInfo?.name || item.ent.name || 'Khóa mục tiêu';
        const inner = document.createElement('span');
        inner.className = 'bb-mob-tlock-inner';
        const iconUrl = item.isPve ? (item.pveInfo?.url || '') : resolveTankIconUrl(item.ent.tankId);
        if (iconUrl) {
          const img = document.createElement('img');
          img.src = iconUrl;
          img.alt = '';
          inner.appendChild(img);
        } else {
          const fb = document.createElement('span');
          fb.className = 'bb-mob-tlock-fallback';
          fb.textContent = item.isPve ? (item.pveInfo?.label || 'NPC') : String(item.ent.name || 'T').slice(0, 2).toUpperCase();
          inner.appendChild(fb);
        }
        btn.appendChild(inner);
        btn.addEventListener('pointerdown', (e) => {
          e.preventDefault();
          e.stopPropagation();
          const tNow = performance.now();
          lockedTargetId = lockedTargetId === id ? null : id;
          if (lockedTargetId != null && liveInput) {
            const c = liveInput.current?.(tNow);
            const me = entPos(c?.self, tNow);
            const lk = String(lockedTargetId);
            const tgt = entPos(c?.state?.actors?.[lk] ?? c?.state?.objects?.[lk], tNow);
            if (me && tgt && Math.hypot(tgt.x - me.x, tgt.y - me.y) >= 1) {
              lastAngle = Math.atan2(tgt.y - me.y, tgt.x - me.x);
              liveInput.aim = { x: tgt.x, y: tgt.y };
              liveInput.lastMapAim = { x: tgt.x, y: tgt.y };
            }
          }
          aimDirty = true;
          lastTargetsKey = '';
          syncTargetLockBar(liveInput, liveInput?.client?.combat, liveInput?.client?.combat?.actors?.[liveInput?.client?.combat?.selfObjectId], tNow);
        });
        targetsHost.appendChild(btn);
      }
      if (btn.dataset.slot !== String(item.slot)) {
        btn.dataset.slot = String(item.slot);
      }
      const hpCol = item.pct > 50 ? '#22c55e' : item.pct > 25 ? '#f59e0b' : '#ef4444';
      btn.style.setProperty('--hp-pct', String(item.pct));
      btn.style.setProperty('--hp-col', hpCol);
      btn.classList.toggle('is-locked', item.locked);
    }
  }

  function syncLiveStats(now, refresh) {
    const bi = liveInput;
    if (bi && !bi.active && bi.lastReason !== 'focus' && bi.lastReason !== 'pointer' && joyDirection !== 8) {
      resetJoystick();
    }
    if (npcFiringHeld && bi?.active) fireNpcBasic(now);
    else if (firingHeld && bi?.active) fireBasic(now);
    if (!refresh || !hpTextEl) return;
    // Reading HP should not depend on canvas focus or run control validation.
    const state = bi?.client?.combat;
    const self = state?.actors?.[state.selfObjectId];
    if (!self) return;
    syncTargetLockBar(bi, state, self, now);
    if (npcFireBtn) {
      const curNow = bi.current?.(now);
      const spNow = entPos(self, now);
      const hasNpc = !!(curNow && spNow && pickNpcTarget(bi, curNow, now, spNow, resolveBasicRange(bi, curNow, now)));
      npcFireBtn.classList.toggle('is-empty', !hasNpc);
    }
    const hp = Math.max(0, Math.round(self.hp ?? 0));
    const maxHp = Math.max(1, Math.round(self.maxHp ?? self.hp ?? 1));
    const value = `${hp}/${maxHp}`;
    if (hpTextEl.textContent !== value) {
      hpTextEl.textContent = value;
      hpTextEl.parentElement.style.setProperty('--bb-lost', (1 - Math.min(1, hp / maxHp)) * 72 + '%');
    }
  }

  let nextRefresh = 0;
  function tick(now) {
    const refresh = now >= nextRefresh;
    if (refresh) {
      nextRefresh = now + 90;
      syncVisibility();
      if (mobileEnabled) {
        injectMobileSettingsPanel();
        if (hudRoot?.hidden) syncMobileMenus(now);
      }
      syncLayout();
    }
    if (hudRoot && !hudRoot.hidden) {
      if (autoResolution && mobileEnabled && !document.hidden) updateResolution(now);
      else sampleStart = 0;
      drawAimOverlay(now);
      syncLiveStats(now, refresh);
    } else {
      sampleStart = 0;
    }
    requestAnimationFrame(tick);
  }

  function boot() {
    installMobileAntiZoom();
    buildHud();
    applyMobileScales();
    applyCustomLayout();
    if (mobileEnabled) {
      const locked = !!localStorage.getItem('bb-graphics-quality-locked');
      if (autoResolution) applyMobileGfxMode('auto', { lock: locked });
      else if (gfxResScale > 0 && gfxResScale <= 1) document.documentElement.dataset.bbLowGfx = '1';
      injectMobileSettingsPanel();
    }
    requestAnimationFrame(tick);
  }
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', boot, { once: true });
  } else {
    boot();
  }
})();
