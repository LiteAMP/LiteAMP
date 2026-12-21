# Contributing to LiteAMP

Please follow our [community guidelines](CODE_OF_CONDUCT.md). If you're looking for help with setup, [ask in Discussions](https://github.com/LiteAMP/LiteAMP/discussions/categories/q-a).

You can help by trying the beta, improving a confusing instruction, or fixing a bug. Search [existing issues](https://github.com/LiteAMP/LiteAMP/issues) first. If someone reported the same problem, add the steps or platform details that helped you reproduce it.

**Report suspected vulnerabilities privately** using [SECURITY.md](SECURITY.md). Public issues, pull requests and screenshots can expose passwords, project paths and captured mail. Use fictional data and remove personal details, tokens and connection strings before sharing.

## Try the beta

Choose a [release](https://github.com/LiteAMP/LiteAMP/releases) and follow the [installation guide](docs/user-guide.md#install-liteamp). Use a disposable project for experiments. Back up databases before testing an upgrade.

1. Install Apache and PHP, then choose **Welcome → Start & open**. Check the PHP version and available database drivers.
2. Try one everyday task, such as switching projects, sending test mail or reopening the dashboard from the tray.
3. Stop the project and start it again. Check that its settings survived and that **Stop & Quit** releases its ports.

If anything goes wrong, include the version and platform from **About LiteAMP**, the shortest steps you can repeat, and what you expected. A report from one platform is useful.

## Run from source

Install Node.js 24, stable Rust and the [platform prerequisites](docs/user-guide.md#build-and-test). From the repository root, run

```sh
npm ci
npm run desktop
```

The Svelte interface lives in `src/`, the desktop and tray integration in `src-tauri/`, and service management in `crates/engine/`. For changes that affect a running site, follow the [runtime setup guide](docs/user-guide.md#run-your-first-site).

## Measure workspace performance

For changes to startup, project validation or discovery, compare the same optimized build profile on the same machine before and after your change.

```sh
cargo test --release -p liteamp-engine --locked workspace_performance -- --ignored --nocapture
```

The test uses a temporary workspace with 1, 100 and 500 saved projects. It reports the median of 15 warm measurements in microseconds for opening the workspace, validating it, reading dashboard status and scanning 32 candidate folders. It starts no services. The timings exclude webview startup and rendering. Check the initial JavaScript and CSS sizes separately with `npm run build`.

## Test the native desktop

The [Desktop workflow](https://github.com/LiteAMP/LiteAMP/actions/workflows/desktop.yml) runs on Windows, macOS and Ubuntu for branch pushes and pull requests. Use **Run workflow** to repeat the measurements once the workflow is on the default branch. Open the run summary for a table per platform or download the `native-metrics-*` JSON artifacts within 14 days. Release packaging uses the regular app without the test driver.

To test locally with the desktop build prerequisites installed, run

```sh
npm run native:build
npm run native:test
```

The optimized test binary lives under `target/native-test`. It uses a temporary Welcome workspace, a separate app identifier and no running services. The first four launches measure the dashboard. The report shows the first launch separately and calculates medians from the three repeats. The machine stays running and OS caches remain intact.

Startup runs from launching the executable until the WebView lays out the enabled Welcome button and reaches the next animation frame. The harness checks for readiness every 10 ms. After three seconds idle, it records memory for the main process and its observed process tree. It then opens Projects and Settings, returns to Overview and checks for a clean quit.

The fifth launch enables **Start in tray** in the temporary workspace only. When the tray registers, LiteAMP checks that no WebViews exist. The harness records time to tray and idle memory, then requests Settings from the tray and checks the return to Overview. The report measures this second interval separately and samples memory again with the dashboard open. If tray registration is unavailable, the test verifies that the dashboard opens automatically. The JSON report keeps both outcomes under `trayLaunch`, outside the foreground medians. For a successful tray launch, `dashboard.startupMs` includes the wait for the idle sample and `openToDashboardMs` starts at the request to open Settings.

**Startup checkpoints** are cumulative milliseconds from Rust `main`. The harness records when Tauri finishes building the app, when opening the workspace begins and ends (`workspaceStartMs`, `workspaceOpenMs`), when window creation starts and finishes (`windowStartMs`, `setupMs`), when the page loads and when the dashboard signals readiness. The wall time also includes process creation and the delay in detecting readiness.

**WebView checkpoints** use a separate clock that starts at page navigation. They show the initial snapshot request and response, when the dashboard appears in the DOM and when the readiness check starts and finishes. Missing optional checkpoints are omitted from JSON. Only fields available in all three repeats receive a median.

Linux CI uses Xvfb and software rendering. To reproduce it on a headless Linux machine with Xvfb, xauth and D-Bus installed, replace the second command with

```sh
GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1 WEBKIT_DISABLE_DMABUF_RENDERER=1 \
  dbus-run-session -- xvfb-run -a -s "-screen 0 1440x1000x24" npm run native:test
```

Find the raw samples and repeat medians in `target/native-metrics/report.json`. Compare runs on the same OS and architecture. RSS (working set on Windows) counts resident pages. Summing processes can count shared pages more than once and miss helpers owned by the OS, such as WebKit services on macOS. A failed launch, missing measurement, navigation failure or unclean shutdown fails CI. Timings and memory remain informational because hosted runner load varies.

## Open a pull request

Keep the change focused. Explain what users will notice, link any related issue, and describe how you tested it. For a bug fix, add a regression test where practical. For a visible change, a cropped screenshot helps reviewers.

Run the checks that apply to your change.

```sh
npm run check
cargo fmt --all -- --check
cargo test --workspace --locked -- --test-threads=1
```

For release tooling changes, run `npm run release:check`. The [integration tests](docs/user-guide.md#optional-integration-tests) cover real servers and may use the OS credential store or download packages. Mention any checks you couldn't run.

## Project artwork

The [vector logo](public/assets/mark.svg) is the source for the desktop and tray icons. Use the [transparent PNG](src-tauri/icons/icon.png) when SVG isn't supported. The [square avatar](docs/brand/avatar.png) and [social preview](docs/brand/social-preview.png) are sized for GitHub.

To regenerate desktop icons, run `npm run tauri -- icon public/assets/mark.svg --output .tools/icons` from the repository root. Copy only the matching PNG, ICO and ICNS files into `src-tauri/icons/`. Check the 16 and 32 pixel icons on light and dark backgrounds.
