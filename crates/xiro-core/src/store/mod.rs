//! The per-profile database (SQLite): settings, history, bookmarks, downloads,
//! site permissions, zoom levels, favicons and session data.

pub mod bookmarks;
mod history;

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

pub use bookmarks::{BookmarkNode, BOOKMARKS_BAR, OTHER_BOOKMARKS};
pub use history::{HistoryEntry, Suggestion, SuggestionKind, TopSite};

use crate::{permissions::PermissionKind, settings::Settings};

const SCHEMA_VERSION: i64 = 1;
/// Larger favicons are not cached.
const MAX_FAVICON_LEN: usize = 96 * 1024;

#[derive(Debug)]
pub struct StoreError(pub String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError(format!("database: {e}"))
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> Self {
        StoreError(format!("stored data: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState {
    #[default]
    InProgress,
    Paused,
    Completed,
    Cancelled,
    Failed,
}

impl DownloadState {
    fn key(self) -> &'static str {
        match self {
            DownloadState::InProgress => "inProgress",
            DownloadState::Paused => "paused",
            DownloadState::Completed => "completed",
            DownloadState::Cancelled => "cancelled",
            DownloadState::Failed => "failed",
        }
    }

    fn from_key(key: &str) -> Self {
        match key {
            "inProgress" => DownloadState::InProgress,
            "paused" => DownloadState::Paused,
            "completed" => DownloadState::Completed,
            "cancelled" => DownloadState::Cancelled,
            _ => DownloadState::Failed,
        }
    }

    pub fn is_finished(self) -> bool {
        matches!(self, DownloadState::Completed | DownloadState::Cancelled | DownloadState::Failed)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRecord {
    pub id: i64,
    pub url: String,
    pub path: String,
    pub mime: String,
    /// -1 when the server did not say.
    pub total: i64,
    pub received: i64,
    pub state: DownloadState,
    pub reason: Option<String>,
    pub started: i64,
    pub finished: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SitePermission {
    pub origin: String,
    pub kind: PermissionKind,
    pub allow: bool,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        Store::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Store> {
        Store::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store> {
        // Ignored for in-memory databases.
        let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        conn.execute_batch("PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(StoreError(format!("database is from a newer XIRO (schema {version})")));
        }
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS urls(
                 id INTEGER PRIMARY KEY, url TEXT NOT NULL UNIQUE, title TEXT NOT NULL DEFAULT '',
                 visit_count INTEGER NOT NULL DEFAULT 0, typed_count INTEGER NOT NULL DEFAULT 0,
                 last_visit INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE IF NOT EXISTS visits(
                 id INTEGER PRIMARY KEY, url_id INTEGER NOT NULL REFERENCES urls(id) ON DELETE CASCADE,
                 time INTEGER NOT NULL);
             CREATE INDEX IF NOT EXISTS visits_time ON visits(time);
             CREATE INDEX IF NOT EXISTS visits_url ON visits(url_id);
             CREATE TABLE IF NOT EXISTS bookmarks(
                 id INTEGER PRIMARY KEY, parent INTEGER REFERENCES bookmarks(id) ON DELETE CASCADE,
                 position INTEGER NOT NULL, folder INTEGER NOT NULL, title TEXT NOT NULL, url TEXT,
                 created INTEGER NOT NULL);
             CREATE INDEX IF NOT EXISTS bookmarks_parent ON bookmarks(parent, position);
             CREATE INDEX IF NOT EXISTS bookmarks_url ON bookmarks(url);
             INSERT OR IGNORE INTO bookmarks(id, parent, position, folder, title, url, created)
                 VALUES (1, NULL, 0, 1, 'Bookmarks bar', NULL, 0), (2, NULL, 1, 1, 'Other bookmarks', NULL, 0);
             CREATE TABLE IF NOT EXISTS downloads(
                 id INTEGER PRIMARY KEY, url TEXT NOT NULL, path TEXT NOT NULL, mime TEXT NOT NULL,
                 total INTEGER NOT NULL, received INTEGER NOT NULL, state TEXT NOT NULL, reason TEXT,
                 started INTEGER NOT NULL, finished INTEGER);
             CREATE TABLE IF NOT EXISTS permissions(
                 origin TEXT NOT NULL, kind TEXT NOT NULL, allow INTEGER NOT NULL, updated INTEGER NOT NULL,
                 PRIMARY KEY(origin, kind));
             CREATE TABLE IF NOT EXISTS zoom(host TEXT PRIMARY KEY, factor REAL NOT NULL);
             CREATE TABLE IF NOT EXISTS favicons(host TEXT PRIMARY KEY, icon TEXT NOT NULL, updated INTEGER NOT NULL);
             PRAGMA user_version = 1;
             COMMIT;",
        )?;
        let store = Store { conn };
        // Downloads cut off by a crash or shutdown cannot continue.
        store.conn.execute(
            "UPDATE downloads SET state = 'failed', reason = 'Interrupted when XIRO closed'
             WHERE state IN ('inProgress', 'paused')",
            [],
        )?;
        Ok(store)
    }

    // ------------------------------------------------------------- meta

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
            [key, value],
        )?;
        Ok(())
    }

    pub fn delete_meta(&self, key: &str) -> Result<()> {
        self.conn.execute("DELETE FROM meta WHERE key = ?1", [key])?;
        Ok(())
    }

    // ------------------------------------------------------------- settings

    /// Settings saved for this profile; unreadable data falls back to defaults.
    pub fn settings(&self) -> Result<Settings> {
        Ok(self.meta("settings")?.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        self.set_meta("settings", &serde_json::to_string(settings)?)
    }

    // ------------------------------------------------------------ downloads

    pub fn add_download(&self, d: &DownloadRecord) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO downloads(url, path, mime, total, received, state, reason, started, finished)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![d.url, d.path, d.mime, d.total, d.received, d.state.key(), d.reason, d.started, d.finished],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_download(&self, d: &DownloadRecord) -> Result<()> {
        self.conn.execute(
            "UPDATE downloads SET path = ?2, total = ?3, received = ?4, state = ?5, reason = ?6, finished = ?7
             WHERE id = ?1",
            params![d.id, d.path, d.total, d.received, d.state.key(), d.reason, d.finished],
        )?;
        Ok(())
    }

    pub fn downloads(&self, limit: usize) -> Result<Vec<DownloadRecord>> {
        let mut statement = self.conn.prepare(
            "SELECT id, url, path, mime, total, received, state, reason, started, finished
             FROM downloads ORDER BY started DESC, id DESC LIMIT ?1",
        )?;
        let rows = statement.query_map([limit as i64], |r| {
            Ok(DownloadRecord {
                id: r.get(0)?,
                url: r.get(1)?,
                path: r.get(2)?,
                mime: r.get(3)?,
                total: r.get(4)?,
                received: r.get(5)?,
                state: DownloadState::from_key(&r.get::<_, String>(6)?),
                reason: r.get(7)?,
                started: r.get(8)?,
                finished: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn remove_download(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM downloads WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Removes finished entries started at or after `since` (files are kept).
    pub fn clear_downloads(&self, since: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM downloads WHERE started >= ?1 AND state NOT IN ('inProgress', 'paused')",
            [since],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------- permissions

    pub fn permission(&self, origin: &str, kind: PermissionKind) -> Result<Option<bool>> {
        Ok(self
            .conn
            .query_row(
                "SELECT allow FROM permissions WHERE origin = ?1 AND kind = ?2",
                [origin, kind.key()],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// `None` forgets the decision.
    pub fn set_permission(&self, origin: &str, kind: PermissionKind, allow: Option<bool>, now: i64) -> Result<()> {
        match allow {
            Some(allow) => self.conn.execute(
                "INSERT INTO permissions(origin, kind, allow, updated) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(origin, kind) DO UPDATE SET allow = ?3, updated = ?4",
                params![origin, kind.key(), allow, now],
            )?,
            None => self
                .conn
                .execute("DELETE FROM permissions WHERE origin = ?1 AND kind = ?2", [origin, kind.key()])?,
        };
        Ok(())
    }

    pub fn permissions(&self) -> Result<Vec<SitePermission>> {
        let mut statement =
            self.conn.prepare("SELECT origin, kind, allow FROM permissions ORDER BY origin, kind")?;
        let rows = statement.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (origin, kind, allow) = row?;
            if let Some(kind) = PermissionKind::from_key(&kind) {
                out.push(SitePermission { origin, kind, allow });
            }
        }
        Ok(out)
    }

    pub fn clear_permissions(&self, since: i64) -> Result<()> {
        self.conn.execute("DELETE FROM permissions WHERE updated >= ?1", [since])?;
        Ok(())
    }

    // ----------------------------------------------------- zoom and favicons

    pub fn zoom(&self, host: &str) -> Result<Option<f64>> {
        Ok(self.conn.query_row("SELECT factor FROM zoom WHERE host = ?1", [host], |r| r.get(0)).optional()?)
    }

    /// 100 % is the default and is not stored.
    pub fn set_zoom(&self, host: &str, factor: f64) -> Result<()> {
        if (factor - 1.0).abs() < 0.001 {
            self.conn.execute("DELETE FROM zoom WHERE host = ?1", [host])?;
        } else {
            self.conn.execute(
                "INSERT INTO zoom(host, factor) VALUES (?1, ?2) ON CONFLICT(host) DO UPDATE SET factor = ?2",
                params![host, factor],
            )?;
        }
        Ok(())
    }

    pub fn favicon(&self, host: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT icon FROM favicons WHERE host = ?1", [host], |r| r.get(0)).optional()?)
    }

    pub fn set_favicon(&self, host: &str, icon: &str, now: i64) -> Result<()> {
        if icon.len() > MAX_FAVICON_LEN {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO favicons(host, icon, updated) VALUES (?1, ?2, ?3)
             ON CONFLICT(host) DO UPDATE SET icon = ?2, updated = ?3",
            params![host, icon, now],
        )?;
        Ok(())
    }

    pub fn clear_favicons(&self) -> Result<()> {
        self.conn.execute("DELETE FROM favicons", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn download(started: i64, state: DownloadState) -> DownloadRecord {
        DownloadRecord {
            id: 0,
            url: "https://a.example/f.zip".into(),
            path: "C:\\Downloads\\f.zip".into(),
            mime: "application/zip".into(),
            total: 10,
            received: 0,
            state,
            reason: None,
            started,
            finished: None,
        }
    }

    #[test]
    fn settings_persist_and_survive_corruption() {
        let store = Store::open_in_memory().unwrap();
        let mut s = store.settings().unwrap();
        s.https_only = false;
        store.save_settings(&s).unwrap();
        assert!(!store.settings().unwrap().https_only);
        store.set_meta("settings", "{not json").unwrap();
        assert_eq!(store.settings().unwrap(), Settings::default());
    }

    #[test]
    fn downloads_update_and_clear() {
        let store = Store::open_in_memory().unwrap();
        let mut d = download(100, DownloadState::InProgress);
        d.id = store.add_download(&d).unwrap();
        d.received = 10;
        d.state = DownloadState::Completed;
        d.finished = Some(200);
        store.update_download(&d).unwrap();
        store.add_download(&download(300, DownloadState::InProgress)).unwrap();
        let all = store.downloads(10).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1], d);
        store.clear_downloads(0).unwrap();
        assert_eq!(store.downloads(10).unwrap().len(), 1, "active downloads are kept");
        store.remove_download(all[0].id).unwrap();
        assert!(store.downloads(10).unwrap().is_empty());
    }

    #[test]
    fn interrupted_downloads_are_marked_on_open() {
        let dir = std::env::temp_dir().join(format!("xiro-store-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.db");
        let _ = std::fs::remove_file(&path);
        {
            let store = Store::open(&path).unwrap();
            store.add_download(&download(1, DownloadState::Paused)).unwrap();
        }
        let store = Store::open(&path).unwrap();
        let d = &store.downloads(1).unwrap()[0];
        assert_eq!(d.state, DownloadState::Failed);
        assert!(d.reason.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn permissions_zoom_favicons() {
        let store = Store::open_in_memory().unwrap();
        let origin = "https://a.example";
        assert_eq!(store.permission(origin, PermissionKind::Camera).unwrap(), None);
        store.set_permission(origin, PermissionKind::Camera, Some(false), 5).unwrap();
        store.set_permission(origin, PermissionKind::Camera, Some(true), 6).unwrap();
        assert_eq!(store.permission(origin, PermissionKind::Camera).unwrap(), Some(true));
        assert_eq!(store.permissions().unwrap().len(), 1);
        store.set_permission(origin, PermissionKind::Camera, None, 7).unwrap();
        assert!(store.permissions().unwrap().is_empty());

        store.set_zoom("a.example", 1.5).unwrap();
        assert_eq!(store.zoom("a.example").unwrap(), Some(1.5));
        store.set_zoom("a.example", 1.0).unwrap();
        assert_eq!(store.zoom("a.example").unwrap(), None);

        store.set_favicon("a.example", "data:image/png;base64,AA==", 1).unwrap();
        store.set_favicon("b.example", &"x".repeat(200_000), 1).unwrap();
        assert!(store.favicon("a.example").unwrap().is_some());
        assert!(store.favicon("b.example").unwrap().is_none());
        store.clear_favicons().unwrap();
        assert!(store.favicon("a.example").unwrap().is_none());
    }
}
