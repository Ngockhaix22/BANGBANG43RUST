/* Bang Bang 43 — Strict Anti-DevTools (F12) & Full Network Lockdown Guard
 * Runs synchronously at the very top of <head> BEFORE any game module loads.
 * Controlled server-side via window.__BB_ANTI_DEVTOOLS (BANGBANG_ANTIDEVTOOLS env, default ON).
 * On detection: immediately closes every active WebSocket, aborts active XHR/fetch,
 * blocks all future WS/fetch/XHR/EventSource/sendBeacon traffic to & from server,
 * and mounts a MutationObserver-protected lockdown overlay.
 */
(function () {
  'use strict';

  if (window.__bbAntiDevToolsInstalled) return;
  window.__bbAntiDevToolsInstalled = true;

  // Server-side kill switch (set BANGBANG_ANTIDEVTOOLS=0 on server to disable for dev)
  if (window.__BB_ANTI_DEVTOOLS === false) return;

  var triggered = false;
  var triggerReason = '';
  var dimConsecutiveHits = 0;
  var dbgConsecutiveHits = 0;
  var activeSockets = new Set();
  var activeXhrs = new Set();
  var activeAbortControllers = new Set();

  var NativeWS = window.WebSocket;
  var NativeFetch = typeof window.fetch === 'function' ? window.fetch.bind(window) : null;
  var NativeXHR = window.XMLHttpRequest;
  var NativeEventSource = window.EventSource;
  var NativeSendBeacon =
    typeof navigator !== 'undefined' && typeof navigator.sendBeacon === 'function'
      ? navigator.sendBeacon.bind(navigator)
      : null;

  function createStubSocket(url) {
    var stub = {
      url: String(url || ''),
      readyState: 3,
      bufferedAmount: 0,
      extensions: '',
      protocol: '',
      binaryType: 'arraybuffer',
      onopen: null,
      onmessage: null,
      onerror: null,
      onclose: null,
      send: function () {},
      close: function () {},
      addEventListener: function () {},
      removeEventListener: function () {},
      dispatchEvent: function () { return false; },
    };
    setTimeout(function () {
      try {
        if (typeof stub.onerror === 'function') stub.onerror(new Event('error'));
        if (typeof stub.onclose === 'function') {
          stub.onclose({ code: 4003, reason: 'DevTools blocked', wasClean: false });
        }
      } catch (_) {}
    }, 0);
    return stub;
  }

  // 1. Intercept WebSocket
  if (typeof NativeWS === 'function') {
    var GuardedWS = function (url, protocols) {
      if (triggered) return createStubSocket(url);
      var ws = protocols !== undefined ? new NativeWS(url, protocols) : new NativeWS(url);
      activeSockets.add(ws);
      var cleanup = function () { activeSockets.delete(ws); };
      ws.addEventListener('close', cleanup, { once: true });
      ws.addEventListener('error', cleanup, { once: true });
      return ws;
    };
    GuardedWS.prototype = NativeWS.prototype;
    GuardedWS.CONNECTING = 0;
    GuardedWS.OPEN = 1;
    GuardedWS.CLOSING = 2;
    GuardedWS.CLOSED = 3;
    window.WebSocket = GuardedWS;
  }

  // 2. Intercept fetch (blocks all HTTP API & asset traffic once triggered)
  if (NativeFetch) {
    window.fetch = function (input, init) {
      if (triggered) {
        return Promise.reject(new DOMException('Blocked by security guard', 'AbortError'));
      }
      var ctrl = typeof AbortController === 'function' ? new AbortController() : null;
      var nextInit = init ? Object.assign({}, init) : {};
      if (ctrl) {
        activeAbortControllers.add(ctrl);
        if (nextInit.signal && typeof AbortSignal !== 'undefined' && typeof AbortSignal.any === 'function') {
          nextInit.signal = AbortSignal.any([nextInit.signal, ctrl.signal]);
        } else if (!nextInit.signal) {
          nextInit.signal = ctrl.signal;
        }
      }
      var p = NativeFetch(input, nextInit);
      if (ctrl) {
        p.finally(function () { activeAbortControllers.delete(ctrl); });
      }
      return p;
    };
  }

  // 3. Intercept XMLHttpRequest
  if (typeof NativeXHR === 'function' && NativeXHR.prototype) {
    var origOpen = NativeXHR.prototype.open;
    var origSend = NativeXHR.prototype.send;
    NativeXHR.prototype.open = function () {
      if (triggered) {
        this.__bbBlocked = true;
        return;
      }
      this.__bbBlocked = false;
      return origOpen.apply(this, arguments);
    };
    NativeXHR.prototype.send = function () {
      if (triggered || this.__bbBlocked) {
        try { this.abort(); } catch (_) {}
        return;
      }
      var self = this;
      activeXhrs.add(self);
      var done = function () { activeXhrs.delete(self); };
      try {
        self.addEventListener('loadend', done, { once: true });
      } catch (_) {}
      return origSend.apply(this, arguments);
    };
  }

  // 4. Intercept EventSource & sendBeacon
  if (typeof NativeEventSource === 'function') {
    var GuardedES = function (url, cfg) {
      if (triggered) throw new DOMException('Blocked by security guard', 'SecurityError');
      return new NativeEventSource(url, cfg);
    };
    GuardedES.prototype = NativeEventSource.prototype;
    window.EventSource = GuardedES;
  }
  if (NativeSendBeacon) {
    try {
      navigator.sendBeacon = function (url, data) {
        if (triggered) return false;
        return NativeSendBeacon(url, data);
      };
    } catch (_) {}
  }

  // 5. Block DevTools keyboard shortcuts & context menu
  var isEditable = function (el) {
    return !!el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.isContentEditable);
  };
  document.addEventListener('contextmenu', function (e) {
    if (!isEditable(e.target)) {
      e.preventDefault();
      e.stopPropagation();
    }
  }, true);

  document.addEventListener('keydown', function (e) {
    var key = (e.key || '').toLowerCase();
    var ctrlOrMeta = e.ctrlKey || e.metaKey;
    var blocked =
      e.key === 'F12' || e.keyCode === 123 ||
      (ctrlOrMeta && e.shiftKey && (key === 'i' || key === 'j' || key === 'c' || key === 'k')) ||
      (e.metaKey && e.altKey && (key === 'i' || key === 'j' || key === 'c' || key === 'u')) ||
      (ctrlOrMeta && (key === 'u' || key === 's'));
    if (blocked) {
      e.preventDefault();
      e.stopImmediatePropagation();
      return false;
    }
  }, true);

  // 6. Lockdown overlay + MutationObserver protection
  var observerInstalled = false;
  function mountOverlay() {
    if (!document.body) return;
    if (document.getElementById('bb-devtools-popup')) return;

    var overlay = document.createElement('div');
    overlay.id = 'bb-devtools-popup';
    overlay.setAttribute('role', 'alertdialog');
    overlay.setAttribute('aria-modal', 'true');
    overlay.dataset.reason = triggerReason || 'devtools';
    overlay.style.cssText = [
      'position:fixed', 'inset:0', 'z-index:2147483647',
      'background:rgba(4,10,24,0.96)', 'backdrop-filter:blur(10px)',
      'display:flex', 'align-items:center', 'justify-content:center',
      'font-family:"Segoe UI",Tahoma,Arial,sans-serif', 'color:#eef6ff',
      'padding:20px', 'box-sizing:border-box',
    ].join(';');

    var card = document.createElement('div');
    card.style.cssText = [
      'max-width:460px', 'width:100%', 'padding:28px 26px', 'border-radius:18px',
      'background:linear-gradient(180deg,#11274a 0%,#09162d 100%)',
      'border:2px solid #5bc8ff', 'box-shadow:0 20px 50px rgba(0,0,0,0.7)',
      'text-align:center',
    ].join(';');

    var title = document.createElement('h2');
    title.textContent = 'Phát hiện công cụ nhà phát triển (F12)';
    title.style.cssText = 'margin:0 0 12px;font-size:20px;font-weight:900;color:#ffe264;';

    var desc = document.createElement('p');
    desc.textContent =
      'Toàn bộ kết nối gửi/nhận với máy chủ Bang Bang 43 đã bị ngắt để bảo vệ trò chơi. Vui lòng đóng DevTools (F12) rồi bấm tải lại trang.';
    desc.style.cssText = 'margin:0 0 20px;font-size:14.5px;line-height:1.55;color:#d6ecff;';

    var btn = document.createElement('button');
    btn.type = 'button';
    btn.textContent = 'Tải lại trang';
    btn.style.cssText = [
      'padding:10px 28px', 'border-radius:999px', 'border:2px solid #d4ff96',
      'background:linear-gradient(180deg,#68e032 0%,#249e14 100%)',
      'color:#ffffff', 'font-size:15px', 'font-weight:800', 'cursor:pointer',
      'box-shadow:0 4px 14px rgba(16,120,16,0.45)',
    ].join(';');
    btn.onclick = function () { location.reload(); };

    card.append(title, desc, btn);
    overlay.append(card);
    document.body.appendChild(overlay);

    if (!observerInstalled && typeof MutationObserver === 'function') {
      observerInstalled = true;
      var mo = new MutationObserver(function () {
        if (triggered && !document.getElementById('bb-devtools-popup')) {
          mountOverlay();
        }
      });
      mo.observe(document.documentElement, { childList: true, subtree: true });
    }
  }

  function trip(reason) {
    if (triggered) {
      mountOverlay();
      return;
    }
    triggered = true;
    triggerReason = String(reason || 'devtools');

    // Sever every active WebSocket, XHR, and in-flight fetch immediately
    activeSockets.forEach(function (ws) {
      try { ws.close(4003, 'DevTools detected'); } catch (_) {}
    });
    activeSockets.clear();

    activeXhrs.forEach(function (xhr) {
      try { xhr.abort(); } catch (_) {}
    });
    activeXhrs.clear();

    activeAbortControllers.forEach(function (ctrl) {
      try { ctrl.abort(); } catch (_) {}
    });
    activeAbortControllers.clear();

    // Permanently lock WebSocket & fetch
    var BlockedWS = function (url) { return createStubSocket(url); };
    BlockedWS.CONNECTING = 0;
    BlockedWS.OPEN = 1;
    BlockedWS.CLOSING = 2;
    BlockedWS.CLOSED = 3;
    window.WebSocket = BlockedWS;
    window.fetch = function () {
      return Promise.reject(new DOMException('Blocked by security guard', 'AbortError'));
    };

    if (document.body) {
      mountOverlay();
    } else {
      document.addEventListener('DOMContentLoaded', mountOverlay, { once: true });
    }
  }

  // Detector 1: native console.log getter trap (catches DevTools opened before page load)
  function checkConsoleTrap() {
    var detected = false;
    try {
      if (typeof console === 'undefined' || typeof console.log !== 'function') return false;
      var fnStr = Function.prototype.toString.call(console.log);
      if (fnStr.indexOf('[native code]') === -1) return false;
      var bait = new Image();
      Object.defineProperty(bait, 'id', {
        configurable: true,
        get: function () {
          detected = true;
          return '';
        },
      });
      console.log('%c', bait);
      if (typeof console.clear === 'function') console.clear();
    } catch (_) {}
    return detected;
  }

  // Detector 2: debugger timing trap (requires visible tab + clear pause or 2 consecutive stalls)
  function checkDebuggerTiming() {
    try {
      if (document.visibilityState && document.visibilityState !== 'visible') {
        dbgConsecutiveHits = 0;
        return false;
      }
      // Mobile/touch browsers do not expose desktop F12 DevTools; GC/decode stalls >500ms must not false-trip!
      var ua = (typeof navigator !== 'undefined' && navigator.userAgent) || '';
      if (
        (window.matchMedia && window.matchMedia('(pointer: coarse)').matches) ||
        /Android|iPhone|iPad|iPod|Mobile/i.test(ua) ||
        (/Macintosh/i.test(ua) && (navigator.maxTouchPoints || 0) > 1)
      ) {
        dbgConsecutiveHits = 0;
        return false;
      }
      var t0 = performance.now();
      (Function('debugger'))();
      var dt = performance.now() - t0;
      if (dt > 500) return true;
      if (dt > 160) {
        dbgConsecutiveHits += 1;
        return dbgConsecutiveHits >= 2;
      }
      dbgConsecutiveHits = 0;
      return false;
    } catch (_) {
      return false;
    }
  }

  // Detector 3: Zoom-invariant docked DevTools dimension ratio check
  function checkWindowDimensions() {
    try {
      if (document.visibilityState && document.visibilityState !== 'visible') {
        dimConsecutiveHits = 0;
        return false;
      }
      var ow = window.outerWidth || 0;
      var oh = window.outerHeight || 0;
      var iw = window.innerWidth || 0;
      var ih = window.innerHeight || 0;
      if (ow < 900 || oh < 560 || iw <= 0 || ih <= 0) {
        dimConsecutiveHits = 0;
        return false;
      }
      if (
        (window.matchMedia && window.matchMedia('(pointer: coarse)').matches) ||
        (typeof navigator !== 'undefined' && (navigator.maxTouchPoints || 0) > 0) ||
        iw <= 960
      ) {
        dimConsecutiveHits = 0;
        return false;
      }
      var pinch = window.visualViewport && window.visualViewport.scale ? window.visualViewport.scale : 1;
      var effW = iw * pinch;
      var effH = ih * pinch;
      var widthRatio = ow / Math.max(1, effW);
      var heightRatio = oh / Math.max(1, effH);

      var estVerticalZoom = (oh - 110) / Math.max(1, effH);
      var sideDockPx = ow - effW * Math.max(0.25, estVerticalZoom);
      var sideDocked = (widthRatio / Math.max(0.01, heightRatio)) > 1.22 && sideDockPx > 280;

      var bottomChromePx = oh - effH * widthRatio;
      var bottomDocked = bottomChromePx > 340 && (heightRatio / Math.max(0.01, widthRatio)) > 1.38;

      if (sideDocked || bottomDocked) {
        dimConsecutiveHits += 1;
        return dimConsecutiveHits >= 2;
      }
      dimConsecutiveHits = 0;
      return false;
    } catch (_) {
      return false;
    }
  }

  function runChecks() {
    if (triggered) {
      mountOverlay();
      return;
    }
    if (checkConsoleTrap()) {
      trip('console_trap');
      return;
    }
    if (checkDebuggerTiming()) {
      trip('debugger_timing');
      return;
    }
    if (checkWindowDimensions()) {
      trip('window_dimensions');
      return;
    }
  }

  runChecks();
  setInterval(runChecks, 1000);
})();
