// Files shared to the installed app from another app on a phone. The service worker receives the
// share as a POST (the Web Share Target API), keeps each file in a cache of its own, and opens the
// send screen with `?shared`. This takes them out of that cache, once.

import type { Entry } from "./sluice";

export const SHARE_CACHE = "sluice-share";

export async function takeShared(): Promise<Entry[]> {
  if (!("caches" in globalThis)) return [];
  const cache = await caches.open(SHARE_CACHE);
  const requests = await cache.keys();
  const out: Entry[] = [];
  for (const request of requests) {
    const response = await cache.match(request);
    if (!response) continue;
    const name = decodeURIComponent(response.headers.get("x-sluice-name") ?? "shared file");
    const blob = await response.blob();
    out.push({ path: name, file: new File([blob], name, { type: blob.type }) });
    await cache.delete(request);
  }
  return out;
}
