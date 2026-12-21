import test from 'node:test'
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join } from 'node:path'
import { releaseInfo, stage, verify } from './packages.mjs'
import { createDraft } from './draft.mjs'

const beta = releaseInfo('v1.0.0-beta.1', '1.0.0-beta.1')
const bridge = releaseInfo('v1.0.0-beta.4', '1.0.0-beta.4')
const rc = releaseInfo('v1.0.0-rc.1', '1.0.0-rc.1')
const stable = releaseInfo('v1.0.0', '1.0.0')

function scratch(t) {
  const dir = mkdtempSync(join(tmpdir(), 'liteamp-packages-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  return dir
}

function fixtures(t, info) {
  const root = scratch(t)
  const files = []
  const targets = [
    ['win32-x64', 'windows-x64-setup.exe'],
    ['linux-x64', 'linux-amd64.deb'],
    ['darwin-arm64', 'macos-arm64.dmg'],
    ['darwin-arm64', 'macos-arm64.app.tar.gz'],
  ]
  for (const [target, suffix] of targets) {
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

// Synthetic packets only. These tests run before npm ci and never open
// a real signing key or execute the Tauri CLI.
function packet(size, id) {
  return Buffer.concat([Buffer.from(size === 42 ? 'Ed' : 'ED'), Buffer.alloc(8, id), Buffer.alloc(size - 10)]).toString('base64')
}

function fakeSigner(info, { id = 1, version = info.version } = {}) {
  const signatures = new Map()
  return {
    signatures,
    privateKey: '  fake\r\nkey  ',
    publicKey: Buffer.from('untrusted comment: test\r\n' + packet(42, 1) + '\r\n').toString('base64'),
    run(node, [cli, ...args], options) {
      const path = args.at(-1)
      const name = basename(path)
      assert.equal(node, process.execPath)
      assert.match(cli, /tauri\.js$/)
      assert.deepEqual(args, ['signer', 'sign', '--app-version', info.version, path])
      assert.equal(options.stdio, 'ignore')
      assert.equal(options.env.TAURI_SIGNING_PRIVATE_KEY, 'fakekey')
      assert.equal(options.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD, '')
      assert.ok(!('GH_TOKEN' in options.env))
      const data = [
        'untrusted comment: fixture', packet(74, id),
        'trusted comment: timestamp:123\tfile:' + name + '\tversion:' + version,
        Buffer.alloc(64).toString('base64'), '',
      ]
      const signature = Buffer.from(data.join('\n')).toString('base64')
      signatures.set(name, signature)
      writeFileSync(path + '.sig', signature + '\r\n')
    },
  }
}

test('an exact tag is required, with no channel or version substitution', () => {
  for (const tag of ['v1.0.0', 'v1.0.0-beta.2', 'v1.0.0-rc.1', '1.0.0-beta.1', 'v1.0.0-beta.1/other']) {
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

test('macOS stages the DMG and a single-root app archive with executable and no metadata', t => {
  const root = scratch(t)
  const source = join(root, 'dmg', 'LiteAMP_' + beta.version + '_aarch64.dmg')
  mkdirSync(join(root, 'dmg'))
  writeFileSync(source, 'disk image')
  const app = join(root, 'macos', 'LiteAMP.app', 'Contents')
  mkdirSync(join(app, 'MacOS'), { recursive: true })
  writeFileSync(join(app, 'Info.plist'), 'info')
  writeFileSync(join(app, '._junk'), 'x')
  writeFileSync(join(app, '.DS_Store'), 'x')
  const verifyImage = (cmd, args) => {
    assert.equal(cmd, 'hdiutil')
    assert.deepEqual(args, ['verify', source])
  }
  const build = () => stage(beta, 'darwin-arm64', root, root, verifyImage)
  assert.throws(build, /Missing LiteAMP.app executable/)
  writeFileSync(join(app, 'MacOS', 'liteamp'), 'binary', { mode: 0o755 })
  const { path } = build()
  assert.equal(readFileSync(path, 'utf8'), 'disk image')
  const archive = path.replace(/\.dmg$/, '.app.tar.gz')
  const entries = execFileSync('tar', ['-tzf', archive], { encoding: 'utf8' }).trim().split(/\r?\n/)
  assert.ok(entries.includes('LiteAMP.app/Contents/MacOS/liteamp'))
  assert.ok(entries.every(name => name.startsWith('LiteAMP.app/') && !name.match(/\._junk|\.DS_Store/)))
  assert.ok(readFileSync(archive + '.sha256', 'utf8').startsWith(createHash('sha256').update(readFileSync(archive)).digest('hex')))
})

test('only the four verified assets, their checksums and the signed update feed reach a draft', t => {
  for (const info of [beta, bridge, rc, stable]) {
    const { root, files } = fixtures(t, info)
    writeFileSync(join(root, 'not-an-installer.txt'), 'ignore me')
    const calls = []
    const signer = fakeSigner(info)
    createDraft(info, root, args => { calls.push(args); return '' }, signer)
    assert.equal(calls.length, 2)
    const args = calls[1]
    assert.deepEqual(args.slice(0, 3), ['release', 'create', info.tag])
    assert.ok(args.includes('--draft') && args.includes('--verify-tag'))
    assert.equal(args.includes('--prerelease'), info.prerelease)
    assert.equal(args.includes('--latest=false'), info.prerelease)
    const notes = args[args.indexOf('--notes') + 1]
    assert.equal(notes.includes('Beta for testing'), info === beta || info === bridge)
    assert.equal(notes.includes('updater bridge for 1.0.0-beta.2 and 1.0.0-beta.3'), info === bridge)
    assert.equal(notes.includes('find and install release candidates'), info === bridge)
    assert.equal(notes.includes('Release candidate for testing'), info === rc)
    assert.equal(notes.includes('1.0.0-beta.2 or 1.0.0-beta.3, install 1.0.0-beta.4 first'), info === rc)
    assert.equal(notes.includes('install this release candidate manually'), info === rc)
    const manifest = join(root, info.version, 'SHA256SUMS')
    const latest = join(root, info.version, 'latest.json')
    assert.deepEqual(args.slice(-6).sort(), [...files, manifest, latest].sort())
    assert.ok(!args.some(arg => arg.includes('fakekey') || arg.endsWith('.sig')))
    const sums = readFileSync(manifest, 'utf8').trim().split('\n')
    assert.equal(sums.length, 4)
    assert.ok(sums.every(line => /^[0-9a-f]{64}  LiteAMP-[\w.-]+$/.test(line)))
    const feed = JSON.parse(readFileSync(latest, 'utf8'))
    assert.equal(feed.version, info.version)
    assert.equal(signer.signatures.size, 3)
    assert.equal(Object.keys(feed.platforms).length, 3)
    for (const [platform, file] of [['windows-x86_64', files[0]], ['linux-x86_64', files[1]], ['darwin-aarch64', files[3]]]) {
      const name = basename(file)
      assert.ok(signer.signatures.has(name))
      assert.deepEqual(feed.platforms[platform], {
        signature: signer.signatures.get(name),
        url: 'https://github.com/LiteAMP/LiteAMP/releases/download/' + info.tag + '/' + name,
      })
    }
  }
})

test('missing key, mismatched key, wrong signed version and signer errors block uploads', t => {
  const { root } = fixtures(t, beta)
  const gh = args => { assert.equal(args[0], 'api'); return '' }
  const draft = signer => createDraft(beta, root, gh, signer)
  assert.throws(() => draft({ privateKey: ' \r\n' }), /LITEAMP_UPDATER_PRIVATE_KEY/)
  assert.throws(() => draft(fakeSigner(beta, { id: 2 })), /differs from the public key/)
  assert.throws(() => draft(fakeSigner(beta, { version: '9.0.0' })), /signed filename or version/)
  const bad = { ...fakeSigner(beta), run() { throw new Error('fakekey') } }
  assert.throws(() => draft(bad), error => error.message.includes('could not sign') && !error.message.includes('fakekey'))
})

test('missing, empty, changed or incorrectly named downloads never reach GitHub', t => {
  for (const change of [
    file => rmSync(file),
    file => writeFileSync(file, ''),
    file => writeFileSync(file, 'corrupt'),
    file => writeFileSync(file + '.sha256', 'wrong'),
  ]) {
    const { root, files } = fixtures(t, beta)
    change(files[3])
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

test('Debian upgrades beta to release candidate to stable in order', { skip: process.platform !== 'linux' }, t => {
  const root = scratch(t)
  const pkg = join(root, 'fixture')
  mkdirSync(join(pkg, 'DEBIAN'), { recursive: true })
  mkdirSync(join(root, 'deb'))
  let previous
  for (const [info, expected] of [
    [releaseInfo('v1.0.0-beta.3', '1.0.0-beta.3'), '1.0.0~beta.3'],
    [rc, '1.0.0~rc.1'],
    [stable, '1.0.0'],
  ]) {
    writeFileSync(join(pkg, 'DEBIAN', 'control'), [
      'Package: liteamp', 'Architecture: amd64', 'Version: ' + info.version,
      'Maintainer: Test <test@example.test>', 'Description: Test only', '',
    ].join('\n'))
    const source = join(root, 'deb', 'liteamp_' + info.version + '_amd64.deb')
    execFileSync('dpkg-deb', ['--root-owner-group', '-b', pkg, source])
    const { path } = stage(info, 'linux-x64', root, root)
    const version = execFileSync('dpkg-deb', ['-f', path, 'Version'], { encoding: 'utf8' }).trim()
    assert.equal(version, expected)
    if (previous) execFileSync('dpkg', ['--compare-versions', previous, 'lt', version])
    previous = version
  }
})
