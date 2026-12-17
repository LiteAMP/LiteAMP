import test from 'node:test'
import assert from 'node:assert/strict'
import { releasePlan } from './release-event.mjs'

const tag = 'v1.0.0-beta.2'
const push = { GITHUB_EVENT_NAME: 'push', GITHUB_REF_TYPE: 'tag', GITHUB_REF_NAME: tag }
const main = { ...push, GITHUB_REF_TYPE: 'branch', GITHUB_REF_NAME: 'main' }
const manual = { ...push, GITHUB_EVENT_NAME: 'workflow_dispatch' }
const never = () => assert.fail('Unexpected release lookup')

test('either push event can start the same release, and the later event skips an existing draft', () => {
  for (const [first, second] of [[main, push], [push, main]]) {
    const plan = releasePlan(first, tag, [tag], true, () => false)
    assert.equal(plan.tag, tag)
    assert.equal(plan.build, true)
    const duplicate = releasePlan(second, tag, [tag], true, name => name === tag)
    assert.equal(duplicate.build, false)
    assert.equal(duplicate.tag, '')
  }
})

test('ordinary main pushes and trigger tests never build packages or create a draft', () => {
  const probe = { ...push, GITHUB_REF_NAME: 'vci-check-123' }
  for (const event of [main, probe]) {
    const result = releasePlan(event, tag, [probe.GITHUB_REF_NAME], true, never)
    assert.equal(result.build, false)
    assert.equal(result.tag, '')
  }
})

test('manual builds are dry runs unless explicitly requested on the matching tag', () => {
  for (const input of [undefined, 'false', '1']) {
    const result = releasePlan({ ...manual, LITEAMP_CREATE_DRAFT: input }, tag, [tag], true, never)
    assert.equal(result.build, true)
    assert.equal(result.tag, '')
  }
  const recovery = { ...manual, LITEAMP_CREATE_DRAFT: 'true' }
  assert.equal(releasePlan(recovery, tag, [tag], true, () => false).tag, tag)
  assert.throws(() => releasePlan({ ...recovery, GITHUB_REF_TYPE: 'branch', GITHUB_REF_NAME: 'main' },
    tag, [tag], true, never), /matching version tag/)
})

test('refuse unrelated events, wrong versions, moved tags and tags outside main', () => {
  assert.throws(() => releasePlan({ ...push, GITHUB_EVENT_NAME: 'pull_request' }, tag, [tag], true, never))
  assert.throws(() => releasePlan({ ...push, GITHUB_REF_NAME: 'v1.0.0' }, tag, [tag], true, never))
  assert.throws(() => releasePlan(push, tag, [], true, never), /point at this commit/)
  assert.throws(() => releasePlan(push, tag, [tag], false, never), /on main/)
})
