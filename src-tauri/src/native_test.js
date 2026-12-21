// Injected into the real, bundled dashboard only by the native-test binary.
;(async () => {
  const probeStartMs = Math.round(performance.now())
  const mark = name => {
    const entry = performance.getEntriesByName('liteamp:' + name)[0]
    return entry ? Math.round(entry.startTime) : null
  }
  const invoke = window.__TAURI_INTERNALS__.invoke
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve))
  const dashboard = 'main .project-switch[title="Welcome"]:enabled'
  const settings = '.settings-shell button[aria-label="Switch project, currently Welcome"]:enabled'
  async function visible(selector) {
    const deadline = performance.now() + 15_000
    while (performance.now() < deadline) {
      await frame()
      if (document.visibilityState === 'visible' && document.querySelector(selector)?.getClientRects().length) {
        await frame()
        if (document.querySelector(selector)?.getClientRects().length) return
      }
    }
    throw new Error('Control did not render')
  }
  function open(name) {
    const buttons = [...document.querySelectorAll('#sidebar .nav-item')]
    buttons.find(button => button.textContent.trim() === name).click()
  }

  let stage = 'dashboard'
  try {
    const openedSettings = location.hash === '#settings'
    if (openedSettings) {
      stage = 'settings'
      await visible(settings)
      open('Overview')
      stage = 'overview'
    }
    await visible(dashboard)
    // Keep the dashboard idle until the external sampler has finished.
    await invoke('native_stage', { stage: 'ready', timing: {
      openedSettings, probeStartMs, probeEndMs: Math.round(performance.now()),
      snapshotRequestMs: mark('snapshot-request'),
      snapshotResponseMs: mark('snapshot-response'),
      dashboardDomMs: mark('dashboard-dom'),
    } })
    stage = 'projects'
    open('Projects')
    await visible('.projects button[aria-label="Manage Welcome"]:enabled')
    stage = 'settings'
    open('Settings')
    await visible(settings)
    stage = 'overview'
    open('Overview')
    await visible(dashboard)
    // Exercise deferred modules after measuring the idle dashboard.
    stage = 'details'
    document.querySelector('main .service-ident').click()
    await visible('dialog[open] .info-row')
    document.querySelector('dialog[open] [aria-label="Close dialog"]').click()
    stage = 'logs'
    open('Logs')
    await visible('main [aria-label="Filter logs"]')
    stage = 'about'
    open('About LiteAMP')
    await visible('dialog[open] .daily')
    document.querySelector('dialog[open] [aria-label="Close dialog"]').click()
    // Model a completed check from the other WebView in this isolated profile.
    // Opening the notice must leave the install decision to the user.
    const key = 'liteamp.updates.last'
    const { version } = await invoke('app_info')
    const newValue = JSON.stringify({
      version, attempted: Date.now(), checked: true, latest: { version: '99.0.0', size: 4200000 },
    })
    localStorage.setItem(key, newValue)
    window.dispatchEvent(new StorageEvent('storage', { key, newValue }))
    await visible('.update-banner button.primary')
    document.querySelector('.update-banner button.primary').click()
    await visible('dialog[open] .release .btn.primary:enabled')
    if (document.querySelector('dialog .release strong').textContent !== 'LiteAMP 99.0.0') throw new Error('Wrong offer')
    document.querySelector('dialog[open] [aria-label="Close dialog"]').click()
    document.querySelector('.update-banner .text-btn').click()
    await frame()
    if (document.querySelector('.update-banner') || !document.querySelector('.update-available')) throw new Error('Reminder failed')
    localStorage.removeItem(key)
    localStorage.removeItem('liteamp.updates.reminder')
    stage = 'settings'
    await invoke('show_dashboard', { page: 'runtimes' })
    await visible('details.paths summary')
    document.querySelector('details.paths summary').click()
    await visible('details.paths #php:enabled')
    const input = document.querySelector('details.paths #php')
    const original = input.value
    input.value = original + '-draft'
    input.dispatchEvent(new Event('input', { bubbles: true }))
    await visible('.settings-shell .marker')
    await invoke('native_stage', { stage: 'quit-edited' })
    await visible('dialog[open] button.danger')
    document.querySelector('dialog[open] [aria-label="Close dialog"]').click()
    if (input.value !== original + '-draft' || !input.isConnected) throw new Error('Draft lost on cancel')
    input.value = original
    input.dispatchEvent(new Event('input', { bubbles: true }))
    await frame()
    stage = 'overview'
    open('Overview')
    await visible(dashboard)
    await invoke('native_stage', { stage: 'passed' })
  } catch {
    await invoke('native_stage', { stage })
  } finally {
    await invoke('quit')
  }
})()
