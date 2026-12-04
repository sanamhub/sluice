# 0042. Every binding wraps one Rust facade, and values cross as text and JSON

**Status:** Proposed **Date:** 2026-12-04 **Relates to:** ADR 0003, ADR 0017

## Context

ADR 0017 put UniFFI on top of the hand-written C ABI. Building them showed two problems with that
layering:

- UniFFI generates its own C ABI from Rust types. Putting it on top of `sluice-ffi` means calling a
  C ABI from Rust through raw pointers, with `unsafe` in a second crate, to get back to the Rust
  types the C ABI was made from.
- The engine is async on tokio and reports through a channel. Each binding needs the same runtime,
  the same background task per transfer, the same cancel and the same wait. Written three times, the
  three would drift.

## Decision

1. `sdk/sluice-embed` is the one Rust facade. It owns a tokio runtime, and offers a `Client` with
   `send`, `receive`, `inspect` and `open`, and a `Transfer` to poll for events, wait on and cancel.
   It has blocking and async forms of each wait, so a binding with its own event loop (Node) never
   blocks it.
2. `sluice-ffi` (C ABI), `sluice-uniffi` (Python, Kotlin, Swift) and `sluice-node` (napi-rs) each
   wrap `sluice-embed` directly. Only `sluice-ffi` contains `unsafe`.
3. Across the C ABI and to Node, configuration, events, listings, outcomes and errors are JSON.
   Events are the objects `sluice --json` prints, so one schema serves the CLI, the daemon and every
   binding. UniFFI uses typed records for configuration and listings and JSON for events.
4. An error is `{"kind", "message"}`, with the six kinds of the core's `Error`, the same kinds that
   choose the CLI's exit code.
5. Python ships through maturin's UniFFI support as `sluice-transfer`, and Node as
   `@sluice/transfer`. CI generates the Kotlin and Swift sources from the built library on every
   change. They are packaged when the release workflow builds the XCFramework and the AAR.

## Consequences

- One place decides how a transfer runs in the background. A fix there reaches every language.
- ADR 0017's layering of UniFFI over the C ABI no longer applies. Its other decisions stand: one
  repository, `sdk/`, a shared version, and builds only on change.
- JSON costs a parse per event, which is nothing next to a network transfer, and it means a new
  event reaches every language without a binding change.
- Following ADR 0003, a binding passes paths, tickets and events. `Opened::read` returns file bytes
  for in-place reading (ADR 0043); a send still takes paths.
