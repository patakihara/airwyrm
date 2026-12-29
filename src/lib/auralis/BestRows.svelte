<script lang="ts">
  /** What a search found, of every kind, in the one order the server gives it. */
  import { createEventDispatcher } from 'svelte';
  import { _ } from 'svelte-i18n';
  import { buildTrackContextMenu } from '$lib/menus/contextMenus';
  import { albums, tracks } from '$lib/stores/library';
  import { currentTrack, playTracks } from '$lib/stores/player';
  import { goToAlbumDetail, goToArtistDetail, goToItem } from '$lib/stores/view';
  import { once, refKey, type Best, type Found, type SearchAnswer } from './api';
  import { rowOf } from './found';
  import { playingKey } from './play';
  import { itemMenu } from './spoken';
  import { find, ownAlbum } from './top';
  import ItemRow from './ItemRow.svelte';
  import OutsideRows from './OutsideRows.svelte';
  import SongRows from './SongRows.svelte';

  export let best: Best[];

  /** `open` goes with every row that is opened, `album` with one the library lacks. */
  const dispatch = createEventDispatcher<{ open: void; album: any }>();
  const KIND: Partial<Record<Found['kind'], string>> = { track: 'song', book: 'audiobook', show: 'podcast' };
  const spoken = (r: Found) => r.kind === 'book' || r.kind === 'show' || r.kind === 'episode';

  // An author or a series has no page here; their books are rows of their own.
  $: rows = best.filter((b) => b.kind !== 'result' || (b.result.kind !== 'author' && b.result.kind !== 'series'));
  $: songs = best.flatMap((b) => (b.kind === 'song' ? [b.song] : []));
  $: own = new Map($tracks.flatMap((t) => (t.external_id ? [[t.external_id, t] as const] : [])));

  const one = (row: Partial<SearchAnswer>) => row as SearchAnswer;
  const keyOf = (b: Best) =>
    b.kind === 'result' ? refKey(b.result.ref) : b.kind === 'song' ? refKey(b.song.ref) : b.kind === 'artist' ? `artist ${b.artist.name}`
      : `${b.kind} ${rowOf((b.kind === 'album' ? b.album : b.kind === 'book' ? b.book : b.podcast).ref)}`;

  function open(r: Found) {
    dispatch('open');
    const by = r.creators[0] ?? '';
    const track = own.get(refKey(r.ref));
    const album = r.kind === 'album' ? ownAlbum(r.ref, r.title, by, $tracks, $albums) : undefined;
    if (spoken(r)) goToItem(refKey(r.ref));
    else if (r.kind === 'artist') goToArtistDetail(r.title);
    else if (track) void playTracks([track], 0);
    else if (album) goToAlbumDetail(album);
    else find(r.title, by);
  }

  function menu(r: Found) {
    if (spoken(r)) return () => itemMenu({ ref: r.ref, kind: r.kind as 'book', show: r.kind === 'episode' ? r.parent?.ref : null }, $_);
    const track = own.get(refKey(r.ref));
    return track ? () => buildTrackContextMenu({ track, trackIndex: 0, sortedTracks: [track], isUnavailable: false, t: $_ }) : null;
  }
</script>

<div class="rows">
  {#each once(rows, keyOf) as b (keyOf(b))}
    {#if b.kind === 'result'}
      {@const r = b.result}
      <ItemRow
        art={r.art}
        kind={r.kind}
        title={r.title}
        meta={[r.youtube ? 'YouTube' : $_(`auralis.${KIND[r.kind] ?? r.kind}`), r.creators.join(', '), r.parent?.title].filter(Boolean).join(' • ')}
        now={$playingKey === refKey(r.ref) || $currentTrack?.external_id === refKey(r.ref)}
        menu={menu(r)}
        on:open={() => open(r)}
      />
    {:else if b.kind === 'song'}
      <SongRows {songs} only={b.song} />
    {:else if b.kind === 'artist'}
      <ItemRow art={b.artist.art} kind="artist" title={b.artist.name} meta={$_('auralis.artist')}
        on:open={() => { dispatch('open'); goToArtistDetail(b.artist.name); }} />
    {:else if b.kind === 'album'}
      <OutsideRows mixed which="albums" found={one({ albums: [b.album] })} on:album={(e) => dispatch('album', e.detail)} />
    {:else if b.kind === 'book'}
      <OutsideRows mixed which="books" found={one({ books: [b.book] })} />
    {:else}
      <OutsideRows mixed which="podcasts" found={one({ podcasts: [b.podcast] })} />
    {/if}
  {/each}
</div>

<style>
  .rows { display: flex; flex-direction: column; gap: var(--spacing-xs); margin-bottom: var(--spacing-xl); }
</style>
