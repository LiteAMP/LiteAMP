import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { delimiter, dirname, join } from 'node:path'
import test from 'node:test'
import { readVersion, versionFiles } from './version.mjs'

// Allow only platform essentials. Never inherit Make flags, credentials or Git configuration.
const env = Object.fromEntries(Object.entries(process.env).filter(
  ([key]) => /^(SystemRoot|WINDIR|COMSPEC|PATHEXT|OS)$/i.test(key),
))
env.PATH = dirname(process.execPath) + delimiter + process.env.PATH
const make = ['make', 'gmake', 'mingw32-make'].find(command =>
  spawnSync(command, ['--version'], { cwd: tmpdir(), env, encoding: 'utf8' }).stdout?.includes('GNU Make'),
)
const options = { skip: make ? false : 'Requires GNU Make' }
const beta = '1.0.0-beta.1'

function fixture(t, version = beta) {
  const cwd = mkdtempSync(join(tmpdir(), 'liteamp-make-'))
  t.after(() => rmSync(cwd, { recursive: true, force: true }))
  const path = file => join(cwd, file)
  for (const dir of ['scripts', 'src-tauri', 'crates/engine']) mkdirSync(path(dir), { recursive: true })
  for (const file of ['Makefile', 'scripts/version.mjs', 'scripts/release.mjs', 'scripts/make-release.mjs']) {
    copyFileSync(new URL('../' + file, import.meta.url), path(file))
  }
  const write = (file, contents) => writeFileSync(path(file), contents)
  const pkg = name => 'name = "' + name + '"\nversion = "' + version + '"\n'
  write('package.json', JSON.stringify({ version }))
  write('package-lock.json', JSON.stringify({ version, packages: { '': { version } } }))
  write('src-tauri/tauri.conf.json', JSON.stringify({ version }))
  write('src-tauri/Cargo.toml', '[package]\n' + pkg('liteamp'))
  write('crates/engine/Cargo.toml', '[package]\n' + pkg('liteamp-engine'))
  write('Cargo.lock', '[[package]]\n' + pkg('liteamp') + '[[package]]\n' + pkg('liteamp-engine'))
  write('scripts/packages.mjs', [
    "import { appendFileSync, existsSync } from 'node:fs'",
    "import { readVersion } from './version.mjs'",
    "if (process.argv[2] !== 'build') throw Error('Expected build')",
    "appendFileSync('builds', readVersion() + '\\n')",
    "if (existsSync('fail-build')) process.exit(1)",
  ].join('\n'))

  const contents = () => versionFiles.map(file => readFileSync(path(file), 'utf8'))
  const before = contents()
  function run(args, success = true) {
    const result = spawnSync(make, args, {
      cwd, encoding: 'utf8', timeout: 15_000,
      env: {
        ...env, HOME: cwd, USERPROFILE: cwd, TMPDIR: cwd, TMP: cwd, TEMP: cwd,
        GIT_DIR: path('no-repository'), GIT_CONFIG_GLOBAL: path('no-gitconfig'), GIT_CONFIG_NOSYSTEM: '1',
        GIT_ALLOW_PROTOCOL: 'none', GIT_TERMINAL_PROMPT: '0', GIT_TRACE: path('git.trace'),
      },
    })
    assert.ifError(result.error)
    assert.equal(result.status === 0, success, args.join(' ') + '\n' + result.stdout + result.stderr)
    assert.equal(existsSync(path('git.trace')), false, 'Unexpected Git invocation')
    if (!success || args.includes('DRY_RUN=1')) assert.deepEqual(contents(), before)
    return result.stdout
  }
  const builds = () => existsSync(path('builds')) ? readFileSync(path('builds'), 'utf8') : ''
  return { cwd, run, builds, write }
}

for (const [current, targets] of [
  [beta, ['1.0.0-beta.2', '1.0.0-beta.2', '1.1.0-beta.1', '2.0.0-beta.1', '1.0.0-beta.2', '1.0.0-rc.1']],
  ['1.0.0-rc.9', ['1.0.0-rc.10', '1.0.0-rc.10', '1.1.0-rc.1', '2.0.0-rc.1', null, '1.0.0-rc.10']],
  ['1.2.3', ['1.2.4', '1.2.4', '1.3.0', '2.0.0', '1.2.4-beta.1', '1.2.4-rc.1']],
]) {
  test('release shortcuts build once with synchronized versions from ' + current, options, t => {
    for (const [i, suffix] of ['', ':patch', ':minor', ':major', ':beta', ':rc'].entries()) {
      const { cwd, run, builds } = fixture(t, current)
      if (targets[i] === null) {
        run(['release' + suffix], false)
        assert.equal(builds(), '')
        continue
      }
      run(['release' + suffix])
      assert.equal(builds(), targets[i] + '\n', suffix)
      assert.equal(readVersion(cwd), targets[i])
    }
  })
}

test('explicit versions support beta and deliberate stable promotion', options, t => {
  const { cwd, run, builds } = fixture(t)
  run(['release', '1.0.0'], false)
  run(['release', '1.0.0-beta.12', 'PUSH=0'])
  run(['release', '1.0.0', 'STABLE=1'])
  assert.equal(builds(), '1.0.0-beta.12\n1.0.0\n')
  assert.equal(readVersion(cwd), '1.0.0')
})

test('an exact RC can follow any beta, with explicit confirmation to promote to stable', options, t => {
  const { cwd, run, builds } = fixture(t, '1.0.0-beta.99')
  assert.match(run(['release:rc', 'PUSH=1', 'DRY_RUN=1']), /v1\.0\.0-rc\.1/)
  run(['release', '1.0.0-rc.1'])
  assert.equal(readVersion(cwd), '1.0.0-rc.1')
  assert.equal(builds(), '1.0.0-rc.1\n')

  const rc = fixture(t, '1.0.0-rc.10')
  rc.run(['release', '1.0.0-beta.99'], false)
  rc.run(['release', '1.0.0-rc.9'], false)
  rc.run(['release', '1.0.0'], false)
  rc.run(['release', '1.0.0', 'PUSH=1', 'DRY_RUN=1'], false)
  rc.run(['release:rc', 'STABLE=1'], false)
  rc.run(['release', '1.0.0', 'STABLE=1'])
  assert.equal(rc.builds(), '1.0.0\n')
})

test('previews and rejected goals leave all six files untouched and run no build', options, t => {
  const { cwd, run, builds } = fixture(t)
  assert.match(run(['release:minor', 'DRY_RUN=1']), /1\.1\.0-beta\.1/)
  assert.match(run(['release', 'DRY_RUN=1', 'PUSH=1']), /v1\.0\.0-beta\.2/)
  for (const args of [
    ['release:unknown'], ['release', 'release:patch'], ['release', '1.0.0-beta.0'],
    ['release', '1.0.0-rc.0'], ['release', '1.0.0-rc.01'], ['release', '1.0.0-rc.1-beta.2'],
    ['release', '0.9.0-beta.1'], ['release', '1.2.3', 'unexpected'],
    ['release', 'STABLE=1'], ['release', 'PUSH=yes'], ['release', 'DRY_RUN=2'],
    ['release', 'DRY_RUN=$(file >expanded,1)invalid'],
  ]) run(args, false)
  assert.equal(existsSync(join(cwd, 'expanded')), false, 'Make expanded a user-supplied expression')
  assert.equal(builds(), '')
})

test('a failed package build restores all version files byte for byte', options, t => {
  const { run, builds, write } = fixture(t)
  write('fail-build', '')
  run(['release:major'], false)
  assert.equal(builds(), '2.0.0-beta.1\n')
})
