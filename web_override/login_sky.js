(() => {
  'use strict';

  const SVG_USER = '<svg viewBox="0 0 24 24" width="17" height="17" fill="currentColor"><path d="M12 12a4.5 4.5 0 1 0-4.5-4.5A4.5 4.5 0 0 0 12 12Zm0 2c-3.87 0-7.5 1.94-7.5 4.75V20a1 1 0 0 0 1 1h13a1 1 0 0 0 1-1v-1.25C19.5 15.94 15.87 14 12 14Z"/></svg>';
  const SVG_LOCK = '<svg viewBox="0 0 24 24" width="17" height="17" fill="currentColor"><path d="M17 9h-1V7a4 4 0 0 0-8 0v2H7a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-8a2 2 0 0 0-2-2Zm-7-2a2 2 0 0 1 4 0v2h-4V7Zm3 9.72V18a1 1 0 0 1-2 0v-1.28a2 2 0 1 1 2 0Z"/></svg>';
  const SVG_EYE = '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/></svg>';
  const SVG_EYE_OFF = '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.73 5.08A10.43 10.43 0 0 1 12 5c6.4 0 10 7 10 7a13.16 13.16 0 0 1-1.67 2.68"/><path d="M6.61 6.61A13.53 13.53 0 0 0 2 12s3.6 7 10 7a9.74 9.74 0 0 0 5.39-1.61"/><line x1="2" y1="2" x2="22" y2="22"/><path d="M9.88 9.88a3 3 0 1 0 4.24 4.24"/></svg>';
  const SVG_ROCKET = '<svg viewBox="0 0 24 24" width="19" height="19" fill="currentColor"><path d="M13.13 22.19L11.5 18.36C13.07 17.78 14.54 17 15.9 16.09L13.13 22.19M5.64 12.5L1.81 10.87L7.91 8.1C7 9.46 6.22 10.93 5.64 12.5M21.61 2.39C21.61 2.39 16.66 .269 11 5.93C8.81 8.12 7.5 10.53 6.65 12.64C6.37 13.39 6.56 14.21 7.11 14.77L9.24 16.89C9.79 17.45 10.61 17.63 11.36 17.35C13.5 16.53 15.88 15.19 18.07 13C23.73 7.34 21.61 2.39 21.61 2.39M14.54 9.46C13.76 8.68 13.76 7.41 14.54 6.63S16.59 5.85 17.37 6.63C18.14 7.41 18.15 8.68 17.37 9.46C16.59 10.24 15.32 10.24 14.54 9.46M8.88 16.53L7.47 15.12L8.88 16.53M6.24 22L9.88 18.36C9.54 18.27 9.21 18.12 8.91 17.91L4.83 22H6.24M2 22H3.41L8.18 17.24L6.76 15.83L2 20.59V22M2 19.17L6.09 15.09C5.88 14.79 5.73 14.47 5.64 14.12L2 17.76V19.17Z"/></svg>';

  function enhanceLogin(root) {
    if (!root || root.dataset.bbSkyEnhanced === '2') return;
    root.dataset.bbSkyEnhanced = '2';

    // 1. Replace top logo with ultra-crisp transparent logo
    const logo = root.querySelector('.fvn-portal-logo');
    if (logo) {
      logo.src = '/login_override/out/hero_logo_bb43.png';
    }

    // 2. Title with crisp star PNGs from /out/
    root.querySelectorAll('.fvn-card-title').forEach((title) => {
      if (title.dataset.bbStarred === '1') return;
      title.dataset.bbStarred = '1';
      const label = title.textContent.trim();
      title.innerHTML = `<img class="bb-title-star" src="/login_override/out/21_icon_star.png" alt=""><span>${label}</span><img class="bb-title-star" src="/login_override/out/21_icon_star.png" alt="">`;
    });

    // 3. Clean inline SVG input icons (zero text overlap!)
    root.querySelectorAll('.fvn-input-icon').forEach((ic) => {
      if (ic.classList.contains('is-user')) ic.innerHTML = SVG_USER;
      else if (ic.classList.contains('is-lock')) ic.innerHTML = SVG_LOCK;
    });

    // 4. Clean password eye SVG toggle
    root.querySelectorAll('.fvn-pw-toggle').forEach((btn) => {
      const wrap = btn.closest('.fvn-input-wrap');
      const inp = wrap?.querySelector('input');
      const syncEye = () => {
        btn.innerHTML = inp && inp.type === 'text' ? SVG_EYE : SVG_EYE_OFF;
        btn.setAttribute('aria-label', inp && inp.type === 'text' ? 'Ẩn mật khẩu' : 'Hiện mật khẩu');
      };
      syncEye();
      btn.addEventListener('click', () => setTimeout(syncEye, 0));
    });

    // 5. Placeholders & glossy login button with white rocket SVG
    const userIn = root.querySelector('input[data-testid="m8-username"]');
    if (userIn) userIn.placeholder = 'ID / Tài khoản';
    const passIn = root.querySelector('input[data-testid="m8-password"]');
    if (passIn) passIn.placeholder = 'Mật khẩu';

    const loginBtn = root.querySelector('button[data-testid="m8-login"]');
    if (loginBtn) {
      loginBtn.innerHTML = `${SVG_ROCKET}<span>Đăng nhập</span>`;
    }
    const regBtn = root.querySelector('.fvn-btn-secondary');
    if (regBtn && regBtn.textContent.trim() === 'Đăng ký') {
      regBtn.innerHTML = '<span>Đăng ký tài khoản</span><span>›</span>';
    }

    // 6. Remember row + "Quên mật khẩu?"
    const rememberRow = root.querySelector('.fvn-remember-row');
    if (rememberRow && !rememberRow.querySelector('.bb-forgot-link')) {
      const box = rememberRow.querySelector('input[type="checkbox"]');
      const span = rememberRow.querySelector('span');
      if (span) span.textContent = 'Ghi nhớ tài khoản';
      const left = document.createElement('span');
      left.className = 'bb-remember-left';
      if (box) left.appendChild(box);
      if (span) left.appendChild(span);
      const forgot = document.createElement('a');
      forgot.className = 'bb-forgot-link';
      forgot.href = '#';
      forgot.textContent = 'Quên mật khẩu?';
      forgot.onclick = (e) => {
        e.preventDefault();
        showModal(
          'Hỗ trợ khôi phục tài khoản',
          'Vui lòng liên hệ Admin trên Discord hoặc Fanpage cộng đồng Bang Bang 43 để được đặt lại mật khẩu nhanh nhất.'
        );
      };
      rememberRow.innerHTML = '';
      rememberRow.append(left, forgot);
    }

    // 7. Floating mascot & rocket decor + crisp Chibi Tank Heroes left & right
    if (!root.querySelector('.bb-sky-decor')) {
      const chick = document.createElement('img');
      chick.src = '/login_override/out/02_mascot_chick.png';
      chick.alt = '';
      chick.className = 'bb-sky-decor is-chick';
      const rocket = document.createElement('img');
      rocket.src = '/login_override/out/07_rocket_small.png';
      rocket.alt = '';
      rocket.className = 'bb-sky-decor is-rocket';
      root.append(chick, rocket);
    }
    if (!root.querySelector('.bb-sky-hero')) {
      const boy = document.createElement('img');
      boy.src = '/login_override/out/hero_boy_tank.png';
      boy.alt = '';
      boy.className = 'bb-sky-hero is-boy';
      const girl = document.createElement('img');
      girl.src = '/login_override/out/hero_girl_tank.png';
      girl.alt = '';
      girl.className = 'bb-sky-hero is-girl';
      root.append(boy, girl);
    }

    // 8. 3 Crisp PNG CTA buttons from /out/ underneath the card
    const canvas = root.querySelector('.fvn-portal-canvas');
    if (canvas && !canvas.querySelector('.bb-sky-cta-row')) {
      const discordHref = root.querySelector('a[data-testid="m8-social-discord"]')?.href || 'https://discord.gg/4USNuXh5R';
      const ctaRow = document.createElement('div');
      ctaRow.className = 'bb-sky-cta-row';
      ctaRow.innerHTML = `
        <a class="bb-sky-img-btn" href="/downloads/BangBang43-Setup.exe" download="BangBang43-Setup.exe" id="bb-sky-download" title="Tải Client PC Windows (1.7 MB)">
          <img src="/login_override/out/09_btn_tai_client.png" alt="Tải Client">
        </a>
        <a class="bb-sky-img-btn" href="${discordHref}" target="_blank" rel="noopener noreferrer" title="Tham gia Discord">
          <img src="/login_override/out/11_btn_discord.png" alt="Tham gia Discord">
        </a>
        <a class="bb-sky-img-btn" href="https://www.facebook.com/profile.php?id=61597325213662" target="_blank" rel="noopener noreferrer" data-testid="m8-social-fanpage" title="Tham gia Fanpage">
          <img src="/login_override/out/16_btn_fanpage.png?v=1" alt="Tham gia Fanpage">
        </a>
      `;
      canvas.appendChild(ctaRow);
    }

    // 9. Bottom Bar with /out/ assets
    if (!root.querySelector('.bb-sky-bottom')) {
      const bar = document.createElement('div');
      bar.className = 'bb-sky-bottom';
      bar.innerHTML = `
        <button type="button" class="bb-sky-notice-img" id="bb-sky-notice" title="Thông báo">
          <img src="/login_override/out/10_banner_thongbao.png" alt="Thông báo">
        </button>
        <div class="bb-sky-tagline-wrap">
          <div class="bb-sky-tagline">— Cùng Bang Bang 43 - Chiến hết mình! —</div>
          <img class="bb-sky-tagline-star" src="/login_override/out/03_star_small_top.png" alt="">
        </div>
        <div class="bb-sky-tools">
          <button type="button" class="bb-sky-icon-img" id="bb-sky-settings" title="Cài đặt">
            <img src="/login_override/out/12_icon_settings.png" alt="Cài đặt">
          </button>
          <button type="button" class="bb-sky-icon-img" id="bb-sky-sound" title="Âm thanh">
            <img src="/login_override/out/13_icon_sound.png" alt="Âm thanh">
          </button>
          <button type="button" class="bb-sky-icon-img" id="bb-sky-fs" title="Toàn màn hình">
            <img src="/login_override/out/14_icon_fullscreen.png" alt="Toàn màn hình">
          </button>
        </div>
      `;
      root.appendChild(bar);

      bar.querySelector('#bb-sky-notice').onclick = () => {
        showModal(
          'Thông báo Bang Bang 43',
          'Chào mừng bạn đến với Bang Bang 43 Rust Engine! Hỗ trợ Đấu So Tài, Đấu Rank theo bậc trình độ, Trợ Thủ, Đầu Hàng PvP và đầy đủ các bản đồ sự kiện.'
        );
      };
      bar.querySelector('#bb-sky-settings').onclick = () => {
        showModal(
          'Cài đặt nhanh',
          'Server đang chạy ở chế độ Rust Engine 50 Hz độ trễ thấp. Bạn có thể tùy chỉnh âm thanh và đồ họa trực tiếp trong sảnh hoặc trong trận đấu.'
        );
      };
      const soundBtn = bar.querySelector('#bb-sky-sound');
      soundBtn.onclick = () => {
        const muted = soundBtn.classList.toggle('is-muted');
        document.querySelectorAll('audio, video').forEach((el) => { el.muted = muted; });
      };
      bar.querySelector('#bb-sky-fs').onclick = () => {
        if (!document.fullscreenElement) {
          document.documentElement.requestFullscreen?.().catch(() => {});
        } else {
          document.exitFullscreen?.().catch(() => {});
        }
      };
    }
  }

  function showModal(title, text) {
    document.querySelectorAll('.bb-sky-modal-backdrop').forEach((el) => el.remove());
    const bg = document.createElement('div');
    bg.className = 'bb-sky-modal-backdrop';
    bg.innerHTML = `
      <div class="bb-sky-modal">
        <button type="button" class="bb-sky-modal-x" aria-label="Đóng">
          <img src="/login_override/out/15_icon_close.png" alt="Đóng">
        </button>
        <h3>${title}</h3>
        <p>${text}</p>
        <button type="button" class="bb-sky-modal-close">Đã hiểu</button>
      </div>
    `;
    bg.onclick = (e) => {
      if (
        e.target === bg ||
        e.target.classList.contains('bb-sky-modal-close') ||
        e.target.closest('.bb-sky-modal-x')
      ) {
        bg.remove();
      }
    };
    document.body.appendChild(bg);
  }

  function enhanceBoot(boot) {
    if (!boot || boot.dataset.bbSkyBoot === '1') return;
    boot.dataset.bbSkyBoot = '1';
    const logo = boot.querySelector('.fvn-boot-logo');
    if (logo) {
      logo.src = '/login_override/out/hero_logo_bb43.png';
    }
    if (!boot.querySelector('.bb-sky-hero')) {
      const boy = document.createElement('img');
      boy.src = '/login_override/out/hero_boy_tank.png';
      boy.alt = '';
      boy.className = 'bb-sky-hero is-boy';
      const girl = document.createElement('img');
      girl.src = '/login_override/out/hero_girl_tank.png';
      girl.alt = '';
      girl.className = 'bb-sky-hero is-girl';
      boot.append(boy, girl);
    }
  }

  function scan() {
    const root = document.querySelector('.fvn-login-root');
    if (root) enhanceLogin(root);
    const boot = document.querySelector('.fvn-boot-root');
    if (boot) enhanceBoot(boot);
  }

  const obs = new MutationObserver(scan);
  obs.observe(document.documentElement, { childList: true, subtree: true });
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', scan);
  } else {
    scan();
  }
})();
