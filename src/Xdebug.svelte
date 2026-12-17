<script lang="ts">
  import { chooseXdebug, testXdebug, type PhpExtensions, type XdebugOptions } from './api'
  import { copy, errorText } from './workspace'
  import Icon from './Icon.svelte'

  let {
    info,
    options = $bindable(),
    install,
    installing,
    disabled,
    windows,
    runtimes,
    portInvalid,
  }: {
    info: PhpExtensions
    options: XdebugOptions
    install: () => Promise<void>
    installing: boolean
    disabled: boolean
    windows: boolean
    runtimes: () => void
    portInvalid: boolean
  } = $props()

  let checking = $state(false)
  let choosing = $state(false)
  let feedback = $state('')
  let connected = $state<boolean>()
  let selectionError = $state('')
  let copyMessage = $state('')
  const path = $derived(options.path || info.xdebugPath)
  const busy = $derived(disabled || checking || choosing)
  const trigger = 'XDEBUG_TRIGGER=1'

  function clearTest() {
    feedback = copyMessage = ''
    connected = undefined
  }

  async function browse() {
    choosing = true
    selectionError = ''
    try {
      const file = await chooseXdebug()
      if (file) {
        options.path = file
        options.enabled = true
      }
    } catch (err) {
      selectionError = errorText(err)
    } finally {
      choosing = false
    }
  }

  async function test() {
    checking = true
    clearTest()
    try {
      connected = await testXdebug(options.port)
      feedback = connected
        ? 'A listener responded on 127.0.0.1:' + options.port + '.'
        : 'No listener found. Start listening in your IDE and check the port.'
    } catch (err) {
      feedback = errorText(err)
    } finally {
      checking = false
    }
  }

  async function copyConfiguration() {
    try {
      const config = {
        version: '0.2.0',
        configurations: [{ name: 'Listen for Xdebug', type: 'php', request: 'launch', port: options.port }],
      }
      await copy(JSON.stringify(config, null, 2))
      copyMessage = 'Copied launch.json'
    } catch (err) {
      copyMessage = errorText(err)
    }
  }
</script>

<section class="panel" aria-label="Xdebug for PHP {info.version}">
  <div class="item">
    <span class="avatar"><Icon name="code-xml" /></span>
    <div class="grow">
      <h3 id="debugging">Step debugging</h3>
      <p class="meta">Pause at breakpoints and inspect variables in your IDE.</p>
    </div>
    {#if path || options.enabled}
      <div class="row">
        <span class="meta">{options.enabled ? 'On' : 'Off'}</span>
        <button role="switch" aria-labelledby="debugging" class="toggle"
          aria-checked={options.enabled} disabled={busy}
          onclick={() => (options.enabled = !options.enabled)}></button>
      </div>
    {:else if info.xdebugAvailable}
      <button class="btn primary" disabled={busy} onclick={install}>
        <Icon name={installing ? 'clock' : 'download'} size="sm" />
        {installing ? 'Installing…' : 'Install Xdebug ' + info.xdebugAvailable}
      </button>
    {/if}
  </div>
  {#if !path}
    <div class="item">
      <div class="grow">
        {#if info.xdebugAvailable}
          <p class="meta">Install the matching module from xdebug.org or choose a trusted local file.</p>
        {:else if windows}
          <h3>No matching download for PHP {info.version}</h3>
          <p class="meta">
            Choose a compatible thread-safe Xdebug DLL or switch to a supported build such as PHP 8.5 x64.
          </p>
          <button class="text-btn" onclick={runtimes} disabled={busy}>Manage PHP versions <Icon name="chevron-right" size="sm" /></button>
        {:else}
          <p class="meta">
            Install Xdebug for PHP {info.version} with your package manager, then refresh the list or choose its xdebug.so file.
          </p>
        {/if}
      </div>
      <button class="btn" onclick={browse} disabled={busy}>
        <Icon name="folder-open" size="sm" />Choose {windows ? 'DLL' : 'module'}
      </button>
    </div>
  {:else}
    <div class="item">
      <div class="grow">
        <h3>Start a session</h3>
        <p class="meta">
          {options.start === 'trigger'
            ? 'Connect only when the request includes an Xdebug trigger.'
            : 'Try connecting on every request, even when the IDE is closed.'}
        </p>
      </div>
      <select aria-label="Start a session" bind:value={options.start} disabled={busy}>
        <option value="trigger">On trigger</option>
        <option value="yes">Every request</option>
      </select>
    </div>
    <div class="item">
      <div class="grow">
        <h3><label for="debug-port">IDE port</label></h3>
        <p class="meta">Your IDE should listen on 127.0.0.1.</p>
      </div>
      <div class="row">
        <input id="debug-port" type="number" min="1024" max="65535" required
          bind:value={options.port} oninput={clearTest} disabled={busy} aria-invalid={portInvalid} />
        <button class="btn" onclick={test} disabled={busy || portInvalid}>
          <Icon name="cable" size="sm" />{checking ? 'Testing…' : 'Test connection'}
        </button>
      </div>
    </div>
    {#if portInvalid}
      <p class="result field-error" role="alert">Choose a port from 1024 to 65535.</p>
    {:else if feedback}
      <p role="status" class="result meta break" class:success={connected} class:field-error={!connected}>{feedback}</p>
    {/if}
    <details>
      <summary>{options.path ? 'Custom Xdebug module' : 'Xdebug module'}</summary>
      <div class="body">
        <p class="meta break">{path}</p>
        <div class="row wrap">
          <button class="btn" onclick={browse} disabled={busy}>
            <Icon name="folder-open" size="sm" />Choose another file
          </button>
          {#if options.path}
            <button class="text-btn" disabled={busy} onclick={() => {
              options.path = null
              if (!info.xdebugPath) options.enabled = false
            }}>{info.xdebugPath ? 'Use detected module' : 'Clear custom file'}</button>
          {/if}
        </div>
      </div>
    </details>
  {/if}
  {#if selectionError}<p class="result field-error break" role="alert">{selectionError}</p>{/if}
</section>

<details class="panel guide">
  <summary>Connect VS Code or PhpStorm</summary>
  <div class="body">
    <p><strong>VS Code</strong> · Install the PHP Debug extension. Add a listener to your project's <code>.vscode/launch.json</code>, then run “Listen for Xdebug”.</p>
    <div class="row wrap">
      <button class="btn" disabled={portInvalid} onclick={copyConfiguration}>
        <Icon name="copy" size="sm" />Copy launch.json
      </button>
      <span class="meta break" role="status">{copyMessage}</span>
    </div>
    <p><strong>PhpStorm</strong> · In Settings → PHP → Debug, set the Xdebug port to {portInvalid ? 'the IDE port above' : options.port}. Turn on “Listen for PHP Debug Connections”.</p>
    <p>
      Enable step debugging and apply your changes. Set a breakpoint in a PHP file.
      {#if options.start === 'trigger'}
        Visit a page that runs it and add <code>?{trigger}</code> to its URL, or <code>&amp;{trigger}</code> if the URL already has a query.
      {:else}
        Open a page that runs the file.
      {/if}
    </p>
  </div>
</details>

<style>
  .item { padding: 17px 20px; flex-wrap: wrap; }
  .item .grow { min-width: 210px; }
  .item .row { margin-left: auto; }
  input[type='number'] { width: 106px; }
  select { width: 180px; }
  details { border-top: 1px solid var(--line); }
  summary { cursor: pointer; padding: 15px 20px; font-size: 0.91rem; font-weight: 580; }
  summary:hover { color: var(--accent-ink); }
  .result { padding: 0 20px 15px; }
  .success { color: var(--green); }
  .guide { margin-top: 15px; }
  .body { padding: 0 20px 18px; display: grid; gap: 12px; font-size: 0.89rem; }
  .text-btn { margin-top: 6px; }
  code { color: var(--accent-ink); overflow-wrap: anywhere; }
</style>
