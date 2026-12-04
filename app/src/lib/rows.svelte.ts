// The transfers a window shows, whichever engine feeds them: the app's own, or a daemon's.

export type Phase = 'waiting' | 'moving' | 'done' | 'failed' | 'cancelled'

export interface Row {
  id: string
  direction: 'send' | 'receive'
  name: string
  bytes: number
  total: number
  phase: Phase
  route: 'direct' | 'relayed' | null
  /** Bytes a second, when the engine says. */
  rate: number
  note: string
  /** Where a finished receive landed, for Show in folder. */
  path: string | null
  startedAt: number
  seconds: number
}

export const rows = $state<Row[]>([])

/** The last sentence for a screen reader: a transfer's start and end, never its progress. */
export const spoken = $state({ text: '' })

export function say(text: string) {
  spoken.text = ''
  requestAnimationFrame(() => (spoken.text = text))
}

export function track(
  id: string | number,
  direction: Row['direction'],
  name: string,
  total = 0,
  note?: string,
) {
  rows.unshift({
    id: String(id),
    direction,
    name,
    bytes: 0,
    total,
    phase: direction === 'send' ? 'waiting' : 'moving',
    route: null,
    rate: 0,
    note: note ?? (direction === 'send' ? 'Waiting for the receiver to connect' : 'Connecting to the sender'),
    path: null,
    startedAt: Date.now(),
    seconds: 0,
  })
}

export const find = (id: string | number) => rows.find((r) => r.id === String(id))

/** Ends a row once, and says so. */
export function finish(row: Row, phase: Exclude<Phase, 'waiting' | 'moving'>, note: string) {
  if (row.phase === phase) return
  row.phase = phase
  row.seconds = (Date.now() - row.startedAt) / 1000
  if (phase === 'done') row.bytes = row.total || row.bytes
  row.note = note
  say(`${row.direction === 'send' ? 'Sending' : 'Receiving'} ${row.name}: ${note}`)
}
