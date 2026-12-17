<script lang="ts">
  import type { QueryResult } from './dataTools'

  let { result, label, preview = false }: { result: QueryResult; label: string; preview?: boolean } = $props()
</script>

{#if result.columns.length}
  <div class="results">
    <table aria-label={label}>
      <thead><tr>{#each result.columns as title}<th scope="col">{title}</th>{/each}</tr></thead>
      <tbody>
        {#each result.rows as row}
          <tr>
            {#each row as value}
              <td>
                {#if value === null}
                  <em>NULL</em>
                {:else if value.length > 48 || value.includes('\n')}
                  <details>
                    <summary title="Expand value">{value.slice(0, 48)}…</summary>
                    <pre>{value}</pre>
                  </details>
                {:else}
                  {value}
                {/if}
              </td>
            {/each}
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
{#if !preview}
  <div class="meta break" role="status">
    {result.message || result.rows.length + (result.rows.length === 1 ? ' row' : ' rows')}
    {#if result.truncated} Narrow the query to see more.{/if}
  </div>
{/if}

<style>
  .results {
    max-height: 44dvh;
    overflow: auto;
    border-radius: 10px;
    border: 1px solid var(--line);
    user-select: text;
  }
  table {
    width: 100%;
    border-spacing: 0;
    font-size: 0.86rem;
    font-variant-numeric: tabular-nums;
    text-align: left;
  }
  th, td {
    padding: 9px 14px;
    white-space: pre;
    vertical-align: top;
  }
  th {
    background: var(--subtle);
    border-bottom: 1px solid var(--line);
    position: sticky;
    top: 0;
    font-weight: 580;
  }
  summary {
    cursor: pointer;
    max-width: 20rem;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--accent-ink);
  }
  pre {
    max-width: 20rem;
    max-height: 12rem;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    overflow: auto;
    margin-top: 5px;
    font-size: 0.83rem;
  }
  tr + tr td { border-top: 1px solid var(--line); }
  tbody tr:hover { background: var(--hover); }
  em { color: var(--light); }
  .meta { margin-top: 9px; }
</style>
