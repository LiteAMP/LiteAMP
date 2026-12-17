<script lang="ts">
  import { untrack } from 'svelte'
  import { chooseParent, type Snapshot, type Project } from './api'
  import { cloneSite, type SiteUpdate, type ToolActions } from './dataTools'
  import { domainIssue, localDomain, errorText } from './workspace'
  import Modal from './Modal.svelte'
  import Icon from './Icon.svelte'
  import Avatar from './Avatar.svelte'
  import Snapshots from './Snapshots.svelte'
  import SiteProgress from './SiteProgress.svelte'

  let {
    snapshot,
    project,
    disabled,
    busy = $bindable(),
    dismiss,
    refresh,
    notify,
  }: ToolActions & { snapshot: Snapshot; project: Project; dismiss: () => void } = $props()

  let cloning = $state(false)
  let activity = $state.raw<SiteUpdate>()
  let name = $state(untrack(() => {
    const base = project.name.slice(0, 55).trimEnd() + ' copy'
    const used = new Set(snapshot.projects.map((p) => p.name.toLowerCase()))
    let suggested = base
    for (let i = 2; used.has(suggested.toLowerCase()); ++i) suggested = base + ' ' + i
    return suggested
  }))
  let parent = $state(untrack(() => {
    const root = project.root.replace(/[\\/]+$/, '')
    return root.slice(0, Math.max(root.lastIndexOf('/'), root.lastIndexOf('\\')) + 1)
  }))
  let customFolder = $state<string>()
  let customHost = $state<string>()
  let error = $state('')
  let browsing = $state(false)
  const locked = $derived(disabled || busy || browsing)
  const folder = $derived(customFolder ?? localDomain(name).split('.')[0])
  const host = $derived(customHost ?? localDomain(name))
  const domain = $derived(host.trim().toLowerCase())
  const separator = $derived(snapshot.platform === 'windows' ? '\\' : '/')
  const destination = $derived(parent.trim().replace(/[\\/]+$/, '') + separator + folder)

  function validate() {
    if (!name.trim() || !parent.trim()) return 'Enter a project name and choose a parent folder.'
    if (snapshot.projects.some((p) => p.name.toLowerCase() === name.trim().toLowerCase()))
      return 'Another project already uses this name.'
    if (!/^[A-Za-z0-9_-]{1,64}$/.test(folder))
      return 'Use 1–64 letters, numbers, hyphens or underscores for the folder name.'
    if (/^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])$/i.test(folder))
      return 'That folder name is reserved. Choose another name.'
    if (!domain) return 'Enter a local domain for the copy.'
    const site = { ...project, id: '', host: domain, aliases: [], wildcard: false }
    return domainIssue(site, snapshot)?.message || ''
  }

  async function browse() {
    browsing = true
    error = ''
    try {
      const path = await chooseParent()
      if (path) parent = path
    } catch (err) {
      error = errorText(err)
    } finally {
      browsing = false
    }
  }

  async function clone() {
    if (locked) return
    error = validate()
    if (error) return
    activity = undefined
    busy = true
    try {
      await cloneSite(project.id, name.trim(), parent.trim(), folder, domain, (event) => (activity = event))
    } catch (err) {
      error = errorText(err)
    } finally {
      await refresh(true)
      busy = false
    }
    if (!error) {
      dismiss()
      notify(name.trim() + ' created · Review custom settings before starting')
    }
  }
</script>

<Modal title="Snapshots and cloning" wide locked={busy || browsing} {dismiss}>
  <div class="row gap">
    <Avatar {project} />
    <div class="grow">
      <h3 class="ell" title={project.name}>{project.name}</h3>
      <div class="meta ell" title={project.root}>{project.root}</div>
    </div>
  </div>
  <div class="tabs" role="group" aria-label="Site tools">
    <button onclick={() => (cloning = false)} aria-pressed={!cloning} disabled={locked}>
      <Icon name="history" size="sm" />Snapshots
    </button>
    <button onclick={() => (cloning = true)} aria-pressed={cloning} disabled={locked}>
      <Icon name="copy" size="sm" />Clone site
    </button>
  </div>
  {#if !cloning}
    <Snapshots {project} {disabled} {notify} {refresh} bind:busy />
  {:else if busy}
    <SiteProgress label="Cloning site" target={name.trim()} {activity} />
  {:else}
    <p>
      Copy the document root and initialized LiteAMP databases with new ports and credentials.
      LiteAMP pauses the source site while copying.
    </p>
    <label class="field">
      Project name
      <input bind:value={name} maxlength="90" disabled={locked} />
    </label>
    <div class="fields clone">
      <label class="field">
        Local domain
        <input value={host} oninput={(e) => (customHost = e.currentTarget.value)}
          placeholder="copy.localhost" spellcheck="false" disabled={locked} />
      </label>
      <label class="field">
        New folder name
        <input value={folder} oninput={(e) => (customFolder = e.currentTarget.value)}
          maxlength="64" spellcheck="false" disabled={locked} />
      </label>
    </div>
    <div class="field">
      <label for="clone-parent">Parent folder</label>
      <div class="row">
        <input id="clone-parent" bind:value={parent} placeholder="Choose a folder" disabled={locked} />
        <button class="btn" onclick={browse} disabled={locked}>
          <Icon name="folder-open" size="sm" />Browse
        </button>
      </div>
      {#if parent.trim() && folder}<code class="meta break">{destination}</code>{/if}
    </div>
    <p class="box">
      LiteAMP updates settings for its Joomla and WordPress templates. Review custom configuration
      and external connections before starting the copy.
    </p>
    {#if error}<div class="field-error break" role="alert">{error}</div>{/if}
    <div class="dialog-bottom">
      <button class="btn" onclick={dismiss} disabled={busy || browsing}>Cancel</button>
      <button class="btn primary" onclick={clone} disabled={locked}>
        <Icon name="copy" size="sm" />Create clone
      </button>
    </div>
  {/if}
</Modal>

<style>
  @media (min-width: 530px) {
    .clone { grid-template-columns: 1fr 1fr; }
  }
  .box, .meta { user-select: text; }
</style>
