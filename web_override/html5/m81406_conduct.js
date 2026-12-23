/** Fair-play notices (server: src/conduct.rs, S60019): the AFK banner in battle and the warning / ban dialog. */
import {Reader} from './protocol.js';

export const CONDUCT=60019;
const KINDS=['warn','marked','clear','notice','ban'];

export function decodeConductPacket({msgId,payload}){
  const value=JSON.parse(new Reader(payload,msgId).string());
  if(!KINDS.includes(value?.kind)||typeof value.title!=='string'||typeof value.message!=='string'
      ||!Number.isSafeInteger(value.remaining_ms)||value.remaining_ms<0)throw new RangeError('Thông báo vi phạm từ máy chủ không hợp lệ.');
  return {msgId,type:'conduct',notice:value};
}

const clock=ms=>{const s=Math.max(0,Math.ceil(ms/1000)),two=n=>String(n).padStart(2,'0'),h=Math.floor(s/3600);
  return h?`${h}:${two(Math.floor(s/60)%60)}:${two(s%60)}`:`${two(Math.floor(s/60))}:${two(s%60)}`;};
const node=(tag,className,text='')=>{const e=document.createElement(tag);e.className=className;e.textContent=text;return e;};
/** Runs `show(left)` now and every quarter second until the time is over. */
function countdown(ms,show){
  const end=performance.now()+ms;let timer=0;
  const step=()=>{const left=end-performance.now();show(Math.max(0,left));if(left<=0)clearInterval(timer);};
  timer=setInterval(step,250);step();return ()=>clearInterval(timer);
}

let banner=null,dialog=null;
export function hideAfkBanner(){banner?.stop();banner?.root.remove();banner=null;}
function closeDialog(){dialog?.stop();dialog?.root.remove();dialog=null;}

export function showConduct({kind,title,message,remaining_ms:ms}){
  hideAfkBanner();
  if(kind==='clear')return;
  if(kind==='warn'||kind==='marked'){
    const root=node('div',`bb-afk-banner is-${kind}`),body=node('div','bb-afk-text');root.setAttribute('role','alert');
    body.append(node('strong','',title),node('span','',message));root.append(body);
    let stop=()=>{};
    if(ms>0){const left=node('b','bb-afk-count');root.prepend(left);stop=countdown(ms,rest=>{left.textContent=String(Math.ceil(rest/1000));});}
    document.body.append(root);banner={root,stop};
    return;
  }
  closeDialog();
  const root=node('div',`bb-conduct is-${kind}`),card=node('div','bb-conduct-card'),ok=node('button','bb-conduct-ok','ĐÃ HIỂU');
  card.setAttribute('role','alertdialog');card.setAttribute('aria-label',title);ok.type='button';ok.onclick=closeDialog;
  card.append(node('div','bb-conduct-icon',kind==='ban'?'⛔':'⚠'),node('h2','',title));
  let stop=()=>{};
  if(ms>0){const left=node('div','bb-conduct-clock');card.append(left);
    stop=countdown(ms,rest=>{left.textContent=rest>0?clock(rest):'HẾT THỜI GIAN CẤM';});}
  card.append(node('p','',message),ok);root.append(card);document.body.append(root);dialog={root,stop};ok.focus({preventScroll:true});
}
