import { execFile } from 'node:child_process'
import { join } from 'node:path'
import { promisify } from 'node:util'

const run = promisify(execFile)

// Request only numeric metrics and process ancestry. Command lines may contain secrets.
const windowsQuery = `
$ErrorActionPreference = 'Stop'
Get-CimInstance -ClassName Win32_Process -Property ProcessId,ParentProcessId,WorkingSetSize,CreationDate |
  ForEach-Object {
    if ($_.CreationDate) {
      '{0} {1} {2} {3}' -f $_.ProcessId,$_.ParentProcessId,$_.WorkingSetSize,$_.CreationDate.ToUniversalTime().Ticks
    }
  }
`

export function summarizeMemory(pid, listing, platform) {
  const windows = platform === 'win32'
  const processes = new Map()
  for (const line of listing.trim().split(/\r?\n/)) {
    if (!line.trim()) continue
    const fields = line.trim().split(/\s+/)
    if (fields.length !== (windows ? 4 : 3) || !fields.every(value => /^\d+$/.test(value))) {
      throw new Error('Unexpected process memory output')
    }
    const [id, parent, size, created] = fields
    processes.set(Number(id), {
      parent: Number(parent),
      bytes: Number(size) * (windows ? 1 : 1024),
      created: windows ? BigInt(created) : 0n,
      children: [],
    })
  }

  const root = processes.get(pid)
  if (!root?.bytes) throw new Error('No resident memory recorded for the target process')
  for (const entry of processes.values()) {
    const parent = processes.get(entry.parent)
    // Windows retains the original parent PID after exit. It may have been reused.
    if (parent && entry.created >= parent.created) parent.children.push(entry)
  }

  const tree = new Set([root])
  let treeBytes = 0
  for (const entry of tree) {
    treeBytes += entry.bytes
    for (const child of entry.children) tree.add(child)
  }
  return { mainBytes: root.bytes, treeBytes, processCount: tree.size }
}

// Measure a separately launched app. Summed RSS (Windows working set) can count
// shared pages more than once. Helpers owned by the OS, e.g. macOS WebKit XPC
// services, cannot be attributed by ancestry and are intentionally excluded.
export async function sampleMemory(pid) {
  if (!Number.isSafeInteger(pid) || pid <= 0) throw new Error('Expected a positive process ID')
  const windows = process.platform === 'win32'
  const program = windows
    ? join(process.env.SystemRoot, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe')
    : '/bin/ps'
  const args = windows
    ? ['-NoLogo', '-NoProfile', '-NonInteractive', '-Command', windowsQuery]
    : ['-A', '-o', 'pid=', '-o', 'ppid=', '-o', 'rss=']
  const { stdout } = await run(program, args, {
    windowsHide: true,
    timeout: 10_000,
    maxBuffer: 4 * 1024 * 1024,
    env: { ...process.env, LC_ALL: 'C' },
  }).catch(error => {
    throw new Error(`Memory sampling failed on ${process.platform} (${error.signal || error.code})`)
  })
  return summarizeMemory(pid, stdout, process.platform)
}
