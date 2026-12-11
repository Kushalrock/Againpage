//! MCP: lets AI assistants (Claude Code, Cursor, Codex, Claude Desktop via the
//! bridge, …) read your editions and notes. Off by default.
//!
//! - `POST /mcp` speaks MCP's Streamable HTTP transport in its simplest form:
//!   one JSON-RPC message in, one JSON answer out, no sessions, no streaming.
//! - It has its own key (not the readers' access key), so assistants can be
//!   cut off without re-pairing devices.
//! - Read-only. What it shares is the user's choice: editions only, editions
//!   plus note summaries (default), or full note text. Anything a tool returns
//!   goes to whatever model the assistant uses.
//! - Every call is logged (`mcp_calls`) so Settings can show what was asked.
//! - `stdio_bridge` is for clients that can only start a program (Claude
//!   Desktop): it relays stdin/stdout lines to `/mcp`.

use std::collections::HashSet;

use anyhow::Result;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::cluster;
use crate::db::{Db, IssueRow};
use crate::models::IssueContent;
use crate::providers::Provider;
use crate::{pipeline, vault, ENGINE_VERSION};

/// Protocol versions this server understands, newest first.
const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Editions,
    Summaries,
    Full,
}

impl Level {
    pub fn parse(s: &str) -> Option<Level> {
        match s {
            "editions" => Some(Level::Editions),
            "summaries" => Some(Level::Summaries),
            "full" => Some(Level::Full),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Editions => "editions",
            Level::Summaries => "summaries",
            Level::Full => "full",
        }
    }
}

/// The MCP switch, key and sharing level, kept in the `meta` table.
#[derive(Clone, Debug)]
pub struct McpConfig {
    pub enabled: bool,
    pub key: Option<String>,
    pub level: Level,
}

pub fn config(db: &Db) -> Result<McpConfig> {
    Ok(McpConfig {
        enabled: db.meta_get("mcp_enabled")?.as_deref() == Some("1"),
        key: db.meta_get("mcp_key")?.filter(|k| !k.is_empty()),
        level: db.meta_get("mcp_level")?.as_deref().and_then(Level::parse).unwrap_or(Level::Summaries),
    })
}

pub fn new_key() -> String {
    use rand::RngCore;
    let mut b = [0u8; 24];
    rand::rng().fill_bytes(&mut b);
    format!("apm_{}", hex::encode(b))
}

/// Turn MCP on/off and/or change the level. Turning it on creates a key if
/// there is none.
pub fn update(db: &Db, enabled: Option<bool>, level: Option<Level>) -> Result<McpConfig> {
    if let Some(e) = enabled {
        db.meta_set("mcp_enabled", if e { "1" } else { "0" })?;
        if e && config(db)?.key.is_none() {
            db.meta_set("mcp_key", &new_key())?;
        }
    }
    if let Some(l) = level {
        db.meta_set("mcp_level", l.as_str())?;
    }
    config(db)
}

pub fn rotate_key(db: &Db) -> Result<McpConfig> {
    db.meta_set("mcp_key", &new_key())?;
    config(db)
}

// ------------------------------------------------------------------ JSON-RPC

fn ok(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn rpc_err(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// Handle one JSON-RPC message. None for notifications (nothing to answer).
pub async fn handle(db: &Db, msg: &Value) -> Option<Value> {
    // Notifications (initialized, cancelled, …) have no id and get no answer.
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let level = config(db).map(|c| c.level).unwrap_or(Level::Summaries);
    Some(match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = PROTOCOL_VERSIONS.iter().find(|v| **v == asked).unwrap_or(&PROTOCOL_VERSIONS[0]);
            ok(&id, json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "againpage", "title": "Againpage", "version": ENGINE_VERSION},
                "instructions": instructions(level),
            }))
        }
        "ping" => ok(&id, json!({})),
        "tools/list" => ok(&id, json!({"tools": tool_list(level)})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            if !tool_list(level).iter().any(|t| t["name"] == name.as_str()) {
                return Some(rpc_err(&id, -32602, &format!("unknown tool: {name}")));
            }
            let res = call_tool(db, level, &name, &args).await;
            let (text, is_error) = match res {
                Ok(t) => (t, false),
                Err(e) => (format!("{e:#}"), true),
            };
            let _ = db.record_mcp_call(&name, &short_args(&args), !is_error);
            ok(&id, json!({"content": [{"type": "text", "text": text}], "isError": is_error}))
        }
        _ => rpc_err(&id, -32601, &format!("method not found: {method}")),
    })
}

fn short_args(args: &Value) -> String {
    let s = args.to_string();
    if s.chars().count() > 200 { format!("{}…", s.chars().take(200).collect::<String>()) } else { s }
}

fn instructions(level: Level) -> String {
    let what = match level {
        Level::Editions => "the editions it has written (notes themselves are not shared)",
        Level::Summaries => "the editions it has written and a summary of each note",
        Level::Full => "the editions it has written, note summaries, and the full text of notes",
    };
    format!(
        "Againpage reads the user's own markdown notes and writes a daily 'edition' from them. \
         Through this server you can read {what}. Use search_notes to find notes by meaning, \
         get_note for one note, and todays_edition / get_edition / list_editions for editions."
    )
}

// ------------------------------------------------------------------ tools

fn schema(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required})
}

fn tool(name: &str, title: &str, description: &str, input: Value) -> Value {
    json!({"name": name, "title": title, "description": description, "inputSchema": input,
           "annotations": {"readOnlyHint": true, "openWorldHint": false}})
}

pub fn tool_list(level: Level) -> Vec<Value> {
    let note_ref = json!({"title": {"type": "string", "description": "The note's title"},
                          "id": {"type": "string", "description": "The note's id (from search_notes)"}});
    let mut tools = vec![
        tool("todays_edition", "Today's edition", "The latest edition Againpage wrote, as markdown, with why each note was picked.", schema(json!({}), &[])),
        tool("get_edition", "An edition", "One edition by number or date, as markdown.",
            schema(json!({"number": {"type": "integer", "description": "Edition number"},
                          "date": {"type": "string", "description": "Date, YYYY-MM-DD"}}), &[])),
        tool("list_editions", "List editions", "Recent editions: number, date, title and theme.",
            schema(json!({"limit": {"type": "integer", "description": "How many (default 20, max 100)"}}), &[])),
    ];
    if level != Level::Editions {
        tools.extend([
            tool("search_notes", "Search notes", "Find the user's notes by meaning (and title). Returns the best matches with a summary of each.",
                schema(json!({"query": {"type": "string"}, "limit": {"type": "integer", "description": "How many (default 5, max 20)"}}), &["query"])),
            tool("get_note", "Get a note",
                if level == Level::Full { "One note: summary, full text, themes, links and similar notes." }
                else { "One note: summary, themes, links and similar notes." },
                schema(note_ref.clone(), &[])),
            tool("related_notes", "Related notes", "Notes linked to a note, and notes close to it in meaning that were never linked.",
                schema(note_ref, &[])),
            tool("list_themes", "List themes", "The themes Againpage found in the notes, with their size and a few titles.", schema(json!({}), &[])),
            tool("theme_notes", "Notes in a theme", "Every note in one theme, with summaries.",
                schema(json!({"theme": {"type": "string", "description": "Theme name (from list_themes)"}}), &["theme"])),
        ]);
    }
    tools
}

async fn call_tool(db: &Db, level: Level, name: &str, a: &Value) -> Result<String> {
    let int = |k: &str, def: i64, max: i64| a.get(k).and_then(Value::as_i64).unwrap_or(def).clamp(1, max) as usize;
    let s = |k: &str| a.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    match name {
        "todays_edition" => match db.latest_issue()? {
            Some(row) => edition_text(&row),
            None => Ok("No edition has been written yet.".into()),
        },
        "get_edition" => {
            let rows = db.list_issues()?;
            let row = if let Some(n) = a.get("number").and_then(Value::as_i64) {
                rows.into_iter().find(|r| r.issue_no == n)
            } else if let Some(d) = s("date") {
                rows.into_iter().find(|r| r.issue_date.format("%Y-%m-%d").to_string() == d)
            } else {
                anyhow::bail!("give a number or a date");
            };
            match row {
                Some(r) => edition_text(&r),
                None => Ok("No edition with that number or date.".into()),
            }
        }
        "list_editions" => {
            let rows = db.list_issues()?;
            let mut out = String::new();
            for r in rows.iter().take(int("limit", 20, 100)) {
                let title = r.content.get("title").and_then(Value::as_str).unwrap_or("");
                out.push_str(&format!("- No. {} · {} · {} — {}\n", r.issue_no, r.issue_date, r.theme_label.as_deref().unwrap_or(""), title));
            }
            Ok(if out.is_empty() { "No editions yet.".into() } else { out })
        }
        "search_notes" => {
            let q = s("query").ok_or_else(|| anyhow::anyhow!("query is required"))?;
            search(db, q, int("limit", 5, 20)).await
        }
        "get_note" => note_text(db, level, a),
        "related_notes" => related(db, a),
        "list_themes" => {
            let lib = db.library()?;
            let mut out = String::new();
            for t in db.themes()? {
                let titles: Vec<&str> = lib.iter().filter(|r| t.member_ids.contains(&r.id)).take(4).map(|r| r.title.as_str()).collect();
                out.push_str(&format!("- {} ({} notes): {}\n", t.label, t.member_ids.len(), titles.join("; ")));
            }
            Ok(if out.is_empty() { "No themes yet.".into() } else { out })
        }
        "theme_notes" => {
            let want = s("theme").ok_or_else(|| anyhow::anyhow!("theme is required"))?.to_lowercase();
            let themes = db.themes()?;
            let t = themes
                .iter()
                .find(|t| t.label.to_lowercase() == want)
                .or_else(|| themes.iter().find(|t| t.label.to_lowercase().contains(&want)))
                .ok_or_else(|| anyhow::anyhow!("no theme called that; see list_themes"))?;
            let mut out = format!("# {}\n\n", t.label);
            for r in db.library()?.iter().filter(|r| t.member_ids.contains(&r.id)) {
                out.push_str(&format!("## {}\n{}\n\n", r.title, r.summary.as_deref().unwrap_or("(no summary yet)")));
            }
            Ok(out)
        }
        _ => anyhow::bail!("unknown tool"),
    }
}

fn edition_text(row: &IssueRow) -> Result<String> {
    let c: IssueContent = serde_json::from_value(row.content.clone())?;
    let mut md = pipeline::edition_markdown(row, &c);
    if !row.reasons.is_empty() && !md.contains("Why these notes") {
        md.push_str("\n## Why these notes\n\n");
        for r in &row.reasons {
            md.push_str(&format!("- **{}** ({}): {}\n", r.title, r.role, r.why));
        }
    }
    Ok(md)
}

fn find_note(db: &Db, a: &Value) -> Result<crate::models::Note> {
    if let Some(id) = a.get("id").and_then(Value::as_str).and_then(|v| Uuid::parse_str(v.trim()).ok()) {
        if let Some(n) = db.note_by_id(id)? {
            return Ok(n);
        }
    }
    if let Some(t) = a.get("title").and_then(Value::as_str) {
        if let Some(n) = db.note_by_title(t.trim())? {
            return Ok(n);
        }
    }
    anyhow::bail!("no note with that title or id; try search_notes")
}

fn note_text(db: &Db, level: Level, a: &Value) -> Result<String> {
    let n = find_note(db, a)?;
    let lib = db.library()?;
    let row = lib.iter().find(|r| r.id == n.id);
    let mut out = format!("# {}\n\nid: {}\n", n.title, n.id);
    if let Some(r) = row {
        if !r.themes.is_empty() {
            out.push_str(&format!("themes: {}\n", r.themes.iter().map(|t| t.1.as_str()).collect::<Vec<_>>().join(", ")));
        }
        if let Some(no) = r.featured_issue_no {
            out.push_str(&format!("last in edition No. {no}\n"));
        }
    }
    out.push_str(&format!("\n## Summary\n\n{}\n", n.summary.as_deref().unwrap_or("(no summary yet)")));
    let links = db.note_links(n.id)?;
    if !links.is_empty() {
        out.push_str(&format!("\n## Linked notes\n\n{}\n", links.iter().map(|l| format!("- {}", l.1)).collect::<Vec<_>>().join("\n")));
    }
    if level == Level::Full {
        let text = std::fs::read(&n.vault_path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        if text.trim().is_empty() {
            out.push_str("\n## Full text\n\n(the note's file couldn't be read)\n");
        } else {
            out.push_str(&format!("\n## Full text\n\n{text}\n"));
        }
    }
    Ok(out)
}

fn related(db: &Db, a: &Value) -> Result<String> {
    let n = find_note(db, a)?;
    let links = db.note_links(n.id)?;
    let linked: HashSet<Uuid> = links.iter().map(|l| l.0).collect();
    let mut out = format!("# Related to “{}”\n\n", n.title);
    if !links.is_empty() {
        out.push_str("## Linked\n\n");
        for l in &links {
            out.push_str(&format!("- {}\n", l.1));
        }
        out.push('\n');
    }
    if let Some(e) = n.embedding.as_deref() {
        let mut scored: Vec<(f32, crate::models::Note)> = db
            .active_notes()?
            .into_iter()
            .filter(|o| o.id != n.id && !linked.contains(&o.id))
            .filter_map(|o| o.embedding.as_deref().map(|oe| cluster::cosine(e, oe)).map(|s| (s, o)))
            .collect();
        scored.sort_by(|x, y| y.0.total_cmp(&x.0));
        out.push_str("## Close in meaning, never linked\n\n");
        for (_, o) in scored.into_iter().take(5) {
            out.push_str(&format!("- {}: {}\n", o.title, first_line(o.summary.as_deref())));
        }
    }
    Ok(out)
}

fn first_line(s: Option<&str>) -> String {
    let s = s.unwrap_or("").trim();
    let line = s.lines().next().unwrap_or("");
    if line.chars().count() > 220 { format!("{}…", line.chars().take(220).collect::<String>()) } else { line.to_string() }
}

/// Search by meaning (the query is embedded with the user's embedding model),
/// plus a boost for title / summary word matches. Falls back to words only if
/// the embedding call fails.
async fn search(db: &Db, q: &str, limit: usize) -> Result<String> {
    let notes = db.active_notes()?;
    let s = db.settings()?;
    let qv = Provider::new(&s, Some(db.clone())).embed(q).await.ok();
    let words: Vec<String> = q.to_lowercase().split_whitespace().filter(|w| w.len() > 2).map(String::from).collect();
    let mut scored: Vec<(f32, &crate::models::Note)> = notes
        .iter()
        .map(|n| {
            let mut score = match (&qv, n.embedding.as_deref()) {
                (Some(v), Some(e)) if v.len() == e.len() => cluster::cosine(v, e),
                _ => 0.0,
            };
            let title = n.title.to_lowercase();
            let summary = n.summary.as_deref().unwrap_or("").to_lowercase();
            for w in &words {
                if title.contains(w.as_str()) {
                    score += 0.15;
                } else if summary.contains(w.as_str()) {
                    score += 0.03;
                }
            }
            (score, n)
        })
        .filter(|(sc, _)| *sc > 0.0)
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let roots = s.vault_paths;
    let mut out = String::new();
    if qv.is_none() {
        out.push_str("(searched by words only: the embedding model didn't answer)\n\n");
    }
    for (_, n) in scored.into_iter().take(limit) {
        out.push_str(&format!(
            "## {}\nid: {}\nobsidian: {}\n{}\n\n",
            n.title,
            n.id,
            vault::obsidian_url(&roots, &n.vault_path).unwrap_or_default(),
            n.summary.as_deref().unwrap_or("(no summary yet)")
        ));
    }
    Ok(if out.trim().is_empty() { "No matching notes.".into() } else { out })
}

// ------------------------------------------------------------------ stdio bridge

/// `--url <engine /mcp url>` (default http://127.0.0.1:47800/mcp) and
/// `--key <mcp key>` (or AGAINPAGE_MCP_KEY).
pub fn bridge_args(args: &[String]) -> Result<(String, String)> {
    let mut url = "http://127.0.0.1:47800/mcp".to_string();
    let mut key = std::env::var("AGAINPAGE_MCP_KEY").unwrap_or_default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--url" => url = it.next().cloned().unwrap_or_default(),
            "--key" => key = it.next().cloned().unwrap_or_default(),
            other => anyhow::bail!("unknown option '{other}' (usage: mcp --url <url> --key <key>)"),
        }
    }
    if key.is_empty() {
        anyhow::bail!("an MCP key is needed: --key <key> or AGAINPAGE_MCP_KEY (Settings → AI assistants)");
    }
    Ok((url, key))
}

/// Relay MCP between stdin/stdout (one JSON message per line) and an
/// Againpage engine's `/mcp`. For clients that can only start a program.
pub async fn stdio_bridge(url: &str, key: &str) -> Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let client = reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(10)).build()?;
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut out = tokio::io::stdout();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let id = serde_json::from_str::<Value>(&line).ok().and_then(|v| v.get("id").cloned());
        let res = client
            .post(url)
            .bearer_auth(key)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(line)
            .send()
            .await;
        let reply = match res {
            Ok(r) if r.status().is_success() => {
                let body = r.text().await.unwrap_or_default();
                if body.trim().is_empty() { None } else { Some(body.replace('\n', " ")) }
            }
            Ok(r) => id.map(|id| {
                let why = match r.status().as_u16() {
                    401 => "Againpage turned the MCP key down. Copy the current one from Settings → AI assistants.".to_string(),
                    404 => "MCP is switched off in Againpage (Settings → AI assistants).".to_string(),
                    s => format!("Againpage answered {s}"),
                };
                rpc_err(&id, -32000, &why).to_string()
            }),
            Err(e) => id.map(|id| rpc_err(&id, -32000, &format!("can't reach Againpage at {url}: {e}")).to_string()),
        };
        if let Some(r) = reply {
            out.write_all(r.as_bytes()).await?;
            out.write_all(b"\n").await?;
            out.flush().await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        Db::open_in_memory().unwrap()
    }

    #[tokio::test]
    async fn handshake_and_tool_list_follow_the_level() {
        let d = db();
        let init = handle(&d, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}})).await.unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(init["result"]["serverInfo"]["name"], "againpage");
        assert!(handle(&d, &json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await.is_none());

        let names = |v: Value| v["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let summaries = names(handle(&d, &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).await.unwrap());
        assert!(summaries.contains(&"search_notes".to_string()));

        update(&d, None, Some(Level::Editions)).unwrap();
        let editions = names(handle(&d, &json!({"jsonrpc":"2.0","id":3,"method":"tools/list"})).await.unwrap());
        assert_eq!(editions, vec!["todays_edition", "get_edition", "list_editions"]);
        // A tool outside the level can't be called either.
        let r = handle(&d, &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_note","arguments":{"title":"x"}}})).await.unwrap();
        assert_eq!(r["error"]["code"], -32602);
    }

    #[tokio::test]
    async fn calls_are_answered_and_logged() {
        let d = db();
        let r = handle(&d, &json!({"jsonrpc":"2.0","id":"a","method":"tools/call","params":{"name":"todays_edition"}})).await.unwrap();
        assert_eq!(r["result"]["isError"], false);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("No edition"));
        let r = handle(&d, &json!({"jsonrpc":"2.0","id":"b","method":"tools/call","params":{"name":"get_note","arguments":{"title":"missing"}}})).await.unwrap();
        assert_eq!(r["result"]["isError"], true);
        let log = d.recent_mcp_calls(10).unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!(log[0].1, "get_note");
        assert!(!log[0].3);
    }

    #[test]
    fn switching_on_makes_a_key_and_rotating_changes_it() {
        let d = db();
        let c = config(&d).unwrap();
        assert!(!c.enabled && c.key.is_none() && c.level == Level::Summaries);
        let c = update(&d, Some(true), None).unwrap();
        let k1 = c.key.clone().unwrap();
        assert!(c.enabled && k1.starts_with("apm_"));
        let k2 = rotate_key(&d).unwrap().key.unwrap();
        assert_ne!(k1, k2);
        assert!(!update(&d, Some(false), None).unwrap().enabled);
    }
}
