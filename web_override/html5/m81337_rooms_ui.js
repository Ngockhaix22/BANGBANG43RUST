import {element,actionButton,assetImage,selectInput,setText} from './m8_ui_helpers.js';
import {selectedPrimaryTank} from './m8_meta_state.js';
import {isManagedWaitingRoom} from './m81337_rooms_protocol.js';
import {ROOM_SIDEBAR_PLAYER_LAYOUT as SIDEBAR,roomOrnamentRect} from './m81330_room_layout.js';

export const BOT_AI_OPTIONS=Object.freeze([{value:'legacy',label:'Bot gốc'},{value:'elite_v1',label:'ProV3'}]);
export const botAIName=value=>value==='elite_v1'?'ProV3':'Bot gốc';
export function sharedWaitingRoom(state){return isManagedWaitingRoom(state?.multiplayer,state?.play)?state.multiplayer.room:null;}
export function roomCanStart(room){
  if(!room)return false;
  const humansReady=room.seats.filter(row=>row.kind==='human').every(row=>row.ready&&row.connected);
  if(room.ranked_team)return humansReady&&room.seats.some(row=>row.camp===1&&row.kind==='human');
  return [1,2].every(camp=>room.seats.some(row=>row.camp===camp&&row.kind!=='empty'))&&humansReady;
}
export function campAcceptsHuman(room,camp){return !!room&&room.seats.some(row=>row.camp===camp&&row.kind!=='human');}
export function roomPerson(state,seat){
  if(!seat||seat.kind==='empty')return null;
  const native=state.flow.roster.find(row=>row.accountId===seat.account_id)||{};
  const ownTank=seat.kind==='human'&&seat.account_id===state.accountId&&state.meta?.character?.accountId===state.accountId
    ? selectedPrimaryTank(state.meta) : null;
  const hasSeatTank=Number.isInteger(seat.tank_id)&&seat.tank_id>0;
  return {
    ...native,
    accountId:seat.account_id,name:seat.name,level:seat.level,avatarId:seat.avatar_id,
    guildName:seat.guild_name||native.teamName||'',
    tankId:ownTank?.tankId??(hasSeatTank?seat.tank_id:native.tankId),
    tankLevel:ownTank?.level??(hasSeatTank?seat.tank_level:native.tankLevel),
    externalId:ownTank!=null?ownTank.externalId:(hasSeatTank?(seat.external_id??0):native.externalId),
    haloId:ownTank!=null?ownTank.haloId:(native.haloId??0),
    skinFrameType:ownTank!=null?ownTank.skinFrameType:(native.skinFrameType??0),
    camp:seat.camp,ready:seat.ready,
  };
}
const onlineLabel=status=>({lobby:'Ở sảnh',waiting:'Trong phòng',room:'Trong phòng',selecting:'Chọn tank',battle:'Đang đấu',
  rank_queue:'Đang ghép trận',rank_reserved:'Đang ghép trận'}[status]||'Đang bận');
const uiBusy=ui=>ui.state?.phase!=='ready'||!!ui.state?.play.busy;
export function roomAction(ui,roomId,operation){
  const generation=ui.client.generation,accountId=ui.state.accountId;
  return ()=>ui.run(()=>{
    if(generation!==ui.client.generation||accountId!==ui.state.accountId||sharedWaitingRoom(ui.state)?.room_id!==roomId)return;
    return operation();
  });
}

const at=(node,x,y,w,h)=>{
  Object.assign(node.style,{position:'absolute',left:`${x}px`,top:`${y}px`});
  if(w!=null)node.style.width=`${w}px`;if(h!=null)node.style.height=`${h}px`;return node;
};

/** Presence has no cosmetic IDs. Retain accepted native cosmetics for this
 * account, never borrow the signed-in character's decoration for a peer. */
export function onlinePlayerPresentation(state,person){
  const accountId=person.account_id;
  const brief=state.flow?.roster?.find(row=>row.accountId===accountId)||{};
  const meta=accountId===state.accountId&&state.meta?.character?.accountId===accountId?state.meta.character:{};
  return {...brief,name:person.name,level:person.level,avatarId:person.avatar_id,...meta,accountId};
}

function onlineOrnament(ui,character){
  const decoration=ui.assets.accountPresentation?.decorations?.[String(character.decorateId)];
  const asset=decoration?.hallKey&&ui.assets.get(decoration.hallKey);
  const box=asset&&roomOrnamentRect(asset,'hall');if(!box)return null;
  const art=at(ui.assets.menuArt(asset,'','m84-flow-ornament',{nativePriority:20}),box.x,box.y,box.width,box.height);
  art.dataset.fit=box.fit;
  const clip=at(element('div',null,'m81330-room-ornament-clip'),0,0,box.clipWidth,box.clipHeight);
  clip.append(art);return clip;
}

function onlineLevelBadge(ui,level){
  const [x,y,scale]=SIDEBAR.level,holder=at(element('span',null,'m84-flow-level'),x,y,80,40);
  holder.style.transform=`scale(${scale})`;holder.setAttribute('aria-label',`Cấp ${level}`);
  const badge=ui.assets.get(`chrome.charLevel${Number(level)||0}`);
  if(badge)holder.append(at(assetImage(badge,''),0,0,badge.width,badge.height));
  const effect=level>=11&&ui.assets.get(`chrome.charLevelEffect${Math.min(6,Math.floor((level-11)/5)+1)}`);
  if(effect)holder.append(at(ui.assets.menuArt(effect,'','',{nativePriority:0}),0,0,80,40));
  return holder;
}

/** The roster is public presence, never a synthetic friend list. */
export function createRoomsOnlineList(ui,list){
  let previous='',controls=[];
  return {invalidate(){previous='';},update(){
    const state=ui.state,mp=state.multiplayer,room=sharedWaitingRoom(state);
    if(!mp?.received){list.classList.remove('m81337-online-list');previous='';controls=[];return false;}
    list.classList.add('m81337-online-list');
    const owner=room?.owner_id===state.accountId;
    const people=[...mp.online].sort((a,b)=>(b.account_id===state.accountId)-(a.account_id===state.accountId)||a.name.localeCompare(b.name,'vi'));
    const characters=people.map(person=>onlinePlayerPresentation(state,person));
    const key=JSON.stringify([mp.online,Boolean(mp.queue?.active),characters.map(c=>[c.accountId,c.name,c.level,c.avatarId,c.decorateId]),
      room?.room_id,room?.owner_id,room?.seats.map(row=>[row.slot,row.kind,row.account_id]),state.accountId]);
    if(key!==previous){
      previous=key;controls=[];
      const rows=people.map((person,index)=>{
        const character=characters[index];
        const own=person.account_id===state.accountId,seat=room?.seats.find(row=>row.account_id===person.account_id&&row.kind==='human');
        const isMatching=person.status==='rank_queue'||person.status==='rank_reserved'||(own&&!!mp.queue?.active)||(!!seat&&!!room?.ranked_team&&!!mp.queue?.active);
        const row=element('article',null,'m84-sidebar-player m81337-online-player');row.dataset.accountId=String(person.account_id);
        row.style.width=`${SIDEBAR.width}px`;row.style.height=`${SIDEBAR.height}px`;
        const ornament=onlineOrnament(ui,character);if(ornament)row.append(ornament);
        const head=ui.assets.get(ui.assets.chrome?.avatars?.[String(character.avatarId)]);
        if(head)row.append(at(assetImage(head,character.name,'m84-sidebar-avatar m81337-online-avatar'),...SIDEBAR.head));
        const name=at(element('strong',character.name,'m84-flow-label m86-sidebar-name m81337-online-name'),...SIDEBAR.name);name.title=character.name;
        const statusText=isMatching?'Đang ghép trận':seat?`Phe ${seat.camp} · Trong phòng`:onlineLabel(person.status);
        const status=at(element('span',statusText,'m84-flow-label m81337-online-status'),...SIDEBAR.detail);status.title=statusText;
        if(isMatching)status.style.color='#ffe875';
        row.setAttribute('aria-label',[character.name,own?'Bạn':null,statusText].filter(Boolean).join(' · '));
        row.append(onlineLevelBadge(ui,character.level),name,status);
        const openMenu=(ev)=>{
          if(typeof window.bbOpenPlayerMenu==='function'){
            window.bbOpenPlayerMenu({
              anchor:ev?.currentTarget||row,
              accountId:person.account_id,
              name:character.name,
              level:character.level,
              own,
              inBattle:person.status==='battle',
              ui,
            });
          }else if(own){ui.navigate('profile');}
          else{ui.openPlayerProfile(person.account_id);}
        };
        if(own){
          row.append(ui.imageButton('flow.button_watch_t','Xem người chơi',openMenu,...SIDEBAR.watch,
            {testId:'m84-sidebar-profile',className:'m81337-online-profile'}));
        }else if(owner&&!seat&&person.can_invite===true){
          const actions=at(element('div',null,'m81337-online-actions'),SIDEBAR.watch[0]-10,SIDEBAR.watch[1],128,18);
          const watch=ui.imageButton('flow.button_watch_t','Xem '+character.name,
            openMenu,0,0,
            {width:34,height:18,className:'m81337-online-profile',testId:`m84-sidebar-profile-${person.account_id}`});
          actions.append(watch);
          const camps=room.ranked_team?[1]:[1,2];
          for(const camp of camps){
            const title=room.ranked_team?`Mời ${character.name} vào đội xếp hạng`:`Mời ${character.name} vào phe ${camp}`;
            const invite=ui.imageButton('flow.button_2_s_blue',title,
              roomAction(ui,room.room_id,async()=>{
                const res=await ui.client.inviteRoomPlayer(person.account_id,camp);
                if(res&&res.ok!==false)window.bbShowToast?.(`Đã gửi lời mời tới ${character.name}.`,'ok');
                return res;
              }),36+(camp-1)*46,0,
              {width:room.ranked_team?68:44,height:18,className:'m81337-online-invite',testId:`room-invite-${person.account_id}-${camp}`});
            invite.title=title;invite.append(element('span',room.ranked_team?'Mời đội':`Phe ${camp}`,'m81337-online-invite-caption'));
            actions.append(invite);controls.push({button:invite,camp});
          }
          row.append(actions);
        }else{
          row.append(ui.imageButton('flow.button_watch_t','Xem '+character.name,
            openMenu,...SIDEBAR.watch,
            {testId:`m84-sidebar-profile-${person.account_id}`,className:'m81337-online-profile'}));
        }
        return row;
      });
      if(!rows.length)rows.push(element('p','Chưa có người chơi online.','m81337-online-empty'));
      list.replaceChildren(...rows);
    }
    for(const control of controls)control.button.disabled=uiBusy(ui)||!owner||!campAcceptsHuman(room,control.camp);
    return true;
  }};
}

export function createRoomPolicies(ui){
  const root=element('div',null,'m81337-room-policies'),selectors=[];
  for(const camp of [1,2]){
    const label=element('label'),select=selectInput(BOT_AI_OPTIONS,'legacy',`Loại bot phe ${camp}`);
    select.dataset.testid=`room-bot-ai-${camp}`;
    select.addEventListener('change',()=>{const room=sharedWaitingRoom(ui.state),policy=select.value;
      if(room)return roomAction(ui,room.room_id,()=>ui.client.setRoomBotAI(camp,policy))();});
    label.append(element('span',`Bot phe ${camp}`),select);root.append(label);selectors.push({camp,select});
  }
  return {root,update(){
    const room=sharedWaitingRoom(ui.state);root.hidden=!room;
    for(const {camp,select} of selectors){
      select.value=room?.bot_ai_camps[String(camp)]||'legacy';
      select.disabled=uiBusy(ui)||!room||room.owner_id!==ui.state.accountId;
    }
  }};
}

/** One actionable invite at a time; expiry uses the server clock offset. */
export function createRoomInvitationBanner(ui){
  const root=element('aside',null,'m81337-invitation');root.hidden=true;root.setAttribute('aria-label','Lời mời vào phòng');
  const title=element('strong','Lời mời chơi cùng'),message=element('p'),status=element('span',null,'m81337-invite-clock');
  const actions=element('div',null,'m81337-invite-actions');
  let active=null,scope=null;
  const serverNow=mp=>mp?.serverTimeMs&&mp?.receivedMono?mp.serverTimeMs+Math.max(0,performance.now()-mp.receivedMono):Date.now()+(mp?.clockOffset||0);
  const valid=(invite,renderScope)=>invite&&renderScope?.generation===ui.client.generation&&renderScope.accountId===ui.state?.accountId
    &&ui.state?.multiplayer.invites.some(row=>row.invite_id===invite.invite_id)
    &&invite.expires_at_ms>serverNow(ui.state.multiplayer);
  const act=method=>()=>{const invite=active,renderScope=scope;return ui.run(()=>{if(valid(invite,renderScope))return ui.client[method](invite.invite_id);});};
  const accept=actionButton('Vào phòng',act('acceptRoomInvitation'),{testId:'room-invite-accept'});
  const decline=actionButton('Từ chối',act('declineRoomInvitation'),{testId:'room-invite-decline'});
  actions.append(accept,decline,status);root.append(title,message,actions);
  return {root,update(){
    const state=ui.state,mp=state?.multiplayer,now=serverNow(mp);
    const invites=(mp?.invites||[]).filter(row=>row.expires_at_ms>now);
    active=invites[0]||null;scope={generation:ui.client.generation,accountId:state?.accountId};
    root.hidden=!active||state?.phase!=='ready'||!['lobby','room'].includes(state?.play.phase);
    if(root.hidden)return;
    setText(message,`${active.from_name} mời bạn vào phòng ${active.code} · Phe ${active.camp}.`);
    const seconds=Math.max(0,Math.ceil((active.expires_at_ms-now)/1000));
    setText(status,`${seconds}s${invites.length>1?` · +${invites.length-1} lời mời`:''}`);
    accept.disabled=uiBusy(ui)||state.play.phase!=='lobby'||!!mp.queue.active;
    accept.title=mp.queue.active?'Hủy tìm trận rank để nhận lời mời.':state.play.phase!=='lobby'?'Rời phòng hiện tại để nhận lời mời.':'Vào phòng cùng bạn';
    decline.disabled=uiBusy(ui);
  }};
}

export function rankQueueSeconds(state,now=performance.now()){
  const mp=state?.multiplayer;
  const elapsed=mp?.receivedMono?Math.max(0,now-mp.receivedMono):Math.max(0,Date.now()-(mp?.receivedAt||Date.now()));
  return Math.max(0,Math.ceil(((mp?.queue.wait_remaining_ms||0)-elapsed)/1000));
}

export function rankCooldownSeconds(state,now=performance.now()){
  const mp=state?.multiplayer;
  const raw=mp?.queue?.cooldown_remaining_ms||0;
  if(raw<=0)return 0;
  const elapsed=mp?.receivedMono?Math.max(0,now-mp.receivedMono):Math.max(0,Date.now()-(mp?.receivedAt||Date.now()));
  return Math.max(0,Math.ceil((raw-elapsed)/1000));
}
