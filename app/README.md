# Sluice desktop app

Send a file or a folder to anyone, and receive what someone sends you, with no terminal. The engine
runs inside the app through `sdk/sluice-embed`, so there is no daemon to start.

- **Send:** drop files or a folder on the window, or choose them. The app shows a link and its QR
  code. Keep the app open until the other person has it.
- **Receive:** open a link, or paste it or a ticket. The app says what it offers before anything is saved, then saves into
  `Downloads/Sluice`, or a folder you choose.
- **Transfers** shows each one filling like a lock, whether it is direct or through a relay, and
  lets you stop it or open the folder it went to.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../docs/screenshots/app-home-busy-wide-dark.png">
    <img src="../docs/screenshots/app-home-busy-wide-light.png" width="720" alt="The Sluice window: a send ready with its link and QR code, the receive panel, and transfers in progress, finished and failed">
  </picture>
  <br>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../docs/screenshots/app-devices-invite-wide-dark.png">
    <img src="../docs/screenshots/app-devices-invite-wide-light.png" width="720" alt="My devices: computers this one sends to, devices that can send here, and a pairing code with its QR code">
  </picture>
</p>

The pictures are rendered from the real build with sample data by `bun run screenshots`, which draws
every screen light and dark at 1180 and 720 pixels into `app/screenshots/` for review.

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

## My devices

Two of your own computers pair once and then send without a link
([ADR 0039](../docs/adr/0039-paired-devices-and-remote-control.md)). A pairing goes one way:

1. On the computer that should receive, My devices, **Let a device send here** shows a code and its
   QR code. It works once, for ten minutes.
2. On the computer that sends, My devices, **Computers I send to**, paste the code and pair.
3. Send now has a **Send to** choice. Pick the computer, drop the files, and they land in its
   received-files folder, in a folder named after the file.

A paired device can deliver into that folder, up to 10 GB at a time, and do nothing else: it cannot
read, list or start anything. Remove it from the list and it is refused from then on. While any
device can send here, the app listens on its identity and stays in the tray when the window is
closed, so a delivery can arrive while nobody is looking. Pairing for a `sluice daemon` works the
same way from the command line, with `sluice pair` on the receiving side and `sluice pair --redeem`
on the sending side, so the app can send to a home server and a laptop's CLI can send to the app.

## The sluice command and AI assistants

The app ships the `sluice` command beside itself, built by `scripts/sidecar.mjs` before each Tauri
build. Settings, AI assistants, adds `sluice mcp --root <received-files folder>` to Claude Desktop's
config with one button, keeping the rest of that file, and copies the `claude mcp add` line for
Claude Code. The assistant can send and receive inside that folder only.

Installers come from `app-release.yml`; [the runbook](../docs/runbooks/releasing-the-app.md) has
the steps.

## Build

Tauri 2 with Svelte 5. It needs Rust, Bun 1.4, and on Linux the WebKitGTK packages Tauri lists.

```sh
cd app
bun install
bun tauri dev      # a window with live reload
bun tauri build    # the installers for this system
```

The daemon's page (`sluice daemon --ui`, ADR 0036) is the same Svelte source with a different
engine behind it: `src/daemon/` talks to the daemon's JSON API instead of the engine in process, and
picks files from the daemon's roots instead of the system's file dialog. The transfer list, the
ticket card, the formatting and the palette are shared. `bun run build:daemon` builds it into
`crates/sluice-cli/ui/`, which the CLI embeds; the built files are committed so the CLI builds
without Bun, and CI fails if they differ from the source. `bun run dev:daemon` serves it with live
reload, though it needs a running daemon's key to do anything.

`src-tauri` is a Cargo workspace of its own, so the webview stack never enters the CLI's build. The
design follows the site: the palette is a canal at night, water is data in motion, and brass is the
one action a screen asks for.
