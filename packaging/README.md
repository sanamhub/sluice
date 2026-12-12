# The package files a release needs

`expected/` holds what `cargo xtask package 1.2.3` writes with made-up checksums: the Homebrew
formula, the Scoop manifest, the three winget manifests and the AUR `PKGBUILD`, one folder per
registry. They are the generator's test — a template change shows up as a diff here — and are not
files to publish.

[`docs/runbooks/packaging.md`](../docs/runbooks/packaging.md) says how a maintainer writes the real
ones from a release and publishes each one.

## The desktop app's store files

`app/` ships to three stores, and `packaging/app/` holds the templates for each. They are filled
from a release by `packaging/app/render.sh`, which `app-release.yml` runs after the installers
build. The `store-manifests` artifact of that run holds `winget/` and `flatpak/` (with its
`cargo-sources.json`), and the `msix` artifact holds the unsigned Store package. Nothing here
submits anything: each store takes the files from the owner's account.

`packaging/expected/app/` is what the templates give for made-up values. The `store-packaging`
workflow compares it with a fresh render on every change to `packaging/app/`, validates the winget
manifests with `winget validate`, packs an MSIX with `makeappx`, and lints and builds the Flatpak
with `flatpak-builder-lint`. Do not publish anything from `expected/`, and do not edit a generated
file: change the template and the expected file in the same commit.

### Flathub

The app id is `io.github.sanamhub.Sluice`, which Flathub accepts without a domain check because the
repository owner is `sanamhub`. The manifest builds from the `app-v<version>` tag with every crate
vendored, on the Freedesktop 26.08 runtime and its `rust-stable` extension. It builds and installs both
`sluice-app` and the `sluice` command beside it, which the app runs for AI assistants, so
`cargo-sources.json` holds the crates of `app/Cargo.lock` and `Cargo.lock` (`jq` is needed to join them).

The sandbox changes two things in the app. Its window uses the app id as its window class. Its
Settings, AI assistants, shows `flatpak run --command=sluice io.github.sanamhub.Sluice mcp --root ...`
as the command to copy, because `/app/bin/sluice` exists only inside the sandbox, and hides **Add to
Claude Desktop**: the sandbox's config folder is `~/.var/app/io.github.sanamhub.Sluice/config`, not the
`~/.config/Claude/claude_desktop_config.json` that Claude Desktop reads, and a grant on that file
would still point Claude at a path it cannot run. A Flatpak user adds the copied command to Claude
Desktop by hand. A received-files folder outside `~/Downloads/Sluice` is not visible to the sandbox
unless the user grants it with Flatpak Permissions.

1. Publish the app release, then download the `store-manifests` artifact of its `app-release` run.
   Its `flatpak/` folder holds the manifest, the metainfo, the `.desktop` file and
   `cargo-sources.json`.
2. Fork `flathub/flathub`, create a branch from `new-pr` named `add-io.github.sanamhub.Sluice`, and
   copy the folder's four files into the root of the branch.
3. Open a pull request against the `new-pr` branch of `flathub/flathub`, following
   [the submission guide](https://docs.flathub.org/docs/for-app-authors/submission). The pull
   request needs its checklist ticked and a note that the author is the submitter. Flathub's bots
   build and lint it, and a reviewer answers on the pull request.
4. Once it is accepted, Flathub creates `flathub/io.github.sanamhub.Sluice`, and the owner accepts
   the invitation to it. After that, a new release is a pull request there with the new tag, commit
   and `cargo-sources.json`.

### winget

The package is `sanamhub.SluiceApp`, apart from the CLI's `sanamhub.sluice`. The installer is the
NSIS `-setup.exe`: `Scope: user`, silent with `/S`, upgrades by running the new installer.

1. Download the `store-manifests` artifact. Its `winget/` folder holds the three manifests.
2. Check them: `winget validate --manifest winget`, then on a Windows machine
   `winget install --manifest winget` and `winget uninstall Sluice`.
3. Fork `microsoft/winget-pkgs`, copy the three files to
   `manifests/s/sanamhub/SluiceApp/<version>/`, and open a pull request. The author signs
   Microsoft's CLA on the first one. The validation pipeline installs the package on Windows and
   scans it; the unsigned installer can draw a SmartScreen or antivirus finding that a reviewer
   resolves on the pull request.
4. For later releases, `wingetcreate update sanamhub.SluiceApp --version <version> --urls
   <installer URL> --submit` writes the next version's manifests from this one.

### Microsoft Store

The package is an unsigned MSIX of the release build: `sluice-app.exe`, the `sluice` command beside
it, the logos from `app/icons/` and `packaging/app/msix/AppxManifest.xml.in`. The Store signs it
when it is submitted, which is what removes the SmartScreen warning.

1. In [Partner Center](https://partner.microsoft.com/dashboard), reserve the name Sluice under
   Apps and games, then open the app's **Product management**, **Product identity**.
2. Copy three values into the repository's variables (Settings, Secrets and variables, Actions,
   Variables). They are identifiers, not secrets.

   | Variable | Product identity field |
   | --- | --- |
   | `MSIX_IDENTITY_NAME` | Package/Identity/Name |
   | `MSIX_PUBLISHER` | Package/Identity/Publisher, the whole `CN=...` string |
   | `MSIX_PUBLISHER_DISPLAY_NAME` | Package/Properties/PublisherDisplayName |

   A tag build of `app-release` fails while the first two are empty; a run on a branch packs a
   package with placeholder values, which Partner Center rejects.
3. Run `app-release` for the tag (or tag a release) and download the `msix` artifact.
4. In Partner Center, start a submission, upload `sluice-app_<version>_x64.msix` under Packages,
   and fill the listing: the description from `app/README.md`, the screenshots in
   `docs/screenshots/app-*`, a privacy policy URL, and the age rating questionnaire. The package
   declares `runFullTrust`, which Partner Center asks the submitter to justify: the app is a
   desktop program that reads and writes files the user picks.
5. Submit for certification.

An MSIX app runs with its `%LOCALAPPDATA%` writes redirected into the package, and the app's own
`sluice://` registration under `HKCU` is virtualized the same way. The manifest's protocol
declaration is what makes the Store build answer `sluice://` links, so neither affects the user.
