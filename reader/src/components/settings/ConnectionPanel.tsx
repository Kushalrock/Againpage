import { useState } from 'react'
import { storedApiBase, setApiBase, storedAccessKey, setAccessKey } from '../../api/base'
import { checkEngine, type PingResult } from '../../api/http'
import { color, font } from '../../theme/tokens'

const inputStyle = {
  flex: '1 1 220px', minWidth: 0, background: color.card, border: `1px solid ${color.borderStrong}`, borderRadius: 5,
  padding: '10px 12px', fontFamily: font.mono, fontSize: 14, color: color.ink,
} as const

/**
 * Where this app reads from when it isn't the main device: the address of the
 * main device or server, and its access key. Saved in localStorage; a reload
 * makes every request use the new address.
 */
export function ConnectionPanel() {
  const [url, setUrl] = useState(storedApiBase())
  const [key, setKey] = useState(storedAccessKey())
  const [testResult, setTestResult] = useState<null | PingResult>(null)
  const [testing, setTesting] = useState(false)
  const [saved, setSaved] = useState(false)

  async function test() {
    setTesting(true); setTestResult(null)
    setTestResult(await checkEngine(url.trim() || 'http://localhost:8000', key.trim())); setTesting(false)
  }
  function save() {
    const next = url.trim()
    const clean = next.replace(/\/+$/, '')
    const changed = clean !== storedApiBase() || key.trim() !== storedAccessKey()
    setApiBase(next)   // setApiBase already trims + strips
    setAccessKey(key)
    if (changed) window.location.reload()   // new engine = entirely new data; hard reload for a clean slate
    else setSaved(true)
  }

  return (
    <div style={{ padding: '28px 0', borderBottom: `1px solid ${color.border}` }}>
      <div style={{ fontSize: 11, letterSpacing: '.18em', textTransform: 'uppercase', color: color.faint, fontWeight: 600 }}>
        Reading from
      </div>
      <p style={{ fontSize: 14, lineHeight: 1.55, color: color.muted, marginTop: 6 }}>
        The main device or server this app reads from — e.g.{' '}
        <span style={{ fontFamily: font.mono }}>http://192.168.1.20:47800</span> — and its access key,
        shown on the main device under Settings → This device.
      </p>
      <div style={{ display: 'flex', gap: 8, marginTop: 12, flexWrap: 'wrap' }}>
        <input aria-label="engine URL" value={url} placeholder="http://localhost:8000"
          onChange={(e) => { setUrl(e.target.value); setTestResult(null); setSaved(false) }}
          onKeyDown={(e) => { if (e.key === 'Enter') save() }} style={inputStyle} />
        <input aria-label="access key" value={key} placeholder="access key (if it asks for one)"
          autoComplete="off" spellCheck={false}
          onChange={(e) => { setKey(e.target.value); setTestResult(null); setSaved(false) }}
          onKeyDown={(e) => { if (e.key === 'Enter') save() }} style={inputStyle} />
        <button type="button" onClick={() => void test()} disabled={testing}
          style={{ background: 'transparent', border: `1px solid ${color.borderStrong}`, borderRadius: 5,
            padding: '10px 18px', fontSize: 14, color: color.muted, cursor: 'pointer', fontFamily: font.body }}>
          {testing ? 'Testing…' : 'Test'}
        </button>
        <button type="button" onClick={save}
          style={{ background: color.dark, border: `1px solid ${color.dark}`, borderRadius: 5,
            padding: '10px 22px', fontSize: 14, color: color.paper, cursor: 'pointer', fontFamily: font.body }}>
          Save
        </button>
      </div>
      {testResult && (
        <span style={{ fontSize: 13, marginTop: 8, display: 'inline-block',
          color: testResult === 'ok' ? color.ok : color.faint, fontStyle: 'italic' }}>
          {testResult === 'ok' ? 'Reached the press.' : testResult === 'key' ? 'It answered, but wants the right access key.' : 'No answer at that address.'}
        </span>
      )}
      {saved && (
        <span style={{ fontSize: 13, marginTop: 8, display: 'inline-block', color: color.faint, fontStyle: 'italic' }}>
          Saved.
        </span>
      )}
    </div>
  )
}
