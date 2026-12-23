<script lang="ts">
  /** Shows how fast it plays, and offers the other speeds in Audion's own menu. */
  import { _ } from 'svelte-i18n';
  import { contextMenu } from '$lib/stores/ui';
  import { playbackSpeed, setSpeed, SPEEDS } from '$lib/stores/player/speed';

  let className = '';
  export { className as class };

  function choose(e: MouseEvent) {
    const { left, top } = (e.currentTarget as HTMLElement).getBoundingClientRect();
    contextMenu.set({
      visible: true,
      x: left,
      y: top,
      items: SPEEDS.map((speed) => ({
        label: `${speed}×`,
        icon: speed === $playbackSpeed ? 'check' : undefined,
        action: () => setSpeed(speed),
      })),
    });
  }
</script>

<button
  type="button"
  class="{className} speed"
  class:active={$playbackSpeed !== 1}
  on:click|stopPropagation={choose}
  title={$_('player.speed')}
  aria-label="{$_('player.speed')}: {$playbackSpeed}×"
>
  {$playbackSpeed}×
</button>

<style>
  .speed {
    font-size: 0.9rem;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
</style>
