<script lang="ts">
  /** A mix or a digest with its titles, laid out as a book's page is. */
  import { onDestroy } from 'svelte';
  import { _ } from 'svelte-i18n';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import { extractPalette } from '$lib/stores/palette';
  import { isMobile } from '$lib/stores/mobile';
  import { isPlaying, togglePlay } from '$lib/stores/player';
  import { contextMenu, type ContextMenuItem } from '$lib/stores/ui';
  import { goBack, goToDownloads, goToItem } from '$lib/stores/view';
  import { artUrl, listOf, refKey, session, startSignIn, type MixItem, type MixPage } from './api';
  import { day, length } from './format';
  import { isFilled, isReadyMade, mixEdits, mixOn, mixWords, playMix, removeFromMix, toggleMix } from './mixes';
  import { opening, snapshot } from './owner';
  import { playingKey } from './play';
  import { itemMenu } from './spoken';
  import { askSpeeds, takes } from './speeds';
  import ItemRow from './ItemRow.svelte';
  import MixCover from './MixCover.svelte';

  export let id: string;

  let mix: MixPage | null = null;
  let error = '';

  /** Reads the mix `wanted`. What is shown stays when that fails. */
  async function load(wanted: string) {
    error = '';
    void askSpeeds();
    if (mix && mix.id !== wanted) mix = null;
    try {
      const answer = await listOf(wanted);
      if (wanted === id) mix = answer;
    } catch (e) {
      if (wanted === id && !mix) error = e instanceof Error ? e.message : String(e);
    }
  }
  $: if ($session.signed_in) void load(id);

  // Once something else plays, the turns have moved on, which the server knows a moment later.
  let begun: string | undefined;
  let later: ReturnType<typeof setTimeout> | undefined;
  $: begins($snapshot ? `${$snapshot.begun} ${$snapshot.currents.spoken?.itemId}` : undefined);
  function begins(now: string | undefined) {
    if (begun !== undefined && now !== begun) {
      clearTimeout(later);
      later = setTimeout(() => void load(id), 2000);
    }
    begun = now;
  }
  onDestroy(() => clearTimeout(later));

  $: here = $mixOn === id;
  $: running = here && $isPlaying;
  $: playWord = $_(running ? 'common.pause' : here ? 'common.resume' : 'common.play');
  const isLeft = (it: MixItem) => !!it.next || !it.finished;
  $: plays = !!mix?.items.some(isLeft);
  $: edits = mix ? mixEdits(mix, $_, () => void load(id)) : [];

  const isOn = (it: MixItem, here: boolean, now: string | null) =>
    here && now !== null && [refKey(it.ref), it.next && refKey(it.next.ref)].includes(now);

  $: rowWords = (it: MixItem, now: boolean): string => {
    if (it.kind === 'episode') {
      const time = length($takes(it.duration && it.duration * (1 - (it.progress ?? 0)), it.parent?.ref));
      const left = it.duration && it.progress ? $_('auralis.left', { values: { time } }) : time;
      return [it.sub, day(it.publishedAt), left].filter(Boolean).join(' • ');
    }
    if (it.next && now) return it.next.title;
    if (it.next) return $_('auralis.mix.next', { values: { title: it.next.title } });
    return isLeft(it) ? (it.sub ?? '') : $_('auralis.mix.nothingLeft');
  };

  function rowMenu(it: MixItem): ContextMenuItem[] {
    const [, ...rest] = itemMenu({ ...it, marks: null }, $_);
    const play: ContextMenuItem = { label: $_('common.play'), icon: 'play', disabled: !isLeft(it), action: () => void playMix(id, $_, it.ref) };
    const remove: ContextMenuItem = {
      label: $_('auralis.mix.remove'), icon: 'x',
      action: async () => {
        if (await removeFromMix(id, it, $_)) void load(id);
      },
    };
    return [play, ...rest, ...(mix && isFilled(mix) ? [remove] : [])];
  }

  function openMenu(e: MouseEvent) {
    e.stopPropagation();
    const { left: x, bottom: y } = (e.currentTarget as HTMLElement).getBoundingClientRect();
    contextMenu.set({ visible: true, x, y, items: edits });
  }

  /** The title has gone under the bar at the top, and then the play button has. */
  let scrolled = false;
  let past = false;
  let bar: HTMLElement;
  let title: HTMLElement;
  let actions: HTMLElement;
  function onScroll() {
    const edge = bar.getBoundingClientRect().bottom;
    scrolled = !!title && title.getBoundingClientRect().top < edge;
    past = !!actions && actions.getBoundingClientRect().bottom <= edge;
  }

  // The colour behind the header is the first cover's own.
  let accent = '';
  let light = false;
  $: first = artUrl(mix?.covers[0]);
  $: void tint(first);
  async function tint(src: string | null) {
    const [colour] = (src && (await extractPalette(src).catch(() => null))) || [];
    if (src !== first) return;
    accent = colour?.hex ?? '';
    light = !!colour && !colour.isDark;
  }
</script>

{#if !$session.signed_in}
  <EmptyState icon="headphones" title={$_('auralis.signInTitle')} description={$_('auralis.signInHint')}
    actionLabel={$_('auralis.signIn')} onAction={startSignIn} />
{:else if error}
  <EmptyState icon="cloud-off" title={$_('auralis.notLoaded')} description={error}
    actionLabel={$_('auralis.tryAgain')} onAction={() => load(id)} secondaryLabel={$_('auralis.downloads.title')} onSecondary={goToDownloads} />
{:else}
  <div class="page" on:scroll={onScroll}>
    <div class="top" class:visible={scrolled} bind:this={bar}>
      <button class="top-btn" on:click={goBack} aria-label={$_('common.back', { default: 'Back' })}><Icon name="arrow-left" size={22} /></button>
      <span class="top-title" class:revealed={scrolled}>{mix?.name ?? ''}</span>
      {#if past && plays}
        <button class="top-play" on:click={() => toggleMix(id, $_)} aria-label={playWord}><Icon name={running ? 'pause' : 'play'} size={18} /></button>
      {/if}
    </div>

    <header class:light style="--hero: {accent || 'var(--bg-surface)'}">
      <div class="art">{#if mix}<MixCover covers={mix.covers} size={64} />{/if}</div>
      <div class="info">
        {#if mix}
          <span class="kind">{$_('auralis.mix.kind')}</span>
          <h1 bind:this={title}>{mix.name}</h1>
          <div class="meta">{mixWords(mix, $_)}</div>
          <div class="actions" bind:this={actions}>
            {#if plays && !$isMobile}
              <button class="btn-primary play" disabled={$opening !== null} on:click={() => toggleMix(id, $_)}><Icon name={running ? 'pause' : 'play'} size={24} />{playWord}</button>
            {/if}
            {#if edits.length}
              <button class="round" aria-label={$_('playlist.moreOptions')} on:click={openMenu}><Icon name="more-vertical" size={22} /></button>
            {/if}
            {#if plays && $isMobile}
              <button class="fab" disabled={$opening !== null} on:click={() => toggleMix(id, $_)} aria-label={playWord} title={playWord}>
                <Icon name={running ? 'pause' : 'play'} size={24} />
              </button>
            {/if}
          </div>
        {/if}
      </div>
    </header>

    {#if mix}
      <div class="rows">
        {#each mix.items as it (refKey(it.ref))}
          {@const now = isOn(it, here, $playingKey)}
          <ItemRow art={it.art} kind={it.kind} title={it.title} meta={rowWords(it, now)} progress={it.progress} {now}
            menu={() => rowMenu(it)} on:open={() => goToItem(refKey(it.ref))}>
            {#if isLeft(it)}
              <button class="go" class:now disabled={$opening !== null} on:click|stopPropagation={() => void (now ? togglePlay() : playMix(id, $_, it.ref))}
                aria-label={$_(now && $isPlaying ? 'auralis.pauseNamed' : 'auralis.playNamed', { values: { title: it.title } })}>
                <Icon name={now && $isPlaying ? 'pause' : 'play'} size={20} />
              </button>
            {/if}
          </ItemRow>
        {:else}
          <p>{$_(`auralis.mix.${!isReadyMade(mix) ? 'emptyHint' : mix.kind === 'digest' ? 'noneNewHint' : 'noneBegunHint'}`)}</p>
        {/each}
      </div>
    {/if}
  </div>
{/if}

<style>
  .page { position: relative; display: flex; flex-direction: column; height: 100%; overflow: hidden auto; overscroll-behavior-y: contain; }
  .top {
    position: sticky;
    top: 0;
    z-index: var(--z-sticky, 100);
    display: flex;
    align-items: center;
    flex-shrink: 0;
    gap: var(--spacing-xs);
    height: 56px;
    margin-bottom: -56px;
    padding: 0 var(--spacing-sm);
    border-bottom: 1px solid transparent;
    transition: background-color 0.22s ease, border-color 0.22s ease;
  }
  .top.visible { background: color-mix(in srgb, var(--bg-base) 96%, transparent); border-bottom-color: var(--border-subtle, var(--border-color)); }
  .top-btn, .top-play, .round {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: 44px;
    height: 44px;
    border: none;
    border-radius: var(--radius-full);
    background: color-mix(in srgb, var(--bg-elevated) 72%, transparent);
    color: var(--text-primary);
    cursor: pointer;
  }
  .top.visible .top-btn, .round { background: transparent; }
  .top-btn:hover, .round:hover { background: var(--surface-subtle-hover, rgba(255, 255, 255, 0.12)); }
  .top-play { background: var(--accent-primary); color: var(--text-on-accent, #fff); }
  .top-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    opacity: 0;
    color: var(--text-primary);
    font-size: var(--font-size-md);
    font-weight: var(--font-weight-bold);
    text-overflow: ellipsis;
    white-space: nowrap;
    transition: opacity 0.2s ease;
  }
  .top-title.revealed { opacity: 1; }
  header {
    position: relative;
    display: flex;
    flex-shrink: 0;
    gap: var(--spacing-lg);
    padding: calc(56px + var(--spacing-md)) var(--spacing-lg) var(--spacing-lg);
    overflow: hidden;
    background: linear-gradient(180deg,
      color-mix(in srgb, var(--hero) 74%, var(--bg-surface) 26%) 0%,
      color-mix(in srgb, var(--hero) 36%, var(--bg-base) 64%) 58%,
      var(--bg-base) 100%);
    transition: background 0.4s ease;
  }
  header > * { position: relative; z-index: 2; }
  header.light::after { content: ''; position: absolute; inset: 0; z-index: 1; background: linear-gradient(180deg, rgba(0, 0, 0, 0.28) 0%, rgba(0, 0, 0, 0.52) 100%); }
  .art { width: 232px; height: 232px; flex-shrink: 0; overflow: hidden; border-radius: var(--radius-sm); background: var(--bg-highlight); box-shadow: var(--shadow-lg); }
  .info { display: flex; flex: 1; flex-direction: column; align-items: flex-start; justify-content: flex-end; min-width: 0; }
  .kind { color: var(--text-primary); font-size: var(--font-size-xs); font-weight: var(--font-weight-semibold); text-transform: uppercase; }
  h1 { margin: var(--spacing-sm) 0; color: var(--text-primary); font-size: 2.25rem; font-weight: var(--font-weight-bold); line-height: 1.1; overflow-wrap: anywhere; }
  .meta { margin-bottom: var(--spacing-lg); color: var(--text-secondary); }
  .actions { display: flex; align-items: center; gap: var(--spacing-md); min-height: 48px; }
  .play { display: inline-flex; align-items: center; gap: var(--spacing-sm); padding: var(--spacing-sm) var(--spacing-xl); font-size: var(--font-size-md); }
  .fab {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 48px;
    height: 48px;
    margin-left: auto;
    border: none;
    border-radius: var(--radius-full);
    background: var(--accent-primary);
    box-shadow: var(--shadow-md);
    color: var(--text-on-accent, #000);
    cursor: pointer;
  }
  .fab:active { transform: scale(0.95); }
  .rows { padding: 0 var(--spacing-md) var(--spacing-lg); }
  .rows p { margin: var(--spacing-sm); color: var(--text-secondary); line-height: 1.5; }
  .go { display: flex; align-items: center; justify-content: center; flex-shrink: 0; width: 44px; height: 44px; border: none; background: none; color: var(--text-primary); cursor: pointer; }
  .go.now { color: var(--accent-primary); }
  .go:disabled { opacity: 0.4; }
  :global(html.layout-mobile) .top { height: calc(56px + var(--safe-area-top, 0px)); margin-bottom: calc(-56px - var(--safe-area-top, 0px)); padding-top: var(--safe-area-top, 0px); }
  :global(html.layout-mobile) header { flex-direction: column; gap: var(--spacing-md); padding: calc(56px + var(--safe-area-top, 0px) + var(--spacing-xs)) var(--spacing-md) var(--spacing-sm); }
  :global(html.layout-mobile) .art { align-self: center; width: 180px; height: 180px; }
  :global(html.layout-mobile) .info { width: 100%; }
  :global(html.layout-mobile) .kind { display: none; }
  :global(html.layout-mobile) h1 { font-size: 1.375rem; line-height: 1.2; }
  :global(html.layout-mobile) .meta { margin-bottom: var(--spacing-sm); }
  :global(html.layout-mobile) .actions { width: 100%; }
  :global(html.layout-mobile) .rows { padding: 0 var(--spacing-xs) calc(var(--bottom-chrome-inset, 0px) + var(--safe-area-bottom, 0px) + var(--spacing-md)); }
</style>
