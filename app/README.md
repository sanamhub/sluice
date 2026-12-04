# Sluice desktop app

Send a file or a folder to anyone, and receive what someone sends you, with no terminal. The engine
runs inside the app through `sdk/sluice-embed`, so there is no daemon to start.

- **Send:** drop files or a folder on the window, or choose them. The app shows a link and its QR
  code. Keep the app open until the other person has it.
- **Receive:** open a link, or paste it or a ticket. The app says what it offers before anything is saved, then saves into
  `Downloads/Sluice`, or a folder you choose.
- **Transfers** shows each one filling like a lock, whether it is direct or through a relay, and
  lets you stop it or open the folder it went to.

A first run reaches the other computer through n0's public relays, which pass along encrypted bytes
they cannot read. Settings switch to direct only, or to your own `sluice-relay`.

## Links and the tray

A send gives a link, `https://sluicedrop.com/r#<ticket>`, and a QR code of it. The ticket rides in
the fragment, which a browser never sends to the server. The page opens `sluice://receive#<ticket>`,
which the installed app registers, so the app comes forward with the ticket filled in; a second
launch hands its link to the running app and exits. Pasting the link or the bare ticket into
Receive works too.

Closing the window while a transfer runs hides it to the tray, so a send keeps serving. With
nothing running, closing quits. The tray icon opens the window or quits.

## The sluice command and AI assistants

The app ships the `sluice` command beside itself, built by `scripts/sidecar.mjs` before each Tauri
build. Settings, AI assistants, adds `sluice mcp --root <received-files folder>` to Claude Desktop's
config with one button, keeping the rest of that file, and copies the `claude mcp add` line for
Claude Code. The assistant can send and receive inside that folder only.

Installers come from `app-release.yml`; [the runbook](../docs/runbooks/releasing-the-app.md) has
the steps.

## Build

Tauri 2 with Svelte 5. It needs Rust, Node 24, and on Linux the WebKitGTK packages Tauri lists.

```sh
cd app
npm ci
npx tauri dev      # a window with live reload
npx tauri build    # the installers for this system
```

`src-tauri` is a Cargo workspace of its own, so the webview stack never enters the CLI's build. The
design follows the site: the palette is a canal at night, water is data in motion, and brass is the
one action a screen asks for.
