import { forceCollide, forceLink, forceManyBody, forceSimulation, forceX, forceY,
  type SimulationLinkDatum, type SimulationNodeDatum } from 'd3-force'
import type { GraphResponse } from '../types/graph'

export const UNTHEMED = '__unthemed'

export interface PlacedNode { id: string; title: string; themeId: string; x: number; y: number; r: number; degree: number }
export interface PlacedTheme { id: string; label: string; count: number; x: number; y: number; r: number }
export interface ThemeEdge { a: string; b: string; weight: number }
export interface MapLayout {
  nodes: PlacedNode[]
  byId: Map<string, PlacedNode>
  /** Theme areas around their notes (Notes view). */
  hulls: PlacedTheme[]
  /** Theme bubbles (Themes view), sized by note count. */
  bubbles: PlacedTheme[]
  /** Cross-theme wikilink counts, for the Themes view. */
  themeEdges: ThemeEdge[]
  /** Notes whose label shows at any zoom (the best-connected). */
  landmarks: Set<string>
  bounds: { x0: number; y0: number; x1: number; y1: number }
}

type SimNode = SimulationNodeDatum & { id: string; r: number }

const bubbleRadius = (count: number) => 34 + 15 * Math.sqrt(count)

/**
 * Lays the map out once, deterministically (d3-force seeds nodes on a
 * phyllotaxis spiral, so the same graph gives the same picture):
 *  1. theme bubbles repel each other, pulled together by cross-theme links;
 *  2. notes are pulled toward their theme's spot, held apart by collision,
 *     and drawn together by their wikilinks.
 * O(n log n) per tick, so it keeps working as the vault grows.
 */
export function layoutGraph(g: GraphResponse, ticks = 300): MapLayout {
  const themeIds = new Set(g.themes.map((t) => t.id))
  const themeOf = (id: string | null) => (id && themeIds.has(id) ? id : UNTHEMED)
  const unthemedCount = g.nodes.filter((n) => themeOf(n.theme_id) === UNTHEMED).length
  const themes = [...g.themes.filter((t) => t.count > 0),
    ...(unthemedCount ? [{ id: UNTHEMED, label: 'Unthemed', count: unthemedCount }] : [])]

  const nodeTheme = new Map(g.nodes.map((n) => [n.id, themeOf(n.theme_id)]))
  const degree = new Map<string, number>()
  for (const e of g.links) {
    degree.set(e.a, (degree.get(e.a) ?? 0) + 1)
    degree.set(e.b, (degree.get(e.b) ?? 0) + 1)
  }

  // Cross-theme link weights (Themes view edges + theme attraction).
  const tw = new Map<string, number>()
  for (const e of g.links) {
    const ta = nodeTheme.get(e.a), tb = nodeTheme.get(e.b)
    if (!ta || !tb || ta === tb) continue
    const k = ta < tb ? `${ta}|${tb}` : `${tb}|${ta}`
    tw.set(k, (tw.get(k) ?? 0) + 1)
  }
  const themeEdges = [...tw].map(([k, weight]) => { const [a, b] = k.split('|'); return { a, b, weight } })

  // 1. Theme positions.
  const tNodes: SimNode[] = themes.map((t) => ({ id: t.id, r: bubbleRadius(t.count) }))
  const tLinks: (SimulationLinkDatum<SimNode> & { weight: number })[] =
    themeEdges.map((e) => ({ source: e.a, target: e.b, weight: e.weight }))
  forceSimulation(tNodes)
    .force('charge', forceManyBody().strength(-60))
    .force('collide', forceCollide<SimNode>().radius((d) => d.r * 1.5 + 12))
    .force('link', forceLink<SimNode, (typeof tLinks)[number]>(tLinks).id((d) => d.id)
      .strength((l) => Math.min(0.3, 0.04 * l.weight)).distance(160))
    .force('x', forceX(0).strength(0.06)).force('y', forceY(0).strength(0.06))
    .stop().tick(ticks)
  const tPos = new Map(tNodes.map((t) => [t.id, { x: t.x ?? 0, y: t.y ?? 0, r: t.r }]))

  // 2. Note positions, clustered by theme.
  const nNodes: SimNode[] = g.nodes.map((n) => {
    const t = tPos.get(nodeTheme.get(n.id)!)!
    return { id: n.id, r: 5 + Math.min(5, Math.sqrt(degree.get(n.id) ?? 0) * 1.6), x: t.x, y: t.y }
  })
  // Seed each note near its theme on a small spiral (deterministic).
  const seen = new Map<string, number>()
  for (const n of nNodes) {
    const tid = nodeTheme.get(n.id)!
    const i = seen.get(tid) ?? 0
    seen.set(tid, i + 1)
    const a = i * 2.39996, rad = 8 * Math.sqrt(i + 0.5)
    n.x = (n.x ?? 0) + rad * Math.cos(a); n.y = (n.y ?? 0) + rad * Math.sin(a)
  }
  const ids = new Set(g.nodes.map((n) => n.id))
  const nLinks: (SimulationLinkDatum<SimNode> & { same: boolean })[] = g.links
    .filter((e) => ids.has(e.a) && ids.has(e.b))
    .map((e) => ({ source: e.a, target: e.b, same: nodeTheme.get(e.a) === nodeTheme.get(e.b) }))
  forceSimulation(nNodes)
    .force('charge', forceManyBody().strength(-18).distanceMax(120))
    .force('collide', forceCollide<SimNode>().radius((d) => d.r + 7))
    .force('link', forceLink<SimNode, (typeof nLinks)[number]>(nLinks).id((d) => d.id)
      .distance((l) => (l.same ? 34 : 90)).strength((l) => (l.same ? 0.25 : 0.02)))
    .force('x', forceX<SimNode>((d) => tPos.get(nodeTheme.get(d.id)!)!.x).strength(0.12))
    .force('y', forceY<SimNode>((d) => tPos.get(nodeTheme.get(d.id)!)!.y).strength(0.12))
    .stop().tick(ticks)

  const byNode = new Map(g.nodes.map((n) => [n.id, n]))
  const nodes: PlacedNode[] = nNodes.map((n) => ({ id: n.id, title: byNode.get(n.id)!.title,
    themeId: nodeTheme.get(n.id)!, x: n.x ?? 0, y: n.y ?? 0, r: n.r, degree: degree.get(n.id) ?? 0 }))
  const byId = new Map(nodes.map((n) => [n.id, n]))

  // Theme areas: a circle around each theme's notes.
  const hulls: PlacedTheme[] = themes.map((t) => {
    const members = nodes.filter((n) => n.themeId === t.id)
    const p = tPos.get(t.id)!
    if (!members.length) return { ...t, x: p.x, y: p.y, r: 30 }
    const cx = members.reduce((s, n) => s + n.x, 0) / members.length
    const cy = members.reduce((s, n) => s + n.y, 0) / members.length
    const r = Math.max(...members.map((n) => Math.hypot(n.x - cx, n.y - cy) + n.r)) + 18
    return { ...t, x: cx, y: cy, r }
  })
  const bubbles: PlacedTheme[] = themes.map((t) => ({ ...t, ...tPos.get(t.id)! }))

  // Landmarks: the best-connected ~15% (at least 8) keep their label when zoomed out.
  const ranked = [...nodes].sort((a, b) => b.degree - a.degree || a.title.localeCompare(b.title))
  const landmarks = new Set(ranked.slice(0, Math.max(8, Math.ceil(nodes.length * 0.15)))
    .filter((n) => n.degree > 0 || nodes.length <= 8).map((n) => n.id))

  const xs = [...hulls.map((h) => h.x - h.r), ...hulls.map((h) => h.x + h.r), ...bubbles.map((b) => b.x - b.r), ...bubbles.map((b) => b.x + b.r)]
  const ys = [...hulls.map((h) => h.y - h.r), ...hulls.map((h) => h.y + h.r), ...bubbles.map((b) => b.y - b.r), ...bubbles.map((b) => b.y + b.r)]
  const bounds = xs.length
    ? { x0: Math.min(...xs), y0: Math.min(...ys), x1: Math.max(...xs), y1: Math.max(...ys) }
    : { x0: -100, y0: -100, x1: 100, y1: 100 }
  return { nodes, byId, hulls, bubbles, themeEdges, landmarks, bounds }
}

/** Neighbours of a note through wikilinks and (optionally) similar pairs. */
export function neighbours(g: GraphResponse, id: string, withSimilar: boolean): Set<string> {
  const out = new Set<string>()
  for (const e of g.links) { if (e.a === id) out.add(e.b); else if (e.b === id) out.add(e.a) }
  if (withSimilar) for (const e of g.similar) { if (e.a === id) out.add(e.b); else if (e.b === id) out.add(e.a) }
  return out
}
