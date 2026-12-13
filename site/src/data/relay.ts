// The relay a send from a tab goes through (ADR 0040, point 3). A tab never connects directly, so a
// send needs a relay that admits visitors: the project's relay image in `open` mode, with a cap per
// visitor. Its URL is set when the site is built (`PUBLIC_SLUICE_RELAY`), so moving the relay is one
// setting and no code. A receive needs none of this: it goes through the relay its ticket names.

/** The website's relay, or undefined when the build names none. */
export const WEB_RELAY: string | undefined = import.meta.env.PUBLIC_SLUICE_RELAY || undefined;

/**
 * The most one send from a tab carries: 1 GiB, because the tab holds the files in memory while it
 * serves them (crates/sluice-wasm). The website's relay allows 2 GiB per visitor per hour on top.
 */
export const TAB_SEND_CAP_BYTES = 2 ** 30;

/**
 * The relay for this page: the website's, or, on a page served from this computer, the one a test
 * names with `?relay=`. Only a loopback page takes the override, so a link cannot point a visitor's
 * send at a relay of someone else's choosing.
 */
export function relayForPage(location: Location): string | undefined {
  const local = ["localhost", "127.0.0.1", "[::1]"].includes(location.hostname);
  const asked = new URLSearchParams(location.search).get("relay");
  if (local && asked) return asked;
  return WEB_RELAY;
}
