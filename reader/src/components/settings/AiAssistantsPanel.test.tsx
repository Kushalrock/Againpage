import { render, screen, fireEvent, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { ClientContext } from '../../api/queries'
import { fixtureClient } from '../../api/fixtures'
import type { ApiClient } from '../../api/client'
import type { McpConfig } from '../../types/mcp'
import { AiAssistantsPanel } from './AiAssistantsPanel'

function wrap(over: Partial<ApiClient>) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const client = { ...fixtureClient, ...over } as ApiClient
  render(<QueryClientProvider client={qc}><ClientContext.Provider value={client}><AiAssistantsPanel /></ClientContext.Provider></QueryClientProvider>)
}

test('hidden when the engine has no MCP (older than 0.3.1)', async () => {
  const getMcpConfig = vi.fn(async (): Promise<McpConfig> => { throw new Error('/mcp/config → 404') })
  wrap({ getMcpConfig })
  await waitFor(() => expect(getMcpConfig).toHaveBeenCalled())
  expect(screen.queryByText(/AI assistants/i)).toBeNull()
})

test('off by default; switching on shows sharing level, masked key and setup snippets', async () => {
  let cfg: McpConfig = { enabled: false, key: null, level: 'summaries' }
  const saveMcpConfig = vi.fn(async (p: { enabled?: boolean; level?: McpConfig['level'] }) => {
    cfg = { ...cfg, ...p, key: cfg.key ?? 'apm_secret123' }
    return cfg
  })
  wrap({ getMcpConfig: async () => cfg, saveMcpConfig, getMcpLog: async () => ({ calls: [{ at: '2026-12-12T08:00:00Z', tool: 'search_notes', args: '{"query":"leverage"}', ok: true }] }) })
  const toggle = await screen.findByLabelText(/let ai assistants read againpage/i)
  expect(toggle).not.toBeChecked()
  expect(screen.queryByText(/what they can see/i)).toBeNull()

  fireEvent.click(toggle)
  await screen.findByText(/what they can see/i)
  expect(saveMcpConfig).toHaveBeenCalledWith({ enabled: true })
  expect(screen.getByLabelText(/editions and note summaries/i)).toBeChecked()
  expect(screen.getByText(/claude mcp add --transport http/)).toHaveTextContent('Bearer apm_••')
  expect(document.body.textContent).not.toContain('apm_secret123')
  expect(await screen.findByText('search_notes')).toBeInTheDocument()

  fireEvent.click(screen.getByLabelText(/full note text/i))
  await waitFor(() => expect(saveMcpConfig).toHaveBeenCalledWith({ level: 'full' }))
})
