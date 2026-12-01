import Markdown from 'react-markdown'
import { color, font } from '../theme/tokens'

export function LeadMarkdown({ source }: { source: string }) {
  // `firstPara` is re-created every render and mutated synchronously while
  // react-markdown renders the paragraphs in this same pass, so the drop cap
  // reliably lands on the first paragraph only. (Safe closure mutation.)
  let firstPara = true
  return (
    <Markdown
      components={{
        p({ children }) {
          const dropCap = firstPara
          // eslint-disable-next-line react-hooks/immutability -- see note above
          firstPara = false
          return (
            <p style={{ fontSize: 'clamp(17.5px,4.5vw,19px)', lineHeight: 1.72, color: color.inkBody, marginTop: 24 }}>
              {dropCap ? <DropCap>{children}</DropCap> : children}
            </p>
          )
        },
        h2({ children }) {
          return <h2 style={{ fontFamily: font.display, fontWeight: 600, fontSize: 'clamp(22px,5.6vw,26px)',
            letterSpacing: '-.01em', color: color.inkStrong, margin: '10px 0 2px' }}>{children}</h2>
        },
        blockquote({ children }) {
          return <blockquote style={{ fontFamily: font.display, fontStyle: 'italic', fontWeight: 500,
            fontSize: 'clamp(21px,5.4vw,28px)', lineHeight: 1.34, color: color.accent, padding: '8px 0 8px clamp(14px,4vw,26px)',
            borderLeft: `2px solid ${color.gold}`, margin: '8px 0' }}>{children}</blockquote>
        },
        ul({ children }) { return <ul style={{ listStyle: 'none', paddingLeft: 2 }}>{children}</ul> },
        li({ children }) {
          return <li style={{ display: 'flex', gap: 'clamp(10px,3vw,14px)', fontSize: 'clamp(17px,4.4vw,18px)', lineHeight: 1.55,
            color: color.inkBody, marginBottom: 11 }}>
            <span style={{ color: color.accent, fontWeight: 700 }}>—</span><span>{children}</span></li>
        },
      }}
    >{source}</Markdown>
  )
}

function DropCap({ children }: { children: React.ReactNode }) {
  // wrap: render first character large. react-markdown gives children as nodes;
  // for the fixture the first child is a string, so split it.
  if (Array.isArray(children) && typeof children[0] === 'string') {
    const [head, ...rest] = children
    return <>
      <span style={{ float: 'left', fontFamily: font.display, fontWeight: 600, fontSize: 'clamp(62px,17vw,88px)',
        lineHeight: .72, padding: '9px clamp(8px,2.5vw,14px) 0 0', color: color.accent }}>{head[0]}</span>
      {head.slice(1)}{rest}
    </>
  }
  return <>{children}</>
}
