/** Match results with the chat of that match (nothing from the lobby or earlier matches): beside the board when the screen is wide enough,
 * otherwise behind a button next to "Về". */
import {M86Postmatch} from './m86_postmatch.js';
import {element} from './m8_ui_helpers.js';

const STAGE_WIDTH=977,DOCK_MIN=250,DOCK_MAX=340;

export class PostmatchWithChat extends M86Postmatch {
  renderPhase(phase){
    super.renderPhase(phase);
    if(phase==='returning')return;
    if(phase==='results'&&!this.flow.model.soloPve&&window.fvnChatBus)this.openChat();else this.closeChat();
  }
  /** Called when a new battle starts: older messages do not belong to it. */
  reset(){super.reset();this.chatFrom=Number(window.fvnChatBus?.getState?.().lastId||0);}
  openChat(){
    if(this.social)return;
    const button=(label,className,click)=>{const node=element('button',label,className);node.type='button';node.onclick=click;return node;};
    this.social=element('div',null,'bb-result-social');
    this.chatToggle=button('Chat','bb-result-chat-toggle',()=>{this.chatOpen=!this.chatOpen;this.layoutChat();if(this.chatOpen)this.chatInput.focus({preventScroll:true});});
    this.chatPanel=element('section',null,'bb-result-chat');this.chatPanel.setAttribute('aria-label','Chat sau trận');
    const head=element('div',null,'bb-result-chat-tabs');head.append(element('strong','Chat trận'));this.chatOpen=false;this.chatRows=[];
    this.chatClose=button('Đóng','bb-result-chat-close',()=>{this.chatOpen=false;this.layoutChat();});this.chatClose.setAttribute('aria-label','Đóng chat');head.append(this.chatClose);
    this.chatLines=element('div',null,'bb-result-chat-log');this.chatLines.setAttribute('aria-live','polite');
    this.chatNote=element('p',null,'bb-result-chat-note');this.chatNote.setAttribute('role','status');
    const form=element('form',null,'bb-result-chat-form');this.chatInput=element('input');this.chatInput.type='text';this.chatInput.maxLength=200;this.chatInput.autocomplete='off';this.chatInput.placeholder='Chat với người trong trận...';
    const send=button('Gửi','',null);send.type='submit';form.append(this.chatInput,send);
    for(const type of ['keydown','keyup'])form.addEventListener(type,event=>{event.stopPropagation();if(type==='keydown'&&event.key==='Escape')this.chatInput.blur();});
    form.onsubmit=async event=>{
      event.preventDefault();const text=this.chatInput.value.trim();if(!text||send.disabled)return;
      send.disabled=true;const sent=await window.fvnChatBus.send({channel:'room',text});send.disabled=false;
      if(!this.social)return;
      this.chatNote.textContent=sent.ok?'':sent.error||'Không gửi được tin nhắn.';
      if(sent.ok){this.chatInput.value='';this.drawChat(true);}
    };
    this.chatPanel.append(head,this.chatLines,this.chatNote,form);this.social.append(this.chatToggle,this.chatPanel);this.root.append(this.social);
    const room=Number(this.client.state?.play?.room?.roomId||0);
    this.stopChat=window.fvnChatBus.subscribe(snap=>{
      this.chatRows=(snap.messages||[]).filter(row=>['room','team'].includes(row.channel)&&row.id>(this.chatFrom||0)&&(!room||!row.roomId||Number(row.roomId)===room));
      this.drawChat();
    });
    this.layoutChat();
  }
  drawChat(focused=false){
    if(!this.chatLines)return;
    const last=this.chatRows.at(-1)?.id||0;this.chatSeen??=last;
    if(this.chatDocked||this.chatOpen)this.chatSeen=last;
    this.chatToggle.classList.toggle('is-new',last>this.chatSeen);
    const rows=this.chatRows.slice(-40),key=`${last}:${rows.length}`;
    if(key===this.chatKey&&!focused)return;this.chatKey=key;
    this.chatLines.replaceChildren(...rows.map(row=>{const line=element('p');line.append(element('b',`${row.senderName||row.senderUser}: `),document.createTextNode(row.body));return line;}));
    if(!rows.length)this.chatLines.append(element('p','Chưa có tin nhắn nào.','is-empty'));
    this.chatLines.scrollTop=this.chatLines.scrollHeight;
  }
  layoutChat(){
    if(!this.social)return;
    this.social.style.transform=this.stage.style.transform;
    const stage=this.stage.getBoundingClientRect(),root=this.root.getBoundingClientRect(),scale=stage.width/STAGE_WIDTH||1;
    const side=(root.right-stage.right)/scale-16;
    this.chatDocked=side>=DOCK_MIN;this.social.classList.toggle('is-docked',this.chatDocked);
    this.chatPanel.style.width=this.chatDocked?`${Math.min(DOCK_MAX,side)}px`:'';
    this.chatToggle.hidden=this.chatDocked;this.chatClose.hidden=this.chatDocked;this.chatPanel.hidden=!this.chatDocked&&!this.chatOpen;
    this.chatToggle.setAttribute('aria-expanded',String(this.chatOpen));this.drawChat(true);
  }
  closeChat(){this.stopChat?.();this.stopChat=null;this.social?.remove();this.social=this.chatLines=null;this.chatSeen=undefined;}
  resize(){super.resize();this.layoutChat();}
}
