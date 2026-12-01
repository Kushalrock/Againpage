import { useSyncExternalStore } from 'react'

// Phone-width breakpoint. Below this the reader drops the sidebar for a
// bottom tab bar and tightens paddings / type so editions read well on a
// phone (Android APK, or a narrow browser window).
export const COMPACT_QUERY = '(max-width: 760px)'

function mql(): MediaQueryList | null {
  return typeof window !== 'undefined' && typeof window.matchMedia === 'function'
    ? window.matchMedia(COMPACT_QUERY)
    : null
}

function subscribe(cb: () => void) {
  const m = mql()
  if (!m) return () => {}
  m.addEventListener('change', cb)
  return () => m.removeEventListener('change', cb)
}

/** True on phone-sized viewports. False when matchMedia is unavailable (jsdom). */
export function useCompact(): boolean {
  return useSyncExternalStore(subscribe, () => mql()?.matches ?? false, () => false)
}
