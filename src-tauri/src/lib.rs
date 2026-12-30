pub mod commands;
pub mod core;
pub mod downloader;
pub mod extractor;
pub mod integrations;
pub mod media;
pub mod network;
pub mod storage;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, WindowEvent};

use crate::core::errors::FluxError;
use crate::core::state::AppState;
use crate::core::validation::{apply_no_window_std, validate_http_url};
use crate::storage::database::{default_db_path, Database};
use crate::storage::settings as settings_store;

#[tauri::command]
async fn open_external_url(url: String) -> Result<(), FluxError> {
    let valid = validate_http_url(&url)?;
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("cmd");
        apply_no_window_std(&mut cmd);
        cmd.args(["/C", "start", "", valid.as_str()])
            .spawn()
            .map_err(|e| FluxError::Internal(format!("Failed to open browser: {e}")))?;
    }
    Ok(())
}

#[tauri::command]
fn set_extension_smart_mode(enabled: bool) {
    crate::integrations::browser::set_smart_mode_flag(enabled);
}

#[tauri::command]
fn get_extension_bridge_status() -> serde_json::Value {
    serde_json::json!({
        "bridge_addr": crate::integrations::browser::BRIDGE_ADDR,
        "connected": crate::integrations::browser::is_browser_extension_connected(),
        "smart_mode": crate::integrations::browser::get_smart_mode_flag(),
    })
}

fn perform_full_shutdown(app: &tauri::AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(state) = handle.try_state::<AppState>() {
            state.downloads.shutdown_cleanup().await;
            let _ = crate::storage::jobs::clear_completed_jobs(&state.db);
        }
        handle.exit(0);
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("Failed to resolve Tauri app data directory");
            let db = Database::open(&default_db_path(data_dir))
                .expect("Failed to open SQLite database");
            let state = AppState::init(db).expect("Failed to initialize AppState");

            state.downloads.spawn_scheduler(app.handle().clone());
            state.clipboard.spawn(app.handle().clone());
            crate::integrations::browser::spawn_bridge(app.handle().clone());

            app.manage(state);

            let open_item = MenuItem::with_id(app, "open", "Open", true, None::<&str>)?;
            let exit_item = MenuItem::with_id(app, "exit", "Exit", true, None::<&str>)?;
            let tray_menu = Menu::with_items(app, &[&open_item, &exit_item])?;

            let mut tray_builder = TrayIconBuilder::with_id("yoink-tray")
                .menu(&tray_menu)
                .tooltip("Yoink — Video Downloader")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.unminimize();
                            let _ = win.set_focus();
                        }
                    }
                    "exit" => {
                        perform_full_shutdown(app);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(win) = tray.app_handle().get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.unminimize();
                            let _ = win.set_focus();
                        }
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            tray_builder.build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let run_in_bg = app
                    .try_state::<AppState>()
                    .and_then(|s| settings_store::load_settings(&s.db).ok())
                    .map(|st| st.run_in_background)
                    .unwrap_or(true);

                if run_in_bg {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    api.prevent_close();
                    perform_full_shutdown(app);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            open_external_url,
            set_extension_smart_mode,
            get_extension_bridge_status,
            commands::metadata::inspect_media,
            commands::metadata::get_available_formats,
            commands::metadata::get_subtitles,
            commands::downloads::download_now,
            commands::downloads::add_to_queue,
            commands::downloads::get_download_queue,
            commands::downloads::pause_download,
            commands::downloads::resume_download,
            commands::downloads::cancel_download,
            commands::downloads::retry_download,
            commands::downloads::remove_download,
            commands::downloads::clear_completed_downloads,
            commands::playlists::get_playlist_items,
            commands::playlists::queue_playlist,
            commands::library::get_library,
            commands::library::reveal_in_folder,
            commands::library::browse_folder,
            commands::library::browse_file,
            commands::conversion::convert_media,
            commands::conversion::cancel_conversion,
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::settings::get_engine_status,
            commands::settings::set_bandwidth_limit,
            commands::settings::set_parallel_downloads,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Flux");
}
