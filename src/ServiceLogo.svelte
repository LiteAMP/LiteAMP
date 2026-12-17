<script lang="ts">
  import type { Project, ServiceId } from './api'
  import Icon from './Icon.svelte'

  let { project, id }: { project: Project; id: ServiceId } = $props()
</script>

<span class="service-logo {id}">
  {#if id === 'mysql' && project.mariadb}
    <Icon name="database" size="lg" />
  {:else}
    <img src="/assets/{id}.svg" alt="" />
  {/if}
</span>
