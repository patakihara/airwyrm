<script lang="ts">
  /** Where a playlist's import from Spotify stands, and the songs it could not bring. */
  import { _ } from 'svelte-i18n';
  import { listImport, listsRead, type ListImport } from './lists';

  export let playlistId: number;

  let now: ListImport | null = null;
  let open = false;
  let asked = 0;

  async function read(id: number) {
    const mine = ++asked;
    const got = await listImport(id).catch(() => null);
    if (mine === asked) now = got;
  }
  $: ($listsRead, read(playlistId));
  $: (playlistId, (open = false));

  const REASONS = ['noMatch', 'notASong', 'unavailable', 'listFull'];
  const STOPS = ['playlist_not_found', 'spotify_unavailable', 'medium_unavailable'];

  $: missing = now && (now.state === 'done' || now.state === 'stopped') ? now.unmatched : [];
  $: said = !now ? ''
    : now.state === 'reading' ? $_('auralis.import.reading')
    : now.state === 'matching' ? $_('auralis.import.matching', { values: { done: now.done, total: now.total } })
    : now.state === 'stopped' ? $_('auralis.import.stopped', { values: { done: now.done, total: now.total } })
    : '';
  $: why = now?.state === 'stopped' && STOPS.includes(now.stopped ?? '') ? $_(`auralis.import.why.${now.stopped}`) : '';
</script>

{#if said || missing.length}
  <section class="import" aria-label={$_('auralis.import.label')}>
    {#if said}
      <p role="status">{said}</p>
      {#if now?.state === 'matching' && now.total > 0}
        <progress max={now.total} value={now.done} aria-label={$_('auralis.import.label')}></progress>
      {/if}
      {#if why}<p class="why">{why}</p>{/if}
    {/if}
    {#if missing.length}
      <div class="missing">
        <p>{$_('auralis.import.missing', { values: { count: missing.length } })}</p>
        <button class="show" aria-expanded={open} on:click={() => (open = !open)}>
          {$_(open ? 'auralis.import.hide' : 'auralis.import.show')}
        </button>
      </div>
      {#if open}
        <ul>
          {#each missing as song}
            <li>
              <span class="title">{song.title ?? $_('auralis.import.nameless')}</span>
              <span class="why">
                {[song.artists.join(', '), REASONS.includes(song.reason) ? $_(`auralis.import.reasons.${song.reason}`) : ''].filter(Boolean).join(' • ')}
              </span>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
  </section>
{/if}

<style>
  .import {
    margin: 0 var(--spacing-md) var(--spacing-md);
    padding: var(--spacing-md);
    border-radius: var(--radius-md);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
  }
  p { margin: 0; }
  .why { color: var(--text-secondary); }
  progress { display: block; width: 100%; margin-top: var(--spacing-sm); accent-color: var(--accent-primary); }
  .missing { display: flex; align-items: center; justify-content: space-between; gap: var(--spacing-md); }
  .show {
    min-height: 40px;
    padding: 0 var(--spacing-md);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-full);
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-weight: var(--font-weight-semibold);
    cursor: pointer;
  }
  ul { margin: var(--spacing-sm) 0 0; padding: 0; list-style: none; max-height: 40vh; overflow-y: auto; }
  li { display: flex; flex-direction: column; padding: var(--spacing-xs) 0; }
</style>
