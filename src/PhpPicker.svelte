<script lang="ts">
  import { chooseBinary, type PhpRuntime, type PhpVersion, type Project, type Snapshot, type TemplateId } from './api'
  import { errorText } from './workspace'
  import Icon from './Icon.svelte'

  let {
    draft = $bindable(),
    choosing = $bindable(),
    snapshot,
    disabled,
    focusPhp = false,
    required = false,
    template,
  }: {
    draft: Project
    choosing: boolean
    snapshot: Snapshot
    disabled: boolean
    focusPhp?: boolean
    required?: boolean
    template?: TemplateId
  } = $props()

  const windows = $derived(snapshot.platform === 'windows')
  const binaries = $derived(windows ? (['php'] as const) : (['php', 'fpm'] as const))
  let custom = $state(false)
  let failure = $state('')

  function indexOf(runtime: PhpRuntime) {
    return snapshot.phpVersions.findIndex(
      (item) => item.php === runtime.php && (windows || item.fpm === runtime.fpm),
    )
  }

  const legacy = (version: string) => /^[57]\./.test(version)

  function label(item: PhpVersion) {
    const version = item.version === '—' ? 'PHP' : 'PHP ' + item.version + (legacy(item.version) ? ' · Legacy' : '')
    const duplicates = snapshot.phpVersions.filter((other) => other !== item && other.version === item.version)
    if (item.version !== '—' && !duplicates.length) return version
    const path = duplicates.some((other) => other.php === item.php) ? item.fpm : item.php
    return version + ' · ' + path
  }

  const defaultIndex = $derived(indexOf(snapshot.settings))
  const defaultVersion = $derived(snapshot.phpVersions[defaultIndex]?.version)
  const pin = $derived(draft.phpRuntime)
  const pinnedIndex = $derived(pin ? indexOf(pin) : -1)
  const fallback = $derived(defaultIndex < 0 && required ? '' : 'default')
  const choice = $derived(!pin ? fallback : custom || pinnedIndex < 0 ? 'custom' : String(pinnedIndex))
  const selected = $derived((pin ? snapshot.phpVersions[pinnedIndex]?.version : defaultVersion) ?? '')

  function select(value: string) {
    custom = value === 'custom'
    failure = ''
    if (custom) {
      draft.phpRuntime = { php: '', fpm: '' }
    } else if (value === 'default') {
      draft.phpRuntime = null
    } else {
      const { php, fpm } = snapshot.phpVersions[Number(value)]
      draft.phpRuntime = { php, fpm }
    }
  }

  async function browse(binary: keyof PhpRuntime) {
    choosing = true
    failure = ''
    try {
      const path = await chooseBinary()
      if (path && draft.phpRuntime) {
        custom = true
        draft.phpRuntime[binary] = path
      }
    } catch (err) {
      failure = errorText(err)
    } finally {
      choosing = false
    }
  }
</script>

<div class="field">
  <div class="php-row">
    <label class="row" for="site-php">
      <img src="/assets/php.svg" alt="" width="29" height="25" />PHP version
    </label>
    <select
      id="site-php"
      data-focus={focusPhp ? '' : undefined}
      value={choice}
      onchange={(event) => select(event.currentTarget.value)}
      title={pin?.php || snapshot.settings.php}
      disabled={disabled || choosing}
      {required}
    >
      <option value={fallback} disabled={!fallback}>
        Workspace default{defaultIndex < 0 ? ' · Not set up' : defaultVersion === '—' ? '' : ' · PHP ' + defaultVersion}
      </option>
      {#if snapshot.phpVersions.length}
        <optgroup label="Pin this project to">
          {#each snapshot.phpVersions as item, i}
            <option value={String(i)} title={item.php}>{label(item)}</option>
          {/each}
        </optgroup>
      {/if}
      <option value="custom">{windows ? 'Custom executable…' : 'Custom PHP and PHP-FPM…'}</option>
    </select>
  </div>
  {#if choice === 'custom' && draft.phpRuntime}
    <div class="custom">
      {#if !custom}
        <small class="note">The pinned PHP version is unavailable. Choose another version or update the path.</small>
      {/if}
      {#each binaries as binary}
        {@const name = binary === 'php' ? 'PHP CLI' : 'PHP-FPM'}
        <label for={'project-' + binary + '-path'}>{name}</label>
        <div class="row">
          <input
            id={'project-' + binary + '-path'}
            bind:value={draft.phpRuntime[binary]}
            oninput={() => (custom = true)}
            pattern={windows ? '[a-zA-Z]:(?:\\\\|/).+' : '/.+'}
            title="Enter an absolute path to a trusted executable."
            placeholder={windows ? 'C:\\php\\php.exe' : binary === 'php' ? '/usr/bin/php8.4' : '/usr/sbin/php-fpm8.4'}
            spellcheck="false"
            required
            disabled={disabled || choosing}
          />
          <button
            class="btn sq"
            type="button"
            aria-label={'Browse for ' + name}
            onclick={() => browse(binary)}
            disabled={disabled || choosing}
          >
            <Icon name="folder-open" size="sm" />
          </button>
        </div>
      {/each}
      <small>{windows ? 'Use a trusted, thread-safe PHP build for Apache 2.4.' : 'Choose matching PHP CLI and PHP-FPM versions.'}</small>
      {#if failure}<div class="field-error break" role="alert">{failure}</div>{/if}
    </div>
  {:else if !pin && defaultIndex < 0}
    <small class="note">Choose an installed version or set up PHP in Settings → Runtimes.</small>
  {:else if !pin && windows && snapshot.phpVersions.length === 1 && !legacy(selected)}
    <small>Install more PHP versions in Settings → Runtimes.</small>
  {/if}
  {#if legacy(selected)}
    <small class="note" role="status">
      {#if template === 'joomla'}
        The Joomla template requires PHP 8.3 or newer. For Joomla 3, add an existing folder instead.
      {:else if template === 'wordpress' && !selected.startsWith('7.4')}
        The WordPress template requires PHP 7.4 or newer.
      {:else}
        PHP {selected} no longer receives security fixes. Use only with trusted local sites.
      {/if}
    </small>
  {/if}
</div>

<style>
  .php-row {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 9px 18px;
    align-items: center;
  }
  .php-row select {
    text-overflow: ellipsis;
  }
  .custom {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 6px;
    border-radius: 10px;
    padding: 12px;
    background: var(--subtle);
  }
  .custom button {
    flex: none;
  }
  @media (max-width: 490px) {
    .php-row {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
