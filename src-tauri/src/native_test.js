// Injected into the real, bundled dashboard only by the native-test binary.
;(async () => {
  const invoke = window.__TAURI_INTERNALS__.invoke
  const frame = () => new Promise(resolve => requestAnimationFrame(resolve))
  const dashboard = 'main .project-switch[title="Welcome"]:enabled'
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
    await visible(dashboard)
    // Keep the dashboard idle until the external sampler has finished.
    await invoke('native_stage', { stage: 'ready' })
    stage = 'projects'
    open('Projects')
    await visible('.projects button[aria-label="Manage Welcome"]:enabled')
    stage = 'settings'
    open('Settings')
    await visible('.settings-shell button[aria-label="Switch project, currently Welcome"]:enabled')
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
