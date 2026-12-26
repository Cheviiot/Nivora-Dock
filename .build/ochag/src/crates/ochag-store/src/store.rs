//! The SQLite library of Ochag.
//!
//! One connection behind a mutex; all writes run inside `BEGIN IMMEDIATE`
//! transactions. FTS5 stores Russian/English stems, and every change keeps a
//! revision, so the librarian's suggestions stay reversible.

use crate::text;
use crate::{new_token, now_iso, token_hash};
use ochag_core::{
    Category, EMBED_DIM, EMBED_MODEL, MemoryInput, Severity, Violation, validate_memory,
};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const FTS_WEIGHT: f64 = 0.35;
const VEC_WEIGHT: f64 = 0.65;
const SCHEMA_VERSION: i64 = 1;
const APPLICATION_ID: i64 = 0x4F43_4847; // "OCHG"
// multilingual-e5 squeezes cosine similarity into a narrow band: unrelated
// texts still score about 0.75. These bounds stretch the useful part to 0..1.
const VEC_FLOOR: f32 = 0.78;
const VEC_CEIL: f32 = 0.90;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS memories (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    what TEXT NOT NULL,
    why TEXT,
    impact TEXT,
    details TEXT,
    tags TEXT NOT NULL DEFAULT '[]',
    category TEXT,
    project TEXT NOT NULL,
    source TEXT,
    machine TEXT,
    related_files TEXT NOT NULL DEFAULT '[]',
    extra TEXT NOT NULL DEFAULT '{}',
    status TEXT NOT NULL DEFAULT 'active',
    archive_reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    updated_count INTEGER NOT NULL DEFAULT 0,
    retrieved_count INTEGER NOT NULL DEFAULT 0,
    last_used_at TEXT,
    embedding BLOB,
    embed_model TEXT
);
CREATE INDEX IF NOT EXISTS memories_project ON memories(project, status, updated_at);
CREATE INDEX IF NOT EXISTS memories_updated ON memories(updated_at);
CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
    id UNINDEXED, title, body, tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TABLE IF NOT EXISTS revisions (
    id INTEGER PRIMARY KEY,
    memory_id TEXT NOT NULL,
    at TEXT NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    before TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS revisions_memory ON revisions(memory_id, id);
CREATE TABLE IF NOT EXISTS tokens (
    id INTEGER PRIMARY KEY,
    machine TEXT NOT NULL,
    scope TEXT NOT NULL DEFAULT 'agent',
    hash TEXT NOT NULL UNIQUE,
    note TEXT,
    created_at TEXT NOT NULL,
    last_used_at TEXT,
    revoked_at TEXT
);
CREATE TABLE IF NOT EXISTS machines (
    name TEXT PRIMARY KEY,
    root TEXT,
    os TEXT,
    client_version TEXT,
    last_seen REAL,
    snapshot_at REAL
);
CREATE TABLE IF NOT EXISTS sessions (
    key TEXT PRIMARY KEY,
    machine TEXT NOT NULL,
    tool TEXT NOT NULL,
    session_id TEXT NOT NULL,
    data TEXT NOT NULL DEFAULT '{}',
    started_at REAL NOT NULL,
    updated_at REAL NOT NULL,
    seen_at REAL NOT NULL,
    ended_at REAL
);
CREATE INDEX IF NOT EXISTS sessions_live ON sessions(ended_at, machine);
CREATE TABLE IF NOT EXISTS notes (
    id INTEGER PRIMARY KEY,
    to_key TEXT NOT NULL,
    to_label TEXT,
    from_key TEXT,
    from_label TEXT,
    text TEXT NOT NULL,
    sent_at REAL NOT NULL,
    delivered_at REAL
);
CREATE INDEX IF NOT EXISTS notes_inbox ON notes(to_key, delivered_at);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS projects (
    name TEXT PRIMARY KEY,
    status TEXT NOT NULL DEFAULT 'active',
    archived_at TEXT,
    archived_by TEXT,
    note TEXT
);
CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY,
    at REAL NOT NULL,
    kind TEXT NOT NULL,
    project TEXT,
    machine TEXT,
    actor TEXT,
    ref TEXT,
    title TEXT
);
CREATE INDEX IF NOT EXISTS events_at ON events(at);
CREATE INDEX IF NOT EXISTS events_project ON events(project, at);
CREATE TABLE IF NOT EXISTS eras (
    id INTEGER PRIMARY KEY,
    project TEXT NOT NULL,
    name TEXT NOT NULL,
    starts TEXT NOT NULL,
    note TEXT
);
CREATE INDEX IF NOT EXISTS eras_project ON eras(project, starts);
CREATE TABLE IF NOT EXISTS not_duplicates (a TEXT NOT NULL, b TEXT NOT NULL, at TEXT NOT NULL, PRIMARY KEY (a, b));
CREATE TABLE IF NOT EXISTS reviewed (id TEXT PRIMARY KEY, at TEXT NOT NULL, actor TEXT, note TEXT);
CREATE TABLE IF NOT EXISTS rule_parts (
    name TEXT PRIMARY KEY,
    body TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    updated_by TEXT
);
CREATE TABLE IF NOT EXISTS rule_revisions (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    at TEXT NOT NULL,
    actor TEXT,
    body TEXT NOT NULL,
    note TEXT
);
CREATE INDEX IF NOT EXISTS rule_revisions_name ON rule_revisions(name, id);
CREATE TABLE IF NOT EXISTS apps (
    machine TEXT NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    project TEXT NOT NULL DEFAULT '',
    available INTEGER NOT NULL,
    unavailable_reason TEXT NOT NULL DEFAULT '',
    icon_png BLOB,
    updated_at REAL NOT NULL,
    PRIMARY KEY (machine, id)
);
CREATE INDEX IF NOT EXISTS apps_project ON apps(project, machine, name);
"#;

#[derive(Debug)]
pub enum StoreError {
    InvalidMemory(Vec<Violation>),
    Invalid(String),
    NotFound(String),
    Db(rusqlite::Error),
    Json(serde_json::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::InvalidMemory(items) => {
                write!(
                    f,
                    "{}",
                    items
                        .iter()
                        .map(|v| v.to_string())
                        .collect::<Vec<_>>()
                        .join("; ")
                )
            }
            StoreError::Invalid(message) => write!(f, "{message}"),
            StoreError::NotFound(message) => write!(f, "{message}"),
            StoreError::Db(error) => write!(f, "база данных: {error}"),
            StoreError::Json(error) => write!(f, "JSON: {error}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(value: rusqlite::Error) -> Self {
        StoreError::Db(value)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(value: serde_json::Error) -> Self {
        StoreError::Json(value)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenInfo {
    pub id: i64,
    pub machine: String,
    pub scope: String,
    pub note: Option<String>,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemoryView {
    pub id: String,
    pub title: String,
    pub what: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impact: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub project: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub updated_count: i64,
    pub retrieved_count: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
    pub has_details: bool,
    pub related_files: Vec<String>,
    pub extra: Json,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub era: Option<String>,
    pub era_current: bool,
    pub embedded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_tokens: Option<usize>,
    /// Structured archive metadata derived from `extra.archive`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_target: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub project: Option<String>,
    pub category: Option<String>,
    pub limit: usize,
    /// `active` by default; `archived` or `all` for the archive view.
    pub status: String,
    pub include_archived_projects: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            project: None,
            category: None,
            limit: 5,
            status: "active".to_owned(),
            include_archived_projects: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveOutcome {
    pub id: String,
    pub action: String,
    pub warnings: Vec<Violation>,
    pub memory: MemoryView,
    pub similar: Vec<MemoryView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArchiveOutcome {
    pub id: String,
    pub action: String,
    pub warnings: Vec<Violation>,
    pub memory: MemoryView,
    pub archived: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContextView {
    pub project: String,
    pub total: i64,
    pub showing: usize,
    pub archived: bool,
    pub memories: Vec<MemoryView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StatsView {
    pub total: i64,
    pub active: i64,
    pub embedded: i64,
    pub projects: i64,
}

pub struct Store {
    conn: Mutex<Connection>,
    vector_cache: Mutex<Option<Arc<VectorIndex>>>,
}

struct VectorIndex {
    ids: Vec<String>,
    projects: Vec<String>,
    matrix: Vec<f32>,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> Result<Self, StoreError> {
        conn.busy_timeout(Duration::from_secs(15))?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let application_id: i64 = conn.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let tables: i64 = conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            [],
            |r| r.get(0),
        )?;
        let fresh = tables == 0;
        if !fresh && (version != SCHEMA_VERSION || application_id != APPLICATION_ID) {
            return Err(StoreError::Invalid(format!(
                "файл не является базой Очага (версия схемы {version}, id {application_id}); \
                 старые базы Сот не поддерживаются — нужна чистая ochag.db"
            )));
        }
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;",
        )?;
        conn.execute_batch(SCHEMA)?;
        if fresh {
            conn.pragma_update(None, "application_id", APPLICATION_ID)?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(Self {
            conn: Mutex::new(conn),
            vector_cache: Mutex::new(None),
        })
    }

    fn invalidate_vectors(&self) {
        if let Ok(mut cache) = self.vector_cache.lock() {
            *cache = None;
        }
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Connection>, StoreError> {
        self.conn
            .lock()
            .map_err(|_| StoreError::Invalid("блокировка базы повреждена".into()))
    }

    // ----- tokens -----

    pub fn create_token(
        &self,
        machine: &str,
        scope: &str,
        note: Option<&str>,
    ) -> Result<(i64, String), StoreError> {
        let token = new_token();
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO tokens(machine, scope, hash, note, created_at) VALUES(?, ?, ?, ?, ?)",
            params![machine, scope, token_hash(&token), note, now_iso()],
        )?;
        Ok((conn.last_insert_rowid(), token))
    }

    pub fn check_token(&self, token: &str) -> Result<Option<TokenInfo>, StoreError> {
        if token.is_empty() || !token.starts_with("ochag_") {
            return Ok(None);
        }
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, machine, scope, note, created_at, last_used_at, revoked_at
                 FROM tokens WHERE hash = ? AND revoked_at IS NULL",
                params![token_hash(token)],
                |r| {
                    Ok(TokenInfo {
                        id: r.get(0)?,
                        machine: r.get(1)?,
                        scope: r.get(2)?,
                        note: r.get(3)?,
                        created_at: r.get(4)?,
                        last_used_at: r.get(5)?,
                        revoked_at: r.get(6)?,
                    })
                },
            )
            .optional()?;
        if let Some(info) = &row {
            let stamp = now_iso();
            let minute = |value: &str| value.chars().take(16).collect::<String>();
            if info.last_used_at.as_deref().map(minute).as_deref() != Some(minute(&stamp).as_str())
            {
                conn.execute(
                    "UPDATE tokens SET last_used_at = ? WHERE id = ?",
                    params![stamp, info.id],
                )?;
            }
        }
        Ok(row)
    }

    pub fn tokens(&self) -> Result<Vec<TokenInfo>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, machine, scope, note, created_at, last_used_at, revoked_at
             FROM tokens ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(TokenInfo {
                id: r.get(0)?,
                machine: r.get(1)?,
                scope: r.get(2)?,
                note: r.get(3)?,
                created_at: r.get(4)?,
                last_used_at: r.get(5)?,
                revoked_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn revoke_token(&self, id: i64) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE tokens SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL",
            params![now_iso(), id],
        )?;
        Ok(changed > 0)
    }

    pub fn touch_machine(&self, machine: &str, os: Option<&str>) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO machines(name, os, last_seen) VALUES(?, ?, ?)
             ON CONFLICT(name) DO UPDATE SET os = coalesce(excluded.os, machines.os), last_seen = excluded.last_seen",
            params![machine, os, now_unix()],
        )?;
        Ok(())
    }

    pub fn log_system_event(
        &self,
        kind: &str,
        project: Option<&str>,
        machine: Option<&str>,
        actor: &str,
        reference: Option<&str>,
        title: &str,
    ) -> Result<(), StoreError> {
        let conn = self.lock()?;
        log_event(&conn, kind, project, machine, actor, reference, title)
    }

    // ----- memories: writing -----

    pub fn save(
        &self,
        input: &MemoryInput,
        supersedes: Option<&str>,
        source: Option<&str>,
        machine: Option<&str>,
    ) -> Result<SaveOutcome, StoreError> {
        let check = validate_memory(input.clone());
        if !check.accepted() {
            return Err(StoreError::InvalidMemory(check.errors));
        }
        let normalized = check.memory;
        let mut warnings = check.warnings;
        let now = now_iso();
        let source = source.unwrap_or("agent");
        let actor = source;

        let (id, action) = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let project = canonical_project(&tx, &normalized.project)?;
            let covers = normalized.covers.clone();
            if normalized.category == Some(Category::Summary) {
                let mut problems = Vec::new();
                for cover in &covers {
                    let row = tx
                        .query_row(
                            "SELECT project, status, category FROM memories WHERE id = ?",
                            params![cover],
                            |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, Option<String>>(2)?,
                                ))
                            },
                        )
                        .optional()?;
                    match row {
                        None => problems.push(Violation {
                            severity: Severity::Error,
                            code: "cover_unknown".into(),
                            field: "covers".into(),
                            message: format!("записи {cover} нет в памяти"),
                        }),
                        Some((cover_project, status, category)) => {
                            if status != "active" {
                                problems.push(Violation {
                                    severity: Severity::Error,
                                    code: "cover_not_active".into(),
                                    field: "covers".into(),
                                    message: format!("запись {cover} уже не активна"),
                                });
                            } else if cover_project.to_lowercase() != project.to_lowercase() {
                                problems.push(Violation {
                                    severity: Severity::Error,
                                    code: "cover_other_project".into(),
                                    field: "covers".into(),
                                    message: format!(
                                        "запись {cover} из проекта {cover_project}, а не {project}"
                                    ),
                                });
                            } else if category.as_deref() == Some("summary") {
                                problems.push(Violation {
                                    severity: Severity::Error,
                                    code: "cover_summary".into(),
                                    field: "covers".into(),
                                    message: format!(
                                        "итоговый пост {cover} нельзя свернуть в другой итог"
                                    ),
                                });
                            }
                        }
                    }
                }
                if !problems.is_empty() {
                    return Err(StoreError::InvalidMemory(problems));
                }
            }

            let existing = find_active_by_title(&tx, &project, &normalized.title)?;
            let (id, action) = if let Some(existing_id) = existing {
                let old = load_view_conn(&tx, &existing_id)?
                    .ok_or_else(|| StoreError::NotFound(existing_id.clone()))?;
                record_revision(&tx, &existing_id, actor, "update")?;
                let details = merge_details(&old.details, normalized.details.as_deref(), &now);
                let tags = union(&old.tags, &normalized.tags);
                let related_files = union(&old.related_files, &normalized.related_files);
                let why = normalized.why.clone().or_else(|| old.why.clone());
                let impact = normalized.impact.clone().or_else(|| old.impact.clone());
                let mut extra = old.extra.clone();
                if normalized.category == Some(Category::Summary) {
                    extra["covers"] = json!(covers);
                    extra["summary"] = json!(true);
                }
                tx.execute(
                    "UPDATE memories SET what=?, why=?, impact=?, details=?, tags=?, category=?,
                     related_files=?, extra=?, source=?, machine=?, updated_at=?,
                     updated_count=updated_count+1, embedding=NULL WHERE id=?",
                    params![
                        normalized.what,
                        why,
                        impact,
                        details,
                        serde_json::to_string(&tags)?,
                        normalized.category.map(Category::as_str),
                        serde_json::to_string(&related_files)?,
                        serde_json::to_string(&extra)?,
                        source,
                        machine,
                        now,
                        existing_id
                    ],
                )?;
                (existing_id, "updated".to_owned())
            } else {
                let id = uuid::Uuid::new_v4().to_string();
                let extra = if normalized.category == Some(Category::Summary) {
                    json!({ "covers": covers, "summary": true })
                } else {
                    json!({})
                };
                tx.execute(
                    "INSERT INTO memories(id, title, what, why, impact, details, tags, category, project,
                     source, machine, related_files, extra, created_at, updated_at)
                     VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                    params![
                        id,
                        normalized.title,
                        normalized.what,
                        normalized.why,
                        normalized.impact,
                        normalized.details,
                        serde_json::to_string(&normalized.tags)?,
                        normalized.category.map(Category::as_str),
                        project,
                        source,
                        machine,
                        serde_json::to_string(&normalized.related_files)?,
                        serde_json::to_string(&extra)?,
                        now,
                        now
                    ],
                )?;
                (id, "created".to_owned())
            };

            if let Some(old_id) = supersedes {
                if old_id != id {
                    let old_view = load_view_conn(&tx, old_id)?;
                    if let Some(old_view) = old_view {
                        let old_extra = archive_meta(
                            old_view.extra.clone(),
                            "superseded",
                            actor,
                            Some(&id),
                            &now,
                        );
                        record_revision(&tx, old_id, actor, "archive")?;
                        tx.execute(
                            "UPDATE memories SET status='archived', archive_reason=?,
                             extra=?, updated_at=? WHERE id=?",
                            params![
                                "заменена новой записью",
                                serde_json::to_string(&old_extra)?,
                                now,
                                old_id
                            ],
                        )?;
                        index_memory(&tx, old_id)?;
                        log_event(
                            &tx,
                            "memory.archived",
                            Some(&project),
                            machine,
                            actor,
                            Some(old_id),
                            "заменена новой записью",
                        )?;
                    } else {
                        warnings.push(warn(
                            "supersedes",
                            "supersedes_unknown",
                            format!("записи {old_id} нет"),
                        ));
                    }
                }
            }

            let restored = tx
                .query_row(
                    "SELECT status FROM projects WHERE name = ?",
                    params![project],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .as_deref()
                == Some("archived");
            if restored {
                tx.execute(
                    "UPDATE projects SET status='active', archived_at=NULL, archived_by=NULL, note=NULL
                     WHERE name = ?",
                    params![project],
                )?;
                log_event(
                    &tx,
                    "project.restored",
                    Some(&project),
                    machine,
                    actor,
                    Some(&project),
                    "агент снова пишет в проект",
                )?;
                warnings.push(warn(
                    "project",
                    "project_restored",
                    format!("проект {project} был в архиве и вернулся из него"),
                ));
            }

            index_memory(&tx, &id)?;
            log_event(
                &tx,
                &format!("memory.{action}"),
                Some(&project),
                machine,
                actor,
                Some(&id),
                &normalized.title,
            )?;
            tx.commit()?;
            (id, action)
        };
        self.invalidate_vectors();

        let memory = self
            .get(&id, false)?
            .ok_or_else(|| StoreError::NotFound(id.clone()))?;
        let query = format!("{} {}", memory.title, memory.what);
        let similar = self
            .search_with(
                &query,
                &SearchOptions {
                    project: Some(memory.project.clone()),
                    limit: 6,
                    ..SearchOptions::default()
                },
            )?
            .into_iter()
            .filter(|item| item.id != id)
            .take(5)
            .collect();
        Ok(SaveOutcome {
            id,
            action,
            warnings,
            memory,
            similar,
        })
    }

    /// Fold a whole project/era into one summary post and archive its sources.
    pub fn archive_summary(
        &self,
        input: &MemoryInput,
        supersedes: Option<&str>,
        source: Option<&str>,
        machine: Option<&str>,
    ) -> Result<ArchiveOutcome, StoreError> {
        if input.category != Some(Category::Summary) {
            return Err(StoreError::Invalid(
                "итоговый пост архива должен иметь category = summary".into(),
            ));
        }
        let out = self.save(input, supersedes, source, machine)?;
        let covers: Vec<String> = out
            .memory
            .extra
            .get("covers")
            .and_then(Json::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let mut archived = 0usize;
        let now = now_iso();
        {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            for cover in &covers {
                if cover == &out.id {
                    continue;
                }
                let Some(cover_view) = load_view_conn(&tx, cover)? else {
                    continue;
                };
                if cover_view.status != "active" {
                    continue;
                }
                record_revision(&tx, cover, source.unwrap_or("agent"), "archive")?;
                let cover_extra = archive_meta(
                    cover_view.extra.clone(),
                    "summary",
                    source.unwrap_or("agent"),
                    Some(&out.id),
                    &now,
                );
                tx.execute(
                    "UPDATE memories SET status='archived', archive_reason=?, extra=?, updated_at=?
                     WHERE id=?",
                    params![
                        format!("свёрнуто в итог {}", out.id),
                        serde_json::to_string(&cover_extra)?,
                        now,
                        cover
                    ],
                )?;
                index_memory(&tx, cover)?;
                log_event(
                    &tx,
                    "memory.archived",
                    Some(&out.memory.project),
                    machine,
                    source.unwrap_or("agent"),
                    Some(cover),
                    &format!("свёрнуто в итог {}", out.id),
                )?;
                archived += 1;
            }
            // One project has one current summary: retire older active summaries explicitly.
            let old_summaries: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT id FROM memories WHERE project = ? AND status = 'active'
                     AND category = 'summary' AND id != ?",
                )?;
                let rows = stmt.query_map(params![out.memory.project, out.id], |r| {
                    r.get::<_, String>(0)
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for old_id in old_summaries {
                if let Some(old_view) = load_view_conn(&tx, &old_id)? {
                    record_revision(&tx, &old_id, source.unwrap_or("agent"), "archive")?;
                    let old_extra = archive_meta(
                        old_view.extra.clone(),
                        "superseded",
                        source.unwrap_or("agent"),
                        Some(&out.id),
                        &now,
                    );
                    tx.execute(
                        "UPDATE memories SET status='archived', archive_reason=?,
                         extra=?, updated_at=? WHERE id=?",
                        params![
                            format!("заменён новым итогом {}", out.id),
                            serde_json::to_string(&old_extra)?,
                            now,
                            old_id
                        ],
                    )?;
                    index_memory(&tx, &old_id)?;
                    log_event(
                        &tx,
                        "memory.archived",
                        Some(&out.memory.project),
                        machine,
                        source.unwrap_or("agent"),
                        Some(&old_id),
                        &format!("заменён новым итогом {}", out.id),
                    )?;
                }
            }
            tx.commit()?;
        }
        self.invalidate_vectors();
        let memory = self
            .get(&out.id, false)?
            .ok_or_else(|| StoreError::NotFound(out.id.clone()))?;
        Ok(ArchiveOutcome {
            id: out.id,
            action: out.action,
            warnings: out.warnings,
            memory,
            archived,
        })
    }

    pub fn restore(&self, id: &str, actor: &str) -> Result<MemoryView, StoreError> {
        let now = now_iso();
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let Some(resolved) = resolve_id(&tx, id)? else {
            return Err(StoreError::NotFound(id.to_owned()));
        };
        let existing = load_view_conn(&tx, &resolved)?
            .ok_or_else(|| StoreError::NotFound(resolved.clone()))?;
        // If an active summary covers this record, restoring the source makes
        // that summary incomplete: retire it with an explicit `invalidated` reason.
        let summary_ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id FROM memories WHERE project = ? AND status = 'active' AND category = 'summary'",
            )?;
            let rows = stmt.query_map(params![existing.project], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for summary_id in summary_ids {
            let Some(summary) = load_view_conn(&tx, &summary_id)? else {
                continue;
            };
            let covers_source = summary
                .extra
                .get("covers")
                .and_then(Json::as_array)
                .is_some_and(|items| {
                    items
                        .iter()
                        .any(|item| item.as_str() == Some(resolved.as_str()))
                });
            let targets_source = existing.archive_target.as_deref() == Some(summary_id.as_str());
            if !covers_source && !targets_source {
                continue;
            }
            record_revision(&tx, &summary_id, actor, "archive")?;
            let extra = archive_meta(
                summary.extra.clone(),
                "invalidated",
                actor,
                Some(&resolved),
                &now,
            );
            let reason = format!("восстановлена исходная запись {resolved}; итог утратил полноту");
            tx.execute(
                "UPDATE memories SET status='archived', archive_reason=?, extra=?, updated_at=?
                 WHERE id=?",
                params![reason, serde_json::to_string(&extra)?, now, summary_id],
            )?;
            index_memory(&tx, &summary_id)?;
            log_event(
                &tx,
                "memory.archived",
                Some(&summary.project),
                summary.machine.as_deref(),
                actor,
                Some(&summary_id),
                &reason,
            )?;
        }
        record_revision(&tx, &resolved, actor, "restore")?;
        let extra = clear_archive_meta(existing.extra.clone());
        tx.execute(
            "UPDATE memories SET status='active', archive_reason=NULL,
             extra=?, updated_at=?, updated_count=updated_count+1 WHERE id=?",
            params![serde_json::to_string(&extra)?, now, resolved],
        )?;
        index_memory(&tx, &resolved)?;
        log_event(
            &tx,
            "memory.restored",
            Some(&existing.project),
            existing.machine.as_deref(),
            actor,
            Some(&resolved),
            "восстановлена из архива",
        )?;
        tx.commit()?;
        std::mem::drop(conn);
        self.invalidate_vectors();
        self.get(&resolved, false)?
            .ok_or_else(|| StoreError::NotFound(resolved))
    }

    /// Structured view of the archive: active summaries with their covers, counts by kind,
    /// recent archived records and standalone archives without a summary post.
    pub fn archive_overview(
        &self,
        project: Option<&str>,
        limit: usize,
    ) -> Result<Json, StoreError> {
        let limit = limit.clamp(1, 200);
        let conn = self.lock()?;
        let project = project.filter(|value| !value.trim().is_empty());
        let summary_ids: Vec<String> = {
            let sql = if project.is_some() {
                "SELECT id FROM memories WHERE status='active' AND category='summary' AND project = ? ORDER BY updated_at DESC LIMIT 50"
            } else {
                "SELECT id FROM memories WHERE status='active' AND category='summary' ORDER BY updated_at DESC LIMIT 50"
            };
            let mut stmt = conn.prepare(sql)?;
            if let Some(project) = project {
                let rows = stmt.query_map(params![project], |r| r.get::<_, String>(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            } else {
                let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            }
        };
        let mut summaries = Vec::new();
        for id in summary_ids {
            let Some(summary) = load_view_conn(&conn, &id)? else {
                continue;
            };
            let cover_ids: Vec<String> = summary
                .extra
                .get("covers")
                .and_then(Json::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let mut covers = Vec::new();
            let mut missing_covers = Vec::new();
            for cover_id in cover_ids {
                match load_view_conn(&conn, &cover_id)? {
                    Some(cover) => covers.push(cover),
                    None => missing_covers.push(cover_id),
                }
            }
            let covers_count = covers.len() + missing_covers.len();
            summaries.push(json!({
                "summary": summary,
                "covers": covers,
                "covers_count": covers_count,
                "missing_covers": missing_covers,
            }));
        }
        let archived_total: i64 = if let Some(project) = project {
            conn.query_row(
                "SELECT count(*) FROM memories WHERE status='archived' AND project = ?",
                params![project],
                |r| r.get(0),
            )?
        } else {
            conn.query_row(
                "SELECT count(*) FROM memories WHERE status='archived'",
                [],
                |r| r.get(0),
            )?
        };
        let mut by_kind = serde_json::Map::new();
        {
            let sql =
                "SELECT coalesce(json_extract(extra, '$.archive.kind'), 'manual') AS kind, count(*)
                 FROM memories WHERE status='archived' AND (?1 IS NULL OR project = ?1)
                 GROUP BY kind";
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map(params![project], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (kind, count) = row?;
                by_kind.insert(kind, json!(count));
            }
        }
        let archived_ids: Vec<String> = {
            let sql = if project.is_some() {
                "SELECT id FROM memories WHERE status='archived' AND project = ? ORDER BY updated_at DESC LIMIT ?"
            } else {
                "SELECT id FROM memories WHERE status='archived' ORDER BY updated_at DESC LIMIT ?"
            };
            let mut stmt = conn.prepare(sql)?;
            if let Some(project) = project {
                let rows =
                    stmt.query_map(params![project, limit as i64], |r| r.get::<_, String>(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            } else {
                let rows = stmt.query_map(params![limit as i64], |r| r.get::<_, String>(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            }
        };
        let mut archived = Vec::new();
        for id in archived_ids {
            if let Some(view) = load_view_conn(&conn, &id)? {
                archived.push(view);
            }
        }
        let standalone_ids: Vec<String> = {
            let sql = "SELECT id FROM memories WHERE status='archived'
                       AND json_extract(extra, '$.archive.target') IS NULL
                       AND (?1 IS NULL OR project = ?1)
                       ORDER BY updated_at DESC LIMIT 50";
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map(params![project], |r| r.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut standalone = Vec::new();
        for id in standalone_ids {
            if let Some(view) = load_view_conn(&conn, &id)? {
                standalone.push(view);
            }
        }
        Ok(json!({
            "project": project,
            "summaries": summaries,
            "archived": archived,
            "archived_total": archived_total,
            "by_kind": by_kind,
            "standalone": standalone,
        }))
    }

    // ----- embeddings -----

    /// Texts whose vector is missing or produced by an older model, newest first.
    pub fn pending_embeddings(&self, limit: usize) -> Result<Vec<(String, String)>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, title, what, why, impact, tags FROM memories
             WHERE status = 'active' AND (embedding IS NULL OR embed_model IS NOT ?)
             ORDER BY updated_at DESC LIMIT ?",
        )?;
        let rows = stmt
            .query_map(params![EMBED_MODEL, limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (id, title, what, why, impact, tags_raw) in rows {
            let tags = parse_string_list(&tags_raw);
            let mut parts = vec![title, what];
            parts.extend(why);
            parts.extend(impact);
            if !tags.is_empty() {
                parts.push(tags.join(", "));
            }
            let text = parts
                .into_iter()
                .filter(|part| !part.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            out.push((id, text));
        }
        Ok(out)
    }

    /// Store vectors produced by `multilingual-e5-small-int8-256`.
    pub fn set_embeddings(&self, items: &[(String, Vec<f32>)]) -> Result<usize, StoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut done = 0usize;
        for (id, vector) in items {
            if vector.len() != EMBED_DIM {
                continue;
            }
            let mut blob = Vec::with_capacity(EMBED_DIM * 4);
            for value in vector {
                blob.extend_from_slice(&value.to_le_bytes());
            }
            done += tx.execute(
                "UPDATE memories SET embedding = ?, embed_model = ? WHERE id = ?",
                params![blob, EMBED_MODEL, id],
            )?;
        }
        tx.commit()?;
        drop(conn);
        self.invalidate_vectors();
        Ok(done)
    }

    fn vector_index(&self) -> Result<Arc<VectorIndex>, StoreError> {
        if let Ok(cache) = self.vector_cache.lock() {
            if let Some(index) = cache.as_ref() {
                return Ok(Arc::clone(index));
            }
        }
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, project, embedding FROM memories
             WHERE status = 'active' AND embedding IS NOT NULL AND embed_model = ?",
        )?;
        let rows = stmt
            .query_map(params![EMBED_MODEL], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        drop(conn);
        let mut ids = Vec::with_capacity(rows.len());
        let mut projects = Vec::with_capacity(rows.len());
        let mut matrix = Vec::with_capacity(rows.len() * EMBED_DIM);
        for (id, project, blob) in rows {
            if blob.len() != EMBED_DIM * 4 {
                continue;
            }
            let start = matrix.len();
            matrix.reserve(EMBED_DIM);
            for chunk in blob.chunks_exact(4) {
                matrix.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            }
            debug_assert_eq!(matrix.len() - start, EMBED_DIM);
            ids.push(id);
            projects.push(project);
        }
        let index = Arc::new(VectorIndex {
            ids,
            projects,
            matrix,
        });
        if let Ok(mut cache) = self.vector_cache.lock() {
            *cache = Some(Arc::clone(&index));
        }
        Ok(index)
    }

    /// Edit a memory from the web/API while keeping the strict standard and a revision.
    pub fn update_memory(
        &self,
        id: &str,
        input: &MemoryInput,
        actor: &str,
    ) -> Result<MemoryView, StoreError> {
        let check = validate_memory(input.clone());
        if !check.accepted() {
            return Err(StoreError::InvalidMemory(check.errors));
        }
        let normalized = check.memory;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let Some(resolved) = resolve_id(&tx, id)? else {
            return Err(StoreError::NotFound(format!("запись {id} не найдена")));
        };
        let existing = load_view_conn(&tx, &resolved)?
            .ok_or_else(|| StoreError::NotFound(resolved.clone()))?;
        let project = canonical_project(&tx, &normalized.project)?;
        let mut extra = existing.extra.clone();
        if normalized.category == Some(Category::Summary) {
            extra["covers"] = json!(normalized.covers);
            extra["summary"] = json!(true);
        }
        record_revision(&tx, &resolved, actor, "edit")?;
        tx.execute(
            "UPDATE memories SET title=?, what=?, why=?, impact=?, details=?, tags=?, category=?,
             project=?, related_files=?, extra=?, updated_at=?, updated_count=updated_count+1,
             embedding=NULL WHERE id=?",
            params![
                normalized.title,
                normalized.what,
                normalized.why,
                normalized.impact,
                normalized.details,
                serde_json::to_string(&normalized.tags)?,
                normalized.category.map(Category::as_str),
                project,
                serde_json::to_string(&normalized.related_files)?,
                serde_json::to_string(&extra)?,
                now_iso(),
                resolved
            ],
        )?;
        index_memory(&tx, &resolved)?;
        log_event(
            &tx,
            "memory.edited",
            Some(&project),
            existing.machine.as_deref(),
            actor,
            Some(&resolved),
            &normalized.title,
        )?;
        tx.commit()?;
        std::mem::drop(conn);
        self.invalidate_vectors();
        self.get(&resolved, false)?
            .ok_or_else(|| StoreError::NotFound(resolved))
    }

    pub fn archive_memory(
        &self,
        id: &str,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<MemoryView, StoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let Some(resolved) = resolve_id(&tx, id)? else {
            return Err(StoreError::NotFound(format!("запись {id} не найдена")));
        };
        let existing = load_view_conn(&tx, &resolved)?
            .ok_or_else(|| StoreError::NotFound(resolved.clone()))?;
        let reason = reason
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("переведена в архив");
        let now = now_iso();
        let extra = archive_meta(existing.extra.clone(), "manual", actor, None, &now);
        record_revision(&tx, &resolved, actor, "archive")?;
        tx.execute(
            "UPDATE memories SET status='archived', archive_reason=?, extra=?, updated_at=?,
             updated_count=updated_count+1 WHERE id=?",
            params![reason, serde_json::to_string(&extra)?, now, resolved],
        )?;
        index_memory(&tx, &resolved)?;
        log_event(
            &tx,
            "memory.archived",
            Some(&existing.project),
            existing.machine.as_deref(),
            actor,
            Some(&resolved),
            reason,
        )?;
        tx.commit()?;
        std::mem::drop(conn);
        self.invalidate_vectors();
        self.get(&resolved, false)?
            .ok_or_else(|| StoreError::NotFound(resolved))
    }

    pub fn revert_memory(
        &self,
        id: &str,
        revision_id: i64,
        actor: &str,
    ) -> Result<MemoryView, StoreError> {
        let before_json: String = {
            let conn = self.lock()?;
            let Some(resolved) = resolve_id(&conn, id)? else {
                return Err(StoreError::NotFound(format!("запись {id} не найдена")));
            };
            conn.query_row(
                "SELECT before FROM revisions WHERE id = ? AND memory_id = ?",
                params![revision_id, resolved],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound(format!("ревизия {revision_id} не найдена")))?
        };
        let before: Json = serde_json::from_str(&before_json)?;
        let text = |key: &str| {
            before
                .get(key)
                .and_then(Json::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let list = |key: &str| -> String {
            before
                .get(key)
                .filter(|value| value.is_array())
                .map(|value| value.to_string())
                .unwrap_or_else(|| "[]".into())
        };
        let extra = before
            .get("extra")
            .filter(|value| value.is_object())
            .map(|value| value.to_string())
            .unwrap_or_else(|| "{}".into());
        let title =
            text("title").ok_or_else(|| StoreError::Invalid("в ревизии нет заголовка".into()))?;
        let what = text("what").ok_or_else(|| StoreError::Invalid("в ревизии нет сути".into()))?;
        let project = text("project").unwrap_or_default();
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let Some(resolved) = resolve_id(&tx, id)? else {
            return Err(StoreError::NotFound(format!("запись {id} не найдена")));
        };
        record_revision(&tx, &resolved, actor, "edit")?;
        tx.execute(
            "UPDATE memories SET title=?, what=?, why=?, impact=?, details=?, tags=?, category=?,
             project=?, related_files=?, extra=?, status=?, archive_reason=?,
             updated_at=?, updated_count=updated_count+1, embedding=NULL WHERE id=?",
            params![
                title,
                what,
                text("why"),
                text("impact"),
                text("details"),
                list("tags"),
                text("category"),
                project,
                list("related_files"),
                extra,
                text("status").unwrap_or_else(|| "active".into()),
                text("archive_reason"),
                now_iso(),
                resolved
            ],
        )?;
        index_memory(&tx, &resolved)?;
        log_event(
            &tx,
            "memory.reverted",
            (!project.is_empty()).then_some(project.as_str()),
            None,
            actor,
            Some(&resolved),
            &format!("возврат ревизии {revision_id}"),
        )?;
        tx.commit()?;
        std::mem::drop(conn);
        self.invalidate_vectors();
        self.get(&resolved, false)?
            .ok_or_else(|| StoreError::NotFound(resolved))
    }

    pub fn machines(&self) -> Result<Vec<Json>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT name, root, os, client_version, last_seen, snapshot_at FROM machines ORDER BY name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "name": r.get::<_, String>(0)?,
                "root": r.get::<_, Option<String>>(1)?,
                "os": r.get::<_, Option<String>>(2)?,
                "client_version": r.get::<_, Option<String>>(3)?,
                "last_seen": r.get::<_, Option<f64>>(4)?,
                "snapshot_at": r.get::<_, Option<f64>>(5)?,
            }))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    // ----- memories: reading -----

    pub fn get(&self, id_or_prefix: &str, touch: bool) -> Result<Option<MemoryView>, StoreError> {
        let conn = self.lock()?;
        let id = resolve_id(&conn, id_or_prefix)?;
        let Some(id) = id else {
            return Ok(None);
        };
        if touch {
            conn.execute(
                "UPDATE memories SET retrieved_count = retrieved_count + 1, last_used_at = ? WHERE id = ?",
                params![now_iso(), id],
            )?;
        }
        load_view_conn(&conn, &id)
    }

    pub fn revisions(&self, id: &str) -> Result<Vec<Json>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, at, actor, action, before FROM revisions WHERE memory_id = ? ORDER BY id DESC",
        )?;
        let rows = stmt.query_map(params![id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, at, actor, action, before) = row?;
            out.push(json!({
                "id": id, "at": at, "actor": actor, "action": action,
                "before": serde_json::from_str::<Json>(&before).unwrap_or(Json::Null),
            }));
        }
        Ok(out)
    }

    pub fn search(
        &self,
        query: &str,
        options: &SearchOptions,
    ) -> Result<Vec<MemoryView>, StoreError> {
        self.search_with_embedding(query, None, options)
    }

    pub fn search_with_embedding(
        &self,
        query: &str,
        embedding: Option<&[f32]>,
        options: &SearchOptions,
    ) -> Result<Vec<MemoryView>, StoreError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let match_query = text::fts_query(query);
        let mut scores: HashMap<String, (f64, f64)> = HashMap::new();
        {
            let conn = self.lock()?;
            let archived = archived_projects(&conn)?;
            if !match_query.is_empty() {
                let mut sql = String::from(
                    "SELECT m.id, bm25(memory_fts, 0.0, 3.0, 1.0) AS rank
                     FROM memory_fts JOIN memories m ON m.id = memory_fts.id
                     WHERE memory_fts MATCH ?",
                );
                let mut params: Vec<Value> = vec![Value::Text(match_query)];
                if let Some(project) = &options.project {
                    sql.push_str(" AND m.project = ?");
                    params.push(Value::Text(project.clone()));
                } else if !options.include_archived_projects && !archived.is_empty() {
                    sql.push_str(" AND m.project NOT IN (");
                    sql.push_str(&vec!["?"; archived.len()].join(","));
                    sql.push(')');
                    params.extend(archived.iter().cloned().map(Value::Text));
                }
                if options.status != "all" {
                    sql.push_str(" AND m.status = ?");
                    params.push(Value::Text(options.status.clone()));
                }
                if let Some(category) = &options.category {
                    sql.push_str(" AND m.category = ?");
                    params.push(Value::Text(category.clone()));
                }
                sql.push_str(" ORDER BY rank LIMIT 60");
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt
                    .query_map(params_from_iter(params.iter()), |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                let best = rows
                    .first()
                    .map(|(_, rank)| (-rank).max(0.0))
                    .unwrap_or(0.0);
                for (id, rank) in rows {
                    let fts = if best > 0.0 {
                        ((-rank) / best).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    scores.insert(id, (fts, 0.0));
                }
            }
        }

        if let Some(embedding) = embedding {
            if embedding.len() == EMBED_DIM && options.status == "active" {
                let archived: HashSet<String> = {
                    let conn = self.lock()?;
                    archived_projects(&conn)?.into_iter().collect()
                };
                let index = self.vector_index()?;
                for (row, (id, project)) in index.ids.iter().zip(index.projects.iter()).enumerate()
                {
                    if let Some(wanted) = &options.project {
                        if project != wanted {
                            continue;
                        }
                    } else if !options.include_archived_projects && archived.contains(project) {
                        continue;
                    }
                    let row_start = row * EMBED_DIM;
                    let mut sim = 0.0f32;
                    for (a, b) in index.matrix[row_start..row_start + EMBED_DIM]
                        .iter()
                        .zip(embedding.iter())
                    {
                        sim += a * b;
                    }
                    if sim < VEC_FLOOR {
                        continue;
                    }
                    let vec = ((sim - VEC_FLOOR) / (VEC_CEIL - VEC_FLOOR)).clamp(0.0, 1.0) as f64;
                    scores.entry(id.clone()).or_insert((0.0, 0.0)).1 = vec;
                }
            }
        }

        if scores.is_empty() {
            return Ok(Vec::new());
        }
        let mut ranked: Vec<(f64, String)> = scores
            .into_iter()
            .map(|(id, (fts, vec))| (FTS_WEIGHT * fts + VEC_WEIGHT * vec, id))
            .collect();
        ranked.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });

        let conn = self.lock()?;
        let mut out = Vec::new();
        for (score, id) in ranked {
            let mut item = match load_view_conn(&conn, &id)? {
                Some(item) => item,
                None => continue,
            };
            if let Some(project) = &options.project {
                if &item.project != project {
                    continue;
                }
            }
            if options.status != "all" && item.status != options.status {
                continue;
            }
            if let Some(category) = &options.category {
                if item.category.as_deref() != Some(category.as_str()) {
                    continue;
                }
            }
            item.score = Some((score * 1000.0).round() / 1000.0);
            out.push(item);
            if out.len() >= options.limit.max(1) {
                break;
            }
        }
        Ok(out)
    }

    fn search_with(
        &self,
        query: &str,
        options: &SearchOptions,
    ) -> Result<Vec<MemoryView>, StoreError> {
        self.search_with_embedding(query, None, options)
    }

    pub fn browse(
        &self,
        project: Option<&str>,
        category: Option<&str>,
        status: &str,
        limit: usize,
        offset: usize,
    ) -> Result<(i64, Vec<MemoryView>), StoreError> {
        let conn = self.lock()?;
        let mut where_parts = Vec::new();
        let mut params: Vec<Value> = Vec::new();
        if let Some(project) = project {
            where_parts.push("project = ?");
            params.push(Value::Text(project.to_owned()));
        }
        if let Some(category) = category {
            where_parts.push("category = ?");
            params.push(Value::Text(category.to_owned()));
        }
        if status == "active" || status == "archived" {
            where_parts.push("status = ?");
            params.push(Value::Text(status.to_owned()));
        }
        let clause = if where_parts.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", where_parts.join(" AND "))
        };
        let total: i64 = conn.query_row(
            &format!("SELECT count(*) FROM memories {clause}"),
            params_from_iter(params.iter()),
            |r| r.get(0),
        )?;
        let mut sql =
            format!("SELECT id FROM memories {clause} ORDER BY updated_at DESC LIMIT ? OFFSET ?");
        let mut list_params = params.clone();
        list_params.push(Value::Integer(limit as i64));
        list_params.push(Value::Integer(offset as i64));
        let mut stmt = conn.prepare(&sql)?;
        let ids = stmt
            .query_map(params_from_iter(list_params.iter()), |r| {
                r.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::new();
        for id in ids {
            if let Some(item) = load_view_conn(&conn, &id)? {
                out.push(item);
            }
        }
        let _ = &mut sql;
        Ok((total, out))
    }

    pub fn recent(
        &self,
        project: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryView>, StoreError> {
        let conn = self.lock()?;
        let ids: Vec<String> = if let Some(project) = project {
            let mut stmt = conn.prepare(
                "SELECT id FROM memories WHERE project = ? AND status = 'active'
                 ORDER BY updated_at DESC LIMIT ?",
            )?;
            let rows = stmt.query_map(params![project, limit as i64], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        } else {
            let mut stmt = conn.prepare(
                "SELECT id FROM memories WHERE status = 'active' ORDER BY updated_at DESC LIMIT ?",
            )?;
            let rows = stmt.query_map(params![limit as i64], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut out = Vec::new();
        for id in ids {
            if let Some(item) = load_view_conn(&conn, &id)? {
                out.push(item);
            }
        }
        Ok(out)
    }

    pub fn context(
        &self,
        project: &str,
        query: Option<&str>,
        limit: usize,
        token_budget: usize,
    ) -> Result<ContextView, StoreError> {
        self.context_with_embedding(project, query, limit, token_budget, None)
    }

    pub fn context_with_embedding(
        &self,
        project: &str,
        query: Option<&str>,
        limit: usize,
        token_budget: usize,
        embedding: Option<&[f32]>,
    ) -> Result<ContextView, StoreError> {
        let project = {
            let conn = self.lock()?;
            canonical_project(&conn, project)?
        };
        let (total, archived, rules, recent) = {
            let conn = self.lock()?;
            let total: i64 = conn.query_row(
                "SELECT count(*) FROM memories WHERE project = ? AND status = 'active'",
                params![project],
                |r| r.get(0),
            )?;
            let archived = conn
                .query_row(
                    "SELECT status FROM projects WHERE name = ?",
                    params![project],
                    |r| r.get::<_, String>(0),
                )
                .optional()?
                .as_deref()
                == Some("archived");
            let mut rules_stmt = conn.prepare(
                "SELECT id FROM memories WHERE project = ? AND status = 'active'
                 AND category = 'constraint' ORDER BY updated_at DESC LIMIT 5",
            )?;
            let rules = rules_stmt
                .query_map(params![project], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut recent_stmt = conn.prepare(
                "SELECT id FROM memories WHERE project = ? AND status = 'active'
                 ORDER BY updated_at DESC LIMIT ?",
            )?;
            let recent = recent_stmt
                .query_map(params![project, limit as i64], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut rule_views = Vec::new();
            for id in rules {
                if let Some(view) = load_view_conn(&conn, &id)? {
                    rule_views.push(view);
                }
            }
            let mut recent_views = Vec::new();
            for id in recent {
                if let Some(view) = load_view_conn(&conn, &id)? {
                    recent_views.push(view);
                }
            }
            (total, archived, rule_views, recent_views)
        };

        let mut picked: Vec<MemoryView> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut used = 0usize;
        let mut add = |mut item: MemoryView, reason: &str, picked: &mut Vec<MemoryView>| {
            if seen.contains(&item.id) || picked.len() >= limit {
                return;
            }
            let cost = text::estimate_tokens(&format!(
                "{} {} {} {}",
                item.title,
                item.what,
                item.why.as_deref().unwrap_or(""),
                item.impact.as_deref().unwrap_or("")
            ));
            if !picked.is_empty() && used + cost > token_budget {
                return;
            }
            seen.insert(item.id.clone());
            used += cost;
            item.reason = Some(reason.to_owned());
            item.estimated_tokens = Some(cost);
            picked.push(item);
        };

        if let Some(query) = query {
            if !query.trim().is_empty() {
                for item in self.search_with_embedding(
                    query,
                    embedding,
                    &SearchOptions {
                        project: Some(project.clone()),
                        limit,
                        ..SearchOptions::default()
                    },
                )? {
                    add(item, "по задаче", &mut picked);
                }
            }
        }
        for item in rules {
            add(item, "правило проекта", &mut picked);
        }
        for item in recent {
            add(item, "недавнее", &mut picked);
        }
        if !picked.is_empty() {
            let conn = self.lock()?;
            let stamp = now_iso();
            for item in &picked {
                conn.execute(
                    "UPDATE memories SET retrieved_count = retrieved_count + 1, last_used_at = ? WHERE id = ?",
                    params![stamp, item.id],
                )?;
            }
        }
        Ok(ContextView {
            project,
            total,
            showing: picked.len(),
            archived,
            memories: picked,
        })
    }

    pub fn stats(&self) -> Result<StatsView, StoreError> {
        let conn = self.lock()?;
        let (total, active, embedded, projects) = conn.query_row(
            "SELECT count(*), sum(status='active'), sum(embedding IS NOT NULL),
                    count(DISTINCT project) FROM memories",
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                    r.get::<_, i64>(3)?,
                ))
            },
        )?;
        Ok(StatsView {
            total,
            active,
            embedded,
            projects,
        })
    }

    pub fn projects(&self) -> Result<Vec<Json>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT m.project, count(*) AS total, sum(m.status = 'active') AS active,
                    max(m.updated_at) AS updated_at, coalesce(p.status, 'active') AS project_status,
                    p.archived_at, p.note
             FROM memories m LEFT JOIN projects p ON p.name = m.project
             GROUP BY m.project ORDER BY max(m.updated_at) DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(json!({
                "project": r.get::<_, String>(0)?,
                "total": r.get::<_, i64>(1)?,
                "active": r.get::<_, i64>(2)?,
                "updated_at": r.get::<_, String>(3)?,
                "project_status": r.get::<_, String>(4)?,
                "archived_at": r.get::<_, Option<String>>(5)?,
                "note": r.get::<_, Option<String>>(6)?,
            }))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// One screen about a project: state, counts, rules, decisions, recent changes.
    pub fn project_summary(&self, project: &str) -> Result<Json, StoreError> {
        let conn = self.lock()?;
        let project = canonical_project(&conn, project)?;
        let info = conn
            .query_row(
                "SELECT status, archived_at, archived_by, note FROM projects WHERE name = ?",
                params![project],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?;
        let (total, created_at, updated_at): (i64, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT count(*), min(created_at), max(updated_at) FROM memories WHERE project = ?",
                params![project],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
        let mut counts = serde_json::Map::new();
        {
            let mut stmt = conn.prepare(
                "SELECT coalesce(category, 'context'), count(*) FROM memories
                 WHERE project = ? AND status = 'active' GROUP BY 1",
            )?;
            let rows = stmt.query_map(params![project], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (category, count) = row?;
                counts.insert(category, json!(count));
            }
        }
        let pick = |tail: &str, limit: i64| -> Result<Vec<MemoryView>, StoreError> {
            let sql = format!(
                "SELECT id FROM memories WHERE project = ? AND status = 'active' AND {tail} LIMIT ?"
            );
            let mut stmt = conn.prepare(&sql)?;
            let ids = stmt
                .query_map(params![project, limit], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut out = Vec::new();
            for id in ids {
                if let Some(view) = load_view_conn(&conn, &id)? {
                    out.push(view);
                }
            }
            Ok(out)
        };
        let rules = pick("category = 'constraint' ORDER BY updated_at DESC", 12)?;
        let decisions = pick("category = 'decision' ORDER BY updated_at DESC", 8)?;
        let state = pick(
            "category IN ('project_state', 'active_work') ORDER BY updated_at DESC",
            6,
        )?;
        let fixes = pick(
            "category IN ('known_fix', 'bug', 'playbook') ORDER BY updated_at DESC",
            6,
        )?;
        let popular = pick("retrieved_count > 0 ORDER BY retrieved_count DESC", 6)?;
        Ok(json!({
            "project": project,
            "status": info.as_ref().map(|i| i.0.as_str()).unwrap_or("active"),
            "archived_at": info.as_ref().and_then(|i| i.1.clone()),
            "archived_by": info.as_ref().and_then(|i| i.2.clone()),
            "note": info.as_ref().and_then(|i| i.3.clone()),
            "total": total,
            "created_at": created_at,
            "updated_at": updated_at,
            "counts": counts,
            "rules": rules,
            "decisions": decisions,
            "state": state,
            "fixes": fixes,
            "popular": popular,
        }))
    }

    pub fn archive_project(
        &self,
        project: &str,
        archived: bool,
        actor: &str,
        note: Option<&str>,
    ) -> Result<(), StoreError> {
        let conn = self.lock()?;
        if archived {
            conn.execute(
                "INSERT INTO projects(name, status, archived_at, archived_by, note)
                 VALUES(?, 'archived', ?, ?, ?)
                 ON CONFLICT(name) DO UPDATE SET status='archived', archived_at=excluded.archived_at,
                 archived_by=excluded.archived_by, note=excluded.note",
                params![project, now_iso(), actor, note],
            )?;
            log_event(
                &conn,
                "project.archived",
                Some(project),
                None,
                actor,
                Some(project),
                note.unwrap_or(""),
            )?;
        } else {
            conn.execute(
                "UPDATE projects SET status='active', archived_at=NULL, archived_by=NULL, note=NULL
                 WHERE name = ?",
                params![project],
            )?;
            log_event(
                &conn,
                "project.restored",
                Some(project),
                None,
                actor,
                Some(project),
                note.unwrap_or(""),
            )?;
        }
        Ok(())
    }

    /// Online SQLite backup into another file (safe while the server is writing).
    pub fn backup(&self, target: impl AsRef<Path>) -> Result<(), StoreError> {
        let conn = self.lock()?;
        let mut destination = Connection::open(target)?;
        let backup = rusqlite::backup::Backup::new(&conn, &mut destination)?;
        backup.run_to_completion(64, Duration::from_millis(20), None)?;
        Ok(())
    }

    /// Events of the feed, newest first.
    pub fn events(
        &self,
        project: Option<&str>,
        machine: Option<&str>,
        kinds: Option<&[String]>,
        since: Option<f64>,
        before: Option<f64>,
        limit: usize,
    ) -> Result<Vec<Json>, StoreError> {
        let conn = self.lock()?;
        let mut where_parts: Vec<String> = Vec::new();
        let mut params: Vec<Value> = Vec::new();
        if let Some(project) = project.filter(|v| !v.is_empty()) {
            where_parts.push("project = ?".into());
            params.push(Value::Text(project.to_owned()));
        }
        if let Some(machine) = machine.filter(|v| !v.is_empty()) {
            where_parts.push("machine = ?".into());
            params.push(Value::Text(machine.to_owned()));
        }
        if let Some(kinds) = kinds.filter(|k| !k.is_empty()) {
            let parts: Vec<&str> = kinds.iter().map(|_| "kind LIKE ?").collect();
            where_parts.push(format!("({})", parts.join(" OR ")));
            params.extend(kinds.iter().map(|kind| Value::Text(format!("{kind}%"))));
        }
        if let Some(since) = since {
            where_parts.push("at >= ?".into());
            params.push(Value::Real(since));
        }
        if let Some(before) = before {
            where_parts.push("at < ?".into());
            params.push(Value::Real(before));
        }
        let clause = if where_parts.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", where_parts.join(" AND "))
        };
        params.push(Value::Integer(limit.clamp(1, 500) as i64));
        let mut stmt = conn.prepare(&format!(
            "SELECT id, at, kind, project, machine, actor, ref, title FROM events{clause}
             ORDER BY at DESC, id DESC LIMIT ?"
        ))?;
        let rows = stmt
            .query_map(params_from_iter(params.iter()), |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "at": r.get::<_, f64>(1)?,
                    "kind": r.get::<_, String>(2)?,
                    "project": r.get::<_, Option<String>>(3)?,
                    "machine": r.get::<_, Option<String>>(4)?,
                    "actor": r.get::<_, Option<String>>(5)?,
                    "ref": r.get::<_, Option<String>>(6)?,
                    "title": r.get::<_, Option<String>>(7)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Periods of projects (eras), optionally filtered by project.
    pub fn eras(&self, project: Option<&str>) -> Result<Vec<Json>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, project, name, starts, note FROM eras
             WHERE (?1 IS NULL OR project = ?1) ORDER BY project, starts",
        )?;
        let rows = stmt
            .query_map(params![project.filter(|v| !v.is_empty())], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "project": r.get::<_, String>(1)?,
                    "name": r.get::<_, String>(2)?,
                    "starts": r.get::<_, String>(3)?,
                    "note": r.get::<_, Option<String>>(4)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn save_era(
        &self,
        project: &str,
        name: &str,
        starts: &str,
        note: Option<&str>,
        id: Option<i64>,
    ) -> Result<i64, StoreError> {
        let project = project.trim();
        let name = name.trim();
        let starts: String = starts.trim().chars().take(10).collect();
        let valid_date = starts.len() == 10
            && starts.as_bytes()[4] == b'-'
            && starts.as_bytes()[7] == b'-'
            && starts.chars().enumerate().all(|(i, c)| {
                matches!(i, 4 | 7) && c == '-' || !matches!(i, 4 | 7) && c.is_ascii_digit()
            });
        if project.is_empty() || name.is_empty() || !valid_date {
            return Err(StoreError::Invalid(
                "нужны проект, название и дата начала ГГГГ-ММ-ДД".into(),
            ));
        }
        let conn = self.lock()?;
        if let Some(id) = id {
            conn.execute(
                "UPDATE eras SET name=?, starts=?, note=? WHERE id=? AND project=?",
                params![name, starts, note, id, project],
            )?;
            Ok(id)
        } else {
            conn.execute(
                "INSERT INTO eras(project, name, starts, note) VALUES(?,?,?,?)",
                params![project, name, starts, note],
            )?;
            Ok(conn.last_insert_rowid())
        }
    }

    pub fn delete_era(&self, id: i64) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute("DELETE FROM eras WHERE id = ?", params![id])? > 0)
    }

    /// Move all memories of a project to another name (merging when it exists).
    pub fn rename_project(&self, old: &str, new: &str, actor: &str) -> Result<usize, StoreError> {
        let old = old.trim();
        let new = new.trim();
        if old.is_empty() || new.is_empty() || old == new {
            return Err(StoreError::Invalid("нужно новое имя проекта".into()));
        }
        if new.chars().any(|c| c.is_control()) || new.chars().count() > 120 {
            return Err(StoreError::Invalid(
                "новое имя проекта: до 120 знаков без управляющих символов".into(),
            ));
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let ids: Vec<String> = tx
            .prepare("SELECT id FROM memories WHERE project = ?")?
            .query_map(params![old], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for id in &ids {
            record_revision(&tx, id, actor, "edit")?;
        }
        tx.execute(
            "UPDATE memories SET project = ?, updated_count = updated_count + 1 WHERE project = ?",
            params![new, old],
        )?;
        for id in &ids {
            index_memory(&tx, id)?;
        }
        tx.execute(
            "UPDATE projects SET name = ? WHERE name = ? AND NOT EXISTS (SELECT 1 FROM projects WHERE name = ?)",
            params![new, old, new],
        )?;
        tx.execute("DELETE FROM projects WHERE name = ?", params![old])?;
        tx.execute(
            "UPDATE eras SET project = ? WHERE project = ?",
            params![new, old],
        )?;
        tx.execute(
            "INSERT INTO events(at, kind, project, machine, actor, ref, title) VALUES(?,?,?,?,?,?,?)",
            params![
                now_unix(),
                "project.renamed",
                new,
                Option::<String>::None,
                actor,
                old,
                format!("{old} → {new} ({})", ids.len())
            ],
        )?;
        tx.commit()?;
        std::mem::drop(conn);
        self.invalidate_vectors();
        Ok(ids.len())
    }

    /// Full JSON export of Ochag memories (format `ochag-export-2`).
    pub fn export_memories(&self) -> Result<Json, StoreError> {
        let conn = self.lock()?;
        let ids: Vec<String> = conn
            .prepare("SELECT id FROM memories ORDER BY created_at")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut memories = Vec::new();
        for id in ids {
            if let Some(view) = load_view_conn(&conn, &id)? {
                memories.push(serde_json::to_value(view)?);
            }
        }
        Ok(json!({
            "format": "ochag-export-2",
            "schema_version": SCHEMA_VERSION,
            "exported_at": now_iso(),
            "memories": memories,
        }))
    }

    /// Import memories from an Ochag export (`ochag-export-2`), preserving ids and dates.
    /// Existing ids and intentionally deleted ids are never overwritten.
    /// Legacy Sota exports are rejected.
    pub fn import_memories(&self, payload: &Json) -> Result<usize, StoreError> {
        let format = payload.get("format").and_then(Json::as_str).unwrap_or("");
        if format != "ochag-export-2" {
            return Err(StoreError::Invalid(
                "ожидается экспорт Очага формата ochag-export-2; старые экспорты Сот не импортируются"
                    .into(),
            ));
        }
        let items = payload
            .get("memories")
            .and_then(Json::as_array)
            .ok_or_else(|| StoreError::Invalid("ожидается объект с массивом memories".into()))?;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut added = 0usize;
        for item in items {
            let Some(object) = item.as_object() else {
                continue;
            };
            let id = object.get("id").and_then(Json::as_str).unwrap_or("");
            let title = object.get("title").and_then(Json::as_str).unwrap_or("");
            let what = object.get("what").and_then(Json::as_str).unwrap_or("");
            let project = object.get("project").and_then(Json::as_str).unwrap_or("");
            if id.is_empty() || title.is_empty() || what.is_empty() || project.is_empty() {
                continue;
            }
            let exists = tx
                .query_row("SELECT 1 FROM memories WHERE id = ?", params![id], |_| {
                    Ok(())
                })
                .optional()?
                .is_some()
                || tx
                    .query_row(
                        "SELECT 1 FROM revisions WHERE memory_id = ? AND action = 'delete'",
                        params![id],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some();
            if exists {
                continue;
            }
            let text_field = |key: &str| {
                object
                    .get(key)
                    .and_then(Json::as_str)
                    .filter(|v| !v.trim().is_empty())
                    .map(str::to_owned)
            };
            let status = match object.get("status").and_then(Json::as_str) {
                Some("archived") => "archived",
                _ => "active",
            };
            let created = object
                .get("created_at")
                .and_then(Json::as_str)
                .unwrap_or("");
            let created = if created.is_empty() {
                now_iso()
            } else {
                created.to_owned()
            };
            let updated = object
                .get("updated_at")
                .and_then(Json::as_str)
                .unwrap_or(&created)
                .to_owned();
            let tags = object
                .get("tags")
                .map(|v| v.to_string())
                .unwrap_or_else(|| "[]".into());
            let related = object
                .get("related_files")
                .map(|v| v.to_string())
                .unwrap_or_else(|| "[]".into());
            let extra = object
                .get("extra")
                .map(|v| v.to_string())
                .unwrap_or_else(|| "{}".into());
            let category = object.get("category").and_then(Json::as_str);
            tx.execute(
                "INSERT INTO memories(id, title, what, why, impact, details, tags, category, project, source,
                 machine, related_files, extra, status, archive_reason, created_at, updated_at,
                 updated_count, retrieved_count, last_used_at)
                 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                params![
                    id,
                    title,
                    what,
                    text_field("why"),
                    text_field("impact"),
                    text_field("details"),
                    tags,
                    category,
                    project,
                    text_field("source"),
                    text_field("machine"),
                    related,
                    extra,
                    status,
                    text_field("archive_reason"),
                    created,
                    updated,
                    object.get("updated_count").and_then(Json::as_i64).unwrap_or(0),
                    object.get("retrieved_count").and_then(Json::as_i64).unwrap_or(0),
                    text_field("last_used_at"),
                ],
            )?;
            index_memory(&tx, id)?;
            added += 1;
        }
        tx.commit()?;
        std::mem::drop(conn);
        self.invalidate_vectors();
        Ok(added)
    }

    /// Active records of a project or of every project that need a librarian look.
    pub fn attention(&self, project: Option<&str>, limit: usize) -> Result<Json, StoreError> {
        let limit = limit.clamp(1, 100);
        let threshold = 0.955f32;
        let index = self.vector_index()?;
        let mut pairs: Vec<(f32, String, String)> = Vec::new();
        {
            let conn = self.lock()?;
            let dismissed: HashSet<(String, String)> = conn
                .prepare("SELECT a, b FROM not_duplicates")?
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<Result<HashSet<_>, _>>()?;
            let mut projects: HashSet<&str> = HashSet::new();
            for name in &index.projects {
                if project.map(|wanted| wanted == name).unwrap_or(true) {
                    projects.insert(name.as_str());
                }
            }
            for name in projects {
                let rows: Vec<usize> = index
                    .projects
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.as_str() == name)
                    .map(|(i, _)| i)
                    .collect();
                for (pos, &i) in rows.iter().enumerate() {
                    for &j in &rows[pos + 1..] {
                        let start_i = i * EMBED_DIM;
                        let start_j = j * EMBED_DIM;
                        let mut sim = 0.0f32;
                        for d in 0..EMBED_DIM {
                            sim += index.matrix[start_i + d] * index.matrix[start_j + d];
                        }
                        if sim >= threshold {
                            let (a, b) = if index.ids[i] < index.ids[j] {
                                (index.ids[i].clone(), index.ids[j].clone())
                            } else {
                                (index.ids[j].clone(), index.ids[i].clone())
                            };
                            if !dismissed.contains(&(a.clone(), b.clone())) {
                                pairs.push((sim, a, b));
                            }
                        }
                    }
                }
            }
        }
        pairs.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let conn = self.lock()?;
        let mut duplicates = Vec::new();
        for (sim, a, b) in pairs.into_iter().take(limit) {
            let (Some(mut va), Some(mut vb)) =
                (load_view_conn(&conn, &a)?, load_view_conn(&conn, &b)?)
            else {
                continue;
            };
            va.score = Some(((sim as f64) * 1000.0).round() / 1000.0);
            vb.score = Some(((sim as f64) * 1000.0).round() / 1000.0);
            duplicates
                .push(json!({"similarity": (sim * 1000.0).round() / 1000.0, "a": va, "b": vb}));
        }
        let archived = archived_projects(&conn)?;
        let cutoff = iso_days_ago(30);
        let mut stale_old = Vec::new();
        let mut unused = Vec::new();
        for (target, category_filter, popular_filter) in [
            (
                &mut stale_old,
                "category IN ('project_state', 'active_work')",
                "",
            ),
            (
                &mut unused,
                "category NOT IN ('constraint', 'decision')",
                "AND retrieved_count = 0",
            ),
        ] {
            let mut sql = format!(
                "SELECT id FROM memories WHERE status = 'active' AND {category_filter} {popular_filter}
                 AND updated_at < ? AND NOT EXISTS (SELECT 1 FROM reviewed r WHERE r.id = memories.id AND r.at >= memories.updated_at)"
            );
            let mut params: Vec<Value> = vec![Value::Text(cutoff.clone())];
            if let Some(project) = project {
                sql.push_str(" AND project = ?");
                params.push(Value::Text(project.to_owned()));
            } else if !archived.is_empty() {
                sql.push_str(" AND project NOT IN (");
                sql.push_str(&vec!["?"; archived.len()].join(","));
                sql.push(')');
                params.extend(archived.iter().cloned().map(Value::Text));
            }
            sql.push_str(" ORDER BY updated_at LIMIT ?");
            params.push(Value::Integer(limit as i64));
            let mut stmt = conn.prepare(&sql)?;
            let ids = stmt
                .query_map(params_from_iter(params.iter()), |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            for id in ids {
                if let Some(view) = load_view_conn(&conn, &id)? {
                    target.push(view);
                }
            }
        }
        Ok(json!({
            "duplicates": duplicates,
            "old_state": stale_old,
            "unused": unused,
        }))
    }

    /// Other active memories of the same project close to this one (vector cosine, or FTS fallback).
    pub fn similar_memories(
        &self,
        id: &str,
        threshold: f32,
        limit: usize,
    ) -> Result<Vec<MemoryView>, StoreError> {
        let limit = limit.clamp(1, 50);
        let (resolved, project, blob, title, what) = {
            let conn = self.lock()?;
            let Some(resolved) = resolve_id(&conn, id)? else {
                return Err(StoreError::NotFound(format!("запись {id} не найдена")));
            };
            let row = conn.query_row(
                "SELECT project, embedding, title, what FROM memories WHERE id = ?",
                params![resolved],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<Vec<u8>>>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )?;
            (resolved, row.0, row.1, row.2, row.3)
        };
        if let Some(blob) = blob.filter(|blob| blob.len() == EMBED_DIM * 4) {
            let own: Vec<f32> = blob
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            let index = self.vector_index()?;
            let mut found: Vec<(f32, String)> = Vec::new();
            for (row, (other_id, other_project)) in
                index.ids.iter().zip(index.projects.iter()).enumerate()
            {
                if other_id == &resolved || other_project != &project {
                    continue;
                }
                let start = row * EMBED_DIM;
                let mut sim = 0.0f32;
                for d in 0..EMBED_DIM {
                    sim += own[d] * index.matrix[start + d];
                }
                if sim >= threshold {
                    found.push((sim, other_id.clone()));
                }
            }
            found.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            found.truncate(limit);
            let conn = self.lock()?;
            let mut out = Vec::new();
            for (sim, other_id) in found {
                if let Some(mut view) = load_view_conn(&conn, &other_id)? {
                    view.score = Some(((sim as f64) * 1000.0).round() / 1000.0);
                    out.push(view);
                }
            }
            return Ok(out);
        }
        let query = format!("{title} {what}");
        Ok(self
            .search_with_embedding(
                &query,
                None,
                &SearchOptions {
                    project: Some(project),
                    limit: limit + 1,
                    ..SearchOptions::default()
                },
            )?
            .into_iter()
            .filter(|item| item.id != resolved)
            .take(limit)
            .collect())
    }

    /// Fold one memory into another: details/tags/files unite, the dropped one is archived.
    pub fn merge_memories(
        &self,
        keep_id: &str,
        drop_id: &str,
        actor: &str,
        reason: Option<&str>,
    ) -> Result<MemoryView, StoreError> {
        let now = now_iso();
        let date = now.chars().take(10).collect::<String>();
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let Some(keep_id) = resolve_id(&tx, keep_id)? else {
            return Err(StoreError::NotFound("запись keep не найдена".into()));
        };
        let Some(drop_id) = resolve_id(&tx, drop_id)? else {
            return Err(StoreError::NotFound("запись drop не найдена".into()));
        };
        if keep_id == drop_id {
            return Err(StoreError::Invalid(
                "нельзя объединить запись с самой собой".into(),
            ));
        }
        let (Some(keep), Some(drop)) = (
            load_view_conn(&tx, &keep_id)?,
            load_view_conn(&tx, &drop_id)?,
        ) else {
            return Err(StoreError::NotFound("запись не найдена".into()));
        };
        let mut additions = Vec::new();
        let haystack = format!(
            "{} {} {} {}",
            keep.what,
            keep.why.as_deref().unwrap_or(""),
            keep.impact.as_deref().unwrap_or(""),
            keep.details.as_deref().unwrap_or("")
        );
        for (label, value) in [
            ("Суть", Some(drop.what.clone())),
            ("Почему", drop.why.clone()),
            ("Итог", drop.impact.clone()),
            ("Подробности", drop.details.clone()),
        ] {
            if let Some(value) = value {
                let value = value.trim();
                if !value.is_empty() && !haystack.contains(value) {
                    additions.push(format!("{label}: {value}"));
                }
            }
        }
        let mut details = keep.details.clone().unwrap_or_default();
        if !additions.is_empty() {
            if !details.is_empty() {
                details.push_str("\n\n");
            }
            details.push_str(&format!(
                "--- из объединённой записи «{}» ({date}) ---\n{}",
                drop.title,
                additions.join("\n")
            ));
        }
        let tags = union(&keep.tags, &drop.tags);
        let files = union(&keep.related_files, &drop.related_files);
        record_revision(&tx, &keep_id, actor, "edit")?;
        record_revision(&tx, &drop_id, actor, "archive")?;
        tx.execute(
            "UPDATE memories SET details=?, tags=?, related_files=?, updated_at=?,
             updated_count=updated_count+1, embedding=NULL WHERE id=?",
            params![
                if details.is_empty() {
                    None
                } else {
                    Some(details)
                },
                serde_json::to_string(&tags)?,
                serde_json::to_string(&files)?,
                now,
                keep_id
            ],
        )?;
        let drop_extra = archive_meta(drop.extra.clone(), "duplicate", actor, Some(&keep_id), &now);
        let reason_text = reason.unwrap_or("объединена с дублем");
        tx.execute(
            "UPDATE memories SET status='archived', archive_reason=?, extra=?,
             updated_at=? WHERE id=?",
            params![
                reason_text,
                serde_json::to_string(&drop_extra)?,
                now,
                drop_id
            ],
        )?;
        index_memory(&tx, &keep_id)?;
        index_memory(&tx, &drop_id)?;
        log_event(
            &tx,
            "memory.merged",
            Some(&keep.project),
            keep.machine.as_deref(),
            actor,
            Some(&keep_id),
            &format!("{} → {}", drop.title, keep.title),
        )?;
        tx.commit()?;
        std::mem::drop(conn);
        self.invalidate_vectors();
        self.get(&keep_id, false)?
            .ok_or_else(|| StoreError::NotFound(keep_id))
    }

    pub fn dismiss_duplicate(&self, a: &str, b: &str) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR IGNORE INTO not_duplicates(a, b, at) VALUES(?,?,?)",
            params![a, b, now_iso()],
        )?;
        Ok(())
    }

    pub fn mark_reviewed(
        &self,
        id: &str,
        actor: &str,
        note: Option<&str>,
    ) -> Result<MemoryView, StoreError> {
        let conn = self.lock()?;
        let Some(resolved) = resolve_id(&conn, id)? else {
            return Err(StoreError::NotFound(format!("запись {id} не найдена")));
        };
        conn.execute(
            "INSERT INTO reviewed(id, at, actor, note) VALUES(?,?,?,?)
             ON CONFLICT(id) DO UPDATE SET at=excluded.at, actor=excluded.actor, note=excluded.note",
            params![resolved, now_iso(), actor, note],
        )?;
        let view = load_view_conn(&conn, &resolved)?
            .ok_or_else(|| StoreError::NotFound(resolved.clone()))?;
        log_event(
            &conn,
            "memory.reviewed",
            Some(&view.project),
            view.machine.as_deref(),
            actor,
            Some(&resolved),
            note.unwrap_or(&view.title),
        )?;
        Ok(view)
    }

    /// Current projects with the count of links a summary would cover.
    pub fn project_cover(&self, project: &str) -> Result<Vec<Json>, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, title, what, category, updated_at FROM memories
             WHERE project = ? AND status = 'active' AND coalesce(category, '') != 'summary'
             ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map(params![project], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?,
                "title": r.get::<_, String>(1)?,
                "what": r.get::<_, String>(2)?,
                "category": r.get::<_, Option<String>>(3)?,
                "updated_at": r.get::<_, String>(4)?,
            }))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }
}

fn iso_days_ago(days: i64) -> String {
    use time::macros::format_description;
    const FORMAT: &[time::format_description::FormatItem<'_>] =
        format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]+00:00");
    (time::OffsetDateTime::now_utc() - time::Duration::days(days))
        .format(FORMAT)
        .unwrap_or_else(|_| "1970-01-01T00:00:00+00:00".to_owned())
}

pub(crate) fn now_unix() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn warn(field: &str, code: &str, message: impl Into<String>) -> Violation {
    Violation {
        severity: Severity::Warning,
        code: code.to_owned(),
        field: field.to_owned(),
        message: message.into(),
    }
}

fn archive_meta(mut extra: Json, kind: &str, actor: &str, target: Option<&str>, at: &str) -> Json {
    if !extra.is_object() {
        extra = json!({});
    }
    extra["archive"] = json!({
        "kind": kind,
        "at": at,
        "by": actor,
        "target": target,
    });
    extra
}

fn clear_archive_meta(mut extra: Json) -> Json {
    if let Some(object) = extra.as_object_mut() {
        object.remove("archive");
    }
    extra
}

fn union(a: &[String], b: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for value in a.iter().chain(b.iter()) {
        if seen.insert(value.clone()) {
            out.push(value.clone());
        }
    }
    out
}

fn merge_details(old: &Option<String>, new: Option<&str>, stamp: &str) -> Option<String> {
    let new = new?;
    match old.as_deref() {
        None => Some(new.to_owned()),
        Some(old) if old == new => Some(old.to_owned()),
        Some("") => Some(new.to_owned()),
        Some(old) => Some(format!(
            "{old}\n\n--- обновлено {} ---\n{new}",
            &stamp[..stamp.len().min(10)]
        )),
    }
}

fn canonical_project(conn: &Connection, name: &str) -> Result<String, StoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(String::new());
    }
    let mut stmt = conn
        .prepare("SELECT project, count(*) AS c FROM memories GROUP BY project ORDER BY c DESC")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    let wanted = name.to_lowercase();
    for row in rows {
        let (project, _) = row?;
        if project.to_lowercase() == wanted {
            return Ok(project);
        }
    }
    Ok(name.to_owned())
}

fn find_active_by_title(
    conn: &Connection,
    project: &str,
    title: &str,
) -> Result<Option<String>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, title FROM memories WHERE project = ? AND status = 'active' ORDER BY updated_at DESC",
    )?;
    let rows = stmt.query_map(params![project], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let wanted = title.to_lowercase();
    for row in rows {
        let (id, existing_title) = row?;
        if existing_title.to_lowercase() == wanted {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

fn archived_projects(conn: &Connection) -> Result<Vec<String>, StoreError> {
    let mut stmt =
        conn.prepare("SELECT name FROM projects WHERE status = 'archived' ORDER BY name")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn resolve_id(conn: &Connection, id_or_prefix: &str) -> Result<Option<String>, StoreError> {
    let value = id_or_prefix.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let exact = conn
        .query_row(
            "SELECT id FROM memories WHERE id = ?",
            params![value],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    if exact.is_some() {
        return Ok(exact);
    }
    if value.len() < 6 {
        return Ok(None);
    }
    let mut stmt = conn.prepare("SELECT id FROM memories WHERE id LIKE ? LIMIT 2")?;
    let rows = stmt
        .query_map(params![format!("{value}%")], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.len() == 1 {
        Ok(Some(rows[0].clone()))
    } else {
        Ok(None)
    }
}

fn parse_string_list(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn parse_extra(raw: &str) -> Json {
    serde_json::from_str::<Json>(raw).unwrap_or_else(|_| json!({}))
}

fn view_from_row(row: &Row<'_>) -> rusqlite::Result<MemoryView> {
    let tags = parse_string_list(&row.get::<_, String>("tags")?);
    let related_files = parse_string_list(&row.get::<_, String>("related_files")?);
    let extra = parse_extra(&row.get::<_, String>("extra")?);
    let details: Option<String> = row.get("details")?;
    let embedding: Option<Vec<u8>> = row.get("embedding")?;
    let status: String = row.get("status")?;
    let archive_object = extra.get("archive").filter(|value| value.is_object());
    let archive_target = archive_object
        .and_then(|archive| archive.get("target"))
        .and_then(Json::as_str)
        .map(str::to_owned);
    let archive_kind = archive_object
        .and_then(|archive| archive.get("kind"))
        .and_then(Json::as_str)
        .map(str::to_owned)
        .or_else(|| (status == "archived").then(|| "manual".to_owned()));
    let archived_at = archive_object
        .and_then(|archive| archive.get("at"))
        .and_then(Json::as_str)
        .map(str::to_owned);
    let archived_by = archive_object
        .and_then(|archive| archive.get("by"))
        .and_then(Json::as_str)
        .map(str::to_owned);
    Ok(MemoryView {
        id: row.get("id")?,
        title: row.get("title")?,
        what: row.get("what")?,
        why: row.get("why")?,
        impact: row.get("impact")?,
        has_details: details.as_deref().map(|d| !d.is_empty()).unwrap_or(false),
        details,
        tags,
        category: row.get("category")?,
        project: row.get("project")?,
        source: row.get("source")?,
        machine: row.get("machine")?,
        status,
        archive_reason: row.get("archive_reason")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        updated_count: row.get("updated_count")?,
        retrieved_count: row.get("retrieved_count")?,
        last_used_at: row.get("last_used_at")?,
        related_files,
        extra,
        era: None,
        era_current: true,
        embedded: embedding.is_some(),
        score: None,
        reason: None,
        estimated_tokens: None,
        archive_kind,
        archived_at,
        archived_by,
        archive_target,
    })
}

fn era_of(
    conn: &Connection,
    project: &str,
    created_at: &str,
) -> Result<(Option<String>, bool), StoreError> {
    let mut stmt =
        conn.prepare("SELECT name, starts FROM eras WHERE project = ? ORDER BY starts")?;
    let periods = stmt
        .query_map(params![project], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if periods.is_empty() {
        return Ok((None, true));
    }
    let day = created_at.get(..10).unwrap_or(created_at);
    let mut found: Option<(String, usize)> = None;
    for (index, (name, starts)) in periods.iter().enumerate() {
        if day >= starts.as_str() {
            found = Some((name.clone(), index));
        }
    }
    match found {
        None => Ok((Some(format!("до «{}»", periods[0].0)), false)),
        Some((name, index)) => Ok((Some(name), index + 1 == periods.len())),
    }
}

fn load_view_conn(conn: &Connection, id: &str) -> Result<Option<MemoryView>, StoreError> {
    let row = conn
        .query_row("SELECT * FROM memories WHERE id = ?", params![id], |r| {
            view_from_row(r)
        })
        .optional()?;
    let Some(mut view) = row else {
        return Ok(None);
    };
    let (era, era_current) = era_of(conn, &view.project, &view.created_at)?;
    view.era = era;
    view.era_current = era_current;
    Ok(Some(view))
}

fn index_memory(conn: &Connection, id: &str) -> Result<(), StoreError> {
    conn.execute("DELETE FROM memory_fts WHERE id = ?", params![id])?;
    let row = conn
        .query_row(
            "SELECT title, what, why, impact, details, tags, project, category FROM memories WHERE id = ?",
            params![id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                ))
            },
        )
        .optional()?;
    let Some((title, what, why, impact, details, tags, project, category)) = row else {
        return Ok(());
    };
    let tag_list = parse_string_list(&tags);
    let body = [
        Some(what),
        why,
        impact,
        details,
        Some(tag_list.join(" ")),
        Some(project),
        category,
    ]
    .into_iter()
    .flatten()
    .filter(|v| !v.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    conn.execute(
        "INSERT INTO memory_fts(id, title, body) VALUES(?, ?, ?)",
        params![id, text::stems(&title), text::stems(&body)],
    )?;
    Ok(())
}

fn record_revision(
    conn: &Connection,
    memory_id: &str,
    actor: &str,
    action: &str,
) -> Result<(), StoreError> {
    let Some(view) = load_view_conn(conn, memory_id)? else {
        return Ok(());
    };
    let before = serde_json::to_string(&view)?;
    conn.execute(
        "INSERT INTO revisions(memory_id, at, actor, action, before) VALUES(?, ?, ?, ?, ?)",
        params![memory_id, now_iso(), actor, action, before],
    )?;
    Ok(())
}

pub(crate) fn log_event(
    conn: &Connection,
    kind: &str,
    project: Option<&str>,
    machine: Option<&str>,
    actor: &str,
    reference: Option<&str>,
    title: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO events(at, kind, project, machine, actor, ref, title) VALUES(?,?,?,?,?,?,?)",
        params![
            now_unix(),
            kind,
            project,
            machine,
            actor,
            reference,
            title.chars().take(200).collect::<String>()
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision(title: &str, what: &str) -> MemoryInput {
        MemoryInput {
            title: title.into(),
            what: what.into(),
            why: Some("Так проще проверять и переносить данные между машинами.".into()),
            impact: Some("Проверено тестом на временной базе.".into()),
            details: None,
            tags: vec!["память".into(), "SQLite".into()],
            category: Some(Category::Decision),
            project: "Sota".into(),
            related_files: vec![],
            covers: vec![],
        }
    }

    #[test]
    fn tokens_are_hashed_and_revocable() {
        let store = Store::open_in_memory().unwrap();
        let (id, token) = store
            .create_token("icebook", "agent", Some("test"))
            .unwrap();
        assert!(token.starts_with("ochag_"));
        let info = store.check_token(&token).unwrap().unwrap();
        assert_eq!(info.machine, "icebook");
        assert!(store.check_token("нет-такого").unwrap().is_none());
        assert!(store.revoke_token(id).unwrap());
        assert!(store.check_token(&token).unwrap().is_none());
    }

    #[test]
    fn saves_searches_updates_and_keeps_revisions() {
        let store = Store::open_in_memory().unwrap();
        let first = store
            .save(
                &decision(
                    "Сборка клиента под Windows завершена",
                    "Клиент собирается в контейнере и работает на Windows 11 без Python.",
                ),
                None,
                Some("codex"),
                Some("icebook"),
            )
            .unwrap();
        assert_eq!(first.action, "created");
        assert!(first.warnings.is_empty(), "{:?}", first.warnings);

        let found = store
            .search(
                "сборке клиента",
                &SearchOptions {
                    project: Some("Sota".into()),
                    limit: 5,
                    ..SearchOptions::default()
                },
            )
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, first.id);
        assert!(found[0].score.unwrap() > 0.0);

        let second = store
            .save(
                &decision(
                    "Сборка клиента под Windows завершена",
                    "Клиент собирается в контейнере и работает на Windows 11 и Windows Server.",
                ),
                None,
                Some("claude"),
                Some("icebook"),
            )
            .unwrap();
        assert_eq!(second.action, "updated");
        assert_eq!(second.id, first.id);
        assert_eq!(second.memory.updated_count, 1);
        assert_eq!(second.memory.category.as_deref(), Some("decision"));
        assert_eq!(second.memory.tags, vec!["память", "sqlite"]);

        let short = store.get(&first.id[..8], false).unwrap().unwrap();
        assert_eq!(short.id, first.id);
        assert_eq!(short.retrieved_count, 0);
        let touched = store.get(&first.id, true).unwrap().unwrap();
        assert_eq!(touched.retrieved_count, 1);
        assert!(touched.last_used_at.is_some());

        let revisions = store.revisions(&first.id).unwrap();
        assert_eq!(revisions.len(), 1);
        assert_eq!(revisions[0]["action"], "update");
    }

    #[test]
    fn rejects_invalid_memory_and_does_not_write_it() {
        let store = Store::open_in_memory().unwrap();
        let mut input = decision(
            "Проверка строгого приёма записей в память",
            "Запись без причины должна быть отклонена сервером.",
        );
        input.why = None;
        match store.save(&input, None, None, None) {
            Err(StoreError::InvalidMemory(errors)) => {
                assert!(errors.iter().any(|e| e.code == "why_required"));
            }
            other => panic!("ожидалась ошибка стандарта, получено {other:?}"),
        }
        let stats = store.stats().unwrap();
        assert_eq!(stats.total, 0);
    }

    #[test]
    fn superseding_archives_the_old_record() {
        let store = Store::open_in_memory().unwrap();
        let old = store
            .save(
                &decision(
                    "Сервер Сот работает на Улье",
                    "Сервер Сот запущен на сервере Улей в постоянном проекте.",
                ),
                None,
                None,
                None,
            )
            .unwrap();
        let new = store
            .save(
                &decision(
                    "Сервер Сот работает на Умбреле",
                    "Сервер Сот переехал на Умбрел и работает в отдельном томе.",
                ),
                Some(&old.id),
                None,
                None,
            )
            .unwrap();
        let archived = store.get(&old.id, false).unwrap().unwrap();
        assert_eq!(archived.status, "archived");
        assert_eq!(archived.archive_target.as_deref(), Some(new.id.as_str()));
        assert_eq!(archived.archive_kind.as_deref(), Some("superseded"));
        let active = store.recent(Some("Sota"), 10).unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, new.id);
    }

    #[test]
    fn archive_summary_folds_records_into_one_post_and_can_be_restored() {
        let store = Store::open_in_memory().unwrap();
        let first = store
            .save(
                &decision(
                    "Переезд сервера на Умбрел завершён",
                    "Сервер переехал на Умбрел и хранит данные в отдельном томе.",
                ),
                None,
                None,
                None,
            )
            .unwrap();
        let second = store
            .save(
                &decision(
                    "Доступ к Соту идёт через Tailscale",
                    "Агенты подключаются по постоянному адресу Tailscale и токену машины.",
                ),
                None,
                None,
                None,
            )
            .unwrap();

        let mut summary = MemoryInput {
            title: "Проект Сот: итог переезда на Умбрел".into(),
            what: "Сервер Сот работает на Умбреле в отдельном томе, доступ к нему идёт через Tailscale по токену машины.".into(),
            why: Some("Улей выключен, все данные и доступ перенесены.".into()),
            impact: Some("Данные сохранены, доступ проверен.".into()),
            details: None,
            tags: vec!["итог".into()],
            category: Some(Category::Summary),
            project: "Sota".into(),
            related_files: vec![],
            covers: vec![first.id.clone(), second.id.clone()],
        };
        let outcome = store
            .archive_summary(&summary, None, Some("owner"), None)
            .unwrap();
        assert_eq!(outcome.archived, 2);
        assert_eq!(outcome.memory.category.as_deref(), Some("summary"));
        assert_eq!(outcome.memory.extra["covers"].as_array().unwrap().len(), 2);

        let old = store.get(&first.id, false).unwrap().unwrap();
        assert_eq!(old.status, "archived");
        assert!(old.extra.get("archived_into").is_none());
        assert_eq!(old.archive_kind.as_deref(), Some("summary"));
        assert_eq!(old.archive_target.as_deref(), Some(outcome.id.as_str()));
        assert!(old.archived_at.is_some());
        assert!(old.archived_by.is_some());
        assert!(
            old.archive_reason
                .as_deref()
                .unwrap()
                .contains("свёрнуто в итог")
        );
        let overview = store.archive_overview(Some("Sota"), 10).unwrap();
        assert_eq!(overview["summaries"].as_array().unwrap().len(), 1);
        assert_eq!(
            overview["summaries"][0]["covers"].as_array().unwrap().len(),
            2
        );
        assert_eq!(overview["archived_total"], 2);
        assert_eq!(overview["by_kind"]["summary"], 2);

        let active = store.recent(Some("Sota"), 10).unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, outcome.id);

        let restored = store.restore(&first.id, "owner").unwrap();
        assert_eq!(restored.status, "active");
        assert!(restored.archive_kind.is_none());
        let retired_summary = store.get(&outcome.id, false).unwrap().unwrap();
        assert_eq!(retired_summary.status, "archived");
        assert_eq!(retired_summary.archive_kind.as_deref(), Some("invalidated"));
        assert_eq!(
            retired_summary.archive_target.as_deref(),
            Some(first.id.as_str())
        );
        assert!(
            retired_summary
                .archive_reason
                .as_deref()
                .unwrap()
                .contains("утратил полноту")
        );

        // A newer active summary replaces an older active one automatically.
        let third = store
            .save(
                &decision(
                    "Новая запись проекта после итога",
                    "Активная запись, из которой собирается следующий итог проекта.",
                ),
                None,
                None,
                None,
            )
            .unwrap();
        let summary_two = MemoryInput {
            title: "Проект Сот: второй итог".into(),
            what: "Второй итог проекта собирает новые активные записи и заменяет прежний итог."
                .into(),
            why: Some("Проект продолжает развиваться после первого итога.".into()),
            impact: Some("Прежний итог уходит в архив как заменённый.".into()),
            details: None,
            tags: vec!["итог".into()],
            category: Some(Category::Summary),
            project: "Sota".into(),
            related_files: vec![],
            covers: vec![third.id.clone()],
        };
        let second_outcome = store
            .archive_summary(&summary_two, None, Some("owner"), None)
            .unwrap();
        let active_again = store
            .save(
                &decision(
                    "Ещё одна активная запись проекта",
                    "Нужна, чтобы проверить автоматическую замену активного итога.",
                ),
                None,
                None,
                None,
            )
            .unwrap();
        let summary_three = MemoryInput {
            covers: vec![active_again.id.clone()],
            title: "Проект Сот: третий итог".into(),
            ..summary_two.clone()
        };
        store
            .archive_summary(&summary_three, None, Some("owner"), None)
            .unwrap();
        let replaced = store.get(&second_outcome.id, false).unwrap().unwrap();
        assert_eq!(replaced.status, "archived");
        assert_eq!(replaced.archive_kind.as_deref(), Some("superseded"));
        let latest = store
            .recent(Some("Sota"), 10)
            .unwrap()
            .into_iter()
            .filter(|m| m.category.as_deref() == Some("summary"))
            .collect::<Vec<_>>();
        assert_eq!(latest.len(), 1);
        assert_eq!(latest[0].title, "Проект Сот: третий итог");

        // Unknown or foreign covers are rejected before anything is written.
        summary.covers = vec!["нет-такой".into()];
        match store.archive_summary(&summary, None, None, None) {
            Err(StoreError::InvalidMemory(errors)) => {
                assert!(errors.iter().any(|e| e.code == "cover_unknown"));
            }
            other => panic!("ожидалась ошибка covers, получено {other:?}"),
        }
    }

    #[test]
    fn context_includes_rules_and_recent_and_tracks_usage() {
        let store = Store::open_in_memory().unwrap();
        let mut constraint = decision(
            "Запрещено хранить секреты в памяти",
            "Токены, ключи и пароли никогда не записываются в память и не попадают в ревизии.",
        );
        constraint.category = Some(Category::Constraint);
        store.save(&constraint, None, None, None).unwrap();
        let relevant = store
            .save(
                &decision(
                    "Поиск памяти использует FTS5",
                    "Полнотекстовый поиск хранит основы русских и английских слов в SQLite.",
                ),
                None,
                None,
                None,
            )
            .unwrap();
        let context = store
            .context("Sota", Some("поиск памяти"), 10, 800)
            .unwrap();
        assert!(context.memories.iter().any(|m| m.id == relevant.id));
        assert!(
            context
                .memories
                .iter()
                .any(|m| m.category.as_deref() == Some("constraint"))
        );
        let touched = store.get(&relevant.id, false).unwrap().unwrap();
        assert!(touched.retrieved_count >= 1);
    }

    #[test]
    fn vector_search_finds_semantic_matches_without_fts_hits() {
        let store = Store::open_in_memory().unwrap();
        let a = store
            .save(
                &decision(
                    "Сервер работает на Умбреле в томе",
                    "Данные сервера лежат в постоянном томе и переживают перезапуск.",
                ),
                None,
                None,
                None,
            )
            .unwrap();
        let b = store
            .save(
                &decision(
                    "Правила агентов приходят при старте",
                    "Клиент забирает готовый файл правил перед началом сессии.",
                ),
                None,
                None,
                None,
            )
            .unwrap();
        let pending = store.pending_embeddings(10).unwrap();
        assert_eq!(pending.len(), 2);
        let mut va = vec![0.0f32; EMBED_DIM];
        va[0] = 1.0;
        let mut vb = vec![0.0f32; EMBED_DIM];
        vb[1] = 1.0;
        let done = store
            .set_embeddings(&[(a.id.clone(), va.clone()), (b.id.clone(), vb)])
            .unwrap();
        assert_eq!(done, 2);
        assert!(store.pending_embeddings(10).unwrap().is_empty());
        assert_eq!(store.stats().unwrap().embedded, 2);

        let options = SearchOptions {
            project: Some("Sota".into()),
            limit: 5,
            ..SearchOptions::default()
        };
        let items = store
            .search_with_embedding("совсем другие слова", Some(&va), &options)
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, a.id);
        assert!(items[0].score.unwrap() > 0.6);
    }

    #[test]
    fn librarian_finds_similar_merges_and_marks_reviewed() {
        let store = Store::open_in_memory().unwrap();
        let mut first = decision(
            "Сервер памяти работает на Умбреле",
            "Основной сервер запущен на Умбреле и хранит базу в отдельном томе.",
        );
        first.tags = vec!["умбрел".into()];
        let a = store.save(&first, None, None, None).unwrap();
        let mut second = decision(
            "Сервер памяти работает на Умбреле в томе",
            "База памяти лежит в томе на Умбреле и переживает перезапуск контейнера.",
        );
        second.tags = vec!["том".into()];
        let b = store.save(&second, None, None, None).unwrap();
        let mut vector = vec![0.0f32; EMBED_DIM];
        vector[0] = 1.0;
        store
            .set_embeddings(&[(a.id.clone(), vector.clone()), (b.id.clone(), vector)])
            .unwrap();

        let similar = store.similar_memories(&a.id, 0.9, 5).unwrap();
        assert_eq!(similar.len(), 1);
        assert_eq!(similar[0].id, b.id);
        let attention = store.attention(Some("Sota"), 10).unwrap();
        assert_eq!(attention["duplicates"].as_array().unwrap().len(), 1);
        let pair = &attention["duplicates"][0];
        let ids = [
            pair["a"]["id"].as_str().unwrap(),
            pair["b"]["id"].as_str().unwrap(),
        ];
        assert!(ids.contains(&a.id.as_str()) && ids.contains(&b.id.as_str()));

        let merged = store
            .merge_memories(&a.id, &b.id, "owner", Some("дубли"))
            .unwrap();
        assert!(
            merged
                .details
                .as_deref()
                .unwrap()
                .contains("из объединённой записи")
        );
        assert!(merged.tags.contains(&"том".to_owned()));
        let dropped = store.get(&b.id, false).unwrap().unwrap();
        assert_eq!(dropped.status, "archived");
        assert_eq!(dropped.archive_target.as_deref(), Some(a.id.as_str()));
        assert_eq!(dropped.archive_kind.as_deref(), Some("duplicate"));
        assert_eq!(dropped.archive_reason.as_deref(), Some("дубли"));

        let reviewed = store
            .mark_reviewed(&a.id, "owner", Some("сверено"))
            .unwrap();
        assert_eq!(reviewed.id, a.id);
        assert!(store.merge_memories(&a.id, &a.id, "owner", None).is_err());
    }

    #[test]
    fn exports_and_imports_only_ochag_format() {
        let store = Store::open_in_memory().unwrap();
        store
            .save(
                &decision(
                    "Первая запись для экспорта Очага",
                    "Проверяет строгий формат экспорта и импорта без старых форматов.",
                ),
                None,
                None,
                None,
            )
            .unwrap();
        let exported = store.export_memories().unwrap();
        assert_eq!(exported["format"], "ochag-export-2");
        assert_eq!(exported["schema_version"], 1);
        let target = Store::open_in_memory().unwrap();
        let added = target.import_memories(&exported).unwrap();
        assert_eq!(added, 1);
        assert_eq!(target.import_memories(&exported).unwrap(), 0);
        let mut legacy = exported.clone();
        legacy["format"] = json!("sota-export-1");
        assert!(target.import_memories(&legacy).is_err());
        assert!(
            target
                .import_memories(&json!({"memories": exported["memories"]}))
                .is_err()
        );
    }

    #[test]
    fn browse_and_stats() {
        let store = Store::open_in_memory().unwrap();
        store
            .save(
                &decision(
                    "Первая запись памяти проекта",
                    "Описывает первый факт, который должен быть в библиотеке.",
                ),
                None,
                None,
                None,
            )
            .unwrap();
        let (total, items) = store
            .browse(Some("Sota"), Some("decision"), "active", 10, 0)
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(items.len(), 1);
        let stats = store.stats().unwrap();
        assert_eq!(stats.total, 1);
        assert_eq!(stats.active, 1);
        assert_eq!(stats.projects, 1);
    }

    #[test]
    fn rejects_legacy_sota_database_and_old_tokens() {
        let dir = std::env::temp_dir().join(format!(
            "ochag-legacy-reject-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let legacy_path = dir.join("sota.db");
        {
            let conn = Connection::open(&legacy_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE memories (id TEXT PRIMARY KEY, title TEXT NOT NULL);
                 CREATE TABLE tokens (id INTEGER PRIMARY KEY, hash TEXT NOT NULL);",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO memories(id, title) VALUES('legacy', 'Старая база')",
                [],
            )
            .unwrap();
        }
        let error = match Store::open(&legacy_path) {
            Ok(_) => panic!("старая база Сот не должна открываться"),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("не является базой Очага"), "{error}");

        let store = Store::open(dir.join("ochag.db")).unwrap();
        let (_, token) = store.create_token("icebook", "agent", None).unwrap();
        assert!(token.starts_with("ochag_"));
        assert!(store.check_token(&token).unwrap().is_some());
        assert!(
            store
                .check_token("sota_legacy_token_0123456789abcdef0123456789")
                .unwrap()
                .is_none()
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
