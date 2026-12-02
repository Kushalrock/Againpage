import { isConnectionError } from '../api/http'

/** A readable reason a note summary failed (timeout, unreachable, engine detail). */
export function expandError(e: unknown): string {
  if (isConnectionError(e)) {
    return (e as Error).message === 'timeout'
      ? "The summary model took too long to answer. Free or very large models can be slow — try again, or raise the AI generation timeout in Settings › Advanced."
      : "Couldn't reach the engine to expand this note. Check your connection and the engine URL in Settings."
  }
  const msg = e instanceof Error ? e.message : ''
  if (/→ 404/.test(msg)) return "This note isn't in the index any more — re-index your notes in Settings."
  const detail = msg.match(/→ (?:502|504): (.+)$/)
  if (detail) return detail[1]
  return `Couldn't expand this note — check the summary model in Settings.${msg ? ` (${msg})` : ''}`
}
