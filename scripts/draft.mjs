import { execFileSync } from 'node:child_process'
import { appendFileSync } from 'node:fs'
import { releaseInfo, verify } from './packages.mjs'

const gh = args => execFileSync('gh', args, { encoding: 'utf8' }).trim()

// All uploads are drafts. Only a human publishes them after inspecting the
// generated notes, testing the downloads and confirming the release channel.
export function createDraft(info, output = 'release-output', run = gh) {
  const files = verify(info, output)
  const tags = run(['api', 'repos/{owner}/{repo}/releases', '--paginate', '--jq', '.[].tag_name'])
  if (tags.split(/\r?\n/).includes(info.tag)) {
    throw new Error('A release or draft already exists for ' + info.tag + '. Review it before retrying.')
  }
  const notes = [
    info.prerelease ? 'Beta for testing. Back up existing projects and databases before upgrading.' : '',
    'Choose Windows x64, macOS on Apple silicon, or Ubuntu 24.04 x64. Check the download against SHA256SUMS.',
    'These installers do not have publisher signatures. The macOS app is not notarized.',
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
  if (env.GITHUB_ACTIONS !== 'true' || env.GITHUB_EVENT_NAME !== 'push' ||
      env.GITHUB_REF_TYPE !== 'tag' || !env.GITHUB_REF_NAME || !env.GH_TOKEN) {
    throw new Error('Draft creation is only available on a GitHub Actions tag push.')
  }
  const url = createDraft(releaseInfo(env.GITHUB_REF_NAME))
  console.log(url)
  appendFileSync(env.GITHUB_STEP_SUMMARY, '[Review the draft release](' + url + ')\n')
}
