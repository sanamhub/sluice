# 0009. The desktop app is a Slint window; the browser pages are Svelte 5

**Status:** Accepted **Date:** 2026-12-05 **Approved by:** @sanamhub

## Context

Sluice has three windows onto the engine: the desktop app, the website's receive page (a tab with the
WASM engine, ADR 0040) and the page the daemon serves on a loopback port (ADR 0036). The two pages run
in a browser that is already open; the desktop app ships its own window.

The first-load budget for a page is 60 KB of JavaScript (`docs/performance.md`). React's runtime is
roughly 45 KB compressed; Svelte 5's is 2 to 3 KB.

A Tauri 2 shell around the pages' Svelte code and a Slint window with the same widgets were
measured on one Windows 11 machine (i5-12500H, 32 GB), idle with the main window open:

| Build | Processes | Private bytes | Working set | Idle CPU |
|---|---|---|---|---|
| Tauri 2 app (debug) | app + 6 WebView2 | 183 MB | 430 MB | WebView2 timers |
| Slint 1.19.1, software renderer, the same widgets (release) | 1 | 4.3 MB | 21 MB | 0 ms over 10 s |

The webview is most of the Tauri figure, and a release build does not shrink it. Its installers are
16 to 28 MB, and the AppImage 100 MB because it carries WebKitGTK.

The desktop toolkits compared, at their latest stable versions on 2026-12-05:

| Toolkit | Rendering | Tray | Accessibility | Platforms | API |
|---|---|---|---|---|---|
| **Slint 1.19** | own, software or GPU | built in | AccessKit | Windows, macOS, Linux, Android, iOS | 1.x promise |
| Tauri 2, Dioxus 0.7 | system webview | built in | the browser's | the same | a webview per window |
| iced 0.14 | wgpu or tiny-skia | `tray-icon` | none upstream | desktop | breaking minors |
| egui 0.3x | GPU immediate mode | `tray-icon` | AccessKit | desktop, web | breaking minors, plain look |
| GPUI, fltk-rs | GPU / FLTK | no | limited | desktop | young / dated look |

The owner's MitiBar tray app already ships on Slint with the software renderer and the Royalty-free
license, so its choices carry over.

## Decision

1. **The browser pages are Svelte 5 in TypeScript.** Vite builds them and Playwright tests them. The
   receive page lives in `site/`, the daemon's page in `web/daemon/`.
2. **The desktop app is one Rust crate on Slint,** at the latest stable release: `.slint` markup in
   `app/ui/`, Rust in `app/src/`. The engine runs in process through `sluice-embed`, and transfers
   report to the window through `slint::invoke_from_event_loop`, with no JSON bridge.
3. **The software renderer on every system, and the system's fonts.** The window is forms, a list
   and a QR code; it needs no GPU, and loading the OpenGL driver costs tens of megabytes of private
   memory. No font file ships. The colours are the site's canal palette, light and dark, following
   the system.
4. **What a webview shell did, done directly:** Slint's `SystemTrayIcon`; files dropped from other
   apps through winit's `DroppedFile` events (Slint 1.19's `DropArea` takes drags from inside the
   window only); one instance through a local socket that a second launch hands its link to;
   `sluice://` registered per user on Windows, in the `.desktop` file on Linux and in the bundle on
   macOS, with an Apple Event handler there; `rfd` for the pickers, on the XDG portal so no GTK is
   linked; `arboard` for the clipboard.
5. **`cargo-packager` builds the installers:** NSIS per user on Windows, `.app` and `.dmg` on macOS,
   `.deb` and `.AppImage` on Linux, each with the `sluice` command beside the app.
6. **Slint's license.** Slint is used under its Royalty-free Desktop, Mobile, and Web Applications
   License 2.0. The attribution it asks for is the "Made with Slint" badge in `app/README.md` and in
   every `app-v*` release's notes, where the binaries are downloaded (option (b) of its section 2).
   The app's own code stays MIT or Apache-2.0, and `cargo deny` allows
   `LicenseRef-Slint-Royalty-free-2.0` for the Slint crates only.

## Consequences

- The desktop app is one process with a few megabytes of private memory, and the `.deb` does not
  depend on WebKitGTK.
- The site and the app share a palette, not code: a change to the transfer list's look is made in
  Svelte for the pages and in Slint for the app.
- A screen reader reads the app through AccessKit. Slint has no live region, so a row's accessible
  description carries its state and a status line under the list repeats the last start or end.
- Files dropped from another app work on Windows, macOS and X11. winit 0.30 has no file drops on
  Wayland, so there the buttons open the picker.
- The macOS link handler is the app's only `unsafe` code, in one module.
- Slint builds the same markup for Android and iOS, which keeps a mobile app open.
- Revisit if Slint's `DropArea` gains drops from other apps (the winit hook then goes), or if the
  software renderer looks wrong on a high-density screen.
