import { useState } from 'react'
import type { IssueResponse } from '../types/issue'
import type { NoteTarget } from '../types/library'
import { cfg } from '../lib/readingLength'
import { color } from '../theme/tokens'
import { useCompact } from '../hooks/useCompact'
import { NoteDrawer } from './NoteDrawer'
import { Masthead } from './sections/Masthead'
import { EditionHead } from './sections/EditionHead'
import { Lead } from './sections/Lead'
import { Connections } from './sections/Connections'
import { StandaloneSummaries } from './sections/StandaloneSummaries'
import { Questions } from './sections/Questions'
import { Apply } from './sections/Apply'
import { Wildcard } from './sections/Wildcard'
import { Forgotten } from './sections/Forgotten'
import { Colophon } from './sections/Colophon'
import { WhyTheseNotes } from './sections/WhyTheseNotes'
import { Review } from './sections/Review'
import type { SectionKey } from '../types/review'

export function Issue({ issue, minutes }: { issue: IssueResponse; minutes: number }) {
  const c = cfg(minutes)
  const { content } = issue
  const [openNote, setOpenNote] = useState<NoteTarget | null>(null)
  const openByTitle = (title: string) => setOpenNote({ title })
  // Only the sections this edition actually showed at this reading length.
  const shownSections: SectionKey[] = (['lead',
    content.connections.length ? 'connections' : null,
    c.summaries && content.standalone_summaries.length ? 'summaries' : null,
    content.questions.length ? 'questions' : null,
    c.apply && content.apply.length ? 'apply' : null,
    c.wildcard && content.wildcard ? 'wildcard' : null,
    c.forgotten && content.forgotten ? 'forgotten' : null] as (SectionKey | null)[]).filter((s): s is SectionKey => !!s)
  const compact = useCompact()
  const dateLabel = new Date(issue.issue_date + 'T00:00:00').toLocaleDateString('en-GB',
    { weekday: 'long', day: 'numeric', month: 'long' })
  return (
    <article style={{ background: color.paper, padding: compact ? '28px 18px 44px' : '56px clamp(28px,6vw,88px) 64px', overflowWrap: 'break-word' }}>
      <div style={{ maxWidth: 900, margin: '0 auto' }}>
        <Masthead issueNo={issue.issue_no} dateLabel={dateLabel} />
        <EditionHead dek={content.dek} title={content.title}
          standfirst={content.standfirst} sources={content.sources} onOpenNote={openByTitle} />
        <Lead source={content.lead} />
        <Connections items={content.connections.slice(0, c.connections)} />
        {c.summaries && <StandaloneSummaries items={content.standalone_summaries} onOpenNote={openByTitle} />}
        <Questions items={content.questions.slice(0, c.questions)} />
        {c.apply && <Apply items={content.apply.slice(0, c.applyN)} />}
        {c.wildcard && content.wildcard && <Wildcard wildcard={content.wildcard} />}
        {c.forgotten && content.forgotten && <Forgotten forgotten={content.forgotten} />}
        <WhyTheseNotes reasons={issue.reasons ?? []} onOpenNote={openByTitle} />
        <Colophon issueNo={issue.issue_no} />
        <Review issueId={issue.id} themeLabel={issue.theme_label}
          connections={content.connections.slice(0, c.connections)} sections={shownSections} />
      </div>
      <NoteDrawer target={openNote} onClose={() => setOpenNote(null)} onNavigate={setOpenNote} />
    </article>
  )
}
