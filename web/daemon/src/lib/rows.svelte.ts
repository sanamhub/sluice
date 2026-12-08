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
  /** Starts the same transfer again, when it can be: a receive keeps its ticket for this. */
  retry?: () => Promise<void>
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

/** Gives a row a way to start again. The new attempt is a new row in the old one's place. */
export function retryable(id: string | number, again: () => Promise<string | number>) {
  const row = find(id)
  if (!row) return
  row.retry = async () => {
    const at = rows.findIndex((r) => r.id === String(id))
    const next = await again()
    const fresh = rows.findIndex((r) => r.id === String(next))
    if (at >= 0 && fresh >= 0) {
      const [moved] = rows.splice(fresh, 1)
      rows.splice(at, 1, moved)
    }
  }
}

/** Ends a row once, and says so. */
export function finish(row: Row, phase: Exclude<Phase, 'waiting' | 'moving'>, note: string) {
  if (row.phase === phase) return
  row.phase = phase
  row.seconds = (Date.now() - row.startedAt) / 1000
  if (phase === 'done') row.bytes = row.total || row.bytes
  row.note = note
  say(`${row.direction === 'send' ? 'Sending' : 'Receiving'} ${row.name}: ${note}`)
}
