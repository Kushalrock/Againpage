export interface ThemeRef { id: string; label: string }
export interface NoteRef { id: string; title: string }

/** One note in the Library (every active note in the vault folders). */
export interface LibraryNote {
  id: string
  title: string
  vault_path: string
  summary: string
  tags: string[]
  themes: ThemeRef[]
  link_count: number
  updated_at: string | null
  featured_issue_no: number | null
  featured_date: string | null
  has_summary: boolean
  substantive: boolean
  /** obsidian:// link that opens the note in Obsidian (0.2.3+ engines). */
  obsidian_url?: string | null
}
export interface LibraryResponse { notes: LibraryNote[]; total: number }

/** A note plus its wikilinks and similar notes it was never linked to. */
export interface NoteDetail extends LibraryNote { links: NoteRef[]; similar: NoteRef[] }

/** What the drawer opens: a Library note carries its id; an edition only a title. */
export interface NoteTarget { id?: string; title: string }
