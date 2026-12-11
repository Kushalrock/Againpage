//! The background loop that used to be the separate worker container: runs
//! queued jobs one at a time, fires editions on schedule, and re-indexes the
//! vault periodically.

use std::time::{Duration, Instant};

use anyhow::Result;
use chrono::{DateTime, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::json;

use crate::db::{Db, Job, Settings};
use crate::pipeline;
use crate::providers::Provider;

pub const MAX_JOB_ATTEMPTS: i64 = 5;

pub fn tz_of(s: &Settings) -> Tz {
    s.timezone.parse().unwrap_or(chrono_tz::UTC)
}

pub fn delivery_time(s: &Settings) -> NaiveTime {
    NaiveTime::parse_from_str(&s.delivery_time, "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(&s.delivery_time, "%H:%M:%S"))
        .unwrap_or(NaiveTime::from_hms_opt(7, 0, 0).unwrap())
}

/// Today's date on the user's wall clock.
pub fn local_today(s: &Settings, now: DateTime<Utc>) -> NaiveDate {
    now.with_timezone(&tz_of(s)).date_naive()
}

/// Due once the local delivery time has passed and the cadence gap (in local
/// days) has elapsed since the last edition. A laptop that slept through the
/// delivery time catches up as soon as it wakes.
pub fn is_due(s: &Settings, now: DateTime<Utc>, last_issue: Option<NaiveDate>) -> bool {
    let local = now.with_timezone(&tz_of(s));
    if local.time() < delivery_time(s) {
        return false;
    }
    match last_issue {
        None => true,
        Some(d) => (local.date_naive() - d).num_days() >= s.cadence_days.max(1),
    }
}

/// When the next edition is due, in the user's timezone (offset included).
pub fn next_due(s: &Settings, now: DateTime<Utc>, last_issue: Option<NaiveDate>) -> DateTime<chrono::FixedOffset> {
    let tz = tz_of(s);
    let local = now.with_timezone(&tz);
    let d = match last_issue {
        None => local.date_naive(),
        Some(d) => d + chrono::Duration::days(s.cadence_days.max(1)),
    };
    let naive = d.and_time(delivery_time(s));
    tz.from_local_datetime(&naive).earliest().unwrap_or_else(|| tz.from_utc_datetime(&naive)).fixed_offset()
}

/// Periodic auto-index interval: 0 = off, else at least 30 minutes.
pub fn clamp_sync_interval(m: i64) -> i64 {
    if m <= 0 {
        0
    } else {
        m.max(30)
    }
}

/// Retry delay for a failed job, or None to give up (permanent error or out of attempts).
pub fn retry_after(e: &anyhow::Error, attempts: i64) -> Option<i64> {
    if pipeline::is_permanent(e) || attempts >= MAX_JOB_ATTEMPTS {
        None
    } else {
        Some(60.min(2i64.pow(attempts as u32)))
    }
}

async fn run_job(db: &Db, job: &Job) -> Result<()> {
    let s = db.settings()?;
    let provider = Provider::new(&s, Some(db.clone()));
    let id = job.id;
    let dbc = db.clone();
    let cancelled = move || dbc.is_cancelled(id).unwrap_or(false);
    match job.kind.as_str() {
        "ingest" => {
            if s.vault_paths.is_empty() {
                return Ok(());
            }
            if job.payload["force"].as_bool() == Some(true) {
                if pipeline::reindex_all(db, &provider, &s, &cancelled).await? {
                    db.enqueue_if_absent("cluster", &json!({}))?;
                }
            } else {
                let c = pipeline::ingest_vault(db, &provider, &s, &cancelled).await?;
                tracing::info!("index: {c:?}");
                let first_time = db.theme_count()? == 0 && !db.active_notes()?.is_empty();
                if !c.cancelled && (c.ingested > 0 || c.pruned > 0 || c.deactivated > 0 || first_time) {
                    db.enqueue_if_absent("cluster", &json!({}))?;
                }
            }
        }
        "cluster" => {
            pipeline::rebuild_themes(db, &provider, &s, &cancelled).await?;
        }
        "generate" => {
            let today = local_today(&s, Utc::now());
            if let Some(row) = pipeline::generate(db, &provider, &s, today, &cancelled).await? {
                tracing::info!("edition #{} written: {}", row.issue_no, row.theme_label.unwrap_or_default());
            }
        }
        other => tracing::warn!("unknown job type {other}"),
    }
    Ok(())
}

/// Scheduler: queue an edition when one is due (only once themes exist).
fn tick_schedule(db: &Db) -> Result<()> {
    let s = db.settings()?;
    if s.vault_paths.is_empty() || db.theme_count()? == 0 {
        return Ok(());
    }
    if db.active_job_types()?.iter().any(|t| t == "generate") {
        return Ok(());
    }
    let last = db.latest_issue()?.map(|i| i.issue_date);
    if is_due(&s, Utc::now(), last) && !failed_today(db, &s)? {
        db.enqueue("generate", &json!({}))?;
    }
    Ok(())
}

/// Don't re-queue an edition every minute after it permanently failed today;
/// the reader shows the failure and a manual "Generate" still works.
fn failed_today(db: &Db, s: &Settings) -> Result<bool> {
    let today = local_today(s, Utc::now());
    Ok(db.recent_jobs("generate", 1)?.first().is_some_and(|(status, _, finished)| {
        status == "failed"
            && finished.as_deref().and_then(crate::db::parse_ts).is_some_and(|t| local_today(s, t) == today)
    }))
}

/// Run forever. Cheap when idle: one small query a second.
pub async fn run(db: Db) {
    match db.reclaim_stale_jobs() {
        Ok(n) if n > 0 => tracing::info!("requeued {n} job(s) left running by a previous run"),
        _ => {}
    }
    let mut last_tick = Instant::now() - Duration::from_secs(3600);
    let mut last_sync = Instant::now();
    let mut first_sync_done = false;
    loop {
        if last_tick.elapsed() >= Duration::from_secs(60) {
            last_tick = Instant::now();
            if let Err(e) = tick_schedule(&db) {
                tracing::error!("schedule check failed: {e:#}");
            }
            if let Ok(s) = db.settings() {
                let iv = clamp_sync_interval(s.sync_interval_minutes);
                let due = iv > 0 && (last_sync.elapsed() >= Duration::from_secs(iv as u64 * 60) || !first_sync_done);
                if !s.vault_paths.is_empty() && due {
                    let _ = db.enqueue_if_absent("ingest", &json!({}));
                    last_sync = Instant::now();
                    first_sync_done = true;
                }
            }
            let _ = db.prune_jobs();
            let _ = db.prune_ai_calls();
        }
        let job = match db.claim_job() {
            Ok(Some(j)) => j,
            Ok(None) => {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            Err(e) => {
                tracing::error!("job queue: {e:#}");
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        tracing::info!("job {}: {} — starting", job.id, job.kind);
        match run_job(&db, &job).await {
            Ok(()) => {
                let _ = db.complete_job(job.id);
                tracing::info!("job {}: {} — done", job.id, job.kind);
            }
            Err(e) => {
                let msg = format!("{e:#}");
                let retry = retry_after(&e, job.attempts);
                match retry {
                    None => tracing::error!("job {}: {} — giving up after {} attempt(s): {msg}", job.id, job.kind, job.attempts),
                    Some(s) => tracing::warn!("job {}: {} — failed (attempt {}), retrying in {s}s: {msg}", job.id, job.kind, job.attempts),
                }
                let _ = db.fail_job(job.id, retry, &msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(tz: &str, at: &str, cadence: i64) -> Settings {
        Settings { timezone: tz.into(), delivery_time: at.into(), cadence_days: cadence, ..Default::default() }
    }

    fn utc(y: i32, m: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, mi, 0).unwrap()
    }

    #[test]
    fn due_in_local_time() {
        let st = s("Asia/Kolkata", "07:00", 1);
        // 01:00 UTC = 06:30 IST → not yet
        assert!(!is_due(&st, utc(2026, 12, 11, 1, 0), None));
        // 01:31 UTC = 07:01 IST → due
        assert!(is_due(&st, utc(2026, 12, 11, 1, 31), None));
        let yesterday = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        assert!(is_due(&st, utc(2026, 12, 11, 1, 31), Some(yesterday)));
        assert!(!is_due(&st, utc(2026, 12, 11, 1, 31), Some(today)));
        let weekly = s("UTC", "07:00", 7);
        assert!(!is_due(&weekly, utc(2026, 12, 11, 8, 0), Some(NaiveDate::from_ymd_opt(2026, 12, 5).unwrap())));
        assert!(is_due(&weekly, utc(2026, 12, 12, 8, 0), Some(NaiveDate::from_ymd_opt(2026, 12, 5).unwrap())));
    }

    #[test]
    fn next_due_has_offset() {
        let st = s("Asia/Kolkata", "07:00", 1);
        let n = next_due(&st, utc(2026, 12, 11, 10, 0), Some(NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()));
        assert_eq!(n.to_rfc3339(), "2026-12-12T07:00:00+05:30");
    }

    #[test]
    fn sync_interval_and_retry() {
        assert_eq!(clamp_sync_interval(0), 0);
        assert_eq!(clamp_sync_interval(10), 30);
        assert_eq!(clamp_sync_interval(90), 90);
        let e = anyhow::anyhow!("boom");
        assert_eq!(retry_after(&e, 1), Some(2));
        assert_eq!(retry_after(&e, 5), None);
        let p: anyhow::Error = crate::providers::ProviderError { status: Some(402), message: "no credits".into(), timeout: false }.into();
        assert_eq!(retry_after(&p, 1), None);
    }
}
