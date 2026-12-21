import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import test from 'node:test'
import { parseVersion, readVersion, setVersion, versionFiles } from './version.mjs'

// Only @ slots may change. Several dependency versions intentionally match
// the initial release. Exercise reordered keys, CRLF and missing final newlines.
const files = {
  'package.json': '{ "name": "liteamp", "extra": [{"version":"0.6.0"}], "version" : "@" }\n',
  'package-lock.json': [
    '{ "packages": {',
    '    "node_modules/example": { "version": "0.6.0" },',
    '    "": {"name":"liteamp", "version":"@"}',
    '  },',
    '  "version": "@", "lockfileVersion": 3',
    '}',
    '',
  ].join('\r\n'),
  'src-tauri/tauri.conf.json': '{"productName":"LiteAMP","version":"@","plugins":{"version":"0.6.0"}}',
  'src-tauri/Cargo.toml': '[package]\r\nname="liteamp"\r\nversion = "@" # 0.6.0\r\n[dependencies.foo]\r\nversion = "0.6.0"\r\n',
  'crates/engine/Cargo.toml': "[package]\nversion='@'\nname = 'liteamp-engine'\n[dependencies]\nfoo = { version = '0.6.0' }",
  'Cargo.lock': [
    '# Cargo lockfile',
    'version = 4',
    '',
    '[[package]]',
    'name = "liteamp-engine"',
    'version = "@"',
    '',
    '[[package]]',
    'name = "other"',
    'version = "0.6.0"',
    '',
    '[[package]]',
    'name = "liteamp"',
    'version = "0.6.0"',
    'source = "registry+https://example.test/index"',
    '',
    '[[package]]',
    'name = "liteamp"',
    'version = "@"',
  ].join('\r\n'),
}

function fixture(t, initial = '0.6.0') {
  const dir = mkdtempSync(join(tmpdir(), 'liteamp-version-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const script = join(dir, 'scripts/version.mjs')
  mkdirSync(dirname(script))
  copyFileSync(new URL('./version.mjs', import.meta.url), script)
  for (const [file, contents] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, file)), { recursive: true })
    writeFileSync(join(dir, file), contents.replaceAll('@', initial))
  }
  const run = (...args) => spawnSync(process.execPath, [script, ...args], { cwd: dir, encoding: 'utf8' })
  function verify(version) {
    for (const [file, contents] of Object.entries(files)) {
      assert.equal(readFileSync(join(dir, file), 'utf8'), contents.replaceAll('@', version), file)
    }
  }
  return { dir, run, verify }
}

test('release metadata separates beta and release candidate tags from stable releases', () => {
  for (const version of ['0.7.0-beta.1', '1.0.0-beta.21', '12.10.3-beta.100', '1.0.0-rc.1', '12.10.3-rc.100']) {
    assert.deepEqual(parseVersion(version), { version, tag: 'v' + version, prerelease: true })
  }
  for (const version of ['1.0.0', '2.31.5']) {
    assert.deepEqual(parseVersion(version), { version, tag: 'v' + version, prerelease: false })
  }
})

test('rejects malformed versions, unsupported release channels and stable versions below 1.0.0', () => {
  for (const version of [
    null, 1, ['1.0.0'], '', '0.6.0', '0.99.99', '1', '1.2', '01.0.0', '1.01.0', '1.0.01',
    'v1.0.0', '1.0.0 ', '1.0.0\n', '1.0.0+build', '1.2.3-alpha.1', '0.1.0-beta', '0.1.0-beta.0',
    '0.1.0-beta.01', '1.0.0-beta.-1', '1.0.0-beta.1.1', '1.0.0-beta.1+extra',
    '1.0.0-rc', '1.0.0-rc.0', '1.0.0-rc.01', '1.0.0-rc.-1', '1.0.0-RC.1', '1.0.0-rc.1.1', '1.0.0-rc.1+extra',
  ]) {
    assert.throws(() => parseVersion(version), /Expected/, String(version))
  }
})

test('set migrates the baseline and changes exactly eight fields, preserving formatting', (t) => {
  assert.equal(typeof setVersion, 'function')
  assert.deepEqual(versionFiles, Object.keys(files))
  const { dir, run, verify } = fixture(t)
  assert.equal(readVersion(dir), '0.6.0')
  for (const version of ['0.7.0-beta.1', '0.7.0-beta.12', '1.0.0-rc.1', '1.0.0']) {
    const result = run('set', version)
    assert.equal(result.status, 0, result.stderr)
    assert.equal(readVersion(dir), version)
    verify(version)
    assert.equal(run('check').stdout.trim(), version)
    assert.equal(run('check', version).status, 0)
  }
  const wrong = run('check', '1.0.1')
  assert.equal(wrong.status, 1)
  assert.match(wrong.stderr, /1\.0\.1.*1\.0\.0/)
  verify('1.0.0')
})

test('mismatches in any of the eight fields are detected', (t) => {
  const version = '1.0.0'
  const { dir, verify } = fixture(t, version)
  for (const [file, contents] of Object.entries(files)) {
    const path = join(dir, file)
    for (const slot of contents.matchAll(/@/g)) {
      const mismatched = contents.slice(0, slot.index) + '2.0.0' + contents.slice(slot.index + 1)
      writeFileSync(path, mismatched.replaceAll('@', version))
      assert.throws(() => readVersion(dir), /differs from package\.json/)
      writeFileSync(path, contents.replaceAll('@', version))
    }
  }
  verify(version)
})

test('a missing npm lockfile root never falls back to a dependency version', (t) => {
  const { dir, run } = fixture(t)
  const path = join(dir, 'package-lock.json')
  const broken = readFileSync(path, 'utf8').replace('"":', '"node_modules/other":')
  writeFileSync(path, broken)
  assert.throws(() => readVersion(dir), /package-lock\.json/)
  assert.equal(run('set', '1.0.0').status, 1)
  assert.equal(readFileSync(path, 'utf8'), broken)
})

test('missing, duplicate and mismatched lock entries fail before any write', (t) => {
  const { dir, run } = fixture(t, '1.0.0')
  const lock = join(dir, 'Cargo.lock')
  const original = readFileSync(lock, 'utf8')
  for (const broken of [
    original.replace('"liteamp-engine"', '"other-engine"'),
    original + '\n[[package]]\nname="liteamp"\nversion="1.0.0"',
    original.replace('1.0.0', '2.0.0'),
  ]) {
    writeFileSync(lock, broken)
    for (const command of [['check'], ['set', '2.4.0']]) {
      const result = run(...command)
      assert.equal(result.status, 1)
      assert.match(result.stderr, /Cargo\.lock/)
      assert.equal(readFileSync(lock, 'utf8'), broken)
      assert.equal(readFileSync(join(dir, 'package.json'), 'utf8'), files['package.json'].replace('@', '1.0.0'))
    }
  }
})

test('invalid targets and CLI arguments never write', (t) => {
  const { run, verify } = fixture(t)
  for (const args of [[], ['set'], ['set', '0.6.0'], ['set', '1.0.0-beta.0'], ['set', '1.0.0', 'extra']]) {
    assert.equal(run(...args).status, 1)
    verify('0.6.0')
  }
})
