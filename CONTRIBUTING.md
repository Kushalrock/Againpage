# Contributing to Againpage

Thanks for your interest in Againpage. This document explains what the project
is, how the repository is laid out, how to get a development environment
running, and the conventions we follow. Read it once end-to-end before your
first change.

> **License note.** Againpage is **source-available** under the Functional
> Source License 1.1 (converting to Apache 2.0 on 1 January 2029 — see
> [`LICENSE`](./LICENSE)). By contributing, you agree that your contributions
> are licensed under the same terms.

---

## 1. What Againpage is

Againpage is a **local-first app** that turns your personal note vault (e.g. an
Obsidian folder of Markdown files) into a periodical: it composes a "morning
edition" — an original piece of writing that connects, resurfaces, and
reflects on your own notes — and presents it in a quiet reader.

One device is the **main device**: the engine runs there (inside the desktop
app, or headless as `againpage-server` on a server). Every other device is a
**reader** pointed at it. The engine keeps everything in one SQLite file and
talks to AI through a model you control (Ollama, OpenRouter, or any
OpenAI-compatible endpoint).

The pipeline, at a glance:

```
vault (.md files)
   │  scan, parse frontmatter / titles / wikilinks   (vault.rs)
   ▼
ingest ──► summarise + embed changed notes ──► SQLite   (pipeline.rs, db.rs)
   │
   ▼
themes: size-capped average-linkage clustering;
        theme size grows gently with the vault             (cluster.rs)
   │
   ▼
select today's notes: rotate themes and anchors,
connections, wildcard, forgotten — each with a reason    (selection.rs)
   │
   ▼
compose the edition (writer model) ──► reader renders it (pipeline.rs, prompts.rs)
```

---

## 2. Repository layout

A **pnpm workspace** (reader, desktop) plus two Cargo crates (engine, desktop
shell).

```
againpage/
├── engine/                 # Rust engine: library + againpage-server binary
│   ├── src/
│   │   ├── api.rs          # axum HTTP API the reader talks to (+ access-key check)
│   │   ├── runner.rs       # in-process job loop + schedule (when editions are due)
│   │   ├── pipeline.rs     # ingest, reindex, themes, edition generation
│   │   ├── cluster.rs      # theme clustering
│   │   ├── selection.rs    # which notes go into an edition, and why
│   │   ├── providers.rs    # OpenRouter / Ollama / custom; logs every AI call
│   │   ├── prompts.rs      # writer + summary prompts
│   │   ├── vault.rs        # scanning, titles, wikilinks, obsidian:// links
│   │   ├── db.rs           # SQLite schema + queries
│   │   ├── import.rs       # one-off import from the old Postgres engine
│   │   ├── mcp.rs          # MCP for AI assistants: /mcp tools, sharing levels, stdio bridge
│   │   ├── lib.rs          # start(Config) → a running engine
│   │   └── bin/server.rs   # headless server (serve | import | mcp | health | version)
│   ├── examples/simulate.rs# replay N days of picks on an export, no AI calls
│   ├── scripts/            # export-postgres.sql (migration from 0.2.2)
│   └── Dockerfile
│
├── reader/                 # Vite + React 19 + TS + Tailwind 4 UI
│   └── src/
│       ├── api/            # typed client, http (+ access key), queries, fixtures
│       ├── components/     # shell/, sections/, settings/, Issue, NoteDrawer, …
│       ├── pages/          # Reader, Library, MindMap, Archive, Settings, Onboarding
│       ├── lib/            # pure helpers
│       ├── types/          # API types
│       ├── theme/          # design tokens + fonts
│       └── platform/       # desktop / phone seams (folder picker, key store, device host)
│
├── desktop/src-tauri/      # Tauri v2 shell; engine_host.rs runs the engine on the main device
│   └── gen/android/…/      # MainActivity.kt + AgainpageBridge.kt (notes access, battery) for phone-as-main-device
├── docker-compose.yaml     # the engine as a headless server
├── scripts/clear-jobs.sh   # cancel stuck jobs through the API
└── LICENSE
```

---

## 3. Prerequisites

| Tool     | Version                       | Why                                 |
| -------- | ----------------------------- | ----------------------------------- |
| Node.js  | `v24.x` (see `.nvmrc`)        | reader / workspace tooling          |
| pnpm     | `10.30.3` (`packageManager`)  | workspace package manager           |
| Rust     | stable                        | the engine and the desktop shell    |
| Docker   | optional                      | only to run the engine as a server  |

---

## 4. Running in development

```bash
pnpm install
pnpm dev                     # desktop app with the reader in dev mode (Vite on :5173)
```

Choose **This is my main device** on first launch and the app runs the engine
itself (data in the app's data folder, `engine/againpage.db`).

To work on the reader in a browser against a standalone engine:

```bash
# terminal 1 — engine on http://127.0.0.1:8000 (data in engine/data)
pnpm engine:serve            # ≡ cd engine && cargo run --release --bin againpage-server
# terminal 2 — reader on http://localhost:5173
pnpm --filter reader dev
```

`againpage-server` reads `AGAINPAGE_DATA` (default `./data`), `AGAINPAGE_BIND`
(default `127.0.0.1:8000`) and `AGAINPAGE_TOKEN` (access key; none by default).
Provider keys and models are entered in the app.

To see how selection behaves on real data without calling any model, export an
engine's database (or use the Postgres export) and replay a month:

```bash
cd engine && cargo run --example simulate -- export.json /tmp/sim 30
```

---

## 5. Testing

```bash
pnpm engine:test                       # cargo test (engine)
cd engine && cargo clippy --all-targets -- -D warnings
pnpm --filter reader test              # Vitest + React Testing Library
pnpm --filter reader lint
pnpm --filter reader build             # tsc + vite build
```

Engine tests use temporary SQLite files and fake providers; they need no
network. Before opening a PR, run all of the above.

---

## 6. Conventions

- **Match the surrounding code.** Small, focused files with one clear job.
- **Tests with behaviour.** Reader components get RTL tests; engine logic gets
  Rust unit tests next to the code. Bug fixes start with a failing test.
- **The HTTP API is a contract.** The phone app and older desktop builds talk to
  newer engines: add fields, don't rename or remove them. Bump
  `MIN_READER_VERSION` (engine) or `MIN_ENGINE_VERSION` (reader) only for a
  real break.
- **Database.** All SQL lives in `db.rs`; the schema is created on open with
  `CREATE TABLE IF NOT EXISTS`. Existing users' files must keep opening: a
  new column needs an upgrade step (e.g. `ALTER TABLE … ADD COLUMN` when it is
  missing), not just an edit to the `CREATE TABLE`.
- **Providers.** All model I/O goes through `providers.rs`, which logs each
  call (kind, model, outcome, cost) for the health and spend warnings.
- **Never lose notes on a bad mount.** Indexing refuses to run when a notes
  folder is missing rather than marking every note deleted.
- **Commits.** Conventional-style messages (`fix(engine): …`,
  `feat(reader): …`, `docs: …`), each a coherent, testable unit.

---

## 7. Submitting a change

1. Branch off `master` (do not commit directly to `master`).
2. Make the change with tests; keep commits focused.
3. Run the full gate from section 5.
4. Open a PR describing **what** changed and **why**, and how you verified it.
5. Call out any API, schema, or provider-behaviour change explicitly.

---

## 8. Where to look first

- **API surface:** `engine/src/api.rs`
- **What goes into an edition:** `engine/src/selection.rs`
- **Themes:** `engine/src/cluster.rs`
- **Jobs and schedule:** `engine/src/runner.rs`
- **Reader entry:** `reader/src/App.tsx`, `reader/src/pages/Reader.tsx`, `reader/src/api/`
- **Main-device mode:** `desktop/src-tauri/src/engine_host.rs`, `reader/src/platform/device.ts`
- **AI assistants (MCP):** `engine/src/mcp.rs`, `reader/src/components/settings/AiAssistantsPanel.tsx`
- **Phone as main device:** `reader/src/platform/android.ts`, `desktop/src-tauri/gen/android/app/src/main/java/com/agrkushal/againpage/AgainpageBridge.kt`

Questions or unsure where something belongs? Open a draft PR or an issue and
ask — a short conversation up front beats a large redirect later.
