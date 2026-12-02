// Stable colours for themes, shared by the Library and the Map. Assigned by
// the theme's position in the label-sorted list so a theme keeps its colour
// across screens. Each passes 4.5:1 as text on the paper background.
export const THEME_PALETTE = ['#7C2D2A', '#7A6124', '#2F6466', '#4A5A7A', '#3E6B45', '#6B4A6E', '#8A4A22', '#3F5F7F']

export function themeColorMap(themes: { id: string; label: string }[]): Map<string, string> {
  const unique = [...new Map(themes.map((t) => [t.id, t])).values()]
    .sort((a, b) => a.label.localeCompare(b.label))
  return new Map(unique.map((t, i) => [t.id, THEME_PALETTE[i % THEME_PALETTE.length]]))
}
