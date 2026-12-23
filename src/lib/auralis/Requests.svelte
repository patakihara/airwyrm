<script lang="ts">
  import { onMount } from 'svelte';
  import type { Request } from './api';
  import { cancel, choose, loadRequests, MEDIA, requests, requestsError, retry, statusWords, watchRequests } from './requests';
  import { bytes } from './format';
  import FoundRow from './FoundRow.svelte';

  let busy: Record<string, boolean> = {};

  onMount(watchRequests);

  async function once(id: string, act: () => Promise<unknown>) {
    if (busy[id]) return;
    busy = { ...busy, [id]: true };
    try {
      await act();
    } finally {
      busy = { ...busy, [id]: false };
    }
  }

  const can = (r: Request, verb: Request['verbs'][number]) => r.verbs.includes(verb);
  const line = (...parts: (string | null)[]) => parts.filter(Boolean).join(' · ');
  const releases = (n: number) => (n === 1 ? '1 release' : `${n} releases`);
</script>

{#if $requestsError && !$requests}
  <p class="note" role="alert">{$requestsError}. <button class="link" on:click={loadRequests}>Try again</button></p>
{:else if !$requests}
  <p class="note" role="status">Loading…</p>
{:else if !$requests.length}
  <p class="note">Nothing is on its way. Search for an album, a book or a podcast to request it.</p>
{:else}
  <ul>
    {#each $requests as r (r.id)}
      <FoundRow
        art={r.art}
        kind={r.medium === 'album' || r.medium === 'song' ? 'album' : 'book'}
        title={r.title}
        meta={line(MEDIA[r.medium], r.creator, r.source, r.size === null ? null : bytes(r.size))}
        status={statusWords(r.status, r.progress, r.reason)}
        failed={r.status === 'failed'}
        opens={false}
      >
        {#if can(r, 'retry')}
          <button class="act" disabled={busy[r.id]} on:click={() => once(r.id, () => retry(r.id))}>Try again</button>
        {/if}
        {#if can(r, 'cancel')}
          <button class="act" aria-label="Cancel {r.title}" disabled={busy[r.id]} on:click={() => once(r.id, () => cancel(r.id))}>Cancel</button>
        {/if}
      </FoundRow>
      {#if r.status === 'downloading' && r.progress !== null}
        <li class="bar" aria-hidden="true"><b style="width: {r.progress * 100}%"></b></li>
      {/if}
      {#if r.candidates.length && (can(r, 'choose') || can(r, 'pickAnother'))}
        <li class="releases">
          <p>{can(r, 'choose') ? `${releases(r.candidates.length)} found, and none is clearly the best. Pick one:` : `${releases(r.candidates.length)} left to try:`}</p>
          {#each r.candidates as c (c.id)}
            <button disabled={busy[r.id]} on:click={() => once(r.id, () => choose(r.id, c.id))}>
              <span>{c.title}</span>
              <small>{line(c.source, c.size === null ? null : bytes(c.size))}</small>
            </button>
          {/each}
        </li>
      {/if}
    {/each}
  </ul>
{/if}

<style>
  ul { margin: 0; padding: 0; list-style: none; }
  .bar { height: 4px; margin-top: -4px; overflow: hidden; border-radius: 2px; background: var(--surface-subtle); }
  .bar b { display: block; height: 100%; background: var(--accent-primary); }
  .releases { display: grid; gap: 8px; padding: 12px 0 20px; }
  .releases p { margin: 0; font-size: 0.9rem; color: var(--text-secondary); }
  .releases button {
    min-height: 52px;
    padding: 10px 14px;
    border: 1px solid var(--border-color);
    border-radius: 12px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font: inherit;
    text-align: left;
    overflow-wrap: anywhere;
    cursor: pointer;
  }
  .releases button:disabled { opacity: 0.5; }
  .releases small { display: block; margin-top: 2px; font-size: 0.85rem; color: var(--text-secondary); }
  .note { padding: 32px 0; color: var(--text-secondary); text-align: center; }
  .link { min-height: 40px; padding: 0 4px; border: 0; background: none; color: var(--text-secondary); font: inherit; text-decoration: underline; cursor: pointer; }
</style>
