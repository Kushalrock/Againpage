import { render, screen, fireEvent, within } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { ClientContext } from '../api/queries'
import { fixtureClient } from '../api/fixtures'
import { Library } from './Library'

function wrap() {
  const qc = new QueryClient()
  return render(<QueryClientProvider client={qc}>
    <ClientContext.Provider value={fixtureClient}><Library /></ClientContext.Provider>
  </QueryClientProvider>)
}

const titles = () => screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)

test('lists every note, including ones too short for editions', async () => {
  wrap()
  expect(await screen.findByText(/All 5 notes across your vault folders/)).toBeInTheDocument()
  expect(titles()).toContain('Scratchpad')
  expect(screen.getByText('Too short for editions')).toBeInTheDocument()
})

test('search and theme filter narrow the list', async () => {
  wrap()
  await screen.findByText(/All 5 notes/)
  fireEvent.change(screen.getByLabelText('Search notes'), { target: { value: 'slip-box' } })
  expect(titles()).toEqual(['Zettelkasten as a partner'])
  fireEvent.change(screen.getByLabelText('Search notes'), { target: { value: '' } })
  fireEvent.click(within(screen.getByRole('group', { name: 'Filter by theme' })).getByRole('button', { name: /Stoicism/ }))
  expect(titles()).toEqual(['Amor Fati', 'The Dichotomy of Control'])
})

test('tapping a note opens its summary drawer', async () => {
  wrap()
  await screen.findByText(/All 5 notes/)
  fireEvent.click(screen.getByRole('heading', { level: 3, name: 'Zettelkasten as a partner' }))
  expect(await screen.findByRole('heading', { level: 2, name: 'Zettelkasten as a partner' })).toBeInTheDocument()
  expect(await screen.findByText(/standalone reading/)).toBeInTheDocument()
})
