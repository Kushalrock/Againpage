// Open a link outside the app (e.g. obsidian:// to show a note in Obsidian).
// In the desktop / phone app this goes through the opener plugin, which only
// allows the schemes listed in src-tauri/capabilities; in a browser, a new tab.
export async function openExternal(url: string): Promise<void> {
  if ((globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__) {
    const { invoke } = await import('@tauri-apps/api/core')
    await invoke('plugin:opener|open_url', { url })
  } else {
    window.open(url, '_blank', 'noopener')
  }
}
