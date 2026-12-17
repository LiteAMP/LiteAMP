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
| `make release 1.0.0-beta.1` | Build an exact version. Rebuilding the current version is allowed. Downgrades are blocked. |

During the beta, `make release` advances `1.0.0-beta.1` to `1.0.0-beta.2`. Minor and major bumps start a new beta series at `beta.1`. **Use the beta counter for the current test cycle.** Moving to a later series would put the planned `1.0.0` below the current version.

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

The preview command shows the proposed version and tag. It does not write files or contact GitHub. The build uses the current version on disk and stages the native installer and its SHA-256 file under `release-output/<version>/<platform>/`. To change the local version for testing, use `npm run release:version -- 1.0.0-beta.2`. This edits the app manifests and lockfiles only. Review and commit those edits before pushing.

| Build machine | Installer | Package checks |
| --- | --- | --- |
| Windows x64 | NSIS .exe | Versioned installer and checksum |
| macOS on Apple silicon | .dmg | Disk image verification and checksum |
| Ubuntu 24.04 x64 | .deb | Architecture, version and checksum |

For Debian, the beta version inside the package is `1.0.0~beta.1` so an upgrade to `1.0.0` sorts correctly. LiteAMP and the download name use standard semantic versioning.

## Prepare the first source commit

Skip this step once the project files are tracked. Review the source and exclude local projects, runtime downloads, signing keys and unrelated files. The following paths cover the app, workflows, build scripts and documentation.

```sh
git add -- .gitattributes .github .gitignore Cargo.lock Cargo.toml LICENSE Makefile README.md crates docs index.html package-lock.json package.json public scripts src src-tauri tsconfig.json vite.config.ts
git diff --cached --stat
git diff --cached --check
git commit -m "Add LiteAMP desktop app and beta release automation"
```

The commit stays local until pushed. Verify that `origin` points to the intended GitHub repository, GitHub Actions is enabled, and your account can push workflows, main and version tags. The release job uses the repository's built-in token with contents write access. No personal token or signing material belongs in the repository.

## Create a draft when ready to share

**The next command pushes code and a tag to GitHub.** In a public repository, both are visible even while the release is a draft. Review the commits on main before proceeding.

```sh
make release 1.0.0-beta.1 PUSH=1
```

The npm equivalent is `npm run release -- 1.0.0-beta.1 --push`. To advance to the next beta and start a draft in one step, use `make release PUSH=1`. This sends the build to GitHub Actions. Preview this path with `make release PUSH=1 DRY_RUN=1`.

The helper requires main, a clean index and clean tracked files. It leaves untracked files alone. It checks for duplicate tags and newer remote commits, synchronizes npm, Tauri and Cargo versions, commits only the six version files if needed, and pushes main and the annotated tag together. It never force-pushes.

If branch protections require a pull request, update the version with `npm run release:version -- <version>`, merge the reviewed changes and run the release command from the matching main commit. If the remote blocks branch pushes, an authorized maintainer can push just the annotated version tag on that merged commit.

### On GitHub

1. **Actions → Release → Run workflow** tests the packages without creating a release. Select the branch to test. The workflow retains the three package artifacts for 14 days.
2. A `v*` tag push runs the same [desktop matrix](../.github/workflows/desktop.yml) with release packaging. It checks versions, formatting, the UI build, locked dependencies and offline Rust tests. The tag must match the app version and point to a commit on main.
3. The [release workflow](../.github/workflows/release.yml) checks the three package hashes, includes a combined `SHA256SUMS` and creates a [draft with generated release notes](https://cli.github.com/manual/gh_release_create). Beta tags get the **pre-release** flag and cannot become [Latest](https://docs.github.com/en/rest/releases/releases#create-a-release).
4. Open the draft from the job summary or **Releases**. Check the tag, notes, prerelease checkbox, installers and checksums. Edit the notes to highlight changes and known issues. Only then select **Publish release**.

## Beta acceptance checks

- Download the files to one folder. Run `sha256sum -c SHA256SUMS` on Linux or `shasum -a 256 -c SHA256SUMS` on macOS. For an individual Windows download, compare `Get-FileHash .\LiteAMP-1.0.0-beta.1-windows-x64-setup.exe` with the matching line.
- Test first installation and an upgrade on clean, disposable systems. Confirm **About LiteAMP** matches the tag. Back up databases before upgrading.
- Start a PHP project, check HTTP and HTTPS, try both databases and send a test email. Test auto-start, close to tray, reopening and **Stop & Quit**. Verify the ports are free after shutdown.
- The builds have no publisher certificates or macOS notarization. Checksums detect changed bytes. Test platform trust prompts and plan signing before broad distribution.

## First stable release

After beta acceptance, preview with `make release 1.0.0 STABLE=1 DRY_RUN=1`. The explicit stable version and `STABLE=1` confirm the switch from beta to stable. Remove `DRY_RUN=1` for a local build or replace it with `PUSH=1` for a GitHub draft. The npm equivalent for the draft is `npm run release -- 1.0.0 --stable --push`. Verify **pre-release** is unchecked and the installed app reports `1.0.0`.

## Recovery

- **Local check or push fails** — Read the reported error and inspect `git status`, the latest commit and the local tag. A failed atomic push can leave a local commit and tag. Use the printed retry command after correcting the cause.
- **A build fails** — Check the failed platform log. Retry transient errors from the original Actions run. For a source fix, use a new beta number.
- **Draft already exists or upload is incomplete** — The workflow refuses to replace a draft or published release. Review the existing assets. For a partial draft, complete it from verified artifacts of the same run or start a new beta. Keep published tags unchanged.
