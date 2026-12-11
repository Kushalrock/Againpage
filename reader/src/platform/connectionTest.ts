import type { ConnectionTest } from './index'
import type { ProviderTestRequest, ProviderTestResult } from '../types/settings'
import { apiBase, authHeaders } from '../api/base'
export function httpConnectionTest(baseUrl?: string): ConnectionTest {
  return {
    async run(req: ProviderTestRequest): Promise<ProviderTestResult> {
      // Resolved per call: the engine address can change after startup.
      const res = await fetch((baseUrl ?? apiBase()) + '/provider/test', {
        method: 'POST', headers: { 'content-type': 'application/json', ...authHeaders() }, body: JSON.stringify(req) })
      return res.json()
    },
  }
}
