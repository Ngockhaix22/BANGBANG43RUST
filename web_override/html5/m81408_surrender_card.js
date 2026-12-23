// Bảng bỏ phiếu đầu hàng ở góc trên bên phải trận đấu (mẫu: tools/surrender_ui).
// CSS nằm trong file này để đổi giao diện chỉ cần deploy web, không phải khởi động lại máy chủ.
const CSS = `
.m7-robo-hud .m7-surrender-card{right:74px;top:36px;bottom:auto;z-index:55;width:20em;padding:.55em .95em .8em;font:700 16px/1.2 "Segoe UI",Roboto,"Noto Sans",Arial,sans-serif;
 color:#fff;border:2px solid #f0a92c;border-radius:1.1em;background:radial-gradient(120% 90% at 50% 45%,#03174a 30%,#062a72 100%);
 box-shadow:inset 0 0 0 2px #1f7bff,inset 0 0 14px #1f7bff90,0 6px 18px #000a;pointer-events:none;user-select:none;-webkit-user-select:none;animation:bb-surr-in .22s ease-out}
.m7-robo-hud .m7-surrender-card[hidden]{display:none}
@keyframes bb-surr-in{from{opacity:0;transform:translateY(-10px)}}
.bb-surr-head{display:flex;align-items:center;gap:.4em;padding-bottom:.3em;border-bottom:1px solid #1f6fe0}
.bb-surr-head img{width:2.1em;height:auto;margin:-.1em 0;filter:drop-shadow(0 2px 2px #0008)}
.bb-surr-head strong{flex:1;font-size:1.1em;font-weight:900;white-space:nowrap;color:#ffd630;text-shadow:0 1px 0 #a86400,0 2px 0 #7a4300,0 3px 4px #0009}
.bb-surr-clock{min-width:2.9em;box-sizing:border-box;padding:.08em .5em;border:2px solid #f0a92c;border-radius:9em;background:linear-gradient(#c5351b,#8f1a0b);font-weight:900;text-align:center;font-variant-numeric:tabular-nums;text-shadow:0 1px 2px #0009}
.bb-surr-sub{display:flex;justify-content:space-between;gap:.6em;margin:.4em 0 .5em;font-size:.9em;text-shadow:0 1px 2px #000}
.bb-surr-sub span{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.bb-surr-sub b{flex:none;font-weight:800;color:#7dffab}
.bb-surr-pips{display:flex;justify-content:center;gap:.55em}
.bb-surr-pip{display:grid;place-items:center;width:2.75em;height:2.45em;box-sizing:border-box;border:1px solid #6ea6ee;border-radius:.6em;background:linear-gradient(#3f70b8,#24488a);box-shadow:inset 0 1px 0 #ffffff50,inset 0 -3px 0 #15316a,0 3px 5px #0007;pointer-events:auto}
.bb-surr-pip.is-yes{border-color:#63f08a;background:linear-gradient(#2fd257,#0f8f31);box-shadow:inset 0 1px 0 #ffffff70,inset 0 -3px 0 #08701f,0 3px 5px #0007}
.bb-surr-pip.is-no{border-color:#ff8f86;background:linear-gradient(#ef5a4f,#b32a26);box-shadow:inset 0 1px 0 #ffffff70,inset 0 -3px 0 #8d1915,0 3px 5px #0007}
.bb-surr-pip svg{width:1.6em;height:1.6em;filter:drop-shadow(0 2px 1px #0006)}
.bb-surr-pip svg path,.bb-surr-btn svg path{fill:none;stroke:#fff;stroke-width:4.2;stroke-linecap:round;stroke-linejoin:round}
.bb-surr-pip svg .dots{fill:#fff;stroke:none}
.bb-surr-pip:not(.is-yes) .yes,.bb-surr-pip:not(.is-no) .no,.bb-surr-pip:not(.is-pending) .dots{display:none}
.bb-surr-bar{height:.62em;margin:.65em 0 .6em;padding:2px;box-sizing:border-box;border:1px solid #3c68ad;border-radius:9em;background:#061a40;overflow:hidden}
.bb-surr-bar i{display:block;height:100%;border-radius:9em;background:linear-gradient(90deg,#ff9430,#ffd21f)}
.bb-surr-foot{display:flex;align-items:center;justify-content:center;gap:.6em;height:2em}
.m7-robo-hud .bb-surr-btn{flex:1;display:flex;align-items:center;justify-content:center;gap:.5em;height:100%;padding:0;border-radius:9em;color:#fff;font:800 .95em/1 "Segoe UI",Roboto,"Noto Sans",Arial,sans-serif;text-shadow:0 1px 2px #0008;cursor:pointer;pointer-events:auto;touch-action:manipulation}
.m7-robo-hud .bb-surr-btn.is-yes{border:1px solid #63f08a;background:linear-gradient(#25c548,#0c8a2b);box-shadow:inset 0 1px 0 #ffffff70,0 3px 5px #0007}
.m7-robo-hud .bb-surr-btn.is-no{border:1px solid #ff8f86;background:linear-gradient(#e8453d,#ab1f1f);box-shadow:inset 0 1px 0 #ffffff70,0 3px 5px #0007}
.m7-robo-hud .bb-surr-btn:hover{filter:brightness(1.12)}.m7-robo-hud .bb-surr-btn:active{transform:translateY(1px)}
.bb-surr-btn svg{width:1.25em;height:1.25em}
/* Đã bỏ phiếu: thu thành một dải nhỏ để không che trận đấu. */
.m7-robo-hud .m7-surrender-card.is-mini{display:flex;align-items:center;gap:.45em;width:auto;height:2.3em;padding:0 .55em .2em;border-width:1.5px;border-radius:.7em;font-size:13.5px;opacity:.92;overflow:hidden;box-shadow:inset 0 0 0 1px #1f7bff,0 3px 8px #0008;animation:none}
.m7-robo-hud .m7-surrender-card.is-mini[hidden]{display:none}
.is-mini .bb-surr-head,.is-mini .bb-surr-sub{display:contents}
.is-mini .bb-surr-head strong,.is-mini .bb-surr-sub span,.is-mini .bb-surr-foot{display:none}
.is-mini .bb-surr-head img{width:1.5em;margin:0}
.is-mini .bb-surr-pips{order:1;gap:.22em}
.is-mini .bb-surr-pip{width:1.25em;height:1.25em;border-radius:.3em;box-shadow:none;pointer-events:none}
.is-mini .bb-surr-pip.is-self{outline:1.5px solid #fff}
.is-mini .bb-surr-pip svg{width:1em;height:1em;filter:none}
.is-mini .bb-surr-sub b{order:2;font-size:1em}
.is-mini .bb-surr-clock{order:3;min-width:2.5em;padding:0 .4em;border-width:1px;font-size:.92em}
.is-mini .bb-surr-bar{position:absolute;left:0;right:0;bottom:0;height:3px;margin:0;padding:0;border:0;border-radius:0}
/* Tin hạ gục nằm cùng góc: hạ xuống dưới bảng trong lúc bỏ phiếu. */
.m7-robo-hud.is-voting .m7-kill-feed{top:228px;right:74px}
.m7-robo-hud.is-voting.is-voted .m7-kill-feed{top:72px}
.bb-mobile-hud-active .m7-surrender-card{top:26px;right:max(56px,calc(env(safe-area-inset-right) + 48px));font-size:12.5px}
.bb-mobile-hud-active .m7-surrender-card .bb-surr-pip{height:1.9em}
.bb-mobile-hud-active .m7-surrender-card .bb-surr-bar{margin:.45em 0}
.bb-mobile-hud-active .m7-surrender-card .bb-surr-foot{height:2.75em}
.bb-mobile-hud-active .m7-robo-hud.is-voting .m7-kill-feed{top:178px!important;right:56px!important}
.bb-mobile-hud-active .m7-surrender-card.is-mini{font-size:11.5px}
.bb-mobile-hud-active .m7-surrender-card.is-mini .bb-surr-pip{height:1.25em}
.bb-mobile-hud-active .m7-surrender-card.is-mini .bb-surr-bar{margin:0}
.bb-mobile-hud-active .m7-robo-hud.is-voting.is-voted .m7-kill-feed{top:56px!important}
`;
const YES = 'M5 13l5 5L20 7', NO = 'M6 6l12 12M18 6L6 18';
const DOTS = 'M5 10a2 2 0 1 0 .01 0zM12 10a2 2 0 1 0 .01 0zM19 10a2 2 0 1 0 .01 0z';
const SVG = 'http://www.w3.org/2000/svg';
const VOTES = {yes: 'Đồng ý', no: 'Từ chối', pending: 'Chưa chọn'};
const put = (node, value) => { if (node.textContent !== value) node.textContent = value; };

/** Dựng một lần rồi chỉ đổi phần thay đổi, để nút không bị thay giữa lúc đang bấm. */
export class SurrenderCard {
  constructor(host, {document, root, button, onVote}) {
    this.host = host; this.root = root; this.document = document; this.pips = []; this.width = null;
    if (!document.getElementById('bb-surr-css')) {
      const style = document.createElement('style'); style.id = 'bb-surr-css'; style.textContent = CSS;
      document.head.append(style);
    }
    const make = (tag, name, parent) => {
      const node = document.createElement(tag); if (name) node.className = name; parent.append(node); return node;
    };
    const head = make('div', 'bb-surr-head', host), flag = make('img', '', head);
    flag.alt = ''; flag.src = '/login_override/surrender/flag.webp?v=1';
    make('strong', '', head).textContent = 'BỎ PHIẾU ĐẦU HÀNG';
    this.clock = make('span', 'bb-surr-clock', head);
    const sub = make('div', 'bb-surr-sub', host);
    this.who = make('span', '', sub); this.count = make('b', '', sub);
    this.slots = make('div', 'bb-surr-pips', host);
    this.fill = make('i', '', make('div', 'bb-surr-bar', host));
    const foot = make('div', 'bb-surr-foot', host);
    for (const [agree, id, label, path] of [[true, 'yes', 'Đồng ý', YES], [false, 'no', 'Từ chối', NO]]) {
      const node = button(`bb-surr-btn is-${id}`, `${label} đầu hàng`, foot, () => onVote(agree));
      node.dataset.testid = `m7-surrender-${id}`; node.append(this.icon([['', path]]), label);
    }
  }
  icon(paths) {
    const svg = this.document.createElementNS(SVG, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24'); svg.setAttribute('aria-hidden', 'true');
    for (const [name, d] of paths) {
      const path = this.document.createElementNS(SVG, 'path');
      if (name) path.setAttribute('class', name);
      path.setAttribute('d', d); svg.append(path);
    }
    return svg;
  }
  hide() {
    if (!this.host.hidden) this.host.hidden = true;
    this.root.classList.remove('is-voting', 'is-voted');
  }
  show(state, remainingMs) {
    const slots = state.slots || [], total = state.total || slots.length;
    put(this.clock, `${Math.ceil(remainingMs / 1000)}s`);
    put(this.who, `${state.initiatorName || 'Đồng đội'} đề nghị đầu hàng`);
    put(this.count, `${state.yes || 0}/${total} đồng ý`);
    this.count.title = `Cần ${state.required} phiếu đồng ý`;
    while (this.pips.length > slots.length) this.pips.pop().remove();
    slots.forEach((slot, index) => {
      let pip = this.pips[index];
      if (!pip) {
        pip = this.pips[index] = this.document.createElement('span');
        pip.append(this.icon([['yes', YES], ['no', NO], ['dots', DOTS]])); this.slots.append(pip);
      }
      const name = `bb-surr-pip is-${VOTES[slot.vote] ? slot.vote : 'pending'}${slot.self ? ' is-self' : ''}`;
      if (pip.className !== name) pip.className = name;
      const title = `${slot.name}: ${VOTES[slot.vote] || VOTES.pending}`;
      if (pip.title !== title) pip.title = title;
    });
    const width = `${(state.durationMs > 0 ? Math.min(100, remainingMs / state.durationMs * 100) : 0).toFixed(1)}%`;
    if (this.width !== width) this.fill.style.width = this.width = width;
    const pending = state.myVote === 'pending';
    this.host.classList.toggle('is-mini', !pending); this.root.classList.toggle('is-voted', !pending);
    if (this.host.hidden) this.host.hidden = false;
    this.root.classList.add('is-voting');
  }
}
