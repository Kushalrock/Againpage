# Againpage reader

The React + TypeScript UI for Againpage: editions, library, map, archive,
onboarding and settings. It runs inside the desktop and Android apps, or in a
browser against any Againpage engine.

```bash
pnpm --filter reader dev        # http://localhost:5173 (engine: pnpm engine:serve)
pnpm --filter reader test       # vitest
pnpm --filter reader lint
pnpm --filter reader build
```

Where the reader finds its engine: an address injected by the app (main
device), else the address and access key saved in Settings, else
`VITE_API_BASE`, else `http://localhost:8000` (`src/api/base.ts`).

See the repository [README](../README.md) and [CONTRIBUTING](../CONTRIBUTING.md).
