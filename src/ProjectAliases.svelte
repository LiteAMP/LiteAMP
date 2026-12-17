<script lang="ts">
  import { tick } from 'svelte'
  import type { Project } from './api'
  import { maxAliases, siteUrl, supportsWildcard } from './workspace'
  import Icon from './Icon.svelte'

  let {
    draft = $bindable(),
    host,
    disabled,
    showAddress,
  }: {
    draft: Project
    host: string
    disabled: boolean
    showAddress: () => void
  } = $props()

  const aliases = $derived(draft.aliases ?? [])
  const wildcard = $derived(supportsWildcard(host))
  const example = $derived(siteUrl({ ...draft, host: (host.length > 248 ? 'a.' : 'team.') + host }))
  let list: HTMLDivElement
  let add: HTMLButtonElement

  // Replace the array so cancelled edits never mutate the saved project.
  async function addAlias() {
    const index = aliases.findIndex((name) => !name.trim())
    if (index === -1) draft.aliases = [...aliases, '']
    await tick()
    list.querySelectorAll('input')[index === -1 ? aliases.length - 1 : index]?.focus()
  }

  function editAlias(index: number, value: string) {
    draft.aliases = aliases.map((name, i) => (i === index ? value : name))
  }

  async function removeAlias(index: number) {
    draft.aliases = aliases.filter((_, i) => i !== index)
    await tick()
    const target = list.querySelectorAll('input')[Math.min(index, aliases.length - 1)] ?? add
    target.focus()
  }
</script>

<div class="field">
  <div class="between">
    <span>Domain aliases <small>({aliases.length}/{maxAliases})</small></span>
    <button
      type="button"
      class="text-btn"
      bind:this={add}
      onclick={addAlias}
      disabled={disabled || !host || aliases.length >= maxAliases}
    >
      <Icon name="plus" size="sm" /> Add alias
    </button>
  </div>
  <small>Extra .localhost names share this site’s folder, ports and PHP version.</small>
  <div class="aliases" bind:this={list}>
    {#each aliases as alias, index}
      <div class="row">
        <input
          value={alias}
          oninput={(event) => editAlias(index, event.currentTarget.value)}
          aria-label={'Domain alias ' + (index + 1)}
          maxlength="253"
          autocapitalize="none"
          autocomplete="off"
          spellcheck="false"
          placeholder="shop-preview.localhost"
          {disabled}
        />
        <button
          type="button"
          class="icon-btn"
          aria-label={'Remove alias ' + (index + 1)}
          title="Remove alias"
          onclick={() => removeAlias(index)}
          {disabled}
        >
          <Icon name="x" size="sm" />
        </button>
      </div>
    {/each}
  </div>
</div>

<div class="field wildcard">
  <label class="row">
    <input
      type="checkbox"
      checked={!!draft.wildcard}
      onchange={(event) => (draft.wildcard = event.currentTarget.checked)}
      disabled={disabled || (!wildcard && !draft.wildcard)}
    />
    Wildcard subdomains
  </label>
  {#if wildcard}
    <small class="break">
      *.{host} covers one level under the primary domain, such as <span>{example}</span>.
    </small>
  {:else}
    <small>
      {host ? 'Wildcards require a .localhost domain with up to 251 characters.' : 'Set a .localhost domain to use aliases and wildcard subdomains.'}
    </small>
    <button class="text-btn" type="button" onclick={showAddress} {disabled}>Edit local domain</button>
  {/if}
</div>

<style>
  .aliases {
    display: grid;
    gap: 6px;
  }
  .wildcard {
    border-top: 1px solid var(--line);
    padding-top: 12px;
  }
  .wildcard label {
    cursor: pointer;
  }
  .wildcard small {
    padding-left: 26px;
  }
  .wildcard span {
    color: var(--accent-ink);
    user-select: text;
  }
  .wildcard button {
    justify-self: start;
    margin-left: 26px;
  }
</style>
