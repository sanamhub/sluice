# 0044. Stay hybrid, make the relay's TLS post-quantum, and keep an inventory

**Status:** Accepted **Date:** 2026-12-04 **Approved by:** @sanamhub

## Context

Three things happened in the first days of December 2026:

1. **New results on structured lattices.** On 2026-12-01 Anthropic published theoretical work, found
   with unreleased models, on the module-lattice problems under ML-KEM and ML-DSA. It does not break
   either standard: an independent review group of 21 cryptographers called the attack's cost
   "galactic" and said it "falls far short" of the NIST parameters. Anthropic said its long-term
   confidence in structured lattices is lower. The UK NCSC reaffirmed ML-KEM and ML-DSA the same day.
2. **The NSA advisory.** On 2026-12-02 the NSA, with CISA and a group of technology companies,
   published "Immediate Actions to Push Toward Post-Quantum": move to TLS 1.3, inventory the
   cryptography in use, run post-quantum key establishment now, and have new libraries support the
   CNSA 2.0 set (ML-KEM-1024, ML-DSA-87, SHA-384 or SHA-512, AES-256) by 2030. New acquisitions for
   national security systems must meet CNSA 2.0 from 2027-01-01.
3. **The deadlines around it.** NIST IR 8547 deprecates RSA and elliptic-curve cryptography after
   2030 and disallows it after 2035.

Sluice is not a national security system and is not bound by CNSA 2.0. It is a tool whose files can
be recorded today and decrypted later, which is the threat the advisory is about, so the advisory is
the right yardstick for what to do now and what to plan.

Where Sluice stands is in `docs/crypto-inventory.md`, written for this record. In short: every
native connection is TLS 1.3 with `X25519MLKEM768` and closes otherwise (ADR 0018), a browser tab
offers that group alone (ADR 0040), endpoint identity is Ed25519, and live streams and receipts sign
with the hybrid of decision 6.

## Decision

1. **The key exchange stays a hybrid, and never becomes ML-KEM alone.** A secret that needs both
   X25519 and ML-KEM-768 to recover is at worst as strong as X25519, so a future weakness in
   structured lattices costs the post-quantum half and not the connection. The December results are
   the case this protects against. A pure `MLKEM768` or `MLKEM1024` group is refused even where a
   library offers it.
2. **The relay image's TLS prefers the hybrid.** On `ring`'s classical groups alone, the TLS that
   carries a client's endpoint id and relay traffic to the relay could be recorded and opened later.
   The relay's HTTPS and QUIC run on `iroh-relay`'s own provider, which its `server` feature builds
   on `ring` with `noq`'s `X25519MLKEM768` first and `ring`'s own groups after, so every client that
   can do the hybrid gets it and one that cannot still connects.
   The content inside is end-to-end post-quantum either way; this covers the metadata around it.
   The relay's TLS is 1.3 only, which the hybrid needs and the advisory asks for.
3. **One implementation holds the hybrid for every `ring` build.** `noq` 1.7 ships `X25519MLKEM768`
   for `ring`, interop-tested upstream against `aws-lc-rs`. The relay takes it through `iroh-relay`,
   and the browser build through `crates/sluice-pq`, which offers it alone and records the group a
   handshake agreed on. A host test runs a tab's handshake against `aws-lc-rs` on every CI run.
4. **The inventory is a file, and it is kept.** `docs/crypto-inventory.md` lists every primitive,
   where it is used, what a quantum adversary does to it, and the plan. A change that adds or
   changes a primitive changes the file in the same pull request.
5. **What is planned, with the reason it is not done now:**
   - **ML-KEM-1024 (CNSA 2.0).** The rule of ADR 0018 names one group, and a peer that offered
     another would be refused by every older release. `SecP384r1MLKEM1024` is added as a second
     accepted group when both native providers and the browser's can offer it, with `X25519MLKEM768`
     kept for compatibility. On 2026-12-12 one of the three can: `rustls` 0.23.49 has
     `SECP384R1MLKEM1024` for `aws-lc-rs`, and the tree is on 0.23.46. `rustls`'s `ring` provider
     has no ML-KEM group, and the `ring` path of `iroh` 1.7.0 and `noq` 1.7.0 (`tls-ring-ml-kem`)
     offers `X25519MLKEM768` alone. The browser and the relay would need a 1024 group of our own in
     `sluice-pq`, on `ring`'s P-384 and `ml-kem`'s ML-KEM-1024, which is more unaudited code for a
     group no other peer needs yet.
   - **Endpoint identity.** It is an `iroh` Ed25519 key. A quantum adversary who can forge Ed25519
     can impersonate a sender in a future handshake; it cannot read a recorded one, because the key
     exchange is post-quantum. The identity follows `iroh`, which offers no ML-DSA identity.
   - **SPAKE2 for short codes (ADR 0041) is classical.** A short code carries a ticket, and the
     ticket expires (24 hours by default), so decrypting a recorded exchange after the ticket has
     expired yields nothing that still opens content. A post-quantum PAKE replaces it when one with
     a reviewed Rust implementation exists. On 2026-12-12 none does: the CFRG draft
     `draft-vos-cfrg-pqpake` is at revision 03 and not adopted, and the one Rust crate near it,
     `pake-kem` 0.1.0-pre.5, is a pre-release, unaudited and not post-quantum.
   - **AES-256.** Both native peers prefer `TLS_AES_256_GCM_SHA384`, and so does `ring`. QUIC needs
     `TLS_AES_128_GCM_SHA256` for its Initial packets, so it stays on the list; the negotiated suite
     between two Sluice peers is AES-256.

6. **Live streams and receipts sign with a hybrid of Ed25519 and ML-DSA-65.** The construction is
   `id-MLDSA65-Ed25519-SHA512` of RFC 10073: both signatures are over one message that hashes the
   signed bytes with SHA-512, and both MUST verify, so a forger needs to break both. A live log of
   version 2 (SPEC.md section 6) and a receipt of version 2 (section 10) carry it.
   - **The ML-DSA-65 key comes from the identity.** Its 32-byte seed is
     `BLAKE3-derive_key("sluice/identity/ml-dsa-65/1", identity seed)`. The home gets no second key
     file to keep, back up or lose, the ML-DSA key rotates when the identity does, and a sender's
     composite key is the same on every stream and receipt. The cost is that ML-DSA is no stronger
     than the secrecy of the Ed25519 seed, which is already the key that matters.
   - **Signing is deterministic** (FIPS 204 allows both), so the test vectors hold exact bytes.
     Those vectors, `tests/vectors/live/hybrid.json`, the version 2 receipts and the kind 3
     tickets, are regression vectors generated by this implementation. The one independent check
     is RFC 10073's own vector, which `sluice-live` verifies and whose Ed25519 half it reproduces
     to the byte.
   - **A kind 3 ticket commits to the composite key.** A live ticket of kind 3 adds `key_hash`, the
     BLAKE3 hash of the ML-DSA-65 key and the Ed25519 key, and a receiver reads only version 2
     from it, so an attacker who forges Ed25519 alone can neither swap the ML-DSA key nor fall back
     to version 1. Every live send writes a kind 3 ticket. A ticket of kind 1 still reads version
     1, and gives Ed25519's strength only. A ticket's text is not signed, so the guarantee is the
     ticket's: whoever can change the ticket a receiver is given can give it kind 1, or another
     sender, whatever this decision says.
   - **Receipts are negotiated.** A sender and a receiver that both set `HYBRID_RECEIPTS` in their
     greetings exchange version 2 and nothing else, and the receiver refuses a version 1 record.
     When either greeting lacks the bit, the sender answers in version 1, signed with Ed25519
     alone, on purpose: a receiver from before the bit still gets a receipt while Sluice is 0.x.
     The hybrid guarantee for a receipt holds only when both peers set the bit. A receipt of
     version 2 names its ML-DSA key, and its key hash is what a reader pins.
   - **The implementation is RustCrypto's `ml-dsa`**, not `aws-lc-rs`, though `aws-lc-rs` has ML-DSA
     in its stable API. `sluice-live` builds for `wasm32-unknown-unknown` (ADR 0014), where
     `aws-lc-rs` has no build, and CI checks that it does. `ml-dsa` has no independent audit;
     RUSTSEC-2025-0144, a timing leak, is fixed in the versions Sluice uses, and the crate is
     checked against RFC 10073's test vector in `sluice-live`. `libcrux-ml-dsa` has verified
     arithmetic but is at 0.0.x and was not chosen; it is the one to move to if `ml-dsa` shows a
     fault.
   - **Sizes.** An ML-DSA-65 key is 1952 bytes and a signature 3309, so a `LogOpen` is 5385 bytes, a
     `Frame` 3449, a `LogClose` 3453, a receipt 5405, and a receipt as text 8662 characters.

## Consequences

- Nothing a user sees changes. A relay that a third-party iroh client reaches still works.
- The relay image carries `ml-kem` and its RustCrypto dependencies, which have no independent audit;
  the threat model says so.
- A record of what to revisit exists, and it names its triggers: `aws-lc-rs` and `ring` both
  offering a 1024 hybrid, `iroh` offering ML-DSA identities, and a reviewed post-quantum PAKE.
- A hybrid live stream and a hybrid receipt are about 40 times the bytes of an Ed25519 one. A live
  stream signs once per 8 MiB segment, so its frames add 0.04% to the bytes sent.
- A live ticket of kind 3 is 32 bytes longer than one of kind 1.
- **Not adopted:** dropping hybrid for pure ML-KEM to save bytes, and treating the December results
  as a break. Both readings were offered in the coverage; neither is what the reviewers concluded.

## Sources

Read on 2026-12-04:
[NSA advisory coverage, CyberScoop](https://cyberscoop.com/nsa-post-quantum-cryptography-advisory/),
[The Hacker News](https://thehackernews.com/2026/12/nsa-urges-immediate-post-quantum.html),
[Quantum Computing Report on CNSA 2.0](https://quantumcomputingreport.com/nsa-advises-immediate-acceleration-of-post-quantum-cryptography-transition-ahead-of-2027-cnsa-2-0-procurement-mandate/),
[Al Jazeera on the lattice results](https://www.aljazeera.com/economy/2026/12/1/anthropic-unveils-algorithm-that-could-theoretically-break-post-quantum-enc),
[Interesting Engineering on the review](https://interestingengineering.com/ai-robotics/anthropic-quantum-encryption-discovery).
The primary NSA document and NIST IR 8547 should be read again before any date above is relied on.

Read on 2026-12-12 for decisions 5 and 6:
[RFC 10073, composite ML-DSA](https://datatracker.ietf.org/doc/rfc10073/),
[its test vectors](https://github.com/lamps-wg/draft-composite-sigs),
[`rustls` 0.23.49 `SECP384R1MLKEM1024`](https://docs.rs/rustls/0.23.49/rustls/crypto/aws_lc_rs/kx_group/constant.SECP384R1MLKEM1024.html),
[`iroh` 1.7.0 features](https://docs.rs/crate/iroh/1.7.0/features),
[`ml-dsa`](https://crates.io/crates/ml-dsa),
[RUSTSEC-2025-0144](https://rustsec.org/advisories/RUSTSEC-2025-0144.html),
[`draft-vos-cfrg-pqpake`](https://datatracker.ietf.org/doc/draft-vos-cfrg-pqpake/),
[ePrint 2025/1343](https://eprint.iacr.org/2025/1343),
[`pake-kem`](https://lib.rs/crates/pake-kem).
