import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

export type ServiceId = 'apache' | 'php' | 'mysql' | 'postgresql'
export type TemplateId = 'wordpress' | 'joomla' | 'php'
export type Project = {
  template?: TemplateId | null
  adminUser?: string
  id: string
  name: string
  root: string
  port: number
  host: string
  https: boolean
  httpsPort: number
  mail: boolean
  mailPort: number
  mysql: boolean
  postgresql: boolean
  pinned: boolean
}
export type TemplateCatalog = {
  parent: string
  templates: { id: TemplateId; version: string; size: number }[]
}
export type CreateTemplate = {
  template: TemplateId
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
export const chooseParent = () => invoke<string | null>('choose_parent')
export const createTemplate = (request: CreateTemplate, stopFirst: boolean) =>
  invoke<Snapshot>('create_template', { request, stopFirst })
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
export const appInfo = () => invoke<AppInfo>('app_info')
export const openRepository = () => invoke<void>('open_repository')
export const revealLog = (id: ServiceId) => invoke<void>('reveal_log', { id })
export type Service = {
  id: ServiceId
  version: string
  running: boolean
  missing: boolean
  port: number | null
  issue: string | null
}
export type Snapshot = {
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
type Destination = 'overview' | 'logs' | 'settings' | 'mail' | SettingsSection
export type Notice = 'changed' | 'close' | 'busy' | Destination
export type RuntimePackage = {
  id: ServiceId
  installed: string | null
  version: string
  size: number
  status: 'available' | 'installed' | 'update' | 'migration' | 'manual'
  note: string
  checkError?: string | null
}
export const runtimePackages = (check: boolean) => invoke<RuntimePackage[]>('runtime_packages', { check })
export const installPackage = (id: ServiceId) => invoke<Snapshot>('install_package', { id })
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
export const saveProject = (project: Project) => invoke<Snapshot>('save_project', { project })
export const removeProject = (id: string) => invoke<Snapshot>('remove_project', { id })
export const selectProject = (id: string) => invoke<Snapshot>('select_project', { id })
export const saveSettings = (settings: Settings) => invoke<Snapshot>('save_settings', { settings })
export const control = (action: 'start' | 'stop' | 'restart', service?: ServiceId, port?: number) =>
  invoke<Snapshot>('control', { action, service, port })
export const chooseRoot = () => invoke<string | null>('choose_root')
export const chooseBinary = () => invoke<string | null>('choose_binary')
export const openSite = () => invoke<void>('open_site')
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
export const credentials = (id: ServiceId) => invoke<Credentials>('credentials', { id })
export const hideWindow = () => invoke<void>('hide_window')
export const quit = () => invoke<void>('quit')
export const exportLogs = (text: string) => invoke<void>('export_logs', { text })
export const openTray = () => invoke<void>('open_tray')
export const showDashboard = (page: Destination) => invoke<void>('show_dashboard', { page })
export const subscribe = (callback: (event: Notice) => void) =>
  listen<Notice>('liteamp', (event) => callback(event.payload))
