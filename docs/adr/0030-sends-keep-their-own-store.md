# 0030. Each send keeps its copies in a store of its own, and only the live stores collect

**Status:** Accepted **Date:** 2026-12-05 **Approved by:** @sanamhub

## Context

`iroh-blobs` keeps a blob on disk only while a name holds it: a tag, a temporary tag, or a tag a
batch holds, and only if the store runs its collector. A store opened without one deletes nothing,
so its tags mean nothing. A named tag, which `add_slice(..).await` creates, is permanent.

A send imports a regular file where it lives and copies nothing of it (ADR 0006). It still has to
copy some bytes: standard input, the packs of small files, the manifest and the hash sequence, and
the segments of a live stream. A machine that sends many folders accumulates those copies wherever
they are written, unless something removes them.

The stores have different needs:

- **Live stores.** A two-hour live stream must not use two hours of disk for a file that is one hour
  long, on either side. Their blobs are written once and are throwaway, so a collector with a tag
  per blob in use bounds them.
- **A resume store** must outlive the command. A run that keeps its store after a network or storage
  failure drops every tag before it exits, because a tag cannot outlive the process. Between two
  runs there is no tag at all: the bytes are held by the folder and its marker, which is the record
  a later run trusts. A collector there can only lose work.
- **The range, standard output and manifest stores** live in private folders removed when the
  command ends. A collector there buys nothing and adds two ways to fail: a fetch whose tag is
  dropped a moment too soon, and a sweep between a pack arriving and being copied out.

A store that is dropped instead of closed, because its command returned early or was cancelled,
keeps its actor and its database open, and a resume in the same process then waits on a folder that
nothing will release.

## Decision

1. **Every send opens its store in a private folder of its own** under the home's temporary area,
   made the way the home's folders are made: mode 0700 on Unix and the home's private access list on
   Windows. This covers a static send, standard input, the packs and manifests, and a live send.
   Regular files are still imported by reference where they are. No send opens a store shared with
   another, and the home has no `blobs` folder: a leftover one is removed the first time a send
   runs, since it holds nothing a user can name.
2. **The send's folder is removed** after the provider has stopped and the store is closed, on every
   way out the command can await: success, failure, expiry and Ctrl-C. A folder a killed send left
   is removed by the sweep of temporary folders the next command runs. Folder and store go together,
   in that order, so a folder is never removed under a database that is still open. Two sends in one
   home never remove each other's: each folder has its own name and a lock that says a running
   command holds it.
3. **Two stores run the collector:** the live send store and the live receive store. Every other
   store opens without it and keeps every blob until the store is done or discarded: the static send
   store, the static receive store and the resume store it becomes, the range store, the standard
   output store, and the manifest store.
4. The one function that opens a store takes the choice as an argument, `Collector::On` or
   `Collector::Off`, so a new store cannot be opened without saying whether its blobs may be freed.
5. The collector's interval is 10 seconds: a few segments at the rates a live stream is sealed at,
   and far longer than a reader needs to have a queued request answered. A unit test sweeps sooner.
6. On the two live stores each blob is held by a temporary tag until it is no longer needed:

   | Where | Blob | Held by | Until |
   |---|---|---|---|
   | live send | each sealed segment | a temporary tag in the send | the send stops serving it, which is after the close is signed and the provider's wait ends |
   | live receive | each segment | a temporary tag made before its fetch | the segment is written to the output file |

   The live sender holds every segment until it stops rather than until the segment is written,
   because a reader may ask for any sealed segment while the send is serving, and a reader slower
   than the sender is not a reason to lose one.
7. **No blob is held by a named tag.** Every place that adds bytes uses `temp_tag()`, which creates
   no permanent name.
8. **Every store is closed on every way out of the command that opened it.** A `Store` closes itself
   where the command can await it, and one a cancelled command could not close is handed to the
   next command in the process, which closes it before it opens its own. The store a send serves
   from is closed by the router shutdown, which closes the blob protocol.

## Consequences

- A home's disk use after a send is what it was before the send, whatever the send copied.
- A live receive keeps about one interval of segments beside the file it is writing, however long
  the stream runs, and a killed live receive leaves at most that much in a temporary folder the
  sweep removes.
- A live send keeps a copy of everything it sealed while it serves, because it holds every segment
  until it stops. Its folder bounds it: the folder goes when the send ends, and the collector frees
  segments only once the send has released them.
- A reader more than 10 seconds behind a live sender's stop may find a segment already collected.
  Serving it would need a longer interval or a tag handed to the reader, and neither is worth it at
  these sizes.
- A receive that was interrupted can be resumed in the same process: its store's database is free by
  the time the second run asks for it. A resume store that is never resumed keeps its bytes until
  the sweep of temporary folders or the user removes it.
- A send that is killed, or a publish that is cancelled, may leave its folder. The sweep removes it
  after a day, and no other command reads it.
- A store is opened and closed per send, which costs one temporary folder and one database. Cold
  start of a command that does not send is unchanged.
- A store a cancelled command left behind keeps one actor alive until the process opens another
  store or exits. That costs a thread and an open database, not disk.
- A store whose collector fails logs and stops collecting, which costs space but not correctness.
