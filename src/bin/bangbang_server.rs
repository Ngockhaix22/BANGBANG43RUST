//! Single-process BangBang server (like `d:\BANGBANG\server\app.py`): the Sixcube/WebSocket
//! gateway and the HTTP API + static HTML5 client share one process, so HTTP endpoints see live
//! connections, rooms and battles (online limit/queue, kick, surrender, admin "online").
//!
//! Env: BANGBANG_PREVIEW_ADDR (default 127.0.0.1:8080), BANGBANG_BIND_ADDR (gateway,
//! default 127.0.0.1:9001), BANGBANG_HTML5_DIR, BANGBANG_DB_PATH.

use bangbang_rust_backend::config::ServerConfig;
use bangbang_rust_backend::gateway::start_gateway;
use bangbang_rust_backend::preview_proxy::{start_preview_proxy, PreviewProxyConfig};
use std::env;
use std::path::PathBuf;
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
    // Pre-warm the 45 MB HTML5 bot asset catalog off-thread so first room creation is instant.
    tokio::task::spawn_blocking(bangbang_rust_backend::lobby::prewarm_bot_external_ids);
    let gw = match start_gateway(config.clone(), shutdown_rx.clone()).await {
        Ok(gw) => gw,
        Err(err) => {
            eprintln!("[ERROR] Failed to start gateway: {}", err);
            std::process::exit(1);
        }
    };
    let mut cfg = PreviewProxyConfig::default();
    cfg.upstream_ws_addr = gw.local_addr.to_string();
    if let Ok(v) = env::var("BANGBANG_PREVIEW_ADDR") {
        if !v.trim().is_empty() {
            cfg.bind_addr = v;
        }
    }
    if let Ok(v) = env::var("BANGBANG_HTML5_DIR") {
        if !v.trim().is_empty() {
            cfg.html5_root = PathBuf::from(v);
        }
    }
    if let Ok(v) = env::var("BANGBANG_DB_PATH") {
        if !v.trim().is_empty() {
            cfg.db_path = Some(PathBuf::from(v));
        }
    }
    let proxy = match start_preview_proxy(cfg.clone(), shutdown_rx).await {
        Ok(p) => p,
        Err(err) => {
            eprintln!("[ERROR] Failed to start HTTP server: {}", err);
            std::process::exit(1);
        }
    };
    println!(
        "[BANGBANG] Server running: http://{}/ (gateway {} in-process, tick={} Hz)",
        proxy.local_addr, gw.local_addr, config.tick_hz
    );
    println!("[BANGBANG] Press Ctrl+C to stop.");
    let _ = tokio::signal::ctrl_c().await;
    println!("\n[BANGBANG] Stopping...");
    let _ = shutdown_tx.send(true);
    let _ = proxy.server_task.await;
    let _ = gw.server_task.await;
    println!("[BANGBANG] Stopped cleanly.");
}
