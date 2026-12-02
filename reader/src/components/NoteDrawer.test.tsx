import { render, screen, fireEvent } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { ClientContext } from '../api/queries'
import { fixtureClient } from '../api/fixtures'
import { NoteDrawer } from './NoteDrawer'

function wrap(title: string | null, onClose: () => void = () => {}, id?: string) {
  const qc = new QueryClient()
  return render(<QueryClientProvider client={qc}>
    <ClientContext.Provider value={fixtureClient}>
      <NoteDrawer target={title ? { title, id } : null} onClose={onClose} />
    </ClientContext.Provider></QueryClientProvider>)
}

test('fetches and renders the expanded note', async () => {
  wrap('Amor Fati')
  expect(await screen.findByRole('heading', { name: 'Amor Fati' })).toBeInTheDocument()
  expect(await screen.findByText(/standalone reading/i)).toBeInTheDocument()
})

test('close button fires onClose', async () => {
  let closed = false
  wrap('Amor Fati', () => { closed = true })
  await screen.findByRole('heading', { name: 'Amor Fati' })
  fireEvent.click(screen.getByLabelText('close'))
  expect(closed).toBe(true)
})

test('no title → nothing fetched (no heading)', () => {
  wrap(null)
  expect(screen.queryByRole('heading')).not.toBeInTheDocument()
})

test('shows saved status, regenerate, and connected notes (by id)', async () => {
  wrap('The Dichotomy of Control', () => {}, 'dichotomy')
  expect(await screen.findByText('Saved')).toBeInTheDocument()
  expect(screen.getByRole('button', { name: 'Regenerate' })).toBeInTheDocument()
  expect(await screen.findByRole('button', { name: 'Amor Fati' })).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /Zettelkasten as a partner · similar/ })).toBeInTheDocument()
})

test('regenerate swaps in a fresh summary', async () => {
  wrap('Amor Fati', () => {}, 'amor-fati')
  fireEvent.click(await screen.findByRole('button', { name: 'Regenerate' }))
  expect(await screen.findByText('Fresh')).toBeInTheDocument()
})
