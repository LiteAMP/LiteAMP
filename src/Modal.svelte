<script lang="ts">
  import { onMount, type Snippet } from 'svelte'
  import Icon from './Icon.svelte'

  let {
    title,
    wide = false,
    locked = false,
    dismiss,
    children,
  }: {
    title: string
    wide?: boolean
    locked?: boolean
    dismiss: () => void
    children: Snippet
  } = $props()

  let dialog: HTMLDialogElement
  onMount(() => {
    dialog.showModal()
    dialog.querySelector<HTMLElement>('[data-focus]')?.focus()
    return () => dialog.close()
  })
</script>

<dialog
  bind:this={dialog}
  class:wide
  aria-labelledby="dialog-title"
  oncancel={(event) => {
    event.preventDefault()
    if (!locked) dismiss()
  }}
>
  <div class="dialog-top between">
    <h2 id="dialog-title">{title}</h2>
    <button class="icon-btn" onclick={dismiss} disabled={locked} aria-label="Close dialog"
      ><Icon name="x" /></button
    >
  </div>
  <div class="dialog-body">
    {@render children()}
  </div>
</dialog>
