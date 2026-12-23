import {TRIEUVAN_SSS,trieuVanPortrait,trieuVanIcon} from './trieuvan/skin.js';
import {KURAMA,foxPortrait,foxIcon} from './kurama/skin.js';
import {DEKU,dekuPortrait,dekuIcon} from './deku/skin.js';
import {SASUKE_SSS,sasukePortrait,sasukeIcon} from './sasuke/skin.js';
import {NATIVE_KEYCAPS} from './m81_native_keycaps.js';
import {cooldownView} from './combat_state.js';
import {selfKdaView} from './team_hud_state.js';
import {buffIcon, buffIconHidden} from './m81407_buff_icons.js';
import {nativeHonorLayout, nativeHonorPhase, roboKillBannerPresentation} from './m71_kill_banner.js';
import {bindNativeSkillTooltip} from './m85_tank_ui.js';
import {modeScoreView} from './m810_objectives.js';
import {isDeathMap,deathBannerView} from './m811_death.js';
import {m81338VisualExternal} from './m81338_level_looks.js';
import {nativeTankHalo} from './m83_tank_presentation.js';
import {graphicsOptions, isLowGraphicsQuality} from './sprite_surface.js';

// Layout and resource joins: evidence/hud_audit/hud_layout_contract.json.
// This module only presents accepted native state. It has no network handle.
const clamp = value => Math.max(0, Math.min(1, Number(value) || 0));
const ratio = (value, maximum) => maximum > 0 ? clamp(value / maximum) : 0;
const finite = value => value != null && Number.isFinite(Number(value));
const logicalPath = path => String(path || '').replace(/^\/?rez\//, '');
// Compare reflected attributes directly: reading img.width can force layout.
function setAttr(node, name, value) {
  const next = String(value);
  if (node.getAttribute(name) !== next) node.setAttribute(name, next);
}
function setProp(node, name, value) {
  if (node[name] !== value) node[name] = value;
}
const text = (node, value) => { const next = String(value ?? ''); if (node.textContent !== next) node.textContent = next; };
const nativeName = (actor, character) => actor?.name || character?.name || '';
let hudInstanceId = 0;
const timeText = seconds => !finite(seconds) ? '—:—'
  : `${Math.floor(Math.max(0, seconds) / 60)}:${String(Math.floor(Math.max(0, seconds) % 60)).padStart(2, '0')}`;
const SLOT = Object.freeze({E: 1, Space: 2, P: 3, Q: 4, R: 10, B: 12, Commander: 13});
// Current TankLib BattleTool.isOpenSurrender and BulkDataEnum.ROOM_TYPE.
const SURRENDER_ROOM_TYPES = new Set([1, 2, 5, 6, 9, 12, 15, 16, 17, 18, 19]);
// GameText CONTROL_TEXT79/354/287/BATTLE_KILL_30 translated by original vi_VN/game.mo.
const RELIVE_TEXT = Object.freeze({countdown: 'Còn @num1@ s hồi sinh', lives: 'Còn @num1@ mạng',
  vip: 'VIP có thể rút ngắn thời gian đợi hồi sinh', killed: 'Bạn bị @text1@ đánh bại'});
const TAG = Object.freeze({alive_bg: 46, alive_left_blue: 111, alive_left_red: 23,
  alive_right_blue: 85, alive_right_red: 103, tankStateBg: 41,
  temateCDBg: 57, temateCDready: 126, word_hp: 17, play_bar_l: 49,
  img_mp_bar_bg: 137, keyboard_R: 84, keyboard_E: 138, keyboard_Q: 116,
  keyboard_Space: 118, system_set: 5, system_exit: 9, top_right_bg: 127,
  btn_signal_atk: 51, btn_signal_bak: 2, btn_signal_mst: 26,
  relive_bg_pvp: 56, relive_bg_pve: 67, bg_battleKill: 110, kill_icon: 32, tankLife: 3});
const LOOSE = Object.freeze({imgSkillCellMask: 'zh_CN/gui_summer/controls/gameplay/skill_bar_2.png',
  locked: 'zh_CN/gui_summer/controls/public/locked.png',
  MPmask: 'zh_CN/gui_summer/controls/gameplay/img_skill_mp_lack.png',
  skillBan: 'zh_CN/gui_summer/controls/public/ban.png',
  playerBlueHPBar: 'zh_CN/gui_summer/controls/gameplay/playerBlueHPBar.png',
  playerRedHPBar: 'zh_CN/gui_summer/controls/gameplay/playerRedHPBar.png'});

/** IDs in TAG are scoped to the audited current BattleUI, never protocol IDs. */
export function roboHudAsset(catalog, name) {
  if (!catalog || !name) return null;
  const tag = catalog.namedBitmaps?.[name] ?? TAG[name];
  if (tag != null && catalog.bitmaps?.[String(tag)]) return catalog.bitmaps[String(tag)];
  if (catalog.resources?.[name]?.url) return catalog.resources[name];
  const loose = catalog.loose?.[name];
  if (loose?.url) return loose;
  const path = logicalPath(typeof loose === 'string' ? loose : loose?.logical || LOOSE[name] || name);
  return catalog.assets?.[path] || catalog.assets?.[`rez/${path}`] || null;
}

export function roboPortrait(catalog, hudCatalog, actor, character = null) {
  const level = actor?.tankLevel ?? character?.tankLevel;
  const explicit = Number(actor?.externalId ?? character?.externalId) || 0;
  const nativeExternal = explicit || (finite(level)
    ? Number(catalog?.tanks?.[String(actor?.tankId ?? character?.tankId)]?.baseExternalByLevel?.[String(level)]) : 0);
  const externalId=m81338VisualExternal({tankId:actor?.tankId??character?.tankId,tankLevel:level},nativeExternal);
  const source = Number(externalId)===TRIEUVAN_SSS ? trieuVanPortrait() : externalId===KURAMA ? foxPortrait : externalId===DEKU ? dekuPortrait() : externalId===SASUKE_SSS ? sasukePortrait() : hudCatalog?.portraits?.[String(externalId)] || hudCatalog?.portraits_by_external?.[String(externalId)];
  if (!source) return null;
  const asset = source.asset?.url ? source.asset : roboHudAsset(hudCatalog, source.logical);
  return {...source, externalId, asset, bitmapOffset: source.bitmapOffset
    || (asset && finite(asset.width) && finite(asset.height) ? [(200 - asset.width) / 2, (200 - asset.height) / 2] : [0, 0])};
}

/** Native CAMP_A/CAMP_B positions and native insertion order, never ally sorting. */
export function roboHudRows(state, catalog, hudCatalog, now) {
  const self = state?.actors?.[String(state.selfObjectId)];
  if (!self) return [];
  const characters = new Map((state.characters || []).map(row => [row.accountId, row]));
  const ordered = state.actorOrder?.length ? state.actorOrder : Object.keys(state.actors);
  const counts = new Map();
  return ordered.map(id => state.actors[String(id)]).filter(actor => actor && !actor.removed
    && (actor.camp === 1 || actor.camp === 2) && Number.isInteger(actor.accountId)).map(actor => {
    const character = characters.get(actor.accountId), position = counts.get(actor.camp) || 0;
    counts.set(actor.camp, position + 1);
    const ally = actor.camp === self.camp;
    return {objectId: actor.objectId, accountId: actor.accountId, camp: actor.camp, position,
      name: nativeName(actor, character), self: actor.objectId === self.objectId, ally,
      hp: actor.hp, maxHp: actor.maxHp, dead: !!actor.dead || actor.hp <= 0,
      portrait: roboPortrait(catalog, hudCatalog, actor, character),
      tankLevel: actor.tankLevel ?? character?.tankLevel ?? 1,
      skinFrameType: actor.skinFrameType ?? character?.skinFrameType ?? 0,
      vipLevel: character?.vipLevel ?? character?.player?.vipLevel ?? 0,
      space: ally ? cooldownView(state, actor.objectId, SLOT.Space, now) : null};
  });
}

export function nativeCooldownText(milliseconds) {
  // Sentinel infinite/paused cooldowns (e.g. ending-based buffs storing i64::MAX / MAX_SAFE_INTEGER)
  // must never display giant numbers like "9007199..." over the skill icon.
  if (!finite(milliseconds) || milliseconds <= 0 || milliseconds >= 86_400_000) return '';
  const seconds = milliseconds / 1000;
  return seconds < 10 ? seconds.toFixed(1) : seconds.toFixed(0);
}

/** GamePlayerItemFrame uses fixedSec=false and minValueToShow=99. */
export function nativeRosterCooldownText(milliseconds) {
  if (!finite(milliseconds) || milliseconds <= 0 || milliseconds >= 99000) return '';
  return String(Math.round(milliseconds / 1000));
}

/** Called only inside BATTLE. Following an ally after death is not native isLook. */
export function nativeBattleExitVisible(state) {
  return !!state?.isLook || !SURRENDER_ROOM_TYPES.has(Number(state?.roomType));
}

/** BuffProxy uses the received vector, then filters icons and takes eight cells. */
export function roboHudBuffs(self, catalog, localizedText = {}) {
  const buffs = self?.buffs || {}, order = self?.buffPresentation?.nativeOrder;
  const ordered = Array.isArray(order) ? order.map(id => buffs[String(id)]).filter(Boolean)
    : Object.values(buffs); // Legacy presentation fixtures have no native vector.
  const localize = source => {
    const raw = typeof source === 'string' ? source : '';
    return raw && typeof localizedText[raw] === 'string' ? localizedText[raw] : raw;
  };
  return ordered.map(buff => ({buff, template: catalog?.buffs?.[String(buff.templateId)]}))
    .filter(row => row.template?.hudVisible && !buffIconHidden(row.buff.templateId)).slice(0, 8).map(row => {
      const name = localize(row.template.szBuffName), description = localize(row.template.szBuffDesc);
      const stackVisible = !!row.template.hudStackCountVisible;
      return {...row, name, description, title: [name, description].filter(Boolean).join('\n'),
        stackVisible, stackText: stackVisible && finite(row.buff.stackCount) ? String(row.buff.stackCount) : ''};
    });
}

/** BuffGridProxy refreshes the start AND duration on S1581; it never expires a buff. */
export function nativeBuffElapsed(buff, template, now) {
  if (template?.hudHideExistTime || !finite(buff?.receivedAt) || !finite(buff?.durationMs)
    || Number(buff.durationMs) <= 0 || !finite(now)) return 0;
  // Keep the native uint duration, including 0xffffffff. expiresAt is a state
  // convenience, not ClockProgress's denominator or permission to remove UI.
  return clamp((Number(now) - Number(buff.receivedAt)) / Number(buff.durationMs));
}

/** Current ClockProgress's clockwise square path, including its partial outline. */
export function nativeBuffClockGeometry(percent) {
  const p = clamp(percent);
  if (!p) return {path: '', outline: false, visible: false};
  if (p === 1) return {path: 'M0 0 L32 0 L32 32 L0 32 Z', outline: false, visible: true};
  const points = [[16, 16], [16, 0]];
  let verticalEdge = false, signX = 1, signY = -1, edge = 0;
  if (p > 1 / 8) { points.push([32, 0]); verticalEdge = true; edge = 32; }
  if (p > 1 / 4) { points.push([32, 16]); signY = 1; }
  if (p > 3 / 8) { points.push([32, 32]); verticalEdge = false; }
  // Preserve the source path, including its retraced bottom-edge segment.
  if (p > 1 / 2) { points.push([0, 32]); signX = -1; }
  if (p > 5 / 8) { points.push([0, 32]); verticalEdge = true; edge = 0; }
  if (p > 6 / 8) { points.push([0, 16]); signY = -1; }
  if (p > 7 / 8) { points.push([0, 0]); verticalEdge = false; }
  const angle = 360 * p, delta = Math.floor(angle / 45) % 2 ? 45 - angle % 45 : angle % 45;
  const displacement = Math.tan(delta * Math.PI / 180) * 16;
  points.push(verticalEdge ? [edge, 16 + signY * displacement] : [16 + signX * displacement, edge], [16, 16]);
  return {path: points.map(([x, y], index) => `${index ? 'L' : 'M'}${x} ${y}`).join(' '),
    outline: true, visible: true};
}

/** Preserve each independently running native child timeline. */
export function nativeHudFrames(sequence, elapsedMs, loop = true) {
  if (!sequence) return [];
  return (sequence.layers || [sequence]).map(layer => {
    const frames = layer.frames || [];
    if (!frames.length) return null;
    const tick = Math.floor(Math.max(0, elapsedMs) / Math.max(1, layer.frameMs || sequence.frameMs || 1000 / 24));
    // skillComplete.swf MainTimeline.frame35 immediately redirects to frame14.
    // Retain its intro, then play frames14..34; neither hide nor freeze the gold rim.
    const loopStart = Number(layer.loopStartFrame ?? sequence.loopStartFrame) - 1;
    const redirect = Number(layer.endRedirectFrame ?? sequence.endRedirectFrame) - 1;
    const nativeLoop = Number.isInteger(loopStart) && loopStart >= 0
      && Number.isInteger(redirect) && redirect > loopStart && redirect < frames.length;
    if (!nativeLoop && !loop && tick >= frames.length) return null;
    const index = nativeLoop ? (tick < redirect ? tick : loopStart + (tick - redirect) % (redirect - loopStart))
      : loop ? tick % frames.length : Math.min(tick, frames.length - 1);
    const frame = frames[index];
    if (!frame || frame.empty) return null;
    // Multi-page composites keep complete page records outside frames so the
    // scene asset loader can hash-verify the current/prefetched page on demand.
    const pages = layer.pages || sequence.pages || [];
    const indexedPage = Number.isInteger(frame.page) ? pages[frame.page] : null;
    const page = frame.url ? (indexedPage?.url === frame.url ? indexedPage
      : pages.find(asset => asset.url === frame.url)) : indexedPage;
    if (pages.length && !page) return null;
    const asset = page || layer.asset || sequence.asset;
    const scale = Number(layer.rasterScale ?? sequence.rasterScale ?? 1);
    return {frame, asset, rasterScale: Number.isFinite(scale) && scale > 0 ? scale : 1};
  });
}

/** Atlas pixels become native avatar units before the existing portrait scale. */
export function nativeHudFrameGeometry(sample, offset = [0, 0]) {
  if (!sample?.frame) return null;
  const {frame, asset} = sample;
  const scale = Number(sample.rasterScale) > 0 ? Number(sample.rasterScale) : 1;
  const url = asset?.url || frame.url;
  if (!url || (scale !== 1 && !(asset?.width > 0 && asset?.height > 0))) return null;
  return {url, rasterScale: scale,
    width: finite(frame.nativeW) ? Number(frame.nativeW) : frame.w / scale,
    height: finite(frame.nativeH) ? Number(frame.nativeH) : frame.h / scale,
    left: (Number(frame.offsetX) || 0) + (Number(offset[0]) || 0),
    top: (Number(frame.offsetY) || 0) + (Number(offset[1]) || 0),
    backgroundX: -frame.sx / scale, backgroundY: -frame.sy / scale,
    backgroundWidth: asset?.width > 0 ? asset.width / scale : null,
    backgroundHeight: asset?.height > 0 ? asset.height / scale : null};
}

/** Last non-placeholder icon per (actor, tank, slot); see roboHudSkills. */
const LAST_SLOT_ICON = new Map();

/** P/R share one cell. No template-ID arithmetic or forced Q unlock. */
export function roboHudSkills(state, catalog, hudCatalog, now, castAvailability = null, keyBindings = null) {
  const self = state?.actors?.[String(state.selfObjectId)];
  if (!self) return [];
  const entries = state.skills?.[String(self.objectId)] || {};
  const first = entries[String(SLOT.R)] ? ['R', SLOT.R] : ['P', SLOT.P];
  const q = entries[String(SLOT.Commander)] ? SLOT.Commander : SLOT.Q;
  const lvSkillMap = Number(self.tankId) === 10000118
    ? {351100: 395100, 351101: 395101, 351201: 395201, 351301: 395301, 351401: 395401}
    : Number(self.tankId) === 10000120          // Madara: own passive + R (m81350_madara_catalog ui.skillIcons)
      ? {351101: 396100, 351201: 396201, 351301: 396301, 351401: 396401}
    : Number(self.tankId) === 10000121          // Hắc Bạch Vô Thường: E shield, Space purify, R form swap (m81351 ui.skillIcons)
      ? (black => ({382101: black ? 397110 : 397100, 382201: black ? 397202 : 397201, 382301: black ? 397302 : 397301,
          382401: 397401}))(
          Object.values(self.buffs || {}).some(b => Number(b?.templateId ?? b?.buffId) === 397102))
      : null;
  return [first, ['E', SLOT.E], ['Space', SLOT.Space], ['Q', q]].map(([key, slot], index) => {
    const skill = cooldownView(state, self.objectId, slot, now);
    const displaySkillId = (lvSkillMap && lvSkillMap[Number(skill?.skillId)]) || skill?.skillId;
    const template = catalog?.skills?.[String(skill?.skillId)];
    const icon = hudCatalog?.skills?.[String(displaySkillId)] || hudCatalog?.skills?.[String(skill?.skillId)];
    let path = icon?.logical || (icon?.szIconPath1 || template?.szIconPath1
      ? `zh_CN/icon/skills/${icon?.szIconPath1 || template.szIconPath1}` : '');
    // Two-step skills (press once to arm, again to cast) switch the slot to a follow-up skill id
    // whose template has no icon of its own (offline_empty_skill.png). Keep the slot's last real
    // icon instead of showing the blank placeholder.
    const slotKey = `${self.objectId}:${self.tankId}:${slot}`;
    // "Blank" = no path, the empty placeholder, or a path whose bitmap is not shipped
    // (e.g. Sasuke skin 608320 -> skill_zuozhu_pf05.jpg exists in SkillTemplate, not in rez).
    const blank = p => !p || /offline_empty_skill/i.test(p) || !roboHudAsset(hudCatalog, p);
    if (blank(path)) {
      // 1) the icon this slot showed last; 2) the slot's base skill of the same tank family
      //    (ids are PPP·S·xx: S = 2 for E, 3 for Space, 4 for R, base ends in 01).
      let fallback = LAST_SLOT_ICON.get(slotKey);
      const digit = ({[SLOT.E]: 2, [SLOT.Space]: 3, [SLOT.R]: 4})[slot];
      const sid = Number(skill?.skillId) || 0;
      if (!fallback && digit && sid >= 100000) {
        const base = Math.floor(sid / 1000) * 1000 + digit * 100 + 1;
        const bi = hudCatalog?.skills?.[String(base)], bt = catalog?.skills?.[String(base)];
        const cands = [bi?.logical, bi?.szIconPath1 && `zh_CN/icon/skills/${bi.szIconPath1}`,
          bt?.szIconPath1 && `zh_CN/icon/skills/${bt.szIconPath1}`];
        fallback = cands.find(p => !blank(p) && roboHudAsset(hudCatalog, p)) || null;
      }
      path = fallback || path;
    } else if (skill?.skillId) LAST_SLOT_ICON.set(slotKey, path);
    const availability = key === 'P' ? {ready: false, reason: 'passive'}
      : castAvailability ? castAvailability(slot, now) : {ready: false, reason: 'unavailable'};
    const actionCode=({R:82,E:69,Space:32,Q:81})[key],bound=keyBindings?.[actionCode];
    const remapped=bound!=null&&bound!==actionCode;
    const keyLabel=!remapped?key:bound===1000?'Chuột trái':bound===1001?'Chuột phải':bound===32?'Space':bound>=96&&bound<=105?`Num ${bound-96}`:String.fromCharCode(bound);
    const customText = lvSkillMap && icon?.name ? {
      skillId: displaySkillId,
      name: icon.name,
      description: icon.description || template?.szDesc || '',
      cooldownMs: icon.cooldownMs ?? template?.iCoolTime,
      mpCost: icon.mpCost ?? template?.iMpCost,
    } : null;
    return {key:keyLabel,passive:key==='P',remapped,keycap:remapped&&NATIVE_KEYCAPS[bound]?.pixelVerified?NATIVE_KEYCAPS[bound]:null, slot, x: [150, 211, 272, 333][index], skill, template,
      icon: foxIcon(self.externalId,skill?.skillId) || dekuIcon(self.externalId,skill?.skillId) || sasukeIcon(self.externalId,skill?.skillId) || trieuVanIcon(self.externalId,skill?.skillId) || (path ? roboHudAsset(hudCatalog, path) : null), availability,
      locked: !skill && key !== 'P', cooldownText: availability.cooldownIgnored && availability.ready
        ? '' : nativeCooldownText(skill?.remainingMs),
      tooltip: customText || catalog?.modePresentation?.skillText?.[String(skill?.skillId)] ||
        (template?{skillId:skill.skillId,name:template.szName,description:template.szDesc,cooldownMs:template.iCoolTime,mpCost:template.iMpCost}:null),
      name: customText?.name || catalog?.modePresentation?.skillText?.[String(skill?.skillId)]?.name||template?.szName || (key === 'P' ? 'Nội tại' : `${key}: chưa có kỹ năng`)};
  });
}

function element(document, tag, className, parent = null) {
  const node = document.createElement(tag); node.className = className;
  if (parent) parent.append(node);
  return node;
}

/** In-battle Tab scoreboard projection from accepted S1561 + actor/character state. */
export function roboScoreboardModel(state, roomId = 0) {
  const self = state?.actors?.[String(state.selfObjectId)];
  const selfCamp = self?.camp === 2 ? 2 : 1;
  const characters = new Map((state?.characters || []).map(row => [row.accountId, row]));
  const ordered = state?.actorOrder?.length ? state.actorOrder : Object.keys(state?.actors || {});
  const seen = new Set();
  const blue = [];
  const red = [];
  const pushRow = (accountId, camp, name) => {
    if (!Number.isInteger(accountId) || seen.has(accountId) || (camp !== 1 && camp !== 2)) return;
    seen.add(accountId);
    const raw = state?.stats?.[String(accountId)]?.stats || [];
    const tankKills = Number(raw[1] || 0);
    const totalKills = Number(raw[2] || 0);
    const row = {
      accountId,
      name: name || `Người chơi ${accountId}`,
      self: accountId === state?.selfAccountId,
      points: Number(raw[7] || 0),
      kills: tankKills || totalKills,
      deaths: Number(raw[0] || 0),
      assists: Number(raw[3] || 0),
    };
    (camp === selfCamp ? blue : red).push(row);
  };
  for (const id of ordered) {
    const actor = state?.actors?.[String(id)];
    if (!actor || actor.removed || !Number.isInteger(actor.accountId)) continue;
    const ch = characters.get(actor.accountId);
    pushRow(actor.accountId, actor.camp, nativeName(actor, ch));
  }
  for (const ch of state?.characters || []) {
    if (Number.isInteger(ch?.accountId)) pushRow(ch.accountId, ch.camp, ch.name);
  }
  const numRoom = Number(roomId);
  return {blue, red, roomId: Number.isFinite(numRoom) && numRoom > 0 ? Math.trunc(numRoom) : 0};
}

/** Overlay-only HUD. Callbacks are the existing client's confirmed actions. */
export class RoboHud {
  constructor({host, onCast, onSkillHover = null, castAvailability, onExit, onSettings, onSound, onFullscreen,
    onSelectAccount, onPortraitHover = null, portraitCopyAvailability = null,
    onChat, onSignal, onSurrenderStart = null, onSurrenderVote = null,
    onInteraction = null, resolveFrameAsset = () => true} = {}) {
    if (!host?.ownerDocument) throw new TypeError('RoboHud needs an overlay host');
    this.document = host.ownerDocument; this.host = host;
    Object.assign(this, {onCast, onSkillHover, castAvailability, onExit, onSettings, onSound, onFullscreen,
      onSelectAccount, onPortraitHover, portraitCopyAvailability, onChat, onSignal, onSurrenderStart, onSurrenderVote,
      onInteraction, resolveFrameAsset});
    this.root = element(this.document, 'div', 'm7-robo-hud', host);
    this.root.setAttribute('aria-label', 'Giao diện trận đấu');
    this.addNativeHighlightFilters();
    this.root.hidden = true; this.rows = new Map(); this.last = null;
    this.catalog = null; this.missing = new Set(); this.listeners = [];
    this.skillHover = null;
    this.animationTargets = new Set();
    this.title = this.make('div', 'm7-map-title');
    this.chatLog = this.make('div', 'm7-battle-chat');
    this.chatLog.setAttribute('aria-live', 'polite');
    this.score = this.make('div', 'm7-score');
    this.scoreBg = this.image('m7-score-bg', this.score);
    this.scoreLeft = this.image('m7-score-left', this.score);
    this.scoreRight = this.image('m7-score-right', this.score);
    this.scoreHomeFrame = this.image('m8134-score-home-frame', this.score);
    this.scoreGauges = [1,2].map(camp=>this.make('span',`m8134-score-gauge m8134-score-gauge-${camp}`,this.score));
    this.scoreHomeTrack = this.image('m8134-score-home-track', this.score);
    this.scoreFlags = [1,2].map(camp=>[0,1,2].map(index=>{
      const flag=this.image('m8134-score-flag',this.score);
      flag.style.left=`${camp===1?26+(2-index)*34:221+index*34}px`;return flag;
    }));
    this.scoreA = this.make('span', 'm7-score-a', this.score);
    this.scoreB = this.make('span', 'm7-score-b', this.score);
    this.target = this.make('span', 'm7-score-target', this.score);
    this.clock = this.make('span', 'm7-match-clock', this.score);
    this.deathTrophies=[1,2].map(camp=>[0,1].map(index=>{
      const image=this.image('m811-round-trophy',this.score);image.style.left=`${(camp===1?44:207)+index*29}px`;
      image.hidden=true;return image;
    }));
    this.roundBanner=this.make('div','m811-round-banner');this.roundBanner.hidden=true;
    this.roundImage=this.image('',this.roundBanner);this.roundCaption=this.make('div','m811-round-caption',this.roundBanner);
    this.roundBanner.setAttribute('aria-live','polite');
    this.objective = this.make('div', 'm7-objective');
    this.objectiveText = this.make('span', 'm7-objective-text', this.objective);
    this.kda = this.make('span', 'm7-kda', this.objective);
    this.system = this.make('div', 'm7-system');
    this.systemBg = this.image('m7-system-bg', this.system);
    this.ping = this.make('span', 'm7-ping', this.system);
    // Hai dòng nhỏ trong ô ping: độ trễ ở trên, FPS vẽ thật ở dưới.
    this.ping.style.cssText = 'top:3px;height:12px;font-size:11px;line-height:12px';
    this.fps = this.make('span', 'm7-ping m7-fps', this.system);
    this.fps.style.cssText = 'top:15px;height:12px;font-size:11px;line-height:12px';
    this.fpsFrames = 0; this.fpsSince = null; this.fpsLast = null;
    this.exit = this.button('m7-exit', 'Rời trận', this.system, () => this.onExit?.());
    this.exitImage = this.image('', this.exit);
    this.surrenderBtn = this.button('m7-surrender-btn', 'Bỏ phiếu đầu hàng', this.system, () => this.onSurrenderStart?.());
    this.surrenderBtn.dataset.testid = 'm7-surrender-btn';
    this.surrenderBtn.title = 'Đề nghị bỏ phiếu đầu hàng';
    text(this.surrenderBtn, '🏳');
    this.surrenderBtn.hidden = true;
    this.settings = this.button('m7-settings', 'Cài đặt', this.system, () => {
      if (this.onSettings) this.onSettings(); else this.settingsMenu.hidden = !this.settingsMenu.hidden;
    });
    this.settingsImage = this.image('', this.settings);
    this.settingsMenu = this.make('div', 'm7-settings-menu'); this.settingsMenu.hidden = true;
    this.soundButton = this.button('', 'Âm thanh', this.settingsMenu, () => this.onSound?.());
    text(this.soundButton, 'Âm thanh');
    this.fullscreenButton = this.button('', 'Toàn màn hình', this.settingsMenu, () => this.onFullscreen?.());
    text(this.fullscreenButton, 'Toàn màn hình');
    this.rosterA = this.make('div', 'm7-roster m7-roster-a');
    this.rosterB = this.make('div', 'm7-roster m7-roster-b');
    this.feed = this.make('div', 'm7-kill-feed'); this.feedRows = new Map();
    this.honor = this.make('div', 'm71-kill-banner'); this.honor.hidden = true;
    this.honor.setAttribute('role', 'status'); this.honor.setAttribute('aria-live', 'polite');
    this.honorBg = this.image('m71-honor-bg', this.honor);
    this.honorKillerFrame = this.image('m71-honor-frame m71-honor-killer-frame', this.honor);
    this.honorVictimFrame = this.image('m71-honor-frame m71-honor-victim-frame', this.honor);
    this.honorKiller = this.portraitNode('m71-honor-killer', this.honor, .3);
    this.honorVictim = this.portraitNode('m71-honor-victim', this.honor, .3);
    this.honorName = this.make('span', 'm71-honor-name', this.honor);
    this.honorTip = this.make('span', 'm71-honor-tip', this.honor);
    this.honorCurrent = null; this.honorHistory = [];
    this.bottom = this.make('div', 'm7-bottom');
    this.info = this.make('div', 'm7-self-info', this.bottom);
    this.life = this.make('div', 'm7-self-life', this.info);
    this.hpWord = this.image('m7-hp-word', this.info);
    this.hp = this.vital('hp', this.info); this.mp = this.vital('mp', this.info);
    this.mpWord = this.image('m7-mp-word', this.info);
    this.skills = Array.from({length: 4}, (_, index) => this.createSkill(index));
    this.buffs = this.make('div', 'm7-buffs');
    this.signals = ['atk', 'bak', 'mst'].map((kind, index) => {
      const labels = ['Tấn công', 'Rút lui', 'Tập hợp'];
      const button = this.button(`m7-signal m7-signal-${kind}`, labels[index], this.root,
        () => this.onSignal?.(kind));
      return {kind, button, image: this.image('', button)};
    });
    this.relive = this.make('div', 'm7-relive'); this.relive.hidden = true;
    this.reliveBg = this.image('m7-relive-bg', this.relive);
    this.reliveAvatar = this.portraitNode('m7-relive-avatar', this.relive, .25);
    this.killerMessage = this.make('div', 'm7-killer-message', this.relive);
    this.killerTip = this.make('div', 'm7-killer-tip', this.relive);
    this.reliveText = this.make('div', 'm7-relive-text', this.relive);
    this.reliveVip = this.make('div', 'm7-relive-vip', this.relive); text(this.reliveVip, RELIVE_TEXT.vip);
    this.spectate = this.make('div', 'm7-spectate'); this.spectate.hidden = true;
    this.status = this.make('div', 'm7-hud-status'); this.status.hidden = true;
    this.status.setAttribute('role', 'status');
    this.scoreboard = this.make('section', 'm7-scoreboard');
    this.scoreboard.hidden = true;
    this.scoreboard.setAttribute('aria-label', 'Bảng chiến công trận đấu');
    this.scoreboard.dataset.testid = 'm7-battle-scoreboard';
    this.scoreboardOpen = false;
    this.scoreboardKey = null;
    this.surrenderCard = this.make('aside', 'm7-surrender-card');
    this.surrenderCard.hidden = true;
    this.surrenderCard.dataset.testid = 'm7-surrender-card';
    this.surrenderCard.setAttribute('aria-label', 'Bỏ phiếu đầu hàng');
    this.surrenderKey = null;
    this.surrenderState = null;
    this.chatForm = this.make('form', 'm7-chat-input'); this.chatForm.hidden = true;
    this.chatAll = false;
    // One button, as Tab does: own team <-> both teams.
    this.chatChannel = this.button('m7-chat-channel', 'Đổi kênh chat', this.chatForm, () => this.setChatChannel(!this.chatAll));
    this.chatChannel.type = 'button';
    this.chatHint = () => (this.chatAll ? 'Nhắn cho cả 2 đội…' : 'Nhắn cho đội mình…')
      + (this.document.documentElement.classList.contains('bb-is-mobile') ? '' : ' (Tab để đổi kênh)');
    this.setChatChannel = (all, focus = true) => {
      this.chatAll = all;
      this.chatForm.classList.toggle('is-all', all);
      text(this.chatChannel, all ? 'Tất cả' : 'Đội');
      setAttr(this.chatChannel, 'aria-label', all ? 'Đang chat với cả 2 đội, bấm để chat đội mình' : 'Đang chat với đội mình, bấm để chat cả 2 đội');
      this.chatChannel.title = all ? 'Cả 2 đội đều thấy' : 'Chỉ đội mình thấy';
      this.chatInput.placeholder = this.chatHint();
      if (focus) this.chatInput.focus();
    };
    this.chatInput = this.make('input', '', this.chatForm); this.chatInput.type = 'text';
    this.chatInput.dataset.testid = 'm7-battle-chat-input';
    this.setChatChannel(false, false);
    this.chatInput.setAttribute('aria-label', 'Tin nhắn trong trận');
    const ARENA_QUICK_PHRASES = [
      'Tấn công thôi anh em! ⚔️',
      'Rút lui! Cẩn thận! 🛡️',
      'Tập hợp chiếm điểm! 🎯',
      'Cần hỗ trợ gấp! 🆘',
      'Đánh hay quá, GGWP! 🏆',
      'Cảm ơn đồng đội! ❤️',
    ];
    this.quickPop = this.make('div', 'm7-quick-pop', this.chatForm);
    this.quickPop.hidden = true;
    this.quickPop.dataset.testid = 'm7-quick-chat-pop';
    const qHead = this.make('div', 'm7-quick-pop-head', this.quickPop);
    text(qHead, '⚡ Chat nhanh');
    for (const phrase of ARENA_QUICK_PHRASES) {
      const qb = this.button('m7-quick-pop-item', phrase, this.quickPop, () => {
        if (this.onChat && this.last?.connected) this.onChat({text: phrase, channel: 64, everyone: this.chatAll});
        this.closeChatInput();
      });
      qb.type = 'button';
      text(qb, phrase);
    }
    this.quickBtn = this.button('m7-quick-chat-btn', 'Chat nhanh', this.chatForm, () => {
      this.quickPop.hidden = !this.quickPop.hidden;
    });
    this.quickBtn.type = 'button';
    this.quickBtn.dataset.testid = 'm7-quick-chat-btn';
    this.quickBtn.title = 'Câu chat nhanh';
    this.chatSend = this.button('', 'Gửi tin', this.chatForm); this.chatSend.type = 'submit'; text(this.chatSend, 'Gửi');
    this.closeChatInput = () => {
      this.chatInput.value = '';
      this.quickPop.hidden = true;
      this.chatForm.hidden = true;
      this.chatInput.blur();
      this.document.getElementById('battle-canvas')?.focus?.({preventScroll: true});
    };
    this.openChatInput = () => {
      if (this.root.hidden) return;
      this.onInteraction?.();
      this._chatOpenedAt = performance.now();
      this.chatForm.hidden = false;
      this.quickPop.hidden = true;
      this.chatInput.disabled = !this.onChat || !this.last?.connected;
      this.chatSend.disabled = this.chatInput.disabled;
      this.quickBtn.disabled = this.chatInput.disabled;
      this.chatInput.placeholder = this.onChat ? this.chatHint() : 'Chat trong trận chưa được kết nối';
      if (!this.chatInput.disabled) {
        const focusNow = () => { if (!this.chatForm.hidden && !this.chatInput.disabled) this.chatInput.focus(); };
        if (typeof requestAnimationFrame === 'function') requestAnimationFrame(focusNow);
        else setTimeout(focusNow, 0);
      }
    };
    this.listen(this.chatForm, 'submit', event => {
      event.preventDefault(); event.stopPropagation();
      if (performance.now() - (this._chatOpenedAt || 0) < 120) return;
      const content = this.chatInput.value.trim();
      if (content && this.onChat && this.last?.connected) this.onChat({text: content, channel: 64, everyone: this.chatAll});
      this.closeChatInput();
    });
    this.listen(this.chatInput, 'keydown', event => {
      event.stopPropagation();
      if (event.key === 'Tab') { event.preventDefault(); if (!event.repeat) this.setChatChannel(!this.chatAll); return; }
      if (event.key === 'Escape') {
        event.preventDefault();
        this.closeChatInput();
        return;
      }
      if ((event.key === 'Enter' || event.code === 'Enter' || event.code === 'NumpadEnter') && !event.isComposing) {
        event.preventDefault();
        if (performance.now() - (this._chatOpenedAt || 0) < 120) return;
        const content = this.chatInput.value.trim();
        if (content && this.onChat && this.last?.connected) this.onChat({text: content, channel: 64, everyone: this.chatAll});
        this.closeChatInput();
      }
    });
    this.listen(this.chatInput, 'keyup', event => { event.stopPropagation(); });
    const onCaptureKeyDown = event => {
      if (this.root.hidden || event.isComposing || event.ctrlKey || event.altKey || event.metaKey) return;
      const isEnter = event.key === 'Enter' || event.code === 'Enter' || event.code === 'NumpadEnter' || event.keyCode === 13;
      if (!isEnter || event.repeat) return;
      const target = event.target;
      if (target === this.chatInput) return;
      if (/^(INPUT|TEXTAREA|SELECT)$/.test(target?.tagName || '') || target?.isContentEditable) return;
      if (target?.closest?.('.m7-chat-input, .m7-surrender-card, .m7-settings-menu, .robo-settings')) return;
      event.preventDefault();
      event.stopPropagation();
      if (this.chatForm.hidden) this.openChatInput();
      else this.closeChatInput();
    };
    this.listen(this.document, 'keydown', onCaptureKeyDown, true);
    this.listen(this.document, 'keydown', event => {
      if (this.root.hidden || event.isComposing || event.ctrlKey || event.altKey || event.metaKey) return;
      if (event.key === 'Tab' || event.code === 'Tab') {
        if (/^(INPUT|TEXTAREA|SELECT)$/.test(event.target?.tagName || '') || event.target?.isContentEditable) return;
        event.preventDefault();
        if (!this.scoreboardOpen) {
          this.scoreboardOpen = true;
          this.renderScoreboard();
        }
      }
    });
    this.listen(this.document, 'keyup', event => {
      if (this.root.hidden || event.isComposing || event.ctrlKey || event.altKey || event.metaKey) return;
      if (event.key === 'Tab' || event.code === 'Tab') {
        if (this.scoreboardOpen) {
          event.preventDefault();
          this.scoreboardOpen = false;
          this.scoreboard.hidden = true;
        }
        return;
      }
      if (event.key === 'Escape') { this.clearSkillHover(); this.closeChatInput(); this.settingsMenu.hidden = true; this.hideScoreboard(); return; }
    });
    if(this.document.defaultView?.addEventListener)
      this.listen(this.document.defaultView,'blur',()=>{this.clearSkillHover();this.hideScoreboard();});
    this.listen(this.document,'visibilitychange',()=>{if(this.document.hidden){this.clearSkillHover();this.hideScoreboard();}});
  }

  make(tag, className, parent = this.root) { return element(this.document, tag, className, parent); }
  addNativeHighlightFilters() {
    const ns = 'http://www.w3.org/2000/svg';
    const svg = this.document.createElementNS(ns, 'svg');
    svg.setAttribute('class', 'm7-filter-defs'); svg.setAttribute('aria-hidden', 'true');
    svg.setAttribute('width', '0'); svg.setAttribute('height', '0');
    const defs = this.document.createElementNS(ns, 'defs'); svg.append(defs);
    const instance = ++hudInstanceId;
    // GUITools: RGB addition, alpha unchanged. CHighLightButton passes30;
    // TankStateView.onAvatarOver uses getHighLightFilter's default50.
    for (const [name, amount] of [['button', 30], ['avatar', 50]]) {
      const id = `m7-native-highlight-${instance}-${name}`;
      const filter = this.document.createElementNS(ns, 'filter');
      filter.setAttribute('id', id); filter.setAttribute('color-interpolation-filters', 'sRGB');
      const matrix = this.document.createElementNS(ns, 'feColorMatrix');
      const offset = amount / 255;
      matrix.setAttribute('type', 'matrix');
      matrix.setAttribute('values', `1 0 0 0 ${offset} 0 1 0 0 ${offset} 0 0 1 0 ${offset} 0 0 0 1 0`);
      filter.append(matrix); defs.append(filter);
      this.root.style.setProperty(`--m7-highlight-${name}`, `url(#${id})`);
    }
    this.root.append(svg);
  }
  image(className, parent) { const node = this.make('img', className, parent); node.alt = ''; node.draggable = false; return node; }
  listen(target, type, listener, options) { target.addEventListener(type, listener, options); this.listeners.push([target, type, listener, options]); }
  releaseNode(node) {
    const Node = this.document.defaultView?.Node;
    this.listeners = this.listeners.filter(([target, type, listener, options]) => {
      if (target === node || (typeof Node === 'function' && target instanceof Node && node.contains?.(target))) { target.removeEventListener(type, listener, options); return false; }
      return true;
    });
    node.remove();
  }
  button(className, label, parent, onClick) {
    const node = this.make('button', className, parent); node.type = 'button';
    node.title = label; node.setAttribute('aria-label', label);
    this.listen(node, 'pointerdown', event => { event.stopPropagation(); this.onInteraction?.(); });
    if (onClick) this.listen(node, 'click', event => { event.stopPropagation(); onClick(event); });
    return node;
  }
  bindImage(node, name, dimensions = true, suppressed = false) {
    const asset = typeof name === 'object' ? name : roboHudAsset(this.catalog, name);
    const usable = asset?.url && asset.status !== 'missing' && !String(asset.url).endsWith('.swf');
    setProp(node, "hidden", !usable || suppressed);
    if (!usable) { if (name && typeof name === 'string') this.missing.add(name); return null; }
    if (node.getAttribute('src') !== asset.url) node.src = asset.url;
    if (dimensions && finite(asset.width) && finite(asset.height)) {
      setAttr(node, 'width', asset.width); setAttr(node, 'height', asset.height);
    }
    return asset;
  }
  paintModeScore(mode,selfCamp) {
    const style=mode?.style||'alive',home=style==='home',occupy=style==='occupy';
    setAttr(this.score, 'data-mode', style);
    this.bindImage(this.scoreBg,home?'gameboard_bk':occupy?'occupy_bg':'alive_bg');
    for(const [index,node] of [this.scoreLeft,this.scoreRight].entries()){
      const side=index?'right':'left',color=selfCamp===index+1?'blue':'red';
      this.bindImage(node,home?null:`${occupy?'occupy':'alive'}_${side}_${color}`);
      const gauge=this.scoreGauges[index],key=occupy?`scoreblood_${color}${side}`:
        `hoomblood_${color}${(index===0&&color==='blue')||(index===1&&color==='red')?'2':''}`;
      const sequence=(home||occupy)&&this.catalog.effects?.['m8134_'+key];
      const value=mode?.progress?.[index],frame=sequence?.frames?.[Math.max(0,Math.min(99,Math.floor(clamp(value)*100)-1))];
      const sample=frame?{frame,asset:sequence.asset,rasterScale:1}:null;
      const geometry=sample&&nativeHudFrameGeometry(sample,[home?(index?156:48):(index?225:17),home?6:7]);
      const resolved=sample&&this.resolveFrameAsset(sample.asset);
      setProp(gauge, 'hidden', !(geometry&&resolved&&Number.isFinite(value)));
      if(!gauge.hidden)Object.assign(gauge.style,{left:`${geometry.left}px`,top:`${geometry.top}px`,
        width:`${geometry.width}px`,height:`${geometry.height}px`,
        backgroundImage:`url("${typeof resolved==='string'?resolved:geometry.url}")`,
        backgroundPosition:`${geometry.backgroundX}px ${geometry.backgroundY}px`,
        backgroundSize:`${geometry.backgroundWidth}px ${geometry.backgroundHeight}px`});
      this.scoreFlags[index].forEach((flag,n)=>{
        this.bindImage(flag,occupy&&n<(mode.flagCounts?.[index]||0)?`occupy_${color}_${side}_flag`:null);
      });
    }
    this.bindImage(this.scoreHomeFrame,home?'fightstate_bk':null);
    this.bindImage(this.scoreHomeTrack,home?'homeblood_bk':null);
  }
  vital(kind, parent) {
    const bar = this.make('div', `m7-vital m7-vital-${kind}`, parent);
    const clip = this.make('div', 'm7-vital-clip', bar), fill = this.image('', clip);
    const label = this.make('span', 'm7-vital-label', bar);
    return {bar, clip, fill, label};
  }
  portraitNode(className, parent, scale) {
    const node = this.make('div', `m7-avatar ${className}`, parent);
    const view = this.make('div', 'm7-avatar-content', node);
    const image = this.image('', view); node.style.setProperty('--portrait-scale', scale);
    return {node, view, image, layers: []};
  }
  paintPortrait(node, portrait) {
    const animation = portrait?.animation || this.catalog?.effects?.[portrait?.effect];
    if (animation) {
      setProp(node.node, 'hidden', false); setProp(node.image, 'hidden', true);
      this.setAnimation(node, animation, portrait.bitmapOffset || [0, 0], true);
      return;
    }
    this.setAnimation(node, null);
    const asset = this.bindImage(node.image, portrait?.asset);
    setProp(node.node, 'hidden', !asset);
    if (asset) {
      node.image.style.left = `${portrait.bitmapOffset[0]}px`;
      node.image.style.top = `${portrait.bitmapOffset[1]}px`;
    }
  }
  /** The tank's halo behind and in front of its portrait, as in the Garage. `still` (phones, low graphics) shows one frame. */
  paintHalo(node, halo, still) {
    if (node.halo === halo && node.haloStill === still) return;
    node.halo = halo; node.haloStill = still;
    for (const [part, first] of [['bottom', true], ['surface', false]]) {
      if (!node.halos[part]) {
        const view = this.make('div', 'm7-avatar-content m7-halo', node.avatar.node);
        if (first) node.avatar.node.insertBefore(view, node.avatar.view);
        node.halos[part] = {node: node.avatar.node, view, layers: []};
      }
      const target = node.halos[part];
      const sequence = halo?.[part];
      this.setAnimation(target, sequence && still ? {...sequence, frames: sequence.frames.slice(0, 1)} : sequence || null, halo?.[`${part}Anchor`]);
    }
  }
  setAnimation(target, sequence, offset = [0, 0], loop = true, restart = false) {
    if (!sequence) {
      this.animationTargets.delete(target); target.sequence = null;
      (target.layers || []).forEach(layer => { setProp(layer, 'hidden', true); });
      return;
    }
    if (target.sequence !== sequence || restart) {
      target.startedAt = this.last?.now ?? this.document.defaultView?.performance?.now?.() ?? 0;
      target.sequence = sequence;
    }
    target.offset = offset; target.loop = loop;
    target.layers ||= [];
    const length = sequence.layers?.length || 1;
    while (target.layers.length < length) target.layers.push(this.make('span', 'm7-native-frame', target.view || target.node));
    while (target.layers.length > length) target.layers.pop().remove();
    this.animationTargets.add(target);
    this.animateTarget(target, this.last?.now ?? target.startedAt);
  }
  animateTarget(target, now) {
    const elapsed = now - target.startedAt;
    const samples = nativeHudFrames(target.sequence, elapsed, target.loop);
    samples.forEach((sample, index) => {
      const node = target.layers[index], geometry = nativeHudFrameGeometry(sample, target.offset);

      if (!geometry) { setProp(node, 'hidden', true); node.style.backgroundImage = 'none'; return; }
      // The scene store requests an absent page and only returns true after its
      // declared hash and image decode pass. Never let CSS fetch an unready page.
      const resolved = this.resolveFrameAsset(sample.asset);
      const sequence = target.sequence.layers?.[index] || target.sequence;
      const pages = sequence.pages || target.sequence.pages || [];
      if ((sequence.lazyPages ?? target.sequence.lazyPages) && pages.length > 1) {
        const declaredPage = sample.frame.page;
        const currentPage = Number.isInteger(declaredPage) && pages[declaredPage]?.url === sample.asset?.url
          ? declaredPage : pages.findIndex(asset => asset.url === sample.asset?.url);
        // Start loading the next page as soon as the current page is in use.
        // Waiting until12frames before its boundary was too late in page01.
        const next = currentPage >= 0 ? pages[(currentPage + 1) % pages.length] : null;
        if (next?.url && next.url !== sample.asset?.url) this.resolveFrameAsset(next);
      }
      setProp(node, 'hidden', !resolved);
      if (!resolved) { node.style.backgroundImage = 'none'; return; }
      const url = typeof resolved === 'string' ? resolved : geometry.url;
      if (node.drawnFrame === sample.frame && node.drawnUrl === url &&
          node.drawnLeft === geometry.left && node.drawnTop === geometry.top &&
          node.drawnScale === geometry.rasterScale && node.style.backgroundImage !== 'none') return;
      node.drawnFrame = sample.frame; node.drawnUrl = url;
      node.drawnLeft = geometry.left; node.drawnTop = geometry.top; node.drawnScale = geometry.rasterScale;
      node.style.width = `${geometry.width}px`; node.style.height = `${geometry.height}px`;
      node.style.left = `${geometry.left}px`; node.style.top = `${geometry.top}px`;
      // Lazy pages may return the store's live, verified Blob URL so CSS shares
      // the already decoded source rather than fetching a second image URL.
      node.style.backgroundImage = `url("${url}")`;
      node.style.backgroundPosition = `${geometry.backgroundX}px ${geometry.backgroundY}px`;
      node.style.backgroundSize = geometry.backgroundWidth && geometry.backgroundHeight
        ? `${geometry.backgroundWidth}px ${geometry.backgroundHeight}px` : 'auto';
    });
    if (!target.loop && samples.every(sample => !sample)) this.animationTargets.delete(target);
  }
  /** Số khung hình trận thực sự vẽ mỗi giây, làm mới 2 lần/giây. */
  countFps(now) {
    // Ẩn tab hoặc tạm dừng vẽ: đếm lại thay vì hiện số thấp giả.
    if (this.fpsLast == null || now - this.fpsLast > 1000 || now < this.fpsLast) {
      this.fpsFrames = 0; this.fpsSince = this.fpsLast = now; return;
    }
    this.fpsLast = now; this.fpsFrames += 1;
    const elapsed = now - this.fpsSince;
    if (elapsed < 500) return;
    const fps = Math.round(this.fpsFrames * 1000 / elapsed);
    this.fpsFrames = 0; this.fpsSince = now;
    text(this.fps, `${fps} FPS`);
    const color = fps >= 50 ? '' : fps >= 30 ? '#ffd23c' : '#ff5a48';
    if (this.fpsColor !== color) { this.fpsColor = color; this.fps.style.color = color; }
  }

  animate(now) {
    this.countFps(now);
    if (this.root.hidden) return;
    this.animateAnnouncement(now);
    const self = this.last?.state?.actors?.[String(this.last.state.selfObjectId)];
    const version = self && `${self.objectId}:${self.lifeEpoch}:${self.buffPresentation?.sequence || 0}:${self.buffPresentation?.hudSequence || 0}`;
    // Native BuffProxy reacts to ADD/REMOVE/TIME immediately. Reconcile just
    // this small row on the next RAF instead of waiting for the 80ms full HUD.
    if (self && version !== this.buffVersion) this.updateBuffs(self, this.last.catalog, now);
    else this.animateBuffs(now);
    for (const target of this.animationTargets) {
      if (target.node.isConnected === false || !target.sequence) this.animationTargets.delete(target);
      else this.animateTarget(target, now);
    }
  }
  createSkill(index) {
    const button = this.button('m7-skill', 'Kỹ năng', this.bottom, () => {
      const row = this.skillRows?.[index];
      if (row && !button.disabled) this.onCast?.(row.slot);
    });
    let pointerInside=false;
    this.listen(button,'pointerenter',()=>{pointerInside=true;this.previewSkill(index);});
    this.listen(button,'pointerleave',()=>{pointerInside=false;this.clearSkillHover(index);});
    this.listen(button,'pointercancel',()=>{pointerInside=false;this.clearSkillHover(index);});
    this.listen(button,'focus',()=>this.previewSkill(index));
    this.listen(button,'blur',()=>{if(!pointerInside)this.clearSkillHover(index);});
    this.listen(button,'keydown',event=>{if(event.key==='Escape')this.clearSkillHover(index);});
    const icon = this.image('m7-skill-icon', button), shade = this.make('div', 'm7-skill-clock', button);
    const mp = this.image('m7-skill-mp-mask', button), ban = this.image('m7-skill-ban', button);
    const lock = this.image('m7-skill-lock', button), border = this.image('m7-skill-border', button);
    const timer = this.make('span', 'm7-skill-time', button), charge = this.make('span', 'm7-skill-count', button);
    const chargeRing = this.document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    chargeRing.setAttribute('class', 'm7-skill-charge-ring'); chargeRing.setAttribute('viewBox', '0 0 23 23');
    chargeRing.setAttribute('aria-hidden', 'true');
    const circle = this.document.createElementNS('http://www.w3.org/2000/svg', 'circle');
    for (const [name, value] of Object.entries({cx: 11.5, cy: 11.5, r: 10.5, fill: 'none', stroke: '#fff', 'stroke-width': 2})) circle.setAttribute(name, value);
    chargeRing.append(circle); button.append(chargeRing, charge);
    const keycap = this.image('m7-skill-key', button);
    const keytext=this.make('span','m7-skill-key m81-key-text',button);
    const complete = {node: this.make('span', 'm7-skill-fx', button), layers: []};
    const selected = {node: this.make('span', 'm7-skill-fx', button), layers: []};
    return {index, button, icon, shade, mp, ban, lock, border, timer, charge, chargeRing, circle, keycap, keytext, complete, selected};
  }
  previewSkill(index) {
    const row=this.skillRows?.[index],state=this.last?.state,self=state?.actors?.[String(state.selfObjectId)];
    if(this.root.hidden||this.last?.connected===false||!self||self.dead||self.removed||self.hp<=0
        ||state.result||!row?.skill||row.passive||!(Number(row.template?.iRange)>0)){
      this.clearSkillHover();return;
    }
    this.skillHover={index,key:`${row.slot}:${row.skill.skillId}`};
    this.onSkillHover?.(row.slot);
  }
  clearSkillHover(index=null) {
    if(!this.skillHover||(index!==null&&this.skillHover.index!==index))return;
    this.skillHover=null;this.onSkillHover?.(null);
  }
  createRoster(row) {
    const button = this.button('m7-roster-item', row.name, row.camp === 1 ? this.rosterA : this.rosterB,
      () => this.onSelectAccount?.(row.accountId));
    this.listen(button, 'pointerenter', () => this.onPortraitHover?.(row.accountId));
    this.listen(button, 'pointerleave', () => this.onPortraitHover?.(null));
    // Keep canvas focus / the selected E through pointerdown -> click.
    this.listen(button, 'pointerdown', event => { if (event.button === 0) event.preventDefault(); });
    const bg = this.image('m7-roster-bg', button), avatar = this.portraitNode('m7-roster-avatar', button, .27);
    const skin = this.image('m7-roster-skin', button), name = this.make('span', 'm7-roster-name', button);
    const hp = this.make('div', 'm7-roster-hp', button), fill = this.image('', hp);
    const cdBg = this.image('m7-roster-cd-bg', button), cdReady = this.image('m7-roster-cd-ready', button);
    const cd = this.make('span', 'm7-roster-cd', button);
    const bubble = this.make('div', 'm7-roster-bubble', button);
    setProp(bubble, 'hidden', true);
    return {button, bg, avatar, halo: null, halos: {}, skin, name, hp, fill, cdBg, cdReady, cd, bubble};
  }
  resize(width, height) {
    if (width > 0 && height > 0) { this.width = width; this.height = height;
      this.root.style.width = `${width}px`; this.root.style.height = `${height}px`; }
  }
  update(options) {
    const {state, catalog, hudCatalog, now, connected = true, spectator = {},
      remainingSeconds = null, targetScore = null, pingMs = null, killFeed = [], chatMessages = [], chatBubbles = null, halos = null, haloByAccount = null} = options;
    const self = state?.actors?.[String(state.selfObjectId)];
    if (!self || !hudCatalog?.maps?.[String(state.mapId)]) { this.clearSkillHover(); setProp(this.root, 'hidden', true); return; }
    if(!connected||self.dead||self.removed||self.hp<=0||state.result)this.clearSkillHover();
    if (this.last?.state !== state) { this.clear(); }
    this.last = options; this.catalog = hudCatalog; setProp(this.root, 'hidden', false);
    setAttr(this.root, 'data-dead', String(!!self.dead || self.hp <= 0));
    text(this.title, options.mapTitle || catalog?.maps?.[String(state.mapId)]?.name || '');
    this.scoreA.classList.toggle('m7-score-allied', self.camp === 1);
    this.scoreB.classList.toggle('m7-score-allied', self.camp === 2);
    const scoreValue = value => finite(value) ? finite(targetScore) ? Math.min(value, targetScore) : value : '—';
    const modeScore=options.practiceMode?null:modeScoreView(state,catalog,now);
    this.paintModeScore(modeScore,self.camp);
    text(this.scoreA, modeScore?.camp1??scoreValue(state.scores?.camp1)); text(this.scoreB, modeScore?.camp2??scoreValue(state.scores?.camp2));
    text(this.target, modeScore?.label??(finite(targetScore) ? targetScore : '')); text(this.clock, timeText(remainingSeconds));
    text(this.objectiveText, (options.objectiveText || (finite(targetScore) ? `Mục tiêu: ${targetScore}` : ''))+
      (modeScore?.detail?` · ${modeScore.detail}`:''));
    this.objectiveText.title = this.objectiveText.textContent;
    const deathArt=catalog.deathPresentation?.resources;
    for(let camp=1;camp<=2;camp++)for(let index=0;index<2;index++){
      const image=this.deathTrophies[camp-1][index];
      this.bindImage(image,isDeathMap(state.mapId)?deathArt?.[index<(state.scores['camp'+camp]||0)?'trophy1':'trophy2']:null,false);
      setAttr(image, 'width', 26); setAttr(image, 'height', 23);
    }
    const roundBanner=deathBannerView(state,now,options.serverTimeMs);
    setProp(this.roundBanner, 'hidden', !roundBanner);
    if(roundBanner){
      this.bindImage(this.roundImage,deathArt?.[roundBanner.asset],false);
      // Native bitmaps already contain their label; avoid a duplicate caption.
      this.roundImage.alt=roundBanner.text;
      const caption=roundBanner.caption??(roundBanner.asset?'':roundBanner.text);
      text(this.roundCaption,caption);setProp(this.roundCaption, 'hidden', !caption);
      const key=roundBanner.key+':'+roundBanner.asset;
      if(this.roundBannerKey!==key){
        this.roundBannerKey=key;
        this.roundBanner.getAnimations?.().forEach(a=>a.cancel());
        this.roundBanner.animate?.([{opacity:0,transform:'translateX(-50%) scale(.88)'},{opacity:1,transform:'translateX(-50%) scale(1)'}],{duration:260,easing:'cubic-bezier(.16,1,.3,1)',fill:'both'});
      }
    }
    const kda = selfKdaView(state); text(this.kda, `${kda.kills}/${kda.deaths}/${kda.assists}`);
    this.bindImage(this.systemBg, 'top_right_bg'); this.bindImage(this.exitImage, 'system_exit');
    this.bindImage(this.settingsImage, 'system_set');
    text(this.ping, finite(pingMs) ? `${Math.round(pingMs)}ms` : '');
    setProp(this.exit, 'disabled', !this.onExit || !connected); setAttr(this.exit, 'title', this.onExit ? 'Rời trận' : 'Rời trận chưa khả dụng');
    setProp(this.exit, 'hidden', !nativeBattleExitVisible(state));
    setProp(this.surrenderBtn, 'hidden', !this.onSurrenderStart || !connected || !!state.result || !this.exit.hidden);
    if (this.surrenderState?.cooldownSeconds > 0) {
      setProp(this.surrenderBtn, 'disabled', true);
      setAttr(this.surrenderBtn, 'title', `Chờ ${this.surrenderState.cooldownSeconds}s để bỏ phiếu đầu hàng lại`);
    } else if (this.surrenderState?.active) {
      setProp(this.surrenderBtn, 'disabled', true);
      setAttr(this.surrenderBtn, 'title', 'Đang bỏ phiếu đầu hàng');
    } else {
      setProp(this.surrenderBtn, 'disabled', !connected || !!state.result);
      setAttr(this.surrenderBtn, 'title', 'Đề nghị bỏ phiếu đầu hàng');
    }
    setProp(this.settings, 'disabled', !(this.onSettings || this.onSound || this.onFullscreen));
    setProp(this.soundButton, 'disabled', !this.onSound); setProp(this.fullscreenButton, 'disabled', !this.onFullscreen);
    if (typeof options.soundEnabled === 'boolean') text(this.soundButton, options.soundEnabled ? 'Tắt âm thanh' : 'Bật âm thanh');
    this.rosterRows = roboHudRows(state, catalog, hudCatalog, now);
    const low = isLowGraphicsQuality(), still = low || this.document.documentElement.classList.contains('bb-is-mobile');
    const ringed = !!halos && (low || graphicsOptions().halos);
    const wanted = new Set(this.rosterRows.map(row => row.accountId));
    for (const [key, node] of this.rows) if (!wanted.has(key)) { this.releaseNode(node.button); this.rows.delete(key); }
    for (const row of this.rosterRows) {
      let node = this.rows.get(row.accountId);
      if (!node) { node = this.createRoster(row); this.rows.set(row.accountId, node); }
      const parent = row.camp === 1 ? this.rosterA : this.rosterB;
      if (node.button.parentNode !== parent) parent.append(node.button);
      node.button.style.top = `${row.position * 72}px`; setAttr(node.button, 'data-account-id', row.accountId);
      setAttr(node.button, 'data-object-id', row.objectId); setAttr(node.button, 'data-dead', String(row.dead));
      const copy = this.portraitCopyAvailability?.(row.accountId, now);
      const watch = spectator.canSwitch && (spectator.eligibleObjectIds || []).includes(row.objectId);
      setProp(node.button, 'disabled', !this.onSelectAccount || !connected || row.dead || !(watch || copy?.copy && !row.self));
      node.button.classList.toggle('m812-copy-ready', !!copy?.ready);
      setAttr(node.button, 'data-copy-ready', String(!!copy?.ready));
      setAttr(node.button, 'title', copy?.copy && !row.self
        ? `${row.name} · ${copy.ready ? 'Sao chép E: dùng phím E khi trỏ avatar; nếu tắt dùng nhanh, chọn E rồi bấm avatar.' : copy.message || 'Chưa thể sao chép.'}` : row.name);
      this.bindImage(node.bg, 'tankStateBg'); this.paintPortrait(node.avatar, row.portrait);
      this.paintHalo(node, ringed && node.avatar.node.hidden === false
        ? nativeTankHalo(halos, {level: row.tankLevel, haloId: haloByAccount?.[row.accountId]?.haloId}) : null, still);
      const frame = hudCatalog.skinFrames?.[String(row.skinFrameType)];
      this.bindImage(node.skin, row.skinFrameType ? frame?.logical || frame?.url && frame : null);
      text(node.name, row.name); node.name.classList.toggle('m7-vip-name', row.vipLevel > 0);
      this.bindImage(node.fill, row.ally ? 'playerBlueHPBar' : 'playerRedHPBar', false);
      node.hp.style.width = `${56 * ratio(row.hp, row.maxHp)}px`;
      this.bindImage(node.cdBg, 'temateCDBg', true, !row.ally);
      this.bindImage(node.cdReady, 'temateCDready', true, !row.ally || !row.space?.ready);

      text(node.cd, row.ally ? nativeRosterCooldownText(row.space?.remainingMs) : '');
      const bubble = chatBubbles?.get(Number(row.objectId));
      if (bubble && now < bubble.expiresAt) {
        if (node.bubble.textContent !== bubble.text) node.bubble.textContent = bubble.text;
        setProp(node.bubble, 'hidden', false);
        const leftMs = bubble.expiresAt - now;
        node.bubble.style.opacity = leftMs < 450 ? String(Math.max(0, leftMs / 450)) : '1';
      } else {
        if (bubble) chatBubbles.delete(Number(row.objectId));
        if (!node.bubble.hidden) { setProp(node.bubble, 'hidden', true); node.bubble.style.opacity = ''; }
      }
    }
    this.updateVitals(self); this.skillRows = roboHudSkills(state, catalog, hudCatalog, now, this.castAvailability, this.last?.keyBindings);
    this.skillRows.forEach((row, index) => this.updateSkill(this.skills[index], row, connected && !self.dead && !state.result));
    this.updateBuffs(self, catalog, now);
    this.signals.forEach(({kind, button, image}) => {
      this.bindImage(image, `btn_signal_${kind}`); setProp(button, 'disabled', !this.onSignal || !connected);
      setAttr(button, 'title', `${{atk: 'Tấn công', bak: 'Rút lui', mst: 'Tập hợp'}[kind]}${this.onSignal ? '' : ' — tín hiệu chưa được kết nối'}`);
    });
    this.updateFeed(state, catalog, killFeed, now);
    this.updateRelive(state, catalog, self, killFeed, spectator, now);
    this.updateChat(chatMessages);
    if (this.scoreboardOpen) this.renderScoreboard();
    this.renderSurrender();
    text(this.status, options.message || ''); setProp(this.status, 'hidden', !options.message);
  }
  setSurrenderState(data) {
    this.surrenderState = data ? {...data, _receivedAt: performance.now()} : null;
    this.surrenderKey = null;
    this.renderSurrender();
  }
  renderSurrender() {
    const s = this.surrenderState;
    if (!s || !s.active || s.finished || this.root.hidden) {
      this.surrenderCard.hidden = true;
      return;
    }
    const elapsed = Math.max(0, performance.now() - (s._receivedAt || 0));
    const remMs = Math.max(0, (s.remainingMs || 0) - elapsed);
    const remSec = Math.ceil(remMs / 1000);
    const pct = s.durationMs > 0 ? Math.max(0, Math.min(100, (remMs / s.durationMs) * 100)) : 0;
    const key = JSON.stringify([s.initiatorName, s.yes, s.no, s.required, s.total, s.myVote, remSec, s.slots]);
    this.surrenderCard.hidden = false;
    if (this.surrenderKey === key) return;
    this.surrenderKey = key;
    const frag = this.document.createDocumentFragment();
    const head = element(this.document, 'div', 'm7-surr-head');
    const title = element(this.document, 'strong', 'm7-surr-title', head);
    text(title, '🏳 BỎ PHIẾU ĐẦU HÀNG');
    const clock = element(this.document, 'span', 'm7-surr-clock', head);
    text(clock, `${remSec}s`);
    const sub = element(this.document, 'div', 'm7-surr-sub');
    text(sub, `${s.initiatorName || 'Đồng đội'} đề nghị đầu hàng (${s.yes}/${s.required} đồng ý)`);
    const pips = element(this.document, 'div', 'm7-surr-pips');
    for (const slot of (s.slots || [])) {
      const pip = element(this.document, 'span', `m7-surr-pip is-${slot.vote}`, pips);
      pip.title = `${slot.name}: ${slot.vote === 'yes' ? 'Đồng ý' : slot.vote === 'no' ? 'Từ chối' : 'Chưa chọn'}`;
      text(pip, slot.vote === 'yes' ? '✓' : slot.vote === 'no' ? '✕' : '•');
    }
    const bar = element(this.document, 'div', 'm7-surr-bar');
    const fill = element(this.document, 'div', 'm7-surr-fill', bar);
    fill.style.width = `${pct}%`;
    const actions = element(this.document, 'div', 'm7-surr-actions');
    if (s.myVote === 'pending') {
      const yesBtn = this.button('m7-surr-btn is-yes', 'Đồng ý đầu hàng', actions, () => this.onSurrenderVote?.(true));
      setAttr(yesBtn, 'data-testid', 'm7-surrender-yes');
      text(yesBtn, '✓ Đồng ý');
      const noBtn = this.button('m7-surr-btn is-no', 'Từ chối đầu hàng', actions, () => this.onSurrenderVote?.(false));
      setAttr(noBtn, 'data-testid', 'm7-surrender-no');
      text(noBtn, '✕ Từ chối');
    } else {
      const voted = element(this.document, 'span', `m7-surr-voted is-${s.myVote}`, actions);
      text(voted, s.myVote === 'yes' ? 'Bạn đã chọn: Đồng ý · Đang chờ đồng đội…' : 'Bạn đã chọn: Từ chối · Đang chờ đồng đội…');
    }
    frag.append(head, sub, pips, bar, actions);
    this.surrenderCard.replaceChildren(frag);
  }
  hideScoreboard() {
    this.scoreboardOpen = false;
    if (this.scoreboard) this.scoreboard.hidden = true;
  }
  renderScoreboard() {
    if (!this.scoreboardOpen || this.root.hidden || !this.last?.state) {
      this.scoreboard.hidden = true;
      return;
    }
    const model = roboScoreboardModel(this.last.state, this.last.roomId);
    const key = JSON.stringify(model);
    this.scoreboard.hidden = false;
    if (this.scoreboardKey === key) return;
    this.scoreboardKey = key;
    const frag = this.document.createDocumentFragment();
    const buildTeam = (titleText, cls, rows) => {
      const wrap = element(this.document, 'div', `m7-sb-team ${cls}`);
      const h = element(this.document, 'h3', 'm7-sb-title', wrap);
      text(h, titleText);
      const head = element(this.document, 'div', 'm7-sb-row m7-sb-head', wrap);
      for (const col of ['Tên', 'Điểm', 'Diệt địch', 'Sống còn', 'Trợ thủ']) {
        const cell = element(this.document, 'span', 'm7-sb-cell', head);
        text(cell, col);
      }
      for (const row of rows) {
        const line = element(this.document, 'div', `m7-sb-row${row.self ? ' is-self' : ''}`, wrap);
        const cells = [
          ['m7-sb-name', row.name],
          ['m7-sb-pts', row.points],
          ['m7-sb-kills', row.kills],
          ['m7-sb-deaths', row.deaths],
          ['m7-sb-assists', row.assists],
        ];
        for (const [c, val] of cells) {
          const span = element(this.document, 'span', `m7-sb-cell ${c}`, line);
          text(span, val);
        }
      }
      frag.append(wrap);
    };
    buildTeam('Chiến công đội xanh', 'is-blue', model.blue);
    if (model.red.length) buildTeam('Chiến công đội đỏ', 'is-red', model.red);
    const footer = element(this.document, 'div', 'm7-sb-footer');
    text(footer, `Số room: ${model.roomId}`);
    frag.append(footer);
    this.scoreboard.replaceChildren(frag);
  }
  updateVitals(self) {
    const hasMP = self.maxMp > 0; this.info.classList.toggle('m7-has-mp', hasMP);
    this.bindImage(this.hpWord, 'word_hp'); this.bindImage(this.mpWord, 'word_mp', true, !hasMP);
    this.bindImage(this.hp.fill, 'play_bar_l'); this.bindImage(this.mp.fill, 'img_mp_bar_bg');
    this.hp.clip.style.width = `${100 * ratio(self.hp, self.maxHp)}px`;
    this.mp.clip.style.width = `${100 * ratio(self.mp, self.maxMp)}px`;
    text(this.hp.label, `${self.hp}/${self.maxHp}`); text(this.mp.label, `${self.mp}/${self.maxMp}`);
    setProp(this.mp.bar, 'hidden', !hasMP);
    const count = Number(self.lifeCount); const key = `${count}:${this.catalog?.schemaVersion}`;
    if (this.lifeKey !== key) {
      this.lifeKey = key; this.life.replaceChildren();
      const icon = roboHudAsset(this.catalog, 'tankLife');
      if (icon) for (let i = 0; i < (count === -1 ? 1 : Math.max(0, Math.min(count, 12))); i++) {
        const img = this.image('', this.life); this.bindImage(img, icon); img.style.left = `${i * 32}px`;
      }
      if (count === -1) text(this.make('span', 'm7-life-infinity', this.life), '∞');
      this.life.title = count === -1 ? 'Hồi sinh không giới hạn' : finite(count) ? `Số mạng: ${count}` : '';
    }
  }
  updateSkill(node, row, connected) {
    if(this.skillHover?.index===node.index&&(!connected||row.passive
        ||this.skillHover.key!==`${row.slot}:${row.skill?.skillId}`))this.clearSkillHover(node.index);
    node.button.style.left = `${row.x}px`; setAttr(node.button, 'data-slot', row.slot);
    setAttr(node.button, 'data-skill-id', row.skill?.skillId ?? ''); setAttr(node.button, 'data-key', row.key);
    setProp(node.button, 'disabled', !connected || !this.onCast || !row.availability.ready || row.passive);
    const reasons = {unavailable: 'Chưa khả dụng', metadata: 'Chờ dữ liệu kỹ năng', mp: 'Không đủ năng lượng',
      cooldown: 'Đang hồi', control: 'Đang bị khóa', passive: 'Kỹ năng nội tại'};
    const label=`${row.key}: ${row.name}${reasons[row.availability.reason] ? ` · ${reasons[row.availability.reason]}` : ''}`;
    setAttr(node.button, 'aria-label', label);node.button.removeAttribute('title');
    const tooltipKey=row.tooltip?`${row.skill?.skillId}:${row.tooltip.name}:${row.tooltip.description}`:'';
    if(node.tooltipKey!==tooltipKey){
      node.tooltipCleanup?.();node.tooltipKey=tooltipKey;
      node.tooltipCleanup=row.tooltip?bindNativeSkillTooltip(node.button,this.root,row.tooltip,{},
        ()=>({width:this.root.clientWidth||1000,height:this.root.clientHeight||600})):null;
    }
    this.bindImage(node.icon, row.icon, false); this.bindImage(node.border, 'imgSkillCellMask');
    this.bindImage(node.mp, 'MPmask', true, row.availability.reason !== 'mp');
    this.bindImage(node.ban, 'skillBan', true, row.availability.reason !== 'control');
    this.bindImage(node.lock, 'locked', true, !row.locked);
    this.bindImage(node.keycap, row.passive ? null : row.keycap || (row.remapped?null:`keyboard_${row.key}`));
    setProp(node.keytext, 'hidden', row.passive||!row.remapped||!!row.keycap); text(node.keytext,node.keytext.hidden?'':row.key);
    // SkillTool.getCDMilSecMax selects stack cooldown only when native count > 0.
    const duration = Math.max(1, Number(row.skill?.count > 0 ? row.template?.iStackCoolTime : row.template?.iCoolTime) || 1);
    const pausedCd = finite(row.skill?.remainingMs) && row.skill.remainingMs >= 86_400_000;
    const fraction = pausedCd || (row.availability.cooldownIgnored && row.availability.ready) ? 0 : ratio(row.skill?.remainingMs, duration);
    setProp(node.shade, 'hidden', !fraction); node.shade.style.setProperty('--remaining-angle', `${fraction * 360}deg`);
    text(node.timer, row.cooldownText);
    text(node.charge, row.skill?.count > 0 ? `x${row.skill.count}` : '');
    node.chargeRing.style.display = row.skill?.count > 0 ? '' : 'none';
    const chargeProgress = 1 - ratio(row.skill?.nextChargeRemainingMs, Number(row.template?.iCoolTime));
    const circumference = 2 * Math.PI * 10.5;
    setAttr(node.circle, 'stroke-dasharray', `${circumference * chargeProgress} ${circumference}`);
    const ready = connected && row.availability.ready && !row.passive;
    const skillKey = `${row.slot}:${row.skill?.skillId}`;
    if (ready && (!node.wasReady || node.skillKey !== skillKey)) {
      this.setAnimation(node.complete, this.catalog.effects?.skill_complete, [0, 0], true, true);
    } else if (!ready) this.setAnimation(node.complete, null);
    const isSelected = ready && this.last?.selectedSlot === row.slot;
    this.setAnimation(node.selected, isSelected ? this.catalog.effects?.skill_selected : null, [0, -2], true);
    node.wasReady = ready; node.skillKey = skillKey;
  }
  updateBuffs(self, catalog, now) {
    this.buffVersion = `${self.objectId}:${self.lifeEpoch}:${self.buffPresentation?.sequence || 0}:${self.buffPresentation?.hudSequence || 0}`;
    this.buffSource = {objectId: self.objectId, lifeEpoch: self.lifeEpoch,
      nativeOrder: [...(self.buffPresentation?.nativeOrder || Object.values(self.buffs || {}).map(buff => buff.instanceId))],
      buffs: Object.values(self.buffs || {}).map(({instanceId, templateId}) => ({instanceId, templateId})), updatedAt: now};
    const rows = roboHudBuffs(self, catalog, this.catalog?.localizedText);
    const key = JSON.stringify(rows.map(({buff}) => [buff.instanceId, buff.templateId]));
    if (this.buffKey !== key) {
      this.buffKey = key; this.buffs.replaceChildren();
      this.buffNodes = rows.map((row, index) => {
        const node = this.make('span', 'm7-buff', this.buffs); node.style.left = `${2 + index * 36}px`;
        node.tabIndex = 0;
        const tooltip = this.make('aside', 'm7-buff-tooltip', node);
        setProp(tooltip, 'hidden', true); tooltip.setAttribute('role', 'tooltip');
        tooltip.id = `m7-buff-tip-${index}`; node.setAttribute('aria-describedby', tooltip.id);
        const tipName = this.make('strong', 'm7-buff-tip-name', tooltip);
        const tipDescription = this.make('span', 'm7-buff-tip-description', tooltip);
        const show = () => { if (node.isConnected && node.dataset.buffActive === 'true') tooltip.hidden = false; };
        const hide = () => { setProp(tooltip, 'hidden', true); };
        node.addEventListener('pointerenter', show); node.addEventListener('pointerleave', hide);
        node.addEventListener('focus', show); node.addEventListener('blur', hide);
        node.addEventListener('keydown', event => { if (event.key === 'Escape') hide(); });
        const icon = this.image('', node);
        const clock = this.document.createElementNS('http://www.w3.org/2000/svg', 'svg');
        clock.setAttribute('class', 'm7-buff-clock'); clock.setAttribute('viewBox', '0 0 32 32');
        clock.setAttribute('width', '32'); clock.setAttribute('height', '32');
        clock.setAttribute('aria-hidden', 'true'); clock.setAttribute('focusable', 'false');
        const path = this.document.createElementNS('http://www.w3.org/2000/svg', 'path');
        path.setAttribute('fill', '#000'); path.setAttribute('fill-opacity', '.6');
        path.setAttribute('stroke-width', '1'); clock.append(path); node.append(clock);
        const stack = this.make('span', 'm7-buff-stack', node);
        return {node, icon, clock, path, stack, tooltip, tipName, tipDescription, row};
      });
    }
    rows.forEach((row, index) => {
      const view = this.buffNodes[index]; view.row = row;
      setAttr(view.node, 'data-instance-id', String(row.buff.instanceId));
      setAttr(view.node, 'data-template-id', String(row.buff.templateId));
      setAttr(view.node, 'data-buff-active', 'true');
      this.bindImage(view.icon, buffIcon(row.buff.templateId, row.template.resources?.szBuffIcon), false);
      view.node.removeAttribute('title'); setAttr(view.node, 'aria-label', row.title);
      text(view.tipName, row.name || `Buff ${row.buff.templateId}`);
      text(view.tipDescription, row.description || '');
      setProp(view.stack, 'hidden', !row.stackVisible); text(view.stack, row.stackText);
    });
    this.animateBuffs(now);
  }
  animateBuffs(now) {
    for (const view of this.buffNodes || []) {
      const {buff, template} = view.row;
      const elapsed = nativeBuffElapsed(buff, template, now);
      view.drawnAt = now;
      // Diagnostics describe the frame actually painted. A later S1581 may
      // mutate the live BuffInfo before the next RAF has updated its SVG.
      view.drawnBuff = {receivedAt: buff.receivedAt, durationMs: buff.durationMs,
        expiresAt: buff.expiresAt, stackCount: buff.stackCount};
      if (view.elapsed === elapsed) continue;
      view.elapsed = elapsed;
      const geometry = nativeBuffClockGeometry(elapsed);
      view.maskVisible = geometry.visible;
      if (geometry.visible) view.clock.removeAttribute('hidden');
      else setAttr(view.clock, 'hidden', '');
      setAttr(view.path, 'd', geometry.path);
      setAttr(view.path, 'stroke', geometry.outline ? '#000' : 'none');
    }
  }
  updateFeed(state, catalog, feed, now) {
    const entries = feed.filter(event => now - event.receivedAt < 5000
      && state.actors[String(event.killerId)] && state.actors[String(event.victimId)])
      .slice(-3).reverse();
    const key = JSON.stringify(entries.map(event => [event.killerId, event.victimId, event.receivedAt]));
    if (this.feedKey === key) return;
    this.feedKey = key;
    const entryKey = event => `${event.receivedAt}:${event.killerId}:${event.victimId}`;
    const active = new Set(entries.map(entryKey));
    for (const [id, row] of this.feedRows) {
      if (!active.has(id)) { row.remove(); this.feedRows.delete(id); }
    }
    const self = state.actors[String(state.selfObjectId)];
    for (const [position, event] of entries.entries()) {
      const id = entryKey(event), existing = this.feedRows.get(id);
      if (existing) {
        // BattlePvpKillProxy only fades the new row; previous rows stay opaque
        // and TweenLite shifts them to index * native BattleKillFrame.height.
        existing.style.animation = 'none'; existing.style.top = `${position * 30}px`;
        continue;
      }
      const row = this.make('div', 'm7-kill-row', this.feed), bg = this.image('m7-kill-bg', row);
      this.feedRows.set(id, row); row.style.top = `${position * 30}px`;
      this.bindImage(bg, 'bg_battleKill');
      for (const [index, id] of [event.killerId, event.victimId].entries()) {
        if (index === 1) { const icon = this.image('m7-kill-icon', row); this.bindImage(icon, 'kill_icon'); }
        const actor = state.actors[String(id)], character = state.characters?.find(char => char.accountId === actor.accountId);
        if (index === 0) { const portrait = this.portraitNode('m7-kill-avatar-killer', row, .17); this.paintPortrait(portrait, roboPortrait(catalog, this.catalog, actor, character)); }
        const name = this.make('span', `m7-kill-name m7-kill-name-${index === 0 ? 'killer' : 'victim'}`, row);
        text(name, nativeName(actor, character));
        name.style.color = actor.camp === self.camp ? '#28baee' : '#ff0000';
        if (index === 1) { const portrait = this.portraitNode('', row, .17); this.paintPortrait(portrait, roboPortrait(catalog, this.catalog, actor, character)); }
      }
    }
  }
  /** Called every frame alongside native announcer.tick, within HUD asset ownership. */
  updateAnnouncement(cue, catalog, bannerCatalog, now) {
    const phase = nativeHonorPhase(cue, now);
    if (!phase || !this.catalog || !bannerCatalog) { this.hideAnnouncement(); return; }
    if (this.honorCurrent?.eventKey !== cue.eventKey) {
      const map = catalog.maps?.[String(this.last?.state?.mapId)];
      const value = roboKillBannerPresentation(cue, catalog, bannerCatalog, map);
      if (!value) { this.hideAnnouncement(); return; }
      this.honorCurrent = value;
      this.honor.hidden = false; this.honor.dataset.eventKey = value.eventKey;
      this.honor.dataset.reason = value.reason; this.honor.dataset.textKey = value.textKey;
      this.honor.dataset.ally = String(value.isMate);
      this.bindImage(this.honorBg, bannerCatalog.bitmaps.honorBackground, false);
      this.bindImage(this.honorKillerFrame, bannerCatalog.bitmaps[value.isMate ? 'allyFrame' : 'enemyFrame']);
      this.bindImage(this.honorVictimFrame, bannerCatalog.bitmaps[value.isMate ? 'enemyFrame' : 'allyFrame']);
      this.paintPortrait(this.honorKiller, value.killer ? roboPortrait(catalog, this.catalog, value.killer) : null);
      this.paintPortrait(this.honorVictim, value.victim ? roboPortrait(catalog, this.catalog, value.victim) : null);
      this.honorKillerFrame.hidden = this.honorKiller.node.hidden;
      this.honorVictimFrame.hidden = this.honorVictim.node.hidden;
      text(this.honorName, value.name); text(this.honorTip, value.tip);
      // These spans have no padding/width constraint, so bounds measure only
      // the actual localized text. One layout read per cue, never per frame.
      const layout = nativeHonorLayout(this.honorName.getBoundingClientRect().width,
        this.honorTip.getBoundingClientRect().width);
      this.honor.style.width = `${layout.width}px`;
      this.honorName.style.left = `${layout.nameX}px`; this.honorTip.style.left = `${layout.tipX}px`;
      this.honorCurrent.layout = layout;
      this.honorHistory.push({...value, killer: value.killer?.externalId ?? null,
        victim: value.victim?.externalId ?? null});
      if (this.honorHistory.length > 50) this.honorHistory.shift();
    }
    this.animateAnnouncement(now);
  }
  animateAnnouncement(now) {
    const phase = nativeHonorPhase(this.honorCurrent, now);
    if (!phase) { this.hideAnnouncement(); return; }
    this.honor.hidden = false;
    this.honor.style.opacity = String(phase.alpha);
    this.honorName.style.opacity = this.honorTip.style.opacity = String(phase.labelAlpha);
  }
  hideAnnouncement() {
    if (!this.honorCurrent && this.honor.hidden) return;
    this.honor.hidden = true; this.honorCurrent = null;
    for (const target of [this.honorKiller, this.honorVictim]) {
      this.setAnimation(target, null); target.node.hidden = true;
      target.image.removeAttribute('src');
      for (const layer of target.layers) layer.style.backgroundImage = 'none';
    }
    this.honorKillerFrame.hidden = this.honorVictimFrame.hidden = true;
    text(this.honorName, ''); text(this.honorTip, '');
  }
  updateRelive(state, catalog, self, feed, spectator, now) {
    const dead = (self.dead || self.hp <= 0) && !state.result;
    this.relive.hidden = !dead; this.spectate.hidden = !dead;
    if (!dead) { this.deathPresentation = null; return; }
    const respawn = state.respawns?.[String(self.accountId)];
    const seconds = finite(respawn?.expiresAt) ? Math.max(0, Math.ceil((respawn.expiresAt - now) / 1000)) : null;
    // ReliveProxy hides its timer panel on timeout; only server packets revive the actor.
    this.relive.hidden = seconds == null || seconds <= 0;
    const deathKey = `${self.objectId}:${self.lifeEpoch}:${self.deathAt}`;
    if (this.deathPresentation?.key !== deathKey) this.deathPresentation = {key: deathKey, killer: null};
    if (!this.deathPresentation.killer) {
      const event = [...feed].reverse().find(item => item.victimId === self.objectId
        && (self.deathAt == null || item.receivedAt >= self.deathAt - 1000));
      const currentKiller = event && state.actors[String(event.killerId)];
      if (currentKiller) this.deathPresentation.killer = {...currentKiller};
    }
    const killer = this.deathPresentation.killer;
    this.relive.classList.toggle('m7-relive-tank', !!killer);
    this.bindImage(this.reliveBg, killer ? 'relive_bg_pvp' : 'relive_bg_pve');
    const character = killer && state.characters?.find(char => char.accountId === killer.accountId);
    this.paintPortrait(this.reliveAvatar, killer ? roboPortrait(catalog, this.catalog, killer, character) : null);
    const killerTank = killer && catalog?.tanks?.[String(killer.tankId)];
    const killerName = killer && (this.catalog.skinNames?.[String(killer.externalId)] || killerTank?.base?.szName || '');
    text(this.killerMessage, killerName ? RELIVE_TEXT.killed.replace('@text1@', killerName) : '');
    const tip = killerTank?.base?.szKillerTips || '';
    text(this.killerTip, this.catalog.localizedText?.[tip] || tip);
    text(this.reliveText, seconds > 0 ? RELIVE_TEXT.countdown.replace('@num1@', seconds)
      + (self.lifeCount > 0 ? ` ${RELIVE_TEXT.lives.replace('@num1@', self.lifeCount)}` : '') : '');
    const followed = state.actors[String(spectator.followObjectId)];
    text(this.spectate, (isDeathMap(state.mapId)?'Chờ vòng tiếp theo':'')+
      (spectator.mode === 'spectating' && followed ? `${isDeathMap(state.mapId)?' · ':''}Đang theo dõi ${followed.name || ''}` : ''));
  }
  get chatOpen() { return !this.chatForm.hidden; }
  updateChat(messages) {
    const key = JSON.stringify(messages.slice(-4)); if (key === this.chatKey) return;
    this.chatKey = key; this.chatLog.replaceChildren();
    for (const message of messages.slice(-4)) {
      const row = this.make('div', '', this.chatLog);
      row.className = message.everyone ? 'is-all' : 'is-team';
      text(row, typeof message === 'string' ? message : `[${message.everyone ? 'Tất cả' : 'Đội'}] ${message.name ? `${message.name}: ` : ''}${message.text || ''}`);
    }
  }
  clear() {
    this.clearSkillHover();
    this.hideScoreboard();
    this.scoreboardKey = null;
    this.scoreboard.replaceChildren();
    this.surrenderState = null;
    this.surrenderKey = null;
    this.surrenderCard.hidden = true;
    this.surrenderCard.replaceChildren();
    this.root.hidden = true; this.last = null; this.rows.forEach(row => this.releaseNode(row.button)); this.rows.clear();
    this.hideAnnouncement(); this.honorHistory = [];
    this.roundBanner.hidden=true;this.roundBannerKey=null;this.roundBanner.getAnimations?.().forEach(a=>a.cancel());
    this.deathTrophies.flat().forEach(image=>{image.hidden=true;});
    this.rosterRows = []; this.skillRows = []; this.feed.replaceChildren(); this.feedRows.clear(); this.buffs.replaceChildren();
    this.chatLog.replaceChildren(); this.chatForm.hidden = true; this.settingsMenu.hidden = true;
    this.feedKey = this.buffKey = this.chatKey = this.lifeKey = this.buffVersion = null;
    this.buffNodes = []; this.buffSource = null; this.deathPresentation = null;
    this.animationTargets.forEach(target => this.setAnimation(target, null)); this.animationTargets.clear();
    this.skills.forEach(node => { node.wasReady = false; node.skillKey = null;node.tooltipCleanup?.();node.tooltipCleanup=null;node.tooltipKey=null; });
  }
  snapshot() {
    return {visible: !this.root.hidden, scoreboardOpen: !!this.scoreboardOpen, width: this.width, height: this.height,
      killBanner: {visible: !this.honor.hidden, active: this.honorCurrent ? {...this.honorCurrent} : null,
        history: this.honorHistory.map(row => ({...row}))},
      roster: (this.rosterRows || []).map(({portrait, space, ...row}) => ({...row,
        portraitExternal: portrait?.externalId ?? null, portraitLogical: portrait?.logical ?? null,
        spaceRemainingMs: space?.remainingMs ?? null})),
      skills: (this.skillRows || []).map(row => ({key: row.key, slot: row.slot, skillId: row.skill?.skillId ?? null,
        icon: row.icon?.url ?? null, ready: row.availability.ready, reason: row.availability.reason,
        remainingMs: row.skill?.remainingMs ?? null})),
      buffSource: this.buffSource ? {...this.buffSource, nativeOrder: [...this.buffSource.nativeOrder],
        buffs: this.buffSource.buffs.map(buff => ({...buff}))} : null,
      buffs: (this.buffNodes || []).map(({row, elapsed, maskVisible, drawnAt, drawnBuff}) => ({
        instanceId: row.buff.instanceId, templateId: row.buff.templateId,
        icon: buffIcon(row.buff.templateId, row.template.resources?.szBuffIcon).url,
        name: row.name, description: row.description, title: row.title,
        stackCount: drawnBuff?.stackCount, stackText: row.stackText, stackVisible: row.stackVisible,
        elapsedFraction: elapsed, maskVisible, hideExistTime: !!row.template.hudHideExistTime,
        receivedAt: drawnBuff?.receivedAt, durationMs: drawnBuff?.durationMs,
        expiresAt: drawnBuff?.expiresAt, drawnAt})), missingAssets: [...this.missing]};
  }
  destroy() { this.clear(); this.listeners.forEach(([node, type, fn, opt]) => node.removeEventListener(type, fn, opt)); this.listeners = []; this.root.remove(); }
}
