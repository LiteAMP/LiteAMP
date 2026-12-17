<script lang="ts">
  import type { Project } from './api'
  import { copy, errorText, siteUrl } from './workspace'
  import Icon from './Icon.svelte'

  let { project, running, disabled, openSite }: {
    project: Project
    running: boolean
    disabled: boolean
    openSite: (project: Project, host: string) => void
  } = $props()
  const aliases = $derived(project.aliases ?? [])
  const limit = $derived(Math.min(63, 252 - project.host.length))
  let tenant = $state('')
  let copied = $state('')
  let error = $state('')
  const label = $derived(tenant.trim().toLowerCase())
  const valid = $derived(label.length <= limit && /^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/.test(label))

  async function copyAddress(url: string) {
    try {
      error = ''
      await copy(url)
      copied = url
    } catch (err) {
      error = errorText(err)
    }
  }
</script>

{#snippet link(host: string)}
  {@const url = siteUrl({ ...project, host })}
  <div class="row">
    {#if running}
      <button class="text-btn ell" {disabled} onclick={() => openSite(project, host)} title={url}>
        <span class="ell">{url}</span><Icon name="app-window" size="sm" />
      </button>
    {:else}
      <span class="ell" title={url}>{url}</span>
    {/if}
    <button class="icon-btn" onclick={() => copyAddress(url)}
      aria-label={copied === url ? 'Copied ' + url : 'Copy ' + url} title={copied === url ? 'Copied' : 'Copy URL'}>
      <Icon name={copied === url ? 'check' : 'copy'} size="sm" />
    </button>
  </div>
{/snippet}

<details>
  <summary class="break">
    {#if aliases.length}{aliases.length} {aliases.length === 1 ? 'alias' : 'aliases'}{/if}
    {#if project.wildcard}{aliases.length ? ' · ' : ''}*.{project.host}{/if}
  </summary>
  {#each aliases as alias}
    {@render link(alias)}
  {/each}
  {#if project.wildcard}
    <label class="row">
      <input placeholder={limit < 4 ? 'a' : 'team'} maxlength={limit} bind:value={tenant}
        aria-label={'Subdomain for ' + project.name} autocapitalize="none" spellcheck="false"
        aria-invalid={!!tenant && !valid} />
      <span class="break">.{project.host}</span>
    </label>
    {#if valid}
      {@render link(label + '.' + project.host)}
    {:else if tenant}
      <p class="field-error">Use one name with letters, digits or internal hyphens.</p>
    {/if}
  {/if}
  {#if error}<p class="field-error break" role="alert">{error}</p>{/if}
</details>

<style>
  details {
    margin-top: 7px;
    color: var(--muted);
    font-size: 0.81rem;
    min-width: 0;
  }
  summary {
    cursor: pointer;
    font-weight: 540;
    color: var(--accent-ink);
  }
  label {
    margin-block: 8px;
    flex-wrap: wrap;
    gap: 4px;
  }
  label input {
    width: min(110px, 100%);
    min-height: 34px;
    padding: 6px 9px;
    font-size: inherit;
  }
  .row { min-width: 0; }
  .text-btn { min-width: 0; font-size: inherit; }
  .icon-btn { flex-shrink: 0; }
</style>
