export const TRIEUVAN_SSS=3006716;
export const trieuVanName='Siêu phẩm Triệu Vân';
// Art from TrieuVan_SSS_v5; sheen, glowing super-rare rims and shadow by tools/trieuvan_fx.py.
export const trieuVanAssets=[
  {url:'/html5/trieuvan/atlas.webp?v=3',width:1536,height:1536,sha256:'7e71ce9d2d1941d0e034142edd423ea43004ac55b393ff77a043a99b9848d4a9'},
  {url:'/html5/trieuvan/head.webp?v=2',width:192,height:192,sha256:'875f8a0974d417c6a10ef9704e0c3ff5c43f37c499f32ac0a4d679ef3772be97'},
  {url:'/html5/trieuvan/shadow.webp?v=1',width:768,height:768,sha256:'d32bad978bcaa3b29ef0a9c7bbe8d8576f72c45b477dfe9f491e191af67a2473'},
];
export function trieuVanPortrait(size=0,animate=false){
  const image=animate && size>=55?'garage':'portrait';
  return {asset:{url:'/html5/trieuvan/'+image+'.webp?v=7',width:200,height:200},bitmapOffset:[0,0]};
}
// Rigid hull with cape baked behind it. Only the head pivots on the socket.
const frames=Array.from({length:64},(_,i)=>({
  sx:i%8*192,sy:Math.floor(i/8)*192,w:192,h:192,
  drawWidth:144,drawHeight:144,offsetX:-72,offsetY:-72
}));
// High drop shadow: the hull hovers, so its shadow sits well away from it on the ground.
const shadowFrames=frames.map((f,i)=>({...f,sx:i%8*96,sy:Math.floor(i/8)*96,w:96,h:96}));
const SHADOW_DX=16, SHADOW_DY=22;
function frameIndex(time){return Math.floor(time*.032)%64;}
export function drawTrieuVanShadow(view,pos,facing,time,alpha){
  return view.drawFrame(trieuVanAssets[2],shadowFrames[frameIndex(time)],pos.x+SHADOW_DX,pos.y+SHADOW_DY,facing,alpha);
}
export function drawTrieuVan(view,pos,facing,time,alpha,aim=null){
  const head=aim!==null, asset=trieuVanAssets[head?1:0];
  if(!head)drawTrieuVanShadow(view,pos,facing,time,alpha);
  const i=head?0:frameIndex(time);
  const d=head?76*144/1024:0;
  const x=pos.x+d*Math.sin(facing),y=pos.y-d*Math.cos(facing);
  if(!view.drawFrame(asset,frames[i],x,y,aim??facing,alpha))return null;
  return {logical:asset.url,drawn:true,frames:[i]};
}

// ── Skill effects (TrieuVan_SieuPham_FX.zip, installed by tools/trieuvan_skillfx.py) ──
import {TRIEUVAN_FX} from './fx_variants.js';
// Swap a native effect resource for the skin's recoloured one when the owner wears this skin.
export function trieuVanFxResource(resource, external) {
  if (!resource || Number(external) !== TRIEUVAN_SSS) return resource;
  const logical = typeof resource === 'string' ? resource : resource.logical || resource.url || '';
  const name = String(logical).split('/').pop()?.split('?')[0] || '';
  const variant = TRIEUVAN_FX[name];
  if (!variant) return resource;
  // The store resolves `logical` through the catalog first, so a PNG swap must not keep the native
  // logical path (it would resolve straight back to the original blue bullet).
  if (variant.png) return {...variant.png, logical: variant.png.url};
  return typeof resource === 'string' ? {logical: resource, derived: variant} : {...resource, derived: variant};
}
const ICONS = {342101: 'skill_zhaoyun01', 342201: 'skill_zhaoyun02', 342301: 'skill_zhaoyun03', 342401: 'skill_zhaoyun04'};
export function trieuVanIcon(external, skill) {
  const file = Number(external) === TRIEUVAN_SSS ? ICONS[Number(skill)] : null;
  return file ? {url: '/html5/trieuvan/icon/' + file + '.jpg?v=1', width: 96, height: 96} : null;
}
export const trieuVanSkillIcons = [342101, 342201, 342301, 342401].map(id => '/html5/trieuvan/icon/' + ICONS[id] + '.jpg?v=1');
export const trieuVanFxAssets = Object.values(TRIEUVAN_FX).map(v => v.png || v.asset).filter(Boolean);
