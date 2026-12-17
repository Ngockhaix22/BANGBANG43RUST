const art = '/login_override/out/';
const names = ['BắnGàPro','TiểuThư','DũngCảm','LuckyGirl','RocketBoy','MâyHồng','GàBay','SaoBăng','TiaChớp','ĐộiTrưởng','BéHạtTiêu','KhoaiTây','PhiCông','MèoMun','GấuTrúc'];

function chooseName(session, request) {
  return new Promise(resolve => {
    const dialog = document.createElement('dialog');
    dialog.id = 'bb-first-name';
    dialog.setAttribute('aria-labelledby', 'bb-name-title');
    dialog.innerHTML = `
      <img class="fn-hero fn-left" src="${art}hero_boy_tank.png" alt="">
      <img class="fn-hero fn-right" src="${art}hero_girl_tank.png" alt="">
      <div class="fn-stage">
        <img class="fn-logo" src="${art}hero_logo_bb43.png" alt="Bang Bang 43">
        <form novalidate>
          <img class="fn-chick" src="${art}02_mascot_chick.png" alt="">
          <h1 id="bb-name-title">Tạo nhân vật</h1>
          <button type="button" class="fn-close" aria-label="Quay lại đăng nhập" title="Quay lại đăng nhập">×</button>
          <label for="bb-player-name">Hãy đặt tên nhân vật của bạn!</label>
          <p>Tên này sẽ hiển thị trong game</p>
          <div class="fn-field">
            <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="6" r="5"/><path d="M3 22v-3a9 8 0 0 1 18 0v3z"/></svg>
            <input id="bb-player-name" name="character" placeholder="Nhập tên nhân vật…" autocomplete="off" spellcheck="false" aria-describedby="bb-name-rules bb-name-error" required>
            <output for="bb-player-name">0/12</output>
          </div>
          <div id="bb-name-rules"><span>2–12 ký tự</span><span>Chỉ gồm chữ và số</span><span>Không trùng tên</span></div>
          <div id="bb-name-error" role="alert"></div>
          <div class="fn-options">
            <button class="fn-shuffle" type="button" title="Đổi gợi ý">Gợi ý tên hay <b>⟳</b></button>
            <div class="fn-names"></div>
          </div>
          <button class="fn-submit" type="submit">Xác nhận</button>
        </form>
        <div class="fn-links">
          <button class="fn-install" type="button" aria-expanded="false" aria-controls="bb-install-help">
            <img src="${art}09_btn_tai_client.png" alt="Tải Client">
          </button>
        </div>
        <div id="bb-install-help" hidden>Để cài game, mở menu trình duyệt và chọn “Cài đặt ứng dụng” hoặc “Thêm vào màn hình chính” nếu có.</div>
      </div>`;
    const get = selector => dialog.querySelector(selector);
    const form = get('form'), input = get('input'), error = get('#bb-name-error');
    const confirm = get('.fn-submit'), choices = get('.fn-names');
    const clean = () => input.value.trim().normalize('NFC');
    let busy = false, offset = 0;
    function refresh() {
      const name = clean(), n = [...name].length;
      get('output').textContent = n + '/12';
      const valid = n >= 2 && n <= 12 && /^[\p{L}\p{N}]+$/u.test(name);
      input.setAttribute('aria-invalid', String(!valid && n > 0));
      const rules = get('#bb-name-rules').children;
      rules[0].classList.toggle('invalid', n > 0 && (n < 2 || n > 12));
      rules[1].classList.toggle('invalid', n > 0 && !/^[\p{L}\p{N}]+$/u.test(name));
      error.textContent = '';
      for (const item of choices.children) item.setAttribute('aria-pressed', String(item.textContent === name));
      return valid;
    }
    function suggest() {
      choices.replaceChildren(...names.slice(offset, offset + 5).map(name => {
        const chip = document.createElement('button');
        chip.type = 'button';
        chip.textContent = name;
        chip.onclick = () => { input.value = name; refresh(); input.focus(); };
        return chip;
      }));
      offset = (offset + 5) % names.length;
    }
    get('.fn-shuffle').onclick = suggest;
    suggest();
    input.oninput = refresh;
    const finish = value => { dialog.close(); dialog.remove(); resolve(value); };
    get('.fn-close').onclick = () => { if (!busy) finish(null); };
    dialog.oncancel = e => { e.preventDefault(); if (!busy) finish(null); };
    form.onsubmit = async e => {
      e.preventDefault();
      if (busy) return;
      if (!refresh()) {
        error.textContent = 'Hãy nhập từ 2 đến 12 ký tự, chỉ gồm chữ và số.';
        input.focus();
        return;
      }
      busy = true;
      for (const field of form.elements) field.disabled = true;
      confirm.textContent = 'Đang lưu…';
      try {
        const result = await request('/api/session', {accountId: session.accountId, initialCharacterName: clean()});
        if (result.success && result.loginToken && result.accountId === session.accountId) return finish(result);
        error.textContent = result.message || 'Không thể lưu tên. Hãy thử lại.';
      } catch {
        error.textContent = 'Mất kết nối. Hãy thử lại hoặc đăng nhập lại.';
      }
      busy = false;
      for (const field of form.elements) field.disabled = false;
      confirm.textContent = 'Xác nhận';
      input.focus();
      input.select();
    };
    get('.fn-install').onclick = event => {
      const help = get('#bb-install-help');
      help.hidden = !help.hidden;
      event.currentTarget.setAttribute('aria-expanded', String(!help.hidden));
      if (!help.hidden) help.scrollIntoView({block: 'nearest'});
    };
    for (const link of document.querySelectorAll('.bb-sky-cta-row a[target="_blank"]')) {
      get('.fn-links').append(link.cloneNode(true));
    }
    document.body.append(dialog);
    dialog.showModal();
  });
}

// Login, session restore and queue admission all reach this method before C51.
export function installFirstName(LobbyConnection, request) {
  const connect = LobbyConnection.prototype.connect;
  LobbyConnection.prototype.connect = async function(session, automatic) {
    const generation = this.generation;
    try {
      session ||= await request('/api/session');
      if (generation !== this.generation) return false;
      if (session.needsCharacterName) {
        session = await chooseName(session, request);
        if (generation !== this.generation) return false;
        if (!session) { await this.logout(); return false; }
      }
      return connect.call(this, session, automatic);
    } catch (err) {
      if (generation === this.generation) this.phase('error', err.message);
      return false;
    }
  };
}
