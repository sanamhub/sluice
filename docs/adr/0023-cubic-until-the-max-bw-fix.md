# 0023. Cubic is the default congestion controller until the BBRv3 max_bw fix ships

**Status:** Accepted **Date:** 2026-12-05 **Approved by:** @sanamhub

## Context

`noq` ships Cubic, BBRv3 and NewReno, swappable through
`TransportConfig::congestion_controller_factory`. Cubic is its default and has had more production
use.

Cubic treats loss as congestion. On the 200 ms, 2% loss path in `docs/performance.md` it backs off
on almost every round trip, and the 300 Mbit/s target is out of reach. On iroh#4286, Cubic on a LAN
moved 1.3 to 1.7 MB/s where BBR moved 42.65 MB/s. The cause there is not known, and it was on macOS
with an older `noq`, so it is one result, not a measurement of this stack.

`noq`'s BBRv3 has a max bandwidth bug, tracked as noq#852 and fixed by quinn-rs/quinn#2481, and the
fix is not in the `noq` release Sluice uses. A controller that estimates the bottleneck from a
broken maximum can over-send or under-send for a whole transfer, and the error is not visible in the
API. As the default it would make every transfer an unmeasured experiment.

## Decision

1. Sluice opens every connection with Cubic until a `noq` release contains the max bandwidth fix
   from quinn-rs/quinn#2481.
2. `sluice send` and `sluice recv` accept `--congestion cubic|bbr3`, and so does `bench/probe`.
   Every endpoint, sender and receiver, builds its transport through the same `Congestion` value.
   BBRv3 is marked experimental in the help text: choosing it is a measurement, not a promise of
   better throughput.
3. The `started` event carries `congestion`, and the text progress line names it, so a transcript
   says which controller a transfer used.
4. The default moves to BBRv3 only after the release with the fix is in the tree, a loopback smoke
   run passes, and the lossy S5 path in `docs/performance.md` is measured against Cubic. The
   measurement, not the release note alone, decides.
5. Flow-control windows stay at `noq`'s defaults. The bandwidth-delay product sizing in ADR 0016
   waits for the transport measurement, and so do several connections.

## Consequences

- A transfer uses the controller with the longer production record, at the cost of throughput on
  lossy long-distance paths, where BBRv3 is designed to do better.
- A user on a path where Cubic underperforms can compare the two without rebuilding, and a recorded
  transfer says which controller produced its numbers.
- The BBRv3 code path stays compiled and tested, so switching is a one-line default change once the
  condition is met.
- BBR is known to take more than its share against Cubic flows on shared bottlenecks. A transfer
  tool that starves a household's video calls is a bad neighbour, so with BBRv3 the bandwidth caps
  in the transfer queue (`docs/design.md`) are the user's control for that.
- BBRv3 is an IETF draft (`draft-ietf-ccwg-bbr`), and `noq`'s implementation has had less
  production use than its Cubic.
