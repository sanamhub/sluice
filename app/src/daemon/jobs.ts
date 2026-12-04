// The daemon's jobs as rows of the shared transfer list.

import { count, size } from '../lib/format'
import { find, finish, rows, track, type Row } from '../lib/rows.svelte'
import { jobs, type DaemonEvent, type Job } from './api'

// A job this page did not start is known by its kind and its size alone, so its size is its name.
const PLACEHOLDER = '…'
const title = (kind: string, files?: number) =>
  kind === 'send' && files ? count(files, 'file', 'files') : PLACEHOLDER

/** Names a row by its size once the size is known, if nothing better named it. */
function named(row: Row) {
  if (row.name === PLACEHOLDER && row.total > 0) row.name = size(row.total)
}

function end(row: Row, state: string, message?: string) {
  if (state === 'done') finish(row, 'done', row.direction === 'send' ? 'Sent' : 'Received and verified')
  else if (state === 'cancelled') finish(row, 'cancelled', 'Stopped')
  else if (state === 'failed') finish(row, 'failed', message || 'It failed')
}

function rowFor(id: string, kind: string): Row {
  return find(id) ?? (track(id, kind === 'send' ? 'send' : 'receive', title(kind)), find(id)!)
}

/** Brings the list up to date with what the daemon says it is doing. */
export async function load() {
  const { jobs: list } = await jobs()
  for (const job of list as Job[]) {
    const row = rowFor(job.id, job.kind)
    row.total = Number(job.bytes_total) || row.total
    row.bytes = Number(job.bytes_done) || row.bytes
    if (job.state === 'running' && row.bytes > 0) row.phase = 'moving'
    named(row)
    end(row, job.state)
  }
  // Newest first, as the app shows them; the daemon lists them oldest first.
  rows.sort((a, b) => b.startedAt - a.startedAt)
}

export function apply(event: DaemonEvent) {
  if (event.dropped) {
    void load().catch(() => {})
    return
  }
  const row = rowFor(event.job_id, event.started?.kind ?? 'receive')
  row.seconds = (Date.now() - row.startedAt) / 1000
  if (event.started) {
    row.total = Number(event.started.bytes) || row.total
    if (row.direction === 'send' && event.started.files) {
      row.name = title('send', Number(event.started.files))
    }
  }
  named(row)
  const path = event.connected?.path ?? event.path_changed?.path
  if (path) {
    row.route = path
    row.note = row.direction === 'send' ? 'Sending' : 'Receiving'
  }
  if (event.progress) {
    row.phase = 'moving'
    row.bytes = Number(event.progress.bytes_done)
    row.total = Number(event.progress.bytes_total) || row.total
    row.rate = Number(event.progress.bytes_per_second) || 0
  }
  if (event.retrying) row.note = 'The connection dropped; trying again'
  if (event.warning) row.note = event.warning.message
  if (event.done) end(row, event.done.state || 'done', event.done.message)
}
