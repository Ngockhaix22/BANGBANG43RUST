import {projectileDestination, visualProjectilePosition, retireProjectile} from './combat_state.js';
import {sceneItemTemplate, sceneItemFrame} from './scene_items.js';
import {actorAppearance, aiNpcTemplate, mapNpcDisplayTemplate} from './tank_appearance.js';
import {nativeDeathFlight} from './m6_visuals.js';
import {nativeKillAnnouncements, NativeAnnouncerQueue} from './m6_announcer.js';
import {NativeEffectClock, isNativeEffectMovie, nativeEffectSample} from './m83_effect_timeline.js';
import {nativeFileFrame} from './m81314_file_timeline.js';
import {isPveMap} from './m81314_protocol.js';
import {OfflinePveEffects, isOfflineBossCue, isLocalDookuSkill} from './m81323_pve_effects.js';
import {isLowGraphicsQuality, graphicsOptions} from './sprite_surface.js';
import {shouldShowHpFloat} from './m7_robo_floats.js';
import {isDekuBasic, isDekuCaster, isDekuRingFx, isDekuSlashFx, isDekuClawFx, isDekuSpaceFx} from './deku/skin.js';
import {isSasukeBasic, isSasukeCaster, sasukeFxResource} from './sasuke/skin.js';
import {skinFxResource} from './skin_fx.js';

const QUIET_HIT_POSTS = new Set([5001, 5002, 5003, 5005]);
// Full asset record (from m81314_assets_catalog.json): the battle catalog does not list this
// sound, so pass a resolved asset that store.source() returns unchanged.
const QUIET_POST_SOUND = Object.freeze({logical: 'zh_CN/sound/npc/nitu_bufen.mp3', mapped: 'zh_CN/sound/npc/nitu_bufen.mp3',
  url: '/rez/zh_CN/sound/npc/nitu_bufen.mp3', exists: true, status: 'ready', bytes: 3499,
  sha256: 'dd4edd5c09e7ae560a1f2c9ccfd78fdd28b25ea96b2e815763f02fee5eb6cb15'});

// ProcessManager.normalTick follows the current TankLoader's 24fps stage.
// This is the source-defined nominal cadence, not a measured Flash runtime FPS.
export const NORMAL_TICK_MS = 1000 / 24;

export function timelineSample(length, elapsedMs, frameMs, loop = false) {
  if (!(length > 0) || !(frameMs > 0)) return null;
  const raw = Math.floor(Math.max(0, elapsedMs) / frameMs);
  return {index: loop ? raw % length : Math.min(length - 1, raw),
    complete: !loop && raw >= length, durationMs: length * frameMs};
}

export function bulletExhibit(catalog, bullet, state = null) {
  // CTank.getBulletExhibitId: native generic 1/17 use the actual cannon.
  if ([1, 17].includes(bullet.templateId)) {
    const appearance = bullet.casterAppearanceState
      ? actorAppearance(catalog, bullet.casterAppearanceState, state).appearance
      : catalog.appearances[String(bullet.casterExternalId)];
    const cannon = appearance?.cannon;
    return catalog.exhibits[String(cannon?.raw.iReuseA || 1)] || null;
  }
  const skill = catalog.skills[String(bullet.templateId)];
  return catalog.exhibits[String(skill?.iBulletEffectId || 0)] || null;
}

export function exhibitLifecycle(exhibit) {
  // Optional bot exhibits may still be raw table rows. The fields have the
  // same source-defined meanings; an unconverted movie cannot crash the scene.
  return exhibit.lifecycle || {layer: Number(exhibit.nEffectLayer) === 1 ? 'below-actors' : 'above-actors',
    needDirection: Boolean(Number(exhibit.iIsNeedDirection)), rotateBlow: Boolean(Number(exhibit.iIsRotateBlow))};
}

/** One sequence from the extracted source, including its native origin. */
export function resourceSequence(store, resource, {kind = 'movie', exhibit = null} = {}) {
  if (!resource) return null;
  const source = store.source(resource), derived = store.derived(resource);
  if (derived?.frames?.length) {
    return {asset: derived.asset, assets: derived.assets, frames: derived.frames,
      frameMs: (derived.timing?.nominalTickMs || NORMAL_TICK_MS)
        * (derived.timing?.ticksPerFrame || 1), derived, source};
  }
  if (/\.swf$/i.test(source?.url || '')) {
    store.recordMissing(source, 'not_converted'); return null;
  }
  if (!/\.(png|jpe?g|webp)$/i.test(source?.url || '')) return null;
  const count = Math.max(1, Number(kind === 'bullet' ? exhibit?.nBulletImageFrame
    : kind === 'explode' ? exhibit?.nExplodeTotalFrame : 1) || 1);
  const width = source.width / count, height = source.height;
  if (!(width > 0) || !(height > 0)) { store.recordMissing(source, 'image_dimensions_unbound'); return null; }
  const offsetX = kind === 'explode' ? -(Number(exhibit?.iExplodeCenterX) || 0)
    : -Math.trunc(width / 2) + (Number(exhibit?.iBulletOffsetX) || 0);
  const offsetY = kind === 'explode' ? -(Number(exhibit?.iExplodeCenterY) || 0)
    : -Math.trunc(height / 2) + (Number(exhibit?.iBulletOffsetY) || 0);
  return {asset: source, source, frames: Array.from({length: count}, (_, index) => ({
    sx: index * width, sy: 0, w: width, h: height, offsetX, offsetY, sourceFrame: index + 1})),
    frameMs: NORMAL_TICK_MS * (Number(kind === 'bullet' ? exhibit?.nBulletRefreshFrame
      : exhibit?.nExplodeRefreshFrame) || 1)};
}

export class BattleEffects {
  constructor(store, onSound = () => {}, onShake = () => {}) {
    this.store = store; this.onSound = onSound; this.onShake = onShake; this.reset();
  }

  reset() {
    this.effects = []; this.floats = []; this.feed = []; this.lastFire = new Map();
    this.history = []; this.nextId = 0; this.played = 0; this.completed = 0;
    this.normalClock = new NativeEffectClock();
    this.chargeSkills = new Map(); this.unstableSkills = new Map();
    this.pveMapMovies = new Set();
    this.offlinePve = new OfflinePveEffects();
    this.announcer = new NativeAnnouncerQueue(this.onSound);
  }

  /** Hắc Bạch Vô Thường skill SFX (m81351 catalog zh_CN/sound/hacbach/hb_<name>.mp3), played from the cast. */
  hacBachSound(catalog, name, position, event, packet) {
    const sfx = catalog.assets?.[`zh_CN/sound/hacbach/hb_${name}.mp3`];
    if (sfx && position) this.onSound(sfx, position, {eventKey: `${event.id}:hb-${name}`, kind: 'skill',
      casterId: packet.casterId, sourceSequence: event.sourceSequence});
  }

  add(resource, position, now, options = {}) {
    if (!resource || !position) return;
    const lowFx = isLowGraphicsQuality() || !graphicsOptions().particles;
    const isTransient = !options.loop && !options.nativeFile && (options.kind === 'fire' || options.kind === 'explode' || options.kind === 'death');
    if (lowFx && isTransient) {
      // In Low Graphics mode, reduce transient particle/explosion/muzzle counts by ~65%
      // and cap concurrent transient effects to keep 5v5 combat silky-smooth.
      this._lowSkipSeq = ((this._lowSkipSeq || 0) + 1) % 3;
      if (options.kind === 'fire' && this._lowSkipSeq !== 0) return;
      if (options.kind === 'explode') {
        let activeTransient = 0;
        for (const eff of this.effects) {
          if (eff.kind === 'fire' || eff.kind === 'explode' || eff.kind === 'death') activeTransient++;
        }
        if (activeTransient >= 8 || (activeTransient >= 4 && this._lowSkipSeq !== 0)) return;
      }
    }
    const sequence = resourceSequence(this.store, resource, options);
    if (!sequence) return;
    const effect = {id: ++this.nextId, logical: sequence.source.logical, sequence,
      x: position.x, y: position.y, startedAt: now, rotation: 0, layer: 'above-actors',
      loop: false, firstDrawAt: null, lastFrame: null, framesDrawn: 0,
      nativeTimeline: isNativeEffectMovie(sequence), startNormalTick: null,
      normalTicks: 0, playbackStartedAt: null, ...options};
    if (lowFx && isTransient) {
      effect.lowShortLifetimeMs = options.kind === 'death' ? 520 : 340;
    }
    if(sequence.derived?.presentationRotation==='per-instance-random')effect.rotation+=Math.random()*Math.PI*2;
    this.effects.push(effect); this.played += 1;
    // EffectLayer indexes only the caster-side CMovieClipLite, never the
    // independent destination explosion. A later movie replaces this key.
    if (effect.kind === 'skill') {
      if (effect.charge && effect.exhibitId) {
        const key = `${effect.exhibitId}:${effect.casterId}`;
        if (this.chargeSkills.has(key)) this.removeIndexed(this.chargeSkills, key, now, 'replaced');
        this.chargeSkills.set(key, effect);
      } else if (effect.loop) {
        const key = `${effect.skillId}:${effect.casterId}`;
        if (this.unstableSkills.has(key)) this.removeIndexed(this.unstableSkills, key, now, 'replaced');
        this.unstableSkills.set(key, effect);
      }
    }
    // Optional bot resources are loaded lazily. Required Quan Vu assets are
    // already decoded before C552, so execute movies do not start half-loaded.
    this.store.loadResource(resource).catch(() => {});
    return effect;
  }

  remove(predicate, now, reason) {
    this.effects = this.effects.filter(effect => {
      if (!predicate(effect)) return true;
      this.finish(effect, now, reason); return false;
    });
  }

  finish(effect, now, reason = 'timeline-complete') {
    const chargeKey = `${effect.exhibitId}:${effect.casterId}`;
    const unstableKey = `${effect.skillId}:${effect.casterId}`;
    if (this.chargeSkills.get(chargeKey) === effect) this.chargeSkills.delete(chargeKey);
    if (this.unstableSkills.get(unstableKey) === effect) this.unstableSkills.delete(unstableKey);
    this.history.push({id: effect.id, logical: effect.logical, kind: effect.kind,
      exhibitId: effect.exhibitId ?? null,
      skillId: effect.skillId ?? null, casterId: effect.casterId ?? null,
      targetId: effect.targetId ?? null, x: effect.x, y: effect.y,
      startedAt: effect.startedAt, endedAt: now, reason,
      firstDrawAt: effect.firstDrawAt, lastFrame: effect.lastFrame,
      frameCount: effect.sequence.frames.length, framesDrawn: effect.framesDrawn,
      nativeTimeline: effect.nativeTimeline, playbackStartedAt: effect.playbackStartedAt,
      normalTicks: effect.normalTicks,
      expectedDurationMs: effect.nativeTimeline
        ? nativeEffectSample(effect.sequence.frames.length, 0, effect.loop).durationMs
        : effect.sequence.frameMs * (['scene-item-remove', 'npc-birth'].includes(effect.kind)
        ? Math.max(0, effect.sequence.frames.length - 1) : effect.sequence.frames.length)});
    if (this.history.length > 200) this.history.shift();
    if (reason === 'timeline-complete') this.completed += 1;
  }

  removeIndexed(index, key, now, reason) {
    const effect = index.get(key);
    if (!effect) return;
    index.delete(key);
    this.remove(value => value === effect, now, reason);
  }

  consume(events, state, geometry) {
    const catalog = this.store.catalog;
    this.offlinePve.consume(events, state);
    for (const event of events) {
      const now = event.receivedAt;
      // This exact offline boss uses its explicitly labelled geometric cue.
      // Native136 has no converted movie; don't report it as a failed download
      // or borrow another tank's art. Every other native FX path is untouched.
      if (isOfflineBossCue(event, state)) continue;
      if (event.kind === 'fire') {
        this.lastFire.set(event.packet.objectId, now);
        const bullet = state.projectiles[String(event.packet.bulletId)] || event.packet;
        const exhibit = bulletExhibit(catalog, bullet, state);
        const fireCaster = state.actors?.[String(event.packet.objectId)] || state.objects?.[String(event.packet.objectId)];
        const fireTemplate = Number(bullet?.templateId ?? event.packet?.templateId);
        // Hắc Bạch Vô Thường (10000121): its own orb-and-chain bullet art (drawn by battle_view)
        if (Number(fireCaster?.tankId) === 10000121 && fireTemplate === 382100) {
          const fl = Array.isArray(fireCaster.buffs) ? fireCaster.buffs : Object.values(fireCaster.buffs || {});
          const form = fl.some(b => Number(b?.templateId ?? b?.buffId) === 397102) ? 'black' : 'white';
          const sfx = catalog.assets?.[`zh_CN/sound/hacbach/hb_basic_${form}.mp3`] || exhibit?.resources?.szFireSound;
          if (sfx) this.onSound(sfx, event.casterPosition,
            {eventKey: `${event.id}:fire`, kind: 'fire', casterId: event.packet.objectId,
              sourceSequence: event.sourceSequence, normalFire: fireTemplate === 382100});
          continue;
        }
        if (Number(fireCaster?.tankId) === 10000118 && (fireTemplate === 351100 || fireTemplate === 351301)) {
          const rot = angle(event.packet.startX, event.packet.startY, event.packet.destX, event.packet.destY);
          this.onLongVuongBasicFire?.(event.casterPosition, rot, now);
          const sfx = fireTemplate === 351301
            ? (catalog.assets?.['zh_CN/sound/giao_long/gl_skill_space_charge.wav'] || catalog.assets?.['zh_CN/sound/bullet/suolong_r_01.mp3'])
            : (catalog.assets?.['zh_CN/sound/giao_long/gl_basic.wav'] || exhibit?.resources?.szFireSound);
          if (sfx) this.onSound(sfx, event.casterPosition,
            {eventKey: `${event.id}:fire`, kind: 'fire', casterId: event.packet.objectId,
              sourceSequence: event.sourceSequence, normalFire: fireTemplate === 351100});
          continue;
        }
        if (exhibit) {
          const lifecycle = exhibitLifecycle(exhibit);
          if (!exhibit.resources && (exhibit.szBulletImage || exhibit.szFireEffectSwf))
            this.store.recordMissing(`exhibit:${exhibit.nBulletId}`, 'binding_pending');
          this.onSound(exhibit.resources?.szFireSound, event.casterPosition,
            {eventKey: `${event.id}:fire`, kind: 'fire', casterId: event.packet.objectId,
              sourceSequence: event.sourceSequence, normalFire: Number(exhibit.iIsSkill) !== 1});
          this.add(exhibit.resources?.szFireEffectSwf, event.casterPosition, now, {
            kind: 'fire', casterId: event.packet.objectId, layer: lifecycle.layer,
            rotation: lifecycle.needDirection ? angle(event.packet.startX, event.packet.startY,
              event.packet.destX, event.packet.destY) : 0});
        }
      } else if (event.kind === 'skill') {
        const packet = event.packet, skill = catalog.skills[String(packet.skillId)];
        if (!skill) { this.store.recordMissing(`skill:${packet.skillId}`, 'binding_absent'); continue; }
        const skillCaster = state.actors?.[String(packet.casterId)] || state.objects?.[String(packet.casterId)];
        // Hắc Bạch Vô Thường (10000121) R = form swap on Hikari's R id (server hacbach_actions): no Hikari art
        if (Number(skillCaster?.tankId) === 10000121 && Number(packet.skillId) === 382401) {
          if (packet.isReady === 1) {
            this.onHacBachSwap?.(packet.casterId, event.casterPosition, now);
            this.hacBachSound(catalog, 'r', event.casterPosition, event, packet);
          }
          continue;
        }
        // Hắc Bạch Vô Thường E (Bạch shield) on Hikari's E id: the dome is drawn per shielded tank (buff 397201)
        if (Number(skillCaster?.tankId) === 10000121 && Number(packet.skillId) === 382201) {
          // Hắc form E = Vong Hồn Phong Ấn: the soul vortex at the aim point (Bạch form E: the dome is buff-driven)
          const sl = Array.isArray(skillCaster.buffs) ? skillCaster.buffs : Object.values(skillCaster.buffs || {});
          const black = sl.some(b => Number(b?.templateId ?? b?.buffId) === 397102);
          if (packet.isReady === 1) {
            if (black) this.onHacBachVortex?.(event.endPosition || event.casterPosition, now);
            this.hacBachSound(catalog, black ? 'e_black' : 'e_white',
              black ? (event.endPosition || event.casterPosition) : event.casterPosition, event, packet);
          }
          continue;
        }
        // Hắc Bạch Vô Thường Space (Bạch purify) on Hikari's Space id: wave + dome at the caster
        if (Number(skillCaster?.tankId) === 10000121 && Number(packet.skillId) === 382301) {
          // Bạch form: purify ring; Hắc form: Quỷ Thủ Âm Giới (gate -> hand -> strike at the aim point)
          const sl = Array.isArray(skillCaster.buffs) ? skillCaster.buffs : Object.values(skillCaster.buffs || {});
          const black = sl.some(b => Number(b?.templateId ?? b?.buffId) === 397102);
          if (packet.isReady === 1) {
            if (black) this.onHacBachHand?.(packet.casterId, event.casterPosition, event.endPosition || event.casterPosition, now);
            else this.onHacBachPurify?.(packet.casterId, event.casterPosition, now);
            this.hacBachSound(catalog, black ? 'space_black' : 'space_white', event.casterPosition, event, packet);
          }
          continue;
        }
        // Madara (10000120) Space: Infinite Tsukuyomi - eye on Madara, marked zone, red dome burst
        if (Number(skillCaster?.tankId) === 10000120 && Number(packet.skillId) === 351301) {
          if (packet.isReady === 1) {
            this.onMadaraTsukuyomi?.(packet.casterId, event.casterPosition, event.endPosition || event.casterPosition, now);
            // genjutsu voice + dome burst at 1.3 s (tools/tank_anim/madara_space_sfx.py)
            const sfx = catalog.assets?.['zh_CN/sound/madara/md_space.mp3'] || catalog.assets?.['zh_CN/sound/bullet/suolong_r_01.mp3'];
            if (sfx) this.onSound(sfx, event.casterPosition,
              {eventKey: `${event.id}:md-space`, kind: 'skill', casterId: packet.casterId, sourceSequence: event.sourceSequence});
          }
          continue;
        }
        // Madara (10000120) E: hand seals + fire stream toward the aim + explosion (server madara_actions)
        if (Number(skillCaster?.tankId) === 10000120 && Number(packet.skillId) === 351201) {
          if (packet.isReady === 1) {
            this.onMadaraFire?.(packet.casterId, event.casterPosition, event.endPosition || event.casterPosition, now);
            const sfx = catalog.assets?.['zh_CN/sound/bullet/suolong_e.mp3'];
            if (sfx) this.onSound(sfx, event.casterPosition,
              {eventKey: `${event.id}:md-e`, kind: 'skill', casterId: packet.casterId, sourceSequence: event.sourceSequence});
          }
          continue;
        }
        // Madara (10000120) R: the ready event raises Susanoo; the waves themselves are projectile 351411
        if (Number(skillCaster?.tankId) === 10000120 && Number(packet.skillId) === 351401) {
          if (packet.isReady === 1) {
            this.onMadaraSusanoo?.(packet.casterId, event.casterPosition, event.endPosition, now);
            const sfx = catalog.assets?.['zh_CN/sound/bullet/suolong_e.mp3'];
            if (sfx) this.onSound(sfx, event.casterPosition,
              {eventKey: `${event.id}:md-r`, kind: 'skill', casterId: packet.casterId, sourceSequence: event.sourceSequence});
          }
          continue;
        }
        const hideZoroFx = Number(skillCaster?.tankId) === 10000118 && Number(packet.skillId) >= 351000 && Number(packet.skillId) < 352000;
        if (hideZoroFx && Number(packet.skillId) === 351121) {
          const pos = event.endPosition || event.casterPosition;
          this.onLongVuongExplode?.(pos, now);
          const sfx1 = catalog.assets?.['zh_CN/sound/giao_long/gl_passive_5rage.wav'] || catalog.assets?.['zh_CN/sound/bullet/blow/suolong_p_02.mp3'];
          if (sfx1) this.onSound(sfx1, pos,
            {eventKey: `${event.id}:lv-explode`, kind: 'explode', casterId: packet.casterId, sourceSequence: event.sourceSequence});
          continue;
        }
        if (hideZoroFx && Number(packet.skillId) === 351201 && packet.isReady !== 1) {
          const endPos = event.endPosition || event.casterPosition;
          this.onLongVuongSkillE?.(event.casterPosition, endPos, now);
          const sfx1 = catalog.assets?.['zh_CN/sound/giao_long/gl_skill_e.mp3'] || catalog.assets?.['zh_CN/sound/bullet/suolong_e.mp3'];
          if (sfx1) this.onSound(sfx1, event.casterPosition,
            {eventKey: `${event.id}:lv-e`, kind: 'skill', casterId: packet.casterId, sourceSequence: event.sourceSequence});
          continue;
        }
        if (hideZoroFx && Number(packet.skillId) === 351301) {
          const pos = event.endPosition || event.casterPosition;
          if (packet.isReady === 1) {
            this.onLongVuongSpaceCharge?.(pos, now);
            const sfx = catalog.assets?.['zh_CN/sound/giao_long/gl_skill_space_charge.wav'] || catalog.assets?.['zh_CN/sound/bullet/suolong_r_01.mp3'];
            if (sfx) this.onSound(sfx, pos,
              {eventKey: `${event.id}:lv-space-charge`, kind: 'charge', casterId: packet.casterId, sourceSequence: event.sourceSequence});
          } else {
            this.onLongVuongSpaceSlam?.(pos, now);
            const sfx1 = catalog.assets?.['zh_CN/sound/giao_long/gl_skill_space_explode.wav'] || catalog.assets?.['zh_CN/sound/bullet/suolong_r_02.mp3'];
            if (sfx1) this.onSound(sfx1, pos,
              {eventKey: `${event.id}:lv-space-slam`, kind: 'explode', casterId: packet.casterId, sourceSequence: event.sourceSequence});
            this.onShake(2, packet.casterId, now, pos);
          }
          continue;
        }
        const charge = packet.isReady === 1;
        // EffectLayer.onNotifyUseSkill only enters the execute branch when
        // the primary execute exhibit exists. Charge-only swipes (including
        // Yang Jian Space1/2) keep playing after the server's ready deadline.
        const execute = !charge && !!skill.iSkillEffectId;
        const ids = charge ? [skill.iChargeEffectId]
          : execute ? [skill.iSkillEffectId, skill.iSkillEffectId2] : [];
        for (const exhibitId of ids.filter(Boolean)) {
          const exhibit = catalog.exhibits[String(exhibitId)];
          if (!exhibit) { this.store.recordMissing(`exhibit:${exhibitId}`, 'binding_absent'); continue; }
          const lifecycle = exhibitLifecycle(exhibit);
          if (!exhibit.resources && (exhibit.szFireEffectSwf || exhibit.szExplodeFileName))
            this.store.recordMissing(`exhibit:${exhibitId}`, 'binding_pending');
          const options = {kind: 'skill', exhibitId, skillId: packet.skillId, casterId: packet.casterId,
            targetId: packet.targetId, charge, loop: !charge && !!skill.willRemoveByServer,
            layer: lifecycle.layer,
            rotation: lifecycle.needDirection
              ? angle(packet.startX, packet.startY, packet.x, packet.y) : 0};
          if (!hideZoroFx) {
            const skillCaster = state.actors?.[String(packet.casterId)] || state.objects?.[String(packet.casterId)];
            const dekuCast = isDekuCaster(skillCaster);
            const sasukeExt = skillCaster?.externalId ?? 0; // any skin with recoloured FX (Sasuke, Triệu Vân)
            if (dekuCast && isDekuRingFx(exhibit)) {
              this.onDekuSkillFx?.('ring', event.casterPosition, packet.casterId, now);
            } else if (dekuCast && isDekuSlashFx(exhibit)) {
              this.onDekuSkillFx?.('slash', event.casterPosition, packet.casterId, now);
            } else {
              this.add(skinFxResource(exhibit.resources?.szFireEffectSwf, sasukeExt), event.casterPosition, now, options);
            }
            if (dekuCast && isDekuSpaceFx(exhibit)) {
              this.onDekuSkillFx?.('space', event.endPosition, packet.casterId, now);
            } else if (dekuCast && isDekuClawFx(exhibit)) {
              this.onDekuSkillFx?.('claw', event.endPosition, packet.casterId, now);
            } else {
              this.add(skinFxResource(exhibit.resources?.szExplodeFileName, sasukeExt), event.endPosition, now, {
                ...options, kind: 'explode', exhibit, loop: false, layer: 'above-actors',
                // Preserve EffectLayer's existing startX/startX expression for
                // rotating skill-destination movies; Quan Vu's flag is false.
                rotation: lifecycle.rotateBlow
                  ? angle(packet.startX, packet.startX, packet.x, packet.y) : 0});
            }
          }
          this.onSound(exhibit.resources?.szFireSound, event.casterPosition,
            {eventKey: `${event.id}:skill:${exhibitId}`, kind: charge ? 'charge' : 'skill',
              casterId: packet.casterId, sourceSequence: event.sourceSequence});
        }
        if (execute && skill.iChargeEffectId) this.removeIndexed(this.chargeSkills,
          `${skill.iChargeEffectId}:${packet.casterId}`, now, 'charge-finished');
      } else if (event.kind === 'skillStopped') {
        // MSG_NOTIFY_SKILL_STOP removes the unstable execute key only. It
        // does not remove a finite charge movie or an impact at the target.
        this.removeIndexed(this.unstableSkills, `${event.skillId}:${event.casterId}`, now, 'server-stop');
        if (isLocalDookuSkill(event, state)) {
          const charge = catalog.skills[String(event.skillId)]?.iChargeEffectId;
          if (charge) this.removeIndexed(this.chargeSkills, `${charge}:${event.casterId}`, now, 'server-stop');
        }
      } else if (event.kind === 'projectileBlow') {
        const bullet = event.bullet, skill = catalog.skills[String(bullet.templateId)];
        const exhibit = bulletExhibit(catalog, bullet, state);
        const destination = projectileDestination(bullet, skill, geometry);
        const position = visualProjectilePosition(bullet, now, destination);
        const blowCaster = state.actors?.[String(bullet.objectId)] || state.objects?.[String(bullet.objectId)];
        // Hắc Bạch Vô Thường (10000121): the basic shot bursts as its yin-yang orb
        if (Number(blowCaster?.tankId) === 10000121 && Number(bullet.templateId) === 382100) {
          const bl = Array.isArray(blowCaster.buffs) ? blowCaster.buffs : Object.values(blowCaster.buffs || {});
          this.onHacBachBlow?.(position, angle(bullet.startX, bullet.startY, destination.x, destination.y), now,
            bl.some(b => Number(b?.templateId ?? b?.buffId) === 397102));            // Hắc form: violet burst
          const sfx = exhibit?.resources?.szExplodeSound;
          if (sfx) this.onSound(sfx, position,
            {eventKey: `${event.id}:blow`, kind: 'impact', casterId: bullet.objectId, sourceSequence: event.sourceSequence});
          retireProjectile(state, bullet.bulletId);
          continue;
        }
        // Madara (10000120): an empowered basic shot bursts as a blue fire orb instead of Zoro's hit
        if (Number(blowCaster?.tankId) === 10000120 && (Number(bullet.templateId) === 351100 || Number(bullet.templateId) === 351411)
            && this.onMadaraBlow?.(bullet, blowCaster, position, angle(bullet.startX, bullet.startY, destination.x, destination.y), now)) {
          const sfx = exhibit?.resources?.szExplodeSound;
          if (sfx) this.onSound(sfx, position,
            {eventKey: `${event.id}:blow`, kind: 'impact', casterId: bullet.objectId, sourceSequence: event.sourceSequence});
          retireProjectile(state, bullet.bulletId);
          continue;
        }
        if (Number(blowCaster?.tankId) === 10000118 && (Number(bullet.templateId) === 351100 || Number(bullet.templateId) === 351301)) {
          if (Number(bullet.templateId) === 351301) {
            this.onLongVuongSpaceBlow?.(position, angle(bullet.startX, bullet.startY, destination.x, destination.y), now);
            const sfx = catalog.assets?.['zh_CN/sound/bullet/suolong_r_02.mp3'] || exhibit?.resources?.szExplodeSound;
            if (sfx) this.onSound(sfx, position,
              {eventKey: `${event.id}:blow`, kind: 'impact', casterId: bullet.objectId, sourceSequence: event.sourceSequence});
          } else {
            this.onLongVuongBasicHit?.(position, now);
            const sfx = exhibit?.resources?.szExplodeSound || catalog.assets?.['zh_CN/sound/bullet/blow/suolong_p_02.mp3'];
            if (sfx) this.onSound(sfx, position,
              {eventKey: `${event.id}:blow`, kind: 'impact', casterId: bullet.objectId, sourceSequence: event.sourceSequence});
          }
          retireProjectile(state, bullet.bulletId);
          continue;
        }
        if (isDekuBasic(blowCaster, bullet.templateId)) {
          this.onDekuBasicHit?.(position, now);
          const sfx = exhibit?.resources?.szExplodeSound;
          if (sfx) this.onSound(sfx, position,
            {eventKey: `${event.id}:blow`, kind: 'impact', casterId: bullet.objectId, sourceSequence: event.sourceSequence});
          retireProjectile(state, bullet.bulletId);
          continue;
        }
        if (isSasukeBasic(blowCaster, bullet.templateId)) {
          this.onSasukeBasicHit?.(position, now);
          const sfx = exhibit?.resources?.szExplodeSound;
          if (sfx) this.onSound(sfx, position,
            {eventKey: `${event.id}:blow`, kind: 'impact', casterId: bullet.objectId, sourceSequence: event.sourceSequence});
          retireProjectile(state, bullet.bulletId);
          continue;
        }
        if (exhibit) {
          this.add(skinFxResource(exhibit.resources?.szExplodeFileName, blowCaster?.externalId ?? bullet.casterExternalId), position, now, {kind: 'explode', exhibit,
            rotation: exhibitLifecycle(exhibit).rotateBlow
              ? angle(bullet.startX, bullet.startY, destination.x, destination.y) : 0});
          this.onSound(exhibit.resources?.szExplodeSound, position,
            {eventKey: `${event.id}:blow`, kind: 'impact', casterId: bullet.objectId, sourceSequence: event.sourceSequence});
          this.onShake(Number(exhibit.nShakeType), bullet.objectId, now);
        }
        if (Number(exhibit?.nBulletLoopType) !== 2) retireProjectile(state, bullet.bulletId);
      } else if (event.kind === 'objectRemoved') {
        const object = event.objectState || state.objects?.[String(event.objectId)];
        this.lastFire.delete(event.objectId);
        const template = sceneItemTemplate(catalog, object);
        // EffectLayer listens to ITEM_REMOVE, never ITEM_OVERTIME. It plays
        // one movie at ObjInfo coordinates, without cover rotation/centering.
        if (event.reason === 'removed' && template?.resources?.szRemoveSwf) this.add(
          skinFxResource(template.resources.szRemoveSwf, object?.ownerExternalIdAtSnapshot ?? state.actors?.[String(object?.ownerId)]?.externalId),
          event.position, now, {kind: 'scene-item-remove', targetId: event.objectId,
            layer: 'above-actors', loop: false});
        if (event.reason === 'removed') this.sceneItemSound(event, object, state, 'szRemoveMp3', 'scene-item-remove');
        if (template) this.onShake(Number(template.nShakeType), object.ownerId, now, event.position);
        if(object&&(object.objectId>>>26)===3&&state.roomType===4&&isPveMap(state.mapId)){
          const npc=mapNpcDisplayTemplate(catalog,geometry.map||catalog.maps[String(state.mapId)],object,state);
          if(Number(npc?.raw?.iDestoryPlayType??npc?.iDestoryPlayType)===1){
            const lifeEpoch=event.lifeEpoch??object.lifeEpoch;
            const key=`${object.objectId}:${lifeEpoch}`;
            if(!this.pveMapMovies.has(key)){
              this.pveMapMovies.add(key);
              // MapLayerBase.onNpcRemove uses a plain CLoader at the native
              // origin, retained below actors until this map is released.
              this.add(npc.resources?.szDestorySwf,event.position,now,
                {kind:'pve-map-file',layer:'map-base',nativeFile:true,nativeTimeline:false,
                  autoCenter:false,casterId:object.objectId,lifeEpoch,loop:true});
            }
          }
        }
        if (aiNpcTemplate(catalog, object)) {
          this.actorDeath(event, state);
          const ai = aiNpcTemplate(catalog, object);
          const normalAppearance = catalog.appearances[String(catalog.aiArms[String(ai.nArmsId)]?.exhibitId)];
          this.onShake(Number(normalAppearance?.raw?.nShakeType), object.ownerId, now, event.position);
        }
      } else if (event.kind === 'hpChange' && event.packet?.delta && shouldShowHpFloat(event, {
        resolveMapNpcTemplate: (objectId, fallbackTemplateId) => {
          const obj = state.objects?.[String(objectId)]
            || (fallbackTemplateId != null ? {objectId, templateId: fallbackTemplateId} : null);
          return obj ? (mapNpcDisplayTemplate(catalog, this.prepared?.map, obj, state)
            || this.prepared?.map?.npcTemplates?.[String(obj.templateId)] || null) : null;
        },
      })) {
        this.floats.push({startedAt: now, position: event.position,
          delta: event.packet.delta, fury: event.packet.fury});
      } else if (event.kind === 'modelHpUpdate') {
        this.modelHpSound(event, state, geometry);
        if (event.campAced) this.announcer.add([{reason: 'aced', key: 'MP3_ACED'}], event,
          catalog.battleAudio?.announcer);
      } else if (event.kind === 'sceneItemAdded') {
        this.sceneItemSound(event, event.objectState, state, 'szCoverMp3', 'scene-item-add');
      } else if (event.kind === 'selfRelive') {
        this.onSound(catalog.battleAudio?.selfRelive, null,
          {eventKey: `${event.id}:self-relive`, kind: 'self-relive', objectId: event.objectId,
            sourceSequence: event.sourceSequence});
      } else if (event.kind === 'buffAdded') {
        const bActor = state.actors?.[String(event.objectId)] || state.objects?.[String(event.objectId)];
        const buffSfx = (Number(bActor?.tankId) === 10000118 && Number(event.buff.templateId) === 351401)
          ? (catalog.assets?.['zh_CN/sound/giao_long/gl_skill_r.mp3'] || catalog.buffs[String(event.buff.templateId)]?.resources?.szBuffMp3)
          : catalog.buffs[String(event.buff.templateId)]?.resources?.szBuffMp3;
        this.onSound(buffSfx,
          event.position, {eventKey: `${event.id}:buff:${event.buff.instanceId}`, kind: 'buff',
            casterId: event.buff.casterId, objectId: event.objectId, sourceSequence: event.sourceSequence});
      } else if (event.kind === 'npcAdd') {
        const ai = catalog.aiNPCs?.[String(event.templateId)];
        this.announcer.npcAdd(ai, event, catalog.battleAudio?.announcer);
        const external = catalog.aiArms?.[String(ai?.nArmsId)]?.exhibitId;
        const appearance = catalog.appearances[String(external)];
        // EffectLayer.onAINpcAdd uses the snapshot point, one CMovieClipLite
        // play above actors, with the original origin and no owner rotation.
        this.add(appearance?.szAppearMovie, event.position, now,
          {kind: 'npc-birth', casterId: event.objectId, layer: 'above-actors', loop: false});
        const object = state.objects?.[String(event.objectId)];
        for (const buff of event.buffs ?? Object.values(object?.buffs || {})) {
          this.onSound(catalog.buffs[String(buff.templateId)]?.resources?.szBuffMp3, event.position,
            {eventKey: `${event.id}:npc-buff:${buff.instanceId}`, kind: 'buff', casterId: buff.casterId,
              objectId: event.objectId, sourceSequence: event.sourceSequence});
        }
      } else if (event.kind === 'death') {
        const actor = state.actors[String(event.objectId)], object = state.objects[String(event.objectId)];
        const entity = actor || object;
        // AINpcObject/TankShadow death movies follow NPC_REMOVE, including
        // timeout removal with positive HP. Do not play twice on HP0+REMOVE.
        if (actor) {
          this.actorDeath(event, state);
          this.onActorDeath?.(actor, event.position, now);
        }
        else if (object && (object.objectId >>> 26) === 3) {
          const npc = mapNpcDisplayTemplate(catalog,
            geometry.map || catalog.maps[String(state.mapId)], object, state);
          const fileMovie=state.roomType===4&&isPveMap(state.mapId)
            &&Number(npc?.raw?.iDestoryPlayType??npc?.iDestoryPlayType)===1;
          if(!fileMovie)this.add(npc?.resources?.szDestorySwf, event.position, now,
            {kind: 'npc-destroy', autoCenter: true, casterId: object.objectId});
          this.onShake(Number(npc?.raw?.nShakeType ?? npc?.nShakeType), object.ownerId, now, event.position);
        }
        // Skill effects intentionally survive target death and removal. Their
        // anchors and timelines were captured before S1564 applied HP0.
      } else if (event.kind === 'killInfo') {
        this.feed.push({...event.packet, receivedAt: now});
        if (this.feed.length > 5) this.feed.shift();
        this.announcer.add(nativeKillAnnouncements(event, catalog,
          geometry.map || catalog.maps?.[String(state.mapId)]), event, catalog.battleAudio?.announcer);
        this.onKillInfo?.(event.packet, state, now);
      }
    }
  }

  sceneItemSound(event, object, state, field, kind) {
    const template = sceneItemTemplate(this.store.catalog, object);
    const selfCamp = event.selfCamp ?? state.actors[String(state.selfObjectId)]?.camp;
    // SoundManager's camp gate is independent of visual cover visibility.
    // A dead player following an ally is not the native observer/isLook mode.
    if (!template || !object || !(state.isLook || object.camp === 0 || object.camp === selfCamp)) return;
    this.onSound(template.resources?.[field], event.position,
      {eventKey: `${event.id}:${kind}`, kind, casterId: object.ownerId,
        objectId: object.objectId, sourceSequence: event.sourceSequence});
  }

  modelHpSound(event, state, geometry) {
    const catalog = this.store.catalog, object = event.objectState;
    if (!object) return;
    const kind = object.objectId >>> 26;
    let resource;
    if (kind === 3) {
      // SoundManager uses the received NpcTemplet, not the viewer-camp artwork
      // substitution used by BattleTool.getNpcDisplayId.
      const map = geometry.map || catalog.maps?.[String(state.mapId)];
      const npc = map?.npcTemplates?.[String(object.templateId)] || catalog.mapNPCs?.[String(object.templateId)];
      resource = npc?.resources?.[event.hp > 0 ? 'szPartSound' : 'szAllSound'];
      // Laser posts (Stars War "Trụ xạ tuyến" 5003 and the other indestructible ray pieces) are
      // hit constantly; their iron clang (tiegeda_bufen, peak -5.5 dB, 1.1 s) is very loud in
      // rows of 50+. Use the soft short thud nitu_bufen (peak -11.5 dB, 0.5 s) and play it at
      // most once per 500 ms per post.
      if (event.hp > 0 && QUIET_HIT_POSTS.has(Number(object.templateId))) {
        const last = this.quietPostHitAt?.get(event.objectId) ?? -Infinity;
        const at = (typeof performance !== 'undefined' ? performance.now() : Date.now());
        if (at - last < 500) return;
        (this.quietPostHitAt ||= new Map()).set(event.objectId, at);
        if (this.quietPostHitAt.size > 512) this.quietPostHitAt.clear();
        resource = this.store?.catalog?.assets?.[QUIET_POST_SOUND.logical] || QUIET_POST_SOUND;
      }
    } else if (event.delta < 0 && (kind === 0 || kind === 5)) {
      if (kind === 5) {
        const npc = aiNpcTemplate(catalog, object);
        if (!npc || !((object.maxHp !== -1 && Number(npc.iLifeShowType) !== 1) || Number(npc.nType) === 1)) return;
      }
      const external = actorAppearance(catalog, object, state).baseExternalId;
      resource = catalog.appearances[String(external)]?.szHitMp3;
    }
    if (resource) this.onSound(resource, event.position,
      {eventKey: `${event.id}:model-hp`, kind: kind === 3 ? 'map-npc-hp' : 'hit',
        objectId: event.objectId, sourceSequence: event.sourceSequence});
  }

  actorDeath(event, state) {
    const catalog = this.store.catalog;
    const actor = state.actors[String(event.objectId)] || state.objects[String(event.objectId)];
    const {baseExternalId, appearance, shadow} = actorAppearance(catalog, event.appearanceState || actor, state);
    const position = (event.objectId >>> 26) === 5
      ? {x: Math.trunc(event.position.x), y: Math.trunc(event.position.y)} : event.position;
    for (const [key, layer] of [['strReuseB', 'below-actors'], ['strReuseC', 'above-actors']]) {
      const flight = key === 'strReuseB' && !shadow
        ? nativeDeathFlight(position, event.nativeDeathHunter, appearance?.raw?.deadFlyRange) : null;
      this.add(appearance?.body?.resources?.[key], position, event.receivedAt,
        {kind: 'death', casterId: event.objectId, layer, flight});
    }
    // TankShadowDead sends exhibitId=0, so original SoundManager emits no
    // borrowed owner death sound. Normal tanks/NPCs use their base outlook.
    if (!shadow) this.onSound(catalog.appearances[String(baseExternalId)]?.szDeadMp3, event.position,
      {eventKey: `${event.id}:death`, kind: 'death', objectId: event.objectId, sourceSequence: event.sourceSequence});
  }

  /** Process state-mutating lifecycle events while the tab is hidden without spawning
   * stale visual movies/sounds, preventing blown projectiles and stopped skills from
   * staying frozen on screen when returning to the tab.
   */
  consumeBackground(events, state, now = performance.now()) {
    const catalog = this.store.catalog;
    this.offlinePve.consume(events, state);
    for (const event of events) {
      if (event.kind === 'projectileBlow') {
        const bullet = event.bullet;
        const exhibit = bulletExhibit(catalog, bullet, state);
        if (Number(exhibit?.nBulletLoopType) !== 2) retireProjectile(state, bullet.bulletId);
      } else if (event.kind === 'skill') {
        const packet = event.packet, skill = catalog?.skills?.[String(packet.skillId)];
        if (packet.isReady !== 1 && skill?.iSkillEffectId && skill.iChargeEffectId) {
          this.removeIndexed(this.chargeSkills, `${skill.iChargeEffectId}:${packet.casterId}`, now, 'charge-finished');
        }
      } else if (event.kind === 'skillStopped') {
        this.removeIndexed(this.unstableSkills, `${event.skillId}:${event.casterId}`, now, 'server-stop');
        if (isLocalDookuSkill(event, state)) {
          const charge = catalog?.skills?.[String(event.skillId)]?.iChargeEffectId;
          if (charge) this.removeIndexed(this.chargeSkills, `${charge}:${event.casterId}`, now, 'server-stop');
        }
      } else if (event.kind === 'objectRemoved') {
        this.lastFire.delete(event.objectId);
      } else if (event.kind === 'killInfo') {
        this.feed.push({...event.packet, receivedAt: event.receivedAt ?? now});
        if (this.feed.length > 5) this.feed.shift();
      }
    }
    this.pruneStale(state, now);
  }

  /** Clean up any blown non-link projectiles or finished/orphaned transient effects
   * (especially after returning from a backgrounded browser tab).
   */
  pruneStale(state, now = performance.now()) {
    const catalog = this.store.catalog;
    if (state?.projectiles && catalog) {
      for (const bullet of Object.values(state.projectiles)) {
        if (bullet.blownAt == null) continue;
        const exhibit = bulletExhibit(catalog, bullet, state);
        if (Number(exhibit?.nBulletLoopType) !== 2) retireProjectile(state, bullet.bulletId);
      }
    }
    this.effects = this.effects.filter(effect => {
      if (effect.nativeFile) return true;
      const age = now - effect.startedAt;
      if (!effect.loop) {
        const expected = Math.max(1200, effect.sequence.frames.length * effect.sequence.frameMs + 1500);
        if (age > expected) { this.finish(effect, now, 'background-expired'); return false; }
      } else if (effect.kind === 'skill' && state) {
        const caster = state.actors?.[String(effect.casterId)] || state.objects?.[String(effect.casterId)];
        if ((caster && (caster.dead || caster.removed)) || age > 20000) {
          this.finish(effect, now, 'background-expired'); return false;
        }
      }
      return true;
    });
    this.floats = this.floats.filter(value => now - value.startedAt < 900);
    this.feed = this.feed.filter(value => now - value.receivedAt < 6500);
  }

  draw(layer, now, drawSequence) {
    const normalTick = this.normalClock.sample(now);
    this.effects = this.effects.filter(effect => {
      if (effect.layer !== layer) return true;
      let sample, hideAtCompletion = false;
      if(effect.nativeFile){
        if(effect.startNormalTick==null){effect.startNormalTick=normalTick;effect.playbackStartedAt=now;}
        effect.normalTicks=normalTick-effect.startNormalTick;
        sample={index:nativeFileFrame(effect.sequence,effect.normalTicks),complete:false};
      } else if (effect.nativeTimeline) {
        if (effect.startNormalTick == null) {
          effect.startNormalTick = normalTick; effect.playbackStartedAt = now;
        }
        effect.normalTicks = normalTick - effect.startNormalTick;
        sample = nativeEffectSample(effect.sequence.frames.length, effect.normalTicks, effect.loop);
        hideAtCompletion = true;
      } else if (['scene-item-remove', 'npc-birth'].includes(effect.kind)) {
        sample = sceneItemFrame(effect.sequence.frames.length, now - effect.startedAt,
          effect.sequence.frameMs, 1); hideAtCompletion = true;
      } else {
        sample = timelineSample(effect.sequence.frames.length, now - effect.startedAt,
          effect.sequence.frameMs, effect.loop);
      }
      if (effect.lowShortLifetimeMs && (now - effect.startedAt) >= effect.lowShortLifetimeMs) {
        this.finish(effect, now, 'low-graphics-trimmed'); return false;
      }
      if (!effect.loop && !effect.nativeFile && (now - effect.startedAt) > Math.max(4000, effect.sequence.frames.length * effect.sequence.frameMs + 2500)) {
        this.finish(effect, now, 'timeout-complete'); return false;
      }
      if (hideAtCompletion && sample.complete) { this.finish(effect, now); return false; }
      const flight = effect.flight, fraction = flight ? Math.min(1, Math.max(0, (now - effect.startedAt) / flight.durationMs)) : 0;
      const x = flight ? flight.from.x + (flight.to.x - flight.from.x) * fraction : effect.x;
      const y = flight ? flight.from.y + (flight.to.y - flight.from.y) * fraction : effect.y;
      const drawn = drawSequence(effect.sequence, sample.index, x, y,
        effect.rotation, 1, {autoCenter: effect.autoCenter});
      if (drawn) {
        effect.firstDrawAt ??= now; effect.framesDrawn += 1; effect.lastFrame = sample.index;
      }
      if (sample.complete) { this.finish(effect, now); return false; }
      return true;
    });
    const lowFxFloats = isLowGraphicsQuality() || !graphicsOptions().particles;
    const floatTtl = lowFxFloats ? 480 : 900;
    this.floats = this.floats.filter(value => now - value.startedAt < floatTtl);
    if (lowFxFloats && this.floats.length > 8) this.floats = this.floats.slice(-8);
    this.feed = this.feed.filter(value => now - value.receivedAt < 6500);
  }

  snapshot() {
    return {active: this.effects.map(effect => ({id: effect.id, logical: effect.logical,
      exhibitId: effect.exhibitId ?? null,
      kind: effect.kind, skillId: effect.skillId ?? null, casterId: effect.casterId ?? null,
      targetId: effect.targetId ?? null, x: effect.x, y: effect.y, startedAt: effect.startedAt,
      frameCount: effect.sequence.frames.length, lastFrame: effect.lastFrame, loop: effect.loop,
      nativeTimeline: effect.nativeTimeline, playbackStartedAt: effect.playbackStartedAt,
      normalTicks: effect.normalTicks,
      expectedDurationMs: effect.nativeTimeline
        ? nativeEffectSample(effect.sequence.frames.length, 0, effect.loop).durationMs
        : effect.sequence.frames.length * effect.sequence.frameMs,
      firstDrawAt: effect.firstDrawAt, framesDrawn: effect.framesDrawn})),
      history: structuredClone(this.history), played: this.played, completed: this.completed,
      normalClock: this.normalClock.snapshot(),
      announcer: this.announcer.snapshot(), offlinePve: this.offlinePve.snapshot()};
  }
}

export function angle(x0, y0, x1, y1) { return Math.atan2(y1 - y0, x1 - x0) + Math.PI / 2; }

// cache-bust 2026-12-21 (Cloudflare held a stale copy of the previous ?v= URL)
