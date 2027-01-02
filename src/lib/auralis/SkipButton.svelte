<script lang="ts">
  /** Passes over the part of a YouTube episode that plays, where the person wants to be asked. */
  import { _ } from 'svelte-i18n';
  import { fade } from 'svelte/transition';
  import Icon from '$lib/components/Icon.svelte';
  import { currentTime, duration, seek } from '$lib/stores/player';
  import { isFullScreen } from '$lib/stores/ui';
  import { asks } from './owner';

  // A part about to end is over before a tap on it would land.
  $: part = $asks.find(({ start, end }) => start <= $currentTime && $currentTime < end - 1);
</script>

{#if part && $duration > 0}
  <button type="button" class:full={$isFullScreen} transition:fade={{ duration: 150 }} on:click|stopPropagation={() => part && void seek(part.end / $duration)}>
    {$_(`auralis.skips.button.${part.kind}`)}<Icon name="skip-forward" size={16} />
  </button>
{/if}

<style>
  button { position: fixed; right: calc(var(--spacing-md) + var(--safe-area-right, 0px)); bottom: calc(var(--player-height, 96px) + var(--spacing-md)); z-index: var(--z-toast, 1100); display: flex; align-items: center; gap: var(--spacing-sm); min-height: 44px; padding: 0 var(--spacing-md); border: 1px solid var(--border-color); border-radius: var(--radius-full, 999px); background: var(--bg-elevated); color: var(--text-primary); font: inherit; font-weight: var(--font-weight-medium); box-shadow: 0 4px 16px rgb(0 0 0 / 0.35); cursor: pointer; }
  :global(html.layout-mobile) button { bottom: calc(var(--bottom-chrome-inset, 64px) + 12px); }
  /* The full-screen player's own controls are at the bottom. */
  button.full, :global(html.layout-mobile) button.full { top: calc(var(--safe-area-top, 0px) + 64px); bottom: auto; }
</style>
