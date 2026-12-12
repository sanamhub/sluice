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
offers that group alone (ADR 0040), and every signature is Ed25519.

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
   - **ML-KEM-1024 (CNSA 2.0).** `SecP384r1MLKEM1024` is in `aws-lc-rs`, but the rule of ADR 0018
     names one group and a peer that offered another would be refused by every older release. It is
     added as a second accepted group when both native providers and the browser's can offer it, with
     `X25519MLKEM768` kept for compatibility.
   - **Post-quantum signatures (ML-DSA).** Endpoint identity is an `iroh` Ed25519 key, and so are
     live-stream and receipt signatures. A quantum adversary who can forge Ed25519 can impersonate a
     sender in a future handshake; it cannot read a recorded one, because the key exchange is
     post-quantum. The identity follows `iroh`; receipts and live streams move to a hybrid
     Ed25519 + ML-DSA-65 signature before 2030, in a new receipt and log version.
   - **SPAKE2 for short codes (ADR 0041) is classical.** A short code carries a ticket, and the
     ticket expires (24 hours by default), so decrypting a recorded exchange after the ticket has
     expired yields nothing that still opens content. A post-quantum PAKE replaces it when one with a
     reviewed Rust implementation exists.
   - **AES-256.** Both native peers prefer `TLS_AES_256_GCM_SHA384`, and so does `ring`. QUIC needs
     `TLS_AES_128_GCM_SHA256` for its Initial packets, so it stays on the list; the negotiated suite
     between two Sluice peers is AES-256.

## Consequences

- Nothing a user sees changes. A relay that a third-party iroh client reaches still works.
- The relay image carries `ml-kem` and its RustCrypto dependencies, which have no independent audit;
  the threat model says so.
- A record of what to revisit exists, and it names its triggers: `aws-lc-rs` and `ring` both offering
  a 1024 hybrid, `iroh` offering ML-DSA identities, and a reviewed post-quantum PAKE.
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
