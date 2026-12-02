import { render, screen, fireEvent } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { ClientContext } from '../api/queries'
import { fixtureClient } from '../api/fixtures'
import { MindMap } from './MindMap'

function wrap(focusId?: string) {
  const qc = new QueryClient()
  return render(<QueryClientProvider client={qc}>
    <ClientContext.Provider value={fixtureClient}><MindMap focusId={focusId} /></ClientContext.Provider>
  </QueryClientProvider>)
}

test('draws every note and theme with legend toggles', async () => {
  wrap()
  expect(await screen.findByRole('img', { name: 'Map of 5 notes in 4 themes' })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: 'Wikilinks' })).toHaveAttribute('aria-pressed', 'true')
  fireEvent.click(screen.getByRole('button', { name: 'Never linked' }))
  expect(screen.getByRole('button', { name: 'Never linked' })).toHaveAttribute('aria-pressed', 'false')
})

test('tapping a note shows its card; Read summary opens the drawer', async () => {
  wrap()
  fireEvent.click(await screen.findByText('The Dichotomy of Control'))
  expect(screen.getByText('1 link')).toBeInTheDocument()
  expect(screen.getByText('1 never linked')).toBeInTheDocument()
  fireEvent.click(screen.getByRole('button', { name: 'Read summary' }))
  expect(await screen.findByRole('heading', { level: 2, name: 'The Dichotomy of Control' })).toBeInTheDocument()
})

test('a focused note opens selected; search flies to a note', async () => {
  wrap('amor-fati')
  expect(await screen.findByRole('button', { name: 'Read summary' })).toBeInTheDocument()
  fireEvent.change(screen.getByLabelText('Find a note on the map'), { target: { value: 'zettel' } })
  fireEvent.click(screen.getByRole('option', { name: /Zettelkasten as a partner/ }))
  expect(screen.getAllByText('Zettelkasten as a partner').length).toBeGreaterThan(1)   // label + card
  expect(screen.getByText('1 link')).toBeInTheDocument()
})

test('themes view shows theme bubbles with counts', async () => {
  wrap()
  await screen.findByRole('img', { name: /Map of/ })
  fireEvent.click(screen.getByRole('button', { name: 'Themes' }))
  expect(screen.getByText('Stoicism')).toBeInTheDocument()
  expect(screen.getByText('2 notes')).toBeInTheDocument()
  expect(screen.getByText('Unthemed')).toBeInTheDocument()   // notes without a theme get their own group
})
