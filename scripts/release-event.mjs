import { execFileSync } from 'node:child_process'
import { appendFileSync } from 'node:fs'
import { releaseInfo } from './packages.mjs'

const git = (...args) => execFileSync('git', args, { encoding: 'utf8' }).trim()
export const gh = args => execFileSync('gh', args, { encoding: 'utf8' }).trim()

export function releaseExists(tag, run = gh) {
  const tags = run(['api', 'repos/{owner}/{repo}/releases', '--paginate', '--jq', '.[].tag_name'])
  return tags.split(/\r?\n/).includes(tag)
}

// Never derive a release from the branch version alone. Both sides of an
// atomic push can see the tag, even if GitHub delivers just one push event.
export function releasePlan(env, tag, tagsAtHead, onMain, exists = releaseExists) {
  const { GITHUB_EVENT_NAME: event, GITHUB_REF_TYPE: type, GITHUB_REF_NAME: ref } = env
  const skip = reason => ({ build: false, tag: '', reason })
  const manual = event === 'workflow_dispatch'
  if (manual && env.LITEAMP_CREATE_DRAFT !== 'true') {
    return { build: true, tag: '', reason: 'Package test only' }
  }
  if (event !== 'push' && !manual) throw new Error('Unexpected release event')
  if (type === 'branch' && ref === 'main' && !manual) {
    if (!tagsAtHead.includes(tag)) return skip('No matching version tag on this main commit')
  } else if (type === 'tag' && ref?.startsWith('vci-check-') && !manual) {
    return skip('Tag push received. Release trigger test only')
  } else if (type !== 'tag' || ref !== tag) {
    throw new Error('Select the matching version tag ' + tag + ' to create a draft')
  }
  if (!tagsAtHead.includes(tag) || !onMain) {
    throw new Error('The release tag must point at this commit on main')
  }
  if (exists(tag)) return skip('A release or draft already exists for ' + tag)
  return { build: true, tag, reason: 'Prepare a draft for ' + tag }
}

export function currentPlan(env) {
  if (env.GITHUB_ACTIONS !== 'true') throw new Error('Expected a GitHub Actions run')
  const tags = git('tag', '--points-at', 'HEAD').split('\n')
  const onMain = git('branch', '-r', '--contains', 'HEAD', '--list', 'origin/main') === 'origin/main'
  return releasePlan(env, releaseInfo().tag, tags, onMain)
}

if (import.meta.main) {
  const plan = currentPlan(process.env)
  console.log(plan.reason)
  appendFileSync(process.env.GITHUB_STEP_SUMMARY, plan.reason + '\n')
  appendFileSync(process.env.GITHUB_OUTPUT, 'package=' + plan.build + '\ntag=' + plan.tag + '\n')
}
