<script lang="ts">
  let { label, tone = '' }: { label: string; tone?: string } = $props()
</script>

<span class="status {tone}">
  <span class="pip"></span>
  {label}
</span>
