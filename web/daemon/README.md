# The daemon's page

The page `sluice daemon --ui` serves on a loopback port ([ADR 0036](../../docs/adr/0036-a-browser-page-drives-the-local-daemon.md)):
send from the folders the daemon was given, receive a ticket, and watch the transfers. It is Svelte,
built by Vite into `crates/sluice-cli/ui/`, and committed there so the CLI builds without Bun.

```sh
bun install --frozen-lockfile
bun run check
bun run build        # writes crates/sluice-cli/ui/
bun run screenshots  # light and dark, two widths, into screenshots/
```

CI rebuilds the page and fails if the committed files differ from the source.
