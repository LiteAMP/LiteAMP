// Run only after the downloaded and staged packages have been authenticated.
// Installs for real on a disposable runner. Never use an existing desktop profile.
import assert from 'node:assert/strict'
import { execFileSync, spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, readlinkSync, renameSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { isAbsolute, join, resolve } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const { env, platform, arch } = process
const target = platform + '-' + arch
if (env.GITHUB_ACTIONS !== 'true' || env.RUNNER_ENVIRONMENT !== 'github-hosted' ||
    env.GITHUB_EVENT_NAME !== 'workflow_dispatch' || !isAbsolute(env.RUNNER_TEMP ?? '')) {
  throw new Error('Upgrade installation requires a manual run on a disposable GitHub-hosted runner.')
}
assert(['win32-x64', 'darwin-arm64', 'linux-x64'].includes(target), 'Unsupported runner ' + target)
const windows = platform === 'win32'
const mac = platform === 'darwin'
const id = 'dev.liteamp.desktop'
// The Debian package name is derived from the product name, while the
// installed executable keeps the Cargo binary name /usr/bin/liteamp.
const debPackage = 'lite-amp'
const dataRoot = windows ? env.LOCALAPPDATA : mac ? join(homedir(), 'Library/Application Support')
  : env.XDG_DATA_HOME || join(homedir(), '.local/share')
assert(isAbsolute(dataRoot), 'Missing local app data directory')
const data = join(dataRoot, id)
const configPath = join(data, 'projects.json')
const lock = join(data, '.instance')
const registry = 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\LiteAMP'
const versions = ['1.0.0-beta.3', '1.0.0-beta.4', '1.0.0-rc.1']

function run(file, ...args) {
  return execFileSync(file, args, { encoding: 'utf8', timeout: 180_000, windowsHide: true }).trim()
}

function powershell(script) {
  return run('pwsh', '-NoProfile', '-NonInteractive', '-Command', "$ErrorActionPreference='Stop'\n" + script)
}

function absent(path) {
  assert(!lstatSync(path, { throwIfNoEntry: false }), 'Refusing to overwrite ' + path)
}

absent(data)
if (windows) {
  for (const root of [dataRoot, env.ProgramFiles, env['ProgramFiles(x86)']].filter(Boolean)) absent(join(root, 'LiteAMP'))
  powershell("if ((Test-Path -LiteralPath '" + registry + "') -or (Test-Path -LiteralPath 'HKCU:\\Software\\liteamp\\LiteAMP') " +
    "-or (Get-Process -Name liteamp -ErrorAction SilentlyContinue)) { throw 'Existing LiteAMP installation or process' }")
} else if (mac) {
  absent('/Applications/LiteAMP.app')
  absent(join(homedir(), 'Applications/LiteAMP.app'))
} else {
  absent('/usr/bin/liteamp')
  assert.equal(spawnSync('dpkg-query', ['--status', debPackage]).status, 1, 'Expected no installed LiteAMP package')
}

const packages = versions.map((version, i) => {
  const suffix = windows ? 'windows-x64-setup.exe' : mac ? (i ? 'macos-arm64.app.tar.gz' : 'macos-arm64.dmg') : 'linux-amd64.deb'
  const file = resolve('release-output', version, target, 'LiteAMP-' + version + '-' + suffix)
  const stat = lstatSync(file)
  assert(stat.isFile() && stat.size > 0, 'Missing package ' + file)
  return file
})

const scratch = mkdtempSync(join(env.RUNNER_TEMP, 'liteamp-upgrade-'))
const bundle = join(scratch, 'LiteAMP.app')

function install(version, i) {
  const file = packages[i]
  if (windows) {
    // NSIS /S suppresses dialogs, /NS suppresses shortcuts, /R would launch the app.
    run(file, '/S', '/NS', ...(i ? ['/UPDATE'] : []))
    const installed = powershell("Get-ItemPropertyValue -LiteralPath '" + registry + "' -Name DisplayVersion")
    assert.equal(installed, version, 'Unexpected NSIS installation version')
    const productVersion = powershell("(Get-Item -LiteralPath (Join-Path $env:LOCALAPPDATA 'LiteAMP\\liteamp.exe')).VersionInfo.ProductVersion")
    assert.equal(productVersion, version, 'Unexpected installed executable version')
    return join(dataRoot, 'LiteAMP', 'liteamp.exe')
  }
  if (mac) {
    const temp = mkdtempSync(join(scratch, 'stage-'))
    if (!i) {
      run('hdiutil', 'attach', '-readonly', '-nobrowse', '-noautoopen', '-mountpoint', temp, file)
      try {
        run('ditto', join(temp, 'LiteAMP.app'), bundle)
      } finally {
        run('hdiutil', 'detach', temp)
      }
    } else {
      run('tar', '-xzf', file, '-C', temp)
      assert.deepEqual(readdirSync(temp), ['LiteAMP.app'])
      renameSync(bundle, join(scratch, versions[i - 1] + '.app'))
      renameSync(join(temp, 'LiteAMP.app'), bundle)
    }
    const property = key => run('plutil', '-extract', key, 'raw', '-o', '-', join(bundle, 'Contents/Info.plist'))
    assert.equal(property('CFBundleIdentifier'), id)
    assert.equal(property('CFBundleShortVersionString'), version)
    const executable = property('CFBundleExecutable')
    assert.equal(executable.toLowerCase(), 'liteamp')
    return join(bundle, 'Contents/MacOS', executable)
  }
  const deb = version.replace('-', '~')
  assert.equal(run('dpkg-deb', '-f', file, 'Package'), debPackage)
  assert.equal(run('dpkg-deb', '-f', file, 'Version'), deb)
  if (i) run('dpkg', '--compare-versions', versions[i - 1].replace('-', '~'), 'lt', deb)
  run('sudo', '-n', 'dpkg', '-i', file)
  const status = run('dpkg-query', '--status', debPackage)
  assert.match(status, /^Status: install ok installed$/m)
  assert.equal(status.match(/^Version: (.+)$/m)?.[1], deb)
  return '/usr/bin/liteamp'
}

// The manager holds .instance only while it owns a valid open workspace.
// An outdated projects.json left on disk would otherwise make a false pass.
function checkWorkspaceOpen(pid) {
  if (windows) {
    powershell(String.raw`
      $path = Join-Path $env:LOCALAPPDATA 'dev.liteamp.desktop\.instance'
      try {
        [IO.File]::Open($path,'Open','Read','None').Dispose()
        throw 'Workspace file is not in use'
      } catch [IO.IOException] {
        # A caught exception can still leave pwsh -Command with exit code 1.
        # Only the expected Windows sharing violation proves the file is open.
        if (($_.Exception.HResult -band 65535) -eq 32) { exit 0 }
        throw
      }
    `)
  } else if (mac) {
    run('/usr/sbin/lsof', '-a', '-p', String(pid), '-Fn', '--', lock)
  } else {
    const dir = '/proc/' + pid + '/fd'
    assert(readdirSync(dir).some(fd => {
      try { return readlinkSync(join(dir, fd)) === lock } catch { return false }
    }), 'Installed process did not open the workspace')
  }
}

const readConfig = () => JSON.parse(readFileSync(configPath, 'utf8'))
const fixture = join(data, 'upgrade-test')
const marker = join(fixture, 'index.php')
let expected
function checkData() {
  const config = readConfig()
  assert.equal(config.launch.startServices, false)
  assert(config.projects.every(p => !p.mail && !p.mysql && !p.mariadb && !p.postgresql))
  if (expected) {
    assert.deepEqual(config, expected, 'Upgrade changed the selected project, settings or launch preferences')
    assert.equal(readFileSync(marker, 'utf8'), 'LiteAMP upgrade fixture')
  }
}

async function launch(binary) {
  assert(lstatSync(binary).isFile(), 'Invalid installed executable')
  const child = spawn(binary, [], { cwd: scratch, stdio: ['ignore', 'inherit', 'inherit'] })
  await once(child, 'spawn')
  const alive = () => child.exitCode === null && child.signalCode === null
  try {
    const deadline = performance.now() + 60_000
    while (!existsSync(lock) || !existsSync(configPath)) {
      assert(alive(), 'Installed app exited before opening the workspace')
      assert(performance.now() < deadline, 'Installed app did not create the expected workspace')
      await sleep(200)
    }
    await sleep(3000)
    assert(alive(), 'Installed app closed during startup')
    checkWorkspaceOpen(child.pid)
    checkData()
  } finally {
    if (alive()) {
      const exited = once(child, 'exit', { signal: AbortSignal.timeout(15_000) })
      child.kill()
      try {
        await exited
      } catch (error) {
        if (alive()) child.kill('SIGKILL')
        throw error
      }
    }
  }
  await sleep(1000)
  checkData()
}

for (const [i, version] of versions.entries()) {
  console.log((i ? 'Upgrading to ' : 'Installing ') + version + ' on ' + target)
  const binary = install(version, i)
  if (i) checkData()
  else absent(data)
  await launch(binary)
  if (!i) {
    const config = readConfig()
    assert.equal(config.projects.length, 1)
    const original = config.projects[0]
    assert.equal(original.name, 'Welcome')
    mkdirSync(fixture)
    writeFileSync(marker, 'LiteAMP upgrade fixture', { flag: 'wx' })
    config.selected = '0123456789abcdef0123456789abcdef'
    config.projects.push({ ...original, id: config.selected, root: fixture, name: 'Upgrade test', host: 'upgrade.localhost' })
    config.launch.closeToTray = true
    expected = config
    writeFileSync(configPath, JSON.stringify(config))
    checkData()
  }
  console.log('Verified installed ' + version + ' and workspace access')
}
