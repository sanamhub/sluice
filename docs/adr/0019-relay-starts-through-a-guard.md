# 0019. The relay image starts through a guard that refuses an open config

**Status:** Accepted **Date:** 2026-12-05 **Approved by:** @sanamhub

## Context

ADR 0011 says the relay runs closed, and that open mode needs a flag and a per-client byte limit.
The `relay` image runs `sluice-relay`, our binary around `iroh-relay` 1.7.0, which reads
`iroh-relay`'s config. That config handling opens or weakens the relay without a word in these
ways (line numbers in `docker/guard/README.md`):

- **A missing `access` setting means everyone.** The field is `#[serde(default)]` and the default is
  `AccessConfig::Everyone`.
- **Unknown keys are ignored.** No part of the config denies unknown fields, so `[acess]` is read as
  no access setting at all.
- **A config path that does not exist, or none, means the default config,** which is open with no
  limits. The path is tested with `exists()`, which is false on any error, so `/dev/stdin` on a
  runtime that does not make that link is open too.
- **An empty file is the default config.** `toml::from_str("")` is `Config::default()`.
- **The file is opened again after any check.** A rename swap, such as a Kubernetes ConfigMap
  update, or a write that truncates first, as `cat >` or a generator script does, starts bytes
  nobody checked.
- **HTTPS can be turned off in the file.** `[tls] dangerous_http_only = true` does what `--dev`
  does. A config with no `[tls]` serves plain HTTP too, and a guard cannot tell a relay behind a
  proxy that ends TLS from one where TLS was forgotten. A shared or bearer token then crosses the
  network in clear text.
- **Metrics are on unless the file says otherwise,** on port 9090 with no authentication.
- **The HTTP access URL is logged.** A failed access call logs reqwest's error, which holds the
  full URL, so a password or a query in it reaches the container log.
- **`enable_relay` defaults to true.** Deleting that line changes what the server does.

Each of these gives a relay anyone can use, or one that leaks a secret, and the server logs nothing
that says so. A leaked relay URL is then free bandwidth on the operator's bill.

## Decision

The image's entry point is a small program of ours, `sluice-relay-guard`, that checks the config and
then replaces itself with `sluice-relay`:

1. It requires `--config-path`, and the file must be a regular file. It is opened once, without
   waiting on a FIFO.
2. It parses the bytes with a schema of its own that mirrors `iroh-relay` 1.7.0's config, and
   refuses any key that schema does not know, at every level.
3. A closed config is an allowlist, an HTTP check, or shared tokens, and starts as it is.
4. Everyone, a denylist, or no `access` setting is open. It starts only with `--open`, and only when
   `[limits.client.rx]` sets `bytes_per_second`. `--open` with a closed config is refused, so the
   flag always means what it says.
5. It refuses the arguments that bypass the config, such as `--dev`.
6. `[tls] dangerous_http_only = true` is refused. A config with no `[tls]` needs `--behind-proxy`,
   and `--behind-proxy` with a `[tls]` table is refused.
7. `enable_metrics` must be written out. True and false both pass.
8. The HTTP access URL may hold no user, password, query or fragment. A secret goes in
   `bearer_token`, which is sent as a header and not logged.
9. `enable_relay = false` is refused, because the image carries traffic (ADR 0028).
10. **The relay reads a sealed copy of the bytes the guard checked.** The guard copies them into a
    `memfd` and seals it against writes, growth, shrinking and further seals. It puts that copy on
    descriptor 0, checks that `/proc/self/fd/0` has the copy's device and inode, and only then
    execs `sluice-relay --config-path=/proc/self/fd/0`. If any step fails, it exits 69 and starts
    nothing.
11. It names the `iroh-relay` version it was written for, and a check fails when the image builds a
    different one, so a new release cannot add a key the guard does not know.

Rejected:

- **Pass the open file as standard input with `--config-path=/dev/stdin`.** The link may not exist,
  which runs open, and an edit in place still reaches the relay.
- **Copy the checked bytes to a private file in `/tmp`.** It needs a writable `/tmp`, so it breaks a
  container run with `--read-only`. A `memfd` needs no writable folder.
- **Keep the file and state the window.** An empty file is the open default the guard exists to
  stop, so a window of a few milliseconds is still an open relay.
- **A ceiling on the open byte rate.** The operator already chose the number when they passed
  `--open`, and a ceiling would be a second number to argue about.

## Consequences

- **The image holds code of ours,** with tests and two fuzz targets, built from this repository
  with `--locked`.
- **Every `iroh-relay` upgrade needs the guard's schema reviewed** against the new release's config,
  which decision 11 enforces. `docker/guard/README.md` gives the steps.
- **An operator's typo stops the container** with a message that names the key, instead of opening
  the relay. A config that relied on a default needs one more line, `enable_metrics`, and an
  operator behind a proxy adds `--behind-proxy`. The shipped configs all have `[tls]`.
- `sluice-relay` reads exactly the bytes the guard checked. A rename, an edit in place and a
  truncating write cannot reach it.
- The guard needs `memfd_create` and its seals, in Linux since 3.17. A runtime whose seccomp profile
  blocks them gets exit 69, not an open relay. Elsewhere than Linux the guard stops after the check.
- Revisit if `iroh-relay` refuses unknown keys, has no open default, refuses an empty config and
  reads its config from a descriptor it is given: the guard can then shrink to the `--open` rule, or
  go.
