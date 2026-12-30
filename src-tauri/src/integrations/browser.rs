use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex as StdMutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::core::events::{emit, names};
use crate::core::state::AppState;
use crate::core::validation::validate_http_url;

pub const BRIDGE_ADDR: &str = "127.0.0.1:47123";

static LAST_PING_SECS: AtomicU64 = AtomicU64::new(0);
static SMART_MODE: AtomicBool = AtomicBool::new(true);
static NOTIF_SEQ: AtomicU64 = AtomicU64::new(0);
static BOOT_ID: OnceLock<u64> = OnceLock::new();

fn boot_id() -> u64 {
    *BOOT_ID.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(1)
    })
}

#[derive(Clone, Serialize)]
struct CompletedNotification {
    seq: u64,
    id: String,
    title: String,
    format: String,
    output_path: String,
}

static COMPLETED_QUEUE: OnceLock<StdMutex<VecDeque<CompletedNotification>>> = OnceLock::new();

fn completed_queue() -> &'static StdMutex<VecDeque<CompletedNotification>> {
    COMPLETED_QUEUE.get_or_init(|| StdMutex::new(VecDeque::with_capacity(32)))
}

pub fn record_completed_download(id: &str, title: &str, format: &str, output_path: &str) {
    let seq = NOTIF_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    if let Ok(mut q) = completed_queue().lock() {
        if q.len() >= 32 {
            q.pop_front();
        }
        q.push_back(CompletedNotification {
            seq,
            id: id.to_string(),
            title: title.to_string(),
            format: format.to_uppercase(),
            output_path: output_path.to_string(),
        });
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn is_browser_extension_connected() -> bool {
    let last = LAST_PING_SECS.load(Ordering::Relaxed);
    last > 0 && now_secs().saturating_sub(last) <= 90
}

pub fn set_smart_mode_flag(enabled: bool) {
    SMART_MODE.store(enabled, Ordering::Relaxed);
}

pub fn get_smart_mode_flag() -> bool {
    SMART_MODE.load(Ordering::Relaxed)
}

fn is_playlist_url(url: &str) -> bool {
    url.contains("/playlist?") || (url.contains("list=") && !url.contains("v="))
}

async fn write_response(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\n\
Content-Type: application/json\r\n\
Access-Control-Allow-Origin: *\r\n\
Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
Access-Control-Allow-Headers: Content-Type\r\n\
Content-Length: {}\r\n\
Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes()).await;
    let _ = stream.flush().await;
}

async fn handle_client(mut stream: TcpStream, app: AppHandle) {
    let mut buf = vec![0u8; 65536];
    let mut total = 0usize;

    loop {
        match stream.read(&mut buf[total..]).await {
            Ok(0) => break,
            Ok(n) => {
                total += n;
                let s = String::from_utf8_lossy(&buf[..total]);
                if let Some(hdr_end) = s.find("\r\n\r\n") {
                    let headers = &s[..hdr_end];
                    let content_len = headers
                        .lines()
                        .find_map(|l| {
                            let low = l.to_ascii_lowercase();
                            low.strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    let body_start = hdr_end + 4;
                    if total >= body_start + content_len || total >= buf.len() {
                        break;
                    }
                } else if total >= buf.len() {
                    break;
                }
            }
            Err(_) => return,
        }
    }

    if total == 0 {
        return;
    }

    let raw = String::from_utf8_lossy(&buf[..total]);
    let mut lines = raw.lines();
    let req_line = match lines.next() {
        Some(l) => l,
        None => return,
    };
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    if method == "OPTIONS" {
        write_response(&mut stream, "204 No Content", "").await;
        return;
    }

    let body_str = raw
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.trim())
        .unwrap_or("");

    match (method, path) {
        ("GET", p) if p == "/notifications" || p.starts_with("/notifications?") => {
            LAST_PING_SECS.store(now_secs(), Ordering::Relaxed);
            let since: u64 = p
                .split_once('?')
                .and_then(|(_, qs)| {
                    qs.split('&').find_map(|kv| {
                        let (k, v) = kv.split_once('=')?;
                        if k == "since" {
                            v.parse::<u64>().ok()
                        } else {
                            None
                        }
                    })
                })
                .unwrap_or(0);
            let current_seq = NOTIF_SEQ.load(Ordering::SeqCst);
            let items: Vec<CompletedNotification> = completed_queue()
                .lock()
                .map(|q| q.iter().filter(|n| n.seq > since).cloned().collect())
                .unwrap_or_default();
            let payload = json!({
                "boot_id": boot_id(),
                "seq": current_seq,
                "items": items
            });
            write_response(&mut stream, "200 OK", &payload.to_string()).await;
        }
        ("GET", "/health") => {
            LAST_PING_SECS.store(now_secs(), Ordering::Relaxed);
            let payload = json!({
                "app": "yoink",
                "version": env!("CARGO_PKG_VERSION"),
                "smart_mode": get_smart_mode_flag(),
                "connected": true
            });
            write_response(&mut stream, "200 OK", &payload.to_string()).await;
        }
        ("POST", "/smart-mode") => {
            LAST_PING_SECS.store(now_secs(), Ordering::Relaxed);
            let parsed: Value = serde_json::from_str(body_str).unwrap_or(Value::Null);
            let enabled = parsed
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            set_smart_mode_flag(enabled);
            emit(&app, names::EXTENSION_SMART_MODE, json!({ "enabled": enabled }));
            write_response(
                &mut stream,
                "200 OK",
                &json!({ "ok": true, "smart_mode": enabled }).to_string(),
            )
            .await;
        }
        ("POST", "/inspect") => {
            LAST_PING_SECS.store(now_secs(), Ordering::Relaxed);
            let parsed: Value = match serde_json::from_str(body_str) {
                Ok(v) => v,
                Err(_) => {
                    write_response(&mut stream, "400 Bad Request", r#"{"error":"Invalid JSON"}"#).await;
                    return;
                }
            };
            let url = parsed.get("url").and_then(|v| v.as_str()).unwrap_or("");
            if validate_http_url(url).is_err() {
                write_response(&mut stream, "400 Bad Request", r#"{"error":"Invalid URL"}"#).await;
                return;
            }
            let Some(state) = app.try_state::<AppState>() else {
                write_response(&mut stream, "503 Service Unavailable", r#"{"error":"App not ready"}"#).await;
                return;
            };
            let result = if is_playlist_url(url) {
                state
                    .extractor
                    .inspect_playlist(url)
                    .await
                    .and_then(|m| serde_json::to_value(m).map_err(|e| crate::core::errors::FluxError::Internal(e.to_string())))
            } else {
                crate::commands::metadata::fetch_metadata_cached(&state, url)
                    .await
                    .and_then(|m| serde_json::to_value(m).map_err(|e| crate::core::errors::FluxError::Internal(e.to_string())))
            };
            match result {
                Ok(val) => write_response(&mut stream, "200 OK", &val.to_string()).await,
                Err(e) => {
                    let msg = json!({ "error": e.to_string() }).to_string();
                    write_response(&mut stream, "500 Internal Server Error", &msg).await;
                }
            }
        }
        ("POST", "/add") => {
            LAST_PING_SECS.store(now_secs(), Ordering::Relaxed);
            let parsed: Value = match serde_json::from_str(body_str) {
                Ok(v) => v,
                Err(_) => {
                    write_response(&mut stream, "400 Bad Request", r#"{"error":"Invalid JSON"}"#).await;
                    return;
                }
            };
            let url = parsed.get("url").and_then(|v| v.as_str()).unwrap_or("");
            if validate_http_url(url).is_err() {
                write_response(&mut stream, "400 Bad Request", r#"{"error":"Invalid URL"}"#).await;
                return;
            }
            // Emit to frontend so it queues in background without stealing window focus
            emit(&app, names::EXTENSION_ADD_URL, parsed);
            write_response(&mut stream, "200 OK", r#"{"ok":true}"#).await;
        }
        _ => {
            write_response(&mut stream, "404 Not Found", r#"{"error":"Not found"}"#).await;
        }
    }
}

pub fn spawn_bridge(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let listener = match TcpListener::bind(BRIDGE_ADDR).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[yoink-bridge] failed to bind {BRIDGE_ADDR}: {e}");
                return;
            }
        };
        loop {
            if let Ok((stream, _)) = listener.accept().await {
                let handle = app.clone();
                tokio::spawn(async move {
                    handle_client(stream, handle).await;
                });
            }
        }
    });
}
