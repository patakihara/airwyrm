<script lang="ts">
  /** What plays by itself once the queue ran out, below what was put in it. Pressing one plays it now. */
  import { onMount } from 'svelte';
  import { _ } from 'svelte-i18n';
  import { longpress } from '$lib/actions/longpress';
  import { contextMenu } from '$lib/stores/ui';
  import { refKey, type Card } from './api';
  import Cover from './Cover.svelte';
  import { comingUp, playItem, refreshComing } from './play';
  import { itemMenu } from './spoken';

  // It can have been marked played, or finished, on another device since.
  onMount(refreshComing);

  const menu = (card: Card, x: number, y: number) => contextMenu.set({ visible: true, x, y, items: itemMenu(card, $_) });
</script>

{#if $comingUp.length > 0}
  <section>
    <h4>{$_('auralis.playsByItself')}</h4>
    <ul>
      {#each $comingUp as card (refKey(card.ref))}
        <li
          use:longpress={{ onLongPress: ({ clientX, clientY }) => menu(card, clientX, clientY) }}
          on:contextmenu|preventDefault={(e) => menu(card, e.clientX, e.clientY)}
        >
          <button on:click={() => void playItem(refKey(card.ref))}>
            <span class="art"><Cover art={card.art} kind={card.kind} size={18} progress={card.progress} /></span>
            <span class="words">
              <span class="title">{card.title}</span>
              {#if card.sub}<small>{card.sub}</small>{/if}
            </span>
          </button>
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  section { flex: 0 1 auto; min-height: 108px; margin-top: var(--spacing-md); overflow-y: auto; }
  :global(.layout-mobile) section { flex-shrink: 0; }
  h4 { margin: 0 0 var(--spacing-sm); color: var(--text-subdued); font-size: 0.6875rem; font-weight: var(--font-weight-bold); letter-spacing: 0.1em; text-transform: uppercase; }
  ul { margin: 0; padding: 0; list-style: none; }
  li { border-radius: var(--radius-md); -webkit-touch-callout: none; }
  li:hover { background: var(--surface-subtle-hover); }
  button { display: flex; align-items: center; gap: var(--spacing-sm); width: 100%; min-height: 56px; padding: var(--spacing-xs); border: none; background: none; color: var(--text-primary); font: inherit; text-align: left; cursor: pointer; }
  .art { flex-shrink: 0; width: 40px; height: 40px; overflow: hidden; border-radius: var(--radius-sm); }
  .words { display: flex; flex: 1; flex-direction: column; min-width: 0; }
  .title, small { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .title { font-size: var(--font-size-base); font-weight: var(--font-weight-medium); }
  small { color: var(--text-secondary); font-size: var(--font-size-sm); }
</style>
