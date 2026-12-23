<script context="module" lang="ts">
  import type { Card, Medium } from './api';

  // Kept while the app runs, so that coming back from an item shows the list at once.
  let medium: Medium | 'requests' = 'music';
  const kept = { query: '', searched: '' };
  const lists: Partial<Record<Medium, Card[]>> = {};
  let going: Card[] = [];
  let scrolled = 0;
</script>

<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from '$lib/components/Icon.svelte';
  import { goToAuralisItem } from '$lib/stores/view';
  import { library, refKey, session, signOut, upNext } from './api';
  import { opening, playItem, playingKey } from './play';
  import { loadRequests, waiting } from './requests';
  import Cover from './Cover.svelte';
  import Requests from './Requests.svelte';
  import Search from './Search.svelte';
  import SignIn from './SignIn.svelte';

  const tabs: { id: Medium | 'requests'; name: string }[] = [
    { id: 'music', name: 'Music' },
    { id: 'podcasts', name: 'Podcasts' },
    { id: 'books', name: 'Books' },
    { id: 'requests', name: 'Requests' },
  ];

  let shown = medium;
  let cards: Card[] | undefined = shown === 'requests' ? undefined : lists[shown];
  let next = going;
  let error = '';
  let query = kept.query;
  let searched = kept.searched;
  let page: HTMLDivElement;
  let field: HTMLInputElement;

  $: kept.query = query;
  $: kept.searched = searched;
  $: if (!query.trim()) searched = '';
  $: shelf = shown === 'music' || shown === 'requests' ? [] : next.filter((c) => (c.kind === 'book') === (shown === 'books'));

  async function load(which: Medium) {
    error = '';
    cards = lists[which];
    try {
      const list = await library(which);
      lists[which] = list;
      if (which === shown) cards = list;
    } catch (e) {
      if (which === shown && !cards) error = e instanceof Error ? e.message : String(e);
    }
  }

  async function loadNext() {
    try {
      next = going = await upNext();
    } catch {
      // The shelf is a shortcut; the library below still has everything.
    }
  }

  function choose(which: Medium | 'requests') {
    shown = medium = which;
    query = '';
    void loadRequests();
    if (which === 'requests') return;
    void load(which);
    if (which !== 'music') void loadNext();
  }

  function searchFor(text: string) {
    query = text.trim();
    searched = query;
    // Puts the phone's keyboard away, so that what was found shows.
    field?.blur();
    if (page) page.scrollTop = 0;
  }

  async function leave() {
    await signOut();
    for (const m of Object.keys(lists) as Medium[]) delete lists[m];
    query = '';
    next = going = [];
    cards = undefined;
  }

  let loadedFor = '';
  $: if ($session.signed_in && loadedFor !== $session.server) {
    loadedFor = $session.server;
    const typed = query;
    choose(shown);
    query = typed;
  } else if (!$session.signed_in) {
    loadedFor = '';
  }

  onMount(() => {
    void tick().then(() => page && (page.scrollTop = scrolled));
    return () => {
      if (page) scrolled = page.scrollTop;
    };
  });
</script>

{#if !$session.signed_in}
  <SignIn />
{:else}
  <div class="page" bind:this={page} on:scroll={() => (scrolled = page.scrollTop)}>
    <header>
      <div class="tabs" role="tablist">
        {#each tabs as m (m.id)}
          <button role="tab" aria-selected={shown === m.id && !query} class:on={shown === m.id && !query} on:click={() => choose(m.id)}>
            {m.name}{#if m.id === 'requests' && $waiting}<span class="count" aria-label="{$waiting} to choose">{$waiting}</span>{/if}
          </button>
        {/each}
      </div>
      <form role="search" on:submit|preventDefault={() => query.trim() && searchFor(query)}>
        <input
          type="search"
          placeholder="Search music, podcasts and books"
          aria-label="Search music, podcasts and books"
          autocomplete="off"
          enterkeyhint="search"
          maxlength="200"
          bind:value={query}
          bind:this={field}
        />
      </form>
    </header>

    {#if query.trim()}
      <Search {query} {searched} on:search={(e) => searchFor(e.detail)} on:requests={() => choose('requests')} />
    {:else if shown === 'requests'}
      <Requests />
    {:else}
    {#if shelf.length}
      <h2>Continue</h2>
      <div class="shelf">
        {#each shelf as card (refKey(card.ref))}
          {@const key = refKey(card.ref)}
          <button class="card" aria-label="Play {card.title}" on:click={() => playItem(key)}>
            <div class="art">
              <Cover art={card.art} kind={card.kind} />
              <span class="play" class:busy={$opening === key}><Icon name="play" size={20} /></span>
              {#if card.progress}<i class="bar"><b style="width: {card.progress * 100}%"></b></i>{/if}
            </div>
            <span class="title" class:now={$playingKey === key}>{card.title}</span>
            {#if card.sub}<span class="sub">{card.sub}</span>{/if}
          </button>
        {/each}
      </div>
      <h2>All {shown}</h2>
    {/if}

    {#if error}
      <p class="note" role="alert">{error}. <button class="link" on:click={() => choose(shown)}>Try again</button></p>
    {:else if !cards}
      <p class="note" role="status">Loading…</p>
    {:else if !cards.length}
      <p class="note">Nothing here yet.</p>
    {:else}
      <div class="grid">
        {#each cards as card (refKey(card.ref))}
          {@const key = refKey(card.ref)}
          <button class="card" on:click={() => goToAuralisItem(key)}>
            <div class="art">
              <Cover art={card.art} kind={card.kind} />
              {#if card.progress}<i class="bar"><b style="width: {card.progress * 100}%"></b></i>{/if}
            </div>
            <span class="title" class:now={$playingKey === key}>{card.title}</span>
            {#if card.sub}<span class="sub">{card.sub}</span>{/if}
          </button>
        {/each}
      </div>
    {/if}
    {/if}

    <footer>
      {$session.username ? `Signed in as ${$session.username}` : 'Signed in'} ·
      <button class="link" on:click={leave}>Sign out</button>
    </footer>
  </div>
{/if}

<style>
  .page { height: 100%; overflow-y: auto; padding: 16px 16px 24px; }
  header { display: flex; flex-wrap: wrap; gap: 12px; margin-bottom: 16px; }
  .tabs { display: flex; gap: 6px; max-width: 100%; overflow-x: auto; scrollbar-width: none; }
  .count {
    display: inline-block;
    min-width: 20px;
    margin-left: 6px;
    padding: 0 6px;
    border-radius: 10px;
    background: var(--accent-primary);
    color: #fff;
    font-size: 0.8rem;
    line-height: 20px;
    text-align: center;
  }
  .tabs .on .count { background: rgba(0, 0, 0, 0.35); }
  .tabs button {
    flex: none;
    min-height: 40px;
    padding: 0 13px;
    border: 0;
    border-radius: 20px;
    background: var(--surface-subtle);
    color: var(--text-primary);
    font-size: 0.95rem;
    cursor: pointer;
  }
  .tabs button.on { background: var(--accent-primary); color: #fff; }
  form { flex: 1 1 240px; }
  input {
    width: 100%;
    min-width: 0;
    min-height: 40px;
    padding: 0 14px;
    border: 1px solid var(--border-color);
    border-radius: 20px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font-size: 0.95rem;
  }
  h2 { margin: 8px 0 12px; font-size: 1.1rem; color: var(--text-primary); }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); gap: 20px 14px; }
  .shelf { display: flex; gap: 14px; margin: 0 -16px 16px; padding: 0 16px; overflow-x: auto; scrollbar-width: none; }
  .shelf .card { flex: 0 0 140px; }
  .card {
    display: flex;
    flex-direction: column;
    min-width: 0;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    text-align: left;
    cursor: pointer;
    content-visibility: auto;
    contain-intrinsic-size: 140px 190px;
  }
  .art { position: relative; width: 100%; margin-bottom: 8px; }
  .play {
    position: absolute;
    right: 8px;
    bottom: 10px;
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: var(--accent-primary);
    color: #fff;
  }
  .busy { opacity: 0.5; }
  .bar { position: absolute; inset: auto 0 0; height: 4px; overflow: hidden; border-radius: 0 0 8px 8px; background: rgba(0, 0, 0, 0.5); }
  .bar b { display: block; height: 100%; background: var(--accent-primary); }
  .title {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    font-size: 0.95rem;
    font-weight: 600;
    color: var(--text-primary);
  }
  .now { color: var(--accent-hover); }
  .sub { overflow: hidden; font-size: 0.85rem; color: var(--text-secondary); text-overflow: ellipsis; white-space: nowrap; }
  .note { padding: 32px 0; color: var(--text-secondary); text-align: center; }
  footer { margin-top: 32px; font-size: 0.85rem; color: var(--text-subdued); text-align: center; }
  .link { min-height: 40px; padding: 0 4px; border: 0; background: none; color: var(--text-secondary); font: inherit; text-decoration: underline; cursor: pointer; }
</style>
