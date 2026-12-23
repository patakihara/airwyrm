<script lang="ts">
  import Icon from '$lib/components/Icon.svelte';
  import { currentTrack, isPlaying, togglePlay } from '$lib/stores/player';
  import { goBack } from '$lib/stores/view';
  import { item, refKey, session, type Item } from './api';
  import { chapterAt, itemTime, opening, playItem, playingKey, seekItem, skip } from './play';
  import { clock, day, length, words } from './format';
  import Cover from './Cover.svelte';
  import SignIn from './SignIn.svelte';

  export let key: string;

  let it: Item | null = null;
  let error = '';

  async function load(wanted: string) {
    error = '';
    if (it && refKey(it.ref) !== wanted) it = null;
    try {
      const answer = await item(wanted);
      if (wanted === key) it = answer;
    } catch (e) {
      if (wanted === key && !it) error = e instanceof Error ? e.message : String(e);
    }
  }

  $: if ($session.signed_in) void load(key);

  $: here = $playingKey === key;
  $: spoken = it?.kind === 'book' || it?.kind === 'episode';
  $: chapter = here && it ? chapterAt(it.chapters, $itemTime) : -1;
  $: song = here && it?.kind === 'album' ? Number($currentTrack?.external_id?.split('#')[1]) : -1;
  $: left = it?.duration && it.progress ? it.duration * (1 - it.progress) : 0;

  function toggle() {
    if (here) void togglePlay();
    else void playItem(key);
  }

  function toChapter(start: number) {
    if (here) {
      void seekItem(start);
      if (!$isPlaying) void togglePlay();
    } else void playItem(key, { at: start });
  }

  function toEpisode(episode: string) {
    if ($playingKey === episode) void togglePlay();
    else void playItem(episode);
  }
</script>

{#if !$session.signed_in}
  <SignIn />
{:else}
  <div class="page">
    <button class="icon back" aria-label="Back" on:click={goBack}><Icon name="arrow-left" size={22} /></button>

    {#if error}
      <p class="note" role="alert">{error}. <button class="link" on:click={() => load(key)}>Try again</button></p>
    {:else if !it}
      <p class="note" role="status">Loading…</p>
    {:else}
      <header>
        <div class="art"><Cover art={it.art} kind={it.kind} /></div>
        <div class="about">
          <h1>{it.title}</h1>
          {#if it.sub}<p>{it.sub}</p>{/if}
          {#if it.kind !== 'show'}
            <p class="small">
              {[day(it.episode?.publishedAt ?? null), length(it.duration), here || !left ? '' : `${length(left)} left`]
                .filter(Boolean)
                .join(' · ')}
            </p>
            <div class="controls">
              {#if here && spoken}
                <button class="icon" aria-label="Back 15 seconds" on:click={() => skip(-15)}><Icon name="rotate-ccw" size={22} /><small>15</small></button>
              {/if}
              <button class="main" disabled={$opening === key} on:click={toggle}>
                <Icon name={here && $isPlaying ? 'pause' : 'play'} size={20} />
                {here ? ($isPlaying ? 'Pause' : 'Play') : it.progress && it.progress < 1 && spoken ? 'Resume' : 'Play'}
              </button>
              {#if here && spoken}
                <button class="icon" aria-label="Forward 30 seconds" on:click={() => skip(30)}><Icon name="rotate-cw" size={22} /><small>30</small></button>
              {/if}
            </div>
            {#if here && spoken && it.duration}
              <p class="small">{clock($itemTime)} of {clock(it.duration)}</p>
            {/if}
          {/if}
        </div>
      </header>

      {#if it.kind === 'album'}
        <ol>
          {#each it.tracks as t, i (refKey(t.ref) + i)}
            <li>
              <button class="row" class:now={song === i} on:click={() => playItem(key, { index: i })}>
                <span class="no">{t.number ?? i + 1}</span>
                <span class="name">{t.title}{#if t.sub}<small>{t.sub}</small>{/if}</span>
                <span class="time">{t.duration ? clock(t.duration) : ''}</span>
              </button>
            </li>
          {/each}
        </ol>
      {:else if it.kind === 'show'}
        <ol>
          {#each it.episodes as e (refKey(e.ref))}
            {@const episode = refKey(e.ref)}
            <li>
              <button class="row" class:now={$playingKey === episode} class:done={e.finished} on:click={() => toEpisode(episode)}>
                <span class="no" class:busy={$opening === episode}>
                  <Icon name={$playingKey === episode && $isPlaying ? 'pause' : e.finished ? 'check' : 'play'} size={18} />
                </span>
                <span class="name">
                  {e.title}
                  <small>
                    {[day(e.publishedAt), length(e.duration), e.progress && !e.finished && e.duration ? `${length(e.duration * (1 - e.progress))} left` : '']
                      .filter(Boolean)
                      .join(' · ')}
                  </small>
                </span>
              </button>
            </li>
          {/each}
        </ol>
      {:else}
        {#if words(it.episode?.description)}<p class="description">{words(it.episode?.description)}</p>{/if}
        {#if it.chapters.length > 1}
          <h2>Chapters</h2>
          <ol>
            {#each it.chapters as c, i (i)}
              <li>
                <button class="row" class:now={chapter === i} on:click={() => toChapter(c.start)}>
                  <span class="no">{i + 1}</span>
                  <span class="name">{c.title}</span>
                  <span class="time">{clock(c.end - c.start)}</span>
                </button>
              </li>
            {/each}
          </ol>
        {/if}
      {/if}
    {/if}
  </div>
{/if}

<style>
  .page { height: 100%; overflow-y: auto; padding: 8px 16px 24px; }
  .icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 2px;
    min-width: 48px;
    height: 48px;
    border: 0;
    border-radius: 24px;
    background: none;
    color: var(--text-primary);
    cursor: pointer;
  }
  .back { margin-left: -12px; }
  :global(html.layout-mobile) .back { display: none; }
  header { display: flex; flex-wrap: wrap; gap: 20px; margin-bottom: 20px; }
  .art { flex: 0 0 min(200px, 45%); }
  .about { flex: 1 1 200px; min-width: 0; }
  h1 { margin: 0 0 6px; font-size: 1.5rem; line-height: 1.25; color: var(--text-primary); overflow-wrap: anywhere; }
  h2 { margin: 16px 0 4px; font-size: 1.1rem; color: var(--text-primary); }
  p { margin: 0 0 6px; color: var(--text-secondary); }
  .small { font-size: 0.85rem; font-variant-numeric: tabular-nums; }
  .controls { display: flex; align-items: center; gap: 4px; margin: 10px 0; }
  .main {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-height: 48px;
    padding: 0 24px;
    border: 0;
    border-radius: 24px;
    background: var(--accent-primary);
    color: #fff;
    font-size: 1rem;
    font-weight: 600;
    cursor: pointer;
  }
  .main:disabled, .busy { opacity: 0.5; }
  ol { margin: 0; padding: 0; list-style: none; }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    min-height: 52px;
    padding: 6px 0;
    border: 0;
    border-bottom: 1px solid var(--border-subtle);
    background: none;
    color: var(--text-primary);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .row.done { color: var(--text-secondary); }
  .row.now { color: var(--accent-hover); }
  .no { flex: 0 0 28px; color: var(--text-secondary); text-align: center; }
  .now .no { color: inherit; }
  .name { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .name small { display: block; margin-top: 2px; color: var(--text-secondary); }
  .time { font-size: 0.85rem; color: var(--text-secondary); font-variant-numeric: tabular-nums; }
  .description { line-height: 1.5; white-space: pre-line; }
  .note { padding: 32px 0; text-align: center; }
  .link { min-height: 40px; border: 0; background: none; color: inherit; font: inherit; text-decoration: underline; cursor: pointer; }
</style>
