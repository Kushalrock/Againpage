export type SectionKey = 'lead' | 'connections' | 'summaries' | 'questions' | 'apply' | 'wildcard' | 'forgotten'
export type ThemeVerdict = 'spot_on' | 'partly' | 'off'
export type PairVerdict = 'good' | 'not_really' | 'knew_it'

export interface ConnectionVerdict { a: string; b: string; verdict: PairVerdict | null }

/** The reader's review of one edition (what is sent). */
export interface ReviewIn {
  rating: number | null
  theme_verdict: ThemeVerdict | null
  theme_rename: string | null
  sections: Partial<Record<SectionKey, 1 | -1>>
  connections: ConnectionVerdict[]
  note: string | null
}
export interface ReviewOut extends ReviewIn {
  issue_id: string
  reviewed: boolean
  theme_label: string
  updated_at: string | null
}
