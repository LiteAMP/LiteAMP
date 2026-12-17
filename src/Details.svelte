<script lang="ts">
  import { onMount } from 'svelte'
  import { credentials, type Project, type Service, type Credentials } from './api'
  import { serviceName, copy, errorText, siteUrl } from './workspace'
  import Modal from './Modal.svelte'
  import Icon from './Icon.svelte'
  import Badge from './Badge.svelte'
  import ServiceLogo from './ServiceLogo.svelte'

  let {
    project,
    service,
    disabled,
    dismiss,
    settings,
    toggle,
    restart,
  }: {
    project: Project
    service: Service
    disabled: boolean
    dismiss: () => void
    settings: () => void
    toggle: () => void
    restart: () => void
  } = $props()
  const db = $derived(service.id === 'mysql' || service.id === 'postgresql')
  const name = $derived(serviceName(service.id, project))
  const missing = $derived(service.missing)
  let connection = $state.raw<Credentials>()
  let revealed = $state(false)
  let copied = $state(false)
  let error = $state('')

  onMount(() => {
    if (db && service.running) {
      credentials(service.id)
        .then((result) => (connection = result))
        .catch((err) => (error = errorText(err)))
    }
  })

  async function copyEnv(c: Credentials) {
    const snippet = [
      'DB_CONNECTION=' + (service.id === 'mysql' ? 'mysql' : 'pgsql'),
      'DB_HOST=' + c.host,
      'DB_PORT=' + c.port,
      'DB_DATABASE=' + c.database,
      'DB_USERNAME=' + c.user,
      'DB_PASSWORD=' + JSON.stringify(c.password),
    ].join('\n')
    try {
      error = ''
      await copy(snippet)
      copied = true
    } catch (err) {
      error = errorText(err)
    }
  }
</script>

<svelte:window onblur={() => (revealed = false)} />

{#snippet info(label: string, value: string | number)}
  <div class="info-row"><span>{label}</span><code>{value}</code></div>
{/snippet}

<Modal title={name + (db ? ' connection' : ' details')} {dismiss}>
  <div class="row">
    <ServiceLogo {project} id={service.id} />
    <strong class="grow">{name} {service.version}</strong>
    <Badge
      label={service.running ? 'Running' : missing ? 'Missing' : 'Stopped'}
      tone={service.running ? 'on' : missing ? 'warn' : ''}
    />
  </div>
  {#if service.issue}<p class="break">{service.issue}</p>{/if}
  <div class="box">
    {@render info('Project', project.name)}
    {#if db}
      {@render info('Host', connection?.host ?? '127.0.0.1')}
      {@render info('Port', connection?.port ?? service.port ?? '—')}
      {#if connection}
        {@render info('Database', connection.database)}
        {@render info('User', connection.user)}
        <div class="info-row">
          <span>Password</span>
          <div class="row">
            <code>{revealed ? connection.password : '••••••••'}</code>
            <button
              class="icon-btn"
              onclick={() => (revealed = !revealed)}
              aria-label={revealed ? 'Hide password' : 'Reveal password'}
            >
              <Icon name={revealed ? 'eye-off' : 'eye'} size="sm" />
            </button>
          </div>
        </div>
      {/if}
    {:else}
      {@render info('Document root', project.root)}
      {#if project.https}{@render info('HTTPS', siteUrl(project))}{/if}
      {@render info('HTTP', siteUrl(project, false))}
      {#if service.id === 'php' && project.mail}
        {@render info('SMTP', '127.0.0.1:' + project.mailPort)}
      {/if}
    {/if}
  </div>
  {#if missing}
    {#if !service.issue}<small>Set up {name} in Settings to start this service.</small>{/if}
  {:else if !db}
    <small>Apache and PHP run together. Starting or stopping one affects both.</small>
  {:else if connection}
    <small
      >The environment snippet includes the password. Paste it into your local configuration only.</small
    >
  {:else if !service.running}
    <small>Start {name} to see the project’s database credentials.</small>
  {/if}
  {#if error}<div role="alert" class="field-error break">{error}</div>{/if}
  <div class="buttonbar">
    <button class="btn" onclick={settings}
      ><Icon name="settings" size="sm" />{missing ? 'Set up' : 'Settings'}</button
    >
    {#if !missing}<button class="btn" onclick={toggle} {disabled}
        >{service.running ? 'Stop' : 'Start'}</button
      >{/if}
    {#if service.running}<button class="btn" onclick={restart} {disabled}>Restart</button>{/if}
    {#if connection}
      {@const c = connection}
      <button class="btn primary" onclick={() => copyEnv(c)}>
        <Icon name={copied ? 'check' : 'copy'} size="sm" />{copied ? 'Copied' : 'Copy .env'}
      </button>
    {/if}
  </div>
</Modal>

<style>
  .info-row {
    flex-wrap: wrap;
    gap: 4px 16px;
  }
  .info-row .row {
    min-width: 0;
  }
  .info-row code {
    min-width: 0;
    user-select: text;
  }
</style>
