import { useEffect, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useClient } from '../../api/queries'
import { apiBase } from '../../api/base'
import { usePlatform } from '../../platform'
import { isAndroid } from '../../platform/mobile'
import { color, font } from '../../theme/tokens'
import type { McpConfig, McpLevel } from '../../types/mcp'

const label = { fontSize: 11, letterSpacing: '.18em', textTransform: 'uppercase', color: color.faint, fontWeight: 600 } as const
const ghost = {
  background: 'transparent', border: `1px solid ${color.borderStrong}`, borderRadius: 5,
  padding: '7px 14px', fontSize: 13.5, color: color.muted, cursor: 'pointer', fontFamily: font.body,
} as const
const code = {
  display: 'block', whiteSpace: 'pre-wrap', wordBreak: 'break-all', background: color.card,
  border: `1px solid ${color.border}`, borderRadius: 5, padding: '10px 12px',
  fontFamily: font.mono, fontSize: 12.5, color: color.inkStrong, marginTop: 6,
} as const

const LEVELS: { value: McpLevel; title: string; text: string }[] = [
  { value: 'editions', title: 'Editions only', text: 'Assistants can read the editions Againpage has written. Nothing from the notes themselves.' },
  { value: 'summaries', title: 'Editions and note summaries (recommended)', text: 'Also search your notes by meaning and read each note’s summary, themes and links.' },
  { value: 'full', title: 'Full note text', text: 'Also the complete text of a note when an assistant asks for it.' },
]

const MASK = 'apm_••••••••••••'

/**
 * Settings → AI assistants. Turns on the engine's MCP endpoint so Claude Code,
 * Cursor, Codex, Claude Desktop… can read editions and notes. Off by default,
 * read-only, with its own key. Hidden on phones (a paused phone can't answer)
 * and on engines older than 0.3.1 (no /mcp).
 */
export function AiAssistantsPanel() {
  const client = useClient()
  const qc = useQueryClient()
  const { device } = usePlatform()
  const [exe, setExe] = useState<string | null>(null)
  const [showKey, setShowKey] = useState(false)
  const [copied, setCopied] = useState('')
  const [error, setError] = useState('')
  const phone = isAndroid()
  const cfg = useQuery({ queryKey: ['mcp-config'], queryFn: () => client.getMcpConfig(), retry: false, enabled: !phone })
  const log = useQuery({ queryKey: ['mcp-log'], queryFn: () => client.getMcpLog(), retry: false, enabled: !!cfg.data?.enabled })

  useEffect(() => {
    if (device) device.info().then((i) => setExe(i.exe ?? null), () => setExe(null))
  }, [device])

  if (phone || cfg.isError || !cfg.data) return null
  const c = cfg.data

  async function change(f: () => Promise<McpConfig>) {
    setError('')
    try {
      qc.setQueryData(['mcp-config'], await f())
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
    }
  }
  async function copy(text: string, what: string) {
    try { await navigator.clipboard.writeText(text); setCopied(what) } catch { /* clipboard blocked */ }
  }

  const url = apiBase().replace(/\/+$/, '') + '/mcp'
  const key = c.key ?? ''
  const shown = (s: string) => (showKey ? s : s.split(key).join(MASK))
  const snippets = [
    {
      id: 'claude-code', title: 'Claude Code', where: 'Run in a terminal:',
      text: `claude mcp add --transport http --scope user againpage ${url} --header "Authorization: Bearer ${key}"`,
    },
    {
      id: 'cursor', title: 'Cursor', where: 'Add to ~/.cursor/mcp.json:',
      text: JSON.stringify({ mcpServers: { againpage: { url, headers: { Authorization: `Bearer ${key}` } } } }, null, 2),
    },
    {
      id: 'codex', title: 'Codex', where: 'Add to ~/.codex/config.toml:',
      text: `[mcp_servers.againpage]\nurl = "${url}"\nhttp_headers = { Authorization = "Bearer ${key}" }`,
    },
    exe
      ? {
          id: 'claude-desktop', title: 'Claude Desktop', where: 'Add to claude_desktop_config.json (Settings → Developer → Edit Config), then restart Claude Desktop:',
          text: JSON.stringify({ mcpServers: { againpage: { command: exe, args: ['mcp', '--url', url, '--key', key] } } }, null, 2),
        }
      : {
          id: 'claude-desktop', title: 'Claude Desktop', where: 'Needs Node.js. Add to claude_desktop_config.json, then restart Claude Desktop:',
          text: JSON.stringify({ mcpServers: { againpage: { command: 'npx', args: ['-y', 'mcp-remote', url, '--header', `Authorization: Bearer ${key}`] } } }, null, 2),
        },
  ]

  return (
    <div style={{ padding: '28px 0', borderBottom: `1px solid ${color.border}` }}>
      <div style={label}>AI assistants (MCP)</div>
      <p style={{ fontSize: 14, lineHeight: 1.55, color: color.muted, marginTop: 6 }}>
        Let AI assistants on your devices (Claude Code, Cursor, Codex, Claude Desktop…) read your editions and search your notes
        while you work with them. Read-only, with its own key.
      </p>
      <label style={{ display: 'flex', gap: 10, alignItems: 'center', marginTop: 12, fontSize: 15, color: color.ink, cursor: 'pointer' }}>
        <input type="checkbox" checked={c.enabled} onChange={(e) => change(() => client.saveMcpConfig({ enabled: e.target.checked }))} />
        Let AI assistants read Againpage
      </label>
      {error && <div style={{ fontSize: 13.5, color: color.accent, marginTop: 8 }}>{error}</div>}

      {c.enabled && (
        <>
          <div style={{ ...label, marginTop: 24 }}>What they can see</div>
          <div role="radiogroup" aria-label="what assistants can see" style={{ marginTop: 8, display: 'grid', gap: 8 }}>
            {LEVELS.map((l) => (
              <label key={l.value} style={{ display: 'flex', gap: 10, alignItems: 'flex-start', cursor: 'pointer' }}>
                <input type="radio" name="mcp-level" checked={c.level === l.value} style={{ marginTop: 4 }}
                  onChange={() => change(() => client.saveMcpConfig({ level: l.value }))} />
                <span>
                  <span style={{ fontSize: 15, color: color.ink }}>{l.title}</span>
                  <span style={{ display: 'block', fontSize: 13.5, color: color.muted, lineHeight: 1.5 }}>{l.text}</span>
                </span>
              </label>
            ))}
          </div>
          <p style={{ fontSize: 13.5, lineHeight: 1.55, color: color.muted, marginTop: 10 }}>
            Whatever an assistant reads goes to the AI model it uses, which is usually in the cloud. Folders you’ve excluded stay excluded.
          </p>

          <div style={{ ...label, marginTop: 24 }}>Connect an assistant</div>
          <div style={{ fontSize: 14, color: color.muted, marginTop: 6 }}>
            Address <code style={{ fontFamily: font.mono, color: color.inkStrong }}>{url}</code>{' · '}key{' '}
            <code style={{ fontFamily: font.mono, color: color.inkStrong }}>{showKey ? key : MASK}</code>
          </div>
          <div style={{ display: 'flex', gap: 8, marginTop: 8, flexWrap: 'wrap' }}>
            <button type="button" style={ghost} onClick={() => setShowKey((s) => !s)}>{showKey ? 'Hide key' : 'Show key'}</button>
            <button type="button" style={ghost} onClick={() => copy(key, 'key')}>{copied === 'key' ? 'Copied' : 'Copy key'}</button>
            <button type="button" style={ghost} onClick={() => {
              if (window.confirm('Make a new MCP key? Assistants using the old one stop working until you paste the new one.')) {
                void change(() => client.newMcpKey())
              }
            }}>New key</button>
          </div>
          {snippets.map((s) => (
            <details key={s.id} style={{ marginTop: 14 }}>
              <summary style={{ cursor: 'pointer', fontSize: 15, color: color.ink }}>{s.title}</summary>
              <div style={{ fontSize: 13.5, color: color.muted, marginTop: 6 }}>{s.where}</div>
              <code style={code}>{shown(s.text)}</code>
              <button type="button" style={{ ...ghost, marginTop: 6 }} onClick={() => copy(s.text, s.id)}>
                {copied === s.id ? 'Copied' : 'Copy'}
              </button>
            </details>
          ))}
          <p style={{ fontSize: 13.5, lineHeight: 1.55, color: color.muted, marginTop: 14 }}>
            Assistants reach Againpage at the address above, so use them on this device or over your private network (e.g. Tailscale).
            Putting this engine on a public web address isn’t recommended: the key would be all that protects your notes.
          </p>

          <div style={{ ...label, marginTop: 24 }}>Recent requests</div>
          {log.data && log.data.calls.length > 0 ? (
            <ul style={{ listStyle: 'none', padding: 0, margin: '8px 0 0', display: 'grid', gap: 4 }}>
              {log.data.calls.slice(0, 10).map((call, i) => (
                <li key={i} style={{ fontSize: 13.5, color: call.ok ? color.muted : color.accent }}>
                  <span style={{ fontFamily: font.mono }}>{new Date(call.at).toLocaleString()}</span>{' · '}
                  <strong style={{ color: color.ink }}>{call.tool}</strong>
                  {call.args !== '{}' && <span style={{ fontFamily: font.mono }}> {call.args}</span>}
                  {!call.ok && ' (failed)'}
                </li>
              ))}
            </ul>
          ) : (
            <div style={{ fontSize: 13.5, color: color.faint, fontStyle: 'italic', marginTop: 6 }}>No assistant has asked anything yet.</div>
          )}
        </>
      )}
    </div>
  )
}
