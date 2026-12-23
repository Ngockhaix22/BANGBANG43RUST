/* Ranked draft screen (Liên Quân style): simultaneous bans, 1-2-2-2-2-1 picks, "cấm dùm" /
 * "chọn dùm", then skins. The server owns turns, clock and rules (src/rank_draft.rs); this only
 * draws `room.draft` and sends wishes. Art: /login_override/rank_draft/, 1774x887 like the mock-up. */
import {element,setText} from './m8_ui_helpers.js';
import {selectionTanks,SELECTION_CATEGORIES} from './m81_flow_layout.js';
import {createSelectionExtras} from './m82_selection_extras.js';
import {BATTLE_MAPS,battleMapName,battleObjectiveText} from './m810_modes.js';
import {skinGalleryWithCustom,isCustomSkin} from './m8_garage.js';
import {encodeEquipSkin} from './m8_meta_protocol.js';
import {crystalBoardPreview,CRYSTAL_ATTRIBUTE_NAMES} from './m81_crystal_view.js';

const WIDTH=1774,HEIGHT=887,PAGE=10,ROW_Y=[210,293,376,459,542];
const QUICK=['Cấm dùm mình nhé!','Chọn dùm mình nhé!','Để mình đi Phòng Thủ','Để mình đi Hỗ Trợ','Đừng cấm tank này','OK!'];
const svg=(body,box=24)=>`<svg viewBox="0 0 ${box} ${box}" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${body}</svg>`;
const ICON={
  search:svg('<circle cx="10" cy="10" r="6.5"/><path d="M15 15l6 6"/>'),
  lock:svg('<rect x="4" y="10" width="16" height="11" rx="2" fill="currentColor"/><path d="M8 10V7a4 4 0 018 0v3"/>'),
  ban:svg('<circle cx="12" cy="12" r="9"/><path d="M6 6l12 12"/>'),
  want:svg('<path d="M3 4h18v12H11l-5 5v-5H3z" fill="currentColor"/>'),
  check:svg('<path d="M4 13l5 5L20 6" stroke-width="4"/>'),
  prev:svg('<path d="M15 4l-8 8 8 8" stroke-width="4"/>'),next:svg('<path d="M9 4l8 8-8 8" stroke-width="4"/>'),
  send:svg('<path d="M2 12L22 3l-6 18-5-7z" fill="currentColor"/>'),
  quick:svg('<circle cx="12" cy="12" r="10" fill="currentColor"/><path d="M7.5 14c2 3.4 7 3.4 9 0" stroke="#0a2a78"/><path d="M8.5 9v.5M15.5 9v.5" stroke="#0a2a78" stroke-width="3"/>'),
};
const CATEGORY_ICONS=['all','attack','defense','support'];   // tab_*.webp
/** Inline icon; only constants from ICON ever reach innerHTML. */
function icon(name,className=''){const node=element('i',null,`rd-ico ${className}`);node.innerHTML=ICON[name];return node;}
function button(className,label,handler){
  const node=element('button',null,className);node.type='button';
  if(label)node.setAttribute('aria-label',label);if(handler)node.addEventListener('click',handler);return node;
}
function at(node,x,y,w,h){Object.assign(node.style,{left:`${x}px`,top:`${y}px`,...(w==null?{}:{width:`${w}px`}),...(h==null?{}:{height:`${h}px`})});return node;}

// The map group of m810_modes.js, in the words players use.
const MODES={'PK':['PK','pk'],'Chiếm cứ điểm':['Chiếm Cờ','flag'],'Phá trụ':['Thủ Nhà','base'],'Hộ tống':['Hộ Tống','escort'],'Sinh Tử':['Sinh Tử','death']};
const MODE_ICONS={
  pk:svg('<path d="M4 3l14 14M20 3L6 17M3 15l6 6M21 15l-6 6"/>'),
  flag:svg('<path d="M5 22V3"/><path d="M5 4c5-3 8 3 14 0v10c-6 3-9-3-14 0z" fill="currentColor"/>'),
  base:svg('<path d="M3 11l9-8 9 8v10h-6v-6H9v6H3z" fill="currentColor"/>'),
  escort:svg('<path d="M2 6h12v10H2zM14 9h4l4 4v3h-8z" fill="currentColor"/><circle cx="7" cy="18" r="2.2" fill="currentColor"/><circle cx="17" cy="18" r="2.2" fill="currentColor"/>'),
  death:svg('<path d="M12 2a8 8 0 00-5 14v4h10v-4a8 8 0 00-5-14z" fill="currentColor"/><path d="M9 11v.5M15 11v.5" stroke="#5a0a1c" stroke-width="3"/>'),
};
export const draftMode=mapId=>MODES[BATTLE_MAPS.find(row=>row.mapId===Number(mapId))?.group]||null;

let preloaded=null;
/** Called while queueing, so the first ban turn does not start on a half-painted screen. */
export function preloadDraftArt(){
  preloaded??=['panels','room','row_ally','row_enemy','row_self','slot','tab_gold','tab_blue',...CATEGORY_ICONS.map(name=>`tab_${name}`),'btn_gold','btn_red','btn_blue','btn_idle','tile_blue','tile_violet','tile_gold']
    .map(name=>Object.assign(new Image(),{decoding:'async',src:`/login_override/rank_draft/${name}.webp`}));
}
export function rankDraftOf(state){
  const draft=state?.multiplayer?.room?.draft;
  return state?.play?.phase==='selecting'&&draft&&draft.phase!=='done'?draft:null;
}

// Short names so two columns fit; the tap-to-open list has the full ones.
const GEMS={4:['Công v.lý','red'],5:['Công n.lượng','red'],8:['Xuyên v.lý','red'],9:['Xuyên n.lượng','red'],10:['Tốc bắn','red'],27:['Chí mạng','red'],
  2:['Phòng thủ','blue'],6:['Giáp v.lý','blue'],7:['Giáp n.lượng','blue'],12:['HP','green'],26:['Hồi HP/5s','green'],28:['Hút máu','green'],29:['Hút máu KN','green'],
  11:['Tốc chạy','gold'],16:['Hồi chiêu','gold']};
const GEM_ORDER=[4,5,12,10,27,16,2,6,7,8,9,28,29,26,11];
/** Summed stats of the crystal board the player's tank will use. */
export function gemStats(extras,catalog){
  const board=extras.boards.find(row=>row.boardId===extras.boardId);
  const {level,attributes}=crystalBoardPreview(board?.items||[],catalog);
  const place=type=>{const i=GEM_ORDER.indexOf(type);return i<0?99:i;};
  return {level,name:board?.name||'',rows:attributes.filter(row=>row.value).sort((a,b)=>place(a.type)-place(b.type)).map(row=>{
    const value=row.valueType===2?row.value*100:row.value;
    return {short:GEMS[row.type]?.[0]||CRYSTAL_ATTRIBUTE_NAMES[row.type]||`Thuộc tính ${row.type}`,name:CRYSTAL_ATTRIBUTE_NAMES[row.type]||`Thuộc tính ${row.type}`,
      color:GEMS[row.type]?.[1]||'gold',value:`${value<0?'':'+'}${value.toFixed(1).replace(/\.0$/,'')}${row.valueType===2?'%':''}`};
  })};
}

const images=new Map(),bounds=new Map();
const loadImage=url=>{if(!images.has(url)){const image=new Image();image.src=url;images.set(url,image.decode().then(()=>image));}return images.get(url);};
/** Visible pixels of a still portrait inside its 200x200 cell. Native cells have very different
 * margins, so a fixed scale leaves some tanks tiny and others cut off. */
async function portraitBounds(node,key){
  if(!bounds.has(key))bounds.set(key,(async()=>{
    const canvas=document.createElement('canvas'),pad=60,side=200+pad*2;canvas.width=canvas.height=side;
    const g=canvas.getContext('2d',{willReadFrequently:true});g.translate(pad,pad);
    for(const layer of node.querySelectorAll('.m8-portrait-layer,img')){
      if(layer.hidden)continue;
      const px=value=>parseFloat(value)||0,style=layer.style,w=px(style.width),h=px(style.height);
      g.save();
      if(layer.tagName==='IMG'){
        const image=await loadImage(layer.src),fit=style.objectFit==='contain'?Math.min(w/image.naturalWidth,h/image.naturalHeight):0;
        const dw=fit?image.naturalWidth*fit:w,dh=fit?image.naturalHeight*fit:h;
        g.drawImage(image,px(style.left)+(w-dw)/2,px(style.top)+(h-dh)/2,dw,dh);
      }else{
        const image=await loadImage(style.backgroundImage.slice(5,-2)),[tx,ty]=(style.transform.match(/-?[\d.]+(?=px)/g)||[0,0]).map(Number);
        const [bx,by]=style.backgroundPosition.split(' ').map(px),[bw,bh]=style.backgroundSize.split(' ').map(px);
        g.beginPath();g.rect(tx,ty,w,h);g.clip();g.drawImage(image,tx+bx,ty+by,bw||image.naturalWidth,bh||image.naturalHeight);
      }
      g.restore();
    }
    const data=g.getImageData(0,0,side,side).data;let x0=side,y0=side,x1=-1,y1=-1;
    for(let y=0;y<side;y++)for(let x=0;x<side;x++)if(data[(y*side+x)*4+3]>90){if(x<x0)x0=x;if(x>x1)x1=x;if(y<y0)y0=y;if(y>y1)y1=y;}
    return x1<x0?null:{x:x0-pad,y:y0-pad,w:x1-x0+1,h:y1-y0+1};
  })().catch(()=>null));
  return bounds.get(key);
}

/** Everything the screen decides from the server state, without touching the DOM. */
export function draftModel(draft,accountId,selected=0){
  const own=String(draft.camp),foe=String(3-draft.camp),ally=draft.teams[own],enemy=draft.teams[foe];
  const me=ally.find(seat=>seat.account_id===accountId)||null,name=draft.phase;
  const banned=new Set([...draft.bans[own],...draft.bans[foe]].map(row=>row.tank_id).filter(Boolean));
  const taken=new Set([...ally,...enemy].map(seat=>seat.tank_id).filter(Boolean));
  const locked=!!me?.tank_id,myBan=name==='ban'&&!!me?.can_ban&&!me.ban_done,myTurn=name==='pick'&&!!me?.active;
  const free=selected>0&&!banned.has(selected)&&!taken.has(selected);
  let action;
  if(locked)action=me.skin_ok?{kind:'idle',icon:'check',label:'ĐÃ SẴN SÀNG'}:{kind:'gold',icon:'check',label:'CHỌN',op:'skin'};
  else if(myBan)action=free?{kind:'red',icon:'ban',label:'CẤM',op:'ban'}:{kind:'idle',icon:'ban',label:'CẤM'};
  else if(myTurn)action=free?{kind:'gold',icon:'lock',label:'KHÓA TANK',op:'lock'}:{kind:'idle',icon:'lock',label:'CHỌN'};
  else if(free&&me?.want_id===selected)action={kind:'idle',icon:'check',label:'ĐÃ BÁO ĐỒNG ĐỘI'};
  else if(free)action={kind:'blue',icon:'want',label:name==='ban'?'NHỜ CẤM DÙM':'TÔI MUỐN',op:'want'};
  else action={kind:'idle',icon:'want',label:name==='ban'?'CHỜ CẤM XONG':'CHỜ TỚI LƯỢT'};
  const camp=draft.steps[draft.step]?.camp;
  const turn=name==='ban'?(myBan?'Lượt cấm của bạn':'Hai đội đang cấm'):name==='ready'?'Sắp vào trận'
    :myTurn?'Lượt của bạn':camp===draft.camp?'Lượt đội bạn':'Lượt đội địch';
  const help=seat=>{
    if(!seat||seat===me||seat.tank_id||!seat.want_id)return null;
    if(myBan&&!(seat.can_ban&&!seat.ban_done))return {label:'Cấm dùm',values:{op:'ban',tank_id:seat.want_id}};
    if(myTurn&&!seat.active)return {label:'Chọn dùm',values:{op:'pick_for',account_id:seat.account_id}};
    return null;
  };
  return {ally,enemy,allyBans:draft.bans[own],enemyBans:draft.bans[foe],me,banned,taken,locked,myBan,myTurn,action,turn,help,
    tone:name==='ban'?'ban':name==='ready'?'ready':camp===draft.camp?'ally':'enemy',
    title:name==='ban'?'CẤM TANK':name==='ready'?'CHUẨN BỊ':'CHỌN TANK'};
}

export class RankDraftView{
  constructor(ui){
    Object.assign(this,{ui,client:ui.client,assets:ui.assets,disposed:false,selected:0,page:0,query:'',category:SELECTION_CATEGORIES[0].id,
      draftKey:'',tileKey:'',skinKey:'',wasTurn:false,portraits:new Set()});
    this.root=element('section',null,'bb-draft');this.root.dataset.testid='rank-draft';this.root.setAttribute('aria-label','Cấm chọn tank xếp hạng');
    this.lite=document.documentElement.classList.contains('bb-is-mobile');
    this.stage=element('div',null,'rd-stage');this.root.append(this.stage);
    this.build();ui.host.append(this.root);
    this.onResize=()=>this.fit();window.addEventListener('resize',this.onResize);this.fit();
    this.root.addEventListener('focusout',()=>setTimeout(()=>{if(!this.disposed)this.fit();},250));
    this.timer=setInterval(()=>this.tick(),200);
  }
  fit(){
    const w=this.root.clientWidth||innerWidth,h=this.root.clientHeight||innerHeight;
    // The on-screen keyboard only shortens the window: keep the size, or the chat box becomes unreadable.
    if(this.width===w&&this.root.contains(document.activeElement)&&document.activeElement.matches('input'))return;
    this.width=w;const fit=Math.min(w/WIDTH,h/HEIGHT),scale=fit<.62?fit:Math.max(.62,fit*.74);
    this.stage.style.transform=`translate(-50%,-50%) scale(${scale})`;this.root.classList.toggle('is-small',scale<.62);
  }
  add(node,x,y,w,h,parent=this.stage){parent.append(at(node,x,y,w,h));return node;}
  build(){
    this.add(Object.assign(element('img',null,'rd-logo'),{src:'/login_override/logo_bb43.png',alt:'',draggable:false}),16,10,206,82);
    this.title=this.add(element('h1',null,'rd-title rd-gold'),702,14,350,56);
    this.clock=this.add(element('strong','','rd-clock rd-gold'),829,68,98,34);this.clock.setAttribute('role','timer');
    this.turn=this.add(element('div','','rd-turn'),681,101,394,28);this.turn.setAttribute('role','status');
    this.steps=this.add(element('ol',null,'rd-steps'),630,128,500,36);

    this.banBoxes=[['ally',130],['enemy',1170]].map(([side,x])=>{
      const box=this.add(element('div',null,`rd-bans is-${side}`),x,90,480,57),label=element('span','','rd-ban-label'),slots=[0,1,2].map(()=>element('span',null,'rd-ban'));
      box.append(label,...slots);return {label,slots,keys:[]};
    });
    this.rows=[['ally',22,451],['enemy',1303,450]].map(([side,x,w])=>ROW_Y.map((y,i)=>{
      const row=this.add(element('article',null,`rd-row is-${side}`),x,y,w,80);
      const parts={row,portrait:element('span',null,'rd-row-tank'),lock:element('span',null,'rd-row-lock'),name:element('strong',''),status:element('span','','rd-row-status'),help:button('rd-help'),key:''};
      parts.help.addEventListener('click',()=>{if(parts.values)this.send(parts.values);});
      const text=element('div',null,'rd-row-text');text.append(parts.name,parts.status);
      row.append(element('i',null,'rd-row-self'),element('i',null,'rd-row-turn'),parts.portrait,element('b',i+1,'rd-row-no'),parts.lock,text,parts.help);return parts;
    }));

    this.pick=this.add(element('div',null,'rd-pick'),489,170,798,454);
    this.tabs=SELECTION_CATEGORIES.slice(0,4).map((category,i)=>{
      const tab=button('rd-tab',category.label,()=>{this.category=category.id;this.page=0;this.refresh();});
      tab.append(Object.assign(element('img'),{src:`/login_override/rank_draft/tab_${CATEGORY_ICONS[i]}.webp`,alt:'',draggable:false}),element('span',['Tất Cả','Tấn Công','Phòng Thủ','Hỗ Trợ'][i]));
      return this.add(tab,[12,159,301,443][i],10,[143,138,138,128][i],54,this.pick)&&{tab,category};
    });
    this.search=element('input');this.search.type='search';this.search.placeholder='Tìm tank...';this.search.maxLength=40;this.search.setAttribute('aria-label','Tìm tank');
    this.search.dataset.testid='rd-search';
    this.search.addEventListener('input',()=>{this.query=this.search.value.toLocaleLowerCase('vi').trim();this.page=0;this.refresh();});
    const searchBox=this.add(element('label',null,'rd-search'),578,16,206,42,this.pick);searchBox.append(this.search,icon('search'));
    this.grid=this.add(element('div',null,'rd-grid'),13,73,772,297,this.pick);
    this.tiles=Array.from({length:PAGE},()=>{
      const tile=button('rd-tile'),art=element('span',null,'rd-tile-art'),name=element('span','','rd-tile-name'),tag=element('span','','rd-tile-tag');
      tile.append(art,tag,name);const parts={tile,art,name,tag,tankId:0,key:''};
      tile.addEventListener('click',()=>this.choose(parts.tankId));this.grid.append(tile);return parts;
    });
    this.empty=this.add(element('p','Không tìm thấy tank','rd-empty'),13,200,772,40,this.pick);
    const pages=this.add(element('div',null,'rd-pages'),264,394,268,40,this.pick);
    this.prevPage=button('','Trang trước',()=>{this.page--;this.refresh();});this.prevPage.append(icon('prev'));
    this.nextPage=button('','Trang sau',()=>{this.page++;this.refresh();});this.nextPage.append(icon('next'));
    this.pageText=element('span');pages.append(this.prevPage,this.pageText,this.nextPage);
    this.grid.addEventListener('wheel',event=>{if(Math.abs(event.deltaY)<8||performance.now()-(this.wheelAt||0)<220)return;this.wheelAt=performance.now();this.page+=Math.sign(event.deltaY);this.refresh();},{passive:true});
    let swipe=null;
    this.grid.addEventListener('pointerdown',event=>{swipe=event.clientX;});
    this.grid.addEventListener('pointerup',event=>{if(swipe!=null&&Math.abs(event.clientX-swipe)>50){this.page+=event.clientX<swipe?1:-1;this.swiped=performance.now();this.refresh();}swipe=null;});

    this.skins=this.add(element('div',null,'rd-skins'),489,170,798,454);this.skins.hidden=true;
    this.skinTitle=this.add(element('h2','','rd-gold'),120,8,562,48,this.skins);
    this.hero=this.add(element('div',null,'rd-hero'),239,46,320,246,this.skins);
    this.skinPrev=this.add(button('rd-skin-arrow','Skin trước',()=>{this.skinPage--;this.drawSkins();}),2,338,30,60,this.skins);this.skinPrev.append(icon('prev'));
    this.skinList=this.add(element('div',null,'rd-skin-list'),32,296,734,146,this.skins);
    this.skinNext=this.add(button('rd-skin-arrow','Skin sau',()=>{this.skinPage++;this.drawSkins();}),766,338,30,60,this.skins);this.skinNext.append(icon('next'));

    this.map=this.add(element('div',null,'rd-map'),37,680,468,112);this.mapImage=element('img');this.mapImage.alt='';this.mapImage.draggable=false;
    this.mapName=element('strong','');this.mapMini=element('img',null,'rd-map-mini');this.mapMini.alt='Sơ đồ';this.mapMini.draggable=false;this.map.append(this.mapImage,this.mapName,this.mapMini);
    this.mode=this.add(element('span','','rd-mode'),346,647,156,30);this.mode.dataset.testid='rd-mode';
    this.gems=this.add(button('rd-gems','Xem đủ chỉ số bảng ngọc',()=>{this.gemList.hidden=!this.gemList.hidden;}),864,685,380,84);this.gems.dataset.testid='rd-gems';
    this.gemList=this.add(element('div',null,'rd-gem-list'),864,0,380);this.gemList.hidden=true;
    this.stage.addEventListener('pointerdown',event=>{if(!this.gemList.hidden&&!this.gemList.contains(event.target)&&!this.gems.contains(event.target))this.gemList.hidden=true;});
    this.extras=createSelectionExtras({host:this.stage,client:this.client,assets:this.assets,run:this.ui.run});
    this.skillName=this.add(element('span','','rd-skill-name'),548,743,266,26);

    this.add(element('strong','Chat đội','rd-chat-title'),1342,647,340,32);
    this.chat=this.add(element('div',null,'rd-chat'),1284,684,452,103);this.chatLog=element('div',null,'rd-chat-log');this.chatLog.setAttribute('role','log');
    const form=element('form',null,'rd-chat-form');this.chatInput=element('input');this.chatInput.maxLength=80;this.chatInput.placeholder='Chat với đội...';this.chatInput.setAttribute('aria-label','Chat đội');
    const quick=button('rd-quick','Câu nhanh',()=>{this.quick.hidden=!this.quick.hidden;}),send=button('rd-send','Gửi');quick.append(icon('quick'));send.append(icon('send'));send.type='submit';
    form.append(this.chatInput,quick,send);
    form.addEventListener('submit',event=>{event.preventDefault();this.say(this.chatInput.value);});
    this.chat.append(this.chatLog,form);
    this.quick=this.add(element('div',null,'rd-quick-list'),1440,590,292);this.quick.hidden=true;
    for(const text of QUICK)this.quick.append(Object.assign(button('',text,()=>{this.quick.hidden=true;this.say(text);}),{textContent:text}));

    this.main=this.add(button('rd-main','',()=>this.act()),529,782,568,90);this.main.dataset.testid='rd-main';
    this.mainIcon=element('i',null,'rd-main-ico');this.mainText=element('span');
    for(const kind of ['gold','blue','red','idle'])this.main.append(element('i',null,`rd-plate is-${kind}`));
    this.main.append(this.mainIcon,this.mainText);
    this.skip=this.add(button('rd-skip','',()=>this.send({op:'ban',tank_id:0})),1120,801,150,46);this.skip.textContent='Không cấm';
    this.toast=this.add(element('div','','rd-toast'),587,700,600);this.toast.setAttribute('role','alert');this.toast.hidden=true;
  }

  /** Portraits own animation entries, so every replaced one is disposed. */
  /** `look`: {haloId, level, animate}. The halo and skin effects are the ones of the Garage. */
  portrait(host,tankId,externalId,[width,height,x=width/2,y=height/2],{haloId=0,level=5,animate=false,max=1.6}={}){
    for(const old of host.querySelectorAll('.m8-portrait')){this.portraits.delete(old);old.dispose?.();}
    if(!tankId){host.replaceChildren();return;}
    const tank={tankId,level,containerType:0,haloId,...(externalId?{externalId}:{})},external=externalId||this.assets.tankExternal(tank);
    const node=this.assets.createPortrait(external,{size:200,tank,animate,preferNative:max>1.6});
    this.portraits.add(node);host.replaceChildren(node);node.style.opacity='0';
    // Placed by its plain still frame: halos and moving effects must not change the tank's size.
    const key=`${node.dataset.externalId}:${tankId}`,ruler=bounds.has(key)?null:this.assets.createPortrait(external,{size:200,tank,animate:false,clearEffect:true});
    portraitBounds(ruler,key).then(box=>{
      ruler?.dispose?.();
      const b=box||{x:20,y:20,w:160,h:160},scale=Math.min(width/b.w,height/b.h,max);
      node.style.transform=`translate(${x-(b.x+b.w/2)*scale}px,${y-(b.y+b.h/2)*scale}px) scale(${scale})`;node.style.opacity='';
    });
  }
  async send(values){
    if(this.sending||this.disposed)return false;
    this.sending=true;
    try{await this.client.draftCommand(values);return true;}
    catch(error){if(!this.disposed)this.notify(error.message);return false;}
    finally{this.sending=false;}
  }
  notify(text){this.toast.textContent=text;this.toast.hidden=false;clearTimeout(this.toastTimer);this.toastTimer=setTimeout(()=>{this.toast.hidden=true;},2600);}
  async say(text){
    text=String(text).trim();
    if(text&&await this.send({op:'say',text}))this.chatInput.value='';
  }
  choose(tankId){
    if(!tankId||performance.now()-(this.swiped||0)<250)return;
    this.selected=tankId;this.refresh();
    // On turn the server must know the choice too: it is what the timeout locks / bans.
    if((this.model.myTurn||this.model.myBan)&&this.model.me?.want_id!==tankId){
      clearTimeout(this.wishTimer);
      this.wishTimer=setTimeout(()=>{if(!this.disposed&&(this.model.myTurn||this.model.myBan)&&this.selected===tankId)this.client.draftCommand({op:'want',tank_id:tankId}).catch(()=>{});},180);
    }
  }
  async act(){
    const {op}=this.model.action,tank_id=this.selected,name=this.assets.tankName(tank_id);
    if(!op)return;
    clearTimeout(this.wishTimer);
    if(op==='skin')return this.send({op});
    if(op!=='want')return this.send({op,tank_id});
    const text=this.draft.phase==='ban'?`Cấm dùm mình ${name} nhé!`:`Tôi muốn chọn ${name}!`;
    if(await this.send({op,tank_id}))this.client.draftCommand({op:'say',text}).catch(()=>{});
  }

  update(state){
    if(this.disposed)return;
    const draft=rankDraftOf(state);if(!draft)return;
    const previous=this.draft;this.state=state;this.draft=draft;
    this.deadline=draft.received_mono+draft.remaining_ms;
    if(previous?.phase!==draft.phase){this.selected=0;this.page=0;this.query=this.search.value='';}
    this.extras.update(state);
    setText(this.skillName,this.extras.root.querySelector('.m82-selection-guild-icon')?.getAttribute('aria-label')||'');
    const name=battleMapName(state.flow.mapId),map=this.assets.m3.maps[String(state.flow.mapId)]?.preview;
    const scene=window.bbMapBackground?.(name,map?.logicalPath)?.match(/pvp_bg_(\w+)\.jpg/)?.[1],src=scene?`/login_override/rank_draft/maps/${scene}.webp`:map?.url;
    if(src&&this.mapImage.getAttribute('src')!==src)this.mapImage.src=src;
    const mini=this.assets.get(this.assets.loadingPresentation?.maps?.[state.flow.mapId]?.miniKey||'');this.mapMini.hidden=!mini;
    if(mini&&this.mapMini.getAttribute('src')!==mini.url)this.mapMini.src=mini.url;
    setText(this.mapName,name);this.drawMode(state.flow.mapId);this.drawGems();
    this.refresh();
  }
  refresh(){
    const {draft,state}=this;if(!draft||this.disposed)return;
    let model=draftModel(draft,state.accountId,this.selected);
    if(this.selected&&(model.banned.has(this.selected)||model.taken.has(this.selected)))this.selected=0;
    if(!this.selected&&model.me?.want_id)this.selected=model.me.want_id;
    this.model=model=draftModel(draft,state.accountId,this.selected);
    this.root.dataset.phase=draft.phase;this.root.dataset.tone=model.tone;this.root.classList.toggle('is-my-turn',model.myTurn||model.myBan);
    setText(this.title,model.title);setText(this.turn,model.turn);
    if((model.myTurn||model.myBan)&&!this.wasTurn)this.ui.menuAudio.effect('common');this.wasTurn=model.myTurn||model.myBan;

    const stepKey=JSON.stringify([draft.steps,draft.step,draft.phase]);
    if(stepKey!==this.stepKey){
      this.stepKey=stepKey;
      this.steps.replaceChildren(...draft.steps.map((step,i)=>element('li',step.count,[step.camp===draft.camp?'is-ally':'is-enemy',
        draft.phase==='pick'&&i===draft.step?'is-now':'',draft.phase==='ready'||draft.phase==='pick'&&i<draft.step?'is-done':''].join(' ').trim())));
    }
    for(const [i,bans] of [model.allyBans,model.enemyBans].entries()){
      const box=this.banBoxes[i];setText(box.label,`Cấm (${bans.filter(row=>row.done).length}/${bans.length})`);
      box.slots.forEach((slot,j)=>{
        const ban=bans[j],key=ban?`${ban.done}:${ban.tank_id}`:'none';if(box.keys[j]===key)return;box.keys[j]=key;
        slot.className=`rd-ban${ban?.tank_id?' is-tank':ban?.done?' is-none':''}`;
        this.portrait(slot,ban?.tank_id||0,0,[80,44,42,24]);
        slot.append(ban?.tank_id?icon('ban'):element('span',ban?.done?'∅':'?'));
        slot.title=ban?.tank_id?`Bị cấm: ${this.assets.tankName(ban.tank_id)}${ban.asked_by?` · cấm dùm ${ban.asked_by}`:''}`:ban?.done?'Không cấm':'Chưa cấm';
      });
    }
    for(const [i,team] of [model.ally,model.enemy].entries())team.forEach((seat,j)=>this.drawRow(this.rows[i][j],seat,i===0,model));
    this.pick.hidden=model.locked;this.skins.hidden=!model.locked;
    if(model.locked)this.updateSkins(model.me);else this.updateGrid(model);
    this.main.dataset.kind=model.action.kind;this.main.disabled=!model.action.op;setText(this.mainText,model.action.label);
    if(this.mainIcon.dataset.icon!==model.action.icon){this.mainIcon.dataset.icon=model.action.icon;this.mainIcon.replaceChildren(icon(model.action.icon));}
    this.skip.hidden=!model.myBan;
    this.drawChat();this.tick();
  }
  drawRow(parts,seat,ally,model){
    const {draft}=this,help=ally?model.help(seat):null,me=seat===model.me,ban=draft.phase==='ban';
    const key=JSON.stringify([seat,help,me,draft.phase]);if(parts.key===key)return;parts.key=key;
    const wish=!seat.tank_id&&seat.want_id?this.assets.tankName(seat.want_id):'';
    parts.row.classList.toggle('is-active',seat.active);parts.row.classList.toggle('is-me',me);
    parts.row.classList.toggle('is-locked',!!seat.tank_id);parts.row.classList.toggle('is-wish',!!wish);
    const shown=seat.tank_id||seat.want_id,own=me?this.state.meta.tanks.find(tank=>tank.tankId===shown&&tank.containerType===0):null;
    const halo=seat.tank_id?seat.halo_id||0:own?.haloId||0,level=seat.tank_id?seat.tank_level||5:own?.level||5,look=`${shown}:${seat.external_id}:${halo}`;
    if(parts.look!==look){parts.look=look;this.portrait(parts.portrait,shown,seat.tank_id?seat.external_id:own?.externalId||0,[114,62,60,34],{haloId:halo,level,animate:!!seat.tank_id&&!this.lite});}
    parts.name.replaceChildren(document.createTextNode(seat.name));if(me)parts.name.append(element('em',' (Bạn)'));
    let status;
    if(seat.tank_id)status=`${this.assets.tankName(seat.tank_id)}${seat.picked_by?` · nhờ ${seat.picked_by}`:''}`;
    else if(wish)status=help?wish:`${ban?'Muốn cấm':'Muốn'} ${wish}`;
    else if(ban)status=seat.active?'Đang cấm':seat.can_ban?'Đã cấm':'Chờ chọn';
    else status=seat.active?'Đang chọn':'Chờ chọn';
    setText(parts.status,status);parts.status.title=status;
    const ready=draft.phase==='ready'&&seat.skin_ok;parts.lock.classList.toggle('is-ready',ready);parts.lock.title=ready?'Sẵn sàng':'Đã khóa';
    parts.lock.replaceChildren(...(seat.tank_id?[icon(ready?'check':'lock')]:[]));
    parts.values=help?.values||null;parts.help.hidden=!help;setText(parts.help,help?.label||'');
  }
  updateGrid(model){
    const {draft,state}=this,ban=draft.phase==='ban';
    const listKey=JSON.stringify([ban,state.meta.revision,state.meta.tanks.length,this.category,this.query]);
    if(listKey!==this.listKey){
      this.listKey=listKey;const owned=new Map(state.meta.tanks.map(tank=>[Number(tank.tankId),tank]));
      const pool=ban?Object.keys(this.assets.garage.tanks).map(id=>owned.get(Number(id))||{tankId:Number(id),level:5,containerType:0}).map(tank=>({...tank,containerType:0})):state.meta.tanks;
      this.items=selectionTanks(pool,this.assets.garage,this.category,this.query);
    }
    const pages=Math.max(1,Math.ceil(this.items.length/PAGE));this.page=Math.max(0,Math.min(pages-1,this.page));
    setText(this.pageText,`${this.page+1} / ${pages}`);this.prevPage.disabled=this.page===0;this.nextPage.disabled=this.page===pages-1;
    this.empty.hidden=!!this.items.length;
    for(const {tab,category} of this.tabs)tab.setAttribute('aria-pressed',String(category.id===this.category));
    const wishes=new Map(model.ally.filter(seat=>seat!==model.me&&seat.want_id&&!seat.tank_id).map(seat=>[seat.want_id,seat.name]));
    this.tiles.forEach((parts,i)=>{
      const tank=this.items[this.page*PAGE+i];parts.tile.hidden=!tank;parts.tankId=tank?.tankId||0;
      if(!tank)return;
      const id=tank.tankId,banned=model.banned.has(id),taken=model.taken.has(id),animate=!banned&&!taken&&(!this.lite||id===this.selected);
      const key=`${id}:${tank.externalId}:${tank.haloId}:${animate}`;
      if(parts.key!==key){
        parts.key=key;this.portrait(parts.art,id,this.assets.tankExternal(tank),[136,102,73,60],{haloId:tank.haloId||0,level:tank.level,animate});
        setText(parts.name,this.assets.tankName(id));parts.tile.title=this.assets.tankName(id);parts.tile.setAttribute('aria-label',this.assets.tankName(id));
        parts.tile.dataset.tankId=id;parts.tile.dataset.look=['blue','violet','blue','gold'][id%4];
      }
      parts.tile.disabled=banned||taken;parts.tile.setAttribute('aria-pressed',String(id===this.selected));
      parts.tile.classList.toggle('is-banned',banned);parts.tile.classList.toggle('is-taken',taken);
      setText(parts.tag,banned?'BỊ CẤM':taken?'ĐÃ CHỌN':wishes.has(id)?`${wishes.get(id)} muốn`:'');
    });
  }

  serverSeconds(){const clock=this.client.lastClock;return clock?clock.packet.serverTimeSeconds+(performance.now()-clock.receivedAt)/1000:Date.now()/1000;}
  updateSkins(me){
    const {meta}=this.state,tank=meta.tanks.find(row=>row.tankId===me.tank_id&&row.containerType===0)||{tankId:me.tank_id,level:5};
    const key=[me.tank_id,tank.externalId,meta.revision].join(':');if(key===this.skinKey)return;this.skinKey=key;
    this.skinTank=tank;setText(this.skinTitle,`CHỌN SKIN · ${this.assets.tankName(me.tank_id).toLocaleUpperCase('vi')}`);
    let rows=tank.uuid?skinGalleryWithCustom(this.assets.garage,meta,tank,this.assets.presentation,this.serverSeconds()):[];
    if(tank.externalId&&!rows.some(row=>row.externalId===tank.externalId))rows.unshift({externalId:tank.externalId,name:'Đang dùng',active:true,owned:true,usable:true});
    if(!rows.length)rows=[{externalId:0,name:'Mặc định',active:true,owned:true,usable:true}];
    const usable=row=>row.active||row.owned!==false&&row.usable!==false;
    const rank=row=>isCustomSkin(row.externalId)?0:usable(row)?1:2;   // this server's own, owned, locked; the same order whatever is worn
    this.skinRows=rows.slice().sort((a,b)=>rank(a)-rank(b)).map(row=>({...row,usable:usable(row)}));
    const current=Math.max(0,this.skinRows.findIndex(row=>row.active&&row.usable));this.skinPage=Math.floor(current/4);
    this.portrait(this.hero,me.tank_id,this.skinRows[current].externalId,[350,214,160,124],{haloId:this.skinTank.haloId||0,level:this.skinTank.level,animate:true,max:2});this.drawSkins();
  }
  drawSkins(){
    const pages=Math.max(1,Math.ceil(this.skinRows.length/4));this.skinPage=Math.max(0,Math.min(pages-1,this.skinPage));
    this.skinPrev.hidden=this.skinPage===0;this.skinNext.hidden=this.skinPage===pages-1;
    for(const old of this.skinList.querySelectorAll('.m8-portrait')){this.portraits.delete(old);old.dispose?.();}
    this.skinList.replaceChildren(...this.skinRows.slice(this.skinPage*4,this.skinPage*4+4).map(row=>{
      const card=button('rd-skin',row.name,()=>this.equip(row)),art=element('span',null,'rd-skin-art');
      this.portrait(art,this.skinTank.tankId,row.externalId,[164,112,88,62],{animate:!this.lite});
      card.disabled=!row.usable;card.setAttribute('aria-pressed',String(!!row.active));card.title=row.usable?row.name:`${row.name} · Chưa sở hữu`;
      card.append(art,element('span',row.name||'Skin','rd-skin-name'));if(row.active)card.append(icon('check','rd-skin-ok'));
      if(!row.usable)card.append(icon('lock','rd-skin-lock'));return card;
    }));
  }
  async equip(row){
    if(row.active||this.equipping||!this.skinTank.uuid)return;
    const gate=this.client.gate,uuid=this.skinTank.uuid,after=gate?.sequence||0;if(!gate)return;
    const token=row.equipmentToken??(row.itemUuid||(row.levelLook&&row.externalId?`level-look:${row.externalId}`:''));
    this.equipping=true;this.skinList.classList.add('is-busy');
    try{
      gate.send(encodeEquipSkin(uuid,String(token)));
      const packet=await Promise.race([gate.until(history=>history.find(p=>p.sequence>after&&(p.type==='tankInstanceUpdated'&&p.tank?.uuid===uuid&&p.op===10
        ||p.type==='systemError'&&p.requestId===207||p.type==='tankOperationFailed'&&p.tankUuid===uuid)),'đổi ngoại hình'),
      new Promise((_,reject)=>setTimeout(()=>reject(new Error('Máy chủ chưa phản hồi đổi skin.')),4000))]);
      if(packet?.type!=='tankInstanceUpdated')throw new Error(packet?.params?.join('\n')||'Không thể trang bị skin này.');
      if(this.disposed)return;
      for(const other of this.skinRows)other.active=other.externalId===row.externalId;   // the list may have been rebuilt meanwhile
      this.portrait(this.hero,this.skinTank.tankId,row.externalId,[350,214,160,124],{haloId:this.skinTank.haloId||0,level:this.skinTank.level,animate:true,max:2});this.drawSkins();
      // Already confirmed: let everybody see the new look.
      if(this.model.me?.skin_ok)this.client.draftCommand({op:'skin'}).catch(()=>{});
    }catch(error){if(!this.disposed)this.notify(error.message);}
    finally{this.equipping=false;this.skinList.classList.remove('is-busy');}
  }

  drawMode(mapId){
    if(this.modeMap===mapId)return;this.modeMap=mapId;
    const mode=draftMode(mapId);this.mode.hidden=!mode;if(!mode)return;
    const art=element('i',null,'rd-ico');art.innerHTML=MODE_ICONS[mode[1]];
    this.mode.dataset.mode=mode[1];this.mode.title=battleObjectiveText(mapId);this.mode.replaceChildren(art,element('span',mode[0]));
  }
  drawGems(){
    const stats=gemStats(this.extras.model,this.assets.crystals),key=JSON.stringify(stats);if(key===this.gemKey)return;this.gemKey=key;
    const line=(row,label)=>{const node=element('span',null,`rd-gem is-${row.color}`);node.append(element('i'),element('span',label),element('b',row.value));return node;};
    this.gems.replaceChildren(...stats.rows.map(row=>line(row,row.short)));
    if(!stats.rows.length)this.gems.append(element('span','Bảng này chưa lắp ngọc','rd-gem-none'));
    this.gemList.replaceChildren(element('strong',`${stats.name||'Bảng ngọc'} · Tổng cấp ${stats.level}`),...stats.rows.map(row=>line(row,row.name)));
  }
  /** Team chat only: the other team stays anonymous until the loading screen. */
  drawChat(){
    const rows=this.draft.chat,key=rows.at(-1)?.seq??0;if(key===this.chatKey)return;this.chatKey=key;
    this.chatLog.replaceChildren(...rows.map(row=>{const line=element('p');line.append(element('b',`${row.name}: `),document.createTextNode(row.text));return line;}));
    if(!rows.length)this.chatLog.append(element('p','Chỉ đồng đội thấy tin nhắn ở đây.','rd-chat-hint'));
    this.chatLog.scrollTop=this.chatLog.scrollHeight;
  }
  tick(){
    if(!this.draft)return;
    const left=Math.max(0,Math.ceil((this.deadline-performance.now())/1000));
    setText(this.clock,left);this.clock.classList.toggle('is-low',left<=5&&(this.model.myTurn||this.model.myBan||this.draft.phase==='ready'));
  }
  dispose(){
    if(this.disposed)return;this.disposed=true;clearInterval(this.timer);clearTimeout(this.toastTimer);clearTimeout(this.wishTimer);
    window.removeEventListener('resize',this.onResize);this.extras.dispose();for(const node of this.portraits)node.dispose?.();this.portraits.clear();this.root.remove();
  }
}
