import type { ApiClient } from './client'
import { apiBase, authHeaders } from './base'
import { generalTimeoutMs, aiTimeoutMs } from '../lib/timeouts'

export class ConnectionError extends Error {
  constructor(message = 'engine unreachable') { super(message); this.name = 'ConnectionError' }
}
export function isConnectionError(e: unknown): boolean {
  return e instanceof ConnectionError
}

/** 'ok' when the engine answered and accepted the key, 'key' when it answered
 * but wants a (different) access key, 'down' when nothing answered. */
export type PingResult = 'ok' | 'key' | 'down'

export async function checkEngine(url: string, key?: string, timeoutMs = 8000): Promise<PingResult> {
  const ctrl = new AbortController()
  const timer = setTimeout(() => ctrl.abort(), timeoutMs)
  try {
    const res = await fetch(url.replace(/\/+$/, '') + '/status', { signal: ctrl.signal, headers: authHeaders(key) })
    return res.ok ? 'ok' : res.status === 401 ? 'key' : 'down'
  } catch {
    return 'down'
  } finally {
    clearTimeout(timer)
  }
}

export async function pingEngine(url: string, key?: string, timeoutMs = 8000): Promise<boolean> {
  return (await checkEngine(url, key, timeoutMs)) === 'ok'
}

export function httpClient(baseUrl?: string): ApiClient {
  // Resolve the base URL per request, not once at construction. The client is
  // created a single time at app startup, but the user can change the engine
  // URL at runtime (onboarding / settings). Reading `apiBase()` on each call
  // lets a saved URL take effect on the next refetch instead of only after a
  // full app restart. An explicit `baseUrl` (e.g. in tests) still pins it.
  const base = () => baseUrl ?? apiBase()
  // Abort a request that hangs (e.g. an engine URL that routes but never
  // answers) so the UI surfaces an error instead of spinning forever. The
  // general timeout is per device; AI generation (note summaries) waits a
  // little longer than the engine's own model timeout (see lib/timeouts).
  const withTimeout = async (p: string, init?: RequestInit, timeoutMs = generalTimeoutMs()) => {
    const ctrl = new AbortController()
    const timer = setTimeout(() => ctrl.abort(), timeoutMs)
    let res: Response
    try {
      res = await fetch(base() + p, {
        ...init,
        headers: { ...authHeaders(), ...(init?.headers as Record<string, string> | undefined) },
        signal: ctrl.signal,
      })
    } catch {
      // fetch rejects on network failure / DNS / refused, and on abort (timeout):
      // all "can't reach the engine" — surface as a typed connection error.
      throw new ConnectionError(ctrl.signal.aborted ? 'timeout' : 'engine unreachable')
    } finally {
      clearTimeout(timer)
    }
    if (!res.ok) {
      let detail = ''
      try { const j = await res.json(); detail = typeof j?.detail === 'string' ? j.detail : '' } catch { /* not JSON */ }
      throw new Error(`${p.split('?')[0]} → ${res.status}${detail ? `: ${detail}` : ''}`)
    }
    return res.json()
  }
  const get = (p: string) => withTimeout(p)
  const put = (p: string, body: unknown) =>
    withTimeout(p, {
      method: 'PUT',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body),
    })
  const post = (p: string) => withTimeout(p, { method: 'POST' })
  const patch = (p: string, body: unknown) =>
    withTimeout(p, {
      method: 'PATCH',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(body),
    })
  return {
    getTodayIssue: () => get('/issues/today'),
    getIssue: (id) => get(`/issues/${id}`),
    getArchive: () => get('/issues'),
    getSettings: () => get('/settings'),
    saveSettings: (patch) => put('/settings', patch),
    getStatus: () => get('/status'),
    reindex: (force?: boolean) => post(force ? '/reindex?force=true' : '/reindex'),
    triggerIssue: () => post('/trigger'),
    cancelJobs: (type: string) => post('/jobs/cancel?type=' + encodeURIComponent(type)),
    expandNote: (title: string, force = false) =>
      withTimeout('/notes/expand?title=' + encodeURIComponent(title) + (force ? '&force=true' : ''), undefined, aiTimeoutMs()),
    expandNoteById: (id: string, force = false) =>
      withTimeout(`/notes/${encodeURIComponent(id)}/expand` + (force ? '?force=true' : ''), undefined, aiTimeoutMs()),
    listNotes: () => get('/notes'),
    getNote: (id: string) => get(`/notes/${encodeURIComponent(id)}`),
    getGraph: () => get('/graph'),
    getReview: (issueId: string) => get(`/issues/${encodeURIComponent(issueId)}/review`),
    saveReview: (issueId: string, review) => put(`/issues/${encodeURIComponent(issueId)}/review`, review),
    setIssueFlags: (id, body) => patch(`/issues/${id}`, body),
    getPromptDefaults: () => get('/prompts/defaults'),
    getAiHealth: () => get('/ai/health'),
    getMcpConfig: () => get('/mcp/config'),
    saveMcpConfig: (patch) => put('/mcp/config', patch),
    newMcpKey: () => post('/mcp/key'),
    getMcpLog: () => get('/mcp/log'),
  }
}
