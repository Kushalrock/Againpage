// localStorage key holding a user-configured engine base URL (set in the UI,
// e.g. onboarding), so a browser / reader-only build can point at a remote
// engine without a rebuild.
export const API_BASE_KEY = 'againpage.apiBase'
// localStorage key holding the access key for that engine (a main device or a
// server started with AGAINPAGE_TOKEN asks every reader for it).
export const ACCESS_KEY_KEY = 'againpage.accessKey'

type Injected = { __AGAINPAGE_API__?: unknown; __AGAINPAGE_KEY__?: unknown }

function fromStore(key = API_BASE_KEY): string {
  try {
    return globalThis.localStorage?.getItem(key)?.trim() ?? ''
  } catch {
    return '' // localStorage may be unavailable (e.g. some test envs)
  }
}

/** The engine base URL the reader talks to, in precedence order:
 * 1. window.__AGAINPAGE_API__ — injected at runtime by the Tauri desktop shell
 *    when it bundles its own engine (window === globalThis in the webview).
 * 2. A user-set URL saved in localStorage (from onboarding / settings).
 * 3. VITE_API_BASE — baked in at build/dev time.
 * 4. the local API port. */
export function apiBase(): string {
  const injected = (globalThis as Injected).__AGAINPAGE_API__
  if (typeof injected === 'string') return injected
  const stored = fromStore()
  if (stored) return stored
  const env: unknown = import.meta.env.VITE_API_BASE
  if (typeof env === 'string' && env) return env
  return 'http://localhost:8000'
}

/** The URL a user has explicitly saved (empty string if none). */
export function storedApiBase(): string {
  return fromStore()
}

/** Persist (or clear, when blank) the engine base URL. Trailing slashes are
 * stripped so it composes cleanly with request paths. */
export function setApiBase(url: string): void {
  try {
    const v = url.trim().replace(/\/+$/, '')
    if (v) globalThis.localStorage?.setItem(API_BASE_KEY, v)
    else globalThis.localStorage?.removeItem(API_BASE_KEY)
  } catch {
    /* ignore: nothing we can do if storage is unavailable */
  }
}

/** Point this app's reader at the engine running inside it (a main device),
 * or clear that (null) to go back to the saved / default address. */
export function setLocalEngine(engine: { api: string; key: string | null } | null): void {
  const g = globalThis as Injected
  if (engine) { g.__AGAINPAGE_API__ = engine.api; g.__AGAINPAGE_KEY__ = engine.key ?? undefined }
  else { delete g.__AGAINPAGE_API__; delete g.__AGAINPAGE_KEY__ }
}

/** True when this app runs the engine itself (it is the main device). */
export function isLocalEngine(): boolean {
  return typeof (globalThis as Injected).__AGAINPAGE_API__ === 'string'
}

/** The access key to send: the local engine's when this is the main device,
 * else the one saved for a remote engine. Empty when none. */
export function accessKey(): string {
  const g = globalThis as Injected
  if (typeof g.__AGAINPAGE_API__ === 'string') return typeof g.__AGAINPAGE_KEY__ === 'string' ? g.__AGAINPAGE_KEY__ : ''
  return fromStore(ACCESS_KEY_KEY)
}

/** The key saved for a remote engine (empty string if none). */
export function storedAccessKey(): string {
  return fromStore(ACCESS_KEY_KEY)
}

export function setAccessKey(key: string): void {
  try {
    const v = key.trim()
    if (v) globalThis.localStorage?.setItem(ACCESS_KEY_KEY, v)
    else globalThis.localStorage?.removeItem(ACCESS_KEY_KEY)
  } catch {
    /* ignore */
  }
}

/** Headers carrying the access key, when there is one. */
export function authHeaders(key = accessKey()): Record<string, string> {
  return key ? { authorization: `Bearer ${key}` } : {}
}
