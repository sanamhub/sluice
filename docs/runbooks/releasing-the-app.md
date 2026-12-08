# Releasing the desktop app

The app (`app/`) has its own version and its own tag, `app-v<version>`. The CLI keeps `v<version>`
and [releasing.md](releasing.md).

## Build the installers

1. Set the same version in `app/Cargo.toml` and `app/Packager.toml`, and merge that.
   `app/tests/packaging.rs` fails while they differ.
2. Tag the merge commit `app-v<version>` and push the tag. `app-release.yml` builds the app and the
   `sluice` command, packs both with cargo-packager 0.11.8, and attaches to a draft release, with a
   `SHA256SUMS`:
   - Windows: an NSIS `-setup.exe` that installs for the current user under
     `%LOCALAPPDATA%\Programs\Sluice`, unsigned.
   - macOS: one universal `.dmg`, signed ad hoc and not notarized.
   - Linux: an `.AppImage` and a `.deb`, built on Ubuntu 22.04.
3. Install each one on a clean machine, send a folder to the CLI and back, open a
   `https://sluicedrop.com/r#…` link and check the app opens with the ticket filled in.
4. Publish the draft with **Set as the latest release** off:
   `gh release edit app-v<version> --draft=false --latest=false`. The CLI's installers download
   from `releases/latest/download/`, so the latest release has to stay the CLI's `v<version>`; an app
   release marked latest would turn every install command on the site and in the README into a 404.

The release notes carry the "Made with Slint" badge, which the Slint Royalty-free license asks of a
desktop app, as `app/README.md` does.

## The stores

None of these is automated yet; each is a manual step after the release is published.

- **winget**: submit a manifest for `Sluice.SluiceApp` pointing at the `-setup.exe`, with
  `wingetcreate new <installer URL>`. The CLI's manifests come from `cargo xtask package`.
- **Microsoft Store**: upload the `-setup.exe` as an MSI/EXE app in Partner Center. The store signs
  what it lists, which removes the SmartScreen warning the unsigned installer shows.
- **Flathub**: not submitted yet. Flathub builds from source with vendored cargo sources
  (`flatpak-builder-tools`); the manifest and AppStream metadata are the next packaging task.

## What a beginner sees

- Windows shows SmartScreen's "Windows protected your PC" for the unsigned installer: More info,
  then Run anyway. The Store build has no warning.
- macOS refuses the first open of an app that is not notarized: System Settings, Privacy &
  Security, Open Anyway. The download page says so beside the button.
