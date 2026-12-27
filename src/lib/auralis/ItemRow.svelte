<script lang="ts">
  /** A row in the look of Audion's own search results, with room for a state and what can be done about it. */
  import { createEventDispatcher } from 'svelte';
  import { _ } from 'svelte-i18n';
  import Icon from '$lib/components/Icon.svelte';
  import { longpress } from '$lib/actions/longpress';
  import { contextMenu, type ContextMenuItem } from '$lib/stores/ui';
  import Cover from './Cover.svelte';

  export let art: string | null;
  /** The cover's address where it is on this device. */
  export let file: string | null = null;
  export let kind: string;
  export let title: string;
  export let meta: string;
  /** How much of it has been heard, from 0 to 1. */
  export let progress: number | null = null;
  export let status = '';
  export let failed = false;
  /** Whether a tap on the row does something. */
  export let opens = true;
  export let now = false;
  /** What its menu holds. Without any it has none. */
  export let menu: (() => ContextMenuItem[]) | null = null;

  const dispatch = createEventDispatcher<{ open: void }>();

  function showMenu(x: number, y: number) {
    if (menu) contextMenu.set({ visible: true, x, y, items: menu() });
  }

  function openMore(e: MouseEvent) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect();
    showMenu(box.left, box.bottom);
  }

  function keydown(e: KeyboardEvent) {
    if (e.target !== e.currentTarget || (e.key !== 'Enter' && e.key !== ' ')) return;
    e.preventDefault();
    if (opens) dispatch('open');
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex a11y_no_static_element_interactions -->
<div
  class="item-row"
  class:opens
  class:now
  role={opens ? 'button' : 'group'}
  tabindex={opens ? 0 : undefined}
  aria-label={title}
  on:click={() => opens && dispatch('open')}
  on:keydown={keydown}
  on:contextmenu={(e) => {
    if (!menu) return;
    e.preventDefault();
    showMenu(e.clientX, e.clientY);
  }}
  use:longpress={{ onLongPress: ({ clientX, clientY }) => showMenu(clientX, clientY) }}
>
  <div class="art"><Cover {art} {file} {kind} {progress} size={16} /></div>
  <div class="info">
    <span class="title truncate">{title}</span>
    <span class="meta truncate">{meta}</span>
    {#if status}<span class="status" class:failed role="status">{status}</span>{/if}
  </div>
  <slot />
  {#if menu}
    <button type="button" class="more" aria-label={$_('playlist.moreOptions')} on:click|stopPropagation={openMore}>
      <Icon name="more-vertical" size={20} />
    </button>
  {/if}
</div>

<style>
  .item-row {
    display: flex;
    align-items: center;
    gap: var(--spacing-md);
    padding: var(--spacing-sm);
    border-radius: var(--radius-sm);
    text-align: left;
    transition: background-color var(--transition-fast), transform 120ms var(--ease-spring-snappy);
    -webkit-touch-callout: none;
  }
  .opens { cursor: pointer; }
  .opens:hover { background-color: var(--bg-elevated); }
  .opens:active { transform: scale(0.985); }
  .item-row:focus-visible { outline: 2px solid var(--accent-primary); outline-offset: -2px; }
  .art { width: 40px; height: 40px; flex-shrink: 0; overflow: hidden; border-radius: var(--radius-xs); }
  .info { display: flex; flex: 1 1 0; flex-direction: column; gap: 2px; min-width: 0; }
  .title { font-size: 0.9375rem; font-weight: var(--font-weight-medium); color: var(--text-primary); }
  .now .title { color: var(--accent-primary); }
  .meta { font-size: var(--font-size-sm); color: var(--text-secondary); }
  .status { font-size: var(--font-size-sm); color: var(--accent-primary); }
  .status.failed { color: var(--error-color); }
  .truncate { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .more {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 44px;
    height: 44px;
    flex-shrink: 0;
    border-radius: var(--radius-full);
    color: var(--text-subdued);
  }
  .more:active { background-color: var(--surface-subtle-hover, rgba(255, 255, 255, 0.12)); color: var(--text-primary); }
  .item-row :global(.act) {
    flex: none;
    min-height: 36px;
    padding: 0 var(--spacing-md);
    border: 1px solid var(--border-color);
    border-radius: var(--radius-full);
    background: transparent;
    color: var(--text-primary);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
    cursor: pointer;
  }
  .item-row :global(.act:hover) { background: var(--surface-subtle-hover); }
  .item-row :global(.act:disabled) { opacity: 0.5; }
  :global(html.layout-mobile) .item-row {
    gap: var(--spacing-sm);
    min-height: 56px;
    padding: var(--spacing-xs) var(--spacing-xs) var(--spacing-xs) var(--spacing-sm);
  }
  :global(html.layout-mobile) .item-row :global(.act) { min-height: 40px; }
</style>
