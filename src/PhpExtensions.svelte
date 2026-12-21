<script lang="ts">
  import { untrack } from 'svelte'
  import {
    phpExtensions,
    savePhpExtensions,
    installXdebug,
    type PhpExtensions,
    type PhpRuntime,
    type PhpVersion,
    type Snapshot,
    type XdebugOptions,
  } from './api'
  import { errorText, phpBuild } from './workspace'
  import { extensionChoices, preferredProfile } from './phpProfiles'
  import ExtensionList from './ExtensionList.svelte'
  import Xdebug from './Xdebug.svelte'
  import Icon from './Icon.svelte'

  let {
    snapshot,
    active,
    debug,
    disabled,
    extensionEdits = $bindable(false),
    debugEdits = $bindable(false),
    working = $bindable(false),
    runtimes,
    editProject,
    refresh,
  }: {
    snapshot: Snapshot
    active: boolean
    debug: boolean
    disabled: boolean
    extensionEdits?: boolean
    debugEdits?: boolean
    working?: boolean
    runtimes: () => void
    editProject: () => void
    refresh: () => Promise<void>
  } = $props()

  type Build = {
    runtime: PhpVersion
    saved: PhpExtensions
    enabled: string[]
    options: XdebugOptions
  }
  function runtimeOf({ php, fpm }: PhpVersion): PhpRuntime {
    return { php, fpm }
  }

  function draft(runtime: PhpVersion, saved: PhpExtensions): Build {
    const enabled = saved.extensions.filter((e) => !e.builtIn && e.enabled).map((e) => e.name)
    return { runtime, saved, enabled, options: { ...saved.xdebug } }
  }

  function changedExtensions({ enabled, saved }: Build) {
    return saved.extensions.filter((e) => !e.builtIn && enabled.includes(e.name) !== e.enabled).length
  }

  function changedXdebug({ options, saved }: Build) {
    return JSON.stringify(options) !== JSON.stringify(saved.xdebug)
  }

  function changes(build: Build) {
    return changedExtensions(build) + Number(changedXdebug(build))
  }

  let chosen = $state('')
  let drafts = $state<Record<string, Build>>({})
  let action = $state<'' | 'load' | 'install' | 'save'>('')
  let error = $state('')
  let note = $state('')
  const busy = $derived(disabled || !!action)
  const versions = $derived(snapshot.phpVersions)
  const defaultKey = $derived(phpBuild(snapshot.settings, snapshot)?.profileId)
  const selectedId = $derived(snapshot.selected)
  const pin = $derived(snapshot.projects.find((p) => p.id === selectedId)?.phpRuntime)
  const runtime = $derived(pin ?? snapshot.settings)
  const projectKey = $derived(preferredProfile(runtime, phpBuild(runtime, snapshot), versions))
  // Follow the new project's PHP, keeping pending edits attached to their original builds.
  $effect.pre(() => {
    selectedId
    projectKey
    chosen = ''
  })
  const pending = $derived(Object.keys(drafts).filter((key) => changes(drafts[key])))
  // Keep an edited build reachable even if the user changes the default PHP path.
  const choices = $derived(extensionChoices(versions, pending.map((id) => drafts[id].runtime)))
  const current = $derived(choices.find((v) => v.profileId === (chosen || projectKey)))
  const key = $derived(current?.profileId ?? '')
  const build = $derived(drafts[key])
  const info = $derived(build?.saved)
  const count = $derived(build ? changes(build) : 0)
  const missing = $derived(!versions.some((v) => v.profileId === key))
  const openSites = $derived(info?.runningSites ?? [])
  const portInvalid = $derived(build &&
    (!Number.isInteger(build.options.port) || build.options.port < 1024 || build.options.port > 65535))
  const otherDraft = $derived(pending.find((id) => id !== key))

  $effect(() => {
    extensionEdits = pending.some((id) => changedExtensions(drafts[id]) > 0)
    debugEdits = pending.some((id) => changedXdebug(drafts[id]))
    working = !!action
  })

  function label(version: PhpVersion) {
    const id = version.profileId
    const actual = drafts[id]?.saved.version ?? version.version
    const base = actual === '—' ? 'PHP' : 'PHP ' + actual
    const duplicate = choices.some((v) => v.profileId !== id && v.version === version.version)
    const path = duplicate || actual === '—' ? ' · ' + version.php : ''
    return base + (id === defaultKey ? ' · Default' : '') + path + (pending.includes(id) ? ' · Edited' : '')
  }

  function choose(id: string) {
    chosen = id
    window.scrollTo({ top: 0 })
  }

  // Only inspect PHP when this pane is explicitly opened. Track running sites
  // so the restart notice follows project changes made from the tray.
  const sitesKey = $derived(JSON.stringify([
    snapshot.settings.php, snapshot.settings.fpm,
    snapshot.projects.map((p) => [p.name, p.phpRuntime?.php, p.phpRuntime?.fpm]),
    snapshot.runningProjects.filter((p) => p.web).map((p) => p.id),
  ]))
  $effect(() => {
    // A save also toggles the app's busy state. Reacting to that event
    // would erase validation errors and immediately re-probe PHP.
    if (!active || !key || missing) return
    sitesKey
    untrack(() => { if (!action) void load() })
  })

  function finish(id: string) {
    action = ''
    // The sidebar or tray can switch sites while a PHP operation is in flight.
    if (active && key && key !== id) void load()
  }

  async function rescan() {
    action = 'load'
    try {
      await refresh()
    } finally {
      // A restored build can have the same profile ID as a pending draft.
      finish('')
    }
  }

  async function load() {
    error = note = ''
    if (action || !current || missing) return
    const id = key
    const runtime = current
    action = 'load'
    try {
      const result = await phpExtensions(runtimeOf(runtime))
      const existing = drafts[id]
      if (existing && changes(existing)) {
        existing.saved.sites = result.sites
        existing.saved.runningSites = result.runningSites
        existing.saved.xdebugPath = result.xdebugPath
        existing.saved.xdebugAvailable = result.xdebugAvailable
      } else drafts[id] = draft(runtime, result)
    } catch (err) {
      error = errorText(err)
    } finally {
      finish(id)
    }
  }

  async function install() {
    if (busy || !current || missing || !info?.xdebugAvailable) return
    action = 'install'
    const id = key
    const target = build
    error = note = ''
    try {
      target.saved = await installXdebug(runtimeOf(current))
      target.options.path = null
      target.options.enabled = true
      note = 'Xdebug is installed.'
    } catch (err) {
      error = errorText(err)
    } finally {
      finish(id)
    }
  }

  async function apply() {
    if (busy || !current || !count || portInvalid || missing) return
    error = note = ''
    action = 'save'
    const runtime = current
    const id = key
    try {
      const result = await savePhpExtensions(runtimeOf(runtime), $state.snapshot(build.enabled), $state.snapshot(build.options))
      drafts[id] = draft(runtime, result)
      note = 'Changes applied to PHP ' + result.version + '.'
    } catch (err) {
      error = errorText(err)
    } finally {
      finish(id)
    }
  }

  function revert() {
    if (!current) return
    drafts[key] = draft(current, info)
    if (missing) chosen = ''
    error = note = ''
  }
</script>

{#if !choices.length && !pin}
  <section class="panel blank">
    <Icon name="package" size="lg" />
    <h3>Set up PHP first</h3>
    <p>Install PHP or choose a local build to manage its extensions.</p>
    <button class="btn" onclick={runtimes} {disabled}>Open runtimes</button>
  </section>
{:else}
  <div class="between wrap build-title">
    <h2>{debug ? 'Xdebug' : 'PHP extensions'}</h2>
    <div class="row picker-row">
      <select
        aria-label="PHP version"
        title={current?.php ?? (chosen || runtime.php)}
        value={key}
        onchange={(e) => choose(e.currentTarget.value)}
        disabled={busy || !choices.length}
      >
        {#if !current}
          <option value="" disabled>Choose a PHP build</option>
        {/if}
        {#each choices as item}
          <option value={item.profileId}>{label(item)}</option>
        {/each}
      </select>
      {#if missing}
        <button class="btn" disabled={busy} onclick={rescan}>
          <Icon name="refresh-cw" size="sm" />{action === 'load' ? 'Checking…' : 'Check again'}
        </button>
      {:else}
        <button class="icon-btn" aria-label="Refresh PHP extensions" title="Refresh PHP extensions"
          disabled={busy || !!count} onclick={load}>
          <Icon name="refresh-cw" size="sm" />
        </button>
      {/if}
    </div>
  </div>
  {#if !current}
    <section class="panel blank" role="status">
      <Icon name="circle-alert" size="lg" />
      <h3>{chosen ? 'Selected PHP' : pin ? 'Project PHP' : 'Default PHP'} is unavailable</h3>
      <p class="break">{chosen || [runtime.php, runtime.fpm].filter(Boolean).join(' · ')}</p>
      <p>Restore the missing build or update its path.{choices.length ? ' To edit another build, select it above.' : ''}</p>
      <button class="btn" onclick={pin && !chosen ? editProject : runtimes} disabled={busy}>
        {pin && !chosen ? 'Change project PHP' : 'Open runtimes'}
      </button>
    </section>
  {:else if missing}
    <div class="alert">This build is no longer available. Restore the runtime or revert its pending edits.</div>
  {:else if action === 'load'}
    <div class="panel blank" role="status">Checking PHP extensions…</div>
  {:else if info}
    <div class="scope meta">
      {#if info.sites.length}
        <span class="ell" title={info.sites.join(', ')}>Changes to this build apply to {info.sites.join(', ')}</span>
      {:else}
        <span>No projects use this build yet.</span>
      {/if}
      <span>{openSites.length} running</span>
    </div>
    {#if note}<p class="notice meta" role="status"><Icon name="circle-check" size="sm" />{note}</p>{/if}
    {#key key}
      {#if debug && /^(5\.|7\.[01]\.)/.test(info.version)}
        <section class="panel blank">
          <Icon name="code-xml" size="lg" />
          <h3>Xdebug 3 requires PHP 7.2 or newer</h3>
          <p>Select another PHP version above to set up step debugging.</p>
          <button class="btn" onclick={runtimes} disabled={busy}>Manage PHP versions</button>
        </section>
      {:else if debug}
        <Xdebug {info} bind:options={build.options} {install} installing={action === 'install'}
          disabled={busy} windows={snapshot.platform === 'windows'} {runtimes} {portInvalid} />
      {:else}
        <ExtensionList {info} bind:enabled={build.enabled} disabled={busy} />
      {/if}
    {/key}
  {/if}
  {#if current && error && !count}
    <div role="alert" class="alert break">
      <span class="grow">{error}</span>
      {#if !info}<button class="btn" onclick={load} disabled={busy}>Retry</button>{/if}
    </div>
  {/if}
  {#if count}
    <div class="save-bar">
      <div class="panel">
        {#if error}<p class="field-error break" role="alert">{error}</p>{/if}
        <div class="row wrap">
          <div class="grow">
            <strong>{count} {count === 1 ? 'change' : 'changes'} · PHP {info.version}</strong>
            {#if portInvalid}
              <p class="field-error">Check the IDE port in Xdebug.</p>
            {:else if openSites.length}
              <p class="meta break" title={openSites.join(', ')}>
                Restarts {openSites.length > 2 ? openSites.length + ' sites' : openSites.join(', ')}. Databases stay online.
              </p>
            {:else}
              <p class="meta">Applies the next time you start a site.</p>
            {/if}
          </div>
          <div class="row">
            <button class="btn" disabled={busy} onclick={revert}>Revert</button>
            <button class="btn primary" disabled={busy || portInvalid || missing} onclick={apply}>
              {action === 'save' ? 'Applying…' : openSites.length ? 'Apply & restart' : 'Apply changes'}
            </button>
          </div>
        </div>
      </div>
    </div>
  {:else if otherDraft && action !== 'load'}
    <button class="text-btn review" disabled={busy} onclick={() => choose(otherDraft)}>
      Review unsaved changes for PHP {drafts[otherDraft].saved.version}
      <Icon name="chevron-right" size="sm" />
    </button>
  {/if}
{/if}

<style>
  .build-title { margin-bottom: 8px; }
  .picker-row { max-width: 100%; min-width: 0; gap: 4px; }
  .picker-row select { min-width: 0; max-width: 300px; min-height: 36px; padding-block: 6px; font-size: 0.89rem; font-weight: 540; }
  .picker-row .btn { flex: none; }
  .scope, .notice { display: flex; align-items: center; gap: 8px; margin-bottom: 16px; }
  .scope span + span { white-space: nowrap; }
  .scope span + span::before { content: '·'; margin-right: 8px; }
  .notice { color: var(--green); }
  .save-bar { position: sticky; bottom: 0; padding: 13px 0 9px; background: linear-gradient(transparent, var(--bg) 35%); z-index: 1; }
  .save-bar .panel {
    font-size: 0.89rem;
    padding: 14px 17px;
    border-color: var(--purple-line);
    box-shadow: 0 -2px 18px #1813380d;
  }
  .save-bar .grow { min-width: 195px; }
  .save-bar .row .row { margin-left: auto; }
  .save-bar p[role='alert'] { margin-bottom: 10px; }
  .review { margin-top: 15px; }
</style>
