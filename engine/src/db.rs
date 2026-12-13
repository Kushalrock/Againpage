//! Storage: one SQLite file. Replaces Postgres + pgvector. Embeddings are
//! little-endian f32 blobs; similarity is computed in Rust (see `similarity`),
//! which is instant at personal-vault scale.
//!
//! Single user per database (the old schema's `user_id` columns are gone).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::models::{Note, Reason};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE IF NOT EXISTS settings (
  id                    INTEGER PRIMARY KEY CHECK (id = 1),
  vault_paths           TEXT NOT NULL DEFAULT '[]',
  excluded_paths        TEXT NOT NULL DEFAULT '[]',
  profile_text          TEXT,
  cadence_days          INTEGER NOT NULL DEFAULT 1,
  delivery_time         TEXT NOT NULL DEFAULT '07:00',
  timezone              TEXT NOT NULL DEFAULT 'UTC',
  reading_min           INTEGER NOT NULL DEFAULT 5,
  notes_per_issue       INTEGER NOT NULL DEFAULT 3,
  provider              TEXT NOT NULL DEFAULT 'openrouter',
  ollama_endpoint       TEXT NOT NULL DEFAULT 'http://localhost:11434',
  embed_model           TEXT,
  summary_model         TEXT,
  writer_model          TEXT,
  writer_prompt         TEXT,
  note_expand_prompt    TEXT,
  note_expand_words     INTEGER NOT NULL DEFAULT 500,
  sync_interval_minutes INTEGER NOT NULL DEFAULT 60,
  openrouter_key        TEXT,
  ollama_key            TEXT,
  model_timeout_seconds INTEGER,
  editions_folder       TEXT,
  monthly_budget_usd    REAL
);
INSERT OR IGNORE INTO settings(id) VALUES (1);

CREATE TABLE IF NOT EXISTS notes (
  id           TEXT PRIMARY KEY,
  vault_path   TEXT NOT NULL UNIQUE,
  title        TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  substantive  INTEGER NOT NULL DEFAULT 1,
  summary      TEXT,
  tags         TEXT NOT NULL DEFAULT '[]',
  embedding    BLOB,
  active       INTEGER NOT NULL DEFAULT 1,
  created_at   TEXT NOT NULL,
  updated_at   TEXT
);

CREATE TABLE IF NOT EXISTS themes (
  id              TEXT PRIMARY KEY,
  label           TEXT NOT NULL,
  centroid        BLOB,
  membership_hash TEXT,
  last_visited_at TEXT,
  created_at      TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS note_themes (
  note_id  TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  theme_id TEXT NOT NULL REFERENCES themes(id) ON DELETE CASCADE,
  weight   REAL NOT NULL DEFAULT 1.0,
  PRIMARY KEY (note_id, theme_id)
);

CREATE TABLE IF NOT EXISTS wikilinks (
  src_note_id  TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  dst_note_id  TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  created_at   TEXT,
  last_seen_at TEXT,
  PRIMARY KEY (src_note_id, dst_note_id)
);

CREATE TABLE IF NOT EXISTS issues (
  id          TEXT PRIMARY KEY,
  issue_no    INTEGER,
  issue_date  TEXT NOT NULL,
  theme_id    TEXT,
  theme_label TEXT,
  reading_min INTEGER NOT NULL,
  word_target INTEGER NOT NULL,
  content     TEXT NOT NULL,
  payload     TEXT,
  reasons     TEXT NOT NULL DEFAULT '[]',
  model       TEXT,
  status      TEXT NOT NULL DEFAULT 'generated',
  active      INTEGER NOT NULL DEFAULT 1,
  favorite    INTEGER NOT NULL DEFAULT 0,
  cost_usd    REAL,
  created_at  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_issues_date ON issues (issue_date DESC, created_at DESC);

CREATE TABLE IF NOT EXISTS issue_notes (
  issue_id    TEXT NOT NULL REFERENCES issues(id) ON DELETE CASCADE,
  note_id     TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  role        TEXT NOT NULL,
  theme_angle TEXT,
  PRIMARY KEY (issue_id, note_id, role)
);
CREATE INDEX IF NOT EXISTS idx_issue_notes_note ON issue_notes (note_id);

CREATE TABLE IF NOT EXISTS jobs (
  id          TEXT PRIMARY KEY,
  type        TEXT NOT NULL,
  payload     TEXT NOT NULL DEFAULT '{}',
  status      TEXT NOT NULL DEFAULT 'queued',
  attempts    INTEGER NOT NULL DEFAULT 0,
  run_after   TEXT NOT NULL,
  error       TEXT,
  created_at  TEXT NOT NULL,
  finished_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_jobs_claim ON jobs (status, run_after);

CREATE TABLE IF NOT EXISTS sync_state (
  id             INTEGER PRIMARY KEY CHECK (id = 1),
  scanned        INTEGER NOT NULL DEFAULT 0,
  synced         INTEGER NOT NULL DEFAULT 0,
  failed         INTEGER NOT NULL DEFAULT 0,
  last_synced_at TEXT
);

CREATE TABLE IF NOT EXISTS note_expansions (
  note_id      TEXT PRIMARY KEY REFERENCES notes(id) ON DELETE CASCADE,
  content_hash TEXT NOT NULL,
  model        TEXT NOT NULL,
  words        INTEGER NOT NULL,
  prompt_hash  TEXT NOT NULL,
  text         TEXT NOT NULL,
  created_at   TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS issue_reviews (
  issue_id      TEXT PRIMARY KEY REFERENCES issues(id) ON DELETE CASCADE,
  rating        INTEGER CHECK (rating BETWEEN 1 AND 5),
  theme_verdict TEXT CHECK (theme_verdict IN ('spot_on', 'partly', 'off')),
  theme_rename  TEXT,
  sections      TEXT NOT NULL DEFAULT '{}',
  connections   TEXT NOT NULL DEFAULT '[]',
  note          TEXT,
  updated_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS pair_feedback (
  note_a     TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  note_b     TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
  verdict    TEXT NOT NULL CHECK (verdict IN ('good', 'not_really', 'knew_it')),
  updated_at TEXT NOT NULL,
  PRIMARY KEY (note_a, note_b)
);

CREATE TABLE IF NOT EXISTS theme_feedback (
  membership_hash TEXT PRIMARY KEY,
  verdict         TEXT CHECK (verdict IN ('spot_on', 'partly', 'off')),
  label_override  TEXT,
  updated_at      TEXT NOT NULL
);

-- Every model call: what it cost and whether it worked (health & spend).
CREATE TABLE IF NOT EXISTS mcp_calls (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  at         TEXT NOT NULL,
  tool       TEXT NOT NULL,
  args       TEXT NOT NULL,
  ok         INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS ai_calls (
  id                INTEGER PRIMARY KEY AUTOINCREMENT,
  at                TEXT NOT NULL,
  kind              TEXT NOT NULL,      -- summarize | embed | label | write | expand | test
  model             TEXT NOT NULL,
  ok                INTEGER NOT NULL,
  prompt_tokens     INTEGER,
  completion_tokens INTEGER,
  cost_usd          REAL,
  error             TEXT
);
CREATE INDEX IF NOT EXISTS idx_ai_calls_at ON ai_calls (at);
"#;

pub const THEME_FEEDBACK_WEIGHT: [(&str, f64); 3] = [("off", 0.3), ("partly", 0.7), ("spot_on", 1.15)];

pub fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

pub fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Utc))
}

pub fn emb_to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn blob_to_emb(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

fn uuid_col(r: &Row, i: &str) -> rusqlite::Result<Uuid> {
    let s: String = r.get(i)?;
    Uuid::parse_str(&s).map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e)))
}

fn json_col<T: serde::de::DeserializeOwned + Default>(r: &Row, i: &str) -> rusqlite::Result<T> {
    let s: Option<String> = r.get(i)?;
    Ok(s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

// ---------------------------------------------------------------- settings

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    pub vault_paths: Vec<String>,
    pub excluded_paths: Vec<String>,
    pub profile_text: Option<String>,
    pub cadence_days: i64,
    pub delivery_time: String,
    pub timezone: String,
    pub reading_min: i64,
    pub notes_per_issue: i64,
    pub provider: String,
    pub ollama_endpoint: String,
    pub embed_model: Option<String>,
    pub summary_model: Option<String>,
    pub writer_model: Option<String>,
    pub writer_prompt: Option<String>,
    pub note_expand_prompt: Option<String>,
    pub note_expand_words: i64,
    pub sync_interval_minutes: i64,
    pub openrouter_key: Option<String>,
    pub ollama_key: Option<String>,
    pub model_timeout_seconds: Option<i64>,
    /// Folder inside the (first) vault where each edition is also saved as
    /// markdown. None/empty = off. Always excluded from indexing.
    pub editions_folder: Option<String>,
    /// Optional monthly AI budget; the app warns as spend approaches it.
    pub monthly_budget_usd: Option<f64>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            vault_paths: vec![],
            excluded_paths: vec![],
            profile_text: None,
            cadence_days: 1,
            delivery_time: "07:00".into(),
            timezone: "UTC".into(),
            reading_min: 5,
            notes_per_issue: 3,
            provider: "openrouter".into(),
            ollama_endpoint: "http://localhost:11434".into(),
            embed_model: None,
            summary_model: None,
            writer_model: None,
            writer_prompt: None,
            note_expand_prompt: None,
            note_expand_words: 500,
            sync_interval_minutes: 60,
            openrouter_key: None,
            ollama_key: None,
            model_timeout_seconds: None,
            editions_folder: None,
            monthly_budget_usd: None,
        }
    }
}

impl Settings {
    /// Excluded paths plus the editions folder (so saved editions are never
    /// indexed as notes).
    pub fn effective_excludes(&self) -> Vec<String> {
        let mut ex = self.excluded_paths.clone();
        if let Some(f) = self.editions_folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            ex.push(f.to_string());
        }
        ex
    }
}

// ------------------------------------------------------------------ rows

#[derive(Debug, Clone)]
pub struct IssueRow {
    pub id: Uuid,
    pub issue_no: i64,
    pub issue_date: NaiveDate,
    pub theme_id: Option<Uuid>,
    pub theme_label: Option<String>,
    pub reading_min: i64,
    pub word_target: i64,
    pub content: Value,
    pub payload: Option<Value>,
    pub reasons: Vec<Reason>,
    pub model: Option<String>,
    pub active: bool,
    pub favorite: bool,
    pub cost_usd: Option<f64>,
    pub created_at: String,
}

pub struct NewIssue {
    pub issue_no: i64,
    pub issue_date: NaiveDate,
    pub theme_id: Option<Uuid>,
    pub theme_label: Option<String>,
    pub reading_min: i64,
    pub word_target: i64,
    pub content: Value,
    pub payload: Option<Value>,
    pub reasons: Vec<Reason>,
    pub model: Option<String>,
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct ThemeRow {
    pub id: Uuid,
    pub label: String,
    pub centroid: Option<Vec<f32>>,
    pub membership_hash: Option<String>,
    pub last_visited_at: Option<DateTime<Utc>>,
    pub member_ids: Vec<Uuid>,
}

#[derive(Debug, Clone)]
pub struct LinkRow {
    pub src: Uuid,
    pub dst: Uuid,
    pub created_at: Option<DateTime<Utc>>,
    pub last_seen_at: Option<DateTime<Utc>>,
}

pub struct NewNote {
    pub vault_path: String,
    pub title: String,
    pub content_hash: String,
    pub substantive: bool,
    pub summary: Option<String>,
    pub tags: Vec<String>,
    pub embedding: Option<Vec<f32>>,
}

/// One theme to write, from clustering.
pub struct ThemeInput {
    pub label: String,
    pub centroid: Vec<f32>,
    pub membership_hash: String,
    pub member_ids: Vec<Uuid>,
    pub last_visited_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub id: Uuid,
    pub kind: String,
    pub payload: Value,
    pub attempts: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryRow {
    pub id: Uuid,
    pub title: String,
    pub vault_path: String,
    pub summary: Option<String>,
    pub tags: Vec<String>,
    pub substantive: bool,
    pub updated_at: Option<String>,
    pub link_count: i64,
    pub featured_issue_no: Option<i64>,
    pub featured_date: Option<String>,
    pub has_summary: bool,
    pub themes: Vec<(Uuid, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct AiCall<'a> {
    pub kind: &'a str,
    pub model: &'a str,
    pub ok: bool,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub cost_usd: Option<f64>,
    pub error: Option<String>,
}

// -------------------------------------------------------------------- db

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;")?;
        conn.execute_batch(SCHEMA)?;
        conn.execute("INSERT OR IGNORE INTO sync_state(id) VALUES (1)", [])?;
        Ok(Db { conn: Arc::new(Mutex::new(conn)) })
    }

    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- meta

    pub fn meta_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn().query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO meta(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---- MCP call log (newest 200 kept)

    pub fn record_mcp_call(&self, tool: &str, args: &str, ok: bool) -> Result<()> {
        let c = self.conn();
        c.execute(
            "INSERT INTO mcp_calls(at,tool,args,ok) VALUES (?1,?2,?3,?4)",
            params![Utc::now().to_rfc3339(), tool, args, ok],
        )?;
        c.execute("DELETE FROM mcp_calls WHERE id NOT IN (SELECT id FROM mcp_calls ORDER BY id DESC LIMIT 200)", [])?;
        Ok(())
    }

    /// (at, tool, args, ok), newest first.
    pub fn recent_mcp_calls(&self, limit: usize) -> Result<Vec<(String, String, String, bool)>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT at,tool,args,ok FROM mcp_calls ORDER BY id DESC LIMIT ?1")?;
        let v = st
            .query_map([limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    // ---- settings

    pub fn settings(&self) -> Result<Settings> {
        let c = self.conn();
        let s = c.query_row("SELECT * FROM settings WHERE id=1", [], |r| {
            Ok(Settings {
                vault_paths: json_col(r, "vault_paths")?,
                excluded_paths: json_col(r, "excluded_paths")?,
                profile_text: r.get("profile_text")?,
                cadence_days: r.get("cadence_days")?,
                delivery_time: r.get("delivery_time")?,
                timezone: r.get("timezone")?,
                reading_min: r.get("reading_min")?,
                notes_per_issue: r.get("notes_per_issue")?,
                provider: r.get("provider")?,
                ollama_endpoint: r.get("ollama_endpoint")?,
                embed_model: r.get("embed_model")?,
                summary_model: r.get("summary_model")?,
                writer_model: r.get("writer_model")?,
                writer_prompt: r.get("writer_prompt")?,
                note_expand_prompt: r.get("note_expand_prompt")?,
                note_expand_words: r.get("note_expand_words")?,
                sync_interval_minutes: r.get("sync_interval_minutes")?,
                openrouter_key: r.get("openrouter_key")?,
                ollama_key: r.get("ollama_key")?,
                model_timeout_seconds: r.get("model_timeout_seconds")?,
                editions_folder: r.get("editions_folder")?,
                monthly_budget_usd: r.get("monthly_budget_usd")?,
            })
        })?;
        Ok(s)
    }

    pub fn save_settings(&self, s: &Settings) -> Result<()> {
        self.conn().execute(
            "UPDATE settings SET vault_paths=?1, excluded_paths=?2, profile_text=?3, cadence_days=?4,
               delivery_time=?5, timezone=?6, reading_min=?7, notes_per_issue=?8, provider=?9,
               ollama_endpoint=?10, embed_model=?11, summary_model=?12, writer_model=?13,
               writer_prompt=?14, note_expand_prompt=?15, note_expand_words=?16,
               sync_interval_minutes=?17, openrouter_key=?18, ollama_key=?19,
               model_timeout_seconds=?20, editions_folder=?21, monthly_budget_usd=?22 WHERE id=1",
            params![
                serde_json::to_string(&s.vault_paths)?,
                serde_json::to_string(&s.excluded_paths)?,
                s.profile_text,
                s.cadence_days,
                s.delivery_time,
                s.timezone,
                s.reading_min,
                s.notes_per_issue,
                s.provider,
                s.ollama_endpoint,
                s.embed_model,
                s.summary_model,
                s.writer_model,
                s.writer_prompt,
                s.note_expand_prompt,
                s.note_expand_words,
                s.sync_interval_minutes,
                s.openrouter_key,
                s.ollama_key,
                s.model_timeout_seconds,
                s.editions_folder,
                s.monthly_budget_usd,
            ],
        )?;
        Ok(())
    }

    // ---- sync state

    pub fn set_sync_state(&self, scanned: i64, synced: i64, failed: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE sync_state SET scanned=?1, synced=?2, failed=?3, last_synced_at=?4 WHERE id=1",
            params![scanned, synced, failed, now_iso()],
        )?;
        Ok(())
    }

    /// (scanned, synced, failed, last_synced_at) — None until the first sync.
    pub fn sync_state(&self) -> Result<Option<(i64, i64, i64, String)>> {
        let row: (i64, i64, i64, Option<String>) = self.conn().query_row(
            "SELECT scanned, synced, failed, last_synced_at FROM sync_state WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        Ok(row.3.map(|t| (row.0, row.1, row.2, t)))
    }

    // ---- notes

    fn note_from_row(r: &Row) -> rusqlite::Result<Note> {
        let emb: Option<Vec<u8>> = r.get("embedding")?;
        let updated: Option<String> = r.get("updated_at")?;
        Ok(Note {
            id: uuid_col(r, "id")?,
            vault_path: r.get("vault_path")?,
            title: r.get("title")?,
            content_hash: r.get("content_hash")?,
            substantive: r.get::<_, i64>("substantive")? != 0,
            summary: r.get("summary")?,
            tags: json_col(r, "tags")?,
            embedding: emb.map(|b| blob_to_emb(&b)).filter(|v| !v.is_empty()),
            updated_at: updated.as_deref().and_then(parse_ts),
        })
    }

    pub fn note_by_path(&self, path: &str) -> Result<Option<(Note, bool)>> {
        let c = self.conn();
        Ok(c.query_row("SELECT *, active FROM notes WHERE vault_path=?1", [path], |r| {
            Ok((Self::note_from_row(r)?, r.get::<_, i64>("active")? != 0))
        })
        .optional()?)
    }

    pub fn note_by_id(&self, id: Uuid) -> Result<Option<Note>> {
        let c = self.conn();
        Ok(c.query_row("SELECT * FROM notes WHERE id=?1 AND active", [id.to_string()], Self::note_from_row)
            .optional()?)
    }

    /// Most recently updated active note with this title; falls back to a
    /// match that ignores `* _ \``, case and surrounding whitespace (editions
    /// reference notes by their cleaned title).
    pub fn note_by_title(&self, title: &str) -> Result<Option<Note>> {
        let c = self.conn();
        let exact = c
            .query_row(
                "SELECT * FROM notes WHERE title=?1 AND active ORDER BY updated_at DESC LIMIT 1",
                [title],
                Self::note_from_row,
            )
            .optional()?;
        if exact.is_some() {
            return Ok(exact);
        }
        let norm = |s: &str| s.replace(['*', '_', '`'], "").trim().to_lowercase();
        let want = norm(title);
        let mut st = c.prepare("SELECT * FROM notes WHERE active ORDER BY updated_at DESC")?;
        let rows = st.query_map([], Self::note_from_row)?;
        for n in rows.flatten() {
            if norm(&n.title) == want {
                return Ok(Some(n));
            }
        }
        Ok(None)
    }

    /// The note an edition (or an assistant) means by `reference`, which may
    /// not be its exact title: older editions used a note's first heading;
    /// the writer sometimes names a section heading inside a note, glues a
    /// section onto the title ("Lloyd's of London — The Syndicate Model"), or
    /// fixes a typo. Tried in order, comparing names without punctuation,
    /// emoji, a leading "the/a/an" or a trailing "(…)": title or file name,
    /// then a heading inside a note, each also for every part of a name split
    /// at a dash or colon; then a unique close spelling of the whole name.
    pub fn resolve_note(&self, reference: &str) -> Result<Option<Note>> {
        if let Some(n) = self.note_by_title(reference)? {
            return Ok(Some(n));
        }
        let wants = crate::vault::name_variants(reference);
        if wants.is_empty() {
            return Ok(None);
        }
        let notes: Vec<Note> = {
            let c = self.conn();
            let mut st = c.prepare("SELECT * FROM notes WHERE active ORDER BY updated_at DESC")?;
            let v = st.query_map([], Self::note_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
            v
        };
        let stem = |n: &Note| std::path::Path::new(&n.vault_path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let key = crate::vault::name_key;
        for w in &wants {
            if let Some(n) = notes.iter().find(|n| key(&n.title) == *w || key(&stem(n)) == *w) {
                return Ok(Some(n.clone()));
            }
        }
        // Part of a title or file name ("Broken Markets" for
        // "Stock Markets US - Broken Markets").
        let named: Vec<Vec<String>> = notes
            .iter()
            .map(|n| {
                let mut v = crate::vault::name_variants(&n.title);
                v.extend(crate::vault::name_variants(&stem(n)));
                v
            })
            .collect();
        for w in &wants {
            if let Some(i) = named.iter().position(|v| v.contains(w)) {
                return Ok(Some(notes[i].clone()));
            }
        }
        let heads: Vec<(usize, Vec<String>)> = notes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| std::fs::read(&n.vault_path).ok().map(|b| (i, b)))
            .map(|(i, b)| {
                let text = String::from_utf8_lossy(&b);
                let (_, body) = crate::vault::parse_frontmatter(&text);
                (i, crate::vault::headings(&body).iter().flat_map(|h| crate::vault::name_variants(h)).collect())
            })
            .collect();
        for w in &wants {
            if let Some((i, _)) = heads.iter().find(|(_, hs)| hs.contains(w)) {
                return Ok(Some(notes[*i].clone()));
            }
        }
        // Close spelling of the whole name: at most 1 edit per 8 characters
        // (min 1), and only when one note is clearly closest.
        let want = &wants[0];
        let limit = (want.chars().count() / 8).max(1);
        let mut best: Vec<(usize, &Note)> = notes
            .iter()
            .map(|n| (crate::vault::edit_distance(want, &key(&n.title)).min(crate::vault::edit_distance(want, &key(&stem(n)))), n))
            .filter(|(d, _)| *d <= limit)
            .collect();
        best.sort_by_key(|(d, _)| *d);
        Ok(match best.as_slice() {
            [(_, n)] => Some((*n).clone()),
            [(d1, n), (d2, _), ..] if d1 < d2 => Some((*n).clone()),
            _ => None,
        })
    }

    pub fn set_note_title(&self, id: Uuid, title: &str) -> Result<()> {
        self.conn().execute("UPDATE notes SET title=?2 WHERE id=?1", params![id.to_string(), title])?;
        Ok(())
    }

    /// Active, substantive notes (the ones the algorithms work with).
    pub fn active_notes(&self) -> Result<Vec<Note>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT * FROM notes WHERE active AND substantive ORDER BY vault_path")?;
        let v = st.query_map([], Self::note_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn upsert_note(&self, n: &NewNote) -> Result<Uuid> {
        let c = self.conn();
        Self::upsert_note_in(&c, n)
    }

    fn upsert_note_in(c: &Connection, n: &NewNote) -> Result<Uuid> {
        let existing: Option<String> =
            c.query_row("SELECT id FROM notes WHERE vault_path=?1", [&n.vault_path], |r| r.get(0)).optional()?;
        let now = now_iso();
        let emb = n.embedding.as_deref().map(emb_to_blob);
        let tags = serde_json::to_string(&n.tags)?;
        match existing {
            Some(id) => {
                c.execute(
                    "UPDATE notes SET title=?2, content_hash=?3, substantive=?4, summary=?5, tags=?6,
                       embedding=?7, active=1, updated_at=?8 WHERE id=?1",
                    params![id, n.title, n.content_hash, n.substantive as i64, n.summary, tags, emb, now],
                )?;
                Ok(Uuid::parse_str(&id)?)
            }
            None => {
                let id = Uuid::new_v4();
                c.execute(
                    "INSERT INTO notes(id, vault_path, title, content_hash, substantive, summary, tags,
                       embedding, active, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,1,?9,?9)",
                    params![id.to_string(), n.vault_path, n.title, n.content_hash, n.substantive as i64, n.summary, tags, emb, now],
                )?;
                Ok(id)
            }
        }
    }

    /// Mark notes whose files are gone as inactive. Returns how many.
    pub fn deactivate_missing(&self, seen: &HashSet<String>) -> Result<usize> {
        let c = self.conn();
        Self::deactivate_missing_in(&c, seen)
    }

    fn deactivate_missing_in(c: &Connection, seen: &HashSet<String>) -> Result<usize> {
        let mut st = c.prepare("SELECT id, vault_path FROM notes WHERE active")?;
        let gone: Vec<String> = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .flatten()
            .filter(|(_, p)| !seen.contains(p))
            .map(|(id, _)| id)
            .collect();
        for id in &gone {
            c.execute("UPDATE notes SET active=0 WHERE id=?1", [id])?;
        }
        Ok(gone.len())
    }

    /// Replace a note's outgoing links. Targets are vault paths; unknown ones are skipped.
    pub fn replace_links(&self, src: Uuid, dst_paths: &[String]) -> Result<()> {
        let c = self.conn();
        let now = now_iso();
        // Keep the original created_at of links that survive, so "you linked these
        // in 2024" reminders stay truthful.
        let mut st = c.prepare("SELECT dst_note_id, created_at FROM wikilinks WHERE src_note_id=?1")?;
        let old: HashMap<String, Option<String>> = st
            .query_map([src.to_string()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?
            .flatten()
            .collect();
        drop(st);
        c.execute("DELETE FROM wikilinks WHERE src_note_id=?1", [src.to_string()])?;
        for p in dst_paths {
            let dst: Option<String> =
                c.query_row("SELECT id FROM notes WHERE vault_path=?1", [p], |r| r.get(0)).optional()?;
            let Some(dst) = dst else { continue };
            if dst == src.to_string() {
                continue;
            }
            let created = old.get(&dst).cloned().flatten().unwrap_or_else(|| now.clone());
            c.execute(
                "INSERT OR IGNORE INTO wikilinks(src_note_id, dst_note_id, created_at, last_seen_at) VALUES (?1,?2,?3,?4)",
                params![src.to_string(), dst, created, now],
            )?;
        }
        Ok(())
    }

    pub fn links(&self) -> Result<Vec<LinkRow>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT w.src_note_id, w.dst_note_id, w.created_at, w.last_seen_at FROM wikilinks w
             JOIN notes s ON s.id = w.src_note_id JOIN notes d ON d.id = w.dst_note_id
             WHERE s.active AND d.active AND w.src_note_id <> w.dst_note_id",
        )?;
        let v = st
            .query_map([], |r| {
                Ok(LinkRow {
                    src: uuid_col(r, "src_note_id")?,
                    dst: uuid_col(r, "dst_note_id")?,
                    created_at: r.get::<_, Option<String>>("created_at")?.as_deref().and_then(parse_ts),
                    last_seen_at: r.get::<_, Option<String>>("last_seen_at")?.as_deref().and_then(parse_ts),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn note_links(&self, id: Uuid) -> Result<Vec<(Uuid, String)>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT DISTINCT n.id, n.title FROM wikilinks w
             JOIN notes n ON n.id = CASE WHEN w.src_note_id = ?1 THEN w.dst_note_id ELSE w.src_note_id END
             WHERE (w.src_note_id = ?1 OR w.dst_note_id = ?1) AND n.active AND n.id <> ?1
             ORDER BY n.title",
        )?;
        let v = st
            .query_map([id.to_string()], |r| Ok((uuid_col(r, "id")?, r.get::<_, String>("title")?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn touch_link_seen(&self, a: Uuid, b: Uuid, when: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE wikilinks SET last_seen_at=?3 WHERE (src_note_id=?1 AND dst_note_id=?2) OR (src_note_id=?2 AND dst_note_id=?1)",
            params![a.to_string(), b.to_string(), when],
        )?;
        Ok(())
    }

    /// Embedding dimension the stored vectors use (None before the first index).
    pub fn embed_dim(&self) -> Result<Option<usize>> {
        Ok(self.meta_get("embed_dim")?.and_then(|s| s.parse().ok()))
    }

    /// Record the embedding dimension. If it changed, every note must be
    /// re-embedded and the themes rebuilt (vectors of different models are not
    /// comparable). Returns true if it changed.
    pub fn ensure_embed_dim(&self, dim: usize) -> Result<bool> {
        let cur = self.embed_dim()?;
        if cur == Some(dim) {
            return Ok(false);
        }
        {
            let c = self.conn();
            if cur.is_some() {
                c.execute_batch(
                    "UPDATE issues SET theme_id=NULL; DELETE FROM note_themes; DELETE FROM themes;
                     UPDATE notes SET embedding=NULL, content_hash='';",
                )?;
            }
        }
        self.meta_set("embed_dim", &dim.to_string())?;
        Ok(cur.is_some())
    }

    // ---- library & graph

    pub fn library(&self) -> Result<Vec<LibraryRow>> {
        let c = self.conn();
        let mut themes: HashMap<String, Vec<(Uuid, String, f64)>> = HashMap::new();
        {
            let mut st = c.prepare(
                "SELECT nt.note_id, t.id, t.label, nt.weight FROM note_themes nt JOIN themes t ON t.id = nt.theme_id",
            )?;
            for r in st.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, uuid_col(r, "id")?, r.get::<_, String>(2)?, r.get::<_, f64>(3)?))
            })? {
                let (n, tid, label, w) = r?;
                themes.entry(n).or_default().push((tid, label, w));
            }
        }
        let mut st = c.prepare(
            "SELECT n.id, n.title, n.vault_path, n.summary, n.tags, n.substantive, n.updated_at,
               (SELECT count(*) FROM wikilinks w WHERE w.src_note_id = n.id OR w.dst_note_id = n.id) AS link_count,
               (SELECT i.issue_no FROM issue_notes ino JOIN issues i ON i.id = ino.issue_id
                  WHERE ino.note_id = n.id ORDER BY i.issue_date DESC, i.issue_no DESC LIMIT 1) AS featured_issue_no,
               (SELECT i.issue_date FROM issue_notes ino JOIN issues i ON i.id = ino.issue_id
                  WHERE ino.note_id = n.id ORDER BY i.issue_date DESC, i.issue_no DESC LIMIT 1) AS featured_date,
               EXISTS (SELECT 1 FROM note_expansions e WHERE e.note_id = n.id) AS has_summary
             FROM notes n WHERE n.active ORDER BY lower(n.title)",
        )?;
        let rows = st
            .query_map([], |r| {
                let id: String = r.get("id")?;
                Ok(LibraryRow {
                    id: Uuid::parse_str(&id).unwrap_or_default(),
                    title: r.get("title")?,
                    vault_path: r.get("vault_path")?,
                    summary: r.get("summary")?,
                    tags: json_col(r, "tags")?,
                    substantive: r.get::<_, i64>("substantive")? != 0,
                    updated_at: r.get("updated_at")?,
                    link_count: r.get("link_count")?,
                    featured_issue_no: r.get("featured_issue_no")?,
                    featured_date: r.get("featured_date")?,
                    has_summary: r.get::<_, i64>("has_summary")? != 0,
                    themes: {
                        let mut t = themes.get(&id).cloned().unwrap_or_default();
                        t.sort_by(|a, b| b.2.total_cmp(&a.2));
                        t.into_iter().map(|(i, l, _)| (i, l)).collect()
                    },
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Theme id, label and active-member count, ordered by label.
    pub fn theme_counts(&self) -> Result<Vec<(Uuid, String, i64)>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT t.id, t.label, (SELECT count(*) FROM note_themes nt JOIN notes n ON n.id = nt.note_id
                                     WHERE nt.theme_id = t.id AND n.active) AS cnt
             FROM themes t ORDER BY t.label",
        )?;
        let v = st
            .query_map([], |r| Ok((uuid_col(r, "id")?, r.get::<_, String>("label")?, r.get::<_, i64>("cnt")?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    // ---- themes

    pub fn themes(&self) -> Result<Vec<ThemeRow>> {
        let c = self.conn();
        let mut members: HashMap<String, Vec<Uuid>> = HashMap::new();
        {
            let mut st = c.prepare(
                "SELECT nt.theme_id, nt.note_id FROM note_themes nt JOIN notes n ON n.id = nt.note_id WHERE n.active",
            )?;
            for r in st.query_map([], |r| Ok((r.get::<_, String>(0)?, uuid_col(r, "note_id")?)))? {
                let (t, n) = r?;
                members.entry(t).or_default().push(n);
            }
        }
        let mut st = c.prepare("SELECT * FROM themes ORDER BY label")?;
        let v = st
            .query_map([], |r| {
                let id: String = r.get("id")?;
                let cen: Option<Vec<u8>> = r.get("centroid")?;
                Ok(ThemeRow {
                    id: Uuid::parse_str(&id).unwrap_or_default(),
                    label: r.get("label")?,
                    centroid: cen.map(|b| blob_to_emb(&b)),
                    membership_hash: r.get("membership_hash")?,
                    last_visited_at: r.get::<_, Option<String>>("last_visited_at")?.as_deref().and_then(parse_ts),
                    member_ids: members.remove(&id).unwrap_or_default(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn theme_count(&self) -> Result<i64> {
        Ok(self.conn().query_row("SELECT count(*) FROM themes", [], |r| r.get(0))?)
    }

    /// Swap in a new set of themes atomically. A name the reader gave a theme
    /// (in a review) sticks while its membership is unchanged.
    pub fn replace_themes(&self, themes: &[ThemeInput]) -> Result<()> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let overrides: HashMap<String, String> = {
            let mut st = tx.prepare("SELECT membership_hash, label_override FROM theme_feedback WHERE label_override IS NOT NULL")?;
            let m = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.flatten().collect();
            m
        };
        tx.execute_batch("UPDATE issues SET theme_id=NULL WHERE theme_id IS NOT NULL; DELETE FROM note_themes; DELETE FROM themes;")?;
        let now = now_iso();
        for t in themes {
            let id = Uuid::new_v4().to_string();
            let label = overrides.get(&t.membership_hash).cloned().unwrap_or_else(|| t.label.clone());
            tx.execute(
                "INSERT INTO themes(id, label, centroid, membership_hash, last_visited_at, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
                params![id, label, emb_to_blob(&t.centroid), t.membership_hash, t.last_visited_at.map(|d| d.to_rfc3339()), now],
            )?;
            for m in &t.member_ids {
                tx.execute(
                    "INSERT OR IGNORE INTO note_themes(note_id, theme_id, weight) VALUES (?1,?2,1.0)",
                    params![m.to_string(), id],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn touch_theme_visited(&self, id: Uuid, when: &str) -> Result<()> {
        self.conn().execute("UPDATE themes SET last_visited_at=?2 WHERE id=?1", params![id.to_string(), when])?;
        Ok(())
    }

    /// Apply a full, already-computed re-index in one transaction, so a cancel
    /// or crash before this point leaves the old data serving.
    pub fn swap_reindex(&self, staged: &[NewNote], seen: &HashSet<String>) -> Result<HashMap<String, Uuid>> {
        let mut c = self.conn();
        let tx = c.transaction()?;
        let mut ids = HashMap::new();
        for n in staged {
            let id = Self::upsert_note_in(&tx, n)?;
            ids.insert(n.vault_path.clone(), id);
        }
        Self::deactivate_missing_in(&tx, seen)?;
        tx.commit()?;
        Ok(ids)
    }

    // ---- issues

    fn issue_from_row(r: &Row) -> rusqlite::Result<IssueRow> {
        let content: String = r.get("content")?;
        let payload: Option<String> = r.get("payload")?;
        let date: String = r.get("issue_date")?;
        let theme: Option<String> = r.get("theme_id")?;
        Ok(IssueRow {
            id: uuid_col(r, "id")?,
            issue_no: r.get::<_, Option<i64>>("issue_no")?.unwrap_or(0),
            issue_date: NaiveDate::parse_from_str(&date, "%Y-%m-%d").unwrap_or_default(),
            theme_id: theme.and_then(|t| Uuid::parse_str(&t).ok()),
            theme_label: r.get("theme_label")?,
            reading_min: r.get("reading_min")?,
            word_target: r.get("word_target")?,
            content: serde_json::from_str(&content).unwrap_or(Value::Null),
            payload: payload.and_then(|p| serde_json::from_str(&p).ok()),
            reasons: json_col(r, "reasons")?,
            model: r.get("model")?,
            active: r.get::<_, i64>("active")? != 0,
            favorite: r.get::<_, i64>("favorite")? != 0,
            cost_usd: r.get("cost_usd")?,
            created_at: r.get("created_at")?,
        })
    }

    pub fn next_issue_no(&self) -> Result<i64> {
        Ok(self.conn().query_row("SELECT COALESCE(MAX(issue_no),0)+1 FROM issues", [], |r| r.get(0))?)
    }

    pub fn insert_issue(&self, n: &NewIssue) -> Result<IssueRow> {
        let id = Uuid::new_v4();
        {
            let c = self.conn();
            c.execute(
                "INSERT INTO issues(id, issue_no, issue_date, theme_id, theme_label, reading_min, word_target,
                   content, payload, reasons, model, cost_usd, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                params![
                    id.to_string(),
                    n.issue_no,
                    n.issue_date.format("%Y-%m-%d").to_string(),
                    n.theme_id.map(|t| t.to_string()),
                    n.theme_label,
                    n.reading_min,
                    n.word_target,
                    n.content.to_string(),
                    n.payload.as_ref().map(|p| p.to_string()),
                    serde_json::to_string(&n.reasons)?,
                    n.model,
                    n.cost_usd,
                    now_iso()
                ],
            )?;
        }
        self.issue(id)?.context("issue vanished after insert")
    }

    pub fn issue(&self, id: Uuid) -> Result<Option<IssueRow>> {
        let c = self.conn();
        Ok(c.query_row("SELECT * FROM issues WHERE id=?1", [id.to_string()], Self::issue_from_row).optional()?)
    }

    pub fn latest_issue(&self) -> Result<Option<IssueRow>> {
        let c = self.conn();
        Ok(c.query_row("SELECT * FROM issues ORDER BY issue_date DESC, created_at DESC LIMIT 1", [], Self::issue_from_row)
            .optional()?)
    }

    pub fn list_issues(&self) -> Result<Vec<IssueRow>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT * FROM issues ORDER BY issue_date DESC, created_at DESC")?;
        let v = st.query_map([], Self::issue_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn set_issue_flags(&self, id: Uuid, active: Option<bool>, favorite: Option<bool>) -> Result<Option<IssueRow>> {
        {
            let c = self.conn();
            if let Some(a) = active {
                c.execute("UPDATE issues SET active=?2 WHERE id=?1", params![id.to_string(), a as i64])?;
            }
            if let Some(f) = favorite {
                c.execute("UPDATE issues SET favorite=?2 WHERE id=?1", params![id.to_string(), f as i64])?;
            }
        }
        self.issue(id)
    }

    pub fn record_issue_notes(&self, issue: Uuid, rows: &[(Uuid, String, Option<String>)]) -> Result<()> {
        let c = self.conn();
        for (note, role, angle) in rows {
            c.execute(
                "INSERT OR IGNORE INTO issue_notes(issue_id, note_id, role, theme_angle) VALUES (?1,?2,?3,?4)",
                params![issue.to_string(), note.to_string(), role, angle],
            )?;
        }
        Ok(())
    }

    /// Every note's appearances: note → list of (issue_date, role), newest first.
    pub fn appearances(&self) -> Result<HashMap<Uuid, Vec<(NaiveDate, String)>>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT ino.note_id, i.issue_date, ino.role FROM issue_notes ino JOIN issues i ON i.id = ino.issue_id
             ORDER BY i.issue_date DESC",
        )?;
        let mut m: HashMap<Uuid, Vec<(NaiveDate, String)>> = HashMap::new();
        for r in st.query_map([], |r| Ok((uuid_col(r, "note_id")?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))? {
            let (n, d, role) = r?;
            if let Ok(d) = NaiveDate::parse_from_str(&d, "%Y-%m-%d") {
                m.entry(n).or_default().push((d, role));
            }
        }
        Ok(m)
    }

    // ---- expansions

    pub fn expansion(&self, note: Uuid) -> Result<Option<ExpansionRow>> {
        let c = self.conn();
        Ok(c.query_row(
            "SELECT content_hash, model, words, prompt_hash, text, created_at FROM note_expansions WHERE note_id=?1",
            [note.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?)
    }

    pub fn save_expansion(&self, note: Uuid, content_hash: &str, model: &str, words: i64, prompt_hash: &str, text: &str) -> Result<String> {
        let now = now_iso();
        self.conn().execute(
            "INSERT INTO note_expansions(note_id, content_hash, model, words, prompt_hash, text, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(note_id) DO UPDATE SET content_hash=excluded.content_hash, model=excluded.model,
               words=excluded.words, prompt_hash=excluded.prompt_hash, text=excluded.text, created_at=excluded.created_at",
            params![note.to_string(), content_hash, model, words, prompt_hash, text, now],
        )?;
        Ok(now)
    }

    // ---- reviews & feedback

    pub fn review(&self, issue: Uuid) -> Result<Option<Value>> {
        let c = self.conn();
        Ok(c.query_row("SELECT * FROM issue_reviews WHERE issue_id=?1", [issue.to_string()], |r| {
            Ok(json!({
                "rating": r.get::<_, Option<i64>>("rating")?,
                "theme_verdict": r.get::<_, Option<String>>("theme_verdict")?,
                "theme_rename": r.get::<_, Option<String>>("theme_rename")?,
                "sections": json_col::<Value>(r, "sections")?,
                "connections": json_col::<Value>(r, "connections")?,
                "note": r.get::<_, Option<String>>("note")?,
                "updated_at": r.get::<_, String>("updated_at")?,
            }))
        })
        .optional()?)
    }

    /// Save a review and the feedback it leaves behind: verdicts on note pairs
    /// (by note id) and on the theme (by its membership), plus a rename.
    pub fn save_review(&self, issue: &IssueRow, review: &Value) -> Result<Value> {
        // Resolve titles before taking the write lock.
        let mut pairs = Vec::new();
        for c in review["connections"].as_array().cloned().unwrap_or_default() {
            let Some(verdict) = c["verdict"].as_str() else { continue };
            let a = self.note_by_title(c["a"].as_str().unwrap_or(""))?;
            let b = self.note_by_title(c["b"].as_str().unwrap_or(""))?;
            if let (Some(a), Some(b)) = (a, b) {
                if a.id != b.id {
                    let (x, y) = if a.id.to_string() < b.id.to_string() { (a.id, b.id) } else { (b.id, a.id) };
                    pairs.push((x, y, verdict.to_string()));
                }
            }
        }
        let now = now_iso();
        {
            let mut c = self.conn();
            let tx = c.transaction()?;
            tx.execute(
                "INSERT INTO issue_reviews(issue_id, rating, theme_verdict, theme_rename, sections, connections, note, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
                 ON CONFLICT(issue_id) DO UPDATE SET rating=excluded.rating, theme_verdict=excluded.theme_verdict,
                   theme_rename=excluded.theme_rename, sections=excluded.sections, connections=excluded.connections,
                   note=excluded.note, updated_at=excluded.updated_at",
                params![
                    issue.id.to_string(),
                    review["rating"].as_i64(),
                    review["theme_verdict"].as_str(),
                    review["theme_rename"].as_str(),
                    review.get("sections").cloned().unwrap_or(json!({})).to_string(),
                    review.get("connections").cloned().unwrap_or(json!([])).to_string(),
                    review["note"].as_str(),
                    now
                ],
            )?;
            for (a, b, v) in &pairs {
                tx.execute(
                    "INSERT INTO pair_feedback(note_a, note_b, verdict, updated_at) VALUES (?1,?2,?3,?4)
                     ON CONFLICT(note_a, note_b) DO UPDATE SET verdict=excluded.verdict, updated_at=excluded.updated_at",
                    params![a.to_string(), b.to_string(), v, now],
                )?;
            }
            let verdict = review["theme_verdict"].as_str();
            let rename = review["theme_rename"].as_str().map(str::trim).filter(|s| !s.is_empty());
            if let (Some(theme), true) = (issue.theme_id, verdict.is_some() || rename.is_some()) {
                let hash: Option<Option<String>> = tx
                    .query_row("SELECT membership_hash FROM themes WHERE id=?1", [theme.to_string()], |r| r.get(0))
                    .optional()?;
                if let Some(Some(hash)) = hash {
                    tx.execute(
                        "INSERT INTO theme_feedback(membership_hash, verdict, label_override, updated_at) VALUES (?1,?2,?3,?4)
                         ON CONFLICT(membership_hash) DO UPDATE SET verdict=excluded.verdict,
                           label_override=COALESCE(excluded.label_override, theme_feedback.label_override),
                           updated_at=excluded.updated_at",
                        params![hash, verdict, rename, now],
                    )?;
                    if let Some(rn) = rename {
                        tx.execute("UPDATE themes SET label=?2 WHERE id=?1", params![theme.to_string(), rn])?;
                    }
                }
            }
            tx.commit()?;
        }
        self.review(issue.id)?.context("review vanished after save")
    }

    pub fn review_ratings(&self) -> Result<HashMap<Uuid, i64>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT issue_id, rating FROM issue_reviews WHERE rating IS NOT NULL")?;
        let m = st
            .query_map([], |r| Ok((uuid_col(r, "issue_id")?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(m)
    }

    /// Theme verdicts by membership hash.
    pub fn theme_verdicts(&self) -> Result<HashMap<String, String>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT membership_hash, verdict FROM theme_feedback WHERE verdict IS NOT NULL")?;
        let m = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<HashMap<_, _>>>()?;
        Ok(m)
    }

    /// Pairs the reader said don't belong together (or already knew).
    pub fn blocked_pairs(&self) -> Result<HashSet<(Uuid, Uuid)>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT note_a, note_b FROM pair_feedback WHERE verdict IN ('not_really','knew_it')")?;
        let mut s = HashSet::new();
        for r in st.query_map([], |r| Ok((uuid_col(r, "note_a")?, uuid_col(r, "note_b")?)))? {
            let (a, b) = r?;
            s.insert(ordered(a, b));
        }
        Ok(s)
    }

    /// What the writer is told about past reviews (None until there is one).
    pub fn reader_feedback(&self, last: i64) -> Result<Option<Value>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT rating, sections, note FROM issue_reviews ORDER BY updated_at DESC LIMIT ?1")?;
        let rows: Vec<(Option<i64>, Value, Option<String>)> = st
            .query_map([last], |r| Ok((r.get(0)?, json_col::<Value>(r, "sections")?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if rows.is_empty() {
            return Ok(None);
        }
        let mut net: BTreeMap<String, i64> = BTreeMap::new();
        for (_, sections, _) in &rows {
            if let Some(m) = sections.as_object() {
                for (k, v) in m {
                    let d = v.as_i64().unwrap_or(0).signum();
                    *net.entry(k.clone()).or_default() += d;
                }
            }
        }
        let ratings: Vec<i64> = rows.iter().filter_map(|r| r.0).collect();
        let notes: Vec<String> = rows
            .iter()
            .filter_map(|r| r.2.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(300).collect()))
            .take(3)
            .collect();
        let more: Vec<&String> = net.iter().filter(|(_, v)| **v > 0).map(|(k, _)| k).collect();
        let less: Vec<&String> = net.iter().filter(|(_, v)| **v < 0).map(|(k, _)| k).collect();
        let mut fb = json!({"more_of": more, "less_of": less, "editor_notes": notes});
        if !ratings.is_empty() {
            let avg = ratings.iter().sum::<i64>() as f64 / ratings.len() as f64;
            fb["avg_rating"] = json!((avg * 10.0).round() / 10.0);
        }
        let empty = more.is_empty() && less.is_empty() && notes.is_empty() && ratings.is_empty();
        Ok(if empty { None } else { Some(fb) })
    }

    // ---- jobs

    pub fn enqueue(&self, kind: &str, payload: &Value) -> Result<Uuid> {
        let id = Uuid::new_v4();
        let now = now_iso();
        self.conn().execute(
            "INSERT INTO jobs(id, type, payload, run_after, created_at) VALUES (?1,?2,?3,?4,?4)",
            params![id.to_string(), kind, payload.to_string(), now],
        )?;
        Ok(id)
    }

    /// Enqueue unless a job of this type is already waiting (coalesces the
    /// periodic sync and the cluster it chains). A running job doesn't block.
    pub fn enqueue_if_absent(&self, kind: &str, payload: &Value) -> Result<bool> {
        let waiting: i64 =
            self.conn().query_row("SELECT count(*) FROM jobs WHERE type=?1 AND status='queued'", [kind], |r| r.get(0))?;
        if waiting > 0 {
            return Ok(false);
        }
        self.enqueue(kind, payload)?;
        Ok(true)
    }

    pub fn claim_job(&self) -> Result<Option<Job>> {
        let c = self.conn();
        let job = c
            .query_row(
                "SELECT id, type, payload, attempts FROM jobs WHERE status='queued' AND run_after <= ?1 ORDER BY run_after LIMIT 1",
                [now_iso()],
                |r| {
                    let p: String = r.get(2)?;
                    Ok(Job {
                        id: uuid_col(r, "id")?,
                        kind: r.get(1)?,
                        payload: serde_json::from_str(&p).unwrap_or(json!({})),
                        attempts: r.get::<_, i64>(3)? + 1,
                    })
                },
            )
            .optional()?;
        if let Some(j) = &job {
            c.execute("UPDATE jobs SET status='running', attempts=attempts+1 WHERE id=?1", [j.id.to_string()])?;
        }
        Ok(job)
    }

    pub fn active_job_types(&self) -> Result<Vec<String>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT DISTINCT type FROM jobs WHERE status IN ('queued','running') ORDER BY type")?;
        let v = st.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(v)
    }

    /// Drop waiting jobs of a type and flag running ones to stop.
    pub fn cancel_jobs(&self, kind: &str) -> Result<usize> {
        let c = self.conn();
        let d = c.execute("DELETE FROM jobs WHERE type=?1 AND status='queued'", [kind])?;
        let u = c.execute("UPDATE jobs SET status='cancelled', finished_at=?2 WHERE type=?1 AND status='running'", params![kind, now_iso()])?;
        Ok(d + u)
    }

    pub fn is_cancelled(&self, id: Uuid) -> Result<bool> {
        let s: Option<String> =
            self.conn().query_row("SELECT status FROM jobs WHERE id=?1", [id.to_string()], |r| r.get(0)).optional()?;
        Ok(s.as_deref() == Some("cancelled"))
    }

    pub fn complete_job(&self, id: Uuid) -> Result<()> {
        self.conn().execute(
            "UPDATE jobs SET status='done', finished_at=?2 WHERE id=?1 AND status='running'",
            params![id.to_string(), now_iso()],
        )?;
        Ok(())
    }

    /// Retry after `retry_in_secs`, or give up (None) — recording the error.
    pub fn fail_job(&self, id: Uuid, retry_in_secs: Option<i64>, error: &str) -> Result<()> {
        let c = self.conn();
        match retry_in_secs {
            None => c.execute(
                "UPDATE jobs SET status='failed', error=?2, finished_at=?3 WHERE id=?1 AND status='running'",
                params![id.to_string(), error, now_iso()],
            )?,
            Some(s) => {
                let when = (Utc::now() + chrono::Duration::seconds(s)).to_rfc3339();
                c.execute(
                    "UPDATE jobs SET status='queued', run_after=?2, error=?3 WHERE id=?1 AND status='running'",
                    params![id.to_string(), when, error],
                )?
            }
        };
        Ok(())
    }

    /// Jobs left 'running' by a crash/kill go back in the queue.
    pub fn reclaim_stale_jobs(&self) -> Result<usize> {
        Ok(self.conn().execute("UPDATE jobs SET status='queued' WHERE status='running'", [])?)
    }

    /// Keep the jobs table small: finished jobs older than a week go.
    pub fn prune_jobs(&self) -> Result<()> {
        let cutoff = (Utc::now() - chrono::Duration::days(7)).to_rfc3339();
        self.conn().execute(
            "DELETE FROM jobs WHERE status IN ('done','failed','cancelled') AND COALESCE(finished_at, created_at) < ?1",
            [cutoff],
        )?;
        Ok(())
    }

    /// Most recent finished jobs of a type: (status, error, finished_at).
    pub fn recent_jobs(&self, kind: &str, limit: i64) -> Result<Vec<JobOutcome>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT status, error, finished_at FROM jobs WHERE type=?1 AND status IN ('done','failed')
             ORDER BY COALESCE(finished_at, created_at) DESC LIMIT ?2",
        )?;
        let v = st.query_map(params![kind, limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    // ---- AI calls (health & spend)

    pub fn record_ai_call(&self, call: &AiCall) -> Result<()> {
        self.conn().execute(
            "INSERT INTO ai_calls(at, kind, model, ok, prompt_tokens, completion_tokens, cost_usd, error)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                now_iso(),
                call.kind,
                call.model,
                call.ok as i64,
                call.prompt_tokens,
                call.completion_tokens,
                call.cost_usd,
                call.error.as_deref().map(|e| e.chars().take(500).collect::<String>())
            ],
        )?;
        Ok(())
    }

    /// Total cost of AI calls since `since` (RFC 3339).
    pub fn spend_since(&self, since: &str) -> Result<f64> {
        Ok(self
            .conn()
            .query_row("SELECT COALESCE(SUM(cost_usd), 0) FROM ai_calls WHERE at >= ?1", [since], |r| r.get(0))?)
    }

    /// The latest calls, newest first: (at, kind, model, ok, error).
    pub fn recent_ai_calls(&self, limit: i64) -> Result<Vec<AiCallRow>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT at, kind, model, ok, error FROM ai_calls ORDER BY id DESC LIMIT ?1")?;
        let v = st
            .query_map([limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0, r.get(4)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(v)
    }

    pub fn prune_ai_calls(&self) -> Result<()> {
        let cutoff = (Utc::now() - chrono::Duration::days(400)).to_rfc3339();
        self.conn().execute("DELETE FROM ai_calls WHERE at < ?1", [cutoff])?;
        Ok(())
    }
}

/// A saved long summary: (content_hash, model, words, prompt_hash, text, created_at).
pub type ExpansionRow = (String, String, i64, String, String, String);
/// A finished job: (status, error, finished_at).
pub type JobOutcome = (String, Option<String>, Option<String>);
/// A logged AI call: (at, kind, model, ok, error).
pub type AiCallRow = (String, String, String, bool, Option<String>);

pub fn ordered(a: Uuid, b: Uuid) -> (Uuid, Uuid) {
    if a.to_string() <= b.to_string() {
        (a, b)
    } else {
        (b, a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_and_defaults() {
        let db = Db::open_in_memory().unwrap();
        let mut s = db.settings().unwrap();
        assert_eq!(s, Settings::default());
        s.vault_paths = vec!["/v".into()];
        s.model_timeout_seconds = Some(300);
        s.editions_folder = Some("Againpage".into());
        db.save_settings(&s).unwrap();
        assert_eq!(db.settings().unwrap(), s);
        assert_eq!(s.effective_excludes(), vec!["Againpage".to_string()]);
    }

    #[test]
    fn notes_upsert_links_and_deactivate() {
        let db = Db::open_in_memory().unwrap();
        let mk = |p: &str, t: &str| NewNote {
            vault_path: p.into(),
            title: t.into(),
            content_hash: "h".into(),
            substantive: true,
            summary: Some("s".into()),
            tags: vec!["x".into()],
            embedding: Some(vec![1.0, 0.0]),
        };
        let a = db.upsert_note(&mk("/v/a.md", "**A**")).unwrap();
        let b = db.upsert_note(&mk("/v/b.md", "B")).unwrap();
        assert_eq!(db.upsert_note(&mk("/v/a.md", "**A**")).unwrap(), a, "same path keeps its id");
        db.replace_links(a, &["/v/b.md".into(), "/v/missing.md".into()]).unwrap();
        assert_eq!(db.note_links(b).unwrap(), vec![(a, "**A**".to_string())]);
        assert_eq!(db.note_by_title("a").unwrap().unwrap().id, a, "format-insensitive title match");
        assert_eq!(db.active_notes().unwrap()[0].embedding, Some(vec![1.0, 0.0]));
        let seen: HashSet<String> = ["/v/a.md".to_string()].into();
        assert_eq!(db.deactivate_missing(&seen).unwrap(), 1);
        assert!(db.note_by_id(b).unwrap().is_none());
    }

    #[test]
    fn jobs_lifecycle() {
        let db = Db::open_in_memory().unwrap();
        db.enqueue("ingest", &json!({})).unwrap();
        assert!(!db.enqueue_if_absent("ingest", &json!({})).unwrap(), "coalesced");
        let j = db.claim_job().unwrap().unwrap();
        assert_eq!(j.attempts, 1);
        assert!(db.enqueue_if_absent("ingest", &json!({})).unwrap(), "a running job doesn't block");
        assert_eq!(db.active_job_types().unwrap(), vec!["ingest"]);
        assert_eq!(db.cancel_jobs("ingest").unwrap(), 2);
        assert!(db.is_cancelled(j.id).unwrap());
        db.complete_job(j.id).unwrap();
        assert!(db.is_cancelled(j.id).unwrap(), "a cancelled job stays cancelled");
        assert!(db.active_job_types().unwrap().is_empty());
    }

    #[test]
    fn embed_dim_change_clears_derived_data() {
        let db = Db::open_in_memory().unwrap();
        assert!(!db.ensure_embed_dim(768).unwrap(), "first dimension is not a change");
        assert!(!db.ensure_embed_dim(768).unwrap());
        assert!(db.ensure_embed_dim(4096).unwrap());
        assert_eq!(db.embed_dim().unwrap(), Some(4096));
    }

    #[test]
    fn reader_feedback_aggregates() {
        let db = Db::open_in_memory().unwrap();
        assert!(db.reader_feedback(10).unwrap().is_none());
        let issue = db
            .insert_issue(&NewIssue {
                issue_no: 1,
                issue_date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
                theme_id: None,
                theme_label: Some("T".into()),
                reading_min: 5,
                word_target: 1100,
                content: json!({}),
                payload: None,
                reasons: vec![],
                model: None,
                cost_usd: None,
            })
            .unwrap();
        db.save_review(&issue, &json!({"rating": 4, "sections": {"lead": 1, "questions": -1}, "connections": [], "note": " more maps "}))
            .unwrap();
        let fb = db.reader_feedback(10).unwrap().unwrap();
        assert_eq!(fb["more_of"], json!(["lead"]));
        assert_eq!(fb["less_of"], json!(["questions"]));
        assert_eq!(fb["editor_notes"], json!(["more maps"]));
        assert_eq!(fb["avg_rating"], json!(4.0));
        assert_eq!(db.review_ratings().unwrap()[&issue.id], 4);
    }

    #[test]
    fn resolves_the_names_editions_actually_use() {
        let dir = std::env::temp_dir().join(format!("againpage-resolve-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open_in_memory().unwrap();
        let add = |file: &str, title: &str, body: &str| {
            let p = dir.join(file);
            std::fs::write(&p, body).unwrap();
            db.upsert_note(&NewNote {
                vault_path: p.display().to_string(), title: title.into(), content_hash: "h".into(),
                substantive: true, summary: Some("s".into()), tags: vec![], embedding: None,
            })
            .unwrap();
        };
        add("Private Empire.md", "Private Empire", "# PART A — The Book (ExxonMobil)\ntext\n# PART B — Lessons\n");
        add("Venture Philanthrophy.md", "Venture Philanthrophy", "body");
        add("Mead Making.md", "Mead Making", "# LEVEL 101 — The Foundations\n## LEVEL 201 — Measurement, Fermentation Control & Nutrition\n");
        let t = |r: &str| db.resolve_note(r).unwrap().map(|n| n.title);
        assert_eq!(t("Private Empire").as_deref(), Some("Private Empire"));
        assert_eq!(t("PART A — The Book (ExxonMobil)").as_deref(), Some("Private Empire"), "a section heading");
        assert_eq!(t("LEVEL 101 — The Foundations").as_deref(), Some("Mead Making"), "the old first-heading title");
        assert_eq!(t("level 201 — measurement, fermentation control & nutrition").as_deref(), Some("Mead Making"));
        assert_eq!(t("Venture Philanthropy").as_deref(), Some("Venture Philanthrophy"), "a corrected typo");
        assert_eq!(t("Private Empire — PART B — Lessons").as_deref(), Some("Private Empire"), "title glued to a section");
        assert_eq!(t("The Book (ExxonMobil)").as_deref(), Some("Private Empire"), "half of a heading");
        assert_eq!(t("⏳ LEVEL 101 — The Foundations (Mead)").as_deref(), Some("Mead Making"), "emoji and a different (…)");
        add("Stock Markets US - Broken Markets.md", "Stock Markets US - Broken Markets", "body");
        assert_eq!(t("Broken Markets").as_deref(), Some("Stock Markets US - Broken Markets"), "part of a file name");
        assert_eq!(t("Private Empire → Venture Philanthrophy").as_deref(), Some("Private Empire"), "arrow-joined names");
        assert_eq!(t("Something else entirely"), None);
        assert_eq!(t(""), None);
        std::fs::remove_dir_all(&dir).ok();
    }
}
