import {SASUKE_FX} from './fx_variants.js';

export const SASUKE_SSS = 3009316;
export const sasukeName = 'Chidori Sharingan';

// Battle atlas v4 (no aura/lightning, 1.28x larger art, crystal glow + metal sheen + flames).
export const sasukeAtlas = {
  url: '/html5/sasuke/atlas.webp?v=4',
  width: 1920,
  height: 1920,
  sha256: '7f433bb694b657d052610faaa1369c1ec7fc6287ef6f4ee71ac582bbcc3c5a0e',
};
export const sasukeShadowAtlas = {
  url: '/html5/sasuke/shadow.webp?v=4',
  width: 480,
  height: 960,
  sha256: 'af9994ca7d928eadb2d004939b8283256c56acf689528ce43c749c5bd52f9249',
};
export const sasukeArcsAtlas = {
  url: '/html5/sasuke/arcs.webp?v=1',
  width: 1344,
  height: 896,
  sha256: '38dda289cd06cc380460f5006d2bc0a8142a884324b5e323663c7d37d8fbff05',
};

export function sasukePortrait(size = 0, animate = false) {
  const image = animate && size >= 55 ? 'garage' : 'portrait';
  return {asset: {url: '/html5/sasuke/' + image + '.webp?v=4', width: 200, height: 200}, bitmapOffset: [0, 0]};
}

const ART_SCALE = 1.28;
const frames = Array.from({length: 144}, (_, i) => ({
  sx: (i % 12) * 160,
  sy: Math.floor(i / 12) * 160,
  w: 160,
  h: 160,
  drawWidth: 140,
  drawHeight: 140,
  offsetX: -70,
  offsetY: -70,
}));
const shadowFrames = Array.from({length: 72}, (_, i) => ({
  sx: (i % 6) * 80,
  sy: Math.floor(i / 6) * 80,
  w: 80,
  h: 80,
  drawWidth: 140,
  drawHeight: 140,
  offsetX: -70,
  offsetY: -70,
}));
const arcFrames = Array.from({length: 24}, (_, i) => ({
  sx: (i % 6) * 224,
  sy: Math.floor(i / 6) * 224,
  w: 224,
  h: 224,
  drawWidth: 196,
  drawHeight: 196,
  offsetX: -98,
  offsetY: -98,
}));
const SHADOW_DX = 6, SHADOW_DY = 9;

export function drawSasukeShadow(view, pos, facing, time, alpha) {
  const i = Math.floor(time * 0.036) % 72;
  return view.drawFrame(sasukeShadowAtlas, shadowFrames[i], pos.x + SHADOW_DX, pos.y + SHADOW_DY, facing, alpha);
}

export function drawSasukeArcs(view, pos, facing, time, alpha) {
  const i = Math.floor(time * 0.024) % 24;
  return view.drawFrame(sasukeArcsAtlas, arcFrames[i], pos.x, pos.y, facing, alpha);
}

export function drawSasuke(view, pos, facing, time, alpha, aim = null) {
  const turret = aim !== null;
  const i = (Math.floor(time * 0.036) % 72) + (turret ? 72 : 0);
  const shift = turret ? (70 * 140 / 1024) * ART_SCALE : 0;
  const x = pos.x - shift * Math.sin(facing);
  const y = pos.y + shift * Math.cos(facing);
  if (!view.drawFrame(sasukeAtlas, frames[i], x, y, aim ?? facing, alpha)) return null;
  return {logical: sasukeAtlas.url, drawn: true, frames: [i]};
}

// ── Basic attack (Sasuke 368100): 4-frame crystal Sharingan dart + 20-frame burst ──
export const sasukeBulletAtlas = {
  url: '/html5/sasuke/bullet.webp?v=1',
  width: 960,
  height: 540,
  sha256: '92f20acb50b02734f36dad4ba49a71cff235259b426cd71aab3867084493b013',
};
export const sasukeHitAtlas = {
  url: '/html5/sasuke/hit.webp?v=1',
  width: 1280,
  height: 1024,
  sha256: '877785ee4ac9beb5c5891d1b55dd6afdab01adcbfd70fa27f0915e3e618b11f5',
};
const SASUKE_BASIC = 368100;
const BULLET_W = 46, BULLET_H = BULLET_W * 540 / 240;
const BULLET_EYE_X = BULLET_W * 120 / 240, BULLET_EYE_Y = BULLET_H * 170 / 540;
const HIT_FRAMES = 20, HIT_FRAME_MS = 1000 / 30, HIT_SIZE = 104;
const hitFrames = Array.from({length: HIT_FRAMES}, (_, i) => ({
  sx: (i % 5) * 256,
  sy: Math.floor(i / 5) * 256,
  w: 256,
  h: 256,
  drawWidth: HIT_SIZE,
  drawHeight: HIT_SIZE,
  offsetX: -HIT_SIZE / 2,
  offsetY: -HIT_SIZE / 2,
}));
const casterExternal = (state, bullet) => Number(bullet.casterExternalId ?? state.actors?.[String(bullet.objectId)]?.externalId);

export function sasukeBullet(view, state, bullet, pos, dest, now) {
  if (Number(bullet.templateId) !== SASUKE_BASIC || casterExternal(state, bullet) !== SASUKE_SSS) return false;
  if (bullet.blownAt != null) return true;
  if (!view.store.image(sasukeBulletAtlas)) {
    view.store.requestImage?.(sasukeBulletAtlas);
    return false;
  }
  const angle = Math.atan2(dest.y - bullet.startY, dest.x - bullet.startX) + Math.PI / 2;
  const age = Math.max(0, (bullet.frozenAt ?? now) - bullet.startedAt);
  const idx = Math.min(3, Math.floor(age / 45));
  view.drawFrame(
    sasukeBulletAtlas,
    {sx: idx * 240, sy: 0, w: 240, h: 540, drawWidth: BULLET_W, drawHeight: BULLET_H, offsetX: -BULLET_EYE_X, offsetY: -BULLET_EYE_Y},
    pos.x,
    pos.y,
    angle,
    1,
  );
  return true;
}

export function addSasukeHit(view, pos, now) {
  if (pos) (view.sasukeHits ??= []).push({pos: {x: pos.x, y: pos.y}, start: now});
}

export function drawSasukeHits(view, now) {
  const list = view.sasukeHits;
  if (!list?.length) return;
  for (let i = list.length - 1; i >= 0; i--) {
    const frame = Math.floor((now - list[i].start) / HIT_FRAME_MS);
    if (frame >= HIT_FRAMES) {
      list.splice(i, 1);
      continue;
    }
    view.drawFrame(sasukeHitAtlas, hitFrames[Math.max(0, frame)], list[i].pos.x, list[i].pos.y, 0, 1);
  }
}

export const isSasukeBasic = (caster, templateId) => Number(caster?.externalId) === SASUKE_SSS && Number(templateId) === SASUKE_BASIC;
export const isSasukeCaster = caster => Number(caster?.externalId) === SASUKE_SSS;

// ── Recoloured Sasuke skill/buff/sceneItem FX (E, Space, R, passive) ──
export function sasukeFxResource(resource, external) {
  if (!resource || Number(external) !== SASUKE_SSS) return resource;
  const logical = typeof resource === 'string' ? resource : resource.logical || resource.url || '';
  const name = String(logical).split('/').pop()?.split('?')[0] || '';
  const variant = SASUKE_FX[name];
  if (!variant) return resource;
  if (variant.png) return {...variant.png, logical: typeof resource === 'string' ? resource : (resource.logical || name)};
  return typeof resource === 'string'
    ? {logical: resource, derived: variant}
    : {...resource, derived: variant};
}

// ── Skill icons (HD icons in /html5/sasuke/icon/) ──
const ICONS = {
  368101: 'buff_zuozhu03.jpg',
  368201: 'skill_zuozhu01.jpg',
  368301: 'skill_zuozhu04.jpg',
  368320: 'skill_zuozhu05.jpg',
  368401: 'skill_zuozhu02.jpg',
  368410: 'skill_zuozhu02.jpg',
};
export function sasukeIcon(external, skill) {
  const file = Number(external) === SASUKE_SSS ? ICONS[Number(skill)] : null;
  return file ? {url: '/html5/sasuke/icon/' + file + '?v=1', width: 96, height: 96} : null;
}

export const sasukeBattleAssets = [
  sasukeAtlas,
  sasukeShadowAtlas,
  sasukeArcsAtlas,
  sasukeBulletAtlas,
  sasukeHitAtlas,
  ...Object.values(SASUKE_FX).map(v => v.png || v.asset).filter(Boolean),
];
