<script lang="ts">
  import type { Snippet } from 'svelte'
  import type { Project, Snapshot } from './api'
  import { localDomain, siteUrl, suggestedPorts, type AddressSection } from './workspace'
  import Icon from './Icon.svelte'
  import ProjectAliases from './ProjectAliases.svelte'

  let {
    draft = $bindable(),
    automatic = $bindable(),
    open = $bindable(),
    section = $bindable(),
    children,
    project,
    snapshot,
    disabled,
  }: {
    draft: Project
    automatic: boolean
    open: boolean
    section: AddressSection
    children?: Snippet
    project: Project
    snapshot: Snapshot
    disabled: boolean
  } = $props()
  const domain = $derived(automatic ? localDomain(draft.name) : draft.host)
  const host = $derived(domain.toLowerCase().trim())
  const preview = $derived(siteUrl({ ...draft, host }))
  const standard = $derived(draft.port === 80 && draft.https && draft.httpsPort === 443)
  const available = $derived(suggestedPorts(snapshot, project.id))
  const panels = [
    ['address', 'Address'],
    ['aliases', 'Aliases & wildcard'],
    ['rewrites', 'URL rewrites'],
  ] as const
  const modes = $derived([
    [
      'inherit',
      'Workspace default',
      snapshot.settings.apacheOptions.frontController
        ? 'Follow Apache settings. Route missing URLs to index.php when it exists.'
        : 'Follow Apache settings. Serve existing files only.',
    ],
    ['frontController', 'Route to index.php', 'Send missing URLs to the required index.php in the document root.'],
    ['filesOnly', 'Existing files only', 'Return 404 for missing files. Useful for static sites.'],
    [
      'htaccess',
      'Use .htaccess',
      'For trusted sites only. Allow Apache rewrites, headers and symbolic links without the index.php fallback.',
    ],
  ] as const)

  let details: HTMLDetailsElement
  $effect(() => {
    if (open && section) details.scrollIntoView({ block: 'nearest' })
  })
</script>

<details bind:open bind:this={details}>
  <summary>
    <div class="row">
      <Icon name={draft.https ? 'lock-keyhole' : 'globe'} size="sm" />
      <div class="grow">
        <span class="ell" title={preview}>{preview}</span>
        <small>Domain, ports &amp; HTTPS · Aliases &amp; rewrites</small>
      </div>
      <Icon name={open ? 'chevron-down' : 'chevron-right'} size="sm" />
    </div>
  </summary>
  <div class="web-address stack">
    <div class="tabs row" role="group" aria-label="Site routing">
      {#each panels as [key, label]}
        <button type="button" aria-pressed={section === key} onclick={() => (section = key)} {disabled}>
          {label}
        </button>
      {/each}
    </div>
    {#if section === 'address'}
      {@render addressFields()}
      {@render children?.()}
    {:else if section === 'aliases'}
      <ProjectAliases bind:draft {host} {disabled} showAddress={() => (section = 'address')} />
    {:else}
      <div class="modes" role="radiogroup" aria-label="URL rewrites">
        {#each modes as [key, label, help]}
          <label class="row">
            <input
              type="radio"
              name="rewrite"
              value={key}
              aria-label={label}
              aria-describedby={'rewrite-' + key}
              checked={(draft.rewrite ?? 'inherit') === key}
              onchange={() => (draft.rewrite = key)}
              {disabled}
            />
            <span class="grow">{label}<small id={'rewrite-' + key}>{help}</small></span>
          </label>
        {/each}
      </div>
    {/if}
  </div>
</details>

{#snippet addressFields()}
    <div class="field">
      <label for="project-domain">Local domain</label>
      <div class="row">
        <input
          id="project-domain"
          value={domain}
          oninput={(event) => {
            draft.host = event.currentTarget.value
            automatic = false
          }}
          maxlength="253"
          autocapitalize="none"
          spellcheck="false"
          placeholder={automatic ? 'my-project.localhost' : '127.0.0.1'}
          {disabled}
        />
        <button
          type="button"
          class="btn"
          class:generated={automatic}
          aria-pressed={automatic}
          title="Generate a .localhost domain from the project name"
          onclick={() => {
            draft.host = domain
            automatic = !automatic
          }}
          {disabled}
        >
          <Icon name={automatic ? 'check' : 'refresh-cw'} size="sm" />Auto
        </button>
      </div>
      {#if project.host.endsWith('.test') && project.host !== host}
        <small class="note"
          >Remove any mapping for {project.host} in Settings before changing this domain.</small
        >
      {:else if host.endsWith('.test')}
        <small
          >After saving, map this .test domain in Settings. Your system may ask for administrator approval.</small
        >
      {:else}
        <small
          >Use .localhost for automatic routing, .test for a hosts entry, or leave blank for 127.0.0.1.</small
        >
      {/if}
    </div>
    <div class="ports">
      <label class="field"
        >HTTP port
        <input bind:value={draft.port} type="number" min="80" max="65535" required {disabled} />
      </label>
      <div class="field">
        <label class="row" for="secure-web">
          <input id="secure-web" type="checkbox" bind:checked={draft.https} {disabled} />HTTPS (SSL)
        </label>
        <input
          aria-label="HTTPS port"
          bind:value={draft.httpsPort}
          type="number"
          min="443"
          max="65535"
          required={draft.https}
          disabled={disabled || !draft.https}
        />
      </div>
      <button
        type="button"
        class="btn"
        {disabled}
        onclick={() => {
          const useHigh = standard
          draft.port = useHigh ? available.port : 80
          draft.https = true
          draft.httpsPort = useHigh ? available.httpsPort : 443
        }}
        >{standard ? 'Use ' + available.port + ' / ' + available.httpsPort : 'Use 80 / 443'}</button
      >
    </div>
    <div class="address-preview">
      {#if draft.https}
        <small>LiteAMP opens HTTPS by default. Review local certificate trust in Settings.</small>
      {/if}
      {#if standard}
        <small>Use a unique local domain to share ports 80 and 443 with other sites.</small>
      {/if}
      {#if snapshot.platform !== 'windows' && (draft.port === 80 || (draft.https && draft.httpsPort === 443))}
        <small class="note">If your system restricts these ports, use {available.port} and {available.httpsPort}.</small>
      {/if}
    </div>
{/snippet}

<style>
  details {
    min-width: 0;
  }
  summary {
    cursor: pointer;
    list-style: none;
    padding: 10px 13px;
    background: var(--subtle);
    border-radius: 10px;
    font-size: 0.89rem;
    font-weight: 570;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary .row {
    gap: 12px;
  }
  summary span,
  summary small {
    display: block;
  }
  summary small {
    font-weight: 430;
  }
  summary:hover {
    color: var(--accent-ink);
  }
  .web-address {
    gap: 12px;
    border-bottom: 1px solid var(--line);
    padding-block: 14px;
    grid-template-columns: minmax(0, 1fr);
  }
  .tabs button {
    font-size: 0.85rem;
    padding-inline: 5px;
    align-self: stretch;
  }
  .modes {
    display: grid;
    gap: 6px;
  }
  .modes label {
    padding: 10px 12px;
    border-radius: 10px;
    border: 1px solid var(--line);
    font-size: 0.89rem;
    font-weight: 560;
    cursor: pointer;
  }
  .modes label:has(:checked) {
    border-color: var(--purple-line);
    background: var(--tint);
  }
  .modes small {
    display: block;
    font-weight: 430;
  }
  .modes input[type='radio'] {
    width: 17px;
    min-height: 0;
    height: 17px;
    margin: 0;
    padding: 0;
    accent-color: var(--accent);
    flex: none;
  }

  .ports {
    align-items: end;
    display: grid;
    grid-template-columns: 1fr 1fr auto;
    gap: 12px;
  }
  .ports .btn {
    min-height: 42px;
  }
  .ports input:disabled {
    background: var(--subtle);
    color: var(--light);
  }
  .generated {
    background: var(--tint);
    color: var(--accent-ink);
    border-color: var(--purple-line);
  }
  .address-preview small {
    display: block;
    margin-top: 4px;
  }

  @media (max-width: 490px) {
    .ports {
      grid-template-columns: 1fr 1fr;
    }
    .ports .btn {
      grid-column: span 2;
    }
  }
</style>
