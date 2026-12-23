<script lang="ts">
  import { session, signIn, signInError } from './api';

  let server = $session.server;
  let opened = false;

  async function submit() {
    if (!server.trim()) return;
    await signIn(server);
    opened = !$signInError;
  }
</script>

<form class="sign-in" on:submit|preventDefault={submit}>
  <h1>Listen</h1>
  <p>Sign in to Auralis to play your music, books and podcasts.</p>
  <label for="auralis-server">Server</label>
  <input
    id="auralis-server"
    bind:value={server}
    placeholder="audio.example.com"
    autocapitalize="off"
    autocomplete="off"
    spellcheck="false"
    inputmode="url"
  />
  <button type="submit" disabled={!server.trim()}>Sign in</button>
  {#if $signInError}
    <p class="error" role="alert">{$signInError}</p>
  {:else if opened}
    <p role="status">Finish signing in in your browser. It brings you back here.</p>
  {/if}
</form>

<style>
  .sign-in {
    display: flex;
    flex-direction: column;
    gap: 12px;
    max-width: 380px;
    margin: 12vh auto 0;
    padding: 24px;
  }
  h1 { margin: 0; font-size: 1.75rem; color: var(--text-primary); }
  p { margin: 0; color: var(--text-secondary); line-height: 1.5; }
  label { margin-top: 8px; font-size: 0.85rem; color: var(--text-secondary); }
  input {
    padding: 12px 14px;
    border: 1px solid var(--border-color);
    border-radius: 10px;
    background: var(--bg-surface);
    color: var(--text-primary);
    font-size: 1rem;
  }
  button {
    min-height: 48px;
    border: 0;
    border-radius: 24px;
    background: var(--accent-primary);
    color: #fff;
    font-size: 1rem;
    font-weight: 600;
    cursor: pointer;
  }
  button:disabled { opacity: 0.5; cursor: default; }
  .error { color: var(--error-color); }
</style>
