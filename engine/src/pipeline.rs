//! The work: index the vault, rebuild themes, write an edition.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context as _, Result};
use chrono::NaiveDate;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::cluster::{self, Item};
use crate::db::{now_iso, Db, IssueRow, NewIssue, NewNote, Settings, ThemeInput, THEME_FEEDBACK_WEIGHT};
use crate::models::IssueContent;
use crate::providers::{writer_model, Provider};
use crate::selection::{self, Context, Selection, ThemeCtx};
use crate::vault;

/// Async "should I stop?" check, polled between steps.
pub type Cancelled<'a> = &'a (dyn Fn() -> bool + Send + Sync);

#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct IngestCounts {
    pub scanned: usize,
    pub ingested: usize,
    pub skipped: usize,
    pub pruned: usize,
    pub failed: usize,
    pub deactivated: usize,
    pub cancelled: bool,
}

/// Summarise + embed one note file → the row to store.
async fn digest_file(provider: &Provider, path: &str, text: &str) -> Result<NewNote> {
    let h = vault::content_hash(text);
    let (fm, body) = vault::parse_frontmatter(text);
    let title = vault::title_for(path, &fm, &body);
    let (d, _) = provider.summarize(&title, &body).await?;
    if !d.substantive {
        return Ok(NewNote { vault_path: path.into(), title, content_hash: h, substantive: false, summary: None, tags: vec![], embedding: None });
    }
    let emb = provider.embed(&d.summary).await?;
    Ok(NewNote { vault_path: path.into(), title, content_hash: h, substantive: true, summary: Some(d.summary), tags: d.tags, embedding: Some(emb) })
}

/// Refuse to index when a notes folder is missing or unreadable: scanning it
/// would find nothing and mark every note as deleted.
fn check_roots(s: &Settings) -> Result<()> {
    for r in s.vault_paths.iter().filter(|r| !r.trim().is_empty()) {
        let p = Path::new(r);
        if !p.is_dir() || std::fs::read_dir(p).is_err() {
            return Err(anyhow!("the notes folder {r} isn't reachable; nothing was changed"));
        }
    }
    Ok(())
}

/// Incremental index: only notes whose content changed are re-processed.
pub async fn ingest_vault(db: &Db, provider: &Provider, s: &Settings, cancelled: Cancelled<'_>) -> Result<IngestCounts> {
    check_roots(s)?;
    // A different embedding model means a different vector space: re-embed all.
    let probe = provider.embed("dimension probe").await.context("checking the embedding model")?;
    if db.ensure_embed_dim(probe.len())? {
        tracing::info!("embedding dimension changed to {}; re-embedding the whole vault", probe.len());
    }
    let paths = vault::scan_vaults(&s.vault_paths, &s.effective_excludes());
    let known = vault::known_map(&paths);
    let mut counts = IngestCounts { scanned: paths.len(), ..Default::default() };
    let mut changed: Vec<(Uuid, String)> = Vec::new(); // notes whose links need refreshing
    for p in &paths {
        if cancelled() {
            counts.cancelled = true;
            return Ok(counts);
        }
        let text = match std::fs::read(p) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) => {
                tracing::warn!("couldn't read {p}: {e}");
                counts.failed += 1;
                continue;
            }
        };
        if let Some((n, active)) = db.note_by_path(p)? {
            if active && n.content_hash == vault::content_hash(&text) {
                // Same content, but the title rule may have changed (0.3.2:
                // file name instead of first heading): update it, no AI call.
                let (fm, body) = vault::parse_frontmatter(&text);
                let title = vault::title_for(p, &fm, &body);
                if title != n.title {
                    db.set_note_title(n.id, &title)?;
                }
                counts.skipped += 1;
                continue;
            }
        }
        match digest_file(provider, p, &text).await {
            Ok(n) => {
                let substantive = n.substantive;
                let id = db.upsert_note(&n)?;
                if substantive {
                    counts.ingested += 1;
                } else {
                    counts.pruned += 1;
                }
                changed.push((id, text));
            }
            Err(e) => {
                tracing::warn!("ingest failed for {p}: {e:#}");
                counts.failed += 1;
                if is_permanent(&e) {
                    return Err(e); // bad key / no credits: stop now, not 70 failures later
                }
            }
        }
    }
    // Links after all notes exist, so links to brand-new notes resolve.
    for (id, text) in &changed {
        let (_, body) = vault::parse_frontmatter(text);
        let targets: Vec<String> = vault::parse_links(&body).iter().filter_map(|t| vault::resolve_link(t, &known)).collect();
        db.replace_links(*id, &targets)?;
    }
    let seen: HashSet<String> = paths.into_iter().collect();
    counts.deactivated = db.deactivate_missing(&seen)?;
    db.set_sync_state(counts.scanned as i64, (counts.scanned - counts.failed) as i64, counts.failed as i64)?;
    Ok(counts)
}

/// Full re-index (after a model change): everything is computed first and
/// swapped in at once, so a cancel or crash leaves the old data serving.
pub async fn reindex_all(db: &Db, provider: &Provider, s: &Settings, cancelled: Cancelled<'_>) -> Result<bool> {
    check_roots(s)?;
    let probe = provider.embed("dimension probe").await.context("checking the embedding model")?;
    let paths = vault::scan_vaults(&s.vault_paths, &s.effective_excludes());
    let known = vault::known_map(&paths);
    let mut staged = Vec::new();
    let mut texts = HashMap::new();
    for p in &paths {
        if cancelled() {
            return Ok(false);
        }
        let text = String::from_utf8_lossy(&std::fs::read(p)?).into_owned();
        staged.push(digest_file(provider, p, &text).await?);
        texts.insert(p.clone(), text);
    }
    if cancelled() {
        return Ok(false);
    }
    if db.ensure_embed_dim(probe.len())? {
        tracing::info!("embedding dimension changed to {}", probe.len());
    }
    let seen: HashSet<String> = paths.iter().cloned().collect();
    let ids = db.swap_reindex(&staged, &seen)?;
    for (path, id) in &ids {
        let (_, body) = vault::parse_frontmatter(&texts[path]);
        let targets: Vec<String> = vault::parse_links(&body).iter().filter_map(|t| vault::resolve_link(t, &known)).collect();
        db.replace_links(*id, &targets)?;
    }
    db.set_sync_state(paths.len() as i64, paths.len() as i64, 0)?;
    Ok(true)
}

pub fn is_permanent(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<crate::providers::ProviderError>().is_some_and(|p| p.is_permanent()))
}

fn members_block(notes: &[&crate::models::Note]) -> String {
    notes
        .iter()
        .take(30)
        .map(|n| format!("- {}: {} [tags: {}]", n.title, n.summary.as_deref().unwrap_or(""), n.tags.join(", ")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Rebuild themes. A theme whose members are unchanged, or mostly unchanged
/// (Jaccard ≥ 0.6), keeps its name and visit history, so themes stay stable
/// as the vault grows; only genuinely new groups are named by the model.
pub async fn rebuild_themes(db: &Db, provider: &Provider, s: &Settings, cancelled: Cancelled<'_>) -> Result<usize> {
    let notes = db.active_notes()?;
    let notes: Vec<_> = notes.into_iter().filter(|n| n.embedding.is_some()).collect();
    let items: Vec<Item> = notes
        .iter()
        .map(|n| Item { id: n.id, folder: cluster::folder_of(&n.vault_path), embedding: n.embedding.as_deref().unwrap() })
        .collect();
    let min_theme = (s.notes_per_issue.max(2)) as usize;
    let c = cluster::cluster(&items, min_theme);
    let old = db.themes()?;
    let by_id: HashMap<Uuid, &crate::models::Note> = notes.iter().map(|n| (n.id, n)).collect();
    let mut used_old: HashSet<Uuid> = HashSet::new();
    let mut inputs = Vec::new();
    for g in &c.themes {
        if cancelled() {
            return Ok(0);
        }
        let exact = old.iter().find(|t| t.membership_hash.as_deref() == Some(&g.membership_hash) && !used_old.contains(&t.id));
        let similar = exact.or_else(|| {
            old.iter()
                .filter(|t| !used_old.contains(&t.id))
                .map(|t| (t, cluster::jaccard(&t.member_ids, &g.member_ids)))
                .filter(|(_, j)| *j >= 0.6)
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(t, _)| t)
        });
        let (label, visited) = match similar {
            Some(t) => {
                used_old.insert(t.id);
                (t.label.clone(), t.last_visited_at)
            }
            None => {
                let members: Vec<&crate::models::Note> = g.member_ids.iter().filter_map(|i| by_id.get(i).copied()).collect();
                let label = match provider.label(&members_block(&members)).await {
                    Ok(l) => l,
                    Err(e) if is_permanent(&e) => return Err(e),
                    Err(e) => {
                        tracing::warn!("naming a theme failed, using its folder: {e:#}");
                        fallback_label(&members)
                    }
                };
                (label, None)
            }
        };
        inputs.push(ThemeInput {
            label,
            centroid: g.centroid.clone(),
            membership_hash: g.membership_hash.clone(),
            member_ids: g.member_ids.clone(),
            last_visited_at: visited,
        });
    }
    if cancelled() {
        return Ok(0);
    }
    db.replace_themes(&inputs)?;
    tracing::info!("themes rebuilt: {} themes, {} loose notes", inputs.len(), c.loose.len());
    Ok(inputs.len())
}

/// When the model can't name a theme: the most common folder among its notes.
fn fallback_label(members: &[&crate::models::Note]) -> String {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for m in members {
        if let Some(f) = Path::new(&m.vault_path).parent().and_then(|p| p.file_name()) {
            *counts.entry(f.to_string_lossy().into_owned()).or_default() += 1;
        }
    }
    counts.into_iter().max_by_key(|(_, c)| *c).map(|(f, _)| f).unwrap_or_else(|| "Untitled theme".into())
}

pub fn selection_context(db: &Db, s: &Settings) -> Result<Context> {
    let notes: HashMap<Uuid, crate::models::Note> = db.active_notes()?.into_iter().map(|n| (n.id, n)).collect();
    let verdicts = db.theme_verdicts()?;
    let themes = db
        .themes()?
        .into_iter()
        .map(|t| {
            let weight = t
                .membership_hash
                .as_ref()
                .and_then(|h| verdicts.get(h))
                .and_then(|v| THEME_FEEDBACK_WEIGHT.iter().find(|(k, _)| k == v).map(|(_, w)| *w))
                .unwrap_or(1.0);
            ThemeCtx {
                id: t.id,
                label: t.label,
                centroid: t.centroid.unwrap_or_default(),
                last_visited: t.last_visited_at,
                member_ids: t.member_ids.into_iter().filter(|m| notes.contains_key(m)).collect(),
                feedback_weight: weight,
            }
        })
        .collect();
    let last_shown = db.appearances()?.into_iter().filter_map(|(id, v)| v.first().map(|(d, _)| (id, *d))).collect();
    Ok(Context {
        themes,
        notes,
        last_shown,
        links: db.links()?,
        notes_per_issue: s.notes_per_issue.max(2) as usize,
        blocked_pairs: db.blocked_pairs()?,
    })
}

// ------------------------------------------------------------- the payload

pub fn word_target(reading_min: i64) -> i64 {
    220 * reading_min
}

pub fn build_include(reading_min: i64) -> Vec<&'static str> {
    let mut inc = vec!["masthead", "lead", "connections", "questions"];
    if reading_min >= 5 {
        inc.push("standalone_summaries");
    }
    if reading_min >= 6 {
        inc.push("apply");
    }
    if reading_min >= 11 {
        inc.push("wildcard");
    }
    if reading_min >= 10 {
        inc.push("forgotten");
    }
    inc
}

/// The writer's input — same shape and key order as the Python engine's.
pub fn build_payload(sel: &Selection, s: &Settings, date: NaiveDate, issue_no: i64, feedback: Option<Value>, read: &dyn Fn(&str) -> String) -> Value {
    let mut p = json!({
        "date": date.format("%Y-%m-%d").to_string(),
        "issue_no": issue_no,
        "reading_minutes": s.reading_min,
        "target_word_count": word_target(s.reading_min),
        "include": build_include(s.reading_min),
        "theme": sel.theme_label,
        "anchor": {"title": sel.anchor.title, "text": read(&sel.anchor.vault_path)},
        "fresh": sel.fresh.iter().map(|f| json!({"title": f.title, "text": read(&f.vault_path)})).collect::<Vec<_>>(),
        "connections_found": sel.connections.iter().map(|c| json!({
            "note": c.note.title, "summary": c.note.summary, "flavor": c.flavor, "why": c.why})).collect::<Vec<_>>(),
        "wildcard": sel.wildcard.as_ref().map(|w| json!({"note": w.title, "summary": w.summary, "from_theme": sel.wildcard_from})),
        "forgotten": sel.forgotten.as_ref().map(|f| json!({"note": f.title, "summary": f.summary})),
        "profile": s.profile_text.clone().unwrap_or_default(),
    });
    if let Some(fb) = feedback {
        p["reader_feedback"] = fb;
    }
    p
}

fn read_note(path: &str) -> Option<String> {
    std::fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).into_owned()).filter(|t| !t.trim().is_empty())
}

/// Write the edition; if the reply doesn't fit the schema, ask once to repair.
/// The writer sometimes names a note by a section heading or fixes a typo in
/// its name; store the note's real title so the reader can open it.
fn canonical_note_names(db: &Db, c: &mut IssueContent) {
    let fix = |name: &mut String| {
        if let Ok(Some(n)) = db.resolve_note(name) {
            if n.title != *name {
                *name = n.title;
            }
        }
    };
    c.sources.iter_mut().for_each(fix);
    for x in &mut c.connections {
        fix(&mut x.a);
        fix(&mut x.b);
    }
    c.standalone_summaries.iter_mut().for_each(|x| fix(&mut x.note));
    if let Some(f) = c.forgotten.as_mut() {
        fix(&mut f.note);
    }
}

async fn compose(provider: &Provider, payload: &Value) -> Result<(IssueContent, f64)> {
    let (raw, u1) = provider.write(payload).await?;
    let mut cost = u1.cost_usd.unwrap_or(0.0);
    match serde_json::from_value::<IssueContent>(raw) {
        Ok(c) => Ok((c, cost)),
        Err(e) => {
            let mut repair = payload.clone();
            repair["_repair"] = json!(format!(
                "Your previous output failed schema validation with these errors: {}. Return corrected STRICT JSON only, matching the schema exactly, no prose, no code fences.",
                e.to_string().chars().take(800).collect::<String>()
            ));
            let (raw2, u2) = provider.write(&repair).await?;
            cost += u2.cost_usd.unwrap_or(0.0);
            let c = serde_json::from_value::<IssueContent>(raw2).map_err(|e| anyhow!("the writer's edition didn't match the schema twice: {e}"))?;
            Ok((c, cost))
        }
    }
}

/// Pick, write and save one edition. Nothing is saved if cancelled midway.
pub async fn generate(db: &Db, provider: &Provider, s: &Settings, today: NaiveDate, cancelled: Cancelled<'_>) -> Result<Option<IssueRow>> {
    let ctx = selection_context(db, s)?;
    let mut rng = <rand::rngs::StdRng as rand::SeedableRng>::from_os_rng();
    let sel = selection::select(&ctx, today, &mut rng).ok_or_else(|| anyhow!("no themes yet; index the vault first"))?;
    let issue_no = db.next_issue_no()?;
    // A note whose file can't be read is written from its stored summary
    // rather than from nothing.
    let summaries: HashMap<String, String> =
        ctx.notes.values().map(|n| (n.vault_path.clone(), n.summary.clone().unwrap_or_default())).collect();
    let read = |p: &str| read_note(p).unwrap_or_else(|| summaries.get(p).cloned().unwrap_or_default());
    let payload = build_payload(&sel, s, today, issue_no, db.reader_feedback(10)?, &read);
    if cancelled() {
        return Ok(None);
    }
    let (mut content, cost) = compose(provider, &payload).await?;
    canonical_note_names(db, &mut content);
    if cancelled() {
        return Ok(None);
    }
    let row = db.insert_issue(&NewIssue {
        issue_no,
        issue_date: today,
        theme_id: Some(sel.theme_id),
        theme_label: Some(sel.theme_label.clone()),
        reading_min: s.reading_min,
        word_target: word_target(s.reading_min),
        content: serde_json::to_value(&content)?,
        payload: Some(payload),
        reasons: sel.reasons.clone(),
        model: Some(writer_model(s)),
        cost_usd: Some(cost),
    })?;
    db.record_issue_notes(row.id, &sel.records)?;
    let when = today.and_hms_opt(12, 0, 0).unwrap().and_utc().to_rfc3339();
    db.touch_theme_visited(sel.theme_id, &when)?;
    for c in sel.connections.iter().filter(|c| c.flavor == "reminder") {
        db.touch_link_seen(c.base, c.note.id, &now_iso())?;
    }
    if let Err(e) = save_to_vault(s, &row, &content) {
        tracing::warn!("couldn't save the edition into the vault: {e:#}");
    }
    Ok(Some(row))
}

// ---------------------------------------------------- editions as markdown

fn safe_file_name(s: &str) -> String {
    let cleaned: String = s.chars().map(|c| if r#"/\:*?"<>|#^[]"#.contains(c) || c.is_control() { ' ' } else { c }).collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(90).collect()
}

pub fn edition_markdown(row: &IssueRow, c: &IssueContent) -> String {
    let link = |t: &str| format!("[[{t}]]");
    let mut md = format!(
        "---\nagainpage_issue: {}\ndate: {}\ntheme: \"{}\"\nsources: [{}]\n---\n\n# {}\n\n*{}*\n\n{}\n",
        row.issue_no,
        row.issue_date,
        row.theme_label.as_deref().unwrap_or("").replace('"', "'"),
        c.sources.iter().map(|s| format!("\"{}\"", s.replace('"', "'"))).collect::<Vec<_>>().join(", "),
        c.title,
        c.standfirst,
        c.lead
    );
    if !c.connections.is_empty() {
        md.push_str("\n## Connections you might've missed\n");
        for x in &c.connections {
            md.push_str(&format!("\n### {} × {}\n*{}*\n\n{}\n", link(&x.a), link(&x.b), x.overlap, x.text));
        }
    }
    if !c.standalone_summaries.is_empty() {
        md.push_str("\n## In brief\n");
        for x in &c.standalone_summaries {
            md.push_str(&format!("\n**{}** — {}\n", link(&x.note), x.text));
        }
    }
    if !c.questions.is_empty() {
        md.push_str("\n## Questions to sit with\n\n");
        for q in &c.questions {
            md.push_str(&format!("- {}\n", q.text));
        }
    }
    if !c.apply.is_empty() {
        md.push_str("\n## Things to apply\n\n");
        for a in &c.apply {
            md.push_str(&format!("- {a}\n"));
        }
    }
    if let Some(w) = &c.wildcard {
        md.push_str(&format!("\n## The wildcard\n\n{}\n\n*{}*\n", w.bridge, w.trivia));
    }
    if let Some(f) = &c.forgotten {
        md.push_str(&format!("\n## You may have forgotten\n\n{} — {}\n", link(&f.note), f.nudge));
    }
    md
}

/// If an editions folder is set, write the edition there as markdown.
pub fn save_to_vault(s: &Settings, row: &IssueRow, c: &IssueContent) -> Result<Option<PathBuf>> {
    let Some(folder) = s.editions_folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) else { return Ok(None) };
    let Some(root) = s.vault_paths.iter().find(|r| !r.trim().is_empty()) else { return Ok(None) };
    let rel = Path::new(folder.trim_start_matches("./"));
    if rel.is_absolute() || rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return Err(anyhow!("the editions folder must be inside the vault"));
    }
    let dir = Path::new(root).join(rel);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{} — {}.md", row.issue_date, safe_file_name(&c.title)));
    std::fs::write(&path, edition_markdown(row, c))?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn include_by_reading_time() {
        assert_eq!(build_include(3), vec!["masthead", "lead", "connections", "questions"]);
        assert!(build_include(5).contains(&"standalone_summaries"));
        assert!(!build_include(5).contains(&"apply"));
        assert!(build_include(10).contains(&"forgotten") && !build_include(10).contains(&"wildcard"));
        assert!(build_include(11).contains(&"wildcard"));
        assert_eq!(word_target(5), 1100);
    }

    #[test]
    fn missing_vault_is_an_error_not_a_wipe() {
        let mut s = Settings { vault_paths: vec!["/definitely/not/here".into()], ..Default::default() };
        assert!(check_roots(&s).is_err());
        s.vault_paths = vec![std::env::temp_dir().to_string_lossy().into_owned()];
        assert!(check_roots(&s).is_ok());
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(safe_file_name("A/B: c? [x]"), "A B c x");
    }

    #[test]
    fn editions_folder_must_stay_inside_vault() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Settings { vault_paths: vec![d.path().to_string_lossy().into_owned()], ..Default::default() };
        let row = IssueRow {
            id: Uuid::nil(),
            issue_no: 3,
            issue_date: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
            theme_id: None,
            theme_label: Some("Power".into()),
            reading_min: 5,
            word_target: 1100,
            content: json!({}),
            payload: None,
            reasons: vec![],
            model: None,
            active: true,
            favorite: false,
            cost_usd: None,
            created_at: String::new(),
        };
        let c: IssueContent = serde_json::from_value(json!({"title": "On Power", "dek": "d", "standfirst": "s",
            "sources": ["The Prince"], "lead": "Lead.", "questions": [{"text": "Why?"}]}))
        .unwrap();
        assert!(save_to_vault(&s, &row, &c).unwrap().is_none(), "off by default");
        for bad in ["../outside", "a/../../x", "/etc"] {
            s.editions_folder = Some(bad.into());
            assert!(save_to_vault(&s, &row, &c).is_err(), "{bad}");
        }
        s.editions_folder = Some("Againpage".into());
        let p = save_to_vault(&s, &row, &c).unwrap().unwrap();
        let md = std::fs::read_to_string(&p).unwrap();
        assert!(p.ends_with("Againpage/2026-12-11 — On Power.md"));
        assert!(md.contains("# On Power") && md.contains("- Why?") && md.contains("againpage_issue: 3"));
    }
}
