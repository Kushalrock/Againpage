import type { ReactNode } from 'react'
import { color, font } from '../../theme/tokens'
import { useSettings, useStatus } from '../../api/queries'
import { volumeLabel } from '../../lib/masthead'
import { Logo } from '../Logo'
import { useCompact } from '../../hooks/useCompact'

export type Screen = 'reader' | 'library' | 'map' | 'archive' | 'settings'

const NAV_ITEMS: { key: Screen; label: string; short: string }[] = [
  { key: 'reader', label: 'Reader', short: 'Reader' },
  { key: 'library', label: 'The Library', short: 'Library' },
  { key: 'map', label: 'The Map', short: 'Map' },
  { key: 'archive', label: 'The Archive', short: 'Archive' },
  { key: 'settings', label: 'Settings', short: 'Settings' },
]

// Stroke icons for the phone tab bar (currentColor).
const ICON_PATHS: Record<Screen, ReactNode> = {
  reader: <><rect x="3" y="4" width="14" height="16" rx="1" /><path d="M17 8h3v10a2 2 0 0 1-2 2M7 8h6M7 12h6M7 16h4" /></>,
  library: <path d="M4 4h4v16H4zM10 4h4v16h-4zM16 5l3.5-1 2.5 15.5-3.5 1z" />,
  map: <><circle cx="6" cy="6" r="2.5" /><circle cx="18" cy="8" r="2.5" /><circle cx="10" cy="18" r="2.5" /><path d="M8.4 6.4l7.2 1.2M6.8 8.4l2.3 7.2M16.6 10.1l-5.2 5.8" /></>,
  archive: <><rect x="3" y="4" width="18" height="5" rx="1" /><path d="M5 9v10h14V9M10 13h4" /></>,
  settings: <><path d="M4 7h10M18 7h2M4 17h4M12 17h8" /><circle cx="16" cy="7" r="2" /><circle cx="10" cy="17" r="2" /></>,
}

// Height of the phone tab bar, excluding the gesture-bar safe area.
const TAB_H = 60

export function AppShell({
  active,
  onNavigate,
  children,
}: {
  active: Screen
  onNavigate: (screen: Screen) => void
  children: ReactNode
}) {
  const { data: settings } = useSettings()
  const { data: status } = useStatus()
  const folders = settings?.vault_paths ?? []
  const latestNo = status?.issue_count ?? 0   // editions published so far → current No.
  const compact = useCompact()

  // Phone: no sidebar — the content takes the full width and navigation moves
  // to a fixed bottom tab bar (thumb-reachable, above the gesture bar).
  if (compact) {
    return (
      <div style={{ minHeight: 'var(--app-h)' }}>
        <main style={{ minWidth: 0, paddingBottom: TAB_H }}>{children}</main>
        <nav
          aria-label="primary"
          style={{
            position: 'fixed', left: 0, right: 0, bottom: 0, zIndex: 30,
            background: color.dark, borderTop: `1px solid ${color.darkRule}`,
            display: 'flex',
            paddingBottom: 'env(safe-area-inset-bottom)',
            paddingLeft: 'env(safe-area-inset-left)', paddingRight: 'env(safe-area-inset-right)',
          }}
        >
          {NAV_ITEMS.map((item) => {
            const isActive = item.key === active
            return (
              <button
                key={item.key}
                type="button"
                aria-label={item.label}
                aria-current={isActive ? 'page' : undefined}
                onClick={() => onNavigate(item.key)}
                style={{
                  flex: 1, height: TAB_H, minWidth: 0,
                  display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'center', gap: 3,
                  background: 'transparent', border: 'none', cursor: 'pointer',
                  borderTop: `2px solid ${isActive ? color.gold : 'transparent'}`,
                  color: isActive ? color.paper : color.onDark, fontFamily: font.body,
                  WebkitTapHighlightColor: 'transparent',
                }}
              >
                <svg aria-hidden="true" width="20" height="20" viewBox="0 0 24 24" fill="none"
                  stroke={isActive ? color.gold : 'currentColor'} strokeWidth="1.6" strokeLinejoin="round">
                  {ICON_PATHS[item.key]}
                </svg>
                <span style={{ fontSize: 12, letterSpacing: '.02em' }}>{item.short}</span>
              </button>
            )
          })}
        </nav>
      </div>
    )
  }

  return (
    <div style={{ display: 'flex', minHeight: 'var(--app-h)' }}>
      <aside
        style={{
          flex: '0 0 240px',
          background: color.dark,
          color: color.onDark,
          display: 'flex',
          flexDirection: 'column',
          position: 'sticky',
          top: 'env(safe-area-inset-top)',
          height: 'var(--app-h)',
          padding: '26px 0',
        }}
      >
        <div style={{ padding: '0 26px 26px', borderBottom: `1px solid ${color.darkRule}` }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 11 }}>
            <Logo size={30} />
            <div style={{ fontFamily: font.display, fontWeight: 600, fontSize: 24, color: color.paper }}>
              Againpage
            </div>
          </div>
          {latestNo > 0 && (
            <div
              style={{
                fontSize: 11,
                letterSpacing: '.14em',
                textTransform: 'uppercase',
                color: color.fainter,
                marginTop: 4,
                fontWeight: 600,
              }}
            >
              {volumeLabel(latestNo)} · No. {latestNo}
            </div>
          )}
        </div>

        <nav style={{ display: 'flex', flexDirection: 'column', gap: 2, padding: '18px 14px', flex: 1 }}>
          {NAV_ITEMS.map((item) => {
            const isActive = item.key === active
            return (
              <button
                key={item.key}
                type="button"
                onClick={() => onNavigate(item.key)}
                style={{
                  background: isActive ? color.darkRule : 'transparent',
                  color: isActive ? color.paper : color.onDark,
                  border: 'none',
                  borderRadius: 5,
                  padding: '11px 14px',
                  fontSize: 15,
                  textAlign: 'left',
                  cursor: 'pointer',
                  fontFamily: font.body,
                }}
              >
                {item.label}
              </button>
            )
          })}
        </nav>

        <div style={{ padding: '18px 26px 0', borderTop: `1px solid ${color.darkRule}` }}>
          <div
            style={{
              fontSize: 11,
              letterSpacing: '.14em',
              textTransform: 'uppercase',
              color: color.fainter,
              fontWeight: 600,
            }}
          >
            {folders.length === 1 ? 'Notes folder' : 'Notes folders'}
          </div>
          {(folders.length ? folders : ['—']).map((p) => (
            <div
              key={p}
              style={{
                fontFamily: font.mono,
                fontSize: 12,
                color: color.onDark,
                marginTop: 6,
                wordBreak: 'break-all',
              }}
            >
              {p.replace(/^.*\/([^/]+\/[^/]+)$/, '…/$1')}
            </div>
          ))}
          <div
            style={{
              fontSize: 12,
              color: color.okDim,
              marginTop: 8,
              display: 'flex',
              alignItems: 'center',
              gap: 6,
            }}
          >
            <span
              style={{
                width: 7,
                height: 7,
                borderRadius: '50%',
                background: color.ok,
                display: 'inline-block',
              }}
            />
            local
          </div>
        </div>
      </aside>

      <main style={{ flex: 1, minWidth: 0 }}>{children}</main>
    </div>
  )
}
