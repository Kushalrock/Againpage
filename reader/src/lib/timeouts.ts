// Request timeouts.
//
// - General requests (loading, saving): per device, in localStorage, because a
//   phone on mobile data may need longer than a desktop on Wi-Fi.
// - AI generation (note summaries): the engine owns the model timeout (a
//   shared setting); the reader waits a bit longer than it, so the engine —
//   not the reader — decides when a model call has failed and says why.

export const GENERAL_TIMEOUT_KEY = 'againpage.timeoutSec'
export const GENERAL_DEFAULT = 20
export const GENERAL_MIN = 5
export const GENERAL_MAX = 120
export const AI_GRACE_SEC = 30
export const MODEL_DEFAULT = 120

export function clampGeneral(n: number): number {
  if (!Number.isFinite(n)) return GENERAL_DEFAULT
  return Math.min(GENERAL_MAX, Math.max(GENERAL_MIN, Math.round(n)))
}

export function getGeneralTimeoutSec(): number {
  try {
    const raw = globalThis.localStorage?.getItem(GENERAL_TIMEOUT_KEY)
    return raw ? clampGeneral(Number(raw)) : GENERAL_DEFAULT
  } catch {
    return GENERAL_DEFAULT
  }
}

export function setGeneralTimeoutSec(n: number): number {
  const v = clampGeneral(n)
  try { globalThis.localStorage?.setItem(GENERAL_TIMEOUT_KEY, String(v)) } catch { /* storage unavailable */ }
  return v
}

let modelTimeoutSec = MODEL_DEFAULT
/** Called whenever settings load/save with the engine's effective model timeout. */
export function setModelTimeoutSec(n: number | undefined | null) {
  modelTimeoutSec = n && n > 0 ? n : MODEL_DEFAULT
}
export function getModelTimeoutSec(): number { return modelTimeoutSec }

export const generalTimeoutMs = () => getGeneralTimeoutSec() * 1000
export const aiTimeoutMs = () => (modelTimeoutSec + AI_GRACE_SEC) * 1000
