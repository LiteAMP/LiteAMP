import test from 'node:test'
import assert from 'node:assert/strict'
import { cachedCheck, day, nextCheck, reminderDelay } from '../src/updateNotice.ts'

const now = 5 * day
const version = '1.0.0-rc.1'
const latest = { version: '1.0.0', size: 4_300_000 }
const check = { version, attempted: now, checked: true, latest }
const read = (changes = {}, time = now) =>
  cachedCheck(JSON.stringify({ ...check, ...changes }), version, time)

test('reuse a successful check for one day, only for the installed build', () => {
  assert.deepEqual(read({}, now + day - 1), check)
  assert.equal(read({}, now + day), null)
  assert.equal(read({ version: '1.0.0-beta.4' }), null)
  assert.equal(read({ attempted: now + 1 }), null)
  assert.equal(read({ latest: null }).checked, true)
  assert.equal(nextCheck(now, true, now), day)
})

test('an offline check does not revive stale offers or suppress checks for a day', () => {
  const failed = read({ checked: false })
  assert.equal(failed.latest, null)
  assert.equal(failed.checked, false)
  const hour = 60 * 60 * 1000
  assert.equal(nextCheck(now, false, now), hour)
  assert.equal(read({ checked: false }, now + hour), null)
})

test('discard unreadable caches and invalid update notices', () => {
  for (const raw of ['bad json', '{}', null]) assert.equal(cachedCheck(raw, version, now), null)
  for (const latest of [false, { version, size: 1 }, { version: 'invalid', size: 2 },
    { version: '1.0.0', size: 0 }, { version: '1.0.0', size: '15' }]) {
    assert.equal(read({ latest }), null)
  }
})

test('a reminder survives reopening but never hides a newer version', () => {
  const value = JSON.stringify({ version: latest.version, until: now + day })
  assert.equal(reminderDelay(value, latest.version, now + day / 2), day / 2)
  assert.equal(reminderDelay(value, '1.0.1', now), 0)
  assert.equal(reminderDelay(value, latest.version, now + day), 0)
  assert.equal(reminderDelay(value, latest.version, now - day), 0)
  assert.equal(reminderDelay('broken', latest.version, now), 0)
})
