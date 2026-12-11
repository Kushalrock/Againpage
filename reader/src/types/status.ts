export interface AppStatus {
  indexed: boolean
  theme_count: number
  note_count: number
  issue_count: number
  latest_issue_date: string | null
  next_edition_at: string | null
  delivery_time: string
  cadence_days: number
  active_jobs: string[]   // job types currently queued/running (ingest|cluster|generate)
  synced?: number | null
  sync_failed?: number | null
  last_synced_at?: string | null
  ai?: AiHealth          // 0.2.3+ engines
}

/** How the AI calls are going: failures, spend, and a warning worth showing. */
export interface AiHealth {
  ok: boolean
  consecutive_failures: number
  failing_since: string | null
  last_error: string | null
  month_spend_usd: number
  budget_usd: number | null
  warning: string | null
}

/** GET /ai/health: the summary plus the OpenRouter credit check. */
export interface AiHealthDetail extends AiHealth {
  credits_limit_usd?: number | null   // present when OpenRouter answered the credit check
  credits_used_usd?: number
  recent_failures_by_kind?: Record<string, number>
}
