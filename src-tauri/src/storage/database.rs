use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use rusqlite::{params, Connection, OptionalExtension};

use crate::core::errors::FluxError;
use crate::core::models::MediaMetadata;

const SCHEMA_VERSION: i64 = 2;

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(db_path: &Path) -> Result<Self, FluxError> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            ",
        )?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self, FluxError> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn with_conn<F, T>(&self, f: F) -> Result<T, FluxError>
    where
        F: FnOnce(&Connection) -> Result<T, FluxError>,
    {
        let guard = self
            .conn
            .lock()
            .map_err(|e| FluxError::Database(format!("DB mutex poisoned: {e}")))?;
        f(&guard)
    }

    fn migrate(&self) -> Result<(), FluxError> {
        self.with_conn(|conn| {
            let current_version: i64 =
                conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
            if current_version >= SCHEMA_VERSION {
                return Ok(());
            }

            conn.execute_batch(
                "
                CREATE TABLE IF NOT EXISTS settings (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS download_jobs (
                    id TEXT PRIMARY KEY,
                    url TEXT NOT NULL,
                    media_id TEXT,
                    title TEXT NOT NULL,
                    media_mode TEXT NOT NULL,
                    format_id TEXT NOT NULL,
                    quality_label TEXT NOT NULL,
                    format_ext TEXT NOT NULL,
                    estimated_size INTEGER,
                    subtitles_enabled INTEGER NOT NULL,
                    subtitle_language TEXT NOT NULL,
                    subtitle_type TEXT NOT NULL,
                    save_path TEXT NOT NULL,
                    output_path TEXT,
                    file_hash TEXT,
                    status TEXT NOT NULL,
                    progress REAL NOT NULL DEFAULT 0.0,
                    speed_bytes_per_sec INTEGER NOT NULL DEFAULT 0,
                    priority INTEGER NOT NULL DEFAULT 0,
                    error_message TEXT,
                    created_at TEXT NOT NULL,
                    updated_at TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS library_entries (
                    id TEXT PRIMARY KEY,
                    title TEXT NOT NULL,
                    format TEXT NOT NULL,
                    file_size INTEGER NOT NULL,
                    file_path TEXT NOT NULL,
                    file_hash TEXT,
                    completed_at TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS metadata_cache (
                    url TEXT PRIMARY KEY,
                    payload TEXT NOT NULL,
                    cached_at INTEGER NOT NULL
                );
                ",
            )?;
            let _ = conn.execute("ALTER TABLE download_jobs ADD COLUMN group_id TEXT", []);
            let _ = conn.execute("ALTER TABLE download_jobs ADD COLUMN group_title TEXT", []);
            conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
            Ok(())
        })
    }

    pub fn get_cached_metadata(
        &self,
        url: &str,
        max_age_secs: i64,
    ) -> Result<Option<MediaMetadata>, FluxError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let min_ts = now.saturating_sub(max_age_secs);
        self.with_conn(|conn| {
            let row: Option<(String, i64)> = conn
                .query_row(
                    "SELECT payload, cached_at FROM metadata_cache WHERE url = ?1",
                    params![url],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((payload, cached_at)) = row else {
                return Ok(None);
            };
            if cached_at < min_ts {
                let _ = conn.execute("DELETE FROM metadata_cache WHERE url = ?1", params![url]);
                return Ok(None);
            }
            Ok(serde_json::from_str::<MediaMetadata>(&payload).ok())
        })
    }

    pub fn set_cached_metadata(&self, url: &str, meta: &MediaMetadata) -> Result<(), FluxError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let payload = serde_json::to_string(meta)
            .map_err(|e| FluxError::Internal(format!("Failed to serialize metadata cache: {e}")))?;
        let stale_before = now.saturating_sub(3600);
        self.with_conn(|conn| {
            conn.execute("DELETE FROM metadata_cache WHERE cached_at < ?1", params![stale_before])?;
            conn.execute(
                "INSERT OR REPLACE INTO metadata_cache (url, payload, cached_at) VALUES (?1, ?2, ?3)",
                params![url, payload, now],
            )?;
            Ok(())
        })
    }
}

pub fn default_db_path(app_data_dir: PathBuf) -> PathBuf {
    app_data_dir.join("flux.db")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_sets_user_version_and_metadata_cache_works() {
        let db = Database::open_in_memory().expect("open in-memory db");
        let version: i64 = db
            .with_conn(|conn| Ok(conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?))
            .expect("read user_version");
        assert_eq!(version, SCHEMA_VERSION);

        // Re-running migrate should be an idempotent no-op
        db.migrate().expect("idempotent migrate");

        let meta = MediaMetadata {
            url: "https://example.com/watch?v=1".into(),
            media_id: Some("1".into()),
            title: "Test Video".into(),
            uploader: Some("Channel".into()),
            duration_seconds: Some(120),
            thumbnail_url: None,
            video_formats: vec![],
            audio_formats: vec![],
            subtitles: vec![],
        };
        db.set_cached_metadata(&meta.url, &meta)
            .expect("cache metadata");

        let hit = db
            .get_cached_metadata(&meta.url, 600)
            .expect("query cache")
            .expect("cache hit");
        assert_eq!(hit.title, "Test Video");

        // Force expired entry and verify eviction
        db.with_conn(|conn| {
            conn.execute(
                "UPDATE metadata_cache SET cached_at = 0 WHERE url = ?1",
                params![meta.url],
            )?;
            Ok(())
        })
        .expect("backdate cache");

        let miss = db
            .get_cached_metadata(&meta.url, 600)
            .expect("query expired cache");
        assert!(miss.is_none());
    }
}
