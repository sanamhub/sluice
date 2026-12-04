# Sluice desktop app

Send a file or a folder to anyone, and receive what someone sends you, with no terminal. The engine
runs inside the app through `sdk/sluice-embed`, so there is no daemon to start.

- **Send:** drop files or a folder on the window, or choose them. The app shows a ticket and its QR
  code. Keep the app open until the other person has it.
- **Receive:** paste a ticket. The app says what it offers before anything is saved, then saves into
  `Downloads/Sluice`, or a folder you choose.
- **Transfers** shows each one filling like a lock, whether it is direct or through a relay, and
  lets you stop it or open the folder it went to.

A first run reaches the other computer through n0's public relays, which pass along encrypted bytes
they cannot read. Settings switch to direct only, or to your own `sluice-relay`.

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
