import {element} from './m8_ui_helpers.js';

const ARROW=16;
/** Makes a drawn scroll bar work: draggable thumb, click on the track for a page, hold an arrow to keep going.
 * `root` is `height` stage units tall. The list fires `rows` when its length changes without new children. */
export function attachListScrollbar(root,list,{height,up=null,down=null,block=null}){
  const track=height-ARROW*2-2,thumb=element('i',null,'m84-flow-scroll-thumb');
  if(block)thumb.style.backgroundImage=`url("${block.url}")`;
  root.append(thumb);root.classList.add('is-live');
  let size=0,range=0,frame=0;
  const place=()=>{if(range>0)thumb.style.transform=`translateY(${ARROW+Math.min(1,list.scrollTop/range)*(track-size)}px)`;};
  const sync=()=>{
    frame=0;range=list.scrollHeight-list.clientHeight;thumb.hidden=range<2;if(thumb.hidden)return;
    size=Math.max(36,Math.round(track*list.clientHeight/list.scrollHeight));thumb.style.height=`${size}px`;place();
  };
  const later=()=>{frame||=requestAnimationFrame(sync);};
  list.addEventListener('scroll',place,{passive:true});list.addEventListener('rows',later);
  new MutationObserver(later).observe(list,{childList:true});
  /** move(dy) runs while the pointer is down; dy is in stage units (the stage itself is scaled). */
  const hold=(event,move,end)=>{
    event.preventDefault();const target=event.currentTarget,from=event.clientY,scale=root.getBoundingClientRect().height/height||1;
    const onMove=e=>move((e.clientY-from)/scale),ends=['pointerup','pointercancel','lostpointercapture'];
    const stop=()=>{target.removeEventListener('pointermove',onMove);for(const type of ends)target.removeEventListener(type,stop);end();};
    target.addEventListener('pointermove',onMove);for(const type of ends)target.addEventListener(type,stop);
    try{target.setPointerCapture(event.pointerId);}catch{/* the pointer is already up */}
  };
  thumb.addEventListener('pointerdown',event=>{
    const start=list.scrollTop;thumb.classList.add('is-held');
    hold(event,dy=>{list.scrollTop=start+dy/Math.max(1,track-size)*range;},()=>thumb.classList.remove('is-held'));
  });
  root.addEventListener('pointerdown',event=>{
    if(thumb.hidden||[thumb,up,down].some(node=>node?.contains(event.target)))return;
    list.scrollTop+=(event.clientY<thumb.getBoundingClientRect().top?-1:1)*list.clientHeight*.9;
  });
  for(const [node,way] of [[up,-1],[down,1]])node?.addEventListener('pointerdown',event=>{
    const from=list.scrollTop,began=performance.now();
    let run=requestAnimationFrame(function go(now){list.scrollTop=from+way*(33+Math.max(0,now-began-250)*.5);run=requestAnimationFrame(go);});
    hold(event,()=>{},()=>cancelAnimationFrame(run));
  });
  later();
}
