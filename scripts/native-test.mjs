import { spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync, appendFileSync } from 'node:fs'
import { rm } from 'node:fs/promises'
import { tmpdir, release } from 'node:os'
import { join, resolve } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { sampleMemory } from './native-memory.mjs'

const windows = process.platform === 'win32'
const target = resolve(process.env.CARGO_TARGET_DIR || 'target')
const binary = join(target, 'native-test', windows ? 'liteamp.exe' : 'liteamp')
const output = join(target, 'native-metrics')
const idleMs = 3000
const warmRuns = 3
const webviewKeys = ['snapshotRequestMs', 'snapshotResponseMs', 'dashboardDomMs', 'probeStartMs', 'probeEndMs']

async function launch(directory, startInTray = false) {
  const env = {
    ...process.env,
    LITEAMP_TEST_DIR: directory,
    WEBVIEW2_USER_DATA_FOLDER: join(directory, 'webview'),
    XDG_CONFIG_HOME: join(directory, 'config'),
    XDG_CACHE_HOME: join(directory, 'cache'),
    XDG_DATA_HOME: join(directory, 'data'),
  }
  if (startInTray) env.LITEAMP_TEST_TRAY = '1'
  else delete env.LITEAMP_TEST_TRAY
  const start = performance.now()
  const child = spawn(binary, ['--liteamp-native-test'], { env, stdio: 'inherit' })
  let exit
  const exited = new Promise(resolve => {
    child.once('error', err => resolve(exit = err.code))
    child.once('exit', (code, signal) => resolve(exit = signal || code))
  })
  const marker = name => join(directory, name + '-' + child.pid)
  function check(stage) {
    const failed = ['dashboard', 'projects', 'settings', 'overview', 'details', 'logs', 'about'].find(name => existsSync(marker(name)))
    if (failed) throw new Error('WebView failed to display ' + failed)
    if (exit !== undefined) throw new Error('App exited during ' + stage + ' (' + exit + ')')
  }

  async function waitFor(stage, ...names) {
    const deadline = performance.now() + 45_000
    while (true) {
      const found = names.find(name => existsSync(marker(name)))
      if (found) return found
      check(stage)
      if (performance.now() > deadline) throw new Error('Timed out waiting for ' + stage)
      await sleep(10)
    }
  }
  async function idleMemory() {
    await sleep(idleMs)
    check('idle')
    const memory = await sampleMemory(child.pid)
    check('memory sampling')
    return memory
  }

  try {
    let tray, openRequested
    if (startInTray && await waitFor('tray registration', 'tray', 'fallback') === 'tray') {
      const startupMs = Math.round(performance.now() - start)
      tray = { startupMs, ...await idleMemory() }
      openRequested = performance.now()
      mkdirSync(marker('open'))
    }
    await waitFor('the Welcome dashboard', 'ready')
    const ready = performance.now()
    const startupMs = Math.round(ready - start)
    const memory = await idleMemory()
    mkdirSync(marker('resume'))
    const end = performance.now() + 55_000
    while (exit === undefined && performance.now() < end) await sleep(50)
    if (!existsSync(marker('passed'))) {
      check('navigation')
      throw new Error('Timed out testing Projects, Settings and Overview')
    }
    if (exit !== 0) throw new Error('App failed to quit cleanly (' + (exit ?? 'timeout') + ')')
    const timings = JSON.parse(readFileSync(marker('timing'), 'utf8'))
    for (const key of ['appBuiltMs', 'workspaceStartMs', 'workspaceOpenMs', 'windowStartMs', 'setupMs', 'pageLoadedMs', 'renderedMs']) {
      if (!Number.isSafeInteger(timings[key]) || timings[key] < 0) throw new Error('Missing checkpoint ' + key)
    }
    for (const key of webviewKeys) {
      if (!Number.isFinite(timings[key]) || timings[key] < 0) delete timings[key]
    }
    const dashboard = { startupMs, ...memory, ...timings }
    if (!startInTray) return dashboard
    if (!tray) return { mode: 'fallback', dashboard }
    return { mode: 'tray', tray, openToDashboardMs: Math.round(ready - openRequested), dashboard }
  } finally {
    if (exit === undefined) {
      child.kill('SIGKILL')
      await exited
    }
  }
}

const report = {
  platform: process.platform, arch: process.arch, osRelease: release(),
  commit: process.env.GITHUB_SHA, idleMs, samples: [], passed: false,
}

function summary() {
  const { samples, platform, arch, passed, trayLaunch } = report
  const mib = bytes => (bytes / 1048576).toFixed(1)
  const lines = [
    '### Native desktop · ' + platform + ' / ' + arch,
    passed ? 'Passed dashboard, Projects, Settings, Overview and clean quit.' : 'Native test failed. See the job log.',
    '',
    '| Launch | Dashboard (ms) | Main (MiB) | Process tree (MiB) | Processes |',
    '| --- | ---: | ---: | ---: | ---: |',
  ]
  const row = (name, s, elapsed = s.startupMs) => lines.push('| ' + [name, elapsed, mib(s.mainBytes), mib(s.treeBytes), s.processCount].join(' | ') + ' |')
  samples.forEach((s, i) => row(i ? 'Repeat ' + i : 'First workspace launch', s))
  if (samples.length === warmRuns + 1) {
    const repeats = samples.slice(1)
    const keys = Object.keys(repeats[0]).filter(key => repeats.every(s => Number.isFinite(s[key])))
    const median = key => repeats.map(s => s[key]).sort((a, b) => a - b)[Math.floor(warmRuns / 2)]
    report.repeatMedian = Object.fromEntries(keys.map(key => [key, median(key)]))
    row('**Repeat median**', report.repeatMedian)
  }
  lines.push('', 'Measured from process launch to the rendered Welcome dashboard. Services off. Memory sampled after 3 s idle.',
    'RSS (Windows working set) includes shared pages. The tree may double-count them and excludes OS-managed helpers.', '')
  const launches = samples.map((s, i) => [i ? 'Repeat ' + i : 'First', s])
  if (trayLaunch) {
    const { tray, dashboard, openToDashboardMs } = trayLaunch
    lines.push('#### Start in tray', '',
      tray ? 'Tray registered with no WebViews. Opening Settings from the tray and returning to Overview passed.'
        : 'Tray registration unavailable. LiteAMP opened the dashboard directly and passed the fallback test.', '',
      '| Stage | Elapsed (ms) | Main (MiB) | Process tree (MiB) | Processes |',
      '| --- | ---: | ---: | ---: | ---: |')
    if (tray) {
      row('Launch to tray', tray)
      row('Open Settings to Overview', dashboard, openToDashboardMs)
      lines.push('', 'Total launch to Overview including the tray idle measurement was ' + dashboard.startupMs + ' ms.')
    } else row('Launch to dashboard', dashboard)
    lines.push('')
    launches.push([tray ? 'From tray' : 'Fallback', dashboard])
  }
  if (launches.length) {
    lines.push('#### Startup checkpoints', '',
      'Cumulative milliseconds from Rust main. Dashboard times above also include process creation and readiness detection. Tray checkpoints include the intentional wait before opening Settings.', '',
      '| Launch | App built | Window created | Workspace open | Page loaded | Rendered | Workspace start | Window start |',
      '| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |')
    for (const [name, s] of launches) lines.push('| ' + [name, s.appBuiltMs, s.setupMs, s.workspaceOpenMs,
      s.pageLoadedMs, s.renderedMs, s.workspaceStartMs, s.windowStartMs].join(' | ') + ' |')
    lines.push('')
  }
  if (launches.some(([, s]) => webviewKeys.some(key => key in s))) {
    lines.push('#### WebView checkpoints', '',
      'Milliseconds from page navigation. A dash means the checkpoint was unavailable.', '',
      '| Launch | Snapshot requested | Snapshot received | Dashboard DOM | Probe start | Probe end |',
      '| --- | ---: | ---: | ---: | ---: | ---: |')
    for (const [name, s] of launches) lines.push('| ' + [name, ...webviewKeys.map(key => s[key] ?? '—')].join(' | ') + ' |')
    lines.push('')
  }
  return lines.join('\n')
}

mkdirSync(output, { recursive: true })
const directory = mkdtempSync(join(tmpdir(), 'liteamp-native-'))
try {
  if (!existsSync(binary)) throw new Error('Run npm run native:build first')
  for (let i = 0; i <= warmRuns; i++) {
    console.log('Starting ' + (i ? 'repeat launch ' + i : 'a fresh workspace'))
    const sample = await launch(directory)
    report.samples.push(sample)
    console.log(sample)
    // Let the WebView helpers release the profile before reopening or deleting it.
    await sleep(1000)
  }
  console.log('Starting with the dashboard minimized to the tray')
  const configPath = join(directory, 'workspace', 'projects.json')
  const config = JSON.parse(readFileSync(configPath, 'utf8'))
  config.launch = { ...config.launch, startInTray: true }
  writeFileSync(configPath, JSON.stringify(config))
  report.trayLaunch = await launch(directory, true)
  console.log(report.trayLaunch)
  await sleep(1000)
  report.passed = true
} finally {
  const markdown = summary()
  console.log(markdown)
  writeFileSync(join(output, 'report.json'), JSON.stringify(report, null, 2) + '\n')
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, markdown)
  await rm(directory, { recursive: true, force: true, maxRetries: 10, retryDelay: 150 })
}
