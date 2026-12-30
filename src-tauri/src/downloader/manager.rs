use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use chrono::Utc;
use tauri::AppHandle;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{Mutex, Notify};
use uuid::Uuid;

use crate::core::errors::FluxError;
use crate::core::events::{emit, names};
use crate::core::models::{DownloadJob, DownloadRequest, JobStatus, LibraryEntry};
use crate::core::validation::{
    apply_no_window_tokio, sanitize_filename, validate_http_url, validate_save_directory,
};
use crate::downloader::progress::parse_progress_line;
use crate::downloader::retry::compute_file_sha256;
use crate::media::ffmpeg::locate_ffmpeg;
use crate::media::subtitles::build_ytdlp_subtitle_args;
use crate::network::bandwidth::BandwidthManager;
use crate::storage::database::Database;
use crate::storage::{jobs as job_store, library as lib_store, settings as settings_store};

enum ControlSignal {
    Pause,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetryKind {
    SubtitleError,
    RateLimited,
    ForbiddenOrClient,
    Network,
}

fn classify_retry_error(err: &str) -> Option<RetryKind> {
    let low = err.to_lowercase();
    if low.contains("unable to download video subtitles")
        || (low.contains("subtitles") && low.contains("http error"))
    {
        return Some(RetryKind::SubtitleError);
    }
    if low.contains("http error 429") || low.contains("too many requests") {
        return Some(RetryKind::RateLimited);
    }
    if low.contains("http error 403")
        || low.contains("forbidden")
        || low.contains("sign in to confirm")
        || low.contains("nsig")
        || low.contains("unable to download")
    {
        return Some(RetryKind::ForbiddenOrClient);
    }
    if low.contains("urlopen error")
        || low.contains("getaddrinfo")
        || low.contains("name or service not known")
        || low.contains("nodename nor servname")
        || low.contains("temporary failure in name resolution")
        || low.contains("timed out")
        || low.contains("connection reset")
        || low.contains("connection refused")
        || low.contains("network is unreachable")
        || low.contains("http error 5")
        || low.contains("tls")
        || low.contains("ssl")
    {
        return Some(RetryKind::Network);
    }
    None
}

async fn check_internet_reachable() -> bool {
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        tokio::net::TcpStream::connect("www.youtube.com:443"),
    )
    .await
    .map(|res| res.is_ok())
    .unwrap_or(false)
}

fn move_temp_outputs(temp_dir: &Path, save_dir: &Path, primary_file: Option<&str>) -> Option<String> {
    let mut final_primary: Option<String> = None;

    if let Some(p) = primary_file {
        let src = Path::new(p);
        if src.is_file() {
            if let Some(fname) = src.file_name() {
                let dst = save_dir.join(fname);
                if std::fs::rename(src, &dst).is_err() {
                    let _ = std::fs::copy(src, &dst);
                    let _ = std::fs::remove_file(src);
                }
                if dst.is_file() {
                    final_primary = Some(dst.to_string_lossy().to_string());
                }
            }
        }
    }

    // Move any remaining completed media or subtitle files (e.g. separate .srt/.vtt)
    if let Ok(entries) = std::fs::read_dir(temp_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            if matches!(ext.as_str(), "part" | "ytdl" | "tmp" | "temp") {
                continue;
            }
            if let Some(fname) = path.file_name() {
                let dst = save_dir.join(fname);
                if !dst.exists() {
                    if std::fs::rename(&path, &dst).is_err() {
                        let _ = std::fs::copy(&path, &dst);
                        let _ = std::fs::remove_file(&path);
                    }
                }
                if final_primary.is_none() && dst.is_file() {
                    final_primary = Some(dst.to_string_lossy().to_string());
                }
            }
        }
    }

    final_primary
}

fn cleanup_job_temp_dir(temp_dir: &Path) {
    let _ = std::fs::remove_dir_all(temp_dir);
    if let Some(parent) = temp_dir.parent() {
        if parent.file_name().and_then(|n| n.to_str()) == Some(".flux_temp") {
            if let Ok(mut entries) = std::fs::read_dir(parent) {
                if entries.next().is_none() {
                    let _ = std::fs::remove_dir(parent);
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct DownloadManager {
    db: Database,
    bandwidth: BandwidthManager,
    ytdlp_bin: String,
    active_signals: Arc<Mutex<HashMap<String, tokio::sync::oneshot::Sender<ControlSignal>>>>,
    active_pids: Arc<Mutex<HashMap<String, u32>>>,
    active_speeds: Arc<Mutex<HashMap<String, u64>>>,
    active_temp_dirs: Arc<Mutex<Vec<PathBuf>>>,
    smart_paused_jobs: Arc<Mutex<Vec<String>>>,
    scheduler_notify: Arc<Notify>,
    max_parallel: Arc<Mutex<usize>>,
    smart_network_mode: Arc<Mutex<bool>>,
    smart_throttled: Arc<Mutex<bool>>,
}

impl DownloadManager {
    pub fn new(
        db: Database,
        bandwidth: BandwidthManager,
        ytdlp_bin: String,
        initial_parallel: u8,
        initial_smart_network: bool,
    ) -> Self {
        Self {
            db,
            bandwidth,
            ytdlp_bin,
            active_signals: Arc::new(Mutex::new(HashMap::new())),
            active_pids: Arc::new(Mutex::new(HashMap::new())),
            active_speeds: Arc::new(Mutex::new(HashMap::new())),
            active_temp_dirs: Arc::new(Mutex::new(Vec::new())),
            smart_paused_jobs: Arc::new(Mutex::new(Vec::new())),
            scheduler_notify: Arc::new(Notify::new()),
            max_parallel: Arc::new(Mutex::new(initial_parallel.max(1) as usize)),
            smart_network_mode: Arc::new(Mutex::new(initial_smart_network)),
            smart_throttled: Arc::new(Mutex::new(false)),
        }
    }

    pub async fn set_max_parallel(&self, count: u8) {
        *self.max_parallel.lock().await = count.max(1) as usize;
        self.scheduler_notify.notify_one();
    }

    pub async fn set_smart_network_mode(&self, enabled: bool) {
        *self.smart_network_mode.lock().await = enabled;
        if !enabled {
            *self.smart_throttled.lock().await = false;
            let to_resume: Vec<String> = self.smart_paused_jobs.lock().await.drain(..).collect();
            for id in to_resume {
                if let Ok(Some(mut job)) = job_store::get_job(&self.db, &id) {
                    if job.status == JobStatus::Paused {
                        job.status = JobStatus::Queued;
                        let _ = job_store::update_job(&self.db, &job);
                    }
                }
            }
        }
        self.scheduler_notify.notify_one();
    }

    pub fn spawn_scheduler(&self, app: AppHandle) {
        let mgr = self.clone();
        let sched_app = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                mgr.schedule_next(&sched_app).await;
                mgr.scheduler_notify.notified().await;
            }
        });

        // Smart network monitor: checks speed every 2s
        let net_mgr = self.clone();
        let net_app = app;
        tauri::async_runtime::spawn(async move {
            let mut low_speed_streak: u8 = 0;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                if !*net_mgr.smart_network_mode.lock().await {
                    low_speed_streak = 0;
                    continue;
                }
                let speeds = net_mgr.active_speeds.lock().await.clone();
                if speeds.is_empty() {
                    low_speed_streak = 0;
                    if *net_mgr.smart_throttled.lock().await {
                        *net_mgr.smart_throttled.lock().await = false;
                        let to_resume: Vec<String> = net_mgr.smart_paused_jobs.lock().await.drain(..).collect();
                        for id in to_resume {
                            let _ = net_mgr.resume_job(&net_app, &id).await;
                        }
                    }
                    continue;
                }
                let total_speed: u64 = speeds.values().sum();
                let is_throttled = *net_mgr.smart_throttled.lock().await;
                if !is_throttled && speeds.len() > 1 {
                    if total_speed < 150 * 1024 {
                        low_speed_streak = low_speed_streak.saturating_add(1);
                        if low_speed_streak >= 3 {
                            // Pause all except the first active job
                            *net_mgr.smart_throttled.lock().await = true;
                            let mut keys: Vec<String> = speeds.keys().cloned().collect();
                            keys.sort();
                            for id in keys.into_iter().skip(1) {
                                if net_mgr.pause_job(&net_app, &id).await.is_ok() {
                                    net_mgr.smart_paused_jobs.lock().await.push(id);
                                }
                            }
                            emit(&net_app, names::NETWORK_SMART_STATUS, serde_json::json!({ "throttled": true, "speed": total_speed }));
                            low_speed_streak = 0;
                        }
                    } else {
                        low_speed_streak = 0;
                    }
                } else if is_throttled && total_speed >= 300 * 1024 {
                    *net_mgr.smart_throttled.lock().await = false;
                    let to_resume: Vec<String> = net_mgr.smart_paused_jobs.lock().await.drain(..).collect();
                    for id in to_resume {
                        let _ = net_mgr.resume_job(&net_app, &id).await;
                    }
                    emit(&net_app, names::NETWORK_SMART_STATUS, serde_json::json!({ "throttled": false, "speed": total_speed }));
                }
            }
        });
    }

    async fn schedule_next(&self, app: &AppHandle) {
        let throttled = *self.smart_throttled.lock().await;
        let max_slots = if throttled { 1 } else { *self.max_parallel.lock().await };
        let current_active = self.active_signals.lock().await.len();
        if current_active >= max_slots {
            return;
        }

        let jobs = match job_store::list_jobs(&self.db) {
            Ok(j) => j,
            Err(_) => return,
        };

        let available_slots = max_slots - current_active;
        let queued: Vec<DownloadJob> = jobs
            .into_iter()
            .filter(|j| j.status == JobStatus::Queued)
            .take(available_slots)
            .collect();

        for job in queued {
            self.start_job_worker(app.clone(), job).await;
        }
    }

    pub async fn shutdown_cleanup(&self) {
        // Signal all active jobs to cancel
        let mut sigs = self.active_signals.lock().await;
        for (_, tx) in sigs.drain() {
            let _ = tx.send(ControlSignal::Cancel);
        }
        drop(sigs);

        // Force-kill any remaining yt-dlp/ffmpeg child PIDs
        let pids: Vec<u32> = self.active_pids.lock().await.values().copied().collect();
        for pid in pids {
            #[cfg(windows)]
            {
                use crate::core::validation::apply_no_window_std;
                let mut cmd = std::process::Command::new("taskkill");
                apply_no_window_std(&mut cmd);
                let _ = cmd.args(["/F", "/T", "/PID", &pid.to_string()]).output();
            }
        }
        self.active_pids.lock().await.clear();

        // Remove all tracked temp directories
        let dirs: Vec<PathBuf> = self.active_temp_dirs.lock().await.drain(..).collect();
        for dir in dirs {
            cleanup_job_temp_dir(&dir);
        }
        if let Ok(settings) = settings_store::load_settings(&self.db) {
            let root_temp = PathBuf::from(&settings.default_save_path).join(".flux_temp");
            let _ = std::fs::remove_dir_all(&root_temp);
        }
    }

    pub async fn enqueue_job(
        &self,
        app: &AppHandle,
        req: DownloadRequest,
        immediate: bool,
    ) -> Result<DownloadJob, FluxError> {
        let url = validate_http_url(&req.url)?;
        let save_dir = validate_save_directory(&req.save_path)?;

        let settings = settings_store::load_settings(&self.db)?;
        if settings.duplicate_warning {
            if let Some(existing) = job_store::find_duplicate(
                &self.db,
                url.as_str(),
                req.media_id.as_deref(),
                &req.format_id,
            )? {
                return Err(FluxError::Duplicate(format!(
                    "Already in queue/completed: '{}' ({})",
                    existing.title,
                    existing.status.as_str()
                )));
            }
        }

        let effective_sub_mode = if req.subtitles_enabled {
            match settings.subtitle_mode.as_str() {
                "embed" => "embed".to_string(),
                _ => "separate".to_string(),
            }
        } else {
            "off".to_string()
        };

        let now = Utc::now().to_rfc3339();
        let job = DownloadJob {
            id: Uuid::new_v4().to_string(),
            url: url.to_string(),
            media_id: req.media_id,
            title: if req.title.trim().is_empty() {
                "Untitled Media".into()
            } else {
                req.title
            },
            media_mode: req.media_mode,
            format_id: req.format_id,
            quality_label: req.quality_label,
            format_ext: req.format_ext,
            estimated_size: req.estimated_size,
            subtitles_enabled: req.subtitles_enabled,
            subtitle_mode: effective_sub_mode,
            subtitle_language: req.subtitle_language,
            subtitle_type: req.subtitle_type,
            save_path: save_dir.to_string_lossy().to_string(),
            output_path: None,
            file_hash: None,
            group_id: req.group_id,
            group_title: req.group_title,
            status: JobStatus::Queued,
            progress: 0.0,
            speed_bytes_per_sec: 0,
            priority: if immediate { 10 } else { 0 },
            error_message: None,
            created_at: now.clone(),
            updated_at: now,
        };

        job_store::insert_job(&self.db, &job)?;
        emit(app, names::DOWNLOAD_QUEUED, job.clone());
        self.scheduler_notify.notify_one();
        Ok(job)
    }

    async fn start_job_worker(&self, app: AppHandle, mut job: DownloadJob) {
        let (tx, mut rx) = tokio::sync::oneshot::channel::<ControlSignal>();
        self.active_signals.lock().await.insert(job.id.clone(), tx);

        let active_count = self.bandwidth.register_active();
        let rate_arg = self.bandwidth.per_job_rate_arg(active_count).await;

        let db = self.db.clone();
        let ytdlp_bin = self.ytdlp_bin.clone();
        let active_signals = self.active_signals.clone();
        let active_pids = self.active_pids.clone();
        let active_speeds = self.active_speeds.clone();
        let active_temp_dirs = self.active_temp_dirs.clone();
        let bandwidth = self.bandwidth.clone();
        let notify = self.scheduler_notify.clone();

        tokio::spawn(async move {
            let temp_dir = PathBuf::from(&job.save_path).join(".flux_temp").join(&job.id);
            let _ = std::fs::create_dir_all(&temp_dir);
            active_temp_dirs.lock().await.push(temp_dir.clone());

            let safe_title = sanitize_filename(&job.title);
            let output_template = temp_dir
                .join(format!("{safe_title}.%(ext)s"))
                .to_string_lossy()
                .to_string();

            let job_id = job.id.clone();
            let mut attempt: u8 = 0;
            const MAX_RETRIES: u8 = 5;
            let mut force_ipv4 = false;
            let mut alt_client = false;
            let mut skip_subs_on_retry = false;

            'retry_loop: loop {
                let mut args: Vec<String> = vec![
                    "--no-playlist".into(),
                    "--newline".into(),
                    "--progress".into(),
                    "--color".into(),
                    "never".into(),
                    "--continue".into(),
                    "--no-warnings".into(),
                    "--no-check-certificates".into(),
                    "--retries".into(),
                    "5".into(),
                    "--fragment-retries".into(),
                    "10".into(),
                    "--retry-sleep".into(),
                    "fragment:exp=1:16".into(),
                    "--extractor-retries".into(),
                    "3".into(),
                    "--socket-timeout".into(),
                    "20".into(),
                    "--paths".into(),
                    format!("temp:{}", temp_dir.to_string_lossy()),
                    "--progress-template".into(),
                    "download:FLUX_PROG|%(progress._percent_str)s|%(progress.speed)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s".into(),
                    "--print".into(),
                    "before_dl:FLUX_META|%(height)s|%(abr)s".into(),
                    "--print".into(),
                    "after_move:FLUX_FILE|%(filepath)s".into(),
                    "-o".into(),
                    output_template.clone(),
                ];

                if force_ipv4 {
                    args.push("--force-ipv4".into());
                }
                if alt_client {
                    args.push("--extractor-args".into());
                    args.push("youtube:player_client=android_vr,tv".into());
                }

                let sub_only_skip = job.media_mode == "subtitles" && job.subtitle_mode != "embed";
                if !sub_only_skip {
                    args.push("-f".into());
                    let fid = if alt_client {
                        "bv*+ba/b/wv*+ba/w".to_string()
                    } else if job.media_mode == "subtitles"
                        && (job.format_id.is_empty() || job.format_id == "best")
                    {
                        "bv*+ba/b/wv*+ba/w".to_string()
                    } else {
                        job.format_id.clone()
                    };
                    args.push(fid);
                }

                let ffmpeg_bin = locate_ffmpeg();
                let has_ffmpeg = Path::new(&ffmpeg_bin).is_file() || ffmpeg_bin == "ffmpeg";
                if Path::new(&ffmpeg_bin).is_file() {
                    args.push("--ffmpeg-location".into());
                    args.push(ffmpeg_bin);
                }

                if sub_only_skip {
                    args.push("--skip-download".into());
                } else if job.media_mode == "audio" {
                    args.push("-x".into());
                    if !job.format_ext.is_empty() {
                        args.push("--audio-format".into());
                        args.push(job.format_ext.to_lowercase());
                    }
                    if has_ffmpeg && !matches!(job.format_ext.to_lowercase().as_str(), "wav" | "aiff") {
                        args.push("--embed-thumbnail".into());
                    }
                } else {
                    let merge_ext = if job.media_mode == "subtitles" {
                        "mp4".to_string()
                    } else {
                        job.format_ext.to_lowercase()
                    };
                    if !merge_ext.is_empty() {
                        args.push("--merge-output-format".into());
                        args.push(merge_ext.clone());
                    }
                    if has_ffmpeg && matches!(merge_ext.as_str(), "mp4" | "mkv" | "m4v" | "mov") {
                        args.push("--embed-thumbnail".into());
                    }
                }

                if let Some(ref rate) = rate_arg {
                    args.push("--limit-rate".into());
                    args.push(rate.clone());
                }

                if !skip_subs_on_retry {
                    args.extend(build_ytdlp_subtitle_args(
                        &job.subtitle_mode,
                        job.subtitles_enabled,
                        &job.subtitle_language,
                        &job.subtitle_type,
                    ));
                }

                args.push(job.url.clone());

                job.status = JobStatus::Downloading;
                job.error_message = None;
                let _ = job_store::update_job(&db, &job);
                emit(&app, names::DOWNLOAD_STARTED, job.clone());

                let mut cmd = Command::new(&ytdlp_bin);
                apply_no_window_tokio(&mut cmd);
                cmd.args(&args)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());

                let mut child = match cmd.spawn() {
                    Ok(c) => c,
                    Err(e) => {
                        job.status = JobStatus::Failed;
                        job.error_message = Some(format!("Failed to launch yt-dlp: {e}"));
                        let _ = job_store::update_job(&db, &job);
                        emit(&app, names::DOWNLOAD_FAILED, job.clone());
                        cleanup_job_temp_dir(&temp_dir);
                        break 'retry_loop;
                    }
                };

                if let Some(pid) = child.id() {
                    active_pids.lock().await.insert(job.id.clone(), pid);
                }

                let stdout = child.stdout.take();
                let stderr = child.stderr.take();
                let final_path = Arc::new(Mutex::new(None::<String>));
                let final_path_clone = final_path.clone();
                let actual_quality = Arc::new(Mutex::new(None::<String>));
                let actual_quality_clone = actual_quality.clone();
                let sub_skipped = Arc::new(Mutex::new(false));
                let sub_skipped_clone = sub_skipped.clone();
                let last_stderr = Arc::new(Mutex::new(String::new()));
                let last_stderr_clone = last_stderr.clone();
                let app_prog = app.clone();
                let db_prog = db.clone();
                let speeds_prog = active_speeds.clone();
                let mut job_prog = job.clone();

                let stderr_task = tokio::spawn(async move {
                    if let Some(err) = stderr {
                        let mut lines = BufReader::new(err).lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            let trimmed = line.trim();
                            if !trimmed.is_empty() {
                                if trimmed.contains("There are no subtitles")
                                    || trimmed.contains("Unable to download video subtitles")
                                {
                                    *sub_skipped_clone.lock().await = true;
                                }
                                let mut guard = last_stderr_clone.lock().await;
                                // Prefer explicit ERROR lines over trailing warnings
                                if trimmed.starts_with("ERROR:") || !guard.starts_with("ERROR:") {
                                    *guard = trimmed.to_string();
                                }
                            }
                        }
                    }
                });

                let reader_task = tokio::spawn(async move {
                    if let Some(out) = stdout {
                        let mut lines = BufReader::new(out).lines();
                        let mut last_emit = std::time::Instant::now() - std::time::Duration::from_millis(200);
                        let mut last_db = std::time::Instant::now() - std::time::Duration::from_millis(600);
                        let mut stage: u8 = if job_prog.media_mode == "audio" { 1 } else { 0 };
                        let mut dest_count: u8 = 0;
                        let mut prev_raw: f64 = 0.0;
                        let mut stage0_total: u64 = 0;
                        let mut stage1_total: u64 = 0;
                        let is_multi_stream = job_prog.media_mode != "audio"
                            && !sub_only_skip
                            && (job_prog.format_id.contains('+')
                                || job_prog.format_id.contains("best")
                                || job_prog.format_id.is_empty());
                        while let Ok(Some(line)) = lines.next_line().await {
                            if let Some(meta) = line.strip_prefix("FLUX_META|") {
                                let parts: Vec<&str> = meta.split('|').collect();
                                let h_str = parts.first().copied().unwrap_or("").trim();
                                let abr_str = parts.get(1).copied().unwrap_or("").trim();
                                let lbl = if job_prog.media_mode == "audio" {
                                    abr_str.parse::<f64>().ok().filter(|v| *v > 0.0).map(|v| format!("{} kbps", v.round() as u32))
                                } else {
                                    h_str.parse::<u32>().ok().filter(|v| *v > 0).map(|v| format!("{v}p"))
                                };
                                if let Some(q) = lbl {
                                    job_prog.quality_label = q.clone();
                                    *actual_quality_clone.lock().await = Some(q);
                                    let _ = job_store::update_job(&db_prog, &job_prog);
                                    emit(&app_prog, names::DOWNLOAD_PROGRESS, job_prog.clone());
                                }
                            } else if let Some(path) = line.strip_prefix("FLUX_FILE|") {
                                *final_path_clone.lock().await = Some(path.trim().to_string());
                            } else if line.contains("[download] Destination:") {
                                dest_count = dest_count.saturating_add(1);
                                if dest_count >= 2 && stage == 0 {
                                    stage = 1;
                                }
                            } else if line.contains("Writing video subtitles") || line.contains("[SubtitlesConvertor]") || line.contains("[EmbedSubtitle]") || line.contains("[Merger]") || line.contains("[ExtractAudio]") {
                                if stage < 2 {
                                    stage = 2;
                                    job_prog.status = JobStatus::Processing;
                                    job_prog.progress = job_prog.progress.max(98.0);
                                    job_prog.speed_bytes_per_sec = 0;
                                    emit(&app_prog, names::DOWNLOAD_PROCESSING, job_prog.clone());
                                }
                            } else if let Some(upd) = parse_progress_line(&line) {
                                if stage == 0 && prev_raw > 80.0 && upd.percent < 25.0 {
                                    stage = 1;
                                }
                                prev_raw = upd.percent;
                                let weighted = if job_prog.media_mode == "audio" || !is_multi_stream {
                                    upd.percent * 0.98
                                } else {
                                    match stage {
                                        0 => upd.percent * 0.90,
                                        1 => 90.0 + upd.percent * 0.08,
                                        _ => 98.0 + upd.percent * 0.02,
                                    }
                                };
                                job_prog.status = JobStatus::Downloading;
                                job_prog.progress = job_prog.progress.max(weighted).min(99.9);
                                job_prog.speed_bytes_per_sec = upd.speed_bytes_per_sec;
                                speeds_prog.lock().await.insert(job_prog.id.clone(), upd.speed_bytes_per_sec);
                                if let Some(tot) = upd.total_bytes.or_else(|| {
                                    upd.downloaded_bytes.and_then(|dl| {
                                        if upd.percent > 1.0 {
                                            Some((dl as f64 / (upd.percent / 100.0)) as u64)
                                        } else {
                                            None
                                        }
                                    })
                                }) {
                                    if stage == 0 {
                                        stage0_total = stage0_total.max(tot);
                                    } else if stage == 1 {
                                        stage1_total = stage1_total.max(tot);
                                    }
                                    let combined = stage0_total.saturating_add(stage1_total);
                                    if combined > 0 {
                                        job_prog.estimated_size = Some(combined);
                                    }
                                }
                                if last_db.elapsed() >= std::time::Duration::from_millis(500) {
                                    let _ = job_store::update_job(&db_prog, &job_prog);
                                    last_db = std::time::Instant::now();
                                }
                                if last_emit.elapsed() >= std::time::Duration::from_millis(120) {
                                    emit(&app_prog, names::DOWNLOAD_PROGRESS, job_prog.clone());
                                    last_emit = std::time::Instant::now();
                                }
                            }
                        }
                    }
                });

                let outcome = tokio::select! {
                    res = child.wait() => Ok(res),
                    sig = &mut rx => Err(sig),
                };

                reader_task.abort();
                stderr_task.abort();
                active_pids.lock().await.remove(&job.id);
                active_speeds.lock().await.remove(&job.id);

                match outcome {
                    Err(Ok(ControlSignal::Pause)) => {
                        let _ = child.kill().await;
                        job.status = JobStatus::Paused;
                        job.speed_bytes_per_sec = 0;
                        let _ = job_store::update_job(&db, &job);
                        emit(&app, names::DOWNLOAD_PAUSED, job);
                        break 'retry_loop;
                    }
                    Err(Ok(ControlSignal::Cancel)) | Err(Err(_)) => {
                        let _ = child.kill().await;
                        job.status = JobStatus::Cancelled;
                        job.speed_bytes_per_sec = 0;
                        let _ = job_store::update_job(&db, &job);
                        emit(&app, names::DOWNLOAD_CANCELLED, job);
                        cleanup_job_temp_dir(&temp_dir);
                        break 'retry_loop;
                    }
                    Ok(Ok(status)) if status.success() => {
                        if let Some(q) = actual_quality.lock().await.clone() {
                            job.quality_label = q;
                        }
                        let was_sub_skipped = *sub_skipped.lock().await;
                        let resolved_path = final_path.lock().await.clone();
                        let save_dir = PathBuf::from(&job.save_path);
                        let moved_path = move_temp_outputs(&temp_dir, &save_dir, resolved_path.as_deref());
                        cleanup_job_temp_dir(&temp_dir);

                        if let Some(path_str) = moved_path.filter(|p| Path::new(p).is_file()) {
                            let meta = std::fs::metadata(&path_str).ok();
                            let size = meta.map(|m| m.len()).unwrap_or(0);
                            let hash = compute_file_sha256(Path::new(&path_str)).ok();

                            if job.subtitles_enabled && (was_sub_skipped || skip_subs_on_retry) {
                                job.subtitles_enabled = false;
                                emit(&app, names::DOWNLOAD_SUBTITLE_SKIPPED, serde_json::json!({ "id": job.id, "title": job.title }));
                            }
                            job.status = JobStatus::Completed;
                            job.progress = 100.0;
                            job.speed_bytes_per_sec = 0;
                            job.estimated_size = Some(size);
                            job.output_path = Some(path_str.clone());
                            job.file_hash = hash.clone();
                            let _ = job_store::update_job(&db, &job);

                            let entry = LibraryEntry {
                                id: job.id.clone(),
                                title: job.title.clone(),
                                format: job.format_ext.to_uppercase(),
                                file_size: size,
                                file_path: path_str,
                                file_hash: hash,
                                exists: true,
                                completed_at: Utc::now().to_rfc3339(),
                            };
                            let _ = lib_store::insert_library_entry(&db, &entry);
                            crate::integrations::browser::record_completed_download(
                                &job.id,
                                &job.title,
                                &job.format_ext,
                                job.output_path.as_deref().unwrap_or(""),
                            );
                            emit(&app, names::DOWNLOAD_COMPLETED, job);
                        } else {
                            job.status = JobStatus::Failed;
                            job.speed_bytes_per_sec = 0;
                            job.error_message = Some(if sub_only_skip {
                                "No subtitles available for this video.".into()
                            } else {
                                "Download finished but output file was not found.".into()
                            });
                            let _ = job_store::update_job(&db, &job);
                            emit(&app, names::DOWNLOAD_FAILED, job);
                        }
                        break 'retry_loop;
                    }
                    Ok(Ok(status)) => {
                        let err_detail = last_stderr.lock().await.clone();
                        if let Some(kind) = classify_retry_error(&err_detail) {
                            if attempt < MAX_RETRIES {
                                attempt += 1;
                                let (reason, wait_secs): (&str, u64) = match kind {
                                    RetryKind::SubtitleError => {
                                        skip_subs_on_retry = true;
                                        ("Subtitle fetch failed — retrying video without subtitles", 2)
                                    }
                                    RetryKind::RateLimited => {
                                        force_ipv4 = true;
                                        let delay = match attempt {
                                            1 => 30,
                                            2 => 45,
                                            _ => 60,
                                        };
                                        ("YouTube rate-limit (429)", delay)
                                    }
                                    RetryKind::ForbiddenOrClient => {
                                        if attempt == 1 {
                                            force_ipv4 = true;
                                        } else {
                                            force_ipv4 = true;
                                            alt_client = true;
                                        }
                                        let delay = match attempt {
                                            1 => 5,
                                            2 => 15,
                                            3 => 30,
                                            _ => 45,
                                        };
                                        ("Stream blocked/expired — switching client", delay)
                                    }
                                    RetryKind::Network => {
                                        let online = check_internet_reachable().await;
                                        let delay = match attempt {
                                            1 => 5,
                                            2 => 15,
                                            3 => 30,
                                            _ => 45,
                                        };
                                        if online {
                                            ("Transient connection drop", delay)
                                        } else {
                                            ("Connection issue", delay)
                                        }
                                    }
                                };

                                job.speed_bytes_per_sec = 0;
                                job.error_message = Some(format!("{reason} — retrying ({attempt}/{MAX_RETRIES})"));
                                let _ = job_store::update_job(&db, &job);
                                for sec in (1..=wait_secs).rev() {
                                    emit(
                                        &app,
                                        names::DOWNLOAD_RETRY_STATUS,
                                        serde_json::json!({
                                            "id": job.id,
                                            "attempt": attempt,
                                            "max_attempts": MAX_RETRIES,
                                            "seconds_left": sec,
                                            "reason": reason,
                                        }),
                                    );
                                    tokio::select! {
                                        _ = tokio::time::sleep(std::time::Duration::from_secs(1)) => {}
                                        sig = &mut rx => {
                                            match sig {
                                                Ok(ControlSignal::Pause) => {
                                                    job.status = JobStatus::Paused;
                                                    let _ = job_store::update_job(&db, &job);
                                                    emit(&app, names::DOWNLOAD_PAUSED, job);
                                                }
                                                _ => {
                                                    job.status = JobStatus::Cancelled;
                                                    let _ = job_store::update_job(&db, &job);
                                                    emit(&app, names::DOWNLOAD_CANCELLED, job);
                                                    cleanup_job_temp_dir(&temp_dir);
                                                }
                                            }
                                            break 'retry_loop;
                                        }
                                    }
                                }
                                continue 'retry_loop;
                            }
                        }
                        // Keep .part files in temp_dir so manual Retry resumes via --continue
                        job.status = JobStatus::Failed;
                        job.speed_bytes_per_sec = 0;
                        job.error_message = Some(if err_detail.is_empty() {
                            format!("yt-dlp exited with status {status}")
                        } else if attempt >= MAX_RETRIES {
                            format!("Failed after {MAX_RETRIES} attempts: {err_detail}")
                        } else {
                            err_detail
                        });
                        let _ = job_store::update_job(&db, &job);
                        emit(&app, names::DOWNLOAD_FAILED, job);
                        break 'retry_loop;
                    }
                    Ok(Err(e)) => {
                        job.status = JobStatus::Failed;
                        job.speed_bytes_per_sec = 0;
                        job.error_message = Some(format!("Process wait error: {e}"));
                        let _ = job_store::update_job(&db, &job);
                        emit(&app, names::DOWNLOAD_FAILED, job);
                        break 'retry_loop;
                    }
                }
            }

            active_signals.lock().await.remove(&job_id);
            active_temp_dirs.lock().await.retain(|d| d != &temp_dir);
            bandwidth.unregister_active();
            notify.notify_one();
        });
    }

    pub async fn pause_job(&self, app: &AppHandle, job_id: &str) -> Result<DownloadJob, FluxError> {
        if let Some(tx) = self.active_signals.lock().await.remove(job_id) {
            let _ = tx.send(ControlSignal::Pause);
        }
        let mut job = job_store::get_job(&self.db, job_id)?
            .ok_or_else(|| FluxError::NotFound(format!("Job {job_id} not found")))?;
        job.status = JobStatus::Paused;
        job.speed_bytes_per_sec = 0;
        job_store::update_job(&self.db, &job)?;
        emit(app, names::DOWNLOAD_PAUSED, job.clone());
        Ok(job)
    }

    pub async fn resume_job(&self, app: &AppHandle, job_id: &str) -> Result<DownloadJob, FluxError> {
        let mut job = job_store::get_job(&self.db, job_id)?
            .ok_or_else(|| FluxError::NotFound(format!("Job {job_id} not found")))?;
        job.status = JobStatus::Queued;
        job.error_message = None;
        job_store::update_job(&self.db, &job)?;
        emit(app, names::DOWNLOAD_RESUMED, job.clone());
        self.scheduler_notify.notify_one();
        Ok(job)
    }

    pub async fn cancel_job(&self, app: &AppHandle, job_id: &str) -> Result<DownloadJob, FluxError> {
        if let Some(tx) = self.active_signals.lock().await.remove(job_id) {
            let _ = tx.send(ControlSignal::Cancel);
        }
        let mut job = job_store::get_job(&self.db, job_id)?
            .ok_or_else(|| FluxError::NotFound(format!("Job {job_id} not found")))?;
        job.status = JobStatus::Cancelled;
        job.speed_bytes_per_sec = 0;
        job_store::update_job(&self.db, &job)?;
        emit(app, names::DOWNLOAD_CANCELLED, job.clone());
        Ok(job)
    }

    pub async fn retry_job(&self, app: &AppHandle, job_id: &str) -> Result<DownloadJob, FluxError> {
        let mut job = job_store::get_job(&self.db, job_id)?
            .ok_or_else(|| FluxError::NotFound(format!("Job {job_id} not found")))?;
        job.status = JobStatus::Queued;
        job.error_message = None;
        job_store::update_job(&self.db, &job)?;
        emit(app, names::DOWNLOAD_QUEUED, job.clone());
        self.scheduler_notify.notify_one();
        Ok(job)
    }

    pub async fn remove_job(&self, app: &AppHandle, job_id: &str) -> Result<(), FluxError> {
        if let Some(tx) = self.active_signals.lock().await.remove(job_id) {
            let _ = tx.send(ControlSignal::Cancel);
        }
        if let Ok(Some(job)) = job_store::get_job(&self.db, job_id) {
            let temp_dir = PathBuf::from(&job.save_path).join(".flux_temp").join(job_id);
            cleanup_job_temp_dir(&temp_dir);
        }
        job_store::delete_job(&self.db, job_id)?;
        emit(app, names::DOWNLOAD_REMOVED, serde_json::json!({ "id": job_id }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_ytdlp_errors_into_specific_retry_strategies() {
        assert_eq!(
            classify_retry_error("ERROR: Unable to download video subtitles for en: HTTP Error 429"),
            Some(RetryKind::SubtitleError)
        );
        assert_eq!(
            classify_retry_error("ERROR: unable to download webpage: HTTP Error 429: Too Many Requests"),
            Some(RetryKind::RateLimited)
        );
        assert_eq!(
            classify_retry_error("ERROR: unable to download video data: HTTP Error 403: Forbidden"),
            Some(RetryKind::ForbiddenOrClient)
        );
        assert_eq!(
            classify_retry_error("ERROR: [youtube] xyz: Connection reset by peer"),
            Some(RetryKind::Network)
        );
        assert_eq!(
            classify_retry_error("ERROR: Video unavailable. This video is private"),
            None
        );
    }
}
