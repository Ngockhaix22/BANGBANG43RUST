(() => {
  if(window.__bbPickTankInit) return;
  window.__bbPickTankInit=true;
  const preview=document.querySelector('[data-pick-preview]');
  const clients=new WeakMap();
  let displayStats,gallery,previewAssets,encodeEquipSkinFn;
  // Share the EXACT same module instance as app.js (matching importmap ?v=...) so M8UI.prototype is identical!
  function resolveGameMod(spec){
    try{
      const mapEl=document.getElementById('m813-runtime-importmap');
      const imports=mapEl?(JSON.parse(mapEl.textContent||'{}').imports||{}):{};
      const mapped=imports[spec]||spec;
      return new URL(mapped,location.origin+'/html5/').href;
    }catch(_e){
      return new URL(spec,location.origin+'/html5/').href;
    }
  }
  async function connectGarage(){
    const {nativeSkinGallery}=await import(resolveGameMod('./m85_tank_ui.js'));
    gallery=nativeSkinGallery;
    ({tankDisplayStats:displayStats}=await import(resolveGameMod('./m8_garage.js')));
    try{
      const metaProto=await import(resolveGameMod('./m8_meta_protocol.js'));
      encodeEquipSkinFn=metaProto.encodeEquipSkin;
    }catch(_e){}
    if(preview){
      const {M8UIAssets}=await import(resolveGameMod('./m8_assets.js'));
      previewAssets=await new M8UIAssets().load();
      preview.dispatchEvent(new Event('pt-assets'));
    }else{
      const {M8UI}=await import(resolveGameMod('./m8_ui.js'));
      const hook=(name)=>{
        const orig=M8UI.prototype[name];
        if(typeof orig!=='function')return;
        M8UI.prototype[name]=function(...args){
          if(this.content)clients.set(this.content,this);
          return orig.apply(this,args);
        };
      };
      hook('buildSelection');
      hook('renderSelection');
      hook('render');
    }
  }
  connectGarage().catch(error=>console.warn('Không tải được Gara, dùng ảnh tĩnh',error));
  const source=document.createElement('script');
  source.src='/login_override/pick_tank/catalog.js?v=3';
  source.onload=init;
  document.head.append(source);

  function init(){
    const tanks=window.bbPickCatalog;
    const byId=id=>tanks.find(t=>t.id===Number(id))||
      (Number(id)===10000044?{id:10000044,name:'Naruto',cat:1,skins:{},skills:[],img:''}:undefined);
    const labels=['Tất Cả','Tấn Công','Phòng Thủ','Hỗ Trợ','Đặc Biệt'];
    const art='/login_override/pick_tank/ui/';
    const img=(src,alt='',cls='')=>`<img class="${cls}" src="${src}" alt="${alt}" draggable="false">`;
    let lastGrid,active,raf=0,cleanup;
    function updateFit(stage){
      const root=preview||stage?.querySelector('.bb-pt-root');
      if(!root)return;
      const vw=window.innerWidth||1280,vh=window.innerHeight||720;
      const rect=stage.getBoundingClientRect();
      const stageScale=!preview&&stage.offsetWidth>0?rect.width/stage.offsetWidth:1;
      // Leave more of the sky visible on desktop, preserving tap targets on phones.
      const occupancy=Math.max(.85, Math.min(.96, 1.06-vh/4200));
      const localFit=Math.min(vw/1774,vh/887)*occupancy/(stageScale||1);
      root.style.setProperty('--pt-fit',String(localFit));
    }
    const fit=new ResizeObserver(entries=>{
      for(const {target} of entries)updateFit(target);
    });
    window.addEventListener('resize',()=>{
      const st=preview?.parentElement||document.querySelector('.m8-stage');
      if(st)updateFit(st);
    });
    function mount(root,grid){
      cleanup?.();
      lastGrid=grid;
      const stage=root.closest('.m8-stage')||root.parentElement;

      const models=new Set();
      function disposeModels(){
        for(const node of models)node.dispose?.();
        models.clear();
      }
      cleanup=()=>{fit.disconnect();disposeModels()};
      active=null;
      root.classList.add('bb-pt-root');
      fit.observe(stage);updateFit(stage);
      root.querySelector('.m8-sel-search').placeholder='Tìm tank...';
      root.querySelector('.pt-panels')?.remove();
      const panels=document.createElement('div');
      panels.className='pt-panels';
      root.querySelector('.pt-frame')?.remove();
      root.insertAdjacentHTML('afterbegin','<div class="pt-frame"></div>');
      root.append(panels);
      const tabs=labels.slice(0,4);
      panels.innerHTML=`
        <div class="pt-tabs">${tabs.map((name,i)=>`<button aria-label="${name}"></button>`).join('')}</div>
        <div class="pt-pages"><button aria-label="Trang trước"></button><span></span><button aria-label="Trang sau"></button></div>
        <div class="pt-show"></div>
        <div class="pt-skins" title="Chọn skin để trang bị cho tank"></div>`;
      const page=panels.querySelector('.pt-pages span');
      // The native virtual list positions five cells per 102px row.
      const pageSize=204;
      function updatePage(){
        const list=grid.firstElementChild;
        const rows=Math.ceil((parseFloat(list.style.height)||0)/102);
        const count=Math.max(1,Math.ceil(rows/2));
        const height=count*pageSize+'px';
        if(list.style.minHeight!==height)list.style.minHeight=height;
        const current=Math.min(count,Math.round(grid.scrollTop/pageSize)+1);
        const text=current+' / '+count;
        if(page.textContent!==text)page.textContent=text;
        page.previousElementSibling.disabled=current===1;
        page.nextElementSibling.disabled=current===count;
      }
      grid.addEventListener('scroll',updatePage);
      // Make the magnifier and the board icon beside the native inputs usable.
      const search=root.querySelector('.m8-sel-search');
      panels.insertAdjacentHTML('beforeend','<button class="pt-find" aria-label="Tìm tank"></button>');
      panels.querySelector('.pt-find').onclick=()=>search.focus();
      if(!preview){
        panels.insertAdjacentHTML('beforeend','<button class="pt-board" aria-label="Chọn bảng ngọc"></button>');
        panels.querySelector('.pt-board').onclick=()=>{
          const select=root.querySelector('.m82-selection-extras select');
          if(select&&!select.disabled){select.focus();select.showPicker?.();}
        };
      }
      page.previousElementSibling.onclick=()=>grid.scrollTop=(Math.round(grid.scrollTop/pageSize)-1)*pageSize;
      page.nextElementSibling.onclick=()=>grid.scrollTop=(Math.round(grid.scrollTop/pageSize)+1)*pageSize;
      const buttons=[...panels.querySelectorAll('.pt-tabs button')];
      buttons.forEach((b,i)=>b.onclick=()=>root.querySelectorAll('.m8-sel-cat-btn')[i]?.click());
      function show(t,lv){
        if(!t){
          disposeModels();active=null;
          panels.querySelector('.pt-show').replaceChildren();
          panels.querySelector('.pt-skins').replaceChildren();
          return;
        }
        const ui=clients.get(root);
        const assets=ui?.assets||previewAssets;
        const meta=ui?.state?.meta;
        const tank=meta?.tanks?.find(x=>x.tankId===t.id&&x.containerType===0)||{tankId:t.id,level:Number(lv.slice(3))||1};
        if(t.id===10000044&&assets?.garage){
          const keys=['b','e','k','r'];
          const skills=[318101,318201,318301,318401].map((id,i)=>Number(tank.externalId)===3004416
            ? '/html5/kurama/'+keys[i]+'.webp'
            : assets.get(assets.garage.skills[id+':1']?.icon)?.url);
          t={...t,skills:skills.filter(Boolean),img:assets.get(assets.garage.tanks[t.id]?.microIcon)?.url||t.img};
        } else if(t.id===10000056&&assets?.garage&&Number(tank.externalId)===3005616){
          const skills=[assets.get(assets.garage.skills['331101:1']?.icon)?.url,'/html5/deku/icon_e.webp?v=1','/html5/deku/icon_space.webp?v=1','/html5/deku/icon_r.webp?v=1'];
          t={...t,skills:skills.filter(Boolean),img:assets.get(assets.garage.tanks[t.id]?.microIcon)?.url||t.img};
        } else if(t.id===10000067&&assets?.garage&&Number(tank.externalId)===3006716){
          const skills=['01','02','03','04'].map(n=>'/html5/trieuvan/icon/skill_zhaoyun'+n+'.jpg?v=1');
          t={...t,skills,img:assets.get(assets.garage.tanks[t.id]?.microIcon)?.url||t.img};
        } else if(t.id===10000093&&assets?.garage&&Number(tank.externalId)===3009316){
          const skills=['/html5/sasuke/icon/buff_zuozhu03.jpg?v=1','/html5/sasuke/icon/skill_zuozhu01.jpg?v=1','/html5/sasuke/icon/skill_zuozhu04.jpg?v=1','/html5/sasuke/icon/skill_zuozhu02.jpg?v=1'];
          t={...t,skills:skills.filter(Boolean),img:assets.get(assets.garage.tanks[t.id]?.microIcon)?.url||t.img};
        }
        const key=[t.id,lv,tank.externalId,meta?.revision,!!assets?.garage,!!displayStats].join('/');
        if(active===key)return;
        active=key;
        disposeModels();
        const stats=assets?.garage&&displayStats?.(assets.garage,tank);
        const attackKey=assets?.garage?.tanks?.[t.id]?.type===1?'iAttack':'iEgAtk';
        const bars=['iHp',attackKey,'iSpeed','nFireRange'].map((field,i)=>{
          const value=stats?.[field];
          const width=value>0?Math.min(100,value/[6000,800,300,900][i]*100):0;
          const label=['HP','Sát thương','Tốc độ','Tầm xa'][i];
          return `<div class="pt-stat" title="${label}: ${value??'—'}" aria-label="${label}: ${value??'—'}"><b style="width:${width}%"></b></div>`;
        }).join('');
        panels.querySelector('.pt-show').innerHTML=`<h2>${t.name}</h2><small>${lv}　⌖ ${labels[t.cat]||''}</small>
          <div class="pt-hero">${img(t.img,t.name)}</div>
          <div class="pt-bars">${bars}</div>
          <div class="pt-skills">${t.skills.slice(0,4).map(s=>img(s)).join('')}</div>`;
        const skins=panels.querySelector('.pt-skins');
        const clock=ui?.client?.lastClock;
        const now=clock?clock.packet.serverTimeSeconds+(performance.now()-clock.receivedAt)/1000:Date.now()/1000;
        const rows=assets?.garage&&gallery?gallery(assets.garage,meta,tank,assets.presentation,now):[];
        if(tank.externalId&&!rows.some(r=>r.externalId===tank.externalId)&&assets?.garage)
          rows.unshift({externalId:tank.externalId,name:'Đang dùng',active:true,owned:true});
        const choices=rows.length
          ?rows
          :[
            {name:'Mặc định',url:t.img,owned:true,usable:true,active:true},
            ...Object.values(t.skins).map((url,i)=>({url,name:'Skin '+(i+1),owned:false,usable:false,active:false}))
          ];
        const canEquip=skin=>preview||(skin.owned!==false&&skin.usable!==false);
        let selected=choices.findIndex(s=>s.active&&canEquip(s));
        if(selected<0)selected=Math.max(0,choices.findIndex(s=>canEquip(s)));
        skins.innerHTML='<button class="arrow" aria-label="Skin trước">‹</button><div class="pt-skin-list"></div><button class="arrow" aria-label="Skin sau">›</button>';
        const strip=skins.querySelector('.pt-skin-list');
        const hero=panels.querySelector('.pt-hero');
        function portrait(host,skin){
          const old=host.querySelector('.m8-portrait');
          if(old){old.dispose?.();models.delete(old)}
          if(skin.url){
            host.innerHTML=img(skin.url);
            return;
          }
          const box=document.createElement('span');
          box.className='pt-model';
          const look={...tank,externalId:skin.externalId};
          const node=assets.createPortrait(skin.externalId,{size:200,tank:look,animate:false,clearEffect:true});
          models.add(node);
          box.append(node);
          host.replaceChildren(box);
        }
        for(const [i,skin] of choices.entries()){
          const owned=canEquip(skin);
          const b=document.createElement('button');
          b.className='pt-skin';
          b.dataset.equipped=String(owned&&!!skin.active);
          b.dataset.owned=String(owned);
          b.setAttribute('aria-pressed',String(owned&&i===selected));
          const title=skin.name||'Skin '+(i+1);
          b.title=title+(owned?(skin.active?' · Đang dùng':' · Bấm để trang bị'):' · Chưa sở hữu');
          if(!owned){
            b.disabled=true;
            b.setAttribute('aria-disabled','true');
            b.tabIndex=-1;
          }
          portrait(b,skin);
          const name=document.createElement('span');
          name.className='pt-name';name.textContent=title;
          b.append(name);
          if(owned){
            b.onclick=async()=>{
              for(const el of strip.children)el.setAttribute('aria-pressed',String(el===b));
              portrait(hero,skin);
              if(preview||!ui?.client?.equipTankSkin||!tank?.uuid)return;
              const extId=Number(skin.externalId||0);
              const skinUuid=(skin.equipmentToken!==undefined&&skin.equipmentToken!==null)
                ?String(skin.equipmentToken)
                :skin.itemUuid
                  ?String(skin.itemUuid)
                  :(skin.levelLook||skin.isLevelLook||skin.kind==='level-look')
                    ?(extId?'level-look:'+extId:'')
                    :(extId&&i>0&&!skin.isBase&&!skin.isDefault?'skin-'+extId:'');
              b.disabled=true;
              try{
                const gate=ui.client?.gate;
                if(gate&&encodeEquipSkinFn){
                  const after=gate.sequence||0;
                  gate.send(encodeEquipSkinFn(tank.uuid,skinUuid));
                  const pkt=await Promise.race([
                    gate.until(h=>h.find(p=>p.sequence>after&&((p.type==='tankInstanceUpdated'&&p.tank?.uuid===tank.uuid&&p.op===10)||(p.type==='systemError'&&p.requestId===207)||(p.type==='tankOperationFailed'&&p.tankUuid===tank.uuid))),'đổi ngoại hình tank'),
                    new Promise((_,rej)=>setTimeout(()=>rej(new Error('Quá thời gian phản hồi đổi skin.')),4000))
                  ]);
                  if(pkt?.type==='systemError'){
                    throw new Error(pkt.params?.join('\n')||'Không thể đổi skin lúc này.');
                  }
                  if(pkt?.type==='tankOperationFailed'){
                    throw new Error('Không thể trang bị skin này.');
                  }
                }else if(ui.client?.equipTankSkin){
                  await ui.client.equipTankSkin(tank.uuid,skinUuid);
                }
                for(const el of strip.children)el.dataset.equipped=String(el===b);
                for(const row of choices)row.active=(row===skin);
                if(tank)tank.externalId=extId;
                ui.renderSelection?.();
              }catch(err){
                console.warn('Đổi skin thất bại:',err);
                ui.showNotice?.(err?.message||'Không thể đổi skin lúc này.');
              }finally{
                b.disabled=false;
              }
            };
          }
          strip.append(b);
        }
        portrait(hero,choices[selected]);
        const back=strip.previousElementSibling,next=strip.nextElementSibling;
        function scroll(dir){
          strip.scrollLeft+=dir*130;
          back.disabled=strip.scrollLeft<=3;
          next.disabled=strip.scrollLeft+strip.clientWidth>=strip.scrollWidth-3;
        }
        back.onclick=()=>scroll(-1);
        next.onclick=()=>scroll(1);
        scroll(Math.max(0,selected-1));
      }
      if(preview){
        let category=0,pick=byId(10000001),locked=false;
        const order=[1,88,106,47,92,56,19,90,110,71,62,97,113,87,86];
        const all=[...order.map(i=>byId(10000000+i)),...tanks.filter(t=>!order.includes(t.id%1000))];
        const search=root.querySelector('input');
        const lock=root.querySelector('.m8-confirm-btn');
        const fold=s=>s.normalize('NFD').replace(/\p{M}/gu,'').toLowerCase().replaceAll('đ','d');
        function draw(){
          const list=all.filter(t=>(!category||(category===4?!t.cat:t.cat===category))&&fold(t.name).includes(fold(search.value.trim())));
          const win=grid.firstElementChild;
          win.style.height=Math.ceil(list.length/5)*102+'px';
          win.innerHTML=list.map((t,i)=>`<button title="${t.name}" aria-label="${t.name} · Lv.6" data-tank-id="${t.id}" class="m8-select-tank ${t===pick?'selected':''}" style="left:${i%5*102}px;top:${Math.floor(i/5)*102}px" ${locked?'disabled':''}>${img(t.img,t.name,'pt-tank')}</button>`).join('')||'<p>Không tìm thấy tank</p>';
          buttons.forEach((b,i)=>b.setAttribute('aria-pressed',i===category));
          const row=(t,name,self=false)=>`<article class="m8-selection-player ${self?'is-self':''} ${!self||locked?'is-locked':''}">${img(t.img,t.name,'pt-head')}<strong>${name}</strong></article>`;
          const botRow=(id,i)=>{const t=byId(10000000+id);return row(t,'Bot '+t.name+' #'+i)};
          root.querySelector('.m8-selection-roster-left').innerHTML=row(pick,'DũngCảm',true)+[47,56,62,87].map((id,i)=>botRow(id,i+1)).join('');
          root.querySelector('.m8-selection-roster-right').innerHTML=row(all[2],'danchoi36')+[92,86,88,71].map((id,i)=>botRow(id,i+5)).join('');
          show(pick,'Lv.6');
          updatePage();
        }
        buttons.forEach((b,i)=>b.onclick=()=>{category=i;grid.scrollTop=0;draw()});
        search.oninput=()=>{grid.scrollTop=0;draw()};
        grid.onclick=e=>{const b=e.target.closest('button');if(b&&!locked){pick=byId(b.dataset.tankId);draw()}};
        lock.onclick=()=>{locked=!locked;lock.classList.toggle('is-locked',locked);draw()};
        panels.insertAdjacentHTML('beforeend','<div class="pt-guild">'+['Tăng Tốc','Lá Chắn','Hồi Phục','Cường Hóa','Trói Buộc'].map((n,i)=>`<button class="${i?'':'chosen'}">${img(art+'gskill_'+(i+1)+'.png')}${n}</button>`).join('')+'</div>');
        panels.querySelectorAll('.pt-guild button').forEach(b=>b.onclick=()=>{
          panels.querySelector('.chosen').classList.remove('chosen');b.classList.add('chosen');
        });
        preview.addEventListener('pt-assets',()=>show(pick,'Lv.6'));
        draw();
      }else{
        // Keep the original client's delegated listeners and virtualized grid intact.
        panels.insertAdjacentHTML('afterbegin','<div class="pt-live-info"><span>Kỹ năng đang dùng</span></div>');
      }
      return ()=>{
        updatePage();
        root.querySelectorAll('.m8-sel-cat-btn').forEach((b,i)=>buttons[i]?.setAttribute('aria-pressed',b.getAttribute('aria-pressed')));
        const ui=clients.get(root);
        const id=ui?.state?.play?.selection?.selectedTankId;
        const guild=root.querySelector('.m82-selection-guild-icon');
        const guildText=panels.querySelector('.pt-live-info span');
        if(guildText&&guild){
          const text=guild.getAttribute('aria-label')||'Chọn kỹ năng';
          if(guildText.textContent!==text)guildText.textContent=text;
        }
        if(id&&!ui.confirm.classList.contains('is-ban-mode')){
          const tank=ui.state.meta.tanks.find(t=>t.tankId===id);
          show(byId(id),'Lv.'+(tank?.level||1));
        }
        for(const b of grid.querySelectorAll('[data-tank-id]')){
          const lv=b.getAttribute('aria-label')?.match(/Lv\.\d+/)?.[0]||'';
          if(b.dataset.lv!==lv)b.dataset.lv=lv;
          const pos=Math.round(parseFloat(b.style.left)/102)+5*(Math.round(parseFloat(b.style.top)/102)%2);
          if(b.dataset.cell!==String(pos))b.dataset.cell=String(pos);
          if((!id&&b.matches(".selected"))||b.matches(".is-ban-target"))show(byId(b.dataset.tankId),lv);
        }
      };
    }
    let refresh;
    function scan(){
      raf=0;
      const root=preview||document.querySelector('.m8-content');
      const grid=root?.querySelector('.m8-selection-grid');
      if(!grid){
        if(lastGrid){
          cleanup?.();cleanup=null;
          root?.classList.remove('bb-pt-root');
          root?.querySelectorAll('.pt-frame,.pt-panels').forEach(el=>el.remove());
          lastGrid=refresh=active=null;
        }
        return;
      }
      if(grid!==lastGrid)refresh=mount(root,grid);
      refresh();
    }
    if(preview)preview.addEventListener("pt-assets",scan);
    new MutationObserver(records=>{
      if(!preview&&!lastGrid&&!document.querySelector('.m8-selection-grid'))return;
      if(!raf&&records.some(r=>!r.target.closest?.('.pt-panels')))raf=requestAnimationFrame(scan);
    }).observe(document.body,{subtree:true,childList:true,attributes:true,attributeFilter:['aria-pressed','aria-label']});
    scan();
  }
})();
