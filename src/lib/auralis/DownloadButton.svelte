<script lang="ts">
  /** Keeps a book or an episode on this device, and shows how far that is. */
  import { onMount } from 'svelte';
  import { _ } from 'svelte-i18n';
  import Icon from '$lib/components/Icon.svelte';
  import { contextMenu } from '$lib/stores/ui';
  import { refKey, type Card } from './api';
  import { downloadOf, followDownloads } from './downloads';
  import { downloadItems, keepHere } from './spoken';

  export let it: Pick<Card, 'ref' | 'kind' | 'title' | 'sub' | 'art'>;
  /** Whether it is one of a list's, where a check says that an episode was played. */
  export let row = false;

  onMount(() => void followDownloads());
  $: mine = $downloadOf.get(refKey(it.ref));
  $: words = !mine ? $_('auralis.downloads.download')
    : mine.state === 'done' ? $_('auralis.downloads.isHere')
    : mine.state === 'failed' ? $_('auralis.downloads.failed')
    : $_('auralis.downloads.percent', { values: { percent: Math.round(mine.progress * 100) } });
  $: label = row ? `${words}: ${it.title}` : words;

  function press(e: MouseEvent) {
    if (!mine) return void keepHere(it);
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    contextMenu.set({ visible: true, x: box.left, y: box.bottom + 6, items: downloadItems(it, $_) });
  }
</script>

<button type="button" class="round" class:here={mine?.state === 'done'} class:failed={mine?.state === 'failed'} title={words} aria-label={label}
  aria-haspopup={mine ? 'menu' : undefined} on:click|stopPropagation={press}>
  {#if mine && (mine.state === 'waiting' || mine.state === 'loading')}
    <svg viewBox="0 0 24 24" width={row ? 22 : 24} height={row ? 22 : 24} aria-hidden="true">
      <circle class="track" cx="12" cy="12" r="10" />
      <circle class="done" cx="12" cy="12" r="10" pathLength="100" stroke-dasharray="{Math.max(2, mine.progress * 100)} 100" transform="rotate(-90 12 12)" />
      <rect x="9" y="9" width="6" height="6" rx="1" />
    </svg>
  {:else}
    <Icon name={mine?.state === 'failed' ? 'alert-circle' : mine?.state === 'done' && !row ? 'check-circle' : 'download'} size={row ? 20 : 22} />
  {/if}
</button>

<style>
  .round { display: flex; align-items: center; justify-content: center; flex-shrink: 0; width: 44px; height: 44px; border: none; border-radius: var(--radius-full); background: transparent; color: var(--text-primary); cursor: pointer; }
  .round:hover { background: var(--surface-subtle-hover, rgba(255, 255, 255, 0.12)); }
  .here { color: var(--accent-primary); }
  .failed { color: var(--error-color); }
  circle { fill: none; stroke-width: 2; }
  .track { stroke: color-mix(in srgb, currentColor 25%, transparent); }
  .done { stroke: var(--accent-primary); stroke-linecap: round; }
  rect { fill: currentColor; }
</style>
