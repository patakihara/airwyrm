<script context="module" lang="ts">
  import type { SearchAnswer } from './api';

  // Kept while the app runs, so that coming back from an item shows what was found.
  let answer: SearchAnswer | null = null;
  // The requests made from its rows, by what each row asks for.
  const made: Record<string, string> = {};
</script>

<script lang="ts">
  import { createEventDispatcher, onMount } from 'svelte';
  import { goToAuralisItem } from '$lib/stores/view';
  import { addToast } from '$lib/stores/toast';
  import { follow, refKey, search, suggest, type Found, type FoundShow, type MediaRef, type Request, type RequestMedium, type Suggestion } from './api';
  import { opening, playItem, playingKey } from './play';
  import { ask, keep, requestFor, requests, statusWords, watchRequests } from './requests';
  import FoundRow from './FoundRow.svelte';

  /** What is typed, and what was last searched for. */
  export let query: string;
  export let searched: string;

  const dispatch = createEventDispatcher<{ search: string; requests: void }>();

  const KINDS: Record<Found['kind'] | 'recent', string> = {
    track: 'Song', album: 'Album', artist: 'Artist', book: 'Book', author: 'Author', series: 'Series', show: 'Podcast',
    episode: 'Episode', recent: 'Searched before',
  };
  const PAGES = ['album', 'book', 'show', 'episode'];
  const SHORT = 5;

  let found = answer?.query === searched ? answer : null;
  let error = '';
  let hints: Suggestion[] = [];
  let whole: Record<string, boolean> = {};
  let busy: Record<string, boolean> = {};

  $: typed = query.trim();
  $: typing = typed !== searched;

  let hintTimer: ReturnType<typeof setTimeout>;
  $: hint(typing ? typed : '');
  function hint(text: string) {
    clearTimeout(hintTimer);
    if (!text) {
      hints = [];
      return;
    }
    hintTimer = setTimeout(async () => {
      try {
        const list = await suggest(text);
        if (text === typed && typing) hints = list;
      } catch {
        // Suggestions only save typing; the search itself says what is wrong.
      }
    }, 200);
  }

  $: if (searched && found?.query !== searched) void find(searched);

  let running = '';
  async function find(text: string, again = false) {
    if (running === text && !again) return;
    running = text;
    error = '';
    if (!again) {
      found = null;
      whole = {};
    }
    try {
      const got = await search(text);
      if (text !== searched) return;
      // The server trims and folds what it is asked; what was typed is what this is an answer to.
      answer = found = { ...got, query: text };
    } catch (e) {
      if (text === searched && !again) error = e instanceof Error ? e.message : String(e);
    } finally {
      if (running === text) running = '';
    }
  }

  onMount(() => {
    const stop = watchRequests();
    return () => {
      stop();
      clearTimeout(hintTimer);
    };
  });

  // A request that leaves the list is done or cancelled, so what was found has changed.
  let before = 0;
  $: {
    const count = $requests?.length ?? 0;
    if (count < before && found) void find(searched, true);
    before = count;
  }

  function openFound(r: { ref: MediaRef; kind: Found['kind'] | 'recent'; text: string }) {
    if (PAGES.includes(r.kind)) goToAuralisItem(refKey(r.ref));
    else if (r.kind === 'track') void playItem(refKey(r.ref));
    else dispatch('search', r.text);
  }

  function pick(s: Suggestion) {
    if (s.ref && PAGES.includes(s.kind)) goToAuralisItem(refKey(s.ref));
    else dispatch('search', s.text);
  }

  async function once(id: string, act: () => Promise<unknown>) {
    if (busy[id]) return;
    busy = { ...busy, [id]: true };
    try {
      await act();
    } finally {
      busy = { ...busy, [id]: false };
    }
  }

  let mine = made;
  async function request(row: string, act: () => Promise<Request | null>) {
    const got = await act();
    if (!got) return;
    made[row] = got.id;
    mine = made;
    // One that is done by the time it is answered, as a podcast can be, never shows on the list.
    if (got.status === 'inLibrary') await find(searched, true);
  }

  async function setFollow(show: FoundShow) {
    const item = show.item;
    if (!item) return;
    const on = !show.following;
    try {
      await follow(item, on);
      if (found) answer = found = { ...found, podcasts: found.podcasts.map((s) => (s === show ? { ...s, following: on } : s)) };
    } catch (e) {
      addToast(e instanceof Error ? e.message : String(e), 'error');
    }
  }

  const line = (...parts: (string | number | null | undefined)[]) => parts.filter(Boolean).join(' · ');
  const TYPES: Record<string, string> = { ep: 'EP', single: 'Single', broadcast: 'Broadcast' };

  // One shape for the three kinds of thing the library lacks and can be asked for.
  $: outside = !found
    ? []
    : [
        { id: 'albums', name: 'Albums', medium: 'album' as RequestMedium, kind: 'album', verb: 'Request',
          rows: found.albums.map((a) => ({ ...a, by: a.artist, meta: line(TYPES[a.type ?? ''] ?? 'Album', a.artist, a.year), show: null })) },
        { id: 'books', name: 'Books', medium: 'book' as RequestMedium, kind: 'book', verb: 'Request',
          rows: found.books.map((b) => ({ ...b, by: b.author, meta: line('Book', b.author, b.year), show: null })) },
        { id: 'podcasts', name: 'Podcasts', medium: 'podcast' as RequestMedium, kind: 'show', verb: 'Subscribe',
          rows: found.podcasts.map((s) => ({ ...s, progress: null, by: s.host,
            meta: line('Podcast', s.host, s.episodes === null ? null : `${s.episodes} ${s.episodes === 1 ? 'episode' : 'episodes'}`), show: s })) },
      ].map((g) => ({
        ...g,
        rows: g.rows.map((row) => {
          const live = requestFor($requests, mine[JSON.stringify(row.ref.target.ids)], !!row.status, g.medium, row.ref.target.title, row.ref.target.creator);
          return { ...row, status: live?.status ?? row.status, progress: live?.progress ?? row.progress, reason: live?.reason ?? null };
        }),
      }));

  $: library = (found?.results ?? []).filter((r) => PAGES.includes(r.kind) || r.kind === 'track' || r.title.toLowerCase() !== searched.toLowerCase());
  $: songs = (found?.songs ?? []).map((s) => {
    const asked = s.availability.kind === 'requested';
    const live = requestFor($requests, mine[refKey(s.ref)], asked, 'song', s.title, s.artists[0] ?? null);
    return { ...s, status: live?.status ?? (asked ? (s.availability.status ?? 'requested') : null), progress: live?.progress ?? s.availability.progress ?? null, reason: live?.reason ?? null };
  });
  $: nothing = found && !library.length && !songs.length && outside.every((g) => !g.rows.length) && !found.playlists.length;
  const some = <T,>(id: string, rows: T[], all: Record<string, boolean>, few = SHORT) => (all[id] ? rows : rows.slice(0, few));
</script>

{#if typing}
  <ul>
    {#each hints as s}
      <li><button class="hint" on:click={() => pick(s)}><span>{s.text}</span><small>{KINDS[s.kind]}</small></button></li>
    {/each}
    <li><button class="hint" on:click={() => dispatch('search', typed)}><span>Search for “{typed}”</span></button></li>
  </ul>
{:else if error}
  <p class="note" role="alert">{error}. <button class="link" on:click={() => find(searched)}>Try again</button></p>
{:else if !found}
  <p class="note" role="status">Searching…</p>
{:else if nothing}
  <p class="note">Nothing was found for “{searched}”.</p>
{:else}
  {#if library.length}
    <h2>In the library</h2>
    <ul>
      {#each some('library', library, whole) as r (r.kind + refKey(r.ref))}
        <FoundRow
          art={r.art}
          kind={r.kind === 'track' ? 'album' : r.kind}
          title={r.title}
          meta={line(KINDS[r.kind], r.creators.join(', '), r.parent?.title)}
          now={$playingKey === refKey(r.ref)}
          on:open={() => openFound({ ref: r.ref, kind: r.kind, text: r.title })}
        />
      {/each}
    </ul>
    {#if library.length > SHORT && !whole.library}
      <button class="link" on:click={() => (whole = { ...whole, library: true })}>Show all {library.length}</button>
    {/if}
  {/if}

  {#if found.streaming === 'unavailable'}
    <p class="small">Songs from outside the library can’t play right now.</p>
  {/if}
  {#if songs.length}
    <h2>Songs that stream</h2>
    <ul>
      {#each some('songs', songs, whole, 3) as s (refKey(s.ref))}
        {@const key = refKey(s.ref)}
        <FoundRow
          art={s.art}
          kind="album"
          title={s.title}
          meta={line(s.artists.join(', '), s.album)}
          status={s.status ? statusWords(s.status, s.progress, s.reason) : $opening === key ? 'Starting…' : ''}
          failed={s.status === 'failed'}
          now={$playingKey === key}
          on:open={() => playItem(key)}
        >
          {#if !s.status || s.status === 'failed'}
            <button class="act" aria-label="Add {s.title} to the library" disabled={busy[key]} on:click={() => once(key, () => request(key, () => keep(s.ref)))}>Add</button>
          {/if}
        </FoundRow>
      {/each}
    </ul>
    {#if songs.length > 3 && !whole.songs}
      <button class="link" on:click={() => (whole = { ...whole, songs: true })}>Show all {songs.length}</button>
    {/if}
  {/if}

  {#each outside as g (g.id)}
    {#if g.rows.length}
      <h2>{g.name}</h2>
      <ul>
        {#each some(g.id, g.rows, whole) as row (JSON.stringify(row.ref.target.ids))}
          {@const id = JSON.stringify(row.ref.target.ids)}
          {@const item = row.item}
          <FoundRow
            art={row.art}
            kind={g.kind}
            title={row.title}
            meta={row.meta}
            status={row.status && !row.show?.item ? statusWords(row.status, row.progress, row.reason) : ''}
            failed={row.status === 'failed'}
            opens={!!item}
            on:open={() => item && goToAuralisItem(refKey(item))}
          >
            {#if row.show?.item}
              {@const show = row.show}
              <button class="act" aria-pressed={show.following} disabled={busy[id]} on:click={() => once(id, () => setFollow(show))}>
                {show.following ? 'Following' : 'Follow'}
              </button>
            {:else if row.status === 'needsChoice'}
              <button class="act" on:click={() => dispatch('requests')}>Choose</button>
            {:else if !row.status || row.status === 'failed'}
              <button class="act" aria-label="{g.verb} {row.title}" disabled={busy[id]} on:click={() => once(id, () => request(id, () => ask(row.ref)))}>
                {row.status === 'failed' ? 'Try again' : g.verb}
              </button>
            {/if}
          </FoundRow>
        {/each}
      </ul>
      {#if g.rows.length > SHORT && !whole[g.id]}
        <button class="link" on:click={() => (whole = { ...whole, [g.id]: true })}>Show all {g.rows.length}</button>
      {/if}
    {/if}
  {/each}

  {#if found.playlists.length}
    <p class="note">“{found.playlists[0].name}” is a Spotify playlist. Those can be imported on Auralis’s website.</p>
  {/if}
{/if}

<style>
  ul { margin: 0 0 8px; padding: 0; list-style: none; }
  h2 { margin: 20px 0 4px; font-size: 1.1rem; color: var(--text-primary); }
  .hint {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    width: 100%;
    min-height: 48px;
    padding: 6px 0;
    border: 0;
    border-bottom: 1px solid var(--border-subtle);
    background: none;
    color: var(--text-primary);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .hint span { min-width: 0; overflow-wrap: anywhere; }
  .hint small { flex: none; font-size: 0.85rem; color: var(--text-secondary); }
  .note { padding: 32px 0; color: var(--text-secondary); text-align: center; }
  .small { margin: 16px 0 0; font-size: 0.85rem; color: var(--text-secondary); }
  .link { min-height: 40px; padding: 0 4px; border: 0; background: none; color: var(--text-secondary); font: inherit; text-decoration: underline; cursor: pointer; }
</style>
