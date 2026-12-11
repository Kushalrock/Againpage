import Markdown from 'react-markdown'
import { useExpandNote, useLibrary, useNote, useRegenerateNote } from '../api/queries'
import { themeColorMap } from '../lib/themeColors'
import { expandError } from '../lib/expandError'
import { color, font } from '../theme/tokens'
import { openExternal } from '../platform/openExternal'
import type { NoteRef, NoteTarget } from '../types/library'

/**
 * Slide-in drawer (full-width sheet on phones) with the long standalone
 * summary of one note. Opened from an edition (by title) or the Library (by
 * id). The engine saves summaries, so reopening a note is instant; Regenerate
 * forces a fresh one. Linked and similar notes open in place via onNavigate.
 */
export function NoteDrawer({ target, onClose, onNavigate, onShowOnMap }: {
  target: NoteTarget | null
  onClose: () => void
  onNavigate?: (next: NoteTarget) => void
  onShowOnMap?: (noteId: string) => void
}) {
  const q = useExpandNote(target)
  const regen = useRegenerateNote(target)
  const noteId = target?.id ?? q.data?.id
  const detail = useNote(noteId)
  const lib = useLibrary()
  const themeColors = themeColorMap((lib.data?.notes ?? []).flatMap((n) => n.themes))
  const open = !!target
  const title = target?.title ?? ''
  const busy = q.isLoading || regen.isPending
  const error = regen.error ?? q.error
  return (
    <>
      <div
        onClick={onClose}
        style={{
          position: 'fixed', inset: 0, background: open ? '#1C120088' : 'transparent',
          transition: 'background .25s', pointerEvents: open ? 'auto' : 'none', zIndex: 40,
        }}
      />
      <aside
        aria-hidden={!open}
        style={{
          position: 'fixed', top: 'env(safe-area-inset-top)', right: 0, height: 'var(--app-h)', width: 'min(560px, 100vw)', paddingRight: 'env(safe-area-inset-right)', boxSizing: 'border-box',
          background: color.paper, boxShadow: open ? '-14px 0 40px #1C120026' : 'none', zIndex: 41, visibility: open ? 'visible' : 'hidden',
          transform: open ? 'translateX(0)' : 'translateX(100%)', transition: 'transform .28s ease, visibility .28s',
          display: 'flex', flexDirection: 'column',
        }}
      >
        <div style={{ padding: 'clamp(18px,5vw,26px) clamp(18px,4vw,40px) clamp(14px,4vw,18px)',
          borderBottom: `1px solid ${color.border}`, display: 'flex', flexDirection: 'column', gap: 10 }}>
          <div style={{ display: 'flex', alignItems: 'flex-start', justifyContent: 'space-between', gap: 16 }}>
            <div style={{ minWidth: 0 }}>
              <div style={{ fontSize: 11, letterSpacing: '.18em', textTransform: 'uppercase',
                color: color.muted, fontWeight: 600 }}>The note, in full</div>
              <h2 style={{ fontFamily: font.display, fontWeight: 600, fontSize: 'clamp(23px,3.4vw,34px)',
                lineHeight: 1.1, color: color.inkStrong, margin: '8px 0 0', letterSpacing: '-.01em' }}>
                {title}
              </h2>
            </div>
            <button type="button" onClick={onClose} aria-label="close"
              style={{ background: 'transparent', border: 'none', fontSize: 30, lineHeight: 1,
                color: color.faint, cursor: 'pointer', padding: '4px 8px', margin: '-4px -8px 0 0', flex: '0 0 auto' }}>×</button>
          </div>

          {detail.data && (
            <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: '6px 12px', fontSize: 12.5, color: color.muted }}>
              {detail.data.themes.slice(0, 2).map((t) => (
                <span key={t.id} style={{ color: themeColors.get(t.id) ?? color.accent, fontWeight: 600, letterSpacing: '.08em',
                  textTransform: 'uppercase', fontSize: 11 }}>{t.label}</span>
              ))}
              <span style={{ fontFamily: font.mono, fontSize: 11.5, wordBreak: 'break-all' }}>{shortPath(detail.data.vault_path)}</span>
              {detail.data.featured_issue_no != null && <span>Featured · No. {detail.data.featured_issue_no}</span>}
              {detail.data.obsidian_url && (
                <button type="button" onClick={() => void openExternal(detail.data!.obsidian_url!).catch(() => {})}
                  style={{ background: 'transparent', border: `1px solid ${color.borderStrong}`, borderRadius: 5, padding: '3px 10px',
                    fontFamily: font.body, fontSize: 12.5, color: color.inkStrong, cursor: 'pointer' }}>
                  Open in Obsidian ↗
                </button>
              )}
            </div>
          )}

          {q.data && (
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10,
              background: color.card, border: `1px solid ${color.chipBorder}`, borderRadius: 8, padding: '8px 10px 8px 12px' }}>
              <div style={{ fontSize: 12.5, lineHeight: 1.4, color: color.muted, minWidth: 0 }}>
                <span style={{ color: color.ok, fontWeight: 600 }}>{q.data.cached ? 'Saved' : 'Fresh'}</span>
                {q.data.words ? ` · ${q.data.words} words` : ''}
                {q.data.generated_at ? ` · ${dateLabel(q.data.generated_at)}` : ''}
                {q.data.model && <><br /><span style={{ fontFamily: font.mono, fontSize: 11, wordBreak: 'break-all' }}>{q.data.model}</span></>}
              </div>
              <button type="button" onClick={() => regen.mutate()} disabled={busy}
                style={{ flex: '0 0 auto', height: 38, padding: '0 14px', borderRadius: 6, border: `1px solid ${color.borderStrong}`,
                  background: 'transparent', color: color.inkStrong, fontFamily: font.body, fontSize: 14,
                  cursor: busy ? 'default' : 'pointer', opacity: busy ? 0.55 : 1 }}>
                {regen.isPending ? 'Regenerating…' : 'Regenerate'}
              </button>
            </div>
          )}
        </div>

        <div style={{ flex: 1, overflowY: 'auto', overscrollBehavior: 'contain', overflowWrap: 'break-word', padding: '24px clamp(18px,4vw,40px) 32px' }}>
          {busy && (
            <div style={{ fontSize: 16, color: color.muted, fontStyle: 'italic', marginBottom: 18 }}>
              Reading {title} closely… large or free models can take a minute or two.
            </div>
          )}
          {error && !busy && (
            <div style={{ fontSize: 15, color: color.accent, lineHeight: 1.5 }}>
              {expandError(error)}
              <div>
                <button type="button" onClick={() => { regen.reset(); void q.refetch() }}
                  style={{ marginTop: 12, minHeight: 40, padding: '0 16px', borderRadius: 6, border: `1px solid ${color.borderStrong}`,
                    background: 'transparent', color: color.inkStrong, fontFamily: font.body, fontSize: 14, cursor: 'pointer' }}>
                  Try again</button>
              </div>
            </div>
          )}
          {q.data && !regen.isPending && (
            <div style={{ fontSize: 'clamp(16.5px,4.3vw,17.5px)', lineHeight: 1.72, color: color.inkBody, fontFamily: font.body }}>
              <Markdown components={{
                p: ({ children }) => <p style={{ margin: '0 0 18px' }}>{children}</p>,
                h2: ({ children }) => <h3 style={{ fontFamily: font.display, fontWeight: 600, fontSize: 21,
                  color: color.inkStrong, margin: '26px 0 10px' }}>{children}</h3>,
                h3: ({ children }) => <h3 style={{ fontFamily: font.display, fontWeight: 600, fontSize: 19,
                  color: color.inkStrong, margin: '22px 0 8px' }}>{children}</h3>,
                blockquote: ({ children }) => <blockquote style={{ borderLeft: `3px solid ${color.gold}`,
                  paddingLeft: 16, margin: '18px 0', color: color.muted, fontStyle: 'italic' }}>{children}</blockquote>,
              }}>{q.data.text}</Markdown>
            </div>
          )}
        </div>

        {detail.data && (detail.data.links.length > 0 || detail.data.similar.length > 0 || onShowOnMap) && (
          <div style={{ padding: '14px clamp(18px,4vw,40px) 18px', borderTop: `1px solid ${color.border}`,
            background: color.paperAlt, display: 'flex', flexDirection: 'column', gap: 10 }}>
            {(detail.data.links.length > 0 || detail.data.similar.length > 0) && (
              <div style={{ fontSize: 11, letterSpacing: '.18em', textTransform: 'uppercase', color: color.muted, fontWeight: 600 }}>
                Connected notes</div>
            )}
            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
              {detail.data.links.map((n) => <NoteChip key={n.id} note={n} onOpen={onNavigate} />)}
              {detail.data.similar.map((n) => <NoteChip key={n.id} note={n} onOpen={onNavigate} similar />)}
            </div>
            {onShowOnMap && noteId && (
              <button type="button" onClick={() => { onClose(); onShowOnMap(noteId) }}
                style={{ minHeight: 44, borderRadius: 6, border: 'none', background: color.dark, color: color.paper,
                  fontFamily: font.body, fontSize: 15, cursor: 'pointer' }}>Show on the map</button>
            )}
          </div>
        )}
      </aside>
    </>
  )
}

function NoteChip({ note, onOpen, similar }: { note: NoteRef; onOpen?: (t: NoteTarget) => void; similar?: boolean }) {
  return (
    <button type="button" onClick={() => onOpen?.({ id: note.id, title: note.title })}
      title={similar ? 'Similar, but you never linked these' : 'Linked'}
      style={{ minHeight: 34, padding: '4px 12px', borderRadius: 6, fontFamily: font.body, fontSize: 14, cursor: onOpen ? 'pointer' : 'default',
        border: similar ? `1.5px dashed ${color.goldDim}` : `1px solid ${color.borderStrong}`,
        background: similar ? 'transparent' : color.card, color: similar ? color.muted : color.inkStrong,
        fontStyle: similar ? 'italic' : 'normal', textAlign: 'left' }}>
      {note.title}{similar ? ' · similar' : ''}
    </button>
  )
}

function shortPath(p: string): string {
  return p.replace(/^.*\/([^/]+\/[^/]+)$/, '$1')
}

function dateLabel(iso: string): string {
  const d = new Date(iso)
  return Number.isNaN(d.getTime()) ? '' : d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' })
}
