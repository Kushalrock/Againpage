import { useState } from 'react'
import type { Reason } from '../../types/issue'
import { color, font } from '../../theme/tokens'

const ROLE_LABEL: Record<string, string> = {
  anchor: 'The anchor',
  fresh: 'From the same theme',
  connection: 'A connection',
  wildcard: 'The wildcard',
  forgotten: 'Forgotten',
}

/** "Why these notes?": the reason behind each note the edition was built from. */
export function WhyTheseNotes({ reasons, onOpenNote }: { reasons: Reason[]; onOpenNote?: (title: string) => void }) {
  const [open, setOpen] = useState(false)
  if (!reasons.length) return null
  return (
    <section style={{ maxWidth: 780, margin: 'clamp(36px,8vw,52px) auto 0' }}>
      <button type="button" onClick={() => setOpen(!open)} aria-expanded={open}
        style={{ background: 'transparent', border: 'none', padding: 0, cursor: 'pointer', display: 'flex', alignItems: 'center', gap: 10,
          fontSize: 11, letterSpacing: '.18em', textTransform: 'uppercase', color: color.muted, fontWeight: 600, fontFamily: font.body }}>
        <span style={{ display: 'inline-block', transform: open ? 'rotate(90deg)' : 'none', transition: 'transform .15s' }}>›</span>
        Why these notes?
      </button>
      {open && (
        <ul style={{ listStyle: 'none', padding: 0, margin: '14px 0 0', display: 'flex', flexDirection: 'column', gap: 12 }}>
          {reasons.map((r, i) => (
            <li key={`${r.role}-${r.title}-${i}`} style={{ borderLeft: `2px solid ${r.role === 'anchor' ? color.accent : color.rule}`, paddingLeft: 14 }}>
              <div style={{ fontSize: 10.5, letterSpacing: '.16em', textTransform: 'uppercase', color: color.faint, fontWeight: 600 }}>
                {ROLE_LABEL[r.role] ?? r.role}
              </div>
              <button type="button" onClick={() => onOpenNote?.(r.title)}
                style={{ background: 'transparent', border: 'none', padding: 0, marginTop: 2, cursor: onOpenNote ? 'pointer' : 'default',
                  fontFamily: font.display, fontSize: 17, color: color.inkStrong, textAlign: 'left' }}>
                {r.title}
              </button>
              <div style={{ fontSize: 15, lineHeight: 1.5, color: color.muted, fontStyle: 'italic', marginTop: 2 }}>{r.why}</div>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}
