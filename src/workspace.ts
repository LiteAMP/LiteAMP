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
  Databases: 'database',
  Mail: 'mail',
  Logs: 'scroll-text',
  Settings: 'settings',
} as const
export type Page = keyof typeof pages
export type Theme = 'light' | 'dark' | 'system'
export type Action = 'start' | 'stop' | 'restart'
export type Progress = { title: string; services: ServiceId[] }
export type Entry = Snapshot['logs'][number]
export type Status = { label: string; tone?: 'on' | 'warn' | 'busy' }

export function needsRuntime(id: ServiceId, snapshot: Snapshot): boolean {
  return snapshot.services.some((service) => service.id === id && service.missing)
}

export function missingRuntimes(project: Project, snapshot: Snapshot) {
  return snapshot.services
    .filter(
      ({ id, running, missing }) => !running && missing && (id === 'apache' || id === 'php' || project[id]),
    )
    .map(({ id }) => serviceNames[id])
}

export function projectStatus(project: Project, snapshot: Snapshot, pending: Progress | null): Status {
  if (project.id !== snapshot.selected) return { label: 'Stopped' }
  if (pending?.services.length) return { label: pending.title, tone: 'busy' }
  if (snapshot.alternative !== null || snapshot.httpsIssue) return { label: 'Check ports', tone: 'warn' }
  if (snapshot.webSetup) return { label: 'Setup needed', tone: 'warn' }
  if (snapshot.services.some((s) => s.id === 'apache' && s.running)) return { label: 'Running', tone: 'on' }
  if (snapshot.services.some((s) => s.running)) return { label: 'Database only', tone: 'on' }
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

export function newProject(snapshot: Snapshot): Project {
  const taken = new Set([
    snapshot.settings.mysqlPort,
    snapshot.settings.postgresPort,
    ...snapshot.projects.flatMap((p) => [p.port, ...(p.https ? [p.httpsPort] : [])]),
  ])
  let port = 8080
  while (taken.has(port) && port < 65535) port++
  let httpsPort = 8443
  let mailPort = 1025
  const reserved = new Set([snapshot.settings.mysqlPort, snapshot.settings.postgresPort, port])
  while (reserved.has(httpsPort)) httpsPort++
  while (reserved.has(mailPort)) mailPort++
  return {
    id: '',
    name: '',
    root: '',
    host: '',
    port,
    https: false,
    httpsPort,
    mysql: false,
    postgresql: false,
    mail: false,
    mailPort,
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

export function invalidAddress(p: Project, snapshot: Snapshot): string {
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
  if (ports.some((port) => [snapshot.settings.mysqlPort, snapshot.settings.postgresPort].includes(port))) {
    return 'A database uses one of these ports. Choose another port.'
  }
  return ''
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
