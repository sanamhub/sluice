// The header's theme button. It flips to the theme the reader does not see now. A choice that
// differs from the system is remembered; a choice that matches the system clears the stored one,
// so the page follows the system again instead of pinning a theme by accident. public/theme.js
// applies the choice, and the hero scene follows the attribute it sets.
const KEY = "sluice-theme";
const systemLight = matchMedia("(prefers-color-scheme: light)");

function system(): "light" | "dark" {
  return systemLight.matches ? "light" : "dark";
}

function current(): "light" | "dark" {
  const set = document.documentElement.dataset.theme;
  return set === "light" || set === "dark" ? set : system();
}

const buttons = [
  ...document.querySelectorAll<HTMLButtonElement>("[data-theme-toggle]"),
];

function label() {
  const now = current();
  const next = now === "dark" ? "light" : "dark";
  for (const button of buttons) {
    button.setAttribute("aria-label", `Switch to the ${next} theme`);
    button.dataset.mode = now;
  }
}

for (const button of buttons) {
  button.hidden = false;
  button.addEventListener("click", () => {
    const next = current() === "dark" ? "light" : "dark";
    const stored = next === system() ? null : next;
    try {
      if (stored) localStorage.setItem(KEY, stored);
      else localStorage.removeItem(KEY);
    } catch {
      // A blocked store keeps the choice for this page only.
    }
    dispatchEvent(new CustomEvent("sluice-theme", { detail: stored }));
    label();
  });
}

label();
systemLight.addEventListener("change", label);
addEventListener("storage", (event) => {
  if (event.key === KEY || event.key === null) label();
});
