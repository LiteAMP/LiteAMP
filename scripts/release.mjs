import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { parseVersion, readVersion, setVersion, versionFiles } from './version.mjs'

const root = fileURLToPath(new URL('../', import.meta.url))
const mainRef = 'refs/heads/main'

function downgrade(current, target) {
  const [from, oldBeta] = current.split('-beta.')
  const [to, newBeta] = target.split('-beta.')
  const before = from.split('.').map(BigInt)
  const after = to.split('.').map(BigInt)
  for (const i of [0, 1, 2]) {
    if (after[i] !== before[i]) return after[i] < before[i]
  }
  // Stable follows every beta with the same major, minor and patch.
  return newBeta !== undefined && (oldBeta === undefined || BigInt(newBeta) < BigInt(oldBeta))
}

function git(...args) {
  return execFileSync('git', args, { cwd: root, encoding: 'utf8', stdio: 'pipe' }).trim()
}

function preflight(tag, tagRef) {
  if (git('rev-parse', '--show-prefix') || git('branch', '--show-current') !== 'main') {
    throw new Error('Run the release from the LiteAMP repository on main.')
  }
  if (git('status', '--porcelain', '--untracked-files=no', '--ignore-submodules=none')) {
    throw new Error('Commit or stash tracked and staged changes before releasing.')
  }
  const tracked = new Set(git('ls-files', '--', ...versionFiles).split('\n'))
  for (const file of versionFiles) {
    if (!tracked.has(file)) throw new Error('Git must track ' + file + ' before releasing.')
  }
  if (git('tag', '--list', tag)) throw new Error('Tag ' + tag + ' already exists locally.')
  if (git('remote', 'get-url', '--push', '--all', 'origin') !== git('remote', 'get-url', 'origin')) {
    throw new Error('Review origin. Its single push URL must match the fetch URL checked for this release.')
  }
  const refs = git('ls-remote', '--refs', 'origin', mainRef, tagRef).split('\n')
  for (const ref of refs) {
    const [sha, name] = ref.split('\t')
    if (name === tagRef) throw new Error('Tag ' + tag + ' already exists on origin.')
    if (name === mainRef) {
      try {
        git('merge-base', '--is-ancestor', sha, 'HEAD')
      } catch {
        throw new Error('Local main must include origin/main. Fetch origin and reconcile changes before retrying.')
      }
    }
  }
}

function publish({ version, tag }, needsCommit) {
  const tagRef = 'refs/tags/' + tag
  const message = 'Release LiteAMP ' + tag
  preflight(tag, tagRef)
  try {
    if (needsCommit) {
      setVersion(version)
      git('commit', '--only', '-m', message, '--', ...versionFiles)
      const changed = git('diff', '--name-only', 'HEAD^', 'HEAD').split('\n')
      if (changed.length !== versionFiles.length || !versionFiles.every((file) => changed.includes(file))) {
        throw new Error('Unexpected files in the release commit.')
      }
    }
    if (readVersion() !== version) throw new Error('Local version changed before tagging.')
    git('tag', '-a', tag, '-m', message)
  } catch (error) {
    throw new Error(error.message + '\nNothing pushed. Review git status and git show before retrying.')
  }
  const push = [
    'push', '--atomic', '--no-follow-tags', '--recurse-submodules=no',
    'origin', mainRef + ':' + mainRef, tagRef + ':' + tagRef,
  ]
  try {
    git(...push)
  } catch (error) {
    throw new Error(
      error.message + '\nThe local tag remains. Review main, the tag and origin.' +
      '\nIf they are correct, retry with git ' + push.join(' '),
    )
  }
  console.log('Pushed main and ' + tag + ' to origin.')
}

export function planRelease(version, stable) {
  const release = parseVersion(version)
  if (release.prerelease && stable) throw new Error('Remove --stable for a beta release.')
  if (!release.prerelease && !stable) throw new Error('Stable releases require --stable.')
  const current = readVersion()
  if (downgrade(current, version)) throw new Error('Cannot downgrade from ' + current + ' to ' + version + '.')
  return { release, current }
}

export function runRelease(version, stable, push) {
  const { release, current } = planRelease(version, stable)
  console.log((push ? 'Release plan for ' : 'Dry run for ') + release.tag)
  console.log(current === version
    ? 'Version already matches. No commit needed.'
    : 'Update ' + current + ' to ' + version + ' and commit only the six version files.')
  console.log('Create an annotated tag and atomically push all commits on main and ' + release.tag + ' to origin.')
  if (!push) {
    console.log('No files or Git refs changed. The draft workflow starts only after a push.')
    return
  }
  publish(release, current !== version)
}

if (import.meta.main) {
  try {
    const [version, ...flags] = process.argv.slice(2)
    if (!version || new Set(flags).size !== flags.length || flags.some((f) => f !== '--stable' && f !== '--push')) {
      throw new Error('Run node scripts/release.mjs <version> [--stable] [--push].')
    }
    runRelease(version, flags.includes('--stable'), flags.includes('--push'))
  } catch (error) {
    console.error(error.message)
    process.exitCode = 1
  }
}
