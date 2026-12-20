import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import test from 'node:test'
import { sampleMemory, summarizeMemory } from './native-memory.mjs'

test('ps RSS is in KiB and only the app and its descendants contribute', () => {
  const listing = `
      13   12   80
      11   10   30
      10    1  140
      14    1  900
      12   10   50
       1    0  700
  `
  for (const platform of ['darwin', 'linux']) {
    assert.deepEqual(summarizeMemory(10, listing, platform), {
      mainBytes: 140 * 1024, treeBytes: 300 * 1024, processCount: 4,
    })
  }
})

test('Windows working sets are bytes and older processes with reused parent IDs are unrelated', () => {
  const listing = [
    '20 1 4294967296 638888888888888002',
    '21 20 2048 638888888888888002',
    '22 21 1024 638888888888888003',
    '23 20 4096 638888888888888001',
    '24 23 8192 638888888888888005',
  ].join('\r\n')
  assert.deepEqual(summarizeMemory(20, listing, 'win32'), {
    mainBytes: 4294967296, treeBytes: 4294970368, processCount: 3,
  })
})

test('invalid input and unavailable memory fail instead of reporting zero', async () => {
  await assert.rejects(sampleMemory(0), /positive process ID/)
  assert.throws(() => summarizeMemory(10, '11 1 900', 'linux'), /No resident memory/)
  assert.throws(() => summarizeMemory(10, '10 1 0', 'darwin'), /No resident memory/)
  assert.throws(() => summarizeMemory(10, '10 1 -', 'linux'), /Unexpected process memory/)
})

test('samples a real process and its child on the host OS', async t => {
  const child = spawn(process.execPath, ['-e', `
    const worker = require('node:child_process').spawn(process.execPath, [
      '-e', 'process.stdin.resume(); console.log("ready")'
    ], { windowsHide: true })
    process.on('disconnect', () => worker.stdin.end())
    worker.stdout.once('data', () => process.send('ready'))
  `], { stdio: ['ignore', 'ignore', 'ignore', 'ipc'], windowsHide: true })
  t.after(() => { if (child.connected) child.disconnect() })
  await once(child, 'message', { signal: AbortSignal.timeout(10_000) })
  const { mainBytes, treeBytes, processCount } = await sampleMemory(child.pid)
  assert.ok(mainBytes > 1024 * 1024)
  assert.ok(treeBytes > mainBytes)
  // Windows may also create child console hosts for these Node processes.
  assert.ok(processCount >= 2)
})
