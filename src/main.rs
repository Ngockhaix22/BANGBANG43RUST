use bangbang_rust_backend::config::ServerConfig;
use bangbang_rust_backend::gateway::start_gateway;
use std::time::Duration;
use tokio::sync::watch;

#[tokio::main]
async fn main() {
    let config = match ServerConfig::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("[ERROR] Invalid configuration: {}", err);
            std::process::exit(1);
        }
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let running = match start_gateway(config.clone(), shutdown_rx.clone()).await {
        Ok(gw) => gw,
        Err(err) => {
            eprintln!("[ERROR] Failed to start gateway: {}", err);
            std::process::exit(1);
        }
    };

    println!(
        "[BANGBANG_RUST] Isolated local backend listening on {} (tick={} Hz, room_ttl={}s, cleanup={}s)",
        running.local_addr,
        config.tick_hz,
        config.room_ttl_secs,
        config.cleanup_interval_secs
    );
    println!("[BANGBANG_RUST] Press Ctrl+C to stop cleanly.");

    let telemetry = running.state.telemetry.clone();
    let log_interval = Duration::from_secs(config.telemetry_log_interval_secs.max(1));
    let mut log_shutdown = shutdown_rx.clone();
    let telemetry_task = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(log_interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = ticker.tick() => {
                    let s = telemetry.snapshot();
                    println!(
                        "[TELEMETRY] conns={} (total={}) rooms={} battles={} reaped={} ticks={} overruns={} avg={:.1}us p95={}us p99={}us max={}us",
                        s.active_connections,
                        s.total_connections,
                        s.active_rooms,
                        s.active_battles,
                        s.expired_rooms_reaped,
                        s.total_ticks,
                        s.tick_overruns,
                        s.tick_avg_us,
                        s.tick_p95_us,
                        s.tick_p99_us,
                        s.tick_max_us
                    );
                }
                changed = log_shutdown.changed() => {
                    if changed.is_err() || *log_shutdown.borrow() {
                        break;
                    }
                }
            }
        }
    });

    let _ = tokio::signal::ctrl_c().await;
    println!("\n[BANGBANG_RUST] Shutdown signal received, stopping...");
    let _ = shutdown_tx.send(true);
    let _ = running.server_task.await;
    let _ = telemetry_task.await;
    println!("[BANGBANG_RUST] Stopped cleanly.");
}
