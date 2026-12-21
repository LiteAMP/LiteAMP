import { execFileSync } from 'node:child_process'
import { readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { updateAssets } from './packages.mjs'

const cli = fileURLToPath(new URL('../node_modules/@tauri-apps/cli/tauri.js', import.meta.url))
const config = new URL('../src-tauri/tauri.conf.json', import.meta.url)

function decode(value) {
  const bytes = Buffer.from(value ?? '', 'base64')
  if (!bytes.length || bytes.toString('base64') !== value) throw new Error('Invalid updater key or signature')
  return bytes
}

// Tauri wraps a minisign text file in base64. The second line contains
// two algorithm bytes, the eight-byte key ID, then the key or signature.
function packet(text, size) {
  const [comment, payload, trusted, global] = decode(text).toString('utf8').trim().split(/\r?\n/)
  const bytes = decode(payload)
  if (!comment.startsWith('untrusted comment: ') || bytes.length !== size ||
      !['Ed', 'ED'].includes(bytes.toString('ascii', 0, 2))) throw new Error('Invalid updater key or signature')
  return { id: bytes.subarray(2, 10), trusted, global }
}

function sign({ path, name }, version, key, publicId, run) {
  const sidecar = path + '.sig'
  rmSync(sidecar, { force: true })
  try {
    // Keep the secret off the command line, and don't pass GitHub credentials
    // or untrusted environment overrides to the signer.
    run(process.execPath, [cli, 'signer', 'sign', '--app-version', version, path], {
      env: {
        PATH: process.env.PATH,
        TAURI_SIGNING_PRIVATE_KEY: key,
        TAURI_SIGNING_PRIVATE_KEY_PASSWORD: '',
      },
      stdio: 'ignore',
    })
  } catch {
    // Never propagate the signer's stderr or environment into Actions logs.
    throw new Error('Tauri could not sign ' + name + '. Check LITEAMP_UPDATER_PRIVATE_KEY.')
  }
  const signature = readFileSync(sidecar, 'utf8').trim()
  const { id, trusted, global } = packet(signature, 74)
  if (!publicId.equals(id)) throw new Error('Updater signing key differs from the public key configured in LiteAMP')
  if (!trusted?.startsWith('trusted comment: ') ||
      !trusted.endsWith('\tfile:' + name + '\tversion:' + version) || decode(global).length !== 64) {
    throw new Error('Unexpected signed filename or version for ' + name)
  }
  return signature
}

export function writeUpdaterManifest(info, output, options) {
  return writeManifest(info, output, updateAssets(info, output), options)
}

// The upgrade rehearsal never combines or uploads packages across runners.
export function writeTestManifest(info, output, asset, privateKey) {
  return writeManifest(info, output, [asset], { privateKey })
}

function writeManifest(info, output, assets, { privateKey, publicKey, run = execFileSync } = {}) {
  const key = privateKey?.replace(/\s/g, '')
  if (!key) throw new Error('Set LITEAMP_UPDATER_PRIVATE_KEY before creating a release draft.')
  const pub = publicKey ?? JSON.parse(readFileSync(config, 'utf8')).plugins.updater.pubkey
  const publicId = packet(pub.trim(), 42).id
  const platforms = {}
  const base = 'https://github.com/LiteAMP/LiteAMP/releases/download/' + info.tag + '/'
  for (const asset of assets) {
    const signature = sign(asset, info.version, key, publicId, run)
    platforms[asset.platform] = { signature, url: base + asset.name }
  }
  const target = join(output, info.version, 'latest.json')
  writeFileSync(target, JSON.stringify({ version: info.version, platforms }, null, 2) + '\n')
  return target
}
