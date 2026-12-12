# The browser build

What a browser build of Sluice needs, what its first step established, and what it has not done yet.
The design is ADR 0009 (the browser pages are Svelte 5), ADR 0011 (a browser endpoint is always
relayed) and ADR 0014 (one hashing thread and no special response headers).

## What is settled

- A tab reaches peers through a relay and never directly. A relay URL is part of every ticket the
  browser build serves or fetches.
- The wasm build hashes with `blake3` through the module in `bench/wasm-hash`, the same code the
  native build uses for the same roots.
- The page needs no special response headers, so it works from any static host.

## The crypto provider is the blocker, and it needs a C compiler

The native binary asks `iroh` for `tls-aws-lc-rs`, and that provider has no build for
`wasm32-unknown-unknown`. `iroh` names exactly two providers, `ring` (its `tls-ring` feature) and
`aws-lc-rs`, and on this target only `ring` can be the one.

Two measurements, in the order they were made:

1. With `tls-ring`, the build stops inside `ring` 0.17.14, which compiles C for the target. A
   toolchain without `clang` fails with `ToolNotFound: failed to find tool "clang"`.
2. Without any TLS feature, `iroh` 1.4 and `iroh-blobs` build for the target, and the module
   loads and runs in Node. Binding an endpoint then fails at run time, and the message names why:

```
cannot open an endpoint: Missing or incompatible rustls crypto provider configured
```

The provider is not optional: `iroh`'s own documentation says the crypto provider is the only
mandatory option on the endpoint builder, and its `Minimal` and `N0` presets set it from whichever
TLS feature is enabled (`iroh-1.7.0/src/endpoint/presets.rs`). So the count that builds and the count
that runs are different counts, and a browser endpoint needs `ring` after all.

**The key exchange is post-quantum.** `ring` has no ML-KEM group, and `noq` 1.7 ships one for it:
`noq_proto::crypto::rustls::X25519MLKEM768`, with RustCrypto's `ml-kem` for ML-KEM-768 and `ring`
for X25519, in the layout rustls uses for the same group. `crates/sluice-pq` builds the tab's
provider from it. Every endpoint the module opens offers that group and nothing else (ADR 0040), so
a tab passes the rule of `SPEC.md` section 3 that a native peer applies, and a peer that only knows
`X25519` gets no handshake. `key_exchange()` reports the group a tab's last handshake agreed on, and
`fetch_blob` refuses content from a connection that was not the hybrid.

The proof is `crates/sluice-wasm/tests/interop.rs`: the tab's provider against `aws-lc-rs`, the
native build's, on loopback. Both ends record the group that completed, and both say
`X25519MLKEM768`; the handshake would fail on any difference in the combiner. The spike that measured
it in Chrome 157, Firefox 159 and Node 26 (draft PR #25) found the handshake 2 to 4 ms slower than
`X25519`, the same transfer rate, and a module 22 KB larger with brotli.

`zig cc` is the stand-in for `clang` on a toolchain without LLVM, with the freestanding wasm target,
and it first stops at the same place:

```
ring-core/check.h:27:11: fatal error: 'assert.h' file not found
```

That one is answerable. `ring`'s build script passes `-nostdlibinc` and defines
`RING_CORE_NOSTDLIBINC` when the compiler is clang-like, and its own headers then skip the C library.
`cc` could not tell that `zig cc` is clang, so those flags never arrived; giving them by hand, and
turning off the checks whose runtime the wasm link does not carry, builds `ring` for the target:

```
CC_wasm32_unknown_unknown="zig cc -target wasm32-freestanding -nostdlibinc -O2"
AR_wasm32_unknown_unknown="zig ar"
CFLAGS_wasm32_unknown_unknown="-DRING_CORE_NOSTDLIBINC=1"
```

`-O2` has to come last, or the debug profile's `-O0` re-enables the checks and the link fails on
`__ubsan_handle_type_mismatch_v1`. With that, `sluice-wasm` builds for `wasm32-unknown-unknown` on a
machine with no LLVM, and the endpoint is real:

```sh
wasm-bindgen --target nodejs --out-dir out \
  target/wasm32-unknown-unknown/debug/sluice_wasm.wasm
node -e 'require("./out/sluice_wasm.js").endpoint_id("http://127.0.0.1:3340/")'
# an endpoint id, 64 hex characters
```

That is the first half of the first proof: an endpoint that reaches the network through a relay,
opened from the wasm module in Node. What it has not done is fetch anything.

## What the crate establishes

`crates/sluice-wasm` has its own `iroh` and `iroh-blobs` dependency specs, and it builds for the
target and for the host. It is not a default member of the workspace, because its `tls-ring` feature
would join the native build and take the post-quantum group out of every native test peer; its tests
run with `cargo nextest run -p sluice-wasm`, and the `wasm` workflow runs them beside the target
build:

```sh
cargo nextest run -p sluice-wasm                               # the crate's tests, on the host
cargo build -p sluice-wasm --target wasm32-unknown-unknown     # a tab
wasm-bindgen --target nodejs --out-dir out \
  target/wasm32-unknown-unknown/debug/sluice_wasm.wasm          # the JS side
```

That pipeline works end to end: the generated module loads in Node, `relay_reads` answers for a good
URL and a bad one, and `endpoint_id` returns 64 hex characters. Without a provider it failed with the
message above; with `ring` and the flags the next section gives, it binds a real endpoint. The parts
that need no endpoint are sound and tested: the relay URL in the form `iroh` dials with, the
relay-only mode, the memory store, and the root parser.

Building the whole workspace for the target does not work and is not meant to: the native crates ask
for `aws-lc-rs`, which has no wasm build, and cargo unifies a package's features across one build.

## One thing the first step found

`iroh_blobs::Hash`'s parser asserts on a string whose length is not 64 rather than answering with an
error. A page that hands a tab a pasted root must not be able to stop it with a short string, so
`sluice_wasm::hash` checks the length and the characters before the parser sees them, and a test
holds that.

## The first proof, made

The first step is done, and it ran in a browser: a headless Chromium loaded a page from a local
static server, the page opened an endpoint that reaches the network only through a relay, and it
fetched content from a native `sluice send` through that relay.

What ran: `iroh-relay --dev` with `http_bind_addr = "0.0.0.0:3340"` and metrics off; a native
`sluice send payload.bin --relay http://127.0.0.1:3340/` serving a 2 MiB file of fixed bytes; and a
page that calls `fetch_blob` twice. The first call fetches the ticket's root, which is the 64-byte
hash sequence of the manifest: the manifest root and the file's root. The page takes the file root
out of those bytes and fetches it too.

```
sequence 64 bytes
file root e325b507062d2c94ca342bdb8bba07506e28cf478d99f8a81210393ea0dc7a78
file 2097152 bytes, sha256 dac7494485cf5bce3989b90f0135d5cc2f68ae532a3e9b7fad4b9ce2f4dba88c, 1654 ms
```

The SHA-256 of the file the sender served is `dac7494485cf5bce3989b90f0135d5cc2f68ae532a3e9b7fad4b9ce2f4dba88c`,
so the bytes in the tab are the bytes on the sender's disk. Every block was verified against the
file's BLAKE3 root by `iroh-blobs` on the way in, and the bytes only reach the page after that. The
sender's own log says what happened: `receiver … connected through a relay`.

## What made it work

The first attempt failed with `Unable to download <root>`, in a browser as well as in Node, and the
cause was the peer's address. A tab can reach nothing directly, and `presets::Minimal` configures no
address lookup, so the endpoint had an id and no way to dial it. The ticket already says which relay
the sender is on, so `fetch_blob` now hands that address to the endpoint:

```rust
let lookup = MemoryLookup::new();
lookup.add_endpoint_info(EndpointAddr::new(sender).with_relay_url(url.clone()));
```

That is the whole fix, and it is the difference between a browser that can fetch and one that cannot.

## Sending and receiving files and folders

Two exports carry whole transfers, with the manifest of `SPEC.md` section 8 and the packs of
section 9. Both build and read manifests with `crates/sluice-manifest`, the crate `sluice_core`
re-exports as `sluice_core::manifest`, so a tab and a native peer apply one implementation to the
same bytes. A host test builds a tree with every kind of place both ways and compares the manifest,
the packs and the hash sequence byte for byte.

```ts
send(
  relayUrl: string,
  entries: Array<{ path: string, file: File }>,
  onProgress: (event: { phase: "hashing" | "waiting" | "sending" | "done",
                        bytesDone: number, bytesTotal: number, receivers: number }) => void,
): Promise<SendSession>

class SendSession {
  readonly ticket: string
  readonly keyExchange: string | undefined
  done(): Promise<void>
  close(): Promise<void>
}

receive(
  ticketText: string,
  relayUrl: string | null,
  onStart: (summary: { files: number, bytesTotal: number,
                       entries: Array<{ path: string, size: number }> }) => Promise<boolean> | boolean,
  openFile: (entry: { path: string, size: number }) => Promise<{
    write(bytes: Uint8Array, offset: number): Promise<void> | void,
    close(): Promise<void> | void }>,
  onProgress: (event: { bytesDone: number, bytesTotal: number, file: string }) => void,
  signal?: AbortSignal,
): Promise<{ files: number, bytes: number, keyExchange: string }>
```

**Send.** One entry is a one-file transfer; several, or a `path` with a `/`, is a folder, with a
`Dir` entry for every parent. A path is written in NFC and checked by the path rules a receiver
applies, and a refusal quotes at most 32 characters of it. Files are mode `0o644` and folders
`0o755`, a file's time is its `lastModified`, and a folder's is the newest file below it. The tab
hashes every file with BLAKE3, in 8 MiB reads, and holds the bytes in memory to serve them, so a
send is capped at **1 GiB**: `iroh-blobs` reads a blob synchronously, and a `File` can only be read
through a promise. The endpoint reaches the network through `relayUrl` alone, serves the static
content ALPN with push refused and every request checked against the send's blobs (`SPEC.md`
section 5), and closes a connection whose handshake did not agree on `X25519MLKEM768` with the
policy close code. The ticket names the relay and has no expiry. `done()` resolves once one receiver
has been served every byte of every blob and its connections have closed, or 30 s after the last
byte when they stay open, as a native one-time send does; the send then refuses every request, so a
ticket is good for one transfer. `close()` stops serving at once, and `done()` then rejects. `keyExchange` is `X25519MLKEM768`
once a receiver has connected.

**Receive.** `relayUrl` is `null` for the ticket's own relay. The tab fetches the hash sequence and
the manifest, checks every rule of `SPEC.md` section 8 and that the sequence is the one the manifest
yields, and calls `onStart` before any file's bytes are fetched; anything but `true` ends the
receive. Each file is fetched in 8 MiB windows, every window verified against its root before
`write` sees it, and a pack is split back into its files as it arrives, each into its own writer.
Every `path` has passed the path rules, so a page can write it under a folder of its own. `signal`
stops the receive before its next window. A receive that `onStart` declined or `signal` stopped
rejects with an `Error` named `AbortError`; every other failure is an `Error` whose message a page
can show, and none quotes the ticket.

The site builds the module from this crate (see below) and imports
`sluice_wasm.js`, calling its default export once before anything else. The `browsers` workflow
builds the same module into `web/` and runs `web/proof/tab.html` in Chromium and Firefox: a tab
sends a folder that a native `sluice recv` writes byte for byte, and receives a folder a native
`sluice send` offers.

## The website's pages

The website carries the screens; `web/proof` stays the CI's test page.

- `/send/` (`site/src/components/send/SendApp.svelte`) takes files or a folder, hashes them in the
  module, and shows a link to `/r#<ticket>` with a QR code. The tab serves the files through the
  website's relay until the receiver has them, and asks before the page closes while it does.
  Without a configured relay (`PUBLIC_SLUICE_RELAY` at build time) the page offers the app instead.
  A `?relay=` override is honoured on a loopback host only, for local runs.
- `/r` keeps the app, the command and its copy button first, and adds a receive in the tab
  (`ReceiveApp.svelte`). It reads the summary before it asks, then writes into a folder the person
  picks (`showDirectoryPicker`), the browser's private storage, or memory up to 512 MB, in that
  order of what the browser offers, and lists the files to save from the last two.
- The module is built by `cargo xtask site-wasm` into `site/public/wasm/` and committed, because
  Cloudflare builds the site without Rust. `source.json` beside it holds a BLAKE3 hash of every
  input the build reads; the `site` workflow runs `cargo xtask site-wasm --check` and fails when the
  tree's sources no longer match it.
- The PWA: `manifest.webmanifest` with a share target, and `sw.js`, which keeps the pages and the
  module for offline starts (network first for pages and `/wasm/`, cache first for the hashed
  `/_astro/` files). A file shared to the installed app lands in a cache and opens `/send/?shared`.
- The content security policy allows `wasm-unsafe-eval` for the module, and `connect-src` allows
  `https:` and `wss:` because a ticket names its relay.

## What is not done

- The tab reads tickets itself: `read_ticket(text)` returns `{ sender, relay, root, size, layout,
  expires_ms }` through `sluice-ticket`, the crate the native build's `sluice_core::ticket` now
  re-exports, so a tab applies the same rules of `SPEC.md` section 4 to the same bytes. It accepts a
  bare ticket or a link with the ticket after `#`, and refuses an expired one, a live stream and a
  pairing ticket.
- The module writes as it goes: `fetch_blob_to(relay, sender, root, size, write)` fetches 8 MiB
  windows, verifies each against the root, and calls `write(bytes, offset)` in order, awaiting the
  promise it returns before the next window, so a tab holds one window of a file of any size
  (ADR 0040 point 4). The CI proof receives 20 MiB in three windows in Chromium and Firefox. What
  the page's `write` does with them, a `FileSystemWritableFileStream` in Chromium or a service
  worker's stream elsewhere, is the website's part, with resume and the manifest limits.
- A tab sends and receives files and folders; the next section gives the two exports.
- The run above is now a CI check: the `browsers` workflow runs `web/proof/ci.mjs` in Chromium and
  Firefox against a native send and fails unless the bytes match and the key exchange is
  `X25519MLKEM768`.

## Two harness notes

A `sluice send -` read from a pipe needs the writer to close it. A shell that keeps the pipe open
until the child exits never does, and the send waits for ever; on Windows PowerShell that is the
default. Redirect a file instead, with `cmd /c "sluice send - < payload.bin"`, or run the same
redirect from a shell that closes the pipe when the file ends.

`--dump-dom` prints the page while a fetch is still in flight, so read the result from the live page
instead: start the browser with `--remote-debugging-port=9222`, and evaluate
`document.body.innerText` over the DevTools protocol once the page has reported its digest.