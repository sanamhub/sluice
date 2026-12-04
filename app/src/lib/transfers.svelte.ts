// Every transfer the window knows about, updated from the engine's events.

import { onArrival, onTransfer, type EngineEvent, type Report } from './api'

export type Phase = 'waiting' | 'moving' | 'done' | 'failed' | 'cancelled'

export interface Row {
  id: number
  direction: 'send' | 'receive'
  name: string
  bytes: number
  total: number
  phase: Phase
  route: 'direct' | 'relayed' | null
  note: string
  path: string | null
  startedAt: number
  seconds: number
}

export const rows = $state<Row[]>([])

export function track(
  id: number,
  direction: Row['direction'],
  name: string,
  total = 0,
  note?: string,
) {
  rows.unshift({
    id,
    direction,
    name,
    bytes: 0,
    total,
    phase: direction === 'send' ? 'waiting' : 'moving',
    route: null,
    note: note ?? (direction === 'send' ? 'Waiting for the receiver to connect' : 'Connecting to the sender'),
    path: null,
    startedAt: Date.now(),
    seconds: 0,
  })
}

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
  const row = rows.find((r) => r.id === report.id)
  if (!row) return
  row.seconds = (Date.now() - row.startedAt) / 1000
  if (report.type === 'event') {
    apply(row, report.event)
  } else if (report.type === 'ended') {
    row.phase = 'done'
    row.bytes = row.total
    row.path = report.outcome.path ?? null
    row.note =
      report.outcome.outcome === 'received'
        ? 'Received and verified'
        : report.outcome.end === 'expired'
          ? 'The ticket expired'
          : 'Sent'
  } else {
    row.phase = report.kind === 'cancelled' ? 'cancelled' : 'failed'
    row.note = report.kind === 'cancelled' ? 'Stopped' : report.message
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
