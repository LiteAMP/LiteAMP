<script lang="ts">
  import { onMount, tick } from 'svelte'
  import { isTauri } from '@tauri-apps/api/core'
  import * as api from './api'
  import type { Project, Service, ServiceId, SettingsSection, Snapshot } from './api'
  import {
    activeServices,
    copy,
    serviceName,
    errorText,
    needsRuntime,
    newProject,
    adminUrl,
    templateNames,
    pages,
    phpLabel,
    projectStatus,
    siteUrl,
    serviceNames,
    type Action,
    type Page,
    type Progress,
    type ProjectSaveMode,
    type Theme,
  } from './workspace'
  import Avatar from './Avatar.svelte'
  import Badge from './Badge.svelte'
  import Controls from './Controls.svelte'
  import Icon from './Icon.svelte'
  import LogList from './LogList.svelte'
  import Modal from './Modal.svelte'

  type View =
    | { kind: 'keys' | 'close' | 'switch' | 'pins' | 'about' | 'search' | 'stopWeb' | 'stopAll' }
    | { kind: 'created'; id: string }
    | { kind: 'siteTools'; project: Project }
    | {
        kind: 'remove' | 'edit'
        project: Project
        enableMail?: boolean
        enableDatabase?: 'mysql' | 'postgresql'
        focusDatabase?: 'mysql' | 'postgresql'
        focusPhp?: boolean
      }
    | { kind: 'details'; id: ServiceId }

  const tray = location.hash === '#tray'
  const desktop = isTauri()
  const modifier = /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl'
  const nav = Object.keys(pages) as Page[]
  const themeKey = 'liteamp.theme'
  const appearance = matchMedia('(prefers-color-scheme: dark)')
  const shortcuts = [
    ['Search workspace', modifier + ' K'],
    ['Add project', 'Alt N'],
    ['Switch project', 'Alt P'],
    ['Open terminal', 'Alt T'],
    ['View logs', 'Alt L'],
    ['Toggle tray', 'Alt M'],
    ['Keyboard shortcuts', '?'],
    ['Dismiss', 'Esc'],
  ]

  function readTheme(): Theme {
    const value = localStorage.getItem(themeKey)
    return value === 'dark' || value === 'light' ? value : 'system'
  }

  let workspace = $state.raw<Snapshot>()
  let task = $state<Progress | null>(null)
  let remoteBusy = $state(false)
  const pending = $derived(task ?? (remoteBusy ? { title: 'Updating', services: [] } : null))
  let updateAvailable = $state(false)
  let updatingApp = $state(false)
  let dataBusy = $state(false)
  const disabled = $derived(!!pending || updatingApp || dataBusy)
  const activeCount = $derived(workspace?.runningProjects.length ?? 0)
  const running = $derived(activeCount > 0)
  const current = $derived(workspace?.projects.find((p) => p.id === workspace?.selected))
  let page = $state<Page>('Overview')
  let discoveryOpen = $state(false)
  let composerModule = $state.raw<Promise<typeof import('./Composer.svelte')>>()
  let composerBusy = $state(false)
  const databaseModule = $derived(page === 'Databases' ? import('./DatabaseTools.svelte') : undefined)
  $effect(() => {
    if (page === 'Composer') composerModule ??= import('./Composer.svelte')
  })
  let section = $state<SettingsSection>('general')
  let phpTab = $state<'settings' | 'extensions' | 'xdebug'>('settings')
  let settingsEdited = $state(false)
  // Only transitions matter. Quick controls never owns settings drafts.
  let reportedEdits = false
  $effect(() => {
    if (!desktop || tray || settingsEdited === reportedEdits) return
    reportedEdits = settingsEdited
    void api.setSettingsEdited(reportedEdits).catch((err) => (error = errorText(err)))
  })
  let reviewWeb = $state(false)
  let mobileNav = $state(false)
  let rememberTray = $state(false)
  let hidingDashboard = $state(false)
  let view = $state.raw<View | null>(null)
  let query = $state('')
  let error = $state('')
  let notice = $state('')
  let noticeTimer: ReturnType<typeof setTimeout>
  let refreshId = 0
  let startupSeconds = $state(0)
  // A tray request can open About synchronously during the first subscription.
  let aboutModule = $state.raw<Promise<typeof import('./About.svelte')>>()
  // Subscribe before the first read so changes during startup can supersede it.
  // Overlap native work with reading the theme and mounting the interface.
  const subscription = desktop ? api.subscribe(receive).catch((err) => {
    error = errorText(err)
  }) : undefined
  if (desktop) void refresh()

  let theme = $state<Theme>(readTheme())
  let systemDark = $state(appearance.matches)
  const dark = $derived(theme === 'system' ? systemDark : theme === 'dark')
  const scheduleUpdates = $derived(!!workspace && !aboutModule)
  $effect(() => {
    if (!scheduleUpdates) return
    // Neither the dashboard nor Quick controls needs to open the other window to check.
    const timer = setTimeout(loadAbout, 1000)
    return () => clearTimeout(timer)
  })

  function loadAbout() {
    aboutModule ??= import('./About.svelte')
  }

  const waitingForDatabase = $derived(
    (task?.title === 'Starting' || task?.title === 'Restarting') &&
      task.services.some((id) => id === 'mysql' || id === 'postgresql'),
  )

  $effect(() => {
    startupSeconds = 0
    if (!desktop || error || (workspace && !waitingForDatabase)) return
    const started = performance.now()
    const timer = setInterval(() => {
      startupSeconds = Math.floor((performance.now() - started) / 1000)
    }, 1000)
    return () => clearInterval(timer)
  })

  $effect(() => {
    document.documentElement.dataset.theme = dark ? 'dark' : 'light'
  })

  function setTheme(next: Theme) {
    theme = next
    localStorage.setItem(themeKey, next)
  }

  async function saveLaunch(launch: api.LaunchPreferences) {
    // These preferences are independent from the staged runtime settings.
    if (disabled) throw new Error('Wait for the current operation to finish.')
    ++refreshId
    task = { title: 'Saving', services: [] }
    try {
      workspace = await api.saveLaunch(launch)
    } finally {
      task = null
    }
  }

  function notify(message: string) {
    notice = message
    clearTimeout(noticeTimer)
    noticeTimer = setTimeout(() => (notice = ''), 3000)
  }

  function dismiss() {
    view = null
    error = ''
  }

  function show(next: View) {
    if (dataBusy) return
    if (next.kind === 'about') loadAbout()
    query = ''
    mobileNav = false
    error = ''
    view = next
  }

  function go(destination: Page, target: SettingsSection = settingsEdited ? section : 'general') {
    if (dataBusy) return
    dismiss()
    mobileNav = false
    if (tray) {
      const to =
        destination === 'Settings'
          ? target
          : destination === 'Logs'
            ? 'logs'
            : destination === 'Mail'
              ? 'mail'
              : 'overview'
      void request(() => api.showDashboard(to))
    } else {
      if (destination === 'Settings') section = target
      reviewWeb = target === 'web'
      page = destination
      window.scrollTo(0, 0)
    }
  }

  async function request(action: () => Promise<unknown>, message = '') {
    try {
      error = ''
      await action()
      if (message) notify(message)
    } catch (err) {
      error = errorText(err)
    }
  }

  // Never let an earlier read replace the result of a later operation.
  async function refresh(force = false) {
    if ((task || dataBusy) && !force) return
    const id = ++refreshId
    try {
      if (!tray && id === 1) performance.mark('liteamp:snapshot-request')
      const snapshot = await api.snapshot()
      if (!tray && id === 1) performance.mark('liteamp:snapshot-response')
      if (id !== refreshId) return
      if (
        (view?.kind === 'details' || view?.kind === 'siteTools' || view?.kind === 'created' || view?.kind === 'stopWeb') &&
        snapshot.selected !== workspace?.selected
      )
        dismiss()
      const firstDashboard = !tray && !workspace
      if (firstDashboard && snapshot.launchError) error = snapshot.launchError
      if (workspace?.selected === snapshot.selected && workspace.services.some((s) => s.recovering)
          && !snapshot.services.some((s) => s.recovering)) {
        notify('Database shutdown complete. You can retry now.')
      }
      // The live service status already shows the wait. Keep the original
      // startup error without leaving stale recovery instructions on screen.
      for (const service of snapshot.services) {
        if (service.recovering && service.issue) error = error.replace(service.issue, '').trim()
      }
      workspace = snapshot
      if (firstDashboard) {
        await tick()
        performance.mark('liteamp:dashboard-dom')
      }
    } catch (err) {
      if (id === refreshId) error = errorText(err)
    }
  }

  function receive(event: api.Notice) {
    if ((task?.title === 'Creating' || updatingApp) && event !== 'busy' && event !== 'changed') return
    switch (event) {
      case 'busy':
        remoteBusy = true
        break
      case 'changed':
        remoteBusy = false
        void refresh()
        break
      case 'close':
        closeWindow()
        break
      case 'about':
        // Do not replace an open editor when switching back from Quick controls.
        if (!tray && !view) show({ kind: 'about' })
        break
      case 'logs':
        if (!tray) go('Logs')
        break
      case 'mail':
        if (!tray) go('Mail')
        break
      case 'overview':
        if (!tray) go('Overview')
        break
      case 'settings':
        if (!tray) go('Settings')
        break
      case 'general':
      case 'runtimes':
      case 'web':
      case 'apache':
      case 'php':
      case 'mysql':
      case 'postgresql':
        if (!tray) go('Settings', event)
        break
    }
  }

  onMount(() => {
    if (!desktop) return
    const syncAppearance = () => (systemDark = appearance.matches)
    const syncTheme = () => (theme = readTheme())
    const hideCredentials = () => {
      if (tray && view?.kind === 'details') dismiss()
    }
    appearance.addEventListener('change', syncAppearance)
    window.addEventListener('storage', syncTheme)
    window.addEventListener('blur', hideCredentials)
    return () => {
      subscription?.then((unlisten) => unlisten?.())
      appearance.removeEventListener('change', syncAppearance)
      window.removeEventListener('storage', syncTheme)
      window.removeEventListener('blur', hideCredentials)
      clearTimeout(noticeTimer)
    }
  })

  async function update(
    title: string,
    action: () => Promise<Snapshot>,
    onSuccess: () => void = () => {},
    progress: Omit<Progress, 'title'> = { services: [] },
  ) {
    if (disabled) return
    ++refreshId
    task = { title, ...progress }
    error = ''
    try {
      workspace = await action()
      onSuccess()
    } catch (err) {
      error = errorText(err)
      // A partial start or stop can change several components even on failure.
      await refresh(true)
      await tick()
      document.querySelector('[role="alert"]')?.scrollIntoView({ block: 'nearest' })
    } finally {
      task = null
    }
  }

  function openSite(project: Project, host?: string) {
    void request(() => api.openSite(project.id, host))
  }

  async function saveDiscovery(sites: Project[] | null) {
    let saved = false
    await update(
      sites ? 'Adding projects' : 'Turning off discovery',
      sites ? () => api.importProjects(sites) : api.disableDiscovery,
      () => {
        saved = true
        notify(sites
          ? `Added ${sites.length} ${sites.length === 1 ? 'project' : 'projects'}. Services are stopped.`
          : 'Project discovery turned off')
      },
    )
    return saved
  }
  function editPhp(project: Project) {
    show({ kind: 'edit', project, focusPhp: true })
  }
  function openAdmin() {
    void request(api.openAdmin)
  }
  function terminal() {
    void request(api.terminal)
  }
  function copyUrl() {
    if (current) {
      const url = siteUrl(current)
      void request(() => copy(url), 'Local URL copied')
    }
  }

  function run(action: Action, id?: ServiceId, open = false, port?: number) {
    if (disabled || !workspace || !current) return
    const project = current
    dismiss()
    const affected = workspace.services
      .filter((s) => {
        const web = s.id === 'apache' || s.id === 'php'
        if (id) return id === 'apache' || id === 'php' ? web : s.id === id
        if (action !== 'start') return s.running
        return !s.running && (web || (s.id === 'mysql' ? project.mysql : project.postgresql))
      })
      .map((s) => s.id)
    const phase = { start: 'Starting', stop: 'Stopping', restart: 'Restarting' }[action]
    void update(
      phase,
      () => api.control(action, id, port, project.id),
      () => {
        if (open) openSite(project)
      },
      { services: affected, projectId: project.id },
    )
  }

  function runProject(project: Project, action: 'start' | 'stop') {
    if (project.id === current?.id) return run(action)
    void update(
      action === 'start' ? 'Starting' : 'Stopping',
      () => api.control(action, undefined, undefined, project.id),
      undefined,
      { services: [], projectId: project.id },
    )
  }

  function stopAll(confirmed = false) {
    if (!workspace || disabled || !running) return
    if (activeCount > 1 && !confirmed) return show({ kind: 'stopAll' })
    dismiss()
    void update('Stopping', api.stopAll, () => notify('All services stopped'), {
      services: workspace.services.filter((s) => s.running).map((s) => s.id),
      allProjects: true,
    })
  }

  function toggle(service: Service) {
    if (disabled) return
    if (current && !service.running && service.issue && !service.missing) {
      if (service.id === 'mysql' || service.id === 'postgresql') {
        if (tray) return go('Overview')
        return show({ kind: 'edit', project: current, enableDatabase: service.id })
      }
      if (service.id === 'php' || !workspace?.alternative) {
        if (tray) return go('Overview')
        return show({ kind: 'edit', project: current })
      }
    }
    if (!service.running && service.missing) return go('Settings', 'runtimes')
    if (service.id === 'apache' || service.id === 'php') {
      if (service.running) return show({ kind: 'stopWeb' })
      if (workspace && (needsRuntime('apache', workspace) || needsRuntime('php', workspace)))
        return go('Settings', 'runtimes')
      if (workspace?.alternative) {
        dismiss()
        error = 'Choose the available port to start the site.'
        return
      }
    }
    run(service.running ? 'stop' : 'start', service.id)
  }

  function openTools(project: Project) {
    if (disabled) return
    const open = () => show({ kind: 'siteTools', project })
    if (current?.id === project.id) open()
    else void update('Switching', () => api.selectProject(project.id), open)
  }

  function select(project: Project) {
    if (disabled) return
    const stayInSettings = page === 'Settings'
    const keepComposer = page === 'Composer' && (!view || view.kind === 'switch')
    const finish = () => {
      if (!tray && !stayInSettings) go(keepComposer ? 'Composer' : 'Overview')
    }
    dismiss()
    mobileNav = false
    if (current?.id === project.id) {
      finish()
      return
    }
    void update(
      'Switching',
      () => api.selectProject(project.id),
      () => {
        if (stayInSettings) reviewWeb = false
        finish()
      },
    )
  }

  function saveProject(project: Project, mode: ProjectSaveMode, archivedId?: string) {
    const portsOnly = mode === 'ports' || mode === 'restartPorts'
    void update(
      'Saving',
      () => portsOnly ? api.saveProjectPorts(project) :
        api.saveProject(archivedId ? { ...project, id: archivedId } : project, mode === 'stop'),
      () => {
        dismiss()
        if (!portsOnly && workspace?.webSetup && (!project.id || workspace.selected === project.id) && !tray) {
          go('Settings', 'web')
        } else if (!project.id && !tray) go('Overview')
        if (workspace?.cmsWarning) error = workspace.cmsWarning
        else notify(portsOnly ? 'Database ports saved' : project.id ? 'Project updated' : 'Project added')
      },
    )
  }

  async function createTemplate(request: api.CreateTemplate) {
    await update(
      'Creating',
      () => api.createTemplate(request),
      () => {
        go('Overview')
        if (workspace) show({ kind: 'created', id: workspace.selected })
      },
    )
  }

  function remove(project: Project) {
    void update(
      'Removing',
      () => api.removeProject(project.id, !!workspace && !!activeServices(project, workspace)),
      () => {
        dismiss()
        notify('Project removed from LiteAMP')
      },
    )
  }

  function pin(project: Project) {
    void update('Saving', () => api.saveProject({ ...project, pinned: !project.pinned }))
  }

  function addProject() {
    if (!tray && workspace && !disabled) show({ kind: 'edit', project: newProject(workspace) })
  }

  async function install(id: ServiceId, version?: string) {
    if (disabled || (running && !(id === 'php' && version))) return
    await update(
      'Installing',
      () => api.installPackage(id, version),
      () => notify(version === 'mariadb' ? 'MariaDB installed' : [serviceNames[id], version, 'installed'].filter(Boolean).join(' ')),
      { services: [id] },
    )
  }

  function closeWindow() {
    if (tray) {
      dismiss()
      void request(api.hideWindow)
      return
    }
    if (dataBusy) return notify('Wait for the current operation to finish.')
    if (view?.kind === 'close') return
    rememberTray = false
    if (running || disabled || settingsEdited || composerBusy) show({ kind: 'close' })
    else void request(api.quit)
  }

  async function keepInTray() {
    if (!workspace?.tray || hidingDashboard) return
    hidingDashboard = true
    error = ''
    try {
      if (rememberTray && !workspace.launch.closeToTray) {
        await saveLaunch({ ...workspace.launch, closeToTray: true })
      }
      await api.hideWindow()
      dismiss()
    } catch (err) {
      error = errorText(err)
    } finally {
      hidingDashboard = false
    }
  }

  function toggleTray() {
    if (tray) go('Overview')
    else if (workspace?.tray) void request(api.openTray)
  }

  function keydown(event: KeyboardEvent) {
    if (dataBusy || view || !workspace || document.querySelector('dialog[open]')) return
    const key =
      event.altKey && event.code.startsWith('Key')
        ? event.code.slice(3).toLowerCase()
        : event.key.toLowerCase()
    if (key === 'escape') {
      if (tray) closeWindow()
      else mobileNav = false
      return
    }
    if (event.target instanceof HTMLElement && event.target.matches('input,textarea,select')) return
    if ((event.ctrlKey || event.metaKey) && key === 'k' && !tray) {
      event.preventDefault()
      show({ kind: 'search' })
    } else if (key === '?') show({ kind: 'keys' })
    else if (event.altKey && !disabled) {
      const actions: Record<string, () => void> = {
        t: terminal,
        p: () => show({ kind: 'switch' }),
        m: toggleTray,
        l: () => go('Logs'),
      }
      if (!tray) actions.n = addProject
      if (actions[key]) {
        event.preventDefault()
        actions[key]()
      }
    }
  }

  async function openMenu() {
    mobileNav = true
    await tick()
    document.querySelector<HTMLButtonElement>('#sidebar .mobile')?.focus()
  }

  const preferences = [
    [
      'general',
      'General settings',
      'launch at login startup auto start services start minimized system tray sign-in appearance theme pinned window behavior minimize on close close to tray close to the system tray menu bar keep running in background',
    ],
    ['runtimes', 'Runtime updates', 'install php versions legacy php 5.6 php 7 joomla 3 binaries advanced paths'],
    ['web', 'Domains & HTTPS', 'ssl tls certificate hosts trust ports'],
    ['apache', 'Apache settings', 'http timeout keep alive log level front controller'],
    ['php', 'PHP settings', 'debug memory limit upload post input timeout opcache errors'],
    ['extensions', 'PHP extensions', 'enable disable modules curl zip gd intl mbstring mysqli pdo'],
    ['xdebug', 'Xdebug', 'php step debugger breakpoints ide phpstorm vs code trigger'],
    ['mysql', 'MySQL / MariaDB settings', 'database port slow query packet buffer pool connections'],
    ['postgresql', 'PostgreSQL settings', 'postgres database port slow query memory buffers connections'],
  ] as const
  const actions = $derived(
    [
      ...(workspace?.projects ?? []).map((project) => ({
        label: project.name,
        type: 'Project',
        address: [siteUrl(project), ...(project.aliases ?? [])].join(' '),
        icon: 'folder',
        run: () => select(project),
      })),
      ...(workspace?.services ?? []).map(({ id }) => ({
        label: current ? serviceName(id, current) : serviceNames[id],
        type: 'Service',
        icon: 'server',
        run: () => show({ kind: 'details', id }),
      })),
      ...nav.map((name) => ({
        label: name,
        type: 'Page',
        icon: pages[name],
        address:
          name === 'Composer'
            ? 'php dependencies install update require packages autoload audit'
            : name === 'Databases'
              ? 'sql tables import export restore snapshot mysql mariadb postgresql'
              : '',
        run: () => go(name),
      })),
      ...preferences.map(([target, label, address]) => ({
        label,
        address,
        type: 'Settings',
        icon: 'sliders-horizontal',
        run: () => {
          if (target === 'extensions' || target === 'xdebug' || target === 'php') {
            phpTab = target === 'php' ? 'settings' : target
            go('Settings', 'php')
          } else go('Settings', target)
        },
      })),
      {
        label: 'Snapshots and cloning',
        type: 'Projects',
        address: 'copy clone site restore backup',
        icon: 'history',
        run: () => current && openTools(current),
      },
      {
        label: 'Discover projects',
        type: 'Projects',
        address: 'scan folder import automatic discovery find sites',
        icon: 'folder-plus',
        run: () => {
          discoveryOpen = true
          go('Projects')
        },
      },
      {
        label: 'About LiteAMP',
        type: 'App',
        address: 'github repository version check for updates update liteamp',
        icon: 'circle-help',
        run: () => show({ kind: 'about' }),
      },
    ].filter((item) => {
      const q = query.toLowerCase().trim()
      return (
        item.label.toLowerCase().includes(q) ||
        ('address' in item && typeof item.address === 'string' && item.address.includes(q))
      )
    }),
  )
</script>

<svelte:window onkeydown={keydown} />
<svelte:head><title>LiteAMP · {tray ? 'Quick controls' : page}</title></svelte:head>

{#snippet problem()}
  {#if error && !view}
    {@const blocked = workspace?.services.find((s) =>
      (s.id === 'mysql' || s.id === 'postgresql') && s.issue && !s.missing && !s.recovering &&
      !s.running && s.port && error.includes(String(s.port)))?.id}
    <div class="alert" role="alert">
      <Icon name="triangle-alert" size="lg" />
      <div class="grow break">{error}</div>
      {#if current && !tray && (blocked === 'mysql' || blocked === 'postgresql')}
        <button class="btn" {disabled} onclick={() => current && show({ kind: 'edit', project: current, focusDatabase: blocked })}>
          Edit project port
        </button>
      {:else if workspace && page !== 'Settings'}
        <button class="btn" onclick={() => go('Settings')}>Settings</button>
      {/if}
      <button class="icon-btn" onclick={() => (error = '')} aria-label="Dismiss error"
        ><Icon name="x" size="sm" /></button
      >
    </div>
  {/if}
{/snippet}

{#snippet controls(data: Snapshot, project: Project)}
  <Controls
    snapshot={data}
    {project}
    {tray}
    openTools={tray ? undefined : openTools}
    {pending}
    setup={() => go('Settings', 'runtimes')}
    setupWeb={() => go('Settings', 'web')}
    recheck={refresh}
    edit={() => show({ kind: 'edit', project })}
    editPhp={() => editPhp(project)}
    switchProject={() => show({ kind: 'switch' })}
    details={(id) => show({ kind: 'details', id })}
    openSite={() => openSite(project)}
    {openAdmin}
    {copyUrl}
    {terminal}
    composer={() => go('Composer')}
    {run}
    {toggle}
  />
{/snippet}

{#if workspace && current}
  {@const data = workspace}
  {@const project = current}
  {#snippet appUpdates()}
    {#if aboutModule}
      {#await aboutModule}
        {#if view?.kind === 'about'}
          <Modal title="About LiteAMP" {dismiss}><p role="status">Opening About LiteAMP…</p></Modal>
        {/if}
      {:then { default: About }}
        <About
          open={view?.kind === 'about'}
          {dismiss}
          {refresh}
          {disabled}
          {settingsEdited}
          {composerBusy}
          {running}
          {tray}
          review={() => tray ? void request(() => api.showDashboard('about')) : show({ kind: 'about' })}
          platform={data.platform}
          bind:available={updateAvailable}
          bind:updating={updatingApp}
        />
      {:catch err}
        {#if view?.kind === 'about'}
          <Modal title="About LiteAMP" {dismiss}>
            <p class="break" role="alert">{errorText(err)}</p>
            <button class="btn" onclick={() => (aboutModule = import('./About.svelte'))}>Retry</button>
          </Modal>
        {/if}
      {/await}
    {/if}
  {/snippet}
  {#if tray}
    <section class="in-tray" id="tray-panel" aria-label="LiteAMP quick controls">
      <div class="tray-heading between">
        <div class="row">
          <img src="/assets/mark.svg" width="25" height="25" alt="" />
          <h1>LiteAMP</h1>
          {#if activeCount > 1}
            <button class="active-count" onclick={() => show({ kind: 'switch' })} {disabled}>
              {activeCount} running
            </button>
          {/if}
        </div>
        <div class="row">
          {#if project.mail || data.mailCount}
            <button
              class="icon-btn"
              class:mail-on={data.mailRunning}
              aria-label="Mail tester, {data.mailCount} messages"
              onclick={() => go('Mail')}
              title="Open mail tester"
            >
              <Icon name="mail" size="sm" />
            </button>
          {/if}
          <button
            class="icon-btn"
            aria-label={dark ? 'Use light theme' : 'Use dark theme'}
            onclick={() => setTheme(dark ? 'light' : 'dark')}
            ><Icon name={dark ? 'sun' : 'moon'} size="sm" /></button
          >
          <button class="icon-btn" aria-label="Settings" onclick={() => go('Settings')}
            ><Icon name="settings" size="sm" /></button
          >
          <button class="icon-btn" aria-label="Hide tray menu" onclick={closeWindow}
            ><Icon name="x" size="sm" /></button
          >
        </div>
      </div>
      {@render appUpdates()}
      {@render problem()}
      {@render controls(data, project)}
      <div class="tray-footer between">
        <button onclick={() => go('Logs')}><Icon name="scroll-text" size="sm" />View logs</button>
        <button onclick={() => go('Overview')}
          ><Icon name="layout-dashboard" size="sm" />Open dashboard</button
        >
      </div>
    </section>
  {:else}
    {#if mobileNav}<button id="veil" aria-label="Close navigation" onclick={() => (mobileNav = false)}
      ></button>{/if}
    <aside id="sidebar" aria-label="Workspace" class:open={mobileNav}>
      <div class="between">
        <div class="brand"><img src="/assets/mark.svg" alt="" />LiteAMP</div>
        <button class="icon-btn mobile" onclick={() => (mobileNav = false)} aria-label="Close navigation"
          ><Icon name="x" /></button
        >
      </div>
      <nav aria-label="Main navigation">
        {#each nav.filter((item) => item !== 'Settings') as item}
          <button
            class="nav-item"
            class:active={page === item}
            aria-current={item === page ? 'page' : undefined}
            onclick={() => go(item)}
          >
            <Icon name={pages[item]} />{item}
            {#if item === 'Projects' && activeCount}
              <span class="active-count" aria-label="{activeCount} running">
                <span class="pip"></span>{activeCount}
              </span>
            {:else if item === 'Composer' && composerBusy}
              <span class="composer-running" role="status" aria-label="Composer running"></span>
            {:else if item === 'Mail'}
              {#if data.mailCount}
                <span class="mail-count">{data.mailCount}</span>
              {:else if data.mailRunning}
                <span class="pip" role="img" aria-label="Mail tester listening"></span>
              {/if}
            {/if}
          </button>
        {/each}
      </nav>
      <section class="pinned">
        <div class="between">
          <span class="group-label">Pinned projects</span>
          <button
            class="icon-btn"
            title="Edit pinned projects"
            aria-label="Edit pinned projects"
            onclick={() => show({ kind: 'pins' })}><Icon name="plus" size="sm" /></button
          >
        </div>
        {#each data.projects.filter((p) => p.pinned) as p (p.id)}
          <button
            class="project-item"
            aria-current={p.id === project.id ? 'true' : undefined}
            onclick={() => select(p)}
            title={p.name}
            {disabled}
          >
            <Avatar project={p} />
            <span class="grow ell">{p.name}</span>
            {#if activeServices(p, data)}
              <span role="img" class="pip" aria-label="Running"></span>
            {/if}
          </button>
        {:else}
          <button class="project-item" onclick={() => show({ kind: 'pins' })}>Pin a project</button>
        {/each}
      </section>
      <div class="nav-bottom">
        <button class="nav-item" class:active={page === 'Settings'} onclick={() => go('Settings')}
          ><Icon name="settings" />Settings
          {#if settingsEdited}<span
              class="settings-pending"
              title="Unsaved changes"
              aria-label="Unsaved changes"
              role="img"
            ></span>{/if}</button
        >
        <button class="nav-item" onclick={() => show({ kind: 'keys' })}
          ><Icon name="keyboard" />Keyboard shortcuts</button
        >
        <button class="nav-item" onclick={() => show({ kind: 'about' })}>
          <Icon name="circle-help" />About LiteAMP
          {#if updateAvailable}
            <span class="update-available" role="img" aria-label="Update available" title="Update available">
              <Icon name="download" size="sm" />
            </span>
          {/if}
        </button>
      </div>
    </aside>
    <main>
      <header id="top">
        <div class="row">
          <button class="icon-btn mobile" aria-label="Open navigation" onclick={openMenu}
            ><Icon name="menu" /></button
          >
          <h1>{page}</h1>
        </div>
        <div class="row gap top-actions">
          {#if data.tray}
            <button
              class="btn tray-entry"
              aria-label="Open system tray"
              title="Open system tray (Alt M)"
              onclick={toggleTray}><Icon name="shrink" size="sm" /><span>Tray</span></button
            >
          {/if}
          <button
            class="search-button"
            aria-label="Search workspace"
            onclick={() => show({ kind: 'search' })}
          >
            <Icon name="search" size="sm" /><span>Search</span><span class="key">{modifier} K</span>
          </button>
          <button class="btn primary add" aria-label="Add project" onclick={addProject} {disabled}>
            <Icon name="plus" size="sm" /><span>Add project</span>
          </button>
        </div>
      </header>
      {@render appUpdates()}
      {@render problem()}
      {#if waitingForDatabase && startupSeconds >= 8}
        <p class="meta">Starting services · {startupSeconds}s elapsed. Database recovery after an unexpected shutdown can take a couple of minutes.</p>
      {/if}
      {#if page === 'Overview'}
        {@render controls(data, project)}
        {#if project.mail || data.mailCount}
          <button class="panel mail-row" onclick={() => go('Mail')}>
            <Icon name="mail" />
            <span>Mail tester</span>
            <span class="grow meta ell"
              >{data.mailRunning ? 'Listening on 127.0.0.1:' + project.mailPort : 'Stopped'}</span
            >
            <span class="meta">{data.mailCount} {data.mailCount === 1 ? 'message' : 'messages'}</span>
            <Icon name="chevron-right" size="sm" />
          </button>
        {/if}
        <div class="section-title">
          <h2>Recent activity</h2>
          <button class="text-btn" onclick={() => go('Logs')}>View logs</button>
        </div>
        <LogList logs={data.logs.slice(0, 3)} />
      {:else if page === 'Projects'}
        {#await import('./Projects.svelte')}
          <p class="meta" role="status">Opening projects…</p>
        {:then { default: Projects }}
          <Projects
            snapshot={data}
            {pending}
            bind:discoveryOpen
            {saveDiscovery}
            {openSite}
            {select}
            {pin}
            {editPhp}
            {runProject}
            {openTools}
            edit={(project) => show({ kind: 'edit', project })}
            stopAll={() => stopAll()}
          />
        {:catch err}
          <p class="field-error break" role="alert">{errorText(err)}</p>
        {/await}
      {:else if page === 'Databases' && databaseModule}
        {#await databaseModule}
          <p class="meta" role="status">Opening databases…</p>
        {:then { default: DatabaseTools }}
          {#key project.id + ':' + !!project.mariadb}
            <DatabaseTools
              snapshot={data} {project} {disabled} {toggle}
              edit={(focusDatabase) => show({ kind: 'edit', project, focusDatabase })}
              syncPort={() => update('Syncing', () => api.syncCmsPort(project.id),
                () => notify('Database port synced'))}
              details={(id) => show({ kind: 'details', id })}
              {refresh} {notify} bind:busy={dataBusy}
            />
          {/key}
        {:catch err}
          <p class="field-error" role="alert">{errorText(err)}</p>
        {/await}
      {:else if page === 'Mail'}
        {#await import('./Mail.svelte')}
          <p class="meta" role="status">Opening mail…</p>
        {:then { default: Mail }}
          {#key project.id}
            <Mail
              {project}
              count={data.mailCount}
              latestId={data.latestMailId}
              running={data.mailRunning}
              {disabled}
              edit={(enableMail) => show({ kind: 'edit', project, enableMail })}
              start={() => run('start', 'apache')}
              {refresh}
              {notify}
            />
          {/key}
        {:catch err}
          <p class="field-error break" role="alert">{errorText(err)}</p>
        {/await}
      {:else if page === 'Logs'}
        {#await import('./Logs.svelte')}
          <p class="meta" role="status">Opening logs…</p>
        {:then { default: Logs }}
          <Logs entries={data.logs} save={(text) => request(() => api.exportLogs(text))} />
        {:catch err}
          <p class="field-error break" role="alert">{errorText(err)}</p>
        {/await}
      {/if}
      {#if composerModule}
        <div hidden={page !== 'Composer'}>
          {#await composerModule}
            <p class="meta" role="status">Opening Composer…</p>
          {:then { default: Composer }}
            <Composer
              snapshot={data}
              {project}
              {disabled}
              active={page === 'Composer'}
              bind:working={composerBusy}
              switchProject={() => show({ kind: 'switch' })}
              editPhp={() => editPhp(project)}
              runtimes={() => go('Settings', 'runtimes')}
              extensions={() => { phpTab = 'extensions'; go('Settings', 'php') }}
              {notify}
            />
          {:catch err}
            <p class="alert break" role="alert">{errorText(err)}</p>
          {/await}
        </div>
      {/if}
      {#if page === 'Settings' || settingsEdited}
        <div hidden={page !== 'Settings'}>
          {#await import('./RuntimeSettings.svelte')}
            <p class="meta" role="status">Opening settings…</p>
          {:then { default: RuntimeSettings }}
            <RuntimeSettings
              {reviewWeb}
              {refresh}
              {notify}
              bind:section
              bind:phpTab
              snapshot={data}
              bind:hasEdits={settingsEdited}
              {project}
              trayAvailable={data.tray}
              launch={data.launch}
              {saveLaunch}
              switchProject={() => show({ kind: 'switch' })}
              editServices={(focusDatabase) => show({ kind: 'edit', project, focusDatabase })}
              {theme}
              {setTheme}
              managePins={() => show({ kind: 'pins' })}
              composer={() => go('Composer')}
              about={() => show({ kind: 'about' })}
              platform={data.platform}
              settings={data.settings}
              {disabled}
              {running}
              installing={task?.title === 'Installing' ? task.services[0] : undefined}
              {install}
              stop={() => stopAll()}
              save={(settings) =>
                update(
                  'Saving',
                  () => api.saveSettings(settings),
                  () => notify('Runtime settings saved'),
                )}
            />
          {:catch err}
            <p class="field-error break" role="alert">{errorText(err)}</p>
          {/await}
        </div>
      {/if}
    </main>
  {/if}
  <div class:in-tray={tray}>
    {#if view?.kind === 'edit'}
      {@const editor = view}
      {@const title = editor.project.id ? 'Project settings' : 'Add project'}
      {#await import('./ProjectEditor.svelte')}
        <Modal {title} {dismiss}><p role="status">Opening project editor…</p></Modal>
      {:then { default: ProjectEditor }}
        <ProjectEditor
          project={editor.project}
          enableMail={editor.enableMail}
          enableDatabase={editor.enableDatabase}
          focusDatabase={editor.focusDatabase}
          focusPhp={editor.focusPhp}
          snapshot={data}
          {disabled}
          {dismiss}
          {error}
          save={saveProject}
          create={createTemplate}
          creating={task?.title === 'Creating'}
          settings={() => go('Settings', 'runtimes')}
          clearError={() => (error = '')}
          remove={() => show({ kind: 'remove', project: editor.project })}
        />
      {:catch err}
        <Modal {title} {dismiss}><p class="break" role="alert">{errorText(err)}</p></Modal>
      {/await}
    {:else if view?.kind === 'created' && view.id === project.id}
      {@const admin = adminUrl(project)}
      {@const ready = data.services.some((s) => s.id === 'apache' && s.running)}
      <Modal title={admin ? 'Your site is ready' : 'Your project is ready'} {dismiss}>
        <div class="row">
          <span class="avatar"><Icon name="circle-check" /></span>
          <div class="grow">
            <h3 class="break">{project.name}</h3>
            <p class="meta">
              {project.template ? templateNames[project.template] : 'PHP'} · {ready
                ? 'Running'
                : 'Stopped'}
            </p>
          </div>
        </div>
        <div class="box created">
          <div class="info-row"><span>Site</span><code>{siteUrl(project)}</code></div>
          {#if admin}
            <div class="info-row"><span>Admin</span><code>{admin}</code></div>
            {#if project.adminUser}<div class="info-row">
                <span>Username</span><code>{project.adminUser}</code>
              </div>{/if}
          {/if}
        </div>
        {#if data.webSetup}
          <p class="break">{data.webSetup}</p>
        {:else if admin}
          <p>
            Sign in with the administrator password you chose. You can reopen the admin page from
            Overview.
          </p>
        {/if}
        {#if error}<div role="alert" class="field-error break">{error}</div>{/if}
        <div class="dialog-bottom">
          <button class="btn" onclick={dismiss}>Done</button>
          {#if data.webSetup}
            <button class="btn primary" onclick={() => go('Settings', 'web')}>Finish setup</button>
          {:else if ready}
            {#if admin}<button class="btn" onclick={openAdmin} {disabled}>Open admin</button>{/if}
            <button class="btn primary" onclick={() => openSite(project)} {disabled}>Open site</button>
          {:else}
            <button class="btn primary" onclick={() => run('start', undefined, true)} {disabled}
              >Start &amp; open</button
            >
          {/if}
        </div>
      </Modal>
    {:else if view?.kind === 'siteTools'}
      {@const target = view.project}
      {#await import('./SiteTools.svelte')}
        <Modal title="Site tools" {dismiss}><p role="status">Opening site tools…</p></Modal>
      {:then { default: SiteTools }}
        <SiteTools snapshot={data} project={target} {disabled} {dismiss} {refresh} {notify} bind:busy={dataBusy} />
      {:catch err}
        <Modal title="Site tools" {dismiss}><p role="alert">{errorText(err)}</p></Modal>
      {/await}
    {:else if view?.kind === 'details'}
      {@const id = view.id}
      {@const service = data.services.find((s) => s.id === id)}
      {#if service}
        {@const title = serviceName(id, project)}
        {#await import('./Details.svelte')}
          <Modal {title} {dismiss}><p role="status">Opening service details…</p></Modal>
        {:then { default: Details }}
          {#key service.running}
            <Details
              {project}
              {service}
              {disabled}
              {dismiss}
              settings={() => go('Settings', service.missing ? 'runtimes' : id)}
              toggle={() => toggle(service)}
              restart={() => run('restart', id)}
            />
          {/key}
        {:catch err}
          <Modal {title} {dismiss}><p class="break" role="alert">{errorText(err)}</p></Modal>
        {/await}
      {/if}
    {:else if view?.kind === 'switch' || view?.kind === 'pins'}
      {@const pinning = view.kind === 'pins'}
      <Modal title={pinning ? 'Pinned projects' : 'Switch project'} {dismiss}>
        <div>
          {#each data.projects as p (p.id)}
            <button
              class="picker"
              class:chosen={pinning ? p.pinned : p.id === project.id}
              aria-pressed={pinning ? p.pinned : undefined}
              onclick={() => (pinning ? pin(p) : select(p))}
              {disabled}
            >
              <Avatar project={p} />
              <span class="grow ell">
                {p.name}
                <span class="meta ell">{phpLabel(p, data)} · {siteUrl(p)}</span>
              </span>
              {#if pinning}
                <Icon name={p.pinned ? 'check' : 'plus'} size="sm" />
              {:else}
                <Badge {...projectStatus(p, data, pending)} />
              {/if}
            </button>
          {/each}
        </div>
        {#if error}<div class="field-error break" role="alert">{error}</div>{/if}
        <div class="dialog-bottom">
          {#if pinning || tray}
            <button class="btn primary" onclick={dismiss}>Done</button>
          {:else}
            <button class="btn primary" onclick={addProject} {disabled}
              ><Icon name="plus" size="sm" />Add project</button
            >
          {/if}
        </div>
      </Modal>
    {:else if view?.kind === 'stopAll'}
      <Modal title="Stop all projects?" {dismiss}>
        <p>LiteAMP will stop the web servers, mail testers and databases for these projects.</p>
        <div class="box">
          {#each data.projects.filter((p) => activeServices(p, data)) as p (p.id)}
            <div class="info-row"><Avatar project={p} /><span class="grow break">{p.name}</span></div>
          {/each}
        </div>
        <div class="dialog-bottom">
          <button class="btn" onclick={dismiss}>Cancel</button>
          <button class="btn primary" onclick={() => stopAll(true)} {disabled}>Stop all projects</button>
        </div>
      </Modal>
    {:else if view?.kind === 'remove'}
      {@const p = view.project}
      {@const stopFirst = !!activeServices(p, data)}
      <Modal title={'Remove ' + p.name + '?'} {dismiss}>
        <p>
          {stopFirst ? 'LiteAMP will stop this project’s services first. ' : ''}Only the shortcut will be
          removed. Your project files and database data will stay on disk.
        </p>
        {#if p.host.endsWith('.test')}
          <small class="break"
            >If LiteAMP mapped {p.host}, select this project and remove its mapping in Settings first.</small
          >
        {/if}
        {#if error}<div class="field-error break" role="alert">{error}</div>{/if}
        <div class="dialog-bottom">
          <button class="btn" onclick={dismiss} {disabled}>Cancel</button>
          <button class="btn danger" onclick={() => remove(p)} {disabled}
            >{stopFirst ? 'Stop & remove' : 'Remove'}</button
          >
        </div>
      </Modal>
    {:else if view?.kind === 'stopWeb'}
      <Modal title="Stop Apache and PHP?" {dismiss}>
        <p>
          These services run together. The site will go offline. {data.mailRunning
            ? 'Mail capture will stop. '
            : ''}Running databases stay available.
        </p>
        <div class="dialog-bottom">
          <button class="btn" onclick={dismiss}>Cancel</button>
          <button class="btn primary" onclick={() => run('stop', 'apache')} {disabled}
            >Stop web services</button
          >
        </div>
      </Modal>
    {:else if view?.kind === 'close'}
      {@const trayName = data.platform === 'macos' ? 'menu bar' : 'system tray'}
      <Modal title="Close LiteAMP?" {dismiss} locked={hidingDashboard}>
        <p>
          {composerBusy && !rememberTray
            ? 'Composer is still running. Wait for it to finish or stop it on the Composer page before quitting.'
            : rememberTray
            ? `Services will keep running. To exit LiteAMP, choose Stop & Quit from the ${trayName} menu.`
            : disabled
              ? 'Wait for the current operation to finish before quitting.'
              : settingsEdited
                ? 'Quitting will discard unsaved runtime settings. Return to Settings to review and save them.'
                : data.tray
                  ? `Keep services running in the ${trayName} or stop everything before quitting.`
                  : 'LiteAMP will cleanly shut down all services it started.'}
        </p>
        {#if data.tray && !settingsEdited && (!data.launch.closeToTray || rememberTray)}
          <label class="row">
            <input type="checkbox" bind:checked={rememberTray} disabled={disabled || hidingDashboard} />
            Always close to the {trayName} without asking
          </label>
        {/if}
        {#if error}<div class="field-error break" role="alert">{error}</div>{/if}
        <div class="dialog-bottom">
          {#if settingsEdited && !disabled}
            <button class="btn" onclick={() => go('Settings')} disabled={hidingDashboard}>Review settings</button>
          {:else}
            <button class="btn" onclick={dismiss} disabled={hidingDashboard}>Cancel</button>
          {/if}
          {#if data.tray}
            <button
              class="btn"
              class:primary={rememberTray}
              disabled={hidingDashboard || (rememberTray && disabled)}
              onclick={keepInTray}
              >{rememberTray ? 'Save & hide' : data.platform === 'macos' ? 'Keep in menu bar' : 'Keep in tray'}</button
            >
          {/if}
          {#if !rememberTray}
            <button
              class="btn"
              class:primary={!settingsEdited}
              class:danger={settingsEdited}
              onclick={() => request(api.quit)}
              disabled={disabled || composerBusy || hidingDashboard}>{settingsEdited ? 'Discard & quit' : 'Stop & quit'}</button
            >
          {/if}
        </div>
      </Modal>
    {:else if view?.kind === 'keys'}
      <Modal title="Keyboard shortcuts" {dismiss}>
        <div>
          {#each shortcuts as [label, keys]}
            {#if (data.tray || keys !== 'Alt M') && (!tray || !['Add project', 'Search workspace'].includes(label))}
              <div class="info-row">{label}<kbd>{keys}</kbd></div>
            {/if}
          {/each}
        </div>
      </Modal>
    {:else if view?.kind === 'search'}
      <Modal title="Search workspace" {dismiss}>
        <label class="search-row">
          <Icon name="search" />
          <input
            data-focus
            type="search"
            aria-label="Search workspace"
            bind:value={query}
            placeholder="Find a project, service or page"
            onkeydown={(event) => {
              if (event.key === 'Enter' && !disabled) actions[0]?.run()
            }}
          />
        </label>
        <div id="results">
          {#each actions as action}
            <button class="picker" onclick={action.run} {disabled}>
              <Icon name={action.icon} />
              <span class="grow ell">{action.label}</span><span class="meta">{action.type}</span>
            </button>
          {:else}
            <div class="blank">No matching entries.</div>
          {/each}
        </div>
      </Modal>
    {/if}
  </div>
{:else}
  <div class="blank startup">
    <img src="/assets/mark.svg" width="45" height="45" alt="" />
    <h1>LiteAMP</h1>
    {#if !desktop}
      <p>Open the LiteAMP desktop app to manage your local services.</p>
      <small>For development, run <code>npm run desktop</code> in the LiteAMP project folder.</small>
    {:else if error}
      <p class="break" role="alert">{error}</p>
      <button
        class="btn"
        onclick={() => {
          error = ''
          void refresh()
        }}>Retry</button
      >
    {:else}
      <p>Opening workspace…{startupSeconds >= 8 ? ' ' + startupSeconds + 's elapsed' : ''}</p>
      {#if startupSeconds >= 8}
        <small>Keep LiteAMP open while services start. After an unexpected shutdown, database recovery can take a couple of minutes.</small>
      {/if}
    {/if}
  </div>
{/if}
{#if notice && !view}<div id="notice" role="status">{notice}</div>{/if}

<style>
  .update-available {
    margin-left: auto;
    border-radius: 50%;
    background: var(--tint);
    color: var(--accent-ink);
    padding: 4px;
    display: inline-flex;
  }
  .update-available :global(.icon) {
    width: 15px;
    height: 15px;
  }
  .created code {
    user-select: text;
  }
  .mail-row {
    width: 100%;
    padding: 16px 23px;
    gap: 13px;
    margin-top: 12px;
    text-align: left;
    font-weight: 600;
  }
  .mail-row .meta {
    font-weight: 450;
  }
  .mail-row:hover {
    color: var(--accent-ink);
    border-color: var(--purple-line);
  }
  .mail-on {
    color: var(--green);
  }
  .composer-running {
    margin-left: auto;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
    animation: pulse 0.67s infinite alternate;
  }
  .mail-count {
    background: var(--tint);
    color: var(--accent-ink);
    margin-left: auto;
    border-radius: 20px;
    padding: 3px 8px;
    font-size: 0.75rem;
    font-variant-numeric: tabular-nums;
    font-weight: 600;
  }
  .nav-item.active .mail-count {
    background: var(--surface);
  }
  .project-item[aria-current] {
    color: var(--accent-ink);
    background: var(--subtle);
    font-weight: 620;
  }
  .active-count {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    margin-left: auto;
    padding: 3px 8px;
    font-size: 0.76rem;
    line-height: 1.5;
    color: var(--green);
    background: var(--green-bg);
    border-radius: 20px;
    font-weight: 600;
    white-space: nowrap;
  }
  @media (max-width: 390px) {
    .tray-heading .active-count {
      display: none;
    }
  }
</style>
