// Cosmetic only. The base Naruto kit supplies movement, timing, sounds and hit effects.
export const KURAMA = 3004416;
export const foxName = 'Naruto · Cửu Vĩ Lục Đạo';
const root = '/html5/kurama/';
const VER = 'v2_24fps_3';
export const foxPortrait = {asset:{url:root+'portrait.webp?v='+VER,width:200,height:200},bitmapOffset:[0,0]};
const icons = new Map([[318101,'b'],[318201,'e'],[318301,'k'],[318401,'r']]
  .map(([id,key])=>[id,{url:root+key+'.webp?v='+VER,width:96,height:96}]));
export function foxIcon(external,skill) {
  return Number(external)===KURAMA ? icons.get(Number(skill)) : null;
}
// Play the 48-frame 24 FPS animated WebP across Lobby (60px), Room slots (100px), Pick Tank (68px),
// Gara & Skin gallery (200px); keep static portrait.webp only for tiny icons (<55px) or animate=false.
export function foxMenuPortrait(size,animate) {
  if(!animate||size<55)return foxPortrait;
  return {...foxPortrait,asset:{...foxPortrait.asset,url:root+'garage.webp?v='+VER}};
}
// Six effect tiles followed by 36 frames of the tank, flames and orbiting orbs.
export const atlas = {url:root+'atlas.webp',width:1152,height:1344,
  sha256:'ee944852e33ac0290ac711f4ac10565a727195fac916bd1c654fa8bb28a2dbe2'};
const tiles = Array.from({length:42},(_,i)=>({sx:i%6*192,sy:Math.floor(i/6)*192,w:192,h:192}));
function sprite(view,i,pos,size,angle,alpha,add=false) {
  const frame={...tiles[i],drawWidth:size,drawHeight:size,offsetX:-size/2,offsetY:-size/2};
  return view.drawFrame(atlas,frame,pos.x,pos.y,angle,alpha,null,add);
}
function drawn(i) {
  return {logical:atlas.url,drawn:true,frames:[i]};
}
export function foxBody(view,pos,facing,time,alpha,low,buffs) {
  const index=6+Math.floor(time*.024)%36;
  if(!sprite(view,index,pos,148,facing,alpha))return null;
  const has=id=>buffs.some(b=>Number(b.templateId??b.buffId)===id);
  const dash=has(318416)||has(318402),charged=has(318201);
  if(!low&&(dash||charged||has(318111)))sprite(view,dash?0:charged?5:2,pos,145,time*.005,alpha*.38,true);
  return drawn(index);
}
export function foxCannon(view,pos,angle,time,alpha,lastFire,facing=0) {
  // Socket is 26 px behind the pivot in the 512 px source, independent of aim.
  const offset=26*148/512;
  const socket={x:pos.x-offset*Math.sin(facing),y:pos.y+offset*Math.cos(facing)};
  const kick=Math.max(0,1-(time-(lastFire??-1000))/180);
  sprite(view,1,socket,62+kick*10,angle-time*.005,alpha);
  if(kick>0)sprite(view,5,socket,85-kick*30,angle,alpha*kick*.6,true);
  return drawn(1);
}
// Rows: kunai, clones, charged fox, Rasenshuriken. Each row has four stages.
export const skillAtlas={url:root+'skills.webp',width:1200,height:640,
  sha256:'8dc5042098945d3b514014b48dceba1cf9f1bdf33642775effd5a649ff25550f'};
export const spaceAtlas={url:root+'skill_space.webp',width:1032,height:172,
  sha256:'8c075f6ed09166c64a1c0719b30cc7bf87255ae130bb6afc9d50a8ebb1fed9d0'};
export const skillEAtlas={url:root+'skill_e.webp',width:1080,height:448,
  sha256:'b4c7d56b2395551e4663c4a5e2c2b1053cf37ef7d4f8914567520f5d97c02a7a'};
const frames=[[260,129],[246,113],[289,111],[206,157],[230,131],[237,137],[287,142],[274,147],
  [214,142],[285,134],[298,147],[291,133],[226,124],[249,138],[298,152],[298,158]]
  .map(([w,h],i)=>({sx:i%4*300,sy:(i>>2)*160,w,h}));
const spaceFrames=Array.from({length:6},(_,i)=>({sx:i*172,sy:0,w:172,h:172}));
const skillEFrames=Array.from({length:12},(_,i)=>({sx:(i%6)*180,sy:(i<6?0:224),w:180,h:224}));
function fx(view,i,p,width,angle=0,alpha=1,pivot=.5) {
  if(alpha<=0||width<=0)return;
  const frame=frames[i],height=width*frame.h/frame.w;
  view.drawFrame(skillAtlas,{...frame,drawWidth:width,drawHeight:height,offsetX:-width*pivot,offsetY:-height/2},
    p.x,p.y,angle,alpha);
}
function fxSpace(view,i,p,size,angle=0,alpha=1) {
  if(alpha<=0||size<=0)return false;
  const frame=spaceFrames[i%6];
  return view.drawFrame(spaceAtlas,{...frame,drawWidth:size,drawHeight:size,offsetX:-size/2,offsetY:-size/2},
    p.x,p.y,angle,alpha);
}
function fxSkillE(view,col,row,p,width,angle=0,alpha=1) {
  if(alpha<=0||width<=0)return false;
  const frame=skillEFrames[row*6+(col%6)],height=width*224/180;
  return view.drawFrame(skillEAtlas,{...frame,drawWidth:width,drawHeight:height,offsetX:-width/2,offsetY:-height/2},
    p.x,p.y,angle,alpha);
}
const heading=b=>Math.atan2(b.destY-b.startY,b.destX-b.startX);
const isShot=id=>id===318100||id===318211||id===318301;
export function foxBullet(view,state,bullet,pos,dest,now) {
  const id=Number(bullet.templateId);
  if(!isShot(id)||Number(bullet.casterExternalId??state.actors[bullet.objectId]?.externalId)!==KURAMA)return false;
  if(bullet.blownAt!=null)return true;
  const angle=Math.atan2(dest.y-bullet.startY,dest.x-bullet.startX);
  const age=Math.max(0,(bullet.frozenAt??now)-bullet.startedAt);
  const pulse=Math.sin(age*.035);
  // Keep the tip close to the simulated projectile, with the wake behind it.
  if(id===318100){
    if(!view.store.image(skillAtlas))return false;
    fx(view,age<65?1:2,pos,91+5*pulse,angle,1,.83);
  }else if(id===318211){
    if(view.store.image(skillEAtlas)){
      const right=Math.cos(angle)>=0;
      const col=age<180?Math.min(3,Math.floor(age/45)):4+(Math.floor((age-180)/70)%2);
      const tilt=Math.sin(angle)*(right?.32:-.32);
      fxSkillE(view,col,right?1:0,pos,116+5*pulse,tilt,1);
    }else if(view.store.image(skillAtlas)){
      const split=Math.min(1,age/120);
      fx(view,5,pos,101,angle,1-split,.76);
      fx(view,6,pos,137+5*pulse,angle,split,.8);
    }else return false;
  }else{
    if(view.store.image(spaceAtlas)){
      fxSpace(view,Math.floor(age*.02)%6,pos,142+6*pulse,age*.008,1);
    }else if(view.store.image(skillAtlas)){
      fx(view,9,pos,163+7*pulse,angle,1,.82);
    }else return false;
  }
  return true;
}
export function foxVortex(view,state,object,now,low=false) {
  if(!object||Number(object.templateId)!==318304)return false;
  const ownerExt=Number(object.ownerExternalIdAtSnapshot??state.actors[String(object.ownerId)]?.externalId);
  if(ownerExt!==KURAMA||!view.store.image(spaceAtlas))return false;
  const age=Math.max(0,now-(object.lastSnapshotAt??now));
  const enter=Math.min(1,age/160);
  const scale=.48+.52*(1-(1-enter)*(1-enter));
  const fade=Math.min(1,age/80);
  const pulse=Math.sin(age*.012);
  const pos={x:object.x,y:object.y};
  if(!low&&view.store.image(atlas)){
    sprite(view,2,pos,(304+10*pulse)*scale,-age*.0022,.36*fade,true);
  }
  fxSpace(view,Math.floor(age*.022)%6,pos,(324+8*pulse)*scale,age*.0055,.96*fade);
  if(!low&&view.store.image(atlas)){
    sprite(view,5,pos,(108+12*Math.sin(age*.018))*scale,-age*.007,.42*fade,true);
  }
  return true;
}
export function foxPruneEffects(effects,state,now) {
  const isKuramaCharge=e=>e.kind==='skill'&&Number(e.exhibitId)===160104
    &&Number(state.actors[String(e.casterId)]?.externalId)===KURAMA;
  if(effects?.effects?.some(isKuramaCharge))effects.remove(isKuramaCharge,now,'kurama');
}
export function foxEvents(view,state,events,now,projectileDestination,visualProjectilePosition) {
  for(const e of events){
    const b=e.bullet??e.packet;
    const owner=b?.casterId??b?.objectId??e.casterId??e.objectId;
    if(Number(e.casterExternalId??b?.casterExternalId??state.actors[owner]?.externalId)!==KURAMA)continue;
    const add=(tile,pos,ms,angle=0)=>{
      if(pos)(view.foxBursts??=[]).push({tile,pos,ms,angle,owner,start:now});
    };
    const stop=tile=>{
      for(const effect of view.foxBursts||[])if(effect.owner===owner&&effect.tile===tile)effect.ms=0;
    };
    if(e.kind==='fire'){
      if(b.templateId===318100)add(0,e.casterPosition,145,heading(b));
      if(b.templateId===318301)stop(8);
    }else if(e.kind==='buffAdded'&&e.buff.templateId===318201){
      add(4,e.position,275);
    }else if(e.kind==='projectileBlow'&&isShot(b.templateId)){
      const dest=projectileDestination(b,view.prepared.catalog.skills[b.templateId],view.geometry);
      const pos=visualProjectilePosition(b,now,dest);
      if(b.templateId===318301)add(10,pos,580);
      else if(b.templateId===318211)add(7,pos,235,heading(b));
      else add(3,pos,170,heading(b));
    }else if(e.kind==='skillStopped'&&e.skillId===318301){
      stop(8);
    }else if(e.kind==='skill'){
      const from=e.startPosition??e.casterPosition,to=e.endPosition;
      if(b.skillId===318411){stop(12);add(15,from,440)}
      if(!from||!to)continue;
      const a=Math.atan2(to.y-from.y,to.x-from.x);
      if(b.skillId===318301)add(8,from,500,a);
      if(b.skillId===318401)add(12,from,Math.max(90,Math.hypot(to.x-from.x,to.y-from.y)/.96),a);
    }
  }
}
export function foxEffects(view,now) {
  const list=view.foxBursts;
  if(!list?.length)return;
  for(let i=list.length-1;i>=0;i--){
    const {tile,pos,ms,start,angle,owner}=list[i],age=now-start;
    if(age>=ms){list.splice(i,1);continue}
    const t=age/ms,scale=Math.sqrt(t),fade=Math.min(1,(1-t)*2);
    switch(tile){
      case 0: fx(view,0,pos,105+22*scale,angle,fade,.08);break;
      case 3: fx(view,3,pos,42+78*scale,angle,fade);break;
      case 4: fx(view,4,pos,88+92*scale,0,fade);break;
      case 7: fx(view,7,pos,110+66*scale,angle,fade,.66);break;
      case 8:
        if(view.store.image(spaceAtlas)){
          const cp={x:pos.x+Math.cos(angle)*38,y:pos.y+Math.sin(angle)*38};
          fxSpace(view,Math.floor(age*.024)%6,cp,56+76*scale+4*Math.sin(t*21),age*.012,Math.min(1,t*4));
        }else{
          fx(view,8,pos,79+71*scale+5*Math.sin(t*21),angle,1,.2);
        }
        break;
      case 10:
        if(t<.65)fx(view,10,pos,85+155*scale,0,Math.min(1,(.65-t)*4));
        if(t>.28)fx(view,11,pos,126+124*t,0,Math.sin((t-.28)/.72*Math.PI));
        break;
      case 12:{
        const actor=view.positions.get(owner);
        if(!actor)break;
        fx(view,14,actor,158+48*scale,angle,Math.min(1,t*4),.67);
        fx(view,t<.25?12:13,actor,110+20*scale,angle-age*.014,.88);
        break;
      }
      case 15: fx(view,15,pos,108+161*scale,0,fade);break;
    }
  }
}
