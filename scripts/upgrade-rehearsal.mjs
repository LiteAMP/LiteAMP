// Stage only this runner's native packages. No release, tag or asset uploads.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { lstatSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { updateAssets } from './packages.mjs'
import { writeTestManifest } from './updater.mjs'
import { parseVersion, readVersion, setVersion } from './version.mjs'

const baseline = parseVersion('1.0.0-beta.3')
const candidates = ['1.0.0-beta.4', '1.0.0-rc.1'].map(parseVersion)
const target = process.platform + '-' + process.arch
const output = 'release-output'

function nativeAsset(info) {
  const asset = updateAssets(info, output).find(a => a.target === target)
  if (!asset) throw new Error('Unsupported upgrade test platform ' + target)
  return asset
}

function hash(data) {
  return createHash('sha256').update(data).digest('hex')
}

// Pin the published beta.3 manifest and checksums independently of the download.
// The Rust verifier also checks the actual update payload with LiteAMP's key.
async function download(name, expected, folder) {
  if (!/^[a-f0-9]{64}$/.test(expected)) throw new Error('Missing digest for ' + name)
  const url = 'https://github.com/LiteAMP/LiteAMP/releases/download/' + baseline.tag + '/' + name
  for (let attempt = 1; ; attempt++) {
    let bytes
    try {
      const response = await fetch(url, { signal: AbortSignal.timeout(90_000) })
      if (!response.ok) throw new Error(name + ' returned HTTP ' + response.status)
      bytes = Buffer.from(await response.arrayBuffer())
    } catch (error) {
      if (attempt >= 3) throw error
      await sleep(2000 * attempt)
      continue
    }
    if (hash(bytes) !== expected) throw new Error('Unexpected published bytes for ' + name)
    writeFileSync(join(folder, name), bytes)
    return bytes
  }
}

async function fetchBaseline() {
  const base = join(output, baseline.version)
  const folder = join(base, target)
  mkdirSync(folder, { recursive: true })
  await download('latest.json', 'ca8563139522747005d54596a0d9baf39fb436ed6707f6f45c2b05fcd2813c6a', base)
  const sums = await download('SHA256SUMS', 'b2f78d8d0425f53a0eb2f4bc3d611b216dc76debf663b0aa257a1900e0b01e57', base)
  const files = [nativeAsset(baseline).name]
  if (process.platform === 'darwin') files.push('LiteAMP-' + baseline.version + '-macos-arm64.dmg')
  for (const name of files) {
    const digest = sums.toString().split(/\r?\n/).find(s => s.endsWith('  ' + name))?.slice(0, 64)
    await download(name, digest, folder)
  }
  console.log('Verified published beta.3 checksums for ' + target)
}

function buildCandidates() {
  const original = readVersion()
  if (![baseline.version, ...candidates.map(c => c.version)].includes(original)) {
    throw new Error('The beta.3 upgrade rehearsal requires the corresponding LiteAMP source.')
  }
  try {
    for (const info of candidates) {
      setVersion(info.version)
      execFileSync(process.execPath, ['scripts/packages.mjs', 'build'], { stdio: 'inherit' })
    }
  } finally {
    setVersion(original)
  }
}

function signCandidates() {
  const key = process.env.LITEAMP_UPDATER_PRIVATE_KEY
  delete process.env.LITEAMP_UPDATER_PRIVATE_KEY
  for (const info of candidates) {
    const asset = nativeAsset(info)
    const stat = lstatSync(asset.path)
    const sum = readFileSync(asset.path + '.sha256', 'utf8')
    if (!stat.isFile() || !stat.size || sum !== hash(readFileSync(asset.path)) + '  ' + asset.name + '\n') {
      throw new Error('Incomplete or changed package ' + asset.name)
    }
    writeTestManifest(info, output, asset, key)
    console.log('Signed ' + asset.name + ' for the local verification step')
  }
}

switch (process.argv[2]) {
  case 'prepare':
    await fetchBaseline()
    buildCandidates()
    break
  case 'sign':
    signCandidates()
    break
  default:
    throw new Error('Expected prepare or sign')
}
