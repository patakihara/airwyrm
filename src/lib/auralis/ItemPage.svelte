<script lang="ts">
  /** A book, a podcast or an episode, laid out as Audion's album page is. A podcast the library lacks too, to look at first. */
  import { onDestroy, onMount } from 'svelte';
  import { _ } from 'svelte-i18n';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import { longpress } from '$lib/actions/longpress';
  import { extractPalette } from '$lib/stores/palette';
  import { isMobile } from '$lib/stores/mobile';
  import { activeBackend, isPlaying, togglePlay } from '$lib/stores/player';
  import { contextMenu } from '$lib/stores/ui';
  import { becomeItem, goBack, goToDownloads, goToItem } from '$lib/stores/view';
  import { artUrl, item, markPlayed, refKey, session, showPage, startSignIn, type Episode, type EpisodeSort, type FoundShow, type Item, type Listen, type ShowPage } from './api';
  import { askFor, made, outside as rowsOf, rowWords } from './found';
  import { asked, watchRequests } from './requests';
  import { clock, day, length, words } from './format';
  import { chapterAt, itemTime, opening, playItem, playingKey, playListen, seekItem, stepByTime } from './play';
  import { queueOwned, snapshot } from './owner';
  import { spokenRadio } from './put';
  import { books, itemMenu, loadNext, mixItems, playCard, podcasts } from './spoken';
  import { coverOf, downloaded, downloadOf, followDownloads } from './downloads';
  import Also from './Also.svelte';
  import Cover from './Cover.svelte';
  import DownloadButton from './DownloadButton.svelte';
  import EpisodeBar from './EpisodeBar.svelte';
  import EpisodeTools from './EpisodeTools.svelte';
  import { choiceOf, underWay, wasPlayed } from './episodes';
  import { askSpeeds, episodeRate, takes } from './speeds';
  import { addToast } from '$lib/stores/toast';

  export let key: string;
  /** The podcast as a search gave it, when the library lacks it. */
  export let outside: FoundShow | null = null;

  // ── A podcast the library lacks ──
  let page: ShowPage | null = null;
  let asking = false;
  $: found = page?.show ?? outside;
  $: row = found && rowsOf('podcasts', { podcasts: [found] } as any, $asked, $made)[0];
  const asItem = ({ title, host, art, youtube }: FoundShow): Item => ({
    ref: { source: 'outside', id: key }, kind: 'show', title, sub: host, art, youtube, progress: null, duration: null, chapters: [], episodes: [],
  }) as unknown as Item;

  async function look() {
    error = '';
    const wanted = outside!;
    it ??= asItem(wanted);
    try {
      const answer = await showPage(wanted.ref);
      // It can have become the library's own page meanwhile.
      if (wanted !== outside) return;
      page = answer;
      it = { ...asItem(page.show), art: page.show.art ?? wanted.art };
    } catch (e) {
      if (wanted === outside) error = e instanceof Error ? e.message : String(e);
    }
  }
  // The library has it: a followed podcast has one page.
  $: if (outside && row?.item) inLibrary(refKey(row.item));
  function inLibrary(itemKey: string) {
    page = null;
    becomeItem(itemKey);
  }
  // On its way before and not now: it arrived, so the page becomes its own.
  let going = false;
  $: arriving(!!outside && !!$asked?.some((r) => r.id === $made[key]));
  function arriving(now: boolean) {
    if (going && !now && outside) void look();
    going = now;
  }
  async function subscribe() {
    if (!row || asking) return;
    asking = true;
    try {
      await askFor(row.ref);
      if (!going) await look();
    } finally {
      asking = false;
    }
  }
  onMount(() => (outside ? watchRequests() : undefined));

  let it: Item | null = null;
  let error = '';
  /** The title has gone under the bar at the top, and then the play button has. */
  let scrolled = false;
  let pane: HTMLElement;
  /** From how many episodes on a list is long enough for a way to its other end. */
  const LONG = 10;
  let past = false;
  let bar: HTMLElement;
  let title: HTMLElement;
  let actions: HTMLElement;
  let more = false;
  let shown: Episode[] = [];
  let sort: EpisodeSort = 'newest';

  /** Reads the item `wanted`. Read `again`, what is shown stays when that fails, so the caller hears of it. */
  async function load(wanted: string, again = false) {
    error = '';
    void askSpeeds();
    if (it && refKey(it.ref) !== wanted) it = null;
    try {
      const answer = await item(wanted);
      if (wanted === key) it = answer;
    } catch (e) {
      if (again) throw e;
      const kept = await fromHere(wanted).catch(() => null);
      if (wanted === key && !it && kept) it = kept;
      if (wanted === key && !it) error = e instanceof Error ? e.message : String(e);
    }
  }

  /** The item as it is on this device, for when the server can't say. */
  async function fromHere(wanted: string): Promise<Item | null> {
    await followDownloads();
    const mine = $downloadOf.get(wanted);
    const kept = mine && !mine.isSong && (await downloaded(mine.ref));
    if (!mine || !kept) return null;
    const { ref, title, sub, art, heard } = mine;
    return { ref, title, sub, art, kind: mine.kind ?? 'episode', progress: heard, episodes: [], ...kept, youtube: kept.youtube ?? undefined };
  }
  $: mine = $downloadOf.get(key);

  $: if ($session.signed_in) void (outside ? look() : load(key));

  $: show = it?.kind === 'show';
  $: here = $playingKey === key || (show && it!.episodes.some((e) => refKey(e.ref) === $playingKey));
  $: running = here && $isPlaying;
  $: chapter = here && it ? chapterAt(it.chapters, $itemTime) : -1;
  $: left = it?.duration && it.progress ? it.duration * (1 - it.progress) : 0;
  /** The podcast whose speed the times go by. A book has none. */
  $: of = it && (show ? it.ref : it.episode?.show);
  // What plays knows its own, as one from the feed of a podcast not followed does.
  $: lasts = (seconds: number | null) => (here && !show ? seconds && seconds / $episodeRate : $takes(seconds, of));
  $: about = outside ? (page?.description ?? '') : words(it?.episode?.description);
  $: kindName = it ? $_({ book: 'auralis.audiobook', show: 'auralis.podcast', episode: 'auralis.episode', album: 'album.type' }[it.kind]) : '';
  $: facts = !it ? [] : [it.youtube ? 'YouTube' : '', ...(
    outside ? [found?.episodes ? $_('auralis.episodeCount', { values: { count: found.episodes } }) : ''] : show
      ? [$_('auralis.episodeCount', { values: { count: it.episodes.length } })]
      : [day(it.episode?.publishedAt ?? null), length(lasts(it.duration)),
         here && it.duration ? `${clock(lasts($itemTime)!)} / ${clock(lasts(it.duration)!)}` : left && it.progress! < 1 ? $_('auralis.left', { values: { time: length(lasts(left)) } }) : '']
  )].filter(Boolean);
  $: playWord = running ? $_('common.pause') : !show && it?.progress && it.progress < 1 ? $_('common.resume') : $_('common.play');

  function toggle() {
    if (show && here) playOn($playingKey!);
    else if (here) void togglePlay();
    else if (it) void playCard(it, show ? thisShow() : undefined);
  }

  /** The podcast as its page has it now: an episode tapped there plays on in that order. */
  function thisShow() {
    return { kind: 'show' as const, ref: it!.ref, sort, seed: sort === 'random' ? it!.seed : undefined };
  }

  function toChapter(start: number) {
    if (here) {
      void seekItem(start);
      if (!$isPlaying) void togglePlay();
    } else void playItem(key, { at: start });
  }

  function toEpisode(episode: string) {
    if ($playingKey === episode) playOn(episode);
    else void playItem(episode, { of: thisShow() });
  }

  /** Pauses the episode that is on, or plays it on, and what follows it then goes by this page. */
  function playOn(episode: string) {
    if ($isPlaying || !$queueOwned || $activeBackend === 'remote') void togglePlay();
    else void playItem(episode, { of: thisShow() });
  }

  function episodeMenu(e: Episode, x: number, y: number) {
    const marks = e.played === undefined ? null : { finished: e.finished, played: e.played, set: (played: boolean) => void mark(e, played) };
    contextMenu.set({ visible: true, x, y, items: itemMenu({ ref: e.ref, kind: 'episode', title: e.title, sub: it?.title ?? null, art: it?.art ?? null, progress: underWay(e), marks }, $_) });
  }

  async function mark({ ref }: Episode, played: boolean) {
    const of = key;
    const episode = refKey(ref);
    if (it) it.episodes = it.episodes.map((e) => (refKey(e.ref) === episode ? { ...e, played, finished: played, progress: null } : e));
    try {
      await markPlayed(episode, played);
      void loadNext();
    } catch (e) {
      addToast(e instanceof Error ? e.message : String(e), 'error');
    }
    if (of === key) await load(key);
  }

  // What was playing here has stopped being: where it got to is on the server, once its last report has landed.
  let was: string | null = null;
  let later: ReturnType<typeof setTimeout> | undefined;
  $: moved($playingKey);
  function moved(now: string | null) {
    if (was && was !== now && it?.kind === 'show' && it.episodes.some((e) => refKey(e.ref) === was)) {
      clearTimeout(later);
      later = setTimeout(() => void load(key), 2000);
    }
    was = now;
  }
  onDestroy(() => clearTimeout(later));

  const toListen = (listen?: Listen) => playListen(it!.ref, listen);
  // A play has begun, maybe of another listen: that is the latest then, and the one before it is among the earlier ones.
  // It can be long after it was picked, when the server was away.
  $: if ($snapshot) begins($snapshot.active === 'spoken' ? $snapshot.begun : null);
  // Undefined until the first snapshot, whose play is one the list already knows.
  let begun: number | null | undefined;
  function begins(now: number | null) {
    if (now !== null && begun !== undefined && now !== begun && it?.listens) {
      clearTimeout(later);
      later = setTimeout(() => void load(key), 1500);
    }
    begun = now ?? begun ?? null;
  }

  function pageMenu(ev: MouseEvent) {
    ev.stopPropagation();
    const { left: x, bottom: y } = (ev.currentTarget as HTMLElement).getBoundingClientRect();
    contextMenu.set({ visible: true, x, y, items: [...(startsAgain ? itemMenu({ ...it!, again: () => void toListen() }, $_) : []), ...(show ? spokenRadio($_, it!.ref) : []), ...mixItems(it!, $_)] });
  }
  $: isMine = !outside && !!(show ? $podcasts : $books)?.some(({ ref }) => refKey(ref) === key);
  $: startsAgain = it?.kind === 'book' && it.progress !== null && it.listens !== undefined && $session.owns_queue;
  $: hasMenu = startsAgain || isMine || (show && !outside && $session.owns_queue && $session.episode_radio);

  function onScroll() {
    const edge = bar.getBoundingClientRect().bottom;
    scrolled = !!title && title.getBoundingClientRect().top < edge;
    past = !!actions && actions.getBoundingClientRect().bottom <= edge;
  }

  // The colour behind the header is the cover's own, as on an album.
  let accent = '';
  let light = false;
  async function tint(src: string | null) {
    accent = '';
    light = false;
    const [colour] = (src && (await extractPalette(src).catch(() => null))) || [];
    if (!colour || src !== artUrl(it?.art)) return;
    accent = colour.hex;
    light = !colour.isDark;
  }
  $: void tint(artUrl(it?.art));
</script>

{#if !$session.signed_in}
  <EmptyState icon="headphones" title={$_('auralis.signInTitle')} description={$_('auralis.signInHint')}
    actionLabel={$_('auralis.signIn')} onAction={startSignIn} />
{:else if error && !outside}
  <EmptyState icon="cloud-off" title={$_('auralis.notLoaded')} description={error}
    actionLabel={$_('auralis.tryAgain')} onAction={() => load(key)} secondaryLabel={$_('auralis.downloads.title')} onSecondary={goToDownloads} />
{:else}
  <div class="page item-page" bind:this={pane} on:scroll={onScroll}>
    <div class="top" class:visible={scrolled} bind:this={bar}>
      <button class="top-btn" on:click={goBack} aria-label={$_('common.back', { default: 'Back' })}><Icon name="arrow-left" size={22} /></button>
      <span class="top-title" class:revealed={scrolled}>{it?.title ?? ''}</span>
      {#if past && it && !outside}
        <button class="top-play" on:click={toggle} aria-label={playWord}><Icon name={running ? 'pause' : 'play'} size={18} /></button>
      {/if}
    </div>

    <header class:light style="--hero: {accent || 'var(--bg-surface)'}">
      <div class="art">{#if it}<Cover art={it.art} file={coverOf(mine)} kind={it.kind} size={64} progress={show ? null : it.progress} />{/if}</div>
      <div class="info">
        {#if it}
          <span class="kind">{kindName}</span>
          <h1 bind:this={title}>{it.title}</h1>
          <div class="meta">
            {#if it.sub}
              {#if it.episode && refKey(it.episode.show) !== key}
                <button class="by link" on:click={() => goToItem(refKey(it!.episode!.show))}>{it.sub}</button>
              {:else}
                <span class="by">{it.sub}</span>
              {/if}
            {/if}
            {#each facts as fact, i (i)}
              {#if i || it.sub}<span class="dot" aria-hidden="true">•</span>{/if}<span>{fact}</span>
            {/each}
          </div>
          <div class="actions" bind:this={actions}>
            {#if outside}
              {#if row?.status && row.status !== 'failed'}
                <span class="state" role="status">{rowWords(row)}</span>
              {:else}
                <button class="btn-primary play" disabled={asking} on:click={subscribe}>{$_(row?.status ? 'auralis.tryAgain' : 'auralis.subscribe')}</button>
                {#if row?.status}<span class="state failed" role="status">{rowWords(row)}</span>{/if}
              {/if}
            {:else if $isMobile}
              <div class="left">
                {#if !show && $session.owns_queue}<DownloadButton {it} />{/if}
                {#if here}
                  <button class="round" aria-label={$_('auralis.timeBack')} on:click={() => stepByTime(-1)}><Icon name="time-back" size={22} /></button>
                  <button class="round" aria-label={$_('auralis.timeForward')} on:click={() => stepByTime(1)}><Icon name="time-forward" size={22} /></button>
                {/if}
                {#if hasMenu}
                  <button class="round" aria-label={$_('playlist.moreOptions')} on:click={pageMenu}><Icon name="more-vertical" size={22} /></button>
                {/if}
              </div>
              <button class="fab" disabled={$opening !== null} on:click={toggle} aria-label={playWord} title={playWord}>
                <Icon name={running ? 'pause' : 'play'} size={24} />
              </button>
            {:else}
              <button class="btn-primary play" disabled={$opening !== null} on:click={toggle}><Icon name={running ? 'pause' : 'play'} size={24} />{playWord}</button>
              {#if !show && $session.owns_queue}<DownloadButton {it} />{/if}
              {#if here}
                <button class="round" aria-label={$_('auralis.timeBack')} on:click={() => stepByTime(-1)}><Icon name="time-back" size={22} /></button>
                <button class="round" aria-label={$_('auralis.timeForward')} on:click={() => stepByTime(1)}><Icon name="time-forward" size={22} /></button>
              {/if}
              {#if hasMenu}
                <button class="round" aria-label={$_('playlist.moreOptions')} on:click={pageMenu}><Icon name="more-vertical" size={22} /></button>
              {/if}
            {/if}
          </div>
        {/if}
      </div>
    </header>

    {#if it}
      {#if mine?.also}<Also item={mine} />{/if}
      {#if about}
        <div class="about">
          <p class:short={!more}>{about}</p>
          {#if about.length > 240}
            <button class="link small" on:click={() => (more = !more)}>{$_(more ? 'auralis.showLess' : 'auralis.showMore')}</button>
          {/if}
        </div>
      {/if}
      {#if it.listens?.length && $session.owns_queue}
        <h2>{$_('auralis.earlierListens')}</h2>
        <ol class="listens">
          {#each it.listens as listen (listen.id)}
            <li>
              <button class="row" disabled={$opening !== null} on:click={() => toListen(listen)}>
                <span class="no"><Icon name="clock" size={18} /></span>
                <span class="name">
                  <span class="truncate">{listen.title ?? it.title}</span>
                  <small>{$_('auralis.listenAt', { values: { time: clock(lasts(listen.position)!), day: day(listen.heardAt) } })}</small>
                </span>
              </button>
            </li>
          {/each}
        </ol>
      {/if}
      {#if outside}
        {#if page?.episodes.length}
          <h2>{$_('auralis.latestEpisodes')}</h2>
          <ol>
            {#each page.episodes as e, i (i)}
              <li class="plain">
                <span class="name"><span>{e.title}</span><small>{[day(e.publishedAt), length(e.duration)].filter(Boolean).join(' • ')}</small></span>
              </li>
            {/each}
          </ol>
        {:else if error}
          <div class="about"><p role="alert">{error}</p><button class="link small" on:click={look}>{$_('auralis.tryAgain')}</button></div>
        {:else if !page}
          <div class="about"><p role="status">{$_('discover.searching')}</p></div>
        {/if}
      {:else if show}
        <EpisodeTools show={key} episodes={it.episodes} given={it.sort} reload={() => load(key, true)} bind:shown bind:sort
          toEnd={shown.length > LONG ? () => pane.scrollTo({ top: pane.scrollHeight }) : null} />
        <ol>
          {#each shown as e (refKey(e.ref))}
            {@const episode = refKey(e.ref)}
            {@const now = $playingKey === episode}
            <li
              class:now
              class:done={wasPlayed(e) && !underWay(e)}
              use:longpress={{ onLongPress: ({ clientX, clientY }) => episodeMenu(e, clientX, clientY) }}
              on:contextmenu|preventDefault={(ev) => episodeMenu(e, ev.clientX, ev.clientY)}
            >
              <button class="row" on:click={() => goToItem(episode)}>
                <span class="name">
                  <span class="truncate">{e.title}</span>
                  <small>
                    {#if wasPlayed(e)}<span class="check" role="img" aria-label={$_('auralis.played')}><Icon name="check-circle" size={14} /></span>{/if}
                    <span class="truncate">
                      {[day(e.publishedAt), length(lasts(e.duration)),
                        !now && underWay(e) && e.duration ? $_('auralis.left', { values: { time: length(lasts(e.duration * (1 - underWay(e)!))) } }) : '']
                        .filter(Boolean).join(' • ')}
                    </span>
                  </small>
                  <EpisodeBar episode={e} {now} />
                </span>
              </button>
              {#if $session.owns_queue}<DownloadButton row it={{ ref: e.ref, kind: 'episode', title: e.title, sub: it.title, art: it.art }} />{/if}
              <button class="go" class:busy={$opening === episode} on:click={() => toEpisode(episode)}
                aria-label={$_(now && $isPlaying ? 'auralis.pauseNamed' : 'auralis.playNamed', { values: { title: e.title } })}>
                <Icon name={now && $isPlaying ? 'pause' : 'play'} size={20} />
              </button>
              <button class="more" aria-label={$_('playlist.moreOptions')} on:click={(ev) => {
                ev.stopPropagation();
                const box = ev.currentTarget.getBoundingClientRect();
                episodeMenu(e, box.left, box.bottom);
              }}><Icon name="more-vertical" size={20} /></button>
            </li>
          {/each}
          {#if shown.length > LONG}
            <li class="up"><button type="button" on:click={() => pane.scrollTo({ top: 0 })}><Icon name="arrow-up" size={16} />{$_('auralis.episodes.toStart')}</button></li>
          {/if}
        </ol>
      {:else if it.chapters.length > 1}
        <h2>{$_('auralis.chapters')}</h2>
        <ol>
          {#each it.chapters as c, i (i)}
            <li class:now={chapter === i}>
              <button class="row" on:click={() => toChapter(c.start)}>
                <span class="no">{i + 1}</span>
                <span class="name"><span class="truncate">{c.title}</span></span>
                <span class="time">{clock(lasts(c.end - c.start)!)}</span>
              </button>
            </li>
          {/each}
        </ol>
      {/if}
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
  .meta { display: flex; flex-wrap: wrap; align-items: center; gap: var(--spacing-sm); margin-bottom: var(--spacing-lg); color: var(--text-secondary); font-variant-numeric: tabular-nums; }
  .by { color: var(--text-primary); font-weight: var(--font-weight-semibold); }
  .link { padding: 0; border: none; background: none; font: inherit; cursor: pointer; }
  .by.link { font-weight: var(--font-weight-semibold); }
  .link:hover { text-decoration: underline; }
  .dot { color: var(--text-subdued); }
  .actions { display: flex; align-items: center; gap: var(--spacing-md); }
  .play { display: inline-flex; align-items: center; gap: var(--spacing-sm); padding: var(--spacing-sm) var(--spacing-xl); font-size: var(--font-size-md); }
  .left { display: flex; gap: 4px; }
  .fab {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 48px;
    height: 48px;
    border: none;
    border-radius: var(--radius-full);
    background: var(--accent-primary);
    box-shadow: var(--shadow-md);
    color: var(--text-on-accent, #000);
    cursor: pointer;
  }
  .fab:active { transform: scale(0.95); }
  .about { padding: var(--spacing-sm) var(--spacing-lg); }
  .about p { margin: 0; color: var(--text-secondary); line-height: 1.5; overflow-wrap: anywhere; white-space: pre-line; }
  .about .short { display: -webkit-box; overflow: hidden; -webkit-box-orient: vertical; -webkit-line-clamp: 4; line-clamp: 4; }
  .small { min-height: 40px; color: var(--text-primary); font-size: var(--font-size-sm); font-weight: var(--font-weight-semibold); }
  h2 { margin: var(--spacing-md) var(--spacing-lg) var(--spacing-xs); color: var(--text-primary); font-size: var(--font-size-md); font-weight: var(--font-weight-semibold); }
  ol { margin: 0; padding: 0 var(--spacing-md) var(--spacing-lg); list-style: none; }
  :global(html.layout-mobile) ol.listens, ol.listens { padding-bottom: 0; }
  li { display: flex; align-items: center; border-radius: var(--radius-sm); }
  li:hover { background: var(--bg-elevated); }
  .row { display: flex; flex: 1; align-items: center; gap: var(--spacing-md); min-width: 0; min-height: 56px; padding: var(--spacing-xs) var(--spacing-sm); border: none; background: none; color: var(--text-primary); font: inherit; text-align: left; cursor: pointer; }
  .no { display: flex; justify-content: center; flex-shrink: 0; width: 24px; color: var(--text-subdued); font-size: var(--font-size-sm); font-variant-numeric: tabular-nums; }
  .go.busy { opacity: 0.4; }
  .plain { min-height: 56px; padding: var(--spacing-xs) var(--spacing-sm); }
  .plain:hover, .up:hover { background: none; }
  .up { justify-content: center; padding: var(--spacing-sm); }
  .up button { display: inline-flex; align-items: center; gap: 6px; min-height: 44px; padding: 0 var(--spacing-md); border: none; border-radius: var(--radius-full); background: var(--bg-surface); color: var(--text-primary); font-size: var(--font-size-xs); font-weight: var(--font-weight-semibold); cursor: pointer; }
  .state { min-height: 44px; display: flex; align-items: center; color: var(--accent-primary); font-weight: var(--font-weight-semibold); }
  .state.failed { color: var(--error-color); }
  .name { display: flex; flex: 1; flex-direction: column; gap: 2px; min-width: 0; font-size: 0.9375rem; font-weight: var(--font-weight-medium); }
  .name small { color: var(--text-secondary); font-size: var(--font-size-sm); font-weight: normal; }
  .name small .truncate { min-width: 0; }
  .row .name small { display: flex; align-items: center; gap: 5px; min-height: 1.4em; }
  .check { display: flex; flex-shrink: 0; color: var(--accent-primary); }
  .time { color: var(--text-subdued); font-size: 0.875rem; font-variant-numeric: tabular-nums; }
  .now .name > :first-child, .now .no { color: var(--accent-primary); }
  .done .name > :first-child { color: var(--text-secondary); }
  .more, .go { display: flex; align-items: center; justify-content: center; flex-shrink: 0; width: 44px; height: 44px; border: none; background: none; color: var(--text-subdued); cursor: pointer; }
  .go { color: var(--text-primary); }
  li:has(> .go) > .row { min-height: 68px; }
  .now .go { color: var(--accent-primary); }
  .truncate { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  :global(html.layout-mobile) .top { height: calc(56px + var(--safe-area-top, 0px)); margin-bottom: calc(-56px - var(--safe-area-top, 0px)); padding-top: var(--safe-area-top, 0px); }
  :global(html.layout-mobile) header { flex-direction: column; gap: var(--spacing-md); padding: calc(56px + var(--safe-area-top, 0px) + var(--spacing-xs)) var(--spacing-md) var(--spacing-sm); }
  :global(html.layout-mobile) .plain { padding-inline: calc(var(--spacing-md) - var(--spacing-xs)); }
  :global(html.layout-mobile) .art { align-self: center; width: 180px; height: 180px; }
  :global(html.layout-mobile) .info { width: 100%; }
  :global(html.layout-mobile) .kind { display: none; }
  :global(html.layout-mobile) h1 { font-size: 1.375rem; line-height: 1.2; }
  :global(html.layout-mobile) .meta { margin-bottom: var(--spacing-sm); }
  :global(html.layout-mobile) .actions { justify-content: space-between; width: 100%; }
  :global(html.layout-mobile) .about { padding: var(--spacing-sm) var(--spacing-md); }
  :global(html.layout-mobile) h2 { margin-inline: var(--spacing-md); }
  :global(html.layout-mobile) ol { padding: 0 var(--spacing-xs) calc(var(--bottom-chrome-inset, 0px) + var(--safe-area-bottom, 0px) + var(--spacing-md)); }
</style>
