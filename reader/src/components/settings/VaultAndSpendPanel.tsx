import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useClient } from '../../api/queries'
import { color, font } from '../../theme/tokens'
import type { Settings, SettingsPatch } from '../../types/settings'

const label = { fontSize: 11, letterSpacing: '.18em', textTransform: 'uppercase', color: color.faint, fontWeight: 600 } as const
const input = {
  background: color.card, border: `1px solid ${color.borderStrong}`, borderRadius: 5,
  padding: '10px 12px', fontFamily: font.mono, fontSize: 14, color: color.ink, minWidth: 0,
} as const
const button = {
  background: color.dark, border: `1px solid ${color.dark}`, borderRadius: 5, padding: '10px 20px',
  fontSize: 14, color: color.paper, cursor: 'pointer', fontFamily: font.body,
} as const

const money = (n: number) => `$${n < 1 ? n.toFixed(3) : n.toFixed(2)}`

/**
 * Settings → saving editions into the vault, and what the AI is costing.
 * Engines older than 0.2.3 don't know either setting; the panel hides itself.
 */
export function VaultAndSpendPanel({ settings, onSave }: { settings: Settings; onSave: (patch: SettingsPatch) => void }) {
  const client = useClient()
  const supported = 'editions_folder' in settings
  const health = useQuery({ queryKey: ['ai-health'], queryFn: () => client.getAiHealth(), enabled: supported, retry: false, staleTime: 60_000 })
  const [folder, setFolder] = useState(settings.editions_folder ?? '')
  const [budget, setBudget] = useState(settings.monthly_budget_usd != null ? String(settings.monthly_budget_usd) : '')
  const [saved, setSaved] = useState('')
  if (!supported) return null

  const folderDirty = folder.trim() !== (settings.editions_folder ?? '')
  const budgetNum = budget.trim() === '' ? null : Number(budget)
  const budgetValid = budgetNum === null || (Number.isFinite(budgetNum) && budgetNum >= 0)
  const budgetDirty = budgetValid && budgetNum !== (settings.monthly_budget_usd ?? null)
  const h = health.data

  return (
    <div style={{ padding: '28px 0', borderBottom: `1px solid ${color.border}` }}>
      <div style={label}>Editions in your vault</div>
      <p style={{ fontSize: 14, lineHeight: 1.55, color: color.muted, marginTop: 6 }}>
        Also save each edition as a markdown note, in this folder inside your notes. Leave blank to keep them only in Againpage.
        The folder is left out of indexing, so editions never feed back into editions.
      </p>
      <div style={{ display: 'flex', gap: 8, marginTop: 12, flexWrap: 'wrap' }}>
        <input aria-label="editions folder" value={folder} placeholder="e.g. Againpage" onChange={(e) => { setFolder(e.target.value); setSaved('') }}
          style={{ ...input, flex: '1 1 220px' }} />
        <button type="button" style={{ ...button, opacity: folderDirty ? 1 : 0.5 }} disabled={!folderDirty}
          onClick={() => { onSave({ editions_folder: folder.trim() || null }); setSaved('folder') }}>Save</button>
      </div>
      {saved === 'folder' && <div style={{ fontSize: 13, color: color.faint, fontStyle: 'italic', marginTop: 8 }}>Saved. The next edition lands there.</div>}

      <div style={{ ...label, marginTop: 30 }}>AI spending</div>
      {h && (
        <div style={{ fontSize: 15, color: color.ink, marginTop: 8, lineHeight: 1.6 }}>
          This month: <strong>{money(h.month_spend_usd)}</strong>
          {h.budget_usd != null && <> of your {money(h.budget_usd)} budget</>}
          {h.credits_used_usd != null && (
            <span style={{ color: color.muted }}>
              {' · '}OpenRouter key: {money(h.credits_used_usd)} used{h.credits_limit_usd != null ? ` of ${money(h.credits_limit_usd)}` : ''}
            </span>
          )}
          {!h.ok && h.last_error && (
            <div style={{ fontSize: 13.5, color: color.accent, marginTop: 4 }}>
              The last {h.consecutive_failures} AI {h.consecutive_failures === 1 ? 'call' : 'calls'} failed: {h.last_error}
            </div>
          )}
        </div>
      )}
      <p style={{ fontSize: 14, lineHeight: 1.55, color: color.muted, marginTop: 8 }}>
        Warn me when a month’s AI calls pass this amount (free models cost nothing). Editions keep coming; it’s only a warning.
      </p>
      <div style={{ display: 'flex', gap: 8, marginTop: 10, alignItems: 'center', flexWrap: 'wrap' }}>
        <span style={{ fontSize: 15, color: color.muted }}>$</span>
        <input aria-label="monthly budget" inputMode="decimal" value={budget} placeholder="no limit"
          onChange={(e) => { setBudget(e.target.value); setSaved('') }} style={{ ...input, width: 120 }} />
        <button type="button" style={{ ...button, opacity: budgetDirty ? 1 : 0.5 }} disabled={!budgetDirty}
          onClick={() => { onSave({ monthly_budget_usd: budgetNum }); setSaved('budget'); void health.refetch() }}>Save</button>
        {!budgetValid && <span style={{ fontSize: 13, color: color.accent }}>Enter an amount in dollars, or leave it blank.</span>}
        {saved === 'budget' && <span style={{ fontSize: 13, color: color.faint, fontStyle: 'italic' }}>Saved.</span>}
      </div>
    </div>
  )
}
