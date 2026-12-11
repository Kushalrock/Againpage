import { render, screen, fireEvent } from '@testing-library/react'
import { vi } from 'vitest'
import { WhyTheseNotes } from './WhyTheseNotes'

const reasons = [
  { title: 'The Prince', role: 'anchor', why: 'Close to the heart of “Power”, last in an edition 40 days ago.' },
  { title: 'Tires', role: 'wildcard', why: 'From “Cars”, far from today’s theme.' },
]

test('hidden until opened, then lists each note with its reason', () => {
  render(<WhyTheseNotes reasons={reasons} />)
  expect(screen.queryByText(/close to the heart/i)).not.toBeInTheDocument()
  fireEvent.click(screen.getByText(/why these notes/i))
  expect(screen.getByText('The anchor')).toBeInTheDocument()
  expect(screen.getByText(/close to the heart/i)).toBeInTheDocument()
  expect(screen.getByText('The wildcard')).toBeInTheDocument()
})

test('a title opens the note', () => {
  const open = vi.fn()
  render(<WhyTheseNotes reasons={reasons} onOpenNote={open} />)
  fireEvent.click(screen.getByText(/why these notes/i))
  fireEvent.click(screen.getByText('Tires'))
  expect(open).toHaveBeenCalledWith('Tires')
})

test('renders nothing for editions without reasons', () => {
  const { container } = render(<WhyTheseNotes reasons={[]} />)
  expect(container).toBeEmptyDOMElement()
})
