<script lang="ts">
  import { onMount } from "svelte";
  import { _ } from "svelte-i18n";
  import Icon from "$lib/components/Icon.svelte";
  import { tracks as libraryTracks } from "$lib/stores/library";
  import { session, signIn, signInError, signInWanted, signOut } from "$lib/auralis/api";
  import { downloadAhead, downloadOnAnyNetwork, downloads, followDownloads, letGoOfHeard } from "$lib/auralis/downloads";
  import { setLearns } from "$lib/auralis/queue";
  import SettingRow from "./SettingRow.svelte";
  import SettingToggle from "./SettingToggle.svelte";
  import { syncError, syncing, syncLibrary } from "$lib/auralis/library";

  // Only Android says whether a network is metered.
  const isAndroid = /android/i.test(navigator.userAgent);

  let card: HTMLElement;
  let server = $session.server;
  let edited = false;
  let opened = false;
  let leaving = false;

  $: if (!edited) server = $session.server;
  $: if ($session.signed_in) opened = false;
  $: synced = $libraryTracks.filter((t) => t.external_id?.startsWith("jellyfin:")).length;

  async function submit() {
    if (!server.trim()) return;
    await signIn(server.trim());
    opened = !$signInError;
  }

  async function leave() {
    leaving = true;
    try {
      await signOut();
    } finally {
      leaving = false;
    }
  }

  onMount(() => {
    followDownloads();
    if (!$signInWanted) return;
    signInWanted.set(false);
    requestAnimationFrame(() => card?.scrollIntoView({ block: "center" }));
  });
</script>

<section class="settings-section" aria-labelledby="auralis-heading">
  <div class="section-header-row">
    <h2 class="settings-section-title" id="auralis-heading">Auralis</h2>
    <p class="settings-section-desc">{$_("auralis.settingsSubtitle")}</p>
  </div>
  <div class="section-body">
    <div class="settings-card" id="setting-auralis" bind:this={card}>
      {#if $session.signed_in}
        <div class="connected-account-card">
          <div class="connected-account-main">
            <div class="connected-avatar" aria-hidden="true"><Icon name="server" size={18} /></div>
            <div class="connected-info">
              <div class="connected-primary">
                <span class="status-dot" aria-hidden="true"></span>
                {#if $session.username}<span>{$session.username}</span>{/if}
                <span class="connected-host">{$session.server.replace(/^https?:\/\//, "")}</span>
              </div>
              <span class="connected-meta">
                {$syncing ? $_("auralis.syncing") : $_("auralis.tracksSynced", { values: { count: synced } })}
              </span>
            </div>
          </div>
          <div class="actions">
            <button class="btn-outline-compact" on:click={syncLibrary} disabled={$syncing}>
              <Icon name="refresh" size={14} /> {$_("auralis.syncNow")}
            </button>
            <button class="btn-outline-compact" on:click={leave} disabled={leaving}>{$_("auralis.signOut")}</button>
          </div>
        </div>
        {#if $session.needs_update}
          <div class="banner" role="status"><Icon name="alert-circle" size={15} /><span>{$_("auralis.needsUpdate")}</span></div>
        {/if}
        {#if $syncError}
          <div class="banner error" role="alert"><Icon name="alert-circle" size={15} /><span>{$syncError}</span></div>
        {/if}
        <SettingRow id="setting-auralis-learn" label={$_("auralis.learn")} description={$_("auralis.learnDesc")}>
          <SettingToggle
            checked={$session.learns}
            label={$_("auralis.toggleLearn")}
            on:change={(e) => setLearns(e.detail)}
          />
        </SettingRow>
        {#if $session.owns_queue}
          <SettingRow id="setting-auralis-ahead" label={$_("auralis.ahead")} description={$_("auralis.aheadDesc")}>
            <SettingToggle
              checked={$downloads.ahead}
              label={$_("auralis.toggleAhead")}
              on:change={(e) => downloadAhead(e.detail)}
            />
          </SettingRow>
          <SettingRow id="setting-auralis-let-go" label={$_("auralis.letGo")} description={$_("auralis.letGoDesc")}>
            <SettingToggle
              checked={$downloads.letsGo}
              label={$_("auralis.toggleLetGo")}
              on:change={(e) => letGoOfHeard(e.detail)}
            />
          </SettingRow>
        {/if}
        {#if isAndroid}
          <SettingRow id="setting-auralis-wifi" label={$_("auralis.wifiOnly")} description={$_("auralis.wifiOnlyDesc")}>
            <SettingToggle
              checked={!$downloads.anyNetwork}
              label={$_("auralis.toggleWifiOnly")}
              on:change={(e) => downloadOnAnyNetwork(!e.detail)}
            />
          </SettingRow>
        {/if}
      {:else}
        <form on:submit|preventDefault={submit}>
          <label class="setting-title" for="auralis-server">{$_("auralis.server")}</label>
          <span class="setting-description">{$_("auralis.settingsHint")}</span>
          <input
            id="auralis-server"
            class="field"
            type="text"
            inputmode="url"
            placeholder="audio.example.com"
            autocapitalize="off"
            autocomplete="off"
            spellcheck="false"
            bind:value={server}
            on:input={() => (edited = true)}
          />
          <div class="actions">
            <button type="submit" class="btn-outline-compact" disabled={!server.trim()}>{$_("auralis.signIn")}</button>
          </div>
        </form>
        {#if $signInError}
          <div class="banner error" role="alert"><Icon name="alert-circle" size={15} /><span>{$signInError}</span></div>
        {:else if opened}
          <div class="banner" role="status"><Icon name="external-link" size={15} /><span>{$_("auralis.finishInBrowser")}</span></div>
        {/if}
      {/if}
    </div>
  </div>
</section>

<style>
  .connected-account-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px 14px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--accent-primary) 8%, var(--bg-elevated));
    border: 1px solid color-mix(in srgb, var(--accent-primary) 30%, var(--border-color));
  }
  .connected-account-main { display: flex; align-items: center; gap: 12px; min-width: 0; }
  .connected-avatar {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: 38px;
    height: 38px;
    border-radius: 10px;
    background: color-mix(in srgb, var(--accent-primary) 16%, transparent);
    color: var(--accent-primary);
  }
  .connected-info { display: flex; flex: 1; flex-direction: column; gap: 3px; min-width: 0; }
  .connected-primary { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; font-size: 0.92rem; font-weight: 700; color: var(--text-primary); }
  .status-dot { width: 8px; height: 8px; flex-shrink: 0; border-radius: 50%; background: var(--accent-primary); }
  .connected-host { color: var(--text-secondary); font-size: 0.84rem; font-weight: 500; word-break: break-all; }
  .connected-meta { font-size: 0.78rem; color: var(--text-secondary); }
  form { display: flex; flex-direction: column; gap: 4px; }
  .field {
    width: 100%;
    margin-top: 6px;
    padding: 8px 10px;
    box-sizing: border-box;
    border: 1px solid var(--border-color);
    border-radius: 6px;
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 0.875rem;
    outline: none;
  }
  .field:focus { border-color: var(--accent-primary); }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; }
  form .actions { margin-top: 10px; }
  .actions .btn-outline-compact { display: inline-flex; align-items: center; gap: 6px; }
  .banner {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
    padding: 8px 12px;
    border-radius: 6px;
    background: color-mix(in srgb, var(--accent-primary) 15%, transparent);
    color: var(--accent-primary);
    font-size: 0.8125rem;
  }
  .banner.error { background: color-mix(in srgb, #ff6b6b 15%, transparent); color: #ff6b6b; }
  :global(html.layout-mobile) .field { min-height: 44px; padding: 10px 12px; font-size: 1rem; }
  :global(html.layout-mobile) .actions .btn-outline-compact { flex: 1 1 130px; min-height: 44px; justify-content: center; }
</style>
