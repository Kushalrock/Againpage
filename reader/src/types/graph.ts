export interface GraphTheme { id: string; label: string; count: number }
export interface GraphNode {
  id: string; title: string; theme_id: string | null
  link_count: number; updated_at: string | null; substantive: boolean
}
export interface GraphEdge { a: string; b: string; score?: number | null }
/** What the Map draws: themes, notes, wikilinks, similar-but-never-linked pairs. */
export interface GraphResponse { themes: GraphTheme[]; nodes: GraphNode[]; links: GraphEdge[]; similar: GraphEdge[] }
