import type { McpCall, McpConfig, McpLevel } from '../types/mcp'
import type { IssueResponse, NoteExpansion } from '../types/issue'
import type { ArchiveResponse } from '../types/archive'
import type { LibraryResponse, NoteDetail } from '../types/library'
import type { GraphResponse } from '../types/graph'
import type { ReviewIn, ReviewOut } from '../types/review'

export interface ApiClient {
  getTodayIssue(): Promise<IssueResponse>
  getIssue(id: string): Promise<IssueResponse>
  getArchive(): Promise<ArchiveResponse>
  getSettings(): Promise<import('../types/settings').SettingsResponse>
  saveSettings(patch: import('../types/settings').SettingsPatch): Promise<import('../types/settings').SettingsResponse>
  getStatus(): Promise<import('../types/status').AppStatus>
  reindex(force?: boolean): Promise<{ job_id: string }>
  triggerIssue(): Promise<{ job_id: string }>
  cancelJobs(type: string): Promise<{ cancelled: number }>
  expandNote(title: string, force?: boolean): Promise<NoteExpansion>
  expandNoteById(id: string, force?: boolean): Promise<NoteExpansion>
  listNotes(): Promise<LibraryResponse>
  getNote(id: string): Promise<NoteDetail>
  getGraph(): Promise<GraphResponse>
  getReview(issueId: string): Promise<ReviewOut>
  saveReview(issueId: string, review: ReviewIn): Promise<ReviewOut>
  setIssueFlags(id: string, patch: { active?: boolean; favorite?: boolean }): Promise<{ id: string; active: boolean; favorite: boolean }>
  getPromptDefaults(): Promise<{ writer: string; note_expand: string }>
  getAiHealth(): Promise<import('../types/status').AiHealthDetail>
  /** MCP (engine 0.3.1+): the switch, key and sharing level. */
  getMcpConfig(): Promise<McpConfig>
  saveMcpConfig(patch: { enabled?: boolean; level?: McpLevel }): Promise<McpConfig>
  newMcpKey(): Promise<McpConfig>
  getMcpLog(): Promise<{ calls: McpCall[] }>
}
