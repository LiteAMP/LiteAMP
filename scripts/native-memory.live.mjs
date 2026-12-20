import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import test from 'node:test'
import { sampleMemory } from './native-memory.mjs'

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
