<script lang="ts">
  import { onMount } from 'svelte'
  import { errorText } from './workspace'
  import type { databaseTools, QueryResult } from './dataTools'
  import QueryResults from './QueryResults.svelte'
  import Icon from './Icon.svelte'

  let { api, disabled }: { api: ReturnType<typeof databaseTools>; disabled: boolean } = $props()
  let tables = $state.raw<string[]>([])
  let selected = $state('')
  let filter = $state('')
  let loading = $state(false)
  let error = $state('')
  let result = $state.raw<QueryResult>()
  let offset = $state(0)
  const filtered = $derived(tables.filter((table) => table.toLowerCase().includes(filter.trim().toLowerCase())))

  async function load(table = '', start = 0) {
    if (loading) return
    loading = true
    error = ''
    result = undefined
    selected = table
    offset = start
    try {
      if (table) result = await api.preview(table, start)
      else tables = await api.tables()
    } catch (err) {
      error = errorText(err)
    } finally {
      loading = false
    }
  }
  onMount(() => { void load() })
</script>

<div class="browser">
  <div class="tables">
    <div class="between header">
      <h3>Tables <span class="meta">{tables.length}</span></h3>
      <button class="icon-btn" aria-label="Refresh tables" title="Refresh tables"
        onclick={() => load()} disabled={disabled || loading}>
        <Icon name="refresh-cw" size="sm" />
      </button>
    </div>
    {#if tables.length}
      <label class="search-row">
        <Icon name="search" size="sm" />
        <input type="search" aria-label="Filter tables" placeholder="Filter tables" bind:value={filter} />
      </label>
      <div class="items">
        {#each filtered as table (table)}
          <button title={table} aria-pressed={selected === table} onclick={() => load(table)}
            disabled={disabled || loading}>
            <Icon name="rows-3" size="sm" /><span class="ell">{table}</span>
          </button>
        {:else}
          <p class="meta">No matching tables</p>
        {/each}
      </div>
    {/if}
  </div>
  <div class="data">
    {#if selected}
      <div class="between header">
        <h3 class="ell" title={selected}>{selected}</h3>
        <button class="icon-btn" aria-label="Refresh rows" title="Refresh rows"
          onclick={() => load(selected, offset)} disabled={disabled || loading}>
          <Icon name="refresh-cw" size="sm" />
        </button>
      </div>
    {/if}
    {#if loading}
      <div class="blank" role="status">Loading {selected ? 'rows' : 'tables'}…</div>
    {:else if error}
      <div class="field-error break" role="alert">{error}</div>
    {:else if result}
      <QueryResults {result} preview label={selected} />
      <div class="between pagination">
        <span class="meta" role="status">
          {#if result.rows.length}
            Rows {offset + 1}–{offset + result.rows.length}
          {:else}No rows{/if}
        </span>
        {#if offset || result.truncated}
          <div class="row">
            <button class="btn" aria-label="Previous rows" disabled={disabled || !offset}
              onclick={() => load(selected, Math.max(0, offset - 100))}>Previous</button>
            <button class="btn" aria-label="Next rows" disabled={disabled || !result.truncated}
              onclick={() => load(selected, offset + 100)}>Next</button>
          </div>
        {/if}
      </div>
    {:else}
      <div class="blank">
        <Icon name="rows-3" size="lg" />
        {#if tables.length}
          <h3>Select a table</h3>
          <p>Preview up to 100 rows at a time.</p>
        {:else}
          <h3>No tables yet</h3>
          <p>Import a SQL file or use the SQL editor to create a table.</p>
        {/if}
      </div>
    {/if}
  </div>
</div>

<style>
  .browser { display: grid; grid-template-columns: clamp(169px, 26%, 235px) minmax(0, 1fr); }
  .tables { border-right: 1px solid var(--line); padding: 14px; }
  .header { margin-bottom: 11px; }
  .tables h3 { padding-left: 4px; }
  h3 .meta { margin-left: 4px; font-weight: 500; }
  .data { padding: 14px 20px 18px; min-width: 0; }
  .data .blank { min-height: 228px; gap: 7px; }
  .blank :global(.icon) { color: var(--accent-ink); margin-bottom: 6px; }
  .items { margin-top: 10px; max-height: 40dvh; overflow: auto; }
  .items button {
    justify-content: flex-start;
    color: var(--muted);
    width: 100%;
    padding: 10px;
    border-radius: 8px;
    font-size: 0.86rem;
  }
  .items button:hover { color: var(--ink); background: var(--hover); }
  .items button[aria-pressed='true'] { color: var(--accent-ink); background: var(--tint); }
  .items button:focus-visible { outline-offset: -3px; }
  .search-row, .search-row input[type='search'] { min-height: 34px; padding-inline: 7px; font-size: 0.85rem; }
  .search-row { padding-right: 0; }
  .pagination { margin-top: 12px; flex-wrap: wrap; }
  .pagination .btn { min-height: 32px; padding-inline: 10px; }
  @container (max-width: 520px) {
    .browser { grid-template-columns: minmax(0, 1fr); }
    .tables { border-right: none; border-bottom: 1px solid var(--line); }
    .data { padding: 14px; }
    .items { max-height: 134px; }
    .data .blank { min-height: 140px; }
  }
</style>
