<script lang="ts">
  import { onMount, untrack } from 'svelte'
  import {
    chooseRoot,
    templateCatalog,
    type Snapshot,
    type Project,
    type TemplateCatalog,
    type TemplateId,
    type CreateTemplate,
  } from './api'
  import {
    databases,
    errorText,
    invalidAddress,
    localDomain,
    serviceNames,
    templateNames,
  } from './workspace'
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import ProjectAddress from './ProjectAddress.svelte'
  import TemplateWizard from './TemplateWizard.svelte'

  let {
    project,
    snapshot,
    enableMail = false,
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
    disabled: boolean
    dismiss: () => void
    save: (project: Project, stopFirst: boolean) => void
    create: (request: CreateTemplate, stopFirst: boolean) => Promise<void>
    creating: boolean
    settings: () => void
    clearError: () => void
    remove: () => void
    error: string
  } = $props()

  let draft = $state(untrack(() => ({ ...project, mail: enableMail || project.mail })))
  const fresh = $derived(!project.id)
  let automatic = $state(untrack(() => !project.id))
  const domain = $derived(automatic ? localDomain(draft.name) : draft.host)
  const host = $derived(domain.toLowerCase().trim())
  const mustStop = $derived(
    snapshot.services.some((s) => s.running) &&
      (fresh ||
        (snapshot.selected === project.id &&
          (draft.root !== project.root ||
            host !== project.host ||
            draft.port !== project.port ||
            draft.https !== project.https ||
            (draft.https && draft.httpsPort !== project.httpsPort) ||
            draft.mail !== project.mail ||
            (draft.mail && draft.mailPort !== project.mailPort) ||
            draft.mysql !== project.mysql ||
            draft.postgresql !== project.postgresql))),
  )
  let choosing = $state(false)
  let failure = $state('')
  const message = $derived(failure || error)

  let mode = $state<'existing' | TemplateId>('existing')
  const options = [
    ['existing', 'Existing folder', 'folder-open'],
    ['wordpress', templateNames.wordpress, 'book-open'],
    ['joomla', templateNames.joomla, 'layout-dashboard'],
    ['php', templateNames.php, 'code-xml'],
  ] as const
  let catalog = $state.raw<TemplateCatalog>()
  let catalogError = $state('')

  async function loadCatalog() {
    catalogError = ''
    try {
      catalog = await templateCatalog()
    } catch (err) {
      catalogError = errorText(err)
    }
  }

  onMount(() => {
    if (fresh) void loadCatalog()
  })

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
    if (disabled || choosing) return
    const name = draft.name.trim()
    const root = draft.root.trim()
    const next = {
      ...draft,
      name,
      root,
      host,
      mailPort: draft.mail ? draft.mailPort : project.mailPort,
      httpsPort: draft.https ? draft.httpsPort : project.httpsPort,
    }
    const others = snapshot.projects.filter((p) => p.id !== project.id)
    if (!root || !name) {
      failure = 'Enter a project name and choose its document root.'
    } else if (others.some((p) => p.name.toLowerCase() === name.toLowerCase())) {
      failure = 'Another project already uses this name.'
    } else {
      failure = invalidAddress(next, snapshot)
      if (!failure) save(next, mustStop)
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
              data-focus={!enableMail ? '' : undefined}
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
        <ProjectAddress bind:draft bind:automatic {project} {snapshot} {disabled} />
        <div class="field">
          Start with Apache and PHP
          <div class="row wrap">
            {#each databases as id}
              <label class="choice">
                <input type="checkbox" bind:checked={draft[id]} {disabled} />
                <img src="/assets/{id}.svg" alt="" />
                {serviceNames[id]}
              </label>
            {/each}
            <label class="choice">
              <input type="checkbox" bind:checked={draft.mail} {disabled} />
              <Icon name="mail" />Mail tester
            </label>
          </div>
        </div>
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
        {#if mustStop}
          <small class="note"
            >This change will stop the running services. Your files and databases will stay in place.</small
          >
        {/if}
        {#if message}<div role="alert" class="field-error break">{message}</div>{/if}
        <div class="dialog-bottom">
          {#if !fresh && snapshot.projects.length > 1}
            <button type="button" class="btn danger" onclick={remove} {disabled}>Remove</button>
          {/if}
          <button type="button" class="btn" onclick={dismiss} {disabled}>Cancel</button>
          <button class="btn primary" type="submit" disabled={choosing || disabled}>
            {disabled ? 'Saving…' : mustStop ? 'Stop & save' : fresh ? 'Add project' : 'Save changes'}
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
