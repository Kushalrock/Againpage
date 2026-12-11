import { useState } from 'react'
import { useReview, useSaveReview } from '../../api/queries'
import { color, font } from '../../theme/tokens'
import type { Connection } from '../../types/issue'
import type { PairVerdict, ReviewIn, ReviewOut, SectionKey, ThemeVerdict } from '../../types/review'

const SECTION_LABELS: Record<SectionKey, string> = {
  lead: 'The lead', connections: "Connections you might've missed", summaries: 'In brief',
  questions: 'Questions to sit with', apply: 'Things to apply', wildcard: 'The wildcard', forgotten: 'You may have forgotten',
}

/**
 * "A word with the editor" — the review at the end of an edition. Rate it,
 * say whether the theme was read right (and rename it), whether each
 * connection holds, and which sections to have more/less of. The engine
 * uses this to steer future editions.
 */
export function Review({ issueId, themeLabel, connections, sections }: {
  issueId: string; themeLabel: string; connections: Connection[]; sections: SectionKey[]
}) {
  const q = useReview(issueId)
  if (q.isLoading) return null
  if (q.isError) return null          // older engine without reviews: show nothing
  return <ReviewForm key={issueId} issueId={issueId}
    themeLabel={q.data?.theme_label || themeLabel} connections={connections} sections={sections} initial={q.data} />
}

const seg = (on: boolean, tone: 'neutral' | 'good' | 'bad' = 'neutral'): React.CSSProperties => {
  const c = tone === 'good' ? { border: color.ok, bg: '#EEF4EE', fg: '#2E5E3B' }
    : tone === 'bad' ? { border: color.accent, bg: color.cardActive, fg: color.accent }
    : { border: color.dark, bg: color.dark, fg: color.paper }
  return { flex: 1, minHeight: 40, padding: '0 8px', borderRadius: 6, fontFamily: font.body, fontSize: 14, cursor: 'pointer',
    border: on ? `1.5px solid ${c.border}` : `1px solid ${color.borderStrong}`,
    background: on ? c.bg : 'transparent', color: on ? c.fg : color.muted, fontWeight: on ? 600 : 400 }
}
const label: React.CSSProperties = { fontSize: 11, letterSpacing: '.18em', textTransform: 'uppercase', color: color.muted, fontWeight: 600 }

function ReviewForm({ issueId, themeLabel, connections, sections, initial }: {
  issueId: string; themeLabel: string; connections: Connection[]; sections: SectionKey[]; initial?: ReviewOut
}) {
  const save = useSaveReview(issueId)
  const [rating, setRating] = useState<number | null>(initial?.rating ?? null)
  const [themeVerdict, setThemeVerdict] = useState<ThemeVerdict | null>(initial?.theme_verdict ?? null)
  const [rename, setRename] = useState(initial?.theme_rename ?? '')
  const [secs, setSecs] = useState<Partial<Record<SectionKey, 1 | -1>>>(initial?.sections ?? {})
  const verdictOf = (a: string, b: string) =>
    initial?.connections.find((c) => c.a === a && c.b === b)?.verdict ?? null
  const [pairs, setPairs] = useState<Record<string, PairVerdict | null>>(
    Object.fromEntries(connections.map((c) => [`${c.a}\u0000${c.b}`, verdictOf(c.a, c.b)])))
  const [note, setNote] = useState(initial?.note ?? '')
  const reviewed = initial?.reviewed || save.isSuccess

  function submit() {
    const body: ReviewIn = {
      rating, theme_verdict: themeVerdict,
      theme_rename: themeVerdict && themeVerdict !== 'spot_on' && rename.trim() ? rename.trim() : null,
      sections: Object.fromEntries(Object.entries(secs).filter(([k]) => sections.includes(k as SectionKey))),
      connections: connections.map((c) => ({ a: c.a, b: c.b, verdict: pairs[`${c.a}\u0000${c.b}`] ?? null })),
      note: note.trim() || null,
    }
    save.mutate(body)
  }

  const thumb = (key: SectionKey, v: 1 | -1) => {
    const on = secs[key] === v
    return (
      <button type="button" aria-label={`${v === 1 ? 'More' : 'Less'} like ${SECTION_LABELS[key]}`} aria-pressed={on}
        onClick={() => setSecs({ ...secs, [key]: on ? undefined : v })}
        style={{ width: 44, height: 38, borderRadius: 6, cursor: 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center',
          border: on ? `1.5px solid ${v === 1 ? color.ok : color.accent}` : `1px solid ${color.borderStrong}`,
          background: on ? (v === 1 ? '#EEF4EE' : color.cardActive) : 'transparent',
          color: on ? (v === 1 ? '#2E5E3B' : color.accent) : color.muted }}>
        <svg aria-hidden="true" width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8"
          strokeLinejoin="round" style={v === -1 ? { transform: 'rotate(180deg)' } : undefined}>
          <path d="M7 11v9H4v-9zM7 11l4-7a2 2 0 0 1 3 2l-1 4h6a2 2 0 0 1 2 2.3l-1.2 6A2 2 0 0 1 17.8 20H7" /></svg>
      </button>
    )
  }

  return (
    <section aria-label="Review this edition" style={{ maxWidth: 620, margin: 'clamp(40px,9vw,60px) auto 0', display: 'flex', flexDirection: 'column', gap: 22 }}>
      <div style={{ textAlign: 'center' }}>
        <div style={{ fontSize: 11, letterSpacing: '.22em', textTransform: 'uppercase', color: color.accent, fontWeight: 600 }}>A word with the editor</div>
        <h2 style={{ margin: '6px 0 0', fontFamily: font.display, fontWeight: 600, fontSize: 'clamp(24px,5.5vw,30px)', color: color.inkStrong }}>
          How was this edition?</h2>
        <div role="radiogroup" aria-label="Overall rating" style={{ display: 'flex', justifyContent: 'center', gap: 2, marginTop: 8 }}>
          {[1, 2, 3, 4, 5].map((n) => (
            <button key={n} type="button" role="radio" aria-checked={rating === n} aria-label={`${n} of 5`}
              onClick={() => setRating(rating === n ? null : n)}
              style={{ width: 44, height: 44, border: 'none', background: 'transparent', cursor: 'pointer', display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
              <svg aria-hidden="true" width="27" height="27" viewBox="0 0 24 24" fill={rating && n <= rating ? color.gold : 'none'}
                stroke={color.goldDim} strokeWidth="1.2" strokeLinejoin="round">
                <path d="M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z" /></svg>
            </button>
          ))}
        </div>
      </div>

      {themeLabel && (
        <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
          <div style={label}>The theme · <span style={{ color: color.accent }}>{themeLabel}</span></div>
          <div style={{ fontSize: 15, color: color.inkBody }}>Did Againpage read this theme right?</div>
          <div role="radiogroup" aria-label="Theme accuracy" style={{ display: 'flex', gap: 8 }}>
            {([['spot_on', 'Spot on', 'good'], ['partly', 'Partly', 'bad'], ['off', 'Off the mark', 'bad']] as const).map(([v, text, tone]) => (
              <button key={v} type="button" role="radio" aria-checked={themeVerdict === v}
                onClick={() => setThemeVerdict(themeVerdict === v ? null : v)} style={seg(themeVerdict === v, tone)}>{text}</button>
            ))}
          </div>
          {themeVerdict && themeVerdict !== 'spot_on' && (
            <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 13, color: color.muted }}>
              A better name for it (optional)
              <input type="text" value={rename} maxLength={120} onChange={(e) => setRename(e.target.value)} placeholder={themeLabel}
                style={{ minHeight: 42, boxSizing: 'border-box', border: `1px solid ${color.borderStrong}`, borderRadius: 6,
                  background: color.card, padding: '0 12px', fontFamily: font.body, fontSize: 16, color: color.ink }} />
            </label>
          )}
        </div>
      )}

      {connections.length > 0 && (
        <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
          <div style={label}>The connections · do they belong together?</div>
          {connections.map((c) => {
            const k = `${c.a}\u0000${c.b}`
            const v = pairs[k] ?? null
            const pick = (nv: PairVerdict) => setPairs({ ...pairs, [k]: v === nv ? null : nv })
            return (
              <div key={k} style={{ background: color.card, border: `1px solid ${color.chipBorder}`, borderRadius: 8,
                padding: '10px 12px', display: 'flex', flexDirection: 'column', gap: 8 }}>
                <div style={{ fontSize: 15.5, color: color.inkBody }}><em>{c.a}</em> <span style={{ color: color.muted }}>×</span> <em>{c.b}</em></div>
                <div role="radiogroup" aria-label={`${c.a} and ${c.b}`} style={{ display: 'flex', gap: 6 }}>
                  <button type="button" role="radio" aria-checked={v === 'good'} onClick={() => pick('good')} style={seg(v === 'good', 'good')}>Good link</button>
                  <button type="button" role="radio" aria-checked={v === 'not_really'} onClick={() => pick('not_really')} style={seg(v === 'not_really', 'bad')}>Not really</button>
                  <button type="button" role="radio" aria-checked={v === 'knew_it'} onClick={() => pick('knew_it')} style={seg(v === 'knew_it', 'neutral')}>Knew it</button>
                </div>
              </div>
            )
          })}
        </div>
      )}

      <div style={{ display: 'flex', flexDirection: 'column' }}>
        <div style={{ ...label, marginBottom: 4 }}>The sections</div>
        {sections.map((s) => (
          <div key={s} style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10, minHeight: 48,
            borderBottom: `1px solid ${color.border}`, fontSize: 15, color: color.inkBody }}>
            {SECTION_LABELS[s]}
            <span style={{ display: 'flex', gap: 4, flex: '0 0 auto' }}>{thumb(s, 1)}{thumb(s, -1)}</span>
          </div>
        ))}
      </div>

      <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 13, color: color.muted }}>
        Anything else for the editor? (optional)
        <textarea value={note} maxLength={2000} rows={3} onChange={(e) => setNote(e.target.value)}
          placeholder="e.g. fewer questions, more on how the notes disagree"
          style={{ boxSizing: 'border-box', border: `1px solid ${color.borderStrong}`, borderRadius: 6, background: color.card,
            padding: '10px 12px', fontFamily: font.body, fontSize: 16, color: color.ink, resize: 'vertical' }} />
      </label>

      <div style={{ display: 'flex', flexDirection: 'column', gap: 8, alignItems: 'stretch' }}>
        <button type="button" onClick={submit} disabled={save.isPending}
          style={{ minHeight: 46, borderRadius: 6, border: 'none', background: color.dark, color: color.paper,
            fontFamily: font.body, fontSize: 16, cursor: save.isPending ? 'default' : 'pointer', opacity: save.isPending ? 0.6 : 1 }}>
          {save.isPending ? 'Sending…' : reviewed ? 'Update my review' : 'Send to the editor'}</button>
        <div role="status" style={{ fontSize: 13, lineHeight: 1.45, textAlign: 'center',
          color: save.isError ? color.accent : save.isSuccess ? color.ok : color.muted }}>
          {save.isError ? "Couldn't send. Check the connection and try again."
            : save.isSuccess ? 'Sent. Future editions will lean on this.'
            : 'Your answers steer which themes, links and sections future editions lean on.'}
        </div>
      </div>
    </section>
  )
}
