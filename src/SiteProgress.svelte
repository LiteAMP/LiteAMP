<script lang="ts">
  import { onMount } from 'svelte'
  import type { SiteUpdate } from './dataTools'
  import Icon from './Icon.svelte'

  let { label, target, activity }: { label: string; target: string; activity?: SiteUpdate } = $props()
  const started = performance.now()
  let now = $state(started)
  const phase = $derived(activity?.phase ?? 'prepare')
  const db = $derived(activity?.database || 'database')
  const titles = $derived<Record<string, string>>({
    prepare: 'Preparing site tools',
    pause: 'Preparing the source site',
    scan: 'Counting files',
    copy: 'Copying files',
    recheck: 'Checking for file changes',
    verify: 'Checking snapshot files',
    safety: 'Saving a safety copy',
    export: 'Exporting ' + db,
    checkDatabase: 'Checking the ' + db + ' dump',
    resume: 'Restoring the previous service state',
    startDatabase: 'Starting the new database servers',
    import: 'Importing ' + db,
    restore: 'Restoring ' + db,
    rollback: 'Recovering ' + db + ' from the safety copy',
    configure: 'Updating site settings',
    save: 'Saving changes',
    cleanup: 'Cleaning up temporary files',
    delete: 'Removing snapshot files',
  })
  const title = $derived(titles[phase] ?? 'Working on the site')
  const counting = $derived(phase === 'scan')
  const files = $derived(['copy', 'recheck', 'verify', 'safety'].includes(phase))
  const sql = $derived(['export', 'import', 'restore', 'rollback', 'checkDatabase'].includes(phase))
  const total = $derived(files ? activity?.totalFiles : sql ? activity?.totalBytes : 0)
  const done = $derived((files ? activity?.files : activity?.bytes) ?? 0)
  const percent = $derived(total && done <= total ? Math.floor((100 * done) / total) : undefined)
  const elapsed = $derived(Math.max(0, Math.floor((now - started) / 1000)))
  const quiet = $derived(Math.max(0, Math.floor((now - (activity?.at ?? started)) / 1000)))
  const waiting = $derived(quiet >= 20)
  const count = new Intl.NumberFormat()
  const size = new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 })

  function bytes(value: number) {
    const unit = value < 1000 ? 0 : value < 1e6 ? 1 : value < 1e9 ? 2 : 3
    return size.format(value / 1000 ** unit) + ' ' + ['B', 'KB', 'MB', 'GB'][unit]
  }
  function clock(seconds: number) {
    return Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0')
  }

  onMount(() => {
    const timer = setInterval(() => (now = performance.now()), 1000)
    return () => clearInterval(timer)
  })
</script>

<section class="activity" class:waiting aria-label={label}>
  <div class="between summary">
    <span class="ell" title={target}>{label} · {target}</span>
    <span class="meta" role="timer">Elapsed {clock(elapsed)}</span>
  </div>
  <div class="meter">
    <div class="between">
      <div class="row">
        <Icon name={sql ? 'database' : files || counting ? 'folder-open' : 'refresh-cw'} />
        <h3 role="status">{title}</h3>
      </div>
      {#if percent !== undefined}<strong>{percent}%</strong>{/if}
    </div>
    <div class="track" role="progressbar" aria-label={title} aria-valuenow={percent}
      aria-valuemin="0" aria-valuemax="100">
      <div class:unknown={percent === undefined} style:width={percent === undefined ? undefined : percent + '%'}></div>
    </div>
    {#if activity && (files || counting)}
      <div class="between stats">
        <span>{count.format(activity.files)}{total && done <= total ? ' of ' + count.format(total) : ''} files{counting ? ' found' : phase === 'recheck' ? ' checked' : ''}</span>
        <span>{bytes(activity.bytes)}{activity.totalBytes && activity.bytes <= activity.totalBytes ? ' of ' + bytes(activity.totalBytes) : ''}</span>
      </div>
      {#if activity.folder}
        <div class="folder meta" dir="auto">{activity.folder}</div>
      {/if}
    {:else if activity && sql}
      <div class="stats">
        {bytes(activity.bytes)}{total ? ' of ' + bytes(total) : ''}
        {phase === 'export' ? 'written' : phase === 'checkDatabase' ? 'verified' : 'sent'}
      </div>
    {/if}
  </div>
  <div class="foot meta">
    {#if waiting}
      <div class="quiet">No new progress for {clock(quiet)}.</div>
      <span>Large files and database operations can take time. Keep LiteAMP open while it waits for the next update.</span>
    {:else}
      <span>{activity ? (quiet < 2 ? 'Updated just now' : 'Updated ' + quiet + 's ago') : 'Waiting for the first update'}</span>
      <span>Keep LiteAMP open until this finishes.</span>
    {/if}
  </div>
</section>

<style>
  .activity { display: grid; grid-template-columns: minmax(0, 1fr); gap: 14px; font-variant-numeric: tabular-nums; }
  .summary { font-weight: 560; gap: 12px; }
  [role='timer'] { white-space: nowrap; font-weight: 450; }
  .meter { border: 1px solid var(--purple-line); background: var(--banner); border-radius: 14px; padding: 18px; }
  .meter .row, strong { color: var(--accent-ink); }
  h3 { color: var(--ink); }
  strong { font-size: 1.12rem; }
  .track { height: 8px; margin: 14px 0 0; background: var(--purple-line); border-radius: 8px; overflow: hidden; }
  .track > div { height: 100%; background: var(--accent); border-radius: inherit; transition: width 180ms linear; }
  .unknown { width: 35%; animation: move 1.8s ease-in-out infinite alternate; }
  @keyframes move { from { transform: translateX(0); } to { transform: translateX(186%); } }
  .stats { font-size: .91rem; margin-top: 12px; flex-wrap: wrap; gap: 4px 12px; }
  .folder { margin-top: 6px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .foot { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 4px 12px; }
  .quiet { color: var(--orange); font-weight: 600; }
  .waiting .unknown { animation-play-state: paused; }
  @media (prefers-reduced-motion: reduce) {
    .track > div { transition: none; animation: none; }
  }
</style>
