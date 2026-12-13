//! Againpage engine.
//!
//! One engine for both ways of running Againpage:
//! - inside the desktop app, when a device is the "main device" (its notes
//!   live there), and
//! - headless as `againpage-server` on an always-on machine.
//!
//! Either way it serves the same HTTP API the reader uses, keeps everything in
//! one SQLite file, and runs the indexing / theme / edition jobs in the
//! background of the same process.

pub mod api;
pub mod cluster;
pub mod db;
pub mod import;
pub mod mcp;
pub mod models;
pub mod pipeline;
pub mod prompts;
pub mod providers;
pub mod runner;
pub mod selection;
pub mod vault;

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result};

pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Oldest reader build this engine works with. Bumped only on a breaking API change.
pub const MIN_READER_VERSION: &str = "0.1.0";

pub struct Config {
    /// Folder holding `againpage.db`.
    pub data_dir: PathBuf,
    pub bind: SocketAddr,
    /// When set, every request except `/health` must carry this key.
    pub token: Option<String>,
}

/// A running engine: the database it uses and the address it listens on.
pub struct Running {
    pub db: db::Db,
    pub addr: SocketAddr,
    pub server: tokio::task::JoinHandle<()>,
    pub runner: tokio::task::JoinHandle<()>,
}

impl Running {
    pub fn stop(&self) {
        self.server.abort();
        self.runner.abort();
    }
}

pub fn open_db(data_dir: &std::path::Path) -> Result<db::Db> {
    db::Db::open(&data_dir.join("againpage.db"))
}

/// Themes built with older grouping rules are rebuilt once (no AI calls for
/// themes whose members don't change; new groups get a name).
fn rebuild_themes_if_rules_changed(db: &db::Db) -> Result<()> {
    let built_with = db.meta_get("theme_rules")?;
    if built_with.as_deref() != Some(cluster::RULES_VERSION) {
        if db.theme_count()? > 0 {
            tracing::info!("theme rules changed ({} → {}); rebuilding themes", built_with.as_deref().unwrap_or("1"), cluster::RULES_VERSION);
            db.enqueue_if_absent("cluster", &serde_json::json!({}))?;
        }
        db.meta_set("theme_rules", cluster::RULES_VERSION)?;
    }
    Ok(())
}

/// Open the database, start the background jobs and serve the API.
pub async fn start(cfg: Config) -> Result<Running> {
    let db = open_db(&cfg.data_dir)?;
    rebuild_themes_if_rules_changed(&db)?;
    let listener = tokio::net::TcpListener::bind(cfg.bind).await.with_context(|| format!("listening on {}", cfg.bind))?;
    let addr = listener.local_addr()?;
    let app = api::router(api::AppState::new(db.clone(), cfg.token));
    let server = tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            tracing::error!("server stopped: {e}");
        }
    });
    let runner = tokio::spawn(runner::run(db.clone()));
    tracing::info!("Againpage engine {ENGINE_VERSION} listening on http://{addr}");
    Ok(Running { db, addr, server, runner })
}
