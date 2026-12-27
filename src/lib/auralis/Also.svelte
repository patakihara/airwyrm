<script lang="ts">
  /** The other place that the person got to in a download, with a way there. */
  import { _ } from 'svelte-i18n';
  import Icon from '$lib/components/Icon.svelte';
  import { alsoSeen, type Download } from './downloads';
  import { alsoWords, goToAlso } from './offline';

  export let item: Download;
</script>

{#if item.also}
  <div class="also" role="status">
    <span>{alsoWords(item.also)}</span>
    <button type="button" class="go" on:click|stopPropagation={() => void goToAlso(item)}>{$_('auralis.downloads.goThere')}</button>
    <button type="button" class="x" aria-label={$_('auralis.downloads.stayHere')} on:click|stopPropagation={() => void alsoSeen(item.ref)}><Icon name="x" size={16} /></button>
  </div>
{/if}

<style>
  .also { display: flex; align-items: center; gap: var(--spacing-xs); margin: var(--spacing-sm) var(--spacing-lg); padding: 4px 4px 4px var(--spacing-md); border-radius: var(--radius-md); background: var(--bg-surface); color: var(--text-secondary); font-size: var(--font-size-sm); }
  .also span { flex: 1; min-width: 0; }
  button { display: flex; align-items: center; justify-content: center; min-width: 44px; min-height: 44px; border: none; background: none; color: var(--text-primary); cursor: pointer; }
  .go { padding: 0 var(--spacing-sm); color: var(--accent-primary); font-size: var(--font-size-sm); font-weight: var(--font-weight-semibold); }
  :global(html.layout-mobile) .also { margin-inline: var(--spacing-md); }
</style>
