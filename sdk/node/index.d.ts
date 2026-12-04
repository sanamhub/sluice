/** How a client reaches peers. */
export interface Config {
  /** The Sluice home that holds send stores; the CLI's when absent. */
  home?: string
  /** A relay URL, such as a self-hosted `sluice-relay`. */
  relay?: string
  /** Use the public relays run by n0. */
  n0Relays?: boolean
}
/** How a send serves its ticket. */
export interface SendOptions {
  /** Absent stops after one download; 0 serves until cancelled; n serves n receivers. */
  keep?: number
  /** Seconds until the ticket expires. */
  expiresIn?: number
}
/** How a receive writes. */
export interface ReceiveOptions {
  force?: boolean
  include?: string[]
  /** Tickets of other senders of the same content, fetched from at once. */
  mirrors?: string[]
}
/** One entry a ticket offers. */
export interface Entry {
  path: string
  kind: 'file' | 'dir' | 'symlink'
  size: number
  mtimeMs: number
}
/** A send or a receive running in the background. */
export declare class Transfer {
  /** The ticket of a send; null for a receive. */
  ticket(): string | null
  /** The next event as a JSON string (the events of `sluice --json`), or null once ended. */
  nextEvent(): Promise<string | null>
  /** Resolves with the outcome as a JSON string. Rejects with an Error whose message is `{"kind","message"}` JSON. */
  wait(): Promise<string>
  cancel(): void
}
export declare class Sluice {
  constructor(config?: Config)
  send(paths: string[], options?: SendOptions): Promise<Transfer>
  receive(ticket: string, out: string, options?: ReceiveOptions): Transfer
  inspect(ticket: string): Promise<Entry[]>
}
export declare function version(): string
