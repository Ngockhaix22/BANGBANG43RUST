// Upgrades [data-testid="rank-accept-modal"] with the Sky Kingdom UI matching the reference design.
// Preserves each player's REAL profile avatar (.m813-acc-av — whether <img>, <canvas>, or menuArt element),
// only falling back to chibi avatar_ready_01..10.png if no real avatar exists,
// shows green checkmark ONLY when .is-accepted is set, and displays the real live 15s countdown.
(() => {
  const BASE = '/login_override/ready_accept';
  const pad2 = (n) => (n < 10 ? '0' + n : '' + n);
  let scheduled = false;

  function hasRealAvatar(el) {
    if (!el) return false;
    if (el.tagName === 'IMG') {
      const s = el.getAttribute('src');
      return !!(s && s.trim() !== '');
    }
    // menuArt may render <canvas>, <div>, or <picture> for real game avatars
    return true;
  }

  function enhanceModal(modal) {
    if (!modal || modal.hidden) return;
    if (!modal.classList.contains('bb-ready-v2')) {
      modal.classList.add('bb-ready-v2');
    }
    if (modal.parentElement !== document.body && document.body) {
      document.body.appendChild(modal);
    }

    const frameImg = modal.querySelector('.m813-accept-frame-img');
    if (frameImg && !frameImg.dataset.bbV2) {
      frameImg.dataset.bbV2 = '1';
      frameImg.src = `${BASE}/frame_da_san_sang.png`;
    }

    // Move timer ring outside .m813-accept-body into .m813-accept-stage so it docks cleanly top-right
    const stage = modal.querySelector('.m813-accept-stage');
    const ringWrap = modal.querySelector('.m813-accept-ring-wrap');
    if (stage && ringWrap && ringWrap.parentElement !== stage) {
      stage.appendChild(ringWrap);
    }

    const slots = modal.querySelectorAll('.m813-accept-slot');
    slots.forEach((slot, idx) => {
      const num = idx + 1;
      slot.dataset.bbSlot = String(num);
      const avBox = slot.querySelector('.m813-acc-av-box');
      // Opponents stay anonymous until the loading screen (bots too, or they would stand out).
      if (avBox && slot.closest('.m813-accept-team.is-enemy')) {
        if (!avBox.querySelector('.bb-ready-secret')) {
          const secret = document.createElement('span');
          secret.className = 'bb-ready-secret';
          secret.textContent = '?';
          avBox.replaceChildren(secret);
        }
        if (!slot.querySelector('.bb-ready-num')) {
          const badge = document.createElement('span');
          badge.className = 'bb-ready-num';
          badge.textContent = String(num);
          const nameEl = document.createElement('span');
          nameEl.className = 'bb-ready-name';
          nameEl.textContent = `Đối thủ ${num - 5}`;
          slot.append(badge, nameEl);
        }
        return;
      }
      const origEl = avBox ? avBox.querySelector('.m813-acc-av') : null;
      if (avBox) {
        const fallbackSrc = `${BASE}/avatar_ready_${pad2((idx % 10) + 1)}.png?v=2`;
        if (hasRealAvatar(origEl)) {
          origEl.removeAttribute('data-bb-hidden');
          if (origEl.tagName === 'IMG' && !origEl.dataset.bbFallbackBound) {
            origEl.dataset.bbFallbackBound = '1';
            origEl.addEventListener('error', () => {
              if (origEl.src !== fallbackSrc) {
                origEl.src = fallbackSrc;
              }
            });
          }
          const extra = avBox.querySelector('.bb-ready-av-img');
          if (extra) extra.remove();
        } else {
          if (origEl) origEl.dataset.bbHidden = '1';
          if (!avBox.querySelector('.bb-ready-av-img')) {
            const img = document.createElement('img');
            img.className = 'bb-ready-av-img';
            img.src = fallbackSrc;
            img.alt = `Player${pad2(num)}`;
            img.draggable = false;
            avBox.appendChild(img);
          }
        }
      }
      if (!slot.querySelector('.bb-ready-num')) {
        const badge = document.createElement('span');
        badge.className = 'bb-ready-num';
        badge.textContent = String(num);
        slot.appendChild(badge);
      }
      if (!slot.querySelector('.bb-ready-name')) {
        const labelText =
          (origEl && (origEl.alt || origEl.getAttribute('aria-label') || origEl.title)) ||
          slot.getAttribute('title') ||
          `Player${pad2(num)}`;
        const nameEl = document.createElement('span');
        nameEl.className = 'bb-ready-name';
        nameEl.textContent = labelText;
        slot.appendChild(nameEl);
      }
    });
  }

  function run() {
    scheduled = false;
    const modal = document.querySelector('[data-testid="rank-accept-modal"]');
    if (!modal || modal.hidden) return;
    mo.disconnect();
    try {
      enhanceModal(modal);
    } finally {
      if (document.body) {
        mo.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'hidden', 'src'] });
      }
    }
  }

  const mo = new MutationObserver(() => {
    if (scheduled) return;
    scheduled = true;
    requestAnimationFrame(run);
  });

  function start() {
    if (!document.body) return;
    mo.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'hidden', 'src'] });
    run();
  }

  if (document.readyState === 'loading') {
    window.addEventListener('DOMContentLoaded', start, { once: true });
  } else {
    start();
  }
})();
