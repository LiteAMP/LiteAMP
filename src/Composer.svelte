<script lang="ts">
  import { tick, untrack } from 'svelte'
  import {
    cancelComposer,
    composerStatus,
    composerTerminal,
    installComposer,
    runComposer,
    subscribeComposer,
    type ComposerStatus,
    type Project,
    type Snapshot,
  } from './api'
  import { copy, errorText, phpLabel } from './workspace'
  import Avatar from './Avatar.svelte'
  import Badge from './Badge.svelte'
  import Icon from './Icon.svelte'

  let {
    snapshot,
    project,
    active,
    disabled,
    working = $bindable(false),
    switchProject,
    editPhp,
    runtimes,
    extensions,
    notify,
  }: {
    snapshot: Snapshot
    project: Project
    active: boolean
    disabled: boolean
    working?: boolean
    switchProject: () => void
    editPhp: () => void
    runtimes: () => void
    extensions: () => void
    notify: (message: string) => void
  } = $props()

  const presets = [
    ['--version', 'Print the Composer and PHP versions.'],
    ['diagnose', 'Check PHP, network access and Composer settings.'],
    ['install', 'Install project dependencies using composer.lock when available.'],
    ['update', 'Update project dependencies and rewrite composer.lock.'],
    ['require', 'Add a package to composer.json. Enter its name, such as monolog/monolog.'],
    ['show', 'List installed packages and their versions.'],
    ['outdated', 'Check which packages have newer versions.'],
    ['validate', 'Check composer.json and its lock file for problems.'],
    ['audit', 'Check dependencies for known security advisories.'],
    ['dump-autoload', 'Rebuild the autoloader without updating dependencies.'],
  ] as const

  // Keep the last run in this window only. Capture its target before the user
  // can switch projects or edit PHP in another pane.
  type Run = {
    scope: string
    project: string
    php: string
    state: 'Running' | 'Completed' | 'Cancelled' | 'Failed'
    code?: number
    text: string
    truncated: boolean
  }
  const outputLimit = 96 * 1024
  let last = $state<Run>()
  let consoleNode = $state<HTMLElement>()
  let field = $state<HTMLInputElement>()
  let inspection = $state.raw<{ scope: string; status: ComposerStatus }>()
  let latest = $state<string | null>(null)
  let activity = $state<'' | 'install' | 'run'>('')
  let loading = $state(false)
  let checking = $state(false)
  let progress = $state<number>()
  let stopping = $state(false)
  let loadError = $state('')
  let failure = $state('')
  let command = $state('')
  let sequence = 0
  const scope = $derived(JSON.stringify([project.id, project.root, project.phpRuntime?.php ?? snapshot.settings.php]))
  const info = $derived(inspection?.scope === scope ? inspection.status : undefined)
  const installed = $derived(info?.installed)
  const update = $derived(installed && latest && latest.localeCompare(installed, 'en', { numeric: true }) > 0)
  const php = $derived(info?.version && info.version !== '—' ? 'PHP ' + info.version : phpLabel(project, snapshot))
  const otherProject = $derived(last && last.scope !== scope)
  const busy = $derived(disabled || working || loading)
  const trimmed = $derived(command.trim())
  const choices = $derived(presets.filter(([name]) => {
    if (name === 'require') return true
    const needsManifest = name !== '--version' && name !== 'diagnose'
    return needsManifest === info?.manifest
  }))
  const verb = $derived(trimmed.split(/\s/, 1)[0])
  const selected = $derived(presets.find(([name]) => name === verb))
  const incomplete = $derived(!trimmed || trimmed === 'require')
  const hint = $derived(selected?.[1] ?? 'Enter arguments only. For interactive prompts or shell commands, open the terminal.')

  $effect(() => {
    if (!active) return
    scope
    untrack(() => void inspect())
  })

  async function inspect(check = false) {
    const id = ++sequence
    const target = scope
    const changed = inspection?.scope !== target
    if (changed) {
      command = ''
      failure = ''
    }
    if (check) {
      failure = ''
      latest = null
    }
    loadError = ''
    checking = check
    loading = true
    try {
      const status = await composerStatus(project.id, check)
      if (sequence !== id || scope !== target) return
      if (changed || info?.directory !== status.directory || info.manifest !== status.manifest) {
        command = status.manifest ? 'validate' : '--version'
      }
      inspection = { scope: target, status }
      if (status.latest) latest = status.latest
    } catch (err) {
      if (sequence === id && scope === target) loadError = errorText(err)
    } finally {
      if (sequence === id) loading = checking = false
    }
  }

  function fill(name: string) {
    command = name === 'require' ? 'require ' : name
    field?.focus()
  }

  async function terminal() {
    failure = ''
    try {
      await composerTerminal(project.id)
    } catch (err) {
      failure = errorText(err)
    }
  }

  async function append(text: string) {
    if (!last || !text) return
    const follow = !consoleNode || consoleNode.scrollHeight - consoleNode.scrollTop - consoleNode.clientHeight < 20
    const combined = last.text + text
    last.truncated ||= combined.length > outputLimit
    last.text = combined.slice(-outputLimit)
    if (follow) {
      await tick()
      if (consoleNode) consoleNode.scrollTop = consoleNode.scrollHeight
    }
  }

  async function perform(kind: 'run' | 'install') {
    if (busy || !info || (kind === 'run' && (incomplete || !installed || info.phpIssue))) return
    const id = project.id
    const args = trimmed
    activity = kind
    working = true
    failure = ''
    stopping = false
    progress = undefined
    if (kind === 'run') {
      last = { scope, project: project.name, php, state: 'Running', text: '', truncated: false }
      await tick()
      if (active) consoleNode?.scrollIntoView({ block: 'nearest' })
    }
    let unsubscribe: (() => void) | undefined
    try {
      unsubscribe = await subscribeComposer((event) => {
        if (event.kind === 'download' && activity === 'install' && event.total) {
          progress = Math.round((event.received / event.total) * 100)
        } else if (event.kind === 'output' && activity === 'run') {
          void append(event.text)
        }
      })
      if (stopping) {
        if (kind === 'run' && last) last.state = 'Cancelled'
        return
      }
      if (kind === 'install') {
        latest = await installComposer()
        notify('Composer ' + latest + ' installed')
      } else if (last) {
        last.code = await runComposer(id, args)
        last.state = last.code === 0 ? 'Completed' : stopping ? 'Cancelled' : 'Failed'
      }
    } catch (err) {
      if (kind === 'run' && last) {
        last.state = stopping ? 'Cancelled' : 'Failed'
        if (!stopping) await append((last.text ? '\n' : '') + errorText(err))
      } else if (!stopping) failure = errorText(err)
    } finally {
      unsubscribe?.()
      working = false
      activity = ''
      stopping = false
      // Commands can create or remove the manifest and lock file.
      if (active) void inspect()
    }
  }

  async function cancel() {
    if (!working || stopping) return
    stopping = true
    try {
      await cancelComposer()
    } catch (err) {
      stopping = false
      failure = errorText(err)
    }
  }

  async function copyOutput() {
    try {
      await copy(last?.text ?? '')
      notify('Output copied')
    } catch (err) {
      notify(errorText(err))
    }
  }
</script>

{#snippet stop()}
  <button class="btn danger" type="button" onclick={cancel} disabled={stopping}>
    <Icon name="square" size="sm" />{stopping ? 'Stopping…' : 'Stop'}
  </button>
{/snippet}

{#if loadError}
  <div class="alert break" role="alert">
    <span class="grow">{loadError}</span>
    <button class="btn" disabled={loading} onclick={() => inspect()}>Retry</button>
  </div>
{/if}
{#if info || activity === 'install'}
  <section class="panel item tool" aria-label="Workspace Composer">
    <span class="avatar"><Icon name="package" size="lg" /></span>
    <div class="grow">
      <h3>Composer {installed ?? latest ?? '2'}</h3>
      {#if activity === 'install'}
        <p class="meta" role="status">
          {progress === undefined ? 'Finding the latest release…' : progress < 100 ? 'Downloading · ' + progress + '%' : 'Verifying download…'}
        </p>
        <progress aria-label="Composer download" max="100" value={progress}></progress>
      {:else if update}
        <p class="meta" role="status">Composer {latest} is available for this workspace.</p>
      {:else if installed}
        <p class="meta" role="status">{latest ? 'Up to date · ' : ''}Shared by all projects in this workspace.</p>
      {:else}
        <p class="meta">Install the latest stable release for all projects. LiteAMP verifies the download and keeps it in this workspace.</p>
      {/if}
    </div>
    {#if activity === 'install'}
      {@render stop()}
    {:else if !installed || update}
      <button class="btn" class:primary={!installed} disabled={busy} onclick={() => perform('install')}>
        <Icon name="download" size="sm" />{installed ? 'Update Composer' : 'Install Composer'}
      </button>
    {:else}
      <button class="btn" disabled={busy} onclick={() => inspect(true)}>
        <Icon name="refresh-cw" size="sm" />{checking ? 'Checking…' : 'Check for updates'}
      </button>
    {/if}
  </section>
{:else if loading}
  <p class="meta" role="status">Checking Composer…</p>
{/if}
{#if failure || info?.issue}
  <div class="alert break" role="alert">{failure || info?.issue}</div>
{/if}

{#if info}
  <div class="section-title">
    <h2>Project commands</h2>
    {#if installed}
      <div class="row">
        <button class="icon-btn" disabled={busy} onclick={() => inspect()}
          aria-label="Refresh project files and PHP" title="Refresh project files and PHP">
          <Icon name="refresh-cw" size="sm" />
        </button>
        <button class="btn" disabled={busy || !!info.phpIssue} onclick={terminal} title="Run interactive commands in this project">
          <Icon name="terminal" size="sm" />Open terminal
        </button>
      </div>
    {/if}
  </div>
  <section class="panel" aria-label="Project commands">
    <div class="context">
      <div class="row wrap">
        <button class="switch" title={project.name} aria-label="Switch project, currently {project.name}" onclick={switchProject} {disabled}>
          <Avatar {project} /><span class="ell">{project.name}</span><Icon name="chevron-down" size="sm" />
        </button>
        <button class="runtime" title={info.php} aria-label="Change PHP version for {project.name}" onclick={editPhp} disabled={busy}>
          <img src="/assets/php.svg" alt="" width="24" height="20" />{php}<Icon name="pencil" size="sm" />
        </button>
        <span class="manifest meta row">
          <Icon name={info.manifest && info.locked ? 'lock-keyhole' : 'file-code-2'} size="sm" />
          {!info.manifest ? 'No composer.json' : info.locked ? 'composer.lock' : 'composer.json'}
        </span>
      </div>
      <div class="path meta break row"><Icon name="folder" size="sm" />{info.directory}</div>
    </div>
    {#if activity === 'run' && otherProject}
      <p class="meta intro break">Composer is running for {last?.project}. Wait for it to finish or stop it below.</p>
    {:else if info.phpIssue}
      <div class="alert break php-issue" role="alert">
        <span class="grow">{info.phpIssue}</span>
        {#if /^(5\.|7\.[01]\.|7\.2\.[0-4]$)/.test(info.version)}
          <button class="btn" onclick={editPhp} disabled={busy}>Choose PHP</button>
        {:else if info.php && !snapshot.services.some((s) => s.id === 'php' && s.missing)}
          <button class="btn" onclick={extensions}>PHP extensions</button>
        {:else}
          <button class="btn" onclick={runtimes}>Set up PHP</button>
        {/if}
      </div>
    {:else if installed}
      <div class="editor">
        {#if !info.manifest}
          <p class="meta empty">Add a package with <code>require</code> or run <code>composer init</code> in the terminal to create composer.json.</p>
        {/if}
        <div class="row wrap presets" role="group" aria-label="Command presets">
          {#each choices as [name, description]}
            <button
              class="mono"
              title={description}
              aria-pressed={selected?.[0] === name}
              onclick={() => fill(name)}
              disabled={busy}
            >{name}</button>
          {/each}
        </div>
        <form class="row" onsubmit={(event) => { event.preventDefault(); void perform('run') }}>
          <label class="row grow mono">
            <Icon name="terminal" size="sm" />composer
            <input
              bind:this={field}
              value={command}
              oninput={(e) => (command = e.currentTarget.value.replace(/^\s*composer\s+/i, ''))}
              class="grow"
              aria-label="Composer arguments"
              placeholder="Enter a command"
              spellcheck="false"
              autocomplete="off"
              disabled={busy}
            />
          </label>
          {#if activity === 'run'}
            {@render stop()}
          {:else}
            <button class="btn primary" type="submit" disabled={busy || incomplete}>
              <Icon name="play" size="sm" />Run
            </button>
          {/if}
        </form>
        <p class="meta hint">{hint}</p>
        <p class="meta trust row"><Icon name="shield-check" size="sm" />Commands run without prompts. Only run scripts and plugins from projects you trust.</p>
      </div>
    {:else}
      <p class="meta intro">Install Composer to manage dependencies with this project's PHP version.</p>
    {/if}
  </section>
{/if}

{#if last}
  <section class="panel output" aria-label="Composer output">
    <div class="between wrap toolbar">
      <div class="row grow" role="status">
        <h3>{otherProject && !working ? 'Last output' : 'Output'}</h3>
        <Badge
          label={last.state === 'Failed' && last.code ? 'Exit ' + last.code : last.state}
          tone={last.state === 'Completed' ? 'on' : last.state === 'Running' ? 'busy' : 'warn'}
        />
        <span class="meta ell" title={last.project + ' · ' + last.php}>{last.project} · {last.php}</span>
      </div>
      <div class="row">
        {#if activity === 'run' && (otherProject || !info || info.phpIssue)}
          {@render stop()}
        {/if}
        <button class="icon-btn" title="Copy output" aria-label="Copy output" disabled={!last.text} onclick={copyOutput}>
          <Icon name="copy" size="sm" />
        </button>
        <button class="icon-btn" title="Clear output" aria-label="Clear output" disabled={working} onclick={() => (last = undefined)}>
          <Icon name="trash-2" size="sm" />
        </button>
      </div>
    </div>
    <pre bind:this={consoleNode} role="log" aria-label="Command output" aria-live="off">{#if last.truncated}<span>Showing the end of the output.{'\n'}</span>{/if}{last.text || (activity === 'run' ? 'Running…' : 'No output.')}</pre>
  </section>
{/if}

<style>
  .tool {
    flex-wrap: wrap;
  }
  .tool .grow {
    min-width: 176px;
  }
  .tool progress {
    width: min(270px, 100%);
    height: 7px;
    accent-color: var(--accent);
  }
  .section-title {
    flex-wrap: wrap;
  }
  .context,
  .editor,
  .intro {
    padding: 18px 22px;
  }
  .context {
    border-bottom: 1px solid var(--line);
  }
  .switch {
    max-width: 100%;
    font-size: 1.07rem;
    font-weight: 645;
    letter-spacing: -0.025em;
  }
  .switch:hover,
  .runtime:hover {
    color: var(--accent-ink);
  }
  .runtime {
    gap: 6px;
    padding: 6px 10px;
    background: var(--subtle);
    font-size: 0.84rem;
    border-radius: 8px;
  }
  .runtime :global(.icon),
  .switch > :global(.sm:last-child) {
    color: var(--muted);
  }
  .runtime :global(.icon) {
    width: 13px;
  }
  .manifest {
    margin-left: auto;
    gap: 6px;
  }
  .path {
    margin-top: 10px;
    user-select: text;
  }
  .php-issue {
    margin: 16px;
  }
  .presets {
    gap: 6px;
    margin-bottom: 14px;
  }
  .presets button {
    font-size: 0.84rem;
    font-weight: 500;
    padding: 6px 10px;
    border: 1px solid var(--line);
    border-radius: 7px;
    background-color: var(--surface);
  }
  .presets button[aria-pressed='true'],
  .presets button:hover:not(:disabled) {
    background: var(--tint);
    border-color: var(--purple-line);
    color: var(--accent-ink);
  }
  .empty {
    margin-bottom: 12px;
  }
  form label {
    padding-left: 13px;
    color: var(--accent-ink);
    font-size: 0.93rem;
    gap: 8px;
    border: 1px solid var(--line);
    background: var(--subtle);
    border-radius: 9px;
  }
  form label:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--tint);
  }
  form input {
    padding-inline: 0 9px;
    border: 0;
    background: transparent;
    outline: none;
  }
  form .btn {
    min-height: 44px;
    min-width: 91px;
  }
  .hint {
    margin-top: 9px;
  }
  .trust {
    margin-top: 15px;
    gap: 7px;
    font-size: 0.8rem;
  }
  .output {
    margin-top: 18px;
  }
  .toolbar {
    flex-wrap: wrap;
    padding: 10px 14px 10px 21px;
  }
  .toolbar .grow {
    min-width: 165px;
  }
  .toolbar .row:last-child {
    margin-left: auto;
    gap: 3px;
  }
  pre {
    min-height: 90px;
    max-height: clamp(160px, 32dvh, 550px);
    overflow-y: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    background: #1d1d2d;
    padding: 18px 22px;
    color: #eeeff8;
    color-scheme: dark;
    font-size: 0.875rem;
    line-height: 1.65;
    user-select: text;
  }
  pre span {
    color: #d9c9ff;
  }
  :global(:root[data-theme='dark']) pre {
    background: #11121b;
  }
  @media (max-width: 700px) {
    .context,
    .editor,
    .intro,
    pre {
      padding: 14px;
    }
    .tool .btn,
    .manifest {
      margin-left: 0;
    }
    .toolbar {
      padding-inline: 14px;
    }
    form .btn {
      min-width: 68px;
    }
  }
</style>
