import type { TemplateCatalog, TemplateId } from './api'

export type TemplateRelease = TemplateCatalog['templates'][number]
export type VersionCheck = { checking: boolean; error?: string }

// Each command returns a full catalog. A late response from the other CMS must
// never replace versions we just checked, or the current parent folder.
export function mergeCatalog(current: TemplateCatalog, update: TemplateCatalog, id: Exclude<TemplateId, 'php'>) {
  const releases = update.templates.filter((item) => item.id === id)
  if (!releases.length) throw new Error('No releases found.')
  return {
    ...current,
    [id]: update[id],
    templates: [...current.templates.filter((item) => item.id !== id), ...releases],
  }
}

export function selectedRelease(releases: TemplateRelease[], selected?: TemplateRelease) {
  if (!selected) return releases[0]
  return releases.find((release) => release.version === selected.version) ?? selected
}

export function releaseLabel(release: TemplateRelease, latest: TemplateRelease, fresh = true) {
  if (release.legacy) return release.version + ' · Legacy'
  if (release.version === latest.version) return release.version + (fresh ? ' · Latest' : ' · Default')
  if (release.version.split('.')[0] !== latest.version.split('.')[0]) {
    return release.version + ' · Previous major'
  }
  return release.version
}

export function phpRange({ minPhp, maxPhp }: TemplateRelease) {
  return maxPhp ? `PHP ${minPhp}–${maxPhp}.x` : `PHP ${minPhp} or later`
}

// Installed labels can be just a minor version or unknown. Let the installer
// check the executable in those cases instead of guessing a patch number.
export function phpCompatibility({ minPhp, maxPhp }: TemplateRelease, version?: string) {
  if (!version || !/^\d+\.\d+(?:\.\d+)?$/.test(version)) return 'unknown'
  const [major, minor, patch] = version.split('.').map(Number)
  const [minMajor, minMinor, minPatch = 0] = minPhp.split('.').map(Number)
  if (maxPhp) {
    const [maxMajor, maxMinor] = maxPhp.split('.').map(Number)
    if (major > maxMajor || (major === maxMajor && minor > maxMinor)) return 'incompatible'
  }
  if (major !== minMajor) return major > minMajor ? 'compatible' : 'incompatible'
  if (minor !== minMinor) return minor > minMinor ? 'compatible' : 'incompatible'
  if (minPatch && patch === undefined) return 'unknown'
  return (patch ?? 0) >= minPatch ? 'compatible' : 'incompatible'
}
