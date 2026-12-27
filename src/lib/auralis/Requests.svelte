<script lang="ts">
  /** What the person asked for that is on its way, and the releases they are asked to choose between. */
  import { onMount } from 'svelte';
  import { _ } from 'svelte-i18n';
  import { counted } from '$lib/i18n/counted';
  import EmptyState from '$lib/components/EmptyState.svelte';
  import LibraryHeader from '$lib/components/LibraryHeader.svelte';
  import { AS_IT_IS, byText, inOrder, setSort, sorts } from '$lib/stores/librarySort';
  import { goToDiscover } from '$lib/stores/view';
  import { session, startSignIn, type Request } from './api';
  import { cancel, choose, loadRequests, MEDIA, requests, requestsError, retry, statusWords, watchRequests } from './requests';
  import { bytes } from './format';
  import ItemRow from './ItemRow.svelte';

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

  $: sort = $sorts.requests ?? AS_IT_IS;
  $: choices = [
    { id: 'name', label: $_('trackList.sortTitleAZ', { default: 'Name (A-Z)' }) },
    { id: 'name-desc', label: $_('trackList.sortTitleZA', { default: 'Name (Z-A)' }) },
  ];
  const byTitle = byText<Request>((r) => r.title);
  $: sorted = inOrder($requests ?? [], sort, (r) => r.id, { name: byTitle, 'name-desc': (a, b) => byTitle(b, a) });

  const can = (r: Request, verb: Request['verbs'][number]) => r.verbs.includes(verb);
  const line = (...parts: (string | null)[]) => parts.filter(Boolean).join(' · ');
  const releases = (n: number) => (n === 1 ? '1 release' : `${n} releases`);
</script>

{#if !$session.signed_in}
  <EmptyState icon="download" title={$_('auralis.signInTitle')} description={$_('auralis.signInHint')}
    actionLabel={$_('auralis.signIn')} onAction={startSignIn} />
{:else if $requestsError && !$requests}
  <EmptyState icon="cloud-off" title={$_('auralis.notLoaded')} description={$requestsError}
    actionLabel={$_('auralis.tryAgain')} onAction={loadRequests} />
{:else if $requests && !$requests.length}
  <EmptyState icon="download" title={$_('auralis.noRequests')} description={$_('auralis.noRequestsHint')}
    actionLabel={$_('sidebar.discover')} onAction={() => goToDiscover()} />
{:else}
  {#if sorted.length}
    <LibraryHeader count={$counted(sorted.length, 'auralis.requests')} {choices} {sort} onSort={(sort) => setSort('requests', sort)} />
  {/if}
  <div class="list">
    {#each sorted as r (r.id)}
      <ItemRow
        art={r.art}
        kind={{ album: 'album', song: 'track', book: 'book', podcast: 'show' }[r.medium]}
        title={r.title}
        meta={line(MEDIA[r.medium], r.creator, r.source, r.size === null ? null : bytes(r.size))}
        status={statusWords(r.status, r.progress, r.reason)}
        failed={r.status === 'failed'}
        opens={false}
      >
        {#if can(r, 'retry')}
          <button class="act" disabled={busy[r.id]} on:click={() => once(r.id, () => retry(r.id))}>{$_('auralis.tryAgain')}</button>
        {/if}
        {#if can(r, 'cancel')}
          <button class="act" aria-label="{$_('common.cancel')} {r.title}" disabled={busy[r.id]} on:click={() => once(r.id, () => cancel(r.id))}>{$_('common.cancel')}</button>
        {/if}
      </ItemRow>
      {#if r.status === 'downloading' && r.progress !== null}
        <div class="bar" aria-hidden="true"><b style="width: {r.progress * 100}%"></b></div>
      {/if}
      {#if r.candidates.length && (can(r, 'choose') || can(r, 'pickAnother'))}
        <div class="releases">
          <p>{can(r, 'choose') ? `${releases(r.candidates.length)} found, and none is clearly the best. Pick one:` : `${releases(r.candidates.length)} left to try:`}</p>
          {#each r.candidates as c (c.id)}
            <button disabled={busy[r.id]} on:click={() => once(r.id, () => choose(r.id, c.id))}>
              <span>{c.title}</span>
              <small>{line(c.source, c.size === null ? null : bytes(c.size))}</small>
            </button>
          {/each}
        </div>
      {/if}
    {/each}
  </div>
{/if}

<style>
  .list { display: flex; flex-direction: column; gap: var(--spacing-xs); padding: var(--spacing-xs) var(--spacing-md) var(--spacing-lg); }
  .bar { height: 4px; margin: 0 var(--spacing-sm); overflow: hidden; border-radius: 2px; background: var(--bg-highlight); }
  .bar b { display: block; height: 100%; background: var(--accent-primary); }
  .releases { display: grid; gap: var(--spacing-sm); padding: var(--spacing-xs) var(--spacing-sm) var(--spacing-md); }
  .releases p { margin: 0; color: var(--text-secondary); font-size: var(--font-size-sm); }
  .releases button {
    min-height: 52px;
    padding: var(--spacing-sm) var(--spacing-md);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-md);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font: inherit;
    text-align: left;
    overflow-wrap: anywhere;
    cursor: pointer;
  }
  .releases button:hover { background: var(--bg-highlight); }
  .releases button:disabled { opacity: 0.5; }
  .releases small { display: block; margin-top: 2px; color: var(--text-secondary); font-size: var(--font-size-sm); }
  :global(html.layout-mobile) .list { padding-inline: var(--spacing-xs); }
</style>
