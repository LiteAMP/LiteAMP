# Releasing LiteAMP

The first beta is **1.0.0-beta.1**. Reserve **1.0.0** for the first stable release after beta testing. GitHub releases always start as drafts. A maintainer checks the files and publishes from GitHub.

## Make shortcuts

Use GNU Make, Node.js 24, Git, stable Rust and the [desktop prerequisites](user-guide.md#build-and-test). Run `npm ci` once from the repository root. On Windows the Makefile can use the optional Rust toolchain under `.tools`. For direct npm commands in that environment, run `. .\scripts\env.ps1` first in PowerShell.

| Command | Result |
| --- | --- |
| `make help` | List shortcuts and flags. |
| `make dev` | Start the desktop app in development mode. |
| `make check` | Verify the manifests and run the release tests. |
| `make build` | Package the current version without bumping it. |
| `make release` or `make release:patch` | Increment the beta counter while testing. On stable versions, increment the patch. |
| `make release:minor` | Increment the minor number, reset the patch to zero and stay on the current channel. |
| `make release:major` | Increment the major number, reset the minor and patch to zero and stay on the current channel. |
| `make release:beta` | Increment the current beta counter or start testing the next patch at `beta.1`. |
| `make release:rc` | Promote a beta to the first release candidate for that version, increment an existing RC, or start an RC for the next stable patch. |
| `make release 1.0.0-beta.1` | Build an exact version. Rebuilding the current version is allowed. Downgrades are blocked. |

During prerelease testing, `make release` increments the current beta or RC number. Minor and major bumps restart that channel at 1. For the first stable release, keep the base version at `1.0.0` throughout the beta and RC cycle.

Add `DRY_RUN=1` to any release shortcut to preview it without editing files, building or contacting GitHub. The following commands preview the next beta and then build the current version locally.

```sh
make release DRY_RUN=1
make build
```

Without `PUSH=1`, a release shortcut synchronizes six npm, Cargo and Tauri files, then runs the native packager. A successful bump leaves those changes in your working tree. A failed build restores the previous version. If you want a draft for a version you already built locally, review and commit the version changes and use the **exact version** with `PUSH=1` to avoid advancing it twice.

## Check a release locally without Make

```sh
npm ci
npm run release:check
npm run release -- 1.0.0-beta.1
npm run release:build
```

The preview command shows the proposed version and tag. It does not write files or contact GitHub. The build uses the current version on disk and stages the native installer and its SHA-256 file under `release-output/<version>/<platform>/`. To change the local version for testing, use `npm run release:version -- <version>` with your chosen version. This edits the app manifests and lockfiles only. Review and commit those edits before pushing.

| Build machine | Installer | Package checks |
| --- | --- | --- |
| Windows x64 | NSIS .exe | Versioned installer and checksum |
| macOS on Apple silicon | .dmg and .app.tar.gz | Disk image verification, app bundle validation and both checksums |
| Ubuntu 24.04 x64 | .deb | Architecture, version and checksum |

Debian package versions sort as `1.0.0~beta.4`, then `1.0.0~rc.1`, then `1.0.0`. LiteAMP and the download name use standard semantic versioning.

## Create a draft when ready to share

**The next command pushes code and a tag to GitHub.** Both are public even while the release is a draft. Review the commits on main, check `origin`, and confirm the version with `make release PUSH=1 DRY_RUN=1`.

```sh
make release PUSH=1
```

To choose a version explicitly, replace `<version>` in `make release <version> PUSH=1` or `npm run release -- <version> --push`. GitHub Actions uses the repository's built-in token. Keep personal tokens and signing material out of the repository.

The helper requires main, a clean index and clean tracked files. It leaves untracked files alone. It checks for duplicate tags and newer remote commits, synchronizes npm, Tauri and Cargo versions, commits only the six version files if needed, and pushes main and the annotated tag together. It never force-pushes.

If branch protections require a pull request, update the version with `npm run release:version -- <version>`, merge the reviewed changes and run the release command from the matching main commit. If the remote blocks branch pushes, an authorized maintainer can push just the annotated version tag on that merged commit.

### On GitHub

1. To test packaging, choose **Actions → Release → Run workflow**, select a branch and leave **Create a draft** unchecked. The workflow retains the three package artifacts for 14 days.
2. The [Release workflow](../.github/workflows/release.yml) checks both version tag pushes and main pushes. Either event can start packaging when the version tag points to that exact commit on main. Ordinary main pushes stop after the check. Runs for the same release commit are serialized so a second event can see the first draft and skip it. The [desktop matrix](../.github/workflows/desktop.yml) checks versions, formatting, the UI build, locked dependencies and offline Rust tests.
3. The [release workflow](../.github/workflows/release.yml) checks four package hashes, signs the three in-app update packages and creates a [draft with generated release notes](https://cli.github.com/manual/gh_release_create). Beta tags get the **pre-release** flag and cannot become [Latest](https://docs.github.com/en/rest/releases/releases#create-a-release).
4. Open the draft from the job summary or **Releases**. Check the tag, notes, prerelease checkbox and six uploaded files. Expect a Windows `.exe`, macOS `.dmg` and `.app.tar.gz`, Ubuntu `.deb`, `SHA256SUMS` and `latest.json`. Edit the notes to highlight changes and known issues. Only then select **Publish release**.

## Signed in-app updates

The first release with the updater requires a manual install for Beta 1 users. For subsequent releases the usual release command is enough. Publishing the draft makes the update discoverable. A push or a draft alone never prompts users.

The draft step reads the repository Actions secret `LITEAMP_UPDATER_PRIVATE_KEY`. Keep a protected backup outside the checkout. The matching public key lives in [tauri.conf.json](../src-tauri/tauri.conf.json). A missing or mismatched key blocks the draft. Preserve the key across releases because installed copies only trust the key they shipped with. Local package builds and packaging-only test runs need no signing secret.

[The signing script](../scripts/updater.mjs) uses the locked Tauri CLI and signs the final Windows installer, macOS app archive and Debian package with the release version. The manifest `latest.json` contains the download URLs and signatures for each platform. The macOS disk image is for manual installs. [Updater signatures](https://v2.tauri.app/plugin/updater/) are separate from operating system publisher certificates and macOS notarization.

## Rehearse the first RC upgrade

Published beta.2 and beta.3 clients only discover newer betas and stable releases. When the builds are ready for release, publish **1.0.0-beta.4** as a signed bridge before **1.0.0-rc.1**. Keep the bridge available after the RC goes live. A beta.3 user checks for updates, accepts the bridge, restarts and checks again for the RC. A manual RC install also works. Future RC builds follow newer RC and stable versions. Stable builds only offer stable versions.

For an unpublished test, use **Actions → Desktop → Run workflow** on the reviewed upgrade branch or main and enable **Test signed upgrades**. The workflow uses the published beta.3 checksums and update signature, builds beta.4 and rc.1 in throwaway checkouts, and signs only the native update payloads using the existing Actions key. It verifies the selection rules with simulated release metadata and Tauri's verifier, including rejection of altered bytes, changed versions and replay. It then installs each version on a fresh hosted machine, opens the installed executable and checks the same workspace and marker file. The app instances have no running services and are terminated after the checks. macOS uses a temporary app directory.

This test creates no Git refs, release drafts or downloadable packages. It exercises the native installers separately from update discovery. After publication, also exercise the live update UI, cancellation and restart with a disposable workspace.

## Prerelease acceptance checks

- Download the files to one folder. Run `sha256sum -c SHA256SUMS` on Linux or `shasum -a 256 -c SHA256SUMS` on macOS. For an individual Windows download, compare `Get-FileHash .\LiteAMP-1.0.0-beta.1-windows-x64-setup.exe` with the matching line.
- Test first installation and an upgrade on clean, disposable systems. Confirm **About LiteAMP** matches the tag. Back up databases before upgrading.
- To verify the three signed packages without installing, set `LITEAMP_STAGED_UPDATE` to the version directory containing `latest.json` and the `win32-x64`, `darwin-arm64` and `linux-x64` package folders. Run `cargo test -p liteamp verify_staged_update -- --ignored`.
- Once a newer signed release is public, test **About LiteAMP → Check for updates** from an older updater-enabled build on each platform. Cancel once during download. Then install and check the reopened version, projects and startup preferences.
- Start a PHP project, check HTTP and HTTPS, try both databases and send a test email. Test auto-start, close to tray, reopening and **Stop & Quit**. Verify the ports are free after shutdown.
- The builds have no publisher certificates or macOS notarization. Checksums detect changed bytes. Test platform trust prompts and plan signing before broad distribution.

## First stable release

After beta acceptance, preview with `make release 1.0.0 STABLE=1 DRY_RUN=1`. The explicit stable version and `STABLE=1` confirm the switch from beta to stable. Remove `DRY_RUN=1` for a local build or replace it with `PUSH=1` for a GitHub draft. The npm equivalent for the draft is `npm run release -- 1.0.0 --stable --push`. Verify **pre-release** is unchecked and the installed app reports `1.0.0`.

## Recovery

- **A tag exists but no draft started** — Check both the main and tag runs in [Actions](https://github.com/LiteAMP/LiteAMP/actions/workflows/release.yml) and look for an existing draft. For tags containing the recovery workflow, use `gh workflow run release.yml --ref <tag> -f create_draft=true` with the actual tag, including the leading `v`. The workflow checks the tag and its commit again before creating a draft. Never move a published tag.
- **Local check or push fails** — Read the reported error and inspect `git status`, the latest commit and the local tag. A failed atomic push can leave a local commit and tag. Use the printed retry command after correcting the cause.
- **A build fails** — Check the failed platform log. Retry transient errors from the original Actions run. For a source fix, use a new beta number.
- **Draft already exists or upload is incomplete** — The workflow refuses to replace a draft or published release. Review the existing assets. For a partial draft, complete it from verified artifacts of the same run or start a new beta. Keep published tags unchanged.
