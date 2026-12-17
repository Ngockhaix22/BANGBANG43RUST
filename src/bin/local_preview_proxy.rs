use bangbang_rust_backend::preview_proxy::{start_preview_proxy, PreviewProxyConfig};
use std::env;
use std::path::PathBuf;
use tokio::sync::watch;

#[tokio::main]
async fn main() {
    let mut cfg = PreviewProxyConfig::default();
    if let Ok(v) = env::var("BANGBANG_PREVIEW_ADDR") {
        if !v.trim().is_empty() {
            cfg.bind_addr = v;
        }
    }
    if let Ok(v) = env::var("BANGBANG_UPSTREAM_ADDR") {
        if !v.trim().is_empty() {
            cfg.upstream_ws_addr = v;
        }
    }
    if let Ok(v) = env::var("BANGBANG_HTML5_DIR") {
        if !v.trim().is_empty() {
            cfg.html5_root = PathBuf::from(v);
        }
    }

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let running = match start_preview_proxy(cfg.clone(), shutdown_rx).await {
        Ok(r) => r,
        Err(err) => {
            eprintln!("[PREVIEW_PROXY] Failed to start: {}", err);
            std::process::exit(1);
        }
    };

    println!(
        "[PREVIEW_PROXY] Read-only HTML5 preview listening on http://{}/ (static={}, ws_upstream={})",
        running.local_addr,
        cfg.html5_root.display(),
        cfg.upstream_ws_addr
    );
    println!(
        "[PREVIEW_PROXY] Open http://{}/ in your browser. Press Ctrl+C to stop.",
        running.local_addr
    );

    let _ = tokio::signal::ctrl_c().await;
    println!("\n[PREVIEW_PROXY] Stopping...");
    let _ = shutdown_tx.send(true);
    let _ = running.server_task.await;
    println!("[PREVIEW_PROXY] Stopped cleanly.");
}
