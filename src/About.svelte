<script lang="ts">
  import { onMount } from 'svelte'
  import {
    appInfo, cancelAppUpdate, checkAppUpdate, installAppUpdate, openRepository, subscribeAppUpdate,
    type AppInfo, type AppUpdate, type UpdateProgress,
  } from './api'
  import { copy, errorText } from './workspace'
  import { cacheKey, cachedCheck, dailyKey, nextCheck } from './updateNotice'
  import UpdateBanner from './UpdateBanner.svelte'
  import Modal from './Modal.svelte'
  import Icon from './Icon.svelte'

  let {
    platform, dismiss, refresh, open, disabled, running, settingsEdited, composerBusy, tray, review,
    available = $bindable(false), updating = $bindable(false),
  }: {
    platform: string
    tray: boolean
    review: () => void
    dismiss: () => void
    refresh: () => Promise<void>
    open: boolean
    disabled: boolean
    running: boolean
    settingsEdited: boolean
    composerBusy: boolean
    available?: boolean
    updating?: boolean
  } = $props()
  let info = $state.raw<AppInfo>()
  let error = $state('')
  let copied = $state(false)
  const os = $derived(platform === 'macos' ? 'macOS' : platform === 'windows' ? 'Windows' : 'Linux')
  const arch = $derived(info?.arch === 'x86_64' ? 'x64' : info?.arch === 'aarch64' ? 'ARM64' : info?.arch)

  const phases = { download: 'Downloading', verify: 'Verifying update', install: 'Installing update' }
  let daily = $state(localStorage.getItem(dailyKey) !== 'off')
  let latest = $state.raw<AppUpdate | null>(null)
  let checking = $state(false)
  let checked = $state(false)
  let updateError = $state('')
  let progress = $state.raw<UpdateProgress>()
  let cancelling = $state(false)
  let requested = false
  let cancelled = $state(false)
  let installed = $state(false)
  let attempted = 0
  let mounted = false
  let timer: ReturnType<typeof setTimeout>
  const percent = $derived(progress?.phase === 'download' && progress.total > 0
    ? Math.min(100, Math.floor(progress.received * 100 / progress.total))
    : undefined)
  const blocked = $derived(settingsEdited
    ? 'Save or revert your settings before updating LiteAMP.'
    : composerBusy ? 'Finish or stop the Composer operation before updating LiteAMP.'
    : disabled ? 'Wait for the current operation to finish.' : '')

  function restoreCheck() {
    if (!info) return false
    const cache = cachedCheck(localStorage.getItem(cacheKey), info.version)
    if (!cache) return false
    attempted = cache.attempted
    checked = cache.checked
    latest = cache.latest
    available = !!latest
    return true
  }

  // Only one check is needed when the dashboard and Quick controls wake up
  // together. Manual checks always go to GitHub. Installation verifies again.
  async function automaticCheck() {
    const run = async () => {
      if (!mounted || !daily || checking || updating || installed) return
      if (restoreCheck()) schedule()
      else await check(false)
    }
    if (navigator.locks) await navigator.locks.request(cacheKey, run)
    else await run()
  }

  function schedule() {
    clearTimeout(timer)
    if (!mounted || !daily || !info || installed || checking || updating) return
    timer = setTimeout(automaticCheck, Math.max(10_000, nextCheck(attempted, checked)))
  }

  onMount(() => {
    mounted = true
    const sync = (event: StorageEvent) => {
      if (event.key === dailyKey) daily = event.newValue !== 'off'
      else if (event.key === cacheKey && !checking && !updating) restoreCheck()
      else return
      schedule()
    }
    window.addEventListener('storage', sync)
    appInfo().then((result) => {
      if (!mounted) return
      info = result
      restoreCheck()
      schedule()
    }).catch((err) => (error = errorText(err)))
    return () => {
      mounted = false
      clearTimeout(timer)
      window.removeEventListener('storage', sync)
    }
  })

  function toggleDaily() {
    daily = !daily
    localStorage.setItem(dailyKey, daily ? 'on' : 'off')
    schedule()
  }

  async function check(manual = true) {
    if (!info || checking || updating || installed) return
    clearTimeout(timer)
    checking = true
    checked = cancelled = false
    updateError = ''
    attempted = Date.now()
    try {
      latest = await checkAppUpdate()
      available = !!latest
      checked = true
    } catch (err) {
      if (manual) updateError = errorText(err)
      latest = null
      available = false
    } finally {
      checking = false
      try {
        localStorage.setItem(cacheKey, JSON.stringify({ version: info.version, attempted, checked, latest }))
      } catch { /* Storage is optional. */ }
      schedule()
    }
  }

  async function install() {
    if (!latest || checking || updating || installed || blocked) return
    clearTimeout(timer)
    updating = true
    updateError = ''
    progress = undefined
    cancelling = cancelled = false
    let unsubscribe: (() => void) | undefined
    try {
      unsubscribe = await subscribeAppUpdate((event) => (progress = event))
      if (cancelling) {
        cancelled = true
        return
      }
      requested = true
      await installAppUpdate(latest.version)
      installed = true
      available = false
    } catch (err) {
      if (cancelling && /cancelled/i.test(errorText(err))) cancelled = true
      else updateError = errorText(err)
      await refresh()
    } finally {
      unsubscribe?.()
      requested = false
      updating = cancelling = false
      schedule()
    }
  }

  async function cancel() {
    if (!updating || cancelling || progress?.phase === 'install') return
    cancelling = true
    if (!requested) return
    try {
      await cancelAppUpdate()
    } catch (err) {
      updateError = errorText(err)
      cancelling = false
    }
  }

  async function repository(action: 'copy' | 'open') {
    if (!info) return
    error = ''
    try {
      if (action === 'open') await openRepository()
      else {
        await copy(info.repository)
        copied = true
      }
    } catch (err) {
      error = errorText(err)
    }
  }
</script>

{#if latest && daily && !installed}
  {#key latest.version}
    <UpdateBanner offer={latest} {tray} {review} />
  {/key}
{/if}

{#if open}
  <Modal title="About LiteAMP" {dismiss} locked={updating}>
    <div class="about-hero row">
      <img src="/assets/mark.svg" width="48" height="48" alt="" />
      <div class="grow">
        <h3>LiteAMP</h3>
        <div class="meta">
          {#if info}Version {info.version} · {os} {arch}{:else}{os}{/if}
        </div>
      </div>
    </div>
    <p>
      Develop PHP sites locally with Apache, MySQL, MariaDB and PostgreSQL. Services run under your account and
      listen on this computer only.
    </p>
    {#if info}
      <section class="box updates" aria-label="LiteAMP updates">
        <div class="between wrap">
          <div class="grow">
            <h3>App updates</h3>
            <span class="meta">{info.version.includes('-beta.')
              ? 'Betas, release candidates and stable releases'
              : info.version.includes('-rc.') ? 'Release candidates and stable releases' : 'Stable releases'}</span>
          </div>
          {#if !updating && !installed}
            <button class="btn" disabled={checking} onclick={() => check()}>
              <Icon name="refresh-cw" size="sm" />{checking ? 'Checking…' : 'Check for updates'}
            </button>
          {/if}
        </div>
        {#if installed}
          <p role="status">Update started. LiteAMP will reopen after installation.</p>
        {:else if latest}
          <div class="release">
            <div class="between wrap">
              <strong class="break">LiteAMP {latest.version}</strong>
              {#if latest.size > 0}<span class="meta">{(latest.size / 1e6).toFixed(1)} MB</span>{/if}
            </div>
            {#if updating}
              <div class="between">
                <span role="status">
                  {cancelling ? 'Cancelling…' : progress ? phases[progress.phase] : 'Preparing download…'}
                  {#if percent !== undefined && !cancelling} · {percent}%{/if}
                </span>
                {#if progress?.phase !== 'install'}
                  <button class="text-btn" onclick={cancel} disabled={cancelling}>Cancel</button>
                {/if}
              </div>
              <progress max="100" value={percent} aria-label="Update progress"></progress>
            {:else}
              {#if blocked}
                <div class="note" role="status">{blocked}</div>
              {:else}
                <p>
                  {running
                    ? 'After verifying the download, LiteAMP will stop all running services, install the update and restart.'
                    : 'LiteAMP will verify the download, install the update and restart.'}
                  {#if platform === 'linux'}Your system may ask for administrator approval.{/if}
                </p>
              {/if}
              {#if cancelled}<span class="meta" role="status">Download cancelled.</span>{/if}
              <button class="btn primary" disabled={!!blocked || checking} onclick={install}>
                <Icon name="download" size="sm" />{running ? 'Stop services & update' : 'Download & install'}
              </button>
            {/if}
          </div>
        {:else if checked}
          <div class="current row" role="status"><Icon name="circle-check" size="sm" />LiteAMP is up to date.</div>
        {/if}
        {#if updateError}<div class="field-error break" role="alert">{updateError}</div>{/if}
        {#if !updating && !installed}
          <label class="row meta daily">
            <input type="checkbox" checked={daily} onchange={toggleDaily} />
            Check GitHub daily for LiteAMP updates
          </label>
        {/if}
      </section>
      <div class="box">
        <h3>GitHub repository</h3>
        <div class="row">
          <button class="text-btn repo" onclick={() => repository('open')} title="Open on GitHub">
            <span>{info.repository}</span>
            <svg class="icon sm" aria-hidden="true" viewBox="0 0 24 24">
              <path d="M14 4h6v6M20 4l-9 9M10 5H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-4" />
            </svg>
          </button>
          <button
            class="icon-btn"
            onclick={() => repository('copy')}
            title="Copy repository URL"
            aria-label={copied ? 'Repository URL copied' : 'Copy repository URL'}
          >
            <Icon name={copied ? 'check' : 'copy'} size="sm" />
          </button>
        </div>
      </div>
    {/if}
    {#if error}<div role="alert" class="field-error break">{error}</div>{/if}
    <small
      >Built with Rust, Tauri and Svelte. Inter typeface, Lucide icons and Devicon service marks. PHP logo
      by Colin Viebrock, CC BY-SA 4.0.</small
    >
  </Modal>
{/if}

<style>
  .about-hero {
    padding: 18px;
    background: var(--banner);
    border-radius: 12px;
    gap: 14px;
  }
  .about-hero h3 {
    font-size: 1.3rem;
    letter-spacing: -0.04em;
  }
  .about-hero .meta {
    margin-top: 3px;
  }
  .box {
    padding-bottom: 10px;
  }
  .box h3 {
    font-size: 0.84rem;
  }
  .updates,
  .release {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 12px;
    font-size: 0.86rem;
  }
  .updates { padding-bottom: 15px; }
  .updates p { font-size: 0.87rem; }
  .updates .btn {
    min-height: 35px;
    padding: 7px 12px;
    font-size: 0.85rem;
  }
  .daily { cursor: pointer; }
  .current { color: var(--green); }
  .release {
    padding-top: 12px;
    border-top: 1px solid var(--line);
    gap: 8px;
  }
  .release strong {
    color: var(--accent-ink);
    font-weight: 600;
  }
  progress {
    accent-color: var(--accent);
    height: 6px;
    width: 100%;
  }
  .repo {
    min-width: 0;
    margin-right: auto;
    text-align: left;
    font-size: 0.86rem;
    white-space: normal;
    overflow-wrap: anywhere;
  }
  .repo:hover {
    text-decoration: underline;
  }
</style>
