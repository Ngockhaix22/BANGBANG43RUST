/* BangBang 43 — Sky Kingdom Battle Loading Controller (v2)
 * - Dedicated 3D floating island background for ALL 22 PvP maps
 * - Silky-smooth progress interpolation (60 FPS) with running mini tank
 * - Subtle golden lightning arcs hugging ONLY the outer top/bottom edges of the bar
 */
(function () {
  if (window.__bbBattleLoadingInit) return;
  window.__bbBattleLoadingInit = true;

  const TIPS = [
    '💡 Mẹo: Kết nối ổn định sẽ giúp trận đấu mượt mà hơn nhé!',
    '💡 Mẹo: Ăn vật phẩm buff trên bản đồ giúp tăng tốc và sát thương cực mạnh!',
    '💡 Mẹo: Phối hợp cùng đồng đội chiếm cứ điểm để giành chiến thắng nhanh hơn!',
    '💡 Mẹo: Chọn đúng bảng tinh thể phù hợp với vai trò Tank của bạn!',
    '💡 Mẹo: Giữ phím Space để căn chuẩn góc bắn kỹ năng định hướng!'
  ];

  // Dedicated 3D island background per exact PvP map (all 22 maps, 15 unique Nano Banana islands, 0 missing files!)
  const MAP_BG_BY_KEY = {
    map1:   '/login_override/battle_loading/pvp_bg_map1.jpg',    // Lời Tiên Tri Maya
    map4:   '/login_override/battle_loading/pvp_bg_snow.jpg',    // Băng Thiên Tuyết Địa
    map7:   '/login_override/battle_loading/pvp_bg_map7.jpg',    // Việt Dã
    map9:   '/login_override/battle_loading/pvp_bg_desert.jpg',  // Cổ Mộ
    map10:  '/login_override/battle_loading/pvp_bg_map10.jpg',   // Trung Tâm Vận Chuyển
    map12:  '/login_override/battle_loading/pvp_bg_map12.jpg',   // Tinh Khoáng
    map14:  '/login_override/battle_loading/pvp_bg_map1.jpg',    // Di Tích Maya (Maya Temple island)
    map17:  '/login_override/battle_loading/pvp_bg_map17.jpg',   // Quán Ăn Vui Vẻ
    map18:  '/login_override/battle_loading/pvp_bg_desert.jpg',  // Vật Tổ (Desert/Canyon island)
    map19:  '/login_override/battle_loading/pvp_bg_scifi.jpg',   // Robo – Star Wars
    map20:  '/login_override/battle_loading/pvp_bg_map20.jpg',   // Dắt Bò
    map21:  '/login_override/battle_loading/pvp_bg_scifi.jpg',   // Điện Chớp Sấm Rền (Sci-Fi Citadel)
    map30:  '/login_override/battle_loading/pvp_bg_mine.jpg',    // Mỏ Khoáng Sụp Đổ
    map34:  '/login_override/battle_loading/pvp_bg_map34.jpg',   // Tiền Đồn Cực Địa
    map35:  '/login_override/battle_loading/pvp_bg_map35.jpg',   // Pháo Đài Không Gian
    map36:  '/login_override/battle_loading/pvp_bg_map36.jpg',   // Khu Mỏ Phóng Xạ
    map37:  '/login_override/battle_loading/pvp_bg_ruin.jpg',    // Quân Khu Tử Thần (Fortress City)
    map40:  '/login_override/battle_loading/pvp_bg_ruin.jpg',    // Thành Tận Thế
    map50:  '/login_override/battle_loading/pvp_bg_meadow.jpg',  // Thị Trấn Ánh Dương / Thảo Nguyên
    map70:  '/login_override/battle_loading/pvp_bg_map7.jpg',    // Hộ Tống Xe Bom (Rally Highway)
    map169: '/login_override/battle_loading/pvp_bg_snow.jpg',    // Cực Địa (Polar Snow)
    map170: '/login_override/battle_loading/pvp_bg_desert.jpg',  // Vùng Cát Lún (Desert)
  };

  function resolveMapBg(titleText, mapSrc) {
    const t = String(titleText || '').toLowerCase();
    const s = String(mapSrc || '').toLowerCase();
    const both = t + ' ' + s;
    if (/(việt dã|rally|stage7_)/.test(both)) return MAP_BG_BY_KEY.map7;
    if (/(tiên tri|lời tiên tri|stage1_)/.test(both)) return MAP_BG_BY_KEY.map1;
    if (/(di tích maya|stage14_)/.test(both)) return MAP_BG_BY_KEY.map14;
    if (/(băng thiên|tuyết địa|stage4_)/.test(both)) return MAP_BG_BY_KEY.map4;
    if (/(tiền đồn cực địa|stage34_)/.test(both)) return MAP_BG_BY_KEY.map34;
    if (/(cực địa|stage169_)/.test(both)) return MAP_BG_BY_KEY.map169;
    if (/(cổ mộ|ai cập|stage9_)/.test(both)) return MAP_BG_BY_KEY.map9;
    if (/(vận chuyển|hàng hóa|stage10_)/.test(both)) return MAP_BG_BY_KEY.map10;
    if (/(tinh khoáng|stage12_)/.test(both)) return MAP_BG_BY_KEY.map12;
    if (/(quán ăn|fast|stage17_)/.test(both)) return MAP_BG_BY_KEY.map17;
    if (/(vật tổ|hoang dã|stage18_)/.test(both)) return MAP_BG_BY_KEY.map18;
    if (/(star wars|robo|stage19_)/.test(both)) return MAP_BG_BY_KEY.map19;
    if (/(dắt bò|cow|stage20_)/.test(both)) return MAP_BG_BY_KEY.map20;
    if (/(điện chớp|sấm rền|stage21_)/.test(both)) return MAP_BG_BY_KEY.map21;
    if (/(mỏ khoáng sụp đổ|sụp đổ|stage30_)/.test(both)) return MAP_BG_BY_KEY.map30;
    if (/(pháo đài không gian|stage32_|stage35_)/.test(both)) return MAP_BG_BY_KEY.map35;
    if (/(phóng xạ|bức xạ|stage33_|stage36_)/.test(both)) return MAP_BG_BY_KEY.map36;
    if (/(quân khu tử thần|stage103_|stage37_)/.test(both)) return MAP_BG_BY_KEY.map37;
    if (/(tận thế|stage40_)/.test(both)) return MAP_BG_BY_KEY.map40;
    if (/(hộ tống|xe bom|stage70_)/.test(both)) return MAP_BG_BY_KEY.map70;
    if (/(cát lún|lưu sa|stage170_)/.test(both)) return MAP_BG_BY_KEY.map170;
    return MAP_BG_BY_KEY.map50;
  }

  /** Also used by the Ranked draft screen (m81401_rank_draft.js). */
  window.bbMapBackground = resolveMapBg;

  function cleanMapName(raw) {
    const s = String(raw || '').trim();
    if (!s) return 'Thảo Nguyên';
    return s.replace(/^Map:\s*/i, '');
  }

  // Generate a smooth jagged outer golden bolt strictly ABOVE (side=-1) or BELOW (side=+1) the bar rim
  function makeOuterBolt(x1, x2, rimY, side) {
    const pts = [];
    const segs = 6;
    for (let i = 0; i <= segs; i++) {
      const u = i / segs;
      const x = x1 + (x2 - x1) * u;
      // Arch smoothly outward in the middle and anchor cleanly onto the outer rim at both ends
      const arch = Math.sin(u * Math.PI);
      const jitter = (i === 0 || i === segs) ? 0 : (Math.random() - 0.35) * 10 * arch;
      const y = rimY + side * (2 + arch * 12 + Math.max(0, jitter));
      pts.push([x, y]);
    }
    return pts;
  }

  function drawOuterYellowLightning(ctx, w, h, pct, nowMs, state) {
    ctx.clearRect(0, 0, w, h);
    if (pct <= 2) return;

    const barLeft = 20;
    const barW = w - 40;
    const barTopRim = 29;     // outer top bezel of progress bar
    const barBotRim = h - 29; // outer bottom bezel of progress bar
    const barMidY = h / 2;
    const headX = barLeft + (barW * Math.max(0, Math.min(100, pct))) / 100;
    const filledW = headX - barLeft;

    // Refresh only 2 gentle outer golden arcs every ~140ms (smooth, subtle, never frantic!)
    if (nowMs - state.lastGen > 140) {
      state.lastGen = nowMs;
      state.bolts = [];
      if (filledW > 65) {
        // 1 gentle golden arc on the OUTER TOP rim (left-mid section, away from center text)
        const tx1 = barLeft + filledW * (0.14 + Math.random() * 0.22);
        const tx2 = Math.min(headX - 10, tx1 + 58 + Math.random() * 48);
        if (tx2 > tx1 + 30) {
          state.bolts.push({ pts: makeOuterBolt(tx1, tx2, barTopRim, -1), born: nowMs });
        }
        // 1 gentle golden arc on the OUTER BOTTOM rim (hugging outer underside)
        const bx1 = barLeft + filledW * (0.28 + Math.random() * 0.36);
        const bx2 = Math.min(headX + 6, bx1 + 54 + Math.random() * 44);
        if (bx2 > bx1 + 28) {
          state.bolts.push({ pts: makeOuterBolt(bx1, bx2, barBotRim, 1), born: nowMs });
        }
      }
    }

    // Draw subtle golden outer arcs with smooth fade envelope
    for (const b of state.bolts) {
      const age = (nowMs - b.born) / 140;
      const alpha = Math.max(0, Math.sin(Math.min(1, age) * Math.PI)) * 0.85;
      if (alpha <= 0.04) continue;

      ctx.save();
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      ctx.beginPath();
      b.pts.forEach(([x, y], idx) => (idx === 0 ? ctx.moveTo(x, y) : ctx.lineTo(x, y)));

      // Soft warm golden outer glow
      ctx.strokeStyle = `rgba(255, 205, 45, ${alpha * 0.7})`;
      ctx.lineWidth = 4.2;
      ctx.shadowColor = '#ffd000';
      ctx.shadowBlur = 9;
      ctx.stroke();

      // Crisp pale-gold core
      ctx.strokeStyle = `rgba(255, 250, 210, ${alpha})`;
      ctx.lineWidth = 1.6;
      ctx.shadowBlur = 3;
      ctx.stroke();
      ctx.restore();
    }

    // Soft bright golden-white flare right at the progress tip
    const pulse = 0.86 + 0.14 * Math.sin(nowMs * 0.008);
    const grad = ctx.createRadialGradient(headX, barMidY, 1, headX, barMidY, 22 * pulse);
    grad.addColorStop(0, 'rgba(255, 255, 245, 0.96)');
    grad.addColorStop(0.45, 'rgba(255, 220, 75, 0.65)');
    grad.addColorStop(1, 'rgba(255, 170, 0, 0)');
    ctx.fillStyle = grad;
    ctx.beginPath();
    ctx.arc(headX, barMidY, 22 * pulse, 0, Math.PI * 2);
    ctx.fill();
  }

  const avatarCache = new Map();
  let avatarFetchPending = false;

  function chibiFallbackFor(idNum, slot) {
    const idx = ((Math.abs(Number(idNum) || (slot + 1)) % 10) + 1);
    return `/login_override/ready_accept/avatar_ready_${String(idx).padStart(2, '0')}.png`;
  }

  function applyAvatarImg(av, url) {
    if (!av || !url) return;
    if (av.dataset.bbAvUrl === url) return;
    av.dataset.bbAvUrl = url;
    av.innerHTML = `<img src="${url}" alt="" onerror="this.onerror=null;this.src='/login_override/ready_accept/avatar_ready_01.png'">`;
  }

  /** m81402_loading_info.js gets the avatars together with the pings. */
  window.bbSetLoadingAvatar = (accountId, url) => {
    if (!url || avatarCache.get(accountId) === url) return;
    avatarCache.set(accountId, url);
    applyAvatarImg(document.querySelector(`.m86-loading-player[data-account-id="${accountId}"] .bb-ld-avatar`), url);
  };

  function hydrateRealAvatars(root) {
    const missing = [];
    const cards = root.querySelectorAll('.m86-loading-player');
    cards.forEach((card, idx) => {
      const av = card.querySelector('.bb-ld-avatar');
      if (!av) return;
      const rawId = card.dataset.accountId || card.dataset.profileId || '';
      const idNum = Number(rawId) || 0;
      const slot = Number(card.dataset.bbSlot) || idx;
      if (idNum <= 0 || idNum >= 1900000000) {
        applyAvatarImg(av, chibiFallbackFor(idNum, slot));
        return;
      }
      if (avatarCache.has(idNum)) {
        applyAvatarImg(av, avatarCache.get(idNum) || chibiFallbackFor(idNum, slot));
      } else {
        missing.push(idNum);
      }
    });
    if (missing.length === 0 || avatarFetchPending) return;
    avatarFetchPending = true;
    const uniq = Array.from(new Set(missing));
    fetch('/api/player/avatars?ids=' + encodeURIComponent(uniq.join(',')), { credentials: 'same-origin' })
      .then((r) => (r.ok ? r.json() : null))
      .then((data) => {
        const map = (data && data.avatars) || {};
        for (const id of uniq) {
          if (map[String(id)]) avatarCache.set(id, map[String(id)]);
        }
        cards.forEach((card, idx) => {
          const idNum = Number(card.dataset.accountId || card.dataset.profileId || 0);
          if (idNum > 0 && idNum < 1900000000 && avatarCache.has(idNum)) {
            applyAvatarImg(card.querySelector('.bb-ld-avatar'), avatarCache.get(idNum));
          }
        });
      })
      .catch(() => {})   // asked again on the next pass
      .finally(() => {
        avatarFetchPending = false;
      });
  }

  function enhanceCards(root) {
    if (root.classList.contains('m86-loading-pve')) return;
    const camps = { 1: 0, 2: 0 };
    const cards = root.querySelectorAll('.m86-loading-player');
    cards.forEach((card) => {
      const camp = card.dataset.camp === '2' ? 2 : 1;
      const slot = camps[camp]++;
      card.dataset.bbSlot = String(slot);

      if (!card.querySelector('.bb-ld-tank-slot')) {
        for (const child of card.children) {
          if (
            !child.classList.contains('m8-art') &&
            !child.classList.contains('m81-loading-progress') &&
            !child.classList.contains('m8-load-percent') &&
            !child.classList.contains('m86-loading-name') &&
            !child.classList.contains('m86-loading-ping') &&
            !child.classList.contains('m86-loading-guild') &&
            !child.classList.contains('bb-mastery-badge') &&
            !child.classList.contains('bb-ld-avatar') &&
            !child.classList.contains('bb-ld-ptrack')
          ) {
            const w = parseFloat(child.style.width || '0');
            if (w >= 120) {
              child.classList.add('bb-ld-tank-slot');
              break;
            }
          }
        }
      }

      if (!card.querySelector('.bb-ld-ptrack')) {
        const track = document.createElement('div');
        track.className = 'bb-ld-ptrack';
        card.appendChild(track);
      }

      if (!card.querySelector('.bb-ld-avatar')) {
        const av = document.createElement('div');
        av.className = 'bb-ld-avatar';
        const rawId = Number(card.dataset.accountId || card.dataset.profileId || 0);
        applyAvatarImg(av, avatarCache.get(rawId) || chibiFallbackFor(rawId, slot));
        card.appendChild(av);
      }
    });
    hydrateRealAvatars(root);
  }

  const controllers = new WeakMap();
  function enhanceLoadingRoot(root) {
    if (!root || root.dataset.bbLdMounted === '1') return;
    root.dataset.bbLdMounted = '1';
    root.classList.add('bb-ld-enhanced');

    const header = document.createElement('div');
    header.className = 'bb-ld-header';
    header.innerHTML =
      '<span class="bb-ld-star-deco is-left"></span>' +
      '<div class="bb-ld-header-title">Đang vào trận...</div>' +
      '<div class="bb-ld-header-map">Map: Thảo Nguyên</div>' +
      '<span class="bb-ld-star-deco is-right"></span>';
    root.appendChild(header);

    const vsWrap = document.createElement('div');
    vsWrap.className = 'bb-ld-vs-wrap';
    vsWrap.innerHTML = '<img class="bb-ld-vs-img" src="/login_override/battle_loading/vs_emblem.png" alt="VS">';
    root.appendChild(vsWrap);

    const bottom = document.createElement('div');
    bottom.className = 'bb-ld-bottom';
    const tip = TIPS[Math.floor(Math.random() * TIPS.length)];
    bottom.innerHTML =
      '<div class="bb-ld-track-outer">' +
        '<div class="bb-ld-track-clip"><div class="bb-ld-fill"></div></div>' +
        '<div class="bb-ld-pct-text">0%</div>' +
        '<canvas class="bb-ld-lightning-canvas" width="556" height="90"></canvas>' +
        '<div class="bb-ld-tank-runner"><img src="/login_override/battle_loading/mini_tank.png" alt=""></div>' +
        '<img class="bb-ld-star-mascot" src="/login_override/battle_loading/star_mascot.png" alt="">' +
      '</div>' +
      '<div class="bb-ld-tip">' + tip + '</div>';
    root.appendChild(bottom);

    const mapLabel = header.querySelector('.bb-ld-header-map');
    const fillEl = bottom.querySelector('.bb-ld-fill');
    const pctTextEl = bottom.querySelector('.bb-ld-pct-text');
    const tankEl = bottom.querySelector('.bb-ld-tank-runner');
    const canvas = bottom.querySelector('.bb-ld-lightning-canvas');
    const ctx = canvas.getContext('2d');

    let rafId = 0;
    let tick = 0;
    let displayPct = 0;
    let lastBg = '';
    const boltState = { lastGen: 0, bolts: [] };

    function readLivePercent() {
      const nativePct = root.querySelector('.m86-lh-pct');
      if (nativePct) {
        const m = String(nativePct.textContent || '').match(/(\d+)/);
        if (m) return Math.max(0, Math.min(100, Number(m[1])));
      }
      const nativeFill = root.querySelector('.m86-lh-fill');
      if (nativeFill && nativeFill.style.width) {
        const w = parseFloat(nativeFill.style.width);
        if (Number.isFinite(w)) return Math.max(0, Math.min(100, w));
      }
      return 0;
    }

    // Seamless 2-layer HD backdrop mounted directly INSIDE .m86-loading (first child, z-index 0)
    let fullBg = root.querySelector('.bb-ld-fullbg');
    if (!fullBg) {
      fullBg = document.createElement('div');
      fullBg.className = 'bb-ld-fullbg';
      fullBg.innerHTML = '<div class="bb-ld-fullbg-outer"></div><div class="bb-ld-fullbg-core"></div>';
      root.insertBefore(fullBg, root.firstChild);
    }
    const bgOuter = fullBg.querySelector('.bb-ld-fullbg-outer');
    const bgCore = fullBg.querySelector('.bb-ld-fullbg-core');

    function frame(nowMs) {
      rafId = 0;
      if (!root.isConnected || root.closest("[hidden]")) {
        return;
      }
      tick++;

      const titleEl = root.querySelector('.m86-loading-map-title');
      const mapImg = root.querySelector('.m81-loading-map');
      const rawTitle = titleEl ? titleEl.textContent : '';
      const cleanName = cleanMapName(rawTitle);
      if (mapLabel.textContent !== 'Map: ' + cleanName) {
        mapLabel.textContent = 'Map: ' + cleanName;
      }
      const bgUrl = resolveMapBg(rawTitle, mapImg ? mapImg.getAttribute('src') : '');
      if (lastBg !== bgUrl) {
        lastBg = bgUrl;
        if (bgOuter) bgOuter.style.setProperty('background-image', `url('${bgUrl}')`, 'important');
        if (bgCore) bgCore.style.setProperty('background-image', `url('${bgUrl}')`, 'important');
      }

      if (tick % 10 === 1) {
        enhanceCards(root);
      }

      // Silky 60fps easing toward real loading percent
      const targetPct = readLivePercent();
      displayPct += (targetPct - displayPct) * 0.14;
      if (Math.abs(targetPct - displayPct) < 0.15) displayPct = targetPct;

      const pctStr = displayPct.toFixed(2) + '%';
      fillEl.style.width = pctStr;
      tankEl.style.left = pctStr;
      pctTextEl.textContent = Math.round(displayPct) + '%';

      drawOuterYellowLightning(ctx, canvas.width, canvas.height, displayPct, nowMs, boltState);

      rafId = requestAnimationFrame(frame);
    }

    enhanceCards(root);
    controllers.set(root, () => {
      if (!root.isConnected || root.closest('[hidden]')) {
        if (rafId) cancelAnimationFrame(rafId);
        rafId = 0;
      } else if (!rafId) rafId = requestAnimationFrame(frame);
    });
  }

  function scan() {
    const el = document.querySelector('.m86-loading');
    if (!el) return;
    enhanceLoadingRoot(el);
    controllers.get(el)?.();
  }

  // Ignore text updates and HUD mutations outside the loading screen.
  const mo = new MutationObserver(records => {
    for (const record of records) {
      if (record.type === 'attributes') {
        if (record.target.matches('.m86-loading, .m8-shell') || record.target.querySelector('.m86-loading')) return scan();
      } else {
        for (const node of record.addedNodes) {
          if (node.nodeType === 1 && (node.matches('.m86-loading') || node.querySelector('.m86-loading'))) return scan();
        }
      }
    }
  });
  mo.observe(document.documentElement, {childList: true, subtree: true, attributeFilter: ['hidden']});
  if (document.readyState !== 'loading') scan();
  else document.addEventListener('DOMContentLoaded', scan);
})();
