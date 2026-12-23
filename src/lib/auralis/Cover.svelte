<script lang="ts">
  import Icon from '$lib/components/Icon.svelte';
  import { artUrl } from './api';

  export let art: string | null;
  export let kind: string;
  export let size = 32;

  let failed = false;
  $: src = artUrl(art);
  $: if (src) failed = false;
</script>

<div class="cover">
  {#if src && !failed}
    <img {src} alt="" loading="lazy" decoding="async" on:error={() => (failed = true)} />
  {:else}
    <Icon name={kind === 'album' ? 'music' : 'headphones'} {size} />
  {/if}
</div>

<style>
  .cover {
    display: grid;
    place-items: center;
    width: 100%;
    aspect-ratio: 1;
    overflow: hidden;
    border-radius: 8px;
    background: var(--bg-highlight);
    color: var(--text-subdued);
  }
  img { width: 100%; height: 100%; object-fit: cover; }
</style>
