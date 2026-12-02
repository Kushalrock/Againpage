import { render, screen, fireEvent, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { vi } from 'vitest'
import { ClientContext } from '../../api/queries'
import { fixtureClient } from '../../api/fixtures'
import type { ApiClient } from '../../api/client'
import { TimeoutsPanel } from './TimeoutsPanel'
import { getGeneralTimeoutSec } from '../../lib/timeouts'

afterEach(() => localStorage.clear())

function wrap(client: ApiClient = fixtureClient) {
  const qc = new QueryClient()
  render(<QueryClientProvider client={qc}><ClientContext.Provider value={client}>
    <TimeoutsPanel modelTimeout={120} /></ClientContext.Provider></QueryClientProvider>)
}

test('stepper saves the per-device general timeout', () => {
  wrap()
  fireEvent.click(screen.getByLabelText('Longer'))
  expect(getGeneralTimeoutSec()).toBe(25)
})

test('a preset saves the shared model timeout to the engine', async () => {
  const saveSettings = vi.fn(fixtureClient.saveSettings)
  wrap({ ...fixtureClient, saveSettings })
  expect(screen.getByRole('radio', { name: '2 min' })).toHaveAttribute('aria-checked', 'true')
  fireEvent.click(screen.getByRole('radio', { name: '5 min' }))
  await waitFor(() => expect(saveSettings).toHaveBeenCalled())
  expect(saveSettings.mock.calls[0][0]).toEqual({ model_timeout_seconds: 300 })
})
