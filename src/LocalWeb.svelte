<script lang="ts">
  import { onMount } from 'svelte'
  import { mapDomain, securityInfo, trustAuthority, type Project, type SecurityInfo } from './api'
  import { copy, errorText, siteUrl } from './workspace'
  import Badge from './Badge.svelte'
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'

  let {
    project,
    disabled,
    setup,
    review,
    edit,
    refresh,
    notify,
  }: {
    project: Project
    disabled: boolean
    setup: string | null
    review: boolean
    edit: () => void
    refresh: () => Promise<void>
    notify: (message: string) => void
  } = $props()

  let info = $state.raw<SecurityInfo>()
  let working = $state(false)
  let error = $state('')
  let confirmation = $state<'map' | 'unmap' | 'trust' | 'remove'>()
  const testDomain = $derived(project.host.endsWith('.test'))
  const pending = $derived(disabled || working)
  const labels = {
    map: 'Map domain',
    unmap: 'Remove mapping',
    trust: 'Trust certificate authority',
    remove: 'Remove trust',
  }
  const titles = {
    map: 'Map this local domain?',
    unmap: 'Remove this local mapping?',
    trust: 'Trust LiteAMP’s local authority?',
    remove: 'Remove trust for LiteAMP?',
  }

  function cancel() {
    if (!working) confirmation = undefined
  }

  async function check() {
    if (working) return
    working = true
    error = ''
    try {
      info = await securityInfo()
      await refresh()
    } catch (err) {
      info = undefined
      error = errorText(err)
    } finally {
      working = false
    }
  }

  async function apply() {
    if (pending || !confirmation || !info) return
    const change = confirmation
    working = true
    error = ''
    try {
      info =
        change === 'map' || change === 'unmap'
          ? await mapDomain(change === 'map', project.id)
          : await trustAuthority(change === 'trust', info.fingerprint)
      confirmation = undefined
      await refresh()
      if (change === 'map' && info.mapped) notify('Local domain mapped')
      if (change === 'unmap' && !info.mapped) notify('Local mapping removed')
      if (change === 'trust' && info.trusted) notify('Local certificate authority trusted')
      if (change === 'remove' && !info.trusted) notify('Trust removed')
    } catch (err) {
      confirmation = undefined
      error = errorText(err)
      await refresh()
    } finally {
      working = false
    }
  }

  async function copyCertificate() {
    if (!info?.certificate) return
    try {
      await copy(info.certificate)
      notify('Certificate location copied')
    } catch (err) {
      error = errorText(err)
    }
  }

  onMount(() => {
    if (review) void check()
  })
</script>

<div class="section-title">
  <h2>Project domains &amp; HTTPS</h2>
  {#if info}
    <button class="btn" onclick={check} disabled={pending}>
      <Icon name="refresh-cw" size="sm" />Check again
    </button>
  {/if}
</div>
<section class="panel local-web" aria-label="Local domain and HTTPS setup">
  <div class="item">
    <span class="avatar"><Icon name="globe" /></span>
    <div class="grow">
      <h3 class="break">{project.name}</h3>
      <div class="meta break address">{siteUrl(project)}</div>
    </div>
    <button class="btn" onclick={edit} disabled={pending}>
      <Icon name="settings-2" size="sm" />Edit address
    </button>
  </div>
  {#if !info}
    <div class="item">
      <div class="grow">
        {#if setup}<p class="note break">{setup}</p>{/if}
        <p class="meta">
          Review this project’s domain and the certificate authority shared by all LiteAMP sites.
          Trust changes and hosts file edits require your confirmation.
        </p>
      </div>
      <button class="btn" class:primary={!!setup} onclick={check} disabled={pending}>
        <Icon name="shield-check" size="sm" />{working ? 'Checking…' : 'Review setup'}
      </button>
    </div>
  {:else}
    <div class="item">
      <span class="avatar neutral"><Icon name="network" /></span>
      <div class="grow">
        <div class="row wrap">
          <h3>Local routing</h3>
          <Badge
            label={info.mapped ? 'Mapped' : info.domainReady ? 'Ready' : 'Needs setup'}
            tone={info.domainReady ? 'on' : 'warn'}
          />
        </div>
        <p class="meta break">
          {#if info.mapped}
            LiteAMP maps {project.host} to 127.0.0.1. Remove this entry before changing the domain or removing
            the project.
          {:else if testDomain && !info.domainReady}
            Add {project.host} to your hosts file to point it to 127.0.0.1.
          {:else if testDomain}
            {project.host} already resolves locally.
          {:else if project.host}
            Browsers route .localhost names to this computer automatically.
          {:else}
            This site uses 127.0.0.1. Set a .localhost or .test name in the project editor.
          {/if}
        </p>
      </div>
      {#if testDomain && (info.mapped || !info.domainReady)}
        <button
          class="btn"
          class:primary={!info.mapped}
          disabled={pending}
          onclick={() => (confirmation = info?.mapped ? 'unmap' : 'map')}
        >
          {info.mapped ? labels.unmap : labels.map}
        </button>
      {/if}
    </div>
    <div class="item">
      <span class="avatar neutral"><Icon name="lock-keyhole" /></span>
      <div class="grow">
        <div class="row wrap">
          <h3>Local certificate authority</h3>
          <Badge label={info.trusted ? 'Trusted' : 'Untrusted'} tone={info.trusted ? 'on' : 'warn'} />
        </div>
        <p class="meta">
          {#if !project.https}HTTPS is off for this project.
          {/if}
          {#if info.trusted}
            LiteAMP issues a certificate for each local HTTPS site.
          {:else}
            Trust this authority once for all LiteAMP HTTPS projects.
          {/if}
        </p>
      </div>
      <button
        class="btn"
        class:primary={!info.trusted && project.https}
        disabled={pending || !info.fingerprint}
        onclick={() => (confirmation = info?.trusted ? 'remove' : 'trust')}
      >
        {info.trusted ? labels.remove : 'Trust authority'}
      </button>
    </div>
    <div class="item certificate">
      {#if info.hint}<p class="meta break hint">{info.hint}</p>{/if}
      <details>
        <summary>Certificate details</summary>
        <div class="stack">
          <div>
            <p class="meta">SHA-256 fingerprint</p>
            <code class="break">{info.fingerprint}</code>
          </div>
          {#if info.certificate}
            <div class="row">
              <div class="grow">
                <p class="meta">Public certificate</p>
                <code class="break">{info.certificate}</code>
              </div>
              <button
                class="icon-btn"
                title="Copy certificate location"
                aria-label="Copy certificate location"
                onclick={copyCertificate}
              >
                <Icon name="copy" size="sm" />
              </button>
            </div>
          {/if}
        </div>
      </details>
    </div>
  {/if}
  {#if error}
    <div class="item">
      <p role="alert" class="field-error grow break">{error}</p>
      <button class="btn" onclick={check} disabled={pending}>Recheck</button>
    </div>
  {/if}
</section>

{#if confirmation && info}
  {@const change = confirmation}
  <Modal title={titles[change]} dismiss={cancel}>
    {#if change === 'map' || change === 'unmap'}
      <p>
        {change === 'map'
          ? 'LiteAMP will add this entry to the system hosts file. It affects all users on this computer.'
          : 'LiteAMP will remove its entry from the system hosts file. The site may stop resolving locally.'}
      </p>
      <code class="box break">127.0.0.1 {project.host}</code>
      <p>Your system may request administrator approval.</p>
    {:else}
      {#if change === 'trust'}
        <p>
          This adds LiteAMP’s local root certificate to a trust store. Apps that use that store can trust
          any certificate signed by this authority, across projects.
        </p>
        <p>Only proceed if you trust this LiteAMP installation. Keep its private key on this computer.</p>
      {:else}
        <p>
          Browsers may warn about all local sites using this authority. Your project files and HTTPS
          settings stay unchanged.
        </p>
      {/if}
      <div class="box">
        <p>SHA-256 fingerprint</p>
        <code class="break">{info.fingerprint}</code>
      </div>
      {#if info.hint}<p class="hint break">{info.hint}</p>{/if}
    {/if}
    <div class="dialog-bottom">
      <button class="btn" onclick={cancel} disabled={working}>Cancel</button>
      <button
        class="btn"
        class:primary={change === 'trust' || change === 'map'}
        class:danger={change === 'remove' || change === 'unmap'}
        onclick={apply}
        disabled={pending}
      >
        {working ? 'Applying…' : labels[change]}
      </button>
    </div>
  </Modal>
{/if}

<style>
  .local-web .item {
    padding-block: 16px;
  }
  .local-web .meta {
    margin-top: 3px;
  }
  .neutral {
    background: var(--subtle);
    color: var(--muted);
  }
  .local-web .address,
  .hint,
  code {
    user-select: text;
  }
  .hint {
    white-space: pre-wrap;
  }
  .certificate {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
  }
  summary {
    font-size: 0.86rem;
    font-weight: 540;
    cursor: pointer;
    color: var(--accent-ink);
  }
  details .stack {
    margin-top: 10px;
    gap: 10px;
    grid-template-columns: minmax(0, 1fr);
  }
  code {
    font-size: 0.84rem;
  }
  .note {
    font-size: 0.9rem;
  }
</style>
