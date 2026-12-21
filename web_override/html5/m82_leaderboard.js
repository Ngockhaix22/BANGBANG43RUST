/* Native public lists: RankModuleFactory CorpsRankProxy / TeamRankProxy,
 * guild_protocol.py ranked_list/detail/team_members. Rank page is zero-based
 * in the UI and one-based on these two HTTP routes; military rt11 stays zero.
 * Public rows are never sorted, scored or supplemented with private state. */
import {element,note,numberText} from './m8_ui_helpers.js';
import {createNativePanel} from './m81_native_panel.js';
import {nativeButton,panelArt} from './m84_character.js';
import {renderAccountPaging,ACCOUNT_PAGER_GEOMETRY} from './m81_account_paging.js';
import {renderLeaderboard as renderMilitaryLeaderboard} from './m81_profile.js';
import {createMasteryBadgeEl} from './tank_mastery_badge.js';

export const LEADERBOARD_KINDS=Object.freeze([['ranked','Đấu rank'],['mastery','TANK'],['stars','Quân hàm'],['guild','Guild'],['team','Đội']]);
export function leaderboardRequest(kind='stars',page=0,season='current',identity='') {
  page=Math.max(0,Math.trunc(Number(page)||0));
  if(kind==='guild')return {route:'cGuildList.php',params:{p:page+1,li:10}};
  if(kind==='team')return {route:'cTeamServerList.php',params:{p:page+1,li:10,s:'level'}};
  return {route:'crankquery.php',params:{rt:kind==='ranked'?4:11,rd:0,p:page,limit:10,
    ...(kind==='ranked'?{season,char:identity}:{})}};
}
export function publicListRows(data){return Array.isArray(data?.datas)?data.datas:[];}
export function publicTeamMembers(data){return Array.isArray(data)?data:[];}
export async function loadLeaderboard(ui,force=false) {
  const kind=ui.rankKind||'stars',page=ui.rankPage||0,epoch=ui.epoch,identity=ui.snapshot.meta.character.charUuid||ui.identity;
  if(kind==='mastery'){
    ui.loading.add('leaderboard');
    ui.render();
    try{
      if(!ui.cache.masteryTanks||force){
        const tr=await fetch('/api/tank-mastery/tanks');
        if(tr.ok){const td=await tr.json();ui.cache.masteryTanks=td.tanks||[];}
      }
      const defaultTid=Number(ui.rankMasteryTankId||ui.cache.masteryTanks?.[0]?.tankId||ui.snapshot?.meta?.character?.mainTankId||10000001);
      ui.rankMasteryTankId=defaultTid;
      const pg=Math.max(1,Number(ui.rankMasteryPage||1));
      const selfPid=Number(ui.snapshot?.accountId||0);
      const lr=await fetch(`/api/tank-mastery/leaderboard?tank_id=${defaultTid}&page=${pg}&limit=10&profile_id=${selfPid}`);
      if(lr.ok)ui.cache.masteryLeaderboard=await lr.json();
      else ui.cache.masteryLeaderboard={queryError:'Không tải được BXH Tank.'};
    }catch(err){
      ui.cache.masteryLeaderboard={queryError:err?.message||'Lỗi tải BXH Tank.'};
    }finally{
      ui.loading.delete('leaderboard');
      if(!ui.disposed&&epoch===ui.epoch)ui.render();
    }
    return;
  }
  const request=leaderboardRequest(kind,page,ui.rankSeason||'current',identity);
  const loading=ui.queryServer('leaderboard',request.route,request.params,force);
  if(kind==='stars'||kind==='ranked')ui.queryServer('ownRank','ccharrankquery.php',
    {rt:kind==='ranked'?4:11,char:identity,...(kind==='ranked'?{season:ui.rankSeason||'current'}:{})},force);
  await loading;
  if(ui.disposed||epoch!==ui.epoch||(ui.rankKind||'stars')!==kind||ui.rankPage!==page||ui.loading.has('leaderboard'))return;
  const amount=Number(ui.cache.leaderboard?.amount);
  if(Number.isFinite(amount)&&amount>=0){const last=Math.max(0,Math.ceil(amount/10)-1);if(page>last){ui.rankPage=last;await loadLeaderboard(ui);}}
}
function at(node,x,y,w,h){Object.assign(node.style,{position:'absolute',left:`${x}px`,top:`${y}px`,...(w==null?{}:{width:`${w}px`}),...(h==null?{}:{height:`${h}px`})});return node;}
function listAssets(ui){return {...ui.assets?.panels?.assets,...ui.assets?.ui?.assets};}
function openProfile(ui,ident){ui.confirmation=null;ui.profileIdentity=String(ident);ui.fields.profileIdentity=String(ident);delete ui.cache.profile;ui.setSection('profile');}
function rankTabs(ui,body) {
  const tabs=at(element('nav',null,'m8134-rank-tabs'),24,71,565,39);tabs.setAttribute('aria-label','Bảng xếp hạng');
  const art='zh_CN/gui_summer/controls/';
  for(const [index,[kind,label]] of LEADERBOARD_KINDS.entries()){
    const selected=(ui.rankKind||'stars')===kind;
    const skin=art+(kind==='stars'?`rank/btn_military${selected?'_select':''}_t.png`:`gameroom/sort_${selected?'selected':'bk'}.png`);
    const icon=kind==='stars'||kind==='mastery'?null:art+(kind==='ranked'?`gameroom/icon_ladder_${selected?'selected':'unselect'}_t.png`:
      `rank/word_${kind==='guild'?'crops':'clangame'}${selected?'_selected':''}_t.png`);
    const button=nativeButton(ui,{skin,icon,label,x:index*111,y:0,width:106,height:39,testId:`rank-tab-${kind}`,
      onClick:()=>{
        if(ui.disposed||(ui.rankKind||'stars')===kind)return;
        ui.rankKind=kind;ui.rankPage=0;ui.rankPages=1;ui.rankSelected=null;ui.confirmation=null;
        ui.afterRenderFocus=`rank-tab-${kind}`;loadLeaderboard(ui);
      }});
    if(kind==='mastery'){
      button.classList.add('bb-mastery-tab-btn');
      if(selected)button.classList.add('is-active');
      const cap=element('span','TANK','bb-mastery-tab-label');
      button.append(cap);
    }
    button.setAttribute('aria-pressed',String(selected));tabs.append(button);
  }
  body.append(tabs);
  body.append(at(ui.button('Làm mới',()=>loadLeaderboard(ui,true),{disabled:ui.loading.has('leaderboard'),testId:'rank-refresh'}),744,75,96,30));
}
export function openPublicGuild(ui,guildId) {
  if(ui.disposed||!Number.isSafeInteger(Number(guildId))||Number(guildId)<=0)return;
  ui.confirm('Thông tin Guild','',null,{kind:'rank-guild-info',guildId:Number(guildId)});
  ui.queryServer('rankGuildInfo','cGuildInfo.php',{gid:Number(guildId)},true);
}
export function openPublicTeam(ui,teamId,backGuildId=0) {
  if(ui.disposed||!Number.isSafeInteger(Number(teamId))||Number(teamId)<=0)return;
  ui.confirm('Thông tin đội','',null,{kind:'rank-team-info',teamId:Number(teamId),backGuildId});
  ui.queryServer('rankTeamInfo','cTeamInfo.php',{tid:Number(teamId)},true);
  ui.queryServer('rankTeamMembers','cTeamMember.php',{tid:Number(teamId)},true);
}
export function renderLeaderboard(ui,body) {
  const kind=ui.rankKind||'stars';
  if(kind==='stars'||kind==='ranked'){
    renderMilitaryLeaderboard(ui,body);
    // Keep the four supported categories on the original rank frame.
    for(const node of [...body.children])if(node.tagName==='BUTTON'&&node.textContent==='Quân hàm')node.remove();
    if(kind==='ranked'){
      const picker=at(element('select',null,'m813-season-picker'),595,75,140,29);
      picker.setAttribute('aria-label','Mùa xếp hạng');picker.dataset.testid='rank-season';
      for(const [value,text] of [['current','Mùa hiện tại'],['previous','Mùa trước']]){
        const option=element('option',text);option.value=value;option.selected=(ui.rankSeason||'current')===value;picker.append(option);
      }
      picker.addEventListener('change',()=>{ui.rankSeason=picker.value;ui.rankPage=0;ui.rankSelected=null;loadLeaderboard(ui,true);});body.append(picker);
    }
    rankTabs(ui,body);return;
  }
  if(kind==='mastery'){
    body.classList.add('m81-leaderboard','m82-group-rank','bb-mastery-rank');
    body.append(panelArt(ui,'zh_CN/gui_summer/controls/rank/title_rank_t.png',371,1,null,null,{alt:'Bảng xếp hạng Tank'}));
    rankTabs(ui,body);
    const tanks=ui.cache.masteryTanks||[];
    const selectedTid=Number(ui.rankMasteryTankId||tanks[0]?.tankId||10000001);
    const data=ui.cache.masteryLeaderboard,rows=Array.isArray(data?.entries)?data.entries:[],loading=ui.loading.has('leaderboard');

    // Left panel: 2-column glossy BangBang tank grid with Top 1 holder name under each tank
    const leftScroll=at(element('div',null,'bb-tm-left-grid'),24,118,364,376);
    leftScroll.dataset.testid='rank-mastery-grid';
    for(const t of tanks){
      const tid=Number(t.tankId);
      const isSelected=tid===selectedTid;
      const card=element('button',null,`bb-tm-card${isSelected?' is-selected':''}`);
      card.type='button';
      card.dataset.testid=`rank-mastery-tank-${tid}`;
      card.title=`${t.name}${t.top1Name?` · Top 1: ${t.top1Name} (${numberText(t.top1Points)})`:''}`;
      const tName=element('span',t.name,'bb-tm-card-name');
      const stage=element('div',null,'bb-tm-card-stage');
      const hasTop1=!!t.top1Name;
      const top1Level=Number(t.top1Level||t.top1?.level||(hasTop1?5:6));
      const top1Ext=Number(t.top1ExternalId||t.top1?.externalId||0);
      const top1Halo=Number(t.top1HaloId||t.top1?.haloId||0);
      const tankObj={tankId:tid,level:top1Level,externalId:top1Ext,haloId:top1Halo};
      if(top1Halo>0)stage.classList.add('has-real-halo');
      const portrait=ui.assets?.portraitForTank
        ? ui.assets.portraitForTank(tankObj,{size:90,animate:isSelected,preferNative:false,haloBehindBody:false})
        : element('div',t.name,'bb-tm-fallback');
      if(!isSelected){
        for(const img of portrait.querySelectorAll('img'))img.loading='lazy';
      }
      stage.append(portrait);
      const holder=element('span',t.top1Name||'Chưa có Top 1',`bb-tm-card-holder${t.top1Name?'':' is-empty'}`);
      card.append(tName,stage,holder);
      card.onclick=()=>{
        if(ui.loading.has('leaderboard')||ui.rankMasteryTankId===tid)return;
        ui.rankMasteryTankId=tid;
        ui.rankMasteryPage=1;
        loadLeaderboard(ui,false);
      };
      leftScroll.append(card);
    }
    body.append(leftScroll);

    // Right panel: classic dark-blue BangBang leaderboard table
    const rightWrap=at(element('div',null,'bb-tm-right-panel'),398,118,452,338);
    const header=element('div',null,'bb-tm-header');
    for(const lbl of ['XH','Nick người chơi','CẤP','THẮNG','CHIẾN TÍCH','']){
      header.append(element('span',lbl));
    }
    rightWrap.append(header);
    const listEl=element('div',null,'bb-tm-rows');
    if(loading){
      listEl.append(note('Đang tải BXH Thông Thạo Tank…'));
    }else if(data?.queryError){
      listEl.append(note(data.queryError,'error'));
    }else if(!rows.length){
      listEl.append(note('Chưa có người chơi tích lũy Chiến Tích Xếp Hạng cho Tank này.'));
    }else{
      for(const row of rows){
        const tr=element('div',null,`bb-tm-row${row.rank<=3?` is-top-${row.rank}`:''}`);
        const rankCell=element('span',null,'bb-tm-col-rank');
        if(row.rank<=5){
          rankCell.append(element('span',`NO.${row.rank}`,`bb-tm-no is-no-${row.rank}`));
        }else{
          rankCell.textContent=String(row.rank);
        }
        const playerCell=element('span',null,'bb-tm-col-player');
        if(row.rank<=3){
          const crest=element('span',row.rank===1?'👑':row.rank===2?'🥈':'🥉','bb-tm-crest');
          playerCell.append(crest);
        }
        const nick=element('span',row.name,'bb-tm-nick');
        nick.title=row.badge?`${row.name} · ${row.badge.label}`:row.name;
        playerCell.append(nick);
        if(Number(row.vipLevel)>0){
          const vipNum=Number(row.vipLevel)%100||Number(row.vipLevel);
          playerCell.append(element('span',`V${vipNum}`,'bb-tm-vip'));
        }
        const lvCell=element('span',`LV.${row.tankLevel||1}`,'bb-tm-col-lv');
        const winCell=element('span',String(row.wins||0),'bb-tm-col-wins');
        const ptsCell=element('span',numberText(row.masteryPoints||0),'bb-tm-col-pts');
        const inspectBtn=element('button','🔍','bb-tm-inspect');
        inspectBtn.type='button';
        inspectBtn.title=`Xem hồ sơ ${row.name}`;
        inspectBtn.onclick=()=>openProfile(ui,row.userId);
        tr.append(rankCell,playerCell,lvCell,winCell,ptsCell,inspectBtn);
        listEl.append(tr);
      }
    }
    rightWrap.append(listEl);
    body.append(rightWrap);

    // Bottom bar under right table: XẾP HẠNG : N  +  <- 1/N ->
    const curPg=Math.max(1,Number(data?.page||ui.rankMasteryPage||1));
    const totPg=Math.max(1,Number(data?.totalPages||1));
    const ownR=Number(data?.ownRank||0);
    const foot=at(element('div',null,'bb-tm-footer'),398,462,452,34);
    const ownBox=element('div',null,'bb-tm-own-rank');
    ownBox.append(element('span','XẾP HẠNG :','bb-tm-own-label'),element('strong',ownR>0?String(ownR):'—','bb-tm-own-val'));
    const pagerBox=element('div',null,'bb-tm-pager');
    const prevBtn=element('button','◀','bb-tm-pg-btn');prevBtn.type='button';prevBtn.disabled=loading||curPg<=1;
    prevBtn.onclick=()=>{ui.rankMasteryPage=Math.max(1,curPg-1);loadLeaderboard(ui,false);};
    const pgText=element('span',`${curPg}/${totPg}`,'bb-tm-pg-text');
    const nextBtn=element('button','▶','bb-tm-pg-btn');nextBtn.type='button';nextBtn.disabled=loading||curPg>=totPg;
    nextBtn.onclick=()=>{ui.rankMasteryPage=Math.min(totPg,curPg+1);loadLeaderboard(ui,false);};
    pagerBox.append(prevBtn,pgText,nextBtn);
    foot.append(ownBox,pagerBox);
    body.append(foot);
    return;
  }
  body.classList.add('m81-leaderboard','m82-group-rank');
  body.append(panelArt(ui,'zh_CN/gui_summer/controls/rank/title_rank_t.png',371,1,null,null,{alt:'Bảng anh hùng'}));rankTabs(ui,body);
  const data=ui.cache.leaderboard,rows=publicListRows(data),loading=ui.loading.has('leaderboard');
  const frame=createNativePanel({assets:listAssets(ui),kind:'box4',width:788,height:318});body.append(at(frame.root,47,141));
  const table=at(element('div',null,`m82-rank-table m82-rank-table-${kind}`),47,119,788,340);table.setAttribute('role','table');table.setAttribute('aria-label',kind==='guild'?'Guild theo cấp':'Đội theo cấp');
  const labels=kind==='guild'?['Hạng','Guild','Cấp','Chủ Guild','Thành viên','Quỹ','']:['Hạng','Đội','Cấp','Đội trưởng','Guild',''];
  const header=element('div',null,'m82-rank-header');header.setAttribute('role','row');
  for(const label of labels){const cell=element('span',label);cell.setAttribute('role','columnheader');header.append(cell);}table.append(header);
  if(loading)table.append(note('Đang tải bảng xếp hạng…'));
  else if(data?.queryError)table.append(note(data.queryError,'error'));
  else if(!rows.length)table.append(note(kind==='guild'?'Chưa có Guild.':'Chưa có đội.'));
  else for(const row of rows){
    const line=element('div',null,'m82-rank-entry');line.setAttribute('role','row');
    const values=kind==='guild'?[row.rank,row.guild_name,row.guild_level,row.guild_leader,`${numberText(row.guild_number)}/${numberText(row.guild_maxnum)}`,numberText(row.guild_coin)]:[row.rank,row.team_name,row.team_level,row.team_leader,row.guild_name];
    for(const value of values){const cell=element('span',value??'—');cell.setAttribute('role','cell');cell.title=String(value??'—');line.append(cell);}
    const ident=kind==='guild'?row.guild_id:row.team_id;
    const view=ui.button('Xem',()=>kind==='guild'?openPublicGuild(ui,ident):openPublicTeam(ui,ident),{testId:`rank-${kind}-${ident}`});view.setAttribute('aria-label',`Xem ${kind==='guild'?'Guild':'đội'} ${kind==='guild'?row.guild_name:row.team_name}`);line.append(view);table.append(line);
  }
  body.append(table);
  if(data?.amount!=null)ui.rankPages=Math.max(1,Math.ceil(Number(data.amount)/10));
  ui.accountPagerStates ||= {};ui.accountPagerRoots ||= [];
  const pager=renderAccountPaging({host:body,assets:ui.assets.panels.assets,kind:'rank',page:ui.rankPage||0,pages:ui.rankPages||1,state:ui.accountPagerStates.rank||={},onChange:page=>{
    if(ui.loading.has('leaderboard'))return;ui.rankPage=page;loadLeaderboard(ui);
  }});
  for(const button of pager.querySelectorAll('button')){if(button.dataset.testid==='rank-page-previous')button.dataset.testid='rank-prev';if(button.dataset.testid==='rank-page-next')button.dataset.testid='rank-next';if(loading)button.disabled=true;}
  ui.accountPagerRoots.push(pager);body.append(at(pager,ACCOUNT_PAGER_GEOMETRY.rank.x,ACCOUNT_PAGER_GEOMETRY.rank.y),at(note(kind==='guild'?'Xếp theo cấp Guild.':'Xếp theo cấp đội.'),47,476,470,28));
}
function modal(ui,value,{width=458,height=508,label}) {
  const epoch=ui.epoch,generation=ui.client?.generation,identity=ui.identity;
  const current=()=>!ui.disposed&&epoch===ui.epoch&&generation===ui.client?.generation&&identity===ui.identity&&ui.confirmation===value;
  const close=()=>{if(current()){ui.confirmation=null;ui.render();}};
  const overlay=element('div',null,'m8-account-modal m82-public-rank-modal');
  const panel=createNativePanel({assets:listAssets(ui),width,height,state:'CONFIRM',close:{asset:'public.close',x:width-39,y:15,label:'Đóng '+label},onClose:close});
  panel.root.setAttribute('role','dialog');panel.root.setAttribute('aria-modal','true');panel.root.setAttribute('aria-label',label);panel.root.dataset.nativeScreen=value.kind;
  panel.close.dataset.testid='account-confirm-cancel';panel.close.dataset.accountField='rank-detail-close';
  const heading=at(element('h3',label),70,20,width-140,25);heading.className='m82-rank-detail-title';panel.content.append(heading);
  const inner=createNativePanel({assets:listAssets(ui),width:width-40,height:height-124,kind:'box3',state:'SHADOW'});panel.content.append(at(inner.root,20,54));
  const content=at(element('div',null,'m82-rank-detail-content'),36,66,width-72,height-148);panel.content.append(content);
  const actions=at(element('div',null,'m82-rank-detail-actions'),20,height-52,width-40,35);
  const dismiss=ui.button('Đóng',close,{testId:'account-confirm'});dismiss.dataset.accountField='rank-detail-dismiss';actions.append(dismiss);panel.content.append(actions);
  overlay.addEventListener('keydown',event=>{
    event.stopPropagation();if(event.key==='Escape'){event.preventDefault();close();}
    if(event.key==='Tab'){
      const nodes=[...panel.root.querySelectorAll('button,input,[tabindex="0"]')].filter(node=>!node.disabled&&!node.hidden);
      if(nodes.length){event.preventDefault();const index=nodes.indexOf(document.activeElement);nodes[(index+(event.shiftKey?-1:1)+nodes.length)%nodes.length].focus({preventScroll:true});}
    }
  });
  overlay.append(panel.root);overlay.initialFocus=panel.close;return {overlay,content,actions,heading,current};
}
function metric(host,label,value){const line=element('div',null,'m82-rank-detail-metric');line.append(element('span',label),element('strong',value??'—'));host.append(line);}
export function renderPublicRankDetail(ui,value) {
  if(value.kind==='rank-guild-info'){
    const view=modal(ui,value,{label:'Thông tin Guild'}),data=ui.cache.rankGuildInfo;
    if(ui.loading.has('rankGuildInfo'))view.content.append(note('Đang tải Guild…'));
    else if(data?.queryError||Number(data?.nGuildId)!==value.guildId)view.content.append(note(data?.queryError||'Guild không còn trong danh sách.','error'));
    else {
      view.heading.textContent=data.szGuildName||'Thông tin Guild';metric(view.content,'Chủ Guild',data.szGuildLeader);metric(view.content,'Cấp Guild',numberText(data.nGuildLv));metric(view.content,'Thành viên',numberText(data.nGuildNumMember));
      view.content.append(element('h4','Các đội'));
      const list=element('div',null,'m82-public-team-list');list.tabIndex=0;list.dataset.accountField='rank-guild-teams';list.setAttribute('aria-label','Các đội trong Guild');
      for(const team of data.allTeams||[]){const row=element('div',null,'m82-public-team');row.append(element('strong',team.szTeamName),element('span',`${team.szTeamLeader||'—'} · ${numberText(team.nTeamNumMember)} thành viên`),ui.button('Xem',()=>{if(view.current())openPublicTeam(ui,team.nTeamId,value.guildId);},{testId:`rank-guild-team-${team.nTeamId}`}));list.append(row);}
      if(!data.allTeams?.length)list.append(note('Chưa có đội.'));view.content.append(list);
    }
    return view.overlay;
  }
  const view=modal(ui,value,{label:'Thông tin đội'}),data=ui.cache.rankTeamInfo,members=ui.cache.rankTeamMembers;
  if(value.backGuildId)view.actions.prepend(ui.button('Về Guild',()=>{if(view.current())openPublicGuild(ui,value.backGuildId);},{testId:'rank-team-back'}));
  if(ui.loading.has('rankTeamInfo'))view.content.append(note('Đang tải đội…'));
  else if(data?.queryError||Number(data?.team_id)!==value.teamId)view.content.append(note(data?.queryError||'Đội không còn trong danh sách.','error'));
  else {
    view.heading.textContent=data.team_name||'Thông tin đội';
    const fields=element('div',null,'m82-public-team-fields');
    for(const [label,key] of [['Guild','guild_name'],['Đội trưởng','team_leader'],['Cấp đội','team_level'],['Quỹ','team_coin'],['Uy vọng','team_glory'],['Cống hiến','team_merit']])metric(fields,label,typeof data[key]==='number'?numberText(data[key]):data[key]);view.content.append(fields);
    view.content.append(element('h4','Thành viên'));
    const list=element('div',null,'m82-public-member-list');list.tabIndex=0;list.dataset.accountField='rank-team-members';list.setAttribute('aria-label','Thành viên đội');
    if(ui.loading.has('rankTeamMembers'))list.append(note('Đang tải thành viên…'));
    else if(members?.queryError)list.append(note(members.queryError,'error'));
    else if(!publicTeamMembers(members).length)list.append(note('Chưa có thành viên.'));
    else for(const member of publicTeamMembers(members)){
      const row=element('div',null,'m82-public-member');row.append(element('strong',member.char_name),element('span',`Cấp ${numberText(member.char_level)} · ${member.team_post===5?'Đội trưởng':'Thành viên'}`),element('span',`${numberText(member.team_merit)} cống hiến`));
      const inspect=ui.button('Hồ sơ',()=>{if(view.current())openProfile(ui,member.char_oid||member.char_uuid);},{testId:`rank-member-${member.char_oid}`});inspect.dataset.accountField=`rank-member-${member.char_oid}`;row.append(inspect);list.append(row);
    }
    view.content.append(list);
  }
  return view.overlay;
}
