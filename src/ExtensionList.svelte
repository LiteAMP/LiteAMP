<script lang="ts">
  import type { PhpExtensions } from './api'
  import Icon from './Icon.svelte'

  let {
    info,
    enabled = $bindable(),
    disabled,
  }: {
    info: PhpExtensions
    enabled: string[]
    disabled: boolean
  } = $props()

  const common: Record<string, string> = {
    curl: 'HTTP requests',
    fileinfo: 'File type detection',
    gd: 'Image processing',
    intl: 'Languages and locales',
    mbstring: 'Multibyte text',
    mysqli: 'MySQL for Joomla and WordPress',
    openssl: 'TLS and cryptography',
    pdo_mysql: 'MySQL driver for PDO',
    pdo_pgsql: 'PostgreSQL driver for PDO',
    pdo_sqlite: 'SQLite driver for PDO',
    pgsql: 'PostgreSQL functions',
    sodium: 'Encryption and signatures',
    sqlite3: 'SQLite databases',
    zip: 'ZIP archives',
  }
  const groups = ['Common', 'Other extensions', 'Built in']
  const filters = ['All', 'Enabled', 'Disabled', 'Built in'] as const
  let query = $state('')
  let filter = $state<(typeof filters)[number]>('All')
  const term = $derived(query.trim().toLowerCase())
  const modules = $derived(info.extensions.map((item) => {
    const hint = common[item.name.toLowerCase()] ?? ''
    const on = item.builtIn || enabled.includes(item.name)
    return { ...item, hint, on, group: item.builtIn ? 2 : hint ? 0 : 1 }
  }))
  const optional = $derived(modules.filter((item) => !item.builtIn))
  const defaults = $derived(optional.filter((item) => item.defaultEnabled).map((item) => item.name))
  const usingDefaults = $derived(optional.every((item) => item.on === item.defaultEnabled))
  const matches = $derived(modules.filter(({ name, on, builtIn, hint }) => {
    if (term && !(name + ' ' + hint).toLowerCase().includes(term)) return false
    if (filter === 'Built in') return builtIn
    if (filter === 'All') return true
    return !builtIn && (filter === 'Enabled' ? on : !on)
  }))

  function toggle(name: string) {
    enabled = enabled.includes(name) ? enabled.filter((key) => key !== name) : [...enabled, name]
  }
</script>

<section class="panel" aria-label="Extensions for PHP {info.version}">
  <div class="between tools">
    <label class="search-row">
      <Icon name="search" size="sm" />
      <input type="search" placeholder="Find an extension" aria-label="Find an extension" bind:value={query} />
    </label>
    <select aria-label="Filter extensions" bind:value={filter}>
      {#each filters as label}
        <option value={label}>{label}</option>
      {/each}
    </select>
    <button class="btn" disabled={disabled || usingDefaults} onclick={() => (enabled = [...defaults])}
      title="Restore the default extensions for this PHP version">
      <Icon name="rotate-cw" size="sm" />Restore defaults
    </button>
  </div>
  <div class="meta summary between wrap">
    <span role="status">
      {#if term || filter !== 'All'}
        {matches.length} {matches.length === 1 ? 'result' : 'results'}
      {:else}
        {enabled.length} of {optional.length} optional extensions enabled
      {/if}
    </span>
    {#if term || filter !== 'All'}
      <button class="text-btn" onclick={() => { query = ''; filter = 'All' }}>Clear filters</button>
    {/if}
  </div>
  {#each groups as title, index}
    {@const items = matches.filter((item) => item.group === index)}
    {#if index === 2 && items.length}
      <details open={!!term || filter === 'Built in'}>
        <summary>{title} ({items.length})</summary>
        <div class="built-in">
          <p class="meta row"><Icon name="lock-keyhole" size="sm" />Included in PHP and always enabled.</p>
          <div class="row wrap">
            {#each items as item}
              <span>{item.name}</span>
            {/each}
          </div>
        </div>
      </details>
    {:else if items.length}
      <h3>{title}</h3>
      <div class="modules">
        {#each items as item (item.name)}
          <div class="module">
            <div class="grow">
              <strong class="break">{item.name}</strong>
              {#if item.enabled !== item.on}<span class="edited" role="img" aria-label="Unsaved change"></span>{/if}
              {#if item.hint}<p class="meta">{item.hint}</p>{/if}
            </div>
            <button class="toggle" role="switch" aria-label={item.name}
              aria-checked={item.on} {disabled} onclick={() => toggle(item.name)}></button>
          </div>
        {/each}
      </div>
    {/if}
  {/each}
  {#if !matches.length}
    <div class="blank">
      <Icon name="search" size="lg" />
      {term || filter !== 'All' ? 'No extensions match these filters.' : 'No extensions were found.'}
    </div>
  {/if}
</section>
{#if info.extensionDir}
  <p class="meta path break">Extension folder · {info.extensionDir}</p>
{/if}

<style>
  .tools { padding: 16px 18px 10px; }
  .tools select { width: 128px; flex: none; }
  .tools .btn { min-height: 42px; }
  .summary { padding: 0 20px 13px; }
  .summary button { font-size: 0.83rem; }
  h3, summary {
    background: var(--subtle);
    border-top: 1px solid var(--line);
    font-size: 0.84rem;
    font-weight: 590;
    letter-spacing: 0;
    padding: 10px 20px;
  }
  summary { cursor: pointer; }
  summary:hover { color: var(--accent-ink); }
  .modules { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .module {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 53px;
    border-top: 1px solid var(--line);
    padding: 11px 20px;
    font-size: 0.91rem;
  }
  .module:nth-child(even) { border-left: 1px solid var(--line); }
  .module strong { font-weight: 610; }
  .edited { display: inline-block; width: 6px; height: 6px; border-radius: 50%; background: var(--accent); margin: 0 0 2px 7px; }
  .built-in { padding: 15px 20px; }
  .built-in div { margin-top: 12px; gap: 6px; }
  .built-in span {
    background: var(--subtle);
    font-size: 0.8rem;
    padding: 4px 7px;
    border-radius: 6px;
  }
  .path { margin-top: 14px; }
  @container (max-width: 565px) {
    .tools { flex-wrap: wrap; }
    .tools label { flex: 1; }
    .tools .btn { width: 100%; }
    .modules { grid-template-columns: 1fr; }
    .module:nth-child(even) { border-left: 0; }
  }
</style>
