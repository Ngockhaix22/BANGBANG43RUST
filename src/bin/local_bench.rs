use bangbang_rust_backend::config::ServerConfig;
use bangbang_rust_backend::gateway::start_gateway;
use bangbang_rust_backend::protocol::{decode_frame, encode_frame, ClientMessage, ServerMessage};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::watch;

#[cfg(windows)]
mod win_cpu {
    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    impl FileTime {
        fn to_micros(self) -> u64 {
            let ticks_100ns =
                ((self.dw_high_date_time as u64) << 32) | (self.dw_low_date_time as u64);
            ticks_100ns / 10
        }
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(
            h_process: isize,
            lp_creation_time: *mut FileTime,
            lp_exit_time: *mut FileTime,
            lp_kernel_time: *mut FileTime,
            lp_user_time: *mut FileTime,
        ) -> i32;
    }

    /// Returns `(kernel_us, user_us)` for the current process.
    pub fn process_cpu_micros() -> Option<(u64, u64)> {
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        let ok = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        if ok != 0 {
            Some((kernel.to_micros(), user.to_micros()))
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
mod win_cpu {
    pub fn process_cpu_micros() -> Option<(u64, u64)> {
        None
    }
}

async fn send(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    msg: &ClientMessage,
) -> Result<(), String> {
    let frame = encode_frame(msg)?;
    writer
        .write_all(frame.as_bytes())
        .await
        .map_err(|e| format!("write error: {}", e))
}

async fn recv(
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
) -> Result<ServerMessage, String> {
    let mut line = String::new();
    let n = reader
        .read_line(&mut line)
        .await
        .map_err(|e| format!("read error: {}", e))?;
    if n == 0 {
        return Err("connection closed".to_string());
    }
    decode_frame(&line)
}

#[tokio::main]
async fn main() {
    let mut config = ServerConfig::load().unwrap_or_default();
    // Ensure isolated local loopback bind
    if !config.bind_addr.starts_with("127.0.0.1:") {
        config.bind_addr = "127.0.0.1:9001".to_string();
    }

    let num_rooms = 5usize;
    let players_per_room = 4usize;
    let duration_secs = 3u64;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let running = start_gateway(config.clone(), shutdown_rx)
        .await
        .expect("failed to start isolated local gateway");
    let addr = running.local_addr;

    println!(
        "[LOCAL_BENCH] Started isolated gateway on {} | tick={} Hz | rooms={} | clients={}",
        addr,
        config.tick_hz,
        num_rooms,
        num_rooms * players_per_room
    );

    let cpu_start = win_cpu::process_cpu_micros();
    let wall_start = Instant::now();

    let mut room_tasks = Vec::with_capacity(num_rooms);
    for r in 0..num_rooms {
        room_tasks.push(tokio::spawn(async move {
            // Host connects & creates room
            let host_stream = TcpStream::connect(addr).await.unwrap();
            let (hr, mut hw) = host_stream.into_split();
            let mut hreader = BufReader::new(hr);

            send(
                &mut hw,
                &ClientMessage::Hello {
                    player_name: format!("host_{}", r),
                },
            )
            .await
            .unwrap();
            let _ = recv(&mut hreader).await.unwrap();

            send(
                &mut hw,
                &ClientMessage::CreateRoom {
                    name: format!("BenchRoom-{}", r),
                    max_players: Some(players_per_room),
                },
            )
            .await
            .unwrap();
            let room_id = match recv(&mut hreader).await.unwrap() {
                ServerMessage::RoomState { room } => room.room_id,
                other => panic!("expected RoomState, got {:?}", other),
            };

            send(&mut hw, &ClientMessage::SetReady { ready: true })
                .await
                .unwrap();
            let _ = recv(&mut hreader).await.unwrap();

            // Guests join & ready
            let mut guests = Vec::with_capacity(players_per_room - 1);
            for g in 1..players_per_room {
                let s = TcpStream::connect(addr).await.unwrap();
                let (gr, mut gw) = s.into_split();
                let mut greader = BufReader::new(gr);

                send(
                    &mut gw,
                    &ClientMessage::Hello {
                        player_name: format!("guest_{}_{}", r, g),
                    },
                )
                .await
                .unwrap();
                let _ = recv(&mut greader).await.unwrap();

                send(&mut gw, &ClientMessage::JoinRoom { room_id })
                    .await
                    .unwrap();
                let _ = recv(&mut greader).await.unwrap();

                send(&mut gw, &ClientMessage::SetReady { ready: true })
                    .await
                    .unwrap();
                let _ = recv(&mut greader).await.unwrap();

                guests.push((greader, gw));
            }

            // Host starts battle
            send(&mut hw, &ClientMessage::StartBattle).await.unwrap();
            let _ = recv(&mut hreader).await.unwrap();

            let mut all_clients = Vec::with_capacity(players_per_room);
            all_clients.push((hreader, hw));
            all_clients.extend(guests);

            let mut client_handles = Vec::with_capacity(all_clients.len());
            for (idx, (mut cr, mut cw)) in all_clients.into_iter().enumerate() {
                client_handles.push(tokio::spawn(async move {
                    let mut seq = 1u32;
                    let mut snapshots_received = 0u64;
                    let end_at = Instant::now() + Duration::from_secs(duration_secs);
                    let mut input_tick = tokio::time::interval(Duration::from_millis(20));
                    input_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

                    while Instant::now() < end_at {
                        tokio::select! {
                            _ = input_tick.tick() => {
                                let _ = send(&mut cw, &ClientMessage::BattleInput {
                                    seq,
                                    move_x: ((seq as f32) * 0.1 + idx as f32).sin(),
                                    move_y: ((seq as f32) * 0.1).cos(),
                                    aim_angle: (seq as f32) * 0.05,
                                    fire: seq % 15 == 0,
                                    skill_slot: None,
                                    target_id: None,
                                }).await;
                                seq += 1;
                            }
                            msg = recv(&mut cr) => {
                                match msg {
                                    Ok(ServerMessage::BattleSnapshot { .. }) => {
                                        snapshots_received += 1;
                                    }
                                    Ok(_) => {}
                                    Err(_) => break,
                                }
                            }
                        }
                    }
                    snapshots_received
                }));
            }

            let mut room_snaps = 0u64;
            for h in client_handles {
                room_snaps += h.await.unwrap_or(0);
            }
            room_snaps
        }));
    }

    let mut total_snapshots = 0u64;
    for t in room_tasks {
        total_snapshots += t.await.unwrap_or(0);
    }

    let wall_elapsed = wall_start.elapsed();
    let cpu_end = win_cpu::process_cpu_micros();
    let snap = running.state.telemetry.snapshot();

    // Shutdown cleanly
    let _ = shutdown_tx.send(true);
    let _ = running.server_task.await;

    let wall_us = wall_elapsed.as_micros().max(1) as f64;
    println!("[LOCAL_BENCH] Benchmark finished cleanly.");
    println!("  Wall time          : {:.3} s", wall_elapsed.as_secs_f64());
    println!("  Total connections  : {}", snap.total_connections);
    println!(
        "  Messages in / out  : {} / {}",
        snap.messages_in, snap.messages_out
    );
    println!("  Client snapshots   : {}", total_snapshots);
    println!(
        "  Ticks executed     : {} (overruns: {})",
        snap.total_ticks, snap.tick_overruns
    );
    println!(
        "  Tick duration (us) : min={} | avg={:.2} | p50={} | p95={} | p99={} | max={}",
        snap.tick_min_us,
        snap.tick_avg_us,
        snap.tick_p50_us,
        snap.tick_p95_us,
        snap.tick_p99_us,
        snap.tick_max_us
    );
    if let (Some((k0, u0)), Some((k1, u1))) = (cpu_start, cpu_end) {
        let dk = k1.saturating_sub(k0);
        let du = u1.saturating_sub(u0);
        let total_cpu_us = (dk + du) as f64;
        let cpu_pct = (total_cpu_us / wall_us) * 100.0;
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        println!(
            "  Process CPU time   : {:.2} ms (user={:.2} ms, kernel={:.2} ms) | {:.2}% of 1 core ({:.2}% of {} logical cores)",
            total_cpu_us / 1000.0,
            du as f64 / 1000.0,
            dk as f64 / 1000.0,
            cpu_pct,
            cpu_pct / (cores as f64),
            cores
        );
    }
}
