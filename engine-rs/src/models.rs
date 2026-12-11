//! Shapes shared across the engine. The `IssueContent` family is exactly what
//! the reader renders, so field names and optionality match the reader's
//! `types/issue.ts` (and the old Python engine) one for one.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Connection {
    pub flavor: String, // discovery | reminder
    pub a: String,
    pub b: String,
    pub overlap: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StandaloneSummary {
    pub note: String,
    pub source: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Question {
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Wildcard {
    pub bridge: String,
    pub trivia: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Forgotten {
    pub note: String,
    pub nudge: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IssueContent {
    pub title: String,
    pub dek: String,
    pub standfirst: String,
    pub sources: Vec<String>,
    pub lead: String,
    #[serde(default)]
    pub connections: Vec<Connection>,
    #[serde(default)]
    pub standalone_summaries: Vec<StandaloneSummary>,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub apply: Vec<String>,
    #[serde(default)]
    pub wildcard: Option<Wildcard>,
    #[serde(default)]
    pub forgotten: Option<Forgotten>,
}

/// What the summary model returns for one note.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NoteDigest {
    pub substantive: bool,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderHealth {
    pub ok: bool,
    pub reachable: bool,
    pub models: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    pub detail: String,
}

/// One active note as the algorithms see it.
#[derive(Debug, Clone)]
pub struct Note {
    pub id: Uuid,
    pub vault_path: String,
    pub title: String,
    pub content_hash: String,
    pub substantive: bool,
    pub summary: Option<String>,
    pub tags: Vec<String>,
    pub embedding: Option<Vec<f32>>,
    pub updated_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// Why a note made it into an edition — shown under the note in the reader.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Reason {
    pub title: String,
    pub role: String, // anchor | fresh | connection | wildcard | forgotten
    pub why: String,
}
