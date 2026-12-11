import { useState } from 'react'
import { useSaveSettings } from '../../api/queries'
import { color, font } from '../../theme/tokens'
import { AI_GRACE_SEC, GENERAL_DEFAULT, GENERAL_MAX, GENERAL_MIN, clampGeneral,
  getGeneralTimeoutSec, setGeneralTimeoutSec } from '../../lib/timeouts'

const PRESETS: { sec: number; label: string }[] = [
  { sec: 60, label: '60 s' }, { sec: 120, label: '2 min' }, { sec: 300, label: '5 min' }, { sec: 600, label: '10 min' },
]

const label = { fontSize: 11, letterSpacing: '.18em', textTransform: 'uppercase', color: color.muted, fontWeight: 600 } as const
const badge = (c: string, b: string) => ({ fontSize: 11, letterSpacing: '.1em', textTransform: 'uppercase', color: c,
  fontWeight: 600, border: `1px solid ${b}`, borderRadius: 3, padding: '2px 7px' }) as const
const stepBtn = { width: 44, height: 44, borderRadius: 6, border: `1px solid ${color.borderStrong}`, background: 'transparent',
  color: color.inkStrong, fontSize: 20, cursor: 'pointer', fontFamily: font.body } as const

/**
 * Request timeouts. General: per device (localStorage) — a phone on mobile
 * data may need longer. AI generation: the engine's model timeout, shared by
 * every reader; readers wait AI_GRACE_SEC longer so the engine reports why.
 */
export function TimeoutsPanel({ modelTimeout }: { modelTimeout: number }) {
  const save = useSaveSettings()
  const [general, setGeneral] = useState(getGeneralTimeoutSec())
  const [savedGeneral, setSavedGeneral] = useState(false)

  function commitGeneral(n: number) {
    const v = setGeneralTimeoutSec(n)
    setGeneral(v)
    setSavedGeneral(true)
  }

  return (
    <div style={{ padding: '28px 0', borderBottom: `1px solid ${color.border}`, display: 'flex', flexDirection: 'column', gap: 22 }}>
      <h2 style={{ margin: 0, fontFamily: font.display, fontWeight: 600, fontSize: 22, color: color.inkStrong }}>Request timeouts</h2>
      <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'baseline', gap: 12 }}>
          <div style={label}>General requests</div>
          <span style={badge('#2F6466', '#A9C4C4')}>This device</span>
        </div>
        <p style={{ margin: 0, fontSize: 15, lineHeight: 1.5, color: color.muted }}>
          Loading editions, the archive and the Library, and saving settings. Raise it on a slow connection; it is saved only on this device.
        </p>
        <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
          <button type="button" aria-label="Shorter" style={stepBtn} onClick={() => commitGeneral(general - 5)}>−</button>
          <label style={{ display: 'flex', alignItems: 'baseline', gap: 6, height: 44, boxSizing: 'border-box', padding: '0 14px',
            border: `1px solid ${color.borderStrong}`, borderRadius: 6, background: color.card }}>
            <input type="number" aria-label="General timeout in seconds" min={GENERAL_MIN} max={GENERAL_MAX} value={general}
              onChange={(e) => { setGeneral(Number(e.target.value)); setSavedGeneral(false) }}
              onBlur={() => commitGeneral(clampGeneral(general))}
              style={{ width: 52, border: 'none', background: 'transparent', fontFamily: font.mono, fontSize: 18,
                lineHeight: '42px', color: color.inkStrong, outline: 'none' }} />
            <span style={{ fontSize: 14, color: color.muted }}>seconds</span>
          </label>
          <button type="button" aria-label="Longer" style={stepBtn} onClick={() => commitGeneral(general + 5)}>+</button>
        </div>
        <div style={{ fontSize: 13, color: color.muted }}>
          Default {GENERAL_DEFAULT} s · {GENERAL_MIN}–{GENERAL_MAX} s{savedGeneral ? ' · saved' : ''}
        </div>
      </div>

      <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'baseline', gap: 12 }}>
          <div style={label}>AI generation</div>
          <span style={badge(color.accent, color.chipBorder)}>Shared · engine</span>
        </div>
        <p style={{ margin: 0, fontSize: 15, lineHeight: 1.5, color: color.muted }}>
          How long the engine waits for the model when writing a note summary or an edition. Every reader follows it and
          waits {AI_GRACE_SEC} s longer, so the engine always answers first and can say what went wrong.
        </p>
        <div role="radiogroup" aria-label="AI generation timeout" style={{ display: 'grid', gridTemplateColumns: 'repeat(4, minmax(0, 1fr))', gap: 8 }}>
          {PRESETS.map((p) => {
            const on = p.sec === modelTimeout
            return (
              <button key={p.sec} type="button" role="radio" aria-checked={on} disabled={save.isPending}
                onClick={() => save.mutate({ model_timeout_seconds: p.sec })}
                style={{ height: 44, borderRadius: 6, fontFamily: font.body, fontSize: 15, cursor: 'pointer',
                  border: `1.5px solid ${on ? color.dark : color.borderStrong}`,
                  background: on ? color.dark : 'transparent', color: on ? color.paper : color.muted }}>
                {p.label}
              </button>
            )
          })}
        </div>
        <div style={{ fontSize: 13, color: color.muted, display: 'flex', gap: 12, flexWrap: 'wrap', alignItems: 'center' }}>
          <span>Now {modelTimeout >= 120 && modelTimeout % 60 === 0 ? `${modelTimeout / 60} min` : `${modelTimeout} s`}</span>
          <button type="button" onClick={() => save.mutate({ model_timeout_seconds: null })}
            style={{ background: 'none', border: 'none', padding: 0, minHeight: 32, color: color.accent, fontStyle: 'italic',
              fontFamily: font.body, fontSize: 13, cursor: 'pointer' }}>Use provider default</button>
          {save.isError && <span style={{ color: color.accent }}>Couldn't save. Check the connection and try again.</span>}
        </div>
      </div>
    </div>
  )
}
