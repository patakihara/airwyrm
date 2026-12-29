<script lang="ts">
  /** Books to ask for, and books of the library's to begin, told of at length: a row of Home. */
  import { _ } from 'svelte-i18n';
  import { longpress } from '$lib/actions/longpress';
  import Icon from '$lib/components/Icon.svelte';
  import { contextMenu } from '$lib/stores/ui';
  import { isPlaying, togglePlay } from '$lib/stores/player';
  import { goToDiscover } from '$lib/stores/view';
  import Cover from './Cover.svelte';
  import NewMark from './NewMark.svelte';
  import { playingKey } from './play';
  import { actionIcon, actionWords, whyWords, type Featured } from './picks';

  export let books: Featured[];

  function menu(book: Featured, x: number, y: number) {
    contextMenu.set({
      visible: true, x, y,
      items: [
        { label: actionWords(book, $_), icon: actionIcon(book), action: () => void book.go() },
        { type: 'separator' },
        book.own
          ? { label: $_('auralis.goToBook'), icon: 'headphones', action: () => void book.open() }
          : { label: $_('recs.searchInDiscover'), icon: 'search', action: () => void book.open() },
        ...(book.sub ? [{ label: $_('auralis.moreBy', { values: { name: book.sub } }), icon: 'user', action: () => goToDiscover(book.sub) }] : []),
      ],
    });
  }
</script>

{#if books.length}
  <section>
    <h2>{$_('auralis.booksForYou')}</h2>
    <div class="cards">
      {#each books as book (book.key)}
        {@const here = $playingKey === book.key}
        {@const word = here && $isPlaying ? $_('common.pause') : actionWords(book, $_)}
        <article
          use:longpress={{ onLongPress: ({ clientX, clientY }) => menu(book, clientX, clientY) }}
          on:contextmenu|preventDefault={(e) => menu(book, e.clientX, e.clientY)}
        >
          <button class="open" on:click={() => void book.open()} aria-label={book.title}></button>
          <div class="top">
            <span class="art"><Cover art={book.art} kind="book" />{#if !book.own}<NewMark corner />{/if}</span>
            <div class="about">
              <h3>{book.title}</h3>
              <p class="line">{book.line}</p>
            </div>
            <button class="more" aria-label={$_('playlist.moreOptions')} on:click|stopPropagation={(e) => {
              const box = e.currentTarget.getBoundingClientRect();
              menu(book, box.left, box.bottom);
            }}><Icon name="more-vertical" size={20} /></button>
          </div>
          {#if book.description}<p class="words">{book.description}</p>{/if}
          <div class="end">
            {#if book.status}
              <span class="note status" role="status">{book.status}</span>
            {:else}
              <span class="note">{whyWords(book.why, $_)}</span>
            {/if}
            <button class="go" on:click|stopPropagation={() => void (here ? togglePlay() : book.go())} aria-label={`${word}: ${book.title}`} title={word}>
              <Icon name={here && $isPlaying ? 'pause' : actionIcon(book)} size={20} />
            </button>
          </div>
        </article>
      {/each}
    </div>
  </section>
{/if}

<style>
  section { margin-bottom: var(--spacing-lg); padding: 0 var(--home-pad-x, 0); }
  h2 { margin: 0 0 var(--spacing-sm); font-size: 1.1875rem; font-weight: var(--font-weight-bold); color: var(--text-primary); }
  .cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 340px), 1fr)); gap: 12px; }
  article {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
    padding: 12px;
    border: 1px solid transparent;
    border-radius: var(--radius-md);
    background: var(--bg-elevated);
    transition: background-color 0.2s ease;
    -webkit-tap-highlight-color: transparent;
  }
  :global(html.layout-mobile) article { border-color: var(--border-color); background: var(--bg-surface); }
  article:has(.open:active), :global(html.layout-mobile) article:has(.open:active) { background: var(--bg-highlight); }
  /* The whole card opens the book; the other buttons lie over it. */
  .open { position: absolute; inset: 0; border: none; border-radius: inherit; background: none; cursor: pointer; }
  .open:focus-visible { outline: 2px solid var(--accent-primary); outline-offset: 2px; }
  .top { display: flex; align-items: flex-start; gap: 12px; }
  /* A tap on the cover goes through to what opens the book. */
  .art { position: relative; flex-shrink: 0; width: 104px; height: 104px; overflow: hidden; border-radius: var(--radius-sm); pointer-events: none; }
  .about { flex: 1; min-width: 0; padding-top: 2px; }
  h3 { margin: 0 0 4px; font-size: var(--font-size-md); font-weight: var(--font-weight-bold); line-height: 1.3; color: var(--text-primary); -webkit-line-clamp: 3; line-clamp: 3; }
  .line { font-size: var(--font-size-sm); }
  p { margin: 0; line-height: 1.4; color: var(--text-secondary); -webkit-line-clamp: 2; line-clamp: 2; }
  h3, p { display: -webkit-box; -webkit-box-orient: vertical; overflow: hidden; overflow-wrap: anywhere; }
  .words { font-size: var(--font-size-sm); }
  .end { display: flex; align-items: center; justify-content: space-between; gap: 12px; margin-top: auto; }
  .note { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--font-size-xs); color: var(--text-subdued); }
  .status { color: var(--accent-primary); }
  .more, .go { position: relative; display: grid; flex-shrink: 0; place-items: center; width: 44px; height: 44px; border: none; background: none; color: var(--text-secondary); cursor: pointer; }
  .more { margin: -8px -10px 0 -4px; }
  .go { width: 40px; height: 40px; border: 1px solid var(--border-color); border-radius: var(--radius-full); background: var(--bg-highlight); color: var(--text-primary); }
  .more:hover, .go:hover { color: var(--text-primary); }
  .go:active { transform: scale(0.94); }
</style>
