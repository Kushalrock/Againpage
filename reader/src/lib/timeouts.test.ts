import { afterEach, expect, test } from 'vitest'
import { aiTimeoutMs, clampGeneral, generalTimeoutMs, getGeneralTimeoutSec, setGeneralTimeoutSec,
  setModelTimeoutSec, GENERAL_DEFAULT } from './timeouts'

afterEach(() => { localStorage.clear(); setModelTimeoutSec(undefined) })

test('general timeout defaults, clamps and persists per device', () => {
  expect(getGeneralTimeoutSec()).toBe(GENERAL_DEFAULT)
  expect(setGeneralTimeoutSec(45)).toBe(45)
  expect(generalTimeoutMs()).toBe(45_000)
  expect(setGeneralTimeoutSec(1)).toBe(5)
  expect(clampGeneral(9999)).toBe(120)
  localStorage.setItem('againpage.timeoutSec', 'garbage')
  expect(getGeneralTimeoutSec()).toBe(GENERAL_DEFAULT)
})

test('AI requests wait 30 s past the engine model timeout', () => {
  expect(aiTimeoutMs()).toBe(150_000)
  setModelTimeoutSec(300)
  expect(aiTimeoutMs()).toBe(330_000)
})
