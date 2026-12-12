# Cryptographic inventory

Every primitive Sluice uses, where, what a quantum adversary does to it, and the plan. ADR 0044 asks
that a change which adds or changes a primitive changes this file in the same pull request.

"Record now, decrypt later" is the threat that matters for a file transfer: traffic captured today
and opened when a large quantum computer exists. A forged signature only matters while the key it
forges is still trusted.

## Key exchange and transport

| Primitive | Where | Quantum status | Plan |
|---|---|---|---|
| TLS 1.3 over QUIC | Every peer connection (`iroh`) | Version is current | Nothing older is offered |
| `X25519MLKEM768` (hybrid) | Every native connection: required, anything else is closed (ADR 0018) | Post-quantum; classical half is the floor if lattices weaken (ADR 0044) | Add `SecP384r1MLKEM1024` as a second accepted group when every provider has it: `rustls` 0.23.49 has it for `aws-lc-rs`; `ring` and the browser do not |
| `X25519MLKEM768` from `noq` (`ring` + RustCrypto `ml-kem`), offered by `sluice-pq` | Browser tab: the only group offered (ADR 0040) | Post-quantum; `ml-kem` has no independent audit | Interop-tested against `aws-lc-rs` in CI, in Chromium and Firefox |
| `X25519MLKEM768` preferred, classical groups after (`iroh-relay`'s provider) | The relay image's HTTPS and QUIC (ADR 0044) | Post-quantum for any client that offers it | Classical kept only for third-party clients |
| `TLS_AES_256_GCM_SHA384` | Negotiated between Sluice peers | AES-256: CNSA 2.0 | `TLS_AES_128_GCM_SHA256` stays listed for QUIC Initial packets |
| SPAKE2 over Ed25519 (`spake2` 0.4.0) | Short codes at the relay (ADR 0041) | Classical; protects a ticket that expires | Replace with a reviewed post-quantum PAKE when one exists; none does on 2026-12-12 |

## Signatures and identity

| Primitive | Where | Quantum status | Plan |
|---|---|---|---|
| Ed25519 | Endpoint identity (`identity.key`, `iroh`) | Forgeable by a quantum adversary; recorded traffic stays sealed | Follows `iroh`'s identity; ML-DSA when it offers one |
| Ed25519 + ML-DSA-65 (RFC 10073 `id-MLDSA65-Ed25519-SHA512`) | Live-stream logs of version 2 (`sluice-live`), named by a ticket of kind 3 | Post-quantum; both halves must verify, so Ed25519 is the floor if lattices weaken | Written by every new live send |
| Ed25519 + ML-DSA-65, as above | Signed receipts of version 2, when both peers set `HYBRID_RECEIPTS` | As above | Written whenever the receiver reads version 2 |
| Ed25519 alone | Live logs and receipts of version 1, still read | Forgeable by a quantum adversary | Read for compatibility; a kind 3 ticket and a version 2 greeting refuse them |
| ML-DSA-65 key derivation: BLAKE3 `derive_key` from the identity seed | The ML-DSA-65 key of an identity (ADR 0044) | As BLAKE3 below | None |
| SHA-512 | The message both halves of the hybrid sign (RFC 10073) | 256-bit preimage security under Grover | None |
| The operator's certificate | The relay's HTTPS (RSA or ECDSA, the operator's choice) | Classical: authenticates the relay, does not seal traffic | Follows the WebPKI; nothing for Sluice to sign |

## Hashing and integrity

| Primitive | Where | Quantum status | Plan |
|---|---|---|---|
| BLAKE3 (256-bit) | Content roots, verified streaming, manifests | 128-bit preimage security under Grover; adequate | None |
| BLAKE3 key derivation | Receipt commitments | As above | None |
| SHA-1 | The WebSocket accept header at the relay's `/meet` | Not used for security (RFC 6455 framing) | None |

## Symmetric encryption at rest

Sluice stores nothing encrypted at rest: a home holds an identity key with owner-only permissions,
and received files are plain files. Nothing here needs a quantum plan.

## Libraries

| Library | Used for | Audit |
|---|---|---|
| `aws-lc-rs` | Native TLS provider, including ML-KEM | AWS-LC has a FIPS 140-3 validated build; Sluice uses the default build |
| `ring` 0.17 | Browser TLS, relay TLS, short-code AEAD | Widely reviewed |
| `ml-kem` 0.3 (RustCrypto) | ML-KEM-768 in `noq`'s group for `ring`: the browser build and the relay | No independent audit; FIPS 203 vectors in the crate |
| `ed25519-dalek` 2 | Receipts, live logs | Widely used; no audit is relied on here |
| `ml-dsa` 0.1 (RustCrypto) | ML-DSA-65 half of the hybrid signature, in `sluice-live` | No independent audit; RUSTSEC-2025-0144 fixed; checked against RFC 10073's test vector |
| `sha2` 0.11 (RustCrypto) | SHA-512 in the hybrid signature | Widely used |
| `blake3` | Content addressing | Reference implementation |
| `spake2` 0.4.0 | Short codes | No independent audit (ADR 0041) |
