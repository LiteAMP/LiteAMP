import assert from 'node:assert/strict'
import test from 'node:test'
import { extensionChoices, preferredProfile } from '../src/phpProfiles.ts'
import { phpBuild, projectPhp } from '../src/workspace.ts'

const main = { php: '/bin/php', fpm: '/sbin/php-fpm', profileId: '/bin/php8.4', version: '8.4' }
const other = { php: '/opt/php', fpm: '/opt/php-fpm', profileId: '/opt/php', version: '8.4' }

test('pins and the workspace default recognize aliases without duplicating their build', () => {
  const pin = { php: 'C:/PHP/PHP.exe', fpm: '' }
  const build = { php: 'C:/PHP/php.exe', fpm: '', aliases: [pin], profileId: 'c:/php/php.exe', version: '8.4' }
  const snapshot = { platform: 'windows', settings: build, phpVersions: [build] }
  assert.equal(projectPhp({ phpRuntime: pin }, snapshot), build)
  assert.equal(projectPhp({}, snapshot), build)
  assert.equal(phpBuild({ php: 'C:/another/php.exe', fpm: '' }, snapshot), undefined)
})

test('distinct FPM pins share one CLI draft and separate installations stay independent', () => {
  const second = { ...main, fpm: '/sbin/php-fpm-custom' }
  const versions = [main, second, other]
  const snapshot = { platform: 'linux', phpVersions: versions }
  assert.equal(phpBuild(second, snapshot), second)
  assert.equal(phpBuild({ ...second, fpm: '/missing' }, snapshot), undefined)
  assert.deepEqual(extensionChoices(versions, [second]), [main, other])
  assert.deepEqual(extensionChoices([other], [second]), [other, second])
})

test('a missing pinned runtime never selects another installed profile and follows a restored pin', () => {
  const pin = { php: main.php, fpm: main.fpm }
  const snapshot = { platform: 'linux', settings: other, phpVersions: [other] }
  const preferred = () => preferredProfile(pin, phpBuild(pin, snapshot), snapshot.phpVersions)
  assert.equal(preferred(), '')
  snapshot.phpVersions.push(main)
  assert.equal(preferred(), main.profileId)
})
