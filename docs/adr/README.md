# Architecture decision records

One file per decision that is not obvious from the code. Each has a status, a date and an approver.
Until 1.0, Sluice is in beta: an ADR is edited in place when the decision changes, so each file says
what holds now. A new ADR is written only for a new decision. From 1.0, an Accepted ADR is frozen and
a change of mind is a new ADR.

Format: Context, Decision, Consequences. Context gives the forces with numbers. Decision is short
and testable. Consequences include what it costs and what would make us revisit it.

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-reuse-iroh-stack.md) | Reuse iroh, noq and iroh-blobs for transport and storage | Accepted |
| [0002](0002-language-allocation.md) | Rust for the engine and the app, TypeScript for the pages, nothing else in the product | Accepted |
| [0003](0003-one-binary-one-contract.md) | One binary, one control contract, and file bytes stay in Rust | Accepted |
| [0004](0004-live-segmented-log.md) | Live content is a signed log of fixed-size segments | Accepted |
| [0005](0005-delta-is-a-hint.md) | Delta is a hint layer and never decides correctness | Accepted |
| [0006](0006-reference-in-place.md) | Reference files in place; the store holds trees, not data | Accepted |
| [0007](0007-no-io-uring-in-1-0.md) | No io_uring in 1.0 | Accepted |
| [0008](0008-sans-io-and-simulation.md) | Protocol crates do no IO, and concurrency is tested by simulation | Accepted |
| [0009](0009-svelte-for-one-ui.md) | The desktop app is a Slint window; the browser pages are Svelte 5 | Accepted |
| [0010](0010-measure-noq-first.md) | Measure the transport before building on it | Accepted |
| [0011](0011-browser-is-relay-bound.md) | The browser is always relayed, and relay mode is never chosen silently | Accepted |
| [0014](0014-browser-build-is-single-threaded.md) | The browser build hashes on one thread and needs no special headers | Accepted |
| [0016](0016-parallel-connections-and-tcp-bulk-path.md) | Shard large transfers across connections, with a TCP bulk path for direct peers | Accepted |
| [0017](0017-bindings-in-one-repository.md) | Bindings for every language, generated, in this repository | Accepted |
| [0018](0018-post-quantum-is-checked-at-the-handshake.md) | Post-quantum key exchange is chosen explicitly and checked at the handshake | Accepted |
| [0019](0019-relay-starts-through-a-guard.md) | The relay image starts through a guard that refuses an open config | Accepted |
| [0022](0022-landing-page-on-cloudflare.md) | The landing page lives in `site/`, on Cloudflare Workers | Accepted |
| [0023](0023-cubic-until-the-max-bw-fix.md) | Cubic is the default congestion controller until the BBRv3 max_bw fix ships | Accepted |
| [0025](0025-receiver-says-when-complete.md) | A receiver says when the transfer is complete | Accepted |
| [0028](0028-one-relay-image-two-recipes.md) | One relay image, run either as a meeting point or as a full relay | Accepted |
| [0030](0030-sends-keep-their-own-store.md) | Each send keeps its copies in a store of its own, and only the live stores collect | Accepted |
| [0031](0031-a-shared-ticket-counts-its-receivers.md) | A shared ticket counts the receivers it serves, and the sender says who connected | Accepted |
| [0033](0033-the-tool-ships-as-an-image.md) | The tool ships as a container image beside the relay | Accepted |
| [0034](0034-container-codecs-have-no-io.md) | The container codecs move into a crate with no IO, for the browser to share | Accepted |
| [0035](0035-delta-ranges-tell-the-sender-what-you-hold.md) | A delta tells the sender which parts of the candidate you hold | Proposed |
| [0036](0036-a-browser-page-drives-the-local-daemon.md) | A page in the browser drives the local daemon, and never carries a transfer | Proposed |
| [0037](0037-the-control-interface-is-grpc-on-a-local-socket.md) | The control interface is gRPC on a socket or pipe only this user can reach | Proposed |
| [0038](0038-a-daemon-send-copies-into-the-home.md) | A daemon send copies the content into the home | Proposed |
| [0039](0039-paired-devices-and-remote-control.md) | A paired device holds a grant, and remote control serves the same service over iroh | Accepted |
| [0040](0040-a-tab-is-a-post-quantum-peer.md) | A tab is a peer with the same post-quantum handshake, through one relay the website names | Accepted |
| [0041](0041-short-codes-meet-live-at-the-relay.md) | A short code is a live meeting at the relay, and a wrong guess burns it | Accepted |
| [0042](0042-bindings-share-one-rust-facade.md) | Every binding wraps one Rust facade, and values cross as text and JSON | Proposed |
| [0043](0043-mirrors-and-in-place-reads.md) | A receive can fetch from mirrors, and a ticket can be read in place | Proposed |
| [0044](0044-the-december-2026-lattice-results-and-the-nsa-advisory.md) | Stay hybrid, make the relay's TLS post-quantum, and keep an inventory | Accepted |
