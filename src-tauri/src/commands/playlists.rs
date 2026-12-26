use std::path::Path;
use tauri::{AppHandle, State};

use crate::core::errors::FluxError;
use crate::core::events::{emit, names};
use crate::core::models::{DownloadJob, DownloadRequest, PlaylistMetadata, QueuePlaylistRequest};
use crate::core::state::AppState;
use crate::core::validation::{sanitize_filename, validate_save_directory};
use crate::storage::settings as settings_store;

fn playlist_item_exists_on_disk(dir: &Path, title: &str, target_ext: &str) -> bool {
    let safe = sanitize_filename(title);
    let mut exts = vec![
        target_ext, "mp4", "mkv", "webm", "mov", "avi", "mp3", "m4a", "flac", "wav", "opus",
        "ogg", "srt", "vtt", "ass",
    ];
    exts.dedup();
    exts.into_iter().any(|ext| {
        !ext.is_empty() && dir.join(format!("{safe}.{ext}")).is_file()
    })
}

#[tauri::command]
pub async fn get_playlist_items(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
) -> Result<PlaylistMetadata, FluxError> {
    let pl = state.extractor.inspect_playlist(&url).await?;
    emit(&app, names::PLAYLIST_LOADED, pl.clone());
    Ok(pl)
}

#[tauri::command]
pub async fn queue_playlist(
    app: AppHandle,
    state: State<'_, AppState>,
    request: QueuePlaylistRequest,
) -> Result<Vec<DownloadJob>, FluxError> {
    let req_mode = request.media_mode.as_deref().unwrap_or("");
    let (format_id, media_mode, default_ext, quality_label) = match (req_mode, request.quality_preset.as_str()) {
        ("audio", _) | (_, "audio") => ("bestaudio/best", "audio", "m4a", "Best audio"),
        ("subtitles", _) => ("best", "subtitles", "srt", "Subtitles"),
        (_, "2160p") => ("bv*[height<=2160]+ba/b[height<=2160]/wv*+ba/w", "video", "mp4", "2160p"),
        (_, "1440p") => ("bv*[height<=1440]+ba/b[height<=1440]/wv*+ba/w", "video", "mp4", "1440p"),
        (_, "1080p") => ("bv*[height<=1080]+ba/b[height<=1080]/wv*+ba/w", "video", "mp4", "1080p"),
        (_, "720p") => ("bv*[height<=720]+ba/b[height<=720]/wv*+ba/w", "video", "mp4", "720p"),
        (_, "480p") => ("bv*[height<=480]+ba/b[height<=480]/wv*+ba/w", "video", "mp4", "480p"),
        (_, "360p") => ("bv*[height<=360]+ba/b[height<=360]/wv*+ba/w", "video", "mp4", "360p"),
        _ => ("bv*+ba/b/wv*+ba/w", "video", "mp4", "Best available"),
    };
    let format_ext = request
        .format_ext
        .as_deref()
        .map(|s| s.to_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_ext.to_string());
    let sub_enabled = request.subtitles_enabled || media_mode == "subtitles";
    let sub_lang = request
        .subtitle_language
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "en".to_string());

    let group_id = uuid::Uuid::new_v4().to_string();
    let group_title = request
        .group_title
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| Some("Playlist".to_string()));
    let folder_name = sanitize_filename(group_title.as_deref().unwrap_or("Playlist"));
    let base_dir = validate_save_directory(&request.save_path)?;
    let playlist_dir = base_dir.join(folder_name);
    let playlist_dir = validate_save_directory(&playlist_dir.to_string_lossy())?;
    let playlist_save_path = playlist_dir.to_string_lossy().to_string();

    let settings = settings_store::load_settings(&state.db).unwrap_or_default();
    let configured_sub_mode = match settings.subtitle_mode.as_str() {
        "embed" => "embed",
        _ => "separate",
    };

    let mut queued = Vec::new();
    for item in request.items {
        if !item.available || item.url.is_empty() {
            continue;
        }
        if playlist_item_exists_on_disk(&playlist_dir, &item.title, &format_ext) {
            continue;
        }
        let est_bytes = item.duration_seconds.map(|d| {
            let kbps: u64 = match (media_mode, request.quality_preset.as_str()) {
                ("audio", _) => 192,
                ("subtitles", _) => 1,
                (_, "2160p") => 14_128,
                (_, "1440p") => 7_128,
                (_, "1080p") => 2_928,
                (_, "720p") => 1_628,
                (_, "480p") => 928,
                (_, "360p") => 578,
                _ => 2_928,
            };
            d.saturating_mul(kbps).saturating_mul(125)
        });
        let dl_req = DownloadRequest {
            url: item.url,
            media_id: Some(item.id),
            title: item.title,
            media_mode: media_mode.into(),
            format_id: format_id.into(),
            quality_label: quality_label.into(),
            format_ext: format_ext.clone(),
            estimated_size: est_bytes,
            subtitles_enabled: sub_enabled,
            subtitle_mode: if sub_enabled {
                configured_sub_mode.into()
            } else {
                "off".into()
            },
            subtitle_language: sub_lang.clone(),
            subtitle_type: "both".into(),
            save_path: playlist_save_path.clone(),
            group_id: Some(group_id.clone()),
            group_title: group_title.clone(),
        };
        match state.downloads.enqueue_job(&app, dl_req, false).await {
            Ok(job) => queued.push(job),
            Err(FluxError::Duplicate(_)) => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(queued)
}
