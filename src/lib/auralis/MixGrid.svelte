<script lang="ts">
  /** The mixes in the library's own grid: the ready-made ones, the person's own, and New mix. */
  import { onDestroy, onMount } from 'svelte';
  import { _ } from 'svelte-i18n';
  import { counted } from '$lib/i18n/counted';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import LibraryHeader from '$lib/components/LibraryHeader.svelte';
  import MediaCard from '$lib/components/MediaCard.svelte';
  import VirtualizedGrid from '$lib/components/Virtualizedgrid.svelte';
  import { isPlaying, togglePlay } from '$lib/stores/player';
  import { AS_IT_IS, byText, inOrder, setSort, sorts } from '$lib/stores/librarySort';
  import { getScroll, saveScroll } from '$lib/stores/scrollMemory';
  import { contextMenu } from '$lib/stores/ui';
  import { goToDownloads, goToMix } from '$lib/stores/view';
  import { session, startSignIn, type Mix } from './api';
  import { isReadyMade, loadMixes, mixes, mixesError, mixMenu, mixOn, mixWords, newMix, toggleMix } from './mixes';
  import MixCover from './MixCover.svelte';

  let scrollTop = getScroll('mixes');
  onDestroy(() => saveScroll('mixes', scrollTop));
  onMount(() => void loadMixes());

  $: sort = $sorts.mixes ?? AS_IT_IS;
  $: choices = [
    { id: 'name', label: $_('trackList.sortTitleAZ', { default: 'Name (A-Z)' }) },
    { id: 'name-desc', label: $_('trackList.sortTitleZA', { default: 'Name (Z-A)' }) },
  ];
  const byName = byText<Mix>((mix) => mix.name);
  /** The card that makes one. */
  const NEW = { id: 'new', kind: 'new' as const };
  // The ready-made ones stay first, however the person's own are sorted.
  $: cards = $mixes && [
    ...$mixes.filter(isReadyMade),
    ...inOrder($mixes.filter((mix) => !isReadyMade(mix)), sort, (mix) => mix.id, { name: byName, 'name-desc': (a, b) => byName(b, a) }),
    NEW,
  ];

  async function make() {
    const id = await newMix($_);
    if (id) goToMix(id);
  }
</script>

{#if !$session.signed_in}
  <EmptyState icon="headphones" title={$_('auralis.signInTitle')} description={$_('auralis.signInHint')}
    actionLabel={$_('auralis.signIn')} onAction={startSignIn} />
{:else if !$mixes && $mixesError}
  <EmptyState icon="cloud-off" title={$_('auralis.notLoaded')} description={$mixesError}
    actionLabel={$_('auralis.tryAgain')} onAction={loadMixes} secondaryLabel={$_('auralis.downloads.title')} onSecondary={goToDownloads} />
{:else}
  {#if $mixes}
    <LibraryHeader count={$counted($mixes.length, 'auralis.mixes')} {choices} {sort} onSort={(sort) => setSort('mixes', sort)} />
  {/if}
  <VirtualizedGrid
    items={cards ?? []}
    loading={!cards}
    getItemKey={(mix) => mix.id}
    bind:currentScrollTop={scrollTop}
    initialScrollTop={scrollTop}
    hasMore={false}
    onItemClick={(mix, e) => {
      if ((e.target as HTMLElement).closest('[data-mediacard-play]')) return;
      if (mix.kind !== 'new') goToMix(mix.id);
      else void make();
    }}
    onItemContextMenu={(mix, e) => mix.kind !== 'new' && contextMenu.set({ visible: true, x: e.clientX, y: e.clientY, items: mixMenu(mix, $_) })}
    let:item={mix}
  >
    {#if mix.kind !== 'new'}
      {@const here = $mixOn === mix.id}
      <MediaCard
        isNowPlaying={here && $isPlaying}
        isPaused={here && !$isPlaying}
        playTooltip={$_('common.play')}
        resumeTooltip={$_('common.resume')}
        pauseTooltip={$_('common.pause')}
        ariaLabel={mix.name}
        primaryText={mix.name}
        secondaryText={mixWords(mix, $_)}
        on:play={() => (mix.count > 0 ? toggleMix(mix.id, $_) : goToMix(mix.id))}
        on:pause={() => void togglePlay()}
      >
        <svelte:fragment slot="cover"><MixCover covers={mix.covers} /></svelte:fragment>
      </MediaCard>
    {:else}
      <MediaCard playIcon="plus" playTooltip={$_('auralis.mix.new')} ariaLabel={$_('auralis.mix.new')} primaryText={$_('auralis.mix.new')} on:play={make}>
        <svelte:fragment slot="cover"><div class="new"><Icon name="plus" size={32} /></div></svelte:fragment>
      </MediaCard>
    {/if}
  </VirtualizedGrid>
{/if}

<style>
  .new { display: grid; place-items: center; width: 100%; height: 100%; color: var(--text-subdued); }
</style>
