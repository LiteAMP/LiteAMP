<script lang="ts">
  import { onMount } from 'svelte'
  import {
    cancelInstall,
    runtimePackages,
    subscribeDownload,
    type DownloadProgress,
    type RuntimePackage,
    type ServiceId,
  } from './api'
  import { errorText, serviceNames } from './workspace'
  import Icon from './Icon.svelte'
  import Badge from './Badge.svelte'

  let {
    running,
    disabled,
    savedPaths,
    changed,
    installing,
    install,
    paths,
    stop,
    platform,
  }: {
    running: boolean
    disabled: boolean
    savedPaths: string
    changed: boolean
    installing?: ServiceId
    install: (id: ServiceId, version?: string) => Promise<void>
    paths: (id?: ServiceId | 'mariadb') => void
    stop: () => void
    platform: string
  } = $props()

  let packages = $state.raw<RuntimePackage[]>([])
  let loading = $state(false)
  let checking = $state(false)
  let feedback = $state('')
  let error = $state('')
  let retryCheck = $state(false)
  let progress = $state.raw<DownloadProgress>()
  let cancelling = $state(false)
  let cancelError = $state('')
  let listenerError = $state('')
  let addingVersion = $state<string>()
  type PhpBuild = NonNullable<RuntimePackage['phpReleases']>[number]
  const legacy = (build: PhpBuild) => /^[57]\./.test(build.version)
  const transfer = $derived(progress?.id === installing ? progress : undefined)
  const phaseLabels = { download: 'Downloading', verify: 'Verifying', extract: 'Extracting' }
  const stage = $derived(cancelling ? 'Cancelling' : transfer ? phaseLabels[transfer.phase] : 'Preparing')
  const failures = $derived(packages.filter((pkg) => pkg.checkError))
  const runtimeName = (pkg: RuntimePackage) => pkg.mariadb ? 'MariaDB' : serviceNames[pkg.id]
  const manual = $derived(
    platform !== 'windows' || (packages.length > 0 && packages.every((pkg) => pkg.status === 'manual')),
  )

  const decimal = new Intl.NumberFormat('en', { maximumFractionDigits: 1 })
  function size(bytes: number) {
    if (bytes < 1000) return bytes + ' B'
    if (bytes < 1e6) return decimal.format(bytes / 1000) + ' kB'
    return decimal.format(bytes / 1e6) + ' MB'
  }

  // Only saved paths affect the cards. An install can also add a side-by-side
  // build without changing the default, so refresh once it finishes as well.
  $effect(() => {
    savedPaths
    if (!installing) void load()
  })

  let request = 0
  async function load(check = false) {
    const id = ++request
    loading = true
    checking = check
    retryCheck = check
    feedback = error = ''
    try {
      const result = await runtimePackages(check)
      if (id !== request) return
      packages = result
      if (check && !failures.length) {
        const current =
          packages.some((pkg) => !!pkg.installed) &&
          packages.filter((pkg) => pkg.installed).every(
            (pkg) => pkg.status === 'installed' && pkg.version && pkg.version === pkg.installed,
          )
        const updates = packages.filter((pkg) => pkg.status === 'update').length
        feedback = current
          ? 'All installed runtimes are up to date.'
          : updates
            ? updates === 1
              ? '1 update available.'
              : updates + ' updates available.'
            : 'Update check complete.'
      }
    } catch (err) {
      if (id !== request) return
      if (!check) packages = []
      error =
        (check ? 'Could not check for updates. ' : 'Could not load the runtime list. ') + errorText(err)
    } finally {
      if (id === request) loading = checking = false
    }
  }

  let mounted = false
  onMount(() => {
    mounted = true
    const subscription = subscribeDownload((event) => {
      if (mounted && event.id === installing) progress = event
    }).catch((err) => {
      listenerError = 'Live progress unavailable. ' + errorText(err)
    })
    return () => {
      mounted = false
      subscription.then((unlisten) => unlisten?.())
    }
  })

  async function cancel() {
    if (!installing || cancelling) return
    cancelling = true
    cancelError = ''
    try {
      await cancelInstall()
    } catch (err) {
      cancelling = false
      cancelError = 'Could not cancel the installation. ' + errorText(err)
    }
  }

  async function download(id: ServiceId, version?: string) {
    feedback = error = cancelError = ''
    cancelling = false
    progress = undefined
    addingVersion = version
    try {
      await install(id, version)
    } finally {
      addingVersion = undefined
    }
  }
</script>

{#snippet versionChoice(build: PhpBuild, defaultVersion: string | null)}
  {@const adding = installing === 'php' && addingVersion === build.version}
  <div class="between version-choice">
    <div>
      <div class="row wrap">
        <strong>PHP {build.version}</strong>
        {#if !build.installed}<span class="meta">{size(build.size)}</span>{/if}
      </div>
      {#if build.version.startsWith('5.6.')}
        <small>Requires the Microsoft Visual C++ 2012 Update 4 Redistributable (x64).</small>
      {/if}
    </div>
    {#if build.installed}
      <Badge tone="on" label={build.version === defaultVersion ? 'Default' : 'Installed'} />
    {:else}
      <button
        class="btn"
        disabled={disabled || changed || loading || !!addingVersion}
        aria-label="Install PHP {build.version} for projects"
        onclick={() => download('php', build.version)}
      >
        <Icon name={adding ? 'clock' : 'download'} size="sm" />
        {adding ? 'Installing…' : 'Install'}
      </button>
    {/if}
  </div>
{/snippet}

<div class="section-title">
  <h2>Workspace runtimes</h2>
  <button class="btn" onclick={() => load(true)} disabled={disabled || loading}>
    <Icon name="refresh-cw" size="sm" />{checking ? 'Checking…' : 'Check for updates'}
  </button>
</div>
<section class="panel packages" aria-label="Runtime updates">
  <div class="item">
    {#if manual}
      <div class="grow">
        <h3>Manual setup</h3>
        <p class="meta">
          {#if platform === 'macos'}
            Install Apache and PHP with Homebrew or your preferred package manager.
          {:else if platform === 'linux'}
            Use your distribution’s package manager to install Apache, PHP CLI and PHP-FPM.
          {:else}
            Install Apache and a matching thread-safe PHP build for your system.
          {/if}
          Add databases as needed, then select the executables below.
        </p>
      </div>
    {:else}
      <p class="meta grow">
        Set up Apache and PHP to run a site. Add databases as needed. Downloads start only when you choose
        Install or Update.
      </p>
    {/if}
    <button class="text-btn" onclick={() => paths()}>{manual ? 'Choose paths' : 'Use local files'}</button>
  </div>
  {#if running}
    <div class="item warning">
      <p class="grow">
        Stop all services to change default runtimes.
        {#if !manual}You can still add a version under PHP versions.{/if}
      </p>
      <button class="btn" onclick={stop} {disabled}><Icon name="square" size="sm" />Stop all</button>
    </div>
  {:else if changed && !manual}
    <div class="item warning">
      <p>Save or revert your settings changes before installing a runtime.</p>
    </div>
  {/if}
  {#if error}
    <div class="item">
      <div role="alert" class="field-error break grow">
        {error}
        {#if retryCheck && packages.length}Showing the last saved versions.{/if}
      </div>
      <button class="btn" onclick={() => load(retryCheck)} disabled={disabled || loading}>Retry</button>
    </div>
  {:else if failures.length && !loading}
    <div role="alert" class="item warning">
      <p class="grow">
        Could not check {new Intl.ListFormat('en').format(failures.map(runtimeName))}.
        Showing the last saved versions. Review the details below before retrying.
      </p>
      <button class="btn" onclick={() => load(true)} {disabled}>Retry</button>
    </div>
  {/if}
  {#if installing}
    {@const label = addingVersion === 'mariadb' ? stage + ' MariaDB' : [stage, serviceNames[installing], addingVersion].filter(Boolean).join(' ')}
    <div class="progress row">
      <div class="grow">
        <div class="between">
          <span role="status">{label}…</span>
          {#if transfer?.phase === 'download' && !cancelling}
            <span class="bytes">
              {size(transfer.received)}
              {#if transfer.total > 0}
                of {size(transfer.total)} · {Math.min(
                  100,
                  Math.floor((100 * transfer.received) / transfer.total),
                )}%
              {/if}
            </span>
          {/if}
        </div>
        {#if transfer?.phase === 'download' && transfer.total > 0 && !cancelling}
          <progress aria-label={label} value={transfer.received} max={transfer.total}></progress>
        {:else}
          <progress aria-label={label}></progress>
        {/if}
        {#if cancelError || listenerError}
          <p class="field-error break" role="alert">{cancelError || listenerError}</p>
        {/if}
      </div>
      <button class="btn" disabled={cancelling} onclick={cancel}
        >{cancelling ? 'Cancelling…' : 'Cancel'}</button
      >
    </div>
  {:else}
    <div role="status">
      {#if checking}
        <div class="progress">
          <span>Checking runtime providers for updates…</span>
          <progress aria-label="Checking for updates"></progress>
        </div>
      {:else if loading && !packages.length}
        <p class="feedback">Loading runtimes…</p>
      {:else if !packages.length && !error}
        <p class="feedback">Check for updates to find available runtime versions.</p>
      {:else if feedback}
        <p class="feedback">{feedback}</p>
      {/if}
    </div>
  {/if}
  {#each packages as pkg (pkg.mariadb ? 'mariadb' : pkg.id)}
    {@const name = runtimeName(pkg)}
    {@const active = installing === pkg.id && (pkg.mariadb ? addingVersion === 'mariadb' : !addingVersion)}
    {@const update = pkg.status === 'update'}
    {@const ready = pkg.phpReleases?.some((build) => build.version === pkg.version && build.installed)}
    {@const action = ready ? 'Set default' : update ? 'Update' : 'Install'}
    <div class="item runtime-item">
      <span class="service-logo {pkg.mariadb ? 'mariadb' : pkg.id}">
        {#if pkg.mariadb}<Icon name="database" />{:else}<img src="/assets/{pkg.id}.svg" alt="" />{/if}
      </span>
      <div class="grow">
        <div class="row wrap">
          <h3>{pkg.id === 'php' && !manual ? 'Default PHP' : name}</h3>
          {#if active}
            <Badge tone="busy" label="Installing" />
          {:else if pkg.status === 'installed'}
            <Badge tone="on" label="Installed" />
          {:else if pkg.status === 'migration'}
            <Badge tone="warn" label="Migration required" />
          {:else if pkg.checkError}
            <Badge tone="warn" label="Check failed" />
          {:else if update && !manual}
            <Badge label="Update available" />
          {:else if pkg.status === 'manual' || manual}
            <Badge label={pkg.installed ? 'Local installation' : 'Manual setup'} />
          {/if}
        </div>
        {#if pkg.installed || pkg.version}
          <p class="version meta break">
            {#if pkg.installed}{pkg.installed}{/if}
            {#if pkg.version && (!pkg.installed || (pkg.version !== pkg.installed && pkg.status !== 'installed'))}
              {pkg.installed ? ' → ' : ''}{pkg.version}
            {/if}
            {#if !manual && !ready && pkg.size && (update || pkg.status === 'available')}
              · {size(pkg.size)}{/if}
          </p>
        {/if}
        {#if pkg.note}<p class="meta break">{pkg.note}</p>{/if}
        {#if pkg.mariadb && !manual && !pkg.note}
          <p class="meta">Choose MySQL or MariaDB when setting up a project. Existing databases stay on their original engine.</p>
        {/if}
        {#if pkg.id === 'php' && manual}
          <p class="meta break">
            Install additional PHP versions locally{platform === 'windows' ? '' : ' with matching PHP-FPM builds'}.
            Select a version in Project settings.
          </p>
        {/if}
        {#if pkg.checkError}
          <details class="meta break">
            <summary>Update check details</summary>
            <p>{pkg.checkError}</p>
          </details>
        {/if}
      </div>
      {#if !manual && (update || pkg.status === 'available')}
        <button
          class="btn"
          class:primary={update || pkg.id === 'apache' || pkg.id === 'php'}
          aria-label="{action} {name}"
          disabled={disabled || running || changed || loading}
          onclick={() => download(pkg.id, pkg.mariadb ? 'mariadb' : undefined)}
        >
          <Icon name={active ? 'clock' : ready ? 'circle-check' : 'download'} size="sm" />
          {active ? 'Installing…' : action}
        </button>
      {:else if pkg.status === 'manual' || manual}
        <button class="btn" onclick={() => paths(pkg.mariadb ? 'mariadb' : pkg.id)} aria-label="Set {name} path">Set path</button>
      {:else if pkg.status === 'installed'}
        <span class="installed"><Icon name="circle-check" size="lg" /></span>
      {/if}
    </div>
    {#if !manual && pkg.phpReleases?.length}
      <details class="php-versions">
        <summary>PHP versions</summary>
        <p class="meta">
          Install another version and choose it in Project settings. Your workspace default stays the same.
        </p>
        {#each pkg.phpReleases.filter((item) => !legacy(item)) as build (build.version)}
          {@render versionChoice(build, pkg.installed)}
        {/each}
        {#if pkg.phpReleases.some(legacy)}
          <details class="legacy">
            <summary>Legacy PHP <span class="meta">7.x · 5.6</span></summary>
            <p class="warning row">
              <Icon name="triangle-alert" size="sm" />
              These versions no longer receive security fixes. Use only with trusted local sites.
            </p>
            <p class="meta">For an existing Joomla 3.10 site, try PHP 7.4 first.</p>
            {#each pkg.phpReleases.filter(legacy) as build (build.version)}
              {@render versionChoice(build, pkg.installed)}
            {/each}
          </details>
        {/if}
      </details>
    {/if}
  {/each}
</section>

<style>
  .packages .item {
    padding-block: 15px;
  }
  .packages .meta {
    margin-top: 0;
  }
  .packages .runtime-item {
    border-top: 1px solid var(--line);
  }
  .runtime-item p {
    margin-top: 3px;
    white-space: pre-line;
    user-select: text;
  }
  .runtime-item .version {
    font-variant-numeric: tabular-nums;
  }
  .runtime-item .btn {
    min-width: 101px;
  }
  .warning {
    font-size: 0.86rem;
    color: var(--orange);
    background: var(--orange-bg);
  }
  .progress {
    gap: 16px;
    font-size: 0.84rem;
    color: var(--accent-ink);
    padding: 12px 22px;
    background: var(--banner);
  }
  .progress .between {
    flex-wrap: wrap;
  }
  .progress .bytes {
    font-variant-numeric: tabular-nums;
  }
  progress {
    display: block;
    margin-top: 7px;
    width: 100%;
    height: 6px;
    accent-color: var(--accent);
  }
  summary {
    cursor: pointer;
    font-weight: 530;
    color: var(--orange);
  }
  .php-versions {
    padding: 0 22px 15px 70px;
  }
  .php-versions summary {
    color: var(--accent-ink);
    font-size: 0.87rem;
    width: fit-content;
  }
  .php-versions p {
    margin: 8px 0 10px;
  }
  .version-choice {
    border-top: 1px solid var(--line);
    min-height: 46px;
    gap: 12px;
    font-size: 0.87rem;
    font-variant-numeric: tabular-nums;
  }
  .legacy {
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }
  .legacy summary .meta {
    margin-left: 6px;
    font-weight: 450;
  }
  .legacy .warning {
    padding: 10px 12px;
    border-radius: 9px;
  }
  .legacy .version-choice:last-child {
    padding-top: 9px;
  }
  .version-choice strong {
    font-weight: 570;
  }
  .version-choice .btn {
    min-height: 31px;
    padding: 0 10px;
    font-size: 0.82rem;
  }
  @media (max-width: 760px) {
    .php-versions {
      padding-left: 22px;
    }
  }
  .feedback {
    font-size: 0.86rem;
    padding: 0 22px 15px;
    color: var(--accent-ink);
  }
  .installed {
    color: var(--green);
    display: flex;
    justify-content: center;
    width: 101px;
  }
</style>
