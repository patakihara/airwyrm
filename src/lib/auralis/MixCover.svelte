<script lang="ts">
  /** The covers of what is in a mix, up to four of them side by side. */
  import Icon from '$lib/components/Icon.svelte';
  import Cover from './Cover.svelte';

  export let covers: string[];
  export let size = 32;
</script>

{#if covers.length}
  <div class="mosaic n{Math.min(covers.length, 4)}">
    {#each covers.slice(0, 4) as art, i (i)}<Cover {art} kind="show" size={size / 2} />{/each}
  </div>
{:else}
  <div class="none"><Icon name="blend" {size} /></div>
{/if}

<style>
  .mosaic { display: grid; grid-template: 1fr 1fr / 1fr 1fr; width: 100%; height: 100%; }
  .n1 { grid-template: 1fr / 1fr; }
  .n2 { grid-template-rows: 1fr; }
  .n3 > :global(:first-child) { grid-row: span 2; }
  .mosaic > :global(*) { min-width: 0; min-height: 0; overflow: hidden; }
  .none {
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
    background: linear-gradient(135deg, var(--bg-surface) 0%, var(--bg-highlight) 100%);
    color: var(--text-subdued);
  }
</style>
