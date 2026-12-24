# Changelog

All notable changes to Sluice are in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.4](https://github.com/sanamhub/sluice/compare/v0.2.3...v0.2.4) - 2026-12-13

### Added

- *(daemon)* serve the control service to paired devices over iroh
- *(live)* sign live streams and receipts with ed25519 and ml-dsa-65
- *(mount)* mount a ticket on macOS through macfuse
- *(app)* the desktop app is a Slint window with no webview
- *(cli)* add examples, environment, exit codes and --quiet to help

### Fixed

- *(daemon)* least privilege and limits for remote control
- *(send)* exit 130 when ctrl+c stops a send before its download
- *(live)* address the review of the hybrid signatures
- *(live)* split the records and receiver files and update the lockfiles
- *(send)* a one-time send waits for a receiver with roots left to ask for

### Other

- *(cli)* move the pairing lists to a file of their own
- *(deps)* move to iroh and noq 1.7 and Rust 1.100.1
- *(delta)* hold the two builds past any runner's pace

## [0.2.3](https://github.com/sanamhub/sluice/compare/v0.1.1...v0.2.3) - 2026-12-08

Sluice becomes programmable and gets a desktop app. Upgrade both sides of a transfer. The `v0.2.0`,
`v0.2.1` and `v0.2.2` tags built no release, so 0.2.3 is the first 0.2 release: `v0.2.0` gave the
relay image the wrong build context, `v0.2.1` stopped at three serde_json advisories published that
day (RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659, fixed in serde_json 1.0.157), and
`v0.2.2`'s relay smoke test ran a binary the image no longer ships.

### Added

- **A daemon and a control API.** `sluice daemon` serves `proto/sluice/v1` over a socket or pipe
  only its user can open, sending from and receiving into the `--root` folders it was given and
  nowhere else (ADR 0037, ADR 0038). `sluice daemon status` and `stop` call it, and `sluice ui`
  opens a page on a loopback port that drives it (ADR 0036).
- **`sluice mcp`**, the same operations as tools for an AI assistant over standard input and output.
- **Delta transfers.** `recv --delta-from` rebuilds a file from an older copy and fetches only what
  changed (ADR 0005, ADR 0035).
- **Short codes.** `sluice send --code` and `sluice recv <code>` meet at the relay with SPAKE2, and a
  wrong guess burns the code (ADR 0041).
- **Signed receipts.** A receiver can sign a commitment to what it received, and `sluice receipt
  verify` checks one (`SPEC.md` section 10).
- **Paired devices.** `sluice pair` and `sluice deliver`: a computer paired once delivers into
  another's inbox without a ticket, under a `deliver` or `control` grant (ADR 0039).
- **Mirrors and in-place reads.** `recv --mirror` fetches from several senders of the same content,
  and `sluice mount` shows a ticket as a folder whose files are fetched as they are read, on Linux
  (FUSE) and Windows (Cloud Files) (ADR 0043).
- **`send --qr`** draws the ticket as a QR code on the terminal.
- **Bindings.** Python, Node, C, Go and C# run transfers in process over one Rust facade, and
  Kotlin and Swift sources are generated (ADR 0042). Clients for every other language are generated
  from the control API; `sdk/clients/` has Python and Node.
- **The desktop app** (`app/`, released separately as `app-v0.3.0`): send by dropping files, receive
  by pasting a ticket or opening a link, share links with a QR code, the tray, paired devices, the
  `sluice` command, and `sluice mcp` added to Claude Desktop in one click.
- **The browser build.** A tab reads a ticket and receives over the relay, writing a window at a
  time, with the same post-quantum key exchange as the native build (ADR 0040).
- **A Helm chart** for the relay, in `docker/relay/chart`.

### Changed

- iroh 1.6 and iroh-relay 1.6. The relay offers protocol v3 when it knows its own URL (`relay_urls`).
- The relay serves `/meet` for short codes, and `/ping` and `/generate_204` on plain HTTP, so a
  client's net report can choose it.

### Security

- The key exchange stays the hybrid `X25519MLKEM768` everywhere, after the December 2026 results on
  structured lattices and the NSA's advisory (ADR 0044). A browser tab offers that group alone.
- The relay image's TLS prefers `X25519MLKEM768` and is TLS 1.3 only, so the connection that carries
  a client's endpoint id to the relay is post-quantum whenever the client can be.
- `docs/crypto-inventory.md` lists every primitive, its quantum status and its plan.
- A confined send lists, opens, hashes and copies through the handles it proved, so a path swapped
  for a link during a send cannot lead outside its root.
- `url` 2.5.9 and `curve25519-dalek` 5.1.0, for two advisories.

## [0.1.1](https://github.com/sanamhub/sluice/compare/v0.1.0...v0.1.1) - 2026-11-12

A security release. Upgrade both sides of a transfer.

### Security

- Every connection has to negotiate the post-quantum key exchange `X25519MLKEM768`, as the
  [threat model](https://github.com/sanamhub/sluice/blob/main/docs/threat-model.md) and ADR 0018
  say. 0.1.0 never checked: a peer that offered only classical X25519 got a classical session, and
  nothing said so. Someone on the path could not force this; the peer had to choose it.
- A connection that negotiated another group is closed with the policy code `0x534C0002`. A
  receiver that refuses one exits with code 6 and says which group it got. A sender names the
  first three refused peers, each once, and keeps serving everyone else.
- rustix 1.1.6, for RUSTSEC-2026-0486.

### Compatibility

- 0.1.0 negotiates `X25519MLKEM768` already, so 0.1.0 and 0.1.1 complete every transfer they did
  before. A build of Sluice or of iroh without an ML-KEM provider is refused.

## [0.1.0](https://github.com/sanamhub/sluice/releases/tag/v0.1.0) - 2026-10-29

The first release. Sluice sends files and folders straight from one computer to another over QUIC,
checks every block before it is written, and resumes a transfer that dropped.

### Added

- `sluice send` and `sluice recv` for one file, a folder, or standard input. A folder arrives inside
  a folder of its own name, and small files travel together in packs.
- Every block is checked against its BLAKE3 root before it is written. Nothing unverified reaches
  the output folder.
- A receive that was killed or disconnected resumes from the ranges it already holds, and a sender
  that restarts keeps its ticket.
- `sluice send --live` follows a file that is still being written, and the receiver reads each
  segment as it is sealed.
- `sluice inspect` prints what a ticket offers without fetching any content. `--include` takes part
  of a folder, on `inspect` and `recv`.
- `--range` fetches one byte range of a file, and `--out -` writes to standard output.
- Several tickets can be received through one queue, with `--priority` and a retry rule for dropped
  connections.
- `--limit-rate` caps either side. Size flags read `K`, `M`, `G` in powers of 1024 and `KB`, `MB`,
  `GB` in powers of 1000.
- `sluice send --keep N` serves one ticket to N receivers and names each one as it connects.
- `sluice doctor` checks the home folder, its permissions and, with `--network`, the network path.
- `sluice id` prints and rotates the endpoint id, and `sluice completions` writes shell completions.
- `--json` on every command, with exit codes and output shapes that scripts can rely on.
- Binaries for Linux, macOS and Windows on x86_64 and arm64, shell and PowerShell installers, a
  CycloneDX SBOM, and GitHub artifact attestations for every file.
- Two images on ghcr.io: `sluice`, the command-line tool, and `sluice-relay`, a relay you run
  yourself. The relay ships closed, with an empty allowlist.

### Security

- Paths in a manifest are checked before anything is created: no absolute path, no `..`, and no
  link followed outside the output folder.
- Names a sender chose are escaped on every line a terminal prints.
- The home folder and its key are refused when another user owns them or can read them.
- A sender serves nothing until its mode is set, so a ticket cannot be answered before it is
  printed.
- A ticket is a read capability. The
  [threat model](https://github.com/sanamhub/sluice/blob/main/docs/threat-model.md) says what is
  protected and what is not.
