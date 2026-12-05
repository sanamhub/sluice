# 0028. One relay image, run either as a meeting point or as a full relay

**Status:** Accepted **Date:** 2026-12-05 **Approved by:** @sanamhub

## Context

Two peers behind NATs need something reachable to learn their mapped addresses (address discovery).
When hole punching fails, they need something to carry the traffic (relay). `iroh-relay`'s
`ServerConfig` has two halves: `quic`, the address discovery server, and `relay`, the WebSocket
service that carries relayed traffic and the coordination side channel. With `relay: None` the
server tells peers their own addresses and moves no transfer bytes.

A server with address discovery alone connects few pairs. An iroh endpoint coordinates a hole punch
through its relay connection: the two peers swap their candidate addresses over it and then send
toward each other at the same time. An iroh maintainer confirmed that iroh has no way to punch a
hole without a relay connection
([n0-computer/iroh#4623](https://github.com/n0-computer/iroh/issues/4623)). Address discovery alone
tells each peer its own public address and nobody else's.

Without a relay connection, the sender puts its discovered address in the ticket and the receiver
dials it. That succeeds only when the sender's router accepts a packet from an address it never sent
to: a port mapping made with PCP, NAT-PMP or UPnP, or a full-cone NAT. Two ordinary home routers
fail. Port mapping already tells a peer its public address, so the only case address discovery adds
is a full-cone NAT with no port mapping, which is rare. The "about 90%" direct-connection rate in
`docs/design.md` is iroh's figure with a relay connection.

`iroh-relay` can limit what each client sends into the relay (`[limits.client.rx]`,
`bytes_per_second` and `max_burst_bytes`). Coordination messages are a few kilobytes per
connection, so a low limit leaves hole punching working and makes the relay too slow to be worth
using as a free file host.

## Decision

1. **One image, `relay`.** No image serves address discovery alone. The guard (ADR 0019) refuses a
   config with `enable_relay = false`, because the image exists to carry traffic.
2. **Two documented recipes for that image:**
   - **Meeting point** (`docker/relay/meeting-point.toml`). Closed, with
     `[limits.client.rx] bytes_per_second = 65536` and `max_burst_bytes = 262144`. Peers coordinate
     through it and the file goes direct. A pair that cannot punch a hole still connects, at
     64 KiB/s. This is the default recommendation, and it fits the smallest VPS.
   - **Full relay** (`docker/relay/relay.toml`, the closed config the image ships). Closed, with a
     per-client limit the operator picks from the host's bandwidth. Every transfer completes, and
     the relayed ones cost the host their size twice, once in and once out.
3. **A relayed transfer says so.** When a transfer has no direct path 10 seconds after it starts,
   `sluice` prints one line naming the relay and its role, and the transfer goes on. `--json`
   carries the same event. Nothing fails because a path is relayed.

The two limits in the meeting-point recipe are chosen, not measured. The transport measurement in
the roadmap checks that hole punching still succeeds through them, and they change here if it does
not.

Rejected:

- **A separate image for address discovery alone.** It costs the same VPS as a meeting point and
  connects far fewer pairs. A second image to build, sign and explain for that case is not worth it.
- **Fail a transfer that has no direct path unless a flag allows the relay.** It makes the cost of
  a relay visible, but it breaks every transfer from behind a hard NAT, and the one-line notice
  makes the path just as visible.

## Consequences

- `README.md`, `docs/design.md`, `docs/threat-model.md` and the site describe one relay with two
  recipes, and the connectivity tables say which setups connect directly.
- A pair behind two hard NATs needs a full relay for a usable speed. With a meeting point it
  connects, prints the notice, and runs at 64 KiB/s.
- One image to build, smoke test, sign, attest, publish and explain. The release workflow has one
  relay build per architecture and one publication matrix.
- `RelayConfig::limits.accept_conn_limit` and `accept_conn_burst` are documented upstream as not
  implemented. Only the per-client byte limit works, so that is the only limit the docs name.
- `sluice doctor` reports whether it reached a relay, because "relay reachable" and "no
  infrastructure" call for different advice.
- The bench harness still measures a server with the relay half off, for research. It runs
  `iroh-relay` with `enable_relay = false` in its own process and builds no image.
