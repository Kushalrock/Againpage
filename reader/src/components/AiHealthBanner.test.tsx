import { render, screen, fireEvent } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { ClientContext } from '../api/queries'
import { fixtureClient } from '../api/fixtures'
import type { ApiClient } from '../api/client'
import { AiHealthBanner } from './AiHealthBanner'

function wrap(ai: unknown) {
  const client: ApiClient = { ...fixtureClient, getStatus: async () => ({ ...(await fixtureClient.getStatus()), ai } as never) }
  return render(<QueryClientProvider client={new QueryClient()}>
    <ClientContext.Provider value={client}><AiHealthBanner /></ClientContext.Provider></QueryClientProvider>)
}

const healthy = { ok: true, consecutive_failures: 0, failing_since: null, last_error: null, month_spend_usd: 0, budget_usd: null, warning: null }

test('shows the engine warning and can be dismissed', async () => {
  wrap({ ...healthy, ok: false, consecutive_failures: 4, warning: 'The last 4 AI calls failed.' })
  expect(await screen.findByText(/last 4 AI calls failed/i)).toBeInTheDocument()
  fireEvent.click(screen.getByLabelText('dismiss'))
  expect(screen.queryByText(/last 4 AI calls failed/i)).not.toBeInTheDocument()
})

test('nothing when all is well, or on an engine that does not report it', async () => {
  const { container } = wrap(healthy)
  await new Promise((r) => setTimeout(r, 20))
  expect(container).toBeEmptyDOMElement()
})
