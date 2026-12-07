# Releasing gamma

A release is a tag `vX.Y.Z` (`vX.Y.Z-beta.N` for the beta channel) and a
GitHub release with every package, the update archives and their signatures.

## Where each part is made

| Part | Made by | Signed with |
|---|---|---|
| Linux AppImage, `.deb`, `.rpm` (x86_64, aarch64), `gamma-linux-*-cuda` | `.github/workflows/release.yml` on the tag | update key (AppImage), added at release |
| Windows NSIS installer (x86_64) | the same workflow | update key, added at release; the installer itself is not code-signed yet |
| macOS app, `.dmg` and `.app.tar.gz` (Apple silicon) | the maintainer's Mac (`scripts/package.sh`) | Developer ID certificate, notarised and stapled; update key |
| Update feeds `stable.json`, `beta.json` | the maintainer's Mac (`packaging/make-feed.py --asset-url`) | each entry carries its archive's signature |

The update key (minisign, made with `tauri signer generate`) never goes to
GitHub: its public half is in `app/src-tauri/tauri.conf.json`, so every build
trusts it, and the private half stays with the maintainer, offline and backed
up. Losing it means installed copies can no longer update.

The app reads `https://github.com/su3co/gamma/releases/download/updates/<channel>.json`:
the assets of a release tagged `updates`, marked as a pre-release so that it
is never the latest release. A stable release updates both feeds (people on
beta get a newer stable too); a beta release only `beta.json`.

## Steps

1. Update `CHANGELOG.md` (the version's section becomes the release notes
   and the feed's notes) and the version in `Cargo.toml`.
2. Tag and push: `git tag v0.1.1 && git push origin v0.1.1`. The workflow
   builds Linux and Windows and opens a draft release with them.
3. On the Mac: build, sign and notarise the macOS app from the tag
   (`APPLE_SIGNING_IDENTITY`, `APPLE_API_KEY`, `APPLE_API_ISSUER`,
   `APPLE_API_KEY_PATH`, `TAURI_SIGNING_PRIVATE_KEY_PATH` and its password
   for `scripts/package.sh`); check `xcrun stapler validate` and `spctl`.
4. Download the draft's AppImages and the Windows installer, sign each with
   `tauri signer sign`, and upload the `.sig` files, the `.dmg`, the
   `.app.tar.gz` and its `.sig` to the draft.
5. Write the feeds with `packaging/make-feed.py --asset-url
   https://github.com/su3co/gamma/releases/download/vX.Y.Z`, check that each
   signature verifies against the public key, publish the release, then
   upload the feeds to the `updates` release (replacing the old ones).

## Channels and rollback

Each channel is one feed file. Promoting a beta to stable is copying its
entry into `stable.json`. To withdraw a bad release, upload the previous
version's feed again: installations that already updated can go back
from Settings, and a version that does not start is rolled back
automatically ([install.md](install.md)).

## Testing the update flow

`scripts/test-update.sh` (macOS and Windows) and `packaging/linux/test-update.sh`
(Linux, in the build container) build two versions with a test key, serve a
local feed and run update, manual rollback, automatic rollback after failed
starts and a tampered signature. CI runs it on Windows with a throwaway key
on every push (the Windows job). Records in [test-runs/](test-runs/).

## Self-hosted runners (proposal)

GPU tests and Linux aarch64 builds can run on the owner's machines as
self-hosted GitHub Actions runners (one per GPU machine, labels
`self-hosted, linux, gpu, x64|arm64`), in a container, as an unprivileged
user, registered to this repository only, picking up only `gpu.yml` and
release jobs. The repository is public, so the runners must only take
manually started workflows (never `pull_request` from forks; set "Require
approval for all outside collaborators" for workflow runs). Installing them
needs the owner's approval; until then
`scripts/gpu-test.sh` is run by hand through the machines' job queue and the
results are recorded in `docs/test-runs/`.
