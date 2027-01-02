<script lang="ts">
  /** What is done with each kind of part that SponsorBlock has of a YouTube episode, kept by the server for every device. */
  import { _ } from 'svelte-i18n';
  import SettingRow from '$lib/components/settings/SettingRow.svelte';
  import { addToast } from '$lib/stores/toast';
  import type { SkipMode } from './api';
  import { choices, choose, isAway } from './choices';
  import type { SkipKind } from './player';

  const KINDS: SkipKind[] = ['sponsor', 'selfpromo', 'reminder', 'intro', 'outro', 'preview', 'hook', 'filler', 'offtopic'];
  const MODES: SkipMode[] = ['skip', 'ask', 'off'];

  $: awaySays = $isAway ? $_('auralis.queue.away') : undefined;

  async function pick(kind: SkipKind, box: HTMLSelectElement) {
    if (await choose({ skips: { [kind]: box.value as SkipMode } })) return;
    box.value = $choices?.skips?.[kind] ?? 'off';
    addToast($_('auralis.queue.notChanged'), 'error');
  }
</script>

{#if $choices?.skips}
  <div class="head" id="setting-sponsorblock">
    <span class="title">{$_('auralis.skips.title')}</span>
    <span class="desc">{$_('auralis.skips.desc')}</span>
  </div>
  {#each KINDS as kind (kind)}
    <SettingRow label={$_(`auralis.skips.kinds.${kind}`)} disabled={$isAway} disabledReason={awaySays}>
      <select class="setting-select" value={$choices.skips[kind]} disabled={$isAway} aria-label={$_(`auralis.skips.kinds.${kind}`)} on:change={(e) => void pick(kind, e.currentTarget)}>
        {#each MODES as mode (mode)}<option value={mode}>{$_(`auralis.skips.modes.${mode}`)}</option>{/each}
      </select>
    </SettingRow>
  {/each}
{/if}

<style>
  .head { display: flex; flex-direction: column; padding: 14px 16px 6px; }
  .title { color: var(--text-primary); font-size: 0.9375rem; font-weight: 500; line-height: 1.3; }
  .desc { color: var(--text-secondary); font-size: 0.8125rem; line-height: 1.4; }
</style>
