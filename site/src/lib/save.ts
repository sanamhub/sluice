// Where a receive in a tab writes. Each window arrives verified, at its offset, and is written
// straight through, so a tab holds one window of a file at a time where the browser allows it.
//
// - A folder the person picks (`showDirectoryPicker`, Chromium): files land on disk under their
//   own paths, as the app would write them.
// - The browser's private storage (OPFS) otherwise: files are written there, then offered for saving
//   one by one, and removed when the page is closed or the next receive starts.
// - Memory as the last resort, for a receive small enough to hold.

import type { Writer } from "./sluice";

export interface Target {
  /** How the person will get the files, for the page to say. */
  readonly kind: "folder" | "private" | "memory";
  open(path: string, size: number): Promise<Writer>;
  /** The files to offer for saving once all have arrived, for the private and memory kinds. */
  saved(): Promise<{ path: string; url: string }[]>;
}

/** The largest receive kept in memory when the browser has no file storage for the page. */
export const MEMORY_LIMIT = 512_000_000;

type DirectoryPicker = (options?: { mode?: "readwrite"; id?: string }) => Promise<FileSystemDirectoryHandle>;

export function canPickFolder(): boolean {
  return typeof (globalThis as { showDirectoryPicker?: DirectoryPicker }).showDirectoryPicker === "function";
}

/** A folder the person picks. Must be called from a click: browsers require a gesture. */
export async function pickFolder(): Promise<Target> {
  const picker = (globalThis as unknown as { showDirectoryPicker: DirectoryPicker }).showDirectoryPicker;
  const root = await picker({ mode: "readwrite", id: "sluice-receive" });
  return handles("folder", root, async () => []);
}

/** The browser's private storage, if it can write there, else memory, if the receive fits. */
export async function privateOrMemory(totalBytes: number): Promise<Target> {
  const storage = navigator.storage as StorageManager & { getDirectory?: () => Promise<FileSystemDirectoryHandle> };
  if (storage?.getDirectory) {
    try {
      const top = await storage.getDirectory();
      await top.removeEntry("received", { recursive: true }).catch(() => undefined);
      const root = await top.getDirectoryHandle("received", { create: true });
      const probe = await root.getFileHandle(".probe", { create: true });
      if ("createWritable" in probe) {
        await root.removeEntry(".probe");
        const written: { path: string; handle: FileSystemFileHandle }[] = [];
        return handles("private", root, async () =>
          Promise.all(
            written.map(async ({ path, handle }) => ({ path, url: URL.createObjectURL(await handle.getFile()) })),
          ),
          written,
        );
      }
    } catch {
      // Fall through to memory: private browsing in some browsers refuses storage.
    }
  }
  if (totalBytes > MEMORY_LIMIT) {
    throw new Error(
      "This browser cannot write a receive this large to disk. Chrome or Edge can, and so can the app.",
    );
  }
  return memory();
}

function handles(
  kind: "folder" | "private",
  root: FileSystemDirectoryHandle,
  saved: () => Promise<{ path: string; url: string }[]>,
  record?: { path: string; handle: FileSystemFileHandle }[],
): Target {
  return {
    kind,
    saved,
    async open(path, _size) {
      const parts = path.split("/");
      const name = parts.pop() ?? path;
      let dir = root;
      for (const part of parts) dir = await dir.getDirectoryHandle(part, { create: true });
      const handle = await dir.getFileHandle(name, { create: true });
      record?.push({ path, handle });
      const stream = await handle.createWritable({ keepExistingData: false });
      return {
        write: (bytes, offset) => stream.write({ type: "write", position: offset, data: bytes as Uint8Array<ArrayBuffer> }),
        close: () => stream.close(),
      };
    },
  };
}

function memory(): Target {
  const files: { path: string; parts: Uint8Array[]; size: number }[] = [];
  return {
    kind: "memory",
    async open(path, size) {
      const file = { path, parts: [] as Uint8Array[], size };
      files.push(file);
      return {
        // Windows arrive in order, so a file is its windows joined.
        write: (bytes) => {
          file.parts.push(bytes.slice());
        },
        close: () => undefined,
      };
    },
    async saved() {
      return files.map(({ path, parts }) => ({
        path,
        url: URL.createObjectURL(new Blob(parts as BlobPart[])),
      }));
    },
  };
}
