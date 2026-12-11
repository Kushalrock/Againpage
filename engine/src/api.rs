//! The HTTP API the reader talks to. Endpoints and JSON shapes match the
//! Python engine, so existing readers keep working; new fields are additive
//! (`reasons`, `obsidian_url`, `ai`, …).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{Datelike, NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tokio::sync::watch;
use uuid::Uuid;

use crate::cluster::{self, Item};
use crate::db::{Db, IssueRow, LibraryRow, Settings};
use crate::models::{IssueContent, Note};
use crate::providers::{clamp_model_timeout, effective_model_timeout, Provider};
use crate::{prompts, runner, vault, ENGINE_VERSION, MIN_READER_VERSION};

/// When the OpenRouter credit check ran, and its (limit, used) answer.
type CachedCredits = (std::time::Instant, Option<(Option<f64>, f64)>);
type ExpandResult = Result<(String, String), (u16, String)>; // (text, created_at) | (status, message)

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    /// When set, every request except /health must carry this key.
    pub token: Option<String>,
    inflight: Arc<Mutex<HashMap<String, watch::Receiver<Option<ExpandResult>>>>>,
    credits: Arc<Mutex<Option<CachedCredits>>>,
}

impl AppState {
    pub fn new(db: Db, token: Option<String>) -> Self {
        AppState { db, token, inflight: Default::default(), credits: Default::default() }
    }
}

pub struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"detail": self.1}))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!("request failed: {e:#}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    }
}

fn err(code: u16, msg: impl Into<String>) -> ApiError {
    ApiError(StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), msg.into())
}

type ApiResult<T> = Result<T, ApiError>;

pub fn router(state: AppState) -> Router {
    let cors = tower_http::cors::CorsLayer::new()
        .allow_origin(tower_http::cors::Any)
        .allow_methods(tower_http::cors::Any)
        .allow_headers(tower_http::cors::Any);
    Router::new()
        .route("/health", get(|| async { Json(json!({"status": "ok", "engine_version": ENGINE_VERSION})) }))
        .route("/trigger", post(trigger))
        .route("/issues/today", get(today))
        .route("/issues", get(archive))
        .route("/issues/{id}", get(get_issue).patch(set_issue_flags))
        .route("/issues/{id}/review", get(get_review).put(put_review))
        .route("/settings", get(get_settings).put(put_settings))
        .route("/provider/test", post(provider_test))
        .route("/prompts/defaults", get(prompt_defaults))
        .route("/vault/status", get(vault_status))
        .route("/notes/expand", get(expand_by_title))
        .route("/notes", get(library))
        .route("/graph", get(graph))
        .route("/notes/{id}", get(note_detail))
        .route("/notes/{id}/expand", get(expand_by_id))
        .route("/reindex", post(reindex))
        .route("/jobs/cancel", post(cancel_jobs))
        .route("/status", get(status))
        .route("/ai/health", get(ai_health))
        .route("/mcp/config", get(mcp_config).put(put_mcp_config))
        .route("/mcp/key", post(mcp_new_key))
        .route("/mcp/log", get(mcp_log))
        .layer(middleware::from_fn_with_state(state.clone(), auth))
        .layer(cors)
        // /mcp has its own key and switch, checked in the handler; the
        // readers' access key doesn't open it.
        .route("/mcp", post(mcp_endpoint).get(mcp_get).delete(mcp_get))
        .with_state(state)
}

// ------------------------------------------------------------------ MCP

fn mcp_config_json(c: &crate::mcp::McpConfig) -> Value {
    json!({"enabled": c.enabled, "key": c.key, "level": c.level.as_str()})
}

async fn mcp_config(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(mcp_config_json(&crate::mcp::config(&st.db)?)))
}

#[derive(Deserialize)]
struct McpPatch {
    enabled: Option<bool>,
    level: Option<String>,
}

async fn put_mcp_config(State(st): State<AppState>, Json(p): Json<McpPatch>) -> ApiResult<Json<Value>> {
    let level = match p.level.as_deref() {
        None => None,
        Some(l) => Some(crate::mcp::Level::parse(l).ok_or_else(|| err(422, "level must be editions, summaries or full"))?),
    };
    Ok(Json(mcp_config_json(&crate::mcp::update(&st.db, p.enabled, level)?)))
}

async fn mcp_new_key(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(mcp_config_json(&crate::mcp::rotate_key(&st.db)?)))
}

async fn mcp_log(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    let calls: Vec<Value> = st
        .db
        .recent_mcp_calls(50)?
        .into_iter()
        .map(|(at, tool, args, ok)| json!({"at": at, "tool": tool, "args": args, "ok": ok}))
        .collect();
    Ok(Json(json!({"calls": calls})))
}

/// Checks the MCP switch and key. 404 when off, so a scan can't tell it's there.
fn mcp_gate(st: &AppState, h: &HeaderMap) -> Result<(), Response> {
    let cfg = crate::mcp::config(&st.db).map_err(|e| ApiError::from(e).into_response())?;
    if !cfg.enabled {
        return Err(StatusCode::NOT_FOUND.into_response());
    }
    let given = h
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .or_else(|| h.get("x-againpage-key").and_then(|v| v.to_str().ok()));
    match (cfg.key.as_deref(), given) {
        (Some(k), Some(g)) if same(k, g.trim()) => Ok(()),
        _ => Err((StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "Bearer")], "MCP key missing or wrong").into_response()),
    }
}

async fn mcp_endpoint(State(st): State<AppState>, h: HeaderMap, body: String) -> Response {
    if let Err(r) = mcp_gate(&st, &h) {
        return r;
    }
    let msg: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(_) => return (StatusCode::BAD_REQUEST, Json(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error"}}))).into_response(),
    };
    // Batches (older protocol versions) are answered item by item.
    if let Some(items) = msg.as_array() {
        let mut out = vec![];
        for m in items {
            if let Some(r) = crate::mcp::handle(&st.db, m).await {
                out.push(r);
            }
        }
        return if out.is_empty() { StatusCode::ACCEPTED.into_response() } else { Json(Value::Array(out)).into_response() };
    }
    match crate::mcp::handle(&st.db, &msg).await {
        Some(r) => Json(r).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

/// No server-sent stream and no sessions: GET/DELETE aren't supported.
async fn mcp_get(State(st): State<AppState>, h: HeaderMap) -> Response {
    if let Err(r) = mcp_gate(&st, &h) {
        return r;
    }
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}

/// Constant-time-ish comparison so the key can't be guessed byte by byte.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn auth(State(st): State<AppState>, req: Request, next: Next) -> Response {
    let Some(token) = st.token.as_deref() else { return next.run(req).await };
    if req.method() == axum::http::Method::OPTIONS || req.uri().path() == "/health" {
        return next.run(req).await;
    }
    let h = req.headers();
    let from_header = h
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .or_else(|| h.get("x-againpage-key").and_then(|v| v.to_str().ok()));
    let from_query = req.uri().query().and_then(|q| {
        q.split('&').find_map(|kv| kv.strip_prefix("key=")).map(|v| urlencoding::decode(v).map(|c| c.into_owned()).unwrap_or_default())
    });
    let ok = from_header.is_some_and(|k| same(k, token)) || from_query.is_some_and(|k| same(&k, token));
    if ok {
        next.run(req).await
    } else {
        err(401, "This Againpage needs an access key. Pair this device again from the main device's settings.").into_response()
    }
}

// ------------------------------------------------------------------ issues

fn issue_json(row: &IssueRow) -> Value {
    json!({
        "id": row.id.to_string(),
        "issue_no": row.issue_no,
        "issue_date": row.issue_date.format("%Y-%m-%d").to_string(),
        "reading_min": row.reading_min,
        "theme_label": row.theme_label.clone().unwrap_or_default(),
        "content": row.content,
        "reasons": row.reasons,
        "cost_usd": row.cost_usd,
    })
}

fn parse_id(s: &str, what: &str) -> ApiResult<Uuid> {
    Uuid::parse_str(s).map_err(|_| err(404, format!("{what} not found")))
}

async fn trigger(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    if st.db.active_job_types()?.iter().any(|t| t == "generate") {
        return Err(err(409, "an edition is already being composed"));
    }
    if st.db.theme_count()? == 0 {
        return Err(err(409, "Your notes aren't indexed yet. Index them first, then ask for an edition."));
    }
    let id = st.db.enqueue("generate", &json!({}))?;
    Ok(Json(json!({"job_id": id.to_string()})))
}

async fn today(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    let row = st.db.latest_issue()?.ok_or_else(|| err(404, "no issue yet"))?;
    Ok(Json(issue_json(&row)))
}

async fn get_issue(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let row = st.db.issue(parse_id(&id, "issue")?)?.ok_or_else(|| err(404, "not found"))?;
    Ok(Json(issue_json(&row)))
}

#[derive(Deserialize)]
struct FlagsPatch {
    active: Option<bool>,
    favorite: Option<bool>,
}

async fn set_issue_flags(State(st): State<AppState>, Path(id): Path<String>, Json(p): Json<FlagsPatch>) -> ApiResult<Json<Value>> {
    let row = st.db.set_issue_flags(parse_id(&id, "issue")?, p.active, p.favorite)?.ok_or_else(|| err(404, "issue not found"))?;
    Ok(Json(json!({"id": row.id.to_string(), "active": row.active, "favorite": row.favorite})))
}

fn group_label(d: NaiveDate, today: NaiveDate) -> String {
    if (today - d).num_days() < 7 {
        "This week".into()
    } else {
        format!("Earlier in {}", d.format("%B"))
    }
}

async fn archive(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    let rows = st.db.list_issues()?;
    let ratings = st.db.review_ratings()?;
    let today = rows.first().map(|r| r.issue_date).unwrap_or_else(|| Utc::now().date_naive());
    let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
    for r in &rows {
        let c: Option<IssueContent> = serde_json::from_value(r.content.clone()).ok();
        let item = json!({
            "id": r.id.to_string(), "issue_no": r.issue_no, "date": r.issue_date.format("%Y-%m-%d").to_string(),
            "title": c.as_ref().map(|c| c.title.clone()).unwrap_or_default(),
            "dek": c.as_ref().map(|c| c.standfirst.clone()).unwrap_or_default(),
            "tags": [], "reading_min": r.reading_min, "active": r.active, "favorite": r.favorite,
            "rating": ratings.get(&r.id),
        });
        let label = group_label(r.issue_date, today);
        match groups.iter_mut().find(|(l, _)| *l == label) {
            Some((_, items)) => items.push(item),
            None => groups.push((label, vec![item])),
        }
    }
    Ok(Json(json!({
        "groups": groups.into_iter().map(|(label, items)| json!({"label": label, "items": items})).collect::<Vec<_>>(),
        "total": rows.len(),
    })))
}

// ----------------------------------------------------------------- reviews

const SECTIONS: [&str; 7] = ["lead", "connections", "summaries", "questions", "apply", "wildcard", "forgotten"];

fn review_out(row: &IssueRow, saved: Option<Value>) -> Value {
    let mut out = json!({
        "issue_id": row.id.to_string(), "reviewed": saved.is_some(),
        "theme_label": row.theme_label.clone().unwrap_or_default(),
        "rating": null, "theme_verdict": null, "theme_rename": null,
        "sections": {}, "connections": [], "note": null, "updated_at": null,
    });
    if let Some(s) = saved {
        for k in ["rating", "theme_verdict", "theme_rename", "sections", "connections", "note", "updated_at"] {
            out[k] = s[k].clone();
        }
    }
    out
}

fn validate_review(v: &Value) -> Result<Value, String> {
    let o = v.as_object().ok_or("review must be an object")?;
    if let Some(r) = o.get("rating").filter(|r| !r.is_null()) {
        let r = r.as_i64().ok_or("rating must be a number")?;
        if !(1..=5).contains(&r) {
            return Err("rating must be between 1 and 5".into());
        }
    }
    if let Some(t) = o.get("theme_verdict").filter(|t| !t.is_null()) {
        if !["spot_on", "partly", "off"].contains(&t.as_str().unwrap_or("")) {
            return Err("theme_verdict must be spot_on, partly or off".into());
        }
    }
    if o.get("theme_rename").and_then(|t| t.as_str()).is_some_and(|t| t.chars().count() > 120) {
        return Err("theme_rename is too long (120 characters max)".into());
    }
    if o.get("note").and_then(|t| t.as_str()).is_some_and(|t| t.chars().count() > 2000) {
        return Err("note is too long (2000 characters max)".into());
    }
    let mut sections = Map::new();
    if let Some(s) = o.get("sections").and_then(|s| s.as_object()) {
        for (k, v) in s {
            if !SECTIONS.contains(&k.as_str()) {
                return Err(format!("unknown section {k}"));
            }
            match v.as_i64() {
                Some(1) | Some(-1) => {
                    sections.insert(k.clone(), v.clone());
                }
                _ => return Err(format!("section {k} must be 1 or -1")),
            }
        }
    }
    let mut conns = Vec::new();
    for c in o.get("connections").and_then(|c| c.as_array()).cloned().unwrap_or_default() {
        let verdict = c.get("verdict").cloned().unwrap_or(Value::Null);
        if !verdict.is_null() && !["good", "not_really", "knew_it"].contains(&verdict.as_str().unwrap_or("")) {
            return Err("connection verdict must be good, not_really or knew_it".into());
        }
        conns.push(json!({"a": c["a"].as_str().unwrap_or(""), "b": c["b"].as_str().unwrap_or(""), "verdict": verdict}));
    }
    Ok(json!({
        "rating": o.get("rating").cloned().unwrap_or(Value::Null),
        "theme_verdict": o.get("theme_verdict").cloned().unwrap_or(Value::Null),
        "theme_rename": o.get("theme_rename").cloned().unwrap_or(Value::Null),
        "sections": sections, "connections": conns,
        "note": o.get("note").cloned().unwrap_or(Value::Null),
    }))
}

async fn get_review(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let row = st.db.issue(parse_id(&id, "issue")?)?.ok_or_else(|| err(404, "not found"))?;
    Ok(Json(review_out(&row, st.db.review(row.id)?)))
}

async fn put_review(State(st): State<AppState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    let row = st.db.issue(parse_id(&id, "issue")?)?.ok_or_else(|| err(404, "not found"))?;
    let review = validate_review(&body).map_err(|m| err(422, m))?;
    let saved = st.db.save_review(&row, &review)?;
    let row = st.db.issue(row.id)?.unwrap_or(row); // theme may have been renamed
    Ok(Json(review_out(&row, Some(saved))))
}

// ---------------------------------------------------------------- settings

fn note_count(s: &Settings) -> usize {
    if s.vault_paths.is_empty() {
        0
    } else {
        vault::scan_vaults(&s.vault_paths, &s.effective_excludes()).len()
    }
}

fn settings_json(s: &Settings) -> Value {
    json!({
        "vault_paths": s.vault_paths, "excluded_paths": s.excluded_paths,
        "profile_text": s.profile_text.clone().unwrap_or_default(),
        "cadence_days": s.cadence_days, "delivery_time": runner::delivery_time(s).format("%H:%M").to_string(),
        "timezone": s.timezone, "reading_min": s.reading_min, "notes_per_issue": s.notes_per_issue,
        "provider": s.provider, "ollama_endpoint": s.ollama_endpoint,
        "embed_model": s.embed_model.clone().unwrap_or_default(),
        "summary_model": s.summary_model.clone().unwrap_or_default(),
        "writer_model": s.writer_model.clone().unwrap_or_default(),
        "writer_prompt": s.writer_prompt.clone().unwrap_or_default(),
        "note_expand_prompt": s.note_expand_prompt.clone().unwrap_or_default(),
        "note_expand_words": s.note_expand_words, "sync_interval_minutes": s.sync_interval_minutes,
        "vault_note_count": note_count(s),
        "has_openrouter_key": s.openrouter_key.as_deref().is_some_and(|k| !k.is_empty()),
        "has_ollama_key": s.ollama_key.as_deref().is_some_and(|k| !k.is_empty()),
        "engine_version": ENGINE_VERSION, "min_reader_version": MIN_READER_VERSION,
        "model_timeout_seconds": effective_model_timeout(s),
        "editions_folder": s.editions_folder.clone().unwrap_or_default(),
        "monthly_budget_usd": s.monthly_budget_usd,
    })
}

async fn get_settings(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    Ok(Json(settings_json(&st.db.settings()?)))
}

/// Apply a partial update. Unknown keys are ignored (like the Python engine);
/// wrong types are a 422.
pub fn apply_settings_patch(cur: &Settings, patch: &Map<String, Value>) -> Result<Settings, String> {
    let mut v = serde_json::to_value(cur).map_err(|e| e.to_string())?;
    let obj = v.as_object_mut().unwrap();
    for (k, val) in patch {
        if !obj.contains_key(k) {
            continue;
        }
        let mut val = val.clone();
        match k.as_str() {
            "timezone" => {
                let tz = val.as_str().unwrap_or("");
                if tz.parse::<chrono_tz::Tz>().is_err() {
                    return Err(format!("unknown timezone: '{tz}'"));
                }
            }
            "sync_interval_minutes" => {
                let m = val.as_i64().ok_or("sync_interval_minutes must be a number")?;
                val = json!(runner::clamp_sync_interval(m));
            }
            "model_timeout_seconds" => {
                let n = match &val {
                    Value::Null => None,
                    Value::String(s) if s.is_empty() => None,
                    Value::String(s) => Some(s.parse::<i64>().map_err(|_| "model_timeout_seconds must be a number of seconds")?),
                    other => Some(other.as_f64().ok_or("model_timeout_seconds must be a number of seconds")? as i64),
                };
                val = json!(clamp_model_timeout(n));
            }
            "delivery_time" => {
                let t = val.as_str().unwrap_or("");
                let parsed = chrono::NaiveTime::parse_from_str(t, "%H:%M")
                    .or_else(|_| chrono::NaiveTime::parse_from_str(t, "%H:%M:%S"))
                    .map_err(|_| format!("delivery_time must be HH:MM, got '{t}'"))?;
                val = json!(parsed.format("%H:%M").to_string());
            }
            // Empty strings for optional text mean "use the default".
            "embed_model" | "summary_model" | "writer_model" | "writer_prompt" | "note_expand_prompt" | "editions_folder"
            | "profile_text"
                if val.as_str() == Some("") =>
            {
                val = Value::Null;
            }
            _ => {}
        }
        obj.insert(k.clone(), val);
    }
    serde_json::from_value(v).map_err(|e| format!("invalid settings: {e}"))
}

async fn put_settings(State(st): State<AppState>, Json(patch): Json<Map<String, Value>>) -> ApiResult<Json<Value>> {
    let cur = st.db.settings()?;
    let next = apply_settings_patch(&cur, &patch).map_err(|m| err(422, m))?;
    st.db.save_settings(&next)?;
    Ok(Json(settings_json(&next)))
}

#[derive(Deserialize)]
struct ProviderTest {
    provider: String,
    ollama_endpoint: String,
    embed_model: String,
    summary_model: String,
    writer_model: String,
}

async fn provider_test(State(st): State<AppState>, Json(req): Json<ProviderTest>) -> ApiResult<Json<Value>> {
    let mut s = st.db.settings()?;
    s.provider = req.provider;
    s.ollama_endpoint = req.ollama_endpoint;
    let models: Vec<String> = [req.embed_model, req.summary_model, req.writer_model]
        .into_iter()
        .filter(|m| !m.is_empty())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let h = Provider::new(&s, Some(st.db.clone())).health(&models).await;
    Ok(Json(serde_json::to_value(h).unwrap()))
}

async fn prompt_defaults() -> Json<Value> {
    Json(json!({"writer": prompts::WRITER_VOICE, "note_expand": prompts::NOTE_EXPAND_VOICE}))
}

async fn vault_status(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    let s = st.db.settings()?;
    Ok(Json(json!({"vault_paths": s.vault_paths, "note_count": note_count(&s), "scanned_at": Utc::now().to_rfc3339()})))
}

// ------------------------------------------------------------------- notes

fn library_json(r: &LibraryRow, roots: &[String]) -> Value {
    json!({
        "id": r.id.to_string(), "title": r.title, "vault_path": r.vault_path,
        "summary": r.summary.clone().unwrap_or_default(), "tags": r.tags,
        "themes": r.themes.iter().map(|(id, l)| json!({"id": id.to_string(), "label": l})).collect::<Vec<_>>(),
        "link_count": r.link_count, "updated_at": r.updated_at,
        "featured_issue_no": r.featured_issue_no, "featured_date": r.featured_date,
        "has_summary": r.has_summary, "substantive": r.substantive,
        "obsidian_url": vault::obsidian_url(roots, &r.vault_path),
    })
}

async fn library(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    let roots = st.db.settings()?.vault_paths;
    let notes: Vec<Value> = st.db.library()?.iter().map(|r| library_json(r, &roots)).collect();
    Ok(Json(json!({"total": notes.len(), "notes": notes})))
}

fn items(notes: &[Note]) -> Vec<Item<'_>> {
    notes
        .iter()
        .filter_map(|n| n.embedding.as_deref().map(|e| Item { id: n.id, folder: cluster::folder_of(&n.vault_path), embedding: e }))
        .collect()
}

async fn note_detail(State(st): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let id = parse_id(&id, "note")?;
    let note = st.db.note_by_id(id)?.ok_or_else(|| err(404, "note not found"))?;
    let roots = st.db.settings()?.vault_paths;
    let row = st.db.library()?.into_iter().find(|r| r.id == id).ok_or_else(|| err(404, "note not found"))?;
    let links = st.db.note_links(id)?;
    let linked: HashSet<Uuid> = links.iter().map(|l| l.0).collect();
    let mut similar = Vec::new();
    if let Some(e) = note.embedding.as_deref() {
        let mut scored: Vec<(f32, Note)> = st
            .db
            .active_notes()?
            .into_iter()
            .filter(|n| n.id != id && !linked.contains(&n.id))
            .filter_map(|n| n.embedding.as_deref().map(|ne| cluster::cosine(e, ne)).map(|s| (s, n)))
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        similar = scored.into_iter().take(3).map(|(_, n)| json!({"id": n.id.to_string(), "title": n.title})).collect();
    }
    let mut out = library_json(&row, &roots);
    out["links"] = json!(links.iter().map(|(i, t)| json!({"id": i.to_string(), "title": t})).collect::<Vec<_>>());
    out["similar"] = json!(similar);
    Ok(Json(out))
}

async fn graph(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    let lib = st.db.library()?;
    let themes = st.db.theme_counts()?;
    let nodes: Vec<Value> = lib
        .iter()
        .map(|r| {
            json!({"id": r.id.to_string(), "title": r.title, "theme_id": r.themes.first().map(|t| t.0.to_string()),
                   "link_count": r.link_count, "updated_at": r.updated_at, "substantive": r.substantive})
        })
        .collect();
    let mut pairs: HashSet<(Uuid, Uuid)> = HashSet::new();
    for l in st.db.links()? {
        pairs.insert(crate::db::ordered(l.src, l.dst));
    }
    // Similar-but-never-linked: each note's 4 nearest, keeping 2 unlinked per note.
    let notes = st.db.active_notes()?;
    let nn = cluster::nearest_neighbours(&items(&notes), 4);
    let mut best: HashMap<(Uuid, Uuid), f32> = HashMap::new();
    for (a, list) in &nn {
        let mut kept = 0;
        for (b, sim) in list {
            let pair = crate::db::ordered(*a, *b);
            if pairs.contains(&pair) || kept >= 2 {
                continue;
            }
            kept += 1;
            let e = best.entry(pair).or_insert(f32::MIN);
            *e = e.max(*sim);
        }
    }
    let mut similar: Vec<((Uuid, Uuid), f32)> = best.into_iter().collect();
    similar.sort_by(|x, y| y.1.total_cmp(&x.1));
    Ok(Json(json!({
        "themes": themes.iter().map(|(id, l, c)| json!({"id": id.to_string(), "label": l, "count": c})).collect::<Vec<_>>(),
        "nodes": nodes,
        "links": pairs.iter().map(|(a, b)| json!({"a": a.to_string(), "b": b.to_string(), "score": null})).collect::<Vec<_>>(),
        "similar": similar.iter().map(|((a, b), s)| json!({"a": a.to_string(), "b": b.to_string(),
            "score": ((*s as f64) * 10000.0).round() / 10000.0})).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct ExpandQ {
    title: Option<String>,
    #[serde(default)]
    force: bool,
}

async fn expand_by_title(State(st): State<AppState>, Query(q): Query<ExpandQ>) -> ApiResult<Json<Value>> {
    let note = st.db.note_by_title(q.title.as_deref().unwrap_or(""))?.ok_or_else(|| err(404, "note not found"))?;
    expand(st, note, q.force).await
}

async fn expand_by_id(State(st): State<AppState>, Path(id): Path<String>, Query(q): Query<ExpandQ>) -> ApiResult<Json<Value>> {
    let note = st.db.note_by_id(parse_id(&id, "note")?)?.ok_or_else(|| err(404, "note not found"))?;
    expand(st, note, q.force).await
}

/// The saved long summary when still valid, else a fresh one (saved). One
/// generation per note at a time; a repeat tap joins the running one. On the
/// deadline the request answers "still writing" and the summary is saved when
/// it finishes.
async fn expand(st: AppState, note: Note, force: bool) -> ApiResult<Json<Value>> {
    use sha2::{Digest, Sha256};
    let s = st.db.settings()?;
    let model = s.summary_model.clone().unwrap_or_default();
    let words = s.note_expand_words;
    let prompt_hash: String = hex::encode(Sha256::digest(s.note_expand_prompt.as_deref().unwrap_or("").as_bytes()))[..16].to_string();
    let out = |text: &str, at: &str, cached: bool| {
        Json(json!({"id": note.id.to_string(), "title": note.title, "text": text, "model": model,
                    "words": words, "generated_at": at, "cached": cached}))
    };
    if let Some((h, m, w, p, text, at)) = st.db.expansion(note.id)? {
        if !force && h == note.content_hash && m == model && w == words && p == prompt_hash {
            return Ok(out(&text, &at, true));
        }
    }
    let key = format!("{}|{}|{}|{}|{}", note.id, note.content_hash, model, words, prompt_hash);
    let mut rx = {
        let mut map = st.inflight.lock().unwrap();
        let running = map.get(&key).filter(|rx| rx.borrow().is_none()).cloned();
        match running {
            Some(rx) => rx,
            None => {
                let (tx, rx) = watch::channel(None);
                map.insert(key.clone(), rx.clone());
                let (db, s2, n2, model2, ph, inflight, key2) =
                    (st.db.clone(), s.clone(), note.clone(), model.clone(), prompt_hash.clone(), st.inflight.clone(), key.clone());
                tokio::spawn(async move {
                    let body = std::fs::read(&n2.vault_path)
                        .map(|b| String::from_utf8_lossy(&b).into_owned())
                        .unwrap_or_else(|_| n2.summary.clone().unwrap_or_default());
                    let res: ExpandResult = match Provider::new(&s2, Some(db.clone())).expand_note(&n2.title, &body).await {
                        Ok(text) => match db.save_expansion(n2.id, &n2.content_hash, &model2, s2.note_expand_words, &ph, &text) {
                            Ok(at) => Ok((text, at)),
                            Err(e) => Err((500, format!("{e:#}"))),
                        },
                        Err(e) => {
                            let t = effective_model_timeout(&s2);
                            let pe = e.downcast_ref::<crate::providers::ProviderError>();
                            if pe.is_some_and(|p| p.timeout) {
                                Err((504, format!("The summary model stopped responding (no reply within {t} s). Try again, or pick a faster summary model in Settings.")))
                            } else {
                                Err((502, e.to_string().chars().take(300).collect()))
                            }
                        }
                    };
                    let _ = tx.send(Some(res));
                    inflight.lock().unwrap().remove(&key2);
                });
                rx
            }
        }
    };
    let deadline = Duration::from_secs(effective_model_timeout(&s) as u64);
    let waited = tokio::time::timeout(deadline, async {
        loop {
            if let Some(r) = rx.borrow().clone() {
                return r;
            }
            if rx.changed().await.is_err() {
                return Err((500, "the summary task stopped unexpectedly".into()));
            }
        }
    })
    .await;
    match waited {
        Ok(Ok((text, at))) => Ok(out(&text, &at, false)),
        Ok(Err((code, msg))) => Err(err(code, msg)),
        Err(_) => Err(err(
            504,
            format!(
                "The summary model is still writing after {} s. It will be saved when it finishes — open this note again in a minute, or raise the AI generation timeout in Settings.",
                deadline.as_secs()
            ),
        )),
    }
}

// --------------------------------------------------------------- jobs/status

#[derive(Deserialize)]
struct ReindexQ {
    #[serde(default)]
    force: bool,
}

async fn reindex(State(st): State<AppState>, Query(q): Query<ReindexQ>) -> ApiResult<Json<Value>> {
    if st.db.settings()?.vault_paths.is_empty() {
        return Err(err(409, "no notes folder set"));
    }
    let id = st.db.enqueue("ingest", &if q.force { json!({"force": true}) } else { json!({}) })?;
    Ok(Json(json!({"job_id": id.to_string()})))
}

#[derive(Deserialize)]
struct CancelQ {
    #[serde(rename = "type")]
    kind: String,
}

async fn cancel_jobs(State(st): State<AppState>, Query(q): Query<CancelQ>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"cancelled": st.db.cancel_jobs(&q.kind)?})))
}

/// Health of the AI side, from the call log: is it failing, since when, why,
/// and what it has cost this month.
fn ai_summary(db: &Db, s: &Settings) -> anyhow::Result<Value> {
    let calls = db.recent_ai_calls(20)?;
    let mut consecutive = 0;
    for c in &calls {
        if c.3 {
            break;
        }
        consecutive += 1;
    }
    let failing_since = if consecutive > 0 { calls.get(consecutive - 1).map(|c| c.0.clone()) } else { None };
    let last_error = calls.iter().find(|c| !c.3).and_then(|c| c.4.clone());
    let now = Utc::now();
    let month_start = chrono::NaiveDate::from_ymd_opt(now.year(), now.month(), 1).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc();
    let month = db.spend_since(&month_start.to_rfc3339())?;
    let gen_failed = db.recent_jobs("generate", 1)?.first().filter(|j| j.0 == "failed").map(|j| j.1.clone());
    let failing = consecutive >= 3 || gen_failed.is_some();
    let budget = s.monthly_budget_usd.filter(|b| *b > 0.0);
    let mut warning = None;
    if failing {
        warning = Some(match gen_failed.flatten().or(last_error.clone()) {
            Some(e) => format!("AI calls are failing: {}", e.chars().take(240).collect::<String>()),
            None => "AI calls are failing.".into(),
        });
    } else if let Some(b) = budget {
        if month >= 0.8 * b {
            warning = Some(format!("You've used ${month:.2} of your ${b:.2} monthly AI budget."));
        }
    }
    Ok(json!({
        "ok": !failing, "consecutive_failures": consecutive, "failing_since": failing_since, "last_error": last_error,
        "month_spend_usd": (month * 10000.0).round() / 10000.0, "budget_usd": budget, "warning": warning,
    }))
}

async fn status(State(st): State<AppState>) -> ApiResult<Json<Value>> {
    let s = st.db.settings()?;
    let themes = st.db.theme_count()?;
    let notes = st.db.active_notes()?.len();
    let issues = st.db.list_issues()?;
    let latest = issues.first();
    let indexed = themes > 0;
    let next = if indexed { Some(runner::next_due(&s, Utc::now(), latest.map(|l| l.issue_date)).to_rfc3339()) } else { None };
    let sync = st.db.sync_state()?;
    Ok(Json(json!({
        "indexed": indexed, "theme_count": themes, "note_count": notes, "issue_count": issues.len(),
        "latest_issue_date": latest.map(|l| l.issue_date.format("%Y-%m-%d").to_string()),
        "next_edition_at": next, "delivery_time": runner::delivery_time(&s).format("%H:%M").to_string(),
        "cadence_days": s.cadence_days, "active_jobs": st.db.active_job_types()?,
        "synced": sync.as_ref().map(|x| x.1), "sync_failed": sync.as_ref().map(|x| x.2),
        "last_synced_at": sync.as_ref().map(|x| x.3.clone()),
        "ai": ai_summary(&st.db, &s)?,
    })))
}

/// `/status`'s AI section plus the OpenRouter key's credit limit (cached 10 min).
async fn ai_health(State(st): State<AppState>, _h: HeaderMap) -> ApiResult<Json<Value>> {
    let s = st.db.settings()?;
    let mut out = ai_summary(&st.db, &s)?;
    let cached = (*st.credits.lock().unwrap()).filter(|(t, _)| t.elapsed() < Duration::from_secs(600));
    let credits = match cached {
        Some((_, c)) => c,
        None => {
            let c = Provider::new(&s, None).openrouter_credits().await;
            *st.credits.lock().unwrap() = Some((std::time::Instant::now(), c));
            c
        }
    };
    if let Some((limit, used)) = credits {
        out["credits_limit_usd"] = json!(limit);
        out["credits_used_usd"] = json!(used);
        if let Some(l) = limit.filter(|l| *l > 0.0) {
            if used >= 0.9 * l && out["warning"].is_null() {
                out["warning"] = json!(format!(
                    "Your OpenRouter key has used ${used:.2} of its ${l:.2} limit. Editions stop when it runs out."
                ));
            }
        }
    }
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    for c in st.db.recent_ai_calls(200)? {
        if !c.3 {
            *by_kind.entry(c.1).or_default() += 1;
        }
    }
    out["recent_failures_by_kind"] = json!(by_kind);
    Ok(Json(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_patch_validates_and_normalises() {
        let cur = Settings::default();
        let p = |v: Value| v.as_object().unwrap().clone();
        let s = apply_settings_patch(&cur, &p(json!({"delivery_time": "06:30:00", "sync_interval_minutes": 5,
            "model_timeout_seconds": "600", "unknown": 1, "writer_model": ""})))
        .unwrap();
        assert_eq!(s.delivery_time, "06:30");
        assert_eq!(s.sync_interval_minutes, 30);
        assert_eq!(s.model_timeout_seconds, Some(600));
        assert_eq!(s.writer_model, None);
        assert!(apply_settings_patch(&cur, &p(json!({"timezone": "Mars/Base"}))).is_err());
        assert!(apply_settings_patch(&cur, &p(json!({"reading_min": "lots"}))).is_err());
        assert_eq!(apply_settings_patch(&cur, &p(json!({"model_timeout_seconds": null}))).unwrap().model_timeout_seconds, None);
    }

    #[test]
    fn review_validation() {
        assert!(validate_review(&json!({"rating": 6})).is_err());
        assert!(validate_review(&json!({"sections": {"lead": 2}})).is_err());
        assert!(validate_review(&json!({"sections": {"nope": 1}})).is_err());
        let ok = validate_review(&json!({"rating": 5, "sections": {"lead": -1},
            "connections": [{"a": "A", "b": "B", "verdict": "good"}]})).unwrap();
        assert_eq!(ok["connections"][0]["verdict"], "good");
    }

    #[test]
    fn archive_groups() {
        let d = |m, day| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
        assert_eq!(group_label(d(12, 9), d(12, 11)), "This week");
        assert_eq!(group_label(d(11, 1), d(12, 11)), "Earlier in November");
    }
}
