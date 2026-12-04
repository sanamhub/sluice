# Threat model

What Sluice protects against, what it does not, and the design choice behind each. To report a
vulnerability, see [`SECURITY.md`](../SECURITY.md).

## Assets

- **File content**, in transit and in the receiver's partial files.
- **Tickets.** A ticket names content and lets anyone holding it read that content. A pairing ticket
  is an invitation instead: whoever redeems it first becomes a paired device, with the grant it
  carries. It is a capability, not an address.
- **The identity key**, `$SLUICE_HOME/identity.key`. Whoever holds it can act as that endpoint.
- **Relay bandwidth**, which costs the operator money.

**A ticket on the command line is visible.** A ticket passed as an argument appears in the process
list, where another local user can read it, and the shell writes it to its history. Several tickets
in one `recv` are all there. `sluice recv -` reads one ticket from standard input instead, and a
caller that cares pipes it.

**A ticket on the screen is visible.** `sluice send --qr` draws the ticket as a QR code on standard
error so a phone can take it. Anything that can see that screen, a camera across the room or a
screen-sharing session, holds the ticket until it expires. The code is drawn only where standard
error is a terminal, and the ticket line on standard output is unchanged, so a code never lands in a
pipe, a file or a log.

## Protected

| Threat | Defense |
|---|---|
| A relay reads or alters traffic | QUIC with TLS 1.3 end to end. Every 16 KiB chunk group is verified against the BLAKE3 root before any caller sees it |
| A provider serves bad data in a multi-provider fetch | The same verification. Providers that fail it are scored down and dropped |
| Dialing reaches the wrong peer | Endpoints are dialed by Ed25519 public key, not by address |
| Recording traffic now to decrypt later with a quantum computer | Hybrid `X25519MLKEM768` key exchange (RFC 10024) on native builds, the same group as the only one a browser tab offers (ADR 0040), and the relay image's TLS 1.3 preferring it (ADR 0044). It stays a hybrid, so a weakness in structured lattices leaves X25519 as the floor. `docs/crypto-inventory.md` lists every primitive and its plan. The `aws-lc-rs` provider is passed in explicitly, and a connection that negotiated any other group is closed, because a build or feature change can downgrade it with no error. ADR 0018 |
| A malicious manifest writes outside the output folder | The receiver rejects absolute paths, `..`, empty components, NTFS alternate data streams, Windows reserved names and symlinks that escape the root. Fuzzed |
| A malicious manifest makes two entries one file on a case-insensitive disk | Paths whose comparison key is equal are rejected on every platform, so `README.md` and `Readme.md` never both arrive. The key drops default-ignorable code points and applies NFKC, full case folding and NFKC again, so spellings a volume reads as one are one here too. Fuzzed |
| A malicious manifest exhausts the receiver's memory | The byte length and the entry count are checked against limits (256 MiB and 1,000,000 by default) before anything is read or reserved. Fuzzed |
| A malicious manifest plants a setuid binary | `mode` holds permission bits only, and a receiver never applies the setuid or setgid bit, whatever the manifest says |
| A transfer replaces a file the user did not mean to lose | Every target is checked before the first content request. A top-level name that already exists in the output, as a file, folder or link and checked without following a link, refuses the whole transfer with a `Policy` error naming it; an existing folder counts. A top-level name starting with `.` needs `--allow-hidden`. A receive that took part of a ticket writes into a top-level name that an earlier run of the same ticket into the same output made, because this home's record of that run names it; only those names, only for that ticket and output, and every existing file inside is still checked and clashes without `--force`, the ones that run wrote included. With `--force`, a clashing file or link is replaced only after its bytes verify and a folder of the same name is written into; a folder is never replaced by a file or a link, even with `--force`, because the rename cannot do it. The final rename cannot replace a name that appeared after the check, and packed files obey `--force` like any other. A resume is a store that the home holds a record of, whose marker names the same ticket, the record's id and the top-level names that ticket created, so a resume may write into its own folders and into nothing else, runs every check a first run does, and never changes the mode or time of a folder that was already there; a clash a writer meets removes the store like any other refusal. A folder named `.sluice-partial-*` that no record of the home names is refused with a `Policy` error naming it and is never read, changed or removed, so a folder planted beside the output cannot be resumed from; a manifest cannot name one at all, because the path rules reserve both prefixes |
| An existing link in the output redirects a write | A parent that is a symlink is refused before anything is written. A link target is resolved one component at a time the way the operating system does: a component that this transfer makes into a link is replaced by that link's target before the next `..` is applied, with the kernel's limit of 40 links, and a target that leaves the real output is refused. Every link is checked against the complete manifest before any link is created, so the order entries are written in cannot change an answer, and the deepest existing prefix is canonicalized so a target reached through a link already on disk cannot leave either. The same code runs on Windows |
| A sender keeps serving after its ticket expires | The provider checks the expiry on every request, and the serving deadline uses the same clock; at the expiry the router closes every connection, so a get that started before it is cut off |
| A partial get is mistaken for a complete download | A receive closes its content connection with the completion code only after every file it took is verified and installed, and a sender stops on that code; a range receive, a receive to standard output, a failed receive and a receive that took only part of a ticket never send it. Without the code the provider counts the union of the ranges served for a blob, so asking for one block, or the same half twice, leaves the sender serving. The code is not a credential, but it is also not accepted from anywhere: a sender believes it only from a connection it allowed a request from that also asked for every content root of the transfer, so a host that learned the persistent endpoint id from mDNS, or an earlier holder of another ticket, cannot end a send or make it report success. For such a connection the code grants nothing new: a ticket holder who sends it without the bytes could already end the same sender by taking every byte. A ticket holder can end a one-time send by asking for every root and closing with the completion code without taking the bytes; that was true before and stays |
| A provider serves a forged or reordered live stream | Every live record is signed under the ticket's key, with a label and the stream id in the signed message, and verified strictly. A record that does not verify, or comes too early, is refused and another provider can give it. Only two validly signed histories, or a signed record that breaks the chain, abort the stream. A receiver writes no segment before its frame is accepted, and installs the file only when the close's root and length match every segment. Fuzzed |
| A live segment is fetched before the frame that names it is readable | The provider adds a segment's root to its allowlist in the same step that pushes the signed frame, so a frame a receiver can see always names fetchable bytes, and nothing else is added. Segment bytes go over the static ALPN under the same policy |
| A write to standard output or a byte range leaves content in a shared temporary folder | Both stores live under the private `$SLUICE_HOME/tmp`, which is made 0700 on Unix and with the home's private access list on Windows, and does not take the home lock, so a receive still runs beside a send. The free space is checked there against the proved size before the body, a raw blob's size is proved by its first chunk group, and the folder is removed on every exit, not only on success. A send keeps what it copies, standard input and packs and a live stream's segments included, in a folder of its own under the same private `tmp`, removed after the provider has stopped and the store is closed; a folder a killed send leaves is removed by the sweep of temporary folders, and no other command reads it |
| A resume reads or writes through a link at a target | A target is checked with `symlink_metadata` and a link is a clash, never read or followed. The size is compared before any content, the hash streams instead of reading a whole file into memory, and time and mode are set through a handle opened without following a link (`O_NOFOLLOW` on Unix, `FILE_FLAG_OPEN_REPARSE_POINT` on Windows) |
| `doctor --network` contacts more than the local machine | Only what is named, plus two checks that stay on the local network: the relay given by `--relay`, or n0's public relays and DNS discovery with `--n0-relays`, is contacted and asked for a net report, and with neither no relay is contacted and no public address is learnt. Even with no relay, the endpoint multicasts mDNS queries on every interface and the port-mapping probe sends UPnP, PCP and NAT-PMP requests to the default gateway, so "sends nothing" is not what it does: nothing leaves the local network without a relay, no setting is changed, and a failed check is a warning line, not a failure of the command. When a relay answered, the public address it saw is printed as the `address` line, in the text report and in the JSON one |
| A ticket holder fills the sender's disk | `iroh-blobs` push is disabled, and the `get`, `get_many` and `observe` modes are set together to the ticket's allowlist. Restricting `get` alone would leave the other two open. Tested |
| A leaked relay URL is used as free bandwidth | Relays run with authorization on. `open` mode needs a flag and has a per-client byte rate limit. ADR 0011, enforced by the guard below |
| An operator's relay config that opens more than it reads as: `access` left out or misspelled, any key iroh-relay would ignore, a missing config file, HTTPS turned off with `dangerous_http_only`, metrics left on by default with no login, a secret in the HTTP access URL, which iroh-relay logs, or no `[tls]` without `--behind-proxy` | The relay image starts through `sluice-relay-guard`, which refuses each of these with exit code 64 and one line. The line prints no value, and names a key only if it is 1 to 32 lower-case letters or `_`, and an argument only if it is `--` and 1 to 32 lower-case letters or `-`, so a token pasted in the wrong place stays out of the log. A `--config-path` value is printed only when it starts with `/` or `./`, is at most 200 characters and uses only `[A-Za-z0-9._/-]`; any other is "the path given to --config-path". An open relay starts only with `--open` and a per-client byte limit, and a relay with no `[tls]` only with `--behind-proxy`. ADR 0019, ADR 0020 and ADR 0021, [docker/guard](../docker/guard/README.md). Tested on every build, fuzzed, and fuzzed against a mirror of iroh-relay's own reading |
| The relay config is replaced between the guard's check and the relay's start, as a Kubernetes ConfigMap update does, or is written in place so that it is empty for an instant | The guard copies the bytes it checked into a `memfd`, seals it against a write, a growth, a shrink and a further seal, puts that copy on descriptor 0 and hands iroh-relay `--config-path=/proc/self/fd/0`. A rename, an edit in place and a write that truncates the file first, as `cat >` does, all leave the copy alone; an empty config is iroh-relay's open default, which is why the window mattered. Before the exec, the guard checks that `/proc/self/fd/0` names the copy by device and inode and reads the checked bytes back through it, and exits 69 and starts nothing if it cannot. ADR 0021 |
| A relay config with no `[tls]`, and no `--behind-proxy` | Refused in closed and open mode: iroh-relay then serves plain HTTP, and a shared token or HTTP bearer token would cross the network in clear text. `--behind-proxy` with a `[tls]` table is refused too, so the flag and the file agree. Tokens then cross the hop from the proxy to the relay in clear text, so that hop must stay on one host or a private network. ADR 0021, relay README |
| Another local user reaches the identity key through the home folder, plants a key or a link, or turns the store's files onto another file | A new or empty home is made private through one handle opened without following a link: mode 0700 on Unix, read back because some mounts accept `chmod` and change nothing, and a private access list on Windows. On every open, not only a fresh one, the home and each of `db` and `logs` are checked for their owner through a handle that does not follow a link, and one another user owns is refused, because its owner can undo what sluice sets. Root on Unix, and `Administrators` and `SYSTEM` on Windows, count as this user: they can already do anything to the files, so accepting them adds no risk, and a home a backup tool restored still opens. `identity.key` is opened without following a link and without waiting for a writer, so a FIFO at the name is refused as not a regular file rather than waited on, and refused unless it is a regular file, has one name, and is owned by this user; a second hard link is a second way to change the key. `sluice id --rotate` replaces a key this user cannot open, as mode 0000 makes it: the new key goes to a temporary file and is renamed over the name, so nothing is written through the old key, and the entry is checked by name for the same four refusals. The second look after making an empty home private accepts an entry only when this user made it, read the same way, and never accepts `identity.key` or `identity.key.tmp`, so a planted key is a policy error. `lock` and `lock.pid` are opened without following a link and without waiting, and must be plain files: a FIFO, a device, a folder or a junction is refused and left where it is. Every file call uses the path the system resolved, in its verbatim form on Windows. When the file system cannot resolve a path, the longest ancestor it can resolve is used, every component from that ancestor down to the home is kept and checked for a link, so a home under a link the system made, such as macOS's `/var` or FreeBSD's `/home`, opens, while a link below that ancestor is refused by name. `sluice doctor` checks the same: the home's owner, each folder's owner, and the key's owner, kind and number of names, the mode or list, and that `db` and `logs` are folders and not links. Tested on both platforms, except a symbolic link on a Windows user without the right to make one, where a junction stands in |
| Short-code guessing | A code is `<nameplate>-<word>-<word>` from BIP-0039: 22 bits. The two sides run SPAKE2 at the relay's `/meet` in one live meeting, so the relay holds no ciphertext and an eavesdropper has no testable form of the words. A wrong confirmation burns the nameplate: one code is one guess in 4 194 304. Claims and joins are rate-limited per IP, a nameplate lives at most 10 minutes, and no code, ticket or message is logged. ADR 0041 |
| Session secrets in logs | `rustls` 0.23.46 or later, and no log field formats a TLS connection, session or handshake object at any level |
| An agent tricked into a transfer through MCP | Tool descriptions are fixed in the binary. Peer-supplied strings (paths, link targets, relay URLs, error text) come back in structured fields marked untrusted. Accepting content from a peer, pairing, widening relay mode and rotating identity all need confirmation or a policy allowlist |
| A stolen pairing ticket that was never used | The ticket expires 10 minutes after it is made and is single use, and the daemon's answer to a pairing attempt is one status byte. A device that redeemed it appears in `sluice devices list` with its endpoint id and the time, so a pairing nobody recognizes is revoked there. The ticket is handled as the secret it is: never logged, and a rejected one is not echoed. Whoever redeems it first gets the grant, which is what a bearer invitation means, so the short life and the visible list are the defense. ADR 0039, `SPEC.md` section 11.2 |
| A stolen device key | The grant names an endpoint id, so a stolen key acts as that device: with `deliver` it fills the inbox up to the quota, and with `control` it drives the daemon, reads the names under every root and can start a send of any file there to a ticket it holds. The key never leaves its device; it authenticates the handshake. Revoking the device deletes the grant and closes its connections and watch streams at once, and it cannot pair again without a new ticket. `control` is granted deliberately, and the ticket that makes one says what it gives. ADR 0039 |
| A revoked device that still has a connection open | A revoke deletes the grant and closes that endpoint's connections and watch streams before it answers, and the grant is read again for every call, so a connection that races the close serves nothing. A revoke also forgets the ticket that made the grant, so the device cannot redeem its way back in: a new ticket from the user is the only way. The local socket is untouched by a revoke. ADR 0039, `SPEC.md` sections 11.1 and 11.4 |
| A `deliver` peer filling the disk | The inbox has a quota, 10 GiB by default, and the daemon reserves the size a ticket states when it accepts, so two deliveries cannot both take the last gigabyte. A delivery that does not fit is refused before its first byte, and a live delivery that states no size runs to the room and fails there. Nothing is evicted to make room, the receive checks the volume for the free space the ticket states before its body, and `deliver` cannot read or delete anything in the inbox. ADR 0039, `SPEC.md` section 11.3 |
| A `deliver` peer makes the daemon contact a provider of its choosing | The ticket may name any provider, which is the rule for a ticket pasted into `sluice recv`: the grant authorizes the delivery, not the source. The daemon dials it on a receive that binds a key made for that receive, so the provider learns an address the daemon would reveal to any provider it dialed, under an id that answers for nothing else: it cannot link one delivery to another, and the id is not the daemon's. The bytes are verified against the ticket's root before they land, the quota bounds how many of them arrive, and `deliver` cannot read anything back, so a chosen provider gets the contact a provider in any other receive gets. ADR 0039, `SPEC.md` section 11.3 |
| Grant-file tampering | The grants file is in the private home, opened without following a link, owned by this user, and written as a whole to a temporary file and renamed into place, so a torn list never exists. A file that cannot be read or parsed is no grants: the daemon starts, refuses every paired peer, refuses to pair, and does not overwrite what it could not read. Another local user cannot reach it through the home. A process running as this user can, and it can already drive the daemon through the socket, so the line is the same one this model already holds for the control interface. ADR 0039, `SPEC.md` section 11.1 |

## Not protected

- **Forged identity by a future quantum adversary.** Identity is Ed25519. Key exchange is
  post-quantum; signatures are not.
- **The browser build's post-quantum half has no independent audit.** A tab's `X25519MLKEM768`
  takes ML-KEM-768 from RustCrypto's `ml-kem` 0.3, which carries the FIPS 203 test vectors but has
  not been audited, and joins it to `ring`'s X25519 by hand because rustls keeps its combiner
  private (ADR 0040). An interop test against `aws-lc-rs` checks the joint; a flaw in `ml-kem`
  itself would leave the classical half, which is `ring`'s.
- **A compromised endpoint.** A stolen identity key is a stolen identity.
- **Traffic analysis.** A relay sees that two endpoints exchanged some volume at some time. Browser
  sessions are always relayed, so this applies to every one of them.
- **Endpoint ids staying private.** Relays and discovery services see them. Nothing in Sluice
  depends on an endpoint id being secret; the content root and the allowlist protect the content.
- **Anyone you gave a ticket to.** A ticket is a read capability for as long as it lives: there is
  no revocation beyond the expiry, and a ticket given to two people works for both. A plain `send`
  serves one receiver that took the whole transfer and then stops; `--keep` serves anyone holding
  the ticket until Ctrl+C or the expiry; `--keep N` offers N places, and an endpoint takes one with
  the first request the sender lets in, whatever it asks for, and keeps it however its connection
  ends. Once all N are taken, the policy refuses every other endpoint before it can read anything;
  `sluice inspect` takes a place too, because the manifest is a request like any other. The send
  stops when every place is taken and the holders' connections have closed, or at Ctrl+C or the
  expiry. A place is counted by endpoint id, and a ticket names the sender, not the receiver: each
  `sluice recv` binds a fresh endpoint key, so a person who runs it again after a failure takes a
  second place, and a fingerprint names one run, not one person. A receiver that reconnects under
  the same key is served without another place. The sender prints a line when a receiver takes a
  place and when it closes or drops, with a short fingerprint of the receiver's endpoint id and
  whether the path is direct or relayed, and one line per refused endpoint (at most three), so a
  user who sees a receiver they did not expect can stop the send with Ctrl-C. A ticket is not bound
  to one receiver: binding it was considered and not done, because it would break a ticket shared
  with several people.
- **A ticket holder ending a one-time send without taking the content.** A holder can ask for every
  root and close with the completion code without reading the bytes, which ends a one-time send and
  makes it report that receiver as finished. That was true before the place limit and stays: the
  code says a connection asked for everything, not that the bytes arrived. `--keep` and `--keep N`
  do not end on the code.
- **Connection floods against an `open` relay.** `iroh-relay` has no working connection-accept
  limit, and until we build one, `open` mode is limited by bytes only.
- **An operator who skips the guard.** `docker run --entrypoint /usr/local/bin/iroh-relay` runs the
  server on whatever it is given, open default included. Environment variables such as
  `IROH_RELAY_ACCESS_TOKEN` also change what the checked file says, past the guard; the image
  READMEs list them.
- **A macOS extended ACL on the home.** `chmod 0700` does not remove an ACL entry that gives another
  user access, and neither `open` nor `doctor` reads the ACL. A home that came from somewhere else
  should be looked at with `ls -le` before it is used.
- **A receipt as a record of delivery.** A receipt proves that the key a ticket names offered content
  with that commitment to its root and that length at about the time it carries, within the clock
  window of `SPEC.md` section 10. It does not say who received the content, whether anyone kept it,
  or who holds that key, and a sender can sign one for content nobody fetched. `sluice receipt
  verify` prints those fields and makes no claim beyond them. A receipt file names the sender's key
  and a commitment to the content's root; the commitment reveals the root only to a reader who
  already knows it, so reading a receipt does not hand out a ticket.
- **What a delta reveals about the file you offer as a candidate.** `recv --delta-from` sends the
  sender the ranges it still needs, and fetches them from it, so the sender can see which parts of
  the file you did not need. A sender that wrote a list of guesses at your file's chunks learns, for
  each guess, whether you hold that chunk. It learns this about the one file you named, from the
  moment the ranges are sent, and only the sender you are receiving from learns it. Sluice never
  picks a candidate: an output of the same name that already exists is not used. Fetch plainly if
  you do not want the sender to know what you hold. `SPEC.md` section 7 and ADR 0035 give the rule.
- **A receipt request from a peer that never fetched.** The request names the root, and a sender
  answers only an endpoint its policy admitted for that root, with a place on a send that counts
  them, so a peer that knows the endpoint id and has no ticket is closed out with nothing written. A
  refusal is silence rather than an error, so a peer cannot tell an unknown root from one the sender
  does not serve.
- **A live nameplate can be burned by anyone who learns it.** A code is one guess, but the nameplate
  is not secret: a connection may join a held nameplate once, and a failed confirmation, or a
  disconnect before `Done`, burns it. That is denial of service, not disclosure. The sender is
  told, the per-IP rate makes scanning costly, and a new code is cheap; the ticket is unchanged.
- **A code on a terminal is visible.** `send --code` prints the code next to the ticket, so a
  screen-sharing session, a terminal's scrollback or a shoulder shows it. It is not a log line and
  Sluice writes it nowhere else, but a code that has been seen is a code someone else can use.

## Known weaknesses

- **`spake2` has no independent audit**, by its own README. It is used only for short codes, which
  are optional and off by default, and a wrong guess burns the code after one online attempt. The
  relay sees no words and no ticket. Use full tickets when the audit matters.
- **Rotating the identity key** breaks every pairing and every unexpired ticket naming the old id.
- **A folder swapped for a link while a sender reads it.** The sender opens each file without
  following a link, but it still follows a folder on the way to that file. Another local user who
  can write into the folder being sent can swap a subfolder for a link between the listing and the
  read, and make the sender send a file its own user can read. Send folders that only you can write
  to. Closing this takes opening each folder by handle.

## Supply chain

A release is built by `release.yml` from a tag, after every check of `ci.yml` passes, and published
after the `release` environment's approver approves it. **The owner can release alone:** the tag
ruleset's bypass list names Repository admin, the owner can tag any commit whose `release.yml` names
no environment, and the owner can change the settings that make the review real: tick the bypass
back on, remove the second approver, or untick prevent self-review. The approval protects against a
release started by anyone else and against an owner's mistake, a tag off `main` or a `.github/`
changed on the tag, and nothing more. The approver has two commands for the second case, in
[the release runbook](runbooks/releasing.md), and they run only when a review is asked
for. Releases are immutable, so the assets and the tag cannot change after publication. The
workflow creates the
release as a draft, adds every file and publishes last; `gh release create` already does that itself
at 2.102.0, and the workflow writes the steps out so a failure leaves a draft it names, which `host`
refuses to start over until it is deleted. A failed build publishes nothing, but a failed image push
leaves the tags [the release runbook](runbooks/releasing.md) names for each step until the job is
re-run. Each image is checked by the ID its build job recorded in a job output before syft ran, so a
tarball
swapped in after the build is refused before a tag or a push, and the version index is built from
the two digests that were attested, never from a tag another push can move. **ghcr.io cannot limit
which workflow pushes to a package:** it grants Actions access per repository, not per workflow
file, so any workflow in a repository with access and `packages: write` can push. An image is
trusted only after its attestation passes `gh attestation verify` and it is pulled by that digest.
[the release runbook](runbooks/releasing.md) lists every file and says how to check one. What a
release has:

- **Build provenance attestations,** signed through Sigstore into its public transparency log, for
  every file of the GitHub release, for each image's index, and for each image's amd64 and arm64
  manifest. Each image architecture also has an SPDX SBOM attestation, and the binaries' CycloneDX
  SBOM is a file of the release. `gh attestation verify` checks one, and only with
  `--signer-workflow` and `--source-ref` does it say which workflow and which tag built it.
- **Checksums.** Each archive and the source have a `.sha256` file beside them, and `sha256.sum`
  lists every archive, installer and the source.
- **What the installers check.** Read from the two that `dist` 0.33.1 generates, built in WSL on
  2026-10-23 the way `release.yml` builds them:
  - `sluice-cli-installer.sh` downloads the archive for the machine from the GitHub release with
    `curl -sSfL` or `wget`, and compares its SHA-256 with the value `dist` wrote into the script
    when it built it. A mismatch stops the install. A machine without `sha256sum` gets the line
    `skipping sha256 checksum verification` and the install goes on unchecked.
  - `sluice-cli-installer.ps1` checks nothing. It downloads the zip and unpacks it.
  - Neither checks a signature or an attestation, and both take another download address from
    the environment (`SLUICE_CLI_DOWNLOAD_URL` and three more). The checksum in the shell script is
    only as good as the copy of the script that was run.
- **Each binary carries its dependency list,** through `cargo-auditable`, which `cargo audit bin`
  checks against the RustSec database.
- **`cargo-deny`** fails the build on known advisories and unclear licenses, for the workspace and
  for the guard.

### Not done yet

- **The binaries are not signed.** There is no Authenticode signature on Windows and no
  notarization on macOS, so SmartScreen and Gatekeeper warn on the first run. Both need accounts
  the maintainer does not have yet: Azure Artifact Signing, and an Apple Developer ID. The release
  runbook says the same under **Not done yet**.
- **The installers verify no signature,** and the PowerShell one no checksum either. Until they do,
  the way to check a download is `gh attestation verify` on the archive, as
  [`docs/install.md`](install.md) shows, before running anything from it.
