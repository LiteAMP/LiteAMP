<script lang="ts">
  import { onMount } from 'svelte'
  import { appInfo, openRepository, type AppInfo } from './api'
  import { copy, errorText } from './workspace'
  import Modal from './Modal.svelte'
  import Icon from './Icon.svelte'

  let { platform, dismiss }: { platform: string; dismiss: () => void } = $props()
  let info = $state.raw<AppInfo>()
  let error = $state('')
  let copied = $state(false)
  const os = $derived(platform === 'macos' ? 'macOS' : platform === 'windows' ? 'Windows' : 'Linux')
  const arch = $derived(info?.arch === 'x86_64' ? 'x64' : info?.arch === 'aarch64' ? 'ARM64' : info?.arch)

  onMount(() => {
    appInfo()
      .then((result) => (info = result))
      .catch((err) => (error = errorText(err)))
  })

  async function repository(action: 'copy' | 'open') {
    if (!info) return
    error = ''
    try {
      if (action === 'open') await openRepository()
      else {
        await copy(info.repository)
        copied = true
      }
    } catch (err) {
      error = errorText(err)
    }
  }
</script>

<Modal title="About LiteAMP" {dismiss}>
  <div class="about-hero row">
    <img src="/assets/mark.svg" width="48" height="48" alt="" />
    <div class="grow">
      <h3>LiteAMP</h3>
      <div class="meta">
        {#if info}Version {info.version} · {os} {arch}{:else}{os}{/if}
      </div>
    </div>
  </div>
  <p>
    Develop PHP sites locally with Apache, MySQL and PostgreSQL. Services run under your account and
    listen on this computer only.
  </p>
  {#if info}
    <div class="box">
      <h3>GitHub repository</h3>
      <div class="row">
        <button class="text-btn repo" onclick={() => repository('open')} title="Open on GitHub">
          <span>{info.repository}</span>
          <svg class="icon sm" aria-hidden="true" viewBox="0 0 24 24">
            <path d="M14 4h6v6M20 4l-9 9M10 5H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-4" />
          </svg>
        </button>
        <button
          class="icon-btn"
          onclick={() => repository('copy')}
          title="Copy repository URL"
          aria-label={copied ? 'Repository URL copied' : 'Copy repository URL'}
        >
          <Icon name={copied ? 'check' : 'copy'} size="sm" />
        </button>
      </div>
    </div>
  {/if}
  {#if error}<div role="alert" class="field-error break">{error}</div>{/if}
  <small
    >Built with Rust, Tauri and Svelte. Inter typeface, Lucide icons and Devicon service marks. PHP logo
    by Colin Viebrock, CC BY-SA 4.0.</small
  >
</Modal>

<style>
  .about-hero {
    padding: 18px;
    background: var(--banner);
    border-radius: 12px;
    gap: 14px;
  }
  .about-hero h3 {
    font-size: 1.3rem;
    letter-spacing: -0.04em;
  }
  .about-hero .meta {
    margin-top: 3px;
  }
  .box {
    padding-bottom: 10px;
  }
  .box h3 {
    font-size: 0.84rem;
  }
  .repo {
    min-width: 0;
    margin-right: auto;
    text-align: left;
    font-size: 0.86rem;
    white-space: normal;
    overflow-wrap: anywhere;
  }
  .repo:hover {
    text-decoration: underline;
  }
</style>
