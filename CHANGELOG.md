# Changelog

## 0.3.3-alpha — small themes count

- **Two closely related notes now make a theme of their own** (for example
  "Indian Politics" and "US Politics"), when they are more alike than either is
  to any existing theme. Such pairs get editions, a bit less often than bigger
  themes; the edition fills out with connections from across your notes.
  Before, a theme needed as many notes as an edition uses, so these pairs only
  ever appeared as wildcards. Notes on a one-off subject still do.
- For developers: `cargo run --example themes -- againpage.db` shows how a vault
  groups into themes, and `examples/simulate` now reads an engine database
  directly.

## 0.3.2-alpha — notes open again

- **Fixed "This note isn't in the index any more"** for notes an edition named
  differently from their file. Notes are now titled by their **file name** (or a
  frontmatter `title:`), as in Obsidian, instead of their first heading — so a
  note split into "PART A / PART B" sections is no longer named after PART A.
  Existing notes are renamed on the next sync, with no AI calls.
- Opening a note from an edition also finds it by one of its section headings,
  its old heading-based name, or a slightly different spelling, so editions
  written before this release open too. New editions store each note's real title.

## 0.3.1-alpha — AI assistants (MCP)

- **Let your AI assistants read Againpage.** Settings → AI assistants turns on
  an MCP server inside the engine, so Claude Code, Cursor, Codex, Claude Desktop
  and other MCP clients can read today's and past editions, search your notes by
  meaning, open a note's summary and links, find related notes you never linked,
  and list your themes. Off by default, read-only, with its own key.
- **You choose what's shared:** editions only; editions and note summaries
  (default); or full note text. Every request is listed in Settings.
- Setup snippets for each assistant are ready to copy. Claude Desktop uses the
  Againpage app itself as a bridge (`Againpage mcp --url … --key …`).
- Not on phones: a phone running on its own can't answer while Android pauses it.

Also in 0.3.1:

- **Smaller Android app** (25 MB instead of 87 MB): built for 64-bit ARM
  phones only, which is every phone from roughly the last eight years.
- **Old 0.2.x servers** now get an "Upgrade steps" link in the app instead of a
  `git pull` command that doesn't work for them.
- Clearer error messages when saving a review or timeout fails.

## 0.3.0-alpha — one app

**A big change. Read "Upgrading from 0.2.x" before you update.**

- **One app instead of app + Docker server.** The engine is rewritten in Rust and
  built into the desktop and Android apps. On first launch choose
  **This is my main device** (your notes are here; the app does the work) or
  **Read from another device** (a main device or a server). No Docker, Python
  or Postgres needed. A headless server (`docker compose`) is still available,
  now one small container with one SQLite file.
- **Access keys.** Every engine needs a key; devices that read from it enter it once.
- **Better themes.** About seven notes per theme in a small vault, broader as the
  vault grows, and never one catch-all theme. Editions rotate through themes
  instead of returning to the same notes; a missed edition is written on the next start.
- **New in the reader:** "Why these notes?" on every edition, Open in Obsidian,
  editions saved into your vault as markdown, AI health and monthly spend warnings.
- **Android can run on its own** for people who keep their notes on the phone
  (with limits: Android pauses apps in the background; serving other devices
  from a phone isn't recommended).

### Upgrading from 0.2.x

0.3.0 apps and engines don't work with 0.2.x ones: a 0.3.0 app won't connect to
the old Python server, and 0.2.x apps can't send the access key the new engine
asks for. **Update every app and your server together.**

- **You ran the Docker server and want to keep a server:** export the old database
  with [`engine/scripts/export-postgres.sql`](./engine/scripts/export-postgres.sql),
  stop the old containers, start the new one and import (steps at the top of
  [`docker-compose.yaml`](./docker-compose.yaml)). Notes, editions, summaries and
  reviews carry over; themes are rebuilt. Then install 0.3.0 apps and enter the
  server's `AGAINPAGE_TOKEN` as the access key.
- **You'd rather drop the server and make your computer the main device:** install
  0.3.0 and choose **This is my main device**. It starts fresh: notes are read
  and summarised again (a few cents with OpenRouter, free with Ollama), and past
  editions stay on the old server.
- **Keep the old server's containers** until you're happy with the new setup; it's
  your way back.

## 0.2.2-alpha and earlier

See the [GitHub releases](https://github.com/Kushalrock/Againpage/releases).
