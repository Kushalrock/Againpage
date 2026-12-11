import { useEffect, useRef } from 'react'
import { useSettings, useSaveSettings, useReindex, useStatus } from '../api/queries'
import { NotesFolderPanel } from '../components/settings/NotesFolderPanel'
import { AiSourcePanel } from '../components/settings/AiSourcePanel'
import { PreferencesPanel } from '../components/settings/PreferencesPanel'
import { AdvancedPanel } from '../components/settings/AdvancedPanel'
import { DevicePanel } from '../components/settings/DevicePanel'
import { TimeoutsPanel } from '../components/settings/TimeoutsPanel'
import { VaultAndSpendPanel } from '../components/settings/VaultAndSpendPanel'
import { AiAssistantsPanel } from '../components/settings/AiAssistantsPanel'
import { color, font } from '../theme/tokens'
import type { SettingsPatch } from '../types/settings'

const DEBOUNCE_MS = 400

export function Settings() {
  const { data, isLoading } = useSettings()
  const save = useSaveSettings()
  const reindex = useReindex()
  const status = useStatus()
  const reindexing = (status.data?.active_jobs ?? []).some((t) => t === 'ingest' || t === 'cluster')
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)

  useEffect(() => () => {
    if (timer.current) clearTimeout(timer.current)
  }, [])

  if (isLoading || !data) return <div style={{ padding: 'clamp(24px,6vw,48px)' }}>Loading settings…</div>

  function scheduleSave(patch: SettingsPatch) {
    if (timer.current) clearTimeout(timer.current)
    timer.current = setTimeout(() => save.mutate(patch), DEBOUNCE_MS)
  }

  return (
    <div style={{ maxWidth: 720, margin: '0 auto', padding: 'clamp(28px,6vw,72px) clamp(16px,5vw,40px) clamp(40px,8vw,80px)' }}>
      <header style={{ borderBottom: `1px solid ${color.dark}`, paddingBottom: 20 }}>
        <h1
          style={{
            fontFamily: font.display, fontWeight: 600, fontSize: 'clamp(32px,4.5vw,44px)',
            letterSpacing: '-.015em', color: color.inkStrong,
          }}
        >
          Settings
        </h1>
        <p style={{ fontStyle: 'italic', color: color.muted, fontSize: 16, marginTop: 8 }}>
          Everything stays on your machine. Change it whenever.
        </p>
      </header>

      <NotesFolderPanel
        paths={data.vault_paths}
        excludedPaths={data.excluded_paths}
        count={data.vault_note_count}
        onChange={(patch) => save.mutate(patch)}
      />

      <AiSourcePanel
        settings={data}
        onSave={(patch) => save.mutateAsync(patch)}
        onReindex={() => reindex.mutateAsync(true)}
        busy={reindexing}
      />

      <PreferencesPanel settings={data} onChange={(patch) => scheduleSave(patch)} />

      <VaultAndSpendPanel settings={data} onSave={(patch) => save.mutate(patch)} />

      <AiAssistantsPanel />

      <TimeoutsPanel modelTimeout={data.model_timeout_seconds ?? 120} />

      <AdvancedPanel noteCount={data.vault_note_count} settings={data} />

      <DevicePanel />
    </div>
  )
}
