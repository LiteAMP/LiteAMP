<script lang="ts">
  import { onMount, untrack } from 'svelte'
  import {
    chooseRoot,
    projectOptions,
    refreshTemplateCatalog,
    templateCatalog,
    type Snapshot,
    type Project,
    type TemplateCatalog,
    type TemplateId,
    type CreateTemplate,
  } from './api'
  import {
    busyDatabase,
    databasePortKeys,
    databases,
    domainIssue,
    errorText,
    invalidAddress,
    localDomain,
    normalizeAliases,
    portConflict,
    projectSaveMode,
    serviceName,
    suggestedDatabasePorts,
    templateNames,
    type AddressSection,
    type ProjectSaveMode,
  } from './workspace'
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import PhpPicker from './PhpPicker.svelte'
  import DatabasePorts from './DatabasePorts.svelte'
  import ProjectAddress from './ProjectAddress.svelte'
  import TemplateWizard from './TemplateWizard.svelte'
  import { mergeCatalog, type VersionCheck } from './templateVersions'

  let {
    project,
    snapshot,
    enableMail = false,
    enableDatabase,
    focusDatabase,
    focusPhp = false,
    disabled,
    dismiss,
    save,
    create,
    creating,
    settings,
    clearError,
    remove,
    error,
  }: {
    project: Project
    snapshot: Snapshot
    enableMail?: boolean
    enableDatabase?: 'mysql' | 'postgresql'
    focusDatabase?: 'mysql' | 'postgresql'
    focusPhp?: boolean
    disabled: boolean
    dismiss: () => void
    save: (project: Project, mode: ProjectSaveMode, archivedId?: string) => void
    create: (request: CreateTemplate) => Promise<void>
    creating: boolean
    settings: () => void
    clearError: () => void
    remove: () => void
    error: string
  } = $props()

  let draft = $state<Project>(
    untrack(() => ({
      ...project,
      mail: enableMail || project.mail,
      phpRuntime: project.phpRuntime ? { ...project.phpRuntime } : null,
    })),
  )
  untrack(() => {
    if (enableDatabase) toggleDatabase(enableDatabase, true)
  })
  const portFocus = untrack(() => focusDatabase ?? enableDatabase ??
    (focusPhp || enableMail ? undefined : busyDatabase(project, snapshot)))
  const fresh = $derived(!project.id)
  let automatic = $state(untrack(() => !project.id))
  const domain = $derived(automatic ? localDomain(draft.name) : draft.host)
  const host = $derived(domain.toLowerCase().trim())
  const site = $derived({ ...draft, host, aliases: normalizeAliases(draft.aliases) })
  const conflict = $derived(portConflict(site, snapshot, undefined, project))
  const launchConflict = $derived(portConflict(site, snapshot))
  let section = $state<AddressSection>('address')
  let validateAddress = $state(false)
  const addressError = $derived(validateAddress ? invalidAddress(site, snapshot, project) : '')
  let addressOpen = $state(
    untrack(() => {
      const busy = project.id === snapshot.selected && (snapshot.alternative || snapshot.httpsIssue)
      const web = { ...project, mail: false, mysql: false, postgresql: false }
      return !!busy || !!portConflict(web, snapshot)
    }),
  )
  const next = $derived({
    ...site,
    mysqlPort: draft.mysqlPort ?? null,
    postgresPort: draft.postgresPort ?? null,
    name: draft.name.trim(),
    root: draft.root.trim(),
    mailPort: draft.mail ? draft.mailPort : project.mailPort,
    httpsPort: draft.https ? draft.httpsPort : project.httpsPort,
  })
  const modeOnSave = $derived(projectSaveMode(project, next, snapshot))
  const restart = $derived(modeOnSave === 'restartPorts')
  let choosing = $state(false)
  let failure = $state('')
  let checking = $state(false)
  let lookupError = $state('')
  let retry = $state(0)
  let initialized = $state(false)
  let archived = $state.raw<Project | null>(null)
  const message = $derived(lookupError || failure || addressError || error)
  const databaseDisabled = $derived(disabled || checking || !!lookupError)
  const lookupRoot = $derived(fresh ? draft.root.trim() : '')
  const selectedLock = $derived(project.id === snapshot.selected ? !!snapshot.mysqlInitialized : undefined)

  function savedOptions(site: Project) {
    const { mysql, mariadb, postgresql, mysqlPort, postgresPort, phpRuntime } = site
    return { mysql, mariadb, postgresql, mysqlPort, postgresPort, phpRuntime }
  }

  let beforeArchive: ReturnType<typeof savedOptions> | undefined
  $effect(() => {
    const id = project.id
    const root = lookupRoot
    retry
    lookupError = ''
    checking = false
    initialized = false
    archived = null
    if (beforeArchive) {
      Object.assign(draft, beforeArchive)
      beforeArchive = undefined
    }
    if (id && selectedLock !== undefined) {
      initialized = selectedLock
      return
    }
    if (!id && !root) return
    // Avoid work on each keystroke and ignore results for a previous folder.
    checking = true
    let cancelled = false
    const timer = setTimeout(async () => {
      try {
        const [previous, locked] = await projectOptions(id, root)
        if (cancelled) return
        initialized = locked
        if (previous) {
          beforeArchive = savedOptions(draft)
          Object.assign(draft, savedOptions(previous))
          archived = previous
        }
      } catch (err) {
        if (!cancelled) lookupError = errorText(err)
      } finally {
        if (!cancelled) checking = false
      }
    }, id ? 0 : 180)
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
  })

  let mode = $state<'existing' | TemplateId>('existing')
  const options = [
    ['existing', 'Existing folder', 'folder-open'],
    ['wordpress', templateNames.wordpress, 'book-open'],
    ['joomla', templateNames.joomla, 'layout-dashboard'],
    ['php', templateNames.php, 'code-xml'],
  ] as const
  let catalog = $state.raw<TemplateCatalog>()
  let catalogError = $state('')
  const checks = $state<Partial<Record<TemplateId, VersionCheck>>>({})

  async function loadCatalog() {
    catalogError = ''
    try {
      catalog = await templateCatalog()
    } catch (err) {
      catalogError = errorText(err)
    }
  }

  async function refreshVersions(force = false) {
    const id = mode
    if (!catalog || id === 'existing' || id === 'php' || checks[id]?.checking) return
    // Opening a tab again should not start another request after a failure.
    if (!force && (!catalog[id].stale || checks[id])) return
    checks[id] = { checking: true }
    try {
      const updated = await refreshTemplateCatalog(id, force)
      catalog = mergeCatalog(catalog, updated, id)
      checks[id] = { checking: false }
    } catch (err) {
      checks[id] = { checking: false, error: errorText(err) || 'Could not check for versions.' }
    }
  }

  onMount(() => {
    if (fresh) void loadCatalog()
  })

  function toggleDatabase(id: (typeof databases)[number], enabled: boolean) {
    draft[id] = enabled
    if (id === 'mysql' && enabled && !project.id && draft.mariadb == null) {
      draft.mariadb = !!snapshot.settings.mariadbd && !snapshot.settings.mysqld
    }
    const key = databasePortKeys[id]
    if (enabled && !project[id] && (draft[key] == null || (!project.id && draft[key] === project[key]))) {
      const port = suggestedDatabasePorts(draft, snapshot, id)[key]
      draft[key] = port === snapshot.settings[key] ? null : port
    }
  }

  async function browse() {
    choosing = true
    failure = ''
    try {
      const path = await chooseRoot()
      if (path) {
        draft.root = path
        const parts = path.split(/[\\/]/).filter(Boolean)
        if (parts.at(-1) === 'public' && parts.length > 1) parts.pop()
        if (!draft.name.trim()) draft.name = parts.at(-1)?.slice(0, 90) ?? ''
      }
    } catch (err) {
      failure = errorText(err)
    } finally {
      choosing = false
    }
  }

  function submit(event: SubmitEvent) {
    event.preventDefault()
    if (databaseDisabled || choosing || conflict) return
    const { name, root } = next
    const others = snapshot.projects.filter((p) => p.id !== project.id)
    if (!root || !name) {
      failure = 'Enter a project name and choose its document root.'
    } else if (others.some((p) => p.name.toLowerCase() === name.toLowerCase())) {
      failure = 'Another project already uses this name.'
    } else {
      failure = ''
      validateAddress = true
      if (!addressError) save(next, modeOnSave, archived?.id)
      else {
        section = domainIssue(site, snapshot)?.section ?? 'address'
        addressOpen = true
      }
    }
  }
</script>

<Modal title={fresh ? 'Add project' : 'Project settings'} wide {dismiss} locked={creating}>
  {#if fresh && !creating}
    <div class="templates" role="group" aria-label="Project type">
      {#each options as [id, label, icon]}
        <button
          class="template"
          class:active={mode === id}
          aria-pressed={mode === id}
          disabled={disabled || choosing}
          onclick={() => {
            failure = ''
            clearError()
            mode = id
          }}
        >
          <Icon name={icon} />
          {label}
        </button>
      {/each}
    </div>
  {/if}
  {#if fresh && mode !== 'existing'}
    {#if catalog}
      {#key mode}
        <TemplateWizard
          template={mode}
          {catalog}
          check={checks[mode]}
          {refreshVersions}
          {project}
          {snapshot}
          {creating}
          {disabled}
          {error}
          {settings}
          {clearError}
          {create}
          {dismiss}
        />
      {/key}
    {:else if catalogError}
      <div class="alert" role="alert">
        <p class="grow break">{catalogError}</p>
        <button class="btn" onclick={loadCatalog}>Retry</button>
      </div>
    {:else}
      <div class="blank" role="status">Loading templates…</div>
    {/if}
  {:else}
    <form class:fresh class="editor" onsubmit={submit}>
      <div class="stack editor-fields">
        <div class="field">
          <label for="project-root">Document root</label>
          <div class="row">
            <input
              id="project-root"
              bind:value={draft.root}
              placeholder="Folder containing index.php"
              required
              {disabled}
            />
            <button
              class="btn"
              type="button"
              onclick={browse}
              disabled={disabled || choosing}
              data-focus={!enableMail && !portFocus && !focusPhp ? '' : undefined}
            >
              <Icon name="folder-open" size="sm" /> Browse
            </button>
          </div>
          <small>Choose the public folder when your project has one. Only run code you trust.</small>
        </div>
        <div class="between">
          <label class="field grow"
            >Project name
            <input bind:value={draft.name} maxlength="90" placeholder="My project" required {disabled} />
          </label>
          <label class="row meta pin">
            <input type="checkbox" bind:checked={draft.pinned} {disabled} />Pin to sidebar
          </label>
        </div>
        {#if archived}
          <small role="status" class="note break">Found {archived.name}. We’ve filled in its PHP and database settings. You can review them before adding the project.</small>
        {/if}
        <PhpPicker bind:draft bind:choosing {snapshot} disabled={databaseDisabled} {focusPhp} />
        <ProjectAddress bind:draft bind:automatic bind:section {project} {snapshot} {disabled} bind:open={addressOpen} />
        <div class="field">
          Start with Apache and PHP
          <div class="row wrap">
            {#each databases as id}
              <label class="choice">
                <input
                  type="checkbox"
                  checked={draft[id]}
                  onchange={(event) => toggleDatabase(id, event.currentTarget.checked)}
                  disabled={databaseDisabled}
                />
                {#if id === 'mysql'}
                  <Icon name="database" />
                  {draft.mysql || initialized
                    ? serviceName(id, draft)
                    : 'MySQL / MariaDB'}
                {:else}
                  <img src="/assets/{id}.svg" alt="" />
                  {serviceName(id, draft)}
                {/if}
              </label>
            {/each}
            <label class="choice">
              <input type="checkbox" bind:checked={draft.mail} {disabled} />
              <Icon name="mail" />Mail tester
            </label>
          </div>
        </div>
        {#if draft.mysql || draft.postgresql || portFocus}
          <DatabasePorts bind:draft project={archived ?? project} {snapshot} disabled={databaseDisabled} initialized={initialized || checking || !!lookupError} focus={portFocus} />
        {/if}
        {#if draft.mail}
          <div class="fields smtp">
            <small
              >Capture test messages in Mail. Apps using SMTP should send to 127.0.0.1 without encryption or
              authentication.</small
            >
            <label class="field"
              >SMTP port
              <input
                type="number"
                min="1024"
                max="65535"
                bind:value={draft.mailPort}
                data-focus={enableMail ? '' : undefined}
                required
                {disabled}
              />
            </label>
          </div>
        {/if}
      </div>
      <div class="editor-footer">
        {#if restart}
          <small class="note">Saving restarts the affected services for this project only.</small>
        {:else if modeOnSave === 'stop'}
          <small class="note">Saving stops only this project. Other sites stay online.</small>
        {:else if modeOnSave === 'php'}
          <small class="note">Only this site’s web server will restart. Databases stay online.</small>
        {/if}
        {#if message}
          <div role="alert" class="field-error break">{message}</div>
          {#if lookupError}<button class="text-btn" type="button" onclick={() => retry++}>Retry</button>{/if}
        {:else if conflict}
          <small role="status" class="note break">{conflict}</small>
        {:else if launchConflict}
          <small role="status" class="note break">{launchConflict} You can still save these changes.</small>
        {/if}
        <div class="dialog-bottom">
          {#if !fresh && snapshot.projects.length > 1}
            <button type="button" class="btn danger" onclick={remove} {disabled}>Remove</button>
          {/if}
          <button type="button" class="btn" onclick={dismiss} {disabled}>Cancel</button>
          <button class="btn primary" type="submit" disabled={choosing || databaseDisabled || !!conflict}>
            {disabled ? 'Saving…' : restart ? 'Save & restart' : modeOnSave === 'stop' ? 'Stop & save'
              : modeOnSave === 'php' ? 'Switch PHP' : fresh ? 'Add project' : 'Save changes'}
          </button>
        </div>
      </div>
    </form>
  {/if}
</Modal>

<style>
  .templates {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 8px;
  }
  .template {
    border: 1px solid var(--line);
    border-radius: 11px;
    padding: 12px 4px;
    font-size: 0.83rem;
    gap: 7px;
    flex-direction: column;
    color: var(--muted);
  }
  .template:hover {
    background: var(--hover);
  }
  .template.active {
    color: var(--accent-ink);
    background: var(--tint);
    border-color: var(--accent);
    font-weight: 620;
  }
  .editor.fresh {
    max-height: calc(90dvh - 184px);
  }
  @media (max-height: 640px) {
    .template {
      padding-block: 7px;
    }
    .editor.fresh {
      max-height: calc(90dvh - 174px);
    }
  }
  .editor {
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    max-height: calc(90dvh - 98px);
    min-height: 0;
    grid-template-columns: minmax(0, 1fr);
  }
  .editor-fields {
    grid-template-columns: minmax(0, 1fr);
    margin-inline: -8px -19px;
    overflow-y: auto;
    padding: 6px 19px 18px 8px;
    gap: 14px;
    scrollbar-width: thin;
  }
  .editor-footer {
    border-top: 1px solid var(--line);
    padding-top: 10px;
  }
  .editor-footer small {
    display: block;
  }
  .editor-footer .danger {
    margin-right: auto;
  }
  .pin {
    padding-top: 25px;
    margin-left: 12px;
  }
  .choice {
    white-space: nowrap;
  }
  .smtp {
    align-items: center;
  }
  @media (max-width: 490px) {
    .editor-fields {
      margin-right: -12px;
      padding-right: 12px;
    }
    .pin {
      margin-left: 0;
    }
  }
</style>
