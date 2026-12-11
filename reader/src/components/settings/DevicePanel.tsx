import { useEffect, useState } from 'react'
import { usePlatform, type DeviceInfo } from '../../platform'
import { setLocalEngine } from '../../api/base'
import { ConnectionPanel } from './ConnectionPanel'
import { color, font } from '../../theme/tokens'
import { isAndroid } from '../../platform/mobile'
import { androidBridge, onReturnToApp } from '../../platform/android'

const label = { fontSize: 11, letterSpacing: '.18em', textTransform: 'uppercase', color: color.faint, fontWeight: 600 } as const
const ghost = {
  background: 'transparent', border: `1px solid ${color.borderStrong}`, borderRadius: 5,
  padding: '9px 16px', fontSize: 14, color: color.muted, cursor: 'pointer', fontFamily: font.body,
} as const
const mono = { fontFamily: font.mono, fontSize: 14, color: color.inkStrong, wordBreak: 'break-all' } as const

/**
 * Settings → This device. On the desktop app: whether this is the main device
 * (the engine runs here) and, if so, whether other devices may connect and
 * with which key. Elsewhere (browser, phone) it is the address to read from.
 */
export function DevicePanel() {
  const { device } = usePlatform()
  const [info, setInfo] = useState<DeviceInfo | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [showKey, setShowKey] = useState(false)
  const [copied, setCopied] = useState('')
  const phone = isAndroid()
  const bridge = phone ? androidBridge() : null
  const [access, setAccess] = useState(() => ({ notes: bridge?.hasNotesAccess() ?? true, battery: bridge?.isBatteryUnrestricted() ?? true }))
  useEffect(() => {
    if (!bridge) return
    return onReturnToApp(() => setAccess({ notes: bridge.hasNotesAccess(), battery: bridge.isBatteryUnrestricted() }))
  }, [bridge])

  useEffect(() => {
    if (device) device.info().then(setInfo, () => setInfo(null))
  }, [device])

  if (!device) return <ConnectionPanel />

  async function act(f: () => Promise<DeviceInfo>, reload = false) {
    setBusy(true); setError('')
    try {
      const next = await f()
      setInfo(next)
      if (next.mode === 'main' && next.api) setLocalEngine({ api: next.api, key: next.key })
      else setLocalEngine(null)
      if (reload) window.location.reload()   // different engine: start clean
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    } finally {
      setBusy(false)
    }
  }
  async function copy(text: string, what: string) {
    try { await navigator.clipboard.writeText(text); setCopied(what) } catch { /* clipboard blocked */ }
  }

  if (info?.mode !== 'main') {
    return (
      <>
        <ConnectionPanel />
        <div style={{ padding: '20px 0 28px', borderBottom: `1px solid ${color.border}` }}>
          <div style={label}>This device</div>
          <p style={{ fontSize: 14, lineHeight: 1.55, color: color.muted, marginTop: 6 }}>
            {phone
              ? 'If your notes are on this phone and you only read here, Againpage can run on the phone itself. Android pauses it in the background, so a missed edition is written when you next open the app.'
              : 'If your notes live on this computer, make it the main device: Againpage will read them and write editions here, and your other devices can read from it.'}
          </p>
          <button type="button" style={{ ...ghost, marginTop: 10 }} disabled={busy}
            onClick={() => void act(() => device.becomeMain(), true)}>
            {busy ? 'Starting…' : phone ? 'Run Againpage on this phone' : 'Make this my main device'}
          </button>
          {error && <div role="alert" style={{ marginTop: 10, fontSize: 13.5, color: color.accent }}>{error}</div>}
        </div>
      </>
    )
  }

  const key = info.key ?? ''
  return (
    <div style={{ padding: '28px 0', borderBottom: `1px solid ${color.border}` }}>
      <div style={label}>This device</div>
      <p style={{ fontSize: 14, lineHeight: 1.55, color: color.muted, marginTop: 6 }}>
        {phone
          ? <>Againpage runs <strong>on this phone</strong>: it reads your notes and writes editions here. Android pauses apps in the
            background, so if an edition is missed it’s written the next time you open the app.</>
          : <>This is your <strong>main device</strong>: Againpage reads your notes and writes editions on this computer.
            Editions arrive only while it’s on.</>}
      </p>

      {bridge && (!access.notes || !access.battery) && (
        <div style={{ marginTop: 14, display: 'flex', flexDirection: 'column', gap: 10 }}>
          {!access.notes && (
            <div style={{ fontSize: 14, color: color.accent, lineHeight: 1.5 }}>
              Againpage can’t read your files, so new and changed notes are missed.{' '}
              <button type="button" style={ghost} onClick={() => bridge.requestNotesAccess()}>Allow access to your notes</button>
            </div>
          )}
          {!access.battery && (
            <div style={{ fontSize: 14, color: color.muted, lineHeight: 1.5 }}>
              Battery use is restricted, so editions often wait until you open the app.{' '}
              <button type="button" style={ghost} onClick={() => bridge.requestBatteryUnrestricted()}>Allow background use</button>
            </div>
          )}
        </div>
      )}

      <label style={{ display: 'flex', alignItems: 'center', gap: 10, marginTop: 16, fontSize: 15, color: color.ink, cursor: 'pointer' }}>
        <input type="checkbox" checked={info.share} disabled={busy}
          onChange={(e) => void act(() => device.setSharing(e.target.checked))} />
        Let my other devices read from this one{phone && <span style={{ color: color.faint, fontStyle: 'italic' }}> — not recommended on a phone</span>}
      </label>
      {phone && info.share && (
        <div style={{ fontSize: 13.5, color: color.muted, marginTop: 8, lineHeight: 1.5 }}>
          A phone sleeps, changes networks and gets paused by Android, so other devices will often find it unreachable.
          For reading on several devices, make a computer or a server the main device.
        </div>
      )}

      {info.share && (
        <div style={{ marginTop: 14, border: `1px solid ${color.borderStrong}`, background: color.card, borderRadius: 8, padding: '16px 18px' }}>
          <div style={{ fontSize: 13.5, color: color.muted, lineHeight: 1.5 }}>
            On your phone or another computer, choose <em>Read from another device</em> and enter:
          </div>
          <div style={{ marginTop: 12, display: 'grid', gridTemplateColumns: 'auto 1fr auto', gap: '10px 14px', alignItems: 'center' }}>
            <span style={{ fontSize: 13, color: color.faint }}>Address</span>
            <span style={mono}>{info.addresses[0] ?? 'not on a network right now'}</span>
            {info.addresses[0]
              ? <button type="button" style={ghost} onClick={() => void copy(info.addresses[0], 'address')}>{copied === 'address' ? 'Copied' : 'Copy'}</button>
              : <span />}
            <span style={{ fontSize: 13, color: color.faint }}>Access key</span>
            <span style={mono}>{showKey ? key : '•'.repeat(Math.min(24, key.length))}</span>
            <span style={{ display: 'flex', gap: 6 }}>
              <button type="button" style={ghost} onClick={() => setShowKey(!showKey)}>{showKey ? 'Hide' : 'Show'}</button>
              <button type="button" style={ghost} onClick={() => void copy(key, 'key')}>{copied === 'key' ? 'Copied' : 'Copy'}</button>
            </span>
          </div>
          <div style={{ fontSize: 12.5, color: color.faint, marginTop: 12, lineHeight: 1.5 }}>
            That address works on your home network. To read from anywhere, put both devices on a private network such as
            Tailscale and use this computer’s Tailscale address with the same port.
          </div>
        </div>
      )}

      <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap', marginTop: 16 }}>
        <button type="button" style={ghost} disabled={busy}
          onClick={() => {
            if (window.confirm('Make a new access key? Every device reading from this one will need the new key.')) void act(() => device.newKey())
          }}>
          New access key
        </button>
        <button type="button" style={ghost} disabled={busy}
          onClick={() => {
            if (window.confirm('Stop running Againpage here and read from another device instead? Nothing is deleted; you can switch back.')) {
              void act(() => device.becomeReader(), true)
            }
          }}>
          Read from another device instead
        </button>
      </div>
      {(error || info.error) && <div role="alert" style={{ marginTop: 10, fontSize: 13.5, color: color.accent }}>{error || info.error}</div>}
    </div>
  )
}
