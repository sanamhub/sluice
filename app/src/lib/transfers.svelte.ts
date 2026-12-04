// The app's transfers, fed by the engine in this process.

import { onArrival, onTransfer, type EngineEvent, type Report } from './api'
import { find, finish, track, type Row } from './rows.svelte'

export { rows, track } from './rows.svelte'

function apply(row: Row, event: EngineEvent) {
  switch (event.event) {
    case 'started':
      if (event.name) row.name = event.name
      if (event.bytes) row.total = event.bytes
      break
    case 'planned':
      if (event.bytes) row.total = event.bytes
      break
    case 'connected':
    case 'path_changed':
      row.route = event.path ?? null
      if (row.direction === 'receive') row.note = 'Receiving'
      break
    case 'receiver_started':
      row.phase = 'moving'
      row.note = 'Sending'
      break
    case 'progress':
      row.phase = 'moving'
      row.bytes = event.bytes ?? row.bytes
      row.total = event.total ?? row.total
      break
    case 'retrying':
      row.note = `The connection dropped; trying again in ${event.seconds ?? 0} s`
      break
    case 'warning':
      row.note = event.message ?? row.note
      break
    case 'done':
      row.bytes = row.total || (event.bytes ?? row.bytes)
      break
  }
}

function handle(report: Report) {
  const row = find(report.id)
  if (!row) return
  row.seconds = (Date.now() - row.startedAt) / 1000
  if (report.type === 'event') {
    apply(row, report.event)
  } else if (report.type === 'ended') {
    row.path = report.outcome.path ?? null
    finish(
      row,
      'done',
      report.outcome.outcome === 'received'
        ? 'Received and verified'
        : report.outcome.end === 'expired'
          ? 'The ticket expired'
          : 'Sent',
    )
  } else if (report.kind === 'cancelled') {
    finish(row, 'cancelled', 'Stopped')
  } else {
    finish(row, 'failed', report.message)
  }
}

let started = false
export function listenOnce() {
  if (started) return
  started = true
  void onTransfer(handle)
  void onArrival((arrival) =>
    track(arrival.id, 'receive', `${arrival.name} from ${arrival.from}`, arrival.size, `${arrival.from} is sending`),
  )
}
