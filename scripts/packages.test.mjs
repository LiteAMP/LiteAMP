import test from 'node:test'
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { releaseInfo, stage, verify } from './packages.mjs'
import { createDraft } from './draft.mjs'

const beta = releaseInfo('v1.0.0-beta.1', '1.0.0-beta.1')
const stable = releaseInfo('v1.0.0', '1.0.0')

function scratch(t) {
  const dir = mkdtempSync(join(tmpdir(), 'liteamp-packages-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  return dir
}

function fixtures(t, info) {
  const root = scratch(t)
  const files = []
  const targets = {
    'win32-x64': 'windows-x64-setup.exe',
    'linux-x64': 'linux-amd64.deb',
    'darwin-arm64': 'macos-arm64.dmg',
  }
  for (const [target, suffix] of Object.entries(targets)) {
    const dir = join(root, info.version, target)
    mkdirSync(dir, { recursive: true })
    const name = 'LiteAMP-' + info.version + '-' + suffix
    const file = join(dir, name)
    writeFileSync(file, target)
    writeFileSync(file + '.sha256', createHash('sha256').update(target).digest('hex') + '  ' + name + '\n')
    files.push(file)
  }
  return { root, files }
}

test('an exact tag is required, with no channel or version substitution', () => {
  for (const tag of ['v1.0.0', 'v1.0.0-beta.2', '1.0.0-beta.1', 'v1.0.0-beta.1/other']) {
    assert.throws(() => releaseInfo(tag, beta.version), /Expected tag/)
  }
})

test('staging ignores stale builds and creates a reproducible sidecar', t => {
  const root = scratch(t)
  const dir = join(root, 'nsis')
  mkdirSync(dir)
  writeFileSync(join(dir, 'LiteAMP_0.6.0_x64-setup.exe'), 'old')
  assert.throws(() => stage(beta, 'win32-x64', root, root), /Expected exactly one/)
  const file = join(dir, 'LiteAMP_1.0.0-beta.1_x64-setup.exe')
  writeFileSync(file, '')
  assert.throws(() => stage(beta, 'win32-x64', root, root), /nonempty/)
  writeFileSync(file, 'current')
  const result = stage(beta, 'win32-x64', root, root)
  assert.equal(readFileSync(result.path, 'utf8'), 'current')
  assert.equal(readFileSync(result.path + '.sha256', 'utf8'), result.sum)
  assert.match(result.sum, /^[0-9a-f]{64}  LiteAMP-1\.0\.0-beta\.1-windows-x64-setup\.exe\n$/)
})

test('only the three verified assets and their combined manifest reach a draft', t => {
  for (const info of [beta, stable]) {
    const { root, files } = fixtures(t, info)
    writeFileSync(join(root, 'not-an-installer.txt'), 'ignore me')
    const calls = []
    createDraft(info, root, args => { calls.push(args); return '' })
    assert.equal(calls.length, 2)
    const args = calls[1]
    assert.deepEqual(args.slice(0, 3), ['release', 'create', info.tag])
    assert.ok(args.includes('--draft') && args.includes('--verify-tag'))
    assert.equal(args.includes('--prerelease'), info.prerelease)
    assert.equal(args.includes('--latest=false'), info.prerelease)
    const manifest = join(root, info.version, 'SHA256SUMS')
    assert.deepEqual(args.slice(-4).sort(), [...files, manifest].sort())
    const sums = readFileSync(manifest, 'utf8').trim().split('\n')
    assert.equal(sums.length, 3)
    assert.ok(sums.every(line => /^[0-9a-f]{64}  LiteAMP-[\w.-]+$/.test(line)))
  }
})

test('missing, empty, changed or incorrectly named downloads never reach GitHub', t => {
  for (const change of [
    file => rmSync(file),
    file => writeFileSync(file, ''),
    file => writeFileSync(file, 'corrupt'),
    file => writeFileSync(file + '.sha256', 'wrong'),
  ]) {
    const { root, files } = fixtures(t, beta)
    change(files[1])
    let calls = 0
    assert.throws(() => createDraft(beta, root, () => { calls++; return '' }))
    assert.equal(calls, 0)
  }
})

test('existing releases and drafts are never overwritten', t => {
  const { root } = fixtures(t, beta)
  assert.throws(() => createDraft(beta, root, args => {
    assert.equal(args[0], 'api')
    return 'v0.9.0\n' + beta.tag + '\n'
  }), /already exists/)
})

test('Debian treats the stable package as an upgrade from the beta', { skip: process.platform !== 'linux' }, t => {
  const root = scratch(t)
  const pkg = join(root, 'fixture')
  mkdirSync(join(pkg, 'DEBIAN'), { recursive: true })
  mkdirSync(join(root, 'deb'))
  writeFileSync(join(pkg, 'DEBIAN', 'control'), [
    'Package: liteamp', 'Architecture: amd64', 'Version: ' + beta.version,
    'Maintainer: Test <test@example.test>', 'Description: Test only', '',
  ].join('\n'))
  execFileSync('dpkg-deb', ['--root-owner-group', '-b', pkg, join(root, 'deb', 'liteamp_' + beta.version + '_amd64.deb')])
  const { path } = stage(beta, 'linux-x64', root, root)
  const version = execFileSync('dpkg-deb', ['-f', path, 'Version'], { encoding: 'utf8' }).trim()
  assert.equal(version, '1.0.0~beta.1')
  execFileSync('dpkg', ['--compare-versions', version, 'lt', stable.version])
})
