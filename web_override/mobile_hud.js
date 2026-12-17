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

  // ── Mobile Preferences: Anti-Zoom, Fullscreen, Low-Graphics & Scale ──
  const LS_BATTLE_SCALE = 'bb_mob_battle_scale_v1';
  const LS_HUD_SCALE = 'bb_mob_hud_scale_v1';
  const LS_GFX_RES = 'bb_gfx_res_scale_v1';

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
    if (!step) return;
    stableWindows = 0;
    const next = Number(Math.min(1, Math.max(0.6, gfxResScale + step)).toFixed(2));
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
      gfxResScale = autoResolution ? 0.82 : 0.72;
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
  const introKey = 'bb_mobile_intro_v1';
  let installPrompt, mobileDialog;
  let showIntro = mobileEnabled && !localStorage.getItem(introKey);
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
      standalone ? 'Bạn đang mở game từ màn hình chính.' : 'Xoay ngang điện thoại để nhìn rõ chiến trường và dễ thao tác hơn.';
    mobileDialog.showModal();
    showIntro = false;
    try { localStorage.setItem(introKey, '1'); } catch {}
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
    if (showIntro && (screenName === 'login' || screenName === 'lobby') && !isStandalonePwa()) openMobileOptions();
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
      const footer = stage?.querySelector('.m8-footer');
      const key = [viewport, stageScale].join('/');
      if (footer && footer.dataset.bbFit !== key) {
        footer.dataset.bbFit = key;
        const space = innerWidth - safeLeft - safeRight - Math.ceil(464 * stageScale);
        const compact = space < 468;
        footer.dataset.compact = String(compact);
        stage.style.setProperty('--bb-chat-lift', (safeBottom + (space < 288 ? 92 : 0)) / stageScale + 'px');
        footer.style.setProperty('--bb-dock-width', Math.min(compact ? 440 : 690,
          space < 288 ? innerWidth - safeLeft - safeRight : space) + 'px');
        for (const btn of footer.querySelectorAll('.fvn-dock-btn')) {
          if (!btn.hasAttribute('aria-label')) btn.setAttribute('aria-label', btn.title);
        }
        footer.style.setProperty('--bb-inverse', String(1 / stageScale));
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

  function injectMobileSettingsPanel() {
    if (!mobileEnabled) return;
    const gfxPanel = document.querySelector('.m85-gfx-panel');
    if (!gfxPanel || gfxPanel.querySelector('.bb-mob-settings-box')) return;

    const box = document.createElement('div');
    box.className = 'bb-mob-settings-box';
    const mode = currentGfxMode();
    const bPct = Math.round(battleScale * 100);
    const hPct = Math.round(hudScale * 100);

    box.innerHTML = `
      <div class="bb-mob-settings-head">
        <span>📱 Tối ưu &amp; Thu phóng Mobile</span>
        <button type="button" data-bb-display class="bb-mob-pill-btn">⛶ Màn hình</button>
      </div>
      <div class="bb-mob-settings-grid">
        <div class="bb-mob-gfx-row">
          <button type="button" class="bb-mob-pill-btn ${mode === 'auto' ? 'is-active' : ''}" data-mgfx="auto">Tự động · 60 FPS</button>
          <button type="button" class="bb-mob-pill-btn ${mode === 'ultra' ? 'is-active' : ''}" data-mgfx="ultra">⚡ Siêu mượt (0.72x)</button>
          <button type="button" class="bb-mob-pill-btn ${mode === 'low' ? 'is-active' : ''}" data-mgfx="low">🔋 Thấp (1x)</button>
          <button type="button" class="bb-mob-pill-btn ${mode === 'high' ? 'is-active' : ''}" data-mgfx="high">✨ Cao</button>
        </div>
        <div class="bb-mob-slider-row">
          <label for="bb-mob-bscale">🔍 Scale tầm nhìn trận:</label>
          <input id="bb-mob-bscale" type="range" min="65" max="125" step="5" value="${bPct}">
          <output id="bb-mob-bscale-val">${bPct}%</output>
        </div>
        <div class="bb-mob-slider-row">
          <label for="bb-mob-hscale">🎮 Scale nút điều khiển:</label>
          <input id="bb-mob-hscale" type="range" min="70" max="130" step="5" value="${hPct}">
          <output id="bb-mob-hscale-val">${hPct}%</output>
        </div>
        <div class="bb-mob-actions-row">
          <button type="button" class="is-ghost" id="bb-mob-set-reset">↺ Đặt lại Scale về 100%</button>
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
              ? 'Đã bật đồ họa Thấp (DPR 1x, tắt hiệu ứng nặng)!'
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

    box.querySelector('#bb-mob-set-reset').addEventListener('click', () => {
      battleScale = 1.0;
      hudScale = 1.0;
      try {
        localStorage.removeItem(LS_BATTLE_SCALE);
        localStorage.removeItem(LS_HUD_SCALE);
      } catch (_e) {}
      bSlider.value = '100';
      bOut.textContent = '100%';
      hSlider.value = '100';
      hOut.textContent = '100%';
      applyMobileScales();
      showMobileToast('Đã đặt lại thu phóng Mobile về 100%!', 2000);
    });

    gfxPanel.appendChild(box);
  }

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
  let lastAngle = 0;
  let visualPosFn = null;
  let canCastOnSelfFn = null;

  // Track active mobile pointers so BattleInput never drops active state on multi-touch HUD taps
  let joyPtr = null;
  let firePtr = null;
  let select = { ENEMY: 2, TEAMMATE: 1 };
  let firingHeld = false;
  const fireDrag = { active: false, dx: 1, dy: 0, startX: 0, startY: 0 };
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
    range: 280,
    skill: null,
    mode: 'point',
    selfOnly: false,
    color: '#3ec8ff',
    cancelled: false,
  };

  function hasActiveTouchControl() {
    return joyPtr !== null || firePtr !== null || firingHeld || skillAim.active;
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

  async function hookBattleInput() {
    try {
      const [{ BattleInput }, combatMod, contractMod] = await Promise.all([
        import(resolveGameMod('./battle_input.js')),
        import(resolveGameMod('./combat_state.js')).catch(() => ({})),
        import(resolveGameMod('./m6_control_contract.js')).catch(() => ({})),
      ]);
      if (typeof combatMod?.visualPosition === 'function') visualPosFn = combatMod.visualPosition;
      if (typeof contractMod?.canCastOnSelf === 'function') canCastOnSelfFn = contractMod.canCastOnSelf;

      if (contractMod.SELECT) select = contractMod.SELECT;
      const proto = BattleInput.prototype;
      const tick = proto.tick;
      const direction = proto.direction;
      const releaseAll = proto.releaseAll;

      proto.releaseAll = function (reason = 'released') {
        // Prevent touching mobile HUD buttons (outside canvas) from deactivating battle input!
        if (
          this === liveInput &&
          reason === 'focus' &&
          !hudRoot?.hidden &&
          hasActiveTouchControl() &&
          document.hasFocus() &&
          !document.hidden &&
          !document.activeElement?.matches('input,textarea,[contenteditable=true]')
        ) {
          return;
        }
        return releaseAll.call(this, reason);
      };

      proto.tick = function (...args) {
        liveInput = this;
        const now = args[0] ?? performance.now();
        if (
          !this.active &&
          (this.lastReason === 'focus' || this.lastReason === 'pointer') &&
          hasActiveTouchControl() &&
          !hudRoot?.hidden &&
          document.hasFocus() &&
          !document.hidden &&
          !document.activeElement?.matches('input,textarea,[contenteditable=true]')
        ) {
          this.activate(now);
        }
        return tick.apply(this, args);
      };

      proto.direction = function () {
        return this === liveInput && this.active && joyDirection !== 8 && !hudRoot?.hidden
          ? joyDirection
          : direction.call(this);
      };
    } catch (err) {
      console.warn('[MobileHUD] Hook BattleInput fallback:', err);
    }
  }
  hookBattleInput();

  let mapFrame, mapRect;
  let lastBattleView = null;

  async function hookMinimap() {
    const [{ RoboWorld }, { BattleView }] = await Promise.all([
      import(resolveGameMod('./m7_robo_world.js')),
      import(resolveGameMod('./battle_view.js')),
    ]);
    const draw = RoboWorld.prototype.drawMinimap;
    const worldPoint = BattleView.prototype.worldPoint;

    BattleView.prototype.worldPoint = function (x, y) {
      lastBattleView = this;
      if (this.roboActive && hudRoot && !hudRoot.hidden) {
        const r = this.canvas.getBoundingClientRect();
        if (r.width && r.height) {
          x = r.left + ((x - r.left) * this.width) / r.width;
          y = r.top + ((y - r.top) * this.height) / r.height;
        }
      }
      return worldPoint.call(this, x, y);
    };

    RoboWorld.prototype.drawMinimap = function (...args) {
      lastBattleView = this.view || lastBattleView;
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
  }
  hookMinimap().catch((err) => console.warn('[MobileHUD] Minimap:', err));

  let toggleBtn, hudRoot, aimCanvas, aimCtx, cancelZone, hpTextEl;

  function activateControls(now = performance.now()) {
    if (!liveInput) return false;
    if (liveInput.active) return true;
    return liveInput.activate(now) === true;
  }

  // Use the native visibility, team and life checks. Never acquire scenery with basic fire.
  function pickMobileTarget(bi, cur, now, sp, range, limit = select.ENEMY, drag = null, skill = null) {
    let best = null, bestScore = Infinity;
    for (const ent of Object.values(cur.state.actors || {})) {
      if (!ent || ent.objectId === cur.self.objectId || !bi.targetAllowed(ent, cur, now, limit)) continue;
      const pos = entPos(ent, now);
      if (!pos) continue;
      const x = pos.x - sp.x, y = pos.y - sp.y;
      const dist = Math.hypot(x, y);
      if (dist > range) continue;
      let score = dist;
      if (drag) {
        const dot = (x * drag.dx + y * drag.dy) / (dist || 1);
        if (dot < 0.97) continue;
        score = Math.hypot(x - drag.dx * range * drag.mag, y - drag.dy * range * drag.mag);
      }
      if (score < bestScore) {
        bestScore = score;
        best = { x: pos.x, y: pos.y };
      }
    }
    // Native picking knows which NPCs are valid. Never pull a drag toward a wall.
    if (!best && skill && drag) {
      const cursor = rayPoint(cur, sp, drag.dx, drag.dy, range * drag.mag);
      const hit = bi.pickTarget(skill, cur, now, cursor);
      if (hit && hit.objectId !== cur.self.objectId) {
        const pos = entPos(hit, now);
        if (pos && Math.hypot(pos.x - sp.x, pos.y - sp.y) <= range &&
            Math.hypot(pos.x - cursor.x, pos.y - cursor.y) <= 42) return {x: pos.x, y: pos.y};
      }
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
    if (drag) return rayPoint(cur, sp, drag.dx, drag.dy, reach * (basic ? 1 : drag.mag));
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

  function fireBasic(now) {
    const bi = liveInput;
    if (!bi || now - lastFirePollAt < 45) return;
    if (!bi.active && !activateControls(now)) return;
    const cur = bi.current?.(now);
    if (!cur?.self) return;
    lastFirePollAt = now;
    // The native sender imposes these same limits. Skip target scans between shots.
    if (now < cur.state.fireReadyAt ||
        (bi.lastBasicRequestAt != null && now < bi.lastBasicRequestAt + cur.state.selfFireRate)) return;

    const range = resolveBasicRange(bi, cur, now);
    const sp = entPos(cur.self, now);
    if (!sp) return;
    const aim = pointAim(bi, cur, now, sp, range, fireDrag.active ? fireDrag : null, true);
    lastAngle = Math.atan2(aim.y - sp.y, aim.x - sp.x);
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
    const r = view.canvas.getBoundingClientRect();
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
  function drawAimOverlay(now) {
    if (!aimCanvas || !aimCtx) return;
    if (aimCanvas.width !== window.innerWidth || aimCanvas.height !== window.innerHeight) {
      aimCanvas.width = window.innerWidth;
      aimCanvas.height = window.innerHeight;
    }

    const isBasicDrag = fireDrag.active && !skillAim.active;
    if (aimDirty) aimCtx.clearRect(0, 0, aimCanvas.width, aimCanvas.height);
    aimDirty = (skillAim.active && !skillAim.selfOnly && skillAim.mag > 0) || isBasicDrag;
    if (!aimDirty) return;

    const bi = liveInput;
    const cur = bi?.current(now);
    const sp = entPos(cur?.self, now);
    if (!sp) return;
    const origin = selfScreenPoint(sp);
    const cx = origin.x;
    const cy = origin.y;
    const range = isBasicDrag ? resolveBasicRange(bi, cur, now) : skillAim.range;
    const screenRange = range * origin.pxPerWorld;
    const drag = isBasicDrag ? fireDrag : skillAim;
    const selected = !isBasicDrag && skillAim.mode === 'selected';
    const target = selected
      ? selectedAim(bi, cur, now, sp, range, skillAim.skill, drag)
      : pointAim(bi, cur, now, sp, range, drag, isBasicDrag);
    const pt = target || rayPoint(cur, sp, skillAim.dx, skillAim.dy, range * skillAim.mag);
    const tx = cx + (pt.x - sp.x) * origin.pxPerWorld;
    const ty = cy + (pt.y - sp.y) * origin.pxPerWorld;
    const cancelled = !isBasicDrag && (skillAim.cancelled || !target);
    const col = cancelled ? '#ff3b3b' : isBasicDrag ? '#ffb833' : skillAim.color;

    // The reticle is presentation only. Keep the actual cast point in world space.
    const radius = Math.max(12, Math.min(20, Math.min(aimCanvas.width, aimCanvas.height) * 0.037));
    const pad = radius + 3;
    const x = Math.max(pad, Math.min(aimCanvas.width - pad, tx));
    const y = Math.max(pad, Math.min(aimCanvas.height - pad, ty));
    const offscreen = x !== tx || y !== ty;
    const turn = Math.PI * 2;
    aimCtx.save();
    aimCtx.strokeStyle = col;
    aimCtx.lineWidth = 1;
    aimCtx.globalAlpha = 0.30;
    aimCtx.beginPath();
    aimCtx.arc(cx, cy, screenRange, 0, turn);
    aimCtx.stroke();

    // A fine, high-contrast ring marks the target without obscuring the battlefield.
    aimCtx.beginPath();
    aimCtx.arc(x, y, radius, 0, turn);
    aimCtx.globalAlpha = 0.13;
    aimCtx.fillStyle = col;
    aimCtx.fill();
    aimCtx.globalAlpha = 0.65;
    aimCtx.strokeStyle = '#10223b';
    aimCtx.lineWidth = 2.75;
    aimCtx.stroke();
    aimCtx.globalAlpha = 1;
    aimCtx.strokeStyle = cancelled ? '#ff6767' : '#fff';
    aimCtx.lineWidth = 1.4;
    aimCtx.stroke();

    aimCtx.strokeStyle = col;
    aimCtx.lineCap = 'round';
    aimCtx.lineWidth = 2;
    const count = offscreen ? 1 : 4;
    const heading = offscreen ? Math.atan2(ty - y, tx - x) : 0;
    const span = offscreen ? 0.66 : 0.23;
    for (let i = 0; i < count; i++) {
      const angle = heading + i * Math.PI / 2;
      aimCtx.beginPath();
      aimCtx.arc(x, y, radius + 2, angle - span, angle + span);
      aimCtx.stroke();
    }
    aimCtx.restore();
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
      <div class="bb-mob-cancel">✕ Hủy chiêu</div>

      <div class="bb-mob-joy" data-joy>
        <img class="bb-mob-joy-base" src="${U}joy_base.png" alt="">
        <img class="bb-mob-joy-knob" src="${U}joy_knob.png" alt="">
      </div>

      <div class="bb-mob-bl">
        <button type="button" class="bb-mob-chat" title="Chat trận">
          <img src="${U}btn_chat.png" alt="Chat">
        </button>
        <img class="bb-mob-logo" src="/login_override/out/hero_logo_bb43.png" alt="Bang Bang 43">
      </div>

      <div class="bb-mob-bc">
        <div class="bb-mob-hp">
          <img src="${U}hp_bar.png" alt="">
          <div class="bb-mob-hp-text">-- / --</div>
        </div>
      </div>

      <div class="bb-mob-combat">
        <button type="button" class="bb-mob-fire" title="Bắn thường (Chạm tự ngắm / Kéo để chỉnh hướng)">
          <img src="/login_override/mobile_hud/ui/btn_attack.png" alt="Bắn">
        </button>
      </div>
    `;
    document.body.appendChild(hudRoot);

    mapFrame = hudRoot.querySelector('.bb-mob-map');
    aimCanvas = hudRoot.querySelector('.bb-mob-aim-canvas');
    aimCtx = aimCanvas.getContext('2d');
    cancelZone = hudRoot.querySelector('.bb-mob-cancel');
    hpTextEl = hudRoot.querySelector('.bb-mob-hp-text');

    // 1. Virtual joystick with 8 native directions + smooth hysteresis
    const joyZone = hudRoot.querySelector('[data-joy]');
    const joyKnob = hudRoot.querySelector('.bb-mob-joy-knob');

    function updateJoy(clientX, clientY) {
      const r = joyZone.getBoundingClientRect();
      const cx = r.left + r.width / 2;
      const cy = r.top + r.height / 2;
      let vx = clientX - cx;
      let vy = clientY - cy;
      const MAX_R = r.width * 0.31;
      const dist = Math.hypot(vx, vy);
      if (dist > MAX_R) {
        vx = (vx / dist) * MAX_R;
        vy = (vy / dist) * MAX_R;
      }
      joyKnob.style.transform = `translate(calc(-50% + ${vx}px), calc(-50% + ${vy}px))`;
      if (dist > r.width * (joyDirection === 8 ? 0.08 : 0.04)) {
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
      joyKnob.style.transform = 'translate(-50%, -50%)';
      joyDirection = 8;
    };
    resetJoystick = () => endJoy(null);
    joyZone.addEventListener('pointerup', endJoy);
    joyZone.addEventListener('pointercancel', (e) => { e.stopPropagation(); endJoy(e); });
    joyZone.addEventListener('lostpointercapture', endJoy);

    // Global safety net: guarantee joystick & fire can NEVER stay stuck on multi-touch / edge-swipe / tab switch
    window.addEventListener('pointerup', (e) => {
      if (joyPtr !== null && e.pointerId === joyPtr) endJoy(e);
      if (firePtr !== null && e.pointerId === firePtr) endFire(e);
    }, { passive: true });
    window.addEventListener('pointercancel', (e) => {
      if (joyPtr !== null && e.pointerId === joyPtr) endJoy(e);
      if (firePtr !== null && e.pointerId === firePtr) endFire(e);
    }, { passive: true });
    const onGlobalTouchRelease = (e) => {
      if (e.touches && e.touches.length === 0) {
        if (joyPtr !== null || joyDirection !== 8) endJoy(null);
        if (firePtr !== null || firingHeld) endFire(null);
        if (skillAim.active) resetSkill();
      }
    };
    window.addEventListener('touchend', onGlobalTouchRelease, { passive: true });
    window.addEventListener('touchcancel', onGlobalTouchRelease, { passive: true });
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) {
        endJoy(null);
        endFire(null);
        resetSkill();
      }
    });

    // 2. Basic Attack Button (Tap/Hold = auto-aim nearest enemy; Drag = directional manual aim!)
    const fireBtn = hudRoot.querySelector('.bb-mob-fire');
    const updateFireDrag = (clientX, clientY) => {
      const vx = clientX - fireDrag.startX;
      const vy = clientY - fireDrag.startY;
      const dist = Math.hypot(vx, vy);
      if (dist > 16) {
        fireDrag.active = true;
        fireDrag.dx = vx / dist;
        fireDrag.dy = vy / dist;
      } else {
        fireDrag.active = false;
      }
    };
    fireBtn.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (firePtr !== null || !activateControls()) return;
      try { fireBtn.setPointerCapture(e.pointerId); } catch (_e) {}
      fireDrag.startX = e.clientX;
      fireDrag.startY = e.clientY;
      firePtr = e.pointerId;
      firingHeld = true;
      fireDrag.active = false;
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
      firePtr = null;
      firingHeld = false;
      fireDrag.active = false;
      fireBtn.classList.remove('is-firing');
    };
    fireBtn.addEventListener('pointerup', endFire);
    fireBtn.addEventListener('pointercancel', (e) => { e.stopPropagation(); endFire(e); });
    fireBtn.addEventListener('lostpointercapture', endFire);

    window.addEventListener('blur', () => {
      resetJoystick();
      endFire(null);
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
    if (!drag && skill && canCastOnSelfFn?.(skill)) return sp;
    return pickMobileTarget(bi, cur, now, sp, range, Number(skill?.iSelectLimit) || select.ENEMY, drag, skill);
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
    if (aim !== sp) lastAngle = Math.atan2(aim.y - sp.y, aim.x - sp.x);
    bi.aim = aim;
    bi.lastMapAim = { ...aim };
    bi.sendCast(slot, now, false, aim, aim === sp);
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
        if (btn.disabled || skillAim.active || !activateControls(now)) return;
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
        const size = btn.getBoundingClientRect().width;
        skillAim.deadZone = Math.max(6, size * 0.13);
        skillAim.radius = Math.max(48, Math.min(82, size * 1.22));
        skillAim.mode = mode;
        skillAim.selfOnly = selfOnly;
        skillAim.color = SLOT_COLORS[slot] || '#3ec8ff';
        skillAim.dx = Math.cos(lastAngle);
        skillAim.dy = Math.sin(lastAngle);
        skillAim.mag = 0;
        skillAim.cancelled = false;
        btn.classList.add('is-aiming');
        if (!selfOnly) cancelZone.classList.add('show');
      });

      const updateDrag = (e) => {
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
        skillAim.mag = Math.max(0, Math.min(1, (dist - dead) / (radius - dead)));
        if (skillAim.mag) {
          skillAim.dx = vx / dist;
          skillAim.dy = vy / dist;
        }
        const cz = cancelZone.getBoundingClientRect();
        const hot =
          !skillAim.selfOnly &&
          e.clientX >= cz.left - 4 &&
          e.clientX <= cz.right + 4 &&
          e.clientY >= cz.top - 4 &&
          e.clientY <= cz.bottom + 4;
        skillAim.cancelled = hot;
        cancelZone.classList.toggle('hot', hot);
      };
      btn.addEventListener('pointermove', (e) => {
        if (skillAim.btn !== btn || e.pointerId !== skillAim.pointerId) return;
        e.stopPropagation();
        updateDrag(e);
      });

      const endSkill = (e) => {
        if (skillAim.btn !== btn || e.pointerId !== skillAim.pointerId) return;
        e.stopPropagation();
        const slot = skillAim.slot;
        try {
          if (e.type !== 'pointerup' || hudRoot.hidden || btn.disabled ||
              Number(btn.dataset.slot) !== slot || !liveInput) return;
          updateDrag(e);
          if (!skillAim.cancelled) castSkillSmart(liveInput, slot, performance.now(), skillAim.mag ? skillAim : null);
        } finally {
          resetSkill();
        }
      };

      btn.addEventListener('pointerup', endSkill);
      btn.addEventListener('pointercancel', endSkill);
      btn.addEventListener('lostpointercapture', endSkill);
    });
  }

  function isBattleVisible() {
    const canvas = document.getElementById('battle-canvas');
    if (!canvas) return false;
    const r = canvas.getBoundingClientRect();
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
    if (hudRoot.hidden === showHud) hudRoot.hidden = !showHud;
    document.body.classList.toggle('bb-mobile-hud-active', inBattle && mobileEnabled);
    if (!showHud) {
      if (hudRoot.dataset.layout) {
        delete hudRoot.dataset.layout;
        resetSkill();
        resetJoystick();
      }
      firingHeld = false;
      firePtr = null;
      fireDrag.active = false;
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


  function syncLiveStats(now, refresh) {
    const bi = liveInput;
    if (bi && !bi.active && bi.lastReason !== 'focus' && bi.lastReason !== 'pointer' && joyDirection !== 8) {
      resetJoystick();
    }
    if (bi?.active) {
      if (firingHeld) fireBasic(now);
      if (!refresh) return;
      const cur = bi.current?.(now);
      if (cur?.self && hpTextEl) {
        const hp = Math.max(0, Math.round(cur.self.hp ?? 0));
        const maxHp = Math.max(1, Math.round(cur.self.maxHp ?? cur.self.hp ?? 1));
        const value = `${hp}/${maxHp}`;
        if (hpTextEl.textContent !== value) {
          hpTextEl.textContent = value;
          hpTextEl.parentElement.style.setProperty('--bb-lost', (1 - Math.min(1, hp / maxHp)) * 72 + '%');
        }
      }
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
