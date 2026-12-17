import type { Project, Service, ServiceId, Snapshot, TemplateId } from './api'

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

export const databases = ['mysql', 'postgresql'] as const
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

export function needsRuntime(id: ServiceId, snapshot: Snapshot): boolean {
  return snapshot.services.some((service) => service.id === id && service.missing)
}

function projectPhp(project: Project, snapshot: Snapshot) {
  const { php, fpm } = project.phpRuntime ?? snapshot.settings
  return snapshot.phpVersions.find(
    (build) => build.php === php && (snapshot.platform === 'windows' || build.fpm === fpm),
  )
}

export function phpLabel(project: Project, snapshot: Snapshot) {
  const version = projectPhp(project, snapshot)?.version
  if (version && version !== '—') return 'PHP ' + version
  return project.phpRuntime ? 'Custom PHP' : 'PHP'
}

export function missingRuntimes(project: Project, snapshot: Snapshot) {
  return snapshot.services
    .filter(({ id, missing }) =>
      id === 'php' ? !projectPhp(project, snapshot) : missing && (id === 'apache' || project[id]),
    )
    .map(({ id }) => serviceNames[id])
}

export function activeServices(project: Project, snapshot: Snapshot) {
  return snapshot.runningProjects.find((active) => active.id === project.id)
}

// Only the selected project carries live checks for ports in use by other applications.
export function projectIssue(project: Project, snapshot: Snapshot) {
  if (project.id !== snapshot.selected) return null
  return snapshot.services.find(({ id, running, missing, issue }) => {
    if (!issue || running || missing) return false
    if (id === 'apache') return !snapshot.alternative || issue.includes('SMTP')
    return id === 'php' || project[id]
  })?.issue
}

export function projectStatus(project: Project, snapshot: Snapshot, pending: Progress | null): Status {
  const active = activeServices(project, snapshot)
  if (pending && (pending.projectId === project.id || (pending.allProjects && active))) {
    return { label: pending.title, tone: 'busy' }
  }
  if (project.id === snapshot.selected) {
    if (snapshot.alternative !== null || snapshot.httpsIssue) return { label: 'Check ports', tone: 'warn' }
    if (!active?.web && projectIssue(project, snapshot)) return { label: 'Check setup', tone: 'warn' }
    if (snapshot.webSetup) return { label: 'Setup needed', tone: 'warn' }
  }
  if (active?.web) return { label: 'Running', tone: 'on' }
  if (active) return { label: 'Database only', tone: 'on' }
  return { label: 'Stopped' }
}

export function serviceStatus(service: Service, snapshot: Snapshot, pending: Progress | null): Status {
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

// Include stopped sites so the next launch does not depend on which site starts first.
export function suggestedPorts(snapshot: Snapshot, projectId = '', reserved: number[] = []) {
  const used = new Set(reserved)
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

export function runningPorts(snapshot: Snapshot, excludeId = '') {
  const owners = new Map<number, Project>()
  for (const p of snapshot.projects) {
    if (p.id === excludeId) continue
    const active = activeServices(p, snapshot)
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
  return owners
}

export function portConflict(
  p: Project,
  snapshot: Snapshot,
  owners = runningPorts(snapshot, p.id),
  original?: Project,
): string {
  const { mysqlPort, postgresPort } = projectPorts(p, snapshot)
  // Editing a PHP pin or name does not start a site's inactive services.
  // Keep checking all ports at launch, and newly requested bindings on save.
  const saved = original?.id && original.id === p.id ? projectPorts(original, snapshot) : undefined
  for (const [name, port, previous] of [
    ['HTTP', p.port, original?.host === p.host && saved?.port],
    ['HTTPS', p.https && p.httpsPort, original?.host === p.host && original.https && saved?.httpsPort],
    ['SMTP', p.mail && p.mailPort, original?.mail && saved?.mailPort],
    ['MySQL', p.mysql && mysqlPort, original?.mysql && saved?.mysqlPort],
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

export function invalidAddress(p: Project, snapshot: Snapshot, original?: Project): string {
  const labels = p.host.split('.')
  const suffix = labels.pop()
  if (
    p.host &&
    (!labels.length ||
      (suffix !== 'localhost' && suffix !== 'test') ||
      p.host.length > 253 ||
      labels.some((label) => !/^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(label)))
  )
    return 'Use a local domain such as shop.localhost or shop.test. Leave it blank for 127.0.0.1.'
  if (p.host && snapshot.projects.some((other) => other.id !== p.id && other.host === p.host)) {
    return 'Another project uses this domain. Choose a different local name.'
  }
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
  if (mysqlPort === postgresPort) return 'Choose different ports for MySQL and PostgreSQL.'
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
