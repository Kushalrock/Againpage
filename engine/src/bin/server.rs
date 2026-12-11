//! `againpage-server` — the engine without a screen, for an always-on machine.
//!
//!   againpage-server                     serve (see environment below)
//!   againpage-server import export.json  one-off import from the old Postgres engine
//!   againpage-server version
//!   againpage-server health              exit 0 if the local engine answers
//!
//! Environment:
//!   AGAINPAGE_DATA   folder for againpage.db         (default ./data)
//!   AGAINPAGE_BIND   address to listen on            (default 127.0.0.1:8000)
//!   AGAINPAGE_TOKEN  access key readers must send    (default: none)
//!   OPENROUTER_API_KEY / OLLAMA_API_KEY  fallback keys (normally set in the reader)

use std::path::PathBuf;

use anyhow::{Context, Result};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let data = PathBuf::from(std::env::var("AGAINPAGE_DATA").unwrap_or_else(|_| "data".into()));
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("version") | Some("--version") => {
            println!("againpage-server {}", againpage_engine::ENGINE_VERSION);
            Ok(())
        }
        // For container health checks: exit 0 when the local engine answers.
        Some("health") => {
            let bind = std::env::var("AGAINPAGE_BIND").unwrap_or_else(|_| "127.0.0.1:8000".into());
            let port = bind.rsplit(':').next().unwrap_or("8000");
            let r = reqwest::Client::new()
                .get(format!("http://127.0.0.1:{port}/health"))
                .timeout(std::time::Duration::from_secs(4))
                .send()
                .await
                .and_then(|r| r.error_for_status());
            match r {
                Ok(_) => Ok(()),
                Err(e) => anyhow::bail!("unhealthy: {e}"),
            }
        }
        Some("import") => {
            let file = args.get(1).context("usage: againpage-server import <export.json>")?;
            let text = std::fs::read_to_string(file).with_context(|| format!("reading {file}"))?;
            let export: serde_json::Value = serde_json::from_str(&text).context("the export isn't valid JSON")?;
            let db = againpage_engine::open_db(&data)?;
            let rep = againpage_engine::import::import(&db, &export)?;
            println!(
                "imported {} notes, {} links, {} editions, {} reviews, {} saved summaries into {}. Themes rebuild on next start.",
                rep.notes,
                rep.links,
                rep.issues,
                rep.reviews,
                rep.expansions,
                data.join("againpage.db").display()
            );
            Ok(())
        }
        // MCP over stdio for assistants that can only start a program
        // (Claude Desktop). Relays to an engine's /mcp.
        Some("mcp") => {
            let (url, key) = againpage_engine::mcp::bridge_args(&args[1..])?;
            againpage_engine::mcp::stdio_bridge(&url, &key).await
        }
        Some(other) => anyhow::bail!("unknown command '{other}' (try: import, mcp, version)"),
        None => {
            let bind = std::env::var("AGAINPAGE_BIND").unwrap_or_else(|_| "127.0.0.1:8000".into());
            let token = std::env::var("AGAINPAGE_TOKEN").ok().filter(|t| !t.trim().is_empty());
            let running = againpage_engine::start(againpage_engine::Config {
                data_dir: data,
                bind: bind.parse().with_context(|| format!("AGAINPAGE_BIND '{bind}' isn't an address"))?,
                token,
            })
            .await?;
            tokio::signal::ctrl_c().await.ok();
            tracing::info!("shutting down");
            running.stop();
            Ok(())
        }
    }
}
