import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { parseVersion, readVersion } from './version.mjs'

const targets = {
  'win32-x64': { bundle: 'nsis', arch: 'x64-setup', suffix: 'windows-x64-setup.exe' },
  'darwin-arm64': { bundle: 'dmg', arch: 'aarch64', suffix: 'macos-arm64.dmg' },
  'linux-x64': { bundle: 'deb', arch: 'amd64', suffix: 'linux-amd64.deb' },
}

export function releaseInfo(tag, version = readVersion()) {
  const info = parseVersion(version)
  if (tag !== undefined && tag !== info.tag) throw new Error('Expected tag ' + info.tag + ', got ' + tag)
  return info
}

function filename(info, target) {
  return 'LiteAMP-' + info.version + '-' + targets[target].suffix
}

function checksum(path, name) {
  const stat = lstatSync(path)
  if (!stat.isFile() || !stat.size) throw new Error('Expected a nonempty installer at ' + path)
  const hash = createHash('sha256').update(readFileSync(path)).digest('hex')
  return hash + '  ' + name + '\n'
}

// Debian sorts "1.0.0-beta.1" AFTER "1.0.0". The native package needs
// "1.0.0~beta.1" so a stable upgrade is recognized as newer.
function stageDebian(source, dest, info) {
  const version = info.version.replace('-beta.', '~beta.')
  const field = (file, key) => execFileSync('dpkg-deb', ['-f', file, key], { encoding: 'utf8' }).trim()
  if (field(source, 'Architecture') !== 'amd64') throw new Error('Unexpected Debian architecture')
  const current = field(source, 'Version')
  if (version === current) return copyFileSync(source, dest)
  if (current !== info.version) throw new Error('Unexpected Debian version ' + current)
  const dir = mkdtempSync(join(tmpdir(), 'liteamp-deb-'))
  try {
    execFileSync('dpkg-deb', ['-R', source, dir])
    const control = join(dir, 'DEBIAN', 'control')
    writeFileSync(control, readFileSync(control, 'utf8').replace(/^Version: .+$/m, 'Version: ' + version))
    execFileSync('dpkg-deb', ['--root-owner-group', '-b', dir, dest])
    if (field(dest, 'Version') !== version) throw new Error('Incorrect Debian package version')
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

export function stage(info, target, build = 'target/release/bundle', output = 'release-output') {
  const { bundle, arch, suffix } = targets[target]
  const dir = join(build, bundle)
  const expected = 'LiteAMP_' + info.version + '_' + arch + suffix.slice(suffix.lastIndexOf('.'))
  const matches = readdirSync(dir).filter(name => name.toLowerCase() === expected.toLowerCase())
  if (matches.length !== 1) throw new Error('Expected exactly one ' + expected + ' in ' + dir)
  const source = join(dir, matches[0])
  const folder = join(output, info.version, target)
  const name = filename(info, target)
  const dest = join(folder, name)
  mkdirSync(folder, { recursive: true })
  if (bundle === 'deb') stageDebian(source, dest, info)
  else {
    if (bundle === 'dmg') execFileSync('hdiutil', ['verify', source], { stdio: 'inherit' })
    copyFileSync(source, dest)
  }
  const sum = checksum(dest, name)
  writeFileSync(dest + '.sha256', sum)
  return { path: dest, sum }
}

// Only emit a combined manifest if all three jobs supplied their expected files.
export function verify(info, output = 'release-output') {
  const root = join(output, info.version)
  const assets = []
  let sums = ''
  for (const target of Object.keys(targets)) {
    const name = filename(info, target)
    const path = join(root, target, name)
    const sum = checksum(path, name)
    if (sum !== readFileSync(path + '.sha256', 'utf8')) throw new Error('Checksum mismatch for ' + name)
    assets.push(path)
    sums += sum
  }
  const manifest = join(root, 'SHA256SUMS')
  writeFileSync(manifest, sums)
  return [...assets, manifest]
}

function main(command) {
  const tag = process.env.GITHUB_REF_TYPE === 'tag' ? process.env.GITHUB_REF_NAME : undefined
  const info = releaseInfo(tag)
  if (command === 'verify') {
    console.log(verify(info).join('\n'))
    return
  }
  const target = process.platform + '-' + process.arch
  if (!Object.hasOwn(targets, target)) throw new Error('No native package configured for ' + target)
  if (command === 'build') {
    execFileSync(process.execPath, [
      'node_modules/@tauri-apps/cli/tauri.js', 'build', '--bundles', targets[target].bundle, '--', '--locked',
    ], { stdio: 'inherit' })
  } else if (command !== 'stage') throw new Error('Expected build, stage or verify')
  const result = stage(info, target)
  console.log(result.path + '\n' + result.sum)
}

if (import.meta.main) {
  try {
    main(process.argv[2])
  } catch (error) {
    console.error(error.message)
    process.exitCode = 1
  }
}
