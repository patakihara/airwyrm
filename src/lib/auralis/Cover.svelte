<script lang="ts">
  import Icon from '$lib/components/Icon.svelte';
  import { artUrl } from './api';

  export let art: string | null;
  export let kind: string;
  export let size = 32;
  /** How much of it has been heard, from 0 to 1. */
  export let progress: number | null = null;
  /** Its address where it is on this device. */
  export let file: string | null = null;

  let failed = false;
  $: src = file ?? artUrl(art);
  $: if (src) failed = false;
</script>

<div class="cover">
  {#if src && !failed}
    <img {src} alt="" loading="lazy" decoding="async" on:error={() => (failed = true)} />
  {:else}
    <Icon name={kind === 'album' ? 'disc' : kind === 'track' ? 'music' : kind === 'book' ? 'headphones' : kind === 'artist' ? 'user' : 'mic-2'} {size} />
  {/if}
  {#if progress && progress < 1}<span class="progress" aria-hidden="true"><b style="width: {progress * 100}%"></b></span>{/if}
</div>

<style>
  .cover {
    position: relative;
    display: grid;
    place-items: center;
    width: 100%;
    height: 100%;
    background: linear-gradient(135deg, var(--bg-surface) 0%, var(--bg-highlight) 100%);
    color: var(--text-subdued);
  }
  img { width: 100%; height: 100%; object-fit: cover; }
  .progress { position: absolute; right: 0; bottom: 0; left: 0; height: 4px; background: rgba(0, 0, 0, 0.45); }
  .progress b { display: block; height: 100%; background: var(--accent-primary); }
</style>
