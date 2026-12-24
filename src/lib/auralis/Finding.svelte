<script lang="ts">
  /** A section of a search that has not answered yet: its heading, and a small mark that turns. */
  import { _ } from 'svelte-i18n';
  export let title: string;
</script>

<section aria-busy="true">
  <h2>{title}</h2>
  <span class="mark" role="status" aria-label={$_('discover.searching')}></span>
</section>

<style>
  section {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: var(--spacing-xl);
  }
  h2 {
    font-size: 1.4rem;
    font-weight: var(--font-weight-bold);
    margin: 0;
  }
  .mark {
    width: 14px;
    height: 14px;
    border: 2px solid var(--border-color);
    border-top-color: var(--accent-primary);
    border-radius: 50%;
    animation: turn 0.8s linear infinite;
  }
  @keyframes turn {
    to { transform: rotate(360deg); }
  }
</style>
