# Sluice Protocol Specification

**Version:** 0.1 draft. Nothing here is stable until 1.0.
**Status:** written before the implementation. Code follows this file, not the reverse.

This document is written so a third party can build a compatible implementation without reading our
source. If something here is ambiguous, that is a bug in this file.

---

## 1. Scope

Sluice moves content between two endpoints over QUIC. It defines four things:

1. **Static content transfer.** Delegated to the `iroh-blobs` protocol. Not redefined here.
2. **Live content transfer.** A signed segmented append-only log, for content still being written.
3. **Delta hints.** An optional negotiation that lets a receiver reconstruct ranges locally.
4. **Container formats.** Tickets, directory manifests, small-file packs, receipts.

The transport, NAT traversal, and relay behaviour come from `iroh` and are out of scope here.

---

## 2. Conventions

- All integers are little-endian unless stated.
- All hashes are BLAKE3-256, 32 bytes.
- All signatures are Ed25519, 64 bytes, over the byte sequence stated at each use.
- All variable-length fields are length-prefixed with a `varint` (LEB128, unsigned, max 10 bytes).
- Paths in manifests are UTF-8, NFC-normalized, forward-slash separated, relative, and never begin
  with `/` or contain a `..` component, and pass the receiver rules in section 8.
- Timestamps are UTC milliseconds since the Unix epoch, as `u64`.
- Sizes and rates written on a command line are bytes unless a unit follows: `K`, `M`, `G` and `T`
  alone or with `iB` are powers of 1024, the same letters with `B` are powers of 1000, and a bare
  number is bytes. Surrounding whitespace is not accepted: a size is read exactly as written, so a
  count cannot quietly mean something other than what it looks like. `--limit-rate`, `--max-size`
  and `--range` read sizes with the same parser.
- "MUST", "SHOULD", "MAY" carry their RFC 2119 meaning.

---

## 3. ALPN and negotiation

| ALPN | Purpose |
|---|---|
| `iroh-bytes/...` | Static content. Owned by `iroh-blobs`, version pinned by the release |
| `sluice/1` | Everything else in this document |
| `/sluice/pair/1` | Pairing a device with a daemon, section 11.2 |
| `/sluice/deliver/1` | A paired device hands content to a daemon's inbox, section 11.3 |
| `/sluice/control/1` | The control interface of a daemon, to a paired device, section 11.4 |

On a `sluice/1` connection the dialer opens a control stream and sends `Hello`, and the listener
replies with `Hello`.

```
Hello = {
  proto_version: u16,          // 1
  capabilities: u64,           // bitset, see below
  max_frame_bytes: u32,        // receiver's limit, sender MUST respect
}
```

| Bit | Capability |
|---|---|
| 0 | `LIVE` |
| 1 | `DELTA` |
| 2 | `PACKS` |
| 3 | `MANIFEST_V1` |
| 4 | `RECEIPTS` |
| 5 | `ZSTD` |
| 6 | `HYBRID_RECEIPTS` |

Unknown bits MUST be ignored, never treated as an error. A capability is usable only when both sides
set it. A sender of fixed content sets `DELTA`, because it serves signatures, and sets `RECEIPTS`
for as long as it offers a receipt; a live send sets neither of the two. A `proto_version` mismatch
MUST close the connection with a clear reason string.

A dialer MUST offer exactly one ALPN from this table per connection, so the order in which a
listener registers or prefers them never decides which protocol runs. Static content and `sluice/1`
use separate connections, and so does each of the three ALPNs a daemon serves. A listener MAY close
a connection that offers more than one.

**Registration order.** A listener registers the names of the table in the order the table gives
them, skipping any it does not serve: static content, `sluice/1`, `/sluice/pair/1`,
`/sluice/deliver/1`, `/sluice/control/1`. iroh passes the registered names to the endpoint in the
order of registration, and a connection that offers more than one takes the first name in that order
that the listener serves. A dialer that obeys the rule above offers one, and reaches only that
protocol, so this order decides only a peer that offers several, which a listener MAY instead close.
The three names ADR 0039 adds are in the order above from this release, and a build that does not
serve one does not register it, so a connection that offers only that name is closed at the
handshake. A daemon offers `/sluice/deliver/1` only when it has an inbox and `/sluice/control/1`
only while a device holds a `control` grant, by the same rule.

Wire-breaking changes bump the ALPN to `sluice/2`. Additive changes take a new capability bit. The
three ALPNs whose names end in a version carry their own: a wire-breaking change to one of them
bumps that one and no other.

**Completion close.** The application close code `0x534C0001` on a static content connection means
"the whole transfer is here". A receiver MUST close its content connection with that code, and a
reason it may choose, exactly when it has verified and installed every file of the transfer, and it
MUST NOT send that code on a receive that failed, on a receive of a byte range, or on a receive that
writes only part of a transfer to standard output. A sender MAY stop serving a one-download ticket
when it sees the code, and it MUST NOT treat it as anything other than a finished download. It MUST
accept the code only from a connection that this process allowed a request from and that asked for
every content root the ticket names; a code from any other connection leaves the sender serving. The
code is not authenticated by the transfer, and the identity a sender's ticket names is persistent, so
without that rule a past holder of any of its tickets, or a host that learned its endpoint id from
mDNS, could end a send and have it report success. For a connection that asked for every root, the
code grants only what taking every byte already granted, because delivery is counted by the bytes
served and taking them ends the same sender. A sender that stops on the code has the receiver's word
for the receiver's disk and nothing else, so it stops without changing what it promised; a transfer
that ended early is finished by asking the sender for a new ticket. A sender that never sees the code
stops by counting bytes, as **Static content** and the provider implementation describe.

**Post-quantum key exchange.** Every connection MUST negotiate the hybrid group `X25519MLKEM768`
(RFC 10024). A side whose handshake completes on another group, or on a handshake that records no
group, MUST close the connection with the application close code `0x534C0002` before it serves or
sends anything, MUST put the group it got and the group it requires in the close reason, and MUST
print one line saying the same. A listener that refuses a connection MUST keep serving its other
peers. Any peer can open a connection without a ticket, so a listener MAY stop printing these lines
once it has named a few peers, each once; it still closes every such connection. Sluice names
three. A dialer that refuses one MUST fail the command with the `Policy` error. A build whose TLS
provider offers no ML-KEM group cannot talk to a peer that applies this rule, which is the intended
result.

---

## 4. Ticket

A ticket is the complete address of transferable content, or an invitation to pair a device with a
daemon. **A ticket is secret material.** Anyone holding one can read the content it names, or pair a
device with the daemon that made it.

```
Ticket = {
  version: u8,                 // 1
  kind: u8,                    // 0 = Static, 1 = Live, 2 = Pairing, 3 = Live with a hybrid key
  endpoint_id: [u8; 32],       // Ed25519 public key of the provider, or of the daemon
  addrs: [SocketAddr],         // 0..n direct addresses, may be empty
  relay_url: Option<String>,   // relay to reach the provider, may be absent
  expiry: Option<u64>,         // UTC ms, absent means no expiry
  body: StaticBody | LiveBody | HybridLiveBody | PairingBody,
}

StaticBody  = { root: [u8; 32], size: u64, format: u8 } // format: 0 = raw, 1 = hash sequence
LiveBody    = { stream_id: [u8; 16], sender_key: [u8; 32] }
HybridLiveBody = { stream_id: [u8; 16], sender_key: [u8; 32], key_hash: [u8; 32] }
PairingBody = { secret: [u8; 32], grant: u8 }           // grant: 0 = deliver, 1 = control
```

**Bytes.** The ticket is written as bytes, then as text. The little-endian rule of section 2 does
not apply inside a ticket: its bytes follow the `postcard` 1.x encoding as stated here, so a third
party needs no copy of postcard. The fields come in this order, with no padding and no tag except
where the table says so:

| Field | Bytes |
|---|---|
| `version` | 1 byte, `0x01` |
| `kind` | 1 byte, `0x00` for Static, `0x01` for Live, `0x02` for Pairing or `0x03` for Live with a hybrid key |
| `endpoint_id` | 32 bytes, no length prefix |
| `addrs` | the count as a varint, then that many addresses |
| one address | a tag byte, `0x00` for IPv4 or `0x01` for IPv6, then the 4 or 16 address bytes in network order, then the port as a varint. No flow label and no scope id |
| `relay_url` | `0x00` if absent. Otherwise `0x01`, the length in bytes as a varint, then that many bytes of UTF-8, which rule 7 below limits to one spelling of an `https` or `http` URL |
| `expiry` | `0x00` if absent. Otherwise `0x01`, then the value as a varint. A Pairing body MUST have one |
| body, Static | `root` as 32 bytes, `size` as a varint, `format` as 1 byte |
| body, Live | `stream_id` as 16 bytes, then `sender_key` as 32 bytes |
| body, Live with a hybrid key | `stream_id` as 16 bytes, `sender_key` as 32 bytes, then `key_hash` as 32 bytes |
| body, Pairing | `secret` as 32 bytes, then `grant` as 1 byte |

The body has no tag of its own: `kind` selects it. A Live ticket of `kind` 1 names a stream of
version 1, signed with Ed25519 alone, and one of `kind` 3 names a stream of version 2, signed with
the hybrid of section 6. `key_hash` is the BLAKE3 hash of the sender's composite public key, the
1,952 bytes of its ML-DSA-65 key and then the 32 bytes of `sender_key`, so the ticket fixes the
ML-DSA-65 key as it fixes the Ed25519 one. A varint is LEB128: 7 bits per byte, the lowest
group first, the high bit set on every byte but the last, and at most 10 bytes for a `u64` and 3 for
a port. An encoder MUST write the shortest varint that holds the value.

**Pairing tickets.** A pairing ticket's `endpoint_id` is the daemon's, and its `addrs` and
`relay_url` reach that daemon. `secret` is 32 bytes from a cryptographic random source. `grant` is
the grant the daemon will write when the ticket is redeemed, as section 11.1 defines it, and the
daemon records it beside the secret when the ticket is made and writes what it recorded, so the byte
in a client's copy cannot be changed to widen what the ticket gives. A pairing ticket MUST carry an
`expiry`, which is a decoding rule because the field is required. Whether the time has passed is not
one, as **Expiry** below says. It is single use, and section 11.2 says how it is redeemed.

**Text.** The bytes are written as Crockford base32 without padding, after the prefix `sluice1`. The
alphabet is `0123456789abcdefghjkmnpqrstvwxyz`, which leaves out `i`, `l`, `o` and `u`. Each
character carries 5 bits, taken from the bytes most significant first. If the last character is not
full, its unused low bits MUST be zero. The encoder writes lower case. The result is URL-safe and
double-click selectable.

A decoder reads the prefix and the body without regard to case. It MUST reject any character outside
the alphabet, including `-`, `=`, white space, and `I`, `L`, `O` and `U` in either case, so one
ticket has one spelling apart from case. Crockford's own rules would read `I` and `L` as `1`, `O` as
`0`, and skip `-`.

**Decoding.** A decoder MUST reject a ticket when:

1. the text is longer than 4096 bytes. This is checked before any decoding
2. the prefix is missing, a character is outside the alphabet, the body length is 1, 3 or 6
   characters more than a multiple of 8 (whole bytes cannot give it), or the unused bits of the last
   character are not zero
3. `version` is not 1, `kind` is not 0, 1, 2 or 3, a Static body's `format` is not 0 or 1, a Pairing
   body's `grant` is not 0 or 1, or a Pairing body has no `expiry`
4. bytes remain after the body, or the bytes end before it does
5. an `Option` or address tag is not one of the two values in the table, `relay_url` is not UTF-8,
   or a varint is longer than the shortest one for its value or does not fit its integer
6. `relay_url` is present and empty. Absence is `0x00`, and a second spelling of it is not allowed
7. `relay_url` is present and is not an absolute URL with the scheme `https` or `http`, at most 2048
   bytes long, with a host, and with no user name, password, query or fragment. It MUST also equal
   its own serialization by the WHATWG URL standard, so it has one spelling: a lower-case scheme and
   host, `/` as the path when there is none (`https://relay.example/`, not `https://relay.example`),
   no default port, and a host in punycode. A decoder parses it with an implementation of that
   standard and compares the result with the text. The `url` crate is one, and the one iroh's
   `RelayUrl` parses with, so a ticket that decodes is one iroh accepts later
8. `endpoint_id`, or the `sender_key` of a Live body of either kind, is not an Ed25519 public key in
   its one encoding, or is a point of small order. It is checked last. The one encoding is the one
   that RFC 8032 section 5.1.3 decodes: `y` below `p` (2^255 - 19), and the sign bit not set when
   `x` is 0. A decoder that follows ZIP-215, as `ed25519-dalek` does, also takes the other
   spellings, so it decodes the point, encodes it again and compares the result with the 32 bytes.
   Without this, two decoders could disagree on whether one ticket is valid. No signature from a key
   of small order verifies strictly (section 6), so a ticket that names one could only lead to a
   provider or a stream that nothing can trust

**Rejected tickets.** A decoder MUST NOT write a rejected ticket, or any part of it, to a log, an
error message or a crash report. The error says which rule failed and nothing of the text. A
rejected ticket can be a real one, mistyped or cut short, and it is still a secret.

**Expiry.** A ticket is expired when the current UTC time in milliseconds is equal to or greater
than `expiry`, the same boundary as the `exp` claim of a JWT: at `expiry - 1` it is still good, and
at `expiry` it is not. A ticket with no `expiry` never expires. Expiry is not a decoding rule,
because decoding reads no clock.

**Size.** Two IPv4 addresses on ports from 16384 up, no relay, no expiry and a Static body of 100
MiB make 90 bytes, which is 151 characters with the prefix. With two IPv6 addresses it is 114 bytes
and 190 characters. A Live ticket with the IPv4 pair is 101 bytes and 169 characters, and 133 bytes
and 220 characters with a hybrid key. A pairing
ticket with no address, no relay and an expiry is 76 bytes and 129 characters. Implementations MUST
accept tickets up to 4096 bytes of text and MUST NOT write longer ones.

### 4.1 Short codes

A short code names a **live meeting** at a relay: two connections meet while both sides are
online, and the relay keeps nothing after either closes. A code is not a stored ticket and MUST NOT
be treated as one. The relay holds no offline-testable value from which a guess at the words can
be checked.
The sender is online because it serves the content; a code is not a mailbox.

#### 4.1.1 The code

```
code      = nameplate "-" word "-" word
nameplate = %x31-39 *3DIGIT          ; 1..9999, no leading zero
word      = the lower-case spelling of one entry of the word list
```

The word list is the English list of BIP-0039: 2048 words in their published order, MIT licensed,
whose UTF-8 bytes with one LF after each word have SHA-256
`2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda`. An implementation MUST ship
the list and check the digest; `tests/vectors/short-code/words.txt` is the reference copy. A code
therefore carries 11 bits per word and 22 bits in two words, and an attacker has one guess in
4 194 304 per code.

A decoder reads a code without regard to case and MUST reject:

1. a nameplate that is empty, longer than 4 digits, has a leading zero, is `0`, or is above 9999
2. a word that is not one of the 2048 entries, or a code with more or fewer than three parts
3. any character other than `-`, an ASCII digit and the letters of the words

The encoder writes the lower-case words and the shortest nameplate. A code is secret material: a
rejected code MUST NOT be written to a log, an error message or a crash report, and the error says
which rule failed and nothing of the code.

#### 4.1.2 The meeting place

A relay that is configured with a meeting place serves it at `GET /meet`, upgraded to a WebSocket,
on the same host, port and certificate as its relay endpoint. `https` becomes `wss`; an `http` relay
uses `ws` for development only. The path is `/meet`; a later incompatible version uses another
path. A code carries no host: both sides MUST name the same relay, and a join at another relay
simply finds no such nameplate.

Each WebSocket binary message is one frame. Integers are big-endian. A text frame is refused.

| Frame | Direction | Body |
|---|---|---|
| `0x01 Claim` | client to relay | none |
| `0x02 Join` | client to relay | nameplate as `u32` |
| `0x03 Spake` | both | one SPAKE2 message |
| `0x04 Confirm` | both | 32-byte tag |
| `0x05 Sealed` | sender to relay | nonce and sealed ticket |
| `0x06 Fail` | both | one reason byte: `1` confirm mismatch, `2` seal failed |
| `0x07 Done` | receiver to relay | none |
| `0x81 Claimed` | relay to sender | nameplate as `u32` |
| `0x82 Joined` | relay to both | role: `0` sender, `1` receiver |
| `0x83 Spake` | relay to peer | the message |
| `0x84 Confirm` | relay to peer | the tag |
| `0x85 Sealed` | relay to receiver | the sealed ticket |
| `0x86 Burned` | relay to both | none |
| `0x87 PeerClosed` | relay to receiver | none |
| `0x88 Done` | relay to sender | none |
| `0x8f Error` | relay to client | code: `1` no such code, `2` busy, `3` full, `4` expired, `5` too large, `6` bad frame, `7` rate limited |

A frame is at most 4608 bytes. A claimant becomes the sender (`A`); the one connection that joins
becomes the receiver (`B`). A third connection to a held nameplate is refused with `Busy`. The
sender's close releases the nameplate; a receiver's close before `Done` burns it. The nameplate is
released after 10 minutes at most. The relay MUST NOT write a code, nameplate, ticket, SPAKE2
message or sealed value to a log at any level, and it does not parse the ticket or the words.

#### 4.1.3 SPAKE2, confirmation and the sealed ticket

The password is the two words joined by one `-`, exactly as the code spells them. The sender plays
SPAKE2 role A and the receiver role B (in the `spake2` crate, `start_a` and `start_b`); the reference
implementation uses `spake2` 0.4.0, the newest stable release, and that version is not part of the
wire format. The two identities are the UTF-8 bytes of

```
sluice short code v1/nameplate/<nameplate>/sender
sluice short code v1/nameplate/<nameplate>/receiver
```

where `<nameplate>` is the shortest decimal spelling. Each SPAKE2 message is 33 bytes.

When `finish` returns the shared key, both sides build the transcript

```
transcript = "sluice short code v1" || nameplate:u32be
           || len(A):u32be || A || len(B):u32be || B
```

where `A` is the sender's SPAKE2 message and `B` the receiver's. The keys are HKDF-SHA256 over the
SPAKE2 key, with the transcript as salt:

| Info | Value |
|---|---|
| `confirm sender` | the sender's 32-byte confirmation tag |
| `confirm receiver` | the receiver's 32-byte confirmation tag |
| `ticket` | the 32-byte AEAD key |

Each side sends its own tag in a `Confirm` frame and checks the peer's in constant time. The sender
MUST NOT send `Sealed` until it has verified the receiver's tag. The sealed value is
ChaCha20-Poly1305 under the `ticket` key with a fresh random 12-byte nonce, associated data equal
to the transcript, and the ciphertext written as `nonce || ciphertext || tag`. The ticket text is
at most 4096 bytes, so the sealed value is at most 4124 bytes.

The receiver opens the sealed value, checks the tag, and only then treats the text as a ticket. It
sends `Done` after accepting it. The sender treats `Done` as delivery of the ticket and MAY close.

#### 4.1.4 Failure, burn and limits

A code is used once. A failed confirmation, a receiver that closes before `Done`, and a sealed
value that does not open all end the meeting and burn the nameplate: the relay sends `Burned` to
both sides and removes the nameplate. A sender that sees `Burned` MUST print that a wrong code was
tried and MUST make a new code; implementations MUST NOT retry the same code, and MUST NOT offer the
same ticket under the burned code again. A receiver that sees `Burned` MUST report that the words do
not match the sender's.

Other failures:

| Event | Sender | Receiver |
|---|---|---|
| no configured relay, or the relay has no `/meet` | `send --code` exits 6 before serving, with the message in the paragraph below | the join fails: no relay is configured, or its meeting place is missing |
| `NoCode` | not applicable | report that the code was not found at this relay, and that the sender may be using another relay |
| `Busy` | report that someone is already meeting the code | report that another receiver joined first |
| `Expired`, `Full`, `RateLimited` | report the relay's answer and exit non-zero before serving | report the relay's answer |
| `PeerClosed` | not applicable | report that the sender closed |
| confirmation or AEAD failure | send `Fail`, report `Burned`, make a new code | send `Fail`, report the words do not match |

A `send --code` with no meeting place exits **6** before it serves anything or prints a ticket. The
message is exactly one of:

- `--code needs a relay with a meeting place, and no relay is configured; set --relay or send without --code`
- `--code needs a relay with a meeting place, and the configured relay does not serve /meet; add [meet] to it or send without --code`

The message names no URL, code or ticket. Exit 6 is the policy code of the table under Errors in
`docs/design.md`; a script can tell this refusal from a network failure (3).

Limits at the meeting place:

- a per-IP rate for claims and joins, and a per-IP cap on concurrent meeting connections
- a cap on the number of nameplates held at once
- a nameplate is released when the sender's connection closes, and after 10 minutes at most
- frames at most 4608 bytes, tickets at most 4096 bytes of text
- no logs of codes, nameplates, tickets, messages or sealed values

A relay that serves `/meet` MUST enforce the per-IP rate, the cap and the timeout; a relay that does
not configure a meeting place answers `/meet` with `404`.

#### 4.1.5 Test vectors

T89 adds `tests/vectors/short-code/`:

| Vector | Contents |
|---|---|
| `codes/` | accepted code texts with their parsed nameplate and word indices, including upper-case input, which is accepted and printed in lower case; and rejected ones for each rule: leading zero, `0`, `10000`, unknown word, missing and extra parts, and wrong separators |
| `words.txt` | the 2048-word list, checked against its SHA-256 |
| `transcript/` | fixed nameplate and SPAKE2 messages with the expected transcript bytes |
| `keys/` | a fixed SPAKE2 shared key and transcript with the expected confirmation tags and `ticket` key, for both roles |
| `sealed/` | a fixed ticket, key, nonce and transcript with the expected sealed bytes, and a wrong-tag case that MUST fail to open |
| `frames/` | every frame's bytes, and truncated, oversized or unknown frames that MUST be refused |
| `meeting/` | a scripted meeting-place state machine: claim, join, third connection refused, wrong-confirm burn, sender close, and timeout |

SPAKE2 messages and keys are random and are not themselves vectors: `keys/` takes the shared key
as an input, so a third implementation can check the key schedule and the AEAD without reproducing
a random draw.



---

## 5. Static content

Delegated to `iroh-blobs`: BLAKE3 content addressing, 16 KiB chunk groups, verified range requests,
and hash sequences for collections. This specification pins the exact `iroh-blobs` protocol version
per release and does not restate it.

Four rules are ours:

1. A range response MUST be verifiable against the root before any byte is exposed to the caller,
   either through the application API or through a mounted filesystem.
2. Chunk group size MAY be negotiated to 64 KiB for blobs above 8 GiB, to reduce outboard overhead
   from about 0.4% to about 0.1% of content size. The choice is recorded in the request.
3. A provider MUST refuse every `iroh-blobs` push request. Content reaches a provider's store only
   because its own user added it.
4. A provider MUST apply one access policy to `get`, `get_many` and `observe`. A request that one of
   them would refuse, the other two refuse as well, so no request type is a way around the policy.

**The mask.** A provider MUST register the `iroh-blobs` event mask of this table. There is no
request type outside rule 4 or refused by rule 3:

| Event | Mode | Why |
|---|---|---|
| `connected` | `notify` | `iroh-blobs` reports a connection's close only when this is not `none`, and a send ends its wait on that report |
| `get` | `intercept_log` | Rule 4 answers the request, and the update events say how many bytes went out |
| `get_many` | `intercept` | Rule 4 answers the request, and it is allowed only when every hash in it is |
| `observe` | `intercept` | Rule 4 answers the request |
| `push` | `disabled` | `iroh-blobs` refuses every push before a policy sees it, which is rule 3 |
| `throttle` | `intercept` with a rate limit, `none` without | Pacing only, and a request it lets through is not refused by it |

`intercept` means the policy answers the request, `intercept_log` means it answers it and also
receives its update events, `disabled` means `iroh-blobs` refuses it with no policy answer, and
`notify` and `none` take no decision. A refused request is answered with the `Permission` abort
reason, so a peer tells a policy refusal from a network fault. A `get` the policy allows is watched
to its completed or aborted update, which is what a send counts to stop after a download or a
completion code; `get_many` and `observe` are answered and not watched, because the answer is all
the policy has to say about them.

---

## 6. Live content

A growing file has no stable BLAKE3 root, because a bao tree's shape depends on total length. Live
content is therefore a chain of segments, each sealed with its own root when it is full, and each
entry of the chain signed by the sender. A receiver gets these records from providers it does not
trust, so every rule below is checked before a segment is fetched or written.

The log has two versions. Version 1 signs each record with Ed25519. Version 2 signs each with the
hybrid of Ed25519 and ML-DSA-65 that **Signatures** gives, so a forger has to break both, and its
`LogOpen` carries the sender's ML-DSA-65 key. A ticket of `kind` 1 names a stream of version 1 and
one of `kind` 3 a stream of version 2 (section 4), and a receiver reads a stream only in the version
its ticket names. A sender writes version 2.

```
LogOpen  = { stream_id: [u8;16], sender_key: [u8;32], segment_bytes: u32, started: u64,
             sig: [u8;64] }
LogEntry = { seq: u64, segment_root: [u8;32], len: u32, prev_entry_hash: [u8;32] }
Frame    = { entry: LogEntry, sig: [u8;64] }
LogClose = { final_root: [u8;32], total_len: u64, closed: u64, last_entry_hash: [u8;32],
             sig: [u8;64] }
```

In version 2, `LogOpen` has `pq_key: [u8;1952]` after `sender_key`, and each `sig` is the 3,373
bytes of a hybrid signature in place of 64.

A Live ticket (section 4) carries `stream_id` and `sender_key`, and `key_hash` in version 2. The
provider serves one `LogOpen`, then one `Frame` per sealed segment, then one `LogClose` when the
file is complete.

**Bytes.** The little-endian rule of section 2 applies, and there are no varints and no length
prefixes. Each record has a fixed length, and the fields come in the order of the table with no
padding, so a record has one spelling.

| Record | Fields and their bytes | Length |
|---|---|---|
| `LogOpen` | `stream_id` 16, `sender_key` 32, `segment_bytes` as a `u32` in 4, `started` as a `u64` in 8, `sig` 64 | 124 |
| `LogEntry` | `seq` as a `u64` in 8, `segment_root` 32, `len` as a `u32` in 4, `prev_entry_hash` 32 | 76 |
| `Frame` | the 76 bytes of its `LogEntry`, then `sig` 64 | 140 |
| `LogClose` | `final_root` 32, `total_len` as a `u64` in 8, `closed` as a `u64` in 8, `last_entry_hash` 32, `sig` 64 | 144 |

Version 2 has the same fields in the same order, with `pq_key` and the longer `sig`:

| Record | Fields and their bytes | Length |
|---|---|---|
| `LogOpen` | `stream_id` 16, `sender_key` 32, `pq_key` 1952, `segment_bytes` 4, `started` 8, `sig` 3373 | 5385 |
| `Frame` | the 76 bytes of its `LogEntry`, then `sig` 3373 | 3449 |
| `LogClose` | `final_root` 32, `total_len` 8, `closed` 8, `last_entry_hash` 32, `sig` 3373 | 3453 |

`pq_key` is an ML-DSA-65 public key as FIPS 204 `pkEncode` writes it. A hybrid `sig` is the 3,309
bytes of the ML-DSA-65 signature as FIPS 204 `sigEncode` writes it, then the 64 bytes of the
Ed25519 one, the order RFC 10073 gives a composite signature.

**Stream.** A record travels on the `sluice/1` connection after its length as a varint, and the
receiver reads one record at a time. The length MUST be exactly the one the table of the stream's
version gives for that record, so a receiver of version 1 accepts only the three lengths 124, 140
and 144 and one of version 2 only 5385, 3449 and 3453, and the length is how it knows which record
it has. No record is longer than 5385 bytes, and a receiver reads no length above it. A sender
MUST write every record on the same stream, in the order **The chain** gives: the `LogOpen`, then
the frames in `seq` order, then the `LogClose`.
Nothing else is written on that stream, and the close ends it.

`segment_bytes` is the size of a full segment. It is a multiple of 16,384 from 1,048,576 (1 MiB) to
67,108,864 (64 MiB), and a sender uses 8,388,608 (8 MiB) unless it is told another. 16,384 is the
block size of `iroh-blobs`, so a range inside a segment is a range of whole blocks. The lower bound
keeps the receiver's memory small: it keeps 32 bytes per entry, which is 32 MiB for a file of 1 TB
in segments of 1 MiB.

**Signatures.** Each `sig` signs this message, `M`:

1. the label of the record, in ASCII, from the table below
2. one byte `0x00`
3. the 16 bytes of `stream_id`
4. the bytes of the record before its `sig`

| Record | Label, version 1 | Label, version 2 | Bytes signed after the `stream_id` |
|---|---|---|---|
| `LogOpen` | `sluice/live/open/1` | `sluice/live/open/2` | everything before `sig`: 60 bytes, or 2012 in version 2 |
| `Frame` | `sluice/live/entry/1` | `sluice/live/entry/2` | the 76 bytes of its `LogEntry` |
| `LogClose` | `sluice/live/close/1` | `sluice/live/close/2` | its first 80 bytes |

In version 1, `sig` is an Ed25519 signature of `M` under `sender_key`.

In version 2, `sig` is the composite signature `id-MLDSA65-Ed25519-SHA512` of RFC 10073, section
3.2, of `M` with an empty context, under `pq_key` and `sender_key`. Both halves sign

```
M' = "CompositeAlgorithmSignatures2025" || "COMPSIG-MLDSA65-Ed25519-SHA512" || 0x00 || SHA-512(M)
```

where the two strings are ASCII and `0x00` is the length of the empty context. The ML-DSA-65 half is
ML-DSA.Sign of FIPS 204 over `M'` with the context `COMPSIG-MLDSA65-Ed25519-SHA512`, and the
Ed25519 half is an Ed25519 signature of `M'`. A signature verifies only when both halves do: the
ML-DSA-65 half by ML-DSA.Verify with that context, and the Ed25519 half strictly, as below. A sender
SHOULD sign the ML-DSA-65 half with the deterministic variant of FIPS 204, so a key and a message
give one signature; a verifier cannot tell and does not check.

The label and `stream_id` make a signature good for one kind of record of one version in one
stream. A frame signed for another stream, the bytes of one kind of record signed as another, and a
record of one version signed under the other's label, do not verify. The same keys sign receipts
(section 10) under labels of their own, so no signature is good both for a record here and for a
receipt.

**Keys.** `sender_key` is the sender's identity, the Ed25519 key its endpoint id is. Its ML-DSA-65
key is FIPS 204 `ML-DSA.KeyGen_internal` of a 32-byte seed: BLAKE3 in key-derivation mode, under
the ASCII context `sluice/identity/ml-dsa-65/1`, over the 32-byte Ed25519 seed of the identity. So
one identity has one ML-DSA-65 key, and a new identity has a new one. A receiver cannot check this
derivation and does not: the ticket's `key_hash` is what ties `pq_key` to the sender.

A receiver verifies strictly, as `verify_strict` of `ed25519-dalek` does: `s` MUST be below the
group order, neither `R` nor the key may be a point of small order, and the encoding of
`[s]B - [k]A` MUST equal the 32 bytes of `R`, with `k` as in RFC 8032 section 5.1.7. So a signature
has one spelling. A key of small order has signatures that hold for many messages, so under strict
verification it has none, and rule 3 refuses it before any signature is checked.

**The chain.** The hash of the `LogOpen` is the BLAKE3 hash of its bytes before `sig`: the first
60, or 2012 in version 2.
The hash of an entry is the BLAKE3 hash of its 76 bytes. The `seq` of the first entry is 0, and each
next one is one more. The `prev_entry_hash` of `seq` 0 is the hash of the `LogOpen`, and that of any
other entry is the hash of the entry before it. The `last_entry_hash` of the `LogClose` is the hash
of the last entry, or of the `LogOpen` when the stream has no entry. For a receiver, the head of the
chain is the hash of the last entry it accepted, or of the `LogOpen` before it accepts one.

`len` is the number of bytes of the segment, from 1 to `segment_bytes`. Every entry but the last has
`len` equal to `segment_bytes`. The last entry is only known as last when the `LogClose` arrives.

**Receiver.** A receiver keeps, for each accepted entry, the hash of its 76 bytes, and the sum of
their `len`. A record that a provider could have made, because it does not verify or comes too
early, is refused and changes nothing, so another provider can give the right one, and only a
record the sender signed can abort the stream.

The `LogOpen` comes first. A receiver MUST refuse it, and start no stream, when:

1. a record is not the length the table of the ticket's version gives. This rule is for every
   record, and the receiver refuses it, so a record of the other version is refused by its length
2. the `LogOpen`'s `stream_id` or `sender_key` is not the ticket's, or, in version 2, the BLAKE3
   hash of its `pq_key` and then `sender_key` is not the ticket's `key_hash`
3. a signature does not verify, as **Signatures** says, under the ticket's `sender_key` and, in
   version 2, the `LogOpen`'s `pq_key`. This rule is for every record, and the receiver refuses
   it. Under this rule the receiver also refuses the `LogOpen` when the ticket's `sender_key` is
   not in its one encoding or is of small order, as rule 8 of section 4 says, and checks it itself
   rather than trust that a decoder did. No signature verifies under such a key
4. `segment_bytes` is outside its bounds. It is checked after the signature

A frame is checked in this order:

5. a frame whose `seq` is past the next one is refused. Its signature is not checked. A provider
   that sends frames out of order loses nothing but the request
6. a frame whose `seq` is below the next one, and whose `LogEntry` hashes to the hash kept for that
   `seq`, is a repeat. The receiver drops it without checking its signature, and nothing changes.
   A repeat is judged by its `LogEntry` alone, in both versions: those bytes were accepted once
   with a signature that verified, so a repeat adds nothing, and a hash of 76 bytes costs a
   provider that replays frames far less of the receiver's time than an ML-DSA-65 verification
7. a frame whose `seq` is below the next one, with another `LogEntry`, is checked by rule 3. If it
   verifies, the sender signed two histories, through a leaked key or a bug, and the receiver
   aborts the stream at that `seq`. This is the fork rule: two validly signed frames for one `seq`
   are never both accepted, and the receiver chooses neither, so the entry it accepted at that `seq`
   is dropped with the new one and nothing at or after that `seq` is kept

A frame at the next `seq` is checked by rule 3, and the receiver aborts the stream at that `seq`
when the frame verifies and:

8. its `prev_entry_hash` is not the head of the chain
9. its `len` is 0 or more than `segment_bytes`
10. the entry before it has a `len` below `segment_bytes`, so that entry was the last
11. the receiver has already accepted a `LogClose`

Any other frame at the next `seq` is accepted. The receiver keeps its hash, adds its `len` to the
sum, and hands the caller its `seq`, `segment_root` and `len`.

A `LogClose` is checked by rule 1 and rule 3, and then:

12. a `LogClose` whose `total_len` is more than the sum is refused when no entry is accepted yet or
    the last accepted one has a `len` of `segment_bytes`. The receiver is missing entries that the
    sender sealed, and it can offer the `LogClose` again once it has them
13. the receiver aborts the stream when `total_len` is not the sum in any other case: less than the
    sum, or more than it after an entry with a `len` below `segment_bytes`
14. the receiver aborts the stream when `last_entry_hash` is not the head of the chain
15. once a `LogClose` is accepted, the receiver aborts the stream for another validly signed one
    with other bytes. The sender signed two ends of one file

An abort for a `LogClose` is at the next `seq`. The sum is kept without wrapping.

A `LogClose` that breaks no rule closes the stream. The receiver hands the caller `final_root` and
`total_len`, and it cannot check `final_root` itself, because it has no bytes. The caller hashes
the file it assembled from the segments and MUST compare the result with `final_root` before it
treats the file as complete. From then on the content is ordinary static content, addressable and
dedupable as such.

**Abort.** An abort is a verification failure that names the `seq`. The receiver MUST keep only the
segments of entries before that `seq`, and MUST NOT accept an entry at or after it. After an abort
it answers every record with the same failure. After a close it accepts nothing. A frame that breaks
rule 7 or 11, or a `LogClose` that breaks rule 15, aborts the stream, and any other record is
answered with the close.

**Errors.** A receiver MUST NOT write a record it refused or aborted on, or any part of it, to a
log or an error message. The error names the rule, and the `seq` when there is one.

**Sender.** A sender MUST:

- write `segment_bytes` within its bounds, and sign each record as **Signatures** says, with the
  key the ticket names
- seal segments in order: sign the entry of `seq` n only after the entry of `seq` n - 1, set its
  `prev_entry_hash` by **The chain**, and never sign two entries for one `seq`
- give every entry a `len` from 1 to `segment_bytes`, and give a `len` below `segment_bytes` only
  to the last entry
- sign one `LogClose`, after the last entry and never before it, with `total_len` the sum of every
  `len`, `last_entry_hash` by **The chain**, and `final_root` the BLAKE3 hash of the whole file.
  It signs no entry after it

**Fetching.** Segment content is fetched by `segment_root` using the static protocol, so range
requests and resume work inside a segment. A receiver fetches the segment of an entry it has
accepted. A receiver that joins late MUST be able to request the chain from `seq` 0, and checks
every frame by the same rules.

**The tail.** A provider MAY serve the incomplete final segment at its current length, with its own
tree over that prefix. Its root changes as it grows and is therefore not part of the signed chain
until the segment is sealed. A receiver MUST treat tail bytes as provisional and MUST re-verify them
against the `segment_root` and `len` of the entry when it is accepted.

**Clock.** `started` and `closed` are signed, and no verification depends on them, because peer
clocks disagree.

---

## 7. Delta hints

Optional, capability `DELTA`. Purpose: resending a large file that changed slightly should not move
the whole file.

```
SigList = { algo: u8, avg_bytes: u32, entries: [SigEntry] }   // algo 1 = normalized gear CDC
SigEntry = { len: u32, strong: [u8; 16] }                     // BLAKE3-128 of the chunk
NeedRanges = { root: [u8;32], ranges: RangeSet }
```

Flow:

1. The **provider** sends `SigList` for the content the requester is already authorized to read.
   Signatures flow provider to requester, never the reverse: the requester sends no signature of
   its own and no hash of its candidate.
2. The requester chunks its own candidate files with the same parameters, matches strong hashes, and
   computes which byte ranges of the target it can reconstruct locally.
3. The requester sends `NeedRanges` for the remainder and fetches those with the static protocol.
   What that tells the provider is stated under **What a requester discloses**.
4. The requester assembles and MUST verify the whole result against `root`. On failure it MUST
   discard the assembly and fall back to a plain fetch.

Delta is a hint layer. No verification outcome may ever depend on it.

**Chunking.** Content is cut by a normalized gear hash in the FastCDC style: a 64-bit gear hash, the
two low-bit masks below, and a gear table derived from this paragraph. It is not the FastCDC v2020
algorithm, and a cut is where this section says rather than where that tool would cut, so an
implementation follows the rules here and not a library's defaults.

`avg_bytes` is a power of two from 256 to 4,194,304 (4 MiB), both included. The other sizes follow
from it: `min` is `avg_bytes / 4` and `max` is `avg_bytes * 8`. A sender writes 8192 unless it is
told another.

The gear table has 256 entries. Entry `i`, for `i` from 0 to 255, is the first eight bytes read
little-endian, of `BLAKE3("sluice/delta/gear/1" || [i])`, where `[i]` is one byte and the label is
its ASCII bytes. `BLAKE3` here and below is the plain hash, with no key and no derive-key context,
so `BLAKE3` of a chunk is the digest the `blake3` tool prints.

A chunk is cut as follows. The index is counted from the chunk's own first byte, and `n` is how many
bytes of the input are left from its start:

1. If `n <= min`, the chunk is those `n` bytes. An input shorter than `min` has one chunk, and an
   input of no bytes has none.
2. Otherwise the hash is 0 and no byte before index `min` is read: the scan starts at index `min`.
3. The center is `min(avg_bytes, n)`. For each index `i` from `min` to the center minus one, in
   order, the hash becomes `(hash << 1) + gear[byte[i]]`, wrapping modulo 2 to the 64th, and if
   `hash & ((1 << (log2(avg_bytes) + 2)) - 1) == 0` the chunk ends after byte `i`, so its length is
   `i + 1`.
4. If nothing cut, the scan goes on with the hash it has, from the center to `min(max, n)` minus one.
   At each index the hash is updated the same way, and if
   `hash & ((1 << (log2(avg_bytes) - 2)) - 1) == 0` the chunk ends after that byte.
5. If nothing cut, the chunk is the `min(max, n)` bytes from its start.
6. The next chunk starts at the byte after this one, with the hash at zero again.

The masks are counted from the chunk's start: the first covers indices `min` to `avg_bytes - 1` and
the second `avg_bytes` to `max - 1`, and the center is where one region ends and the other begins.
No chunk is shorter than `min` except the last one, which is that short only because the input ends
inside it. A scan that reaches `max` is cut there whatever the hash says.

**Bytes.** The little-endian rule of section 2 applies, and each count is a varint.

| Field | Bytes |
|---|---|
| `SigList.algo` | 1, and 1 is the normalized gear CDC of this section |
| `SigList.avg_bytes` | 4 |
| `SigList.entries` count | a varint |
| `SigEntry` | `len` in 4, `strong` 16 |
| `NeedRanges.root` | 32 |
| `NeedRanges.ranges` count | a varint |
| one range | `start` in 8, `len` in 8 |

`strong` is the first 16 bytes of the chunk's BLAKE3 hash, and `len` is the chunk's length, which is
from 1 to `max`. `SigList` carries no length of its own: the sum of its `len` fields MUST equal the
length of the content the ticket names, and a receiver MUST refuse a list whose sum is another
length, because such a list was cut from other content.

A `RangeSet` is the count followed by that many ranges, each a start and a length. The ranges MUST
be ascending, MUST NOT touch or overlap, and MUST NOT be empty, and `start + len` MUST fit in a
`u64`. One set of needed bytes therefore has one encoding.

A match is a chunk of the candidate whose `len` and `strong` are both equal to an entry's, so a
hint keys on the pair and not on the strong hash alone: two chunks of the same length can share no
strong hash without a collision, and two chunks of different lengths have different lengths
whatever their hashes say. An input of exactly `min` bytes is one chunk, and one of `min + 1` bytes
is one chunk too: a chunk ends at `min + 1` only when the input ends there, which is the last-chunk
rule and not a cut. The vectors pin the boundaries the two masks make between them: a cut at index
`avg_bytes - 1` is the first mask's last chance and one at index `avg_bytes` the second mask's first,
a hash match below `min` is no cut, and a hash cut is never at index `min`, because the hash at
index `min` is one gear entry and no entry of the table has its low `log2(avg_bytes) + 2` bits zero
for any average this section allows.

**Stream.** When both peers set `DELTA` in `Hello`, a requester asks on a `sluice/1` connection it
dials itself. After the greeting it writes the 32 bytes of the content root it is asking about, and
the provider answers with one `SigList` frame and nothing else on that stream. A frame travels as a
record of section 6 does: its length as a varint, then its bytes. The requester then sends one
`NeedRanges` frame on the same connection, in a stream of its own, and the provider ends the
connection. The provider MUST send signatures only for content it is already serving, and MUST
refuse a root that its allowlist does not hold. The requester MUST send nothing derived from its
candidate files except the ranges it still needs.

**Scope.** A list is about one file: the root a requester asks about is the content root of one
file's blob, not the root of a ticket, and a requester asks once for each file it has a candidate
for. A provider writes a list only for a root it is serving, only to an endpoint that has already
asked for that root on a content connection its policy let in (and, on a send that counts places,
that holds one), and only when the blob is whole and at least 65,536 bytes. Every other request is
answered with nothing, so a requester cannot tell a root the provider does not serve from one it
declined. The request is the 32 bytes of the root and the end of the stream: a byte after the root
is not a request. A provider SHOULD cut a file with the smallest `avg_bytes` from 8192 up for which
a list of the file's shortest possible chunks, `size / (avg_bytes / 4)` entries, fits the limits
below and the requester's `max_frame_bytes`, and writes no list for a file that no average fits.

A list is built once for each root, with the provider's own frame limit and never a requester's.
Every request for a root waits on the one build, and the build stops when every requester waiting
for it has closed its connection, unless it is past half of the blob. A provider SHOULD build no
more than two lists at a time and MAY answer a request for another with nothing. A requester that
cannot take the list in its frame limit is answered with nothing, and the list stays for the next.
A requester waits for a list for 60 seconds plus one second for every 64 MiB of the file the root
names (76 seconds for 1 GiB), and then closes the connection and fetches the file plainly.

**What a requester discloses.** The requester sends no signature of its own, but `NeedRanges`, and
the ranges it then fetches, name the parts of the target it could not rebuild, and so, by
omission, the parts it could. A provider that wrote a list of guesses can read the answer: a
guessed chunk whose range the requester leaves out is a chunk the requester holds. This is
disclosed to the provider the requester is fetching from, and no one else, when it sends
`NeedRanges`, and it is about the one file the user named as a candidate and no other file. A
requester MUST use as a candidate only a path the user named for that purpose, never a file it
found, and MUST NOT send `NeedRanges` or ask for a list for a file it has no candidate for. A user
who does not want a provider to learn what they hold fetches plainly. ADR 0035 records the choice.

**Limits.** A `SigList` or a `NeedRanges` carries at most 1,048,576 entries, and a decoder MUST
refuse a count above that before it reserves memory for the entries. A frame is bounded by
`max_frame_bytes` of the greeting as well. A file under 65,536 bytes is not worth a delta, and a
requester SHOULD fetch it plainly.

---

## 8. Directory manifest

Capability `MANIFEST_V1`. A directory is a manifest blob plus the blobs it references. A manifest
comes from a stranger and tells the receiver where to write, so every rule below is checked before
anything is written.

```
Manifest = { version: u16, entries: [Entry], packs: [PackRef] }

Entry = {
  path: String,                // relative, NFC, forward slashes
  kind: u8,                    // 0 = File, 1 = Dir, 2 = Symlink
  size: u64,                   // bytes of content; 0 for Dir and Symlink
  mtime_ms: u64,               // UTC ms; 0 for a time before 1970
  mode: u32,                   // permission bits only, at most 0o7777; 0 when unknown
  loc: Loc,
  link_target: Option<String>, // present when kind is Symlink, absent otherwise
}

Loc = Blob { root: [u8;32] }                             // File: BLAKE3 of its content
    | Packed { pack_index: u32, offset: u64, len: u64 }  // File: a range of a pack
    | None                                               // Dir and Symlink
```

**Bytes.** The little-endian rule of section 2 does not apply inside a manifest: its bytes follow
the `postcard` 1.x encoding as stated here, so a third party needs no copy of postcard. The fields
come in this order, with no padding and no tag except where the table says so:

| Field | Bytes |
|---|---|
| `version` | a varint, `0x01` |
| `entries` | the count as a varint, then that many entries |
| one entry: `path` | the length in bytes as a varint, then that many bytes of UTF-8 |
| one entry: `kind` | 1 byte, `0x00` for File, `0x01` for Dir or `0x02` for Symlink |
| one entry: `size` | a varint |
| one entry: `mtime_ms` | a varint |
| one entry: `mode` | a varint |
| one entry: `loc` | the tag of the variant as a varint, `0x00` for Blob, `0x01` for Packed or `0x02` for None. For Blob, then `root` as 32 bytes with no length prefix. For Packed, then `pack_index`, `offset` and `len`, each as a varint. For None, nothing |
| one entry: `link_target` | `0x00` if absent. Otherwise `0x01`, the length in bytes as a varint, then that many bytes of UTF-8 |
| `packs` | the count as a varint, then for each pack `root` as 32 bytes and `size` as a varint |

A varint is LEB128: 7 bits per byte, the lowest group first, the high bit set on every byte but the
last. It is at most 3 bytes for a `u16`, 5 for a `u32` and 10 for a `u64`, and its value MUST fit
the integer. An encoder MUST write the shortest varint that holds the value.

The empty manifest is the three bytes `01 00 00`.

**Root.** The root of a manifest is the BLAKE3 hash of its bytes, which is the root `iroh-blobs`
gives the manifest as a blob. The `root` of a `Blob` is the BLAKE3 hash of the file's content, which
is the root `iroh-blobs` gives it as a raw blob.

**Hash sequence.** A Static ticket with `format` 1 names one more blob, the hash sequence. Its
content is 32-byte roots, in this order:

1. the manifest root
2. the root of every pack, in pack order
3. the root of every `Blob` `File` entry, in manifest order, each distinct root once

The ticket's `root` is the BLAKE3 hash of that sequence blob, and its `size` is the sum of the
`size` of every `File` entry. A receiver fetches the sequence, then the manifest, decodes it, and
computes the sequence the manifest yields. It MUST reject the transfer unless the two are equal:
no root may be missing, extra, repeated or in another place. It does this before the first content
request. An empty sequence, or one whose length is not a multiple of 32, is refused.

A sequence names the manifest before the content, so a receiver learns every path and every size
without fetching a file. A single file is sent as a manifest with one entry, which is why its name
travels with it. Format 0 is a raw blob for pipes and has no sequence.

**Decoding.** A receiver MUST reject a manifest when:

1. it is longer than the byte limit, 256 MiB unless the receiver sets another. This is checked
   before any byte is read. A receiver that is told the size of the manifest blob before it fetches
   it applies this rule to that size and fetches nothing
2. its entry count is over the entry limit, 1,000,000 unless the receiver sets another. This is
   checked before the first entry is read, and before any memory is set aside for entries
3. `version` is not 1. Nothing after it is read
4. a varint is longer than the shortest one for its value, or does not fit its integer
5. a `kind` is not 0, 1 or 2, a `loc` tag is not 0, 1 or 2, an `Option` tag is not 0 or 1, or a
   `path` or `link_target` is not UTF-8
6. the bytes end before the manifest does, or bytes remain after it. A count that the bytes left
   cannot hold is the first case
7. the paths are not in strictly ascending order, compared byte by byte. A repeated path is not in
   order, so the sort has no ties
8. an entry has a parent folder and no earlier entry has that path with `kind` Dir. The parent is
   the path up to its last `/`. A top-level entry, which has no `/`, has none
9. a `path` breaks a path rule below
10. `link_target` is absent on a Symlink or present on another kind
11. a `link_target` breaks a link target rule below
12. two paths collide, as the case collision rule below defines
13. `kind`, `loc` and `size` disagree. A File has a `Blob` or a `Packed` loc. A Dir or a Symlink has
    `None` and a `size` of 0
14. a `Packed` entry has a `pack_index` that is not below the number of packs, a `len` that is not
    its `size`, or an `offset` plus `len` that is past the `size` of its pack. The sum MUST NOT wrap
15. `mode` is above `0o7777`
16. the packs are not laid out end to end, so that every byte of a pack belongs to exactly one
    file and every pack has a byte. It is checked after rule 14, and it breaks one of these pack
    layout rules, taking the `Packed` entries in manifest order:
    1. the first has `pack_index` 0, and each later one has the `pack_index` of the one before it
       or that number plus one
    2. the first entry of a pack has `offset` 0, and each later one in the same pack starts where
       the one before it ends: its `offset` is the `offset` plus `len` of that one
    3. the last entry of each pack ends at that pack's `size`
    4. the number of packs is the last `pack_index` plus one, or 0 when no entry is `Packed`
    5. every pack has a `size` of at least 1. A pack of 0 bytes could hold only files of no bytes,
       which need no fetch

A decoder reads from front to back and MAY stop at the first rule it finds broken. A manifest that
breaks two rules is rejected either way, and the number a decoder reports for it is its own. The
vectors in `tests/vectors/manifests/` break one rule each.

Rule 16 does not ask that the sender packed as section 9 says. A small file that is a `Blob` of its
own breaks no rule, and nor does a `Packed` entry of no bytes at its place in a pack that has
bytes.

**Rejected manifests.** A decoder MUST NOT write a rejected manifest, or any path or link target in
it, to a log, an error message or a crash report. The error names the rule, and the path rule,
link target rule or pack layout rule inside it, and nothing of the text. A path comes from a
stranger, and file names stay out of logs.

**Path rules.** A receiver MUST reject a manifest path, on every platform, when:

1. it is empty, or longer than 4096 bytes in UTF-8
2. it is not in Unicode NFC. A receiver does not normalize it, because then two spellings would name
   one file
3. it begins with `/`, or ends with `/`
4. a component is empty (`a//b`), `.` or `..`
5. a component is longer than 255 bytes in UTF-8
6. it contains `\`, `:`, a control character (U+0000 to U+001F, or U+007F to U+009F), a
   bidirectional control (U+061C, U+200E, U+200F, U+202A to U+202E, or U+2066 to U+2069), or any of
   `< > " | ? *`
7. a component ends with `.` or a space
8. a component is a Windows reserved device name, compared case-insensitively, with or without an
   extension: `CON`, `PRN`, `AUX`, `NUL`, `CONIN$`, `CONOUT$`, and `COM` or `LPT` followed by one of
   `0` to `9`, `¹`, `²` or `³`. The name is the text before the first `.`, spaces before that `.`
   are ignored, and U+0131 is compared as `I`. So `con`, `Nul.txt` and `LPT¹.log` are rejected, and
   `CONSOLE` is not
9. a component starts with `.sluice-partial-` or `.sluice-tmp-`, the two prefixes a receive gives the
   store it writes beside the output and a folder it writes through. The prefixes themselves are
   reserved too. A sender MUST NOT put such a name in a manifest, and a receive writes its own stores
   under names no manifest can claim. The comparison is by **the comparison key**, below, so
   `.SLUICE-PARTIAL-x`, `．sluice-partial-x`, `.ſluice-partial-x`, `.sluıce-partial-x`,
   `.slu𝚤ce-partial-x` and the same name with a zero-width space after `slu` all name the same
   store there

**The comparison key.** Every question in this section about whether two names are the same name is
answered by one key, and a decoder MUST use this one and no other. The key of a name is:

1. every code point with the `Default_Ignorable_Code_Point` property of Unicode 18.0.0 dropped, such
   as U+180E, U+200B, U+FEFF and U+E0000 to U+E0FFF
2. NFKC applied, because macOS composes and decomposes a name and a fullwidth letter is its plain
   one to it
3. full Unicode case folding applied to the result, by the entries of status `C` and `F` in
   `CaseFolding.txt` and no other: `ß` becomes `ss`, `ﬃ` becomes `ffi`, and the Turkic entries of
   status `T` and the simple entries of status `S` are not used. Windows and macOS resolve a name
   regardless of case, and APFS folds some letters beyond ASCII
4. U+0131 read as `i`, because NTFS upcases the dotless `ı` to `I`, and because step 2 writes
   U+1D6A4, the mathematical italic dotless i, as U+0131. Read before NFKC, the two spellings would
   key differently and a name could reach a reserved prefix with one of them
5. NFKC applied again, for two reasons. A fold can leave a composition undone: `ΐ` folds to three
   code points, while `Ϊ́` folds to two that compose to the same letter. The two spellings are equal
   once case is folded, not canonically equivalent, and a volume that resolves case reads them as
   one name. The read in step 4 can also put an `i` beside a combining mark, and composing it here
   is what makes the key of a key the key

Nothing follows the fifth step. The tables are those of Unicode 18.0.0. A later version adds pairs,
and a receiver on newer tables would refuse a manifest that a sender on older ones built, so a
change of version is a change of this document, with new vectors.

With these rules no accepted path can leave the output root by its text alone, and a symlink already
on disk is the writer's concern, not these rules'.

**Link target rules.** A receiver MUST reject a `link_target` when:

1. it is empty, or longer than 4096 bytes in UTF-8
2. it begins with `/`, or ends with `/`, so an absolute target is never accepted
3. a component is empty or `.`. A `..` component is allowed, within rule 5
4. it breaks path rule 2, 5, 6, 7 or 8 above, applied the same way. Rule 6 rejects `\` and `:`, so
   `C:\x` and `\\server\share` are rejected too
5. resolved from the folder that holds the link, one component at a time, a `..` would step above
   the output root. So `a/link -> ../b` is accepted and `link -> ../x` is rejected

A target is resolved through the links the transfer makes by **the comparison key** of path rule 9. A
component whose key is a link's key, but whose spelling is not the link's, is refused with both names
in the message: the receiver cannot know whether the volume it writes on reads the two as one name,
and following the link would be wrong where it does not.

These rules look at the text only. A target that passes them can still reach another symlink on
disk, which is the writer's concern, as for paths.

**Case collision.** Two paths collide when they are equal under **the comparison key** of path rule 9,
applied to the whole path. So `Readme.md` and `README.md` collide, and so do `straße` and `STRASSE`,
and so does a name with a default-ignorable code point in it with the same name without one.

Every pair of entries is compared, on every platform, whether or not the receiver's filesystem
ignores case. A folder `A` and a folder `a` collide, so `A/x` and `a/y` are refused through them.

**Entries.**

- Entries MUST be sorted by `path`, byte by byte and strictly, so a manifest is deterministic and
  dedupable.
- Every folder under a top-level entry has a `Dir` entry, empty or not, so its `mode` and
  `mtime_ms` are kept. An entry comes after the `Dir` entry of its parent.
- `mtime_ms` is restored by default. Implementations MUST offer a way to skip it.
- `mode` holds permission bits only, at most `0o7777`: the nine bits of owner, group and others, and
  the setuid, setgid and sticky bits. It is applied on Unix. A receiver MUST NOT apply the setuid or
  setgid bit (`0o6000`) to anything it writes, whatever `mode` says, because a hostile sender could
  otherwise plant a setuid binary. A receiver MUST always keep owner read and write on a file it
  writes, so a `mode` without them gains them: `400` becomes `600` and `444` becomes `644`. Without
  them the receive could not read back a file it already wrote to compare it on a resume. A `mode` of
  `0` means the sender did not know one, and the file keeps the mode the receive makes it with, which
  has owner read and write too. On Windows only the read-only bit is honored, and a file is read-only
  when `0o200` is clear after that rule, so a received file is never read-only.
- **Symlinks are recorded and never followed during send.** A receiver MUST NOT create a symlink
  unless explicitly enabled.
- `link_target` is present exactly when `kind` is Symlink, which is rule 10.
- Hard links are not preserved. Implementations MUST document this.

**Top-level entries.** Every path given to `send` is one top-level entry: a file is a `File` entry
and a folder is a `Dir` entry with its contents beneath it, so `sluice send proj/` writes
`OUT/proj/...` and `sluice send a.mov photos/` writes `a.mov` and `photos/...`. A folder given on
its own therefore arrives inside a folder of its own name, as copying it in a file manager does.
Two arguments with the same final name are refused by the sender, which names both.

**Receiver writer rules.** A receiver MUST apply these to the manifest before it requests any
content blob:

1. A top-level entry whose name starts with `.` is refused unless the user explicitly allows hidden
   top-level names. Hidden names below the top are ordinary entries.
2. A top-level name that already exists in the output folder refuses the whole transfer unless the
   user asked to replace an existing path. The check uses the file system's own kind of each entry
   and never follows a link. An existing folder of that name counts as a clash. A resumed receive
   may write into a top-level name only when its partial store records that this receive made it;
   any other existing name is a clash like any other.
3. When replacing is allowed, a clashing file or link is replaced after its content verifies, and an
   existing folder of the same name is written into. A link at any target is replaced as an entry
   and never followed, so no byte is ever written through it. A folder is never replaced by a file
   or by a link, even when replacing is allowed: a rename cannot do it, and the transfer refuses
   that target before any content is fetched.
4. A file already at a target whose content matches the manifest exactly is skipped, which is how a
   resumed receive recognises what it wrote. Any other existing target without rule 2's permission
   is a clash, and the error names the first one.

A resume runs every check a first run runs, and the two rules above are the only differences. Its
partial store records the top-level names that run created, and no others: an entry the first run
found in the output belongs to the user and is a clash for a resume that is not allowed to replace
it. A store made by a run that was allowed to replace what was there records that too, and a resume
of it needs the same permission again. It never changes the mode or the modification time of a folder
that was already there when it wrote into it, and it never deletes a folder it did not make.

**The home's record of a partial store.** A receive keeps a record of each partial store it makes,
in the `partials` folder of the home, named by a random id that is also a line in the store's
marker. The record holds the store's absolute path and the ticket root. A receive treats a
`.sluice-partial-*` folder as its own only when a record names that folder and that root and the
marker carries the record's id; a folder with that name and no such record is refused with a
`Policy` error that names it, and is never read, changed or removed. The record is removed with the
store. A sender MUST NOT name a path that the path rules reserve for these folders.

**Sender.** A sender builds the entries from the folder it is given. It MUST:

- write each path as the NFC form of the name on disk, with `/` between components
- refuse the whole folder, and send nothing, when any name on disk is one a receiver would reject: a
  name that breaks a path rule, a case collision, a name that is not valid UTF-8, or two names that
  are the same path after NFC. It SHOULD list every such name with the rule it breaks, so that one
  run tells the user everything to fix, and it SHOULD do this before it hashes any file
- never follow a symlink, except the folder it was given when that is itself a link
- skip a symlink whose target breaks a link target rule, because the target means nothing on another
  machine, and a socket, a FIFO or a device. It SHOULD list what it skipped
- refuse the folder when a file cannot be read, and SHOULD list it as it lists a bad name
- refuse the folder when its manifest would break decoding rule 1 or 2 at the default limits,
  because a receiver on those limits would reject it. It SHOULD check the entry count before it
  hashes any file
- include hidden files, and have no ignore rules of its own
- treat hard links as separate files
- set the `loc` of every file and the list of packs by the packing algorithm of section 9
- write the BLAKE3 hash of the content as the `root` of a file that is a `Blob`, and hash a file
  that is packed into the root of its pack. For every file, packed or not, read the size and the
  modification time before it hashes it and again after, and fail when either changed, because
  the hash then names no version of the file
- write `0` as the `mode` of a symlink on every platform, and the permission bits of the file as
  they are on Unix. On Windows write `0o444` for a read-only file, `0o644` for another file and
  `0o755` for a folder
- write the modification time as UTC milliseconds, and `0` for a time before 1970

---

## 9. Small-file packs

Capability `PACKS`. Each blob costs a request and its own verification, and on a tree of many small
files that cost is most of the transfer. A sender joins small files end to end into pack blobs, so
a tree of 100,000 small files is a few blob transfers and not 100,000.

`PackRef = { root: [u8;32], size: u64 }`. The manifest lists the packs, and a `Packed` entry names
one by its position in that list.

**Constants.**

| Constant | Value |
|---|---|
| `PACK_THRESHOLD` | 1,048,576 bytes (1 MiB) |
| `PACK_TARGET` | 67,108,864 bytes (64 MiB) |

They are fixed and not settings. The same folder then gives the same packs and the same manifest
root on every machine, so a second send and a second sender of the same tree dedup.

**Algorithm.** A sender MUST set the `loc` of each File entry and the list of packs by these steps.
It walks the entries in manifest order, which is sorted by path, and keeps one open pack. The open
pack starts with no bytes and the index 0.

1. An entry that is not a File is skipped.
2. A file of 0 bytes is a `Blob`. Its `root` is the BLAKE3 hash of no bytes,
   `af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262`. It is never packed, so a
   folder of empty files makes no pack.
3. A file of `PACK_THRESHOLD` bytes or more is a `Blob`, and its `root` is the BLAKE3 hash of its
   content.
4. Any other file, of 1 to `PACK_THRESHOLD - 1` bytes, goes into the open pack. If the open pack
   has bytes, and its size plus the file's size is more than `PACK_TARGET`, the open pack is closed
   first, and a new open pack starts with no bytes and the next index.
5. The file is then `Packed { pack_index, offset, len }`, where `pack_index` is the index of the
   open pack, `offset` is the size of the open pack before the file and `len` is the file's size.
   The open pack grows by `len`.
6. After the last entry, the open pack is closed if it has bytes. The closed packs, in order of
   index, are the manifest's `packs`, each with its size in bytes.

A file is never split across packs, so a pack is at most `PACK_TARGET` bytes, and every pack has at
least one byte. A pack of exactly `PACK_TARGET` bytes is not closed early: step 4 closes a pack only
when the next file would take it past `PACK_TARGET`.

**Pack bytes and root.** The bytes of a pack are the contents of its files in manifest order, end
to end, with no header, padding or separator. Its `root` is the BLAKE3 hash of those bytes, which is
the root `iroh-blobs` gives the pack as a raw blob, so ranges, resume and verification work on a
pack as on any blob. A sender can hash a pack while it reads the files, without writing the pack to
disk or holding it in memory.

**Receiver.** Rule 16 of section 8 means every byte of a pack belongs to exactly one file, so a
receiver knows from the manifest which file each byte goes to.

- A receiver MAY fetch a whole pack into its per-transfer store and then copy each file's bytes
  out of it, or stream out of a pack while it fetches it. It MUST NOT stage a whole pack in memory,
  and MUST NOT write any file from a pack before that pack has verified.
- A pack that gives more bytes than its `size`, or ends before it, MUST fail.
- A file of 0 bytes needs no fetch, whether it is a `Blob` or a `Packed` entry.
- A receiver does not check that the sender followed the algorithm above, as section 8 says after
  rule 16.

---

## 10. Receipt

Capability `RECEIPTS`. A sender-signed statement that specific content was offered.

```
Receipt  = { commit: [u8;32], total_len: u64, sender_key: [u8;32], utc_ms: u64, sig: [u8;64] }
Receipt2 = { commit: [u8;32], total_len: u64, sender_key: [u8;32], pq_key: [u8;1952], utc_ms: u64,
             sig: [u8;3373] }
```

A receipt has two versions. Version 1, `Receipt`, is signed with Ed25519 and is 144 bytes. Version
2, `Receipt2`, carries the sender's ML-DSA-65 key and is signed with the hybrid of section 6, and
is 5405 bytes. The fields come in this order with no padding, and the little-endian rule of section
2 applies, so the fields before `sig` are the first 80 bytes, or 2032 in version 2. `sig` signs
this message, `M`:

1. the label `sluice/receipt/1` in version 1, or `sluice/receipt/2` in version 2, in ASCII
2. one byte `0x00`
3. the bytes of the receipt before `sig`

In version 1, `sig` is an Ed25519 signature of `M` under `sender_key`. In version 2, it is the
hybrid signature of **Signatures** in section 6, under `pq_key` and `sender_key`: the 3309 bytes of
the ML-DSA-65 half, then the 64 of the Ed25519 half, both over RFC 10073's `M'` of `M`. Both halves
MUST verify. `pq_key` is the sender's ML-DSA-65 key, derived from its identity as **Keys** in
section 6 says, so every version 2 receipt of one identity carries the same `pq_key`.

**Text.** A receipt is written as text: the prefix `sluicereceipt1` and the 144 bytes of version 1,
or the prefix `sluicereceipt2` and the 5405 bytes of version 2, in the Crockford base32 of section
4, lower case. A decoder reads the prefix without regard to case, allows one line ending after the
body, and refuses a body whose length is not the one its prefix gives, and any text over 8704 bytes.
A reader who knows the sender's composite key, the BLAKE3 hash of `pq_key` and then `sender_key`,
can check a version 2 receipt against it, so a forger of Ed25519 alone cannot make one that passes.

`commit` is the content's root under a commitment: BLAKE3 in its key-derivation mode, under the ASCII
context `sluice/receipt/commit/1`, applied to the 32 bytes of the root a ticket names. It is not the
root, so a receipt cannot be read as the body of a ticket: it names the content to a reader who
already knows the root and to nobody else. A receipt whose `commit` is the root itself commits to no
content, and a verifier that compares it with content refuses it.

This is the scheme of **Signatures** in section 6 without a `stream_id`, because a receipt names no
stream. A verifier verifies strictly, as section 6 says after **Signatures**. The label keeps a
receipt's signature from being good for a record of the live log, and a record's signature from
being good for a receipt.

A verifier reads both versions, and refuses a receipt whose `sender_key` breaks rule 8 of section 4:
it is not in its one encoding, or it is a point of small order. Every key Sluice reads follows that
one rule, so a key that one part of an implementation refuses is never accepted by another.

**Delivery.** A sender sets `RECEIPTS` in the `Hello` it writes on a `sluice/1` connection, and a
receiver asks only when both greetings carry the bit. A sender that can sign version 2 also sets
`HYBRID_RECEIPTS`, and so does a receiver that reads it. When both greetings carry `HYBRID_RECEIPTS`
the receipt is version 2, and otherwise it is version 1. A receiver MAY ask once it has verified and
installed every file of a static transfer. It asks before it closes the content connection with the
completion code, because a one-download sender stops serving when it sees that code.

The ask is one record on the `sluice/1` connection the two greetings travel on. The receiver dials
the sender, sends its `Hello` with `RECEIPTS`, and, after the sender's `Hello`, writes:

```
ReceiptRequest = { root: [u8;32] }   // 32 bytes
```

The request travels as a record of section 6 does: its length as a varint, which MUST be 32, then its
bytes. Nothing is padded, so the request has one spelling. After the 32 bytes of the root the
receiver MUST end its side of the stream, and a sender MUST read the end before it answers. A stream
that carries a byte after the root is not a request. A sender waits for the end for no longer than
the request window of 10 seconds, and answers nothing if it has not come. A sender answers with at
most one record on that connection:

```
ReceiptRecord = { receipt: Receipt | Receipt2 }   // 144 or 5405 bytes
```

Its length MUST be 5405 when both greetings carry `HYBRID_RECEIPTS` and 144 otherwise, so the record
has one spelling and the length is how a receiver knows which record it has. Nothing else is written
on that stream, and the sender ends it after the record or after refusing the request.

A sender answers a request only when its policy admitted the endpoint that dialled for that root: the
endpoint asked for the root on a connection the policy let in and, on a send that counts places, it
holds one. A send that serves one download counts no places, so it answers any endpoint its policy
admitted for the root. The root MUST be the one the ticket being served names. A sender that does
not answer writes nothing, not even a record of another length; it closes the stream, and the close
is the whole refusal. A connection carries one request, and a later request on another connection
follows the same rule.

A sender that sets `RECEIPTS` keeps answering for as long as it serves. A sender that stops after one
download keeps answering receipt requests for a hold of at most 10 seconds, so a receiver that is
still installing what it received can ask. The hold starts once every content root has been
delivered and the connections that took them have closed, after a settle of at most one second.

The hold ends at 10 seconds. It ends earlier when every content connection has closed, or when a
receipt has been delivered, whichever comes first. A receipt is delivered when it has been written,
the stream finished, and the asker has taken it: it acknowledged the stream, or closed the
connection with application code 0. An exchange that has begun keeps the hold open until it ends
or the 10 seconds do. It begins when a greeting that sets `RECEIPTS` is accepted, and ends when
the request is refused or the answer has been taken.

A send that ends on the completion code or on its grace period does not start a hold. It waits only
for an exchange that has already begun, for at most 10 seconds.

A receiver MUST treat the receipt as absent, and MUST NOT fail the transfer over it, when:

1. the record's length is not the one the two greetings give: 5405 when both carry
   `HYBRID_RECEIPTS`, and 144 otherwise. A sender that offered version 2 cannot answer with
   version 1
2. `sender_key` is not the endpoint id of the connection the content came from
3. `commit` and `total_len` are not the ones its ticket's root and size give
4. `utc_ms` is more than 300000 milliseconds before or after its own clock when the record arrives
5. `sig` does not verify under `sender_key`, and in version 2 under `pq_key` too, as
   **Signatures** of section 6 says
6. no record arrives within 10 seconds of the `sluice/1` connection coming up

The content was verified against its root before any of this, so a receipt cannot make a transfer
wrong: it can only be missing. A receiver that asked for one and did not get one that passes every
rule has none.

A sender that sets `RECEIPTS` MUST sign a receipt whose `commit` is the commitment of the root of
the ticket it is serving, and whose `total_len` is that ticket's size, with the identity key that
ticket names, in version 2 when both greetings carry `HYBRID_RECEIPTS`, at a time within the window
above, and MUST write it to every receiver that asks. A sender that clears the bit MUST NOT write
one.

A receipt proves the sender offered that content at that time. It does not prove delivery, and
implementations MUST NOT describe it as proof of delivery.

---

## 11. Control API

The local control interface is defined by `proto/sluice/v1`, governed by `buf`, and served over a
Unix socket or Windows named pipe. It MAY also be served as JSON over HTTP on a loopback port, for a
page in a browser that runs on the same computer, and then it MUST bind only a loopback address and
close a connection from any other peer, MUST require a random key of at least 32 bytes on every
call, MUST refuse a request whose `Host` or `Origin` is not its own, MUST send no CORS header, MUST
accept a request body only as JSON of at most 64 KiB, and MUST serve a page that loads nothing from
another origin. Beyond that loopback listener, it MUST NOT be served over TCP. A daemon MAY also
serve the same service over iroh to a device it has paired with a `control` grant, on the ALPN
`/sluice/control/1`, as section 11.4 says. No listener carries file bytes: the server moves them as
a peer.

It is a control plane. **No file bytes ever traverse this API.** A client asks the engine to move
bytes and observes progress; it never carries them.

The progress events an implementation reports are named here, in the order a transfer may report
them: `started`, `connected`, `path_changed`, `relayed`, `progress`, `retrying`, `warning`,
`verified`, `done`, `dropped`. `--json` writes one object per line with the name in `event`.
`connected` names the chosen path and, when it is relayed, the relay; `path_changed` reports every
later move. Both are taken back as soon as a direct path is in use. `relayed` is said at most once
per connection, ten seconds after it came up and only if the path is still relayed then, and names
the relay and the seconds waited; it is information and not a failure, and a path that goes direct
after it is reported by `path_changed` like any other move. `dropped` is the one event that is not
the transfer's: it says that a watcher could not keep up, and how many events of the job it did not
get. A watcher MUST treat the gap as unknown rather than as nothing having happened, and a server
MUST never grow a buffer without a bound to avoid one. A watcher whose queue has been full for 10
seconds has its call ended rather than served indefinitely: a gRPC call ends with a
`RESOURCE_EXHAUSTED` status whose message names how many events the client did not get, and a client
that reads it MUST read `ListJobs` again instead of treating the gap as empty.

`ListRoots` returns the label of each root, which is the name of its folder, and never its path; a
request names a root by that label or by the name the root was started with. `ListEntries` returns
the name, kind and size of the entries directly under a path below a root, folders first, at most
10 000 of them with a flag that says whether it cut the list. It resolves the path as every path under
a root is resolved and reads the listing from the handle it opened, and a link in it is listed with
its own kind and never followed. Two roots whose folders have the same name are refused when the
server starts, because a label names exactly one.

**Roots.** A server is started with zero or more root folders (`sluice daemon --root DIR`,
repeatable), and every path a client names lives inside one of them: the path of a send, the output
folder of a receive, and the file a receipt is written to. A server started with no roots refuses
every send and every receive, and its refusal says how to allow one. It refuses rather than serving
from wherever the caller points, because the socket or pipe is reachable by everything that runs as
the same user.

Each root is made absolute and resolved once, when the server starts, and the folder it resolves to
is the root for the life of that server. The server holds an open handle to each root from that
moment, and it detects a root replaced under its name by comparing the identity of the folder the
name resolves to with the identity of the folder the handle names: a server whose root is not the
folder it opened refuses every request until it is started again. A root whose folder is gone is
refused the same way.

A client names a root and a path relative to it, never one absolute path: the request carries the
name a root was given and the path below it, and the server joins the two itself. A client never
sends a path the server would have to split into a root and a remainder by comparing text, because
that comparison is decided by spelling, which two folders can share. A path with a `..` or a `.`
component is refused, not folded: `out/../root/x` is refused whether or not it comes back inside a
root. A path that is absolute is refused, and so is one with an empty component other than the empty
path, which names the root itself. The normal form is the root's resolved spelling followed by the
path's components below it, and it MUST be the root itself or a name under it.

Every name is checked before anything is opened, on every platform, by the rule section 6 states
for a manifest path: a component that ends with `.` or a space, a component that is a reserved
device name, and a name that holds a `:`, a `\`, a control character or any other character that
rule refuses are refused here as well. A name that is a stream (`name:stream`) or a device (`CON`,
`NUL`, `COM1` and the others) is refused by that check, and never by asking the file system what it
meant.

A name a platform's own folding accepts is accepted when it opens the same object. A case variant,
an 8.3 short name, or another spelling that resolves to the object the path names is that object
under the root, so the open succeeds, and the server reports the stored name it reads back from the
handle rather than the name the client typed.

A link is never followed anywhere in a path under a root. A link is a symbolic link, a magic link, a
junction, a mount point, and any other object a file system marks as a name surrogate; a path with a
link in any component below the root, the last one included, is refused rather than resolved.

Containment is decided by opening, and never by comparing strings. The server opens the root, then
opens each component of the path relative to the handle of the folder before it, without following a
link and asserting that the object it opened is a folder, until the last component, which is the
file. On Linux this is `openat2` with
`RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS | RESOLVE_NO_XDEV`: `RESOLVE_BENEATH`
alone follows a link that stays inside the root and crosses a mount point, so it is not enough. On a
Unix without `openat2`, macOS among them, each component is opened with `openat` and `O_NOFOLLOW`,
and a component whose `st_dev` differs from the folder before it is refused, which is how a system
whose kernel cannot refuse a mount point still meets the rule. On Windows it is `NtCreateFile` with
`FILE_OPEN_REPARSE_POINT` relative to the folder's handle, and a reparse point is refused when its
tag is a name surrogate (`IsReparseTagNameSurrogate`); a placeholder a file service keeps and a
deduplicated file are not name surrogates, so they are read as the files they stand for. The handle
the check ends with is the handle the transfer uses, so a folder renamed between the check and the
use is not read. An implementation that cannot open a component relative to the folder before it
MUST refuse the path.

The last component is created through that handle, as a temporary file in the folder the handle
names, and renamed into place once it is written. Without an explicit overwrite flag the rename is
one that cannot replace what is there (`renameat2` with `RENAME_NOREPLACE`, `renameatx_np` with
`RENAME_EXCL`, `FileRenameInformation` with `ReplaceIfExists` false), so a file that appears while
the transfer runs is not replaced. With the flag the file is replaced by a rename as well, and never
by opening it and truncating it, so a reader that already has the old file keeps the bytes it
opened. An output file and a receipt are never written through a name that was not opened this way.

A hard link is not a link in the sense above: it is a second name for the file itself, so a file
inside a root that has more than one name can have its other name outside the root, and no check of
the path can see it. A server refuses to send a file whose link count is above one, read from the
handle it opened for that file, because a root is the promise that a client cannot make the server
read anything outside it. A one-shot `sluice send` names its file on the command line and makes no
such promise, so it sends a file that has more than one name.

Store access is single-writer. A client MUST take an exclusive lock on the store directory, and if
the lock is held by a live process it MUST connect to that process instead of opening the store.

### 11.1 Paired devices and grants

A device is an endpoint id a daemon has a grant for. There are two grants.

| Grant | What its holder may do |
|---|---|
| `deliver` | Hand this daemon a ticket and have it received into the inbox, within the quota. Nothing else |
| `control` | Every call of `proto/sluice/v1`, the three device calls below included |

`control` includes what `deliver` allows. A daemon keeps its grants in one file in its home, and a
file it cannot read is no grants: every paired peer is refused, a pairing attempt is answered with
status `0x02`, and the daemon leaves the file as it is. `ListDevices` answers a failure that says
the file could not be read, rather than an empty list. The file holds no secret.

The local client is not a paired device. The socket or pipe of this section, and the page of ADR
0036, reach the whole interface as they did before, and a revoke cannot remove that.

`ListDevices` answers the label, endpoint id, grant and pairing time of each device. `RenameDevice`
changes a label and nothing else. `RevokeDevice` removes a grant and everything it allows. None of
the three carries a ticket or a secret, and a daemon's own user is not in the answer.

### 11.2 Pairing

A daemon makes a pairing ticket for one device and one grant, as section 4 says: the ticket names
the daemon's endpoint id with the addresses and relay that reach it, a `secret`, a `grant` and an
`expiry`. It is secret material and single use, and a daemon MUST NOT write one to a log, an error
or an event.

The stream:

1. The client dials the ticket's endpoint with the ALPN `/sluice/pair/1` and opens one bidirectional
   stream.
2. It writes the 32 bytes of the ticket's `secret` and closes its side.
3. The daemon reads the stream to its end. Fewer or more than 32 bytes is a refusal.
4. It compares the 32 bytes in constant time with every ticket it has made, has not forgotten and
   has not expired, writes one status byte, and closes the stream and the connection.

| Status | Meaning |
|---|---|
| `0x00` | Accepted, and the grant is written |
| `0x01` | Refused: no ticket matches, the ticket expired, the other side wrote fewer or more than 32 bytes, another endpoint id redeemed it, or the grant it made was revoked |
| `0x02` | The daemon could not read or write its grants file |

Any other byte is reserved, and a client MUST treat it as `0x01`.

The grant is written for the endpoint id of the authenticated connection. A client sends no id, and
a daemon MUST NOT take one from the stream. The grant is on disk before `0x00` is written, so a
connection that ends before the byte arrives leaves a grant behind, and that is why a second attempt
from the same endpoint id answers `0x00` and duplicates nothing.

The daemon keeps a ticket's secret in memory until the ticket expires or its grant is revoked. A
daemon that restarts forgets every ticket it had not redeemed. A second endpoint id that presents
the ticket is refused. A revoke forgets the ticket that made the grant, so a retry after a revoke is
refused and the device needs a new ticket. A rejected ticket is treated as section 4 says.

A daemon accepts at most 4 pairing streams from one endpoint id at once and 16 in total, and closes
a stream that writes more than 32 bytes or has not ended after 10 seconds. A grant's label is the
first 8 hex characters of the endpoint id until a user renames it.

### 11.3 A delivery

A device with a `deliver` or a `control` grant may hand a daemon content for its inbox.

1. It dials the daemon's endpoint with the ALPN `/sluice/deliver/1` and opens one bidirectional
   stream.
2. It writes a ticket's text (section 4) as a varint length and that many bytes of UTF-8, then a
   name: `0x00` for none, or `0x01`, a varint length and that many bytes of UTF-8. It closes its
   side.
3. The daemon writes one status byte and closes the stream: `0x00` accepted, `0x01` refused, `0x02`
   the daemon could not start the receive.

A peer with no grant is answered `0x01` and its request is not read, and a stream that has not ended
after 10 seconds is closed with `0x01`. A ticket that is not Static or Live, or whose text does not
decode as section 4 says, is refused with `0x01`. A delivery carries a ticket, which is secret
material, and a daemon MUST NOT write one to a log, an error or an event.

An accepted delivery is a receive the daemon runs. It fetches the content over the static transport
of section 5 with itself as the receiver, so the refusal of every push in section 5 stands and no
file byte crosses the delivery connection: a delivery is the user's own act through a device the
user paired, and no peer pushes into the store. The ticket may name any provider, as a ticket pasted
into `sluice recv` may; the grant authorizes the delivery, not the source, and the content is
verified against its root before it lands.

The inbox is a folder the daemon was started with, inside one of its roots. Every path in the
transfer resolves under a root as this section says, and `name` is the top-level name under the
inbox: one component, checked by the rules of section 6. Without a name it is the ticket's root in
lower-case hex. A top-level name that already exists is refused, and nothing in the inbox is ever
overwritten.

A daemon holds a quota for the inbox, 10 GiB by default, and reserves the size a ticket states when
it accepts. A delivery that does not fit the room left is refused before its first byte. A ticket
that states no size, which is a live stream, is refused with `0x01` before any byte: there is no
size to reserve, and a stream that ran to the room would leave a partial file in the inbox. The
daemon never deletes a file in the inbox to make room.

### 11.4 Remote control over iroh

A daemon serves the interface on the ALPN `/sluice/control/1` to a device with a `control` grant and
to no one else.

- The client opens one bidirectional stream on that ALPN and carries gRPC over HTTP/2 on it, as it
  would over the socket: the same messages, the same `:path` for each call, the same status and the
  same trailers. The client sends an `:authority` because HTTP/2 requires one, and a daemon MUST
  ignore it.
- One stream per connection, and a daemon MUST close a connection that opens a second.
- A client SHOULD send `WatchEvents` on a connection of its own, a second `Channel` from the same
  connector, and keep its other calls on the first: a cancel then has flow control of its own and is
  not held up by a watch that is not being read.
- The limits are the ones the local listener has: a message of at most 1 MiB, 64 open calls on a
  connection, and 32 connections. The 32 count connections from the moment the daemon accepts one,
  before its stream opens, and a connection past them is closed at once. A daemon MUST size its
  HTTP/2 connection window so that one watcher's full queue does not stall another call.
- A connection that has not opened its stream 10 seconds after it was accepted is closed. One with
  no call in flight for 5 minutes is closed, and a daemon pings each connection over HTTP/2 every 30
  seconds and closes one that does not answer within 20.
- A daemon offers the ALPN only while some device holds a `control` grant, so with none a
  connection that offers it is closed at the handshake. The first `control` grant written turns it
  on, and the revoke of the last one turns it off.
- The grant is read three times: when the connection is accepted, when its stream opens, and on
  every call. A peer without a `control` grant at either of the first two is closed before a byte
  of the stream is read, and learns nothing of the grants. A call whose peer holds no `control`
  grant ends with `PERMISSION_DENIED`, so a connection that outlives a revoke serves nothing, and a
  revoke closes the device's connections, which ends its watches.
- A paired device has every call with two limits, so that no device can make itself or another
  device more than the person at the daemon's own computer made it. `CreatePairing` with
  `GRANT_CONTROL` ends with `PERMISSION_DENIED`, and a `deliver` ticket it makes is forgotten when
  that device is revoked. `RevokeDevice` ends with `PERMISSION_DENIED` unless it names the caller
  itself, and a device that revokes itself may not read the answer, because the revoke closes its
  connection. `Shutdown` is allowed.
- A watch whose answer has had no room for 10 seconds, because its client is not reading, ends with
  `RESOURCE_EXHAUSTED` as section 11 says for a full queue.
- A daemon MUST NOT serve this interface over TCP. The loopback JSON listener of this section is the
  only TCP listener, and the socket or pipe is the local client's; pairing changes neither.

---

## 12. Test vectors

`tests/vectors/` contains, for each release:

| Vector | Contents |
|---|---|
| `tickets/` | Encoded tickets with expected decoded fields, including malformed ones that MUST be rejected |
| `manifests/` | Encoded manifests with expected fields and root, including ones that MUST be rejected |
| `packs/` | Files in manifest order with their sizes, and the `loc` of each and the size of each pack that section 9 gives. Some also give the contents, the pack roots and the manifest root |
| `sequences/` | A manifest and the hash sequence a ticket for it must name |
| `live/` | A ticket's `stream_id` and `sender_key`, and `key_hash` for version 2, the records of section 6 in the order a receiver gets them, the receiver's answer to each, and the state of the stream at the end, including streams that MUST be refused or aborted |
| `alpn/` | The ALPNs a listener registers, in the order iroh negotiates them, and which of them the release serves |
| `access/` | The `iroh-blobs` event mask a provider registers, event by event, with the mode of a send with a rate limit and one without |
| `delta/` | File pairs with expected chunk boundaries and resulting need-ranges |
| `delta-requests/` | Request streams a provider reads as a request for signatures, and ones it MUST answer with nothing |
| `need-ranges/` | Encoded need-ranges messages with the root and the ranges they name, including sets that MUST be refused |
| `gear/` | The chunker's gear table, entry by entry, as the derivation in section 7 gives it |
| `paths/` | Hostile paths that MUST be rejected by a receiver |
| `receipt-requests/` | Request streams a sender reads as a request for a receipt, and ones it MUST answer with nothing |
| `receipts/` | Receipt texts of both versions with the fields they decode to, a signature that must verify or must not, and whether a case is about content with a given root |
| `writer/` | Top-level names a receiver must accept, refuse as hidden, or refuse as a clash, with the flags and the output state that decide it |

`cargo xtask conformance` runs every vector against the local implementation. A third-party
implementation that passes these vectors is compatible with ours.

---

## 13. Versioning policy

- This document is versioned independently of the product.
- Wire-breaking changes bump the ALPN. Additive changes take a capability bit.
- CI runs interop of the current build against the previous release and the oldest supported
  release.
- The on-disk store layout is versioned separately in `$SLUICE_HOME/VERSION`, with forward-only
  migrations. An older binary MUST refuse a newer layout rather than write to it.

---

## 14. Open items before 0.2

1. Confirm the exact `iroh-blobs` protocol version to pin, and whether its pre-1.0 ALPN change has
   landed.
2. Measure the segment size curve. 8 MiB is a guess trading latency against signature overhead.
3. Measure the pack constants of section 9. They are fixed so that one folder gives one root, but
   the values are not measured. A change breaks no receiver, which does not check the algorithm, but
   a folder sent before and after it no longer dedups.
4. Decide whether `zstd` applies per chunk group or per pack. Per pack is simpler and probably
   enough.
5. Decide whether the tail-serving rule needs an explicit provisional-length field on the wire.
6. Settle section 5 rule 2. `iroh-blobs` fixes its block size at 16 KiB, so a 64 KiB chunk group
   cannot be negotiated while static content goes through it. Either the rule goes, or the block
   size becomes configurable upstream.
