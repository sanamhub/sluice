// The service worker of the send and receive screens (the PWA). It does three things and no more:
//
// 1. Keeps the two screens, their scripts and the engine (/wasm/) in a cache, so they open with no
//    network once visited. A page is fetched from the network first and the cache is the fallback,
//    so a deploy reaches a visitor on their next load; hashed assets under /_astro/ never change and
//    come from the cache first.
// 2. Receives files shared to the installed app (the Web Share Target API in manifest.webmanifest):
//    the POST to /send/?share is read here, each file is kept in the `sluice-share` cache, and the
//    send screen opens with `?shared` and takes them out.
// 3. Nothing else: it never sees a ticket (a fragment is not part of a request), never touches a
//    transfer, and sends nothing anywhere.

const VERSION = "v1";
const SHELL = `sluice-shell-${VERSION}`;
const SHARE = "sluice-share";
const PRECACHE = ["/send/", "/r/", "/manifest.webmanifest", "/wasm/sluice_wasm.js", "/wasm/sluice_wasm_bg.wasm"];

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches
      .open(SHELL)
      .then((cache) => cache.addAll(PRECACHE))
      .catch(() => undefined)
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((names) =>
        Promise.all(
          names
            .filter((name) => name.startsWith("sluice-shell-") && name !== SHELL)
            .map((name) => caches.delete(name)),
        ),
      )
      .then(() => self.clients.claim()),
  );
});

self.addEventListener("fetch", (event) => {
  const request = event.request;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;

  if (request.method === "POST" && url.pathname === "/send/" && url.searchParams.has("share")) {
    event.respondWith(share(request));
    return;
  }
  if (request.method !== "GET") return;

  if (url.pathname.startsWith("/_astro/")) {
    event.respondWith(cacheFirst(request));
  } else if (request.mode === "navigate" || url.pathname.startsWith("/wasm/")) {
    event.respondWith(networkFirst(request));
  }
});

async function share(request) {
  const form = await request.formData();
  const cache = await caches.open(SHARE);
  let index = 0;
  for (const file of form.getAll("files")) {
    if (!(file instanceof File)) continue;
    const headers = { "content-type": file.type || "application/octet-stream", "x-sluice-name": encodeURIComponent(file.name) };
    await cache.put(`/shared/${Date.now()}-${index}`, new Response(file, { headers }));
    index += 1;
  }
  return Response.redirect("/send/?shared", 303);
}

async function cacheFirst(request) {
  const cached = await caches.match(request);
  if (cached) return cached;
  const response = await fetch(request);
  if (response.ok) (await caches.open(SHELL)).put(request, response.clone());
  return response;
}

async function networkFirst(request) {
  try {
    const response = await fetch(request);
    if (response.ok && shellPath(new URL(request.url).pathname)) {
      (await caches.open(SHELL)).put(request, response.clone());
    }
    return response;
  } catch (error) {
    const cached = await caches.match(request, { ignoreSearch: true });
    if (cached) return cached;
    throw error;
  }
}

function shellPath(pathname) {
  return pathname === "/send/" || pathname === "/r/" || pathname.startsWith("/wasm/");
}
