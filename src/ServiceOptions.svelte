<script module lang="ts">
  import type { Project, ServiceId, Settings } from './api'
  import { databasePortKeys as ports } from './workspace'

  const keys = {
    apache: 'apacheOptions',
    php: 'phpOptions',
    mysql: 'mysqlOptions',
    postgresql: 'postgresOptions',
  } as const

  const logLevels = ['error', 'warn', 'info', 'debug'] as const

  type Common = { key: string; label: string; hint: string }
  type Field = Common &
    ({ kind: 'number'; min: number; max: number; unit?: string } | { kind: 'switch' } | { kind: 'select' })
  type Group = { title: string; fields: Field[] }
  type Options<S extends ServiceId> = Settings[(typeof keys)[S]]
  type AllowedKey<T> = {
    [K in keyof T]: T[K] extends number ? 'number' : T[K] extends boolean ? 'switch' : 'select'
  }
  type Types<S extends ServiceId> = AllowedKey<Options<S>> &
    (S extends keyof typeof ports ? Record<(typeof ports)[S], 'number'> : {})
  type FieldType<T> = { [K in keyof T]: { key: K; kind: T[K] } }[keyof T]
  type Schema = { [S in ServiceId]: { title: string; fields: (Field & FieldType<Types<S>>)[] }[] }

  const spec = {
    apache: [
      {
        title: 'Connections',
        fields: [
          {
            key: 'timeoutSec',
            kind: 'number',
            label: 'Request timeout',
            hint: 'How long Apache waits for network activity.',
            min: 1,
            max: 3600,
            unit: 'sec',
          },
          {
            key: 'keepAlive',
            kind: 'switch',
            label: 'Keep connections open',
            hint: 'Reuse one connection for multiple requests.',
          },
          {
            key: 'keepAliveTimeoutSec',
            kind: 'number',
            label: 'Keep-alive timeout',
            hint: 'Wait this long for another request on the same connection.',
            min: 1,
            max: 120,
            unit: 'sec',
          },
          {
            key: 'maxKeepAliveRequests',
            kind: 'number',
            label: 'Requests per connection',
            hint: 'Use 0 for unlimited requests with keep-alive.',
            min: 0,
            max: 10000,
          },
        ],
      },
      {
        title: 'Routing and diagnostics',
        fields: [
          {
            key: 'frontController',
            kind: 'switch',
            label: 'Route missing paths to index.php',
            hint: 'Send unmatched paths to the front controller when the project has one.',
          },
          {
            key: 'logLevel',
            kind: 'select',
            label: 'Error log level',
            hint: 'Debug records the most detail and can make log files grow quickly.',
          },
        ],
      },
    ],
    php: [
      {
        title: 'Development',
        fields: [
          {
            key: 'debug',
            kind: 'switch',
            label: 'PHP debug mode',
            hint: 'Display PHP errors and notices. Joomla logs them instead. For breakpoints, open Xdebug.',
          },
          {
            key: 'opcache',
            kind: 'switch',
            label: 'Enable OPcache',
            hint: 'Cache compiled scripts when this PHP installation supports OPcache.',
          },
        ],
      },
      {
        title: 'Memory and uploads',
        fields: [
          {
            key: 'memoryMb',
            kind: 'number',
            label: 'Memory limit',
            hint: 'Maximum memory a single PHP script can allocate.',
            min: 32,
            max: 4096,
            unit: 'MB',
          },
          {
            key: 'uploadMb',
            kind: 'number',
            label: 'Upload limit',
            hint: 'Maximum size of an individual file.',
            min: 1,
            max: 2048,
            unit: 'MB',
          },
          {
            key: 'postMb',
            kind: 'number',
            label: 'POST size limit',
            hint: 'Total request size. Allow room for all files and form data.',
            min: 2,
            max: 4096,
            unit: 'MB',
          },
          {
            key: 'maxFileUploads',
            kind: 'number',
            label: 'Files per request',
            hint: 'Maximum number of simultaneous file uploads.',
            min: 1,
            max: 500,
          },
        ],
      },
      {
        title: 'Execution and input',
        fields: [
          {
            key: 'maxExecutionSec',
            kind: 'number',
            label: 'Execution time limit',
            hint: 'Use 0 to remove the script time limit.',
            min: 0,
            max: 3600,
            unit: 'sec',
          },
          {
            key: 'maxInputSec',
            kind: 'number',
            label: 'Input parsing time',
            hint: 'Use 0 for unlimited input parsing time.',
            min: 0,
            max: 3600,
            unit: 'sec',
          },
          {
            key: 'maxInputVars',
            kind: 'number',
            label: 'Input variables',
            hint: 'Limits the entries accepted in each of GET, POST and COOKIE.',
            min: 100,
            max: 100000,
          },
        ],
      },
    ],
    mysql: [
      {
        title: 'Connections',
        fields: [
          {
            key: 'mysqlPort',
            kind: 'number',
            label: 'Default MySQL / MariaDB port',
            hint: 'Projects with their own port keep it when this default changes.',
            min: 1024,
            max: 65535,
          },
          {
            key: 'maxConnections',
            kind: 'number',
            label: 'Maximum connections',
            hint: 'Number of simultaneous client connections.',
            min: 10,
            max: 500,
          },
          {
            key: 'waitTimeoutSec',
            kind: 'number',
            label: 'Idle timeout',
            hint: 'Close inactive, non-interactive sessions after this interval.',
            min: 30,
            max: 86400,
            unit: 'sec',
          },
        ],
      },
      {
        title: 'Memory and packets',
        fields: [
          {
            key: 'bufferPoolMb',
            kind: 'number',
            label: 'InnoDB buffer pool',
            hint: 'Memory used to cache table data and indexes.',
            min: 16,
            max: 4096,
            unit: 'MB',
          },
          {
            key: 'maxPacketMb',
            kind: 'number',
            label: 'Maximum packet size',
            hint: 'Raise this for large SQL statements or imports.',
            min: 1,
            max: 1024,
            unit: 'MB',
          },
        ],
      },
      {
        title: 'Diagnostics',
        fields: [
          {
            key: 'slowQueryLog',
            kind: 'switch',
            label: 'Log slow queries',
            hint: 'Query text can include private data. Turn this off after troubleshooting.',
          },
          {
            key: 'longQueryMs',
            kind: 'number',
            label: 'Slow query threshold',
            hint: 'Log statements taking longer than this when slow logging is on.',
            min: 0,
            max: 60000,
            unit: 'ms',
          },
        ],
      },
    ],
    postgresql: [
      {
        title: 'Connections',
        fields: [
          {
            key: 'postgresPort',
            kind: 'number',
            label: 'Default PostgreSQL port',
            hint: 'Projects with their own port keep it when this default changes.',
            min: 1024,
            max: 65535,
          },
          {
            key: 'maxConnections',
            kind: 'number',
            label: 'Maximum connections',
            hint: 'Number of simultaneous client connections.',
            min: 10,
            max: 500,
          },
        ],
      },
      {
        title: 'Memory',
        fields: [
          {
            key: 'sharedBuffersMb',
            kind: 'number',
            label: 'Shared buffers',
            hint: 'Memory reserved for the database cache.',
            min: 16,
            max: 4096,
            unit: 'MB',
          },
          {
            key: 'workMemMb',
            kind: 'number',
            label: 'Working memory',
            hint: 'Per sort or hash operation. Multiple operations can run at once.',
            min: 1,
            max: 256,
            unit: 'MB',
          },
          {
            key: 'maintenanceWorkMemMb',
            kind: 'number',
            label: 'Maintenance memory',
            hint: 'Memory available to operations such as VACUUM or index creation.',
            min: 1,
            max: 1024,
            unit: 'MB',
          },
        ],
      },
      {
        title: 'Execution and diagnostics',
        fields: [
          {
            key: 'statementTimeoutMs',
            kind: 'number',
            label: 'Statement timeout',
            hint: 'Cancel statements after this interval. Use 0 for no timeout.',
            min: 0,
            max: 3600000,
            unit: 'ms',
          },
          {
            key: 'slowQueryMs',
            kind: 'number',
            label: 'Log slow statements',
            hint: 'Use −1 to disable or 0 to log every statement. SQL can contain private data.',
            min: -1,
            max: 3600000,
            unit: 'ms',
          },
        ],
      },
    ],
  } satisfies Schema

  function groups(service: ServiceId): Group[] {
    return spec[service]
  }

  function read(settings: Settings, id: ServiceId, key: string) {
    if (key === 'mysqlPort' || key === 'postgresPort') return settings[key]
    const values: Record<string, string | number | boolean> = settings[keys[id]]
    return values[key]
  }

  function validate(settings: Settings, id: ServiceId, field: Field): string {
    if (field.kind !== 'number') return ''
    const value = read(settings, id, field.key)
    if (typeof value !== 'number' || !Number.isInteger(value) || value < field.min || value > field.max) {
      return (
        'Enter a whole number from ' +
        field.min.toLocaleString('en') +
        ' to ' +
        field.max.toLocaleString('en') +
        '.'
      )
    }
    if (field.key === 'postMb' && settings.phpOptions.postMb <= settings.phpOptions.uploadMb) {
      return 'Choose more than ' + settings.phpOptions.uploadMb + ' MB to allow room for form data.'
    }
    if (
      (field.key === 'mysqlPort' || field.key === 'postgresPort') &&
      settings.mysqlPort === settings.postgresPort
    ) {
      return 'Choose different ports for MySQL or MariaDB and PostgreSQL.'
    }
    return ''
  }

  export function serviceIssue(settings: Settings, id: ServiceId) {
    for (const group of groups(id)) {
      const field = group.fields.find((f) => validate(settings, id, f))
      if (field) return field
    }
  }

  export function serviceChanged(settings: Settings, draft: Settings, id: ServiceId) {
    return groups(id).some((group) =>
      group.fields.some((field) => read(settings, id, field.key) !== read(draft, id, field.key)),
    )
  }

  export function resetOptions(draft: Settings, id: ServiceId, defaults: Settings) {
    Object.assign(draft[keys[id]], defaults[keys[id]])
    if (id === 'mysql' || id === 'postgresql') draft[ports[id]] = defaults[ports[id]]
  }
</script>

<script lang="ts">
  import { revealLog } from './api'
  import { errorText, serviceName, settingsNames } from './workspace'
  import Icon from './Icon.svelte'

  let {
    id,
    project,
    editPort,
    draft = $bindable(),
    settings,
    disabled,
    reset,
    web,
    edited,
  }: {
    id: ServiceId
    project: Project
    editPort: (id: 'mysql' | 'postgresql') => void
    draft: Settings
    settings: Settings
    disabled: boolean
    reset: () => void
    web: () => void
    edited: () => void
  } = $props()

  const name = $derived(settingsNames[id])
  const logLabel = $derived(
    'Show ' + serviceName(id, project) +
      (id === 'mysql' || id === 'postgresql' ? ' slow query log' : ' error log') +
      ' for ' + project.name,
  )
  let logError = $state('')
  let opening = $state(false)

  async function openLog() {
    opening = true
    logError = ''
    try {
      await revealLog(id)
    } catch (err) {
      logError = errorText(err)
    } finally {
      opening = false
    }
  }

  function change(key: string, value: number | string | boolean) {
    edited()
    if (key === 'mysqlPort' || key === 'postgresPort') {
      draft[key] = Number(value)
    } else {
      const values: Record<string, string | number | boolean> = draft[keys[id]]
      values[key] = value
    }
  }

  function inactive(key: string) {
    if (key === 'keepAliveTimeoutSec' || key === 'maxKeepAliveRequests')
      return !draft.apacheOptions.keepAlive
    if (key === 'longQueryMs') return !draft.mysqlOptions.slowQueryLog
    return false
  }
</script>

<div class="section-title service-title">
  <div class="row">
    <span class="service-logo {id}">
      {#if id === 'mysql'}<Icon name="database" />{:else}<img src="/assets/{id}.svg" alt="" />{/if}
    </span>
    <h2>{name} defaults</h2>
  </div>
  <div class="row wrap">
    <button
      class="btn"
      onclick={openLog}
      disabled={disabled || opening}
      title={logLabel}
      aria-label={logLabel}
    >
      <Icon name="folder-open" size="sm" />Project log
    </button>
    <button class="btn" onclick={reset} {disabled} title="Reset only {name} settings">
      <Icon name="rotate-cw" size="sm" />Reset to defaults
    </button>
  </div>
</div>
<div class="meta scope row wrap">
  <span class="grow">
    {#if id === 'mysql' || id === 'postgresql'}
      These defaults apply to all projects when the database starts. Custom project ports take priority.
    {:else}
      These settings apply to all projects the next time {name} starts.
    {/if}
  </span>
  {#if id === 'apache'}
    <button class="text-btn" onclick={web} {disabled}>
      Project ports and HTTPS<Icon name="chevron-right" size="sm" />
    </button>
  {/if}
</div>
{#if logError}<p class="field-error scope break" role="alert">{logError}</p>{/if}
{#each groups(id) as group}
  <section class="panel option-group" aria-label={group.title}>
    <h3>{group.title}</h3>
    {#each group.fields as field (field.key)}
      {@const inputId = 'setting-' + id + '-' + field.key}
      {@const problem = validate(draft, id, field)}
      {@const value = read(draft, id, field.key)}
      {@const changed = value !== read(settings, id, field.key)}
      {@const inactiveField = inactive(field.key) && !problem}
      <div class="option" class:inactive={inactiveField}>
        <div class="grow">
          <label for={inputId}>
            {field.label}
            {#if changed}<span class="edited" title="Unsaved change" role="img" aria-label="Unsaved change"
              ></span>{/if}
          </label>
          <p id={inputId + '-hint'} class="meta">{field.hint}</p>
          {#if field.key === 'mysqlPort' || field.key === 'postgresPort'}
            {@const key = field.key}
            {@const database = key === 'mysqlPort' ? 'mysql' : 'postgresql'}
            {@const pinned = project[key] != null}
            <div class="row wrap project-port">
              <span class="meta break">
                <strong>{project.name}</strong> · {project[key] ?? settings[key]}
                {#if pinned}
                  · Custom port
                {:else if changed && !problem}
                  → {draft[key]} after saving
                {:else}
                  · Workspace default
                {/if}
              </span>
              <button type="button" class="text-btn" {disabled} onclick={() => editPort(database)}>
                Edit project port<Icon name="chevron-right" size="sm" />
              </button>
            </div>
            {#if changed && !problem}
              <p class="meta note">
                {#if database === 'mysql'}
                  LiteAMP updates managed Joomla and WordPress sites that use the default.
                  Update other connections manually.
                {:else}
                  Update connection settings in apps that use the workspace default.
                {/if}
              </p>
            {/if}
          {/if}
          {#if problem}<div id={inputId + '-error'} class="field-error">{problem}</div>{/if}
          {#if field.key === 'postMb' && problem && Number.isInteger(draft.phpOptions.uploadMb) && draft.phpOptions.uploadMb > 0 && draft.phpOptions.uploadMb <= 2048}
            <button
              type="button"
              class="text-btn fix-size"
              {disabled}
              onclick={() => change('postMb', draft.phpOptions.uploadMb + 8)}
              >Set to {draft.phpOptions.uploadMb + 8} MB</button
            >
          {:else if field.key === 'memoryMb' && !problem && draft.phpOptions.memoryMb < draft.phpOptions.postMb}
            <p class="meta note">Consider increasing memory for scripts that process large requests.</p>
          {/if}
        </div>
        {#if field.kind === 'number'}
          <div class="quantity" class:invalid={!!problem}>
            <input
              id={inputId}
              type="number"
              min={field.min}
              max={field.max}
              step="1"
              value={Number.isFinite(value) ? Number(value) : ''}
              oninput={(event) => change(field.key, event.currentTarget.valueAsNumber)}
              aria-invalid={!!problem}
              aria-describedby={problem ? inputId + '-error' : inputId + '-hint'}
              aria-label={field.unit ? field.label + ' (' + field.unit + ')' : undefined}
              required
              disabled={disabled || inactiveField}
            />
            {#if field.unit}<span aria-hidden="true">{field.unit}</span>{/if}
          </div>
        {:else if field.kind === 'switch'}
          <button
            id={inputId}
            type="button"
            role="switch"
            class="toggle"
            aria-checked={!!value}
            aria-label={field.label}
            aria-describedby={inputId + '-hint'}
            onclick={() => change(field.key, !value)}
            {disabled}
          ></button>
        {:else}
          <select
            id={inputId}
            {value}
            aria-describedby={inputId + '-hint'}
            {disabled}
            onchange={(event) => change(field.key, event.currentTarget.value)}
          >
            {#each logLevels as level}
              <option value={level}>{level[0].toUpperCase() + level.slice(1)}</option>
            {/each}
          </select>
        {/if}
      </div>
    {/each}
  </section>
{/each}

<style>
  .service-title {
    margin: 0 0 6px;
    flex-wrap: wrap;
  }
  .service-title .service-logo {
    width: 27px;
  }
  .service-title .service-logo img {
    width: 27px;
    height: 27px;
  }
  .scope {
    margin-bottom: 15px;
  }
  .option-group + .option-group {
    margin-top: 15px;
  }
  .option-group h3 {
    font-size: 0.82rem;
    font-weight: 620;
    letter-spacing: 0;
    color: var(--muted);
    padding: 12px 20px;
    background: color-mix(in srgb, var(--subtle) 63%, var(--surface));
  }
  .option {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
    border-top: 1px solid var(--line);
    padding: 14px 20px;
  }
  .option label {
    font-size: 0.92rem;
    font-weight: 570;
  }
  .option .meta {
    margin-top: 2px;
  }
  .project-port {
    gap: 4px 12px;
    margin-top: 6px;
  }
  .project-port .meta { margin: 0; }
  .project-port strong { color: var(--ink); }
  .project-port button { font-size: .83rem; gap: 2px; }
  .option .field-error {
    font-size: 0.82rem;
    margin-top: 4px;
  }
  .fix-size {
    margin-top: 5px;
    font-size: 0.83rem;
  }
  .edited {
    background: var(--accent);
    width: 6px;
    height: 6px;
    display: inline-block;
    border-radius: 50%;
    margin: 0 0 2px 4px;
  }
  .quantity,
  select {
    width: 148px;
    flex: none;
  }
  .quantity {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .quantity input {
    min-height: 38px;
    flex: 1;
    font-variant-numeric: tabular-nums;
    padding-inline: 10px;
  }
  .quantity span {
    font-size: 0.81rem;
    color: var(--muted);
    width: 27px;
  }
  .quantity.invalid input {
    border-color: var(--red);
  }
  select {
    min-height: 38px;
    font-size: 0.89rem;
  }
  .inactive {
    color: var(--muted);
    background: color-mix(in srgb, var(--subtle) 45%, var(--surface));
  }
  .inactive input {
    background: var(--subtle);
    opacity: 0.8;
  }
  @media (max-width: 550px) {
    .option {
      padding: 13px 15px;
      gap: 11px;
      flex-wrap: wrap;
    }
    .option .grow {
      min-width: 155px;
    }
    .option-group h3 {
      padding-inline: 15px;
    }
    .quantity,
    select {
      width: 127px;
    }
  }
</style>
