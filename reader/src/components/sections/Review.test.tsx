import { render, screen, fireEvent, waitFor, within } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { vi } from 'vitest'
import { ClientContext } from '../../api/queries'
import { fixtureClient } from '../../api/fixtures'
import type { ApiClient } from '../../api/client'
import { Review } from './Review'

const conns = [{ flavor: 'discovery' as const, a: 'Amor Fati', b: 'Dichotomy of Control', overlap: 'o', text: 't' }]

function wrap(client: ApiClient = fixtureClient, issueId = 'issue-1') {
  const qc = new QueryClient()
  return render(<QueryClientProvider client={qc}><ClientContext.Provider value={client}>
    <Review issueId={issueId} themeLabel="Amor Fati" connections={conns} sections={['lead', 'questions']} />
  </ClientContext.Provider></QueryClientProvider>)
}

test('sends rating, theme verdict + rename, connection verdicts, section thumbs and a note', async () => {
  const saveReview = vi.fn(fixtureClient.saveReview)
  wrap({ ...fixtureClient, saveReview })
  fireEvent.click(await screen.findByRole('radio', { name: '4 of 5' }))
  fireEvent.click(screen.getByRole('radio', { name: 'Partly' }))
  fireEvent.change(screen.getByPlaceholderText('Amor Fati'), { target: { value: 'Choosing what happens' } })
  fireEvent.click(within(screen.getByRole('radiogroup', { name: 'Amor Fati and Dichotomy of Control' }))
    .getByRole('radio', { name: 'Not really' }))
  fireEvent.click(screen.getByRole('button', { name: 'More like The lead' }))
  fireEvent.click(screen.getByRole('button', { name: 'Less like Questions to sit with' }))
  fireEvent.change(screen.getByPlaceholderText(/fewer questions/), { target: { value: 'Shorter please' } })
  fireEvent.click(screen.getByRole('button', { name: 'Send to the editor' }))
  await waitFor(() => expect(saveReview).toHaveBeenCalled())
  expect(saveReview.mock.calls[0]).toEqual(['issue-1', {
    rating: 4, theme_verdict: 'partly', theme_rename: 'Choosing what happens',
    sections: { lead: 1, questions: -1 },
    connections: [{ a: 'Amor Fati', b: 'Dichotomy of Control', verdict: 'not_really' }],
    note: 'Shorter please',
  }])
  expect(await screen.findByText(/Future editions will lean on this/)).toBeInTheDocument()
})

test('rename is only offered when the theme was not spot on; a saved review prefills', async () => {
  await fixtureClient.saveReview('issue-2', { rating: 5, theme_verdict: 'spot_on', theme_rename: null,
    sections: { lead: 1 }, connections: [{ a: 'Amor Fati', b: 'Dichotomy of Control', verdict: 'good' }], note: null })
  wrap(fixtureClient, 'issue-2')
  expect(await screen.findByRole('radio', { name: '5 of 5' })).toHaveAttribute('aria-checked', 'true')
  expect(screen.getByRole('radio', { name: 'Spot on' })).toHaveAttribute('aria-checked', 'true')
  expect(screen.queryByPlaceholderText('Amor Fati')).not.toBeInTheDocument()
  expect(screen.getByRole('radio', { name: 'Good link' })).toHaveAttribute('aria-checked', 'true')
  expect(screen.getByRole('button', { name: 'Update my review' })).toBeInTheDocument()
})

test('renders nothing against an engine without reviews', async () => {
  const { container } = wrap({ ...fixtureClient, getReview: async () => { throw new Error('/issues/x/review → 404') } })
  await waitFor(() => expect(container.querySelector('section')).toBeNull())
})
