// How the daemon's page talks to the daemon (ADR 0036): the key it was handed in the URL fragment,
// one JSON call at a time, and the stream of events. The page never carries file bytes.

const API = '/api/v1'

/** The key from the fragment, kept for this tab only, and taken out of the address bar. */
function takeKey(): string | null {
  const fragment = new URLSearchParams(location.hash.slice(1))
  const given = fragment.get('key')
  if (given) {
    try {
      sessionStorage.setItem('sluice-key', given)
    } catch {
      // Storage is blocked: the key lives in memory until the tab closes.
    }
    history.replaceState(null, '', location.pathname + location.search)
    return given
  }
  try {
    return sessionStorage.getItem('sluice-key')
  } catch {
    return null
  }
}

export const KEY = takeKey()

export class DaemonError extends Error {}

async function call<T>(path: string, body?: unknown): Promise<T> {
  const init: RequestInit = {
    method: body === undefined ? 'GET' : 'POST',
    headers: { Authorization: `Bearer ${KEY}` },
  }
  if (body !== undefined) {
    init.headers = { ...init.headers, 'Content-Type': 'application/json' }
    init.body = JSON.stringify(body)
  }
  let res: Response
  try {
    res = await fetch(API + path, init)
  } catch {
    throw new DaemonError('The daemon is not answering. Start it with `sluice daemon --ui`.')
  }
  const data = await res.json().catch(() => ({}))
  if (!res.ok) throw new DaemonError(data.error || `The daemon refused the request (${res.status}).`)
  return data as T
}

export interface Entry {
  name: string
  kind: 'file' | 'folder' | 'link' | string
  size: number
}

export interface Offer {
  files: number
  folders: number
  bytes: number
  names: { text: string }[]
  more_names: number
  live: boolean
}

export interface Job {
  id: string
  kind: 'send' | 'receive' | string
  state: 'queued' | 'running' | 'done' | 'failed' | 'cancelled' | string
  bytes_total: number
  bytes_done: number
  receivers: number
}

export interface Sent {
  ticket: { text: string }
  link: string
  job_id: string
  bytes: number
  files: number
  qr_svg: string
}

/** One event of the daemon's stream: the job it belongs to, and one of these fields. */
export interface DaemonEvent {
  job_id: string
  started?: { kind: string; files: number; bytes: number }
  connected?: { path: 'direct' | 'relayed' }
  path_changed?: { path: 'direct' | 'relayed' }
  progress?: { bytes_done: number; bytes_total: number; bytes_per_second: number }
  retrying?: { attempt: number; reason: string }
  warning?: { message: string }
  done?: { state: string; message?: string }
  dropped?: { count: number }
}

export interface RootPath {
  root: string
  path: string
}

export const version = () => call<{ version: string }>('/version')
export const roots = () => call<{ roots: { name: string }[] }>('/roots')
export const entries = (root: string, path: string) =>
  call<{ entries: Entry[]; truncated: boolean }>('/entries', { root, path })
export const send = (paths: RootPath[]) => call<Sent>('/send', { paths })
export const inspect = (text: string) => call<Offer>('/inspect', { ticket: { text } })
export const receive = (text: string, root: string) =>
  call<{ job_id: string }>('/receive', { ticket: { text }, out: { root, path: '' } })
export const jobs = () => call<{ jobs: Job[] }>('/jobs')
export const cancel = (id: string) => call<unknown>(`/jobs/${encodeURIComponent(id)}/cancel`, {})

/**
 * Reads the event stream, one JSON object a line, and reconnects with a growing wait when it ends.
 * EventSource cannot send a header, so this reads it with fetch.
 */
export async function watch(
  onEvent: (event: DaemonEvent) => void,
  onState: (up: boolean) => void,
): Promise<never> {
  let wait = 500
  for (;;) {
    try {
      const res = await fetch(`${API}/events`, { headers: { Authorization: `Bearer ${KEY}` } })
      if (!res.ok || !res.body) throw new Error()
      onState(true)
      wait = 500
      const reader = res.body.pipeThrough(new TextDecoderStream()).getReader()
      let buffer = ''
      for (;;) {
        const { value, done } = await reader.read()
        if (done) break
        buffer += value
        let newline: number
        while ((newline = buffer.indexOf('\n')) >= 0) {
          const line = buffer.slice(0, newline).trim()
          buffer = buffer.slice(newline + 1)
          if (line) onEvent(JSON.parse(line))
        }
      }
    } catch {
      // Fall through to the wait and try again.
    }
    onState(false)
    await new Promise((resolve) => setTimeout(resolve, wait))
    wait = Math.min(wait * 2, 8000)
  }
}
