export type McpLevel = 'editions' | 'summaries' | 'full'

export interface McpConfig {
  enabled: boolean
  key: string | null
  level: McpLevel
}

export interface McpCall {
  at: string
  tool: string
  args: string
  ok: boolean
}
