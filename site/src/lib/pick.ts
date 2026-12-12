// Turns what a person drops or picks into the entries a send takes: each file with its path inside
// what was shared. A dropped folder keeps its own name as the first part of every path, as the
// native `sluice send <folder>` does, so the receiver gets the folder and not its loose contents.

import type { Entry } from "./sluice";

/** Files from an `<input type="file">`, with or without `webkitdirectory`. */
export function fromInput(files: FileList): Entry[] {
  return [...files].map((file) => ({
    path: file.webkitRelativePath || file.name,
    file,
  }));
}

/** Files and folders from a drop. Folders are read through the entries API every browser has. */
export async function fromDrop(transfer: DataTransfer): Promise<Entry[]> {
  const roots = [...transfer.items]
    .filter((item) => item.kind === "file")
    .map((item) => item.webkitGetAsEntry())
    .filter((entry): entry is FileSystemEntry => entry !== null);
  if (roots.length === 0) return fromInput(transfer.files);
  const out: Entry[] = [];
  for (const root of roots) await walk(root, "", out);
  return out;
}

async function walk(entry: FileSystemEntry, parent: string, out: Entry[]): Promise<void> {
  const path = parent ? `${parent}/${entry.name}` : entry.name;
  if (entry.isFile) {
    const file = await new Promise<File>((resolve, reject) =>
      (entry as FileSystemFileEntry).file(resolve, reject),
    );
    out.push({ path, file });
    return;
  }
  const reader = (entry as FileSystemDirectoryEntry).createReader();
  // readEntries returns a batch at a time (100 in Chromium) and an empty batch at the end.
  for (;;) {
    const batch = await new Promise<FileSystemEntry[]>((resolve, reject) =>
      reader.readEntries(resolve, reject),
    );
    if (batch.length === 0) break;
    for (const child of batch) await walk(child, path, out);
  }
}

/** Two picks merged, a later file replacing an earlier one at the same path. */
export function merge(current: Entry[], added: Entry[]): Entry[] {
  const byPath = new Map(current.map((entry) => [entry.path, entry]));
  for (const entry of added) byPath.set(entry.path, entry);
  return [...byPath.values()].sort((a, b) => a.path.localeCompare(b.path));
}

/** The total size of the entries, in bytes. */
export function total(entries: Entry[]): number {
  return entries.reduce((sum, entry) => sum + entry.file.size, 0);
}
