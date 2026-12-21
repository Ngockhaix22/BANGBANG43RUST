export const DEKU = 3005616;
export const dekuName = 'Deku Full Cowl';
// Hull/helmet atlas with the metallic sheen + molten lava on the red plates baked in
// (tools/deku_sheen.py; the original art is kept as atlas_base.webp / garage_base.webp).
export const dekuAtlas = {url:'/html5/deku/atlas.webp?v=3',width:2016,height:2016,sha256:'0f5822eb52c71096377b06cf8bbb0d52599d5b33c09ab0f650b5f820c906cffc'};
export function dekuPortrait(size=0,animate=false) {
  const image = animate && size >= 55 ? 'garage' : 'portrait';
  return {asset:{url:'/html5/deku/'+image+'.webp?v=9',width:200,height:200},bitmapOffset:[0,0]};
}
// Two synchronized 72-frame strips. The cape follows the hull. Only the helmet and eye trails pivot.
const frames=Array.from({length:144},(_,i)=>({
  sx:i%12*168,sy:Math.floor(i/12)*168,w:168,h:168,
  drawWidth:146,drawHeight:146,offsetX:-73,offsetY:-73
}));
const frameIndex=(time,turret)=>Math.floor(time*.048)%72+(turret?72:0);
export function drawDeku(view,pos,angle,time,alpha,turret=false){
  const index=frameIndex(time,turret);
  if(!view.drawFrame(dekuAtlas,frames[index],pos.x,pos.y,angle,alpha))return null;
  return {logical:dekuAtlas.url,drawn:true,frames:[index]};
}
// Ground shadow: blurred black silhouette of the same frame (half-res twin built by
// tools/deku_shadow.py). It turns with the tank but is offset by a fixed screen-space
// vector away from the light (upper-left), like the native tanks' baked shadows.
export const dekuShadowAtlas = {url:'/html5/deku/shadow.webp?v=1',width:1008,height:1008,sha256:'e67d7999568f7a503e43df3b3d7c7deb7afbbd631f6bdfcf9620287eb67b4145'};
const shadowFrames=frames.map(f=>({...f,sx:f.sx/2,sy:f.sy/2,w:84,h:84}));
const SHADOW_DX=6, SHADOW_DY=9;
// Hull only: the helmet sits inside the hull, a second shadow would double the darkness.
export function drawDekuShadow(view,pos,hullAngle,time,alpha){
  return view.drawFrame(dekuShadowAtlas,shadowFrames[frameIndex(time,false)],pos.x+SHADOW_DX,pos.y+SHADOW_DY,hullAngle,alpha);
}

// ── Basic attack (Quan Vũ 331100): crescent slash bullet + 19-frame burst on hit ──
// Built by tools/deku_fx.py from the designer sheets (D:/BANGBANG/assets/deku_skin_design/new_src).
export const dekuBulletAtlas = {url:'/html5/deku/basic.webp?v=1',width:256,height:172,sha256:'7bb1e6cd9977b5be738a6db19ebc17fa9137434236b808b75aa8114718544c0e'};
export const dekuHitAtlas = {url:'/html5/deku/hit.webp?v=1',width:1160,height:928,sha256:'491090c87eca53568ed956686bbc22510f36a063a21c76c772988b4253fdaa5d'};
const DEKU_BASIC = 331100;
const BULLET_W = 112, BULLET_H = BULLET_W * 172 / 256;
const HIT_FRAMES = 19, HIT_FRAME_MS = 1000 / 24, HIT_SIZE = 100;
const hitFrames = Array.from({length:HIT_FRAMES},(_,i)=>({
  sx:i%5*232,sy:Math.floor(i/5)*232,w:232,h:232,
  drawWidth:HIT_SIZE,drawHeight:HIT_SIZE,offsetX:-HIT_SIZE/2,offsetY:-HIT_SIZE/2
}));
const casterExternal=(state,bullet)=>Number(bullet.casterExternalId??state.actors?.[String(bullet.objectId)]?.externalId);
// Draws the Deku basic shot instead of the Quan Vũ crescent. Returns true when handled.
export function dekuBullet(view,state,bullet,pos,dest,now){
  if(Number(bullet.templateId)!==DEKU_BASIC||casterExternal(state,bullet)!==DEKU)return false;
  if(bullet.blownAt!=null)return true;
  if(!view.store.image(dekuBulletAtlas)){view.store.requestImage?.(dekuBulletAtlas);return false;}
  const angle=Math.atan2(dest.y-bullet.startY,dest.x-bullet.startX);
  const age=Math.max(0,(bullet.frozenAt??now)-bullet.startedAt);
  const grow=Math.min(1,.55+age/120), pulse=1+.05*Math.sin(age*.05);
  const w=BULLET_W*grow*pulse, h=BULLET_H*grow*pulse;
  // The tip (right edge of the art) leads the simulated projectile slightly.
  view.drawFrame(dekuBulletAtlas,{sx:0,sy:0,w:256,h:172,drawWidth:w,drawHeight:h,offsetX:-w*.82,offsetY:-h/2},
    pos.x,pos.y,angle,1);
  return true;
}
export function addDekuHit(view,pos,now){
  if(pos)(view.dekuHits??=[]).push({pos:{x:pos.x,y:pos.y},start:now});
}
export function drawDekuHits(view,now){
  const list=view.dekuHits;
  if(!list?.length)return;
  for(let i=list.length-1;i>=0;i--){
    const frame=Math.floor((now-list[i].start)/HIT_FRAME_MS);
    if(frame>=HIT_FRAMES){list.splice(i,1);continue;}
    view.drawFrame(dekuHitAtlas,hitFrames[Math.max(0,frame)],list[i].pos.x,list[i].pos.y,0,1);
  }
}
export const isDekuBasic=(caster,templateId)=>Number(caster?.externalId)===DEKU&&Number(templateId)===DEKU_BASIC;

// ── R ring (replaces qinglongyudao01) and claw burst (replaces blow_jinganglang_e) ──
// v2 ring: 6x5 cells of 336x227 (designer cells 224x151.2 upscaled 1.5x, faint haze removed).
export const dekuRingAtlas = {url:'/html5/deku/ring2.webp?v=2',width:2016,height:1135,sha256:'6a4274a8210f6fc8bf0beb86fe13f3e81b8376529a3be005f5e27255081bbe34'};
export const dekuClawAtlas = {url:'/html5/deku/claw.webp?v=1',width:1344,height:756,sha256:'cfba34a8a41a709b5f2ed0ad4c2d7b0bbbf4faa4a390cb63f9af78b9e8f6579e'};
const RING_FRAMES = 30, RING_FRAME_MS = 1000 / 24, RING_W = 520, RING_H = RING_W * 227 / 336;   // ring ≈ 340 across
const CLAW_FRAMES = 26, CLAW_FRAME_MS = 1000 / 30, CLAW_W = 250, CLAW_H = CLAW_W * 151.2 / 224;
const ringFrames = Array.from({length:RING_FRAMES},(_,i)=>({
  sx:i%6*336,sy:Math.floor(i/6)*227,w:336,h:227,
  drawWidth:RING_W,drawHeight:RING_H,offsetX:-RING_W/2,offsetY:-RING_H/2
}));
const clawFrames = Array.from({length:CLAW_FRAMES},(_,i)=>({
  sx:i%6*224,sy:Math.round(Math.floor(i/6)*151.2),w:224,h:151,
  drawWidth:CLAW_W,drawHeight:CLAW_H,offsetX:-CLAW_W/2,offsetY:-CLAW_H/2
}));

// ── E: dash aura (buff 331202, replaces buff_pokongzhan), slash combo (replaces yuqizhan),
//    mark on the victim (buff 331212, replaces buff_yuqizhan → claw burst) ──
export const dekuDashAtlas = {url:'/html5/deku/e_dash.webp?v=1',width:1408,height:704,sha256:'84dc415939f0b742a7f75ec161664c4f9f0dd1ae3ae88246026ed9e98c2839f4'};
export const dekuSlashAtlas = {url:'/html5/deku/e2_slash.webp?v=1',width:1568,height:1120,sha256:'ea8b9e24357439f72380d22a47a001a2424564e70f155f84d6219614466ea0d3'};
const DASH_SIZE = 300, DASH_LIFE_MS = 1000;            // art points RIGHT; the tank sits at the shield (72 %)
const dashFrames = Array.from({length:8},(_,i)=>({
  sx:i%4*352,sy:Math.floor(i/4)*352,w:352,h:352,
  drawWidth:DASH_SIZE,drawHeight:DASH_SIZE,offsetX:-DASH_SIZE*.72,offsetY:-DASH_SIZE/2
}));
const SLASH_FRAMES = 31, SLASH_FRAME_MS = 1000 / 24, SLASH_SIZE = 340;
const slashFrames = Array.from({length:SLASH_FRAMES},(_,i)=>({
  sx:i%7*224,sy:Math.floor(i/7)*224,w:224,h:224,
  drawWidth:SLASH_SIZE,drawHeight:SLASH_SIZE,offsetX:-SLASH_SIZE/2,offsetY:-SLASH_SIZE/2
}));
const DEKU_DASH_BUFF = 331202, DEKU_MARK_BUFF = 331212;
export const isDekuSlashFx=exhibit=>/(^|\/)yuqizhan\.swf$/.test(String(exhibit?.szFireEffectSwf||''));
// Buffs of the Quan Vũ kit that the Deku skin draws itself.
export function isDekuBuff(templateId,actor,caster){
  const id=Number(templateId);
  if(id!==DEKU_DASH_BUFF&&id!==DEKU_MARK_BUFF)return false;
  return Number(caster?.externalId)===DEKU||(id===DEKU_DASH_BUFF&&Number(actor?.externalId)===DEKU);
}
export function drawDekuBuff(view,templateId,buff,pos,facing,now,alpha){
  const age=Math.max(0,now-(buff.receivedAt??now));
  if(Number(templateId)===DEKU_DASH_BUFF){
    // grow 0-3, hold by alternating 3/4, burst out 5-7 in the last 180 ms
    const tail=DASH_LIFE_MS-age;
    const i=age<160?Math.floor(age/40):tail>180?3+(Math.floor(age/60)%2):Math.min(7,5+Math.floor((180-Math.max(0,tail))/60));
    return view.drawFrame(dekuDashAtlas,dashFrames[i],pos.x,pos.y,facing-Math.PI/2,alpha);
  }
  const i=Math.floor(age/CLAW_FRAME_MS);
  if(i>=CLAW_FRAMES)return false;
  return view.drawFrame(dekuClawAtlas,clawFrames[i],pos.x,pos.y,0,alpha);
}

// ── Space impact v2 (replaces qinglongyanyuezhan02): beam strike, debris, crater; 33 frames ──
// 7x5 cells of 254 (designer 169 upscaled 1.5x); crater centre at (126.75, 189) in a cell, anchored
// on the target. SPACE_SIZE 500 makes the crater ~466 px wide, like the native crater.
export const dekuSpaceAtlas = {url:'/html5/deku/space2.webp?v=1',width:1778,height:1270,sha256:'5dea5ea02da96ad0facc14a058226d0a58d179620ff201fc3dddf3d55881923f'};
const SPACE_FRAMES = 33, SPACE_FRAME_MS = 1000 / 30, SPACE_SIZE = 500, SPACE_K = SPACE_SIZE / 254;
const spaceFrames = Array.from({length:SPACE_FRAMES},(_,i)=>({
  sx:i%7*254,sy:Math.floor(i/7)*254,w:254,h:254,
  drawWidth:SPACE_SIZE,drawHeight:SPACE_SIZE,offsetX:-126.75*SPACE_K,offsetY:-189*SPACE_K
}));
export const isDekuSpaceFx=exhibit=>String(exhibit?.szExplodeFileName||'').includes('qinglongyanyuezhan02');

export const isDekuCaster=caster=>Number(caster?.externalId)===DEKU;
export const isDekuRingFx=exhibit=>String(exhibit?.szFireEffectSwf||'').includes('qinglongyudao01');
export const isDekuClawFx=exhibit=>String(exhibit?.szExplodeFileName||'').includes('blow_jinganglang_e');
// kind: 'ring' (R, under the tanks) and 'slash' (E second cast, above) follow the caster;
// 'claw' and 'space' stay where they landed.
const SKILL_FX = {
  ring:  {atlas:()=>dekuRingAtlas,  frames:ringFrames,  ms:RING_FRAME_MS,  layer:'below-actors', follow:true},
  slash: {atlas:()=>dekuSlashAtlas, frames:slashFrames, ms:SLASH_FRAME_MS, layer:'above-actors', follow:true},
  claw:  {atlas:()=>dekuClawAtlas,  frames:clawFrames,  ms:CLAW_FRAME_MS,  layer:'above-actors', follow:false},
  space: {atlas:()=>dekuSpaceAtlas, frames:spaceFrames, ms:SPACE_FRAME_MS, layer:'above-actors', follow:false},
};
export function addDekuSkillFx(view,kind,pos,casterId,now){
  if(pos&&SKILL_FX[kind])(view.dekuSkillFx??=[]).push({kind,pos:{x:pos.x,y:pos.y},casterId,start:now});
}
export function drawDekuSkillFx(view,now,layer){
  const list=view.dekuSkillFx;
  if(!list?.length)return;
  for(let i=list.length-1;i>=0;i--){
    const fx=list[i], spec=SKILL_FX[fx.kind];
    if(spec.layer!==layer)continue;
    const frame=Math.floor((now-fx.start)/spec.ms);
    if(frame>=spec.frames.length){list.splice(i,1);continue;}
    const at=spec.follow?(view.positions?.get(fx.casterId)??fx.pos):fx.pos;
    view.drawFrame(spec.atlas(),spec.frames[Math.max(0,frame)],at.x,at.y,0,1);
  }
}

// Skill icons (designer art cropped inside its gold frame, 96x96 like the Kurama icons).
// Quan Vũ ids: R 331221, E 331201 (second cast 331211), Space 331301; the passive keeps its icon.
const ICONS = {331221:'r',331201:'e',331211:'e',331301:'space'};
export function dekuIcon(external,skill){
  const key=Number(external)===DEKU?ICONS[Number(skill)]:null;
  return key?{url:'/html5/deku/icon_'+key+'.webp?v=1',width:96,height:96}:null;
}

// Every atlas above, for preloading when a Deku is in the scene.
export const dekuBattleAssets = [dekuAtlas,dekuShadowAtlas,dekuBulletAtlas,dekuHitAtlas,dekuRingAtlas,
  dekuClawAtlas,dekuDashAtlas,dekuSlashAtlas,dekuSpaceAtlas];
