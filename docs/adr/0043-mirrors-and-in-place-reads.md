# 0043. A receive can fetch from mirrors, and a ticket can be read in place

**Status:** Proposed **Date:** 2026-12-05

## Context

Fetching from several providers at once and mounting a ticket need the same thing from the engine:
fetch a chosen byte range of a chosen blob, verify it, and keep it. The whole-transfer receive and
the one-file `--range` receive each use a single connection writing to a file, so neither does it.

A ticket names exactly one provider, and its text is fixed by SPEC section 4. Two senders of the
same file produce the same body: same root, size and format. Only the endpoint differs.

## Decision

1. **Mirrors.** `recv --mirror TICKET`, repeatable, names other providers of the same content. A
   mirror whose body is not identical to the main ticket's is refused before anything is fetched.
   - Blobs of 4 MiB or more are split into one stripe per connection, aligned to 16 KiB blocks.
     Each stripe is a verified range request, so a lying mirror fails verification like a lying
     sender.
   - A stripe a mirror fails to deliver is fetched again from the main provider. A verification
     failure is not retried: it is reported.
   - The size is proved on the main connection, and a retry after a dropped connection runs on the
     main provider alone.
   - A mirror sees range requests and no completion code, so a mirror should send with `--keep`.
2. **In-place reads.** `engine::Remote` opens a ticket, fetches and checks its manifest once, and
   reads any range of any file. It fetches only the blocks it does not already hold, into a private
   temporary store that `close` removes, and reconnects once if the connection drops.
3. **Mount.** `sluice mount TICKET DIR` shows the ticket as a read-only folder through FUSE on Linux,
   built on `Remote`. Folders the manifest only implies are made, nothing is writable,
   and the kernel may cache what it read, because the content cannot change. On Windows the folder
   is a Cloud Files sync root, the API OneDrive uses, which needs no driver: every entry is made at
   mount time as a read-only placeholder, Windows asks for the 4 KiB pages a read misses, and
   stopping removes the registration and the entries. WinFsp was the other choice; its Rust
   bindings are GPL-3.0, which this project cannot ship. On macOS the command says mount is not
   supported there; FSKit or macFUSE is the open choice.

Nothing in this changes the wire or the ticket.

## Consequences

- A receiver with several senders of the same content gets roughly their combined upload rate on
  large files, and never less than the main sender alone.
- Each mirror spends a place under ADR 0031 like any receiver.
- A mount fetches on demand, so a program that reads a whole file through it moves the same bytes
  as a receive, plus one request per read. Sequential readers get the kernel's readahead.
