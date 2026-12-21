<script lang="ts">
  import { tick, untrack } from 'svelte'
  import {
    chooseBinary,
    runtimeDefaults,
    setStartup,
    startupEnabled,
    type LaunchPreferences,
    type Project,
    type Settings,
    type ServiceId,
    type SettingsSection,
    type Snapshot,
  } from './api'
  import { errorText, projectRuntimeSummary, serviceName, settingsNames, type Theme } from './workspace'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import LocalWeb from './LocalWeb.svelte'
  import RuntimeUpdates from './RuntimeUpdates.svelte'
  import ServiceOptions, { serviceChanged, serviceIssue, resetOptions } from './ServiceOptions.svelte'

  let {
    settings,
    snapshot,
    phpTab = $bindable(),
    project,
    trayAvailable,
    launch,
    saveLaunch,
    switchProject,
    editServices,
    platform,
    disabled,
    running,
    save,
    installing,
    install,
    stop,
    section = $bindable(),
    hasEdits = $bindable(false),
    reviewWeb,
    refresh,
    notify,
    theme,
    setTheme,
    managePins,
    composer,
    about,
  }: {
    settings: Settings
    snapshot: Snapshot
    phpTab: 'settings' | 'extensions' | 'xdebug'
    project: Project
    trayAvailable: boolean
    launch: LaunchPreferences
    saveLaunch: (next: LaunchPreferences) => Promise<void>
    switchProject: () => void
    editServices: (id?: 'mysql' | 'postgresql') => void
    platform: string
    disabled: boolean
    running: boolean
    save: (draft: Settings) => void
    installing?: ServiceId
    install: (id: ServiceId, version?: string) => Promise<void>
    stop: () => void
    section: SettingsSection
    hasEdits?: boolean
    reviewWeb: boolean
    refresh: () => Promise<void>
    notify: (message: string) => void
    theme: Theme
    setTheme: (value: Theme) => void
    managePins: () => void
    composer: () => void
    about: () => void
  } = $props()

  const services = ['apache', 'php', 'mysql', 'postgresql'] as const
  const phpTabs = [
    ['settings', 'Settings'],
    ['extensions', 'Extensions'],
    ['xdebug', 'Xdebug'],
  ] as const
  const showBuild = $derived(section === 'php' && phpTab !== 'settings')
  let extensionModule = $state.raw<Promise<typeof import('./PhpExtensions.svelte')>>()
  $effect(() => {
    if (showBuild) extensionModule ??= import('./PhpExtensions.svelte')
  })
  let extensionEdits = $state(false)
  let debugEdits = $state(false)
  const buildEdited = $derived(extensionEdits || debugEdits)
  let buildBusy = $state(false)
  const categories = [
    ['general', 'General', 'sliders-horizontal'],
    ['runtimes', 'Runtimes', 'package'],
    ['web', 'Domains & HTTPS', 'globe'],
  ] as const
  const themes = [
    ['system', 'System', 'monitor'],
    ['light', 'Light', 'sun'],
    ['dark', 'Dark', 'moon'],
  ] as const
  const fields = [
    ['httpd', 'Apache', 'httpd.exe', 'httpd or apache2'],
    ['php', 'PHP CLI', 'php.exe', 'php'],
    ['fpm', 'PHP-FPM', '', 'php-fpm'],
    ['mysqld', 'MySQL', 'mysqld.exe', 'mysqld'],
    ['mariadbd', 'MariaDB', 'mariadbd.exe', 'mariadbd'],
    ['postgres', 'PostgreSQL', 'postgres.exe', 'postgres'],
  ] as const
  type PathKey = (typeof fields)[number][0]
  type ChangeSection = ServiceId | 'runtimes'

  let draft = $state(untrack(() => $state.snapshot(settings)))
  let advanced = $state<HTMLDetailsElement>()
  let pathError = $state('')
  let choosing = $state(false)
  let resetting = $state(false)
  let resetError = $state('')
  let resetLabel = $state('')
  let startup = $state<boolean>()
  let startupBusy = $state(false)
  let startupError = $state('')
  let savingLaunch = $state<keyof LaunchPreferences>()
  let preferenceErrors = $state<Partial<Record<keyof LaunchPreferences, string>>>({})
  const projectServices = $derived(
    [
      'Apache + PHP',
      project.mysql && serviceName('mysql', project),
      project.postgresql && 'PostgreSQL',
      project.mail && 'Mail tester',
    ]
      .filter(Boolean)
      .join(' · '),
  )
  const trayName = $derived(platform === 'macos' ? 'menu bar' : 'system tray')
  const windows = $derived(platform === 'windows')
  const visibleFields = $derived(fields.filter(([key]) => key !== 'fpm' || !windows))
  const savedPaths = $derived(JSON.stringify(visibleFields.map(([key]) => settings[key])))
  const pathsChanged = $derived(visibleFields.some(([key]) => settings[key] !== draft[key]))
  const dirty = $derived<ChangeSection[]>([
    ...(pathsChanged ? ['runtimes' as const] : []),
    ...services.filter((id) => serviceChanged(settings, draft, id)),
  ])
  const changed = $derived(dirty.length > 0)
  $effect(() => {
    hasEdits = changed || buildEdited
  })
  const busy = $derived(disabled || resetting || choosing || buildBusy)
  const projectBusy = $derived(busy || startupBusy || !!savingLaunch)
  const runtimeSummary = $derived(projectRuntimeSummary(project, snapshot))
  // Keep the independent extension drafts mounted through a workspace save.
  const savedSettings = $derived(JSON.stringify(settings))
  $effect(() => {
    savedSettings
    untrack(revert)
  })
  const badField = $derived.by(() => {
    const invalid = visibleFields.find(([key]) => invalidPath(draft[key]))
    if (invalid) return { section: 'runtimes' as const, target: invalid[0], label: invalid[1] + ' path' }
    for (const id of services) {
      const field = serviceIssue(draft, id)
      if (field)
        return {
          section: id,
          target: 'setting-' + id + '-' + field.key,
          label: settingsNames[id] + ' · ' + field.label,
        }
    }
  })

  function invalidPath(path: string) {
    if (!path) return false
    if (/\p{Cc}/u.test(path)) return true
    return windows ? !/^(?:[a-z]:[\\/]|\\\\)/i.test(path) : !path.startsWith('/')
  }

  function navigate(to: SettingsSection) {
    section = to
    resetError = resetLabel = ''
    window.scrollTo({ top: 0 })
  }

  function paths(id: ServiceId | 'mariadb' = 'apache') {
    const field = { apache: 'httpd', php: 'php', mysql: 'mysqld', mariadb: 'mariadbd', postgresql: 'postgres' }[id]
    if (!advanced) return
    advanced.open = true
    advanced.scrollIntoView({ block: 'start' })
    document.getElementById(field)?.focus()
  }

  async function browse(key: PathKey) {
    choosing = true
    try {
      pathError = ''
      const file = await chooseBinary()
      if (file) draft[key] = file
    } catch (err) {
      pathError = errorText(err)
    } finally {
      choosing = false
    }
  }

  async function updateStartup(next?: boolean) {
    if (startupBusy) return
    startupBusy = true
    startupError = ''
    try {
      startup = next === undefined ? await startupEnabled() : await setStartup(next)
    } catch (err) {
      startupError = errorText(err)
    } finally {
      startupBusy = false
    }
  }

  async function toggleLaunch(key: keyof LaunchPreferences) {
    if (disabled || savingLaunch) return
    savingLaunch = key
    delete preferenceErrors[key]
    try {
      await saveLaunch({ ...launch, [key]: !launch[key] })
    } catch (err) {
      preferenceErrors[key] = 'Could not save this preference. ' + errorText(err)
    } finally {
      savingLaunch = undefined
    }
  }

  $effect(() => {
    if (section === 'general') untrack(() => void updateStartup())
  })

  async function reset(id: ServiceId) {
    if (busy) return
    resetting = true
    resetError = resetLabel = ''
    try {
      resetOptions(draft, id, await runtimeDefaults())
      resetLabel = serviceChanged(settings, draft, id)
        ? settingsNames[id] + ' defaults ready to save.'
        : settingsNames[id] + ' defaults are already in use.'
    } catch (err) {
      resetError = errorText(err)
    } finally {
      resetting = false
    }
  }

  function revert() {
    draft = $state.snapshot(settings)
    pathError = resetError = resetLabel = ''
  }

  async function focusInvalid() {
    if (!badField) return
    const { section: to, target } = badField
    section = to
    if (to === 'php') phpTab = 'settings'
    await tick()
    if (to === 'runtimes' && advanced) advanced.open = true
    const field = document.getElementById(target)
    field?.scrollIntoView({ block: 'center' })
    field?.focus()
  }

  function persist() {
    if (!busy && !running && changed && !badField) save($state.snapshot(draft))
  }
</script>

{#snippet preferenceError(key: keyof LaunchPreferences)}
  {#if preferenceErrors[key]}
    <div class="field-error break" role="alert">{preferenceErrors[key]}</div>
  {/if}
{/snippet}

{#snippet preferenceSwitch(key: keyof LaunchPreferences)}
  <div class="row">
    <span role="status" class="meta">
      {savingLaunch === key ? 'Saving…' : launch[key] ? 'On' : 'Off'}
    </span>
    <button
      class="toggle"
      role="switch"
      aria-labelledby="{key}-label"
      aria-describedby="{key}-help"
      aria-checked={launch[key]}
      disabled={disabled ||
        !!savingLaunch ||
        ((key === 'startInTray' || key === 'closeToTray') && !trayAvailable && !launch[key])}
      onclick={() => toggleLaunch(key)}
    ></button>
  </div>
{/snippet}

{#snippet marker(id: SettingsSection)}
  {#if dirty.some((s) => s === id) || (id === 'php' && buildEdited)}
    <span
      class="marker"
      class:invalid={badField?.section === id}
      role="img"
      aria-label={badField?.section === id ? 'Check settings' : 'Unsaved changes'}
    ></span>
  {/if}
{/snippet}

<div class="settings-shell">
  <div class="project-context row">
    <span class="meta context-label">Active project</span>
    <button
      class="switch"
      aria-label="Switch project, currently {project.name}"
      aria-haspopup="dialog"
      title="Switch project · {project.name}"
      onclick={switchProject}
      disabled={projectBusy}
    >
      <Avatar {project} /><span class="ell">{project.name}</span><Icon name="chevron-down" size="sm" />
    </button>
    <span class="meta ell summary" title={runtimeSummary}>{runtimeSummary}</span>
    <button class="btn edit" onclick={() => editServices()} disabled={projectBusy}>
      <Icon name="pencil" size="sm" />Edit project
    </button>
  </div>
  <div class="navigation">
    <div class="sections" role="group" aria-label="Settings sections">
      <div class="category">
        {#each categories as [id, name, icon]}
          <button aria-pressed={section === id} onclick={() => navigate(id)} disabled={busy || startupBusy}>
            <Icon name={icon} size="sm" />{name}
            {@render marker(id)}
          </button>
        {/each}
      </div>
      <div class="engines">
        {#each services as id}
          <button aria-pressed={section === id} onclick={() => navigate(id)} disabled={busy || startupBusy}>
            {#if id === 'mysql'}
              <Icon name="database" size="sm" />
            {:else}
              <img class={id} src="/assets/{id}.svg" alt="" />
            {/if}
            {settingsNames[id]}
            {@render marker(id)}
          </button>
        {/each}
      </div>
    </div>
  </div>

  <div class="settings-body">
    {#if section === 'php'}
      <div class="tabs php-tabs" role="group" aria-label="PHP options">
        {#each phpTabs as [id, label]}
          <button aria-pressed={phpTab === id} onclick={() => (phpTab = id)} disabled={busy}>
            {label}
            {#if id === 'settings' ? dirty.includes('php') : id === 'extensions' ? extensionEdits : debugEdits}
              <span class="marker" aria-hidden="true" title="Unsaved changes"></span>
            {/if}
          </button>
        {/each}
      </div>
    {/if}
    {#if section === 'general'}
      <div class="section-title"><h2>App preferences</h2></div>
      <section class="panel general" aria-label="General settings">
        <div class="item">
          <span class="avatar"><Icon name="palette" /></span>
          <div class="grow">
            <h3>Appearance</h3>
            <p class="meta">Use your system theme or choose a look.</p>
          </div>
          <div class="tabs" role="group" aria-label="Appearance">
            {#each themes as [id, label, icon]}
              <button aria-pressed={theme === id} onclick={() => setTheme(id)}>
                <Icon name={icon} size="sm" />{label}
              </button>
            {/each}
          </div>
        </div>
        <div class="item">
          <span class="avatar"><Icon name="pin" /></span>
          <div class="grow">
            <h3>Pinned projects</h3>
            <p class="meta">Choose which projects appear in your sidebar.</p>
          </div>
          <button class="btn" onclick={managePins} {disabled}>Manage</button>
        </div>
      </section>
      <div class="section-title">
        <h2>Startup</h2>
        <span class="meta">Saves automatically · Applies on next launch</span>
      </div>
      <section class="panel general startup preferences" aria-label="Startup">
        <div class="item">
          <span class="avatar"><Icon name="power" /></span>
          <div class="grow">
            <h3 id="launch-label">Open LiteAMP when I sign in</h3>
            <p id="launch-help" class="meta">
              The options below apply whether you open LiteAMP yourself or at sign-in.
            </p>
          </div>
          <div class="row">
            <span role="status" class="meta">
              {startupBusy
                ? startup === undefined
                  ? 'Checking…'
                  : 'Saving…'
                : startup === undefined
                  ? 'Unavailable'
                  : startup
                    ? 'On'
                    : 'Off'}
            </span>
            <button
              class="toggle"
              role="switch"
              aria-labelledby="launch-label"
              aria-describedby="launch-help"
              aria-checked={startup === true}
              disabled={disabled || startupBusy || startup === undefined}
              onclick={() => updateStartup(!startup)}
            ></button>
          </div>
        </div>
        {#if startupError}
          <div class="item">
            <div class="grow field-error break" role="alert">{startupError}</div>
            <button class="btn" onclick={() => updateStartup()} disabled={startupBusy}>Recheck</button>
          </div>
        {/if}
        <div class="item">
          <span class="avatar"><Icon name="play" /></span>
          <div class="grow">
            <h3 id="startServices-label">Start project services</h3>
            <p id="startServices-help" class="meta break">
              Start services for the last selected project when LiteAMP opens.
              {#if launch.startServices}
                <br /><strong>{project.name}</strong> · {projectServices}
              {/if}
            </p>
            {@render preferenceError('startServices')}
          </div>
          {@render preferenceSwitch('startServices')}
        </div>
        <div class="item">
          <span class="avatar"><Icon name="shrink" /></span>
          <div class="grow">
            <h3 id="startInTray-label">Start in the {trayName}</h3>
            <p id="startInTray-help" class="meta">
              {#if trayAvailable}
                Save memory by loading the dashboard only when you open it.
              {:else}
                The {trayName} is unavailable. LiteAMP will open the dashboard.
              {/if}
            </p>
            {@render preferenceError('startInTray')}
          </div>
          {@render preferenceSwitch('startInTray')}
        </div>
      </section>
      <div class="section-title">
        <h2>Window behavior</h2>
        <span class="meta">Applies immediately</span>
      </div>
      <section class="panel general preferences" aria-label="Window behavior">
        <div class="item">
          <span class="avatar"><Icon name="app-window" /></span>
          <div class="grow">
            <h3 id="closeToTray-label">Close to the {trayName}</h3>
            <p id="closeToTray-help" class="meta">
              {#if trayAvailable}
                Closing the dashboard hides it without asking. Services keep running. Use the {trayName} icon
                to reopen LiteAMP.
              {:else}
                The {trayName} is unavailable. LiteAMP will use its usual close behavior.
              {/if}
            </p>
            {@render preferenceError('closeToTray')}
          </div>
          {@render preferenceSwitch('closeToTray')}
        </div>
      </section>
      <section class="panel general about" aria-label="About this app">
        <div class="item">
          <img src="/assets/mark.svg" alt="" width="37" height="37" />
          <div class="grow">
            <h3>About LiteAMP</h3>
              <p class="meta">Check for app updates, view credits and open the GitHub repository.</p>
          </div>
          <button class="btn" onclick={about}>View details<Icon name="chevron-right" size="sm" /></button>
        </div>
      </section>
    {:else if section === 'runtimes'}
      <RuntimeUpdates
        disabled={busy}
        {savedPaths}
        {running}
        {changed}
        {installing}
        {install}
        {stop}
        {paths}
        {platform}
      />
      <div class="panel item composer">
        <span class="avatar"><Icon name="package" /></span>
        <div class="grow">
          <h3>Composer</h3>
          <p class="meta">Install or update Composer and manage PHP dependencies for each project.</p>
        </div>
        <button class="btn" onclick={composer}>Open Composer<Icon name="chevron-right" size="sm" /></button>
      </div>
      <details class="panel paths" bind:this={advanced} open={pathsChanged}>
        <summary>Executable paths</summary>
        <div class="runtime stack">
          <p class="meta">
            Select trusted executables installed on this computer. LiteAMP keeps its configuration and
            database files separate. PHP paths here set the default for projects without a pinned version.
            {windows
              ? 'Use a thread-safe PHP build that matches Apache.'
              : 'Use matching versions of PHP CLI and PHP-FPM.'}
          </p>
          {#each visibleFields as [key, name, win, unix]}
            {@const invalid = invalidPath(draft[key])}
            <div class="runtime-row">
              <label for={key}>{name}</label>
              <input
                id={key}
                type="text"
                bind:value={draft[key]}
                placeholder={windows ? win : unix}
                spellcheck="false"
                disabled={busy}
                aria-invalid={invalid}
                aria-describedby={invalid ? key + '-error' : undefined}
              />
              <button
                class="btn"
                type="button"
                onclick={() => browse(key)}
                aria-label="Browse for {name}"
                disabled={busy}
              >
                <Icon name="folder-open" size="sm" />Browse
              </button>
              {#if invalid}
                <div id={key + '-error'} class="field-error">
                  Enter an absolute path or clear the field.
                </div>
              {/if}
            </div>
          {/each}
          {#if pathError}<div class="field-error break" role="alert">{pathError}</div>{/if}
        </div>
      </details>
    {:else if section === 'web'}
      {#key JSON.stringify([project.id, project.host, project.https, reviewWeb])}
        <LocalWeb
          {project}
          {disabled}
          setup={snapshot.webSetup}
          review={reviewWeb}
          edit={() => editServices()}
          {refresh}
          {notify}
        />
      {/key}
    {:else if !showBuild}
      {@const id = section}
      {#if running}
        <div class="alert running">
          <Icon name="circle-alert" />
          <p class="grow">Stop all projects before saving workspace settings.</p>
          <button class="btn" onclick={stop} disabled={busy}
            ><Icon name="square" size="sm" />Stop all</button
          >
        </div>
      {/if}
      {#if resetError}<p role="alert" class="field-error break feedback">{resetError}</p>{/if}
      {#if resetLabel}<p role="status" class="meta feedback">{resetLabel}</p>{/if}
      {#key id + project.id}
        <ServiceOptions
          {id}
          {project}
          editPort={editServices}
          bind:draft
          {settings}
          disabled={busy}
          reset={() => reset(id)}
          web={() => navigate('web')}
          edited={() => (resetLabel = '')}
        />
      {/key}
    {/if}
    {#if extensionModule}
      <div hidden={!showBuild}>
        {#await extensionModule}
          <p class="meta" role="status">Loading PHP controls…</p>
        {:then { default: PhpExtensions }}
          <PhpExtensions
            {snapshot}
            active={showBuild}
            debug={phpTab === 'xdebug'}
            {disabled}
            bind:extensionEdits
            bind:debugEdits
            bind:working={buildBusy}
            runtimes={() => navigate('runtimes')}
            editProject={() => editServices()}
            {refresh}
          />
        {:catch error}
          <p class="field-error break" role="alert">{errorText(error)}</p>
        {/await}
      </div>
    {/if}
  </div>

  {#if changed && !showBuild}
    <div class="save-area">
      <div class="panel actions">
        <div class="grow">
          {#if badField}
            <button class="fix" onclick={focusInvalid}
              >Check {badField.label}<Icon name="chevron-right" size="sm" /></button
            >
          {:else}
            <strong>Unsaved workspace settings</strong>
            <p class="meta">
              {dirty.map((id) => (id === 'runtimes' ? 'Executable paths' : settingsNames[id])).join(' · ')}
            </p>
          {/if}
        </div>
        <div class="row">
          <button class="btn" disabled={busy} onclick={revert}>{buildEdited ? 'Revert settings' : 'Revert all'}</button>
          {#if running && (section === 'web' || section === 'general')}
            <button class="btn" onclick={stop} disabled={busy}>Stop all</button>
          {/if}
          <button class="btn primary" onclick={persist} disabled={busy || running || !!badField}
            >{buildEdited ? 'Save settings' : 'Save all'}</button
          >
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .settings-shell {
    container-type: inline-size;
    min-width: 0;
  }
  .project-context {
    gap: 12px;
    margin-bottom: 11px;
  }
  .context-label,
  .edit {
    flex: none;
  }
  .switch {
    min-width: 0;
    max-width: 40%;
    gap: 8px;
    padding: 4px 10px 4px 5px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 9px;
    font-weight: 600;
  }
  .switch:hover:not(:disabled) {
    background: var(--tint);
    color: var(--accent-ink);
  }
  .switch :global(.avatar) {
    width: 26px;
    height: 26px;
    border-radius: 6px;
  }
  .switch > :global(.icon) {
    color: var(--muted);
  }
  .edit {
    margin-left: auto;
  }
  .navigation {
    position: sticky;
    top: 0;
    z-index: 2;
    background: var(--bg);
    padding: 5px 0 19px;
  }
  .php-tabs {
    width: fit-content;
    margin-bottom: 16px;
  }
  .php-tabs button {
    position: relative;
    min-width: max-content;
  }
  .sections {
    display: flex;
    align-items: center;
    gap: 5px;
    border: 1px solid var(--line);
    padding: 5px;
    border-radius: 13px;
    background: var(--surface);
    box-shadow: var(--shade);
  }
  .category,
  .engines {
    display: flex;
    align-items: center;
    gap: 3px;
    min-width: 0;
    flex: auto;
  }
  .engines {
    padding-left: 5px;
    border-left: 1px solid var(--line);
  }
  .sections button {
    position: relative;
    flex: auto;
    min-height: 38px;
    padding: 7px 9px;
    border-radius: 8px;
    white-space: nowrap;
    font-size: 0.84rem;
    color: var(--muted);
    gap: 7px;
    font-weight: 540;
  }
  .sections button:hover:not(:disabled) {
    background: var(--subtle);
    color: var(--ink);
  }
  .sections button[aria-pressed='true'] {
    background: var(--tint);
    color: var(--accent-ink);
    font-weight: 625;
  }
  .sections img {
    width: 18px;
    height: 18px;
    object-fit: contain;
  }
  .sections img.php {
    width: 21px;
  }
  .marker {
    position: absolute;
    top: 3px;
    right: 3px;
    background: var(--accent);
    width: 6px;
    height: 6px;
    border-radius: 50%;
  }
  .marker.invalid {
    background: var(--red);
  }
  .general .item {
    gap: 16px;
    padding-block: 22px;
  }
  .general .avatar {
    width: 37px;
    height: 37px;
  }
  .about {
    margin-top: 24px;
  }
  .general .meta {
    margin: 3px 0 0;
  }
  .preferences .item {
    padding-block: 15px;
    flex-wrap: nowrap;
  }
  .preferences .item .grow {
    min-width: 0;
  }
  .startup strong {
    color: var(--ink);
    font-weight: 600;
  }
  .composer {
    margin-top: 14px;
  }
  .paths {
    margin-top: 14px;
    scroll-margin-top: 90px;
  }
  .runtime {
    padding: 20px 22px;
    grid-template-columns: minmax(0, 1fr);
  }
  .paths summary {
    padding: 16px 22px;
    cursor: pointer;
    font-weight: 590;
    font-size: 0.95rem;
  }
  .paths summary:hover {
    color: var(--accent-ink);
  }
  .paths[open] summary {
    border-bottom: 1px solid var(--line);
  }
  .runtime-row {
    display: grid;
    grid-template-columns: 110px minmax(0, 1fr) auto;
    gap: 12px;
    align-items: center;
    font-size: 0.91rem;
    font-weight: 545;
  }
  .runtime-row input[aria-invalid='true'] {
    border-color: var(--red);
  }
  .runtime-row .field-error {
    grid-column: 2/-1;
  }
  .running,
  .feedback {
    margin: 0 0 15px;
  }
  .save-area {
    position: sticky;
    bottom: 0;
    z-index: 1;
    padding: 13px 0 9px;
    background: linear-gradient(transparent, var(--bg) 35%);
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 15px;
    flex-wrap: wrap;
    font-size: 0.89rem;
    padding: 14px 17px;
    border-color: var(--purple-line);
    box-shadow: 0 -2px 18px #1813380d;
  }
  .actions .grow {
    min-width: 150px;
  }
  .actions strong {
    font-weight: 600;
  }
  .actions .meta {
    margin-top: 2px;
  }
  .actions .row {
    margin-left: auto;
  }
  .actions .fix {
    text-align: left;
    color: var(--red);
    font-size: 0.87rem;
  }
  @container (max-width:885px) {
    .sections button {
      padding-inline: 7px;
      gap: 5px;
      font-size: 0.81rem;
    }
  }
  @container (max-width:810px) {
    .category :global(.icon) {
      display: none;
    }
  }
  @container (max-width:735px) {
    .sections {
      display: grid;
      grid-template-columns: minmax(0, 1fr);
    }
    .engines {
      border-left: 0;
      border-top: 1px solid var(--line);
      padding: 4px 0 0;
    }
    .sections button {
      min-height: 33px;
      padding: 6px;
      font-size: 0.84rem;
    }
    .category :global(.icon) {
      display: block;
    }
    .runtime-row {
      grid-template-columns: minmax(0, 1fr) auto;
      gap: 6px;
    }
    .runtime-row label,
    .runtime-row .field-error {
      grid-column: 1/-1;
    }
    .paths {
      scroll-margin-top: 125px;
    }
    .general .item {
      flex-wrap: wrap;
      gap: 11px;
    }
    .general .grow {
      min-width: 182px;
    }
    .general .tabs {
      margin-left: auto;
    }
  }
  @container (max-width:600px) {
    .project-context {
      gap: 8px;
    }
    .summary {
      display: none;
    }
    .switch {
      max-width: none;
    }
  }
  @container (max-width:420px) {
    .preferences .avatar {
      display: none;
    }
    .section-title .meta {
      text-align: right;
    }
    .navigation {
      padding-bottom: 13px;
    }
    .sections button {
      font-size: 0.79rem;
      gap: 3px;
      padding-inline: 4px;
    }
    .context-label,
    .category :global(.icon),
    .engines :global(.icon),
    .engines img {
      display: none;
    }
    .actions .row {
      gap: 6px;
    }
    .actions .btn {
      padding-inline: 9px;
    }
  }
</style>
