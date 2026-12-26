<script lang="ts">
  /** How far through an episode the person is. The one playing moves along; the room is there with nothing to show too. */
  import { readable } from 'svelte/store';
  import type { Episode } from './api';
  import { underWay } from './episodes';
  import { itemTime } from './play';

  export let episode: Episode;
  /** It is what the player has now. */
  export let now = false;

  const still = readable(0);
  // Only the playing one follows the clock: a podcast can have a thousand of these.
  $: time = now ? itemTime : still;
  $: live = now && episode.duration && $time > 0 ? $time / episode.duration : null;
  $: share = live ?? underWay(episode);
</script>

<span class="bar" class:on={share !== null && share < 1} aria-hidden="true">
  {#if share !== null && share < 1}<b style="width: {(share * 100).toFixed(1)}%"></b>{/if}
</span>

<style>
  .bar { display: block; height: 3px; margin-top: 4px; overflow: hidden; border-radius: var(--radius-full); }
  .on { background: var(--bg-highlight); }
  b { display: block; height: 100%; border-radius: inherit; background: var(--accent-primary); }
</style>
