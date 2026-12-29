<script lang="ts">
  /** Finds, filters and sorts a podcast's episodes, above its list. */
  import { _ } from 'svelte-i18n';
  import Icon from '$lib/components/Icon.svelte';
  import { addToast } from '$lib/stores/toast';
  import { contextMenu } from '$lib/stores/ui';
  import type { Episode, EpisodeSort } from './api';
  import { choiceOf, choose as keep, FILTERS, listed, ownSort, shuffle, SORTS, type Choice } from './episodes';

  /** The podcast's key, which its choice is kept under. */
  export let show: string;
  export let episodes: Episode[];
  /** The order they come in, as Auralis says. */
  export let given: EpisodeSort | undefined;
  /** Reads the podcast again. */
  export let reload: () => Promise<void>;
  /** Goes to the last episode of the list. Null while there is no need to. */
  export let toEnd: (() => void) | null = null;
  /** What the list draws, and in what order. */
  export let shown: Episode[] = [];
  export let sort: EpisodeSort = 'newest';

  let wanted = '';
  let choice: Choice = choiceOf(show);
  let of = show;
  $: if (show !== of) {
    of = show;
    wanted = '';
    choice = choiceOf(show);
  }
  $: shown = listed(episodes, choice, wanted);
  $: narrowed = shown.length !== episodes.length;

  function choose(change: Partial<Choice>) {
    choice = { ...choice, ...change };
    keep(show, choice);
  }

  $: sort = choice.sort ?? given ?? ownSort(episodes);

  /** Counts the orders picked: only the last one stands. */
  let picks = 0;
  async function pick(wanted: EpisodeSort) {
    const mine = ++picks;
    if (wanted !== 'random') return choose({ sort: wanted });
    const at = show;
    try {
      await shuffle(at);
      if (mine === picks && at === show) await reload();
      if (mine === picks && at === show) choice = { ...choice, sort: null };
    } catch (e) {
      addToast(e instanceof Error ? e.message : String(e), 'error');
    }
  }

  function openSorts(e: MouseEvent) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const items = SORTS.map((one) => ({
      label: $_(`auralis.episodes.${one}`),
      icon: one !== sort ? undefined : one === 'random' ? 'shuffle' : 'check',
      action: () => void pick(one),
    }));
    contextMenu.set({ visible: true, x: box.right - 160, y: box.bottom + 6, items });
  }
</script>

<div class="tools">
  <div class="find">
    <Icon name="search" size={16} />
    <input type="text" inputmode="search" enterkeyhint="search" autocomplete="off" bind:value={wanted}
      placeholder={$_('auralis.episodes.search')} aria-label={$_('auralis.episodes.search')} />
    {#if wanted}
      <button type="button" class="clear" aria-label={$_('auralis.episodes.clear')} on:click={() => (wanted = '')}><Icon name="x" size={16} /></button>
    {/if}
  </div>
  <div class="filters" role="group" aria-label={$_('auralis.episodes.filter')}>
    {#each FILTERS as filter}
      <button type="button" aria-pressed={choice.filter === filter} on:click={() => choose({ filter })}>{$_(`auralis.episodes.${filter}`)}</button>
    {/each}
  </div>
  <button type="button" class="sort" title={$_('auralis.episodes.sort')} aria-haspopup="menu" on:click|stopPropagation={openSorts}>
    <Icon name="arrow-up-down" size={16} />
    <span>{$_(`auralis.episodes.${sort}`)}</span>
  </button>
  {#if toEnd}
    <button type="button" class="sort" on:click={toEnd}><Icon name="arrow-down" size={16} /><span>{$_('auralis.episodes.toEnd')}</span></button>
  {/if}
</div>
<p class="count" role="status">
  {#if shown.length === 0 && episodes.length > 0}
    {$_('auralis.episodes.none')}
  {:else if narrowed}
    {$_('auralis.episodeCount', { values: { count: shown.length } })}
  {/if}
</p>

<style>
  .tools { display: flex; flex-wrap: wrap; align-items: center; gap: var(--spacing-sm); padding: var(--spacing-md) var(--spacing-lg) 0; }
  .find {
    display: flex;
    flex: 1 1 200px;
    align-items: center;
    gap: var(--spacing-sm);
    max-width: 360px;
    min-height: 40px;
    padding: 0 4px 0 12px;
    border-radius: var(--radius-full);
    background: var(--bg-surface);
    color: var(--text-subdued);
  }
  .find:focus-within { outline: 2px solid var(--accent-primary); outline-offset: -2px; }
  .find input { flex: 1; min-width: 0; padding: 0; border: none; outline: none; background: none; color: var(--text-primary); font: inherit; font-size: var(--font-size-sm); }
  .clear { display: flex; align-items: center; justify-content: center; width: 32px; height: 32px; border: none; background: none; color: inherit; cursor: pointer; }
  .filters { display: flex; padding: 3px; border-radius: var(--radius-full); background: var(--bg-surface); }
  .filters button, .sort {
    min-height: 34px;
    padding: 0 12px;
    border: none;
    border-radius: var(--radius-full);
    background: none;
    color: var(--text-secondary);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-semibold);
    white-space: nowrap;
    cursor: pointer;
  }
  .filters button[aria-pressed='true'] { background: var(--bg-highlight); color: var(--text-primary); }
  .sort { display: inline-flex; align-items: center; gap: 6px; min-height: 40px; background: var(--bg-surface); color: var(--text-primary); }
  .count { min-height: 1.4em; margin: var(--spacing-xs) var(--spacing-lg); color: var(--text-secondary); font-size: var(--font-size-sm); }
  :global(html.layout-mobile) .tools { padding: var(--spacing-sm) var(--spacing-md) 0; }
  :global(html.layout-mobile) .find { flex-basis: 100%; max-width: none; min-height: 44px; }
  :global(html.layout-mobile) .filters { flex: 1; }
  :global(html.layout-mobile) .filters button { flex: 1; min-height: 38px; padding: 0 6px; }
  :global(html.layout-mobile) .sort { min-height: 44px; }
  :global(html.layout-mobile) .count { margin-inline: var(--spacing-md); }
</style>
