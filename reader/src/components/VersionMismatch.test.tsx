import { render, screen, fireEvent } from '@testing-library/react'
import { VersionMismatch } from './VersionMismatch'

test('engine-too-old shows the upgrade command, versions, and Retry', () => {
  let retried = 0
  render(<VersionMismatch kind="engine-too-old" engineVersion="0.3.0" readerVersion="0.4.0"
    minEngine="0.4.0" minReader="0.1.0" onRetry={() => { retried += 1 }} />)
  expect(screen.getByText(/fallen behind/i)).toBeInTheDocument()
  expect(screen.getByText('git pull && docker compose up --build -d')).toBeInTheDocument()
  expect(screen.getByText(/0\.3\.0 ·/)).toBeInTheDocument()          // shows current engine version
  fireEvent.click(screen.getByRole('button', { name: /retry|try again/i }))
  expect(retried).toBe(1)
})

test('an old 0.2.x (Python) server gets upgrade steps, not git pull', () => {
  render(<VersionMismatch kind="engine-too-old" engineVersion="0.2.2" readerVersion="0.3.0"
    minEngine="0.2.3" minReader="0.1.0" onRetry={() => {}} />)
  expect(screen.getByText(/old Againpage server \(0\.2\.x\)/)).toBeInTheDocument()
  expect(screen.getByRole('button', { name: /upgrade steps/i })).toBeInTheDocument()
  expect(screen.queryByText(/docker compose/)).not.toBeInTheDocument()
})

test('an engine too old to report a version is treated as the old server', () => {
  render(<VersionMismatch kind="engine-too-old" engineVersion={null} readerVersion="0.3.0"
    minEngine="0.2.3" minReader="0.1.0" onRetry={() => {}} />)
  expect(screen.getByRole('button', { name: /upgrade steps/i })).toBeInTheDocument()
})

test('reader-too-old shows update-your-reader copy and NO shell command', () => {
  render(<VersionMismatch kind="reader-too-old" engineVersion="0.2.0" readerVersion="0.1.0"
    minEngine="0.1.4" minReader="0.2.0" onRetry={() => {}} />)
  expect(screen.getByText(/update your reader/i)).toBeInTheDocument()
  expect(screen.queryByText(/docker compose/)).not.toBeInTheDocument()
})
