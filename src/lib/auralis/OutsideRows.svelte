<script lang="ts">
  /** Albums, books or podcasts the library lacks, each with its request. */
  import { createEventDispatcher } from 'svelte';
  import { _ } from 'svelte-i18n';
  import { goToItem, goToRequests, goToShow } from '$lib/stores/view';
  import { refKey, session, type SearchAnswer } from './api';
  import { askFor, made, outside, rowOf, rowWords, setFollow, type Outside } from './found';
  import { asked } from './requests';
  import ItemRow from './ItemRow.svelte';

  export let which: Outside;
  export let found: SearchAnswer | null;
  export let limit = Infinity;
  /** Among rows of other kinds, so each says its own. */
  export let mixed = false;

  type Row = ReturnType<typeof outside>[number];
  const dispatch = createEventDispatcher<{ album: Row }>();
  const KIND = { albums: 'album', books: 'book', podcasts: 'show' };

  let busy: Record<string, boolean> = {};
  async function once(id: string, act: () => Promise<unknown>) {
    if (busy[id]) return;
    busy = { ...busy, [id]: true };
    try {
      await act();
    } finally {
      busy = { ...busy, [id]: false };
    }
  }

  $: rows = outside(which, found, $asked, $made).slice(0, limit);
  $: verb = $_(which === 'podcasts' ? 'auralis.subscribe' : 'auralis.request');

  $: kindWord = mixed ? $_(`auralis.${{ albums: 'album', books: 'audiobook', podcasts: 'podcast' }[which]}`) : '';

  function open(row: Row) {
    if (row.item) goToItem(refKey(row.item));
    else if (which === 'albums') dispatch('album', row);
    else if (row.show) goToShow(row.show);
  }
</script>

<div class="rows">
  {#each rows as row (rowOf(row.ref))}
    {@const id = rowOf(row.ref)}
    <ItemRow
      art={row.art}
      kind={KIND[which]}
      title={row.title}
      meta={[row.show?.youtube ? '' : kindWord, row.meta].filter(Boolean).join(' • ')}
      status={row.show?.item ? '' : rowWords(row)}
      failed={row.status === 'failed'}
      opens={!!row.item || which !== 'books'}
      on:open={() => open(row)}
    >
      {#if row.show?.item}
        {@const show = row.show}
        <button class="act" aria-pressed={show.following} disabled={busy[id]} on:click|stopPropagation={() => once(id, () => setFollow(show))}>
          {$_(show.following ? 'auralis.following' : 'auralis.follow')}
        </button>
      {:else if row.status === 'needsChoice'}
        <button class="act" on:click|stopPropagation={goToRequests}>{$_('auralis.choose')}</button>
      {:else if $session.signed_in && (!row.status || row.status === 'failed')}
        <button class="act" aria-label="{verb} {row.title}" disabled={busy[id]} on:click|stopPropagation={() => once(id, () => askFor(row.ref))}>
          {row.status === 'failed' ? $_('auralis.tryAgain') : verb}
        </button>
      {/if}
    </ItemRow>
  {/each}
</div>

<style>
  .rows { display: flex; flex-direction: column; gap: var(--spacing-xs); }
</style>
