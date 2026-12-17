<script lang="ts">
  import { onMount, tick } from 'svelte'
  import { isTauri } from '@tauri-apps/api/core'
  import * as api from './api'
  import type { Project, Service, ServiceId, SettingsSection, Snapshot } from './api'
  import {
    copy,
    databases,
    errorText,
    needsRuntime,
    newProject,
    adminUrl,
    templateNames,
    pages,
    projectStatus,
    siteUrl,
    serviceNames,
    type Action,
    type Page,
    type Progress,
    type Theme,
  } from './workspace'
  import About from './About.svelte'
  import Avatar from './Avatar.svelte'
  import Badge from './Badge.svelte'
  import Controls from './Controls.svelte'
  import Details from './Details.svelte'
  import Icon from './Icon.svelte'
  import LogList from './LogList.svelte'
  import LocalWeb from './LocalWeb.svelte'
  import Mail from './Mail.svelte'
  import Logs from './Logs.svelte'
  import Modal from './Modal.svelte'
  import ProjectEditor from './ProjectEditor.svelte'
  import RuntimeSettings from './RuntimeSettings.svelte'

  type View =
    | { kind: 'keys' | 'close' | 'switch' | 'pins' | 'about' | 'search' | 'stopWeb' }
    | { kind: 'created'; id: string }
    | { kind: 'select' | 'remove' | 'edit'; project: Project; enableMail?: boolean }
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

  let theme = $state<Theme>(readTheme())
  let systemDark = $state(appearance.matches)
  const dark = $derived(theme === 'system' ? systemDark : theme === 'dark')
  let workspace = $state.raw<Snapshot>()
  let task = $state<Progress | null>(null)
  let remoteBusy = $state(false)
  const pending = $derived(
    task ??
      (remoteBusy ? { title: 'Updating', services: workspace?.services.map((s) => s.id) ?? [] } : null),
  )
  const disabled = $derived(!!pending)
  const running = $derived(!!workspace?.services.some((service) => service.running))
  const current = $derived(workspace?.projects.find((p) => p.id === workspace?.selected))
  let page = $state<Page>('Overview')
  let section = $state<SettingsSection>('general')
  let settingsEdited = $state(false)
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
    query = ''
    mobileNav = false
    error = ''
    view = next
  }

  function go(destination: Page, target: SettingsSection = settingsEdited ? section : 'general') {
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
    if (task && !force) return
    const id = ++refreshId
    try {
      const snapshot = await api.snapshot()
      if (id !== refreshId) return
      if (
        (view?.kind === 'details' || view?.kind === 'created') &&
        snapshot.selected !== workspace?.selected
      )
        dismiss()
      if (!tray && !workspace && snapshot.launchError) error = snapshot.launchError
      workspace = snapshot
    } catch (err) {
      if (id === refreshId) error = errorText(err)
    }
  }

  function receive(event: api.Notice) {
    if (task?.title === 'Creating' && event !== 'busy' && event !== 'changed') return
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
    const subscription = api.subscribe(receive).catch((err) => {
      error = errorText(err)
    })
    void refresh()
    const syncAppearance = () => (systemDark = appearance.matches)
    const syncTheme = () => (theme = readTheme())
    const hideCredentials = () => {
      if (tray && view?.kind === 'details') dismiss()
    }
    appearance.addEventListener('change', syncAppearance)
    window.addEventListener('storage', syncTheme)
    window.addEventListener('blur', hideCredentials)
    return () => {
      subscription.then((unlisten) => unlisten?.())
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
    services: ServiceId[] = [],
  ) {
    if (disabled) return
    ++refreshId
    task = { title, services }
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

  function openSite() {
    void request(api.openSite)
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
    dismiss()
    const affected = workspace.services
      .filter((s) => {
        const web = s.id === 'apache' || s.id === 'php'
        if (id) return id === 'apache' || id === 'php' ? web : s.id === id
        if (action !== 'start') return s.running
        return !s.running && (web || (s.id === 'mysql' ? current?.mysql : current?.postgresql))
      })
      .map((s) => s.id)
    const phase = { start: 'Starting', stop: 'Stopping', restart: 'Restarting' }[action]
    void update(
      phase,
      () => api.control(action, id, port),
      () => {
        if (open) openSite()
      },
      affected,
    )
  }

  function toggle(service: Service) {
    if (disabled) return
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

  function select(project: Project, confirmed = false) {
    if (disabled) return
    if (current?.id === project.id) {
      dismiss()
      if (!tray) go('Overview')
      return
    }
    if (running && !confirmed) return show({ kind: 'select', project })
    dismiss()
    void update(
      'Switching',
      async () => {
        if (running) await api.control('stop')
        return api.selectProject(project.id)
      },
      () => {
        if (!tray) go('Overview')
      },
      workspace?.services.filter((s) => s.running).map((s) => s.id),
    )
  }

  function saveProject(project: Project, stopFirst: boolean) {
    void update(
      'Saving',
      async () => {
        if (stopFirst) await api.control('stop')
        return api.saveProject(project)
      },
      () => {
        dismiss()
        if (workspace?.webSetup && (!project.id || workspace.selected === project.id) && !tray) {
          go('Settings', 'web')
        } else if (!project.id && !tray) go('Overview')
        notify(project.id ? 'Project updated' : 'Project added')
      },
    )
  }

  async function createTemplate(request: api.CreateTemplate, stopFirst: boolean) {
    await update(
      'Creating',
      () => api.createTemplate(request, stopFirst),
      () => {
        go('Overview')
        if (workspace) show({ kind: 'created', id: workspace.selected })
      },
    )
  }

  function remove(project: Project) {
    void update(
      'Removing',
      async () => {
        if (running && current?.id === project.id) await api.control('stop')
        return api.removeProject(project.id)
      },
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

  async function install(id: ServiceId) {
    if (disabled || running) return
    await update(
      'Installing',
      () => api.installPackage(id),
      () => notify(serviceNames[id] + ' installed'),
      [id],
    )
  }

  function closeWindow() {
    if (tray) {
      dismiss()
      void request(api.hideWindow)
      return
    }
    if (view?.kind === 'close') return
    rememberTray = false
    if (running || disabled || settingsEdited) show({ kind: 'close' })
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
    if (view || !workspace || document.querySelector('dialog[open]')) return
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
    ['runtimes', 'Runtime updates', 'install versions binaries advanced paths'],
    ['web', 'Domains & HTTPS', 'ssl tls certificate hosts trust ports'],
    ['apache', 'Apache settings', 'http timeout keep alive log level front controller'],
    ['php', 'PHP settings', 'debug memory limit upload post input timeout opcache errors'],
    ['mysql', 'MySQL settings', 'database port slow query packet buffer pool connections'],
    ['postgresql', 'PostgreSQL settings', 'postgres database port slow query memory buffers connections'],
  ] as const
  const actions = $derived(
    [
      ...(workspace?.projects ?? []).map((project) => ({
        label: project.name,
        type: 'Project',
        address: siteUrl(project),
        icon: 'folder',
        run: () => select(project),
      })),
      ...(workspace?.services ?? []).map(({ id }) => ({
        label: serviceNames[id],
        type: 'Service',
        icon: 'server',
        run: () => show({ kind: 'details', id }),
      })),
      ...nav.map((name) => ({ label: name, type: 'Page', icon: pages[name], run: () => go(name) })),
      ...preferences.map(([target, label, address]) => ({
        label,
        address,
        type: 'Settings',
        icon: 'sliders-horizontal',
        run: () => go('Settings', target),
      })),
      {
        label: 'About LiteAMP',
        type: 'App',
        address: 'github repository version',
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
    <div class="alert" role="alert">
      <Icon name="triangle-alert" size="lg" />
      <div class="grow break">{error}</div>
      {#if workspace && page !== 'Settings'}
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
    {pending}
    setup={() => go('Settings', 'runtimes')}
    setupWeb={() => go('Settings', 'web')}
    recheck={refresh}
    edit={() => show({ kind: 'edit', project })}
    switchProject={() => show({ kind: 'switch' })}
    details={(id) => show({ kind: 'details', id })}
    {openSite}
    {openAdmin}
    {copyUrl}
    {terminal}
    {run}
    {toggle}
  />
{/snippet}

{#snippet renderWebSettings(data: Snapshot, project: Project)}
  {#key JSON.stringify([project.id, project.host, project.https, reviewWeb])}
    <LocalWeb
      {project}
      {disabled}
      setup={data.webSetup}
      review={reviewWeb}
      edit={() => show({ kind: 'edit', project })}
      {refresh}
      {notify}
    />
  {/key}
{/snippet}

{#if workspace && current}
  {@const data = workspace}
  {@const project = current}
  {#if tray}
    <section class="in-tray" id="tray-panel" aria-label="LiteAMP quick controls">
      <div class="tray-heading between">
        <div class="row">
          <img src="/assets/mark.svg" width="25" height="25" alt="" />
          <h1>LiteAMP</h1>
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
            {#if item === 'Mail'}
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
          <button class="project-item" onclick={() => select(p)} title={p.name} {disabled}>
            <Avatar project={p} />
            <span class="grow ell">{p.name}</span>
            {#if p.id === project.id && running}<span role="img" class="pip" aria-label="Running"
              ></span>{/if}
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
        <button class="nav-item" onclick={() => show({ kind: 'about' })}
          ><Icon name="circle-help" />About LiteAMP</button
        >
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
      {@render problem()}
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
        <p class="subhead">Manage local projects and the services they use.</p>
        <div class="panel">
          {#each data.projects as p (p.id)}
            <div class="item">
              <Avatar project={p} />
              <div class="grow">
                <h3><button class="break" onclick={() => select(p)} {disabled}>{p.name}</button></h3>
                <div class="meta break">{p.root}</div>
                <div class="meta break site">{siteUrl(p)}</div>
                <div class="meta">
                  PHP{p.mysql ? ' · MySQL' : ''}{p.postgresql ? ' · PostgreSQL' : ''}{p.mail
                    ? ' · Mail'
                    : ''}
                </div>
              </div>
              <Badge {...projectStatus(p, data, pending)} />
              <div class="row">
                <button
                  class="icon-btn"
                  aria-label={p.pinned ? 'Unpin ' + p.name : 'Pin ' + p.name}
                  onclick={() => pin(p)}
                  {disabled}
                >
                  <Icon name={p.pinned ? 'pin-off' : 'pin'} size="sm" />
                </button>
                <button
                  class="icon-btn"
                  aria-label="Edit {p.name}"
                  onclick={() => show({ kind: 'edit', project: p })}
                  {disabled}
                >
                  <Icon name="settings-2" size="sm" />
                </button>
                <button class="btn" onclick={() => select(p)} {disabled}>Manage</button>
              </div>
            </div>
          {/each}
        </div>
      {:else if page === 'Databases'}
        <p class="subhead break">Manage database connections for <strong>{project.name}</strong>.</p>
        <div class="panel">
          {#each databases as id}
            {@const service = data.services.find((s) => s.id === id)}
            {@const missing = needsRuntime(id, data)}
            {#if service}
              <div class="item">
                <span class="service-logo {id}"><img src="/assets/{id}.svg" alt="" /></span>
                <div class="grow">
                  <h3>{serviceNames[id]}</h3>
                  <div class="meta">
                    127.0.0.1:{service.port} · {service.running
                      ? 'Running'
                      : missing
                        ? 'Missing'
                        : 'Stopped'}
                  </div>
                  <div class="meta">
                    {project[id] ? 'Starts with the project' : 'Start to include in this project'}
                  </div>
                </div>
                <div class="row">
                  <button class="btn" onclick={() => show({ kind: 'details', id })} {disabled}
                    ><Icon name="cable" size="sm" />Connection</button
                  >
                  <button
                    class="btn"
                    class:primary={!service.running}
                    onclick={() => toggle(service)}
                    {disabled}
                  >
                    <Icon
                      name={service.running ? 'square' : missing ? 'package' : 'play'}
                      size="sm"
                    />{service.running ? 'Stop' : missing ? 'Set up' : 'Start'}
                  </button>
                </div>
              </div>
            {/if}
          {/each}
        </div>
        <div class="section-title"><h2>Startup</h2></div>
        <div class="panel item">
          <p class="grow meta">
            Choose which databases start with this project. Stopping a database preserves its data.
          </p>
          <button class="btn" onclick={() => show({ kind: 'edit', project })} {disabled}
            >Project settings</button
          >
        </div>
      {:else if page === 'Mail'}
        {#key project.id}
          <Mail
            {project}
            count={data.mailCount}
            running={data.mailRunning}
            {disabled}
            edit={(enableMail) => show({ kind: 'edit', project, enableMail })}
            start={() => run('start', 'apache')}
            {refresh}
            {notify}
          />
        {/key}
      {:else if page === 'Logs'}
        <Logs entries={data.logs} save={(text) => request(() => api.exportLogs(text))} />
      {/if}
      {#if page === 'Settings' || settingsEdited}
        <div hidden={page !== 'Settings'}>
          {#key JSON.stringify(data.settings)}
            <RuntimeSettings
              bind:section
              bind:hasEdits={settingsEdited}
              {project}
              trayAvailable={data.tray}
              launch={data.launch}
              {saveLaunch}
              editServices={() => show({ kind: 'edit', project })}
              {theme}
              {setTheme}
              managePins={() => show({ kind: 'pins' })}
              about={() => show({ kind: 'about' })}
              platform={data.platform}
              settings={data.settings}
              {disabled}
              {running}
              installing={task?.title === 'Installing' ? task.services[0] : undefined}
              {install}
              stop={() => run('stop')}
              save={(settings) =>
                update(
                  'Saving',
                  () => api.saveSettings(settings),
                  () => notify('Runtime settings saved'),
                )}
            >
              {#snippet localWeb()}{@render renderWebSettings(data, project)}{/snippet}
            </RuntimeSettings>
          {/key}
        </div>
      {/if}
    </main>
  {/if}
  <div class:in-tray={tray}>
    {#if view?.kind === 'edit'}
      {@const p = view.project}
      <ProjectEditor
        project={p}
        enableMail={view.enableMail}
        snapshot={data}
        {disabled}
        {dismiss}
        {error}
        save={saveProject}
        create={createTemplate}
        creating={task?.title === 'Creating'}
        settings={() => go('Settings', 'runtimes')}
        clearError={() => (error = '')}
        remove={() => show({ kind: 'remove', project: p })}
      />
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
            <button class="btn primary" onclick={openSite} {disabled}>Open site</button>
          {:else}
            <button class="btn primary" onclick={() => run('start', undefined, true)} {disabled}
              >Start &amp; open</button
            >
          {/if}
        </div>
      </Modal>
    {:else if view?.kind === 'details'}
      {@const id = view.id}
      {@const service = data.services.find((s) => s.id === id)}
      {#if service}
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
              <span class="grow ell">{p.name}<span class="meta ell">{p.root}</span></span>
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
    {:else if view?.kind === 'select'}
      {@const p = view.project}
      <Modal title={'Switch to ' + p.name + '?'} {dismiss}>
        <p class="break">
          LiteAMP will stop the services running for {project.name}. Your files and databases will stay in
          place.
        </p>
        <div class="dialog-bottom">
          <button class="btn" onclick={dismiss}>Cancel</button>
          <button class="btn primary" onclick={() => select(p, true)} {disabled}>Stop &amp; switch</button
          >
        </div>
      </Modal>
    {:else if view?.kind === 'remove'}
      {@const p = view.project}
      {@const stopFirst = running && p.id === project.id}
      <Modal title={'Remove ' + p.name + '?'} {dismiss}>
        <p>
          {stopFirst ? 'LiteAMP will stop the running services first. ' : ''}Only the shortcut will be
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
          {rememberTray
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
              disabled={disabled || hidingDashboard}>{settingsEdited ? 'Discard & quit' : 'Stop & quit'}</button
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
    {:else if view?.kind === 'about'}
      <About {dismiss} platform={data.platform} />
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
      <p>Opening workspace…</p>
    {/if}
  </div>
{/if}
{#if notice && !view}<div id="notice" role="status">{notice}</div>{/if}

<style>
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
  .site {
    color: var(--accent-ink);
    user-select: text;
  }
</style>
