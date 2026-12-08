// One copy button. The button's own text shows the result, and a status region next to it, outside
// the button, says the same to a screen reader: a live region inside a button is not reliably read.
// A failed copy says so too, since the clipboard can be refused. The message clears after a moment
// so no stale "Copied" stays behind for a screen reader to find.

const SHOWN_FOR = 1800;
let lastMessage = "";

export function copyButton(
  button: HTMLButtonElement,
  text: string,
  done = "Copied",
) {
  const shown = button.querySelector<HTMLElement>(".copy-text");
  const status = button.nextElementSibling;
  if (!shown || !(status instanceof HTMLElement)) return;
  const rest = shown.textContent ?? "";
  let timer = 0;

  button.addEventListener("click", async () => {
    let message = done;
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      message = "Copy failed";
    }
    clearTimeout(timer);
    shown.textContent = message;
    // VoiceOver skips a message equal to the one before it; a no-break space makes it differ.
    const spoken = message === lastMessage ? `${message} ` : message;
    lastMessage = spoken;
    status.textContent = "";
    requestAnimationFrame(() => (status.textContent = spoken));
    timer = window.setTimeout(() => {
      shown.textContent = rest;
      status.textContent = "";
    }, SHOWN_FOR);
  });
}
