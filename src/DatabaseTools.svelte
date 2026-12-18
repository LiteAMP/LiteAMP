<script lang="ts">
  import { untrack } from 'svelte'
  import type { Snapshot, Project, Service } from './api'
  import { databasePortKeys, databases, managedDatabaseConfig, serviceName, serviceStatus, errorText } from './workspace'
  import { databaseTools, type Database, type QueryResult, type ToolActions } from './dataTools'
  import ServiceLogo from './ServiceLogo.svelte'
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import Badge from './Badge.svelte'
  import DatabaseTables from './DatabaseTables.svelte'
  import QueryResults from './QueryResults.svelte'
  import Snapshots from './Snapshots.svelte'

  let {
    snapshot,
    project,
    disabled,
    busy = $bindable(),
    toggle,
    edit,
    syncPort,
    details,
    refresh,
    notify,
  }: ToolActions & {
    snapshot: Snapshot
    project: Project
    toggle: (service: Service) => void
    edit: (id?: Database) => void
    syncPort: () => void
    details: (id: Database) => void
  } = $props()

  const sections = ['Tables', 'SQL editor', 'Import & export', 'Snapshots'] as const
  let section = $state<(typeof sections)[number]>('Tables')
  let id = $state<Database>(untrack(() =>
    databases.find((db) => snapshot.services.some((s) => s.id === db && s.running))
      ?? databases.find((db) => project[db]) ?? 'mysql',
  ))
  const engine = $derived(serviceName(id, project))
  const service = $derived(snapshot.services.find((s) => s.id === id))
  const api = $derived(databaseTools(project.id, id))
  const locked = $derived(disabled || busy)
  const cms = $derived(id === 'mysql' ? managedDatabaseConfig(project) : undefined)
  let confirmSync = $state(false)

  let drafts = $state({ mysql: '', postgresql: '' })
  let review = $state(false)
  let operation = $state('')
  let result = $state.raw<QueryResult>()
  let error = $state('')

  function clear() {
    review = false
    result = undefined
    error = ''
  }

  async function execute(action: 'query' | 'import' | 'export') {
    if (locked || !service?.running || (action !== 'export' && !review)) return
    operation = action
    busy = true
    error = ''
    try {
      if (action === 'query') result = await api.query(drafts[id])
      else if (action === 'import') {
        if (await api.importFile()) notify(engine + ' database imported · Safety snapshot saved')
      } else if (await api.exportFile()) notify(engine + ' database exported')
    } catch (err) {
      error = errorText(err)
    } finally {
      await refresh(true)
      operation = ''
      review = busy = false
    }
  }
</script>

<div class="stack databases">
  <div class="between">
    <div class="grow ell" title={project.root}><strong>{project.name}</strong></div>
    <button class="btn settings" onclick={() => edit(id)} disabled={locked}>
      <Icon name="settings-2" size="sm" />Project settings
    </button>
  </div>
  <div class="engines" role="group" aria-label="Database engine">
    {#each databases as db}
      {@const source = snapshot.services.find((s) => s.id === db)}
      {#if source}
        <button class="panel engine" aria-pressed={id === db} disabled={locked}
          aria-label={serviceName(db, project)}
          onclick={() => { if (id !== db) { clear(); id = db } }}>
          <ServiceLogo {project} id={db} />
          <div class="grow">
            <strong>{serviceName(db, project)}</strong>
            <div class="meta ell" title={source.version}>{source.version || '—'}</div>
          </div>
          <Badge {...serviceStatus(source, snapshot, null)} />
        </button>
      {/if}
    {/each}
  </div>
  {#if service}
    {@const current = service}
    <section class="panel" aria-label="{engine} tools">
      <div class="toolbar row wrap">
        <div class="grow address">
          <div class="row wrap">
            <h3>127.0.0.1:{service.port}</h3>
            <button class="text-btn" disabled={locked} onclick={() => edit(id)}
              aria-label="Edit {engine} port">
              {project[databasePortKeys[id]] == null ? 'Workspace default' : 'Custom port'}
              <Icon name="pencil" size="sm" />
            </button>
          </div>
          <div class="meta">{project[id] ? 'Starts with the project' : 'Start to include in this project'}</div>
          {#if cms}
            <button class="text-btn sync" disabled={locked} onclick={() => (confirmSync = true)}>
              Sync {cms.name} port
            </button>
          {/if}
        </div>
        <div class="row">
          <button class="btn" onclick={() => details(id)} disabled={locked}>
            <Icon name="cable" size="sm" />Connection
          </button>
          <button class="btn" class:primary={!service.running} onclick={() => toggle(current)} disabled={locked}>
            <Icon name={service.running ? 'square' : service.missing ? 'package' : service.issue ? 'settings-2' : 'play'} size="sm" />
            {service.running ? 'Stop' : service.missing ? 'Set up' : service.issue ? 'Edit port' : 'Start'}
          </button>
        </div>
      </div>
      <div class="sections row wrap" role="group" aria-label="Database tools">
        {#each sections as item}
          <button aria-pressed={section === item} disabled={locked}
            onclick={() => { if (section !== item) { clear(); section = item } }}>
            {item}
          </button>
        {/each}
      </div>
      {#key id}
        {#if section === 'Snapshots'}
          <div class="content">
            <Snapshots {project} database={id} running={service.running} {disabled} bind:busy {refresh} {notify} />
          </div>
        {:else if !service.running}
          <div class="blank">
            <Icon name="database" size="lg" />
            <h3>{engine} is {service.missing ? 'missing' : 'stopped'}</h3>
            <p class="break">
              {service.issue || (service.missing ? 'Set up ' + engine + ' to continue.'
                : 'Start ' + engine + ' to work with this database. You can still manage saved snapshots.')}
            </p>
          </div>
        {:else if section === 'Tables'}
          <DatabaseTables {api} disabled={locked} />
        {:else if section === 'SQL editor'}
          <div class="content stack">
            <label class="field">
              <span>SQL for {engine}</span>
              <textarea class="mono" spellcheck="false" rows="6" placeholder="SELECT …"
                bind:value={drafts[id]} readonly={review} disabled={locked} oninput={clear}></textarea>
            </label>
            {#if review}
              <div class="alert">
                <Icon name="triangle-alert" />
                <span class="grow break">
                  Run this SQL on <strong>{project.name}</strong>? Changes take effect without a safety snapshot.
                </span>
                <div class="row">
                  <button class="btn" onclick={clear} disabled={busy}>Cancel</button>
                  <button class="btn primary" onclick={() => execute('query')} disabled={locked}>
                    {busy ? 'Running…' : 'Execute SQL'}
                  </button>
                </div>
              </div>
            {:else}
              <div class="row wrap">
                <small class="grow">Use trusted SQL only. Take a snapshot before changing data.</small>
                <button class="btn primary" onclick={() => { clear(); review = true }}
                  disabled={locked || !drafts[id].trim()}>
                  <Icon name="play" size="sm" />Run SQL
                </button>
              </div>
            {/if}
            {#if result}
              <div><QueryResults {result} label="Query results" /></div>
            {/if}
          </div>
        {:else}
          <div class="content stack">
            <div class="row wrap transfer">
              <Icon name="download" />
              <div class="grow">
                <h3>Export SQL</h3>
                <p class="meta">Save the schema and data to a new .sql file. Keep it private.</p>
              </div>
              <button class="btn" onclick={() => execute('export')} disabled={locked || review}>
                {operation === 'export' ? 'Exporting…' : 'Export SQL'}
              </button>
            </div>
            <div class="row wrap transfer">
              <Icon name="file-code-2" />
              <div class="grow">
                <h3>Import SQL</h3>
                <p class="meta">Replace the {engine} database from a trusted .sql file.</p>
              </div>
              {#if !review}
                <button class="btn" onclick={() => { clear(); review = true }} disabled={locked}>Import SQL</button>
              {/if}
            </div>
            {#if review}
              <div class="alert">
                <Icon name="triangle-alert" />
                <span class="grow break">
                  Choosing a file will replace the {engine} database for <strong>{project.name}</strong>.
                  LiteAMP pauses the site and saves a safety snapshot first.
                </span>
                <div class="row">
                  <button class="btn" onclick={clear} disabled={busy}>Cancel</button>
                  <button class="btn danger" onclick={() => execute('import')} disabled={locked}>
                    {busy ? 'Importing…' : 'Choose file and replace'}
                  </button>
                </div>
              </div>
            {/if}
          </div>
        {/if}
        {#if error}<div class="field-error break" role="alert">{error}</div>{/if}
      {/key}
    </section>
  {/if}
</div>

{#if confirmSync && cms && service}
  <Modal title="Sync {cms.name} port" dismiss={() => (confirmSync = false)}>
    <p class="break">
      Update the database host in <code>{cms.file}</code> for <strong>{project.name}</strong>
      to <code>127.0.0.1:{service.port}</code>?
    </p>
    <small>This keeps the {engine} port, database name, username and password unchanged.</small>
    <div class="dialog-bottom">
      <button class="btn" data-focus onclick={() => (confirmSync = false)}>Cancel</button>
      <button class="btn primary" disabled={locked}
        onclick={() => { confirmSync = false; syncPort() }}>Sync port</button>
    </div>
  </Modal>
{/if}

<style>
  .databases, .content { grid-template-columns: minmax(0, 1fr); }
  .databases { container-type: inline-size; }
  .settings { min-height: 34px; }
  .engines { display: grid; gap: 14px; grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .engine { text-align: left; padding: 14px 18px; gap: 12px; }
  .engine:hover { border-color: var(--purple-line); }
  .engine[aria-pressed='true'] {
    background: var(--banner);
    border-color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .engine strong { font-weight: 610; font-size: 1rem; }
  .engine .meta { margin-top: 3px; font-weight: 440; }
  .toolbar { padding: 19px 21px 11px; }
  .address { min-width: 178px; user-select: text; }
  .address .text-btn { font-size: .83rem; gap: 4px; }
  .address .sync { margin-top: 5px; }
  .address .meta, .transfer .meta { margin-top: 4px; }
  .sections { gap: 22px; padding: 0 21px; border-bottom: 1px solid var(--line); }
  .sections button {
    padding: 13px 0;
    color: var(--muted);
    font-weight: 565;
    border-bottom: 2px solid transparent;
  }
  .sections button[aria-pressed='true'], .sections button:hover { color: var(--accent-ink); }
  .sections button[aria-pressed='true'] { border-color: var(--accent); }
  .blank { gap: 8px; padding-block: 60px; }
  .content { padding: 22px; }
  .content textarea { resize: vertical; min-height: 112px; line-height: 1.65; }
  .alert { margin-top: 0; }
  .alert .row { flex-wrap: wrap; }
  .field-error { padding: 0 22px 20px; user-select: text; }
  .transfer { gap: 14px; }
  .transfer + .transfer { border-top: 1px solid var(--line); padding-top: 16px; }
  .transfer .grow { min-width: 190px; }
  .transfer :global(.icon) { color: var(--accent-ink); }
  @container (max-width: 615px) {
    .engine { padding: 12px; gap: 9px; }
    .engine :global(.service-logo) { display: none; }
    .engines { gap: 10px; }
    .toolbar { padding: 15px; }
    .content { padding: 16px; }
    .sections { gap: 14px; padding-inline: 15px; }
  }
  @container (max-width: 466px) {
    .engine { align-items: start; flex-direction: column; }
    .engine .grow { max-width: 100%; }
    .sections { gap: 0 14px; }
    .sections button { font-size: 0.83rem; padding-block: 10px; }
  }
</style>
