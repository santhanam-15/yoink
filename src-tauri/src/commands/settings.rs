use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};
use tokio::sync::RwLock;

use crate::core::errors::FluxError;
use crate::core::events::{emit, names};
use crate::core::models::{AppSettings, EngineInfo, EngineStatus, NetworkProfile};
use crate::core::state::AppState;
use crate::integrations::browser::is_browser_extension_connected;
use crate::media::ffmpeg::check_ffmpeg_health;
use crate::storage::settings as settings_store;

const ENGINE_CACHE_TTL: Duration = Duration::from_secs(300);

static ENGINE_HEALTH_CACHE: OnceLock<RwLock<Option<(Instant, EngineInfo, EngineInfo)>>> =
    OnceLock::new();

fn health_cache() -> &'static RwLock<Option<(Instant, EngineInfo, EngineInfo)>> {
    ENGINE_HEALTH_CACHE.get_or_init(|| RwLock::new(None))
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, FluxError> {
    settings_store::load_settings(&state.db)
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, FluxError> {
    settings_store::save_settings(&state.db, &settings)?;
    state.clipboard.set_enabled(settings.clipboard_monitoring);
    state
        .downloads
        .set_max_parallel(settings.parallel_downloads)
        .await;
    state
        .downloads
        .set_smart_network_mode(settings.smart_network_mode)
        .await;
    state
        .bandwidth
        .set_limit(settings.bandwidth_limit_kbps, settings.network_profile.clone())
        .await;
    Ok(settings)
}

#[tauri::command]
pub async fn get_engine_status(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<EngineStatus, FluxError> {
    let cached = {
        let guard = health_cache().read().await;
        guard
            .as_ref()
            .filter(|(ts, yt, ff)| yt.available && ff.available && ts.elapsed() < ENGINE_CACHE_TTL)
            .map(|(_, yt, ff)| (yt.clone(), ff.clone()))
    };

    let (yt_dlp, ffmpeg) = if let Some((yt, ff)) = cached {
        (yt, ff)
    } else {
        let (yt, ff) = tokio::join!(state.extractor.check_health(), check_ffmpeg_health());
        if yt.available && ff.available {
            let mut guard = health_cache().write().await;
            *guard = Some((Instant::now(), yt.clone(), ff.clone()));
        }
        (yt, ff)
    };

    let status = EngineStatus {
        rust_backend: EngineInfo {
            available: true,
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
            message: "Connected".into(),
        },
        yt_dlp,
        ffmpeg,
        browser_extension_connected: is_browser_extension_connected(),
    };
    emit(&app, names::ENGINE_STATUS, status.clone());
    Ok(status)
}

#[tauri::command]
pub async fn set_bandwidth_limit(
    state: State<'_, AppState>,
    limit_kbps: Option<u64>,
    profile: NetworkProfile,
) -> Result<AppSettings, FluxError> {
    let mut settings = settings_store::load_settings(&state.db)?;
    settings.bandwidth_limit_kbps = limit_kbps;
    settings.network_profile = profile.clone();
    settings_store::save_settings(&state.db, &settings)?;
    state.bandwidth.set_limit(limit_kbps, profile).await;
    Ok(settings)
}

#[tauri::command]
pub async fn set_parallel_downloads(
    state: State<'_, AppState>,
    count: u8,
) -> Result<AppSettings, FluxError> {
    let clamped = count.clamp(1, 5);
    let mut settings = settings_store::load_settings(&state.db)?;
    settings.parallel_downloads = clamped;
    settings_store::save_settings(&state.db, &settings)?;
    state.downloads.set_max_parallel(clamped).await;
    Ok(settings)
}
