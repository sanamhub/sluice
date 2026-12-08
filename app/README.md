# Sluice desktop app

Send a file or a folder to anyone, and receive what someone sends you, with no terminal. The engine
runs inside the app through `sdk/sluice-embed`, so there is no daemon to start. The window is
[Slint](https://slint.dev), drawn by its software renderer: one process, a few megabytes of memory,
no webview ([ADR 0009](../docs/adr/0009-svelte-for-one-ui.md)).

- **Send:** drop files or a folder on the window, or choose them. The app shows a link and its QR
  code. Keep the app open until the other person has it.
- **Receive:** open a link, or paste it or a ticket. The app says what it offers before anything is
  saved, then saves into `Downloads/Sluice`, or a folder you choose.
- **Transfers** shows each one filling like a lock, whether it is direct or through a relay, and
  lets you stop it, try a failed receive again, or open the folder it went to.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../docs/screenshots/app-home-busy-wide-dark.png">
    <img src="../docs/screenshots/app-home-busy-wide-light.png" width="720" alt="The Sluice window: a send ready with its link and QR code, a ticket's offer ready to receive, and transfers waiting, moving, finished and failed">
  </picture>
</p>

A first run reaches the other computer through n0's public relays, which pass along encrypted bytes
they cannot read. Settings switch to direct only, or to your own `sluice-relay`.

## Links and the tray

A send gives a link, `https://sluicedrop.com/r#<ticket>`, and a QR code of it. The ticket rides in
the fragment, which a browser never sends to the server. The page opens `sluice://receive#<ticket>`,
which the installed app registers, so the app comes forward with the ticket filled in; a second
launch hands its link to the running app and exits. Pasting the link or the bare ticket into Receive
works too.

Closing the window while a transfer runs, or while paired devices can deliver here, hides it to the
tray. With nothing running, closing quits. The tray icon opens the window or quits; while something
runs, Quit opens the window and asks first.

## My devices

Two of your own computers pair once and then send without a link
([ADR 0039](../docs/adr/0039-paired-devices-and-remote-control.md)). A pairing goes one way:

1. On the computer that should receive, My devices, **Let a device send here** shows a code and its
   QR code. It works once, for ten minutes.
2. On the computer that sends, My devices, **Computers I send to**, paste the code and pair.
3. Send now has a **Send to** choice. Pick the computer, drop the files, and they land in its
   received-files folder.

## AI assistants

The app ships the `sluice` command beside itself. Settings, **Add to Claude Desktop** writes
`sluice mcp --root <received-files folder>` into Claude Desktop's config, and **Copy the Claude Code
command** copies the `claude mcp add` line.

## Build and run

Only Rust is needed. On Linux, install `libxkbcommon-dev`, `libfontconfig1-dev` and `libdbus-1-dev`
first.

```sh
cargo run --manifest-path app/Cargo.toml
cargo test --manifest-path app/Cargo.toml
# Every screen, light and dark, at two widths, into app/screenshots/ for review at 100 %:
cargo run --manifest-path app/Cargo.toml --features snapshot -- --snapshot app/screenshots
```

The installers come from `.github/workflows/app-release.yml` and
[`docs/runbooks/releasing-the-app.md`](../docs/runbooks/releasing-the-app.md).

## License

The app's code is MIT or Apache-2.0, like the rest of Sluice. Slint is used under its
[Royalty-free Desktop, Mobile, and Web Applications License 2.0](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md).

<a href="https://slint.dev"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" alt="Made with Slint" height="60"></a>
