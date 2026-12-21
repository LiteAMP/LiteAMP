import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../', import.meta.url))

export function parseVersion(version) {
  const pattern = /^(0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)(-(?:beta|rc)\.[1-9]\d*)?$/
  const match = typeof version === 'string' && pattern.exec(version)
  if (!match || (match[1] === '0' && !match[2])) {
    throw new Error('Expected X.Y.Z-beta.N or X.Y.Z-rc.N with a positive number, or X.Y.Z starting at 1.0.0.')
  }
  return { version, tag: 'v' + version, prerelease: Boolean(match[2]) }
}

// Both callers have already validated the version. Use integer components
// so the tenth build follows the ninth, including for long version numbers.
export function versionParts(version) {
  const [base, suffix = ''] = version.split('-')
  const [channel, count = '0'] = suffix.split('.')
  return { base, numbers: base.split('.').map(BigInt), channel, count: BigInt(count) }
}

function one(matches, field) {
  if (matches.length !== 1) throw new Error('Expected exactly one ' + field + ' version.')
  return { ...matches[0], field }
}

// Validate first, then locate string spans so indentation, line endings and
// unrelated versions survive even if a lockfile has been reformatted.
function jsonFields(text, lock = false) {
  const document = JSON.parse(text.replace(/^\uFEFF/, ''))
  if (typeof document?.version !== 'string') throw new Error('Missing root version string.')
  if (lock && typeof document.packages?.['']?.version !== 'string') {
    throw new Error('Missing packages[""] version string.')
  }
  const root = []
  const packageRoot = []
  const path = []
  let key
  for (const token of text.matchAll(/("(?:[^"\\]|\\.)*")(\s*:)?|[{}[\]]/g)) {
    const [value, string, colon] = token
    if (colon) {
      key = JSON.parse(string)
      continue
    }
    if (value === '{' || value === '[') path.push(key)
    else if (value === '}' || value === ']') path.pop()
    else if (key === 'version') {
      const span = { start: token.index + 1, end: token.index + value.length - 1 }
      if (path.length === 1) root.push(span)
      if (path.length === 3 && path[1] === 'packages' && path[2] === '') packageRoot.push(span)
    }
    key = undefined
  }
  const fields = [one(root, 'root')]
  if (lock) fields.push(one(packageRoot, 'packages[""]'))
  return fields
}

function cargoFields(text, manifestName) {
  // Cargo.lock uses one [[package]] per dependency. Each manifest has
  // a single [package] followed by other tables that can also have versions.
  const header = manifestName ? '[package]' : '[[package]]'
  const names = manifestName ? [manifestName] : ['liteamp', 'liteamp-engine']
  const tables = [...text.matchAll(/^[ \t]*(\[[^\r\n]+?\])[ \t]*(?:#.*)?$/gm)]
  const found = new Map(names.map((name) => [name, []]))
  for (const [index, table] of tables.entries()) {
    if (table[1] !== header) continue
    const body = text.slice(table.index, tables[index + 1]?.index)
    if (!manifestName && /^[ \t]*source[ \t]*=/m.test(body)) continue
    const name = /^[ \t]*name[ \t]*=[ \t]*(["'])([^"'\r\n]+)\1[ \t]*(?:#.*)?$/m.exec(body)?.[2]
    if (!found.has(name)) continue
    for (const version of body.matchAll(/^[ \t]*version[ \t]*=[ \t]*(["'])([^"'\r\n]*)\1[ \t]*(?:#.*)?$/dgm)) {
      const [start, end] = version.indices[2]
      found.get(name).push({ start: table.index + start, end: table.index + end })
    }
  }
  return names.map((name) => one(found.get(name), name))
}

const manifests = {
  'package.json': jsonFields,
  'package-lock.json': (text) => jsonFields(text, true),
  'src-tauri/tauri.conf.json': jsonFields,
  'src-tauri/Cargo.toml': (text) => cargoFields(text, 'liteamp'),
  'crates/engine/Cargo.toml': (text) => cargoFields(text, 'liteamp-engine'),
  'Cargo.lock': cargoFields,
}

export const versionFiles = Object.keys(manifests)

function inspect(directory) {
  let version
  const files = []
  for (const [file, locate] of Object.entries(manifests)) {
    const path = join(directory, file)
    const text = readFileSync(path, 'utf8')
    try {
      const fields = locate(text)
      for (const { start, end, field } of fields) {
        const actual = text.slice(start, end)
        version ??= actual
        if (actual !== version) {
          throw new Error(field + ' version ' + actual + ' differs from package.json version ' + version)
        }
      }
      files.push({ path, text, fields })
    } catch (error) {
      throw new Error(file + ' — ' + error.message, { cause: error })
    }
  }
  // Allow migration from the version used before the beta numbering policy.
  if (version !== '0.6.0') parseVersion(version)
  return { version, files }
}

export function readVersion(directory = root) {
  return inspect(directory).version
}

export function setVersion(next) {
  parseVersion(next)
  const { version, files } = inspect(root)
  if (version === next) return
  for (const { path, text, fields } of files) {
    let updated = text
    for (const { start, end } of fields.sort((a, b) => b.start - a.start)) {
      updated = updated.slice(0, start) + next + updated.slice(end)
    }
    writeFileSync(path, updated)
  }
}

function main([command, target, extra]) {
  if (command === 'set' && target !== undefined && extra === undefined) {
    setVersion(target)
  } else if (command !== 'check' || extra !== undefined) {
    throw new Error('Run node scripts/version.mjs check [version] or node scripts/version.mjs set <version>.')
  }
  const version = readVersion()
  if (target !== undefined && parseVersion(target).version !== version) {
    throw new Error('Expected version ' + target + ', found ' + version)
  }
  console.log(version)
}

if (import.meta.main) {
  try {
    main(process.argv.slice(2))
  } catch (error) {
    console.error(error.message)
    process.exitCode = 1
  }
}
