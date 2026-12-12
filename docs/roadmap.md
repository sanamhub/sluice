# Roadmap

What 1.0 includes, what comes after, and what Sluice does not build. A milestone is done when its
exit criteria pass, so there are no dates. Status as of 2026-12-08, after the 0.2.3 release.

| Milestone | Ends with | Status |
|---|---|---|
| [Transport measurement](#transport-measurement) | Published numbers that decide QUIC alone or QUIC plus a TCP bulk path | Open: needs the VPS run |
| [Engine and CLI](#engine-and-cli) | `send` and `recv` that meet the performance targets, with a public benchmark page | Built in 0.1.0; the benchmark page and the exit runs are open |
| [Programmable](#programmable) | An agent or a program drives transfers without a shell | Built in 0.2.3; a real macOS mount run and the exit runs are open |
| [Front door](#front-door) | The README and the website lead with sending a file | Done |
| [For everyone](#for-everyone) | A person who never opened a terminal sends a 5 GB folder | Desktop app shipped; Slint move, stores, browser send and the website relay are open |
| [Reach](#reach) | Go, C#, generated clients and a Helm chart | Done in 0.2.3 |
| [Post-quantum](#post-quantum) | ADR 0044's plan carried out | Hybrid key exchange and hybrid signatures are done; ML-KEM-1024 and a post-quantum PAKE are open |
| [Later](#later-if-measurements-ask-for-it) | Work that waits for a measurement or for demand | Not started |

## Who Sluice is for

| Who | Way in |
|---|---|
| Someone who has never opened a terminal | The website, or the desktop app |
| An engineer | The CLI, the container image, the bindings |
| An AI agent | `sluice mcp` and the control API |

All three reach the same engine. No way in is the main one, and the app and the website need no
command to start.

## Transport measurement

`noq` has no published throughput numbers, and two open iroh issues report it well below link speed
([#4286](https://github.com/n0-computer/iroh/issues/4286),
[#1943](https://github.com/n0-computer/iroh/issues/1943)). ADR 0010.

- [x] The bench harness in `bench/`, with the probe, the scenarios and the connect measurement.
- [x] The negotiated key exchange group asserted to be `X25519MLKEM768` on every CI run (ADR 0018).
- [ ] `iroh` plus `iroh-blobs` with one connection and with N, default and tuned windows, Cubic and
      BBRv3, against `iperf3` and a parallel-TCP tool, on S1, S3 and S6 of
      [`performance.md`](performance.md#scenarios). Linux 10 GbE and macOS, on the VPS hosts.
- [ ] The direct-connection rate through a meeting-point relay, and that its 64 KiB/s limit leaves
      hole punching working (ADR 0028).
- [ ] BLAKE3 WASM throughput in Chrome, Firefox and Safari, desktop and iOS (ADR 0014).

**Exit:** the numbers are published and settle one question: 1.0 ships QUIC only, or also the TCP
bulk path (ADR 0016). If neither reaches the 10 GbE target, the target is revised in
[`performance.md`](performance.md) with the measurement attached.

## Engine and CLI

- [x] `sluice send` and `sluice recv` for files, folders and pipes.
- [x] Resume after any interruption.
- [x] Verified byte ranges (`--range 4G:4.1G`) and `--out -`.
- [x] Live mode for files still being written (ADR 0004).
- [x] Directory manifest and small-file packing.
- [x] The transfer queue with priorities and bandwidth caps.
- [x] Fan-out to several receivers with `send --keep N` (ADR 0031).
- [x] The ticket as a QR code on a terminal, with `send --qr`.
- [x] Direct or relayed shown on every transfer (ADR 0028).
- [x] `sluice doctor` for the home and, with `--network`, the path.
- [x] The CLI meets the clig.dev guidelines: examples in every `--help`, the environment and exit
      codes in `sluice --help`, `--quiet`, and Ctrl+C on an unfinished send exits 130.
- [ ] `sluice doctor` reports the transport check, which waits for the measurement.
- [x] The `relay` image, with the meeting-point and full-relay recipes, behind the guard (ADR 0019).
- [x] The `sluice` container image (ADR 0033).
- [x] Releases for Linux, macOS and Windows through `dist`, with SBOMs and attestations.
- [x] `SPEC.md` with test vectors and `cargo xtask conformance`.
- [ ] The benchmark page with S1 to S9 results.

**Exit:**

- [ ] The [`performance.md`](performance.md) targets for LAN, WAN, small files and resume are met or
      revised in public.
- [ ] A 100 GB transfer completes between two NATs that can hole punch, through a self-hosted
      meeting point that carries none of the file.
- [ ] Every at-rest budget is enforced in CI.

## Programmable

- [x] The daemon and the control API, `proto/sluice/v1` (ADR 0037, ADR 0038).
- [x] `sluice mcp`.
- [x] The daemon's page on loopback, `sluice ui` (ADR 0036).
- [x] In-process bindings over one Rust facade: Python, Node and the C header (ADR 0042).
- [x] Kotlin and Swift sources generated in CI.
- [x] Kotlin and Swift packaged with a release, as an AAR and an XCFramework, in `sdk/kotlin` and
      `sdk/swift`.
- [x] Delta transfers with `recv --delta-from` (ADR 0005, ADR 0035).
- [x] Mirrors with `recv --mirror` (ADR 0043).
- [x] `sluice mount` on Linux (FUSE) and Windows (Cloud Files) (ADR 0043).
- [ ] `sluice mount` on macOS, through macFUSE (ADR 0043): built and unit-tested on macOS CI; a real mount run is pending.
- [x] Short codes (ADR 0041) and signed receipts (`SPEC.md` section 10).
- [x] Paired devices with a `deliver` grant: one computer sends into another's inbox (ADR 0039).
- [x] Remote control: the `control` grant's listener, and `--remote NAME` on `daemon status`,
      `daemon stop`, `pair` and `devices` (ADR 0039).
- [ ] The TCP bulk path, if the transport measurement asks for it (ADR 0016).

**Exit:**

- [ ] An agent moves a 40 GB dataset over MCP with no shell access.
- [ ] A delta resend of 50 GB with 1% changed moves under 3% of the bytes.

## Front door

- [x] The README and the website start with sending a file and show the three ways in side by side,
      with the CLI under "For developers".
- [x] A page for AI agents, [sluicedrop.com/agents](https://sluicedrop.com/agents/), and an
      `llms.txt`.
- [x] A post-quantum handshake in the browser build: 2 to 4 ms more per handshake, the same rate,
      22 KB more module (ADR 0040).

## For everyone

- [x] The desktop app, released as `app-v0.3.0`: send by dropping files, receive by pasting a ticket
      or opening a link, share links with a QR code, the tray, paired devices, the `sluice` command,
      and `sluice mcp` added to Claude Desktop in one click.
- [x] The desktop app on Slint, one process with no webview (ADR 0009).
- [x] Installers with no bought certificate: a `.dmg` signed ad hoc with the "Open Anyway" steps on
      the download page, an AppImage and a `.deb`, and an unsigned Windows installer.
- [ ] Store listings: Flathub, winget and the Microsoft Store, which signs the Windows package.
      The manifests are prepared in `packaging/app/` and filled by each app release; the owner submits
      them (`packaging/README.md`).
- [x] Receiving in a tab: the browser build reads a ticket and receives over a relay, with the same
      post-quantum key exchange as the native build (ADR 0040).
- [x] A share link opens the website with the ticket in its fragment and offers the app.
- [x] Sending from a tab: the browser build sends a file or a folder over a relay, with the native
      manifest and packs, and a native receive takes its ticket (ADR 0040).
- [x] The website's send screens: `/send/` makes a link and a QR code, and `/r` receives into a
      folder, the browser's private storage or memory, with the file list confirmed first.
- [ ] The website's relay: the relay image in `open` mode with a per-visitor rate and size cap, on a
      host the project runs (ADR 0040). The image and its `[visitor]` limits per IP are built, with
      the deploy steps in `docker/relay/README.md`. Needs a host from the owner.
- [x] The PWA, for phones until a mobile app exists: an installable manifest, a service worker that
      keeps the pages and the module offline, and a share target that opens `/send/` with the files.
- [x] The daemon's page meets WCAG 2.2 AA, with a test for what its text can show (ADR 0036).
- [ ] The app and the website checked with a screen reader on each platform.

**Exit:**

- [ ] Three people who have never used a terminal each install the app from its store or download
      page and send a 5 GB folder from Windows to macOS, with no help and no command. Where they get
      stuck is published, and fixed.
- [ ] A 1 GB transfer from Chrome, Firefox and Safari, with nothing installed, to a desktop app,
      through the website's relay, published with each browser's rate.
- [ ] A 20 GB transfer from Chrome, Firefox and Safari to a native peer through a self-hosted
      relay, published with each browser's ceiling and the relay's specification.

## Reach

- [x] Go and C# bindings over the C ABI, in `sdk/go` and `sdk/dotnet`, each running a transfer in
      CI.
- [x] Clients generated from `proto/sluice/v1`: `sdk/clients/` has Python and Node, run against a
      daemon in CI.
- [x] A Helm chart for the relay in `docker/relay/chart`, linted and rendered in CI.

## Post-quantum

ADR 0044 and [`crypto-inventory.md`](crypto-inventory.md).

- [x] The hybrid `X25519MLKEM768` on every connection, native and browser, and never ML-KEM alone.
- [x] The relay's TLS prefers the hybrid and is TLS 1.3 only, through `iroh-relay`'s own provider.
- [x] The cryptographic inventory, changed in the same pull request as any primitive.
- [ ] ML-KEM-1024 (`SecP384r1MLKEM1024`) as a second accepted group, once both native providers and
      the browser's can offer it. On 2026-12-12, `aws-lc-rs` has it through `rustls` 0.23.49
      (`kx_group::SECP384R1MLKEM1024`; the tree is on 0.23.46). Missing: an ML-KEM group in
      `rustls`'s `ring` provider, which has none, and in the `ring` path of `iroh` 1.7.0 and `noq`
      1.7.0 (`tls-ring-ml-kem`), which offers `X25519MLKEM768` alone. Without them the browser and
      the relay need our own group in `sluice-pq` on `ring`'s P-384 and `ml-kem`'s ML-KEM-1024.
- [x] Hybrid Ed25519 + ML-DSA-65 signatures (RFC 10073) for receipts and live streams, in receipt
      and log version 2, with the ML-DSA key derived from the identity seed. Endpoint identity
      follows `iroh`.
- [ ] A post-quantum PAKE for short codes, once one has a reviewed Rust implementation.

## Later, if measurements ask for it

- [ ] io_uring through `compio`, if a profile shows disk in the path (ADR 0007).
- [ ] Forward error correction (RaptorQ), if measured loss justifies it.
- [ ] Mobile apps from the same Slint markup, stating iOS background limits up front.
- [ ] A notarized macOS build, when someone sponsors the Apple developer fee.
- [ ] Parking a transfer for when both sides are offline.
- [ ] A multi-user control service with policy and audit, as its own proposal, once there is demand.

## Not built

Solved elsewhere, or a different product. A pull request adding one needs a discussion first.

- A QUIC stack, NAT traversal, a relay protocol, or a content-addressed store. iroh has them.
- Folder sync. Syncthing does it well.
- A hosted service, accounts, or any telemetry. The one relay the website uses carries encrypted
  bytes it cannot read, stores nothing, and keeps no record of who sent what.
- Any API that carries file bytes (ADR 0003).

## Open questions

1. The `noq` throughput numbers and the direct-connection rate through a meeting point, from the
   transport measurement.
2. Live segment size and pack size. 8 MiB and 64 MiB are unmeasured. Both are multiples of the
   16 KiB block (512 and 4096 blocks), so keeping them until measured costs nothing.
3. The 64 KiB chunk group rule in `SPEC.md` section 5. It would cut outboard overhead from about
   0.4% to 0.1% for blobs over 8 GiB, but `IROH_BLOCK_SIZE` is a constant in `iroh-blobs`. The
   options: make the block size a store parameter upstream, fork `iroh-blobs`, bypass it for large
   blobs, or drop the rule and accept 0.4%, about 800 MB on a 200 GB file. It is settled before the
   spec gets test vectors for it.

## Risks

| Risk | Mitigation |
|---|---|
| `noq` cannot reach the targets | Measure first; then upstream patches (ACK frequency is the likely one); then the TCP bulk path |
| `iroh-blobs` changes its protocol before 1.0 | Pinned versions, our ticket envelope, the interop matrix, spec vectors |
| Six dependencies from one company | Permissive licenses, a stable wire, small crates vendorable in days |
| A dependency changes a default under us | Access modes and the crypto provider are set explicitly and asserted in tests |
| Resume corrupts a file | The barrier model, `turmoil` torn-write tests, fuzzing, and hand review of the resume code |
| Operators expect the internet path to need nothing | The connectivity table is in the README, and `doctor` explains the user's case |
| The website's relay is abused or outgrows its free host | A per-visitor rate and size cap through the guard (ADR 0019), the app named for large files, and the relay replaceable in one setting |
| A beginner meets an operating system warning on install | The Microsoft Store signs the Windows package; the macOS download page shows the "Open Anyway" steps; the website receives with nothing installed |
