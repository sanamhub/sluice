// Runs before the first paint, from the head, so a chosen theme never flashes the other one.
// Nothing is set when nothing was chosen: the stylesheet then follows the system. The theme-color
// tags follow the choice too, so the browser's own bar matches the page.
//
// The header button sends a "sluice-theme" event with the new choice, or null to follow the system
// again; a choice made in another tab arrives as a storage event.
{
  const KEY = "sluice-theme";

  const apply = (theme) => {
    const chosen = theme === "light" || theme === "dark" ? theme : null;
    const root = document.documentElement;
    if (chosen) root.dataset.theme = chosen;
    else delete root.dataset.theme;
    for (const meta of document.querySelectorAll(
      'meta[name="theme-color"][data-scheme]',
    )) {
      const scheme = meta.dataset.scheme;
      meta.media = chosen
        ? scheme === chosen
          ? "all"
          : "not all"
        : `(prefers-color-scheme: ${scheme})`;
    }
  };

  try {
    apply(localStorage.getItem(KEY));
  } catch {
    // Storage can be blocked; the system theme is the answer then.
  }
  addEventListener("storage", (event) => {
    if (event.key === KEY || event.key === null) apply(event.newValue);
  });
  addEventListener("sluice-theme", (event) => apply(event.detail));
}
