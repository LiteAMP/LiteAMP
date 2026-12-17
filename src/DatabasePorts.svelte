<script lang="ts">
  import type { Project, Snapshot } from './api'
  import { untrack } from 'svelte'
  import { needsRuntime, projectPorts, serviceName, suggestedDatabasePorts } from './workspace'
  import Icon from './Icon.svelte'

  let {
    draft = $bindable(),
    project,
    snapshot,
    disabled,
    expanded = false,
    focus,
  }: {
    draft: Project
    project: Project
    snapshot: Snapshot
    disabled: boolean
    expanded?: boolean
    focus?: 'mysql' | 'postgresql'
  } = $props()

  const current = $derived(projectPorts(draft, snapshot))
  const engine = $derived(serviceName('mysql', draft))
  const initialized = $derived(project.id === snapshot.selected && snapshot.mysqlInitialized)
  const previous = $derived(projectPorts(project, snapshot))
  const changed = $derived(
    project.id &&
      ((project.mysql && draft.mysql && previous.mysqlPort !== current.mysqlPort) ||
        (project.postgresql && draft.postgresql && previous.postgresPort !== current.postgresPort)),
  )
  let open = $state(untrack(() => !!focus))

  function suggest() {
    const ports = suggestedDatabasePorts(draft, snapshot)
    if (draft.mysql) draft.mysqlPort = ports.mysqlPort
    if (draft.postgresql) draft.postgresPort = ports.postgresPort
  }
</script>

<div class="database-ports">
  {#if !expanded}
    {#if draft.mysql && !initialized}
      <div class="row wrap engine">
        <span id="engine-label">Database engine</span>
        <div class="tabs" role="group" aria-labelledby="engine-label">
          <button type="button" aria-pressed={!draft.mariadb} {disabled} onclick={() => (draft.mariadb = false)}>MySQL</button>
          <button type="button" aria-pressed={!!draft.mariadb} {disabled} onclick={() => (draft.mariadb = true)}>MariaDB</button>
        </div>
      </div>
      {#if needsRuntime('mysql', snapshot, draft)}
        <small>Set up {engine} in Settings → Runtimes before starting this project.</small>
      {:else}
        <small>Once the database is created, this project stays on {engine}.</small>
      {/if}
    {/if}
    <button
      class="row meta"
      type="button"
      onclick={() => (open = !open)}
      aria-expanded={open}
      {disabled}
    >
      <Icon name={open ? 'chevron-down' : 'chevron-right'} size="sm" />
      Database ports
      {#if draft.mysql}<span>{engine} {current.mysqlPort}</span>{/if}
      {#if draft.postgresql}<span>PostgreSQL {current.postgresPort}</span>{/if}
    </button>
  {/if}
  {#if expanded || open}
    <div class="port-fields">
      {#if draft.mysql}
        <label class="field">
          {engine} port
          <input
            type="number"
            min="1024"
            max="65535"
            placeholder={String(snapshot.settings.mysqlPort)}
            data-focus={focus === 'mysql' ? '' : undefined}
            bind:value={draft.mysqlPort}
            {disabled}
          />
        </label>
      {/if}
      {#if draft.postgresql}
        <label class="field">
          PostgreSQL port
          <input
            type="number"
            min="1024"
            max="65535"
            placeholder={String(snapshot.settings.postgresPort)}
            data-focus={focus === 'postgresql' ? '' : undefined}
            bind:value={draft.postgresPort}
            {disabled}
          />
        </label>
      {/if}
      <button class="btn" type="button" {disabled} onclick={suggest}>Suggest ports</button>
    </div>
    <small>Leave blank to use the workspace default. Running sites need separate database ports.</small>
  {/if}
  {#if changed}
    <small class="note">Update your site’s database configuration to match the new port.</small>
  {/if}
</div>

<style>
  .database-ports {
    display: grid;
    gap: 9px;
    margin-top: 6px;
  }
  .row {
    flex-wrap: wrap;
    justify-content: flex-start;
    color: var(--accent-ink);
  }
  .row span {
    color: var(--muted);
    font-weight: 430;
  }
  .engine {
    justify-content: space-between;
    font-size: 0.87rem;
  }
  .engine span {
    color: var(--ink);
    font-weight: 550;
  }
  .port-fields {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    align-items: end;
  }
  .port-fields label {
    flex: 1 1 120px;
  }
  .btn {
    min-height: 42px;
  }
</style>
