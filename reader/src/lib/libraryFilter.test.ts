import { expect, test } from 'vitest'
import { filterNotes, matchesQuery, themeCounts } from './libraryFilter'
import { LIBRARY } from '../api/fixtures'

const base = { query: '', themeId: null, neverFeatured: false, sort: 'title' as const }

test('search matches title, tags, summary and theme, all words required', () => {
  const z = LIBRARY.find((n) => n.id === 'zettelkasten')!
  expect(matchesQuery(z, 'pkm')).toBe(true)
  expect(matchesQuery(z, 'slip-box writing')).toBe(true)
  expect(matchesQuery(z, 'slip-box stoicism')).toBe(false)
})

test('theme filter, never-featured toggle and sorts', () => {
  expect(filterNotes(LIBRARY, { ...base, themeId: 't-stoic' }).map((n) => n.id)).toEqual(['amor-fati', 'dichotomy'])
  expect(filterNotes(LIBRARY, { ...base, neverFeatured: true }).map((n) => n.id)).toEqual(['scratch', 'zettelkasten'])
  expect(filterNotes(LIBRARY, { ...base, sort: 'links' })[0].id).toBe('zettelkasten')
  expect(filterNotes(LIBRARY, { ...base, sort: 'edited' })[0].id).toBe('amor-fati')
  expect(filterNotes(LIBRARY, { ...base, sort: 'unfeatured' }).slice(0, 2).map((n) => n.id)).toEqual(['scratch', 'zettelkasten'])
})

test('theme counts, most notes first', () => {
  expect(themeCounts(LIBRARY)[0]).toEqual({ id: 't-stoic', label: 'Stoicism', count: 2 })
})
