/* BangBang 43 — Ranked RP Gain/Loss End-Screen Controller */
(function () {
  if (window.__bbRankedRpInit) return;
  window.__bbRankedRpInit = true;

  const SEEN_KEY = 'bb_last_ranked_rp_ts';
  let lastCheckedAt = 0;

  function showRpToast(lm) {
    if (!lm || !lm.ts) return;
    const prevSeen = Number(sessionStorage.getItem(SEEN_KEY) || '0');
    if (lm.ts <= prevSeen) return;
    // Only show for matches finished within the last 90 seconds
    if (Date.now() - Number(lm.ts) > 90000) {
      sessionStorage.setItem(SEEN_KEY, String(lm.ts));
      return;
    }
    sessionStorage.setItem(SEEN_KEY, String(lm.ts));

    const existing = document.getElementById('bb-rank-rp-toast');
    if (existing) existing.remove();

    const delta = Number(lm.delta) || 0;
    const oldRp = Number(lm.old_rating) || 1000;
    const newRp = Number(lm.new_rating) || oldRp;
    const isWin = delta > 0 || lm.outcome === 'win';
    const isLoss = delta < 0 || lm.outcome === 'loss';
    const cls = isWin ? 'is-win' : (isLoss ? 'is-loss' : 'is-draw');
    const sign = delta > 0 ? '+' : '';
    const arrowSvg = isWin
      ? '<svg viewBox="0 0 24 24" fill="#ffffff"><path d="M12 2L4 12h5v10h6V12h5L12 2z"/></svg>'
      : (isLoss
          ? '<svg viewBox="0 0 24 24" fill="#ffffff"><path d="M12 22l8-10h-5V2H9v10H4l8 10z"/></svg>'
          : '<svg viewBox="0 0 24 24" fill="#ffffff"><path d="M4 10h16v4H4z"/></svg>');

    const tierText = lm.section_name || lm.tier_label || 'Xếp Hạng';
    const streak = Number(lm.win_streak) || 0;
    const pct = Math.max(4, Math.min(100, ((newRp % 200) / 200) * 100));

    const el = document.createElement('div');
    el.id = 'bb-rank-rp-toast';
    el.className = 'bb-rank-rp-toast ' + cls;
    el.innerHTML =
      `<div class="bb-rank-rp-crest">${arrowSvg}</div>` +
      `<div class="bb-rank-rp-body">` +
        `<div class="bb-rank-rp-top">` +
          `<span class="bb-rank-rp-delta">${sign}${delta} Điểm Xếp Hạng</span>` +
          `<span class="bb-rank-rp-tier">${tierText}</span>` +
        `</div>` +
        `<div class="bb-rank-rp-sub">` +
          `<span class="bb-rank-rp-counter">${oldRp} → <b>${newRp} RP</b></span>` +
          (streak >= 2 ? `<span class="bb-rank-rp-streak">🔥 Chuỗi ${streak} thắng</span>` : '') +
        `</div>` +
        `<div class="bb-rank-rp-bar"><div class="bb-rank-rp-bar-fill" style="width:${Math.max(4, ((oldRp % 200) / 200) * 100)}%"></div></div>` +
      `</div>` +
      `<button class="bb-rank-rp-close" title="Đóng">×</button>`;

    el.querySelector('.bb-rank-rp-close').onclick = () => el.remove();
    document.body.appendChild(el);

    requestAnimationFrame(() => {
      const fill = el.querySelector('.bb-rank-rp-bar-fill');
      if (fill) fill.style.width = pct.toFixed(1) + '%';
    });

    setTimeout(() => {
      if (el.isConnected) el.remove();
    }, 10000);
  }

  let wasInBattle = false;
  let hadResult = false;
  const RESULT_SELECTOR = '.m86-result, .m8-result, .battle-result, .m86-battle-end, .m81-end';

  // Cheap checks only: read the `hidden` property / class list, never layout
  // (offsetParent, getComputedStyle) so this never forces a reflow mid-battle.
  function isBattleActive() {
    if (document.body && document.body.classList.contains('bb-mobile-hud-active')) {
      return true;
    }
    const bp = document.getElementById('battle-panel');
    return !!(bp && !bp.hidden);
  }

  function hasResultOverlay() {
    const el = document.querySelector(RESULT_SELECTOR);
    return !!(el && !el.hidden);
  }

  function pollRankedDelta(force) {
    if (!force && isBattleActive() && !hasResultOverlay()) return;
    const now = Date.now();
    if (now - lastCheckedAt < 3500) return;
    lastCheckedAt = now;
    fetch('/crankstatus.php', { credentials: 'same-origin', cache: 'no-store' })
      .then((r) => (r.ok ? r.json() : null))
      .then((data) => {
        if (data && data.last_match) {
          showRpToast(data.last_match);
        }
      })
      .catch(() => {});
  }

  function evaluateBattleState() {
    const inBattle = isBattleActive();
    const showResult = hasResultOverlay();
    // Fire only on transitions: result overlay just appeared, or the battle just ended.
    if ((showResult && !hadResult) || (wasInBattle && !inBattle)) {
      pollRankedDelta(true);
    }
    hadResult = showResult;
    wasInBattle = inBattle;
  }

  // No page-wide MutationObserver and no 5s network polling: a 1s timer with two
  // property reads is enough to catch the battle-end overlay / leaving a battle.
  setInterval(evaluateBattleState, 1000);
  wasInBattle = isBattleActive();
  hadResult = hasResultOverlay();
  if (!wasInBattle) {
    pollRankedDelta(false);
  }
})();
