//! WebSocket adapter for the HTML5 client (`/html5/ws?role=AUTH|GATE|CHAT`).
//! Speaks Sixcube binary framing and bridges into `GatewayState` (`LobbyManager`, `BattleHandle`, `Telemetry`).

use crate::engine::handle::PlayerInputCommand;
use crate::fixtures::{GameCatalog, DEFAULT_TANK_ID};
use crate::gateway::GatewayState;
use crate::protocol::{
    ServerMessage, SkillCooldownHud, SKILL_SLOT_E, SKILL_SLOT_R, SKILL_SLOT_SPACE,
};
use crate::sixcube::{
    self, BinReader, SixcubeFrame, SixcubeParser, CONTAINER_IDS, C_BATTLE_ENTER, C_BIND,
    C_CHAT_HEARTBEAT, C_CONFIRM_TANK, C_CREATE_ROOM, C_ENTER, C_EXIT_BATTLE, C_EXIT_BATTLE_END,
    C_HALL_REQUEST, C_JOIN_ROOM, C_LOAD_PROGRESS, C_LOGIN, C_MOVE_FORWARD, C_READY,
    C_ROOMS_REQUEST, C_ROOM_OP, C_SELECT_TANK, C_START_MATCH, C_SYNC, C_TICK, C_USE_SKILL,
    C_VERSION, HANDSHAKE_BYTES, ROOM_OP_CANCEL_READY, ROOM_OP_LEAVE, ROOM_OP_READY, S_ACT_INFO,
    S_CHAR_OPTION, S_CRYSTAL_BOARDS, S_CRYSTAL_NAMES, S_HONOR, S_HONOR_LIST, S_QQ_VIP,
    S_SYNC_SETTING, S_TANK_LOCKED, S_TANK_SELECTED, S_USE_AVATAR, S_WORLD_TRACK_CONFIRM,
};
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use tokio::net::TcpStream;
use tokio::sync::{broadcast, watch};
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::Message;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WsRole {
    Auth,
    Gate,
    Chat,
}

fn parse_role_from_uri(uri: &str) -> WsRole {
    if let Some((_, query)) = uri.split_once('?') {
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if k.eq_ignore_ascii_case("role") {
                    if v.eq_ignore_ascii_case("AUTH") {
                        return WsRole::Auth;
                    } else if v.eq_ignore_ascii_case("CHAT") {
                        return WsRole::Chat;
                    } else if v.eq_ignore_ascii_case("GATE") {
                        return WsRole::Gate;
                    }
                }
            }
        }
    }
    WsRole::Gate
}

fn direction_to_vec(direction: u8) -> (f32, f32) {
    // 0..7 = NW, N, NE, E, SE, S, SW, W; 8 = none
    match direction {
        0 => (-0.707, -0.707),
        1 => (0.0, -1.0),
        2 => (0.707, -0.707),
        3 => (1.0, 0.0),
        4 => (0.707, 0.707),
        5 => (0.0, 1.0),
        6 => (-0.707, 0.707),
        7 => (-1.0, 0.0),
        _ => (0.0, 0.0),
    }
}

pub async fn handle_ws_connection(
    stream: TcpStream,
    state: Arc<GatewayState>,
    local_port: u16,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let _ = stream.set_nodelay(true);
    let mut peer_ip = stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "unknown".into());
    let mut role = WsRole::Gate;
    let role_capture = &mut role;
    let ip_capture = &mut peer_ip;

    let ws_stream =
        match tokio_tungstenite::accept_hdr_async(stream, |req: &Request, resp: Response| {
            *role_capture = parse_role_from_uri(
                req.uri()
                    .path_and_query()
                    .map(|pq| pq.as_str())
                    .unwrap_or(""),
            );
            if let Some(ip) = req
                .headers()
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
            {
                let ip = ip.split(',').next().unwrap_or("").trim();
                if !ip.is_empty() {
                    *ip_capture = ip.chars().take(64).collect();
                }
            }
            Ok(resp)
        })
        .await
        {
            Ok(ws) => ws,
            Err(_) => return,
        };

    state.telemetry.on_connection_open();
    let (mut ws_tx, mut ws_rx) = ws_stream.split();

    // Immediately send Flash CNetConnection `00 00` handshake expected by `SixcubeStream`.
    if ws_tx
        .send(Message::Binary(HANDSHAKE_BYTES.to_vec().into()))
        .await
        .is_err()
    {
        state.telemetry.on_connection_close();
        return;
    }

    let mut parser = SixcubeParser::new();
    let mut account_id: u32 = state.alloc_player_id() as u32;
    let mut session_key: u32 = account_id.wrapping_mul(2654435761) ^ 0x5A5A_1234;
    let mut player_name = format!("pilot_{}", account_id);
    let mut battle_rx: Option<broadcast::Receiver<ServerMessage>> = None;
    let mut scene_entered = false;
    let mut active_scene_id: u32 = 0;
    let mut sent_enriched_s1708 = false;
    let mut last_cd_e: u32 = 0;
    let mut last_cd_space: u32 = 0;
    let mut last_cd_r: u32 = 0;
    let mut bound = false;
    let mut close_conn = false;
    let mut kick_rx: Option<watch::Receiver<Option<String>>> = None;
    let mut online_username = String::new();
    let (peer_tx, mut peer_rx) =
        tokio::sync::mpsc::unbounded_channel::<crate::gateway::PeerEvent>();
    let mut rank_tick = tokio::time::interval(std::time::Duration::from_millis(500));
    rank_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut ws_ping_tick = tokio::time::interval(std::time::Duration::from_secs(20));
    ws_ping_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    ws_ping_tick.tick().await;
    let mut last_rank_status = String::from("idle");
    let mut wb_conn = WorldBossConnState::default();

    loop {
        if close_conn {
            break;
        }
        if bound && kick_rx.is_none() && role == WsRole::Gate {
            // player_ops.online_connect: the gate connection now owns this profile.
            let uname = state
                .db
                .as_ref()
                .and_then(|db| {
                    db.with_conn(|c| {
                        Ok(c.query_row(
                            "SELECT username FROM characters WHERE profile_id=?1",
                            rusqlite::params![account_id as i64],
                            |r| r.get::<_, String>(0),
                        )
                        .ok())
                    })
                    .ok()
                    .flatten()
                })
                .unwrap_or_else(|| player_name.clone());
            kick_rx = Some(crate::runtime::register_online(
                account_id as u64,
                &uname,
                &peer_ip,
            ));
            state.register_peer(account_id as u64, player_name.clone(), peer_tx.clone());
            if let Some(db) = state.db.as_ref() {
                let _ = db.with_conn(|c| {
                    crate::player_ops::online_connect(c, &uname, &peer_ip);
                    Ok(())
                });
            }
            online_username = uname;
            {
                let st = state.clone();
                tokio::task::spawn_blocking(move || broadcast_online_presence(&st, 0));
            }
        }
        tokio::select! {
            Some(ev) = peer_rx.recv() => {
                match ev {
                    crate::gateway::PeerEvent::SendFrame(pkt) => {
                        if ws_tx.send(Message::Binary(pkt.into())).await.is_err() {
                            break;
                        }
                        state.telemetry.inc_messages_out();
                    }
                    crate::gateway::PeerEvent::SetActiveScene(sid) => {
                        active_scene_id = sid;
                        scene_entered = false;
                        sent_enriched_s1708 = false;
                        last_cd_e = 0;
                        last_cd_space = 0;
                        last_cd_r = 0;
                    }
                    crate::gateway::PeerEvent::AttachBattle { room_id, scene_id } => {
                        active_scene_id = scene_id;
                        scene_entered = false;
                        sent_enriched_s1708 = false;
                        last_cd_e = 0;
                        last_cd_space = 0;
                        last_cd_r = 0;
                        if let Some(h) = state.get_battle(room_id) {
                            battle_rx = Some(h.subscribe());
                        }
                    }
                }
            }
            _ = rank_tick.tick(), if bound && role == WsRole::Gate => {
                let now_u64 = sixcube::now_unix_ms();
                let due_qm: Vec<u64> = quick_match_deadlines()
                    .lock()
                    .map(|m| m.iter().filter(|(_, &dl)| now_u64 >= dl).map(|(&rid, _)| rid).collect())
                    .unwrap_or_default();
                for rid in due_qm {
                    launch_quick_match_to_pick_tank(&state, rid);
                }
                let now_ms = now_u64 as i64;
                let queue_val = {
                    let mut mm = crate::ranked_queue::global().lock().unwrap();
                    mm.queue_snapshot_json(account_id as u64, now_ms)
                };
                let cur_status = {
                    let st = queue_val.get("status").and_then(|v| v.as_str()).unwrap_or("idle");
                    let acc = queue_val
                        .get("accept")
                        .and_then(|a| a.get("accepted_ids"))
                        .map(|v| v.to_string())
                        .unwrap_or_default();
                    format!("{}:{}", st, acc)
                };
                let refused = crate::ranked_queue::global()
                    .lock()
                    .unwrap()
                    .take_decline_notice(account_id as u64, now_ms);
                if let Some(notice) = refused {
                    if ws_tx.send(Message::Binary(notice.frame().into())).await.is_err() {
                        break;
                    }
                    state.telemetry.inc_messages_out();
                }
                if cur_status != last_rank_status && !is_player_in_postmatch(account_id as u64) {
                    last_rank_status = cur_status;
                    let cur_room = state
                        .lobby
                        .list_rooms()
                        .into_iter()
                        .find(|rm| rm.players.iter().any(|p| p.player_id == account_id as u64));
                    if !cur_room
                        .as_ref()
                        .map_or(false, |rm| rm.status == crate::protocol::RoomStatus::Finished)
                    {
                        let (vis, online) = build_room_context(&state, cur_room.as_ref(), account_id as u64, &player_name);
                        let pkt = sixcube::encode_s60007_rooms_reply_with_queue(
                            "changed",
                            "",
                            cur_room.as_ref(),
                            &vis,
                            &online,
                            queue_val,
                        );
                        let pkt = match cur_room.as_ref() {
                            Some(rm) => with_rank_draft(pkt, rm, account_id as u64),
                            None => pkt,
                        };
                        if ws_tx.send(Message::Binary(pkt.into())).await.is_err() {
                            break;
                        }
                        state.telemetry.inc_messages_out();
                    }
                }
                // World Boss periodic 1s sync (shared HP, ranking, metadata, & round-close rewards).
                if wb_conn.ready {
                    let in_wb_battle = state
                        .lobby
                        .room_of_player(account_id as u64)
                        .and_then(|rid| {
                            state
                                .lobby
                                .list_rooms()
                                .into_iter()
                                .find(|rm| rm.room_id == rid)
                        })
                        .map_or(false, |rm| rm.map_id == crate::world_boss_store::MAP as u32);
                    let wb_pkts = sync_world_boss_conn(
                        &state,
                        account_id as u64,
                        &mut wb_conn,
                        false,
                        in_wb_battle,
                    );
                    for pkt in wb_pkts {
                        if ws_tx.send(Message::Binary(pkt.into())).await.is_err() {
                            break;
                        }
                        state.telemetry.inc_messages_out();
                    }
                }
            }
            _ = ws_ping_tick.tick() => {
                // Keep WebSocket alive through Cloudflare (100s idle timeout) & mobile NATs on GATE/CHAT.
                // Never kick on Pong absence because Cloudflare/Nginx may handle Ping/Pong at the edge.
                if ws_tx.send(Message::Ping(b"bb".to_vec().into())).await.is_err() {
                    break;
                }
            }
            kicked = async {
                match kick_rx.as_mut() {
                    Some(rx) => rx.changed().await.map(|_| rx.borrow().clone()),
                    None => std::future::pending().await,
                }
            } => {
                if let Ok(Some(reason)) = kicked {
                    let _ = ws_tx.send(Message::Binary(sixcube::encode_s902_error(&reason).into())).await;
                }
                break;
            }
            ws_item = ws_rx.next() => {
                match ws_item {
                    Some(Ok(Message::Binary(bytes))) => {
                        let frames = match parser.push(&bytes) {
                            Ok(f) => f,
                            Err(_) => break,
                        };
                        for frame in frames {
                            state.telemetry.inc_messages_in();
                            let prev_scene_id = active_scene_id;
                            let is_chat_hb = frame.msg_id == C_CHAT_HEARTBEAT;
                            let outbound = handle_sixcube_frame(
                                role,
                                frame,
                                &state,
                                local_port,
                                &mut account_id,
                                &mut session_key,
                                &mut player_name,
                                &mut battle_rx,
                                &mut scene_entered,
                                &mut active_scene_id,
                                &mut bound,
                                &mut close_conn,
                                &mut wb_conn,
                            );
                            if active_scene_id != prev_scene_id {
                                sent_enriched_s1708 = false;
                            }
                            if is_chat_hb {
                                let _ = ws_tx.send(Message::Pong(Vec::new().into())).await;
                            }
                            for pkt in outbound {
                                if ws_tx.send(Message::Binary(pkt.into())).await.is_err() {
                                    break;
                                }
                                state.telemetry.inc_messages_out();
                            }
                        }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        let _ = ws_tx.send(Message::Pong(data)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
            snap_res = async {
                match battle_rx.as_mut() {
                    Some(rx) => rx.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                match snap_res {
                    Ok(ServerMessage::BattleSnapshot {
                        players,
                        objective_scores,
                        fires,
                        skill_casts,
                        blown_bullets,
                        expired_bullets,
                        hp_changes,
                        kills,
                        map_id: snap_map_id,
                        ..
                    }) => {
                        if scene_entered {
                            // Emit S1564 (moves, fires, skills, hp, mp, blown/expired bullets, shields)
                            let s1564 = sixcube::encode_s1564_scene_update_full(
                                &players,
                                &fires,
                                &skill_casts,
                                &blown_bullets,
                                &expired_bullets,
                            );
                            if ws_tx.send(Message::Binary(s1564.into())).await.is_err() {
                                break;
                            }
                            state.telemetry.inc_messages_out();

                            // Emit S1605 floating damage / heal numbers when HP changed
                            if !hp_changes.is_empty() {
                                let s1605 = sixcube::encode_s1605_hp_change(&hp_changes);
                                if ws_tx.send(Message::Binary(s1605.into())).await.is_err() {
                                    break;
                                }
                                state.telemetry.inc_messages_out();
                            }

                            // Emit S1566 kill feed announcements
                            for k in &kills {
                                let s1566 = sixcube::encode_s1566_kill_event(k);
                                if ws_tx.send(Message::Binary(s1566.into())).await.is_err() {
                                    break;
                                }
                                state.telemetry.inc_messages_out();
                            }

                            // Emit S1572 skill cooldowns ONLY on state transitions (cooldown started or cleared to 0)
                            if let Some(me) = players.iter().find(|p| p.player_id == account_id as u64) {
                                for (slot, skill_id, rem_ms, prev) in [
                                    (SKILL_SLOT_E, me.cooldowns.skill_e_id, me.cooldowns.slot_e_ms, &mut last_cd_e),
                                    (SKILL_SLOT_SPACE, me.cooldowns.skill_space_id, me.cooldowns.slot_space_ms, &mut last_cd_space),
                                    (SKILL_SLOT_R, me.cooldowns.skill_r_id, me.cooldowns.slot_r_ms, &mut last_cd_r),
                                ] {
                                    let started = rem_ms > *prev;
                                    let cleared = *prev > 0 && rem_ms == 0;
                                    *prev = rem_ms;
                                    if started || cleared {
                                        let s1572 = sixcube::encode_s1572_skill_cooldown(
                                            account_id,
                                            skill_id,
                                            slot,
                                            rem_ms,
                                        );
                                        if ws_tx.send(Message::Binary(s1572.into())).await.is_err() {
                                            break;
                                        }
                                        state.telemetry.inc_messages_out();
                                    }
                                }
                            }

                            if let Some(score_id) = crate::engine::handle::camp_score_msg_id(snap_map_id) {
                                let pkt = sixcube::encode_camp_score_with_id(score_id, &objective_scores);
                                if ws_tx.send(Message::Binary(pkt.into())).await.is_err() {
                                    break;
                                }
                                state.telemetry.inc_messages_out();
                            }
                        }
                    }
                    Ok(ServerMessage::EngineFrames { profile, frames, .. }) => {
                        if profile == u64::from(account_id) {
                            // Skin effect IDs are translated per fighter inside the engine service
                            // (`Match::present`, port of `skin_effects.present_packets`).
                            for (mid, body) in frames {
                                if mid == sixcube::S_BATTLE_END && sent_enriched_s1708 {
                                    sent_enriched_s1708 = false;
                                    continue;
                                }
                                let Ok(pkt) = sixcube::encode_sixcube_frame(mid, &body) else { continue };
                                if ws_tx.send(Message::Binary(pkt.into())).await.is_err() {
                                    break;
                                }
                                state.telemetry.inc_messages_out();
                            }
                        }
                    }
                    Ok(ServerMessage::EngineSettled { room_id, result }) => {
                        // ranked_matches/match_rewards: persist this profile's row + ranked ELO + rewards,
                        // and push live S1039 currency & S1100 bag updates to the client!
                        if let Some(db) = state.db.as_ref() {
                            let pid = u64::from(account_id);
                            clear_selected_battle_tank(pid);
                            if let Some(me) = result.actors.iter().find(|a| a.account_id == pid) {
                                let is_ranked = is_ranked_battle_room(room_id)
                                    || state
                                        .lobby
                                        .list_rooms()
                                        .iter()
                                        .find(|r| r.room_id == room_id)
                                        .map(|r| {
                                            r.mode == 9
                                                || r.name.to_lowercase().contains("rank")
                                                || r.name.to_lowercase().contains("xếp hạng")
                                        })
                                        .unwrap_or(false)
                                    || crate::rank_draft::exists(room_id);
                                let is_pve = crate::pve::resolve_pve_map(result.map_id).is_ok();
                                let is_wb = result.map_id == crate::world_boss_store::MAP as u32;
                                if is_wb {
                                    // World Boss ends via S1707 -> S1017 (clean exit back to World Boss UI),
                                    // followed by S1952/S1951 state=3 + REWARD_V3 delivery + S60003 timer meta!
                                    let wb_scene = if active_scene_id != 0 {
                                        active_scene_id
                                    } else {
                                        room_id as u32
                                    };
                                    battle_rx = None;
                                    scene_entered = false;
                                    active_scene_id = 0;
                                    state.lobby.finish_battle(room_id);
                                    let _ = state.lobby.leave_room(pid);
                                    if let Some(h) = state.remove_battle(room_id) {
                                        h.stop();
                                    }
                                    let exit_1707 = sixcube::encode_s1707_scene_exit(wb_scene, account_id);
                                    let _ = ws_tx.send(Message::Binary(exit_1707.into())).await;
                                    state.telemetry.inc_messages_out();
                                    let back_1017 = sixcube::encode_s1017_back_to_main();
                                    let _ = ws_tx.send(Message::Binary(back_1017.into())).await;
                                    state.telemetry.inc_messages_out();
                                    let wb_pkts = sync_world_boss_conn(&state, pid, &mut wb_conn, true, false);
                                    for pkt in wb_pkts {
                                        let _ = ws_tx.send(Message::Binary(pkt.into())).await;
                                        state.telemetry.inc_messages_out();
                                    }
                                    continue;
                                }
                                let won = result.winner != 0 && result.winner == me.camp;
                                if let Err(e) = db.with_conn(|c| {
                                    crate::match_rewards::record_match_completion(
                                        c,
                                        pid,
                                        &result,
                                        &result.match_uuid,
                                        is_ranked,
                                    )
                                }) {
                                    eprintln!("[match_rewards] record_match_completion failed pid={} match={} ranked={}: {}", pid, result.match_uuid, is_ranked, e);
                                }
                                let (exp_gain, ranked_silver_gain): (i32, i32) = db
                                    .with_conn(|c| {
                                        let p = crate::match_rewards::match_reward_payload(c, pid, &result.match_uuid);
                                        let exp = p
                                            .get("exp")
                                            .and_then(|e| e.get("expGained"))
                                            .and_then(|v| v.as_i64())
                                            .unwrap_or(if won { 350 } else { 180 }) as i32;
                                        let r_silver = p
                                            .get("rankedSilver")
                                            .and_then(|v| v.as_i64())
                                            .unwrap_or(0) as i32;
                                        Ok((exp, r_silver))
                                    })
                                    .unwrap_or((if won { 350 } else { 180 }, 0));
                                let silver_gain: i32 = if is_ranked {
                                    ranked_silver_gain
                                } else if !is_pve {
                                    let s = if won { 5000 } else { 2500 };
                                    let _ = db.with_conn(|c| {
                                        if let Some(mut cur) = crate::py_storage::read_wallet(c, pid) {
                                            cur[1] += s as i64;
                                            let _ = crate::py_storage::write_wallet(c, pid, cur);
                                        }
                                        Ok(())
                                    });
                                    s
                                } else {
                                    0
                                };
                                let mut my_rewards = sixcube::ActorSettleRewards {
                                    team_merit: 0,
                                    old_elo: 0,
                                    new_elo: 0,
                                    elo_section: 0,
                                    exp_gain,
                                    silver_gain,
                                };
                                // Grant Guild contribution (Cống Hiến Guild) if player is in a Guild
                                let guild_merit_add: i16 = if won { 60 } else { 30 };
                                let in_guild = db
                                    .with_conn_mut(|c| {
                                        let row: Option<String> = c
                                            .query_row(
                                                "SELECT data FROM guild_members WHERE profile=?1",
                                                rusqlite::params![pid as i64],
                                                |r| r.get(0),
                                            )
                                            .ok();
                                        if let Some(dstr) = row {
                                            let mut mdata: serde_json::Value =
                                                serde_json::from_str(&dstr).unwrap_or_else(|_| serde_json::json!({}));
                                            let m = mdata.get("merit").and_then(|v| v.as_i64()).unwrap_or(0) + guild_merit_add as i64;
                                            let am = mdata.get("all_merit").and_then(|v| v.as_i64()).unwrap_or(0) + guild_merit_add as i64;
                                            mdata["merit"] = serde_json::json!(m);
                                            mdata["all_merit"] = serde_json::json!(am);
                                            let _ = c.execute(
                                                "UPDATE guild_members SET data=?1 WHERE profile=?2",
                                                rusqlite::params![mdata.to_string(), pid as i64],
                                            );
                                            return Ok(true);
                                        }
                                        Ok(false)
                                    })
                                    .unwrap_or(false);
                                if in_guild {
                                    my_rewards.team_merit = guild_merit_add;
                                }
                                if is_ranked {
                                    let outcome = if result.winner == 0 {
                                        crate::ranked::RankOutcome::Draw
                                    } else if result.winner == me.camp {
                                        crate::ranked::RankOutcome::Win
                                    } else {
                                        crate::ranked::RankOutcome::Loss
                                    };
                                    if let Ok(rr) = crate::ranked::record_ranked_match(db, pid, outcome, result.surrendered, None) {
                                        my_rewards.old_elo = rr.old_rating.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                                        my_rewards.new_elo = rr.new_rating.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                                        my_rewards.elo_section = crate::ranked::section_for_rating(rr.new_rating).id as u8;
                                    }
                                } else if is_pve {
                                    let room_req_map = state
                                        .lobby
                                        .list_rooms()
                                        .iter()
                                        .find(|r| r.room_id == room_id)
                                        .map(|r| r.map_id)
                                        .unwrap_or(result.map_id);
                                    let pve_diff = crate::pve::resolve_pve_map(room_req_map)
                                        .map(|(_, d)| d)
                                        .unwrap_or(0);
                                    if won {
                                        let _ = crate::pve::complete_pve_match_win(
                                            db,
                                            pid,
                                            room_req_map,
                                            pve_diff,
                                            &result.match_uuid,
                                        );
                                    }
                                    let _ = ws_tx
                                        .send(Message::Binary(crate::pve::encode_s1304_pve_cities(db, pid).into()))
                                        .await;
                                    state.telemetry.inc_messages_out();
                                    let _ = ws_tx
                                        .send(Message::Binary(crate::pve::encode_s1027_pve_thew(db, pid).into()))
                                        .await;
                                    state.telemetry.inc_messages_out();
                                }
                                // Send enriched S1708 for PvP/Ranked with real ĐIỂM XH, NHẬN BẠC, EXP, and CỐNG HIẾN GUILD!
                                if !is_pve && active_scene_id != 0 {
                                    let mut rw_map = std::collections::HashMap::new();
                                    rw_map.insert(pid, my_rewards);
                                    let enriched_1708 = sixcube::encode_s1708_settlement_with_rewards(
                                        active_scene_id,
                                        &result,
                                        is_ranked,
                                        &rw_map,
                                    );
                                    let _ = ws_tx.send(Message::Binary(enriched_1708.into())).await;
                                    state.telemetry.inc_messages_out();
                                    sent_enriched_s1708 = true;
                                }
                                // Push updated character level/EXP (S85), currency (S1039) & reward bags (S1100)
                                if let Ok(Some((nl, ne))) = db.with_conn(|c| {
                                    Ok(crate::match_rewards::apply_character_exp(c, pid, 0)
                                        .ok()
                                        .and_then(|v| {
                                            Some((
                                                v.get("newLevel")?.as_i64()?,
                                                v.get("newExp")?.as_i64()?,
                                            ))
                                        }))
                                }) {
                                    for pkt in crate::match_rewards::level_update_packets(nl, ne) {
                                        let _ = ws_tx.send(Message::Binary(pkt.into())).await;
                                        state.telemetry.inc_messages_out();
                                    }
                                }
                                if let Ok(Some(w)) = db.with_conn(|c| Ok(crate::py_storage::read_wallet(c, pid))) {
                                    let cur = crate::db::CurrencyState {
                                        cash: w[0],
                                        golden: w[1],
                                        silver: w[2],
                                        honor: w[3],
                                        crystal: w[4],
                                        present_point: w[5],
                                    };
                                    let _ = ws_tx
                                        .send(Message::Binary(sixcube::encode_s1039_currency_updated(&cur).into()))
                                        .await;
                                    state.telemetry.inc_messages_out();
                                }
                                for cid in [2u32, 3u32, 5u32] {
                                    let bag = db.load_bag_container(pid, cid);
                                    let _ = ws_tx
                                        .send(Message::Binary(sixcube::encode_s1100_container_rows(cid, &bag).into()))
                                        .await;
                                    state.telemetry.inc_messages_out();
                                }
                            }
                        }
                    }
                    Ok(ServerMessage::BattleFinished { result, .. }) => {
                        // Native settlement: the client shows the result screen and
                        // returns to the room/lobby itself (pk_rules.finish → S1708).
                        battle_rx = None;
                        // ranked_matches._settle: persist before publishing S1708.
                        if let Some(db) = state.db.as_ref() {
                            let pid = u64::from(account_id);
                            let _ = db.with_conn(|c| {
                                crate::match_rewards::record_match_completion(c, pid, &result, &result.match_uuid, false)
                            });
                        }
                        if active_scene_id != 0 {
                            let pkt = sixcube::encode_s1708_settlement(active_scene_id, &result, false);
                            let _ = ws_tx.send(Message::Binary(pkt.into())).await;
                            state.telemetry.inc_messages_out();
                        }
                        active_scene_id = 0;
                    }
                    Ok(ServerMessage::BattleEnded { reason, .. }) => {
                        battle_rx = None;
                        scene_entered = false;
                        active_scene_id = 0;
                        sent_enriched_s1708 = false;
                        // Normal match retirement already sent S1708 settlement; let the client
                        // stay on the settlement screen and send C_EXIT_BATTLE_END back to the room.
                        if reason != "retired" && active_scene_id != 0 {
                            let _ = ws_tx
                                .send(Message::Binary(
                                    sixcube::encode_s1707_scene_exit(active_scene_id, account_id).into(),
                                ))
                                .await;
                            let _ = ws_tx
                                .send(Message::Binary(sixcube::encode_s1017_back_to_main().into()))
                                .await;
                        }
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => {
                        battle_rx = None;
                        scene_entered = false;
                    }
                }
            }
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
        }
    }

    let mut superseded_by_newer = false;
    if let Some(rx) = kick_rx.as_ref() {
        crate::runtime::unregister_online(account_id as u64, rx);
        state.unregister_peer(account_id as u64, &peer_tx);
        superseded_by_newer = state.is_peer_online(account_id as u64);
        if !superseded_by_newer {
            if let Some(db) = state.db.as_ref() {
                let _ = db.with_conn(|c| {
                    crate::player_ops::online_disconnect(c, &online_username);
                    Ok(())
                });
            }
        }
    }

    // multiplayer_battle.disconnect: keep the actor slot & room for reconnect (grace period),
    // and also keep the room alive during Pick Tank (S1721 prebattle) so reconnecting players
    // resume directly in their tank selection screen or enter the started battle.
    let mut kept_for_reconnect = superseded_by_newer;
    if role == WsRole::Gate && !kept_for_reconnect && active_scene_id != 0 {
        if let Some(tx) = engine_tx_for(&state, account_id, active_scene_id) {
            let _ = tx.try_send(crate::engine::service::EngineCmd::Disconnect {
                profile: account_id as u64,
            });
            kept_for_reconnect = true;
        }
    }
    if role == WsRole::Gate && !kept_for_reconnect {
        if let Some(rid) = state.lobby.room_of_player(account_id as u64) {
            if state.is_in_prebattle(rid) || state.get_battle(rid).is_some() {
                if let Some(handle) = state.get_battle(rid) {
                    if let Some(ref tx) = handle.engine_tx {
                        let _ = tx.try_send(crate::engine::service::EngineCmd::Disconnect {
                            profile: account_id as u64,
                        });
                    }
                }
                kept_for_reconnect = true;
            }
        }
    }
    // Cleanup lobby room, ranked queue, & waiting seats on disconnect when NOT in an active
    // reconnectable match or Pick Tank prebattle, BEFORE broadcasting online presence.
    if role == WsRole::Gate && !kept_for_reconnect {
        evict_player_from_waiting_room(&state, account_id as u64, &player_name);
    }
    if kick_rx.is_some() && !superseded_by_newer {
        let st = state.clone();
        let gone = account_id as u64;
        tokio::task::spawn_blocking(move || broadcast_online_presence(&st, gone));
    }
    state.telemetry.on_connection_close();
}

fn load_player_rating(db: Option<&crate::db::DbStore>, pid: u64) -> Option<i32> {
    db.and_then(|store| {
        store
            .with_conn(|c| {
                Ok(c.query_row(
                    "SELECT rating FROM rank_entries WHERE profile_id = ?1 ORDER BY updated_ms DESC LIMIT 1",
                    [pid as i64],
                    |r| r.get::<_, i32>(0),
                )
                .ok())
            })
            .ok()
            .flatten()
    })
}

fn encode_s60007_for_peer(
    action: &str,
    request_id: &str,
    room: Option<&crate::protocol::RoomSummary>,
    vis: &std::collections::HashMap<u64, sixcube::PlayerVisual>,
    online: &[sixcube::OnlineEntry],
    target_pid: u64,
    now_ms: i64,
) -> Vec<u8> {
    let queue_val = {
        let mut mm = crate::ranked_queue::global().lock().unwrap();
        mm.queue_snapshot_json(target_pid, now_ms)
    };
    let base = sixcube::encode_s60007_rooms_reply_with_queue(
        action, request_id, room, vis, online, queue_val,
    );
    let frame = sixcube::attach_room_invites(base, target_pid);
    match room {
        Some(rm) => with_rank_draft(frame, rm, target_pid),
        None => frame,
    }
}

/// Immediately push updated S60007 `queue` snapshots to every online player in `peer_ids`
/// (excluding `exclude_pid`, who receives the direct reply frame).
fn push_rank_queue_snapshots(
    state: &Arc<GatewayState>,
    peer_ids: &[u64],
    exclude_pid: u64,
    now_ms: i64,
) {
    let mut seen = std::collections::HashSet::new();
    for &uid in peer_ids {
        if uid == exclude_pid || !seen.insert(uid) {
            continue;
        }
        let cur_room = state.lobby.room_of_player(uid).and_then(|rid| {
            state
                .lobby
                .list_rooms()
                .into_iter()
                .find(|rm| rm.room_id == rid)
        });
        let uname = cur_room
            .as_ref()
            .and_then(|rm| rm.players.iter().find(|p| p.player_id == uid))
            .map(|p| p.player_name.clone())
            .or_else(|| {
                state
                    .db
                    .as_ref()
                    .and_then(|d| d.load_profile(uid).ok().flatten())
                    .map(|p| p.name)
            })
            .unwrap_or_else(|| format!("Player-{uid}"));
        let (vis, online) = build_room_context(state, cur_room.as_ref(), uid, &uname);
        let pkt = encode_s60007_for_peer("changed", "", cur_room.as_ref(), &vis, &online, uid, now_ms);
        state.send_to_peer(uid, crate::gateway::PeerEvent::SendFrame(pkt));
    }
}

/// Cleanly removes `pid` from any non-battle waiting room + ranked queue / pending reservation,
/// notifies remaining room members via `S1700` + `S60007`, destroys empty rooms, and updates hall.
fn evict_player_from_waiting_room(state: &Arc<GatewayState>, pid: u64, player_name: &str) {
    clear_player_ranked_postmatch(pid);
    let affected = crate::ranked_queue::global()
        .lock()
        .map(|mut mm| mm.remove_player_on_disconnect(pid))
        .unwrap_or_default();
    if let Some((room_id, remaining)) = state.lobby.leave_room(pid) {
        if remaining == 0 {
            state.clear_prebattle(room_id);
            if let Ok(mut deadlines) = quick_match_deadlines().lock() {
                deadlines.remove(&room_id);
            }
            if let Some(handle) = state.remove_battle(room_id) {
                handle.stop();
            }
        } else if let Some(rem_room) = state
            .lobby
            .list_rooms()
            .into_iter()
            .find(|rm| rm.room_id == room_id)
        {
            let (rvis, ronline) = build_room_context(state, Some(&rem_room), pid, player_name);
            let rs1700 = sixcube::encode_s1700_room_entered_with_visuals(&rem_room, &rvis);
            let rs60007 = sixcube::encode_s60007_rooms_reply_with_visuals(
                "changed",
                "",
                Some(&rem_room),
                &rvis,
                &ronline,
            );
            broadcast_room_frames_active(state, &rem_room, pid, &[rs60007, rs1700]);
        }
        broadcast_hall_rooms(state, pid);
    }
    if !affected.is_empty() {
        push_rank_queue_snapshots(state, &affected, pid, sixcube::now_unix_ms() as i64);
    }
}

/// Broadcasts `frames` to every human member in `room` except `exclude_pid` and peers who are
/// still viewing their post-match settlement screen (so `S1700` never dismisses their results early).
fn broadcast_room_frames_active(
    state: &Arc<GatewayState>,
    room: &crate::protocol::RoomSummary,
    exclude_pid: u64,
    frames: &[Vec<u8>],
) {
    // These frames name everybody; the draft task sends each team its own view instead.
    if crate::rank_draft::running(room.room_id) {
        return;
    }
    for p in &room.players {
        if p.player_id == exclude_pid || is_player_in_postmatch(p.player_id) {
            continue;
        }
        for f in frames {
            state.send_to_peer(
                p.player_id,
                crate::gateway::PeerEvent::SendFrame(f.clone()),
            );
        }
    }
}

fn begin_prebattle_session(
    state: &Arc<GatewayState>,
    room_id: u64,
    room_type: u8,
    duration_secs: u32,
) {
    if let Some(room) = state
        .lobby
        .list_rooms()
        .into_iter()
        .find(|rm| rm.room_id == room_id)
    {
        clear_selected_battle_tanks_for_room(&room);
    }
    let session = state.start_prebattle(room_id, room_type, duration_secs, sixcube::now_unix_ms());
    let st = state.clone();
    let expected_gen = session.generation;
    let wait_secs = duration_secs.max(1) as u64;
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(wait_secs)).await;
        on_prebattle_timeout(st, room_id, expected_gen);
    });
}

fn on_prebattle_timeout(state: Arc<GatewayState>, room_id: u64, expected_gen: u64) {
    let Some(_pb) = state.take_prebattle(room_id, Some(expected_gen)) else {
        return;
    };
    if state.get_battle(room_id).is_some() {
        return;
    }
    let Some(room) = state
        .lobby
        .list_rooms()
        .into_iter()
        .find(|rm| rm.room_id == room_id)
    else {
        return;
    };
    if room.players.is_empty() {
        return;
    }
    let any_online = room
        .players
        .iter()
        .any(|p| state.is_peer_online(p.player_id));
    if !any_online {
        // Every human abandoned the room during Pick Tank and never returned before timeout.
        for p in &room.players {
            let _ = state.lobby.leave_room(p.player_id);
        }
        crate::rank_draft::remove(room_id);
        broadcast_hall_rooms(&state, 0);
        return;
    }
    let _ = launch_battle_for_room(&state, room_id, None, None);
}

/// Starts the live battle engine for `room_id`, attaches and notifies all online players (`S1705`),
/// and marks any currently-offline human players as `EngineCmd::Disconnect` so they retain the
/// 120s battle reconnect grace window. Returns `Some((handle, s1705))` on success.
fn launch_battle_for_room(
    state: &Arc<GatewayState>,
    room_id: u64,
    trigger_pid: Option<u64>,
    trigger_name: Option<&str>,
) -> Option<(crate::engine::handle::BattleHandle, Vec<u8>)> {
    state.clear_prebattle(room_id);
    if state.get_battle(room_id).is_some() {
        return None;
    }
    let initial_room = state
        .lobby
        .list_rooms()
        .into_iter()
        .find(|rm| rm.room_id == room_id)?;
    for p in &initial_room.players {
        let _ = state.lobby.set_ready(p.player_id, true);
    }
    let _ = state.lobby.start_battle(initial_room.host_id);
    enforce_unique_ranked_team_tanks(state, &initial_room);
    let room = state
        .lobby
        .list_rooms()
        .into_iter()
        .find(|rm| rm.room_id == room_id)
        .unwrap_or(initial_room);
    let ctx_pid = trigger_pid.unwrap_or(room.host_id);
    let ctx_name = trigger_name
        .map(str::to_string)
        .or_else(|| {
            room.players
                .iter()
                .find(|p| p.player_id == ctx_pid)
                .map(|p| p.player_name.clone())
        })
        .unwrap_or_default();
    let (vis, _) = build_room_context_ex(state, Some(&room), ctx_pid, &ctx_name, true);
    let map_id = if room.map_id > 0 {
        room.map_id
    } else {
        crate::fixtures::DEFAULT_MAP_ID
    };
    let state_weak = Arc::downgrade(state);
    let on_finish: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |rid| {
        if let Some(st) = state_weak.upgrade() {
            st.clear_prebattle(rid);
            st.lobby.finish_battle(rid);
            let _ = st.remove_battle(rid);
        }
    });
    let Some(handle) = start_engine_match(state, &room, &vis, map_id, on_finish) else {
        let _ = state.lobby.finish_battle(room_id);
        return None;
    };
    if let Some(ref tx) = handle.engine_tx {
        for p in &room.players {
            if Some(p.player_id) != trigger_pid && !state.is_peer_online(p.player_id) {
                let _ = tx.try_send(crate::engine::service::EngineCmd::Disconnect {
                    profile: p.player_id,
                });
            }
        }
    }
    state.insert_battle(room_id, handle.clone());
    let s1705 = sixcube::encode_s1705_battle_start_with_visuals(room_id as u32, &room, &vis);
    for p in &room.players {
        if Some(p.player_id) != trigger_pid {
            state.send_to_peer(
                p.player_id,
                crate::gateway::PeerEvent::AttachBattle {
                    room_id,
                    scene_id: room_id as u32,
                },
            );
            state.send_to_peer(
                p.player_id,
                crate::gateway::PeerEvent::SendFrame(s1705.clone()),
            );
        }
    }
    Some((handle, s1705))
}

fn quick_match_deadlines() -> &'static std::sync::Mutex<std::collections::HashMap<u64, u64>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, u64>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn launch_quick_match_to_pick_tank(state: &Arc<GatewayState>, room_id: u64) {
    if let Ok(mut qm) = quick_match_deadlines().lock() {
        qm.remove(&room_id);
    }
    let Some(rm0) = state
        .lobby
        .list_rooms()
        .into_iter()
        .find(|r| r.room_id == room_id && r.status == crate::protocol::RoomStatus::Waiting)
    else {
        return;
    };
    if rm0.players.is_empty() {
        return;
    }
    let host_id = rm0.host_id;
    let c1_humans = rm0.players.iter().filter(|p| p.camp == 1).count();
    let c2_humans = rm0.players.iter().filter(|p| p.camp == 2).count();
    let total_bots = rm0.bots.len();
    // So Tài quick-match respects MAX_SOTAI_BOTS (1 bot max): if both camps already have
    // humans, add 0 bots; if one camp is empty, add at most 1 bot on that camp.
    if total_bots < MAX_SOTAI_BOTS {
        if c2_humans == 0 {
            let _ = state.lobby.add_bot(host_id, 2, 5);
        } else if c1_humans == 0 {
            let _ = state.lobby.add_bot(host_id, 1, 5);
        }
    }
    let Some(rm) = state
        .lobby
        .list_rooms()
        .into_iter()
        .find(|r| r.room_id == room_id)
    else {
        return;
    };
    begin_prebattle_session(state, room_id, 2, 45);
    let sid = room_id as u32;
    let host_name = rm
        .players
        .iter()
        .find(|p| p.player_id == host_id)
        .map(|p| p.player_name.clone())
        .unwrap_or_default();
    let (vis, online) = build_room_context(state, Some(&rm), host_id, &host_name);
    let s1721 = sixcube::encode_s1721_prebattle_with_visuals(sid, &rm, &vis, 2, 45);
    let peer_s6 =
        sixcube::encode_s60007_rooms_reply_with_visuals("changed", "", Some(&rm), &vis, &online);
    for p in &rm.players {
        state.send_to_peer(p.player_id, crate::gateway::PeerEvent::SetActiveScene(sid));
        state.send_to_peer(
            p.player_id,
            crate::gateway::PeerEvent::SendFrame(peer_s6.clone()),
        );
        state.send_to_peer(
            p.player_id,
            crate::gateway::PeerEvent::SendFrame(s1721.clone()),
        );
    }
    broadcast_hall_rooms(state, 0);
}

/// Pushes an updated `S60007 ("changed")` packet (preserving each peer's own current room
/// while refreshing the live `online` list and statuses) to all online peers not in battle.
fn broadcast_online_presence(state: &Arc<GatewayState>, exclude_id: u64) {
    let all_rooms = state.lobby.list_rooms();
    for (peer_id, peer_name) in state.list_online_peers() {
        if peer_id == 0 || peer_id == exclude_id {
            continue;
        }
        let peer_room = state
            .lobby
            .room_of_player(peer_id)
            .and_then(|rid| all_rooms.iter().find(|rm| rm.room_id == rid));
        if is_player_in_postmatch(peer_id)
            || peer_room.map_or(false, |rm| {
                matches!(
                    rm.status,
                    crate::protocol::RoomStatus::InBattle | crate::protocol::RoomStatus::Finished
                ) || state.is_in_prebattle(rm.room_id)
            })
        {
            continue;
        }
        let (vis, online) = build_room_context(state, peer_room, peer_id, &peer_name);
        let s60007 = encode_s60007_for_peer(
            "changed",
            "",
            peer_room,
            &vis,
            &online,
            peer_id,
            sixcube::now_unix_ms() as i64,
        );
        state.send_to_peer(peer_id, crate::gateway::PeerEvent::SendFrame(s60007));
    }
}

fn is_pve_room(rm: &crate::protocol::RoomSummary) -> bool {
    rm.mode == 4 || crate::pve::resolve_pve_map(rm.map_id).is_ok()
}

fn encode_public_hall_s1724(state: &Arc<GatewayState>, room_type: u8, site: i32) -> Vec<u8> {
    let all_rooms = state.lobby.list_rooms();
    let public_rooms: Vec<_> = all_rooms
        .into_iter()
        .filter(|rm| {
            if rm.status == crate::protocol::RoomStatus::Finished || rm.players.is_empty() {
                return false;
            }
            if rm.map_id == crate::world_boss_store::MAP as u32 || rm.mode == 9 {
                return false;
            }
            if room_type == 4 {
                is_pve_room(rm)
            } else {
                !is_pve_room(rm)
            }
        })
        .collect();
    let prebattle_ids: std::collections::HashSet<u64> = public_rooms
        .iter()
        .filter(|rm| state.is_in_prebattle(rm.room_id))
        .map(|rm| rm.room_id)
        .collect();
    sixcube::encode_s1724_hall_with_prebattle(&public_rooms, &prebattle_ids, room_type, site)
}

/// Pushes an updated public hall room list (`S1724`) AND updated online presence (`S60007`)
/// to all online peers not currently in battle, so players in the PvP hall see created/joined/left
/// rooms and live online statuses immediately without refreshing the page.
fn broadcast_hall_rooms(state: &Arc<GatewayState>, exclude_id: u64) {
    // Fan-out to every idle online peer does SQLite work per peer; keep it off the async workers
    // (it only targets OTHER peers, so ordering vs. the caller's own reply does not matter).
    let st = state.clone();
    match tokio::runtime::Handle::try_current() {
        Ok(h) => {
            h.spawn_blocking(move || broadcast_hall_rooms_now(&st, exclude_id));
        }
        Err(_) => broadcast_hall_rooms_now(&st, exclude_id),
    }
}

fn broadcast_hall_rooms_now(state: &Arc<GatewayState>, exclude_id: u64) {
    let all_rooms = state.lobby.list_rooms();
    let s1724 = encode_public_hall_s1724(state, 1, 0);
    for (peer_id, peer_name) in state.list_online_peers() {
        if peer_id == exclude_id {
            continue;
        }
        let peer_room = state
            .lobby
            .room_of_player(peer_id)
            .and_then(|rid| all_rooms.iter().find(|rm| rm.room_id == rid));
        if is_player_in_postmatch(peer_id)
            || peer_room.map_or(false, |rm| {
                matches!(
                    rm.status,
                    crate::protocol::RoomStatus::InBattle | crate::protocol::RoomStatus::Finished
                ) || state.is_in_prebattle(rm.room_id)
            })
        {
            continue;
        }
        state.send_to_peer(peer_id, crate::gateway::PeerEvent::SendFrame(s1724.clone()));
        let (vis, online) = build_room_context(state, peer_room, peer_id, &peer_name);
        let s60007 = encode_s60007_for_peer(
            "changed",
            "",
            peer_room,
            &vis,
            &online,
            peer_id,
            sixcube::now_unix_ms() as i64,
        );
        state.send_to_peer(peer_id, crate::gateway::PeerEvent::SendFrame(s60007));
    }
}

#[derive(Default)]
struct WorldBossConnState {
    ready: bool,
    ui_open: bool,
    metadata: bool,
    notice_at: i64,
    notice_state: Option<(i64, bool)>,
}

fn sync_world_boss_conn(
    state: &Arc<GatewayState>,
    profile_id: u64,
    wb: &mut WorldBossConnState,
    force: bool,
    in_boss: bool,
) -> Vec<Vec<u8>> {
    if !wb.ready {
        return vec![];
    }
    let Some(db) = state.db.as_ref() else {
        return vec![];
    };
    let now = crate::world_boss_store::now_ms();
    if !force && now < wb.notice_at && !in_boss {
        return vec![];
    }
    let Ok(row) = crate::world_boss_store::poll(db, Some(now)) else {
        return vec![];
    };
    let mark = (row.id, row.closed_ms.is_some());
    let transitioned = wb.notice_state != Some(mark);
    let notify =
        force || transitioned || (now >= wb.notice_at && (wb.ui_open || in_boss || wb.metadata));
    let mut pkts = Vec::new();
    if notify {
        pkts.extend(crate::world_boss_store::sync_packets(
            db,
            &row,
            profile_id,
            transitioned,
        ));
    }
    if transitioned && wb.notice_state.is_some() {
        pkts.extend(crate::world_boss_store::deliver_rewards(db, profile_id));
    }
    if notify && wb.metadata {
        pkts.push(crate::world_boss_store::metadata_packet(
            db,
            &row,
            profile_id,
            Some(now),
        ));
    }
    if now >= wb.notice_at || force {
        wb.notice_at = now + 1000;
    }
    wb.notice_state = Some(mark);
    pkts
}

#[allow(clippy::too_many_arguments)]
fn handle_sixcube_frame(
    role: WsRole,
    frame: SixcubeFrame,
    state: &Arc<GatewayState>,
    local_port: u16,
    account_id: &mut u32,
    session_key: &mut u32,
    player_name: &mut String,
    battle_rx: &mut Option<broadcast::Receiver<ServerMessage>>,
    scene_entered: &mut bool,
    active_scene_id: &mut u32,
    bound: &mut bool,
    close_conn: &mut bool,
    wb_conn: &mut WorldBossConnState,
) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut r = BinReader::new(&frame.payload);

    // A connected player keeps their room alive (only abandoned rooms are reaped).
    if role == WsRole::Gate && *account_id != 0 {
        state.lobby.touch_player(u64::from(*account_id));
    }

    if matches!(frame.msg_id, 501 | 503 | 510 | 514) {
        let scene = if frame.msg_id == 501 {
            frame
                .payload
                .get(5..9)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .unwrap_or(*active_scene_id)
        } else {
            frame
                .payload
                .get(0..4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .unwrap_or(*active_scene_id)
        };
        if let Some(tx) = engine_tx_for(state, *account_id, scene) {
            let _ = tx.try_send(crate::engine::service::EngineCmd::Input {
                profile: *account_id as u64,
                mid: frame.msg_id,
                payload: frame.payload.to_vec(),
            });
            return out;
        }
    }

    if role == WsRole::Gate && *account_id != 0 {
        if let Some(refusal) = refuse_while_banned(state, *account_id as u64, player_name, &frame) {
            return refusal;
        }
    }

    match frame.msg_id {
        C_VERSION => {
            out.push(sixcube::encode_s903_version_ok());
        }
        C_LOGIN => {
            let mut login_token = String::new();
            if let Ok(_flag) = r.u8() {
                if let Ok(username) = r.string() {
                    if !username.trim().is_empty() {
                        *player_name = username;
                    }
                }
                if let Ok(tok) = r.string() {
                    login_token = tok;
                }
            }
            // characters.login: the web access token must belong to this username.
            if let Some(db) = state.db.as_ref() {
                let verified = db
                    .verify_native_token(player_name, &login_token)
                    .ok()
                    .flatten();
                let Some(pid) = verified else {
                    out.push(sixcube::encode_s902_error(
                        "Phiên đăng nhập hết hạn. Hãy đăng nhập lại trên web.",
                    ));
                    return out;
                };
                let blocked = db
                    .with_conn(|c| Ok(crate::player_ops::maintenance_block(c, player_name)))
                    .ok()
                    .flatten();
                if let Some(b) = blocked {
                    out.push(sixcube::encode_s902_error(
                        b["message"].as_str().unwrap_or("Máy chủ đang bảo trì."),
                    ));
                    return out;
                }
                let (key, _exp) = crate::runtime::issue_session(pid);
                *account_id = pid as u32;
                *session_key = key;
            }
            out.push(sixcube::encode_s901_auth_ok(*session_key, *account_id));
            out.push(sixcube::encode_s906_server_list("127.0.0.1", local_port));
        }
        C_BIND => {
            if let (Ok(sk), Ok(aid)) = (r.u32(), r.u32()) {
                // characters.bind: only a key issued by C51 for the same profile is accepted.
                if state.db.is_some() && !crate::runtime::bind_session(sk, u64::from(aid)) {
                    out.push(sixcube::encode_s902_error(
                        "Phiên game không hợp lệ. Hãy đăng nhập lại.",
                    ));
                    *close_conn = true;
                    return out;
                }
                *session_key = sk;
                if aid != 0 {
                    *account_id = aid;
                }
                *bound = state.db.is_some();
            }
            if role == WsRole::Chat {
                out.push(sixcube::encode_s3500_chat_ready());
            } else {
                let char_uuid = state
                    .db
                    .as_ref()
                    .and_then(|db| db.load_profile(*account_id as u64).ok().flatten())
                    .map(|p| {
                        *player_name = p.name.clone();
                        p.char_uuid
                    })
                    .unwrap_or_else(|| format!("char-{}", *account_id));
                out.push(sixcube::encode_s1008_char_picked(&char_uuid));
            }
        }
        C_ENTER => {
            let char_uuid = r
                .string()
                .unwrap_or_else(|_| format!("char-{}", *account_id));
            // CHAR_PACKETS expected by `net.js`: [1005, 1503, 1016, 1955, 1050, 1029, 1028, 1047, 1036]
            out.push(sixcube::encode_s1005_world_entered(
                *account_id,
                *session_key,
            ));
            out.push(sixcube::encode_sixcube_frame(S_WORLD_TRACK_CONFIRM, &[]).unwrap());
            // Auto-normalize any overflowed character EXP and misplaced eggs/tickets (container 3 -> 2) before sending S1016/S1100.
            if let Some(db) = state.db.as_ref() {
                let _ = db.with_conn(|c| {
                    let _ = crate::match_rewards::apply_character_exp(c, *account_id as u64, 0);
                    let _ = crate::py_storage::normalize_misplaced_bag_items(c, *account_id as u64);
                    Ok(())
                });
            }
            if let Some(mut prof) = state
                .db
                .as_ref()
                .and_then(|db| db.load_profile(*account_id as u64).ok().flatten())
            {
                prof.char_uuid = char_uuid;
                *player_name = prof.name.clone();
                // Native captured S1016 + authoritative patches (sixcube_server._template_batch).
                let native = state.db.as_ref().and_then(|db| {
                    db.with_conn(|c| Ok(crate::login_frames::build_s1016(c, *account_id as u64)))
                        .ok()
                        .flatten()
                });
                out.push(native.unwrap_or_else(|| sixcube::encode_s1016_char_profile(&prof)));
            } else {
                out.push(sixcube::encode_s1016_char_data(
                    *account_id,
                    player_name,
                    &char_uuid,
                ));
            }
            for id in [S_ACT_INFO, S_QQ_VIP, S_HONOR_LIST, S_HONOR] {
                out.push(sixcube::encode_sixcube_frame(id, &[]).unwrap());
            }
            // m8_meta_protocol.js decodes S1047 (string), S1036 (u32), S1023 (u32)
            let saved_opts = state
                .db
                .as_ref()
                .map(|db| db.load_player_options(*account_id as u64))
                .unwrap_or_default();
            let saved_flags = state
                .db
                .as_ref()
                .map(|db| db.load_player_setting_flags(*account_id as u64))
                .unwrap_or(0);
            let mut opt_w = sixcube::BinWriter::new();
            opt_w.string(&saved_opts);
            out.push(sixcube::encode_sixcube_frame(S_CHAR_OPTION, &opt_w.finish()).unwrap());
            out.push(
                sixcube::encode_sixcube_frame(S_SYNC_SETTING, &saved_flags.to_le_bytes()).unwrap(),
            );
        }
        C_READY => {
            // GARAGE_PACKETS expected by `net.js`: [1100 (all CONTAINER_IDS), 1455, 1454, 1045, 1023, 1150, 1724]
            let catalog = GameCatalog::shared();
            for cid in CONTAINER_IDS {
                let items = state
                    .db
                    .as_ref()
                    .map(|db| db.load_bag_container(*account_id as u64, cid))
                    .unwrap_or_default();
                out.push(sixcube::encode_s1100_container_rows(cid, &items));
            }
            // Send crystal boards & pity counters (S1045) on login bootstrap
            if let Some(db) = state.db.as_ref() {
                let cprof = crate::crystals::load_profile(db, *account_id as u64);
                out.extend(crate::crystals::encode_board_packets(&cprof));
                out.push(crate::crystals::encode_limit_packet(&cprof));
            } else {
                out.push(sixcube::encode_empty_u16(S_CRYSTAL_NAMES));
                out.push(sixcube::encode_empty_u16(S_CRYSTAL_BOARDS));
                out.push(sixcube::encode_s1045_limits());
            }
            let avatar_id = state
                .db
                .as_ref()
                .and_then(|db| db.load_profile(*account_id as u64).ok().flatten())
                .map(|p| p.avatar_id)
                .unwrap_or_else(|| catalog.default_avatar_id());
            out.push(
                sixcube::encode_sixcube_frame(S_USE_AVATAR, &avatar_id.to_le_bytes()).unwrap(),
            );

            // Send REAL `garage` rows (including skins `external_id`, `skin_frame_type`, `level`, `ext_flag`)
            let real_garage: Vec<_> = state
                .db
                .as_ref()
                .and_then(|db| db.load_garage_tanks(*account_id as u64).ok())
                .unwrap_or_default()
                .into_iter()
                .filter(|t| crate::engine::kits::is_ported(t.tank_id as i64))
                .collect();
            if !real_garage.is_empty() {
                out.push(sixcube::encode_s1150_garage_rows(&real_garage));
            } else {
                out.push(sixcube::encode_s1150_garage_list(
                    &catalog.starter_garage_tanks(),
                ));
            }
            // If this account was left in a stale WAITING room from a previous session
            // (neither in an active battle nor in Pick Tank), evict them before sending S1724 hall list.
            let pid_ready = *account_id as u64;
            if let Some(rid) = state.lobby.room_of_player(pid_ready) {
                if state.get_battle(rid).is_none() && !state.is_in_prebattle(rid) {
                    evict_player_from_waiting_room(state, pid_ready, player_name);
                }
            }
            out.push(encode_public_hall_s1724(state, 1, 0));
        }
        C_SYNC => {
            // Final sync expected by `net.js`: [1100, guild snapshot (1508/1800/1831/1832/1816/1351/1350/1045)] + container 5 (boosters) + active booster S1056
            out.push(sixcube::encode_s1100_container(0));
            if let Some(db) = state.db.as_ref() {
                out.extend(crate::guilds::guild_snapshot_packets(
                    db,
                    *account_id as u64,
                ));
                let bag5 = db.load_bag_container(*account_id as u64, 5);
                out.push(sixcube::encode_s1100_container_rows(5, &bag5));
                out.push(crate::boosters::login_active_frame(db, *account_id as u64));
                out.push(crate::pve::encode_s1303_pve_cities(db, *account_id as u64));
                out.push(crate::pve::encode_s1027_pve_thew(db, *account_id as u64));
                wb_conn.ready = true;
                out.extend(crate::world_boss_store::deliver_rewards(
                    db,
                    *account_id as u64,
                ));
                out.extend(sync_world_boss_conn(
                    state,
                    *account_id as u64,
                    wb_conn,
                    true,
                    false,
                ));
            }
            // Auto-reconnect into an ongoing engine match (S1705) OR an active Pick Tank session (S1721).
            let pid = *account_id as u64;
            if let Some(rid) = state.lobby.room_of_player(pid) {
                if let Some(handle) = state.get_battle(rid) {
                    if let Some(ref tx) = handle.engine_tx {
                        if let Some(room) = state
                            .lobby
                            .list_rooms()
                            .into_iter()
                            .find(|rm| rm.room_id == rid)
                        {
                            let wb_closed = room.map_id == crate::world_boss_store::MAP as u32
                                && state
                                    .db
                                    .as_ref()
                                    .and_then(|db| crate::world_boss_store::poll(db, None).ok())
                                    .map_or(true, |r| r.closed_ms.is_some());
                            if wb_closed {
                                state.lobby.finish_battle(rid);
                                let _ = state.lobby.leave_room(pid);
                                if let Some(h) = state.remove_battle(rid) {
                                    h.stop();
                                }
                            } else {
                                let _ = tx.try_send(crate::engine::service::EngineCmd::Bind {
                                    profile: pid,
                                });
                                *battle_rx = Some(handle.subscribe());
                                *active_scene_id = rid as u32;
                                *scene_entered = false;
                                let (vis, _) =
                                    build_room_context(state, Some(&room), pid, player_name);
                                out.push(sixcube::encode_s1705_battle_start_with_visuals(
                                    rid as u32, &room, &vis,
                                ));
                            }
                        }
                    }
                } else if let Some(pb) = state.get_prebattle(rid) {
                    if let Some(room) = state
                        .lobby
                        .list_rooms()
                        .into_iter()
                        .find(|rm| rm.room_id == rid)
                    {
                        let rem = pb.remaining_seconds(sixcube::now_unix_ms()).max(1);
                        let sid = rid as u32;
                        *active_scene_id = sid;
                        *scene_entered = false;
                        let (vis, online) =
                            build_room_context(state, Some(&room), pid, player_name);
                        let locked_humans = state.confirmed_tanks_of(rid);
                        let changed = sixcube::encode_s60007_rooms_reply_with_visuals(
                            "changed",
                            "",
                            Some(&room),
                            &vis,
                            &online,
                        );
                        out.push(with_rank_draft(changed, &room, pid));
                        let (seen, vis) = hide_opponents(&room, &vis, pid);
                        out.push(sixcube::encode_s1721_prebattle_with_state(
                            sid,
                            &seen,
                            &vis,
                            pb.room_type,
                            rem,
                            &locked_humans,
                        ));
                    }
                } else {
                    // Player reconnected/re-logged in while still listed in a stale WAITING room
                    // (not in battle and not in Pick Tank). Evict cleanly so they are never stuck!
                    evict_player_from_waiting_room(state, pid, player_name);
                }
            }
        }
        sixcube::C_RENAME_CHAR => {
            if let Ok(new_name) = r.string() {
                if let Some(db) = state.db.as_ref() {
                    if let Ok(clean) = db.rename_character(*account_id as u64, &new_name) {
                        *player_name = clean.clone();
                        out.push(sixcube::encode_s85_char_field_updated(1, 0, &clean));
                    }
                }
            }
        }
        sixcube::C_SETTING_FLAGS => {
            if let Ok(flags) = r.u32() {
                if let Some(db) = state.db.as_ref() {
                    let _ = db.save_player_setting_flags(*account_id as u64, flags);
                }
                out.push(
                    sixcube::encode_sixcube_frame(S_SYNC_SETTING, &flags.to_le_bytes()).unwrap(),
                );
            }
        }
        sixcube::C_PLAYER_OPTIONS => {
            if let Ok(opts) = r.string() {
                if let Some(db) = state.db.as_ref() {
                    let _ = db.save_player_options(*account_id as u64, &opts);
                }
                let mut w = sixcube::BinWriter::new();
                w.string(&opts);
                out.push(sixcube::encode_sixcube_frame(S_CHAR_OPTION, &w.finish()).unwrap());
            }
        }
        sixcube::C_STRENGTHEN_TANK => {
            if let Ok(tank_uuid) = r.string() {
                if let Some(db) = state.db.as_ref() {
                    let pid = *account_id as u64;
                    match db.strengthen_tank_by_uuid(pid, &tank_uuid) {
                        Ok((row, cur)) => {
                            for cid in [2u32, 3u32] {
                                let bag = db.load_bag_container(pid, cid);
                                out.push(sixcube::encode_s1100_container_rows(cid, &bag));
                            }
                            out.push(sixcube::encode_s1039_currency_updated(&cur));
                            out.push(sixcube::encode_s1151_tank_updated(&row, 4));
                        }
                        Err(msg) => {
                            let tip = crate::account_ops::tip_packet(204, &msg);
                            if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                out.push(pkt);
                            }
                            out.push(sixcube::encode_s1153_tank_op_failed(&tank_uuid, 4));
                        }
                    }
                }
            }
        }
        sixcube::C_ADVANCE_TANK => {
            if let Ok(tank_uuid) = r.string() {
                if let Some(db) = state.db.as_ref() {
                    let pid = *account_id as u64;
                    match db.advance_tank_by_uuid(pid, &tank_uuid) {
                        Ok((mut row, cur)) => {
                            let old_lv = row.level.saturating_sub(1).max(1);
                            let evolved = crate::tank_skins::evolve_on_level_up(
                                row.tank_id as i64,
                                old_lv,
                                row.level,
                                row.external_id,
                            );
                            if evolved != row.external_id {
                                if let Ok(ev_row) = db.equip_tank_skin(pid, &tank_uuid, evolved) {
                                    row = ev_row;
                                }
                            }
                            for cid in [2u32, 3u32] {
                                let bag = db.load_bag_container(pid, cid);
                                out.push(sixcube::encode_s1100_container_rows(cid, &bag));
                            }
                            out.push(sixcube::encode_s1039_currency_updated(&cur));
                            out.push(sixcube::encode_s1151_tank_updated(&row, 2));
                            if !*scene_entered && battle_rx.is_none() {
                                sync_waiting_room_visuals(state, pid, player_name, &mut out);
                            }
                        }
                        Err(msg) => {
                            let tip = crate::account_ops::tip_packet(203, &msg);
                            if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                out.push(pkt);
                            }
                            out.push(sixcube::encode_s1153_tank_op_failed(&tank_uuid, 2));
                        }
                    }
                }
            }
        }
        360 | 361 | 362 => {
            if let Some(db) = state.db.as_ref() {
                if frame.msg_id == 360 {
                    match crate::account_ops::sign_in_today(db, *account_id as u64, None) {
                        Ok((_rec, state_pkt)) => {
                            if let Ok(pkt) =
                                sixcube::encode_sixcube_frame(state_pkt.mid, &state_pkt.body)
                            {
                                out.push(pkt);
                            }
                            let tip = crate::account_ops::tip_packet(360, "Điểm danh thành công.");
                            if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                out.push(pkt);
                            }
                        }
                        Err(msg) => {
                            let tip = crate::account_ops::tip_packet(360, &msg);
                            if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                out.push(pkt);
                            }
                        }
                    }
                } else {
                    let msg = if frame.msg_id == 362 {
                        "Điểm danh VIP chưa được hỗ trợ."
                    } else {
                        "Đã nhận hoặc chưa đủ ngày điểm danh."
                    };
                    let tip = crate::account_ops::tip_packet(frame.msg_id as u32, msg);
                    if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                        out.push(pkt);
                    }
                }
            }
        }
        sixcube::C_EQUIP_SKIN => {
            if let (Ok(tank_uuid), Ok(skin_uuid)) = (r.string(), r.string()) {
                let container = r.u8().unwrap_or(0);
                if let Some(db) = state.db.as_ref() {
                    // Allow skin changes during Pick Tank (S1721 sets active_scene_id before battle starts)
                    let in_battle = *scene_entered || battle_rx.is_some();
                    match crate::tank_skins::equip_skin_c207(
                        db,
                        *account_id as u64,
                        &tank_uuid,
                        &skin_uuid,
                        container,
                        in_battle,
                    ) {
                        Ok(row) => {
                            out.push(sixcube::encode_s1151_tank_updated(&row, 10));
                            // If player is currently in Pick Tank (S1721), broadcast updated skin to roster live
                            if *active_scene_id != 0 && !in_battle {
                                let pid = *account_id as u64;
                                let mut w = sixcube::BinWriter::new();
                                w.u32(*account_id)
                                    .u32(row.tank_id)
                                    .u32(row.container_type as u32)
                                    .u32(row.external_id)
                                    .u32(row.skin_frame_type as u32)
                                    .u32(0);
                                let s_sel =
                                    sixcube::encode_sixcube_frame(S_TANK_SELECTED, &w.finish())
                                        .unwrap();
                                if let Some(room) =
                                    state.lobby.room_of_player(pid).and_then(|rid| {
                                        state
                                            .lobby
                                            .list_rooms()
                                            .into_iter()
                                            .find(|rm| rm.room_id == rid)
                                    })
                                {
                                    state.broadcast_room_frames(
                                        &room,
                                        pid,
                                        std::slice::from_ref(&s_sel),
                                    );
                                }
                                out.push(s_sel);
                            } else if !in_battle {
                                sync_waiting_room_visuals(
                                    state,
                                    *account_id as u64,
                                    player_name,
                                    &mut out,
                                );
                            }
                        }
                        Err(msg) => {
                            let tip = crate::account_ops::tip_packet(207, &msg);
                            if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                out.push(pkt);
                            }
                            out.push(sixcube::encode_s1153_tank_op_failed(&tank_uuid, 10));
                        }
                    }
                }
            }
        }
        sixcube::C_EQUIP_HALO => {
            if let (Ok(tank_uuid), Ok(halo_id)) = (r.string(), r.u32()) {
                if let Some(db) = state.db.as_ref() {
                    match db.equip_tank_halo(*account_id as u64, &tank_uuid, halo_id) {
                        Ok(row) => {
                            out.push(sixcube::encode_s1160_tank_halo_result(
                                1, &tank_uuid, halo_id,
                            ));
                            out.push(sixcube::encode_s1151_tank_updated(&row, 1));
                            if !*scene_entered && battle_rx.is_none() {
                                sync_waiting_room_visuals(
                                    state,
                                    *account_id as u64,
                                    player_name,
                                    &mut out,
                                );
                            }
                        }
                        Err(_) => {
                            out.push(sixcube::encode_s1160_tank_halo_result(
                                0, &tank_uuid, halo_id,
                            ));
                        }
                    }
                }
            }
        }
        sixcube::C_SHOP_REQUEST => {
            if let Ok(json_str) = r.string() {
                if let Ok(req) = serde_json::from_str::<serde_json::Value>(&json_str) {
                    let action = req
                        .get("action")
                        .and_then(|v| v.as_str())
                        .unwrap_or("status");
                    let request_id = req.get("request_id").and_then(|v| v.as_str()).unwrap_or("");
                    let op_id = req
                        .get("operation_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let intent = req.get("intent");
                    let goods_id = intent
                        .and_then(|i| i.get("goods_id"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    let pay_key = intent
                        .and_then(|i| i.get("payment"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("primary");
                    let quantity = intent
                        .and_then(|i| i.get("quantity"))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1) as i32;
                    let shop = crate::shop::ShopCatalog::shared();
                    let offer_owned: Option<crate::shop::ShopOffer> = state
                        .db
                        .as_ref()
                        .and_then(|db| {
                            let (all_offers, _) = crate::admin_center::load_shop_offers(Some(db));
                            all_offers
                                .into_iter()
                                .find(|v| {
                                    v.get("goodsId").and_then(|g| g.as_u64()) == Some(goods_id)
                                })
                                .and_then(|v| {
                                    serde_json::from_value::<crate::shop::ShopOffer>(v).ok()
                                })
                        })
                        .or_else(|| shop.get_offer(goods_id).cloned());
                    let offer = offer_owned.as_ref();
                    let coin_type = offer
                        .and_then(|o| o.payments.iter().find(|p| p.key == pay_key))
                        .map(|p| p.coin_type)
                        .unwrap_or(1);
                    let intent_kind = intent
                        .and_then(|i| i.get("kind"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("buy");
                    let box_item_id = intent
                        .and_then(|i| i.get("item"))
                        .and_then(|it| {
                            it.get("template_id")
                                .or_else(|| it.get("templateId"))
                                .or_else(|| it.get("item_id"))
                        })
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    let pid_u64 = *account_id as u64;
                    let now_ms = sixcube::now_unix_ms();
                    let intent_hash = {
                        use sha2::{Digest, Sha256};
                        fn stable_json(v: &serde_json::Value) -> String {
                            match v {
                                serde_json::Value::Array(a) => {
                                    format!(
                                        "[{}]",
                                        a.iter().map(stable_json).collect::<Vec<_>>().join(",")
                                    )
                                }
                                serde_json::Value::Object(m) => {
                                    let mut keys: Vec<&String> = m.keys().collect();
                                    keys.sort();
                                    let inner = keys
                                        .into_iter()
                                        .map(|k| {
                                            format!(
                                                "{}:{}",
                                                serde_json::to_string(k).unwrap_or_default(),
                                                stable_json(&m[k])
                                            )
                                        })
                                        .collect::<Vec<_>>()
                                        .join(",");
                                    format!("{{{inner}}}")
                                }
                                _ => serde_json::to_string(v).unwrap_or_else(|_| "null".into()),
                            }
                        }
                        let raw = intent.map(stable_json).unwrap_or_else(|| "{}".into());
                        let mut h = Sha256::new();
                        h.update(raw.as_bytes());
                        format!("{:x}", h.finalize())
                    };
                    let build_quote = || -> serde_json::Value {
                        if intent_kind == "open_box" {
                            let item_id = box_item_id.max(1);
                            let qty = quantity.clamp(1, 50);
                            let map_reward_list =
                                |arr: Option<&Vec<serde_json::Value>>,
                                 fallback_cat: &str|
                                 -> Vec<serde_json::Value> {
                                    arr.map(|list| {
                                        list.iter()
                                            .filter_map(|rw| {
                                                let kind = rw
                                                    .get("kind")
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or("item");
                                                let rid = rw
                                                    .get("id")
                                                    .and_then(|v| v.as_u64())
                                                    .unwrap_or(0);
                                                if rid == 0 {
                                                    return None;
                                                }
                                                let rqty = rw
                                                    .get("quantity")
                                                    .and_then(|v| v.as_i64())
                                                    .unwrap_or(1)
                                                    .max(1);
                                                let rname = rw
                                                    .get("name")
                                                    .and_then(|v| v.as_str())
                                                    .filter(|s| !s.is_empty())
                                                    .map(|s| s.to_string())
                                                    .unwrap_or_else(|| {
                                                        if kind == "tank" {
                                                            crate::db::DbStore::tank_display_name(
                                                                rid as u32,
                                                            )
                                                        } else {
                                                            crate::admin_center::resolve_item_name(
                                                                state.db.as_ref(),
                                                                rid,
                                                            )
                                                        }
                                                    });
                                                let cat = rw
                                                    .get("category")
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or(fallback_cat);
                                                let mut obj = serde_json::json!({
                                                    "kind": kind,
                                                    "id": rid,
                                                    "name": rname,
                                                    "quantity": rqty,
                                                    "category": cat,
                                                });
                                                if let Some(c) =
                                                    rw.get("container").and_then(|v| v.as_u64())
                                                {
                                                    obj["container"] =
                                                        serde_json::json!(c.min(255));
                                                }
                                                Some(obj)
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default()
                                };
                            let mystery_box_owned = if item_id == crate::gacha::MYSTERY_TANK_EGG_ID
                            {
                                Some(crate::gacha::build_mystery_egg_box_def(state.db.as_ref()))
                            } else {
                                None
                            };
                            let tank_egg_owned = if mystery_box_owned.is_none() {
                                state
                                    .db
                                    .as_ref()
                                    .and_then(|db| crate::gacha::tank_egg_box_def(db, item_id as u32))
                            } else {
                                None
                            };
                            let bdef = mystery_box_owned
                                .as_ref()
                                .or(tank_egg_owned.as_ref())
                                .or_else(|| shop.raw_boxes.get(&item_id.to_string()));
                            let box_name = bdef
                                .and_then(|b| b.get("name").and_then(|v| v.as_str()))
                                .filter(|s| !s.is_empty())
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| {
                                    crate::admin_center::resolve_item_name(
                                        state.db.as_ref(),
                                        item_id as u64,
                                    )
                                });
                            let mode = bdef
                                .and_then(|b| b.get("mode").and_then(|v| v.as_str()))
                                .unwrap_or("random");
                            let dup_policy = bdef
                                .and_then(|b| b.get("duplicate_policy").and_then(|v| v.as_str()))
                                .unwrap_or("Trùng tank quy đổi thành mảnh nguyên liệu.");
                            let box_json = if mode == "fixed" {
                                let mut fixed = map_reward_list(
                                    bdef.and_then(|b| {
                                        b.get("fixed_rewards").and_then(|v| v.as_array())
                                    }),
                                    "material",
                                );
                                if fixed.is_empty() {
                                    fixed.push(serde_json::json!({
                                        "kind": "item",
                                        "id": 4000001u32,
                                        "name": "Phần thưởng",
                                        "quantity": 1,
                                        "category": "material",
                                        "container": 3
                                    }));
                                }
                                serde_json::json!({
                                    "mode": "fixed",
                                    "duplicate_policy": dup_policy,
                                    "fixed_rewards": fixed,
                                })
                            } else {
                                let mut main_rw = map_reward_list(
                                    bdef.and_then(|b| {
                                        b.get("main_rewards").and_then(|v| v.as_array())
                                    }),
                                    "tank",
                                );
                                if main_rw.is_empty() {
                                    main_rw.push(serde_json::json!({
                                        "kind": "tank",
                                        "id": 10000001u32,
                                        "name": "Tank hiếm",
                                        "quantity": 1,
                                        "category": "tank"
                                    }));
                                }
                                let mut mat_rw = map_reward_list(
                                    bdef.and_then(|b| {
                                        b.get("material_rewards").and_then(|v| v.as_array())
                                    }),
                                    "material",
                                );
                                if mat_rw.is_empty() {
                                    mat_rw.push(serde_json::json!({
                                        "kind": "item",
                                        "id": 4000001u32,
                                        "name": "Mảnh nâng cấp",
                                        "quantity": 1,
                                        "category": "material",
                                        "container": 3
                                    }));
                                }
                                serde_json::json!({
                                    "mode": "random",
                                    // The native client (`validShopQuote`) only accepts 10/90 here;
                                    // tank eggs' real odds are in their description and the roll.
                                    "main_percent": 10,
                                    "material_percent": 90,
                                    "duplicate_policy": dup_policy,
                                    "main_rewards": main_rw,
                                    "material_rewards": mat_rw,
                                })
                            };
                            serde_json::json!({
                                "kind": "open_box",
                                "policy": "all_or_nothing",
                                "profile_id": pid_u64,
                                "item_id": item_id,
                                "name": box_name,
                                "quantity": qty,
                                "box": box_json,
                            })
                        } else {
                            let pay_opt = offer
                                .and_then(|o| o.payments.iter().find(|p| p.key == pay_key))
                                .or_else(|| offer.and_then(|o| o.payments.first()));
                            let unit_price = pay_opt.map(|p| p.price).unwrap_or(100);
                            let pay_qty = pay_opt.map(|p| p.quantity).unwrap_or(1).max(1);
                            let qty = quantity.max(1);
                            let grant_qty = pay_qty.saturating_mul(qty);
                            let item_id = offer
                                .map(|o| o.item_id as u32)
                                .unwrap_or(goods_id.max(1) as u32);
                            let item_name = offer
                                .map(|o| o.name.clone())
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| {
                                    crate::admin_center::resolve_item_name(
                                        state.db.as_ref(),
                                        u64::from(item_id),
                                    )
                                });
                            let gkind = offer.map(|o| o.grant_kind.as_str()).unwrap_or("item");
                            let rkind = if gkind == "tank" { "tank" } else { "item" };
                            let rcat = match gkind {
                                "tank" => "tank",
                                "skin" => "skin",
                                _ => "item",
                            };
                            let rcont = offer
                                .map(|o| {
                                    if o.grant_kind == "skin" {
                                        6
                                    } else if o.container_type > 0 {
                                        o.container_type
                                    } else {
                                        2
                                    }
                                })
                                .unwrap_or(2);
                            let mut rw_obj = serde_json::json!({
                                "kind": rkind,
                                "id": item_id,
                                "name": item_name,
                                "quantity": grant_qty,
                                "category": rcat,
                            });
                            if rkind != "tank" {
                                rw_obj["container"] = serde_json::json!(rcont);
                            }
                            serde_json::json!({
                                "kind": "buy",
                                "policy": "all_or_nothing",
                                "profile_id": pid_u64,
                                "goods_id": goods_id.max(1),
                                "payment": if pay_key == "alternate" { "alternate" } else { "primary" },
                                "coin_type": if (1..=3).contains(&coin_type) { coin_type } else { 1 },
                                "unit_price": unit_price,
                                "total_price": unit_price * qty as i64,
                                "item_id": item_id,
                                "name": item_name,
                                "quantity": qty,
                                "rewards": [rw_obj]
                            })
                        }
                    };
                    let reply = match action {
                        "preview" => {
                            let gen32 = format!("{:032x}", (pid_u64 << 16) ^ now_ms);
                            let rev64 = format!("{:064x}", now_ms);
                            let tok64 =
                                format!("{:064x}", now_ms.wrapping_mul(2654435761) ^ pid_u64);
                            serde_json::json!({
                                "v": 1,
                                "ok": true,
                                "profile_id": pid_u64,
                                "action": "preview",
                                "request_id": request_id,
                                "operation_id": op_id,
                                "status": "preview",
                                "intent_hash": intent_hash,
                                "proof": {
                                    "generation": gen32,
                                    "revision": rev64,
                                    "expires": now_ms + 120_000,
                                    "token": tok64,
                                },
                                "quote": build_quote(),
                            })
                        }
                        "apply" => {
                            if let Some(db) = state.db.as_ref() {
                                if intent_kind == "open_box" {
                                    match crate::gacha::open_box_atomic(
                                        db,
                                        pid_u64,
                                        box_item_id,
                                        quantity.clamp(1, 50) as u32,
                                        None,
                                    ) {
                                        Ok(rec) => {
                                            out.push(sixcube::encode_s1039_currency_updated(
                                                &rec.currency,
                                            ));
                                            let mut sync_cids = rec.touched_containers.clone();
                                            for base_cid in [2u32, 3u32] {
                                                if !sync_cids.contains(&base_cid) {
                                                    sync_cids.push(base_cid);
                                                }
                                            }
                                            for cid in sync_cids {
                                                let bag = db.load_bag_container(pid_u64, cid);
                                                out.push(sixcube::encode_s1100_container_rows(
                                                    cid, &bag,
                                                ));
                                            }
                                            if !rec.unlocked_tanks.is_empty() {
                                                if let Ok(garage) = db.load_garage_tanks(pid_u64) {
                                                    out.push(sixcube::encode_s1150_garage_rows(
                                                        &garage
                                                            .iter()
                                                            .filter(|t| {
                                                                crate::engine::kits::is_ported(
                                                                    t.tank_id as i64,
                                                                )
                                                            })
                                                            .cloned()
                                                            .collect::<Vec<_>>(),
                                                    ));
                                                }
                                            }
                                            let mut reward_rows: Vec<serde_json::Value> = rec
                                                .grants
                                                .iter()
                                                .map(|rw| {
                                                    let rid = if rw.kind == "currency" {
                                                        match rw.id.as_str().unwrap_or("") {
                                                            "cash" => 1u64,
                                                            "golden" | "silver" => 2u64,
                                                            "gift" => 3u64,
                                                            _ => 2u64,
                                                        }
                                                    } else {
                                                        rw.id
                                                            .as_u64()
                                                            .or_else(|| {
                                                                rw.id.as_str().and_then(|s| {
                                                                    s.parse::<u64>().ok()
                                                                })
                                                            })
                                                            .unwrap_or(4000001)
                                                            .max(1)
                                                    };
                                                    let (cat, rname) = if rw.kind == "tank" {
                                                        (
                                                            "tank",
                                                            crate::db::DbStore::tank_display_name(
                                                                rid as u32,
                                                            ),
                                                        )
                                                    } else if rw.kind == "currency" {
                                                        let cname =
                                                            match rw.id.as_str().unwrap_or("") {
                                                                "cash" => "Xu",
                                                                "golden" | "silver" => "Bạc",
                                                                "gift" => "Xu Khóa",
                                                                _ => "Tiền tệ",
                                                            };
                                                        ("currency", cname.to_string())
                                                    } else if rw.container == 5 {
                                                        (
                                                            "booster",
                                                            crate::admin_center::resolve_item_name(
                                                                Some(db),
                                                                rid,
                                                            ),
                                                        )
                                                    } else if rw.container == 6 {
                                                        (
                                                            "skin",
                                                            crate::admin_center::resolve_item_name(
                                                                Some(db),
                                                                rid,
                                                            ),
                                                        )
                                                    } else {
                                                        (
                                                            "material",
                                                            crate::admin_center::resolve_item_name(
                                                                Some(db),
                                                                rid,
                                                            ),
                                                        )
                                                    };
                                                    let mut obj = serde_json::json!({
                                                        "kind": rw.kind,
                                                        "id": rid,
                                                        "name": rname,
                                                        "quantity": rw.quantity.max(1),
                                                        "category": cat,
                                                    });
                                                    if rw.container > 0 {
                                                        obj["container"] =
                                                            serde_json::json!(rw.container);
                                                    }
                                                    obj
                                                })
                                                .collect();
                                            if reward_rows.is_empty() {
                                                reward_rows.push(serde_json::json!({
                                                    "kind": "item",
                                                    "id": 4000001u32,
                                                    "name": "Phần thưởng",
                                                    "quantity": 1,
                                                    "category": "material",
                                                }));
                                            }
                                            let is_fixed = box_item_id
                                                != crate::gacha::MYSTERY_TANK_EGG_ID
                                                && shop
                                                    .raw_boxes
                                                    .get(&box_item_id.to_string())
                                                    .and_then(|b| {
                                                        b.get("mode").and_then(|v| v.as_str())
                                                    })
                                                    == Some("fixed");
                                            let outcome = if is_fixed {
                                                "fixed"
                                            } else if !rec.unlocked_tanks.is_empty()
                                                || rec.grants.iter().any(|g| g.rare)
                                            {
                                                "main"
                                            } else {
                                                "material"
                                            };
                                            serde_json::json!({
                                                "v": 1,
                                                "ok": true,
                                                "profile_id": pid_u64,
                                                "action": "apply",
                                                "request_id": request_id,
                                                "operation_id": op_id,
                                                "status": "committed",
                                                "receipt": {
                                                    "operation_id": op_id,
                                                    "profile_id": pid_u64,
                                                    "intent_hash": intent_hash,
                                                    "committed_at": now_ms,
                                                    "quote": build_quote(),
                                                    "rewards": reward_rows,
                                                    "outcome": outcome,
                                                }
                                            })
                                        }
                                        Err(msg) => serde_json::json!({
                                            "v": 1,
                                            "ok": false,
                                            "profile_id": pid_u64,
                                            "action": "apply",
                                            "request_id": request_id,
                                            "operation_id": op_id,
                                            "error": { "code": "open_box_failed", "message": msg, "not_committed": true }
                                        }),
                                    }
                                } else {
                                    match db.purchase_shop_offer(
                                        pid_u64,
                                        goods_id,
                                        coin_type,
                                        quantity,
                                        Some(op_id),
                                    ) {
                                        Ok(rec) => {
                                            if rec.grant_kind == "tank" {
                                                if let Ok(garage) = db.load_garage_tanks(pid_u64) {
                                                    out.push(sixcube::encode_s1150_garage_rows(
                                                        &garage
                                                            .iter()
                                                            .filter(|t| {
                                                                crate::engine::kits::is_ported(
                                                                    t.tank_id as i64,
                                                                )
                                                            })
                                                            .cloned()
                                                            .collect::<Vec<_>>(),
                                                    ));
                                                }
                                            } else {
                                                let target_cont = rec.container.max(2);
                                                let bag =
                                                    db.load_bag_container(pid_u64, target_cont);
                                                out.push(sixcube::encode_s1100_container_rows(
                                                    target_cont,
                                                    &bag,
                                                ));
                                            }
                                            out.push(sixcube::encode_s1039_currency_updated(
                                                &rec.currency,
                                            ));
                                            let rkind = if rec.grant_kind == "tank" {
                                                "tank"
                                            } else {
                                                "item"
                                            };
                                            let rcat = match rec.grant_kind.as_str() {
                                                "tank" => "tank",
                                                "skin" => "skin",
                                                _ if rec.container == 5 => "booster",
                                                _ => "item",
                                            };
                                            let mut rw_obj = serde_json::json!({
                                                "kind": rkind,
                                                "id": rec.item_id.max(1),
                                                "name": offer
                                                    .map(|o| o.name.clone())
                                                    .filter(|s| !s.trim().is_empty())
                                                    .unwrap_or_else(|| {
                                                        if rkind == "tank" {
                                                            crate::db::DbStore::tank_display_name(
                                                                rec.item_id as u32,
                                                            )
                                                        } else {
                                                            crate::admin_center::resolve_item_name(
                                                                Some(db),
                                                                rec.item_id,
                                                            )
                                                        }
                                                    }),
                                                "quantity": rec.quantity.max(1),
                                                "category": rcat,
                                            });
                                            if rkind != "tank" {
                                                rw_obj["container"] =
                                                    serde_json::json!(rec.container.max(2));
                                            }
                                            serde_json::json!({
                                                "v": 1,
                                                "ok": true,
                                                "profile_id": pid_u64,
                                                "action": "apply",
                                                "request_id": request_id,
                                                "operation_id": op_id,
                                                "status": "committed",
                                                "receipt": {
                                                    "operation_id": op_id,
                                                    "profile_id": pid_u64,
                                                    "intent_hash": intent_hash,
                                                    "committed_at": now_ms,
                                                    "quote": build_quote(),
                                                    "rewards": [rw_obj],
                                                    "outcome": "purchase",
                                                }
                                            })
                                        }
                                        Err(msg) => serde_json::json!({
                                            "v": 1,
                                            "ok": false,
                                            "profile_id": pid_u64,
                                            "action": "apply",
                                            "request_id": request_id,
                                            "operation_id": op_id,
                                            "error": { "code": "purchase_failed", "message": msg, "not_committed": true }
                                        }),
                                    }
                                }
                            } else {
                                serde_json::json!({
                                    "v": 1,
                                    "ok": false,
                                    "profile_id": pid_u64,
                                    "action": "apply",
                                    "request_id": request_id,
                                    "operation_id": op_id,
                                    "error": { "code": "no_db", "message": "DB chưa sẵn sàng.", "not_committed": true }
                                })
                            }
                        }
                        _ => serde_json::json!({
                            "v": 1,
                            "ok": true,
                            "profile_id": pid_u64,
                            "action": "status",
                            "request_id": request_id,
                            "operation_id": op_id,
                            "status": "not_committed",
                            "receipt": null,
                        }),
                    };
                    out.push(sixcube::encode_s60009_shop_reply(&reply));
                }
            }
        }
        558 => {
            let map_id = r.u32().unwrap_or(201);
            out.push(crate::pve::encode_s1516_pve_record(map_id));
        }
        crate::pve::C_PVE_STAMINA_BUY => {
            if let Some(db) = state.db.as_ref() {
                out.extend(crate::pve::buy_stamina_c78(
                    db,
                    *account_id as u64,
                    &frame.payload,
                ));
            }
        }
        crate::mail::C_MAIL_REQUEST => {
            if let (Some(db), Ok(json_str)) = (state.db.as_ref(), r.string()) {
                if let Ok(req) = serde_json::from_str::<serde_json::Value>(&json_str) {
                    out.extend(crate::mail::handle_mail_request(
                        db,
                        *account_id as u64,
                        &req,
                    ));
                }
            }
        }
        crate::crystals::C_CRYSTAL_EXCHANGE
        | crate::crystals::C_CRYSTAL_LIST
        | crate::crystals::C_CRYSTAL_SAVE_BOARD
        | crate::crystals::C_CRYSTAL_RENAME_BOARD
        | crate::crystals::C_CRYSTAL_SELL
        | crate::crystals::C_CRYSTAL_BIND_TANK
        | crate::crystals::C_CRYSTAL_ROLL
        | crate::crystals::C_CRYSTAL_SYNC_SCHEME => {
            if let Some(db) = state.db.as_ref() {
                out.extend(crate::crystals::handle_crystal_packet(
                    db,
                    *account_id as u64,
                    frame.msg_id,
                    &frame.payload,
                ));
            }
        }
        crate::boosters::C_ECONOMY_REQUEST => {
            if let Some(db) = state.db.as_ref() {
                out.extend(crate::boosters::handle_economy_request(
                    db,
                    *account_id as u64,
                    &frame.payload,
                ));
            }
        }
        crate::boosters::C_BOOSTER_EQUIP
        | crate::boosters::C_BOOSTER_UPGRADE
        | crate::boosters::C_BOOSTER_RANK_UP
        | crate::boosters::C_BOOSTER_FEED
        | crate::boosters::C_BOOSTER_TRANSFER => {
            if let Some(db) = state.db.as_ref() {
                out.extend(crate::boosters::handle_booster_packet(
                    db,
                    *account_id as u64,
                    frame.msg_id,
                    &frame.payload,
                ));
            }
        }
        68 | 69 | 76 | 77 | 320 | 321 | 322 | 651..=672 | 778 => {
            if let Some(db) = state.db.as_ref() {
                out.extend(crate::guilds::handle_guild_packet(
                    db,
                    *account_id as u64,
                    frame.msg_id,
                    &frame.payload,
                ));
            }
        }
        153 => {
            // C153: Equip owned cosmetic avatar (container 4) or background/decorate (container 7).
            if let (Ok(container), Ok(slot_no)) = (r.u32(), r.i16()) {
                let pid = *account_id as u64;
                if let Some(db) = state.db.as_ref() {
                    let res: Result<u32, String> = if container != 4 && container != 7 {
                        Err("Chỉ hỗ trợ đổi avatar hoặc nền nhân vật.".to_string())
                    } else if *active_scene_id != 0 {
                        Err("Hãy về sảnh hoặc phòng chờ để đổi avatar/nền.".to_string())
                    } else {
                        db.with_conn_mut(|conn| {
                            let mut inv = crate::py_storage::read_inventory(conn, pid)
                                .unwrap_or_default();
                            let key = container.to_string();
                            let items = inv
                                .entry(key.clone())
                                .or_insert_with(|| serde_json::json!([]))
                                .as_array_mut()
                                .ok_or_else(|| "Túi đồ không hợp lệ.".to_string())?;
                            let removing = container == 7 && slot_no == -1;
                            let mut chosen_tpl: Option<u32> = if removing { Some(0) } else { None };
                            if !removing {
                                for it in items.iter() {
                                    let sn = it.get("slot_no").and_then(|v| v.as_i64()).unwrap_or(-999) as i16;
                                    let cnt = it.get("count").and_then(|v| v.as_i64()).unwrap_or(0);
                                    if sn == slot_no && cnt > 0 {
                                        chosen_tpl = Some(
                                            it.get("template_id").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                                        );
                                        break;
                                    }
                                }
                            }
                            let new_id = chosen_tpl.ok_or_else(|| {
                                "Không tìm thấy avatar/nền vĩnh viễn trong túi.".to_string()
                            })?;
                            for it in items.iter_mut() {
                                let sn = it.get("slot_no").and_then(|v| v.as_i64()).unwrap_or(-999) as i16;
                                let old_flag = it.get("ext_flag").and_then(|v| v.as_u64()).unwrap_or(0);
                                let new_flag = (old_flag & !32) | if !removing && sn == slot_no { 32 } else { 0 };
                                it["ext_flag"] = serde_json::json!(new_flag);
                            }
                            crate::py_storage::write_inventory(conn, pid, &inv)?;

                            // Persist in cosmetic_shop_profile AND worlds.state
                            let ckey = crate::py_storage::setting_key(pid, "cosmetic_shop_profile");
                            let mut cprof: serde_json::Value = conn
                                .query_row(
                                    "SELECT value FROM settings WHERE name=?1",
                                    rusqlite::params![ckey],
                                    |row| row.get::<_, String>(0),
                                )
                                .ok()
                                .and_then(|s| serde_json::from_str(&s).ok())
                                .filter(|v: &serde_json::Value| v.is_object())
                                .unwrap_or_else(|| serde_json::json!({ "avatar": 0, "decorate": 0 }));
                            if container == 4 {
                                cprof["avatar"] = serde_json::json!(new_id);
                            } else {
                                cprof["decorate"] = serde_json::json!(new_id);
                            }
                            let _ = conn.execute(
                                "INSERT INTO settings(name, value) VALUES(?1, ?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
                                rusqlite::params![ckey, cprof.to_string()],
                            );
                            if let Ok(raw_ws) = conn.query_row(
                                "SELECT state FROM worlds WHERE profile_id=?1",
                                rusqlite::params![pid as i64],
                                |row| row.get::<_, String>(0),
                            ) {
                                if let Ok(mut ws) = serde_json::from_str::<serde_json::Value>(&raw_ws) {
                                    if container == 4 {
                                        ws["avatar"] = serde_json::json!(new_id);
                                    } else {
                                        ws["decorate_id"] = serde_json::json!(new_id);
                                    }
                                    let _ = conn.execute(
                                        "UPDATE worlds SET state=?1 WHERE profile_id=?2",
                                        rusqlite::params![ws.to_string(), pid as i64],
                                    );
                                }
                            }
                            Ok(new_id)
                        })
                    };
                    match res {
                        Ok(new_id) => {
                            let bag = db.load_bag_container(pid, container);
                            out.push(sixcube::encode_s1100_container_rows(container, &bag));
                            if container == 4 {
                                out.push(
                                    sixcube::encode_sixcube_frame(
                                        S_USE_AVATAR,
                                        &new_id.to_le_bytes(),
                                    )
                                    .unwrap(),
                                );
                            } else {
                                let mut w = sixcube::BinWriter::new();
                                w.u8(1).u32(new_id).u16(0);
                                out.push(sixcube::encode_sixcube_frame(85, &w.finish()).unwrap());
                            }
                        }
                        Err(msg) => {
                            let tip = crate::account_ops::tip_packet(153, &msg);
                            if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                out.push(pkt);
                            }
                        }
                    }
                }
            }
        }
        250 => {
            // C250: Native shop/guild purchase (`encodePurchase`: kind, goodsId, coinType, price, count, ...).
            if let (Ok(kind), Ok(goods_id), Ok(coin_type), Ok(price), Ok(count)) =
                (r.i32(), r.u32(), r.u32(), r.i32(), r.i32())
            {
                let pid = *account_id as u64;
                if let Some(db) = state.db.as_ref() {
                    if let Some(guild_pkts) = crate::guilds::handle_guild_purchase_c250(
                        db, pid, kind, goods_id, coin_type, price, count,
                    ) {
                        out.extend(guild_pkts);
                    } else {
                        let res: Result<(u32, [i64; 6], &'static str), String> = (|| {
                            if count < 1 || count > 9999 || price < 0 {
                                return Err("Số lượng hoặc giá mua không hợp lệ.".to_string());
                            }
                            let is_cosmetic_goods = goods_id >= 70_000_000 && goods_id < 90_000_000;
                            let tpl_id = if goods_id >= 900_000_000 {
                                goods_id - 900_000_000
                            } else if goods_id >= 400_000_000 {
                                goods_id - 400_000_000
                            } else if is_cosmetic_goods {
                                goods_id - 70_000_000
                            } else {
                                goods_id
                            };
                            // Lookup live Admin Center price, currency & availability BEFORE locking SQLite connection
                            let (eff_price, eff_coin_type) = if is_cosmetic_goods {
                                if let Some((adm_price, adm_ct, adm_avail)) =
                                    crate::admin_center::cosmetic_shop_price_lookup(
                                        db,
                                        tpl_id as u64,
                                    )
                                {
                                    if !adm_avail {
                                        return Err(
                                            "Vật phẩm này hiện đã ngừng bán trong Cửa Hàng."
                                                .to_string(),
                                        );
                                    }
                                    (adm_price, adm_ct as u32)
                                } else {
                                    (price as i64, coin_type)
                                }
                            } else {
                                (price as i64, coin_type)
                            };
                            let cur_idx = match eff_coin_type {
                                1 => 0usize, // cash (Xu)
                                2 => 1usize, // golden (Bạc)
                                3 => 2usize, // gift / silver (Xu Khóa)
                                _ => return Err("Loại tiền tệ không hợp lệ.".to_string()),
                            };
                            db.with_conn_mut(|conn| {
                                let mut w = crate::py_storage::read_wallet(conn, pid).unwrap_or([0; 6]);
                                let cosmetic_container: Option<u32> = if is_cosmetic_goods {
                                    // Lookup exact container (4=avatar/thời trang, 7=decorate/nền) in cosmetic_shop_catalog
                                    let cat_raw: Option<String> = conn
                                        .query_row(
                                            "SELECT value FROM settings WHERE name IN ('cosmetic_shop_catalog', ?1) LIMIT 1",
                                            rusqlite::params![crate::py_storage::setting_key(pid, "cosmetic_shop_catalog")],
                                            |row| row.get(0),
                                        )
                                        .ok();
                                    let from_cat = cat_raw
                                        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                                        .and_then(|v| {
                                            v.get(&tpl_id.to_string())
                                                .and_then(|r| r.get("container"))
                                                .and_then(|c| c.as_u64())
                                                .map(|c| c as u32)
                                        });
                                    Some(from_cat.unwrap_or_else(|| if tpl_id >= 1_000_000 { 4 } else { 7 }))
                                } else {
                                    None
                                };
                                let ntype: i64 = conn
                                    .query_row(
                                        "SELECT CAST(nType AS INTEGER) FROM client_ItemTemplate_table WHERE nItemId=?1 LIMIT 1",
                                        rusqlite::params![tpl_id.to_string()],
                                        |row| row.get(0),
                                    )
                                    .unwrap_or(0);
                                let container = cosmetic_container.unwrap_or_else(|| match ntype {
                                    24 => 4u32, // avatar
                                    25 => 7u32, // decorate
                                    29 => 6u32, // skin
                                    _ => 2u32,
                                });
                                let total = eff_price.saturating_mul(count as i64);
                                if w[cur_idx] < total {
                                    return Err("Bạn không đủ tiền để mua vật phẩm này.".to_string());
                                }
                                w[cur_idx] -= total;
                                crate::py_storage::write_wallet(conn, pid, w)?;
                                if container == 4 || container == 7 {
                                    let mut inv = crate::py_storage::read_inventory(conn, pid)
                                        .unwrap_or_default();
                                    let key = container.to_string();
                                    let items = inv
                                        .entry(key)
                                        .or_insert_with(|| serde_json::json!([]))
                                        .as_array_mut()
                                        .ok_or_else(|| "Túi đồ không hợp lệ.".to_string())?;
                                    if items.iter().any(|it| {
                                        it.get("template_id").and_then(|v| v.as_u64()) == Some(tpl_id as u64)
                                            && it.get("count").and_then(|v| v.as_i64()).unwrap_or(0) > 0
                                    }) {
                                        return Err("Bạn đã sở hữu món này vĩnh viễn.".to_string());
                                    }
                                    let occupied: std::collections::HashSet<i64> = items
                                        .iter()
                                        .filter_map(|it| it.get("slot_no").and_then(|v| v.as_i64()))
                                        .collect();
                                    let free_slot = (0..120i64).find(|s| !occupied.contains(s)).unwrap_or(items.len() as i64);
                                    let now_s = (sixcube::now_unix_ms() / 1000) as i64;
                                    items.push(serde_json::json!({
                                        "uuid": format!("cosmetic-{}-{}", tpl_id, sixcube::now_unix_ms()),
                                        "template_id": tpl_id,
                                        "count": 1,
                                        "create_time": now_s,
                                        "life_time": 0,
                                        "ext_flag": 0,
                                        "slot_no": free_slot
                                    }));
                                    crate::py_storage::write_inventory(conn, pid, &inv)?;
                                } else {
                                    crate::progression::grant_item(conn, pid, tpl_id as u64, count as i64)?;
                                }
                                Ok((container, w, "Đã mua vĩnh viễn. Vào Túi đồ để chọn sử dụng."))
                            })
                        })(
                        );
                        match res {
                            Ok((container, w, msg)) => {
                                let cur = crate::db::CurrencyState {
                                    cash: w[0],
                                    golden: w[1],
                                    silver: w[2],
                                    honor: w[3],
                                    crystal: w[4],
                                    present_point: w[5],
                                };
                                out.push(sixcube::encode_s1039_currency_updated(&cur));
                                let bag = db.load_bag_container(pid, container);
                                out.push(sixcube::encode_s1100_container_rows(container, &bag));
                                let tip = crate::account_ops::tip_packet(250, msg);
                                if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                    out.push(pkt);
                                }
                                let mut ack = sixcube::BinWriter::new();
                                ack.i32(1).u32(goods_id).u32(0);
                                out.push(
                                    sixcube::encode_sixcube_frame(1041, &ack.finish()).unwrap(),
                                );
                                out.push(sixcube::encode_s1045_limits());
                            }
                            Err(msg) => {
                                let tip = crate::account_ops::tip_packet(250, &msg);
                                if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                    out.push(pkt);
                                }
                                let mut fail = sixcube::BinWriter::new();
                                fail.i32(1).u32(0).u32(0);
                                out.push(
                                    sixcube::encode_sixcube_frame(1042, &fail.finish()).unwrap(),
                                );
                            }
                        }
                    }
                }
            }
        }
        sixcube::C_PRIMARY_TANK => {
            if let Ok(tank_uuid) = r.string() {
                if let Some(db) = state.db.as_ref() {
                    let pid = *account_id as u64;
                    clear_selected_battle_tank(pid);
                    match db.set_primary_tank(pid, &tank_uuid) {
                        Ok(updated) if !updated.is_empty() => {
                            for row in &updated {
                                out.push(sixcube::encode_s1151_tank_updated(row, 8));
                            }
                            sync_waiting_room_visuals(state, pid, player_name, &mut out);
                        }
                        _ => {
                            // Fallback for guest accounts whose starter tank isn't persisted in `garage`
                            if let Some(tid) = tank_uuid
                                .strip_prefix("tank-")
                                .and_then(|s| s.parse::<u32>().ok())
                            {
                                let fallback = crate::db::GarageTankRow {
                                    uuid: tank_uuid,
                                    tank_id: tid,
                                    level: 10,
                                    exp: 0,
                                    ext_flag: 2,
                                    strengthen_level: 0,
                                    external_id: 0,
                                    war_count: 0,
                                    week_war_count: 0,
                                    container_type: 0,
                                    cash_hire: 0,
                                    coin_hire: 0,
                                    exist_time: 0,
                                    halo_id: 0,
                                    skin_frame_type: 0,
                                    own_time: 0,
                                    strengthen_count: 0,
                                    common_skill_id: 0,
                                    crystal_scheme_id: 0,
                                    talent_page_uuid: String::new(),
                                    proficiency: 0,
                                    battle_gains: 0,
                                };
                                out.push(sixcube::encode_s1151_tank_updated(&fallback, 8));
                            } else {
                                out.push(sixcube::encode_s1153_tank_op_failed(&tank_uuid, 8));
                            }
                        }
                    }
                } else {
                    out.push(sixcube::encode_s1153_tank_op_failed(&tank_uuid, 8));
                }
            }
        }
        C_TICK => {
            if *account_id > 0 {
                state.lobby.touch_player(*account_id as u64);
            }
            out.push(battle_s1003(state, *account_id, *active_scene_id));
        }
        C_CHAT_HEARTBEAT => {
            // Keepalive; no response required by `protocol.js`
        }
        C_HALL_REQUEST => {
            let room_type = r.u8().unwrap_or(1);
            let site = r.i32().unwrap_or(0);
            out.push(encode_public_hall_s1724(state, room_type, site));
        }
        304 => {
            // C304 EnterPve: directly start a solo PvE battle for the requested stage/difficulty mapId.
            let req_map_id = r.u32().unwrap_or(0);
            let pid = *account_id as u64;
            match crate::pve::resolve_pve_map(req_map_id) {
                Ok((normal_map_id, difficulty)) => {
                    let room_name = if difficulty == 1 {
                        "PvE đơn (Khó offline)".to_string()
                    } else {
                        "PvE đơn".to_string()
                    };
                    // Leave any existing non-battle room first so create_room succeeds cleanly.
                    if let Some((old_rid, rem)) = state.lobby.leave_room(pid) {
                        if rem == 0 {
                            if let Some(h) = state.remove_battle(old_rid) {
                                h.stop();
                            }
                        }
                    }
                    if let Ok(created) = state.lobby.create_room(
                        pid,
                        player_name.clone(),
                        room_name.clone(),
                        Some(1),
                    ) {
                        let room = state
                            .lobby
                            .set_room_map_config(pid, normal_map_id, Some(4), Some(room_name))
                            .unwrap_or(created);
                        let _ = state.lobby.set_ready(pid, true);
                        clear_selected_battle_tank(pid);
                        if let Ok((room_id, _)) = state.lobby.start_battle(pid) {
                            let (vis, _) = build_room_context(state, Some(&room), pid, player_name);
                            let state_weak = Arc::downgrade(state);
                            let on_finish: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |rid| {
                                if let Some(st) = state_weak.upgrade() {
                                    st.lobby.finish_battle(rid);
                                    let _ = st.remove_battle(rid);
                                }
                            });
                            let Some(handle) =
                                start_engine_match(state, &room, &vis, normal_map_id, on_finish)
                            else {
                                let _ = state.lobby.finish_battle(room_id);
                                out.push(sixcube::encode_s902_error(
                                    "Không thể khởi tạo engine trận đấu.",
                                ));
                                return out;
                            };
                            *battle_rx = Some(handle.subscribe());
                            *active_scene_id = room_id as u32;
                            *scene_entered = false;
                            state.insert_battle(room_id, handle);
                            out.push(sixcube::encode_s1705_battle_start_with_visuals(
                                room_id as u32,
                                &room,
                                &vis,
                            ));
                        }
                    }
                }
                Err(msg) => {
                    out.push(sixcube::encode_s902_error(&msg));
                }
            }
        }
        C_CREATE_ROOM => {
            let room_type = r.u8().unwrap_or(1);
            let _mode = r.u8().unwrap_or(1);
            let map_id = r.u32().unwrap_or(101);
            let _password = r.u32().unwrap_or(0);
            let name = r.string().unwrap_or_default();
            let pid = *account_id as u64;
            if room_type == 4 {
                match crate::pve::resolve_pve_map(map_id) {
                    Ok((normal_map_id, difficulty)) => {
                        let room_name = if difficulty == 1 {
                            "Phó bản đội (Khó)".to_string()
                        } else {
                            "Phó bản đội".to_string()
                        };
                        let existing_pve = state
                            .lobby
                            .room_of_player(pid)
                            .and_then(|rid| {
                                state
                                    .lobby
                                    .list_rooms()
                                    .into_iter()
                                    .find(|rm| rm.room_id == rid)
                            })
                            .filter(|rm| crate::pve::resolve_pve_map(rm.map_id).is_ok());
                        let room_opt = if existing_pve.is_some() {
                            state
                                .lobby
                                .set_room_map_config(pid, normal_map_id, Some(4), Some(room_name))
                                .ok()
                        } else {
                            if let Some((old_rid, rem)) = state.lobby.leave_room(pid) {
                                if rem == 0 {
                                    if let Some(h) = state.remove_battle(old_rid) {
                                        h.stop();
                                    }
                                }
                            }
                            state
                                .lobby
                                .create_room(pid, player_name.clone(), room_name.clone(), Some(3))
                                .ok()
                                .and_then(|created| {
                                    state
                                        .lobby
                                        .set_room_map_config(
                                            pid,
                                            normal_map_id,
                                            Some(4),
                                            Some(room_name),
                                        )
                                        .ok()
                                        .or(Some(created))
                                })
                        };
                        if let Some(room) = room_opt {
                            let (vis, online) =
                                build_room_context(state, Some(&room), pid, player_name);
                            let s1700 =
                                sixcube::encode_s1700_room_entered_with_visuals(&room, &vis);
                            let s60007 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                "changed",
                                "",
                                Some(&room),
                                &vis,
                                &online,
                            );
                            state.broadcast_room_frames(
                                &room,
                                pid,
                                &[s1700.clone(), s60007.clone()],
                            );
                            out.push(s1700);
                            out.push(s60007);
                            broadcast_hall_rooms(state, pid);
                        }
                    }
                    Err(msg) => {
                        out.push(sixcube::encode_s902_error(&msg));
                    }
                }
            } else {
                if sotai_rooms_excluding_sole_owner(state, pid) >= MAX_SOTAI_ROOMS {
                    out.push(sixcube::encode_s902_error(
                        "Hiện đã đạt giới hạn tối đa 10 phòng So Tài. Hãy tham gia phòng có sẵn hoặc thử lại sau.",
                    ));
                    return out;
                }
                if let Some((old_rid, rem)) = state.lobby.leave_room(pid) {
                    if rem == 0 {
                        if let Some(h) = state.remove_battle(old_rid) {
                            h.stop();
                        }
                    }
                }
                if let Ok(room) = state.lobby.create_room(
                    pid,
                    player_name.clone(),
                    name,
                    Some(state.config.max_players_per_room),
                ) {
                    let room = apply_saved_bot_setup(state, pid).unwrap_or(room);
                    let (vis, online) = build_room_context(state, Some(&room), pid, player_name);
                    out.push(sixcube::encode_s1700_room_entered_with_visuals(&room, &vis));
                    out.push(sixcube::encode_s60007_rooms_reply_with_visuals(
                        "changed",
                        "",
                        Some(&room),
                        &vis,
                        &online,
                    ));
                    broadcast_hall_rooms(state, pid);
                }
            }
        }
        C_JOIN_ROOM => {
            if let Ok(room_id) = r.u32() {
                let pid = *account_id as u64;
                if room_id == 0 {
                    // GIA NHẬP NHANH (So Tài): auto-match with other searching humans (no accept popup),
                    // fill remaining slots with full LV 5-6 bots, and jump straight to Pick Tank (S1721)!
                    if state.lobby.room_of_player(pid).is_some() {
                        let _ = state.lobby.leave_room(pid);
                    }
                    let existing_qm: Option<u64> =
                        quick_match_deadlines().lock().ok().and_then(|m| {
                            let all = state.lobby.list_rooms();
                            m.keys().copied().find(|rid| {
                                all.iter().any(|rm| {
                                    rm.room_id == *rid
                                        && rm.status == crate::protocol::RoomStatus::Waiting
                                        && rm.players.len() < 10
                                })
                            })
                        });
                    if let Some(qm_rid) = existing_qm {
                        if let Ok(mut room) =
                            state.lobby.join_room(qm_rid, pid, player_name.clone())
                        {
                            // Balance human onto opposite camp when matching 2+ players
                            let c1 = room.players.iter().filter(|p| p.camp == 1).count();
                            let c2 = room.players.iter().filter(|p| p.camp == 2).count();
                            if c1 > c2 + 1 {
                                room = state.lobby.switch_camp(pid, Some(2)).unwrap_or(room);
                            }
                            let (vis, online) =
                                build_room_context(state, Some(&room), pid, player_name);
                            let s1700 =
                                sixcube::encode_s1700_room_entered_with_visuals(&room, &vis);
                            let s60007 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                "changed",
                                "",
                                Some(&room),
                                &vis,
                                &online,
                            );
                            out.push(s1700);
                            out.push(s60007);
                            // 2+ humans matched together: launch straight into Pick Tank (5v5 with LV 5-6 bots)!
                            launch_quick_match_to_pick_tank(state, qm_rid);
                        }
                    } else {
                        if sotai_rooms_excluding_sole_owner(state, pid) >= MAX_SOTAI_ROOMS {
                            out.push(sixcube::encode_s902_error(
                                "Hiện đã đạt giới hạn tối đa 10 phòng So Tài. Hãy tham gia phòng có sẵn hoặc thử lại sau.",
                            ));
                            return out;
                        }
                        const QM_MAPS: &[u32] = &[1, 4, 7, 9, 10, 12, 17, 19, 20, 34, 35, 37, 50];
                        let pick_map =
                            QM_MAPS[(sixcube::now_unix_ms() as usize / 1000) % QM_MAPS.len()];
                        if let Ok(created) = state.lobby.create_room(
                            pid,
                            player_name.clone(),
                            "Ghép Nhanh · So Tài".to_string(),
                            Some(10),
                        ) {
                            let room = state
                                .lobby
                                .set_room_map_config(pid, pick_map, Some(2), None)
                                .unwrap_or(created);
                            if let Ok(mut qm) = quick_match_deadlines().lock() {
                                qm.insert(room.room_id, sixcube::now_unix_ms() + 4500);
                            }
                            let (vis, online) =
                                build_room_context(state, Some(&room), pid, player_name);
                            out.push(sixcube::encode_s1700_room_entered_with_visuals(&room, &vis));
                            out.push(sixcube::encode_s60007_rooms_reply_with_visuals(
                                "changed",
                                "",
                                Some(&room),
                                &vis,
                                &online,
                            ));
                            let tip = crate::account_ops::tip_packet(
                                60006,
                                "Đang ghép trận So Tài (5s)... Có người tìm chung sẽ vào chọn tank ngay!",
                            );
                            if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                out.push(pkt);
                            }
                            broadcast_hall_rooms(state, pid);
                        }
                    }
                } else {
                    // Clean up any stale non-battle waiting room on this player before joining
                    if let Some(old_rid) = state.lobby.room_of_player(pid) {
                        if old_rid != room_id as u64
                            && state.get_battle(old_rid).is_none()
                            && !state.is_in_prebattle(old_rid)
                        {
                            evict_player_from_waiting_room(state, pid, player_name);
                        }
                    }
                    let target_meta = state
                        .lobby
                        .list_rooms()
                        .into_iter()
                        .find(|rm| rm.room_id == room_id as u64);
                    let join_err: Option<String> = match target_meta {
                        None => Some("Phòng không còn tồn tại.".to_string()),
                        Some(ref rm) if state.is_in_prebattle(rm.room_id) => {
                            Some("Phòng đang chọn tank, không thể gia nhập.".to_string())
                        }
                        Some(ref rm) if rm.status != crate::protocol::RoomStatus::Waiting => {
                            Some("Phòng đang trong trận, không thể gia nhập.".to_string())
                        }
                        Some(ref rm) if rm.players.len() >= rm.max_players => {
                            Some("Phòng đã đủ người.".to_string())
                        }
                        Some(_) => None,
                    };
                    if let Some(err_msg) = join_err {
                        let tip = crate::account_ops::tip_packet(C_JOIN_ROOM as u32, &err_msg);
                        if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                            out.push(pkt);
                        }
                        out.push(encode_public_hall_s1724(state, 1, 0));
                    } else {
                        match state
                            .lobby
                            .join_room(room_id as u64, pid, player_name.clone())
                        {
                            Ok(mut room) => {
                                let is_qm = quick_match_deadlines()
                                    .lock()
                                    .map(|m| m.contains_key(&room.room_id))
                                    .unwrap_or(false);
                                if is_qm {
                                    let c1 = room.players.iter().filter(|p| p.camp == 1).count();
                                    let c2 = room.players.iter().filter(|p| p.camp == 2).count();
                                    if c1 > c2 + 1 {
                                        room =
                                            state.lobby.switch_camp(pid, Some(2)).unwrap_or(room);
                                    }
                                }
                                let (vis, online) =
                                    build_room_context(state, Some(&room), pid, player_name);
                                let s1700 =
                                    sixcube::encode_s1700_room_entered_with_visuals(&room, &vis);
                                let s60007 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                    "changed",
                                    "",
                                    Some(&room),
                                    &vis,
                                    &online,
                                );
                                state.broadcast_room_frames(
                                    &room,
                                    pid,
                                    &[s1700.clone(), s60007.clone()],
                                );
                                out.push(s1700);
                                out.push(s60007);
                                if is_qm {
                                    launch_quick_match_to_pick_tank(state, room.room_id);
                                } else {
                                    broadcast_hall_rooms(state, pid);
                                }
                            }
                            Err(_) => {
                                let tip = crate::account_ops::tip_packet(
                                    C_JOIN_ROOM as u32,
                                    "Không thể gia nhập phòng này.",
                                );
                                if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                    out.push(pkt);
                                }
                                out.push(encode_public_hall_s1724(state, 1, 0));
                            }
                        }
                    }
                }
            }
        }
        C_ROOM_OP => {
            let op = r.u8().unwrap_or(0);
            let target = r.u32().unwrap_or(0);
            match op {
                ROOM_OP_LEAVE => {
                    *battle_rx = None;
                    *scene_entered = false;
                    *active_scene_id = 0;
                    clear_player_ranked_postmatch(*account_id as u64);
                    if let Some((room_id, remaining)) = state.lobby.leave_room(*account_id as u64) {
                        if remaining == 0 {
                            state.clear_prebattle(room_id);
                            if let Some(h) = state.remove_battle(room_id) {
                                h.stop();
                            }
                        } else if let Some(rem_room) = state
                            .lobby
                            .list_rooms()
                            .into_iter()
                            .find(|rm| rm.room_id == room_id)
                        {
                            let (rvis, ronline) = build_room_context(
                                state,
                                Some(&rem_room),
                                *account_id as u64,
                                player_name,
                            );
                            let rs1700 =
                                sixcube::encode_s1700_room_entered_with_visuals(&rem_room, &rvis);
                            let rs60007 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                "changed",
                                "",
                                Some(&rem_room),
                                &rvis,
                                &ronline,
                            );
                            broadcast_room_frames_active(
                                state,
                                &rem_room,
                                *account_id as u64,
                                &[rs60007, rs1700],
                            );
                        }
                        broadcast_hall_rooms(state, *account_id as u64);
                    }
                    let (vis, online) =
                        build_room_context(state, None, *account_id as u64, player_name);
                    out.push(sixcube::encode_s1701_room_op(op, *account_id, target));
                    out.push(sixcube::encode_s60007_rooms_reply_with_visuals(
                        "changed", "", None, &vis, &online,
                    ));
                    out.push(sixcube::encode_s1017_back_to_main());
                }
                ROOM_OP_READY | ROOM_OP_CANCEL_READY => {
                    let ready = op == ROOM_OP_READY;
                    if let Ok(room) = state.lobby.set_ready(*account_id as u64, ready) {
                        let (vis, online) =
                            build_room_context(state, Some(&room), *account_id as u64, player_name);
                        let s1700 = sixcube::encode_s1700_room_entered_with_visuals(&room, &vis);
                        let s60007 = sixcube::encode_s60007_rooms_reply_with_visuals(
                            "changed",
                            "",
                            Some(&room),
                            &vis,
                            &online,
                        );
                        broadcast_room_frames_active(
                            state,
                            &room,
                            *account_id as u64,
                            &[s60007.clone(), s1700.clone()],
                        );
                        out.push(sixcube::encode_s1701_room_op(op, *account_id, target));
                        out.push(s60007);
                        out.push(s1700);
                    }
                }
                24 => {
                    // ROOM_OP 24: start solo or 3-player Co-op PvE room directly (m81314_connection.js::startPveRoom).
                    let pid = *account_id as u64;
                    if let Some(rid) = state.lobby.room_of_player(pid) {
                        if let Some(cur_room) = state
                            .lobby
                            .list_rooms()
                            .into_iter()
                            .find(|rm| rm.room_id == rid)
                        {
                            for pl in &cur_room.players {
                                clear_selected_battle_tank(pl.player_id);
                                let _ = state.lobby.set_ready(pl.player_id, true);
                            }
                        }
                    }
                    let _ = state.lobby.set_ready(pid, true);
                    if let Ok((room_id, _)) = state.lobby.start_battle(pid) {
                        if let Some(room) = state
                            .lobby
                            .list_rooms()
                            .into_iter()
                            .find(|rm| rm.room_id == room_id)
                        {
                            let (vis, _) = build_room_context(state, Some(&room), pid, player_name);
                            let map_id = if room.map_id > 0 { room.map_id } else { 201 };
                            let state_weak = Arc::downgrade(state);
                            let on_finish: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |rid| {
                                if let Some(st) = state_weak.upgrade() {
                                    st.lobby.finish_battle(rid);
                                    let _ = st.remove_battle(rid);
                                }
                            });
                            let Some(handle) =
                                start_engine_match(state, &room, &vis, map_id, on_finish)
                            else {
                                let _ = state.lobby.finish_battle(room_id);
                                out.push(sixcube::encode_s902_error(
                                    "Không thể khởi tạo engine trận đấu.",
                                ));
                                return out;
                            };
                            *battle_rx = Some(handle.subscribe());
                            *active_scene_id = room_id as u32;
                            *scene_entered = false;
                            state.insert_battle(room_id, handle);
                            let s1705 = sixcube::encode_s1705_battle_start_with_visuals(
                                room_id as u32,
                                &room,
                                &vis,
                            );
                            for pl in &room.players {
                                if pl.player_id != pid {
                                    state.send_to_peer(
                                        pl.player_id,
                                        crate::gateway::PeerEvent::AttachBattle {
                                            room_id,
                                            scene_id: room_id as u32,
                                        },
                                    );
                                    state.send_to_peer(
                                        pl.player_id,
                                        crate::gateway::PeerEvent::SendFrame(s1705.clone()),
                                    );
                                }
                            }
                            out.push(s1705);
                            broadcast_hall_rooms(state, pid);
                        }
                    }
                }
                _ => {
                    out.push(sixcube::encode_s1701_room_op(op, *account_id, target));
                }
            }
        }
        C_START_MATCH => {
            let req_room_type = r.u8().unwrap_or(1);
            // Real HTML5 client sends room_type >= 2 (PK=2, PvE=4, Ranked=9) and waits for S1721 `prebattle`
            // (SelectTankWindow). Legacy integration test sends room_type=1 and waits for S1705 directly.
            if req_room_type != 1 {
                if let Some(room) = state
                    .lobby
                    .room_of_player(*account_id as u64)
                    .and_then(|rid| {
                        state
                            .lobby
                            .list_rooms()
                            .into_iter()
                            .find(|rm| rm.room_id == rid)
                    })
                {
                    begin_prebattle_session(state, room.room_id, req_room_type, 60);
                    let (vis, _) =
                        build_room_context(state, Some(&room), *account_id as u64, player_name);
                    let sid = room.room_id as u32;
                    *active_scene_id = sid;
                    let s1721 = sixcube::encode_s1721_prebattle_with_visuals(
                        sid,
                        &room,
                        &vis,
                        req_room_type,
                        60,
                    );
                    for p in &room.players {
                        if p.player_id != *account_id as u64 {
                            state.send_to_peer(
                                p.player_id,
                                crate::gateway::PeerEvent::SetActiveScene(sid),
                            );
                            state.send_to_peer(
                                p.player_id,
                                crate::gateway::PeerEvent::SendFrame(s1721.clone()),
                            );
                        }
                    }
                    out.push(s1721);
                }
            } else if let Ok((room_id, _player_ids)) = state.lobby.start_battle(*account_id as u64)
            {
                let state_weak = Arc::downgrade(state);
                let on_finish = Arc::new(move |rid: u64| {
                    if let Some(st) = state_weak.upgrade() {
                        st.lobby.finish_battle(rid);
                        let _ = st.remove_battle(rid);
                    }
                });

                if let Some(room) = state
                    .lobby
                    .list_rooms()
                    .into_iter()
                    .find(|rm| rm.room_id == room_id)
                {
                    let (vis, _) =
                        build_room_context(state, Some(&room), *account_id as u64, player_name);
                    let map_id = if room.map_id > 0 {
                        room.map_id
                    } else {
                        crate::fixtures::DEFAULT_MAP_ID
                    };
                    let Some(handle) = start_engine_match(state, &room, &vis, map_id, on_finish)
                    else {
                        let _ = state.lobby.finish_battle(room_id);
                        out.push(sixcube::encode_s902_error(
                            "Không thể khởi tạo engine trận đấu.",
                        ));
                        return out;
                    };
                    *battle_rx = Some(handle.subscribe());
                    *active_scene_id = room_id as u32;
                    state.insert_battle(room_id, handle);

                    let s1705 = sixcube::encode_s1705_battle_start_with_visuals(
                        room_id as u32,
                        &room,
                        &vis,
                    );
                    for p in &room.players {
                        if p.player_id != *account_id as u64 {
                            state.send_to_peer(
                                p.player_id,
                                crate::gateway::PeerEvent::AttachBattle {
                                    room_id,
                                    scene_id: room_id as u32,
                                },
                            );
                            state.send_to_peer(
                                p.player_id,
                                crate::gateway::PeerEvent::SendFrame(s1705.clone()),
                            );
                        }
                    }
                    out.push(s1705);
                }
            }
        }
        C_SELECT_TANK => {
            let _scene_id = r.u32().unwrap_or(0);
            let tank_id = r.u32().unwrap_or(DEFAULT_TANK_ID);
            let container_type = r.u32().unwrap_or(0);
            let pid = *account_id as u64;
            let cur_room = state.lobby.room_of_player(pid).and_then(|rid| {
                state
                    .lobby
                    .list_rooms()
                    .into_iter()
                    .find(|rm| rm.room_id == rid)
            });
            // During a Ranked draft (tabs opened before the draft screen existed) this only shows
            // the tank to the own team; locking follows the turns.
            if let Some(rm) = cur_room.as_ref().filter(|r| crate::rank_draft::running(r.room_id)) {
                let res = crate::rank_draft::with(rm.room_id, |d| d.want(pid, tank_id as i64));
                out.push(match res {
                    Some(Err(e)) => system_tip_frame(&e.1),
                    _ => tank_selected_frame(state, pid, tank_id),
                });
                return out;
            }
            // Reject banned tank in Ranked ban/pick
            let is_banned = cur_room.as_ref().is_some_and(|rm| {
                crate::rank_draft::banned_tanks(rm.room_id).contains(&(tank_id as i64))
            });
            // Reject tank already locked by a teammate on the same camp in Ranked
            let is_taken_by_teammate = cur_room
                .as_ref()
                .map(|rm| ranked_teammate_locked_tanks(state, rm, pid).contains(&tank_id))
                .unwrap_or(false);
            if !crate::engine::kits::is_ported(tank_id as i64) {
                let mut tw = sixcube::BinWriter::new();
                tw.u32(0)
                    .i32(3997)
                    .u16(1)
                    .string("Tank này chưa được mở trong phiên bản hiện tại.");
                out.push(sixcube::encode_sixcube_frame(1501, &tw.finish()).unwrap());
            } else if is_banned {
                let mut tw = sixcube::BinWriter::new();
                tw.u32(0)
                    .i32(3997)
                    .u16(1)
                    .string("Tank này đã bị cấm trong trận Xếp Hạng.");
                out.push(sixcube::encode_sixcube_frame(1501, &tw.finish()).unwrap());
            } else if is_taken_by_teammate {
                let mut tw = sixcube::BinWriter::new();
                tw.u32(0)
                    .i32(3997)
                    .u16(1)
                    .string("Đồng đội đã chọn tank này trong trận Xếp Hạng. Vui lòng chọn tank khác.");
                out.push(sixcube::encode_sixcube_frame(1501, &tw.finish()).unwrap());
            } else {
                // Save picked tank for this battle (keeps primary garage tank intact) & resolve real skin
                if let Ok(mut map) = selected_battle_tanks().lock() {
                    map.insert(pid, tank_id);
                }
                let (ext_id, skin_frame) = if let Some(db) = state.db.as_ref() {
                    db.load_garage_tanks(pid)
                        .ok()
                        .and_then(|g| g.into_iter().find(|t| t.tank_id == tank_id))
                        .map(|t| (t.external_id, t.skin_frame_type as u32))
                        .unwrap_or((0, 0))
                } else {
                    (0, 0)
                };
                let mut w = sixcube::BinWriter::new();
                w.u32(*account_id)
                    .u32(tank_id)
                    .u32(container_type)
                    .u32(ext_id)
                    .u32(skin_frame)
                    .u32(0);
                let s_sel = sixcube::encode_sixcube_frame(S_TANK_SELECTED, &w.finish()).unwrap();
                if let Some(room) = cur_room {
                    state.broadcast_room_frames(&room, pid, std::slice::from_ref(&s_sel));
                }
                out.push(s_sel);
            }
        }
        C_CONFIRM_TANK => {
            let pid = *account_id as u64;
            let chosen_tank = resolve_player_visual(state.db.as_ref(), pid).tank_id;
            let chosen_tank = if chosen_tank > 0 {
                chosen_tank
            } else {
                DEFAULT_TANK_ID
            };
            let cur_room = state.lobby.room_of_player(pid).and_then(|rid| {
                state
                    .lobby
                    .list_rooms()
                    .into_iter()
                    .find(|rm| rm.room_id == rid)
            });
            if let Some(rm) = cur_room.as_ref().filter(|r| crate::rank_draft::running(r.room_id)) {
                let now_ms = sixcube::now_unix_ms() as i64;
                let res = crate::rank_draft::with(rm.room_id, |d| {
                    let want = d.seats().find(|s| s.id == pid).map_or(0, |s| s.want);
                    d.lock(pid, if want > 0 { want } else { chosen_tank as i64 }, now_ms)
                });
                // The draft task announces the lock to the whole room.
                if let Some(Err(e)) = res {
                    out.push(system_tip_frame(&e.1));
                }
                return out;
            }
            if let Some(ref room) = cur_room {
                let is_banned =
                    crate::rank_draft::banned_tanks(room.room_id).contains(&(chosen_tank as i64));
                if is_banned {
                    let mut tw = sixcube::BinWriter::new();
                    tw.u32(0)
                        .i32(3997)
                        .u16(1)
                        .string("Tank này đã bị cấm trong trận Xếp Hạng. Vui lòng chọn tank khác.");
                    out.push(sixcube::encode_sixcube_frame(1501, &tw.finish()).unwrap());
                    return out;
                }
                if ranked_teammate_locked_tanks(state, room, pid).contains(&chosen_tank) {
                    let mut tw = sixcube::BinWriter::new();
                    tw.u32(0)
                        .i32(3997)
                        .u16(1)
                        .string("Đồng đội đã chọn tank này trong trận Xếp Hạng. Vui lòng chọn tank khác.");
                    out.push(sixcube::encode_sixcube_frame(1501, &tw.finish()).unwrap());
                    return out;
                }
            }
            let mut w = sixcube::BinWriter::new();
            w.u32(*account_id).u32(chosen_tank).u32(0);
            let s_lock = sixcube::encode_sixcube_frame(S_TANK_LOCKED, &w.finish()).unwrap();
            out.push(s_lock.clone());

            // Wait until all human players in the room have locked their tank, then start ONCE & broadcast S1705!
            if let Some(room) = cur_room {
                let room_id = room.room_id;
                let _ = state.lobby.set_ready(pid, true);
                state.broadcast_room_frames(&room, pid, std::slice::from_ref(&s_lock));
                if !state.mark_tank_confirmed(&room, pid) {
                    // Other human teammates/opponents are still picking their tank
                } else if state.take_prebattle(room_id, None).is_some()
                    || state.get_battle(room_id).is_none()
                {
                    match launch_battle_for_room(state, room_id, Some(pid), Some(player_name)) {
                        Some((handle, s1705)) => {
                            *battle_rx = Some(handle.subscribe());
                            *active_scene_id = room_id as u32;
                            *scene_entered = false;
                            out.push(s1705);
                        }
                        None => {
                            if state.get_battle(room_id).is_none() {
                                out.push(sixcube::encode_s902_error(
                                    "Không thể khởi tạo engine trận đấu.",
                                ));
                                return out;
                            }
                        }
                    }
                }
            }
        }
        C_LOAD_PROGRESS => {
            let scene_id = r.u32().unwrap_or(0);
            let aid = r.u32().unwrap_or(*account_id);
            let delay = r.u32().unwrap_or(0);
            let loaded = r.u32().unwrap_or(100);
            crate::gateway::note_ping(*account_id as u64, delay);
            if let Some(tx) = engine_tx_for(state, *account_id, scene_id) {
                // multiplayer_battle.loaded: S1709 for every member is fanned out by the room.
                let _ = tx.try_send(crate::engine::service::EngineCmd::Loaded {
                    profile: *account_id as u64,
                    progress: loaded as i64,
                });
            } else {
                out.push(sixcube::encode_s1709_room_loaded(aid, delay, loaded));
            }
        }
        C_BATTLE_ENTER => {
            let mut scene_id = r.u32().unwrap_or(*active_scene_id);
            if scene_id == 0 {
                scene_id = *active_scene_id;
            }
            if scene_id == 0 {
                if let Some(rid) = state.lobby.room_of_player(*account_id as u64) {
                    scene_id = rid as u32;
                }
            }
            *active_scene_id = scene_id;
            *scene_entered = true;
            if battle_rx.is_none() {
                if let Some(h) = state.get_battle(scene_id as u64) {
                    *battle_rx = Some(h.subscribe());
                }
            }
            // Synchronize client combat clock immediately on battle entry (S1003)
            out.push(battle_s1003(state, *account_id, scene_id));
            if let Some(tx) = engine_tx_for(state, *account_id, scene_id) {
                // multiplayer_battle.entry: snapshot (or barrier) arrives as EngineFrames.
                let _ = tx.try_send(crate::engine::service::EngineCmd::Entry {
                    profile: *account_id as u64,
                });
                return out;
            }
            // Send S1550 (sceneSelf) + S1551 (sceneOthers) + S1586 (sceneEntered) using REAL map spawns, REAL tank, and REAL room bots
            let catalog = GameCatalog::shared();
            let room_opt = state
                .lobby
                .list_rooms()
                .into_iter()
                .find(|rm| rm.room_id == scene_id as u64);
            let map_id = room_opt
                .as_ref()
                .map(|rm| {
                    if rm.map_id > 0 {
                        rm.map_id
                    } else {
                        crate::fixtures::DEFAULT_MAP_ID
                    }
                })
                .unwrap_or(crate::fixtures::DEFAULT_MAP_ID);
            let geom = state
                .db
                .as_ref()
                .map(|db| db.load_battle_map_geometry(map_id))
                .unwrap_or_default();
            let self_vis = resolve_player_visual(state.db.as_ref(), *account_id as u64);
            let self_camp = room_opt
                .as_ref()
                .and_then(|rm| {
                    rm.players
                        .iter()
                        .find(|p| p.player_id == *account_id as u64)
                })
                .map(|p| p.camp)
                .unwrap_or(1);
            let (sx, sy) = if self_camp == 1 {
                geom.spawns_camp1[0]
            } else {
                geom.spawns_camp2[0]
            };
            let def = catalog.tank_or_default(self_vis.tank_id);
            let self_snap = crate::protocol::PlayerSnapshot {
                player_id: *account_id as u64,
                tank_id: def.tank_id,
                x: sx,
                y: sy,
                aim_angle: if self_camp == 1 {
                    0.0
                } else {
                    std::f32::consts::PI
                },
                move_dir: 8,
                move_speed: def.speed.round() as i16,
                hp: def.max_hp,
                max_hp: def.max_hp,
                mp: def.max_mp,
                max_mp: def.max_mp,
                shield: def.default_shield,
                camp: self_camp,
                target_id: None,
                cooldowns: SkillCooldownHud {
                    skill_basic_id: def.skill_basic_id,
                    skill_passive_id: def.skill_passive_id,
                    skill_e_id: def.skill_e.skill_id,
                    skill_r_id: def.skill_r.skill_id,
                    skill_space_id: def.skill_space.skill_id,
                    slot_e_ms: 0,
                    slot_r_ms: 0,
                    slot_space_ms: 0,
                },
                last_input_seq: 0,
            };

            let mut others_owned: Vec<(crate::protocol::PlayerSnapshot, String)> = Vec::new();
            if let Some(rm) = room_opt.as_ref() {
                for (i, b) in rm.bots.iter().enumerate() {
                    let bdef = catalog.tank_or_default(b.tank_id);
                    let (bx, by) = if b.camp == 1 {
                        geom.spawns_camp1[(i + 1) % geom.spawns_camp1.len().max(1)]
                    } else {
                        geom.spawns_camp2[i % geom.spawns_camp2.len().max(1)]
                    };
                    others_owned.push((
                        crate::protocol::PlayerSnapshot {
                            player_id: b.bot_id,
                            tank_id: bdef.tank_id,
                            x: bx,
                            y: by,
                            aim_angle: if b.camp == 1 {
                                0.0
                            } else {
                                std::f32::consts::PI
                            },
                            move_dir: 8,
                            move_speed: bdef.speed.round() as i16,
                            hp: bdef.max_hp,
                            max_hp: bdef.max_hp,
                            mp: bdef.max_mp,
                            max_mp: bdef.max_mp,
                            shield: bdef.default_shield,
                            camp: b.camp,
                            target_id: None,
                            cooldowns: SkillCooldownHud::default(),
                            last_input_seq: 0,
                        },
                        b.name.clone(),
                    ));
                }
            }
            if others_owned.is_empty() {
                let (bx, by) = if self_camp == 1 {
                    geom.spawns_camp2[0]
                } else {
                    geom.spawns_camp1[0]
                };
                let bdef = catalog.tank_or_default(DEFAULT_TANK_ID);
                others_owned.push((
                    crate::protocol::PlayerSnapshot {
                        player_id: crate::engine::handle::AUTO_BOT_ID,
                        tank_id: bdef.tank_id,
                        x: bx,
                        y: by,
                        aim_angle: std::f32::consts::PI,
                        move_dir: 8,
                        move_speed: bdef.speed.round() as i16,
                        hp: bdef.max_hp,
                        max_hp: bdef.max_hp,
                        mp: bdef.max_mp,
                        max_mp: bdef.max_mp,
                        shield: bdef.default_shield,
                        camp: if self_camp == 1 { 2 } else { 1 },
                        target_id: None,
                        cooldowns: SkillCooldownHud::default(),
                        last_input_seq: 0,
                    },
                    "Bot Iron Man".to_string(),
                ));
            }
            let others_refs: Vec<(&crate::protocol::PlayerSnapshot, &str)> = others_owned
                .iter()
                .map(|(snap, name)| (snap, name.as_str()))
                .collect();
            out.push(sixcube::encode_s1550_scene_self(&self_snap, player_name));
            out.push(sixcube::encode_s1551_scene_others_named(&others_refs));
            for npc in &geom.npcs {
                out.push(sixcube::encode_s1556_scene_object_add(scene_id, npc));
            }
            let mut stat_actors: Vec<(u32, u8)> = Vec::with_capacity(1 + others_owned.len());
            stat_actors.push((*account_id, self_vis.tank_level.clamp(1, 255) as u8));
            for (snap, _) in &others_owned {
                stat_actors.push((snap.player_id as u32, 1));
            }
            out.push(sixcube::encode_s1561_scene_stats(&stat_actors));
            out.push(sixcube::encode_s1586_scene_entered());
        }
        C_MOVE_FORWARD => {
            let start_x = r.u16().unwrap_or(0) as f32;
            let start_y = r.u16().unwrap_or(0) as f32;
            let direction = r.u8().unwrap_or(8);
            let mut scene_id = r.u32().unwrap_or(*active_scene_id);
            if scene_id == 0 {
                scene_id = *active_scene_id;
            }
            let (mx, my) = direction_to_vec(direction);
            let (dx, dy) = match direction {
                0 => (-24.0, -24.0),
                1 => (0.0, -24.0),
                2 => (24.0, -24.0),
                3 => (24.0, 0.0),
                4 => (24.0, 24.0),
                5 => (0.0, 24.0),
                6 => (-24.0, 24.0),
                7 => (-24.0, 0.0),
                _ => (0.0, 0.0),
            };
            let step_target = if start_x > 0.0 || start_y > 0.0 {
                Some((start_x + dx, start_y + dy))
            } else {
                None
            };
            let handle = state.get_battle(scene_id as u64).or_else(|| {
                state
                    .lobby
                    .room_of_player(*account_id as u64)
                    .and_then(|rid| state.get_battle(rid))
            });
            if let Some(handle) = handle {
                let _ = handle.input_tx.try_send(PlayerInputCommand {
                    player_id: *account_id as u64,
                    seq: 0,
                    move_x: mx,
                    move_y: my,
                    aim_angle: if direction < 8 { my.atan2(mx) } else { 0.0 },
                    fire: false,
                    skill_slot: None,
                    target_id: None,
                    aim_dest: None,
                    preserve_move: false,
                    step_ttl_secs: if step_target.is_none() && direction < 8 {
                        Some(0.16)
                    } else {
                        None
                    },
                    step_target,
                });
            }
        }
        C_USE_SKILL => {
            let mut scene_id = r.u32().unwrap_or(*active_scene_id);
            if scene_id == 0 {
                scene_id = *active_scene_id;
            }
            let target_id = r.u32().unwrap_or(0);
            let slot = r.u8().unwrap_or(0);
            let dest_x = r.i16().unwrap_or(0) as f32;
            let dest_y = r.i16().unwrap_or(0) as f32;
            let handle = state.get_battle(scene_id as u64).or_else(|| {
                state
                    .lobby
                    .room_of_player(*account_id as u64)
                    .and_then(|rid| state.get_battle(rid))
            });
            if let Some(handle) = handle {
                let _ = handle.input_tx.try_send(PlayerInputCommand {
                    player_id: *account_id as u64,
                    seq: 0,
                    move_x: 0.0,
                    move_y: 0.0,
                    aim_angle: 0.0,
                    fire: slot == 0,
                    skill_slot: if slot > 0 { Some(slot) } else { None },
                    target_id: if target_id > 0 {
                        Some(target_id as u64)
                    } else {
                        None
                    },
                    aim_dest: Some((dest_x, dest_y)),
                    preserve_move: true,
                    step_ttl_secs: None,
                    step_target: None,
                });
            }
        }
        sixcube::C_AUTO_BULLET => {
            let mut scene_id = r.u32().unwrap_or(*active_scene_id);
            if scene_id == 0 {
                scene_id = *active_scene_id;
            }
            let _start_x = r.i16().unwrap_or(0);
            let _start_y = r.i16().unwrap_or(0);
            let dest_x = r.i16().unwrap_or(0) as f32;
            let dest_y = r.i16().unwrap_or(0) as f32;
            let handle = state.get_battle(scene_id as u64).or_else(|| {
                state
                    .lobby
                    .room_of_player(*account_id as u64)
                    .and_then(|rid| state.get_battle(rid))
            });
            if let Some(handle) = handle {
                let _ = handle.input_tx.try_send(PlayerInputCommand {
                    player_id: *account_id as u64,
                    seq: 0,
                    fire: true,
                    aim_dest: Some((dest_x, dest_y)),
                    preserve_move: true,
                    ..Default::default()
                });
            }
        }
        C_EXIT_BATTLE_END => {
            let prev_scene_id = *active_scene_id;
            if let Some(tx) = engine_tx_for(state, *account_id, prev_scene_id) {
                let _ = tx.try_send(crate::engine::service::EngineCmd::Leave {
                    profile: *account_id as u64,
                });
            }
            *battle_rx = None;
            *scene_entered = false;
            *active_scene_id = 0;
            let pid = *account_id as u64;
            clear_selected_battle_tank(pid);
            let now_ms = sixcube::now_unix_ms() as i64;
            let pending_ranked_bid = take_pending_ranked_battle_room(pid);
            let old_room_opt = state
                .lobby
                .room_of_player(pid)
                .and_then(|rid| {
                    state
                        .lobby
                        .list_rooms()
                        .into_iter()
                        .find(|rm| rm.room_id == rid)
                });
            // If player is already seated in a waiting Ranked Team room with no pending battle return
            // (e.g. duplicate C613 after return), keep them in their team room instead of evicting them.
            let already_in_waiting_ranked_team = pending_ranked_bid.is_none()
                && old_room_opt.as_ref().map_or(false, |rm| {
                    rm.mode == 9
                        && rm.status == crate::protocol::RoomStatus::Waiting
                        && rm.bots.is_empty()
                });
            if already_in_waiting_ranked_team {
                if let Some(ref rm) = old_room_opt {
                    if prev_scene_id != 0 {
                        out.push(sixcube::encode_s1707_scene_exit(prev_scene_id, *account_id));
                    }
                    let (vis, online) = build_room_context(state, Some(rm), pid, player_name);
                    let s1700 = sixcube::encode_s1700_room_entered_with_visuals(rm, &vis);
                    out.push(encode_s60007_for_peer(
                        "changed",
                        "",
                        Some(rm),
                        &vis,
                        &online,
                        pid,
                        now_ms,
                    ));
                    out.push(s1700);
                }
            } else {
                let battle_room_id = pending_ranked_bid
                    .or_else(|| old_room_opt.as_ref().map(|rm| rm.room_id))
                    .unwrap_or(prev_scene_id as u64);
                let effective_scene_id = if prev_scene_id != 0 {
                    prev_scene_id
                } else {
                    battle_room_id as u32
                };
                let cur_is_ranked = pending_ranked_bid.is_some()
                    || is_ranked_battle_room(battle_room_id)
                    || old_room_opt
                        .as_ref()
                        .map(|rm| rm.mode == 9 || rm.name.starts_with("Đấu Xếp Hạng"))
                        .unwrap_or(false);
                if cur_is_ranked {
                    // Preserve Ranked Team room ONLY for players who queued via Tạo Đội (party_id = Some).
                    // Pre-seats all still-connected teammates into one shared 5-player room while
                    // keeping original party host intact; solo players (Gia Nhập Nhanh) return to Ranked lobby.
                    let restored_room = restore_ranked_post_match_room(
                        state,
                        battle_room_id,
                        pid,
                        player_name,
                    );
                    if effective_scene_id != 0 {
                        out.push(sixcube::encode_s1707_scene_exit(
                            effective_scene_id,
                            *account_id,
                        ));
                    }
                    if let Some(ref rm) = restored_room {
                        let (vis, online) = build_room_context(state, Some(rm), pid, player_name);
                        let s1700 = sixcube::encode_s1700_room_entered_with_visuals(rm, &vis);
                        // Send S60007 BEFORE S1700 so `state.multiplayer.room` already has
                        // `ranked_team: true` & matching `room_id` when S1700 enters the room screen.
                        out.push(encode_s60007_for_peer(
                            "changed",
                            "",
                            Some(rm),
                            &vis,
                            &online,
                            pid,
                            now_ms,
                        ));
                        out.push(s1700.clone());
                        for p in &rm.players {
                            if p.player_id != pid && !is_player_in_postmatch(p.player_id) {
                                let peer_s6 = encode_s60007_for_peer(
                                    "changed",
                                    "",
                                    Some(rm),
                                    &vis,
                                    &online,
                                    p.player_id,
                                    now_ms,
                                );
                                state.send_to_peer(
                                    p.player_id,
                                    crate::gateway::PeerEvent::SendFrame(peer_s6),
                                );
                                state.send_to_peer(
                                    p.player_id,
                                    crate::gateway::PeerEvent::SendFrame(s1700.clone()),
                                );
                            }
                        }
                        broadcast_hall_rooms(state, pid);
                    } else {
                        let (vis, online) = build_room_context(state, None, pid, player_name);
                        out.push(sixcube::encode_s1701_room_op(1, *account_id, 0));
                        out.push(encode_s60007_for_peer(
                            "changed", "", None, &vis, &online, pid, now_ms,
                        ));
                        out.push(encode_public_hall_s1724(state, 1, 0));
                        out.push(sixcube::encode_s1017_back_to_main());
                    }
                } else {
                    if let Some(rid) = state.lobby.room_of_player(pid) {
                        if state.lobby.return_to_room(pid).is_none() {
                            state.lobby.finish_battle(rid);
                        }
                    }
                    match state.lobby.return_to_room(pid) {
                        Some(room) => {
                            let (vis, online) =
                                build_room_context(state, Some(&room), pid, player_name);
                            let s1700 = sixcube::encode_s1700_room_entered_with_visuals(&room, &vis);
                            out.push(encode_s60007_for_peer(
                                "changed",
                                "",
                                Some(&room),
                                &vis,
                                &online,
                                pid,
                                now_ms,
                            ));
                            out.push(s1700.clone());
                            for p in &room.players {
                                if p.player_id != pid {
                                    let peer_s6 = encode_s60007_for_peer(
                                        "changed",
                                        "",
                                        Some(&room),
                                        &vis,
                                        &online,
                                        p.player_id,
                                        now_ms,
                                    );
                                    state.send_to_peer(
                                        p.player_id,
                                        crate::gateway::PeerEvent::SendFrame(peer_s6),
                                    );
                                    state.send_to_peer(
                                        p.player_id,
                                        crate::gateway::PeerEvent::SendFrame(s1700.clone()),
                                    );
                                }
                            }
                            broadcast_hall_rooms(state, pid);
                        }
                        None => out.push(sixcube::encode_s1017_back_to_main()),
                    }
                }
            }
        }
        sixcube::C_WORLD_BOSS_META => {
            if wb_conn.ready && crate::world_boss_store::validate_meta_request(&frame.payload) {
                wb_conn.metadata = true;
                out.extend(sync_world_boss_conn(
                    state,
                    *account_id as u64,
                    wb_conn,
                    true,
                    false,
                ));
            }
        }
        sixcube::C_WORLD_BOSS_OPEN | sixcube::C_WORLD_BOSS_CLOSE => {
            if wb_conn.ready && frame.payload.is_empty() {
                wb_conn.ui_open = frame.msg_id == sixcube::C_WORLD_BOSS_OPEN;
                if wb_conn.ui_open {
                    out.extend(sync_world_boss_conn(
                        state,
                        *account_id as u64,
                        wb_conn,
                        true,
                        false,
                    ));
                }
            }
        }
        sixcube::C_ENTER_WORLD_BOSS => {
            if wb_conn.ready && frame.payload.is_empty() {
                let pid = *account_id as u64;
                let Some(db) = state.db.as_ref() else {
                    return out;
                };
                let Ok(row) = crate::world_boss_store::poll(db, None) else {
                    return out;
                };
                if row.closed_ms.is_some() {
                    let mut tw = sixcube::BinWriter::new();
                    tw.u32(350)
                        .i32(3997)
                        .u16(1)
                        .string("Boss đang nghỉ. Đợt tiếp theo mở sau tối đa 60 giây.");
                    out.push(sixcube::encode_sixcube_frame(1501, &tw.finish()).unwrap_or_default());
                    return out;
                }
                // Retire any previous room/battle for this player before starting World Boss.
                if let Some((old_rid, remaining)) = state.lobby.leave_room(pid) {
                    if remaining == 0 {
                        if let Some(h) = state.remove_battle(old_rid) {
                            h.stop();
                        }
                    }
                }
                if let Ok(room) = state.lobby.create_room(
                    pid,
                    player_name.clone(),
                    "Boss Thế Giới — Kẻ Hủy Diệt".to_string(),
                    Some(1),
                ) {
                    let _ = state.lobby.set_room_map_config(
                        pid,
                        crate::world_boss_store::MAP as u32,
                        Some(1),
                        Some("Boss Thế Giới — Kẻ Hủy Diệt".to_string()),
                    );
                    let _ = state.lobby.set_ready(pid, true);
                    clear_selected_battle_tank(pid);
                    let _ = state.lobby.start_battle(pid);
                    let room = state
                        .lobby
                        .list_rooms()
                        .into_iter()
                        .find(|rm| rm.room_id == room.room_id)
                        .unwrap_or(room);
                    let (vis, _) = build_room_context(state, Some(&room), pid, player_name);
                    let state_weak = Arc::downgrade(state);
                    let on_finish: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |rid| {
                        if let Some(st) = state_weak.upgrade() {
                            st.lobby.finish_battle(rid);
                            let _ = st.remove_battle(rid);
                        }
                    });
                    if let Some(handle) = start_engine_match(
                        state,
                        &room,
                        &vis,
                        crate::world_boss_store::MAP as u32,
                        on_finish,
                    ) {
                        *battle_rx = Some(handle.subscribe());
                        *active_scene_id = room.room_id as u32;
                        *scene_entered = false;
                        state.insert_battle(room.room_id, handle);
                        out.push(sixcube::encode_s1705_battle_start_with_visuals(
                            room.room_id as u32,
                            &room,
                            &vis,
                        ));
                    } else {
                        let _ = state.lobby.leave_room(pid);
                        out.push(sixcube::encode_s902_error(
                            "Không thể khởi tạo đấu trường Boss Thế Giới.",
                        ));
                    }
                }
            }
        }
        C_EXIT_BATTLE => {
            let scene_id = r.u32().unwrap_or(*active_scene_id);
            if let Some(tx) = engine_tx_for(state, *account_id, scene_id) {
                let _ = tx.try_send(crate::engine::service::EngineCmd::Leave {
                    profile: *account_id as u64,
                });
            }
            *battle_rx = None;
            *scene_entered = false;
            *active_scene_id = 0;
            clear_selected_battle_tank(*account_id as u64);
            clear_player_ranked_postmatch(*account_id as u64);
            let affected_queue = crate::ranked_queue::global()
                .lock()
                .map(|mut mm| mm.cancel_party(*account_id as u64))
                .unwrap_or_default();
            if let Some((room_id, remaining)) = state.lobby.leave_room(*account_id as u64) {
                if remaining == 0 {
                    state.clear_prebattle(room_id);
                    if let Some(h) = state.remove_battle(room_id) {
                        h.stop();
                    }
                } else if let Some(rem_room) = state
                    .lobby
                    .list_rooms()
                    .into_iter()
                    .find(|rm| rm.room_id == room_id)
                {
                    let (rvis, ronline) =
                        build_room_context(state, Some(&rem_room), *account_id as u64, player_name);
                    let rs1700 = sixcube::encode_s1700_room_entered_with_visuals(&rem_room, &rvis);
                    let rs60007 = sixcube::encode_s60007_rooms_reply_with_visuals(
                        "changed",
                        "",
                        Some(&rem_room),
                        &rvis,
                        &ronline,
                    );
                    broadcast_room_frames_active(
                        state,
                        &rem_room,
                        *account_id as u64,
                        &[rs60007, rs1700],
                    );
                }
                broadcast_hall_rooms(state, *account_id as u64);
            }
            if !affected_queue.is_empty() {
                push_rank_queue_snapshots(
                    state,
                    &affected_queue,
                    *account_id as u64,
                    sixcube::now_unix_ms() as i64,
                );
            }
            let (vis, online) = build_room_context(state, None, *account_id as u64, player_name);
            out.push(sixcube::encode_s1707_scene_exit(scene_id, *account_id));
            out.push(sixcube::encode_s60007_rooms_reply_with_visuals(
                "changed", "", None, &vis, &online,
            ));
            out.push(sixcube::encode_s1017_back_to_main());
        }
        C_ROOMS_REQUEST => {
            if let Ok(json_str) = r.string() {
                if let Ok(req) = serde_json::from_str::<serde_json::Value>(&json_str) {
                    let action = req
                        .get("action")
                        .and_then(|v| v.as_str())
                        .unwrap_or("status");
                    let request_id = req.get("request_id").and_then(|v| v.as_str()).unwrap_or("");

                    let current_room = || {
                        state
                            .lobby
                            .room_of_player(*account_id as u64)
                            .and_then(|rid| {
                                state
                                    .lobby
                                    .list_rooms()
                                    .into_iter()
                                    .find(|rm| rm.room_id == rid)
                            })
                    };

                    match action {
                        "join" => {
                            let pid = *account_id as u64;
                            let target_id = req
                                .get("code")
                                .and_then(|v| v.as_str())
                                .and_then(|s| s.parse::<u64>().ok())
                                .unwrap_or(0);
                            if let Some(old_rid) = state.lobby.room_of_player(pid) {
                                if old_rid != target_id
                                    && state.get_battle(old_rid).is_none()
                                    && !state.is_in_prebattle(old_rid)
                                {
                                    evict_player_from_waiting_room(state, pid, player_name);
                                }
                            }
                            let target_meta = state
                                .lobby
                                .list_rooms()
                                .into_iter()
                                .find(|rm| rm.room_id == target_id);
                            let pre_err: Option<(&str, &str)> = match target_meta {
                                None => Some(("room_not_found", "Phòng không còn tồn tại.")),
                                Some(ref rm) if state.is_in_prebattle(rm.room_id) => Some((
                                    "room_in_prebattle",
                                    "Phòng đang chọn tank, không thể gia nhập.",
                                )),
                                Some(ref rm)
                                    if rm.status != crate::protocol::RoomStatus::Waiting =>
                                {
                                    Some((
                                        "room_in_battle",
                                        "Phòng đang trong trận, không thể gia nhập.",
                                    ))
                                }
                                Some(ref rm) if rm.players.len() >= rm.max_players => {
                                    Some(("room_full", "Phòng đã đủ người."))
                                }
                                Some(_) => None,
                            };
                            if let Some((code, msg)) = pre_err {
                                let cur = current_room();
                                let (vis, online) =
                                    build_room_context(state, cur.as_ref(), pid, player_name);
                                out.push(sixcube::encode_s60007_rooms_error(
                                    action,
                                    request_id,
                                    code,
                                    msg,
                                    cur.as_ref(),
                                    &vis,
                                    &online,
                                ));
                                out.push(encode_public_hall_s1724(state, 1, 0));
                            } else if let Ok(mut room) =
                                state.lobby.join_room(target_id, pid, player_name.clone())
                            {
                                let is_qm = quick_match_deadlines()
                                    .lock()
                                    .map(|m| m.contains_key(&room.room_id))
                                    .unwrap_or(false);
                                if is_qm {
                                    let c1 = room.players.iter().filter(|p| p.camp == 1).count();
                                    let c2 = room.players.iter().filter(|p| p.camp == 2).count();
                                    if c1 > c2 + 1 {
                                        room =
                                            state.lobby.switch_camp(pid, Some(2)).unwrap_or(room);
                                    }
                                }
                                let (vis, online) =
                                    build_room_context(state, Some(&room), pid, player_name);
                                let s1700 =
                                    sixcube::encode_s1700_room_entered_with_visuals(&room, &vis);
                                let peer_s6 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                    "changed",
                                    "",
                                    Some(&room),
                                    &vis,
                                    &online,
                                );
                                broadcast_room_frames_active(state, &room, pid, &[peer_s6, s1700.clone()]);
                                out.push(sixcube::encode_s60007_rooms_reply_with_visuals(
                                    action,
                                    request_id,
                                    Some(&room),
                                    &vis,
                                    &online,
                                ));
                                out.push(s1700);
                                if is_qm {
                                    launch_quick_match_to_pick_tank(state, room.room_id);
                                } else {
                                    broadcast_hall_rooms(state, pid);
                                }
                            } else {
                                let cur = current_room();
                                let (vis, online) =
                                    build_room_context(state, cur.as_ref(), pid, player_name);
                                out.push(sixcube::encode_s60007_rooms_error(
                                    action,
                                    request_id,
                                    "join_failed",
                                    "Không thể gia nhập phòng này.",
                                    cur.as_ref(),
                                    &vis,
                                    &online,
                                ));
                                out.push(encode_public_hall_s1724(state, 1, 0));
                            }
                        }
                        "rank_queue" => {
                            let pid = *account_id as u64;
                            let cur = current_room();
                            let now_ms = sixcube::now_unix_ms() as i64;
                            let immediate = req
                                .get("immediate")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            let auto_accept = req
                                .get("auto_accept")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            let is_party_room = cur.as_ref().map_or(false, |rm| {
                                rm.mode == 9
                                    && rm.status == crate::protocol::RoomStatus::Waiting
                                    && rm.bots.is_empty()
                            });
                            let mut notify_peers: Vec<u64> = Vec::new();
                            let (queue_val, err_tip) = if is_party_room {
                                let rm = cur.as_ref().unwrap();
                                if rm.host_id != pid {
                                    let msg = "Chỉ chủ đội mới có thể bấm tìm trận.".to_string();
                                    let mut snap = {
                                        let mut mm = crate::ranked_queue::global().lock().unwrap();
                                        mm.queue_snapshot_json(pid, now_ms)
                                    };
                                    if let Some(obj) = snap.as_object_mut() {
                                        obj.insert(
                                            "error_code".into(),
                                            serde_json::json!("not_host"),
                                        );
                                        obj.insert("error".into(), serde_json::json!(&msg));
                                    }
                                    (snap, Some(msg))
                                } else if rm
                                    .players
                                    .iter()
                                    .any(|p| p.player_id != pid && is_player_in_postmatch(p.player_id))
                                {
                                    let msg = "Chờ đồng đội rời màn kết quả trước khi tìm trận.".to_string();
                                    let mut snap = {
                                        let mut mm = crate::ranked_queue::global().lock().unwrap();
                                        mm.queue_snapshot_json(pid, now_ms)
                                    };
                                    if let Some(obj) = snap.as_object_mut() {
                                        obj.insert(
                                            "error_code".into(),
                                            serde_json::json!("teammate_in_postmatch"),
                                        );
                                        obj.insert("error".into(), serde_json::json!(&msg));
                                    }
                                    (snap, Some(msg))
                                } else {
                                    let members: Vec<crate::ranked_queue::QueueEntry> = rm
                                        .players
                                        .iter()
                                        .map(|p| {
                                            let pvis = resolve_player_visual(
                                                state.db.as_ref(),
                                                p.player_id,
                                            );
                                            let prating =
                                                load_player_rating(state.db.as_ref(), p.player_id);
                                            crate::ranked_queue::QueueEntry {
                                                account_id: p.player_id,
                                                name: p.player_name.clone(),
                                                avatar_id: pvis.avatar_id as u32,
                                                rating: prating,
                                                joined_at_ms: now_ms,
                                                immediate,
                                                auto_accept,
                                                party_id: Some(rm.room_id),
                                                party_host_id: Some(rm.host_id),
                                                party_name: Some(rm.name.clone()),
                                            }
                                        })
                                        .collect();
                                    let party_pids: Vec<u64> =
                                        members.iter().map(|m| m.account_id).collect();
                                    let mut mm = crate::ranked_queue::global().lock().unwrap();
                                    match mm.enqueue_party(members, rm.room_id, now_ms) {
                                        Ok(()) => {
                                            notify_peers = party_pids;
                                            let res_peers = mm.reservation_peers_for(pid, None);
                                            notify_peers.extend(res_peers);
                                            (mm.queue_snapshot_json(pid, now_ms), None)
                                        }
                                        Err(e) => {
                                            let mut snap = mm.queue_snapshot_json(pid, now_ms);
                                            if let Some(obj) = snap.as_object_mut() {
                                                obj.insert(
                                                    "error_code".into(),
                                                    serde_json::json!(e.code),
                                                );
                                                obj.insert(
                                                    "error".into(),
                                                    serde_json::json!(e.message),
                                                );
                                            }
                                            (snap, Some(e.message))
                                        }
                                    }
                                }
                            } else {
                                let my_vis = resolve_player_visual(state.db.as_ref(), pid);
                                let rating = load_player_rating(state.db.as_ref(), pid);
                                let mut mm = crate::ranked_queue::global().lock().unwrap();
                                match mm.enqueue(
                                    pid,
                                    player_name.clone(),
                                    my_vis.avatar_id as u32,
                                    rating,
                                    now_ms,
                                    immediate,
                                    auto_accept,
                                ) {
                                    Ok(()) => {
                                        notify_peers = mm.reservation_peers_for(pid, None);
                                        (mm.queue_snapshot_json(pid, now_ms), None)
                                    }
                                    Err(e) => {
                                        let mut snap = mm.queue_snapshot_json(pid, now_ms);
                                        if let Some(obj) = snap.as_object_mut() {
                                            obj.insert(
                                                "error_code".into(),
                                                serde_json::json!(e.code),
                                            );
                                            obj.insert(
                                                "error".into(),
                                                serde_json::json!(e.message),
                                            );
                                        }
                                        (snap, Some(e.message))
                                    }
                                }
                            };
                            let (vis, online) =
                                build_room_context(state, cur.as_ref(), pid, player_name);
                            out.push(sixcube::encode_s60007_rooms_reply_with_queue(
                                action,
                                request_id,
                                cur.as_ref(),
                                &vis,
                                &online,
                                queue_val,
                            ));
                            if !notify_peers.is_empty() {
                                push_rank_queue_snapshots(state, &notify_peers, pid, now_ms);
                            }
                            let banned = crate::ranked_queue::global()
                                .lock()
                                .unwrap()
                                .decline_ban_notice(pid, now_ms);
                            if let Some(notice) = banned {
                                out.push(notice.frame());
                            }
                            if let Some(msg) = err_tip {
                                let tip = crate::account_ops::tip_packet(60007, &msg);
                                if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                    out.push(pkt);
                                }
                            }
                        }
                        "rank_accept" => {
                            let now_ms = sixcube::now_unix_ms() as i64;
                            let res_id_opt = req.get("reservation_id").and_then(|v| v.as_str());
                            let (ready_res, queue_val, res_peers) = {
                                let mut mm = crate::ranked_queue::global().lock().unwrap();
                                let peers =
                                    mm.reservation_peers_for(*account_id as u64, res_id_opt);
                                let accepted_res =
                                    mm.accept(*account_id as u64, res_id_opt, now_ms);
                                let claimed = accepted_res
                                    .as_ref()
                                    .and_then(|r| mm.claim_reservation(&r.reservation_id));
                                let snap = mm.queue_snapshot_json(*account_id as u64, now_ms);
                                (claimed, snap, peers)
                            };
                            if let Some(res) = ready_res {
                                // Always assemble a fresh clean 10-slot Ranked room containing ALL matched humans
                                // from `res.camps` (never reuse a stale room that may still hold bots/state).
                                for &pid in res.camps.keys() {
                                    let _ = state.lobby.leave_room(pid);
                                }
                                let room = state
                                    .lobby
                                    .create_room(
                                        *account_id as u64,
                                        player_name.clone(),
                                        format!("Ranked-{}", *account_id),
                                        Some(10),
                                    )
                                    .ok();
                                // Join all other matched human players from `res.camps` into this room & assign exact camps!
                                let room = if let Some(rm) = room {
                                    for (&pid, &target_camp) in &res.camps {
                                        if pid != *account_id as u64 {
                                            let pname = state
                                                .db
                                                .as_ref()
                                                .and_then(|d| {
                                                    d.load_profile(pid).ok().flatten()
                                                })
                                                .map(|p| p.name)
                                                .filter(|n| !n.trim().is_empty())
                                                .or_else(|| {
                                                    res.players
                                                        .get(&pid)
                                                        .map(|e| e.name.clone())
                                                        .filter(|n| !n.trim().is_empty())
                                                })
                                                .unwrap_or_else(|| format!("Player-{pid}"));
                                            let _ = state.lobby.join_room(rm.room_id, pid, pname);
                                        }
                                        let _ = state.lobby.switch_camp(pid, Some(target_camp));
                                        let _ = state.lobby.set_ready(pid, true);
                                    }
                                    const RANKED_MAPS: &[u32] = &[
                                        4, 7, 9, 10, 12, 14, 17, 18, 19, 20, 21, 30, 35, 36, 37,
                                        40, 50, 70, 169, 170,
                                    ];
                                    let ranked_map = RANKED_MAPS[(now_ms as usize / 1000
                                        + rm.room_id as usize)
                                        % RANKED_MAPS.len()];
                                    let _ = state.lobby.set_room_map_config(
                                        *account_id as u64,
                                        ranked_map,
                                        Some(9u8),
                                        Some(format!("Đấu Xếp Hạng · Map {}", ranked_map)),
                                    );
                                    let c1_humans = res.camps.values().filter(|&&c| c == 1).count();
                                    let c2_humans = res.camps.values().filter(|&&c| c == 2).count();
                                    let need1 = 5usize.saturating_sub(c1_humans);
                                    let need2 = 5usize.saturating_sub(c2_humans);
                                    for _ in 0..need1 {
                                        let _ = state.lobby.add_bot(*account_id as u64, 1, 5);
                                    }
                                    for _ in 0..need2 {
                                        let _ = state.lobby.add_bot(*account_id as u64, 2, 5);
                                    }
                                    current_room()
                                } else {
                                    None
                                };
                                if let Some(ref rm) = room {
                                    record_ranked_post_match_groups(rm.room_id, &res.players);
                                    crate::rank_draft::insert(new_rank_draft(state, rm, now_ms));
                                }
                                let (vis, online) = build_room_context(
                                    state,
                                    room.as_ref(),
                                    *account_id as u64,
                                    player_name,
                                );
                                let reply = sixcube::encode_s60007_rooms_reply_with_visuals(
                                    action,
                                    request_id,
                                    room.as_ref(),
                                    &vis,
                                    &online,
                                );
                                out.push(match room.as_ref() {
                                    Some(rm) => with_rank_draft(reply, rm, *account_id as u64),
                                    None => reply,
                                });
                                // Enter the Ranked draft (S1721 prebattle) for ALL human players in the room!
                                if let Some(rm) = room {
                                    let draft_secs = crate::rank_draft::TIMING.longest_secs();
                                    begin_prebattle_session(state, rm.room_id, 9, draft_secs);
                                    spawn_rank_draft(state, rm.room_id);
                                    let sid = rm.room_id as u32;
                                    *active_scene_id = sid;
                                    let s1721 = |pid: u64| {
                                        let (seen, vis) = hide_opponents(&rm, &vis, pid);
                                        sixcube::encode_s1721_prebattle_with_visuals(
                                            sid, &seen, &vis, 9, draft_secs,
                                        )
                                    };
                                    let peer_s60007 =
                                        sixcube::encode_s60007_rooms_reply_with_visuals(
                                            "changed",
                                            "",
                                            Some(&rm),
                                            &vis,
                                            &online,
                                        );
                                    for p in &rm.players {
                                        if p.player_id != *account_id as u64 {
                                            state.send_to_peer(
                                                p.player_id,
                                                crate::gateway::PeerEvent::SetActiveScene(sid),
                                            );
                                            state.send_to_peer(
                                                p.player_id,
                                                crate::gateway::PeerEvent::SendFrame(
                                                    with_rank_draft(
                                                        peer_s60007.clone(),
                                                        &rm,
                                                        p.player_id,
                                                    ),
                                                ),
                                            );
                                            state.send_to_peer(
                                                p.player_id,
                                                crate::gateway::PeerEvent::SendFrame(s1721(p.player_id)),
                                            );
                                        }
                                    }
                                    out.push(s1721(*account_id as u64));
                                }
                            } else {
                                // Still waiting for other humans to accept, or solo fallback if no reservation exists
                                let cur = current_room();
                                let (vis, online) = build_room_context(
                                    state,
                                    cur.as_ref(),
                                    *account_id as u64,
                                    player_name,
                                );
                                out.push(sixcube::encode_s60007_rooms_reply_with_queue(
                                    action,
                                    request_id,
                                    cur.as_ref(),
                                    &vis,
                                    &online,
                                    queue_val,
                                ));
                                if !res_peers.is_empty() {
                                    push_rank_queue_snapshots(
                                        state,
                                        &res_peers,
                                        *account_id as u64,
                                        now_ms,
                                    );
                                }
                            }
                        }
                        "rank_cancel" => {
                            let now_ms = sixcube::now_unix_ms() as i64;
                            let (queue_val, affected) = {
                                let mut mm = crate::ranked_queue::global().lock().unwrap();
                                let removed = mm.cancel_party(*account_id as u64);
                                (mm.queue_snapshot_json(*account_id as u64, now_ms), removed)
                            };
                            let cur = current_room();
                            let (vis, online) = build_room_context(
                                state,
                                cur.as_ref(),
                                *account_id as u64,
                                player_name,
                            );
                            out.push(sixcube::encode_s60007_rooms_reply_with_queue(
                                action,
                                request_id,
                                cur.as_ref(),
                                &vis,
                                &online,
                                queue_val,
                            ));
                            if !affected.is_empty() {
                                push_rank_queue_snapshots(
                                    state,
                                    &affected,
                                    *account_id as u64,
                                    now_ms,
                                );
                            }
                        }
                        "rank_decline" => {
                            let now_ms = sixcube::now_unix_ms() as i64;
                            let res_id_opt = req.get("reservation_id").and_then(|v| v.as_str());
                            let (queue_val, res_peers) = {
                                let mut mm = crate::ranked_queue::global().lock().unwrap();
                                let peers =
                                    mm.reservation_peers_for(*account_id as u64, res_id_opt);
                                mm.decline(*account_id as u64, res_id_opt, now_ms);
                                (mm.queue_snapshot_json(*account_id as u64, now_ms), peers)
                            };
                            let cur = current_room();
                            let (vis, online) = build_room_context(
                                state,
                                cur.as_ref(),
                                *account_id as u64,
                                player_name,
                            );
                            out.push(sixcube::encode_s60007_rooms_reply_with_queue(
                                action,
                                request_id,
                                cur.as_ref(),
                                &vis,
                                &online,
                                queue_val,
                            ));
                            if !res_peers.is_empty() {
                                push_rank_queue_snapshots(
                                    state,
                                    &res_peers,
                                    *account_id as u64,
                                    now_ms,
                                );
                            }
                        }
                        "rank_draft" => {
                            let pid = *account_id as u64;
                            let cur = current_room();
                            let (vis, online) =
                                build_room_context(state, cur.as_ref(), pid, player_name);
                            let res = match cur {
                                Some(ref rm) => rank_draft_action(state, rm.room_id, pid, &req),
                                None => Err(crate::rank_draft::DraftError(
                                    "draft_not_member",
                                    "Bạn không ở trong phòng xếp hạng.".into(),
                                )),
                            };
                            // The draft task sends the new state to the rest of the room.
                            let frame = match res {
                                Ok(own) => {
                                    out.extend(own);
                                    sixcube::encode_s60007_rooms_reply_with_visuals(
                                        action, request_id, cur.as_ref(), &vis, &online,
                                    )
                                }
                                Err(e) => sixcube::encode_s60007_rooms_error(
                                    action, request_id, e.0, &e.1, cur.as_ref(), &vis, &online,
                                ),
                            };
                            out.push(match cur {
                                Some(ref rm) => with_rank_draft(frame, rm, pid),
                                None => frame,
                            });
                        }
                        "rank_team_create" => {
                            let pid = *account_id as u64;
                            // If already in a non-ranked room or finished ranked match, leave it first
                            if let Some(existing) = current_room() {
                                if existing.mode != 9
                                    || existing.status != crate::protocol::RoomStatus::Waiting
                                {
                                    let _ = state.lobby.leave_room(pid);
                                }
                            }
                            let room = match current_room() {
                                Some(existing) => Some(existing),
                                None => state
                                    .lobby
                                    .create_room(
                                        pid,
                                        player_name.clone(),
                                        format!("Đội Xếp Hạng · {}", player_name),
                                        Some(5),
                                    )
                                    .ok()
                                    .map(|created| {
                                        state
                                            .lobby
                                            .set_room_map_config(pid, 37, Some(9u8), None)
                                            .unwrap_or(created)
                                    }),
                            };
                            let (vis, online) =
                                build_room_context(state, room.as_ref(), pid, player_name);
                            let now_ms = sixcube::now_unix_ms() as i64;
                            out.push(encode_s60007_for_peer(
                                action,
                                request_id,
                                room.as_ref(),
                                &vis,
                                &online,
                                pid,
                                now_ms,
                            ));
                            if let Some(rm) = room {
                                let s1700 =
                                    sixcube::encode_s1700_room_entered_with_visuals(&rm, &vis);
                                for p in &rm.players {
                                    if p.player_id != pid && !is_player_in_postmatch(p.player_id) {
                                        let peer_s6 = encode_s60007_for_peer(
                                            "changed",
                                            "",
                                            Some(&rm),
                                            &vis,
                                            &online,
                                            p.player_id,
                                            now_ms,
                                        );
                                        state.send_to_peer(
                                            p.player_id,
                                            crate::gateway::PeerEvent::SendFrame(peer_s6),
                                        );
                                        state.send_to_peer(
                                            p.player_id,
                                            crate::gateway::PeerEvent::SendFrame(s1700.clone()),
                                        );
                                    }
                                }
                                out.push(s1700);
                                broadcast_hall_rooms(state, pid);
                            }
                        }
                        "add_bot" => {
                            let camp = req.get("camp").and_then(|v| v.as_u64()).unwrap_or(2) as u8;
                            let level =
                                req.get("level").and_then(|v| v.as_u64()).unwrap_or(5) as u8;
                            let existing_room = current_room();
                            if let Some(ref cur) = existing_room {
                                if is_sotai_room(cur) && cur.bots.len() >= MAX_SOTAI_BOTS {
                                    let (vis, online) = build_room_context(
                                        state,
                                        Some(cur),
                                        *account_id as u64,
                                        player_name,
                                    );
                                    out.push(sixcube::encode_s60007_rooms_error(
                                        action,
                                        request_id,
                                        "sotai_bot_limit",
                                        "Phòng So Tài chỉ được thêm tối đa 1 Bot.",
                                        Some(cur),
                                        &vis,
                                        &online,
                                    ));
                                    return out;
                                }
                            }
                            let room = state
                                .lobby
                                .add_bot(*account_id as u64, camp, level)
                                .ok()
                                .or(existing_room);
                            let (vis, online) = build_room_context(
                                state,
                                room.as_ref(),
                                *account_id as u64,
                                player_name,
                            );
                            let s60007 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                action,
                                request_id,
                                room.as_ref(),
                                &vis,
                                &online,
                            );
                            out.push(s60007);
                            if let Some(rm) = room {
                                let s1700 =
                                    sixcube::encode_s1700_room_entered_with_visuals(&rm, &vis);
                                let peer_s6 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                    "changed",
                                    "",
                                    Some(&rm),
                                    &vis,
                                    &online,
                                );
                                state.broadcast_room_frames(
                                    &rm,
                                    *account_id as u64,
                                    &[s1700.clone(), peer_s6],
                                );
                                out.push(s1700);
                                broadcast_hall_rooms(state, *account_id as u64);
                            }
                        }
                        "remove_bot" => {
                            let expected = req
                                .get("expected_account_id")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            let room = state
                                .lobby
                                .remove_bot(*account_id as u64, expected)
                                .ok()
                                .or_else(current_room);
                            let (vis, online) = build_room_context(
                                state,
                                room.as_ref(),
                                *account_id as u64,
                                player_name,
                            );
                            out.push(sixcube::encode_s60007_rooms_reply_with_visuals(
                                action,
                                request_id,
                                room.as_ref(),
                                &vis,
                                &online,
                            ));
                            if let Some(rm) = room {
                                let s1700 =
                                    sixcube::encode_s1700_room_entered_with_visuals(&rm, &vis);
                                let peer_s6 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                    "changed",
                                    "",
                                    Some(&rm),
                                    &vis,
                                    &online,
                                );
                                state.broadcast_room_frames(
                                    &rm,
                                    *account_id as u64,
                                    &[s1700.clone(), peer_s6],
                                );
                                out.push(s1700);
                                broadcast_hall_rooms(state, *account_id as u64);
                            }
                        }
                        "team" => {
                            let target_camp =
                                req.get("camp").and_then(|v| v.as_u64()).map(|c| c as u8);
                            let room = state
                                .lobby
                                .switch_camp(*account_id as u64, target_camp)
                                .ok()
                                .or_else(current_room);
                            let (vis, online) = build_room_context(
                                state,
                                room.as_ref(),
                                *account_id as u64,
                                player_name,
                            );
                            out.push(sixcube::encode_s60007_rooms_reply_with_visuals(
                                action,
                                request_id,
                                room.as_ref(),
                                &vis,
                                &online,
                            ));
                            if let Some(rm) = room {
                                let s1700 =
                                    sixcube::encode_s1700_room_entered_with_visuals(&rm, &vis);
                                let peer_s6 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                    "changed",
                                    "",
                                    Some(&rm),
                                    &vis,
                                    &online,
                                );
                                state.broadcast_room_frames(
                                    &rm,
                                    *account_id as u64,
                                    &[s1700.clone(), peer_s6],
                                );
                                out.push(s1700);
                            }
                        }
                        "set_map" => {
                            let mode_str = req.get("mode").and_then(|v| v.as_str()).unwrap_or("");
                            let room = match crate::lobby::room_map_config(mode_str) {
                                Ok(cfg) => state
                                    .lobby
                                    .set_room_map_config(
                                        *account_id as u64,
                                        cfg.map_id,
                                        Some(cfg.mode),
                                        Some(cfg.name),
                                    )
                                    .ok()
                                    .or_else(current_room),
                                Err(_) => current_room(),
                            };
                            let (vis, online) = build_room_context(
                                state,
                                room.as_ref(),
                                *account_id as u64,
                                player_name,
                            );
                            out.push(sixcube::encode_s60007_rooms_reply_with_visuals(
                                action,
                                request_id,
                                room.as_ref(),
                                &vis,
                                &online,
                            ));
                            if let Some(rm) = room {
                                let s1700 =
                                    sixcube::encode_s1700_room_entered_with_visuals(&rm, &vis);
                                let peer_s6 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                    "changed",
                                    "",
                                    Some(&rm),
                                    &vis,
                                    &online,
                                );
                                state.broadcast_room_frames(
                                    &rm,
                                    *account_id as u64,
                                    &[s1700.clone(), peer_s6],
                                );
                                out.push(s1700);
                                broadcast_hall_rooms(state, *account_id as u64);
                            }
                        }
                        "ready" => {
                            let ready = req.get("ready").and_then(|v| v.as_bool()).unwrap_or(true);
                            let pid = *account_id as u64;
                            let now_ms = sixcube::now_unix_ms() as i64;
                            let room = state.lobby.set_ready(pid, ready).ok();
                            let (vis, online) =
                                build_room_context(state, room.as_ref(), pid, player_name);
                            out.push(encode_s60007_for_peer(
                                action,
                                request_id,
                                room.as_ref(),
                                &vis,
                                &online,
                                pid,
                                now_ms,
                            ));
                            if let Some(rm) = room {
                                let s1700 =
                                    sixcube::encode_s1700_room_entered_with_visuals(&rm, &vis);
                                for p in &rm.players {
                                    if p.player_id != pid && !is_player_in_postmatch(p.player_id) {
                                        let peer_s6 = encode_s60007_for_peer(
                                            "changed",
                                            "",
                                            Some(&rm),
                                            &vis,
                                            &online,
                                            p.player_id,
                                            now_ms,
                                        );
                                        state.send_to_peer(
                                            p.player_id,
                                            crate::gateway::PeerEvent::SendFrame(peer_s6),
                                        );
                                        state.send_to_peer(
                                            p.player_id,
                                            crate::gateway::PeerEvent::SendFrame(s1700.clone()),
                                        );
                                    }
                                }
                                out.push(s1700);
                                broadcast_hall_rooms(state, pid);
                            }
                        }
                        "invite" => {
                            let target_id =
                                req.get("account_id").and_then(|v| v.as_u64()).unwrap_or(0);
                            let req_camp =
                                req.get("camp").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
                            let cur = current_room();
                            if let Some(ref rm) = cur {
                                let target_online = state
                                    .list_online_peers()
                                    .into_iter()
                                    .find(|(id, _)| *id == target_id);
                                if let Some((_, target_name)) = target_online {
                                    if state.lobby.room_of_player(target_id).is_none() {
                                        let camp = if rm.mode == 9 {
                                            1
                                        } else if req_camp == 2 {
                                            2
                                        } else {
                                            1
                                        };
                                        let _inv = sixcube::create_room_invite(
                                            rm.room_id,
                                            *account_id as u64,
                                            player_name.clone(),
                                            target_id,
                                            camp,
                                        );
                                        let (tvis, tonline) = build_room_context(
                                            state,
                                            None,
                                            target_id,
                                            &target_name,
                                        );
                                        let peer_s6 = encode_s60007_for_peer(
                                            "changed",
                                            "",
                                            None,
                                            &tvis,
                                            &tonline,
                                            target_id,
                                            sixcube::now_unix_ms() as i64,
                                        );
                                        state.send_to_peer(
                                            target_id,
                                            crate::gateway::PeerEvent::SendFrame(peer_s6),
                                        );
                                        // Do NOT send S1501 (systemError) with requestId=60006 on success:
                                        // m81337_connection treats S1501(60006) as a failed roomRequest error,
                                        // which stuck state.play.error and spammed the red banner repeatedly!
                                    } else {
                                        let tip = crate::account_ops::tip_packet(
                                            60006,
                                            "Người chơi đang ở trong phòng khác.",
                                        );
                                        if let Ok(pkt) =
                                            sixcube::encode_sixcube_frame(tip.mid, &tip.body)
                                        {
                                            out.push(pkt);
                                        }
                                    }
                                } else {
                                    let tip = crate::account_ops::tip_packet(
                                        60006,
                                        "Người chơi hiện không trực tuyến.",
                                    );
                                    if let Ok(pkt) =
                                        sixcube::encode_sixcube_frame(tip.mid, &tip.body)
                                    {
                                        out.push(pkt);
                                    }
                                }
                            }
                            let (vis, online) = build_room_context(
                                state,
                                cur.as_ref(),
                                *account_id as u64,
                                player_name,
                            );
                            out.push(encode_s60007_for_peer(
                                action,
                                request_id,
                                cur.as_ref(),
                                &vis,
                                &online,
                                *account_id as u64,
                                sixcube::now_unix_ms() as i64,
                            ));
                        }
                        "accept" => {
                            let invite_id =
                                req.get("invite_id").and_then(|v| v.as_str()).unwrap_or("");
                            let pid = *account_id as u64;
                            let now_ms = sixcube::now_unix_ms() as i64;
                            let mut joined_room: Option<crate::protocol::RoomSummary> = None;
                            if let Some(inv) = sixcube::take_room_invite(pid, invite_id) {
                                let affected_q = crate::ranked_queue::global()
                                    .lock()
                                    .map(|mut mm| mm.remove_player_on_disconnect(pid))
                                    .unwrap_or_default();
                                if !affected_q.is_empty() {
                                    push_rank_queue_snapshots(state, &affected_q, pid, now_ms);
                                }
                                if state.lobby.room_of_player(pid).is_some() {
                                    let _ = state.lobby.leave_room(pid);
                                }
                                if let Ok(rm) =
                                    state.lobby.join_room(inv.room_id, pid, player_name.clone())
                                {
                                    let rm =
                                        state.lobby.switch_camp(pid, Some(inv.camp)).unwrap_or(rm);
                                    joined_room = Some(rm);
                                } else {
                                    let tip = crate::account_ops::tip_packet(
                                        60006,
                                        "Phòng đã đóng hoặc đã đầy.",
                                    );
                                    if let Ok(pkt) =
                                        sixcube::encode_sixcube_frame(tip.mid, &tip.body)
                                    {
                                        out.push(pkt);
                                    }
                                }
                            } else {
                                let tip =
                                    crate::account_ops::tip_packet(60006, "Lời mời đã hết hạn.");
                                if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                    out.push(pkt);
                                }
                            }
                            let cur = joined_room.or_else(current_room);
                            let (vis, online) =
                                build_room_context(state, cur.as_ref(), pid, player_name);
                            let s6 = encode_s60007_for_peer(
                                action,
                                request_id,
                                cur.as_ref(),
                                &vis,
                                &online,
                                pid,
                                now_ms,
                            );
                            if let Some(ref rm) = cur {
                                let s1700 =
                                    sixcube::encode_s1700_room_entered_with_visuals(rm, &vis);
                                for p in &rm.players {
                                    if p.player_id != pid && !is_player_in_postmatch(p.player_id) {
                                        let peer_s6 = encode_s60007_for_peer(
                                            "changed",
                                            "",
                                            Some(rm),
                                            &vis,
                                            &online,
                                            p.player_id,
                                            now_ms,
                                        );
                                        state.send_to_peer(
                                            p.player_id,
                                            crate::gateway::PeerEvent::SendFrame(peer_s6),
                                        );
                                        state.send_to_peer(
                                            p.player_id,
                                            crate::gateway::PeerEvent::SendFrame(s1700.clone()),
                                        );
                                    }
                                }
                                out.push(s1700);
                                broadcast_hall_rooms(state, pid);
                            }
                            out.push(s6);
                        }
                        "decline" => {
                            let invite_id =
                                req.get("invite_id").and_then(|v| v.as_str()).unwrap_or("");
                            let pid = *account_id as u64;
                            if let Some(inv) = sixcube::take_room_invite(pid, invite_id) {
                                let tip = crate::account_ops::tip_packet(
                                    60006,
                                    &format!("{} đã từ chối lời mời vào phòng.", player_name),
                                );
                                if let Ok(pkt) = sixcube::encode_sixcube_frame(tip.mid, &tip.body) {
                                    state.send_to_peer(
                                        inv.from_id,
                                        crate::gateway::PeerEvent::SendFrame(pkt),
                                    );
                                }
                            }
                            let cur = current_room();
                            let (vis, online) =
                                build_room_context(state, cur.as_ref(), pid, player_name);
                            out.push(encode_s60007_for_peer(
                                action,
                                request_id,
                                cur.as_ref(),
                                &vis,
                                &online,
                                pid,
                                sixcube::now_unix_ms() as i64,
                            ));
                        }
                        "leave" => {
                            *battle_rx = None;
                            *scene_entered = false;
                            *active_scene_id = 0;
                            clear_player_ranked_postmatch(*account_id as u64);
                            let affected_queue = crate::ranked_queue::global()
                                .lock()
                                .map(|mut mm| mm.remove_player_on_disconnect(*account_id as u64))
                                .unwrap_or_default();
                            if let Some((room_id, remaining)) =
                                state.lobby.leave_room(*account_id as u64)
                            {
                                if remaining == 0 {
                                    state.clear_prebattle(room_id);
                                    if let Some(h) = state.remove_battle(room_id) {
                                        h.stop();
                                    }
                                } else if let Some(rem_room) = state
                                    .lobby
                                    .list_rooms()
                                    .into_iter()
                                    .find(|rm| rm.room_id == room_id)
                                {
                                    let (rvis, ronline) = build_room_context(
                                        state,
                                        Some(&rem_room),
                                        *account_id as u64,
                                        player_name,
                                    );
                                    let rs1700 = sixcube::encode_s1700_room_entered_with_visuals(
                                        &rem_room, &rvis,
                                    );
                                    let rs60007 = sixcube::encode_s60007_rooms_reply_with_visuals(
                                        "changed",
                                        "",
                                        Some(&rem_room),
                                        &rvis,
                                        &ronline,
                                    );
                                    broadcast_room_frames_active(
                                        state,
                                        &rem_room,
                                        *account_id as u64,
                                        &[rs60007, rs1700],
                                    );
                                }
                                broadcast_hall_rooms(state, *account_id as u64);
                            }
                            if !affected_queue.is_empty() {
                                push_rank_queue_snapshots(
                                    state,
                                    &affected_queue,
                                    *account_id as u64,
                                    sixcube::now_unix_ms() as i64,
                                );
                            }
                            let (vis, online) =
                                build_room_context(state, None, *account_id as u64, player_name);
                            out.push(sixcube::encode_s60007_rooms_reply_with_visuals(
                                action, request_id, None, &vis, &online,
                            ));
                            out.push(encode_public_hall_s1724(state, 1, 0));
                            out.push(sixcube::encode_s1017_back_to_main());
                        }
                        _ => {
                            let cur = current_room();
                            let pid = *account_id as u64;
                            let (vis, online) =
                                build_room_context(state, cur.as_ref(), pid, player_name);
                            out.push(encode_s60007_for_peer(
                                action,
                                request_id,
                                cur.as_ref(),
                                &vis,
                                &online,
                                pid,
                                sixcube::now_unix_ms() as i64,
                            ));
                        }
                    }
                }
            }
        }
        _ => {}
    }

    out
}

#[derive(Clone, Debug)]
struct PartyReturnMeta {
    host_id: u64,
    room_name: String,
    members: Vec<(u64, String)>,
}

#[derive(Default)]
struct RankedReturnStore {
    /// Active/recent Ranked battle `room_id`s so `EngineSettled` and `C_EXIT_BATTLE_END`
    /// always recognize Ranked rooms even after another player leaves or the draft is dropped.
    ranked_battle_rooms: std::collections::HashSet<u64>,
    /// `player_id -> battle_room_id` for players currently in a Ranked match / awaiting postmatch exit.
    pending_return: std::collections::HashMap<u64, u64>,
    /// `(battle_room_id, player_id) -> origin party_id` (ONLY for players who queued via Tạo Đội).
    player_group: std::collections::HashMap<(u64, u64), u64>,
    /// `(battle_room_id, party_id) -> original party host, room name, and member list`.
    party_meta: std::collections::HashMap<(u64, u64), PartyReturnMeta>,
    /// `(battle_room_id, party_id) -> restored 5-player Ranked Team room_id`.
    restored_room: std::collections::HashMap<(u64, u64), u64>,
    /// Teammates pre-seated into a restored Ranked Team room who have NOT yet dismissed their
    /// Postmatch result screen (skip pushing `S1700` to them until they click `Về phòng`).
    in_postmatch: std::collections::HashSet<u64>,
}

fn ranked_return_store() -> &'static std::sync::Mutex<RankedReturnStore> {
    static STORE: std::sync::OnceLock<std::sync::Mutex<RankedReturnStore>> =
        std::sync::OnceLock::new();
    STORE.get_or_init(|| std::sync::Mutex::new(RankedReturnStore::default()))
}

fn is_ranked_battle_room(room_id: u64) -> bool {
    if room_id == 0 {
        return false;
    }
    ranked_return_store()
        .lock()
        .map(|st| st.ranked_battle_rooms.contains(&room_id))
        .unwrap_or(false)
}

fn is_player_in_postmatch(pid: u64) -> bool {
    if pid == 0 {
        return false;
    }
    ranked_return_store()
        .lock()
        .map(|st| st.in_postmatch.contains(&pid))
        .unwrap_or(false)
}

fn take_pending_ranked_battle_room(pid: u64) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    ranked_return_store().lock().ok().and_then(|mut st| {
        st.in_postmatch.remove(&pid);
        st.pending_return.remove(&pid)
    })
}

fn clear_player_ranked_postmatch(pid: u64) {
    if pid == 0 {
        return;
    }
    if let Ok(mut st) = ranked_return_store().lock() {
        st.in_postmatch.remove(&pid);
        if let Some(bid) = st.pending_return.remove(&pid) {
            st.player_group.remove(&(bid, pid));
        }
    }
}

fn leave_ranked_battle_room_if_in(state: &Arc<GatewayState>, pid: u64, battle_room_id: u64) {
    if battle_room_id == 0 || state.lobby.room_of_player(pid) != Some(battle_room_id) {
        return;
    }
    if let Some((room_id, remaining)) = state.lobby.leave_room(pid) {
        crate::rank_draft::remove(room_id);
        if remaining == 0 {
            state.clear_prebattle(room_id);
            if let Some(h) = state.remove_battle(room_id) {
                h.stop();
            }
        }
    }
}

fn record_ranked_post_match_groups(
    battle_room_id: u64,
    players: &std::collections::HashMap<u64, crate::ranked_queue::QueueEntry>,
) {
    if let Ok(mut st) = ranked_return_store().lock() {
        // Cap unbounded growth over long server uptime.
        if st.player_group.len() > 2048 || st.ranked_battle_rooms.len() > 2048 {
            st.player_group.clear();
            st.party_meta.clear();
            st.restored_room.clear();
            st.ranked_battle_rooms.clear();
            st.pending_return.clear();
            st.in_postmatch.clear();
        }
        st.ranked_battle_rooms.insert(battle_room_id);
        let mut grouped: std::collections::HashMap<u64, PartyReturnMeta> =
            std::collections::HashMap::new();
        for (&pid, entry) in players {
            st.in_postmatch.remove(&pid);
            st.pending_return.insert(pid, battle_room_id);
            // ONLY players who queued from a Tạo Đội (Ranked Team) room get restored to a team room.
            // Solo players (Gia Nhập Nhanh, party_id == None) return cleanly to the Ranked lobby.
            if let Some(party_id) = entry.party_id {
                st.player_group.insert((battle_room_id, pid), party_id);
                let meta = grouped.entry(party_id).or_insert_with(|| PartyReturnMeta {
                    host_id: entry.party_host_id.unwrap_or(pid),
                    room_name: entry.party_name.clone().unwrap_or_default(),
                    members: Vec::new(),
                });
                if let Some(hid) = entry.party_host_id {
                    meta.host_id = hid;
                }
                if meta.room_name.trim().is_empty() {
                    if let Some(ref rname) = entry.party_name {
                        if !rname.trim().is_empty() {
                            meta.room_name = rname.clone();
                        }
                    }
                }
                meta.members.push((pid, entry.name.clone()));
            }
        }
        for (party_id, mut meta) in grouped {
            meta.members
                .sort_by_key(|(mpid, _)| (if *mpid == meta.host_id { 0u8 } else { 1u8 }, *mpid));
            if meta.room_name.trim().is_empty() {
                let host_name = meta
                    .members
                    .iter()
                    .find(|(mpid, _)| *mpid == meta.host_id)
                    .or_else(|| meta.members.first())
                    .map(|(_, n)| n.as_str())
                    .unwrap_or("Đội");
                meta.room_name = format!("Đội Xếp Hạng · {}", host_name);
            }
            st.party_meta.insert((battle_room_id, party_id), meta);
        }
    }
}

/// Returns `pid` into their shared 5-player Ranked Team room after a Ranked match ends
/// ONLY if they queued from a Tạo Đội (`party_id == Some`), otherwise leaves `battle_room_id`
/// and returns `None` (clean Ranked lobby return for solo `Gia Nhập Nhanh`).
///
/// On the first teammate's return, all still-connected party members from `battle_room_id` are
/// pre-seated together into the restored 5-player Ranked Team room with the original party host
/// preserved, while teammates who haven't clicked `Về phòng` yet stay marked `in_postmatch` so
/// their result screen is not prematurely dismissed.
fn restore_ranked_post_match_room(
    state: &Arc<GatewayState>,
    battle_room_id: u64,
    pid: u64,
    player_name: &str,
) -> Option<crate::protocol::RoomSummary> {
    let mut st = ranked_return_store().lock().ok()?;
    st.in_postmatch.remove(&pid);
    let Some(group_key) = st.player_group.remove(&(battle_room_id, pid)) else {
        leave_ranked_battle_room_if_in(state, pid, battle_room_id);
        return None;
    };
    let meta = st.party_meta.get(&(battle_room_id, group_key)).cloned();
    let orig_host_id = meta.as_ref().map(|m| m.host_id).unwrap_or(pid);
    let orig_room_name = meta
        .as_ref()
        .map(|m| m.room_name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| format!("Đội Xếp Hạng · {}", player_name));

    if let Some(&target_rid) = st.restored_room.get(&(battle_room_id, group_key)) {
        // Case A: this teammate was already pre-seated into `target_rid` when an earlier teammate returned.
        if state.lobby.room_of_player(pid) == Some(target_rid) {
            if let Some(rm) = state
                .lobby
                .list_rooms()
                .into_iter()
                .find(|r| r.room_id == target_rid)
            {
                if pid == orig_host_id && rm.host_id != orig_host_id {
                    return Some(
                        state
                            .lobby
                            .set_room_host(target_rid, orig_host_id, Some(orig_room_name))
                            .unwrap_or(rm),
                    );
                }
                return Some(rm);
            }
        }
        // Case B: `target_rid` already exists and is still waiting; join this teammate into it.
        leave_ranked_battle_room_if_in(state, pid, battle_room_id);
        if let Ok(rm) = state
            .lobby
            .join_room(target_rid, pid, player_name.to_string())
        {
            if pid == orig_host_id && rm.host_id != orig_host_id {
                return Some(
                    state
                        .lobby
                        .set_room_host(target_rid, orig_host_id, Some(orig_room_name))
                        .unwrap_or(rm),
                );
            }
            return Some(rm);
        }
    }

    // First returning member of this party: collect all party members still in `battle_room_id`
    // (always including `pid`) and seat them atomically into one clean 5-player Ranked Team room
    // with the original party host preserved.
    let mut eligible: Vec<(u64, String)> = Vec::new();
    if let Some(ref m) = meta {
        for (mpid, mname) in &m.members {
            if *mpid == pid {
                let display = if !player_name.trim().is_empty() {
                    player_name.to_string()
                } else {
                    mname.clone()
                };
                eligible.push((*mpid, display));
            } else if state.lobby.room_of_player(*mpid) == Some(battle_room_id)
                && st.player_group.contains_key(&(battle_room_id, *mpid))
                && state.is_peer_online(*mpid)
            {
                eligible.push((*mpid, mname.clone()));
            }
        }
    }
    if !eligible.iter().any(|(mpid, _)| *mpid == pid) {
        eligible.push((pid, player_name.to_string()));
    }
    eligible.sort_by_key(|(mpid, _)| {
        if *mpid == orig_host_id {
            0u8
        } else if *mpid == pid {
            1u8
        } else {
            2u8
        }
    });

    for (mpid, _) in &eligible {
        leave_ranked_battle_room_if_in(state, *mpid, battle_room_id);
    }

    let (creator_id, creator_name) = eligible[0].clone();
    let created = state
        .lobby
        .create_room(creator_id, creator_name, orig_room_name.clone(), Some(5))
        .ok()?;
    let mut final_rm = state
        .lobby
        .set_room_map_config(creator_id, 37, Some(9u8), Some(orig_room_name))
        .unwrap_or(created);

    for (mpid, mname) in eligible.iter().skip(1) {
        if let Ok(joined) = state
            .lobby
            .join_room(final_rm.room_id, *mpid, mname.clone())
        {
            final_rm = joined;
        }
    }
    for (mpid, _) in &eligible {
        if *mpid != pid {
            st.in_postmatch.insert(*mpid);
        }
    }
    st.restored_room
        .insert((battle_room_id, group_key), final_rm.room_id);
    Some(final_rm)
}

fn selected_battle_tanks() -> &'static std::sync::Mutex<std::collections::HashMap<u64, u32>> {
    static M: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, u32>>> =
        std::sync::OnceLock::new();
    M.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Tanks lent for one Ranked match to players whose own tanks are all banned or taken.
fn loaner_battle_tanks() -> &'static std::sync::Mutex<std::collections::HashMap<u64, u32>> {
    static M: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u64, u32>>> =
        std::sync::OnceLock::new();
    M.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Server-decided battle tank; one the player does not own is recorded as a loaner.
pub(crate) fn pick_battle_tank(state: &Arc<GatewayState>, pid: u64, tank_id: u32) {
    let owned = state
        .db
        .as_ref()
        .and_then(|db| db.load_garage_tanks(pid).ok())
        .is_some_and(|g| g.iter().any(|t| t.tank_id == tank_id));
    if let Ok(mut m) = loaner_battle_tanks().lock() {
        if owned {
            m.remove(&pid);
        } else {
            m.insert(pid, tank_id);
        }
    }
    if let Ok(mut m) = selected_battle_tanks().lock() {
        m.insert(pid, tank_id);
    }
}

fn clear_selected_battle_tank(account_id: u64) {
    if let Ok(mut map) = loaner_battle_tanks().lock() {
        map.remove(&account_id);
    }
    if let Ok(mut map) = selected_battle_tanks().lock() {
        map.remove(&account_id);
    }
}

fn clear_selected_battle_tanks_for_room(room: &crate::protocol::RoomSummary) {
    if let Ok(mut map) = loaner_battle_tanks().lock() {
        for p in &room.players {
            map.remove(&p.player_id);
        }
    }
    if let Ok(mut map) = selected_battle_tanks().lock() {
        for p in &room.players {
            map.remove(&p.player_id);
        }
    }
}

fn sync_waiting_room_visuals(
    state: &Arc<GatewayState>,
    pid: u64,
    player_name: &str,
    out: &mut Vec<Vec<u8>>,
) {
    let Some(room) = state.lobby.room_of_player(pid).and_then(|rid| {
        if state.get_battle(rid).is_some() || state.is_in_prebattle(rid) {
            return None;
        }
        state
            .lobby
            .list_rooms()
            .into_iter()
            .find(|rm| rm.room_id == rid)
    }) else {
        return;
    };
    let now_ms = sixcube::now_unix_ms() as i64;
    let (vis, online) = build_room_context(state, Some(&room), pid, player_name);
    let s1700 = sixcube::encode_s1700_room_entered_with_visuals(&room, &vis);
    out.push(s1700.clone());
    out.push(encode_s60007_for_peer(
        "changed",
        "",
        Some(&room),
        &vis,
        &online,
        pid,
        now_ms,
    ));
    for peer in &room.players {
        if peer.player_id == pid || is_player_in_postmatch(peer.player_id) {
            continue;
        }
        let peer_s6 = encode_s60007_for_peer(
            "changed",
            "",
            Some(&room),
            &vis,
            &online,
            peer.player_id,
            now_ms,
        );
        state.send_to_peer(peer.player_id, crate::gateway::PeerEvent::SendFrame(peer_s6));
        state.send_to_peer(
            peer.player_id,
            crate::gateway::PeerEvent::SendFrame(s1700.clone()),
        );
    }
}

fn resolve_player_visual(
    db: Option<&crate::db::DbStore>,
    account_id: u64,
) -> sixcube::PlayerVisual {
    resolve_player_visual_ex(db, account_id, true)
}

/// Online-list visuals (avatar / level / primary tank shown next to each online player) are pure
/// display data, yet `build_room_context` is called for every peer on every presence / hall
/// broadcast and every C_ROOMS_REQUEST, each time resolving EVERY online player (~1 ms of SQLite
/// work apiece under the shared DB mutex) -> O(N^2) DB work on the async workers. Cache them for
/// a few seconds. Room members (waiting room, Pick Tank, battle) never use this cache.
const ONLINE_VISUAL_TTL: std::time::Duration = std::time::Duration::from_secs(3);

fn online_visual_cache(
) -> &'static std::sync::Mutex<std::collections::HashMap<u64, (std::time::Instant, sixcube::PlayerVisual)>>
{
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<u64, (std::time::Instant, sixcube::PlayerVisual)>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn cached_online_visual(
    db: Option<&crate::db::DbStore>,
    account_id: u64,
) -> sixcube::PlayerVisual {
    if let Ok(cache) = online_visual_cache().lock() {
        if let Some((at, v)) = cache.get(&account_id) {
            if at.elapsed() < ONLINE_VISUAL_TTL {
                return v.clone();
            }
        }
    }
    let v = resolve_player_primary_visual(db, account_id);
    if let Ok(mut cache) = online_visual_cache().lock() {
        if cache.len() > 4096 {
            cache.retain(|_, (at, _)| at.elapsed() < ONLINE_VISUAL_TTL);
        }
        cache.insert(account_id, (std::time::Instant::now(), v.clone()));
    }
    v
}

fn resolve_player_primary_visual(
    db: Option<&crate::db::DbStore>,
    account_id: u64,
) -> sixcube::PlayerVisual {
    resolve_player_visual_ex(db, account_id, false)
}

fn resolve_player_visual_ex(
    db: Option<&crate::db::DbStore>,
    account_id: u64,
    use_picked: bool,
) -> sixcube::PlayerVisual {
    let mut vis = sixcube::PlayerVisual::default();
    let Some(store) = db else { return vis };
    if let Ok(Some(prof)) = store.load_profile(account_id) {
        vis.level = prof.level;
        vis.avatar_id = prof.avatar_id;
        vis.vip_level = prof.vip_level;
    }
    let cosmetic_key = crate::py_storage::setting_key(account_id, "cosmetic_shop_profile");
    if let Ok(Some(raw)) = store.get_setting(&cosmetic_key) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(av) = v.get("avatar").and_then(|x| x.as_u64()).filter(|&a| a > 0) {
                vis.avatar_id = av as u32;
            }
        }
    }
    let picked = if use_picked {
        selected_battle_tanks()
            .lock()
            .ok()
            .and_then(|m| m.get(&account_id).copied())
    } else {
        None
    };
    if let Ok(garage) = store.load_garage_tanks(account_id) {
        // Only tanks with a ported kit can be used; an unported primary falls back to the
        // first ported tank the player owns (DEFAULT_TANK_ID if none).
        let garage: Vec<_> = garage
            .into_iter()
            .filter(|t| crate::engine::kits::is_ported(t.tank_id as i64))
            .collect();
        if let Some(primary) = picked
            .and_then(|tid| garage.iter().find(|t| t.tank_id == tid))
            .or_else(|| garage.iter().find(|t| (t.ext_flag & 2) != 0))
            .or_else(|| garage.first())
        {
            vis.tank_id = primary.tank_id;
            vis.tank_level = primary.level;
            vis.external_id = primary.external_id;
            vis.halo_id = primary.halo_id;
            vis.skin_frame_type = primary.skin_frame_type;
        }
        let loaner = loaner_battle_tanks().lock().ok().and_then(|m| m.get(&account_id).copied());
        if let Some(tid) = picked.filter(|&t| loaner == Some(t)) {
            vis.tank_id = tid;
            vis.tank_level = 5;
            vis.external_id = crate::lobby::bot_external_id_for(tid, 5);
            vis.halo_id = 0;
            vis.skin_frame_type = 0;
        }
    }
    // Name tag: the player's guild team name (and team id), if any.
    if let Ok(Some((gid, gname))) = store.with_conn(|c| {
        Ok(c.query_row(
            // Tag = the player's own team ("Đội của bạn"); guild name only if the team row is gone.
            "SELECT m.team, COALESCE(t.name, g.name) FROM guild_members m
               JOIN guilds g ON g.id = m.guild
               LEFT JOIN guild_teams t ON t.id = m.team
              WHERE m.profile = ?1",
            [account_id as i64],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
        )
        .ok())
    }) {
        vis.team_place = gid.max(0) as u32;
        // Name tag shows at most 4 characters (Unicode chars, not bytes).
        vis.team_name = gname.trim().chars().take(4).collect();
    }
        if let Some(bt) = crate::boosters::active_battle_build(store, account_id) {
        vis.bt_item_id = bt.template_id;
        vis.bt_rank = bt.rank;
        vis.bt_level = bt.level;
        vis.bt_up_level = bt.up_level;
        vis.bt_up_cost = bt.up_cost;
        vis.bt_rank_cost = bt.rank_cost;
        vis.bt_attack = bt.score;
    }
    vis
}

fn build_room_context(
    state: &Arc<GatewayState>,
    room: Option<&crate::protocol::RoomSummary>,
    self_id: u64,
    self_name: &str,
) -> (
    std::collections::HashMap<u64, sixcube::PlayerVisual>,
    Vec<sixcube::OnlineEntry>,
) {
    build_room_context_ex(state, room, self_id, self_name, false)
}

/// `force_picked`: always honor Pick Tank selections. Needed by `launch_battle_for_room`, which
/// runs after `take_prebattle` removed the prebattle session but before the battle is registered,
/// so neither `is_in_prebattle` nor `get_battle` is true yet at that moment.
fn build_room_context_ex(
    state: &Arc<GatewayState>,
    room: Option<&crate::protocol::RoomSummary>,
    self_id: u64,
    self_name: &str,
    force_picked: bool,
) -> (
    std::collections::HashMap<u64, sixcube::PlayerVisual>,
    Vec<sixcube::OnlineEntry>,
) {
    let db = state.db.as_ref();
    let mut visuals = std::collections::HashMap::new();
    let mut online = Vec::new();
    let mut seen_online = std::collections::HashSet::new();
    let in_queue = |pid: u64| {
        crate::ranked_queue::global()
            .lock()
            .is_ok_and(|mm| mm.is_busy(pid))
    };

    if let Some(rm) = room {
        // Only honor ephemeral Pick Tank selections when this room is actually in Pick Tank or active battle.
        // Waiting rooms (PK & PvE) must ALWAYS show each player's current Garage primary tank!
        let use_picked = force_picked
            || state.is_in_prebattle(rm.room_id)
            || state.get_battle(rm.room_id).is_some();
        for p in &rm.players {
            let v = resolve_player_visual_ex(db, p.player_id, use_picked);
            if seen_online.insert(p.player_id) {
                let st_str = if state.get_battle(rm.room_id).is_some() {
                    "battle"
                } else {
                    "waiting"
                };
                online.push(sixcube::OnlineEntry {
                    account_id: p.player_id,
                    name: p.player_name.clone(),
                    avatar_id: v.avatar_id,
                    level: v.level,
                    status: st_str.to_string(),
                    can_invite: false,
                });
            }
            visuals.insert(p.player_id, v);
        }
    }

    if self_id > 0 && seen_online.insert(self_id) {
        let v = resolve_player_primary_visual(db, self_id);
        let st_str = match state.lobby.room_of_player(self_id) {
            Some(rid) if state.get_battle(rid).is_some() => "battle",
            Some(_) => "waiting",
            None => "lobby",
        };
        online.push(sixcube::OnlineEntry {
            account_id: self_id,
            name: self_name.to_string(),
            avatar_id: v.avatar_id,
            level: v.level,
            status: st_str.to_string(),
            can_invite: false,
        });
        visuals.insert(self_id, v);
    }

    // Include ALL other connected online players on the gateway!
    for (peer_id, peer_name) in state.list_online_peers() {
        if peer_id == 0 || !seen_online.insert(peer_id) {
            continue;
        }
        let v = cached_online_visual(db, peer_id);
        let st_str = match state.lobby.room_of_player(peer_id) {
            Some(rid) if state.get_battle(rid).is_some() => "battle",
            Some(_) => "waiting",
            None => "lobby",
        };
        online.push(sixcube::OnlineEntry {
            account_id: peer_id,
            name: peer_name,
            avatar_id: v.avatar_id,
            level: v.level,
            status: st_str.to_string(),
            can_invite: st_str == "lobby" && room.is_some() && !in_queue(peer_id),
        });
    }

    (visuals, online)
}

const MAX_SOTAI_ROOMS: usize = 10;
const MAX_SOTAI_BOTS: usize = 1;

fn is_ranked_room(rm: &crate::protocol::RoomSummary) -> bool {
    rm.mode == 9 || is_ranked_battle_room(rm.room_id)
}

/// Returns all `tank_id`s already locked by OTHER human teammates on the same camp in a Ranked room.
fn ranked_teammate_locked_tanks(
    state: &Arc<GatewayState>,
    room: &crate::protocol::RoomSummary,
    pid: u64,
) -> std::collections::HashSet<u32> {
    let mut taken = std::collections::HashSet::new();
    if !is_ranked_room(room) {
        return taken;
    }
    let Some(my_camp) = room
        .players
        .iter()
        .find(|p| p.player_id == pid)
        .map(|p| p.camp)
    else {
        return taken;
    };
    let locked_ids: std::collections::HashSet<u64> = state
        .confirmed_tanks_of(room.room_id)
        .into_iter()
        .map(|id| id as u64)
        .collect();
    for mate in &room.players {
        if mate.player_id == pid || mate.camp != my_camp {
            continue;
        }
        if locked_ids.contains(&mate.player_id) {
            let tid = resolve_player_visual_ex(state.db.as_ref(), mate.player_id, true).tank_id;
            if tid > 0 {
                taken.insert(tid);
            }
        }
    }
    taken
}

fn supported_battle_tanks() -> Vec<i64> {
    let mut v: Vec<i64> = crate::fixtures::GameCatalog::shared()
        .tanks
        .keys()
        .map(|&id| id as i64)
        .filter(|&id| crate::engine::kits::is_ported(id))
        .collect();
    v.sort_unstable();
    v
}

fn system_tip_frame(message: &str) -> Vec<u8> {
    let mut w = sixcube::BinWriter::new();
    w.u32(0).i32(3997).u16(1).string(message);
    sixcube::encode_sixcube_frame(1501, &w.finish()).unwrap()
}

/// S_TANK_SELECTED with the look the player has on that tank.
fn tank_selected_frame(state: &Arc<GatewayState>, pid: u64, tank_id: u32) -> Vec<u8> {
    let (ext_id, frame) = state
        .db
        .as_ref()
        .and_then(|db| db.load_garage_tanks(pid).ok())
        .and_then(|g| g.into_iter().find(|t| t.tank_id == tank_id))
        .map_or((0, 0), |t| (t.external_id, t.skin_frame_type as u32));
    let mut w = sixcube::BinWriter::new();
    w.u32(pid as u32).u32(tank_id).u32(0).u32(ext_id).u32(frame).u32(0);
    sixcube::encode_sixcube_frame(S_TANK_SELECTED, &w.finish()).unwrap()
}

fn find_room(state: &Arc<GatewayState>, room_id: u64) -> Option<crate::protocol::RoomSummary> {
    state.lobby.list_rooms().into_iter().find(|rm| rm.room_id == room_id)
}

/// Ranked draft for a freshly matched room: humans first, then bots, per camp.
fn new_rank_draft(
    state: &Arc<GatewayState>,
    room: &crate::protocol::RoomSummary,
    now_ms: i64,
) -> crate::rank_draft::Draft {
    use crate::rank_draft::Seat;
    const BOT_NAMES: [&str; 10] = [
        "Alpha", "Beta", "Gamma", "Delta", "Omega", "Sigma", "Zeta", "Kappa", "Lambda", "Theta",
    ];
    let mut seats: Vec<Seat> = Vec::with_capacity(10);
    for p in &room.players {
        let garage = state
            .db
            .as_ref()
            .and_then(|db| db.load_garage_tanks(p.player_id).ok())
            .unwrap_or_default();
        seats.push(Seat {
            id: p.player_id,
            camp: p.camp,
            name: p.player_name.clone(),
            primary_uuid: garage
                .iter()
                .find(|t| (t.ext_flag & 2) != 0)
                .map(|t| t.uuid.clone())
                .unwrap_or_default(),
            owned: garage
                .into_iter()
                .map(|t| crate::ranked_queue::OwnedTankRecord {
                    uuid: t.uuid,
                    tank_id: t.tank_id as i64,
                    level: t.level as i32,
                    cont_type: t.container_type as i32,
                })
                .collect(),
            ..Default::default()
        });
    }
    for (i, b) in room.bots.iter().enumerate() {
        seats.push(Seat {
            id: b.bot_id,
            camp: b.camp,
            name: format!("Bot {}", BOT_NAMES[i % BOT_NAMES.len()]),
            bot: true,
            bot_pref: b.tank_id as i64,
            ..Default::default()
        });
    }
    let supported = supported_battle_tanks();
    crate::rank_draft::Draft::new(crate::rank_draft::Setup {
        room_id: room.room_id,
        now_ms,
        seed: rand::random(),
        timing: crate::rank_draft::TIMING,
        seats,
        bot_pool: crate::engine::bot::BOT_AI_TANKS
            .into_iter()
            .map(|t| t as i64)
            .filter(|t| supported.binary_search(t).is_ok())
            .collect(),
        supported,
        same_role: |a, b| {
            crate::engine::bot::bot_tank_role(a as u32)
                == crate::engine::bot::bot_tank_role(b as u32)
        },
    })
}

/// The room as `pid` may see it while a Ranked draft runs: the other team without names, avatars,
/// guilds or Garage tanks. Unchanged outside a draft.
fn hide_opponents(
    room: &crate::protocol::RoomSummary,
    vis: &std::collections::HashMap<u64, sixcube::PlayerVisual>,
    pid: u64,
) -> (
    crate::protocol::RoomSummary,
    std::collections::HashMap<u64, sixcube::PlayerVisual>,
) {
    let (mut room, mut vis) = (room.clone(), vis.clone());
    if crate::rank_draft::running(room.room_id) {
        let camp = room.players.iter().find(|p| p.player_id == pid).map_or(1, |p| p.camp);
        let mut n = 0;
        for p in room.players.iter_mut().filter(|p| p.camp != camp) {
            p.player_name = crate::rank_draft::hidden_name(n);
            vis.remove(&p.player_id);
            n += 1;
        }
        for b in room.bots.iter_mut().filter(|b| b.camp != camp) {
            b.name = crate::rank_draft::hidden_name(n);
            n += 1;
        }
    }
    (room, vis)
}

/// Adds the draft as `pid`'s team sees it; unchanged outside a draft.
fn with_rank_draft(frame: Vec<u8>, room: &crate::protocol::RoomSummary, pid: u64) -> Vec<u8> {
    let camp = room.players.iter().find(|p| p.player_id == pid).map_or(1, |p| p.camp);
    let now_ms = sixcube::now_unix_ms() as i64;
    match crate::rank_draft::with(room.room_id, |d| d.view(camp, now_ms)) {
        Some(view) => sixcube::attach_rank_draft(frame, view),
        None => frame,
    }
}

/// One player action of the draft; returns extra frames for that player only.
fn rank_draft_action(
    state: &Arc<GatewayState>,
    room_id: u64,
    pid: u64,
    req: &serde_json::Value,
) -> Result<Vec<Vec<u8>>, crate::rank_draft::DraftError> {
    use crate::rank_draft::DraftError;
    let now_ms = sixcube::now_unix_ms() as i64;
    let num = |k: &str| req.get(k).and_then(|v| v.as_i64()).unwrap_or(0);
    let text = |k: &str| req.get(k).and_then(|v| v.as_str()).unwrap_or("");
    let (op, tank) = (text("op"), num("tank_id"));
    let mut own = vec![];
    // The skin can still change between lock and battle: refresh the portrait everybody sees.
    let look = (op == "skin")
        .then(|| state.db.as_ref())
        .flatten()
        .and_then(|db| db.load_garage_tanks(pid).ok());
    let picking = crate::rank_draft::with(room_id, |d| -> Result<bool, DraftError> {
        match op {
            "want" => d.want(pid, tank)?,
            "ban" => d.ban(pid, tank, now_ms)?,
            "lock" => d.lock(pid, tank, now_ms)?,
            "pick_for" => d.pick_for(pid, num("account_id") as u64, now_ms)?,
            "say" => d.say(pid, text("text"), now_ms)?,
            "skin" => {
                d.skin_ok(pid)?;
                let mine = d.seats().find(|s| s.id == pid).map_or(0, |s| s.tank);
                if let Some(t) =
                    look.iter().flatten().find(|t| t.tank_id as i64 == mine)
                {
                    d.set_look(pid, t.external_id, t.halo_id, t.level as u32);
                }
            }
            _ => return Err(DraftError("draft_op", "Thao tác không hợp lệ.".into())),
        }
        Ok(d.phase() == crate::rank_draft::Phase::Pick)
    })
    .unwrap_or_else(|| Err(DraftError("draft_over", "Phòng này đã chọn tank xong.".into())))?;
    if op == "want" && picking && tank > 0 {
        // The Guild skill / crystal panels follow the tank the player is looking at.
        own.push(tank_selected_frame(state, pid, tank as u32));
    }
    Ok(own)
}

/// Clock of one draft: turns, bots, timeouts, state pushes and finally the battle start.
fn spawn_rank_draft(state: &Arc<GatewayState>, room_id: u64) {
    let state = state.clone();
    tokio::spawn(async move {
        let mut pushed = 0u64;
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            if !rank_draft_step(&state, room_id, &mut pushed) {
                return;
            }
        }
    });
}

fn rank_draft_step(state: &Arc<GatewayState>, room_id: u64, pushed: &mut u64) -> bool {
    let Some(room) = find_room(state, room_id).filter(|r| !r.players.is_empty()) else {
        crate::rank_draft::remove(room_id);
        return false;
    };
    let Some(pb) = state.get_prebattle(room_id) else {
        return false;
    };
    let present: std::collections::HashSet<u64> =
        room.players.iter().map(|p| p.player_id).collect();
    let now_ms = sixcube::now_unix_ms() as i64;
    let Some((locks, rev, done)) = crate::rank_draft::with(room_id, |d| {
        d.set_present(&present);
        d.tick(now_ms);
        (d.take_locks(), d.rev(), d.phase() == crate::rank_draft::Phase::Done)
    }) else {
        return false;
    };
    for (id, tank) in locks {
        let tank = tank as u32;
        let external = if present.contains(&id) {
            pick_battle_tank(state, id, tank);
            let mut w = sixcube::BinWriter::new();
            w.u32(id as u32).u32(tank).u32(0);
            let locked = sixcube::encode_sixcube_frame(S_TANK_LOCKED, &w.finish()).unwrap();
            state.broadcast_room_frames(&room, 0, &[tank_selected_frame(state, id, tank), locked]);
            let v = resolve_player_visual(state.db.as_ref(), id);
            (v.external_id, v.halo_id, v.tank_level as u32)
        } else {
            (state.lobby.set_bot_tank(room_id, id, tank).unwrap_or(0), 0, 5)
        };
        crate::rank_draft::with(room_id, |d| d.set_look(id, external.0, external.1, external.2));
    }
    let rev = crate::rank_draft::with(room_id, |d| d.rev()).unwrap_or(rev);
    if rev != *pushed {
        *pushed = rev;
        if let Some(room) = find_room(state, room_id) {
            let name = room
                .players
                .iter()
                .find(|p| p.player_id == room.host_id)
                .map(|p| p.player_name.clone())
                .unwrap_or_default();
            let (vis, online) = build_room_context(state, Some(&room), room.host_id, &name);
            let base = sixcube::encode_s60007_rooms_reply_with_visuals(
                "changed", "", Some(&room), &vis, &online,
            );
            for camp in [1u8, 2] {
                let mut frame = None;
                for p in room.players.iter().filter(|p| p.camp == camp) {
                    let f = frame
                        .get_or_insert_with(|| with_rank_draft(base.clone(), &room, p.player_id));
                    state.send_to_peer(
                        p.player_id,
                        crate::gateway::PeerEvent::SendFrame(f.clone()),
                    );
                }
            }
        }
    }
    if done {
        on_prebattle_timeout(state.clone(), room_id, pb.generation);
        return false;
    }
    true
}

/// Ensures no Ranked team enters battle with two identical tanks (across humans & bots),
/// auto-resolving unconfirmed/timeout human collisions and re-rolling colliding teammate bots.
fn enforce_unique_ranked_team_tanks(
    state: &Arc<GatewayState>,
    room: &crate::protocol::RoomSummary,
) {
    if !is_ranked_room(room) {
        return;
    }
    let banned_i64 = crate::rank_draft::banned_tanks(room.room_id);
    let banned_u32: std::collections::HashSet<u32> = banned_i64
        .iter()
        .filter(|&&t| t > 0)
        .map(|&t| t as u32)
        .collect();
    let locked_ids: std::collections::HashSet<u64> = state
        .confirmed_tanks_of(room.room_id)
        .into_iter()
        .map(|id| id as u64)
        .collect();
    let supported_vec = supported_battle_tanks();
    let supported_set: std::collections::HashSet<i64> = supported_vec.iter().copied().collect();

    let mut used_by_camp: std::collections::HashMap<u8, std::collections::HashSet<u32>> =
        std::collections::HashMap::new();

    // Pass 1: Locked humans keep priority on their camp; Pass 2: Unlocked/timeout humans resolve conflicts.
    for want_locked in [true, false] {
        for p in &room.players {
            if locked_ids.contains(&p.player_id) != want_locked {
                continue;
            }
            let cur_tid = resolve_player_visual_ex(state.db.as_ref(), p.player_id, true).tank_id;
            let cur_tid = if cur_tid > 0 { cur_tid } else { DEFAULT_TANK_ID };
            let camp_used = used_by_camp.entry(p.camp).or_default();
            if !banned_u32.contains(&cur_tid) && !camp_used.contains(&cur_tid) {
                camp_used.insert(cur_tid);
                continue;
            }
            let mate_i64: std::collections::HashSet<i64> =
                camp_used.iter().map(|&t| t as i64).collect();
            let chosen = state
                .db
                .as_ref()
                .and_then(|db| db.load_garage_tanks(p.player_id).ok())
                .and_then(|g| {
                    let primary_uuid = g
                        .iter()
                        .find(|t| (t.ext_flag & 2) != 0)
                        .map(|t| t.uuid.clone())
                        .unwrap_or_default();
                    let recs: Vec<crate::ranked_queue::OwnedTankRecord> = g
                        .into_iter()
                        .map(|t| crate::ranked_queue::OwnedTankRecord {
                            uuid: t.uuid,
                            tank_id: t.tank_id as i64,
                            level: t.level as i32,
                            cont_type: t.container_type as i32,
                        })
                        .collect();
                    crate::ranked_queue::choose_timeout_tank(
                        &recs,
                        &primary_uuid,
                        &banned_i64,
                        &mate_i64,
                        &supported_set,
                    )
                    .map(|r| r.tank_id as u32)
                })
                .filter(|t| !banned_u32.contains(t) && !camp_used.contains(t))
                .or_else(|| {
                    crate::ranked_queue::loaner_timeout_tank(
                        &banned_i64,
                        &mate_i64,
                        &supported_vec,
                    )
                    .map(|t| t as u32)
                })
                .unwrap_or(cur_tid);
            pick_battle_tank(state, p.player_id, chosen);
            camp_used.insert(chosen);
        }
    }

    state
        .lobby
        .dedupe_ranked_bot_tanks(room.room_id, &banned_u32, &used_by_camp);
}

fn is_sotai_room(rm: &crate::protocol::RoomSummary) -> bool {
    rm.mode != 4
        && rm.mode != 9
        && rm.map_id != crate::world_boss_store::MAP as u32
        && crate::pve::resolve_pve_map(rm.map_id).is_err()
        && !rm.name.starts_with("Đấu Xếp Hạng")
        && !rm.name.starts_with("Đội Xếp Hạng")
}

fn sotai_rooms_excluding_sole_owner(state: &GatewayState, pid: u64) -> usize {
    state
        .lobby
        .list_rooms()
        .into_iter()
        .filter(|rm| {
            is_sotai_room(rm) && !(rm.players.len() == 1 && rm.players[0].player_id == pid)
        })
        .count()
}

/// Applies the creator's saved `/api/bots/save` setup to a freshly created room, like
/// `bot_setup.configure_room` in Python: authoritative map/mode/name from
/// `room_map_config`, plus up to `MAX_SOTAI_BOTS` bot for So Tài rooms.
fn apply_saved_bot_setup(
    state: &Arc<GatewayState>,
    host_id: u64,
) -> Option<crate::protocol::RoomSummary> {
    let db = state.db.as_ref()?;
    let setup = crate::bot_setup::load_setup(db, host_id);
    let mode = setup
        .get("mode")
        .and_then(|m| m.as_str())
        .unwrap_or("pk_robo");
    let mut room = if mode == "test_desert" {
        state
            .lobby
            .set_room_map_config(
                host_id,
                7,
                Some(2),
                Some("Phòng test tank - Việt Dã".to_string()),
            )
            .ok()?
    } else {
        let cfg = crate::lobby::room_map_config(mode).ok()?;
        state
            .lobby
            .set_room_map_config(host_id, cfg.map_id, Some(cfg.mode), Some(cfg.name))
            .ok()?
    };
    for (key, camp) in [("enemies", 2u8), ("allies", 1u8)] {
        if room.bots.len() >= MAX_SOTAI_BOTS {
            break;
        }
        if let Some(levels) = setup.get(key).and_then(|v| v.as_array()) {
            for lv in levels {
                if room.bots.len() >= MAX_SOTAI_BOTS {
                    break;
                }
                let level = lv.as_u64().unwrap_or(5).clamp(1, 6) as u8;
                match state.lobby.add_bot(host_id, camp, level) {
                    Ok(r) => room = r,
                    Err(_) => break,
                }
            }
        }
    }
    Some(room)
}

/// S1003 for this player: the room's engine clock while in a battle, wall clock otherwise.
fn battle_s1003(state: &Arc<GatewayState>, account_id: u32, scene_id: u32) -> Vec<u8> {
    let room = if scene_id != 0 && state.get_battle(scene_id as u64).is_some() {
        Some(scene_id as u64)
    } else {
        state
            .lobby
            .room_of_player(account_id as u64)
            .filter(|rid| state.get_battle(*rid).is_some())
    };
    match room.and_then(crate::engine::service::engine_now_ms) {
        Some(ms) if ms > 0 => sixcube::encode_s1003_tick_at(ms as u64),
        _ => sixcube::encode_s1003_tick(),
    }
}

fn engine_tx_for(
    state: &Arc<GatewayState>,
    account_id: u32,
    scene_id: u32,
) -> Option<tokio::sync::mpsc::Sender<crate::engine::service::EngineCmd>> {
    state
        .get_battle(scene_id as u64)
        .or_else(|| {
            state
                .lobby
                .room_of_player(account_id as u64)
                .and_then(|rid| state.get_battle(rid))
        })
        .and_then(|h| h.engine_tx.clone())
}

/// `multiplayer_battle.start(...)` on the new engine: members, geometry and the room task.
/// An AFK ban (`conduct`) keeps a player out of every match with other people; PvE and the World
/// Boss stay open. Returns the reply for a request that is not allowed.
fn refuse_while_banned(
    state: &Arc<GatewayState>,
    pid: u64,
    player_name: &str,
    frame: &sixcube::SixcubeFrame,
) -> Option<Vec<Vec<u8>>> {
    let mut r = BinReader::new(&frame.payload);
    let room = |id: u64| state.lobby.list_rooms().into_iter().find(|rm| rm.room_id == id);
    let mine = || state.lobby.room_of_player(pid).and_then(room);
    let mut request = serde_json::Value::Null;
    // The room this request is about, and whether everybody in it matters or only the sender.
    let (target, everyone) = match frame.msg_id {
        C_CREATE_ROOM if r.u8().unwrap_or(1) != 4 => (None, false),
        C_JOIN_ROOM => (room(r.u32().unwrap_or(0) as u64), false),
        C_START_MATCH => (mine(), true),
        C_ROOM_OP if r.u8().ok() == Some(ROOM_OP_READY) => (mine(), false),
        C_ROOMS_REQUEST => {
            request = serde_json::from_str(&r.string().ok()?).ok()?;
            let text = |key: &str| request.get(key).and_then(|v| v.as_str()).unwrap_or("");
            match text("action") {
                "join" => (text("code").parse().ok().and_then(room), false),
                "accept" => (
                    sixcube::room_of_invite(pid, text("invite_id")).and_then(room),
                    false,
                ),
                "ready" if request.get("ready").and_then(|v| v.as_bool()).unwrap_or(true) => {
                    (mine(), false)
                }
                "rank_team_create" => (None, false),
                "rank_queue" => (mine().filter(|rm| rm.mode == 9), true),
                _ => return None,
            }
        }
        _ => return None,
    };
    if target
        .as_ref()
        .map_or(false, |rm| crate::pve::resolve_pve_map(rm.map_id).is_ok())
    {
        return None;
    }
    let db = state.db.as_ref()?;
    let now_ms = sixcube::now_unix_ms() as i64;
    let own = crate::conduct::ban_remaining_ms(db, pid, now_ms);
    let message = if own > 0 {
        crate::conduct::banned_text(None, own)
    } else {
        let players = target.iter().filter(|_| everyone).flat_map(|rm| &rm.players);
        players
            .map(|p| (p, crate::conduct::ban_remaining_ms(db, p.player_id, now_ms)))
            .find(|(_, left)| *left > 0)
            .map(|(p, left)| crate::conduct::banned_text(Some(&p.player_name), left))?
    };
    let mut out = Vec::new();
    if frame.msg_id == C_ROOMS_REQUEST {
        let text = |key: &str| request.get(key).and_then(|v| v.as_str()).unwrap_or("");
        let cur = mine();
        let (vis, online) = build_room_context(state, cur.as_ref(), pid, player_name);
        out.push(sixcube::encode_s60007_rooms_error(
            text("action"),
            text("request_id"),
            "afk_banned",
            &message,
            cur.as_ref(),
            &vis,
            &online,
        ));
    } else {
        let tip = crate::account_ops::tip_packet(frame.msg_id as u32, &message);
        out.extend(sixcube::encode_sixcube_frame(tip.mid, &tip.body).ok());
    }
    if own > 0 {
        out.push(crate::conduct::Notice::banned(own).frame());
    }
    Some(out)
}

fn start_engine_match(
    state: &Arc<GatewayState>,
    room: &crate::protocol::RoomSummary,
    vis: &std::collections::HashMap<u64, sixcube::PlayerVisual>,
    map_id: u32,
    on_finish: Arc<dyn Fn(u64) + Send + Sync>,
) -> Option<crate::engine::handle::BattleHandle> {
    use crate::engine::{arena::Info, geometry::BattleMap, service};
    let db = state.db.as_ref()?;
    let pve_resolved = crate::pve::resolve_pve_map(map_id).ok();
    let canonical_map_id = pve_resolved.map(|(m, _)| m).unwrap_or(map_id);
    let pve_difficulty = pve_resolved.map(|(_, d)| d).unwrap_or(0);
    let geometry = db
        .with_conn(|c| {
            if !crate::engine::data::is_ready() {
                crate::engine::data::init(c)?;
            }
            Ok(BattleMap::load(c, canonical_map_id as i64))
        })
        .ok()
        .flatten()?;
    let mut members = Vec::new();
    let mut next_object = 2u32;
    let mut humans: Vec<&crate::protocol::RoomPlayerSummary> = room
        .players
        .iter()
        .filter(|p| p.player_id == room.host_id)
        .collect();
    humans.extend(room.players.iter().filter(|p| p.player_id != room.host_id));
    for p in humans {
        let v = vis.get(&p.player_id).cloned().unwrap_or_default();
        let object_id = if p.player_id == room.host_id {
            1
        } else {
            next_object += 1;
            next_object - 1
        };
        let tank_id = if v.tank_id > 0 {
            v.tank_id
        } else {
            DEFAULT_TANK_ID
        };
        let mut info = crate::player_loadout::load_player_info(
            db,
            p.player_id,
            &p.player_name,
            tank_id,
            v.tank_level as u32,
            v.external_id,
            v.halo_id,
        );
        // Xóa bỏ toàn bộ chỉ số cộng thêm từ Quân hàm trong trận (chỉ giữ danh hiệu hiển thị).
        info.extra.insert("military_star".into(), serde_json::json!(0));
        info.extra.remove("military");
        if map_id == crate::world_boss_store::MAP as u32 {
            let char_uuid = db
                .with_conn(|c| {
                    Ok(c.query_row(
                        "SELECT uuid FROM characters WHERE profile_id=?1",
                        [p.player_id as i64],
                        |r| r.get::<_, String>(0),
                    )
                    .ok())
                })
                .ok()
                .flatten()
                .unwrap_or_else(|| format!("profile-{}", p.player_id));
            info.extra
                .insert("char_uuid".into(), serde_json::json!(char_uuid));
        }
        if pve_resolved.is_some() {
            info.extra.insert(
                "pve_requested_map_id".into(),
                serde_json::json!(map_id as i64),
            );
            info.extra
                .insert("pve_difficulty".into(), serde_json::json!(pve_difficulty));
            info.extra
                .insert("pve_reward_version".into(), serde_json::json!(3));
            let second_pet_reward = map_id == 201
                && db
                    .with_conn(|c| {
                        let key = crate::py_storage::setting_key(p.player_id, "pve_progress");
                        let value = c
                            .query_row("SELECT value FROM settings WHERE name=?1", [key], |r| {
                                r.get::<_, String>(0)
                            })
                            .ok()
                            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                            .unwrap_or_default();
                        Ok(!value
                            .get("second_pet_earned")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false))
                    })
                    .unwrap_or(true);
            info.extra.insert(
                "pve_second_pet_reward".into(),
                serde_json::json!(second_pet_reward),
            );
            info.extra
                .insert("pve_tactics_version".into(), serde_json::json!(1));
            info.extra
                .insert("pve_boss_tactics_version".into(), serde_json::json!(1));
            info.extra
                .insert("pve_mob_tactics_version".into(), serde_json::json!(1));
            if let Some(bt) = crate::boosters::active_battle_build(db, p.player_id) {
                info.extra
                    .insert("booster_item_id".into(), serde_json::json!(bt.template_id));
                info.extra
                    .insert("booster_hp".into(), serde_json::json!(bt.hp));
                info.extra
                    .insert("booster_attack".into(), serde_json::json!(bt.attack));
                info.extra
                    .insert("booster_armor".into(), serde_json::json!(bt.armor));
                info.extra.insert(
                    "booster_penetration".into(),
                    serde_json::json!(bt.penetration),
                );
                info.extra
                    .insert("booster_score".into(), serde_json::json!(bt.score));
                info.extra
                    .insert("booster_level".into(), serde_json::json!(bt.level));
                info.extra
                    .insert("booster_rank".into(), serde_json::json!(bt.rank));
            }
        }
        members.push(service::Member {
            profile: p.player_id,
            object_id,
            camp: if pve_resolved.is_some() { 1 } else { p.camp },
            info,
            human: true,
        });
    }
    // Sync latest Admin Tank Balance (Buff/Nerf) overrides into the live engine cache.
    crate::tank_balance::sync_live_from_db(db);
    let bot_setup = crate::bot_setup::load_setup(db, room.host_id);
    // Use ONE unified AI policy across BOTH camps so neither side gets smarter AI than the other.
    let shared_ai_policy = bot_setup
        .get("bot_ai")
        .and_then(|v| v.as_str())
        .unwrap_or("legacy")
        .to_string();
    // Spawn every bot with PURE base LV.5 tank stats (no synthetic crystals, military, guild, or strengthen)
    // so bots never have inflated HP/ATK/Armor beyond a base LV.5 tank.
    for b in &room.bots {
        let object_id = next_object;
        next_object += 1;
        let bot_lv = 5u8;
        let mut info = Info {
            acct_id: b.bot_id as u32,
            name: b.name.clone(),
            tank_id: b.tank_id as i64,
            tank_level: bot_lv as i64,
            tank_strength: 0,
            human: false,
            in_room: true,
            ..Default::default()
        };
        info.extra.insert(
            "ai_policy".into(),
            serde_json::json!(shared_ai_policy.as_str()),
        );
        members.push(service::Member {
            profile: b.bot_id,
            object_id,
            camp: b.camp,
            info,
            human: false,
        });
    }
    let (out_tx, _) = tokio::sync::broadcast::channel::<ServerMessage>(1024);
    let wrapped_finish: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |rid| {
        crate::surrender::unregister_engine_room(rid);
        on_finish(rid);
    });
    let ranked = room.mode == 9 || is_ranked_battle_room(room.room_id);
    if ranked {
        crate::surrender::lock_ranked_room(room.room_id);
    }
    let tx = service::spawn_match_with_db(
        room.room_id,
        map_id as i64,
        geometry,
        members,
        state.db.clone(),
        ranked,
        out_tx.clone(),
        Some(wrapped_finish),
    );
    crate::surrender::register_engine_room(room.room_id, tx.clone());
    Some(crate::engine::handle::BattleHandle::engine(
        room.room_id,
        out_tx,
        tx,
    ))
}

#[cfg(test)]
mod ranked_return_tests {
    use super::*;
    use crate::config::ServerConfig;
    use crate::ranked_queue::QueueEntry;

    fn make_entry(
        pid: u64,
        name: &str,
        party_id: Option<u64>,
        party_host_id: Option<u64>,
        party_name: Option<&str>,
    ) -> QueueEntry {
        QueueEntry {
            account_id: pid,
            name: name.to_string(),
            avatar_id: 1,
            rating: Some(1200),
            joined_at_ms: 1000,
            immediate: true,
            auto_accept: false,
            party_id,
            party_host_id,
            party_name: party_name.map(|s| s.to_string()),
        }
    }

    #[test]
    fn ranked_party_post_match_preserves_all_members_and_original_host() {
        let state = GatewayState::with_system_clock(ServerConfig::default());
        // Register online peers (Host=9101, Member1=9102, Member2=9103, Solo=9104)
        let (tx1, _rx1) = tokio::sync::mpsc::unbounded_channel();
        let (tx2, _rx2) = tokio::sync::mpsc::unbounded_channel();
        let (tx3, _rx3) = tokio::sync::mpsc::unbounded_channel();
        let (tx4, _rx4) = tokio::sync::mpsc::unbounded_channel();
        state.register_peer(9101, "HostA".into(), tx1);
        state.register_peer(9102, "MemB".into(), tx2);
        state.register_peer(9103, "MemC".into(), tx3);
        state.register_peer(9104, "SoloD".into(), tx4);

        // --- Case 1: Host clicks Về phòng FIRST, then MemB & MemC click Về phòng; SoloD returns to lobby ---
        let b1 = state
            .lobby
            .create_room(9101, "HostA".into(), "Đấu Xếp Hạng · Map 37".into(), Some(10))
            .unwrap();
        let _ = state.lobby.join_room(b1.room_id, 9102, "MemB".into()).unwrap();
        let _ = state.lobby.join_room(b1.room_id, 9103, "MemC".into()).unwrap();
        let _ = state.lobby.join_room(b1.room_id, 9104, "SoloD".into()).unwrap();
        let _ = state.lobby.set_room_map_config(9101, 37, Some(9), None);
        let _ = state.lobby.finish_battle(b1.room_id);

        let mut players = std::collections::HashMap::new();
        players.insert(9101, make_entry(9101, "HostA", Some(5001), Some(9101), Some("Đội Xếp Hạng · HostA")));
        players.insert(9102, make_entry(9102, "MemB", Some(5001), Some(9101), Some("Đội Xếp Hạng · HostA")));
        players.insert(9103, make_entry(9103, "MemC", Some(5001), Some(9101), Some("Đội Xếp Hạng · HostA")));
        players.insert(9104, make_entry(9104, "SoloD", None, None, None));
        record_ranked_post_match_groups(b1.room_id, &players);

        // Host returns first -> restored room immediately holds all 3 party members with HostA as host
        assert_eq!(take_pending_ranked_battle_room(9101), Some(b1.room_id));
        let r_host = restore_ranked_post_match_room(&state, b1.room_id, 9101, "HostA")
            .expect("host must return to team room");
        assert_eq!(r_host.mode, 9);
        assert_eq!(r_host.max_players, 5);
        assert_eq!(r_host.host_id, 9101);
        assert_eq!(r_host.players.len(), 3);
        assert!(is_player_in_postmatch(9102));
        assert!(is_player_in_postmatch(9103));
        assert!(!is_player_in_postmatch(9101));

        // MemB returns -> lands in the EXACT SAME room with HostA still as host
        assert_eq!(take_pending_ranked_battle_room(9102), Some(b1.room_id));
        assert!(!is_player_in_postmatch(9102));
        let r_b = restore_ranked_post_match_room(&state, b1.room_id, 9102, "MemB")
            .expect("member B must stay in team room");
        assert_eq!(r_b.room_id, r_host.room_id);
        assert_eq!(r_b.host_id, 9101);
        assert_eq!(r_b.players.len(), 3);

        // MemC returns -> same room, all 3 intact
        assert_eq!(take_pending_ranked_battle_room(9103), Some(b1.room_id));
        let r_c = restore_ranked_post_match_room(&state, b1.room_id, 9103, "MemC")
            .expect("member C must stay in team room");
        assert_eq!(r_c.room_id, r_host.room_id);
        assert_eq!(r_c.host_id, 9101);
        assert_eq!(r_c.players.len(), 3);

        // SoloD returns -> None (clean Ranked lobby, no room)
        assert_eq!(take_pending_ranked_battle_room(9104), Some(b1.room_id));
        let r_solo = restore_ranked_post_match_room(&state, b1.room_id, 9104, "SoloD");
        assert!(r_solo.is_none(), "solo player must return to lobby");
        assert_eq!(state.lobby.room_of_player(9104), None);

        // Clean up rooms from Case 1
        let _ = state.lobby.leave_room(9101);
        let _ = state.lobby.leave_room(9102);
        let _ = state.lobby.leave_room(9103);

        // --- Case 2: Member clicks Về phòng BEFORE Host -> original HostA is STILL preserved as host! ---
        let b2 = state
            .lobby
            .create_room(9102, "MemB".into(), "Đấu Xếp Hạng · Map 4".into(), Some(10))
            .unwrap();
        let _ = state.lobby.join_room(b2.room_id, 9101, "HostA".into()).unwrap();
        let _ = state.lobby.set_room_map_config(9102, 4, Some(9), None);
        let _ = state.lobby.finish_battle(b2.room_id);

        let mut players2 = std::collections::HashMap::new();
        players2.insert(9101, make_entry(9101, "HostA", Some(5002), Some(9101), Some("Đội Xếp Hạng · HostA")));
        players2.insert(9102, make_entry(9102, "MemB", Some(5002), Some(9101), Some("Đội Xếp Hạng · HostA")));
        record_ranked_post_match_groups(b2.room_id, &players2);

        // MemB returns FIRST
        assert_eq!(take_pending_ranked_battle_room(9102), Some(b2.room_id));
        let r2_b = restore_ranked_post_match_room(&state, b2.room_id, 9102, "MemB")
            .expect("member B returning first must restore team room");
        assert_eq!(r2_b.host_id, 9101, "original host must be preserved even when member exits first");
        assert_eq!(r2_b.players.len(), 2);
        assert!(is_player_in_postmatch(9101));

        // HostA returns SECOND -> lands in same room as host
        assert_eq!(take_pending_ranked_battle_room(9101), Some(b2.room_id));
        let r2_a = restore_ranked_post_match_room(&state, b2.room_id, 9101, "HostA")
            .expect("host returning second must join same room");
        assert_eq!(r2_a.room_id, r2_b.room_id);
        assert_eq!(r2_a.host_id, 9101);
        assert_eq!(r2_a.players.len(), 2);
    }

    #[test]
    fn waiting_room_primary_tank_not_overridden_by_stale_pick() {
        let db = crate::db::DbStore::open(":memory:").expect("in-memory db");
        let auth = db.register("sync_primary_u", "pw123").expect("register");
        let pid = auth.profile_id;
        // Seed a second ported tank (Thach Sanh 10000063, Săn Ma skin 10631) alongside starter Iron Man
        let ts_uuid = "tank-10000063-test";
        db.with_conn(|c| {
            c.execute(
                "INSERT INTO garage(profile_id, ordinal, uuid, tank_id, data) VALUES(?1, 99, ?2, ?3, ?4)",
                rusqlite::params![
                    pid as i64,
                    ts_uuid,
                    10000063i64,
                    serde_json::json!({
                        "uuid": ts_uuid,
                        "tank_id": 10000063u32,
                        "level": 1u32,
                        "ext_flag": 0u32,
                        "external_id": 10631u32,
                        "halo_id": 0u32
                    })
                    .to_string()
                ],
            )
            .map_err(|e| e.to_string())?;
            Ok(())
        })
        .expect("seed second tank");

        db.set_primary_tank(pid, ts_uuid).expect("set primary");

        // Simulate stale Pick Tank choice left over from an earlier PK match
        selected_battle_tanks().lock().unwrap().insert(pid, 10000001);

        // Waiting room / Garage primary resolution MUST ignore stale Pick Tank and return Thach Sanh + Săn Ma skin
        let primary_vis = resolve_player_primary_visual(Some(&db), pid);
        assert_eq!(primary_vis.tank_id, 10000063);
        assert_eq!(primary_vis.external_id, 10631);

        // Clearing stale pick (as done on C_PRIMARY_TANK / PvE start / battle end) makes battle visual match too
        clear_selected_battle_tank(pid);
        let battle_vis = resolve_player_visual(Some(&db), pid);
        assert_eq!(battle_vis.tank_id, 10000063);
        assert_eq!(battle_vis.external_id, 10631);
    }

    #[test]
    fn sotai_room_cap_and_bot_cap_do_not_count_pve_or_ranked() {
        let state = GatewayState::with_system_clock(ServerConfig::default());
        // Seed 1 PvE room + 1 Ranked room -> must NOT count toward MAX_SOTAI_ROOMS (10)
        let _ = state.lobby.create_room(8001, "PvE1".into(), "Phó bản".into(), Some(3)).unwrap();
        let pve_rm = state.lobby.set_room_map_config(8001, 201, Some(4), None).unwrap();
        assert!(!is_sotai_room(&pve_rm));

        let _ = state.lobby.create_room(8002, "Rank1".into(), "Đội Xếp Hạng · Rank1".into(), Some(5)).unwrap();
        let rank_rm = state.lobby.set_room_map_config(8002, 37, Some(9), None).unwrap();
        assert!(!is_sotai_room(&rank_rm));

        // Create 10 So Tài rooms -> all 10 count
        for i in 0..MAX_SOTAI_ROOMS {
            let uid = 8100 + i as u64;
            let rm = state
                .lobby
                .create_room(uid, format!("P{}", i), format!("So Tai {}", i), Some(10))
                .unwrap();
            assert!(is_sotai_room(&rm));
        }
        assert_eq!(sotai_rooms_excluding_sole_owner(&state, 9999), MAX_SOTAI_ROOMS);
        // Existing sole owner recreating their own room is not blocked by their own room slot
        assert_eq!(sotai_rooms_excluding_sole_owner(&state, 8100), MAX_SOTAI_ROOMS - 1);
    }

    #[test]
    fn ranked_team_forbids_duplicate_tanks_for_humans_and_bots() {
        let state = GatewayState::with_system_clock(ServerConfig::default());
        let rm0 = state
            .lobby
            .create_room(9501, "R1".into(), "XH".into(), Some(10))
            .unwrap();
        let _ = state
            .lobby
            .set_room_map_config(9501, 37, Some(9), None)
            .unwrap();
        let _ = state.lobby.join_room(rm0.room_id, 9502, "R2".into()).unwrap();
        let _ = state.lobby.join_room(rm0.room_id, 9503, "R3".into()).unwrap();
        let _ = state.lobby.switch_camp(9501, Some(1));
        let _ = state.lobby.switch_camp(9502, Some(1));
        let _ = state.lobby.switch_camp(9503, Some(2));
        // Add bots on both camps to verify bot deduplication as well
        let _ = state.lobby.add_bot(9501, 1, 5);
        let _ = state.lobby.add_bot(9501, 1, 5);
        let _ = state.lobby.add_bot(9501, 2, 5);
        let rm = state
            .lobby
            .list_rooms()
            .into_iter()
            .find(|r| r.room_id == rm0.room_id)
            .unwrap();
        assert!(is_ranked_room(&rm));

        // Player 1 (Camp 1) picks & locks Iron Man (10000001)
        selected_battle_tanks().lock().unwrap().insert(9501, 10000001);
        let _ = state.mark_tank_confirmed(&rm, 9501);

        // Teammate Player 2 (Camp 1) sees 10000001 as taken!
        let p2_taken = ranked_teammate_locked_tanks(&state, &rm, 9502);
        assert!(
            p2_taken.contains(&10000001),
            "teammate on Camp 1 must see Iron Man as already locked"
        );
        // Enemy Player 3 (Camp 2) does NOT see Camp 1's lock as taken (mirror match across teams allowed)
        let p3_taken = ranked_teammate_locked_tanks(&state, &rm, 9503);
        assert!(
            !p3_taken.contains(&10000001),
            "enemy on Camp 2 must still be allowed to pick Iron Man"
        );

        // Even if unlocked Player 2 still holds duplicate 10000001 at launch timeout,
        // enforce_unique_ranked_team_tanks must reassign Player 2 and deduplicate all bots per camp!
        selected_battle_tanks().lock().unwrap().insert(9502, 10000001);
        selected_battle_tanks().lock().unwrap().insert(9503, 10000001);
        enforce_unique_ranked_team_tanks(&state, &rm);

        let rm_after = state
            .lobby
            .list_rooms()
            .into_iter()
            .find(|r| r.room_id == rm0.room_id)
            .unwrap();
        let p1_tid = *selected_battle_tanks().lock().unwrap().get(&9501).unwrap();
        let p2_tid = *selected_battle_tanks().lock().unwrap().get(&9502).unwrap();
        let p3_tid = *selected_battle_tanks().lock().unwrap().get(&9503).unwrap();
        assert_eq!(p1_tid, 10000001);
        assert_ne!(p2_tid, 10000001, "Camp 1 Player 2 must be reassigned off duplicate tank");
        assert_eq!(p3_tid, 10000001, "Camp 2 Player 3 may keep Iron Man");

        for camp in [1u8, 2u8] {
            let mut seen = std::collections::HashSet::new();
            for p in rm_after.players.iter().filter(|p| p.camp == camp) {
                let tid = *selected_battle_tanks().lock().unwrap().get(&p.player_id).unwrap();
                assert!(seen.insert(tid), "duplicate human tank {tid} on camp {camp}");
            }
            for b in rm_after.bots.iter().filter(|b| b.camp == camp) {
                assert!(seen.insert(b.tank_id), "duplicate bot tank {} on camp {camp}", b.tank_id);
            }
        }
        clear_selected_battle_tanks_for_room(&rm_after);
    }
}
