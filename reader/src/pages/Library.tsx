import { useMemo, useState } from 'react'
import { useLibrary } from '../api/queries'
import { NoteDrawer } from '../components/NoteDrawer'
import { color, font } from '../theme/tokens'
import { filterNotes, themeCounts, type LibrarySort } from '../lib/libraryFilter'
import { themeColorMap } from '../lib/themeColors'
import { timeAgo } from '../lib/timeAgo'
import type { LibraryNote, NoteTarget } from '../types/library'

const SORTS: { value: LibrarySort; label: string }[] = [
  { value: 'edited', label: 'Recently edited' },
  { value: 'title', label: 'A–Z' },
  { value: 'links', label: 'Most linked' },
  { value: 'unfeatured', label: 'Least recently featured' },
]

/** Every note in the vault folders, searchable, with an on-demand summary for any of them. */
export function Library({ onShowOnMap }: { onShowOnMap?: (noteId: string) => void } = {}) {
  const lib = useLibrary()
  const [query, setQuery] = useState('')
  const [themeId, setThemeId] = useState<string | null>(null)
  const [neverFeatured, setNeverFeatured] = useState(false)
  const [sort, setSort] = useState<LibrarySort>('edited')
  const [open, setOpen] = useState<NoteTarget | null>(null)
  const notes = useMemo(() => lib.data?.notes ?? [], [lib.data])
  const themes = useMemo(() => themeCounts(notes), [notes])
  const colors = useMemo(() => themeColorMap(themes), [themes])
  const shown = useMemo(() => filterNotes(notes, { query, themeId, neverFeatured, sort }),
    [notes, query, themeId, neverFeatured, sort])
  const [now] = useState(() => Date.now())

  if (lib.isLoading) return <div style={{ padding: 'clamp(24px,6vw,48px)' }}>Loading the Library…</div>
  if (lib.isError) {
    return <div style={{ padding: 'clamp(24px,6vw,48px)', color: color.accent }}>
      Couldn't load your notes. If the engine was just updated, try again in a moment.</div>
  }

  const chip = (active: boolean): React.CSSProperties => ({
    flex: '0 0 auto', minHeight: 36, padding: '0 14px', borderRadius: 18, fontFamily: font.body, fontSize: 14,
    cursor: 'pointer', display: 'flex', alignItems: 'center', gap: 7, whiteSpace: 'nowrap',
    border: `1px solid ${active ? color.dark : color.borderStrong}`,
    background: active ? color.dark : 'transparent', color: active ? color.paper : color.muted,
  })

  return (
    <div style={{ maxWidth: 820, margin: '0 auto', padding: 'clamp(28px,6vw,72px) clamp(16px,5vw,40px) clamp(40px,8vw,80px)' }}>
      <header style={{ textAlign: 'center', borderBottom: `2px solid ${color.dark}`, paddingBottom: 'clamp(16px,4vw,28px)' }}>
        <div style={{ fontSize: 12, letterSpacing: '.22em', textTransform: 'uppercase', color: color.accent, fontWeight: 600 }}>
          Everything you've written</div>
        <h1 style={{ fontFamily: font.display, fontWeight: 500, fontSize: 'clamp(38px,6vw,64px)', lineHeight: 1,
          letterSpacing: '-.015em', color: color.inkStrong, margin: '10px 0 0' }}>The Library</h1>
        <p style={{ fontStyle: 'italic', color: color.muted, fontSize: 'clamp(15px,3.8vw,17px)', marginTop: 10 }}>
          All {notes.length} {notes.length === 1 ? 'note' : 'notes'} across your vault folders · tap any for a summary
        </p>
      </header>

      <div style={{ display: 'flex', flexDirection: 'column', gap: 12, marginTop: 18 }}>
        <label style={{ display: 'flex', alignItems: 'center', gap: 10, background: color.card,
          border: `1px solid ${color.borderStrong}`, borderRadius: 8, padding: '0 14px', minHeight: 46 }}>
          <svg aria-hidden="true" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke={color.muted} strokeWidth="1.8" strokeLinecap="round">
            <circle cx="11" cy="11" r="6.5" /><path d="M16 16l4.5 4.5" /></svg>
          <input type="search" value={query} onChange={(e) => setQuery(e.target.value)} aria-label="Search notes"
            placeholder="Search titles, tags, summaries"
            style={{ flex: 1, minWidth: 0, border: 'none', background: 'transparent', fontFamily: font.body,
              fontSize: 16, color: color.ink, outline: 'none' }} />
        </label>

        {themes.length > 0 && (
          <div role="group" aria-label="Filter by theme" style={{ display: 'flex', gap: 8, overflowX: 'auto', paddingBottom: 2, scrollbarWidth: 'none' }}>
            <button type="button" aria-pressed={!themeId} onClick={() => setThemeId(null)} style={chip(!themeId)}>All {notes.length}</button>
            {themes.map((t) => (
              <button key={t.id} type="button" aria-pressed={themeId === t.id}
                onClick={() => setThemeId(themeId === t.id ? null : t.id)} style={chip(themeId === t.id)}>
                <span aria-hidden="true" style={{ width: 8, height: 8, borderRadius: '50%', background: colors.get(t.id) }} />
                {t.label} <span style={{ opacity: 0.7 }}>{t.count}</span>
              </button>
            ))}
          </div>
        )}

        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: 12, flexWrap: 'wrap', fontSize: 14, color: color.muted }}>
          <label style={{ display: 'flex', alignItems: 'center', gap: 6 }}>Sort
            <select value={sort} onChange={(e) => setSort(e.target.value as LibrarySort)} aria-label="Sort notes"
              style={{ background: 'transparent', border: 'none', fontFamily: font.body, fontSize: 14,
                color: color.accent, fontStyle: 'italic', minHeight: 36, cursor: 'pointer' }}>
              {SORTS.map((s) => <option key={s.value} value={s.value}>{s.label}</option>)}
            </select>
          </label>
          <label style={{ display: 'flex', alignItems: 'center', gap: 8, minHeight: 36, cursor: 'pointer' }}>
            <input type="checkbox" checked={neverFeatured} onChange={(e) => setNeverFeatured(e.target.checked)}
              style={{ width: 16, height: 16, accentColor: color.accent }} />
            Never featured
          </label>
        </div>
      </div>

      <div style={{ marginTop: 6, borderTop: `1px solid ${color.border}` }}>
        {shown.length === 0 && (
          <p style={{ textAlign: 'center', fontStyle: 'italic', color: color.muted, fontSize: 16, marginTop: 32 }}>
            {notes.length === 0 ? 'No notes indexed yet — add a notes folder in Settings and re-index.' : 'No notes match.'}
          </p>
        )}
        {shown.map((n) => <Row key={n.id} n={n} now={now} colors={colors} onOpen={() => setOpen({ id: n.id, title: n.title })} />)}
      </div>

      <NoteDrawer target={open} onClose={() => setOpen(null)} onNavigate={setOpen} onShowOnMap={onShowOnMap} />
    </div>
  )
}

function Row({ n, now, colors, onOpen }: { n: LibraryNote; now: number; colors: Map<string, string>; onOpen: () => void }) {
  const theme = n.themes[0]
  return (
    <button type="button" onClick={onOpen}
      style={{ display: 'block', width: '100%', textAlign: 'left', background: 'transparent', border: 'none',
        borderBottom: `1px solid ${color.border}`, padding: '16px 2px', cursor: 'pointer', fontFamily: font.body, color: 'inherit' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'baseline', gap: 12 }}>
        <h3 style={{ margin: 0, fontFamily: font.display, fontWeight: 600, fontSize: 'clamp(19px,4.8vw,22px)',
          lineHeight: 1.15, color: color.inkStrong, minWidth: 0 }}>{n.title}</h3>
        {n.updated_at && <span style={{ flex: '0 0 auto', fontSize: 12, color: color.muted }}>{editedLabel(n.updated_at, now)}</span>}
      </div>
      {n.summary && <p style={{ margin: '5px 0 0', fontSize: 15, lineHeight: 1.45, color: color.muted }}>{n.summary}</p>}
      <div style={{ display: 'flex', alignItems: 'center', flexWrap: 'wrap', gap: '4px 12px', marginTop: 8, fontSize: 12, color: color.muted }}>
        {theme && (
          <span style={{ display: 'flex', alignItems: 'center', gap: 6, color: colors.get(theme.id), fontWeight: 600,
            letterSpacing: '.08em', textTransform: 'uppercase', fontSize: 11 }}>
            <span aria-hidden="true" style={{ width: 7, height: 7, borderRadius: '50%', background: colors.get(theme.id) }} />
            {theme.label}</span>
        )}
        {n.link_count > 0 && <span>{n.link_count} {n.link_count === 1 ? 'link' : 'links'}</span>}
        {n.featured_issue_no != null
          ? <span>Featured · No. {n.featured_issue_no}</span>
          : n.substantive
            ? <span style={{ fontStyle: 'italic', color: color.accent }}>Never featured</span>
            : <span style={{ fontStyle: 'italic' }}>Too short for editions</span>}
        {n.has_summary && <span style={{ color: color.ok }}>Summary saved</span>}
      </div>
    </button>
  )
}

/** "3d ago" for the last month, then a date ("12 Jun"; with the year once it differs). */
function editedLabel(iso: string, now: number): string {
  const d = new Date(iso)
  if (now - d.getTime() < 30 * 86_400_000) return timeAgo(iso, now)
  const sameYear = d.getFullYear() === new Date(now).getFullYear()
  return d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short', ...(sameYear ? {} : { year: 'numeric' }) })
}
