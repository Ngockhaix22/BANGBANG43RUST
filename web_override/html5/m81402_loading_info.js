/** Loading screen: real ping, active guild skill, avatar and rank frame of every player.
 * The delay inside S1709 is a constant on this server, so the numbers come from
 * /api/player/loading (what each client measured) and this client's own latency. */
import {M86LoadingView,battleLoadingEnemyModel} from './m86_loading.js';
import {element,assetImage,nativeText} from './m8_ui_helpers.js';

const POLL_MS=1500;
const RANKS=['','Đồng','Bạc','Vàng','Bạch Kim','Kim Cương','Chỉ Huy'];

/** Rank frame around a player card, with two lights running along it (battle_loading.css). */
export function rankFrame(type){
  const frame=element('div',null,'bb-ld-rank'),art=element('div',null,'bb-ld-rank-art');
  frame.dataset.rank=String(type);frame.setAttribute("role","img");frame.setAttribute("aria-label",`Hạng ${RANKS[type]}`);
  frame.style.setProperty('--frame',`url("/login_override/rank_frames/${type}.webp?v=1")`);
  for(const half of ['a','b']){art.append(element('i',null,`is-${half}`));frame.append(element('i',null,`is-${half}`));}
  frame.append(art);return frame;
}

export class LoadingInfoView extends M86LoadingView {
  constructor(ui){super(ui);this.live={};this.ranks??=new Map();this.poll();}
  renderRoster(state){
    super.renderRoster(state);this.infos=new Map();this.pve=!!battleLoadingEnemyModel(state.flow,this.assets);
    for(const [id,row] of this.bars){
      row.ping?.remove();row.ping=null;
      const info=element('div',null,'bb-ld-info'),skill=element('span',null,'bb-ld-info-skill'),ping=element('span',null,'bb-ld-info-ping');
      skill.hidden=ping.hidden=true;info.append(skill,ping);this.cardEls.get(id).append(info);this.infos.set(id,{skill,ping});
    }
    this.drawInfo();this.drawRanks();
  }
  drawRanks(){
    for(const [id,type] of this.ranks||[]){
      const card=this.cardEls.get(id);
      // PvE cards are hexagons with their own border: the wide frame only fits the PvP cards.
      if(card&&!this.pve&&RANKS[type]&&!card.querySelector('.bb-ld-rank')){card.classList.add('has-rank');const frame=rankFrame(type);frame.style.setProperty('--lap',`${-.7*[...this.cardEls.keys()].indexOf(id)}s`);card.prepend(frame);}
    }
  }
  update(state){this.latency=state.latencyMs;super.update(state);this.drawInfo();}
  drawInfo(){
    for(const [id,{skill,ping}] of this.infos||[]){
      const live=this.live[id],own=id===this.selfAccountId&&Number.isFinite(this.latency);
      const ms=own?Math.max(1,Math.round(this.latency)):live?.ping||0;
      ping.hidden=!ms;
      if(ms){const label=`${ms}ms`;if(ping.textContent!==label)ping.textContent=label;ping.dataset.level=ms<80?'good':ms<150?'fair':'bad';}
      const command=live?.guild_skill||0;
      if(skill.dataset.command===String(command))continue;
      skill.dataset.command=String(command);
      const row=command&&(this.assets.account?.guildSkills||[]).find(r=>r.nGuildSkillId===(command>>>4)&&r.nLevel===(command&15));
      skill.hidden=!row;skill.replaceChildren();
      if(row){skill.title=`${nativeText(row.name)} · cấp ${row.nLevel}`;skill.append(assetImage(row.icon,skill.title));}
    }
  }
  async poll(){
    try{
      const response=await fetch(`/api/player/loading${this.avatarsAt?'':'?avatars=1'}`,{cache:'no-store',credentials:'same-origin'});
      if(response.ok){const data=await response.json();if(!this.disposed&&data.players){
        for(const [id,row] of Object.entries(data.players))if(row.avatar){this.avatarsAt=true;window.bbSetLoadingAvatar?.(Number(id),row.avatar);if(row.rank)this.ranks.set(Number(id),row.rank);}
        this.live=data.players;this.drawInfo();this.drawRanks();
      }}
    }catch{}
    if(!this.disposed)this.pollTimer=setTimeout(()=>this.poll(),POLL_MS);
  }
  dispose(){this.disposed=true;clearTimeout(this.pollTimer);super.dispose();}
}
