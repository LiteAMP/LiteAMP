<script lang="ts">
  import { untrack } from 'svelte'
  import { chooseDiscoveryRoot, discoverProjects, type Discovery, type Project } from './api'
  import { errorText, siteUrl } from './workspace'
  import Icon from './Icon.svelte'

  let {
    root, registered, disabled, save,
    open = $bindable(false), count = $bindable(0), scanError = $bindable(false),
  }: {
    root: string
    registered: number
    disabled: boolean
    save: (sites: Project[] | null) => Promise<boolean>
    open: boolean
    count: number
    scanError: boolean
  } = $props()

  let result = $state.raw<Discovery>()
  let selected = $state<string[]>([])
  let scanning = $state(false)
  let saving = $state(false)
  let issue = $state('')
  const busy = $derived(disabled || scanning || saving)
  const sites = $derived(result?.candidates ?? [])
  const all = $derived(sites.length > 0 && selected.length === sites.length)
  const folder = $derived(result?.root || root)
  let generation = 0

  function show(found?: Discovery) {
    result = found
    selected = []
    count = found?.candidates.length ?? 0
    scanError = false
    issue = ''
  }

  async function scan(choose = false) {
    if (scanning || saving || (!choose && !root)) return
    const id = ++generation
    scanning = true
    try {
      const next = await (choose ? chooseDiscoveryRoot() : discoverProjects())
      if (id === generation && next) show(next)
    } catch (err) {
      if (id !== generation) return
      if (!choose) show()
      scanError = true
      issue = errorText(err)
    } finally {
      if (id === generation) scanning = false
    }
  }

  // No startup crawl, file watcher or polling. Only scan a chosen folder on
  // the Projects page. A focus change must never replace an active selection.
  $effect(() => {
    const path = root
    const size = registered
    untrack(() => {
      if (!path) show()
      else if (!scanning && !saving && size > 0) void scan()
    })
  })
  function onFocus() {
    if (root && !busy && !selected.length && !document.querySelector('dialog[open]')) void scan()
  }

  async function apply(turnOff = false) {
    if (busy) return
    const chosen = sites.filter(({ project }) => selected.includes(project.root)).map(({ project }) => project)
    if (!turnOff && !chosen.length) return
    saving = true
    const ok = await save(turnOff ? null : chosen)
    saving = false
    if (!ok) return
    show()
    open = false
    if (!turnOff) await scan()
  }
</script>

<svelte:window onfocus={onFocus} />
<section id="project-discovery" class="panel" hidden={!open} aria-label="Project discovery">
  {#if open}
    <div class="row wrap head">
      <div class="tile"><Icon name="folder-open" /></div>
      <div class="grow">
        <h3>{folder ? 'Sites folder' : 'Find existing sites'}</h3>
        <p class="meta break">{folder || 'Choose a parent folder to discover local PHP, WordPress, Joomla and static sites.'}</p>
      </div>
      <div class="row wrap tools">
        {#if folder}
          <button class="text-btn" disabled={busy} onclick={() => scan(true)}>Change folder</button>
          <button class="btn" disabled={busy} onclick={() => scan()}>
            <Icon name="refresh-cw" size="sm" />{scanning ? 'Scanning…' : 'Scan again'}
          </button>
        {:else}
          <button class="btn primary" disabled={busy} onclick={() => scan(true)}>
            {scanning ? 'Choosing…' : 'Choose folder'}
          </button>
        {/if}
      </div>
    </div>
    {#if issue}<div class="field-error break" role="alert">{issue}</div>{/if}
    {#if sites.length}
      <div class="candidates">
        <div class="between row wrap heading">
          <label class="row">
            <input type="checkbox" aria-label="Select all discovered sites" checked={all}
              indeterminate={!all && selected.length > 0} disabled={busy}
              onchange={() => (selected = all ? [] : sites.map(({ project }) => project.root))} />
            {sites.length} new {sites.length === 1 ? 'site' : 'sites'}
          </label>
          <small>Document root and local address</small>
        </div>
        <div class="list">
          {#each sites as { project, kind } (project.root)}
            <label class="row entry" class:chosen={selected.includes(project.root)}>
              <input type="checkbox" bind:group={selected} value={project.root} aria-label={'Add ' + project.name}
                disabled={busy} />
              <span class="grow">
                <span class="row wrap"><strong class="break">{project.name}</strong><span class="kind">{kind}</span></span>
                <span class="meta break">{project.root}</span>
              </span>
              <span class="url break">{siteUrl(project)}</span>
            </label>
          {/each}
        </div>
      </div>
      <div class="row wrap confirm">
        <small class="grow">Add only trusted sites. Files stay in place. Services stay stopped.</small>
        <button class="btn primary" disabled={busy || !selected.length} onclick={() => apply()}>
          <Icon name="plus" size="sm" />
          {selected.length ? `Add ${selected.length} ${selected.length === 1 ? 'project' : 'projects'}` : 'Add selected'}
        </button>
      </div>
    {:else if result && !issue && !scanning && !result.truncated}
      <p class="meta empty" role="status">No new sites found. Look for a subfolder containing index.php or index.html, directly or in a public folder.</p>
    {/if}
    {#if result?.truncated}
      <p class="note">Showing up to 64 sites from the first 512 entries. Add a batch or choose a smaller folder to see more.</p>
    {/if}
    <div class="row wrap footer">
      <small class="grow">LiteAMP checks immediate subfolders when you open Projects or return to this window. You choose what to add.</small>
      {#if folder}<button class="text-btn" disabled={busy} onclick={() => apply(true)}>Turn off discovery</button>{/if}
    </div>
  {/if}
</section>

<style>
  section {
    margin-bottom: 18px;
    border-color: var(--purple-line);
    container-type: inline-size;
  }
  .head, .confirm, .footer {
    padding: 16px 20px;
    gap: 12px;
  }
  .footer {
    background: var(--subtle);
    padding-block: 12px;
  }
  .head .grow, .confirm .grow, .footer .grow {
    min-width: min(190px, 100%);
  }
  .tools {
    gap: 14px;
  }
  .tile {
    display: grid;
    place-items: center;
    color: var(--accent-ink);
    background: var(--tint);
    width: 40px;
    height: 40px;
    border-radius: 11px;
  }
  .candidates {
    border-block: 1px solid var(--line);
  }
  .heading, .entry {
    padding: 11px 20px;
    font-size: 0.88rem;
    gap: 12px;
  }
  .heading {
    background: var(--subtle);
    font-weight: 550;
  }
  .heading label {
    gap: 12px;
  }
  label {
    cursor: pointer;
  }
  .entry {
    border-top: 1px solid var(--line);
    line-height: 1.5;
  }
  .list {
    overflow: auto;
    max-height: min(38vh, 330px);
  }
  .entry:hover {
    background: var(--hover);
  }
  .entry.chosen {
    background: var(--banner);
  }
  .kind {
    font-size: 0.73rem;
    color: var(--muted);
    border: 1px solid var(--line);
    background: var(--surface);
    border-radius: 5px;
    padding: 0 5px;
  }
  .url {
    color: var(--accent-ink);
    font-size: 0.82rem;
    max-width: 45%;
  }
  small {
    line-height: 1.5;
  }
  .empty, .field-error, .note {
    margin: 0 20px 16px;
  }
  @container (max-width: 540px) {
    .entry {
      display: grid;
      grid-template-columns: auto minmax(0, 1fr);
      row-gap: 2px;
    }
    .url {
      grid-column: 2;
      max-width: 100%;
    }
    .heading small { display: none; }
    .tools { margin-left: auto; }
  }
</style>
