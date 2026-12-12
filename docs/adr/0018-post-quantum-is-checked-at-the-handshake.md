# 0018. Post-quantum key exchange is chosen explicitly and checked at the handshake

**Status:** Accepted **Date:** 2026-12-05 **Approved by:** @sanamhub

## Context

Hybrid post-quantum key exchange, `X25519MLKEM768` (RFC 10024), is a property of the rustls crypto
provider, not of rustls. The `aws-lc-rs` provider offers it; `ring` has no ML-KEM at all.
`aws-lc-rs` contains C and assembly and does not build for WASM.

Three things can remove the hybrid group from a connection with no error and no log line:

- **Feature unification.** `noq` selects `aws-lc-rs` only when `ring` is not also enabled, and
  iroh's presets prefer `ring` when both are. One transitive dependency enabling `ring` would pick
  the classical provider for every connection.
- **The key share rustls sends first.** rustls sends a share for `X25519MLKEM768` first only with
  its `prefer-post-quantum` feature. That feature is on by default, and the workspace turns rustls
  defaults off. Without it, the transport probe's first handshake settled on plain `X25519`, and
  only an assertion on the handshake caught it.
- **A peer that offers only classical groups.** It gets a classical session unless someone checks.

`ring` cannot be kept out of the build. It arrives through `noq-proto`, `rustls-webpki`, and
`rcgen` by way of `irpc` and `iroh-blobs`, so a `cargo tree` check for it would fail on every build.
The provider passed to the endpoint decides the handshake, not which crates are linked.

## Decision

1. The native build passes the `aws-lc-rs` provider explicitly through
   `EndpointBuilder::crypto_provider()`.
2. The workspace `rustls` dependency enables `prefer-post-quantum`, with a comment saying why.
3. Every connection Sluice opens reads `negotiated_key_exchange_group` from the handshake data. If
   it is not `X25519MLKEM768`, the connection is closed with a `Policy` error, close code
   `0x534C0002`.
4. A loopback test on Linux, macOS and Windows asserts the group on every CI run. There is no
   `cargo tree` check for `ring`.
5. The browser build offers `X25519MLKEM768` alone, `noq`'s group through `sluice-pq`, and applies
   the same check (ADR 0040). No peer accepts a classical handshake, from a browser or not.
6. The session panel and `sluice doctor` show the negotiated group.

## Consequences

- A silent downgrade, from any cause, becomes a failed connection instead of a weaker one.
- Sessions are post-quantum for confidentiality. Identity is Ed25519 everywhere, so it is not
  post-quantum; ADR 0044 holds the plan for signatures.
- `ring` is compiled into the native binary although it is never used for the handshake. Its size
  counts against the 12 MB binary budget in `docs/performance.md`, and it is one more crate to
  audit.
- A peer built without `prefer-post-quantum`, or with another provider, cannot connect. That is the
  intended result, and the error says which group was negotiated.
- Revisit decision 4 if iroh, `noq` and `irpc` stop depending on `ring`; a `cargo tree` check would
  then be cheap to add as a second guard.
