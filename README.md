<p align="center">
  <img src="reader/public/favicon.svg" width="76" alt="Againpage" />
</p>

<h1 align="center">Againpage</h1>

<p align="center">
  <em>A daily edition composed from your own notes.</em><br />
  Your notes, read back to you — an original morning edition written from everything you've already written.
</p>

<p align="center">
  <img alt="Status: alpha" src="https://img.shields.io/badge/status-alpha-orange" />
  <img alt="License: FSL-1.1-ALv2" src="https://img.shields.io/badge/license-FSL--1.1--ALv2%20%E2%86%92%20Apache--2.0-blue" />
  <img alt="Local-first" src="https://img.shields.io/badge/local--first-yes-brightgreen" />
</p>

---

Againpage reads your personal note vault (an Obsidian folder, or any folder of
Markdown) and periodically **composes an original edition** — a piece of
writing that connects ideas across your notes, resurfaces things you'd
forgotten, and gives you a reason to re-encounter your own thinking. It then
presents it in a quiet, newspaper-like reader.

It is **local-first**: one app on your own computer reads the notes, keeps
everything in a single local file, and — with a local model — never sends a
note over the network.

> **Alpha.** Againpage is early software.


> **Upgrading from 0.2.x?** 0.3.0 is a big change (one app, a new engine, access
> keys) and doesn't work with 0.2.x apps or servers. Update everything together and
> bring your data across as described in [CHANGELOG.md](./CHANGELOG.md#upgrading-from-02x).

## Features

- **Composed, not collected** — each edition is original writing (a lead essay,
  connections between notes, standalone summaries, questions, things to apply),
  not a list of links.
- **Reads across your whole vault** — summarises and embeds every note, groups
  them into themes (about seven notes each in a small vault, broader as the vault
  grows, and never one giant catch-all), and rotates through those themes
  and notes so editions don't keep returning to the same few.
- **"Why these notes?"** — every edition says why each note was picked.
- **Click any note, read it in depth** — a slide-in drawer with a ~500-word
  summary of the note, and a button to open it in Obsidian.
- **Editions in your vault** — optionally save each edition as a markdown note.
- **On your schedule** — a delivery time, an "every N days" cadence, and a live
  countdown to the next edition.
- **Keeps an eye on the AI** — a banner when AI calls keep failing, when the
  month's spend passes your budget, or when an OpenRouter key runs low.
- **Bring your own models** — local via **Ollama**, or hosted via **OpenRouter**,
  configured in the app.
- **One app, every device** — the computer with your notes is the main device
  and does the work; your other computers and phone read from it. An Android
  phone can also run on its own, or a small server can be the main device.
- **Editions that learn** — review an edition and future ones lean on the themes,
  links and sections you liked.

## Setting up

Download the app for your OS from the
[Releases](https://github.com/Kushalrock/Againpage/releases) page (macOS
`.dmg`, Windows `.exe`/`.msi`, Linux `.AppImage`/`.deb`, Android `.apk`). On
first launch it asks one question:

- **This is my main device** — your notes are on this computer. Againpage reads
  them, writes editions here, and can serve your other devices. Editions arrive
  while this computer is on.
- **Read from another device** — your notes live on your main device or on a
  server. Enter its address and access key.

Then pick your notes folder, an AI source — an
**[OpenRouter](https://openrouter.ai/) key** (simplest; covers writing and
embeddings) or **[Ollama](https://ollama.com/download)** (fully local:
`ollama pull nomic-embed-text` plus a chat model) — and when editions should
arrive. That's it.

### Reading on your other devices

On the main device open **Settings → This device** and turn on **Let my other
devices read from this one**. It shows an address (e.g.
`http://192.168.1.20:47800`) and an access key. On the phone or the other
computer choose **Read from another device** and enter both.

That address works on your home network. To read from anywhere, put the devices
on a private network such as [Tailscale](https://tailscale.com/) and use the
main device's Tailscale address with the same port.

### Always-on: a server as the main device

If you'd rather not depend on a laptop being awake, run the same engine
headless on a server, NAS or VPS. It is one small container with one SQLite
file:

```bash
git clone https://github.com/Kushalrock/Againpage.git againpage && cd againpage
AGAINPAGE_TOKEN=$(openssl rand -hex 24) VAULT_PATH=/path/to/notes docker compose up --build -d
```

Your notes appear inside it at `/vault`, so in the app choose **Read from
another device**, enter the server's address and the `AGAINPAGE_TOKEN` as the
access key, and set the notes folder to `/vault`. The API listens on
`127.0.0.1:8000`; reach it from your devices over a private network
(`tailscale serve --bg 8000`) or an HTTPS reverse proxy. Keep the notes on the
server in sync with your devices however you like (Syncthing, git, a network share…).

Coming from the old Python engine (0.2.2 or earlier)? Export its database with
[`engine/scripts/export-postgres.sql`](./engine/scripts/export-postgres.sql) and
import it — see the comment at the top of [`docker-compose.yaml`](./docker-compose.yaml).
Notes, editions, summaries and reviews carry over; themes are rebuilt.

### Android

On first launch choose **Use this phone on its own** if your notes are on the
phone (Againpage asks for access to your notes and to run in the background;
Android may still pause it, and a missed edition is written when you next open
it), or **Read from another device** (recommended) and enter your main device's
or server's address and access key. When reading from another device, use an **`https://`** address (e.g. a
Tailscale `https://your-host.tailXXXX.ts.net` name from `tailscale serve`): the
release build blocks plain `http`.

> **Tailscale + Android gotcha.** If the address loads in the phone's browser
> but the app can't resolve a `…ts.net` name, turn **Settings → Network &
> internet → Private DNS → Off**. Android's Private DNS bypasses Tailscale's
> resolver for the system WebView.

Optionally enable **Settings → Preferences → "Notify me when an edition is
ready"** for a local notification shortly after each edition's delivery time.

> **Security.** Anyone who can reach the engine with its access key can read
> your notes. The main device's key is created for you; a server needs
> `AGAINPAGE_TOKEN`. Keep it to your home network or a private network such as
> Tailscale rather than the open internet.

### AI assistants (MCP)

Againpage can let the AI assistants you already use (Claude Code, Cursor,
Codex, Claude Desktop and others that speak MCP) read your editions and search
your notes by meaning. It's **off by default**: turn it on in
**Settings → AI assistants**, choose what they can see (editions only;
editions and note summaries, the default; or full note text), and copy the
ready-made setup for your assistant. It is read-only, uses its own key
(separate from the access key your devices use), and lists every request.

- Claude Code, Cursor and Codex connect to `<engine address>/mcp` directly.
- Claude Desktop starts the Againpage app as a small bridge
  (`Againpage mcp --url … --key …`); a server's `againpage-server mcp` does the same.
- Whatever an assistant reads goes to the model it uses, usually in the cloud.
- MCP lives on the same address as the engine. If you put the engine on a
  public web address, `/mcp` is public too, protected only by its key. That
  isn't recommended; use a private network such as Tailscale.

## Privacy

- Your notes are read on your main device (or your own server) and stored in a
  local SQLite file there.
- With **Ollama** selected, no note leaves your machines; editions can be
  composed with the network disconnected.
- With **OpenRouter**, note text is sent to the models you chose, only to
  summarise notes and write editions.
- With **AI assistants (MCP)** turned on, what an assistant asks for is sent to
  the model that assistant uses. Off by default.
- No account, no sign-up, no telemetry.

## Documentation & contributing

- **Developers:** setup, repo layout, and conventions live in
  [`CONTRIBUTING.md`](./CONTRIBUTING.md).
- **License:** Againpage is source-available under the Functional Source License
  1.1, converting to **Apache License 2.0 on 1 January 2029** — see
  [`LICENSE`](./LICENSE).

## License

Copyright © 2026 Kushal Agrawal and the Againpage contributors.
Licensed under **FSL-1.1-ALv2** (see [`LICENSE`](./LICENSE)).
