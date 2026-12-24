<script lang="ts">
  /** Songs the library lacks: a tap streams one, and Add keeps it in the library. */
  import { _ } from 'svelte-i18n';
  import { buildTrackContextMenu } from '$lib/menus/contextMenus';
  import { currentTrack, isTrackLoading, playTracks } from '$lib/stores/player';
  import type { Track } from '$lib/api/tauri';
  import { refKey, type FoundSong } from './api';
  import { made, request } from './found';
  import { songTrack } from './provider';
  import { keep, requestFor, requests, statusWords } from './requests';
  import ItemRow from './ItemRow.svelte';

  export let songs: FoundSong[];
  export let limit = Infinity;
  /** Shows this one alone, a row among other kinds; the rest still play after it. */
  export let only: FoundSong | null = null;
  /** Three to a column, the columns side by side, for a shelf. */
  export let columns = false;

  let busy: Record<string, boolean> = {};

  $: queue = songs.map(songTrack);
  $: rows = (only ? [only] : songs.slice(0, limit)).map((s) => {
    const asked = s.availability.kind === 'requested';
    const live = requestFor($requests, $made[refKey(s.ref)], asked, 'song', s.title, s.artists[0] ?? null);
    return {
      ...s,
      status: live?.status ?? (asked ? (s.availability.status ?? 'requested') : null),
      progress: live?.progress ?? s.availability.progress ?? null,
      reason: live?.reason ?? null,
    };
  });

  async function add(song: (typeof rows)[number]) {
    const key = refKey(song.ref);
    if (busy[key]) return;
    busy = { ...busy, [key]: true };
    try {
      await request(key, () => keep(song.ref));
    } finally {
      busy = { ...busy, [key]: false };
    }
  }

  const menu = (track: Track, i: number) => () =>
    buildTrackContextMenu({ track, trackIndex: i, sortedTracks: queue, isUnavailable: false, t: $_ });
</script>

<div class={columns ? 'columns' : 'rows'}>
  {#each rows as s, n (refKey(s.ref))}
    {@const i = only ? songs.indexOf(only) : n}
    {@const key = refKey(s.ref)}
    {@const now = $currentTrack?.external_id === key}
    <ItemRow
      art={s.art}
      kind="track"
      title={s.title}
      meta={[only && $_('auralis.song'), s.artists.join(', '), s.album].filter(Boolean).join(' • ')}
      status={s.status ? statusWords(s.status, s.progress, s.reason) : now && $isTrackLoading ? $_('auralis.starting') : ''}
      failed={s.status === 'failed'}
      {now}
      menu={menu(queue[i], i)}
      on:open={() => playTracks(queue, i)}
    >
      {#if !s.status || s.status === 'failed'}
        <button class="act" aria-label="{$_('auralis.add')} {s.title}" disabled={busy[key]} on:click|stopPropagation={() => add(s)}>{$_('auralis.add')}</button>
      {/if}
    </ItemRow>
  {/each}
</div>

<style>
  .rows { display: flex; flex-direction: column; gap: var(--spacing-xs); }
  .columns {
    display: grid;
    grid-auto-flow: column;
    grid-template-rows: repeat(3, auto);
    grid-auto-columns: min(88%, 380px);
    gap: var(--spacing-xs) var(--spacing-md);
    overflow-x: auto;
    padding: 0 var(--home-pad-x, 0) var(--spacing-xs);
    scroll-padding-inline: var(--home-pad-x, 0);
    scroll-snap-type: x proximity;
    scrollbar-width: none;
  }
  .columns::-webkit-scrollbar { display: none; }
  .columns > :global(*) { min-width: 0; scroll-snap-align: start; }
</style>
