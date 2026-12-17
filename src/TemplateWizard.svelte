<script lang="ts">
  import { onMount, tick, untrack } from 'svelte'
  import {
    cancelTemplate,
    chooseParent,
    subscribeTemplate,
    type Project,
    type Snapshot,
    type TemplateCatalog,
    type TemplateId,
    type CreateTemplate,
    type TemplateProgress,
  } from './api'
  import {
    copy,
    errorText,
    invalidAddress,
    localDomain,
    missingRuntimes,
    siteUrl,
    templateNames,
  } from './workspace'
  import Icon from './Icon.svelte'
  import ProjectAddress from './ProjectAddress.svelte'

  let {
    template,
    catalog,
    snapshot,
    project,
    creating,
    disabled,
    error,
    create,
    clearError,
    dismiss,
    settings,
  }: {
    template: TemplateId
    catalog: TemplateCatalog
    snapshot: Snapshot
    project: Project
    creating: boolean
    disabled: boolean
    error: string
    create: (request: CreateTemplate, stopFirst: boolean) => Promise<void>
    clearError: () => void
    dismiss: () => void
    settings: () => void
  } = $props()

  const cms = $derived(template !== 'php')
  const name = $derived(templateNames[template])
  const entry = $derived(catalog.templates.find((item) => item.id === template))
  const running = $derived(snapshot.services.some((s) => s.running))
  let draft = $state(untrack(() => ({ ...project, mysql: cms, postgresql: false, mail: true })))
  let parent = $state(untrack(() => catalog.parent))
  let customFolder = $state<string>()
  let automatic = $state(true)
  let addressOpen = $state(false)
  let account = $state(false)
  let admin = $state('')
  let email = $state('admin@example.test')
  let password = $state('')
  let reveal = $state(false)
  let copied = $state(false)
  let choosing = $state(false)
  let failure = $state('')
  let transfer = $state.raw<TemplateProgress>()
  let cancelling = $state(false)
  let submitted = $state(false)
  let fields = $state<HTMLDivElement>()
  const slug = $derived(localDomain(draft.name).split('.')[0])
  const folder = $derived(customFolder ?? slug)
  const host = $derived((automatic ? localDomain(draft.name) : draft.host).toLowerCase().trim())
  const url = $derived(siteUrl({ ...draft, host }))
  const separator = $derived(snapshot.platform === 'windows' ? '\\' : '/')
  const destination = $derived(parent.trim().replace(/[\\/]+$/, '') + separator + folder)
  const missing = $derived(missingRuntimes(draft, snapshot))
  const blocked = $derived(disabled || choosing || missing.length > 0 || !entry)
  const phaseLabels = {
    download: 'Downloading the release',
    verify: 'Verifying the download',
    extract: 'Unpacking site files',
    database: 'Preparing MySQL',
    configure: 'Configuring your site',
    start: 'Starting services',
  }
  const cancellable = $derived(transfer && transfer.phase !== 'configure' && transfer.phase !== 'start')

  onMount(() => {
    const listener = subscribeTemplate((event) => {
      if (creating) transfer = event
    }).catch(() => undefined)
    return () => {
      listener.then((unlisten) => unlisten?.())
      password = ''
    }
  })

  function size(bytes: number) {
    return (bytes / 1e6).toFixed(1) + ' MB'
  }

  async function browse() {
    choosing = true
    failure = ''
    try {
      const path = await chooseParent()
      if (path) parent = path
    } catch (err) {
      failure = errorText(err)
    } finally {
      choosing = false
    }
  }

  function generate() {
    // 64 characters allow each random byte to select a character uniformly.
    const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-'
    let generated
    do {
      generated = Array.from(crypto.getRandomValues(new Uint8Array(24)), (b) => alphabet[b & 63]).join('')
    } while (!/[A-Z]/.test(generated) || !/[a-z]/.test(generated) || !/[0-9]/.test(generated))
    copied = false
    password = generated
    failure = ''
  }

  async function copyPassword() {
    try {
      await copy(password)
      copied = true
      failure = ''
    } catch (err) {
      failure = errorText(err)
    }
  }

  async function step(toAccount: boolean) {
    clearError()
    failure = ''
    reveal = false
    password = ''
    copied = false
    account = toAccount
    await tick()
    if (fields) {
      fields.scrollTop = 0
      fields.querySelector<HTMLInputElement>('input')?.focus()
    }
  }

  async function cancel() {
    if (cancelling || !cancellable) return
    cancelling = true
    try {
      await cancelTemplate()
    } catch (err) {
      failure = errorText(err)
      cancelling = false
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault()
    if (blocked || creating) return
    clearError()
    failure = ''
    const projectName = draft.name.trim()
    const next = {
      ...draft,
      name: projectName,
      host,
      root: '',
      id: '',
      mysql: cms,
      postgresql: false,
      httpsPort: draft.https ? draft.httpsPort : project.httpsPort,
      mailPort: draft.mail ? draft.mailPort : project.mailPort,
    }
    if (!projectName || !parent.trim()) {
      failure = 'Enter the project name and choose a parent folder.'
    } else if (snapshot.projects.some((p) => p.name.toLowerCase() === projectName.toLowerCase())) {
      failure = 'Another project already uses this name.'
    } else if (!/^[A-Za-z0-9_-]{1,64}$/.test(folder)) {
      failure = 'Use 1–64 letters, numbers, hyphens or underscores for the folder name.'
    } else if (/^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])$/i.test(folder)) {
      failure = 'That folder name is reserved. Choose another name.'
    } else {
      failure = invalidAddress(next, snapshot)
      if (failure) addressOpen = true
    }
    if (failure) return
    if (cms && !account) {
      await step(true)
      return
    }
    if (cms) {
      if (!/^[a-zA-Z][a-zA-Z0-9_-]{2,29}$/.test(admin.trim())) {
        failure =
          'Use a 3–30 character username starting with a letter. Add only letters, digits, hyphens or underscores.'
        return
      }
      if (
        Array.from(password).length < 12 ||
        new TextEncoder().encode(password).length > 72 ||
        password !== password.trim() ||
        /\p{Cc}/u.test(password) ||
        !/[A-Za-z]/.test(password) ||
        !/[0-9]/.test(password)
      ) {
        failure =
          'Use at least 12 characters and at most 72 UTF-8 bytes, with letters and numbers. Remove leading or trailing spaces and control characters.'
        return
      }
    }
    transfer = undefined
    cancelling = false
    submitted = true
    reveal = false
    const request = {
      template,
      project: next,
      parent: parent.trim(),
      folder,
      admin: cms ? admin.trim() : '',
      email: cms ? email.trim() : '',
      password: cms ? password : '',
    }
    password = ''
    copied = false
    try {
      await create(request, running)
    } finally {
      request.password = ''
    }
  }
</script>

{#if creating}
  <div class="building" role="status">
    <span class="avatar"><Icon name="rocket" size="lg" /></span>
    <h3 class="break">Creating {draft.name}</h3>
    <p>
      {cancelling
        ? 'Cancelling…'
        : transfer
          ? phaseLabels[transfer.phase] + '…'
          : 'Preparing your project…'}
    </p>
    {#if transfer?.phase === 'download' && transfer.total > 0}
      <progress aria-label="Site download" max={transfer.total} value={transfer.received}></progress>
      <small>{size(transfer.received)} of {size(transfer.total)}</small>
    {:else if transfer?.phase === 'extract' && transfer.total > 1}
      <progress aria-label="Unpacking site files" max={transfer.total} value={transfer.received}></progress>
      <small>{transfer.received.toLocaleString()} of {transfer.total.toLocaleString()} files</small>
    {:else}
      <progress aria-label="Creating project"></progress>
    {/if}
    {#if failure}<div role="alert" class="field-error break">{failure}</div>{/if}
    {#if cancellable}
      <button class="btn" onclick={cancel} disabled={cancelling}>Cancel setup</button>
    {:else}
      <small>Keep LiteAMP open while setup finishes.</small>
    {/if}
  </div>
{:else}
  <form class="wizard" onsubmit={submit} autocomplete="off">
    <div class="wizard-fields stack" bind:this={fields}>
      <div class="between">
        <h3>{account ? 'Administrator account' : cms ? name + ' site' : 'New PHP project'}</h3>
        {#if cms}<span class="meta">Step {account ? '2' : '1'} of 2</span>{/if}
      </div>
      {#if !entry}
        <div class="field-error" role="alert">
          This template is unavailable. Choose another project type.
        </div>
      {:else if missing.length}
        <div class="alert">
          <p class="grow">Set up {new Intl.ListFormat('en').format(missing)} before creating this site.</p>
          <button type="button" class="btn" onclick={settings}>Set up runtimes</button>
        </div>
      {:else if account}
        <div class="box summary">
          <strong class="break">{draft.name}</strong>
          <span class="meta break">{url} · {name} {entry.version} · MySQL</span>
        </div>
        <div class="identity">
          <label class="field"
            >Admin username
            <input
              type="text"
              autocomplete="off"
              bind:value={admin}
              placeholder="siteeditor"
              minlength="3"
              maxlength="30"
              autocapitalize="none"
              spellcheck="false"
              required
              {disabled}
            />
          </label>
          <label class="field"
            >Admin email
            <input
              type="email"
              maxlength="100"
              autocomplete="off"
              bind:value={email}
              placeholder="admin@example.test"
              autocapitalize="none"
              required
              {disabled}
            />
          </label>
        </div>
        <div class="field">
          <div class="between">
            <label for="admin-pass">Admin password</label>
            <button class="text-btn" type="button" onclick={generate} {disabled}>
              <Icon name="refresh-cw" size="sm" />Generate password
            </button>
          </div>
          <div class="row">
            <input
              id="admin-pass"
              type={reveal ? 'text' : 'password'}
              bind:value={password}
              autocomplete="new-password"
              oninput={() => (copied = false)}
              minlength="12"
              maxlength="72"
              spellcheck="false"
              autocapitalize="none"
              required
              {disabled}
              placeholder="12+ characters, letters and numbers"
            />
            <button
              type="button"
              class="btn sq"
              aria-label={reveal ? 'Hide password' : 'Reveal password'}
              onclick={() => (reveal = !reveal)}
              {disabled}><Icon name={reveal ? 'eye-off' : 'eye'} size="sm" /></button
            >
            <button
              type="button"
              class="btn"
              disabled={!password || disabled}
              aria-label="Copy admin password"
              onclick={copyPassword}
            >
              <Icon name={copied ? 'check' : 'copy'} size="sm" />{copied ? 'Copied' : 'Copy'}
            </button>
          </div>
          <small
            >Use a unique login and save the password before continuing. LiteAMP can’t recover it.</small
          >
        </div>
        <small>
          The default email is for local testing. A separately configured mail service can still send real
          emails.
        </small>
      {:else}
        <p class="meta description">
          {#if cms}
            LiteAMP downloads {name}
            {entry.version} ({size(entry.size)}) and sets up a private MySQL database.
          {:else}
            Start with a plain PHP page. No database or external download required.
          {/if}
        </p>
        <div class="identity">
          <label class="field"
            >{cms ? 'Site name' : 'Project name'}
            <input bind:value={draft.name} placeholder="My project" maxlength="90" required {disabled} />
          </label>
          <label class="field"
            >New folder name
            <input
              value={folder}
              oninput={(e) => (customFolder = e.currentTarget.value)}
              placeholder="my-project"
              autocapitalize="none"
              spellcheck="false"
              maxlength="64"
              required
              {disabled}
            />
          </label>
        </div>
        <div class="field">
          <label for="template-parent">Parent folder</label>
          <div class="row">
            <input
              id="template-parent"
              bind:value={parent}
              placeholder="Choose a folder"
              required
              {disabled}
            />
            <button class="btn" type="button" onclick={browse} disabled={disabled || choosing}>
              <Icon name="folder-open" size="sm" />Browse
            </button>
          </div>
          {#if folder && parent.trim()}<code class="destination break">{destination}</code>{/if}
          <small
            >The parent must exist. LiteAMP creates a new folder and won’t overwrite an existing one.</small
          >
        </div>
        <details bind:open={addressOpen}>
          <summary>
            <div class="row">
              <Icon name="globe" size="sm" />
              <div class="grow">
                <span class="ell" title={url}>{url}</span>
                <small>Domain, ports &amp; HTTPS</small>
              </div>
              <Icon name={addressOpen ? 'chevron-down' : 'chevron-right'} size="sm" />
            </div>
          </summary>
          <ProjectAddress {project} bind:draft bind:automatic {snapshot} {disabled} />
        </details>
        <div class="preferences row wrap">
          <label class="row meta"
            ><input type="checkbox" bind:checked={draft.pinned} {disabled} />Pin to sidebar</label
          >
          <label class="row meta"
            ><input type="checkbox" bind:checked={draft.mail} {disabled} />Mail tester</label
          >
          {#if draft.mail}
            <label class="row meta"
              >SMTP port
              <input type="number" required min="1024" max="65535" bind:value={draft.mailPort} {disabled} />
            </label>
          {/if}
        </div>
      {/if}
    </div>
    <div class="footer">
      {#if error || failure}
        <div class="field-error break" role="alert">{failure || error}</div>
      {/if}
      {#if running && (!cms || account)}
        <small class="note">Creating this site stops the current project first.</small>
      {/if}
      <div class="dialog-bottom">
        {#if account}
          <button type="button" class="btn back" onclick={() => step(false)} {disabled}>Back</button>
        {/if}
        <button type="button" class="btn" onclick={dismiss} {disabled}>Cancel</button>
        <button class="btn primary" type="submit" disabled={blocked}>
          {cms && !account
            ? 'Continue'
            : submitted
              ? 'Retry setup'
              : running
                ? 'Stop & create'
                : cms
                  ? 'Create site'
                  : 'Create project'}
          <Icon name={cms && !account ? 'chevron-right' : 'rocket'} size="sm" />
        </button>
      </div>
    </div>
  </form>
{/if}

<style>
  .wizard {
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    max-height: calc(90dvh - 184px);
    min-height: 0;
    grid-template-columns: minmax(0, 1fr);
  }
  .wizard-fields {
    grid-template-columns: minmax(0, 1fr);
    margin-inline: -8px -19px;
    overflow-y: auto;
    padding: 6px 19px 16px 8px;
    gap: 14px;
    scrollbar-width: thin;
  }
  .footer {
    border-top: 1px solid var(--line);
    padding-top: 10px;
  }
  .footer .back {
    margin-right: auto;
  }
  .description {
    margin-top: -9px;
    font-size: 0.84rem;
  }
  .destination {
    color: var(--accent-ink);
    font-size: 0.84rem;
    user-select: text;
  }
  .identity {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
    align-items: end;
  }
  .summary {
    display: grid;
    gap: 3px;
    padding: 12px 14px;
    font-size: 0.9rem;
  }
  .preferences {
    gap: 12px 22px;
  }
  .preferences input[type='number'] {
    width: 95px;
    min-height: 36px;
    font-size: 0.86rem;
    padding: 6px 10px;
  }
  details {
    min-width: 0;
  }
  summary {
    cursor: pointer;
    list-style: none;
    padding: 10px 13px;
    background: var(--subtle);
    border-radius: 10px;
    font-size: 0.89rem;
    font-weight: 570;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary .row {
    gap: 12px;
  }
  summary span,
  summary small {
    display: block;
  }
  summary small {
    font-weight: 430;
  }
  summary:hover {
    color: var(--accent-ink);
  }
  .alert {
    margin-top: 0;
  }
  .building {
    display: grid;
    text-align: center;
    justify-items: center;
    gap: 14px;
    padding: 22px 0;
  }
  .building .avatar {
    width: 50px;
    height: 50px;
    border-radius: 16px;
  }
  progress {
    accent-color: var(--accent);
    height: 7px;
    border: none;
    width: 75%;
  }
  @media (max-height: 640px) {
    .wizard {
      max-height: calc(90dvh - 174px);
    }
  }
  @media (max-width: 490px) {
    .identity {
      grid-template-columns: 1fr;
    }
    .wizard-fields {
      margin-right: -12px;
      padding-right: 12px;
    }
  }
</style>
