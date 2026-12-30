use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::AppHandle;

use crate::core::events::{emit, names};
use crate::core::validation::validate_http_url;

#[derive(Clone)]
pub struct ClipboardMonitor {
    enabled: Arc<AtomicBool>,
}

impl ClipboardMonitor {
    pub fn new(initial_enabled: bool) -> Self {
        Self {
            enabled: Arc::new(AtomicBool::new(initial_enabled)),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::SeqCst);
    }

    pub fn spawn(&self, app: AppHandle) {
        let enabled = self.enabled.clone();
        tauri::async_runtime::spawn(async move {
            let mut last_seen = String::new();
            let mut clipboard: Option<arboard::Clipboard> = None;
            loop {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                if !enabled.load(Ordering::Relaxed) {
                    clipboard = None;
                    continue;
                }
                if clipboard.is_none() {
                    clipboard = arboard::Clipboard::new().ok();
                }
                if let Some(cb) = clipboard.as_mut() {
                    match cb.get_text() {
                        Ok(text) => {
                            let trimmed = text.trim().to_string();
                            if trimmed != last_seen && validate_http_url(&trimmed).is_ok() {
                                last_seen = trimmed.clone();
                                emit(
                                    &app,
                                    names::CLIPBOARD_URL_DETECTED,
                                    serde_json::json!({ "url": trimmed }),
                                );
                            }
                        }
                        Err(_) => {
                            // Reset handle if the clipboard lock/session became stale
                            clipboard = None;
                        }
                    }
                }
            }
        });
    }
}
