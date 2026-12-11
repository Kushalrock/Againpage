// The app's engine host: whether this device is the "main device" (notes
// live here, the engine runs inside the app) or a reader of another device /
// server. The desktop and Android apps have one; a browser is always a reader.

export interface DeviceInfo {
  mode: 'main' | 'reader' | null
  /** Where this app reaches its own engine (main device only). */
  api: string | null
  key: string | null
  /** Whether other devices on the network may connect. */
  share: boolean
  /** Addresses other devices can use, when sharing. */
  addresses: string[]
  error: string | null
  /** The app's program file; Claude Desktop starts it as the MCP bridge. */
  exe?: string | null
}

export interface DeviceHost {
  info(): Promise<DeviceInfo>
  becomeMain(): Promise<DeviceInfo>
  becomeReader(): Promise<DeviceInfo>
  setSharing(share: boolean): Promise<DeviceInfo>
  newKey(): Promise<DeviceInfo>
  /** How many notes the engine here would see in a folder (0 if unreadable). */
  countNotes(path: string): Promise<number>
}

async function call(cmd: string, args?: Record<string, unknown>): Promise<DeviceInfo> {
  const { invoke } = await import('@tauri-apps/api/core')
  return invoke<DeviceInfo>(cmd, args)
}

export const tauriDeviceHost: DeviceHost = {
  info: () => call('device_info'),
  becomeMain: () => call('become_main_device'),
  becomeReader: () => call('become_reader'),
  setSharing: (share) => call('set_sharing', { share }),
  newKey: () => call('new_access_key'),
  countNotes: async (path) => {
    const { invoke } = await import('@tauri-apps/api/core')
    return invoke<number>('scan_vault', { path })
  },
}

/** The desktop or Android app (not a browser; there is no iOS build). */
export function hasDeviceHost(): boolean {
  const g = globalThis as { __TAURI_INTERNALS__?: unknown; navigator?: Navigator }
  return !!g.__TAURI_INTERNALS__ && !/iphone|ipad/i.test(g.navigator?.userAgent ?? '')
}
