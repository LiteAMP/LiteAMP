import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { pathToFileURL } from 'node:url'
import { readVersion, versionFiles } from './version.mjs'

const initial = '1.0.0-beta.9'
const next = '1.0.0-beta.10'

function fixture(t, initialize = true) {
  const dir = mkdtempSync(join(tmpdir(), 'liteamp-release-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const cwd = join(dir, 'work')
  const bare = join(dir, 'origin.git')
  const hooks = join(dir, 'empty')
  const trace = join(dir, 'git.trace')
  for (const folder of [hooks, cwd, join(cwd, 'scripts'), join(cwd, 'src-tauri'), join(cwd, 'crates/engine')]) {
    mkdirSync(folder, { recursive: true })
  }

  // No inherited Git configuration, credentials, hooks, index or network transports.
  const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^(GIT|GH_|SSH_)/i.test(key)))
  Object.assign(env, {
    HOME: dir, USERPROFILE: dir, XDG_CONFIG_HOME: dir, GIT_CEILING_DIRECTORIES: dir,
    GIT_ALLOW_PROTOCOL: 'file', GIT_CONFIG_NOSYSTEM: '1', GIT_CONFIG_GLOBAL: join(dir, 'gitconfig'),
    GIT_ATTR_NOSYSTEM: '1', GIT_TERMINAL_PROMPT: '0', GIT_TEMPLATE_DIR: hooks,
    GIT_CONFIG_COUNT: '1', GIT_CONFIG_KEY_0: 'core.hooksPath', GIT_CONFIG_VALUE_0: hooks,
    GIT_AUTHOR_NAME: 'Test', GIT_COMMITTER_NAME: 'Test',
    GIT_AUTHOR_EMAIL: 'test@example.test', GIT_COMMITTER_EMAIL: 'test@example.test',
  })
  const options = { cwd, env, encoding: 'utf8', stdio: 'pipe' }
  const git = (...args) => execFileSync('git', args, options).trim()
  const origin = (...args) => git('--git-dir=' + bare, ...args)
  function release(...args) {
    const result = spawnSync(process.execPath, ['scripts/release.mjs', ...args], {
      ...options, env: { ...env, GIT_TRACE: trace },
    })
    if (result.error) throw result.error
    return result
  }
  function fails(pattern, ...args) {
    const result = release(...args)
    assert.equal(result.status, 1, result.stdout + result.stderr)
    assert.match(result.stderr, pattern)
  }
  function succeeds(...args) {
    const result = release(...args)
    assert.equal(result.status, 0, result.stderr)
    return result.stdout
  }

  for (const file of ['release.mjs', 'version.mjs']) {
    copyFileSync(new URL(file, import.meta.url), join(cwd, 'scripts', file))
  }
  const write = (file, text) => writeFileSync(join(cwd, file), text)
  const root = { version: initial }
  const pkg = (name) => 'name = "' + name + '"\nversion = "' + initial + '"\n'
  write('package.json', JSON.stringify(root))
  write('package-lock.json', JSON.stringify({ ...root, packages: { '': root } }))
  write('src-tauri/tauri.conf.json', JSON.stringify(root))
  write('src-tauri/Cargo.toml', '[package]\n' + pkg('liteamp'))
  write('crates/engine/Cargo.toml', '[package]\n' + pkg('liteamp-engine'))
  write('Cargo.lock', '[[package]]\n' + pkg('liteamp') + '[[package]]\n' + pkg('liteamp-engine'))
  if (initialize) {
    git('init', '-q', '-b', 'main')
    git('init', '-q', '--bare', '-b', 'main', bare)
    git('remote', 'add', 'origin', pathToFileURL(bare).href)
    git('add', '--', ...versionFiles)
    git('commit', '-qm', 'Initial fixture')
    git('push', 'origin', 'main')
  }
  return { cwd, trace, git, origin, succeeds, fails, write, options }
}

test('make release PUSH=1 sends the next beta to a local Git fixture only', t => {
  const { cwd, git, origin, options } = fixture(t)
  const env = { ...options.env }
  for (const key of ['MAKEFLAGS', 'MAKEFILES', 'MAKEOVERRIDES', 'MFLAGS', 'PUSH', 'STABLE', 'DRY_RUN']) {
    delete env[key]
  }
  const opts = { ...options, env }
  if (!spawnSync('make', ['--version'], opts).stdout?.includes('GNU Make')) return t.skip('Requires GNU Make')
  for (const file of ['Makefile', 'scripts/make-release.mjs']) {
    copyFileSync(new URL('../' + file, import.meta.url), join(cwd, file))
  }
  execFileSync('make', ['release', 'PUSH=1'], opts)
  assert.equal(readVersion(cwd), next)
  assert.equal(origin('tag', '--list'), 'v' + next)
  assert.equal(origin('rev-parse', 'v' + next + '^{}'), git('rev-parse', 'HEAD'))
})

test('a preview and rejected inputs run no Git commands and write no versions', (t) => {
  const { cwd, trace, succeeds, fails } = fixture(t, false)
  assert.match(succeeds(next), /Dry run/)
  assert.match(succeeds('1.0.0-rc.1'), /Dry run/)
  assert.match(succeeds(initial), /No commit/)
  assert.match(succeeds('1.0.0', '--stable'), /Dry run/)
  fails(/require --stable/, '1.0.0', '--push')
  fails(/Remove --stable/, next, '--stable', '--push')
  fails(/Remove --stable/, '1.0.0-rc.1', '--stable')
  fails(/downgrade/, '1.0.0-beta.8', '--push')
  fails(/downgrade/, '0.99.99-beta.11', '--push')
  fails(/Expected/, 'v1.0.0', '--push')
  fails(/Run node/, next, '--push', '--push')
  fails(/Run node/, next, '--unknown')
  assert.equal(readVersion(cwd), initial)
  assert.equal(existsSync(trace), false)
})

test('a beta commits only version files and pushes main and one annotated tag', (t) => {
  const { cwd, git, origin, succeeds, fails, write } = fixture(t)
  write('private.txt', 'untracked')
  git('tag', '-a', 'other', '-m', 'Unrelated')
  git('config', '--local', 'push.followTags', 'true')
  succeeds(next, '--push')
  assert.equal(readVersion(cwd), next)
  assert.equal(git('log', '-1', '--format=%s'), 'Release LiteAMP v' + next)
  assert.deepEqual(git('diff', '--name-only', 'HEAD^', 'HEAD').split('\n'), [...versionFiles].sort())
  assert.equal(git('ls-files', '--', 'private.txt'), '')
  assert.equal(origin('tag', '--list'), 'v' + next)
  assert.equal(origin('cat-file', '-t', 'v' + next), 'tag')
  assert.equal(origin('rev-parse', 'v' + next + '^{}'), git('rev-parse', 'HEAD'))
  assert.equal(origin('rev-parse', 'main'), git('rev-parse', 'HEAD'))
  fails(/exists locally/, next, '--push')
})

test('same version only tags, and stable promotion prevents a return to beta', (t) => {
  const { cwd, git, origin, succeeds, fails } = fixture(t)
  const head = git('rev-parse', 'HEAD')
  succeeds(initial, '--push')
  assert.equal(git('rev-parse', 'HEAD'), head)
  assert.equal(origin('rev-parse', 'v' + initial + '^{}'), head)
  succeeds('1.0.0', '--stable', '--push')
  assert.equal(readVersion(cwd), '1.0.0')
  assert.equal(origin('rev-parse', 'v1.0.0^{}'), git('rev-parse', 'HEAD'))
  fails(/downgrade/, next, '--push')
  fails(/downgrade/, '1.0.0-rc.42')
})

test('requires main, clean tracked files and index, and all six files under version control', (t) => {
  const { cwd, git, origin, fails, write } = fixture(t)
  git('switch', '-c', 'work')
  fails(/on main/, next, '--push')
  git('switch', 'main')
  write('note.txt', 'one')
  git('add', '--', 'note.txt')
  fails(/staged changes/, next, '--push')
  git('commit', '-qm', 'Track note')
  write('note.txt', 'two')
  fails(/tracked/, next, '--push')
  git('commit', '-qm', 'Edit note', '--', 'note.txt')
  git('rm', '--cached', 'Cargo.lock')
  git('commit', '-qm', 'Untrack lock')
  fails(/must track Cargo.lock/, next, '--push')
  assert.equal(readVersion(cwd), initial)
  assert.equal(origin('tag', '--list'), '')
})

test('remote duplicates and newer remote commits block changes before a local release', (t) => {
  const { cwd, git, origin, fails } = fixture(t)
  const head = git('rev-parse', 'HEAD')
  origin('tag', 'v' + next, 'main')
  fails(/exists on origin/, next, '--push')
  const newer = origin('commit-tree', 'main^{tree}', '-p', 'main', '-m', 'New remote commit')
  origin('update-ref', 'refs/heads/main', newer)
  fails(/origin\/main/, '1.0.0-beta.11', '--push')
  assert.equal(git('rev-parse', 'HEAD'), head)
  assert.equal(readVersion(cwd), initial)
  assert.equal(git('tag', '--list'), '')
})

test('an unsupported atomic push leaves the remote unchanged and reports a safe retry', (t) => {
  const { git, origin, fails } = fixture(t)
  const head = origin('rev-parse', 'main')
  origin('config', '--local', 'receive.advertiseAtomic', 'false')
  fails(/retry with git push --atomic/, next, '--push')
  assert.equal(origin('rev-parse', 'main'), head)
  assert.equal(origin('tag', '--list'), '')
  assert.equal(git('rev-parse', 'v' + next + '^{}'), git('rev-parse', 'HEAD'))
})
