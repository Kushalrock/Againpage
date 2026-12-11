//! Model providers: OpenRouter, Ollama, or "custom" (route per model by an
//! `openrouter/` or `ollama/` prefix). Every call is logged with its cost and
//! outcome (`ai_calls`), which drives the health and spend alerts.

use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{anyhow, Result};
use regex::Regex;
use serde_json::{json, Value};

use crate::db::{AiCall, Db, Settings};
use crate::models::{NoteDigest, ProviderHealth};
use crate::prompts;

pub const OPENROUTER_BASE: &str = "https://openrouter.ai/api/v1";
pub const MODEL_TIMEOUT_MIN: i64 = 30;
pub const MODEL_TIMEOUT_MAX: i64 = 1800;

/// An HTTP error from a provider, kept typed so the job runner can tell a
/// permanent failure (bad key, no credits, unknown model) from a retryable one.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct ProviderError {
    pub status: Option<u16>,
    pub message: String,
    pub timeout: bool,
}

impl ProviderError {
    /// 4xx other than 429 can't succeed on retry.
    pub fn is_permanent(&self) -> bool {
        matches!(self.status, Some(s) if (400..500).contains(&s) && s != 429)
    }
}

/// Seconds the engine waits for one model call under these settings.
pub fn effective_model_timeout(s: &Settings) -> i64 {
    match s.model_timeout_seconds {
        Some(v) if v > 0 => v,
        _ if s.provider == "ollama" => 300,
        _ => 120,
    }
}

/// None/0 → provider default; else clamped to [30, 1800].
pub fn clamp_model_timeout(v: Option<i64>) -> Option<i64> {
    match v {
        None | Some(0) => None,
        Some(v) => Some(v.clamp(MODEL_TIMEOUT_MIN, MODEL_TIMEOUT_MAX)),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    OpenRouter,
    Ollama,
}

#[derive(Clone)]
pub struct Provider {
    settings: Settings,
    http: reqwest::Client,
    db: Option<Db>,
    openrouter_base: String,
}

/// Token counts and cost reported by the provider for one call.
#[derive(Default, Debug, Clone, Copy)]
pub struct Usage {
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub cost_usd: Option<f64>,
}

impl Provider {
    pub fn new(settings: &Settings, db: Option<Db>) -> Self {
        let t = effective_model_timeout(settings) as u64;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            // Per-read, like the Python engine: a slow model that keeps the
            // connection alive isn't cut off; a stalled one is.
            .read_timeout(Duration::from_secs(t))
            .user_agent(concat!("againpage/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("http client");
        Provider {
            settings: settings.clone(),
            http,
            db,
            openrouter_base: std::env::var("AGAINPAGE_OPENROUTER_BASE").unwrap_or_else(|_| OPENROUTER_BASE.into()),
        }
    }

    fn route<'a>(&self, model: &'a str) -> (Kind, &'a str) {
        match self.settings.provider.as_str() {
            "ollama" => (Kind::Ollama, model),
            "custom" => match model.split_once('/') {
                Some(("ollama", rest)) => (Kind::Ollama, rest),
                Some(("openrouter", rest)) => (Kind::OpenRouter, rest),
                _ => (Kind::OpenRouter, model),
            },
            _ => (Kind::OpenRouter, model),
        }
    }

    fn openrouter_key(&self) -> String {
        self.settings
            .openrouter_key
            .clone()
            .filter(|k| !k.is_empty())
            .or_else(|| std::env::var("OPENROUTER_API_KEY").ok())
            .unwrap_or_default()
    }

    fn ollama_key(&self) -> Option<String> {
        self.settings.ollama_key.clone().filter(|k| !k.is_empty()).or_else(|| std::env::var("OLLAMA_API_KEY").ok())
    }

    fn ollama_endpoint(&self) -> String {
        self.settings.ollama_endpoint.trim_end_matches('/').to_string()
    }

    fn log(&self, kind: &str, model: &str, res: &std::result::Result<Usage, String>) {
        let Some(db) = &self.db else { return };
        let call = match res {
            Ok(u) => AiCall {
                kind,
                model,
                ok: true,
                prompt_tokens: u.prompt_tokens,
                completion_tokens: u.completion_tokens,
                cost_usd: u.cost_usd,
                error: None,
            },
            Err(e) => AiCall { kind, model, ok: false, error: Some(e.clone()), ..Default::default() },
        };
        if let Err(e) = db.record_ai_call(&call) {
            tracing::warn!("couldn't record AI call: {e}");
        }
    }

    async fn post_json(&self, kind: Kind, url: &str, body: &Value, model: &str) -> Result<Value> {
        let mut req = self.http.post(url).json(body);
        match kind {
            Kind::OpenRouter => req = req.bearer_auth(self.openrouter_key()),
            Kind::Ollama => {
                if let Some(k) = self.ollama_key() {
                    req = req.bearer_auth(k)
                }
            }
        }
        let res = req.send().await.map_err(|e| ProviderError {
            status: None,
            timeout: e.is_timeout(),
            message: if e.is_timeout() {
                format!("{model} stopped responding")
            } else {
                format!("couldn't reach the model provider: {e}")
            },
        })?;
        let status = res.status();
        let text = res.text().await.map_err(|e| ProviderError { status: None, timeout: e.is_timeout(), message: e.to_string() })?;
        if !status.is_success() {
            let who = if kind == Kind::OpenRouter { "OpenRouter" } else { "Ollama" };
            return Err(ProviderError {
                status: Some(status.as_u16()),
                timeout: false,
                message: format!("{who} {} for model '{model}': {}", status.as_u16(), text.trim().chars().take(500).collect::<String>()),
            }
            .into());
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| anyhow!("bad JSON from the provider: {e}"))?;
        // OpenRouter can return 200 with an error object (e.g. upstream failure).
        if let Some(err) = v.get("error") {
            let code = err.get("code").and_then(|c| c.as_u64()).map(|c| c as u16);
            return Err(ProviderError {
                status: code,
                timeout: false,
                message: format!("provider error for model '{model}': {}", err.get("message").and_then(|m| m.as_str()).unwrap_or("unknown")),
            }
            .into());
        }
        Ok(v)
    }

    /// One chat completion → (text, usage). Logged under `log_kind`.
    pub async fn chat(&self, log_kind: &str, model: &str, system: &str, user: &str) -> Result<(String, Usage)> {
        let (kind, m) = self.route(model);
        let res: Result<(String, Usage)> = async {
            match kind {
                Kind::OpenRouter => {
                    let v = self
                        .post_json(
                            kind,
                            &format!("{}/chat/completions", self.openrouter_base),
                            &json!({"model": m, "usage": {"include": true},
                                    "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]}),
                            m,
                        )
                        .await?;
                    let text = v["choices"][0]["message"]["content"]
                        .as_str()
                        .ok_or_else(|| anyhow!("model '{m}' returned no text"))?
                        .to_string();
                    Ok((text, usage_of(&v)))
                }
                Kind::Ollama => {
                    let v = self
                        .post_json(
                            kind,
                            &format!("{}/api/chat", self.ollama_endpoint()),
                            &json!({"model": m, "stream": false,
                                    "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]}),
                            m,
                        )
                        .await?;
                    let text = v["message"]["content"].as_str().ok_or_else(|| anyhow!("model '{m}' returned no text"))?.to_string();
                    Ok((
                        text,
                        Usage {
                            prompt_tokens: v["prompt_eval_count"].as_i64(),
                            completion_tokens: v["eval_count"].as_i64(),
                            cost_usd: Some(0.0),
                        },
                    ))
                }
            }
        }
        .await;
        self.log(log_kind, model, &res.as_ref().map(|r| r.1).map_err(|e| e.to_string()));
        res
    }

    pub async fn summarize(&self, title: &str, body: &str) -> Result<(NoteDigest, Usage)> {
        let model = self.settings.summary_model.clone().unwrap_or_default();
        let (text, u) = self.chat("summarize", &model, prompts::PER_NOTE_SYSTEM, &prompts::per_note_user(title, body)).await?;
        let v = extract_json(&text)?;
        let d: NoteDigest = serde_json::from_value(v).map_err(|e| anyhow!("summary didn't match the expected shape: {e}"))?;
        Ok((d, u))
    }

    pub async fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let model = self.settings.embed_model.clone().unwrap_or_default();
        let (kind, m) = self.route(&model);
        let res: Result<(Vec<f32>, Usage)> = async {
            let v = match kind {
                Kind::OpenRouter => {
                    self.post_json(kind, &format!("{}/embeddings", self.openrouter_base), &json!({"model": m, "input": text}), m).await?
                }
                Kind::Ollama => {
                    self.post_json(kind, &format!("{}/api/embeddings", self.ollama_endpoint()), &json!({"model": m, "prompt": text}), m)
                        .await?
                }
            };
            let arr = if kind == Kind::OpenRouter { &v["data"][0]["embedding"] } else { &v["embedding"] };
            let e: Vec<f32> = arr
                .as_array()
                .ok_or_else(|| anyhow!("model '{m}' returned no embedding"))?
                .iter()
                .filter_map(|x| x.as_f64().map(|f| f as f32))
                .collect();
            if e.is_empty() {
                return Err(anyhow!("model '{m}' returned an empty embedding"));
            }
            Ok((e, if kind == Kind::OpenRouter { usage_of(&v) } else { Usage { cost_usd: Some(0.0), ..Default::default() } }))
        }
        .await;
        self.log("embed", &model, &res.as_ref().map(|r| r.1).map_err(|e| e.to_string()));
        res.map(|r| r.0)
    }

    /// Write an edition from its payload → (raw JSON object, usage).
    pub async fn write(&self, payload: &Value) -> Result<(Value, Usage)> {
        let model = writer_model(&self.settings);
        let wc = payload["target_word_count"].as_i64().unwrap_or(1200);
        let system = prompts::compose_writer_system(self.settings.writer_prompt.as_deref(), wc);
        let (text, u) = self.chat("write", &model, &system, &prompts::writer_user(payload)).await?;
        Ok((extract_json(&text)?, u))
    }

    pub async fn expand_note(&self, title: &str, body: &str) -> Result<String> {
        let model = self.settings.summary_model.clone().unwrap_or_default();
        let system = prompts::compose_note_expand_system(self.settings.note_expand_prompt.as_deref(), self.settings.note_expand_words);
        Ok(self.chat("expand", &model, &system, &prompts::note_expand_user(title, body)).await?.0)
    }

    /// A short theme name from its members' titles, summaries and tags.
    pub async fn label(&self, members_block: &str) -> Result<String> {
        let model = self.settings.summary_model.clone().unwrap_or_default();
        let (text, _) = self.chat("label", &model, prompts::LABEL_SYSTEM, &prompts::label_user(members_block)).await?;
        let v = extract_json(&text)?;
        let label = v["summary"].as_str().unwrap_or("").trim().trim_matches('"').to_string();
        if label.is_empty() {
            return Err(anyhow!("the summary model returned an empty theme name"));
        }
        Ok(label.chars().take(80).collect())
    }

    /// Can each model be reached? OpenRouter: a one-word ping. Ollama: list tags.
    pub async fn health(&self, models: &[String]) -> ProviderHealth {
        let mut results = BTreeMap::new();
        let mut reachable = false;
        let mut detail = String::new();
        for full in models {
            let (kind, m) = self.route(full);
            let ok = match kind {
                Kind::OpenRouter => match self.chat("test", full, "ping", "reply with 'ok'").await {
                    Ok(_) => {
                        reachable = true;
                        true
                    }
                    Err(e) => {
                        if e.downcast_ref::<ProviderError>().is_some_and(|p| p.status.is_some()) {
                            reachable = true;
                        }
                        detail = e.to_string().chars().take(200).collect();
                        false
                    }
                },
                Kind::Ollama => {
                    let mut req = self.http.get(format!("{}/api/tags", self.ollama_endpoint()));
                    if let Some(k) = self.ollama_key() {
                        req = req.bearer_auth(k);
                    }
                    match req.send().await.and_then(|r| r.error_for_status()) {
                        Ok(r) => {
                            reachable = true;
                            let v: Value = r.json().await.unwrap_or(json!({}));
                            v["models"].as_array().is_some_and(|a| a.iter().any(|x| x["name"].as_str() == Some(m)))
                        }
                        Err(e) => {
                            detail = e.to_string().chars().take(200).collect();
                            false
                        }
                    }
                }
            };
            results.insert(full.clone(), ok);
        }
        ProviderHealth { ok: !models.is_empty() && results.values().all(|v| *v), reachable, models: results, detail }
    }

    /// OpenRouter key's credit limit and usage (USD), when the key has a limit.
    pub async fn openrouter_credits(&self) -> Option<(Option<f64>, f64)> {
        if self.settings.provider == "ollama" || self.openrouter_key().is_empty() {
            return None;
        }
        let r = self.http.get(format!("{}/key", self.openrouter_base)).bearer_auth(self.openrouter_key()).send().await.ok()?;
        let v: Value = r.error_for_status().ok()?.json().await.ok()?;
        Some((v["data"]["limit"].as_f64(), v["data"]["usage"].as_f64().unwrap_or(0.0)))
    }
}

pub fn writer_model(s: &Settings) -> String {
    s.writer_model.clone().filter(|m| !m.is_empty()).unwrap_or_else(|| "anthropic/claude-sonnet-4.6".into())
}

fn usage_of(v: &Value) -> Usage {
    let u = &v["usage"];
    Usage { prompt_tokens: u["prompt_tokens"].as_i64(), completion_tokens: u["completion_tokens"].as_i64(), cost_usd: u["cost"].as_f64() }
}

static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)```(?:json)?\s*(\{.*\})\s*```").unwrap());

/// Pull the JSON object out of a model reply: code fences and stray prose are
/// tolerated, and raw newlines/tabs inside strings (which writer models emit
/// all the time) are escaped before parsing.
pub fn extract_json(text: &str) -> Result<Value> {
    let text = text.trim();
    let mut cand = FENCE.captures(text).map(|c| c[1].to_string()).unwrap_or_else(|| text.to_string());
    if !cand.trim_start().starts_with('{') {
        if let (Some(s), Some(e)) = (cand.find('{'), cand.rfind('}')) {
            if e > s {
                cand = cand[s..=e].to_string();
            }
        }
    }
    serde_json::from_str(&escape_controls_in_strings(&cand)).map_err(|e| anyhow!("the model's reply wasn't valid JSON: {e}"))
}

fn escape_controls_in_strings(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let (mut in_str, mut esc) = (false, false);
    for ch in s.chars() {
        if in_str {
            if esc {
                esc = false;
                out.push(ch);
                continue;
            }
            match ch {
                '\\' => {
                    esc = true;
                    out.push(ch)
                }
                '"' => {
                    in_str = false;
                    out.push(ch)
                }
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                c => out.push(c),
            }
        } else {
            if ch == '"' {
                in_str = true;
            }
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_json_tolerates_fences_prose_and_raw_newlines() {
        let v = extract_json("Sure!\n```json\n{\"a\": \"line1\nline2\", \"b\": [1]}\n```").unwrap();
        assert_eq!(v["a"], "line1\nline2");
        let v = extract_json("here you go: {\"x\": \"tab\there\"} thanks").unwrap();
        assert_eq!(v["x"], "tab\there");
        assert!(extract_json("no json at all").is_err());
        let v = extract_json(r#"{"q": "she said \"hi\"\n"}"#).unwrap();
        assert_eq!(v["q"], "she said \"hi\"\n");
    }

    #[test]
    fn timeouts() {
        let mut s = Settings::default();
        assert_eq!(effective_model_timeout(&s), 120);
        s.provider = "ollama".into();
        assert_eq!(effective_model_timeout(&s), 300);
        s.model_timeout_seconds = Some(600);
        assert_eq!(effective_model_timeout(&s), 600);
        assert_eq!(clamp_model_timeout(Some(5)), Some(30));
        assert_eq!(clamp_model_timeout(Some(0)), None);
        assert_eq!(clamp_model_timeout(Some(99999)), Some(1800));
    }

    #[test]
    fn routing() {
        let s = Settings { provider: "custom".into(), ..Default::default() };
        let p = Provider::new(&s, None);
        assert_eq!(p.route("ollama/llama3"), (Kind::Ollama, "llama3"));
        assert_eq!(p.route("openrouter/x/y"), (Kind::OpenRouter, "x/y"));
        assert_eq!(p.route("x/y"), (Kind::OpenRouter, "x/y"));
    }

    #[test]
    fn permanent_errors() {
        let e = |s| ProviderError { status: Some(s), message: String::new(), timeout: false };
        assert!(e(402).is_permanent());
        assert!(e(401).is_permanent());
        assert!(!e(429).is_permanent());
        assert!(!e(503).is_permanent());
    }
}
