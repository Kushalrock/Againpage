export type ConnectionFlavor = "discovery" | "reminder";
export interface Connection { flavor: ConnectionFlavor; a: string; b: string; overlap: string; text: string; }
export interface StandaloneSummary { note: string; source: string; text: string; }
export interface Question { text: string; }
export interface Wildcard { bridge: string; trivia: string; }
export interface Forgotten { note: string; nudge: string; }
export interface IssueContent {
  title: string;                    // edition title (e.g. "Amor Fati")
  dek: string;                      // "Today's edition · ..." kicker
  standfirst: string;               // italic sub-headline under the title
  sources: string[];                // note titles composing the edition
  lead: string;                     // markdown; reader renders drop-cap + subheads + quotes + lists
  connections: Connection[];
  standalone_summaries: StandaloneSummary[];
  questions: Question[];
  apply: string[];
  wildcard: Wildcard | null;
  forgotten: Forgotten | null;
}
/** Why a note was picked for an edition (0.2.3+ engines). */
export type ReasonRole = "anchor" | "fresh" | "connection" | "wildcard" | "forgotten";
export interface Reason { title: string; role: ReasonRole | string; why: string; }
export interface IssueResponse {
  id: string; issue_no: number; issue_date: string;  // ISO date
  reading_min: number; theme_label: string;
  content: IssueContent;
  reasons?: Reason[];            // 0.2.3+: empty for editions written before
  cost_usd?: number | null;      // 0.2.3+: what the AI calls for it cost, when known
}
export interface NoteExpansion {
  title: string; text: string
  // 0.2.0+ engines: saved-summary metadata
  id?: string; model?: string; words?: number; generated_at?: string | null; cached?: boolean
}
