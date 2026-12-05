# 0025. A receiver says when the transfer is complete

**Status:** Accepted **Date:** 2026-12-05 **Approved by:** @sanamhub

## Context

A one-download sender has to know when to stop. What it can see on its own machine is a weak
signal:

- **A byte count.** A blob split into chunk-group requests counts as delivered when the *sum* of
  the payloads reaches the blob's size, so two requests for the first half count as the whole file.
  Bytes acknowledged by QUIC can also still be in flight to the application. A count cannot tell a
  range request from a whole one, or a client that keeps asking for the same range from one that is
  making progress.
- **The connection that asked for the last root closing.** For a resumed receive this never
  happens. A receive cut off at 300 MB and rerun against a new `send` asks only for the bytes it is
  missing, so the new sender serves 700 MB of a 1 GB blob and no single request covers the whole
  root. The sender would sit until its 24-hour ticket expiry after a receive that arrived, verified
  and installed.

The receiver knows. But a sender's identity key is persistent, so its endpoint id is stable across
sends and is in every ticket it has printed, and it answers mDNS on the local network. Anyone who
can reach the endpoint can open a content connection and close it with any code. A stop signal from
any connection would let a stranger end a send that had served nothing, which the sender would
report as a completed download, and cut off the real receiver mid-transfer.

## Decision

1. **The receiver says so.** Once it has verified and installed every file, a receive closes its
   static content connection with the QUIC application close code `0x534C0001`. The code, the
   moment it is sent, and the rule a sender applies are in SPEC section 3.
2. **The code counts only from a connection that asked for every root.** A sender believes it only
   from a connection that (a) this process allowed at least one request from, and (b) asked for
   every content root the one-download stop is waiting for. The policy records the roots each
   connection asked for and was allowed, and the completion watcher passes the connection it
   observed to the sender, which checks the record. A code from any other connection is ignored.
3. On a code it believes, a one-download sender stops serving through its normal shutdown, without
   waiting for a byte count or a closed connection.
4. A receive that failed, a receive of a byte range, and a receive that writes part of a transfer
   to standard output never send the code.
5. **The fallback counts ranges, not payloads.** A sender that never believes a code stops when the
   union of the ranges served for every root in this process covers it. A request that aborted
   counts by the bytes it did send, and two requests for the same half are one half.
6. The policy remembers a bounded number of connections; past that the oldest record is dropped, so
   a peer that opens many connections can only make a sender serve longer, never shorter.
7. The code is not a credential. Asking for every root and sending the code ends a sender whose
   ticket the sender already gave out, which taking every byte would also do. SPEC section 3 states
   the rule, and `docs/threat-model.md` names the peer it stops.

## Consequences

- A resumed receive ends its sender promptly, however many processes served the file, including a
  ticket with several roots. A receive asks for the first chunk of every content root to prove its
  size, whether or not its store already holds the blob, so the connection that sends the code
  asked for every root even when the bytes came from a process that was killed. This was measured: a
  tree whose store was nearly complete and a broken connection into a fresh sender finished and
  ended that sender.
- A stranger who can reach the endpoint cannot end a send or make it report success. The worst it
  can do is open connections the sender has to answer.
- The rule is about the connection, not the peer. A receiver that reconnects mid-transfer asks for
  the remaining roots on the new connection, so its code names only those, and the sender falls back
  to counting ranges, as it does for a client that is not Sluice. That fallback's only failure is
  serving longer.
- The sender trusts one bit about the receiver's disk. It changes nothing the sender promised: the
  ticket still names the content, and a receiver that lost the file asks for a new ticket.
- The policy's connection records are the only state this adds. They hold hashes the transfer
  already allows and are dropped with the provider.
