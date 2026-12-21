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
