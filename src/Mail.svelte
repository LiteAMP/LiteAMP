<script lang="ts">
  import { untrack } from 'svelte'
  import { mailDelete, mailList, mailRead, type MailMessage, type MailSummary, type Project } from './api'
  import { copy, errorText } from './workspace'
  import Icon from './Icon.svelte'
  import Badge from './Badge.svelte'
  import Modal from './Modal.svelte'

  let {
    project,
    count,
    running,
    disabled,
    edit,
    start,
    notify,
    refresh,
  }: {
    project: Project
    count: number
    running: boolean
    disabled: boolean
    edit: (enable: boolean) => void
    start: () => void
    notify: (message: string) => void
    refresh: () => Promise<void>
  } = $props()

  let messages = $state.raw<MailSummary[]>([])
  let selected = $state.raw<MailMessage>()
  let target = $state('')
  let listing = $state(false)
  let loading = $state(false)
  let deleting = $state(false)
  let confirm = $state<'message' | 'inbox'>()
  let error = $state('')
  let source = $state(false)
  let query = $state('')
  const filtered = $derived(
    messages.filter(
      (m) =>
        !query.trim() ||
        [m.subject, m.to, m.from].some((v) => v.toLowerCase().includes(query.trim().toLowerCase())),
    ),
  )
  const active = $derived(selected && filtered.some((m) => m.id === selected?.id) ? selected : undefined)
  const pending = $derived(disabled || deleting)
  const clock = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' })
  let revision = 0

  function size(bytes: number) {
    if (bytes < 1024) return bytes + ' B'
    return bytes < 1048576 ? (bytes / 1024).toFixed(1) + ' KiB' : (bytes / 1048576).toFixed(1) + ' MiB'
  }

  function reset() {
    target = ''
    selected = undefined
    loading = false
    source = false
  }

  async function load(quiet = false) {
    if (listing || deleting) return
    const id = revision
    listing = true
    if (!quiet) error = ''
    try {
      const next = await mailList()
      if (id !== revision) return
      messages = next
      if (target && !messages.some((m) => m.id === target)) reset()
    } catch (err) {
      if (id === revision) error = errorText(err)
    } finally {
      listing = false
    }
  }

  $effect(() => {
    // Count changes arrive from both the dashboard and tray. Poll as well
    // because a full inbox can replace old messages without changing size.
    if (count !== untrack(() => messages.length) || running) untrack(() => void load())
    if (running) {
      const timer = setInterval(() => {
        if (!document.hidden && !disabled && !confirm) void load(true)
      }, 4000)
      return () => clearInterval(timer)
    }
  })

  async function openMessage(id: string) {
    target = id
    error = ''
    selected = undefined
    loading = true
    try {
      const message = await mailRead(id)
      if (target !== id) return
      selected = message
      source = !message.text && !!message.html
    } catch (err) {
      if (target === id) error = errorText(err)
    } finally {
      if (target === id) loading = false
    }
  }

  async function remove() {
    if (pending || !confirm) return
    const clear = confirm === 'inbox'
    if (!clear && !selected) return
    const id = clear ? undefined : selected?.id
    deleting = true
    error = ''
    revision++
    try {
      messages = await mailDelete(project.id, id)
      reset()
      if (clear) query = ''
      notify(clear ? 'Inbox cleared' : 'Message deleted')
      await refresh()
    } catch (err) {
      error = errorText(err)
    } finally {
      confirm = undefined
      deleting = false
    }
  }

  async function copySettings() {
    try {
      await copy(
        [
          'MAIL_MAILER=smtp',
          'MAIL_SCHEME=smtp',
          'MAIL_HOST=127.0.0.1',
          'MAIL_PORT=' + project.mailPort,
          'MAIL_USERNAME=null',
          'MAIL_PASSWORD=null',
          'MAIL_ENCRYPTION=null',
        ].join('\n'),
      )
      notify('SMTP settings copied')
    } catch (err) {
      error = errorText(err)
    }
  }

  function cancel() {
    if (!deleting) confirm = undefined
  }
</script>

<section class="panel" aria-label="Mail tester">
  <div class="item">
    <span class="avatar"><Icon name="mail" size="lg" /></span>
    <div class="grow">
      <div class="row wrap">
        <h3>Mail tester</h3>
        <Badge
          label={running ? 'Listening' : project.mail ? 'Stopped' : 'Off'}
          tone={running ? 'on' : ''}
        />
      </div>
      <p class="meta break">
        {#if running}
          Capturing mail for <strong>{project.name}</strong> on this computer.
        {:else if project.mail}
          Start Apache and PHP to capture mail for <strong>{project.name}</strong>.
        {:else}
          Catch emails from <strong>{project.name}</strong> locally before they reach real recipients.
        {/if}
      </p>
    </div>
    {#if !project.mail}
      <button class="btn primary" onclick={() => edit(true)} {disabled}>Set up mail</button>
    {:else}
      <div class="row">
        {#if !running}
          <button class="btn primary" onclick={start} {disabled}
            ><Icon name="play" size="sm" />Start web &amp; mail</button
          >
        {/if}
        <button
          class="btn sq"
          title="Mail settings"
          aria-label="Mail settings"
          onclick={() => edit(false)}
          {disabled}
        >
          <Icon name="settings-2" size="sm" />
        </button>
      </div>
    {/if}
  </div>
  {#if project.mail}
    <div class="item connection">
      <div class="grow">
        <div class="parameters">
          <span>SMTP host <code>127.0.0.1</code></span>
          <span>Port <code>{project.mailPort}</code></span>
          <span>TLS <strong>Off</strong></span>
          <span>Auth <strong>None</strong></span>
        </div>
        <p class="meta">
          PHP mail() uses this inbox. Point your app’s SMTP client here to capture its mail too.
        </p>
      </div>
      <button class="btn" onclick={copySettings} title="Copy SMTP environment variables">
        <Icon name="copy" size="sm" />Copy .env
      </button>
    </div>
  {/if}
</section>

<div class="section-title">
  <div class="row">
    <h2>Inbox</h2>
    <span class="meta">{messages.length} {messages.length === 1 ? 'message' : 'messages'}</span>
  </div>
  <div class="row">
    <button class="btn" onclick={() => load()} disabled={listing || pending}>
      <Icon name="refresh-cw" size="sm" />Refresh
    </button>
    <button class="btn" onclick={() => (confirm = 'inbox')} disabled={!messages.length || pending}>
      <Icon name="trash-2" size="sm" />Clear inbox
    </button>
  </div>
</div>
{#if error}
  <div role="alert" class="field-error break">{error}</div>
{/if}
{#if messages.length}
  <section class="panel mailbox" aria-label="Captured emails">
    <div class="messages">
      <label class="search-row">
        <Icon name="search" size="sm" />
        <input aria-label="Search mail" type="search" placeholder="Search mail" bind:value={query} />
      </label>
      <div class="letters">
        {#each filtered as item (item.id)}
          <button
            class="letter"
            aria-pressed={target === item.id}
            onclick={() => openMessage(item.id)}
            disabled={deleting}
          >
            <span class="between">
              <strong class="ell" dir="auto">{item.subject || '(No subject)'}</strong>
              <time class="tiny" title={new Date(item.at).toLocaleString()}>{clock.format(item.at)}</time>
            </span>
            <span class="ell" dir="auto">{item.to || 'Undisclosed recipient'}</span>
            <span class="meta ell" dir="auto">{item.from || 'Unknown sender'}</span>
          </button>
        {:else}
          <p class="blank">No matching messages.</p>
        {/each}
      </div>
    </div>
    {#if active}
      {@const message = active}
      <article class="reader" aria-label="Selected message">
        <div class="between">
          <h3 class="grow break" dir="auto">{message.subject || '(No subject)'}</h3>
          <button
            class="icon-btn danger"
            aria-label="Delete message"
            title="Delete message"
            disabled={pending}
            onclick={() => (confirm = 'message')}
          >
            <Icon name="trash-2" size="sm" />
          </button>
        </div>
        <div class="meta">{new Date(message.at).toLocaleString()} · {size(message.size)}</div>
        <dl class="break">
          <dt>From</dt>
          <dd dir="auto">{message.from || 'Unknown sender'}</dd>
          <dt>To</dt>
          <dd dir="auto">{message.to || 'Undisclosed recipient'}</dd>
          {#if message.attachments.length}
            <dt>Files</dt>
            <dd>{message.attachments.join(', ')}</dd>
          {/if}
        </dl>
        {#if message.html}
          <div class="tabs">
            {#if message.text}
              <button aria-pressed={!source} onclick={() => (source = false)}>Plain text</button>
            {/if}
            <button aria-pressed={source} onclick={() => (source = true)}>HTML source</button>
          </div>
        {/if}
        <!-- Email body and headers are untrusted. Display source without loading any remote content. -->
        <pre class:plain={!source} dir="auto">{source
            ? message.html
            : message.text || '(Empty message)'}</pre>
      </article>
    {:else}
      <div class="reader blank">
        <Icon name="mail" size="lg" />
        <p>{loading ? 'Opening message…' : 'Select a message to inspect its contents.'}</p>
      </div>
    {/if}
  </section>
{:else}
  <section class="panel blank empty">
    <span class="avatar"><Icon name="mail" size="lg" /></span>
    <h3>{listing ? 'Checking for mail…' : 'No messages yet'}</h3>
    <p>
      {#if running}
        Trigger a test email in your project. Messages sent to this SMTP server appear here automatically.
      {:else if project.mail}
        Start web services, then send an email from your app to the local SMTP server.
      {:else}
        Enable the mail tester in project settings to inspect test emails. LiteAMP never forwards captured
        mail.
      {/if}
    </p>
  </section>
{/if}
<p class="meta retention">
  Kept in memory until LiteAMP quits. Each inbox holds up to 100 messages or 20 MiB, with a 5 MiB limit per
  email. Only the last four project inboxes are retained.
</p>

{#if confirm}
  <Modal title={confirm === 'inbox' ? 'Clear this inbox?' : 'Delete this message?'} dismiss={cancel}>
    <p class="break">
      {#if confirm === 'inbox'}
        This permanently clears all captured messages for <strong>{project.name}</strong>, including
        messages hidden by search.
      {:else}
        This removes <strong>{selected?.subject || '(No subject)'}</strong> from the local inbox.
      {/if}
    </p>
    <div class="dialog-bottom">
      <button class="btn" onclick={cancel} disabled={deleting}>Cancel</button>
      <button class="btn danger" onclick={remove} disabled={pending}>
        {confirm === 'inbox' ? 'Clear inbox' : 'Delete message'}
      </button>
    </div>
  </Modal>
{/if}

<style>
  .connection {
    background: color-mix(in srgb, var(--subtle) 46%, var(--surface));
    padding-block: 15px;
  }
  .parameters {
    display: flex;
    gap: 6px 21px;
    flex-wrap: wrap;
    font-size: 0.82rem;
    color: var(--muted);
  }
  .parameters strong,
  .parameters code {
    color: var(--ink);
    font-weight: 590;
    margin-left: 3px;
    user-select: text;
  }
  .mailbox {
    display: grid;
    grid-template-columns: minmax(205px, 34%) minmax(0, 1fr);
    height: clamp(320px, calc(100dvh - 414px), 730px);
  }
  .messages {
    border-right: 1px solid var(--line);
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .search-row {
    margin: 12px;
  }
  .letter {
    display: grid;
    justify-content: stretch;
    grid-template-columns: minmax(0, 1fr);
    gap: 4px;
    text-align: left;
    padding: 13px 15px;
    width: 100%;
    font-size: 0.86rem;
    border-top: 1px solid var(--line);
    font-weight: 450;
  }
  .letter .between {
    min-width: 0;
  }
  .letter time {
    white-space: nowrap;
    color: var(--muted);
    font-size: 0.72rem;
  }
  .letter .meta {
    font-size: 0.77rem;
  }
  .letter:hover {
    background: var(--hover);
  }
  .letter[aria-pressed='true'] {
    background: var(--tint);
    box-shadow: inset 3px 0 var(--accent);
  }
  .letter[aria-pressed='true'] strong {
    color: var(--accent-ink);
  }
  .letter:focus-visible {
    outline-offset: -3px;
  }
  .reader,
  .letters {
    overflow-y: auto;
    scrollbar-width: thin;
  }
  .reader {
    padding: 18px 22px;
    user-select: text;
  }
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 4px 14px;
    font-size: 0.86rem;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
  }
  .reader pre {
    margin-top: 14px;
    padding-top: 14px;
    border-top: 1px solid var(--line);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .reader pre.plain {
    font-family: inherit;
    font-size: 0.91rem;
  }
  .tabs {
    max-width: fit-content;
  }
  .tabs button {
    white-space: nowrap;
    font-size: 0.8rem;
  }
  .retention {
    margin-top: 14px;
  }
  .empty {
    min-height: 230px;
    gap: 8px;
  }
  .empty p {
    max-width: 405px;
  }
  .empty .avatar {
    width: 46px;
    height: 46px;
    border-radius: 13px;
    margin-bottom: 8px;
  }
  .field-error {
    margin-bottom: 10px;
  }
  @media (max-width: 700px) {
    .mailbox {
      grid-template-columns: 1fr;
      height: auto;
    }
    .messages {
      max-height: 245px;
      border-right: none;
      border-bottom: 1px solid var(--line);
    }
    .reader {
      max-height: 500px;
      padding: 16px;
    }
    .section-title {
      flex-wrap: wrap;
    }
  }
</style>
