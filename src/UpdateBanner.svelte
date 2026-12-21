<script lang="ts">
  import { onMount } from 'svelte'
  import type { AppUpdate } from './api'
  import { day, reminderDelay, reminderKey } from './updateNotice'
  import Icon from './Icon.svelte'

  let { offer, tray, review }: { offer: AppUpdate; tray: boolean; review: () => void } = $props()
  let snoozed = $state(false)
  let timer: ReturnType<typeof setTimeout>

  function sync(raw: string | null) {
    clearTimeout(timer)
    const delay = reminderDelay(raw, offer.version)
    snoozed = delay > 0
    if (delay) timer = setTimeout(() => (snoozed = false), delay)
  }

  function remindLater() {
    const value = JSON.stringify({ version: offer.version, until: Date.now() + day })
    sync(value)
    try { localStorage.setItem(reminderKey, value) } catch { /* Keep the reminder in this window. */ }
  }

  onMount(() => {
    sync(localStorage.getItem(reminderKey))
    const changed = (event: StorageEvent) => {
      if (event.key === reminderKey) sync(event.newValue)
    }
    window.addEventListener('storage', changed)
    return () => {
      clearTimeout(timer)
      window.removeEventListener('storage', changed)
    }
  })
</script>

{#if !snoozed}
  {#if tray}
    <button class="quick-update" onclick={review} aria-label="Review LiteAMP {offer.version} update">
      <Icon name="download" size="sm" />
      <span class="grow break">LiteAMP {offer.version} available</span>
      <Icon name="chevron-right" size="sm" />
    </button>
  {:else}
    <section class="update-banner" aria-label="LiteAMP update">
      <div class="summary row">
        <span class="symbol"><Icon name="download" /></span>
        <div class="break" role="status">
          <strong>LiteAMP {offer.version} is available</strong>
          <div class="meta">{offer.version.includes('-rc.') ? 'Release candidate' : offer.version.includes('-beta.') ? 'Beta release' : 'Stable release'} · {(offer.size / 1e6).toFixed(1)} MB</div>
        </div>
      </div>
      <div class="actions row">
        <button class="btn primary" onclick={review}>Review update</button>
        <button class="text-btn" onclick={remindLater} title="Hide this update for 24 hours">Remind me tomorrow</button>
      </div>
    </section>
  {/if}
{/if}

<style>
  .update-banner, .quick-update {
    display: flex;
    align-items: center;
    background: var(--banner);
    border: 1px solid var(--purple-line);
    gap: 12px;
  }
  .update-banner {
    flex-wrap: wrap;
    justify-content: space-between;
    padding: 14px 18px;
    margin-bottom: 16px;
    border-radius: var(--radius);
    font-size: 0.93rem;
  }
  .summary {
    min-width: 0;
    gap: 12px;
  }
  .symbol {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    flex: none;
    background: var(--surface);
    color: var(--accent-ink);
    border-radius: 10px;
  }
  .meta {
    margin-top: 3px;
    font-size: 0.8rem;
  }
  .actions {
    flex-wrap: wrap;
    gap: 7px 16px;
  }
  .actions button {
    font-size: 0.83rem;
    min-height: 34px;
  }
  .quick-update {
    text-align: left;
    margin: 0 10px 8px;
    padding: 8px 10px;
    border-radius: 9px;
    font-weight: 600;
    color: var(--accent-ink);
    font-size: 0.85rem;
  }
  .quick-update:hover {
    background: var(--tint);
  }
</style>
