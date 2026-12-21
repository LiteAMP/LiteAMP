import type { PhpRuntime, PhpVersion } from './api'

// The same CLI can be paired with more than one FPM executable. All those
// pairs share one saved extension profile, and therefore one draft.
export function extensionChoices(versions: PhpVersion[], pending: PhpVersion[]) {
  const choices = new Map<string, PhpVersion>()
  for (const version of [...versions, ...pending]) {
    if (!choices.has(version.profileId)) choices.set(version.profileId, version)
  }
  return [...choices.values()]
}

export function preferredProfile(runtime: PhpRuntime, available: PhpVersion | undefined, versions: PhpVersion[]) {
  if (available) return available.profileId
  // Never redirect edits to another build when a configured path is missing.
  return runtime.php || runtime.fpm ? '' : versions[0]?.profileId ?? ''
}
