import { expect, test } from 'vitest'
import { layoutGraph, neighbours, UNTHEMED } from './mapLayout'
import { GRAPH } from '../api/fixtures'
import type { GraphResponse } from '../types/graph'

test('places every note, groups unthemed notes, and is deterministic', () => {
  const a = layoutGraph(GRAPH)
  const b = layoutGraph(GRAPH)
  expect(a.nodes).toHaveLength(GRAPH.nodes.length)
  expect(a.nodes.map((n) => [n.x, n.y])).toEqual(b.nodes.map((n) => [n.x, n.y]))
  expect(a.byId.get('scratch')!.themeId).toBe(UNTHEMED)
  expect(a.hulls.map((h) => h.label)).toContain('Unthemed')
  for (const n of a.nodes) expect(Number.isFinite(n.x) && Number.isFinite(n.y)).toBe(true)
})

test('each theme area contains its notes', () => {
  const L = layoutGraph(GRAPH)
  for (const h of L.hulls) {
    for (const n of L.nodes.filter((n) => n.themeId === h.id)) {
      expect(Math.hypot(n.x - h.x, n.y - h.y)).toBeLessThanOrEqual(h.r)
    }
  }
})

test('cross-theme wikilinks become weighted theme edges', () => {
  const L = layoutGraph(GRAPH)
  expect(L.themeEdges).toEqual([{ a: 't-habits', b: 't-writing', weight: 1 }])
})

test('neighbours via links, optionally similar pairs', () => {
  expect([...neighbours(GRAPH, 'dichotomy', false)]).toEqual(['amor-fati'])
  expect([...neighbours(GRAPH, 'dichotomy', true)].sort()).toEqual(['amor-fati', 'zettelkasten'])
})

test('scales to a large vault without blowing up', () => {
  const themes = Array.from({ length: 12 }, (_, i) => ({ id: `t${i}`, label: `Theme ${i}`, count: 0 }))
  const nodes = Array.from({ length: 1200 }, (_, i) => ({ id: `n${i}`, title: `Note ${i}`,
    theme_id: `t${i % 12}`, link_count: 0, updated_at: null, substantive: true }))
  themes.forEach((t) => { t.count = 100 })
  const links = Array.from({ length: 1500 }, (_, i) => ({ a: `n${i % 1200}`, b: `n${(i * 7 + 3) % 1200}` }))
    .filter((e) => e.a !== e.b)
  const g: GraphResponse = { themes, nodes, links, similar: [] }
  const t0 = performance.now()
  const L = layoutGraph(g, 120)
  expect(L.nodes).toHaveLength(1200)
  expect(L.landmarks.size).toBe(180)          // 15% keep labels when zoomed out
  expect(performance.now() - t0).toBeLessThan(8000)
})
