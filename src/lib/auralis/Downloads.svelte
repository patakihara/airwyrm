<script lang="ts">
  /** What is on this device, and what is on its way there. None of it needs the server. */
  import { onMount } from 'svelte';
  import { _ } from 'svelte-i18n';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import { resolveTrackCover, tracks } from '$lib/stores/library';
  import { currentTrack, isPlaying, playTracks, togglePlay } from '$lib/stores/player';
  import { goToItem } from '$lib/stores/view';
  import { refKey, session, startSignIn } from './api';
  import { coverOf, downloads, followDownloads, holdDownloads, removeDownloads, sizeOf, type Download } from './downloads';
  import { length } from './format';
  import { playItem, playingKey } from './play';
  import { downloadItems, itemMenu } from './spoken';
  import Also from './Also.svelte';
  import ItemRow from './ItemRow.svelte';

  onMount(() => void followDownloads());

  const FIRST = 20;
  let all = false;
  $: ({ items, held, waitsForWifi } = $downloads);
  $: newest = [...items].sort((a, b) => b.addedAt - a.addedAt);
  $: whole = newest.filter(({ state }) => state === 'done');
  // Those that go on, in the order that they come.
  $: coming = items.filter(({ state }) => state !== 'done');
  $: goesOn = coming.some(({ state }) => state !== 'failed');
  $: songs = $tracks.filter((track) => track.local_src);
  $: size = items.reduce((sum, { bytes }) => sum + bytes, 0);

  const statusOf = (item: Download, held: boolean, waitsForWifi: boolean) => {
    if (item.state === 'failed') return item.error ?? $_('auralis.downloads.failed');
    if (item.state === 'loading') return $_('auralis.downloads.percent', { values: { percent: Math.round(item.progress * 100) } });
    return $_(held ? 'auralis.downloads.paused' : waitsForWifi ? 'auralis.downloads.waitsForWifi' : 'auralis.downloads.waits');
  };
  const menuOf = (item: Download) => () => item.isSong
    ? [{ label: $_('auralis.downloads.stop'), icon: 'x' as const, action: () => void removeDownloads([item.ref]) }]
    : item.state === 'done'
      ? itemMenu({ ...item, kind: item.kind ?? 'episode', progress: item.heard }, $_)
      : downloadItems({ ...item, kind: item.kind ?? 'episode' }, $_);

  function play({ ref }: Download) {
    const key = refKey(ref);
    if ($playingKey === key) void togglePlay();
    else void playItem(key);
  }
</script>

{#if !$session.signed_in && !songs.length}
  <EmptyState icon="download" title={$_('auralis.signInTitle')} description={$_('auralis.signInHint')}
    actionLabel={$_('auralis.signIn')} onAction={startSignIn} />
{:else if !items.length && !songs.length}
  <EmptyState icon="download" title={$_('auralis.downloads.none')} description={$_('auralis.downloads.noneHint')} />
{:else}
  <div class="downloads">
    {#if items.length}
      <div class="head">
        <span>{sizeOf(size)}</span>
        {#if goesOn}
          <button type="button" on:click={() => void holdDownloads(!held)}><Icon name={held ? 'play' : 'pause'} size={16} />{$_(held ? 'common.resume' : 'common.pause')}</button>
        {/if}
      </div>
    {/if}
    {#if coming.length}
      <h2>{$_('auralis.downloads.coming')}</h2>
      {#each coming as item (refKey(item.ref))}
        <ItemRow art={item.art} file={coverOf(item)} kind={item.isSong ? 'track' : (item.kind ?? 'episode')} title={item.title} meta={item.sub ?? ''}
          status={statusOf(item, held, waitsForWifi)} failed={item.state === 'failed'} opens={!item.isSong} menu={menuOf(item)}
          on:open={() => goToItem(refKey(item.ref))} />
      {/each}
    {/if}
    {#if whole.length}
      <h2>{$_('auralis.downloads.spoken')}</h2>
      {#each whole as item (refKey(item.ref))}
        {@const now = $playingKey === refKey(item.ref)}
        <ItemRow art={item.art} file={coverOf(item)} kind={item.kind ?? 'episode'} title={item.title} progress={item.heard} {now}
          meta={[item.sub, sizeOf(item.bytes)].filter(Boolean).join(' • ')} menu={menuOf(item)} on:open={() => goToItem(refKey(item.ref))}>
          <button type="button" class="go" on:click|stopPropagation={() => play(item)}
            aria-label={$_(now && $isPlaying ? 'auralis.pauseNamed' : 'auralis.playNamed', { values: { title: item.title } })}>
            <Icon name={now && $isPlaying ? 'pause' : 'play'} size={20} />
          </button>
        </ItemRow>
        <Also {item} />
      {/each}
    {/if}
    {#if songs.length}
      <h2>{$_('auralis.downloads.songs')}</h2>
      {#each all ? songs : songs.slice(0, FIRST) as track, i (track.id)}
        <ItemRow art={null} file={resolveTrackCover(track)} kind="track" title={track.title ?? ''} now={$currentTrack?.id === track.id}
          meta={[track.artist, length(track.duration)].filter(Boolean).join(' • ')} on:open={() => void playTracks(songs, i)} />
      {/each}
      {#if songs.length > FIRST}
        <button type="button" class="all" on:click={() => (all = !all)}>{all ? $_('auralis.showLess') : $_('auralis.downloads.allSongs', { values: { count: songs.length } })}</button>
      {/if}
    {/if}
  </div>
{/if}

<style>
  .downloads { height: 100%; padding: 0 var(--spacing-sm) calc(var(--bottom-chrome-inset, 0px) + var(--spacing-lg)); overflow-y: auto; }
  .head { display: flex; align-items: center; justify-content: space-between; min-height: 44px; padding: 0 var(--spacing-sm); color: var(--text-secondary); font-size: var(--font-size-sm); }
  .head button { display: inline-flex; align-items: center; gap: 6px; min-height: 44px; padding: 0 12px; border: none; background: none; color: var(--text-primary); font-size: var(--font-size-sm); font-weight: var(--font-weight-semibold); cursor: pointer; }
  h2 { margin: var(--spacing-md) var(--spacing-sm) var(--spacing-xs); color: var(--text-primary); font-size: var(--font-size-md); font-weight: var(--font-weight-semibold); }
  .go { display: flex; align-items: center; justify-content: center; flex-shrink: 0; width: 44px; height: 44px; border: none; background: none; color: var(--text-primary); cursor: pointer; }
  .all { min-height: 44px; padding: 0 var(--spacing-sm); border: none; background: none; color: var(--accent-primary); font-size: var(--font-size-sm); font-weight: var(--font-weight-semibold); cursor: pointer; }
</style>
