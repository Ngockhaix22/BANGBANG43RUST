import {buildRankedPanel} from './m813_ranked.js';
import {element,assetImage,textInput,setText} from './m8_ui_helpers.js';
import {createNativePanel} from './m81_native_panel.js';
import {attachListScrollbar} from './m81404_list_scrollbar.js';
import {attachMasteryBadge} from './tank_mastery_badge.js';
import {BATTLE_MAPS,PRACTICE_MAP,isBattleMap as isPKMap,isBattleMode as isPKMode,battleMapName as pkMapName} from './m810_modes.js';
import {ROOM_SIDEBAR_PLAYER_LAYOUT as SIDEBAR,roomOrnamentRect,roomNamePresentation,styleRoomPlayerName} from './m81330_room_layout.js';
import {sharedWaitingRoom,roomPerson,roomCanStart,roomAction,createRoomsOnlineList} from './m81337_rooms_ui.js';

const ROOM_PICKER_MAPS=Object.freeze(BATTLE_MAPS.filter(m=>m.mode!==PRACTICE_MAP.mode));
const ROOM_PICKER_GROUPS=Object.freeze(['Tất cả','PK','Phá trụ','Chiếm cứ điểm','Sinh Tử','Hộ tống']);

// RoomFrame.FREE / FreePvePlayerFrame and SummerHallFrame. All mutations
// continue through the existing native client actions and acknowledgements.
export const NATIVE_ROOM_LAYOUT=Object.freeze({width:1018,height:618,columns:[20,177,334,491,648],
  rows:[81,239],card:[158,159],avatar:[29,51,100,100],menu:[251,561,760,46]});
const mapName=pkMapName;
const at=(node,x,y,w,h)=>{Object.assign(node.style,{position:'absolute',left:`${x}px`,top:`${y}px`});
  if(w!=null)node.style.width=`${w}px`;if(h!=null)node.style.height=`${h}px`;return node;};
const get=(ui,key)=>ui.assets.get(key.startsWith('flow.')?key:'flow.'+key);
function art(ui,key,x=0,y=0,w=null,h=null){const a=get(ui,key);return at(assetImage(a,'','m8-art'),x,y,w??a?.width,h??a?.height);}
function label(text,x,y,w,h=22,extra=''){return at(element('span',text,`m84-flow-label ${extra}`),x,y,w,h);}
function button(ui,key,title,callback,x,y,{icon=null,...options}={}){
  const b=ui.imageButton('flow.'+key,title,callback,x,y,options);
  if(icon){const a=get(ui,icon),w=options.width??get(ui,key)?.width,h=options.height??get(ui,key)?.height;
    if(a)b.append(art(ui,icon,(w-a.width)/2,(h-a.height)/2,a.width,a.height));}return b;
}
function levelBadge(ui,level,x,y,scale=.5){
  const holder=at(element('span',null,'m84-flow-level'),x,y,80,40);holder.style.transform=`scale(${scale})`;
  holder.setAttribute('aria-label',`Cấp ${level}`);
  const a=ui.assets.get(`chrome.charLevel${Number(level)||0}`);if(a)holder.append(at(assetImage(a),0,0,a.width,a.height));
  const fx=level>=11&&ui.assets.get(`chrome.charLevelEffect${Math.min(6,Math.floor((level-11)/5)+1)}`);
  if(fx)holder.append(at(ui.assets.menuArt(fx),0,0,80,40));return holder;
}
function ornament(ui,itemId,size){
  const row=ui.assets.accountPresentation?.decorations?.[String(itemId)],key=row?.[size+'Key'];
  const a=key&&ui.assets.get(key);if(!a)return null;
  const box=roomOrnamentRect(a,size);if(!box)return null;
  const node=at(ui.assets.menuArt(a,'','m84-flow-ornament',{nativePriority:20}),box.x,box.y,box.width,box.height);
  node.dataset.fit=box.fit;
  const clip=at(element('div',null,'m81330-room-ornament-clip'),0,0,box.clipWidth,box.clipHeight);
  clip.append(node);return clip;
}
function scrollbar(ui,height,{green=false,onUp=null,onDown=null}={}){
  const prefix=green?'darkgreen_scrollbar':'scrollbar',root=at(element('div',null,'m84-flow-scrollbar'),0,0,16,height);
  root.append(art(ui,prefix+'_bk',0,16,16,height-32),button(ui,prefix+'_up','Cuộn lên',onUp,0,0),
    button(ui,prefix+'_down','Cuộn xuống',onDown,0,height-18));return root;
}
/** The green scroll bar of the player list. */
function listScrollbar(ui,list,height){
  const root=scrollbar(ui,height,{green:true,onUp:()=>{},onDown:()=>{}}),[up,down]=root.querySelectorAll('button');
  attachListScrollbar(root,list,{height,up,down,block:get(ui,'darkgreen_scrollbar_block')});return root;
}
const FLOW_CHAT_TABS=Object.freeze([
  {id:'all',label:'Tổng',send:'world',btn:'Thế giới'},
  {id:'room',label:'Room',send:'room',btn:'Room'},
  {id:'team',label:'Team',send:'team',btn:'Team'},
  {id:'guild',label:'Guild',send:'guild',btn:'Guild'},
  {id:'whisper',label:'Chat riêng',send:'whisper',btn:'Mật'},
]);
const FLOW_CHAT_META=Object.freeze({
  world:{tag:'TG',cls:'is-world'},
  room:{tag:'Phòng',cls:'is-room'},
  team:{tag:'Đội',cls:'is-team'},
  guild:{tag:'Guild',cls:'is-guild'},
  whisper:{tag:'Mật',cls:'is-whisper'},
  system:{tag:'HT',cls:'is-sys'},
});
function fmtFlowChatTime(ms){
  const d=new Date(ms||Date.now());
  return `${String(d.getHours()).padStart(2,'0')}:${String(d.getMinutes()).padStart(2,'0')}`;
}
function createChat(ui,isRoom){
  const root=at(element('section',null,'m84-native-chat'),isRoom?9:10,407,464,202);
  root.setAttribute('aria-label','Khung chat');
  const bk=art(ui,'chatBk',0,-6);bk.classList.add('m84-chat-bk');
  root.append(bk);
  let viewTab='all';
  let sendChannel=isRoom?'room':'world';
  let whisperTarget=null;
  let clearedUpToId=0;
  let lastSnap={self:null,messages:[]};
  const notices=[];

  const log=at(element('div',null,'m84-chat-log'),30,28,398,120);
  log.setAttribute('role','log');
  log.dataset.testid='m84-chat-log';

  const tabNodes=[];
  const syncTabs=()=>{
    for(const item of tabNodes){
      const active=item.def.id===viewTab;
      const asset=get(ui,active?'chat_channel_select':'chat_channel_item');
      if(asset&&item.btn.firstChild)item.btn.firstChild.src=asset.url;
      item.btn.setAttribute('aria-selected',String(active));
      item.btn.classList.toggle('is-active',active);
    }
  };
  const input=at(element('form',null,'m84-chat-input'),0,159,240,40);
  input.append(art(ui,'chatbghead',6,-3),art(ui,'chatbgmid',116,-3,100,43),art(ui,'chatbgtail',216,-3));
  const chLabel=label(isRoom?'Room':'Thế giới',24,3,56,19,'m84-chat-channel');
  const chBtn=at(element('button',null,'m84-chat-ch-btn'),14,6,94,24);
  chBtn.type='button';
  chBtn.title='Chọn kênh gửi chat';
  chBtn.dataset.testid='m84-chat-channel-btn';
  chBtn.append(chLabel);

  const chPop=element('div',null,'m84-chat-pop');
  chPop.hidden=true;
  const quickPop=element('div',null,'m84-chat-pop m84-quick-pop');
  quickPop.hidden=true;
  quickPop.dataset.testid='m84-quick-chat-pop';
  const closePop=()=>{chPop.hidden=true;quickPop.hidden=true;};

  const field=at(element('input',null,'m84-chat-field'),114,7,90,24);
  field.type='text';
  field.maxLength=200;
  field.autocomplete='off';
  field.placeholder='Nhập chat…';
  field.setAttribute('aria-label','Nhập tin nhắn chat');
  field.dataset.testid='m84-chat-input';

  const quickBtn=at(element('button','⚡','m84-quick-chat-btn'),206,7,24,24);
  quickBtn.type='button';
  quickBtn.title='Câu chat nhanh';
  quickBtn.dataset.testid='m84-quick-chat-btn';

  const visibleTabs=isRoom?FLOW_CHAT_TABS:FLOW_CHAT_TABS.filter(t=>t.id!=='room'&&t.id!=='team');
  const syncChannelUI=()=>{
    const found=visibleTabs.find(t=>t.send===sendChannel)||visibleTabs[0];
    const txt=sendChannel==='whisper'&&whisperTarget?`@${whisperTarget.name.slice(0,6)}`:found.btn;
    setText(chLabel,txt);
    field.placeholder=sendChannel==='whisper'
      ?(whisperTarget?`Mật → ${whisperTarget.name}`:'/w <tên> <tin>')
      :'Nhập chat…';
  };
  const startWhisper=(username,name)=>{
    if(!username)return;
    whisperTarget={username,name:name||username};
    sendChannel='whisper';
    viewTab='whisper';
    syncTabs();
    syncChannelUI();
    render(true);
    closePop();
    field.focus();
  };
  const appendNotice=msg=>{
    notices.push({id:-Date.now()-Math.random(),channel:'system',body:msg,createdMs:Date.now(),isNotice:true});
    if(notices.length>12)notices.shift();
    render(true);
  };
  const render=(forceBottom=false)=>{
    const nearBottom=forceBottom||(log.scrollHeight-log.scrollTop-log.clientHeight<32);
    const currentRoomId=Number(ui.state?.play?.room?.roomId||0);
    const msgs=(lastSnap.messages||[]).filter(m=>{
      if(m.id<=clearedUpToId)return false;
      if(m.channel==='room'||m.channel==='team'){
        if(!isRoom||currentRoomId<=0)return false;
        if(Number(m.roomId||0)>0&&Number(m.roomId)!==currentRoomId)return false;
      }
      return viewTab==='all'||m.channel===viewTab;
    });
    const combined=[...msgs,...notices];
    const frag=document.createDocumentFragment();
    if(!combined.length){
      frag.append(element('p',viewTab==='all'?'Chưa có tin nhắn. Hãy nhập chat ở bên dưới!':'Chưa có tin nhắn trong kênh này.','m84-chat-empty'));
    }else{
      const selfUser=lastSnap.self?.username||'';
      for(const m of combined){
        const meta=FLOW_CHAT_META[m.channel]||FLOW_CHAT_META.world;
        const row=element('p',null,`m84-chat-row ${meta.cls}${m.isNotice?' is-notice':''}`);
        row.append(element('span',fmtFlowChatTime(m.createdMs),'m84-chat-ts'),' ');
        const isMe=!!(selfUser&&m.senderUser===selfUser);
        if(m.channel==='whisper'){
          const peerUser=isMe?(m.targetUser||''):(m.senderUser||'');
          const peerName=isMe?(m.targetName||m.targetUser||''):(m.senderName||m.senderUser||'');
          row.append(element('span',isMe?'[Mật→':'[Mật←','m84-chat-tag'));
          const peerBtn=element('button',peerName,`m84-chat-sender${isMe?' is-me':''}`);
          peerBtn.type='button';
          if(peerUser)peerBtn.onclick=ev=>{ev.stopPropagation();window.fvnChatBus?.openPlayerMenu?.(peerBtn,peerUser,peerName,false,startWhisper);};
          row.append(peerBtn,element('span',']','m84-chat-tag'),': ',element('span',m.body,'m84-chat-body'));
        }else{
          row.append(element('span',`[${meta.tag}]`,'m84-chat-tag'),' ');
          if(m.channel!=='system'){
            const senderLabel=m.senderName||m.senderUser||'Người chơi';
            const senderBtn=element('button',senderLabel,`m84-chat-sender${isMe?' is-me':''}`);
            senderBtn.type='button';
            senderBtn.title=`Nhấn vào ${senderLabel} để mở tùy chọn`;
            senderBtn.onclick=ev=>{ev.stopPropagation();window.fvnChatBus?.openPlayerMenu?.(senderBtn,m.senderUser,senderLabel,isMe,startWhisper);};
            row.append(senderBtn,': ');
          }
          row.append(element('span',m.body,'m84-chat-body'));
        }
        frag.append(row);
      }
    }
    log.replaceChildren(frag);
    if(nearBottom)log.scrollTop=log.scrollHeight;
  };

  const tabWidthById={all:66,room:64,team:64,guild:64,whisper:84};
  let tabX=30;
  visibleTabs.forEach((def,i)=>{
    const tw=tabWidthById[def.id]||68;
    const tab=button(ui,i===0?'chat_channel_select':'chat_channel_item',def.label,()=>{
      viewTab=def.id;
      sendChannel=def.id==='all'?(isRoom?'room':'world'):def.send;
      syncTabs();syncChannelUI();render(true);closePop();
    },tabX,1,{testId:`m84-chat-tab-${def.id}`,className:'m84-chat-tab'+(i===0?' is-active':'')});
    tab.style.width=`${tw}px`;
    tab.append(label(def.label,0,1,tw,24,'m84-chat-tab-label'));
    tab.setAttribute('aria-selected',String(i===0));
    tabNodes.push({btn:tab,def});
    root.append(tab);
    tabX+=tw+4;
  });

  const sideActions={
    chat_clear:()=>{
      const all=lastSnap.messages||[];
      clearedUpToId=all.length?Math.max(clearedUpToId,all[all.length-1].id):clearedUpToId;
      notices.length=0;
      render(true);
    },
    chat_up:()=>{log.scrollTop=Math.max(0,log.scrollTop-48);},
    chat_down:()=>{log.scrollTop+=48;},
    chat_downend:()=>{log.scrollTop=log.scrollHeight;},
  };
  for(const [key,y,text] of [['chat_clear',53,'Xóa chat'],['chat_up',77,'Cuộn lên'],['chat_down',101,'Cuộn xuống'],['chat_downend',125,'Cuối chat']]){
    root.append(button(ui,key,text,sideActions[key],10,y,{className:`m84-chat-tool m84-chat-tool-${key}`}));
  }
  const sb=at(scrollbar(ui,120,{onUp:sideActions.chat_up,onDown:sideActions.chat_down}),428,28);
  sb.classList.add('m84-chat-sb');
  root.append(log,sb);

  for(const def of visibleTabs){
    const opt=element('button',def.btn,'m84-chat-pop-item');
    opt.type='button';
    opt.onclick=()=>{
      sendChannel=def.send;
      if(def.id!=='all')viewTab=def.id;
      syncTabs();syncChannelUI();render(true);closePop();field.focus();
    };
    chPop.append(opt);
  }
  chBtn.onclick=ev=>{ev.stopPropagation();chPop.hidden=!chPop.hidden;};
  root.addEventListener('click',ev=>{
    if(!chPop.hidden&&!chPop.contains(ev.target)&&ev.target!==chBtn)chPop.hidden=true;
    if(!quickPop.hidden&&!quickPop.contains(ev.target)&&ev.target!==quickBtn)quickPop.hidden=true;
  });

  const ROOM_QUICK_PHRASES=[
    'Xin chào mọi người! 👋',
    'Sẵn sàng vào trận nào! 🔥',
    'Đợi mình chút nhé! ⏳',
    'Ai vào Đấu Trường PK nào! ⚔️',
    'Đánh hay quá, GGWP! 🏆',
    'Cảm ơn nhiều nhé! ❤️',
  ];
  let sending=false;
  const sendText=async raw=>{
    if(sending)return;
    const text=String(raw||'').trim();
    if(!text)return;
    if(sendChannel==='whisper'&&!whisperTarget&&!/^\/(?:w|m|whisper|pm)\s+/i.test(text)){
      appendNotice('Gõ /w <tên> <nội dung> hoặc nhấn vào tên người chơi để nhắn riêng.');
      return;
    }
    field.value='';
    closePop();
    sending=true;
    try{
      let res;
      const currentRoomId=Number(ui.state?.play?.room?.roomId||0);
      if(window.fvnChatBus?.send){
        res=await window.fvnChatBus.send({channel:sendChannel,text,target:whisperTarget?.username||whisperTarget?.name||'',roomId:currentRoomId});
      }else{
        const r=await fetch('/api/chat/send',{method:'POST',headers:{'Content-Type':'application/json'},
          body:JSON.stringify({channel:sendChannel,target:whisperTarget?.username||whisperTarget?.name||'',roomId:currentRoomId,text})});
        const d=await r.json().catch(()=>({}));
        res=r.ok&&d.success?{ok:true,message:d.message}:{ok:false,error:d.message||'Không thể gửi tin nhắn.'};
        if(res.ok&&res.message){
          lastSnap={...lastSnap,messages:[...(lastSnap.messages||[]),res.message]};
          render(true);
        }
      }
      if(!res?.ok){
        appendNotice(res?.error||'Không thể gửi tin nhắn.');
      }else{
        if(isRoom&&res.message){
          const mid=Number(res.message.id||0);
          if(mid>lastBubbleId)lastBubbleId=mid;
          showRoomTankBubble(ui,res.message);
        }
        if(res.message?.channel==='whisper'&&res.message?.targetUser){
          whisperTarget={username:res.message.targetUser,name:res.message.targetName||res.message.targetUser};
          sendChannel='whisper';
          syncChannelUI();
        }
      }
    }catch{
      appendNotice('Mất kết nối máy chủ chat.');
    }finally{
      sending=false;
    }
  };
  input.onsubmit=ev=>{ev.preventDefault();sendText(field.value);};
  quickPop.append(element('div','⚡ Câu chat nhanh','m84-chat-pop-head'));
  for(const phrase of ROOM_QUICK_PHRASES){
    const qb=element('button',phrase,'m84-chat-pop-item');
    qb.type='button';
    qb.onclick=ev=>{ev.stopPropagation();sendText(phrase);};
    quickPop.append(qb);
  }
  quickBtn.onclick=ev=>{
    ev.stopPropagation();
    chPop.hidden=true;
    quickPop.hidden=!quickPop.hidden;
  };

  input.append(chBtn,field,quickBtn);
  root.append(chPop,quickPop,input);
  syncChannelUI();

  let unsub=null;
  let lastBubbleId=Number(window.fvnChatBus?.getState?.()?.lastId||0);
  const emitRoomBubbles=snap=>{
    if(!isRoom)return;
    const msgs=snap?.messages||[];
    for(const m of msgs){
      const id=Number(m.id||0);
      if(id<=lastBubbleId)continue;
      lastBubbleId=id;
      if(m.channel==='system'||!m.body)continue;
      showRoomTankBubble(ui,m);
    }
  };
  const attachBus=()=>{
    if(!root.isConnected)return false;
    if(unsub)return true;
    if(!window.fvnChatBus?.subscribe)return false;
    let firstSnap=true;
    unsub=window.fvnChatBus.subscribe(snap=>{
      if(!root.isConnected){unsub?.();unsub=null;return;}
      lastSnap=snap||{self:null,messages:[]};
      render(firstSnap);
      if(firstSnap){
        const msgs=lastSnap.messages||[];
        if(msgs.length)lastBubbleId=Math.max(lastBubbleId,Number(msgs[msgs.length-1].id||0));
        firstSnap=false;
      }else{
        emitRoomBubbles(lastSnap);
      }
    });
    window.fvnChatBus.ensureStream?.();
    return true;
  };
  render(true);
  queueMicrotask(()=>{
    if(!root.isConnected)return;
    if(!attachBus()){
      const onReady=()=>{if(!root.isConnected){window.removeEventListener('fvn-chat-bus-ready',onReady);return;}if(attachBus())window.removeEventListener('fvn-chat-bus-ready',onReady);};
      window.addEventListener('fvn-chat-bus-ready',onReady);
      fetchHistoryFallback();
    }
  });
  return root;
}
export {createChat as createNativeFlowChat};

function showRoomTankBubble(ui,msg){
  if(!ui?.nativeRoomCards?.size||!msg?.body)return;
  const sName=String(msg.senderName||'').trim().toLowerCase();
  const sUser=String(msg.senderUser||'').trim().toLowerCase();
  const selfUser=String(ui.state?.username||'').trim().toLowerCase();
  const isSelfMsg=!!(selfUser&&sUser&&sUser===selfUser);
  let targetCard=null;
  for(const card of ui.nativeRoomCards.values()){
    const p=card?.person;
    if(!p)continue;
    if(isSelfMsg&&card.own){targetCard=card;break;}
    const pName=String(p.name||'').trim().toLowerCase();
    if(pName&&(pName===sName||pName===sUser)){targetCard=card;break;}
  }
  if(!targetCard?.root?.isConnected)return;
  const old=targetCard.root.querySelector('.m84-tank-bubble');
  if(old){clearTimeout(old._fadeTimer);clearTimeout(old._killTimer);old.remove();}
  const text=String(msg.body||'').trim();
  if(!text)return;
  const bubble=element('div',text.length>72?text.slice(0,71)+'…':text,'m84-tank-bubble');
  bubble.dataset.testid='m84-tank-chat-bubble';
  targetCard.root.append(bubble);
  bubble._fadeTimer=setTimeout(()=>bubble.classList.add('is-fading'),4800);
  bubble._killTimer=setTimeout(()=>bubble.remove(),5250);
}
/** HallPlayerRender reads PLAYER_BRIEF for the room rank. Account cosmetics
 * remain sourced from accepted character updates so wearing an item is visible
 * immediately. In particular, an explicit unranked (0) brief is not bronze.
 */
export function nativeSidebarPlayer(state,catalog){
  const accountId=state?.accountId;
  const meta=state?.meta?.character?.accountId===accountId?state.meta.character:null;
  const brief=state?.flow?.roster?.find(person=>person.accountId===accountId);
  if(!meta&&!brief)return null;
  const character={...brief,...meta,accountId};
  const sectionId=Number(brief?.eloSection??meta?.eloSection);
  const rank=Number.isInteger(sectionId)&&sectionId>0?catalog?.sections?.[String(sectionId)]:null;
  return {...character,eloSection:sectionId,rank:rank?.name?rank:null};
}
function createSidebar(ui){
  const root=at(element('section',null,'m84-native-sidebar'),813,45,194,521);root.setAttribute('aria-label','Danh sách người chơi');
  root.append(art(ui,'roomplayerlist_bk'));
  for(let i=0;i<7;i++)root.append(art(ui,'roomplayerlist_item',9,40+66*i));
  let activeTab='hall';
  const tabDefs=[
    {key:'team',word:'Guild',x:15,title:'Thành viên Bang hội của bạn'},
    {key:'friend',word:'Bạn',x:71,title:'Danh sách bạn bè của bạn'},
    {key:'hall',word:'Online',x:127,title:'Người chơi online trong server'},
  ];
  const tabButtons=new Map();
  let guildData=null,friendData=null,loadingTab='';
  let previous='';
  const list=at(element('div',null,'m84-sidebar-players'),5,37,163,464);
  const online=createRoomsOnlineList(ui,list);

  const syncTabButtons=()=>{
    for(const def of tabDefs){
      const b=tabButtons.get(def.key);
      if(!b)continue;
      const sel=def.key===activeTab;
      const bg=get(ui,sel?'roomplayerlist_label_selected':'roomplayerlist_label_bk');
      if(bg&&b.firstChild)b.firstChild.src=bg.url;
      b.setAttribute('aria-selected',String(sel));
      b.setAttribute('aria-disabled','false');
      b.classList.toggle('is-active',sel);
    }
  };

  const fetchSocialTab=async tab=>{
    if(loadingTab===tab)return;
    loadingTab=tab;
    try{
      const url=tab==='team'?'/api/player/guild-members':'/api/player/friends';
      const res=await fetch(url,{cache:'no-store'});
      const data=await res.json().catch(()=>({}));
      if(res.ok&&data.success){
        if(tab==='team')guildData=data;
        else friendData=data;
      }
    }catch{}finally{
      if(loadingTab===tab)loadingTab='';
      previous='';
      renderSidebar();
    }
  };

  for(const def of tabDefs){
    const b=button(ui,def.key==='hall'?'roomplayerlist_label_selected':'roomplayerlist_label_bk',def.word,()=>{
      if(activeTab===def.key){
        if(def.key!=='hall')fetchSocialTab(def.key);
        return;
      }
      activeTab=def.key;
      previous='';
      if(def.key==='hall')online.invalidate?.();
      syncTabButtons();
      if(def.key!=='hall')fetchSocialTab(def.key);
      renderSidebar();
    },def.x,6,{width:53,height:25,icon:def.key==='hall'?null:'roomplayerlist_label_'+def.key+'_t',testId:`m84-sidebar-tab-${def.key}`});
    if(def.key==='hall')b.append(label('Online',0,1,53,23,'m84-flow-centered'));
    b.title=def.title;
    b.setAttribute('aria-selected',String(def.key==='hall'));
    tabButtons.set(def.key,b);
    root.append(b);
  }
  root.append(list,at(listScrollbar(ui,list,464),169,37));

  const renderSocialList=tab=>{
    const state=ui.state,mp=state.multiplayer,room=sharedWaitingRoom(state);
    const owner=room?.owner_id===state.accountId;
    const isRankedTeam=!!room?.ranked;
    const onlineById=new Map((mp?.online||[]).map(p=>[Number(p.account_id),p]));
    const source=tab==='team'?(guildData?.members||[]):(friendData?.friends||[]);
    const key=JSON.stringify([tab,loadingTab===tab,guildData?.inGuild,source.map(p=>[p.profileId,p.name,p.level,p.online]),
      mp?.online?.map(p=>[p.account_id,p.status,p.can_invite]),room?.room_id,room?.owner_id,room?.ranked,state.accountId]);
    if(key===previous)return;
    previous=key;
    list.classList.add('m81337-online-list');
    const show=text=>{online.rows.clear();list.replaceChildren(element('p',text,'m81337-online-empty'));};
    if(tab==='team'&&guildData===null||tab==='friend'&&friendData===null){
      show('Đang tải danh sách…');
      return;
    }
    if(tab==='team'&&!guildData?.inGuild){
      show('Bạn chưa gia nhập Bang hội. Hãy vào mục Bang hội ở sảnh để tạo hoặc gia nhập!');
      return;
    }
    if(!source.length){
      show(tab==='team'?'Bang hội chưa có thành viên nào khác.':'Chưa có bạn bè. Bấm vào tên người chơi ở kênh chat để Kết bạn!');
      return;
    }
    const items=source.map(person=>{
      const live=onlineById.get(Number(person.profileId));
      const seat=room?.seats?.find(r=>r.account_id===person.profileId&&r.kind==='human');
      const own=person.isSelf||Number(person.profileId)===Number(state.accountId);
      const isOnline=own||!!live||!!person.online;
      const rowKey=JSON.stringify([tab,person,live?.status,live?.can_invite,seat?.camp,own,owner,isRankedTeam,room?.room_id,!!mp?.queue?.active]);
      return {id:`${tab}:${person.profileId}`,key:rowKey,build:()=>{
      const row=element('article',null,'m84-sidebar-player m81337-online-player');
      row.dataset.accountId=String(person.profileId);
      row.style.width=`${SIDEBAR.width}px`;row.style.height=`${SIDEBAR.height}px`;
      const head=ui.assets.get(ui.assets.chrome?.avatars?.[String(person.avatarId||0)]);
      if(head)row.append(at(assetImage(head,person.name,'m84-sidebar-avatar m81337-online-avatar'),...SIDEBAR.head));
      const name=at(element('strong',person.name,'m84-flow-label m86-sidebar-name m81337-online-name'),...SIDEBAR.name);
      name.title=person.name;
      const statusText=seat?`Phe ${seat.camp} · Trong phòng`:live?({lobby:'Ở sảnh',waiting:'Trong phòng',room:'Trong phòng',selecting:'Chọn tank',battle:'Đang đấu',rank_queue:'Ở sảnh',rank_reserved:'Ở sảnh'}[live.status]||'Online'):(isOnline?'Trực tuyến':'Ngoại tuyến');
      const status=at(element('span',statusText,'m84-flow-label m81337-online-status'),...SIDEBAR.detail);
      if(!isOnline)status.style.opacity='0.62';
      row.append(levelBadge(ui,person.level||1,...SIDEBAR.level),name,status);
      const openMenu=(ev)=>{
        if(typeof window.bbOpenPlayerMenu==='function'){
          window.bbOpenPlayerMenu({
            anchor:ev?.currentTarget||row,
            accountId:person.profileId,
            username:person.username||'',
            name:person.name,
            level:person.level||1,
            own,
            isFriend:tab==='friends',
            inBattle:live?.status==='battle',
            ui,
          });
        }else if(own){ui.navigate('profile');}
        else{ui.openPlayerProfile(person.username||person.name);}
      };
      if(own){
        row.append(ui.imageButton('flow.button_watch_t','Xem người chơi',openMenu,...SIDEBAR.watch,{className:'m81337-online-profile'}));
      }else if(owner&&!seat&&live?.can_invite===true){
        const actions=at(element('div',null,'m81337-online-actions'),SIDEBAR.watch[0]-10,SIDEBAR.watch[1],128,18);
        const watch=ui.imageButton('flow.button_watch_t','Xem '+person.name,openMenu,0,0,{width:34,height:18,className:'m81337-online-profile'});
        actions.append(watch);
        const camps=isRankedTeam?[1]:[1,2];
        for(const camp of camps){
          const caption=isRankedTeam?'Mời đội':`Phe ${camp}`;
          const invite=ui.imageButton('flow.button_2_s_blue',`${caption} ${person.name}`,
            roomAction(ui,room.room_id,async()=>{
              const res=await ui.client.inviteRoomPlayer(person.profileId,camp);
              if(res&&res.ok!==false)window.bbShowToast?.(`Đã gửi lời mời tới ${person.name}.`,'ok');
              return res;
            }),36+(camp-1)*46,0,
            {width:isRankedTeam?68:44,height:18,className:'m81337-online-invite'});
          invite.append(element('span',caption,'m81337-online-invite-caption'));
          actions.append(invite);
        }
        row.append(actions);
      }else{
        row.append(ui.imageButton('flow.button_watch_t','Xem '+person.name,openMenu,...SIDEBAR.watch,{className:'m81337-online-profile'}));
      }
      return row;
      }};
    });
    online.rows.set(items);
  };

  const renderSidebar=()=>{
    if(activeTab!=='hall'){
      renderSocialList(activeTab);
      return;
    }
    if(online.update()){previous='';return;}
    online.rows.clear();
    const c=nativeSidebarPlayer(ui.state,ui.assets.flowPresentation);if(!c)return;
    const key=JSON.stringify([c.accountId,c.name,c.level,c.avatarId,c.decorateId,c.eloSection,c.rank?.name,c.rank?.type]);if(key===previous)return;previous=key;
    const row=at(element('article',null,'m84-sidebar-player'),0,0,SIDEBAR.width,SIDEBAR.height);row.dataset.accountId=String(ui.state.accountId);
    row.title=c.name||'';row.setAttribute('aria-label',[c.name,c.rank?.name].filter(Boolean).join(' · '));
    const bg=ornament(ui,c.decorateId,'hall');if(bg)row.append(bg);
    const head=ui.assets.get(ui.assets.chrome?.avatars?.[String(c.avatarId)]);
    if(head)row.append(at(assetImage(head,c.name,'m84-sidebar-avatar'),...SIDEBAR.head));
    row.append(levelBadge(ui,c.level,...SIDEBAR.level),label(c.name||'',...SIDEBAR.name,'m86-sidebar-name'));
    if(c.rank){
      const icon=ui.assets.get(ui.assets.flowPresentation?.sectionIcons?.[String(c.rank.type)]);
      if(icon){
        const image=at(ui.assets.menuArt(icon,c.rank.name,'m86-sidebar-rank-icon',{nativePriority:20}),...SIDEBAR.rankIcon);
        image.dataset.sectionType=String(c.rank.type);row.append(image);
      }
      const name=label(c.rank.name,...SIDEBAR.rankName,'m86-sidebar-rank');name.dataset.sectionId=String(c.eloSection);row.append(name);
    }
    row.append(button(ui,'button_watch_t','Xem hồ sơ',()=>ui.navigate('profile'),...SIDEBAR.watch,{testId:'m84-sidebar-profile'}));list.replaceChildren(row);
  };

  return {root,update:renderSidebar};
}
/** The maintained native server encodes its waiting room as state 0. */
export function hallRoomAppearance(room){
  const full=room.playerCount>=room.maxPlayers,waiting=room.state===0;
  return {waiting,joinable:waiting&&!full&&isPKMap(room.mapId)&&room.roomType!==4&&room.roomType!==9,
    background:waiting?'roomlisttitle_wait_bk':'roomlisttitle_pairing_bk',
    status:waiting?(full?'list_status_waitting_disable_t':'list_status_waitting_t'):
      room.state===2?'list_status_pairing_t':'list_status_running_t'};
}
export function buildNativeHall(ui){
  ui.hallPage=0;ui.hallSetupKey='';ui.lastKey='';
  ui.content.append(ui.art('room.background',1,0),art(ui,'pvpReadyRoom1000x600_shadow',18,47));
  const title=get(ui,'title_hall_t');ui.content.append(art(ui,'title_hall_t',(1018-title.width)/2,21));
  ui.content.append(ui.imageButton('public.close','Về sảnh',()=>ui.navigate('lobby'),979,15,{width:24,height:24,testId:'m84-hall-close'}));
  // Native room header; ranked opens S1721 directly without a room detour.
  const ranked=ui.hallKind==='ranked';ui.rankedView=null;ui.hallTabs=[];
  for(const [i,[key,text]] of [['sort_title_happygame_t','Sự kiện'],['sort_title_arena_selected_t','So tài PK'],
    ['icon_ladder_unselect_t','Xếp hạng'],['sort_title_teamcompetition_t','Giải Guild']].entries()){
    const selected=i===(ranked?2:1),enabled=i===1||i===2;
    const change=()=>{if(!enabled||ui.state.play.busy||selected)return;ui.hallKind=i===2?'ranked':'normal';ui.content.replaceChildren();buildNativeHall(ui);updateNativeHall(ui);};
    const icon=i===2&&selected?'icon_ladder_selected_t':key;
    const b=button(ui,selected?'sort_selected':'sort_bk',text,enabled?change:null,22+[0,113,226,339][i],51,{icon,testId:i===2?'hall-ranked-tab':i===1?'hall-normal-tab':undefined});
    b.setAttribute('aria-selected',String(selected));b.setAttribute('aria-disabled',String(!enabled));
    if(!enabled)b.title=text+' chưa mở trên máy chủ hiện tại';else ui.hallTabs.push(b);ui.content.append(b);
  }
  if(ranked){
    ui.rankedView=buildRankedPanel(ui,{button,art});ui.hallSidebar=createSidebar(ui);
    ui.content.append(createChat(ui,false),ui.hallSidebar.root);return;
  }
  ['team','name','model','map','num','status'].forEach((name,i)=>{
    const key='roomlist_caption_'+name+'_t',a=get(ui,key);ui.content.append(art(ui,key,[40,230,359,459,559,658][i],101-a.height/2));
  });
  const list=at(element('section',null,'m81-hall-list'),21,109,783,292);
  for(let i=0;i<8;i++)list.append(art(ui,'list_bk',0,i===7?251:36*i));
  ui.hallList=at(element('div',null,'m81-hall-rows'),5,5,778,288);list.append(ui.hallList);ui.content.append(list,art(ui,'pager_bk',527,394));
  ui.hallPrev=button(ui,'btn_s2_prev','Trang trước',()=>{ui.hallPage--;ui.lastKey='';ui.updateHall();},605,399,{testId:'m81-hall-prev'});
  ui.hallNext=button(ui,'btn_s2_next','Trang sau',()=>{ui.hallPage++;ui.lastKey='';ui.updateHall();},648,399,{testId:'m81-hall-next'});
  ui.hallRefresh=button(ui,'button_2_s_blue','Làm mới danh sách phòng',()=>ui.run(()=>ui.client.refreshHall()),714,398,{testId:'m81337-hall-refresh'});
  ui.hallRefresh.append(element('span','Làm mới','m81337-card-caption'));
  ui.hallPageLabel=at(element('span',null,'m84-hall-page sr-only'),535,402,65,20);ui.hallPageLabel.setAttribute('aria-live','polite');
  ui.content.append(ui.hallPrev,ui.hallNext,ui.hallRefresh,ui.hallPageLabel,art(ui,'quickplay_bk_4',534,429));
  ui.quickJoin=button(ui,'button_red_m','Gia nhập nhanh đội PK',()=>ui.run(()=>ui.client.quickJoinRoom()),546,442,{testId:'m82-quick-join'});
  ui.quickJoin.append(art(ui,'word_quickplay_onlyfont_t',69,12));ui.content.append(ui.quickJoin,art(ui,'ico_pvp',581,451));
  ui.createButton=button(ui,'btn_create_team_t','Tạo đội PK',()=>ui.showCreateRoom(),527,499,{testId:'m81-open-create-room'});
  ui.findButton=button(ui,'btn_find_team_t','Tìm đội',()=>showFindRoom(ui),650,499,{testId:'m84-find-room'});
  ui.hallSidebar=createSidebar(ui);ui.content.append(ui.createButton,ui.findButton,createChat(ui,false),ui.hallSidebar.root);
  ui.client?.requestHallSilent?.();
}
export function updateNativeHall(ui){
  const s=ui.state,p=s.play,busy=s.phase!=='ready'||!!p.busy,queued=!!s.multiplayer?.queue.active;
  for(const tab of ui.hallTabs||[])tab.disabled=busy;
  if(ui.hallKind==='ranked'){ui.rankedView?.tick();ui.hallSidebar?.update();return;}
  ui.createButton.disabled=busy||queued;ui.findButton.disabled=busy||queued;
  ui.hallRefresh.disabled=busy;
  ui.quickJoin.disabled=busy||queued||!isPKMode(p.setup?.mode);if(ui.createConfirm)ui.createConfirm.disabled=busy||queued;ui.hallSidebar?.update();
  const visibleRooms=p.rooms.filter(r=>isPKMap(r.mapId)&&r.roomType!==4&&r.roomType!==9&&r.playerCount>0);
  const pages=Math.max(1,Math.ceil(visibleRooms.length/8));ui.hallPage=Math.max(0,Math.min(ui.hallPage,pages-1));
  const key=JSON.stringify([visibleRooms,p.hallReceived,p.busy,queued,ui.hallPage]);if(key===ui.lastKey)return;ui.lastKey=key;
  ui.hallPrev.disabled=busy||ui.hallPage===0;ui.hallNext.disabled=busy||ui.hallPage+1>=pages;setText(ui.hallPageLabel,`Trang ${ui.hallPage+1}/${pages}`);
  ui.hallList.replaceChildren(...visibleRooms.slice(ui.hallPage*8,ui.hallPage*8+8).map(room=>{
    const view=hallRoomAppearance(room),row=element('article',null,'m84-hall-row');row.dataset.roomId=String(room.roomId);row.append(art(ui,view.background));
    for(const [text,x,w] of [[room.roomId,3,110],[room.name||'',144,171],[room.roomType===1?'Tự do':room.roomType===2?'So tài':room.roomType===9?'X.Hạng':'',323,60],
      [mapName(room.mapId),391,120],[`${room.playerCount}/${room.maxPlayers}`,523,60]]){
      const node=label(text,x,3,w,22,'m84-hall-cell');node.title=String(text);row.append(node);
    }
    const status=get(ui,view.status);row.append(art(ui,view.status,385.5+259-status.width/2,2));
    const joinTitle=view.joinable?`Gia nhập đội ${room.roomId}`:(!view.waiting?(room.state===2?'Phòng đang chọn tank':'Phòng đang trong trận'):'Phòng đã đầy');
    const join=button(ui,'roomlist_btn_join_t',joinTitle,()=>ui.run(async()=>{
      try{await ui.client.joinRoomCode(String(room.roomId));}
      catch(err){ui.client.requestHallSilent?.();throw err;}
    }),719,2,{testId:'m8-join-'+room.roomId});
    join.disabled=busy||queued||!view.joinable;row.append(join);return row;
  }));
}
export function showFindRoom(ui){
  if(ui.findShade||ui.state.play.busy||ui.state.multiplayer?.queue.active)return;
  const generation=ui.client.generation,accountId=ui.state.accountId,token=ui.screenToken;
  const shade=at(element('div',null,'m81-create-shade'),0,0,1018,618);ui.findShade=shade;
  for(const child of ui.content.children)child.inert=true;
  const close=()=>{if(ui.state.play.busy)return;shade.remove();ui.findShade=null;for(const child of ui.content.children)child.inert=false;ui.findButton.focus();};
  const panel=createNativePanel({assets:{...ui.assets.ui.assets,...ui.assets.panels.assets},kind:'box1',state:'CONFIRM',width:358,height:258,
    close:{asset:'public.close',x:319,y:15,label:'Đóng'},onClose:close});
  shade.setAttribute('role','dialog');shade.setAttribute('aria-modal','true');shade.setAttribute('aria-label','Tìm đội');shade.append(at(panel.root,330,180,358,258));
  const input=at(textInput('',{maxLength:6,placeholder:'Mã phòng 6 chữ số'}),74,82,210,35);input.inputMode='numeric';input.setAttribute('aria-label','Mã phòng');input.dataset.testid='m84-find-room-id';
  panel.content.append(label('Nhập mã phòng',74,55,210,23,'m84-flow-centered'),input);
  const status=label('Nhập mã phòng để vào chỗ trống. Mỗi phe tối đa 5 người.',34,125,290,60,'m84-find-status');status.setAttribute('role','status');panel.content.append(status);
  const confirm=button(ui,'button_window_green','Tìm và gia nhập',()=>ui.run(async()=>{
    const code=input.value.trim();if(!/^[0-9]{6}$/.test(code)){setText(status,'Nhập mã phòng gồm 6 chữ số.');return;}
    confirm.disabled=true;
    try{
      if(ui.findShade!==shade||ui.screenToken!==token||ui.client.generation!==generation||ui.state.accountId!==accountId||ui.state.play.phase!=='lobby')return;
      await ui.client.joinRoomCode(code);
    }catch(error){if(ui.findShade===shade)setText(status,error.message);throw error;
    }finally{if(ui.findShade===shade)confirm.disabled=false;}
  }),119,206,{icon:'title_confirm_green_t',testId:'m84-find-room-confirm'});
  panel.content.append(confirm);shade.addEventListener('keydown',event=>{if(event.key==='Escape'){event.stopPropagation();close();}else if(event.key==='Enter'&&!confirm.disabled){event.preventDefault();confirm.click();}});
  ui.content.append(shade);input.focus();
}
function createRoomCard(ui,person,slot,camp,selfCamp,seat=null){
  const managed=sharedWaitingRoom(ui.state),host=managed?.owner_id===ui.state.accountId,mutations=[];
  const root=at(element('article',null,'m84-room-card'),NATIVE_ROOM_LAYOUT.columns[slot],NATIVE_ROOM_LAYOUT.rows[camp-1],158,159);
  root.dataset.camp=String(camp);root.dataset.slot=String(slot);root.dataset.accountId=person?String(person.accountId):'';
  if(seat){root.dataset.serverSlot=String(seat.slot);root.dataset.kind=seat.kind;}
  root.append(art(ui,camp===selfCamp?'pvp5v5_playerbox_blueteam':'pvp5v5_playerbox_redteam'),art(ui,'pvp5v5_playerbox'));
  if(!person){
    const a=get(ui,'avatar_card_waitplayer_t');root.append(art(ui,'avatar_card_waitplayer_t',(158-a.width)/2,(159-a.height)/2));root.setAttribute('aria-label',`Phe ${camp} · Vị trí trống`);
    const botCount=managed?managed.seats.filter(r=>r.kind==='bot').length:0;
    if(managed&&host&&!managed.ranked_team&&botCount<1){
      const addBot=at(element('button','+ Thêm Bot','m84-add-bot-btn'),24,116,110,28);
      addBot.type='button';
      addBot.dataset.testid=`room-add-bot-${camp}-${slot}`;
      addBot.title=`Thêm Bot AI vào Phe ${camp} (tối đa 1 Bot)`;
      addBot.onclick=roomAction(ui,managed.room_id,()=>ui.client.addRoomBot(camp));
      root.append(addBot);mutations.push(addBot);
    }
    return {root,mutations};
  }
  const own=person.accountId===ui.state.accountId,master=person.accountId===(managed?.owner_id||ui.state.flow.creatorAccountId);
  if(own)root.append(art(ui,'pvp5v5_playerbox_myself'));
  // The ten-slot room uses 158x159 native cards. The /small/300 art is
  // 255x288 (larger than this compact layout), so it must not replace this compact frame.
  // Retain the equipped ornament in the sidebar, profile and loading card.
  // CHAR_BRIEF.level is the character level. AvatarView takes tankLevel.
  const tank={...person,level:person.tankLevel||1};
  const portrait=ui.assets.portraitForTank(tank,{size:100});root.append(at(portrait,29,51,100,100));
  const namePresentation=roomNamePresentation(person,ui.assets,{compact:true});
  root.append(art(ui,'avatar_card_name',13,39),
    styleRoomPlayerName(label((person.guildName?`[${Array.from(String(person.guildName).trim()).slice(0,4).join('')}] `:'')+(person.name||''),
      ...namePresentation.name,'m84-room-player-name'),namePresentation),levelBadge(ui,person.level,5,65));
  if(namePresentation.vipAsset)root.append(at(assetImage(namePresentation.vipAsset,
    `${namePresentation.vipLevel>=100?'Super VIP':'VIP'} ${namePresentation.vipLevel%100}`,
    'm8-art m81331-room-vip'),...namePresentation.vip));
  const canInspectHuman=own||(seat?seat.kind==='human':person.accountId>0&&person.accountId<1900000000);
  const info=button(ui,'avatar_card_button_s','Hồ sơ '+person.name,
    own?()=>ui.navigate('profile'):canInspectHuman?()=>ui.openPlayerProfile(person.accountId):null,
    120,12,{icon:'avatar_card_ico_info_s',testId:'m84-room-info-'+person.accountId});
  if(!own&&managed){
    if(canInspectHuman){
      info.hidden=false;
      info.title='Xem thông tin '+person.name;
      if(host)info.style.left='89px';
    }else{
      info.hidden=true;
    }
    if(host){
      const remove=button(ui,'avatar_card_button_s',seat.kind==='bot'?'Xóa bot':'Mời '+person.name+' rời phòng',
        roomAction(ui,managed.room_id,()=>ui.client.removeRoomSeat(seat.slot,seat.account_id)),120,12,{icon:'avatar_card_ico_quit_s',testId:`room-remove-${seat.slot}`});
      root.append(remove);mutations.push(remove);
      if(seat.kind==='human'&&!managed.ranked_team){
        const move=button(ui,'button_2_s_blue','Chuyển '+person.name+' sang phe '+(3-camp),
          roomAction(ui,managed.room_id,()=>ui.client.moveRoomPlayer(person.accountId,3-camp)),18,12,{width:64,height:24,testId:`room-move-${seat.account_id}`});
        move.append(element('span','Đổi phe','m81337-card-caption'));root.append(move);mutations.push(move);
      }
    }
  }else if(!own){
    info.style.left='89px';
    if(!canInspectHuman){info.setAttribute('aria-disabled','true');info.title='Chưa có hồ sơ của nhân vật này';}
    else{info.title='Xem thông tin '+person.name;}
    for(const [key,x,name] of [['avatar_card_ico_addfriend_s',58,'Kết bạn'],['avatar_card_ico_quit_s',120,'Mời rời phòng']]){
      const b=button(ui,'avatar_card_button_s',name,null,x,12,{icon:key});b.setAttribute('aria-disabled','true');b.title=name+' chưa được hỗ trợ';root.append(b);
    }
  }
  root.append(info);
  const ready=art(ui,'ready_s_t',19,114),owner=art(ui,'roommaster_t',19,119);root.append(ready,owner);
  if(!managed){
    const hand=button(ui,'button_interact','Tương tác',null,121,97);hand.setAttribute('aria-disabled','true');hand.title='Chưa có dữ liệu tương tác';root.append(hand);
    if(ui.state.flow.creatorAccountId===ui.state.accountId&&!own){const host=button(ui,'button_host','Chuyển chủ phòng',null,121,67);host.setAttribute('aria-disabled','true');root.append(host);}
  }
  const ping=label('',95,137,58,18,'m84-room-ping');root.append(ping);
  if(person.accountId>0&&person.accountId<1900000000)attachMasteryBadge(root,person.accountId,person.tankId,{compact:true});
  return {root,person,portrait,ready,owner,ping,own,master,mutations};
}
export function showMapPicker(ui){
  const managed=sharedWaitingRoom(ui.state);
  if(ui.mapPickerShade||ui.state.play.busy||!managed||managed.owner_id!==ui.state.accountId)return;
  const generation=ui.client.generation,accountId=ui.state.accountId,token=ui.screenToken,roomId=managed.room_id;
  const shade=at(element('div',null,'m81-create-shade m84-map-picker-shade'),0,0,1018,618);
  ui.mapPickerShade=shade;
  for(const child of ui.content.children)child.inert=true;
  const close=()=>{
    if(ui.state.play.busy)return;
    shade.remove();
    ui.mapPickerShade=null;
    for(const child of ui.content.children)child.inert=false;
    ui.mapPickerBtn?.focus();
  };
  const panel=createNativePanel({assets:{...ui.assets.ui.assets,...ui.assets.panels.assets},kind:'box1',state:'CONFIRM',width:732,height:508,
    close:{asset:'public.close',x:688,y:15,label:'Đóng'},onClose:close});
  shade.setAttribute('role','dialog');shade.setAttribute('aria-modal','true');shade.setAttribute('aria-label','Chọn bản đồ');
  shade.dataset.testid='m84-map-picker-modal';
  shade.append(at(panel.root,143,55,732,508));

  const title=at(element('h2','CHỌN BẢN ĐỒ','m84-map-picker-title'),24,18,640,28);
  const filters=at(element('div',null,'m84-map-picker-filters'),24,52,684,32);
  const grid=at(element('div',null,'m84-map-picker-grid'),24,92,684,394);
  let activeGroup='Tất cả';
  const currentMapId=Number(managed.map_id??ui.state.flow.mapId);

  const renderCards=()=>{
    const list=activeGroup==='Tất cả'?ROOM_PICKER_MAPS:ROOM_PICKER_MAPS.filter(m=>m.group===activeGroup);
    grid.replaceChildren(...list.map(m=>{
      const isCurrent=Number(m.mapId)===currentMapId;
      const card=element('button',null,`m84-map-card${isCurrent?' is-current':''}`);
      card.type='button';
      card.dataset.mode=m.mode;
      card.dataset.mapId=String(m.mapId);
      card.dataset.testid=`m84-map-option-${m.mode}`;
      const preview=ui.assets.m3.maps[String(m.mapId)]?.preview;
      const thumbWrap=element('div',null,'m84-map-card-thumb');
      if(preview?.url){
        thumbWrap.append(Object.assign(document.createElement('img'),{src:preview.url,alt:m.name,draggable:false}));
      }
      thumbWrap.append(element('span',m.group,'m84-map-card-badge'));
      if(isCurrent)thumbWrap.append(element('span','Đang chọn','m84-map-card-now'));
      const caption=element('span',m.name,'m84-map-card-name');
      card.append(thumbWrap,caption);
      card.onclick=()=>ui.run(async()=>{
        if(ui.mapPickerShade!==shade||ui.screenToken!==token||ui.client.generation!==generation
          ||ui.state.accountId!==accountId||sharedWaitingRoom(ui.state)?.room_id!==roomId)return;
        if(Number(sharedWaitingRoom(ui.state)?.map_id)===Number(m.mapId)){close();return;}
        await ui.client.setRoomMap(m.mode);
        if(ui.mapPickerShade===shade){
          shade.remove();ui.mapPickerShade=null;
          for(const child of ui.content.children)child.inert=false;
        }
      });
      return card;
    }));
  };

  for(const grp of ROOM_PICKER_GROUPS){
    const b=element('button',grp,`m84-map-filter${grp===activeGroup?' is-active':''}`);
    b.type='button';
    b.onclick=()=>{
      activeGroup=grp;
      for(const node of filters.children)node.classList.toggle('is-active',node===b);
      renderCards();
    };
    filters.append(b);
  }
  renderCards();
  panel.content.append(title,filters,grid);
  shade.addEventListener('keydown',event=>{if(event.key==='Escape'){event.stopPropagation();close();}});
  ui.content.append(shade);
}
export function buildNativeRoom(ui){
  ui.roomKey='';ui.nativeRoomCards=new Map();ui.content.append(ui.art('room.background',0,0));
  ui.roomClose=ui.imageButton('public.close','Rời phòng',()=>ui.run(()=>ui.client.leaveRoom()),978,15,{width:24,height:24,testId:'m81-room-close'});ui.content.append(ui.roomClose);
  ui.roomTitle=label('',425,22,168,24,'m84-room-title');ui.roomId=label('',103,55,76,22);
  ui.content.append(ui.roomTitle,art(ui,'title_teamnumber_t',35,54),art(ui,'label40x20',92,53),ui.roomId);
  ui.roomCount=label('',650,55,141,22,'m81337-room-count');
  ui.content.append(ui.roomCount);
  ui.roomCards=at(element('section',null,'m84-room-roster'),0,0,808,399);ui.roomCards.setAttribute('aria-label','Đội hình hai phe');ui.content.append(ui.roomCards);
  ui.rankedTeamBanner=at(element('div',null,'m84-rank-team-banner'),20,248,784,142);
  ui.rankedTeamBanner.hidden=true;
  ui.rankedTeamBanner.dataset.testid='m84-ranked-team-banner';
  ui.content.append(ui.rankedTeamBanner);
  ui.roomMap=at(assetImage(ui.assets.m3.maps[String(ui.state?.flow?.mapId)]?.preview,mapName(ui.state?.flow?.mapId)),509,433,168,100);
  ui.roomStartBg=art(ui,'startgame_background_t',498,424);
  ui.rankedStartDock=at(element('div',null,'m84-rank-start-dock'),498,424,296,122);
  ui.rankedStartDock.hidden=true;
  ui.rankedStartDock.innerHTML='<div class="m84-rsd-badge">🏆 XẾP HẠNG 5v5</div><div class="m84-rsd-note">Bản đồ ngẫu nhiên<br>khi vào trận</div>';
  ui.mapPickerBtn=at(element('button',null,'m84-map-picker-hit'),505,424,176,112);
  ui.mapPickerBtn.type='button';
  ui.mapPickerBtn.setAttribute('aria-label','Chọn bản đồ');
  ui.mapPickerBtn.dataset.testid='m84-room-pick-map';
  ui.mapPickerBtn.onclick=()=>showMapPicker(ui);
  ui.content.append(ui.roomMap,ui.roomStartBg,ui.rankedStartDock,ui.mapPickerBtn);
  ui.readyButton=button(ui,'ready_button_t','Sẵn sàng',()=>ui.run(()=>{const self=ui.state.flow.roster.find(c=>c.accountId===ui.state.accountId);return ui.client.setReady(!self?.ready);}),688,440,{testId:'m8-ready'});
  ui.startButton=button(ui,'startgame_button_t','Vào game',()=>ui.run(()=>{
    const cur=sharedWaitingRoom(ui.state);
    if(cur?.ranked_team)return ui.client.startRanked();
    return ui.client.startMatch();
  }),688,440,{testId:'m8-start'});
  ui.teamCancelSearch=at(element('button','Hủy tìm trận','m84-team-cancel-search'),688,446,100,72);
  ui.teamCancelSearch.type='button';
  ui.teamCancelSearch.hidden=true;
  ui.teamCancelSearch.dataset.testid='m8-team-cancel-search';
  ui.teamCancelSearch.onclick=()=>ui.run(()=>ui.client.cancelRanked());
  ui.ownerCancel=button(ui,'button_2_s_blue','Hủy sẵn sàng',()=>ui.run(()=>ui.client.setReady(false)),687,528,{testId:'m81-owner-cancel-ready'});
  ui.ownerCancel.append(label('Hủy sẵn sàng',0,2,86,22,'m84-cancel-label'));
  ui.changeCamp=button(ui,'button_2_blue','Đổi phe',()=>ui.run(()=>ui.client.changeRoomCamp()),595,404,{icon:'b2_changeteam_t',testId:'m82-change-camp'});
  ui.addBotQuick=at(element('button','+ Thêm Bot','m84-add-bot-quick'),488,404,102,28);
  ui.addBotQuick.type='button';
  ui.addBotQuick.dataset.testid='m84-room-add-bot';
  ui.addBotQuick.hidden=true;
  ui.addBotQuick.onclick=()=>{
    const cur=sharedWaitingRoom(ui.state);
    if(!cur||cur.ranked_team)return;
    const c1=cur.seats.filter(r=>r.camp===1&&r.kind!=='empty').length;
    const c2=cur.seats.filter(r=>r.camp===2&&r.kind!=='empty').length;
    const targetCamp=c2<=c1&&c2<5?2:c1<5?1:c2<5?2:0;
    if(!targetCamp)return;
    roomAction(ui,cur.room_id,()=>ui.client.addRoomBot(targetCamp))();
  };
  ui.roomSidebar=createSidebar(ui);ui.content.append(ui.readyButton,ui.startButton,ui.teamCancelSearch,ui.ownerCancel,ui.changeCamp,ui.addBotQuick,createChat(ui,true),ui.roomSidebar.root);
}
export function updateNativeRoom(ui){
  const s=ui.state,managed=sharedWaitingRoom(s),roster=managed?managed.seats.map(row=>roomPerson(s,row)).filter(Boolean):s.flow.roster;
  const rankedTeam=!!managed?.ranked_team;
  const mpq=s.multiplayer?.queue;
  const teamSearching=rankedTeam&&!!mpq?.active;
  const teamAcceptPending=teamSearching&&!!mpq?.accept?.reservation_id;
  const elapsedSince=s.multiplayer?.receivedMono?Math.max(0,performance.now()-s.multiplayer.receivedMono):0;
  const waitSec=Math.max(0,Math.ceil(((mpq?.wait_remaining_ms||0)-elapsedSince)/1000));
  const self=roster.find(c=>c.accountId===s.accountId),selfCamp=self?.camp||1;
  const busy=!!s.play.busy||s.phase!=='ready',owner=(managed?.owner_id||s.flow.creatorAccountId)===s.accountId;
  const mapId=managed?.map_id??s.flow.mapId;
  const roomCode=String(s.play.room?.roomId||s.flow.roomId||'');
  setText(ui.roomTitle,rankedTeam?'ĐỘI XẾP HẠNG (5 NGƯỜI)':mapName(mapId));setText(ui.roomId,roomCode);
  setText(ui.roomCount,managed?(rankedTeam?`${managed.human_count}/5 thành viên`:`${managed.human_count} người`):'');
  ui.roomSidebar?.update();
  ui.changeCamp.hidden=rankedTeam;
  ui.changeCamp.disabled=busy||rankedTeam||!isPKMap(mapId);
  const botCount=managed?managed.seats.filter(r=>r.kind==='bot').length:0;
  if(ui.addBotQuick){
    const hasOpenSlot=!!managed&&managed.seats.some(r=>r.kind==='empty');
    const canAddBot=hasOpenSlot&&botCount<1;
    ui.addBotQuick.hidden=!managed||!owner||rankedTeam||!canAddBot;
    ui.addBotQuick.disabled=busy||!canAddBot;
  }
  const preview=ui.assets.m3.maps[String(mapId)]?.preview;
  if(preview&&ui.roomMap.getAttribute('src')!==preview.url)ui.roomMap.src=preview.url;
  ui.roomMap.alt=rankedTeam?'Bản đồ Xếp Hạng ngẫu nhiên':mapName(mapId);
  ui.roomMap.hidden=rankedTeam;
  if(ui.roomStartBg)ui.roomStartBg.hidden=rankedTeam;
  if(ui.rankedStartDock){
    ui.rankedStartDock.hidden=!rankedTeam;
    ui.rankedStartDock.classList.toggle('is-searching',teamSearching);
    if(rankedTeam){
      ui.rankedStartDock.innerHTML=teamAcceptPending
        ?'<div class="m84-rsd-badge is-found">🔔 ĐÃ TÌM THẤY TRẬN!</div><div class="m84-rsd-note">Hãy bấm Chấp nhận<br>để vào chọn tank!</div>'
        :teamSearching
          ?`<div class="m84-rsd-badge is-searching">🔍 ĐANG TÌM TRẬN…</div><div class="m84-rsd-note">Ghép 5v5${waitSec>0?`<br>Còn ${waitSec}s (tự thêm bot)`:'<br>Đang chuẩn bị trận…'}</div>`
          :'<div class="m84-rsd-badge">🏆 XẾP HẠNG 5v5</div><div class="m84-rsd-note">Bản đồ ngẫu nhiên<br>khi vào trận</div>';
    }
  }
  if(ui.mapPickerBtn){
    const canPick=!!managed&&owner&&!busy&&!rankedTeam;
    ui.mapPickerBtn.hidden=rankedTeam;
    ui.mapPickerBtn.disabled=!canPick;
    ui.mapPickerBtn.title=rankedTeam?'':'Nhấn để chọn bản đồ khác';
  }
  if(ui.rankedTeamBanner){
    ui.rankedTeamBanner.hidden=!rankedTeam||teamAcceptPending;
    ui.rankedTeamBanner.classList.toggle('is-searching',teamSearching);
    if(rankedTeam){
      if(teamAcceptPending){
        ui.rankedTeamBanner.innerHTML=`
          <div class="m84-rtb-title">🔔 ĐÃ TÌM THẤY TRẬN XẾP HẠNG 5v5!</div>
          <div class="m84-rtb-desc">Tất cả thành viên hãy bấm <strong>CHẤP NHẬN!</strong> trên hộp thoại để cùng bước vào màn Chọn Tank!</div>
          <div class="m84-rtb-sub">Mã đội ${roomCode} · ${managed?.human_count||1}/5 thành viên</div>
        `;
      }else if(teamSearching){
        ui.rankedTeamBanner.innerHTML=`
          <div class="m84-rtb-title"><span class="m84-rtb-spinner" aria-hidden="true"></span> ĐANG TÌM TRẬN XẾP HẠNG 5v5…</div>
          <div class="m84-rtb-desc">Đang tìm người chơi cho đội <b>${roomCode}</b> (${managed?.human_count||1}/5 thành viên). ${waitSec>0?`Đếm ngược <strong>${waitSec}s</strong> — tự bổ sung bot nếu chưa đủ 10 người.`:'Đang khóa phòng đấu…'}</div>
          <div class="m84-rtb-sub">Hộp thoại Chấp nhận trận sẽ hiện lên ngay khi đủ người hoặc hết 30s!</div>
        `;
      }else{
        ui.rankedTeamBanner.innerHTML=`
          <div class="m84-rtb-title">🏆 ĐỘI XẾP HẠNG 5v5 · MÃ ĐỘI <span class="m84-rtb-code">${roomCode}</span></div>
          <div class="m84-rtb-desc">Mời tối đa <strong>4 đồng đội</strong> từ danh sách <b>Guild / Bạn / Online</b> bên phải hoặc gửi mã đội <b>${roomCode}</b> để bạn bè bấm <b>Tìm đội</b> gia nhập.</div>
          <div class="m84-rtb-sub">Khi đội trưởng bấm <b>VÀO GAME</b>, hệ thống sẽ bắt đầu tìm trận Xếp Hạng 5v5 và hiện bảng Chấp nhận trận!</div>
        `;
      }
    }
  }
  for(const camp of [1,2])for(let slot=0;slot<5;slot++){
    const seat=managed?.seats.find(row=>row.slot===(camp-1)*5+slot);
    const person=managed?roomPerson(s,seat):roster.filter(c=>c.camp===camp)[slot],key=camp+':'+slot;
    // Readiness, latency and busy changes must not detach a running timeline.
    const appearance=JSON.stringify([person?.accountId,person?.name,person?.level,person?.tankId,person?.tankLevel,
      person?.externalId,person?.haloId,person?.decorateId,person?.vipLevel,selfCamp,s.flow.creatorAccountId,
      managed?.room_id,managed?.owner_id,seat?.kind,rankedTeam,botCount<1]);
    let card=ui.nativeRoomCards.get(key);
    if(!card||card.appearance!==appearance){
      const next=createRoomCard(ui,person,slot,camp,selfCamp,seat);next.appearance=appearance;
      if(card)card.root.replaceWith(next.root);else ui.roomCards.append(next.root);
      ui.nativeRoomCards.set(key,next);card=next;
    }
    card.root.hidden=rankedTeam&&camp===2;
    if(person){card.ready.hidden=card.master||!person.ready;card.owner.hidden=!card.master;
      card.ping.hidden=!card.own||!Number.isFinite(s.latencyMs);setText(card.ping,card.ping.hidden?'':`${s.latencyMs}ms`);}
    for(const control of card.mutations||[])control.disabled=busy||teamSearching;
  }
  ui.roomCards.dataset.camp=String(selfCamp);
  const ready=get(ui,self?.ready?'cancelready_button_t':'ready_button_t');ui.readyButton.firstChild.src=ready.url;
  ui.readyButton.setAttribute('aria-label',self?.ready?'Hủy sẵn sàng':'Sẵn sàng');
  ui.readyButton.hidden=(owner&&!!self?.ready)||teamSearching;
  ui.startButton.hidden=!owner||!self?.ready||teamSearching;
  if(ui.teamCancelSearch){
    ui.teamCancelSearch.hidden=!teamSearching||teamAcceptPending;
    ui.teamCancelSearch.disabled=busy||teamAcceptPending;
  }
  ui.ownerCancel.hidden=!owner||!self?.ready||teamSearching;ui.ownerCancel.disabled=busy;
  ui.roomClose.disabled=busy;ui.readyButton.disabled=busy||teamSearching;ui.startButton.disabled=busy||!self?.ready||!owner||!!managed&&!roomCanStart(managed);
  ui.startButton.title=managed&&!roomCanStart(managed)
    ?(rankedTeam?'Chờ tất cả thành viên trong đội sẵn sàng.':'Mỗi phe cần ít nhất 1 người chơi và tất cả cần sẵn sàng.')
    :(rankedTeam?'Bắt đầu tìm trận Xếp Hạng 5v5':'Bắt đầu chọn tank');
}
