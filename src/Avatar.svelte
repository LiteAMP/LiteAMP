<script lang="ts">
  import type { Project } from './api'
  import Icon from './Icon.svelte'

  let { project }: { project: Project } = $props()
  const color = $derived((project.mysql ? 1 : 0) + (project.postgresql ? 2 : 0))
</script>

<span class="avatar c{color}">
  <Icon name={['folder', 'box', 'database', 'waypoints'][color]} size="sm" />
</span>
