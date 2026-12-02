import type { LibraryNote } from '../types/library'

export type LibrarySort = 'edited' | 'title' | 'links' | 'unfeatured'

/** Free, instant search: title, tags, one-line summary, theme labels and path. */
export function matchesQuery(n: LibraryNote, q: string): boolean {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean)
  if (!words.length) return true
  const hay = [n.title, n.summary, n.vault_path, ...n.tags, ...n.themes.map((t) => t.label)].join(' ').toLowerCase()
  return words.every((w) => hay.includes(w))
}

export function filterNotes(notes: LibraryNote[], opts: {
  query: string; themeId: string | null; neverFeatured: boolean; sort: LibrarySort
}): LibraryNote[] {
  const out = notes.filter((n) => matchesQuery(n, opts.query)
    && (!opts.themeId || n.themes.some((t) => t.id === opts.themeId))
    && (!opts.neverFeatured || n.featured_issue_no == null))
  const edited = (n: LibraryNote) => (n.updated_at ? new Date(n.updated_at).getTime() : 0)
  const byTitle = (a: LibraryNote, b: LibraryNote) => a.title.localeCompare(b.title)
  const sorters: Record<LibrarySort, (a: LibraryNote, b: LibraryNote) => number> = {
    edited: (a, b) => edited(b) - edited(a) || byTitle(a, b),
    title: byTitle,
    links: (a, b) => b.link_count - a.link_count || byTitle(a, b),
    unfeatured: (a, b) => Number(a.featured_issue_no != null) - Number(b.featured_issue_no != null)
      || (a.featured_date ?? '').localeCompare(b.featured_date ?? '') || byTitle(a, b),
  }
  return [...out].sort(sorters[opts.sort])
}

/** Themes present in the notes, most notes first, with counts. */
export function themeCounts(notes: LibraryNote[]): { id: string; label: string; count: number }[] {
  const m = new Map<string, { id: string; label: string; count: number }>()
  for (const n of notes) for (const t of n.themes) {
    const e = m.get(t.id) ?? { ...t, count: 0 }
    e.count += 1
    m.set(t.id, e)
  }
  return [...m.values()].sort((a, b) => b.count - a.count || a.label.localeCompare(b.label))
}
