import {M81332Connection} from './m81332_economy_connection.js';
import {ROOMS_REQUEST,encodeRoomsRequest,createRoomsState,applyRoomsReply,roomSeat,isManagedWaitingRoom} from './m81337_rooms_protocol.js';
import {hideAfkBanner,showConduct} from './m81406_conduct.js';
import {safeRandomUUID} from './background_ticker.js';

/** Native create / join / room operation / start: a refusal arrives as a system error for that request. */
const ROOM_REQUESTS=new Set([600,601,602,610]);
const allPhases=['lobby','room','selecting','loading','scene'];
const actionsPhases=action=>['status','subscribe','list'].includes(action)?allPhases
  :action==='rank_draft'?['selecting']
  :['join','accept','rank_team_create'].includes(action)?['lobby']
    :['decline','rank_queue','rank_cancel','rank_accept','rank_decline'].includes(action)?['lobby','room']:['room'];

/** Shared-room metadata and commands. Only native packets move play.phase. */
export class M81337Connection extends M81332Connection{
  emptyState(){return {...super.emptyState(),multiplayer:createRoomsState()};}
  withOutside(snapshot){return {...super.withOutside(snapshot),multiplayer:this.cachedView('multiplayer',this.state.multiplayer,structuredClone)};}
  async connect(credentials=null,automatic=false){
    const expected=this.generation+1,ok=await super.connect(credentials,automatic);
    if(ok&&this.generation===expected&&this.state.phase==='ready'){
      try{
        await this.roomCommand('status');
        if(this.generation===expected&&this.state.phase==='ready'&&this.state.play.phase==='lobby')await this.refreshHall();
      }
      catch(error){if(this.generation===expected){this.state.play.error=error.message;this.update();}}
    }
    return ok;
  }
  receive(packet,role,generation){
    if(generation!==this.generation)return;
    if(role==='GATE'&&packet.type==='multiplayerRooms'){
      const value=packet.rooms,pending=this.roomRequests?.get(value.request_id);
      if(value.action==='changed'||pending?.generation===generation
          &&pending.accountId===this.state.accountId&&pending.action===value.action)
        this.state.multiplayer=applyRoomsReply(this.state.multiplayer,value);
    }
    if(role==='GATE'){
      if(packet.type==='conduct')showConduct(packet.notice);
      else if(['backToMain','roomEntered','battleStart'].includes(packet.type))hideAfkBanner();
      const old=this.state.multiplayer,mine=this.state.accountId;
      if(packet.type==='backToMain'||packet.type==='roomOp'
          &&([1,20].includes(packet.op)&&packet.target===mine||packet.op===1&&packet.startAccountId===mine))
        this.state.multiplayer={...old,revision:old.revision+1,room:null,queue:{active:false,status:'idle',wait_remaining_ms:0,accept:null}};
      else if(packet.type==='roomEntered'&&old.room&&old.room.room_id===packet.roomId)
        this.state.multiplayer={...old,revision:old.revision+1,room:{...old.room,phase:'waiting'},queue:{active:false,status:'idle',wait_remaining_ms:0,accept:null}};
      else if(['prebattle','battleStart'].includes(packet.type))
        this.state.multiplayer={...old,revision:old.revision+1,room:old.room?{...old.room,phase:packet.type==='prebattle'?'selecting':'battle'}:null,
          queue:{active:false,status:'idle',wait_remaining_ms:0,accept:null}};
    }
    super.receive(packet,role,generation);
  }
  async request(gate,frame,accept,description,timeout){
    const id=frame[2]|frame[3]<<8;
    if(!ROOM_REQUESTS.has(id))return super.request(gate,frame,accept,description,timeout);
    const refused=p=>p.type==='systemError'&&p.requestId===id;
    const packet=await super.request(gate,frame,p=>accept(p)||refused(p),description,timeout);
    if(refused(packet)&&!accept(packet))throw new Error(packet.params?.join('\n')||'Máy chủ từ chối thao tác phòng.');
    return packet;
  }
  async roomRequest(gate,generation,action,values={}){
    const request_id=safeRandomUUID(),accountId=this.state.accountId,after=gate.sequence;
    const frame=encodeRoomsRequest(action,request_id,values);
    this.roomRequests??=new Map();this.roomRequests.set(request_id,{generation,accountId,action});
    try{
      const packet=await this.request(gate,frame,p=>p.type==='multiplayerRooms'&&p.rooms.request_id===request_id&&p.rooms.action===action
        ||p.type==='systemError'&&p.requestId===ROOMS_REQUEST,'xác nhận phòng chơi',15000);
      if(generation!==this.generation||accountId!==this.state.accountId)return null;
      if(packet.type==='systemError')throw new Error(packet.params?.join('\n')||'Máy chủ từ chối thao tác phòng.');
      if(!packet.rooms.ok){const error=new Error(packet.rooms.error.message);error.code=packet.rooms.error.code;throw error;}
      if(['join','accept','rank_team_create'].includes(action)&&packet.rooms.room){
        const roomId=packet.rooms.room.room_id;
        await gate.until(history=>history.find(p=>p.sequence>after&&p.type==='roomEntered'&&p.roomId===roomId),
          'xác nhận vào phòng từ máy chủ');
      }
      if(action==='leave'&&this.state.play.phase==='room')
        await gate.until(history=>history.find(p=>p.sequence>after&&(p.type==='backToMain'
          ||p.type==='roomOp'&&p.op===1&&(p.startAccountId===accountId||p.target===accountId))),
        'xác nhận rời phòng từ máy chủ');
      return packet.rooms;
    }finally{this.roomRequests.delete(request_id);}
  }
  roomCommand(action,values={}){
    return this.action('rooms-'+action,actionsPhases(action),(gate,generation)=>this.roomRequest(gate,generation,action,values));
  }
  async ensureRoomSupport(){if(!this.state.multiplayer.received)await this.roomCommand('status');}
  requireNoRankQueue(){if(this.state.multiplayer.queue.active)throw new Error('Hủy tìm trận rank trước khi vào phòng thường.');}
  async createRoom(){this.requireNoRankQueue();await this.ensureRoomSupport();return super.createRoom();}
  async quickJoinRoom(){this.requireNoRankQueue();await this.ensureRoomSupport();return super.quickJoinRoom();}
  async joinRoom(roomId){this.requireNoRankQueue();await this.ensureRoomSupport();return super.joinRoom(roomId);}
  async joinRoomCode(code,camp){this.requireNoRankQueue();await this.ensureRoomSupport();return this.roomCommand('join',{code,...(camp==null?{}:{camp})});}
  setReady(ready){return isManagedWaitingRoom(this.state.multiplayer,this.state.play)?this.roomCommand('ready',{ready:!!ready}):super.setReady(ready);}
  async leaveRoom(){
    if(!isManagedWaitingRoom(this.state.multiplayer,this.state.play))return super.leaveRoom();
    const generation=this.generation;await this.roomCommand('leave');
    if(generation===this.generation&&this.state.phase==='ready'&&this.state.play.phase==='lobby')await this.refreshHall();
  }
  changeRoomCamp(){
    if(!isManagedWaitingRoom(this.state.multiplayer,this.state.play))return super.changeRoomCamp();
    const self=roomSeat(this.state.multiplayer,this.state.accountId);
    if(!self)throw new Error('Không tìm thấy chỗ của bạn trong phòng.');
    return this.moveRoomPlayer(self.account_id,3-self.camp);
  }
  currentManagedRoom(){
    if(!isManagedWaitingRoom(this.state.multiplayer,this.state.play))throw new Error('Phòng không còn ở bước chờ.');
    return this.state.multiplayer.room;
  }
  moveRoomPlayer(account_id,camp){const room=this.currentManagedRoom();return this.roomCommand('team',{account_id,camp,revision:room.revision});}
  removeRoomSeat(slot,expectedAccountId){
    const room=this.currentManagedRoom(),seat=room.seats.find(row=>row.slot===slot);
    if(!seat||seat.kind==='empty'||seat.account_id!==expectedAccountId)throw new Error('Vị trí đã thay đổi; hãy chọn lại.');
    return this.roomCommand(seat.kind==='bot'?'remove_bot':'kick',{slot,expected_account_id:expectedAccountId,revision:room.revision});
  }
  addRoomBot(camp){
    const room=this.currentManagedRoom(),setup=this.state.play.setup;
    return this.roomCommand('add_bot',{camp,level:Number(setup?.enemies?.[0]||setup?.allies?.[0]||5),revision:room.revision});
  }
  setRoomBotAI(camp,bot_ai){const room=this.currentManagedRoom();return this.roomCommand('bot_policy',{camp,bot_ai,revision:room.revision});}
  setRoomMap(mode){const room=this.currentManagedRoom();return this.roomCommand('set_map',{mode,revision:room.revision});}
  inviteRoomPlayer(account_id,camp){this.currentManagedRoom();return this.roomCommand('invite',{account_id,camp});}
  acceptRoomInvitation(invite_id){this.requireNoRankQueue();return this.roomCommand('accept',{invite_id});}
  declineRoomInvitation(invite_id){return this.roomCommand('decline',{invite_id});}
  async startRanked(){await this.ensureRoomSupport();return this.roomCommand('rank_queue');}
  async startRankedImmediate(){await this.ensureRoomSupport();return super.startRanked();}
  async acceptRankedMatch(reservation_id){await this.ensureRoomSupport();return this.roomCommand('rank_accept',{reservation_id});}
  /** Not an exclusive `action`: chatting must never make a last-second lock wait. */
  async draftCommand(values){
    if(!this.gate||this.state.phase!=='ready'||this.state.play.phase!=='selecting')return null;
    return this.roomRequest(this.gate,this.generation,'rank_draft',values);
  }
  async declineRankedMatch(reservation_id){await this.ensureRoomSupport();return this.roomCommand('rank_decline',{reservation_id});}
  async createRankedTeam(){this.requireNoRankQueue();await this.ensureRoomSupport();return this.roomCommand('rank_team_create');}
  cancelRanked(){return this.roomCommand('rank_cancel');}
}
