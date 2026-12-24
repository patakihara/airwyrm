<script lang="ts">
  /** Marks what is recommended, so that it is not taken for the library's own. */
  import { _ } from 'svelte-i18n';
  import Icon from '$lib/components/Icon.svelte';

  /** On a cover, in its corner; else before a title. */
  export let corner = false;
</script>

<span class="mark" class:corner role="img" aria-label={$_('auralis.notInLibrary')} title={$_('auralis.notInLibrary')}>
  <Icon name="sparkles" size={corner ? 13 : 17} />
</span>

<style>
  .mark { display: inline-flex; vertical-align: -2px; margin-right: 6px; color: var(--accent-primary); }
  .corner {
    position: absolute;
    top: 6px;
    left: 6px;
    z-index: 1;
    margin: 0;
    padding: 5px;
    border-radius: var(--radius-full);
    background: rgba(0, 0, 0, 0.62);
  }
</style>
