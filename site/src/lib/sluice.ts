// The browser build of Sluice, as the send and receive screens use it. The module is the same Rust
// engine the native build runs, compiled to wasm (crates/sluice-wasm), and served from /wasm/ next to
// the pages, so a tab talks to no server but the relay a ticket names. It is loaded on first use:
// the landing page never downloads it.

/** What a send reports as it goes. */
export interface SendProgress {
  phase: "hashing" | "waiting" | "sending" | "done";
  bytesDone: number;
  bytesTotal: number;
  receivers: number;
}

/** A send that has a ticket. The tab serves the files until one receiver has all of them. */
export interface SendSession {
  readonly ticket: string;
  /** The key exchange the first receiver agreed, `X25519MLKEM768`, once one has connected. */
  readonly keyExchange: string | undefined;
  done(): Promise<void>;
  close(): Promise<void>;
}

/** One file of a send: its path inside what is shared, with `/` between folders. */
export interface Entry {
  path: string;
  file: File;
}

/** What a ticket holds, read before any file byte is fetched. */
export interface Summary {
  files: number;
  bytesTotal: number;
  entries: { path: string; size: number }[];
}

/** Where one received file goes. Each window reaches it only after it is verified. */
export interface Writer {
  write(bytes: Uint8Array, offset: number): Promise<void> | void;
  close(): Promise<void> | void;
}

export interface ReceiveProgress {
  bytesDone: number;
  bytesTotal: number;
  file: string;
}

export interface Received {
  files: number;
  bytes: number;
  keyExchange: string;
}

interface Module {
  default(): Promise<unknown>;
  send(
    relayUrl: string,
    entries: Entry[],
    onProgress: (event: SendProgress) => void,
  ): Promise<SendSession>;
  receive(
    ticket: string,
    relayUrl: string | null,
    onStart: (summary: Summary) => Promise<boolean> | boolean,
    openFile: (entry: { path: string; size: number }) => Promise<Writer>,
    onProgress: (event: ReceiveProgress) => void,
    signal?: AbortSignal,
  ): Promise<Received>;
}

const MODULE_URL = "/wasm/sluice_wasm.js";
let loading: Promise<Module> | undefined;

/** The module, loaded and started once per page. */
export function engine(): Promise<Module> {
  loading ??= (async () => {
    const module = (await import(/* @vite-ignore */ MODULE_URL)) as Module;
    await module.default();
    return module;
  })();
  loading.catch(() => {
    loading = undefined;
  });
  return loading;
}

/** Whether this browser can run the engine at all: WebAssembly and WebSockets are the floor. */
export function supported(): boolean {
  return typeof WebAssembly === "object" && typeof WebSocket === "function";
}

/** A thrown value as the sentence a page shows. The module's errors are already written for that. */
export function message(error: unknown): string {
  if (error instanceof Error && error.message) return error.message;
  if (typeof error === "string" && error) return error;
  return "Something stopped the transfer. Try again, or use the app.";
}

const UNITS = ["bytes", "KB", "MB", "GB", "TB"];

/** A byte count in the units a person reads, base 1000 like the operating systems' file managers. */
export function size(bytes: number): string {
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < UNITS.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toFixed(digits)} ${UNITS[unit]}`;
}

/** A rate from bytes over milliseconds, or nothing until there is enough to say. */
export function rate(bytes: number, ms: number): string {
  if (ms < 1000 || bytes <= 0) return "";
  return `${size((bytes * 1000) / ms)}/s`;
}
