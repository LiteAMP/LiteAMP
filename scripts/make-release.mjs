import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { planRelease, runRelease } from './release.mjs'
import { parseVersion, readVersion, setVersion, versionParts } from './version.mjs'

function enabled(name) {
  const value = process.env[name] || '0'
  if (value !== '0' && value !== '1') throw new Error('Use ' + name + '=1 or ' + name + '=0.')
  return value === '1'
}

function nextVersion(current, request) {
  const { base, numbers: [major, minor, patch], channel, count } = versionParts(current)
  const suffix = channel ? '-' + channel + '.1' : ''
  switch (request) {
    case 'major': return (major + 1n) + '.0.0' + suffix
    case 'minor': return major + '.' + (minor + 1n) + '.0' + suffix
    case 'patch':
    case 'beta':
    case 'rc':
      if (channel) {
        if (request === 'patch' || request === channel) return base + '-' + channel + '.' + (count + 1n)
        // A beta can advance to rc.1. The release planner rejects the reverse.
        return base + '-' + request + '.1'
      }
      return major + '.' + minor + '.' + (patch + 1n) + (request === 'patch' ? '' : '-' + request + '.1')
    default: return parseVersion(request).version
  }
}

function main() {
  const current = readVersion()
  const version = nextVersion(current, process.env.LITEAMP_MAKE_VERSION)
  const push = enabled('PUSH')
  const preview = enabled('DRY_RUN')
  const stable = enabled('STABLE')
  const target = parseVersion(version)
  if (stable && target.prerelease) throw new Error('Remove STABLE=1 for a prerelease.')
  if (!target.prerelease && versionParts(current).channel && !stable) {
    throw new Error('Leaving a prerelease requires an explicit stable version and STABLE=1.')
  }
  if (push) return runRelease(version, !target.prerelease, !preview)

  planRelease(version, !target.prerelease)
  console.log((preview ? 'Preview' : 'Local build') + ' · LiteAMP ' + current + ' → ' + version)
  if (preview) return

  setVersion(version)
  try {
    execFileSync(process.execPath, [fileURLToPath(new URL('./packages.mjs', import.meta.url)), 'build'], {
      stdio: 'inherit',
    })
  } catch (error) {
    // Keep unrelated edits. Only restore the version fields we just changed.
    if (version !== current && readVersion() === version) {
      setVersion(current)
      console.error('Build failed. Restored version ' + current + '.')
    }
    throw error
  }
}

try {
  main()
} catch (error) {
  console.error(error.message)
  process.exitCode = 1
}
