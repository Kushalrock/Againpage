import { afterEach, expect, test, vi } from 'vitest'
import { renderHook, act } from '@testing-library/react'
import { useCompact, COMPACT_QUERY } from './useCompact'

afterEach(() => { vi.unstubAllGlobals() })

test('false when matchMedia is unavailable (jsdom default)', () => {
  const { result } = renderHook(() => useCompact())
  expect(result.current).toBe(false)
})

test('tracks the compact media query and its changes', () => {
  let matches = true
  const listeners = new Set<() => void>()
  vi.stubGlobal('matchMedia', (q: string) => ({
    get matches() { return q === COMPACT_QUERY && matches },
    addEventListener: (_: string, cb: () => void) => listeners.add(cb),
    removeEventListener: (_: string, cb: () => void) => listeners.delete(cb),
  }))
  const { result } = renderHook(() => useCompact())
  expect(result.current).toBe(true)
  act(() => { matches = false; listeners.forEach((l) => l()) })
  expect(result.current).toBe(false)
})
