import { useEffect, useMemo, useRef, useState } from 'react'
import { select } from 'd3-selection'
import { zoom, zoomIdentity, type ZoomBehavior } from 'd3-zoom'
import { useGraph } from '../api/queries'
import { NoteDrawer } from '../components/NoteDrawer'
import { useCompact } from '../hooks/useCompact'
import { layoutGraph, neighbours, UNTHEMED, type MapLayout } from '../lib/mapLayout'
import { themeColorMap } from '../lib/themeColors'
import { color, font } from '../theme/tokens'
import type { NoteTarget } from '../types/library'

const UNTHEMED_COLOR = '#8A7F6A'
const WEEK_MS = 7 * 86_400_000

type View = 'themes' | 'notes'

/**
 * The Map: themes as areas, notes as dots, wikilinks as solid lines and
 * similar-but-never-linked notes as dashed gold lines. Built to grow with the
 * vault — a Themes overview, pinch/scroll zoom with labels that appear as you
 * zoom in (the best-connected notes keep theirs), and search to fly to a note.
 */
export function MindMap({ focusId }: { focusId?: string | null }) {
  const graph = useGraph()
  const compact = useCompact()
  const layout = useMemo(() => (graph.data ? layoutGraph(graph.data) : null), [graph.data])
  const colors = useMemo(() => themeColorMap(graph.data?.themes ?? []), [graph.data])
  const colorOf = (themeId: string) => (themeId === UNTHEMED ? UNTHEMED_COLOR : colors.get(themeId) ?? UNTHEMED_COLOR)

  const [view, setView] = useState<View>('notes')
  const [selected, setSelected] = useState<string | null>(focusId ?? null)
  const [showLinks, setShowLinks] = useState(true)
  const [showSimilar, setShowSimilar] = useState(true)
  const [onlyNew, setOnlyNew] = useState(false)
  const [query, setQuery] = useState('')
  const [open, setOpen] = useState<NoteTarget | null>(null)
  const [k, setK] = useState(1)
  const [size, setSize] = useState({ w: 360, h: 480 })
  const [now] = useState(() => Date.now())

  const boxRef = useRef<HTMLDivElement>(null)
  const svgRef = useRef<SVGSVGElement>(null)
  const gRef = useRef<SVGGElement>(null)
  const zoomRef = useRef<ZoomBehavior<SVGSVGElement, unknown> | null>(null)
  const pendingFocus = useRef<string | null>(focusId ?? null)
  // The map box/SVG only exist once the graph has loaded; hooks that attach to them wait for this.
  const ready = !!layout

  // Track the map box size.
  useEffect(() => {
    const el = boxRef.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const ro = new ResizeObserver(([e]) => {
      const { width, height } = e.contentRect
      if (width > 0 && height > 0) setSize({ w: width, h: height })
    })
    ro.observe(el)
    return () => ro.disconnect()
  }, [ready])

  // Pan + pinch/scroll zoom (d3-zoom handles touch and mouse).
  useEffect(() => {
    const svg = svgRef.current
    if (!svg) return
    const z = zoom<SVGSVGElement, unknown>()
      .scaleExtent([0.12, 6])
      .extent([[0, 0], [size.w, size.h]])
      .on('zoom', (ev) => {
        if (gRef.current) gRef.current.setAttribute('transform', ev.transform.toString())
        // Re-render only when the zoom moves ~10% (labels/stroke widths depend on it).
        setK((prev) => (Math.abs(ev.transform.k - prev) / prev > 0.1 ? ev.transform.k : prev))
      })
    select(svg).call(z).on('dblclick.zoom', null)
    zoomRef.current = z
    return () => { select(svg).on('.zoom', null) }
  }, [ready, size.w, size.h])

  function setTransform(x: number, y: number, scale: number) {
    const svg = svgRef.current, z = zoomRef.current
    if (!svg || !z) return
    z.transform(select(svg), zoomIdentity.translate(size.w / 2 - scale * x, size.h / 2 - scale * y).scale(scale))
  }
  function fitBox(x0: number, y0: number, x1: number, y1: number) {
    const scale = Math.min(4, 0.9 * Math.min(size.w / Math.max(1, x1 - x0), size.h / Math.max(1, y1 - y0)))
    setTransform((x0 + x1) / 2, (y0 + y1) / 2, scale)
  }
  function fitAll(L: MapLayout, v: View) {
    const items = v === 'themes' ? L.bubbles : L.hulls
    if (!items.length) return
    fitBox(Math.min(...items.map((t) => t.x - t.r)), Math.min(...items.map((t) => t.y - t.r)),
      Math.max(...items.map((t) => t.x + t.r)), Math.max(...items.map((t) => t.y + t.r)))
  }
  function centre(id: string) {
    const n = layout?.byId.get(id)
    if (n) setTransform(n.x, n.y, Math.max(2, k))
  }

  // Fit on first load / size change / view change; fly to a requested note.
  useEffect(() => {
    if (!layout) return
    const f = pendingFocus.current
    if (f && view === 'notes' && layout.byId.has(f)) {
      const n = layout.byId.get(f)!
      setTransform(n.x, n.y, 2)
      pendingFocus.current = null
    } else {
      fitAll(layout, view)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps -- refit only when these change
  }, [layout, view, size.w, size.h])

  if (graph.isLoading) return <div style={{ padding: 'clamp(24px,6vw,48px)' }}>Drawing the map…</div>
  if (graph.isError || !graph.data || !layout) {
    return <div style={{ padding: 'clamp(24px,6vw,48px)', color: color.accent }}>
      Couldn't load the map. If the engine was just updated, try again in a moment.</div>
  }
  const g = graph.data

  const isNew = (id: string) => {
    const u = g.nodes.find((n) => n.id === id)?.updated_at
    return !!u && now - new Date(u).getTime() < WEEK_MS
  }
  const newIds = new Set(onlyNew ? g.nodes.filter((n) => isNew(n.id)).map((n) => n.id) : [])
  const focusSet = selected ? new Set([selected, ...neighbours(g, selected, showSimilar)]) : null
  const dim = (id: string) => (focusSet ? !focusSet.has(id) : false) || (onlyNew && !newIds.has(id))
  const sel = selected ? layout.byId.get(selected) : undefined
  const selLinks = selected ? neighbours(g, selected, false).size : 0
  const selSimilar = selected ? g.similar.filter((e) => e.a === selected || e.b === selected).length : 0
  const themeLabel = (id: string) => layout.hulls.find((h) => h.id === id)?.label ?? ''
  const labelSize = 12 / k
  // Labels appear as you zoom in; the best-connected notes keep theirs from mid-zoom.
  const showLabel = (id: string) => id === selected || !!focusSet?.has(id) || k >= 1.75 || (k >= 0.75 && layout.landmarks.has(id))
  const matches = query.trim()
    ? layout.nodes.filter((n) => n.title.toLowerCase().includes(query.trim().toLowerCase())).slice(0, 6)
    : []

  const toggle = (on: boolean, onClick: () => void, children: React.ReactNode, label: string) => (
    <button type="button" aria-pressed={on} aria-label={label} onClick={onClick}
      style={{ minHeight: 34, padding: '0 12px', borderRadius: 17, fontFamily: font.body, fontSize: 13, cursor: 'pointer',
        display: 'flex', alignItems: 'center', gap: 7, whiteSpace: 'nowrap',
        border: `1px solid ${on ? color.dark : color.borderStrong}`,
        background: on ? color.dark : 'transparent', color: on ? color.paper : color.muted }}>{children}</button>
  )
  const scaleBy = (f: number) => { const svg = svgRef.current; if (svg && zoomRef.current) zoomRef.current.scaleBy(select(svg), f) }

  return (
    <div style={{ display: 'flex', flexDirection: 'column', height: compact ? 'calc(var(--app-h) - 60px)' : 'var(--app-h)' }}>
      <div style={{ padding: compact ? '18px 16px 10px' : '28px clamp(20px,4vw,40px) 12px', display: 'flex', flexDirection: 'column', gap: 10 }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-end', gap: 12 }}>
          <div>
            <div style={{ fontSize: 11, letterSpacing: '.22em', textTransform: 'uppercase', color: color.accent, fontWeight: 600 }}>How your notes connect</div>
            <h1 style={{ margin: '6px 0 0', fontFamily: font.display, fontWeight: 500, fontSize: 'clamp(30px,6vw,44px)', lineHeight: 1, color: color.inkStrong }}>The Map</h1>
          </div>
          <div role="group" aria-label="Map level" style={{ display: 'flex', border: `1px solid ${color.borderStrong}`, borderRadius: 6, overflow: 'hidden', flex: '0 0 auto' }}>
            {(['themes', 'notes'] as View[]).map((v) => (
              <button key={v} type="button" aria-pressed={view === v} onClick={() => { setView(v); if (v === 'themes') setSelected(null) }}
                style={{ height: 36, padding: '0 12px', border: 'none', fontFamily: font.body, fontSize: 14, cursor: 'pointer',
                  background: view === v ? color.dark : 'transparent', color: view === v ? color.paper : color.muted }}>
                {v === 'themes' ? 'Themes' : 'Notes'}</button>
            ))}
          </div>
        </div>

        <div style={{ position: 'relative' }}>
          <label style={{ display: 'flex', alignItems: 'center', gap: 10, background: color.card, border: `1px solid ${color.borderStrong}`,
            borderRadius: 8, padding: '0 12px', minHeight: 42 }}>
            <svg aria-hidden="true" width="17" height="17" viewBox="0 0 24 24" fill="none" stroke={color.muted} strokeWidth="1.8" strokeLinecap="round"><circle cx="11" cy="11" r="6.5" /><path d="M16 16l4.5 4.5" /></svg>
            <input type="search" value={query} onChange={(e) => setQuery(e.target.value)} aria-label="Find a note on the map"
              placeholder="Find a note and fly to it"
              style={{ flex: 1, minWidth: 0, border: 'none', background: 'transparent', fontFamily: font.body, fontSize: 16, color: color.ink, outline: 'none' }} />
          </label>
          {matches.length > 0 && (
            <div role="listbox" aria-label="Matching notes" style={{ position: 'absolute', left: 0, right: 0, top: 46, zIndex: 5, background: color.card,
              border: `1px solid ${color.borderStrong}`, borderRadius: 8, boxShadow: '0 8px 24px #1C120022', overflow: 'hidden' }}>
              {matches.map((n) => (
                <button key={n.id} type="button" role="option" aria-selected={false}
                  onClick={() => { setView('notes'); setSelected(n.id); setQuery(''); pendingFocus.current = n.id; centre(n.id) }}
                  style={{ display: 'flex', alignItems: 'center', gap: 10, width: '100%', minHeight: 42, padding: '0 12px', border: 'none',
                    borderBottom: `1px solid ${color.border}`, background: 'transparent', textAlign: 'left', fontFamily: font.body, fontSize: 15,
                    color: color.inkStrong, cursor: 'pointer' }}>
                  <span aria-hidden="true" style={{ width: 8, height: 8, borderRadius: '50%', background: colorOf(n.themeId), flex: '0 0 auto' }} />
                  {n.title}
                </button>
              ))}
            </div>
          )}
        </div>

        {view === 'notes' && (
          <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
            {toggle(showLinks, () => setShowLinks(!showLinks),
              <><span aria-hidden="true" style={{ width: 16, borderTop: `2px solid ${showLinks ? color.paper : color.muted}` }} />Wikilinks</>, 'Wikilinks')}
            {toggle(showSimilar, () => setShowSimilar(!showSimilar),
              <><span aria-hidden="true" style={{ width: 16, borderTop: `2px dashed ${color.gold}` }} />Never linked</>, 'Never linked')}
            {toggle(onlyNew, () => setOnlyNew(!onlyNew), <>New this week</>, 'New this week')}
          </div>
        )}
      </div>

      <div ref={boxRef} style={{ position: 'relative', flex: 1, minHeight: 300, background: color.paperAlt,
        borderTop: `1px solid ${color.border}`, borderBottom: compact ? 'none' : `1px solid ${color.border}`, overflow: 'hidden' }}>
        <svg ref={svgRef} role="img" aria-label={`Map of ${g.nodes.length} notes in ${layout.hulls.length} themes`}
          width="100%" height="100%" style={{ display: 'block', touchAction: 'none', userSelect: 'none', cursor: 'grab' }}>
          <rect width="100%" height="100%" fill="transparent" onClick={() => setSelected(null)} />
          <g ref={gRef}>
            {view === 'themes' ? (
              <>
                {layout.themeEdges.map((e) => {
                  const a = layout.bubbles.find((b) => b.id === e.a)!, b = layout.bubbles.find((b) => b.id === e.b)!
                  return <line key={`${e.a}-${e.b}`} x1={a.x} y1={a.y} x2={b.x} y2={b.y} stroke={color.muted}
                    strokeOpacity={0.45} strokeWidth={1 + Math.min(6, e.weight * 0.8)} />
                })}
                {layout.bubbles.map((b) => (
                  <g key={b.id} style={{ cursor: 'pointer' }} onClick={() => {
                    setView('notes'); const h = layout.hulls.find((x) => x.id === b.id)
                    if (h) fitBox(h.x - h.r, h.y - h.r, h.x + h.r, h.y + h.r)
                  }}>
                    <circle cx={b.x} cy={b.y} r={b.r} fill={colorOf(b.id)} fillOpacity={0.14} stroke={colorOf(b.id)} strokeOpacity={0.5} />
                    <text x={b.x} y={b.y - 2 / k} textAnchor="middle" fontFamily={font.display} fontWeight={600}
                      fontSize={16 / k} fill={color.inkStrong} pointerEvents="none">{b.label}</text>
                    <text x={b.x} y={b.y + 16 / k} textAnchor="middle" fontFamily={font.body}
                      fontSize={12 / k} fill={color.muted} pointerEvents="none">{b.count} {b.count === 1 ? 'note' : 'notes'}</text>
                  </g>
                ))}
              </>
            ) : (
              <>
                {layout.hulls.map((h) => (
                  <g key={h.id}>
                    <circle cx={h.x} cy={h.y} r={h.r} fill={colorOf(h.id)} fillOpacity={0.07} stroke={colorOf(h.id)} strokeOpacity={0.22} />
                    {h.r * k > 34 && (
                      <text x={h.x} y={h.y - h.r - 6 / k} textAnchor="middle" fontFamily={font.body} fontWeight={600}
                        fontSize={11 / k} letterSpacing=".16em" fill={colorOf(h.id)} pointerEvents="none">{h.label.toUpperCase()} · {h.count}</text>
                    )}
                  </g>
                ))}
                {showLinks && g.links.map((e) => {
                  const a = layout.byId.get(e.a), b = layout.byId.get(e.b)
                  if (!a || !b) return null
                  const faded = dim(e.a) || dim(e.b)
                  return <line key={`l-${e.a}-${e.b}`} x1={a.x} y1={a.y} x2={b.x} y2={b.y} stroke={color.muted}
                    strokeWidth={1.3 / Math.sqrt(k)} strokeOpacity={faded ? 0.12 : 0.65} />
                })}
                {showSimilar && g.similar.map((e) => {
                  const a = layout.byId.get(e.a), b = layout.byId.get(e.b)
                  if (!a || !b) return null
                  const faded = dim(e.a) || dim(e.b)
                  return <line key={`s-${e.a}-${e.b}`} x1={a.x} y1={a.y} x2={b.x} y2={b.y} stroke={color.goldDim}
                    strokeWidth={1.3 / Math.sqrt(k)} strokeDasharray={`${4 / k} ${4 / k}`} strokeOpacity={faded ? 0.12 : 0.85} />
                })}
                {layout.nodes.map((n) => {
                  const faded = dim(n.id)
                  const isSel = n.id === selected
                  return (
                    <g key={n.id} style={{ cursor: 'pointer' }} opacity={faded ? 0.25 : 1}
                      onClick={(e) => { e.stopPropagation(); setSelected(isSel ? null : n.id) }}>
                      <circle cx={n.x} cy={n.y} r={Math.min(Math.max(n.r, 14 / k), n.r + 9)} fill="transparent" />
                      {isSel && <circle cx={n.x} cy={n.y} r={n.r + 4} fill="none" stroke={colorOf(n.themeId)} strokeWidth={2} />}
                      <circle cx={n.x} cy={n.y} r={n.r} fill={colorOf(n.themeId)} stroke={color.paperAlt} strokeWidth={1.5} />
                      {showLabel(n.id) && (
                        <text x={n.x + n.r + 4 / k} y={n.y + labelSize * 0.35} fontFamily={font.body} fontSize={labelSize}
                          fontWeight={isSel ? 700 : 400} fill={color.inkStrong} stroke={color.paperAlt} strokeWidth={3 / k}
                          paintOrder="stroke" pointerEvents="none">{n.title}</text>
                      )}
                    </g>
                  )
                })}
              </>
            )}
          </g>
        </svg>

        <div style={{ position: 'absolute', right: 10, top: 10, display: 'flex', flexDirection: 'column', border: `1px solid ${color.borderStrong}`,
          borderRadius: 8, overflow: 'hidden', background: color.card }}>
          <ZoomButton label="Zoom in" onClick={() => scaleBy(1.5)}><path d="M12 5v14M5 12h14" /></ZoomButton>
          <div style={{ borderTop: `1px solid ${color.border}` }} />
          <ZoomButton label="Zoom out" onClick={() => scaleBy(1 / 1.5)}><path d="M5 12h14" /></ZoomButton>
          <div style={{ borderTop: `1px solid ${color.border}` }} />
          <ZoomButton label="Fit everything" onClick={() => fitAll(layout, view)}><path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" /></ZoomButton>
        </div>

        {g.nodes.length === 0 && (
          <p style={{ position: 'absolute', inset: 0, display: 'flex', alignItems: 'center', justifyContent: 'center', margin: 0,
            fontStyle: 'italic', color: color.muted, padding: 24, textAlign: 'center' }}>
            No notes indexed yet — add a notes folder in Settings and re-index.</p>
        )}

        {sel && view === 'notes' && (
          <div style={{ position: 'absolute', left: 10, right: 10, bottom: 10, maxWidth: 520, margin: '0 auto', background: color.card,
            border: `1px solid ${color.dark}`, borderRadius: 10, padding: '12px 14px', display: 'flex', flexDirection: 'column', gap: 8,
            boxShadow: '0 8px 24px #1C120022' }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'baseline', gap: 10 }}>
              <div style={{ minWidth: 0 }}>
                <div style={{ fontFamily: font.display, fontWeight: 600, fontSize: 20, color: color.inkStrong, lineHeight: 1.15 }}>{sel.title}</div>
                <div style={{ fontSize: 11, letterSpacing: '.12em', textTransform: 'uppercase', fontWeight: 600, color: colorOf(sel.themeId), marginTop: 3 }}>
                  {themeLabel(sel.themeId)}</div>
              </div>
              <div style={{ fontSize: 12.5, color: color.muted, flex: '0 0 auto', textAlign: 'right' }}>
                {selLinks} {selLinks === 1 ? 'link' : 'links'}
                {selSimilar > 0 && <><br /><span style={{ color: color.goldDim, fontStyle: 'italic' }}>{selSimilar} never linked</span></>}
              </div>
            </div>
            <div style={{ display: 'flex', gap: 8 }}>
              <button type="button" onClick={() => setOpen({ id: sel.id, title: sel.title })}
                style={{ flex: 1, height: 42, borderRadius: 6, border: 'none', background: color.dark, color: color.paper,
                  fontFamily: font.body, fontSize: 14, cursor: 'pointer' }}>Read summary</button>
              <button type="button" onClick={() => centre(sel.id)}
                style={{ flex: 1, height: 42, borderRadius: 6, border: `1px solid ${color.borderStrong}`, background: 'transparent',
                  color: color.inkStrong, fontFamily: font.body, fontSize: 14, cursor: 'pointer' }}>Centre here</button>
            </div>
          </div>
        )}
      </div>

      <NoteDrawer target={open} onClose={() => setOpen(null)}
        onNavigate={(t) => { setOpen(t); if (t.id) { setSelected(t.id); centre(t.id) } }} />
    </div>
  )
}

function ZoomButton({ label, onClick, children }: { label: string; onClick: () => void; children: React.ReactNode }) {
  return (
    <button type="button" aria-label={label} onClick={onClick}
      style={{ width: 42, height: 42, border: 'none', background: 'transparent', color: color.inkStrong, cursor: 'pointer',
        display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
      <svg aria-hidden="true" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">{children}</svg>
    </button>
  )
}
