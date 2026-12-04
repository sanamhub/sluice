// The window's side of the engine: commands into the Rust process, and the transfer events back.

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

export interface Failure {
  kind: 'network' | 'verify' | 'storage' | 'policy' | 'cancelled' | 'bug'
  message: string
}

export interface Ready {
  id: number
  ticket: string
  qr: string
}

export interface Listed {
  path: string
  kind: 'file' | 'dir' | 'symlink'
  size: number
  mtime_ms: number
}

export interface Settings {
  relay: string
  inbox: string
  keep: number | null
}

/** An event of `sluice --json`. Only the fields the window reads are named. */
export interface EngineEvent {
  event: string
  name?: string
  bytes?: number
  total?: number
  files?: number
  path?: 'direct' | 'relayed'
  message?: string
  attempt?: number
  seconds?: number
}

export type Report =
  | { type: 'event'; id: number; event: EngineEvent }
  | { type: 'ended'; id: number; outcome: { outcome: 'sent' | 'received'; end?: string; path?: string; bytes?: number; files?: number } }
  | { type: 'failed'; id: number; kind: Failure['kind']; message: string }

export const send = (paths: string[]) => invoke<Ready>('send', { paths })
export const receive = (ticket: string, out?: string) =>
  invoke<number>('receive', { request: { ticket: ticket.trim(), out } })
export const inspect = (ticket: string) => invoke<Listed[]>('inspect', { ticket: ticket.trim() })
export const cancel = (id: number) => invoke<void>('cancel', { id })
export const getSettings = () => invoke<Settings>('get_settings')
export const setSettings = (settings: Settings) => invoke<void>('set_settings', { settings })

export function onTransfer(handle: (report: Report) => void) {
  return listen<Report>('transfer', (e) => handle(e.payload))
}

/** A failure from a command, whatever shape it arrived in. */
export function failure(error: unknown): Failure {
  if (error && typeof error === 'object' && 'message' in error) return error as Failure
  return { kind: 'bug', message: String(error) }
}

const units = ['bytes', 'KB', 'MB', 'GB', 'TB']
export function size(bytes: number): string {
  let value = bytes
  let unit = 0
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000
    unit += 1
  }
  return unit === 0 ? `${bytes} ${bytes === 1 ? 'byte' : 'bytes'}` : `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit]}`
}

/** Whether pasted text looks like a ticket, before the engine checks it properly. */
export const looksLikeTicket = (text: string) => /^sluice1[0-9a-z]{20,}$/i.test(text.trim())
