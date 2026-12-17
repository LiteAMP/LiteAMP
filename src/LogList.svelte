<script lang="ts">
  import type { Entry } from './workspace'
  import Icon from './Icon.svelte'

  let { logs, filtered = false }: { logs: Entry[]; filtered?: boolean } = $props()
  const time = new Intl.DateTimeFormat('en-GB', { timeStyle: 'medium' })
</script>

<section class="panel" aria-label="Activity">
  {#each logs as log}
    <div class="log-row">
      <time title={new Date(log.at).toLocaleString()} datetime={new Date(log.at).toISOString()}
        >{time.format(log.at)}</time
      >
      <span class="source break {log.source.toLowerCase()}">{log.source}</span>
      <span class="break">{log.text}</span>
    </div>
  {:else}
    <div class="blank">
      <Icon name="scroll-text" size="lg" />
      {filtered ? 'No events match your filters.' : 'Activity will appear here when you start a service.'}
    </div>
  {/each}
</section>
