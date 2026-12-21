import type { PhpRuntime, Project, RunningProject, Service, ServiceId, Snapshot, TemplateId } from './api'

export const templateNames = {
  wordpress: 'WordPress',
  joomla: 'Joomla',
  php: 'PHP starter',
} satisfies Record<TemplateId, string>

export function adminUrl(project: Project) {
  if (project.template === 'wordpress') return siteUrl(project) + '/wp-admin/'
  if (project.template === 'joomla') return siteUrl(project) + '/administrator/'
  return ''
}

export const serviceNames = {
  apache: 'Apache',
  php: 'PHP',
  mysql: 'MySQL',
  postgresql: 'PostgreSQL',
} satisfies Record<ServiceId, string>

export const settingsNames = { ...serviceNames, mysql: 'MySQL / MariaDB' }
export const databases = ['mysql', 'postgresql'] as const
export const databasePortKeys = { mysql: 'mysqlPort', postgresql: 'postgresPort' } as const

export function managedDatabaseConfig(project: Project) {
  if (project.template === 'joomla') return { name: 'Joomla', file: 'configuration.php' }
  if (project.template === 'wordpress') return { name: 'WordPress', file: 'wp-config.php' }
}

export function serviceName(id: ServiceId, project: Project) {
  return id === 'mysql' && project.mariadb ? 'MariaDB' : serviceNames[id]
}
export const pages = {
  Overview: 'layout-dashboard',
  Projects: 'folders',
  Composer: 'package',
  Databases: 'database',
  Mail: 'mail',
  Logs: 'scroll-text',
  Settings: 'settings',
} as const
export type Page = keyof typeof pages
export type Theme = 'light' | 'dark' | 'system'
export type Action = 'start' | 'stop' | 'restart'
export type Progress = { title: string; services: ServiceId[]; projectId?: string; allProjects?: boolean }
export type Entry = Snapshot['logs'][number]
export type Status = { label: string; tone?: 'on' | 'warn' | 'busy' }

export function needsRuntime(id: ServiceId, snapshot: Snapshot, project?: Project): boolean {
  if (project && id === 'php') return !projectPhp(project, snapshot)
  if (project && id === 'mysql') {
    // The live service check refers to the selected project's database engine.
    // A draft can choose a different engine even while editing that same project.
    const selected = snapshot.projects.find((p) => p.id === snapshot.selected)
    if (!!project.mariadb !== !!selected?.mariadb) {
      return !(project.mariadb ? snapshot.settings.mariadbd : snapshot.settings.mysqld)
    }
  }
  return snapshot.services.some((service) => service.id === id && service.missing)
}

export function phpBuild({ php, fpm }: PhpRuntime, snapshot: Snapshot) {
  const matches = (runtime: PhpRuntime) =>
    runtime.php === php && (snapshot.platform === 'windows' || runtime.fpm === fpm)
  return snapshot.phpVersions.find((build) => matches(build) || build.aliases?.some(matches))
}

export function projectPhp(project: Project, snapshot: Snapshot) {
  return phpBuild(project.phpRuntime ?? snapshot.settings, snapshot)
}

export function phpLabel(project: Project, snapshot: Snapshot) {
  const version = projectPhp(project, snapshot)?.version
  if (version && version !== '—') return 'PHP ' + version
  return project.phpRuntime ? 'Custom PHP' : 'PHP'
}

export function missingRuntimes(project: Project, snapshot: Snapshot) {
  return snapshot.services
    .filter(({ id }) => (id === 'apache' || id === 'php' || project[id]) && needsRuntime(id, snapshot, project))
    .map(({ id }) => serviceName(id, project))
}

export function activeServices(project: Project, snapshot: Snapshot) {
  return snapshot.runningProjects.find((active) => active.id === project.id)
}

// Only the selected project carries live checks for ports in use by other applications.
export function projectIssue(project: Project, snapshot: Snapshot) {
  if (project.id !== snapshot.selected) return null
  const recovery = snapshot.services.find((s) => s.recovering)
  if (recovery) return recovery.issue
  return snapshot.services.find(({ id, running, missing, issue }) => {
    if (!issue || running || missing) return false
    if (id === 'apache') return !snapshot.alternative || issue.includes('SMTP')
    return id === 'php' || project[id]
  })?.issue
}

export function projectStatus(
  project: Project,
  snapshot: Snapshot,
  pending: Progress | null,
  active: RunningProject | null = activeServices(project, snapshot) ?? null,
): Status {
  if (pending && (pending.projectId === project.id || (pending.allProjects && active))) {
    return { label: pending.title, tone: 'busy' }
  }
  if (project.id === snapshot.selected) {
    if (snapshot.services.some((s) => s.recovering)) return { label: 'Shutting down', tone: 'busy' }
    if (snapshot.alternative !== null || snapshot.httpsIssue) return { label: 'Check ports', tone: 'warn' }
    if (!active?.web && projectIssue(project, snapshot)) return { label: 'Check setup', tone: 'warn' }
    if (snapshot.webSetup) return { label: 'Setup needed', tone: 'warn' }
  }
  if (active?.web) return { label: 'Running', tone: 'on' }
  if (active) return { label: 'Database only', tone: 'on' }
  return { label: 'Stopped' }
}

export function serviceStatus(service: Service, snapshot: Snapshot, pending: Progress | null): Status {
  if (service.recovering) return { label: 'Stopping', tone: 'busy' }
  if (pending?.services.includes(service.id)) return { label: pending.title, tone: 'busy' }
  if (service.running) return { label: 'Running', tone: 'on' }
  if (service.missing) return { label: 'Missing', tone: 'warn' }
  if (service.id === 'apache' && (snapshot.alternative !== null || snapshot.httpsIssue))
    return { label: 'Port busy', tone: 'warn' }
  if (service.issue) return { label: 'Check setup', tone: 'warn' }
  return { label: 'Stopped' }
}

export function projectPorts(p: Project, snapshot: Snapshot) {
  return {
    port: p.port,
    httpsPort: p.httpsPort,
    mailPort: p.mailPort,
    mysqlPort: p.mysqlPort ?? snapshot.settings.mysqlPort,
    postgresPort: p.postgresPort ?? snapshot.settings.postgresPort,
  }
}

export function projectRuntimeSummary(project: Project, snapshot: Snapshot) {
  const { mysqlPort, postgresPort } = projectPorts(project, snapshot)
  return [
    phpLabel(project, snapshot),
    project.mysql && serviceName('mysql', project) + ' ' + mysqlPort,
    project.postgresql && 'PostgreSQL ' + postgresPort,
  ].filter(Boolean).join(' · ')
}

// Include stopped sites so the next launch does not depend on which site starts first.
export function suggestedPorts(snapshot: Snapshot, projectId = '', reserved: number[] = []) {
  const used = new Set(reserved)
  // The selected project also reports conflicts with programs outside LiteAMP.
  for (const service of snapshot.services) {
    if ((service.id === 'mysql' || service.id === 'postgresql') && service.port &&
        service.issue && !service.missing && !service.running) used.add(service.port)
  }
  for (const p of snapshot.projects) {
    if (p.id === projectId) continue
    const ports = projectPorts(p, snapshot)
    used.add(p.port)
    if (p.https) used.add(p.httpsPort)
    if (p.mail) used.add(p.mailPort)
    if (p.mysql) used.add(ports.mysqlPort)
    if (p.postgresql) used.add(ports.postgresPort)
  }
  function claim(start: number, avoid?: number) {
    let port = start
    while (used.has(port) || port === avoid) {
      port = port === 65535 ? 1024 : port + 1
      if (port === start) break
    }
    used.add(port)
    return port
  }
  const mysqlPort = claim(snapshot.settings.mysqlPort, snapshot.settings.postgresPort)
  const postgresPort = claim(snapshot.settings.postgresPort)
  return { port: claim(8080), httpsPort: claim(8443), mailPort: claim(1025), mysqlPort, postgresPort }
}

export function suggestedDatabasePorts(
  draft: Project,
  snapshot: Snapshot,
  only?: (typeof databases)[number],
) {
  const reserved = [draft.port]
  if (draft.https) reserved.push(draft.httpsPort)
  if (draft.mail) reserved.push(draft.mailPort)
  // The engine validates both database ports, including disabled services.
  const current = projectPorts(draft, snapshot)
  if (!draft.mysql || only === 'postgresql') reserved.push(current.mysqlPort)
  if (!draft.postgresql || only === 'mysql') reserved.push(current.postgresPort)
  const { mysqlPort, postgresPort } = suggestedPorts(snapshot, draft.id, reserved)
  return { mysqlPort, postgresPort }
}

export function newProject(snapshot: Snapshot): Project {
  const ports = suggestedPorts(snapshot)
  return {
    ...ports,
    id: '',
    name: '',
    root: '',
    host: '',
    https: false,
    mysql: false,
    mysqlPort: ports.mysqlPort === snapshot.settings.mysqlPort ? null : ports.mysqlPort,
    postgresql: false,
    postgresPort: ports.postgresPort === snapshot.settings.postgresPort ? null : ports.postgresPort,
    mail: false,
    pinned: true,
  }
}

export function localDomain(name: string) {
  if (!name.trim()) return ''
  const label = name
    .normalize('NFKD')
    .toLowerCase()
    .replace(/\p{Mark}/gu, '')
    .replace(/[^a-z0-9]+/g, '-')
    .slice(0, 63)
    .replace(/^-|-$/g, '')
  return (label || 'project') + '.localhost'
}

export function siteUrl(project: Project, secure = project.https) {
  const port = secure ? project.httpsPort : project.port
  const suffix = !port || port === (secure ? 443 : 80) ? '' : ':' + port
  return (secure ? 'https://' : 'http://') + (project.host || '127.0.0.1') + suffix
}

// Build both lookups once per snapshot, including database-only projects.
export function indexRunningProjects(snapshot: Snapshot, excludeId = '') {
  const byId = new Map(snapshot.runningProjects.map((p) => [p.id, p]))
  if (excludeId) byId.delete(excludeId)
  const owners = new Map<number, Project>()
  if (!byId.size) return { byId, owners }
  for (const p of snapshot.projects) {
    const active = byId.get(p.id)
    if (!active) continue
    const ports = projectPorts(p, snapshot)
    if (active.web) {
      owners.set(p.port, p)
      if (p.https) owners.set(p.httpsPort, p)
      if (p.mail) owners.set(p.mailPort, p)
    }
    if (active.mysql) owners.set(ports.mysqlPort, p)
    if (active.postgresql) owners.set(ports.postgresPort, p)
  }
  return { byId, owners }
}

export function busyDatabase(project: Project, snapshot: Snapshot) {
  if (!project.id) return
  const { owners } = indexRunningProjects(snapshot, project.id)
  const ports = projectPorts(project, snapshot)
  return databases.find((id) => project[id] && (
    owners.has(ports[databasePortKeys[id]]) ||
    (project.id === snapshot.selected && snapshot.services.some((s) =>
      s.id === id && !s.running && !s.missing && !s.recovering && s.issue))
  ))
}

export function portConflict(
  p: Project,
  snapshot: Snapshot,
  owners = indexRunningProjects(snapshot, p.id).owners,
  original?: Project,
): string {
  if (!owners.size) return ''
  const { mysqlPort, postgresPort } = projectPorts(p, snapshot)
  // Editing a PHP pin or name does not start a site's inactive services.
  // Keep checking all ports at launch, and newly requested bindings on save.
  const saved = original?.id && original.id === p.id ? projectPorts(original, snapshot) : undefined
  for (const [name, port, previous] of [
    ['HTTP', p.port, original?.host === p.host && saved?.port],
    ['HTTPS', p.https && p.httpsPort, original?.host === p.host && original.https && saved?.httpsPort],
    ['SMTP', p.mail && p.mailPort, original?.mail && saved?.mailPort],
    [serviceName('mysql', p), p.mysql && mysqlPort, original?.mysql && saved?.mysqlPort],
    ['PostgreSQL', p.postgresql && postgresPort, original?.postgresql && saved?.postgresPort],
  ] as const) {
    if (!port || port === previous) continue
    const other = owners.get(port)
    if (!other || other.id === p.id) continue
    if ((port === 80 || port === 443) && other.host && p.host) continue
    return `${other.name} is using port ${port}. Choose a different ${name} port for this project.`
  }
  return ''
}

export type AddressSection = 'address' | 'aliases' | 'rewrites'
export const maxAliases = 8

// Empty rows are just placeholders in the editor. Preserve duplicates for validation.
export function normalizeAliases(aliases: string[] = []) {
  return aliases.map((name) => name.trim().toLowerCase()).filter(Boolean)
}

export function routingChanged(previous: Project, next: Project) {
  const aliases = previous.aliases ?? []
  const edited = next.aliases ?? []
  return (
    previous.host !== next.host ||
    !!previous.wildcard !== !!next.wildcard ||
    (previous.rewrite ?? 'inherit') !== (next.rewrite ?? 'inherit') ||
    aliases.length !== edited.length ||
    aliases.some((name, index) => name !== edited[index])
  )
}

// A port-only save can resume precisely the services that were already running.
// Compare overrides too, even when a pinned number matches the current default.
export function projectSaveMode(project: Project, next: Project, snapshot: Snapshot) {
  if (!project.id) return 'save'
  const portsChanged = databases.some((id) => {
    const key = databasePortKeys[id]
    return (project[key] ?? null) !== (next[key] ?? null)
  })
  const stackChanged = routingChanged(project, next) ||
    project.root !== next.root || project.port !== next.port ||
    project.https !== next.https || project.httpsPort !== next.httpsPort ||
    project.mail !== next.mail || project.mailPort !== next.mailPort ||
    project.mysql !== next.mysql || !!project.mariadb !== !!next.mariadb ||
    project.postgresql !== next.postgresql
  const phpChanged = project.phpRuntime?.php !== next.phpRuntime?.php ||
    project.phpRuntime?.fpm !== next.phpRuntime?.fpm
  const active = activeServices(project, snapshot)
  if (portsChanged && !stackChanged && !phpChanged && project.name === next.name && project.pinned === next.pinned) {
    const previous = projectPorts(project, snapshot)
    const proposed = projectPorts(next, snapshot)
    if (databases.some((id) => active?.[id] &&
        previous[databasePortKeys[id]] !== proposed[databasePortKeys[id]])) return 'restartPorts'
    return 'ports'
  }
  if (active && (portsChanged || stackChanged)) return 'stop'
  if (active?.web && phpChanged) return 'php'
  return 'save'
}
export type ProjectSaveMode = ReturnType<typeof projectSaveMode>

function validDomain(host: string) {
  const labels = host.split('.')
  const suffix = labels.pop()
  return (
    labels.length > 0 &&
    (suffix === 'localhost' || suffix === 'test') &&
    host.length <= 253 &&
    labels.every((label) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(label))
  )
}

export function supportsWildcard(host: string) {
  return host.length <= 251 && host.endsWith('.localhost') && validDomain(host)
}

function coversSubdomain(project: Project, host: string) {
  return project.wildcard && host.slice(host.indexOf('.') + 1) === project.host
}

export function domainIssue(p: Project, snapshot: Snapshot): { section: AddressSection; message: string } | null {
  const address = (message: string) => ({ section: 'address' as const, message })
  const aliases = (message: string) => ({ section: 'aliases' as const, message })
  const extra = p.aliases ?? []
  if (!p.host) {
    return p.wildcard || extra.length ? address('Enter a local domain before adding aliases or a wildcard.') : null
  }
  if (!validDomain(p.host)) {
    return address('Use a local domain such as shop.localhost or shop.test. Leave it blank for 127.0.0.1.')
  }
  if (p.wildcard && !supportsWildcard(p.host)) {
    return aliases('Turn off wildcard subdomains or use a .localhost domain with up to 251 characters.')
  }
  if (extra.length > maxAliases) return aliases(`Use up to ${maxAliases} aliases per site.`)
  const names = new Set([p.host])
  for (const alias of extra) {
    if (!validDomain(alias) || !alias.endsWith('.localhost')) {
      return aliases('Use a .localhost alias such as shop-preview.localhost, without a protocol, port or path.')
    }
    if (names.has(alias)) return aliases(`${alias} is already on this project. Give each address a unique name.`)
    if (coversSubdomain(p, alias)) return aliases(`*.${p.host} already covers ${alias}. Remove that alias.`)
    names.add(alias)
  }
  // Reserve names even for stopped projects. Include both directions when an
  // exact name and a wildcard from different sites might cover the same URL.
  for (const other of snapshot.projects) {
    if (other.id === p.id || !other.host) continue
    const others = [other.host, ...(other.aliases ?? [])]
    for (const name of others) {
      if (names.has(name)) {
        const issue = name === p.host ? address : aliases
        return issue(`${other.name} already uses ${name}. Choose another local name.`)
      }
      if (coversSubdomain(p, name)) return aliases(`*.${p.host} overlaps with ${name} on ${other.name}.`)
    }
    for (const name of names) {
      if (coversSubdomain(other, name)) {
        const issue = name === p.host ? address : aliases
        return issue(`${other.name} already covers ${name} with *.${other.host}.`)
      }
    }
  }
  return null
}

export function invalidAddress(p: Project, snapshot: Snapshot, original?: Project): string {
  const issue = domainIssue(p, snapshot)
  if (issue) return issue.message
  const high = (port: number) => Number.isInteger(port) && port >= 1024 && port <= 65535
  if (p.port !== 80 && !high(p.port)) return 'Choose HTTP port 80 or a port from 1024 to 65535.'
  if (p.https && p.httpsPort !== 443 && !high(p.httpsPort)) {
    return 'Choose HTTPS port 443 or a port from 1024 to 65535.'
  }
  if (p.mail && !high(p.mailPort)) return 'Choose an SMTP port from 1024 to 65535.'
  const ports = [p.port, ...(p.https ? [p.httpsPort] : []), ...(p.mail ? [p.mailPort] : [])]
  if (new Set(ports).size !== ports.length) return 'Give HTTP, HTTPS and SMTP separate ports.'
  const { mysqlPort, postgresPort } = projectPorts(p, snapshot)
  if (!high(mysqlPort) || !high(postgresPort)) return 'Choose database ports from 1024 to 65535.'
  if (mysqlPort === postgresPort) return `Choose different ports for ${serviceName('mysql', p)} and PostgreSQL.`
  if (ports.includes(mysqlPort) || ports.includes(postgresPort)) {
    return 'A database uses one of these ports. Choose another port.'
  }
  return portConflict(p, snapshot, undefined, original)
}

export const errorText = (err: unknown) => (err instanceof Error ? err.message : String(err))

export async function copy(value: string) {
  if (!value) return
  try {
    await navigator.clipboard.writeText(value)
  } catch {
    throw new Error('Could not access the clipboard. Select and copy the text manually.')
  }
}
