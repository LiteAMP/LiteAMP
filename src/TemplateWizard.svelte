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
    domainIssue,
    errorText,
    invalidAddress,
    localDomain,
    missingRuntimes,
    normalizeAliases,
    phpLabel,
    projectPhp,
    serviceName,
    siteUrl,
    templateNames,
    type AddressSection,
  } from './workspace'
  import {
    phpCompatibility,
    phpRange,
    releaseLabel,
    selectedRelease,
    type TemplateRelease,
    type VersionCheck,
  } from './templateVersions'
  import Icon from './Icon.svelte'
  import PhpPicker from './PhpPicker.svelte'
  import DatabasePorts from './DatabasePorts.svelte'
  import ProjectAddress from './ProjectAddress.svelte'

  let {
    template,
    catalog,
    check,
    refreshVersions,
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
    check?: VersionCheck
    refreshVersions: (force?: boolean) => void
    snapshot: Snapshot
    project: Project
    creating: boolean
    disabled: boolean
    error: string
    create: (request: CreateTemplate) => Promise<void>
    clearError: () => void
    dismiss: () => void
    settings: () => void
  } = $props()

  const cms = $derived(template !== 'php')
  const name = $derived(templateNames[template])
  const releases = $derived(catalog.templates.filter((item) => item.id === template))
  const status = $derived(template === 'php' ? undefined : catalog[template])
  const checked = $derived(status?.checkedAt ? new Date(status.checkedAt * 1000) : undefined)
  const fresh = $derived(!status?.stale && !check?.error)
  let selected = $state.raw<TemplateRelease>()
  const entry = $derived(selectedRelease(releases, selected))
  const version = $derived(entry?.version ?? '')
  let draft = $state<Project>(
    untrack(() => ({
      ...project,
      mysql: cms,
      mariadb: cms && (project.mariadb ?? (!!snapshot.settings.mariadbd && !snapshot.settings.mysqld)),
      postgresql: false,
      mail: true,
    })),
  )
  const engine = $derived(serviceName('mysql', draft))
  let parent = $state(untrack(() => catalog.parent))
  let customFolder = $state<string>()
  let automatic = $state(true)
  let addressOpen = $state(false)
  let section = $state<AddressSection>('address')
  let validateAddress = $state(false)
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
  const site = $derived({ ...draft, host, aliases: normalizeAliases(draft.aliases) })
  const addressError = $derived(validateAddress ? invalidAddress(site, snapshot) : '')
  const url = $derived(siteUrl(site))
  const separator = $derived(snapshot.platform === 'windows' ? '\\' : '/')
  const destination = $derived(parent.trim().replace(/[\\/]+$/, '') + separator + folder)
  // The picker also accepts a trusted custom build outside the installed list.
  const missing = $derived(missingRuntimes(draft, snapshot).filter((runtime) => runtime !== 'PHP'))
  const compatibility = $derived(
    cms && entry ? phpCompatibility(entry, projectPhp(draft, snapshot)?.version) : undefined,
  )
  const blocked = $derived(
    disabled || choosing || missing.length > 0 || !entry || compatibility === 'incompatible',
  )
  const phaseLabels = {
    download: 'Downloading the release',
    verify: 'Verifying the download',
    extract: 'Unpacking site files',
    database: 'Preparing the database',
    configure: 'Configuring your site',
    start: 'Starting services',
  }
  const cancellable = $derived(transfer && transfer.phase !== 'configure' && transfer.phase !== 'start')

  onMount(() => {
    if (cms) refreshVersions()
    const listener = subscribeTemplate((event) => {
      if (creating) transfer = event
    }).catch(() => undefined)
    return () => {
      listener.then((unlisten) => unlisten?.())
      password = ''
    }
  })

  // Follow the newest release until the user starts editing. A check can
  // finish even while the administrator form is open.
  function keepVersion() {
    selected ??= entry
  }

  function chooseVersion(next: string) {
    selected = releases.find((release) => release.version === next) ?? entry
    clearError()
  }

  function size(bytes: number) {
    return (bytes / 1e6).toFixed(1) + ' MB'
  }

  async function browse() {
    keepVersion()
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
    keepVersion()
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
      ...site,
      name: projectName,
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
      validateAddress = true
      if (addressError) {
        section = domainIssue(site, snapshot)?.section ?? 'address'
        addressOpen = true
        return
      }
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
      version,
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
      await create(request)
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
  <form class="wizard" oninput={keepVersion} onsubmit={submit} autocomplete="off">
    <div class="wizard-fields stack" bind:this={fields}>
      <div class="between heading">
        <div class="row">
          <h3>{account ? 'Administrator account' : cms ? name + ' site' : 'New PHP project'}</h3>
          {#if cms}<span class="meta">Step {account ? '2' : '1'} of 2</span>{/if}
        </div>
        {#if cms && !account}
          <div class="row check">
            <small role="status" class:note={!!check?.error} title={check?.error || checked?.toLocaleString()}>
              {#if check?.checking}
                Checking versions…
              {:else if check?.error}
                Check failed · {checked ? 'Saved list' : 'Built-in list'}
              {:else if checked}
                Checked {checked.toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })}
              {:else}
                Built-in versions
              {/if}
            </small>
            <button
              type="button"
              class="text-btn"
              aria-label={check?.error ? 'Retry version check' : 'Refresh ' + name + ' versions'}
              title={'Check for new ' + name + ' versions'}
              onclick={() => refreshVersions(true)}
              disabled={disabled || choosing || check?.checking}
            >
              <Icon name="refresh-cw" size="sm" />{check?.error ? 'Retry' : 'Refresh'}
            </button>
          </div>
        {/if}
      </div>
      {#if missing.length}
        <div class="alert">
          <p class="grow">Set up {new Intl.ListFormat('en').format(missing)} before creating this site.</p>
          <button type="button" class="btn" onclick={settings}>Set up runtimes</button>
        </div>
      {/if}
      {#if !entry}
        <div class="field-error" role="alert">
          This template is unavailable. Choose another project type.
        </div>
      {:else if account}
        <div class="box summary">
          <strong class="break">{draft.name}</strong>
          <span class="meta break">{url} · {name} {entry.version} · {phpLabel(draft, snapshot)} · {engine}</span>
          {#if compatibility === 'incompatible'}
            <small class="note" role="alert">Go back to select {phpRange(entry)} for this site.</small>
          {/if}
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
        {#if cms}
          <div class="identity versions" onfocusin={keepVersion}>
            <div class="field">
              <label for="cms-version">{name} version</label>
              <select
                id="cms-version"
                aria-describedby="release-info"
                value={version}
                disabled={disabled || choosing}
                onchange={(e) => chooseVersion(e.currentTarget.value)}
                required
              >
                {#each releases as release (release.version)}
                  <option value={release.version}>{releaseLabel(release, releases[0], fresh)}</option>
                {/each}
                {#if !releases.includes(entry)}
                  <option value={version}>{version} · Selected earlier</option>
                {/if}
              </select>
            </div>
            <PhpPicker bind:draft bind:choosing {snapshot} {disabled} release={entry} {compatibility} required />
          </div>
          <small class="description release" id="release-info" role="status">
            <span class="row"><Icon name="download" size="sm" />{size(entry.size)}</span>
            {#if compatibility !== 'incompatible'}
              <span class="row"><Icon name="code-xml" size="sm" />{phpRange(entry)}</span>
            {/if}
          </small>
          <div class="between row wrap database-choice">
            <span class="row" id="engine-label"><Icon name="database" size="sm" />Private database</span>
            <div class="tabs" role="group" aria-labelledby="engine-label">
              <button type="button" aria-pressed={!draft.mariadb} {disabled} onclick={() => (draft.mariadb = false)}>MySQL</button>
              <button type="button" aria-pressed={!!draft.mariadb} {disabled} onclick={() => (draft.mariadb = true)}>MariaDB</button>
            </div>
          </div>
        {:else}
          <p class="meta description">Start with a plain PHP page. No database or external download required.</p>
        {/if}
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
          <small>Choose an existing folder. LiteAMP creates a new subfolder for the project.</small>
        </div>
        {#if !cms}
          <PhpPicker bind:draft bind:choosing {snapshot} {disabled} required />
        {/if}
        <ProjectAddress {project} bind:draft bind:automatic bind:section {snapshot} {disabled} bind:open={addressOpen}>
          {#if cms}
            <DatabasePorts bind:draft {project} {snapshot} {disabled} expanded />
          {/if}
        </ProjectAddress>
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
      {#if error || failure || addressError}
        <div class="field-error break" role="alert">{failure || addressError || error}</div>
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
  .heading {
    flex-wrap: wrap;
  }
  .check button {
    gap: 5px;
    font-size: 0.83rem;
  }
  .description {
    margin-top: -9px;
    font-size: 0.84rem;
  }
  .release {
    display: flex;
    gap: 5px 18px;
    flex-wrap: wrap;
    margin-top: -5px;
  }
  .release .row {
    gap: 6px;
  }
  .database-choice {
    font-weight: 550;
    font-size: 0.87rem;
  }
  .destination {
    color: var(--accent-ink);
    font-size: 0.84rem;
    user-select: text;
  }
  .identity {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
    align-items: end;
  }
  .versions {
    align-items: start;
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
