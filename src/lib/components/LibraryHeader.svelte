<script lang="ts">
  /** What every tab of the library has above its list: how many there are, what else it can do, and its sort. */
  import { _ } from "svelte-i18n";
  import Icon from "$lib/components/Icon.svelte";
  import { contextMenu } from "$lib/stores/ui";
  import { RANDOM, sortMenu, type Choice, type Sort } from "$lib/stores/librarySort";

  /** How many there are, in words. */
  export let count: string;
  /** Without a random order, which every list has. */
  export let choices: Choice[];
  export let sort: Sort;
  export let onSort: (sort: Sort) => void;

  $: all = [
    { id: null, label: $_("trackList.defaultOrder", { default: "Default" }) },
    ...choices,
    { id: RANDOM, label: $_("trackList.sortRandom", { default: "Random" }) },
  ];
  $: chosen = sort.id === null ? undefined : all.find(({ id }) => id === sort.id);

  function open(e: MouseEvent) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    contextMenu.set({ visible: true, x: box.right - 160, y: box.bottom + 6, items: sortMenu(all, sort, onSort) });
  }
</script>

<div class="library-header">
  <span class="count">{count}</span>
  <slot />
  <button type="button" class="sort" class:active={chosen} aria-haspopup="menu" on:click|stopPropagation={open}>
    <Icon name="arrow-up-down" size={16} />
    <span>{chosen?.label ?? $_("trackList.sort", { default: "Sort" })}</span>
  </button>
</div>

<style>
  .library-header {
    display: flex;
    align-items: center;
    gap: var(--spacing-xs);
    min-height: 44px;
    margin-bottom: var(--spacing-xs);
    padding: var(--spacing-sm) var(--spacing-md);
    border-bottom: 1px solid rgba(255, 255, 255, 0.06);
    flex-shrink: 0;
  }

  .count {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--font-size-xs);
    color: var(--text-secondary);
    font-weight: var(--font-weight-medium);
  }

  .sort,
  .library-header > :global(button) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: 32px;
    padding: 0 12px;
    border-radius: var(--radius-md);
    background: var(--bg-surface);
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
    white-space: nowrap;
    border: 1px solid transparent;
    cursor: pointer;
    transition: background-color var(--transition-fast), border-color var(--transition-fast);
  }

  .library-header > :global(button:hover) {
    background: var(--bg-highlight);
    border-color: rgba(255, 255, 255, 0.08);
  }

  :global(html.layout-mobile) .library-header > :global(button) {
    min-width: 44px;
    min-height: 44px;
    border-radius: var(--radius-full);
  }

  .library-header > .sort.active {
    color: var(--accent-primary);
    background: var(--accent-subtle);
  }
</style>
