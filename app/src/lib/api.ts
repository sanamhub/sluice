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
  /** The receive page with the ticket in its fragment, which a browser never sends anywhere. */
  link: string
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
  invoke<number>('receive', { request: { ticket: ticketIn(ticket), out } })
export const inspect = (ticket: string) => invoke<Listed[]>('inspect', { ticket: ticketIn(ticket) })
export const cancel = (id: number) => invoke<void>('cancel', { id })
export const getSettings = () => invoke<Settings>('get_settings')
export const setSettings = (settings: Settings) => invoke<void>('set_settings', { settings })

export interface Assistants {
  /** `sluice mcp --root <folder>` with the app's own sluice command, or null without one. */
  command: string | null
  claude_code: string | null
  claude_desktop: boolean
}

export const assistants = () => invoke<Assistants>('assistants')
export const addToClaudeDesktop = () => invoke<string>('add_to_claude_desktop')
export const takeOpenedTicket = () => invoke<string | null>('take_opened_ticket')
export const onOpenTicket = (handle: (ticket: string) => void) =>
  listen<string>('open-ticket', (e) => handle(e.payload))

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

/** The ticket in pasted text: the text itself, or the part after `#` of a shared link. */
export const ticketIn = (text: string) => {
  const trimmed = text.trim()
  const at = trimmed.indexOf('#')
  return at >= 0 ? trimmed.slice(at + 1) : trimmed
}

/** Whether pasted text holds a ticket, before the engine checks it properly. */
export const looksLikeTicket = (text: string) => /^sluice1[0-9a-z]{20,}$/i.test(ticketIn(text))

/** A device that may send into this app's inbox. */
export interface Trusted {
  id: string
  label: string
  paired_ms: number
}

/** A computer this app sends to without a ticket. */
export interface Target {
  id: string
  name: string
  paired_ms: number
}

export interface Overview {
  trusted: Trusted[]
  targets: Target[]
  /** Whether the app answers its devices now, which keeps it in the tray when closed. */
  listening: boolean
}

export interface Invitation {
  ticket: string
  qr: string
  expires_ms: number
}

/** A delivery from a paired device that started landing in the inbox. */
export interface Arrival {
  id: number
  from: string
  name: string
  size: number
}

export const devices = () => invoke<Overview>('devices')
export const inviteDevice = (label?: string) => invoke<Invitation>('invite_device', { label: label || null })
export const joinDevice = (ticket: string, name?: string) =>
  invoke<string>('join_device', { ticket: ticket.trim(), name: name || null })
export const forgetTrusted = (id: string) => invoke<void>('forget_trusted', { id })
export const renameTrusted = (id: string, label: string) => invoke<void>('rename_trusted', { id, label })
export const forgetTarget = (id: string) => invoke<void>('forget_target', { id })
export const deliver = (paths: string[], device: string) => invoke<number>('deliver', { paths, device })
export const onArrival = (handle: (arrival: Arrival) => void) =>
  listen<Arrival>('delivery', (e) => handle(e.payload))
