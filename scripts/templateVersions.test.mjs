import assert from 'node:assert/strict'
import test from 'node:test'
import { mergeCatalog, phpCompatibility, phpRange, releaseLabel, selectedRelease } from '../src/templateVersions.ts'

test('out-of-order catalog checks refresh only the requested CMS', () => {
  const old = {
    parent: 'Sites',
    templates: [{ id: 'php', version: '' }, { id: 'wordpress', version: '7.1' }, { id: 'joomla', version: '6.1' }],
    wordpress: { stale: true, checkedAt: null },
    joomla: { stale: true, checkedAt: null },
  }
  const wordpress = { id: 'wordpress', version: '7.2' }
  const joomla = { id: 'joomla', version: '6.2.2' }
  const wp = mergeCatalog(old, {
    ...old,
    wordpress: { stale: false, checkedAt: 120 },
    templates: [wordpress, old.templates[2]],
  }, 'wordpress')
  const both = mergeCatalog(wp, {
    ...old,
    parent: 'Another folder',
    joomla: { stale: false, checkedAt: 140 },
    templates: [old.templates[1], joomla],
  }, 'joomla')
  assert.equal(both.parent, 'Sites')
  assert.deepEqual(both.templates, [old.templates[0], wordpress, joomla])
  assert.equal(both.wordpress.checkedAt, 120)
  assert.equal(both.joomla.checkedAt, 140)
  assert.throws(() => mergeCatalog(both, { ...old, templates: [] }, 'joomla'))
})

test('version checks follow the latest until a user edits or picks an older release', () => {
  const newest = { version: '7.2' }
  const prior = { version: '7.1.5' }
  const releases = [newest, prior]
  assert.equal(selectedRelease(releases), newest)
  assert.equal(selectedRelease(releases, { version: prior.version }), prior)
  const displaced = { version: '7.1.4' }
  assert.equal(selectedRelease(releases, displaced), displaced)
})

test('release labels follow the selected catalog, including the previous major and legacy sites', () => {
  const newest = { version: '7.2' }
  assert.equal(releaseLabel(newest, newest), '7.2 · Latest')
  assert.equal(releaseLabel(newest, newest, false), '7.2 · Default')
  assert.equal(releaseLabel({ version: '7.1.5' }, newest), '7.1.5')
  assert.equal(releaseLabel({ version: '6.9.12' }, newest), '6.9.12 · Previous major')
  assert.equal(releaseLabel({ version: '3.10.12', legacy: true }, { version: '6.2.2' }), '3.10.12 · Legacy')
})

test('PHP requirements use numeric versions with optional minimum patches', () => {
  const modern = { minPhp: '8.3', maxPhp: null }
  assert.equal(phpRange(modern), 'PHP 8.3 or later')
  assert.equal(phpCompatibility(modern, '8.2.30'), 'incompatible')
  assert.equal(phpCompatibility(modern, '8.3'), 'compatible')
  assert.equal(phpCompatibility(modern, '8.10.1'), 'compatible')
  assert.equal(phpCompatibility({ minPhp: '7.4.4' }, '7.4.3'), 'incompatible')
  assert.equal(phpCompatibility({ minPhp: '7.4.4' }, '8.1'), 'compatible')
})

test('Joomla 3 accepts patched 7.4 builds and rejects other PHP branches', () => {
  const legacy = { minPhp: '7.4.4', maxPhp: '7.4' }
  assert.equal(phpRange(legacy), 'PHP 7.4.4–7.4.x')
  for (const version of ['5.6.40', '7.3.33', '7.4.3', '7.5', '8.0.0']) {
    assert.equal(phpCompatibility(legacy, version), 'incompatible')
  }
  for (const version of ['7.4.4', '7.4.10', '7.4.33']) {
    assert.equal(phpCompatibility(legacy, version), 'compatible')
  }
})

test('ambiguous or custom PHP labels defer to the installer', () => {
  for (const version of [undefined, '—', '', '7.4', 'custom']) {
    assert.equal(phpCompatibility({ minPhp: '7.4.4', maxPhp: '7.4' }, version), 'unknown')
  }
})
