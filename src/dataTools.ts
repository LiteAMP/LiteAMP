import { Channel, invoke } from '@tauri-apps/api/core'
import type { Snapshot } from './api'
import type { databases } from './workspace'

export type Database = (typeof databases)[number]
export type SiteActivity = {
  phase: string
  database: string
  folder: string
  files: number
  totalFiles: number
  bytes: number
  totalBytes: number
}
export type SiteUpdate = SiteActivity & { at: number }
type Report = (event: SiteUpdate) => void

// Each operation owns its stream. Late messages cannot update a subsequent job.
async function runSite(command: string, args: Record<string, unknown>, report: Report) {
  const progress = new Channel<SiteActivity>((event) => report({ ...event, at: performance.now() }))
  try {
    return await invoke<Snapshot>(command, { ...args, progress })
  } finally {
    progress.onmessage = () => {}
  }
}
export type QueryResult = {
  columns: string[]
  rows: (string | null)[][]
  truncated: boolean
  message: string
}
export type Backup = {
  id: string
  name: string
  created: number
  size: number
  files?: number
  databases?: string[]
}
export type ToolActions = {
  disabled: boolean
  busy: boolean
  notify: (message: string) => void
  refresh: (force?: boolean) => Promise<void>
}

export function databaseTools(projectId: string, id: Database) {
  const target = { projectId, id }
  return {
    tables: () => invoke<string[]>('db_tables', target),
    preview: (table: string, offset: number) => invoke<QueryResult>('db_preview', { ...target, table, offset }),
    query: (sql: string) => invoke<QueryResult>('db_query', { ...target, sql }),
    exportFile: () => invoke<boolean>('db_export', target),
    importFile: () => invoke<boolean>('db_import', target),
  }
}

export function snapshotTools(projectId: string, id: Database | undefined, report: Report) {
  const target = id ? { projectId, id } : { projectId }
  const prefix = id ? 'db_' : 'site_'
  const change = (command: string, args: { name: string } | { key: string }) =>
    id ? invoke<void>('db_' + command, { ...target, ...args })
      : runSite('site_' + command, { projectId, ...args }, report)
  return {
    list: () => invoke<Backup[]>(prefix + 'snapshots', target),
    create: (name: string) => change('snapshot', { name }),
    restore: (key: string) => change('restore', { key }),
    remove: (key: string) => change('delete_snapshot', { key }),
  }
}

export const cloneSite = (projectId: string, name: string, parent: string, folder: string, host: string, report: Report) =>
  runSite('clone_site', { projectId, name, parent, folder, host }, report)
