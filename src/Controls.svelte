<script lang="ts">
  import type { Snapshot, Project, Service, ServiceId } from './api'
  import {
    serviceName,
    serviceStatus,
    projectStatus,
    projectIssue,
    siteUrl,
    adminUrl,
    missingRuntimes,
    type Action,
    type Progress,
  } from './workspace'
  import Icon from './Icon.svelte'
  import Badge from './Badge.svelte'
  import ServiceLogo from './ServiceLogo.svelte'

  let {
    snapshot,
    project,
    tray,
    pending,
    edit,
    editPhp,
    switchProject,
    openSite,
    openAdmin,
    copyUrl,
    terminal,
    composer,
    openTools,
    details,
    toggle,
    run,
    setup,
    setupWeb,
    recheck,
  }: {
    snapshot: Snapshot
    project: Project
    tray: boolean
    pending: Progress | null
    edit: () => void
    editPhp: () => void
    switchProject: () => void
    openSite: () => void
    openAdmin: () => void
    copyUrl: () => void
    terminal: () => void
    composer: () => void
    openTools?: (project: Project) => void
    setup: () => void
    setupWeb: () => void
    recheck: () => Promise<void>
    details: (id: ServiceId) => void
    toggle: (service: Service) => void
    run: (action: Action, service?: ServiceId, open?: boolean, port?: number) => void
  } = $props()

  const ready = $derived(snapshot.services.some((s) => s.id === 'apache' && s.running))
  const count = $derived(snapshot.services.filter((s) => s.running).length)
  const disabled = $derived(pending !== null)
  const alternative = $derived(snapshot.alternative ?? undefined)
  const missing = $derived(missingRuntimes(project, snapshot))
  const issue = $derived(projectIssue(project, snapshot))
  const recovering = $derived(snapshot.services.some((service) => service.recovering))
  const choosePhp = $derived(
    !tray && missing.includes('PHP') && (project.phpRuntime || snapshot.phpVersions.length),
  )
  const url = $derived(siteUrl(project))
  const admin = $derived(adminUrl(project))
</script>

{#snippet projectControls()}
  <div class={tray ? 'between' : 'hero-name'}>
    <button
      class="project-switch"
      onclick={switchProject}
      title={project.name}
      aria-label="Switch project, currently {project.name}"
      {disabled}
    >
      <span class="ell">{project.name}</span>
      <Icon name="chevron-down" size={tray ? 'sm' : 'lg'} />
    </button>
    <Badge {...projectStatus(project, snapshot, pending)} />
  </div>
  <div class="url row">
    <Icon name={project.https ? 'lock-keyhole' : 'globe'} size="sm" />
    <span class="ell" title={url}>{url}</span>
    <button class="icon-btn" title="Copy local URL" aria-label="Copy local URL" onclick={copyUrl}>
      <Icon name="copy" size="sm" />
    </button>
  </div>
  {#if alternative && tray}
    <div class="tray-warning">Port {project.port} is in use.</div>
  {/if}
  {#if tray && (issue || snapshot.httpsIssue || snapshot.webSetup)}
    <div class="tray-warning break">{issue || snapshot.httpsIssue || snapshot.webSetup}</div>
  {/if}
  {#if missing.length && !ready}
    <p class="setup-hint" class:tray>
      {#if choosePhp}
        Choose an available PHP version for this project.
      {:else}
        To start this project, set up {new Intl.ListFormat('en').format(missing)}.
      {/if}
    </p>
  {/if}
  <div class={tray ? 'tray-actions' : 'buttonbar'}>
    {#if recovering && !ready}
      <button class="btn" disabled>Waiting for shutdown…</button>
    {:else if (issue || snapshot.httpsIssue) && !ready}
      <button class="btn primary" onclick={tray ? setupWeb : edit} {disabled}>
        <Icon name="settings-2" size="sm" />{tray ? 'View settings' : 'Edit project'}
      </button>
    {:else if snapshot.webSetup && (ready || !missing.length)}
      <button class="btn primary" onclick={setupWeb} {disabled}>
        <Icon name="shield-check" size="sm" />Finish setup
      </button>
    {:else if ready}
      <button class="btn primary" onclick={openSite} {disabled}
        ><Icon name="app-window" size="sm" />Open site</button
      >
    {:else if choosePhp}
      <button class="btn primary" onclick={editPhp} {disabled}>
        <Icon name="settings-2" size="sm" />Choose PHP
      </button>
    {:else if missing.length}
      <button class="btn primary" onclick={setup}><Icon name="package" size="sm" />Set up runtimes</button>
    {:else if alternative}
      <button class="btn primary" onclick={() => run('start', undefined, true, alternative)} {disabled}>
        <Icon name="play" size="sm" />Use {alternative} &amp; start
      </button>
    {:else}
      <button class="btn primary" onclick={() => run('start', undefined, true)} {disabled}>
        <Icon name="play" size="sm" />Start &amp; open
      </button>
    {/if}
    {#if !tray && admin && ready && !snapshot.webSetup}
      <button class="btn" onclick={openAdmin} {disabled} title={admin} aria-label="Open admin">
        <Icon name="shield-check" size="sm" />Admin
      </button>
      <button class="btn sq" onclick={terminal} title="Terminal" aria-label="Terminal"
        ><Icon name="terminal" size="sm" /></button
      >
    {:else}
      <button class="btn" onclick={terminal}><Icon name="terminal" size="sm" />Terminal</button>
    {/if}
    {#if !tray}
      <button class="btn" onclick={composer} title="Composer" aria-label="Composer">
        <Icon name="package" size="sm" />Composer
      </button>
      {#if openTools}
        <button class="btn sq" title="Snapshots and cloning" aria-label="Snapshots and cloning"
          onclick={() => openTools?.(project)} {disabled}>
          <Icon name="history" size="sm" />
        </button>
      {/if}
      <button
        class="btn sq"
        title="Project settings"
        aria-label="Project settings"
        onclick={edit}
        {disabled}
      >
        <Icon name="settings-2" size="sm" />
      </button>
    {/if}
  </div>
{/snippet}

{#snippet groupActions()}
  {#if count}
    <button class="btn" onclick={() => run('restart')} title="Restart {project.name}" disabled={disabled || recovering}>
      <Icon name="rotate-cw" size="sm" />Restart
    </button>
    <button class="btn" onclick={() => run('stop')} title="Stop {project.name}" {disabled}
      ><Icon name="square" size="sm" />Stop project</button
    >
  {:else if !missing.length && !snapshot.httpsIssue && !issue}
    <button class="btn" onclick={() => run('start', undefined, false, alternative)} {disabled}>
      <Icon name="play" size="sm" />
      {alternative ? 'Start on ' + alternative : 'Start project'}
    </button>
  {/if}
{/snippet}

{#snippet serviceSwitch(service: Service)}
  {@const name = serviceName(service.id, project)}
  {#if !service.running && service.missing}
    <button
      class="runtime-link"
      onclick={service.id === 'php' && choosePhp ? editPhp : setup}
      aria-label="Set up {name}"
      >Set up</button
    >
  {:else}
    <button
      class="toggle"
      role="switch"
      aria-checked={service.running}
      aria-label="{name} service"
      title="{service.running ? 'Stop' : 'Start'} {name}"
      onclick={() => toggle(service)}
      disabled={disabled || service.recovering}
    ></button>
  {/if}
{/snippet}

{#if tray}
  <div class="tray-project">{@render projectControls()}</div>
  <section class="tray-list" aria-label="Services">
    <div class="between">
      <h2>Services</h2>
      <span class="meta">{count} of {snapshot.services.length} running</span>
    </div>
    {#each snapshot.services as service (service.id)}
      {@const status = serviceStatus(service, snapshot, pending)}
      {@const name = serviceName(service.id, project)}
      <div class="tray-service">
        <button
          class="tray-detail"
          onclick={() => details(service.id)}
          {disabled}
          aria-label="{name} details, {status.label}"
        >
          <ServiceLogo {project} id={service.id} />
          <span>{name}</span>
          <span class="meta ell"
            >{service.port ? ':' + service.port : service.version}{service.id === 'apache' && project.https
              ? ' / ' + project.httpsPort
              : ''}</span
          >
        </button>
        <span class="service-state {status.tone ?? ''}">{status.label}</span>
        {@render serviceSwitch(service)}
      </div>
    {/each}
  </section>
  <div class="tray-actions group-actions">{@render groupActions()}</div>
{:else}
  <section class="hero" aria-label="Current project">
    <div class="hero-main">
      <div class="overline">Current project</div>
      {@render projectControls()}
    </div>
  </section>
  {#if issue}
    <div class="alert" role="alert">
      <Icon name="triangle-alert" size="lg" />
      <div class="grow break">{issue}</div>
      <div class="row">
        <button class="btn" onclick={() => recheck()} {disabled}>Recheck</button>
        {#if !recovering}<button class="btn" onclick={edit} {disabled}>Edit project</button>{/if}
      </div>
    </div>
  {:else if snapshot.httpsIssue || alternative}
    <div class="alert" role="alert">
      <Icon name="triangle-alert" size="lg" />
      <div class="grow break">
        <strong
          >{alternative && snapshot.httpsIssue
            ? 'Ports ' + project.port + ' and ' + project.httpsPort + ' are unavailable'
            : 'Port ' + (alternative ? project.port : project.httpsPort) + ' is unavailable'}
        </strong>
        {#if project.port === 80 && project.https && project.httpsPort === 443}
          <p>Stop the other web server and recheck, or choose 8080 / 8443 in project settings.</p>
        {:else if snapshot.httpsIssue}
          <p>{snapshot.httpsIssue}</p>
        {:else}
          <p>Use {alternative} to keep the other service running, or edit this project’s port.</p>
        {/if}
      </div>
      <div class="row">
        <button class="btn" onclick={() => recheck()} {disabled}>Recheck</button>
        <button class="btn" onclick={edit} {disabled}>Edit ports</button>
      </div>
    </div>
  {:else if snapshot.webSetup}
    <div class="alert">
      <Icon name="shield-check" size="lg" />
      <div class="grow break">{snapshot.webSetup}</div>
      <button class="btn" onclick={setupWeb} {disabled}>Review setup</button>
    </div>
  {/if}
  <div class="section-title">
    <div class="row">
      <h2>Services</h2>
      <span class="services-count">{count} of {snapshot.services.length} running</span>
    </div>
    <div class="row">{@render groupActions()}</div>
  </div>
  <section class="panel" aria-label="Project services">
    <div class="service-grid table-head" aria-hidden="true">
      <span>Service</span><span>Version</span><span>Port</span><span>Status</span><span class="end"
        >Actions</span
      >
    </div>
    {#each snapshot.services as service (service.id)}
      {@const name = serviceName(service.id, project)}
      <div class="service-grid service-row">
        <button class="service-ident" onclick={() => details(service.id)} {disabled}>
          <ServiceLogo {project} id={service.id} />
          {name}
        </button>
        {#if service.id === 'php'}
          <button
            class="version version-choice"
            title={project.phpRuntime?.php || 'Workspace default'}
            aria-label="Change PHP version for {project.name}"
            onclick={editPhp}
            {disabled}
          >
            <span class="ell">{service.version === '—' ? 'Choose' : service.version}</span>
            <Icon name="pencil" size="sm" />
          </button>
        {:else}
          <span class="version ell" title={service.version}>{service.version || '—'}</span>
        {/if}
        <span class="port" data-empty={!service.port}>
          {#if service.id === 'apache' && project.https}
            <span title="HTTP port {service.port}">{service.port}</span>
            <span class="secure-port" title="HTTPS port {project.httpsPort}"
              ><Icon name="lock-keyhole" size="sm" />{project.httpsPort}</span
            >
          {:else}
            {service.port ?? '—'}
          {/if}
        </span>
        <div title={service.issue ?? undefined} class="status-cell">
          <Badge {...serviceStatus(service, snapshot, pending)} />
        </div>
        <div class="end row">
          {@render serviceSwitch(service)}
          {#if !service.missing}
            <button
              class="icon-btn restart"
              onclick={() => run('restart', service.id)}
              title="Restart {name}"
              aria-label="Restart {name}"
              disabled={disabled || !service.running}
            >
              <Icon name="rotate-cw" size="sm" />
            </button>
          {/if}
          <button
            class="icon-btn"
            title="{name} details"
            aria-label="{name} details"
            onclick={() => details(service.id)}
            {disabled}
          >
            <Icon name="ellipsis" size="sm" />
          </button>
        </div>
      </div>
    {/each}
  </section>
{/if}

<style>
  .version-choice {
    justify-self: start;
    max-width: 100%;
    color: var(--accent-ink);
    gap: 4px;
    font-size: inherit;
  }
  .version-choice:hover .ell {
    text-decoration: underline;
  }
  .hero-main .url {
    max-width: 57%;
  }
  .url .ell {
    user-select: text;
  }
  .secure-port {
    display: flex;
    align-items: center;
    gap: 3px;
    font-size: 0.78rem;
    color: var(--muted);
  }
  .secure-port :global(.icon) {
    width: 12px;
    height: 12px;
  }
  @media (max-width: 700px) {
    .hero-main .url {
      max-width: 80%;
    }
    .secure-port {
      display: inline-flex;
    }
  }
</style>
