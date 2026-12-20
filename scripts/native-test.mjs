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

async function launch(directory) {
  const env = {
    ...process.env,
    LITEAMP_TEST_DIR: directory,
    WEBVIEW2_USER_DATA_FOLDER: join(directory, 'webview'),
    XDG_CONFIG_HOME: join(directory, 'config'),
    XDG_CACHE_HOME: join(directory, 'cache'),
    XDG_DATA_HOME: join(directory, 'data'),
  }
  const start = performance.now()
  const child = spawn(binary, ['--liteamp-native-test'], { env, stdio: 'inherit' })
  let exit
  const exited = new Promise(resolve => {
    child.once('error', err => resolve(exit = err.code))
    child.once('exit', (code, signal) => resolve(exit = signal || code))
  })
  const marker = name => join(directory, name + '-' + child.pid)
  function check(stage) {
    const failed = ['dashboard', 'projects', 'settings', 'overview'].find(name => existsSync(marker(name)))
    if (failed) throw new Error('WebView failed to display ' + failed)
    if (exit !== undefined) throw new Error('App exited during ' + stage + ' (' + exit + ')')
  }

  try {
    while (!existsSync(marker('ready'))) {
      check('startup')
      if (performance.now() - start > 45_000) throw new Error('Timed out waiting for the Welcome dashboard')
      await sleep(10)
    }
    const startupMs = Math.round(performance.now() - start)
    await sleep(idleMs)
    check('idle')
    const memory = await sampleMemory(child.pid)
    check('memory sampling')
    mkdirSync(marker('resume'))
    const end = performance.now() + 55_000
    while (exit === undefined && performance.now() < end) await sleep(50)
    if (!existsSync(marker('passed'))) {
      check('navigation')
      throw new Error('Timed out testing Projects, Settings and Overview')
    }
    if (exit !== 0) throw new Error('App failed to quit cleanly (' + (exit ?? 'timeout') + ')')
    const timings = JSON.parse(readFileSync(marker('timing'), 'utf8'))
    for (const key of ['appBuiltMs', 'setupMs', 'workspaceOpenMs', 'pageLoadedMs', 'renderedMs']) {
      if (!Number.isSafeInteger(timings[key]) || timings[key] < 0) throw new Error('Missing checkpoint ' + key)
    }
    return { startupMs, ...memory, ...timings }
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
  const { samples, platform, arch, passed } = report
  const mib = bytes => (bytes / 1048576).toFixed(1)
  const lines = [
    '### Native desktop · ' + platform + ' / ' + arch,
    passed ? 'Passed dashboard, Projects, Settings, Overview and clean quit.' : 'Native test failed. See the job log.',
    '',
    '| Launch | Dashboard (ms) | Main (MiB) | Process tree (MiB) | Processes |',
    '| --- | ---: | ---: | ---: | ---: |',
  ]
  const row = (name, s) => lines.push('| ' + [name, s.startupMs, mib(s.mainBytes), mib(s.treeBytes), s.processCount].join(' | ') + ' |')
  samples.forEach((s, i) => row(i ? 'Repeat ' + i : 'First workspace launch', s))
  if (samples.length === warmRuns + 1) {
    const median = key => samples.slice(1).map(s => s[key]).sort((a, b) => a - b)[Math.floor(warmRuns / 2)]
    report.repeatMedian = Object.fromEntries(Object.keys(samples[0]).map(key => [key, median(key)]))
    row('**Repeat median**', report.repeatMedian)
  }
  lines.push('', 'Measured from process launch to the rendered Welcome dashboard. Services off. Memory sampled after 3 s idle.',
    'RSS (Windows working set) includes shared pages. The tree may double-count them and excludes OS-managed helpers.', '')
  if (samples.length) {
    lines.push('#### Startup checkpoints', '',
      'Cumulative milliseconds from Rust main. Page loading and workspace setup can overlap. The dashboard time above also includes process creation and readiness detection.', '',
      '| Launch | App built | Window created | Workspace open | Page loaded | Rendered |',
      '| --- | ---: | ---: | ---: | ---: | ---: |')
    samples.forEach((s, i) => lines.push('| ' + [i ? 'Repeat ' + i : 'First', s.appBuiltMs,
      s.setupMs, s.workspaceOpenMs, s.pageLoadedMs, s.renderedMs].join(' | ') + ' |'))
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
  report.passed = true
} finally {
  const markdown = summary()
  console.log(markdown)
  writeFileSync(join(output, 'report.json'), JSON.stringify(report, null, 2) + '\n')
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, markdown)
  await rm(directory, { recursive: true, force: true, maxRetries: 10, retryDelay: 150 })
}
