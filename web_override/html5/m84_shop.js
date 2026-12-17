import {element,nativeText,numberText,textInput,note} from './m8_ui_helpers.js';
import {at,panelArt,panelAsset,nativeLabel,nativeButton,createCharacterAppearance,characterAsset,decorationAsset,nativeCharacterBonus} from './m84_character.js';
import {normalShopType,renderNormalShopGoods,renderNormalShopRecovery} from './m81345_shop_ui.js';

const P='zh_CN/gui_summer/controls/';
const S='./assets_fvn/shop/';
export const SHOP_NATIVE_GEOMETRY=Object.freeze({size:[1020,620],avatar:[16,49,210,302],inside:[225,85,776,446],
  cards:[232,138,254,194],wallet:[21,356,204,29],pager:[301,539,616,28]});
const comma=value=>Math.max(0,Number(value)||0).toLocaleString('en-US');

let _cosmeticSyncAt=0;
let _cosmeticSyncInFlight=false;
let _liveCosmetics=null;
function syncLiveCosmeticShop(ui,force=false){
  const now=Date.now();
  if(_cosmeticSyncInFlight)return;
  if(!force&&_liveCosmetics!==null&&now-_cosmeticSyncAt<3000)return;
  _cosmeticSyncInFlight=true;
  const prevSig=_liveCosmetics===null?null:JSON.stringify(_liveCosmetics.map(c=>[c.itemId,c.price,c.coinType,c.name]));
  fetch('/api/cosmetic-shop',{cache:'no-store'})
    .then(r=>(r.ok?r.json():null))
    .then(data=>{
      if(!data||!Array.isArray(data.cosmetics))return;
      _cosmeticSyncAt=Date.now();
      _liveCosmetics=data.cosmetics;
      try{if(ui.catalog&&!Object.isFrozen(ui.catalog))ui.catalog.cosmetics=data.cosmetics;}catch{}
      const nextSig=JSON.stringify(data.cosmetics.map(c=>[c.itemId,c.price,c.coinType,c.name]));
      if(prevSig===null||nextSig!==prevSig||ui._bbCosmeticSig!==nextSig){
        ui._bbCosmeticSig=nextSig;
        if(!ui.disposed&&ui.section==='shop'&&(ui.shopType===4||ui.shopType===7)){
          ui.render();
        }
      }
    })
    .catch(()=>{
      if(_liveCosmetics===null){
        _liveCosmetics=Array.isArray(ui.catalog?.cosmetics)?ui.catalog.cosmetics:[];
        if(!ui.disposed&&ui.section==='shop'&&(ui.shopType===4||ui.shopType===7))ui.render();
      }
    })
    .finally(()=>{_cosmeticSyncInFlight=false;});
}

function fvnImg(src,x,y,w,h,cls=''){
  const img=Object.assign(document.createElement('img'),{src,alt:'',className:`fvn-shop-art ${cls}`.trim()});
  return at(img,x,y,w,h);
}
function fvnSprBtn({src,label,text='',x,y,w,h,testId='',className='',disabled=false,title='',onClick}){
  const btn=document.createElement('button');
  btn.type='button';
  btn.className=`m8-button fvn-shop-btn ${className}`.trim();
  if(testId)btn.dataset.testid=testId;
  btn.disabled=!!disabled;
  btn.title=title||label;
  btn.setAttribute('aria-label',label);
  btn.append(Object.assign(document.createElement('img'),{src,alt:'',className:'fvn-shop-btn-bg'}));
  if(text)btn.append(element('span',text,'fvn-shop-btn-lbl'));
  if(onClick)btn.onclick=onClick;
  return at(btn,x,y,w,h);
}

export function renderNativeShop(ui,body,{purchaseState,previewAppearance,currencyName}) {
  body.classList.add('m84-shop','fvn-godot-shop');body.dataset.nativeFrame='ShopFrame';body.tabIndex=-1;
  // Godot baked 1020x620 Shop background (matches ui/shop_atlas.gd shop_bg)
  body.append(fvnImg(`${S}shop_bg.png`,0,0,1020,620,'fvn-shop-bg'));

  const appearance=previewAppearance(ui.snapshot.meta?.character||{},ui.shopPreview);
  body.append(at(createCharacterAppearance(ui,appearance,{mode:'shop'}),16,49,210,302));

  // Godot NAV order & crisp Vietnamese labels (ui/shop_atlas.gd NAV)
  const mainTabs=[
    ['normal:1','Đề cử',15],['normal:2','Tank',113],
    ['normal:7','Skin',208],[4,'Thời trang',303],
    [7,'Trang trí',396],['normal:5','Nguyên liệu',490],
    ['normal:4','Vật phẩm',581],['normal:6','Trợ thủ',672],
  ];
  for(const [id,label,x] of mainTabs){
    const selected=id===ui.shopType;
    const button=fvnSprBtn({
      src:`${S}shop_nav${selected?'_sel':''}.png`,
      label,text:label,x:224+x,y:55,w:101,h:33,
      testId:id?`shop-type-${id}`:`shop-native-${x}`,
      disabled:id==null,
      className:`fvn-shop-tab${selected?' is-active':''}`,
      title:label,
      onClick:()=>{ui.shopType=id;ui.page=0;ui.query='';ui.shopSub='all';ui.shopSearchOpen=false;if(id===4||id===7)syncLiveCosmeticShop(ui,true);ui.render();ui.loadSection();},
    });
    button.setAttribute('aria-pressed',String(selected));
    body.append(button);
  }

  const sub=ui.shopSub||'all';
  for(const [key,label,x,shape,available] of [['all','Toàn bộ',0,'l',true],['sale','SALE',88,'c',false],['gift','Xu Khóa',176,'r',true]]){
    const on=sub===key;
    const button=fvnSprBtn({
      src:`${S}shop_sub_${shape}${on?'_sel':''}.png`,
      label,text:label,x:240+x,y:101,w:89,h:28,
      disabled:!available,
      className:`fvn-shop-sub${on?' is-active':''}${!available?' is-disabled':''}`,
      title:key==='all'?'Toàn bộ (nhấn / để tìm tên)':`${label}`,
      testId:`shop-filter-${key}`,
      onClick:()=>{ui.shopSub=key;ui.page=0;ui.query='';ui.render();},
    });
    button.setAttribute('aria-pressed',String(on));
    if(key==='all')button.setAttribute('aria-keyshortcuts','/');
    body.append(button);
  }

  const currency=ui.snapshot.meta?.character?.currency||{};
  for(const [index,[key,label,icon]] of [['cash','Xu','shop_money'],['silver','Xu Khóa','shop_coupon'],['golden','Bạc','shop_diamond']].entries()){
    const y=356+index*30;
    body.append(
      fvnImg(`${S}shop_label200.png`,21,y,204,29,'fvn-shop-wallet-bg'),
      fvnImg(`${S}${icon}.png`,28,y+2,26,26),
      nativeLabel(label,56,y+4,60,24,{align:'left',size:13,color:'#ffffff',className:'fvn-shop-wallet-lbl'}),
      nativeLabel(comma(currency[key]),95,y+4,120,24,{align:'right',size:13.5,color:'#ffffff',className:'fvn-shop-wallet-val'})
    );
  }

  // Active yellow "TỚ MUỐN NẠP TIỀN" button (matches Godot Image 5)
  body.append(fvnSprBtn({
    src:`${S}shop_recharge.png`,
    label:'Tớ muốn nạp tiền',
    x:36,y:484,w:172,h:45,
    testId:'shop-recharge',
    className:'fvn-shop-recharge',
    onClick:()=>{ui.message='Chức năng nạp đang phát triển trên máy chủ cục bộ.';ui.messageError=false;ui.render();},
  }));
  // Crisp blue "Kho" button (matches Godot Image 5)
  body.append(
    fvnImg(`${S}shop_window_button_blue_bk.png`,57,535,128,43,'fvn-shop-bag-bk'),
    fvnSprBtn({
      src:`${S}shop_button_blue.png`,
      label:'Kho',text:'Kho',x:61,y:539,w:120,h:35,
      testId:'shop-inventory',
      className:'fvn-shop-bag-btn',
      onClick:()=>ui.setSection('inventory'),
    })
  );

  if(normalShopType(ui.shopType))renderNormalShopGoods(ui,body);
  else {
    syncLiveCosmeticShop(ui,_liveCosmetics===null);
    const liveList=_liveCosmetics===null?[]:_liveCosmetics;
    const rows=liveList.filter(row=>{
      if(row.containerType!==ui.shopType)return false;
      if(sub==='gift'&&Number(row.coinType)!==3)return false;
      return nativeText(row.name).toLocaleLowerCase('vi').includes((ui.query||'').toLocaleLowerCase('vi'));
    });
    const pages=Math.max(1,Math.ceil(rows.length/3));ui.page=Math.max(0,Math.min(Number(ui.page)||0,pages-1));
    const cards=at(element('div',null,'m84-shop-cards'),235,139,750,380);
    if(!rows.length){
      const emptyMsg=element('div',_liveCosmetics===null?'Đang đồng bộ cửa hàng…':'Chưa có vật phẩm trong mục này.','m84-shop-empty');
      Object.assign(emptyMsg.style,{position:'absolute',inset:'0',display:'flex',alignItems:'center',justifyContent:'center',color:'#e8f4ff',fontSize:'16px',fontWeight:'700',textShadow:'0 2px 6px rgba(0,0,0,0.65)'});
      cards.append(emptyMsg);
    }
    for(const [index,goods] of rows.slice(ui.page*3,ui.page*3+3).entries()){
      const state=purchaseState(ui.snapshot.meta,goods),name=nativeText(goods.name),card=at(element('article',null,'m84-shop-card fvn-shop-bigcard'),index*250,0,250,380);
      card.dataset.goodsId=String(goods.goodsId);card.dataset.itemId=String(goods.itemId);
      card.append(fvnImg(`${S}shop_bigcard.png`,-2,-2,254,384));
      const title=nativeLabel(name,10,13,172,24,{align:'center',className:'m84-shop-card-name'});title.title=name;card.append(title);
      const asset=goods.containerType===4?characterAsset(ui,goods.itemId):decorationAsset(ui,goods.itemId,'icon');
      if(state.owned){
        const equip=ui.button('',()=>ui.perform(()=>ui.client.useCosmetic(goods.containerType,state.item.slotNo),'Đã thay đổi diện mạo.'),{
          disabled:state.equipped||!ui.canMutate(),testId:`shop-equip-${goods.itemId}`,className:'m84-native-button m84-art-hit',
          title:state.equipped?'Đang dùng':'Sử dụng '+name});
        equip.dataset.nativeSkin='true';equip.setAttribute('aria-label',state.equipped?'Đang dùng '+name:'Sử dụng '+name);
        card.append(at(equip,37,41,asset?.width||180,asset?.height||240));if(asset)equip.append(panelArt(ui,asset));
      }else if(asset)card.append(panelArt(ui,asset,37,41));
      const tryButton=fvnSprBtn({
        src:`${S}shop_view3.png`,label:'Thử '+name,x:185,y:9,w:56,h:30,
        testId:'shop-try-'+goods.itemId,
        onClick:()=>{ui.shopPreview={...ui.shopPreview,[goods.containerType===4?'avatarId':'decorateId']:goods.itemId};ui.render();},
      });
      card.append(tryButton);
      const bonuses=nativeCharacterBonus(ui.assets.accountPresentation,{[goods.containerType===4?'avatarId':'decorateId']:goods.itemId},goods.containerType===4?'avatar':'decoration');
      if(bonuses)card.append(nativeLabel(bonuses,0,281,250,22,{align:'center',size:12,color:'#ff6600'}));
      const price=at(element('div',null,'m84-shop-price'),20,302,210,26);
      if(state.owned)price.append(element('span','Đã sở hữu'));
      else {
        const coinFile=goods.coinType===1?'shop_money':goods.coinType===3?'shop_coupon':'shop_diamond';
        price.append(Object.assign(document.createElement('img'),{src:`${S}${coinFile}.png`,alt:'',style:'width:24px;height:24px'}));
        price.append(element('span',comma(goods.price)));
        const buy=fvnSprBtn({
          src:`${S}shop_buy.png`,label:'Mua '+name,x:80,y:336,w:90,h:32,
          testId:`shop-buy-${goods.itemId}`,
          disabled:!state.affordable||!ui.canMutate(),
          title:state.affordable?'Mua '+name:'Chưa đủ '+currencyName(goods.coinType)+'.',
          onClick:()=>ui.confirm('Mua '+name,`Sở hữu vĩnh viễn · ${numberText(goods.price)} ${currencyName(goods.coinType)}. Số dư hiện tại: ${numberText(state.balance)} ${currencyName(goods.coinType)}.`,
            async()=>{const res=await ui.client.purchaseCosmetic({...goods,kind:1,count:1});window.fvnPlayItemAcquire?.([{kind:'item',id:goods.itemId,name,quantity:1,isGold:true,icon:asset||goods.icon}]);return res;},{kind:'shop',goods,purchaseState:()=>purchaseState(ui.snapshot.meta,goods),image:asset,
              button:'Xác nhận mua',success:'Đã mua. Vật phẩm đã có trong kho.'}),
        });
        card.append(buy);
      }
      card.append(price);cards.append(card);
    }
    body.append(cards,ui.nativePager('shop',pages,body));
    if(!rows.length)body.append(at(note('Không tìm thấy vật phẩm.'),250,160,700,28));
    renderNormalShopRecovery(ui,body,{shop:true});
  }

  const showSearch=()=>{ui.shopSearchOpen=true;ui.render();ui.host.querySelector('[data-account-field="shop-search"]')?.focus();};
  body.addEventListener('keydown',event=>{if(event.key==='/'&&!['INPUT','TEXTAREA'].includes(event.target.tagName)){event.preventDefault();showSearch();}});
  const searchButton=ui.button('Tìm tên vật phẩm',showSearch,{testId:'shop-search-open',className:'m84-screen-reader-action'});
  searchButton.setAttribute('aria-keyshortcuts','/');body.append(searchButton);
  if(ui.shopSearchOpen){
    const box=at(element('div',null,'m84-shop-search'),540,97,440,34);box.setAttribute('role','search');
    const input=textInput(ui.query,{placeholder:'Tìm theo tên…',maxLength:80});input.dataset.accountField='shop-search';input.setAttribute('aria-label','Tìm vật phẩm');
    input.addEventListener('input',()=>{ui.query=input.value;ui.page=0;ui.render();});
    const close=()=>{ui.shopSearchOpen=false;ui.query='';ui.page=0;ui.render();ui.host.querySelector('[data-testid="shop-filter-all"]')?.focus();};
    box.append(input,ui.button('Đóng',close,{testId:'shop-search-close'}));box.addEventListener('keydown',event=>{if(event.key==='Escape'){event.stopPropagation();event.preventDefault();close();}});body.append(box);
  }
}
