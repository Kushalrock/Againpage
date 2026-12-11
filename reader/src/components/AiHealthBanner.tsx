import { useState } from 'react'
import { useStatus } from '../api/queries'
import { color, font } from '../theme/tokens'

/**
 * A quiet strip at the top of the app when the AI side needs attention:
 * calls keep failing, the month's spend passed the budget, or the OpenRouter
 * key is nearly out of credit. Dismissed until the warning changes.
 */
export function AiHealthBanner({ onOpenSettings }: { onOpenSettings?: () => void }) {
  const { data } = useStatus()
  const warning = data?.ai?.warning ?? null
  const [dismissed, setDismissed] = useState<string | null>(null)
  if (!warning || dismissed === warning) return null
  return (
    <div role="status" style={{ background: '#F3E3D3', borderBottom: `1px solid ${color.borderStrong}`, color: color.inkStrong,
      padding: '10px clamp(16px,4vw,32px)', display: 'flex', alignItems: 'center', gap: 14, flexWrap: 'wrap', fontFamily: font.body, fontSize: 15 }}>
      <span style={{ color: color.accent, fontWeight: 700 }}>!</span>
      <span style={{ flex: '1 1 240px', lineHeight: 1.45 }}>{warning}</span>
      {onOpenSettings && (
        <button type="button" onClick={onOpenSettings}
          style={{ background: 'transparent', border: `1px solid ${color.borderStrong}`, borderRadius: 5, padding: '6px 12px',
            fontSize: 14, color: color.inkStrong, cursor: 'pointer', fontFamily: font.body }}>Settings</button>
      )}
      <button type="button" aria-label="dismiss" onClick={() => setDismissed(warning)}
        style={{ background: 'transparent', border: 'none', fontSize: 22, lineHeight: 1, color: color.faint, cursor: 'pointer' }}>×</button>
    </div>
  )
}
