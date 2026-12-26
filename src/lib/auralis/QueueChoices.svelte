<script lang="ts">
  /** The queue's style and Autoplay, kept by the server for every device. */
  import { onMount } from 'svelte';
  import { _ } from 'svelte-i18n';
  import Icon from '$lib/components/Icon.svelte';
  import SettingRow from '$lib/components/settings/SettingRow.svelte';
  import SettingToggle from '$lib/components/settings/SettingToggle.svelte';
  import { addToast } from '$lib/stores/toast';
  import { choices, choose, isAway, loadChoices } from './choices';

  const STYLES = ['youtube', 'spotify', 'auralis'] as const;
  const AUTOPLAY = [['music', 'autoplayMusic'], ['spoken', 'autoplaySpoken']] as const;

  $: disabled = $isAway || !$choices;
  $: awaySays = $isAway ? $_('auralis.queue.away') : undefined;

  // Another device may have changed them since, and a server that is away comes back.
  onMount(() => {
    void loadChoices();
    const again = setInterval(() => $isAway && void loadChoices(), 10_000);
    return () => clearInterval(again);
  });

  async function pick(change: Parameters<typeof choose>[0]) {
    if (!(await choose(change))) addToast($_('auralis.queue.notChanged'), 'error');
  }
</script>

<div class="styles" class:disabled id="setting-queue-style" role="radiogroup" aria-labelledby="queue-style-label">
  <span class="label" id="queue-style-label">{$_('auralis.queue.style')}</span>
  <span class="desc">{awaySays ?? $_('auralis.queue.styleDesc')}</span>
  {#each STYLES as style (style)}
    {@const chosen = $choices?.queueStyle === style}
    <button type="button" role="radio" aria-checked={chosen} class:chosen {disabled} on:click={() => chosen || void pick({ queueStyle: style })}>
      <span class="words">
        <span class="name">{$_(`auralis.queue.styles.${style}`)}</span>
        <span class="desc">{$_(`auralis.queue.styles.${style}Desc`)}</span>
      </span>
      <span class="mark" aria-hidden="true">{#if chosen}<Icon name="check" size={18} />{/if}</span>
    </button>
  {/each}
</div>

{#each AUTOPLAY as [queue, key], i (queue)}
  <SettingRow id={i === 0 ? 'setting-autoplay' : undefined} label={$_(`auralis.queue.${key}`)} description={$_(`auralis.queue.${key}Desc`)} {disabled} disabledReason={awaySays}>
    <SettingToggle
      checked={$choices?.autoplay[queue] ?? false}
      label={$_(`auralis.queue.${key}`)}
      {disabled}
      on:change={(e) => void pick({ autoplay: { [queue]: e.detail } })}
    />
  </SettingRow>
{/each}

<style>
  .styles { display: flex; flex-direction: column; padding: 14px 16px; border-bottom: 1px solid var(--border-color); }
  .styles.disabled { opacity: 0.5; }
  .label { color: var(--text-primary); font-size: 0.9375rem; font-weight: 500; line-height: 1.3; }
  .desc { color: var(--text-secondary); font-size: 0.8125rem; line-height: 1.4; }
  button { display: flex; align-items: center; gap: var(--spacing-sm); min-height: 54px; margin-top: var(--spacing-sm); padding: var(--spacing-sm) var(--spacing-md); border: 1px solid var(--border-color); border-radius: var(--radius-md); background: none; color: var(--text-primary); font: inherit; text-align: left; cursor: pointer; }
  button:disabled { opacity: 1; cursor: default; }
  button.chosen { border-color: var(--accent-primary); }
  .words { display: flex; flex: 1; flex-direction: column; min-width: 0; }
  .name { font-size: 0.9375rem; font-weight: var(--font-weight-medium); }
  .mark { flex-shrink: 0; width: 18px; height: 18px; color: var(--accent-primary); }
</style>
