import assert from 'node:assert/strict'
import test from 'node:test'
import {
  busyDatabase,
  domainIssue,
  indexRunningProjects,
  invalidAddress,
  managedDatabaseConfig,
  missingRuntimes,
  needsRuntime,
  newProject,
  normalizeAliases,
  phpLabel,
  portConflict,
  projectPorts,
  projectRuntimeSummary,
  projectSaveMode,
  projectStatus,
  serviceStatus,
  routingChanged,
  suggestedDatabasePorts,
  suggestedPorts,
  supportsWildcard,
} from '../src/workspace.ts'

const current = { php: '/bin/php8.5', fpm: '/sbin/php-fpm8.5' }
const legacy = { php: '/bin/php8.3', fpm: '/sbin/php-fpm8.3' }

function workspace() {
  return {
    platform: 'linux',
    settings: { mysqlPort: 13306, postgresPort: 15432, ...current },
    phpVersions: [
      { ...current, version: '8.5' },
      { ...legacy, version: '8.3' },
    ],
    services: ['apache', 'php', 'mysql', 'postgresql'].map((id) => ({ id, missing: false })),
    runningProjects: [],
    selected: 'alpha',
    projects: [],
    alternative: null,
  }
}

function add(snapshot, id) {
  const p = {
    ...newProject(snapshot), id, name: id, host: id + '.localhost',
    mail: true, https: true, mysql: true, postgresql: true,
  }
  snapshot.projects.push(p)
  return p
}

test('a recovering database shows shutdown progress without suggesting a new port', () => {
  const snapshot = workspace()
  const project = add(snapshot, 'alpha')
  const service = snapshot.services.find((s) => s.id === 'mysql')
  Object.assign(service, { recovering: true, issue: 'Waiting for shutdown.' })
  assert.equal(busyDatabase(project, snapshot), undefined)
  assert.equal(serviceStatus(service, snapshot, null).label, 'Stopping')
  assert.equal(projectStatus(project, snapshot, null).tone, 'busy')
  Object.assign(service, { recovering: false, issue: null })
  assert.equal(projectStatus(project, snapshot, null).label, 'Stopped')
})

test('Settings shows each project’s effective PHP and enabled database ports', () => {
  const snapshot = workspace()
  const first = add(snapshot, 'alpha')
  const second = add(snapshot, 'beta')
  second.phpRuntime = legacy
  second.mariadb = true
  second.postgresql = false
  assert.equal(projectRuntimeSummary(first, snapshot), 'PHP 8.5 · MySQL 13306 · PostgreSQL 15432')
  assert.equal(projectRuntimeSummary(second, snapshot), 'PHP 8.3 · MariaDB 13307')
  snapshot.settings.mysqlPort = 3306
  assert.equal(projectRuntimeSummary(first, snapshot), 'PHP 8.5 · MySQL 3306 · PostgreSQL 15432')
  assert.equal(projectRuntimeSummary(second, snapshot), 'PHP 8.3 · MariaDB 13307')
  second.mysql = false
  assert.equal(projectRuntimeSummary(second, snapshot), 'PHP 8.3')
})

test('MariaDB and MySQL readiness follow the project or draft engine', () => {
  const snapshot = workspace()
  const selected = add(snapshot, 'alpha')
  const other = add(snapshot, 'beta')
  other.mariadb = true
  assert.deepEqual(missingRuntimes(selected, snapshot), [])
  assert.deepEqual(missingRuntimes(other, snapshot), ['MariaDB'])
  assert.equal(needsRuntime('mysql', snapshot, { ...selected, mariadb: true }), true)
  snapshot.settings.mariadbd = '/opt/mariadb/bin/mariadbd'
  snapshot.services.find(({ id }) => id === 'mysql').missing = true
  assert.deepEqual(missingRuntimes(other, snapshot), [])
  assert.deepEqual(missingRuntimes(selected, snapshot), ['MySQL'])
  assert.deepEqual(missingRuntimes({ ...selected, mysql: false }, snapshot), [])
  snapshot.selected = other.id
  assert.deepEqual(missingRuntimes(other, snapshot), ['MariaDB'])
  assert.deepEqual(missingRuntimes(selected, snapshot), ['MySQL'])
})

test('suggestions reserve web, mail and database ports even for stopped sites', () => {
  const snapshot = workspace()
  const first = add(snapshot, 'alpha')
  const second = add(snapshot, 'beta')
  assert.equal(first.mysqlPort, null)
  assert.equal(first.postgresPort, null)
  assert.deepEqual(projectPorts(second, snapshot), {
    port: 8081, httpsPort: 8444, mailPort: 1026, mysqlPort: 13307, postgresPort: 15433,
  })
  assert.deepEqual(suggestedPorts(snapshot, second.id), projectPorts(second, snapshot))
  assert.deepEqual(projectPorts(add(snapshot, 'gamma'), snapshot), {
    port: 8082, httpsPort: 8445, mailPort: 1027, mysqlPort: 13308, postgresPort: 15434,
  })
})

test('suggestions wrap at 65535 and avoid collisions between different services', () => {
  const snapshot = workspace()
  Object.assign(snapshot.settings, { mysqlPort: 65535, postgresPort: 1024 })
  add(snapshot, 'alpha')
  const next = add(snapshot, 'beta')
  for (const site of snapshot.projects) {
    assert.equal(invalidAddress(site, snapshot), '')
  }
  const all = snapshot.projects.flatMap((p) => Object.values(projectPorts(p, snapshot)))
  assert.equal(new Set(all).size, all.length)
  assert.match(invalidAddress({ ...next, mysqlPort: next.mailPort }, snapshot), /database/)
})

test('database suggestions respect unsaved web, mail and retained database ports', () => {
  const snapshot = workspace()
  add(snapshot, 'alpha')
  const site = add(snapshot, 'beta')
  const draft = { ...site, port: 13307, httpsPort: 13308, mailPort: 13309, postgresPort: 13310 }
  const both = suggestedDatabasePorts(draft, snapshot)
  assert.equal(both.mysqlPort, 13310)
  assert.equal(both.postgresPort, 15433)
  assert.equal(invalidAddress({ ...draft, ...both }, snapshot), '')
  assert.equal(suggestedDatabasePorts(draft, snapshot, 'mysql').mysqlPort, 13311)
  assert.equal(suggestedDatabasePorts({ ...draft, postgresql: false }, snapshot).mysqlPort, 13311)
  const pgOnly = suggestedDatabasePorts({ ...draft, mysqlPort: 15433 }, snapshot, 'postgresql')
  assert.equal(pgOnly.postgresPort, 15434)
})

test('moving a Joomla project back to its default restarts only if its database is active', () => {
  const snapshot = workspace()
  const site = { ...add(snapshot, 'alpha'), template: 'joomla', mysqlPort: 13308 }
  const reset = { ...site, mysqlPort: null }
  assert.equal(projectPorts(site, snapshot).mysqlPort, 13308)
  assert.equal(projectPorts(reset, snapshot).mysqlPort, 13306)
  assert.equal(projectSaveMode(site, reset, snapshot), 'ports')
  snapshot.runningProjects = [{ id: site.id, web: true, mysql: false, postgresql: true }]
  assert.equal(projectSaveMode(site, reset, snapshot), 'ports')
  snapshot.runningProjects[0].mysql = true
  assert.equal(projectSaveMode(site, reset, snapshot), 'restartPorts')
  assert.equal(projectSaveMode(site, { ...site, postgresPort: 15436 }, snapshot), 'restartPorts')
  snapshot.settings.mysqlPort = 13308
  assert.equal(projectSaveMode(site, reset, snapshot), 'ports')
  snapshot.settings.mysqlPort = 13309
  assert.equal(projectPorts(site, snapshot).mysqlPort, 13308)
  assert.equal(projectPorts(reset, snapshot).mysqlPort, 13309)
})

test('port-only save keeps other project edits on the full save path', () => {
  const snapshot = workspace()
  const site = add(snapshot, 'alpha')
  const next = { ...site, aliases: [], mysqlPort: 13309 }
  snapshot.runningProjects.push({ id: site.id, web: true, mysql: true })
  assert.equal(projectSaveMode(site, next, snapshot), 'restartPorts')
  assert.equal(projectSaveMode(site, { ...site, phpRuntime: legacy }, snapshot), 'php')
  assert.equal(projectSaveMode(site, { ...site, pinned: false }, snapshot), 'save')
  for (const change of [
    { phpRuntime: legacy }, { aliases: ['second.localhost'] }, { mysql: false },
    { mariadb: true }, { name: 'Renamed' }, { root: '/new/path' }, { pinned: false }, { port: 9090 },
  ]) {
    assert.equal(projectSaveMode(site, { ...next, ...change }, snapshot), 'stop')
  }
  snapshot.runningProjects = []
  assert.equal(projectSaveMode(site, { ...next, name: 'Renamed' }, snapshot), 'save')
  assert.equal(projectSaveMode(newProject(snapshot), next, snapshot), 'save')
})

test('busy database detection and suggestions handle other projects and external listeners', () => {
  const snapshot = workspace()
  const site = add(snapshot, 'alpha')
  const server = snapshot.services.find((s) => s.id === 'mysql')
  Object.assign(server, { port: 13306, issue: 'Port 13306 is busy.' })
  assert.equal(busyDatabase(site, snapshot), 'mysql')
  assert.equal(suggestedDatabasePorts(site, snapshot, 'mysql').mysqlPort, 13307)
  server.missing = true
  assert.equal(busyDatabase(site, snapshot), undefined)
  assert.equal(suggestedDatabasePorts(site, snapshot, 'mysql').mysqlPort, 13306)
  const second = add(snapshot, 'beta')
  snapshot.runningProjects.push({ id: site.id, web: true, postgresql: true })
  assert.equal(busyDatabase({ ...second, postgresPort: null }, snapshot), 'postgresql')
  assert.equal(busyDatabase({ ...second, postgresql: false, postgresPort: null }, snapshot), undefined)
})

test('manual database sync is available only for managed CMS sites', () => {
  assert.deepEqual(managedDatabaseConfig({ template: 'joomla' }), { name: 'Joomla', file: 'configuration.php' })
  assert.deepEqual(managedDatabaseConfig({ template: 'wordpress' }), { name: 'WordPress', file: 'wp-config.php' })
  assert.equal(managedDatabaseConfig({ template: 'php' }), undefined)
  assert.equal(managedDatabaseConfig({}), undefined)
})

test('saving a PHP pin does not claim a stopped database or web server port', () => {
  const snapshot = workspace()
  const first = add(snapshot, 'alpha')
  const site = add(snapshot, 'beta')
  site.mysqlPort = null
  snapshot.runningProjects.push({ id: first.id, web: true, mysql: true }, { id: site.id, web: true })
  const edited = { ...site, phpRuntime: legacy }
  assert.match(portConflict(edited, snapshot), /alpha.*MySQL/)
  assert.equal(portConflict(edited, snapshot, undefined, site), '')
  assert.equal(invalidAddress(edited, snapshot, site), '')
  assert.match(invalidAddress({ ...edited, mailPort: first.mailPort }, snapshot, site), /alpha.*SMTP/)
  assert.match(invalidAddress(edited, snapshot, { ...site, mysql: false }), /alpha.*MySQL/)
  assert.match(invalidAddress(edited, snapshot, { ...site, id: '' }), /alpha.*MySQL/)
  Object.assign(site, { port: first.port, mysqlPort: 13307 })
  snapshot.runningProjects[1] = { id: site.id, mysql: true }
  assert.match(portConflict(site, snapshot), /alpha.*HTTP/)
  assert.equal(invalidAddress({ ...site, phpRuntime: legacy }, snapshot, site), '')
  assert.match(invalidAddress({ ...site, mysqlPort: null }, snapshot, site), /alpha.*MySQL/)
})

test('only named sites can share 80 and 443, other active ports are exclusive', () => {
  const snapshot = workspace()
  const first = add(snapshot, 'alpha')
  const second = add(snapshot, 'beta')
  for (const site of snapshot.projects) Object.assign(site, { port: 80, httpsPort: 443 })
  snapshot.runningProjects.push({ id: first.id, web: true, mysql: true, postgresql: false })
  assert.equal(invalidAddress(second, snapshot), '')
  assert.match(invalidAddress({ ...second, host: '' }, snapshot), /alpha.*80/)
  assert.match(invalidAddress({ ...second, mailPort: first.mailPort }, snapshot), /alpha.*SMTP/)
  assert.match(invalidAddress({ ...second, mysqlPort: null }, snapshot), /alpha.*MySQL/)
  assert.equal(invalidAddress({ ...second, postgresPort: null }, snapshot), '')
  snapshot.runningProjects.push({ id: second.id, web: true, mysql: true, postgresql: false })
  assert.match(invalidAddress({ ...second, host: '' }, snapshot), /alpha.*80/)
  assert.equal(invalidAddress(second, snapshot), '')
  snapshot.runningProjects = []
  assert.equal(invalidAddress({ ...second, mysqlPort: null }, snapshot), '')
})

test('aliases are optional, local and unique even after cleaning the editor rows', () => {
  const snapshot = workspace()
  const site = add(snapshot, 'shop')
  const aliases = normalizeAliases([' Preview.Localhost ', '', '  ', 'blog.preview.localhost'])
  assert.deepEqual(aliases, ['preview.localhost', 'blog.preview.localhost'])
  assert.equal(invalidAddress({ ...site, aliases, host: 'shop.test' }, snapshot), '')
  assert.match(invalidAddress({ ...site, aliases, host: '' }, snapshot), /Enter a local domain/)
  for (const name of [
    'shop.test', 'localhost', 'foo.localhost.example', 'https://foo.localhost', 'foo.localhost:80',
    '*.foo.localhost', 'foo..localhost', 'foo-.localhost', '-bad.localhost', 'a'.repeat(64) + '.localhost',
  ]) {
    const problem = domainIssue({ ...site, aliases: [name] }, snapshot)
    assert.equal(problem?.section, 'aliases', name)
    assert.match(problem?.message, /\.localhost alias/)
  }
  const duplicates = normalizeAliases([' shop-preview.localhost ', 'SHOP-PREVIEW.localhost'])
  assert.match(invalidAddress({ ...site, aliases: duplicates }, snapshot), /already/)
  assert.match(invalidAddress({ ...site, aliases: [site.host] }, snapshot), /already/)
  const eight = Array.from({ length: 8 }, (_, i) => 'preview-' + i + '.localhost')
  assert.equal(invalidAddress({ ...site, aliases: eight }, snapshot), '')
  assert.match(invalidAddress({ ...site, aliases: [...eight, 'extra.localhost'] }, snapshot), /up to 8/)
})

test('one-label wildcards reserve the primary domain only and require room for the prefix', () => {
  const snapshot = workspace()
  const site = add(snapshot, 'shop')
  const root = 'a'.repeat(63) + '.'
  const longest = root.repeat(3) + 'a'.repeat(49) + '.localhost'
  assert.equal(longest.length, 251)
  assert.equal(supportsWildcard(longest), true)
  assert.equal(supportsWildcard('a.' + longest), false)
  for (const host of ['', 'shop.test', '127.0.0.1', '*.shop.localhost', 'a.' + longest]) {
    assert.ok(invalidAddress({ ...site, wildcard: true, host }, snapshot))
  }
  site.wildcard = true
  site.aliases = ['store.localhost']
  assert.match(invalidAddress({ ...site, aliases: ['us.shop.localhost'] }, snapshot), /already covers/)
  const second = add(snapshot, 'beta')
  for (const host of ['us.store.localhost', 'preview.us.shop.localhost', 'myshop.localhost']) {
    assert.equal(invalidAddress({ ...second, host }, snapshot), '')
  }
})

test('name conflicts cover stopped projects and different ports in either direction', () => {
  const snapshot = workspace()
  const site = add(snapshot, 'alpha')
  site.aliases = ['store.localhost']
  site.wildcard = true
  const second = add(snapshot, 'beta')
  assert.notEqual(site.port, second.port)
  for (const host of [site.host, site.aliases[0], 'preview.alpha.localhost']) {
    const primary = { ...second, host }
    const alias = { ...second, aliases: [host] }
    assert.equal(domainIssue(primary, snapshot)?.section, 'address')
    assert.equal(domainIssue(alias, snapshot)?.section, 'aliases')
    assert.match(invalidAddress(primary, snapshot), /alpha/)
    assert.match(invalidAddress(alias, snapshot), /alpha/)
  }
  assert.equal(invalidAddress(site, snapshot), '')
  site.aliases.push('us.beta.localhost')
  assert.match(invalidAddress({ ...second, wildcard: true }, snapshot), /us\.beta\.localhost/)
  assert.match(invalidAddress({ ...second, host: site.host, wildcard: true }, snapshot), /alpha/)
})

test('web configuration edits require stopping only when effective routing changes', () => {
  const site = add(workspace(), 'alpha')
  assert.equal(routingChanged(site, { ...site, aliases: [], wildcard: false, rewrite: 'inherit' }), false)
  assert.equal(routingChanged(site, { ...site, phpRuntime: legacy }), false)
  const aliases = ['demo.localhost']
  assert.equal(routingChanged({ ...site, aliases }, { ...site, aliases: [...aliases] }), false)
  assert.equal(routingChanged({ ...site, aliases }, { ...site, aliases: ['demo-2.localhost'] }), true)
  for (const edit of [
    { host: 'example.localhost' }, { aliases }, { wildcard: true },
    { rewrite: 'frontController' }, { rewrite: 'filesOnly' }, { rewrite: 'htaccess' },
  ]) {
    assert.equal(routingChanged(site, { ...site, ...edit }), true)
    assert.equal(routingChanged({ ...site, ...edit }, site), true)
  }
})

test('the project list indexes web and database-only sites once per snapshot', () => {
  const snapshot = workspace()
  const first = add(snapshot, 'alpha')
  const second = add(snapshot, 'beta')
  const stopped = add(snapshot, 'gamma')
  stopped.mysqlPort = second.mysqlPort
  snapshot.runningProjects = [{ id: second.id, mysql: true }, { id: first.id, web: true, postgresql: true }]
  const { byId, owners } = indexRunningProjects(snapshot)
  assert.deepEqual(snapshot.projects.filter((p) => byId.has(p.id)), [first, second])
  assert.equal(owners.get(first.httpsPort), first)
  assert.equal(owners.get(first.mailPort), first)
  assert.equal(owners.get(snapshot.settings.postgresPort), first)
  assert.equal(owners.get(second.port), undefined)
  assert.equal(owners.get(second.mysqlPort), second)
  assert.match(portConflict(stopped, snapshot, owners), /beta.*MySQL/)
  const pending = { title: 'Stopping', allProjects: true, services: [] }
  for (const p of snapshot.projects) {
    assert.deepEqual(projectStatus(p, snapshot, pending, byId.get(p.id) ?? null), projectStatus(p, snapshot, pending))
  }
  assert.equal(indexRunningProjects(snapshot, second.id).owners.has(second.mysqlPort), false)
  const next = indexRunningProjects({ ...snapshot, runningProjects: [] })
  assert.equal(next.byId.size, 0)
  assert.equal(portConflict(stopped, snapshot, next.owners), '')
})

test('each row keeps its own state and busy indicators while switching', () => {
  const snapshot = workspace()
  const first = add(snapshot, 'alpha')
  const second = add(snapshot, 'beta')
  const third = add(snapshot, 'gamma')
  snapshot.runningProjects.push({ id: first.id, web: true }, { id: second.id, mysql: true })
  snapshot.selected = third.id
  assert.equal(projectStatus(first, snapshot, null).label, 'Running')
  assert.equal(projectStatus(second, snapshot, null).label, 'Database only')
  const pending = { projectId: second.id, title: 'Stopping', services: [] }
  assert.equal(projectStatus(second, snapshot, pending).label, 'Stopping')
  assert.equal(projectStatus(first, snapshot, pending).label, 'Running')
  assert.equal(projectStatus(third, snapshot, pending).label, 'Stopped')
})

test('project PHP and missing-build checks are independent of the selected site', () => {
  const snapshot = workspace()
  const first = add(snapshot, 'alpha')
  const second = add(snapshot, 'beta')
  first.phpRuntime = legacy
  assert.equal(phpLabel(first, snapshot), 'PHP 8.3')
  assert.equal(phpLabel(second, snapshot), 'PHP 8.5')
  snapshot.phpVersions.pop()
  snapshot.services.find(({ id }) => id === 'php').missing = true
  assert.deepEqual(missingRuntimes(first, snapshot), ['PHP'])
  assert.deepEqual(missingRuntimes(second, snapshot), [])
  second.phpRuntime = { ...current, fpm: legacy.fpm }
  assert.deepEqual(missingRuntimes(second, snapshot), ['PHP'])
})
