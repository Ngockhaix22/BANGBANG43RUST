use bangbang_rust_backend::config::ServerConfig;
use bangbang_rust_backend::engine::handle::{spawn_gateway_battle_loop, PlayerInputCommand};
use bangbang_rust_backend::gateway::start_gateway;
use bangbang_rust_backend::lobby::{LobbyManager, ManualClock};
use bangbang_rust_backend::protocol::{decode_frame, encode_frame, ClientMessage, ServerMessage};
use bangbang_rust_backend::telemetry::Telemetry;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::watch;

async fn send_client_msg(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    msg: &ClientMessage,
) -> Result<(), String> {
    let frame = encode_frame(msg)?;
    writer
        .write_all(frame.as_bytes())
        .await
        .map_err(|e| e.to_string())
}

async fn recv_server_msg(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
) -> Result<ServerMessage, String> {
    let mut line = String::new();
    let n = reader
        .read_line(&mut line)
        .await
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("EOF".to_string());
    }
    decode_frame(&line)
}

#[tokio::test(start_paused = true)]
async fn test_simulated_clock_fixed_tick_50hz_and_40hz() {
    // 1. Verify 50 Hz (20ms/tick) over 1 simulated second -> 50 ticks
    let telemetry_50 = Arc::new(Telemetry::new());
    let (handle_50, join_50) =
        spawn_gateway_battle_loop(1, vec![1, 2], 50, telemetry_50.clone(), None);
    let mut rx_50 = handle_50.subscribe();

    // Let the spawned task initialize its interval
    tokio::task::yield_now().await;

    // Send a player input
    handle_50
        .input_tx
        .send(PlayerInputCommand {
            player_id: 1,
            seq: 1,
            move_x: 1.0,
            move_y: 0.0,
            aim_angle: 0.0,
            fire: true,
            skill_slot: None,
            target_id: None,
            ..Default::default()
        })
        .await
        .unwrap();

    // Advance virtual clock step-by-step for 1 second (50 * 20ms)
    let mut received_50 = 0u64;
    for _ in 0..50 {
        tokio::time::advance(Duration::from_millis(20)).await;
        tokio::task::yield_now().await;
        if let Ok(ServerMessage::BattleSnapshot { .. }) = rx_50.try_recv() {
            received_50 += 1;
        }
    }

    handle_50.stop();
    let total_ticks_50 = join_50.await.unwrap();
    assert_eq!(total_ticks_50, 50, "50 Hz should execute 50 ticks in 1s");
    assert_eq!(received_50, 50);
    assert_eq!(telemetry_50.snapshot().total_ticks, 50);
    assert_eq!(telemetry_50.snapshot().active_battles, 0);

    // 2. Verify 40 Hz (25ms/tick) over 1 simulated second -> 40 ticks
    let telemetry_40 = Arc::new(Telemetry::new());
    let (handle_40, join_40) =
        spawn_gateway_battle_loop(2, vec![10, 11], 40, telemetry_40.clone(), None);

    tokio::task::yield_now().await;
    for _ in 0..40 {
        tokio::time::advance(Duration::from_millis(25)).await;
        tokio::task::yield_now().await;
    }

    handle_40.stop();
    let total_ticks_40 = join_40.await.unwrap();
    assert_eq!(total_ticks_40, 40, "40 Hz should execute 40 ticks in 1s");
    assert_eq!(telemetry_40.snapshot().total_ticks, 40);
}

#[tokio::test(start_paused = true)]
async fn test_simulated_clock_lobby_reaper_cleans_hanging_rooms() {
    let clock = Arc::new(ManualClock::new(0));
    let telemetry = Arc::new(Telemetry::new());
    let lobby = Arc::new(LobbyManager::new(
        clock.clone(),
        Duration::from_secs(30),
        20,
        4,
        telemetry.clone(),
    ));

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let reaper = lobby.spawn_reaper(Duration::from_secs(5), shutdown_rx);

    let r1 = lobby
        .create_room(1, "p1".into(), "HangingRoom".into(), Some(2))
        .unwrap();
    let r2 = lobby
        .create_room(2, "p2".into(), "ActiveRoom".into(), Some(2))
        .unwrap();
    assert_eq!(lobby.list_rooms().len(), 2);

    // Advance 20s: refresh r2 activity, leave r1 untouched
    clock.advance(Duration::from_secs(20));
    lobby.set_ready(2, true).unwrap();
    tokio::time::advance(Duration::from_secs(20)).await;
    tokio::task::yield_now().await;
    assert_eq!(lobby.list_rooms().len(), 2);

    // Advance another 15s: r1 has been idle 35s (>= 30s TTL), r2 idle 15s
    clock.advance(Duration::from_secs(15));
    tokio::time::advance(Duration::from_secs(15)).await;
    tokio::task::yield_now().await;

    let rooms = lobby.list_rooms();
    assert_eq!(rooms.len(), 1);
    assert_eq!(rooms[0].room_id, r2.room_id);
    assert_ne!(rooms[0].room_id, r1.room_id);
    assert_eq!(telemetry.snapshot().expired_rooms_reaped, 1);

    let _ = shutdown_tx.send(true);
    let _ = reaper.await;
}

#[tokio::test]
async fn test_local_gateway_full_lifecycle_and_disconnect_cleanup() {
    let mut cfg = ServerConfig::default();
    cfg.bind_addr = "127.0.0.1:0".to_string(); // Ephemeral local port for isolated test
    cfg.tick_hz = 50;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let gw = start_gateway(cfg, shutdown_rx).await.unwrap();
    let addr = gw.local_addr;

    // Client 1 (Host)
    let c1 = TcpStream::connect(addr).await.unwrap();
    let (r1, mut w1) = c1.into_split();
    let mut r1 = BufReader::new(r1);

    send_client_msg(
        &mut w1,
        &ClientMessage::Hello {
            player_name: "Alpha".into(),
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        recv_server_msg(&mut r1).await.unwrap(),
        ServerMessage::Welcome { .. }
    ));

    send_client_msg(
        &mut w1,
        &ClientMessage::Ping {
            seq: 1,
            client_ts_ms: 12345,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        recv_server_msg(&mut r1).await.unwrap(),
        ServerMessage::Pong {
            seq: 1,
            client_ts_ms: 12345
        }
    );

    send_client_msg(
        &mut w1,
        &ClientMessage::CreateRoom {
            name: "LocalTestRoom".into(),
            max_players: Some(2),
        },
    )
    .await
    .unwrap();
    let room_id = match recv_server_msg(&mut r1).await.unwrap() {
        ServerMessage::RoomState { room } => room.room_id,
        other => panic!("expected RoomState, got {:?}", other),
    };

    // Client 2 (Guest)
    let c2 = TcpStream::connect(addr).await.unwrap();
    let (r2, mut w2) = c2.into_split();
    let mut r2 = BufReader::new(r2);

    send_client_msg(
        &mut w2,
        &ClientMessage::Hello {
            player_name: "Beta".into(),
        },
    )
    .await
    .unwrap();
    let _ = recv_server_msg(&mut r2).await.unwrap();

    send_client_msg(&mut w2, &ClientMessage::ListRooms)
        .await
        .unwrap();
    match recv_server_msg(&mut r2).await.unwrap() {
        ServerMessage::RoomList { rooms } => assert_eq!(rooms.len(), 1),
        other => panic!("expected RoomList, got {:?}", other),
    }

    send_client_msg(&mut w2, &ClientMessage::JoinRoom { room_id })
        .await
        .unwrap();
    let _ = recv_server_msg(&mut r2).await.unwrap();

    // Both ready
    send_client_msg(&mut w1, &ClientMessage::SetReady { ready: true })
        .await
        .unwrap();
    let _ = recv_server_msg(&mut r1).await.unwrap();

    send_client_msg(&mut w2, &ClientMessage::SetReady { ready: true })
        .await
        .unwrap();
    let _ = recv_server_msg(&mut r2).await.unwrap();

    // Start battle
    send_client_msg(&mut w1, &ClientMessage::StartBattle)
        .await
        .unwrap();
    match recv_server_msg(&mut r1).await.unwrap() {
        ServerMessage::BattleStarted {
            room_id: started_id,
            tick_hz,
        } => {
            assert_eq!(started_id, room_id);
            assert_eq!(tick_hz, 50);
        }
        other => panic!("expected BattleStarted, got {:?}", other),
    }

    // Send input from both clients and verify snapshot received
    send_client_msg(
        &mut w1,
        &ClientMessage::BattleInput {
            seq: 1,
            move_x: 1.0,
            move_y: 0.0,
            aim_angle: 0.5,
            fire: true,
            skill_slot: None,
            target_id: None,
        },
    )
    .await
    .unwrap();
    send_client_msg(
        &mut w2,
        &ClientMessage::BattleInput {
            seq: 1,
            move_x: -1.0,
            move_y: 0.0,
            aim_angle: 3.14,
            fire: false,
            skill_slot: None,
            target_id: None,
        },
    )
    .await
    .unwrap();

    // Wait for at least one BattleSnapshot on both clients
    let snap1 = tokio::time::timeout(Duration::from_secs(1), recv_server_msg(&mut r1))
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(snap1, ServerMessage::BattleSnapshot { .. }));

    let snap2 = tokio::time::timeout(Duration::from_secs(1), recv_server_msg(&mut r2))
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(snap2, ServerMessage::BattleSnapshot { .. }));

    // Drop both connections and verify cleanup
    drop(w1);
    drop(r1);
    drop(w2);
    drop(r2);

    tokio::time::sleep(Duration::from_millis(80)).await;
    let snap = gw.state.telemetry.snapshot();
    assert_eq!(snap.active_connections, 0);
    assert_eq!(snap.active_rooms, 0);
    assert_eq!(snap.active_battles, 0);
    assert!(snap.total_ticks >= 1);

    let _ = shutdown_tx.send(true);
    let _ = gw.server_task.await;
}

#[tokio::test]
async fn test_local_gateway_multi_connection_load_simulation() {
    let mut cfg = ServerConfig::default();
    cfg.bind_addr = "127.0.0.1:0".to_string();
    cfg.tick_hz = 50;
    cfg.max_players_per_room = 4;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let gw = start_gateway(cfg, shutdown_rx).await.unwrap();
    let addr = gw.local_addr;

    let num_rooms = 6usize;
    let players_per_room = 4usize; // 24 concurrent simulated connections

    let mut tasks = Vec::with_capacity(num_rooms);
    for r in 0..num_rooms {
        tasks.push(tokio::spawn(async move {
            let host = TcpStream::connect(addr).await.unwrap();
            let (hr, mut hw) = host.into_split();
            let mut hreader = BufReader::new(hr);

            send_client_msg(
                &mut hw,
                &ClientMessage::Hello {
                    player_name: format!("h{}", r),
                },
            )
            .await
            .unwrap();
            let _ = recv_server_msg(&mut hreader).await.unwrap();

            send_client_msg(
                &mut hw,
                &ClientMessage::CreateRoom {
                    name: format!("LoadRoom-{}", r),
                    max_players: Some(players_per_room),
                },
            )
            .await
            .unwrap();
            let room_id = match recv_server_msg(&mut hreader).await.unwrap() {
                ServerMessage::RoomState { room } => room.room_id,
                other => panic!("expected RoomState, got {:?}", other),
            };
            send_client_msg(&mut hw, &ClientMessage::SetReady { ready: true })
                .await
                .unwrap();
            let _ = recv_server_msg(&mut hreader).await.unwrap();

            let mut clients = vec![(hreader, hw)];
            for g in 1..players_per_room {
                let s = TcpStream::connect(addr).await.unwrap();
                let (gr, mut gw_w) = s.into_split();
                let mut greader = BufReader::new(gr);
                send_client_msg(
                    &mut gw_w,
                    &ClientMessage::Hello {
                        player_name: format!("g{}_{}", r, g),
                    },
                )
                .await
                .unwrap();
                let _ = recv_server_msg(&mut greader).await.unwrap();
                send_client_msg(&mut gw_w, &ClientMessage::JoinRoom { room_id })
                    .await
                    .unwrap();
                let _ = recv_server_msg(&mut greader).await.unwrap();
                send_client_msg(&mut gw_w, &ClientMessage::SetReady { ready: true })
                    .await
                    .unwrap();
                let _ = recv_server_msg(&mut greader).await.unwrap();
                clients.push((greader, gw_w));
            }

            // Host starts battle
            send_client_msg(&mut clients[0].1, &ClientMessage::StartBattle)
                .await
                .unwrap();
            let _ = recv_server_msg(&mut clients[0].0).await.unwrap();

            // Each client sends 15 inputs at 50 Hz (300ms) and reads snapshots
            let mut client_tasks = Vec::with_capacity(clients.len());
            for (mut cr, mut cw) in clients {
                client_tasks.push(tokio::spawn(async move {
                    let mut snaps = 0u64;
                    let mut ticker = tokio::time::interval(Duration::from_millis(20));
                    for seq in 1..=15u32 {
                        ticker.tick().await;
                        let _ = send_client_msg(
                            &mut cw,
                            &ClientMessage::BattleInput {
                                seq,
                                move_x: 0.5,
                                move_y: -0.5,
                                aim_angle: 1.0,
                                fire: seq % 5 == 0,
                                skill_slot: None,
                                target_id: None,
                            },
                        )
                        .await;
                        if let Ok(Ok(ServerMessage::BattleSnapshot { .. })) = tokio::time::timeout(
                            Duration::from_millis(40),
                            recv_server_msg(&mut cr),
                        )
                        .await
                        {
                            snaps += 1;
                        }
                    }
                    snaps
                }));
            }

            let mut total_snaps = 0u64;
            for ct in client_tasks {
                total_snaps += ct.await.unwrap();
            }
            total_snaps
        }));
    }

    let mut grand_total_snaps = 0u64;
    for t in tasks {
        grand_total_snaps += t.await.unwrap();
    }

    tokio::time::sleep(Duration::from_millis(100)).await;
    let snap = gw.state.telemetry.snapshot();

    assert_eq!(
        snap.total_connections,
        (num_rooms * players_per_room) as u64
    );
    assert_eq!(snap.active_connections, 0);
    assert_eq!(snap.active_rooms, 0);
    assert_eq!(snap.active_battles, 0);
    assert!(grand_total_snaps >= (num_rooms * players_per_room) as u64);
    assert!(snap.total_ticks >= (num_rooms * 10) as u64);
    assert_eq!(
        snap.tick_overruns, 0,
        "expected zero tick overruns at 50 Hz"
    );

    let _ = shutdown_tx.send(true);
    let _ = gw.server_task.await;
}
