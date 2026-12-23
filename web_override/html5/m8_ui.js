import {buildNativeHall,updateNativeHall,buildNativeRoom,updateNativeRoom} from './m84_flow.js';
import {createSelectionTankInfo} from './m81_selection_info.js';
import {createNativePanel} from './m81_native_panel.js';
import {selectionTanks,SELECTION_CATEGORIES} from './m81_flow_layout.js';
import {attachMasteryBadge} from './tank_mastery_badge.js';
import {preloadLoadingRoster} from './m86_loading.js';
import {LoadingInfoView} from './m81402_loading_info.js';
import {M8UIAssets} from './m8_assets.js';
import {element,actionButton,assetImage,field,selectInput,textInput,note,numberText,setText} from './m8_ui_helpers.js';
import {selectedPrimaryTank} from './m8_meta_state.js';
import {selectionSecondsLeft} from './m8_flow_state.js';
import {M81Settings} from './m81_settings.js';
import {createSettingsSurface} from './m85_settings_host.js';
import {M82MenuAudio} from './m82_menu_audio.js';
import {createSelectionExtras} from './m82_selection_extras.js';
import {flashOutsideLayout,outsideModalScreen} from './m83_flash_layout.js';
import {FLASH_CURRENCIES,createFlashCharacterChrome,createNativeCurrency,nativeMenuFilters} from './m83_chrome.js';
import {BATTLE_MAPS as PK_MAPS,isBattleMode as isPKMode,battleMapName as pkMapName} from './m810_modes.js';
import {M81314Pve} from './m81314_pve.js';
import {M81330WorldBoss} from './m81330_worldboss_ui.js';
import {isWorldBossScene} from './m81330_protocol.js';
import {BOT_AI_OPTIONS,createRoomInvitationBanner} from './m81337_rooms_ui.js';
import {createRankAcceptModal} from './m813_ranked.js';
import {RankDraftView,rankDraftOf,preloadDraftArt} from './m81401_rank_draft.js';
import {subscribeBackgroundTick} from './background_ticker.js';
import {
  initAutoLowGraphics, isLowEndPromptPending, resolveLowEndPrompt,
  detectLowEndHardware, graphicsQualityPreference, saveGraphicsQualityPreference,
} from './sprite_surface.js';

const mapName=pkMapName;
const busyPhases=new Set(['web','auth','gate','sync','reconnecting']);
const screenNames={lobby:'Sảnh',hall:'Đấu trường',garage:'Tank',crystals:'Ngọc',inventory:'Túi đồ',
  shop:'Cửa hàng',profile:'Hồ sơ',military:'Quân hàm',leaderboard:'Xếp hạng',guild:'Guild',companions:'Trợ thủ',mailbox:'Hòm thư',worldboss:'Boss Thế Giới',pve:'PvE đơn',room:'Phòng',selecting:'Chọn tank',loading:'Đang vào trận'};
export function outsideStageSize(screen){return screen==='loading'?{width:1000,height:618}:screen==='shop'?{width:1020,height:620}:['guild','hall','room'].includes(screen)?{width:1018,height:618}:{width:1000,height:600};}
function place(node,x,y,width,height) {
  Object.assign(node.style,{position:'absolute',left:`${x}px`,top:`${y}px`});
  if(width!=null)node.style.width=`${width}px`;if(height!=null)node.style.height=`${height}px`;return node;
}

export class M8UI {
  constructor({host,client,run,getBattleView=()=>null}) {
    Object.assign(this,{host,client,run,getBattleView});this.assets=new M8UIAssets();
    this.state=null;this.screen='boot';this.screenToken=0;this.controller=null;this.lastKey='';
    host.className='m8-shell';host.dataset.screen='boot';this.menuAudio=new M82MenuAudio({host});
    this.viewport=element('div',null,'m8-viewport');this.stage=element('main',null,'m8-stage');
    this.worldBackground=element('div',null,'m83-world-background');
    this.underlay=element('div',null,'m83-underlay');this.underlay.hidden=true;this.underlay.inert=true;
    this.modalShade=element('div',null,'m83-outside-shade');this.modalShade.hidden=true;
    this.content=element('div',null,'m8-content');this.header=element('header',null,'m8-header');
    this.footer=element('nav',null,'m8-footer');this.footer.setAttribute('aria-label','Menu sảnh');
    this.status=element('div',null,'m8-status');this.status.setAttribute('role','status');
    this.error=element('div',null,'m8-error');this.error.setAttribute('role','alert');this.error.hidden=true;
    this._lastPlayError='';this._playErrorDismissed=false;this._playErrorTimer=0;
    this.error.addEventListener('click',()=>{
      this._playErrorDismissed=true;this.error.hidden=true;
      if(this._playErrorTimer){clearTimeout(this._playErrorTimer);this._playErrorTimer=0;}
      try{if(this.client?.state?.play)this.client.state.play.error='';}catch{}
    });
    this.onPageUnload=()=>{
      try{this.client?.gate?.socket?.close?.(1000,'page_unload');}catch{}
      try{this.client?.chat?.socket?.close?.(1000,'page_unload');}catch{}
    };
    window.addEventListener('pagehide',this.onPageUnload);
    window.addEventListener('beforeunload',this.onPageUnload);
    this.back=actionButton('Về sảnh',()=>this.navigate('lobby'),{className:'m8-back',testId:'m8-back'});
    this.host.dataset.screen='boot';
    this.header.hidden=true;this.footer.hidden=true;this.back.hidden=true;
    this.stage.append(nativeMenuFilters(),this.worldBackground,this.underlay,this.content,this.header,this.footer,this.modalShade,this.back,this.status,this.error);
    this.roomInvitations=createRoomInvitationBanner(this);this.stage.append(this.roomInvitations.root);
    this.rankAcceptModal=createRankAcceptModal(this);this.stage.append(this.rankAcceptModal.root);
    initAutoLowGraphics();
    try{
      window.bbGraphics={
        detectLowEndHardware,graphicsQualityPreference,saveGraphicsQualityPreference,
        initAutoLowGraphics,isLowEndPromptPending,resolveLowEndPrompt,
      };
    }catch{}
    this.lowGfxBanner=this.buildLowGfxBanner();
    this.stage.append(this.lowGfxBanner);
    this.onLowGfxPrompt=()=>this.updateLowGfxBanner();
    window.addEventListener('bb-low-gfx-prompt',this.onLowGfxPrompt);
    window.addEventListener('bb-graphics-quality',this.onLowGfxPrompt);
    this.viewport.append(this.stage);host.replaceChildren(this.viewport);
    this.resizeObserver=new ResizeObserver(()=>this.resize());this.resizeObserver.observe(host);this.resize();
    const bootTips=[
      '💡 Mẹo: Căn góc bắn và gió để tung đòn chí mạng!',
      '💡 Mẹo: Dùng phím E, R và Space đúng lúc để lật kèo giao tranh!',
      '💡 Mẹo: Bấm vào tên người chơi trong kênh chat để nhắn tin riêng (Mật)!',
      '💡 Mẹo: Vào Trung Tâm Hoạt Động để điểm danh và nhập Gift Code mỗi ngày!',
    ];
    const bootRoot=element('div',null,'fvn-boot-root');
    const bootBg=element('div',null,'fvn-boot-bg');
    const bootLogo=Object.assign(document.createElement('img'),{src:'./assets_fvn/dang_nhap/bangbang43-logo.png?v=2',alt:'Bang Bang 43',className:'fvn-boot-logo'});
    const bootFooter=element('div',null,'fvn-boot-footer');
    const bootLabel=element('div','Đang tải dữ liệu... 12%','fvn-boot-label');
    const bootTrack=element('div',null,'fvn-boot-track');
    const bootFill=element('div',null,'fvn-boot-fill');
    bootTrack.append(bootFill);
    const bootTip=element('div',bootTips[Math.floor(Math.random()*bootTips.length)],'fvn-boot-tip');
    bootFooter.append(bootLabel,bootTrack,bootTip);
    bootRoot.append(bootBg,bootLogo,bootFooter);
    this.content.append(bootRoot);
    let bootPct=12;
    const bootTimer=setInterval(()=>{
      if(this.loaded){clearInterval(bootTimer);return;}
      bootPct=Math.min(94,bootPct+Math.max(2,Math.round((94-bootPct)*0.22)));
      bootLabel.textContent=`Đang tải dữ liệu... ${bootPct}%`;
      bootFill.style.width=`${bootPct}%`;
    },120);
    this.ready=this.assets.load().then(async ()=>{
      try{
        const {applyVietnameseItemLocaleAndIcons}=await import('/login_override/bb_item_locale_vi.js?v=1');
        await applyVietnameseItemLocaleAndIcons(this.assets);
      }catch(_e){}
      clearInterval(bootTimer);
      bootLabel.textContent='Đang tải dữ liệu... 100%';
      bootFill.style.width='100%';
      this.loaded=true;this.buildChrome();this.navigate(this.state?.phase==='ready'?'lobby':'login');this.update(this.state);
    })
      .catch(error=>{clearInterval(bootTimer);this.status.textContent=error.message;bootLabel.textContent=error.message||'Lỗi tải dữ liệu.';bootFooter.append(actionButton('Tải lại',()=>location.reload(),{className:'fvn-btn-primary'}));});
    let lastBgCountdown=0;
    this.clock=setInterval(()=>this.updateCountdown(),200);
    this.unsubBgClock=subscribeBackgroundTick(now=>{
      if(now-lastBgCountdown>=200){lastBgCountdown=now;this.updateCountdown();}
    });
  }
  resize() {
    const width=this.host.clientWidth||innerWidth,height=this.host.clientHeight||innerHeight;
    const native=this.dialogStage||outsideStageSize(this.screen),layout=flashOutsideLayout(width,height,native);
    this.layout=layout;this.stage.style.width=`${layout.width}px`;this.stage.style.height=`${layout.height}px`;
    this.viewport.style.width=`${width}px`;this.viewport.style.height=`${height}px`;
    this.stage.style.transform=layout.scale<0.999?`scale(${layout.scale})`:'none';
    place(this.content,Math.round(layout.panel.x),Math.round(layout.panel.y),layout.panel.width,layout.panel.height);
    const under=this.underlayStage||{width:1000,height:600};
    place(this.underlay,Math.round((layout.width-under.width)/2),Math.round((layout.height-under.height)/2),under.width,under.height);
    const chromeScreen=outsideModalScreen(this.screen)?this.underlayScreen:this.screen;
    if(this.footer){
      if(['hall','room'].includes(chromeScreen))place(this.footer,(layout.width-1018)/2+251,(layout.height-618)/2+561,760,46);
      else place(this.footer,layout.menu.x,layout.menu.y,layout.menu.width,layout.menu.height);
    }
    const chatBarW=Math.min(447,Math.max(210,Math.floor(layout.menu.x-24)));
    this.stage.style.setProperty('--fvn-chat-bar-w',`${chatBarW}px`);
    this.stage.querySelector('.fvn-chat-input-bar')?.classList.toggle('is-compact',chatBarW<340);
    if(this.bottomBar){
      this.bottomBar.style.width=`${layout.width}px`;
      this.bottomBarMiddle.style.width=`${Math.max(0,layout.width-77)}px`;
      this.bottomBarRight.style.left=`${layout.width-39}px`;
    }
    if(this.back){this.back.style.right=`${layout.panel.x+20}px`;this.back.style.top=`${Math.max(4,layout.panel.y+13)}px`;}
    if(this.loginPortalCanvas){
      const portalScale=Math.min(1,width/1386,height/640);
      this.loginPortalCanvas.style.setProperty('--fvn-portal-scale',String(Math.max(0.35,portalScale)));
    }
  }
  art(key,x,y,{width,height,className=''}={}) {
    const asset=this.assets.get(key)||this.assets.ui.assets[key];
    return place(this.assets.menuArt(asset,'',`m8-art ${className}`),x,y,width??asset?.width,height??asset?.height);
  }
  imageButton(key,label,callback,x,y,options={}) {
    const asset=this.assets.ui.assets[key]||this.assets.get(key);
    const button=actionButton('',callback,{className:'m8-image-button '+(options.className||''),title:label,testId:options.testId||''});
    button.setAttribute('aria-label',label);button.append(assetImage(asset,''));
    place(button,x,y,options.width??asset?.width,options.height??asset?.height);
    if(options.caption)button.append(element('span',label,'m8-image-caption'));
    return button;
  }
  buildChrome() {
    this.worldBackground.style.backgroundImage=`url("${this.assets.get('lobby.background').url}")`;
    this.characterChrome=createFlashCharacterChrome(this.assets,()=>this.navigate('profile'));
    this.wallet=element('div',null,'m8-wallet');this.currencyViews=[];
    for(const row of FLASH_CURRENCIES) {
      this.wallet.append(this.art('currency.background',row.left,0,{className:'fvn-hud-cur-bg'}),this.art(row.icon,row.left+4,3,{width:26,height:26,className:'fvn-hud-cur-icon'}));
      const plus=this.imageButton('currency.plus',`Bổ sung ${row.label}: chưa mở`,null,row.plus,1,{className:'m83-native-unavailable fvn-hud-cur-plus'});plus.disabled=true;
      const view=createNativeCurrency(this.assets,row);this.currencyViews.push({key:row.key,...view});
      this.wallet.append(view.host,plus);
    }
    const payment=this.imageButton('currency.payment','Nạp tiền chưa mở',null,0,(31-this.assets.ui.assets['currency.payment'].height)/2,{className:'m83-native-unavailable fvn-hud-payment'});payment.disabled=true;
    payment.append(element('span','NẠP TIỀN','fvn-themed-pay-lbl'));
    this.wallet.append(payment);
    this.settings=actionButton('Cài đặt',()=>this.showSettings(),{testId:'m8-settings'});
    this.exit=this.imageButton('public.returnSmall','Đăng xuất',()=>{
      if(this.pveRoomController?.interactionLocked)return;
      if(this.state?.play.phase==='room')return this.run(()=>this.client.leaveRoom());
      if(['hall','pve'].includes(this.screen))return this.navigate('lobby');
      return this.run(()=>this.client.logout());
    },719,7,{width:32,height:32,testId:'m8-logout',className:'fvn-hud-circle'});
    this.exit.append(place(assetImage(this.assets.get('public.return'),''),-1,-1,34,34));
    this.header.append(this.characterChrome.host,this.wallet);
    this.isleTankBox=place(actionButton('',()=>this.navigate('garage'),{className:'fvn-isle-tank-box',testId:'m83-lobby-avatar',title:'Đổi tank'}),251,0,67,66);
    this.isleTankBox.setAttribute('aria-label','Đổi tank');
    this.isleTankPortrait=element('div',null,'fvn-isle-tank-portrait');
    this.isleTankLevel=element('span',null,'fvn-isle-tank-lv');
    this.isleTankBox.append(this.isleTankPortrait,this.isleTankLevel);
    this.header.append(this.isleTankBox);
    window.fvnMountLobbyEvents?.(this.header,this.stage,{
      onWorldBoss:()=>this.navigate('worldboss'),
      onRanked:()=>{this.hallKind='ranked';return this.navigate('hall');},
      onHall:()=>{this.hallKind='casual';return this.navigate('hall');},
      onShop:()=>this.navigate('shop'),
      onGarage:()=>this.navigate('garage'),
    });
    this.resize();
    this.footer.append(this.art('navigation.backgroundLarge',341,0),this.art('navigation.backgroundXL',-15,1),this.art('navigation.background',512,0));
    for(const x of [610,643,680])this.footer.append(this.art('chrome.settingBackground',x,3, {width:38,height:39}));
    this.footer.append(this.art('public.returnBackground',713,1));
    const shop=this.imageButton('navigation.shop','Cửa hàng',()=>this.navigate('shop'),78,3,{width:96,height:40,testId:'m8-nav-shop',className:'fvn-dock-btn is-shop'});
    const shopLabel=this.assets.get('navigation.shopLabel');shop.dataset.screen='shop';
    shop.append(place(assetImage(shopLabel,''),(96-shopLabel.width)/2,(40-shopLabel.height)/2,shopLabel.width,shopLabel.height));
    this.footer.append(shop);
    // The other five are whole pictures (tools/lobby_dock); placed by .fvn-dock-btn.is-art in ui_polish.css.
    for(const [index,[screen,label,testId]] of [['military','Quân hàm','m8-nav-military'],['crystals','Tinh thể','m8-nav-crystals'],
      ['garage','Tank','m8-nav-garage'],['companions','Trợ thủ','m81314-nav-companions'],['inventory','Túi đồ','m8-nav-inventory']].entries()) {
      const button=this.imageButton('navigation.blue',label,()=>this.navigate(screen),0,0,{testId,className:'fvn-dock-btn is-art'});
      button.dataset.screen=screen;button.style.setProperty('--dock-index',index);
      button.querySelector('img').src=`/login_override/lobby_dock/${screen}.webp?v=1`;
      this.footer.append(button);
    }
    // Godot Community ("Cộng đồng") button + floating 2-circle popup (Hòm thư + Điểm Uy Tín)
    this.socialMenu=element('div',null,'fvn-social-menu');
    this.socialMenu.hidden=true;
    this.socialMenu.setAttribute('role','menu');
    this.socialMenu.setAttribute('aria-label','Cộng đồng');
    this.mailboxButton=actionButton('',()=>{this.closeSocialMenu();this.navigate('mailbox');},{className:'fvn-social-item',testId:'m29-nav-mailbox',title:'Hòm thư'});
    this.mailboxButton.setAttribute('aria-label','Hòm thư');
    this.mailboxButton.append(Object.assign(document.createElement('img'),{src:'./assets_fvn/hud/social_mail.png',alt:''}));
    this.mailboxBadge=element('span','','fvn-social-badge');this.mailboxBadge.hidden=true;
    this.mailboxButton.append(this.mailboxBadge);
    this.reputationButton=actionButton('',()=>{this.closeSocialMenu();window.fvnOpenReputation?.(this.state);},{className:'fvn-social-item',testId:'fvn-nav-reputation',title:'Điểm Uy Tín'});
    this.reputationButton.setAttribute('aria-label','Điểm Uy Tín');
    this.reputationButton.append(Object.assign(document.createElement('img'),{src:'./assets_fvn/hud/social_rep.png',alt:''}));
    this.socialMenu.append(this.mailboxButton,this.reputationButton);
    this.footer.append(this.socialMenu);

    const socialIcon=this.assets.get('chrome.socialIcon');
    this.socialButton=this.imageButton('public.settings','Cộng đồng',e=>{
      e?.stopPropagation?.();
      this.socialMenu.hidden=!this.socialMenu.hidden;
      this.syncSocialBadges();
    },615,10,{width:26,height:26,testId:'fvn-nav-social',className:'fvn-hud-circle'});
    this.socialButton.append(place(assetImage(socialIcon,''),(26-socialIcon.width)/2,(26-socialIcon.height)/2,socialIcon.width,socialIcon.height));
    this.socialBadge=element('span','','fvn-social-badge');this.socialBadge.hidden=true;
    this.socialButton.append(this.socialBadge);
    this.footer.append(this.socialButton);

    const questIcon=this.assets.get('chrome.questIcon');
    const questButton=this.imageButton('public.settings','Nhiệm vụ',()=>{this.closeSocialMenu();window.fvnOpenEvents?.('quest');},649,10,{width:26,height:26,testId:'fvn-nav-quest',className:'fvn-hud-circle'});
    questButton.append(place(assetImage(questIcon,''),(26-questIcon.width)/2,(26-questIcon.height)/2,questIcon.width,questIcon.height));
    this.footer.append(questButton);

    document.addEventListener('pointerdown',e=>{
      if(this.socialMenu&&!this.socialMenu.hidden&&!this.socialMenu.contains(e.target)&&!this.socialButton.contains(e.target))this.closeSocialMenu();
    });
    document.addEventListener('keydown',e=>{if(e.key==='Escape')this.closeSocialMenu();});
    this.settings.textContent='';this.settings.className='m8-button m8-image-button fvn-hud-circle';this.settings.setAttribute('aria-label','Cài đặt');
    this.settings.append(assetImage(this.assets.get('public.settings'),''),place(assetImage(this.assets.get('public.settingsIcon'),''),-2,-2,30,30));
    this.footer.append(place(this.settings,686,10,26,26),this.exit);
    this.bottomBar=element('div',null,'m81-bottom-bar');
    this.bottomBarMiddle=this.art('chrome.bar_02',38,0,{width:923,height:64});this.bottomBarRight=this.art('chrome.bar_03',961,0);
    this.bottomBar.append(this.art('chrome.bar_01',0,0),this.bottomBarMiddle,this.bottomBarRight);this.stage.insertBefore(this.bottomBar,this.footer);this.resize();
  }

  closeSocialMenu(){
    if(this.socialMenu){this.socialMenu.hidden=true;this.syncSocialBadges();}
  }
  syncSocialBadges(){
    const unread=Number(this.state?.mailbox?.unread)||0,text=unread>99?'99+':String(unread),open=this.socialMenu&&!this.socialMenu.hidden;
    if(this.mailboxBadge){setText(this.mailboxBadge,text);this.mailboxBadge.hidden=!unread;}
    if(this.socialBadge){setText(this.socialBadge,text);this.socialBadge.hidden=!unread||open;}
    if(this.mailboxButton)this.mailboxButton.title=unread?`Hòm thư (${text} chưa đọc)`:'Hòm thư';
  }
  async navigate(screen) {
    this.closeSocialMenu();
    if(!this.loaded)return;
    if(this.state?.play.phase==='room'&&this.pveRoomController?.interactionLocked
        &&screen!=='room'&&this.state?.phase==='ready')return;
    if(screen==='lobby'&&outsideModalScreen(this.screen)&&['hall','pve'].includes(this.underlayScreen)&&this.state?.play.phase==='lobby')screen=this.underlayScreen;
    if(screen==='lobby'&&this.state?.play.phase==='room')screen='room';
    if(this.state?.phase==='ready'&&['room','selecting','loading','scene'].includes(this.state.play.phase)
      &&!['room','selecting','loading'].includes(screen)) {
      if(this.state.play.phase==='room'&&['garage','crystals','inventory','shop','profile','military','leaderboard','guild','companions','pve','mailbox'].includes(screen)) {}
      else return;
    }
    if(this.screen===screen)return;
    const previousScreen=this.screen,modal=outsideModalScreen(screen);
    if(this.pveRoomController&&!modal&&screen!=='room'){
      this.pveRoomController.dispose();this.pveRoomController=null;
    }
    if(this.pvePageController&&!modal&&screen!=='pve'){
      this.pvePageController.dispose();this.pvePageController=null;
    }
    // Keep both display containers in place. Moving a live custom SWF element
    // invokes disconnectedCallback even during a synchronous DOM reparent.
    // Swapping the containers' roles preserves the movie and its playback.
    const restoreUnderlay=!modal&&this.underlayScreen===screen&&this.underlay.childNodes.length>0;
    // Preserve the live chapter controller together with its DOM. Rebuilding
    // it on every companion/shop close would lose the selected chapter and
    // leave stale buttons attached to an already-disposed controller.
    if(modal&&previousScreen==='pve'){
      this.pvePageController=this.controller;this.controller=null;
    }
    this.controller?.dispose();this.controller=null;this.draftView?.dispose();this.draftView=null;this.loadingView?.dispose();this.loadingView=null;this.selectionInfo?.dispose();this.selectionInfo=null;this.selectionExtras?.dispose();this.selectionExtras=null;this.clearSelectionCaches();this.createShade=null;this.createConfirm=null;this.findShade=null;
    if(modal&&['lobby','hall','room','pve'].includes(previousScreen)){
      this.modalReturnFocus=document.activeElement;
      this.underlayStage=outsideStageSize(previousScreen);this.underlayScreen=previousScreen;
      [this.content,this.underlay]=[this.underlay,this.content];
    }else if(!modal){
      if(restoreUnderlay){
        this.content.replaceChildren();
        [this.content,this.underlay]=[this.underlay,this.content];
      }else this.underlay.replaceChildren();
      this.underlayStage=null;this.underlayScreen=null;
    }
    this.content.className='m8-content';this.content.hidden=false;this.content.inert=false;
    this.underlay.className='m83-underlay';this.underlay.inert=true;
    this.underlay.hidden=!modal||!this.underlayScreen;this.modalShade.hidden=!modal;
    this.host.dataset.modalOutside=String(modal);
    this.screen=screen;this.menuAudio.setScreen(screen,this.state?.play?.phase);this.dialogStage=null;this.resize();this.lastKey='';const token=++this.screenToken;
    this.host.dataset.screen=screen;if(!restoreUnderlay)this.content.replaceChildren();
    this.updateChrome(screen);
    this.updateLowGfxBanner();
    if(screen==='login')this.buildLogin();
    if(screen==='lobby'&&!restoreUnderlay)this.buildLobby();
    if(screen==='hall'&&!restoreUnderlay)this.buildHall();
    if(screen==='room'&&!restoreUnderlay)this.buildRoom();
    if(screen==='selecting')this.buildSelection();
    if(screen==='loading')this.buildLoading();
    try {
      if(screen==='garage'||screen==='crystals') {
        const module=await import(screen==='garage'?'./m8_garage.js':'./m8_crystals.js');
        if(this.screenToken!==token)return;
        const Constructor=screen==='garage'?module.M8Garage:module.M8Crystals;
        this.controller=new Constructor({host:this.content,client:this.client,
          catalog:screen==='garage'?this.assets.garage:this.assets.crystals,assets:this.assets,run:this.run,onClose:()=>this.navigate('lobby'),onLevelUp:()=>this.menuAudio.effect('levelUp'),onOpenShop:itemId=>this.openMaterialShop(itemId),onStageSize:size=>{this.dialogStage=size;this.resize();}});
      } else if(screen==='companions'||screen==='pve'){
        const Constructor=screen==='pve'?M81314Pve:(await import('./m81314_companions.js')).M81314Companions;
        if(this.screenToken!==token)return;
        if(screen==='pve'&&restoreUnderlay&&this.pvePageController){
          this.controller=this.pvePageController;this.pvePageController=null;
        }else this.controller=new Constructor({host:this.content,client:this.client,assets:this.assets,
          catalog:this.assets.pve,run:this.run,onClose:()=>this.navigate('lobby')});
      } else if(screen==='mailbox'){
        const {M81329Mailbox}=await import('./m81329_mail_ui.js');if(this.screenToken!==token)return;
        this.controller=new M81329Mailbox({host:this.content,client:this.client,assets:this.assets,onClose:()=>this.navigate('lobby')});
      } else if(screen==='worldboss'){
        this.controller=new M81330WorldBoss({host:this.content,client:this.client,assets:this.assets,run:this.run,
          onClose:()=>this.navigate('lobby'),onInventory:()=>this.navigate('inventory')});
      } else if(['inventory','shop','profile','military','leaderboard','guild'].includes(screen)) {
        const {M8AccountUI}=await import('./m8_account_ui.js');if(this.screenToken!==token)return;
        const accountReturn=previousScreen==='worldboss'?'worldboss':'lobby';
        const profileIdentity=screen==='profile'?this.pendingProfileIdentity||null:null;
        if(screen==='profile')this.pendingProfileIdentity=null;
        const initialShopTarget=screen==='shop'?this.pendingShopTarget||null:null;
        if(screen==='shop')this.pendingShopTarget=null;
        this.controller=new M8AccountUI({host:this.content,client:this.client,catalog:this.assets.account,
          assets:this.assets,run:this.run,section:screen,profileIdentity,initialShopTarget,onClose:()=>this.navigate(accountReturn),onNavigate:target=>this.navigate(target),onSection:section=>{this.screen=section;this.menuAudio.setScreen(section,this.state?.play?.phase);this.host.dataset.screen=section;this.resize();this.updateChrome(section);}});
      }
    } catch(error){if(token===this.screenToken)this.content.append(note(error.message,'error'));}
    if(this.state)this.renderCurrent();
    if(restoreUnderlay&&this.modalReturnFocus?.isConnected)this.modalReturnFocus.focus();
    if(!modal)this.modalReturnFocus=null;
  }
  openMaterialShop(itemId=0,shopType='normal:5'){
    if(itemId&&typeof itemId==='object'){
      this.pendingShopTarget={shopType:itemId.shopType||shopType,focusItemId:Number(itemId.focusItemId||itemId.itemId||0)};
    }else{
      this.pendingShopTarget={shopType,focusItemId:Number(itemId)||0};
    }
    this.navigate('shop');
  }
  openPlayerProfile(identity){
    const target=identity!=null&&String(identity).trim()?String(identity).trim():null;
    if(this.screen==='profile'&&this.controller&&!this.controller.disposed){
      this.controller.confirmation=null;
      this.controller.profileIdentity=target||this.controller.identity;
      this.controller.fields.profileIdentity=this.controller.profileIdentity;
      delete this.controller.cache.profile;
      this.controller.profileQueryOpen=false;
      this.controller.loadSection();
      return;
    }
    this.pendingProfileIdentity=target;
    this.navigate('profile');
  }
  updateChrome(screen){
    const modal=outsideModalScreen(screen),chromeScreen=modal?this.underlayScreen:screen;
    this.header.hidden=chromeScreen!=='lobby';this.header.inert=modal;
    window.fvnSetLobbyChromeVisible?.(chromeScreen==='lobby',modal);
    // RoomFrame.PVE uses the same native bottom toolbar coordinates as PK.
    // Only the chapter/lobby view retains the wide outside bottom dock.
    this.footer.hidden=!['lobby','hall','room','pve'].includes(chromeScreen);this.footer.inert=modal||!!this.pveRoomController?.interactionLocked;
    if(this.exit){const label=chromeScreen==='room'?'Rời phòng':['hall','pve'].includes(chromeScreen)?'Về sảnh':'Đăng xuất';this.exit.setAttribute('aria-label',label);this.exit.title=label;}
    if(this.bottomBar)this.bottomBar.hidden=this.footer.hidden||!['lobby','pve'].includes(chromeScreen);
    this.back.hidden=['hall','garage','inventory','military','crystals','guild','shop','profile','leaderboard'].includes(screen)||!['garage','crystals','inventory','shop','profile','military','leaderboard','guild','hall'].includes(screen);
    for(const node of this.footer.children)node.classList.toggle('selected',node.dataset.screen===screen);
  }
  update(state) {
    if(!state)return;const previous=this.state;this.state=state;
    if(state.multiplayer?.queue?.active)preloadDraftArt();
    if(this.settingsScope&&(this.settingsScope.generation!==this.client.generation
        ||this.settingsScope.accountId!==state.accountId||state.phase!=='ready'
        ||this.settingsScope.phase!==state.play.phase))this.closeSettings?.(false);
    this.settingsController?.update(state);
    this.roomInvitations.update();
    this.rankAcceptModal?.update();
    if(!this.loaded)return;
    const phase=state.play.phase;
    const inBattle=phase==='scene'&&state.phase==='ready';
    this.host.hidden=inBattle;this.assets.setEnabled(!inBattle);this.menuAudio.setActive(!inBattle);
    document.body.dataset.m8Battle=inBattle?'true':'false';
    if(state.phase==='ready') {
      if(['room','selecting','loading'].includes(phase)&&phase!==previous?.play.phase)this.navigate(phase);
      else if(['login','boot'].includes(this.screen))this.navigate(phase==='lobby'?'lobby':phase);
      else if(phase==='lobby'&&previous?.play.phase!=='lobby')this.navigate(isWorldBossScene(previous?.play.scene)?'worldboss':'lobby');
    } else if(['idle','error','disconnected','queued'].includes(state.phase)&&!state.stages.web)this.navigate('login');
    const clock=this.client.lastClock,nativeSeconds=clock?clock.packet.serverTimeSeconds+Math.max(0,performance.now()-clock.receivedAt)/1000:null;
    this.characterChrome.update(state.meta.character,nativeSeconds);
    for(const view of this.currencyViews)view.update(state.meta.character.currency?.[view.key]||0);
    if(this.mailboxButton){this.mailboxButton.disabled=state.phase!=='ready'||!!state.play.busy;this.syncSocialBadges();}
    setText(this.status,state.phase==='ready'?'':(state.message||''));
    this.status.hidden=!this.status.textContent;
    const errTxt=String(state.play.error||'').trim();
    if(!errTxt){
      this._lastPlayError='';this._playErrorDismissed=false;
      if(this._playErrorTimer){clearTimeout(this._playErrorTimer);this._playErrorTimer=0;}
      setText(this.error,'');this.error.hidden=true;
    }else if(errTxt!==this._lastPlayError){
      this._lastPlayError=errTxt;this._playErrorDismissed=false;
      setText(this.error,errTxt);this.error.hidden=false;
      if(this._playErrorTimer)clearTimeout(this._playErrorTimer);
      this._playErrorTimer=setTimeout(()=>{
        this._playErrorDismissed=true;this.error.hidden=true;this._playErrorTimer=0;
        try{if(this.client?.state?.play&&this.client.state.play.error===errTxt)this.client.state.play.error='';}catch{}
      },3500);
    }else{
      setText(this.error,errTxt);
      this.error.hidden=this._playErrorDismissed;
    }
    this.exit.disabled=busyPhases.has(state.phase);
    this.renderCurrent();
  }
  renderCurrent() {
    const s=this.state;if(!s)return;
    this.controller?.update(s);
    if(this.underlayScreen==='pve')this.pvePageController?.update(s);
    if(this.underlayScreen==='lobby')this.updateLobby();
    if(this.underlayScreen==='room')this.updateRoom();
    if(this.screen==='login') {
      const queued=s.phase==='queued'&&!!s.loginQueue;
      const busy=busyPhases.has(s.phase)||queued;
      if(this.loginQueueBox){
        this.loginQueueBox.hidden=!queued;
        if(queued){
          if(this.loginFormEl)this.loginFormEl.hidden=true;
          if(this.regFormEl)this.regFormEl.hidden=true;
          const q=s.loginQueue;
          setText(this.loginQueuePos,`#${q.position} / ${q.queueLength}`);
          setText(this.loginQueueOnline,`${q.onlineCount} / ${q.maxOnline}`);
          setText(this.loginQueueMsg,s.message||'Máy chủ đang đầy. Tự động vào game ngay khi có chỗ trống…');
        }else if(this.loginFormEl&&this.regFormEl&&this.loginFormEl.hidden&&this.regFormEl.hidden){
          this.loginFormEl.hidden=false;
        }
      }
      this.loginButton.disabled=busy;this.loginUser.disabled=busy;this.loginPassword.disabled=busy;
      if(this.loginPwToggle)this.loginPwToggle.disabled=busy;
      if(this.loginRegToggle)this.loginRegToggle.disabled=busy;
      setText(this.loginButton,busy?'Đang đăng nhập…':'Đăng nhập');
      if(this.loginStatusPill&&this.loginStatusText){
        const isErr=s.phase==='error'||s.phase==='disconnected';
        const tone=busy?'busy':(isErr?'error':'ready');
        const label=queued?`Đang xếp hàng #${s.loginQueue?.position||1}`:(busy?'Đang kết nối':(isErr?'Mất kết nối':'Máy chủ sẵn sàng'));
        this.loginStatusPill.dataset.tone=tone;
        setText(this.loginStatusText,label);
      }
      if(this.loginErrorMsg){
        const errText=this.loginLocalError||(s.play?.error)||(s.phase==='error'||s.phase==='disconnected'?s.message:'')||'';
        setText(this.loginErrorMsg,busy?'':errText);
      }
      return;
    }
    if(this.screen==='lobby')this.updateLobby();
    if(this.screen==='hall')this.updateHall();
    if(this.screen==='room')this.updateRoom();
    if(this.screen==='selecting')this.updateSelection();
    if(this.screen==='loading')this.updateLoading();
    this.syncPveRoomLock();
  }
  syncPveRoomLock(){
    const locked=!!this.pveRoomController?.interactionLocked;
    if(this.footer)this.footer.inert=outsideModalScreen(this.screen)||locked;
    if(this.exit)this.exit.disabled=busyPhases.has(this.state?.phase)||locked;
  }
  buildLogin() {
    this.loginLocalError='';
    const root=element('div',null,'fvn-login-root');
    const bg=element('div',null,'fvn-login-bg');
    const overlay=element('div',null,'fvn-login-overlay');
    const canvas=element('div',null,'fvn-portal-canvas');
    this.loginPortalCanvas=canvas;

    const logo=Object.assign(document.createElement('img'),{src:'./assets_fvn/dang_nhap/bangbang43-logo.png?v=2',alt:'Bang Bang 43',className:'fvn-portal-logo'});

    const statusPill=element('div',null,'fvn-portal-status');statusPill.dataset.tone='ready';
    const statusDot=element('span',null,'fvn-status-dot');
    const statusText=element('span','Máy chủ sẵn sàng');
    statusPill.append(statusDot,statusText);
    this.loginStatusPill=statusPill;this.loginStatusText=statusText;

    const card=element('div',null,'fvn-portal-card');
    const cardFrame=element('div',null,'fvn-cyber-frame');
    const cornerTL=element('span',null,'fvn-corner tl');
    const cornerTR=element('span',null,'fvn-corner tr');
    const cornerBL=element('span',null,'fvn-corner bl');
    const cornerBR=element('span',null,'fvn-corner br');
    cardFrame.append(cornerTL,cornerTR,cornerBL,cornerBR);

    const makeField=(labelText,inputEl,withToggle=false,iconKind='')=>{
      const grp=element('div',null,'fvn-input-group');
      const lbl=element('label',labelText,'fvn-input-label');
      const wrap=element('div',null,`fvn-input-wrap${withToggle?' has-toggle':''}${iconKind?' has-icon':''}`);
      if(iconKind){
        const ic=element('span',null,`fvn-input-icon is-${iconKind}`);
        ic.setAttribute('aria-hidden','true');
        wrap.append(ic);
      }
      wrap.append(inputEl);
      let toggleBtn=null;
      if(withToggle){
        toggleBtn=Object.assign(document.createElement('button'),{type:'button',className:'fvn-pw-toggle',textContent:'Hiện'});
        toggleBtn.onclick=()=>{
          const hidden=inputEl.type==='password';
          inputEl.type=hidden?'text':'password';
          toggleBtn.textContent=hidden?'Ẩn':'Hiện';
        };
        wrap.append(toggleBtn);
      }
      grp.append(lbl,wrap);
      return {grp,toggleBtn};
    };

    // Login Form
    const loginForm=element('form',null,'fvn-portal-form');loginForm.noValidate=true;
    let savedUser='';try{savedUser=localStorage.getItem('fvn_remember_user')||'';}catch{}
    this.loginUser=textInput(savedUser,{placeholder:'Nhập tên tài khoản',maxLength:64});
    this.loginUser.autocomplete='username';this.loginUser.required=true;this.loginUser.dataset.testid='m8-username';
    this.loginPassword=textInput('',{placeholder:'Nhập mật khẩu',type:'password',maxLength:256});
    this.loginPassword.autocomplete='current-password';this.loginPassword.required=true;this.loginPassword.dataset.testid='m8-password';
    const userF=makeField('Tên tài khoản',this.loginUser,false,'user');
    const passF=makeField('Mật khẩu',this.loginPassword,true,'lock');
    this.loginPwToggle=passF.toggleBtn;

    const clearLocalErr=()=>{if(this.loginLocalError){this.loginLocalError='';setText(this.loginErrorMsg,'');}};
    this.loginUser.addEventListener('input',clearLocalErr);
    this.loginPassword.addEventListener('input',clearLocalErr);

    const rememberLabel=element('label',null,'fvn-remember-row');
    const rememberBox=Object.assign(document.createElement('input'),{type:'checkbox',checked:!!savedUser});
    rememberLabel.append(rememberBox,element('span','Ghi nhớ tên tài khoản'));

    this.loginButton=actionButton('Đăng nhập',null,{className:'fvn-btn-primary',testId:'m8-login'});
    this.loginButton.type='submit';
    this.loginErrorMsg=element('div','','fvn-form-msg');this.loginErrorMsg.setAttribute('role','alert');
    const loginDivider=element('div','Chưa có tài khoản?','fvn-divider');
    this.loginRegToggle=actionButton('Đăng ký',null,{className:'fvn-btn-secondary'});this.loginRegToggle.type='button';

    const socialDivider=element('div','','fvn-social-divider');
    const socialRow=element('div',null,'fvn-social-row');
    const makeSocial=(kind,label,href,svgPath)=>{
      const a=document.createElement('a');
      a.className=`fvn-social-btn is-${kind}`;
      a.href=href;a.target='_blank';a.rel='noopener noreferrer';
      a.dataset.testid=`m8-social-${kind}`;
      a.innerHTML=`<span class="fvn-social-ic" aria-hidden="true">${svgPath}</span><span>${label}</span>`;
      return a;
    };
    const discordSvg='<svg viewBox="0 0 24 24" width="20" height="20" fill="currentColor"><path d="M20.32 4.37a19.8 19.8 0 0 0-4.89-1.52.07.07 0 0 0-.08.04c-.21.37-.44.86-.61 1.24a18.27 18.27 0 0 0-5.48 0 12.64 12.64 0 0 0-.62-1.24.08.08 0 0 0-.08-.04 19.74 19.74 0 0 0-4.88 1.52.07.07 0 0 0-.03.03C.53 9.05-.32 13.58.1 18.06a.08.08 0 0 0 .03.06 19.9 19.9 0 0 0 5.99 3.03.08.08 0 0 0 .08-.03c.46-.63.87-1.3 1.22-2a.08.08 0 0 0-.04-.11 13.11 13.11 0 0 1-1.87-.9.08.08 0 0 1-.01-.13c.13-.09.25-.19.37-.29a.07.07 0 0 1 .08-.01c3.93 1.79 8.18 1.79 12.06 0a.07.07 0 0 1 .08.01c.12.1.25.2.37.29a.08.08 0 0 1-.01.13c-.6.35-1.22.65-1.87.9a.08.08 0 0 0-.04.11c.36.7.77 1.37 1.22 2a.08.08 0 0 0 .08.03 19.83 19.83 0 0 0 6-3.03.08.08 0 0 0 .03-.06c.5-5.18-.84-9.68-3.55-13.66a.06.06 0 0 0-.03-.03zM8.02 15.33c-1.18 0-2.16-1.08-2.16-2.42 0-1.33.96-2.42 2.16-2.42 1.21 0 2.18 1.1 2.16 2.42 0 1.34-.96 2.42-2.16 2.42zm7.97 0c-1.18 0-2.16-1.08-2.16-2.42 0-1.33.96-2.42 2.16-2.42 1.21 0 2.18 1.1 2.16 2.42 0 1.34-.95 2.42-2.16 2.42z"/></svg>';
    const fbSvg='<svg viewBox="0 0 24 24" width="20" height="20" fill="currentColor"><path d="M12 2.04c-5.5 0-10 4.49-10 10.02 0 5 3.66 9.15 8.44 9.9v-7H7.9v-2.9h2.54V9.85c0-2.51 1.49-3.89 3.78-3.89 1.09 0 2.24.19 2.24.19v2.47h-1.26c-1.24 0-1.63.77-1.63 1.56v1.88h2.78l-.45 2.9h-2.33v7a10 10 0 0 0 8.44-9.9c0-5.53-4.5-10.02-10-10.02z"/></svg>';
    socialRow.append(
      makeSocial('discord','Discord','https://discord.gg/4USNuXh5R',discordSvg),
      makeSocial('fanpage','Fanpage','https://www.facebook.com/profile.php?id=61597325213662',fbSvg)
    );

    loginForm.append(
      element('div','CHÀO MỪNG BBer!','fvn-eyebrow'),
      element('h1','ĐĂNG NHẬP','fvn-card-title'),
      element('p','Cùng trở lại đấu trường Bang Bang 43.','fvn-card-sub'),
      userF.grp,passF.grp,rememberLabel,this.loginButton,this.loginErrorMsg,loginDivider,this.loginRegToggle,socialDivider,socialRow
    );

    loginForm.onsubmit=event=>{
      event.preventDefault();
      const username=this.loginUser.value.trim(),password=this.loginPassword.value;
      if(!username||!password){
        this.loginLocalError='Nhập tài khoản và mật khẩu.';
        setText(this.loginErrorMsg,this.loginLocalError);
        (!username?this.loginUser:this.loginPassword).focus();
        return;
      }
      this.loginLocalError='';setText(this.loginErrorMsg,'');
      try{if(rememberBox.checked)localStorage.setItem('fvn_remember_user',username);else localStorage.removeItem('fvn_remember_user');}catch{}
      this.loginPassword.value='';this.loginPassword.type='password';
      if(this.loginPwToggle)this.loginPwToggle.textContent='Hiện';
      this.run(()=>this.client.login(username,password));
    };

    // Register Form (Username + Password + Confirm + Optional Email — no phone field)
    const regForm=element('form',null,'fvn-portal-form');regForm.hidden=true;regForm.noValidate=true;
    const regUser=textInput('',{placeholder:'Từ 3 đến 32 ký tự (không dấu cách)',maxLength:32});
    regUser.autocomplete='username';regUser.dataset.testid='m8-reg-username';
    const regPass=textInput('',{placeholder:'Tối thiểu 6 ký tự',type:'password',maxLength:128});
    regPass.autocomplete='new-password';regPass.dataset.testid='m8-reg-password';
    const regAgain=textInput('',{placeholder:'Nhập lại mật khẩu vừa chọn',type:'password',maxLength:128});
    regAgain.autocomplete='new-password';regAgain.dataset.testid='m8-reg-confirm';
    const regMail=textInput('',{placeholder:'Email (bắt buộc)',maxLength:254});
    regMail.type='email';regMail.autocomplete='email';regMail.dataset.testid='m8-reg-email';
    regMail.required=true;
    regMail.name='email';
    regMail.setAttribute('aria-label','Email');
    const regPhone=textInput('',{placeholder:'Số điện thoại VN (bắt buộc)',type:'tel',maxLength:20});
    regPhone.name='phone';
    regPhone.type='tel';
    regPhone.inputMode='tel';
    regPhone.autocomplete='tel';
    regPhone.required=true;
    regPhone.dataset.testid='m8-reg-phone';
    regPhone.setAttribute('aria-label','Số điện thoại di động Việt Nam');
    const regMsg=element('div','Dùng số di động dạng 0912345678 hoặc +84912345678.','fvn-form-msg is-hint');
    regMsg.setAttribute('role','status');
    const regSubmit=actionButton('Tạo tài khoản',null,{className:'fvn-btn-primary',testId:'m8-reg-submit'});regSubmit.type='submit';
    const regDivider=element('div','Đã có tài khoản?','fvn-divider');
    const regBack=actionButton('Đăng nhập',null,{className:'fvn-btn-secondary'});regBack.type='button';

    regForm.append(
      element('div','CHÀO MỪNG BBer!','fvn-eyebrow'),
      element('h1','ĐĂNG KÝ','fvn-card-title'),
      makeField('Tên tài khoản',regUser,false,'user').grp,
      makeField('Mật khẩu',regPass,true,'lock').grp,
      makeField('Nhập lại mật khẩu',regAgain,true,'lock').grp,
      makeField('Email',regMail,false,'email').grp,
      makeField('Số điện thoại Việt Nam',regPhone,false,'phone').grp,
      regMsg,regSubmit,regDivider,regBack
    );

    const setRegisterMode=open=>{
      card.classList.toggle('is-register',open);
      loginForm.hidden=open;regForm.hidden=!open;
      if(open){regMsg.className='fvn-form-msg is-hint';setText(regMsg,'Dùng số di động dạng 0912345678 hoặc +84912345678.');regUser.focus();}
      else{regPass.value='';regAgain.value='';(this.loginUser.value?this.loginPassword:this.loginUser).focus();}
    };
    this.loginRegToggle.onclick=()=>setRegisterMode(true);
    regBack.onclick=()=>setRegisterMode(false);
    regForm.onsubmit=async event=>{
      event.preventDefault();
      const u=regUser.value.trim(),p=regPass.value,a=regAgain.value,em=regMail.value.trim();
      const fail=msg=>{regMsg.className='fvn-form-msg';setText(regMsg,msg);};
      if(u.length<3||u.length>32||/\s/.test(u))return fail('Tên tài khoản từ 3 đến 32 ký tự, không có dấu cách.');
      if(p.length<6)return fail('Mật khẩu tối thiểu 6 ký tự.');
      if(p!==a)return fail('Mật khẩu nhập lại không khớp.');
      const phone=regPhone.value.trim().replace(/[ .-]/g,'');
      if(!em){regMail.focus();return fail('Vui lòng nhập email.');}
      const [local,domain]=em.split('@');
      if(!regMail.validity.valid||!domain?.includes('.')||domain.endsWith('.')||
         local.length>64||local.startsWith('.')||local.endsWith('.')||local.includes('..')){
        regMail.focus();return fail('Địa chỉ email không hợp lệ.');
      }
      if(!phone){regPhone.focus();return fail('Vui lòng nhập số điện thoại.');}
      if(!/^(?:0|\+84)[35789][0-9]{8}$/.test(phone)){
        regPhone.focus();return fail('Số di động Việt Nam không hợp lệ. Ví dụ 0912345678.');
      }
      regSubmit.disabled=true;setText(regSubmit,'Đang tạo tài khoản…');
      try{
        const res=await fetch('/api/register',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({username:u,password:p,email:em,phone})});
        if(res.status===404){fail('Đăng ký hiện chưa mở trên máy chủ cục bộ.');}
        else{
          const data=await res.json().catch(()=>({}));
          if(res.ok&&data.success){
            regMsg.className='fvn-form-msg is-hint';
            setText(regMsg,'Tạo tài khoản thành công! Đang đăng nhập…');
            try{localStorage.setItem('fvn_remember_user',u);}catch{}
            this.loginUser.value=u;
            regPass.value='';regAgain.value='';regMail.value='';regPhone.value='';
            setRegisterMode(false);
            this.loginLocalError='';setText(this.loginErrorMsg,'');
            this.run(()=>this.client.login(u,p));
          }
          else fail(data.message||'Không thể tạo tài khoản.');
        }
      }catch{fail('Không thể kết nối máy chủ. Vui lòng thử lại.');}
      finally{regSubmit.disabled=false;setText(regSubmit,'Tạo tài khoản');}
    };

    // Login Queue Overlay Card (shown automatically when server reaches maxOnline)
    this.loginFormEl=loginForm;
    this.regFormEl=regForm;
    const queueBox=element('div',null,'fvn-queue-box');queueBox.hidden=true;queueBox.dataset.testid='m8-login-queue';
    const qSpinner=element('div',null,'fvn-queue-spinner');
    const qTitle=element('h2','MÁY CHỦ ĐANG ĐẦY','fvn-queue-title');
    const qMsg=element('p','Bạn đang trong hàng chờ tự động vào game…','fvn-queue-msg');
    const qMetrics=element('div',null,'fvn-queue-metrics');
    const qPosVal=element('strong','#1 / 1','fvn-queue-val');
    const qOnlineVal=element('strong','0 / 0','fvn-queue-val');
    const qMetric1=element('div',null,'fvn-queue-metric');
    qMetric1.append(element('span','Vị trí hàng chờ','fvn-queue-lbl'),qPosVal);
    const qMetric2=element('div',null,'fvn-queue-metric');
    qMetric2.append(element('span','Đang trực tuyến','fvn-queue-lbl'),qOnlineVal);
    qMetrics.append(qMetric1,qMetric2);
    const qHint=element('div','Tự động vào game ngay khi có người thoát. Không cần bấm lại!','fvn-queue-hint');
    const qCancel=actionButton('Hủy hàng chờ',()=>this.client.cancelLoginQueue(),{className:'fvn-btn-secondary',testId:'m8-queue-cancel'});
    queueBox.append(qSpinner,qTitle,qMsg,qMetrics,qHint,qCancel);
    this.loginQueueBox=queueBox;
    this.loginQueuePos=qPosVal;
    this.loginQueueOnline=qOnlineVal;
    this.loginQueueMsg=qMsg;

    card.append(cardFrame,loginForm,regForm,queueBox);
    canvas.append(logo,statusPill,card);
    root.append(bg,overlay,canvas);
    this.content.append(root);
    this.resize();
  }
  buildLobby() {
    this.lobbyKey='';
    const I='./assets_fvn/island';
    const islandBg=Object.assign(document.createElement('img'),{src:`${I}/main_bk.png`,alt:'',className:'fvn-island-bg'});
    place(islandBg,0,0,1000,600);
    this.content.append(islandBg);

    const makeBuilding=({id,x,y,w,h,base,over,icon,iconOver,iconPos,iconOverPos,title,testId,onClick})=>{
      const btn=place(actionButton('',onClick,{className:'fvn-isle-part',testId:testId||'',title}),x,y,w,h);
      if(id)btn.dataset.building=id;
      btn.setAttribute('aria-label',title);
      if(base)btn.append(Object.assign(document.createElement('img'),{src:`${I}/${base}.png`,alt:'',className:'fvn-isle-art is-base'}));
      if(over)btn.append(Object.assign(document.createElement('img'),{src:`${I}/${over}.png`,alt:'',className:'fvn-isle-art is-over'}));
      if(icon&&iconPos){
        const ic=Object.assign(document.createElement('img'),{src:`${I}/${icon}.png`,alt:'',className:'fvn-isle-word is-base'});
        place(ic,iconPos[0],iconPos[1]);btn.append(ic);
      }
      if(iconOver&&iconOverPos){
        const icO=Object.assign(document.createElement('img'),{src:`${I}/${iconOver}.png`,alt:'',className:'fvn-isle-word is-over'});
        place(icO,iconOverPos[0],iconOverPos[1]);btn.append(icO);
      }
      return btn;
    };

    // Exact Godot LegacyLobby.PARTS coordinates & hover overlays (1000x600 island stage)
    this.content.append(
      makeBuilding({id:'arena',x:437,y:142,w:200,h:180,base:'build_gameroom',over:'build_gameroom_over',icon:'icon_pvp_t',iconOver:'word_pvp_over_t',iconPos:[-50,25],iconOverPos:[-60,21],title:'Đấu Trường (PK)',testId:'m8-pvp',onClick:()=>{this.hallKind='normal';return this.navigate('hall');}}),
      makeBuilding({id:'rank',x:173,y:52,w:100,h:150,base:'',over:'build_rank_over',icon:'icon_rank_t',iconOver:'word_rank_over_t',iconPos:[-60,30],iconOverPos:[-70,26],title:'Bảng Anh Hùng',testId:'m81-leaderboard',onClick:()=>this.navigate('leaderboard')}),
      makeBuilding({id:'shop',x:486,y:348,w:150,h:150,base:'build_shop',over:'build_shop_over',icon:'icon_shop_t',iconOver:'word_shop_over_t',iconPos:[-15,0],iconOverPos:[-19,-4],title:'Cửa Hàng (Shop)',onClick:()=>this.navigate('shop')}),
      makeBuilding({id:'guild',x:166,y:254,w:160,h:170,base:'',over:'build_troop_over',icon:'icon_corps_t',iconOver:'word_corps_over_t',iconPos:[-20,30],iconOverPos:[-24,26],title:'Bang Hội (Guild)',testId:'m8-nav-guild',onClick:()=>this.navigate('guild')}),
      makeBuilding({id:'pve',x:673,y:331,w:220,h:200,base:'build_fb',over:'build_fb_over',icon:'icon_fbfight_t',iconOver:'word_fbfight_over_t',iconPos:[5,10],iconOverPos:[1,6],title:'Phụ Bản (PvE)',testId:'m81314-nav-pve',onClick:()=>this.navigate('pve')}),
      makeBuilding({id:'events',x:696,y:90,w:250,h:200,base:'build_merrygoround',over:'build_merrygoround_over',icon:'word_act_center_t',iconOver:'word_act_center_t',iconPos:[100,185],iconOverPos:[100,185],title:'Trung Tâm Hoạt Động (Sự Kiện)',onClick:()=>window.fvnOpenEvents?.('sign')})
    );

    window.fvnMountLobbyEvents?.(this.header,this.stage,{
      onWorldBoss:()=>this.navigate('worldboss'),
      onRanked:()=>{this.hallKind='ranked';return this.navigate('hall');},
      onHall:()=>{this.hallKind='casual';return this.navigate('hall');},
      onShop:()=>this.navigate('shop'),
      onGarage:()=>this.navigate('garage'),
    });
    this.resize();
  }
  updateLobby() {
    window.fvnSyncLobbyState?.(this.state);
    const tank=selectedPrimaryTank(this.state.meta),key=JSON.stringify(tank);
    if(this.lobbyKey===key)return;this.lobbyKey=key;
    if(this.isleTankPortrait){
      this.isleTankPortrait.firstChild?.dispose?.();
      this.isleTankPortrait.replaceChildren(this.assets.portraitForTank(tank,{size:60,animate:true,haloBehindBody:true}));
    }
    if(this.isleTankBox)this.isleTankBox.title=`${this.assets.tankName(tank?.tankId)} (LV.${tank?.level||1}) · Nhấn để đổi tank`;
    const level=this.assets.get(`chrome.tankLevel${Math.min(11,tank?.level||1)}`);
    if(this.isleTankLevel)this.isleTankLevel.replaceChildren(...(level?[assetImage(level,`LV.${tank?.level||1}`)]:[]));
  }
  buildHall() {return buildNativeHall(this);}
  showCreateRoom() {
    if(this.createShade||this.state?.play.busy||this.state?.multiplayer?.queue.active)return;
    const shade=place(element('div',null,'m81-create-shade'),0,0,1018,618);this.createShade=shade;
    for(const child of this.content.children)child.inert=true;
    const close=()=>{if(this.state?.play.busy)return;shade.remove();this.createShade=null;for(const child of this.content.children)child.inert=false;this.createButton.focus();};
    const panel=createNativePanel({assets:{...this.assets.ui.assets,...this.assets.panels.assets},width:440,height:270,kind:'box1',state:'CONFIRM',
      close:{asset:'public.close',x:388,y:15,label:'Đóng'},onClose:close});
    place(panel.root,289,174,440,270);shade.append(panel.root);shade.setAttribute('role','dialog');shade.setAttribute('aria-modal','true');shade.setAttribute('aria-label','Tạo đội');
    const title=this.assets.get('hall.title_createroom_t');panel.content.append(place(assetImage(title,''),(440-title.width)/2,19));
    const setup=this.state.play.setup;
    this.pkMapSelect=selectInput(PK_MAPS.map(map=>({value:map.mode,label:`${map.group} · ${map.name}`})),isPKMode(setup?.mode)?setup.mode:'pk_robo');
    this.pkMapSelect.dataset.testid='m89-pk-map';
    const form=place(element('div',null,'m81-create-form m811-create-form m81337-create-form'),34,68,372,132);
    const modeNote=note('');modeNote.setAttribute('role','status');
    const syncMode=()=>{
      const training=this.pkMapSelect.value==='test_desert';
      setText(modeNote,training?'Phòng luyện tập riêng: 5 mục tiêu đứng yên, hồi sinh sau 5 giây, không giới hạn giờ.'
        :'Tạo phòng đấu PvP giữa người chơi. Bạn có thể đổi bản đồ ngay trong phòng chờ hoặc mời bạn bè tham gia.');
    };
    this.pkMapSelect.addEventListener('change',syncMode);syncMode();
    form.append(field('Chế độ và bản đồ',this.pkMapSelect),modeNote);
    this.createConfirm=actionButton('Tạo phòng',()=>this.run(async()=>{
      const generation=this.client.generation,accountId=this.state.accountId,token=this.screenToken;
      const training=this.pkMapSelect.value==='test_desert';
      const saved=await this.client.saveBotSetup({mode:this.pkMapSelect.value,allies:[],
        enemies:training?[6,6,6,6,6]:[],quanvu_execute_hint:!!this.state.play.setup?.quanvu_execute_hint,
        bot_guild:false,bot_crystals:false,bot_military:false,bot_ai:'legacy',
        bot_ai_allies:'legacy',bot_ai_enemies:'legacy'});
      if(saved===null||generation!==this.client.generation||accountId!==this.state.accountId||token!==this.screenToken||this.createShade!==shade||this.state.phase!=='ready'||this.state.play.phase!=='lobby')return;
      await this.client.createRoom();
    }),{className:'primary',testId:'m8-create-room'});
    this.createConfirm.style.whiteSpace='nowrap';this.createConfirm.style.fontSize='15px';
    panel.content.append(form,place(this.createConfirm,161,210,118,40));
    shade.addEventListener('keydown',event=>{if(event.key==='Escape'){event.stopPropagation();close();}});this.content.append(shade);this.pkMapSelect.focus();
  }
  updateHall() {return updateNativeHall(this);}
  buildRoom() {
    if(this.state?.play.room?.roomType===4){
      this.pveRoomController?.dispose();
      this.pveRoomController=new M81314Pve({host:this.content,client:this.client,assets:this.assets,
        catalog:this.assets.pve,run:this.run,onCompanions:()=>this.navigate('companions'),
        onNavigate:screen=>this.navigate(screen),
        onInteractionLock:()=>this.syncPveRoomLock(),
        onClose:()=>this.run(()=>this.client.leaveRoom())});
      return;
    }
    return buildNativeRoom(this);
  }
  updateRoom() {return this.state?.play.room?.roomType===4?this.pveRoomController?.update(this.state):updateNativeRoom(this);}
  buildSelection() {
    if(rankDraftOf(this.state)){this.draftView=new RankDraftView(this);return;}
    const bg=this.art('selection.background',-8,-8);bg.classList.add('m8-selection-bg');
    this.content.append(bg);
    this.selectionLeft=place(element('div',null,'m8-selection-roster m8-selection-roster-left'),2,36,178,490);
    this.selectionRight=place(element('div',null,'m8-selection-roster m8-selection-roster-right'),820,36,178,490);
    this.selectionClock=place(element('strong','60','m8-selection-clock'),257,23,142,30);
    this.selectionEnemyClock=place(element('strong','60','m8-selection-clock'),604,22,142,30);
    this.selectionAllyArrow=this.art('selection.allyArrow',213,24);
    this.selectionEnemyArrow=this.art('selection.enemyArrow',737,24);
    this.content.append(this.selectionAllyArrow,this.selectionEnemyArrow,this.selectionEnemyClock,
      place(element('strong','Đội bạn','m81-selection-team-label m81-team-ally'),0,1,204,26),place(element('strong','Đối thủ','m81-selection-team-label m81-team-enemy'),796,1,204,26));
    this.selectionCategory=4;this.selectionCategories=[];
    for(const [i,category] of SELECTION_CATEGORIES.entries()){
      const button=this.imageButton('selection.'+category.key+(category.id===4?'Active':''),category.label,()=>{this.selectionCategory=category.id;this.selectionGridKey='';this.selectionGrid.scrollTop=0;this.updateSelection();},234+i*93,59,{testId:'m81-selection-category-'+category.id,className:'m8-sel-cat-btn'});
      this.selectionCategories.push({button,category});this.content.append(button);
    }
    this.selectionSearch=place(textInput('',{placeholder:'Tìm tank…',maxLength:40}),610,61,154,27);
    this.selectionSearch.classList.add('m8-sel-search');
    this.selectionSearch.dataset.testid='m8-selection-search';this.selectionSearch.oninput=()=>{this.selectionGridKey='';this.updateSelection();};
    this.selectionGrid=place(element('div',null,'m8-selection-grid'),238,104,526,296);
    this.selectionWindow=element('div',null,'m8-selection-window');this.selectionGrid.append(this.selectionWindow);
    this.selectionGrid.onscroll=()=>this.renderSelectionTiles();
    this.selectionMap=place(assetImage(this.assets.m3.maps[String(this.state?.flow?.mapId)]?.preview,mapName(this.state?.flow?.mapId)),230,438,152,68);
    this.selectionMap.classList.add('m8-sel-map');
    const mapCover=this.art('selection.mapCover',222,430);mapCover.classList.add('m8-sel-map-cover');
    const battleAttrs=this.art('selection.battleAttributes',392,428);battleAttrs.classList.add('m8-sel-attrs');
    this.content.append(this.selectionMap,mapCover,battleAttrs);
    this.selectionDetail=element('div',null,'sr-only');
    this.confirm=this.imageButton('selection.confirm','Xác nhận',()=>{
      const bp=this.state?.multiplayer?.room?.ban_pick;
      if(bp&&bp.phase==='ban'){
        if(!this.pendingBanTankId||this.state?.play?.busy)return;
        const tid=this.pendingBanTankId;this.pendingBanTankId=0;
        this.run(()=>this.client.banRankedTank(tid));
        return;
      }
      if(this.state?.play?.busy||this.state?.flow?.lockedAccountIds?.includes(this.state?.accountId))return;
      const selTid=Number(this.state?.play?.selection?.selectedTankId||0);
      if(selTid&&this.rankedTeammateLockedSet(this.state).has(selTid))return;
      this.run(()=>this.client.confirmTank());
    },641,442,{testId:'m8-confirm',className:'m8-confirm-btn'});
    this.confirmLabel=place(assetImage(this.assets.ui.assets['selection.confirmed'],''),15,8,106,36);this.confirm.append(this.confirmLabel);
    this.banActionLabel=element('span','CẤM TANK','bb-ban-action-label');this.banActionLabel.hidden=true;this.confirm.append(this.banActionLabel);
    this.skipBanBtn=place(actionButton('∅ KHÔNG CẤM',()=>{
      const bp=this.state?.multiplayer?.room?.ban_pick;
      if(!bp||bp.phase!=='ban'||this.state?.play?.busy)return;
      this.pendingBanTankId=0;
      this.run(()=>this.client.banRankedTank(0));
    },{className:'bb-skip-ban-btn',testId:'m8-skip-ban'}),641,406,136,32);
    this.skipBanBtn.hidden=true;
    this.banPickBar=place(element('section',null,'bb-banpick-bar'),184,2,632,52);
    this.banPickBar.dataset.testid='bb-banpick-bar';
    this.banPickBar.hidden=true;
    this.banPickKey='';this.pendingBanTankId=0;
    this.content.append(this.selectionLeft,this.selectionRight,this.selectionClock,this.selectionSearch,this.selectionGrid,this.selectionDetail,this.confirm,this.skipBanBtn,this.banPickBar,
      place(note('Lựa chọn chỉ dùng cho trận này.'),240,530,350,26));
    this.selectionInfo=createSelectionTankInfo({host:this.content,assets:this.assets});this.selectionTileCleanups=[];
    this.selectionExtras=createSelectionExtras({host:this.content,client:this.client,assets:this.assets,run:this.run});
    this.selectionGridKey='';
    this.selectionTileButtons=new Map();
    this.selectionRosterCards=new Map();
    this.lastKey='';
  }
  rankedTeammateLockedSet(s) {
    const bp=s?.multiplayer?.room?.ban_pick||null;
    const isBanPhase=!!(bp&&bp.phase==='ban');
    const isRanked=!!(s?.multiplayer?.room?.ranked||Number(s?.flow?.roomType)===9||bp);
    if(!isRanked||isBanPhase)return new Set();
    const roster=s?.flow?.roster||[];
    const selfId=Number(s?.accountId||0);
    const ownCamp=roster.find(c=>Number(c.accountId)===selfId)?.camp||1;
    const lockedIds=new Set((s?.flow?.lockedAccountIds||[]).map(Number));
    const selfLocked=lockedIds.has(selfId);
    const selfTid=Number(s?.play?.selection?.selectedTankId||0);
    const taken=new Set();
    for(const t of (bp?.team_locked_tanks?.[String(ownCamp)]||[])){
      const tid=Number(t);
      if(tid>0&&!(selfLocked&&tid===selfTid))taken.add(tid);
    }
    for(const c of roster){
      const aid=Number(c.accountId||0);
      if(aid===selfId||c.camp!==ownCamp)continue;
      if(lockedIds.has(aid)&&Number(c.tankId)>0)taken.add(Number(c.tankId));
    }
    return taken;
  }
  updateSelection() {
    const s=this.state,selection=s.play.selection;if(!selection)return;
    if(!this.draftView&&rankDraftOf(s)){
      this.selectionInfo?.dispose();this.selectionInfo=null;this.selectionExtras?.dispose();this.selectionExtras=null;this.clearSelectionCaches();
      this.content.replaceChildren();this.draftView=new RankDraftView(this);
    }
    if(this.draftView){
      const rosterKey=JSON.stringify(s.flow.roster);
      if(this.loadingPreloadKey!==rosterKey){this.loadingPreloadKey=rosterKey;preloadLoadingRoster(this.assets,s);}
      this.draftView.update(s);return;
    }
    const preview=this.assets.m3.maps[String(s.flow.mapId)]?.preview;
    if(preview&&this.selectionMap.getAttribute('src')!==preview.url)this.selectionMap.src=preview.url;
    this.selectionMap.alt=mapName(s.flow.mapId);
    const loadingRosterKey=JSON.stringify(s.flow.roster);
    if(this.loadingPreloadKey!==loadingRosterKey){this.loadingPreloadKey=loadingRosterKey;preloadLoadingRoster(this.assets,s);}
    this.selectionExtras?.update(s);
    const locked=s.flow.lockedAccountIds.includes(s.accountId),disabled=!!s.play.busy||locked;
    const query=this.selectionSearch.value.toLocaleLowerCase('vi');
    const bp=s.multiplayer?.room?.ban_pick||null;
    const isBanPhase=!!(bp&&bp.phase==='ban');
    const bannedSet=new Set(bp?[...(bp.bans?.['1']||[]),...(bp.bans?.['2']||[])]:[]);
    if(isBanPhase&&this.pendingBanTankId&&bannedSet.has(this.pendingBanTankId))this.pendingBanTankId=0;
    // Rebuild the virtualized tank grid ONLY when the tank list/category/search/ban-phase actually changes —
    // during Ban phase show ALL tanks in the game (League of Legends style) so any tank can be banned.
    const listKey=JSON.stringify([isBanPhase?'all-ban':s.meta.tanks,query,this.selectionCategory]);
    if(listKey!==this.selectionGridKey) {
      this.selectionGridKey=listKey;
      let pool=s.meta.tanks;
      if(isBanPhase&&this.assets.garage?.tanks){
        const owned=new Map((s.meta.tanks||[]).map(t=>[Number(t.tankId),t]));
        pool=Object.keys(this.assets.garage.tanks).map(id=>{
          const tid=Number(id);
          const own=owned.get(tid);
          return own||{tankId:tid,level:1,containerType:0};
        });
      }
      this.selectionItems=selectionTanks(pool,this.assets.garage,this.selectionCategory,query);
      this.selectionWindow.style.height=`${Math.ceil(this.selectionItems.length/5)*102}px`;
      if(this.selectionQuery!==query){this.selectionQuery=query;this.selectionGrid.scrollTop=0;}
      this.selectionTileKey='';this.renderSelectionTiles();
    }
    this.updateBanPickBar(s,bp);
    const takenSet=this.rankedTeammateLockedSet(s);
    this.syncSelectionTileStates(isBanPhase?this.pendingBanTankId:selection.selectedTankId,locked,bannedSet,isBanPhase,takenSet);
    const detailText=`${this.assets.tankName(selection.selectedTankId)}\nLv.${s.meta.tanks.find(t=>t.tankId===selection.selectedTankId)?.level||1}${locked?' · Đã chốt':''}`;
    if(this.selectionDetail.textContent!==detailText)this.selectionDetail.replaceChildren(element('div',detailText));

    // Diff-update roster cards in-place by accountId so clicking a tank or another player locking
    // never destroys and flashes unchanged player portraits.
    // During Ban phase, hide all tank portraits and lock badges — tanks can only be selected after both sides finish banning.
    const banSlotsById=new Map();
    if(isBanPhase&&bp?.slots){
      for(const ck of ['1','2']){
        for(const sl of (bp.slots[ck]||[]))banSlotsById.set(Number(sl.account_id),sl);
      }
    }
    const rosterKey=JSON.stringify([s.flow.roster,s.flow.lockedAccountIds,isBanPhase,isBanPhase?bp?.slots:null]);
    if(rosterKey!==this.lastKey) {
      this.lastKey=rosterKey;
      const ownCamp=s.flow.roster.find(c=>c.accountId===s.accountId)?.camp||1;
      const activeIds=new Set();
      for(const [camp,host] of [[ownCamp,this.selectionLeft],[3-ownCamp,this.selectionRight]]) {
        const list=s.flow.roster.filter(c=>c.camp===camp);
        const desiredCards=[];
        for(let idx=0;idx<list.length;idx++) {
          const c=list[idx];
          activeIds.add(c.accountId);
          const isLocked=!isBanPhase&&s.flow.lockedAccountIds.includes(c.accountId);
          const isSelf=c.accountId===s.accountId;
          const bslot=isBanPhase?banSlotsById.get(Number(c.accountId))||null:null;
          const banState=isBanPhase?(bslot?(bslot.done?(Number(bslot.tank_id)>0?'banned':'skipped'):'banning'):'waiting'):'pick';
          const displayName=isBanPhase
            ? (String(c.name||'').startsWith('Người chơi ')?c.name:`Người chơi ${(camp===1?idx+1:idx+6)}`)
            : c.name;
          const headKey=isBanPhase
            ? JSON.stringify(['ban',banState,displayName,isSelf,camp])
            : JSON.stringify([c.tankId,c.tankLevel,c.level,c.externalId,c.haloId,c.skinFrameType,displayName,isSelf,camp]);
          let entry=this.selectionRosterCards.get(c.accountId);
          if(!entry) {
            const card=element('article',null,'m8-selection-player');
            const headSlot=element('div',null,'m8-selection-head-slot');
            const nameEl=place(element('strong',displayName),2,74,174,22);
            const badge=element('img',null,'m8-selection-lock-badge');
            badge.src='./assets_fvn/selection/locked_badge.png?v=bb43-polish6-1';
            badge.alt='Đã chốt';badge.draggable=false;badge.hidden=true;
            card.append(headSlot,nameEl,badge);
            entry={card,headSlot,nameEl,badge,headKey:'',headNode:null};
            this.selectionRosterCards.set(c.accountId,entry);
          }
          entry.card.classList.toggle('is-locked',isLocked);
          entry.card.classList.toggle('is-self',isSelf);
          entry.card.classList.toggle('is-ban-phase',isBanPhase);
          entry.badge.hidden=!isLocked;
          if(entry.headKey!==headKey) {
            entry.headKey=headKey;
            const bgUrl=`url("${this.assets.ui.assets[isSelf?'selection.selfPlayer':camp===1?'selection.bluePlayer':'selection.redPlayer'].url}")`;
            if(entry.card.style.backgroundImage!==bgUrl)entry.card.style.backgroundImage=bgUrl;
            if(entry.nameEl.textContent!==displayName)entry.nameEl.textContent=displayName;
            if(entry.headNode?.dispose)entry.headNode.dispose();
            let node;
            if(isBanPhase){
              const label=banState==='banning'?'⛔ Đang cấm...':banState==='banned'?'✓ Đã cấm':banState==='skipped'?'∅ Không cấm':'⏳ Chờ chọn';
              node=element('div',null,`bb-ban-roster-mask is-${banState}`);
              node.append(element('span',banState==='banning'?'⛔':banState==='banned'?'✓':banState==='skipped'?'∅':'?', 'bb-ban-mask-icon'),
                element('span',label,'bb-ban-mask-label'));
            }else{
              const head=this.assets.selectionHeadForTank(c,{animate:true});
              if(head){head.classList.add('m81-selection-head');node=place(head,0,0);delete entry.card.dataset.headFallback;}
              else {entry.card.dataset.headFallback='native-swf-or-missing';node=place(this.assets.portraitForTank(c,{size:68,clearEffect:true}),55,3,68,68);}
              for(const img of node.querySelectorAll?.('img')||[]){img.loading='eager';img.decoding='sync';}
            }
            entry.headNode=node;
            entry.headSlot.replaceChildren(node);
            attachMasteryBadge(entry.card,c.accountId,isBanPhase?0:c.tankId,{compact:true});
          }
          desiredCards.push(entry.card);
        }
        const sameOrder=host.children.length===desiredCards.length&&desiredCards.every((el,i)=>host.children[i]===el);
        if(!sameOrder)host.replaceChildren(...desiredCards);
      }
      for(const [aid,entry] of [...this.selectionRosterCards.entries()]) {
        if(!activeIds.has(aid)){entry.headNode?.dispose?.();this.selectionRosterCards.delete(aid);}
      }
    }
    for(const {button,category} of this.selectionCategories){
      const nextUrl=this.assets.ui.assets['selection.'+category.key+(category.id===this.selectionCategory?'Active':'')].url;
      if(button.firstChild.getAttribute('src')!==nextUrl)button.firstChild.src=nextUrl;
      button.setAttribute('aria-pressed',String(category.id===this.selectionCategory));
    }
    this.confirm.classList.toggle('is-locked',locked);
    if(locked){
      const lockSrc='./assets_fvn/selection/confirm_locked_pill.png?v=bb43-polish6-1';
      if(this.confirmLabel.getAttribute('src')!==lockSrc)this.confirmLabel.src=lockSrc;
      Object.assign(this.confirmLabel.style,{left:'0px',top:'0px',width:'136px',height:'58px'});
    }else{
      const confirmAsset=this.assets.ui.assets['selection.confirmed'];
      if(this.confirmLabel.getAttribute('src')!==confirmAsset.url)this.confirmLabel.src=confirmAsset.url;
      Object.assign(this.confirmLabel.style,{left:(136-confirmAsset.width)/2+'px',top:(58-confirmAsset.height)/2-3+'px',width:confirmAsset.width+'px',height:confirmAsset.height+'px'});
    }
    // Only the first 3 players per side each get 1 ban (or "Không cấm").
    const bp2=s.multiplayer?.room?.ban_pick||null;
    const inBan=!!(bp2&&bp2.phase==='ban');
    const ownCamp2=s.flow.roster.find(c=>c.accountId===s.accountId)?.camp||1;
    const mySlots=bp2?.slots?.[String(ownCamp2)]||[];
    const myBanSlot=mySlots.find(sl=>Number(sl.account_id)===Number(s.accountId))||null;
    const canStillBan=inBan&&!!myBanSlot&&!myBanSlot.done;
    if(this.banActionLabel){
      this.banActionLabel.hidden=!inBan;
      this.confirmLabel.hidden=inBan;
      if(inBan){
        if(!myBanSlot)this.banActionLabel.textContent='CHỜ 3 NGƯỜI ĐẦU';
        else if(myBanSlot.done)this.banActionLabel.textContent=Number(myBanSlot.tank_id)>0?'ĐÃ CẤM':'KHÔNG CẤM';
        else this.banActionLabel.textContent=this.pendingBanTankId?'CẤM TANK':'CHỌN ĐỂ CẤM';
      }
    }
    if(this.skipBanBtn){
      this.skipBanBtn.hidden=!inBan;
      this.skipBanBtn.disabled=!canStillBan||!!s.play.busy;
    }
    const selTaken=!inBan&&!locked&&takenSet.has(Number(selection.selectedTankId||0));
    this.confirm.classList.toggle('is-ban-mode',inBan);
    this.confirm.disabled=inBan?(!canStillBan||!this.pendingBanTankId):(locked||selTaken);
    this.confirm.title=selTaken?'Đồng đội đã khóa tank này, hãy chọn tank khác.':'';
    this.updateCountdown();
  }
  updateBanPickBar(s,bp) {
    if(!this.banPickBar)return;
    const active=!!bp;
    this.banPickBar.hidden=!active;
    if(this.selectionClock)this.selectionClock.hidden=active;
    if(this.selectionEnemyClock)this.selectionEnemyClock.hidden=active;
    if(this.selectionAllyArrow)this.selectionAllyArrow.hidden=active;
    if(this.selectionEnemyArrow)this.selectionEnemyArrow.hidden=active;
    if(!active){this.banPickTimerEl=null;this.banPickDeadlineMs=0;return;}
    if(bp.phase==='ban'&&typeof bp.remaining_ms==='number'){
      const revKey=`${s.multiplayer?.room?.revision||0}:${bp.remaining_ms}`;
      if(revKey!==this.banPickClockRev){
        this.banPickClockRev=revKey;
        this.banPickDeadlineMs=Date.now()+Math.max(0,Number(bp.remaining_ms));
      }
    }else{
      this.banPickDeadlineMs=0;
    }
    const ownCamp=s.flow.roster.find(c=>c.accountId===s.accountId)?.camp||1;
    const enemyCamp=3-ownCamp;
    const allySlots=bp.slots?.[String(ownCamp)]||[];
    const enemySlots=bp.slots?.[String(enemyCamp)]||[];
    const maxPer=Number(bp.max_per_side||3);
    const key=JSON.stringify([bp.phase,allySlots,enemySlots,ownCamp]);
    if(key===this.banPickKey)return;
    this.banPickKey=key;
    const renderSlots=(slots,sideCls)=>{
      const group=element('div',null,`bb-bp-slots ${sideCls}`);
      for(let i=0;i<maxPer;i++){
        const sl=slots[i]||null;
        const done=!!sl?.done;
        const tid=done?Number(sl?.tank_id||0):0;
        const skipped=done&&tid===0;
        const slot=element('div',null,`bb-bp-slot${tid?' is-filled':skipped?' is-skipped':''}`);
        if(tid){
          const tname=this.assets.tankName(tid);
          slot.title=`${sl?.name?sl.name+' · ':''}Bị cấm: ${tname}`;
          const img=this.assets.portraitForTank({tankId:tid,level:1,externalId:this.assets.tankExternal({tankId:tid,level:1})},{size:38});
          slot.append(img,element('span','✕','bb-bp-slash'));
        }else if(skipped){
          slot.title=`${sl?.name?sl.name+' · ':''}Không cấm`;
          slot.append(element('span','∅','bb-bp-skip-icon'));
        }else{
          slot.title=sl?.name?`Lượt cấm #${i+1}: ${sl.name}`:`Lượt cấm #${i+1}`;
          slot.append(element('span',`${i+1}`,'bb-bp-empty'));
        }
        group.append(slot);
      }
      return group;
    };
    const allyDone=allySlots.filter(sl=>sl.done).length;
    const enemyDone=enemySlots.filter(sl=>sl.done).length;
    const center=element('div',null,`bb-bp-center ${bp.phase==='ban'?'is-ban':'is-pick'}`);
    const titleRow=element('div',null,'bb-bp-title-row');
    const timerBadge=element('span','—','bb-bp-timer');
    this.banPickTimerEl=timerBadge;
    titleRow.append(element('strong',bp.phase==='ban'?'⛔ CẤM TANK':'⚔ CHỌN TANK','bb-bp-title'),timerBadge);
    center.append(
      titleRow,
      element('span',bp.phase==='ban'?`3 người đầu cấm · Đội bạn ${allyDone}/${maxPer} · Đối thủ ${enemyDone}/${maxPer}`:'Tank bị cấm không thể chọn','bb-bp-sub'),
    );
    this.banPickBar.replaceChildren(renderSlots(allySlots,'is-ally'),center,renderSlots(enemySlots,'is-enemy'));
  }
  syncSelectionTileStates(selectedId,disabled,bannedSet=new Set(),isBanPhase=false,takenSet=new Set()) {
    if(!this.selectionTileButtons)return;
    const selBg=`url("${this.assets.ui.assets['selection.tileSelected'].url}")`;
    const unselBg=`url("${this.assets.ui.assets['selection.tileUnselected'].url}")`;
    for(const [tid,button] of this.selectionTileButtons.entries()) {
      const banned=bannedSet.has(tid);
      const taken=!isBanPhase&&!banned&&takenSet.has(tid);
      const selected=!banned&&!taken&&tid===selectedId;
      button.classList.toggle('selected',selected);
      button.classList.toggle('is-banned',banned);
      button.classList.toggle('is-team-locked',taken);
      button.classList.toggle('is-ban-target',isBanPhase&&selected);
      button.setAttribute('aria-pressed',String(selected));
      button.disabled=banned||taken||(!isBanPhase&&disabled);
      const bg=selected?selBg:unselBg;
      if(button.style.backgroundImage!==bg)button.style.backgroundImage=bg;
      let banTag=button.querySelector('.bb-tile-banned-tag');
      if(banned&&!banTag){
        banTag=element('span','BỊ CẤM','bb-tile-banned-tag');
        button.append(banTag);
      }else if(!banned&&banTag){
        banTag.remove();
      }
      let takenTag=button.querySelector('.bb-tile-taken-tag');
      if(taken&&!takenTag){
        takenTag=element('span','ĐÃ KHÓA','bb-tile-taken-tag');
        button.append(takenTag);
      }else if(!taken&&takenTag){
        takenTag.remove();
      }
    }
  }
  renderSelectionTiles() {
    if(this.screen!=='selecting'||!this.selectionItems)return;
    const s=this.state,selectedId=s.play.selection?.selectedTankId;
    const locked=s.flow.lockedAccountIds.includes(s.accountId);
    const firstRow=Math.max(0,Math.floor(this.selectionGrid.scrollTop/102)-1);
    const start=firstRow*5,end=Math.min(this.selectionItems.length,(firstRow+5)*5);
    const key=`${this.selectionGridKey}|${start}:${end}`;if(key===this.selectionTileKey)return;this.selectionTileKey=key;
    for(const cleanup of this.selectionTileCleanups||[])cleanup();this.selectionTileCleanups=[];
    this.selectionTileButtons.clear();
    this.selectionWindow.replaceChildren(...this.selectionItems.slice(start,end).map((tank,offset)=>{
      const index=start+offset,selected=tank.tankId===selectedId;
      const button=actionButton('',()=>{
        if(this.state?.play?.busy)return;
        const bp=this.state?.multiplayer?.room?.ban_pick;
        const banned=bp?[...(bp.bans?.['1']||[]),...(bp.bans?.['2']||[])]:[];
        if(banned.includes(tank.tankId))return;
        if(bp&&bp.phase==='ban'){
          this.pendingBanTankId=tank.tankId;
          this.updateSelection();
          return;
        }
        if(this.rankedTeammateLockedSet(this.state).has(Number(tank.tankId)))return;
        if(this.state?.play?.selection?.selectedTankId===tank.tankId)return;
        this.run(()=>this.client.selectTank(tank.tankId));
      },
        {disabled:locked,className:'m8-select-tank'+(selected?' selected':''),title:this.assets.tankName(tank.tankId),testId:'m8-select-'+tank.tankId});
      button.dataset.tankId=String(tank.tankId);button.setAttribute('aria-pressed',String(selected));
      place(button,index%5*102,Math.floor(index/5)*102,96,96);
      button.style.backgroundImage=`url("${this.assets.ui.assets[selected?'selection.tileSelected':'selection.tileUnselected'].url}")`;
      const level=Math.max(1,Math.min(11,Math.trunc(Number(tank.level)||1)));
      button.setAttribute('aria-label',`${this.assets.tankName(tank.tankId)} · Lv.${level}`);
      const portrait=this.assets.portraitForTank(tank,{size:96});
      button.append(portrait);
      // TileTankRenderer: TkLvSimImg, horizontalCenter=0, y=2, above AvatarView.
      const levelArt=this.assets.get(`chrome.tankLevel${level}`);
      if(levelArt)button.append(place(assetImage(levelArt,`Lv.${level}`,'m8135-selection-level'),(96-levelArt.width)/2,2,levelArt.width,levelArt.height));
      this.selectionTileButtons.set(tank.tankId,button);
      const unbindInfo=this.selectionInfo.bind(button,{...tank,externalId:this.assets.tankExternal(tank)});
      this.selectionTileCleanups.push(()=>{unbindInfo();portrait.dispose?.();});return button;
    }));
  }
  updateCountdown() {
    this.roomInvitations?.update();
    this.rankAcceptModal?.update();
    if(this.screen==='room'&&this.state?.multiplayer?.queue?.active)updateNativeRoom(this);
    if(this.screen==='hall'&&this.hallKind==='ranked')this.rankedView?.tick();
    if(this.screen==='selecting'&&this.state&&this.selectionClock){
      const bp=this.state.multiplayer?.room?.ban_pick;
      const remaining=(bp&&bp.phase==='ban')
        ? String(Math.max(0,Math.ceil((this.banPickDeadlineMs?this.banPickDeadlineMs-Date.now():Number(bp.remaining_ms||0))/1000)))
        : (selectionSecondsLeft(this.state.flow,Date.now())??'—');
      setText(this.selectionClock,remaining);if(this.selectionEnemyClock)setText(this.selectionEnemyClock,remaining);
      if(this.banPickTimerEl)setText(this.banPickTimerEl,remaining==='—'?'':`${remaining}s`);
    }
  }
  buildLoading() {this.loadingView=new LoadingInfoView(this);}
  updateLoading() {this.loadingView?.update(this.state);}
  buildLowGfxBanner() {
    const banner=element('aside',null,'bb-low-gfx-banner');
    banner.setAttribute('role','status');
    banner.setAttribute('aria-live','polite');
    banner.dataset.testid='bb-low-gfx-banner';
    banner.hidden=true;
    const msg=element('span','⚡ Phát hiện máy cấu hình yếu — Đã tự động bật Đồ họa Thấp để mượt hơn.','bb-low-gfx-text');
    const actions=element('div',null,'bb-low-gfx-actions');
    const keepLow=actionButton('Đồng ý (Giữ mức Thấp)',()=>{
      resolveLowEndPrompt(true);
      this.updateLowGfxBanner();
    },{className:'bb-low-gfx-btn is-primary',testId:'bb-low-gfx-accept'});
    const switchHigh=actionButton('Bật lại Đồ họa Cao',()=>{
      resolveLowEndPrompt(false);
      this.updateLowGfxBanner();
    },{className:'bb-low-gfx-btn is-secondary',testId:'bb-low-gfx-high'});
    actions.append(keepLow,switchHigh);
    banner.append(msg,actions);
    return banner;
  }
  updateLowGfxBanner() {
    if(!this.lowGfxBanner)return;
    const show=isLowEndPromptPending()&&this.screen==='lobby';
    this.lowGfxBanner.hidden=!show;
  }
  showSettings() {
    if(this.settingsDialog||!this.loaded||this.state?.phase!=='ready'||this.pveRoomController?.interactionLocked)return;
    const view=this.getBattleView(),inBattle=this.state.play.phase==='scene',focus=document.activeElement;
    if(inBattle)view?.input.releaseAll('settings');
    const surface=createSettingsSurface();
    this.settingsDialog=surface.root;
    this.settingsScope={generation:this.client.generation,accountId:this.state.accountId,phase:this.state.play.phase};
    const close=(restoreFocus=true)=>{
      const current=this.settingsScope;this.settingsScope=null;
      this.settingsController?.dispose();this.settingsController=null;
      surface.dispose();this.settingsDialog=null;this.closeSettings=null;
      if(restoreFocus&&current?.generation===this.client.generation&&this.state?.phase==='ready'){
        if(inBattle&&this.state.play.phase==='scene')view?.input.activate();
        else if(focus?.isConnected)focus.focus({preventScroll:true});
      }
    };
    this.closeSettings=close;
    const toggleFs=()=>{
      if(document.fullscreenElement)return document.exitFullscreen?.();
      if(inBattle&&view?.toggleFullscreen)return view.toggleFullscreen();
      return document.documentElement.requestFullscreen?.();
    };
    try{
      this.settingsController=new M81Settings({host:surface.stage,client:this.client,assets:{...this.assets.panels.assets,...this.assets.ui.assets},run:this.run,getBattleView:this.getBattleView,menuAudio:this.menuAudio,onClose:close,onFullscreen:toggleFs});
      this.settingsController.update(this.state);surface.resize();
      surface.stage.querySelector('button:not(:disabled),input:not(:disabled)')?.focus({preventScroll:true});
    }catch(error){close(false);throw error;}
  }
  clearSelectionCaches(){
    for(const cleanup of this.selectionTileCleanups||[])cleanup();
    this.selectionTileCleanups=[];
    this.selectionTileButtons?.clear();
    for(const entry of this.selectionRosterCards?.values()||[])entry.headNode?.dispose?.();
    this.selectionRosterCards?.clear();
  }
  snapshot(){return {screen:this.screen,loaded:!!this.loaded,portraitAnimations:this.assets.animations.size,audio:this.menuAudio.snapshot()};}
  dispose(){this.draftView?.dispose();window.removeEventListener('pagehide',this.onPageUnload);window.removeEventListener('beforeunload',this.onPageUnload);if(this._playErrorTimer){clearTimeout(this._playErrorTimer);this._playErrorTimer=0;}window.removeEventListener('bb-low-gfx-prompt',this.onLowGfxPrompt);window.removeEventListener('bb-graphics-quality',this.onLowGfxPrompt);this.closeSettings?.(false);this.menuAudio.dispose();this.clearSelectionCaches();this.rankAcceptModal?.dispose();this.selectionExtras?.dispose();this.selectionInfo?.dispose();clearInterval(this.clock);this.unsubBgClock?.();this.resizeObserver.disconnect();this.controller?.dispose();this.pvePageController?.dispose();this.pveRoomController?.dispose();this.loadingView?.dispose();this.assets.dispose();}
}
