import { appendFileSync } from 'node:fs'
import { releaseInfo, verify } from './packages.mjs'
import { currentPlan, gh, releaseExists } from './release-event.mjs'
import { writeUpdaterManifest } from './updater.mjs'

// All uploads are drafts. Only a human publishes them after inspecting the
// generated notes, testing the downloads and confirming the release channel.
export function createDraft(info, output = 'release-output', run = gh, signing) {
  const files = verify(info, output)
  if (releaseExists(info.tag, run)) {
    throw new Error('A release or draft already exists for ' + info.tag + '. Review it before retrying.')
  }
  files.push(writeUpdaterManifest(info, output, signing))
  const candidate = info.version.includes('-rc.')
  const notes = [
    info.prerelease ? (candidate ? 'Release candidate' : 'Beta') + ' for testing. Back up existing projects and databases before upgrading.' : '',
    info.version === '1.0.0-beta.4' ? 'This beta is an updater bridge for 1.0.0-beta.2 and 1.0.0-beta.3. Once you install it, LiteAMP can find and install release candidates from **About LiteAMP → Check for updates**.' : '',
    info.version.startsWith('1.0.0-rc.') ? 'If you use 1.0.0-beta.2 or 1.0.0-beta.3, install 1.0.0-beta.4 first, then check for updates again in **About LiteAMP**. You can also install this release candidate manually in one step.' : '',
    'Choose Windows x64, macOS on Apple silicon, or Ubuntu 24.04 x64. Check the download against SHA256SUMS.',
    'For manual installation, choose the .exe, .dmg or .deb file. The .app.tar.gz and latest.json files are for signed in-app updates.',
    'The installers do not have OS publisher signatures. The macOS app is not notarized.',
    'LiteAMP installs separately from Apache, PHP and the databases. See the [setup guide](https://github.com/LiteAMP/LiteAMP/blob/' + info.tag + '/README.md#run-a-site).',
  ].filter(Boolean).join('\n\n')
  return run([
    'release', 'create', info.tag, '--verify-tag', '--draft', '--title', 'LiteAMP ' + info.version,
    ...(info.prerelease ? ['--prerelease', '--latest=false'] : []),
    '--generate-notes', '--notes', notes, ...files,
  ])
}

if (import.meta.main) {
  const env = process.env
  // Neither git nor gh should inherit the signing key.
  const privateKey = env.LITEAMP_UPDATER_PRIVATE_KEY
  delete env.LITEAMP_UPDATER_PRIVATE_KEY
  // Check the fresh checkout again in case the tag changed during packaging.
  const plan = currentPlan(env)
  if (!plan.tag || plan.tag !== env.LITEAMP_RELEASE_TAG || !env.GH_TOKEN) {
    throw new Error('Draft unavailable. ' + plan.reason)
  }
  const url = createDraft(releaseInfo(plan.tag), 'release-output', gh, { privateKey })
  console.log(url)
  appendFileSync(env.GITHUB_STEP_SUMMARY, '[Review the draft release](' + url + ')\n')
}
