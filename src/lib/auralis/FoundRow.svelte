<script lang="ts">
  import { createEventDispatcher } from 'svelte';
  import Cover from './Cover.svelte';

  export let art: string | null;
  export let kind: string;
  export let title: string;
  export let meta: string;
  export let status = '';
  export let failed = false;
  /** Whether a tap on the row does something. */
  export let opens = true;
  export let now = false;

  const dispatch = createEventDispatcher<{ open: void }>();
</script>

<li>
  <svelte:element
    this={opens ? 'button' : 'div'}
    role={opens ? 'button' : undefined}
    class="open"
    class:now
    on:click={() => opens && dispatch('open')}
  >
    <span class="art"><Cover {art} {kind} size={20} /></span>
    <span class="name">
      <span>{title}</span>
      <small>{meta}</small>
      {#if status}<small class="status" class:failed role="status">{status}</small>{/if}
    </span>
  </svelte:element>
  <slot />
</li>

<style>
  li { display: flex; align-items: center; gap: 8px; min-height: 68px; border-bottom: 1px solid var(--border-subtle); }
  .open {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 12px;
    min-width: 0;
    padding: 8px 0;
    border: 0;
    background: none;
    color: var(--text-primary);
    font: inherit;
    text-align: left;
  }
  button.open { cursor: pointer; }
  .now { color: var(--accent-hover); }
  .art { flex: 0 0 52px; }
  .name { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .name > span { display: -webkit-box; overflow: hidden; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; }
  small { display: block; margin-top: 2px; font-size: 0.85rem; color: var(--text-secondary); }
  .status { color: var(--accent-hover); }
  .status.failed { color: var(--error-color, #ff6b6b); }
  li :global(.act) {
    flex: none;
    min-width: 48px;
    min-height: 40px;
    padding: 0 14px;
    border: 1px solid var(--border-color);
    border-radius: 20px;
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-size: 0.9rem;
    font-weight: 600;
    cursor: pointer;
  }
  li :global(.act:disabled) { opacity: 0.5; }
</style>
