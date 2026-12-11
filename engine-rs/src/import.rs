//! One-off import from the Python engine's Postgres database.
//!
//! Export on the old server with `scripts/export-postgres.sql` (one JSON
//! document), then `againpage-server import export.json`. Notes keep their
//! ids, so editions, reviews, saved summaries and seen-history carry over.
//! Themes are not imported: they're rebuilt with the new clustering.

use anyhow::{anyhow, Context, Result};
use rusqlite::params;
use serde_json::Value;

use crate::db::{emb_to_blob, now_iso, Db, Settings};

fn s(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

fn arr<'a>(root: &'a Value, k: &str) -> &'a [Value] {
    root.get(k).and_then(|v| v.as_array()).map(|v| v.as_slice()).unwrap_or(&[])
}

/// pgvector's text form "[0.1,0.2]" (or a JSON array) → f32s.
fn parse_vec(v: &Value) -> Option<Vec<f32>> {
    match v {
        Value::Array(a) => Some(a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect()),
        Value::String(t) => {
            let t = t.trim().trim_start_matches('[').trim_end_matches(']');
            if t.is_empty() {
                return None;
            }
            t.split(',').map(|x| x.trim().parse::<f32>().ok()).collect()
        }
        _ => None,
    }
}

/// Postgres timestamps → RFC 3339 (row_to_json already gives ISO 8601).
fn ts(v: &Value) -> Option<String> {
    let t = v.as_str()?;
    chrono::DateTime::parse_from_rfc3339(t)
        .or_else(|_| chrono::DateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S%.f%#z"))
        .ok()
        .map(|d| d.with_timezone(&chrono::Utc).to_rfc3339())
}

#[derive(Debug, Default)]
pub struct ImportReport {
    pub notes: usize,
    pub links: usize,
    pub issues: usize,
    pub reviews: usize,
    pub expansions: usize,
}

pub fn import(db: &Db, export: &Value) -> Result<ImportReport> {
    let mut rep = ImportReport::default();
    // Settings: take the stored values; keys are kept (the user entered them).
    if let Some(row) = arr(export, "settings").first() {
        let d = Settings::default();
        let st = Settings {
            vault_paths: serde_json::from_value(row["vault_paths"].clone()).unwrap_or_default(),
            excluded_paths: serde_json::from_value(row["excluded_paths"].clone()).unwrap_or_default(),
            profile_text: s(&row["profile_text"]),
            cadence_days: row["cadence_days"].as_i64().unwrap_or(d.cadence_days),
            delivery_time: row["delivery_time"].as_str().map(|t| t.chars().take(5).collect()).unwrap_or(d.delivery_time),
            timezone: s(&row["timezone"]).unwrap_or(d.timezone),
            reading_min: row["reading_min"].as_i64().unwrap_or(d.reading_min),
            notes_per_issue: row["notes_per_issue"].as_i64().unwrap_or(d.notes_per_issue),
            provider: s(&row["provider"]).unwrap_or(d.provider),
            ollama_endpoint: s(&row["ollama_endpoint"]).unwrap_or(d.ollama_endpoint),
            embed_model: s(&row["embed_model"]),
            summary_model: s(&row["summary_model"]),
            writer_model: s(&row["writer_model"]),
            writer_prompt: s(&row["writer_prompt"]),
            note_expand_prompt: s(&row["note_expand_prompt"]),
            note_expand_words: row["note_expand_words"].as_i64().unwrap_or(d.note_expand_words),
            sync_interval_minutes: row["sync_interval_minutes"].as_i64().unwrap_or(d.sync_interval_minutes),
            openrouter_key: s(&row["openrouter_key"]),
            ollama_key: s(&row["ollama_key"]),
            model_timeout_seconds: row["model_timeout_seconds"].as_i64(),
            editions_folder: None,
            monthly_budget_usd: None,
        };
        db.save_settings(&st)?;
    }

    let mut dim = None;
    let mut c = db.conn();
    let tx = c.transaction()?;
    tx.execute_batch(
        "DELETE FROM issue_reviews; DELETE FROM pair_feedback; DELETE FROM theme_feedback; DELETE FROM note_expansions;
         DELETE FROM issue_notes; DELETE FROM issues; DELETE FROM wikilinks; DELETE FROM note_themes; DELETE FROM themes;
         DELETE FROM notes; DELETE FROM jobs;",
    )?;
    for n in arr(export, "notes") {
        let emb = parse_vec(&n["embedding"]);
        if let Some(e) = &emb {
            dim.get_or_insert(e.len());
        }
        tx.execute(
            "INSERT INTO notes(id, vault_path, title, content_hash, substantive, summary, tags, embedding, active, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                s(&n["id"]).context("note without id")?,
                s(&n["vault_path"]),
                s(&n["title"]),
                s(&n["content_hash"]).unwrap_or_default(),
                n["substantive"].as_bool().unwrap_or(true) as i64,
                s(&n["summary"]),
                n["tags"].to_string(),
                emb.as_deref().map(emb_to_blob),
                n["active"].as_bool().unwrap_or(true) as i64,
                ts(&n["created_at"]).unwrap_or_else(now_iso),
                ts(&n["updated_at"]),
            ],
        )?;
        rep.notes += 1;
    }
    for w in arr(export, "wikilinks") {
        rep.links += tx.execute(
            "INSERT OR IGNORE INTO wikilinks(src_note_id, dst_note_id, created_at, last_seen_at) VALUES (?1,?2,?3,?4)",
            params![s(&w["src_note_id"]), s(&w["dst_note_id"]), ts(&w["created_at"]), ts(&w["last_seen_at"])],
        )?;
    }
    for i in arr(export, "issues") {
        tx.execute(
            "INSERT INTO issues(id, issue_no, issue_date, theme_id, theme_label, reading_min, word_target, content, payload,
               reasons, model, status, active, favorite, created_at) VALUES (?1,?2,?3,NULL,?4,?5,?6,?7,?8,'[]',?9,?10,?11,?12,?13)",
            params![
                s(&i["id"]),
                i["issue_no"].as_i64(),
                s(&i["issue_date"]),
                s(&i["theme_label"]),
                i["reading_min"].as_i64().unwrap_or(5),
                i["word_target"].as_i64().unwrap_or(1100),
                i["content"].to_string(),
                if i["payload"].is_null() { None } else { Some(i["payload"].to_string()) },
                s(&i["model"]),
                s(&i["status"]).unwrap_or_else(|| "generated".into()),
                i["active"].as_bool().unwrap_or(true) as i64,
                i["favorite"].as_bool().unwrap_or(false) as i64,
                ts(&i["created_at"]).unwrap_or_else(now_iso),
            ],
        )?;
        rep.issues += 1;
    }
    for r in arr(export, "issue_notes") {
        tx.execute(
            "INSERT OR IGNORE INTO issue_notes(issue_id, note_id, role, theme_angle) VALUES (?1,?2,?3,?4)",
            params![s(&r["issue_id"]), s(&r["note_id"]), s(&r["role"]), s(&r["theme_angle"])],
        )?;
    }
    for e in arr(export, "note_expansions") {
        tx.execute(
            "INSERT OR REPLACE INTO note_expansions(note_id, content_hash, model, words, prompt_hash, text, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                s(&e["note_id"]),
                s(&e["content_hash"]),
                s(&e["model"]),
                e["words"].as_i64(),
                s(&e["prompt_hash"]),
                s(&e["text"]),
                ts(&e["created_at"]).unwrap_or_else(now_iso)
            ],
        )?;
        rep.expansions += 1;
    }
    for r in arr(export, "issue_reviews") {
        tx.execute(
            "INSERT OR REPLACE INTO issue_reviews(issue_id, rating, theme_verdict, theme_rename, sections, connections, note, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                s(&r["issue_id"]),
                r["rating"].as_i64(),
                s(&r["theme_verdict"]),
                s(&r["theme_rename"]),
                r["sections"].to_string(),
                r["connections"].to_string(),
                s(&r["note"]),
                ts(&r["updated_at"]).unwrap_or_else(now_iso)
            ],
        )?;
        rep.reviews += 1;
    }
    for p in arr(export, "pair_feedback") {
        tx.execute(
            "INSERT OR REPLACE INTO pair_feedback(note_a, note_b, verdict, updated_at) VALUES (?1,?2,?3,?4)",
            params![s(&p["note_a"]), s(&p["note_b"]), s(&p["verdict"]), ts(&p["updated_at"]).unwrap_or_else(now_iso)],
        )?;
    }
    for t in arr(export, "theme_feedback") {
        tx.execute(
            "INSERT OR REPLACE INTO theme_feedback(membership_hash, verdict, label_override, updated_at) VALUES (?1,?2,?3,?4)",
            params![s(&t["membership_hash"]), s(&t["verdict"]), s(&t["label_override"]), ts(&t["updated_at"]).unwrap_or_else(now_iso)],
        )?;
    }
    if let Some(ss) = arr(export, "sync_state").first() {
        tx.execute(
            "UPDATE sync_state SET scanned=?1, synced=?2, failed=?3, last_synced_at=?4 WHERE id=1",
            params![ss["scanned"].as_i64().unwrap_or(0), ss["synced"].as_i64().unwrap_or(0), ss["failed"].as_i64().unwrap_or(0), ts(&ss["last_synced_at"])],
        )?;
    }
    tx.commit()?;
    drop(c);
    if let Some(d) = dim {
        db.meta_set("embed_dim", &d.to_string())?;
    }
    if rep.notes == 0 {
        return Err(anyhow!("the export had no notes; is it the right file?"));
    }
    // Rebuild themes with the new clustering right away.
    db.enqueue("cluster", &serde_json::json!({}))?;
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn imports_a_small_export() {
        let db = Db::open_in_memory().unwrap();
        let n1 = "00000000-0000-0000-0000-000000000001";
        let n2 = "00000000-0000-0000-0000-000000000002";
        let is = "00000000-0000-0000-0000-0000000000aa";
        let export = json!({
            "settings": [{"vault_paths": ["/vault/V"], "excluded_paths": [], "cadence_days": 1, "delivery_time": "07:00:00",
                          "timezone": "Asia/Kolkata", "reading_min": 5, "notes_per_issue": 3, "provider": "openrouter",
                          "ollama_endpoint": "http://localhost:11434", "summary_model": "m", "note_expand_words": 500,
                          "sync_interval_minutes": 60, "openrouter_key": "k"}],
            "notes": [
                {"id": n1, "vault_path": "/vault/V/a.md", "title": "A", "content_hash": "h", "substantive": true,
                 "summary": "s", "tags": ["x"], "embedding": "[1,0,0.5]", "active": true,
                 "created_at": "2026-07-09T10:00:00.123456+00:00", "updated_at": "2026-07-09T10:00:00+00:00"},
                {"id": n2, "vault_path": "/vault/V/b.md", "title": "B", "content_hash": "h", "substantive": true,
                 "summary": "s", "tags": [], "embedding": "[0,1,0]", "active": true, "created_at": "2026-07-09T10:00:00+00:00"}],
            "wikilinks": [{"src_note_id": n1, "dst_note_id": n2, "created_at": "2026-07-09T10:00:00+00:00"}],
            "issues": [{"id": is, "issue_no": 1, "issue_date": "2026-12-01", "theme_label": "T", "reading_min": 5,
                        "word_target": 1100, "content": {"title": "t"}, "payload": null, "active": true, "favorite": true,
                        "created_at": "2026-12-01T01:30:00+00:00"}],
            "issue_notes": [{"issue_id": is, "note_id": n1, "role": "anchor", "theme_angle": "T"}],
            "issue_reviews": [{"issue_id": is, "rating": 4, "sections": {"lead": 1}, "connections": [], "updated_at": "2026-12-01T09:00:00+00:00"}]
        });
        let rep = import(&db, &export).unwrap();
        assert_eq!((rep.notes, rep.links, rep.issues, rep.reviews), (2, 1, 1, 1));
        let s = db.settings().unwrap();
        assert_eq!(s.delivery_time, "07:00");
        assert_eq!(s.timezone, "Asia/Kolkata");
        assert_eq!(db.embed_dim().unwrap(), Some(3));
        assert_eq!(db.active_notes().unwrap()[0].embedding.as_ref().unwrap().len(), 3);
        assert!(db.issue(uuid::Uuid::parse_str(is).unwrap()).unwrap().unwrap().favorite);
        assert_eq!(db.appearances().unwrap().len(), 1);
        assert_eq!(db.active_job_types().unwrap(), vec!["cluster"]);
    }
}
