<script lang="ts">
  import type { Entry } from './workspace'
  import LogList from './LogList.svelte'
  import Icon from './Icon.svelte'

  let { entries, save }: { entries: Entry[]; save: (text: string) => void } = $props()
  let query = $state('')
  let source = $state('')
  const sources = $derived(Array.from(new Set(entries.map((item) => item.source))))
  const logs = $derived(
    entries.filter(
      (log) =>
        (!source || log.source === source) &&
        (log.source + ' ' + log.text).toLowerCase().includes(query.trim().toLowerCase()),
    ),
  )

  function download() {
    save(logs.map((log) => [new Date(log.at).toISOString(), log.source, log.text].join('  ')).join('\n'))
  }
</script>

<div class="tool-row">
  <label class="search-row grow">
    <Icon name="search" size="sm" />
    <input type="search" bind:value={query} placeholder="Filter logs" aria-label="Filter logs" />
  </label>
  <select bind:value={source} aria-label="Log source">
    <option value="">All services</option>
    {#each sources as name}
      <option value={name}>{name}</option>
    {/each}
  </select>
  <button class="btn" onclick={download} disabled={!logs.length}
    ><Icon name="download" size="sm" />Export</button
  >
</div>
<LogList {logs} filtered={!!query || !!source} />
