<script lang="ts">
  /** The songs or the albums played most, in the last months or ever. */
  import { _ } from 'svelte-i18n';
  import { buildTrackContextMenu } from '$lib/menus/contextMenus';
  import { currentTrack, playTracks } from '$lib/stores/player';
  import type { Track } from '$lib/api/tauri';
  import ItemRow from './ItemRow.svelte';
  import { lookFor, loadTop, period, top, type PlayedSong } from './top';

  export let what: 'songs' | 'albums';
  /** How many are shown until all are asked for. */
  export let few = 5;

  let whole = false;
  void loadTop();

  $: rows = $top?.[what] ?? [];
  $: shown = whole ? rows : rows.slice(0, few);
  $: songs = what === 'songs' ? (shown as PlayedSong[]) : [];
  $: queue = songs.flatMap((s) => s.track ?? []);

  function play(song: PlayedSong) {
    if (song.track) playTracks(queue, queue.indexOf(song.track));
    else lookFor(song);
  }
  const menu = (track: Track) => () =>
    buildTrackContextMenu({ track, trackIndex: queue.indexOf(track), sortedTracks: queue, isUnavailable: false, t: $_ });
</script>

{#if $top}
  <section class="top">
    <header>
      <h2>{$_(what === 'songs' ? 'home.yourTopSongs' : 'home.mostPlayedAlbums')}</h2>
      <div class="periods" role="group" aria-label={$_('auralis.period.label')}>
        {#each ['halfYear', 'all'] as const as p}
          <button type="button" aria-pressed={$period === p} on:click={() => ($period = p)}>{$_(`auralis.period.${p}`)}</button>
        {/each}
      </div>
    </header>
    {#if rows.length === 0}
      <p class="none">{$_('auralis.period.none')}</p>
    {/if}
    <div class="list">
      {#if what === 'songs'}
        {#each songs as song, i (song.key)}
          <div class="ranked">
            <span class="rank">{i + 1}</span>
            <ItemRow
              art={song.art}
              kind="track"
              title={song.title}
              meta={song.artists.join(', ')}
              now={!!song.track && $currentTrack?.external_id === song.track.external_id}
              menu={song.track ? menu(song.track) : null}
              on:open={() => play(song)}
            >
              <span class="plays" title={$_('home.playsCount', { values: { count: song.plays } })}>{song.plays}</span>
              {#if !song.track}<span class="no-menu"></span>{/if}
            </ItemRow>
          </div>
        {/each}
      {:else}
        {#each $top.albums.slice(0, shown.length) as album, i (album.key)}
          <div class="ranked">
            <span class="rank">{i + 1}</span>
            <ItemRow art={album.art} kind="album" title={album.title} meta={album.artist} on:open={album.open}>
              <span class="plays" title={$_('home.playsCount', { values: { count: album.plays } })}>{album.plays}</span>
            </ItemRow>
          </div>
        {/each}
      {/if}
    </div>
    {#if rows.length > few}
      <button type="button" class="more" on:click={() => (whole = !whole)}>{$_(whole ? 'auralis.period.fewer' : 'home.viewAll')}</button>
    {/if}
  </section>
{/if}

<style>
  .top { margin-bottom: var(--spacing-lg); padding: 0 var(--home-pad-x, 0); }
  header { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--spacing-xs) var(--spacing-md); margin-bottom: var(--spacing-sm); }
  h2 { margin: 0; font-size: 1.1875rem; font-weight: var(--font-weight-bold); color: var(--text-primary); }
  .periods { display: inline-flex; padding: 3px; border-radius: var(--radius-full); background: var(--bg-elevated); }
  .periods button {
    min-height: 34px;
    padding: 0 12px;
    border: none;
    border-radius: var(--radius-full);
    background: none;
    color: var(--text-secondary);
    font-size: var(--font-size-xs);
    font-weight: var(--font-weight-semibold);
    cursor: pointer;
  }
  .periods button[aria-pressed='true'] { background: var(--bg-highlight); color: var(--text-primary); }
  .ranked { display: grid; grid-template-columns: 24px minmax(0, 1fr); align-items: center; }
  .rank { text-align: center; font-size: var(--font-size-sm); color: var(--text-subdued); font-variant-numeric: tabular-nums; }
  .plays { flex-shrink: 0; font-size: var(--font-size-sm); font-weight: var(--font-weight-semibold); color: var(--accent-primary); font-variant-numeric: tabular-nums; }
  /* As wide as the menu button of the other rows, so that every count is in one column. */
  .no-menu { width: 44px; flex-shrink: 0; }
  .none { margin: 0; color: var(--text-secondary); font-size: var(--font-size-sm); }
  .more {
    min-height: 40px;
    padding: 0;
    border: none;
    background: none;
    color: var(--text-secondary);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
    cursor: pointer;
  }
  .more:hover { color: var(--text-primary); }
</style>
