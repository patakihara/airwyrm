<script lang="ts">
  /**
   * What follows in Auralis's queue, under the headings that `layers.ts` gives it, and what waits in the other queue.
   * Rows look and work as those of Audion's queue, which stands here while its own queue plays.
   */
  import { onDestroy, tick } from 'svelte';
  import { _ } from 'svelte-i18n';
  import { longpress } from '$lib/actions/longpress';
  import type { Track } from '$lib/api/tauri';
  import ArtistLinks from '$lib/components/ArtistLinks.svelte';
  import Icon from '$lib/components/Icon.svelte';
  import { playFromQueue, queue, removeFromQueue } from '$lib/stores/player';
  import { contextMenu } from '$lib/stores/ui';
  import { refKey } from './api';
  import { isBook } from './by';
  import { besides, layersOf, leftBehind, moveTo, stepOf, type Placed } from './layers';
  import OtherQueue from './OtherQueue.svelte';
  import { snapshot } from './owner';
  import { tap } from './player';
  import { resumable } from './resume';
  import { shownLength } from './speeds';
  import { itemMenu } from './spoken';

  /** A song's cover, its menu, and where its artist leads, as the queue around this has them. */
  export let artOf: (track: Track) => string | null;
  export let onMenu: (e: MouseEvent, track: Track, index: number, list: Track[]) => void;
  export let onArtist: (name: string, track: Track) => void;

  $: layers = $snapshot ? layersOf($snapshot) : [];
  $: left = $snapshot ? leftBehind($snapshot) : 0;
  $: rest = $snapshot && besides($resumable, $snapshot);
  $: waiting = rest && $resumable && { ...$resumable, ...rest };

  const keyOf = ({ row }: Placed) => `${row.itemId} ${row.again ?? ''}`;

  function menu({ row, index }: Placed, e: MouseEvent) {
    if (row.queue === 'music') return onMenu(e, $queue[index], index, $queue);
    e.preventDefault();
    // One without chapters is a single entry too.
    const kind = row.chapter === undefined && !isBook(refKey(row.ref)) ? 'episode' : 'book';
    contextMenu.set({ visible: true, x: e.clientX, y: e.clientY, items: itemMenu({ ref: row.ref, kind }, $_) });
  }

  // ── Moving ────────────────────────────────────────────────────────────────

  let list: HTMLElement;
  let dragged: string | null = null;
  let over: { id: string; below: boolean } | null = null;
  let ghost: HTMLElement | null = null;
  let stop = () => {};
  $: lands = dragged && over && moveTo(layers, dragged, over) ? over : null;

  function grab(e: PointerEvent, id: string) {
    e.preventDefault();
    e.stopPropagation();
    stop();
    const handle = e.currentTarget as HTMLElement;
    const row = handle.closest<HTMLElement>('.row')!;
    const { top, left, width, height } = row.getBoundingClientRect();
    const held = e.clientY - top;
    ghost = row.cloneNode(true) as HTMLElement;
    ghost.classList.add('ghost');
    ghost.style.cssText = `position:fixed;top:${top}px;left:${left}px;width:${width}px;height:${height}px;`;
    document.body.appendChild(ghost);
    dragged = id;
    over = null;

    let y = e.clientY;
    let frame = 0;
    const scroller = scrollerOf(list);
    // Near an edge the list goes on under the finger.
    const scroll = () => {
      const { top, bottom } = scroller.getBoundingClientRect();
      const by = y < top + 56 ? -8 : y > bottom - 56 ? 8 : 0;
      if (by) {
        scroller.scrollBy(0, by);
        aim(left + width / 2, y);
      }
      frame = requestAnimationFrame(scroll);
    };
    const move = (e: PointerEvent) => {
      y = e.clientY;
      if (ghost) ghost.style.top = `${y - held}px`;
      aim(left + width / 2, y);
    };
    const drop = () => {
      const target = lands;
      stop();
      if (target) put(id, target);
    };
    const cancel = () => stop();
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', drop);
    window.addEventListener('pointercancel', cancel);
    frame = requestAnimationFrame(scroll);
    stop = () => {
      cancelAnimationFrame(frame);
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', drop);
      window.removeEventListener('pointercancel', cancel);
      ghost?.remove();
      ghost = dragged = over = null;
      stop = () => {};
    };
  }

  function scrollerOf(node: HTMLElement): HTMLElement {
    for (let at: HTMLElement | null = node; at; at = at.parentElement) {
      if (/auto|scroll/.test(getComputedStyle(at).overflowY) && at.scrollHeight > at.clientHeight) return at;
    }
    return node;
  }

  function aim(x: number, y: number) {
    const at = document.elementFromPoint(x, y);
    const row = at?.closest<HTMLElement>('.row[data-id]');
    if (row && list.contains(row)) {
      const { top, height } = row.getBoundingClientRect();
      over = { id: row.dataset.id!, below: y > top + height / 2 };
      return;
    }
    // On a heading, it goes to the start of what stands under that.
    const first = at?.closest('.layer')?.querySelector<HTMLElement>('.row[data-id]');
    if (first && list.contains(first) && y < first.getBoundingClientRect().top) over = { id: first.dataset.id!, below: false };
  }

  function put(id: string, target: { id: string; below: boolean }) {
    const move = moveTo(layers, id, target);
    if (move) void tap(move);
  }

  /** The row whose handle is to have the focus again, once it is drawn where it went. */
  let focused: string | null = null;
  function step(e: KeyboardEvent, id: string) {
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
    e.preventDefault();
    const target = stepOf(layers, id, e.key === 'ArrowDown');
    if (!target) return;
    focused = id;
    put(id, target);
  }
  $: if (layers && focused) void refocus();
  async function refocus() {
    const id = focused;
    await tick();
    const handle = list?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id ?? '')}"] .handle`);
    if (handle && document.activeElement !== handle) handle.focus();
  }

  onDestroy(() => stop());
</script>

<div class="layers" bind:this={list}>
  {#each layers as layer (layer.id)}
    <section class="layer">
      {#if layer.heading}
        <h4>{$_(layer.heading.key, { values: layer.heading.values })}</h4>
      {/if}
      <ul>
        {#each layer.rows as placed (keyOf(placed))}
          {@const { row, index, starts } = placed}
          {@const track = $queue[index]}
          {#if starts !== undefined}
            <li class="whole" class:gap={starts === null}>{starts ?? ''}</li>
          {/if}
          {#if track}
            {@const title = track.title || $_('player.unknownTitle')}
            <li
              class="row"
              class:dragged={dragged === row.itemId}
              class:above={lands?.id === row.itemId && !lands.below}
              class:below={lands?.id === row.itemId && lands.below}
              data-id={layer.moves ? row.itemId : undefined}
              on:contextmenu={(e) => menu(placed, e)}
              use:longpress={{
                onLongPress: ({ clientX, clientY, target }) => {
                  if (target instanceof Element && target.closest('.handle, .remove')) return;
                  menu(placed, new MouseEvent('contextmenu', { clientX, clientY, bubbles: true, cancelable: true }));
                },
              }}
            >
              {#if layer.moves}
                <button
                  type="button"
                  class="handle"
                  title={$_('player.dragToReorder')}
                  aria-label={$_('auralis.queue.moveNamed', { values: { title } })}
                  on:pointerdown={(e) => grab(e, row.itemId)}
                  on:keydown={(e) => step(e, row.itemId)}
                  on:blur={() => (focused = null)}
                ><Icon name="drag-handle" size={16} /></button>
              {/if}
              <div class="main">
                <button type="button" class="jump" aria-label={$_('auralis.playNamed', { values: { title } })} on:click={() => void playFromQueue(index)}></button>
                <span class="art">
                  {#if artOf(track)}
                    <img src={artOf(track)} alt="" loading="lazy" decoding="async" />
                  {:else}
                    <Icon name={row.queue === 'music' ? 'music' : row.chapter === undefined ? 'mic-2' : 'headphones'} size={16} />
                  {/if}
                </span>
                <span class="words">
                  <span class="title">{title}</span>
                  {#if row.queue === 'music'}
                    <span class="by"><ArtistLinks artist={track.artist || $_('common.unknownArtist')} artists={track.artists} chipClass="truncate" resetKey={track.id} on:select={(e) => onArtist(e.detail, track)} /></span>
                  {:else if track.artist}
                    <span class="by">{track.artist}</span>
                  {/if}
                </span>
              </div>
              {#if track.duration}<span class="length">{$shownLength(track)}</span>{/if}
              <button
                type="button"
                class="remove"
                title={$_('player.removeFromQueueTooltip')}
                aria-label={$_('auralis.queue.removeNamed', { values: { title } })}
                on:click={() => removeFromQueue(index)}
              ><Icon name="x" size={16} /></button>
            </li>
          {/if}
        {/each}
      </ul>
      {#if layer.more > 0}
        <p>{$_(layer.rows.length ? 'auralis.queue.more' : 'auralis.queue.only', { values: { n: layer.more } })}</p>
      {/if}
    </section>
  {/each}

  {#if left > 0 && $snapshot}
    <p class="left">{$_(`auralis.queue.left.${$snapshot.active}`, { values: { n: left } })}</p>
  {:else if waiting}
    <section class="layer other"><OtherQueue {waiting} /></section>
  {/if}
</div>

<style>
  .layers { flex: 1 1 auto; min-height: 0; overflow-x: hidden; overflow-y: auto; overscroll-behavior-y: contain; }
  /* On a phone all of the queue scrolls as one. */
  :global(.queue-content.unified-mobile) .layers { flex: none; overflow: visible; }
  .layer { margin-bottom: var(--spacing-md); }
  h4 { overflow: hidden; margin: 0 0 var(--spacing-sm); color: var(--text-subdued); font-size: 0.6875rem; font-weight: var(--font-weight-bold); letter-spacing: 0.1em; text-overflow: ellipsis; text-transform: uppercase; white-space: nowrap; }
  ul { margin: 0; padding: 0; list-style: none; }
  .row { position: relative; display: flex; align-items: center; gap: var(--spacing-sm); height: 56px; padding: var(--spacing-xs); border-radius: var(--radius-md); box-sizing: border-box; content-visibility: auto; contain-intrinsic-height: 56px; -webkit-touch-callout: none; }
  .row:hover { background: var(--surface-subtle-hover); }
  .row.dragged { opacity: 0.25; }
  .row.above::before, .row.below::before { position: absolute; right: 0; left: 0; height: 2px; border-radius: 1px; background: var(--accent-primary); content: ''; }
  .row.above::before { top: 0; }
  .row.below::before { bottom: 0; }
  :global(.row.ghost) { z-index: 9999; border-radius: var(--radius-md, 8px); background: var(--bg-highlight); box-shadow: 0 8px 32px rgba(0, 0, 0, 0.45), 0 2px 8px rgba(0, 0, 0, 0.25); opacity: 0.8; pointer-events: none; transform: rotate(1.5deg) scale(1.02); }
  /* What lies under it is what it would land on, also under the artist's name. */
  :global(.row.ghost *) { pointer-events: none !important; }
  .whole { overflow: hidden; padding: var(--spacing-xs) var(--spacing-xs) 0; color: var(--text-secondary); font-size: var(--font-size-xs); text-overflow: ellipsis; white-space: nowrap; }
  .whole.gap { height: var(--spacing-sm); padding: 0; }
  .handle, .remove { display: grid; flex-shrink: 0; place-items: center; width: 28px; height: 28px; border: none; border-radius: var(--radius-full); background: none; color: var(--text-subdued); opacity: 0; transition: all var(--transition-fast); }
  .handle { cursor: grab; touch-action: none; user-select: none; -webkit-user-select: none; }
  .row:hover :is(.handle, .remove), :is(.handle, .remove):focus-visible { opacity: 1; }
  .handle:hover { color: var(--text-primary); }
  .remove:hover { background: rgba(241, 94, 108, 0.1); color: var(--error-color); }
  .main { position: relative; display: flex; flex: 1; align-items: center; gap: var(--spacing-sm); min-width: 0; }
  /* All of the row plays it, but for the names on it that lead elsewhere. */
  .jump { position: absolute; inset: 0; border: none; background: none; cursor: pointer; }
  .art { display: grid; flex-shrink: 0; place-items: center; width: 40px; height: 40px; overflow: hidden; border-radius: var(--radius-sm); background: var(--bg-highlight); color: var(--text-subdued); pointer-events: none; }
  .art img { width: 100%; height: 100%; object-fit: cover; }
  .words { display: flex; flex: 1; flex-direction: column; min-width: 0; pointer-events: none; }
  .title, .by { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .title { color: var(--text-primary); font-size: var(--font-size-base); font-weight: var(--font-weight-medium); }
  .by { color: var(--text-secondary); }
  .by :global(button), .by :global(a), .by :global([role='button']) { position: relative; pointer-events: auto; }
  .length { flex-shrink: 0; color: var(--text-subdued); font-size: var(--font-size-xs); }
  p { margin: 0; padding: var(--spacing-sm) var(--spacing-xs); color: var(--text-subdued); font-size: var(--font-size-sm); }
  .layer + .other { padding-top: var(--spacing-sm); border-top: 1px solid var(--border-color); }

  :global(.queue-panel.mobile) :is(.handle, .remove) { width: 44px; height: 44px; opacity: 1; }
  @media (hover: none), (pointer: coarse) {
    .handle, .remove { width: 44px; height: 44px; opacity: 1; }
  }
</style>
