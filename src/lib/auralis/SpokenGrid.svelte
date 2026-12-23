<script lang="ts">
  /** The audiobooks, or the podcasts, in the library's own grid. */
  import { onDestroy } from 'svelte';
  import { _ } from 'svelte-i18n';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import MediaCard from '$lib/components/MediaCard.svelte';
  import VirtualizedGrid from '$lib/components/Virtualizedgrid.svelte';
  import { isMobile } from '$lib/stores/mobile';
  import { isPlaying, togglePlay } from '$lib/stores/player';
  import { getScroll, saveScroll } from '$lib/stores/scrollMemory';
  import { contextMenu } from '$lib/stores/ui';
  import { goToDiscover, goToItem } from '$lib/stores/view';
  import { refKey, session, startSignIn } from './api';
  import { playingKey } from './play';
  import { books, itemMenu, loadSpoken, playCard, podcasts, spokenError, type Spoken } from './spoken';
  import Cover from './Cover.svelte';

  export let which: Spoken;

  let scrollTop = getScroll(which);
  onDestroy(() => saveScroll(which, scrollTop));

  $: void loadSpoken(which);
  $: cards = which === 'books' ? $books : $podcasts;
  $: icon = which === 'books' ? 'headphones' : 'mic-2';
</script>

{#if !$session.signed_in}
  <EmptyState icon="headphones" title={$_('auralis.signInTitle')} description={$_('auralis.signInHint')}
    actionLabel={$_('auralis.signIn')} onAction={startSignIn} />
{:else if !cards && $spokenError}
  <EmptyState icon="cloud-off" title={$_('auralis.notLoaded')} description={$spokenError}
    actionLabel={$_('auralis.tryAgain')} onAction={() => loadSpoken(which)} />
{:else}
  {#if $isMobile && cards?.length}
    <p class="count">{cards.length} {$_(which === 'books' ? 'auralis.audiobooks' : 'auralis.podcasts')}</p>
  {/if}
  <VirtualizedGrid
    items={cards ?? []}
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

<style>
  .count { margin: 0; padding: var(--spacing-sm) var(--spacing-md) 0; color: var(--text-secondary); font-size: var(--font-size-sm); }
</style>
