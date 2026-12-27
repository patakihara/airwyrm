<script lang="ts">
  /** The audiobooks, or the podcasts, in the library's own grid. */
  import { onDestroy } from 'svelte';
  import { _ } from 'svelte-i18n';
  import { counted } from '$lib/i18n/counted';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import LibraryHeader from '$lib/components/LibraryHeader.svelte';
  import MediaCard from '$lib/components/MediaCard.svelte';
  import VirtualizedGrid from '$lib/components/Virtualizedgrid.svelte';
  import { isPlaying, togglePlay } from '$lib/stores/player';
  import { AS_IT_IS, byText, inOrder, setSort, sorts } from '$lib/stores/librarySort';
  import { getScroll, saveScroll } from '$lib/stores/scrollMemory';
  import { contextMenu } from '$lib/stores/ui';
  import { goToDiscover, goToDownloads, goToItem } from '$lib/stores/view';
  import { refKey, session, startSignIn, type Card } from './api';
  import { playingKey } from './play';
  import { books, itemMenu, loadSpoken, playCard, podcasts, spokenError, type Spoken } from './spoken';
  import Cover from './Cover.svelte';

  export let which: Spoken;

  let scrollTop = getScroll(which);
  onDestroy(() => saveScroll(which, scrollTop));

  $: void loadSpoken(which);
  $: cards = which === 'books' ? $books : $podcasts;
  $: sort = $sorts[which] ?? AS_IT_IS;
  $: choices = [
    { id: 'name', label: $_('trackList.sortTitleAZ', { default: 'Name (A-Z)' }) },
    { id: 'name-desc', label: $_('trackList.sortTitleZA', { default: 'Name (Z-A)' }) },
    ...(which === 'books' ? [{ id: 'author', label: $_('auralis.author') }] : []),
  ];
  const byTitle = byText<Card>((card) => card.title);
  const byAuthor = byText<Card>((card) => card.sub);
  $: sorted = cards && inOrder(cards, sort, (card) => refKey(card.ref), {
    name: byTitle, 'name-desc': (a, b) => byTitle(b, a), author: (a, b) => byAuthor(a, b) || byTitle(a, b),
  });
  $: icon = which === 'books' ? 'headphones' : 'mic-2';
</script>

{#if !$session.signed_in}
  <EmptyState icon="headphones" title={$_('auralis.signInTitle')} description={$_('auralis.signInHint')}
    actionLabel={$_('auralis.signIn')} onAction={startSignIn} />
{:else if !cards && $spokenError}
  <EmptyState icon="cloud-off" title={$_('auralis.notLoaded')} description={$spokenError}
    actionLabel={$_('auralis.tryAgain')} onAction={() => loadSpoken(which)} secondaryLabel={$_('auralis.downloads.title')} onSecondary={goToDownloads} />
{:else}
  {#if cards?.length}
    <LibraryHeader count={$counted(cards.length, which === 'books' ? 'auralis.audiobooks' : 'auralis.podcasts')} {choices} {sort} onSort={(sort) => setSort(which, sort)} />
  {/if}
  <VirtualizedGrid
    items={sorted ?? []}
    loading={!cards}
    getItemKey={(card) => refKey(card.ref)}
    bind:currentScrollTop={scrollTop}
    initialScrollTop={scrollTop}
    hasMore={false}
    onItemClick={(card, e) => {
      if (!(e.target as HTMLElement).closest('[data-mediacard-play]')) goToItem(refKey(card.ref));
    }}
    onItemContextMenu={(card, e) => contextMenu.set({ visible: true, x: e.clientX, y: e.clientY, items: itemMenu(card, $_) })}
    emptyStateConfig={{
      icon,
      title: $_(which === 'books' ? 'auralis.noAudiobooks' : 'auralis.noPodcasts'),
      description: $_(which === 'books' ? 'auralis.noAudiobooksHint' : 'auralis.noPodcastsHint'),
      actionLabel: $_('sidebar.discover'),
      onAction: () => goToDiscover(),
    }}
    let:item={card}
  >
    {@const here = $playingKey === refKey(card.ref)}
    <MediaCard
      isNowPlaying={here && $isPlaying}
      isPaused={here && !$isPlaying}
      playTooltip={$_('common.play')}
      resumeTooltip={$_('common.resume')}
      pauseTooltip={$_('common.pause')}
      ariaLabel={card.title}
      primaryText={card.title}
      secondaryText={card.sub ?? ''}
      on:play={() => void (here ? togglePlay() : playCard(card))}
      on:pause={() => void togglePlay()}
    >
      <svelte:fragment slot="cover"><Cover art={card.art} kind={card.kind} progress={card.progress} /></svelte:fragment>
    </MediaCard>
  </VirtualizedGrid>
{/if}
