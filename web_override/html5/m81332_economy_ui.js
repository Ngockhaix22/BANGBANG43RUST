import {element,actionButton,numberText} from './m8_ui_helpers.js';
import {economyReference} from './m81332_economy_protocol.js';

export function economyProtection(item,activeUuid='',helper=false){
  if(!item||!Number.isInteger(item.extFlag)||item.extFlag<0)return 'Cờ vật phẩm chưa hợp lệ.';
  if(item.extFlag&2)return 'Đang khóa bảo vệ';
  if(item.extFlag&~17)return 'Đang dùng hoặc có trạng thái chưa hỗ trợ';
  if(item.lifeTime!==0)return 'Vật phẩm có thời hạn chưa hỗ trợ';
  if(helper&&item.uuid===activeUuid)return 'Đang làm chủ chiến';
  return '';
}

const SELL_UNIT_SILVER=100;
const DISMANTLE_UNIT_SILVER=1000;

/** Compact 3D glossy BangBang item sell (single & multi-item) / companion dismantle dialog.
 * All sales credit Bạc (silver).
 */
export class M81332EconomyDialog{
  constructor({client,kind,items=[],container=0,name=item=>'Vật phẩm '+item.templateId,onComplete=()=>{},onClose=()=>{}}){
    this.client=client;this.kind=kind;this.items=items.map(item=>structuredClone(item));this.container=container;
    this.name=name;this.onComplete=onComplete;this.onClose=onClose;this.generation=client.generation;this.accountId=client.state.accountId;
    // Per-item quantity map: single item starts at 1, multi-item defaults to full stack for fast bulk selling.
    this.quantities=new Map();
    const multi=this.kind==='sell'&&this.items.length>1;
    for(const item of this.items){
      const defQty=this.kind==='dismantle'?1:(multi?Math.max(1,Number(item.count||1)):1);
      this.quantities.set(item.uuid,defQty);
    }
    this.busy=false;this.stage='choose';this.notice='';this.preview=null;this.disposed=false;
    this.returnFocus=document.activeElement;this.root=element('div',null,'m81332-economy-shade');
    this.root.dataset.testid='economy-dialog';
    this.style=element('link');this.style.rel='stylesheet';const url=new URL('./m81332_economy.css',import.meta.url);url.search=new URL(import.meta.url).search;this.style.href=url.href;
    this.onKeyDown=event=>{
      if(event.key==='Escape'){event.preventDefault();event.stopPropagation();if(!this.busy)this.dispose();}
      if(event.key==='Tab'){
        const choices=[...this.root.querySelectorAll('button:not(:disabled),input:not(:disabled),[tabindex="0"]')],first=choices[0],last=choices.at(-1);
        if(first&&(!this.root.contains(document.activeElement)||event.shiftKey&&document.activeElement===first||!event.shiftKey&&document.activeElement===last)){
          event.preventDefault();(event.shiftKey?last:first).focus();
        }
      }
    };
    this.root.addEventListener('keydown',this.onKeyDown);
    this.root.addEventListener('click',e=>{if(e.target===this.root&&!this.busy)this.dispose();});
    document.body.append(this.style,this.root);this.render();
  }
  live(){return !this.disposed&&this.generation===this.client.generation&&this.accountId===this.client.state.accountId;}
  update(snapshot){if(!this.live()||snapshot.accountId!==this.accountId||!['lobby','room'].includes(snapshot.play?.phase))this.dispose();}
  button(label,work,id,disabled=false,variant='blue'){
    return actionButton(label,()=>{if(this.live()&&!this.busy)return work();},
      {disabled:this.busy||disabled,testId:id,className:`bb-3d-btn is-${variant}`});
  }
  qtyFor(item){
    if(this.kind==='dismantle')return 1;
    return Number(this.quantities.get(item.uuid)??1);
  }
  intent(){
    const items=this.items.map(item=>economyReference(item,this.kind==='dismantle'?5:this.container,this.qtyFor(item)));
    return {kind:this.kind,items};
  }
  async prepare(){
    if(!this.live()||this.busy)return;
    if(this.kind==='sell'){
      for(const item of this.items){
        const q=this.qtyFor(item);
        if(!Number.isSafeInteger(q)||q<1||q>item.count){
          this.notice=`Số lượng của "${this.name(item)}" phải từ 1 đến ${numberText(item.count)}.`;
          this.render();return;
        }
      }
    }
    this.busy=true;this.notice='Đang kiểm tra dữ liệu tại máy chủ…';this.render();
    try{
      const preview=await this.client.prepareEconomy(this.intent());
      if(this.live()){this.preview=preview;this.stage='confirm';this.notice='';}
    }catch(error){if(this.live())this.notice=error.message;}
    finally{if(this.live()){this.busy=false;this.render();}}
  }
  async apply(){
    if(!this.live()||this.busy||!this.preview)return;
    this.busy=true;this.notice='Đang hoàn tất giao dịch…';this.render();
    try{
      const result=await this.client.applyEconomy(this.preview);
      if(this.live()){
        this.stage='done';this.notice=economyReceiptText(result.reply.receipt);this.onComplete(result.reply.receipt);
      }
    }catch(error){if(this.live()){this.preview=null;this.stage='choose';this.notice=error.message;}}
    finally{if(this.live()){this.busy=false;this.render();}}
  }
  async reconcile(){
    if(!this.live()||this.busy)return;
    this.busy=true;this.notice='Đang kiểm tra biên nhận tại máy chủ…';this.render();
    try{
      const result=await this.client.reconcileEconomy();
      if(this.live()){
        this.stage='done';this.notice=result.status==='committed'?economyReceiptText(result.receipt)
          :'Giao dịch trước chưa được thực hiện. Túi và ví đã đồng bộ.';
        this.onComplete(result.receipt||null);
      }
    }catch(error){if(this.live())this.notice=error.message;}
    finally{if(this.live()){this.busy=false;this.render();}}
  }
  render(){
    if(this.disposed)return;
    const pending=this.client.state.economy?.pending;
    const isMulti=this.kind==='sell'&&this.items.length>1;
    const dialog=element('section',null,'m81332-economy-dialog'+(isMulti?' is-multi':''));
    dialog.setAttribute('role','alertdialog');dialog.setAttribute('aria-modal','true');dialog.setAttribute('aria-labelledby','m81332-economy-title');

    const header=element('div',null,'m81332-eco-header');
    const titleText=pending?'Kiểm tra giao dịch'
      :this.kind==='sell'?(isMulti?`BÁN ${this.items.length} VẬT PHẨM`:'BÁN VẬT PHẨM')
      :'TÁCH TRỢ THỦ';
    const title=element('h2',titleText);
    title.id='m81332-economy-title';
    const closeX=element('button','×','m81332-eco-close');
    closeX.type='button';closeX.disabled=this.busy;closeX.setAttribute('aria-label','Đóng');
    closeX.onclick=()=>{if(!this.busy)this.dispose();};
    header.append(title,closeX);
    dialog.append(header);

    const body=element('div',null,'m81332-eco-body');
    const actions=element('div',null,'m81332-eco-actions');

    if(pending){
      body.append(element('p','Kiểm tra biên nhận đã lưu để biết giao dịch trước đã hoàn tất hay chưa.','m81332-eco-hint'));
      if(pending.invalid)body.append(element('p','Bản ghi cục bộ chưa đọc được; không tự thử lại.','m81332-economy-warning'));
      actions.append(this.button('Kiểm tra kết quả',()=>this.reconcile(),'economy-reconcile',!!pending.invalid,'gold'));
    }else if(this.stage!=='done'){
      const unitPrice=this.preview?.quote?.unit_price??(this.kind==='sell'?SELL_UNIT_SILVER:DISMANTLE_UNIT_SILVER);
      const calcTotal=()=>{
        if(this.preview?.quote)return this.preview.quote.silver??this.preview.quote.gold_xu??0;
        return this.items.reduce((sum,it)=>sum+Math.max(0,Math.trunc(this.qtyFor(it)||0))*unitPrice,0);
      };
      let totalValEl=null;
      const refreshTotal=()=>{if(totalValEl)totalValEl.textContent=`+${numberText(calcTotal())} Bạc`;};

      const list=element('ul',null,'m81332-economy-items');
      const quoted=this.preview?.quote?.items;
      for(const item of this.items){
        const row=quoted?.find(r=>r.uuid===item.uuid),name=row?.name||this.name(item);
        const li=element('li',null,'m81332-eco-item-row');
        li.dataset.uuid=item.uuid;
        li.append(element('span',name,'m81332-eco-item-name'));
        if(this.stage==='choose'&&isMulti){
          const maxCnt=Math.max(1,Number(item.count||1));
          const mini=element('div',null,'m81332-eco-mini-step');
          const inp=element('input');
          inp.type='number';inp.min='1';inp.max=String(maxCnt);inp.step='1';inp.value=String(this.qtyFor(item));
          inp.disabled=this.busy;inp.setAttribute('aria-label',`Số lượng bán ${name}`);
          const setItemQty=next=>{
            const v=Math.max(1,Math.min(maxCnt,Math.trunc(Number(next)||1)));
            this.quantities.set(item.uuid,v);this.preview=null;inp.value=String(v);refreshTotal();
          };
          const mBtn=this.button('−',()=>setItemQty(this.qtyFor(item)-1),'',false,'mini');
          const pBtn=this.button('+',()=>setItemQty(this.qtyFor(item)+1),'',false,'mini');
          inp.addEventListener('input',()=>{this.quantities.set(item.uuid,Number(inp.value));this.preview=null;refreshTotal();});
          mini.append(mBtn,inp,pBtn,element('span',`/${numberText(maxCnt)}`,'m81332-eco-mini-max'));
          li.append(mini);
        }else{
          const meta=this.kind==='sell'
            ?(this.stage==='confirm'?`Bán: ${numberText(row?.quantity??this.qtyFor(item))}/${numberText(item.count)}`:`Đang có: ${numberText(item.count)}`)
            :`Lv.${row?.level??item.level} · +${row?.upgrade_level??item.upgradeLevel} · ${row?.rank??item.rank}★`;
          li.append(element('span',meta,'m81332-eco-item-meta'));
        }
        list.append(li);
      }
      body.append(list);

      if(this.stage==='choose'&&this.kind==='sell'&&!isMulti&&this.items[0]){
        const only=this.items[0];
        const maxCnt=Math.max(1,Number(only.count||1));
        const qtyRow=element('div',null,'m81332-eco-qty-row');
        qtyRow.append(element('span','Số lượng','m81332-eco-qty-label'));
        const stepper=element('div',null,'m81332-eco-stepper');
        const input=element('input');
        input.type='number';input.min='1';input.max=String(maxCnt);input.step='1';input.value=String(this.qtyFor(only));
        input.disabled=this.busy;input.dataset.testid='economy-quantity';input.setAttribute('aria-label','Số lượng bán');
        const syncQty=next=>{
          const v=Math.max(1,Math.min(maxCnt,Math.trunc(Number(next)||1)));
          this.quantities.set(only.uuid,v);this.preview=null;input.value=String(v);refreshTotal();
        };
        const minusBtn=this.button('−',()=>syncQty(this.qtyFor(only)-1),'economy-qty-minus',false,'step');
        const plusBtn=this.button('+',()=>syncQty(this.qtyFor(only)+1),'economy-qty-plus',false,'step');
        input.addEventListener('input',()=>{
          this.quantities.set(only.uuid,Number(input.value));this.preview=null;refreshTotal();
        });
        const allBtn=this.button('Tất cả',()=>syncQty(maxCnt),'economy-all-stack',false,'blue');
        stepper.append(minusBtn,input,plusBtn);
        qtyRow.append(stepper,allBtn);
        body.append(qtyRow);
      }

      const payoutBox=element('div',null,'m81332-eco-payout');
      payoutBox.append(element('span',this.kind==='sell'?`Đơn giá: ${numberText(unitPrice)} Bạc / cái`:`Đơn giá: ${numberText(unitPrice)} Bạc / trợ thủ`,'m81332-eco-unit'));
      const totalWrap=element('div',null,'m81332-economy-total');
      totalWrap.append(element('span','','m81332-eco-coin'));
      totalValEl=element('strong',`+${numberText(calcTotal())} Bạc`);
      totalWrap.append(totalValEl);
      payoutBox.append(totalWrap);
      body.append(payoutBox);

      if(this.stage==='confirm'){
        const q=this.preview?.quote;
        const sumQty=q.items.reduce((n,row)=>n+row.quantity,0);
        body.append(element('p',this.kind==='sell'
          ?`Xác nhận bán ${numberText(sumQty)} vật phẩm (${q.items.length} ô) để nhận +${numberText(calcTotal())} Bạc?`
          :`Xác nhận tách ${numberText(sumQty)} trợ thủ để nhận +${numberText(calcTotal())} Bạc?`,'m81332-economy-warning'));
        actions.append(
          this.button(this.kind==='sell'?'Xác nhận bán':'Xác nhận tách',()=>this.apply(),'economy-confirm',false,'green'),
          this.button('Chọn lại',()=>{this.stage='choose';this.preview=null;this.render();},'economy-back',false,'blue')
        );
      }else{
        actions.append(this.button(this.kind==='sell'?'Bán ngay':'Tiếp tục',()=>this.prepare(),'economy-preview',this.items.length===0,'gold'));
      }
    }

    if(this.notice){
      const status=element('p',this.notice,'m81332-economy-status'+(this.stage==='done'?' is-success':''));
      status.setAttribute('role','status');status.setAttribute('aria-live','polite');
      body.append(status);
    }

    actions.append(this.button(this.stage==='done'?'Đóng':'Hủy',()=>this.dispose(),'economy-cancel',false,this.stage==='done'?'green':'red'));
    dialog.append(body,actions);
    this.root.replaceChildren(dialog);
    (dialog.querySelector('[data-testid="economy-confirm"]')||dialog.querySelector('[data-testid="economy-preview"]')||dialog.querySelector('[data-testid="economy-cancel"]'))?.focus?.({preventScroll:true});
  }
  dispose(){if(this.disposed)return;this.disposed=true;this.root.removeEventListener('keydown',this.onKeyDown);this.root.remove();this.style.remove();this.onClose();if(this.returnFocus?.isConnected)this.returnFocus.focus?.({preventScroll:true});}
}

export function economyReceiptText(receipt){
  const q=receipt?.quote;if(!q)return 'Đã đồng bộ túi và ví theo máy chủ.';
  if(q.kind==='feed')return `Đã tăng đúng 1 cấp: ${q.previous_level} → ${q.current_level}, dùng ${numberText(q.required_count)} chip; ${q.discarded_exp?`đã bỏ ${numberText(q.discarded_exp)} EXP dư`:`giữ ${numberText(q.current_exp)} EXP dư`}.`;
  const amt=q.silver??q.gold_xu??0;
  return `${q.kind==='sell'?'Đã bán':'Đã tách'} ${numberText(q.items.reduce((n,row)=>n+row.quantity,0))} ${q.kind==='sell'?'vật phẩm':'trợ thủ'}, nhận +${numberText(amt)} Bạc!`;
}
