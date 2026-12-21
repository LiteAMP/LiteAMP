<script lang="ts">
  import { onMount } from 'svelte'
  import type { Project } from './api'
  import { snapshotTools, type Backup, type Database, type SiteUpdate, type ToolActions } from './dataTools'
  import { errorText, serviceName } from './workspace'
  import Icon from './Icon.svelte'
  import SiteProgress from './SiteProgress.svelte'

  let {
    project,
    database,
    running = true,
    disabled,
    busy = $bindable(),
    notify,
    refresh,
  }: ToolActions & { project: Project; database?: Database; running?: boolean } = $props()

  let activity = $state.raw<SiteUpdate>()
  const api = $derived(snapshotTools(project.id, database, (event) => (activity = event)))
  const engine = $derived(database && serviceName(database, project))
  const locked = $derived(disabled || busy)
  const date = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' })
  let backups = $state.raw<Backup[]>()
  let selected = $state.raw<Backup>()
  let mode = $state<'list' | 'create' | 'restore' | 'remove'>('list')
  let name = $state('')
  let error = $state('')
  let loading = $state(false)
  let success = $state('')
  let connectionWarning = $state('')

  function size(bytes: number) {
    if (bytes < 1000) return bytes + ' B'
    if (bytes < 1e6) return (bytes / 1000).toFixed(1) + ' kB'
    if (bytes < 1e9) return (bytes / 1e6).toFixed(1) + ' MB'
    return (bytes / 1e9).toFixed(1) + ' GB'
  }

  async function load() {
    loading = true
    error = ''
    try {
      backups = await api.list()
    } catch (err) {
      backups = undefined
      error = errorText(err)
    } finally {
      loading = false
    }
  }
  onMount(() => { void load() })

  function show(next: typeof mode, backup?: Backup) {
    // A failed restore can still leave a new safety snapshot.
    if (next === 'list' && error) void load()
    mode = next
    selected = backup
    success = connectionWarning = error = name = ''
  }

  async function apply() {
    if (locked || mode === 'list' || (!running && mode !== 'remove')) return
    activity = undefined
    busy = true
    error = ''
    try {
      let warning = ''
      if (mode === 'create') await api.create(name.trim())
      else if (selected && mode === 'restore') {
        const result = await api.restore(selected.id)
        if (result?.cmsWarning) warning = result.cmsWarning
      } else if (selected && mode === 'remove') await api.remove(selected.id)
      const message = mode === 'restore' ? (database ? 'Database restored' : 'Site restored')
        : mode === 'create' ? 'Snapshot created' : 'Snapshot deleted'
      show('list')
      if (database) notify(message)
      else if (warning) connectionWarning = warning
      else success = message
      await load()
    } catch (err) {
      error = errorText(err)
    } finally {
      await refresh(true)
      busy = false
    }
  }
</script>

{#snippet info(backup: Backup)}
  <div class="grow break">
    <strong>{backup.name}</strong>
    <div class="meta">
      {date.format(backup.created * 1000)} · {size(backup.size)}
      {#if backup.files !== undefined}
        · {backup.files.toLocaleString()} {backup.files === 1 ? 'file' : 'files'}
      {/if}
    </div>
    {#if backup.databases}
      <div class="meta">{backup.databases.join(' · ') || 'Files only'}</div>
    {/if}
  </div>
{/snippet}

<div class="stack snapshots">
  {#if mode === 'list'}
    <div class="row wrap">
      <div class="grow intro">
        <h3>{database ? 'Database snapshots' : 'Full-site snapshots'}</h3>
        <p class="meta">
          {#if !running}
            Start {engine} to create or restore a snapshot.
          {:else if database}
            Save a local copy of the {engine} database before making changes.
          {:else}
            Save files and databases to restore this site later. To create another project, choose Clone site.
          {/if}
        </p>
      </div>
      <button class="btn primary" onclick={() => show('create')} disabled={locked || !running || loading}>
        <Icon name="plus" size="sm" />New snapshot
      </button>
    </div>
    {#if success}<div class="ok row" role="status"><Icon name="circle-check" size="sm" />{success}</div>{/if}
    {#if connectionWarning}
      <div class="alert row" role="alert">
        <Icon name="triangle-alert" size="sm" />
        <div class="grow break"><strong>Site restored.</strong> {connectionWarning}</div>
      </div>
    {/if}
    {#if loading}
      <p class="meta" role="status">Loading snapshots…</p>
    {:else if backups?.length}
      <div class="history" aria-label="Saved snapshots" role="list">
        {#each backups as backup (backup.id)}
          <div class="row wrap entry" role="listitem">
            <Icon name="archive" />
            {@render info(backup)}
            <div class="row">
              <button class="btn" aria-label="Restore {backup.name}"
                onclick={() => show('restore', backup)} disabled={locked || !running}>Restore</button>
              <button class="icon-btn" title="Delete snapshot" aria-label="Delete {backup.name}"
                onclick={() => show('remove', backup)} disabled={locked}>
                <Icon name="trash-2" size="sm" />
              </button>
            </div>
          </div>
        {/each}
      </div>
    {:else if !error}
      <div class="blank"><Icon name="history" size="lg" />No snapshots yet</div>
    {/if}
  {:else if busy && !database}
    <SiteProgress
      label={mode === 'restore' ? 'Restoring site' : mode === 'create' ? 'Saving snapshot' : 'Deleting snapshot'}
      target={selected?.name ?? name.trim()}
      {activity}
    />
  {:else}
    {#if mode === 'create'}
      <label class="field">
        Snapshot name
        <input placeholder="Before updating plugins" bind:value={name} maxlength="80" disabled={locked} />
      </label>
      <small>
        {database ? 'Saves the current ' + engine + ' database including its data.'
          : 'LiteAMP pauses the site while saving files and initialized databases.'}
        Snapshots can contain passwords and personal data. Keep them private.
      </small>
    {:else if selected}
      <h3>{mode === 'remove' ? 'Delete this snapshot?' : database ? 'Restore this database?' : 'Restore this site?'}</h3>
      <div class="box row">
        <Icon name="archive" />
        {@render info(selected)}
      </div>
      <p class="meta break">
        {#if mode === 'remove'}
          This permanently deletes the saved copy. The current {database ? 'database' : 'site'} stays intact.
        {:else}
          LiteAMP takes a safety snapshot before replacing
          {database ? 'the ' + engine + ' database' : 'the document root and included databases'}
          for <strong>{project.name}</strong>.
          The site pauses during restore. Current service settings stay in place.
          {#if !database && (project.template === 'joomla' || project.template === 'wordpress')}
            Verified local connections will use the current database port.
          {/if}
        {/if}
      </p>
    {/if}
    {#if !running && mode !== 'remove'}<small>Start {engine} to continue.</small>{/if}
    <div class="buttonbar confirm">
      <button class="btn" onclick={() => show('list')} disabled={busy}>Cancel</button>
      <button class="btn" class:primary={mode === 'create'} class:danger={mode !== 'create'}
        disabled={locked || (mode === 'create' && !name.trim()) || (!running && mode !== 'remove')}
        onclick={apply}>
        {#if mode === 'create'}{busy ? 'Saving…' : 'Save snapshot'}
        {:else if mode === 'remove'}{busy ? 'Deleting…' : 'Delete snapshot'}
        {:else}{busy ? 'Restoring…' : database ? 'Restore database' : 'Restore site'}{/if}
      </button>
    </div>
  {/if}
  {#if error}
    <div class="row wrap">
      <div role="alert" class="grow field-error break">{error}</div>
      {#if mode === 'list'}<button class="btn" onclick={load} disabled={locked}>Retry</button>{/if}
    </div>
  {/if}
</div>

<style>
  .snapshots { grid-template-columns: minmax(0, 1fr); }
  .intro { min-width: 195px; }
  .intro h3 { margin-bottom: 6px; }
  .snapshots p.meta { font-size: 0.875rem; }
  .history, .blank { border: 1px solid var(--line); border-radius: 12px; }
  .history { overflow: auto; max-height: 40dvh; }
  .entry { gap: 12px; padding: 14px; font-size: 0.91rem; }
  .entry :global(.icon:not(.sm)), .box :global(.icon) { color: var(--accent-ink); }
  .entry .grow { min-width: 120px; }
  .entry .meta { margin-top: 3px; }
  .entry + .entry { border-top: 1px solid var(--line); }
  .entry .btn { min-height: 33px; padding-inline: 11px; }
  .entry .icon-btn:hover { color: var(--red); }
  .confirm { justify-content: flex-end; }
  .ok { color: var(--green); font-size: 0.89rem; }
</style>
