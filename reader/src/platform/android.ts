// What a phone needs to be the main device, through the bridge MainActivity
// adds to the webview (window.AgainpageAndroid). Null outside the Android app,
// or if the bridge isn't there (then the UI explains the manual route).

interface Bridge {
  hasNotesAccess(): boolean
  requestNotesAccess(): void
  isBatteryUnrestricted(): boolean
  requestBatteryUnrestricted(): void
  storageRoot(): string
}

export function androidBridge(): Bridge | null {
  const b = (globalThis as { AgainpageAndroid?: Bridge }).AgainpageAndroid
  return b && typeof b.hasNotesAccess === 'function' ? b : null
}

/** Re-check something the user changes in a system screen, when they come back. */
export function onReturnToApp(f: () => void): () => void {
  const h = () => { if (document.visibilityState === 'visible') f() }
  document.addEventListener('visibilitychange', h)
  window.addEventListener('focus', h)
  return () => { document.removeEventListener('visibilitychange', h); window.removeEventListener('focus', h) }
}
