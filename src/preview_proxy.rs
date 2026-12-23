//! Local read-only HTTP static server + WebSocket `/html5/ws` proxy.
//! Serves static assets read-only from `d:\BANGBANG\www\html5\` (never modifies them)
//! and transparently tunnels WebSocket upgrades on `/html5/ws?role=...` to the isolated Rust backend (`127.0.0.1:9001`).

use crate::db::DbStore;
use crate::shop::ShopCatalog;
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

const MAX_HTTP_HEADER_BYTES: usize = 32 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 64 * 1024;
const MAX_CACHEABLE_FILE_BYTES: usize = 2 * 1024 * 1024;
const MAX_STATIC_CACHE_TOTAL_BYTES: usize = 64 * 1024 * 1024;

struct CachedStaticEntry {
    mtime_secs: u64,
    src_len: u64,
    etag: String,
    raw: Arc<Vec<u8>>,
    gz: Option<Arc<Vec<u8>>>,
}

#[derive(Default)]
struct StaticAssetCache {
    entries: HashMap<(PathBuf, bool, bool, bool), CachedStaticEntry>,
    total_bytes: usize,
}

fn static_cache() -> &'static RwLock<StaticAssetCache> {
    static CACHE: OnceLock<RwLock<StaticAssetCache>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(StaticAssetCache::default()))
}

fn anti_devtools_enabled() -> bool {
    match std::env::var("BANGBANG_ANTIDEVTOOLS") {
        Ok(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "no"
        ),
        Err(_) => true,
    }
}

const CORE_MODULE_PRELOADS: &str = "\n  <link rel=\"modulepreload\" href=\"./app.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./net.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./sixcube.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./protocol.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./protocol_m8.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./room_protocol.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m8_ui.js?contacts=1&ov=4&v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m8_ui_helpers.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m8_connection.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m8_flow_state.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m8_account_state.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m8_account_protocol.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m8_account_ui.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m8_assets.js?v=bb43-hb-1\">\n  <link rel=\"modulepreload\" href=\"./m84_flow.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m81337_rooms_ui.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m81337_rooms_protocol.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m81337_connection.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./m81345_shop_ui.js?v=bb43-p6-1\">\n  <link rel=\"modulepreload\" href=\"./fvn_events.js?ev=2&v=bb43-local4-6\">";

#[derive(Debug, Clone)]
pub struct PreviewProxyConfig {
    pub bind_addr: String,
    pub upstream_ws_addr: String,
    pub html5_root: PathBuf,
    pub db_path: Option<PathBuf>,
}

/// Resolves the `web_override/` root portably across Windows dev and Linux VPS deployments.
pub fn web_override_root() -> PathBuf {
    if let Ok(v) = std::env::var("BANGBANG_WEB_OVERRIDE_DIR") {
        let t = v.trim();
        if !t.is_empty() {
            return PathBuf::from(t);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join("web_override");
            if cand.is_dir() {
                return cand;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("web_override")
}

/// Resolves the static `www/` root portably (`BANGBANG_WWW_ROOT` -> `BANGBANG_WWW_DIR` -> `BANGBANG_HTML5_DIR/..` -> `d:\BANGBANG\www`).
pub fn www_root_from_env() -> PathBuf {
    for key in ["BANGBANG_WWW_ROOT", "BANGBANG_WWW_DIR"] {
        if let Ok(v) = std::env::var(key) {
            let t = v.trim();
            if !t.is_empty() {
                return PathBuf::from(t);
            }
        }
    }
    if let Ok(v) = std::env::var("BANGBANG_HTML5_DIR") {
        let t = v.trim();
        if !t.is_empty() {
            let p = PathBuf::from(t);
            if let Some(parent) = p.parent() {
                if !parent.as_os_str().is_empty() {
                    return parent.to_path_buf();
                }
            }
            return p;
        }
    }
    PathBuf::from(r"d:\BANGBANG\www")
}

impl Default for PreviewProxyConfig {
    fn default() -> Self {
        let default_db = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("bangbang_test.sqlite3");
        Self {
            bind_addr: "127.0.0.1:8080".to_string(),
            upstream_ws_addr: "127.0.0.1:9001".to_string(),
            html5_root: www_root_from_env().join("html5"),
            db_path: if default_db.is_file() {
                Some(default_db)
            } else {
                None
            },
        }
    }
}

struct ProxyRuntime {
    cfg: PreviewProxyConfig,
    db: Option<DbStore>,
    admin_sessions: Mutex<HashSet<String>>,
    chat: crate::chat::ChatStore,
    world_boss: crate::pve::WorldBossManager,
}

pub struct RunningPreviewProxy {
    pub local_addr: SocketAddr,
    pub server_task: tokio::task::JoinHandle<()>,
}

pub async fn start_preview_proxy(
    config: PreviewProxyConfig,
    mut shutdown_rx: watch::Receiver<bool>,
) -> Result<RunningPreviewProxy, String> {
    if !config.html5_root.is_dir() {
        return Err(format!(
            "HTML5 static root does not exist or is not a directory: {}",
            config.html5_root.display()
        ));
    }
    let listener = TcpListener::bind(&config.bind_addr)
        .await
        .map_err(|e| format!("failed to bind preview proxy {}: {}", config.bind_addr, e))?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| format!("failed to query preview proxy local_addr: {}", e))?;

    let db = match &config.db_path {
        Some(p) => Some(DbStore::open(p)?),
        None => None,
    };

    let shared_rt = Arc::new(ProxyRuntime {
        cfg: config,
        db,
        admin_sessions: Mutex::new(HashSet::new()),
        chat: crate::chat::ChatStore::new(),
        world_boss: crate::pve::WorldBossManager::new(),
    });
    let server_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, _peer)) => {
                            let rt = Arc::clone(&shared_rt);
                            tokio::spawn(async move {
                                handle_http_or_ws(stream, rt).await;
                            });
                        }
                        Err(_) => break,
                    }
                }
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }
    });

    Ok(RunningPreviewProxy {
        local_addr,
        server_task,
    })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

async fn handle_http_or_ws(mut client: TcpStream, rt: Arc<ProxyRuntime>) {
    let cfg = &rt.cfg;
    let _ = client.set_nodelay(true);
    let mut buf = Vec::with_capacity(4096);
    let mut temp = [0u8; 2048];

    loop {
        let header_end = loop {
            if let Some(pos) = find_header_end(&buf) {
                break pos;
            }
            if buf.len() >= MAX_HTTP_HEADER_BYTES {
                let _ = write_simple_response(
                    &mut client,
                    "431 Request Header Fields Too Large",
                    "text/plain",
                    b"Header too large",
                )
                .await;
                let _ = client.shutdown().await;
                return;
            }
            match tokio::time::timeout(std::time::Duration::from_secs(30), client.read(&mut temp))
                .await
            {
                Ok(Ok(0)) | Ok(Err(_)) | Err(_) => return,
                Ok(Ok(n)) => buf.extend_from_slice(&temp[..n]),
            }
        };

        let header_str = match std::str::from_utf8(&buf[..header_end]) {
            Ok(s) => s.to_string(),
            Err(_) => {
                let _ = write_simple_response(
                    &mut client,
                    "400 Bad Request",
                    "text/plain",
                    b"Invalid UTF-8 headers",
                )
                .await;
                let _ = client.shutdown().await;
                return;
            }
        };

        let mut lines = header_str.lines();
        let request_line = match lines.next() {
            Some(l) => l,
            None => return,
        };
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let raw_target = parts.next().unwrap_or("/").to_string();

        let mut is_ws_upgrade = false;
        let mut content_length: usize = 0;
        let mut cookie_header = String::new();
        let mut forwarded_ip = String::new();
        let mut client_wants_close = false;
        let mut accept_gzip = false;
        let mut if_none_match = String::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim();
                let val = v.trim();
                if key.eq_ignore_ascii_case("upgrade") && val.eq_ignore_ascii_case("websocket") {
                    is_ws_upgrade = true;
                } else if key.eq_ignore_ascii_case("content-length") {
                    content_length = val.parse::<usize>().unwrap_or(0);
                } else if key.eq_ignore_ascii_case("cookie") {
                    cookie_header = val.to_string();
                } else if key.eq_ignore_ascii_case("connection")
                    && val.to_ascii_lowercase().contains("close")
                {
                    client_wants_close = true;
                } else if key.eq_ignore_ascii_case("accept-encoding")
                    && val.to_ascii_lowercase().contains("gzip")
                {
                    accept_gzip = true;
                } else if key.eq_ignore_ascii_case("if-none-match") {
                    if_none_match = val.to_string();
                } else if key.eq_ignore_ascii_case("cf-connecting-ip") && !val.is_empty() {
                    forwarded_ip = val.to_string();
                } else if key.eq_ignore_ascii_case("x-forwarded-for") && forwarded_ip.is_empty() {
                    forwarded_ip = val.split(',').next().unwrap_or("").trim().to_string();
                }
            }
        }

        let path_only = raw_target.split('?').next().unwrap_or("/").to_string();
        // player_ops.extract_client_ip: proxy headers first, then the socket peer.
        let client_ip = if forwarded_ip.is_empty() {
            client
                .peer_addr()
                .map(|a| a.ip().to_string())
                .unwrap_or_else(|_| "unknown".into())
        } else {
            forwarded_ip.chars().take(64).collect()
        };

        // 1. Transparent WebSocket proxy for `/html5/ws` (preserving `?role=AUTH|GATE|CHAT`)
        if is_ws_upgrade && path_only == "/html5/ws" {
            match TcpStream::connect(&cfg.upstream_ws_addr).await {
                Ok(mut upstream) => {
                    let _ = upstream.set_nodelay(true);
                    // Forward the real client IP to the gateway (login IP / presence tracking).
                    let mut fwd = buf[..header_end].to_vec();
                    if fwd.ends_with(b"\r\n\r\n") {
                        fwd.truncate(fwd.len() - 2);
                        fwd.extend_from_slice(
                            format!("X-Forwarded-For: {}\r\n\r\n", client_ip).as_bytes(),
                        );
                    }
                    fwd.extend_from_slice(&buf[header_end..]);
                    if upstream.write_all(&fwd).await.is_ok() {
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                    }
                }
                Err(_) => {
                    let _ = write_simple_response(
                        &mut client,
                        "502 Bad Gateway",
                        "text/plain",
                        b"Rust WS backend unreachable",
                    )
                    .await;
                }
            }
            return;
        }

        // Read remaining HTTP body if any
        if content_length > MAX_HTTP_BODY_BYTES {
            let _ = write_simple_response(
                &mut client,
                "413 Payload Too Large",
                "text/plain",
                b"Payload too large",
            )
            .await;
            let _ = client.shutdown().await;
            return;
        }
        while buf.len() < header_end + content_length {
            match client.read(&mut temp).await {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&temp[..n]),
            }
        }
        let body_end = buf.len().min(header_end + content_length);
        let body_bytes = buf[header_end..body_end].to_vec();
        buf.drain(..body_end);

        let query_str = raw_target
            .split_once('?')
            .map(|(_, q)| q)
            .unwrap_or("")
            .to_string();

        // 2. Full-Rust HTTP API (`/api/*`, `/capi/*`, and native `*.php` publicQuery endpoints)
        let path_lower = path_only.to_ascii_lowercase();
        if path_only == "/health"
            || path_only.starts_with("/api/")
            || path_only.starts_with("/capi/")
            || path_lower.ends_with(".php")
        {
            let conn_hdr = if client_wants_close {
                "close"
            } else {
                "keep-alive"
            };
            let keep_alive_ok = handle_local_api(
                &mut client,
                &method,
                &path_only,
                &query_str,
                &body_bytes,
                &cookie_header,
                &client_ip,
                accept_gzip,
                conn_hdr,
                &rt,
            )
            .await;
            if !keep_alive_ok || client_wants_close {
                let _ = client.shutdown().await;
                return;
            }
            continue;
        }

        // 3. Read-only static file serving from `www\html5\`, `www\rez\`, and `www\admin\`
        if method != "GET" && method != "HEAD" {
            let _ = write_simple_response(
                &mut client,
                "405 Method Not Allowed",
                "text/plain",
                b"Method Not Allowed",
            )
            .await;
            let _ = client.shutdown().await;
            return;
        }

        // Match Python app.py redirects so relative assets (`./panel.css`, `./panel.js`, etc.)
        // resolve under `/admin/` instead of `/`.
        if path_only == "/admin" || path_only == "/admin-center" || path_only == "/admin-center/" {
            let header = "HTTP/1.1 302 Found\r\nLocation: /admin/\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
            let _ = client.write_all(header.as_bytes()).await;
            let _ = client.shutdown().await;
            return;
        }
        if path_only == "/admin/themes" || path_only == "/admin/themes/" {
            let header = "HTTP/1.1 302 Found\r\nLocation: /admin/#themes\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
            let _ = client.write_all(header.as_bytes()).await;
            let _ = client.shutdown().await;
            return;
        }
        if path_only == "/admin/buff" {
            let header = "HTTP/1.1 302 Found\r\nLocation: /admin/buff/\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
            let _ = client.write_all(header.as_bytes()).await;
            let _ = client.shutdown().await;
            return;
        }

        let is_download_file = path_only.starts_with("/downloads/");
        let mut full_path = if let Some(dl_rel) =
            resolve_safe_prefix_path(&path_only, "/downloads/")
        {
            web_override_root().join("downloads").join(dl_rel)
        } else if let Some(ov_rel) = resolve_safe_prefix_path(&path_only, "/login_override/") {
            web_override_root().join(ov_rel)
        } else if let Some(theme_rel) =
            resolve_safe_prefix_path(&path_only, "/html5/assets_fvn/themes/")
        {
            let themes_override_dir = std::env::var("BANGBANG_THEMES_DIR")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("data")
                        .join("themes")
                });
            let custom = themes_override_dir.join(&theme_rel);
            if custom.is_file() {
                custom
            } else {
                // Auto-upgrade low-res 1024x423 legacy lobby themes to bundled 1920x793 HD WebP versions
                let themes_dir = cfg.html5_root.join("assets_fvn").join("themes");
                let fname = theme_rel.to_string_lossy().to_ascii_lowercase();
                let hd_cand = if fname == "theme_noel.jpg" || fname == "theme_noel.jpg.webp" {
                    Some("theme_noel_hd_1796261262.png.webp")
                } else if fname == "theme_halloween.jpg" || fname == "theme_halloween.jpg.webp" {
                    Some("theme_halloween_hd_1796261257.png.webp")
                } else if fname == "theme_tet.jpg" || fname == "theme_tet.jpg.webp" {
                    Some("theme_tet_hd_1796261264.png.webp")
                } else {
                    None
                };
                if let Some(hd) = hd_cand {
                    let hd_path = themes_dir.join(hd);
                    if hd_path.is_file() {
                        hd_path
                    } else {
                        themes_dir.join(theme_rel)
                    }
                } else {
                    themes_dir.join(theme_rel)
                }
            }
        } else if let Some(html5_rel) = resolve_safe_prefix_path(&path_only, "/html5/") {
            let ov = web_override_root().join("html5").join(&html5_rel);
            if ov.is_file() {
                ov
            } else {
                cfg.html5_root.join(html5_rel)
            }
        } else if let Some(hex_rel) = path_only.strip_prefix("/rez_xor/") {
            let decoded = hex_decode_utf8(hex_rel);
            let safe = decoded
                .as_deref()
                .and_then(|s| resolve_safe_prefix_path(&format!("/rez/{}", s), "/rez/"));
            match (safe, cfg.html5_root.parent()) {
                (Some(rel), Some(www_root)) => www_root.join("rez").join(rel),
                (Some(rel), None) => cfg.html5_root.join("rez").join(rel),
                _ => {
                    let _ = write_simple_response(
                        &mut client,
                        "404 Not Found",
                        "text/plain",
                        b"Not Found",
                    )
                    .await;
                    let _ = client.shutdown().await;
                    return;
                }
            }
        } else if let Some(rez_rel) = resolve_safe_prefix_path(&path_only, "/rez_bin/") {
            let rel_str = rez_rel.to_string_lossy();
            let stripped = rel_str.strip_suffix(".bbdata").unwrap_or(&rel_str);
            match cfg.html5_root.parent() {
                Some(www_root) => www_root.join("rez").join(stripped),
                None => cfg.html5_root.join("rez").join(stripped),
            }
        } else if let Some(rez_rel) = resolve_safe_prefix_path(&path_only, "/rez/") {
            match cfg.html5_root.parent() {
                Some(www_root) => www_root.join("rez").join(rez_rel),
                None => {
                    let _ = write_simple_response(
                        &mut client,
                        "404 Not Found",
                        "text/plain",
                        b"Not Found",
                    )
                    .await;
                    let _ = client.shutdown().await;
                    return;
                }
            }
        } else if path_only == "/admin/"
            || path_only.starts_with("/admin/")
            || path_only.starts_with("/admin-center/")
        {
            let admin_rel = if path_only == "/admin/" || path_only == "/admin-center/" {
                PathBuf::from("index.html")
            } else if let Some(p) = resolve_safe_prefix_path(&path_only, "/admin/") {
                p
            } else if let Some(p) = resolve_safe_prefix_path(&path_only, "/admin-center/") {
                p
            } else {
                let _ = write_simple_response(
                    &mut client,
                    "403 Forbidden",
                    "text/plain",
                    b"Forbidden path",
                )
                .await;
                let _ = client.shutdown().await;
                return;
            };
            let ov_admin = web_override_root().join("admin").join(&admin_rel);
            if ov_admin.is_file() {
                ov_admin
            } else {
                match cfg.html5_root.parent() {
                    Some(www_root) => www_root.join("admin").join(admin_rel),
                    None => {
                        let _ = write_simple_response(
                            &mut client,
                            "404 Not Found",
                            "text/plain",
                            b"Not Found",
                        )
                        .await;
                        let _ = client.shutdown().await;
                        return;
                    }
                }
            }
        } else {
            let rel_path = match resolve_safe_relative_path(&path_only) {
                Some(p) => p,
                None => {
                    let _ = write_simple_response(
                        &mut client,
                        "403 Forbidden",
                        "text/plain",
                        b"Forbidden path",
                    )
                    .await;
                    let _ = client.shutdown().await;
                    return;
                }
            };
            let ov = web_override_root().join("html5").join(&rel_path);
            if ov.is_file() {
                ov
            } else {
                cfg.html5_root.join(&rel_path)
            }
        };
        if full_path.is_dir() {
            if !path_only.ends_with('/') {
                let header = format!(
                    "HTTP/1.1 302 Found\r\nLocation: {}/\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    path_only
                );
                let _ = client.write_all(header.as_bytes()).await;
                let _ = client.shutdown().await;
                return;
            }
            full_path = full_path.join("index.html");
        }
        let conn_hdr = if client_wants_close {
            "close"
        } else {
            "keep-alive"
        };
        let meta_opt = tokio::fs::metadata(&full_path).await.ok();
        let mtime_secs = meta_opt
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let src_len = meta_opt.as_ref().map(|m| m.len()).unwrap_or(0);
        let is_rez_xor = path_only.starts_with("/rez_xor/");
        let ext = full_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_rez_audio =
            (is_rez_xor || path_only.starts_with("/rez_bin/") || path_only.starts_with("/rez/"))
                && matches!(ext.as_str(), "mp3" | "ogg" | "wav" | "m4a");
        let mime =
            if is_download_file || is_rez_xor || path_only.starts_with("/rez_bin/") || is_rez_audio
            {
                "application/octet-stream"
            } else {
                guess_mime(&full_path)
            };
        let is_html5_index = (path_only == "/"
            || path_only == "/index.html"
            || path_only == "/html5"
            || path_only == "/html5/"
            || path_only == "/html5/index.html")
            && full_path.file_name().and_then(|n| n.to_str()) == Some("index.html");
        let guard_on = anti_devtools_enabled();
        let cache_key = (full_path.clone(), is_rez_xor, is_html5_index, guard_on);

        let is_override_file = full_path.to_string_lossy().contains("web_override");
        let is_halo_catalog_json = is_custom_halo_catalog_path(&path_only);
        let cache_ctrl =
            if is_rez_xor || path_only.starts_with("/rez/") || path_only.starts_with("/rez_bin/") {
                "public, max-age=604800, immutable"
            } else if is_halo_catalog_json || ext == "html" || ext == "htm" {
                "no-store, no-cache, must-revalidate, max-age=0"
            } else if is_override_file {
                if raw_target.contains("?v=ov-")
                    || ((ext == "png" || ext == "webp" || ext == "jpg" || ext == "jpeg")
                        && raw_target.contains("?v="))
                {
                    "public, max-age=31536000, immutable"
                } else {
                    "no-store, no-cache, must-revalidate, max-age=0"
                }
            } else if ext == "js" || ext == "css" {
                if raw_target.contains("?v=") || raw_target.contains("&v=") {
                    "public, max-age=86400"
                } else {
                    "no-cache"
                }
            } else {
                "public, max-age=86400"
            };

        // Fast-path RAM lookup (zero disk read & zero re-gzip on repeated/parallel module loads)
        let cached_hit: Option<(String, Arc<Vec<u8>>, Option<Arc<Vec<u8>>>)> =
            if meta_opt.is_some() && !is_halo_catalog_json && !is_html5_index {
                static_cache().read().ok().and_then(|c| {
                    let e = c.entries.get(&cache_key)?;
                    if e.mtime_secs == mtime_secs && e.src_len == src_len {
                        Some((e.etag.clone(), Arc::clone(&e.raw), e.gz.clone()))
                    } else {
                        None
                    }
                })
            } else {
                None
            };

        let resolved: Result<(String, Arc<Vec<u8>>, Option<Arc<Vec<u8>>>), std::io::Error> =
            if let Some(hit) = cached_hit {
                Ok(hit)
            } else {
                match tokio::fs::read(&full_path).await {
                    Ok(mut data) => {
                        if is_rez_xor {
                            for b in &mut data {
                                *b ^= 0x5A;
                            }
                        }
                        if is_html5_index {
                            if let Ok(mut html) = String::from_utf8(data.clone()) {
                                let guard_tag = if guard_on {
                                    "\n  <script>window.__BB_ANTI_DEVTOOLS=true;</script>\n  <script src=\"/login_override/anti_devtools.js?v=1\"></script>"
                                } else {
                                    "\n  <script>window.__BB_ANTI_DEVTOOLS=false;</script>"
                                };
                                let head_inline = format!(
                                    "<head>{}\n  <script>(function(){{if(window.__bbIdmAudioPatched)return;window.__bbIdmAudioPatched=true;var origFetch=window.fetch;if(typeof origFetch==='function'){{window.fetch=function(input,init){{try{{var url=typeof input==='string'?input:(input&&typeof input.url==='string'?input.url:(input&&typeof input.href==='string'?input.href:''));if(url&&/\\/rez\\/.+\\.(mp3|ogg|wav|m4a)(\\?.*)?$/i.test(url)){{var qi=url.indexOf('?');var p=qi>=0?url.slice(0,qi):url;var rel=p.slice(p.indexOf('/rez/')+5);var sig=init&&init.signal?init.signal:undefined;return origFetch.call(this,'/api/asset_blob',{{method:'POST',headers:{{'Content-Type':'application/json'}},body:JSON.stringify({{path:rel}}),cache:'no-store',signal:sig}}).then(function(res){{if(!res.ok)return res;return res.json().then(function(j){{var bin=atob(j.b64||'');var u8=new Uint8Array(bin.length);for(var i=0;i<bin.length;i++)u8[i]=bin.charCodeAt(i);return new Response(u8,{{status:200,headers:{{'Content-Type':'application/octet-stream'}}}});}});}});}}}}catch(_e){{}}return origFetch.apply(this,arguments);}};}}}})();</script>{}",
                                    guard_tag, CORE_MODULE_PRELOADS
                                );
                                if html.contains("<head>") {
                                    html = html.replacen("<head>", &head_inline, 1);
                                }
                                if !guard_on {
                                    html = html.replace(
                                        "<script src=\"./m8_guard.js?v=bb43-p6-1\"></script>",
                                        "<!-- anti_devtools disabled -->",
                                    );
                                }
                                html =
                                    html.replace("./m8_ui.js?v=", "./m8_ui.js?contacts=1&ov=4&v=");
                                html = rewrite_index_override_versions(html);
                                let inject = "\n  <link rel=\"manifest\" href=\"/login_override/manifest.json\">\n  <meta name=\"mobile-web-app-capable\" content=\"yes\">\n  <meta name=\"apple-mobile-web-app-capable\" content=\"yes\">\n  <meta name=\"apple-mobile-web-app-status-bar-style\" content=\"black-translucent\">\n  <meta name=\"apple-mobile-web-app-title\" content=\"Bang Bang 43\">\n  <link rel=\"apple-touch-icon\" href=\"/login_override/logo_bb43.png\">\n  <link rel=\"stylesheet\" href=\"/login_override/first_name.css?v=1\">\n  <script type=\"module\">import {LobbyConnection,webRequest} from './net.js'; import {installFirstName} from '/login_override/first_name.js?v=1'; installFirstName(LobbyConnection,webRequest);</script>\n  <link rel=\"stylesheet\" href=\"/login_override/login_sky.css?v=8\">\n  <link rel=\"stylesheet\" href=\"/login_override/ready_accept.css?v=2\">\n  <link rel=\"stylesheet\" href=\"/login_override/battle_loading.css?v=5\">\n  <link rel=\"stylesheet\" href=\"/login_override/pick_tank.css?v=10\">\n  <link rel=\"stylesheet\" href=\"/login_override/rank_draft.css?v=13\">\n  <link rel=\"stylesheet\" href=\"/login_override/match_social.css?v=9\">\n  <link rel=\"stylesheet\" href=\"/login_override/ui_polish.css?v=5\">\n  <link rel=\"stylesheet\" href=\"/login_override/mobile_hud.css?v=5\">\n  <link rel=\"stylesheet\" href=\"/login_override/chill_event/chill_event.css?v=8\">\n  <script defer src=\"/login_override/login_sky.js?v=5\"></script>\n  <script defer src=\"/login_override/ready_accept.js?v=2\"></script>\n  <script defer src=\"/login_override/battle_loading.js?v=6\"></script>\n  <script defer src=\"/login_override/pick_tank.js?v=10\"></script>\n  <script defer src=\"/login_override/ui_polish.js?v=5\"></script>\n  <script defer src=\"/login_override/mobile_hud.js?v=5\"></script>\n  <script defer src=\"/login_override/chill_event/chill_event.js?v=8\"></script>\n</head>";
                                if html.contains("</head>") {
                                    html = html.replacen("</head>", inject, 1);
                                }
                                data = html.into_bytes();
                            }
                        }
                        if is_halo_catalog_json {
                            data = patch_custom_halo_catalog(&path_only, data);
                        }
                        let etag = format!("\"{:x}-{:x}\"", mtime_secs, data.len());
                        let gz = if is_compressible_mime(mime) && data.len() >= 512 {
                            gzip_compress(&data)
                                .filter(|g| g.len() < data.len())
                                .map(Arc::new)
                        } else {
                            None
                        };
                        let raw = Arc::new(data);
                        let entry_bytes = raw.len() + gz.as_ref().map(|g| g.len()).unwrap_or(0);
                        if !is_download_file
                            && !is_halo_catalog_json
                            && raw.len() <= MAX_CACHEABLE_FILE_BYTES
                        {
                            if let Ok(mut cache) = static_cache().write() {
                                if cache.total_bytes + entry_bytes > MAX_STATIC_CACHE_TOTAL_BYTES {
                                    cache.entries.clear();
                                    cache.total_bytes = 0;
                                }
                                if let Some(prev) = cache.entries.insert(
                                    cache_key,
                                    CachedStaticEntry {
                                        mtime_secs,
                                        src_len,
                                        etag: etag.clone(),
                                        raw: Arc::clone(&raw),
                                        gz: gz.clone(),
                                    },
                                ) {
                                    let prev_bytes = prev.raw.len()
                                        + prev.gz.as_ref().map(|g| g.len()).unwrap_or(0);
                                    cache.total_bytes =
                                        cache.total_bytes.saturating_sub(prev_bytes);
                                }
                                cache.total_bytes += entry_bytes;
                            }
                        }
                        Ok((etag, raw, gz))
                    }
                    Err(e) => Err(e),
                }
            };

        match resolved {
            Ok((etag, raw, gz)) => {
                if !if_none_match.is_empty()
                    && if_none_match
                        .split(',')
                        .any(|t| t.trim() == etag || t.trim() == "*")
                {
                    let header = format!(
                        "HTTP/1.1 304 Not Modified\r\nETag: {}\r\nCache-Control: {}\r\nConnection: {}\r\n\r\n",
                        etag, cache_ctrl, conn_hdr
                    );
                    if client.write_all(header.as_bytes()).await.is_err() {
                        return;
                    }
                } else {
                    let (final_body, is_gz): (&[u8], bool) = match (accept_gzip, gz.as_deref()) {
                        (true, Some(g)) => (g.as_slice(), true),
                        _ => (raw.as_slice(), false),
                    };
                    let enc_hdr = if is_gz {
                        "Content-Encoding: gzip\r\nVary: Accept-Encoding\r\n"
                    } else {
                        ""
                    };
                    let disp_hdr = if is_download_file {
                        let fname = full_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("BangBang43-Setup.exe");
                        format!(
                            "Content-Disposition: attachment; filename=\"{}\"\r\n",
                            fname
                        )
                    } else {
                        String::new()
                    };
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nX-Content-Type-Options: nosniff\r\n{}{}Content-Length: {}\r\nETag: {}\r\nCache-Control: {}\r\nConnection: {}\r\n\r\n",
                        mime,
                        disp_hdr,
                        enc_hdr,
                        final_body.len(),
                        etag,
                        cache_ctrl,
                        conn_hdr
                    );
                    if client.write_all(header.as_bytes()).await.is_err() {
                        return;
                    }
                    if method != "HEAD" && client.write_all(final_body).await.is_err() {
                        return;
                    }
                }
            }
            Err(_) => {
                let body = b"Not Found";
                let header = format!(
                    "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: {}\r\n\r\n",
                    body.len(),
                    conn_hdr
                );
                if client.write_all(header.as_bytes()).await.is_err() {
                    return;
                }
                if method != "HEAD" && client.write_all(body).await.is_err() {
                    return;
                }
            }
        }
        if client_wants_close {
            let _ = client.shutdown().await;
            return;
        }
    }
}

fn extract_cookie_value(cookie_header: &str, name: &str) -> Option<String> {
    for part in cookie_header.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            if k.trim() == name {
                let val = v.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn parse_query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key && !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn is_compressible_mime(mime: &str) -> bool {
    mime.starts_with("text/")
        || mime.starts_with("application/javascript")
        || mime.starts_with("application/json")
        || mime.starts_with("application/xml")
        || mime.starts_with("image/svg+xml")
}

fn gzip_compress(data: &[u8]) -> Option<Vec<u8>> {
    use flate2::{write::GzEncoder, Compression};
    use std::io::Write;
    let mut enc = GzEncoder::new(Vec::with_capacity(data.len() / 3), Compression::fast());
    enc.write_all(data).ok()?;
    enc.finish().ok()
}

#[derive(Clone)]
struct AssetBlobEntry {
    raw: Arc<String>,
    gz: Option<Arc<Vec<u8>>>,
}

#[derive(Default)]
struct AssetBlobCache {
    entries: std::collections::HashMap<String, AssetBlobEntry>,
    total_bytes: usize,
}

const MAX_ASSET_BLOB_CACHE_BYTES: usize = 96 * 1024 * 1024;

fn asset_blob_cache() -> &'static std::sync::RwLock<AssetBlobCache> {
    static CACHE: std::sync::OnceLock<std::sync::RwLock<AssetBlobCache>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::RwLock::new(AssetBlobCache::default()))
}

/// Same lookup as the `/api/asset_blob` arm of `handle_local_api_sync`, but the JSON and its gzip
/// are built once and kept in RAM. Returns `None` for unsafe / missing paths.
fn build_asset_blob_entry(rt: &ProxyRuntime, rel: &str) -> Option<AssetBlobEntry> {
    let safe = resolve_safe_prefix_path(&format!("/rez/{}", rel.trim_start_matches('/')), "/rez/")?;
    let full = match rt.cfg.html5_root.parent() {
        Some(www) => www.join("rez").join(safe),
        None => rt.cfg.html5_root.join("rez").join(safe),
    };
    let bytes = std::fs::read(full).ok()?;
    let raw = serde_json::json!({ "ok": true, "b64": base64_encode(&bytes) }).to_string();
    let gz = gzip_compress(raw.as_bytes())
        .filter(|g| g.len() < raw.len())
        .map(Arc::new);
    let entry = AssetBlobEntry { raw: Arc::new(raw), gz };
    if let Ok(mut c) = asset_blob_cache().write() {
        let add = entry.raw.len() + entry.gz.as_ref().map_or(0, |g| g.len());
        if c.total_bytes + add > MAX_ASSET_BLOB_CACHE_BYTES {
            c.entries.clear();
            c.total_bytes = 0;
        }
        if c.entries.insert(rel.to_string(), entry.clone()).is_none() {
            c.total_bytes += add;
        }
    }
    Some(entry)
}

async fn write_prebuilt_json(
    client: &mut TcpStream,
    e: &AssetBlobEntry,
    accept_gzip: bool,
    conn_hdr: &str,
) -> bool {
    let (body, enc_hdr): (&[u8], &str) = match (&e.gz, accept_gzip) {
        (Some(gz), true) => (gz.as_slice(), "Content-Encoding: gzip\r\nVary: Accept-Encoding\r\n"),
        _ => (e.raw.as_bytes(), ""),
    };
    let header = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\n{}\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: {}\r\n\r\n",
        enc_hdr,
        body.len(),
        conn_hdr
    );
    if client.write_all(header.as_bytes()).await.is_err() {
        return false;
    }
    client.write_all(body).await.is_ok()
}

/// Cookie -> session for read-only (GET) API calls. `restore_session_by_cookie` runs a write
/// transaction (inserts a native-token session row) on every call; in-battle polling such as
/// `/api/battle/surrender/status` every 1.5 s per player turned that into a stream of SQLite
/// writes + WAL checkpoints under the shared DB mutex.
const API_SESSION_TTL: std::time::Duration = std::time::Duration::from_secs(30);

fn api_session_cache(
) -> &'static std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, crate::db::AuthSession)>>
{
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, crate::db::AuthSession)>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn forget_api_session(cookie: &str) {
    if let Ok(mut c) = api_session_cache().lock() {
        c.remove(cookie);
    }
}


async fn write_json_response(
    client: &mut TcpStream,
    status_line: &str,
    extra_cookie: &str,
    payload: &str,
    accept_gzip: bool,
    conn_hdr: &str,
) -> bool {
    let raw = payload.as_bytes();
    let (body_bytes, is_gz) = if accept_gzip && raw.len() >= 512 {
        match gzip_compress(raw) {
            Some(gz) if gz.len() < raw.len() => (gz, true),
            _ => (raw.to_vec(), false),
        }
    } else {
        (raw.to_vec(), false)
    };
    let enc_hdr = if is_gz {
        "Content-Encoding: gzip\r\nVary: Accept-Encoding\r\n"
    } else {
        ""
    };
    let header = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json; charset=utf-8\r\n{}{}\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: {}\r\n\r\n",
        status_line,
        extra_cookie,
        enc_hdr,
        body_bytes.len(),
        conn_hdr
    );
    if client.write_all(header.as_bytes()).await.is_err() {
        return false;
    }
    client.write_all(&body_bytes).await.is_ok()
}

async fn handle_local_api(
    client: &mut TcpStream,
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
    cookie_header: &str,
    client_ip: &str,
    accept_gzip: bool,
    conn_hdr: &str,
    rt: &Arc<ProxyRuntime>,
) -> bool {
    let db = rt.db.as_ref();
    if path == "/api/chat/stream" {
        let cookie_val = extract_cookie_value(cookie_header, "bb_session");
        let sess_opt = db.and_then(|store| {
            let ck = cookie_val.as_deref()?;
            store.restore_session_by_cookie(ck).ok().flatten()
        });
        let Some((store, sess)) = db.zip(sess_opt) else {
            let _ = write_simple_response(
                client,
                "401 Unauthorized",
                "application/json; charset=utf-8",
                b"{\"success\":false,\"message\":\"Unauthorized\"}",
            )
            .await;
            return false;
        };
        let prof = store.load_profile(sess.profile_id).ok().flatten();
        let gid = store.guild_id_for_profile(sess.profile_id);
        let ident = crate::chat::ChatIdentity {
            username: sess.username.clone(),
            name: prof
                .as_ref()
                .map(|p| p.name.clone())
                .unwrap_or_else(|| sess.username.clone()),
            profile_id: sess.profile_id,
            level: prof.as_ref().map(|p| p.level).unwrap_or(1),
            avatar: prof.as_ref().map(|p| p.avatar_id).unwrap_or(0),
            guild_id: gid,
        };
        let since = parse_query_param(query, "since")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nX-Accel-Buffering: no\r\n\r\n";
        if client.write_all(hdr.as_bytes()).await.is_err() {
            return false;
        }
        let live_seat = crate::gateway::seat_of_player(sess.profile_id);
        let (msgs, mut last_id, online, _) =
            rt.chat.list_messages_for_room(&ident, since, live_seat);
        let (mut last_ann_seq, init_ann) = rt.chat.get_active_announcement();
        let mut last_ann_active = init_ann.is_some();
        let init_payload = serde_json::json!({
            "success": true,
            "self": ident,
            "lastId": last_id,
            "messages": msgs,
            "online": online,
            "announcement": init_ann,
        });
        let init_frame = format!("event: init\ndata: {}\n\n", init_payload);
        if client.write_all(init_frame.as_bytes()).await.is_err() {
            return false;
        }
        let mut ticks: u32 = 0;
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(350)).await;
            ticks = ticks.wrapping_add(1);
            let live_seat = crate::gateway::seat_of_player(sess.profile_id);
            let (new_msgs, next_id, cur_online, _) =
                rt.chat
                    .list_messages_for_room(&ident, last_id, live_seat);
            let (cur_ann_seq, cur_ann) = rt.chat.get_active_announcement();
            let mut wrote = false;
            if cur_ann_seq != last_ann_seq || (last_ann_active && cur_ann.is_none()) {
                last_ann_seq = cur_ann_seq;
                last_ann_active = cur_ann.is_some();
                let ann_payload = serde_json::json!({
                    "active": cur_ann.is_some(),
                    "announcement": cur_ann,
                });
                let ann_frame = format!("event: announcement\ndata: {}\n\n", ann_payload);
                if client.write_all(ann_frame.as_bytes()).await.is_err() {
                    break;
                }
                wrote = true;
            }
            if !new_msgs.is_empty() {
                last_id = next_id;
                let msg_payload = serde_json::json!({
                    "success": true,
                    "self": ident,
                    "lastId": last_id,
                    "messages": new_msgs,
                    "online": cur_online,
                });
                let frame = format!("event: messages\ndata: {}\n\n", msg_payload);
                if client.write_all(frame.as_bytes()).await.is_err() {
                    break;
                }
                wrote = true;
            }
            if !wrote && ticks % 40 == 0 {
                if client.write_all(b": ping\n\n").await.is_err() {
                    break;
                }
            }
        }
        return false;
    }

    if path == "/api/asset_blob" {
        // Audio is fetched as base64-in-JSON (client fetch patch). Encoding + gzipping every file
        // for every page load burned seconds of CPU on the 2-core VPS when many players reloaded
        // at once (e.g. after a restart), starving the battle workers. Build each response once.
        let rel = serde_json::from_slice::<serde_json::Value>(body)
            .ok()
            .and_then(|b| b.get("path").and_then(|v| v.as_str()).map(|s| s.to_string()))
            .unwrap_or_default();
        let cached = asset_blob_cache()
            .read()
            .ok()
            .and_then(|c| c.entries.get(&rel).cloned());
        let entry = match cached {
            Some(e) => Some(e),
            None => {
                let rt_bg = Arc::clone(rt);
                let rel_bg = rel.clone();
                tokio::task::spawn_blocking(move || build_asset_blob_entry(&rt_bg, &rel_bg))
                    .await
                    .ok()
                    .flatten()
            }
        };
        if let Some(e) = entry {
            return write_prebuilt_json(client, &e, accept_gzip, conn_hdr).await;
        }
        // Not found / unsafe path: fall through to the normal handler (404 JSON).
    }

    let method_s = method.to_string();
    let path_s = path.to_string();
    let query_s = query.to_string();
    let body_v = body.to_vec();
    let cookie_s = cookie_header.to_string();
    let ip_s = client_ip.to_string();
    let rt_bg = Arc::clone(rt);
    let (status_line, extra_cookie, payload, refresh_hero_ranks) =
        tokio::task::spawn_blocking(move || {
            handle_local_api_sync(
                &method_s, &path_s, &query_s, &body_v, &cookie_s, &ip_s, &rt_bg,
            )
        })
        .await
        .unwrap_or_else(|_| {
            (
                "500 Internal Server Error",
                String::new(),
                "{\"success\":false,\"message\":\"Internal server error\"}".to_string(),
                false,
            )
        });
    if refresh_hero_ranks {
        if let Some(store) = rt.db.clone() {
            tokio::task::spawn_blocking(move || store.refresh_hero_rank_cache());
        }
    }
    write_json_response(
        client,
        status_line,
        &extra_cookie,
        &payload,
        accept_gzip,
        conn_hdr,
    )
    .await
}

fn handle_local_api_sync(
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
    cookie_header: &str,
    client_ip: &str,
    rt: &ProxyRuntime,
) -> (&'static str, String, String, bool) {
    let db = rt.db.as_ref();
    let mut trigger_hero_rank_refresh = false;
    let parsed = serde_json::from_slice::<serde_json::Value>(body).ok();
    let username_opt = parsed
        .as_ref()
        .and_then(|v| v.get("username")?.as_str().map(|s| s.to_string()))
        .filter(|s| !s.trim().is_empty());
    let password_opt = parsed
        .as_ref()
        .and_then(|v| v.get("password")?.as_str().map(|s| s.to_string()));
    let cookie_val = extract_cookie_value(cookie_header, "bb_session");
    let admin_cookie = extract_cookie_value(cookie_header, "bb_admin_session");
    let is_admin = admin_cookie
        .as_deref()
        .map(|tok| rt.admin_sessions.lock().expect("admin mutex").contains(tok))
        .unwrap_or(false);

    // Helper: resolve authenticated player from bb_session cookie
    let authed_session = || -> Option<crate::db::AuthSession> {
        let store = db?;
        let ck = cookie_val.as_deref()?;
        if method.eq_ignore_ascii_case("GET") {
            if let Ok(c) = api_session_cache().lock() {
                if let Some((at, sess)) = c.get(ck) {
                    if at.elapsed() < API_SESSION_TTL {
                        return Some(sess.clone());
                    }
                }
            }
        }
        let sess = store.restore_session_by_cookie(ck).ok().flatten();
        if let Ok(mut c) = api_session_cache().lock() {
            match &sess {
                Some(sv) => {
                    if c.len() > 8192 {
                        c.retain(|_, (at, _)| at.elapsed() < API_SESSION_TTL);
                    }
                    c.insert(ck.to_string(), (std::time::Instant::now(), sv.clone()));
                }
                None => {
                    c.remove(ck);
                }
            }
        }
        sess
    };

    let mut status_line = "200 OK";
    let mut set_cookie_header: Option<String> = None;

    if path.starts_with("/api/admin-center/") || path.starts_with("/api/theme-admin/") {
        let resp = crate::admin_center::handle(
            method,
            path,
            query,
            parsed.as_ref(),
            admin_cookie.as_deref(),
            client_ip,
            db,
            &rt.chat,
        );
        let payload = resp.body.to_string();
        let extra_cookie = match resp.set_cookie {
            Some(c) => format!("Set-Cookie: {}\r\n", c),
            None => String::new(),
        };
        return (resp.status_line, extra_cookie, payload, false);
    }

    let resp_json = match path {
        // ---- Phase 1: Auth & Session ----
        "/api/register" => {
            let allow_reg = crate::admin_center::load_events_config(db)
                .get("allowRegister")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if !allow_reg {
                status_line = "403 Forbidden";
                serde_json::json!({ "success": false, "message": "Admin tạm đóng chức năng đăng ký tài khoản mới." })
            } else if let (Some(store), Some(u), Some(p)) =
                (db, username_opt.as_deref(), password_opt.as_deref())
            {
                let contact = |key: &str| {
                    parsed
                        .as_ref()
                        .and_then(|body| body.get(key)?.as_str())
                        .unwrap_or("")
                };
                match store.register_with_contacts(u, p, contact("email"), contact("phone")) {
                    Ok(sess) => {
                        set_cookie_header = Some(format!(
                            "bb_session={}; Path=/; HttpOnly; SameSite=Lax",
                            sess.cookie
                        ));
                        serde_json::json!({
                            "success": true,
                            "username": sess.username,
                            "accountId": sess.profile_id,
                            "loginToken": sess.login_token
                        })
                    }
                    Err(msg) => serde_json::json!({ "success": false, "message": msg }),
                }
            } else {
                serde_json::json!({ "success": false, "message": "Thiếu tên tài khoản hoặc mật khẩu." })
            }
        }
        "/api/login" => {
            if let (Some(store), Some(u), Some(p)) =
                (db, username_opt.as_deref(), password_opt.as_deref())
            {
                match store.login(u, p, client_ip) {
                    Ok(sess) => {
                        // app.py: record_login, then check_admission (maintenance + online limit + FIFO queue).
                        let uname = sess.username.clone();
                        let adm = store
                            .with_conn(|c| {
                                crate::player_ops::record_login(c, &uname, client_ip);
                                Ok(crate::player_ops::check_admission(
                                    c, &uname, client_ip, true,
                                ))
                            })
                            .unwrap_or_else(|_| serde_json::json!({ "admitted": true }));
                        let cookie =
                            format!("bb_session={}; Path=/; HttpOnly; SameSite=Lax", sess.cookie);
                        if adm.get("admitted").and_then(|v| v.as_bool()) == Some(true) {
                            set_cookie_header = Some(cookie);
                            serde_json::json!({
                                "success": true,
                                "username": sess.username,
                                "accountId": sess.profile_id,
                                "loginToken": sess.login_token
                            })
                        } else {
                            if adm.get("queued").and_then(|v| v.as_bool()) == Some(true) {
                                set_cookie_header = Some(cookie);
                            }
                            let mut o = serde_json::json!({ "success": false });
                            o.as_object_mut()
                                .unwrap()
                                .extend(adm.as_object().cloned().unwrap_or_default());
                            o
                        }
                    }
                    Err(msg) => {
                        set_cookie_header = Some(
                            "bb_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax".to_string(),
                        );
                        serde_json::json!({ "success": false, "message": msg })
                    }
                }
            } else {
                let u = username_opt.unwrap_or_else(|| "local_pilot".to_string());
                serde_json::json!({
                    "success": true,
                    "username": u,
                    "loginToken": "rust-local-preview-token"
                })
            }
        }
        "/api/session" => {
            if let Some(store) = db {
                if let Some(ck) = cookie_val.as_deref() {
                    match store.restore_session_by_cookie(ck) {
                        Ok(Some(sess)) => {
                            if let Some(msg) = crate::player_features::is_blocked_by_maintenance(
                                store,
                                &sess.username,
                            ) {
                                status_line = "503 Service Unavailable";
                                serde_json::json!({
                                    "success": false,
                                    "authenticated": false,
                                    "maintenance": true,
                                    "message": msg
                                })
                            } else {
                                let choice =
                                    parsed.as_ref().and_then(|v| v.get("initialCharacterName"));
                                let result = if let Some(value) = choice {
                                    let expected =
                                        parsed.as_ref().and_then(|v| v["accountId"].as_u64());
                                    if method != "POST" || expected != Some(sess.profile_id) {
                                        Err("Tài khoản đã thay đổi. Hãy đăng nhập lại.".to_string())
                                    } else {
                                        store
                                            .choose_first_name(
                                                sess.profile_id,
                                                value.as_str().unwrap_or(""),
                                            )
                                            .map(|_| false)
                                    }
                                } else {
                                    store.first_name_pending(sess.profile_id)
                                };
                                match result {
                                    Ok(true) => serde_json::json!({
                                        "success": true, "authenticated": true,
                                        "username": sess.username, "accountId": sess.profile_id,
                                        "needsCharacterName": true
                                    }),
                                    Ok(false) => serde_json::json!({
                                        "success": true, "authenticated": true,
                                        "username": sess.username, "accountId": sess.profile_id,
                                        "loginToken": sess.login_token
                                    }),
                                    Err(message) => {
                                        serde_json::json!({"success": false, "message": message})
                                    }
                                }
                            }
                        }
                        _ => serde_json::json!({
                            "success": false,
                            "authenticated": false,
                            "message": "Phiên đăng nhập đã hết hạn."
                        }),
                    }
                } else {
                    serde_json::json!({
                        "success": false,
                        "authenticated": false,
                        "message": "Chưa đăng nhập."
                    })
                }
            } else {
                let u = username_opt.unwrap_or_else(|| "local_pilot".to_string());
                serde_json::json!({
                    "success": true,
                    "authenticated": true,
                    "username": u,
                    "loginToken": "rust-local-preview-token"
                })
            }
        }
        "/api/logout" => {
            if let (Some(store), Some(ck)) = (db, cookie_val.as_deref()) {
                if let Ok(Some(sess)) = store.restore_session_by_cookie(ck) {
                    let _ = store
                        .with_conn(|c| Ok(crate::player_ops::leave_queue(c, &sess.username, "")));
                }
                let _ = store.logout_cookie(ck);
            }
            if let Some(ck) = cookie_val.as_deref() {
                forget_api_session(ck);
            }
            set_cookie_header =
                Some("bb_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax".to_string());
            serde_json::json!({ "success": true })
        }

        // ---- Phase 2: Profile, Friends, Mastery, Balance ----
        "/api/player/profile" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let target_q = parse_query_param(query, "user")
                    .or_else(|| parse_query_param(query, "username"))
                    .or_else(|| parse_query_param(query, "name"))
                    .or_else(|| parse_query_param(query, "id"))
                    .unwrap_or_default();
                let target_pid: Option<(u64, String)> = if target_q.trim().is_empty() {
                    Some((sess.profile_id, sess.username.clone()))
                } else {
                    let q = target_q.trim().to_string();
                    store.with_conn(|c| {
                        let mut found: Option<(u64, String)> = if let Ok(num_id) = q.parse::<i64>() {
                            c.query_row(
                                "SELECT profile_id, username FROM characters WHERE profile_id=?1 LIMIT 1",
                                rusqlite::params![num_id],
                                |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?)),
                            )
                            .ok()
                        } else {
                            None
                        };
                        if found.is_none() {
                            found = c
                                .query_row(
                                    "SELECT profile_id, username FROM characters WHERE LOWER(username)=LOWER(?1) LIMIT 1",
                                    rusqlite::params![&q],
                                    |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?)),
                                )
                                .ok();
                        }
                        if found.is_none() {
                            if let Ok(mut stmt) = c.prepare("SELECT c.profile_id, c.username, w.state FROM characters c JOIN worlds w ON w.profile_id=c.profile_id") {
                                if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, String>(1)?, r.get::<_, String>(2)?))) {
                                    for (pid, uname, st) in rows.flatten() {
                                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&st) {
                                            if v.get("name").and_then(|x| x.as_str()).map_or(false, |n| n.eq_ignore_ascii_case(&q)) {
                                                found = Some((pid, uname));
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Ok(found)
                    }).ok().flatten()
                };
                match target_pid.and_then(|(pid, uname)| {
                    store
                        .load_profile(pid)
                        .ok()
                        .flatten()
                        .map(|p| (pid, uname, p))
                }) {
                    Some((pid, uname, prof)) => {
                        let online_ids = crate::gateway::online_profile_ids();
                        let my_friends = store.list_friends(&sess.username).unwrap_or_default();
                        let is_friend = my_friends.iter().any(|u| u.eq_ignore_ascii_case(&uname));
                        let (guild_name, guild_level, team_name, team_level) = store
                            .with_conn(|c| {
                                let row: Option<(String, String, i64)> = c
                                    .query_row(
                                        "SELECT g.name, g.data, COALESCE(m.team, 0) FROM guild_members m JOIN guilds g ON g.id = m.guild WHERE m.profile = ?1 LIMIT 1",
                                        rusqlite::params![pid as i64],
                                        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)),
                                    )
                                    .ok();
                                if let Some((gname, gdata, tid)) = row {
                                    let gv: serde_json::Value = serde_json::from_str(&gdata).unwrap_or_default();
                                    let glv = gv.get("level").and_then(|v| v.as_i64()).unwrap_or(1).max(1);
                                    let tname = if tid > 0 { format!("Đội #{}", tid) } else { String::new() };
                                    Ok((gname, glv, tname, if tid > 0 { 1 } else { 0 }))
                                } else {
                                    Ok((String::new(), 0, String::new(), 0))
                                }
                            })
                            .unwrap_or((String::new(), 0, String::new(), 0));
                        serde_json::json!({
                            "success": true,
                            "profile": prof,
                            "username": uname,
                            "profileId": pid,
                            "online": online_ids.contains(&pid),
                            "isFriend": is_friend,
                            "guildName": guild_name,
                            "guildLevel": guild_level,
                            "teamName": team_name,
                            "teamLevel": team_level,
                        })
                    }
                    None => {
                        status_line = "404 Not Found";
                        serde_json::json!({ "success": false, "message": "Không tìm thấy nhân vật." })
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/asset_blob" => {
            let b: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
            let rel = b.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let safe =
                resolve_safe_prefix_path(&format!("/rez/{}", rel.trim_start_matches('/')), "/rez/");
            let full = safe.map(|r| match rt.cfg.html5_root.parent() {
                Some(www) => www.join("rez").join(r),
                None => rt.cfg.html5_root.join("rez").join(r),
            });
            match full.and_then(|p| std::fs::read(p).ok()) {
                Some(bytes) => serde_json::json!({ "ok": true, "b64": base64_encode(&bytes) }),
                None => {
                    status_line = "404 Not Found";
                    serde_json::json!({ "ok": false, "message": "Asset not found" })
                }
            }
        }
        "/api/player/avatars" => match db {
            Some(store) => {
                let ids_raw = parse_query_param(query, "ids").unwrap_or_default();
                let mut map = serde_json::Map::new();
                let _ = store.with_conn(|conn| {
                    for part in ids_raw.split(',').take(20) {
                        let Ok(pid) = part.trim().parse::<u64>() else { continue };
                        if pid == 0 || pid >= 1_900_000_000 {
                            continue;
                        }
                        let url = avatar_url(conn, pid);
                        map.insert(pid.to_string(), serde_json::Value::String(url));
                    }
                    Ok(())
                });
                serde_json::json!({ "success": true, "avatars": map })
            }
            None => serde_json::json!({ "success": true, "avatars": {} }),
        },
        // Loading screen: who has which ping / guild skill, only for the caller's own match.
        "/api/player/loading" => match authed_session() {
            Some(sess) => {
                let room = crate::gateway::current_room_of_player(sess.profile_id).unwrap_or(0);
                // Avatars and ranks need the saved profile: asked once per match, not with every ping.
                let avatars = parse_query_param(query, "avatars").is_some();
                let mut players = serde_json::Map::new();
                for (id, guild_skill) in crate::engine::service::guild_commands_of_room(room) {
                    let pid = id as u64;
                    let (avatar, rank) = (avatars && pid < 1_900_000_000)
                        .then(|| {
                            db?.with_conn(|conn| {
                                Ok((avatar_url(conn, pid), crate::ranked::section_type_of(conn, pid)))
                            })
                            .ok()
                        })
                        .flatten()
                        .unzip();
                    players.insert(
                        id.to_string(),
                        serde_json::json!({
                            "ping": crate::gateway::ping_of(pid),
                            "guild_skill": guild_skill,
                            "avatar": avatar,
                            "rank": rank,
                        }),
                    );
                }
                serde_json::json!({ "success": true, "players": players })
            }
            None => serde_json::json!({ "success": false, "players": {} }),
        },
        "/api/player/friends" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let online_ids = crate::gateway::online_profile_ids();
                let raw_usernames = store.list_friends(&sess.username).unwrap_or_default();
                let mut friends_out = Vec::with_capacity(raw_usernames.len());
                for funame in raw_usernames {
                    let info: Option<(u64, String, u8, u32)> = store
                        .with_conn(|c| {
                            let row: Option<(i64, String)> = c
                                .query_row(
                                    "SELECT c.profile_id, w.state FROM characters c LEFT JOIN worlds w ON w.profile_id=c.profile_id WHERE LOWER(c.username)=LOWER(?1) LIMIT 1",
                                    rusqlite::params![&funame],
                                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1).unwrap_or_default())),
                                )
                                .ok();
                            Ok(row.map(|(pid, st_s)| {
                                let v: serde_json::Value = serde_json::from_str(&st_s).unwrap_or_else(|_| serde_json::json!({}));
                                let name = v.get("name").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).unwrap_or(&funame).to_string();
                                let lv = v.get("level").and_then(|x| x.as_u64()).unwrap_or(1) as u8;
                                let av = v.get("avatar").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                                (pid as u64, name, lv, av)
                            }))
                        })
                        .ok()
                        .flatten();
                    let (pid, name, level, avatar) = info.unwrap_or((0, funame.clone(), 1, 0));
                    let is_on = pid > 0 && online_ids.contains(&pid);
                    let st_str = if is_on {
                        if crate::gateway::current_room_of_player(pid).is_some() {
                            "room"
                        } else {
                            "lobby"
                        }
                    } else {
                        "offline"
                    };
                    friends_out.push(serde_json::json!({
                        "username": funame,
                        "name": name,
                        "profile_id": pid,
                        "profileId": pid,
                        "account_id": pid,
                        "level": level,
                        "avatar": avatar,
                        "avatar_id": avatar,
                        "online": is_on,
                        "status": st_str,
                        "can_invite": st_str == "lobby",
                    }));
                }
                serde_json::json!({ "success": true, "friends": friends_out })
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/player/friend/add" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let raw_target = parsed
                    .as_ref()
                    .and_then(|v| {
                        v.get("target")
                            .or_else(|| v.get("friend"))
                            .or_else(|| v.get("username"))
                            .or_else(|| v.get("user"))
                            .and_then(|x| x.as_str())
                    })
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let resolved_uname = store
                    .with_conn(|c| {
                        if let Ok(u) = c.query_row(
                            "SELECT username FROM characters WHERE LOWER(username)=LOWER(?1) LIMIT 1",
                            rusqlite::params![&raw_target],
                            |r| r.get::<_, String>(0),
                        ) {
                            return Ok(u);
                        }
                        if let Ok(mut stmt) = c.prepare("SELECT c.username, w.state FROM characters c JOIN worlds w ON w.profile_id=c.profile_id") {
                            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                                for (u, st) in rows.flatten() {
                                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&st) {
                                        if v.get("name").and_then(|x| x.as_str()).map_or(false, |n| n.eq_ignore_ascii_case(&raw_target)) {
                                            return Ok(u);
                                        }
                                    }
                                }
                            }
                        }
                        Ok(raw_target.clone())
                    })
                    .unwrap_or(raw_target);
                match store.add_friend(&sess.username, &resolved_uname) {
                    Ok(()) => serde_json::json!({
                        "success": true,
                        "isFriend": true,
                        "friend": resolved_uname,
                        "message": format!("Đã kết bạn với {}!", resolved_uname),
                    }),
                    Err(e) => {
                        status_line = "400 Bad Request";
                        serde_json::json!({ "success": false, "isFriend": false, "message": e })
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/player/friend/remove" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let raw_target = parsed
                    .as_ref()
                    .and_then(|v| {
                        v.get("target")
                            .or_else(|| v.get("friend"))
                            .or_else(|| v.get("username"))
                            .or_else(|| v.get("user"))
                            .and_then(|x| x.as_str())
                    })
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let removed = store
                    .remove_friend(&sess.username, &raw_target)
                    .unwrap_or(0);
                serde_json::json!({
                    "success": true,
                    "isFriend": false,
                    "removed": removed,
                    "message": format!("Đã hủy kết bạn với {}.", raw_target),
                })
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/tank-mastery/tanks" => match db {
            Some(store) => {
                let self_pid = authed_session().map(|s| s.profile_id);
                let tanks = store.list_mastery_tanks_catalog(self_pid);
                serde_json::json!({ "success": true, "tanks": tanks })
            }
            None => serde_json::json!({ "success": true, "tanks": [] }),
        },
        "/api/tank-mastery/leaderboard" => match db {
            Some(store) => {
                let tid = parse_query_param(query, "tank_id")
                    .or_else(|| parse_query_param(query, "tankId"))
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(10000001);
                let page = parse_query_param(query, "page")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(1);
                let limit = parse_query_param(query, "limit")
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(10);
                let self_pid = authed_session().map(|s| s.profile_id);
                store
                    .tank_mastery_leaderboard(tid, page, limit, self_pid)
                    .unwrap_or_else(|_| serde_json::json!({ "success": true, "total": 0, "page": 1, "rows": [] }))
            }
            None => serde_json::json!({ "success": true, "total": 0, "page": 1, "rows": [] }),
        },
        "/api/tank-mastery/badge" => match db {
            Some(store) => {
                let pid = parse_query_param(query, "profile_id")
                    .or_else(|| parse_query_param(query, "profileId"))
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| authed_session().map(|s| s.profile_id))
                    .unwrap_or(0);
                let tid = parse_query_param(query, "tank_id")
                    .or_else(|| parse_query_param(query, "tankId"))
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0);
                let badge = store.tank_mastery_top_badge(pid, tid);
                serde_json::json!({ "success": true, "badge": badge })
            }
            None => serde_json::json!({ "success": true, "badge": null }),
        },
        "/api/tank-mastery/badges" => match db {
            Some(store) => {
                let mut pairs: Vec<(u64, u32)> = Vec::new();
                if let Some(arr) = parsed.as_ref().and_then(|v| v.get("pairs")?.as_array()) {
                    for item in arr {
                        let pid = item
                            .get("profileId")
                            .or_else(|| item.get("profile_id"))
                            .and_then(|x| x.as_u64())
                            .unwrap_or(0);
                        let tid = item
                            .get("tankId")
                            .or_else(|| item.get("tank_id"))
                            .and_then(|x| x.as_u64())
                            .unwrap_or(0) as u32;
                        if pid > 0 && tid > 0 {
                            pairs.push((pid, tid));
                        }
                    }
                }
                let badges = store.tank_mastery_badges_batch(&pairs);
                serde_json::json!({ "success": true, "badges": badges })
            }
            None => serde_json::json!({ "success": true, "badges": {} }),
        },
        "/api/music/playlist" => {
            if let Some(raw) = db.and_then(|s| s.get_setting("music_playlist_json").ok().flatten())
            {
                let mut v: serde_json::Value = serde_json::from_str(&raw)
                    .unwrap_or_else(|_| serde_json::json!({ "success": true, "tracks": [] }));
                if let Some(arr) = v.get_mut("tracks").and_then(|x| x.as_array_mut()) {
                    arr.retain(|t| t.get("enabled").and_then(|b| b.as_bool()).unwrap_or(true));
                    arr.sort_by_key(|t| t.get("order").and_then(|n| n.as_i64()).unwrap_or(9999));
                }
                v
            } else {
                serde_json::json!({ "success": true, "enabled": true, "defaultVolume": 0.35, "tracks": [] })
            }
        }
        "/api/chat/messages" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let prof = store.load_profile(sess.profile_id).ok().flatten();
                let gid = store.guild_id_for_profile(sess.profile_id);
                let ident = crate::chat::ChatIdentity {
                    username: sess.username.clone(),
                    name: prof
                        .as_ref()
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| sess.username.clone()),
                    profile_id: sess.profile_id,
                    level: prof.as_ref().map(|p| p.level).unwrap_or(1),
                    avatar: prof.as_ref().map(|p| p.avatar_id).unwrap_or(0),
                    guild_id: gid,
                };
                let since = parse_query_param(query, "since")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                let live_seat =
                    crate::gateway::seat_of_player(sess.profile_id);
                let (msgs, last_id, online, _) =
                    rt.chat.list_messages_for_room(&ident, since, live_seat);
                let (_, active_ann) = rt.chat.get_active_announcement();
                serde_json::json!({
                    "success": true,
                    "self": ident,
                    "lastId": last_id,
                    "messages": msgs,
                    "online": online,
                    "announcement": active_ann
                })
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập để sử dụng kênh chat." })
            }
        },
        "/api/chat/online" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let prof = store.load_profile(sess.profile_id).ok().flatten();
                let gid = store.guild_id_for_profile(sess.profile_id);
                let ident = crate::chat::ChatIdentity {
                    username: sess.username.clone(),
                    name: prof
                        .as_ref()
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| sess.username.clone()),
                    profile_id: sess.profile_id,
                    level: prof.as_ref().map(|p| p.level).unwrap_or(1),
                    avatar: prof.as_ref().map(|p| p.avatar_id).unwrap_or(0),
                    guild_id: gid,
                };
                let online = rt.chat.touch_online(&ident);
                serde_json::json!({ "success": true, "self": ident, "online": online, "players": online })
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập." })
            }
        },
        "/api/chat/send" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let prof = store.load_profile(sess.profile_id).ok().flatten();
                let gid = store.guild_id_for_profile(sess.profile_id);
                let ident = crate::chat::ChatIdentity {
                    username: sess.username.clone(),
                    name: prof
                        .as_ref()
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| sess.username.clone()),
                    profile_id: sess.profile_id,
                    level: prof.as_ref().map(|p| p.level).unwrap_or(1),
                    avatar: prof.as_ref().map(|p| p.avatar_id).unwrap_or(0),
                    guild_id: gid,
                };
                let channel = parsed
                    .as_ref()
                    .and_then(|v| v.get("channel")?.as_str())
                    .unwrap_or("world");
                let text = parsed
                    .as_ref()
                    .and_then(|v| v.get("text")?.as_str())
                    .unwrap_or("");
                let target = parsed.as_ref().and_then(|v| v.get("target")?.as_str());
                let live_seat =
                    crate::gateway::seat_of_player(sess.profile_id);
                // Opponents stay anonymous while tanks are banned and picked.
                let sent = if channel == "room" && crate::rank_draft::running(live_seat.0) {
                    Err("Chat 2 đội mở khi vào màn hình chờ trận.".to_string())
                } else {
                    rt.chat
                        .send_message_with_room(&ident, channel, text, target, live_seat)
                };
                match sent {
                    Ok(msg) => serde_json::json!({ "success": true, "message": msg }),
                    Err(e) => {
                        status_line = "400 Bad Request";
                        serde_json::json!({ "success": false, "message": e })
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập để gửi tin nhắn." })
            }
        },
        "/api/pve/stages" => serde_json::json!({
            "success": true,
            "total": crate::pve::all_stages().len(),
            "stages": crate::pve::all_stages(),
        }),
        "/api/pve/stamina" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let st = crate::pve::load_pve_state(store, sess.profile_id);
                serde_json::json!({
                    "success": true,
                    "stamina": st.stamina,
                    "maxStamina": crate::pve::MAX_STAMINA,
                    "clears": st.clears,
                    "stars": st.stars,
                })
            }
            _ => {
                serde_json::json!({ "success": true, "stamina": crate::pve::MAX_STAMINA, "maxStamina": crate::pve::MAX_STAMINA })
            }
        },
        "/api/pve/sweep/status" => match (db, authed_session()) {
            (Some(store), Some(sess)) => crate::pve::sweep_status(store, sess.profile_id),
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/pve/sweep" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let map_id = parsed
                    .as_ref()
                    .and_then(|v| v.get("mapId").or_else(|| v.get("map_id"))?.as_u64())
                    .unwrap_or(201) as u32;
                let diff_str = parsed
                    .as_ref()
                    .and_then(|v| {
                        v.get("difficulty").and_then(|d| {
                            d.as_str()
                                .map(|s| s.to_string())
                                .or_else(|| d.as_u64().map(|n| n.to_string()))
                        })
                    })
                    .unwrap_or_else(|| "normal".to_string());
                let times = parsed
                    .as_ref()
                    .and_then(|v| v.get("times").or_else(|| v.get("count"))?.as_u64())
                    .unwrap_or(1) as u32;
                let res =
                    crate::pve::sweep_stage_v2(store, sess.profile_id, map_id, &diff_str, times);
                if res
                    .get("success")
                    .and_then(|b| b.as_bool())
                    .unwrap_or(false)
                {
                    if let Some(gw) = crate::runtime::gateway() {
                        if let (Some(nl), Some(ne)) = (
                            res.get("newLevel").and_then(|v| v.as_i64()),
                            res.get("newExp").and_then(|v| v.as_i64()),
                        ) {
                            for pkt in crate::match_rewards::level_update_packets(nl, ne) {
                                gw.send_to_peer(
                                    sess.profile_id,
                                    crate::gateway::PeerEvent::SendFrame(pkt),
                                );
                            }
                        }
                        if let Ok(Some(w)) =
                            store.with_conn(|c| Ok(crate::py_storage::read_wallet(c, sess.profile_id)))
                        {
                            let cur = crate::db::CurrencyState {
                                cash: w[0],
                                golden: w[1],
                                silver: w[2],
                                honor: w[3],
                                crystal: w[4],
                                present_point: w[5],
                            };
                            gw.send_to_peer(
                                sess.profile_id,
                                crate::gateway::PeerEvent::SendFrame(
                                    crate::sixcube::encode_s1039_currency_updated(&cur),
                                ),
                            );
                        }
                        gw.send_to_peer(
                            sess.profile_id,
                            crate::gateway::PeerEvent::SendFrame(
                                crate::pve::encode_s1027_pve_thew(store, sess.profile_id),
                            ),
                        );
                        for cid in [2u32, 3u32] {
                            let bag = store.load_bag_container(sess.profile_id, cid);
                            gw.send_to_peer(
                                sess.profile_id,
                                crate::gateway::PeerEvent::SendFrame(
                                    crate::sixcube::encode_s1100_container_rows(cid, &bag),
                                ),
                            );
                        }
                    }
                } else {
                    status_line = "400 Bad Request";
                }
                res
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/world-boss/status" => rt.world_boss.status_json(),
        "/api/world-boss/attack" => match authed_session() {
            Some(sess) => {
                let dmg = parsed
                    .as_ref()
                    .and_then(|v| v.get("damage")?.as_i64())
                    .unwrap_or(1000);
                rt.world_boss
                    .record_attack(sess.profile_id, &sess.username, dmg)
            }
            None => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/tank-balance" => crate::tank_balance::public_snapshot(db),

        // ---- Phase 3: Shop Query (/capi/*) & Atomic Purchase / Upgrade ----
        "/capi/normalshopquery.php" => crate::admin_center::public_shop_catalog_json(db),
        "/api/cosmetic-shop" => crate::admin_center::public_cosmetic_shop_json(db),
        "/goodsshopquery.php" => {
            let tab = parse_query_param(query, "tab")
                .or_else(|| parse_query_param(query, "type"))
                .and_then(|s| s.parse::<u32>().ok());
            let page = parse_query_param(query, "page")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(1);
            let limit = parse_query_param(query, "limit")
                .or_else(|| parse_query_param(query, "pagesize"))
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(24);
            crate::admin_center::query_shop_json(db, tab, page, limit)
        }
        "/api/exchange/tank-items" => match (db, authed_session()) {
            (Some(store), Some(sess)) => crate::tank_exchange::list(store, sess.profile_id),
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/exchange/tank-item" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let tank_id = parsed
                    .as_ref()
                    .and_then(|v| v.get("tankId")?.as_u64())
                    .unwrap_or(0) as u32;
                match crate::tank_exchange::exchange(store, sess.profile_id, tank_id) {
                    Ok(v) => {
                        crate::runtime::push_wallet_sync(store, sess.profile_id, true);
                        crate::runtime::push_garage_sync(store, sess.profile_id);
                        v
                    }
                    Err(e) => {
                        status_line = "400 Bad Request";
                        serde_json::json!({ "success": false, "message": e })
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/shop/open-box" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let box_id = parsed
                    .as_ref()
                    .and_then(|v| v.get("itemId").or_else(|| v.get("boxId"))?.as_u64())
                    .unwrap_or(0) as u32;
                let qty = parsed
                    .as_ref()
                    .and_then(|v| v.get("quantity").or_else(|| v.get("count"))?.as_u64())
                    .unwrap_or(1) as u32;
                match crate::gacha::open_box_atomic(store, sess.profile_id, box_id, qty, None) {
                    Ok(rec) => {
                        crate::runtime::push_wallet_sync(store, sess.profile_id, true);
                        serde_json::json!({ "success": true, "receipt": rec })
                    }
                    Err(e) => {
                        status_line = "400 Bad Request";
                        serde_json::json!({ "success": false, "message": e })
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/ranked/record" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let outcome = match parsed
                    .as_ref()
                    .and_then(|v| v.get("outcome")?.as_str())
                    .unwrap_or("win")
                {
                    "loss" => crate::ranked::RankOutcome::Loss,
                    "draw" => crate::ranked::RankOutcome::Draw,
                    _ => crate::ranked::RankOutcome::Win,
                };
                let forfeit = parsed
                    .as_ref()
                    .and_then(|v| v.get("forfeit")?.as_bool())
                    .unwrap_or(false);
                match crate::ranked::record_ranked_match(
                    store,
                    sess.profile_id,
                    outcome,
                    forfeit,
                    None,
                ) {
                    Ok(res) => serde_json::json!({ "success": true, "ranked": res }),
                    Err(e) => {
                        status_line = "400 Bad Request";
                        serde_json::json!({ "success": false, "message": e })
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/shop/buy" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let goods_id = parsed
                    .as_ref()
                    .and_then(|v| v.get("goodsId").or_else(|| v.get("goods_id"))?.as_u64())
                    .unwrap_or(0);
                let coin_type = parsed
                    .as_ref()
                    .and_then(|v| v.get("coinType").or_else(|| v.get("coin_type"))?.as_u64())
                    .unwrap_or(1) as u8;
                let qty = parsed
                    .as_ref()
                    .and_then(|v| v.get("quantity").or_else(|| v.get("count"))?.as_i64())
                    .unwrap_or(1) as i32;
                let req_id = parsed
                    .as_ref()
                    .and_then(|v| v.get("requestId").or_else(|| v.get("request_id"))?.as_str());
                match store.purchase_shop_offer(sess.profile_id, goods_id, coin_type, qty, req_id) {
                    Ok(rec) => {
                        crate::runtime::push_wallet_sync(store, sess.profile_id, true);
                        serde_json::json!({ "success": true, "receipt": rec })
                    }
                    Err(e) => serde_json::json!({ "success": false, "message": e }),
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/garage/upgrade" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let tank_id = parsed
                    .as_ref()
                    .and_then(|v| v.get("tankId").or_else(|| v.get("tank_id"))?.as_u64())
                    .unwrap_or(0) as u32;
                match store.upgrade_tank(sess.profile_id, tank_id) {
                    Ok((tank, currency)) => {
                        crate::runtime::push_wallet_sync(store, sess.profile_id, false);
                        serde_json::json!({ "success": true, "tank": tank, "currency": currency })
                    }
                    Err(e) => serde_json::json!({ "success": false, "message": e }),
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },

        // ---- Phase 4: Events, Theme, Christmas, Giftcode & Admin Center ----
        "/api/lobby-theme" => build_public_lobby_theme_payload(db),
        "/api/lobby-events-config" => {
            let mut val = crate::admin_center::load_events_config(db);
            if let Some(obj) = val.as_object_mut() {
                obj.insert("success".to_string(), serde_json::json!(true));
            }
            val
        }
        "/health" => {
            let db_ok = db.map(|s| s.quick_check().is_ok()).unwrap_or(false);
            serde_json::json!({ "ok": true, "engine": "bangbang-rust", "db": db_ok })
        }
        "/api/perf" => serde_json::json!({ "success": true, "engine": "bangbang-rust" }),
        "/api/login-queue/status" | "/api/login-queue/leave" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let uname = sess.username.clone();
                if path.ends_with("/leave") {
                    let tok = parsed
                        .as_ref()
                        .and_then(|v| v.get("token"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let _ =
                        store.with_conn(|c| Ok(crate::player_ops::leave_queue(c, &uname, &tok)));
                    serde_json::json!({ "success": true })
                } else {
                    let tok = parse_query_param(query, "token").unwrap_or_default();
                    let mut res = store
                        .with_conn(|c| {
                            Ok(crate::player_ops::poll_queue(c, &uname, &tok, client_ip))
                        })
                        .unwrap_or_else(|e| serde_json::json!({ "success": false, "message": e }));
                    if res.get("admitted").and_then(|v| v.as_bool()) == Some(true) {
                        if let Some(ck) = cookie_val.as_deref() {
                            if let Ok(Some(s2)) = store.restore_session_by_cookie(ck) {
                                res["session"] = serde_json::json!({
                                    "success": true, "username": s2.username, "accountId": s2.profile_id, "loginToken": s2.login_token,
                                    "needsCharacterName": store.first_name_pending(s2.profile_id).unwrap_or(true)
                                });
                            }
                        }
                    }
                    res
                }
            }
            (_, None) if path.ends_with("/leave") => serde_json::json!({ "success": true }),
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Phiên đăng nhập đã hết hạn." })
            }
        },
        "/api/battle/surrender/status" => match authed_session() {
            Some(sess) => crate::surrender::surrender_status(sess.profile_id),
            None => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập lại." })
            }
        },
        "/api/battle/surrender/start" => match authed_session() {
            Some(sess) => match crate::surrender::surrender_start(sess.profile_id) {
                Ok(v) => v,
                Err(msg) => {
                    status_line = "400 Bad Request";
                    serde_json::json!({ "success": false, "message": msg })
                }
            },
            None => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập lại." })
            }
        },
        "/api/battle/surrender/vote" => match authed_session() {
            Some(sess) => {
                let agree = parsed
                    .as_ref()
                    .and_then(|v| v.get("agree")?.as_bool())
                    .unwrap_or(false);
                match crate::surrender::surrender_vote(sess.profile_id, agree) {
                    Ok(v) => v,
                    Err(msg) => {
                        status_line = "400 Bad Request";
                        serde_json::json!({ "success": false, "message": msg })
                    }
                }
            }
            None => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập lại." })
            }
        },
        "/api/ranked/teams" => match authed_session() {
            Some(_) => serde_json::json!({
                "success": true,
                "teams": crate::surrender::list_ranked_teams()
            }),
            None => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập lại." })
            }
        },
        "/api/player/guild-members" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let (in_guild, members) = store.list_guild_members(sess.profile_id);
                serde_json::json!({ "success": true, "inGuild": in_guild, "members": members })
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/bots/get" | "/api/bots/save" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let res = if path.ends_with("/save") {
                    let body_v = parsed.clone().unwrap_or_else(|| serde_json::json!({}));
                    crate::bot_setup::save_setup(store, sess.profile_id, &body_v)
                } else {
                    Ok(crate::bot_setup::load_setup(store, sess.profile_id))
                };
                match res {
                    Ok(setup) => serde_json::json!({
                        "success": true,
                        "setup": setup,
                        "tanks": crate::bot_setup::ai_tank_names()
                    }),
                    Err(msg) => {
                        status_line = "400 Bad Request";
                        serde_json::json!({ "success": false, "message": msg })
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Đăng nhập lại để thiết lập trận." })
            }
        },
        "/api/vip/status" | "/api/vip/buy" | "/api/vip/claim" => match (db, authed_session()) {
            // player_actions.handle (VIP SYSTEM)
            (Some(store), Some(sess)) => {
                let pid = sess.profile_id;
                let b = parsed.clone().unwrap_or_else(|| serde_json::json!({}));
                let res = store.with_conn(|c| match path {
                    "/api/vip/status" => Ok(crate::vip::status(c, pid)),
                    "/api/vip/buy" => crate::vip::buy(
                        c,
                        pid,
                        b.get("packageId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("vip_month"),
                    ),
                    _ => crate::vip::claim(
                        c,
                        pid,
                        b.get("level")
                            .and_then(|v| {
                                v.as_i64()
                                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                            })
                            .unwrap_or(0),
                    ),
                });
                match res {
                    Ok((code, v)) => {
                        if code == 200 && path != "/api/vip/status" {
                            crate::runtime::push_wallet_sync(store, pid, true);
                        }
                        status_line = match code {
                            200 => "200 OK",
                            404 => "404 Not Found",
                            409 => "409 Conflict",
                            _ => "400 Bad Request",
                        };
                        v
                    }
                    Err(e) => {
                        status_line = "500 Internal Server Error";
                        serde_json::json!({ "success": false, "message": e })
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập lại." })
            }
        },
        "/api/inventory/move" | "/api/inventory/sort" | "/api/inventory/material-exchange" => {
            match (db, authed_session()) {
                // player_actions.handle (bag move/sort) + material_exchange
                (Some(store), Some(sess)) => {
                    let pid = sess.profile_id;
                    let b = parsed.clone().unwrap_or_else(|| serde_json::json!({}));
                    let n = |k: &str, d: i64| {
                        b.get(k)
                            .and_then(|v| {
                                v.as_i64()
                                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                            })
                            .unwrap_or(d)
                    };
                    let res = store.with_conn(|c| match path {
                        "/api/inventory/move" => crate::inventory_actions::move_item(
                            c,
                            pid,
                            n("container", 2),
                            n("fromSlot", -1),
                            n("toSlot", -1),
                        ),
                        "/api/inventory/sort" => {
                            crate::inventory_actions::sort(c, pid, n("container", 2))
                        }
                        _ if method == "POST" => {
                            let rid = b
                                .get("recipeId")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let cnt = b.get("count").cloned().unwrap_or(serde_json::json!(1));
                            Ok(
                                match crate::inventory_actions::material_execute(c, pid, &rid, &cnt)
                                {
                                    Ok(v) => (200, v),
                                    Err(m) => {
                                        (400, serde_json::json!({ "success": false, "message": m }))
                                    }
                                },
                            )
                        }
                        _ => Ok((200, crate::inventory_actions::material_status(c, pid))),
                    });
                    match res {
                        Ok((code, v)) => {
                            status_line = match code {
                                200 => "200 OK",
                                404 => "404 Not Found",
                                _ => "400 Bad Request",
                            };
                            v
                        }
                        Err(e) => {
                            status_line = "500 Internal Server Error";
                            serde_json::json!({ "success": false, "message": e })
                        }
                    }
                }
                _ => {
                    status_line = "401 Unauthorized";
                    serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập lại." })
                }
            }
        }
        "/api/player/progression"
        | "/api/player/achievement/claim"
        | "/api/player/spray/equip"
        | "/api/player/medal/upgrade"
        | "/api/player/medal/equip"
        | "/api/player/quests"
        | "/api/player/quests/claim"
        | "/api/player/wheel"
        | "/api/player/wheel/spin"
        | "/api/player/wheel/bubble"
        | "/api/player/wheel/buy" => match (db, authed_session()) {
            // player_actions.handle → progression_extras
            (Some(store), Some(sess)) => {
                let pid = sess.profile_id;
                let b = parsed.clone().unwrap_or_else(|| serde_json::json!({}));
                let s = |k: &str| {
                    b.get(k)
                        .and_then(|v| {
                            v.as_str()
                                .map(|s| s.to_string())
                                .or_else(|| v.as_i64().map(|n| n.to_string()))
                        })
                        .unwrap_or_default()
                };
                let n = |k: &str, d: i64| {
                    b.get(k)
                        .and_then(|v| {
                            v.as_i64()
                                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                        })
                        .unwrap_or(d)
                };
                use crate::progression as pg;
                let res = store.with_conn(|c| match path {
                    "/api/player/progression" => Ok(pg::progression_snapshot(c, pid)),
                    "/api/player/achievement/claim" => pg::claim_achievement(c, pid, &s("id")),
                    "/api/player/spray/equip" => pg::equip_spray(c, pid, n("spray_id", 0)),
                    "/api/player/medal/upgrade" => Ok(serde_json::json!({
                        "success": false,
                        "message": "Tính năng nâng huân chương tank đã được loại bỏ.",
                    })),
                    "/api/player/medal/equip" => pg::equip_medal(c, pid, &s("medal_id")),
                    "/api/player/quests" => pg::quests_snapshot(c, pid),
                    "/api/player/quests/claim" => pg::claim_quest(c, pid, &s("id")),
                    "/api/player/wheel" => Ok(pg::wheel_status(c, pid)),
                    "/api/player/wheel/spin" => pg::wheel_spin(
                        c,
                        pid,
                        n("count", 1),
                        b.get("vip").map_or(false, |v| {
                            v.as_bool().unwrap_or(v.as_i64().unwrap_or(0) != 0)
                        }),
                    ),
                    "/api/player/wheel/bubble" => {
                        let a = s("action");
                        pg::wheel_exchange_bubble(c, pid, if a.is_empty() { "equip" } else { &a })
                    }
                    _ => pg::wheel_buy_balls(c, pid, n("count", 1)),
                });
                match res {
                    Ok(v) => {
                        if v.get("success").and_then(|x| x.as_bool()) == Some(false) {
                            status_line = "400 Bad Request";
                        } else if !matches!(
                            path,
                            "/api/player/progression" | "/api/player/quests" | "/api/player/wheel"
                        ) {
                            crate::runtime::push_wallet_sync(store, pid, true);
                        }
                        v
                    }
                    Err(e) => {
                        status_line = "500 Internal Server Error";
                        serde_json::json!({ "success": false, "message": e })
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập lại." })
            }
        },
        "/api/chill/status"
        | "/api/chill/claim-tickets"
        | "/api/chill/spin"
        | "/api/chill/exchange" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let pid = sess.profile_id;
                let res = store.with_conn(|c| {
                    Ok(match path {
                        "/api/chill/status" => Ok(crate::chill_event::status_payload(c, pid)),
                        "/api/chill/claim-tickets" => {
                            let kind = parsed
                                .as_ref()
                                .and_then(|v| v.get("kind").and_then(|s| s.as_str()))
                                .unwrap_or("daily");
                            crate::chill_event::claim_tickets(c, pid, kind)
                        }
                        "/api/chill/spin" => {
                            let count = parsed
                                .as_ref()
                                .and_then(|v| v.get("count").and_then(|n| n.as_i64()))
                                .unwrap_or(1);
                            crate::chill_event::spin(c, pid, count)
                        }
                        _ => {
                            let oid = parsed
                                .as_ref()
                                .and_then(|v| v.get("offerId").and_then(|s| s.as_str()))
                                .unwrap_or("");
                            crate::chill_event::exchange(c, pid, oid)
                        }
                    })
                });
                match res {
                    Ok(Ok(v)) => {
                        if path != "/api/chill/status" {
                            crate::runtime::push_wallet_sync(store, pid, true);
                        }
                        v
                    }
                    Ok(Err(msg)) | Err(msg) => {
                        status_line = "400 Bad Request";
                        serde_json::json!({ "success": false, "message": msg })
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập lại." })
            }
        },
        "/api/christmas/status"
        | "/api/christmas/match-reward"
        | "/api/christmas/exchange"
        | "/api/christmas/ack" => {
            // match_rewards.handle: every route needs the session.
            match (db, authed_session()) {
                (Some(store), Some(sess)) => {
                    let pid = sess.profile_id;
                    let res = store.with_conn(|c| {
                        Ok(match path {
                            "/api/christmas/status" => {
                                Ok(crate::match_rewards::status_payload(c, pid))
                            }
                            "/api/christmas/match-reward" => {
                                let mu = parse_query_param(query, "matchUuid").unwrap_or_default();
                                Ok(crate::match_rewards::match_reward_payload(c, pid, &mu))
                            }
                            "/api/christmas/exchange" => {
                                let b = parsed.clone().unwrap_or_else(|| serde_json::json!({}));
                                let oid = ["recipeId", "exchangeId", "offerId"]
                                    .iter()
                                    .find_map(|k| {
                                        b.get(*k)
                                            .and_then(|v| v.as_str())
                                            .filter(|s| !s.trim().is_empty())
                                    })
                                    .unwrap_or("")
                                    .to_string();
                                let exp = b
                                    .get("expectedItemId")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                crate::match_rewards::exchange_offer(c, pid, &oid, exp)
                            }
                            _ => {
                                let ids = parsed
                                    .as_ref()
                                    .and_then(|v| v.get("ids"))
                                    .and_then(|v| v.as_array())
                                    .cloned();
                                crate::match_rewards::ack_notices(c, pid, ids.as_deref())
                            }
                        })
                    });
                    match res {
                        Ok(Ok(v)) => {
                            if path == "/api/christmas/exchange" {
                                crate::runtime::push_wallet_sync(store, pid, true);
                            }
                            v
                        }
                        Ok(Err(msg)) | Err(msg) => {
                            status_line = "400 Bad Request";
                            serde_json::json!({ "success": false, "message": msg })
                        }
                    }
                }
                _ => {
                    status_line = "401 Unauthorized";
                    serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập lại." })
                }
            }
        }
        "/api/giftcode" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let code = parsed
                    .as_ref()
                    .and_then(|v| v.get("code")?.as_str())
                    .unwrap_or("");
                let resp = crate::admin_center::redeem_public_giftcode(store, &sess.username, code);
                if resp.status_line == "200 OK" {
                    crate::runtime::push_wallet_sync(store, sess.profile_id, true);
                    crate::runtime::push_mailbox_unread(store, sess.profile_id);
                }
                status_line = resp.status_line;
                resp.body
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Vui lòng đăng nhập lại để sử dụng Gift Code." })
            }
        },
        "/api/events/state" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let (claimed, login_days, today) = store
                    .with_conn(|c| Ok(touch_and_load_event_state(c, sess.profile_id)))
                    .unwrap_or_else(|_| (serde_json::Map::new(), 1, vn_today_ymd()));
                serde_json::json!({
                    "success": true,
                    "claimed": serde_json::Value::Object(claimed),
                    "login_days": login_days,
                    "today": today,
                })
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/events/claim" => match (db, authed_session()) {
            (Some(store), Some(sess)) => {
                let kind = parsed
                    .as_ref()
                    .and_then(|v| v.get("kind")?.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let tier_id = parsed
                    .as_ref()
                    .and_then(|v| v.get("id")?.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let claim_key = format!("{}:{}", kind, tier_id);
                let (need_level, add_cash, add_silver, add_gift, bonus_items): (
                    i64,
                    i64,
                    i64,
                    i64,
                    &[(u32, i64, u32)],
                ) = match (kind.as_str(), tier_id.as_str()) {
                    // Quà Trưởng Thành: Bạc 1.000.000→10.000.000 + Xu Vàng 1.000→10.000 + Xu Khóa 1.000→10.000 + Trứng Tank Ngẫu Nhiên
                    ("growth", "lv5") => (
                        5,
                        1_000,
                        1_000_000,
                        1_000,
                        &[(crate::gacha::MYSTERY_TANK_EGG_ID, 1, 2)],
                    ),
                    ("growth", "lv10") => (
                        10,
                        2_000,
                        2_000_000,
                        2_000,
                        &[(crate::gacha::MYSTERY_TANK_EGG_ID, 1, 2)],
                    ),
                    ("growth", "lv15") => (
                        15,
                        3_500,
                        3_500_000,
                        3_500,
                        &[(crate::gacha::MYSTERY_TANK_EGG_ID, 2, 2)],
                    ),
                    ("growth", "lv20") => (
                        20,
                        5_000,
                        5_000_000,
                        5_000,
                        &[(crate::gacha::MYSTERY_TANK_EGG_ID, 2, 2)],
                    ),
                    ("growth", "lv25") => (
                        25,
                        7_500,
                        7_500_000,
                        7_500,
                        &[(crate::gacha::MYSTERY_TANK_EGG_ID, 3, 2)],
                    ),
                    ("growth", "lv30") => (
                        30,
                        10_000,
                        10_000_000,
                        10_000,
                        &[(crate::gacha::MYSTERY_TANK_EGG_ID, 5, 2)],
                    ),
                    // Quà Tân Thủ: mỗi ngày 1.000 Xu Thường + 1.000 Xu Khóa + đồ nâng cấp Tank; ngày cuối (30) 10.000 Xu Thường + 10.000 Xu Khóa!
                    ("newbie", "1") => (
                        0,
                        1_000,
                        50_000,
                        1_000,
                        &[(3000001, 100, 3), (3000147, 10, 3), (3000148, 10, 3)],
                    ),
                    ("newbie", "2") => (
                        0,
                        1_000,
                        80_000,
                        1_000,
                        &[(3000002, 120, 3), (3000148, 15, 3), (3000147, 15, 3)],
                    ),
                    ("newbie", "3") => (
                        0,
                        1_000,
                        100_000,
                        1_000,
                        &[(3000003, 150, 3), (3000148, 20, 3), (3000147, 20, 3)],
                    ),
                    ("newbie", "4") => (
                        0,
                        1_000,
                        120_000,
                        1_000,
                        &[(3000004, 180, 3), (3000148, 25, 3), (3000147, 25, 3)],
                    ),
                    ("newbie", "5") => (
                        0,
                        1_000,
                        150_000,
                        1_000,
                        &[(3000005, 200, 3), (3000006, 15, 3), (3000148, 30, 3)],
                    ),
                    ("newbie", "6") => (
                        0,
                        1_000,
                        180_000,
                        1_000,
                        &[(3000006, 20, 3), (3000148, 35, 3), (3000147, 35, 3)],
                    ),
                    ("newbie", "7") => (
                        0,
                        1_000,
                        200_000,
                        1_000,
                        &[
                            (3000006, 30, 3),
                            (3000148, 40, 3),
                            (3000147, 40, 3),
                            (3000151, 5, 3),
                        ],
                    ),
                    ("newbie", "14") => (
                        0,
                        1_000,
                        300_000,
                        1_000,
                        &[
                            (3000006, 40, 3),
                            (3000003, 300, 3),
                            (3000148, 50, 3),
                            (3000147, 50, 3),
                        ],
                    ),
                    ("newbie", "21") => (
                        0,
                        1_000,
                        400_000,
                        1_000,
                        &[
                            (3000006, 60, 3),
                            (3000148, 60, 3),
                            (3000147, 60, 3),
                            (3000151, 10, 3),
                        ],
                    ),
                    ("newbie", "30") => (
                        0,
                        10_000,
                        500_000,
                        10_000,
                        &[
                            (3000006, 100, 3),
                            (3000148, 100, 3),
                            (3000147, 100, 3),
                            (3000952, 5, 2),
                        ],
                    ),
                    ("activity_chest", "25") => (0, 0, 15_000, 25, &[]),
                    ("activity_chest", "50") => (0, 0, 30_000, 50, &[]),
                    ("activity_chest", "75") => (0, 0, 50_000, 75, &[]),
                    ("activity_chest", "100") => (0, 0, 80_000, 100, &[]),
                    ("activity_chest", "150") => (0, 0, 120_000, 150, &[]),
                    ("activity_chest", "175") => (0, 0, 150_000, 200, &[]),
                    ("activity_chest", "200") => (0, 0, 200_000, 300, &[]),
                    _ => (-1, 0, 0, 0, &[]),
                };
                if need_level < 0 {
                    status_line = "400 Bad Request";
                    serde_json::json!({ "success": false, "message": "Mốc quà sự kiện không hợp lệ." })
                } else {
                    let pid = sess.profile_id;
                    let res = store.with_conn(|c| {
                        if need_level > 0 {
                            let lv: i64 = c
                                .query_row(
                                    "SELECT state FROM worlds WHERE profile_id=?1",
                                    rusqlite::params![pid as i64],
                                    |r| r.get::<_, String>(0),
                                )
                                .ok()
                                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                                .and_then(|v| v.get("level").and_then(|x| x.as_i64()))
                                .unwrap_or(1);
                            if lv < need_level {
                                return Ok(serde_json::json!({
                                    "success": false,
                                    "message": format!("Cần đạt cấp nhân vật Lv.{} (hiện tại Lv.{}).", need_level, lv),
                                }));
                            }
                        }
                        let (mut claimed, login_days, _today) = touch_and_load_event_state(c, pid);
                        if kind == "newbie" {
                            let req_day = tier_id.parse::<i64>().unwrap_or(1);
                            if login_days < req_day {
                                return Ok(serde_json::json!({
                                    "success": false,
                                    "login_days": login_days,
                                    "claimed": serde_json::Value::Object(claimed),
                                    "message": format!(
                                        "Cần tích lũy đăng nhập đủ {} ngày (hiện tại: {}/{}).",
                                        req_day, login_days, req_day
                                    ),
                                }));
                            }
                        }
                        if claimed.get(&claim_key).and_then(|v| v.as_bool()) == Some(true) {
                            return Ok(serde_json::json!({
                                "success": false,
                                "already_claimed": true,
                                "login_days": login_days,
                                "claimed": serde_json::Value::Object(claimed),
                                "message": "Bạn đã nhận mốc quà này rồi.",
                            }));
                        }
                        let mut cur = crate::py_storage::read_wallet(c, pid).unwrap_or([0; 6]);
                        cur[0] = (cur[0] + add_cash).max(0);
                        cur[1] = (cur[1] + add_silver).max(0);
                        cur[2] = (cur[2] + add_gift).max(0);
                        crate::py_storage::write_wallet(c, pid, cur)?;
                        let mut touched_containers: Vec<u32> = Vec::new();
                        for &(tid, qty, cid) in bonus_items {
                            if qty > 0 {
                                let _ = crate::py_storage::add_item_to_container(c, pid, cid, tid as u64, qty);
                                if !touched_containers.contains(&cid) {
                                    touched_containers.push(cid);
                                }
                            }
                        }
                        let skey = format!("events_claimed:{}", pid);
                        claimed.insert(claim_key.clone(), serde_json::json!(true));
                        c.execute(
                            "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
                            rusqlite::params![&skey, serde_json::Value::Object(claimed.clone()).to_string()],
                        )
                        .map_err(|e| e.to_string())?;
                        let msg = if kind == "growth" {
                            format!(
                                "Đã nhận +{} Xu Vàng, +{} Xu Khóa, +{} Bạc và Trứng Tank Ngẫu Nhiên!",
                                add_cash, add_gift, add_silver
                            )
                        } else if add_cash > 0 {
                            format!(
                                "Đã nhận +{} Xu, +{} Xu Khóa, +{} Bạc và vật phẩm nâng cấp Tank!",
                                add_cash, add_gift, add_silver
                            )
                        } else {
                            format!("Đã nhận +{} Bạc và +{} Xu Khóa!", add_silver, add_gift)
                        };
                        Ok(serde_json::json!({
                            "success": true,
                            "cash_added": add_cash,
                            "silver_added": add_silver,
                            "gift_added": add_gift,
                            "touched_containers": touched_containers,
                            "login_days": login_days,
                            "claimed": serde_json::Value::Object(claimed),
                            "wallet": { "cash": cur[0], "silver": cur[1], "gift": cur[2] },
                            "message": msg,
                        }))
                    });
                    if let Ok(ref v) = res {
                        if v.get("success").and_then(|x| x.as_bool()) == Some(true) {
                            if let Some(cids) =
                                v.get("touched_containers").and_then(|x| x.as_array())
                            {
                                for cid_v in cids {
                                    if let Some(cid) = cid_v.as_u64() {
                                        let rows = store.load_bag_container(pid, cid as u32);
                                        crate::gateway::send_frame_to_profile(
                                            pid,
                                            crate::sixcube::encode_s1100_container_rows(
                                                cid as u32, &rows,
                                            ),
                                        );
                                    }
                                }
                            }
                        }
                    }
                    match res {
                        Ok(val) => {
                            if val.get("success").and_then(|v| v.as_bool()) == Some(true) {
                                crate::runtime::push_wallet_sync(store, pid, false);
                            }
                            val
                        }
                        Err(e) => {
                            status_line = "500 Internal Server Error";
                            serde_json::json!({ "success": false, "message": e.to_string() })
                        }
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/skins/tickets" => match (authed_session(), rt.db.as_ref()) {
            (Some(sess), Some(store)) => {
                crate::tank_skins::ticket_balances_json(store, sess.profile_id)
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/skins/exchange" => match (authed_session(), rt.db.as_ref()) {
            (Some(sess), Some(store)) => {
                if method != "POST" {
                    status_line = "405 Method Not Allowed";
                    serde_json::json!({ "success": false, "message": "Chỉ hỗ trợ POST." })
                } else {
                    let skin_item_id = parsed
                        .as_ref()
                        .and_then(|v| {
                            v.get("skinItemId")
                                .or_else(|| v.get("itemId"))
                                .and_then(|x| x.as_u64().or_else(|| x.as_str()?.parse().ok()))
                        })
                        .unwrap_or(0);
                    match crate::tank_skins::exchange_skin_with_ticket(
                        store,
                        sess.profile_id,
                        skin_item_id,
                    ) {
                        Ok(val) => {
                            for cid in [2u32, 3, 6] {
                                let rows = store.load_bag_container(sess.profile_id, cid);
                                crate::gateway::send_frame_to_profile(
                                    sess.profile_id,
                                    crate::sixcube::encode_s1100_container_rows(cid, &rows),
                                );
                            }
                            val
                        }
                        Err(msg) => {
                            status_line = "400 Bad Request";
                            serde_json::json!({ "success": false, "message": msg })
                        }
                    }
                }
            }
            _ => {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Chưa đăng nhập." })
            }
        },
        "/api/admin-center/auth/login" => {
            let expected =
                std::env::var("BANGBANG_ADMIN_PASS").unwrap_or_else(|_| "admin123".to_string());
            let supplied = password_opt.as_deref().unwrap_or("");
            if supplied == expected {
                let tok = format!("adm_{}", crate::sixcube::now_unix_ms());
                rt.admin_sessions
                    .lock()
                    .expect("admin mutex")
                    .insert(tok.clone());
                set_cookie_header = Some(format!(
                    "bb_admin_session={}; Path=/; HttpOnly; SameSite=Lax",
                    tok
                ));
                serde_json::json!({ "success": true, "authenticated": true })
            } else {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Sai mật khẩu quản trị." })
            }
        }
        "/api/admin-center/auth/status" => {
            serde_json::json!({ "success": true, "authenticated": is_admin })
        }
        "/api/admin-center/auth/logout" => {
            if let Some(tok) = admin_cookie.as_deref() {
                rt.admin_sessions.lock().expect("admin mutex").remove(tok);
            }
            set_cookie_header =
                Some("bb_admin_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax".to_string());
            serde_json::json!({ "success": true })
        }
        "/api/admin-center/overview" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let users = db.and_then(|s| s.user_count().ok()).unwrap_or(0);
                let db_ok = db
                    .and_then(|s| s.quick_check().ok())
                    .unwrap_or_else(|| "no_db".to_string());
                let wal = db
                    .and_then(|s| s.journal_mode().ok())
                    .unwrap_or_else(|| "none".to_string());
                let db_bytes = db
                    .and_then(|s| std::fs::metadata(s.path()).ok())
                    .map(|m| m.len())
                    .unwrap_or(0);
                let catalog = crate::fixtures::GameCatalog::shared();
                let shop = ShopCatalog::shared();
                serde_json::json!({
                    "success": true,
                    "users": users,
                    "dbIntegrity": db_ok,
                    "journalMode": wal,
                    "uptimeSec": 60,
                    "dbBytes": db_bytes,
                    "dbEngine": "SQLite (Rust WAL)",
                    "dbTarget": "bangbang_test.sqlite3",
                    "schemaVersion": 1,
                    "cpp": { "available": true, "active": true, "label": "Rust Native 50Hz" },
                    "stats": {
                        "users": users,
                        "characters": users,
                        "tanks": catalog.tanks.len(),
                        "guilds": 0,
                        "matches": 0,
                        "mailPending": 0,
                        "sessions": 1,
                        "onlineCount": 0,
                        "maxOnline": 200,
                        "queueLength": 0,
                        "worldBossRounds": 0,
                        "shopOffers": shop.offers.len(),
                        "giftCodes": 1,
                        "enabledEvents": 14,
                        "totalEvents": 14
                    },
                    "activeTheme": { "id": "noel", "name": "Giáng Sinh (Noel)" },
                    "effectiveParticles": "snow",
                    "allowRegister": true,
                    "recentMatches": []
                })
            }
        }
        "/api/admin-center/starter" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let catalog = crate::fixtures::GameCatalog::shared();
                let mut tanks_list: Vec<serde_json::Value> = catalog
                    .tanks
                    .values()
                    .map(|t| serde_json::json!({ "id": t.tank_id, "name": t.name, "icon": "" }))
                    .collect();
                tanks_list.sort_by_key(|v| v["id"].as_u64().unwrap_or(0));
                serde_json::json!({
                    "success": true,
                    "config": {
                        "enabled": true,
                        "level": 30,
                        "vipLevel": 0,
                        "cash": 1000,
                        "golden": 5000,
                        "silver": 10000,
                        "tanks": [10000001],
                        "skins": [],
                        "items": []
                    },
                    "tanks": tanks_list,
                    "skins": [],
                    "items": []
                })
            }
        }
        "/api/admin-center/online"
        | "/api/admin-center/online/limit"
        | "/api/admin-center/online/kick"
        | "/api/admin-center/maintenance" => {
            // admin_center.handle_admin → player_ops (presence, FIFO queue, maintenance, kick)
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "authRequired": true, "message": "Vui lòng đăng nhập tài khoản quản trị." })
            } else if let Some(store) = db {
                let b = parsed.clone().unwrap_or_else(|| serde_json::json!({}));
                let merge = |mut base: serde_json::Value, extra: serde_json::Value| {
                    if let (Some(o), Some(e)) = (base.as_object_mut(), extra.as_object()) {
                        for (k, v) in e {
                            o.insert(k.clone(), v.clone());
                        }
                    }
                    base
                };
                let res = store.with_conn(|c| {
                    use crate::player_ops as po;
                    Ok(match (method, path) {
                        ("GET", "/api/admin-center/online") => {
                            let bans = serde_json::to_value(store_list_bans(c)).unwrap_or(serde_json::json!([]));
                            let n = bans.as_array().map(|a| a.len()).unwrap_or(0);
                            merge(merge(serde_json::json!({ "success": true }), po::presence_snapshot(c)),
                                serde_json::json!({ "blockedIps": bans, "blockedIpCount": n, "adminIp": client_ip }))
                        }
                        (_, "/api/admin-center/online/limit") => {
                            let cfg = po::save_online_limit(c, &b)?;
                            let max = cfg["maxOnline"].as_i64().unwrap_or(0);
                            let limit_str = if max <= 0 { "Không giới hạn".to_string() } else { format!("{} người", max) };
                            let q = if cfg["queueEnabled"].as_bool().unwrap_or(true) { "Bật" } else { "Tắt" };
                            merge(merge(serde_json::json!({ "success": true, "config": cfg }), po::presence_snapshot(c)),
                                serde_json::json!({ "message": format!("Đã cập nhật giới hạn trực tuyến: {} (Hàng chờ: {})!", limit_str, q) }))
                        }
                        (_, "/api/admin-center/online/kick") => {
                            let u = b.get("username").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                            if u.is_empty() {
                                serde_json::json!({ "success": false, "message": "Thiếu tên tài khoản cần kick.", "_status": 400 })
                            } else {
                                let r = po::kick_user(c, &u);
                                let n = r["kickedConnections"].as_i64().unwrap_or(0);
                                merge(merge(serde_json::json!({ "success": true }), r),
                                    serde_json::json!({ "message": format!("Đã ngắt kết nối '{}' ({} phiên) và giải phóng slot!", u, n) }))
                            }
                        }
                        ("GET", _) => serde_json::json!({ "success": true, "config": po::load_maintenance(c) }),
                        _ => {
                            let cfg = po::save_maintenance(c, &b)?;
                            let on = cfg["enabled"].as_bool().unwrap_or(false);
                            let kicked = if on && b.get("kickOnline").and_then(|v| v.as_bool()).unwrap_or(false) { po::kick_non_allowed(c) } else { Vec::new() };
                            let n = cfg["allowlist"].as_array().map(|a| a.len()).unwrap_or(0);
                            let msg = if on {
                                format!("Đã BẬT bảo trì. {} tài khoản được phép đăng nhập{}", n,
                                    if kicked.is_empty() { ".".to_string() } else { format!("; đã ngắt {} người chơi đang online.", kicked.len()) })
                            } else {
                                "Đã TẮT bảo trì. Mọi người chơi có thể đăng nhập.".to_string()
                            };
                            serde_json::json!({ "success": true, "config": cfg, "kicked": kicked, "message": msg })
                        }
                    })
                });
                match res {
                    Ok(mut v) => {
                        if v.get("_status").and_then(|x| x.as_i64()) == Some(400) {
                            status_line = "400 Bad Request";
                            v.as_object_mut().map(|o| o.remove("_status"));
                        }
                        v
                    }
                    Err(e) => {
                        status_line = "400 Bad Request";
                        serde_json::json!({ "success": false, "message": e })
                    }
                }
            } else {
                serde_json::json!({ "success": false, "message": "DB chưa sẵn sàng." })
            }
        }
        "/api/admin-center/music" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else if method == "POST" {
                if let (Some(store), Some(mut payload)) = (db, parsed.clone()) {
                    if let Some(arr) = payload.get_mut("tracks").and_then(|x| x.as_array_mut()) {
                        for (idx, tr) in arr.iter_mut().enumerate() {
                            if let Some(obj) = tr.as_object_mut() {
                                obj.insert("order".to_string(), serde_json::json!(idx + 1));
                            }
                        }
                    }
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("success".to_string(), serde_json::json!(true));
                    }
                    let _ = store.set_setting("music_playlist_json", &payload.to_string());
                    payload
                } else {
                    serde_json::json!({ "success": false, "message": "Dữ liệu danh sách nhạc không hợp lệ." })
                }
            } else if let Some(raw) =
                db.and_then(|s| s.get_setting("music_playlist_json").ok().flatten())
            {
                serde_json::from_str(&raw).unwrap_or_else(|_| {
                    serde_json::json!({ "success": true, "enabled": true, "defaultVolume": 0.35, "tracks": [] })
                })
            } else {
                serde_json::json!({
                    "success": true,
                    "enabled": true,
                    "defaultVolume": 0.35,
                    "tracks": []
                })
            }
        }
        "/api/admin-center/mail" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                serde_json::json!({ "success": true, "mails": [] })
            }
        }
        "/api/admin-center/broadcast" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else if method == "POST" {
                let text = parsed
                    .as_ref()
                    .and_then(|v| v.get("message").or_else(|| v.get("text"))?.as_str())
                    .unwrap_or("");
                rt.chat.set_announcement(text);
                serde_json::json!({ "success": true, "announcement": rt.chat.get_announcement() })
            } else {
                let cur = rt.chat.get_announcement();
                serde_json::json!({
                    "success": true,
                    "announcement": if cur.is_empty() { serde_json::Value::Null } else { serde_json::json!(cur) },
                    "history": []
                })
            }
        }
        "/api/admin-center/catalog" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let catalog = crate::fixtures::GameCatalog::shared();
                let tanks_list: Vec<serde_json::Value> = catalog
                    .tanks
                    .values()
                    .map(|t| serde_json::json!({ "id": t.tank_id, "name": t.name, "category": "tank" }))
                    .collect();
                serde_json::json!({ "success": true, "tanks": tanks_list, "items": [] })
            }
        }
        "/api/admin-center/community" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                serde_json::json!({
                    "success": true,
                    "guilds": [],
                    "ranks": [],
                    "worldBossRounds": [],
                    "worldBossScores": []
                })
            }
        }
        "/api/admin-center/system" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let adv = std::fs::read_to_string(
                    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("data")
                        .join("advertise_host.txt"),
                )
                .unwrap_or_default()
                .trim()
                .to_string();
                serde_json::json!({
                    "success": true,
                    "advertiseHost": adv,
                    "sessionsCount": 1,
                    "allowRegister": true,
                    "matches": []
                })
            }
        }
        "/api/admin-center/users" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let users = db
                    .and_then(|s| s.list_users_summary(50).ok())
                    .unwrap_or_default();
                serde_json::json!({ "success": true, "users": users })
            }
        }
        "/api/admin-center/shop" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let shop = ShopCatalog::shared();
                let mut offers: Vec<serde_json::Value> = shop
                    .offers
                    .iter()
                    .map(|o| serde_json::to_value(o).unwrap())
                    .collect();
                if let Some(raw) =
                    db.and_then(|s| s.get_setting("admin_shop_custom_offers").ok().flatten())
                {
                    if let Ok(custom) = serde_json::from_str::<Vec<serde_json::Value>>(&raw) {
                        for c in custom {
                            let gid = c.get("goodsId").and_then(|x| x.as_u64()).unwrap_or(0);
                            if let Some(pos) = offers.iter().position(|o| {
                                o.get("goodsId").and_then(|x| x.as_u64()) == Some(gid)
                            }) {
                                offers[pos] = c;
                            } else {
                                offers.insert(0, c);
                            }
                        }
                    }
                }
                serde_json::json!({
                    "success": true,
                    "tabs": shop.raw_tabs,
                    "offers": offers
                })
            }
        }
        "/api/admin-center/shop/grantable" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let catalog = crate::fixtures::GameCatalog::shared();
                let shop = ShopCatalog::shared();
                let in_shop_keys: std::collections::HashSet<String> = shop
                    .offers
                    .iter()
                    .map(|o| {
                        let prefix = if o.grant_kind == "tank" {
                            "tank"
                        } else {
                            "item"
                        };
                        format!("{}:{}", prefix, o.item_id)
                    })
                    .collect();

                let mut items_out: Vec<serde_json::Value> = Vec::new();
                let mut cat_counts: std::collections::HashMap<&'static str, usize> =
                    std::collections::HashMap::new();

                // 1. All tanks from GameCatalog
                let mut tank_list: Vec<_> = catalog.tanks.values().collect();
                tank_list.sort_by_key(|t| t.tank_id);
                for t in tank_list {
                    let key = format!("tank:{}", t.tank_id);
                    *cat_counts.entry("tank").or_insert(0) += 1;
                    items_out.push(serde_json::json!({
                        "key": key,
                        "grantKind": "tank",
                        "itemId": t.tank_id,
                        "category": "tank",
                        "categoryLabel": "Tank",
                        "name": t.name,
                        "description": format!("Tank {}", t.name),
                        "defaultTab": 2,
                        "unique": true,
                        "maxQuantity": 1,
                        "container": 0,
                        "iconUrl": format!("/rez/ui/tankicon/{}.png", t.tank_id),
                        "inShop": in_shop_keys.contains(&key),
                    }));
                }

                // 2. Existing shop items / materials / skins / helpers
                let mut seen_items: std::collections::HashSet<u64> =
                    std::collections::HashSet::new();
                for o in &shop.offers {
                    if o.grant_kind == "tank" || !seen_items.insert(o.item_id) {
                        continue;
                    }
                    let (cat_id, cat_label, def_tab) = match o.tab {
                        7 => ("skin", "Skin Tank", 7),
                        5 => ("material", "Nguyên liệu", 5),
                        6 => ("helper", "Trợ thủ", 6),
                        _ => ("item", "Vật phẩm", 4),
                    };
                    let key = format!("item:{}", o.item_id);
                    *cat_counts.entry(cat_id).or_insert(0) += 1;
                    items_out.push(serde_json::json!({
                        "key": key,
                        "grantKind": if cat_id == "skin" { "skin" } else { "item" },
                        "itemId": o.item_id,
                        "category": cat_id,
                        "categoryLabel": cat_label,
                        "name": o.name,
                        "description": o.description,
                        "defaultTab": def_tab,
                        "unique": false,
                        "maxQuantity": o.max_count.max(1),
                        "container": o.container_type,
                        "iconUrl": format!("/rez/ui/itemicon/{}.png", o.item_id),
                        "inShop": in_shop_keys.contains(&key),
                    }));
                }

                let categories = serde_json::json!([
                    { "id": "tank", "label": "Tank", "count": cat_counts.get("tank").copied().unwrap_or(0) },
                    { "id": "skin", "label": "Skin Tank", "count": cat_counts.get("skin").copied().unwrap_or(0) },
                    { "id": "material", "label": "Nguyên liệu", "count": cat_counts.get("material").copied().unwrap_or(0) },
                    { "id": "item", "label": "Vật phẩm", "count": cat_counts.get("item").copied().unwrap_or(0) },
                    { "id": "helper", "label": "Trợ thủ", "count": cat_counts.get("helper").copied().unwrap_or(0) },
                ]);

                serde_json::json!({
                    "success": true,
                    "items": items_out,
                    "categories": categories,
                })
            }
        }
        "/api/admin-center/shop/add" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else if let (Some(store), Some(val)) = (db, parsed.as_ref()) {
                let item_id = val
                    .get("itemId")
                    .and_then(|x| x.as_u64())
                    .unwrap_or(8000006);
                let name = val
                    .get("name")
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Vật phẩm mới")
                    .to_string();
                let tab = val.get("tab").and_then(|x| x.as_u64()).unwrap_or(1) as u32;
                let price = val.get("price").and_then(|x| x.as_i64()).unwrap_or(100);
                let coin_type = val.get("coinType").and_then(|x| x.as_u64()).unwrap_or(1) as u8;
                let grant_kind = val
                    .get("grantKind")
                    .and_then(|x| x.as_str())
                    .unwrap_or("item")
                    .to_string();
                let goods_id = val
                    .get("goodsId")
                    .and_then(|x| x.as_u64())
                    .filter(|&n| n > 0)
                    .unwrap_or_else(|| 999_900_000 + (crate::sixcube::now_unix_ms() % 90_000));

                let new_offer = serde_json::json!({
                    "goodsId": goods_id,
                    "itemId": item_id,
                    "tab": tab,
                    "grantKind": grant_kind,
                    "name": name,
                    "description": val.get("description").and_then(|x| x.as_str()).unwrap_or(""),
                    "containerType": val.get("containerType").and_then(|x| x.as_u64()).unwrap_or(2),
                    "maxCount": 999,
                    "payments": [{ "key": "primary", "coinType": coin_type, "price": price, "quantity": 1 }],
                    "available": true
                });

                let mut custom: Vec<serde_json::Value> = store
                    .get_setting("admin_shop_custom_offers")
                    .ok()
                    .flatten()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default();
                custom.push(new_offer.clone());
                match store.set_setting(
                    "admin_shop_custom_offers",
                    &serde_json::to_string(&custom).unwrap(),
                ) {
                    Ok(()) => serde_json::json!({
                        "success": true,
                        "offer": new_offer,
                        "message": "Đã thêm vật phẩm vào Cửa Hàng thành công!"
                    }),
                    Err(e) => serde_json::json!({ "success": false, "message": e }),
                }
            } else {
                serde_json::json!({ "success": false, "message": "Dữ liệu thêm vật phẩm không hợp lệ." })
            }
        }
        "/api/theme-admin/state" => {
            let cfg_val = db
                .and_then(|s| s.get_setting("lobby_theme_config").ok().flatten())
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .or_else(|| {
                    std::fs::read_to_string(
                        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                            .join("data")
                            .join("lobby_theme.json"),
                    )
                    .ok()
                    .and_then(|raw| serde_json::from_str(&raw).ok())
                })
                .unwrap_or_else(
                    || serde_json::json!({ "activeTheme": "noel", "particles": "auto" }),
                );

            let active = cfg_val
                .get("activeTheme")
                .and_then(|x| x.as_str())
                .unwrap_or("noel");
            let particles = cfg_val
                .get("particles")
                .and_then(|x| x.as_str())
                .unwrap_or("auto");
            let updated_at = cfg_val
                .get("updatedAt")
                .and_then(|x| x.as_u64())
                .unwrap_or(1);
            let overrides = cfg_val.get("imageOverrides");
            let img_of = |id: &str, fallback: &str| {
                overrides
                    .and_then(|o| o.get(id))
                    .and_then(|x| x.as_str())
                    .unwrap_or(fallback)
                    .to_string()
            };

            let themes = vec![
                serde_json::json!({
                    "id": "noel",
                    "name": "Giáng Sinh (Noel)",
                    "tag": "Noel",
                    "image": img_of("noel", "/html5/assets_fvn/themes/theme_noel_hd_1796261262.png"),
                    "imageWidth": 1920,
                    "imageHeight": 1080,
                    "fileSize": 0
                }),
                serde_json::json!({
                    "id": "tet",
                    "name": "Tết Nguyên Đán",
                    "tag": "Tết",
                    "image": img_of("tet", "/html5/assets_fvn/themes/theme_tet_hd_1796261264.png"),
                    "imageWidth": 1920,
                    "imageHeight": 1080,
                    "fileSize": 0
                }),
                serde_json::json!({
                    "id": "halloween",
                    "name": "Đêm Halloween",
                    "tag": "Halloween",
                    "image": img_of("halloween", "/html5/assets_fvn/themes/theme_halloween_hd_1796261257.png"),
                    "imageWidth": 1920,
                    "imageHeight": 1080,
                    "fileSize": 0
                }),
            ];
            let active_name = match active {
                "tet" => "Tết Nguyên Đán",
                "halloween" => "Đêm Halloween",
                _ => "Giáng Sinh (Noel)",
            };
            serde_json::json!({
                "success": true,
                "activeTheme": active,
                "particles": particles,
                "updatedAt": updated_at,
                "theme": { "id": active, "name": active_name },
                "themes": themes
            })
        }
        "/api/admin-center/events" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let cfg_val = db
                    .and_then(|s| s.get_setting("lobby_events_config").ok().flatten())
                    .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                    .or_else(|| {
                        std::fs::read_to_string(
                            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                                .join("data")
                                .join("admin_events.json"),
                        )
                        .ok()
                        .and_then(|raw| serde_json::from_str(&raw).ok())
                    })
                    .unwrap_or_else(|| serde_json::json!({ "enabledEvents": {}, "chatWelcome": "", "chatWarning": "" }));
                let event_defs = serde_json::json!([
                    {"id":"growth","label":"Quà Trưởng Thành","group":"top"},
                    {"id":"daily","label":"Quà Mỗi Ngày","group":"top"},
                    {"id":"newbie","label":"Quà Tân Thủ","group":"top"},
                    {"id":"destroyer","label":"Kẻ Hủy Diệt","group":"top"},
                    {"id":"accum","label":"Nạp Tích Lũy","group":"top"},
                    {"id":"card","label":"Phúc Lợi Thẻ Tháng","group":"top"},
                    {"id":"first","label":"Quà Nạp Lần Đầu","group":"top"},
                    {"id":"quest","label":"Nhiệm Vụ","group":"left"},
                    {"id":"vip","label":"VIP","group":"left"},
                    {"id":"daily_act","label":"Hoạt Động Ngày","group":"left"},
                    {"id":"wheel","label":"Vòng Quay Bí Ẩn","group":"left"},
                    {"id":"exchange","label":"Đổi Quà / Giftcode","group":"right"},
                    {"id":"prize","label":"Vui Đổi Thưởng","group":"right"},
                    {"id":"training","label":"Sổ Tay Huấn Luyện","group":"right"}
                ]);
                serde_json::json!({
                    "success": true,
                    "config": cfg_val,
                    "eventDefs": event_defs
                })
            }
        }
        "/api/admin-center/giftcodes" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let raw_gc = std::fs::read_to_string(
                    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("data")
                        .join("giftcodes.json"),
                )
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .unwrap_or_else(|| serde_json::json!([]));
                let list = if raw_gc.is_array() {
                    raw_gc
                } else if let Some(codes_obj) = raw_gc.get("codes").and_then(|v| v.as_object()) {
                    serde_json::Value::Array(codes_obj.values().cloned().collect())
                } else if let Some(obj) = raw_gc.as_object() {
                    let arr: Vec<serde_json::Value> = obj
                        .iter()
                        .map(|(code, v)| {
                            let mut item = v.clone();
                            if let Some(m) = item.as_object_mut() {
                                m.entry("code".to_string())
                                    .or_insert_with(|| serde_json::json!(code));
                            }
                            item
                        })
                        .collect();
                    serde_json::Value::Array(arr)
                } else {
                    serde_json::json!([])
                };
                serde_json::json!({ "success": true, "codes": list, "giftcodes": list })
            }
        }
        "/api/admin-center/balance/tanks" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let catalog = crate::fixtures::GameCatalog::shared();
                let mut tanks: Vec<serde_json::Value> = catalog
                    .tanks
                    .values()
                    .map(|t| {
                        let base_stats = serde_json::json!({
                            "iHp": t.max_hp,
                            "iAttack": 120,
                            "iArmor": 40,
                            "iSpeed": t.speed.round() as i32,
                            "iFireInterv": 450
                        });
                        serde_json::json!({
                            "tankId": t.tank_id,
                            "name": t.name,
                            "role": "Tank",
                            "previewLevel": 6,
                            "balanceStatus": "none",
                            "baseStats": base_stats,
                            "effectiveStats": base_stats,
                            "override": { "stats": {}, "combat": {}, "skills": {} },
                            "balance": { "stats": {}, "skills": {} },
                            "skills": [
                                {
                                    "skillId": t.skill_e.skill_id,
                                    "slotLabel": "E",
                                    "name": t.skill_e.name,
                                    "base": { "iCoolTime": t.skill_e.cooldown_ms, "iRange": 350, "iFlyRange": 420, "iSelectRange": 100 }
                                },
                                {
                                    "skillId": t.skill_space.skill_id,
                                    "slotLabel": "Space",
                                    "name": t.skill_space.name,
                                    "base": { "iCoolTime": t.skill_space.cooldown_ms, "iRange": 380, "iFlyRange": 450, "iSelectRange": 120 }
                                },
                                {
                                    "skillId": t.skill_r.skill_id,
                                    "slotLabel": "R",
                                    "name": t.skill_r.name,
                                    "base": { "iCoolTime": t.skill_r.cooldown_ms, "iRange": 0, "iFlyRange": 0, "iSelectRange": 0 }
                                }
                            ]
                        })
                    })
                    .collect();
                tanks.sort_by_key(|v| v["tankId"].as_u64().unwrap_or(0));
                let total = tanks.len();
                serde_json::json!({
                    "success": true,
                    "summary": { "total": total, "modified": 0, "buffed": 0, "nerfed": 0, "mixed": 0 },
                    "statFields": [
                        { "key": "iHp", "label": "HP Tối Đa", "lowerIsBetter": false },
                        { "key": "iAttack", "label": "Tấn Công (ATK)", "lowerIsBetter": false },
                        { "key": "iArmor", "label": "Giáp (Armor)", "lowerIsBetter": false },
                        { "key": "iSpeed", "label": "Tốc Độ Di Chuyển", "lowerIsBetter": false },
                        { "key": "iFireInterv", "label": "Giãn Cách Bắn (ms)", "lowerIsBetter": true }
                    ],
                    "combatFields": [
                        { "key": "damagePct", "label": "Sát Thương Kỹ Năng", "lowerIsBetter": false },
                        { "key": "cooldownPct", "label": "Hồi Chiêu Kỹ Năng", "lowerIsBetter": true }
                    ],
                    "tanks": tanks
                })
            }
        }
        "/api/admin-center/events/save" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else if let (Some(store), Some(val)) = (db, parsed.as_ref()) {
                match store.set_setting("lobby_events_config", &val.to_string()) {
                    Ok(()) => serde_json::json!({ "success": true }),
                    Err(e) => serde_json::json!({ "success": false, "message": e }),
                }
            } else {
                serde_json::json!({ "success": false, "message": "Payload không hợp lệ." })
            }
        }
        "/api/theme-admin/select" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else if let (Some(store), Some(val)) = (db, parsed.as_ref()) {
                // Load base theme config (preserving imageOverrides) and apply `themeId` / `activeTheme` + `particles`
                let mut base_cfg = store
                    .get_setting("lobby_theme_config")
                    .ok()
                    .flatten()
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    .or_else(|| {
                        std::fs::read_to_string(
                            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                                .join("data")
                                .join("lobby_theme.json"),
                        )
                        .ok()
                        .and_then(|s| serde_json::from_str(&s).ok())
                    })
                    .unwrap_or_else(
                        || serde_json::json!({ "activeTheme": "noel", "particles": "auto" }),
                    );

                let next_theme = val
                    .get("themeId")
                    .or_else(|| val.get("activeTheme"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("noel")
                    .to_string();
                let next_particles = val
                    .get("particles")
                    .and_then(|x| x.as_str())
                    .unwrap_or("auto")
                    .to_string();
                let now_ms = crate::sixcube::now_unix_ms();

                if let Some(obj) = base_cfg.as_object_mut() {
                    obj.insert("activeTheme".to_string(), serde_json::json!(next_theme));
                    obj.insert("particles".to_string(), serde_json::json!(next_particles));
                    obj.insert("updatedAt".to_string(), serde_json::json!(now_ms));
                }

                match store.set_setting("lobby_theme_config", &base_cfg.to_string()) {
                    Ok(()) => serde_json::json!({
                        "success": true,
                        "activeTheme": next_theme,
                        "particles": next_particles,
                        "updatedAt": now_ms,
                        "message": "Đã cập nhật theme sảnh!"
                    }),
                    Err(e) => serde_json::json!({ "success": false, "message": e }),
                }
            } else {
                serde_json::json!({ "success": false, "message": "Payload không hợp lệ." })
            }
        }
        "/api/admin-center/ip-bans" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else {
                let bans = db
                    .and_then(|s| s.list_blocked_ips().ok())
                    .unwrap_or_default();
                serde_json::json!({ "success": true, "bans": bans })
            }
        }
        "/api/admin-center/ip-bans/add" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else if let (Some(store), Some(val)) = (db, parsed.as_ref()) {
                let ip = val.get("ip").and_then(|x| x.as_str()).unwrap_or("");
                let reason = val
                    .get("reason")
                    .and_then(|x| x.as_str())
                    .unwrap_or("admin");
                match store.add_blocked_ip(ip, reason, 0) {
                    Ok(()) => serde_json::json!({ "success": true }),
                    Err(e) => serde_json::json!({ "success": false, "message": e }),
                }
            } else {
                serde_json::json!({ "success": false, "message": "Thiếu IP." })
            }
        }
        "/api/admin-center/ip-bans/remove" => {
            if !is_admin {
                status_line = "401 Unauthorized";
                serde_json::json!({ "success": false, "message": "Yêu cầu quyền quản trị." })
            } else if let (Some(store), Some(val)) = (db, parsed.as_ref()) {
                let ip = val.get("ip").and_then(|x| x.as_str()).unwrap_or("");
                let removed = store.remove_blocked_ip(ip).unwrap_or(0);
                serde_json::json!({ "success": true, "removed": removed })
            } else {
                serde_json::json!({ "success": false, "message": "Thiếu IP." })
            }
        }

        // ---- Phase 5: Match Result Persistence ----
        _ => {
            let fname = path.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
            match fname.as_str() {
                "cguildlist.php" => {
                    let all = db.map(|s| s.list_public_guilds()).unwrap_or_default();
                    let page = parse_query_param(query, "p")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(1)
                        .max(1);
                    let size = parse_query_param(query, "li")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(10)
                        .clamp(1, 100);
                    let start = ((page - 1) * size).min(all.len());
                    let end = (start + size).min(all.len());
                    serde_json::json!({ "amount": all.len(), "datas": &all[start..end] })
                }
                "cguildjoinlist.php" => {
                    let all = db.map(|s| s.list_public_guilds()).unwrap_or_default();
                    let page = parse_query_param(query, "p")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0);
                    let size = parse_query_param(query, "li")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(10)
                        .clamp(1, 100);
                    let start = (page * size).min(all.len());
                    let end = (start + size).min(all.len());
                    serde_json::json!({ "amount": all.len(), "datas": &all[start..end] })
                }
                "cguildinfo.php" => {
                    let gid_q = parse_query_param(query, "gid").and_then(|s| s.parse::<i64>().ok());
                    let gn_q = parse_query_param(query, "gn");
                    db.and_then(|s| crate::guilds::http_guild_detail(s, gid_q, gn_q.as_deref()))
                        .unwrap_or_else(|| serde_json::json!({}))
                }
                "cteamserverlist.php" => {
                    let page = parse_query_param(query, "p")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(1)
                        .max(1);
                    let size = parse_query_param(query, "li")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(10)
                        .clamp(1, 100);
                    db.map(|s| crate::guilds::http_team_server_list(s, page, size))
                        .unwrap_or_else(|| serde_json::json!({ "amount": 0, "datas": [] }))
                }
                "cteammember.php" => {
                    let tid = parse_query_param(query, "tid")
                        .and_then(|s| s.parse::<i64>().ok())
                        .unwrap_or(0);
                    db.map(|s| crate::guilds::http_team_members(s, tid))
                        .unwrap_or_else(|| serde_json::json!([]))
                }
                "cteamplace.php" => {
                    serde_json::json!({ "rank": 0, "score": 0, "wins": 0, "loses": 0 })
                }
                "cteaminfo.php" => {
                    let tid = parse_query_param(query, "tid")
                        .and_then(|s| s.parse::<i64>().ok())
                        .unwrap_or(0);
                    db.and_then(|s| crate::guilds::http_team_info(s, tid))
                        .unwrap_or_else(|| serde_json::json!({}))
                }
                "crankquery.php" => {
                    let rt = parse_query_param(query, "rt")
                        .and_then(|s| s.parse::<u32>().ok())
                        .unwrap_or(11);
                    let page = parse_query_param(query, "p")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0);
                    let size = parse_query_param(query, "limit")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(10)
                        .clamp(1, 100);
                    if rt == 4 {
                        let season = parse_query_param(query, "season")
                            .unwrap_or_else(|| "current".to_string());
                        db.map(|s| crate::ranked::leaderboard_json(s, &season, page, size))
                            .unwrap_or_else(
                                || serde_json::json!({ "season_id": 1, "amount": 0, "rank": [] }),
                            )
                    } else {
                        let (all, needs_refresh) = db
                            .map(|s| s.list_public_hero_ranks_swr())
                            .unwrap_or_default();
                        if needs_refresh {
                            trigger_hero_rank_refresh = true;
                        }
                        let start = (page * size).min(all.len());
                        let end = (start + size).min(all.len());
                        serde_json::json!({ "amount": all.len(), "rank": &all[start..end] })
                    }
                }
                "ccharrankquery.php" => {
                    let rt = parse_query_param(query, "rt")
                        .and_then(|s| s.parse::<u32>().ok())
                        .unwrap_or(11);
                    let char_q = parse_query_param(query, "char").unwrap_or_default();
                    let authed_pid = authed_session().map(|s| s.profile_id);
                    if rt == 4 {
                        let season = parse_query_param(query, "season")
                            .unwrap_or_else(|| "current".to_string());
                        db.map(|s| crate::ranked::own_rank_json(s, &season, &char_q, authed_pid))
                            .unwrap_or_else(|| {
                                serde_json::json!({ "today_rank": 0, "yestoday_rank": 0, "total_rank": 0 })
                            })
                    } else {
                        let (all, needs_refresh) = db
                            .map(|s| s.list_public_hero_ranks_swr())
                            .unwrap_or_default();
                        if needs_refresh {
                            trigger_hero_rank_refresh = true;
                        }
                        let rank = all
                            .iter()
                            .position(|r| {
                                let oid = r.get("char_oid").and_then(|x| x.as_u64());
                                let name = r.get("char_name").and_then(|x| x.as_str());
                                let uuid = r.get("char_uuid").and_then(|x| x.as_str());
                                (authed_pid.is_some() && oid == authed_pid)
                                    || (!char_q.is_empty()
                                        && (name == Some(char_q.as_str())
                                            || uuid == Some(char_q.as_str())))
                            })
                            .map(|i| i + 1)
                            .unwrap_or(0);
                        serde_json::json!({ "today_rank": rank, "yestoday_rank": 0, "total_rank": rank })
                    }
                }
                "crankstatus.php" => {
                    if let Some(store) = db {
                        let char_q = parse_query_param(query, "char").unwrap_or_default();
                        let pid = authed_session()
                            .map(|s| s.profile_id)
                            .or_else(|| {
                                store
                                    .load_profile_by_username(&char_q)
                                    .ok()
                                    .flatten()
                                    .map(|p| p.profile_id)
                            })
                            .or_else(|| char_q.parse::<u64>().ok())
                            .unwrap_or(0);
                        crate::ranked::status_json(store, pid)
                    } else {
                        serde_json::json!({ "error": "DB chưa sẵn sàng." })
                    }
                }
                "cchallengerankquery.php" => serde_json::json!({ "amount": 0, "datas": [] }),
                "ctoppowertanklist.php" => serde_json::json!([]),
                "observechar.php" => {
                    if let Some(store) = db {
                        let q = parse_query_param(query, "charoid")
                            .or_else(|| parse_query_param(query, "char_name"))
                            .or_else(|| parse_query_param(query, "char"))
                            .unwrap_or_default();
                        let prof_opt = q
                            .parse::<u64>()
                            .ok()
                            .and_then(|pid| store.load_profile(pid).ok().flatten())
                            .or_else(|| store.load_profile_by_username(&q).ok().flatten())
                            .or_else(|| {
                                authed_session()
                                    .and_then(|s| store.load_profile(s.profile_id).ok().flatten())
                            });
                        if let Some(prof) = prof_opt {
                            let mut garage =
                                store.load_garage_tanks(prof.profile_id).unwrap_or_default();
                            // Put Chủ Chiến (primary) tank at row 0 (hàng đầu):
                            // priority: (ext_flag & 2) != 0 -> worlds.state.selected_tank_uuid -> worlds.state.tank_id
                            let (sel_uuid, sel_tid) = store
                                .with_conn(|c| {
                                    Ok(c.query_row(
                                        "SELECT state FROM worlds WHERE profile_id = ?1",
                                        rusqlite::params![prof.profile_id as i64],
                                        |r| r.get::<_, String>(0),
                                    )
                                    .ok()
                                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                                    .map(|v| {
                                        (
                                            v.get("selected_tank_uuid")
                                                .and_then(|x| x.as_str())
                                                .unwrap_or("")
                                                .to_string(),
                                            v.get("tank_id")
                                                .and_then(|x| x.as_u64())
                                                .unwrap_or(0)
                                                as u32,
                                        )
                                    })
                                    .unwrap_or_else(|| (String::new(), 0)))
                                })
                                .unwrap_or_else(|_| (String::new(), 0));
                            let primary_idx = garage
                                .iter()
                                .position(|t| (t.ext_flag & 2) != 0)
                                .or_else(|| {
                                    if !sel_uuid.is_empty() {
                                        garage.iter().position(|t| t.uuid == sel_uuid)
                                    } else {
                                        None
                                    }
                                })
                                .or_else(|| {
                                    if sel_tid > 0 {
                                        garage.iter().position(|t| t.tank_id == sel_tid)
                                    } else {
                                        None
                                    }
                                });
                            if let Some(idx) = primary_idx {
                                if idx > 0 {
                                    let main = garage.remove(idx);
                                    garage.insert(0, main);
                                }
                            }
                            let (main_tank_id, main_tank_lv, main_tank_ext, main_tank_halo) = garage
                                .first()
                                .map(|t| (t.tank_id, t.level, t.external_id, t.halo_id))
                                .unwrap_or((10000001, 1, 0, 0));
                            let military_star: i64 =
                                garage.iter().map(|t| t.level.max(1) as i64).sum();
                            let char_tank: Vec<serde_json::Value> = garage
                                .iter()
                                .enumerate()
                                .map(|(idx, t)| {
                                    serde_json::json!({
                                        "tank_tplt_id": t.tank_id,
                                        "level": t.level,
                                        "external_id": t.external_id,
                                        "halo_id": t.halo_id,
                                        "ext_flag": t.ext_flag,
                                        "is_primary": idx == 0,
                                        "skin_frame_type": t.skin_frame_type,
                                        "proficiency_val": t.exp,
                                        "winmatchs": 0,
                                        "totalkill": 0,
                                        "totalassist": 0,
                                        "fightScore": 0
                                    })
                                })
                                .collect();
                            // Resolve cosmetic appearance (avatar + decorate) from py_storage if present
                            let cosmetic_key = crate::py_storage::setting_key(
                                prof.profile_id,
                                "cosmetic_shop_profile",
                            );
                            let cosmetic_val = store
                                .get_setting(&cosmetic_key)
                                .ok()
                                .flatten()
                                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
                            let char_avatar = cosmetic_val
                                .as_ref()
                                .and_then(|v| v.get("avatar").and_then(|x| x.as_u64()))
                                .filter(|&a| a > 0)
                                .map(|a| a as u32)
                                .unwrap_or_else(|| {
                                    if prof.avatar_id > 0 {
                                        prof.avatar_id
                                    } else {
                                        3000001
                                    }
                                });
                            let char_decorate = cosmetic_val
                                .as_ref()
                                .and_then(|v| v.get("decorate").and_then(|x| x.as_u64()))
                                .unwrap_or(0)
                                as u32;

                            // Ranked ELO & section (Huy Chương)
                            let r_status = crate::ranked::status_json(store, prof.profile_id);
                            let char_elo = r_status
                                .get("rating")
                                .and_then(|v| v.as_i64())
                                .unwrap_or(prof.elo as i64)
                                as i32;
                            let r_sec = crate::ranked::section_for_rating(char_elo);
                            let r_wins = r_status.get("wins").and_then(|v| v.as_i64()).unwrap_or(0);
                            let r_played =
                                r_status.get("played").and_then(|v| v.as_i64()).unwrap_or(0);
                            let r_winpct = if r_played > 0 {
                                (r_wins * 100) / r_played
                            } else {
                                0
                            };

                            // Active companion (Trợ Thủ) from booster_profile + container 5
                            let booster_val = {
                                let bkey = crate::py_storage::setting_key(
                                    prof.profile_id,
                                    "booster_profile",
                                );
                                let active_uuid = store
                                    .get_setting(&bkey)
                                    .ok()
                                    .flatten()
                                    .and_then(|s| {
                                        serde_json::from_str::<serde_json::Value>(&s).ok()
                                    })
                                    .and_then(|v| {
                                        v.get("active")
                                            .and_then(|x| x.as_str())
                                            .map(|s| s.to_string())
                                    });
                                if let Some(au) = active_uuid.filter(|s| !s.is_empty()) {
                                    let bag5 = store.load_bag_container(prof.profile_id, 5);
                                    bag5.into_iter()
                                        .find(|it| it.uuid == au)
                                        .map(|it| {
                                            serde_json::json!({
                                                "booster_tid": it.template_id,
                                                "booster_r": it.rank,
                                                "booster_rcost": it.rank_cost,
                                                "booster_l": it.level,
                                                "booster_ul": it.upgrade_level,
                                                "booster_ulcost": it.upgrade_cost,
                                            })
                                        })
                                        .unwrap_or(serde_json::Value::Null)
                                } else {
                                    serde_json::Value::Null
                                }
                            };

                            // Guild membership if any
                            let guild_id = store.guild_id_for_profile(prof.profile_id);
                            let (guild_name, guild_level) = if guild_id > 0 {
                                store
                                    .with_conn(|conn| {
                                        conn.query_row(
                                            "SELECT name, level FROM guilds WHERE id = ?1",
                                            rusqlite::params![guild_id as i64],
                                            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                                        )
                                        .map_err(|e| e.to_string())
                                    })
                                    .unwrap_or_else(|_| (String::new(), 0))
                            } else {
                                (String::new(), 0)
                            };

                            let empty_bucket = serde_json::json!({
                                "totalmatchs": 0,
                                "winmatchs": 0,
                                "winpercent": 0,
                                "escapeprecent": 0,
                                "killerkingmatchs": 0,
                                "assistkingmatchs": 0,
                                "kda_count": 0,
                                "destroyer_count": 0
                            });
                            let ranked_bucket = serde_json::json!({
                                "totalmatchs": r_played,
                                "winmatchs": r_wins,
                                "winpercent": r_winpct,
                                "escapeprecent": 0,
                                "killerkingmatchs": 0,
                                "assistkingmatchs": 0,
                                "kda_count": 0,
                                "destroyer_count": 0
                            });
                            serde_json::json!({
                                "state": 1,
                                "char_oid": prof.profile_id,
                                "char_uuid": prof.char_uuid,
                                "char_name": prof.name,
                                "char_level": prof.level,
                                "level": prof.level,
                                "char_avatar": char_avatar,
                                "char_decorate": char_decorate,
                                "char_elo": char_elo,
                                "elo_section_id": r_sec.id,
                                "elo_section_name": r_sec.name,
                                "guild_id": guild_id,
                                "guild_name": guild_name,
                                "guild_level": guild_level,
                                "team_id": 0,
                                "team_name": "",
                                "team_level": 0,
                                "military_star": military_star,
                                "char_maintank": main_tank_id,
                                "char_maintank_l": main_tank_lv,
                                "char_maintank_e": main_tank_ext,
                                "halo_id": main_tank_halo,
                                "char_tank": char_tank,
                                "booster": booster_val,
                                "char_tech": {
                                    "total": ranked_bucket,
                                    "pvp": empty_bucket,
                                    "league": empty_bucket,
                                    "ladderpvp": ranked_bucket
                                }
                            })
                        } else {
                            serde_json::json!({ "state": 0, "char_tank": [], "msg": "Không tìm thấy nhân vật." })
                        }
                    } else {
                        serde_json::json!({ "state": 0, "char_tank": [], "msg": "Không tìm thấy nhân vật." })
                    }
                }
                _ => {
                    // player_actions.handle fallback: unknown API → 404.
                    status_line = "404 Not Found";
                    serde_json::json!({ "success": false, "message": "Không tìm thấy API." })
                }
            }
        }
    };

    let payload = resp_json.to_string();
    let extra_cookie = match set_cookie_header {
        Some(c) => format!("Set-Cookie: {}\r\n", c),
        None => String::new(),
    };
    (status_line, extra_cookie, payload, trigger_hero_rank_refresh)
}

/// Returns the current calendar date in UTC+7 (Vietnam time) as `"YYYY-MM-DD"`.
fn vn_today_ymd() -> String {
    let secs = (crate::sixcube::now_unix_ms() / 1000) as i64;
    let z = (secs + 7 * 3600).div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}", year, m, d)
}

/// Loads `events_claimed:{pid}` and persistently records today's VN calendar login date
/// in `events_login_days:{pid}` so cumulative login days survive day changes & browser switches.
fn touch_and_load_event_state(
    conn: &rusqlite::Connection,
    profile_id: u64,
) -> (serde_json::Map<String, serde_json::Value>, i64, String) {
    let skey = format!("events_claimed:{}", profile_id);
    let claimed: serde_json::Map<String, serde_json::Value> = conn
        .query_row("SELECT value FROM settings WHERE name=?1", [&skey], |r| {
            r.get::<_, String>(0)
        })
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let today = vn_today_ymd();
    let lkey = format!("events_login_days:{}", profile_id);
    let existing_raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE name=?1", [&lkey], |r| {
            r.get(0)
        })
        .ok();

    let (mut dates, base_offset, mut dirty) = match existing_raw
        .as_deref()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
    {
        Some(v) => {
            let ds: Vec<String> = v
                .get("dates")
                .and_then(|x| x.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|it| it.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let off = v
                .get("base_offset")
                .and_then(|x| x.as_i64())
                .unwrap_or(0)
                .max(0);
            (ds, off, false)
        }
        None => {
            // Migrate accounts that already claimed newbie milestones before server-side day tracking:
            // preserve their highest claimed milestone as prior days so today increments to the next day.
            let max_claimed_day = claimed
                .iter()
                .filter_map(|(k, v)| {
                    if v.as_bool() == Some(true) {
                        k.strip_prefix("newbie:")?.parse::<i64>().ok()
                    } else {
                        None
                    }
                })
                .max()
                .unwrap_or(0);
            (Vec::new(), max_claimed_day, true)
        }
    };

    if !dates.iter().any(|d| d == &today) {
        dates.push(today.clone());
        dirty = true;
    }

    if dirty {
        let payload = serde_json::json!({
            "dates": dates,
            "base_offset": base_offset,
            "last_login": today,
        });
        let _ = conn.execute(
            "INSERT INTO settings(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
            rusqlite::params![&lkey, payload.to_string()],
        );
    }

    let login_days = (base_offset + dates.len() as i64).max(1);
    (claimed, login_days, today)
}

/// Builds the exact `/api/lobby-theme` public payload expected by `fvn_events.js::pollLobbyTheme`
/// and `applyLobbyThemeToShell` (including `success: true`, `theme.image`, `theme.buildings`, `theme.ui`, `effectiveParticles`).
fn build_public_lobby_theme_payload(db: Option<&crate::db::DbStore>) -> serde_json::Value {
    let raw_state: serde_json::Value = db
        .and_then(|s| s.get_setting("lobby_theme_config").ok().flatten())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .or_else(|| crate::fixtures::load_json("data/lobby_theme.json"))
        .unwrap_or_else(|| serde_json::json!({ "activeTheme": "noel", "particles": "auto" }));

    let active_id = raw_state
        .get("activeTheme")
        .and_then(|x| x.as_str())
        .unwrap_or("default");
    let particles_mode = raw_state
        .get("particles")
        .and_then(|x| x.as_str())
        .unwrap_or("auto");
    let updated_at = raw_state
        .get("updatedAt")
        .and_then(|x| x.as_u64())
        .unwrap_or(1);

    let ui_map = |tid: &str| {
        let base = format!("/html5/assets_fvn/themes/ui/{}", tid);
        serde_json::json!({
            "payment": format!("{}/btn_payment.png", base),
            "charFrame": format!("{}/char_frame.png", base),
            "currencyBar": format!("{}/currency_bar.png", base),
            "shop": format!("{}/btn_shop.png", base),
            "pill": format!("{}/btn_pill.png", base),
            "tankBox": format!("{}/tank_box.png", base),
            "circle": format!("{}/btn_circle.png", base),
            "chatWorld": format!("{}/chat_world.png", base),
        })
    };
    let buildings_map = |tid: &str| {
        let base = format!("/html5/assets_fvn/themes/buildings/{}", tid);
        serde_json::json!({
            "arena": [format!("{}/arena.png", base), format!("{}/arena_over.png", base)],
            "events": [format!("{}/events.png", base), format!("{}/events_over.png", base)],
            "shop": [format!("{}/shop.png", base), format!("{}/shop_over.png", base)],
            "pve": [format!("{}/pve.png", base), format!("{}/pve_over.png", base)],
        })
    };

    let (mut theme, default_particles) = match active_id {
        "noel" => (
            serde_json::json!({
                "id": "noel",
                "name": "Giáng Sinh · Noel",
                "tag": "Noel",
                "description": "Hòn đảo tuyết trắng với Đấu Trường phủ tuyết, Shop quà Noel, Cổng băng giá & bộ nút Giáng Sinh.",
                "image": "/html5/assets_fvn/themes/theme_noel.jpg?v=hd3",
                "defaultParticles": "snow",
                "accent": "#5ee0ff",
                "builtin": true,
                "buildings": buildings_map("noel"),
                "ui": ui_map("noel"),
            }),
            "snow",
        ),
        "halloween" => (
            serde_json::json!({
                "id": "halloween",
                "name": "Đêm Halloween",
                "tag": "Halloween",
                "description": "Đảo trăng tròn bí ẩn với tàu ma, Đấu Trường bí ngô, Shop phù thủy, Cổng tím & bộ nút Halloween.",
                "image": "/html5/assets_fvn/themes/theme_halloween.jpg?v=hd3",
                "defaultParticles": "spooky",
                "accent": "#b56cff",
                "builtin": true,
                "buildings": buildings_map("halloween"),
                "ui": ui_map("halloween"),
            }),
            "spooky",
        ),
        "tet" => (
            serde_json::json!({
                "id": "tet",
                "name": "Tết Nguyên Đán",
                "tag": "Tết",
                "description": "Đảo lễ hội rực rỡ với Đấu Trường cờ hoa, Shop bánh chưng dưa hấu, Cổng mặt trời & bộ nút Tết.",
                "image": "/html5/assets_fvn/themes/theme_tet.jpg?v=hd3",
                "defaultParticles": "petals",
                "accent": "#ffae34",
                "builtin": true,
                "buildings": buildings_map("tet"),
                "ui": ui_map("tet"),
            }),
            "petals",
        ),
        _ => (
            serde_json::json!({
                "id": "default",
                "name": "Đảo Cổ Điển (Mặc định)",
                "tag": "Mặc định",
                "description": "Hòn đảo mùa hè nắng xanh gốc Bang Bang 43 với 6 công trình hoạt ảnh.",
                "image": "/html5/assets_fvn/themes/theme_default.jpg",
                "defaultParticles": "none",
                "accent": "#3cc8ff",
                "builtin": true,
            }),
            "none",
        ),
    };

    if let Some(override_img) = raw_state
        .get("imageOverrides")
        .and_then(|m| m.get(active_id))
        .and_then(|x| x.as_str())
    {
        if let Some(obj) = theme.as_object_mut() {
            obj.insert("image".to_string(), serde_json::json!(override_img));
            obj.insert("hasOverride".to_string(), serde_json::json!(true));
        }
    }

    let effective_particles = if particles_mode == "auto" {
        default_particles
    } else {
        particles_mode
    };

    serde_json::json!({
        "success": true,
        "activeTheme": active_id,
        "theme": theme,
        "particles": particles_mode,
        "effectiveParticles": effective_particles,
        "updatedAt": updated_at,
    })
}

async fn write_simple_response(
    client: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status,
        content_type,
        body.len()
    );
    client.write_all(header.as_bytes()).await?;
    client.write_all(body).await
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn hex_decode_utf8(hex: &str) -> Option<String> {
    let bytes = hex.as_bytes();
    if bytes.is_empty() || bytes.len() % 2 != 0 || bytes.len() > 2048 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    String::from_utf8(out).ok()
}

fn resolve_safe_prefix_path(raw_path: &str, prefix: &str) -> Option<PathBuf> {
    let decoded = raw_path.replace("%20", " ");
    let rest = decoded.strip_prefix(prefix)?;
    let mut clean = PathBuf::new();
    for comp in Path::new(rest).components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

fn resolve_safe_relative_path(raw_path: &str) -> Option<PathBuf> {
    let decoded = raw_path.replace("%20", " ");
    let trimmed = decoded.trim_start_matches('/');
    let stripped = if trimmed.is_empty() || trimmed == "html5" || trimmed == "html5/" {
        "index.html"
    } else if let Some(rest) = trimmed.strip_prefix("html5/") {
        if rest.is_empty() {
            "index.html"
        } else {
            rest
        }
    } else {
        trimmed
    };

    let candidate = Path::new(stripped);
    let mut clean = PathBuf::new();
    for comp in candidate.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            _ => return None, // Reject `..`, root, or drive prefix
        }
    }
    if clean.as_os_str().is_empty() {
        clean.push("index.html");
    }
    Some(clean)
}

fn is_custom_halo_catalog_path(path_only: &str) -> bool {
    matches!(
        path_only,
        "/html5/m812_halo_catalog.json"
            | "/m812_halo_catalog.json"
            | "/html5/m83_presentation_catalog.json"
            | "/m83_presentation_catalog.json"
            | "/html5/m83_battle_halo_catalog.json"
            | "/m83_battle_halo_catalog.json"
    )
}

/// Dynamically injects custom local halos from `web_override/halos/custom_halos.json`
/// into the three HTML5 halo JSON catalogs without ever modifying read-only `D:\BANGBANG\www\`.
pub fn patch_custom_halo_catalog(path_only: &str, data: Vec<u8>) -> Vec<u8> {
    let reg_path = web_override_root().join("halos").join("custom_halos.json");
    let Ok(reg_raw) = std::fs::read_to_string(&reg_path) else {
        return data;
    };
    let Ok(reg_val) = serde_json::from_str::<serde_json::Value>(&reg_raw) else {
        return data;
    };
    let Some(reg_map) = reg_val.as_object() else {
        return data;
    };
    let Ok(mut doc) = serde_json::from_slice::<serde_json::Value>(&data) else {
        return data;
    };

    // Sort deterministically by numeric itemId
    let mut entries: Vec<(u64, &serde_json::Value)> = reg_map
        .iter()
        .filter_map(|(k, v)| k.parse::<u64>().ok().map(|id| (id, v)))
        .collect();
    entries.sort_by_key(|(id, _)| *id);

    if path_only.ends_with("m812_halo_catalog.json") {
        if let Some(arr) = doc.get_mut("supported").and_then(|v| v.as_array_mut()) {
            for (item_id, _) in &entries {
                let exists = arr.iter().any(|x| x.as_u64() == Some(*item_id));
                if !exists {
                    arr.push(serde_json::json!(*item_id));
                }
            }
        }
    } else if path_only.ends_with("m83_presentation_catalog.json") {
        if let Some(halos) = doc.get_mut("halos").and_then(|v| v.as_object_mut()) {
            let build_layer =
                |slug: &str, kind: &str, layer: &serde_json::Value| -> serde_json::Value {
                    let raw_url = layer
                        .get("url")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    let w = layer.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
                    let h = layer.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
                    let bytes = layer.get("bytes").and_then(|v| v.as_u64()).unwrap_or(0);
                    let sha256 = layer
                        .get("sha256")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default();
                    let url = versioned_halo_url(raw_url, sha256);
                    let fw = layer
                        .get("frameWidth")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(248);
                    let fh = layer
                        .get("frameHeight")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(164);
                    let count = layer.get("frames").and_then(|v| v.as_u64()).unwrap_or(24);
                    let cols = layer
                        .get("cols")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(2)
                        .max(1);
                    let pad = layer.get("pad").and_then(|v| v.as_u64()).unwrap_or(2);
                    let default_off_y = if kind == "surface" { -125 } else { -89 };
                    let off_x = layer
                        .get("offset")
                        .and_then(|o| o.get(0))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(-124);
                    let off_y = layer
                        .get("offset")
                        .and_then(|o| o.get(1))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(default_off_y);
                    let mut frames = Vec::with_capacity(count as usize);
                    for i in 0..count {
                        let c = i % cols;
                        let r = i / cols;
                        let sx = pad + c * (fw + pad);
                        let sy = pad + r * (fh + pad);
                        frames.push(serde_json::json!({
                            "sx": sx,
                            "sy": sy,
                            "w": fw,
                            "h": fh,
                            "offsetX": off_x,
                            "offsetY": off_y,
                            "sourceFrame": i + 1,
                            "empty": false,
                            "url": url,
                        }));
                    }
                    serde_json::json!({
                        "logical": format!("login_override/halos/{}/{}", slug, kind),
                        "frameRate": 24,
                        "mode": "root-timeline",
                        "frameMs": 1000.0 / 24.0,
                        "frameCount": count,
                        "asset": {
                            "url": url,
                            "width": w,
                            "height": h,
                            "bytes": bytes,
                            "sha256": sha256,
                        },
                        "playback": "loop",
                        "pixelExactFrameCrops": true,
                        "frames": frames,
                    })
                };
            for (item_id, m) in &entries {
                let buff_id = m.get("buffId").and_then(|v| v.as_u64()).unwrap_or(0);
                let slug = m.get("slug").and_then(|v| v.as_str()).unwrap_or("halo");
                let (Some(bot), Some(sur)) = (m.get("portraitBottom"), m.get("portraitSurface"))
                else {
                    continue;
                };
                let b_anc = bot
                    .get("anchor")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([100, 146]));
                let s_anc = sur
                    .get("anchor")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([100, 146]));
                halos.insert(
                    item_id.to_string(),
                    serde_json::json!({
                        "itemId": *item_id,
                        "buffId": buff_id,
                        "bottomAnchor": b_anc,
                        "surfaceAnchor": s_anc,
                        "bottom": build_layer(slug, "bottom", bot),
                        "surface": build_layer(slug, "surface", sur),
                    }),
                );
            }
        }
    } else if path_only.ends_with("m83_battle_halo_catalog.json") {
        for (item_id, m) in &entries {
            let buff_id = m.get("buffId").and_then(|v| v.as_u64()).unwrap_or(0);
            let slug = m.get("slug").and_then(|v| v.as_str()).unwrap_or("halo");
            let Some(bat) = m.get("battleTopDown") else {
                continue;
            };
            if buff_id == 0 {
                continue;
            }
            if let Some(map) = doc.get_mut("itemBuffIds").and_then(|v| v.as_object_mut()) {
                map.insert(item_id.to_string(), serde_json::json!(buff_id));
            }
            if let Some(buffs) = doc.get_mut("buffs").and_then(|v| v.as_object_mut()) {
                let raw_url = bat.get("url").and_then(|v| v.as_str()).unwrap_or_default();
                let w = bat.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
                let h = bat.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
                let bytes = bat.get("bytes").and_then(|v| v.as_u64()).unwrap_or(0);
                let sha256 = bat
                    .get("sha256")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let url = versioned_halo_url(raw_url, sha256);
                let fw = bat
                    .get("frameWidth")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(160);
                let fh = bat
                    .get("frameHeight")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(160);
                let count = bat.get("frames").and_then(|v| v.as_u64()).unwrap_or(36);
                let cols = bat.get("cols").and_then(|v| v.as_u64()).unwrap_or(6).max(1);
                let pad = bat.get("pad").and_then(|v| v.as_u64()).unwrap_or(2);
                let off_x = bat
                    .get("offset")
                    .and_then(|o| o.get(0))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(-80);
                let off_y = bat
                    .get("offset")
                    .and_then(|o| o.get(1))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(-80);
                let mut frames = Vec::with_capacity(count as usize);
                for i in 0..count {
                    let c = i % cols;
                    let r = i / cols;
                    let sx = pad + c * (fw + pad);
                    let sy = pad + r * (fh + pad);
                    frames.push(serde_json::json!({
                        "sx": sx,
                        "sy": sy,
                        "w": fw,
                        "h": fh,
                        "offsetX": off_x,
                        "offsetY": off_y,
                        "sourceFrame": i + 1,
                    }));
                }
                let swf_key = format!("halo/{}.swf", slug);
                buffs.insert(
                    buff_id.to_string(),
                    serde_json::json!({
                        "custom": true,
                        "buffId": buff_id,
                        "szBuffSwf": swf_key,
                        "nativeFields": {
                            "nBuffId": buff_id,
                            "iBuffLayer": 1,
                            "nFollowType": 0,
                            "nEffectType": 49,
                        },
                        "resource": {
                            "logical": format!("login_override/halos/{}/battle", slug),
                            "sourcePath": format!("web_override/halos/{}/{}_battle_atlas.png", slug, slug),
                            "url": format!("/login_override/halos/{}/{}.swf", slug, slug),
                            "exists": true,
                            "category": "swf",
                            "bytes": bytes,
                            "sha256": sha256,
                            "derived": {
                                "mode": "root-timeline",
                                "nativeConsumer": "AutoCenterLoader",
                                "rootFrameCount": count,
                                "headerFps": 24,
                                "originalStageRect": [0.0, 0.0, 1.0, 1.0],
                                "nativeBounds": [-80.0, -80.0, 80.0, 80.0],
                                "viewport": [-80, -80, 80, 80],
                                "autoCenterOffset": {"x": 0, "y": 0},
                                "timing": {
                                    "clock": "FlashStage",
                                    "nominalTickMs": 1000.0 / 24.0,
                                    "ticksPerFrame": 1,
                                },
                                "animation": {
                                    "loopCount": 0,
                                    "includeLastFrame": true,
                                },
                                "asset": {
                                    "url": url,
                                    "width": w,
                                    "height": h,
                                    "bytes": bytes,
                                    "sha256": sha256,
                                    "category": "derived-swf-atlas",
                                },
                                "frames": frames,
                            },
                        },
                    }),
                );
            }
        }
    }

    serde_json::to_vec(&doc).unwrap_or(data)
}

fn versioned_halo_url(url: &str, sha256: &str) -> String {
    let tag: String = sha256.chars().take(12).collect();
    if url.is_empty() || tag.is_empty() || url.contains('?') {
        url.to_string()
    } else {
        format!("{}?v={}", url, tag)
    }
}

/// Portrait the player wears; everybody without one gets the default picture.
fn avatar_url(conn: &rusqlite::Connection, pid: u64) -> String {
    let av_id: i64 = conn
        .query_row(
            "SELECT state FROM worlds WHERE profile_id=?1",
            rusqlite::params![pid as i64],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("avatar").and_then(|x| x.as_i64()))
        .unwrap_or(2801001);
    let icon: Option<String> = conn
        .query_row(
            "SELECT szIconPath1 FROM client_ItemTemplate_table WHERE CAST(nItemId AS INTEGER)=?1 LIMIT 1",
            rusqlite::params![av_id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .filter(|s| !s.trim().is_empty());
    match icon {
        Some(fname) => format!("/rez/zh_CN/char/header/{}", fname.trim()),
        None => "/rez/zh_CN/char/header/boy001.png".to_string(),
    }
}

/// Computes short content hashes (`ov-<10hex>`) for every JS file in `web_override/html5/`
/// and rewrites `m813-runtime-importmap`, `modulepreload`, and `<script src="./fvn_events.js?...">`
/// inside `index.html` so browsers & Cloudflare load updated overrides automatically without Ctrl+Shift+R.
fn rewrite_index_override_versions(mut html: String) -> String {
    use sha2::{Digest, Sha256};

    let ov_dir = web_override_root().join("html5");
    let Ok(rd) = std::fs::read_dir(&ov_dir) else {
        return html;
    };
    let mut versions: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !fname.ends_with(".js") {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&path) {
            let mut h = Sha256::new();
            h.update(&bytes);
            let digest = h.finalize();
            let mut hex = String::with_capacity(10);
            for b in digest.iter().take(5) {
                hex.push_str(&format!("{:02x}", b));
            }
            versions.insert(fname.to_string(), format!("ov-{}", hex));
        }
    }
    if versions.is_empty() {
        return html;
    }

    // 1. Rewrite `<script type="importmap" id="m813-runtime-importmap">...</script>`
    let start_marker = "<script type=\"importmap\" id=\"m813-runtime-importmap\">";
    if let Some(s_idx) = html.find(start_marker) {
        let json_start = s_idx + start_marker.len();
        if let Some(rel_end) = html[json_start..].find("</script>") {
            let json_end = json_start + rel_end;
            if let Ok(mut imap) =
                serde_json::from_str::<serde_json::Value>(&html[json_start..json_end])
            {
                if let Some(imports) = imap.get_mut("imports").and_then(|v| v.as_object_mut()) {
                    for (fname, ver) in &versions {
                        let key = format!("./{}", fname);
                        let val = format!("./{}?v={}", fname, ver);
                        imports.insert(key, serde_json::Value::String(val));
                    }
                    if let Ok(new_json) = serde_json::to_string_pretty(&imap) {
                        html = format!(
                            "{}\n{}\n{}",
                            &html[..json_start],
                            new_json,
                            &html[json_end..]
                        );
                    }
                }
            }
        }
    }

    // 2. Rewrite direct `<script type="module" src="./fvn_events.js?...">` and `<link rel="modulepreload" ...>`
    for (fname, ver) in &versions {
        let prefix = format!("./{}?", fname);
        let mut cursor = 0usize;
        while let Some(pos) = html[cursor..].find(&prefix) {
            let abs = cursor + pos;
            let after = abs + prefix.len();
            if let Some(qend_rel) = html[after..].find('"') {
                let qend = after + qend_rel;
                let slice = &html[after..qend];
                if !slice.contains(&format!("v={}", ver)) && !slice.contains('\n') {
                    let replacement = format!("v={}", ver);
                    html.replace_range(after..qend, &replacement);
                    cursor = after + replacement.len();
                    continue;
                }
            }
            cursor = after;
        }
    }

    html
}

fn guess_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("gif") => "image/gif",
        Some("ico") => "image/x-icon",
        Some("wasm") => "application/wasm",
        Some("mp3") => "audio/mpeg",
        Some("ogg") => "audio/ogg",
        Some("wav") => "audio/wav",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_path_resolution_handles_base_html5_and_blocks_traversal() {
        assert_eq!(
            resolve_safe_relative_path("/"),
            Some(PathBuf::from("index.html"))
        );
        assert_eq!(
            resolve_safe_relative_path("/html5/"),
            Some(PathBuf::from("index.html"))
        );
        assert_eq!(
            resolve_safe_relative_path("/html5/net.js"),
            Some(PathBuf::from("net.js"))
        );
        assert_eq!(
            resolve_safe_relative_path("/m7_robo_hud.js"),
            Some(PathBuf::from("m7_robo_hud.js"))
        );
        assert_eq!(resolve_safe_relative_path("/html5/../../secret.txt"), None);
    }

    #[test]
    fn custom_halo_catalog_injection_registers_all_custom_halos() {
        let supported_in = serde_json::json!({"schemaVersion": 1, "supported": [5500002, 5500008]});
        let supported_out: serde_json::Value = serde_json::from_slice(&patch_custom_halo_catalog(
            "/html5/m812_halo_catalog.json",
            serde_json::to_vec(&supported_in).unwrap(),
        ))
        .unwrap();
        let sup: Vec<u64> = supported_out["supported"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_u64())
            .collect();
        for id in crate::player_loadout::CUSTOM_HALOS.map(u64::from) {
            assert!(
                sup.contains(&id),
                "missing halo {} in m812_halo_catalog",
                id
            );
        }

        let pres_in = serde_json::json!({"halos": {}});
        let pres_out: serde_json::Value = serde_json::from_slice(&patch_custom_halo_catalog(
            "/html5/m83_presentation_catalog.json",
            serde_json::to_vec(&pres_in).unwrap(),
        ))
        .unwrap();
        for id in crate::player_loadout::CUSTOM_HALOS.map(|id| id.to_string()) {
            let h = &pres_out["halos"][id];
            assert_eq!(h["bottom"]["frames"].as_array().unwrap().len(), 24);
            assert_eq!(h["surface"]["frames"].as_array().unwrap().len(), 24);
            assert_eq!(h["bottom"]["frames"][0]["offsetY"].as_i64(), Some(-89));
            assert_eq!(h["surface"]["frames"][0]["offsetY"].as_i64(), Some(-125));
            assert_eq!(h["bottom"]["asset"]["sha256"].as_str().unwrap().len(), 64);
            assert_eq!(h["surface"]["asset"]["sha256"].as_str().unwrap().len(), 64);
        }

        let bat_in = serde_json::json!({"itemBuffIds": {}, "buffs": {}});
        let bat_out: serde_json::Value = serde_json::from_slice(&patch_custom_halo_catalog(
            "/html5/m83_battle_halo_catalog.json",
            serde_json::to_vec(&bat_in).unwrap(),
        ))
        .unwrap();
        for (iid, bid) in [
            ("5500012", 15012u64),
            ("5500013", 15013),
            ("5500014", 15014),
        ] {
            assert_eq!(bat_out["itemBuffIds"][iid].as_u64(), Some(bid));
            let b = &bat_out["buffs"][bid.to_string()];
            assert_eq!(b["custom"].as_bool(), Some(true));
            assert_eq!(
                b["resource"]["derived"]["nativeConsumer"].as_str(),
                Some("AutoCenterLoader")
            );
            assert_eq!(
                b["resource"]["derived"]["frames"].as_array().unwrap().len(),
                36
            );
            assert_eq!(
                b["resource"]["derived"]["asset"]["sha256"]
                    .as_str()
                    .unwrap()
                    .len(),
                64
            );
            assert!(
                b["resource"]["url"].as_str().unwrap().ends_with(".swf"),
                "outer resource.url must end with .swf so BattleAssets.loadResource loads derived.asset"
            );
            assert!(
                b["resource"]["derived"]["asset"]["url"]
                    .as_str()
                    .unwrap()
                    .contains("?v="),
                "battle halo atlas URL must carry content-hash ?v= to bypass Cloudflare/browser cache"
            );
        }

        let sample_html = "<script type=\"importmap\" id=\"m813-runtime-importmap\">{\"imports\":{\"./m83_battle_halo.js\":\"./m83_battle_halo.js?v=old\"}}</script><script type=\"module\" src=\"./fvn_events.js?v=old\"></script>";
        let rewritten = rewrite_index_override_versions(sample_html.to_string());
        assert!(rewritten.contains("./m83_battle_halo.js?v=ov-"));
        assert!(rewritten.contains("./fvn_events.js?v=ov-"));

        // Equip validation accepts all custom halos while keeping bot RNG SUPPORTED_HALOS at 6
        assert_eq!(crate::player_loadout::SUPPORTED_HALOS.len(), 6);
        for id in crate::player_loadout::CUSTOM_HALOS {
            let mut body = Vec::new();
            let uuid = b"tank-uuid-1";
            body.extend_from_slice(&(uuid.len() as u16).to_le_bytes());
            body.extend_from_slice(uuid);
            body.extend_from_slice(&id.to_le_bytes());
            let parsed = crate::account_ops::parse_halo_payload(&body).unwrap();
            assert_eq!(parsed, ("tank-uuid-1".to_string(), id));
        }
    }

    #[test]
    fn event_login_days_persists_across_days_and_migrates_claimed_newbie() {
        let tmp = std::env::temp_dir().join(format!(
            "bangbang_rust_event_days_test_{}.sqlite3",
            crate::sixcube::now_unix_ms()
        ));
        let db = crate::db::DbStore::open(&tmp).expect("open db");
        let u1 = db.register("ev_user_new", "secret123").expect("u1");
        let u2 = db.register("ev_user_mig", "secret123").expect("u2");

        // Brand-new user: day 1 on first login, stays day 1 on repeated same-day checks
        let (c1, d1, today) = db
            .with_conn(|c| Ok(touch_and_load_event_state(c, u1.profile_id)))
            .unwrap();
        assert!(c1.is_empty());
        assert_eq!(d1, 1);
        let (_, d1_again, _) = db
            .with_conn(|c| Ok(touch_and_load_event_state(c, u1.profile_id)))
            .unwrap();
        assert_eq!(d1_again, 1);

        // Simulate next day by replacing saved date with an earlier date -> increments to 2!
        db.with_conn_mut(|c| {
            let lkey = format!("events_login_days:{}", u1.profile_id);
            c.execute(
                "UPDATE settings SET value=?1 WHERE name=?2",
                rusqlite::params![
                    serde_json::json!({"dates":["2026-12-01"],"base_offset":0}).to_string(),
                    &lkey
                ],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .unwrap();
        let (_, d2, t2) = db
            .with_conn(|c| Ok(touch_and_load_event_state(c, u1.profile_id)))
            .unwrap();
        assert_eq!(t2, today);
        assert_eq!(d2, 2);

        // Legacy user who already claimed newbie:1 & growth:lv5 before migration -> immediately gets login_days=2 and preserves growth:lv5
        db.with_conn_mut(|c| {
            let skey = format!("events_claimed:{}", u2.profile_id);
            c.execute(
                "INSERT INTO settings(name,value) VALUES(?1,?2)",
                rusqlite::params![
                    &skey,
                    serde_json::json!({"newbie:1": true, "growth:lv5": true}).to_string()
                ],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
        .unwrap();
        let (cmig, dmig, _) = db
            .with_conn(|c| Ok(touch_and_load_event_state(c, u2.profile_id)))
            .unwrap();
        assert_eq!(cmig.get("growth:lv5").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(cmig.get("newbie:1").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(dmig, 2);

        let _ = std::fs::remove_file(&tmp);
    }
}

fn store_list_bans(c: &rusqlite::Connection) -> Vec<serde_json::Value> {
    let Ok(mut stmt) = c.prepare(
        "SELECT ip, reason, created_at, expires_at FROM blocked_ips ORDER BY created_at DESC",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok(serde_json::json!({
            "ip": r.get::<_, String>(0)?,
            "reason": r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            "createdAt": r.get::<_, Option<i64>>(2)?.unwrap_or(0),
            "expiresAt": r.get::<_, Option<i64>>(3)?.unwrap_or(0),
        }))
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}
