# 0017. Bindings for every language, generated, in this repository

**Status:** Accepted **Date:** 2026-12-05 **Approved by:** @sanamhub

## Context

Sluice should be usable from most languages people write applications in. Hand-writing and
maintaining a binding per language is out of reach for a small team. Separate repositories per
language split the issue tracker, the CI and the release process.

The tools differ in what they cover:

- UniFFI generates Kotlin, Swift, Python and Ruby from one definition, with async and callbacks.
  NordSecurity maintains generators for Go and C#.
- napi-rs is the established path for Node.
- wasm-bindgen is the path for the browser.

Two package managers constrain a single repository:

- Swift Package Manager expects `Package.swift` at the repository root.
- Go module tags must carry the module's directory, and `go get` cannot build Rust, so prebuilt
  libraries have to ship with the module.

## Decision

Two binding surfaces, both under `sdk/` in this repository:

1. **In process.** Each binding wraps the one Rust facade, `sdk/sluice-embed` (ADR 0042).
   - `sluice-ffi`, a hand-written C ABI with a `cbindgen` header, for C and C++, and for Go and C#
     over it.
   - `sluice-uniffi` for Python, Kotlin and Swift.
   - `sluice-node` with napi-rs.
   - `sluice-wasm` with wasm-bindgen, for the browser.
2. **Out of process.** Clients generated from `proto/sluice/v1` for every other language, talking to
   a running daemon.

Following ADR 0003, every binding passes paths, tickets and events, never file content.

The layout:

- `Package.swift` sits in `sdk/swift`, not at the root. A package added by URL needs its binary
  target's checksum in the tagged commit, and the XCFramework is built after the tag, so each
  release carries a Swift package whose manifest names that release's XCFramework by URL and
  checksum. A root manifest would also make SwiftPM clone the whole repository.
- Go tags take the form `sdk/go/vX.Y.Z`, and the Go module ships prebuilt static libraries.
- All bindings share the core's version number.
- Each one builds in CI only when its folder, the facade crate or `proto/` changes.

## Consequences

- Python, Node, C, Go and C# run transfers in process; Kotlin and Swift sources are generated in CI
  and packaged with a release. `sdk/clients/` has generated Python and Node clients.
- `sluice-ffi` stays hand-written and hand-reviewed, and is the only binding with `unsafe`. The
  UniFFI crate lives apart from it, so generated code never mixes with it.
- Third-party UniFFI generators can lag the core UniFFI version. A binding that falls behind is held
  back, not allowed to block a release.
- Revisit separate repositories for Swift or Go if their packaging constraints cost more than one
  repository saves.
