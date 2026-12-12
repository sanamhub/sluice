// Registers the service worker that makes the send and receive screens an installable app: they
// open with no network once visited, and a phone can share files into the send screen. Only those
// pages register it; the landing page works the same without it.

export function register(): void {
  if (!("serviceWorker" in navigator)) return;
  window.addEventListener("load", () => {
    navigator.serviceWorker.register("/sw.js", { scope: "/" }).catch(() => undefined);
  });
}
