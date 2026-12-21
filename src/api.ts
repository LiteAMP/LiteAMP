import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

export type ServiceId = 'apache' | 'php' | 'mysql' | 'postgresql'
export type TemplateId = 'wordpress' | 'joomla' | 'php'
export type PhpRuntime = { php: string; fpm: string }
export type PhpVersion = PhpRuntime & { version: string; profileId: string; aliases?: PhpRuntime[] }
export type XdebugOptions = {
  enabled: boolean
  port: number
  start: 'trigger' | 'yes'
  path: string | null
}
export type PhpExtension = { name: string; enabled: boolean; defaultEnabled: boolean; builtIn: boolean }
export type PhpExtensions = {
  version: string
  extensions: PhpExtension[]
  xdebug: XdebugOptions
  xdebugPath: string | null
  xdebugAvailable: string | null
  runningSites: string[]
  sites: string[]
  extensionDir: string
}
export const phpExtensions = (runtime: PhpRuntime) =>
  invoke<PhpExtensions>('php_extensions', { runtime })
export const savePhpExtensions = (runtime: PhpRuntime, enabled: string[], xdebug: XdebugOptions) =>
  invoke<PhpExtensions>('save_php_extensions', { runtime, enabled, xdebug })
export const installXdebug = (runtime: PhpRuntime) => invoke<PhpExtensions>('install_xdebug', { runtime })
export const chooseXdebug = () => invoke<string | null>('choose_xdebug')
export const testXdebug = (port: number) => invoke<boolean>('test_xdebug', { port })
export type RunningProject = { id: string; web: boolean; mysql: boolean; postgresql: boolean }
export type Project = {
  mariadb?: boolean
  phpRuntime?: PhpRuntime | null
  mysqlPort?: number | null
  postgresPort?: number | null
  template?: TemplateId | null
  adminUser?: string
  id: string
  name: string
  root: string
  port: number
  host: string
  aliases?: string[]
  wildcard?: boolean
  rewrite?: 'inherit' | 'frontController' | 'filesOnly' | 'htaccess'
  https: boolean
  httpsPort: number
  mail: boolean
  mailPort: number
  mysql: boolean
  postgresql: boolean
  pinned: boolean
}
export type TemplateStatus = { checkedAt: number | null; stale: boolean }
export type TemplateCatalog = {
  parent: string
  wordpress: TemplateStatus
  joomla: TemplateStatus
  templates: {
    id: TemplateId
    version: string
    size: number
    minPhp: string
    maxPhp: string | null
    legacy: boolean
  }[]
}
export type CreateTemplate = {
  template: TemplateId
  version: string
  parent: string
  folder: string
  project: Project
  admin: string
  email: string
  password: string
}
export type TemplateProgress = {
  phase: 'download' | 'verify' | 'extract' | 'database' | 'configure' | 'start'
  received: number
  total: number
}
export const templateCatalog = () => invoke<TemplateCatalog>('template_catalog')
export const refreshTemplateCatalog = (template: TemplateId, force: boolean) =>
  invoke<TemplateCatalog>('refresh_template_catalog', { template, force })
export const chooseParent = () => invoke<string | null>('choose_parent')
export const createTemplate = (request: CreateTemplate) =>
  invoke<Snapshot>('create_template', { request })
export const subscribeTemplate = (callback: (event: TemplateProgress) => void) =>
  listen<TemplateProgress>('template-progress', (event) => callback(event.payload))
export const cancelTemplate = () => invoke<void>('cancel_template')
export const openAdmin = () => invoke<void>('open_admin')
export type SettingsSection = 'general' | 'runtimes' | 'web' | ServiceId
export type ApacheOptions = {
  timeoutSec: number
  keepAlive: boolean
  keepAliveTimeoutSec: number
  maxKeepAliveRequests: number
  logLevel: 'error' | 'warn' | 'info' | 'debug'
  frontController: boolean
}
export type PhpOptions = {
  debug: boolean
  memoryMb: number
  uploadMb: number
  postMb: number
  maxExecutionSec: number
  maxInputSec: number
  maxInputVars: number
  maxFileUploads: number
  opcache: boolean
}
export type MysqlOptions = {
  maxConnections: number
  bufferPoolMb: number
  maxPacketMb: number
  waitTimeoutSec: number
  slowQueryLog: boolean
  longQueryMs: number
}
export type PostgresOptions = {
  maxConnections: number
  sharedBuffersMb: number
  workMemMb: number
  maintenanceWorkMemMb: number
  statementTimeoutMs: number
  slowQueryMs: number
}
export type Settings = {
  httpd: string
  php: string
  fpm: string
  mysqld: string
  mariadbd: string
  postgres: string
  mysqlPort: number
  postgresPort: number
  apacheOptions: ApacheOptions
  phpOptions: PhpOptions
  mysqlOptions: MysqlOptions
  postgresOptions: PostgresOptions
}
export const runtimeDefaults = () => invoke<Settings>('runtime_defaults')
export const startupEnabled = () => invoke<boolean>('startup_enabled')
export const setStartup = (enabled: boolean) => invoke<boolean>('set_startup', { enabled })
export type LaunchPreferences = { startServices: boolean; startInTray: boolean; closeToTray: boolean }
export const saveLaunch = (launch: LaunchPreferences) => invoke<Snapshot>('save_launch', { launch })
export type AppInfo = { version: string; arch: string; repository: string }
export type AppUpdate = { version: string; size: number }
export type UpdateProgress = { phase: 'download' | 'verify' | 'install'; received: number; total: number }
export const checkAppUpdate = () => invoke<AppUpdate | null>('check_app_update')
export const installAppUpdate = (version: string) => invoke<void>('install_app_update', { version })
export const cancelAppUpdate = () => invoke<void>('cancel_app_update')
export const subscribeAppUpdate = (callback: (event: UpdateProgress) => void) =>
  listen<UpdateProgress>('update-progress', (event) => callback(event.payload))
export const appInfo = () => invoke<AppInfo>('app_info')
export const openRepository = () => invoke<void>('open_repository')
export const revealLog = (id: ServiceId) => invoke<void>('reveal_log', { id })
export type Service = {
  id: ServiceId
  recovering?: boolean
  version: string
  running: boolean
  missing: boolean
  port: number | null
  issue: string | null
}
export type Snapshot = {
  cmsWarning?: string
  mysqlInitialized?: boolean
  discoveryRoot: string
  runningProjects: RunningProject[]
  phpVersions: PhpVersion[]
  launch: LaunchPreferences
  launchError: string | null
  projects: Project[]
  selected: string
  settings: Settings
  services: Service[]
  logs: { at: number; source: string; text: string }[]
  alternative: number | null
  mailRunning: boolean
  mailCount: number
  latestMailId: string | null
  httpsIssue: string | null
  webSetup: string | null
  platform: string
  tray: boolean
}
export type Credentials = {
  user: string
  database: string
  password: string
  port: number
  host: string
}
type Destination = 'overview' | 'logs' | 'settings' | 'mail' | 'about' | SettingsSection
export type Notice = 'changed' | 'close' | 'busy' | Destination
export type RuntimePackage = {
  mariadb?: boolean
  phpReleases?: { version: string; size: number; installed: boolean }[]
  id: ServiceId
  installed: string | null
  version: string
  size: number
  status: 'available' | 'installed' | 'update' | 'migration' | 'manual'
  note: string
  checkError?: string | null
}
export const runtimePackages = (check: boolean) => invoke<RuntimePackage[]>('runtime_packages', { check })
export const installPackage = (id: ServiceId, version?: string) => invoke<Snapshot>('install_package', { id, version })
export type DownloadProgress = {
  id: ServiceId
  phase: 'download' | 'verify' | 'extract'
  received: number
  total: number
}
export const subscribeDownload = (callback: (event: DownloadProgress) => void) =>
  listen<DownloadProgress>('runtime-progress', (event) => callback(event.payload))
export const cancelInstall = () => invoke<void>('cancel_install')

export const snapshot = () => invoke<Snapshot>('snapshot')
export const projectOptions = (id: string, root: string) =>
  invoke<[Project | null, boolean]>('project_options', { id, root })
export const saveProject = (project: Project, stop = false) => invoke<Snapshot>('save_project', { project, stop })
export const saveProjectPorts = (project: Project) => invoke<Snapshot>('save_project_ports', { project })
export const syncCmsPort = (projectId: string) => invoke<Snapshot>('sync_cms_port', { projectId })
export type Discovery = {
  root: string
  candidates: { project: Project; kind: string }[]
  truncated: boolean
}
export const discoverProjects = () => invoke<Discovery>('discover_projects')
export const chooseDiscoveryRoot = () => invoke<Discovery | null>('choose_discovery_root')
export const disableDiscovery = () => invoke<Snapshot>('disable_discovery')
export const importProjects = (projects: Project[]) => invoke<Snapshot>('import_projects', { projects })
export const removeProject = (id: string, stop: boolean) => invoke<Snapshot>('remove_project', { id, stop })
export const selectProject = (id: string) => invoke<Snapshot>('select_project', { id })
export const saveSettings = (settings: Settings) => invoke<Snapshot>('save_settings', { settings })
export const control = (action: 'start' | 'stop' | 'restart', service?: ServiceId, port?: number, projectId?: string) =>
  invoke<Snapshot>('control', { action, service, port, projectId })
export const stopAll = () => invoke<Snapshot>('stop_all')
export const chooseRoot = () => invoke<string | null>('choose_root')
export const chooseBinary = () => invoke<string | null>('choose_binary')
export const openSite = (projectId?: string, host?: string) => invoke<void>('open_site', { projectId, host })
export type SecurityInfo = {
  trusted: boolean
  fingerprint: string
  certificate: string
  mapped: boolean
  domainReady: boolean
  hint: string
}
export const securityInfo = () => invoke<SecurityInfo>('security_info')
export const trustAuthority = (trust: boolean, fingerprint: string) =>
  invoke<SecurityInfo>('trust_authority', { trust, fingerprint })
export const mapDomain = (add: boolean, projectId: string) =>
  invoke<SecurityInfo>('map_domain', { add, projectId })
export type MailSummary = {
  id: string
  subject: string
  from: string
  to: string
  at: number
  size: number
}
export type MailMessage = MailSummary & { text: string; html: string; attachments: string[] }
export const mailList = () => invoke<MailSummary[]>('mail_list')
export const mailRead = (id: string) => invoke<MailMessage>('mail_read', { id })
export const mailDelete = (projectId: string, id?: string) =>
  invoke<MailSummary[]>('mail_delete', { projectId, id })
export const terminal = () => invoke<void>('terminal')
export type ComposerStatus = {
  installed: string | null
  latest: string | null
  issue: string | null
  directory: string
  manifest: boolean
  locked: boolean
  php: string
  version: string
  phpIssue: string | null
}
export type ComposerEvent =
  | { kind: 'download'; received: number; total: number }
  | { kind: 'output'; text: string }
export const composerStatus = (projectId: string, check = false) =>
  invoke<ComposerStatus>('composer_status', { projectId, check })
export const installComposer = () => invoke<string>('install_composer')
export const runComposer = (projectId: string, command: string) =>
  invoke<number>('run_composer', { projectId, command })
export const composerTerminal = (projectId: string) => invoke<void>('composer_terminal', { projectId })
export const cancelComposer = () => invoke<void>('cancel_composer')
export const subscribeComposer = (callback: (event: ComposerEvent) => void) =>
  listen<ComposerEvent>('composer-progress', (event) => callback(event.payload))
export const credentials = (id: ServiceId) => invoke<Credentials>('credentials', { id })
export const hideWindow = () => invoke<void>('hide_window')
export const quit = () => invoke<void>('quit')
export const setSettingsEdited = (edited: boolean) => invoke<void>('set_settings_edited', { edited })
export const exportLogs = (text: string) => invoke<void>('export_logs', { text })
export const openTray = () => invoke<void>('open_tray')
export const showDashboard = (page: Destination) => invoke<void>('show_dashboard', { page })
export function subscribe(callback: (event: Notice) => void) {
  // The very first tray action can create the dashboard. Its destination
  // travels with the URL because the event listener doesn't exist yet.
  const destinations: Destination[] = ['logs', 'settings', 'mail', 'about', 'general', 'runtimes', 'web', 'apache', 'php', 'mysql', 'postgresql']
  const initial = destinations.find(page => location.hash === '#' + page)
  if (initial) callback(initial)
  return listen<Notice>('liteamp', (event) => callback(event.payload))
}
