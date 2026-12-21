<script lang="ts">
  import type { Project, Snapshot } from './api'
  import { untrack } from 'svelte'
  import {
    databasePortKeys, databases, managedDatabaseConfig, needsRuntime, projectPorts, serviceName,
    suggestedDatabasePorts,
  } from './workspace'
  import Icon from './Icon.svelte'

  let {
    draft = $bindable(),
    project,
    snapshot,
    disabled,
    initialized = false,
    expanded = false,
    focus,
  }: {
    draft: Project
    project: Project
    snapshot: Snapshot
    disabled: boolean
    initialized?: boolean
    expanded?: boolean
    focus?: 'mysql' | 'postgresql'
  } = $props()

  const current = $derived(projectPorts(draft, snapshot))
  const engine = $derived(serviceName('mysql', draft))
  const previous = $derived(projectPorts(project, snapshot))
  const fields = $derived(databases.filter((id) => draft[id] || focus === id))
  const cms = $derived(managedDatabaseConfig(project))
  let open = $state(untrack(() => !!focus))

  function suggest(id: (typeof databases)[number]) {
    const key = databasePortKeys[id]
    const port = suggestedDatabasePorts({ ...draft, [id]: true }, snapshot, id)[key]
    draft[key] = port === snapshot.settings[key] ? null : port
  }
</script>

<div class="database-ports">
  {#if !expanded}
    {#if draft.mysql && initialized && !disabled}
      <small>This project has {engine} data. To change engines, export it and import it into a new project.</small>
    {:else if draft.mysql && !initialized}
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
      {#if !open}
        {#each fields as id}
          {@const key = databasePortKeys[id]}
          <span>{serviceName(id, draft)} {current[key]} · {draft[key] == null ? 'Default' : 'Custom'}</span>
        {/each}
      {/if}
    </button>
  {/if}
  {#if expanded || open}
    {#each fields as id (id)}
      {@const key = databasePortKeys[id]}
      {@const name = serviceName(id, draft)}
      {@const inherited = draft[key] == null}
      {@const service = snapshot.services.find((s) => s.id === id)}
      <div class="port-field">
        <label class="field" for={key}>{name} port</label>
        <div class="port-input row">
          <input
            id={key}
            type="number"
            min="1024"
            max="65535"
            placeholder={String(snapshot.settings[key])}
            data-focus={focus === id ? '' : undefined}
            aria-describedby={key + '-scope'}
            bind:value={draft[key]}
            {disabled}
          />
          <button class="btn" type="button" aria-label="Suggest {name} port" {disabled} onclick={() => suggest(id)}>
            Suggest
          </button>
        </div>
        <div id={key + '-scope'} class="port-scope row wrap">
          <small>{inherited ? 'Workspace default · ' + current[key] : 'Custom port'}</small>
          {#if !inherited}
            <button type="button" class="text-btn" aria-label="Use default {name} port {snapshot.settings[key]}"
              {disabled} onclick={() => { draft[key] = null; document.getElementById(key)?.focus() }}>
              Use default ({snapshot.settings[key]})
            </button>
          {/if}
        </div>
      </div>
      {#if project.id === snapshot.selected && service?.issue && !service.missing && !service.running && service.port === current[key]}
        <small class="note break">{service.issue}</small>
      {/if}
    {/each}
    <small>Running sites need separate database ports.</small>
  {/if}
  {#each databases as id}
    {@const key = databasePortKeys[id]}
    {#if project.id && previous[key] !== current[key]}
      <small class="note">
        {serviceName(id, draft)} {previous[key]} → {current[key]}.
        {#if id === 'mysql' && cms}
          LiteAMP will update {cms.name}’s database port in {cms.file}.
        {:else}
          Update your site’s database connection after saving.
        {/if}
      </small>
    {/if}
  {/each}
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
  .port-field {
    display: grid;
    grid-template-columns: minmax(120px, 1fr) minmax(0, 195px);
    align-items: center;
    gap: 4px 10px;
    background: var(--subtle);
    padding: 12px 14px;
    border-radius: 10px;
  }
  .port-input {
    grid-area: 1 / 2 / 3 / 3;
    flex-wrap: nowrap;
  }
  .port-input input { flex: 1; font-variant-numeric: tabular-nums; }
  .port-input input::placeholder { color: var(--ink); opacity: 1; }
  .port-scope {
    gap: 4px 10px;
  }
  .port-scope button {
    font-size: .83rem;
  }
  @media (max-width: 490px) {
    .port-field { grid-template-columns: minmax(0, 1fr); gap: 7px; }
    .port-input { grid-area: auto; }
  }
  .btn {
    min-height: 42px;
  }
</style>
