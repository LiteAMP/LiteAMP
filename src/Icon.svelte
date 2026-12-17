<script lang="ts">
  let { name, size = '' }: { name: string; size?: 'sm' | 'lg' | '' } = $props()
</script>

<svg aria-hidden="true" class="icon {size}">
  {#if name === 'mail'}
    <svg viewBox="0 0 24 24">
      <rect x="2" y="4.5" width="20" height="15" rx="2.5" />
      <path d="M3 6.5 11 12a1.85 1.85 0 0 0 2 0l8-5.5" />
    </svg>
  {:else}
    <use href="/assets/icons.svg#{name}" />
  {/if}
</svg>
