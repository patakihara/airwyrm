<script lang="ts">
  /** Says that a part of Home is missing, and why, or that the server is too old for the queue. */
  import { _ } from 'svelte-i18n';
  import { session } from './api';
  import { loadPicks, missing } from './picks';
  import { loadPictures } from './pictures';
  import { loadTop, topFailed } from './top';

  $: say = $topFailed ? 'failed' : $missing;

  function retry() {
    void loadPicks(true);
    void loadTop(true);
    void loadPictures(true);
  }
</script>

{#if $session.needs_update}
  <div class="notice" role="status"><span>{$_('auralis.needsUpdate')}</span></div>
{/if}

{#if say}
  <div class="notice" role="status">
    <span>{$_(`auralis.picks.${say}`)}</span>
    <button type="button" on:click={retry}>{$_('common.retry')}</button>
  </div>
{/if}

<style>
  .notice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--spacing-md);
    margin: 0 var(--home-pad-x, 0) var(--spacing-lg);
    padding: var(--spacing-sm) var(--spacing-md);
    border-radius: var(--radius-md);
    background: var(--bg-elevated);
    color: var(--text-secondary);
    font-size: var(--font-size-sm);
  }
  button {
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
</style>
