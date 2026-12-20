<script lang="ts">
  import type { Project, Snapshot } from './api'
  import {
    indexRunningProjects,
    phpLabel,
    portConflict,
    projectStatus,
    serviceName,
    siteUrl,
    type Progress,
  } from './workspace'
  import Avatar from './Avatar.svelte'
  import Badge from './Badge.svelte'
  import Icon from './Icon.svelte'
  import ProjectDiscovery from './ProjectDiscovery.svelte'
  import SiteAddresses from './SiteAddresses.svelte'

  let {
    snapshot,
    pending,
    openSite,
    discoveryOpen = $bindable(false),
    saveDiscovery,
    select,
    pin,
    edit,
    editPhp,
    openTools,
    runProject,
    stopAll,
  }: {
    snapshot: Snapshot
    pending: Progress | null
    openSite: (project: Project, host?: string) => void
    discoveryOpen: boolean
    saveDiscovery: (sites: Project[] | null) => Promise<boolean>
    select: (project: Project) => void
    pin: (project: Project) => void
    edit: (project: Project) => void
    editPhp: (project: Project) => void
    openTools: (project: Project) => void
    runProject: (project: Project, action: 'start' | 'stop') => void
    stopAll: () => void
  } = $props()

  const disabled = $derived(!!pending)
  const { byId, owners } = $derived(indexRunningProjects(snapshot))
  const count = $derived(snapshot.runningProjects.length)
  let onlyRunning = $state(false)
  let discovered = $state(0)
  let scanError = $state(false)
  const projects = $derived(
    onlyRunning ? snapshot.projects.filter((p) => byId.has(p.id)) : snapshot.projects,
  )
</script>

<div class="toolbar between">
  <div class="tabs" role="group" aria-label="Show projects">
    <button aria-pressed={!onlyRunning} onclick={() => (onlyRunning = false)}>
      All <span>{snapshot.projects.length}</span>
    </button>
    <button aria-pressed={onlyRunning} onclick={() => (onlyRunning = true)}>
      Running <span>{count}</span>
    </button>
  </div>
  <div class="row wrap">
    <button class="btn" class:highlight={discoveryOpen || discovered > 0}
      aria-expanded={discoveryOpen} aria-controls="project-discovery"
      onclick={() => (discoveryOpen = !discoveryOpen)} {disabled}>
      <Icon name={scanError ? 'triangle-alert' : 'folder-plus'} size="sm" />
      {discovered ? `Discover · ${discovered} new` : 'Discover projects'}
    </button>
    {#if count > 0}
      <button class="btn" onclick={stopAll} {disabled} aria-label="Stop all projects">
        <Icon name="square" size="sm" />Stop all
      </button>
    {/if}
  </div>
</div>
<ProjectDiscovery root={snapshot.discoveryRoot} registered={snapshot.projects.length}
  {disabled} bind:open={discoveryOpen} bind:count={discovered} bind:scanError
  save={async (sites) => {
    const result = await saveDiscovery(sites)
    if (result && sites) onlyRunning = false
    return result
  }}
/>
<section class="panel projects" aria-label="Local projects">
  {#each projects as p (p.id)}
    {@const active = byId.get(p.id) ?? null}
    {@const url = siteUrl(p)}
    {@const php = phpLabel(p, snapshot)}
    {@const conflict = !active && portConflict(p, snapshot, owners)}
    {@const status = projectStatus(p, snapshot, pending, active)}
    <div class="project">
      <Avatar project={p} />
      <div class="grow">
        <h3>
          <button class="ell" title={p.root} aria-label="Manage {p.name}" onclick={() => select(p)} {disabled}>
            <span class="ell">{p.name}</span><Icon name="chevron-right" size="sm" />
          </button>
        </h3>
        {#if active?.web}
          <button class="meta link" aria-label="Open {p.name} in browser" title={url}
            onclick={() => openSite(p)} {disabled}>
            <span class="ell">{url}</span><Icon name="app-window" size="sm" />
          </button>
        {:else}
          <div class="meta ell" title={url}>{url}</div>
        {/if}
        <div class="meta stack-info">
          <button
            class="php"
            onclick={() => editPhp(p)}
            title={p.phpRuntime?.php || 'Workspace default'}
            aria-label="Change {php} for {p.name}"
            {disabled}
          >
            {php}
            <Icon name="pencil" size="sm" />
          </button>
          {#if p.mysql}<span>{serviceName('mysql', p)}</span>{/if}
          {#if p.postgresql}<span>PostgreSQL</span>{/if}
          {#if p.mail}<span>Mail</span>{/if}
          {#if p.rewrite === 'htaccess'}<span>.htaccess</span>{/if}
        </div>
        {#if p.wildcard || p.aliases?.length}
          <SiteAddresses project={p} running={!!active?.web} {openSite} {disabled} />
        {/if}
      </div>
      <div class="state" aria-live="polite">
        {#if conflict && status.tone !== 'busy'}
          <Badge label="Check ports" tone="warn" />
        {:else}
          <Badge {...status} />
        {/if}
      </div>
      <div class="row actions">
        <button
          class="icon-btn"
          aria-label={p.pinned ? 'Unpin ' + p.name : 'Pin ' + p.name}
          title={p.pinned ? 'Unpin from sidebar' : 'Pin to sidebar'}
          onclick={() => pin(p)}
          {disabled}
        >
          <Icon name={p.pinned ? 'pin-off' : 'pin'} size="sm" />
        </button>
        <button class="icon-btn" aria-label="Snapshots and cloning for {p.name}" title="Snapshots and cloning"
          onclick={() => openTools(p)} {disabled}>
          <Icon name="history" size="sm" />
        </button>
        <button class="icon-btn" aria-label="Edit {p.name}" title="Project settings"
          onclick={() => edit(p)} {disabled}>
          <Icon name="settings-2" size="sm" />
        </button>
        {#if conflict}
          <button class="btn" title={conflict} aria-label="Edit ports for {p.name}"
            onclick={() => edit(p)} {disabled}>Edit ports</button>
        {:else}
          <button
            class="btn"
            aria-label="{active ? 'Stop' : 'Start'} {p.name}"
            onclick={() => runProject(p, active ? 'stop' : 'start')}
            {disabled}
          >
            <Icon name={active ? 'square' : 'play'} size="sm" />{active ? 'Stop' : 'Start'}
          </button>
        {/if}
      </div>
    </div>
  {:else}
    <div class="blank">
      No projects are running.
      <button class="text-btn" onclick={() => (onlyRunning = false)}>Show all projects</button>
    </div>
  {/each}
</section>

<style>
  .toolbar {
    margin-bottom: 14px;
    flex-wrap: wrap;
  }
  .toolbar .highlight {
    color: var(--accent-ink);
    border-color: var(--purple-line);
    background: var(--banner);
  }
  .tabs span {
    font-size: 0.81rem;
    font-variant-numeric: tabular-nums;
  }
  .projects {
    container-type: inline-size;
  }
  .project {
    /* Skip layout and paint for distant rows, retaining their measured height. */
    content-visibility: auto;
    contain-intrinsic-block-size: auto 4.8rem;
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto auto;
    gap: 16px;
    align-items: center;
    padding: 18px 22px;
  }
  .project + .project {
    border-top: 1px solid var(--line);
  }
  .project :global(.avatar) {
    width: 39px;
    height: 39px;
    border-radius: 11px;
  }
  h3 button {
    font: inherit;
    line-height: 1.5;
    gap: 4px;
  }
  h3 :global(.icon) {
    color: var(--light);
  }
  h3 button:hover {
    color: var(--accent-ink);
  }
  .meta {
    margin-top: 2px;
    user-select: text;
  }
  .link {
    gap: 5px;
    max-width: 100%;
    color: var(--accent-ink);
    line-height: 1.5;
    font-weight: 485;
  }
  .link:hover .ell {
    text-decoration: underline;
  }
  .link :global(.icon),
  .php :global(.icon) {
    width: 13px;
    height: 13px;
  }
  .stack-info {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    column-gap: 9px;
    row-gap: 4px;
    margin-top: 6px;
    font-size: 0.79rem;
  }
  .stack-info span + span::before {
    content: '·';
    margin-right: 9px;
  }
  .php {
    font-size: inherit;
    color: var(--ink);
    background: var(--subtle);
    font-weight: 575;
    padding: 4px 7px;
    border-radius: 6px;
    gap: 4px;
  }
  .php:hover {
    background: var(--tint);
    color: var(--accent-ink);
  }
  .actions {
    gap: 4px;
  }
  .actions .btn {
    margin-left: 5px;
    min-width: 88px;
    min-height: 36px;
    padding-inline: 10px;
  }
  @container (max-width: 595px) {
    .project {
      contain-intrinsic-block-size: auto 7.8rem;
      grid-template-columns: auto minmax(0, 1fr);
      padding: 15px;
      gap: 12px;
    }
    .state {
      grid-column: 1 / -1;
      grid-row: 2;
      justify-self: start;
    }
    .actions {
      grid-column: 2;
      grid-row: 2;
      justify-self: end;
    }
  }
  @container (max-width: 380px) {
    .project {
      contain-intrinsic-block-size: auto 10.2rem;
      grid-template-columns: minmax(0, 1fr);
    }
    .project :global(.avatar) {
      display: none;
    }
    .actions {
      grid-column: 1;
      grid-row: auto;
    }
  }
</style>
