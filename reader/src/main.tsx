import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import './index.css'
import App from './App.tsx'
import { ClientContext } from './api/queries'
import { httpClient } from './api/http'
import { PlatformContext, tauriFolderPicker, tauriKeyStore, httpConnectionTest, tauriDeviceHost, hasDeviceHost } from './platform'
import { setLocalEngine } from './api/base'

const queryClient = new QueryClient()
const device = hasDeviceHost() ? tauriDeviceHost : null

// On the main device the engine runs inside the app: point the reader at it
// before the first request.
async function boot() {
  if (!device) return
  try {
    const info = await device.info()
    if (info.mode === 'main' && info.api) setLocalEngine({ api: info.api, key: info.key })
  } catch {
    /* no engine host: behave as a plain reader */
  }
}

void boot().then(() => createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <ClientContext.Provider value={httpClient()}>
        <PlatformContext.Provider
          value={{ folderPicker: tauriFolderPicker, keyStore: tauriKeyStore, connectionTest: httpConnectionTest(), device }}
        >
          <App />
        </PlatformContext.Provider>
      </ClientContext.Provider>
    </QueryClientProvider>
  </StrictMode>,
))
