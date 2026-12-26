<script lang="ts">
  /** What waits in the queue not in use. A tap brings it back whole, from the second it was left at. */
  import { _ } from 'svelte-i18n';
  import Icon from '$lib/components/Icon.svelte';
  import Cover from './Cover.svelte';
  import { clock } from './format';
  import { bringBack, type Resumable } from './resume';

  export let waiting: Resumable;
  /** On Home it is a card, and in the queue a row. */
  export let card = false;

  $: ({ row, at, more, words, cover } = waiting);
  $: title = $_(words.key, { values: words.values });
  // A book is named above, by its title.
  $: on = row && row.title !== words.values?.title ? row.title : '';
  $: facts = [at !== null && clock(at), more > 0 && $_('auralis.queue.only', { values: { n: more } })].filter(Boolean).join(' • ');
</script>

<button type="button" class:card on:click={() => void bringBack(waiting)} aria-label={[title, on, facts].filter(Boolean).join(', ')}>
  <span class="art">
    {#if cover}
      <img src={cover} alt="" loading="lazy" decoding="async" />
    {:else}
      <Cover art={row?.art ?? null} kind={waiting.queue === 'music' ? 'track' : row?.chapter === undefined ? 'episode' : 'book'} size={18} />
    {/if}
  </span>
  <span class="words">
    <span class="title">{title}</span>
    {#if on || facts}
      <small>
        {#if on}<span class="on">{on}</span>{/if}
        {#if facts}<span class="facts">{on ? `• ${facts}` : facts}</span>{/if}
      </small>
    {/if}
  </span>
  <span class="play" aria-hidden="true"><Icon name="play" size={18} /></span>
</button>

<style>
  button { display: flex; flex-shrink: 0; align-items: center; gap: var(--spacing-sm); width: 100%; min-height: 56px; padding: var(--spacing-xs); border: none; border-radius: var(--radius-md); background: none; color: var(--text-primary); font: inherit; text-align: left; cursor: pointer; -webkit-tap-highlight-color: transparent; }
  button:hover { background: var(--surface-subtle-hover); }
  .art { flex-shrink: 0; width: 40px; height: 40px; overflow: hidden; border-radius: var(--radius-sm); }
  .art img { width: 100%; height: 100%; object-fit: cover; }
  .words { display: flex; flex: 1; flex-direction: column; min-width: 0; }
  .title, .on { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .title { font-size: var(--font-size-base); font-weight: var(--font-weight-medium); }
  small { display: flex; gap: 0.3em; color: var(--text-secondary); font-size: var(--font-size-sm); }
  .facts { flex-shrink: 0; white-space: nowrap; }
  .play { display: grid; flex-shrink: 0; place-items: center; width: 44px; height: 44px; color: var(--text-secondary); }

  .card { width: calc(100% - 2 * var(--home-pad-x, 0px)); max-width: 480px; margin: 0 var(--home-pad-x, 0) var(--spacing-lg); padding: 8px; gap: 12px; border: 1px solid var(--border-color); background: var(--bg-surface); }
  .card .art { width: 58px; height: 58px; }
  .card .title { font-weight: var(--font-weight-semibold); }
  .card .play { color: var(--accent-primary); }
  .card:hover, .card:active { background: var(--bg-highlight); }
</style>
